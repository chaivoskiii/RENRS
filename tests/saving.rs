use renrs::{Engine, Event, Snapshot, Value};

const SRC: &str = "default n = 0\ndefault t = \"x\"\nlabel start:\n    call sub\n    \"despues [n]\"\n    return\nlabel sub:\n    $ n += 1\n    \"dentro [n]\"\n    menu:\n        \"a\":\n            $ t = \"con\\ttab\"\n        \"b\":\n            pass\n    return\n";

fn say(e: &mut Engine) -> String {
    match e.next_event().unwrap() {
        Event::Say(d) => d.text,
        other => panic!("{other:?}"),
    }
}

#[test]
fn restore_repeats_event_and_keeps_stack_and_variables() {
    let mut e = Engine::from_source(SRC).unwrap();
    assert!(e.snapshot().is_none());
    assert_eq!(say(&mut e), "dentro 1");
    let snap = Snapshot::decode(&e.snapshot().unwrap().encode()).unwrap();
    let mut other = Engine::from_source(SRC).unwrap();
    other.restore(&snap).unwrap();
    assert_eq!(say(&mut other), "dentro 1");
    assert!(matches!(other.next_event().unwrap(), Event::Menu { .. }));
    let menu = other.snapshot().unwrap();
    other.choose(0).unwrap();
    assert_eq!(say(&mut other), "despues 1");
    assert_eq!(other.var("t"), Some(&Value::Str("con\ttab".into())));
    // Rolling back to the menu undoes what came after.
    other.restore(&menu).unwrap();
    assert!(matches!(other.next_event().unwrap(), Event::Menu { .. }));
    assert_eq!(other.var("t"), Some(&Value::Str("x".into())));
    other.reset();
    assert_eq!(say(&mut other), "dentro 1");
}

#[test]
fn loads_even_if_the_script_is_edited() {
    let mut e = Engine::from_source(SRC).unwrap();
    say(&mut e);
    let snap = e.snapshot().unwrap();
    let edited = SRC
        .replace("label sub:\n", "label sub:\n    \"nueva linea\"\n")
        .replace("label start:\n", "label start:\n    $ t = \"y\"\n");
    let mut e2 = Engine::from_source(&edited).unwrap();
    e2.restore(&snap).unwrap();
    assert_eq!(say(&mut e2), "dentro 1");
}

#[test]
fn incompatible_script_or_broken_save_errors() {
    let mut e = Engine::from_source(SRC).unwrap();
    say(&mut e);
    let snap = e.snapshot().unwrap();
    let mut other = Engine::from_source("label start:\n    \"otra\"\n").unwrap();
    assert!(other.restore(&snap).is_err());
    assert_eq!(say(&mut other), "otra");
    assert!(Snapshot::decode("basura").is_err());
    assert!(Snapshot::decode("at\tstart\tx\t0").is_err());
}
