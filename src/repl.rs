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
//! * [`Hinter`] — shows the live `-> result` preview after the cursor;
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
            let formatted = format::format_number(&value, &session.settings, color);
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
    let name = command.split_whitespace().next().unwrap_or("");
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
        // Pass the raw remainder so format strings keep their exact spacing.
        "/set" => set_command(session, command[name.len()..].trim_start(), color),
        other => {
            report_message(&format!("unknown command '{other}' (try /help)"), color);
            LineResult::Failed
        }
    }
}

/// Implement `/set <key> <value>`. `args` is the raw text after `/set`, so the
/// value keeps its exact spacing; surrounding double quotes (if any) are
/// stripped, letting a value carry intentional leading/trailing spaces.
///
/// With no value, `/set` documents rather than assigns: a bare `/set` lists the
/// settings, and `/set <key>` prints that setting's documentation.
fn set_command(session: &mut Session, args: &str, color: bool) -> LineResult {
    let (key, value) = match args.split_once(char::is_whitespace) {
        Some((key, value)) => (key, strip_quotes(value.trim_start())),
        None => (args, ""),
    };
    if key.is_empty() {
        println!("{}", crate::config::set_usage());
        return LineResult::Continue;
    }
    if value.is_empty() {
        return match session.settings.key_help(key) {
            Ok(help) => {
                println!("{help}");
                LineResult::Continue
            }
            Err(msg) => {
                report_message(&msg, color);
                LineResult::Failed
            }
        };
    }
    match session.settings.set(key, value) {
        // The echoed value is the one actually stored, so a named
        // `output_format` shows the template it expanded to.
        Ok(stored) => {
            // Precision lives in both the settings and the evaluation context.
            session.ctx.set_precision(session.settings.precision);
            println!("{key} = {stored}");
            LineResult::Continue
        }
        Err(msg) => {
            report_message(&msg, color);
            LineResult::Failed
        }
    }
}

/// Strip one pair of surrounding double quotes, if present.
fn strip_quotes(s: &str) -> &str {
    s.strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .unwrap_or(s)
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
         Output:     output_format template, e.g. {{decimal:.6}} or {{decimal:#:16}} {{fraction}}\n\
         \x20           a '@' flag marks the result '=' exact or '~' approximate\n\
         \x20           named formats: {}\n\
         \n\
         Commands:\n\
         \x20 /set <key> <value>   change a setting (input_base, precision, output_format)\n\
         \x20 /set [<key>]         list the settings, or document one of them\n\
         \x20 /config              show the current settings\n\
         \x20 /vars                list defined variables\n\
         \x20 /help                show this help\n\
         \x20 /quit                exit (also Ctrl-D)",
        functions::FUNCTIONS.join(", "),
        functions::CONSTANTS.join(", "),
        crate::config::named_format_list(),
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
        // `->` rather than `=`, which the default template already uses as its
        // exactness marker (`a -> = 6`).
        println!(
            "{name} -> {}",
            format::format_number(value, &session.settings, false)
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
        preview: RefCell::new(PreviewState::default()),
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
    /// Carry state for the live preview (see [`PreviewState`]).
    preview: RefCell<PreviewState>,
}

/// State remembered between `hint` calls so a preview can survive while the
/// user keeps appending characters that don't yet parse.
///
/// The preview is recomputed on every edit. When the new line fails to parse we
/// keep showing the previous result, but only if the edit was a pure append at
/// the end of the line — any cursor move (flagged via [`Highlighter::highlight_char`]
/// with [`CmdKind::MoveCursor`]) or mid-line edit drops it, so the UI never
/// shows a result next to an expression it no longer reflects.
#[derive(Default)]
struct PreviewState {
    /// The line text seen at the previous `hint` call.
    line: String,
    /// The preview currently displayed (fresh or carried over), if any.
    preview: Option<String>,
    /// Set when the cursor moved since the last `hint`, to drop a stale preview.
    cursor_moved: bool,
}

impl RatHelper {
    /// Compute the preview to display after the cursor, updating the carry state.
    ///
    /// Returns `Some` with the `  -> …` text when there is something to show:
    /// either a freshly evaluated result, or — when the current line no longer
    /// parses — the previous result, kept alive only while the user is appending
    /// at the end of the line.
    fn preview_text(&self, line: &str, pos: usize) -> Option<String> {
        let mut state = self.preview.borrow_mut();
        let prev_line = std::mem::take(&mut state.line);
        let prev_preview = state.preview.take();
        let cursor_moved = std::mem::replace(&mut state.cursor_moved, false);
        state.line = line.to_string();

        // The preview only shows with the cursor at the end of a non-empty,
        // non-command line. Anything else clears it (no stale carry survives a
        // move into the middle of the line).
        let trimmed = line.trim_start();
        if pos != line.len() || trimmed.is_empty() || trimmed.starts_with('/') {
            return None;
        }

        let session = self.session.borrow();
        let base = session.settings.input_base;
        // Auto-close any still-open '(' so a half-typed "sin(0.5" previews as
        // "sin(0.5)". preview_str does not mutate state, so the live preview is
        // side-effect free even for lines containing assignments.
        let balanced = close_open_parens(line);
        match session.ctx.preview_str(&balanced, base) {
            Ok(value) => {
                // The whole hint is greyed by `highlight_hint`, so it is
                // formatted without colour: a nested reset would end that grey.
                let text = format!(
                    "  -> {}",
                    format::format_number(&value, &session.settings, false)
                );
                state.preview = Some(text.clone());
                Some(text)
            }
            // The line doesn't parse yet. Keep the previous result only if this
            // edit appended to the end of the previous line and the cursor has
            // not moved since — i.e. the user is still typing the last token.
            Err(_) => {
                let appending = !cursor_moved
                    && prev_preview.is_some()
                    && line.len() > prev_line.len()
                    && line.starts_with(&prev_line);
                state.preview = if appending { prev_preview } else { None };
                state.preview.clone()
            }
        }
    }
}

/// Balance an expression for previewing by appending the closing parens needed
/// to match any still-open `(`. An unmatched `)` is a genuine error, not
/// something to paper over, so it is left as-is.
fn close_open_parens(line: &str) -> String {
    let open = line.chars().fold(0i32, |depth, c| match c {
        '(' => depth + 1,
        ')' => (depth - 1).max(0),
        _ => depth,
    });
    if open > 0 {
        format!("{line}{}", ")".repeat(open as usize))
    } else {
        line.to_string()
    }
}

/// The inline `-> result` preview shown after the cursor.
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
        std::borrow::Cow::Owned(highlight::grey(hint))
    }

    fn highlight_char(&self, _line: &str, _pos: usize, kind: CmdKind) -> bool {
        // A cursor move drops any stale preview: rustyline hides it during the
        // move, and this flag stops the next edit from resurrecting it.
        if kind == CmdKind::MoveCursor {
            self.preview.borrow_mut().cursor_moved = true;
        }
        true // Always re-render; our colouring depends on the whole line.
    }
}

impl Hinter for RatHelper {
    type Hint = PreviewHint;

    fn hint(&self, line: &str, pos: usize, _ctx: &RlContext<'_>) -> Option<PreviewHint> {
        self.preview_text(line, pos)
            .map(|text| PreviewHint { text })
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
            handle_line(&mut s, "/set output_format {fraction}", false, false),
            LineResult::Continue
        );
        assert_eq!(s.settings.output_format, "{fraction}");
        // Precision is mirrored into the evaluation context.
        handle_line(&mut s, "/set precision 256", false, false);
        assert_eq!(s.ctx.precision(), 256);
    }

    #[test]
    fn set_command_preserves_internal_spacing() {
        let mut s = session();
        assert_eq!(
            handle_line(
                &mut s,
                "/set output_format {decimal}  {fraction}",
                false,
                false
            ),
            LineResult::Continue
        );
        assert_eq!(s.settings.output_format, "{decimal}  {fraction}");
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

    fn helper() -> RatHelper {
        RatHelper {
            session: Rc::new(RefCell::new(session())),
            preview: RefCell::new(PreviewState::default()),
        }
    }

    #[test]
    fn close_open_parens_balances_only_open() {
        assert_eq!(close_open_parens("2*(3+4"), "2*(3+4)");
        assert_eq!(close_open_parens("sin(0.5"), "sin(0.5)");
        assert_eq!(close_open_parens("(1+(2"), "(1+(2))");
        // Already balanced or an unmatched ')' is left untouched.
        assert_eq!(close_open_parens("1+2"), "1+2");
        assert_eq!(close_open_parens("1)+2"), "1)+2");
    }

    #[test]
    fn preview_shows_fresh_result() {
        let h = helper();
        assert_eq!(h.preview_text("1+2", 3).as_deref(), Some("  -> = 3"));
    }

    #[test]
    fn preview_autocloses_parens() {
        let h = helper();
        assert_eq!(h.preview_text("2*(3+4", 6).as_deref(), Some("  -> = 14"));
    }

    #[test]
    fn preview_hidden_off_end_empty_or_command() {
        let h = helper();
        assert_eq!(h.preview_text("1+2", 1), None); // cursor in the middle
        assert_eq!(h.preview_text("   ", 3), None); // blank
        assert_eq!(h.preview_text("/help", 5), None); // meta command
    }

    #[test]
    fn preview_kept_while_appending_incomplete() {
        let h = helper();
        // A valid line establishes the preview...
        assert_eq!(h.preview_text("1 ", 2).as_deref(), Some("  -> = 1"));
        // ...which is kept as the user appends an operator that doesn't parse...
        assert_eq!(h.preview_text("1 +", 3).as_deref(), Some("  -> = 1"));
        // ...and stays through further appends.
        assert_eq!(h.preview_text("1 + ", 4).as_deref(), Some("  -> = 1"));
        // Completing the expression refreshes it.
        assert_eq!(h.preview_text("1 + 2", 5).as_deref(), Some("  -> = 3"));
    }

    #[test]
    fn preview_dropped_when_cursor_moves() {
        let h = helper();
        h.preview_text("1 ", 2);
        h.preview_text("1 +", 3); // stale "= 1" carried
        // A cursor move flags the carry as stale; the next append must not
        // resurrect it.
        h.highlight_char("1 +", 1, CmdKind::MoveCursor);
        assert_eq!(h.preview_text("1 + ", 4), None);
    }

    #[test]
    fn preview_dropped_on_non_append_edit() {
        let h = helper();
        h.preview_text("1 ", 2);
        // Replacing the line with an unrelated incomplete one (not an append of
        // the previous text) drops the preview.
        assert_eq!(h.preview_text("9 *", 3), None);
    }

    #[test]
    fn set_without_a_value_documents_instead_of_assigning() {
        let mut s = session();
        // A bare `/set` lists the settings; `/set <key>` documents one.
        assert_eq!(
            handle_line(&mut s, "/set", false, false),
            LineResult::Continue
        );
        assert_eq!(
            handle_line(&mut s, "/set output_format", false, false),
            LineResult::Continue
        );
        // Neither form changes anything.
        assert_eq!(s.settings, Settings::default());
        // An unknown key is still an error.
        assert_eq!(
            handle_line(&mut s, "/set nope", false, false),
            LineResult::Failed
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
