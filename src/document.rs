//! A `.rpy` as it is written, to edit it without losing comments or format.
//! Line numbers are the same as the parser and its errors use.

use crate::error::{EngineError, Result};
use crate::parser::{multiline_flags, parse_script, strip_comment};

#[derive(Debug, Clone)]
pub struct Document {
    /// Each line with its original line end.
    lines: Vec<String>,
    /// See [`multiline_flags`]; calculated again after each change.
    flags: Vec<u8>,
}

/// (indent, statement, rest: spaces, comment and line end)
fn split(line: &str) -> (&str, &str, &str) {
    let body = line.trim_end_matches(['\r', '\n']);
    let code = strip_comment(body).trim_end();
    let indent = code.len() - code.trim_start_matches(|c: char| c.is_whitespace() || c == '\u{feff}').len();
    (&line[..indent], &line[indent..code.len().max(indent)], &line[code.len().max(indent)..])
}

impl Document {
    pub fn new(text: &str) -> Document {
        Document { lines: text.split_inclusive('\n').map(String::from).collect(), flags: multiline_flags(text) }
    }

    /// The whole file, the same as the original except for the changes made.
    pub fn text(&self) -> String {
        self.lines.concat()
    }

    /// The statement of line `no` (from 1), without indent or comment. `""` if there is none.
    pub fn code(&self, no: usize) -> Option<&str> {
        let line = self.lines.get(no.checked_sub(1)?)?;
        // Statements of several lines are not edited line by line.
        Some(if self.flag(no) == 0 { split(line).1 } else { "" })
    }

    /// Changes the statement of a line. If the file no longer parses after the change (and it
    /// did before), returns the error and changes nothing.
    pub fn set_code(&mut self, no: usize, code: &str) -> Result<()> {
        if code.contains(['\n', '\r']) || code.trim().is_empty() {
            return Err(EngineError::new("the new statement must be one line with content"));
        }
        let index = no
            .checked_sub(1)
            .filter(|i| *i < self.lines.len() && !split(&self.lines[*i]).1.is_empty())
            .ok_or_else(|| EngineError::new(format!("line {no} does not have a statement")))?;
        let (indent, _, rest) = split(&self.lines[index]);
        let new = format!("{indent}{}{rest}", code.trim());
        let was_valid = parse_script(&self.text()).is_ok();
        let old = std::mem::replace(&mut self.lines[index], new);
        if was_valid {
            if let Err(e) = parse_script(&self.text()) {
                self.lines[index] = old;
                return Err(e);
            }
        }
        self.refresh();
        Ok(())
    }

    /// Indent (in spaces) of line `no`.
    pub fn indent(&self, no: usize) -> usize {
        no.checked_sub(1).and_then(|i| self.lines.get(i)).map_or(0, |l| {
            split(l)
                .0
                .chars()
                .map(|c| match c {
                    '\t' => 4,
                    '\u{feff}' => 0,
                    _ => 1,
                })
                .sum()
        })
    }

    /// Last line of the block that starts at `no` (`no` itself if it opens none).
    pub fn block_end(&self, no: usize) -> usize {
        if !self.code(no).is_some_and(|c| c.ends_with(':')) {
            return no;
        }
        let mut end = no;
        for n in no + 1..=self.lines.len() {
            // Continuation lines belong to the block, whatever their indent.
            if self.flag(n) == 2 {
                end = n;
            } else if !split(&self.lines[n - 1]).1.is_empty() {
                if self.indent(n) <= self.indent(no) {
                    break;
                }
                end = n;
            }
        }
        end
    }

    /// Inserts statements after line `no`. Each one has its relative level (0 = sibling;
    /// if `no` opens a block, 0 = first inside it). Returns the line of the first one.
    pub fn insert_after(&mut self, no: usize, new: &[(usize, &str)]) -> Result<usize> {
        let code = self.code(no).ok_or_else(|| EngineError::new(format!("line {no} does not exist")))?;
        let opens = code.ends_with(':');
        let inner = (no + 1..=self.lines.len())
            .find(|n| self.flag(*n) != 2 && !split(&self.lines[*n - 1]).1.is_empty())
            .map(|n| self.indent(n))
            .filter(|i| *i > self.indent(no));
        let base = if opens { inner.unwrap_or(self.indent(no) + 4) } else { self.indent(no) };
        let eol = self.eol();
        let mut lines = Vec::new();
        for (level, code) in new {
            if code.contains(['\n', '\r']) || code.trim().is_empty() {
                return Err(EngineError::new("each statement must be a line with content"));
            }
            lines.push(format!("{}{}{eol}", " ".repeat(base + level * 4), code.trim()));
        }
        let old = self.lines.clone();
        if !self.lines[no - 1].ends_with('\n') {
            self.lines[no - 1].push_str(eol);
        }
        self.lines.splice(no..no, lines);
        self.keep_valid(old)?;
        Ok(no + 1)
    }

    /// Inserts after the whole block of `no`, at the same level as `no`.
    pub fn insert_after_block(&mut self, no: usize, new: &[(usize, &str)]) -> Result<usize> {
        let end = self.block_end(no);
        let level = self.indent(no);
        // Inserted as sibling of the last line, then the indent is fixed to the header level.
        let old = self.lines.clone();
        let eol = self.eol();
        if end == 0 || end > self.lines.len() {
            return Err(EngineError::new(format!("line {no} does not exist")));
        }
        if !self.lines[end - 1].ends_with('\n') {
            self.lines[end - 1].push_str(eol);
        }
        let lines: Vec<String> =
            new.iter().map(|(depth, code)| format!("{}{}{eol}", " ".repeat(level + depth * 4), code.trim())).collect();
        self.lines.splice(end..end, lines);
        self.keep_valid(old)?;
        Ok(end + 1)
    }

    /// Line end that the file uses (the last line may have none).
    fn eol(&self) -> &'static str {
        if self.lines.iter().any(|l| l.ends_with("\r\n")) {
            "\r\n"
        } else {
            "\n"
        }
    }

    /// Inserts just before line `no`, with the same indent.
    pub fn insert_before(&mut self, no: usize, new: &[(usize, &str)]) -> Result<usize> {
        if self.code(no).unwrap_or_default().is_empty() {
            return Err(EngineError::new(format!("line {no} does not have a statement")));
        }
        let (level, eol) = (self.indent(no), self.eol());
        let lines: Vec<String> =
            new.iter().map(|(depth, code)| format!("{}{}{eol}", " ".repeat(level + depth * 4), code.trim())).collect();
        let old = self.lines.clone();
        self.lines.splice(no - 1..no - 1, lines);
        self.keep_valid(old)?;
        Ok(no)
    }

    /// Deletes the statement of line `no` and, if it opens a block, the whole block.
    pub fn remove_block(&mut self, no: usize) -> Result<()> {
        if self.code(no).unwrap_or_default().is_empty() {
            return Err(EngineError::new(format!("line {no} does not have a statement")));
        }
        let end = self.block_end(no);
        let old = self.lines.clone();
        self.lines.drain(no - 1..end);
        self.keep_valid(old)
    }

    fn flag(&self, no: usize) -> u8 {
        no.checked_sub(1).and_then(|i| self.flags.get(i)).copied().unwrap_or(0)
    }

    fn refresh(&mut self) {
        self.flags = multiline_flags(&self.text());
    }

    /// Undoes the change if the file parsed before (`old`) and now it does not.
    fn keep_valid(&mut self, old: Vec<String>) -> Result<()> {
        if parse_script(&old.concat()).is_ok() {
            if let Err(e) = parse_script(&self.text()) {
                self.lines = old;
                return Err(e);
            }
        }
        self.refresh();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "\u{feff}# cabecera\r\nlabel start:   # entrada\r\n    e \"Hola # no es comentario\"   # saludo\r\n\r\n    return";

    #[test]
    fn exact_round_trip() {
        assert_eq!(Document::new(SRC).text(), SRC);
        assert_eq!(Document::new("").text(), "");
    }

    #[test]
    fn changes_only_the_statement() {
        let mut d = Document::new(SRC);
        assert_eq!(d.code(2), Some("label start:"));
        assert_eq!(d.code(3), Some("e \"Hola # no es comentario\""));
        d.set_code(3, "e \"Adiós\"").unwrap();
        assert_eq!(d.text(), SRC.replace("e \"Hola # no es comentario\"", "e \"Adiós\""));
    }

    #[test]
    fn does_not_save_changes_that_break_the_file() {
        let mut d = Document::new(SRC);
        assert!(d.set_code(3, "e \"sin cerrar").is_err());
        assert!(d.set_code(1, "return").is_err(), "un comentario no es una sentencia");
        assert!(d.set_code(99, "return").is_err());
        assert!(d.set_code(5, "a\nb").is_err());
        assert_eq!(d.text(), SRC);
    }

    #[test]
    fn inserts_and_deletes_blocks_without_breaking() {
        let mut d = Document::new("label start:\r\n    \"a\"\r\n    return");
        assert_eq!(d.insert_after(1, &[(0, "\"cero\"")]).unwrap(), 2);
        d.insert_after(3, &[(0, "menu:"), (1, "\"x\":"), (2, "pass")]).unwrap();
        assert_eq!(d.text(), "label start:\r\n    \"cero\"\r\n    \"a\"\r\n    menu:\r\n        \"x\":\r\n            pass\r\n    return");
        assert_eq!(d.block_end(4), 6);
        assert!(d.remove_block(5).is_err(), "un menú no puede quedarse sin opciones");
        d.remove_block(4).unwrap();
        d.insert_after(4, &[(0, "\"fin\"")]).unwrap();
        assert!(d.text().ends_with("    return\r\n    \"fin\"\r\n"));
        assert!(d.insert_after(1, &[(0, "esto no vale")]).is_err());
    }
}
