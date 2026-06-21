//! `rat` command-line entry point.
//!
//! Resolves settings (defaults → config file → CLI flags), then dispatches to
//! one of three modes:
//!
//! * a one-shot expression given as arguments (`rat "1 + 2"`),
//! * batch evaluation of piped stdin (`echo 1+2 | rat`),
//! * the interactive REPL (a terminal with no expression argument).

use std::cell::RefCell;
use std::io::{BufRead, IsTerminal};
use std::path::PathBuf;
use std::process::ExitCode;
use std::rc::Rc;

use clap::Parser;

use rat::config::{self, FractionMode, Notation, PartialSettings, Settings};
use rat::repl::{self, LineResult, Session};

/// An arbitrary-precision REPL calculator.
#[derive(Parser)]
#[command(name = "rat", version, about, long_about = None)]
struct Cli {
    /// Expression to evaluate; if omitted, start the interactive REPL.
    #[arg(trailing_var_arg = true, value_name = "EXPR")]
    expr: Vec<String>,

    /// Base for reading bare numeric literals.
    #[arg(long, value_name = "N")]
    input_base: Option<u32>,
    /// Output base(s), comma-separated, e.g. `10,16`.
    #[arg(long, value_name = "LIST", value_delimiter = ',')]
    output_base: Option<Vec<u32>>,
    /// Number of fractional digits for decimal output.
    #[arg(long, value_name = "N")]
    decimals: Option<usize>,
    /// Decimal layout.
    #[arg(long, value_name = "MODE")]
    notation: Option<Notation>,
    /// When to render values as fractions.
    #[arg(long, value_name = "MODE")]
    fractions: Option<FractionMode>,
    /// Working precision in bits for irrational computations.
    #[arg(long, value_name = "BITS")]
    precision: Option<usize>,

    /// Show `0x`/`0o`/`0b` prefixes on non-decimal output.
    #[arg(long)]
    prefix: bool,
    /// Hide non-decimal prefixes.
    #[arg(long, conflicts_with = "prefix")]
    no_prefix: bool,
    /// Trim meaningless trailing zeros.
    #[arg(long)]
    trim_zeros: bool,
    /// Keep meaningless trailing zeros.
    #[arg(long, conflicts_with = "trim_zeros")]
    no_trim_zeros: bool,

    /// Read settings from a specific config file.
    #[arg(long, value_name = "PATH")]
    config: Option<PathBuf>,
    /// Ignore any config file.
    #[arg(long, conflicts_with = "config")]
    no_config: bool,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let settings = resolve_settings(&cli);

    // Mode 1: a one-shot expression supplied on the command line.
    if !cli.expr.is_empty() {
        let mut session = Session::new(settings);
        let line = cli.expr.join(" ");
        let color = std::io::stdout().is_terminal();
        return exit_code(repl::handle_line(&mut session, &line, color, false));
    }

    // Mode 2: piped stdin (not a terminal) is evaluated line by line.
    if !std::io::stdin().is_terminal() {
        return run_batch(settings);
    }

    // Mode 3: interactive REPL.
    let shared = Rc::new(RefCell::new(Session::new(settings)));
    match repl::run_interactive(shared, config::history_file_path()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Build the effective settings: defaults, then the config file, then CLI flags.
fn resolve_settings(cli: &Cli) -> Settings {
    let file = if cli.no_config {
        PartialSettings::default()
    } else {
        let path = cli.config.clone().or_else(config::config_file_path);
        match path.as_deref().map(config::load_file) {
            Some(Ok(partial)) => partial,
            Some(Err(msg)) => {
                eprintln!("warning: {msg}");
                PartialSettings::default()
            }
            None => PartialSettings::default(),
        }
    };

    let cli_overrides = PartialSettings {
        input_base: cli.input_base,
        output_bases: cli.output_base.clone(),
        prefix: tristate(cli.prefix, cli.no_prefix),
        decimals: cli.decimals,
        notation: cli.notation,
        trim_zeros: tristate(cli.trim_zeros, cli.no_trim_zeros),
        fractions: cli.fractions,
        precision: cli.precision,
    };

    Settings::resolved(file, cli_overrides)
}

/// Read expressions from stdin, one per line, sharing one session.
fn run_batch(settings: Settings) -> ExitCode {
    let mut session = Session::new(settings);
    let color = std::io::stdout().is_terminal();
    let mut failed = false;
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        match repl::handle_line(&mut session, &line, color, false) {
            LineResult::Quit => break,
            LineResult::Failed => failed = true,
            LineResult::Continue => {}
        }
    }
    if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

/// Combine a `--flag` / `--no-flag` pair into an optional override.
fn tristate(yes: bool, no: bool) -> Option<bool> {
    match (yes, no) {
        (true, _) => Some(true),
        (_, true) => Some(false),
        _ => None,
    }
}

fn exit_code(outcome: LineResult) -> ExitCode {
    match outcome {
        LineResult::Failed => ExitCode::FAILURE,
        _ => ExitCode::SUCCESS,
    }
}
