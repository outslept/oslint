//! Byte-compatible ports of the Stylelint formatters.
//!
//! The module implements `compact`, `json`, `string`, `tap`, `unix` and `verbose`.
//! The acceptance criterion is byte equality with Stylelint's output, not semantic
//! equivalence, so the quirks of the original are preserved and documented on the
//! functions that carry them.
//!
//! Terminal probes follow Node's TTY and inspection behavior.
//!
//! # Documented deviations
//!
//! - A TTY with unknown columns yields `NaN` widths in JavaScript; this port
//!   assumes [`ASSUMED_COLUMNS`].
//! - `Severity::Info` and `Severity::Success` panic where JavaScript throws;
//!   neither is reachable from real Stylelint output.
//! - Windows `path.relative` (drive letters, case folding) is not modelled;
//!   POSIX paths are exact.
//! - The JavaScript location comparator is inconsistent for an `undefined`
//!   column; this port orders totally. The two differ only on inputs Stylelint
//!   never produces.
use std::borrow::Cow;
use std::cmp::Ordering;
use std::collections::HashMap;
use std::fmt::{self, Write as _};
use std::path::{Component, Path, PathBuf};
use std::str::FromStr;

use clap::ValueEnum;
use serde::Serialize;

pub use self::presentation::Terminal;
use self::presentation::{Ink, color_supported, hyperlink, paint, text_width, wrap_text};

/// Width assumed for a terminal whose reported width is unknown.
pub const ASSUMED_COLUMNS: usize = 80;

const INDENT: &str = "  ";
const SEPARATOR: &str = "  ";
// The indent, the colon of `line:column` and the three separators between the
// four cells of a row.
const MARGIN_WIDTHS: usize = INDENT.len() + 1 + 3 * SEPARATOR.len();

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum Formatter {
    Compact,
    Json,
    String,
    Tap,
    Unix,
    Verbose,
}

impl Formatter {
    /// Resolves a `--formatter` value.
    ///
    /// Kept next to [`Formatter::invalid_option_message`] for discoverability;
    /// it is a thin wrapper over the [`FromStr`] implementation.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        name.parse().ok()
    }

    /// The message reported when `--formatter` names nothing known. The CLI prints it
    /// without Node's stack trace (D21).
    #[must_use]
    pub fn invalid_option_message() -> &'static str {
        "You must use a valid formatter option: \"compact\", \"json\", \"string\", \"tap\", \"unix\", \"verbose\" or a function"
    }
}

impl FromStr for Formatter {
    type Err = UnknownFormatter;

    fn from_str(name: &str) -> Result<Self, Self::Err> {
        match name {
            "compact" => Ok(Self::Compact),
            "json" => Ok(Self::Json),
            "string" => Ok(Self::String),
            "tap" => Ok(Self::Tap),
            "unix" => Ok(Self::Unix),
            "verbose" => Ok(Self::Verbose),
            _ => Err(UnknownFormatter),
        }
    }
}

/// The error returned when a formatter name is not one of the six built-ins.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UnknownFormatter;

impl fmt::Display for UnknownFormatter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(Formatter::invalid_option_message())
    }
}

impl std::error::Error for UnknownFormatter {}

/// A warning severity, matching Stylelint's `Severity` union.
///
/// The four variants cover the severity keys formatters recognize. Any other string
/// is rejected at construction time instead of producing a report with an unknown
/// severity.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Error,
    Warning,
    Info,
    Success,
}

impl Severity {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warning => "warning",
            Self::Info => "info",
            Self::Success => "success",
        }
    }

    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "error" => Some(Self::Error),
            "warning" => Some(Self::Warning),
            "info" => Some(Self::Info),
            "success" => Some(Self::Success),
            _ => None,
        }
    }
}

impl fmt::Display for Severity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The `fix` field of a Stylelint warning.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct ItemFix<'a> {
    pub range: [u32; 2],
    pub text: &'a str,
}

/// One lint warning, mirroring `stylelint`'s `Warning`.
///
/// Absent optional fields are `None`; `JSON.stringify` omits `undefined`
/// values, which is what `skip_serializing_if` reproduces.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Item<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub column: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end_line: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end_column: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fix: Option<ItemFix<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rule: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub severity: Option<Severity>,
    pub text: Cow<'a, str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<&'a str>,
}

impl Default for Item<'_> {
    fn default() -> Self {
        Self {
            line: None,
            column: None,
            end_line: None,
            end_column: None,
            fix: None,
            rule: None,
            severity: None,
            text: Cow::Borrowed(""),
            url: None,
        }
    }
}

/// One entry of `LintResult.parseErrors`.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ParseError<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub column: Option<usize>,
    pub stylelint_type: &'a str,
    pub text: &'a str,
}

/// One entry of `LintResult.deprecations`.
#[derive(Clone, Debug, Serialize)]
pub struct Deprecation<'a> {
    pub text: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reference: Option<&'a str>,
}

/// One entry of `LintResult.invalidOptionWarnings`.
///
/// The JSON shape is `{ "text": "…" }`, not a bare string: the report serializes each
/// lint result as-is, so a plain `Vec<&str>` would drop a nesting level.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct InvalidOptionWarning<'a> {
    pub text: &'a str,
}

/// A rule that fixed at least one problem, as reported by `verboseFormatter`.
#[derive(Clone, Copy, Debug)]
pub struct FixedRule<'a> {
    pub rule: &'a str,
    pub count: usize,
}

/// One lint result, mirroring `stylelint`'s `LintResult`.
#[derive(Clone, Debug, Default)]
pub struct Entry<'a> {
    pub source: Option<&'a str>,
    pub errored: bool,
    pub warnings: Vec<Item<'a>>,
    pub parse_errors: Vec<ParseError<'a>>,
    pub deprecations: Vec<Deprecation<'a>>,
    pub invalid_option_warnings: Vec<InvalidOptionWarning<'a>>,
    /// Flattened `_postcssResult.stylelint.fixersData`, preserving entry order.
    pub fixed_rules: Vec<FixedRule<'a>>,
    pub ignored: bool,
    pub autofixed: bool,
}

/// How a rule can be fixed.
///
/// The string formatter accepts only `fixable === true` (strict), while the verbose
/// formatter tests truthiness, so a rule whose metadata says `fixable: 900` counts as
/// fixable in the verbose annotation and not in the `--fix` summary.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Fixable {
    #[default]
    No,
    Yes,
    TruthyOnly,
}

impl Fixable {
    /// Strict `fixable === true` check.
    #[must_use]
    pub const fn is_strict(self) -> bool {
        matches!(self, Self::Yes)
    }

    /// Truthy `fixable` check.
    #[must_use]
    pub const fn is_truthy(self) -> bool {
        matches!(self, Self::Yes | Self::TruthyOnly)
    }
}

/// `stylelint`'s `RuleMeta`, reduced to the fields the formatters read.
#[derive(Clone, Debug)]
pub struct RuleMetadata {
    pub url: Option<String>,
    pub deprecated: bool,
    pub fixable: Fixable,
}

impl RuleMetadata {
    /// Builds metadata for a built-in Stylelint rule.
    #[must_use]
    pub fn new(name: &str, fixable: Fixable) -> Self {
        Self {
            url: Some(format!("https://stylelint.io/user-guide/rules/{name}/")),
            deprecated: false,
            fixable,
        }
    }
}

/// Everything the formatters read from their environment.
///
/// `cwd` is `returnValue.cwd`; an empty path stands for "absent" and falls back
/// to `process_cwd`, as `(returnValue && returnValue.cwd) || process.cwd()`
/// does. `process_cwd` stands in for `process.cwd()`, which `path.relative()`
/// resolves non-absolute paths against.
#[derive(Debug)]
pub struct Context<'a> {
    pub cwd: &'a Path,
    pub process_cwd: &'a Path,
    pub color: Option<bool>,
    pub terminal: Terminal,
    pub rule_metadata: &'a HashMap<String, RuleMetadata>,
}

/// Whether colour is enabled for a terminal, honouring an explicit CLI choice.
#[must_use]
pub(crate) fn color_enabled(overridden: Option<bool>, terminal: &Terminal) -> bool {
    color_supported(overridden, terminal.stdout_is_tty)
}

impl<'a> Context<'a> {
    /// Builds a context that lets colour be auto-detected.
    #[must_use]
    pub fn new(
        cwd: &'a Path,
        process_cwd: &'a Path,
        terminal: Terminal,
        rule_metadata: &'a HashMap<String, RuleMetadata>,
    ) -> Self {
        Self {
            cwd,
            process_cwd,
            color: None,
            terminal,
            rule_metadata,
        }
    }

    fn style(&self) -> Style {
        Style {
            color: color_supported(self.color, self.terminal.stdout_is_tty),
        }
    }
}

/// Renders lint results with the selected formatter.
///
/// # Examples
///
/// ```ignore
/// use std::collections::HashMap;
/// use std::path::Path;
///
/// use oslint::format::{render, Context, Entry, Formatter, Item, Severity, Terminal};
///
/// let entries = [Entry {
///     source: Some("a.css"),
///     warnings: vec![Item {
///         line: Some(1),
///         column: Some(2),
///         rule: Some("color-no-invalid-hex"),
///         severity: Some(Severity::Error),
///         text: "Unexpected invalid hex color".into(),
///         ..Item::default()
///     }],
///     ..Entry::default()
/// }];
/// let metadata = HashMap::new();
/// let context = Context {
///     cwd: Path::new("."),
///     process_cwd: Path::new("."),
///     color: Some(false),
///     terminal: Terminal::default(),
///     rule_metadata: &metadata,
/// };
///
/// assert_eq!(
///     render(Formatter::Compact, &entries, &context),
///     "a.css: line 1, col 2, error - Unexpected invalid hex color\n",
/// );
/// ```
#[must_use]
pub fn render(formatter: Formatter, entries: &[Entry<'_>], ctx: &Context<'_>) -> String {
    match formatter {
        Formatter::Compact => compact_report(entries),
        Formatter::Json => json_report(entries),
        Formatter::String => string_report(entries, ctx),
        Formatter::Tap => tap_report(entries),
        Formatter::Unix => unix_report(entries),
        Formatter::Verbose => verbose_report(entries, ctx),
    }
}

/// Renders lint results as JSON with the shape Stylelint produces.
///
/// Warnings are *not* preprocessed: parse errors are not folded into
/// `warnings`, severities are not defaulted, and nothing is sorted.
///
/// # Panics
///
/// Panics if `serde_json` cannot serialise a report. That cannot happen for
/// this type: it holds no maps with non-string keys and no floats.
#[must_use]
pub fn json_report(entries: &[Entry<'_>]) -> String {
    // `jsonFormatter` passes `omitPrivateProperties` as the `JSON.stringify`
    // replacer: `key.startsWith('_') ? undefined : value`. It runs on every key
    // at every depth, and `undefined` deletes the key from an object; inside an
    // array it would become `null`, but array keys are indices and never match.
    //
    // The only key this exists for is `_postcssResult`, the PostCSS AST carrier
    // that no formatter reads. It is not modelled here at all, and no
    // serialised name of any report type is underscore-prefixed, so the
    // replacer is the identity on this shape and omitting it is byte-equal.
    //
    // The object keys are serialized in exactly this order. `ignored` and
    // `autofixed` are only ever assigned `true` (or left `undefined`), so
    // omitting them when false matches `JSON.stringify`.
    let results: Vec<JsonResult<'_>> = entries
        .iter()
        .map(|entry| JsonResult {
            source: entry.source,
            deprecations: &entry.deprecations,
            invalid_option_warnings: &entry.invalid_option_warnings,
            parse_errors: &entry.parse_errors,
            errored: entry.errored,
            warnings: &entry.warnings,
            ignored: entry.ignored,
            autofixed: entry.autofixed,
        })
        .collect();
    serde_json::to_string(&results).expect("a lint report is always serialisable")
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct JsonResult<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    source: Option<&'a str>,
    deprecations: &'a [Deprecation<'a>],
    invalid_option_warnings: &'a [InvalidOptionWarning<'a>],
    parse_errors: &'a [ParseError<'a>],
    errored: bool,
    warnings: &'a [Item<'a>],
    #[serde(skip_serializing_if = "is_false")]
    ignored: bool,
    #[serde(skip_serializing_if = "is_false")]
    autofixed: bool,
}

fn is_false(value: &bool) -> bool {
    !*value
}

/// Renders the human-readable report used by the `string` formatter.
#[must_use]
pub fn string_report(entries: &[Entry<'_>], ctx: &Context<'_>) -> String {
    let prepared = prepared_warnings(entries);
    string_report_prepared(entries, &prepared, ctx)
}

/// Renders the report used by the `verbose` formatter.
///
/// `stringFormatter` mutates the lint results while it prints them, and
/// `verboseFormatter` then reads `result.warnings` back — so parse errors and
/// defaulted severities appear in the summary. Preparing every warning once
/// gives the same order without the mutation.
#[must_use]
pub fn verbose_report(entries: &[Entry<'_>], ctx: &Context<'_>) -> String {
    let style = ctx.style();
    let prepared = prepared_warnings(entries);
    let mut output = string_report_prepared(entries, &prepared, ctx);
    if output.is_empty() {
        output.push('\n');
    }

    let sources = entries.len();
    let ignored = entries.iter().filter(|entry| entry.ignored).count();
    let checked_display = if ignored > 0 {
        format!("{} of {sources}", sources - ignored)
    } else {
        sources.to_string()
    };
    // `pluralize('source', results.length)` uses the total, not the checked
    // count: the original prints "0 of 1 source checked".
    output.push_str(&style.underline(&format!(
        "{checked_display} {} checked\n",
        pluralized("source", sources),
    )));

    for (entry, warnings) in entries.iter().zip(&prepared) {
        let ink = if entry.errored {
            Ink::Red
        } else if warnings.is_empty() {
            if entry.ignored { Ink::Dim } else { Ink::Green }
        } else {
            Ink::Yellow
        };
        let mut source_text = file_link(entry.source, ctx);
        if entry.ignored {
            source_text.push_str(" (ignored)");
        }
        output.push_str(&style.apply(ink, &format!("  {source_text}\n")));
    }

    let all_warnings: Vec<&Item<'_>> = prepared.iter().flatten().collect();
    if all_warnings.is_empty() {
        output.push_str("\n0 problems found\n");
    } else {
        for severity in [Severity::Error, Severity::Warning] {
            let problems: Vec<&Item<'_>> = all_warnings
                .iter()
                .copied()
                .filter(|warning| warning.severity == Some(severity))
                .collect();
            if problems.is_empty() {
                continue;
            }
            output.push('\n');
            output.push_str(&style.underline(&format!(
                "{} {} found\n",
                problems.len(),
                pluralized(severity.as_str(), problems.len()),
            )));
            for (rule, count) in rule_counts(&problems) {
                let metadata = rule.and_then(|rule| ctx.rule_metadata.get(rule));
                let displayed = rule_link(rule, metadata, ctx);
                let mut parts = Vec::new();
                if metadata.is_some_and(|metadata| metadata.fixable.is_truthy()) {
                    parts.push("maybe fixable");
                }
                if metadata.is_some_and(|metadata| metadata.deprecated) {
                    parts.push("deprecated");
                }
                let additional = if parts.is_empty() {
                    String::new()
                } else {
                    format!(" ({})", parts.join(", "))
                };
                write!(
                    output,
                    "{}",
                    style.dim(&format!("  {displayed}: {count}{additional}\n"))
                )
                .expect("writing to a `String` cannot fail");
            }
        }
    }

    let fixed = fixed_rules(entries);
    if !fixed.is_empty() {
        let mut lines = String::from("\n");
        let mut total = 0;
        for fixed in &fixed {
            let metadata = ctx.rule_metadata.get(fixed.rule);
            let displayed = rule_link(Some(fixed.rule), metadata, ctx);
            lines.push_str(&style.dim(&format!("  {displayed}: {}\n", fixed.count)));
            total += fixed.count;
        }
        output.push('\n');
        output.push_str(
            &style.underline(&format!("{total} {} fixed", pluralized("problem", total),)),
        );
        output.push_str(&lines);
    }
    output.push('\n');
    output
}

fn string_report_prepared(
    entries: &[Entry<'_>],
    prepared: &[Vec<Item<'_>>],
    ctx: &Context<'_>,
) -> String {
    let style = ctx.style();
    let mut output = invalid_options_formatter(entries, &style);
    output.push_str(&deprecations_formatter(entries, &style));

    let mut result_counts = SeverityCounts::default();
    let mut fixable_counts = SeverityCounts::default();
    for (entry, warnings) in entries.iter().zip(prepared) {
        output.push_str(&formatter_block(entry.source, warnings, ctx, &style));
        for warning in warnings {
            let severity = warning.severity.unwrap_or(Severity::Error);
            result_counts.count(severity);
            let fixable = warning
                .rule
                .and_then(|rule| ctx.rule_metadata.get(rule))
                .map_or(Fixable::No, |metadata| metadata.fixable);
            if fixable.is_strict() {
                fixable_counts.count(severity);
            }
        }
    }

    // `String.prototype.trim` removes the broken spacing the two banner
    // formatters leave behind.
    let trimmed = js_trim(&output);
    if trimmed.is_empty() {
        return String::new();
    }
    let mut result = format!("\n{trimmed}\n");

    let total = result_counts.error + result_counts.warning;
    if total > 0 {
        let error = style.red(&format!(
            "{} {}",
            result_counts.error,
            pluralized("error", result_counts.error),
        ));
        let warning = style.yellow(&format!(
            "{} {}",
            result_counts.warning,
            pluralized("warning", result_counts.warning),
        ));
        let severity = if result_counts.error > 0 {
            Severity::Error
        } else {
            Severity::Warning
        };
        let symbol = format_symbol(severity, ctx.terminal.unicode, &style);
        write!(
            result,
            "\n{symbol} {total} {} ({error}, {warning})",
            pluralized("problem", total),
        )
        .expect("writing to a `String` cannot fail");
    }

    if fixable_counts.error > 0 || fixable_counts.warning > 0 {
        let mut parts = Vec::new();
        if fixable_counts.error > 0 {
            parts.push(format!(
                "{} {}",
                fixable_counts.error,
                pluralized("error", fixable_counts.error),
            ));
        }
        if fixable_counts.warning > 0 {
            parts.push(format!(
                "{} {}",
                fixable_counts.warning,
                pluralized("warning", fixable_counts.warning),
            ));
        }
        write!(
            result,
            "\n  {} potentially fixable with the \"--fix\" option.",
            parts.join(" and "),
        )
        .expect("writing to a `String` cannot fail");
    }

    result.push_str("\n\n");
    result
}

fn prepared_warnings<'a>(entries: &[Entry<'a>]) -> Vec<Vec<Item<'a>>> {
    entries.iter().map(preprocess_warnings).collect()
}

/// Folds parse errors into warnings, defaults the severity and sorts by position,
/// without mutating the input.
fn preprocess_warnings<'a>(entry: &Entry<'a>) -> Vec<Item<'a>> {
    let mut warnings: Vec<Item<'a>> = entry
        .warnings
        .iter()
        .map(|warning| {
            let mut warning = warning.clone();
            // `warning.severity || DEFAULT_SEVERITY` also turns `''` into
            // `"error"`; the enum cannot hold an empty string.
            if warning.severity.is_none() {
                warning.severity = Some(Severity::Error);
            }
            warning
        })
        .collect();
    warnings.extend(entry.parse_errors.iter().map(parse_error_to_warning));
    warnings.sort_by(by_location_order);
    warnings
}

fn parse_error_to_warning<'a>(error: &ParseError<'a>) -> Item<'a> {
    Item {
        line: error.line,
        column: error.column,
        end_line: None,
        end_column: None,
        fix: None,
        rule: Some(error.stylelint_type),
        severity: Some(Severity::Error),
        text: Cow::Owned(format!("{} ({})", error.text, error.stylelint_type)),
        url: None,
    }
}

/// Orders warnings positionless-first, then by line, then by column.
///
/// A line of `0` is falsy in JavaScript, so it counts as "no position" here
/// too. `byLocationOrder` returns `0` whenever a column is `undefined`, which
/// makes the comparator inconsistent and lets `Array.prototype.sort` produce an
/// arbitrary permutation. This ordering is total and agrees with the original
/// on every input Stylelint can produce (a warning always has both a line and
/// a column, or neither).
fn by_location_order(a: &Item<'_>, b: &Item<'_>) -> Ordering {
    fn key(item: &Item<'_>) -> (bool, usize, Option<usize>) {
        let line = item.line.filter(|line| *line != 0);
        (line.is_some(), line.unwrap_or(0), item.column)
    }
    key(a).cmp(&key(b))
}

fn compact_report(entries: &[Entry<'_>]) -> String {
    let mut output = String::new();
    for entry in entries {
        let source = entry.source.unwrap_or("undefined");
        for warning in preprocess_warnings(entry) {
            writeln!(
                output,
                "{source}: line {}, col {}, {} - {}",
                js_number(warning.line),
                js_number(warning.column),
                warning.severity.map_or("undefined", Severity::as_str),
                warning.text,
            )
            .expect("writing to a `String` cannot fail");
        }
    }
    output
}

fn unix_report(entries: &[Entry<'_>]) -> String {
    let mut lines = Vec::new();
    let mut counts = SeverityCounts::default();
    for entry in entries {
        let source = entry.source.unwrap_or("undefined");
        for warning in preprocess_warnings(entry) {
            counts.count(warning.severity.unwrap_or(Severity::Error));
            lines.push(format!(
                "{source}:{}:{}: {} [{}]",
                js_number(warning.line),
                js_number(warning.column),
                warning.text,
                warning.severity.map_or("undefined", Severity::as_str),
            ));
        }
    }
    if lines.is_empty() {
        return String::new();
    }
    let total = counts.error + counts.warning;
    format!(
        "{}\n\n{total} {} ({} {}, {} {})\n",
        lines.join("\n"),
        pluralized("problem", total),
        counts.error,
        pluralized("error", counts.error),
        counts.warning,
        pluralized("warning", counts.warning),
    )
}

fn tap_report(entries: &[Entry<'_>]) -> String {
    let mut lines = vec!["TAP version 14".to_owned(), format!("1..{}", entries.len())];
    for (index, entry) in entries.iter().enumerate() {
        let warnings = preprocess_warnings(entry);
        // An ignored file is never treated as a failure, so `errored` is false.
        let skip = if entry.ignored { " # SKIP ignored" } else { "" };
        let status = if entry.errored { "not " } else { "" };
        lines.push(format!(
            "{status}ok {} - {}{skip}",
            index + 1,
            tap_escape(entry.source.unwrap_or("undefined")),
        ));
        if !entry.errored {
            continue;
        }
        lines.push("  ---".to_owned());
        // `group_by_rule` reproduces the `Object.entries` order, including the
        // hoisting of integer-like rule names.
        for (rule, group) in group_by_rule(&warnings) {
            lines.push(format!("  {rule}:"));
            for warning in group {
                lines.push(format!(
                    "    - message: {}",
                    serde_json::to_string(warning.text.as_ref())
                        .expect("a warning message is always serialisable"),
                ));
                lines.push(format!(
                    "      severity: {}",
                    warning.severity.map_or("undefined", Severity::as_str),
                ));
                lines.push(format!("      line: {}", js_number(warning.line)));
                lines.push(format!("      column: {}", js_number(warning.column)));
                // `isNumber()` is exactly `Option::is_some` here: `0` and `NaN`
                // cannot reach an `Option<usize>`.
                if let Some(end_line) = warning.end_line {
                    lines.push(format!("      endLine: {end_line}"));
                }
                if let Some(end_column) = warning.end_column {
                    lines.push(format!("      endColumn: {end_column}"));
                }
            }
        }
        lines.push("  ...".to_owned());
    }
    lines.push(String::new());
    lines.join("\n")
}

/// Escapes the two characters TAP 14 reserves in a test point description.
fn tap_escape(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    for character in text.chars() {
        if matches!(character, '\\' | '#') {
            output.push('\\');
        }
        output.push(character);
    }
    output
}

/// The array index a property name denotes, if any.
///
/// `Object.entries` lists canonical array-index keys (`"0"`, `"7"`, up to
/// `2^32 - 2`, no leading zeros) first in ascending order, and every other key
/// after them in insertion order.
fn array_index(name: &str) -> Option<u32> {
    let canonical = name == "0" || (!name.is_empty() && !name.starts_with('0'));
    if !canonical || !name.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    name.parse::<u32>().ok().filter(|index| *index != u32::MAX)
}

/// Groups warnings by rule in the order `Object.entries` enumerates them.
fn group_by_rule<'a, 'b>(warnings: &'b [Item<'a>]) -> Vec<(String, Vec<&'b Item<'a>>)> {
    let mut groups: Vec<(String, Vec<&'b Item<'a>>)> = Vec::new();
    for warning in warnings {
        let rule = match warning.rule {
            Some(rule) if !rule.is_empty() => rule.to_owned(),
            // `rule || 'unknown'` folds both `undefined` and `''`.
            _ => "unknown".to_owned(),
        };
        match groups.iter_mut().find(|(name, _)| *name == rule) {
            Some((_, group)) => group.push(warning),
            None => groups.push((rule, vec![warning])),
        }
    }
    // `sort_by_key` is stable, so insertion order survives within each class.
    groups.sort_by_key(|(name, _)| array_index(name).map_or((1_u8, 0_u32), |index| (0, index)));
    groups
}

struct Row {
    line: String,
    column: String,
    symbol: String,
    ink: Option<Ink>,
    text: String,
    rule: String,
}

struct Widths {
    line: usize,
    column: usize,
    symbol: usize,
    text: usize,
    rule: usize,
}

impl Widths {
    fn of(rows: &[Row]) -> Self {
        let mut widths = Self {
            line: 1,
            column: 1,
            symbol: 1,
            text: 1,
            rule: 1,
        };
        for row in rows {
            widths.line = widths.line.max(text_width(&row.line));
            widths.column = widths.column.max(text_width(&row.column));
            widths.symbol = widths.symbol.max(text_width(&row.symbol));
            widths.text = widths.text.max(text_width(&row.text));
            widths.rule = widths.rule.max(text_width(&row.rule));
        }
        widths
    }

    fn full(&self) -> usize {
        self.line + self.column + self.symbol + self.text + self.rule
    }
}

#[derive(Debug, Default)]
struct SeverityCounts {
    error: usize,
    warning: usize,
}

impl SeverityCounts {
    /// Counts one warning severity.
    ///
    /// # Panics
    ///
    /// Panics for [`Severity::Info`] and [`Severity::Success`]. Stylelint never
    /// produces them: its severities are `error` and `warning`, and a missing
    /// severity defaults to `error`. This is a guard against undercounting; the
    /// two extra variants exist because the formatter symbols and colors know how
    /// to render them.
    fn count(&mut self, severity: Severity) {
        match severity {
            Severity::Error => self.error += 1,
            Severity::Warning => self.warning += 1,
            severity @ (Severity::Info | Severity::Success) => {
                panic!("Unknown severity: \"{severity}\"")
            }
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Style {
    color: bool,
}

impl Style {
    fn apply(&self, ink: Ink, text: &str) -> String {
        paint(ink, text, self.color)
    }

    fn red(&self, text: &str) -> String {
        self.apply(Ink::Red, text)
    }

    fn yellow(&self, text: &str) -> String {
        self.apply(Ink::Yellow, text)
    }

    fn dim(&self, text: &str) -> String {
        self.apply(Ink::Dim, text)
    }

    fn underline(&self, text: &str) -> String {
        self.apply(Ink::Underline, text)
    }
}

fn invalid_options_formatter(entries: &[Entry<'_>], style: &Style) -> String {
    let mut seen: Vec<&str> = Vec::new();
    let mut output = String::from("\n");
    for entry in entries {
        for warning in &entry.invalid_option_warnings {
            if seen.contains(&warning.text) {
                continue;
            }
            seen.push(warning.text);
            output.push_str(&style.red("Invalid Option: "));
            output.push_str(warning.text);
            output.push('\n');
        }
    }
    output
}

fn deprecations_formatter(entries: &[Entry<'_>], style: &Style) -> String {
    let deprecations: Vec<&Deprecation<'_>> = entries
        .iter()
        .flat_map(|entry| &entry.deprecations)
        .collect();
    if deprecations.is_empty() {
        return String::new();
    }
    let mut seen: Vec<&str> = Vec::new();
    let mut lines = Vec::new();
    for deprecation in deprecations {
        if seen.contains(&deprecation.text) {
            continue;
        }
        seen.push(deprecation.text);
        let mut line = format!(" {} {}", style.dim("-"), deprecation.text);
        // `if (reference)`: an empty string is falsy in JavaScript.
        if let Some(reference) = deprecation.reference.filter(|value| !value.is_empty()) {
            line.push_str(&style.dim(&format!(" See: {}", style.underline(reference))));
        }
        lines.push(line);
    }
    let mut output = String::from("\n");
    output.push_str(&style.yellow("Deprecation warnings:"));
    for line in lines {
        output.push('\n');
        output.push_str(&line);
    }
    output.push('\n');
    output
}

fn formatter_block(
    source: Option<&str>,
    warnings: &[Item<'_>],
    ctx: &Context<'_>,
    style: &Style,
) -> String {
    if warnings.is_empty() {
        return String::new();
    }
    let mut output = String::from("\n");
    // `result.source || ''` suppresses the header for an empty source.
    if let Some(source) = source.filter(|value| !value.is_empty()) {
        output.push_str(&log_from(source, ctx, style));
        output.push('\n');
    }
    let rows: Vec<Row> = warnings
        .iter()
        .map(|warning| create_row(warning, ctx.terminal.unicode))
        .collect();
    let widths = Widths::of(&rows);
    let message_width = message_width(&widths, ctx);
    let mut first = true;
    for row in &rows {
        for line in format_row(row, &widths, message_width, style) {
            if !first {
                output.push('\n');
            }
            output.push_str(&line);
            first = false;
        }
    }
    output.push('\n');
    output
}

fn create_row(warning: &Item<'_>, unicode: bool) -> Row {
    // `line ? line.toString() : ''`: `0` renders as an empty cell.
    let line = warning
        .line
        .filter(|value| *value != 0)
        .map_or_else(String::new, |value| value.to_string());
    let column = warning
        .column
        .filter(|value| *value != 0)
        .map_or_else(String::new, |value| value.to_string());
    let (symbol, ink) = match warning.severity {
        Some(severity) => (
            severity_symbol(severity, unicode).to_owned(),
            Some(ink_for(severity)),
        ),
        None => (String::new(), None),
    };
    Row {
        line,
        column,
        symbol,
        ink,
        text: format_message_text(warning),
        rule: warning.rule.unwrap_or("").to_owned(),
    }
}

fn message_width(widths: &Widths, ctx: &Context<'_>) -> usize {
    if !ctx.terminal.stdout_is_tty {
        return widths.text;
    }
    let available = ctx.terminal.columns.max(ASSUMED_COLUMNS);
    if available > widths.full() + MARGIN_WIDTHS {
        return widths.text;
    }
    let reserved = widths.full() - widths.text + MARGIN_WIDTHS;
    available.saturating_sub(reserved).max(1)
}

fn format_row(row: &Row, widths: &Widths, message_width: usize, style: &Style) -> Vec<String> {
    let position = format_position(row, widths);
    let rule_cell = if row.rule.is_empty() {
        String::new()
    } else {
        style.dim(&row.rule)
    };
    let styled_symbol = row
        .ink
        .map_or_else(|| row.symbol.clone(), |ink| style.apply(ink, &row.symbol));
    wrap_text(&row.text, message_width)
        .into_iter()
        .enumerate()
        .map(|(index, text_line)| {
            let is_first = index == 0;
            // `' '.repeat(position.length)` uses the plain length, not the
            // display width; positions are ASCII digits and a colon, so both
            // are equal.
            let position_cell = if is_first {
                style.dim(&position)
            } else {
                " ".repeat(position.len())
            };
            let symbol_cell = if is_first {
                align_center(&row.symbol, &styled_symbol, widths.symbol)
            } else {
                " ".repeat(widths.symbol)
            };
            let text_cell = align_left(&text_line, message_width);
            let rule_out = if is_first { rule_cell.as_str() } else { "" };
            let line = format!(
                "{INDENT}{position_cell}{SEPARATOR}{symbol_cell}{SEPARATOR}{text_cell}{SEPARATOR}{rule_out}"
            );
            js_trim_end(&line).to_owned()
        })
        .collect()
}

/// Renders the `line:column` cell of a row.
///
/// `alignRight(line, widths.line) + colon + alignLeft(column, widths.column)`,
/// where `colon` is `':'` when the row has a position and `' '` otherwise:
///
/// ```js
/// const colon = hasPosition(row) ? ':' : ' ';
/// ```
///
/// `hasPosition` is `line !== '' || column !== ''`, so a warning whose
/// position is entirely absent still occupies
/// `widths.line + 1 + widths.column` characters — the separator becomes a
/// space rather than the cell collapsing. That total is an invariant, not an
/// accident: `format_row` blanks the cell on continuation lines with
/// `" ".repeat(position.len())` and has no other way to know its width, so a
/// variable-width position would shift every wrapped line.
///
/// The line is right-aligned and the column left-aligned, which keeps a
/// report that mixes one- and two-digit lines in a single column without
/// moving the colon.
#[must_use]
fn format_position(row: &Row, widths: &Widths) -> String {
    let colon = if row.line.is_empty() && row.column.is_empty() {
        ' '
    } else {
        ':'
    };
    format!(
        "{}{colon}{}",
        align_right(&row.line, widths.line),
        align_left(&row.column, widths.column),
    )
}

fn align_right(text: &str, width: usize) -> String {
    let padding = width.saturating_sub(text_width(text));
    format!("{}{text}", " ".repeat(padding))
}

/// Padding width of a cell: `Math.max(0, width - getStringWidth(text))`.
///
/// The subtraction saturates, and a cell already wider than `width` is
/// **not** truncated: `alignLeft` and `alignCenter` return it whole and the
/// row grows past the budget instead. That case is reachable — `breakWord`
/// always takes at least one grapheme, so a grapheme wider than the message
/// column makes `wrapText` emit a line wider than its width, and
/// `messageWidth` is never below one.
///
/// The width is `getStringWidth(text)`, which strips VT control sequences,
/// so a styled cell is measured as if it were plain. The callers below take
/// the plain form explicitly rather than relying on that stripping.
fn padding_width(text: &str, width: usize) -> usize {
    width.saturating_sub(text_width(text))
}

/// `alignLeft(text, width)`: pads `text` on the right to `width` terminal
/// columns.
///
/// The JavaScript signature is `alignLeft(text, width, fill = ' ')`. No
/// formatter passes a `fill`, so only the default space is modelled;
/// `fill.repeat()` is not width-aware either, so a wider fill would overflow
/// the column rather than pad it — unreachable for the same reason.
#[must_use]
fn align_left(text: &str, width: usize) -> String {
    let padding = padding_width(text, width);
    format!("{text}{}", " ".repeat(padding))
}

/// `alignCenter(text, width)`: pads `text` on both sides to `width` terminal
/// columns, giving the right side any odd column.
///
/// `' '.repeat(Math.floor(padding / 2)) + text + ' '.repeat(Math.ceil(padding / 2))`,
/// so the odd column always goes to the *right*: in a column of odd width
/// the symbol sits one column left of centre. `alignCenter` takes no `fill`.
///
/// `plain` supplies the width and `styled` the characters to emit, which is
/// what `getStringWidth` computes after stripping the escapes that
/// `styleText` added.
#[must_use]
fn align_center(plain: &str, styled: &str, width: usize) -> String {
    let padding = padding_width(plain, width);
    let left = padding / 2;
    format!("{}{styled}{}", " ".repeat(left), " ".repeat(padding - left))
}

fn format_message_text(warning: &Item<'_>) -> String {
    let mut text = String::with_capacity(warning.text.len());
    let mut previous_was_control = false;
    // `replace(/[\u0001-\u001A]+/g, ' ')` collapses each run of control
    // characters into one space. Only `\u0001`–`\u001A` are matched: tab-like
    // controls above `\u001A`, `\u0000` and `\u007F` pass through unchanged.
    for character in warning.text.chars() {
        if ('\u{1}'..='\u{1a}').contains(&character) {
            if !previous_was_control {
                text.push(' ');
            }
            previous_was_control = true;
        } else {
            text.push(character);
            previous_was_control = false;
        }
    }
    // `replace(/\.$/, '')` drops one trailing full stop.
    if text.ends_with('.') {
        text.pop();
    }
    let rule = warning.rule.unwrap_or("undefined");
    let suffix = format!(" ({rule})");
    if let Some(stripped) = text.strip_suffix(&suffix) {
        text.truncate(stripped.len());
    }
    text
}

const fn severity_symbol(severity: Severity, unicode: bool) -> &'static str {
    match (severity, unicode) {
        (Severity::Error, true) => "✖",
        (Severity::Error, false) => "×",
        (Severity::Warning, true) => "⚠",
        (Severity::Warning, false) => "‼",
        (Severity::Info, true) => "ℹ",
        (Severity::Info, false) => "i",
        (Severity::Success, true) => "✔",
        (Severity::Success, false) => "√",
    }
}

const fn ink_for(severity: Severity) -> Ink {
    match severity {
        Severity::Error => Ink::Red,
        Severity::Warning => Ink::Yellow,
        Severity::Info => Ink::Blue,
        Severity::Success => Ink::Green,
    }
}

fn format_symbol(severity: Severity, unicode: bool, style: &Style) -> String {
    style.apply(ink_for(severity), severity_symbol(severity, unicode))
}

fn rule_counts<'a>(problems: &[&Item<'a>]) -> Vec<(Option<&'a str>, usize)> {
    let mut counts: Vec<(Option<&'a str>, usize)> = Vec::new();
    for problem in problems {
        match counts.iter().position(|(rule, _)| *rule == problem.rule) {
            Some(index) => counts[index].1 += 1,
            None => counts.push((problem.rule, 1)),
        }
    }
    counts
}

fn rule_link(rule: Option<&str>, metadata: Option<&RuleMetadata>, ctx: &Context<'_>) -> String {
    let name = rule.unwrap_or("undefined");
    match metadata.and_then(|metadata| metadata.url.as_deref()) {
        Some(url) if !url.is_empty() => hyperlink(url, name, ctx.terminal.hyperlinks).into_owned(),
        _ => name.to_owned(),
    }
}

fn file_link(source: Option<&str>, ctx: &Context<'_>) -> String {
    match source {
        Some(source) if !source.is_empty() && !source.starts_with('<') => {
            hyperlink(&format!("file://{source}"), source, ctx.terminal.hyperlinks).into_owned()
        }
        Some(source) => source.to_owned(),
        None => "undefined".to_owned(),
    }
}

fn log_from(source: &str, ctx: &Context<'_>, style: &Style) -> String {
    if source.starts_with('<') {
        return style.underline(source);
    }
    // `(returnValue && returnValue.cwd) || process.cwd()`: an empty `cwd`
    // is falsy and falls back to the process directory.
    let cwd = if ctx.cwd.as_os_str().is_empty() {
        ctx.process_cwd
    } else {
        ctx.cwd
    };
    let relative = relative_path(cwd, Path::new(source), ctx.process_cwd);
    hyperlink(
        &format!("file://{source}"),
        &relative,
        ctx.terminal.hyperlinks,
    )
    .into_owned()
}

fn fixed_rules<'a>(entries: &[Entry<'a>]) -> Vec<FixedRule<'a>> {
    let mut rules: Vec<FixedRule<'a>> = Vec::new();
    for entry in entries {
        for fixed in &entry.fixed_rules {
            // `if (count)`: zero and undefined counts are dropped.
            if fixed.count == 0 {
                continue;
            }
            match rules.iter_mut().find(|rule| rule.rule == fixed.rule) {
                // A later entry overwrites the count and keeps the position.
                Some(existing) => existing.count = fixed.count,
                None => rules.push(*fixed),
            }
        }
    }
    rules
}

fn js_number(value: Option<usize>) -> String {
    value.map_or_else(|| "undefined".to_owned(), |value| value.to_string())
}

/// `String.prototype.trim` whitespace, which includes the byte order mark and
/// excludes next-line.
fn js_whitespace(character: char) -> bool {
    character == '\u{feff}' || (character.is_whitespace() && character != '\u{85}')
}

fn js_trim(text: &str) -> &str {
    text.trim_matches(js_whitespace)
}

fn js_trim_end(text: &str) -> &str {
    text.trim_end_matches(js_whitespace)
}

const fn plural(count: usize) -> &'static str {
    if count == 1 { "" } else { "s" }
}

fn pluralized(word: &str, count: usize) -> String {
    format!("{word}{}", plural(count))
}

fn relative_path(from: &Path, to: &Path, process_cwd: &Path) -> String {
    let from = normalize(&absolutize(process_cwd, from));
    let to = normalize(&absolutize(process_cwd, to));
    let from_components: Vec<Component<'_>> = from.components().collect();
    let to_components: Vec<Component<'_>> = to.components().collect();
    let common = from_components
        .iter()
        .zip(&to_components)
        .take_while(|(left, right)| left == right)
        .count();
    let mut parts: Vec<String> = Vec::new();
    for _ in common..from_components.len() {
        parts.push("..".to_owned());
    }
    for component in &to_components[common..] {
        parts.push(component.as_os_str().to_string_lossy().into_owned());
    }
    parts.join("/")
}

fn absolutize(process_cwd: &Path, path: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        process_cwd.join(path)
    }
}

/// Resolves `.` and `..` lexically, as `path.resolve` does.
fn normalize(path: &Path) -> PathBuf {
    let mut output = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                output.pop();
            }
            other => output.push(other.as_os_str()),
        }
    }
    output
}

mod presentation {
    use std::borrow::Cow;
    use std::env;
    use std::sync::LazyLock;

    use regex::Regex;
    use unicode_properties::{GeneralCategory, UnicodeGeneralCategory};
    use unicode_segmentation::UnicodeSegmentation;

    use super::{ASSUMED_COLUMNS, js_trim_end};

    /// The terminal facts the formatters branch on.
    ///
    /// Injecting them keeps [`super::render`] free of global state and lets
    /// tests pin every branch.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Terminal {
        /// Whether standard output is a terminal, which gates hyperlinks, the
        /// message wrapping and colour auto-detection.
        pub stdout_is_tty: bool,
        /// Terminal width in columns. `stringFormatter` never wraps narrower
        /// than [`ASSUMED_COLUMNS`], so a smaller value only lowers the ceiling.
        pub columns: usize,
        /// Whether OSC 8 hyperlinks may be emitted.
        pub hyperlinks: bool,
        /// Whether the Unicode symbol set may be used.
        pub unicode: bool,
    }

    impl Default for Terminal {
        fn default() -> Self {
            Self {
                stdout_is_tty: false,
                columns: ASSUMED_COLUMNS,
                hyperlinks: false,
                unicode: true,
            }
        }
    }

    impl Terminal {
        /// Probes the real process: standard output, the terminal size and the
        /// environment variables the two support checks read.
        ///
        /// This is the only place in the module that touches global state
        /// (besides colour auto-detection), and it is called once per CLI run
        /// rather than per render.
        #[must_use]
        pub fn detect() -> Self {
            use std::io::IsTerminal;
            Self {
                stdout_is_tty: std::io::stdout().is_terminal(),
                columns: terminal_size::terminal_size()
                    .map_or(ASSUMED_COLUMNS, |(width, _)| usize::from(width.0)),
                hyperlinks: hyperlink_supported(),
                unicode: unicode_supported(),
            }
        }
    }

    /// The `styleText` format names the formatters use, as an enum rather than
    /// the string the JavaScript passes.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(super) enum Ink {
        Red,
        Yellow,
        Green,
        Blue,
        Dim,
        Underline,
    }

    /// Reads an environment variable the way Node does: UTF-8 with `U+FFFD`
    /// substituted for invalid bytes, `None` for an absent variable.
    fn process_env(key: &str) -> Option<String> {
        env::var_os(key).map(|value| value.to_string_lossy().into_owned())
    }

    /// Whether ANSI styling is emitted, mirroring the `StyleText` function that
    /// `createStyleText(color)` returns.
    ///
    /// `createStyleText` has exactly three branches, and each is modelled here:
    ///
    /// - `color === false` returns `(_format, text) => text`, so nothing is ever
    ///   wrapped and the output stays byte-identical to plain text.
    /// - `color === true` returns `styleText(format, text, { validateStream: false })`,
    ///   which skips the support probe and forces styling on.
    /// - `color === undefined` returns
    ///   `styleText(format, text, { validateStream: true })`, whose
    ///   `shouldColorize(process.stdout)` is
    ///   `FORCE_COLOR !== undefined ? getColorDepth() > 2 : isTTY && getColorDepth() > 2`.
    ///
    /// `stdout_is_tty` is `process.stdout.isTTY`, injected through [`Terminal`].
    /// [`colors_beyond_two`] mirrors Node's `internal/tty.getColorDepth`.
    #[must_use]
    pub(super) fn color_supported(overridden: Option<bool>, stdout_is_tty: bool) -> bool {
        color_supported_with(overridden, stdout_is_tty, &process_env)
    }

    /// [`color_supported`] with an injected environment, for the formatter test.
    #[must_use]
    pub(super) fn color_supported_with(
        overridden: Option<bool>,
        stdout_is_tty: bool,
        get: &dyn Fn(&str) -> Option<String>,
    ) -> bool {
        match overridden {
            Some(color) => color,
            None => {
                if get("FORCE_COLOR").is_some() {
                    colors_beyond_two(get)
                } else {
                    stdout_is_tty && colors_beyond_two(get)
                }
            }
        }
    }

    /// Providers whose mere presence under `CI` selects 256 colours.
    const CI_PROVIDERS: &[&str] = &[
        "APPVEYOR",
        "BUILDKITE",
        "CIRCLECI",
        "DRONE",
        "GITHUB_ACTIONS",
        "GITEA_ACTIONS",
        "GITLAB_CI",
        "TRAVIS",
    ];

    /// Lower-cased `TERM` values that Node maps to 16 or more colours.
    const TERM_ENVS: &[&str] = &[
        "eterm",
        "cons25",
        "console",
        "cygwin",
        "dtterm",
        "gnome",
        "hurd",
        "jfbterm",
        "konsole",
        "kterm",
        "mlterm",
        "mosh",
        "putty",
        "st",
        "rxvt-unicode-24bit",
        "terminator",
        "xterm-kitty",
    ];

    /// Node's `TERM_ENVS_REG_EXP`, folded into one alternation.
    static TERM_REGEXES: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"ansi|color|linux|direct|^con[0-9]*x[0-9]|^rxvt|^screen|^xterm|^vt100|^vt220")
            .expect("the TERM pattern is valid")
    });

    /// `^(9\.(0*[1-9]\d*)\.|\d{2,}\.)` from Node's TeamCity probe.
    static TEAMCITY_VERSION: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(?:9\.(?:0*[1-9][0-9]*)\.|[0-9]{2,}\.)")
            .expect("the TeamCity pattern is valid")
    });

    /// `getColorDepth(env) > 2`, i.e. "at least 16 colours".
    ///
    /// Node's depths are bit counts (2 colours = 1, 16 = 4, 256 = 8, 16m = 24),
    /// so only the distinction "2 colours or not" is needed, which is why the
    /// iTerm 256-versus-truecolor split is not modelled.
    ///
    /// The environment is injected so the decision table can be tested without
    /// mutating the process environment.
    fn colors_beyond_two(get: &dyn Fn(&str) -> Option<String>) -> bool {
        let truthy = |key: &str| get(key).is_some_and(|value| !value.is_empty());

        if let Some(force) = get("FORCE_COLOR") {
            return matches!(force.as_str(), "" | "1" | "true" | "2" | "3");
        }
        if truthy("NODE_DISABLE_COLORS")
            || truthy("NO_COLOR")
            || get("TERM").as_deref() == Some("dumb")
        {
            return false;
        }
        // Node checks `os.release()` here; every Windows 10 build from 10586
        // on reports more than 16 colours, so this assumes one.
        if cfg!(windows) {
            return true;
        }
        if truthy("TMUX") {
            return true;
        }
        // `hasOwn(env, ...)`: a present but empty variable still counts.
        if get("TF_BUILD").is_some() && get("AGENT_NAME").is_some() {
            return true;
        }
        if get("CI").is_some() {
            return CI_PROVIDERS.iter().any(|sign| get(sign).is_some())
                || get("CI_NAME").as_deref() == Some("codeship");
        }
        if let Some(version) = get("TEAMCITY_VERSION") {
            return TEAMCITY_VERSION.is_match(&version);
        }
        if matches!(
            get("TERM_PROGRAM").as_deref(),
            Some("iTerm.app" | "HyperTerm" | "MacTerm" | "Apple_Terminal")
        ) {
            return true;
        }
        if matches!(get("COLORTERM").as_deref(), Some("truecolor" | "24bit")) {
            return true;
        }
        if let Some(term) = get("TERM").filter(|term| !term.is_empty()) {
            if term.contains("truecolor") || term.starts_with("xterm-256") {
                return true;
            }
            let lowered = term.to_lowercase();
            if TERM_ENVS.contains(&lowered.as_str()) || TERM_REGEXES.is_match(&lowered) {
                return true;
            }
        }
        truthy("COLORTERM")
    }

    /// The SGR open and close codes `node:util`'s `styleText` uses.
    const fn sgr(ink: Ink) -> (u8, u8) {
        match ink {
            Ink::Red => (31, 39),
            Ink::Yellow => (33, 39),
            Ink::Green => (32, 39),
            Ink::Blue => (34, 39),
            Ink::Dim => (2, 22),
            Ink::Underline => (4, 24),
        }
    }

    /// Wraps `text` in the SGR pair that `styleText(format, text)` emits.
    ///
    /// `createStyleText` does not use `chalk`: it returns `node:util`'s
    /// `styleText`, which wraps the text once and knows nothing about nesting,
    /// so a nested call leaves the outer style closed instead of re-opening it.
    /// Every branch here is therefore a plain one-shot wrap, and `paint` never
    /// has to look inside `text` for escapes.
    ///
    /// The codes are literal rather than taken from a colour crate, so there is
    /// nothing to disagree with `inspect.colors`: `39` closes the four colours,
    /// `22` closes dim and `24` closes underline.
    #[must_use]
    pub(super) fn paint(ink: Ink, text: &str, color: bool) -> String {
        if !color {
            return text.to_owned();
        }
        let (open, close) = sgr(ink);
        format!("\u{1b}[{open}m{text}\u{1b}[{close}m")
    }

    /// Inclusive ranges of the East Asian Wide and Fullwidth code points.
    ///
    /// This is deliberately *not* the `East_Asian_Width` table, which is why
    /// `unicode-width` disagreed with it: `U+3248..=U+324F` and `U+A4C7..=U+A95F`
    /// are wide there but not here, and every Ambiguous code point - including
    /// `U+2329`/`U+232A` - is one column here.
    const WIDE_RANGES: &[(u32, u32)] = &[
        (0x1100, 0x115F),   // Hangul Jamo
        (0x2329, 0x232A),   // Left- and right-pointing angle brackets
        (0x2E80, 0x303E),   // CJK Radicals Supplement .. CJK Symbols and Punctuation
        (0x3040, 0x3247),   // Hiragana .. Enclosed CJK Letters and Months
        (0x3250, 0x4DBF),   // Enclosed CJK Letters and Months .. CJK Unified Ideographs Extension A
        (0x4E00, 0xA4C6),   // CJK Unified Ideographs .. Yi Radicals
        (0xA960, 0xA97C),   // Hangul Jamo Extended-A
        (0xAC00, 0xD7A3),   // Hangul Syllables
        (0xF900, 0xFAFF),   // CJK Compatibility Ideographs
        (0xFE10, 0xFE19),   // Vertical Forms
        (0xFE30, 0xFE6B),   // CJK Compatibility Forms .. Small Form Variants
        (0xFF01, 0xFF60),   // Fullwidth Forms
        (0xFFE0, 0xFFE6),   // Fullwidth Signs
        (0x1B000, 0x1B001), // Kana Supplement
        (0x1F200, 0x1F251), // Enclosed Ideographic Supplement
        (0x20000, 0x3FFFD), // CJK Unified Ideographs Extension B .. Tertiary Ideographic Plane
    ];

    /// Terminal columns of `text`.
    ///
    /// The shape of that function is preserved rather than simplified, because
    /// its early returns decide the answer:
    ///
    /// 1. Printable ASCII is counted by length, and `\P{ASCII}`/`\p{Control}`
    ///    together mean a tab or a `DEL` disqualifies the fast path even though
    ///    both are ASCII.
    /// 2. VT control sequences are stripped, and the fast path is retried: an
    ///    all-escape string can become printable ASCII.
    /// 3. A single remaining code point is one grapheme cluster and skips
    ///    segmentation, which is what `Intl.Segmenter` would cost. Grapheme
    ///    clusters come from `unicode-segmentation`.
    #[must_use]
    pub(super) fn text_width(text: &str) -> usize {
        if is_printable_ascii(text) {
            return text.len();
        }
        let visible = strip_vt_control_characters(text);
        if is_printable_ascii(&visible) {
            return visible.len();
        }
        // A single code point is always one grapheme cluster, so it needs no
        // segmenter.
        let mut code_points = visible.chars();
        if matches!((code_points.next(), code_points.next()), (Some(_), None)) {
            return grapheme_width(&visible);
        }
        visible.graphemes(true).map(grapheme_width).sum()
    }

    /// Terminal columns of one grapheme cluster.
    ///
    /// `getGraphemeWidth` checks the emoji pattern *after* locating the base but
    /// *before* the wide ranges, so an emoji presentation wins over a narrow
    /// base: `☺️` is two columns although `U+263A` is not wide.
    fn grapheme_width(grapheme: &str) -> usize {
        // `[...grapheme].find(isPrintableCharacter)`: the base is the first code
        // point that is ignored by neither the terminal nor the renderer, not
        // simply the first one. A cluster of nothing but ignorables takes no
        // column at all.
        let Some(base) = grapheme
            .chars()
            .find(|&character| !is_non_printable_character(character))
        else {
            return 0;
        };
        if is_emoji_grapheme(grapheme) {
            return 2;
        }
        if is_wide_character(base) { 2 } else { 1 }
    }

    /// Inclusive ranges of the `Default_Ignorable_Code_Point` property, copied
    /// from `DerivedCoreProperties.txt`.
    ///
    /// `NON_PRINTABLE_CHARACTER_PATTERN` names this property alongside four
    /// general categories, and it is not redundant with them: `U+200B` is a
    /// space separator, `U+115F`/`U+3164`/`U+FFA0` are letters, and `U+2065`,
    /// `U+FFF0..=U+FFF8` and the unassigned tail of the tags block are
    /// unassigned, so the categories alone would give each of them a column.
    const DEFAULT_IGNORABLE_RANGES: &[(u32, u32)] = &[
        (0x00AD, 0x00AD),   // SOFT HYPHEN
        (0x034F, 0x034F),   // COMBINING GRAPHEME JOINER
        (0x061C, 0x061C),   // ARABIC LETTER MARK
        (0x115F, 0x1160),   // HANGUL CHOSEONG FILLER .. HANGUL JUNGSEONG FILLER
        (0x17B4, 0x17B5),   // KHMER VOWEL INHERENT AQ .. KHMER VOWEL INHERENT AA
        (0x180B, 0x180F),   // MONGOLIAN FREE VARIATION SELECTORS and VOWEL SEPARATOR
        (0x200B, 0x200F),   // ZERO WIDTH SPACE .. RIGHT-TO-LEFT MARK
        (0x202A, 0x202E),   // LEFT-TO-RIGHT EMBEDDING .. RIGHT-TO-LEFT OVERRIDE
        (0x2060, 0x206F),   // WORD JOINER .. NOMINAL DIGIT SHAPES
        (0x3164, 0x3164),   // HANGUL FILLER
        (0xFE00, 0xFE0F),   // VARIATION SELECTOR-1 .. 16
        (0xFEFF, 0xFEFF),   // ZERO WIDTH NO-BREAK SPACE
        (0xFFA0, 0xFFA0),   // HALFWIDTH HANGUL FILLER
        (0xFFF0, 0xFFF8),   // <reserved>
        (0x1BCA0, 0x1BCA3), // SHORTHAND FORMAT LETTER OVERLAP .. SHORTHAND FORMAT UP STEP
        (0x1D173, 0x1D17A), // MUSICAL SYMBOL BEGIN BEAM .. MUSICAL SYMBOL END PHRASE
        // LANGUAGE TAG, TAG SPACE .. CANCEL TAG, VARIATION SELECTOR-17 .. 256 and
        // the unassigned ranges between them, merged into the one span they form.
        (0xE0000, 0xE0FFF),
    ];

    /// Whether a code point carries the `Default_Ignorable_Code_Point` property.
    ///
    /// The ranges were generated from `\p{Default_Ignorable_Code_Point}` of
    /// Node 26 (Unicode 17.0), the version used to record the formatter outputs.
    fn is_default_ignorable(character: char) -> bool {
        let code_point = character as u32;
        DEFAULT_IGNORABLE_RANGES
            .iter()
            .any(|&(start, end)| (start..=end).contains(&code_point))
    }

    /// Whether a code point takes no column of its own.
    ///
    /// `NON_PRINTABLE_CHARACTER_PATTERN` also lists `\p{Surrogate}`, which a Rust
    /// `char` cannot hold, so it is not repeated here.
    ///
    /// `general_category()` returns a [`GeneralCategory`] with an `Unassigned`
    /// variant, which matches none of the four categories in the JavaScript
    /// pattern either.
    fn is_non_printable_character(character: char) -> bool {
        is_default_ignorable(character)
            || matches!(
                character.general_category(),
                GeneralCategory::Control
                    | GeneralCategory::Format
                    | GeneralCategory::NonspacingMark
                    | GeneralCategory::EnclosingMark
            )
    }

    /// `\p{Emoji_Presentation}`, backed by `icu_properties` compiled data.
    fn is_emoji_presentation(character: char) -> bool {
        icu_properties::CodePointSetData::new::<icu_properties::props::EmojiPresentation>()
            .contains(character)
    }

    /// `\p{Extended_Pictographic}`. See [`is_emoji_presentation`].
    fn is_extended_pictographic(character: char) -> bool {
        icu_properties::CodePointSetData::new::<icu_properties::props::ExtendedPictographic>()
            .contains(character)
    }

    /// Whether a grapheme cluster renders as an emoji.
    ///
    /// `EMOJI_PATTERN` is
    /// `/\p{Emoji_Presentation}|\p{Extended_Pictographic}\uFE0F|\u20E3/u`: a
    /// default emoji presentation anywhere in the cluster, a text-presentation
    /// pictograph followed by VS16, or any keycap sequence.
    fn is_emoji_grapheme(grapheme: &str) -> bool {
        let mut characters = grapheme.chars().peekable();
        while let Some(character) = characters.next() {
            if is_emoji_presentation(character) || character == '\u{20E3}' {
                return true;
            }
            if is_extended_pictographic(character) && characters.peek() == Some(&'\u{FE0F}') {
                return true;
            }
        }
        false
    }

    fn is_wide_character(character: char) -> bool {
        let code_point = character as u32;
        WIDE_RANGES
            .iter()
            .any(|&(start, end)| (start..=end).contains(&code_point))
    }

    /// The `ansi` pattern of Node's `stripVTControlCharacters`
    /// (`internal/util/inspect`). `\d` is spelled `[0-9]` because it is ASCII
    /// only in JavaScript and Unicode-aware in the `regex` crate.
    static VT_CONTROL_SEQUENCE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"(?:\x1B\][\s\S]*?(?:\x07|\x1B\x5C|\x{9C}))",
            r"|[\x1B\x{9B}][\[\]()#;?]*",
            r"(?:[0-9]{1,4}(?:[;:][0-9]{0,4})*)?",
            r"[0-9A-PR-TZcf-nq-uy=><~]",
        ))
        .expect("the VT control sequence pattern is valid")
    });

    /// Removes VT control sequences, mirroring `stripVTControlCharacters`.
    fn strip_vt_control_characters(text: &str) -> Cow<'_, str> {
        VT_CONTROL_SEQUENCE.replace_all(text, "")
    }

    /// Whether every code point of `text` is printable ASCII.
    ///
    /// `NON_PRINTABLE_ASCII_PATTERN` is `/[\P{ASCII}\p{Control}]/u`, so the fast
    /// path is taken only when there is no non-ASCII code point *and* no control
    /// character: a tab or a `DEL` disqualifies the text even though both are
    /// ASCII.
    fn is_printable_ascii(text: &str) -> bool {
        text.bytes()
            .all(|byte| byte.is_ascii_graphic() || byte == b' ')
    }

    /// Characters after which a word wider than the available width may break.
    ///
    /// `BREAK_CHARACTERS` has no space: `wrap_text` splits on spaces first, and
    /// a space can never appear inside the word `break_word` is given.
    const BREAK_CHARACTERS: [char; 7] = ['\\', '/', '_', '.', ',', ';', '-'];

    /// `BREAK_CHARACTERS.has(grapheme)`: the whole cluster must be the one
    /// character, not merely start with it.
    fn is_break_character(grapheme: &str) -> bool {
        let mut chars = grapheme.chars();
        match (chars.next(), chars.next()) {
            (Some(character), None) => BREAK_CHARACTERS.contains(&character),
            _ => false,
        }
    }

    /// Splits `word` into a head that fits `width` and the rest.
    ///
    /// The head is cut at the last break character seen so far when there is
    /// one, otherwise at the last cluster that still fit. At least one cluster
    /// is always taken, so a cluster wider than `width` returns a head wider
    /// than `width` rather than looping forever.
    fn break_word(word: &str, width: usize) -> (&str, &str) {
        let mut head_end = 0;
        let mut head_width = 0;
        let mut break_end = 0;
        for (offset, grapheme) in word.grapheme_indices(true) {
            let cluster_width = text_width(grapheme);
            if head_end > 0 && head_width + cluster_width > width {
                break;
            }
            head_end = offset + grapheme.len();
            head_width += cluster_width;
            // Avoid a line of only the break character.
            if is_break_character(grapheme) && head_end > grapheme.len() {
                break_end = head_end;
            }
        }
        let cut = if break_end > 0 { break_end } else { head_end };
        (&word[..cut], &word[cut..])
    }

    /// Greedy word wrap to `width` terminal columns, mirroring `wrapText`.
    ///
    /// Consumed spaces are dropped; inner runs of spaces survive, because
    /// `text.split(' ')` yields empty words that rejoin as `"  "`. A word wider
    /// than `width` is hard-broken by [`break_word`].
    #[must_use]
    pub(super) fn wrap_text(text: &str, width: usize) -> Vec<String> {
        if text_width(text) <= width {
            return vec![text.to_owned()];
        }
        let mut lines = Vec::new();
        let mut line = String::new();
        for word in text.split(' ') {
            let candidate = if line.is_empty() {
                word.to_owned()
            } else {
                format!("{line} {word}")
            };
            if text_width(&candidate) <= width {
                line = candidate;
                continue;
            }
            if !line.is_empty() {
                lines.push(js_trim_end(&line).to_owned());
            }
            line = word.to_owned();
            while text_width(&line) > width {
                let (head, rest) = break_word(&line, width);
                lines.push(head.to_owned());
                line = rest.to_owned();
            }
        }
        if !line.is_empty() {
            lines.push(js_trim_end(&line).to_owned());
        }
        lines
    }

    /// Wraps `text` in an OSC 8 hyperlink, mirroring `terminalLink`.
    ///
    /// The URL is inserted verbatim — no percent-encoding, no `file://`
    /// construction — because `terminalLink` concatenates what it is given.
    /// `linkFrom`/`fileLink` build the URL before calling in.
    #[must_use]
    pub(super) fn hyperlink<'a>(url: &str, text: &'a str, enabled: bool) -> Cow<'a, str> {
        if !enabled {
            return Cow::Borrowed(text);
        }
        Cow::Owned(format!("\u{1b}]8;;{url}\u{7}{text}\u{1b}]8;;\u{7}"))
    }

    /// Whether `key` is set to `expected`.
    ///
    /// `process.env.KEY === expected`: an absent variable is `undefined`, which
    /// equals no string, so a missing key is `false`. A value that is not valid
    /// UTF-8 cannot equal an ASCII literal either, so `env::var`'s rejection is
    /// the right answer here.
    fn env_eq(key: &str, expected: &str) -> bool {
        env::var(key).is_ok_and(|value| value == expected)
    }

    /// Whether `key` is set to a non-empty value.
    ///
    /// `Boolean(process.env.KEY)`: an absent variable *and* one exported as the
    /// empty string are both falsy, while every other value is truthy whatever
    /// it holds. A presence check would take `KEY=""` for a match.
    ///
    /// This is deliberately not the operator [`hyperlink_supported`] uses:
    /// Hyperlink support tests `'WT_SESSION' in process.env`, which *is* a presence
    /// check. The two helpers model two different JavaScript operators on the same
    /// variable and must not be merged.
    fn env_truthy(key: &str) -> bool {
        env::var_os(key).is_some_and(|value| !value.is_empty())
    }

    /// Whether `key` starts with `prefix`.
    ///
    /// `process.env.KEY?.startsWith(prefix)`: the optional chain turns an absent
    /// variable into `false` rather than an error.
    ///
    /// Node decodes an environment value as UTF-8 and substitutes `U+FFFD` for
    /// invalid bytes, which `to_string_lossy` reproduces.
    fn env_starts_with(key: &str, prefix: &str) -> bool {
        env::var_os(key).is_some_and(|value| value.to_string_lossy().starts_with(prefix))
    }

    /// Whether a hyperlink emits an OSC 8 sequence instead of the plain text.
    ///
    /// `isHyperlinkSupported` refuses non-terminals and CI outright, then
    /// special-cases Windows and rejects a `dumb` terminal everywhere else. An
    /// unset `TERM` counts as support — `process.env.TERM !== 'dumb'` is
    /// `undefined !== 'dumb'`, which is `true`.
    ///
    /// `cfg!` rather than `#[cfg]`: the non-Windows code path still has to
    /// compile on Windows and vice versa, and gating with the attribute would
    /// leave [`env_truthy`] unused on one platform and trip `dead_code`.
    fn hyperlink_supported() -> bool {
        use std::io::IsTerminal;
        if !std::io::stdout().is_terminal() {
            return false;
        }
        // `'CI' in process.env`: presence matters, the value does not. This is
        // the operator [`env_truthy`] is deliberately *not*.
        if env::var_os("CI").is_some() {
            return false;
        }
        if cfg!(windows) {
            // Presence again.
            return env::var_os("WT_SESSION").is_some();
        }
        !env_eq("TERM", "dumb")
    }

    /// Whether the terminal can draw the Unicode symbols.
    ///
    /// Outside Windows the answer is one negative probe: the Linux kernel
    /// console cannot draw them, and every other terminal — including one with
    /// `TERM` unset — is assumed to.
    ///
    /// Windows checks nine environment probes in order. The first two are truthiness
    /// checks, so a variable exported as the empty string does not count. The last one
    /// is a prefix test.
    fn unicode_supported() -> bool {
        if !cfg!(windows) {
            // Linux console (kernel).
            return !env_eq("TERM", "linux");
        }
        env_truthy("WT_SESSION") // Windows Terminal
            || env_truthy("TERMINUS_SUBLIME") // Terminus (<0.2.27)
            || env_eq("ConEmuTask", "{cmd::Cmder}") // ConEmu and cmder
            || env_eq("TERM_PROGRAM", "Terminus-Sublime")
            || env_eq("TERM_PROGRAM", "vscode")
            || env_eq("TERM", "xterm-256color")
            || env_eq("TERM", "alacritty")
            || env_eq("TERMINAL_EMULATOR", "JetBrains-JediTerm")
            || env_starts_with("TERM", "rxvt-unicode") // fork of rxvt
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[cfg(not(windows))]
        fn env_of<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
            move |key| {
                pairs
                    .iter()
                    .find(|(name, _)| *name == key)
                    .map(|(_, value)| (*value).to_owned())
            }
        }

        #[test]
        fn text_width_counts_terminal_columns() {
            for (text, expected) in [
                ("", 0),
                ("foo", 3),
                ("a\tb", 2),              // a tab is a control character: no column
                ("\u{007F}", 0),          // DEL is a control character too
                ("\u{2329}", 2),          // WIDE_RANGES, where `unicode-width` says 1
                ("简体中文", 8),          // CJK Unified Ideographs
                ("ひらがな", 8),          // Hiragana
                ("한국어", 6),            // Hangul Syllables
                ("\u{1F600}", 2),         // Emoji_Presentation
                ("\u{263A}\u{FE0F}", 2),  // Extended_Pictographic + VS16
                ("1\u{FE0F}\u{20E3}", 2), // keycap
                ("e\u{0301}", 1),         // base plus a nonspacing mark
                ("\u{200B}", 0),          // zero-width space is Default_Ignorable
                // One grapheme cluster, one base, one answer: summing per code
                // point would give 6.
                ("👨‍👩‍👧", 2),
                // Regional indicators are `Emoji_Presentation`, so a flag pair
                // is one two-column cluster.
                ("🇺🇸", 2),
            ] {
                assert_eq!(text_width(text), expected, "width of `{text}`");
            }
        }

        #[test]
        fn text_width_strips_vt_control_sequences() {
            assert_eq!(text_width("\u{1B}[31mfoo\u{1B}[0m"), 3, "SGR is invisible");
            assert_eq!(
                text_width("\u{1B}]8;;https://example.com\u{0007}link"),
                4,
                "an OSC hyperlink contributes only its text"
            );
            assert_eq!(text_width("\u{001B}"), 0, "a lone escape takes no column");
        }

        #[test]
        fn strip_vt_control_characters_removes_whole_sequences() {
            assert_eq!(strip_vt_control_characters("\u{1B}[1;31mx\u{1B}[0m"), "x");
            assert_eq!(strip_vt_control_characters("plain"), "plain");
        }

        #[test]
        fn default_ignorable_covers_the_code_points_general_category_misses() {
            // `Lo` (`115F`, `3164`, `FFA0`), `Zs` (`200B`) and `Cn` (`2065`,
            // `FFF0`, `E0000`) are outside `Control | Format | NonspacingMark |
            // EnclosingMark`, so only the property table keeps them at zero
            // columns the way `\p{Default_Ignorable_Code_Point}` does.
            for character in [
                '\u{115F}',
                '\u{200B}',
                '\u{2065}',
                '\u{3164}',
                '\u{FFA0}',
                '\u{FFF0}',
                '\u{E0000}',
            ] {
                assert!(
                    is_non_printable_character(character),
                    "U+{:04X} is default-ignorable",
                    character as u32
                );
            }
            // A letter and two space separators outside the table take a column.
            for character in ['a', ' ', '\u{3000}'] {
                assert!(
                    !is_non_printable_character(character),
                    "U+{:04X} is printable",
                    character as u32
                );
            }
        }

        #[test]
        fn paint_emits_style_text_sgr_codes() {
            assert_eq!(paint(Ink::Red, "x", true), "\u{1b}[31mx\u{1b}[39m");
            assert_eq!(paint(Ink::Yellow, "x", true), "\u{1b}[33mx\u{1b}[39m");
            assert_eq!(paint(Ink::Green, "x", true), "\u{1b}[32mx\u{1b}[39m");
            assert_eq!(paint(Ink::Blue, "x", true), "\u{1b}[34mx\u{1b}[39m");
            assert_eq!(paint(Ink::Dim, "x", true), "\u{1b}[2mx\u{1b}[22m");
            assert_eq!(paint(Ink::Underline, "x", true), "\u{1b}[4mx\u{1b}[24m");
        }

        #[test]
        fn paint_is_transparent_without_colour() {
            assert_eq!(
                paint(Ink::Red, "x", false),
                "x",
                "`color: false` must emit no escape at all"
            );
        }

        #[test]
        fn color_supported_honours_an_explicit_choice() {
            // `createStyleText(false)` returns the identity function and
            // `createStyleText(true)` passes `validateStream: false`, so both
            // branches are decided by the argument alone, whatever the stream.
            assert!(
                !color_supported(Some(false), true),
                "`color: false` disables styling"
            );
            assert!(
                color_supported(Some(true), false),
                "`color: true` forces styling"
            );
        }

        #[cfg(not(windows))]
        #[test]
        fn colors_beyond_two_follows_node() {
            // FORCE_COLOR wins over everything else.
            for value in ["", "1", "true", "2", "3"] {
                assert!(colors_beyond_two(&env_of(&[("FORCE_COLOR", value)])));
            }
            for value in ["0", "false", "4"] {
                assert!(
                    !colors_beyond_two(&env_of(&[("FORCE_COLOR", value), ("TERM", "xterm")])),
                    "FORCE_COLOR={value} turns colour off even for a capable TERM",
                );
            }
            // The 2-colour switches.
            assert!(!colors_beyond_two(&env_of(&[
                ("NO_COLOR", "1"),
                ("TERM", "xterm-256color"),
            ])));
            assert!(
                colors_beyond_two(&env_of(&[("NO_COLOR", ""), ("TERM", "xterm")])),
                "an empty NO_COLOR is ignored",
            );
            assert!(!colors_beyond_two(&env_of(&[("TERM", "dumb")])));
            // CI: presence of a provider, not its value; the CI key itself is
            // also checked for presence by Node.
            assert!(!colors_beyond_two(&env_of(&[("CI", "1")])));
            assert!(!colors_beyond_two(&env_of(&[("CI", "")])));
            assert!(colors_beyond_two(&env_of(&[
                ("CI", ""),
                ("GITHUB_ACTIONS", "")
            ])));
            assert!(colors_beyond_two(&env_of(&[
                ("CI", ""),
                ("GITEA_ACTIONS", "")
            ])));
            assert!(colors_beyond_two(&env_of(&[
                ("TF_BUILD", ""),
                ("AGENT_NAME", "")
            ])));
            assert!(colors_beyond_two(&env_of(&[("TERM", "xterm-truecolor")])));
            assert!(colors_beyond_two(&env_of(&[("TERM", "direct")])));
            // Terminal identification.
            assert!(colors_beyond_two(&env_of(&[("COLORTERM", "truecolor")])));
            assert!(colors_beyond_two(&env_of(&[("TERM", "xterm-256color")])));
            assert!(colors_beyond_two(&env_of(&[(
                "TERM_PROGRAM",
                "Apple_Terminal"
            )])));
            assert!(!colors_beyond_two(&env_of(&[])));
        }

        #[test]
        fn wrap_text_returns_a_fitting_line() {
            assert_eq!(wrap_text("foo bar", 7), ["foo bar"]);
            assert_eq!(wrap_text("", 1), [""]);
        }

        #[test]
        fn wrap_text_breaks_at_spaces_and_drops_them() {
            assert_eq!(wrap_text("foo bar baz", 7), ["foo bar", "baz"]);
            assert_eq!(wrap_text("foo bar baz", 6), ["foo", "bar", "baz"]);
            assert_eq!(wrap_text("foo  bar", 5), ["foo", "bar"]);
        }

        #[test]
        fn wrap_text_keeps_inner_whitespace() {
            assert_eq!(wrap_text("foo  bar baz", 8), ["foo  bar", "baz"]);
        }

        #[test]
        fn wrap_text_breaks_long_words() {
            assert_eq!(wrap_text("aaaaaaaaaa", 4), ["aaaa", "aaaa", "aa"]);
            assert_eq!(
                wrap_text("foo aaaaaaaaaa", 4),
                ["foo", "aaaa", "aaaa", "aa"]
            );
        }

        #[test]
        fn wrap_text_prefers_break_characters() {
            assert_eq!(
                wrap_text("a/very/long/path", 7),
                ["a/very/", "long/", "path"]
            );
            assert_eq!(wrap_text("/long/path", 4), ["/lon", "g/", "path"]);
            assert_eq!(
                wrap_text("selector-max-specificity", 10),
                ["selector-", "max-", "specificit", "y"]
            );
        }

        #[test]
        fn wrap_text_breaks_by_terminal_columns() {
            assert_eq!(wrap_text("简体中文简体中文", 8), ["简体中文", "简体中文"]);
            assert_eq!(
                wrap_text("简体中文简体中文", 7),
                ["简体中", "文简体", "中文"]
            );
            assert_eq!(wrap_text("简体中文 简体中文", 8), ["简体中文", "简体中文"]);
        }

        #[test]
        fn wrap_text_takes_one_grapheme_per_line_at_least() {
            assert_eq!(wrap_text("简体", 1), ["简", "体"]);
        }

        #[test]
        fn wrap_text_breaks_a_word_wider_than_the_column() {
            // `breakWord` always takes at least one cluster, so a cluster wider
            // than the column still ends up on a line of its own rather than
            // looping forever.
            assert_eq!(wrap_text("简", 1), ["简"]);
        }

        #[test]
        fn hyperlink_emits_osc8_with_bel() {
            assert_eq!(
                hyperlink("file:///a", "a", true),
                "\u{1b}]8;;file:///a\u{7}a\u{1b}]8;;\u{7}",
            );
            assert_eq!(hyperlink("file:///a", "a", false), "a");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn terminal() -> Terminal {
        Terminal {
            stdout_is_tty: false,
            columns: ASSUMED_COLUMNS,
            hyperlinks: false,
            unicode: true,
        }
    }

    fn warning<'a>(
        line: Option<usize>,
        column: Option<usize>,
        rule: &'a str,
        severity: Severity,
        text: &'a str,
    ) -> Item<'a> {
        Item {
            line,
            column,
            rule: Some(rule),
            severity: Some(severity),
            text: Cow::Borrowed(text),
            ..Item::default()
        }
    }

    fn entry<'a>(source: &'a str, warnings: Vec<Item<'a>>) -> Entry<'a> {
        Entry {
            source: Some(source),
            errored: !warnings.is_empty(),
            warnings,
            ..Entry::default()
        }
    }

    fn context<'a>(
        terminal: Terminal,
        rule_metadata: &'a HashMap<String, RuleMetadata>,
    ) -> Context<'a> {
        Context {
            cwd: Path::new("."),
            process_cwd: Path::new("."),
            color: Some(false),
            terminal,
            rule_metadata,
        }
    }

    #[test]
    fn formatter_names_match_stylelint() {
        assert_eq!(Formatter::from_name("compact"), Some(Formatter::Compact));
        assert_eq!(Formatter::from_name("json"), Some(Formatter::Json));
        assert_eq!(Formatter::from_name("verbose"), Some(Formatter::Verbose));
        assert_eq!(
            Formatter::from_name("github"),
            None,
            "`github` is not ported"
        );
        assert_eq!(
            "tap".parse::<Formatter>(),
            Ok(Formatter::Tap),
            "`FromStr` and `from_name` must agree",
        );
        assert_eq!(
            Formatter::invalid_option_message(),
            "You must use a valid formatter option: \"compact\", \"json\", \"string\", \"tap\", \"unix\", \"verbose\" or a function"
        );
    }

    #[test]
    fn json_report_keeps_stylelint_key_order() {
        let report = json_report(&[entry(
            "a.css",
            vec![warning(
                Some(1),
                Some(2),
                "color-no-invalid-hex",
                Severity::Error,
                "Unexpected invalid hex color",
            )],
        )]);
        assert_eq!(
            report,
            concat!(
                r#"[{"source":"a.css","deprecations":[],"invalidOptionWarnings":[],"parseErrors":[],"errored":true,"#,
                r#""warnings":[{"line":1,"column":2,"rule":"color-no-invalid-hex","severity":"error","text":"Unexpected invalid hex color"}]}]"#,
            ),
        );
    }

    #[test]
    fn json_report_nests_invalid_option_warnings_in_an_object() {
        let mut entry = entry("a.css", Vec::new());
        entry.errored = false;
        entry
            .invalid_option_warnings
            .push(InvalidOptionWarning { text: "oops" });
        assert!(
            json_report(&[entry]).contains(r#""invalidOptionWarnings":[{"text":"oops"}]"#),
            "`LintResult.invalidOptionWarnings` holds `{{ text }}` objects, not strings",
        );
    }

    #[test]
    fn compact_report_is_empty_without_warnings() {
        let mut ignored = entry("a.css", Vec::new());
        ignored.errored = false;
        ignored.ignored = true;
        assert_eq!(compact_report(&[entry("a.css", Vec::new())]), "");
        assert_eq!(compact_report(&[ignored]), "");
    }

    #[test]
    fn compact_report_folds_parse_errors_with_undefined_positions() {
        let entry = Entry {
            source: Some("a.css"),
            errored: true,
            parse_errors: vec![ParseError {
                line: None,
                column: None,
                stylelint_type: "CssSyntaxError",
                text: "Unknown word",
            }],
            ..Entry::default()
        };
        assert_eq!(
            compact_report(&[entry]),
            "a.css: line undefined, col undefined, error - Unknown word (CssSyntaxError)\n",
        );
    }

    #[test]
    fn compact_report_sorts_parse_errors_before_later_warnings() {
        let entry = Entry {
            source: Some("a.css"),
            errored: true,
            warnings: vec![warning(
                Some(3),
                Some(2),
                "bar",
                Severity::Error,
                "Unexpected foo",
            )],
            parse_errors: vec![ParseError {
                line: Some(1),
                column: Some(1),
                stylelint_type: "parseError",
                text: "Cannot parse selector",
            }],
            ..Entry::default()
        };
        assert_eq!(
            compact_report(&[entry]),
            concat!(
                "a.css: line 1, col 1, error - Cannot parse selector (parseError)\n",
                "a.css: line 3, col 2, error - Unexpected foo\n",
            ),
        );
    }

    #[test]
    fn unix_report_matches_stylelint_counts() {
        let entry = entry(
            "a.css",
            vec![
                warning(
                    Some(1),
                    Some(1),
                    "b",
                    Severity::Error,
                    "Unexpected invalid hex color",
                ),
                warning(
                    Some(2),
                    Some(3),
                    "c",
                    Severity::Warning,
                    "Unexpected empty block",
                ),
            ],
        );
        assert_eq!(
            unix_report(&[entry]),
            concat!(
                "a.css:1:1: Unexpected invalid hex color [error]\n",
                "a.css:2:3: Unexpected empty block [warning]\n",
                "\n",
                "2 problems (1 error, 1 warning)\n",
            ),
        );
    }

    #[test]
    fn unix_report_is_empty_without_warnings() {
        assert_eq!(unix_report(&[entry("a.css", Vec::new())]), "");
    }

    #[test]
    fn tap_report_writes_yaml_bullets_not_a_json_object() {
        let report = tap_report(&[entry(
            "a.css",
            vec![warning(
                Some(1),
                Some(2),
                "baz",
                Severity::Error,
                "Unexpected bar",
            )],
        )]);
        assert_eq!(
            report,
            concat!(
                "TAP version 14\n",
                "1..1\n",
                "not ok 1 - a.css\n",
                "  ---\n",
                "  baz:\n",
                "    - message: \"Unexpected bar\"\n",
                "      severity: error\n",
                "      line: 1\n",
                "      column: 2\n",
                "  ...\n",
            ),
        );
    }

    #[test]
    fn tap_report_emits_end_line_and_end_column_only_when_present() {
        let mut with_end = warning(Some(2), Some(1), "baz", Severity::Error, "Unexpected bar");
        with_end.end_line = Some(3);
        with_end.end_column = Some(3);
        let report = tap_report(&[entry("a.css", vec![with_end])]);
        assert_eq!(
            report,
            concat!(
                "TAP version 14\n",
                "1..1\n",
                "not ok 1 - a.css\n",
                "  ---\n",
                "  baz:\n",
                "    - message: \"Unexpected bar\"\n",
                "      severity: error\n",
                "      line: 2\n",
                "      column: 1\n",
                "      endLine: 3\n",
                "      endColumn: 3\n",
                "  ...\n",
            ),
        );
    }

    #[test]
    fn tap_report_marks_ignored_sources_and_escapes_the_name() {
        let mut skipped = entry("octothorp/%23/file2.css#qux", Vec::new());
        skipped.errored = false;
        skipped.ignored = true;
        let report = tap_report(&[skipped]);
        assert!(
            report.contains("ok 1 - octothorp/%23/file2.css\\#qux # SKIP ignored\n"),
            "{report}",
        );
    }

    #[test]
    fn tap_report_writes_parse_errors_under_the_stylelint_type() {
        let entry = Entry {
            source: Some("a.css"),
            errored: true,
            warnings: vec![Item {
                line: Some(2),
                column: Some(1),
                text: Cow::Borrowed("Unexpected foo"),
                ..Item::default()
            }],
            parse_errors: vec![ParseError {
                line: Some(1),
                column: Some(1),
                stylelint_type: "parseError",
                text: "Cannot parse selector",
            }],
            ..Entry::default()
        };
        assert_eq!(
            tap_report(&[entry]),
            concat!(
                "TAP version 14\n",
                "1..1\n",
                "not ok 1 - a.css\n",
                "  ---\n",
                "  parseError:\n",
                "    - message: \"Cannot parse selector (parseError)\"\n",
                "      severity: error\n",
                "      line: 1\n",
                "      column: 1\n",
                "  unknown:\n",
                "    - message: \"Unexpected foo\"\n",
                "      severity: error\n",
                "      line: 2\n",
                "      column: 1\n",
                "  ...\n",
            ),
        );
    }

    #[test]
    fn string_report_shares_one_summary_and_pads_the_message_column() {
        let metadata = HashMap::new();
        let ctx = context(terminal(), &metadata);
        let report = string_report(
            &[
                entry(
                    "a.css",
                    vec![warning(
                        Some(1),
                        Some(1),
                        "bar",
                        Severity::Error,
                        "Unexpected foo",
                    )],
                ),
                entry(
                    "b.css",
                    vec![warning(
                        Some(1),
                        Some(2),
                        "baz",
                        Severity::Warning,
                        "Unexpected bar",
                    )],
                ),
            ],
            &ctx,
        );
        assert_eq!(
            report,
            concat!(
                "\na.css\n",
                "  1:1  ✖  Unexpected foo  bar\n",
                "\n",
                "b.css\n",
                "  1:2  ⚠  Unexpected bar  baz\n",
                "\n",
                "✖ 2 problems (1 error, 1 warning)\n\n",
            ),
        );
    }

    #[test]
    fn string_report_pads_shorter_messages_to_the_widest_text() {
        let metadata = HashMap::new();
        let ctx = context(terminal(), &metadata);
        let report = string_report(
            &[entry(
                "a.css",
                vec![
                    warning(
                        Some(1),
                        Some(1),
                        "parseError",
                        Severity::Error,
                        "Cannot parse selector",
                    ),
                    warning(Some(2), Some(1), "no-bar", Severity::Error, "Disallow bar"),
                ],
            )],
            &ctx,
        );
        // "Cannot parse selector" is 21 columns wide, "Disallow bar" is 12, so
        // the text cell is padded by 9 and the rule follows after a separator.
        assert!(
            report.contains("  2:1  ✖  Disallow bar           no-bar\n"),
            "{report}",
        );
    }

    #[test]
    fn string_report_prints_invalid_options_and_deprecations() {
        let metadata = HashMap::new();
        let ctx = context(terminal(), &metadata);
        let mut entry = entry("a.css", Vec::new());
        entry.errored = false;
        entry.invalid_option_warnings.push(InvalidOptionWarning {
            text: "Unexpected option for baz",
        });
        entry.deprecations.push(Deprecation {
            text: "Deprecated foo.",
            reference: Some("bar"),
        });
        assert_eq!(
            string_report(&[entry], &ctx),
            "\nInvalid Option: Unexpected option for baz\n\nDeprecation warnings:\n - Deprecated foo. See: bar\n\n\n",
        );
    }

    #[test]
    fn string_report_counts_only_strict_fixable_rules() {
        let mut metadata = HashMap::new();
        metadata.insert(
            "no-foo".to_owned(),
            RuleMetadata::new("no-foo", Fixable::Yes),
        );
        metadata.insert(
            "no-bar".to_owned(),
            RuleMetadata {
                url: None,
                deprecated: false,
                fixable: Fixable::TruthyOnly,
            },
        );
        let ctx = context(terminal(), &metadata);
        let report = string_report(
            &[entry(
                "a.css",
                vec![
                    warning(
                        Some(1),
                        Some(1),
                        "no-foo",
                        Severity::Error,
                        "Unexpected foo",
                    ),
                    warning(
                        Some(1),
                        Some(1),
                        "no-bar",
                        Severity::Warning,
                        "Unexpected bar",
                    ),
                ],
            )],
            &ctx,
        );
        assert!(
            report.ends_with("\n  1 error potentially fixable with the \"--fix\" option.\n\n"),
            "`fixable: 900` must not reach the `--fix` summary: {report}",
        );
    }

    #[test]
    fn string_report_omits_the_fixable_line_without_rule_metadata() {
        let metadata = HashMap::new();
        let ctx = context(terminal(), &metadata);
        let report = string_report(
            &[entry(
                "a.css",
                vec![warning(
                    Some(1),
                    Some(2),
                    "no-foo",
                    Severity::Error,
                    "Unexpected foo",
                )],
            )],
            &ctx,
        );
        assert!(
            report.ends_with("(1 error, 0 warnings)\n\n"),
            "no metadata means no fixable line: {report}",
        );
    }

    #[test]
    fn string_report_removes_the_rule_name_from_the_message() {
        let metadata = HashMap::new();
        let ctx = context(terminal(), &metadata);
        let report = string_report(
            &[entry(
                "a.css",
                vec![warning(
                    Some(1),
                    Some(1),
                    "rule-name",
                    Severity::Warning,
                    "Unexpected foo (rule-name)",
                )],
            )],
            &ctx,
        );
        assert!(
            report.contains("  1:1  ⚠  Unexpected foo  rule-name\n"),
            "{report}",
        );
        assert!(
            !report.contains("Unexpected foo (rule-name)"),
            "the suffix is stripped once the row is built: {report}",
        );
    }

    #[test]
    fn string_report_uses_ascii_symbols_without_unicode() {
        let metadata = HashMap::new();
        let mut plain = terminal();
        plain.unicode = false;
        let ctx = context(plain, &metadata);
        let report = string_report(
            &[entry(
                "a.css",
                vec![warning(
                    Some(1),
                    Some(1),
                    "baz",
                    Severity::Warning,
                    "Unexpected bar",
                )],
            )],
            &ctx,
        );
        assert!(
            report.contains("  1:1  ‼  Unexpected bar  baz\n"),
            "{report}"
        );
    }

    #[test]
    fn string_report_keeps_non_ascii_text_unwrapped_when_it_fits() {
        let metadata = HashMap::new();
        let ctx = context(terminal(), &metadata);
        let report = string_report(
            &[entry(
                "a.css",
                vec![warning(
                    Some(1),
                    Some(1),
                    "bar",
                    Severity::Error,
                    "简体中文こんにちは안녕하세요",
                )],
            )],
            &ctx,
        );
        assert!(
            report.contains("  1:1  ✖  简体中文こんにちは안녕하세요  bar\n"),
            "a non-TTY run never wraps: {report}",
        );
    }

    #[test]
    fn verbose_report_groups_by_severity_then_by_rule() {
        let metadata = HashMap::new();
        let ctx = context(terminal(), &metadata);
        let report = verbose_report(
            &[
                entry(
                    "a.css",
                    vec![
                        warning(Some(1), Some(1), "bar", Severity::Error, "Unexpected foo"),
                        warning(Some(2), Some(1), "bar", Severity::Error, "Unexpected foo"),
                    ],
                ),
                entry(
                    "b.css",
                    vec![warning(
                        Some(3),
                        Some(1),
                        "baz",
                        Severity::Warning,
                        "Expected cat",
                    )],
                ),
            ],
            &ctx,
        );
        assert!(report.contains("2 errors found\n  bar: 2\n"), "{report}");
        assert!(report.contains("\n1 warning found\n  baz: 1\n"), "{report}");
        assert!(report.contains("\n2 sources checked\n"), "{report}");
    }

    #[test]
    fn verbose_report_marks_ignored_sources() {
        let metadata = HashMap::new();
        let ctx = context(terminal(), &metadata);
        let mut ignored = entry("b.css", Vec::new());
        ignored.errored = false;
        ignored.ignored = true;
        let report = verbose_report(&[ignored], &ctx);
        assert!(report.contains("\n0 of 1 source checked\n"), "{report}");
        assert!(report.contains("  b.css (ignored)\n"), "{report}");
        assert!(report.contains("\n0 problems found\n"), "{report}");
    }

    #[test]
    fn verbose_report_skips_zero_fixed_counts() {
        let metadata = HashMap::new();
        let ctx = context(terminal(), &metadata);
        let report = verbose_report(
            &[Entry {
                source: Some("a.css"),
                fixed_rules: vec![
                    FixedRule {
                        rule: "block-no-empty",
                        count: 0,
                    },
                    FixedRule {
                        rule: "color-hex-length",
                        count: 1,
                    },
                ],
                ..Entry::default()
            }],
            &ctx,
        );
        assert!(
            report.contains("1 problem fixed\n  color-hex-length: 1\n"),
            "{report}",
        );
        assert!(!report.contains("block-no-empty"), "{report}");
    }

    #[test]
    fn verbose_report_annotates_truthy_fixable_rules() {
        let mut metadata = HashMap::new();
        metadata.insert(
            "no-foo".to_owned(),
            RuleMetadata {
                url: None,
                deprecated: true,
                fixable: Fixable::TruthyOnly,
            },
        );
        let ctx = context(terminal(), &metadata);
        let report = verbose_report(
            &[entry(
                "a.css",
                vec![warning(
                    Some(1),
                    Some(2),
                    "no-foo",
                    Severity::Error,
                    "Unexpected foo",
                )],
            )],
            &ctx,
        );
        assert!(
            report.contains("  no-foo: 1 (maybe fixable, deprecated)\n"),
            "{report}",
        );
    }

    #[test]
    fn verbose_report_sums_fixed_counts_across_sources() {
        let metadata = HashMap::new();
        let ctx = context(terminal(), &metadata);
        let report = verbose_report(
            &[
                Entry {
                    source: Some("a.css"),
                    fixed_rules: vec![FixedRule {
                        rule: "color-hex-length",
                        count: 2,
                    }],
                    ..Entry::default()
                },
                Entry {
                    source: Some("b.css"),
                    fixed_rules: vec![FixedRule {
                        rule: "function-name-case",
                        count: 1,
                    }],
                    ..Entry::default()
                },
            ],
            &ctx,
        );
        assert!(
            report.contains("3 problems fixed\n  color-hex-length: 2\n  function-name-case: 1\n"),
            "{report}",
        );
    }

    #[test]
    fn fixed_rules_keeps_the_first_position_and_the_last_count() {
        let entries = [
            Entry {
                source: Some("a.css"),
                fixed_rules: vec![
                    FixedRule {
                        rule: "color-hex-length",
                        count: 1,
                    },
                    FixedRule {
                        rule: "function-name-case",
                        count: 1,
                    },
                ],
                ..Entry::default()
            },
            Entry {
                source: Some("b.css"),
                fixed_rules: vec![FixedRule {
                    rule: "color-hex-length",
                    count: 5,
                }],
                ..Entry::default()
            },
        ];
        let rules = fixed_rules(&entries);
        assert_eq!(rules.len(), 2, "rules are deduplicated");
        assert_eq!(rules[0].rule, "color-hex-length", "first position wins");
        assert_eq!(rules[0].count, 5, "the last count wins");
        assert_eq!(rules[1].rule, "function-name-case");
    }

    #[test]
    fn group_by_rule_treats_an_empty_rule_as_unknown() {
        let mut anonymous = warning(None, None, "ignored", Severity::Error, "a");
        let mut named = warning(None, None, "bar", Severity::Error, "b");
        anonymous.rule = Some("");
        named.rule = None;
        let warnings = [anonymous, named];
        let groups = group_by_rule(&warnings);
        assert_eq!(groups.len(), 1, "`''` and `None` collapse into one group");
        assert_eq!(groups[0].0, "unknown");
    }

    #[test]
    fn group_by_rule_hoists_integer_like_names_as_object_entries_does() {
        let warnings = [
            warning(None, None, "b", Severity::Error, "1"),
            warning(None, None, "10", Severity::Error, "2"),
            warning(None, None, "2", Severity::Error, "3"),
            warning(None, None, "a", Severity::Error, "4"),
            warning(None, None, "02", Severity::Error, "5"),
        ];
        let names: Vec<String> = group_by_rule(&warnings)
            .into_iter()
            .map(|(name, _)| name)
            .collect();
        // Canonical indices ascend first; "02" is not canonical, so it keeps its
        // insertion slot after "a".
        assert_eq!(names, ["2", "10", "b", "a", "02"]);
    }

    #[test]
    fn array_index_accepts_only_canonical_indices() {
        assert_eq!(array_index("0"), Some(0));
        assert_eq!(array_index("42"), Some(42));
        assert_eq!(array_index("4294967294"), Some(4_294_967_294));
        assert_eq!(array_index("4294967295"), None, "2^32 - 1 is not an index");
        assert_eq!(array_index("01"), None);
        assert_eq!(array_index(""), None);
        assert_eq!(array_index("-1"), None);
        assert_eq!(array_index("1.5"), None);
    }

    #[test]
    fn preprocess_places_positionless_warnings_first() {
        let entry = entry(
            "a.css",
            vec![
                warning(Some(2), Some(1), "b", Severity::Error, "second line"),
                warning(None, None, "c", Severity::Error, "no position"),
                warning(Some(1), Some(5), "a", Severity::Error, "first line"),
            ],
        );
        let texts: Vec<String> = preprocess_warnings(&entry)
            .into_iter()
            .map(|warning| warning.text.into_owned())
            .collect();
        assert_eq!(texts, ["no position", "first line", "second line"]);
    }

    #[test]
    fn preprocess_treats_line_zero_as_positionless() {
        let entry = entry(
            "a.css",
            vec![
                warning(Some(1), Some(1), "a", Severity::Error, "first line"),
                warning(Some(0), Some(1), "b", Severity::Error, "line zero"),
            ],
        );
        let texts: Vec<String> = preprocess_warnings(&entry)
            .into_iter()
            .map(|warning| warning.text.into_owned())
            .collect();
        assert_eq!(texts, ["line zero", "first line"]);
    }

    #[test]
    fn preprocess_defaults_a_missing_severity_to_error() {
        let entry = entry(
            "a.css",
            vec![Item {
                text: Cow::Borrowed("Anonymous error"),
                ..Item::default()
            }],
        );
        let warnings = preprocess_warnings(&entry);
        assert_eq!(warnings[0].severity, Some(Severity::Error));
    }

    #[test]
    fn message_width_respects_the_terminal_and_is_never_below_one() {
        let widths = Widths {
            line: 1,
            column: 1,
            symbol: 1,
            text: 50,
            rule: 5,
        };
        let metadata = HashMap::new();
        let ctx = context(terminal(), &metadata);
        assert_eq!(message_width(&widths, &ctx), 50, "a non-TTY never wraps");

        let mut tty_ctx = context(terminal(), &metadata);
        tty_ctx.terminal.stdout_is_tty = true;
        tty_ctx.terminal.columns = 200;
        assert_eq!(
            message_width(&widths, &tty_ctx),
            50,
            "a wide terminal leaves the text alone",
        );

        // `80 > 403 + 9` is false, so the clamp applies: 80 - 112 < 1.
        let clamped = Widths {
            line: 1,
            column: 1,
            symbol: 1,
            text: 300,
            rule: 100,
        };
        tty_ctx.terminal.columns = 0;
        assert_eq!(
            message_width(&clamped, &tty_ctx),
            1,
            "the message column never shrinks below one",
        );

        // 80 - (308 - 300 + 9) = 63.
        let long = Widths {
            line: 1,
            column: 1,
            symbol: 1,
            text: 300,
            rule: 5,
        };
        assert_eq!(message_width(&long, &tty_ctx), 63);
    }

    #[test]
    fn format_message_text_collapses_control_characters_and_suffixes() {
        let item = Item {
            rule: Some("bar"),
            text: Cow::Borrowed("Unexpected\u{1}\u{1}foo (bar)."),
            ..Item::default()
        };
        assert_eq!(format_message_text(&item), "Unexpected foo");
        let dotted = Item {
            rule: Some("bar"),
            text: Cow::Borrowed("Unexpected foo."),
            ..Item::default()
        };
        assert_eq!(format_message_text(&dotted), "Unexpected foo");
    }

    #[test]
    fn js_trim_excludes_next_line_and_includes_the_byte_order_mark() {
        assert_eq!(js_trim("\u{feff}\n x \n"), "x");
        assert_eq!(js_trim("\u{85}x\u{85}"), "\u{85}x\u{85}");
    }

    #[test]
    fn log_from_falls_back_to_the_process_directory_for_an_empty_cwd() {
        let metadata = HashMap::new();
        let mut ctx = context(terminal(), &metadata);
        ctx.cwd = Path::new("");
        ctx.process_cwd = Path::new("/work");
        let style = Style { color: false };
        assert_eq!(log_from("/work/a/b.css", &ctx, &style), "a/b.css");
        assert_eq!(log_from("<input css 1>", &ctx, &style), "<input css 1>");
    }

    #[test]
    fn relative_path_strips_the_common_prefix() {
        assert_eq!(
            relative_path(
                Path::new("/work"),
                Path::new("/work/a/b.css"),
                Path::new("/work"),
            ),
            "a/b.css",
        );
        assert_eq!(
            relative_path(
                Path::new("/work/a"),
                Path::new("/work/b.css"),
                Path::new("/")
            ),
            "../b.css",
        );
    }

    #[test]
    fn relative_path_resolves_both_sides_against_the_process_cwd() {
        assert_eq!(
            relative_path(Path::new("."), Path::new("a.css"), Path::new("/work")),
            "a.css",
        );
        assert_eq!(
            relative_path(
                Path::new("/work"),
                Path::new("/work/./a.css"),
                Path::new("/")
            ),
            "a.css",
            "`.` components are resolved away",
        );
    }

    #[test]
    fn the_formatters_match_the_output_of_stylelint_for_every_case() {
        use std::collections::{BTreeMap, HashMap};

        use serde_json::Value;

        // Expected outputs rendered by Stylelint for fixed inputs.
        const FORMATTERS: &str =
            include_str!("../../../tasks/conformance/snapshots/formatters.snap");

        struct Prepared<'a> {
            entries: Vec<Entry<'a>>,
            metadata: HashMap<String, RuleMetadata>,
        }

        fn number(value: &Value, key: &str) -> usize {
            usize::try_from(value[key].as_u64().expect("a number")).expect("fits usize")
        }

        fn clip(text: &str) -> String {
            format!("{:?}", text.chars().take(400).collect::<String>())
        }

        fn prepare(case: &Value) -> Prepared<'_> {
            let mut prepared = Prepared {
                entries: Vec::new(),
                metadata: HashMap::new(),
            };
            for result in case["results"].as_array().expect("results") {
                let warnings = result["warnings"]
                    .as_array()
                    .expect("warnings")
                    .iter()
                    .map(|warning| Item {
                        line: Some(number(warning, "line")),
                        column: Some(number(warning, "column")),
                        end_line: Some(number(warning, "endLine")),
                        end_column: Some(number(warning, "endColumn")),
                        rule: Some(warning["rule"].as_str().expect("rule")),
                        severity: Severity::from_name(
                            warning["severity"].as_str().expect("severity"),
                        ),
                        text: Cow::Borrowed(warning["text"].as_str().expect("text")),
                        fix: None,
                        url: warning["url"].as_str(),
                    })
                    .collect();
                let deprecations = result["deprecations"]
                    .as_array()
                    .expect("deprecations")
                    .iter()
                    .map(|deprecation| Deprecation {
                        text: deprecation["text"].as_str().expect("text"),
                        reference: deprecation["reference"].as_str(),
                    })
                    .collect();
                let invalid_option_warnings = result["invalidOptionWarnings"]
                    .as_array()
                    .expect("invalidOptionWarnings")
                    .iter()
                    .map(|warning| InvalidOptionWarning {
                        text: warning["text"].as_str().expect("text"),
                    })
                    .collect();
                prepared.entries.push(Entry {
                    source: result["source"].as_str(),
                    errored: result["errored"].as_bool().expect("errored"),
                    warnings,
                    deprecations,
                    invalid_option_warnings,
                    ignored: result["ignored"].as_bool().unwrap_or(false),
                    autofixed: result["autofixed"].as_bool().unwrap_or(false),
                    ..Entry::default()
                });
            }
            for (name, meta) in case["ruleMetadata"].as_object().expect("ruleMetadata") {
                prepared.metadata.insert(
                    name.clone(),
                    RuleMetadata {
                        url: meta["url"].as_str().map(str::to_owned),
                        deprecated: false,
                        fixable: Fixable::No,
                    },
                );
            }
            prepared
        }

        let recorded: Value = serde_json::from_str(FORMATTERS).expect("valid formatters JSON");
        let cwd = Path::new(recorded["cwd"].as_str().expect("cwd"));
        let cases = recorded["cases"].as_array().expect("cases");
        let variants = recorded["variants"].as_array().expect("variants");
        let outputs = recorded["outputs"].as_array().expect("outputs");
        assert_eq!(outputs.len(), cases.len() * variants.len() * 6);

        let prepared: HashMap<&str, Prepared<'_>> = cases
            .iter()
            .map(|case| (case["name"].as_str().expect("case name"), prepare(case)))
            .collect();

        let mut mismatches = Vec::new();
        let mut tally: BTreeMap<&str, usize> = BTreeMap::new();
        for output in outputs {
            let case = output["case"].as_str().expect("case");
            let name = output["formatter"].as_str().expect("formatter");
            let variant = &output["variant"];
            let platform = variant["platform"].as_str().expect("platform");
            let env: HashMap<&str, &str> = variant["env"]
                .as_object()
                .expect("env")
                .iter()
                .map(|(key, value)| (key.as_str(), value.as_str().expect("env value")))
                .collect();
            let lookup = |key: &str| env.get(key).map(|value| (*value).to_owned());
            let env_present = |key: &str| env.get(key).is_some_and(|value| !value.is_empty());
            let unicode = if platform != "win32" {
                env.get("TERM").copied() != Some("linux")
            } else {
                env_present("WT_SESSION")
                    || env_present("TERMINUS_SUBLIME")
                    || env.get("ConEmuTask").copied() == Some("{cmd::Cmder}")
                    || matches!(
                        env.get("TERM_PROGRAM").copied(),
                        Some("Terminus-Sublime" | "vscode")
                    )
                    || matches!(
                        env.get("TERM").copied(),
                        Some("xterm-256color" | "alacritty")
                    )
                    || env.get("TERMINAL_EMULATOR").copied() == Some("JetBrains-JediTerm")
                    || env
                        .get("TERM")
                        .is_some_and(|term| term.starts_with("rxvt-unicode"))
            };
            let data = &prepared[case];
            let color = presentation::color_supported_with(None, false, &lookup);
            let ctx = Context {
                cwd,
                process_cwd: Path::new("/"),
                color: Some(color),
                terminal: Terminal {
                    stdout_is_tty: false,
                    columns: ASSUMED_COLUMNS,
                    hyperlinks: false,
                    unicode,
                },
                rule_metadata: &data.metadata,
            };
            let formatter = Formatter::from_name(name).expect("known formatter");
            let actual = render(formatter, &data.entries, &ctx);
            let expected = output["expected"]
                .as_str()
                .expect("the real formatter threw for this input");
            if actual != expected {
                *tally.entry(name).or_default() += 1;
                mismatches.push(format!(
                    "{case} / {name} / {platform} {}\n  expected {}\n  actual   {}",
                    variant["env"],
                    clip(expected),
                    clip(&actual),
                ));
            }
        }
        assert!(
            mismatches.is_empty(),
            "{} of {} outputs differ, by formatter {tally:?}\n{}",
            mismatches.len(),
            outputs.len(),
            mismatches
                .iter()
                .take(24)
                .cloned()
                .collect::<Vec<_>>()
                .join("\n"),
        );
    }
}
