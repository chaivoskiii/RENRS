//! Graphical frontend of renrs (window with macroquad).
//!
//! Usage: `cargo run --release -- [path/to/script.rpy] [--font font.ttf]`
//!
//! Controls: click / Space / Enter = continue · Ctrl (hold) = skip ·
//! Page Up / wheel up = roll back · F8 / F9 = quick save and load ·
//! Esc / right click = menu · menus: mouse, arrows + Enter or keys 1-9 · F11 = full screen ·
//! H = dialogue history · F5 = reload the script · S / F12 = screenshot.

mod app;
mod assets;
mod audio;
mod color;
mod editor;
mod editor_ui;
mod export;
mod history;
mod launcher;
mod layout;
mod motion;
mod paint;
mod present;
mod render;
mod saves;
mod screens;
mod settings;
mod text;
mod theme;
mod uisound;

use app::{App, Screen};
use assets::Assets;
use audio::Audio;
use layout::Stage;
use macroquad::prelude::*;
use present::{Mode, Presenter};
use render::Fonts;
use renrs::{Engine, Project};
use saves::Slot;
use std::path::{Path, PathBuf};
use std::process::exit;

const USAGE: &str = "\
renrs-gfx — graphical frontend for renrs

USAGE:
    renrs-gfx [SCRIPT.rpy] [--font FONT.ttf]

    --export P [D]  makes a folder and zip of project P in D (by default ./exported)
    --editor P      visual editor of project P
    --launcher      opens the project list (create, open, play, edit)
    SCRIPT.rpy      script or project folder to play. If not given, it looks for, in this order: game/script.rpy,
                    ../game/script.rpy and the same next to the executable
    --font FILE     TTF font to use (by default <script folder>/gui/font.ttf if it exists,
                    and if not, the included DejaVu Sans). Bold and italic come from
                    gui/font_bold.ttf, gui/font_italic.ttf and gui/font_bolditalic.ttf
                    (if missing, they are simulated)
    -h, --help      shows this help

Images and audio are searched relative to the script folder.";

struct Opts {
    /// `None` = not given: the default script is searched.
    script: Option<PathBuf>,
    font: Option<PathBuf>,
}

fn parse_args() -> Result<Opts, String> {
    let mut script = None;
    let mut font = None;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "-h" | "--help" => {
                println!("{USAGE}");
                exit(0);
            }
            "--font" => font = Some(PathBuf::from(args.next().ok_or("--font needs a path")?)),
            s if s.starts_with("--") => return Err(format!("unknown option: {s}")),
            _ if script.is_none() => script = Some(PathBuf::from(a)),
            _ => return Err(format!("extra argument: {a}")),
        }
    }
    Ok(Opts { script, font })
}

/// Places where the script is searched when none is given: relative to the working
/// folder and next to the executable (so double click works from any folder).
fn script_candidates(exe_dir: Option<&Path>) -> Vec<PathBuf> {
    let mut c = vec![PathBuf::from("game/script.rpy"), PathBuf::from("../game/script.rpy")];
    if let Some(d) = exe_dir {
        c.push(d.join("game/script.rpy"));
        c.push(d.join("../game/script.rpy"));
    }
    c
}

fn find_script(candidates: &[PathBuf], exists: &dyn Fn(&Path) -> bool) -> Option<PathBuf> {
    candidates.iter().find(|p| exists(p)).cloned()
}

/// Shows a fatal startup error. On Windows, with double click the console closes on
/// exit, so we wait for a key so the message can be read.
fn fatal(msg: &str, code: i32) -> ! {
    eprintln!("{msg}");
    if cfg!(windows) {
        eprintln!("\nPress Enter to close...");
        let mut s = String::new();
        let _ = std::io::stdin().read_line(&mut s);
    }
    exit(code);
}

fn read_font(path: &Path) -> Option<Font> {
    let bytes = std::fs::read(path)
        .map_err(|e| eprintln!("warning: could not read the font '{}': {e}", path.display()))
        .ok()?;
    load_ttf_font_from_bytes(&bytes).map_err(|e| eprintln!("warning: font '{}' not valid ({e:?})", path.display())).ok()
}

fn bundled(bytes: &[u8]) -> Font {
    load_ttf_font_from_bytes(bytes).expect("the included fonts are valid")
}

/// Loads the fonts: the included ones (DejaVu Sans in 4 styles) or, if the game has its own
/// (`--font` or `gui/font.ttf`), that one; then bold and italic only come from
/// `gui/font_bold.ttf`, `gui/font_italic.ttf` and `gui/font_bolditalic.ttf` if they exist.
fn load_fonts(root: &Path, explicit: Option<&Path>) -> Fonts {
    let gui = root.join("gui");
    let auto = gui.join("font.ttf");
    let wanted = explicit.map(Path::to_path_buf).or_else(|| auto.is_file().then_some(auto));
    if let Some(font) = wanted.as_deref().and_then(|p| {
        let f = read_font(p);
        if f.is_none() {
            eprintln!("warning: the included font is used");
        }
        f
    }) {
        let opt = |name: &str| {
            let p = gui.join(name);
            p.is_file().then(|| read_font(&p)).flatten()
        };
        return Fonts {
            regular: font,
            bold: opt("font_bold.ttf"),
            italic: opt("font_italic.ttf"),
            bold_italic: opt("font_bolditalic.ttf"),
        };
    }
    Fonts {
        regular: bundled(include_bytes!("../assets/DejaVuSans.ttf")),
        bold: Some(bundled(include_bytes!("../assets/DejaVuSans-Bold.ttf"))),
        italic: Some(bundled(include_bytes!("../assets/DejaVuSans-Oblique.ttf"))),
        bold_italic: Some(bundled(include_bytes!("../assets/DejaVuSans-BoldOblique.ttf"))),
    }
}

/// If the script found belongs to a project (has `proyecto.toml`), it is loaded whole.
fn project_of(script: PathBuf) -> PathBuf {
    let root = script.parent().and_then(Path::parent).map(|p| {
        if p.as_os_str().is_empty() {
            PathBuf::from(".")
        } else {
            p.to_path_buf()
        }
    });
    match root {
        Some(r) if r.join(renrs::project::MANIFEST).is_file() => r,
        _ => script,
    }
}

/// `--export <proyecto> [destino]`
fn export_command() {
    let args: Vec<String> = std::env::args().skip(2).collect();
    let Some(project) = args.first() else {
        eprintln!("usage: renrs-gfx --export <project-folder> [destination]");
        exit(2);
    };
    let dest = args.get(1).map_or_else(|| PathBuf::from("exported"), PathBuf::from);
    let result = std::env::current_exe()
        .map_err(|e| e.to_string())
        .and_then(|exe| export::export(Path::new(project), &dest, &exe));
    match result {
        Ok(x) => {
            x.warnings.iter().for_each(|w| eprintln!("warning: {w}"));
            println!("Exported: {} and {}", x.folder.display(), x.zip.display());
        }
        Err(e) => {
            eprintln!("Error: {e}");
            exit(1);
        }
    }
}

/// `--editor <proyecto>`
fn open_editor() {
    let Some(path) = std::env::args().nth(2) else { fatal("usage: renrs-gfx --editor <project-folder>", 2) };
    let editor = editor::Editor::open(path).unwrap_or_else(|e| fatal(&format!("Error: {e}"), 1));
    let conf = Conf {
        window_title: format!("renrs — Editor: {}", editor.project.name),
        window_width: 1280,
        window_height: 720,
        window_resizable: true,
        high_dpi: true,
        sample_count: 4,
        ..Default::default()
    };
    macroquad::Window::from_config(conf, async move {
        let fonts = load_fonts(&editor.project.game, None);
        editor_ui::run(editor, fonts).await;
    });
}

/// AltGr arrives on Windows as Ctrl+Alt: only Ctrl without Alt is a shortcut, not text.
pub(crate) fn is_shortcut(ctrl: bool, alt: bool) -> bool {
    ctrl && !alt
}

fn open_launcher() {
    let conf = Conf {
        window_title: "renrs — Projects".into(),
        window_width: 1280,
        window_height: 720,
        window_resizable: true,
        high_dpi: true,
        // Smooth rounded corners.
        sample_count: 4,
        ..Default::default()
    };
    macroquad::Window::from_config(conf, async {
        let fonts = load_fonts(Path::new("."), None);
        launcher::run(fonts, launcher::Launcher::from_env()).await;
    });
}

fn main() {
    // `--launcher` opens the project list even if there is a game next to the executable.
    if std::env::args().any(|a| a == "--launcher" || a == "--lanzador") {
        return open_launcher();
    }
    if std::env::args().nth(1).is_some_and(|a| a == "--export" || a == "--exportar") {
        return export_command();
    }
    if std::env::args().nth(1).is_some_and(|a| a == "--editor") {
        return open_editor();
    }
    let opts = parse_args().unwrap_or_else(|e| {
        eprintln!("error: {e}\n\n{USAGE}");
        exit(2);
    });
    let script = match opts.script {
        Some(p) => p,
        None => {
            let exe_dir = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf));
            // An exported game: its project is next to the executable, whatever the script is called.
            let exported =
                exe_dir.as_ref().filter(|d| d.join(renrs::project::MANIFEST).is_file() && d.join("game").is_dir());
            match exported {
                Some(dir) => dir.clone(),
                None => {
                    let candidates = script_candidates(exe_dir.as_deref());
                    match find_script(&candidates, &|p| p.is_file()) {
                        Some(p) => project_of(p),
                        None => return open_launcher(),
                    }
                }
            }
        }
    };
    // Script errors are reported before opening any window.
    let project = Project::open(&script).unwrap_or_else(|e| fatal(&format!("Error: {e}"), 1));
    let engine = project.engine().unwrap_or_else(|e| fatal(&format!("Error in {}, {e}", script.display()), 1));
    for w in engine.warnings() {
        eprintln!("warning: {w}");
    }
    let root = project.game.clone();
    let data = project.data_dir();
    // A single `.rpy` without project keeps the file name as title.
    let loose = script.is_file() && !project.root.join(renrs::project::MANIFEST).is_file();
    let name = if loose {
        script.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
    } else {
        project.name.clone()
    };
    let title = format!("renrs — {name}");
    let conf = Conf {
        window_title: title,
        window_width: 1280,
        window_height: 720,
        window_resizable: true,
        high_dpi: true,
        // Smooth rounded corners.
        sample_count: 4,
        ..Default::default()
    };
    macroquad::Window::from_config(conf, run(engine, script, root, data, opts.font));
}

fn focus(app: &App) -> uisound::Focus {
    let choice = match app.presenter.mode() {
        Mode::Menu { cursor, .. } => Some(*cursor),
        _ => None,
    };
    let screen = match app.screen {
        Screen::Main => 0,
        Screen::Playing => 1,
        Screen::Pause => 2,
        Screen::Save => 3,
        Screen::Load => 4,
        Screen::Settings => 5,
        Screen::Confirm(_) => 6,
        Screen::History => 7,
        Screen::Gallery(_) => 8,
        Screen::Picture(_) => 9,
    };
    uisound::Focus { screen, cursor: app.cursor, choice }
}

async fn run(engine: Engine, script: PathBuf, root: PathBuf, data: PathBuf, font_path: Option<PathBuf>) {
    let fonts = load_fonts(&root, font_path.as_deref());
    let mut assets = Assets::new(root.clone(), engine.images().clone());
    let mut audio = Audio::new(root.clone());
    let title = engine.var("config.name").map_or_else(|| "renrs".to_string(), |v| v.to_string());
    let mut app = App::new(Presenter::new(engine), title, data.clone());
    if let Ok(project) = Project::open(&script) {
        let tables = project.languages().into_iter().map(|l| (l.clone(), project.translation(&l)));
        app.set_languages(tables.collect());
    }
    // "Try from here" of the visual editor.
    if let Ok(label) = std::env::var("RENRS_FROM") {
        if let Err(e) = app.start_at(&label) {
            eprintln!("warning: {e}");
        }
    }
    let mut fullscreen = false;
    let mut last_mouse = mouse_position();

    while !app.quit {
        if is_key_pressed(KeyCode::F11) {
            app.toggle_fullscreen();
        }
        if is_key_pressed(KeyCode::F5) {
            reload(&mut app, &mut assets, &script, &root);
        }
        if app.settings.fullscreen != fullscreen {
            fullscreen = app.settings.fullscreen;
            set_fullscreen(fullscreen);
        }

        let stage = Stage::fit(screen_width(), screen_height());
        let mouse = mouse_position();
        let mouse_moved = mouse != last_mouse;
        last_mouse = mouse;
        let dt = get_frame_time().min(0.1);

        let before = focus(&app);
        // Emptied every frame so keys from before the question do not pile up.
        let typed: Vec<char> = std::iter::from_fn(get_char_pressed).collect();
        // While writing, letters are not shortcuts.
        let typing = app.screen == Screen::Playing && matches!(app.presenter.mode(), Mode::Input { .. });
        if app.screen == Screen::Playing {
            play_input(&mut app, &stage, &fonts, &mut assets, mouse, mouse_moved, &typed, dt);
        } else {
            screen_input(&mut app, &stage, &fonts, &mut assets, mouse, mouse_moved);
        }
        app.tick(dt);

        let (music, sound) = app.settings.volumes();
        audio.set_volumes(music, sound);
        if let Some(cue) = uisound::sound_for(before, focus(&app)) {
            audio.ui(cue).await;
        }
        for cmd in app.presenter.take_audio() {
            audio.handle(cmd).await;
        }
        audio.update(dt);
        for w in app.presenter.take_warnings().into_iter().chain(assets.take_warnings()).chain(audio.take_warnings()) {
            eprintln!("warning: {w}");
        }

        let capture = is_key_pressed(KeyCode::S) && !typing || is_key_pressed(KeyCode::F12);
        // The previous message must not appear in the screenshot.
        if capture {
            app.notice = None;
        }
        render::draw(&app, &mut assets, &fonts, &stage, mouse);
        if capture {
            match screenshot(&data, &stage) {
                Ok(name) => app.say(format!("Screenshot saved: {name}")),
                Err(e) => app.say(e),
            }
        }
        next_frame().await;
    }
}

/// Reads the script and images again. If the script has an error, the old one is kept.
fn reload(app: &mut App, assets: &mut Assets, script: &Path, root: &Path) {
    let engine = Project::open(script).and_then(|p| p.engine()).map_err(|e| e.to_string());
    match engine {
        Ok(engine) => {
            for w in engine.warnings() {
                eprintln!("warning: {w}");
            }
            *assets = Assets::new(root.to_path_buf(), engine.images().clone());
            if app.presenter.reload(engine) {
                app.say("Script reloaded");
            } else {
                app.say("Script reloaded: the current line changed, starting again");
            }
        }
        Err(e) => {
            eprintln!("error when reloading: {e}");
            app.say(format!("Not reloaded: {e}"));
        }
    }
}

/// Saves the stage (without black bars) in `<game>/screenshots/`.
fn screenshot(root: &Path, st: &Stage) -> Result<String, String> {
    let dir = root.join("screenshots");
    std::fs::create_dir_all(&dir).map_err(|e| format!("could not create the folder: {e}"))?;
    let (name, path) = (1..10_000)
        .map(|n| format!("screenshot{n:04}.png"))
        .map(|name| (name.clone(), dir.join(name)))
        .find(|(_, p)| !p.exists())
        .ok_or("too many screenshots")?;
    // `export_png` panics if it cannot write: check first.
    std::fs::File::create(&path).map_err(|e| format!("could not write the screenshot: {e}"))?;
    let file = path.to_str().ok_or("the screenshot path is not UTF-8")?;
    let img = get_screen_data();
    // Physical pixels per logical unit (high density screens).
    let k = img.width as f32 / screen_width();
    // The stage is centered, so the crop is right even if the image comes upside down.
    img.sub_image(Rect::new((st.x * k).round(), (st.y * k).round(), (st.w * k).floor(), (st.h * k).floor()))
        .export_png(file);
    Ok(name)
}

const DIGITS: [KeyCode; 9] = [
    KeyCode::Key1,
    KeyCode::Key2,
    KeyCode::Key3,
    KeyCode::Key4,
    KeyCode::Key5,
    KeyCode::Key6,
    KeyCode::Key7,
    KeyCode::Key8,
    KeyCode::Key9,
];

fn enter_pressed() -> bool {
    is_key_pressed(KeyCode::Space) || is_key_pressed(KeyCode::Enter) || is_key_pressed(KeyCode::KpEnter)
}

/// Menu controls (main, pause, save, load, settings).
fn screen_input(
    app: &mut App,
    stage: &Stage,
    fonts: &Fonts,
    assets: &mut Assets,
    mouse: (f32, f32),
    mouse_moved: bool,
) {
    let n = app.buttons().len();
    let hovered =
        render::app_rects(app, assets, fonts, stage).iter().position(|&r| layout::contains(r, mouse.0, mouse.1));
    if let (true, Some(i)) = (mouse_moved, hovered) {
        app.cursor = i;
    }
    if app.screen == Screen::History {
        let wheel = mouse_wheel().1;
        if is_key_pressed(KeyCode::Up) || is_key_pressed(KeyCode::PageUp) || wheel > 0.0 {
            return app.scroll_history(1);
        }
        if is_key_pressed(KeyCode::Down) || is_key_pressed(KeyCode::PageDown) || wheel < 0.0 {
            return app.scroll_history(-1);
        }
        if is_key_pressed(KeyCode::H) {
            return app.back();
        }
    }
    if is_key_pressed(KeyCode::Escape) || is_mouse_button_pressed(MouseButton::Right) {
        app.back();
    } else if is_mouse_button_pressed(MouseButton::Left) {
        if let Some(i) = hovered {
            app.cursor = i;
            app.activate(i);
        }
    } else if is_key_pressed(KeyCode::Up) {
        app.move_cursor(-1);
    } else if is_key_pressed(KeyCode::Down) {
        app.move_cursor(1);
    } else if is_key_pressed(KeyCode::Left) {
        app.adjust(-1);
    } else if is_key_pressed(KeyCode::Right) {
        app.adjust(1);
    } else if enter_pressed() {
        app.activate(app.cursor);
    } else if let Some(i) = DIGITS.iter().take(n).position(|&k| is_key_pressed(k)) {
        app.activate(i);
    }
}

/// Controls during the game.
#[allow(clippy::too_many_arguments)]
fn play_input(
    app: &mut App,
    stage: &Stage,
    fonts: &Fonts,
    assets: &mut Assets,
    mouse: (f32, f32),
    mouse_moved: bool,
    typed: &[char],
    dt: f32,
) {
    let click = is_mouse_button_pressed(MouseButton::Left);
    let layers = render::screen_layers(&app.presenter, assets, fonts, true);
    let hit = render::screen_hit(&layers, stage, mouse);
    let called = matches!(app.presenter.mode(), Mode::Screen { .. });
    // A click on a screen button is for the button, not to advance the dialogue.
    let advance = (click && hit.is_none() || enter_pressed()) && !called && !app.presenter.blocked();
    if is_key_pressed(KeyCode::Escape) || is_mouse_button_pressed(MouseButton::Right) {
        app.pause();
    } else if is_key_pressed(KeyCode::PageUp) || mouse_wheel().1 > 0.0 {
        app.presenter.rollback();
    } else if let (true, Some((layer, button))) = (click, hit) {
        let actions = layers[layer].laid.actions[button].clone();
        if !app.run_menu_action(&actions) {
            app.presenter.act(&actions);
        }
    } else if is_key_pressed(KeyCode::F8) {
        app.save(Slot::Quick);
    } else if is_key_pressed(KeyCode::F9) {
        app.load(Slot::Quick);
    } else if matches!(app.presenter.mode(), Mode::Input { .. }) && !app.presenter.blocked() {
        typed.iter().for_each(|&c| app.presenter.type_char(c));
        if is_key_pressed(KeyCode::Backspace) {
            app.presenter.erase_char();
        }
        if is_key_pressed(KeyCode::Enter) || is_key_pressed(KeyCode::KpEnter) {
            app.presenter.submit_input();
        } else {
            app.presenter.update(dt, false, false);
        }
    } else if is_key_pressed(KeyCode::H) {
        app.show_history();
    } else {
        let skip = is_key_down(KeyCode::LeftControl) || is_key_down(KeyCode::RightControl);
        match app.presenter.mode() {
            Mode::Menu { options, .. } if !app.presenter.blocked() => {
                let n = options.len();
                let height = app.presenter.theme().textbox_height;
                let hovered = render::choice_rects(&layers, stage, n)
                    .unwrap_or_else(|| render::menu_screen_rects(stage, n, height))
                    .iter()
                    .position(|&r| layout::contains(r, mouse.0, mouse.1));
                if let (true, Some(i)) = (mouse_moved, hovered) {
                    app.presenter.menu_set_cursor(i);
                }
                if click && hit.is_none() {
                    if let Some(i) = hovered {
                        app.presenter.choose(i);
                    }
                } else if is_key_pressed(KeyCode::Up) {
                    app.presenter.menu_move(-1);
                } else if is_key_pressed(KeyCode::Down) {
                    app.presenter.menu_move(1);
                } else if enter_pressed() {
                    app.presenter.menu_confirm();
                } else if let Some(i) = DIGITS.iter().take(n).position(|&k| is_key_pressed(k)) {
                    app.presenter.choose(i);
                }
            }
            Mode::Screen { .. } => screen_keys(app, layers.last(), hit, mouse_moved),
            Mode::Ended => {
                if advance {
                    app.return_to_main();
                }
            }
            _ => app.presenter.update(dt, advance, skip),
        }
    }
}

/// Keyboard and mouse in a `call screen`: arrows + Enter, keys 1-9, or click (handled above).
fn screen_keys(app: &mut App, layer: Option<&render::Layer>, hit: Option<(usize, usize)>, mouse_moved: bool) {
    let Some(layer) = layer else { return };
    let n = layer.laid.actions.len();
    if n == 0 {
        return;
    }
    let p = &mut app.presenter;
    if let (true, Some((_, b))) = (mouse_moved, hit) {
        p.screen_cursor = b;
    }
    if is_key_pressed(KeyCode::Up) {
        p.screen_cursor = (p.screen_cursor + n - 1) % n;
    } else if is_key_pressed(KeyCode::Down) {
        p.screen_cursor = (p.screen_cursor + 1) % n;
    }
    let chosen = if enter_pressed() {
        Some(p.screen_cursor.min(n - 1))
    } else {
        DIGITS.iter().take(n).position(|&k| is_key_pressed(k))
    };
    if let Some(b) = chosen {
        let actions = layer.laid.actions[b].clone();
        p.act(&actions);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn candidates_include_working_and_executable_folders() {
        let c = script_candidates(Some(Path::new("C:/juego")));
        assert_eq!(c[0], PathBuf::from("game/script.rpy"));
        assert_eq!(c[1], PathBuf::from("../game/script.rpy"));
        assert_eq!(c[2], Path::new("C:/juego").join("game/script.rpy"));
        assert_eq!(script_candidates(None).len(), 2);
    }

    #[test]
    fn first_existing_candidate_is_chosen() {
        let c = script_candidates(Some(Path::new("/x")));
        let only = |target: &'static str| move |p: &Path| p == Path::new(target);
        assert_eq!(find_script(&c, &only("game/script.rpy")), Some(PathBuf::from("game/script.rpy")));
        assert_eq!(find_script(&c, &only("../game/script.rpy")), Some(PathBuf::from("../game/script.rpy")));
        assert_eq!(find_script(&c, &only("/x/game/script.rpy")), Some(PathBuf::from("/x/game/script.rpy")));
        assert_eq!(find_script(&c, &|_| false), None);
    }
}
