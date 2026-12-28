//! `screen`: the game's own interface (scores, buttons, choice windows).
//!
//! [`ScreenDef`] is what the script declares; [`View`] is the same already evaluated with the
//! current variables, which is what a frontend draws.

use crate::error::{EngineError, Result};
use crate::expr::{Expr, Value};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    Vbox,
    Hbox,
    Frame,
    Text,
    Button,
    /// Empty space (`null height 20`).
    Null,
    /// `add "image"`.
    Image,
    /// Button made with images (`idle`, `hover`).
    ImageButton,
    /// `bar value x range 100`.
    Bar,
    /// `text what` / `text who` in `screen say`: the dialogue, with its format and letter by letter writing.
    What,
    Who,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Style {
    pub xalign: Option<f32>,
    pub yalign: Option<f32>,
    pub xpos: Option<f32>,
    pub ypos: Option<f32>,
    pub spacing: Option<f32>,
    pub size: Option<f32>,
    pub color: Option<String>,
    pub width: Option<f32>,
    pub height: Option<f32>,
    /// Background image of a `frame`.
    pub background: Option<String>,
    /// Images of an `imagebutton`.
    pub idle: Option<String>,
    pub hover: Option<String>,
}

#[derive(Debug, Clone)]
pub enum ActionDef {
    Jump(String),
    Return(Option<Expr>),
    SetVariable(String, Expr),
    ToggleVariable(String),
    Show(String, CallArgs),
    Hide(String),
    Start,
    ShowMenu(String),
    Quit,
    /// Chooses an option in `screen choice`.
    Choose(Expr),
}

// Nodes are created once when loading: the indirection of a `Box` is not worth it.
#[derive(Debug, Clone)]
#[allow(clippy::large_enum_variant)]
pub enum Node {
    Widget {
        kind: Kind,
        text: String,
        style: Style,
        actions: Vec<ActionDef>,
        /// `value` and `range` of a bar.
        bar: Option<(Expr, Expr)>,
        children: Vec<Node>,
        line: usize,
    },
    /// `for var in list:`
    For {
        var: String,
        list: Expr,
        body: Vec<Node>,
        line: usize,
    },
    /// `use screen(args)`; `block` is what appears where the other screen puts `transclude`.
    Use {
        name: String,
        args: CallArgs,
        block: Vec<Node>,
        line: usize,
    },
    Transclude,
    If {
        branches: Vec<(Expr, Vec<Node>)>,
        else_body: Vec<Node>,
        line: usize,
    },
}

#[derive(Debug, Clone)]
pub struct ScreenDef {
    pub name: String,
    /// `screen x(a, b=1)`: name and default value.
    pub params: Vec<Param>,
    /// Stops the game from advancing while it is visible.
    pub modal: bool,
    pub body: Vec<Node>,
    pub line: usize,
}

pub type Param = (String, Option<Expr>);

/// Arguments as written: (name if it goes as `name=value`, expression).
pub type CallArgs = Vec<(Option<String>, Expr)>;

/// Arguments already evaluated and given to their parameter. Default values are not included.
pub type Args = Vec<(String, Value)>;

/// Shares the arguments between the parameters, like Python: first by position, then by
/// name. Parameters without a default value are required.
pub(crate) fn bind(
    screen: &str,
    params: &[Param],
    values: Vec<(Option<String>, Value)>,
) -> std::result::Result<Args, String> {
    bind_to("the screen", screen, params, values)
}

/// Like [`bind`], for screens (`"the screen"`) or labels (`"the label"`).
pub(crate) fn bind_to(
    kind: &str,
    name_of: &str,
    params: &[Param],
    values: Vec<(Option<String>, Value)>,
) -> std::result::Result<Args, String> {
    let to = if kind == "the label" { "the label" } else { "the screen" };
    let mut out = Args::new();
    for (i, (key, value)) in values.into_iter().enumerate() {
        let name = match key {
            Some(k) if params.iter().any(|(p, _)| *p == k) => k,
            Some(k) => return Err(format!("{kind} '{name_of}' does not have the parameter '{k}'")),
            None => match params.get(i) {
                Some((p, _)) => p.clone(),
                None => return Err(format!("{kind} '{name_of}' accepts {} argument(s), no more", params.len())),
            },
        };
        if out.iter().any(|(n, _)| *n == name) {
            return Err(format!("the parameter '{name}' of '{name_of}' is given twice"));
        }
        out.push((name, value));
    }
    match params.iter().find(|(p, default)| default.is_none() && !out.iter().any(|(n, _)| n == p)) {
        Some((p, _)) => Err(format!("{to} '{name_of}' is missing the argument '{p}'")),
        None => Ok(out),
    }
}

/// Evaluates an argument. A text written as it is (`use box("Gold: [gold]")`) is interpolated, like
/// Ren'Py does; one that comes from a variable is not, so what a player writes is not evaluated.
pub(crate) fn argument_value(e: &Expr, vars: &HashMap<String, Value>, text: &Interpolate) -> Result<Value> {
    match e {
        // Not translated: the value is saved and compared; it is translated when shown (`[x!t]`).
        Expr::Lit(Value::Str(s)) => Value::Str(text(s, vars, false)?).checked(),
        _ => e.eval(vars),
    }
}

/// Action ready to run with [`crate::Engine::run_action`].
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Jump(String),
    Return(Value),
    SetVariable(String, Value),
    ToggleVariable(String),
    Show(String, Args),
    Hide(String),
    Start,
    ShowMenu(String),
    Quit,
    Choose(usize),
}

#[derive(Debug, Clone, PartialEq)]
pub struct View {
    /// Filled part of a bar (0 to 1).
    pub value: f32,
    pub kind: Kind,
    pub text: String,
    pub style: Style,
    pub actions: Vec<Action>,
    pub children: Vec<View>,
}

impl View {
    /// The buttons in order of appearance.
    pub fn buttons(&self) -> Vec<&View> {
        let mut out = Vec::new();
        if matches!(self.kind, Kind::Button | Kind::ImageButton) {
            out.push(self);
        }
        for c in &self.children {
            out.extend(c.buttons());
        }
        out
    }
}

/// Interpolates a text with the visible variables.
pub(crate) type Interpolate<'a> = dyn Fn(&str, &HashMap<String, Value>, bool) -> Result<String> + 'a;

/// Maximum elements in a screen (a `for` over a huge list would freeze it).
const MAX_VIEWS: usize = 2_000;

/// Maximum nested `use` (a screen that uses itself would never end).
const MAX_USE_DEPTH: usize = 16;

/// The block of a `use`, with the variables of who wrote it.
struct Block<'a> {
    nodes: &'a [Node],
    vars: HashMap<String, Value>,
    outer: Option<&'a Block<'a>>,
}

struct Builder<'a> {
    screens: &'a HashMap<String, ScreenDef>,
    text: &'a Interpolate<'a>,
    budget: usize,
    depth: usize,
}

/// Adds to `vars` the parameters of `screen`: the given arguments and, if missing, their
/// default values.
fn enter(screen: &ScreenDef, args: &Args, vars: &mut HashMap<String, Value>, text: &Interpolate) -> Result<()> {
    for (name, default) in &screen.params {
        let value = match (args.iter().find(|(n, _)| n == name), default) {
            (Some((_, v)), _) => v.clone(),
            (None, Some(e)) => argument_value(e, vars, text).map_err(|e| e.with_line(screen.line))?,
            (None, None) => {
                let msg = format!("the screen '{}' is missing the argument '{name}'", screen.name);
                return Err(EngineError::at(screen.line, msg));
            }
        };
        vars.insert(name.clone(), value);
    }
    Ok(())
}

/// The screen `screen` evaluated with `vars` and the given arguments.
pub(crate) fn evaluate<'a>(
    screens: &'a HashMap<String, ScreenDef>,
    screen: &ScreenDef,
    args: &Args,
    mut vars: HashMap<String, Value>,
    text: &'a Interpolate<'a>,
) -> Result<Vec<View>> {
    enter(screen, args, &mut vars, text)?;
    let mut builder = Builder { screens, text, budget: MAX_VIEWS, depth: 0 };
    builder.build(&screen.body, &mut vars, None)
}

impl Builder<'_> {
    fn spend(&mut self, line: usize) -> Result<()> {
        self.budget =
            self.budget.checked_sub(1).ok_or_else(|| EngineError::at(line, "the screen has too many elements"))?;
        Ok(())
    }

    /// Evaluates nodes. `vars` are the visible variables; `for` adds its own while it lasts.
    fn build(&mut self, nodes: &[Node], vars: &mut HashMap<String, Value>, block: Option<&Block>) -> Result<Vec<View>> {
        let mut out = Vec::new();
        for node in nodes {
            match node {
                Node::If { branches, else_body, line } => {
                    let mut chosen = else_body;
                    for (cond, body) in branches {
                        if cond.eval(vars).map_err(|e| e.with_line(*line))?.truthy() {
                            chosen = body;
                            break;
                        }
                    }
                    out.extend(self.build(chosen, vars, block)?);
                }
                Node::For { var, list, body, line } => {
                    let Value::List(items) = list.eval(vars).map_err(|e| e.with_line(*line))? else {
                        return Err(EngineError::at(*line, "'for' needs a list"));
                    };
                    let saved = (vars.get(var).cloned(), vars.get("_index").cloned());
                    for (i, item) in items.into_iter().enumerate() {
                        vars.insert(var.clone(), item);
                        vars.insert("_index".into(), Value::Int(i as i64));
                        out.extend(self.build(body, vars, block)?);
                    }
                    for (name, old) in [(var.as_str(), saved.0), ("_index", saved.1)] {
                        match old {
                            Some(v) => vars.insert(name.to_string(), v),
                            None => vars.remove(name),
                        };
                    }
                }
                Node::Transclude => {
                    if let Some(b) = block {
                        out.extend(self.build(b.nodes, &mut b.vars.clone(), b.outer)?);
                    }
                }
                Node::Use { name, args, block: inner, line } => {
                    self.spend(*line)?;
                    let screen = self
                        .screens
                        .get(name)
                        .ok_or_else(|| EngineError::at(*line, format!("the screen '{name}' does not exist")))?;
                    if self.depth >= MAX_USE_DEPTH {
                        return Err(EngineError::at(*line, "too many nested 'use': does a screen use itself?"));
                    }
                    let values = args
                        .iter()
                        .map(|(k, e)| {
                            let v = argument_value(e, vars, self.text).map_err(|err| err.with_line(*line))?;
                            Ok((k.clone(), v))
                        })
                        .collect::<Result<Vec<_>>>()?;
                    let bound = bind(name, &screen.params, values).map_err(|m| EngineError::at(*line, m))?;
                    let mut scope = vars.clone();
                    enter(screen, &bound, &mut scope, self.text)?;
                    let passed = Block { nodes: inner, vars: vars.clone(), outer: block };
                    self.depth += 1;
                    let views = self.build(&screen.body, &mut scope, Some(&passed));
                    self.depth -= 1;
                    out.extend(views?);
                }
                Node::Widget { kind, text: t, style, actions, bar, children, line } => {
                    self.spend(*line)?;
                    let eval = |e: &Expr| e.eval(vars).map_err(|err| err.with_line(*line));
                    let actions = actions
                        .iter()
                        .map(|a| {
                            Ok(match a {
                                ActionDef::Jump(l) => Action::Jump(l.clone()),
                                ActionDef::Return(None) => Action::Return(Value::None),
                                ActionDef::Return(Some(e)) => Action::Return(eval(e)?),
                                ActionDef::SetVariable(n, e) => Action::SetVariable(n.clone(), eval(e)?),
                                ActionDef::ToggleVariable(n) => Action::ToggleVariable(n.clone()),
                                ActionDef::Show(s, args) => {
                                    let values = args
                                        .iter()
                                        .map(|(k, e)| {
                                            let v = argument_value(e, vars, self.text)
                                                .map_err(|err| err.with_line(*line))?;
                                            Ok((k.clone(), v))
                                        })
                                        .collect::<Result<Vec<_>>>()?;
                                    let target = self.screens.get(s).map_or(&[][..], |d| &d.params);
                                    Action::Show(
                                        s.clone(),
                                        bind(s, target, values).map_err(|m| EngineError::at(*line, m))?,
                                    )
                                }
                                ActionDef::Hide(s) => Action::Hide(s.clone()),
                                ActionDef::Start => Action::Start,
                                ActionDef::ShowMenu(m) => Action::ShowMenu(m.clone()),
                                ActionDef::Quit => Action::Quit,
                                ActionDef::Choose(e) => match eval(e)? {
                                    Value::Int(i) if i >= 0 => Action::Choose(i as usize),
                                    _ => return Err(EngineError::at(*line, "Choose needs the number of the option")),
                                },
                            })
                        })
                        .collect::<Result<Vec<_>>>()?;
                    let value = match bar {
                        Some((value, range)) => {
                            let number = |e: &Expr| match eval(e)? {
                                Value::Int(n) => Ok(n as f64),
                                Value::Float(f) => Ok(f),
                                _ => Err(EngineError::at(*line, "'bar' needs numbers in value and range")),
                            };
                            let (v, r) = (number(value)?, number(range)?);
                            if r > 0.0 {
                                (v / r).clamp(0.0, 1.0) as f32
                            } else {
                                0.0
                            }
                        }
                        None => 0.0,
                    };
                    out.push(View {
                        value,
                        kind: *kind,
                        text: (self.text)(t, vars, true).map_err(|e| e.with_line(*line))?,
                        style: style.clone(),
                        actions,
                        children: self.build(children, vars, block)?,
                    });
                }
            }
        }
        Ok(out)
    }
}
