//! Implementations of the six Stylelint-compatible report formatters.

use std::cmp::Ordering;
use std::fmt::Write as _;
use std::path::{Component, Path, PathBuf};

use serde::Serialize;

use crate::format::Context;
use crate::presentation::{ASSUMED_COLUMNS, Ink, hyperlink, paint, text_width, wrap_text};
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
    string_report_prepared(entries, &prepared, ctx)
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
        let mut source_text = file_link(entry.source.as_deref(), ctx);
        if entry.ignored {
            source_text.push_str(" (ignored)");
        }
        output.push_str(&style.apply(ink, &format!("  {source_text}\n")));
    }

    let all_warnings: Vec<&Warning> = prepared.iter().flatten().collect();
    if all_warnings.is_empty() {
        output.push_str("\n0 problems found\n");
    } else {
        for severity in [Severity::Error, Severity::Warning] {
            let problems: Vec<&Warning> = all_warnings
                .iter()
                .copied()
                .filter(|warning| warning.severity.as_ref() == Some(&severity))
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
            let metadata = ctx.rule_metadata.get(fixed.rule.as_str());
            let displayed = rule_link(Some(fixed.rule.as_str()), metadata, ctx);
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

pub(super) fn string_report_prepared(
    entries: &[LintResult],
    prepared: &[Vec<Warning>],
    ctx: &Context<'_>,
) -> String {
    let style = ctx.style();
    let mut output = invalid_options_formatter(entries, &style);
    output.push_str(&deprecations_formatter(entries, &style));

    let mut result_counts = SeverityCounts::default();
    let mut fixable_counts = SeverityCounts::default();
    for (entry, warnings) in entries.iter().zip(prepared) {
        output.push_str(&formatter_block(
            entry.source.as_deref(),
            warnings,
            ctx,
            &style,
        ));
        for warning in warnings {
            let severity = warning.severity.as_ref().unwrap_or(&Severity::Error);
            result_counts.count(severity);
            let fixable = warning
                .rule
                .as_deref()
                .and_then(|rule| ctx.rule_metadata.get(rule))
                .map_or(Fixable::No, |metadata| metadata.fixable);
            if fixable.is_strict() {
                fixable_counts.count(severity);
            }
        }
    }

    // Trimming removes the broken spacing the two banner formatters leave
    // behind.
    let trimmed = trim_report(&output);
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
        let symbol = format_symbol(&severity, ctx.terminal.unicode, &style);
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

fn prepared_warnings(entries: &[LintResult]) -> Vec<Vec<Warning>> {
    entries.iter().map(preprocess_warnings).collect()
}

/// Folds parse errors into warnings, defaults the severity and sorts by position,
/// without mutating the input.
pub(super) fn preprocess_warnings(entry: &LintResult) -> Vec<Warning> {
    let mut warnings: Vec<Warning> = entry
        .warnings
        .iter()
        .map(|warning| {
            let mut warning = warning.clone();
            // `warning.severity || DEFAULT_SEVERITY` also turns `''` into
            // `"error"`.
            if warning
                .severity
                .as_ref()
                .is_none_or(|severity| severity.as_str().is_empty())
            {
                warning.severity = Some(Severity::Error);
            }
            warning
        })
        .collect();
    warnings.extend(entry.parse_errors.iter().map(parse_error_to_warning));
    warnings.sort_by(by_location_order);
    warnings
}

fn parse_error_to_warning(error: &ParseError) -> Warning {
    Warning {
        line: error.line,
        column: error.column,
        end_line: None,
        end_column: None,
        fix: None,
        rule: Some(error.stylelint_type.clone()),
        severity: Some(Severity::Error),
        text: format!("{} ({})", error.text, error.stylelint_type),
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
fn by_location_order(a: &Warning, b: &Warning) -> Ordering {
    fn key(item: &Warning) -> (bool, usize, Option<usize>) {
        let line = item.line.filter(|line| *line != 0);
        (line.is_some(), line.unwrap_or(0), item.column)
    }
    key(a).cmp(&key(b))
}

pub(super) fn compact_report(entries: &[LintResult]) -> String {
    let mut output = String::new();
    for entry in entries {
        let source = entry.source.as_deref().unwrap_or("undefined");
        for warning in preprocess_warnings(entry) {
            writeln!(
                output,
                "{source}: line {}, col {}, {} - {}",
                optional_number(warning.line),
                optional_number(warning.column),
                warning
                    .severity
                    .as_ref()
                    .map_or("undefined", Severity::as_str),
                warning.text,
            )
            .expect("writing to a `String` cannot fail");
        }
    }
    output
}

pub(super) fn unix_report(entries: &[LintResult]) -> String {
    let mut lines = Vec::new();
    let mut counts = SeverityCounts::default();
    for entry in entries {
        let source = entry.source.as_deref().unwrap_or("undefined");
        for warning in preprocess_warnings(entry) {
            counts.count(warning.severity.as_ref().unwrap_or(&Severity::Error));
            lines.push(format!(
                "{source}:{}:{}: {} [{}]",
                optional_number(warning.line),
                optional_number(warning.column),
                warning.text,
                warning
                    .severity
                    .as_ref()
                    .map_or("undefined", Severity::as_str),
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

pub(super) fn tap_report(entries: &[LintResult]) -> String {
    let mut lines = vec!["TAP version 14".to_owned(), format!("1..{}", entries.len())];
    for (index, entry) in entries.iter().enumerate() {
        let warnings = preprocess_warnings(entry);
        // An ignored file is never treated as a failure, so `errored` is false.
        let skip = if entry.ignored { " # SKIP ignored" } else { "" };
        let status = if entry.errored { "not " } else { "" };
        lines.push(format!(
            "{status}ok {} - {}{skip}",
            index + 1,
            tap_escape(entry.source.as_deref().unwrap_or("undefined")),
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
                    serde_json::to_string(warning.text.as_str())
                        .expect("a warning message is always serialisable"),
                ));
                lines.push(format!(
                    "      severity: {}",
                    warning
                        .severity
                        .as_ref()
                        .map_or("undefined", Severity::as_str),
                ));
                lines.push(format!("      line: {}", optional_number(warning.line)));
                lines.push(format!("      column: {}", optional_number(warning.column)));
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
pub(super) fn array_index(name: &str) -> Option<u32> {
    let canonical = name == "0" || (!name.is_empty() && !name.starts_with('0'));
    if !canonical || !name.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    name.parse::<u32>().ok().filter(|index| *index != u32::MAX)
}

/// Groups warnings by rule in the order `Object.entries` enumerates them.
pub(super) fn group_by_rule(warnings: &[Warning]) -> Vec<(String, Vec<&Warning>)> {
    let mut groups: Vec<(String, Vec<&Warning>)> = Vec::new();
    for warning in warnings {
        let rule = match warning.rule.as_deref() {
            Some(rule) if !rule.is_empty() => rule.to_owned(),
            // `rule || 'unknown'` folds both `undefined` and `''`.
            _ => "unknown".to_owned(),
        };
        match groups.iter_mut().find(|(name, _)| name == &rule) {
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

pub(super) struct Widths {
    pub(super) line: usize,
    pub(super) column: usize,
    pub(super) symbol: usize,
    pub(super) text: usize,
    pub(super) rule: usize,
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

fn invalid_options_formatter(entries: &[LintResult], style: &Style) -> String {
    let mut seen: Vec<&str> = Vec::new();
    let mut output = String::from("\n");
    for entry in entries {
        for warning in &entry.invalid_option_warnings {
            if seen.contains(&warning.text.as_str()) {
                continue;
            }
            seen.push(warning.text.as_str());
            output.push_str(&style.red("Invalid Option: "));
            output.push_str(&warning.text);
            output.push('\n');
        }
    }
    output
}

fn deprecations_formatter(entries: &[LintResult], style: &Style) -> String {
    let deprecations: Vec<&Deprecation> = entries
        .iter()
        .flat_map(|entry| &entry.deprecations)
        .collect();
    if deprecations.is_empty() {
        return String::new();
    }
    let mut seen: Vec<&str> = Vec::new();
    let mut lines = Vec::new();
    for deprecation in deprecations {
        if seen.contains(&deprecation.text.as_str()) {
            continue;
        }
        seen.push(deprecation.text.as_str());
        let mut line = format!(" {} {}", style.dim("-"), deprecation.text);
        // `if (reference)`: an empty string is falsy in JavaScript.
        if let Some(reference) = deprecation
            .reference
            .as_deref()
            .filter(|value| !value.is_empty())
        {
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
    warnings: &[Warning],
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

fn create_row(warning: &Warning, unicode: bool) -> Row {
    // `line ? line.toString() : ''`: `0` renders as an empty cell.
    let line = warning
        .line
        .filter(|value| *value != 0)
        .map_or_else(String::new, |value| value.to_string());
    let column = warning
        .column
        .filter(|value| *value != 0)
        .map_or_else(String::new, |value| value.to_string());
    let (symbol, ink) = match warning.severity.as_ref() {
        Some(severity) => match (severity_symbol(severity, unicode), ink_for(severity)) {
            (Some(symbol), Some(ink)) => (symbol.to_owned(), Some(ink)),
            _ => (severity.as_str().to_owned(), None),
        },
        None => (String::new(), None),
    };
    Row {
        line,
        column,
        symbol,
        ink,
        text: format_message_text(warning),
        rule: warning.rule.as_deref().unwrap_or("").to_owned(),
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
            trim_report_end(&line).to_owned()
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
/// `plain` supplies the width and `styled` the characters to emit, so the
/// width ignores any ANSI escapes in the styled form.
#[must_use]
fn align_center(plain: &str, styled: &str, width: usize) -> String {
    let padding = padding_width(plain, width);
    let left = padding / 2;
    format!("{}{styled}{}", " ".repeat(left), " ".repeat(padding - left))
}

pub(super) fn format_message_text(warning: &Warning) -> String {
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
    let rule = warning.rule.as_deref().unwrap_or("undefined");
    let suffix = format!(" ({rule})");
    if let Some(stripped) = text.strip_suffix(&suffix) {
        text.truncate(stripped.len());
    }
    text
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

fn format_symbol(severity: &Severity, unicode: bool, style: &Style) -> String {
    match (severity_symbol(severity, unicode), ink_for(severity)) {
        (Some(symbol), Some(ink)) => style.apply(ink, symbol),
        _ => panic!("Unknown severity: \"{severity}\""),
    }
}

fn rule_counts<'a>(problems: &[&'a Warning]) -> Vec<(Option<&'a str>, usize)> {
    let mut counts: Vec<(Option<&'a str>, usize)> = Vec::new();
    for problem in problems {
        let rule = problem.rule.as_deref();
        match counts.iter().position(|(existing, _)| *existing == rule) {
            Some(index) => counts[index].1 += 1,
            None => counts.push((rule, 1)),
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

pub(super) fn log_from(source: &str, ctx: &Context<'_>, style: &Style) -> String {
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

fn optional_number(value: Option<usize>) -> String {
    value.map_or_else(|| "undefined".to_owned(), |value| value.to_string())
}

/// Whitespace trimmed from report fragments: Unicode whitespace plus the byte
/// order mark, excluding next-line.
fn is_report_whitespace(character: char) -> bool {
    character == '\u{feff}' || (character.is_whitespace() && character != '\u{85}')
}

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
