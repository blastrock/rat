//! The evaluator: walks an [`Expr`] and produces a [`Number`].
//!
//! A [`Context`] holds the variable bindings, the working precision (in bits)
//! used for irrational computations, and a cache of high-precision constants.
//!
//! There are two entry points:
//!
//! * [`Context::eval`] commits side effects: assignments update the variable
//!   table and the result is stored in the special variable `_`.
//! * [`Context::eval_preview`] evaluates against a throwaway copy of the
//!   variables, so the live preview shown while typing never mutates state.

use std::cell::RefCell;
use std::collections::HashMap;

use astro_float::Consts;
use num_traits::ToPrimitive;

use crate::ast::{BinOp, Expr, UnOp};
use crate::error::{Error, Result};
use crate::functions;
use crate::number::{Number, ROUND};
use crate::parser::parse_str;

/// Integer exponents with magnitude up to this are evaluated exactly; larger
/// ones fall back to the float kernel to avoid gigantic intermediate integers.
const EXACT_EXP_LIMIT: i32 = 1_000_000;

/// Evaluation environment: variables, precision, and the constant cache.
pub struct Context {
    vars: HashMap<String, Number>,
    /// Constant cache. Behind a `RefCell` so the side-effect-free preview path
    /// can still lazily compute `pi`/`e` through a shared reference.
    consts: RefCell<Consts>,
    precision: usize,
}

impl Context {
    /// Create a context with the given working precision in bits. The special
    /// variable `_` starts at zero.
    pub fn new(precision: usize) -> Self {
        let mut vars = HashMap::new();
        vars.insert("_".to_string(), Number::integer(0));
        Context {
            vars,
            consts: RefCell::new(Consts::new().expect("failed to allocate constant cache")),
            precision,
        }
    }

    /// Current working precision in bits.
    pub fn precision(&self) -> usize {
        self.precision
    }

    /// Set the working precision used for future irrational computations.
    pub fn set_precision(&mut self, precision: usize) {
        self.precision = precision;
    }

    /// Iterate over the user-visible variables (including `_`).
    pub fn variables(&self) -> impl Iterator<Item = (&String, &Number)> {
        self.vars.iter()
    }

    /// Parse and evaluate a line, committing any assignments and updating `_`.
    pub fn eval_str(&mut self, input: &str, input_base: u32) -> Result<Number> {
        let expr = parse_str(input, input_base)?;
        self.eval(&expr)
    }

    /// Parse and evaluate a line without committing any side effects, for the
    /// live preview.
    pub fn preview_str(&self, input: &str, input_base: u32) -> Result<Number> {
        let expr = parse_str(input, input_base)?;
        self.eval_preview(&expr)
    }

    /// Evaluate `expr`, committing assignments and storing the result in `_`.
    pub fn eval(&mut self, expr: &Expr) -> Result<Number> {
        // Move the variable table out so the recursive evaluator can borrow it
        // mutably while still borrowing `self` (for constants) immutably.
        let mut vars = std::mem::take(&mut self.vars);
        let result = self.eval_with(&mut vars, expr);
        self.vars = vars;
        if let Ok(value) = &result {
            self.vars.insert("_".to_string(), value.clone());
        }
        result
    }

    /// Evaluate `expr` against a throwaway copy of the variables; assignments
    /// and `_` are not persisted.
    pub fn eval_preview(&self, expr: &Expr) -> Result<Number> {
        let mut vars = self.vars.clone();
        self.eval_with(&mut vars, expr)
    }

    fn eval_with(&self, vars: &mut HashMap<String, Number>, expr: &Expr) -> Result<Number> {
        match expr {
            Expr::Num(r) => Ok(Number::Exact(r.clone())),
            Expr::Var(name) => self.resolve_var(vars, name),
            Expr::Unary(op, operand) => {
                let v = self.eval_with(vars, operand)?;
                match op {
                    UnOp::Neg => Ok(v.neg()),
                    UnOp::Not => v.bitnot(),
                }
            }
            Expr::Binary(op, lhs, rhs) => {
                let a = self.eval_with(vars, lhs)?;
                let b = self.eval_with(vars, rhs)?;
                self.eval_binary(*op, a, b)
            }
            Expr::Call(name, arg_exprs) => {
                let mut args = Vec::with_capacity(arg_exprs.len());
                for arg in arg_exprs {
                    args.push(self.eval_with(vars, arg)?);
                }
                let mut cc = self.consts.borrow_mut();
                functions::call(name, &args, self.precision, &mut cc)
            }
            Expr::Assign(name, value) => {
                if name == "_" {
                    return Err(Error::Type("cannot assign to '_'".into()));
                }
                let v = self.eval_with(vars, value)?;
                vars.insert(name.clone(), v.clone());
                Ok(v)
            }
        }
    }

    /// Resolve a variable: user bindings (which shadow constants) first, then
    /// the built-in constants, then an error.
    fn resolve_var(&self, vars: &HashMap<String, Number>, name: &str) -> Result<Number> {
        if let Some(v) = vars.get(name) {
            return Ok(v.clone());
        }
        let mut cc = self.consts.borrow_mut();
        if let Some(c) = functions::constant(name, self.precision, &mut cc) {
            return Ok(c);
        }
        Err(Error::UnknownVariable(name.to_string()))
    }

    fn eval_binary(&self, op: BinOp, a: Number, b: Number) -> Result<Number> {
        match op {
            BinOp::Add => Ok(a.add(&b)),
            BinOp::Sub => Ok(a.sub(&b)),
            BinOp::Mul => Ok(a.mul(&b)),
            BinOp::Div => a.div(&b),
            BinOp::IntDiv => a.int_div(&b),
            BinOp::Rem => a.rem(&b),
            BinOp::And => a.bitand(&b),
            BinOp::Or => a.bitor(&b),
            BinOp::Xor => a.bitxor(&b),
            BinOp::Shl => a.shl(&b),
            BinOp::Shr => a.shr(&b),
            BinOp::Pow => self.eval_pow(a, b),
        }
    }

    /// `base ** exp`. An integer exponent within [`EXACT_EXP_LIMIT`] is computed
    /// exactly; otherwise we fall back to `exp·ln(base)` via the float kernel.
    fn eval_pow(&self, base: Number, exp: Number) -> Result<Number> {
        if exp.is_integer()
            && let Some(n) = exp.rational().to_integer().to_i32()
            && n.abs() <= EXACT_EXP_LIMIT
        {
            return base.powi(n);
        }
        let mut cc = self.consts.borrow_mut();
        let base_bf = base.to_bigfloat(self.precision, &mut cc);
        let exp_bf = exp.to_bigfloat(self.precision, &mut cc);
        let result = base_bf.pow(&exp_bf, self.precision, ROUND, &mut cc);
        Number::from_bigfloat(&result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use num_traits::ToPrimitive;

    /// Default test precision: plenty for the `1e-12` comparisons below.
    fn ctx() -> Context {
        Context::new(128)
    }

    fn run(c: &mut Context, s: &str) -> Result<Number> {
        c.eval_str(s, 10)
    }

    fn val(c: &mut Context, s: &str) -> Number {
        run(c, s).unwrap_or_else(|e| panic!("eval {s:?} failed: {e}"))
    }

    fn f64_of(n: &Number) -> f64 {
        n.rational().to_f64().unwrap()
    }

    #[test]
    fn arithmetic_and_precedence() {
        let mut c = ctx();
        assert_eq!(val(&mut c, "1 + 2 * 3"), Number::integer(7));
        assert_eq!(val(&mut c, "(1 + 2) * 3"), Number::integer(9));
        assert_eq!(val(&mut c, "7 // 2"), Number::integer(3));
        assert_eq!(val(&mut c, "2 ** 10"), Number::integer(1024));
        assert!(val(&mut c, "2 ** 10").is_exact());
    }

    #[test]
    fn exact_fractions() {
        let mut c = ctx();
        // 1/3 + 1/3 == 2/3, exactly.
        let v = val(&mut c, "1/3 + 1/3");
        assert!(v.is_exact());
        assert_eq!(v.rational().to_string(), "2/3");
        // 0.1 + 0.2 == 0.3 exactly.
        assert_eq!(val(&mut c, "0.1 + 0.2"), val(&mut c, "0.3"));
    }

    #[test]
    fn variables_and_last_result() {
        let mut c = ctx();
        assert_eq!(val(&mut c, "a = 5"), Number::integer(5));
        assert_eq!(val(&mut c, "a * 2"), Number::integer(10));
        assert_eq!(val(&mut c, "3 + 4"), Number::integer(7));
        assert_eq!(val(&mut c, "_ * 2"), Number::integer(14));
    }

    #[test]
    fn preview_does_not_mutate() {
        let mut c = ctx();
        c.preview_str("b = 99", 10).unwrap();
        assert!(matches!(run(&mut c, "b"), Err(Error::UnknownVariable(_))));
    }

    #[test]
    fn constants_and_functions() {
        let mut c = ctx();
        let pi = val(&mut c, "pi");
        assert!(!pi.is_exact());
        assert!((f64_of(&pi) - std::f64::consts::PI).abs() < 1e-12);
        assert_eq!(val(&mut c, "sqrt(16)"), Number::integer(4));
        assert!((f64_of(&val(&mut c, "2 ** 0.5")) - 2f64.sqrt()).abs() < 1e-12);
        assert!((f64_of(&val(&mut c, "sin(pi / 2)")) - 1.0).abs() < 1e-12);
    }

    #[test]
    fn bitwise_and_bases() {
        let mut c = ctx();
        assert_eq!(val(&mut c, "12 & 10"), Number::integer(8));
        assert_eq!(val(&mut c, "0xFF & 0x0F"), Number::integer(15));
        assert_eq!(val(&mut c, "1 << 8"), Number::integer(256));
        assert_eq!(val(&mut c, "~0"), Number::integer(-1));
    }

    #[test]
    fn runtime_errors() {
        let mut c = ctx();
        assert!(matches!(run(&mut c, "1 / 0"), Err(Error::Math(_))));
        assert!(matches!(
            run(&mut c, "missing"),
            Err(Error::UnknownVariable(_))
        ));
        assert!(matches!(
            run(&mut c, "nope(1)"),
            Err(Error::UnknownFunction(_))
        ));
        assert!(matches!(run(&mut c, "1.5 & 2"), Err(Error::Type(_))));
        assert!(matches!(run(&mut c, "_ = 3"), Err(Error::Type(_))));
    }
}
