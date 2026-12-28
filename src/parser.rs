//! Parser of Ren'Py style scripts (indentation syntax).

use crate::ast::*;
use crate::atl::{Prop, Step, Transform, Warper};
use crate::error::{EngineError, Result};
use crate::expr::{parse_expr, BinOp, Expr};
use crate::screen::{ActionDef, CallArgs, Kind, Node as Widget, Param, ScreenDef, Style};

#[derive(Debug, Clone)]
struct Line {
    indent: usize,
    text: String,
    no: usize,
}

/// Entry point: turns the text of a script into a [`Script`].
pub fn parse_script(src: &str) -> Result<Script> {
    parse_script_at(src, 0)
}

/// Like [`parse_script`], adding `base` to line numbers (for projects with several files).
pub(crate) fn parse_script_at(src: &str, base: usize) -> Result<Script> {
    let mut lines = preprocess(src);
    for l in &mut lines {
        l.no += base;
    }
    let mut p =
        Parser { lines, pos: 0, refs: Vec::new(), loops: Vec::new(), python: false, depth: 0, global: String::new() };
    let mut script = p.parse_top()?;
    script.refs = p.refs;
    Ok(script)
}

/// Removes comments (`# ...` outside strings).
pub(crate) fn strip_comment(s: &str) -> &str {
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for (i, c) in s.char_indices() {
        if let Some(q) = quote {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == q {
                quote = None;
            }
        } else if c == '"' || c == '\'' {
            quote = Some(c);
        } else if c == '#' {
            return &s[..i];
        }
    }
    s
}

/// A statement that can use several physical lines (open brackets or `"""`).
struct Logical {
    /// First and last physical line (from 0).
    start: usize,
    end: usize,
    /// Pieces outside `"""` and, if any, the content of the triple string.
    head: String,
    triple: Option<String>,
    tail: String,
}

/// Reads the statement that starts at `lines[start]`. `None` if it is not closed.
fn logical(lines: &[&str], start: usize) -> Option<Logical> {
    let (mut head, mut tail, mut triple) = (String::new(), String::new(), None::<String>);
    let (mut depth, mut open_triple) = (0usize, None::<char>);
    for (end, line) in lines.iter().enumerate().skip(start) {
        let chars: Vec<char> = line.chars().collect();
        let (mut i, mut quote, mut escaped) = (0, None::<char>, false);
        while i < chars.len() {
            let c = chars[i];
            let three = |q: char| chars.get(i..i + 3).is_some_and(|w| w.iter().all(|&x| x == q));
            if let Some(q) = open_triple {
                if !escaped && three(q) {
                    open_triple = None;
                    i += 3;
                    continue;
                }
                escaped = !escaped && c == '\\';
                triple.get_or_insert_with(String::new).push(c);
                i += 1;
                continue;
            }
            let out = if triple.is_some() { &mut tail } else { &mut head };
            if let Some(q) = quote {
                out.push(c);
                if !escaped && c == q {
                    quote = None;
                }
                escaped = !escaped && c == '\\';
            } else if c == '#' {
                break;
            } else if (c == '"' || c == '\'') && three(c) && triple.is_none() {
                open_triple = Some(c);
                triple = Some(String::new());
                i += 3;
                continue;
            } else {
                match c {
                    '"' | '\'' => quote = Some(c),
                    '(' | '[' | '{' => depth += 1,
                    ')' | ']' | '}' => depth = depth.saturating_sub(1),
                    _ => {}
                }
                out.push(c);
            }
            i += 1;
        }
        // A single quote not closed does not continue: the error must appear on its line.
        if quote.is_some() || (depth == 0 && open_triple.is_none()) {
            return Some(Logical { start, end, head, triple, tail });
        }
        match (&mut triple, open_triple) {
            (Some(t), Some(_)) => t.push('\n'),
            (Some(_), None) => tail.push(' '),
            _ => head.push(' '),
        }
    }
    None
}

fn logical_lines(lines: &[&str]) -> Vec<Logical> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        // If it is not closed, the line is left alone so the error is the usual one.
        let l = logical(lines, i).unwrap_or_else(|| Logical {
            start: i,
            end: i,
            head: strip_comment(lines[i]).to_string(),
            triple: None,
            tail: String::new(),
        });
        i = l.end + 1;
        out.push(l);
    }
    out
}

/// For each physical line: 0 = normal statement, 1 = first of a multiline one, 2 = continuation.
pub(crate) fn multiline_flags(src: &str) -> Vec<u8> {
    let src = src.strip_prefix('\u{feff}').unwrap_or(src);
    let lines: Vec<&str> = src.lines().collect();
    let mut flags = vec![0; lines.len()];
    for l in logical_lines(&lines).iter().filter(|l| l.end > l.start) {
        flags[l.start] = 1;
        flags[l.start + 1..=l.end].fill(2);
    }
    flags
}

/// The paragraphs of a triple string (split by blank lines), with spaces
/// reduced like in Ren'Py and quotes escaped. Each with its relative line.
fn paragraphs(body: &str) -> Vec<(usize, String)> {
    let mut out: Vec<(usize, Vec<&str>)> = Vec::new();
    let mut blank = true;
    for (i, line) in body.split('\n').enumerate() {
        if line.trim().is_empty() {
            blank = true;
            continue;
        }
        if blank {
            out.push((i, Vec::new()));
            blank = false;
        }
        if let Some(p) = out.last_mut() {
            p.1.extend(line.split_whitespace());
        }
    }
    out.into_iter()
        .map(|(i, words)| {
            let mut text = String::new();
            let mut escaped = false;
            for c in words.join(" ").chars() {
                if c == '"' && !escaped {
                    text.push('\\');
                }
                escaped = !escaped && c == '\\';
                text.push(c);
            }
            (i, text)
        })
        .collect()
}

fn preprocess(src: &str) -> Vec<Line> {
    // Many Windows editors (Notepad) save UTF-8 with a BOM mark at the start.
    let src = src.strip_prefix('\u{feff}').unwrap_or(src);
    let lines: Vec<&str> = src.lines().collect();
    let mut out = Vec::new();
    for l in logical_lines(&lines) {
        let indent: usize =
            lines[l.start].chars().take_while(|c| c.is_whitespace()).map(|c| if c == '\t' { 4 } else { 1 }).sum();
        let mut push = |no: usize, text: String| {
            let text = text.trim();
            if !text.is_empty() {
                out.push(Line { indent, text: text.to_string(), no });
            }
        };
        let no = l.start + 1;
        let Some(body) = l.triple else {
            push(no, l.head);
            continue;
        };
        let parts = paragraphs(&body);
        // Only dialogue (`"""…"""`, `e happy """…"""`) is split into several statements.
        let first = split_word(l.head.trim()).0;
        let is_say = !["define", "default", "image"].contains(&first)
            && l.head.chars().all(|c| c.is_alphanumeric() || c == '_' || c.is_whitespace());
        if is_say && !parts.is_empty() {
            for (offset, p) in parts {
                push(no + offset, format!("{}\"{p}\"{}", l.head, l.tail));
            }
        } else {
            let text: Vec<String> = parts.into_iter().map(|p| p.1).collect();
            push(no, format!("{}\"{}\"{}", l.head, text.join("\\n\\n"), l.tail));
        }
    }
    out
}

/// Splits the first word (up to a space or ':') from the rest.
fn split_word(s: &str) -> (&str, &str) {
    match s.find(|c: char| c.is_whitespace() || c == ':') {
        Some(i) => (&s[..i], s[i..].trim_start()),
        None => (s, ""),
    }
}

fn is_ident(s: &str) -> bool {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) if c.is_alphabetic() || c == '_' => chars.all(|c| c.is_alphanumeric() || c == '_'),
        _ => false,
    }
}

/// Reads a quoted string at the start of `s`. Returns (content, rest).
fn parse_string_at(s: &str, no: usize) -> Result<(String, &str)> {
    let mut chars = s.char_indices();
    let quote = match chars.next() {
        Some((_, c)) if c == '"' || c == '\'' => c,
        _ => return Err(EngineError::at(no, "a text between quotes was expected")),
    };
    let mut out = String::new();
    let mut escaped = false;
    for (i, c) in chars {
        if escaped {
            out.push(match c {
                'n' => '\n',
                't' => '\t',
                other => other,
            });
            escaped = false;
        } else if c == '\\' {
            escaped = true;
        } else if c == quote {
            return Ok((out, &s[i + c.len_utf8()..]));
        } else {
            out.push(c);
        }
    }
    Err(EngineError::at(no, "text not closed (the closing quote is missing)"))
}

fn strip_colon(s: &str, no: usize) -> Result<&str> {
    s.trim_end()
        .strip_suffix(':')
        .map(str::trim)
        .ok_or_else(|| EngineError::at(no, "':' is missing at the end of the line"))
}

fn is_dotted_ident(s: &str) -> bool {
    !s.is_empty() && s.split('.').all(is_ident)
}

fn parse_secs(s: &str, what: &str, no: usize) -> Result<f64> {
    s.trim()
        .parse::<f64>()
        .ok()
        .filter(|f| f.is_finite() && *f >= 0.0)
        .ok_or_else(|| EngineError::at(no, format!("a number of seconds was expected for {what}, not '{}'", s.trim())))
}

/// Options after the `play` file: `fadein N`, `loop`, `noloop`.
fn parse_play_opts(extra: &str, no: usize) -> Result<(Option<f64>, Option<bool>)> {
    let mut fadein = None;
    let mut looping = None;
    let mut words = extra.split_whitespace();
    while let Some(w) = words.next() {
        match w {
            "fadein" => fadein = Some(parse_secs(words.next().unwrap_or(""), "fadein", no)?),
            "loop" => looping = Some(true),
            "noloop" => looping = Some(false),
            other => return Err(EngineError::at(no, format!("'play' option not supported: {other}"))),
        }
    }
    Ok((fadein, looping))
}

/// `name`, `.local` or `global.local`.
fn label_name(s: &str, no: usize) -> Result<String> {
    let name = s.trim();
    let parts: Vec<&str> = name.strip_prefix('.').unwrap_or(name).split('.').collect();
    let limit = if name.starts_with('.') { 1 } else { 2 };
    if parts.len() <= limit && parts.iter().all(|p| is_ident(p)) {
        Ok(name.to_string())
    } else {
        Err(EngineError::at(no, format!("a valid label name was expected, not '{name}'")))
    }
}

/// `name` or `name(...)`: the label name and what goes between parentheses.
fn label_and_parens(s: &str, no: usize) -> Result<(String, Option<&str>)> {
    let s = s.trim();
    let Some(open) = s.find('(') else { return Ok((label_name(s, no)?, None)) };
    let call = &s[open..];
    if closing_paren(call) != Some(call.len() - 1) {
        return Err(EngineError::at(no, format!("parentheses not closed correctly in '{s}'")));
    }
    Ok((label_name(&s[..open], no)?, Some(&call[1..call.len() - 1])))
}

/// Completes a local label (`.end`) with the global label where it is.
fn qualify(global: &str, name: &str, no: usize) -> Result<String> {
    if !name.starts_with('.') {
        return Ok(name.to_string());
    }
    if global.is_empty() {
        return Err(EngineError::at(no, format!("the local label '{name}' needs a global label before it")));
    }
    Ok(format!("{global}{name}"))
}

fn single_ident(rest: &str, what: &str, no: usize) -> Result<String> {
    let name = rest.trim();
    if is_ident(name) {
        Ok(name.to_string())
    } else {
        Err(EngineError::at(no, format!("a valid {what} name was expected, not '{name}'")))
    }
}

/// Splits by commas outside strings.
fn split_args(s: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for c in s.chars() {
        if let Some(q) = quote {
            cur.push(c);
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == q {
                quote = None;
            }
        } else if c == '"' || c == '\'' {
            quote = Some(c);
            cur.push(c);
        } else if c == ',' {
            args.push(cur.trim().to_string());
            cur.clear();
        } else {
            cur.push(c);
        }
    }
    if !cur.trim().is_empty() {
        args.push(cur.trim().to_string());
    }
    args
}

fn parse_character(var: &str, inner: &str, no: usize) -> Result<InitDecl> {
    let args = split_args(inner);
    let first = args.first().ok_or_else(|| EngineError::at(no, "Character() needs at least the name"))?;
    // `Character(None, …)` is a narrator with its own style.
    let (name, rest) = if first.trim() == "None" { (String::new(), "") } else { parse_string_at(first, no)? };
    if !rest.trim().is_empty() {
        return Err(EngineError::at(no, "the character name must be one text between quotes"));
    }
    let mut color = None;
    let mut what_color = None;
    let mut image = None;
    let mut nvl = false;
    for arg in &args[1..] {
        let (key, value) = arg
            .split_once('=')
            .ok_or_else(|| EngineError::at(no, format!("argument not supported in Character(): {arg}")))?;
        match key.trim() {
            "kind" if value.trim() == "nvl" => nvl = true,
            key @ ("color" | "who_color" | "what_color") => {
                let (c, rest) = parse_string_at(value.trim(), no)?;
                if !rest.trim().is_empty() {
                    return Err(EngineError::at(no, "the color must be a text, for example \"#c8ffc8\""));
                }
                if key == "what_color" {
                    what_color = Some(c);
                } else {
                    color = Some(c);
                }
            }
            "image" => {
                let (tag, rest) = parse_string_at(value.trim(), no)?;
                if !rest.trim().is_empty() || !is_ident(&tag) {
                    return Err(EngineError::at(no, "usage: image=\"tag\""));
                }
                image = Some(tag);
            }
            other => {
                return Err(EngineError::at(no, format!("the '{other}' argument of Character() is not supported yet")))
            }
        }
    }
    Ok(InitDecl::Character { var: var.to_string(), name, color, what_color, image, nvl })
}

fn parse_init(rest: &str, no: usize) -> Result<InitDecl> {
    let (name, value) = rest.split_once('=').ok_or_else(|| EngineError::at(no, "'name = value' was expected"))?;
    let name = name.trim();
    if !is_dotted_ident(name) {
        return Err(EngineError::at(no, format!("variable name not valid: '{name}'")));
    }
    let name = name.to_string();
    let value = value.trim();
    if let Some(inner) = value.strip_prefix("Character(").and_then(|v| v.strip_suffix(')')) {
        return parse_character(&name, inner, no);
    }
    let expr = parse_expr(value).map_err(|e| e.with_line(no))?;
    Ok(InitDecl::Var { name, expr, is_default: false })
}

/// A line of `init python:`. `x += 1` and `list.append(v)` are a new value of the variable.
fn parse_init_python(src: &str, no: usize) -> Result<InitDecl> {
    if src.split_once('=').is_some_and(|(_, v)| v.trim_start().starts_with("Character(")) {
        return parse_init(src, no);
    }
    let Stmt::Assign { name, op, expr } = parse_assign(src, no)? else {
        return Err(EngineError::at(no, "'init python' only accepts assignments"));
    };
    let op = match op {
        AssignOp::Set | AssignOp::Update => return Ok(InitDecl::Var { name, expr, is_default: false }),
        AssignOp::Add => BinOp::Add,
        AssignOp::Sub => BinOp::Sub,
        AssignOp::Mul => BinOp::Mul,
        AssignOp::Div => BinOp::TrueDiv,
        AssignOp::FloorDiv => BinOp::FloorDiv,
        AssignOp::Mod => BinOp::Mod,
    };
    let expr = Expr::Binary(op, Box::new(Expr::Var(name.clone())), Box::new(expr));
    Ok(InitDecl::Var { name, expr, is_default: false })
}

fn parse_image_decl(rest: &str, no: usize) -> Result<InitDecl> {
    let (name, value) =
        rest.split_once('=').ok_or_else(|| EngineError::at(no, "usage: image name attribute = \"file.png\""))?;
    let words: Vec<&str> = name.split_whitespace().collect();
    if words.is_empty()
        || !words.iter().all(|w| is_ident(w) || w.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '-'))
    {
        return Err(EngineError::at(no, "image name not valid"));
    }
    let (source, extra) = parse_string_at(value.trim(), no)?;
    if !extra.trim().is_empty() {
        return Err(EngineError::at(no, "images are defined with a text: file or color \"#rrggbb\""));
    }
    Ok(InitDecl::Image { name: words.join(" "), source })
}

/// Ren'Py clauses not supported yet: without this error they would be taken as image attributes.
fn reject_clauses(img: &str, clauses: &[&str], no: usize) -> Result<()> {
    match img.split_whitespace().find(|w| clauses.contains(w)) {
        Some(w) => Err(EngineError::at(no, format!("'{w}' is not supported yet in scene/show"))),
        None => Ok(()),
    }
}

fn split_with(rest: &str) -> (&str, Option<String>) {
    match rest.rsplit_once(" with ") {
        Some((a, b)) => (a.trim(), Some(b.trim().to_string())),
        None => (rest.trim(), None),
    }
}

fn parse_assign(src: &str, no: usize) -> Result<Stmt> {
    if let Some(call) = src.strip_prefix("renpy.pause") {
        let usage = || EngineError::at(no, "usage: renpy.pause() or renpy.pause(1.5)");
        let inner = call.trim().strip_prefix('(').and_then(|r| r.strip_suffix(')')).ok_or_else(usage)?.trim();
        let seconds = if inner.is_empty() { None } else { Some(parse_secs(inner, "renpy.pause", no)?) };
        return Ok(Stmt::Pause { seconds });
    }
    let name: String = src.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
    if !is_ident(&name) {
        return Err(EngineError::at(no, "a variable name was expected after '$'"));
    }
    let mut name = name;
    let mut rest = src[name.len()..].trim_start();
    // `persistent.x` is the full name of the variable.
    if name == "persistent" {
        if let Some(after) = rest.strip_prefix('.') {
            let field: String = after.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
            if !is_ident(&field) {
                return Err(EngineError::at(no, "usage: persistent.name"));
            }
            rest = after[field.len()..].trim_start();
            name = format!("persistent.{field}");
        }
    }
    if let Some(after) = rest.strip_prefix('.') {
        // `$ x.strip()` changes nothing: only list methods are accepted.
        return parse_method(name, after, no);
    }
    if rest.starts_with('[') {
        return parse_item_assign(name, rest, no);
    }
    let (op, expr_src) = if let Some(r) = rest.strip_prefix("//=") {
        (AssignOp::FloorDiv, r)
    } else if let Some(r) = rest.strip_prefix("/=") {
        (AssignOp::Div, r)
    } else if let Some(r) = rest.strip_prefix("%=") {
        (AssignOp::Mod, r)
    } else if let Some(r) = rest.strip_prefix("+=") {
        (AssignOp::Add, r)
    } else if let Some(r) = rest.strip_prefix("-=") {
        (AssignOp::Sub, r)
    } else if let Some(r) = rest.strip_prefix("*=") {
        (AssignOp::Mul, r)
    } else if let Some(r) = rest.strip_prefix('=') {
        if r.starts_with('=') {
            return Err(EngineError::at(no, "an assignment '=' was expected, not a comparison '=='"));
        }
        (AssignOp::Set, r)
    } else {
        return Err(EngineError::at(
            no,
            "after '$' only assignments (=, +=, -=, *=, /=, //=, %=) are accepted for now",
        ));
    };
    if let Some(call) = expr_src.trim().strip_prefix("renpy.input") {
        if op != AssignOp::Set {
            return Err(EngineError::at(no, "renpy.input() can only be assigned with '='"));
        }
        return parse_input(name, call.trim_start(), no);
    }
    let expr = parse_expr(expr_src.trim()).map_err(|e| e.with_line(no))?;
    Ok(Stmt::Assign { name, op, expr })
}

/// Maximum characters of `renpy.input` if `length` is not given.
const INPUT_LENGTH: usize = 40;

/// Position of the `)` that closes the first `(` of `s`, skipping texts.
fn closing_paren(s: &str) -> Option<usize> {
    let (mut depth, mut quote, mut escaped) = (0usize, None, false);
    for (i, c) in s.char_indices() {
        if let Some(q) = quote {
            if !escaped && c == q {
                quote = None;
            }
            escaped = !escaped && c == '\\';
        } else if c == '"' || c == '\'' {
            quote = Some(c);
        } else if c == '(' {
            depth += 1;
        } else if c == ')' {
            depth = depth.checked_sub(1)?;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

/// `renpy.input("question", default="…", length=12)`, with optional `.strip()` and `or "…"`.
fn parse_input(name: String, call: &str, no: usize) -> Result<Stmt> {
    let usage = || EngineError::at(no, "usage: $ name = renpy.input(\"question\", default=\"…\", length=12)");
    let end = closing_paren(call).filter(|_| call.starts_with('(')).ok_or_else(usage)?;
    let text = |s: &str| -> Result<String> {
        let (t, extra) = parse_string_at(s.trim(), no)?;
        if extra.trim().is_empty() {
            Ok(t)
        } else {
            Err(usage())
        }
    };
    let (mut prompt, mut default, mut length) = (None, String::new(), INPUT_LENGTH);
    for arg in split_args(&call[1..end]) {
        let keyword = arg.split_once('=').filter(|(k, _)| is_ident(k.trim()));
        match keyword {
            None if prompt.is_none() => prompt = Some(text(&arg)?),
            Some(("prompt", v)) => prompt = Some(text(v)?),
            Some((k, v)) if k.trim() == "default" => default = text(v)?,
            Some((k, v)) if k.trim() == "length" => {
                length = v.trim().parse().ok().filter(|n| (1..=200).contains(n)).ok_or_else(usage)?;
            }
            _ => return Err(usage()),
        }
    }
    // The text arrives trimmed; `or "…"` is another way to give the default value.
    let mut tail = call[end + 1..].trim();
    tail = tail.strip_prefix(".strip()").unwrap_or(tail).trim_start();
    let fallback = match tail.strip_prefix("or ") {
        Some(v) => Some(text(v)?),
        None if tail.is_empty() => None,
        None => return Err(usage()),
    };
    if let Some(f) = fallback.filter(|_| default.is_empty()) {
        default = f;
    }
    Ok(Stmt::Input { name, prompt: prompt.unwrap_or_default(), default, length })
}

/// `$ list.append(x)`, `$ list.remove(x)`, `$ list.clear()`.
fn parse_method(name: String, src: &str, no: usize) -> Result<Stmt> {
    let usage = || EngineError::at(no, "only .append(x), .remove(x) and .clear() are accepted");
    let (method, args) = src.trim_end().strip_suffix(')').and_then(|s| s.split_once('(')).ok_or_else(usage)?;
    let target = Expr::Var(name.clone());
    let args = args.trim();
    let arg = || parse_expr(args).map_err(|e| e.with_line(no));
    let expr = match (method.trim(), args.is_empty()) {
        ("append", false) => Expr::Call("@append", vec![target, arg()?]),
        ("remove", false) => Expr::Call("@remove", vec![target, arg()?]),
        ("clear", true) => Expr::Call("@clear", vec![target]),
        _ => return Err(usage()),
    };
    Ok(Stmt::Assign { name, op: AssignOp::Update, expr })
}

/// `$ x[k] = v`, `+=`, `-=`, `*=`.
fn parse_item_assign(name: String, rest: &str, no: usize) -> Result<Stmt> {
    let (mut depth, mut quote, mut escaped, mut end) = (0usize, None, false, None);
    for (i, c) in rest.char_indices() {
        if let Some(q) = quote {
            if !escaped && c == q {
                quote = None;
            }
            escaped = !escaped && c == '\\';
        } else if c == '"' || c == '\'' {
            quote = Some(c);
        } else if c == '[' {
            depth += 1;
        } else if c == ']' {
            depth -= 1;
            if depth == 0 {
                end = Some(i);
                break;
            }
        }
    }
    let end = end.ok_or_else(|| EngineError::at(no, "']' is missing"))?;
    let expr = |s: &str| parse_expr(s.trim()).map_err(|e| e.with_line(no));
    let key = expr(&rest[1..end])?;
    let after = rest[end + 1..].trim_start();
    let ops = [("+=", Some(BinOp::Add)), ("-=", Some(BinOp::Sub)), ("*=", Some(BinOp::Mul)), ("=", None)];
    let (op, value) = ops
        .iter()
        .find_map(|(text, op)| after.strip_prefix(text).map(|v| (*op, v)))
        .filter(|(_, v)| !v.starts_with('='))
        .ok_or_else(|| EngineError::at(no, "usage: $ name[key] = value (only one level of brackets)"))?;
    let mut value = expr(value)?;
    if let Some(op) = op {
        let old = Expr::Index(Box::new(Expr::Var(name.clone())), Box::new(key.clone()));
        value = Expr::Binary(op, Box::new(old), Box::new(value));
    }
    let call = Expr::Call("@setitem", vec![Expr::Var(name.clone()), key, value]);
    Ok(Stmt::Assign { name, op: AssignOp::Update, expr: call })
}

/// One line statements.
fn parse_simple(text: &str, no: usize) -> Result<Stmt> {
    if let Some(r) = text.strip_prefix('$') {
        return parse_assign(r.trim(), no);
    }
    if text.starts_with('"') || text.starts_with('\'') {
        let (s, rest) = parse_string_at(text, no)?;
        let rest = rest.trim();
        if rest.is_empty() {
            return Ok(Stmt::Say { who: None, attrs: Vec::new(), text: s });
        }
        if rest.starts_with(['"', '\'']) {
            let (line, extra) = parse_string_at(rest, no)?;
            if extra.trim().is_empty() {
                return Ok(Stmt::Say { who: Some(format!("\"{s}")), attrs: Vec::new(), text: line });
            }
        }
        return Err(EngineError::at(no, format!("unexpected text after the dialogue: {rest}")));
    }
    let (kw, rest) = split_word(text);
    match kw {
        // The dialogue box shows and hides by itself; accepted so Ren'Py scripts are not rejected.
        "window" if matches!(split_with(rest).0, "show" | "hide" | "auto") => Ok(Stmt::Pass),
        "call" if split_word(rest).0 == "screen" && !split_word(rest).1.is_empty() => {
            let (name, args) = screen_call(split_word(rest).1, no)?;
            Ok(Stmt::CallScreen { name, args })
        }
        "show" if split_word(rest).0 == "screen" && !split_word(rest).1.is_empty() => {
            let (name, args) = screen_call(split_word(rest).1, no)?;
            Ok(Stmt::ShowScreen { name, args })
        }
        "hide" if split_word(rest).0 == "screen" && !split_word(rest).1.is_empty() => {
            Ok(Stmt::HideScreen { name: screen_name(split_word(rest).1, no)? })
        }
        "jump" if split_word(rest).0 == "expression" => {
            let e = parse_expr(split_word(rest).1).map_err(|e| e.with_line(no))?;
            Ok(Stmt::JumpExpr(e))
        }
        "jump" => Ok(Stmt::Jump { target: label_name(rest, no)? }),
        "call" => {
            // `from _name`, added by the Ren'Py launcher, is not needed here.
            let rest = match rest.rsplit_once(" from ") {
                Some((before, name)) if is_ident(name.trim()) => before.trim(),
                _ => rest,
            };
            if split_word(rest).0 == "expression" {
                let after = split_word(rest).1;
                let (expr, inner) = match after.split_once(" pass ") {
                    Some((e, a)) => {
                        let a = a.trim().strip_prefix('(').and_then(|a| a.strip_suffix(')'));
                        (e, a.ok_or_else(|| EngineError::at(no, "usage: call expression x pass (a, b)"))?)
                    }
                    None => (after, ""),
                };
                let target = parse_expr(expr.trim()).map_err(|e| e.with_line(no))?;
                return Ok(Stmt::CallExpr { target, args: call_args(inner, no)? });
            }
            let (target, inner) = label_and_parens(rest, no)?;
            Ok(Stmt::Call { target, args: call_args(inner.unwrap_or_default(), no)? })
        }
        "pause" if rest.is_empty() => Ok(Stmt::Pause { seconds: None }),
        "pause" => Ok(Stmt::Pause { seconds: Some(parse_secs(rest, "pause", no)?) }),
        "with" if !rest.is_empty() => Ok(Stmt::With { transition: rest.trim().to_string() }),
        "return" if rest.is_empty() => Ok(Stmt::Return(None)),
        "return" => Ok(Stmt::Return(Some(parse_expr(rest).map_err(|e| e.with_line(no))?))),
        "pass" if rest.is_empty() => Ok(Stmt::Pass),
        "scene" => {
            let (img, transition) = split_with(rest);
            if img.is_empty() {
                return Err(EngineError::at(no, "'scene' needs the name of an image"));
            }
            reject_clauses(img, &["as", "behind", "onlayer", "expression", "at", "zorder"], no)?;
            Ok(Stmt::Scene { image: img.split_whitespace().collect::<Vec<_>>().join(" "), transition })
        }
        "show" => {
            let (img, transition) = split_with(rest);
            let words: Vec<&str> = img.split_whitespace().collect();
            if words.is_empty() {
                return Err(EngineError::at(no, "'show' needs the name of an image"));
            }
            reject_clauses(img, &["as", "behind", "onlayer", "expression"], no)?;
            // After the name can come `at <position or transform>[, …]` and `zorder <n>`, in any order.
            let cut = (1..words.len()).find(|&i| matches!(words[i], "at" | "zorder")).unwrap_or(words.len());
            let (image_words, mut opts) = words.split_at(cut);
            let usage = || EngineError::at(no, "usage: show image [at position, transform] [zorder n]");
            let (mut at, mut zorder) = (None, None);
            while let Some((&key, rest)) = opts.split_first() {
                if key == "at" && at.is_none() {
                    let end = rest.iter().position(|&w| w == "zorder").unwrap_or(rest.len());
                    let list = rest[..end].join(" ");
                    let names: Vec<&str> = list.split(',').map(str::trim).collect();
                    if !names.iter().all(|n| is_ident(n)) {
                        return Err(usage());
                    }
                    at = Some(names.join(","));
                    opts = &rest[end..];
                } else if key == "zorder" && zorder.is_none() {
                    let n = rest.first().ok_or_else(usage)?;
                    zorder =
                        Some(n.parse::<i32>().map_err(|_| EngineError::at(no, "'zorder' needs an integer number"))?);
                    opts = &rest[1..];
                } else {
                    return Err(usage());
                }
            }
            Ok(Stmt::Show {
                tag: image_words[0].to_string(),
                attrs: image_words[1..].iter().map(|s| s.to_string()).collect(),
                at,
                zorder,
                transition,
            })
        }
        "hide" => {
            let (img, transition) = split_with(rest);
            let words: Vec<&str> = img.split_whitespace().collect();
            if words.len() != 1 {
                return Err(EngineError::at(no, "'hide' only expects the image tag (e.g. 'hide eileen')"));
            }
            Ok(Stmt::Hide { tag: words[0].to_string(), transition })
        }
        "voice" => {
            let (file, extra) = parse_string_at(rest, no)?;
            if !extra.trim().is_empty() {
                return Err(EngineError::at(no, "usage: voice \"file.ogg\""));
            }
            Ok(Stmt::Play { channel: "voice".into(), file, fadein: None, looping: Some(false) })
        }
        "nvl" if rest == "clear" => Ok(Stmt::NvlClear),
        "nvl" if matches!(split_word(rest).0, "show" | "hide") => Ok(Stmt::Pass),
        "play" => {
            let (channel, after) = split_word(rest);
            if channel.is_empty() {
                return Err(EngineError::at(no, "usage: play music \"file.ogg\""));
            }
            let (file, extra) = parse_string_at(after, no)?;
            let (fadein, looping) = parse_play_opts(extra, no)?;
            Ok(Stmt::Play { channel: channel.to_string(), file, fadein, looping })
        }
        "stop" => {
            let (channel, extra) = split_word(rest);
            if channel.is_empty() {
                return Err(EngineError::at(no, "usage: stop music"));
            }
            let mut fadeout = None;
            let mut words = extra.split_whitespace();
            while let Some(w) = words.next() {
                match w {
                    "fadeout" => fadeout = Some(parse_secs(words.next().unwrap_or(""), "fadeout", no)?),
                    other => return Err(EngineError::at(no, format!("'stop' option not supported: {other}"))),
                }
            }
            Ok(Stmt::Stop { channel: channel.to_string(), fadeout })
        }
        _ if is_ident(kw) => {
            let unknown = || EngineError::at(no, format!("statement not recognized: {text}"));
            let start = rest.find(['"', '\'']).ok_or_else(unknown)?;
            let attrs: Vec<String> = rest[..start].split_whitespace().map(String::from).collect();
            // Between the character and the text there can only be expression names.
            if !attrs.iter().all(|a| a.chars().all(|c| c.is_alphanumeric() || c == '_')) {
                return Err(unknown());
            }
            let (s, extra) = parse_string_at(&rest[start..], no)?;
            if !extra.trim().is_empty() {
                return Err(EngineError::at(no, format!("unexpected text after the dialogue: {}", extra.trim())));
            }
            Ok(Stmt::Say { who: Some(kw.to_string()), attrs, text: s })
        }
        _ => Err(EngineError::at(no, format!("statement not recognized: {text}"))),
    }
}

/// Screens that replace the engine ones. The engine gives their parameters (`say(who, what)`).
const STANDARD_SCREENS: [&str; 3] = ["say", "choice", "main_menu"];

/// `name` or `name()`.
fn screen_name(s: &str, no: usize) -> Result<String> {
    let s = s.trim();
    single_ident(s.strip_suffix("()").unwrap_or(s), "pantalla", no)
}

/// Splits `name(inside)`; without parentheses, the inside is empty.
fn name_and_parens(s: &str, no: usize) -> Result<(String, &str)> {
    let s = s.trim();
    let Some(open) = s.find('(') else { return Ok((single_ident(s, "pantalla", no)?, "")) };
    let call = &s[open..];
    if closing_paren(call) != Some(call.len() - 1) {
        return Err(EngineError::at(no, format!("parentheses not closed correctly in '{s}'")));
    }
    Ok((single_ident(&s[..open], "pantalla", no)?, &call[1..call.len() - 1]))
}

/// One argument: `value` or `name=value`.
fn argument(src: &str, no: usize) -> Result<(Option<String>, Expr)> {
    let named = src
        .split_once('=')
        .filter(|(k, v)| is_ident(k.trim()) && !v.starts_with('='))
        .map(|(k, v)| (Some(k.trim().to_string()), v));
    let (key, value) = named.unwrap_or((None, src));
    Ok((key, parse_expr(value.trim()).map_err(|e| e.with_line(no))?))
}

/// `screen(1, b=x)` of `show screen`, `call screen` and `use`.
fn screen_call(s: &str, no: usize) -> Result<(String, CallArgs)> {
    let (name, inner) = name_and_parens(s, no)?;
    Ok((name, call_args(inner, no)?))
}

/// What goes between the parentheses of a call.
fn call_args(inner: &str, no: usize) -> Result<CallArgs> {
    let args = split_top(inner).iter().map(|a| argument(a, no)).collect::<Result<CallArgs>>()?;
    if args.windows(2).any(|w| w[0].0.is_some() && w[1].0.is_none()) {
        return Err(EngineError::at(no, "named arguments go at the end"));
    }
    Ok(args)
}

/// The header `screen name(a, b=1)`.
fn screen_header(s: &str, no: usize) -> Result<(String, Vec<Param>)> {
    let (name, inner) = name_and_parens(s, no)?;
    if STANDARD_SCREENS.contains(&name.as_str()) {
        return Ok((name, Vec::new()));
    }
    Ok((name, param_list(inner, "pantalla", no)?))
}

/// The parameters of `screen` and `label`.
fn param_list(inner: &str, of: &str, no: usize) -> Result<Vec<Param>> {
    let mut params: Vec<Param> = Vec::new();
    for part in split_top(inner) {
        let (param, default) = match part.split_once('=') {
            Some((p, d)) => (p.trim(), Some(parse_expr(d.trim()).map_err(|e| e.with_line(no))?)),
            None => (part.trim(), None),
        };
        if !is_ident(param) || param == "_return" || params.iter().any(|(p, _)| p == param) {
            return Err(EngineError::at(no, format!("parameter of {of} not valid or repeated: '{param}'")));
        }
        if default.is_none() && params.last().is_some_and(|(_, d)| d.is_some()) {
            return Err(EngineError::at(no, format!("the parameter '{param}' needs a default value")));
        }
        params.push((param.to_string(), default));
    }
    Ok(params)
}

/// Splits by spaces, without breaking quoted texts or what is inside `()` or `[]`.
fn tokens(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let (mut quote, mut escaped, mut depth) = (None, false, 0i32);
    for c in s.chars() {
        if let Some(q) = quote {
            cur.push(c);
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == q {
                quote = None;
            }
            continue;
        }
        match c {
            '"' | '\'' => quote = Some(c),
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            _ => {}
        }
        if c.is_whitespace() && depth <= 0 {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
        } else {
            cur.push(c);
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// `value` and `range` of a bar, as they are read.
type BarProps = (Option<Expr>, Option<Expr>);

fn parse_props(
    toks: &[String],
    style: &mut Style,
    actions: &mut Vec<ActionDef>,
    bar: &mut BarProps,
    loops: &[String],
    no: usize,
) -> Result<()> {
    for pair in toks.chunks(2) {
        let [key, value] = pair else {
            return Err(EngineError::at(no, format!("the value of '{}' is missing", pair[0])));
        };
        if key == "value" || key == "range" {
            let e = parse_expr(value).map_err(|e| e.with_line(no))?;
            *(if key == "value" { &mut bar.0 } else { &mut bar.1 }) = Some(e);
            continue;
        }
        if key == "background" || key == "idle" || key == "hover" {
            let slot = match key.as_str() {
                "background" => &mut style.background,
                "idle" => &mut style.idle,
                _ => &mut style.hover,
            };
            *slot = Some(parse_string_at(value, no)?.0);
            continue;
        }
        // `id "what"` only names the element.
        if key == "id" {
            parse_string_at(value, no)?;
            continue;
        }
        if key == "action" {
            // `i.action` inside `for i in items:`.
            if value.strip_suffix(".action").is_some_and(|v| loops.iter().any(|l| l == v)) {
                actions.push(ActionDef::Choose(Expr::Var("_index".into())));
                continue;
            }
            match value.strip_prefix('[').and_then(|v| v.strip_suffix(']')) {
                Some(list) => {
                    for a in split_top(list) {
                        actions.push(parse_action(&a, no)?);
                    }
                }
                None => actions.push(parse_action(value, no)?),
            }
            continue;
        }
        if key == "color" {
            style.color = Some(parse_string_at(value, no)?.0);
            continue;
        }
        let slot = match key.as_str() {
            "xalign" => &mut style.xalign,
            "yalign" => &mut style.yalign,
            "xpos" => &mut style.xpos,
            "ypos" => &mut style.ypos,
            "spacing" => &mut style.spacing,
            "size" => &mut style.size,
            "width" => &mut style.width,
            "height" => &mut style.height,
            other => return Err(EngineError::at(no, format!("screen property not supported: '{other}'"))),
        };
        let v = value.parse::<f32>().ok().filter(|v| v.is_finite());
        *slot = Some(v.ok_or_else(|| EngineError::at(no, format!("'{key}' needs a number, not '{value}'")))?);
    }
    Ok(())
}

/// Splits by commas that are not inside quotes, `()`, `[]` or `{}`.
fn split_top(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let (mut quote, mut escaped, mut depth) = (None, false, 0i32);
    for c in s.chars() {
        if let Some(q) = quote {
            if !escaped && c == q {
                quote = None;
            }
            escaped = !escaped && c == '\\';
        } else {
            match c {
                '"' | '\'' => quote = Some(c),
                '(' | '[' | '{' => depth += 1,
                ')' | ']' | '}' => depth -= 1,
                ',' if depth == 0 => {
                    out.push(std::mem::take(&mut cur).trim().to_string());
                    continue;
                }
                _ => {}
            }
        }
        cur.push(c);
    }
    if !cur.trim().is_empty() {
        out.push(cur.trim().to_string());
    }
    out
}

fn parse_action(src: &str, no: usize) -> Result<ActionDef> {
    let bad = || EngineError::at(no, format!("action not supported: {src}"));
    let (name, rest) = src.trim().split_once('(').ok_or_else(bad)?;
    let inner = rest.strip_suffix(')').ok_or_else(bad)?;
    let args = split_top(inner);
    let string = |a: &str| -> Result<String> {
        let (s, extra) = parse_string_at(a, no)?;
        if extra.trim().is_empty() {
            Ok(s)
        } else {
            Err(bad())
        }
    };
    let expr = |a: &str| parse_expr(a).map_err(|e| e.with_line(no));
    Ok(match (name.trim(), args.as_slice()) {
        ("Jump", [l]) => ActionDef::Jump(string(l)?),
        ("Return", []) => ActionDef::Return(None),
        ("Return", [v]) => ActionDef::Return(Some(expr(v)?)),
        ("SetVariable", [n, v]) => ActionDef::SetVariable(string(n)?, expr(v)?),
        ("ToggleVariable", [n]) => ActionDef::ToggleVariable(string(n)?),
        ("Show", [s, rest @ ..]) => {
            // Like in Ren'Py, the second positional argument is the transition.
            let mut rest = rest;
            if let Some((first, others)) = rest.split_first() {
                if argument(first, no)?.0.is_none() {
                    if first != "None" {
                        return Err(EngineError::at(
                            no,
                            "in Show() the second argument is the transition: use Show(\"x\", None, value) or Show(\"x\", parameter=value)",
                        ));
                    }
                    rest = others;
                }
            }
            let args = rest.iter().map(|a| argument(a, no)).collect::<Result<CallArgs>>()?;
            ActionDef::Show(string(s)?, args)
        }
        ("Hide", [s]) => ActionDef::Hide(string(s)?),
        ("Start", []) => ActionDef::Start,
        ("ShowMenu", [s]) => {
            let menu = string(s)?;
            if !["load", "preferences", "history", "gallery"].contains(&menu.as_str()) {
                return Err(EngineError::at(
                    no,
                    "ShowMenu accepts \"load\", \"preferences\", \"history\" or \"gallery\"",
                ));
            }
            ActionDef::ShowMenu(menu)
        }
        ("Quit", []) => ActionDef::Quit,
        ("Quit", [a]) if a.replace(' ', "") == "confirm=False" => ActionDef::Quit,
        ("Choose", [i]) => ActionDef::Choose(expr(i)?),
        _ => return Err(bad()),
    })
}

const MAX_BLOCK_DEPTH: usize = 64;

struct Parser {
    /// Last global label, for the local ones (`.end`).
    global: String,
    lines: Vec<Line>,
    pos: usize,
    refs: Vec<(String, usize)>,
    /// Variables of the open screen `for` loops.
    loops: Vec<String>,
    /// Inside a `python:` block.
    python: bool,
    /// Open blocks: limited so the stack does not overflow.
    depth: usize,
}

impl Parser {
    fn parse_top(&mut self) -> Result<Script> {
        let mut script = Script::default();
        while let Some(line) = self.lines.get(self.pos).cloned() {
            if line.indent != 0 {
                return Err(EngineError::at(line.no, "unexpected indentation"));
            }
            let (kw, rest) = split_word(&line.text);
            self.pos += 1;
            match kw {
                "label" => {
                    let (written, inner) = label_and_parens(strip_colon(rest, line.no)?, line.no)?;
                    let params = param_list(inner.unwrap_or_default(), "label", line.no)?;
                    let name = qualify(&self.global, &written, line.no)?;
                    self.global = name.split('.').next().unwrap_or_default().to_string();
                    let body = self.parse_child_block(0, line.no)?;
                    script.labels.push(Label { name, params, body, line: line.no });
                }
                "define" | "default" => {
                    let mut init = parse_init(rest, line.no)?;
                    if let InitDecl::Var { is_default, .. } = &mut init {
                        *is_default = kw == "default";
                    }
                    script.inits.push(init);
                }
                "image" => script.inits.push(parse_image_decl(rest, line.no)?),
                "init" if rest.ends_with("python:") => {
                    let indent = match self.lines.get(self.pos) {
                        Some(l) if l.indent > 0 => l.indent,
                        _ => return Err(EngineError::at(line.no, "an indented block was expected")),
                    };
                    while let Some(l) = self.lines.get(self.pos).filter(|l| l.indent >= indent).cloned() {
                        if l.indent > indent {
                            return Err(EngineError::at(l.no, "'init python' only accepts assignments"));
                        }
                        self.pos += 1;
                        if l.text != "pass" {
                            script.inits.push(parse_init_python(&l.text, l.no)?);
                        }
                    }
                }
                "screen" => {
                    let s = self.parse_screen(rest, line.no)?;
                    script.screens.push(s);
                }
                "transform" => {
                    let name = single_ident(strip_colon(rest, line.no)?, "transform", line.no)?;
                    script.transforms.push(self.parse_transform(name, line.no)?);
                }
                _ => {
                    return Err(EngineError::at(
                        line.no,
                        "at top level only 'label', 'define', 'default', 'image', 'screen' or 'transform' are allowed",
                    ))
                }
            }
        }
        Ok(script)
    }

    fn parse_transform(&mut self, name: String, header: usize) -> Result<Transform> {
        let mut t = Transform { name, steps: Vec::new(), repeat: None };
        let indent = match self.lines.get(self.pos) {
            Some(l) if l.indent > 0 => l.indent,
            _ => return Err(EngineError::at(header, "an indented block was expected")),
        };
        while let Some(line) = self.lines.get(self.pos).cloned() {
            if line.indent < indent {
                break;
            }
            let no = line.no;
            if line.indent > indent {
                return Err(EngineError::at(no, "unexpected indentation (nested ATL blocks are not accepted yet)"));
            }
            if t.repeat.is_some() {
                return Err(EngineError::at(no, "'repeat' must be the last line of the transform"));
            }
            self.pos += 1;
            let words: Vec<&str> = line.text.split_whitespace().collect();
            let props = |w: &[&str]| -> Result<Vec<Prop>> {
                if w.is_empty() || w.len() % 2 != 0 {
                    return Err(EngineError::at(no, "'property value' pairs were expected"));
                }
                w.chunks(2).map(|p| Prop::parse(p[0], p[1]).map_err(|m| EngineError::at(no, m))).collect()
            };
            match words.as_slice() {
                ["repeat"] => t.repeat = Some(None),
                ["repeat", n] => {
                    let n = n.parse::<u32>().ok().filter(|n| *n > 0);
                    t.repeat = Some(Some(n.ok_or_else(|| EngineError::at(no, "'repeat' needs a positive integer"))?));
                }
                ["pause", secs] => t.steps.push(Step::Pause(parse_secs(secs, "pause", no)? as f32)),
                [secs] if secs.parse::<f64>().is_ok() => {
                    t.steps.push(Step::Pause(parse_secs(secs, "the pause", no)? as f32))
                }
                [w, rest @ ..] if Warper::parse(w).is_some() => {
                    let warper = Warper::parse(w).unwrap_or(Warper::Linear);
                    let secs = parse_secs(rest.first().unwrap_or(&""), w, no)? as f32;
                    t.steps.push(Step::Interp { warper, secs, props: props(&rest[1..])? });
                }
                all => t.steps.push(Step::Set(props(all)?)),
            }
        }
        if t.repeat.is_some() && t.period() <= 0.0 {
            return Err(EngineError::at(
                header,
                "a transform with 'repeat' needs some pause or animation with a duration",
            ));
        }
        Ok(t)
    }

    fn parse_screen(&mut self, rest: &str, no: usize) -> Result<ScreenDef> {
        let head = strip_colon(rest, no)?;
        let (name, params) = screen_header(head, no)?;
        let mut modal = false;
        let indent = match self.lines.get(self.pos) {
            Some(l) if l.indent > 0 => l.indent,
            _ => return Err(EngineError::at(no, "an indented block was expected")),
        };
        // `modal True` is a property of the screen, not an element.
        if let Some(l) = self.lines.get(self.pos) {
            let words: Vec<&str> = l.text.split_whitespace().collect();
            if let ["modal", v @ ("True" | "False")] = words.as_slice() {
                modal = *v == "True";
                self.pos += 1;
            }
        }
        let mut style = Style::default();
        let body = self.parse_widgets(indent, &mut style, &mut Vec::new(), &mut Default::default(), false)?;
        if body.is_empty() {
            return Err(EngineError::at(no, "the screen is empty"));
        }
        Ok(ScreenDef { name, params, modal, body, line: no })
    }

    /// Reads elements with indent `indent`. Property lines go to `style`/`actions`
    /// of the parent element (`owner`).
    fn parse_widgets(
        &mut self,
        indent: usize,
        style: &mut Style,
        actions: &mut Vec<ActionDef>,
        bar: &mut BarProps,
        owner: bool,
    ) -> Result<Vec<Widget>> {
        self.enter_block()?;
        let out = self.parse_widget_lines(indent, style, actions, bar, owner);
        self.depth -= 1;
        out
    }

    fn parse_widget_lines(
        &mut self,
        indent: usize,
        style: &mut Style,
        actions: &mut Vec<ActionDef>,
        bar: &mut BarProps,
        owner: bool,
    ) -> Result<Vec<Widget>> {
        let mut out = Vec::new();
        while let Some(line) = self.lines.get(self.pos).cloned() {
            if line.indent < indent {
                break;
            }
            let no = line.no;
            if line.indent > indent {
                return Err(EngineError::at(no, "unexpected indentation"));
            }
            self.pos += 1;
            let (body, block) = match line.text.strip_suffix(':') {
                Some(b) => (b.trim(), true),
                None => (line.text.as_str(), false),
            };
            let (kw, rest) = split_word(body);
            if kw == "transclude" && rest.is_empty() && !block {
                out.push(Widget::Transclude);
                continue;
            }
            if kw == "use" {
                let (name, args) = screen_call(rest, no)?;
                let inner = if block {
                    match self.lines.get(self.pos) {
                        Some(l) if l.indent > indent => {
                            let inner = l.indent;
                            self.parse_widgets(
                                inner,
                                &mut Style::default(),
                                &mut Vec::new(),
                                &mut Default::default(),
                                false,
                            )?
                        }
                        _ => return Err(EngineError::at(no, "an indented block was expected")),
                    }
                } else {
                    Vec::new()
                };
                out.push(Widget::Use { name, args, block: inner, line: no });
                continue;
            }
            let kind = match kw {
                "vbox" => Kind::Vbox,
                "hbox" => Kind::Hbox,
                "frame" => Kind::Frame,
                "text" => Kind::Text,
                "textbutton" => Kind::Button,
                "null" => Kind::Null,
                "add" => Kind::Image,
                "imagebutton" => Kind::ImageButton,
                "bar" => Kind::Bar,
                "for" if block => {
                    out.push(self.parse_screen_for(rest, &line)?);
                    continue;
                }
                "if" => {
                    out.push(self.parse_screen_if(&line)?);
                    continue;
                }
                _ if owner && !block => {
                    parse_props(&tokens(body), style, actions, bar, &self.loops, no)?;
                    continue;
                }
                _ => return Err(EngineError::at(no, format!("screen element not supported: {body}"))),
            };
            let mut kind = kind;
            let mut toks = tokens(rest);
            let mut text = String::new();
            if matches!(kind, Kind::Text | Kind::Button | Kind::Image) {
                let first = if toks.is_empty() { String::new() } else { toks.remove(0) };
                if kind == Kind::Text && (first == "what" || first == "who") {
                    kind = if first == "what" { Kind::What } else { Kind::Who };
                } else if first.starts_with(['"', '\'']) {
                    let (t, extra) = parse_string_at(&first, no)?;
                    if !extra.is_empty() {
                        return Err(EngineError::at(no, format!("unexpected text: {extra}")));
                    }
                    text = t;
                } else {
                    // A variable (`text name`, `textbutton i.caption`).
                    let name = first.strip_suffix(".caption").unwrap_or(&first);
                    if !is_ident(name) {
                        return Err(EngineError::at(no, "a text between quotes was expected"));
                    }
                    text = format!("[{name}]");
                }
            }
            let mut st = Style::default();
            let mut acts = Vec::new();
            let mut values = BarProps::default();
            parse_props(&toks, &mut st, &mut acts, &mut values, &self.loops, no)?;
            let mut children = Vec::new();
            if block {
                match self.lines.get(self.pos) {
                    Some(l) if l.indent > indent => {
                        let inner = l.indent;
                        children = self.parse_widgets(inner, &mut st, &mut acts, &mut values, true)?;
                    }
                    _ => return Err(EngineError::at(no, "an indented block was expected")),
                }
            }
            if !children.is_empty() && !matches!(kind, Kind::Vbox | Kind::Hbox | Kind::Frame) {
                return Err(EngineError::at(no, format!("'{kw}' cannot contain other elements")));
            }
            let is_button = matches!(kind, Kind::Button | Kind::ImageButton);
            if is_button && acts.is_empty() {
                return Err(EngineError::at(no, format!("'{kw}' needs 'action ...'")));
            }
            if !is_button && !acts.is_empty() {
                return Err(EngineError::at(no, "only buttons accept 'action'"));
            }
            if kind == Kind::ImageButton && st.idle.is_none() {
                return Err(EngineError::at(no, "'imagebutton' needs 'idle \"image\"'"));
            }
            let bar_values = match (values.0, values.1) {
                (Some(v), Some(r)) if kind == Kind::Bar => Some((v, r)),
                (None, None) if kind != Kind::Bar => None,
                _ => return Err(EngineError::at(no, "usage: bar value variable range maximum")),
            };
            out.push(Widget::Widget { kind, text, style: st, actions: acts, bar: bar_values, children, line: no });
        }
        Ok(out)
    }

    /// `for x in list:`
    fn parse_screen_for(&mut self, rest: &str, line: &Line) -> Result<Widget> {
        let usage = || EngineError::at(line.no, "usage: for name in list:");
        let (var, list) = rest.split_once(" in ").ok_or_else(usage)?;
        let var = var.trim().to_string();
        if !is_ident(&var) {
            return Err(usage());
        }
        let list = parse_expr(list.trim()).map_err(|e| e.with_line(line.no))?;
        let indent = match self.lines.get(self.pos) {
            Some(l) if l.indent > line.indent => l.indent,
            _ => return Err(EngineError::at(line.no, "an indented block was expected")),
        };
        self.loops.push(var.clone());
        let body = self.parse_widgets(indent, &mut Style::default(), &mut Vec::new(), &mut Default::default(), false);
        self.loops.pop();
        Ok(Widget::For { var, list, body: body?, line: line.no })
    }

    fn parse_screen_if(&mut self, line: &Line) -> Result<Widget> {
        let mut branches = Vec::new();
        let mut else_body = Vec::new();
        let mut header = line.clone();
        loop {
            let (kw, rest) = split_word(&header.text);
            let cond = if kw == "else" {
                None
            } else {
                let src = strip_colon(rest, header.no)?;
                Some(parse_expr(src).map_err(|e| e.with_line(header.no))?)
            };
            let body = match self.lines.get(self.pos) {
                Some(l) if l.indent > line.indent => {
                    let inner = l.indent;
                    self.parse_widgets(inner, &mut Style::default(), &mut Vec::new(), &mut Default::default(), false)?
                }
                _ => return Err(EngineError::at(header.no, "an indented block was expected")),
            };
            match cond {
                Some(c) => branches.push((c, body)),
                None => {
                    else_body = body;
                    break;
                }
            }
            match self.lines.get(self.pos) {
                Some(n) if n.indent == line.indent && matches!(split_word(&n.text).0, "elif" | "else") => {
                    header = n.clone();
                    self.pos += 1;
                }
                _ => break,
            }
        }
        Ok(Widget::If { branches, else_body, line: line.no })
    }

    /// Reads the indented block after a header with indent `parent`.
    fn parse_child_block(&mut self, parent: usize, header_no: usize) -> Result<Vec<Node>> {
        match self.lines.get(self.pos) {
            Some(l) if l.indent > parent => {
                let indent = l.indent;
                self.parse_block(indent)
            }
            _ => Err(EngineError::at(header_no, "an indented block was expected")),
        }
    }

    fn enter_block(&mut self) -> Result<()> {
        self.depth += 1;
        if self.depth > MAX_BLOCK_DEPTH {
            let no = self.lines.get(self.pos).map_or(0, |l| l.no);
            return Err(EngineError::at(no, format!("too many nested blocks (maximum {MAX_BLOCK_DEPTH})")));
        }
        Ok(())
    }

    fn parse_block(&mut self, indent: usize) -> Result<Vec<Node>> {
        self.enter_block()?;
        let out = self.parse_lines(indent);
        self.depth -= 1;
        out
    }

    fn parse_lines(&mut self, indent: usize) -> Result<Vec<Node>> {
        let mut out = Vec::new();
        while let Some(line) = self.lines.get(self.pos).cloned() {
            if line.indent < indent {
                break;
            }
            if line.indent > indent {
                return Err(EngineError::at(line.no, "unexpected indentation"));
            }
            // The lines of `python:` are added to the block where it is.
            if matches!(line.text.as_str(), "python:" | "python hide:") && !self.python {
                self.pos += 1;
                self.python = true;
                let body = self.parse_child_block(line.indent, line.no);
                self.python = false;
                out.extend(body?);
                continue;
            }
            let mut stmt = self.parse_stmt(&line)?;
            if let Stmt::Jump { target } | Stmt::Call { target, .. } = &mut stmt {
                *target = qualify(&self.global, target, line.no)?;
                self.refs.push((target.clone(), line.no));
            }
            out.push(Node { line: line.no, stmt });
        }
        Ok(out)
    }

    fn parse_stmt(&mut self, line: &Line) -> Result<Stmt> {
        let (kw, _) = split_word(&line.text);
        if self.python && !matches!(kw, "if" | "if:" | "while" | "for" | "else:" | "elif" | "else") {
            self.pos += 1;
            return match line.text.as_str() {
                "pass" => Ok(Stmt::Pass),
                text => parse_assign(text, line.no),
            };
        }
        match kw {
            "if" => self.parse_if(line),
            "while" => {
                self.pos += 1;
                let (_, rest) = split_word(&line.text);
                let cond = parse_expr(strip_colon(rest, line.no)?).map_err(|e| e.with_line(line.no))?;
                let body = self.parse_child_block(line.indent, line.no)?;
                Ok(Stmt::While { cond, body })
            }
            "for" => {
                self.pos += 1;
                let usage = || EngineError::at(line.no, "usage: for name in list:");
                let (_, rest) = split_word(&line.text);
                let (var, iter) = strip_colon(rest, line.no)?.split_once(" in ").ok_or_else(usage)?;
                let var = var.trim();
                if !is_ident(var) {
                    return Err(usage());
                }
                let iter = parse_expr(iter.trim()).map_err(|e| e.with_line(line.no))?;
                let body = self.parse_child_block(line.indent, line.no)?;
                Ok(Stmt::For { var: var.to_string(), iter, body })
            }
            "elif" | "else" => Err(EngineError::at(line.no, format!("'{kw}' without an 'if' before it"))),
            "menu" => self.parse_menu(line),
            "label" | "define" | "default" | "image" | "screen" | "transform" => {
                Err(EngineError::at(line.no, format!("'{kw}' is only allowed at top level")))
            }
            _ => {
                self.pos += 1;
                parse_simple(&line.text, line.no)
            }
        }
    }

    fn parse_if(&mut self, line: &Line) -> Result<Stmt> {
        self.pos += 1;
        let (_, rest) = split_word(&line.text);
        let cond = parse_expr(strip_colon(rest, line.no)?).map_err(|e| e.with_line(line.no))?;
        let body = self.parse_child_block(line.indent, line.no)?;
        let mut branches = vec![(cond, body)];
        let mut else_body = None;
        while let Some(next) = self.lines.get(self.pos).cloned() {
            if next.indent != line.indent {
                break;
            }
            let (kw, rest) = split_word(&next.text);
            if kw == "elif" {
                self.pos += 1;
                let cond = parse_expr(strip_colon(rest, next.no)?).map_err(|e| e.with_line(next.no))?;
                let body = self.parse_child_block(line.indent, next.no)?;
                branches.push((cond, body));
            } else if kw == "else" {
                self.pos += 1;
                if rest != ":" {
                    return Err(EngineError::at(next.no, "'else:' was expected"));
                }
                else_body = Some(self.parse_child_block(line.indent, next.no)?);
                break;
            } else {
                break;
            }
        }
        Ok(Stmt::If { branches, else_body })
    }

    fn parse_menu(&mut self, line: &Line) -> Result<Stmt> {
        self.pos += 1;
        let (_, rest) = split_word(&line.text);
        let label = strip_colon(rest, line.no)?;
        if !label.is_empty() && !is_ident(label) {
            return Err(EngineError::at(line.no, "usage: 'menu:' or 'menu name:'"));
        }
        let first_indent = match self.lines.get(self.pos) {
            Some(l) if l.indent > line.indent => l.indent,
            _ => return Err(EngineError::at(line.no, "the menu needs indented options")),
        };
        let mut prompt = None;
        let mut choices: Vec<MenuChoice> = Vec::new();
        while let Some(l) = self.lines.get(self.pos).cloned() {
            if l.indent < first_indent {
                break;
            }
            if l.indent > first_indent {
                return Err(EngineError::at(l.no, "unexpected indentation"));
            }
            let is_choice = (l.text.starts_with('"') || l.text.starts_with('\'')) && l.text.ends_with(':');
            self.pos += 1;
            if is_choice {
                let (text, after) = parse_string_at(&l.text, l.no)?;
                let after = after
                    .trim_end()
                    .strip_suffix(':')
                    .ok_or_else(|| EngineError::at(l.no, "':' is missing after the menu option"))?
                    .trim();
                let cond = if after.is_empty() {
                    None
                } else if let Some(c) = after.strip_prefix("if").filter(|c| c.starts_with(char::is_whitespace)) {
                    Some(parse_expr(c.trim()).map_err(|e| e.with_line(l.no))?)
                } else {
                    return Err(EngineError::at(l.no, format!("unexpected text after the option: {after}")));
                };
                let body = self.parse_child_block(first_indent, l.no)?;
                choices.push(MenuChoice { text, cond, body });
            } else {
                if prompt.is_some() || !choices.is_empty() {
                    return Err(EngineError::at(
                        l.no,
                        "the menu question must be one dialogue line before the options",
                    ));
                }
                match parse_simple(&l.text, l.no)? {
                    Stmt::Say { who, attrs, text } if attrs.is_empty() => prompt = Some((who, text)),
                    _ => return Err(EngineError::at(l.no, "inside a menu only one question and options are allowed")),
                }
            }
        }
        if choices.is_empty() {
            return Err(EngineError::at(line.no, "the menu has no options"));
        }
        Ok(Stmt::Menu { name: (!label.is_empty()).then(|| label.to_string()), prompt, choices })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comments_respect_strings() {
        assert_eq!(strip_comment("e \"#fff\" # hola"), "e \"#fff\" ");
    }

    #[test]
    fn parses_basic_structure() {
        let s = parse_script(
            "define e = Character(\"Eileen\", color=\"#fff\")\nlabel start:\n    e \"Hola\"\n    return\n",
        )
        .unwrap();
        assert_eq!(s.inits.len(), 1);
        assert_eq!(s.labels.len(), 1);
        assert_eq!(s.labels[0].body.len(), 2);
    }

    #[test]
    fn error_with_line() {
        let err = parse_script("label start:\n    e \"Hola\n").unwrap_err();
        assert_eq!(err.line, Some(2));
        let err = parse_script("label start:\n    blah blah\n").unwrap_err();
        assert_eq!(err.line, Some(2));
        let err = parse_script("label start:\n").unwrap_err();
        assert_eq!(err.line, Some(1));
    }
}
