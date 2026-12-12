# rat

An arbitrary-precision command-line calculator with a REPL, in the spirit of
`bc`.

`rat` keeps numbers exact for as long as it can. Arithmetic is done on fractions
of big integers, so `1/3 + 1/3` is exactly `2/3` and `0.1 + 0.2` is exactly
`3/10` — no floating-point surprises. Values that are genuinely irrational
(`sqrt(2)`, `pi`, `sin(1)`) are computed at a configurable precision. How
results are rendered — decimals or fractions, bases, scientific notation — is
controlled by a single `output_format` template.

> This project was vibecoded — written end-to-end with an AI assistant
> (Claude). Treat it accordingly.

## Highlights

- Arbitrary precision via exact rationals (`num-rational` big integers).
- Irrational functions computed at a configurable bit precision
  (via [`astro-float`](https://docs.rs/astro-float)) and never passed off as
  exact.
- A proper line editor (powered by `rustyline`): history (persisted), the usual
  emacs-style key bindings, and multi-line input for unclosed parentheses.
- Syntax highlighting as you type: operators coloured, numbers left plain, and
  parentheses coloured by nesting depth (four cycling colours).
- A live preview of the result shown after the cursor while you type.
- C-style integer literals (`0x`, `0b`, `0o`) with `_` digit separators.
- Variables, with `_` holding the last result.
- Configurable output via a single `output_format` template: multiple bases at
  once, decimals vs. fractions, classic vs. scientific notation, precision,
  alignment, and zero trimming.

## Comparison with other calculators

A summary of `cargo run --release --example comparison`, which runs the same
expressions through each tool and prints what it outputs. Every tool was asked
for 256 bits (77 digits) of precision where it has a setting for it.

|                                           | rat | qalc | calc | fend | bc -l | python3 |
|-------------------------------------------|-----|------|------|------|-------|---------|
| Exact decimals (`0.1 + 0.2`, `1/3 * 3`)   | ✅  | ✅   | ✅   | ✅   | ❌ ¹  | ❌ ²    |
| Precision setting                         | ✅  | ✅   | ✅   | ❌   | ✅    | ❌      |
| Correct digits of π shown                 | 76  | 77   | 78   | 11   | 78    | 16      |
| Tiny values (`10^-100`)                   | ✅  | ✅   | ❌ ³ | ✅   | ❌ ³  | ✅      |
| Fraction output                           | ✅  | ✅   | ✅   | ✅   | ❌    | ✅ ⁴    |
| Fractions in other bases (`1/3` → base 3) | ✅  | ✅   | ❌ ⁵ | ✅   | ❌ ⁶  | ❌      |
| Several bases in one output               | ✅  | ✅   | ❌   | ❌   | ❌    | ✅ ⁷    |
| Symbolic calculus (`diff`, `integrate`) ⁸ | ❌  | ✅   | ❌   | ❌   | ❌    | ❌ ⁹    |

1. `bc` truncates `1/3` to `scale` digits first, so `1/3 * 3` is `0.999…`.
2. Exact for integers, but any literal with a `.` is an IEEE double:
   `0.1 + 0.2` is `0.30000000000000004`.
3. The digits beyond the display width are dropped: `calc` prints
   `~0.000…000`, `bc` prints `0`.
4. Through the `fractions` module, not plain arithmetic.
5. Base 3 is unsupported; base 2 prints `0.1` as `1/0b1010`.
6. Converts its decimal approximation digit by digit: `1/3` in base 3 is
   `.0222…2` rather than `.1`.
7. With f-strings, and for integers only.
8. Checked by hand: this row does not come from the comparison example.
9. Only with SymPy, a separate library.

Versions tested: qalc 5.13.1, calc 2.15.1.0, fend 1.5.9, bc 1.07.1,
Python 3.14.9. The example's full output also shows the actual values each tool
printed.

## Install

Requires a Rust toolchain. From the repository root:

```sh
cargo build --release
# binary at target/release/rat
```

Or run directly during development with `cargo run`.

## Usage

Interactive REPL:

```
$ rat
> 1 + 2 * 3
= 7
> a = 2 ** 64
= 18446744073709551616
> a // 1000
= 18446744073709551
> sqrt(2)
~ 1.41421356237309505
```

The prompt is `>`. You type an expression, and the result appears on the next
line. The leading `=` or `~` is the exactness marker: `=` means the digits shown
*are* the value, `~` that they only approximate it. It comes from the `@` flag
in the default `output_format` (see [Output format](#output-format)), and is
printed in grey. While typing, a dimmed `-> …` preview of the result is shown
after the cursor.

One-shot evaluation (prints the result and exits):

```sh
$ rat "2 ** 100"
= 1267650600228229401496703205376
```

Reading from a pipe (one expression per line, state is shared across lines):

```sh
$ printf 'a = 10\na * a\n_ + 1\n' | rat
= 10
= 100
= 101
```

## Expression syntax

| Category | Syntax |
|---|---|
| Arithmetic | `+`  `-`  `*`  `/`  `//` (floor division)  `%` (floor remainder)  `**` (power) |
| Bitwise (integers only) | `&`  `\|`  `^`  `~`  `<<`  `>>` |
| Grouping | `( … )` |
| Literals | `42`, `1_000`, `3.14`, `1.5e-3`, `0xFF`, `0b1010`, `0o17` |
| Variables | `name = value`; `_` is the last result |

Operators follow conventional C-like precedence (`*` before `+`, etc.). `**` is
right-associative and binds tighter than a unary minus, so `-2 ** 2` is `-4`.

### Functions and constants

```
abs  floor  ceil  round  trunc  sqrt  cbrt
exp  ln  log  log2  log10
sin  cos  tan  asin  acos  atan  sinh  cosh  tanh
gcd  lcm  fact  min  max

Constants: pi  e  tau  phi
```

`log(x, base)` takes the logarithm of `x` in the given base. Trigonometric
functions work in radians. `sqrt` and `cbrt` stay exact for perfect powers
(`sqrt(16)` is `4`), otherwise they produce an approximation.

## Configuration

Settings are resolved in four layers, each overriding the previous one:

1. built-in defaults,
2. the config file,
3. command-line flags,
4. `/set` commands during a session.

### Settings

| Setting | Default | Meaning |
|---|---|---|
| `input_base` | `10` | base for reading bare numeric literals |
| `output_format` | `{decimal:@}` | template describing how a result is rendered, or a named format (see below) |
| `precision` | `64` | working precision in bits; also caps how many digits a non-terminating decimal is shown to |

### Named formats

For the common cases, `output_format` also accepts a name instead of a template:

| Name | Template | `255` |
|---|---|---|
| `default` | `{decimal:@}` | `= 255` |
| `fraction` | `{fraction:@}` | `= 255/1` |
| `binary` | `{decimal:#:2}` | `0b11111111` |
| `octal` | `{decimal:#:8}` | `0o377` |
| `hexadecimal` | `{decimal:#:16}` | `0xff` |
| `programming` | `{decimal}  {decimal:#:16}  {decimal:#:2}` | `255  0xff  0b11111111` |

A name works anywhere a template does — in the config file, behind
`--output-format`, and in `/set`:

```
> /set output_format programming
output_format = {decimal}  {decimal:#:16}  {decimal:#:2}
> 255
255  0xff  0b11111111
```

Anything that is not one of these names is taken as a literal template.

### Output format

`output_format` is a template of literal text and `{…}` placeholders (write
`{{` / `}}` for literal braces). Each placeholder renders the result; using
several is how you show multiple bases or columns side by side.

```
{kind[:flags[:base]]}
kind  = decimal | fraction
base  = 2..=36 (decimal, default 10)
flags = [fill align] [width] (flag)*
  fill   any char, recognised only when followed by an align char
  align  < (left) | > (right)
  width  minimum total width of the placeholder
  +      force a leading sign on non-negative values
  #      base prefix (0x/0o/0b); the prefix itself stays lowercase
  U      uppercase the alphabetic digits (bases > 10)
  .N     precision — decimal: fractional digits; fraction: significant digits.
         An explicit .N on a decimal means exactly N digits unless ~ is added.
         Omitting .N gives the arbitrary-precision default (see below).
  ~      simplify the rounded result (decimal: trim trailing zeros;
                                      fraction: reduce to lowest terms)
  e      scientific notation (decimal only)
  @      prefix an exactness marker: `= ` when the printed digits are the
         value, `~ ` when they only approximate it. Shown in grey, and placed
         outside any width so columns still line up.
```

**Arbitrary precision.** A bare `{decimal}` (no `.N`) shows an exact value with
a finite decimal expansion *in full* — `10 ** -30` prints all thirty places.
Values that never terminate (repeating fractions like `1/3`, and irrational
approximations like `pi`) are capped at the number of digits the working
`precision` justifies, so raising `precision` shows more of both.

**Exactness.** `@` reports whether the *printed text* is the value, so it
depends on the base and on any rounding the flags ask for, not only on how the
result was computed: `1/3` is `~ 0.33333333333333333` in base 10 but
`= 0.1` in base 3, and anything touching an irrational (`pi`, `sqrt(2)`) is `~`
however short it prints. `{fraction:@}` rounds nothing unless `.N` is given, so
it marks every exact value `=`.

Scientific notation in base 10 uses `1.2345e3`; in other bases it uses
`mantissa × base^exp` (because `e` is a valid digit in bases ≥ 15).

| `output_format` | `1/3` | `sqrt(2)` | `255` |
|---|---|---|---|
| `{decimal:@}` (default) | `~ 0.33333333333333333` | `~ 1.41421356237309505` | `= 255` |
| `{decimal}` | `0.33333333333333333` | `1.41421356237309505` | `255` |
| `{decimal:.6}` | `0.333333` | `1.414214` | `255.000000` |
| `{fraction:@}` | `= 1/3` | `~` + huge dyadic fraction | `= 255/1` |
| `{fraction:.3~}` | `1/3` | small reduced fraction | `255/1` |
| `{decimal:#:16}` | `0x0.555555…` | `0x1.6a09…` | `0xff` |
| `{decimal} = {decimal:#U:16}` | — | — | `255 = 0xFF` |

> **Note:** apart from the `@` marker, the exact/approximate distinction does
> not change the *shape* of the rendering — the format string alone decides
> decimal vs. fraction. (It only bounds how many digits a non-terminating
> decimal is shown to.) Pick `{fraction}` when you want fractions.

### Config file

A TOML file at the platform config directory (`rat/config.toml`, e.g.
`~/.config/rat/config.toml` on Linux). Run `/config` in the REPL to see the
exact path. Example:

```toml
input_base = 10
output_format = "{decimal} = {decimal:#:16}"
precision = 128
```

### Command-line flags

```
--input-base <N>        --output-format <TEMPLATE>   --precision <BITS>
--config <PATH>         --no-config
```

For example, show a value in both decimal and hex:

```sh
$ rat --output-format "{decimal}  {decimal:#:16}" "255"
255  0xff
```

### REPL commands

| Command | Action |
|---|---|
| `/set <key> <value>` | change a setting for this session |
| `/set [<key>]` | list the settings, or print full documentation for one |
| `/config` | show the current settings and config-file path |
| `/vars` | list defined variables |
| `/help` | show help |
| `/quit` | exit (also `Ctrl-D`) |

```
> /set output_format fraction
output_format = {fraction:@}
> 1 / 3
= 1/3
> /set output_format {decimal:.4}
output_format = {decimal:.4}
> 1 / 3
0.3333
```

`/set` with no value documents instead of assigning, so `/set output_format`
prints the full template reference (placeholders, flags, named formats and
examples) without changing anything.

## How precision works

Exact arithmetic (`+ - * / //`, integer powers) is closed over rationals, so it
never loses precision regardless of how large or small the numbers get. Only
operations that are mathematically irrational — roots, logs, trig, `pi`, `e` —
need approximation, because no finite fraction (or decimal) equals them. Those
are computed at the configured working precision (default 64 bits) and tagged as
approximate; the result is then shown as a decimal rather than a fraction. Set
`precision` higher when you need more accurate irrational results.

## Development

```sh
cargo test                  # unit + integration tests
cargo clippy --all-targets  # lints
```

See `CLAUDE.md` for the architecture and the design of the number model.

## License

Unspecified; this is a personal/vibecoded project.
