use renrs::{Engine, Event, Project};
use std::fs;
use std::path::PathBuf;

fn temp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("renrs-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    d
}

fn says(e: &mut Engine) -> Vec<String> {
    let mut out = Vec::new();
    loop {
        match e.next_event().unwrap() {
            Event::Say(d) => out.push(d.text),
            Event::End => return out,
            _ => {}
        }
    }
}

#[test]
fn new_project_is_playable_and_overwrites_nothing() {
    let d = temp("nuevo");
    let p = Project::create(&d, "Mi \"juego\"").unwrap();
    assert_eq!(p.name, "Mi juego");
    assert_eq!(p.check().unwrap(), Vec::<String>::new());
    assert_eq!(says(&mut p.engine().unwrap()).len(), 2);
    assert!(Project::create(&d, "otro").is_err());
    fs::remove_dir_all(d).unwrap();
}

#[test]
fn several_files_with_jumps_and_end_of_file() {
    let d = temp("varios");
    Project::create(&d, "x").unwrap();
    let game = d.join("game");
    fs::write(game.join("script.rpy"), "label start:\n    \"uno\"\n    call otro\n    \"tres\"\n").unwrap();
    fs::create_dir_all(game.join("sub")).unwrap();
    // Without `return`: the end of the file returns and does not go on into z.rpy.
    fs::write(game.join("sub/a.rpy"), "label otro:\n    \"dos\"\n").unwrap();
    fs::write(game.join("z.rpy"), "label nunca:\n    \"no\"\n").unwrap();
    assert_eq!(says(&mut Project::open(&d).unwrap().engine().unwrap()), ["uno", "dos", "tres"]);
    fs::remove_dir_all(d).unwrap();
}

#[test]
fn errors_name_the_file() {
    let d = temp("errores");
    Project::create(&d, "x").unwrap();
    let game = d.join("game");
    fs::write(game.join("a.rpy"), "style boton:\n    x = 1\n").unwrap();
    fs::write(game.join("b.rpy"), "label b:\n    voz alta\n").unwrap();
    let errors = Project::open(&d).unwrap().check().unwrap_err();
    assert_eq!(errors.len(), 2, "{errors:?}");
    assert!(errors[0].starts_with("a.rpy, line 1"), "{errors:?}");
    assert!(errors[1].starts_with("b.rpy, line 2"), "{errors:?}");

    fs::remove_file(game.join("a.rpy")).unwrap();
    fs::write(game.join("b.rpy"), "label b:\n    $ x = 1 // 0\n").unwrap();
    fs::write(game.join("script.rpy"), "label start:\n    jump b\n").unwrap();
    let err = Project::open(&d).unwrap().engine().unwrap().next_event().unwrap_err().to_string();
    assert!(err.contains("b.rpy, line 2"), "{err}");
    fs::remove_dir_all(d).unwrap();
}

#[test]
fn defines_run_before_defaults_even_in_another_file() {
    let d = temp("orden");
    Project::create(&d, "x").unwrap();
    let game = d.join("game");
    fs::write(game.join("script.rpy"), "default n = inicial\nlabel start:\n    \"[n]\"\n").unwrap();
    fs::write(game.join("vars.rpy"), "define inicial = 5\n").unwrap();
    assert_eq!(says(&mut Project::open(&d).unwrap().engine().unwrap()), ["5"]);
    // Also inside the same file.
    let mut e = Engine::from_source("default a = b\ndefine b = 2\nlabel start:\n    \"[a]\"\n").unwrap();
    assert_eq!(says(&mut e), ["2"]);
    fs::remove_dir_all(d).unwrap();
}

#[test]
fn single_rpy_of_project_keeps_manifest() {
    let d = temp("suelto");
    Project::create(&d, "Nombre Bonito").unwrap();
    let p = Project::open(d.join("game/script.rpy")).unwrap();
    assert_eq!(p.name, "Nombre Bonito");
    assert_eq!(p.game, d.join("game"));
    assert_eq!(p.sources().unwrap().len(), 1);
    // In a subfolder of game/, images still come from game/.
    fs::create_dir_all(d.join("game/cap1")).unwrap();
    fs::write(d.join("game/cap1/a.rpy"), "label start:\n    return\n").unwrap();
    assert_eq!(Project::open(d.join("game/cap1/a.rpy")).unwrap().game, d.join("game"));
    fs::remove_dir_all(d).unwrap();
}

#[test]
fn single_file_error_also_names_it() {
    let d = temp("uno");
    Project::create(&d, "x").unwrap();
    fs::remove_file(d.join("game/gui.rpy")).unwrap();
    fs::write(d.join("game/script.rpy"), "label start:\n    $ x = 1 // 0\n").unwrap();
    let err = Project::open(&d).unwrap().engine().unwrap().next_event().unwrap_err().to_string();
    assert!(err.starts_with("script.rpy, line 2"), "{err}");
    fs::write(d.join("game/script.rpy"), "label start:\n    jump nada\n").unwrap();
    let errors = Project::open(&d).unwrap().check().unwrap_err();
    assert!(errors[0].starts_with("script.rpy, line 2"), "{errors:?}");
    fs::remove_dir_all(d).unwrap();
}

#[test]
fn unsupported_clauses_error_instead_of_being_ignored() {
    for line in ["show e as f", "show e behind g", "show e onlayer top", "scene bg a onlayer x", "scene bg a at left"] {
        let src = format!("label start:\n    {line}\n");
        let err = Engine::from_source(&src).err().expect(line).to_string();
        assert!(err.contains("not supported yet"), "{line}: {err}");
    }
    assert!(Engine::from_source("label start:\n    show e feliz at left zorder 2\n").is_ok());
}

#[test]
fn validate_reports_what_is_missing() {
    let d = temp("faltan");
    Project::create(&d, "x").unwrap();
    let game = d.join("game");
    fs::write(
        game.join("script.rpy"),
        "image bg a = \"no.png\"\nlabel start:\n    scene bg a\n    scene bg b\n    show ana feliz\n    show ana\n    play music \"audio/no.ogg\"\n",
    )
    .unwrap();
    let w = Project::open(&d).unwrap().check().unwrap().join("\n");
    for needle in ["'no.png'", "'bg b'", "'ana feliz'", "'audio/no.ogg'", "script.rpy, line 4"] {
        assert!(w.contains(needle), "{needle}: {w}");
    }
    for f in ["images/no.png", "images/bg b.png", "images/ana_feliz.png", "audio/no.ogg"] {
        fs::write(game.join(f), "x").unwrap();
    }
    assert_eq!(Project::open(&d).unwrap().check().unwrap(), Vec::<String>::new());
    // Scripts in a subfolder called `saves` also count.
    fs::create_dir_all(game.join("cap/saves")).unwrap();
    fs::write(game.join("cap/saves/b.rpy"), "label otro:\n    return\n").unwrap();
    assert_eq!(Project::open(&d).unwrap().sources().unwrap().len(), 3); // script, gui y b
    fs::remove_dir_all(d).unwrap();
}
