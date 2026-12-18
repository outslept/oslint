//! Implementations of the six Stylelint-compatible report formatters.

use std::borrow::Cow;
use std::fmt::Write as _;
use std::path::{Component, Path, PathBuf};

use serde::Serialize;

use crate::format::Context;
use crate::presentation::{
    ASSUMED_COLUMNS, Ink, hyperlink, text_width, wrap_text, write_painted, write_styled,
};
use crate::result::{
    Deprecation, Fixable, FixedRule, InvalidOptionWarning, LintResult, ParseError, RuleMetadata,
    Severity, Warning,
};

const INDENT: &str = "  ";
const SEPARATOR: &str = "  ";
// The indent, the colon of `line:column` and the three separators between the
// four cells of a row.
const MARGIN_WIDTHS: usize = INDENT.len() + 1 + 3 * SEPARATOR.len();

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
pub fn json_report(entries: &[LintResult]) -> String {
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
            source: entry.source.as_deref(),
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
    deprecations: &'a [Deprecation],
    invalid_option_warnings: &'a [InvalidOptionWarning],
    parse_errors: &'a [ParseError],
    errored: bool,
    warnings: &'a [Warning],
    #[serde(skip_serializing_if = "is_false")]
    ignored: bool,
    #[serde(skip_serializing_if = "is_false")]
    autofixed: bool,
}

fn is_false(value: &bool) -> bool {
    !*value
}

/// Renders the human-readable report used by the `string` formatter.
///
/// # Panics
///
/// Panics for [`Severity::Info`], [`Severity::Success`] or
/// [`Severity::Unknown`], as Stylelint throws `Unknown severity` for them.
#[must_use]
pub fn string_report(entries: &[LintResult], ctx: &Context<'_>) -> String {
    let prepared = prepared_warnings(entries);
    string_report_prepared(entries, &prepared, ctx, ctx.style())
}

/// Renders the report used by the `verbose` formatter.
///
/// `stringFormatter` mutates the lint results while it prints them, and
/// `verboseFormatter` then reads `result.warnings` back — so parse errors and
/// defaulted severities appear in the summary. Preparing every warning once
/// gives the same order without the mutation.
///
/// # Panics
///
/// Panics for [`Severity::Info`], [`Severity::Success`] or
/// [`Severity::Unknown`], as Stylelint throws `Unknown severity` for them.
#[must_use]
pub fn verbose_report(entries: &[LintResult], ctx: &Context<'_>) -> String {
    let style = ctx.style();
    let prepared = prepared_warnings(entries);
    let mut output = string_report_prepared(entries, &prepared, ctx, style);
    if output.is_empty() {
        output.push('\n');
    }

    let sources = entries.len();
    let ignored = entries.iter().filter(|entry| entry.ignored).count();
    // `pluralize('source', results.length)` uses the total, not the checked
    // count: the original prints "0 of 1 source checked".
    style.write(Ink::Underline, &mut output, |output| {
        if ignored > 0 {
            write!(output, "{} of {sources} ", sources - ignored)
                .expect("writing to a `String` cannot fail");
        } else {
            write!(output, "{sources} ").expect("writing to a `String` cannot fail");
        }
        push_pluralized(output, "source", sources);
        output.push_str(" checked\n");
    });

    for (entry, warnings) in entries.iter().zip(&prepared) {
        let ink = if entry.errored {
            Ink::Red
        } else if warnings.is_empty() {
            if entry.ignored { Ink::Dim } else { Ink::Green }
        } else {
            Ink::Yellow
        };
        let mut source_text = file_link(entry.source.as_deref(), ctx);
        if entry.ignored {
            source_text.to_mut().push_str(" (ignored)");
        }
        style.write(ink, &mut output, |output| {
            writeln!(output, "  {source_text}").expect("writing to a `String` cannot fail");
        });
    }

    let all_warnings: Vec<&PreparedWarning> = prepared.iter().flatten().collect();
    if all_warnings.is_empty() {
        output.push_str("\n0 problems found\n");
    } else {
        for severity in [Severity::Error, Severity::Warning] {
            let problems: Vec<&PreparedWarning> = all_warnings
                .iter()
                .copied()
                .filter(|warning| warning.severity == &severity)
                .collect();
            if problems.is_empty() {
                continue;
            }
            output.push('\n');
            style.write(Ink::Underline, &mut output, |output| {
                write!(output, "{} ", problems.len()).expect("writing to a `String` cannot fail");
                push_pluralized(output, severity.as_str(), problems.len());
                output.push_str(" found\n");
            });
            for (rule, count) in rule_counts(&problems) {
                let metadata = rule.and_then(|rule| ctx.rule_metadata.get(rule));
                let displayed = rule_link(rule, metadata, ctx);
                let fixable = metadata.is_some_and(|metadata| metadata.fixable.is_truthy());
                let deprecated = metadata.is_some_and(|metadata| metadata.deprecated);
                style.write(Ink::Dim, &mut output, |output| {
                    write!(output, "  {displayed}: {count}")
                        .expect("writing to a `String` cannot fail");
                    if fixable || deprecated {
                        output.push_str(" (");
                        if fixable {
                            output.push_str("maybe fixable");
                            if deprecated {
                                output.push_str(", ");
                            }
                        }
                        if deprecated {
                            output.push_str("deprecated");
                        }
                        output.push(')');
                    }
                    output.push('\n');
                });
            }
        }
    }

    let fixed = fixed_rules(entries);
    if !fixed.is_empty() {
        let total: usize = fixed.iter().map(|fixed| fixed.count).sum();
        output.push('\n');
        style.write(Ink::Underline, &mut output, |output| {
            write!(output, "{total} ").expect("writing to a `String` cannot fail");
            push_pluralized(output, "problem", total);
            output.push_str(" fixed");
        });
        output.push('\n');
        for fixed in &fixed {
            let metadata = ctx.rule_metadata.get(fixed.rule.as_str());
            let displayed = rule_link(Some(fixed.rule.as_str()), metadata, ctx);
            style.write(Ink::Dim, &mut output, |output| {
                writeln!(output, "  {displayed}: {}", fixed.count)
                    .expect("writing to a `String` cannot fail");
            });
        }
    }
    output.push('\n');
    output
}

pub(super) fn string_report_prepared(
    entries: &[LintResult],
    prepared: &[Vec<PreparedWarning<'_>>],
    ctx: &Context<'_>,
    style: Style,
) -> String {
    let mut output = String::new();
    write_invalid_options(entries, &style, &mut output);
    write_deprecations(entries, &style, &mut output);

    let mut result_counts = SeverityCounts::default();
    let mut fixable_counts = SeverityCounts::default();
    for (entry, warnings) in entries.iter().zip(prepared) {
        formatter_block(entry.source.as_deref(), warnings, ctx, &style, &mut output);
        for warning in warnings {
            let severity = warning.severity;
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

    // Trimming removes the broken spacing the two banner formatters leave
    // behind.
    let leading = output.len() - output.trim_start_matches(is_report_whitespace).len();
    let trailing = output.trim_end_matches(is_report_whitespace).len();
    if leading >= trailing {
        return String::new();
    }
    output.truncate(trailing);
    if leading > 0 {
        output.drain(..leading);
    }
    output.insert(0, '\n');
    output.push('\n');

    let total = result_counts.error + result_counts.warning;
    if total > 0 {
        output.push('\n');
        let severity = if result_counts.error > 0 {
            Severity::Error
        } else {
            Severity::Warning
        };
        write_symbol(&mut output, &severity, ctx.terminal.unicode, &style);
        write!(output, " {total} ").expect("writing to a `String` cannot fail");
        push_pluralized(&mut output, "problem", total);
        output.push_str(" (");
        style.write(Ink::Red, &mut output, |output| {
            write!(output, "{} ", result_counts.error).expect("writing to a `String` cannot fail");
            push_pluralized(output, "error", result_counts.error);
        });
        output.push_str(", ");
        style.write(Ink::Yellow, &mut output, |output| {
            write!(output, "{} ", result_counts.warning)
                .expect("writing to a `String` cannot fail");
            push_pluralized(output, "warning", result_counts.warning);
        });
        output.push(')');
    }

    if fixable_counts.error > 0 || fixable_counts.warning > 0 {
        output.push_str("\n  ");
        if fixable_counts.error > 0 {
            write!(output, "{} ", fixable_counts.error).expect("writing to a `String` cannot fail");
            push_pluralized(&mut output, "error", fixable_counts.error);
        }
        if fixable_counts.error > 0 && fixable_counts.warning > 0 {
            output.push_str(" and ");
        }
        if fixable_counts.warning > 0 {
            write!(output, "{} ", fixable_counts.warning)
                .expect("writing to a `String` cannot fail");
            push_pluralized(&mut output, "warning", fixable_counts.warning);
        }
        output.push_str(" potentially fixable with the \"--fix\" option.");
    }

    output.push_str("\n\n");
    output
}

static DEFAULT_SEVERITY: Severity = Severity::Error;

pub(super) struct PreparedWarning<'a> {
    pub(super) line: Option<usize>,
    pub(super) column: Option<usize>,
    pub(super) end_line: Option<usize>,
    pub(super) end_column: Option<usize>,
    pub(super) rule: Option<&'a str>,
    pub(super) severity: &'a Severity,
    pub(super) text: Cow<'a, str>,
}

fn prepared_warning(warning: &Warning) -> PreparedWarning<'_> {
    let severity = warning
        .severity
        .as_ref()
        .filter(|severity| !severity.as_str().is_empty())
        .unwrap_or(&DEFAULT_SEVERITY);
    PreparedWarning {
        line: warning.line,
        column: warning.column,
        end_line: warning.end_line,
        end_column: warning.end_column,
        rule: warning.rule.as_deref(),
        severity,
        text: Cow::Borrowed(warning.text.as_str()),
    }
}

fn location_key(line: Option<usize>, column: Option<usize>) -> (bool, usize, Option<usize>) {
    let line = line.filter(|line| *line != 0);
    (line.is_some(), line.unwrap_or(0), column)
}

fn prepared_warnings(entries: &[LintResult]) -> Vec<Vec<PreparedWarning<'_>>> {
    entries.iter().map(preprocess_warnings).collect()
}

/// Folds parse errors into warnings, defaults the severity and sorts by position,
/// without cloning the warnings.
pub(super) fn preprocess_warnings(entry: &LintResult) -> Vec<PreparedWarning<'_>> {
    let mut warnings = Vec::with_capacity(entry.warnings.len() + entry.parse_errors.len());
    warnings.extend(entry.warnings.iter().map(prepared_warning));
    warnings.extend(entry.parse_errors.iter().map(|error| PreparedWarning {
        line: error.line,
        column: error.column,
        end_line: None,
        end_column: None,
        rule: Some(error.stylelint_type.as_str()),
        severity: &DEFAULT_SEVERITY,
        text: Cow::Owned(format!("{} ({})", error.text, error.stylelint_type)),
    }));
    warnings.sort_by_key(|warning| location_key(warning.line, warning.column));
    warnings
}

fn write_optional_number(output: &mut String, value: Option<usize>) {
    match value {
        Some(value) => write!(output, "{value}").expect("writing to a `String` cannot fail"),
        None => output.push_str("undefined"),
    }
}

pub(super) fn compact_report(entries: &[LintResult]) -> String {
    let mut output = String::new();
    for entry in entries {
        let source = entry.source.as_deref().unwrap_or("undefined");
        for warning in preprocess_warnings(entry) {
            output.push_str(source);
            output.push_str(": line ");
            write_optional_number(&mut output, warning.line);
            output.push_str(", col ");
            write_optional_number(&mut output, warning.column);
            output.push_str(", ");
            output.push_str(warning.severity.as_str());
            output.push_str(" - ");
            output.push_str(&warning.text);
            output.push('\n');
        }
    }
    output
}

pub(super) fn unix_report(entries: &[LintResult]) -> String {
    let mut output = String::new();
    let mut counts = SeverityCounts::default();
    for entry in entries {
        let source = entry.source.as_deref().unwrap_or("undefined");
        for warning in preprocess_warnings(entry) {
            counts.count(warning.severity);
            output.push_str(source);
            output.push(':');
            write_optional_number(&mut output, warning.line);
            output.push(':');
            write_optional_number(&mut output, warning.column);
            output.push_str(": ");
            output.push_str(&warning.text);
            output.push_str(" [");
            output.push_str(warning.severity.as_str());
            output.push_str("]\n");
        }
    }
    if output.is_empty() {
        return output;
    }
    output.push('\n');
    let total = counts.error + counts.warning;
    writeln!(
        output,
        "{total} {} ({} {}, {} {})",
        pluralized("problem", total),
        counts.error,
        pluralized("error", counts.error),
        counts.warning,
        pluralized("warning", counts.warning),
    )
    .expect("writing to a `String` cannot fail");
    output
}

pub(super) fn tap_report(entries: &[LintResult]) -> String {
    let mut output = String::from("TAP version 14\n1..");
    writeln!(output, "{}", entries.len()).expect("writing to a `String` cannot fail");
    for (index, entry) in entries.iter().enumerate() {
        let warnings = preprocess_warnings(entry);
        // An ignored file is never treated as a failure, so `errored` is false.
        let skip = if entry.ignored { " # SKIP ignored" } else { "" };
        let status = if entry.errored { "not " } else { "" };
        let source = tap_escape(entry.source.as_deref().unwrap_or("undefined"));
        writeln!(output, "{status}ok {} - {source}{skip}", index + 1,)
            .expect("writing to a `String` cannot fail");
        if !entry.errored {
            continue;
        }
        output.push_str("  ---\n");
        // `group_by_rule` reproduces the `Object.entries` order, including the
        // hoisting of integer-like rule names.
        for (rule, group) in group_by_rule(&warnings) {
            writeln!(output, "  {rule}:").expect("writing to a `String` cannot fail");
            for warning in group {
                writeln!(
                    output,
                    "    - message: {}",
                    serde_json::to_string(warning.text.as_ref())
                        .expect("a warning message is always serialisable"),
                )
                .expect("writing to a `String` cannot fail");
                writeln!(output, "      severity: {}", warning.severity.as_str())
                    .expect("writing to a `String` cannot fail");
                output.push_str("      line: ");
                write_optional_number(&mut output, warning.line);
                output.push('\n');
                output.push_str("      column: ");
                write_optional_number(&mut output, warning.column);
                output.push('\n');
                // `isNumber()` is exactly `Option::is_some` here: `0` and `NaN`
                // cannot reach an `Option<usize>`.
                if let Some(end_line) = warning.end_line {
                    writeln!(output, "      endLine: {end_line}")
                        .expect("writing to a `String` cannot fail");
                }
                if let Some(end_column) = warning.end_column {
                    writeln!(output, "      endColumn: {end_column}")
                        .expect("writing to a `String` cannot fail");
                }
            }
        }
        output.push_str("  ...\n");
    }
    output
}

/// Escapes the two characters TAP 14 reserves in a test point description.
fn tap_escape(text: &str) -> Cow<'_, str> {
    if !text.bytes().any(|byte| matches!(byte, b'\\' | b'#')) {
        return Cow::Borrowed(text);
    }
    let mut output = String::with_capacity(text.len() + 1);
    for character in text.chars() {
        if matches!(character, '\\' | '#') {
            output.push('\\');
        }
        output.push(character);
    }
    Cow::Owned(output)
}

/// The array index a property name denotes, if any.
///
/// `Object.entries` lists canonical array-index keys (`"0"`, `"7"`, up to
/// `2^32 - 2`, no leading zeros) first in ascending order, and every other key
/// after them in insertion order.
pub(super) fn array_index(name: &str) -> Option<u32> {
    let canonical = name == "0" || (!name.is_empty() && !name.starts_with('0'));
    if !canonical || !name.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    name.parse::<u32>().ok().filter(|index| *index != u32::MAX)
}

/// Groups warnings by rule in the order `Object.entries` enumerates them.
pub(super) fn group_by_rule<'a, 'b>(
    warnings: &'a [PreparedWarning<'b>],
) -> Vec<(&'b str, Vec<&'a PreparedWarning<'b>>)> {
    let mut groups: Vec<(&'b str, Vec<&'a PreparedWarning<'b>>)> = Vec::new();
    for warning in warnings {
        let rule = match warning.rule {
            Some(rule) if !rule.is_empty() => rule,
            // `rule || 'unknown'` folds both `undefined` and `''`.
            _ => "unknown",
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

struct Row<'a> {
    line: Option<usize>,
    column: Option<usize>,
    symbol: Cow<'a, str>,
    ink: Option<Ink>,
    text: Cow<'a, str>,
    rule: &'a str,
}

fn digits(value: usize) -> usize {
    let mut count = 1;
    let mut value = value;
    while value >= 10 {
        value /= 10;
        count += 1;
    }
    count
}

const SPACES: &str = "                                ";

fn push_spaces(output: &mut String, mut count: usize) {
    while count > 0 {
        let take = count.min(SPACES.len());
        output.push_str(&SPACES[..take]);
        count -= take;
    }
}

pub(super) struct Widths {
    pub(super) line: usize,
    pub(super) column: usize,
    pub(super) symbol: usize,
    pub(super) text: usize,
    pub(super) rule: usize,
}

impl Widths {
    fn of(rows: &[Row<'_>]) -> Self {
        let mut widths = Self {
            line: 1,
            column: 1,
            symbol: 1,
            text: 1,
            rule: 1,
        };
        for row in rows {
            widths.line = widths.line.max(row.line.map_or(0, digits));
            widths.column = widths.column.max(row.column.map_or(0, digits));
            widths.symbol = widths.symbol.max(text_width(&row.symbol));
            widths.text = widths.text.max(text_width(&row.text));
            widths.rule = widths.rule.max(text_width(row.rule));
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
    /// Panics for [`Severity::Info`], [`Severity::Success`] and
    /// [`Severity::Unknown`]. Stylelint never produces the first two from a rule:
    /// its severities are `error` and `warning`, and a missing severity defaults to
    /// `error`. The two extra known variants exist because the formatter symbols
    /// and colors know how to render them; an unknown value is preserved for JSON
    /// and panics here just as Stylelint throws `Unknown severity`.
    fn count(&mut self, severity: &Severity) {
        match severity {
            Severity::Error => self.error += 1,
            Severity::Warning => self.warning += 1,
            Severity::Info | Severity::Success | Severity::Unknown(_) => {
                panic!("Unknown severity: \"{severity}\"")
            }
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Style {
    pub(super) color: bool,
}

impl Style {
    fn write(&self, ink: Ink, output: &mut String, write: impl FnOnce(&mut String)) {
        write_styled(output, ink, self.color, write);
    }
}

fn push_pluralized(output: &mut String, word: &str, count: usize) {
    output.push_str(word);
    output.push_str(plural(count));
}

fn write_invalid_options(entries: &[LintResult], style: &Style, output: &mut String) {
    let mut seen: Vec<&str> = Vec::new();
    output.push('\n');
    for entry in entries {
        for warning in &entry.invalid_option_warnings {
            if seen.contains(&warning.text.as_str()) {
                continue;
            }
            seen.push(warning.text.as_str());
            style.write(Ink::Red, output, |output| {
                output.push_str("Invalid Option: ")
            });
            output.push_str(&warning.text);
            output.push('\n');
        }
    }
}

fn write_deprecations(entries: &[LintResult], style: &Style, output: &mut String) {
    if !entries.iter().any(|entry| !entry.deprecations.is_empty()) {
        return;
    }
    output.push('\n');
    style.write(Ink::Yellow, output, |output| {
        output.push_str("Deprecation warnings:");
    });
    let mut seen: Vec<&str> = Vec::new();
    for deprecation in entries.iter().flat_map(|entry| &entry.deprecations) {
        if seen.contains(&deprecation.text.as_str()) {
            continue;
        }
        seen.push(deprecation.text.as_str());
        output.push('\n');
        output.push(' ');
        style.write(Ink::Dim, output, |output| output.push('-'));
        output.push(' ');
        output.push_str(&deprecation.text);
        // `if (reference)`: an empty string is falsy in JavaScript.
        if let Some(reference) = deprecation
            .reference
            .as_deref()
            .filter(|value| !value.is_empty())
        {
            style.write(Ink::Dim, output, |output| {
                output.push_str(" See: ");
                style.write(Ink::Underline, output, |output| output.push_str(reference));
            });
        }
    }
    output.push('\n');
}

fn formatter_block(
    source: Option<&str>,
    warnings: &[PreparedWarning<'_>],
    ctx: &Context<'_>,
    style: &Style,
    output: &mut String,
) {
    if warnings.is_empty() {
        return;
    }
    output.push('\n');
    // `result.source || ''` suppresses the header for an empty source.
    if let Some(source) = source.filter(|value| !value.is_empty()) {
        output.push_str(&log_from(source, ctx, style));
        output.push('\n');
    }
    let rows: Vec<Row<'_>> = warnings
        .iter()
        .map(|warning| create_row(warning, ctx.terminal.unicode))
        .collect();
    let widths = Widths::of(&rows);
    let message_width = message_width(&widths, ctx);
    let mut first = true;
    for row in &rows {
        format_row(row, &widths, message_width, style, &mut first, output);
    }
    output.push('\n');
}

fn create_row<'w>(warning: &'w PreparedWarning<'_>, unicode: bool) -> Row<'w> {
    // `line ? line.toString() : ''`: `0` renders as an empty cell.
    let line = warning.line.filter(|value| *value != 0);
    let column = warning.column.filter(|value| *value != 0);
    let (symbol, ink) = match (
        severity_symbol(warning.severity, unicode),
        ink_for(warning.severity),
    ) {
        (Some(symbol), Some(ink)) => (Cow::Borrowed(symbol), Some(ink)),
        _ => (Cow::Borrowed(warning.severity.as_str()), None),
    };
    Row {
        line,
        column,
        symbol,
        ink,
        text: format_message_text_parts(warning.rule, warning.text.as_ref()),
        rule: warning.rule.unwrap_or(""),
    }
}

pub(super) fn message_width(widths: &Widths, ctx: &Context<'_>) -> usize {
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

fn format_row(
    row: &Row<'_>,
    widths: &Widths,
    message_width: usize,
    style: &Style,
    first: &mut bool,
    output: &mut String,
) {
    let position_width = widths.line + 1 + widths.column;
    let line_digits = row.line.map_or(0, digits);
    let column_digits = row.column.map_or(0, digits);
    let symbol_padding = widths.symbol.saturating_sub(text_width(&row.symbol));
    let symbol_left = symbol_padding / 2;
    let symbol_right = symbol_padding - symbol_left;
    for (index, text_line) in wrap_text(&row.text, message_width).into_iter().enumerate() {
        if !*first {
            output.push('\n');
        }
        *first = false;
        let line_start = output.len();
        output.push_str(INDENT);
        let is_first = index == 0;
        if is_first {
            if style.color {
                output.push_str("\u{1b}[2m");
            }
            push_spaces(output, widths.line.saturating_sub(line_digits));
            if let Some(line) = row.line {
                write!(output, "{line}").expect("writing to a `String` cannot fail");
            }
            output.push(if row.line.is_none() && row.column.is_none() {
                ' '
            } else {
                ':'
            });
            if let Some(column) = row.column {
                write!(output, "{column}").expect("writing to a `String` cannot fail");
            }
            push_spaces(output, widths.column.saturating_sub(column_digits));
            if style.color {
                output.push_str("\u{1b}[22m");
            }
        } else {
            push_spaces(output, position_width);
        }
        output.push_str(SEPARATOR);
        if is_first {
            push_spaces(output, symbol_left);
            if let Some(ink) = row.ink {
                write_painted(output, ink, &row.symbol, style.color);
            } else {
                output.push_str(&row.symbol);
            }
            push_spaces(output, symbol_right);
        } else {
            push_spaces(output, widths.symbol);
        }
        output.push_str(SEPARATOR);
        output.push_str(&text_line);
        push_spaces(output, message_width.saturating_sub(text_width(&text_line)));
        output.push_str(SEPARATOR);
        if is_first && !row.rule.is_empty() && style.color {
            write_painted(output, Ink::Dim, row.rule, true);
        } else if is_first && !row.rule.is_empty() {
            output.push_str(row.rule);
        }
        let trimmed_len = trim_report_end(&output[line_start..]).len();
        output.truncate(line_start + trimmed_len);
    }
}

#[cfg(test)]
pub(super) fn format_message_text(warning: &Warning) -> String {
    format_message_text_parts(warning.rule.as_deref(), &warning.text).into_owned()
}

fn without_rule_suffix_end(text: &str, mut end: usize, rule: &str) -> usize {
    let suffix_len = rule.len() + 3; // " (" + rule + ")"
    if end < suffix_len {
        return end;
    }
    let bytes = text.as_bytes();
    let start = end - suffix_len;
    if bytes[start] == b' '
        && bytes[start + 1] == b'('
        && bytes[end - 1] == b')'
        && &bytes[start + 2..end - 1] == rule.as_bytes()
    {
        end = start;
    }
    end
}

fn format_message_text_parts<'a>(rule: Option<&str>, source: &'a str) -> Cow<'a, str> {
    let rule = rule.unwrap_or("undefined");
    if !source.bytes().any(|byte| (1..=0x1a).contains(&byte)) {
        let mut end = source.len();
        if source.as_bytes().last() == Some(&b'.') {
            end -= 1;
        }
        end = without_rule_suffix_end(source, end, rule);
        return Cow::Borrowed(&source[..end]);
    }
    let mut text = String::with_capacity(source.len());
    let mut previous_was_control = false;
    // `replace(/[\u0001-\u001A]+/g, ' ')` collapses each run of control
    // characters into one space. Only `\u0001`–`\u001A` are matched: tab-like
    // controls above `\u001A`, `\u0000` and `\u007F` pass through unchanged.
    for character in source.chars() {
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
    let end = without_rule_suffix_end(&text, text.len(), rule);
    text.truncate(end);
    Cow::Owned(text)
}

fn severity_symbol(severity: &Severity, unicode: bool) -> Option<&'static str> {
    match (severity, unicode) {
        (Severity::Error, true) => Some("✖"),
        (Severity::Error, false) => Some("×"),
        (Severity::Warning, true) => Some("⚠"),
        (Severity::Warning, false) => Some("‼"),
        (Severity::Info, true) => Some("ℹ"),
        (Severity::Info, false) => Some("i"),
        (Severity::Success, true) => Some("✔"),
        (Severity::Success, false) => Some("√"),
        (Severity::Unknown(_), _) => None,
    }
}

fn ink_for(severity: &Severity) -> Option<Ink> {
    match severity {
        Severity::Error => Some(Ink::Red),
        Severity::Warning => Some(Ink::Yellow),
        Severity::Info => Some(Ink::Blue),
        Severity::Success => Some(Ink::Green),
        Severity::Unknown(_) => None,
    }
}

fn write_symbol(output: &mut String, severity: &Severity, unicode: bool, style: &Style) {
    match (severity_symbol(severity, unicode), ink_for(severity)) {
        (Some(symbol), Some(ink)) => write_painted(output, ink, symbol, style.color),
        _ => panic!("Unknown severity: \"{severity}\""),
    }
}

fn rule_counts<'a>(problems: &[&'a PreparedWarning<'_>]) -> Vec<(Option<&'a str>, usize)> {
    let mut counts: Vec<(Option<&'a str>, usize)> = Vec::new();
    for problem in problems {
        let rule = problem.rule;
        match counts.iter().position(|(existing, _)| *existing == rule) {
            Some(index) => counts[index].1 += 1,
            None => counts.push((rule, 1)),
        }
    }
    counts
}

fn rule_link<'a>(
    rule: Option<&'a str>,
    metadata: Option<&RuleMetadata>,
    ctx: &Context<'_>,
) -> Cow<'a, str> {
    let name = rule.unwrap_or("undefined");
    match metadata.and_then(|metadata| metadata.url.as_deref()) {
        Some(url) if !url.is_empty() => hyperlink(url, name, ctx.terminal.hyperlinks),
        _ => Cow::Borrowed(name),
    }
}

fn file_link<'a>(source: Option<&'a str>, ctx: &Context<'_>) -> Cow<'a, str> {
    match source {
        Some(source) if !source.is_empty() && !source.starts_with('<') => {
            if ctx.terminal.hyperlinks {
                let url = format!("file://{source}");
                hyperlink(&url, source, true)
            } else {
                Cow::Borrowed(source)
            }
        }
        Some(source) => Cow::Borrowed(source),
        None => Cow::Borrowed("undefined"),
    }
}

pub(super) fn log_from(source: &str, ctx: &Context<'_>, style: &Style) -> String {
    if source.starts_with('<') {
        let mut output = String::new();
        style.write(Ink::Underline, &mut output, |output| {
            output.push_str(source)
        });
        return output;
    }
    // `(returnValue && returnValue.cwd) || process.cwd()`: an empty `cwd`
    // is falsy and falls back to the process directory.
    let cwd = if ctx.cwd.as_os_str().is_empty() {
        ctx.process_cwd
    } else {
        ctx.cwd
    };
    let relative = relative_path(cwd, Path::new(source), ctx.process_cwd);
    if ctx.terminal.hyperlinks {
        let url = format!("file://{source}");
        hyperlink(&url, &relative, true).into_owned()
    } else {
        relative
    }
}

pub(super) fn fixed_rules(entries: &[LintResult]) -> Vec<FixedRule> {
    let mut rules: Vec<FixedRule> = Vec::new();
    for entry in entries {
        for fixed in &entry.fixed_rules {
            // `if (count)`: zero and undefined counts are dropped.
            if fixed.count == 0 {
                continue;
            }
            match rules.iter_mut().find(|rule| rule.rule == fixed.rule) {
                // A later entry overwrites the count and keeps the position.
                Some(existing) => existing.count = fixed.count,
                None => rules.push(fixed.clone()),
            }
        }
    }
    rules
}

/// Whitespace trimmed from report fragments: Unicode whitespace plus the byte
/// order mark, excluding next-line.
fn is_report_whitespace(character: char) -> bool {
    character == '\u{feff}' || (character.is_whitespace() && character != '\u{85}')
}

#[cfg(test)]
pub(super) fn trim_report(text: &str) -> &str {
    text.trim_matches(is_report_whitespace)
}

pub(super) fn trim_report_end(text: &str) -> &str {
    text.trim_end_matches(is_report_whitespace)
}

const fn plural(count: usize) -> &'static str {
    if count == 1 { "" } else { "s" }
}

fn pluralized(word: &str, count: usize) -> String {
    format!("{word}{}", plural(count))
}

pub(super) fn relative_path(from: &Path, to: &Path, process_cwd: &Path) -> String {
    let from = normalize(&absolutize(process_cwd, from));
    let to = normalize(&absolutize(process_cwd, to));
    let mut from_components = from.components();
    let mut to_components = to.components();
    let mut common = 0usize;
    loop {
        match (from_components.next(), to_components.next()) {
            (Some(left), Some(right)) if left == right => common += 1,
            _ => break,
        }
    }
    let from_len = from.components().count();
    let mut output = String::new();
    let mut wrote = false;
    for _ in common..from_len {
        if wrote {
            output.push('/');
        }
        output.push_str("..");
        wrote = true;
    }
    for component in to.components().skip(common) {
        if wrote {
            output.push('/');
        }
        output.push_str(&component.as_os_str().to_string_lossy());
        wrote = true;
    }
    output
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
