//! Console frontend to try the engine.
//!
//! Usage: `cargo run -- [script.rpy | project-folder] [--check]`
//!      `cargo run -- new <folder> [name]`   creates a project
//!   --check   only reads the script and reports errors, without running it.

use renrs::richtext::plain;
use renrs::screen::{Action, Args, Kind, View};
use renrs::{Dialogue, Engine, EngineError, Event, Project};
use std::io::{self, BufRead, Write};
use std::path::Path;
use std::process::exit;

fn use_color() -> bool {
    std::env::var_os("NO_COLOR").is_none()
}

fn hex_to_rgb(hex: &str) -> Option<(u8, u8, u8)> {
    let h = hex.strip_prefix('#')?;
    if h.len() != 6 || !h.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let r = u8::from_str_radix(&h[0..2], 16).ok()?;
    let g = u8::from_str_radix(&h[2..4], 16).ok()?;
    let b = u8::from_str_radix(&h[4..6], 16).ok()?;
    Some((r, g, b))
}

fn print_dialogue(d: &Dialogue) {
    let text = plain(&d.text);
    match &d.who {
        Some(name) => match (use_color(), d.color.as_deref().and_then(hex_to_rgb)) {
            (true, Some((r, g, b))) => println!("\x1b[1;38;2;{r};{g};{b}m{name}\x1b[0m: {text}"),
            _ => println!("{name}: {text}"),
        },
        None => println!("{text}"),
    }
}

fn dim(msg: &str) {
    if use_color() {
        println!("\x1b[2m· {msg}\x1b[0m");
    } else {
        println!("· {msg}");
    }
}

fn read_line(input: &mut impl BufRead) -> Option<String> {
    let mut s = String::new();
    match input.read_line(&mut s) {
        Ok(0) | Err(_) => None,
        Ok(_) => Some(s.trim().to_string()),
    }
}

fn texts(v: &View) {
    if v.kind == Kind::Text {
        println!("  {}", plain(&v.text));
    }
    v.children.iter().for_each(texts);
}

/// Shows a called screen and repeats until a button closes it. `false` = end of input.
fn call_screen(engine: &mut Engine, name: &str, args: &Args, input: &mut impl BufRead) -> Result<bool, EngineError> {
    loop {
        let view = engine.screen_view_with(name, args)?;
        texts(&view);
        let buttons = view.buttons();
        for (i, b) in buttons.iter().enumerate() {
            println!("  {}) {}", i + 1, plain(&b.text));
        }
        print!("  > ");
        io::stdout().flush().ok();
        let Some(line) = read_line(input) else { return Ok(false) };
        let Some(b) = line.parse::<usize>().ok().and_then(|n| buttons.get(n.wrapping_sub(1))) else {
            println!("  Choose a number between 1 and {}.", buttons.len());
            continue;
        };
        for a in &b.actions {
            engine.run_action(a)?;
        }
        if b.actions.iter().any(|a| matches!(a, Action::Return(_) | Action::Jump(_))) {
            return Ok(true);
        }
    }
}

fn run(engine: &mut Engine, data: &Path) -> Result<(), EngineError> {
    let stdin = io::stdin();
    let mut input = stdin.lock();
    loop {
        // Saved before waiting for the player, who can close at any moment.
        save_persistent(engine, data);
        match engine.next_event()? {
            Event::Say(d) => {
                print_dialogue(&d);
                print!("  [Enter] ");
                io::stdout().flush().ok();
                if read_line(&mut input).is_none() {
                    println!();
                    return Ok(());
                }
            }
            Event::Menu { prompt, options } => {
                if let Some(p) = prompt {
                    print_dialogue(&p);
                }
                for (i, o) in options.iter().enumerate() {
                    println!("  {}) {}", i + 1, plain(o));
                }
                loop {
                    print!("  > ");
                    io::stdout().flush().ok();
                    let Some(line) = read_line(&mut input) else {
                        println!();
                        return Ok(());
                    };
                    match line.parse::<usize>() {
                        Ok(n) if (1..=options.len()).contains(&n) => {
                            engine.choose(n - 1)?;
                            break;
                        }
                        _ => println!("  Choose a number between 1 and {}.", options.len()),
                    }
                }
            }
            Event::Expression { tag, attrs } => dim(&format!("expression: {tag} {}", attrs.join(" "))),
            Event::Scene { image, transition } => match transition {
                Some(t) => dim(&format!("scene: {image} (with {t})")),
                None => dim(&format!("scene: {image}")),
            },
            Event::Show { tag, attrs, at, .. } => {
                let mut s = format!("show: {tag}");
                if !attrs.is_empty() {
                    s.push_str(&format!(" [{}]", attrs.join(" ")));
                }
                if let Some(a) = at {
                    s.push_str(&format!(" at {a}"));
                }
                dim(&s);
            }
            Event::NvlClear => dim("nvl: clear"),
            Event::Hide { tag, .. } => dim(&format!("hide: {tag}")),
            Event::Play { channel, file, .. } => dim(&format!("play {channel}: {file}")),
            Event::Stop { channel, .. } => dim(&format!("stop {channel}")),
            Event::Pause { seconds } => match seconds {
                Some(s) => dim(&format!("pause of {s} s")),
                None => {
                    print!("  [Enter] ");
                    io::stdout().flush().ok();
                    if read_line(&mut input).is_none() {
                        println!();
                        return Ok(());
                    }
                }
            },
            Event::ShowScreen { name, .. } => dim(&format!("show screen: {name}")),
            Event::HideScreen { name } => dim(&format!("hide screen: {name}")),
            Event::Input { prompt, default, .. } => {
                if !prompt.is_empty() {
                    println!("{}", plain(&prompt));
                }
                if default.is_empty() {
                    print!("  > ");
                } else {
                    print!("  [{default}] > ");
                }
                io::stdout().flush().ok();
                let Some(line) = read_line(&mut input) else {
                    println!();
                    return Ok(());
                };
                engine.answer(&line)?;
            }
            Event::CallScreen { name, args } => {
                if !call_screen(engine, &name, &args, &mut input)? {
                    return Ok(());
                }
            }
            Event::End => {
                save_persistent(engine, data);
                println!("\n— The end —");
                return Ok(());
            }
        }
    }
}

/// The `persistent.*` data uses the same folder (and format) as the window.
fn save_persistent(engine: &mut Engine, data: &Path) {
    let Some(text) = engine.take_persistent_changes() else { return };
    if let Err(e) = renrs::save::write_atomic(data, &text) {
        eprintln!("warning: could not save the persistent data: {e}");
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a == "new") {
        let Some(dir) = args.get(1) else {
            eprintln!("usage: renrs new <folder> [name] [night|light|pink]");
            exit(2);
        };
        // With `.` the name comes from the current folder.
        let full = std::env::current_dir().unwrap_or_default().join(dir);
        let folder = full.file_name().map(|n| n.to_string_lossy().into_owned());
        let name = args.get(2).cloned().or(folder).unwrap_or_default();
        let theme = args.get(3).map_or(renrs::project::THEMES[0], String::as_str);
        match Project::create_with_theme(dir, &name, theme) {
            Ok(p) => println!("Project '{}' created. To play it: renrs {dir}", p.name),
            Err(e) => {
                eprintln!("Error: {e}");
                exit(1);
            }
        }
        return;
    }
    if args.first().is_some_and(|a| a == "texts" || a == "textos") {
        let (Some(path), Some(lang)) = (args.get(1), args.get(2)) else {
            eprintln!("usage: renrs texts <project> <language>");
            exit(2);
        };
        match Project::open(path).and_then(|p| {
            p.translation_problems(lang).iter().for_each(|w| eprintln!("warning: {w}"));
            p.write_translation_template(lang)
        }) {
            Ok(n) => println!("game/tl/{lang}.tsv updated: {n} text(s) not translated."),
            Err(e) => {
                eprintln!("Error: {e}");
                exit(1);
            }
        }
        return;
    }
    let check_only = args.iter().any(|a| a == "--check");
    let path = args.iter().find(|a| !a.starts_with("--")).cloned().unwrap_or_else(|| "game/script.rpy".to_string());

    let project = match Project::open(&path) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("Error: {e}");
            exit(1);
        }
    };
    if check_only {
        match project.check() {
            Ok(warnings) => {
                warnings.iter().for_each(|w| eprintln!("warning: {w}"));
                match warnings.len() {
                    0 => println!("OK: '{path}' was checked with no errors."),
                    n => println!("OK: '{path}' was checked with no errors ({n} warning(s))."),
                }
            }
            Err(errors) => {
                errors.iter().for_each(|e| eprintln!("Error in {e}"));
                exit(1);
            }
        }
        return;
    }
    let mut engine = match project.engine() {
        Ok(e) => e,
        Err(e) => {
            // With a single .rpy the error already names the file.
            if Path::new(&path).is_file() {
                eprintln!("Error in {e}");
            } else {
                eprintln!("Error in {path}, {e}");
            }
            exit(1);
        }
    };
    for w in engine.warnings() {
        eprintln!("warning: {w}");
    }
    let data = project.data_dir().join("saves").join(renrs::project::PERSISTENT_FILE);
    if let Ok(text) = std::fs::read_to_string(&data) {
        engine.load_persistent(&text);
    }
    if let Err(e) = run(&mut engine, &data) {
        eprintln!("Runtime error: {e}");
        exit(1);
    }
}
