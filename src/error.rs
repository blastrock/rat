//! Error types shared across the lexer, parser and evaluator.
//!
//! A single [`Error`] enum keeps error handling uniform: the REPL only has to
//! match on one type when deciding how to report a failure to the user.

use thiserror::Error;

/// Convenience alias for results produced while parsing or evaluating input.
pub type Result<T> = std::result::Result<T, Error>;

/// Anything that can go wrong while turning a line of input into a result.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum Error {
    /// The input could not be tokenised or parsed. `pos` is the byte offset in
    /// the input where the problem was detected, used to draw a caret in the
    /// REPL.
    #[error("syntax error: {msg}")]
    Syntax {
        /// Human-readable description of the problem.
        msg: String,
        /// Byte offset into the source line where the error was detected.
        pos: usize,
    },

    /// A referenced variable has not been assigned.
    #[error("unknown variable '{0}'")]
    UnknownVariable(String),

    /// A called function does not exist.
    #[error("unknown function '{0}'")]
    UnknownFunction(String),

    /// A function was called with the wrong number of arguments.
    #[error("{name}() takes {expected}, got {got}")]
    Arity {
        /// Function name.
        name: String,
        /// Description of the expected argument count, e.g. "1 argument".
        expected: String,
        /// Number of arguments actually supplied.
        got: usize,
    },

    /// An operation was applied to an operand of the wrong kind, e.g. a bitwise
    /// operator on a non-integer.
    #[error("type error: {0}")]
    Type(String),

    /// A mathematically invalid operation, e.g. division by zero or `ln` of a
    /// non-positive number.
    #[error("math error: {0}")]
    Math(String),
}

impl Error {
    /// Build a [`Error::Syntax`] from anything string-like.
    pub fn syntax(msg: impl Into<String>, pos: usize) -> Self {
        Error::Syntax {
            msg: msg.into(),
            pos,
        }
    }
}
