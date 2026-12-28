//! `screen` and `transform` (ATL) in the core.

use renrs::screen::{Action, Kind};
use renrs::{Engine, Event, Value};

const SRC: &str = r#"
default puntos = 1
default sonido = True

transform saltar:
    yoffset 0
    linear 0.5 yoffset -20
    easein 0.5 yoffset 0
    repeat

screen marcador:
    frame:
        xalign 1.0
        vbox:
            spacing 6
            text "Puntos: [puntos]"
            if puntos > 1:
                text "¡Bien!"
            else:
                text "Sigue así"
            textbutton "Subir" action SetVariable("puntos", puntos + 1)
            textbutton "Sonido" action ToggleVariable("sonido")

screen eleccion:
    modal True
    vbox:
        textbutton "Sí" action [SetVariable("puntos", 10), Return("si")]
        textbutton "Salir" action Jump("fuera")

label start:
    show eileen at left, saltar zorder 2
    show screen marcador
    call screen eleccion
    "Elegiste [_return] con [puntos]"
    return

label fuera:
    "fuera"
"#;

#[test]
fn show_with_transform_and_screens_are_sent() {
    let mut e = Engine::from_source(SRC).unwrap();
    assert!(e.warnings().is_empty(), "{:?}", e.warnings());
    match e.next_event().unwrap() {
        Event::Show { at, zorder, .. } => assert_eq!((at.as_deref(), zorder), (Some("left,saltar"), Some(2))),
        ev => panic!("{ev:?}"),
    }
    assert_eq!(e.transform("saltar").unwrap().period(), 1.0);
    assert_eq!(e.next_event().unwrap(), Event::ShowScreen { name: "marcador".into(), args: vec![] });
}

#[test]
fn screen_uses_variables_and_buttons_act() {
    let mut e = Engine::from_source(SRC).unwrap();
    let view = e.screen_view("marcador").unwrap();
    let texts: Vec<&str> = view.children[0].children[0]
        .children
        .iter()
        .filter(|v| v.kind == Kind::Text)
        .map(|v| v.text.as_str())
        .collect();
    assert_eq!(texts, ["Puntos: 1", "Sigue así"]);
    let buttons = view.buttons();
    assert_eq!(buttons.len(), 2);
    e.run_action(&buttons[0].actions[0]).unwrap();
    e.run_action(&buttons[1].actions[0]).unwrap();
    assert_eq!(e.var("puntos"), Some(&Value::Int(2)));
    assert_eq!(e.var("sonido"), Some(&Value::Bool(false)));
    let view = e.screen_view("marcador").unwrap();
    assert_eq!(view.children[0].children[0].children[1].text, "¡Bien!");
}

#[test]
fn call_screen_waits_return_and_keeps_value() {
    let mut e = Engine::from_source(SRC).unwrap();
    e.next_event().unwrap();
    e.next_event().unwrap();
    assert_eq!(e.next_event().unwrap(), Event::CallScreen { name: "eleccion".into(), args: vec![] });
    assert!(e.screen_is_modal("eleccion"));
    assert!(e.next_event().is_err(), "sigue pendiente");
    let view = e.screen_view("eleccion").unwrap();
    for a in &view.buttons()[0].actions {
        e.run_action(a).unwrap();
    }
    match e.next_event().unwrap() {
        Event::Say(d) => assert_eq!(d.text, "Elegiste si con 10"),
        ev => panic!("{ev:?}"),
    }
}

#[test]
fn jump_from_button_changes_label_and_snapshot_recovers_call_screen() {
    let mut e = Engine::from_source(SRC).unwrap();
    for _ in 0..3 {
        e.next_event().unwrap();
    }
    let snap = e.snapshot().expect("call screen es un punto de guardado");
    e.run_action(&Action::Jump("fuera".into())).unwrap();
    assert!(matches!(e.next_event().unwrap(), Event::Say(d) if d.text == "fuera"));
    e.restore(&snap).unwrap();
    assert_eq!(e.next_event().unwrap(), Event::CallScreen { name: "eleccion".into(), args: vec![] });
}

fn err(src: &str) -> renrs::EngineError {
    Engine::from_source(src).err().expect("debía fallar")
}

#[test]
fn errors_with_line() {
    let e = err("label start:\n    show screen nada\n");
    assert_eq!(e.line, Some(2));
    let e = err("transform t:\n    xalign 0.5\n    girar 3\nlabel start:\n    return\n");
    assert_eq!(e.line, Some(3));
    let e = err("transform t:\n    repeat\nlabel start:\n    return\n");
    assert_eq!(e.line, Some(1));
    let e = err("screen s:\n    textbutton \"x\" action SetVariable(\"nada\", 1)\nlabel start:\n    return\n");
    assert_eq!(e.line, Some(2));
    let e = err("screen s:\n    textbutton \"x\" action Jump(\"no_existe\")\nlabel start:\n    return\n");
    assert_eq!(e.line, Some(2));
    let e = err("screen s:\n    textbutton \"x\"\nlabel start:\n    return\n");
    assert_eq!(e.line, Some(2));
}

#[test]
fn warnings_for_unknown_transform_and_call_screen_without_exit() {
    let e = Engine::from_source(
        "screen s:\n    text \"hola\"\nlabel start:\n    show eileen at saltr\n    call screen s\n",
    )
    .unwrap();
    let w = e.warnings();
    assert_eq!(w.len(), 2, "{w:?}");
    assert!(w[0].starts_with("line 4:") && w[0].contains("saltr"));
    assert!(w[1].starts_with("line 5:") && w[1].contains("never end"));
}
