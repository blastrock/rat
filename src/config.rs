//! Configuration: the [`Settings`] that control how results are formatted and
//! how input is parsed.
//!
//! Settings are resolved in four layers, each overriding the previous one:
//!
//! 1. hardcoded [`Settings::default`]s,
//! 2. the TOML config file (if present),
//! 3. command-line arguments,
//! 4. `/set` commands typed during a session.
//!
//! Layers 2 and 3 are expressed as a [`PartialSettings`] (every field optional)
//! that is merged onto the running [`Settings`]. Layer 4 mutates the running
//! [`Settings`] directly through [`Settings::set`].

use std::path::PathBuf;

use directories::ProjectDirs;
use serde::Deserialize;

/// The default output template: arbitrary-precision trimmed decimals in base
/// 10, marked `=` or `~` according to whether the digits are the exact value.
pub const DEFAULT_OUTPUT_FORMAT: &str = "{decimal:@}";

/// Named shorthands for common `output_format` templates. A value given for
/// `output_format` (in the config file, on the command line, or via `/set`) is
/// looked up here first; anything else is taken as a literal template.
pub const NAMED_FORMATS: &[(&str, &str)] = &[
    ("default", DEFAULT_OUTPUT_FORMAT),
    ("fraction", "{fraction:@}"),
    ("binary", "{decimal:#:2}"),
    ("octal", "{decimal:#:8}"),
    ("hexadecimal", "{decimal:#:16}"),
    ("programming", "{decimal}  {decimal:#:16}  {decimal:#:2}"),
];

/// Expand a named format to its template, or return `value` unchanged.
pub fn resolve_output_format(value: &str) -> String {
    NAMED_FORMATS
        .iter()
        .find(|(name, _)| *name == value)
        .map_or_else(|| value.to_string(), |(_, template)| template.to_string())
}

/// The named formats as a `name, name, …` list, for help and `/config` output.
pub fn named_format_list() -> String {
    NAMED_FORMATS
        .iter()
        .map(|(name, _)| *name)
        .collect::<Vec<_>>()
        .join(", ")
}

/// The fully-resolved settings used while running.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    /// Base used to read bare numeric literals.
    pub input_base: u32,
    /// Template describing how a result is rendered (see [`crate::format`]).
    pub output_format: String,
    /// Working precision in bits for irrational computations. Also bounds how
    /// many digits a non-terminating decimal (`1/3`, `pi`) is shown to.
    pub precision: usize,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            input_base: 10,
            output_format: DEFAULT_OUTPUT_FORMAT.to_string(),
            precision: 64,
        }
    }
}

/// A set of optional overrides, used for the config-file and CLI layers.
#[derive(Debug, Default, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PartialSettings {
    /// See [`Settings::input_base`].
    pub input_base: Option<u32>,
    /// See [`Settings::output_format`].
    pub output_format: Option<String>,
    /// See [`Settings::precision`].
    pub precision: Option<usize>,
}

impl PartialSettings {
    /// Apply any present overrides onto `settings`.
    pub fn merge_into(self, settings: &mut Settings) {
        if let Some(v) = self.input_base {
            settings.input_base = v;
        }
        if let Some(v) = self.output_format {
            settings.output_format = resolve_output_format(&v);
        }
        if let Some(v) = self.precision {
            settings.precision = v;
        }
    }
}

/// Valid range for a numeric base.
const BASE_RANGE: std::ops::RangeInclusive<u32> = 2..=36;

impl Settings {
    /// Build the effective settings from the file and CLI layers on top of the
    /// defaults. An invalid `output_format` from a non-interactive layer is
    /// reported and reset to the default rather than failing the whole run.
    pub fn resolved(file: PartialSettings, cli: PartialSettings) -> Settings {
        let mut settings = Settings::default();
        file.merge_into(&mut settings);
        cli.merge_into(&mut settings);
        if let Err(msg) = crate::format::validate_format(&settings.output_format) {
            eprintln!("warning: invalid output_format ({msg}); using the default");
            settings.output_format = DEFAULT_OUTPUT_FORMAT.to_string();
        }
        settings
    }

    /// Apply a single `/set key value` override, validating the value. Returns
    /// the value actually stored (a named `output_format` expands to its
    /// template), or a human-readable error describing accepted values.
    pub fn set(&mut self, key: &str, value: &str) -> Result<String, String> {
        match key {
            "input_base" => {
                self.input_base = parse_base(value)?;
                Ok(self.input_base.to_string())
            }
            "output_format" => {
                let template = resolve_output_format(value);
                crate::format::validate_format(&template)?;
                self.output_format = template;
                Ok(self.output_format.clone())
            }
            "precision" => {
                self.precision = parse_precision(value)?;
                Ok(self.precision.to_string())
            }
            other => Err(format!("unknown setting '{other}'")),
        }
    }

    /// The documentation for a single setting, shown by `/set <key>` with no
    /// value. Fails with the same message as [`Settings::set`] for an unknown
    /// key.
    pub fn key_help(&self, key: &str) -> Result<String, String> {
        match key {
            "input_base" => Ok(format!(
                "input_base — base used to read bare numeric literals\n\
                 \n\
                 \x20 Current: {}\n\
                 \x20 Values:  an integer from 2 to 36\n\
                 {INPUT_BASE_HELP}",
                self.input_base
            )),
            "output_format" => Ok(format!(
                "output_format — template describing how a result is rendered\n\
                 \n\
                 \x20 Current: {}\n\
                 \x20 Values:  a named format, or a literal template\n\
                 {}\n\
                 \x20 Named formats (each a shorthand for a template):\n\
                 \n\
                 {}\n\
                 {}",
                self.output_format,
                OUTPUT_FORMAT_HELP_INTRO,
                named_format_table(),
                OUTPUT_FORMAT_HELP_SYNTAX,
            )),
            "precision" => Ok(format!(
                "precision — working precision in bits for irrational computations\n\
                 \n\
                 \x20 Current: {}\n\
                 \x20 Values:  an integer of at least 8\n\
                 {PRECISION_HELP}",
                self.precision
            )),
            other => Err(format!("unknown setting '{other}'")),
        }
    }

    /// A `key = value` listing of the current settings, one per line, with
    /// inline documentation showing accepted values.
    pub fn describe(&self) -> String {
        format!(
            "input_base    = {:<12}  # base for numeric literals (2–36)\n\
             precision     = {:<12}  # working precision in bits; also caps non-terminating decimals (≥ 8)\n\
             output_format = {}  # result template; placeholders {{decimal}} / {{fraction}}\n\
             \x20               # named formats: {}",
            self.input_base,
            self.precision,
            self.output_format,
            named_format_list(),
        )
    }
}

/// The body of `/set input_base` help. The long help texts are raw strings
/// kept outside `format!` so their many braces need no escaping.
const INPUT_BASE_HELP: &str = r"
  Bare literals are read in this base: with `input_base 16`, `10` is 16 and
  `0.8` is 0.5. A literal still has to start with a digit, so `ff` is read as
  a variable name while `0ff` is 255. Prefixed literals (0x, 0o, 0b) always
  keep their own base, whatever this is set to.

  Output is unaffected — use `output_format` to choose the base results are
  printed in.

  Example:  /set input_base 16";

/// The body of `/set precision` help.
const PRECISION_HELP: &str = r"
  Exact arithmetic (+ - * / //, integer powers) is never affected: it is
  always computed exactly, however large the numbers get. This is the
  precision at which irrational results (sqrt, ln, sin, pi, …) are computed.

  It also bounds *display*: a value with no terminating expansion — a
  repeating fraction like 1/3, or an approximation like pi — is shown to
  about floor(precision / log2(base)) digits, minus a two-digit guard, so
  raising the precision shows more digits of both. That guard is a
  heuristic, not exact rounding: the last digit shown for an approximation
  can still be off by one.

  Example:  /set precision 256";

/// The paragraph of `/set output_format` help preceding the named formats.
const OUTPUT_FORMAT_HELP_INTRO: &str = r"
  A template is literal text plus {...} placeholders (write {{ and }} for
  literal braces). Every placeholder renders the *same* result, so repeating
  one is how multi-base or side-by-side output is expressed:

    > /set output_format {decimal} = {decimal:#:16}
    > 255
    255 = 0xff
";

/// The placeholder-syntax reference of `/set output_format` help.
const OUTPUT_FORMAT_HELP_SYNTAX: &str = r"
  Anything that is not one of those names is taken as a literal template.

  Placeholder syntax:

    {kind[:flags[:base]]}
      kind   decimal | fraction
      base   2–36, written in decimal (default 10)
      flags  [fill align] [width] flag*

    fill   any character, recognised only when followed by an align char
    align  '<' left, '>' right
    width  minimum total width of the placeholder
    +      force a leading sign on non-negative values
    #      base prefix (0x / 0o / 0b); the prefix itself stays lowercase
    U      uppercase the alphabetic digits (bases > 10)
    .N     precision — decimal: fractional digits; fraction: significant
           digits. An explicit .N on a decimal means exactly N digits,
           unless '~' is also given
    ~      simplify the rounded result (decimal: trim trailing zeros;
           fraction: reduce to lowest terms)
    e      scientific notation (decimal only)
    @      prefix an exactness marker, shown in grey: '= ' when the printed
           digits are the value, '~ ' when they only approximate it. The
           marker sits outside any width, so columns still line up

  The '@' marker describes the printed text, not just how the result was
  computed. An approximation (pi, sqrt) is always '~', and so is an exact value
  the base or an explicit .N forced to round: 1/3 is '~ 0.333...' in base 10 but
  '= 0.1' in base 3.

  Omitting .N gives arbitrary precision: an exact value with a finite
  expansion is shown in full (10 ** -30 prints all thirty places), while one
  that never terminates (1/3, pi) is trimmed and capped at the digits the
  working `precision` justifies.

  Scientific notation is d.ddde±n in base 10; in other bases it is
  mantissa × base^exp, because 'e' is a valid digit in bases ≥ 15.

  Examples, showing 1/3 and then 255:

    {decimal}         0.33333333333333333    255
    {decimal:@}       ~ 0.33333333333333333  = 255
    {decimal:.6}      0.333333               255.000000
    {decimal:.6~}     0.333333               255
    {decimal:e}       3.33333333333333333e-1 2.55e2
    {fraction}        1/3                    255/1
    {fraction:@}      = 1/3                  = 255/1
    {decimal:#:16}    0x0.55555555555555     0xff
    {decimal:#U:16}   0x0.55555555555555     0xFF
    {decimal:>10}     (right-aligned in a 10-column field)";

/// The named formats as an indented `name  template` table, for `/set` help.
fn named_format_table() -> String {
    NAMED_FORMATS
        .iter()
        .map(|(name, template)| format!("    {name:<14}{template}"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// One-line summaries of every `/set`-able key, listed by a bare `/set`.
pub const SETTING_SUMMARIES: &[(&str, &str)] = &[
    (
        "input_base",
        "base used to read bare numeric literals (2–36)",
    ),
    (
        "output_format",
        "template describing how a result is rendered",
    ),
    (
        "precision",
        "working precision in bits for irrational results (≥ 8)",
    ),
];

/// The `/set` usage text plus the list of settings, shown for a bare `/set`.
pub fn set_usage() -> String {
    let keys = SETTING_SUMMARIES
        .iter()
        .map(|(key, summary)| format!("\x20 {key:<14}{summary}"))
        .collect::<Vec<_>>()
        .join("\n");
    format!(
        "usage: /set <key> <value>   change a setting for this session\n\
         \x20      /set <key>           document that setting\n\
         \n\
         Settings:\n\
         {keys}"
    )
}

fn parse_base(value: &str) -> Result<u32, String> {
    let base: u32 = value
        .trim()
        .parse()
        .map_err(|_| format!("'{value}' is not a number"))?;
    if BASE_RANGE.contains(&base) {
        Ok(base)
    } else {
        Err(format!("base must be between 2 and 36, got {base}"))
    }
}

fn parse_usize(value: &str, what: &str) -> Result<usize, String> {
    value
        .trim()
        .parse()
        .map_err(|_| format!("{what} must be a non-negative integer, got '{value}'"))
}

fn parse_precision(value: &str) -> Result<usize, String> {
    let bits = parse_usize(value, "precision")?;
    if bits >= 8 {
        Ok(bits)
    } else {
        Err("precision must be at least 8 bits".into())
    }
}

/// The platform config-file path, `<config_dir>/rat/config.toml`.
pub fn config_file_path() -> Option<PathBuf> {
    ProjectDirs::from("", "", "rat").map(|dirs| dirs.config_dir().join("config.toml"))
}

/// The platform history-file path, `<data_dir>/rat/history.txt`.
pub fn history_file_path() -> Option<PathBuf> {
    ProjectDirs::from("", "", "rat").map(|dirs| dirs.data_dir().join("history.txt"))
}

/// Read and parse the config file at `path`. Returns the empty overrides if the
/// file does not exist; errors only on a malformed file.
pub fn load_file(path: &std::path::Path) -> Result<PartialSettings, String> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(PartialSettings::default()),
        Err(e) => return Err(format!("could not read {}: {e}", path.display())),
    };
    toml::from_str(&text).map_err(|e| format!("invalid config {}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layering_overrides_in_order() {
        let file = PartialSettings {
            input_base: Some(2),
            precision: Some(32),
            ..Default::default()
        };
        let cli = PartialSettings {
            precision: Some(128),
            ..Default::default()
        };
        let s = Settings::resolved(file, cli);
        assert_eq!(s.precision, 128); // CLI wins over file
        assert_eq!(s.input_base, 2); // file wins over default
        assert_eq!(s.output_format, DEFAULT_OUTPUT_FORMAT); // default untouched
    }

    #[test]
    fn set_validates_values() {
        let mut s = Settings::default();
        assert!(s.set("input_base", "16").is_ok());
        assert_eq!(s.input_base, 16);
        assert!(s.set("output_format", "{fraction}").is_ok());
        assert_eq!(s.output_format, "{fraction}");
        assert!(s.set("output_format", "{decimal:@}").is_ok());
        assert!(s.set("output_format", "{bogus}").is_err());
        assert!(s.set("input_base", "99").is_err());
        assert!(s.set("precision", "4").is_err());
        assert!(s.set("bogus", "1").is_err());
    }

    #[test]
    fn named_formats_expand() {
        let mut s = Settings::default();
        assert_eq!(
            s.set("output_format", "hexadecimal").unwrap(),
            "{decimal:#:16}"
        );
        assert_eq!(s.output_format, "{decimal:#:16}");
        s.set("output_format", "binary").unwrap();
        assert_eq!(s.output_format, "{decimal:#:2}");
        s.set("output_format", "octal").unwrap();
        assert_eq!(s.output_format, "{decimal:#:8}");
        s.set("output_format", "fraction").unwrap();
        assert_eq!(s.output_format, "{fraction:@}");
        s.set("output_format", "programming").unwrap();
        assert_eq!(s.output_format, "{decimal}  {decimal:#:16}  {decimal:#:2}");
        s.set("output_format", "default").unwrap();
        assert_eq!(s.output_format, DEFAULT_OUTPUT_FORMAT);
    }

    #[test]
    fn every_named_format_is_valid() {
        for (name, template) in NAMED_FORMATS {
            assert!(
                crate::format::validate_format(template).is_ok(),
                "named format '{name}' is not a valid template"
            );
        }
    }

    #[test]
    fn named_formats_apply_from_file_and_cli() {
        let file = PartialSettings {
            output_format: Some("fraction".to_string()),
            ..Default::default()
        };
        let cli = PartialSettings {
            output_format: Some("binary".to_string()),
            ..Default::default()
        };
        assert_eq!(
            Settings::resolved(file.clone(), PartialSettings::default()).output_format,
            "{fraction:@}"
        );
        assert_eq!(Settings::resolved(file, cli).output_format, "{decimal:#:2}");
    }

    #[test]
    fn unknown_name_stays_a_literal_template() {
        // A brace-free value that is not a named format is a literal template.
        let mut s = Settings::default();
        s.set("output_format", "decimal").unwrap();
        assert_eq!(s.output_format, "decimal");
    }

    #[test]
    fn key_help_documents_each_setting() {
        let mut s = Settings::default();
        s.set("precision", "256").unwrap();
        let help = s.key_help("precision").unwrap();
        assert!(help.starts_with("precision — "), "help was: {help}");
        assert!(help.contains("Current: 256"), "help was: {help}");

        // Every listed setting must be documented, and vice versa.
        for (key, _) in SETTING_SUMMARIES {
            assert!(s.key_help(key).is_ok(), "'{key}' has no help");
            assert!(set_usage().contains(key), "'{key}' is missing from /set");
        }
        assert_eq!(
            s.key_help("bogus"),
            Err("unknown setting 'bogus'".to_string())
        );
    }

    #[test]
    fn output_format_help_lists_every_named_format() {
        let help = Settings::default().key_help("output_format").unwrap();
        for (name, template) in NAMED_FORMATS {
            assert!(help.contains(name), "'{name}' is missing from the help");
            assert!(help.contains(template), "'{template}' is missing");
        }
    }

    #[test]
    fn config_toml_parses() {
        let toml = r#"
            input_base = 16
            precision = 128
            output_format = "{fraction}"
        "#;
        let partial: PartialSettings = toml::from_str(toml).unwrap();
        let s = Settings::resolved(partial, PartialSettings::default());
        assert_eq!(s.input_base, 16);
        assert_eq!(s.precision, 128);
        assert_eq!(s.output_format, "{fraction}");
    }

    #[test]
    fn invalid_output_format_falls_back_to_default() {
        let file = PartialSettings {
            output_format: Some("{nope}".to_string()),
            ..Default::default()
        };
        let s = Settings::resolved(file, PartialSettings::default());
        assert_eq!(s.output_format, DEFAULT_OUTPUT_FORMAT);
    }
}
