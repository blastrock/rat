# rat

An arbitrary-precision command-line calculator with a REPL, in the spirit of
`bc`.

`rat` keeps numbers exact for as long as it can. Arithmetic is done on fractions
of big integers, so `1/3 + 1/3` is exactly `2/3` and `0.1 + 0.2` is exactly
`3/10` — no floating-point surprises. Values that are genuinely irrational
(`sqrt(2)`, `pi`, `sin(1)`) are computed at a configurable precision and shown
as decimals, clearly distinguished from exact results.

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
- Configurable output: multiple bases at once, decimals vs. fractions, classic
  vs. scientific notation, rounding, and zero trimming.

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
7
> a = 2 ** 64
18446744073709551616
> a // 1000
18446744073709551
> sqrt(2)
1.414213562373
```

The prompt is `>`. You type an expression, and the result appears on the next
line with no prefix. While typing, a dimmed `= …` preview of the result is shown
after the cursor.

One-shot evaluation (prints the result and exits):

```sh
$ rat "2 ** 100"
1267650600228229401496703205376
```

Reading from a pipe (one expression per line, state is shared across lines):

```sh
$ printf 'a = 10\na * a\n_ + 1\n' | rat
10
100
101
```

## Expression syntax

| Category | Syntax |
|---|---|
| Arithmetic | `+`  `-`  `*`  `/`  `//` (floor division)  `%` (floor remainder)  `**` (power) |
| Bitwise (integers only) | `&`  `|`  `^`  `~`  `<<`  `>>` |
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
| `output_bases` | `[10]` | base(s) the result is shown in |
| `prefix` | `true` | add `0x`/`0o`/`0b` to non-decimal output |
| `decimals` | `12` | fractional digits for decimal output |
| `notation` | `classic` | `classic` or `scientific` |
| `trim_zeros` | `true` | drop meaningless trailing zeros |
| `fractions` | `auto` | `auto` (exact→fraction, approx→decimal), `always`, or `never` |
| `precision` | `64` | working precision in bits for irrational computations |

### Config file

A TOML file at the platform config directory (`rat/config.toml`, e.g.
`~/.config/rat/config.toml` on Linux). Run `/config` in the REPL to see the
exact path. Example:

```toml
output_bases = [10, 16]
decimals = 20
fractions = "never"
notation = "scientific"
```

### Command-line flags

```
--input-base <N>        --output-base <LIST>     --decimals <N>
--notation <MODE>       --fractions <MODE>       --precision <BITS>
--prefix / --no-prefix  --trim-zeros / --no-trim-zeros
--config <PATH>         --no-config
```

For example, show a value in both decimal and hex with four decimal places:

```sh
$ rat --output-base 10,16 --decimals 4 "255"
255  0xff
```

### REPL commands

| Command | Action |
|---|---|
| `/set <key> <value>` | change a setting for this session |
| `/config` | show the current settings and config-file path |
| `/vars` | list defined variables |
| `/help` | show help |
| `/quit` | exit (also `Ctrl-D`) |

```
> /set fractions never
fractions = never
> 1 / 3
0.333333333333
> /set decimals 4
decimals = 4
> 1 / 3
0.3333
```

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
