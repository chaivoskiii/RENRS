//! Syntax tree made by the parser.

use crate::atl::Transform;
use crate::expr::Expr;
use crate::screen::{CallArgs, Param, ScreenDef};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssignOp {
    Set,
    Add,
    Sub,
    Mul,
    /// Changes part of a list or dictionary that already exists (`x.append(v)`, `x[k] = v`).
    Update,
    Div,
    FloorDiv,
    Mod,
}

/// A statement with its line number (for runtime error messages).
#[derive(Debug, Clone)]
pub struct Node {
    pub line: usize,
    pub stmt: Stmt,
}

#[derive(Debug, Clone)]
pub struct MenuChoice {
    pub text: String,
    pub cond: Option<Expr>,
    pub body: Vec<Node>,
}

#[derive(Debug, Clone)]
pub enum Stmt {
    /// `e "Hello"` (with character) or `"Hello"` (narrator). A literal name (`"Vera" "Hello"`)
    /// is saved with a quote in front, which no identifier can have.
    /// `attrs` are the expressions of `e happy "Hello"`.
    Say {
        who: Option<String>,
        attrs: Vec<String>,
        text: String,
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
    /// `with dissolve` alone: applies to the last scene/image shown.
    With {
        transition: String,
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
    /// `pause` (waits for click) or `pause 1.5` (seconds).
    Pause {
        seconds: Option<f64>,
    },
    /// `$ x = expr`, `$ x += expr`, ...
    Assign {
        name: String,
        op: AssignOp,
        expr: Expr,
    },
    /// `$ x = renpy.input("…")`: asks the player for a text.
    Input {
        name: String,
        prompt: String,
        default: String,
        length: usize,
    },
    Jump {
        target: String,
    },
    /// `jump expression x`: the target is calculated when running.
    JumpExpr(Expr),
    CallExpr {
        target: Expr,
        args: CallArgs,
    },
    NvlClear,
    Call {
        target: String,
        args: CallArgs,
    },
    Return(Option<Expr>),
    Pass,
    ShowScreen {
        name: String,
        args: CallArgs,
    },
    HideScreen {
        name: String,
    },
    /// `call screen x`: waits until a button does `Return` or `Jump`.
    CallScreen {
        name: String,
        args: CallArgs,
    },
    If {
        branches: Vec<(Expr, Vec<Node>)>,
        else_body: Option<Vec<Node>>,
    },
    While {
        cond: Expr,
        body: Vec<Node>,
    },
    For {
        var: String,
        iter: Expr,
        body: Vec<Node>,
    },
    Menu {
        name: Option<String>,
        prompt: Option<(Option<String>, String)>,
        choices: Vec<MenuChoice>,
    },
}

/// Top level declarations that run at the start.
#[derive(Debug, Clone)]
pub enum InitDecl {
    Character {
        var: String,
        name: String,
        color: Option<String>,
        what_color: Option<String>,
        /// Image tag that `e happy "…"` changes.
        image: Option<String>,
        /// `kind=nvl`: its text piles up on the full screen.
        nvl: bool,
    },
    /// `define` or `default` (`is_default`): all `define` run first, like in Ren'Py.
    Var { name: String, expr: Expr, is_default: bool },
    /// `image eileen happy = "eileen_happy.png"` (or a color `"#202040"`).
    Image { name: String, source: String },
}

#[derive(Debug, Clone)]
pub struct Label {
    pub name: String,
    /// The ones of `label name(a, b=1):`.
    pub params: Vec<Param>,
    pub body: Vec<Node>,
    pub line: usize,
}

#[derive(Debug, Clone, Default)]
pub struct Script {
    pub inits: Vec<InitDecl>,
    pub labels: Vec<Label>,
    pub screens: Vec<ScreenDef>,
    pub transforms: Vec<Transform>,
    /// Targets of jump/call with their line, to check them when compiling.
    pub refs: Vec<(String, usize)>,
}
