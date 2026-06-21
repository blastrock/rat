//! The abstract syntax tree produced by the [parser](crate::parser) and
//! consumed by the [evaluator](crate::eval).
//!
//! Numeric literals are stored as exact [`BigRational`]s: the lexer already
//! turns `3.14`, `0x1F` and `1_000` into rationals, so the AST never has to
//! know how a number was written.

use num_rational::BigRational;

/// A parsed expression.
#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    /// A numeric literal, already reduced to an exact rational.
    Num(BigRational),
    /// A variable reference, e.g. `x` or the special last-result variable `_`.
    Var(String),
    /// A unary operator applied to an operand (`-x`, `~x`).
    Unary(UnOp, Box<Expr>),
    /// A binary operator applied to two operands.
    Binary(BinOp, Box<Expr>, Box<Expr>),
    /// A function call, e.g. `sin(x)` or `log(x, 2)`.
    Call(String, Vec<Expr>),
    /// An assignment `name = value`, which also yields `value`.
    Assign(String, Box<Expr>),
}

/// Unary (prefix) operators.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnOp {
    /// Arithmetic negation `-x`.
    Neg,
    /// Bitwise NOT `~x` (integers only).
    Not,
}

/// Binary (infix) operators.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinOp {
    /// Addition `+`.
    Add,
    /// Subtraction `-`.
    Sub,
    /// Multiplication `*`.
    Mul,
    /// Division `/` (exact rational division).
    Div,
    /// Floor division `//`.
    IntDiv,
    /// Floor remainder `%`.
    Rem,
    /// Exponentiation `**` (right-associative).
    Pow,
    /// Bitwise AND `&` (integers only).
    And,
    /// Bitwise OR `|` (integers only).
    Or,
    /// Bitwise XOR `^` (integers only).
    Xor,
    /// Left shift `<<` (integers only).
    Shl,
    /// Right shift `>>` (integers only).
    Shr,
}
