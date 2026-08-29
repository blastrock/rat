//! Rendering a [`Number`] to text according to the configured `output_format`.
//!
//! The formatter is pure string/bignum work — no floats — so the output is
//! deterministic and exact for the digits it shows. The one thing it colours is
//! the `@` exactness marker, which the caller cannot tell apart from a literal
//! `=` in the template afterwards.
//!
//! ## The format string
//!
//! [`Settings::output_format`] is a template of literal text and `{…}`
//! placeholders (literal braces are written `{{` / `}}`). Each placeholder
//! renders the *same* result value; using several is how multi-base or
//! side-by-side output is expressed. A placeholder is:
//!
//! ```text
//! {kind[:flags[:base]]}
//! kind  = decimal | fraction
//! base  = 2..=36 (decimal, default 10)
//! flags = [fill align] [width] (flag)*
//!   fill   any char, recognised only when followed by an align char
//!   align  '<' | '>'
//!   width  minimum total width of the placeholder
//!   '+'    force a leading sign on non-negative values
//!   '#'    base prefix (0x/0o/0b); the prefix itself stays lowercase
//!   'U'    uppercase the alphabetic digits (bases > 10)
//!   '.'N   precision (decimal: fractional digits; fraction: significant
//!                     digits). An explicit `.N` on a decimal means exactly N
//!                     digits unless `~` is also present. Omitting it gives the
//!                     arbitrary-precision default: an exact value with a finite
//!                     expansion is shown in full, everything else is trimmed
//!                     and capped at the digits the working `precision` allows.
//!   '~'    simplify the rounded result (decimal: trim trailing zeros;
//!                                        fraction: reduce to lowest terms)
//!   'e'    scientific notation (decimal only)
//!   '@'    prefix an exactness marker: `= ` when the printed digits *are* the
//!          value, `~ ` when they only approximate it. The marker sits outside
//!          any `width`.
//! ```
//!
//! The `@` marker describes the text, not just the [`Number`] tag: an
//! approximation is always `~`, and so is an exact value the rendering had to
//! round (`1/3` in base 10 — but `= 0.1` in base 3).
//!
//! Scientific notation in base 10 uses `d.ddde±n`; in other bases it uses
//! `mantissa × base^exp` (base and exponent written in decimal), because `e`
//! is a valid digit in bases ≥ 15.

use num_bigint::{BigInt, BigUint};
use num_integer::Integer;
use num_rational::BigRational;
use num_traits::{Signed, Zero, pow::pow};

use crate::config::Settings;
use crate::number::Number;

/// Which representation a placeholder renders.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FormatKind {
    Decimal,
    Fraction,
}

/// Horizontal alignment within a placeholder's `width`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Align {
    Left,
    Right,
}

/// A single parsed `{…}` placeholder.
#[derive(Debug, Clone, PartialEq, Eq)]
struct FormatSpec {
    kind: FormatKind,
    fill: char,
    align: Option<Align>,
    width: usize,
    /// Force a `+` on non-negative values.
    sign: bool,
    /// Emit the `0x`/`0o`/`0b` base prefix.
    prefix: bool,
    /// Uppercase alphabetic digits.
    uppercase: bool,
    /// Precision: fractional digits (decimal) or significant digits (fraction).
    precision: Option<usize>,
    /// Trim trailing zeros (decimal) / reduce to lowest terms (fraction).
    simplify: bool,
    /// Scientific notation (decimal only).
    scientific: bool,
    /// Prefix an exactness marker (`= ` / `~ `).
    annotate: bool,
    base: u32,
}

impl FormatSpec {
    fn new(kind: FormatKind) -> Self {
        FormatSpec {
            kind,
            fill: ' ',
            align: None,
            width: 0,
            sign: false,
            prefix: false,
            uppercase: false,
            precision: None,
            simplify: false,
            scientific: false,
            annotate: false,
            base: 10,
        }
    }
}

/// One piece of a parsed format string.
#[derive(Debug, Clone, PartialEq, Eq)]
enum FormatToken {
    Literal(String),
    Placeholder(FormatSpec),
}

/// Render `n` according to `settings.output_format`. With `color`, the `@`
/// exactness marker is greyed; everything else is plain text either way.
pub fn format_number(n: &Number, settings: &Settings, color: bool) -> String {
    match parse_format_string(&settings.output_format) {
        // The format string is validated when it is set, so the error arm is
        // only a defensive fallback.
        Ok(tokens) => tokens
            .iter()
            .map(|t| match t {
                FormatToken::Literal(s) => s.clone(),
                FormatToken::Placeholder(spec) => render_spec(n, spec, settings, color),
            })
            .collect(),
        Err(e) => format!("<format error: {e}>"),
    }
}

/// Validate a format string, returning a human-readable error on failure.
/// Used by the config layer to reject bad values eagerly.
pub fn validate_format(s: &str) -> Result<(), String> {
    parse_format_string(s).map(|_| ())
}

// --- parsing ---------------------------------------------------------------

fn parse_format_string(s: &str) -> Result<Vec<FormatToken>, String> {
    let mut tokens = Vec::new();
    let mut lit = String::new();
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '{' if chars.peek() == Some(&'{') => {
                chars.next();
                lit.push('{');
            }
            '}' if chars.peek() == Some(&'}') => {
                chars.next();
                lit.push('}');
            }
            '}' => return Err("unmatched '}' (write '}}' for a literal brace)".into()),
            '{' => {
                let mut inner = String::new();
                let mut closed = false;
                for c2 in chars.by_ref() {
                    if c2 == '}' {
                        closed = true;
                        break;
                    }
                    inner.push(c2);
                }
                if !closed {
                    return Err("unclosed '{' in format string".into());
                }
                if !lit.is_empty() {
                    tokens.push(FormatToken::Literal(std::mem::take(&mut lit)));
                }
                tokens.push(FormatToken::Placeholder(parse_spec(&inner)?));
            }
            _ => lit.push(c),
        }
    }
    if !lit.is_empty() {
        tokens.push(FormatToken::Literal(lit));
    }
    Ok(tokens)
}

fn parse_spec(inner: &str) -> Result<FormatSpec, String> {
    let (kind_str, rest) = match inner.split_once(':') {
        Some((k, r)) => (k, Some(r)),
        None => (inner, None),
    };
    let kind = match kind_str {
        "decimal" => FormatKind::Decimal,
        "fraction" => FormatKind::Fraction,
        other => return Err(format!("unknown placeholder type '{other}'")),
    };
    let mut spec = FormatSpec::new(kind);

    let Some(rest) = rest else {
        return Ok(spec);
    };

    // `rest` is `flags[:base]`; flags never contain ':', so at most one split.
    let (flags, base_str) = match rest.split_once(':') {
        Some((f, b)) => (f, Some(b)),
        None => (rest, None),
    };
    if let Some(b) = base_str {
        if b.contains(':') {
            return Err("too many ':' in format placeholder".into());
        }
        if !b.is_empty() {
            spec.base = parse_base(b)?;
        }
    }
    parse_flags(flags, &mut spec)?;

    if spec.scientific && spec.kind == FormatKind::Fraction {
        return Err("scientific notation ('e') is not valid for a fraction".into());
    }
    Ok(spec)
}

fn parse_base(s: &str) -> Result<u32, String> {
    let base: u32 = s
        .parse()
        .map_err(|_| format!("'{s}' is not a valid base"))?;
    if (2..=36).contains(&base) {
        Ok(base)
    } else {
        Err(format!("base must be between 2 and 36, got {base}"))
    }
}

fn parse_flags(flags: &str, spec: &mut FormatSpec) -> Result<(), String> {
    let ch: Vec<char> = flags.chars().collect();
    let mut i = 0;

    // Optional `[fill]align`: a fill char is recognised only when immediately
    // followed by an alignment char, which disambiguates e.g. `U#` (uppercase
    // flag) from `U>10` (fill `U`, right-aligned, width 10).
    if i + 1 < ch.len() && is_align(ch[i + 1]) {
        spec.fill = ch[i];
        spec.align = Some(align_of(ch[i + 1]));
        i += 2;
    } else if i < ch.len() && is_align(ch[i]) {
        spec.align = Some(align_of(ch[i]));
        i += 1;
    }

    // Optional width: digits in the prefix position.
    let mut width = 0usize;
    let mut saw_width = false;
    while i < ch.len() && ch[i].is_ascii_digit() {
        saw_width = true;
        width = width * 10 + ch[i].to_digit(10).unwrap() as usize;
        i += 1;
    }
    if saw_width {
        spec.width = width;
    }

    // Remaining single-char flags, order-independent.
    while i < ch.len() {
        match ch[i] {
            '+' => spec.sign = true,
            '#' => spec.prefix = true,
            'U' => spec.uppercase = true,
            '~' => spec.simplify = true,
            'e' => spec.scientific = true,
            '@' => spec.annotate = true,
            '.' => {
                let mut p = 0usize;
                let mut saw = false;
                while i + 1 < ch.len() && ch[i + 1].is_ascii_digit() {
                    saw = true;
                    p = p * 10 + ch[i + 1].to_digit(10).unwrap() as usize;
                    i += 1;
                }
                if !saw {
                    return Err("precision '.' must be followed by digits".into());
                }
                spec.precision = Some(p);
            }
            other => return Err(format!("unknown format flag '{other}'")),
        }
        i += 1;
    }
    Ok(())
}

fn is_align(c: char) -> bool {
    c == '<' || c == '>'
}

fn align_of(c: char) -> Align {
    if c == '<' { Align::Left } else { Align::Right }
}

// --- rendering -------------------------------------------------------------

/// A rendered value: the text, and whether that text *is* the value rather than
/// a rounded stand-in for it. Only the `@` marker consults `exact`.
struct Rendered {
    text: String,
    exact: bool,
}

fn render_spec(n: &Number, spec: &FormatSpec, settings: &Settings, color: bool) -> String {
    let r = n.rational();
    let rendered = match spec.kind {
        FormatKind::Decimal => render_decimal(r, spec, n.is_exact(), settings),
        FormatKind::Fraction => render_fraction(r, spec),
    };
    let padded = pad(rendered.text, spec);
    if !spec.annotate {
        return padded;
    }
    // The marker describes the printed text: an exact value that had to be
    // rounded to fit is no more exact than an approximation.
    let marker = if n.is_exact() && rendered.exact {
        "="
    } else {
        "~"
    };
    let marker = if color {
        crate::highlight::grey(marker)
    } else {
        marker.to_string()
    };
    format!("{marker} {padded}")
}

fn pad(s: String, spec: &FormatSpec) -> String {
    let len = s.chars().count();
    if len >= spec.width {
        return s;
    }
    let padding: String = std::iter::repeat_n(spec.fill, spec.width - len).collect();
    match spec.align.unwrap_or(Align::Right) {
        Align::Left => format!("{s}{padding}"),
        Align::Right => format!("{padding}{s}"),
    }
}

fn render_decimal(
    r: &BigRational,
    spec: &FormatSpec,
    is_exact: bool,
    settings: &Settings,
) -> Rendered {
    // An explicit `.N` is literal: exactly N digits, trimmed only with `~`.
    // Omitting precision gives the arbitrary-precision default: exact values
    // with a finite expansion are shown in full, everything else is capped at
    // the digits the working `precision` justifies (and always trimmed).
    let places = match spec.precision {
        Some(p) => p,
        None => auto_places(r, is_exact, spec, settings),
    };
    let trim = spec.simplify || spec.precision.is_none();
    if spec.scientific {
        format_scientific(
            r,
            spec.base,
            places,
            trim,
            spec.prefix,
            spec.uppercase,
            spec.sign,
        )
    } else {
        format_classic(
            r,
            spec.base,
            places,
            trim,
            spec.prefix,
            spec.uppercase,
            spec.sign,
        )
    }
}

fn render_fraction(r: &BigRational, spec: &FormatSpec) -> Rendered {
    let (num, den) = match spec.precision {
        Some(p) => round_fraction_sig(r.numer(), r.denom(), p, spec.base),
        None => (r.numer().clone(), r.denom().clone()),
    };
    // Significant-digit rounding can change the value; reducing never does.
    let exact = BigRational::new(num.clone(), den.clone()) == *r;
    let (num, den) = if spec.simplify {
        // `BigRational::new` reduces and keeps the denominator positive.
        let q = BigRational::new(num, den);
        (q.numer().clone(), q.denom().clone())
    } else {
        (num, den)
    };
    let n = format_integer(&num, spec.base, spec.prefix, spec.uppercase, spec.sign);
    let d = format_integer(&den, spec.base, spec.prefix, spec.uppercase, false);
    Rendered {
        text: format!("{n}/{d}"),
        exact,
    }
}

/// Fractional-digit count for a `{decimal}` with no explicit precision.
///
/// An exact value whose decimal expansion *terminates* in the target base is
/// shown in full (so `10**-30` shows all 30 places); everything else — repeating
/// exact fractions and approximations alike — is capped at the digits the
/// working `precision` supports. Scientific notation always uses the cap and
/// lets trailing-zero trimming shorten terminating mantissas.
fn auto_places(r: &BigRational, is_exact: bool, spec: &FormatSpec, settings: &Settings) -> usize {
    let cap = precision_decimals(settings.precision, spec.base);
    if !spec.scientific
        && is_exact
        && let Some(k) = terminating_places(r.denom(), spec.base)
    {
        return k;
    }
    cap
}

/// The number of fractional base-digits the working `precision` (in bits)
/// justifies, less a two-digit guard so approximations do not print the
/// binary-rounding noise past their true precision.
///
/// This is a heuristic, not exact rounding: the very last shown digit of an
/// approximation can still be off by one near a rounding boundary. Eliminating
/// that needs Ziv-style adaptive rounding (see the precision notes in
/// `CLAUDE.md`); the plumbing is in place for it.
fn precision_decimals(precision: usize, base: u32) -> usize {
    let digits = precision as f64 / f64::from(base).log2();
    (digits.floor() as usize).saturating_sub(2)
}

/// The number of fractional digits in the exact `base` expansion of `1/denom`,
/// or `None` if it never terminates. A fraction terminates in base `B` iff the
/// (reduced) denominator's only prime factors also divide `B`.
fn terminating_places(denom: &BigInt, base: u32) -> Option<usize> {
    let mut d = denom.magnitude().clone();
    let base = BigUint::from(base);
    let one = BigUint::from(1u32);
    let mut places = 0;
    // Each step strips the primes `denom` shares with `base`; `d` shrinks
    // strictly, so this terminates. `places` counts the powers of `base` needed.
    while d != one {
        let g = d.gcd(&base);
        if g == one {
            return None;
        }
        d /= g;
        places += 1;
    }
    Some(places)
}

/// Prefix for a non-decimal base, or empty.
fn base_prefix(base: u32) -> &'static str {
    match base {
        2 => "0b",
        8 => "0o",
        16 => "0x",
        _ => "",
    }
}

/// Digits of a non-negative magnitude in `base`, optionally uppercased.
fn radix_digits(mag: &BigUint, base: u32, uppercase: bool) -> String {
    let d = mag.to_str_radix(base);
    if uppercase { d.to_ascii_uppercase() } else { d }
}

/// Render a signed integer in `base`: `{sign}{prefix}{digits}`.
fn format_integer(i: &BigInt, base: u32, prefix: bool, uppercase: bool, sign: bool) -> String {
    let s = sign_str(i.is_negative(), sign);
    let pre = if prefix { base_prefix(base) } else { "" };
    let digits = radix_digits(i.magnitude(), base, uppercase);
    format!("{s}{pre}{digits}")
}

/// The leading sign: `-` when negative, `+` when forced on a non-negative.
fn sign_str(negative: bool, force: bool) -> &'static str {
    if negative {
        "-"
    } else if force {
        "+"
    } else {
        ""
    }
}

/// Render a rational in positional notation with `places` fractional digits.
fn format_classic(
    r: &BigRational,
    base: u32,
    places: usize,
    trim: bool,
    prefix: bool,
    uppercase: bool,
    sign: bool,
) -> Rendered {
    let negative = r.is_negative();
    let num = r.numer().magnitude().clone();
    let den = r.denom().magnitude().clone();

    // rounded = round(value * base^places), as an integer. The digits are the
    // exact value exactly when that scaling divides evenly.
    let scale = pow_base(base, places);
    let scaled = BigInt::from(num) * &scale;
    let den = BigInt::from(den);
    let exact = (&scaled % &den).is_zero();
    let rounded = round_div(scaled, &den);

    let int_part = &rounded / &scale;
    let frac_part = &rounded % &scale;

    let mut out = String::new();
    out.push_str(sign_str(negative && !rounded.is_zero(), sign));
    if prefix {
        out.push_str(base_prefix(base));
    }
    out.push_str(&radix_digits(int_part.magnitude(), base, uppercase));
    if places > 0 {
        // Zero-pad the fractional digits to the full width, then optionally trim.
        let mut frac = radix_digits(frac_part.magnitude(), base, uppercase);
        if frac.len() < places {
            frac = "0".repeat(places - frac.len()) + &frac;
        }
        if trim {
            let trimmed = frac.trim_end_matches('0');
            frac.truncate(trimmed.len());
        }
        if !frac.is_empty() {
            out.push('.');
            out.push_str(&frac);
        }
    }
    Rendered { text: out, exact }
}

/// Render a rational in scientific notation. Base 10 uses `d.ddde±n`; other
/// bases use `mantissa × base^exp` (base/exp in decimal).
fn format_scientific(
    r: &BigRational,
    base: u32,
    places: usize,
    trim: bool,
    prefix: bool,
    uppercase: bool,
    sign: bool,
) -> Rendered {
    if r.is_zero() {
        return Rendered {
            text: "0".to_string(),
            exact: true,
        };
    }
    let negative = r.is_negative();
    let num = BigInt::from(r.numer().magnitude().clone());
    let den = BigInt::from(r.denom().magnitude().clone());

    let mut exp = base_exponent(&num, &den, base);

    // mantissa = round(value * base^(places - exp)); positive, ~places+1 digits.
    // As in `format_classic`, an evenly dividing scaling means no rounding.
    let shift = places as i64 - exp;
    let (scaled_num, scaled_den) = if shift >= 0 {
        (&num * pow_base(base, shift as usize), den)
    } else {
        (num, &den * pow_base(base, (-shift) as usize))
    };
    let exact = (&scaled_num % &scaled_den).is_zero();
    let mut mantissa = round_div(scaled_num, &scaled_den);

    // Rounding may carry into an extra digit (9.99 -> 10.0); renormalise.
    let upper = pow_base(base, places + 1);
    if mantissa >= upper {
        mantissa /= BigInt::from(base);
        exp += 1;
    }

    let digits = radix_digits(mantissa.magnitude(), base, uppercase);
    let (first, rest) = digits.split_at(1);
    let mut rest = rest.to_string();
    if trim {
        let trimmed = rest.trim_end_matches('0');
        rest.truncate(trimmed.len());
    }

    let s = sign_str(negative, sign);
    let pre = if prefix { base_prefix(base) } else { "" };
    let mantissa_str = if rest.is_empty() {
        format!("{s}{pre}{first}")
    } else {
        format!("{s}{pre}{first}.{rest}")
    };
    let text = if base == 10 {
        format!("{mantissa_str}e{exp}")
    } else {
        format!("{mantissa_str} × {base}^{exp}")
    };
    Rendered { text, exact }
}

/// `floor(log_base(num/den))` for positive `num`, `den` (num non-zero).
fn base_exponent(num: &BigInt, den: &BigInt, base: u32) -> i64 {
    // Start from the digit-length difference, then correct by at most a step.
    let mut e = num.magnitude().to_str_radix(base).len() as i64
        - den.magnitude().to_str_radix(base).len() as i64;
    while !ge_pow(num, den, base, e) {
        e -= 1;
    }
    while ge_pow(num, den, base, e + 1) {
        e += 1;
    }
    e
}

/// Whether `num/den >= base^e`.
fn ge_pow(num: &BigInt, den: &BigInt, base: u32, e: i64) -> bool {
    if e >= 0 {
        *num >= den * pow_base(base, e as usize)
    } else {
        num * pow_base(base, (-e) as usize) >= *den
    }
}

/// Round numerator and denominator each to `n` significant base-digits, then
/// cancel the shared power of `base`. Preserves the numerator's sign.
fn round_fraction_sig(num: &BigInt, den: &BigInt, n: usize, base: u32) -> (BigInt, BigInt) {
    let negative = num.is_negative();
    let (mn, en) = sig_round(&num.abs(), n, base);
    let (md, ed) = sig_round(den, n, base);
    let shared = en.min(ed);
    let mut rn = mn * pow_base(base, en - shared);
    let rd = md * pow_base(base, ed - shared);
    if negative {
        rn = -rn;
    }
    (rn, rd)
}

/// Round a non-negative integer to `n` significant base-digits, returning the
/// mantissa and the power of `base` it was scaled down by (`x ≈ mantissa·baseᵉ`).
fn sig_round(x: &BigInt, n: usize, base: u32) -> (BigInt, usize) {
    if x.is_zero() {
        return (BigInt::zero(), 0);
    }
    let digits = x.magnitude().to_str_radix(base).len();
    if digits <= n {
        return (x.clone(), 0);
    }
    let mut e = digits - n;
    let mut m = round_div(x.clone(), &pow_base(base, e));
    // Rounding up can add a digit (e.g. 999 -> 1000); shift it back out.
    if m.magnitude().to_str_radix(base).len() > n {
        m /= BigInt::from(base);
        e += 1;
    }
    (m, e)
}

fn pow_base(base: u32, k: usize) -> BigInt {
    pow(BigInt::from(base), k)
}

/// Round `numer / denom` to the nearest integer (ties rounded up). Both inputs
/// must be non-negative.
fn round_div(numer: BigInt, denom: &BigInt) -> BigInt {
    (numer * 2 + denom) / (denom * 2)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fmt(n: &Number, format: &str) -> String {
        let s = Settings {
            output_format: format.to_string(),
            ..Settings::default()
        };
        format_number(n, &s, false)
    }

    fn ex(n: i64, d: i64) -> Number {
        Number::Exact(BigRational::new(BigInt::from(n), BigInt::from(d)))
    }

    fn ap(n: i64, d: i64) -> Number {
        Number::Approx(BigRational::new(BigInt::from(n), BigInt::from(d)))
    }

    #[test]
    fn default_decimal_shows_terminating_in_full() {
        // Exact, finite decimals print every digit regardless of precision.
        assert_eq!(fmt(&ex(1, 8), "{decimal}"), "0.125");
        assert_eq!(fmt(&ex(1, 2), "{decimal}"), "0.5");
        assert_eq!(fmt(&Number::integer(255), "{decimal}"), "255");
        // 10^-18 needs 18 places — more than the precision cap — yet shows fully.
        assert_eq!(
            fmt(&ex(1, 1_000_000_000_000_000_000), "{decimal}"),
            "0.000000000000000001"
        );
    }

    #[test]
    fn default_decimal_caps_non_terminating() {
        // Repeating exact fractions and approximations are capped at the digits
        // the working precision (64 bits ≈ 17 here) justifies.
        assert_eq!(fmt(&ex(1, 3), "{decimal}"), "0.33333333333333333");
        assert_eq!(fmt(&ap(1, 3), "{decimal}"), "0.33333333333333333");
    }

    #[test]
    fn terminating_places_detection() {
        assert_eq!(terminating_places(&BigInt::from(8), 10), Some(3)); // 0.125
        assert_eq!(terminating_places(&BigInt::from(20), 10), Some(2)); // 0.05
        assert_eq!(terminating_places(&BigInt::from(1), 10), Some(0)); // integer
        assert_eq!(terminating_places(&BigInt::from(3), 10), None); // 0.333...
        assert_eq!(terminating_places(&BigInt::from(6), 10), None); // 0.1666...
        assert_eq!(terminating_places(&BigInt::from(8), 2), Some(3)); // 0.001 in base 2
    }

    #[test]
    fn integers_in_bases() {
        assert_eq!(fmt(&Number::integer(255), "{decimal}"), "255");
        assert_eq!(fmt(&Number::integer(255), "{decimal:#:16}"), "0xff");
        assert_eq!(fmt(&Number::integer(255), "{decimal:#U:16}"), "0xFF");
        assert_eq!(fmt(&Number::integer(-255), "{decimal:#:16}"), "-0xff");
        assert_eq!(fmt(&Number::integer(10), "{decimal::2}"), "1010");
    }

    #[test]
    fn explicit_decimal_is_literal_for_integers() {
        // No integer special-case: precision is honoured unless trimmed.
        assert_eq!(fmt(&Number::integer(255), "{decimal:.6}"), "255.000000");
        assert_eq!(fmt(&Number::integer(255), "{decimal:.6~}"), "255");
    }

    #[test]
    fn decimal_rounding_and_trimming() {
        assert_eq!(fmt(&ex(2, 3), "{decimal:.4}"), "0.6667");
        assert_eq!(fmt(&ex(1, 2), "{decimal:.4~}"), "0.5");
        assert_eq!(fmt(&ex(1, 2), "{decimal:.4}"), "0.5000");
    }

    #[test]
    fn force_sign() {
        assert_eq!(fmt(&ex(1, 3), "{decimal:+.3}"), "+0.333");
        assert_eq!(fmt(&ex(-1, 3), "{decimal:+.3}"), "-0.333");
        assert_eq!(fmt(&Number::integer(255), "{decimal:+.3}"), "+255.000");
    }

    #[test]
    fn fraction_basic_and_integer() {
        assert_eq!(fmt(&ex(1, 3), "{fraction}"), "1/3");
        assert_eq!(fmt(&Number::integer(255), "{fraction}"), "255/1");
        assert_eq!(fmt(&ex(1, 255), "{fraction:#:16}"), "0x1/0xff");
    }

    #[test]
    fn fraction_significant_digit_rounding() {
        assert_eq!(fmt(&ex(3001, 3000), "{fraction:.3}"), "300/300");
        assert_eq!(fmt(&ex(3001, 3000), "{fraction:.3~}"), "1/1");
        assert_eq!(fmt(&ex(1, 3), "{fraction:.3}"), "1/3");
        assert_eq!(fmt(&ex(22, 7), "{fraction:.3}"), "22/7");
    }

    #[test]
    fn scientific_base_ten() {
        assert_eq!(fmt(&ex(12345, 10), "{decimal:e.4}"), "1.2345e3");
        assert_eq!(fmt(&ex(15, 10000), "{decimal:e.4~}"), "1.5e-3");
        // Carry on rounding: 9.9999... -> stays within places.
        assert_eq!(fmt(&ex(9999, 1000), "{decimal:e.3~}"), "9.999e0");
    }

    #[test]
    fn scientific_other_base() {
        // 1/3 in hex is 0.5555..., normalised to 5.5555 × 16^-1.
        assert_eq!(fmt(&ex(1, 3), "{decimal:e.4:16}"), "5.5555 × 16^-1");
        assert_eq!(fmt(&ex(1, 3), "{decimal:e.4U:16}"), "5.5555 × 16^-1");
    }

    #[test]
    fn width_and_alignment() {
        assert_eq!(fmt(&Number::integer(7), "{decimal:4}"), "   7");
        assert_eq!(fmt(&Number::integer(7), "{decimal:<4}"), "7   ");
        assert_eq!(fmt(&Number::integer(7), "{decimal:*>4}"), "***7");
        // '0' fill: recognised as fill because '>' follows.
        assert_eq!(fmt(&Number::integer(7), "{decimal:0>4}"), "0007");
    }

    #[test]
    fn literals_and_multiple_placeholders() {
        assert_eq!(
            fmt(&Number::integer(255), "{decimal} = {decimal:#:16}"),
            "255 = 0xff"
        );
        assert_eq!(fmt(&Number::integer(1), "{{literal}}"), "{literal}");
    }

    /// The marker a `@` placeholder prints, for cases whose digits are too long
    /// to spell out.
    fn marker(n: &Number, format: &str) -> String {
        fmt(n, format).split(' ').next().unwrap().to_string()
    }

    #[test]
    fn annotation_marks_the_printed_text() {
        // Exact and shown in full.
        assert_eq!(fmt(&ex(1, 8), "{decimal:@}"), "= 0.125");
        assert_eq!(fmt(&Number::integer(255), "{decimal:@}"), "= 255");
        // Exact but capped: the digits only approximate 1/3.
        assert_eq!(fmt(&ex(1, 3), "{decimal:@}"), "~ 0.33333333333333333");
        // An approximation is never exact, however short it prints.
        assert_eq!(fmt(&ap(1, 2), "{decimal:@}"), "~ 0.5");
    }

    #[test]
    fn annotation_follows_the_base() {
        // 1/3 repeats in base 10 but terminates in base 3.
        assert_eq!(marker(&ex(1, 3), "{decimal:@}"), "~");
        assert_eq!(fmt(&ex(1, 3), "{decimal:@:3}"), "= 0.1");
        // 0.1 is the other way round.
        assert_eq!(fmt(&ex(1, 10), "{decimal:@}"), "= 0.1");
        assert_eq!(marker(&ex(1, 10), "{decimal:@:2}"), "~");
    }

    #[test]
    fn annotation_follows_the_rounding() {
        assert_eq!(fmt(&ex(1, 4), "{decimal:.2@}"), "= 0.25");
        assert_eq!(fmt(&ex(1, 3), "{decimal:.2@}"), "~ 0.33");
        // Trailing zeros are trimmed, not rounded away.
        assert_eq!(fmt(&ex(1, 2), "{decimal:.4@~}"), "= 0.5");
        // Scientific notation reports the same way.
        assert_eq!(fmt(&ex(12345, 10), "{decimal:e.4@}"), "= 1.2345e3");
        assert_eq!(fmt(&ex(1, 3), "{decimal:e.4@}"), "~ 3.3333e-1");
        assert_eq!(fmt(&Number::integer(0), "{decimal:e@}"), "= 0");
    }

    #[test]
    fn annotation_on_fractions() {
        // A fraction with no rounding always shows the value exactly...
        assert_eq!(fmt(&ex(1, 3), "{fraction:@}"), "= 1/3");
        // ...but it cannot make an approximation exact.
        assert_eq!(fmt(&ap(1, 3), "{fraction:@}"), "~ 1/3");
        // Significant-digit rounding is reported.
        assert_eq!(fmt(&ex(22, 7), "{fraction:.3@}"), "= 22/7");
        assert_eq!(fmt(&ex(3001, 3000), "{fraction:.3@}"), "~ 300/300");
    }

    #[test]
    fn annotation_sits_outside_the_width() {
        // The marker is a prefix, so padded values still line up on the digits.
        assert_eq!(fmt(&Number::integer(7), "{decimal:4@}"), "=    7");
        assert_eq!(fmt(&Number::integer(7), "{decimal:<4@}"), "= 7   ");
    }

    #[test]
    fn parse_errors() {
        assert!(validate_format("{bogus}").is_err());
        assert!(validate_format("{decimal:z}").is_err());
        assert!(validate_format("{decimal:.}").is_err());
        assert!(validate_format("{fraction:e}").is_err());
        assert!(validate_format("{decimal::99}").is_err());
        assert!(validate_format("{decimal").is_err());
        assert!(validate_format("oops}").is_err());
        assert!(validate_format("{decimal:.12~}").is_ok());
        assert!(validate_format("{decimal:@}").is_ok());
        assert!(validate_format("{fraction:@}").is_ok());
        assert!(validate_format("{decimal:>6.2@:16}").is_ok());
        assert!(validate_format("{decimal} | {fraction}").is_ok());
    }
}
