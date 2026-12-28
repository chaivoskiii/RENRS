//! Virtual machine: runs the program and sends [`Event`]s for the frontend to show.
//!
//! Typical use:
//! ```no_run
//! # use renrs::{Engine, Event};
//! let mut engine = Engine::from_source("label start:\n    \"Hola\"\n").unwrap();
//! loop {
//!     match engine.next_event().unwrap() {
//!         Event::Say(d) => println!("{}", d.text),
//!         Event::Menu { options, .. } => { /* show options */ engine.choose(0).unwrap(); }
//!         Event::End => break,
//!         _ => {}
//!     }
//! }
//! ```

use crate::ast::{AssignOp, InitDecl, Node, Script, Stmt};
use crate::atl::Transform;
use crate::compile::{compile, Instr, Program};
use crate::error::{EngineError, Result};
use crate::expr::{binary, parse_expr, split_flags, split_interp, with_rng, BinOp, Expr, Piece, Value};
use crate::parser::{parse_script, parse_script_at};
use crate::project::Source;
use crate::save::{self, locate, resolve, resolve_near, Snapshot};
use crate::screen::{self, Action, Args, CallArgs, Kind, Style, View};
use std::collections::HashMap;
use std::path::Path;

/// Maximum instructions in a row without an event (finds endless loops).
const MAX_STEPS: usize = 1_000_000;

/// Maximum depth of nested `call` (finds endless recursion).
const MAX_CALL_DEPTH: usize = 1_000;

#[derive(Debug, Clone, PartialEq)]
pub struct Dialogue {
    /// Name to show (`None` = narrator).
    pub who: Option<String>,
    /// Color of the character name, e.g. `#c8ffc8`.
    pub color: Option<String>,
    /// Color of the dialogue text (`what_color`), if the character defines it.
    pub text_color: Option<String>,
    /// Text with the `[x]` variables already replaced.
    pub text: String,
    /// The character is `kind=nvl`.
    pub nvl: bool,
    /// Identifies the script line (the same in any language): to know if it was read.
    pub id: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Say(Dialogue),
    /// The frontend must call [`Engine::choose`] with the index of `options`.
    Menu {
        prompt: Option<Dialogue>,
        options: Vec<String>,
    },
    /// New expression for `tag`; only applied if it is already on screen.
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
    /// `None` = wait for the player to click.
    Pause {
        seconds: Option<f64>,
    },
    /// `nvl clear`.
    NvlClear,
    /// `args`: the arguments of `show screen x(…)`, for [`Engine::screen_view_with`].
    ShowScreen {
        name: String,
        args: Args,
    },
    HideScreen {
        name: String,
    },
    /// The frontend must run a `Return` or `Jump` with [`Engine::run_action`].
    CallScreen {
        name: String,
        args: Args,
    },
    /// `renpy.input`: the frontend must call [`Engine::answer`] with what the player writes.
    Input {
        prompt: String,
        default: String,
        length: usize,
    },
    End,
}

#[derive(Debug, Clone)]
struct Character {
    name: String,
    color: Option<String>,
    what_color: Option<String>,
    nvl: bool,
}

pub struct Engine {
    /// File names if the game has several (if not, empty).
    files: Vec<String>,
    program: Program,
    characters: HashMap<String, Character>,
    images: HashMap<String, String>,
    vars: HashMap<String, Value>,
    pc: usize,
    call_stack: Vec<usize>,
    pending_menu: Option<Vec<usize>>,
    /// A `call screen` is waiting for an answer.
    pending_screen: bool,
    /// A `renpy.input` is waiting: variable, default value and maximum length.
    pending_input: Option<(String, String, usize)>,
    /// Some `persistent.x` changed since the last time they were saved.
    persistent_changed: bool,
    finished: bool,
    /// Initial values of `define`/`default`.
    initial: HashMap<String, Value>,
    /// Instruction of the last dialogue, menu or pause sent.
    interaction: Option<usize>,
    /// `renpy.random` seed of this game.
    seed: u64,
    /// If the last interaction is a menu, the random state as it was before showing it.
    menu_rng: Option<i64>,
    /// Arguments already evaluated, from `call` to the label parameters. They last no longer.
    pending_args: Option<Vec<(Option<String>, Value)>>,
    translations: HashMap<String, String>,
}

fn new_seed() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64)
}

/// Each file of a project has its own range of line numbers.
const FILE_STRIDE: usize = 1_000_000;

/// `persistent.*` variables do not belong to one save, but to the player.
fn is_persistent(name: &str) -> bool {
    name.starts_with("persistent.")
}

/// Turns the global line number into "file, line".
fn localize(files: &[String], mut e: EngineError) -> EngineError {
    if let Some(line) = e.line {
        if let Some(name) = files.get(line / FILE_STRIDE) {
            e.msg = format!("{name}, line {}: {}", line % FILE_STRIDE, e.msg);
            e.line = None;
        }
    }
    e
}

fn localize_warning(files: &[String], w: &str) -> String {
    let parsed = w.strip_prefix("line ").and_then(|r| r.split_once(':'));
    match parsed.and_then(|(n, rest)| Some((n.parse::<usize>().ok()?, rest))) {
        Some((n, rest)) => match files.get(n / FILE_STRIDE) {
            Some(name) => format!("{name}, line {}:{rest}", n % FILE_STRIDE),
            None => w.to_string(),
        },
        None => w.to_string(),
    }
}

/// Images with a fixed name used by a screen (those with `[variable]` cannot be checked).
fn screen_images(nodes: &[screen::Node], out: &mut Vec<(String, usize)>) {
    for node in nodes {
        match node {
            screen::Node::Widget { kind, text, style, children, line, .. } => {
                let added = (*kind == Kind::Image).then_some(text);
                let specs = [added, style.background.as_ref(), style.idle.as_ref(), style.hover.as_ref()];
                out.extend(specs.into_iter().flatten().filter(|s| !s.contains('[')).map(|s| (s.clone(), *line)));
                screen_images(children, out);
            }
            screen::Node::If { branches, else_body, .. } => {
                branches.iter().for_each(|(_, b)| screen_images(b, out));
                screen_images(else_body, out);
            }
            screen::Node::For { body, .. } | screen::Node::Use { block: body, .. } => screen_images(body, out),
            screen::Node::Transclude => {}
        }
    }
}

impl Engine {
    /// Parses, compiles and prepares a script ready to run from `label start`.
    /// Joins several files into one game. Errors and warnings give file and line.
    /// The end of each file works as `return` (it does not go on to the next).
    pub fn from_sources(sources: &[Source]) -> Result<Engine> {
        let files: Vec<String> = sources.iter().map(|s| s.name.clone()).collect();
        let mut all = Script::default();
        for (i, source) in sources.iter().enumerate() {
            let mut s = parse_script_at(&source.text, i * FILE_STRIDE).map_err(|e| localize(&files, e))?;
            if let Some(label) = s.labels.last_mut().filter(|_| sources.len() > 1) {
                let line = label.body.last().map_or(label.line, |n| n.line);
                label.body.push(Node { line, stmt: Stmt::Return(None) });
            }
            all.inits.append(&mut s.inits);
            all.labels.append(&mut s.labels);
            all.screens.append(&mut s.screens);
            all.transforms.append(&mut s.transforms);
            all.refs.append(&mut s.refs);
        }
        let mut program = compile(all).map_err(|e| localize(&files, e))?;
        for w in &mut program.warnings {
            *w = localize_warning(&files, w);
        }
        let mut engine = Engine::new(program).map_err(|e| localize(&files, e))?;
        engine.files = files;
        Ok(engine)
    }

    /// Images and audio that the script asks for and are not in `game`. Checks `image`, `scene`, `show`
    /// and `play` (not the images used by screens).
    pub fn missing_assets(&self, game: &Path) -> Vec<String> {
        const EXTS: [&str; 4] = ["png", "jpg", "jpeg", "webp"];
        let images = game.join("images");
        let names: Vec<String> = std::fs::read_dir(&images)
            .map(|d| d.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect())
            .unwrap_or_default();
        let declared: HashMap<&str, &str> = self
            .program
            .inits
            .iter()
            .filter_map(|i| match i {
                InitDecl::Image { name, source } => Some((name.as_str(), source.as_str())),
                _ => None,
            })
            .collect();
        let has_image = |key: &str| {
            key == "black"
                || declared.contains_key(key)
                || [key.to_string(), key.replace(' ', "_"), key.replace(' ', "-")]
                    .iter()
                    .any(|v| EXTS.iter().any(|x| images.join(format!("{v}.{x}")).is_file()))
        };
        let mut out: Vec<String> = Vec::new();
        let mut add = |msg: String| {
            if !out.contains(&msg) {
                out.push(msg);
            }
        };
        for (name, source) in &declared {
            if !source.starts_with('#') && !game.join(source).is_file() && !images.join(source).is_file() {
                add(format!("the image '{name}' points to '{source}', which does not exist"));
            }
        }
        for (at, instr) in self.program.instrs.iter().enumerate() {
            let missing = match instr {
                Instr::Scene { image, .. } => (!has_image(image)).then(|| format!("the image '{image}' is missing")),
                // `show e` without attributes keeps the current image: it is enough that one of `e` exists.
                Instr::Show { tag, attrs, .. } if attrs.is_empty() => {
                    let of_tag =
                        |n: &str| n.strip_prefix(tag.as_str()).is_some_and(|r| r.starts_with([' ', '_', '-', '.']));
                    let found = has_image(tag) || declared.keys().any(|n| of_tag(n)) || names.iter().any(|n| of_tag(n));
                    (!found).then(|| format!("the image '{tag}' is missing"))
                }
                Instr::Show { tag, attrs, .. } | Instr::Expression { tag, attrs } => {
                    let key = format!("{tag} {}", attrs.join(" "));
                    (!has_image(&key)).then(|| format!("the image '{key}' is missing"))
                }
                Instr::Play { file, .. } => {
                    (!game.join(file).is_file()).then(|| format!("the audio '{file}' is missing"))
                }
                _ => None,
            };
            if let Some(msg) = missing {
                let line = self.program.lines.get(at).copied().unwrap_or(0);
                add(localize_warning(&self.files, &format!("line {line}: {msg}")));
            }
        }
        for screen in self.program.screens.values() {
            let mut specs = Vec::new();
            screen_images(&screen.body, &mut specs);
            for (spec, line) in specs {
                let found = if spec.contains(['.', '/']) {
                    game.join(&spec).is_file() || images.join(&spec).is_file()
                } else {
                    has_image(&spec)
                };
                if !found {
                    add(localize_warning(&self.files, &format!("line {line}: the image '{spec}' is missing")));
                }
            }
        }
        out.sort();
        out
    }

    /// Values of `define`/`default` at the start, without what the game changed.
    pub fn initial_vars(&self) -> &HashMap<String, Value> {
        &self.initial
    }

    pub fn from_source(src: &str) -> Result<Engine> {
        let script = parse_script(src)?;
        let program = compile(script)?;
        Engine::new(program)
    }

    pub fn new(program: Program) -> Result<Engine> {
        let mut characters = HashMap::new();
        let mut images = HashMap::new();
        let mut vars = HashMap::new();
        // First the `define` and then the `default`, in any file they are.
        let mut inits: Vec<&InitDecl> = program.inits.iter().collect();
        inits.sort_by_key(|i| matches!(i, InitDecl::Var { is_default: true, .. }));
        for init in inits {
            match init {
                InitDecl::Character { var, name, color, what_color, nvl, .. } => {
                    characters.insert(
                        var.clone(),
                        Character {
                            name: name.clone(),
                            color: color.clone(),
                            what_color: what_color.clone(),
                            nvl: *nvl,
                        },
                    );
                }
                InitDecl::Image { name, source } => {
                    images.insert(name.clone(), source.clone());
                }
                InitDecl::Var { name, expr, .. } => {
                    let v = expr
                        .eval(&vars)
                        .map_err(|e| EngineError::new(format!("when initializing '{name}': {}", e.msg)))?;
                    vars.insert(name.clone(), v);
                }
            }
        }
        vars.insert("_return".to_string(), Value::None);
        // Like in Ren'Py, a `persistent.x` without `default` is `None` until something is assigned.
        for instr in &program.instrs {
            if let Instr::Assign { name, .. } | Instr::Input { name, .. } = instr {
                if is_persistent(name) {
                    vars.entry(name.clone()).or_insert(Value::None);
                }
            }
        }
        let pc = *program.labels.get("start").ok_or_else(|| EngineError::new("'label start:' is missing"))?;
        Ok(Engine {
            files: Vec::new(),
            program,
            characters,
            images,
            initial: vars.clone(),
            interaction: None,
            seed: new_seed(),
            menu_rng: None,
            pending_args: None,
            translations: HashMap::new(),
            vars,
            pc,
            call_stack: Vec::new(),
            pending_menu: None,
            pending_screen: false,
            pending_input: None,
            persistent_changed: false,
            finished: false,
        })
    }

    /// Images declared with `image name = "file"` (name → file or color).
    pub fn images(&self) -> &HashMap<String, String> {
        &self.images
    }

    /// Warnings found when loading the script (with line number); you can still play.
    pub fn warnings(&self) -> &[String] {
        &self.program.warnings
    }

    /// Current value of a game variable.
    pub fn var(&self, name: &str) -> Option<&Value> {
        self.vars.get(name)
    }

    fn label_pc(&self, name: &str) -> Result<usize> {
        self.program
            .labels
            .get(name)
            .or_else(|| self.program.menu_labels.get(name))
            .copied()
            .ok_or_else(|| EngineError::new(format!("the label '{name}' does not exist")))
    }

    /// Before a `call`: puts aside the variables of running `for` loops, so the call
    /// (which can be recursive) does not overwrite them. Saved in one more variable with the game.
    fn push_loops(&mut self) {
        let key = format!("@@frame{}", self.call_stack.len());
        self.vars.remove(&key);
        let loops: Vec<(Value, Value)> = self
            .vars
            .iter()
            .filter(|(k, _)| k.starts_with('@') && !k.starts_with("@@"))
            .map(|(k, v)| (Value::Str(k.clone()), v.clone()))
            .collect();
        if loops.iter().any(|(_, v)| matches!(v, Value::List(_))) {
            self.vars.insert(key, Value::Dict(loops));
        }
    }

    /// When a `call` returns: recovers what [`Engine::push_loops`] put aside.
    fn pop_loops(&mut self) {
        if let Some(Value::Dict(loops)) = self.vars.remove(&format!("@@frame{}", self.call_stack.len())) {
            for (k, v) in loops {
                if let Value::Str(k) = k {
                    self.vars.insert(k, v);
                }
            }
        }
    }

    /// Replaces `[expr]` with its value (`[[` gives a literal `[`).
    fn interpolate(&self, text: &str) -> Result<String> {
        self.interpolate_with(text, &self.vars)
    }

    /// The text to show, in the chosen language. A translation that fails does not stop
    /// the game: the original is shown.
    fn interpolate_with(&self, text: &str, vars: &HashMap<String, Value>) -> Result<String> {
        let translated = self.translated(text);
        if translated != text {
            if let Ok(out) = self.fill(translated, vars) {
                return Ok(out);
            }
        }
        self.fill(text, vars)
    }

    /// Replaces the `[expressions]`, without translating the template.
    fn fill(&self, text: &str, vars: &HashMap<String, Value>) -> Result<String> {
        if !text.contains('[') {
            return Ok(text.to_string());
        }
        let mut out = String::new();
        for piece in split_interp(text)? {
            match piece {
                Piece::Lit(l) => out.push_str(&l),
                Piece::Expr(inner) => {
                    let (code, flags) = split_flags(&inner);
                    let value = parse_expr(code)
                        .and_then(|e| e.eval(vars))
                        .map_err(|e| EngineError::new(format!("in the interpolation [{inner}]: {}", e.msg)))?;
                    let mut shown = value.to_string();
                    // The braces of a dictionary are not text tags.
                    if matches!(value, Value::List(_) | Value::Dict(_)) {
                        shown = shown.replace('{', "{{");
                    }
                    if flags.contains('t') {
                        shown = self.translated(&shown).to_string();
                    }
                    if flags.contains('u') {
                        shown = shown.to_uppercase();
                    }
                    if flags.contains('l') {
                        shown = shown.to_lowercase();
                    }
                    if flags.contains('c') {
                        let mut chars = shown.chars();
                        let first: String = chars.next().into_iter().flat_map(char::to_uppercase).collect();
                        shown = first + chars.as_str();
                    }
                    if flags.contains('q') && !matches!(value, Value::List(_) | Value::Dict(_)) {
                        shown = shown.replace('{', "{{");
                    }
                    out.push_str(&shown);
                }
            }
        }
        Ok(out)
    }

    fn dialogue(&self, who: Option<&str>, text: &str) -> Result<Dialogue> {
        let (name, color, text_color) = match who {
            Some(w) => match self.characters.get(w) {
                Some(c) => {
                    let name = if c.name.is_empty() { None } else { Some(self.interpolate(&c.name)?) };
                    (name, c.color.clone(), c.what_color.clone())
                }
                None => match w.strip_prefix('"') {
                    Some(literal) => (Some(self.interpolate(literal)?), None, None),
                    None => (Some(w.to_string()), None, None),
                },
            },
            None => match self.characters.get("narrator") {
                Some(c) => (None, c.color.clone(), c.what_color.clone()),
                None => (None, None, None),
            },
        };
        let nvl = self.characters.get(who.unwrap_or("narrator")).is_some_and(|c| c.nvl);
        let id = save::fnv(&format!("{who:?} {text}"));
        Ok(Dialogue { who: name, color, text_color, text: self.interpolate(text)?, nvl, id })
    }

    fn finish(&mut self) -> Event {
        self.finished = true;
        Event::End
    }

    /// Moves to the next visible event.
    pub fn next_event(&mut self) -> Result<Event> {
        self.next_event_inner().map_err(|e| localize(&self.files, e))
    }

    fn next_event_inner(&mut self) -> Result<Event> {
        if self.finished {
            return Ok(Event::End);
        }
        if self.pending_menu.is_some() {
            return Err(EngineError::new("a menu is waiting: call choose() before you continue"));
        }
        if self.pending_screen {
            return Err(EngineError::new("a 'call screen' is waiting: run a Return or a Jump"));
        }
        if self.pending_input.is_some() {
            return Err(EngineError::new("a 'renpy.input' is waiting: call answer()"));
        }
        for _ in 0..MAX_STEPS {
            let at = self.pc;
            let instr = match self.program.instrs.get(at) {
                Some(i) => i.clone(),
                None => return Ok(self.finish()),
            };
            self.pc += 1;
            let line = self.program.lines.get(at).copied();
            let result = self.exec(instr).map_err(|e| match line {
                Some(l) if l > 0 => e.with_line(l),
                _ => e,
            })?;
            if let Some(ev) = result {
                if matches!(
                    ev,
                    Event::Say(_)
                        | Event::Menu { .. }
                        | Event::Pause { .. }
                        | Event::CallScreen { .. }
                        | Event::Input { .. }
                ) {
                    self.interaction = Some(at);
                    if !matches!(ev, Event::Menu { .. }) {
                        self.menu_rng = None;
                    }
                }
                return Ok(ev);
            }
        }
        Err(EngineError::new(
            "too many instructions in a row without showing anything: is there an endless 'jump' or 'while' loop?",
        ))
    }

    /// Evaluates with `renpy.random` available. The random state is one more variable, so
    /// loading or rolling back repeats the same results.
    fn eval(&mut self, expr: &Expr) -> Result<Value> {
        let state = match self.vars.get("_rng") {
            Some(Value::Int(n)) => *n as u64,
            _ => self.seed,
        };
        let (value, end) = with_rng(state, || expr.eval(&self.vars));
        if end != state {
            self.vars.insert("_rng".to_string(), Value::Int(end as i64));
        }
        value
    }

    /// Runs one instruction. Returns `Some(event)` if there is something to show.
    fn exec(&mut self, instr: Instr) -> Result<Option<Event>> {
        match instr {
            Instr::Say { who, text } => return Ok(Some(Event::Say(self.dialogue(who.as_deref(), &text)?))),
            Instr::Expression { tag, attrs } => return Ok(Some(Event::Expression { tag, attrs })),
            Instr::Scene { image, transition } => return Ok(Some(Event::Scene { image, transition })),
            Instr::Show { tag, attrs, at, zorder, transition } => {
                return Ok(Some(Event::Show { tag, attrs, at, zorder, transition }))
            }
            Instr::Hide { tag, transition } => return Ok(Some(Event::Hide { tag, transition })),
            Instr::Play { channel, file, fadein, looping } => {
                return Ok(Some(Event::Play { channel, file, fadein, looping }))
            }
            Instr::Stop { channel, fadeout } => return Ok(Some(Event::Stop { channel, fadeout })),
            Instr::Pause { seconds } => return Ok(Some(Event::Pause { seconds })),
            Instr::Assign { name, op, expr } => {
                let v = self.eval(&expr)?;
                let new = if matches!(op, AssignOp::Set | AssignOp::Update) {
                    v
                } else {
                    let cur = self
                        .vars
                        .get(&name)
                        .cloned()
                        .ok_or_else(|| EngineError::new(format!("variable not defined: '{name}'")))?;
                    let bin = match op {
                        AssignOp::Add => BinOp::Add,
                        AssignOp::Sub => BinOp::Sub,
                        AssignOp::Div => BinOp::TrueDiv,
                        AssignOp::FloorDiv => BinOp::FloorDiv,
                        AssignOp::Mod => BinOp::Mod,
                        _ => BinOp::Mul,
                    };
                    binary(bin, cur, v)?
                };
                self.set_var(name, new);
            }
            Instr::Input { name, prompt, default, length } => {
                let prompt = self.interpolate(&prompt)?;
                let default = self.fill(&default, &self.vars)?;
                self.pending_input = Some((name, default.clone(), length));
                return Ok(Some(Event::Input { prompt, default, length }));
            }
            Instr::ShowScreen(name, args) => {
                let args = self.screen_args(&name, &args)?;
                return Ok(Some(Event::ShowScreen { name, args }));
            }
            Instr::HideScreen(name) => return Ok(Some(Event::HideScreen { name })),
            Instr::CallScreen(name, args) => {
                let args = self.screen_args(&name, &args)?;
                self.pending_screen = true;
                return Ok(Some(Event::CallScreen { name, args }));
            }
            Instr::Jump(label) => self.pc = self.label_pc(&label)?,
            Instr::JumpExpr(e) => {
                let label = self.label_from(&e)?;
                self.pc = self.label_pc(&label)?;
            }
            Instr::CallExpr(e) => {
                let label = self.label_from(&e)?;
                // Without parameters nobody would take the arguments: they would stay for another label.
                let start = self.label_pc(&label)?;
                if !matches!(self.program.instrs.get(start), Some(Instr::Params { .. })) {
                    if let Some(values) = self.pending_args.take() {
                        screen::bind_to("the label", &label, &[], values).map_err(EngineError::new)?;
                    }
                }
                return self.exec(Instr::Call(label));
            }
            Instr::NvlClear => return Ok(Some(Event::NvlClear)),
            Instr::Args(args) => {
                let values =
                    args.iter().map(|(k, e)| Ok((k.clone(), self.argument(e)?))).collect::<Result<Vec<_>>>()?;
                self.pending_args = Some(values);
            }
            Instr::Params { label, params } => self.bind_params(&label, &params)?,
            Instr::Call(label) => {
                let target = self.label_pc(&label)?;
                if self.call_stack.len() >= MAX_CALL_DEPTH {
                    return Err(EngineError::new(format!(
                        "too many nested 'call' ({MAX_CALL_DEPTH}) when calling '{label}': endless recursion? (use 'return' or 'jump')"
                    )));
                }
                self.push_loops();
                self.call_stack.push(self.pc);
                self.pc = target;
            }
            Instr::Return(value) => {
                let value = match value {
                    Some(e) => self.eval(&e)?,
                    None => Value::None,
                };
                self.vars.insert("_return".to_string(), value);
                self.restore_params();
                match self.call_stack.pop() {
                    Some(p) => {
                        self.pc = p;
                        self.pop_loops();
                    }
                    None => return Ok(Some(self.finish())),
                }
            }
            Instr::JumpIfFalse { cond, target } => {
                if !self.eval(&cond)?.truthy() {
                    self.pc = target;
                }
            }
            Instr::Goto(t) => self.pc = t,
            Instr::Menu { prompt, choices, end } => {
                // Random state before the conditions: when loading, the same options must come out.
                let rng = match self.vars.get("_rng") {
                    Some(Value::Int(n)) => *n,
                    _ => self.seed as i64,
                };
                self.menu_rng = Some(rng);
                let mut targets = Vec::new();
                let mut options = Vec::new();
                for c in &choices {
                    let visible = match &c.cond {
                        Some(e) => self.eval(e)?.truthy(),
                        None => true,
                    };
                    if visible {
                        options.push(self.interpolate(&c.text)?);
                        targets.push(c.target);
                    }
                }
                if options.is_empty() {
                    // Like in Ren'Py, a menu with no visible options is skipped.
                    self.pc = end;
                    return Ok(None);
                }
                let prompt = match prompt {
                    Some((who, text)) => Some(self.dialogue(who.as_deref(), &text)?),
                    None => None,
                };
                self.pending_menu = Some(targets);
                return Ok(Some(Event::Menu { prompt, options }));
            }
        }
        Ok(None)
    }

    fn label_from(&mut self, e: &Expr) -> Result<String> {
        match self.eval(e)? {
            Value::Str(s) => Ok(s),
            other => Err(EngineError::new(format!("the label name must be a text, not '{other}'"))),
        }
    }

    /// Original texts → translated (empty = script language). Does not affect saves.
    pub fn set_translations(&mut self, table: HashMap<String, String>) {
        self.translations = table;
    }

    fn translated<'a>(&'a self, text: &'a str) -> &'a str {
        self.translations.get(text).filter(|t| !t.is_empty()).map_or(text, String::as_str)
    }

    /// All that can be translated in the script (dialogues, options, questions and names), no repeats.
    pub fn translatable_texts(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let mut add = |t: &str| {
            if !t.is_empty() && !out.iter().any(|x| x == t) {
                out.push(t.to_string());
            }
        };
        for i in &self.program.inits {
            if let InitDecl::Character { name, .. } = i {
                add(name);
            }
        }
        for i in &self.program.instrs {
            match i {
                Instr::Say { text, .. } => add(text),
                Instr::Input { prompt, .. } => add(prompt),
                Instr::Menu { prompt, choices, .. } => {
                    prompt.iter().for_each(|p| add(&p.1));
                    choices.iter().for_each(|c| add(&c.text));
                }
                _ => {}
            }
        }
        out
    }

    /// An argument or default value of a label; a text written as it is gets interpolated.
    fn argument(&mut self, e: &Expr) -> Result<Value> {
        match e {
            Expr::Lit(Value::Str(s)) => Value::Str(self.fill(s, &self.vars)?).checked(),
            _ => self.eval(e),
        }
    }

    /// Gives values to the parameters of a label. Like in Ren'Py, they last until `return`: what
    /// was in those variables before is put aside in `@@args<level>` and saved with the game.
    fn bind_params(&mut self, label: &str, params: &[screen::Param]) -> Result<()> {
        let mut values = self.pending_args.take().unwrap_or_default();
        let given = screen::bind_to("the label", label, params, values.clone()).map_err(EngineError::new)?;
        for (name, default) in params {
            if let Some(e) = default.as_ref().filter(|_| !given.iter().any(|(n, _)| n == name)) {
                values.push((Some(name.clone()), self.argument(e)?));
            }
        }
        let bound = screen::bind_to("the label", label, params, values).map_err(EngineError::new)?;
        let key = format!("@@args{}", self.call_stack.len());
        let mut saved = match self.vars.remove(&key) {
            Some(Value::Dict(d)) => d,
            _ => Vec::new(),
        };
        for (name, value) in bound {
            let id = Value::Str(name.clone());
            // Empty list = the variable did not exist. If it was already put aside, the first one counts.
            if !saved.iter().any(|(k, _)| *k == id) {
                saved.push((id, Value::List(self.vars.get(&name).cloned().into_iter().collect())));
            }
            self.vars.insert(name, value);
        }
        self.vars.insert(key, Value::Dict(saved));
        Ok(())
    }

    /// Before a `return`: leaves the parameter variables as they were.
    fn restore_params(&mut self) {
        let Some(Value::Dict(saved)) = self.vars.remove(&format!("@@args{}", self.call_stack.len())) else {
            return;
        };
        for (name, old) in saved {
            let (Value::Str(name), Value::List(old)) = (name, old) else { continue };
            match old.into_iter().next() {
                Some(v) => self.vars.insert(name, v),
                None => self.vars.remove(&name),
            };
        }
    }

    /// Evaluates the arguments of `show screen` / `call screen`. Without `renpy.random`: when loading they
    /// are evaluated again and must give the same.
    fn screen_args(&self, name: &str, args: &CallArgs) -> Result<Args> {
        let values = args
            .iter()
            .map(|(k, e)| {
                let text = |s: &str, vars: &HashMap<String, Value>, _: bool| self.fill(s, vars);
                Ok((k.clone(), screen::argument_value(e, &self.vars, &text)?))
            })
            .collect::<Result<Vec<_>>>()?;
        let params = self.program.screens.get(name).map_or(&[][..], |s| &s.params);
        screen::bind(name, params, values).map_err(EngineError::new)
    }

    /// The screen `name` evaluated with the current variables.
    pub fn screen_view(&self, name: &str) -> Result<View> {
        self.screen_view_with(name, &Args::new())
    }

    /// Like [`Engine::screen_view`], with the arguments it was shown with.
    pub fn screen_view_with(&self, name: &str, args: &Args) -> Result<View> {
        self.screen_view_inner(name, args, HashMap::new()).map_err(|e| localize(&self.files, e))
    }

    /// The project's `choice` screen with the menu options in `items`.
    pub fn choice_view(&self, options: &[String]) -> Result<View> {
        let items = options.iter().cloned().map(Value::Str).collect();
        self.screen_view_inner("choice", &Args::new(), HashMap::from([("items".to_string(), Value::List(items))]))
            .map_err(|e| localize(&self.files, e))
    }

    fn screen_view_inner(&self, name: &str, args: &Args, extra: HashMap<String, Value>) -> Result<View> {
        let def = self
            .program
            .screens
            .get(name)
            .ok_or_else(|| EngineError::new(format!("the screen '{name}' does not exist")))?;
        let mut vars = self.vars.clone();
        vars.extend(extra);
        let children = screen::evaluate(&self.program.screens, def, args, vars, &|t, scope, translate| {
            if translate {
                self.interpolate_with(t, scope)
            } else {
                self.fill(t, scope)
            }
        })?;
        Ok(View {
            value: 0.0,
            kind: Kind::Frame,
            text: String::new(),
            style: Style::default(),
            actions: Vec::new(),
            children,
        })
    }

    pub fn has_screen(&self, name: &str) -> bool {
        self.program.screens.contains_key(name)
    }

    pub fn screen_is_modal(&self, name: &str) -> bool {
        self.program.screens.get(name).is_some_and(|s| s.modal)
    }

    /// The `transform` declared with that name.
    pub fn transform(&self, name: &str) -> Option<&Transform> {
        self.program.transforms.get(name)
    }

    /// Runs the action of a button. `Show`/`Hide` belong to the frontend (nothing here).
    /// `Return` only works if a `call screen` is waiting; `Jump` always jumps.
    pub fn run_action(&mut self, action: &Action) -> Result<()> {
        self.run_action_inner(action).map_err(|e| localize(&self.files, e))
    }

    fn run_action_inner(&mut self, action: &Action) -> Result<()> {
        match action {
            // The application menus and the choice are handled by the frontend.
            Action::Start | Action::ShowMenu(_) | Action::Quit | Action::Choose(_) => {}
            Action::SetVariable(name, v) => self.set_var(name.clone(), v.clone()),
            Action::ToggleVariable(name) => {
                let on = self.vars.get(name).is_some_and(Value::truthy);
                self.set_var(name.clone(), Value::Bool(!on));
            }
            Action::Return(v) => {
                if self.pending_screen {
                    self.vars.insert("_return".to_string(), v.clone());
                    self.pending_screen = false;
                }
            }
            Action::Jump(label) => {
                self.pc = self.label_pc(label)?;
                self.pending_menu = None;
                self.pending_screen = false;
                self.pending_input = None;
                self.finished = false;
            }
            Action::Show(..) | Action::Hide(_) => {}
        }
        Ok(())
    }

    /// Snapshot of the state at the last dialogue, menu or pause (`None` if there was none yet).
    /// When restoring it, [`Engine::next_event`] sends that same event again.
    pub fn snapshot(&self) -> Option<Snapshot> {
        let at = self.interaction?;
        let mut snap = Snapshot {
            at: locate(&self.program, at),
            // Each return address is identified by the `call` before it.
            calls: self.call_stack.iter().map(|&r| locate(&self.program, r - 1)).collect(),
            vars: self
                .vars
                .iter()
                .filter(|(k, v)| !is_persistent(k) && self.initial.get(*k) != Some(*v))
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
        };
        if let Some(rng) = self.menu_rng {
            snap.vars.insert("_rng".to_string(), Value::Int(rng));
        }
        Some(snap)
    }

    /// Goes back to the state of a snapshot. If it fails (script changed), the engine stays as it was.
    pub fn restore(&mut self, snap: &Snapshot) -> Result<()> {
        let pc = resolve(&self.program, &snap.at)?;
        self.restore_at(snap, pc)
    }

    /// Like [`Engine::restore`], but accepts that the current line was edited (reload).
    pub fn restore_near(&mut self, snap: &Snapshot) -> Result<()> {
        let pc = resolve_near(&self.program, &snap.at)?;
        self.restore_at(snap, pc)
    }

    fn restore_at(&mut self, snap: &Snapshot, pc: usize) -> Result<()> {
        let calls = snap.calls.iter().map(|c| resolve(&self.program, c).map(|i| i + 1)).collect::<Result<Vec<_>>>()?;
        let mut vars = self.initial.clone();
        vars.extend(snap.vars.iter().filter(|(k, _)| !is_persistent(k)).map(|(k, v)| (k.clone(), v.clone())));
        // Loading or rolling back does not undo what the player already got.
        vars.extend(self.persistent_vars());
        self.pc = pc;
        self.call_stack = calls;
        self.vars = vars;
        self.pending_menu = None;
        self.pending_screen = false;
        self.pending_input = None;
        self.interaction = None;
        self.finished = false;
        Ok(())
    }

    /// Starts again from `label start`.
    pub fn reset(&mut self) {
        self.pc = self.program.labels["start"];
        self.call_stack.clear();
        let kept: Vec<(String, Value)> = self.persistent_vars().collect();
        self.vars = self.initial.clone();
        self.vars.extend(kept);
        self.seed = new_seed();
        self.pending_menu = None;
        self.pending_screen = false;
        self.pending_input = None;
        self.interaction = None;
        self.finished = false;
    }

    /// New game that starts at another `label` (to try a scene from the editor).
    pub fn start_at(&mut self, label: &str) -> Result<()> {
        let pc = *self
            .program
            .labels
            .get(label)
            .or_else(|| self.program.menu_labels.get(label))
            .ok_or_else(|| EngineError::new(format!("the label '{label}' does not exist")))?;
        self.reset();
        self.pc = pc;
        Ok(())
    }

    fn set_var(&mut self, name: String, value: Value) {
        if is_persistent(&name) && self.vars.get(&name) != Some(&value) {
            self.persistent_changed = true;
        }
        self.vars.insert(name, value);
    }

    fn persistent_vars(&self) -> impl Iterator<Item = (String, Value)> + '_ {
        self.vars.iter().filter(|(k, _)| is_persistent(k)).map(|(k, v)| (k.clone(), v.clone()))
    }

    /// The `persistent.*` variables as text, to save them between games.
    pub fn persistent_data(&self) -> String {
        save::encode_vars(&self.persistent_vars().collect())
    }

    /// Recovers what [`Engine::persistent_data`] gave. Damaged lines are ignored;
    /// variables that the script no longer uses are kept.
    pub fn load_persistent(&mut self, data: &str) {
        let vars = save::decode_vars(data).into_iter().filter(|(k, _)| is_persistent(k));
        self.vars.extend(vars);
    }

    /// The persistent data, only if it changed since the last call.
    pub fn take_persistent_changes(&mut self) -> Option<String> {
        std::mem::take(&mut self.persistent_changed).then(|| self.persistent_data())
    }

    /// Answers the waiting `renpy.input`. Braces (they would be text tags) and control
    /// characters are removed; an empty answer takes the default value.
    pub fn answer(&mut self, text: &str) -> Result<String> {
        let (name, default, length) =
            self.pending_input.take().ok_or_else(|| EngineError::new("there is no 'renpy.input' waiting"))?;
        let clean: String = text.chars().filter(|c| !c.is_control() && !matches!(c, '{' | '}')).collect();
        let clean: String = clean.trim().chars().take(length).collect();
        let value = match clean.trim_end() {
            "" => default,
            t => t.to_string(),
        };
        self.set_var(name, Value::Str(value.clone()));
        Ok(value)
    }

    /// Solves the waiting menu with the index (from 0) of the chosen option.
    pub fn choose(&mut self, index: usize) -> Result<()> {
        let n = self.pending_menu.as_ref().ok_or_else(|| EngineError::new("there is no menu waiting"))?.len();
        if index >= n {
            return Err(EngineError::new(format!("option {index} out of range (there are {n})")));
        }
        let targets = self.pending_menu.take().expect("checked above");
        self.pc = targets[index];
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn say_texts(src: &str, picks: &[usize]) -> Vec<String> {
        let mut e = Engine::from_source(src).unwrap();
        let mut picks = picks.iter();
        let mut out = Vec::new();
        loop {
            match e.next_event().unwrap() {
                Event::Say(d) => out.push(d.text),
                Event::Menu { .. } => e.choose(*picks.next().expect("faltan elecciones")).unwrap(),
                Event::End => break,
                _ => {}
            }
        }
        out
    }

    #[test]
    fn interpolation_and_variables() {
        let src = "default pts = 2\nlabel start:\n    $ pts += 3\n    \"Tienes [pts] puntos y [[corchete]\"\n";
        assert_eq!(say_texts(src, &[]), vec!["Tienes 5 puntos y [corchete]"]);
    }

    #[test]
    fn if_elif_else() {
        let src = "default n = 5\nlabel start:\n    if n < 3:\n        \"bajo\"\n    elif n < 10:\n        \"medio\"\n    else:\n        \"alto\"\n    \"fin\"\n";
        assert_eq!(say_texts(src, &[]), vec!["medio", "fin"]);
    }

    #[test]
    fn menu_condition_hides_options() {
        let src = "default llave = False\nlabel start:\n    menu:\n        \"Abrir\" if llave:\n            \"abierto\"\n        \"Mirar\":\n            \"miras\"\n    \"fin\"\n";
        // There is only one visible option, so index 0 is "Mirar".
        assert_eq!(say_texts(src, &[0]), vec!["miras", "fin"]);
    }

    #[test]
    fn call_and_return() {
        let src = "label start:\n    \"a\"\n    call sub\n    \"c\"\n    return\nlabel sub:\n    \"b\"\n    return\n";
        assert_eq!(say_texts(src, &[]), vec!["a", "b", "c"]);
    }

    #[test]
    fn jump_to_missing_label_gives_line() {
        let err = Engine::from_source("label start:\n    jump nada\n").err().unwrap();
        assert_eq!(err.line, Some(2));
    }

    #[test]
    fn while_and_decimals() {
        let src = "default i = 0\nlabel start:\n    while i < 3:\n        $ i += 1\n        \"vuelta [i]\"\n    \"media: [i / 2]\"\n";
        assert_eq!(say_texts(src, &[]), vec!["vuelta 1", "vuelta 2", "vuelta 3", "media: 1.5"]);
    }

    #[test]
    fn image_pause_play_con_with_suelto() {
        let src = "image bg sala = \"sala.png\"\nlabel start:\n    scene bg sala\n    with fade\n    play music \"a.ogg\" fadein 2.0 loop\n    pause 1.5\n    pause\n";
        let mut e = Engine::from_source(src).unwrap();
        assert_eq!(e.images().get("bg sala").map(String::as_str), Some("sala.png"));
        assert_eq!(e.next_event().unwrap(), Event::Scene { image: "bg sala".into(), transition: Some("fade".into()) });
        assert_eq!(
            e.next_event().unwrap(),
            Event::Play { channel: "music".into(), file: "a.ogg".into(), fadein: Some(2.0), looping: Some(true) }
        );
        assert_eq!(e.next_event().unwrap(), Event::Pause { seconds: Some(1.5) });
        assert_eq!(e.next_event().unwrap(), Event::Pause { seconds: None });
    }

    #[test]
    fn runtime_error_with_line() {
        let mut e = Engine::from_source("label start:\n    \"hola\"\n    $ x = 1 // 0\n").unwrap();
        assert!(matches!(e.next_event().unwrap(), Event::Say(_)));
        let err = e.next_event().unwrap_err();
        assert_eq!(err.line, Some(3));
    }

    #[test]
    fn detects_endless_loop() {
        let mut e = Engine::from_source("label start:\n    jump start\n").unwrap();
        assert!(e.next_event().is_err());
    }

    #[test]
    fn waiting_menu_blocks_next_event() {
        let mut e = Engine::from_source("label start:\n    menu:\n        \"a\":\n            pass\n").unwrap();
        assert!(matches!(e.next_event().unwrap(), Event::Menu { .. }));
        assert!(e.next_event().is_err());
        assert!(e.choose(5).is_err());
        e.choose(0).unwrap();
        assert_eq!(e.next_event().unwrap(), Event::End);
    }

    #[test]
    fn accepts_utf8_bom_and_crlf() {
        let src = "\u{feff}label start:\r\n    \"hola\"\r\n    return\r\n";
        assert_eq!(say_texts(src, &[]), vec!["hola"]);
    }

    #[test]
    fn endless_call_recursion_gives_clear_error() {
        let mut e = Engine::from_source("label start:\n    \"x\"\n    call start\n").unwrap();
        let err = loop {
            match e.next_event() {
                Ok(_) => {}
                Err(err) => break err,
            }
        };
        assert!(err.msg.contains("call"), "{}", err.msg);
        assert_eq!(err.line, Some(3));
    }

    #[test]
    fn orphan_with_warns_and_does_not_stick_to_previous_label() {
        let src = "label a:\n    scene bg x\n    return\nlabel start:\n    with fade\n    \"hola\"\n    call a\n";
        let mut e = Engine::from_source(src).unwrap();
        assert_eq!(e.warnings().len(), 1, "{:?}", e.warnings());
        assert!(e.warnings()[0].starts_with("line 5:"));
        assert!(matches!(e.next_event().unwrap(), Event::Say(_)));
        e.next_event().unwrap();
        // The scene of label `a` did not get the transition of the `with` of `start`.
        let mut e2 = Engine::from_source(src).unwrap();
        e2.next_event().unwrap();
        assert_eq!(e2.next_event().unwrap(), Event::Scene { image: "bg x".into(), transition: None });
    }

    #[test]
    fn double_with_and_unused_label_warn() {
        let src = "label start:\n    scene bg x with fade\n    with dissolve\n    return\nlabel nunca:\n    \"x\"\n";
        let e = Engine::from_source(src).unwrap();
        let w = e.warnings();
        assert_eq!(w.len(), 2, "{w:?}");
        assert!(w[0].starts_with("line 3:") && w[0].contains("already has"));
        assert!(w[1].starts_with("line 5:") && w[1].contains("'nunca'"));
    }

    #[test]
    fn label_reached_by_falling_does_not_warn() {
        let e = Engine::from_source("label start:\n    \"a\"\nlabel siguiente:\n    \"b\"\n").unwrap();
        assert!(e.warnings().is_empty(), "{:?}", e.warnings());
    }

    #[test]
    fn repository_example_is_valid_without_warnings() {
        let src = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/game/script.rpy")).unwrap();
        let e = Engine::from_source(&src).unwrap();
        assert!(e.warnings().is_empty(), "{:?}", e.warnings());
    }
}
