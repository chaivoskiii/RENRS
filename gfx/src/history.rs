//! Dialogue history: what was said and chosen. No macroquad dependencies.

use renrs::save::{escape, unescape};

/// Previous entries that are kept (in memory and in each save).
pub const LOG_LIMIT: usize = 200;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct LogEntry {
    pub who: Option<String>,
    /// Color of the name (`#rrggbb`).
    pub color: Option<String>,
    /// Text without tags.
    pub text: String,
    /// Option chosen in a menu or answer to `renpy.input`.
    pub choice: Option<String>,
    /// Comes from `extend`: completes the previous entry.
    pub extends: bool,
}

/// Joins the entries in reading order: `extend` replaces the line it makes longer and
/// menus without a question only appear once something was chosen.
pub fn assemble<'a>(entries: impl Iterator<Item = &'a LogEntry>) -> Vec<LogEntry> {
    let mut out: Vec<LogEntry> = Vec::new();
    for e in entries {
        if e.text.is_empty() && e.choice.is_none() {
            continue;
        }
        let grows = e.extends
            && out.last().is_some_and(|p| p.who == e.who && p.choice.is_none() && e.text.starts_with(&p.text));
        if grows {
            out.pop();
        }
        out.push(LogEntry { extends: false, ..e.clone() });
    }
    let excess = out.len().saturating_sub(LOG_LIMIT);
    out.drain(..excess);
    out
}

/// `log` lines of a save; older engine versions ignore them.
pub fn encode(log: &[LogEntry]) -> String {
    let field = |o: &Option<String>| o.as_deref().map_or_else(|| "-".to_string(), |s| format!("={}", escape(s)));
    log.iter()
        .map(|e| format!("log\t{}\t{}\t={}\t{}\n", field(&e.who), field(&e.color), escape(&e.text), field(&e.choice)))
        .collect()
}

pub fn decode(text: &str) -> Vec<LogEntry> {
    let field = |s: &str| s.strip_prefix('=').map(unescape);
    text.lines()
        .filter_map(|l| match l.split('\t').collect::<Vec<_>>().as_slice() {
            ["log", who, color, said, choice] => Some(LogEntry {
                who: field(who),
                color: field(color),
                text: field(said)?,
                choice: field(choice),
                extends: false,
            }),
            _ => None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn say(text: &str, extends: bool) -> LogEntry {
        LogEntry { text: text.into(), extends, ..Default::default() }
    }

    #[test]
    fn extend_no_duplicate_and_unchosen_menus_hidden() {
        let all = [say("Hola", false), say("Hola y adiós", true), say("", false), say("Otra", true)];
        let texts: Vec<String> = assemble(all.iter()).into_iter().map(|e| e.text).collect();
        assert_eq!(texts, ["Hola y adiós", "Otra"]);
    }

    #[test]
    fn round_trip_and_limit() {
        let e = LogEntry {
            who: Some("Vera\t-".into()),
            color: Some("#fff".into()),
            text: "a\nb\\".into(),
            choice: Some("-".into()),
            extends: false,
        };
        let log = vec![e, say("", false)];
        assert_eq!(decode(&encode(&log)), log);
        assert!(decode("log\t-\nbasura").is_empty());
        let many: Vec<LogEntry> = (0..LOG_LIMIT + 5).map(|i| say(&i.to_string(), false)).collect();
        assert_eq!(assemble(many.iter())[0].text, "5");
    }
}
