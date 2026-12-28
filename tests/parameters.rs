//! Screens with parameters, `use` and `transclude`.
use renrs::screen::{Action, Kind, View};
use renrs::{Engine, Event, Snapshot, Value};

fn texts(v: &View) -> Vec<String> {
    let mut out = Vec::new();
    if matches!(v.kind, Kind::Text | Kind::Button) {
        out.push(v.text.clone());
    }
    v.children.iter().for_each(|c| out.extend(texts(c)));
    out
}

fn until_screen(e: &mut Engine) -> View {
    loop {
        match e.next_event().unwrap() {
            Event::CallScreen { name, args } | Event::ShowScreen { name, args } => {
                return e.screen_view_with(&name, &args).unwrap()
            }
            Event::End => panic!("sin pantalla"),
            _ => {}
        }
    }
}

const SRC: &str = "default oro = 7\ndefault cosas = [\"llave\", \"mapa\"]\nscreen marco(titulo, pie=\"fin\"):\n    frame:\n        vbox:\n            text titulo\n            transclude\n            text pie\nscreen fila(cosa, n=1):\n    textbutton \"[n]. [cosa]\" action Return(cosa)\nscreen mochila(titulo, extra=oro + 1):\n    use marco(titulo, pie=\"[[x]\"):\n        for c in cosas:\n            use fila(c, n=_index + 1)\n        text \"[extra] de [titulo]\"\nlabel start:\n    call screen mochila(\"Bolsa de [oro]\")\n    \"[_return]\"\n";

#[test]
fn parameters_use_and_transclude() {
    let mut e = Engine::from_source(SRC).unwrap();
    assert!(e.warnings().is_empty(), "{:?}", e.warnings());
    let view = until_screen(&mut e);
    // Texts written as argument are interpolated only once.
    assert_eq!(texts(&view), ["Bolsa de 7", "1. llave", "2. mapa", "8 de Bolsa de 7", "[x]"]);
    let second = view.buttons()[1].actions[0].clone();
    assert_eq!(second, Action::Return(Value::Str("mapa".into())));
    e.run_action(&second).unwrap();
    assert!(matches!(e.next_event().unwrap(), Event::Say(d) if d.text == "mapa"));
}

#[test]
fn save_in_call_screen_with_arguments_loads() {
    let mut e = Engine::from_source(SRC).unwrap();
    until_screen(&mut e);
    let text = e.snapshot().unwrap().encode();
    let mut other = Engine::from_source(SRC).unwrap();
    other.restore(&Snapshot::decode(&text).unwrap()).unwrap();
    assert_eq!(texts(&until_screen(&mut other))[0], "Bolsa de 7");
}

#[test]
fn saves_from_previous_version_still_load() {
    // Made with renrs 0_16.
    let save = "at\tsub\t1\t543a352b488cc668\ncall\tstart\t2\t49bf3d6316c360c7\nvar\toro\ti\t5\n";
    let src = "default oro = 3\nscreen hud:\n    text \"[oro]\"\nscreen elegir:\n    textbutton \"a\" action Return(\"a\")\nlabel start:\n    show screen hud\n    $ oro += 2\n    call sub\n    \"fin [_return]\"\nlabel sub:\n    \"antes\"\n    call screen elegir\n    return\n";
    let mut e = Engine::from_source(src).unwrap();
    e.restore(&Snapshot::decode(save).unwrap()).unwrap();
    assert!(matches!(e.next_event().unwrap(), Event::CallScreen { name, .. } if name == "elegir"));
    assert_eq!(e.var("oro"), Some(&Value::Int(5)));
}

#[test]
fn variable_content_is_not_interpolated_again() {
    let src = "default apodo = \"[[oro]\"\ndefault oro = 1\nscreen s(a):\n    text a\nscreen t:\n    use s(apodo)\nlabel start:\n    $ apodo = \"[[\" + \"oro]\"\n    \"x\"\n";
    let mut e = Engine::from_source(src).unwrap();
    e.next_event().unwrap();
    assert_eq!(texts(&e.screen_view("t").unwrap()), ["[[oro]"]);
    let typo = "screen s(a):\n    text a\nlabel start:\n    show screen s(\"[nada]\")\n";
    assert_eq!(Engine::from_source(typo).err().unwrap().line, Some(4));
}

#[test]
fn argument_errors_appear_on_load() {
    let screens = "screen s(a, b=2):\n    text a\n";
    for (call, expected) in [
        ("show screen s", "missing the argument 'a'"),
        ("show screen s(1, 2, 3)", "no more"),
        ("call screen s(1, c=2)", "does not have the parameter 'c'"),
        ("show screen s(1, a=2)", "twice"),
        ("show screen s(a=1, 2)", "go at the end"),
        ("show screen s(nada)", "variable not defined"),
        ("show screen s(1", "parentheses"),
    ] {
        let err = Engine::from_source(&format!("{screens}label start:\n    {call}\n")).err().expect(call);
        assert!(err.msg.contains(expected), "{call}: {}", err.msg);
        assert_eq!(err.line, Some(4), "{call}");
    }
    for (body, expected) in [
        ("use nada", "does not exist"),
        ("use s", "is missing"),
        ("textbutton \"x\" action Show(\"s\", \"llave\")", "transition"),
        ("textbutton \"x\" action Show(\"s\")", "is missing"),
    ] {
        let src = format!("{screens}screen t:\n    {body}\nlabel start:\n    pass\n");
        let err = Engine::from_source(&src).err().expect(body);
        assert!(err.msg.contains(expected), "{body}: {}", err.msg);
    }
    // The parameter does not exist outside its screen.
    assert!(Engine::from_source(&format!("{screens}label start:\n    \"[a]\"\n")).is_err());
}

#[test]
fn self_using_screen_errors_without_hanging() {
    for body in ["    use r\n", "    use r\n    use r\n", "    use r:\n        transclude\n"] {
        let e = Engine::from_source(&format!("screen r:\n{body}label start:\n    pass\n")).unwrap();
        assert!(e.screen_view("r").unwrap_err().msg.contains("use"), "{body}");
    }
    // Recursion with an end is fine.
    let src = "screen cuenta(n):\n    text \"[n]\"\n    if n > 1:\n        use cuenta(n - 1)\nscreen t:\n    use cuenta(3)\nlabel start:\n    pass\n";
    let e = Engine::from_source(src).unwrap();
    assert_eq!(texts(&e.screen_view("t").unwrap()), ["3", "2", "1"]);
}

#[test]
fn call_screen_counts_buttons_of_used_screens() {
    let src =
        "screen ok:\n    textbutton \"ok\" action Return()\nscreen s:\n    use ok\nlabel start:\n    call screen s\n";
    let e = Engine::from_source(src).unwrap();
    assert!(e.warnings().is_empty(), "{:?}", e.warnings());
}
