//! Compiles the AST to flat instructions. So the running state is only
//! (pc, call stack, variables): easy to save, load and roll back later.

use crate::ast::*;
use crate::atl::Transform;
use crate::check::check;
use crate::error::{EngineError, Result};
use crate::expr::{BinOp, Expr, Value};
use crate::screen::{self, CallArgs, Param, ScreenDef};
use std::collections::HashMap;

#[derive(Debug, Clone)]
pub struct MenuEntry {
    pub text: String,
    pub cond: Option<Expr>,
    pub target: usize,
}

#[derive(Debug, Clone)]
pub enum Instr {
    Say {
        who: Option<String>,
        text: String,
    },
    /// Changes the expression of a visible sprite (`e happy "…"`).
    Expression {
        tag: String,
        attrs: Vec<String>,
    },
    Scene {
        image: String,
        transition: Option<String>,
    },
    Show {
        tag: String,
        attrs: Vec<String>,
        at: Option<String>,
        zorder: Option<i32>,
        transition: Option<String>,
    },
    Hide {
        tag: String,
        transition: Option<String>,
    },
    Play {
        channel: String,
        file: String,
        fadein: Option<f64>,
        looping: Option<bool>,
    },
    Stop {
        channel: String,
        fadeout: Option<f64>,
    },
    Pause {
        seconds: Option<f64>,
    },
    Assign {
        name: String,
        op: AssignOp,
        expr: Expr,
    },
    Input {
        name: String,
        prompt: String,
        default: String,
        length: usize,
    },
    Jump(String),
    Call(String),
    Return(Option<Expr>),
    ShowScreen(String, CallArgs),
    HideScreen(String),
    CallScreen(String, CallArgs),
    JumpIfFalse {
        cond: Expr,
        target: usize,
    },
    Goto(usize),
    /// `end`: where to go on if no option is available.
    Menu {
        prompt: Option<(Option<String>, String)>,
        choices: Vec<MenuEntry>,
        end: usize,
    },
    /// Arguments of the `call` that comes right after.
    Args(CallArgs),
    /// First instruction of a label with parameters.
    Params {
        label: String,
        params: Vec<Param>,
    },
    JumpExpr(Expr),
    CallExpr(Expr),
    NvlClear,
}

#[derive(Debug, Clone)]
pub struct Program {
    pub instrs: Vec<Instr>,
    /// Script line of each instruction (same length as `instrs`).
    pub lines: Vec<usize>,
    pub labels: HashMap<String, usize>,
    /// Names of `menu name:`. Kept apart so save positions do not change.
    pub menu_labels: HashMap<String, usize>,
    pub inits: Vec<InitDecl>,
    pub screens: HashMap<String, ScreenDef>,
    pub transforms: HashMap<String, Transform>,
    /// Check warnings (doubtful things that do not stop the script from running).
    pub warnings: Vec<String>,
}

struct Compiler {
    instrs: Vec<Instr>,
    lines: Vec<usize>,
    cur_line: usize,
    /// Index of the first instruction of the label being compiled.
    label_start: usize,
    warnings: Vec<String>,
    /// Compiled `for` loops, to name their hidden variables.
    loops: usize,
    /// `menu name:` found: (name, instruction, line).
    menus: Vec<(String, usize, usize)>,
    label: String,
    /// Character → image tag (`Character(image=…)`).
    images: HashMap<String, String>,
}

impl Compiler {
    fn push(&mut self, i: Instr) -> usize {
        self.instrs.push(i);
        self.lines.push(self.cur_line);
        self.instrs.len() - 1
    }

    fn here(&self) -> usize {
        self.instrs.len()
    }

    fn block(&mut self, nodes: &[Node]) {
        for node in nodes {
            self.cur_line = node.line;
            self.stmt(node);
        }
    }

    fn stmt(&mut self, node: &Node) {
        match &node.stmt {
            Stmt::Say { who, attrs, text } => {
                if let Some(tag) = who.as_ref().and_then(|w| self.images.get(w)).filter(|_| !attrs.is_empty()) {
                    let tag = tag.clone();
                    self.push(Instr::Expression { tag, attrs: attrs.clone() });
                }
                self.push(Instr::Say { who: who.clone(), text: text.clone() });
            }
            Stmt::Scene { image, transition } => {
                self.push(Instr::Scene { image: image.clone(), transition: transition.clone() });
            }
            Stmt::Show { tag, attrs, at, zorder, transition } => {
                self.push(Instr::Show {
                    tag: tag.clone(),
                    attrs: attrs.clone(),
                    at: at.clone(),
                    zorder: *zorder,
                    transition: transition.clone(),
                });
            }
            Stmt::Hide { tag, transition } => {
                self.push(Instr::Hide { tag: tag.clone(), transition: transition.clone() });
            }
            Stmt::With { transition } => {
                // Applies the transition to the previous visual instruction *of the same label* if it has none.
                let attachable = self.instrs.len() > self.label_start;
                match (attachable, self.instrs.last_mut()) {
                    (
                        true,
                        Some(Instr::Scene { transition: t, .. })
                        | Some(Instr::Show { transition: t, .. })
                        | Some(Instr::Hide { transition: t, .. }),
                    ) => {
                        if t.is_none() {
                            if transition != "None" {
                                *t = Some(transition.clone());
                            }
                        } else {
                            self.warnings.push(format!(
                                "line {}: 'with {transition}' is ignored: the previous instruction already has a transition",
                                node.line
                            ));
                        }
                    }
                    _ => self.warnings.push(format!(
                        "line {}: 'with {transition}' is ignored: it must go right after a scene, show or hide",
                        node.line
                    )),
                }
            }
            Stmt::Play { channel, file, fadein, looping } => {
                self.push(Instr::Play {
                    channel: channel.clone(),
                    file: file.clone(),
                    fadein: *fadein,
                    looping: *looping,
                });
            }
            Stmt::Stop { channel, fadeout } => {
                self.push(Instr::Stop { channel: channel.clone(), fadeout: *fadeout });
            }
            Stmt::Pause { seconds } => {
                self.push(Instr::Pause { seconds: *seconds });
            }
            Stmt::Assign { name, op, expr } => {
                self.push(Instr::Assign { name: name.clone(), op: *op, expr: expr.clone() });
            }
            Stmt::Input { name, prompt, default, length } => {
                self.push(Instr::Input {
                    name: name.clone(),
                    prompt: prompt.clone(),
                    default: default.clone(),
                    length: *length,
                });
            }
            Stmt::Jump { target } => {
                self.push(Instr::Jump(target.clone()));
            }
            Stmt::Call { target, args } => {
                if !args.is_empty() {
                    self.push(Instr::Args(args.clone()));
                }
                self.push(Instr::Call(target.clone()));
            }
            Stmt::JumpExpr(e) => {
                self.push(Instr::JumpExpr(e.clone()));
            }
            Stmt::CallExpr { target, args } => {
                if !args.is_empty() {
                    self.push(Instr::Args(args.clone()));
                }
                self.push(Instr::CallExpr(target.clone()));
            }
            Stmt::NvlClear => {
                self.push(Instr::NvlClear);
            }
            Stmt::Return(value) => {
                self.push(Instr::Return(value.clone()));
            }
            Stmt::For { var, iter, body } => {
                // The loop state lives in hidden variables: so it is saved with the game.
                self.loops += 1;
                let (items, index) =
                    (format!("@{}_for{}", self.label, self.loops), format!("@{}_i{}", self.label, self.loops));
                let set = |name: &str, expr: Expr| Instr::Assign { name: name.to_string(), op: AssignOp::Set, expr };
                let var_of = |name: &str| Box::new(Expr::Var(name.to_string()));
                self.push(set(&items, Expr::Call("@iter", vec![iter.clone()])));
                self.push(set(&index, Expr::Lit(Value::Int(0))));
                let start = self.here();
                let more = Expr::Binary(BinOp::Lt, var_of(&index), Box::new(Expr::Call("len", vec![*var_of(&items)])));
                let jf = self.push(Instr::JumpIfFalse { cond: more, target: 0 });
                self.push(set(var, Expr::Index(var_of(&items), var_of(&index))));
                let one = Box::new(Expr::Lit(Value::Int(1)));
                self.push(set(&index, Expr::Binary(BinOp::Add, var_of(&index), one)));
                self.block(body);
                self.cur_line = node.line;
                self.push(Instr::Goto(start));
                let end = self.here();
                if let Instr::JumpIfFalse { target, .. } = &mut self.instrs[jf] {
                    *target = end;
                }
                // Empties the copy so it does not make saves bigger.
                self.push(set(&items, Expr::Lit(Value::None)));
            }
            Stmt::Pass => {}
            Stmt::ShowScreen { name, args } => {
                self.push(Instr::ShowScreen(name.clone(), args.clone()));
            }
            Stmt::HideScreen { name } => {
                self.push(Instr::HideScreen(name.clone()));
            }
            Stmt::CallScreen { name, args } => {
                self.push(Instr::CallScreen(name.clone(), args.clone()));
            }
            Stmt::If { branches, else_body } => {
                let mut end_gotos = Vec::new();
                for (cond, body) in branches {
                    self.cur_line = node.line;
                    let jf = self.push(Instr::JumpIfFalse { cond: cond.clone(), target: 0 });
                    self.block(body);
                    self.cur_line = node.line;
                    end_gotos.push(self.push(Instr::Goto(0)));
                    let next = self.here();
                    if let Instr::JumpIfFalse { target, .. } = &mut self.instrs[jf] {
                        *target = next;
                    }
                }
                if let Some(body) = else_body {
                    self.block(body);
                }
                let end = self.here();
                for g in end_gotos {
                    self.instrs[g] = Instr::Goto(end);
                }
            }
            Stmt::While { cond, body } => {
                let start = self.here();
                let jf = self.push(Instr::JumpIfFalse { cond: cond.clone(), target: 0 });
                self.block(body);
                self.cur_line = node.line;
                self.push(Instr::Goto(start));
                let end = self.here();
                if let Instr::JumpIfFalse { target, .. } = &mut self.instrs[jf] {
                    *target = end;
                }
            }
            Stmt::Menu { name, prompt, choices } => {
                let menu_at = self.push(Instr::Menu { prompt: prompt.clone(), choices: Vec::new(), end: 0 });
                if let Some(name) = name {
                    self.menus.push((name.clone(), menu_at, node.line));
                }
                let mut entries = Vec::new();
                let mut gotos = Vec::new();
                for ch in choices {
                    let start = self.here();
                    self.block(&ch.body);
                    self.cur_line = node.line;
                    gotos.push(self.push(Instr::Goto(0)));
                    entries.push(MenuEntry { text: ch.text.clone(), cond: ch.cond.clone(), target: start });
                }
                let end = self.here();
                for g in gotos {
                    self.instrs[g] = Instr::Goto(end);
                }
                self.instrs[menu_at] = Instr::Menu { prompt: prompt.clone(), choices: entries, end };
            }
        }
    }
}

fn screen_jumps(nodes: &[screen::Node], out: &mut Vec<(String, usize)>) {
    for n in nodes {
        match n {
            screen::Node::Widget { actions, children, line, .. } => {
                for a in actions {
                    if let screen::ActionDef::Jump(l) = a {
                        out.push((l.clone(), *line));
                    }
                }
                screen_jumps(children, out);
            }
            screen::Node::For { body, .. } | screen::Node::Use { block: body, .. } => screen_jumps(body, out),
            screen::Node::Transclude => {}
            screen::Node::If { branches, else_body, .. } => {
                branches.iter().for_each(|(_, b)| screen_jumps(b, out));
                screen_jumps(else_body, out);
            }
        }
    }
}

/// Removes the pauses of a text already shown, so `extend` does not repeat them.
fn without_pauses(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(i) = rest.find('{') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        if let Some(after) = rest.strip_prefix("{{") {
            out.push_str("{{");
            rest = after;
            continue;
        }
        let end = rest.find('}').map_or(rest.len(), |e| e + 1);
        let tag = &rest[..end];
        let name = tag.trim_matches(['{', '}']).split('=').next().unwrap_or("").trim();
        match name {
            "w" | "nw" | "fast" => {}
            "p" => out.push('\n'),
            _ => out.push_str(tag),
        }
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}

/// Turns each `extend "…"` into the previous dialogue plus the new text, split by `{fast}`.
fn resolve_extend(nodes: &mut [Node]) -> Result<()> {
    let mut last: Option<(Option<String>, String)> = None;
    for node in nodes {
        match &mut node.stmt {
            Stmt::Say { who, attrs, text } => {
                if who.as_deref() == Some("extend") {
                    let (prev_who, prev) = last.as_ref().ok_or_else(|| {
                        EngineError::at(node.line, "'extend' must follow a dialogue of the same block")
                    })?;
                    if !attrs.is_empty() {
                        return Err(EngineError::at(node.line, "'extend' does not accept expressions"));
                    }
                    *who = prev_who.clone();
                    *text = format!("{}{{fast}}{text}", without_pauses(prev));
                }
                last = Some((who.clone(), text.clone()));
            }
            Stmt::If { branches, else_body } => {
                for (_, body) in branches {
                    resolve_extend(body)?;
                }
                if let Some(body) = else_body {
                    resolve_extend(body)?;
                }
                last = None;
            }
            Stmt::While { body, .. } | Stmt::For { body, .. } => {
                resolve_extend(body)?;
                last = None;
            }
            Stmt::Menu { choices, .. } => {
                for c in choices {
                    resolve_extend(&mut c.body)?;
                }
                last = None;
            }
            Stmt::Jump { .. }
            | Stmt::Call { .. }
            | Stmt::JumpExpr(_)
            | Stmt::CallExpr { .. }
            | Stmt::Return(_)
            | Stmt::CallScreen { .. }
            | Stmt::Input { .. } => last = None,
            _ => {}
        }
    }
    Ok(())
}

pub fn compile(script: Script) -> Result<Program> {
    let mut script = script;
    for label in &mut script.labels {
        resolve_extend(&mut label.body)?;
    }
    let mut warnings = check(&script)?;
    // The `Jump` of buttons also count as references to labels.
    for s in &script.screens {
        screen_jumps(&s.body, &mut script.refs);
    }
    let mut c = Compiler {
        instrs: Vec::new(),
        lines: Vec::new(),
        cur_line: 0,
        label_start: 0,
        warnings: Vec::new(),
        loops: 0,
        menus: Vec::new(),
        label: String::new(),
        images: script
            .inits
            .iter()
            .filter_map(|i| match i {
                InitDecl::Character { var, image: Some(tag), .. } => Some((var.clone(), tag.clone())),
                _ => None,
            })
            .collect(),
    };
    let mut labels: HashMap<String, usize> = HashMap::new();
    // Labels are next to each other: one that ends without jump/return goes on to the next (like Ren'Py).
    for label in &script.labels {
        // Numbering per label: editing another one does not change the names saved in a game.
        c.loops = 0;
        c.label = label.name.clone();
        if labels.insert(label.name.clone(), c.here()).is_some() {
            return Err(EngineError::at(label.line, format!("the label '{}' is duplicated", label.name)));
        }
        c.label_start = c.here();
        if !label.params.is_empty() {
            c.cur_line = label.line;
            c.push(Instr::Params { label: label.name.clone(), params: label.params.clone() });
        }
        c.block(&label.body);
    }
    c.push(Instr::Return(None));
    let mut menu_labels = HashMap::new();
    for (name, at, line) in std::mem::take(&mut c.menus) {
        if labels.contains_key(&name) || menu_labels.insert(name.clone(), at).is_some() {
            return Err(EngineError::at(line, format!("the label '{name}' is duplicated")));
        }
    }
    for (target, line) in &script.refs {
        if !labels.contains_key(target) && !menu_labels.contains_key(target) {
            return Err(EngineError::at(*line, format!("the label '{target}' does not exist")));
        }
    }
    // Arguments that do not fit the label parameters: better to know when loading.
    for (i, instr) in c.instrs.iter().enumerate() {
        let (Instr::Call(target) | Instr::Jump(target)) = instr else { continue };
        let args: &[_] = match i.checked_sub(1).map(|p| &c.instrs[p]) {
            Some(Instr::Args(a)) if matches!(instr, Instr::Call(_)) => a,
            _ => &[],
        };
        let params = script.labels.iter().find(|l| l.name == *target).map_or(&[][..], |l| &l.params);
        let dummy = args.iter().map(|(k, _)| (k.clone(), Value::None)).collect();
        screen::bind_to("the label", target, params, dummy).map_err(|e| EngineError::at(c.lines[i], e))?;
    }
    if !labels.contains_key("start") {
        return Err(EngineError::new("the entry point 'label start:' is missing"));
    }
    // A label that nobody jumps to or calls, and that is not reached by "falling", never runs.
    for (i, label) in script.labels.iter().enumerate() {
        let referenced = script.refs.iter().any(|(t, _)| *t == label.name);
        let falls_in = i > 0
            && !matches!(
                script.labels[i - 1].body.last().map(|n| &n.stmt),
                Some(Stmt::Jump { .. } | Stmt::JumpExpr(_) | Stmt::Return(_))
            );
        // With computed targets we cannot know which labels are used.
        let dynamic = c.instrs.iter().any(|i| matches!(i, Instr::JumpExpr(_) | Instr::CallExpr(_)));
        if label.name != "start" && !referenced && !falls_in && !dynamic {
            c.warnings.push(format!(
                "line {}: the label '{}' is never used (no jump or call reaches it)",
                label.line, label.name
            ));
        }
    }
    warnings.append(&mut c.warnings);
    warnings.sort_by_key(|w| {
        w.strip_prefix("line ").and_then(|r| r.split(':').next()).and_then(|n| n.parse::<usize>().ok()).unwrap_or(0)
    });
    let screens = script.screens.into_iter().map(|s| (s.name.clone(), s)).collect();
    let transforms = script.transforms.into_iter().map(|t| (t.name.clone(), t)).collect();
    Ok(Program {
        instrs: c.instrs,
        lines: c.lines,
        labels,
        menu_labels,
        inits: script.inits,
        screens,
        transforms,
        warnings,
    })
}
