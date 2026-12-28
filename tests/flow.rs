use renrs::{Document, Engine, Event};

/// Plays to the end and returns the texts.
fn run(e: &mut Engine) -> Vec<String> {
    let mut out = Vec::new();
    loop {
        match e.next_event().unwrap() {
            Event::Say(d) => out.push(d.text),
            Event::End => return out,
            _ => {}
        }
    }
}

fn says(src: &str) -> Vec<String> {
    run(&mut Engine::from_source(src).unwrap())
}

fn next(e: &mut Engine) -> String {
    match e.next_event().unwrap() {
        Event::Say(d) => d.text,
        other => panic!("{other:?}"),
    }
}

#[test]
fn return_with_value() {
    let src = "label start:\n    call s\n    \"[_return]\"\n    call t\n    \"[_return]\"\n    return\nlabel s:\n    return 2 + 3\nlabel t:\n    return\n";
    assert_eq!(says(src), ["5", "None"]);
}

#[test]
fn nested_for_over_lists_ranges_texts_and_dicts() {
    let src = "default d = {\"a\": 1}\nlabel start:\n    for i in range(2):\n        for c in \"xy\":\n            \"[i][c]\"\n    for k in d:\n        \"[k]\"\n    for n in []:\n        \"no\"\n    \"fin [i]\"\n";
    assert_eq!(says(src), ["0x", "0y", "1x", "1y", "a", "fin 1"]);
}

#[test]
fn save_and_load_inside_for() {
    let src = "label start:\n    for i in [1, 2, 3]:\n        \"v [i]\"\n";
    let mut e = Engine::from_source(src).unwrap();
    next(&mut e);
    assert_eq!(next(&mut e), "v 2");
    let saved = e.snapshot().unwrap().encode();
    let mut other = Engine::from_source(src).unwrap();
    other.restore(&renrs::Snapshot::decode(&saved).unwrap()).unwrap();
    assert_eq!(run(&mut other), ["v 2", "v 3"]);
}

#[test]
fn local_labels() {
    let src = "label start:\n    call .saludo\n    call otro\n    jump start.fin\nlabel .saludo:\n    \"hola\"\n    return\nlabel .fin:\n    \"fin\"\n    return\nlabel otro:\n    jump .fin\nlabel .fin:\n    \"otro fin\"\n    return\n";
    assert_eq!(says(src), ["hola", "otro fin", "fin"]);
    assert!(Engine::from_source("label .a:\n    return\n").is_err());
}

#[test]
fn several_lines() {
    let src = "define e = Character(\n    \"E\",\n    color=\"#fff\",\n)\ndefault l = [1,  # uno\n    2,\n]\nlabel start:\n    e \"\"\"\n    Primera \"cita\"\n      sigue # no es comentario\n\n    Segunda [l]\n    \"\"\"\n    \"fin\"\n";
    assert_eq!(says(src), ["Primera \"cita\" sigue # no es comentario", "Segunda [1, 2]", "fin"]);
    let err = Engine::from_source("label start:\n    $ a = [1,\n    2]\n    nada\n").err().unwrap();
    assert_eq!(err.line, Some(4));
    assert_eq!(Engine::from_source("label start:\n    $ a = [1,\n").err().unwrap().line, Some(2));
}

#[test]
fn inline_conditional() {
    let src = "default n = 0\nlabel start:\n    $ t = \"si\" if n else \"no\" if n == 0 else 1 // n\n    \"[t] [1 // n if n else 7]\"\n";
    assert_eq!(says(src), ["no 7"]);
}

#[test]
fn random_is_stable_on_load() {
    let src = "label start:\n    \"ya\"\n    $ a = renpy.random.randint(1, 1000000)\n    $ b = renpy.random.choice([\"x\"])\n    \"[a] [b]\"\n";
    let mut e = Engine::from_source(src).unwrap();
    next(&mut e);
    let snap = e.snapshot().unwrap();
    let first = next(&mut e);
    for _ in 0..5 {
        e.restore(&snap).unwrap();
        next(&mut e);
        assert_eq!(next(&mut e), first);
    }
    assert!(first.ends_with(" x"));
}

#[test]
fn random_in_range_and_not_in_define() {
    let src = "label start:\n    for i in range(200):\n        $ n = renpy.random.randint(-2, 2)\n        if n < -2 or n > 2:\n            \"fuera\"\n";
    assert!(says(src).is_empty());
    assert!(Engine::from_source("default x = renpy.random.randint(1, 2)\nlabel start:\n    return\n").is_err());
    let mut e = Engine::from_source("label start:\n    for i in range(100000):\n        pass\n").unwrap();
    assert!(e.next_event().is_err());
}

#[test]
fn editor_does_not_split_multiline_statements() {
    let src = "label start:\n    \"\"\"\nuno\n\n\"dos\"\n\"\"\"\n\nlabel b:\n    return\n";
    let mut d = Document::new(src);
    assert!((2..=6).all(|n| d.code(n) == Some("")));
    assert_eq!(d.block_end(1), 6);
    d.insert_after_block(1, &[(0, "label c:"), (1, "return")]).unwrap();
    assert!(d.text().contains("\"\"\"\nlabel c:\n    return\n"));
}
