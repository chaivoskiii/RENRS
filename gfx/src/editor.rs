//! Model of the visual editor: the project scripts as editable rows. Draws nothing.
//! Each change goes through [`Document`], which keeps comments and format and does not break the file.

use renrs::atl::POSITIONS;
use renrs::{Document, Engine, Project, Source};
use std::path::PathBuf;
use std::rc::Rc;

/// What a script line is, to know what can be changed in it.
#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    Label(String),
    Say {
        who: Option<String>,
        text: String,
    },
    /// `tail` = what follows the image (` with fade`).
    Scene {
        image: String,
        tail: String,
    },
    Show {
        image: String,
        at: Option<String>,
        tail: String,
    },
    Hide(String),
    /// `tail` = what follows the text (`:` or ` if x:`).
    Choice {
        text: String,
        tail: String,
    },
    Other,
}

#[derive(Debug, Clone)]
pub struct Row {
    pub no: usize,
    pub indent: usize,
    pub code: String,
    pub kind: Kind,
}

/// What you would see on screen when you reach a row.
#[derive(Debug, Default, PartialEq)]
pub struct Preview {
    pub bg: Option<String>,
    /// (tag, image, position), in drawing order.
    pub sprites: Vec<(String, String, Option<String>)>,
    pub say: Option<(Option<String>, String)>,
    pub choices: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Character {
    pub var: String,
    pub name: String,
    pub color: Option<String>,
}

struct File {
    name: String,
    doc: Document,
    /// Content on disk the last time it was read or saved.
    saved: String,
    /// Rows already classified: calculated again on change, not every frame.
    rows: Rc<[Row]>,
}

pub struct Editor {
    pub project: Project,
    files: Vec<File>,
    current: usize,
    pub selected: usize,
    undo: Vec<(usize, Document, usize)>,
    characters: Vec<Character>,
    images: Vec<String>,
    /// Broken script already warned about: saving the same again is allowed.
    warned: Option<String>,
}

/// Quoted string at the start of `s`: (content, rest).
fn unquote(s: &str) -> Option<(String, &str)> {
    let quote = s.chars().next().filter(|c| *c == '"' || *c == '\'')?;
    let (mut out, mut escaped) = (String::new(), false);
    for (i, c) in s.char_indices().skip(1) {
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
            return Some((out, &s[i + 1..]));
        } else {
            out.push(c);
        }
    }
    None
}

pub fn quote(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n").replace('\t', "\\t"))
}

fn is_ident(s: &str) -> bool {
    s.chars().next().is_some_and(|c| c.is_alphabetic() || c == '_')
        && s.chars().all(|c| c.is_alphanumeric() || c == '_')
}

fn classify(code: &str) -> Kind {
    if let Some((text, rest)) = unquote(code) {
        // `"Name" "text"`
        if let Some((line, after)) = unquote(rest.trim()) {
            if after.trim().is_empty() {
                let name = code[..code.len() - rest.len()].to_string();
                return Kind::Say { who: Some(name), text: line };
            }
        }
        return match rest.trim() {
            "" => Kind::Say { who: None, text },
            t if t.ends_with(':') => Kind::Choice { text, tail: rest.to_string() },
            _ => Kind::Other,
        };
    }
    let (word, rest) = code.split_once(' ').unwrap_or((code, ""));
    let rest = rest.trim();
    let (body, tail) = match rest.split_once(" with ") {
        Some((b, t)) => (b.trim(), format!(" with {}", t.trim())),
        None => (rest, String::new()),
    };
    match word {
        "label" => Kind::Label(rest.split(['(', ':']).next().unwrap_or_default().trim().to_string()),
        "scene" if !body.is_empty() => Kind::Scene { image: body.to_string(), tail },
        "show" if !body.starts_with("screen ") && !body.is_empty() => {
            // `at` can have a list (`left, bounce`) and goes before or after `zorder`.
            let (body, zorder) = match body.split_once(" zorder ") {
                Some((b, z)) => {
                    let (n, after) = z.trim().split_once(' ').unwrap_or((z.trim(), ""));
                    (format!("{b} {after}").trim().to_string(), format!(" zorder {n}"))
                }
                None => (body.to_string(), String::new()),
            };
            let (image, at) = match body.split_once(" at ") {
                Some((i, a)) => (i.trim().to_string(), Some(a.trim().to_string())),
                None => (body.clone(), None),
            };
            Kind::Show { image, at, tail: format!("{zorder}{tail}") }
        }
        "hide" if !body.starts_with("screen ") && !body.is_empty() => Kind::Hide(body.to_string()),
        _ => {
            // `e "text"` or `e happy "text"`: expressions are kept with the character.
            let start = code.find(['"', '\'']).unwrap_or(code.len());
            let who = code[..start].trim();
            match unquote(&code[start..]) {
                // `voice "a.ogg"` or `jump expression "x"` are not dialogue.
                Some((text, after))
                    if who.split_whitespace().all(is_ident)
                        && !NOT_SPEAKERS.contains(&word)
                        && after.trim().is_empty() =>
                {
                    Kind::Say { who: Some(who.to_string()), text }
                }
                _ => Kind::Other,
            }
        }
    }
}

/// Statements that have a quoted text that nobody says.
const NOT_SPEAKERS: [&str; 10] = ["voice", "queue", "play", "stop", "jump", "call", "return", "renpy", "nvl", "with"];

/// Rows with content; inside `screen` and `transform` nothing is dialogue.
fn rows_of(doc: &Document) -> Vec<Row> {
    let mut block_is_script = true;
    let mut global = String::new();
    let mut out = Vec::new();
    let mut no = 0;
    while let Some(code) = doc.code({
        no += 1;
        no
    }) {
        if code.is_empty() {
            continue;
        }
        let indent = doc.indent(no);
        if indent == 0 {
            block_is_script = code.starts_with("label ");
        }
        let mut kind = if block_is_script { classify(code) } else { Kind::Other };
        // `label .end:` is saved with its full name for "Try here" and the map.
        if let Kind::Label(name) = &mut kind {
            if name.starts_with('.') {
                *name = format!("{global}{name}");
            } else {
                global = name.split('.').next().unwrap_or_default().to_string();
            }
        }
        out.push(Row { no, indent, code: code.to_string(), kind });
    }
    out
}

impl Editor {
    pub fn open(path: impl Into<PathBuf>) -> Result<Editor, String> {
        let project = Project::open(path.into()).map_err(|e| e.to_string())?;
        let files = project
            .sources()
            .map_err(|e| e.to_string())?
            .into_iter()
            .map(|s| {
                let doc = Document::new(&s.text);
                File { rows: rows_of(&doc).into(), doc, name: s.name, saved: s.text }
            })
            .collect::<Vec<_>>();
        // Starts in the file that has `label start`.
        let current = files.iter().position(|f| f.doc.text().contains("label start:")).unwrap_or(0);
        // And at its first dialogue, so the preview shows something.
        let selected = files[current].rows.iter().position(|r| matches!(r.kind, Kind::Say { .. })).unwrap_or(0);
        let mut editor = Editor {
            project,
            files,
            current,
            selected,
            undo: Vec::new(),
            characters: Vec::new(),
            images: Vec::new(),
            warned: None,
        };
        editor.reindex();
        Ok(editor)
    }

    pub fn file_name(&self) -> &str {
        &self.files[self.current].name
    }

    pub fn switch_file(&mut self, step: isize) {
        let n = self.files.len() as isize;
        self.current = (self.current as isize + step).rem_euclid(n) as usize;
        self.selected = 0;
    }

    pub fn rows(&self) -> Rc<[Row]> {
        self.files[self.current].rows.clone()
    }

    /// Calculates again the rows of the current file and the lists of characters and images.
    fn reindex(&mut self) {
        let f = &mut self.files[self.current];
        f.rows = rows_of(&f.doc).into();
        self.characters = self.find_characters();
        self.images = self.find_images();
    }

    pub fn row(&self) -> Option<Row> {
        self.files[self.current].rows.get(self.selected).cloned()
    }

    pub fn dirty(&self) -> bool {
        self.files.iter().any(|f| f.doc.text() != f.saved)
    }

    fn change(&mut self, edit: impl FnOnce(&mut Document) -> renrs::Result<()>) -> Result<(), String> {
        let before = self.files[self.current].doc.clone();
        edit(&mut self.files[self.current].doc).map_err(|e| e.to_string())?;
        if self.files[self.current].doc.text() != before.text() {
            self.undo.push((self.current, before, self.selected));
            self.reindex();
        }
        self.selected = self.selected.min(self.rows().len().saturating_sub(1));
        Ok(())
    }

    fn set_code(&mut self, code: String) -> Result<(), String> {
        let row = self.row().ok_or("No line is selected")?;
        self.change(|d| d.set_code(row.no, &code))
    }

    /// Changes the text of a dialogue or an option.
    pub fn set_text(&mut self, new: &str) -> Result<(), String> {
        match self.row().map(|r| r.kind) {
            Some(Kind::Say { who, .. }) => {
                self.set_code(who.map_or_else(|| quote(new), |w| format!("{w} {}", quote(new))))
            }
            Some(Kind::Choice { tail, .. }) => self.set_code(format!("{}{tail}", quote(new))),
            _ => Err("This line has no text to change".into()),
        }
    }

    pub fn set_speaker(&mut self, who: Option<&str>) -> Result<(), String> {
        let Some(Kind::Say { text, .. }) = self.row().map(|r| r.kind) else {
            return Err("Select a dialogue".into());
        };
        self.set_code(who.map_or_else(|| quote(&text), |w| format!("{w} {}", quote(&text))))
    }

    pub fn set_image(&mut self, new: &str) -> Result<(), String> {
        match self.row().map(|r| r.kind) {
            Some(Kind::Scene { tail, .. }) => self.set_code(format!("scene {new}{tail}")),
            Some(Kind::Show { at, tail, .. }) => {
                let at = at.map(|a| format!(" at {a}")).unwrap_or_default();
                self.set_code(format!("show {new}{at}{tail}"))
            }
            _ => Err("Select a background or a character".into()),
        }
    }

    pub fn set_position(&mut self, at: Option<&str>) -> Result<(), String> {
        let Some(Kind::Show { image, tail, .. }) = self.row().map(|r| r.kind) else {
            return Err("Select a character".into());
        };
        let Some(Kind::Show { at: old, .. }) = self.row().map(|r| r.kind) else { unreachable!() };
        // Changes the position and keeps the transforms (`at left, bounce`).
        let mut parts: Vec<String> =
            old.iter().flat_map(|a| a.split(',')).map(|p| p.trim().to_string()).filter(|p| !p.is_empty()).collect();
        parts.retain(|p| !POSITIONS.contains(&p.as_str()));
        if let Some(position) = at {
            parts.insert(0, position.to_string());
        }
        let at = if parts.is_empty() { String::new() } else { format!(" at {}", parts.join(", ")) };
        self.set_code(format!("show {image}{at}{tail}"))
    }

    /// Inserts below the selected row (below its whole block if it is a `menu`) and selects it.
    pub fn insert(&mut self, lines: &[(usize, &str)]) -> Result<(), String> {
        let row = self.row().ok_or("Select where to insert")?;
        if matches!(row.kind, Kind::Other) && row.indent == 0 {
            return Err("Select a line inside a label".into());
        }
        // What goes below `jump` or `return` would never be seen: it is put before.
        let leaves = row.code.starts_with("jump ") || row.code == "return" || row.code.starts_with("return ");
        let after = if row.code.starts_with("menu") { self.files[self.current].doc.block_end(row.no) } else { row.no };
        let mut new_line = 0;
        self.change(|d| {
            // After a whole block, inserts at the level of its header, not of its last line.
            new_line = if leaves {
                d.insert_before(row.no, lines)?
            } else if after != row.no {
                d.insert_after_block(row.no, lines)?
            } else {
                d.insert_after(after, lines)?
            };
            Ok(())
        })?;
        self.selected = self.rows().iter().position(|r| r.no == new_line).unwrap_or(self.selected);
        Ok(())
    }

    pub fn delete(&mut self) -> Result<(), String> {
        let row = self.row().ok_or("There is nothing to delete")?;
        self.change(|d| d.remove_block(row.no))
    }

    pub fn undo(&mut self) -> bool {
        let Some((file, doc, selected)) = self.undo.pop() else { return false };
        self.files[file].doc = doc;
        self.current = file;
        self.selected = selected;
        self.reindex();
        true
    }

    /// Saves the changes. Does not overwrite a file that another program changed since it was opened.
    pub fn save(&mut self) -> Result<usize, String> {
        // A game that no longer starts is only saved if asked twice.
        if let Err(e) = self.compile() {
            let state: String = self.files.iter().map(|f| f.doc.text()).collect();
            let worked = Engine::from_sources(
                &self.files.iter().map(|f| Source { name: f.name.clone(), text: f.saved.clone() }).collect::<Vec<_>>(),
            )
            .is_ok();
            if worked && self.dirty() && self.warned.as_ref() != Some(&state) {
                self.warned = Some(state);
                return Err(format!("The game would not start: {e}. Save again to do it anyway"));
            }
        }
        let game = self.project.game.clone();
        let changed: Vec<usize> =
            (0..self.files.len()).filter(|i| self.files[*i].doc.text() != self.files[*i].saved).collect();
        for &i in &changed {
            let path = game.join(&self.files[i].name);
            let disk = std::fs::read_to_string(&path).map_err(|e| format!("Could not read {}: {e}", path.display()))?;
            if disk != self.files[i].saved {
                return Err(format!(
                    "{} changed outside the editor: close and open it again (nothing was saved)",
                    self.files[i].name
                ));
            }
        }
        for &i in &changed {
            let path = game.join(&self.files[i].name);
            let text = self.files[i].doc.text();
            let tmp = path.with_extension("rpy.tmp");
            std::fs::write(&tmp, &text)
                .and_then(|_| std::fs::rename(&tmp, &path))
                .map_err(|e| format!("Could not save {}: {e}", path.display()))?;
            self.files[i].saved = text;
        }
        Ok(changed.len())
    }

    /// The game as it would be after saving: engine ready or the first error.
    pub fn compile(&self) -> Result<Engine, String> {
        let sources: Vec<Source> =
            self.files.iter().map(|f| Source { name: f.name.clone(), text: f.doc.text() }).collect();
        Engine::from_sources(&sources).map_err(|e| e.to_string())
    }

    fn all_codes(&self) -> Vec<String> {
        self.files.iter().flat_map(|f| f.rows.iter().map(|r| r.code.clone())).collect()
    }

    pub fn characters(&self) -> &[Character] {
        &self.characters
    }

    fn find_characters(&self) -> Vec<Character> {
        self.all_codes()
            .iter()
            .filter_map(|c| {
                let (var, value) = c.strip_prefix("define ")?.split_once('=')?;
                let args = value.trim().strip_prefix("Character(")?;
                let (name, rest) = unquote(args.trim_start())?;
                let color =
                    rest.split_once("color").and_then(|(_, v)| unquote(v.trim_start().strip_prefix('=')?.trim_start()));
                Some(Character { var: var.trim().into(), name, color: color.map(|c| c.0) })
            })
            .collect()
    }

    /// Available images: those declared with `image` and those in `game/images/`.
    pub fn images(&self) -> &[String] {
        &self.images
    }

    fn find_images(&self) -> Vec<String> {
        let mut out: Vec<String> = self
            .all_codes()
            .iter()
            .filter_map(|c| c.strip_prefix("image ")?.split_once('=').map(|(n, _)| n.trim().to_string()))
            .collect();
        if let Ok(dir) = std::fs::read_dir(self.project.game.join("images")) {
            for path in dir.flatten().map(|e| e.path()) {
                let ext = path.extension().and_then(|x| x.to_str()).unwrap_or_default().to_ascii_lowercase();
                let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
                if ["png", "jpg", "jpeg", "webp"].contains(&ext.as_str()) && stem != "main_menu" {
                    out.push(stem.replace('_', " "));
                }
            }
        }
        out.sort();
        out.dedup();
        out
    }

    /// (file, row, label, targets of `jump`/`call`).
    pub fn labels(&self) -> Vec<(usize, usize, String, Vec<String>)> {
        let mut out: Vec<(usize, usize, String, Vec<String>)> = Vec::new();
        for (file, f) in self.files.iter().enumerate() {
            for (i, row) in f.rows.iter().enumerate() {
                if let Kind::Label(name) = &row.kind {
                    out.push((file, i, name.clone(), Vec::new()));
                } else if let Some(target) = row.code.strip_prefix("jump ").or_else(|| row.code.strip_prefix("call ")) {
                    // A computed target (`expression`) cannot be drawn on the map.
                    let fixed = !target.starts_with("screen ") && !target.starts_with("expression ");
                    if let Some(last) = out.last_mut().filter(|l| l.0 == file && fixed) {
                        let target = target
                            .split(|c: char| c == '(' || c.is_whitespace())
                            .next()
                            .unwrap_or_default()
                            .to_string();
                        if !last.3.contains(&target) {
                            last.3.push(target);
                        }
                    }
                }
            }
        }
        out
    }

    /// The `label` that contains the selected row.
    pub fn current_label(&self) -> Option<String> {
        let rows = self.rows();
        rows.iter().take(self.selected + 1).rev().find_map(|r| match &r.kind {
            Kind::Label(name) => Some(name.clone()),
            _ => None,
        })
    }

    pub fn go_to(&mut self, file: usize, row: usize) {
        self.current = file;
        self.selected = row;
    }

    /// Scene when reaching the selected row: walks its label following only its path
    /// (branches of other `if` or menus do not count).
    pub fn preview(&self) -> Preview {
        let rows = self.rows();
        let Some(selected) = rows.get(self.selected) else { return Preview::default() };
        let mut path = vec![selected];
        let mut level = selected.indent;
        for row in rows[..self.selected].iter().rev() {
            if level == 0 {
                break;
            }
            if row.indent <= level {
                level = row.indent;
                path.push(row);
            }
        }
        let mut p = Preview::default();
        for row in path.iter().rev() {
            match &row.kind {
                Kind::Scene { image, .. } => {
                    p.bg = Some(image.clone());
                    p.sprites.clear();
                }
                Kind::Show { image, at, .. } => {
                    let tag = image.split_whitespace().next().unwrap_or_default().to_string();
                    match p.sprites.iter_mut().find(|s| s.0 == tag) {
                        Some(s) => {
                            if image.contains(' ') {
                                s.1 = image.clone();
                            }
                            s.2 = at.clone().or(s.2.take());
                        }
                        None => p.sprites.push((tag, image.clone(), at.clone())),
                    }
                }
                Kind::Hide(tag) => p.sprites.retain(|s| &s.0 != tag),
                Kind::Say { who, text } => p.say = Some((who.clone(), text.clone())),
                _ => {}
            }
        }
        if let Kind::Choice { .. } = selected.kind {
            // Sibling options: same level, until leaving the menu.
            let siblings = |iter: &mut dyn Iterator<Item = &Row>| -> Vec<String> {
                iter.take_while(|r| r.indent >= selected.indent)
                    .filter(|r| r.indent == selected.indent)
                    .filter_map(|r| match &r.kind {
                        Kind::Choice { text, .. } => Some(text.clone()),
                        _ => None,
                    })
                    .collect()
            };
            let mut before = siblings(&mut rows[..self.selected].iter().rev());
            before.reverse();
            before.extend(siblings(&mut rows[self.selected..].iter()));
            p.choices = before;
        }
        p
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn editor(name: &str, script: &str) -> Editor {
        let d = std::env::temp_dir().join(format!("renrs-editor-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        Project::create(&d, "x").unwrap();
        std::fs::write(d.join("game/script.rpy"), script).unwrap();
        Editor::open(d).unwrap()
    }

    const SCRIPT: &str = "define e = Character(\"Eva\", color=\"#fff\")\nlabel start:\n    scene bg a with fade\n    show eva feliz at left\n    e \"Hola\"   # saludo\n    menu:\n        \"Yes\":\n            show eva seria\n            e \"bien\"\n        \"No\" if True:\n            e \"vaya\"\n    return\nscreen s:\n    text \"no es diálogo\"\n";

    fn select(e: &mut Editor, code: &str) {
        e.selected = e.rows().iter().position(|r| r.code == code).unwrap_or_else(|| panic!("{code}"));
    }

    #[test]
    fn edits_text_character_and_image_keeping_the_rest() {
        let mut e = editor("edit", SCRIPT);
        assert!(matches!(e.rows().last().unwrap().kind, Kind::Other));
        assert_eq!(e.characters(), [Character { var: "e".into(), name: "Eva".into(), color: Some("#fff".into()) }]);
        select(&mut e, "e \"Hola\"");
        e.set_text("Di \"adiós\"\n\\ fin").unwrap();
        assert_eq!(e.row().unwrap().kind, Kind::Say { who: Some("e".into()), text: "Di \"adiós\"\n\\ fin".into() });
        e.set_speaker(None).unwrap();
        select(&mut e, "show eva feliz at left");
        e.set_position(Some("right")).unwrap();
        e.set_image("eva seria").unwrap();
        select(&mut e, "scene bg a with fade");
        e.set_image("bg b").unwrap();
        select(&mut e, "\"No\" if True:");
        e.set_text("Nunca").unwrap();
        let text = e.files[e.current].doc.text();
        for part in ["# saludo", "show eva seria at right", "scene bg b with fade", "\"Nunca\" if True:"] {
            assert!(text.contains(part), "{part}: {text}");
        }
        while e.undo() {}
        assert_eq!(e.files[e.current].doc.text(), SCRIPT);
        assert!(!e.dirty());
    }

    #[test]
    fn preview_follows_only_its_branch() {
        let mut e = editor("vista", SCRIPT);
        select(&mut e, "e \"vaya\"");
        let p = e.preview();
        assert_eq!(p.bg.as_deref(), Some("bg a"));
        assert_eq!(p.sprites, [("eva".to_string(), "eva feliz".to_string(), Some("left".to_string()))]);
        select(&mut e, "\"Yes\":");
        assert_eq!(e.preview().choices, ["Yes", "No"]);
    }

    #[test]
    fn inserts_deletes_and_keeps_external_changes() {
        let mut e = editor("guardar", SCRIPT);
        select(&mut e, "menu:");
        e.insert(&[(0, "\"después del menú\"")]).unwrap();
        let text = e.files[e.current].doc.text();
        assert!(text.contains("e \"vaya\"\n    \"después del menú\"\n    return"), "{text}");
        e.delete().unwrap();
        assert!(!e.dirty());
        e.insert(&[(0, "\"nuevo\"")]).unwrap();
        assert!(e.compile().is_ok());
        let path = e.project.game.join("script.rpy");
        std::fs::write(&path, "label start:\n    return\n").unwrap();
        assert!(e.save().unwrap_err().contains("outside the editor"));
        std::fs::write(&path, SCRIPT).unwrap();
        assert_eq!(e.save(), Ok(1));
        assert!(std::fs::read_to_string(&path).unwrap().contains("\"nuevo\""));
    }

    #[test]
    fn warns_before_saving_a_broken_game_and_inserts_where_visible() {
        let mut e = editor("roto", "label start:\n    \"a\"\n    jump fin\nlabel fin:\n    \"b\"\n");
        select(&mut e, "jump fin");
        e.insert(&[(0, "\"antes\"")]).unwrap();
        assert!(e.files[e.current].doc.text().contains("\"antes\"\n    jump fin"));
        assert_eq!(e.current_label().as_deref(), Some("start"));
        select(&mut e, "label fin:");
        e.delete().unwrap();
        assert!(e.save().unwrap_err().contains("would not start"));
        assert_eq!(e.save(), Ok(1), "la segunda vez se respeta lo que pide el autor");
    }

    #[test]
    fn position_respects_zorder_and_transforms() {
        let mut e = editor(
            "pos",
            "transform salto:\n    pass\nlabel start:\n    show eva zorder 2 at left, salto with dissolve\n    \"a\"\n",
        );
        e.selected = e.rows().iter().position(|r| r.code.starts_with("show ")).unwrap();
        e.set_position(Some("right")).unwrap();
        assert_eq!(e.row().unwrap().code, "show eva at right, salto zorder 2 with dissolve");
    }
}

#[cfg(test)]
mod dialogue_tests {
    use super::*;

    #[test]
    fn recognizes_literal_name_and_expressions() {
        for who in ["\"Vecino\"", "e feliz", "extend"] {
            let kind = classify(&format!("{who} \"hola\""));
            assert_eq!(kind, Kind::Say { who: Some(who.into()), text: "hola".into() }, "{who}");
        }
    }
}

#[cfg(test)]
mod clasificacion_tests {
    use super::*;

    #[test]
    fn quoted_statements_are_not_dialogue() {
        for code in ["voice \"a.ogg\"", "jump expression \"fin\"", "play music \"a.ogg\"", "call expression \"x\""] {
            assert!(!matches!(classify(code), Kind::Say { .. }), "{code}");
        }
        assert!(matches!(classify("e feliz \"hola\""), Kind::Say { .. }));
    }
}

#[cfg(test)]
mod posicion_tests {
    use super::*;

    #[test]
    fn new_position_replaces_the_previous_one() {
        for old in ["truecenter", "top", "topleft", "offscreenleft"] {
            let d = std::env::temp_dir().join(format!("renrs-editor-pos-{old}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&d);
            Project::create(&d, "x").unwrap();
            std::fs::write(d.join("game/script.rpy"), format!("label start:\n    show eva at {old}\n    \"a\"\n"))
                .unwrap();
            let mut e = Editor::open(d.clone()).unwrap();
            e.selected = 1;
            e.set_position(Some("right")).unwrap();
            assert_eq!(e.row().unwrap().code, "show eva at right", "{old}");
            std::fs::remove_dir_all(d).unwrap();
        }
    }
}
