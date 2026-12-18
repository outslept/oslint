//! Implementations of the six Stylelint-compatible report formatters.

use std::borrow::Cow;
use std::path::{Component, Path};

use serde::Serialize;

use crate::format::Context;
use crate::presentation::{
    ASSUMED_COLUMNS, Ink, for_each_wrapped_line, text_width, write_painted, write_styled,
};
use crate::result::{
    Deprecation, Fixable, InvalidOptionWarning, LintResult, ParseError, RuleMetadata, Severity,
    Warning,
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
    let mut output = Vec::with_capacity(json_capacity(entries));
    serde_json::to_writer(&mut output, &JsonResults(entries))
        .expect("a lint report is always serialisable");
    String::from_utf8(output).expect("a lint report is always valid UTF-8")
}

struct JsonResults<'a>(&'a [LintResult]);

impl Serialize for JsonResults<'_> {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        use serde::ser::SerializeSeq;

        let mut sequence = serializer.serialize_seq(Some(self.0.len()))?;
        for entry in self.0 {
            sequence.serialize_element(&JsonResult {
                source: entry.source.as_deref(),
                deprecations: &entry.deprecations,
                invalid_option_warnings: &entry.invalid_option_warnings,
                parse_errors: &entry.parse_errors,
                errored: entry.errored,
                warnings: &entry.warnings,
                ignored: entry.ignored,
                autofixed: entry.autofixed,
            })?;
        }
        sequence.end()
    }
}

fn json_capacity(entries: &[LintResult]) -> usize {
    let mut capacity = 2;
    for entry in entries {
        capacity += 128;
        if let Some(source) = &entry.source {
            capacity += source.len() + 12;
        }
        for deprecation in &entry.deprecations {
            capacity += deprecation.text.len() + 32;
            if let Some(reference) = &deprecation.reference {
                capacity += reference.len();
            }
        }
        for warning in &entry.invalid_option_warnings {
            capacity += warning.text.len() + 12;
        }
        for error in &entry.parse_errors {
            capacity += error.stylelint_type.len() + error.text.len() + 62;
        }
        for warning in &entry.warnings {
            capacity += warning.text.len() + 104;
            if let Some(rule) = &warning.rule {
                capacity += rule.len();
            }
            if let Some(url) = &warning.url {
                capacity += url.len();
            }
            if let Some(severity) = &warning.severity {
                capacity += severity.as_str().len();
            }
            if let Some(fix) = &warning.fix {
                capacity += fix.text.len() + 24;
            }
        }
        if entry.ignored {
            capacity += 10;
        }
        if entry.autofixed {
            capacity += 12;
        }
    }
    capacity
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
    let prepared = collect_prepared_warnings(entries);
    let style = ctx.style();
    string_report_prepared(entries, &prepared, ctx, style, 0)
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
    let prepared = collect_prepared_warnings(entries);
    let extra_capacity = entries.len() * 96 + 512;
    let mut output = string_report_prepared(entries, &prepared, ctx, style, extra_capacity);
    if output.is_empty() {
        output.push('\n');
    }

    let sources = entries.len();
    let ignored = entries.iter().filter(|entry| entry.ignored).count();
    // `pluralize('source', results.length)` uses the total, not the checked
    // count: the original prints "0 of 1 source checked".
    style.write(Ink::Underline, &mut output, |output| {
        if ignored > 0 {
            push_usize(output, sources - ignored);
            output.push_str(" of ");
            push_usize(output, sources);
            output.push(' ');
        } else {
            push_usize(output, sources);
            output.push(' ');
        }
        push_pluralized(output, "source", sources);
        output.push_str(" checked\n");
    });

    for (index, entry) in entries.iter().enumerate() {
        let warnings = &prepared.warnings[prepared.ranges[index].clone()];
        let ink = if entry.errored {
            Ink::Red
        } else if warnings.is_empty() {
            if entry.ignored { Ink::Dim } else { Ink::Green }
        } else {
            Ink::Yellow
        };
        style.write(ink, &mut output, |output| {
            output.push_str("  ");
            write_source(output, entry.source.as_deref(), ctx);
            if entry.ignored {
                output.push_str(" (ignored)");
            }
            output.push('\n');
        });
    }

    let has_warnings = !prepared.warnings.is_empty();
    if !has_warnings {
        output.push_str("\n0 problems found\n");
    } else {
        let mut rule_counts: Vec<(Option<&str>, usize)> =
            Vec::with_capacity(prepared.warnings.len().min(16));
        for severity in [Severity::Error, Severity::Warning] {
            rule_counts.clear();
            let mut problem_count = 0usize;
            for warning in &prepared.warnings {
                if warning.severity != &severity {
                    continue;
                }
                problem_count += 1;
                match rule_counts
                    .iter_mut()
                    .find(|(existing, _)| *existing == warning.rule)
                {
                    Some((_, count)) => *count += 1,
                    None => rule_counts.push((warning.rule, 1)),
                }
            }
            if problem_count == 0 {
                continue;
            }
            output.push('\n');
            style.write(Ink::Underline, &mut output, |output| {
                push_usize(output, problem_count);
                output.push(' ');
                push_pluralized(output, severity.as_str(), problem_count);
                output.push_str(" found\n");
            });
            for &(rule, count) in &rule_counts {
                let metadata = rule.and_then(|rule| ctx.rule_metadata.get(rule));
                let fixable = metadata.is_some_and(|metadata| metadata.fixable.is_truthy());
                let deprecated = metadata.is_some_and(|metadata| metadata.deprecated);
                style.write(Ink::Dim, &mut output, |output| {
                    output.push_str("  ");
                    write_rule_link(output, rule, metadata, ctx);
                    output.push_str(": ");
                    push_usize(output, count);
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
        let total: usize = fixed.iter().map(|(_, count)| *count).sum();
        output.push('\n');
        style.write(Ink::Underline, &mut output, |output| {
            push_usize(output, total);
            output.push(' ');
            push_pluralized(output, "problem", total);
            output.push_str(" fixed");
        });
        output.push('\n');
        for &(rule, count) in &fixed {
            let metadata = ctx.rule_metadata.get(rule);
            style.write(Ink::Dim, &mut output, |output| {
                output.push_str("  ");
                write_rule_link(output, Some(rule), metadata, ctx);
                output.push_str(": ");
                push_usize(output, count);
                output.push('\n');
            });
        }
    }
    output.push('\n');
    output
}

fn string_report_prepared<'p>(
    entries: &[LintResult],
    prepared: &'p PreparedEntries<'_>,
    ctx: &Context<'_>,
    style: Style,
    extra_capacity: usize,
) -> String {
    let mut output = String::with_capacity(string_capacity(entries, prepared, extra_capacity));
    write_invalid_options(entries, &style, &mut output);
    write_deprecations(entries, &style, &mut output);

    let mut rows: Vec<Row<'p>> = Vec::with_capacity(
        prepared
            .ranges
            .iter()
            .map(|range| range.len())
            .max()
            .unwrap_or(0),
    );
    let mut wrap_line = if ctx.terminal.stdout_is_tty {
        String::with_capacity(
            prepared
                .warnings
                .iter()
                .map(|warning| warning.text.len())
                .max()
                .unwrap_or(0),
        )
    } else {
        String::new()
    };
    let mut result_counts = SeverityCounts::default();
    let mut fixable_counts = SeverityCounts::default();
    for (index, entry) in entries.iter().enumerate() {
        let warnings = &prepared.warnings[prepared.ranges[index].clone()];
        formatter_block(
            entry.source.as_deref(),
            warnings,
            ctx,
            &style,
            &mut output,
            &mut rows,
            &mut wrap_line,
        );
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
    // behind. The report always begins with the newline emitted by
    // `write_invalid_options`, so keep it in place instead of draining and
    // re-inserting it.
    let leading = output.len() - output.trim_start_matches(is_report_whitespace).len();
    let trailing = output.trim_end_matches(is_report_whitespace).len();
    if leading >= trailing {
        return String::new();
    }
    output.truncate(trailing);
    if leading > 1 {
        output.drain(1..leading);
    }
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
        output.push(' ');
        push_usize(&mut output, total);
        output.push(' ');
        push_pluralized(&mut output, "problem", total);
        output.push_str(" (");
        style.write(Ink::Red, &mut output, |output| {
            push_usize(output, result_counts.error);
            output.push(' ');
            push_pluralized(output, "error", result_counts.error);
        });
        output.push_str(", ");
        style.write(Ink::Yellow, &mut output, |output| {
            push_usize(output, result_counts.warning);
            output.push(' ');
            push_pluralized(output, "warning", result_counts.warning);
        });
        output.push(')');
    }

    if fixable_counts.error > 0 || fixable_counts.warning > 0 {
        output.push_str("\n  ");
        if fixable_counts.error > 0 {
            push_usize(&mut output, fixable_counts.error);
            output.push(' ');
            push_pluralized(&mut output, "error", fixable_counts.error);
        }
        if fixable_counts.error > 0 && fixable_counts.warning > 0 {
            output.push_str(" and ");
        }
        if fixable_counts.warning > 0 {
            push_usize(&mut output, fixable_counts.warning);
            output.push(' ');
            push_pluralized(&mut output, "warning", fixable_counts.warning);
        }
        output.push_str(" potentially fixable with the \"--fix\" option.");
    }

    output.push_str("\n\n");
    output
}

fn string_capacity(entries: &[LintResult], prepared: &PreparedEntries<'_>, extra: usize) -> usize {
    let mut capacity = 64 + extra;
    for (index, entry) in entries.iter().enumerate() {
        let warnings = &prepared.warnings[prepared.ranges[index].clone()];
        if warnings.is_empty() {
            continue;
        }
        capacity += 8;
        if let Some(source) = entry.source.as_deref().filter(|source| !source.is_empty()) {
            capacity += source.len() + 24;
        }
        for warning in warnings {
            capacity += warning.text.len() + warning.rule.map_or(0, str::len) + 96;
        }
    }
    capacity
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

struct PreparedEntries<'a> {
    warnings: Vec<PreparedWarning<'a>>,
    ranges: Vec<std::ops::Range<usize>>,
}

fn collect_prepared_warnings<'a>(entries: &'a [LintResult]) -> PreparedEntries<'a> {
    let warning_count = entries
        .iter()
        .map(|entry| entry.warnings.len() + entry.parse_errors.len())
        .sum();
    let mut warnings = Vec::with_capacity(warning_count);
    let mut ranges = Vec::with_capacity(entries.len());
    for entry in entries {
        let start = warnings.len();
        append_preprocessed(entry, &mut warnings);
        ranges.push(start..warnings.len());
    }
    PreparedEntries { warnings, ranges }
}

fn parse_error_text(error: &ParseError) -> String {
    let mut text = String::with_capacity(error.text.len() + error.stylelint_type.len() + 3);
    text.push_str(&error.text);
    text.push_str(" (");
    text.push_str(&error.stylelint_type);
    text.push(')');
    text
}

/// Folds parse errors into warnings, defaults the severity and sorts the newly
/// appended range by position, without cloning the warnings.
fn append_preprocessed<'a>(entry: &'a LintResult, warnings: &mut Vec<PreparedWarning<'a>>) {
    let start = warnings.len();
    warnings.extend(entry.warnings.iter().map(prepared_warning));
    warnings.extend(entry.parse_errors.iter().map(|error| PreparedWarning {
        line: error.line,
        column: error.column,
        end_line: None,
        end_column: None,
        rule: Some(error.stylelint_type.as_str()),
        severity: &DEFAULT_SEVERITY,
        text: Cow::Owned(parse_error_text(error)),
    }));
    warnings[start..].sort_by_key(|warning| location_key(warning.line, warning.column));
}

/// Folds parse errors into warnings, defaults the severity and sorts by position,
/// without cloning the warnings.
#[cfg(test)]
pub(super) fn preprocess_warnings(entry: &LintResult) -> Vec<PreparedWarning<'_>> {
    let mut warnings = Vec::new();
    append_preprocessed(entry, &mut warnings);
    warnings
}

fn push_usize(output: &mut String, mut value: usize) {
    if value == 0 {
        output.push('0');
        return;
    }
    let mut digits = [0u8; 20];
    let mut start = digits.len();
    while value > 0 {
        start -= 1;
        digits[start] = b'0' + (value % 10) as u8;
        value /= 10;
    }
    for &digit in &digits[start..] {
        output.push(char::from(digit));
    }
}

fn write_optional_number(output: &mut String, value: Option<usize>) {
    match value {
        Some(value) => push_usize(output, value),
        None => output.push_str("undefined"),
    }
}

fn optional_number_len(value: Option<usize>) -> usize {
    match value {
        Some(value) => digits(value),
        None => "undefined".len(),
    }
}

fn max_entry_warnings(entries: &[LintResult]) -> usize {
    entries
        .iter()
        .map(|entry| entry.warnings.len() + entry.parse_errors.len())
        .max()
        .unwrap_or(0)
}

fn entry_capacity(entries: &[LintResult], fixed: usize) -> usize {
    let mut capacity = 0usize;
    for entry in entries {
        let source_len = entry.source.as_deref().unwrap_or("undefined").len();
        for warning in &entry.warnings {
            let severity = warning
                .severity
                .as_ref()
                .filter(|severity| !severity.as_str().is_empty())
                .unwrap_or(&DEFAULT_SEVERITY);
            capacity += source_len
                + fixed
                + optional_number_len(warning.line)
                + optional_number_len(warning.column)
                + severity.as_str().len()
                + warning.text.len();
        }
        for error in &entry.parse_errors {
            capacity += source_len
                + fixed
                + optional_number_len(error.line)
                + optional_number_len(error.column)
                + "error".len()
                + error.text.len()
                + error.stylelint_type.len()
                + 3;
        }
    }
    capacity
}

pub(super) fn compact_report(entries: &[LintResult]) -> String {
    let mut output = String::with_capacity(entry_capacity(entries, 19));
    let mut prepared = Vec::with_capacity(max_entry_warnings(entries));
    for entry in entries {
        let source = entry.source.as_deref().unwrap_or("undefined");
        prepared.clear();
        append_preprocessed(entry, &mut prepared);
        for warning in &prepared {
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
    let capacity = entry_capacity(entries, 8);
    let mut output = String::with_capacity(if capacity == 0 { 0 } else { capacity + 64 });
    let mut counts = SeverityCounts::default();
    let mut prepared = Vec::with_capacity(max_entry_warnings(entries));
    for entry in entries {
        let source = entry.source.as_deref().unwrap_or("undefined");
        prepared.clear();
        append_preprocessed(entry, &mut prepared);
        for warning in &prepared {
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
    push_usize(&mut output, total);
    output.push(' ');
    push_pluralized(&mut output, "problem", total);
    output.push_str(" (");
    push_usize(&mut output, counts.error);
    output.push(' ');
    push_pluralized(&mut output, "error", counts.error);
    output.push_str(", ");
    push_usize(&mut output, counts.warning);
    output.push(' ');
    push_pluralized(&mut output, "warning", counts.warning);
    output.push_str(")\n");
    output
}

pub(super) fn tap_report(entries: &[LintResult]) -> String {
    let mut output = String::with_capacity(tap_capacity(entries));
    let max_warnings = max_entry_warnings(entries);
    let mut scratch = TapScratch::with_capacity(max_warnings);
    let mut prepared = Vec::with_capacity(max_warnings);
    output.push_str("TAP version 14\n1..");
    push_usize(&mut output, entries.len());
    output.push('\n');
    for (index, entry) in entries.iter().enumerate() {
        // An ignored file is never treated as a failure, so `errored` is false.
        let skip = if entry.ignored { " # SKIP ignored" } else { "" };
        let status = if entry.errored { "not " } else { "" };
        let source = tap_escape(entry.source.as_deref().unwrap_or("undefined"));
        output.push_str(status);
        output.push_str("ok ");
        push_usize(&mut output, index + 1);
        output.push_str(" - ");
        output.push_str(&source);
        output.push_str(skip);
        output.push('\n');
        if !entry.errored {
            continue;
        }
        prepared.clear();
        append_preprocessed(entry, &mut prepared);
        output.push_str("  ---\n");
        write_tap_warnings(&mut output, &prepared, &mut scratch);
        output.push_str("  ...\n");
    }
    output
}

fn tap_rule<'a>(warning: &PreparedWarning<'a>) -> &'a str {
    match warning.rule {
        Some(rule) if !rule.is_empty() => rule,
        _ => "unknown",
    }
}

struct TapScratch {
    /// Index of the first warning of each rule group, in insertion order.
    names: Vec<usize>,
    counts: Vec<usize>,
    /// Insertion indices of the groups in `Object.entries` order.
    order: Vec<usize>,
    starts: Vec<usize>,
    filled: Vec<usize>,
    sorted: Vec<usize>,
}

impl TapScratch {
    fn with_capacity(capacity: usize) -> Self {
        Self {
            names: Vec::with_capacity(capacity),
            counts: Vec::with_capacity(capacity),
            order: Vec::with_capacity(capacity),
            starts: Vec::with_capacity(capacity),
            filled: Vec::with_capacity(capacity),
            sorted: Vec::with_capacity(capacity),
        }
    }
}

fn write_tap_warnings(
    output: &mut String,
    warnings: &[PreparedWarning<'_>],
    scratch: &mut TapScratch,
) {
    if warnings.is_empty() {
        return;
    }
    scratch.names.clear();
    scratch.counts.clear();
    for (warning_index, warning) in warnings.iter().enumerate() {
        let rule = tap_rule(warning);
        let group_index = scratch
            .names
            .iter()
            .position(|&first| tap_rule(&warnings[first]) == rule);
        match group_index {
            Some(group_index) => scratch.counts[group_index] += 1,
            None => {
                scratch.names.push(warning_index);
                scratch.counts.push(1);
            }
        }
    }
    let group_count = scratch.names.len();
    scratch.order.clear();
    scratch.order.extend(0..group_count);
    {
        let names = &scratch.names;
        scratch.order.sort_by_key(|&group_index| {
            array_index(tap_rule(&warnings[names[group_index]]))
                .map_or((1_u8, 0_u32), |index| (0, index))
        });
    }
    scratch.starts.resize(group_count, 0);
    scratch.filled.resize(group_count, 0);
    let mut offset = 0usize;
    for &group_index in &scratch.order {
        scratch.starts[group_index] = offset;
        scratch.filled[group_index] = 0;
        offset += scratch.counts[group_index];
    }
    scratch.sorted.clear();
    scratch.sorted.resize(warnings.len(), 0);
    for (warning_index, warning) in warnings.iter().enumerate() {
        let rule = tap_rule(warning);
        let group_index = scratch
            .names
            .iter()
            .position(|&first| tap_rule(&warnings[first]) == rule)
            .expect("every warning has a group");
        let position = scratch.starts[group_index] + scratch.filled[group_index];
        scratch.sorted[position] = warning_index;
        scratch.filled[group_index] += 1;
    }
    for &group_index in &scratch.order {
        let rule = tap_rule(&warnings[scratch.names[group_index]]);
        output.push_str("  ");
        output.push_str(rule);
        output.push_str(":\n");
        let start = scratch.starts[group_index];
        let end = start + scratch.counts[group_index];
        for &warning_index in &scratch.sorted[start..end] {
            let warning = &warnings[warning_index];
            output.push_str("    - message: ");
            write_json_string(output, warning.text.as_ref());
            output.push('\n');
            output.push_str("      severity: ");
            output.push_str(warning.severity.as_str());
            output.push('\n');
            output.push_str("      line: ");
            write_optional_number(output, warning.line);
            output.push('\n');
            output.push_str("      column: ");
            write_optional_number(output, warning.column);
            output.push('\n');
            // `isNumber()` is exactly `Option::is_some` here: `0` and `NaN`
            // cannot reach an `Option<usize>`.
            if let Some(end_line) = warning.end_line {
                output.push_str("      endLine: ");
                push_usize(output, end_line);
                output.push('\n');
            }
            if let Some(end_column) = warning.end_column {
                output.push_str("      endColumn: ");
                push_usize(output, end_column);
                output.push('\n');
            }
        }
    }
}

fn tap_capacity(entries: &[LintResult]) -> usize {
    let mut capacity = 32 + digits(entries.len()) + 4;
    for (index, entry) in entries.iter().enumerate() {
        let source = entry.source.as_deref().unwrap_or("undefined");
        capacity += source.len() + digits(index + 1) + 40;
        if entry.ignored {
            capacity += 16;
        }
        if !entry.errored {
            continue;
        }
        capacity += 12;
        for warning in &entry.warnings {
            let rule = warning
                .rule
                .as_deref()
                .filter(|rule| !rule.is_empty())
                .unwrap_or("unknown");
            let severity = warning
                .severity
                .as_ref()
                .filter(|severity| !severity.as_str().is_empty())
                .unwrap_or(&DEFAULT_SEVERITY);
            capacity += rule.len()
                + severity.as_str().len()
                + warning.text.len()
                + optional_number_len(warning.line)
                + optional_number_len(warning.column)
                + 74;
            if let Some(end_line) = warning.end_line {
                capacity += digits(end_line) + 16;
            }
            if let Some(end_column) = warning.end_column {
                capacity += digits(end_column) + 18;
            }
        }
        for error in &entry.parse_errors {
            capacity += error.stylelint_type.len()
                + "error".len()
                + error.text.len()
                + error.stylelint_type.len()
                + optional_number_len(error.line)
                + optional_number_len(error.column)
                + 77;
        }
    }
    capacity
}

/// Writes `text` as a JSON string exactly as `serde_json::to_string` does:
/// only quotes, backslashes and C0 controls are escaped, with lowercase hex
/// digits for the generic control escape.
fn write_json_string(output: &mut String, text: &str) {
    let bytes = text.as_bytes();
    if !bytes
        .iter()
        .any(|byte| *byte < 0x20 || matches!(*byte, b'"' | b'\\'))
    {
        output.push('"');
        output.push_str(text);
        output.push('"');
        return;
    }
    const HEX: &[u8; 16] = b"0123456789abcdef";
    output.push('"');
    let mut run_start = 0usize;
    for (index, &byte) in bytes.iter().enumerate() {
        let escape = match byte {
            b'"' => Some("\\\""),
            b'\\' => Some("\\\\"),
            0x08 => Some("\\b"),
            0x09 => Some("\\t"),
            0x0a => Some("\\n"),
            0x0c => Some("\\f"),
            0x0d => Some("\\r"),
            0x00..=0x1f => None,
            _ => continue,
        };
        if run_start < index {
            output.push_str(&text[run_start..index]);
        }
        run_start = index + 1;
        if let Some(escape) = escape {
            output.push_str(escape);
        } else {
            output.push_str("\\u00");
            output.push(char::from(HEX[(byte >> 4) as usize]));
            output.push(char::from(HEX[(byte & 0x0f) as usize]));
        }
    }
    if run_start < bytes.len() {
        output.push_str(&text[run_start..]);
    }
    output.push('"');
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
#[cfg(test)]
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
    symbol_width: usize,
    ink: Option<Ink>,
    text: Cow<'a, str>,
    text_width: usize,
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
            widths.symbol = widths.symbol.max(row.symbol_width);
            widths.text = widths.text.max(row.text_width);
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

fn formatter_block<'p>(
    source: Option<&str>,
    warnings: &'p [PreparedWarning<'_>],
    ctx: &Context<'_>,
    style: &Style,
    output: &mut String,
    rows: &mut Vec<Row<'p>>,
    wrap_line: &mut String,
) {
    if warnings.is_empty() {
        return;
    }
    output.push('\n');
    // `result.source || ''` suppresses the header for an empty source.
    if let Some(source) = source.filter(|value| !value.is_empty()) {
        write_log_from(output, source, ctx, style);
        output.push('\n');
    }
    rows.clear();
    rows.extend(
        warnings
            .iter()
            .map(|warning| create_row(warning, ctx.terminal.unicode)),
    );
    let widths = Widths::of(rows);
    let message_width = message_width(&widths, ctx);
    let mut first = true;
    for row in rows.iter() {
        format_row(
            row,
            &widths,
            message_width,
            style,
            &mut first,
            output,
            wrap_line,
        );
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
    let symbol_width = text_width(&symbol);
    let text = format_message_text_parts(warning.rule, warning.text.as_ref());
    let text_width = text_width(&text);
    Row {
        line,
        column,
        symbol,
        symbol_width,
        ink,
        text,
        text_width,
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
    wrap_line: &mut String,
) {
    let position_width = widths.line + 1 + widths.column;
    let line_digits = row.line.map_or(0, digits);
    let column_digits = row.column.map_or(0, digits);
    let symbol_padding = widths.symbol.saturating_sub(row.symbol_width);
    let symbol_left = symbol_padding / 2;
    let symbol_right = symbol_padding - symbol_left;
    for_each_wrapped_line(
        &row.text,
        message_width,
        row.text_width,
        wrap_line,
        |index, text_line, text_line_width| {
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
                    push_usize(output, line);
                }
                output.push(if row.line.is_none() && row.column.is_none() {
                    ' '
                } else {
                    ':'
                });
                if let Some(column) = row.column {
                    push_usize(output, column);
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
            output.push_str(text_line);
            push_spaces(output, message_width.saturating_sub(text_line_width));
            output.push_str(SEPARATOR);
            if is_first && !row.rule.is_empty() && style.color {
                write_painted(output, Ink::Dim, row.rule, true);
            } else if is_first && !row.rule.is_empty() {
                output.push_str(row.rule);
            }
            let trimmed_len = trim_report_end(&output[line_start..]).len();
            output.truncate(line_start + trimmed_len);
        },
    );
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

fn write_rule_link(
    output: &mut String,
    rule: Option<&str>,
    metadata: Option<&RuleMetadata>,
    ctx: &Context<'_>,
) {
    let name = rule.unwrap_or("undefined");
    match metadata.and_then(|metadata| metadata.url.as_deref()) {
        Some(url) if !url.is_empty() && ctx.terminal.hyperlinks => {
            output.push_str("\u{1b}]8;;");
            output.push_str(url);
            output.push('\u{7}');
            output.push_str(name);
            output.push_str("\u{1b}]8;;\u{7}");
        }
        _ => output.push_str(name),
    }
}

fn write_source(output: &mut String, source: Option<&str>, ctx: &Context<'_>) {
    match source {
        Some(source) if !source.is_empty() && !source.starts_with('<') => {
            if ctx.terminal.hyperlinks {
                output.push_str("\u{1b}]8;;file://");
                output.push_str(source);
                output.push('\u{7}');
                output.push_str(source);
                output.push_str("\u{1b}]8;;\u{7}");
            } else {
                output.push_str(source);
            }
        }
        Some(source) => output.push_str(source),
        None => output.push_str("undefined"),
    }
}

fn write_log_from(output: &mut String, source: &str, ctx: &Context<'_>, style: &Style) {
    if source.starts_with('<') {
        style.write(Ink::Underline, output, |output| output.push_str(source));
        return;
    }
    // `(returnValue && returnValue.cwd) || process.cwd()`: an empty `cwd`
    // is falsy and falls back to the process directory.
    let cwd = if ctx.cwd.as_os_str().is_empty() {
        ctx.process_cwd
    } else {
        ctx.cwd
    };
    if ctx.terminal.hyperlinks {
        output.push_str("\u{1b}]8;;file://");
        output.push_str(source);
        output.push('\u{7}');
        write_relative_path(output, cwd, Path::new(source), ctx.process_cwd);
        output.push_str("\u{1b}]8;;\u{7}");
    } else {
        write_relative_path(output, cwd, Path::new(source), ctx.process_cwd);
    }
}

#[cfg(test)]
pub(super) fn log_from(source: &str, ctx: &Context<'_>, style: &Style) -> String {
    let mut output = String::new();
    write_log_from(&mut output, source, ctx, style);
    output
}

pub(super) fn fixed_rules<'a>(entries: &'a [LintResult]) -> Vec<(&'a str, usize)> {
    let capacity = entries
        .iter()
        .map(|entry| entry.fixed_rules.len())
        .sum::<usize>();
    let mut rules: Vec<(&'a str, usize)> = Vec::with_capacity(capacity);
    for entry in entries {
        for fixed in &entry.fixed_rules {
            // `if (count)`: zero and undefined counts are dropped.
            if fixed.count == 0 {
                continue;
            }
            match rules.iter_mut().find(|rule| rule.0 == fixed.rule.as_str()) {
                // A later entry overwrites the count and keeps the position.
                Some(existing) => existing.1 = fixed.count,
                None => rules.push((fixed.rule.as_str(), fixed.count)),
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

/// An absolute component stream equivalent to
/// `process_cwd.join(path)` followed by `Path::components`, without building
/// the joined `PathBuf`.
struct AbsComponents<'a> {
    process: Option<std::path::Components<'a>>,
    prefix: Option<Component<'a>>,
    path: std::path::Components<'a>,
}

impl<'a> AbsComponents<'a> {
    fn new(process_cwd: &'a Path, path: &'a Path) -> Self {
        let first = path.components().next();
        match first {
            Some(Component::Prefix(_)) => Self {
                process: None,
                prefix: None,
                path: path.components(),
            },
            Some(Component::RootDir) => {
                let prefix = process_cwd
                    .components()
                    .next()
                    .filter(|component| matches!(component, Component::Prefix(_)));
                Self {
                    process: None,
                    prefix,
                    path: path.components(),
                }
            }
            _ => Self {
                process: Some(process_cwd.components()),
                prefix: None,
                path: path.components(),
            },
        }
    }
}

impl<'a> Iterator for AbsComponents<'a> {
    type Item = Component<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        if let Some(process) = &mut self.process
            && let Some(component) = process.next()
        {
            return Some(component);
        }
        if let Some(prefix) = self.prefix.take() {
            return Some(prefix);
        }
        self.path.next()
    }
}

#[cfg(test)]
pub(super) fn relative_path(from: &Path, to: &Path, process_cwd: &Path) -> String {
    let mut output = String::new();
    write_relative_path(&mut output, from, to, process_cwd);
    output
}

fn write_relative_path(output: &mut String, from: &Path, to: &Path, process_cwd: &Path) {
    let has_dots = |path: &Path| {
        AbsComponents::new(process_cwd, path)
            .any(|component| matches!(component, Component::CurDir | Component::ParentDir))
    };
    if !has_dots(from) && !has_dots(to) {
        write_relative_components(
            output,
            AbsComponents::new(process_cwd, from),
            AbsComponents::new(process_cwd, to),
        );
        return;
    }
    let from_components = normalized_components(process_cwd, from);
    let to_components = normalized_components(process_cwd, to);
    write_relative_components(
        output,
        from_components.into_iter(),
        to_components.into_iter(),
    );
}

/// Resolves `.` and `..` lexically, as `path.resolve` does, into the final
/// component sequence.
fn normalized_components<'a>(process_cwd: &'a Path, path: &'a Path) -> Vec<Component<'a>> {
    let mut stack = Vec::new();
    for component in AbsComponents::new(process_cwd, path) {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if matches!(stack.last(), Some(Component::Normal(_))) {
                    stack.pop();
                }
            }
            other => stack.push(other),
        }
    }
    stack
}

fn write_relative_components<'a>(
    output: &mut String,
    mut from: impl Iterator<Item = Component<'a>>,
    mut to: impl Iterator<Item = Component<'a>>,
) {
    let mut common = 0usize;
    let mut from_len = 0usize;
    let mut right_pending = None;
    loop {
        match (from.next(), to.next()) {
            (Some(left), Some(right)) => {
                from_len += 1;
                if left == right {
                    common += 1;
                } else {
                    right_pending = Some(right);
                    break;
                }
            }
            (Some(_), None) => {
                from_len += 1;
                break;
            }
            (None, Some(right)) => {
                right_pending = Some(right);
                break;
            }
            (None, None) => break,
        }
    }
    for _ in from {
        from_len += 1;
    }
    let mut wrote = false;
    for _ in common..from_len {
        if wrote {
            output.push('/');
        }
        output.push_str("..");
        wrote = true;
    }
    for component in right_pending.into_iter().chain(to) {
        if wrote {
            output.push('/');
        }
        output.push_str(&component.as_os_str().to_string_lossy());
        wrote = true;
    }
}
