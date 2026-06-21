//! Tokeniser.
//!
//! The lexer is deliberately *tolerant*: it never fails. Malformed input
//! becomes a [`TokenKind::Error`] token whose span points at the offending
//! text. This lets the same tokeniser drive both the parser (which rejects any
//! `Error` token) and the live syntax highlighter (which must colour partial,
//! half-typed lines without panicking).
//!
//! Numeric literals are converted to exact [`BigRational`] values here, so the
//! rest of the pipeline never has to care how a number was written:
//!
//! * `0x`/`0b`/`0o` prefixes select hex/binary/octal integers;
//! * a bare number is read in the configured *input base* (decimal by default);
//! * `_` may be used as a digit separator anywhere inside a number;
//! * in base 10, decimal points and `e` exponents are supported (`1.5e-3`).

use std::ops::Range;

use num_bigint::BigInt;
use num_rational::BigRational;
use num_traits::{Num, pow::pow};

/// A token together with the byte range it occupies in the source line.
#[derive(Debug, Clone, PartialEq)]
pub struct Token {
    /// What kind of token this is.
    pub kind: TokenKind,
    /// Byte range `start..end` within the original input string.
    pub span: Range<usize>,
}

/// The lexical categories `rat` understands.
#[derive(Debug, Clone, PartialEq)]
pub enum TokenKind {
    /// A numeric literal, already reduced to an exact rational.
    Number(BigRational),
    /// An identifier (variable or function name); `_` is a valid identifier.
    Ident(String),
    /// `+`
    Plus,
    /// `-`
    Minus,
    /// `*`
    Star,
    /// `/`
    Slash,
    /// `//`
    DoubleSlash,
    /// `%`
    Percent,
    /// `**`
    DoubleStar,
    /// `&`
    Amp,
    /// `|`
    Pipe,
    /// `^`
    Caret,
    /// `~`
    Tilde,
    /// `<<`
    Shl,
    /// `>>`
    Shr,
    /// `(`
    LParen,
    /// `)`
    RParen,
    /// `,`
    Comma,
    /// `=`
    Assign,
    /// Unrecognised or malformed input; the span points at the bad text.
    Error,
}

/// Tokenise `input`, reading bare numbers in `input_base`.
///
/// Never fails: any problem is reported as a [`TokenKind::Error`] token.
pub fn lex(input: &str, input_base: u32) -> Vec<Token> {
    Lexer::new(input, input_base).run()
}

struct Lexer<'a> {
    src: &'a str,
    /// `(byte_offset, char)` pairs, indexed by `pos`.
    chars: Vec<(usize, char)>,
    pos: usize,
    input_base: u32,
}

impl<'a> Lexer<'a> {
    fn new(src: &'a str, input_base: u32) -> Self {
        Lexer {
            src,
            chars: src.char_indices().collect(),
            pos: 0,
            input_base,
        }
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).map(|&(_, c)| c)
    }

    fn peek_next(&self) -> Option<char> {
        self.chars.get(self.pos + 1).map(|&(_, c)| c)
    }

    /// Byte offset of the current char, or end-of-input.
    fn offset(&self) -> usize {
        self.chars
            .get(self.pos)
            .map(|&(o, _)| o)
            .unwrap_or(self.src.len())
    }

    fn bump(&mut self) {
        self.pos += 1;
    }

    fn run(mut self) -> Vec<Token> {
        let mut tokens = Vec::new();
        while let Some(c) = self.peek() {
            if c.is_whitespace() {
                self.bump();
                continue;
            }
            let start = self.offset();
            let kind = self.next_token(c);
            let end = self.offset();
            tokens.push(Token {
                kind,
                span: start..end,
            });
        }
        tokens
    }

    /// Consume one token starting at the (already peeked) char `c`.
    fn next_token(&mut self, c: char) -> TokenKind {
        // A number starts with a digit, or a `.` immediately before a digit.
        if c.is_ascii_digit() || (c == '.' && self.peek_next().is_some_and(|n| n.is_ascii_digit()))
        {
            return self.lex_number(c);
        }
        if c == '_' || c.is_alphabetic() {
            return self.lex_ident();
        }
        self.lex_operator(c)
    }

    fn lex_ident(&mut self) -> TokenKind {
        let start = self.pos;
        while let Some(c) = self.peek() {
            if c == '_' || c.is_alphanumeric() {
                self.bump();
            } else {
                break;
            }
        }
        let s: String = self.chars[start..self.pos]
            .iter()
            .map(|&(_, c)| c)
            .collect();
        TokenKind::Ident(s)
    }

    fn lex_operator(&mut self, c: char) -> TokenKind {
        // Single-char operators consume one char; the two-char operators
        // (`**`, `//`, `<<`, `>>`) peek ahead.
        self.bump();
        match c {
            '+' => TokenKind::Plus,
            '-' => TokenKind::Minus,
            '%' => TokenKind::Percent,
            '&' => TokenKind::Amp,
            '|' => TokenKind::Pipe,
            '^' => TokenKind::Caret,
            '~' => TokenKind::Tilde,
            '(' => TokenKind::LParen,
            ')' => TokenKind::RParen,
            ',' => TokenKind::Comma,
            '=' => TokenKind::Assign,
            '*' => self.maybe_double('*', TokenKind::DoubleStar, TokenKind::Star),
            '/' => self.maybe_double('/', TokenKind::DoubleSlash, TokenKind::Slash),
            '<' => self.require_double('<', TokenKind::Shl),
            '>' => self.require_double('>', TokenKind::Shr),
            _ => TokenKind::Error,
        }
    }

    /// If the next char is `second`, consume it and return `both`; else `single`.
    fn maybe_double(&mut self, second: char, both: TokenKind, single: TokenKind) -> TokenKind {
        if self.peek() == Some(second) {
            self.bump();
            both
        } else {
            single
        }
    }

    /// `<` and `>` are only valid doubled (`<<`, `>>`); a lone one is an error.
    fn require_double(&mut self, second: char, both: TokenKind) -> TokenKind {
        if self.peek() == Some(second) {
            self.bump();
            both
        } else {
            TokenKind::Error
        }
    }

    fn lex_number(&mut self, first: char) -> TokenKind {
        // Radix-prefixed integers: 0x / 0b / 0o.
        if first == '0'
            && let Some(radix) = self.peek_next().and_then(prefix_radix)
        {
            self.bump(); // '0'
            self.bump(); // prefix letter
            return self.lex_radix_int(radix);
        }
        if self.input_base == 10 {
            self.lex_decimal()
        } else {
            self.lex_based_int(self.input_base)
        }
    }

    /// Read digits valid in `radix` (plus `_`), returning the collected string
    /// with separators stripped. Returns `None` if no digits were read.
    fn take_digits(&mut self, radix: u32) -> Option<String> {
        let mut digits = String::new();
        while let Some(c) = self.peek() {
            if c == '_' {
                self.bump();
            } else if c.is_digit(radix) {
                digits.push(c);
                self.bump();
            } else {
                break;
            }
        }
        if digits.is_empty() {
            None
        } else {
            Some(digits)
        }
    }

    fn lex_radix_int(&mut self, radix: u32) -> TokenKind {
        match self.take_digits(radix) {
            Some(d) => int_to_rational(&d, radix),
            None => TokenKind::Error,
        }
    }

    /// Integer (with optional fractional part) in a non-decimal input base.
    fn lex_based_int(&mut self, base: u32) -> TokenKind {
        let int_part = self.take_digits(base).unwrap_or_default();
        let mut frac_part = String::new();
        if self.peek() == Some('.') {
            self.bump();
            frac_part = self.take_digits(base).unwrap_or_default();
        }
        if int_part.is_empty() && frac_part.is_empty() {
            return TokenKind::Error;
        }
        based_to_rational(&int_part, &frac_part, base)
    }

    /// Full decimal literal: integer part, optional `.fraction`, optional
    /// `e` exponent.
    fn lex_decimal(&mut self) -> TokenKind {
        let int_part = self.take_digits(10).unwrap_or_default();
        let mut frac_part = String::new();
        if self.peek() == Some('.') {
            self.bump();
            frac_part = self.take_digits(10).unwrap_or_default();
        }
        if int_part.is_empty() && frac_part.is_empty() {
            return TokenKind::Error;
        }
        let exp = self.lex_exponent();
        decimal_to_rational(&int_part, &frac_part, exp)
    }

    /// Read an optional `e[+/-]digits` suffix. Only consumes the `e` if a valid
    /// exponent actually follows, so `2e` lexes as the number `2` then ident `e`.
    fn lex_exponent(&mut self) -> i64 {
        let Some('e' | 'E') = self.peek() else {
            return 0;
        };
        // Look past an optional sign for the first exponent digit.
        let sign_len = matches!(self.peek_next(), Some('+' | '-')) as usize;
        let digit_at = self.pos + 1 + sign_len;
        if !self
            .chars
            .get(digit_at)
            .is_some_and(|&(_, c)| c.is_ascii_digit())
        {
            return 0; // not actually an exponent
        }
        self.bump(); // 'e'
        let negative = match self.peek() {
            Some('+') => {
                self.bump();
                false
            }
            Some('-') => {
                self.bump();
                true
            }
            _ => false,
        };
        let digits = self.take_digits(10).unwrap_or_default();
        let mag: i64 = digits.parse().unwrap_or(0);
        if negative { -mag } else { mag }
    }
}

/// Map a radix-prefix letter to its base.
fn prefix_radix(c: char) -> Option<u32> {
    match c {
        'x' | 'X' => Some(16),
        'b' | 'B' => Some(2),
        'o' | 'O' => Some(8),
        _ => None,
    }
}

/// Build an integer-valued rational from digits in `radix`.
fn int_to_rational(digits: &str, radix: u32) -> TokenKind {
    match BigInt::from_str_radix(digits, radix) {
        Ok(n) => TokenKind::Number(BigRational::from_integer(n)),
        Err(_) => TokenKind::Error,
    }
}

/// Build `int_part.frac_part` interpreted in `base` as an exact rational.
fn based_to_rational(int_part: &str, frac_part: &str, base: u32) -> TokenKind {
    let combined = format!("{int_part}{frac_part}");
    let Ok(mantissa) = BigInt::from_str_radix(&combined, base) else {
        return TokenKind::Error;
    };
    let denom = pow(BigInt::from(base), frac_part.len());
    TokenKind::Number(BigRational::new(mantissa, denom))
}

/// Build a base-10 literal `int_part.frac_part * 10^exp` as an exact rational.
fn decimal_to_rational(int_part: &str, frac_part: &str, exp: i64) -> TokenKind {
    let combined = format!("{int_part}{frac_part}");
    let Ok(mantissa) = BigInt::from_str_radix(&combined, 10) else {
        return TokenKind::Error;
    };
    // Net power of ten applied to the integer mantissa.
    let scale = exp - frac_part.len() as i64;
    let value = if scale >= 0 {
        BigRational::from_integer(mantissa * pow(BigInt::from(10), scale as usize))
    } else {
        BigRational::new(mantissa, pow(BigInt::from(10), (-scale) as usize))
    };
    TokenKind::Number(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Collect just the kinds, dropping spans, for terse assertions.
    fn kinds(input: &str, base: u32) -> Vec<TokenKind> {
        lex(input, base).into_iter().map(|t| t.kind).collect()
    }

    fn num(input: &str) -> BigRational {
        match &lex(input, 10)[0].kind {
            TokenKind::Number(n) => n.clone(),
            other => panic!("expected number, got {other:?}"),
        }
    }

    fn rat(n: i64, d: i64) -> BigRational {
        BigRational::new(BigInt::from(n), BigInt::from(d))
    }

    #[test]
    fn simple_expression() {
        assert_eq!(
            kinds("1+2", 10),
            vec![
                TokenKind::Number(rat(1, 1)),
                TokenKind::Plus,
                TokenKind::Number(rat(2, 1)),
            ]
        );
    }

    #[test]
    fn radix_prefixes() {
        assert_eq!(num("0xFF"), rat(255, 1));
        assert_eq!(num("0b1010"), rat(10, 1));
        assert_eq!(num("0o17"), rat(15, 1));
    }

    #[test]
    fn digit_separators() {
        assert_eq!(num("1_000_000"), rat(1_000_000, 1));
        assert_eq!(num("0xFF_FF"), rat(65535, 1));
    }

    #[test]
    fn decimals_and_scientific() {
        assert_eq!(num("3.14"), rat(157, 50));
        assert_eq!(num(".5"), rat(1, 2));
        assert_eq!(num("1.5e3"), rat(1500, 1));
        assert_eq!(num("1.5e-3"), rat(15, 10_000));
        assert_eq!(num("2e10"), rat(20_000_000_000, 1));
    }

    #[test]
    fn exponent_marker_not_consumed_without_digits() {
        // "2e" is the number 2 followed by the identifier "e".
        assert_eq!(
            kinds("2e", 10),
            vec![TokenKind::Number(rat(2, 1)), TokenKind::Ident("e".into())]
        );
    }

    #[test]
    fn multi_char_operators() {
        assert_eq!(
            kinds("a ** b // c << d", 10),
            vec![
                TokenKind::Ident("a".into()),
                TokenKind::DoubleStar,
                TokenKind::Ident("b".into()),
                TokenKind::DoubleSlash,
                TokenKind::Ident("c".into()),
                TokenKind::Shl,
                TokenKind::Ident("d".into()),
            ]
        );
    }

    #[test]
    fn assignment_and_underscore() {
        assert_eq!(
            kinds("a = _", 10),
            vec![
                TokenKind::Ident("a".into()),
                TokenKind::Assign,
                TokenKind::Ident("_".into()),
            ]
        );
    }

    #[test]
    fn input_base_applies_to_bare_numbers() {
        // In base 16, "10" is sixteen and "1a" is twenty-six.
        assert_eq!(num_in("10", 16), rat(16, 1));
        assert_eq!(num_in("1a", 16), rat(26, 1));
        // Letters still start identifiers, even in base 16.
        assert_eq!(kinds("ff", 16), vec![TokenKind::Ident("ff".into())]);
    }

    fn num_in(input: &str, base: u32) -> BigRational {
        match &lex(input, base)[0].kind {
            TokenKind::Number(n) => n.clone(),
            other => panic!("expected number, got {other:?}"),
        }
    }

    #[test]
    fn invalid_characters_become_error_tokens() {
        assert_eq!(kinds("$", 10), vec![TokenKind::Error]);
        // A lone '<' is invalid (only '<<' is a token).
        assert_eq!(kinds("<", 10), vec![TokenKind::Error]);
    }

    #[test]
    fn spans_are_byte_ranges() {
        let toks = lex("12 + 3", 10);
        assert_eq!(toks[0].span, 0..2);
        assert_eq!(toks[1].span, 3..4);
        assert_eq!(toks[2].span, 5..6);
    }
}
