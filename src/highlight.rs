//! Syntax highlighting shared by the interactive editor and result printing.
//!
//! The same tolerant [lexer](crate::lexer) used for parsing drives the colours,
//! so highlighting works on half-typed, invalid lines too. The scheme follows
//! the brief: numbers are left plain, operators are coloured, and parentheses
//! are coloured by nesting depth, cycling through four colours so matching pairs
//! share a colour.

use std::ops::Range;

use crate::lexer::{TokenKind, lex};

// ANSI SGR colour codes. Kept as raw strings so the output is deterministic and
// independent of any terminal-detection crate (rustyline drives the terminal).
const RESET: &str = "\x1b[0m";
const OPERATOR: &str = "\x1b[33m"; // yellow
const FUNCTION: &str = "\x1b[36m"; // cyan
const CONSTANT: &str = "\x1b[35m"; // magenta
const ERROR: &str = "\x1b[31m"; // red
const GREY: &str = "\x1b[38;5;244m"; // mid grey, for the inline result preview

/// Four colours for nested brackets; pairs at the same depth share a colour.
const BRACKETS: [&str; 4] = [
    "\x1b[38;5;208m", // orange
    "\x1b[38;5;42m",  // green
    "\x1b[38;5;39m",  // blue
    "\x1b[38;5;201m", // pink
];

/// Wrap `text` in grey, used for the inline result preview. An explicit grey
/// rather than the faint attribute (`SGR 2`), which many terminals ignore.
pub fn grey(text: &str) -> String {
    format!("{GREY}{text}{RESET}")
}

/// Wrap `text` in the error colour.
pub fn red(text: &str) -> String {
    format!("{ERROR}{text}{RESET}")
}

/// Lightly colour a formatted result: only the fraction slash is treated as an
/// operator; digits, signs, prefixes and exponents stay plain.
pub fn highlight_result(result: &str) -> String {
    let mut out = String::with_capacity(result.len() + 8);
    for ch in result.chars() {
        if ch == '/' {
            paint_into(&mut out, OPERATOR, "/");
        } else {
            out.push(ch);
        }
    }
    out
}

/// Return `input` with ANSI colour codes inserted. The visible characters are
/// preserved exactly, including original spacing.
pub fn highlight(input: &str, input_base: u32) -> String {
    let tokens = lex(input, input_base);
    let mut out = String::with_capacity(input.len() + 16);
    let mut last = 0;
    let mut depth: usize = 0;

    for token in &tokens {
        // Copy any inter-token text (whitespace) verbatim.
        out.push_str(&input[last..token.span.start]);
        let text = slice(input, &token.span);

        match &token.kind {
            // Numbers are deliberately left plain.
            TokenKind::Number(_) => out.push_str(text),
            TokenKind::Ident(name) => out.push_str(&paint_ident(name, text)),
            TokenKind::LParen => {
                let color = BRACKETS[depth % BRACKETS.len()];
                depth += 1;
                paint_into(&mut out, color, text);
            }
            TokenKind::RParen => {
                // Match the colour of the opening paren at the same depth.
                depth = depth.saturating_sub(1);
                let color = BRACKETS[depth % BRACKETS.len()];
                paint_into(&mut out, color, text);
            }
            TokenKind::Error => paint_into(&mut out, ERROR, text),
            // Everything else is an operator.
            _ => paint_into(&mut out, OPERATOR, text),
        }
        last = token.span.end;
    }
    out.push_str(&input[last..]);
    out
}

/// Colour a function name or constant; ordinary variables stay plain.
fn paint_ident(name: &str, text: &str) -> String {
    if crate::functions::is_function(name) {
        format!("{FUNCTION}{text}{RESET}")
    } else if crate::functions::is_constant(name) {
        format!("{CONSTANT}{text}{RESET}")
    } else {
        text.to_string()
    }
}

fn paint_into(out: &mut String, color: &str, text: &str) {
    out.push_str(color);
    out.push_str(text);
    out.push_str(RESET);
}

fn slice<'a>(input: &'a str, span: &Range<usize>) -> &'a str {
    &input[span.start..span.end]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Strip ANSI escape sequences so we can assert on the visible text.
    fn strip_ansi(s: &str) -> String {
        let mut out = String::new();
        let mut chars = s.chars();
        while let Some(c) = chars.next() {
            if c == '\x1b' {
                // Skip until the terminating 'm'.
                for d in chars.by_ref() {
                    if d == 'm' {
                        break;
                    }
                }
            } else {
                out.push(c);
            }
        }
        out
    }

    #[test]
    fn visible_text_is_preserved() {
        for input in ["1 + 2", "sin(pi) * (3 - 4)", "a = 0xFF // 2", "  weird $ "] {
            assert_eq!(strip_ansi(&highlight(input, 10)), input);
        }
    }

    #[test]
    fn numbers_are_left_plain() {
        // A bare number should be returned unchanged (no escape codes).
        assert_eq!(highlight("42", 10), "42");
    }

    #[test]
    fn matching_brackets_share_a_colour() {
        let h = highlight("((1))", 10);
        // The outermost '(' and its matching ')' use BRACKETS[0].
        assert!(h.contains(&format!("{}{}", BRACKETS[0], "(")));
        assert!(h.contains(&format!("{}{}", BRACKETS[0], ")")));
        assert!(h.contains(&format!("{}{}", BRACKETS[1], "(")));
    }

    #[test]
    fn operators_and_functions_are_coloured() {
        let h = highlight("sin(1)+2", 10);
        assert!(h.contains(FUNCTION)); // sin
        assert!(h.contains(OPERATOR)); // +
    }
}
