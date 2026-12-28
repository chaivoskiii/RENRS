//! Presenter: turns the engine [`Event`]s into a screen state (scene, sprites,
//! dialogue, menu, transitions). Does not depend on macroquad, so it is tested without a window.
//!
//! The frontend calls [`Presenter::update`] every frame and draws what it gives.

use crate::history::{self, LogEntry, LOG_LIMIT};
use crate::theme::Theme;
use renrs::atl::{Pose, POSITIONS};
use renrs::richtext::{self, Rich, Wait};
use renrs::screen::{Action, Args, View};
use renrs::{Dialogue, Engine, Event, Snapshot};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// Letters per second of the typewriter effect (default value).
pub const CHARS_PER_SEC: f32 = 55.0;
/// Seconds between lines while Ctrl is held (skip).
const SKIP_INTERVAL: f32 = 0.06;
/// Maximum steps you can roll back.
const HISTORY_LIMIT: usize = 100;

/// All that is needed to go back to a dialogue, menu or pause.
#[derive(Debug, Clone, PartialEq)]
pub struct Checkpoint {
    pub snap: Snapshot,
    pub scene: Scene,
    /// Looping channels (music): channel → file.
    pub music: BTreeMap<String, String>,
    /// Screens shown with `show screen`, each with its arguments.
    pub screens: Vec<Shown>,
    /// What this point adds to the history.
    pub entry: Option<LogEntry>,
}

pub type Shown = (String, Args);

/// Showing a screen again changes its arguments without moving its layer.
fn show_screen(screens: &mut Vec<Shown>, name: String, args: Args) {
    match screens.iter_mut().find(|(n, _)| *n == name) {
        Some(shown) => shown.1 = args,
        None => screens.push((name, args)),
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Sprite {
    pub tag: String,
    /// Full image name, e.g. `"eileen happy"`.
    pub key: String,
    pub attrs: Vec<String>,
    /// 0.0 = stuck to the left, 0.5 = center, 1.0 = right (like Ren'Py `xalign`).
    /// -1.0 and 2.0 mean off screen (left and right).
    pub xalign: f32,
    /// 0.0 = arriba, 1.0 = pegado abajo.
    pub yalign: f32,
    /// Layer: bigger numbers are drawn on top.
    pub zorder: i32,
    /// Transforms ATL aplicados (`show eileen at left, saltar`), en orden.
    pub atl: Vec<String>,
    /// Moment (`Presenter::clock`) when the animation started.
    pub since: f32,
}

pub const OFF_LEFT: f32 = -1.0;
pub const OFF_RIGHT: f32 = 2.0;

/// A line already read of a `kind=nvl` character.
#[derive(Debug, Clone, PartialEq)]
pub struct NvlLine {
    pub who: Option<String>,
    pub color: Option<String>,
    pub text: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Scene {
    pub bg: Option<String>,
    pub sprites: Vec<Sprite>,
    /// Previous lines of the `nvl` text (the current one is on screen).
    pub nvl: Vec<NvlLine>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TransKind {
    Dissolve,
    Fade,
    /// Slides the sprites that change position.
    Move,
    /// Like `Move`; new sprites enter from that side (`OFF_LEFT`/`OFF_RIGHT`).
    MoveIn(f32),
    /// Like `Move`; hidden sprites leave by that side.
    MoveOut(f32),
}

#[derive(Debug, Clone)]
pub struct Transition {
    pub kind: TransKind,
    pub elapsed: f32,
    pub duration: f32,
    /// Scene before the change (the current one is in `Presenter::scene`).
    pub from: Scene,
}

impl Transition {
    /// Progreso 0.0 → 1.0.
    pub fn progress(&self) -> f32 {
        (self.elapsed / self.duration).clamp(0.0, 1.0)
    }

    /// For movement transitions: (start, end) of each sprite, already in layer order.
    pub fn moves(&self, to: &Scene) -> Vec<(Sprite, Sprite)> {
        let find = |s: &Scene, tag: &str| s.sprites.iter().find(|x| x.tag == tag).cloned();
        let mut out: Vec<(Sprite, Sprite)> = to
            .sprites
            .iter()
            .map(|end| {
                let start = find(&self.from, &end.tag).unwrap_or_else(|| match self.kind {
                    TransKind::MoveIn(x) => Sprite { xalign: x, ..end.clone() },
                    _ => end.clone(),
                });
                (start, end.clone())
            })
            .collect();
        if let TransKind::MoveOut(x) = self.kind {
            for old in self.from.sprites.iter().filter(|s| find(to, &s.tag).is_none()) {
                out.push((old.clone(), Sprite { xalign: x, ..old.clone() }));
            }
        }
        out.sort_by_key(|(_, end)| end.zorder);
        out
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum AudioCmd {
    Play { channel: String, file: String, fadein: f32, looped: bool },
    Stop { channel: String, fadeout: f32 },
}

#[derive(Debug, Clone, PartialEq)]
pub enum Mode {
    /// The next event must be asked to the engine.
    Idle,
    /// `shown` = letters already written; `rich` = the text with styles and pauses (`{w}`, `{p}`…);
    /// `next` = next pause; `wait` = current pause.
    Say {
        d: Dialogue,
        shown: f32,
        rich: Rich,
        next: usize,
        wait: Option<Wait>,
    },
    Menu {
        prompt: Option<Dialogue>,
        options: Vec<String>,
        cursor: usize,
    },
    /// `renpy.input`: `text` is what was written so far, with `length` characters at most.
    Input {
        prompt: String,
        text: String,
        length: usize,
    },
    /// `remaining` = `None` waits for a click; `Some(s)` waits `s` seconds.
    Pause {
        remaining: Option<f32>,
    },
    /// `call screen`: waits until a button does `Return` or `Jump`.
    Screen {
        name: String,
        args: Args,
    },
    Ended,
    Error(String),
}

pub struct Presenter {
    engine: Engine,
    scene: Scene,
    trans: Option<Transition>,
    mode: Mode,
    audio: Vec<AudioCmd>,
    warnings: Vec<String>,
    skip_timer: f32,
    /// Total time passed (to animate the "continue" mark).
    pub clock: f32,
    history: Vec<Checkpoint>,
    /// Dialogue history older than what `history` covers (loaded or very long game).
    log_base: Vec<LogEntry>,
    /// `true` if what is on screen is the last point of the history.
    on_checkpoint: bool,
    music: BTreeMap<String, String>,
    /// Writing speed.
    pub chars_per_sec: f32,
    /// Auto advance: seconds of waiting (`None` = off).
    pub auto_delay: Option<f32>,
    auto_timer: f32,
    screens: Vec<Shown>,
    /// Screens already evaluated this frame (shown and called), for drawing.
    views: Vec<(String, View)>,
    /// Screens that failed when evaluated (warned only once).
    broken: HashSet<String>,
    /// Button selected with the keyboard in a `call screen`.
    pub screen_cursor: usize,
    /// `nvl` line on screen: goes to `scene.nvl` when advancing.
    nvl_pending: Option<NvlLine>,
    /// Voice: 1 = playing and waiting for its line, 2 = with its line on screen.
    voice: u8,
    /// Dialogues (`id` in hexadecimal) and images (`img:name`) already seen.
    pub seen: BTreeSet<String>,
    pub seen_changed: bool,
    /// Also skip what was not read.
    pub skip_all: bool,
    unread: bool,
    translations: HashMap<String, String>,
}

/// Position name → (`xalign`, `yalign`).
pub fn position(name: &str) -> Option<(f32, f32)> {
    Some(match name {
        "left" => (0.0, 1.0),
        "center" => (0.5, 1.0),
        "right" => (1.0, 1.0),
        "truecenter" => (0.5, 0.5),
        "top" => (0.5, 0.0),
        "topleft" => (0.0, 0.0),
        "topright" => (1.0, 0.0),
        "offscreenleft" => (OFF_LEFT, 1.0),
        "offscreenright" => (OFF_RIGHT, 1.0),
        _ => return None,
    })
}

/// Ren'Py transition → (type, duration, supported). `None` = no transition.
/// Accepts its own duration: `dissolve(1.5)`, `Fade(0.5, 0.2, 0.5)` (times are added).
fn transition_for(name: &str) -> Option<(TransKind, f32, bool)> {
    if name.eq_ignore_ascii_case("none") {
        return None;
    }
    let (base, args) = match name.split_once('(') {
        Some((b, a)) => (b.trim(), a.strip_suffix(')')),
        None => (name, None),
    };
    let (kind, default) = match base.to_ascii_lowercase().as_str() {
        "dissolve" => (TransKind::Dissolve, 0.5),
        "fade" => (TransKind::Fade, 1.0),
        "move" => (TransKind::Move, 0.5),
        "moveinleft" => (TransKind::MoveIn(OFF_LEFT), 0.5),
        "moveinright" => (TransKind::MoveIn(OFF_RIGHT), 0.5),
        "moveoutleft" => (TransKind::MoveOut(OFF_LEFT), 0.5),
        "moveoutright" => (TransKind::MoveOut(OFF_RIGHT), 0.5),
        _ => return Some((TransKind::Dissolve, 0.5, false)),
    };
    let custom = args
        .and_then(|a| a.split(',').map(|n| n.trim().parse::<f32>().ok().filter(|v| *v >= 0.0)).sum::<Option<f32>>());
    let valid = !name.contains('(') || custom.is_some();
    Some((kind, custom.unwrap_or(default).max(0.01), valid))
}

/// An error in a standard screen is reported once (it is drawn every frame).
fn report_once(screen: &str, error: &str) {
    thread_local!(static SEEN: std::cell::RefCell<std::collections::HashSet<String>> = Default::default());
    if SEEN.with(|s| s.borrow_mut().insert(format!("{screen}: {error}"))) {
        eprintln!("warning: screen '{screen}': {error}; the engine one is used");
    }
}

impl Presenter {
    /// Value of a script `define`.
    pub fn initial_var(&self, name: &str) -> Option<&renrs::Value> {
        self.engine.initial_vars().get(name)
    }

    /// Interface look from the script `define gui.*`.
    pub fn theme(&self) -> Theme {
        Theme::load(self.engine.initial_vars()).0
    }

    /// A standard screen (`say`, `main_menu`) if the project defines it and it can be evaluated.
    pub fn standard_view(&self, name: &str) -> Option<View> {
        if !self.engine.has_screen(name) {
            return None;
        }
        self.engine.screen_view(name).map_err(|e| report_once(name, &e.to_string())).ok()
    }

    /// The project `choice` screen for the current menu.
    pub fn choice_view(&self) -> Option<View> {
        let Mode::Menu { options, .. } = &self.mode else { return None };
        if !self.engine.has_screen("choice") {
            return None;
        }
        self.engine.choice_view(options).map_err(|e| report_once("choice", &e.to_string())).ok()
    }

    pub fn new(engine: Engine) -> Presenter {
        Presenter {
            engine,
            scene: Scene::default(),
            trans: None,
            mode: Mode::Idle,
            audio: Vec::new(),
            warnings: Vec::new(),
            skip_timer: 0.0,
            clock: 0.0,
            history: Vec::new(),
            log_base: Vec::new(),
            on_checkpoint: false,
            music: BTreeMap::new(),
            chars_per_sec: CHARS_PER_SEC,
            auto_delay: None,
            auto_timer: 0.0,
            screens: Vec::new(),
            views: Vec::new(),
            broken: HashSet::new(),
            screen_cursor: 0,
            nvl_pending: None,
            voice: 0,
            seen: BTreeSet::new(),
            seen_changed: false,
            skip_all: true,
            unread: false,
            translations: HashMap::new(),
        }
    }

    pub fn set_translations(&mut self, table: HashMap<String, String>) {
        self.translations = table.clone();
        self.engine.set_translations(table);
    }

    fn see(&mut self, key: String) -> bool {
        let new = self.seen.insert(key);
        self.seen_changed |= new;
        new
    }

    /// Unlocks in the gallery the image that `tag` now shows.
    fn see_sprite(&mut self, tag: &str) {
        let Some(s) = self.scene.sprites.iter().find(|s| s.tag == tag) else { return };
        let name = std::iter::once(&s.tag).chain(&s.attrs).map(String::as_str).collect::<Vec<_>>().join(" ");
        self.see(format!("img:{name}"));
    }

    /// The current point, to save the game (`None` before starting or after the end).
    pub fn checkpoint(&self) -> Option<&Checkpoint> {
        match self.mode {
            Mode::Ended | Mode::Error(_) => None,
            _ => self.history.last(),
        }
    }

    /// All read until now, including the line on screen.
    pub fn log(&self) -> Vec<LogEntry> {
        history::assemble(self.log_base.iter().chain(self.history.iter().filter_map(|c| c.entry.as_ref())))
    }

    /// The history without the current point: what goes with a saved game (when loading it,
    /// the current point is sent again).
    pub fn past_log(&self) -> Vec<LogEntry> {
        let past = self.history.len().saturating_sub(1);
        history::assemble(self.log_base.iter().chain(self.history[..past].iter().filter_map(|c| c.entry.as_ref())))
    }

    /// Recovers the history of a game just loaded.
    pub fn set_past_log(&mut self, log: Vec<LogEntry>) {
        self.log_base = log;
    }

    pub fn load_persistent(&mut self, data: &str) {
        self.engine.load_persistent(data);
    }

    /// The `persistent.*`, if they changed and must be saved.
    pub fn take_persistent(&mut self) -> Option<String> {
        self.engine.take_persistent_changes()
    }

    /// Writes a character in the current `renpy.input`.
    pub fn type_char(&mut self, c: char) {
        // Special keys arrive on some systems as private use characters.
        let printable = !c.is_control() && !matches!(c, '{' | '}' | '\u{e000}'..='\u{f8ff}');
        if let Mode::Input { text, length, .. } = &mut self.mode {
            // Someone advancing by pressing Space must not fill the field with spaces.
            let repeated = c == ' ' && (text.is_empty() || text.ends_with(' '));
            if printable && !repeated && text.chars().count() < *length {
                text.push(c);
            }
        }
    }

    pub fn erase_char(&mut self) {
        if let Mode::Input { text, .. } = &mut self.mode {
            text.pop();
        }
    }

    /// Sends what was written and goes on with the story.
    pub fn submit_input(&mut self) {
        let Mode::Input { text, .. } = &self.mode else { return };
        match self.engine.answer(text) {
            Ok(answer) => {
                self.record_choice(answer);
                self.mode = Mode::Idle;
                self.fetch();
            }
            Err(e) => self.mode = Mode::Error(e.to_string()),
        }
        self.refresh_views();
    }

    fn record_choice(&mut self, choice: String) {
        if let Some(entry) = self.history.last_mut().and_then(|c| c.entry.as_mut()) {
            entry.choice = Some(richtext::plain(&choice));
        }
    }

    /// Starts a new game.
    pub fn new_game(&mut self) {
        self.engine.reset();
        self.set_music(BTreeMap::new());
        self.history.clear();
        self.log_base.clear();
        self.clear_screen(Scene::default(), Vec::new());
    }

    /// New game from a `label`.
    pub fn start_at(&mut self, label: &str) -> Result<(), String> {
        self.new_game();
        self.engine.start_at(label).map_err(|e| e.to_string())
    }

    /// Stops music and voice (when going back to the main menu).
    pub fn stop_music(&mut self) {
        self.set_music(BTreeMap::new());
        if std::mem::take(&mut self.voice) != 0 {
            self.audio.push(AudioCmd::Stop { channel: "voice".into(), fadeout: 0.0 });
        }
    }

    /// Loads a game; the history starts from zero. If it fails nothing changes.
    pub fn load(&mut self, cp: &Checkpoint) -> Result<(), String> {
        self.engine.restore(&cp.snap).map_err(|e| e.to_string())?;
        self.history.clear();
        self.log_base.clear();
        self.resume(cp);
        Ok(())
    }

    /// Replaces the engine with one with the reloaded script and returns to the current line.
    /// Returns `false` if that line can no longer be found (a new game remains).
    pub fn reload(&mut self, engine: Engine) -> bool {
        let mut engine = engine;
        engine.set_translations(self.translations.clone());
        let persistent = self.engine.persistent_data();
        self.engine = engine;
        self.engine.load_persistent(&persistent);
        // The history is used (not `checkpoint()`) so we can recover after an error.
        if let Some(cp) = self.history.pop() {
            if self.engine.restore_near(&cp.snap).is_ok() {
                self.resume(&cp);
                return true;
            }
            self.new_game();
            return false;
        }
        self.clear_screen(Scene::default(), Vec::new());
        true
    }

    /// Goes back to the previous dialogue or menu. Returns `false` if there is nothing before.
    pub fn rollback(&mut self) -> bool {
        let back = if self.on_checkpoint { 2 } else { 1 };
        let Some(i) = self.history.len().checked_sub(back) else { return false };
        let cp = self.history[i].clone();
        if let Err(e) = self.engine.restore(&cp.snap) {
            self.warnings.push(e.to_string());
            return false;
        }
        self.history.truncate(i);
        self.resume(&cp);
        true
    }

    fn resume(&mut self, cp: &Checkpoint) {
        self.set_music(cp.music.clone());
        // A screen that no longer exists in the script (reload) is dropped.
        let screens = cp.screens.iter().filter(|(s, _)| self.engine.has_screen(s)).cloned().collect();
        self.clear_screen(cp.scene.clone(), screens);
        self.fetch(); // sends the event again and writes it in the history
    }

    fn clear_screen(&mut self, scene: Scene, screens: Vec<Shown>) {
        self.scene = scene;
        self.scene.sprites.iter_mut().for_each(|s| s.since = self.clock);
        self.screens = screens;
        self.broken.clear();
        self.screen_cursor = 0;
        self.trans = None;
        self.mode = Mode::Idle;
        self.on_checkpoint = false;
        self.skip_timer = 0.0;
        self.auto_timer = 0.0;
        self.nvl_pending = None;
        if std::mem::take(&mut self.voice) != 0 {
            self.audio.push(AudioCmd::Stop { channel: "voice".into(), fadeout: 0.0 });
        }
    }

    fn set_music(&mut self, target: BTreeMap<String, String>) {
        for channel in self.music.keys().filter(|c| !target.contains_key(*c)) {
            self.audio.push(AudioCmd::Stop { channel: channel.clone(), fadeout: 0.0 });
        }
        for (channel, file) in &target {
            if self.music.get(channel) != Some(file) {
                self.audio.push(AudioCmd::Play {
                    channel: channel.clone(),
                    file: file.clone(),
                    fadein: 0.0,
                    looped: true,
                });
            }
        }
        self.music = target;
    }

    fn remember(&mut self) {
        let Some(snap) = self.engine.snapshot() else { return };
        if self.history.len() >= HISTORY_LIMIT {
            // You can no longer roll back to it, but you can still read it.
            self.log_base.extend(self.history.remove(0).entry);
            let excess = self.log_base.len().saturating_sub(LOG_LIMIT);
            self.log_base.drain(..excess);
        }
        let entry = self.current_entry();
        self.history.push(Checkpoint {
            snap,
            scene: self.scene.clone(),
            music: self.music.clone(),
            screens: self.screens.clone(),
            entry,
        });
        self.on_checkpoint = true;
    }

    fn current_entry(&self) -> Option<LogEntry> {
        let said = |d: &Dialogue, extends: bool| LogEntry {
            who: d.who.clone(),
            color: d.color.clone(),
            text: richtext::plain(&d.text),
            choice: None,
            extends,
        };
        match &self.mode {
            Mode::Say { d, rich, .. } => Some(said(d, rich.fast > 0)),
            Mode::Menu { prompt, .. } => Some(prompt.as_ref().map_or_else(LogEntry::default, |d| said(d, false))),
            Mode::Input { prompt, .. } => Some(LogEntry { text: richtext::plain(prompt), ..Default::default() }),
            _ => None,
        }
    }

    /// Are we waiting for a click with the text already written? (for auto advance)
    fn waiting_for_click(&self) -> bool {
        match &self.mode {
            Mode::Say { shown, rich, next, wait, .. } => match wait {
                Some(w) => matches!(w, Wait::Click),
                None => *shown >= rich.visible_len() as f32 && *next >= rich.pauses.len(),
            },
            _ => false,
        }
    }

    /// Is a modal screen visible? Meanwhile the dialogue does not advance with clicks or keys.
    pub fn blocked(&self) -> bool {
        let called = match &self.mode {
            Mode::Screen { name, .. } => Some(name),
            _ => None,
        };
        self.screens.iter().map(|(n, _)| n).chain(called).any(|s| self.engine.screen_is_modal(s))
    }

    /// The screens to draw, bottom to top; the last one is the `call screen` one, if any.
    pub fn views(&self) -> &[(String, View)] {
        &self.views
    }

    /// How a sprite looks now: its position plus its ATL transforms.
    pub fn pose(&self, sp: &Sprite) -> Pose {
        let base = Pose::new(sp.xalign, sp.yalign);
        let t = (self.clock - sp.since).max(0.0);
        sp.atl.iter().fold(base, |pose, name| match self.engine.transform(name) {
            Some(tr) => tr.eval(t, pose),
            None => pose,
        })
    }

    /// Runs the actions of a button.
    pub fn act(&mut self, actions: &[Action]) {
        let called = matches!(self.mode, Mode::Screen { .. });
        let (mut jumped, mut returned) = (false, false);
        // Choosing in `screen choice` is like choosing in the usual menu.
        if let Some(Action::Choose(i)) = actions.iter().find(|a| matches!(a, Action::Choose(_))) {
            // With a modal screen in front you cannot choose below it.
            if !self.blocked() {
                self.choose(*i);
            }
            return;
        }
        for a in actions {
            match a {
                Action::Show(n, args) => {
                    if self.engine.has_screen(n) {
                        show_screen(&mut self.screens, n.clone(), args.clone());
                    }
                }
                Action::Hide(n) => self.screens.retain(|(s, _)| s != n),
                other => {
                    if let Err(e) = self.engine.run_action(other) {
                        self.on_checkpoint = false;
                        self.mode = Mode::Error(e.to_string());
                        return;
                    }
                    jumped |= matches!(other, Action::Jump(_));
                    returned |= called && matches!(other, Action::Return(_));
                }
            }
        }
        if jumped || returned {
            self.trans = None;
            self.mode = Mode::Idle;
            self.on_checkpoint = false;
            self.fetch();
        } else if self.on_checkpoint {
            // Variables and screens changed: what is saved or returned to must include them.
            if let (Some(last), Some(snap)) = (self.history.last_mut(), self.engine.snapshot()) {
                last.snap = snap;
                last.screens = self.screens.clone();
            }
        }
        self.refresh_views();
    }

    fn refresh_views(&mut self) {
        let mut shown = self.screens.clone();
        if let Mode::Screen { name, args } = &self.mode {
            shown.retain(|(n, _)| n != name);
            shown.push((name.clone(), args.clone()));
        }
        let mut views = Vec::new();
        for (n, args) in shown {
            match self.engine.screen_view_with(&n, &args) {
                Ok(v) => views.push((n, v)),
                Err(e) => {
                    if self.broken.insert(n.clone()) {
                        self.warnings.push(format!("screen '{n}': {e}"));
                    }
                }
            }
        }
        self.views = views;
    }

    pub fn scene(&self) -> &Scene {
        &self.scene
    }
    pub fn transition(&self) -> Option<&Transition> {
        self.trans.as_ref()
    }
    pub fn mode(&self) -> &Mode {
        &self.mode
    }

    /// Pending audio orders (the frontend runs them).
    pub fn take_audio(&mut self) -> Vec<AudioCmd> {
        std::mem::take(&mut self.audio)
    }
    pub fn take_warnings(&mut self) -> Vec<String> {
        std::mem::take(&mut self.warnings)
    }

    /// Advances time by `dt` seconds. `click` = the player asked to continue;
    /// `skip` = holds the skip shortcut.
    pub fn update(&mut self, dt: f32, click: bool, skip: bool) {
        self.step(dt, click, skip);
        self.refresh_views();
    }

    fn step(&mut self, dt: f32, click: bool, skip: bool) {
        self.clock += dt;
        let blocked = self.blocked();
        let (click, skip) = (click && !blocked, skip && !blocked);

        let mut click = click;
        // Transitions block advancing; a click (or skip) cuts them.
        if let Some(t) = &mut self.trans {
            t.elapsed += dt;
            if click || skip || t.elapsed >= t.duration {
                self.trans = None;
            }
            if self.trans.is_some() || click {
                return; // the click that cuts the transition is not used again
            }
        }

        if let (Some(delay), true) = (self.auto_delay.filter(|_| !blocked), self.waiting_for_click()) {
            self.auto_timer += dt;
            if self.auto_timer >= delay {
                click = true;
            }
        } else {
            self.auto_timer = 0.0;
        }
        if click {
            self.auto_timer = 0.0;
        }

        // With "only read text", skipping stops at the first new line.
        let skip = skip && (self.skip_all || !(self.unread && matches!(self.mode, Mode::Say { .. })));

        // Skip: works like a click every `SKIP_INTERVAL` (never goes past menus).
        if skip {
            self.skip_timer -= dt;
            if self.skip_timer <= 0.0 {
                self.skip_timer = SKIP_INTERVAL;
                click = true;
            }
        } else {
            self.skip_timer = 0.0;
        }

        match &mut self.mode {
            Mode::Idle => self.fetch(),
            Mode::Say { rich, shown, next, wait, .. } => {
                // Current pause (`{w}`, `{w=2}`, `{p}`): a click ends it.
                if let Some(w) = wait {
                    let done = match w {
                        Wait::Click => click,
                        Wait::Secs(s) => {
                            *s -= dt;
                            *s <= 0.0 || click
                        }
                    };
                    if done {
                        *wait = None;
                        *next += 1;
                    }
                    return;
                }
                let total = rich.visible_len() as f32;
                let limit = rich.pauses.get(*next).map_or(total, |p| p.0 as f32);
                if *shown < limit {
                    // A click completes the text up to the next pause (or to the end).
                    *shown = if click { limit } else { (*shown + dt * self.chars_per_sec).min(limit) };
                    if *shown >= limit {
                        if let Some(&(_, w)) = rich.pauses.get(*next) {
                            *wait = Some(w);
                        }
                    }
                } else if let Some(&(_, w)) = rich.pauses.get(*next) {
                    *wait = Some(w);
                } else if click || rich.no_wait {
                    self.mode = Mode::Idle;
                    self.fetch();
                }
            }
            Mode::Pause { remaining } => {
                let done = match remaining {
                    Some(r) => {
                        *r -= dt;
                        *r <= 0.0 || click
                    }
                    None => click,
                };
                if done {
                    self.mode = Mode::Idle;
                    self.fetch();
                }
            }
            Mode::Menu { .. } | Mode::Input { .. } | Mode::Screen { .. } | Mode::Ended | Mode::Error(_) => {}
        }
    }

    /// Moves the menu cursor (the options wrap around).
    pub fn menu_move(&mut self, delta: i32) {
        if let Mode::Menu { options, cursor, .. } = &mut self.mode {
            let n = options.len() as i32;
            *cursor = (*cursor as i32 + delta).rem_euclid(n) as usize;
        }
    }

    pub fn menu_set_cursor(&mut self, i: usize) {
        if let Mode::Menu { options, cursor, .. } = &mut self.mode {
            if i < options.len() {
                *cursor = i;
            }
        }
    }

    /// Confirms the option under the cursor.
    pub fn menu_confirm(&mut self) {
        if let Mode::Menu { cursor, .. } = &self.mode {
            let i = *cursor;
            self.choose(i);
        }
    }

    /// Chooses option `i` (from 0) of the current menu.
    pub fn choose(&mut self, i: usize) {
        let Mode::Menu { options, .. } = &self.mode else { return };
        let chosen = options.get(i).cloned();
        match self.engine.choose(i) {
            Ok(()) => {
                if let Some(c) = chosen {
                    self.record_choice(c);
                }
                self.mode = Mode::Idle;
                self.fetch();
            }
            Err(e) => self.mode = Mode::Error(e.to_string()),
        }
    }

    /// Asks the engine for events until one waits for the player or starts a transition.
    fn fetch(&mut self) {
        // When advancing, the `nvl` line stays on the page and the previous voice stops.
        self.scene.nvl.extend(self.nvl_pending.take());
        if self.voice == 2 {
            self.voice = 0;
            self.audio.push(AudioCmd::Stop { channel: "voice".into(), fadeout: 0.0 });
        }
        loop {
            let ev = match self.engine.next_event() {
                Ok(ev) => ev,
                Err(e) => {
                    self.on_checkpoint = false;
                    self.mode = Mode::Error(e.to_string());
                    return;
                }
            };
            match ev {
                Event::Say(d) => {
                    let rich = richtext::parse(&d.text).unwrap_or_else(|e| {
                        self.warnings.push(format!("text with tags that are not valid ({e}); shown without format"));
                        Rich::plain(&d.text)
                    });
                    let shown = rich.fast as f32;
                    self.unread = self.see(format!("{:x}", d.id));
                    if self.voice == 1 {
                        self.voice = 2;
                    }
                    if d.nvl {
                        // `extend` repeats the previous line and adds text: it replaces it.
                        let extends = rich.fast > 0
                            && self.scene.nvl.last().is_some_and(|l| {
                                l.who == d.who && richtext::plain(&d.text).starts_with(&richtext::plain(&l.text))
                            });
                        if extends {
                            self.scene.nvl.pop();
                        }
                        self.nvl_pending =
                            Some(NvlLine { who: d.who.clone(), color: d.color.clone(), text: d.text.clone() });
                    }
                    self.mode = Mode::Say { d, shown, rich, next: 0, wait: None };
                    self.auto_timer = 0.0;
                    self.remember();
                    return;
                }
                Event::Menu { prompt, options } => {
                    self.mode = Mode::Menu { prompt, options, cursor: 0 };
                    self.remember();
                    return;
                }
                Event::Input { prompt, default, length } => {
                    let text = default.chars().take(length).collect();
                    self.mode = Mode::Input { prompt, text, length };
                    self.remember();
                    return;
                }
                Event::Pause { seconds } => {
                    self.mode = Mode::Pause { remaining: seconds.map(|s| s as f32) };
                    // Timed pauses are not a point to return to: they would pass alone.
                    self.on_checkpoint = false;
                    if seconds.is_none() {
                        self.remember();
                    }
                    return;
                }
                Event::ShowScreen { name, args } => show_screen(&mut self.screens, name, args),
                Event::HideScreen { name } => self.screens.retain(|(s, _)| *s != name),
                Event::CallScreen { name, args } => {
                    self.mode = Mode::Screen { name, args };
                    self.screen_cursor = 0;
                    self.remember();
                    return;
                }
                Event::End => {
                    self.on_checkpoint = false;
                    self.mode = Mode::Ended;
                    return;
                }
                Event::NvlClear => self.scene.nvl.clear(),
                Event::Scene { image, transition } => {
                    self.see(format!("img:{image}"));
                    let nvl = self.scene.nvl.clone();
                    let from = std::mem::replace(&mut self.scene, Scene { bg: Some(image), sprites: Vec::new(), nvl });
                    if self.begin_transition(from, transition.as_deref()) {
                        self.on_checkpoint = false;
                        self.mode = Mode::Idle;
                        return;
                    }
                }
                Event::Expression { tag, attrs } => {
                    if self.scene.sprites.iter().any(|s| s.tag == tag) {
                        self.show(tag.clone(), attrs, None, None);
                        self.see_sprite(&tag);
                    }
                }
                Event::Show { tag, attrs, at, zorder, transition } => {
                    let from = self.scene.clone();
                    self.show(tag.clone(), attrs, at, zorder);
                    self.see_sprite(&tag);
                    if self.begin_transition(from, transition.as_deref()) {
                        self.on_checkpoint = false;
                        self.mode = Mode::Idle;
                        return;
                    }
                }
                Event::Hide { tag, transition } => {
                    let from = self.scene.clone();
                    self.scene.sprites.retain(|s| s.tag != tag);
                    if self.begin_transition(from, transition.as_deref()) {
                        self.on_checkpoint = false;
                        self.mode = Mode::Idle;
                        return;
                    }
                }
                Event::Play { channel, file, fadein, looping } => {
                    // Like in Ren'Py: music repeats by default; other channels do not.
                    let looped = looping.unwrap_or(channel == "music");
                    if looped {
                        self.music.insert(channel.clone(), file.clone());
                    } else {
                        self.music.remove(&channel);
                    }
                    if channel == "voice" {
                        self.voice = 1;
                    }
                    self.audio.push(AudioCmd::Play { channel, file, fadein: fadein.unwrap_or(0.0) as f32, looped });
                }
                Event::Stop { channel, fadeout } => {
                    self.music.remove(&channel);
                    self.audio.push(AudioCmd::Stop { channel, fadeout: fadeout.unwrap_or(0.0) as f32 });
                }
            }
        }
    }

    fn show(&mut self, tag: String, attrs: Vec<String>, at: Option<String>, zorder: Option<i32>) {
        let existing = self.scene.sprites.iter().position(|s| s.tag == tag);
        let attrs = if attrs.is_empty() {
            existing.map(|i| self.scene.sprites[i].attrs.clone()).unwrap_or_default()
        } else {
            attrs
        };
        let old = existing.map(|i| &self.scene.sprites[i]);
        let zorder = zorder.unwrap_or_else(|| old.map_or(0, |s| s.zorder));
        let mut base = old.map(|s| (s.xalign, s.yalign));
        let mut atl = old.map(|s| s.atl.clone()).unwrap_or_default();
        let mut since = old.map_or(self.clock, |s| s.since);
        if let Some(list) = at.as_deref() {
            atl.clear();
            since = self.clock;
            for name in list.split(',') {
                if POSITIONS.contains(&name) {
                    base = position(name);
                } else if self.engine.transform(name).is_some() {
                    atl.push(name.to_string());
                } else {
                    self.warnings.push(format!("unknown position or transform '{name}' (ignored)"));
                }
            }
        }
        let (xalign, yalign) = base.unwrap_or((0.5, 1.0));
        let mut key = tag.clone();
        for a in &attrs {
            key.push(' ');
            key.push_str(a);
        }
        let sprite = Sprite { tag, key, attrs, xalign, yalign, zorder, atl, since };
        match existing {
            Some(i) => self.scene.sprites[i] = sprite, // keeps the layer order
            None => self.scene.sprites.push(sprite),
        }
        // Stable order: with equal `zorder` the order of appearance is kept.
        self.scene.sprites.sort_by_key(|s| s.zorder);
    }

    /// Starts the transition if needed. Returns `true` if one is running.
    fn begin_transition(&mut self, from: Scene, name: Option<&str>) -> bool {
        let Some(name) = name else { return false };
        match transition_for(name) {
            None => false,
            Some((kind, duration, supported)) => {
                if !supported {
                    self.warnings.push(format!("transition '{name}' not supported: 'dissolve' is used"));
                }
                self.trans = Some(Transition { kind, elapsed: 0.0, duration, from });
                true
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn presenter(src: &str) -> Presenter {
        Presenter::new(Engine::from_source(src).unwrap())
    }

    /// Advances one frame with no input so the first event is asked.
    fn start(p: &mut Presenter) {
        p.update(0.0, false, false);
    }

    fn text(p: &Presenter) -> String {
        match p.mode() {
            Mode::Say { d, .. } => d.text.clone(),
            m => format!("{m:?}"),
        }
    }

    /// Completes the text and goes to the next.
    fn advance(p: &mut Presenter) {
        p.update(0.0, true, false);
        p.update(0.0, true, false);
    }

    #[test]
    fn rollback_restores_text_scene_variables_and_music() {
        let src = "default n = 0\nlabel start:\n    scene bg a\n    \"uno\"\n    $ n += 1\n    scene bg b\n    play music \"m.ogg\"\n    \"dos [n]\"\n    \"tres\"\n";
        let mut p = presenter(src);
        start(&mut p);
        assert!(!p.rollback());
        advance(&mut p);
        advance(&mut p);
        p.take_audio();
        assert!(p.rollback());
        assert_eq!(text(&p), "dos 1");
        assert!(p.take_audio().is_empty(), "la música no cambia");
        assert!(p.rollback());
        assert_eq!(text(&p), "uno");
        assert_eq!(p.scene().bg.as_deref(), Some("bg a"));
        assert_eq!(p.take_audio(), vec![AudioCmd::Stop { channel: "music".into(), fadeout: 0.0 }]);
        advance(&mut p);
        assert_eq!(text(&p), "dos 1", "no se suma dos veces");
    }

    #[test]
    fn rollback_from_end_and_during_timed_pause() {
        let mut p = presenter("label start:\n    \"a\"\n    pause 9.0\n    \"b\"\n");
        start(&mut p);
        advance(&mut p);
        assert!(p.rollback());
        assert_eq!(text(&p), "a");
        advance(&mut p);
        p.update(10.0, false, false);
        advance(&mut p);
        assert_eq!(*p.mode(), Mode::Ended);
        assert!(p.checkpoint().is_none());
        assert!(p.rollback());
        assert_eq!(text(&p), "b");
    }

    #[test]
    fn auto_advance() {
        let mut p = presenter("label start:\n    \"a\"\n    \"b\"\n");
        p.auto_delay = Some(2.0);
        start(&mut p);
        p.update(1.0, false, false); // escribe
        p.update(1.0, false, false);
        assert_eq!(text(&p), "a");
        p.update(1.1, false, false);
        assert_eq!(text(&p), "b");
    }

    #[test]
    fn dialogue_with_typewriter() {
        let mut p = presenter("label start:\n    \"Hola\"\n    \"Adiós\"\n");
        start(&mut p);
        assert!(matches!(p.mode(), Mode::Say { d, shown, .. } if d.text == "Hola" && *shown == 0.0));
        // First click: completes the text, does not advance.
        p.update(0.0, true, false);
        assert!(matches!(p.mode(), Mode::Say { d, shown, .. } if d.text == "Hola" && *shown == 4.0));
        // Second click: next dialogue.
        p.update(0.0, true, false);
        assert!(matches!(p.mode(), Mode::Say { d, .. } if d.text == "Adiós"));
        p.update(0.0, true, false);
        p.update(0.0, true, false);
        assert_eq!(*p.mode(), Mode::Ended);
    }

    #[test]
    fn text_writes_itself_over_time() {
        let mut p = presenter("label start:\n    \"abcdefghij\"\n");
        start(&mut p);
        p.update(1.0, false, false);
        assert!(matches!(p.mode(), Mode::Say { shown, .. } if *shown == 10.0));
    }

    #[test]
    fn transition_blocks_and_click_cuts_it() {
        let mut p = presenter("label start:\n    scene bg a with fade\n    \"Hola\"\n");
        start(&mut p);
        assert!(p.transition().is_some());
        assert_eq!(*p.mode(), Mode::Idle);
        p.update(0.2, false, false);
        assert!(p.transition().is_some());
        p.update(0.0, true, false); // corta
        assert!(p.transition().is_none());
        p.update(0.0, false, false); // now it asks for the dialogue
        assert!(matches!(p.mode(), Mode::Say { .. }));
    }

    #[test]
    fn transition_ends_alone() {
        let mut p = presenter("label start:\n    scene bg a with dissolve\n    \"Hola\"\n");
        start(&mut p);
        p.update(0.6, false, false);
        assert!(p.transition().is_none());
        p.update(0.0, false, false);
        assert!(matches!(p.mode(), Mode::Say { .. }));
    }

    #[test]
    fn scene_clears_sprites_and_show_replaces_by_tag() {
        let src = "label start:\n    scene bg a\n    show eileen feliz at right\n    show eileen triste\n    show luis\n    \"x\"\n    scene bg b\n    \"y\"\n";
        let mut p = presenter(src);
        start(&mut p);
        let sprites = &p.scene().sprites;
        assert_eq!(sprites.len(), 2);
        // `show eileen sad` keeps the previous position (right) and its layer.
        assert_eq!(sprites[0].key, "eileen triste");
        assert_eq!(sprites[0].xalign, 1.0);
        assert_eq!(sprites[1].key, "luis");
        assert_eq!(sprites[1].xalign, 0.5);
        p.update(0.0, true, false);
        p.update(0.0, true, false);
        assert!(p.scene().sprites.is_empty());
        assert_eq!(p.scene().bg.as_deref(), Some("bg b"));
    }

    #[test]
    fn show_without_attributes_keeps_previous() {
        let src = "label start:\n    show eileen feliz\n    show eileen at left\n    \"x\"\n";
        let mut p = presenter(src);
        start(&mut p);
        assert_eq!(p.scene().sprites[0].key, "eileen feliz");
        assert_eq!(p.scene().sprites[0].xalign, 0.0);
    }

    #[test]
    fn hide_removes_the_sprite() {
        let src = "label start:\n    show eileen\n    hide eileen\n    \"x\"\n";
        let mut p = presenter(src);
        start(&mut p);
        assert!(p.scene().sprites.is_empty());
    }

    #[test]
    fn menu_cursor_wraps_and_chooses() {
        let src =
            "label start:\n    menu:\n        \"a\":\n            \"dijo a\"\n        \"b\":\n            \"dijo b\"\n";
        let mut p = presenter(src);
        start(&mut p);
        assert!(matches!(p.mode(), Mode::Menu { cursor: 0, .. }));
        p.menu_move(-1);
        assert!(matches!(p.mode(), Mode::Menu { cursor: 1, .. }));
        p.menu_move(1);
        assert!(matches!(p.mode(), Mode::Menu { cursor: 0, .. }));
        p.menu_set_cursor(1);
        p.menu_confirm();
        assert!(matches!(p.mode(), Mode::Say { d, .. } if d.text == "dijo b"));
    }

    #[test]
    fn skip_does_not_pass_menus() {
        let src = "label start:\n    \"uno\"\n    menu:\n        \"a\":\n            pass\n";
        let mut p = presenter(src);
        start(&mut p);
        for _ in 0..50 {
            p.update(0.1, false, true);
        }
        assert!(matches!(p.mode(), Mode::Menu { .. }));
    }

    #[test]
    fn timed_pause_and_click_pause() {
        let mut p = presenter("label start:\n    pause 1.0\n    pause\n    \"fin\"\n");
        start(&mut p);
        assert!(matches!(p.mode(), Mode::Pause { remaining: Some(_) }));
        p.update(0.5, false, false);
        assert!(matches!(p.mode(), Mode::Pause { remaining: Some(_) }));
        p.update(0.6, false, false);
        assert!(matches!(p.mode(), Mode::Pause { remaining: None }));
        p.update(0.0, true, false);
        assert!(matches!(p.mode(), Mode::Say { .. }));
    }

    #[test]
    fn music_repeats_by_default() {
        let src = "label start:\n    play music \"a.ogg\" fadein 2.0\n    play sound \"b.ogg\"\n    stop music fadeout 1.0\n    \"x\"\n";
        let mut p = presenter(src);
        start(&mut p);
        assert_eq!(
            p.take_audio(),
            vec![
                AudioCmd::Play { channel: "music".into(), file: "a.ogg".into(), fadein: 2.0, looped: true },
                AudioCmd::Play { channel: "sound".into(), file: "b.ogg".into(), fadein: 0.0, looped: false },
                AudioCmd::Stop { channel: "music".into(), fadeout: 1.0 },
            ]
        );
        assert!(p.take_audio().is_empty());
    }

    #[test]
    fn runtime_error_shows_the_line() {
        let mut p = presenter("label start:\n    $ x = 1 // 0\n");
        start(&mut p);
        match p.mode() {
            Mode::Error(m) => assert!(m.contains("line 2"), "{m}"),
            m => panic!("{m:?}"),
        }
    }

    #[test]
    fn unknown_transition_warns_and_uses_dissolve() {
        let mut p = presenter("label start:\n    scene bg a with pixellate\n    \"x\"\n");
        start(&mut p);
        assert_eq!(p.transition().unwrap().kind, TransKind::Dissolve);
        assert_eq!(p.take_warnings().len(), 1);
    }

    #[test]
    fn unknown_position_warns() {
        let mut p = presenter("label start:\n    show eileen at arriba\n    \"x\"\n");
        start(&mut p);
        assert_eq!(p.scene().sprites[0].xalign, 0.5);
        assert_eq!(p.take_warnings().len(), 1);
    }

    #[test]
    fn pause_w_waits_for_click_mid_text() {
        let mut p = presenter("label start:\n    \"uno{w}dos\"\n    \"fin\"\n");
        start(&mut p);
        p.update(5.0, false, false); // writes up to the pause and stops
        assert!(matches!(p.mode(), Mode::Say { shown, wait: Some(Wait::Click), .. } if *shown == 3.0));
        p.update(5.0, false, false); // without a click it does not advance
        assert!(matches!(p.mode(), Mode::Say { shown, .. } if *shown == 3.0));
        p.update(0.0, true, false); // the click closes the pause
        assert!(matches!(p.mode(), Mode::Say { wait: None, next: 1, .. }));
        p.update(5.0, false, false);
        assert!(matches!(p.mode(), Mode::Say { shown, .. } if *shown == 6.0));
        p.update(0.0, true, false);
        assert!(matches!(p.mode(), Mode::Say { d, .. } if d.text == "fin"));
    }

    #[test]
    fn click_while_writing_completes_to_next_pause() {
        let mut p = presenter("label start:\n    \"uno{w}dos\"\n");
        start(&mut p);
        p.update(0.0, true, false);
        assert!(matches!(p.mode(), Mode::Say { shown, wait: Some(Wait::Click), .. } if *shown == 3.0));
    }

    #[test]
    fn timed_pause_ends_alone() {
        let mut p = presenter("label start:\n    \"a{w=1.0}b\"\n");
        start(&mut p);
        p.update(1.0, false, false);
        assert!(matches!(p.mode(), Mode::Say { wait: Some(Wait::Secs(_)), .. }));
        p.update(1.1, false, false);
        assert!(matches!(p.mode(), Mode::Say { wait: None, next: 1, .. }));
    }

    #[test]
    fn p_breaks_text_and_waits() {
        let mut p = presenter("label start:\n    \"a{p}b\"\n");
        start(&mut p);
        p.update(5.0, false, false);
        assert!(matches!(p.mode(), Mode::Say { shown, wait: Some(Wait::Click), rich, .. }
            if *shown == 2.0 && rich.text() == "a\nb"));
    }

    #[test]
    fn nw_advances_after_writing() {
        let mut p = presenter("label start:\n    \"hola{nw}\"\n    \"siguiente\"\n");
        start(&mut p);
        p.update(5.0, false, false); // finishes writing
        p.update(0.0, false, false); // and advances without a click
        assert!(matches!(p.mode(), Mode::Say { d, .. } if d.text == "siguiente"));
    }

    #[test]
    fn skip_goes_through_pauses() {
        let mut p = presenter("label start:\n    \"a{w}b{w}c\"\n    \"fin\"\n");
        start(&mut p);
        // With Ctrl each interval is a click: it must cross both pauses and reach "fin".
        let mut reached = false;
        for _ in 0..40 {
            p.update(0.1, false, true);
            if matches!(p.mode(), Mode::Say { d, .. } if d.text == "fin") {
                reached = true;
                break;
            }
        }
        assert!(reached, "{:?}", p.mode());
    }

    #[test]
    fn invalid_tags_at_runtime_do_not_break() {
        // `[x]` is replaced after validation: its value can have braces.
        let mut p = presenter("default x = \"{raro}\"\nlabel start:\n    \"valor [x]\"\n");
        start(&mut p);
        assert!(matches!(p.mode(), Mode::Say { rich, .. } if rich.text() == "valor {raro}"));
        assert_eq!(p.take_warnings().len(), 1);
    }

    #[test]
    fn history_with_choices_and_consistent_on_rollback() {
        let src = "define v = Character(\"Vera\", color=\"#f00\")\nlabel start:\n    v \"{b}Hola{/b}\"\n    extend \" y adiós\"\n    menu:\n        \"Sí\":\n            \"bien\"\n        \"No\":\n            \"mal\"\n";
        let mut p = presenter(src);
        start(&mut p);
        for _ in 0..4 {
            advance(&mut p);
        }
        p.choose(1);
        let lines = |p: &Presenter| -> Vec<(String, Option<String>)> {
            p.log().into_iter().map(|e| (e.text, e.choice)).collect()
        };
        assert_eq!(
            lines(&p),
            [("Hola y adiós".into(), None), (String::new(), Some("No".into())), ("mal".into(), None)]
        );
        assert_eq!(p.log()[0].color.as_deref(), Some("#f00"));
        assert_eq!(p.past_log().len(), 2);
        // Back to the menu, the choice disappears from the history.
        assert!(p.rollback());
        assert!(matches!(p.mode(), Mode::Menu { .. }));
        assert_eq!(lines(&p), [("Hola y adiós".into(), None)]);
        p.new_game();
        assert!(p.log().is_empty());
    }

    #[test]
    fn writing_in_renpy_input() {
        let src = "default n = \"\"\nlabel start:\n    $ n = renpy.input(\"Nombre\", default=\"Al\", length=4)\n    \"Hola [n]\"\n";
        let mut p = presenter(src);
        start(&mut p);
        "ex{\n\u{f700}is".chars().for_each(|c| p.type_char(c));
        assert!(matches!(p.mode(), Mode::Input { text, .. } if text == "Alex"));
        // A click or skip does not answer for the player.
        p.update(1.0, true, true);
        p.erase_char();
        p.submit_input();
        assert_eq!(text(&p), "Hola Ale");
        assert_eq!(p.log()[0].choice.as_deref(), Some("Ale"));
        assert!(p.rollback());
        assert!(matches!(p.mode(), Mode::Input { .. }));
    }

    #[test]
    fn screens_keep_arguments_on_show_save_and_rollback() {
        let src = "screen ficha(quien, n=0):\n    textbutton \"[quien] [n]\" action Show(\"ficha\", None, quien, n=n + 1)\nlabel start:\n    show screen ficha(\"Vera\")\n    \"uno\"\n    \"dos\"\n";
        let mut p = presenter(src);
        start(&mut p);
        let label = |p: &Presenter| p.views()[0].1.buttons()[0].text.clone();
        assert_eq!(label(&p), "Vera 0");
        let actions = p.views()[0].1.buttons()[0].actions.clone();
        p.act(&actions);
        assert_eq!(label(&p), "Vera 1");
        let cp = p.checkpoint().unwrap().clone();
        let back = crate::saves::decode(&crate::saves::encode(&cp, "")).unwrap();
        assert_eq!(back.screens, cp.screens);
        advance(&mut p);
        advance(&mut p);
        assert!(p.rollback());
        assert_eq!(label(&p), "Vera 1");
        p.load(&back).unwrap();
        assert_eq!(label(&p), "Vera 1");
    }

    #[test]
    fn reload_keeps_persistent() {
        let src = "default persistent.n = 0\nlabel start:\n    $ persistent.n += 1\n    \"[persistent.n]\"\n";
        let mut p = presenter(src);
        start(&mut p);
        assert_eq!(p.take_persistent().map(|d| d.contains("persistent.n")), Some(true));
        assert!(p.reload(Engine::from_source(src).unwrap()));
        assert_eq!(text(&p), "1");
    }

    #[test]
    fn zorder_sorts_and_is_kept() {
        let mut p =
            presenter("label start:\n    show a zorder 5 at topleft\n    show b\n    show a feliz\n    \"x\"\n");
        start(&mut p);
        let s = &p.scene().sprites;
        assert_eq!((s[0].tag.as_str(), s[1].tag.as_str()), ("b", "a"));
        assert_eq!((s[1].zorder, s[1].xalign, s[1].yalign), (5, 0.0, 0.0));
    }

    #[test]
    fn moveinleft_and_moveoutright() {
        let mut p =
            presenter("label start:\n    show a with moveinleft\n    hide a with moveoutright(2.0)\n    \"x\"\n");
        start(&mut p);
        let t = p.transition().unwrap();
        assert_eq!(t.moves(p.scene())[0].0.xalign, OFF_LEFT);
        p.update(1.0, false, false);
        p.update(0.0, false, false);
        let t = p.transition().unwrap();
        assert_eq!(t.duration, 2.0);
        assert_eq!(t.moves(p.scene())[0].1.xalign, OFF_RIGHT);
    }

    #[test]
    fn off_screen_positions_use_atl_axes() {
        use renrs::atl::Axis;
        assert_eq!(Axis::align(OFF_LEFT).place(100.0, 20.0, 1.0), -20.0);
        assert_eq!(Axis::align(0.5).place(100.0, 20.0, 1.0), 40.0);
        assert_eq!(Axis::align(OFF_RIGHT).place(100.0, 20.0, 1.0), 100.0);
    }

    #[test]
    fn reload_keeps_line_and_shows_new_text() {
        let mut p = presenter("label start:\n    \"uno\"\n    \"dos\"\n");
        start(&mut p);
        advance(&mut p);
        let nuevo = Engine::from_source("label start:\n    \"uno\"\n    \"dos corregido\"\n").unwrap();
        p.reload(nuevo);
        assert_eq!(text(&p), "dos corregido");
    }

    #[test]
    fn reload_after_error_recovers() {
        let mut p = presenter("label start:\n    \"uno\"\n    $ x = 1 // 0\n");
        start(&mut p);
        advance(&mut p);
        assert!(matches!(p.mode(), Mode::Error(_)));
        assert!(p.reload(Engine::from_source("label start:\n    \"uno\"\n    \"bien\"\n").unwrap()));
        advance(&mut p);
        assert_eq!(text(&p), "bien");
    }

    const PANTALLAS: &str = "default n = 0\ntransform sube:\n    linear 1.0 yoffset -100\nscreen hud:\n    textbutton \"+1\" action SetVariable(\"n\", n + 1)\n    textbutton \"x\" action Hide(\"hud\")\nscreen elegir:\n    modal True\n    textbutton \"ok\" action Return(\"ok\")\nscreen salir:\n    textbutton \"ir\" action Jump(\"otro\")\nlabel start:\n    show eileen at left, sube\n    show screen hud\n    \"uno [n]\"\n    call screen elegir\n    \"dos [n] [_return]\"\n    show screen salir\n    \"tres\"\nlabel otro:\n    \"otro\"\n";

    #[test]
    fn transform_animates_sprite_with_the_clock() {
        let mut p = presenter(PANTALLAS);
        start(&mut p);
        let sp = p.scene().sprites[0].clone();
        assert_eq!((sp.xalign, sp.atl.clone()), (0.0, vec!["sube".to_string()]));
        assert_eq!(p.pose(&sp).yoffset, 0.0);
        p.update(0.5, false, false);
        assert_eq!(p.pose(&sp).yoffset, -50.0);
        p.update(5.0, false, false);
        assert_eq!(p.pose(&sp).yoffset, -100.0);
        // `show` without `at` keeps the transform and its clock.
        let mut p = presenter("transform t:\n    linear 1.0 alpha 0.0\nlabel start:\n    show a at t\n    \"x\"\n    show a b\n    \"y\"\n");
        start(&mut p);
        p.update(0.5, false, false);
        advance(&mut p);
        assert_eq!(p.scene().sprites[0].atl, vec!["t".to_string()]);
        assert!((p.pose(&p.scene().sprites[0].clone()).alpha - 0.5).abs() < 0.2);
    }

    #[test]
    fn buttons_change_variables_saved_in_checkpoint() {
        let mut p = presenter(PANTALLAS);
        start(&mut p);
        assert_eq!(p.views().len(), 1);
        // The view is evaluated again after each click, so the second adds to the first.
        for _ in 0..2 {
            let hud = p.views()[0].1.buttons()[0].actions.clone();
            p.act(&hud);
        }
        assert_eq!(text(&p), "uno 0", "el diálogo ya escrito no se reescribe");
        // The save point does include the new variables and the visible screen.
        let cp = p.checkpoint().unwrap().clone();
        assert_eq!(cp.screens, vec![("hud".to_string(), Vec::new())]);
        let mut q = presenter(PANTALLAS);
        start(&mut q);
        q.load(&cp).unwrap();
        advance(&mut q);
        advance(&mut q);
        assert!(matches!(q.mode(), Mode::Screen { .. }));
        q.act(&[Action::Return(renrs::Value::Str("ok".into()))]);
        assert_eq!(text(&q), "dos 2 ok");
    }

    #[test]
    fn modal_screen_blocks_until_return() {
        let mut p = presenter(PANTALLAS);
        start(&mut p);
        advance(&mut p);
        assert!(matches!(p.mode(), Mode::Screen { name, .. } if name == "elegir"));
        assert!(p.blocked());
        p.update(0.0, true, true);
        assert!(matches!(p.mode(), Mode::Screen { .. }), "los clics no la saltan");
        assert_eq!(p.views().len(), 2, "se dibuja la llamada encima de la mostrada");
        assert!(p.rollback(), "se puede retroceder desde ella");
        assert_eq!(text(&p), "uno 0");
    }

    #[test]
    fn jump_from_shown_screen_jumps_and_hide_removes_it() {
        let mut p = presenter(PANTALLAS);
        start(&mut p);
        p.act(&[Action::Hide("hud".into())]);
        assert!(p.views().is_empty());
        advance(&mut p);
        p.act(&[Action::Return(renrs::Value::None)]);
        advance(&mut p);
        assert_eq!(text(&p), "tres");
        p.act(&[Action::Jump("otro".into())]);
        assert_eq!(text(&p), "otro");
    }

    #[test]
    fn reload_drops_missing_screens() {
        let mut p = presenter(PANTALLAS);
        start(&mut p);
        assert_eq!(p.views().len(), 1);
        p.reload(Engine::from_source("default n = 0\nlabel start:\n    \"uno [n]\"\n").unwrap());
        p.update(0.0, false, false);
        assert!(p.views().is_empty());
    }

    #[test]
    fn own_screen_choice_chooses_like_the_menu() {
        let src = "screen choice(items):\n    vbox:\n        for i in items:\n            textbutton i.caption action i.action\nlabel start:\n    menu:\n        \"a\":\n            \"elegiste a\"\n        \"b\":\n            \"elegiste b\"\n";
        let mut p = presenter(src);
        start(&mut p);
        let actions = p.choice_view().unwrap().buttons()[1].actions.clone();
        p.act(&actions);
        assert!(matches!(p.mode(), Mode::Say { d, .. } if d.text == "elegiste b"));
        assert!(p.choice_view().is_none(), "fuera de un menú no hay opciones");
    }
}

#[cfg(test)]
mod expression_tests {
    use super::*;

    #[test]
    fn expression_only_changes_visible_sprite_and_fast_is_not_rewritten() {
        let src = "define e = Character(\"E\", image=\"eva\")\nlabel start:\n    e feliz \"a\"\n    show eva\n    e triste \"b\"\n    extend \"cd\"\n";
        let mut p = Presenter::new(renrs::Engine::from_source(src).unwrap());
        p.update(0.0, false, false);
        assert!(p.scene.sprites.is_empty());
        for _ in 0..20 {
            if matches!(&p.mode, Mode::Say { d, .. } if d.text.ends_with("cd")) {
                break;
            }
            p.update(1.0, true, false);
        }
        assert_eq!(p.scene.sprites[0].attrs, ["triste"]);
        assert!(matches!(&p.mode, Mode::Say { shown, .. } if *shown == 1.0));
    }
}
