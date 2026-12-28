use renrs::{Engine, Event, Snapshot};

fn play(e: &mut Engine) -> Result<Vec<String>, String> {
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

fn run(src: &str) -> Vec<String> {
    play(&mut Engine::from_source(src).unwrap()).unwrap()
}

#[test]
fn position_name_default_and_returned_value() {
    let src = "default quien = \"Ana\"\nlabel start:\n    call suma(2, c=5)\n    \"[_return]\"\n    call hola(\"[quien]\")\n    return\nlabel suma(a, b=10, c=0):\n    return a + b + c\nlabel hola(nombre):\n    \"Hola, [nombre]\"\n    return\n";
    assert_eq!(run(src), ["17", "Hola, Ana"]);
}

const RECURSIVE: &str = "default n = 100\nlabel start:\n    call baja(3)\n    \"fin [n]\"\n    return\nlabel baja(n):\n    \"baja [n]\"\n    if n > 1:\n        call baja(n - 1)\n    \"sube [n]\"\n    return\n";

#[test]
fn parameters_last_until_return() {
    assert_eq!(run(RECURSIVE), ["baja 3", "baja 2", "baja 1", "sube 1", "sube 2", "sube 3", "fin 100"]);
}

#[test]
fn save_and_load_inside_call_with_arguments() {
    let mut e = Engine::from_source(RECURSIVE).unwrap();
    for _ in 0..3 {
        e.next_event().unwrap();
    }
    let saved = e.snapshot().unwrap().encode();
    let mut other = Engine::from_source(RECURSIVE).unwrap();
    other.restore(&Snapshot::decode(&saved).unwrap()).unwrap();
    assert_eq!(play(&mut other).unwrap(), ["baja 1", "sube 1", "sube 2", "sube 3", "fin 100"]);
}

#[test]
fn jump_uses_default_values() {
    let src = "label start:\n    jump fin\nlabel fin(x=\"ya\"):\n    \"[x]\"\n";
    assert_eq!(run(src), ["ya"]);
}

#[test]
fn errors_on_load() {
    for (call, label, expected) in [
        ("call f", "f(a)", "missing the argument 'a'"),
        ("call f(1, 2)", "f(a)", "accepts 1"),
        ("call f(z=1)", "f(a=0)", "does not have the parameter 'z'"),
        ("call f(1, a=2)", "f(a)", "given twice"),
        ("jump f", "f(a)", "missing the argument 'a'"),
        ("call f(nada)", "f(a)", "nada"),
        ("call f", "f(a, a)", "repeated"),
    ] {
        let src = format!("label start:\n    {call}\nlabel {label}:\n    return\n");
        let err = Engine::from_source(&src).err().expect(call).to_string();
        assert!(err.contains(expected), "{call} / {label}: {err}");
    }
}
