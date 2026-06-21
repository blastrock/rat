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

/// How decimals are laid out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum Notation {
    /// Ordinary positional notation, e.g. `1234.5`.
    Classic,
    /// Scientific notation, e.g. `1.2345e3` (base 10 only).
    Scientific,
}

/// When to show a value as a fraction rather than a decimal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum FractionMode {
    /// Exact non-integers as fractions; approximations as decimals.
    Auto,
    /// Always prefer fractions for non-integers.
    Always,
    /// Always use decimals.
    Never,
}

/// The fully-resolved settings used while running.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    /// Base used to read bare numeric literals.
    pub input_base: u32,
    /// Bases the result is rendered in (one rendering per base).
    pub output_bases: Vec<u32>,
    /// Whether to prefix non-decimal output with `0x`/`0o`/`0b`.
    pub prefix: bool,
    /// Number of fractional digits to show for decimal output.
    pub decimals: usize,
    /// Classic or scientific notation.
    pub notation: Notation,
    /// Whether to drop meaningless trailing zeros (`0.500` → `0.5`).
    pub trim_zeros: bool,
    /// When to render values as fractions.
    pub fractions: FractionMode,
    /// Working precision in bits for irrational computations.
    pub precision: usize,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            input_base: 10,
            output_bases: vec![10],
            prefix: true,
            decimals: 12,
            notation: Notation::Classic,
            trim_zeros: true,
            fractions: FractionMode::Auto,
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
    /// See [`Settings::output_bases`].
    pub output_bases: Option<Vec<u32>>,
    /// See [`Settings::prefix`].
    pub prefix: Option<bool>,
    /// See [`Settings::decimals`].
    pub decimals: Option<usize>,
    /// See [`Settings::notation`].
    pub notation: Option<Notation>,
    /// See [`Settings::trim_zeros`].
    pub trim_zeros: Option<bool>,
    /// See [`Settings::fractions`].
    pub fractions: Option<FractionMode>,
    /// See [`Settings::precision`].
    pub precision: Option<usize>,
}

impl PartialSettings {
    /// Apply any present overrides onto `settings`.
    pub fn merge_into(self, settings: &mut Settings) {
        if let Some(v) = self.input_base {
            settings.input_base = v;
        }
        if let Some(v) = self.output_bases {
            settings.output_bases = v;
        }
        if let Some(v) = self.prefix {
            settings.prefix = v;
        }
        if let Some(v) = self.decimals {
            settings.decimals = v;
        }
        if let Some(v) = self.notation {
            settings.notation = v;
        }
        if let Some(v) = self.trim_zeros {
            settings.trim_zeros = v;
        }
        if let Some(v) = self.fractions {
            settings.fractions = v;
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
    /// defaults.
    pub fn resolved(file: PartialSettings, cli: PartialSettings) -> Settings {
        let mut settings = Settings::default();
        file.merge_into(&mut settings);
        cli.merge_into(&mut settings);
        settings
    }

    /// Apply a single `/set key value` override, validating the value. Returns
    /// a human-readable error describing accepted values on failure.
    pub fn set(&mut self, key: &str, value: &str) -> Result<(), String> {
        match key {
            "input_base" => self.input_base = parse_base(value)?,
            "output_bases" | "output_base" => self.output_bases = parse_bases(value)?,
            "prefix" => self.prefix = parse_bool(value)?,
            "decimals" => self.decimals = parse_usize(value, "decimals")?,
            "notation" => self.notation = parse_notation(value)?,
            "trim_zeros" => self.trim_zeros = parse_bool(value)?,
            "fractions" => self.fractions = parse_fractions(value)?,
            "precision" => self.precision = parse_precision(value)?,
            other => return Err(format!("unknown setting '{other}'")),
        }
        Ok(())
    }

    /// A `key = value` listing of the current settings, one per line, with
    /// inline documentation showing accepted values.
    pub fn describe(&self) -> String {
        let bases = self
            .output_bases
            .iter()
            .map(u32::to_string)
            .collect::<Vec<_>>()
            .join(",");
        // Convert Display-only types to String so {:<N} width padding applies.
        let notation = self.notation.to_string();
        let fractions = self.fractions.to_string();
        format!(
            "input_base   = {:<12}  # base for numeric literals (2–36)\n\
             output_bases = {:<12}  # result bases, comma-separated (2–36)\n\
             prefix       = {:<12}  # 0x/0o/0b prefix on non-decimal output (true/false)\n\
             decimals     = {:<12}  # fractional digits in decimal output (integer ≥ 0)\n\
             notation     = {:<12}  # decimal layout (classic/scientific)\n\
             trim_zeros   = {:<12}  # drop trailing zeros (true/false)\n\
             fractions    = {:<12}  # show fractions (auto/always/never)\n\
             precision    = {:<12}  # irrational working precision in bits (integer ≥ 8)",
            self.input_base,
            bases,
            self.prefix,
            self.decimals,
            notation,
            self.trim_zeros,
            fractions,
            self.precision,
        )
    }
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

fn parse_bases(value: &str) -> Result<Vec<u32>, String> {
    let bases = value
        .split(',')
        .map(|part| parse_base(part.trim()))
        .collect::<Result<Vec<_>, _>>()?;
    if bases.is_empty() {
        Err("expected at least one base".into())
    } else {
        Ok(bases)
    }
}

fn parse_bool(value: &str) -> Result<bool, String> {
    match value.trim().to_ascii_lowercase().as_str() {
        "true" | "on" | "yes" | "1" => Ok(true),
        "false" | "off" | "no" | "0" => Ok(false),
        _ => Err(format!("expected true/false, got '{value}'")),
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

fn parse_notation(value: &str) -> Result<Notation, String> {
    match value.trim().to_ascii_lowercase().as_str() {
        "classic" => Ok(Notation::Classic),
        "scientific" => Ok(Notation::Scientific),
        _ => Err(format!("expected classic/scientific, got '{value}'")),
    }
}

fn parse_fractions(value: &str) -> Result<FractionMode, String> {
    match value.trim().to_ascii_lowercase().as_str() {
        "auto" => Ok(FractionMode::Auto),
        "always" => Ok(FractionMode::Always),
        "never" => Ok(FractionMode::Never),
        _ => Err(format!("expected auto/always/never, got '{value}'")),
    }
}

impl std::fmt::Display for Notation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Notation::Classic => "classic",
            Notation::Scientific => "scientific",
        })
    }
}

impl std::fmt::Display for FractionMode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            FractionMode::Auto => "auto",
            FractionMode::Always => "always",
            FractionMode::Never => "never",
        })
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
            decimals: Some(4),
            prefix: Some(false),
            ..Default::default()
        };
        let cli = PartialSettings {
            decimals: Some(8),
            ..Default::default()
        };
        let s = Settings::resolved(file, cli);
        assert_eq!(s.decimals, 8); // CLI wins over file
        assert!(!s.prefix); // file wins over default
        assert_eq!(s.input_base, 10); // default untouched
    }

    #[test]
    fn set_validates_values() {
        let mut s = Settings::default();
        assert!(s.set("decimals", "20").is_ok());
        assert_eq!(s.decimals, 20);
        assert!(s.set("output_bases", "10,16,2").is_ok());
        assert_eq!(s.output_bases, vec![10, 16, 2]);
        assert!(s.set("notation", "scientific").is_ok());
        assert!(s.set("input_base", "99").is_err());
        assert!(s.set("precision", "4").is_err());
        assert!(s.set("bogus", "1").is_err());
    }

    #[test]
    fn config_toml_parses() {
        let toml = r#"
            decimals = 6
            output_bases = [10, 16]
            notation = "scientific"
            fractions = "never"
        "#;
        let partial: PartialSettings = toml::from_str(toml).unwrap();
        let s = Settings::resolved(partial, PartialSettings::default());
        assert_eq!(s.decimals, 6);
        assert_eq!(s.output_bases, vec![10, 16]);
        assert_eq!(s.notation, Notation::Scientific);
        assert_eq!(s.fractions, FractionMode::Never);
    }
}
