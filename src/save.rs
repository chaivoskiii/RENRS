//! Snapshots of the running state ([`Snapshot`]): the base of saving and rollback.
//!
//! Positions are not saved as an instruction number but as *label + offset +
//! fingerprint*, so a save still loads even if the script is edited somewhere else.

use crate::compile::{Instr, Program};
use crate::error::{EngineError, Result};
use crate::expr::{Value, MAX_NESTING};
use std::collections::BTreeMap;
use std::path::Path;

/// Stable position inside the script.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Pos {
    label: String,
    offset: usize,
    mark: u64,
}

/// Engine state at one interaction (dialogue, menu or pause).
#[derive(Debug, Clone, PartialEq)]
pub struct Snapshot {
    pub(crate) at: Pos,
    pub(crate) calls: Vec<Pos>,
    /// Only the variables that are different from their initial value.
    pub(crate) vars: BTreeMap<String, Value>,
}

/// FNV-1a: stable between Rust versions (not like the standard `Hasher`).
pub(crate) fn fnv(s: &str) -> u64 {
    s.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3))
}

/// Fingerprint of an instruction. Does not include jump targets, which change when editing.
fn mark(i: &Instr) -> u64 {
    fnv(&match i {
        Instr::Say { who, text } => format!("say {who:?} {text:?}"),
        Instr::Menu { prompt, choices, .. } => {
            let texts: Vec<&str> = choices.iter().map(|c| c.text.as_str()).collect();
            format!("menu {prompt:?} {texts:?}")
        }
        Instr::Pause { .. } => "pause".to_string(),
        Instr::Call(t) => format!("call {t:?}"),
        // Without arguments, the old fingerprint: saved games are still valid.
        Instr::CallScreen(name, args) if args.is_empty() => format!("CallScreen({name:?})"),
        other => format!("{other:?}"),
    })
}

/// `pc` → stable position. `at` is the instruction that identifies the point (its fingerprint).
pub(crate) fn locate(p: &Program, at: usize) -> Pos {
    let (label, start) = p
        .labels
        .iter()
        .filter(|(_, &s)| s <= at)
        .max_by_key(|(name, &s)| (s, name.as_str()))
        .map(|(n, &s)| (n.clone(), s))
        .unwrap_or_default();
    Pos { label, offset: at - start, mark: p.instrs.get(at).map_or(0, mark) }
}

/// Stable position → `pc`. If the line moved inside its label, the closest one is found.
pub(crate) fn resolve(p: &Program, pos: &Pos) -> Result<usize> {
    let changed = || EngineError::new(format!("cannot load: the script changed too much in the label '{}'", pos.label));
    let start = *p.labels.get(&pos.label).ok_or_else(changed)?;
    let end = p.labels.values().copied().filter(|&s| s > start).min().unwrap_or(p.instrs.len());
    let want = start.saturating_add(pos.offset);
    (start..end).filter(|&i| mark(&p.instrs[i]) == pos.mark).min_by_key(|&i| i.abs_diff(want)).ok_or_else(changed)
}

/// Like [`resolve`], but if the line was edited it uses the closest dialogue, menu or pause to where
/// it was inside the same label. To reload the script while you write.
pub(crate) fn resolve_near(p: &Program, pos: &Pos) -> Result<usize> {
    resolve(p, pos).or_else(|e| {
        let start = *p.labels.get(&pos.label).ok_or_else(|| e.clone())?;
        let end = p.labels.values().copied().filter(|&s| s > start).min().unwrap_or(p.instrs.len());
        let want = start.saturating_add(pos.offset);
        (start..end)
            .filter(|&i| matches!(p.instrs[i], Instr::Say { .. } | Instr::Menu { .. } | Instr::Pause { .. }))
            .min_by_key(|&i| i.abs_diff(want))
            .ok_or(e)
    })
}

/// Writes to a temporary file and renames: a cut in the middle does not break the old file.
/// Creates the folder if it is missing.
pub fn write_atomic(path: &Path, content: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    // With the PID, console and window do not share the temporary file.
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    std::fs::write(&tmp, content)?;
    std::fs::rename(&tmp, path).inspect_err(|_e| {
        let _ = std::fs::remove_file(&tmp);
    })
}

/// Escapes a text so it fits in a tab separated field.
pub fn escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('\n', "\\n").replace('\r', "\\r").replace('\t', "\\t")
}

/// Inverse of [`escape`].
pub fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('t') => out.push('\t'),
            Some(o) => out.push(o),
            None => out.push('\\'),
        }
    }
    out
}

/// (type, content) without tabs or line breaks. Items of lists and dictionaries
/// go as `<type><length>:<content>`.
fn encode_value(v: &Value) -> (&'static str, String) {
    let item = |v: &Value| {
        let (t, s) = encode_value(v);
        format!("{t}{}:{s}", s.len())
    };
    match v {
        Value::Int(n) => ("i", n.to_string()),
        Value::Float(f) => ("f", format!("{f:?}")),
        Value::Bool(b) => ("b", b.to_string()),
        Value::Str(s) => ("s", escape(s)),
        Value::None => ("n", String::new()),
        Value::List(v) => ("l", v.iter().map(item).collect()),
        Value::Dict(d) => ("d", d.iter().map(|(k, v)| item(k) + &item(v)).collect()),
    }
}

fn decode_value(t: &str, s: &str, depth: usize) -> Option<Value> {
    Some(match t {
        "i" => Value::Int(s.parse().ok()?),
        "f" => Value::Float(s.parse().ok()?),
        "b" => Value::Bool(s.parse().ok()?),
        "s" => Value::Str(unescape(s)),
        "n" => Value::None,
        // Two levels of margin: variables put aside by `call` wrap the lists.
        "l" | "d" if depth < MAX_NESTING + 2 => {
            let mut items = Vec::new();
            let mut rest = s;
            while !rest.is_empty() {
                let (tag, tail) = (rest.get(..1)?, rest.get(1..)?);
                let (len, tail) = tail.split_once(':')?;
                let len: usize = len.parse().ok()?;
                items.push(decode_value(tag, tail.get(..len)?, depth + 1)?);
                rest = tail.get(len..)?;
            }
            if t == "l" {
                Value::List(items)
            } else {
                if items.len() % 2 != 0 {
                    return None;
                }
                Value::Dict(items.chunks(2).map(|p| (p[0].clone(), p[1].clone())).collect())
            }
        }
        _ => return None,
    })
}

/// Lines `var\tname\ttype\tvalue`.
pub fn encode_vars(vars: &BTreeMap<String, Value>) -> String {
    let mut out = String::new();
    for (name, v) in vars {
        let (t, s) = encode_value(v);
        out.push_str(&format!("var\t{}\t{t}\t{s}\n", escape(name)));
    }
    out
}

/// Inverse of [`encode_vars`]; lines that are not understood are skipped.
pub fn decode_vars(text: &str) -> Vec<(String, Value)> {
    text.lines()
        .filter_map(|line| match line.split('\t').collect::<Vec<_>>().as_slice() {
            ["var", name, t, s] => Some((unescape(name), decode_value(t, s, 0)?)),
            _ => None,
        })
        .collect()
}

impl Snapshot {
    /// Multiline text (`at`, `call`, `var`), with no external dependencies.
    pub fn encode(&self) -> String {
        let pos = |kind: &str, p: &Pos| format!("{kind}\t{}\t{}\t{:x}\n", escape(&p.label), p.offset, p.mark);
        let mut out = pos("at", &self.at);
        for c in &self.calls {
            out.push_str(&pos("call", c));
        }
        out.push_str(&encode_vars(&self.vars));
        out
    }

    /// Reads what [`Snapshot::encode`] makes; ignores lines of other types.
    pub fn decode(text: &str) -> Result<Snapshot> {
        let bad = || EngineError::new("damaged save file");
        let mut at = None;
        let mut calls = Vec::new();
        let mut vars = BTreeMap::new();
        for line in text.lines() {
            let f: Vec<&str> = line.split('\t').collect();
            match f.as_slice() {
                [kind @ ("at" | "call"), label, offset, mark] => {
                    let p = Pos {
                        label: unescape(label),
                        offset: offset.parse().map_err(|_| bad())?,
                        mark: u64::from_str_radix(mark, 16).map_err(|_| bad())?,
                    };
                    if *kind == "at" {
                        at = Some(p);
                    } else {
                        calls.push(p);
                    }
                }
                ["var", name, t, s] => {
                    let v = decode_value(t, s, 0).ok_or_else(bad)?;
                    vars.insert(unescape(name), v);
                }
                ["at" | "call" | "var", ..] => return Err(bad()),
                _ => {}
            }
        }
        Ok(Snapshot { at: at.ok_or_else(bad)?, calls, vars })
    }
}

#[cfg(test)]
mod nested_tests {
    use super::*;

    #[test]
    fn nested_lists_round_trip() {
        let v = Value::Dict(vec![
            (Value::Str("a:\t\n\\ñ".into()), Value::List(vec![Value::Int(1), Value::None, Value::List(vec![])])),
            (Value::Int(2), Value::Str("3:s".into())),
        ]);
        let (t, s) = encode_value(&v);
        assert!(!s.contains(['\t', '\n']));
        assert_eq!(decode_value(t, &s, 0), Some(v));
        for bad in ["i9:1", "s1", "x0:", "i1:1ñ"] {
            assert_eq!(decode_value("l", bad, 0), None, "{bad}");
        }
    }
}
