//! Language expressions: integers, text, booleans, variables and operators.
//! Used in `$ x = ...`, `if ...:`, menu conditions and `[x]` interpolation.

use crate::error::{EngineError, Result};
use std::collections::HashMap;
use std::fmt;

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Int(i64),
    Float(f64),
    Bool(bool),
    Str(String),
    None,
    /// Not like Python, it copies on assign: `b = a` does not share the list.
    List(Vec<Value>),
    /// In insertion order. Keys: text, integer or boolean.
    Dict(Vec<(Value, Value)>),
}

/// Maximum nesting of lists and dictionaries (the save format also needs it).
pub(crate) const MAX_NESTING: usize = 32;
const MAX_PARENS: usize = 40;
/// Maximum size of a text, list or dictionary (text bytes plus one point per item).
const MAX_SIZE: usize = 1_000_000;
const MAX_OPERATORS: usize = 400;

impl Value {
    fn nesting(&self) -> usize {
        match self {
            Value::List(v) => 1 + v.iter().map(Value::nesting).max().unwrap_or(0),
            Value::Dict(d) => 1 + d.iter().map(|(_, v)| v.nesting()).max().unwrap_or(0),
            _ => 0,
        }
    }

    fn size(&self) -> usize {
        match self {
            Value::Str(s) => s.len(),
            Value::List(v) => v.iter().map(|x| 1 + x.size()).sum(),
            Value::Dict(d) => d.iter().map(|(k, v)| 1 + k.size() + v.size()).sum(),
            _ => 0,
        }
    }

    pub(crate) fn checked(self) -> Result<Value> {
        if self.size() > MAX_SIZE {
            return Err(EngineError::new("the text, list or dictionary is too big"));
        }
        if self.nesting() > MAX_NESTING {
            return Err(EngineError::new("too many nested lists or dictionaries"));
        }
        Ok(self)
    }

    /// As it appears inside a list (texts between quotes).
    fn repr(&self) -> String {
        match self {
            Value::Str(s) => format!("'{}'", s.replace('\\', "\\\\").replace('\'', "\\'")),
            other => other.to_string(),
        }
    }
    pub fn truthy(&self) -> bool {
        match self {
            Value::Int(n) => *n != 0,
            Value::Float(f) => *f != 0.0,
            Value::Bool(b) => *b,
            Value::Str(s) => !s.is_empty(),
            Value::None => false,
            Value::List(v) => !v.is_empty(),
            Value::Dict(d) => !d.is_empty(),
        }
    }

    fn type_name(&self) -> &'static str {
        match self {
            Value::Int(_) => "integer number",
            Value::Float(_) => "decimal number",
            Value::Bool(_) => "booleano",
            Value::Str(_) => "texto",
            Value::None => "None",
            Value::List(_) => "lista",
            Value::Dict(_) => "diccionario",
        }
    }
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Value::Int(n) => write!(f, "{n}"),
            Value::Float(x) => write!(f, "{x:?}"),
            Value::Bool(true) => write!(f, "True"),
            Value::Bool(false) => write!(f, "False"),
            Value::Str(s) => write!(f, "{s}"),
            Value::None => write!(f, "None"),
            Value::List(v) => {
                write!(f, "[{}]", v.iter().map(Value::repr).collect::<Vec<_>>().join(", "))
            }
            Value::Dict(d) => {
                let items: Vec<String> = d.iter().map(|(k, v)| format!("{}: {}", k.repr(), v.repr())).collect();
                write!(f, "{{{}}}", items.join(", "))
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinOp {
    Or,
    And,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    Add,
    Sub,
    Mul,
    /// `//` (integer division, rounds down)
    FloorDiv,
    /// `/` (division with decimals)
    TrueDiv,
    Mod,
    In,
    NotIn,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnOp {
    Not,
    Neg,
}

#[derive(Debug, Clone)]
pub enum Expr {
    Lit(Value),
    Var(String),
    Unary(UnOp, Box<Expr>),
    Binary(BinOp, Box<Expr>, Box<Expr>),
    List(Vec<Expr>),
    Dict(Vec<(Expr, Expr)>),
    Index(Box<Expr>, Box<Expr>),
    /// `len(x)` and the internal operations `@append`, `@remove`, `@clear` and `@setitem`.
    Call(&'static str, Vec<Expr>),
}

fn overflow() -> EngineError {
    EngineError::new("number overflow")
}

fn as_f64(v: &Value) -> Option<f64> {
    match v {
        Value::Int(n) => Some(*n as f64),
        Value::Float(f) => Some(*f),
        _ => None,
    }
}

fn values_equal(l: &Value, r: &Value) -> bool {
    match (l, r) {
        (Value::List(a), Value::List(b)) => {
            return a.len() == b.len() && a.iter().zip(b).all(|(x, y)| values_equal(x, y))
        }
        (Value::Dict(a), Value::Dict(b)) => {
            return a.len() == b.len()
                && a.iter().all(|(k, v)| b.iter().any(|(k2, v2)| values_equal(k, k2) && values_equal(v, v2)))
        }
        _ => {}
    }
    match (as_f64(l), as_f64(r)) {
        (Some(a), Some(b)) => a == b,
        _ => l == r,
    }
}

fn cmp_result(op: BinOp, ord: std::cmp::Ordering) -> Value {
    use std::cmp::Ordering::*;
    Value::Bool(match op {
        BinOp::Lt => ord == Less,
        BinOp::Le => ord != Greater,
        BinOp::Gt => ord == Greater,
        _ => ord != Less,
    })
}

fn int_op(op: BinOp, a: i64, b: i64) -> Result<Value> {
    use BinOp as B;
    match op {
        B::Lt | B::Le | B::Gt | B::Ge => Ok(cmp_result(op, a.cmp(&b))),
        B::Add => a.checked_add(b).map(Value::Int).ok_or_else(overflow),
        B::Sub => a.checked_sub(b).map(Value::Int).ok_or_else(overflow),
        B::Mul => a.checked_mul(b).map(Value::Int).ok_or_else(overflow),
        B::TrueDiv => {
            if b == 0 {
                return Err(EngineError::new("division by zero"));
            }
            Ok(Value::Float(a as f64 / b as f64))
        }
        B::FloorDiv => {
            if b == 0 {
                return Err(EngineError::new("division by zero"));
            }
            // Rounding down (like Python `//`).
            let q = a.checked_div(b).ok_or_else(overflow)?;
            Ok(Value::Int(if a % b != 0 && ((a < 0) != (b < 0)) { q - 1 } else { q }))
        }
        B::Mod => {
            if b == 0 {
                return Err(EngineError::new("modulo by zero"));
            }
            // The result takes the sign of the divisor (like Python `%`).
            let r = a.checked_rem(b).ok_or_else(overflow)?;
            Ok(Value::Int(if r != 0 && ((r < 0) != (b < 0)) { r + b } else { r }))
        }
        _ => Err(EngineError::new("operation not valid between numbers")),
    }
}

fn float_op(op: BinOp, a: f64, b: f64) -> Result<Value> {
    use BinOp as B;
    match op {
        B::Lt | B::Le | B::Gt | B::Ge => a
            .partial_cmp(&b)
            .map(|o| cmp_result(op, o))
            .ok_or_else(|| EngineError::new("comparison with a value that is not a number (NaN)")),
        B::Add => Ok(Value::Float(a + b)),
        B::Sub => Ok(Value::Float(a - b)),
        B::Mul => Ok(Value::Float(a * b)),
        B::TrueDiv | B::FloorDiv | B::Mod if b == 0.0 => Err(EngineError::new("division by zero")),
        B::TrueDiv => Ok(Value::Float(a / b)),
        B::FloorDiv => Ok(Value::Float((a / b).floor())),
        B::Mod => Ok(Value::Float(a - b * (a / b).floor())),
        _ => Err(EngineError::new("operation not valid between numbers")),
    }
}

/// Applies a binary operator (no short circuit) to two values already evaluated.
pub fn binary(op: BinOp, l: Value, r: Value) -> Result<Value> {
    use BinOp as B;
    match (op, &l, &r) {
        (B::Eq, _, _) => return Ok(Value::Bool(values_equal(&l, &r))),
        (B::Ne, _, _) => return Ok(Value::Bool(!values_equal(&l, &r))),
        (B::Add, Value::List(a), Value::List(b)) => return Value::List(a.iter().chain(b).cloned().collect()).checked(),
        (B::In | B::NotIn, item, Value::List(v)) => {
            let found = v.iter().any(|x| values_equal(x, item));
            return Ok(Value::Bool(if op == B::In { found } else { !found }));
        }
        (B::In | B::NotIn, key, Value::Dict(d)) => {
            let found = d.iter().any(|(k, _)| values_equal(k, key));
            return Ok(Value::Bool(if op == B::In { found } else { !found }));
        }
        (B::In | B::NotIn, Value::Str(a), Value::Str(b)) => {
            let found = b.contains(a.as_str());
            return Ok(Value::Bool(if op == B::In { found } else { !found }));
        }
        (B::Lt | B::Le | B::Gt | B::Ge, Value::Str(a), Value::Str(b)) => return Ok(cmp_result(op, a.cmp(b))),
        (B::Add, Value::Str(a), Value::Str(b)) => return Value::Str(format!("{a}{b}")).checked(),
        _ => {}
    }
    match (&l, &r) {
        (Value::Int(a), Value::Int(b)) => int_op(op, *a, *b),
        _ => match (as_f64(&l), as_f64(&r)) {
            (Some(a), Some(b)) => float_op(op, a, b),
            _ => Err(EngineError::new(format!("operation not valid between {} and {}", l.type_name(), r.type_name()))),
        },
    }
}

/// Maximum items of `range()`.
const MAX_RANGE: i128 = 10_000;

thread_local!(static RNG: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) });

/// Runs `f` allowing `renpy.random` from `state`; also returns the final state.
pub(crate) fn with_rng<T>(state: u64, f: impl FnOnce() -> T) -> (T, u64) {
    RNG.with(|r| r.set(Some(state)));
    let out = f();
    let end = RNG.with(|r| r.replace(None));
    (out, end.unwrap_or(state))
}

/// Integer in `0..n` (splitmix64).
fn random_below(n: u64) -> Result<u64> {
    RNG.with(|r| {
        let state = r.get().ok_or_else(|| {
            EngineError::new("renpy.random can only be used in '$', 'if', 'while', 'for' and 'return'")
        })?;
        let state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        r.set(Some(state));
        let mut z = (state ^ (state >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        Ok((z ^ (z >> 31)) % n)
    })
}

/// `range(end)`, `range(start, end)` or `range(start, end, step)`.
fn range(args: &[Value]) -> Result<Value> {
    let nums: Vec<i128> = args
        .iter()
        .map(|v| match v {
            Value::Int(n) => Ok(i128::from(*n)),
            _ => Err(EngineError::new("range() only accepts integer numbers")),
        })
        .collect::<Result<_>>()?;
    let (start, stop, step) = match nums[..] {
        [stop] => (0, stop, 1),
        [start, stop] => (start, stop, 1),
        [start, stop, step] if step != 0 => (start, stop, step),
        _ => return Err(EngineError::new("range() does not accept a step of 0")),
    };
    let count = ((stop - start + step - step.signum()) / step).max(0);
    if count > MAX_RANGE {
        return Err(EngineError::new(format!("range() accepts at most {MAX_RANGE} items")));
    }
    Ok(Value::List((0..count).map(|i| Value::Int((start + i * step) as i64)).collect()))
}

impl Expr {
    pub fn eval(&self, vars: &HashMap<String, Value>) -> Result<Value> {
        match self {
            Expr::Lit(v) => Ok(v.clone()),
            Expr::Var(n) => {
                vars.get(n).cloned().ok_or_else(|| EngineError::new(format!("variable not defined: '{n}'")))
            }
            Expr::Unary(op, e) => {
                let v = e.eval(vars)?;
                match op {
                    UnOp::Not => Ok(Value::Bool(!v.truthy())),
                    UnOp::Neg => match v {
                        Value::Int(n) => n.checked_neg().map(Value::Int).ok_or_else(overflow),
                        Value::Float(f) => Ok(Value::Float(-f)),
                        other => {
                            Err(EngineError::new(format!("you cannot negate a value of type {}", other.type_name())))
                        }
                    },
                }
            }
            Expr::Binary(BinOp::Or, a, b) => {
                let l = a.eval(vars)?;
                if l.truthy() {
                    Ok(l)
                } else {
                    b.eval(vars)
                }
            }
            Expr::Binary(BinOp::And, a, b) => {
                let l = a.eval(vars)?;
                if !l.truthy() {
                    Ok(l)
                } else {
                    b.eval(vars)
                }
            }
            Expr::Binary(op, a, b) => binary(*op, a.eval(vars)?, b.eval(vars)?),
            Expr::List(items) => Value::List(items.iter().map(|e| e.eval(vars)).collect::<Result<_>>()?).checked(),
            Expr::Dict(items) => {
                let mut d = Vec::new();
                for (k, v) in items {
                    dict_set(&mut d, k.eval(vars)?, v.eval(vars)?)?;
                }
                Value::Dict(d).checked()
            }
            Expr::Index(c, i) => index(&c.eval(vars)?, &i.eval(vars)?),
            // Only the chosen branch is evaluated.
            Expr::Call("@if", args) => {
                let branch = if args[0].eval(vars)?.truthy() { 1 } else { 2 };
                args[branch].eval(vars)
            }
            Expr::Call(name, args) => call(name, args.iter().map(|e| e.eval(vars)).collect::<Result<_>>()?),
        }
    }
}

impl Expr {
    /// Names of variables that the expression reads.
    pub fn vars(&self, out: &mut Vec<String>) {
        match self {
            Expr::Lit(_) => {}
            Expr::List(v) | Expr::Call(_, v) => v.iter().for_each(|e| e.vars(out)),
            Expr::Dict(d) => d.iter().for_each(|(k, v)| {
                k.vars(out);
                v.vars(out);
            }),
            Expr::Index(a, b) => {
                a.vars(out);
                b.vars(out);
            }
            Expr::Var(n) => out.push(n.clone()),
            Expr::Unary(_, e) => e.vars(out),
            Expr::Binary(_, a, b) => {
                a.vars(out);
                b.vars(out);
            }
        }
    }
}

fn list_position(len: usize, i: &Value) -> Result<usize> {
    let Value::Int(i) = i else {
        return Err(EngineError::new("the index must be an integer number"));
    };
    let pos = if *i < 0 { i.checked_add(len as i64) } else { Some(*i) };
    pos.and_then(|p| usize::try_from(p).ok())
        .filter(|p| *p < len)
        .ok_or_else(|| EngineError::new(format!("index {i} is outside the list (it has {len})")))
}

fn missing_key(key: &Value) -> EngineError {
    EngineError::new(format!("the key {} is not in the dictionary", key.repr()))
}

fn dict_set(d: &mut Vec<(Value, Value)>, key: Value, value: Value) -> Result<()> {
    if !matches!(key, Value::Str(_) | Value::Int(_) | Value::Bool(_)) {
        return Err(EngineError::new("keys must be text, integer or boolean"));
    }
    match d.iter_mut().find(|(k, _)| *k == key) {
        Some(slot) => slot.1 = value,
        None => d.push((key, value)),
    }
    Ok(())
}

fn index(container: &Value, i: &Value) -> Result<Value> {
    match container {
        Value::List(v) => Ok(v[list_position(v.len(), i)?].clone()),
        Value::Str(s) => {
            let chars: Vec<char> = s.chars().collect();
            Ok(Value::Str(chars[list_position(chars.len(), i)?].to_string()))
        }
        Value::Dict(d) => d.iter().find(|(k, _)| k == i).map(|(_, v)| v.clone()).ok_or_else(|| missing_key(i)),
        other => Err(EngineError::new(format!("you cannot index a value of type {}", other.type_name()))),
    }
}

fn call(name: &str, args: Vec<Value>) -> Result<Value> {
    if name == "range" {
        return range(&args);
    }
    if name == "@randint" {
        let [Value::Int(a), Value::Int(b)] = args[..] else {
            return Err(EngineError::new("renpy.random.randint() needs two integers"));
        };
        let span = u64::try_from(i128::from(b) - i128::from(a) + 1).ok().filter(|n| *n > 0);
        let span = span.ok_or_else(|| EngineError::new("renpy.random.randint(): the range is empty"))?;
        return Ok(Value::Int(a.wrapping_add(random_below(span)? as i64)));
    }
    let mut args = args.into_iter();
    let first = args.next().ok_or_else(|| EngineError::new("arguments are missing"))?;
    let mut next = || args.next().ok_or_else(|| EngineError::new("arguments are missing"));
    match (name, first) {
        ("len", Value::Str(s)) => Ok(Value::Int(s.chars().count() as i64)),
        ("@strip", Value::Str(s)) => Ok(Value::Str(s.trim().to_string())),
        ("@upper", Value::Str(s)) => Ok(Value::Str(s.to_uppercase())),
        ("@lower", Value::Str(s)) => Ok(Value::Str(s.to_lowercase())),
        ("@capitalize", Value::Str(s)) => {
            let mut chars = s.chars();
            let first: String = chars.next().into_iter().flat_map(char::to_uppercase).collect();
            Ok(Value::Str(first + &chars.as_str().to_lowercase()))
        }
        ("len", Value::List(v)) => Ok(Value::Int(v.len() as i64)),
        ("@choice", Value::List(v)) if !v.is_empty() => Ok(v[random_below(v.len() as u64)? as usize].clone()),
        ("@iter", Value::List(v)) => Ok(Value::List(v)),
        ("@iter", Value::Dict(d)) => Ok(Value::List(d.into_iter().map(|(k, _)| k).collect())),
        ("@iter", Value::Str(s)) => Ok(Value::List(s.chars().map(|c| Value::Str(c.to_string())).collect())),
        ("len", Value::Dict(d)) => Ok(Value::Int(d.len() as i64)),
        ("@append", Value::List(mut v)) => {
            v.push(next()?);
            Value::List(v).checked()
        }
        ("@remove", Value::List(mut v)) => {
            let item = next()?;
            let at = v
                .iter()
                .position(|x| values_equal(x, &item))
                .ok_or_else(|| EngineError::new(format!("{} is not in the list", item.repr())))?;
            v.remove(at);
            Ok(Value::List(v))
        }
        ("@remove", Value::Dict(mut d)) => {
            let key = next()?;
            let at = d.iter().position(|(k, _)| *k == key).ok_or_else(|| missing_key(&key))?;
            d.remove(at);
            Ok(Value::Dict(d))
        }
        ("@clear", Value::List(_)) => Ok(Value::List(Vec::new())),
        ("@clear", Value::Dict(_)) => Ok(Value::Dict(Vec::new())),
        ("@setitem", Value::List(mut v)) => {
            let at = list_position(v.len(), &next()?)?;
            v[at] = next()?;
            Value::List(v).checked()
        }
        ("@setitem", Value::Dict(mut d)) => {
            let key = next()?;
            dict_set(&mut d, key, next()?)?;
            Value::Dict(d).checked()
        }
        (_, other) => Err(EngineError::new(format!(
            "'{}' cannot be used with a value of type {}",
            name.trim_start_matches('@'),
            other.type_name()
        ))),
    }
}

/// Splits the marks of an interpolation: `name!tq` → (`name`, `tq`).
pub fn split_flags(src: &str) -> (&str, &str) {
    let src = src.trim();
    match src.rsplit_once('!') {
        Some((e, f)) if !f.is_empty() && f.chars().all(|c| "qtulc".contains(c)) => (e, f),
        _ => (src, ""),
    }
}

/// Piece of a text with interpolation.
#[derive(Debug, Clone, PartialEq)]
pub enum Piece {
    Lit(String),
    /// Code of the expression between brackets, without the brackets.
    Expr(String),
}

/// Splits a text into literals and `[x]` expressions (`[[` gives a literal `[`).
pub fn split_interp(text: &str) -> Result<Vec<Piece>> {
    let mut out = Vec::new();
    let mut lit = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '[' {
            lit.push(c);
            continue;
        }
        if chars.peek() == Some(&'[') {
            chars.next();
            lit.push('[');
            continue;
        }
        let mut inner = String::new();
        let mut closed = false;
        // `[inv[0]]`: the end is the one that balances the brackets, outside quotes.
        let (mut depth, mut quote) = (0usize, None);
        for ch in chars.by_ref() {
            match (quote, ch) {
                (Some(q), _) if ch == q => quote = None,
                (Some(_), _) => {}
                (None, '"' | '\'') => quote = Some(ch),
                (None, '[') => depth += 1,
                (None, ']') if depth == 0 => {
                    closed = true;
                    break;
                }
                (None, ']') => depth -= 1,
                _ => {}
            }
            inner.push(ch);
        }
        if !closed {
            return Err(EngineError::new(format!(
                "'[' not closed in the text \"{text}\" (use [[ for a literal bracket)"
            )));
        }
        if !lit.is_empty() {
            out.push(Piece::Lit(std::mem::take(&mut lit)));
        }
        out.push(Piece::Expr(inner));
    }
    if !lit.is_empty() {
        out.push(Piece::Lit(lit));
    }
    Ok(out)
}

// ───────────────────────────── Lexer ─────────────────────────────

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Num(i64),
    Float(f64),
    Str(String),
    Ident(String),
    Op(&'static str),
    LParen,
    RParen,
    /// `[ ] { } , :`
    Punct(char),
}

fn lex(src: &str) -> Result<Vec<Tok>> {
    let chars: Vec<char> = src.chars().collect();
    let mut i = 0;
    let mut toks = Vec::new();
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        if c.is_ascii_digit() {
            let start = i;
            while i < chars.len() && chars[i].is_ascii_digit() {
                i += 1;
            }
            if i + 1 < chars.len() && chars[i] == '.' && chars[i + 1].is_ascii_digit() {
                i += 1;
                while i < chars.len() && chars[i].is_ascii_digit() {
                    i += 1;
                }
                let s: String = chars[start..i].iter().collect();
                let f = s.parse::<f64>().map_err(|_| EngineError::new(format!("decimal number not valid: {s}")))?;
                toks.push(Tok::Float(f));
                continue;
            }
            let s: String = chars[start..i].iter().collect();
            let n = s.parse::<i64>().map_err(|_| EngineError::new(format!("number too big: {s}")))?;
            toks.push(Tok::Num(n));
            continue;
        }
        if c.is_alphabetic() || c == '_' {
            let start = i;
            while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            let mut word: String = chars[start..i].iter().collect();
            // `persistent.name` is one single variable.
            if word == "persistent" && chars.get(i) == Some(&'.') {
                let mut end = i + 1;
                while chars.get(end).is_some_and(|c| c.is_alphanumeric() || *c == '_') {
                    end += 1;
                }
                if end > i + 1 {
                    word = chars[start..end].iter().collect();
                    i = end;
                }
            }
            // The only functions with a dot that are accepted.
            if word == "renpy" {
                for full in ["renpy.random.randint", "renpy.random.choice"] {
                    let end = start + full.len();
                    let found = chars.get(start..end).is_some_and(|w| w.iter().copied().eq(full.chars()));
                    if found && !chars.get(end).is_some_and(|c| c.is_alphanumeric() || *c == '_') {
                        (word, i) = (full.to_string(), end);
                    }
                }
            }
            toks.push(Tok::Ident(word));
            continue;
        }
        if c == '"' || c == '\'' {
            let quote = c;
            i += 1;
            let mut s = String::new();
            let mut closed = false;
            while i < chars.len() {
                let ch = chars[i];
                i += 1;
                if ch == '\\' && i < chars.len() {
                    let n = chars[i];
                    i += 1;
                    s.push(match n {
                        'n' => '\n',
                        't' => '\t',
                        o => o,
                    });
                } else if ch == quote {
                    closed = true;
                    break;
                } else {
                    s.push(ch);
                }
            }
            if !closed {
                return Err(EngineError::new("string not closed in the expression"));
            }
            toks.push(Tok::Str(s));
            continue;
        }
        let two: String = chars[i..(i + 2).min(chars.len())].iter().collect();
        let op2 = match two.as_str() {
            "==" => Some("=="),
            "!=" => Some("!="),
            "<=" => Some("<="),
            ">=" => Some(">="),
            "//" => Some("//"),
            _ => None,
        };
        if let Some(op) = op2 {
            toks.push(Tok::Op(op));
            i += 2;
            continue;
        }
        match c {
            '<' => toks.push(Tok::Op("<")),
            '>' => toks.push(Tok::Op(">")),
            '+' => toks.push(Tok::Op("+")),
            '-' => toks.push(Tok::Op("-")),
            '*' => toks.push(Tok::Op("*")),
            '%' => toks.push(Tok::Op("%")),
            '[' | ']' | '{' | '}' | ',' | ':' | '.' => toks.push(Tok::Punct(c)),
            '(' => toks.push(Tok::LParen),
            ')' => toks.push(Tok::RParen),
            '/' => toks.push(Tok::Op("/")),
            other => return Err(EngineError::new(format!("symbol not recognized: '{other}'"))),
        }
        i += 1;
    }
    Ok(toks)
}

// ───────────────────────────── Parser ─────────────────────────────

struct P {
    toks: Vec<Tok>,
    pos: usize,
}

impl P {
    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.pos)
    }

    fn bump(&mut self) -> Option<Tok> {
        let t = self.toks.get(self.pos).cloned();
        if t.is_some() {
            self.pos += 1;
        }
        t
    }

    fn peek_kw(&self, kw: &str) -> bool {
        matches!(self.peek(), Some(Tok::Ident(s)) if s == kw)
    }

    fn peek_op(&self) -> Option<&'static str> {
        match self.peek() {
            Some(Tok::Op(o)) => Some(*o),
            _ => None,
        }
    }

    /// `a if condition else b`
    fn ternary(&mut self) -> Result<Expr> {
        let value = self.or()?;
        if !self.peek_kw("if") {
            return Ok(value);
        }
        self.pos += 1;
        let cond = self.or()?;
        if !self.peek_kw("else") {
            return Err(EngineError::new("'else' is missing in 'a if condition else b'"));
        }
        self.pos += 1;
        let other = self.ternary()?;
        Ok(Expr::Call("@if", vec![cond, value, other]))
    }

    /// Arguments of a function, with its name already read.
    fn args(&mut self, name: &'static str, counts: std::ops::RangeInclusive<usize>) -> Result<Expr> {
        let usage = || EngineError::new(format!("arguments not valid in {}()", name.trim_start_matches('@')));
        if self.bump() != Some(Tok::LParen) {
            return Err(usage());
        }
        let mut args = Vec::new();
        while self.peek() != Some(&Tok::RParen) {
            args.push(self.ternary()?);
            if !self.eat(',') {
                break;
            }
        }
        if self.bump() != Some(Tok::RParen) || !counts.contains(&args.len()) {
            return Err(usage());
        }
        Ok(Expr::Call(name, args))
    }

    fn or(&mut self) -> Result<Expr> {
        let mut l = self.and()?;
        while self.peek_kw("or") {
            self.pos += 1;
            let r = self.and()?;
            l = Expr::Binary(BinOp::Or, Box::new(l), Box::new(r));
        }
        Ok(l)
    }

    fn and(&mut self) -> Result<Expr> {
        let mut l = self.not()?;
        while self.peek_kw("and") {
            self.pos += 1;
            let r = self.not()?;
            l = Expr::Binary(BinOp::And, Box::new(l), Box::new(r));
        }
        Ok(l)
    }

    fn not(&mut self) -> Result<Expr> {
        if self.peek_kw("not") {
            self.pos += 1;
            Ok(Expr::Unary(UnOp::Not, Box::new(self.not()?)))
        } else {
            self.cmp()
        }
    }

    fn cmp(&mut self) -> Result<Expr> {
        let l = self.add()?;
        if self.peek_kw("in") {
            self.pos += 1;
            let r = self.add()?;
            return Ok(Expr::Binary(BinOp::In, Box::new(l), Box::new(r)));
        }
        if self.peek_kw("not") && matches!(self.toks.get(self.pos + 1), Some(Tok::Ident(s)) if s == "in") {
            self.pos += 2;
            let r = self.add()?;
            return Ok(Expr::Binary(BinOp::NotIn, Box::new(l), Box::new(r)));
        }
        let op = match self.peek_op() {
            Some("==") => BinOp::Eq,
            Some("!=") => BinOp::Ne,
            Some("<") => BinOp::Lt,
            Some("<=") => BinOp::Le,
            Some(">") => BinOp::Gt,
            Some(">=") => BinOp::Ge,
            _ => return Ok(l),
        };
        self.pos += 1;
        let r = self.add()?;
        Ok(Expr::Binary(op, Box::new(l), Box::new(r)))
    }

    fn add(&mut self) -> Result<Expr> {
        let mut l = self.mul()?;
        loop {
            let op = match self.peek_op() {
                Some("+") => BinOp::Add,
                Some("-") => BinOp::Sub,
                _ => break,
            };
            self.pos += 1;
            let r = self.mul()?;
            l = Expr::Binary(op, Box::new(l), Box::new(r));
        }
        Ok(l)
    }

    fn mul(&mut self) -> Result<Expr> {
        let mut l = self.unary()?;
        loop {
            let op = match self.peek_op() {
                Some("*") => BinOp::Mul,
                Some("//") => BinOp::FloorDiv,
                Some("/") => BinOp::TrueDiv,
                Some("%") => BinOp::Mod,
                _ => break,
            };
            self.pos += 1;
            let r = self.unary()?;
            l = Expr::Binary(op, Box::new(l), Box::new(r));
        }
        Ok(l)
    }

    fn unary(&mut self) -> Result<Expr> {
        if self.peek_op() == Some("-") {
            self.pos += 1;
            Ok(Expr::Unary(UnOp::Neg, Box::new(self.unary()?)))
        } else {
            self.postfix()
        }
    }

    fn eat(&mut self, c: char) -> bool {
        let found = self.peek() == Some(&Tok::Punct(c));
        if found {
            self.pos += 1;
        }
        found
    }

    fn expect(&mut self, c: char) -> Result<()> {
        if self.eat(c) {
            Ok(())
        } else {
            Err(EngineError::new(format!("'{c}' was expected")))
        }
    }

    fn postfix(&mut self) -> Result<Expr> {
        let mut e = self.atom()?;
        // Each method nests the tree one more level: limited like the rest.
        for _ in 0..MAX_PARENS {
            if self.eat('[') {
                let i = self.ternary()?;
                self.expect(']')?;
                e = Expr::Index(Box::new(e), Box::new(i));
            } else if self.eat('.') {
                e = self.method(e)?;
            } else {
                return Ok(e);
            }
        }
        if matches!(self.peek(), Some(Tok::Punct('[' | '.'))) {
            return Err(EngineError::new("the expression is too complex: split it into several"));
        }
        Ok(e)
    }

    /// `.strip()`, `.upper()`, `.lower()` and `.capitalize()` of a text.
    fn method(&mut self, target: Expr) -> Result<Expr> {
        let usage = || EngineError::new("after a '.' only strip(), upper(), lower() and capitalize() are accepted");
        let name = match self.bump() {
            Some(Tok::Ident(s)) => match s.as_str() {
                "strip" => "@strip",
                "upper" => "@upper",
                "lower" => "@lower",
                "capitalize" => "@capitalize",
                _ => return Err(usage()),
            },
            _ => return Err(usage()),
        };
        if self.bump() != Some(Tok::LParen) || self.bump() != Some(Tok::RParen) {
            return Err(usage());
        }
        Ok(Expr::Call(name, vec![target]))
    }

    fn atom(&mut self) -> Result<Expr> {
        match self.bump() {
            Some(Tok::Num(n)) => Ok(Expr::Lit(Value::Int(n))),
            Some(Tok::Float(f)) => Ok(Expr::Lit(Value::Float(f))),
            Some(Tok::Str(s)) => Ok(Expr::Lit(Value::Str(s))),
            Some(Tok::Ident(s)) => match s.as_str() {
                "True" => Ok(Expr::Lit(Value::Bool(true))),
                "False" => Ok(Expr::Lit(Value::Bool(false))),
                "None" => Ok(Expr::Lit(Value::None)),
                "and" | "or" | "not" | "in" => Err(EngineError::new(format!("operator '{s}' in an unexpected place"))),
                "len" if self.peek() == Some(&Tok::LParen) => {
                    self.pos += 1;
                    let arg = self.ternary()?;
                    match self.bump() {
                        Some(Tok::RParen) => Ok(Expr::Call("len", vec![arg])),
                        _ => Err(EngineError::new("usage: len(value)")),
                    }
                }
                "range" if self.peek() == Some(&Tok::LParen) => self.args("range", 1..=3),
                "renpy.random.randint" => self.args("@randint", 2..=2),
                "renpy.random.choice" => self.args("@choice", 1..=1),
                "if" | "else" => Err(EngineError::new(format!("'{s}' in an unexpected place"))),
                _ => Ok(Expr::Var(s)),
            },
            Some(Tok::Punct('[')) => {
                let mut items = Vec::new();
                while !self.eat(']') {
                    items.push(self.ternary()?);
                    if !self.eat(',') {
                        self.expect(']')?;
                        break;
                    }
                }
                Ok(Expr::List(items))
            }
            Some(Tok::Punct('{')) => {
                let mut items = Vec::new();
                while !self.eat('}') {
                    let key = self.ternary()?;
                    self.expect(':')?;
                    items.push((key, self.ternary()?));
                    if !self.eat(',') {
                        self.expect('}')?;
                        break;
                    }
                }
                Ok(Expr::Dict(items))
            }
            Some(Tok::LParen) => {
                let e = self.ternary()?;
                match self.bump() {
                    Some(Tok::RParen) => Ok(e),
                    _ => Err(EngineError::new("the closing parenthesis ')' is missing")),
                }
            }
            Some(t) => Err(EngineError::new(format!("unexpected symbol in the expression: {t:?}"))),
            None => Err(EngineError::new("the expression is not complete")),
        }
    }
}

/// Turns the text of an expression into a tree that can be evaluated.
pub fn parse_expr(src: &str) -> Result<Expr> {
    let toks = lex(src)?;
    if toks.is_empty() {
        return Err(EngineError::new("an expression was expected"));
    }
    // Parser, evaluation and freeing of the tree are recursive: depth is limited.
    let (mut open, mut deepest, mut ops) = (0usize, 0usize, 0usize);
    for t in &toks {
        match t {
            Tok::LParen | Tok::Punct('[' | '{') => {
                open += 1;
                deepest = deepest.max(open);
            }
            Tok::RParen | Tok::Punct(']' | '}') => open = open.saturating_sub(1),
            Tok::Op(_) => ops += 1,
            Tok::Ident(w) if matches!(w.as_str(), "not" | "and" | "or" | "in" | "if") => ops += 1,
            _ => {}
        }
    }
    if deepest > MAX_PARENS || ops > MAX_OPERATORS {
        return Err(EngineError::new("the expression is too complex: split it into several"));
    }
    let mut p = P { toks, pos: 0 };
    let e = p.ternary()?;
    if p.pos != p.toks.len() {
        return Err(EngineError::new(format!("unexpected symbol in the expression: {:?}", p.toks[p.pos])));
    }
    Ok(e)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(src: &str) -> Result<Value> {
        parse_expr(src)?.eval(&HashMap::new())
    }

    #[test]
    fn arithmetic_and_precedence() {
        assert_eq!(ev("1 + 2 * 3").unwrap(), Value::Int(7));
        assert_eq!(ev("(1 + 2) * 3").unwrap(), Value::Int(9));
        assert_eq!(ev("-7 // 2").unwrap(), Value::Int(-4));
        assert_eq!(ev("-7 % 3").unwrap(), Value::Int(2));
    }

    #[test]
    fn logic_and_comparisons() {
        assert_eq!(ev("1 < 2 and not (3 == 4)").unwrap(), Value::Bool(true));
        assert_eq!(ev("'a' + 'b' == 'ab'").unwrap(), Value::Bool(true));
        assert_eq!(ev("0 or 'x'").unwrap(), Value::Str("x".into()));
    }

    #[test]
    fn decimals_and_membership() {
        assert_eq!(ev("1 / 2").unwrap(), Value::Float(0.5));
        assert_eq!(ev("1.5 + 1").unwrap(), Value::Float(2.5));
        assert_eq!(ev("2 == 2.0").unwrap(), Value::Bool(true));
        assert_eq!(ev("'ol' in 'hola'").unwrap(), Value::Bool(true));
        assert_eq!(ev("'z' not in 'hola'").unwrap(), Value::Bool(true));
        assert_eq!(ev("7.5 // 2").unwrap(), Value::Float(3.0));
    }

    #[test]
    fn clear_errors() {
        assert!(ev("1 / 0").is_err());
        assert!(ev("1 // 0").is_err());
        assert!(ev("x").is_err());
        assert!(ev("1 + 'a'").is_err());
        assert!(parse_expr("(1 + 2").is_err());
    }
}
