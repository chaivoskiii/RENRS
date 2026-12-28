//! Ren'Py style text tags: `{b}`, `{i}`, `{color=#rrggbb}`, `{w}`, `{p}`, `{nw}`.
//!
//! The engine gives the dialogue text as it is (with variables already replaced); each
//! frontend uses [`parse`] to get styles and pauses, or [`plain`] to show it without format.
//!
//! | Tag | Effect |
//! |---|---|
//! | `{b}…{/b}` | bold |
//! | `{i}…{/i}` | italic |
//! | `{color=#rrggbb}…{/color}` | text color (also `#rgb`) |
//! | `{w}` / `{w=1.5}` | waits for a click / that number of seconds |
//! | `{p}` | new line and waits for a click |
//! | `{fast}` | what is before appears at once |
//! | `{nw}` | when the text is written, moves on without waiting for a click |
//! | `{{` | a literal brace `{` |

/// Style of a piece of text.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Span {
    pub bold: bool,
    pub italic: bool,
    /// Color in `#rrggbb` / `#rgb` format, if any.
    pub color: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Wait {
    /// Waits for the player to click.
    Click,
    /// Waits that number of seconds.
    Secs(f32),
}

/// A visible character with the index of its style in [`Rich::spans`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StyledChar {
    pub ch: char,
    pub span: usize,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Rich {
    pub spans: Vec<Span>,
    pub chars: Vec<StyledChar>,
    /// (position in `chars`, wait). Ordered by position.
    pub pauses: Vec<(usize, Wait)>,
    /// `{nw}`: do not wait for a click when the writing ends.
    pub no_wait: bool,
    /// Characters before `{fast}`: they appear at once.
    pub fast: usize,
}

impl Rich {
    /// Number of visible characters (line breaks count as one).
    pub fn visible_len(&self) -> usize {
        self.chars.len()
    }

    /// Text without format.
    pub fn text(&self) -> String {
        self.chars.iter().map(|c| c.ch).collect()
    }

    /// Text without tags or styles (use it when `parse` fails).
    pub fn plain(text: &str) -> Rich {
        Rich {
            spans: vec![Span::default()],
            chars: text.chars().map(|ch| StyledChar { ch, span: 0 }).collect(),
            pauses: Vec::new(),
            no_wait: false,
            fast: 0,
        }
    }
}

/// Accepted tags, for error messages.
pub const SUPPORTED: &str = "{b}, {i}, {color=#rrggbb}, {w}, {w=seconds}, {p}, {nw}, {fast}";

fn valid_color(c: &str) -> bool {
    let Some(h) = c.strip_prefix('#') else { return false };
    matches!(h.len(), 3 | 6) && h.chars().all(|c| c.is_ascii_hexdigit())
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Open {
    Bold,
    Italic,
    Color,
}

/// Parses the text. The error is a message ready to show.
pub fn parse(text: &str) -> Result<Rich, String> {
    let mut spans = vec![Span::default()];
    let mut stack: Vec<(Open, Span)> = Vec::new(); // style before opening
    let mut cur = 0usize;
    let mut chars = Vec::new();
    let mut pauses = Vec::new();
    let mut no_wait = false;
    let mut fast = 0;

    let mut it = text.chars().peekable();
    while let Some(c) = it.next() {
        if c != '{' {
            chars.push(StyledChar { ch: c, span: cur });
            continue;
        }
        if it.peek() == Some(&'{') {
            it.next();
            chars.push(StyledChar { ch: '{', span: cur });
            continue;
        }
        let mut tag = String::new();
        let mut closed = false;
        for t in it.by_ref() {
            if t == '}' {
                closed = true;
                break;
            }
            tag.push(t);
        }
        if !closed {
            return Err(format!("tag '{{{tag}' not closed (use {{{{ for a literal brace)"));
        }
        let tag = tag.trim();
        let (name, arg) = match tag.split_once('=') {
            Some((n, a)) => (n.trim(), Some(a.trim())),
            None => (tag, None),
        };
        let push_style = |kind: Open, spans: &mut Vec<Span>, stack: &mut Vec<(Open, Span)>, new: Span| {
            stack.push((kind, spans[cur].clone()));
            spans.push(new);
            spans.len() - 1
        };
        match (name, arg) {
            ("b", None) => {
                let mut s = spans[cur].clone();
                s.bold = true;
                cur = push_style(Open::Bold, &mut spans, &mut stack, s);
            }
            ("i", None) => {
                let mut s = spans[cur].clone();
                s.italic = true;
                cur = push_style(Open::Italic, &mut spans, &mut stack, s);
            }
            ("color", Some(c)) => {
                if !valid_color(c) {
                    return Err(format!("color not valid in {{color={c}}} (use #rrggbb)"));
                }
                let mut s = spans[cur].clone();
                s.color = Some(c.to_string());
                cur = push_style(Open::Color, &mut spans, &mut stack, s);
            }
            ("/b" | "/i" | "/color", None) => {
                let want = match name {
                    "/b" => Open::Bold,
                    "/i" => Open::Italic,
                    _ => Open::Color,
                };
                match stack.pop() {
                    Some((kind, prev)) if kind == want => {
                        // Goes back to the previous style (uses its index again if it exists).
                        cur = match spans.iter().position(|s| *s == prev) {
                            Some(i) => i,
                            None => {
                                spans.push(prev);
                                spans.len() - 1
                            }
                        };
                    }
                    Some((kind, _)) => {
                        return Err(format!(
                            "{{{name}}} closes a tag that is not the last one opened ({kind:?}); close them in order"
                        ))
                    }
                    None => return Err(format!("{{{name}}} does not have its opening tag")),
                }
            }
            ("w", None) => pauses.push((chars.len(), Wait::Click)),
            ("w", Some(a)) => {
                let s: f32 = a
                    .parse()
                    .ok()
                    .filter(|s: &f32| s.is_finite() && *s >= 0.0)
                    .ok_or_else(|| format!("{{w={a}}}: a number of seconds was expected"))?;
                pauses.push((chars.len(), Wait::Secs(s)));
            }
            ("p", None) => {
                chars.push(StyledChar { ch: '\n', span: cur });
                pauses.push((chars.len(), Wait::Click));
            }
            ("nw", None) => no_wait = true,
            ("fast", None) => fast = chars.len(),
            _ => return Err(format!("unknown tag '{{{tag}}}' (accepted: {SUPPORTED})")),
        }
    }
    if let Some((kind, _)) = stack.last() {
        let name = match kind {
            Open::Bold => "{b}",
            Open::Italic => "{i}",
            Open::Color => "{color}",
        };
        return Err(format!("the tag {name} was not closed"));
    }
    Ok(Rich { spans, chars, pauses, no_wait, fast })
}

/// Text without tags (for console, logs…). If the text cannot be parsed, it is returned as it is.
pub fn plain(text: &str) -> String {
    match parse(text) {
        Ok(r) => r.text(),
        Err(_) => text.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_without_tags() {
        let r = parse("Hola").unwrap();
        assert_eq!(r.text(), "Hola");
        assert_eq!(r.visible_len(), 4);
        assert!(r.pauses.is_empty() && !r.no_wait);
    }

    #[test]
    fn nested_bold_italic_and_color() {
        let r = parse("a{b}b{i}c{/i}d{/b}e{color=#f80}f{/color}").unwrap();
        let st = |i: usize| &r.spans[r.chars[i].span];
        assert_eq!(r.text(), "abcdef");
        assert!(!st(0).bold);
        assert!(st(1).bold && !st(1).italic);
        assert!(st(2).bold && st(2).italic);
        assert!(st(3).bold && !st(3).italic);
        assert!(!st(4).bold);
        assert_eq!(st(5).color.as_deref(), Some("#f80"));
    }

    #[test]
    fn pauses_and_line_break() {
        let r = parse("uno{w}dos{w=1.5}tres{p}cuatro{nw}").unwrap();
        assert_eq!(r.text(), "unodostres\ncuatro");
        assert_eq!(r.pauses, vec![(3, Wait::Click), (6, Wait::Secs(1.5)), (11, Wait::Click)]);
        assert!(r.no_wait);
    }

    #[test]
    fn literal_brace() {
        assert_eq!(parse("a {{b}} c").unwrap().text(), "a {b}} c");
    }

    #[test]
    fn clear_errors() {
        assert!(parse("{b}sin cerrar").unwrap_err().contains("not closed"));
        assert!(parse("sobra{/b}").unwrap_err().contains("opening"));
        assert!(parse("{b}{i}x{/b}{/i}").unwrap_err().contains("in order"));
        assert!(parse("{foo}").unwrap_err().contains("unknown"));
        assert!(parse("{color=rojo}x{/color}").unwrap_err().contains("color"));
        assert!(parse("{w=abc}").unwrap_err().contains("seconds"));
        assert!(parse("abre {b").unwrap_err().contains("not closed"));
    }

    #[test]
    fn plain_removes_tags_or_returns_original() {
        assert_eq!(plain("{b}hola{/b} {w}mundo"), "hola mundo");
        assert_eq!(plain("{raro}"), "{raro}");
    }
}
