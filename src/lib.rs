//! renrs — visual novel engine inspired by Ren'Py, written in Rust.
//!
//! Flow: text `.rpy` → [`parser`] → [`ast`] → [`compile`] (bytecode) → [`vm::Engine`],
//! which makes [`Event`]s that any frontend (console, window, web…) can draw.

pub mod ast;
pub mod atl;
pub mod check;
pub mod compile;
pub mod document;
pub mod error;
pub mod expr;
pub mod parser;
pub mod project;
pub mod richtext;
pub mod save;
pub mod screen;
pub mod vm;

pub use document::Document;
pub use error::{EngineError, Result};
pub use expr::Value;
pub use project::{Project, Source};
pub use save::Snapshot;
pub use vm::{Dialogue, Engine, Event};
