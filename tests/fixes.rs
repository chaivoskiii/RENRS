use renrs::{Engine, Event, Snapshot};

/// Plays always choosing the first option and returns the dialogues.
fn play(e: &mut Engine) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    for _ in 0..200 {
        match e.next_event().map_err(|e| e.to_string())? {
            Event::Say(d) => out.push(d.text),
            Event::Menu { .. } => e.choose(0).map_err(|e| e.to_string())?,
            Event::End => return Ok(out),
            _ => {}
        }
    }
    Err("no termina".into())
}

const RECURSIVE: &str = "default n = 0\nlabel start:\n    call f\n    \"fin\"\n    return\nlabel f:\n    $ n += 1\n    $ mio = n\n    for x in [1, 2]:\n        \"[x]\"\n        if n < 3:\n            call f\n    return\n";

#[test]
fn for_with_recursive_call() {
    let out = play(&mut Engine::from_source(RECURSIVE).unwrap()).unwrap();
    // Nivel 1: x=1, (nivel 2: x=1, (nivel 3: 1 2), x=2), x=2.
    assert_eq!(out, ["1", "1", "1", "2", "2", "2", "fin"]);
}

#[test]
fn recursive_for_survives_save_and_load() {
    let mut e = Engine::from_source(RECURSIVE).unwrap();
    for _ in 0..3 {
        e.next_event().unwrap();
    }
    let saved = e.snapshot().unwrap().encode();
    let mut other = Engine::from_source(RECURSIVE).unwrap();
    other.restore(&Snapshot::decode(&saved).unwrap()).unwrap();
    assert_eq!(play(&mut other).unwrap(), ["1", "2", "2", "2", "fin"]);
}

#[test]
fn texts_and_lists_do_not_grow_without_limit() {
    for (init, grow) in [("\"a\"", "s + s"), ("[1]", "s + s"), ("\"aaaaaaaa\"", "[s, s]")] {
        let src = format!("label start:\n    $ s = {init}\n    $ i = 0\n    while i < 60:\n        $ s = {grow}\n        $ i += 1\n    \"no\"\n");
        let err = play(&mut Engine::from_source(&src).unwrap()).unwrap_err();
        assert!(err.contains("too big") || err.contains("nested"), "{grow}: {err}");
    }
}

#[test]
fn can_jump_to_named_menu() {
    let src = "default n = 0\nlabel start:\n    menu eleccion:\n        \"a\":\n            $ n += 1\n            \"[n]\"\n            if n < 2:\n                jump eleccion\n";
    assert_eq!(play(&mut Engine::from_source(src).unwrap()).unwrap(), ["1", "2"]);
    let dup = "label start:\n    menu start:\n        \"a\":\n            pass\n";
    assert!(Engine::from_source(dup).is_err());
}

#[test]
fn menu_without_visible_options_is_skipped() {
    let src = "label start:\n    menu:\n        \"¿?\"\n        \"a\" if False:\n            \"no\"\n    \"sigue\"\n";
    assert_eq!(play(&mut Engine::from_source(src).unwrap()).unwrap(), ["sigue"]);
}

#[test]
fn random_menu_repeats_options_on_load() {
    let choices: String =
        (0..8).map(|i| format!("        \"{i}\" if renpy.random.randint(0, 1) == 1:\n            pass\n")).collect();
    let src = format!("label start:\n    menu:\n        \"fija\":\n            pass\n{choices}");
    for _ in 0..20 {
        let mut e = Engine::from_source(&src).unwrap();
        let first = e.next_event().unwrap();
        let saved = e.snapshot().unwrap();
        e.restore(&saved).unwrap();
        assert_eq!(e.next_event().unwrap(), first);
    }
}

#[test]
fn atomic_write() {
    let dir = std::env::temp_dir().join(format!("renrs-atomica-{}", std::process::id()));
    let path = dir.join("saves/persistente.txt");
    renrs::save::write_atomic(&path, "uno").unwrap();
    renrs::save::write_atomic(&path, "dos").unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "dos");
    assert_eq!(std::fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
    std::fs::remove_dir_all(dir).unwrap();
}
