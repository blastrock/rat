//! End-to-end tests that run the compiled `rat` binary.
//!
//! These exercise the real argument parsing, evaluation, formatting and exit
//! codes. Every invocation passes `--no-config` so the developer's own config
//! file cannot influence the results.

use std::io::Write;
use std::process::{Command, Output, Stdio};

/// Run `rat --no-config <args...>` with no stdin.
fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rat"))
        .arg("--no-config")
        .args(args)
        .output()
        .expect("failed to run rat")
}

/// Trimmed stdout of a successful one-shot evaluation.
fn eval(args: &[&str]) -> String {
    let out = run(args);
    assert!(
        out.status.success(),
        "expected success for {args:?}, stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim_end().to_string()
}

/// Run with the given stdin, returning trimmed stdout and success flag.
fn pipe(input: &str, args: &[&str]) -> (String, bool) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_rat"))
        .arg("--no-config")
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("failed to spawn rat");
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    (
        String::from_utf8_lossy(&out.stdout).trim_end().to_string(),
        out.status.success(),
    )
}

#[test]
fn one_shot_arithmetic() {
    // The default format marks exact results with `=`.
    assert_eq!(eval(&["1 + 2 * 3"]), "= 7");
    assert_eq!(eval(&["(1 + 2) * 3"]), "= 9");
    assert_eq!(eval(&["2 ** 100"]), "= 1267650600228229401496703205376");
}

#[test]
fn one_shot_exact_fractions() {
    // Exact arithmetic, rendered as fractions via the format string.
    assert_eq!(eval(&["--output-format", "{fraction}", "1/3 + 1/3"]), "2/3");
    // 0.1 + 0.2 is exactly 3/10.
    assert_eq!(
        eval(&["--output-format", "{fraction}", "0.1 + 0.2"]),
        "3/10"
    );
}

#[test]
fn one_shot_roots_and_constants() {
    // A perfect root stays exact; an irrational one is marked approximate.
    assert_eq!(eval(&["sqrt(16)"]), "= 4");
    // The default {decimal} shows all digits the 64-bit precision justifies.
    assert_eq!(eval(&["sqrt(2)"]), "~ 1.41421356237309505");
    assert_eq!(eval(&["pi"]), "~ 3.14159265358979324");
}

#[test]
fn default_decimal_is_arbitrary_precision() {
    // Exact values with a finite decimal are shown in full, not rounded to a
    // fixed width (10^-30 used to round to 0).
    assert_eq!(eval(&["10 ** -30"]), "= 0.000000000000000000000000000001");
    // Raising precision shows more digits of a non-terminating value. Those
    // digits only approximate 1/3, so the default format marks them `~`.
    assert_eq!(eval(&["1/3"]), "~ 0.33333333333333333");
    assert_eq!(
        eval(&["--precision", "128", "1/3"]),
        "~ 0.333333333333333333333333333333333333"
    );
}

#[test]
fn exactness_marker_reflects_the_printed_digits() {
    // The marker follows the text, not just the value: 1/3 rounds in base 10
    // but terminates in base 3, and an approximation is `~` however it prints.
    assert_eq!(eval(&["--output-format", "{decimal:@:3}", "1/3"]), "= 0.1");
    assert_eq!(eval(&["--output-format", "{decimal:.2@}", "1/3"]), "~ 0.33");
    assert_eq!(eval(&["--output-format", "{decimal:.2@}", "1/4"]), "= 0.25");
    // The tag is contagious, so anything touching pi is approximate.
    assert_eq!(eval(&["--output-format", "{decimal:@}", "pi - pi"]), "~ 0");
}

#[test]
fn output_format_bases_and_prefix() {
    assert_eq!(eval(&["--output-format", "{decimal:#:16}", "255"]), "0xff");
    assert_eq!(
        eval(&["--output-format", "{decimal}  {decimal:#:16}", "255"]),
        "255  0xff"
    );
    assert_eq!(eval(&["--output-format", "{decimal::16}", "255"]), "ff");
    assert_eq!(eval(&["--output-format", "{decimal:#U:16}", "255"]), "0xFF");
    assert_eq!(eval(&["0xFF & 0x0F"]), "= 15");
}

#[test]
fn output_format_decimal_and_scientific() {
    assert_eq!(eval(&["--output-format", "{decimal:.4}", "2/3"]), "0.6667");
    assert_eq!(eval(&["--output-format", "{decimal:.3}", "1/8"]), "0.125");
    assert_eq!(
        eval(&["--output-format", "{decimal:e.4}", "12345/10"]),
        "1.2345e3"
    );
    // Scientific generalises to other bases.
    assert_eq!(
        eval(&["--output-format", "{decimal:e.4:16}", "1/3"]),
        "5.5555 × 16^-1"
    );
}

#[test]
fn output_format_fraction_precision() {
    assert_eq!(
        eval(&["--output-format", "{fraction:.3}", "3001/3000"]),
        "300/300"
    );
    assert_eq!(
        eval(&["--output-format", "{fraction:.3~}", "3001/3000"]),
        "1/1"
    );
}

#[test]
fn output_format_named_presets() {
    assert_eq!(eval(&["--output-format", "hexadecimal", "255"]), "0xff");
    assert_eq!(eval(&["--output-format", "binary", "255"]), "0b11111111");
    assert_eq!(eval(&["--output-format", "octal", "255"]), "0o377");
    assert_eq!(eval(&["--output-format", "fraction", "1/3"]), "= 1/3");
    assert_eq!(
        eval(&["--output-format", "programming", "255"]),
        "255  0xff  0b11111111"
    );
    assert_eq!(eval(&["--output-format", "default", "1/8"]), "= 0.125");
}

#[test]
fn pipe_mode_set_named_format() {
    let (out, ok) = pipe("/set output_format programming\n255\n", &[]);
    assert!(ok);
    // The echo shows the template the name expanded to.
    assert!(
        out.contains("output_format = {decimal}  {decimal:#:16}  {decimal:#:2}"),
        "stdout was: {out:?}"
    );
    assert!(out.contains("255  0xff  0b11111111"), "stdout was: {out:?}");
}

#[test]
fn invalid_output_format_is_rejected() {
    let out = run(&["--output-format", "{bogus}", "1"]);
    // Falls back to the default and warns rather than aborting.
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("output_format"));
}

#[test]
fn errors_set_exit_code() {
    let out = run(&["1 / 0"]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("division by zero"));

    let out = run(&["2 +"]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("syntax error"));
}

#[test]
fn pipe_mode_shares_state() {
    // An assignment echoes the value it bound, so `a = 10` prints `10`.
    let (out, ok) = pipe("1 + 2\na = 10\na * 2\n_ + 1\n", &[]);
    assert!(ok);
    assert_eq!(out, "= 3\n= 10\n= 20\n= 21");
}

#[test]
fn pipe_mode_handles_set_command() {
    let (out, ok) = pipe("/set output_format {decimal:.2}\n1/3\n", &[]);
    assert!(ok);
    assert!(out.contains("0.33"), "stdout was: {out:?}");
}

#[test]
fn pipe_mode_set_preserves_spacing() {
    // The double space between placeholders must survive `/set`.
    let (out, ok) = pipe("/set output_format {decimal}  {decimal:#:16}\n255\n", &[]);
    assert!(ok);
    assert!(out.contains("255  0xff"), "stdout was: {out:?}");
}

#[test]
fn pipe_mode_reports_failure_exit_code() {
    // A bad line should make the overall run fail, but later lines still run.
    let (out, ok) = pipe("1 / 0\n2 + 2\n", &[]);
    assert!(!ok);
    assert!(out.contains('4'));
}
