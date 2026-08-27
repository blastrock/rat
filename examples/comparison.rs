//! Generates the calculator comparison tables used in the README.
//!
//! ```sh
//! cargo build --release                     # the tables probe the real binary
//! cargo run --release --example comparison
//! ```
//!
//! The file is deliberately in two halves:
//!
//! * **Part 1 — test vectors.** `TOOLS` and `GROUPS` declare what gets run, and
//!   `probe` shells out to collect raw output. Nothing here formats.
//! * **Part 2 — rendering.** `render` turns the collected grid into aligned
//!   text. Nothing here runs anything.
//!
//! Tool output is reproduced **verbatim**: the only liberties taken are
//! trimming surrounding whitespace, picking one line of a multi-line answer,
//! and eliding the middle of very long values (always marked with the full
//! length). Nothing is re-formatted or normalised — `1E-100` and
//! `0.000…0001` are the same number and both tools are right, so the table
//! shows what each one actually printed and lets the reader judge.

use std::io::Write;
use std::process::{Command, Stdio};

// ══════════════════════════ Part 1 — test vectors ══════════════════════════

/// Working precision every tool is asked for. 256 bits ≈ 77 decimal digits.
const PRECISION_BITS: u32 = 256;
const PRECISION_DIGITS: u32 = 77;

/// π to 100 places, used to score how much of each tool's answer is right.
const PI_REFERENCE: &str =
    "3.1415926535897932384626433832795028841971693993751058209749445923078164062862089986280348253421170679";

/// A tool under comparison.
struct Tool {
    /// Column heading, and the key `Case::over` entries are matched against.
    name: &'static str,
    kind: Kind,
    /// How this tool spells exponentiation; `**` in a case is rewritten to it.
    power: &'static str,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Rat,
    Bc,
    Python,
    Fend,
    Qalc,
    Calc,
}

/// Column order: rat first, then most to least accurate overall.
///
/// The ranking is a judgement about the results below, not something the
/// script computes — π is the only vector with a machine-checkable verdict,
/// and one vector is not a ranking. The reasoning, worst failure first:
///
/// * `qalc` — exact rationals, honours the precision setting, and every digit
///   it printed of π is right. Nothing here catches it out.
/// * `calc` — exact rationals and the deepest π of the group, but its display
///   drops values below the configured width entirely (`10^-100` renders as
///   `~0.000…000`, the significant part gone) and it refuses base 3.
/// * `fend` — never prints a wrong digit, but has no precision setting at all,
///   so anything irrational stops at ~10 digits. Correct, and short.
/// * `bc -l` — the best π of the group, yet it truncates rationals before
///   using them (`1/3*3` is `0.999…`), loses `10^-100` to `0`, and converts
///   fractions to other bases by digit-mangling its own decimal expansion.
/// * `python3` — arbitrary-precision integers, but silently IEEE double the
///   moment a literal grows a `.`, which is the easiest trap here to fall into.
const TOOLS: &[Tool] = &[
    Tool { name: "rat",     kind: Kind::Rat,    power: "**" },
    Tool { name: "qalc",    kind: Kind::Qalc,   power: "^"  },
    Tool { name: "calc",    kind: Kind::Calc,   power: "^"  },
    Tool { name: "fend",    kind: Kind::Fend,   power: "^"  },
    Tool { name: "bc -l",   kind: Kind::Bc,     power: "^"  },
    Tool { name: "python3", kind: Kind::Python, power: "**" },
];

/// How one tool is asked one question.
enum Probe {
    /// A canonical expression (`**` for powers), rewritten for the tool.
    Expr(&'static str),
    /// A verbatim argv, for the cases that are *about* command-line flags.
    /// A leading `rat` is replaced by the path to the built binary.
    Argv(&'static [&'static str]),
    /// The tool cannot express this; the string says why.
    Missing(&'static str),
}

struct Case {
    label: &'static str,
    /// Canonical expression, used for every tool without an override.
    expr: &'static str,
    /// Per-tool deviations, keyed by `Tool::name`.
    over: &'static [(&'static str, Probe)],
    /// Footnote printed under the table; empty for none.
    note: &'static str,
}

struct Group {
    title: &'static str,
    blurb: &'static str,
    cases: &'static [Case],
}

const GROUPS: &[Group] = &[
    Group {
        title: "Exact arithmetic: the classic float traps",
        blurb: "Every calculator here that keeps numbers as exact rationals gets these \
                right. This is table stakes, not a rat differentiator — the interesting \
                column is python3, which is only as exact as the literals you hand it.",
        cases: &[
            Case { label: "0.1 + 0.2", expr: "0.1 + 0.2", over: &[], note: "" },
            Case { label: "(0.1 + 0.2) - 0.3", expr: "(0.1 + 0.2) - 0.3", over: &[], note: "" },
            Case { label: "1.1 ** 10", expr: "1.1 ** 10", over: &[],
                   note: "the exact value is 2.5937424601; a float lands on ...010000002" },
            Case { label: "1/3 * 3", expr: "1/3 * 3", over: &[],
                   note: "bc truncates 1/3 to `scale` digits first, so the 3 never comes back" },
            Case { label: "0.3 - 0.1 - 0.2", expr: "0.3 - 0.1 - 0.2", over: &[], note: "" },
        ],
    },
    Group {
        title: "Integer or decimal? Same expression, two answers",
        blurb: "python3 has arbitrary-precision integers but IEEE doubles for anything \
                with a decimal point, so the answer changes when a literal gains a `.0`. \
                For every other tool the two rows are identical — that is the point.",
        cases: &[
            Case { label: "2 ** 64", expr: "2 ** 64", over: &[], note: "" },
            Case { label: "2.0 ** 64", expr: "2.0 ** 64", over: &[],
                   note: "one character of difference costs python3 all 20 digits" },
            Case { label: "10 ** 400", expr: "10 ** 400", over: &[], note: "" },
            Case { label: "10.0 ** 400", expr: "10.0 ** 400", over: &[],
                   note: "1e308 is the end of the double range" },
            Case { label: "(2**53 + 1) - 2**53", expr: "(2 ** 53 + 1) - 2 ** 53", over: &[], note: "" },
            Case { label: "(2.0**53 + 1) - 2.0**53", expr: "(2.0 ** 53 + 1) - 2.0 ** 53", over: &[],
                   note: "2^53 is where doubles stop being able to count by one" },
        ],
    },
    Group {
        title: "Magnitude: very large and very small",
        blurb: "Exactness is no help if the value cannot be represented, or if the \
                display throws it away.",
        cases: &[
            Case { label: "10 ** -100", expr: "10 ** -100", over: &[],
                   note: "bc's `scale` is a digit count, not a magnitude" },
            Case { label: "2 ** -100", expr: "2 ** -100", over: &[],
                   note: "exactly 7.888...e-31, a terminating 100-place decimal" },
            Case { label: "100!", expr: "fact(100)", over: &[
                       ("bc -l",   Probe::Missing("no factorial")),
                       ("python3", Probe::Expr("math.factorial(100)")),
                       ("fend",    Probe::Expr("100!")),
                       ("qalc",    Probe::Expr("100!")),
                       ("calc",    Probe::Expr("100!")),
                   ], note: "158 digits, exact" },
            Case { label: "sqrt(10 ** 100)", expr: "sqrt(10 ** 100)", over: &[
                       ("python3", Probe::Expr("math.isqrt(10 ** 100)")),
                   ], note: "a perfect square: the answer is exactly 10^50" },
        ],
    },
    Group {
        title: "Precision: every tool asked for 256 bits / 77 digits",
        blurb: "rat, bc, qalc and calc all take a precision setting and honour it; fend \
                has no precision knob at all, and python3's floats are fixed at 53 bits. \
                No tool here prints a wrong digit — the question is how many digits it \
                will give you. See the scoreboard below the table.",
        cases: &[
            Case { label: "pi", expr: "pi", over: &[
                       ("bc -l",   Probe::Expr("4*a(1)")),
                       ("python3", Probe::Expr("math.pi")),
                       ("calc",    Probe::Expr("pi()")),
                   ], note: "bc has no pi constant; 4*atan(1) is the idiom. calc needs pi()" },
            Case { label: "sqrt(2)", expr: "sqrt(2)", over: &[
                       ("python3", Probe::Expr("math.sqrt(2)")),
                   ], note: "" },
            Case { label: "1/3", expr: "1/3", over: &[], note: "" },
            Case { label: "ln(2)", expr: "ln(2)", over: &[
                       ("bc -l",   Probe::Expr("l(2)")),
                       ("python3", Probe::Expr("math.log(2)")),
                       ("fend",    Probe::Expr("ln(2)")),
                       ("qalc",    Probe::Expr("ln(2)")),
                       ("calc",    Probe::Expr("ln(2)")),
                   ], note: "" },
        ],
    },
    Group {
        title: "Output: fractions, bases, and several at once",
        blurb: "Where rat actually differs. A single `output_format` template decides \
                the whole rendering, so multiple bases in one line is a format string \
                rather than a mode switch.",
        cases: &[
            Case { label: "1/7 as a fraction", expr: "1/7", over: &[
                       ("rat",     Probe::Argv(&["rat", "--no-config", "--output-format", "{fraction}", "1/7"])),
                       ("bc -l",   Probe::Missing("decimal only")),
                       ("python3", Probe::Expr("Fraction(1, 7)")),
                       ("fend",    Probe::Expr("1/7 to fraction")),
                       ("qalc",    Probe::Expr("1/7 to fraction")),
                       ("calc",    Probe::Expr("config(\"mode\", \"frac\"),,1/7")),
                   ], note: "" },
            Case { label: "1/1 + 1/2 + ... + 1/10", expr: "1/1+1/2+1/3+1/4+1/5+1/6+1/7+1/8+1/9+1/10", over: &[
                       ("rat",     Probe::Argv(&["rat", "--no-config", "--output-format", "{fraction}",
                                                 "1/1+1/2+1/3+1/4+1/5+1/6+1/7+1/8+1/9+1/10"])),
                       ("bc -l",   Probe::Missing("decimal only")),
                       ("python3", Probe::Expr("sum(Fraction(1, n) for n in range(1, 11))")),
                       ("fend",    Probe::Expr("(1/1+1/2+1/3+1/4+1/5+1/6+1/7+1/8+1/9+1/10) to fraction")),
                       ("qalc",    Probe::Expr("(1/1+1/2+1/3+1/4+1/5+1/6+1/7+1/8+1/9+1/10) to fraction")),
                       ("calc",    Probe::Expr("config(\"mode\", \"frac\"),,1/1+1/2+1/3+1/4+1/5+1/6+1/7+1/8+1/9+1/10")),
                   ], note: "the exact answer is 7381/2520" },
            Case { label: "0.1 in base 2", expr: "0.1", over: &[
                       ("rat",     Probe::Argv(&["rat", "--no-config", "--output-format", "{decimal:#:2}", "0.1"])),
                       ("bc -l",   Probe::Expr("obase=2; 0.1")),
                       ("python3", Probe::Missing("no fractional base output")),
                       ("fend",    Probe::Expr("0.1 to base 2")),
                       ("qalc",    Probe::Expr("0.1 to binary")),
                       ("calc",    Probe::Expr("base(2),,0.1")),
                   ], note: "0.1 is a repeating binary fraction — this is *why* floats break" },
            Case { label: "1/3 in base 3", expr: "1/3", over: &[
                       ("rat",     Probe::Argv(&["rat", "--no-config", "--output-format", "{decimal::3}", "1/3"])),
                       ("bc -l",   Probe::Expr("obase=3; 1/3")),
                       ("python3", Probe::Missing("no fractional base output")),
                       ("fend",    Probe::Expr("1/3 to base 3")),
                       ("qalc",    Probe::Expr("1/3 to base 3")),
                       ("calc",    Probe::Expr("base(3),,1/3")),
                   ], note: "repeating in base 10, exactly 0.1 in base 3; bc converts its \
                             decimal approximation digit by digit and lands somewhere else" },
            Case { label: "255 in dec + hex + bin", expr: "255", over: &[
                       ("rat",     Probe::Argv(&["rat", "--no-config", "--output-format",
                                                 "{decimal}  {decimal:#:16}  {decimal:#:2}", "255"])),
                       ("bc -l",   Probe::Missing("one obase at a time")),
                       ("python3", Probe::Expr("f'{255}  {255:#x}  {255:#b}'")),
                       ("fend",    Probe::Missing("one base per invocation")),
                       ("qalc",    Probe::Expr("255 to bases")),
                       ("calc",    Probe::Missing("one base at a time")),
                   ], note: "" },
        ],
    },
];

/// Locates the rat binary: `$RAT_BIN`, then release, then debug.
fn rat_bin() -> String {
    if let Ok(p) = std::env::var("RAT_BIN") {
        return p;
    }
    for candidate in ["target/release/rat", "target/debug/rat"] {
        if std::path::Path::new(candidate).exists() {
            return candidate.to_string();
        }
    }
    "target/release/rat".to_string()
}

/// Rewrites a canonical expression into one tool's dialect.
fn dialect(tool: &Tool, expr: &str) -> String {
    expr.replace("**", tool.power)
}

/// Runs one command, returning its output with `stderr` folded in.
///
/// `line` picks which line of a multi-line answer to keep: tools that print a
/// banner or an echo of the input answer on the last line.
fn exec(program: &str, args: &[String], stdin: Option<&str>, last_line: bool) -> String {
    let mut child = match Command::new(program)
        .args(args)
        .stdin(if stdin.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    {
        Ok(c) => c,
        Err(_) => return format!("— {program} not installed"),
    };
    if let (Some(text), Some(mut pipe)) = (stdin, child.stdin.take()) {
        let _ = pipe.write_all(text.as_bytes());
    }
    let out = match child.wait_with_output() {
        Ok(o) => o,
        Err(e) => return format!("— {e}"),
    };
    let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
    if text.trim().is_empty() {
        text = String::from_utf8_lossy(&out.stderr).into_owned();
    }
    // bc wraps long numbers with a trailing backslash; join them back up so the
    // value is reported as one number rather than truncated at the fold.
    let text = text.replace("\\\n", "");
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    let picked = if last_line { lines.next_back() } else { lines.next() };
    picked.unwrap_or("(no output)").to_string()
}

/// Asks one tool one question and returns exactly what it printed.
fn probe(tool: &Tool, case: &Case) -> String {
    let over = case
        .over
        .iter()
        .find(|(name, _)| *name == tool.name)
        .map(|(_, p)| p);

    let expr = match over {
        Some(Probe::Missing(why)) => return format!("— {why}"),
        Some(Probe::Argv(argv)) => {
            let program = if argv[0] == "rat" { rat_bin() } else { argv[0].to_string() };
            let args: Vec<String> = argv[1..].iter().map(|s| s.to_string()).collect();
            return exec(&program, &args, None, false);
        }
        Some(Probe::Expr(e)) => (*e).to_string(),
        None => dialect(tool, case.expr),
    };

    match tool.kind {
        Kind::Rat => exec(
            &rat_bin(),
            &["--no-config".into(), "--precision".into(), PRECISION_BITS.to_string(), expr],
            None,
            false,
        ),
        // bc reads from stdin; `scale` is set per invocation.
        Kind::Bc => exec("bc", &["-l".into()], Some(&format!("scale={PRECISION_DIGITS}; {expr}\n")), false),
        Kind::Python => {
            let src = format!(
                "import math\n\
                 from fractions import Fraction\n\
                 from decimal import Decimal, getcontext\n\
                 getcontext().prec = {PRECISION_DIGITS}\n\
                 try:\n    print({expr})\n\
                 except Exception as e:\n    print(type(e).__name__)\n"
            );
            exec("python3", &["-c".into(), src], None, false)
        }
        Kind::Fend => exec("fend", &[expr], None, false),
        // `-p77` and `--precision 77` both mean something else entirely.
        Kind::Qalc => exec(
            "qalc",
            &["-t".into(), "-set".into(), format!("precision {PRECISION_DIGITS}"), expr],
            None,
            true,
        ),
        // calc's display width and its approximation epsilon are separate knobs.
        Kind::Calc => exec(
            "calc",
            &["-p".into(), format!(
                "config(\"display\", {PRECISION_DIGITS}),,config(\"epsilon\", 1e-{PRECISION_DIGITS}),,{expr}"
            )],
            None,
            false,
        ),
    }
}

/// Reports the tool's version string, for the report header.
fn version(tool: &Tool) -> String {
    let (program, args): (String, Vec<String>) = match tool.kind {
        Kind::Rat => (rat_bin(), vec!["--version".into()]),
        Kind::Bc => ("bc".into(), vec!["--version".into()]),
        Kind::Python => ("python3".into(), vec!["--version".into()]),
        Kind::Fend => ("fend".into(), vec!["--version".into()]),
        Kind::Qalc => ("qalc".into(), vec!["-v".into()]),
        Kind::Calc => ("calc".into(), vec!["-v".into()]),
    };
    exec(&program, &args, None, false)
}

/// The π reference truncated to `digits` significant digits.
fn pi_truncated(digits: usize) -> String {
    let all: String = PI_REFERENCE.chars().filter(char::is_ascii_digit).collect();
    let kept: String = all.chars().take(digits).collect();
    format!("{}.{}", &kept[..1], &kept[1..])
}

/// The π reference correctly rounded (half-up) to `digits` significant digits.
///
/// A tool that rounds its last place is not wrong, so scoring against a
/// truncated reference alone would penalise the tools doing the better job.
fn pi_rounded(digits: usize) -> String {
    let all: Vec<char> = PI_REFERENCE.chars().filter(char::is_ascii_digit).collect();
    if digits >= all.len() {
        return pi_truncated(digits);
    }
    let mut kept: Vec<u8> = all[..digits].iter().map(|c| *c as u8 - b'0').collect();
    if all[digits] >= '5' {
        // Propagate the carry; π starts with 3, so it can never overflow to a
        // new leading digit, but the loop handles it for the sake of honesty.
        let mut i = digits;
        loop {
            if i == 0 {
                kept.insert(0, 1);
                kept.pop();
                break;
            }
            i -= 1;
            if kept[i] == 9 {
                kept[i] = 0;
            } else {
                kept[i] += 1;
                break;
            }
        }
    }
    let text: String = kept.iter().map(|d| (d + b'0') as char).collect();
    format!("{}.{}", &text[..1], &text[1..])
}

/// How many digits of π a tool printed, and how many of them are right.
///
/// Both numbers are computed, but the scoreboard only shows the second when it
/// differs from the first: as long as a tool prints nothing but correct digits,
/// how many it will print is the only figure that says anything.
fn pi_digits(printed: &str) -> Option<(usize, usize)> {
    // Tools that flag approximations print a marker first ("approx. 3.14…",
    // "~3.14…"). Skipping it locates the number to score; the table itself
    // still shows whatever the tool printed, marker and all.
    let value = printed.trim_start_matches(|c: char| !c.is_ascii_digit());
    if !value.starts_with("3.") {
        return None;
    }
    let shown = value.chars().filter(char::is_ascii_digit).count();
    // Truncating and rounding the last place are both defensible, so a tool is
    // credited with every digit if it matches either rendering of π.
    if value == pi_truncated(shown) || value == pi_rounded(shown) {
        return Some((shown, shown));
    }
    let matching = value
        .chars()
        .zip(PI_REFERENCE.chars())
        .take_while(|(a, b)| a == b)
        .count();
    // `matching` counts characters, `shown` counts digits: only the "." differs.
    Some((shown, matching.saturating_sub(1)))
}

// ═══════════════════════════ Part 2 — rendering ═══════════════════════════

/// Longest cell rendered in full; longer values get their middle elided.
const MAX_CELL: usize = 24;
/// Characters kept from each end of an elided value.
const KEEP_HEAD: usize = 8;
const KEEP_TAIL: usize = 6;

/// Shortens a long value by eliding its *middle*, always stating the true
/// length so the elision is never mistaken for the tool's own truncation.
///
/// The tail matters as much as the head: `…640625 (102 ch)` is an exact value
/// carried to its last digit, while `…000000 (80 ch)` is the same number with
/// the significant part cut off by the tool's display width.
fn abbreviate(value: &str) -> String {
    let chars: Vec<char> = value.chars().collect();
    // "— reason" cells are prose, not values: eliding them destroys the message.
    if chars.len() <= MAX_CELL || value.starts_with('—') {
        return value.to_string();
    }
    let head: String = chars[..KEEP_HEAD].iter().collect();
    let tail: String = chars[chars.len() - KEEP_TAIL..].iter().collect();
    format!("{head}…{tail} ({} ch)", chars.len())
}

fn rule(width: usize) -> String {
    "─".repeat(width)
}

/// Prints one group as an aligned table with its footnotes.
fn render(group: &Group, rows: &[(&Case, Vec<String>)]) {
    println!("\n{}", group.title.to_uppercase());
    println!("{}", rule(group.title.chars().count()));
    for line in wrap(group.blurb, 96) {
        println!("{line}");
    }
    println!();

    let cells: Vec<Vec<String>> = rows
        .iter()
        .map(|(_, values)| values.iter().map(|v| abbreviate(v)).collect())
        .collect();

    // Footnote markers are part of the label, so they must be built before the
    // column is measured or the marked rows shift out of alignment.
    let mut notes: Vec<(usize, &str)> = Vec::new();
    let labels: Vec<String> = rows
        .iter()
        .map(|(case, _)| {
            if case.note.is_empty() {
                case.label.to_string()
            } else {
                notes.push((notes.len() + 1, case.note));
                format!("{} [{}]", case.label, notes.len())
            }
        })
        .collect();
    let label_width = labels
        .iter()
        .map(|l| l.chars().count())
        .max()
        .unwrap_or(0);
    let widths: Vec<usize> = TOOLS
        .iter()
        .enumerate()
        .map(|(i, tool)| {
            cells
                .iter()
                .map(|row| row[i].chars().count())
                .chain(std::iter::once(tool.name.chars().count()))
                .max()
                .unwrap_or(0)
        })
        .collect();

    print!("{:<label_width$}", "");
    for (tool, width) in TOOLS.iter().zip(&widths) {
        print!("  {:<width$}", tool.name);
    }
    println!();
    print!("{}", rule(label_width));
    for width in &widths {
        print!("  {}", rule(*width));
    }
    println!();

    for (label, row) in labels.iter().zip(&cells) {
        print!("{label:<label_width$}");
        for (value, width) in row.iter().zip(&widths) {
            print!("  {value:<width$}");
        }
        println!();
    }
    for (n, note) in &notes {
        println!("  [{n}] {note}");
    }
}

/// Minimal greedy word wrap, so the prose blurbs stay readable in a terminal.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut current = String::new();
    for word in text.split_whitespace() {
        if !current.is_empty() && current.chars().count() + 1 + word.chars().count() > width {
            lines.push(std::mem::take(&mut current));
        }
        if !current.is_empty() {
            current.push(' ');
        }
        current.push_str(word);
    }
    if !current.is_empty() {
        lines.push(current);
    }
    lines
}

/// Prints the π scoreboard: the point of the `precision` setting, in one place.
fn pi_scoreboard(rows: &[(&Case, Vec<String>)]) {
    let Some((_, values)) = rows.iter().find(|(case, _)| case.label == "pi") else {
        return;
    };
    println!("\nDIGITS OF PI");
    println!("{}", rule(13));
    for (tool, printed) in TOOLS.iter().zip(values) {
        match pi_digits(printed) {
            // Every digit right: the count is the whole story.
            Some((shown, correct)) if shown == correct => {
                println!("  {:<9} {shown:>3}", tool.name);
            }
            Some((shown, correct)) => {
                println!("  {:<9} {shown:>3}  (only {correct} of them correct)", tool.name);
            }
            None => println!("  {:<9} {:>3}  ({printed})", tool.name, "—"),
        }
    }
    println!("\n  All {PRECISION_BITS} bits ({PRECISION_DIGITS} digits) were asked for. fend and python3 have no");
    println!("  precision setting to ask with; rat holds back two digits as a guard.");
}

fn main() {
    println!("rat — comparison against other arbitrary-precision calculators");
    println!("{}", rule(62));
    println!("\nEvery tool is asked for {PRECISION_BITS} bits of working precision");
    println!("({PRECISION_DIGITS} decimal digits) wherever it supports the idea:\n");
    println!("  rat      --precision {PRECISION_BITS}");
    println!("  bc -l    scale={PRECISION_DIGITS}");
    println!("  python3  (not configurable: 53-bit float, exact int)");
    println!("  fend     (not configurable)");
    println!("  qalc     -set 'precision {PRECISION_DIGITS}'");
    println!("  calc     config(\"display\", {PRECISION_DIGITS}), config(\"epsilon\", 1e-{PRECISION_DIGITS})");
    println!("\nColumns run rat first, then most to least accurate overall");
    println!("(see the note on TOOLS in the source for the reasoning).");
    println!("\nVersions:");
    for tool in TOOLS {
        println!("  {:<9} {}", tool.name, version(tool));
    }

    for group in GROUPS {
        let rows: Vec<(&Case, Vec<String>)> = group
            .cases
            .iter()
            .map(|case| (case, TOOLS.iter().map(|tool| probe(tool, case)).collect()))
            .collect();
        render(group, &rows);
        if group.title.starts_with("Precision") {
            pi_scoreboard(&rows);
        }
    }
}
