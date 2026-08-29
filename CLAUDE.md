# CLAUDE.md

Guidance for working on `rat`, an arbitrary-precision REPL calculator.

## What this is

A BC-style command-line calculator. Numbers are exact rationals; irrational
results (`sqrt`, `sin`, `pi`, …) are computed at a configurable precision and
clearly marked as approximate. It runs as an interactive REPL, as a one-shot
evaluator (`rat "1+2"`), and over piped stdin.

## Build, test, run

```sh
cargo build              # debug build -> target/debug/rat
cargo test               # unit tests + tests/cli.rs (drives the real binary)
cargo clippy --all-targets   # must stay warning-clean
cargo run                # interactive REPL
echo "1+2" | cargo run   # batch mode
```

The crate is **lib + thin bin**: `src/lib.rs` holds all the logic so it can be
unit-tested and exercised from `tests/cli.rs`; `src/main.rs` only does argument
parsing and mode dispatch.

## The number model (most important concept)

`number::Number` is the heart of the design:

```rust
enum Number { Exact(BigRational), Approx(BigRational) }
```

* **Both variants store an exact `BigRational`.** The tag records meaning, not
  representation.
* `Exact` comes from literals and closed operations (`+ - * / //`, integer
  powers). These never lose precision — `0.1 + 0.2` is exactly `3/10`.
* `Approx` appears the moment something irrational is involved. The tag is
  **contagious**: any operation touching an `Approx` yields an `Approx`.
* The tag does not affect the *shape* of the rendering — decimal vs. fraction is
  the `output_format` template's call alone. It does drive the template's `@`
  exactness marker, which combines `Number::is_exact` with whether the renderer
  had to round (so an exact `1/3` still prints `~` in base 10). The tag also
  matters for evaluation (e.g. perfect-power shortcuts in `functions`).

Irrational functions use [`astro-float`](https://docs.rs/astro-float) purely as
a compute kernel: convert operands to `BigFloat`, call the function at the
working precision, then convert the result back to an exact `BigRational` tagged
`Approx`. The `BigFloat → BigRational` conversion is exact (a binary float is a
dyadic rational); see `Number::from_bigfloat`, which reconstructs
`sign · mantissa · 2^(exp − bits)` from `as_raw_parts()`.

### Working precision and the v2 hook

The working precision (default 64 bits) is threaded through evaluation as
`Context::precision` and passed explicitly to every kernel call — it is **never
hardcoded**. This is deliberate: adding guard digits or Ziv-style adaptive
rounding later is a localized change (compute the precision differently, or loop
raising it until the displayed digits stabilize) rather than a rewrite. Keep it
that way.

The same `precision` also bounds **display**: a bare `{decimal}` shows an exact
terminating value in full (via `format::terminating_places`), but caps repeating
fractions and approximations at `format::precision_decimals(precision, base)` —
`floor(precision / log2(base))` minus a two-digit guard. The guard is a
heuristic, not exact rounding: the last shown digit of an approximation can
still be off by one. Ziv-style adaptive rounding (above) is the proper fix.

## Module map (`src/`)

| Module | Responsibility |
|---|---|
| `lexer` | Tolerant tokeniser. Never fails — bad input becomes a `TokenKind::Error` token, so the parser and the highlighter share it. Numbers become exact rationals here. |
| `ast` | `Expr` tree and operator enums. |
| `parser` | Hand-written Pratt parser. Precedence lives in `infix_op` as numeric binding powers. |
| `number` | `Number`, exact arithmetic, bitwise ops, and the `BigFloat` bridge. |
| `functions` | Built-in functions/constants, reached via `functions::call`. Exact roots for perfect powers; transcendental kernel otherwise. |
| `eval` | `Context`: variables, precision, constant cache. `eval` commits side effects and updates `_`; `eval_preview` runs against a throwaway var copy for the live preview. |
| `format` | Pure bignum rendering driven by the `output_format` template: a parser (`parse_format_string`/`parse_spec` → `FormatSpec`) and renderers for decimals/fractions, bases, classic/scientific, sig-digit fraction rounding, trimming. No floats. Each renderer returns a `Rendered { text, exact }`; the only colour it emits is the grey `@` marker. |
| `config` | `Settings` (`input_base`, `output_format`, `precision`), layered `defaults < file < CLI < /set`. `NAMED_FORMATS` maps names (`binary`, `programming`, …) to templates; any other value is a literal template. |
| `highlight` | Token-based colouring (numbers plain, operators coloured, brackets 4-coloured by depth). |
| `repl` | `Session`, `handle_line` (shared by all modes), and the rustyline `Helper`. |

Data flow: `text → lexer → parser → eval → Number → format → text`.

## Conventions

* Doc comments (`///`) on public items; `//` comments only on genuinely tricky
  logic (tag rules, the float bridge, Pratt binding powers, base formatting).
* Add tests in the same module as the code; integration tests go in
  `tests/cli.rs` and must pass `--no-config` to stay hermetic.
* Keep `cargo clippy` warning-clean.
* Commit in logical increments.

## Gotchas

* **`astro_float::BigFloat::log(&base, …)` can fail to terminate** when the
  logarithm is an exact integer (e.g. `log(100, 10)`). `functions::log_base`
  therefore computes `ln(x) / ln(base)` instead. Do not switch it back.
* Bitwise operators require integer operands; they error otherwise.
* `_` holds the last result and cannot be assigned to.
* The config file is never written by the program; `/set` changes are
  session-only by design.

## Not yet implemented (possible future work)

* Guard digits / adaptive precision (the precision plumbing is ready for it).
* Tab completion (the rustyline `Completer` is currently a no-op).
* Fractional input in non-decimal bases beyond a single `.` point.
