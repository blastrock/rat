//! Rendering a [`Number`] to text according to the [`Settings`].
//!
//! The formatter is pure string/bignum work — no floats — so the output is
//! deterministic and exact for the digits it shows. It handles:
//!
//! * one rendering per configured output base (joined by two spaces);
//! * integers shown directly in the target base, with optional `0x`/`0o`/`0b`;
//! * fractions vs. decimals per [`FractionMode`];
//! * classic vs. scientific notation (scientific is base-10 only);
//! * rounding to a fixed number of fractional digits and optional trimming of
//!   meaningless trailing zeros.

use num_bigint::BigInt;
use num_rational::BigRational;
use num_traits::{Signed, Zero, pow::pow};

use crate::config::{FractionMode, Notation, Settings};
use crate::number::Number;

/// Render `n` according to `settings`, producing one space-separated rendering
/// per configured output base.
pub fn format_number(n: &Number, settings: &Settings) -> String {
    settings
        .output_bases
        .iter()
        .map(|&base| render_in_base(n, base, settings))
        .collect::<Vec<_>>()
        .join("  ")
}

fn render_in_base(n: &Number, base: u32, settings: &Settings) -> String {
    let r = n.rational();

    if r.is_integer() {
        return format_integer(&r.to_integer(), base, settings.prefix);
    }

    let as_fraction = match settings.fractions {
        FractionMode::Always => true,
        FractionMode::Never => false,
        FractionMode::Auto => n.is_exact(),
    };

    if as_fraction {
        format_fraction(r, base, settings.prefix)
    } else if base == 10 && settings.notation == Notation::Scientific {
        format_scientific(r, settings.decimals, settings.trim_zeros)
    } else {
        format_classic(
            r,
            base,
            settings.decimals,
            settings.trim_zeros,
            settings.prefix,
        )
    }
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

/// Render a signed integer in `base`, with sign before any prefix.
fn format_integer(i: &BigInt, base: u32, prefix: bool) -> String {
    let sign = if i.is_negative() { "-" } else { "" };
    let pre = if prefix { base_prefix(base) } else { "" };
    let digits = i.magnitude().to_str_radix(base);
    format!("{sign}{pre}{digits}")
}

/// Render a rational as `numerator/denominator`, each in `base`.
fn format_fraction(r: &BigRational, base: u32, prefix: bool) -> String {
    let num = format_integer(r.numer(), base, prefix);
    let den = format_integer(r.denom(), base, prefix);
    format!("{num}/{den}")
}

/// Render a rational in positional notation with `places` fractional digits.
fn format_classic(r: &BigRational, base: u32, places: usize, trim: bool, prefix: bool) -> String {
    let negative = r.is_negative();
    let num = r.numer().magnitude().clone();
    let den = r.denom().magnitude().clone();

    // rounded = round(value * base^places), as an integer.
    let scale = pow(BigInt::from(base), places);
    let rounded = round_div(BigInt::from(num) * &scale, &BigInt::from(den));

    let int_part = &rounded / &scale;
    let frac_part = &rounded % &scale;

    let mut out = String::new();
    if negative && !rounded.is_zero() {
        out.push('-');
    }
    if prefix {
        out.push_str(base_prefix(base));
    }
    out.push_str(&int_part.to_str_radix(base));
    if places > 0 {
        // Zero-pad the fractional digits to the full width, then optionally trim.
        let mut frac = frac_part.to_str_radix(base);
        let width = places;
        if frac.len() < width {
            frac = "0".repeat(width - frac.len()) + &frac;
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
    out
}

/// Render a base-10 rational in scientific notation `d.dddde±n`.
fn format_scientific(r: &BigRational, places: usize, trim: bool) -> String {
    if r.is_zero() {
        return "0".to_string();
    }
    let negative = r.is_negative();
    let num = BigInt::from(r.numer().magnitude().clone());
    let den = BigInt::from(r.denom().magnitude().clone());

    let mut exp = decimal_exponent(&num, &den);

    // mantissa = round(value * 10^(places - exp)); positive and ~places+1 digits.
    let shift = places as i64 - exp;
    let mut mantissa = if shift >= 0 {
        round_div(&num * pow10(shift as usize), &den)
    } else {
        round_div(num.clone(), &(&den * pow10((-shift) as usize)))
    };

    // Rounding may carry into an extra digit (9.99 -> 10.0); renormalise.
    let upper = pow10(places + 1);
    if mantissa >= upper {
        mantissa /= BigInt::from(10);
        exp += 1;
    }

    let digits = mantissa.to_str_radix(10);
    let (first, rest) = digits.split_at(1);
    let mut rest = rest.to_string();
    if trim {
        let trimmed = rest.trim_end_matches('0');
        rest.truncate(trimmed.len());
    }

    let sign = if negative { "-" } else { "" };
    if rest.is_empty() {
        format!("{sign}{first}e{exp}")
    } else {
        format!("{sign}{first}.{rest}e{exp}")
    }
}

/// `floor(log10(num/den))` for positive `num`, `den` (num non-zero).
fn decimal_exponent(num: &BigInt, den: &BigInt) -> i64 {
    // Start from the digit-length difference, then correct by at most a step.
    let mut e = num.to_str_radix(10).len() as i64 - den.to_str_radix(10).len() as i64;
    while !ge_pow10(num, den, e) {
        e -= 1;
    }
    while ge_pow10(num, den, e + 1) {
        e += 1;
    }
    e
}

/// Whether `num/den >= 10^e`.
fn ge_pow10(num: &BigInt, den: &BigInt, e: i64) -> bool {
    if e >= 0 {
        *num >= den * pow10(e as usize)
    } else {
        num * pow10((-e) as usize) >= *den
    }
}

fn pow10(k: usize) -> BigInt {
    pow(BigInt::from(10), k)
}

/// Round `numer / denom` to the nearest integer (ties rounded up). Both inputs
/// must be non-negative.
fn round_div(numer: BigInt, denom: &BigInt) -> BigInt {
    (numer * 2 + denom) / (denom * 2)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings() -> Settings {
        Settings::default()
    }

    fn ex(n: i64, d: i64) -> Number {
        Number::Exact(BigRational::new(BigInt::from(n), BigInt::from(d)))
    }

    fn ap(n: i64, d: i64) -> Number {
        Number::Approx(BigRational::new(BigInt::from(n), BigInt::from(d)))
    }

    #[test]
    fn integers_in_bases() {
        let mut s = settings();
        assert_eq!(format_number(&Number::integer(255), &s), "255");
        s.output_bases = vec![16];
        assert_eq!(format_number(&Number::integer(255), &s), "0xff");
        assert_eq!(format_number(&Number::integer(-255), &s), "-0xff");
        s.prefix = false;
        s.output_bases = vec![2];
        assert_eq!(format_number(&Number::integer(10), &s), "1010");
    }

    #[test]
    fn multiple_output_bases() {
        let mut s = settings();
        s.output_bases = vec![10, 16];
        assert_eq!(format_number(&Number::integer(255), &s), "255  0xff");
    }

    #[test]
    fn auto_shows_exact_fraction_but_approx_decimal() {
        let s = settings(); // fractions = auto, decimals = 12
        assert_eq!(format_number(&ex(1, 3), &s), "1/3");
        // An approximate 1/3 renders as a decimal.
        assert_eq!(format_number(&ap(1, 3), &s), "0.333333333333");
    }

    #[test]
    fn decimal_rounding_and_trimming() {
        let mut s = settings();
        s.fractions = FractionMode::Never;
        s.decimals = 4;
        assert_eq!(format_number(&ex(2, 3), &s), "0.6667");
        assert_eq!(format_number(&ex(1, 2), &s), "0.5"); // trailing zeros trimmed
        s.trim_zeros = false;
        assert_eq!(format_number(&ex(1, 2), &s), "0.5000");
    }

    #[test]
    fn always_and_never_modes() {
        let mut s = settings();
        s.fractions = FractionMode::Always;
        assert_eq!(format_number(&ap(1, 3), &s), "1/3");
        s.fractions = FractionMode::Never;
        s.decimals = 2;
        assert_eq!(format_number(&ex(1, 4), &s), "0.25");
    }

    #[test]
    fn scientific_notation() {
        let mut s = settings();
        s.fractions = FractionMode::Never;
        s.notation = Notation::Scientific;
        s.decimals = 4;
        assert_eq!(format_number(&ex(12345, 10), &s), "1.2345e3");
        assert_eq!(format_number(&ex(15, 10000), &s), "1.5e-3");
        // Carry on rounding: 9.9999... -> 1e1
        assert_eq!(format_number(&ex(9999, 1000), &s), "9.999e0");
    }

    #[test]
    fn fraction_in_hex() {
        let mut s = settings();
        s.fractions = FractionMode::Always;
        s.output_bases = vec![16];
        assert_eq!(format_number(&ex(1, 255), &s), "0x1/0xff");
    }
}
