//! Recursive-descent / Pratt parser turning a token stream into an [`Expr`].
//!
//! Operator precedence is encoded as numeric *binding powers* (see
//! [`infix_op`]). Higher binds tighter. Left-associative operators parse their
//! right operand with `lbp + 1`; right-associative operators (`**`, `=`) use
//! `lbp`, so equal-precedence operators nest to the right.
//!
//! Precedence, lowest to highest:
//!
//! ```text
//! =  <  |  <  ^  <  &  <  << >>  <  + -  <  * / // %  <  unary - ~  <  **
//! ```

use crate::ast::{BinOp, Expr, UnOp};
use crate::error::{Error, Result};
use crate::lexer::{Token, TokenKind, lex};

/// Binding power of prefix operators (`-x`, `~x`). Tighter than `*` but looser
/// than `**`, so `-2**2 == -(2**2)`.
const PREFIX_BP: u8 = 70;

/// Binding power of assignment. Lower than every arithmetic operator.
const ASSIGN_BP: u8 = 2;

/// Lex and parse a line of input in one step.
pub fn parse_str(input: &str, input_base: u32) -> Result<Expr> {
    parse(lex(input, input_base))
}

/// Parse a complete expression from `tokens`, requiring all of them to be
/// consumed.
pub fn parse(tokens: Vec<Token>) -> Result<Expr> {
    // Reject malformed input up front so the rest of the parser can assume
    // every token is meaningful.
    if let Some(bad) = tokens.iter().find(|t| t.kind == TokenKind::Error) {
        return Err(Error::syntax("invalid character", bad.span.start));
    }
    let eof = tokens.last().map_or(0, |t| t.span.end);
    let mut p = Parser {
        tokens,
        pos: 0,
        eof,
    };
    let expr = p.parse_expr(0)?;
    if let Some(tok) = p.peek() {
        return Err(Error::syntax(
            format!("unexpected {}", describe(&tok.kind)),
            tok.span.start,
        ));
    }
    Ok(expr)
}

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
    /// Byte offset just past the last token, used for end-of-input errors.
    eof: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.pos)
    }

    fn peek_kind(&self) -> Option<&TokenKind> {
        self.peek().map(|t| &t.kind)
    }

    fn advance(&mut self) -> Option<Token> {
        let tok = self.tokens.get(self.pos).cloned();
        if tok.is_some() {
            self.pos += 1;
        }
        tok
    }

    /// Consume the next token or fail with an end-of-input error.
    fn expect_any(&mut self) -> Result<Token> {
        self.advance()
            .ok_or_else(|| Error::syntax("unexpected end of input", self.eof))
    }

    /// Consume a token that must equal `kind`.
    fn expect(&mut self, kind: TokenKind, what: &str) -> Result<()> {
        match self.advance() {
            Some(tok) if tok.kind == kind => Ok(()),
            Some(tok) => Err(Error::syntax(
                format!("expected {what}, found {}", describe(&tok.kind)),
                tok.span.start,
            )),
            None => Err(Error::syntax(format!("expected {what}"), self.eof)),
        }
    }

    /// Pratt loop: parse a prefix, then fold in infix operators whose binding
    /// power is at least `min_bp`.
    fn parse_expr(&mut self, min_bp: u8) -> Result<Expr> {
        let mut lhs = self.parse_prefix()?;
        loop {
            // Assignment is handled specially: it builds an `Assign` node and
            // requires the left side to be a bare variable.
            if self.peek_kind() == Some(&TokenKind::Assign) {
                if ASSIGN_BP < min_bp {
                    break;
                }
                let pos = self.peek().map_or(self.eof, |t| t.span.start);
                self.advance(); // '='
                let name = match lhs {
                    Expr::Var(name) => name,
                    _ => {
                        return Err(Error::syntax("can only assign to a variable", pos));
                    }
                };
                let rhs = self.parse_expr(ASSIGN_BP)?; // right-associative
                lhs = Expr::Assign(name, Box::new(rhs));
                continue;
            }

            let Some(op) = self.peek_kind().and_then(infix_op) else {
                break;
            };
            if op.lbp < min_bp {
                break;
            }
            self.advance(); // the operator
            let rhs = self.parse_expr(op.rbp)?;
            lhs = Expr::Binary(op.op, Box::new(lhs), Box::new(rhs));
        }
        Ok(lhs)
    }

    fn parse_prefix(&mut self) -> Result<Expr> {
        let tok = self.expect_any()?;
        match tok.kind {
            TokenKind::Number(n) => Ok(Expr::Num(n)),
            TokenKind::Ident(name) => {
                if self.peek_kind() == Some(&TokenKind::LParen) {
                    self.parse_call(name)
                } else {
                    Ok(Expr::Var(name))
                }
            }
            TokenKind::Minus => Ok(Expr::Unary(
                UnOp::Neg,
                Box::new(self.parse_expr(PREFIX_BP)?),
            )),
            TokenKind::Tilde => Ok(Expr::Unary(
                UnOp::Not,
                Box::new(self.parse_expr(PREFIX_BP)?),
            )),
            // Unary plus is a no-op; just return the operand.
            TokenKind::Plus => self.parse_expr(PREFIX_BP),
            TokenKind::LParen => {
                let inner = self.parse_expr(0)?;
                self.expect(TokenKind::RParen, "')'")?;
                Ok(inner)
            }
            other => Err(Error::syntax(
                format!("unexpected {}", describe(&other)),
                tok.span.start,
            )),
        }
    }

    /// Parse the argument list of a call, with the cursor on the opening `(`.
    fn parse_call(&mut self, name: String) -> Result<Expr> {
        self.expect(TokenKind::LParen, "'('")?;
        let mut args = Vec::new();
        if self.peek_kind() != Some(&TokenKind::RParen) {
            loop {
                args.push(self.parse_expr(0)?);
                match self.peek_kind() {
                    Some(TokenKind::Comma) => {
                        self.advance();
                    }
                    _ => break,
                }
            }
        }
        self.expect(TokenKind::RParen, "')'")?;
        Ok(Expr::Call(name, args))
    }
}

/// Description of an infix operator's place in the precedence hierarchy.
struct Infix {
    op: BinOp,
    /// Left binding power.
    lbp: u8,
    /// Right binding power used when recursing for the right operand.
    rbp: u8,
}

/// Map a token to its infix operator and binding powers, or `None` if it is not
/// an infix operator.
fn infix_op(kind: &TokenKind) -> Option<Infix> {
    let (op, lbp, right_assoc) = match kind {
        TokenKind::Pipe => (BinOp::Or, 10, false),
        TokenKind::Caret => (BinOp::Xor, 20, false),
        TokenKind::Amp => (BinOp::And, 30, false),
        TokenKind::Shl => (BinOp::Shl, 40, false),
        TokenKind::Shr => (BinOp::Shr, 40, false),
        TokenKind::Plus => (BinOp::Add, 50, false),
        TokenKind::Minus => (BinOp::Sub, 50, false),
        TokenKind::Star => (BinOp::Mul, 60, false),
        TokenKind::Slash => (BinOp::Div, 60, false),
        TokenKind::DoubleSlash => (BinOp::IntDiv, 60, false),
        TokenKind::Percent => (BinOp::Rem, 60, false),
        TokenKind::DoubleStar => (BinOp::Pow, 80, true),
        _ => return None,
    };
    let rbp = if right_assoc { lbp } else { lbp + 1 };
    Some(Infix { op, lbp, rbp })
}

/// Short human-readable description of a token, for error messages.
fn describe(kind: &TokenKind) -> String {
    match kind {
        TokenKind::Number(_) => "number".into(),
        TokenKind::Ident(name) => format!("'{name}'"),
        TokenKind::Plus => "'+'".into(),
        TokenKind::Minus => "'-'".into(),
        TokenKind::Star => "'*'".into(),
        TokenKind::Slash => "'/'".into(),
        TokenKind::DoubleSlash => "'//'".into(),
        TokenKind::Percent => "'%'".into(),
        TokenKind::DoubleStar => "'**'".into(),
        TokenKind::Amp => "'&'".into(),
        TokenKind::Pipe => "'|'".into(),
        TokenKind::Caret => "'^'".into(),
        TokenKind::Tilde => "'~'".into(),
        TokenKind::Shl => "'<<'".into(),
        TokenKind::Shr => "'>>'".into(),
        TokenKind::LParen => "'('".into(),
        TokenKind::RParen => "')'".into(),
        TokenKind::Comma => "','".into(),
        TokenKind::Assign => "'='".into(),
        TokenKind::Error => "invalid character".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use num_bigint::BigInt;
    use num_rational::BigRational;

    fn p(input: &str) -> Expr {
        parse_str(input, 10).unwrap_or_else(|e| panic!("parse failed for {input:?}: {e}"))
    }

    fn n(v: i64) -> Expr {
        Expr::Num(BigRational::from_integer(BigInt::from(v)))
    }

    fn bin(op: BinOp, l: Expr, r: Expr) -> Expr {
        Expr::Binary(op, Box::new(l), Box::new(r))
    }

    #[test]
    fn precedence_mul_over_add() {
        assert_eq!(
            p("1+2*3"),
            bin(BinOp::Add, n(1), bin(BinOp::Mul, n(2), n(3)))
        );
    }

    #[test]
    fn left_associative_subtraction() {
        assert_eq!(
            p("1-2-3"),
            bin(BinOp::Sub, bin(BinOp::Sub, n(1), n(2)), n(3))
        );
    }

    #[test]
    fn power_is_right_associative() {
        assert_eq!(
            p("2**3**2"),
            bin(BinOp::Pow, n(2), bin(BinOp::Pow, n(3), n(2)))
        );
    }

    #[test]
    fn unary_minus_binds_looser_than_power() {
        // -2**2 == -(2**2)
        assert_eq!(
            p("-2**2"),
            Expr::Unary(UnOp::Neg, Box::new(bin(BinOp::Pow, n(2), n(2))))
        );
    }

    #[test]
    fn parentheses_override_precedence() {
        assert_eq!(
            p("(1+2)*3"),
            bin(BinOp::Mul, bin(BinOp::Add, n(1), n(2)), n(3))
        );
    }

    #[test]
    fn bitwise_precedence() {
        // | looser than &, so: 1 | (2 & 3)
        assert_eq!(
            p("1|2&3"),
            bin(BinOp::Or, n(1), bin(BinOp::And, n(2), n(3)))
        );
    }

    #[test]
    fn shift_looser_than_add() {
        // 1 + 2 << 3 == (1 + 2) << 3
        assert_eq!(
            p("1 + 2 << 3"),
            bin(BinOp::Shl, bin(BinOp::Add, n(1), n(2)), n(3))
        );
    }

    #[test]
    fn assignment() {
        assert_eq!(
            p("a = 1 + 2"),
            Expr::Assign("a".into(), Box::new(bin(BinOp::Add, n(1), n(2))))
        );
    }

    #[test]
    fn function_calls() {
        assert_eq!(
            p("sin(x)"),
            Expr::Call("sin".into(), vec![Expr::Var("x".into())])
        );
        assert_eq!(
            p("log(x, 2)"),
            Expr::Call("log".into(), vec![Expr::Var("x".into()), n(2)])
        );
        assert_eq!(p("pi()"), Expr::Call("pi".into(), vec![]));
    }

    #[test]
    fn errors_have_positions() {
        // Trailing operator -> end of input.
        assert!(matches!(parse_str("1 +", 10), Err(Error::Syntax { .. })));
        // Two numbers in a row -> unexpected token.
        match parse_str("1 2", 10) {
            Err(Error::Syntax { pos, .. }) => assert_eq!(pos, 2),
            other => panic!("expected syntax error, got {other:?}"),
        }
        // Assigning to a non-variable.
        assert!(matches!(parse_str("1 = 2", 10), Err(Error::Syntax { .. })));
    }
}
