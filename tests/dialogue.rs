use renrs::{richtext, Dialogue, Engine, Event};

fn events(src: &str) -> Vec<Event> {
    let mut e = Engine::from_source(src).unwrap();
    std::iter::from_fn(|| Some(e.next_event().unwrap()).filter(|ev| *ev != Event::End)).collect()
}

fn says(src: &str) -> Vec<Dialogue> {
    events(src).into_iter().filter_map(|e| if let Event::Say(d) = e { Some(d) } else { None }).collect()
}

#[test]
fn literal_name() {
    let d = says("default n = 2\nlabel start:\n    \"Vecino [n]\" \"hola\"\n");
    assert_eq!(d[0].who.as_deref(), Some("Vecino 2"));
    assert_eq!(d[0].text, "hola");
}

#[test]
fn expression_while_speaking() {
    let src = "define e = Character(\"E\", image=\"vera\")\nlabel start:\n    e feliz \"hola\"\n";
    assert_eq!(events(src)[0], Event::Expression { tag: "vera".into(), attrs: vec!["feliz".into()] });
}

#[test]
fn expression_without_image_warns() {
    let e = Engine::from_source("define e = Character(\"E\")\nlabel start:\n    e feliz \"hola\"\n").unwrap();
    assert!(e.warnings()[0].contains("image="), "{:?}", e.warnings());
}

#[test]
fn extend_joins_text_without_repeating_pauses() {
    let src = "define e = Character(\"E\")\nlabel start:\n    e \"Uno{w} {{w} dos{nw}\"\n    extend \" tres\"\n    extend \" cuatro\"\n";
    let d = says(src);
    assert_eq!(d[2].who.as_deref(), Some("E"));
    let rich = richtext::parse(&d[2].text).unwrap();
    assert_eq!(rich.text(), "Uno {w} dos tres cuatro");
    assert_eq!(rich.fast, "Uno {w} dos tres".len());
    assert!(rich.pauses.is_empty() && !rich.no_wait);
}

#[test]
fn extend_without_previous_dialogue_gives_line() {
    let err = Engine::from_source("label start:\n    extend \"x\"\n").err().unwrap();
    assert_eq!(err.line, Some(2));
}

#[test]
fn window_is_accepted() {
    assert_eq!(says("label start:\n    window hide\n    window show with dissolve\n    \"x\"\n").len(), 1);
}

#[test]
fn huge_expressions_error_without_crashing() {
    for expr in [
        format!("{}1{}", "(".repeat(20000), ")".repeat(20000)),
        format!("{}1", "not ".repeat(20000)),
        format!("1{}", " + 1".repeat(20000)),
    ] {
        assert!(Engine::from_source(&format!("label start:\n    $ a = {expr}\n")).is_err());
    }
    // Just under the limit it also works in a test thread.
    let ok = format!("{}1{}", "(".repeat(40), ")".repeat(40));
    assert!(Engine::from_source(&format!("label start:\n    $ a = {ok}\n    \"[a]\"\n")).is_ok());
}
