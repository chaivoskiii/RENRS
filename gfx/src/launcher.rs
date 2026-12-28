//! Project launcher: create, open, play, edit (external editor) and validate.
//! The logic ([`Launcher`]) is tested without a window; [`run`] only draws and reads input.

use crate::is_shortcut;
use crate::layout::{self, Stage};
use crate::render::Fonts;
use macroquad::prelude::*;
use renrs::project::THEMES;
use renrs::Project;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};

fn env_dir(var: &str) -> Option<PathBuf> {
    std::env::var_os(var).filter(|v| !v.is_empty()).map(PathBuf::from)
}

fn home() -> PathBuf {
    env_dir("HOME").or_else(|| env_dir("USERPROFILE")).unwrap_or_else(|| PathBuf::from("."))
}

/// Safe folder name made from the project name.
fn slug(name: &str) -> String {
    let s: String = name.trim().chars().map(|c| if c.is_alphanumeric() || c == '-' { c } else { '_' }).collect();
    s.trim_matches('_').to_string()
}

/// What a project card shows.
#[derive(Debug, Clone, PartialEq)]
pub struct Card {
    pub name: String,
    /// Date of the most recently changed script (empty if it cannot be read).
    pub date: String,
    /// Menu background or, if not, the first background of `images/`.
    pub thumbnail: Option<PathBuf>,
}

/// Year, month and day (UTC) from a number of days since 1970 (H. Hinnant's algorithm).
fn civil(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let (era, doe) = (z.div_euclid(146_097), z.rem_euclid(146_097));
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(month <= 2), month, day)
}

pub fn card(path: &Path) -> Card {
    let folder = || path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let Ok(project) = Project::open(path) else {
        return Card { name: folder(), date: "not found".into(), thumbnail: None };
    };
    let newest = project
        .sources()
        .unwrap_or_default()
        .iter()
        .filter_map(|s| std::fs::metadata(project.game.join(&s.name)).and_then(|m| m.modified()).ok())
        .max();
    let date = newest
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| {
            let (y, m, day) = civil((d.as_secs() / 86_400) as i64);
            format!("{day:02}/{m:02}/{y}")
        })
        .unwrap_or_default();
    let mut images: Vec<PathBuf> = std::fs::read_dir(project.game.join("images"))
        .map(|d| d.flatten().map(|e| e.path()).collect())
        .unwrap_or_default();
    images.sort();
    let stem = |p: &PathBuf| p.file_stem().and_then(|s| s.to_str()).unwrap_or_default().to_string();
    let thumbnail = images
        .iter()
        .find(|p| stem(p) == "main_menu")
        .or_else(|| images.iter().find(|p| stem(p).starts_with("bg")))
        .cloned();
    Card { name: project.name, date, thumbnail }
}

fn load_thumbnail(path: &Path) -> Option<Texture2D> {
    let image = crate::assets::decode(&std::fs::read(path).ok()?).ok()?;
    Some(Texture2D::from_image(&image))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Input {
    New,
    Open,
}

pub struct Launcher {
    /// File with one project per line.
    list_file: PathBuf,
    /// Where new projects are created.
    new_dir: PathBuf,
    pub projects: Vec<PathBuf>,
    pub selected: usize,
    pub messages: Vec<String>,
    /// Launched games that are still open.
    running: Vec<(PathBuf, Child)>,
    /// Theme of the next new project (index in `THEMES`).
    pub theme: usize,
}

impl Launcher {
    pub fn new(config_dir: PathBuf, new_dir: PathBuf) -> Launcher {
        let list_file = config_dir.join("proyectos.txt");
        let projects = std::fs::read_to_string(&list_file)
            .unwrap_or_default()
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(PathBuf::from)
            .collect();
        Launcher { list_file, new_dir, projects, selected: 0, messages: Vec::new(), running: Vec::new(), theme: 0 }
    }

    /// User folders (can be changed with `RENRS_CONFIG_DIR` and `RENRS_PROJECTS`).
    pub fn from_env() -> Launcher {
        let config = env_dir("RENRS_CONFIG_DIR").unwrap_or_else(|| {
            env_dir("APPDATA")
                .or_else(|| env_dir("XDG_CONFIG_HOME"))
                .unwrap_or_else(|| home().join(".config"))
                .join("renrs")
        });
        Launcher::new(config, env_dir("RENRS_PROJECTS").unwrap_or_else(|| home().join("renrs_projects")))
    }

    pub fn current(&self) -> Option<&Path> {
        self.projects.get(self.selected).map(PathBuf::as_path)
    }

    fn say(&mut self, msg: impl Into<String>) {
        self.messages = vec![msg.into()];
    }

    fn store(&mut self) {
        let text: String = self.projects.iter().map(|p| format!("{}\n", p.display())).collect();
        let dir = self.list_file.parent().map(Path::to_path_buf).unwrap_or_default();
        let result = std::fs::create_dir_all(dir).and_then(|_| std::fs::write(&self.list_file, text));
        if let Err(e) = result {
            self.messages.push(format!("Could not save the list of projects: {e}"));
        }
    }

    /// Puts it first in the list and selects it.
    fn remember(&mut self, path: PathBuf) {
        self.projects.retain(|p| p != &path);
        self.projects.insert(0, path);
        self.selected = 0;
        self.store();
    }

    pub fn create(&mut self, name: &str) {
        let folder = slug(name);
        if folder.is_empty() {
            return self.say("Write a name for the project");
        }
        let dir = self.new_dir.join(folder);
        match Project::create_with_theme(&dir, name, THEMES[self.theme]) {
            Ok(p) => {
                self.say(format!("Project '{}' created in {}", p.name, dir.display()));
                self.remember(dir);
            }
            Err(e) => self.say(e.to_string()),
        }
    }

    /// Adds an existing project (folder or `.rpy`). Does not change its files.
    pub fn open(&mut self, typed: &str) {
        // Windows "Copy as path" adds quotes.
        let typed = typed.trim().trim_matches('"');
        if typed.is_empty() {
            return self.say("Write or paste the path of a folder");
        }
        let mut path = PathBuf::from(typed);
        if path.is_relative() {
            path = std::env::current_dir().unwrap_or_default().join(path);
        }
        if path.exists() && !looks_like_project(&path) {
            return self.say("There is no project there: choose a folder with game/, proyecto.toml or .rpy files");
        }
        match Project::open(&path).and_then(|p| p.sources()) {
            Ok(files) => {
                self.say(format!("Opened: {} .rpy file(s)", files.len()));
                self.remember(path);
                self.check();
            }
            Err(e) => self.say(e.to_string()),
        }
    }

    pub fn remove(&mut self) {
        if self.selected < self.projects.len() {
            self.projects.remove(self.selected);
            self.selected = self.selected.min(self.projects.len().saturating_sub(1));
            self.say("Removed from the list (the files were not deleted)");
            self.store();
        }
    }

    /// Validates the selected project. `true` if it can be played.
    pub fn check(&mut self) -> bool {
        let Some(path) = self.current().map(Path::to_path_buf) else { return false };
        let checked = Project::open(&path).map_err(|e| vec![e.to_string()]).and_then(|p| {
            let mut warnings = p.check()?;
            warnings.extend(crate::theme::project_warnings(&p));
            Ok(warnings)
        });
        match checked {
            Ok(w) if w.is_empty() => {
                self.say("No errors and no warnings");
                true
            }
            Ok(w) => {
                self.messages = w.iter().map(|w| format!("Warning: {w}")).collect();
                true
            }
            Err(errors) => {
                self.messages = errors;
                false
            }
        }
    }

    /// Starts the game in another process: the launcher stays open.
    pub fn play(&mut self) {
        match std::env::current_exe() {
            Ok(exe) => self.play_with(&exe),
            Err(e) => self.say(format!("Could not start the game: {e}")),
        }
    }

    fn play_with(&mut self, exe: &Path) {
        let Some(path) = self.current().map(Path::to_path_buf) else { return };
        self.reap();
        if self.running.iter().any(|(p, _)| p == &path) {
            return self.say("That game is already open (F5 reloads the changes)");
        }
        if !self.check() {
            return;
        }
        match Command::new(exe).arg(&path).spawn() {
            Ok(child) => self.running.push((path, child)),
            Err(e) => self.say(format!("Could not start the game: {e}")),
        }
    }

    /// Forgets the games that were closed.
    fn reap(&mut self) {
        self.running.retain_mut(|(_, c)| matches!(c.try_wait(), Ok(None)));
    }

    /// Opens the visual editor in another window (one per project).
    pub fn visual_editor(&mut self) {
        let Some(path) = self.current().map(Path::to_path_buf) else { return };
        if path.is_file() {
            return self.say("The visual editor opens project folders, not a single .rpy");
        }
        self.reap();
        let key = path.join("#editor");
        if self.running.iter().any(|(p, _)| p == &key) {
            return self.say("The editor of that project is already open");
        }
        if let Err(e) = crate::editor::Editor::open(path.clone()) {
            return self.say(e);
        }
        match std::env::current_exe().and_then(|exe| Command::new(exe).arg("--editor").arg(&path).spawn()) {
            Ok(child) => {
                self.running.push((key, child));
                self.say("Editor open. Save with Ctrl+S; in the open game, F5 reloads");
            }
            Err(e) => self.say(format!("Could not open the editor: {e}")),
        }
    }

    /// Folder and zip to share the selected game.
    pub fn export(&mut self) {
        let Some(path) = self.current().map(Path::to_path_buf) else { return };
        let dest = self.new_dir.join("exportados");
        let result = std::env::current_exe()
            .map_err(|e| e.to_string())
            .and_then(|exe| crate::export::export(&path, &dest, &exe));
        match result {
            Ok(x) => {
                self.messages = vec![format!("Exported ({} files): {}", x.files, x.zip.display())];
                self.messages.extend(x.warnings.iter().map(|w| format!("Warning: {w}")));
            }
            Err(e) => self.say(e),
        }
    }

    /// External editor: `RENRS_EDITOR`, if not VS Code, if not the file explorer.
    pub fn edit(&mut self) -> Option<Child> {
        let path = self.current()?.to_path_buf();
        let editor = std::env::var("RENRS_EDITOR").ok().filter(|e| !e.is_empty());
        let code = if cfg!(windows) { "code.cmd" } else { "code" };
        match Command::new(editor.as_deref().unwrap_or(code)).arg(&path).spawn() {
            Ok(child) => {
                self.say("Editor open. While the game runs, F5 reloads the changes");
                Some(child)
            }
            Err(_) => {
                self.say("The editor was not found (set RENRS_EDITOR or install VS Code); the folder is opened");
                self.folder()
            }
        }
    }

    pub fn folder(&mut self) -> Option<Child> {
        let mut path = self.current()?.to_path_buf();
        if path.is_file() {
            path.pop();
        }
        let opener = if cfg!(windows) {
            "explorer"
        } else if cfg!(target_os = "macos") {
            "open"
        } else {
            "xdg-open"
        };
        // The Windows explorer does not understand `/` slashes.
        let target =
            if cfg!(windows) { path.display().to_string().replace('/', "\\") } else { path.display().to_string() };
        Command::new(opener)
            .arg(target)
            .spawn()
            .map_err(|e| self.say(format!("Could not open {}: {e}", path.display())))
            .ok()
    }
}

/// Characters per line and visible lines of the message panel.
const WRAP: usize = 100;
const LINES: usize = 3;
/// Cards per row, and their size.
const COLS: usize = 3;
const CARD: (f32, f32) = (264.0, 222.0);

fn looks_like_project(path: &Path) -> bool {
    let is_rpy = |p: &Path| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("rpy"));
    if path.is_file() {
        return is_rpy(path);
    }
    path.join("game").is_dir()
        || path.join(renrs::project::MANIFEST).is_file()
        || std::fs::read_dir(path).is_ok_and(|d| d.flatten().any(|e| is_rpy(&e.path())))
}

/// Splits messages into lines without losing text (cuts at spaces if it can).
fn wrap(messages: &[String], width: usize) -> Vec<String> {
    let mut out = Vec::new();
    for message in messages {
        let mut rest: Vec<char> = message.chars().collect();
        while rest.len() > width {
            let cut = rest[..width].iter().rposition(|c| *c == ' ').map_or(width, |i| i + 1);
            out.push(rest.drain(..cut).collect());
        }
        out.push(rest.into_iter().collect());
    }
    out
}

fn text(fonts: &Fonts, st: &Stage, s: &str, x: f32, y: f32, size: f32, color: Color) {
    let params =
        TextParams { font: Some(&fonts.regular), font_size: st.sz(size).max(8.0) as u16, color, ..Default::default() };
    draw_text_ex(s, st.sx(x), st.sy(y), params);
}

/// Cuts from the left until it fits in `max` units (the end of a path stays visible).
fn tail(fonts: &Fonts, st: &Stage, s: &str, size: f32, max: f32) -> String {
    let px = st.sz(size).max(8.0) as u16;
    let fits = |t: &str| measure_text(t, Some(&fonts.regular), px, 1.0).width <= st.sz(max);
    if fits(s) {
        return s.to_string();
    }
    let mut rest = s.chars();
    while rest.next().is_some() {
        let short = format!("…{}", rest.as_str());
        if fits(&short) {
            return short;
        }
    }
    "…".to_string()
}

/// Cuts from the right until it fits.
fn tail_end(fonts: &Fonts, st: &Stage, s: &str, size: f32, max: f32) -> String {
    let px = st.sz(size).max(8.0) as u16;
    let fits = |t: &str| measure_text(t, Some(&fonts.regular), px, 1.0).width <= st.sz(max);
    if fits(s) {
        return s.to_string();
    }
    let mut short = s.to_string();
    while short.pop().is_some() && !fits(&format!("{short}…")) {}
    format!("{short}…")
}

fn button(fonts: &Fonts, st: &Stage, label: &str, r: (f32, f32, f32, f32)) -> bool {
    let screen = (st.sx(r.0), st.sy(r.1), st.sz(r.2), st.sz(r.3));
    let (mx, my) = mouse_position();
    let hover = layout::contains(screen, mx, my);
    let bg = if hover { Color::new(0.24, 0.40, 0.68, 1.0) } else { Color::new(0.18, 0.19, 0.27, 1.0) };
    draw_rectangle(screen.0, screen.1, screen.2, screen.3, bg);
    text(fonts, st, label, r.0 + 18.0, r.1 + r.3 * 0.66, 22.0, WHITE);
    hover && is_mouse_button_pressed(MouseButton::Left)
}

pub async fn run(fonts: Fonts, mut launcher: Launcher) {
    let mut input: Option<(Input, String)> = None;
    let mut children: Vec<Child> = Vec::new();
    let mut shown: Vec<String> = Vec::new();
    let mut scroll = 0usize;
    type Stamp = Option<(PathBuf, Option<std::time::SystemTime>)>;
    let mut cards: std::collections::HashMap<PathBuf, (Card, Stamp)> = Default::default();
    // Thumbnails are only decoded if the file changes.
    let mut thumbnails: std::collections::HashMap<Stamp, Option<Texture2D>> = Default::default();
    let mut checked = get_time();
    let grey = Color::new(0.65, 0.67, 0.75, 1.0);
    loop {
        children.retain_mut(|c| matches!(c.try_wait(), Ok(None)));
        launcher.reap();
        clear_background(Color::new(0.09, 0.09, 0.13, 1.0));
        let st = Stage::fit(screen_width(), screen_height());
        text(&fonts, &st, "renrs · Projects", 60.0, 70.0, 40.0, WHITE);

        if let Some((kind, mut typed)) = input.take() {
            let title = match kind {
                Input::New => "Name of the new project",
                Input::Open => "Path of the project folder (Ctrl+V to paste)",
            };
            text(&fonts, &st, title, 60.0, 250.0, 26.0, WHITE);
            draw_rectangle(st.sx(60.0), st.sy(280.0), st.sz(1160.0), st.sz(56.0), Color::new(0.16, 0.17, 0.23, 1.0));
            text(&fonts, &st, &format!("{}_", tail(&fonts, &st, &typed, 24.0, 1100.0)), 78.0, 318.0, 24.0, WHITE);
            let ctrl = is_key_down(KeyCode::LeftControl) || is_key_down(KeyCode::RightControl);
            let alt = is_key_down(KeyCode::LeftAlt) || is_key_down(KeyCode::RightAlt);
            let shortcut = is_shortcut(ctrl, alt);
            if shortcut && is_key_pressed(KeyCode::V) {
                if let Some(clip) = macroquad::miniquad::window::clipboard_get() {
                    typed.extend(clip.chars().filter(|c| !c.is_control()));
                }
            }
            while let Some(c) = get_char_pressed() {
                if !shortcut && !c.is_control() && !('\u{e000}'..='\u{f8ff}').contains(&c) {
                    typed.push(c);
                }
            }
            if is_key_pressed(KeyCode::Backspace) {
                typed.pop();
            }
            let ok =
                button(&fonts, &st, "Accept (Enter)", (60.0, 370.0, 240.0, 50.0)) || is_key_pressed(KeyCode::Enter);
            let cancel =
                button(&fonts, &st, "Cancel (Esc)", (320.0, 370.0, 240.0, 50.0)) || is_key_pressed(KeyCode::Escape);
            if kind == Input::New {
                text(&fonts, &st, "Interface theme", 60.0, 470.0, 22.0, grey);
                for (i, name) in THEMES.iter().enumerate() {
                    let x = 60.0 + i as f32 * 200.0;
                    if button(&fonts, &st, name, (x, 486.0, 180.0, 48.0)) {
                        launcher.theme = i;
                    }
                    if launcher.theme == i {
                        draw_rectangle(
                            st.sx(x),
                            st.sy(528.0),
                            st.sz(180.0),
                            st.sz(6.0),
                            Color::new(0.45, 0.70, 1.0, 1.0),
                        );
                    }
                }
            }
            if ok {
                match kind {
                    Input::New => launcher.create(&typed),
                    Input::Open => launcher.open(&typed),
                }
            } else if !cancel {
                input = Some((kind, typed));
            }
        } else {
            // Throws away what was typed outside a text box.
            while get_char_pressed().is_some() {}
            if launcher.projects.is_empty() {
                text(&fonts, &st, "There are no projects yet: create one or open a folder.", 60.0, 150.0, 24.0, grey);
            }
            // Read again every few seconds to show the editor changes.
            if get_time() - checked > 3.0 {
                cards.clear();
                checked = get_time();
            }
            let first_row = (launcher.selected / COLS).saturating_sub(1);
            for i in (first_row * COLS..launcher.projects.len()).take(2 * COLS) {
                let path = launcher.projects[i].clone();
                let (info, stamp) = cards.entry(path.clone()).or_insert_with(|| {
                    let info = card(&path);
                    let stamp = info
                        .thumbnail
                        .clone()
                        .map(|p| (p.clone(), std::fs::metadata(p).and_then(|m| m.modified()).ok()));
                    (info, stamp)
                });
                let thumbnail = thumbnails
                    .entry(stamp.clone())
                    .or_insert_with(|| stamp.as_ref().and_then(|s| load_thumbnail(&s.0)));
                let x = 60.0 + (i % COLS) as f32 * (CARD.0 + 14.0);
                let y = 100.0 + (i / COLS - first_row) as f32 * (CARD.1 + 14.0);
                if button(&fonts, &st, "", (x, y, CARD.0, CARD.1)) {
                    launcher.selected = i;
                    launcher.messages.clear();
                }
                let area = (st.sx(x + 8.0), st.sy(y + 8.0), st.sz(CARD.0 - 16.0), st.sz(140.0));
                match thumbnail {
                    Some(t) => {
                        let params = DrawTextureParams { dest_size: Some(vec2(area.2, area.3)), ..Default::default() };
                        draw_texture_ex(t, area.0, area.1, WHITE, params);
                    }
                    None => {
                        draw_rectangle(area.0, area.1, area.2, area.3, Color::new(0.12, 0.13, 0.20, 1.0));
                        let initial: String = info.name.chars().take(1).flat_map(char::to_uppercase).collect();
                        text(&fonts, &st, &initial, x + CARD.0 / 2.0 - 18.0, y + 98.0, 60.0, grey);
                    }
                }
                let name = tail_end(&fonts, &st, &info.name, 22.0, CARD.0 - 24.0);
                text(&fonts, &st, &name, x + 12.0, y + 178.0, 22.0, WHITE);
                text(&fonts, &st, &info.date, x + 12.0, y + 206.0, 16.0, grey);
                if i == launcher.selected {
                    let edge = (st.sx(x), st.sy(y), st.sz(CARD.0), st.sz(CARD.1));
                    draw_rectangle_lines(edge.0, edge.1, edge.2, edge.3, st.sz(5.0), Color::new(0.45, 0.70, 1.0, 1.0));
                }
            }
            if let Some(path) = launcher.current() {
                let shown = tail(&fonts, &st, &path.display().to_string(), 16.0, 820.0);
                text(&fonts, &st, &shown, 60.0, 588.0, 16.0, grey);
            }
            let last = launcher.projects.len().saturating_sub(1);
            for (key, step) in [
                (KeyCode::Left, -1),
                (KeyCode::Right, 1),
                (KeyCode::Up, -(COLS as isize)),
                (KeyCode::Down, COLS as isize),
            ] {
                if is_key_pressed(key) {
                    launcher.selected = launcher.selected.saturating_add_signed(step).min(last);
                }
            }
            if launcher.current().is_some() {
                if button(&fonts, &st, "Play", (920.0, 100.0, 300.0, 42.0)) || is_key_pressed(KeyCode::Enter) {
                    launcher.play();
                }
                if button(&fonts, &st, "Visual editor", (920.0, 148.0, 300.0, 42.0)) {
                    launcher.visual_editor();
                }
                if button(&fonts, &st, "Edit code", (920.0, 196.0, 300.0, 42.0)) {
                    children.extend(launcher.edit());
                }
                if button(&fonts, &st, "Validate", (920.0, 244.0, 300.0, 42.0)) {
                    launcher.check();
                }
                if button(&fonts, &st, "Export", (920.0, 292.0, 300.0, 42.0)) {
                    launcher.export();
                }
                if button(&fonts, &st, "Open folder", (920.0, 340.0, 300.0, 42.0)) {
                    children.extend(launcher.folder());
                }
                if button(&fonts, &st, "Remove from the list", (920.0, 388.0, 300.0, 42.0)) {
                    launcher.remove();
                }
            }
            if button(&fonts, &st, "+ New project", (920.0, 448.0, 300.0, 48.0)) {
                input = Some((Input::New, String::new()));
            }
            if button(&fonts, &st, "Open existing…", (920.0, 504.0, 300.0, 48.0)) {
                input = Some((Input::Open, String::new()));
            }
        }
        let lines = wrap(&launcher.messages, WRAP);
        if lines != shown {
            shown = lines.clone();
            scroll = 0;
        }
        let max_scroll = lines.len().saturating_sub(LINES);
        let wheel = mouse_wheel().1;
        if wheel < 0.0 {
            scroll = (scroll + 1).min(max_scroll);
        } else if wheel > 0.0 {
            scroll = scroll.saturating_sub(1);
        }
        for (i, line) in lines.iter().skip(scroll).take(LINES).enumerate() {
            text(&fonts, &st, line, 60.0, 614.0 + i as f32 * 27.0, 20.0, grey);
        }
        if scroll < max_scroll {
            let more = format!("▼ {} more line(s): use the mouse wheel", max_scroll - scroll);
            text(&fonts, &st, &more, 60.0, 705.0, 18.0, Color::new(0.45, 0.70, 1.0, 1.0));
        }
        next_frame().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn create_open_validate_and_remove() {
        let d = std::env::temp_dir().join(format!("renrs-lanzador-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let mut l = Launcher::new(d.join("cfg"), d.join("proyectos"));
        l.create("Mi juego");
        let dir = d.join("proyectos/Mi_juego");
        assert_eq!(l.current(), Some(dir.as_path()), "{:?}", l.messages);
        assert!(l.check());
        // The list is kept when the launcher is opened again.
        assert_eq!(Launcher::new(d.join("cfg"), d.clone()).projects, vec![dir.clone()]);

        std::fs::write(dir.join("game/script.rpy"), "label start:\n    voz alta\n").unwrap();
        assert!(!l.check());
        assert!(l.messages[0].contains("script.rpy, line 2"), "{:?}", l.messages);

        l.open("/no/existe");
        assert_eq!(l.projects.len(), 1);
        l.remove();
        assert!(l.projects.is_empty() && dir.join("game/script.rpy").is_file());
        l.open(&format!("\"{}\"", dir.display()));
        assert_eq!(l.projects, vec![dir]);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn does_not_open_non_project_folders() {
        let d = std::env::temp_dir().join(format!("renrs-ajena-{}", std::process::id()));
        std::fs::create_dir_all(d.join("fotos/viejo")).unwrap();
        std::fs::write(d.join("fotos/viejo/x.rpy"), "label start:\n    return\n").unwrap();
        let mut l = Launcher::new(d.join("cfg"), d.join("p"));
        l.open(&d.join("fotos").display().to_string());
        assert!(l.projects.is_empty() && l.messages[0].contains("no project"), "{:?}", l.messages);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn long_messages_keep_text_and_altgr_types() {
        let long = format!("{}: motivo del error", "/carpeta".repeat(30));
        let lines = wrap(std::slice::from_ref(&long), WRAP);
        assert!(lines.len() > 1 && lines.iter().all(|l| l.chars().count() <= WRAP));
        assert_eq!(lines.concat(), long);
        assert!(is_shortcut(true, false));
        assert!(!is_shortcut(true, true) && !is_shortcut(false, false));
    }

    #[cfg(unix)]
    #[test]
    fn playing_twice_does_not_open_two_games() {
        let d = std::env::temp_dir().join(format!("renrs-doble-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let mut l = Launcher::new(d.join("cfg"), d.join("p"));
        l.create("x");
        // A fake "game" that takes a while to close.
        let fake = d.join("juego.sh");
        std::fs::write(&fake, "#!/bin/sh\nexec sleep 5\n").unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        l.play_with(&fake);
        l.play_with(&fake);
        assert_eq!(l.running.len(), 1, "{:?}", l.messages);
        assert!(l.messages[0].contains("already open"));
        let _ = l.running[0].1.kill();
        let _ = l.running[0].1.wait();
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn cards_with_name_date_and_thumbnail() {
        assert_eq!(civil(0), (1970, 1, 1));
        assert_eq!(civil(20_812), (2026, 12, 25));
        let d = std::env::temp_dir().join(format!("renrs-tarjeta-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        Project::create(&d, "Con Nombre").unwrap();
        let c = card(&d);
        assert_eq!((c.name.as_str(), c.date.len(), c.thumbnail.clone()), ("Con Nombre", 10, None));
        std::fs::write(d.join("game/images/bg_sala.png"), "x").unwrap();
        std::fs::write(d.join("game/images/main_menu.png"), "x").unwrap();
        assert!(card(&d).thumbnail.unwrap().ends_with("main_menu.png"));
        assert_eq!(card(&d.join("no-existe")).date, "not found");
        std::fs::remove_dir_all(d).unwrap();
    }
}
