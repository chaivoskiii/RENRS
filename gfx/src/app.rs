//! Application screens (main menu, pause, save, load, settings) and what each
//! button does. It does not depend on macroquad, so it is tested without a window.

use crate::history;
use crate::present::{Mode, Presenter};
use crate::saves::{self, Slot};
use crate::settings::{self, Settings};
use renrs::project::PERSISTENT_FILE;
use renrs::richtext;
use renrs::screen::Action as ScreenAction;
use renrs::Value;
use std::collections::HashMap;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Screen {
    Main,
    Playing,
    Pause,
    Save,
    Load,
    Settings,
    History,
    /// Gallery (page number).
    Gallery(usize),
    /// One gallery image on the full screen.
    Picture(usize),
    Confirm(Danger),
}

/// Images per gallery page.
const PER_PAGE: usize = 5;
const SEEN_FILE: &str = "leidos.txt";

/// Actions that lose unsaved progress (or overwrite a save).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Danger {
    ToMain,
    Quit,
    Overwrite(Slot),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Action {
    NewGame,
    Continue,
    Resume,
    Open(Screen),
    Save(Slot),
    Load(Slot),
    Setting(usize),
    Confirmed(Danger),
    Back,
}

fn menu_action(a: &ScreenAction) -> Option<Action> {
    match a {
        ScreenAction::Start => Some(Action::NewGame),
        ScreenAction::ShowMenu(m) if m == "load" => Some(Action::Open(Screen::Load)),
        ScreenAction::ShowMenu(m) if m == "history" => Some(Action::Open(Screen::History)),
        ScreenAction::ShowMenu(m) if m == "gallery" => Some(Action::Open(Screen::Gallery(0))),
        ScreenAction::ShowMenu(_) => Some(Action::Open(Screen::Settings)),
        ScreenAction::Quit => Some(Action::Confirmed(Danger::Quit)),
        _ => None,
    }
}

pub struct App {
    pub presenter: Presenter,
    pub settings: Settings,
    pub screen: Screen,
    /// Selected button in the current menu screen.
    pub cursor: usize,
    /// Short message ("Game saved") and seconds it has left.
    pub notice: Option<(String, f32)>,
    pub quit: bool,
    /// How many entries we went up in the history from the newest.
    pub log_scroll: usize,
    /// From where Save/Load/Settings was opened.
    from: Screen,
    dir: PathBuf,
    title: String,
    /// (idioma, traducciones) disponibles.
    languages: Vec<(String, HashMap<String, String>)>,
    /// 0 = script language; `n` = `languages[n - 1]`.
    language: usize,
}

impl App {
    pub fn new(mut presenter: Presenter, title: String, root: PathBuf) -> App {
        let dir = root.join("saves");
        if let Ok(data) = std::fs::read_to_string(dir.join(PERSISTENT_FILE)) {
            presenter.load_persistent(&data);
        }
        if let Ok(data) = std::fs::read_to_string(dir.join(SEEN_FILE)) {
            presenter.seen = data.lines().map(String::from).collect();
        }
        let settings =
            std::fs::read_to_string(dir.join("ajustes.txt")).map(|t| Settings::decode(&t)).unwrap_or_default();
        let mut app = App {
            presenter,
            settings,
            screen: Screen::Main,
            cursor: 0,
            notice: None,
            quit: false,
            log_scroll: 0,
            from: Screen::Main,
            dir,
            title,
            languages: Vec::new(),
            language: 0,
        };
        app.apply_settings();
        app
    }

    fn apply_settings(&mut self) {
        self.presenter.chars_per_sec = self.settings.chars_per_sec();
        self.presenter.auto_delay = self.settings.auto_delay();
        self.presenter.skip_all = self.settings.skip_all;
    }

    fn save_settings(&mut self) {
        self.apply_settings();
        if let Err(e) = saves::write_atomic(&self.dir.join("ajustes.txt"), &self.settings.encode()) {
            self.say(e);
        }
    }

    /// Registers the project translations and recovers the chosen language.
    pub fn set_languages(&mut self, languages: Vec<(String, HashMap<String, String>)>) {
        let chosen = std::fs::read_to_string(self.dir.join("idioma.txt")).unwrap_or_default();
        self.language = languages.iter().position(|(n, _)| n == chosen.trim()).map_or(0, |i| i + 1);
        self.languages = languages;
        self.apply_language();
    }

    fn apply_language(&mut self) {
        let table = self.language.checked_sub(1).and_then(|i| self.languages.get(i));
        self.presenter.set_translations(table.map(|l| l.1.clone()).unwrap_or_default());
    }

    fn change_language(&mut self, delta: i32) {
        let n = self.languages.len() as i32 + 1;
        self.language = (self.language as i32 + delta).rem_euclid(n) as usize;
        self.apply_language();
        let name = self.language.checked_sub(1).map_or("", |i| self.languages[i].0.as_str());
        if let Err(e) = saves::write_atomic(&self.dir.join("idioma.txt"), name) {
            self.say(e);
        }
    }

    /// Images of `define config.gallery = [..]`.
    pub fn gallery(&self) -> Vec<String> {
        match self.presenter.initial_var("config.gallery") {
            Some(Value::List(v)) => v.iter().map(ToString::to_string).collect(),
            _ => Vec::new(),
        }
    }

    pub fn say(&mut self, msg: impl Into<String>) {
        self.notice = Some((msg.into(), 3.0));
    }

    /// Opens the dialogue history.
    pub fn show_history(&mut self) {
        self.perform(Action::Open(Screen::History));
    }

    /// Positive = towards the oldest.
    pub fn scroll_history(&mut self, delta: isize) {
        let last = self.presenter.log().len().saturating_sub(1);
        self.log_scroll = self.log_scroll.saturating_add_signed(delta).min(last);
    }

    pub fn tick(&mut self, dt: f32) {
        if std::mem::take(&mut self.presenter.seen_changed) {
            let data: Vec<&str> = self.presenter.seen.iter().map(String::as_str).collect();
            if let Err(e) = saves::write_atomic(&self.dir.join(SEEN_FILE), &data.join("\n")) {
                self.say(e);
            }
        }
        if let Some(data) = self.presenter.take_persistent() {
            if let Err(e) = saves::write_atomic(&self.dir.join(PERSISTENT_FILE), &data) {
                self.say(e);
            }
        }
        if let Some((_, t)) = &mut self.notice {
            *t -= dt;
            if *t <= 0.0 {
                self.notice = None;
            }
        }
    }

    pub fn heading(&self) -> &str {
        match self.screen {
            Screen::Main => &self.title,
            Screen::Playing => "",
            Screen::Pause => "Pause",
            Screen::Save => "Save game",
            Screen::Load => "Load game",
            Screen::Settings => "Settings",
            Screen::History => "History",
            Screen::Gallery(_) => "Gallery",
            Screen::Picture(_) => "",
            Screen::Confirm(Danger::ToMain) => "Go back to the main menu?",
            Screen::Confirm(Danger::Quit) => "Quit the game?",
            Screen::Confirm(Danger::Overwrite(_)) => "Overwrite the save?",
        }
    }

    /// Buttons of the current screen: text and action (`None` = disabled).
    pub fn buttons(&self) -> Vec<(String, Option<Action>)> {
        let b = |s: &str, a: Action| (s.to_string(), Some(a));
        let slot = |s: Slot, load: bool| match saves::info(&s.path(&self.dir)) {
            Some(i) => (
                format!("{} · {} · {}", s.title(), saves::ago(i.modified), i.preview),
                Some(if load { Action::Load(s) } else { Action::Save(s) }),
            ),
            None => (format!("{} · empty", s.title()), (!load).then_some(Action::Save(s))),
        };
        match self.screen {
            Screen::Playing => Vec::new(),
            Screen::Main if self.custom_main_menu() => self.screen_buttons(),
            Screen::Main => {
                let mut v = vec![b("New game", Action::NewGame)];
                if saves::newest(&self.dir).is_some() {
                    v.push(b("Continue", Action::Continue));
                }
                v.push(b("Load", Action::Open(Screen::Load)));
                if !self.gallery().is_empty() {
                    v.push(b("Gallery", Action::Open(Screen::Gallery(0))));
                }
                v.push(b("Settings", Action::Open(Screen::Settings)));
                v.push(b("Quit", Action::Confirmed(Danger::Quit)));
                v
            }
            Screen::Pause => {
                let can_save = self.presenter.checkpoint().is_some();
                vec![
                    b("Keep playing", Action::Resume),
                    b("History", Action::Open(Screen::History)),
                    ("Save".into(), can_save.then_some(Action::Open(Screen::Save))),
                    b("Load", Action::Open(Screen::Load)),
                    b("Settings", Action::Open(Screen::Settings)),
                    b("Main menu", Action::Open(Screen::Confirm(Danger::ToMain))),
                    b("Quit", Action::Open(Screen::Confirm(Danger::Quit))),
                ]
            }
            Screen::Save => {
                (1..=saves::SLOTS).map(|n| slot(Slot::Num(n), false)).chain([b("Back", Action::Back)]).collect()
            }
            Screen::Load => Slot::all().map(|s| slot(s, true)).chain([b("Back", Action::Back)]).collect(),
            Screen::Settings => (0..settings::ROWS)
                .map(|i| (self.settings.label(i), Some(Action::Setting(i))))
                .chain((!self.languages.is_empty()).then(|| {
                    let name = self.language.checked_sub(1).map_or("original", |i| self.languages[i].0.as_str());
                    (format!("Language: {name}"), Some(Action::Setting(settings::ROWS)))
                }))
                .chain([b("Back", Action::Back)])
                .collect(),
            Screen::History | Screen::Picture(_) => vec![b("Back", Action::Back)],
            Screen::Gallery(page) => {
                let all = self.gallery();
                let mut v: Vec<_> = all
                    .iter()
                    .enumerate()
                    .skip(page * PER_PAGE)
                    .take(PER_PAGE)
                    .map(|(i, name)| {
                        let open = self.presenter.seen.contains(&format!("img:{name}"));
                        let label = if open { name.clone() } else { "???".to_string() };
                        (label, open.then_some(Action::Open(Screen::Picture(i))))
                    })
                    .collect();
                if all.len() > PER_PAGE {
                    let next = (page + 1) % all.len().div_ceil(PER_PAGE);
                    v.push(b("More images", Action::Open(Screen::Gallery(next))));
                }
                v.push(b("Back", Action::Back));
                v
            }
            Screen::Confirm(d) => vec![b("No", Action::Back), b("Yes", Action::Confirmed(d))],
        }
    }

    /// Does the project have its own `screen main_menu` and can you start playing with it?
    pub fn custom_main_menu(&self) -> bool {
        self.presenter
            .standard_view("main_menu")
            .is_some_and(|v| v.buttons().iter().any(|b| b.actions.contains(&ScreenAction::Start)))
    }

    fn screen_buttons(&self) -> Vec<(String, Option<Action>)> {
        let view = self.presenter.standard_view("main_menu");
        let buttons = view.iter().flat_map(|v| v.buttons());
        buttons.map(|b| (b.text.clone(), b.actions.iter().find_map(menu_action))).collect()
    }

    /// `ShowMenu` and `Quit` of a screen button during the game (e.g. in `say`).
    /// Returns `false` if the actions are not menu actions.
    pub fn run_menu_action(&mut self, actions: &[ScreenAction]) -> bool {
        match actions.iter().find_map(menu_action) {
            Some(Action::Confirmed(Danger::Quit)) => self.perform(Action::Open(Screen::Confirm(Danger::Quit))),
            Some(action) => self.perform(action),
            None => return false,
        }
        true
    }

    /// Skips the main menu and starts playing at `label`.
    pub fn start_at(&mut self, label: &str) -> Result<(), String> {
        self.presenter.start_at(label)?;
        self.go(Screen::Playing);
        Ok(())
    }

    fn go(&mut self, screen: Screen) {
        self.screen = screen;
        self.cursor = 0;
    }

    pub fn move_cursor(&mut self, delta: i32) {
        let n = self.buttons().len() as i32;
        if n > 0 {
            self.cursor = (self.cursor as i32 + delta).rem_euclid(n) as usize;
        }
    }

    /// Opens the pause menu.
    pub fn pause(&mut self) {
        self.go(Screen::Pause);
    }

    /// Esc or right click inside a menu.
    pub fn back(&mut self) {
        match self.screen {
            Screen::Main | Screen::Playing => {}
            Screen::Pause => self.go(Screen::Playing),
            Screen::Save | Screen::Load | Screen::Settings | Screen::History | Screen::Gallery(_) => {
                let from = self.from;
                self.go(from);
            }
            Screen::Picture(i) => self.go(Screen::Gallery(i / PER_PAGE)),
            Screen::Confirm(Danger::Overwrite(_)) => self.go(Screen::Save),
            Screen::Confirm(_) => self.go(Screen::Pause),
        }
    }

    /// Left/right in settings.
    pub fn adjust(&mut self, delta: i32) {
        if self.screen == Screen::Settings && self.cursor == settings::ROWS && !self.languages.is_empty() {
            self.change_language(delta);
        } else if self.screen == Screen::Settings && self.cursor < settings::ROWS {
            self.settings.adjust(self.cursor, delta);
            self.save_settings();
        }
    }

    pub fn toggle_fullscreen(&mut self) {
        self.settings.adjust(4, 1);
        self.save_settings();
    }

    /// Presses button `i`.
    pub fn activate(&mut self, i: usize) {
        let Some((_, Some(action))) = self.buttons().get(i).cloned() else { return };
        self.perform(action);
    }

    fn perform(&mut self, action: Action) {
        match action {
            Action::NewGame => {
                self.presenter.new_game();
                self.go(Screen::Playing);
            }
            Action::Continue => {
                if let Some(s) = saves::newest(&self.dir) {
                    self.load(s);
                }
            }
            Action::Resume => self.go(Screen::Playing),
            Action::Open(s) => {
                // Changing page or leaving an image does not change where the gallery goes back to.
                let enters_gallery =
                    matches!(s, Screen::Gallery(_)) && !matches!(self.screen, Screen::Gallery(_) | Screen::Picture(_));
                if enters_gallery || matches!(s, Screen::Save | Screen::Load | Screen::Settings | Screen::History) {
                    self.from = self.screen;
                }
                self.log_scroll = 0;
                self.go(s);
            }
            Action::Save(s) if s.path(&self.dir).is_file() => self.go(Screen::Confirm(Danger::Overwrite(s))),
            Action::Save(s) => self.save(s),
            Action::Load(s) => self.load(s),
            Action::Setting(row) if row == settings::ROWS => self.change_language(1),
            Action::Setting(row) => {
                self.settings.adjust(row, 1);
                self.save_settings();
            }
            Action::Confirmed(Danger::Quit) => self.quit = true,
            Action::Confirmed(Danger::ToMain) => self.return_to_main(),
            Action::Confirmed(Danger::Overwrite(s)) => self.save(s),
            Action::Back => self.back(),
        }
    }

    pub fn return_to_main(&mut self) {
        self.presenter.stop_music();
        self.go(Screen::Main);
    }

    /// Saves the current point (from the menu or with the quick key) and returns to the game.
    pub fn save(&mut self, slot: Slot) {
        let Some(cp) = self.presenter.checkpoint() else {
            self.say("You cannot save now");
            return;
        };
        let preview = match self.presenter.mode() {
            Mode::Say { d, rich, .. } => match &d.who {
                Some(w) => format!("{w}: {}", rich.text()),
                None => rich.text(),
            },
            Mode::Menu { options, .. } => format!("Choice: {}", richtext::plain(&options[0])),
            Mode::Input { prompt, .. } => richtext::plain(prompt),
            _ => String::new(),
        };
        let preview: String = preview.replace('\n', " ").chars().take(40).collect();
        let data = saves::encode(cp, &preview) + &history::encode(&self.presenter.past_log());
        match saves::write_atomic(&slot.path(&self.dir), &data) {
            Ok(()) => {
                self.go(Screen::Playing);
                self.say(format!("Game saved ({})", slot.title()));
            }
            Err(e) => self.say(e),
        }
    }

    /// Loads a slot; if it fails it stays where it was and explains it.
    pub fn load(&mut self, slot: Slot) {
        let path = slot.path(&self.dir);
        if !path.is_file() {
            self.say("There is no saved game in that slot");
            return;
        }
        let loaded = saves::read(&path).and_then(|(cp, log)| {
            self.presenter.load(&cp)?;
            self.presenter.set_past_log(log);
            Ok(())
        });
        match loaded {
            Ok(()) => {
                self.go(Screen::Playing);
                self.say("Game loaded");
            }
            Err(e) => self.say(e),
        }
    }
}

#[cfg(test)]
mod custom_menu_tests {
    use super::*;
    use renrs::Engine;

    fn app(screens: &str) -> App {
        let src = format!("{screens}label start:\n    \"hola\"\n");
        let presenter = Presenter::new(Engine::from_source(&src).unwrap());
        App::new(presenter, "t".into(), std::env::temp_dir().join("renrs-sin-partidas"))
    }

    #[test]
    fn own_main_menu_and_fallback() {
        let mut a = app("screen main_menu:\n    vbox:\n        textbutton \"Opciones\" action ShowMenu(\"preferences\")\n        textbutton \"Jugar\" action Start()\n");
        assert!(a.custom_main_menu());
        assert_eq!(a.buttons()[0].1, Some(Action::Open(Screen::Settings)));
        a.activate(1);
        assert_eq!(a.screen, Screen::Playing);
        // Without `Start()` you could not play: the engine menu is used.
        let a = app("screen main_menu:\n    text \"x\"\n");
        assert!(!a.custom_main_menu());
        assert_eq!(a.buttons()[0].0, "New game");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use renrs::Engine;

    const SRC: &str = "default n = 0\nlabel start:\n    scene bg a\n    show eileen feliz at right\n    play music \"m.ogg\"\n    \"uno\"\n    $ n += 5\n    \"dos [n]\"\n    \"tres\"\n";

    fn app(name: &str) -> App {
        let root = std::env::temp_dir().join(format!("renrs-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        open(root)
    }

    fn open(root: PathBuf) -> App {
        App::new(Presenter::new(Engine::from_source(SRC).unwrap()), "Juego".into(), root)
    }

    fn press(a: &mut App, label: &str) {
        let i = a.buttons().iter().position(|(t, _)| t.starts_with(label));
        a.activate(i.unwrap_or_else(|| panic!("no está '{label}': {:?}", a.buttons())));
    }

    fn advance(a: &mut App) {
        a.presenter.update(0.0, true, false);
        a.presenter.update(0.0, true, false);
    }

    fn text(a: &App) -> String {
        match a.presenter.mode() {
            Mode::Say { d, .. } => d.text.clone(),
            m => format!("{m:?}"),
        }
    }

    #[test]
    fn save_close_and_continue() {
        let mut a = app("continuar");
        assert!(!a.buttons().iter().any(|(t, _)| t == "Continue"));
        press(&mut a, "New game");
        a.presenter.update(0.0, false, false);
        advance(&mut a);
        a.pause();
        press(&mut a, "Save");
        press(&mut a, "Slot 2");
        assert_eq!(a.screen, Screen::Playing);
        let root = a.dir.parent().unwrap().to_path_buf();

        let mut b = open(root.clone());
        press(&mut b, "Continue");
        assert_eq!(b.screen, Screen::Playing);
        assert_eq!(text(&b), "dos 5");
        assert_eq!(b.presenter.scene().bg.as_deref(), Some("bg a"));
        assert_eq!(b.presenter.scene().sprites[0].key, "eileen feliz");
        assert_eq!(b.presenter.scene().sprites[0].xalign, 1.0);
        assert_eq!(b.presenter.take_audio().len(), 1, "reanuda la música");

        // Overwriting asks to confirm and "No" does not touch the file.
        advance(&mut b);
        b.pause();
        press(&mut b, "Save");
        press(&mut b, "Slot 2");
        assert_eq!(b.screen, Screen::Confirm(Danger::Overwrite(Slot::Num(2))));
        press(&mut b, "No");
        assert_eq!(b.screen, Screen::Save);
        b.load(Slot::Num(2));
        assert_eq!(text(&b), "dos 5");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn broken_save_warns_without_breaking() {
        let mut a = app("rota");
        saves::write_atomic(&Slot::Quick.path(&a.dir), "basura").unwrap();
        press(&mut a, "Continue");
        assert_eq!(a.screen, Screen::Main);
        assert!(a.notice.is_some());
        let _ = std::fs::remove_dir_all(a.dir.parent().unwrap());
    }

    #[test]
    fn settings_apply_and_are_remembered() {
        let mut a = app("ajustes");
        press(&mut a, "Settings");
        press(&mut a, "Text speed");
        a.cursor = 2;
        a.adjust(-1);
        assert_eq!(a.presenter.chars_per_sec, 110.0);
        a.back();
        assert_eq!(a.screen, Screen::Main);
        let b = open(a.dir.parent().unwrap().to_path_buf());
        assert_eq!(b.settings, a.settings);
        assert_eq!(b.settings.volumes(), (0.9, 1.0));
        assert_eq!(Settings::decode("speed=99\nbasura\nmusic=x").chars_per_sec(), 1.0e9);
        let _ = std::fs::remove_dir_all(a.dir.parent().unwrap());
    }

    #[test]
    fn history_goes_in_save_and_persistent_in_its_file() {
        let mut a = app("historial");
        let root = a.dir.parent().unwrap().to_path_buf();
        press(&mut a, "New game");
        a.presenter.update(0.0, false, false);
        advance(&mut a);
        a.save(Slot::Quick);
        let mut b = open(root.clone());
        b.load(Slot::Quick);
        let texts: Vec<String> = b.presenter.log().into_iter().map(|e| e.text).collect();
        assert_eq!(texts, ["uno", "dos 5"]);
        b.pause();
        press(&mut b, "History");
        b.scroll_history(10);
        assert_eq!(b.log_scroll, 1);
        b.back();
        assert_eq!(b.screen, Screen::Pause);

        let src = "label start:\n    $ persistent.visto = True\n    \"x\"\n";
        let game = || Presenter::new(Engine::from_source(src).unwrap());
        let mut c = App::new(game(), "t".into(), root.clone());
        press(&mut c, "New game");
        c.presenter.update(0.0, false, false);
        c.tick(0.0);
        let saved = std::fs::read_to_string(root.join("saves").join(PERSISTENT_FILE)).unwrap();
        assert!(saved.contains("persistent.visto\tb\ttrue"), "{saved}");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn quit_and_main_menu_ask_to_confirm() {
        let mut a = app("salir");
        press(&mut a, "New game");
        a.pause();
        press(&mut a, "Quit");
        assert!(!a.quit);
        a.back();
        press(&mut a, "Main menu");
        press(&mut a, "Yes");
        assert_eq!(a.screen, Screen::Main);
    }
}

#[cfg(test)]
mod nuevas_funciones_tests {
    use super::*;
    use crate::present::{AudioCmd, Mode};
    use renrs::Engine;

    const SRC: &str = "define n = Character(None, kind=nvl)\ndefine config.gallery = [\"bg a\", \"bg b\"]\nlabel start:\n    scene bg a\n    voice \"v.ogg\"\n    n \"uno\"\n    n \"dos\"\n    nvl clear\n    n \"tres\"\n";

    fn app(name: &str) -> App {
        let root = std::env::temp_dir().join(format!("renrs-nuevo-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        App::new(Presenter::new(Engine::from_source(SRC).unwrap()), "t".into(), root)
    }

    fn text(a: &App) -> String {
        match a.presenter.mode() {
            Mode::Say { d, .. } => d.text.clone(),
            m => format!("{m:?}"),
        }
    }

    fn advance(a: &mut App) {
        a.presenter.update(0.0, true, false);
        a.presenter.update(0.0, true, false);
    }

    #[test]
    fn nvl_piles_up_is_saved_and_voice_stops() {
        let mut a = app("nvl");
        a.activate(0);
        a.presenter.update(0.0, false, false);
        assert!(a.presenter.scene().nvl.is_empty());
        a.presenter.take_audio();
        advance(&mut a);
        assert_eq!(text(&a), "dos");
        assert_eq!(a.presenter.scene().nvl[0].text, "uno");
        assert_eq!(a.presenter.take_audio(), [AudioCmd::Stop { channel: "voice".into(), fadeout: 0.0 }]);
        let cp = a.presenter.checkpoint().unwrap().clone();
        let back = saves::decode(&saves::encode(&cp, "")).unwrap();
        assert_eq!(back.scene, cp.scene);
        a.presenter.load(&back).unwrap();
        a.presenter.update(0.0, false, false);
        assert_eq!((text(&a).as_str(), a.presenter.scene().nvl.len()), ("dos", 1), "cargar no duplica");
        advance(&mut a);
        assert_eq!(text(&a), "tres");
        assert!(a.presenter.scene().nvl.is_empty());
    }

    #[test]
    fn skip_only_read_text() {
        let mut a = app("saltar");
        a.presenter.skip_all = false;
        a.activate(0);
        a.presenter.update(0.0, false, false);
        for _ in 0..20 {
            a.presenter.update(1.0, false, true);
        }
        assert_eq!(text(&a), "uno", "lo nuevo no se salta");
        advance(&mut a);
        advance(&mut a);
        a.tick(0.0);
        a.presenter.new_game();
        a.presenter.update(0.0, false, false);
        for _ in 0..40 {
            a.presenter.update(1.0, false, true);
        }
        assert_ne!(text(&a), "uno", "lo ya leído sí");
    }

    #[test]
    fn gallery_unlocks_when_image_is_seen() {
        let mut a = app("galeria");
        a.perform(Action::Open(Screen::Gallery(0)));
        assert!(a.buttons()[0].1.is_none());
        a.back();
        a.activate(0);
        a.presenter.update(0.0, false, false);
        a.return_to_main();
        a.perform(Action::Open(Screen::Gallery(0)));
        assert_eq!(a.buttons()[0].0, "bg a");
        assert!(a.buttons()[1].1.is_none());
        a.activate(0);
        assert_eq!(a.screen, Screen::Picture(0));
        a.back();
        assert_eq!(a.screen, Screen::Gallery(0));
    }

    #[test]
    fn chosen_language_is_remembered() {
        let mut a = app("idioma");
        let tables = vec![("en".to_string(), HashMap::from([("uno".to_string(), "one".to_string())]))];
        a.set_languages(tables.clone());
        a.change_language(1);
        a.presenter.new_game();
        a.screen = Screen::Playing;
        a.presenter.update(0.0, false, false);
        assert_eq!(text(&a), "one");
        let root = a.dir.parent().unwrap().to_path_buf();
        let mut b = App::new(Presenter::new(Engine::from_source(SRC).unwrap()), "t".into(), root);
        b.set_languages(tables);
        assert_eq!(b.language, 1);
    }
}

#[cfg(test)]
mod ataques_tests {
    use super::*;
    use renrs::Engine;

    fn start(name: &str, src: &str) -> App {
        let root = std::env::temp_dir().join(format!("renrs-ataque-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let mut a = App::new(Presenter::new(Engine::from_source(src).unwrap()), "t".into(), root);
        a.activate(0);
        a.presenter.update(0.0, false, false);
        a
    }

    #[test]
    fn extend_does_not_duplicate_nvl_line() {
        let mut a = start(
            "extend",
            "define n = Character(None, kind=nvl)\nlabel start:\n    n \"uno\"\n    extend \" dos\"\n    n \"tres\"\n",
        );
        for _ in 0..2 {
            a.presenter.update(0.0, true, false);
            a.presenter.update(0.0, true, false);
        }
        let page: Vec<&str> = a.presenter.scene().nvl.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(page.len(), 1, "{page:?}");
        assert_eq!(renrs::richtext::plain(page[0]), "uno dos");
    }

    #[test]
    fn changing_expression_unlocks_gallery() {
        let a = start(
            "expr",
            "define e = Character(\"E\", image=\"eva\")\nlabel start:\n    show eva\n    e feliz \"hola\"\n",
        );
        assert!(a.presenter.seen.contains("img:eva feliz"), "{:?}", a.presenter.seen);
    }
}

#[cfg(test)]
mod regresiones_tests {
    use super::*;
    use renrs::Engine;

    fn app(name: &str, src: &str) -> App {
        let root = std::env::temp_dir().join(format!("renrs-regr-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let mut a = App::new(Presenter::new(Engine::from_source(src).unwrap()), "t".into(), root);
        a.activate(0);
        a.presenter.update(0.0, false, false);
        a
    }

    #[test]
    fn gallery_opened_while_playing_returns_to_game() {
        let mut a = app("galeria", "define config.gallery = [\"bg a\"]\nlabel start:\n    scene bg a\n    \"x\"\n");
        assert!(a.run_menu_action(&[ScreenAction::ShowMenu("gallery".into())]));
        a.activate(0);
        a.back();
        assert_eq!(a.screen, Screen::Gallery(0));
        a.back();
        assert_eq!(a.screen, Screen::Playing);
    }

    #[test]
    fn voice_stops_when_returning_to_menu() {
        let mut a = app("voz", "label start:\n    voice \"v.ogg\"\n    \"x\"\n");
        a.presenter.take_audio();
        a.return_to_main();
        let stop = crate::present::AudioCmd::Stop { channel: "voice".into(), fadeout: 0.0 };
        assert!(a.presenter.take_audio().contains(&stop));
    }
}
