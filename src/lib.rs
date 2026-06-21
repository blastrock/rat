//! `rat` — an arbitrary-precision REPL calculator.
//!
//! The crate is split into small, single-responsibility modules. The binary
//! (`src/main.rs`) is a thin shell over this library so that the evaluator,
//! formatter and configuration can be exercised directly from integration
//! tests.
//!
//! The pipeline for a line of input is:
//!
//! ```text
//! text ──[lexer]──▶ tokens ──[parser]──▶ AST ──[eval]──▶ Number ──[format]──▶ text
//! ```
//!
//! Numbers are stored as exact rationals ([`number::Number::Exact`]) whenever
//! possible. Operations that are mathematically irrational (`sqrt`, `sin`,
//! `ln`, the constants `pi`/`e`, …) are computed at a configurable working
//! precision and stored as [`number::Number::Approx`], which taints any later
//! result that depends on them. See [`number`] for the details.

pub mod ast;
pub mod config;
pub mod error;
pub mod eval;
pub mod format;
pub mod functions;
pub mod highlight;
pub mod lexer;
pub mod number;
pub mod parser;
pub mod repl;

pub use error::{Error, Result};
