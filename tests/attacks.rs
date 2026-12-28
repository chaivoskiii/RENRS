//! Bugs found by attacking the engine.
use renrs::{Engine, Event, Project};
use std::collections::HashMap;

fn says(e: &mut Engine) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    for _ in 0..200 {
        match e.next_event().map_err(|e| e.to_string())? {
            Event::Say(d) => out.push(d.text),
            Event::End => return Ok(out),
            _ => {}
        }
    }
    Err("no termina".into())
}

fn engine(src: &str) -> Engine {
    Engine::from_source(src).unwrap()
}

fn table(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
}

#[test]
fn translating_does_not_change_values() {
    let src = "screen s(p=\"Ana\"):\n    text \"Ana\"\n    text \"[p]\"\nlabel start:\n    call f(\"Ana\")\n    return\nlabel f(n):\n    if n == \"Ana\":\n        \"[n] [n!t]\"\n    return\n";
    let mut e = engine(src);
    e.set_translations(table(&[("Ana", "Anne")]));
    assert_eq!(says(&mut e).unwrap(), ["Ana Anne"]);
    let view = format!("{:?}", e.screen_view("s").unwrap());
    assert!(view.contains("Anne") && view.contains("\"Ana\""), "{view}");
}

#[test]
fn broken_translation_shows_original() {
    for bad in ["[nadie]", "[", "[1/0]"] {
        let mut e = engine("label start:\n    \"hola\"\n");
        e.set_translations(table(&[("hola", bad)]));
        assert_eq!(says(&mut e).unwrap(), ["hola"], "{bad}");
    }
}

#[test]
fn validate_reports_broken_translations() {
    let dir = std::env::temp_dir().join(format!("renrs-tlmal-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    Project::create(&dir, "p").unwrap();
    std::fs::write(dir.join("game/script.rpy"), "default n = 1\nlabel start:\n    \"a [n]\"\n    \"b\"\n    \"c\"\n")
        .unwrap();
    std::fs::create_dir_all(dir.join("game/tl")).unwrap();
    std::fs::write(dir.join("game/tl/en.tsv"), "a [n]\tA [n!t]\nb\t[nadie]\nc\t{b}C\n").unwrap();
    let warnings = Project::open(&dir).unwrap().check().unwrap();
    let tl: Vec<_> = warnings.iter().filter(|w| w.starts_with("tl/")).collect();
    assert_eq!(tl.len(), 2, "{tl:?}");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn arguments_respect_the_limit() {
    let src = "label start:\n    call f(\"aaaaaaaa\")\n    return\nlabel f(v):\n    call f(\"[v][v]\")\n    return\n";
    assert!(says(&mut engine(src)).unwrap_err().contains("too big"));
}

#[test]
fn extra_arguments_in_call_expression() {
    let src = "label start:\n    call expression \"sin\" pass (99)\n    return\nlabel sin:\n    return\n";
    assert!(says(&mut engine(src)).unwrap_err().contains("accepts 0"));
}

#[test]
fn init_python_with_operators() {
    let src = "init python:\n    x = 1\n    x += 4\n    x //= 2\n    l = [x]\n    l.append(9)\nlabel start:\n    \"[x] [l]\"\n";
    assert_eq!(says(&mut engine(src)).unwrap(), ["2 [2, 9]"]);
}

#[test]
fn too_much_nesting_errors_without_overflow() {
    let nested = |head: &str, line: &str, leaf: &str, n: usize| {
        let body: String = (0..n).map(|i| format!("{}{line}\n", "    ".repeat(i + 1))).collect();
        format!("{head}\n{body}{}{leaf}\nlabel start:\n    \"a\"\n", "    ".repeat(n + 1))
    };
    for (head, line, leaf) in [("label x:", "if True:", "\"a\""), ("screen s:", "vbox:", "text \"a\"")] {
        for n in [3000, 80] {
            let err = Engine::from_source(&nested(head, line, leaf, n)).err().unwrap().to_string();
            assert!(err.contains("nested"), "{head} {n}: {err}");
        }
        Engine::from_source(&nested(head, line, leaf, 40)).unwrap();
    }
}
