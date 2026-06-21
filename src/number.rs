//! The numeric value type and its arithmetic.
//!
//! A [`Number`] is always stored as an exact [`BigRational`]. The only extra
//! information is a tag recording whether the value is **exact** or merely an
//! **approximation**:
//!
//! * [`Number::Exact`] — produced by literals and by closed operations on exact
//!   values (`+ - * / //`, integer powers). No precision is lost.
//! * [`Number::Approx`] — produced once an irrational step is involved (`sqrt`,
//!   `sin`, `ln`, the constant `pi`, …). The value is still a rational, but it
//!   is only a rounding of the true (irrational) result.
//!
//! The tag is *contagious*: any operation that touches an `Approx` value yields
//! an `Approx` result. This lets the formatter show exact values as fractions
//! while rendering approximations as decimals, and never claim an approximation
//! is exact.
//!
//! Irrational functions are computed with [`astro-float`](astro_float) at a
//! caller-chosen working precision (in bits). The two bridge functions
//! [`Number::to_bigfloat`] and [`Number::from_bigfloat`] convert between the
//! rational world and `astro_float::BigFloat`. The `BigFloat → BigRational`
//! direction is *exact*: a binary float is a dyadic rational
//! `mantissa · 2^k`, which we reconstruct from its raw mantissa/exponent.

use astro_float::{BigFloat, Consts, Radix, RoundingMode, Sign, WORD_BIT_SIZE};
use num_bigint::{BigInt, Sign as IntSign};
use num_rational::BigRational;
use num_traits::{One, Signed, ToPrimitive, Zero, pow::pow};

use crate::error::{Error, Result};

/// Rounding mode used for every float operation. Round-half-to-even is the IEEE
/// default and avoids directional bias.
pub const ROUND: RoundingMode = RoundingMode::ToEven;

/// A numeric value: an exact rational plus an exact/approximate tag.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Number {
    /// An exact value; arithmetic on it loses nothing.
    Exact(BigRational),
    /// An approximation of an irrational value, rounded to some precision.
    Approx(BigRational),
}

impl Number {
    /// An exact integer.
    pub fn integer(i: impl Into<BigInt>) -> Self {
        Number::Exact(BigRational::from_integer(i.into()))
    }

    /// The underlying rational, regardless of tag.
    pub fn rational(&self) -> &BigRational {
        match self {
            Number::Exact(r) | Number::Approx(r) => r,
        }
    }

    /// Consume the number, returning its rational.
    pub fn into_rational(self) -> BigRational {
        match self {
            Number::Exact(r) | Number::Approx(r) => r,
        }
    }

    /// Whether this value is exact (vs. an approximation).
    pub fn is_exact(&self) -> bool {
        matches!(self, Number::Exact(_))
    }

    /// Whether the value is integral (denominator 1).
    pub fn is_integer(&self) -> bool {
        self.rational().is_integer()
    }

    /// Re-tag `value` as exact iff `self` is exact (for unary operations).
    fn retag(&self, value: BigRational) -> Number {
        if self.is_exact() {
            Number::Exact(value)
        } else {
            Number::Approx(value)
        }
    }

    /// Re-tag `value` as exact iff both operands are exact (for binary ops).
    fn combine(&self, other: &Number, value: BigRational) -> Number {
        if self.is_exact() && other.is_exact() {
            Number::Exact(value)
        } else {
            Number::Approx(value)
        }
    }

    // --- Exact arithmetic -------------------------------------------------

    /// `self + other`.
    pub fn add(&self, other: &Number) -> Number {
        self.combine(other, self.rational() + other.rational())
    }

    /// `self - other`.
    pub fn sub(&self, other: &Number) -> Number {
        self.combine(other, self.rational() - other.rational())
    }

    /// `self * other`.
    pub fn mul(&self, other: &Number) -> Number {
        self.combine(other, self.rational() * other.rational())
    }

    /// `self / other`. Errors on division by zero.
    pub fn div(&self, other: &Number) -> Result<Number> {
        if other.rational().is_zero() {
            return Err(Error::Math("division by zero".into()));
        }
        Ok(self.combine(other, self.rational() / other.rational()))
    }

    /// Floor division `self // other`: the greatest integer `<= self/other`.
    pub fn int_div(&self, other: &Number) -> Result<Number> {
        if other.rational().is_zero() {
            return Err(Error::Math("division by zero".into()));
        }
        let q = (self.rational() / other.rational()).floor();
        Ok(self.combine(other, q))
    }

    /// Floor remainder `self % other`, consistent with [`Number::int_div`]
    /// (the result takes the sign of the divisor).
    pub fn rem(&self, other: &Number) -> Result<Number> {
        if other.rational().is_zero() {
            return Err(Error::Math("division by zero".into()));
        }
        let q = (self.rational() / other.rational()).floor();
        let r = self.rational() - other.rational() * q;
        Ok(self.combine(other, r))
    }

    /// Arithmetic negation.
    pub fn neg(&self) -> Number {
        self.retag(-self.rational())
    }

    /// Absolute value.
    pub fn abs(&self) -> Number {
        self.retag(self.rational().abs())
    }

    /// Raise to an integer power. `0^0` is defined as `1`.
    pub fn powi(&self, n: i32) -> Result<Number> {
        if n == 0 {
            return Ok(self.retag(BigRational::one()));
        }
        let r = self.rational();
        let (num, den) = (r.numer().clone(), r.denom().clone());
        let value = if n > 0 {
            let k = n as usize;
            BigRational::new(pow(num, k), pow(den, k))
        } else {
            if r.is_zero() {
                return Err(Error::Math("0 cannot be raised to a negative power".into()));
            }
            let k = (-n) as usize;
            // Reciprocal; `BigRational::new` normalises the sign.
            BigRational::new(pow(den, k), pow(num, k))
        };
        Ok(self.retag(value))
    }

    // --- Integer / bitwise operations -------------------------------------

    /// The value as an integer, or a type error if it is not integral.
    pub fn require_integer(&self, op: &str) -> Result<BigInt> {
        if self.is_integer() {
            Ok(self.rational().to_integer())
        } else {
            Err(Error::Type(format!("{op} requires integer operands")))
        }
    }

    /// Bitwise AND (integers only, two's-complement semantics).
    pub fn bitand(&self, other: &Number) -> Result<Number> {
        let (a, b) = (self.require_integer("&")?, other.require_integer("&")?);
        Ok(self.combine(other, BigRational::from_integer(a & b)))
    }

    /// Bitwise OR (integers only).
    pub fn bitor(&self, other: &Number) -> Result<Number> {
        let (a, b) = (self.require_integer("|")?, other.require_integer("|")?);
        Ok(self.combine(other, BigRational::from_integer(a | b)))
    }

    /// Bitwise XOR (integers only).
    pub fn bitxor(&self, other: &Number) -> Result<Number> {
        let (a, b) = (self.require_integer("^")?, other.require_integer("^")?);
        Ok(self.combine(other, BigRational::from_integer(a ^ b)))
    }

    /// Bitwise NOT (integers only). `~x == -x - 1` in two's complement.
    pub fn bitnot(&self) -> Result<Number> {
        let a = self.require_integer("~")?;
        Ok(self.retag(BigRational::from_integer(-(a + BigInt::one()))))
    }

    /// Left shift by an integer amount (integers only).
    pub fn shl(&self, other: &Number) -> Result<Number> {
        let value = self.require_integer("<<")?;
        let bits = shift_amount(other, "<<")?;
        Ok(self.combine(other, BigRational::from_integer(value << bits)))
    }

    /// Right shift by an integer amount (integers only, arithmetic shift).
    pub fn shr(&self, other: &Number) -> Result<Number> {
        let value = self.require_integer(">>")?;
        let bits = shift_amount(other, ">>")?;
        Ok(self.combine(other, BigRational::from_integer(value >> bits)))
    }

    // --- BigFloat bridge --------------------------------------------------

    /// Convert to a `BigFloat` with `prec` significant bits, rounding the
    /// rational `numer/denom` to that precision. Used to feed values into
    /// `astro-float` for transcendental functions.
    pub fn to_bigfloat(&self, prec: usize, cc: &mut Consts) -> BigFloat {
        let r = self.rational();
        let num = bigint_to_bigfloat(r.numer(), prec, cc);
        let den = bigint_to_bigfloat(r.denom(), prec, cc);
        num.div(&den, prec, ROUND)
    }

    /// Convert a `BigFloat` back to an exact rational, tagged [`Number::Approx`].
    ///
    /// This is exact: a finite binary float equals `mantissa · 2^(exp - bits)`,
    /// which is a rational with a power-of-two denominator.
    pub fn from_bigfloat(bf: &BigFloat) -> Result<Number> {
        if bf.is_nan() {
            return Err(Error::Math("undefined result".into()));
        }
        if bf.is_inf() {
            return Err(Error::Math("result is infinite".into()));
        }
        if bf.is_zero() {
            return Ok(Number::Approx(BigRational::zero()));
        }
        let (words, _used_bits, sign, exp, _inexact) = bf
            .as_raw_parts()
            .ok_or_else(|| Error::Math("invalid floating-point value".into()))?;

        // Assemble the little-endian words into one big integer mantissa.
        let mut mantissa = BigInt::zero();
        for &word in words.iter().rev() {
            mantissa <<= WORD_BIT_SIZE;
            mantissa |= BigInt::from(word);
        }
        if sign == Sign::Neg {
            mantissa = -mantissa;
        }

        // value = mantissa · 2^(exp - total_bits)
        let total_bits = (words.len() * WORD_BIT_SIZE) as i64;
        let shift = exp as i64 - total_bits;
        let value = if shift >= 0 {
            BigRational::from_integer(mantissa << shift as usize)
        } else {
            BigRational::new(mantissa, BigInt::one() << (-shift) as usize)
        };
        Ok(Number::Approx(value))
    }
}

/// Resolve a shift amount: a non-negative integer that is not absurdly large.
fn shift_amount(n: &Number, op: &str) -> Result<usize> {
    let bits = n.require_integer(op)?;
    if bits.is_negative() {
        return Err(Error::Math(format!("negative shift amount in '{op}'")));
    }
    // Cap to keep a typo like `1 << 1e9` from exhausting memory.
    match bits.to_usize() {
        Some(b) if b <= 1_000_000 => Ok(b),
        _ => Err(Error::Math(format!("shift amount too large in '{op}'"))),
    }
}

/// Convert a `BigInt` to a `BigFloat` at `prec` bits. The sign is applied
/// separately so we don't depend on `BigFloat::parse` handling a leading `-`.
fn bigint_to_bigfloat(i: &BigInt, prec: usize, cc: &mut Consts) -> BigFloat {
    let magnitude = i.magnitude().to_string();
    let bf = BigFloat::parse(&magnitude, Radix::Dec, prec, ROUND, cc);
    if i.sign() == IntSign::Minus {
        bf.neg()
    } else {
        bf
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ex(n: i64, d: i64) -> Number {
        Number::Exact(BigRational::new(BigInt::from(n), BigInt::from(d)))
    }

    fn ap(n: i64, d: i64) -> Number {
        Number::Approx(BigRational::new(BigInt::from(n), BigInt::from(d)))
    }

    #[test]
    fn exact_arithmetic_is_exact() {
        // 1/3 + 1/3 == 2/3, and stays Exact.
        assert_eq!(ex(1, 3).add(&ex(1, 3)), ex(2, 3));
        // 0.1 + 0.2 == 0.3 exactly.
        assert_eq!(ex(1, 10).add(&ex(2, 10)), ex(3, 10));
    }

    #[test]
    fn approx_tag_is_contagious() {
        assert_eq!(ex(1, 2).add(&ap(1, 2)), ap(1, 1));
        assert_eq!(ap(1, 2).mul(&ex(2, 1)), ap(1, 1));
        assert!(ex(1, 2).neg().is_exact());
        assert!(!ap(1, 2).neg().is_exact());
    }

    #[test]
    fn division_by_zero_errors() {
        assert!(ex(1, 1).div(&ex(0, 1)).is_err());
    }

    #[test]
    fn floor_division_and_remainder() {
        assert_eq!(ex(7, 1).int_div(&ex(2, 1)).unwrap(), ex(3, 1));
        assert_eq!(ex(-7, 1).int_div(&ex(2, 1)).unwrap(), ex(-4, 1));
        assert_eq!(ex(7, 1).rem(&ex(3, 1)).unwrap(), ex(1, 1));
        // Floor remainder takes the sign of the divisor.
        assert_eq!(ex(-7, 1).rem(&ex(3, 1)).unwrap(), ex(2, 1));
    }

    #[test]
    fn integer_powers() {
        assert_eq!(ex(2, 3).powi(2).unwrap(), ex(4, 9));
        assert_eq!(ex(2, 1).powi(10).unwrap(), ex(1024, 1));
        assert_eq!(ex(2, 1).powi(-1).unwrap(), ex(1, 2));
        assert_eq!(ex(5, 1).powi(0).unwrap(), ex(1, 1));
        assert!(ex(0, 1).powi(-1).is_err());
    }

    #[test]
    fn bitwise_operations() {
        assert_eq!(ex(12, 1).bitand(&ex(10, 1)).unwrap(), ex(8, 1));
        assert_eq!(ex(12, 1).bitor(&ex(3, 1)).unwrap(), ex(15, 1));
        assert_eq!(ex(6, 1).bitxor(&ex(3, 1)).unwrap(), ex(5, 1));
        assert_eq!(ex(5, 1).bitnot().unwrap(), ex(-6, 1));
        assert_eq!(ex(1, 1).shl(&ex(4, 1)).unwrap(), ex(16, 1));
        assert_eq!(ex(255, 1).shr(&ex(4, 1)).unwrap(), ex(15, 1));
    }

    #[test]
    fn bitwise_requires_integers() {
        assert!(matches!(ex(1, 2).bitand(&ex(1, 1)), Err(Error::Type(_))));
        assert!(matches!(ex(1, 1).shl(&ex(-1, 1)), Err(Error::Math(_))));
    }

    #[test]
    fn bigfloat_roundtrip_is_exact_for_dyadic() {
        // 3/8 = 0.375 is exactly representable in binary.
        let mut cc = Consts::new().unwrap();
        let bf = ex(3, 8).to_bigfloat(64, &mut cc);
        assert_eq!(
            Number::from_bigfloat(&bf).unwrap().rational(),
            &ex(3, 8).into_rational()
        );
    }

    #[test]
    fn bigfloat_roundtrip_approximates_non_dyadic() {
        let mut cc = Consts::new().unwrap();
        let bf = ex(1, 3).to_bigfloat(64, &mut cc);
        let back = Number::from_bigfloat(&bf).unwrap();
        assert!(!back.is_exact());
        let approx = back.rational().to_f64().unwrap();
        assert!((approx - 1.0 / 3.0).abs() < 1e-15);
    }

    #[test]
    fn sqrt_two_via_bridge() {
        // Compute sqrt(2) through astro-float and check the bridged value.
        let two = Number::integer(2).to_bigfloat(128, &mut Consts::new().unwrap());
        let root = two.sqrt(128, ROUND);
        let n = Number::from_bigfloat(&root).unwrap();
        assert!(!n.is_exact());
        assert!((n.rational().to_f64().unwrap() - 2f64.sqrt()).abs() < 1e-15);
    }
}
