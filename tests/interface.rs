use renrs::screen::{Action, Kind, View};
use renrs::Engine;

fn engine(screens: &str) -> Engine {
    Engine::from_source(&format!(
        "default hp = 25\ndefault inv = [\"mapa\", \"llave\"]\n{screens}\nlabel start:\n    return\n"
    ))
    .unwrap()
}

fn all(v: &View) -> Vec<&View> {
    v.children.iter().flat_map(|c| std::iter::once(c).chain(all(c))).collect()
}

#[test]
fn images_bars_and_for() {
    let e = engine(
        "screen s:\n    frame:\n        background \"gui/panel.png\"\n        vbox:\n            add \"cara_[hp]\"\n            bar value hp range 100\n            for obj in inv:\n                text obj\n            imagebutton:\n                idle \"a.png\"\n                hover \"b.png\"\n                action Hide(\"s\")\n",
    );
    let view = e.screen_view("s").unwrap();
    let items = all(&view);
    assert_eq!(items[0].style.background.as_deref(), Some("gui/panel.png"));
    assert_eq!((items[2].kind, items[2].text.as_str()), (Kind::Image, "cara_25"));
    assert_eq!((items[3].kind, items[3].value), (Kind::Bar, 0.25));
    assert_eq!([items[4].text.as_str(), items[5].text.as_str()], ["mapa", "llave"]);
    assert_eq!(view.buttons()[0].style.hover.as_deref(), Some("b.png"));
    assert!(e.warnings().is_empty(), "{:?}", e.warnings());
}

#[test]
fn standard_screens_use_renpy_syntax() {
    let e = engine(
        "screen choice(items):\n    vbox:\n        for i in items:\n            textbutton i.caption action i.action\nscreen say(who, what):\n    frame:\n        text who id \"who\"\n        text what id \"what\"\nscreen main_menu():\n    vbox:\n        textbutton \"Jugar\" action Start()\n        textbutton \"Cargar\" action ShowMenu(\"load\")\n        textbutton \"Salir\" action Quit(confirm=False)\n",
    );
    assert!(e.warnings().is_empty(), "{:?}", e.warnings());
    // Two options with the same text are still different.
    let view = e.choice_view(&["si".into(), "si".into()]).unwrap();
    let actions: Vec<&Action> = view.buttons().iter().map(|b| &b.actions[0]).collect();
    assert_eq!(actions, [&Action::Choose(0), &Action::Choose(1)]);
    assert_eq!(view.buttons()[0].text, "si");
    let kinds: Vec<Kind> = all(&e.screen_view("say").unwrap()).iter().map(|v| v.kind).collect();
    assert_eq!(kinds, [Kind::Frame, Kind::Who, Kind::What]);
    let menu = e.screen_view("main_menu").unwrap();
    assert_eq!(menu.buttons()[1].actions[0], Action::ShowMenu("load".into()));
}

#[test]
fn warnings_and_errors() {
    let e = engine("screen say:\n    text \"hola\"\nscreen main_menu:\n    text \"x\"\n");
    assert_eq!(e.warnings().len(), 2, "{:?}", e.warnings());
    for bad in [
        "screen s:\n    bar value 1\n",
        "screen s:\n    imagebutton:\n        action Quit()\n",
        "screen s:\n    for x in:\n        text x\n",
        "screen s:\n    textbutton \"a\" action ShowMenu(\"otro\")\n",
    ] {
        assert!(Engine::from_source(&format!("{bad}label start:\n    return\n")).is_err(), "{bad}");
    }
    let e = engine("screen s:\n    for x in hp:\n        text x\n");
    assert!(e.screen_view("s").unwrap_err().to_string().contains("list"));
}
