//! Static check of the script before running it: undefined variables and characters,
//! badly written interpolations and text tags. So `--check` and `Engine::from_source`
//! find writing errors when loading, not in the middle of the game.

use crate::ast::*;
use crate::atl::POSITIONS;
use crate::error::{EngineError, Result};
use crate::expr::{parse_expr, split_flags, split_interp, Expr, Piece, Value};
use crate::richtext;
use crate::screen::{bind, ActionDef, CallArgs, Kind, Node as Widget, Param, ScreenDef};
use std::collections::{HashMap, HashSet};

/// A dialogue longer than this (visible characters) does not fit well in the text box.
pub const LONG_TEXT: usize = 450;

struct Checker {
    defined: HashSet<String>,
    characters: HashSet<String>,
    /// Characters with `image=`.
    with_image: HashSet<String>,
    warnings: Vec<String>,
    screens: HashSet<String>,
    params: HashMap<String, Vec<Param>>,
    transforms: HashSet<String>,
}

/// Edit distance (to suggest "did you mean…?").
fn distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut cur = vec![i + 1];
        for (j, cb) in b.iter().enumerate() {
            let cost = usize::from(ca != cb);
            cur.push((prev[j] + cost).min(prev[j + 1] + 1).min(cur[j] + 1));
        }
        prev = cur;
    }
    prev[b.len()]
}

fn suggest(name: &str, candidates: &HashSet<String>) -> String {
    let max = if name.chars().count() <= 3 { 1 } else { 2 };
    let mut best: Option<(&String, usize)> = None;
    for c in candidates {
        let d = distance(name, c);
        let better = match best {
            None => true,
            Some((bn, bd)) => d < bd || (d == bd && c < bn),
        };
        if d <= max && better {
            best = Some((c, d));
        }
    }
    match best {
        Some((c, _)) => format!(" (did you mean '{c}'?)"),
        None => String::new(),
    }
}

impl Checker {
    fn collect_assigned(&mut self, nodes: &[Node]) {
        for n in nodes {
            match &n.stmt {
                Stmt::Assign { name, op: AssignOp::Set, .. } | Stmt::Input { name, .. } => {
                    self.defined.insert(name.clone());
                }
                Stmt::If { branches, else_body } => {
                    for (_, b) in branches {
                        self.collect_assigned(b);
                    }
                    if let Some(b) = else_body {
                        self.collect_assigned(b);
                    }
                }
                Stmt::While { body, .. } => self.collect_assigned(body),
                Stmt::For { var, body, .. } => {
                    self.defined.insert(var.clone());
                    self.collect_assigned(body);
                }
                Stmt::Menu { choices, .. } => {
                    for c in choices {
                        self.collect_assigned(&c.body);
                    }
                }
                _ => {}
            }
        }
    }

    fn expr(&self, e: &Expr, line: usize) -> Result<()> {
        let mut vars = Vec::new();
        e.vars(&mut vars);
        for v in vars {
            self.var(&v, line)?;
        }
        Ok(())
    }

    fn var(&self, name: &str, line: usize) -> Result<()> {
        if self.defined.contains(name) {
            Ok(())
        } else {
            let hint = suggest(name, &self.defined);
            let how = if hint.is_empty() { format!(" (declare it with 'default {name} = ...')") } else { hint };
            Err(EngineError::at(line, format!("variable not defined: '{name}'{how}")))
        }
    }

    /// Checks the `[x]` interpolations and, if `tags`, the `{b}`… tags of a text.
    fn text(&mut self, text: &str, line: usize, tags: bool) -> Result<()> {
        let pieces = split_interp(text).map_err(|e| e.with_line(line))?;
        let mut flat = String::new();
        for p in &pieces {
            match p {
                Piece::Lit(l) => flat.push_str(l),
                Piece::Expr(src) => {
                    let e = parse_expr(split_flags(src).0)
                        .map_err(|e| EngineError::at(line, format!("in the interpolation [{src}]: {}", e.msg)))?;
                    self.expr(&e, line)?;
                    flat.push('x'); // the real value is unknown: a mark without braces
                }
            }
        }
        if tags {
            let rich = richtext::parse(&flat).map_err(|m| EngineError::at(line, m))?;
            if rich.visible_len() > LONG_TEXT {
                self.warnings.push(format!(
                    "line {line}: very long dialogue ({} characters): it may not fit in the text box; think about splitting it",
                    rich.visible_len()
                ));
            }
        }
        Ok(())
    }

    fn who(&self, who: &Option<String>, line: usize) -> Result<()> {
        match who {
            Some(w) if !w.starts_with('"') && !self.characters.contains(w) => {
                let hint = suggest(w, &self.characters);
                let how = if hint.is_empty() {
                    format!(" (define it with 'define {w} = Character(\"Name\")')")
                } else {
                    hint
                };
                Err(EngineError::at(line, format!("the character '{w}' is not defined{how}")))
            }
            _ => Ok(()),
        }
    }

    fn block(&mut self, nodes: &[Node]) -> Result<()> {
        for n in nodes {
            let line = n.line;
            match &n.stmt {
                Stmt::Say { who, attrs, text } => {
                    self.who(who, line)?;
                    if let Some(w) = who.as_ref().filter(|w| !attrs.is_empty() && !self.with_image.contains(*w)) {
                        self.warnings.push(format!(
                            "line {line}: the expression of '{w}' is ignored: add image=\"tag\" to its Character()"
                        ));
                    }
                    self.text(text, line, true)?;
                }
                Stmt::Input { prompt, .. } => self.text(prompt, line, true)?,
                Stmt::Assign { name, op, expr } => {
                    self.expr(expr, line)?;
                    if *op != AssignOp::Set {
                        self.var(name, line)?;
                    }
                }
                Stmt::If { branches, else_body } => {
                    for (cond, body) in branches {
                        self.expr(cond, line)?;
                        self.block(body)?;
                    }
                    if let Some(b) = else_body {
                        self.block(b)?;
                    }
                }
                Stmt::For { iter, body, .. } => {
                    self.expr(iter, line)?;
                    self.block(body)?;
                }
                Stmt::Return(Some(value)) => self.expr(value, line)?,
                Stmt::JumpExpr(e) => self.expr(e, line)?,
                Stmt::CallExpr { target, args } => {
                    self.expr(target, line)?;
                    for (_, e) in args {
                        self.expr(e, line)?;
                    }
                }
                Stmt::Call { args, .. } => {
                    for (_, e) in args {
                        self.expr(e, line)?;
                    }
                }
                Stmt::While { cond, body } => {
                    self.expr(cond, line)?;
                    self.block(body)?;
                }
                Stmt::Menu { prompt, choices, .. } => {
                    if let Some((who, text)) = prompt {
                        self.who(who, line)?;
                        self.text(text, line, true)?;
                    }
                    for c in choices {
                        if let Some(cond) = &c.cond {
                            self.expr(cond, line)?;
                        }
                        self.text(&c.text, line, false)?;
                        self.block(&c.body)?;
                    }
                }
                Stmt::HideScreen { name } => self.screen_ref(name, line)?,
                Stmt::ShowScreen { name, args } | Stmt::CallScreen { name, args } => {
                    self.screen_call(name, args, line)?;
                }
                Stmt::Show { at: Some(at), .. } => {
                    for n in at.split(',') {
                        if !POSITIONS.contains(&n) && !self.transforms.contains(n) {
                            let hint = suggest(n, &self.transforms);
                            self.warnings.push(format!("line {line}: unknown position or transform '{n}'{hint}"));
                        }
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn screen_ref(&self, name: &str, line: usize) -> Result<()> {
        if self.screens.contains(name) {
            return Ok(());
        }
        let hint = suggest(name, &self.screens);
        Err(EngineError::at(line, format!("the screen '{name}' does not exist{hint}")))
    }

    /// The screen exists, the arguments fit its parameters and its variables exist.
    fn screen_call(&mut self, name: &str, args: &CallArgs, line: usize) -> Result<()> {
        self.screen_ref(name, line)?;
        for (_, e) in args {
            self.argument(e, line)?;
        }
        let shape = args.iter().map(|(k, _)| (k.clone(), Value::None)).collect();
        let params = self.params.get(name).map_or(&[][..], Vec::as_slice);
        bind(name, params, shape).map(|_| ()).map_err(|m| EngineError::at(line, m))
    }

    /// Texts passed as written are interpolated: their `[variables]` must exist.
    fn argument(&mut self, e: &Expr, line: usize) -> Result<()> {
        match e {
            Expr::Lit(Value::Str(s)) => self.text(s, line, false),
            _ => self.expr(e, line),
        }
    }

    /// Checks a screen with its parameters visible only inside it.
    fn screen(&mut self, s: &ScreenDef) -> Result<()> {
        let mut added = Vec::new();
        let mut result = Ok(());
        for (name, default) in &s.params {
            if let (Some(e), true) = (default, result.is_ok()) {
                result = self.argument(e, s.line);
            }
            if self.defined.insert(name.clone()) {
                added.push(name.clone());
            }
        }
        // `items` only exists in the choice screen.
        if s.name == "choice" && self.defined.insert("items".into()) {
            added.push("items".into());
        }
        let result = result.and_then(|()| self.widgets(&s.body));
        added.iter().for_each(|v| {
            self.defined.remove(v);
        });
        result
    }

    fn widgets(&mut self, nodes: &[Widget]) -> Result<()> {
        for n in nodes {
            match n {
                Widget::Use { name, args, block, line } => {
                    self.screen_call(name, args, *line)?;
                    self.widgets(block)?;
                }
                Widget::Transclude => {}
                Widget::If { branches, else_body, line } => {
                    for (cond, body) in branches {
                        self.expr(cond, *line)?;
                        self.widgets(body)?;
                    }
                    self.widgets(else_body)?;
                }
                Widget::For { var, list, body, line } => {
                    self.expr(list, *line)?;
                    let added: Vec<String> =
                        [var.clone(), "_index".into()].into_iter().filter(|v| self.defined.insert(v.clone())).collect();
                    self.widgets(body)?;
                    added.iter().for_each(|v| {
                        self.defined.remove(v);
                    });
                }
                Widget::Widget { text, actions, bar, children, line, .. } => {
                    self.text(text, *line, false)?;
                    if let Some((value, range)) = bar {
                        self.expr(value, *line)?;
                        self.expr(range, *line)?;
                    }
                    for a in actions {
                        match a {
                            ActionDef::Return(Some(e)) => self.expr(e, *line)?,
                            ActionDef::SetVariable(name, e) => {
                                self.var(name, *line)?;
                                self.expr(e, *line)?;
                            }
                            ActionDef::ToggleVariable(name) => self.var(name, *line)?,
                            ActionDef::Show(s, args) => self.screen_call(s, args, *line)?,
                            ActionDef::Hide(s) => self.screen_ref(s, *line)?,
                            ActionDef::Choose(e) => self.expr(e, *line)?,
                            ActionDef::Jump(_)
                            | ActionDef::Return(None)
                            | ActionDef::Start
                            | ActionDef::ShowMenu(_)
                            | ActionDef::Quit => {}
                        }
                    }
                    self.widgets(children)?;
                }
            }
        }
        Ok(())
    }
}

/// Does any element meet the condition? Follows the `use` (`seen` avoids loops).
fn any_widget<'a>(
    nodes: &'a [Widget],
    screens: &'a [ScreenDef],
    seen: &mut HashSet<&'a str>,
    test: &dyn Fn(Kind, &[ActionDef]) -> bool,
) -> bool {
    nodes.iter().any(|n| match n {
        Widget::Widget { kind, actions, children, .. } => {
            test(*kind, actions) || any_widget(children, screens, seen, test)
        }
        Widget::If { branches, else_body, .. } => {
            branches.iter().any(|(_, b)| any_widget(b, screens, seen, test))
                || any_widget(else_body, screens, seen, test)
        }
        Widget::For { body, .. } => any_widget(body, screens, seen, test),
        Widget::Use { name, block, .. } => {
            any_widget(block, screens, seen, test)
                || screens
                    .iter()
                    .find(|s| s.name == *name)
                    .is_some_and(|s| seen.insert(&s.name) && any_widget(&s.body, screens, seen, test))
        }
        Widget::Transclude => false,
    })
}

fn called(nodes: &[Node], out: &mut Vec<(String, usize)>) {
    for n in nodes {
        match &n.stmt {
            Stmt::CallScreen { name, .. } => out.push((name.clone(), n.line)),
            Stmt::If { branches, else_body } => {
                branches.iter().for_each(|(_, b)| called(b, out));
                if let Some(b) = else_body {
                    called(b, out);
                }
            }
            Stmt::While { body, .. } | Stmt::For { body, .. } => called(body, out),
            Stmt::Menu { choices, .. } => choices.iter().for_each(|c| called(&c.body, out)),
            _ => {}
        }
    }
}

/// Checks the script. Returns the warnings (doubtful but not fatal things) or the first error.
pub fn check(script: &Script) -> Result<Vec<String>> {
    let mut c = Checker {
        defined: HashSet::from(["_return".to_string()]),
        characters: HashSet::new(),
        with_image: HashSet::new(),
        warnings: Vec::new(),
        screens: HashSet::new(),
        params: HashMap::new(),
        transforms: HashSet::new(),
    };
    for s in &script.screens {
        c.params.insert(s.name.clone(), s.params.clone());
        if !c.screens.insert(s.name.clone()) {
            return Err(EngineError::at(s.line, format!("the screen '{}' is duplicated", s.name)));
        }
    }
    for t in &script.transforms {
        if POSITIONS.contains(&t.name.as_str()) || !c.transforms.insert(t.name.clone()) {
            return Err(EngineError::new(format!(
                "the transform '{}' is duplicated or is a built-in position",
                t.name
            )));
        }
    }
    for init in &script.inits {
        match init {
            InitDecl::Var { name, .. } => {
                c.defined.insert(name.clone());
            }
            InitDecl::Character { var, image, .. } => {
                c.characters.insert(var.clone());
                if image.is_some() {
                    c.with_image.insert(var.clone());
                }
            }
            InitDecl::Image { .. } => {}
        }
    }
    for l in &script.labels {
        c.defined.extend(l.params.iter().map(|(p, _)| p.clone()));
        c.collect_assigned(&l.body);
    }
    // Character names can have interpolation ("[name]").
    for init in &script.inits {
        if let InitDecl::Character { name, .. } = init {
            c.text(name, 0, false).map_err(|e| EngineError::new(format!("in the name of a character: {}", e.msg)))?;
        }
    }
    for l in &script.labels {
        for (_, default) in &l.params {
            if let Some(e) = default {
                c.expr(e, l.line)?;
            }
        }
        c.block(&l.body)?;
    }
    for s in &script.screens {
        c.screen(s)?;
        let has =
            |test: &dyn Fn(Kind, &[ActionDef]) -> bool| any_widget(&s.body, &script.screens, &mut HashSet::new(), test);
        // Without these elements the game could not be used: warn, and the engine uses its screen.
        let missing = match s.name.as_str() {
            "say" if !has(&|k, _| k == Kind::What) => Some("'text what'"),
            "choice" if !has(&|_, a| a.iter().any(|a| matches!(a, ActionDef::Choose(_)))) => {
                Some("a button with 'action i.action' inside 'for i in items:'")
            }
            "main_menu" if !has(&|_, a| a.iter().any(|a| matches!(a, ActionDef::Start))) => {
                Some("a button with 'action Start()'")
            }
            _ => None,
        };
        if let Some(what) = missing {
            c.warnings
                .push(format!("line {}: the screen '{}' is missing {what}; the engine screen is used", s.line, s.name));
        }
    }
    let mut calls = Vec::new();
    script.labels.iter().for_each(|l| called(&l.body, &mut calls));
    for (name, line) in calls {
        let ends = |_: Kind, a: &[ActionDef]| a.iter().any(|a| matches!(a, ActionDef::Return(_) | ActionDef::Jump(_)));
        let closes = |s: &ScreenDef| s.name != name || any_widget(&s.body, &script.screens, &mut HashSet::new(), &ends);
        if !script.screens.iter().all(closes) {
            c.warnings.push(format!(
                "line {line}: the screen '{name}' has no button with Return() or Jump(): 'call screen' would never end"
            ));
        }
    }
    Ok(c.warnings)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::parse_script;

    fn run(src: &str) -> Result<Vec<String>> {
        check(&parse_script(src).unwrap())
    }

    #[test]
    fn correct_script_without_warnings() {
        let src = "define e = Character(\"Eileen\")\ndefault n = 0\nlabel start:\n    $ n += 1\n    e \"Tienes [n] y {b}negrita{/b}\"\n";
        assert!(run(src).unwrap().is_empty());
    }

    #[test]
    fn misspelled_variable_in_interpolation_with_suggestion() {
        let err = run("default afecto = 0\nlabel start:\n    \"Tienes [afecto2] puntos\"\n").unwrap_err();
        assert_eq!(err.line, Some(3));
        assert!(err.msg.contains("afecto2") && err.msg.contains("did you mean 'afecto'?"), "{}", err.msg);
    }

    #[test]
    fn misspelled_variable_in_condition() {
        let err = run("default afecto = 0\nlabel start:\n    if afectto > 1:\n        pass\n").unwrap_err();
        assert_eq!(err.line, Some(3));
        assert!(err.msg.contains("afecto"));
    }

    #[test]
    fn increment_of_undeclared_variable() {
        let err = run("label start:\n    $ pts += 1\n").unwrap_err();
        assert!(err.msg.contains("pts"));
        // But a simple assignment declares it.
        assert!(run("label start:\n    $ pts = 1\n    $ pts += 1\n").is_ok());
    }

    #[test]
    fn missing_character() {
        let err = run("define e = Character(\"Eileen\")\nlabel start:\n    ee \"Hola\"\n").unwrap_err();
        assert_eq!(err.line, Some(4 - 1));
        assert!(err.msg.contains("'ee'") && err.msg.contains("'e'"), "{}", err.msg);
    }

    #[test]
    fn missing_character_in_menu_question() {
        let err = run("label start:\n    menu:\n        x \"¿?\"\n        \"a\":\n            pass\n").unwrap_err();
        assert!(err.msg.contains("'x'"));
    }

    #[test]
    fn invalid_text_tags() {
        let err = run("label start:\n    \"{b}sin cerrar\"\n").unwrap_err();
        assert_eq!(err.line, Some(2));
        assert!(err.msg.contains("not closed"));
        assert!(run("label start:\n    \"{foo}\"\n").is_err());
    }

    #[test]
    fn interpolation_with_syntax_error() {
        assert!(run("label start:\n    \"a [1 +] b\"\n").is_err());
        assert!(run("label start:\n    \"a [x\"\n").is_err());
    }

    #[test]
    fn character_name_with_variable() {
        assert!(
            run("default nombre = \"A\"\ndefine m = Character(\"[nombre]\")\nlabel start:\n    m \"hola\"\n").is_ok()
        );
        assert!(run("define m = Character(\"[nadie]\")\nlabel start:\n    m \"hola\"\n").is_err());
    }

    #[test]
    fn long_dialogue_warns() {
        let long = "a".repeat(LONG_TEXT + 1);
        let w = run(&format!("label start:\n    \"{long}\"\n")).unwrap();
        assert_eq!(w.len(), 1);
        assert!(w[0].contains("very long"));
    }

    #[test]
    fn edit_distance() {
        assert_eq!(distance("afecto", "afectto"), 1);
        assert_eq!(distance("", "ab"), 2);
        assert_eq!(distance("igual", "igual"), 0);
    }
}
