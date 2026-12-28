//! Datos persistentes y `renpy.input`.
use renrs::{Engine, Event, Value};

fn until_say(e: &mut Engine) -> String {
    loop {
        match e.next_event().unwrap() {
            Event::Say(d) => return d.text,
            Event::End => return "<fin>".into(),
            _ => {}
        }
    }
}

const SRC: &str = "default persistent.veces = 0\ndefault persistent.finales = []\nlabel start:\n    $ persistent.veces += 1\n    \"vez [persistent.veces]\"\n    if \"uno\" not in persistent.finales:\n        $ persistent.finales.append(\"uno\")\n    \"[len(persistent.finales)] visto(s)\"\n";

#[test]
fn persistent_survives_new_games_loads_and_restarts() {
    let mut e = Engine::from_source(SRC).unwrap();
    assert!(e.take_persistent_changes().is_none());
    assert_eq!(until_say(&mut e), "vez 1");
    let snap = e.snapshot().unwrap();
    assert!(!snap.encode().contains("persistent"), "no va dentro de la partida");
    assert_eq!(until_say(&mut e), "1 visto(s)");
    let data = e.take_persistent_changes().unwrap();
    assert!(e.take_persistent_changes().is_none());
    // Rolling back does not undo it.
    e.restore(&snap).unwrap();
    assert_eq!(e.var("persistent.veces"), Some(&Value::Int(1)));
    e.reset();
    assert_eq!(until_say(&mut e), "vez 2");
    // Another run of the game.
    let mut other = Engine::from_source(SRC).unwrap();
    other.load_persistent(&format!("{data}basura\nvar\tnormal\ti\t5\n"));
    assert_eq!(until_say(&mut other), "vez 2");
    assert_eq!(other.var("normal"), None, "solo se cargan variables persistent.*");
}

#[test]
fn without_default_is_none_like_renpy() {
    let src = "label start:\n    if persistent.visto:\n        \"otra vez\"\n    else:\n        \"primera\"\n    $ persistent.visto = True\n";
    let mut e = Engine::from_source(src).unwrap();
    assert_eq!(until_say(&mut e), "primera");
    assert_eq!(until_say(&mut e), "<fin>");
    e.reset();
    assert_eq!(until_say(&mut e), "otra vez");
    // A misspelled name is still an error.
    let typo = "label start:\n    $ persistent.visto = True\n    if persistent.vitso:\n        pass\n";
    let err = Engine::from_source(typo).err().unwrap();
    assert!(err.msg.contains("persistent.visto"), "{}", err.msg);
}

const INPUT: &str = "define p = Character(\"[nombre]\")\ndefault nombre = \"\"\nlabel start:\n    \"antes\"\n    $ nombre = renpy.input(\"¿Nombre?\", length=6).strip() or \"Alex\"\n    p \"Soy [nombre.upper()]\"\n";

fn ask(e: &mut Engine) {
    assert_eq!(until_say(e), "antes");
    let Event::Input { prompt, default, length } = e.next_event().unwrap() else { panic!("se esperaba input") };
    assert_eq!((prompt.as_str(), default.as_str(), length), ("¿Nombre?", "Alex", 6));
}

#[test]
fn renpy_input_trims_cleans_and_uses_default() {
    for (typed, expected) in
        [("  Ana  ", "Ana"), ("", "Alex"), ("{b}\u{7}", "b"), ("Maximiliano", "Maximi"), ("{}", "Alex")]
    {
        let mut e = Engine::from_source(INPUT).unwrap();
        ask(&mut e);
        assert!(e.next_event().is_err(), "hay que responder antes de seguir");
        assert_eq!(e.answer(typed).unwrap(), expected);
        let Event::Say(d) = e.next_event().unwrap() else { panic!() };
        assert_eq!(d.who.as_deref(), Some(expected));
        assert_eq!(d.text, format!("Soy {}", expected.to_uppercase()));
    }
    assert!(Engine::from_source(INPUT).unwrap().answer("x").is_err());
}

#[test]
fn save_at_question_asks_again() {
    let mut e = Engine::from_source(INPUT).unwrap();
    ask(&mut e);
    let snap = e.snapshot().unwrap();
    e.answer("Ana").unwrap();
    e.restore(&snap).unwrap();
    assert!(matches!(e.next_event().unwrap(), Event::Input { .. }));
}

#[test]
fn renpy_input_forms_and_errors() {
    for ok in ["renpy.input()", "renpy.input(prompt=\"a) b\", default=\"x, y\")", "renpy.input(\"a\") or \"z\""] {
        let src = format!("label start:\n    $ n = {ok}\n    \"[n]\"\n");
        assert!(Engine::from_source(&src).is_ok(), "{ok}");
    }
    for bad in [
        "renpy.input",
        "renpy.input(1)",
        "renpy.input(\"a\", length=0)",
        "renpy.input(\"a\") + 1",
        "renpy.input(\"a\", otra=\"b\")",
    ] {
        let src = format!("label start:\n    $ n = {bad}\n");
        assert_eq!(Engine::from_source(&src).err().expect(bad).line, Some(2), "{bad}");
    }
}
