//! Built-in functions and constants.
//!
//! Functions fall into three groups:
//!
//! * **Exact** functions that work directly on rationals and never lose
//!   precision: `floor`, `ceil`, `round`, `trunc`, `abs`, `gcd`, `lcm`, `fact`.
//! * **Roots** (`sqrt`, `cbrt`) which stay exact when the operand is a perfect
//!   power and otherwise fall back to the float kernel.
//! * **Transcendental** functions (`sin`, `ln`, `exp`, …) which are always
//!   computed with [`astro-float`](astro_float) at the working precision and
//!   returned as [`Number::Approx`].
//!
//! Everything is reachable through [`call`]; the evaluator does not need to know
//! the individual functions.

use astro_float::{BigFloat, Consts, RoundingMode};
use num_bigint::BigInt;
use num_integer::Integer;
use num_rational::BigRational;
use num_traits::{Signed, pow::pow};

use crate::error::{Error, Result};
use crate::number::{Number, ROUND};

/// Names of all callable functions, for help text and highlighting.
pub const FUNCTIONS: &[&str] = &[
    "abs", "floor", "ceil", "round", "trunc", "sqrt", "cbrt", "exp", "ln", "log", "log2", "log10",
    "sin", "cos", "tan", "asin", "acos", "atan", "sinh", "cosh", "tanh", "gcd", "lcm", "fact",
    "min", "max",
];

/// Names of all built-in constants, for help text and highlighting.
pub const CONSTANTS: &[&str] = &["pi", "e", "tau", "phi"];

/// Whether `name` is a built-in function.
pub fn is_function(name: &str) -> bool {
    FUNCTIONS.contains(&name)
}

/// Whether `name` is a built-in constant.
pub fn is_constant(name: &str) -> bool {
    CONSTANTS.contains(&name)
}

/// Evaluate the built-in constant `name` at `prec` bits, or `None` if `name` is
/// not a constant.
pub fn constant(name: &str, prec: usize, cc: &mut Consts) -> Option<Number> {
    let bf = match name {
        "pi" => cc.pi(prec, ROUND),
        "e" => cc.e(prec, ROUND),
        "tau" => cc
            .pi(prec, ROUND)
            .mul(&BigFloat::from_word(2, prec), prec, ROUND),
        "phi" => {
            // (1 + sqrt(5)) / 2
            let five = BigFloat::from_word(5, prec);
            let root = five.sqrt(prec, ROUND);
            let sum = root.add(&BigFloat::from_word(1, prec), prec, ROUND);
            sum.div(&BigFloat::from_word(2, prec), prec, ROUND)
        }
        _ => return None,
    };
    Some(Number::from_bigfloat(&bf).expect("constants are finite"))
}

/// Call function `name` with `args`, at working precision `prec`.
pub fn call(name: &str, args: &[Number], prec: usize, cc: &mut Consts) -> Result<Number> {
    match name {
        // --- Exact, rational-only ----------------------------------------
        "abs" => Ok(unary(name, args)?.abs()),
        "floor" => map_rational(name, args, |r| r.floor()),
        "ceil" => map_rational(name, args, |r| r.ceil()),
        "round" => map_rational(name, args, |r| r.round()),
        "trunc" => map_rational(name, args, |r| r.trunc()),
        "gcd" => int_binary(name, args, |a, b| a.gcd(&b)),
        "lcm" => int_binary(name, args, |a, b| a.lcm(&b)),
        "fact" => factorial(args),
        "min" => fold_compare(name, args, std::cmp::Ordering::Greater),
        "max" => fold_compare(name, args, std::cmp::Ordering::Less),

        // --- Roots (exact when possible) ---------------------------------
        "sqrt" => sqrt(unary(name, args)?, prec, cc),
        "cbrt" => cbrt(unary(name, args)?, prec, cc),

        // --- Transcendental (always Approx) ------------------------------
        "exp" => float1(name, args, prec, cc, |x, p, rm, c| x.exp(p, rm, c)),
        "ln" => float1(name, args, prec, cc, |x, p, rm, c| x.ln(p, rm, c)),
        "log2" => float1(name, args, prec, cc, |x, p, rm, c| x.log2(p, rm, c)),
        "log10" => float1(name, args, prec, cc, |x, p, rm, c| x.log10(p, rm, c)),
        "sin" => float1(name, args, prec, cc, |x, p, rm, c| x.sin(p, rm, c)),
        "cos" => float1(name, args, prec, cc, |x, p, rm, c| x.cos(p, rm, c)),
        "tan" => float1(name, args, prec, cc, |x, p, rm, c| x.tan(p, rm, c)),
        "asin" => float1(name, args, prec, cc, |x, p, rm, c| x.asin(p, rm, c)),
        "acos" => float1(name, args, prec, cc, |x, p, rm, c| x.acos(p, rm, c)),
        "atan" => float1(name, args, prec, cc, |x, p, rm, c| x.atan(p, rm, c)),
        "sinh" => float1(name, args, prec, cc, |x, p, rm, c| x.sinh(p, rm, c)),
        "cosh" => float1(name, args, prec, cc, |x, p, rm, c| x.cosh(p, rm, c)),
        "tanh" => float1(name, args, prec, cc, |x, p, rm, c| x.tanh(p, rm, c)),
        // log(x, base) = log of x in the given base.
        "log" => log_base(args, prec, cc),

        _ => Err(Error::UnknownFunction(name.to_string())),
    }
}

// --- Arity helpers --------------------------------------------------------

/// Require exactly one argument and return it.
fn unary<'a>(name: &str, args: &'a [Number]) -> Result<&'a Number> {
    match args {
        [a] => Ok(a),
        _ => Err(arity(name, "1 argument", args.len())),
    }
}

/// Require exactly two arguments.
fn binary<'a>(name: &str, args: &'a [Number]) -> Result<(&'a Number, &'a Number)> {
    match args {
        [a, b] => Ok((a, b)),
        _ => Err(arity(name, "2 arguments", args.len())),
    }
}

fn arity(name: &str, expected: &str, got: usize) -> Error {
    Error::Arity {
        name: name.to_string(),
        expected: expected.to_string(),
        got,
    }
}

// --- Tag-preserving construction -----------------------------------------

/// Build a [`Number`] carrying the same exact/approx tag as `like`.
fn like(reference: &Number, value: BigRational) -> Number {
    if reference.is_exact() {
        Number::Exact(value)
    } else {
        Number::Approx(value)
    }
}

/// Build a [`Number`] that is exact only if both references are exact.
fn like2(a: &Number, b: &Number, value: BigRational) -> Number {
    if a.is_exact() && b.is_exact() {
        Number::Exact(value)
    } else {
        Number::Approx(value)
    }
}

// --- Exact rational functions --------------------------------------------

fn map_rational(
    name: &str,
    args: &[Number],
    f: impl Fn(&BigRational) -> BigRational,
) -> Result<Number> {
    let x = unary(name, args)?;
    Ok(like(x, f(x.rational())))
}

fn int_binary(name: &str, args: &[Number], f: impl Fn(BigInt, BigInt) -> BigInt) -> Result<Number> {
    let (x, y) = binary(name, args)?;
    let a = x.require_integer(name)?;
    let b = y.require_integer(name)?;
    Ok(like2(x, y, BigRational::from_integer(f(a, b))))
}

fn factorial(args: &[Number]) -> Result<Number> {
    let x = unary("fact", args)?;
    let n = x.require_integer("fact")?;
    if n.is_negative() {
        return Err(Error::Math(
            "fact() is undefined for negative numbers".into(),
        ));
    }
    // Guard against an unbounded computation from a huge argument.
    let n = n
        .try_into()
        .ok()
        .filter(|&n: &u64| n <= 100_000)
        .ok_or_else(|| Error::Math("fact() argument is too large".into()))?;
    let mut product = BigInt::from(1u8);
    for k in 2..=n {
        product *= BigInt::from(k);
    }
    Ok(like(x, BigRational::from_integer(product)))
}

/// `min`/`max` over one or more arguments. `drop_when` is the ordering of
/// `current` relative to `candidate` that causes `current` to be replaced.
fn fold_compare(name: &str, args: &[Number], drop_when: std::cmp::Ordering) -> Result<Number> {
    let mut best = args
        .first()
        .ok_or_else(|| arity(name, "at least 1 argument", 0))?;
    for candidate in &args[1..] {
        if best.rational().cmp(candidate.rational()) == drop_when {
            best = candidate;
        }
    }
    Ok(best.clone())
}

// --- Roots ----------------------------------------------------------------

fn sqrt(x: &Number, prec: usize, cc: &mut Consts) -> Result<Number> {
    if x.rational().is_negative() {
        return Err(Error::Math("square root of a negative number".into()));
    }
    // Stay exact for perfect squares of exact operands.
    if let Number::Exact(r) = x
        && let Some(root) = perfect_root(r, 2)
    {
        return Ok(Number::Exact(root));
    }
    let bf = x.to_bigfloat(prec, cc).sqrt(prec, ROUND);
    Number::from_bigfloat(&bf)
}

fn cbrt(x: &Number, prec: usize, cc: &mut Consts) -> Result<Number> {
    // Cube root is defined for negatives; work on the magnitude.
    if let Number::Exact(r) = x
        && let Some(root) = perfect_root(&r.abs(), 3)
    {
        let signed = if r.is_negative() { -root } else { root };
        return Ok(Number::Exact(signed));
    }
    let bf = x.to_bigfloat(prec, cc).cbrt(prec, ROUND);
    Number::from_bigfloat(&bf)
}

/// If `value` (assumed non-negative) is a perfect `n`-th power of a rational,
/// return that rational, else `None`.
fn perfect_root(value: &BigRational, n: u32) -> Option<BigRational> {
    let num = value.numer();
    let den = value.denom();
    let nr = num.nth_root(n);
    let dr = den.nth_root(n);
    if pow(nr.clone(), n as usize) == *num && pow(dr.clone(), n as usize) == *den {
        Some(BigRational::new(nr, dr))
    } else {
        None
    }
}

// --- Transcendental kernel ------------------------------------------------

/// Evaluate a one-argument float function: convert to `BigFloat`, apply `f`,
/// convert back to an [`Number::Approx`].
fn float1(
    name: &str,
    args: &[Number],
    prec: usize,
    cc: &mut Consts,
    f: impl Fn(&BigFloat, usize, RoundingMode, &mut Consts) -> BigFloat,
) -> Result<Number> {
    let x = unary(name, args)?;
    let bf = x.to_bigfloat(prec, cc);
    let result = f(&bf, prec, ROUND, cc);
    Number::from_bigfloat(&result)
}

fn log_base(args: &[Number], prec: usize, cc: &mut Consts) -> Result<Number> {
    let (x, base) = binary("log", args)?;
    // Computed as ln(x)/ln(base) rather than via BigFloat::log, which can fail
    // to terminate for inputs whose logarithm is an exact integer (e.g.
    // log(100, 10) == 2). The change-of-base division is robust and just as
    // accurate at the working precision.
    let x_bf = x.to_bigfloat(prec, cc).ln(prec, ROUND, cc);
    let base_bf = base.to_bigfloat(prec, cc).ln(prec, ROUND, cc);
    let result = x_bf.div(&base_bf, prec, ROUND);
    Number::from_bigfloat(&result)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn consts() -> Consts {
        Consts::new().unwrap()
    }

    fn int(i: i64) -> Number {
        Number::integer(i)
    }

    fn approx_eq(n: &Number, expected: f64) {
        use num_traits::ToPrimitive;
        let got = n.rational().to_f64().unwrap();
        assert!((got - expected).abs() < 1e-12, "got {got}, want {expected}");
    }

    #[test]
    fn perfect_roots_stay_exact() {
        let mut cc = consts();
        let r = call("sqrt", &[int(16)], 64, &mut cc).unwrap();
        assert_eq!(r, int(4));
        assert!(r.is_exact());

        let frac = Number::Exact(BigRational::new(BigInt::from(4), BigInt::from(9)));
        let s = call("sqrt", &[frac], 64, &mut cc).unwrap();
        assert_eq!(
            s,
            Number::Exact(BigRational::new(BigInt::from(2), BigInt::from(3)))
        );

        let c = call("cbrt", &[int(-27)], 64, &mut cc).unwrap();
        assert_eq!(c, int(-3));
    }

    #[test]
    fn non_perfect_roots_are_approx() {
        let mut cc = consts();
        let r = call("sqrt", &[int(2)], 128, &mut cc).unwrap();
        assert!(!r.is_exact());
        approx_eq(&r, 2f64.sqrt());
    }

    #[test]
    fn transcendentals() {
        let mut cc = consts();
        approx_eq(&call("sin", &[int(0)], 128, &mut cc).unwrap(), 0.0);
        approx_eq(&call("cos", &[int(0)], 128, &mut cc).unwrap(), 1.0);
        approx_eq(&call("exp", &[int(0)], 128, &mut cc).unwrap(), 1.0);
        approx_eq(&call("ln", &[int(1)], 128, &mut cc).unwrap(), 0.0);
        approx_eq(&call("log2", &[int(8)], 128, &mut cc).unwrap(), 3.0);
        approx_eq(
            &call("log", &[int(100), int(10)], 128, &mut cc).unwrap(),
            2.0,
        );
        // A non-integer logarithm result, to exercise the general path.
        approx_eq(
            &call("log", &[int(50), int(10)], 128, &mut cc).unwrap(),
            50f64.log10(),
        );
    }

    #[test]
    fn exact_helpers() {
        let mut cc = consts();
        assert_eq!(
            call(
                "floor",
                &[Number::Exact(BigRational::new(
                    BigInt::from(7),
                    BigInt::from(2)
                ))],
                64,
                &mut cc
            )
            .unwrap(),
            int(3)
        );
        assert_eq!(
            call("gcd", &[int(12), int(18)], 64, &mut cc).unwrap(),
            int(6)
        );
        assert_eq!(
            call("lcm", &[int(4), int(6)], 64, &mut cc).unwrap(),
            int(12)
        );
        assert_eq!(call("fact", &[int(5)], 64, &mut cc).unwrap(), int(120));
        assert_eq!(
            call("max", &[int(3), int(7), int(1)], 64, &mut cc).unwrap(),
            int(7)
        );
        assert_eq!(
            call("min", &[int(3), int(7), int(1)], 64, &mut cc).unwrap(),
            int(1)
        );
    }

    #[test]
    fn constants_are_approx() {
        let mut cc = consts();
        approx_eq(&constant("pi", 128, &mut cc).unwrap(), std::f64::consts::PI);
        approx_eq(&constant("e", 128, &mut cc).unwrap(), std::f64::consts::E);
        approx_eq(
            &constant("tau", 128, &mut cc).unwrap(),
            std::f64::consts::TAU,
        );
        approx_eq(
            &constant("phi", 128, &mut cc).unwrap(),
            1.618_033_988_749_895,
        );
        assert!(!constant("pi", 128, &mut cc).unwrap().is_exact());
    }

    #[test]
    fn errors() {
        let mut cc = consts();
        assert!(matches!(
            call("sqrt", &[int(-1)], 64, &mut cc),
            Err(Error::Math(_))
        ));
        assert!(matches!(
            call("nope", &[int(1)], 64, &mut cc),
            Err(Error::UnknownFunction(_))
        ));
        assert!(matches!(
            call("sin", &[int(1), int(2)], 64, &mut cc),
            Err(Error::Arity { .. })
        ));
        assert!(matches!(
            call("fact", &[int(-1)], 64, &mut cc),
            Err(Error::Math(_))
        ));
    }
}
