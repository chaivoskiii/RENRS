use renrs::{Engine, Event, Project};
use std::collections::HashMap;

fn events(e: &mut Engine) -> Vec<Event> {
    let mut out = Vec::new();
    for _ in 0..200 {
        match e.next_event().unwrap() {
            Event::End => return out,
            Event::Menu { .. } => e.choose(0).unwrap(),
            ev => out.push(ev),
        }
    }
    panic!("no termina");
}

fn says(src: &str) -> Vec<String> {
    events(&mut Engine::from_source(src).unwrap())
        .into_iter()
        .filter_map(|e| match e {
            Event::Say(d) => Some(d.text),
            _ => None,
        })
        .collect()
}

#[test]
fn jump_and_call_expression() {
    let src = "default d = \"uno\"\nlabel start:\n    call expression d pass (7)\n    call expression \"u\" + \"no\" pass (8) from _x\n    jump expression \"fin\"\nlabel uno(n):\n    \"[n]\"\n    return\nlabel fin:\n    \"fin\"\n";
    assert_eq!(says(src), ["7", "8", "fin"]);
}

#[test]
fn divisions_and_interpolation_with_marks() {
    let src = "label start:\n    $ x = 7\n    $ x //= 2\n    $ x %= 2\n    $ y = 7\n    $ y /= 2\n    $ n = \"ana\"\n    \"[x] [y] [n!u] [n!c] [x != 1]\"\n";
    assert_eq!(says(src), ["1 3.5 ANA Ana False"]);
    let src = "label start:\n    $ n = \"{b}x\"\n    \"[n!q]\"\n";
    assert_eq!(says(src), ["{{b}x"]);
}

#[test]
fn python_blocks() {
    let src = "init python:\n    base = 10\n    lista = [1, 2]\nlabel start:\n    python:\n        total = base\n        for x in lista:\n            total += x\n        if total > 12:\n            lista.append(total)\n        else:\n            total = 0\n        renpy.pause(0.5)\n    \"[total] [lista]\"\n";
    assert_eq!(says(src), ["13 [1, 2, 13]"]);
    for bad in ["jump start", "\"texto\"", "import os"] {
        let src = format!("label start:\n    python:\n        {bad}\n");
        assert!(Engine::from_source(&src).is_err(), "{bad}");
    }
}

#[test]
fn voice_pause_and_nvl() {
    let src = "define n = Character(None, kind=nvl)\nlabel start:\n    voice \"v.ogg\"\n    n \"uno\"\n    nvl clear\n    $ renpy.pause()\n";
    let ev = events(&mut Engine::from_source(src).unwrap());
    assert!(matches!(&ev[0], Event::Play { channel, looping: Some(false), .. } if channel == "voice"));
    assert!(matches!(&ev[1], Event::Say(d) if d.nvl && d.who.is_none()));
    assert_eq!(ev[2], Event::NvlClear);
    assert_eq!(ev[3], Event::Pause { seconds: None });
}

#[test]
fn translations_and_template() {
    let dir = std::env::temp_dir().join(format!("renrs-tl-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    Project::create(&dir, "p").unwrap();
    std::fs::write(
        dir.join("game/script.rpy"),
        "define e = Character(\"Eva\")\ndefault q = \"mundo\"\nlabel start:\n    e \"Hola, [q!t]\"\n",
    )
    .unwrap();
    let p = Project::open(&dir).unwrap();
    assert!(p.languages().is_empty());
    assert_eq!(p.write_translation_template("en").unwrap(), 2);
    let file = dir.join("game/tl/en.tsv");
    let filled = std::fs::read_to_string(&file).unwrap().replace("Hola, [q!t]\t", "Hola, [q!t]\tHello, [q!t]")
        + "mundo\tworld\n";
    std::fs::write(&file, filled).unwrap();
    assert_eq!(p.write_translation_template("en").unwrap(), 1, "conserva lo traducido");
    assert_eq!(p.languages(), ["en"]);
    let mut e = p.engine().unwrap();
    let Event::Say(original) = e.next_event().unwrap() else { panic!() };
    e.reset();
    e.set_translations(p.translation("en"));
    let Event::Say(translated) = e.next_event().unwrap() else { panic!() };
    assert_eq!(translated.text, "Hello, world");
    assert_eq!(translated.id, original.id);
    e.set_translations(HashMap::new());
    assert!(p.write_translation_template("../x").is_err());
    std::fs::remove_dir_all(dir).unwrap();
}
