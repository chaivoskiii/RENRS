use std::fmt;

/// Engine error (parsing, compiling or running), with the line number if we know it.
#[derive(Debug, Clone)]
pub struct EngineError {
    pub line: Option<usize>,
    pub msg: String,
}

impl EngineError {
    pub fn new(msg: impl Into<String>) -> Self {
        Self { line: None, msg: msg.into() }
    }

    pub fn at(line: usize, msg: impl Into<String>) -> Self {
        Self { line: Some(line), msg: msg.into() }
    }

    /// Adds the line only if the error does not have one yet.
    pub fn with_line(mut self, line: usize) -> Self {
        if self.line.is_none() {
            self.line = Some(line);
        }
        self
    }
}

impl fmt::Display for EngineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.line {
            Some(l) => write!(f, "line {}: {}", l, self.msg),
            None => write!(f, "{}", self.msg),
        }
    }
}

impl std::error::Error for EngineError {}

pub type Result<T> = std::result::Result<T, EngineError>;
