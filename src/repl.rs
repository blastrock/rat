//! The interactive REPL and the line-processing shared with batch mode.
//!
//! [`handle_line`] is the single entry point that turns one line of input into
//! output (a result, an error, or the effect of a `/` command). It is used both
//! by the interactive loop ([`run_interactive`]) and by the non-interactive
//! batch/one-shot paths in `main`, so behaviour is identical everywhere.
//!
//! Interactive editing is provided by [`rustyline`] through [`RatHelper`], which
//! implements:
//!
//! * [`Highlighter`] — colours the line as it is typed;
//! * [`Hinter`] — shows the live `= result` preview after the cursor;
//! * [`Validator`] — keeps reading while parentheses are unbalanced.
//!
//! The editor owns the helper, while the main loop needs the same evaluation
//! state, so the [`Session`] is shared through an `Rc<RefCell<…>>`. rustyline
//! only calls the helper synchronously during `readline`, so the borrows never
//! overlap with the loop's mutable borrow.

use std::cell::RefCell;
use std::io::IsTerminal;
use std::path::PathBuf;
use std::rc::Rc;

use rustyline::completion::{Completer, Pair};
use rustyline::error::ReadlineError;
use rustyline::highlight::{CmdKind, Highlighter};
use rustyline::hint::{Hint, Hinter};
use rustyline::history::DefaultHistory;
use rustyline::validate::{ValidationContext, ValidationResult, Validator};
use rustyline::{Context as RlContext, Editor, Helper};

use crate::config::Settings;
use crate::error::Error;
use crate::eval::Context;
use crate::{format, functions, highlight};

/// All mutable evaluation state for a session: the variable/precision context
/// and the formatting settings.
pub struct Session {
    /// Evaluation context (variables, precision, constant cache).
    pub ctx: Context,
    /// Formatting and parsing settings.
    pub settings: Settings,
}

impl Session {
    /// Create a session whose evaluation precision matches `settings`.
    pub fn new(settings: Settings) -> Self {
        Session {
            ctx: Context::new(settings.precision),
            settings,
        }
    }
}

/// What a processed line means for the caller's control flow.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineResult {
    /// Handled normally; keep going.
    Continue,
    /// The user asked to quit.
    Quit,
    /// The line produced an error (used for batch exit codes).
    Failed,
}

/// Evaluate or act on a single line.
///
/// * `color` enables ANSI colouring of the output.
/// * `interactive` enables the caret pointing at syntax-error positions (which
///   only lines up under the `> ` prompt).
pub fn handle_line(
    session: &mut Session,
    line: &str,
    color: bool,
    interactive: bool,
) -> LineResult {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return LineResult::Continue;
    }
    if trimmed.starts_with('/') {
        return handle_meta(session, trimmed, color);
    }
    match session.ctx.eval_str(line, session.settings.input_base) {
        Ok(value) => {
            let formatted = format::format_number(&value, &session.settings);
            let shown = if color {
                highlight::highlight_result(&formatted)
            } else {
                formatted
            };
            println!("{shown}");
            LineResult::Continue
        }
        Err(e) => {
            report_error(&e, color, interactive);
            LineResult::Failed
        }
    }
}

/// Handle a `/`-prefixed meta command.
fn handle_meta(session: &mut Session, command: &str, color: bool) -> LineResult {
    let mut parts = command.split_whitespace();
    let name = parts.next().unwrap_or("");
    match name {
        "/quit" | "/exit" | "/q" => LineResult::Quit,
        "/help" | "/h" | "/?" => {
            print_help();
            LineResult::Continue
        }
        "/vars" => {
            print_vars(session);
            LineResult::Continue
        }
        "/config" | "/get" | "/settings" => {
            print_config(session);
            LineResult::Continue
        }
        "/set" => set_command(session, parts.collect(), color),
        other => {
            report_message(&format!("unknown command '{other}' (try /help)"), color);
            LineResult::Failed
        }
    }
}

/// Implement `/set <key> <value>`.
fn set_command(session: &mut Session, args: Vec<&str>, color: bool) -> LineResult {
    let [key, value @ ..] = args.as_slice() else {
        report_message("usage: /set <key> <value>", color);
        return LineResult::Failed;
    };
    if value.is_empty() {
        report_message("usage: /set <key> <value>", color);
        return LineResult::Failed;
    }
    let value = value.join(" ");
    match session.settings.set(key, &value) {
        Ok(()) => {
            // Precision lives in both the settings and the evaluation context.
            session.ctx.set_precision(session.settings.precision);
            println!("{key} = {value}");
            LineResult::Continue
        }
        Err(msg) => {
            report_message(&msg, color);
            LineResult::Failed
        }
    }
}

fn print_help() {
    println!(
        "rat — arbitrary-precision calculator\n\
         \n\
         Operators:  + - * /   //  (floor div)   %  (floor rem)   ** (power)\n\
         Bitwise:    & | ^ ~   << >>   (integers only)\n\
         Literals:   0x.. 0b.. 0o..   1_000   3.14   1.5e-3\n\
         Variables:  a = 18    _ is the last result\n\
         \n\
         Functions:  {}\n\
         Constants:  {}\n\
         \n\
         Commands:\n\
         \x20 /set <key> <value>   change a setting for this session\n\
         \x20 /config              show the current settings\n\
         \x20 /vars                list defined variables\n\
         \x20 /help                show this help\n\
         \x20 /quit                exit (also Ctrl-D)",
        functions::FUNCTIONS.join(", "),
        functions::CONSTANTS.join(", "),
    );
}

fn print_vars(session: &Session) {
    let mut vars: Vec<_> = session.ctx.variables().collect();
    vars.sort_by(|a, b| a.0.cmp(b.0));
    if vars.is_empty() {
        println!("(no variables)");
        return;
    }
    for (name, value) in vars {
        println!(
            "{name} = {}",
            format::format_number(value, &session.settings)
        );
    }
}

fn print_config(session: &Session) {
    println!("{}", session.settings.describe());
    if let Some(path) = crate::config::config_file_path() {
        println!("config file: {}", path.display());
    }
}

/// Print an error, optionally with a caret pointing at a syntax-error position.
fn report_error(error: &Error, color: bool, interactive: bool) {
    if interactive && let Error::Syntax { pos, .. } = error {
        // Align the caret under the offending char, past the "> " prompt.
        let pad = " ".repeat(2 + pos);
        let caret = if color {
            format!("{pad}{}", highlight::red("^"))
        } else {
            format!("{pad}^")
        };
        eprintln!("{caret}");
    }
    report_message(&error.to_string(), color);
}

fn report_message(message: &str, color: bool) {
    if color {
        eprintln!("{}", highlight::red(message));
    } else {
        eprintln!("{message}");
    }
}

/// Run the interactive read-eval-print loop until EOF or `/quit`.
pub fn run_interactive(
    shared: Rc<RefCell<Session>>,
    history: Option<PathBuf>,
) -> anyhow::Result<()> {
    let mut editor: Editor<RatHelper, DefaultHistory> = Editor::new()?;
    editor.set_helper(Some(RatHelper {
        session: Rc::clone(&shared),
    }));
    if let Some(path) = &history {
        let _ = editor.load_history(path);
    }
    let color = std::io::stdout().is_terminal();

    loop {
        match editor.readline("> ") {
            Ok(line) => {
                if line.trim().is_empty() {
                    continue;
                }
                let _ = editor.add_history_entry(line.as_str());
                let outcome = handle_line(&mut shared.borrow_mut(), &line, color, true);
                if outcome == LineResult::Quit {
                    break;
                }
            }
            Err(ReadlineError::Interrupted) => continue, // Ctrl-C: abandon the line
            Err(ReadlineError::Eof) => break,            // Ctrl-D: quit
            Err(e) => {
                eprintln!("error: {e}");
                break;
            }
        }
    }

    if let Some(path) = &history {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = editor.save_history(path);
    }
    Ok(())
}

/// rustyline helper providing highlighting, the live preview, and validation.
struct RatHelper {
    session: Rc<RefCell<Session>>,
}

/// The inline `= result` preview shown after the cursor.
struct PreviewHint {
    text: String,
}

impl Hint for PreviewHint {
    fn display(&self) -> &str {
        &self.text
    }
    fn completion(&self) -> Option<&str> {
        None // The preview is informational; right-arrow does not accept it.
    }
}

impl Highlighter for RatHelper {
    fn highlight<'l>(&self, line: &'l str, _pos: usize) -> std::borrow::Cow<'l, str> {
        let base = self.session.borrow().settings.input_base;
        std::borrow::Cow::Owned(highlight::highlight(line, base))
    }

    fn highlight_hint<'h>(&self, hint: &'h str) -> std::borrow::Cow<'h, str> {
        std::borrow::Cow::Owned(highlight::dim(hint))
    }

    fn highlight_char(&self, _line: &str, _pos: usize, _kind: CmdKind) -> bool {
        true // Always re-render; our colouring depends on the whole line.
    }
}

impl Hinter for RatHelper {
    type Hint = PreviewHint;

    fn hint(&self, line: &str, pos: usize, _ctx: &RlContext<'_>) -> Option<PreviewHint> {
        // Only preview a complete line, with the cursor at the end, that is not
        // a meta command.
        let trimmed = line.trim_start();
        if pos != line.len() || trimmed.is_empty() || trimmed.starts_with('/') {
            return None;
        }
        let session = self.session.borrow();
        // preview_str does not mutate state, so the live preview is side-effect
        // free even for lines containing assignments.
        match session.ctx.preview_str(line, session.settings.input_base) {
            Ok(value) => Some(PreviewHint {
                text: format!("  = {}", format::format_number(&value, &session.settings)),
            }),
            Err(_) => None,
        }
    }
}

impl Validator for RatHelper {
    fn validate(&self, ctx: &mut ValidationContext) -> rustyline::Result<ValidationResult> {
        // Keep reading while there are more '(' than ')', so an expression can
        // span multiple lines.
        let mut depth: i32 = 0;
        for c in ctx.input().chars() {
            match c {
                '(' => depth += 1,
                ')' => depth -= 1,
                _ => {}
            }
        }
        if depth > 0 {
            Ok(ValidationResult::Incomplete)
        } else {
            Ok(ValidationResult::Valid(None))
        }
    }
}

// The completer is a no-op (no tab completion), but the trait must be present
// for `Helper`.
impl Completer for RatHelper {
    type Candidate = Pair;
}

impl Helper for RatHelper {}

#[cfg(test)]
mod tests {
    use super::*;

    fn session() -> Session {
        Session::new(Settings::default())
    }

    #[test]
    fn quit_command() {
        let mut s = session();
        assert_eq!(handle_line(&mut s, "/quit", false, false), LineResult::Quit);
    }

    #[test]
    fn set_command_updates_settings() {
        let mut s = session();
        assert_eq!(
            handle_line(&mut s, "/set decimals 3", false, false),
            LineResult::Continue
        );
        assert_eq!(s.settings.decimals, 3);
        // Precision is mirrored into the evaluation context.
        handle_line(&mut s, "/set precision 256", false, false);
        assert_eq!(s.ctx.precision(), 256);
    }

    #[test]
    fn evaluation_persists_variables() {
        let mut s = session();
        assert_eq!(
            handle_line(&mut s, "a = 6", false, false),
            LineResult::Continue
        );
        assert_eq!(
            handle_line(&mut s, "a * 7", false, false),
            LineResult::Continue
        );
    }

    #[test]
    fn errors_report_failed() {
        let mut s = session();
        assert_eq!(handle_line(&mut s, "1 +", false, false), LineResult::Failed);
        assert_eq!(
            handle_line(&mut s, "/bogus", false, false),
            LineResult::Failed
        );
        assert_eq!(
            handle_line(&mut s, "/set nope 1", false, false),
            LineResult::Failed
        );
    }
}
