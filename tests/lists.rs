use renrs::{Engine, Event};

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

fn run(body: &str) -> Vec<String> {
    let src = format!("default inv = []\ndefault d = {{\"oro\": 5}}\nlabel start:\n{body}");
    says(&mut Engine::from_source(&src).unwrap())
}

#[test]
fn lists_and_dictionaries() {
    let body = r#"    $ inv.append("llave")
    $ inv.append("mapa")
    $ inv.remove("llave")
    $ inv += ["cuerda"]
    $ d["oro"] += 10
    $ d["vida"] = 3
    "[inv] [len(inv)] [inv[0]] [inv[-1]]"
    "[d['oro']] [d]"
    if "mapa" in inv and "vida" in d:
        "si"
    $ copia = inv
    $ inv.clear()
    "[inv] [copia]"
"#;
    assert_eq!(
        run(body),
        ["['mapa', 'cuerda'] 2 mapa cuerda", "15 {{'oro': 15, 'vida': 3}", "si", "[] ['mapa', 'cuerda']"]
    );
}

#[test]
fn errors_with_line() {
    for line in ["$ x = inv[0]", "$ x = d[\"no\"]", "$ inv.remove(1)", "$ d.append(1)"] {
        let mut e =
            Engine::from_source(&format!("default inv = []\ndefault d = {{}}\nlabel start:\n    {line}\n")).unwrap();
        let err = e.next_event().unwrap_err().to_string();
        assert!(err.contains("line 4"), "{line}: {err}");
    }
    // A variable never declared is found when loading, before playing.
    let err = Engine::from_source("label start:\n    $ nada.append(1)\n").err().unwrap();
    assert!(err.to_string().contains("nada"), "{err}");
    let deep = "default a = []\nlabel start:\n    while True:\n        $ a = [a]\n";
    assert!(Engine::from_source(deep).unwrap().next_event().unwrap_err().to_string().contains("nested"));
}

#[test]
fn dictionary_shows_whole_in_formatted_text() {
    let text = run("    \"[d]\"\n").remove(0);
    let shown: String = renrs::richtext::parse(&text).unwrap().chars.iter().map(|c| c.ch).collect();
    assert_eq!(shown, "{'oro': 5}");
}
