//! Disable directives of one file: suppression lookup and `report*Disables` diagnostics.
//!
//! The ranges come from [`crate::utils::disables::assign_disabled_ranges`], a literal
//! port of Stylelint's `assignDisabledRanges`. This module adapts oxc comments to it,
//! tracks which directives suppressed something, and builds the meta diagnostics.
//!
//! The `oxstyle-` and Stylelint-compatible `stylelint-` spellings are both accepted by
//! default; a custom `configurationComment` replaces the pair rather than adding to it.
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
};

#[cfg(test)]
use serde_json::Value;
#[cfg(test)]
use std::cell::Ref;

use super::diagnostic::LineIndex;
use super::{DisableReportSetting, DisableScope, LintOptions};
use crate::{
    diagnostic::{Diagnostic, Severity},
    utils::disables::{
        DEFAULT_CONFIGURATION_COMMENTS, DisableComment, DisableError, DisabledRanges,
        RULE_NAME_ALL, assign_disabled_ranges, is_configuration_comment, js_trim,
    },
};
use oxc_css_parser::{
    Span,
    token::{Comment, CommentKind},
};

/// Disabled ranges of one file plus the directives that produced them.
#[derive(Debug)]
pub struct DisableDirectives {
    ranges: DisabledRanges,
    /// Comment spans of every directive that opens a range, in source order.
    directives: Vec<Span>,
    ignore_disables: bool,
    /// Stylelint's `disabledWarnings`: every report that landed inside a disabled
    /// range, recorded even under `ignoreDisables`.
    disabled_warnings: RefCell<Vec<DisabledWarning>>,
    /// Configuration comment prefixes accepted in this file, in match order.
    ///
    /// One entry when the config sets `configurationComment`, the built-in
    /// `oxstyle` and `stylelint` pair otherwise.
    prefixes: Prefixes,
}

/// The prefixes one run accepts: the custom one alone, or the built-in pair.
#[derive(Debug)]
enum Prefixes {
    Default,
    Custom(String),
}

impl Prefixes {
    fn from_options(options: &LintOptions) -> Self {
        match options
            .configuration_comment
            .as_deref()
            .filter(|prefix| !prefix.is_empty())
        {
            Some(custom) => Self::Custom(custom.to_owned()),
            None => Self::Default,
        }
    }

    fn with_slice<R>(&self, f: impl FnOnce(&[&str]) -> R) -> R {
        match self {
            Self::Default => f(DEFAULT_CONFIGURATION_COMMENTS),
            Self::Custom(custom) => {
                let prefix = custom.as_str();
                f(std::slice::from_ref(&prefix))
            }
        }
    }
}
impl DisableDirectives {
    fn empty(options: &LintOptions) -> Self {
        Self::empty_with_prefixes(options, Prefixes::from_options(options))
    }

    fn empty_with_prefixes(options: &LintOptions, prefixes: Prefixes) -> Self {
        Self {
            ranges: DisabledRanges::default(),
            directives: Vec::new(),
            ignore_disables: options.ignore_disables,
            disabled_warnings: RefCell::default(),
            prefixes,
        }
    }
    /// Parses the disable comments of one file.
    ///
    /// A custom `configurationComment` replaces the built-in `oxstyle-` and
    /// `stylelint-` prefixes. `ignoreDisables` keeps the directives (so
    /// `report*Disables` still work) but turns suppression off.
    ///
    /// Fails when a comment is out of order (`enable` of something never disabled,
    /// `disable` of something already disabled). Stylelint turns that into a
    /// `CssSyntaxError` for the whole file.
    pub(crate) fn try_parse(
        comments: &[Comment<'_>],
        source: &str,
        line_index: &LineIndex,
        options: &LintOptions,
    ) -> Result<Self, DisableError> {
        let prefixes = Prefixes::from_options(options);
        // Most files have no configuration comments. Avoid copying every
        // comment and building the range table when none can be a directive.
        let has_directives = comments.iter().any(|comment| {
            prefixes
                .with_slice(|accepted| is_configuration_comment(js_trim(comment.content), accepted))
        });
        if !has_directives {
            return Ok(Self::empty_with_prefixes(options, prefixes));
        }
        let prepared = prepare(comments, source, line_index);
        let ranges = prefixes.with_slice(|accepted| assign_disabled_ranges(&prepared, accepted))?;
        let mut found: Vec<(u32, Span)> = Vec::new();
        for (_, list) in ranges.iter() {
            for range in list.iter().filter(|range| range.strict_start) {
                if let Some(span) = comment_span(comments, range.anchor) {
                    found.push((range.order, span));
                }
            }
        }
        found.sort_by_key(|(order, _)| *order);
        Ok(Self {
            ranges,
            directives: found.into_iter().map(|(_, span)| span).collect(),
            ignore_disables: options.ignore_disables,
            disabled_warnings: RefCell::default(),
            prefixes,
        })
    }
    /// Like [`Self::try_parse`], but an out-of-order comment drops every directive.
    ///
    /// Transitional: step 7 reports the error as a `CssSyntaxError` and this function
    /// goes away.
    #[must_use]
    pub fn parse(
        comments: &[Comment<'_>],
        source: &str,
        line_index: &LineIndex,
        options: &LintOptions,
    ) -> Self {
        Self::try_parse(comments, source, line_index, options)
            .unwrap_or_else(|_| Self::empty(options))
    }
    /// Whether any directive exists in the file.
    #[inline]
    #[must_use]
    pub fn has_directives(&self) -> bool {
        !self.directives.is_empty()
    }
    /// Whether `rule_name` is suppressed at 1-based `line`.
    ///
    /// A report inside a disabled range is recorded as a disabled warning even when
    /// `ignoreDisables` keeps it visible; the recording is what `reportNeedlessDisables`
    /// later reads.
    pub fn is_suppressed(&self, rule_name: &str, line: usize) -> bool {
        let Ok(line) = u32::try_from(line) else {
            return false;
        };
        if !self.ranges.is_disabled_on_line(rule_name, line) {
            return false;
        }
        self.record(rule_name, line);
        !self.ignore_disables
    }
    /// Appends a disabled warning, skipping an immediate repeat of the same pair.
    /// Repeats elsewhere are harmless: every consumer treats the list as a set.
    fn record(&self, rule: &str, line: u32) {
        let mut recorded = self.disabled_warnings.borrow_mut();
        if recorded
            .last()
            .is_some_and(|last| last.line == line && last.rule == rule)
        {
            return;
        }
        recorded.push(DisabledWarning {
            rule: rule.to_owned(),
            line,
        });
    }
    /// Reports that fell inside a disabled range, in report order.
    ///
    /// Do not hold the borrow across a call to [`Self::is_suppressed`].
    #[cfg(test)]
    pub(crate) fn disabled_warnings(&self) -> Ref<'_, Vec<DisabledWarning>> {
        self.disabled_warnings.borrow()
    }
    /// Whether `content` (the text of a comment, without `/* */` or `//`) is a
    /// configuration comment under this file's prefix rules.
    ///
    /// The text is trimmed first, so callers may pass the raw comment content.
    #[must_use]
    pub fn is_configuration_comment(&self, content: &str) -> bool {
        self.prefixes.with_slice(|prefixes| {
            crate::utils::disables::is_configuration_comment(js_trim(content), prefixes)
        })
    }
    /// Runs the five Stylelint meta passes over the recorded ranges and warnings.
    ///
    /// Call after every rule has run, so that the recorded `disabledWarnings` are
    /// final. The order follows Stylelint: `reportDisables`, needless, invalid
    /// scope, descriptionless, unscoped.
    #[must_use]
    pub fn collect_disable_diagnostics(
        &self,
        options: &LintOptions,
        scope: &DisableScope,
    ) -> Vec<Diagnostic> {
        let table = range_table(&self.ranges);
        let warnings = self.disabled_warnings.borrow();
        let mut reports: Vec<DisableReport> = Vec::new();
        reports.extend(report_disables(
            &table,
            |rule| scope.reports_disables(rule),
            Severity::Error,
        ));
        if let Some(setting) = &options.report_needless_disables {
            reports.extend(needless_disables(&table, &warnings, setting));
        }
        if let Some(setting) = &options.report_invalid_scope_disables {
            reports.extend(invalid_scope_disables(
                &table,
                |rule| scope.is_enabled(rule),
                setting,
            ));
        }
        if let Some(setting) = &options.report_descriptionless_disables {
            reports.extend(descriptionless_disables(&table, setting));
        }
        if let Some(setting) = &options.report_unscoped_disables {
            reports.extend(unscoped_disables(&table, &warnings, setting));
        }
        reports
            .into_iter()
            .map(|report| Diagnostic {
                rule: report.rule,
                severity: report.severity,
                span: self.comment_at(report.anchor),
                message: report.message,
                fix: None,
                position: None,
            })
            .collect()
    }
    /// The span of the directive comment that starts at byte `anchor`.
    ///
    /// Stylelint reports against the first comment of a merged `//` group, which is
    /// exactly the range anchor.
    fn comment_at(&self, anchor: u32) -> Span {
        self.directives
            .iter()
            .find(|span| span.start == anchor)
            .copied()
            .unwrap_or(Span {
                start: anchor,
                end: anchor,
            })
    }
}
/// Converts the flat oxc comment list into the input of `assign_disabled_ranges`.
///
/// Every comment is treated as a standalone node; "the next sibling is a comment" is
/// approximated by "only whitespace lies between the two comments". PostCSS keeps
/// comments inside selectors, parameters and values out of the sibling chain, so two
/// adjacent `//` comments there are merged here but not in Stylelint (rare; not yet a
/// row of "Known deviations" in `AGENTS.md`).
fn prepare(comments: &[Comment<'_>], source: &str, line_index: &LineIndex) -> Vec<DisableComment> {
    let line = |offset: u32| u32::try_from(line_index.line_of(offset)).unwrap_or(u32::MAX);
    let mut prepared = Vec::with_capacity(comments.len());
    for (index, comment) in comments.iter().enumerate() {
        let mut item = DisableComment::standalone(
            js_trim(comment.content),
            line(comment.span.start),
            line(comment.span.end.saturating_sub(1)),
            comment.span.start,
        );
        if comment.kind == CommentKind::Line {
            item = item.inline();
        }
        if let Some(next) = comments.get(index + 1)
            && adjacent(source, comment, next)
        {
            item = item.followed_by(index + 1);
        }
        prepared.push(item);
    }
    prepared
}
/// The comment that starts at byte `anchor`.
fn comment_span(comments: &[Comment<'_>], anchor: u32) -> Option<Span> {
    let index = comments
        .binary_search_by_key(&anchor, |comment| comment.span.start)
        .ok()?;
    comments.get(index).map(|comment| comment.span)
}
fn adjacent(source: &str, a: &Comment<'_>, b: &Comment<'_>) -> bool {
    source
        .get(a.span.end as usize..b.span.start as usize)
        .is_some_and(|gap| gap.trim().is_empty())
}

/// Rule name of the `reportDisables` pass (no `--` prefix, unlike the other four).
pub(crate) const RULE_REPORT_DISABLES: &str = "reportDisables";
/// Rule name of the `reportNeedlessDisables` pass.
pub(crate) const RULE_NEEDLESS: &str = "--report-needless-disables";
/// Rule name of the `reportInvalidScopeDisables` pass.
pub(crate) const RULE_INVALID_SCOPE: &str = "--report-invalid-scope-disables";
/// Rule name of the `reportDescriptionlessDisables` pass.
pub(crate) const RULE_DESCRIPTIONLESS: &str = "--report-descriptionless-disables";
/// Rule name of the `reportUnscopedDisables` pass.
pub(crate) const RULE_UNSCOPED: &str = "--report-unscoped-disables";

/// What the passes need to know about one disabled range.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RangeView {
    /// Identity of the comment that opened the range (Stylelint's `range.node`).
    pub anchor: u32,
    /// First line of the range.
    pub start: u32,
    /// Last line of the range; `None` while the range is open.
    pub end: Option<u32>,
    /// Whether the range start was written for this rule by name.
    pub strict_start: bool,
    /// Whether the range end was written for this rule by name.
    pub strict_end: bool,
    /// Whether the comment has a non-empty description (JavaScript truthiness).
    pub has_description: bool,
}

impl RangeView {
    /// Mirrors `range.start <= line && (range.end === undefined || range.end >= line)`.
    fn contains(&self, line: u32) -> bool {
        self.start <= line && self.end.is_none_or(|end| end >= line)
    }
}

/// Disabled ranges per rule name, in Stylelint's key order (`all` first).
pub(crate) type RangeTable = Vec<(String, Vec<RangeView>)>;

/// Snapshots `ranges` for the passes.
pub(crate) fn range_table(ranges: &DisabledRanges) -> RangeTable {
    ranges
        .iter()
        .map(|(rule, list)| {
            let views = list
                .iter()
                .map(|range| RangeView {
                    anchor: range.anchor,
                    start: range.start,
                    end: range.end,
                    strict_start: range.strict_start,
                    strict_end: range.strict_end == Some(true),
                    has_description: range.description.as_deref().is_some_and(|d| !d.is_empty()),
                })
                .collect();
            (rule.to_owned(), views)
        })
        .collect()
}

/// A problem that a disable comment suppressed (Stylelint's `disabledWarnings` entry).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DisabledWarning {
    pub rule: String,
    /// Start line of the suppressed problem.
    pub line: u32,
}

/// One problem found by a pass.

#[derive(Debug, Clone)]
pub(crate) struct DisableReport {
    pub rule: &'static str,
    pub message: String,
    pub severity: Severity,
    /// The comment the problem is reported on.
    pub anchor: u32,
}

fn ranges_of<'a>(table: &'a RangeTable, rule: &str) -> Option<&'a [RangeView]> {
    table
        .iter()
        .find(|(name, _)| name == rule)
        .map(|(_, ranges)| ranges.as_slice())
}

/// `reportDisables`: every range of a rule whose secondary options set `reportDisables`.
///
/// `reports_disables(rule)` is true when the rule is configured and its secondary
/// `reportDisables` is truthy. It is false for `all`, which is never a configured rule.
pub(crate) fn report_disables(
    table: &RangeTable,
    reports_disables: impl Fn(&str) -> bool,
    severity: Severity,
) -> Vec<DisableReport> {
    let mut out = Vec::new();
    for (rule, ranges) in table {
        if !reports_disables(rule.as_str()) {
            continue;
        }
        out.extend(ranges.iter().map(|range| DisableReport {
            rule: RULE_REPORT_DISABLES,
            message: format!("Rule \"{rule}\" may not be disabled"),
            severity,
            anchor: range.anchor,
        }));
    }
    out
}

/// `reportNeedlessDisables`.
///
/// Usefulness is tracked per comment, not per range, because a range that disables
/// all rules is copied for every rule it applies to.
pub(crate) fn needless_disables(
    table: &RangeTable,
    warnings: &[DisabledWarning],
    setting: &DisableReportSetting,
) -> Vec<DisableReport> {
    let all_ranges = ranges_of(table, RULE_NAME_ALL).unwrap_or_default();

    let mut useful: HashMap<u32, HashSet<&str>> = HashMap::new();
    for warning in warnings {
        let rule = warning.rule.as_str();
        let own = ranges_of(table, rule).unwrap_or_default();
        for range in own
            .iter()
            .chain(all_ranges)
            .filter(|range| range.contains(warning.line))
        {
            useful.entry(range.anchor).or_default().insert(rule);
        }
    }

    let all_anchors: HashSet<u32> = all_ranges.iter().map(|range| range.anchor).collect();
    let mut out = Vec::new();
    for (rule, ranges) in table {
        let rule = rule.as_str();
        let is_all = rule == RULE_NAME_ALL;
        for range in ranges {
            if !is_all && all_anchors.contains(&range.anchor) {
                continue;
            }
            if setting.enabled == setting.excepts(rule) {
                continue;
            }
            // For `all`, the comment must be useful for no rule at all to be needless.
            let comment_useful = useful.get(&range.anchor).is_some_and(|rules| {
                if is_all {
                    !rules.is_empty()
                } else {
                    rules.contains(rule)
                }
            });
            if comment_useful {
                continue;
            }
            out.push(DisableReport {
                rule: RULE_NEEDLESS,
                message: format!("Needless disable for \"{rule}\""),
                severity: setting.severity(),
                anchor: range.anchor,
            });
        }
    }
    out
}

/// `reportInvalidScopeDisables`: named ranges of rules that are not configured.
///
/// `is_configured(rule)` is true for every key of the configuration's `rules`,
/// including rules that are switched off.
pub(crate) fn invalid_scope_disables(
    table: &RangeTable,
    is_configured: impl Fn(&str) -> bool,
    setting: &DisableReportSetting,
) -> Vec<DisableReport> {
    let mut out = Vec::new();
    for (rule, ranges) in table {
        let rule = rule.as_str();
        if rule == RULE_NAME_ALL || is_configured(rule) {
            continue;
        }
        if setting.enabled == setting.excepts(rule) {
            continue;
        }
        for range in ranges {
            if !range.strict_start && !range.strict_end {
                continue;
            }
            out.push(DisableReport {
                rule: RULE_INVALID_SCOPE,
                message: format!("Rule \"{rule}\" isn't enabled"),
                severity: setting.severity(),
                anchor: range.anchor,
            });
        }
    }
    out
}

/// `reportDescriptionlessDisables`: one report per comment without a description.
pub(crate) fn descriptionless_disables(
    table: &RangeTable,
    setting: &DisableReportSetting,
) -> Vec<DisableReport> {
    let mut already_reported: HashSet<u32> = HashSet::new();
    let mut out = Vec::new();
    for (rule, ranges) in table {
        let rule = rule.as_str();
        for range in ranges {
            if range.has_description || already_reported.contains(&range.anchor) {
                continue;
            }
            if setting.enabled == setting.excepts(rule) {
                // An `all` range is copied for each rule. With `[false, {except}]` the
                // copies that match `except` must not be reported either, so the comment
                // is recorded as reported.
                if !setting.enabled && rule == RULE_NAME_ALL {
                    already_reported.insert(range.anchor);
                }
                continue;
            }
            already_reported.insert(range.anchor);
            out.push(DisableReport {
                rule: RULE_DESCRIPTIONLESS,
                message: format!("Disable for \"{rule}\" is missing a description"),
                severity: setting.severity(),
                anchor: range.anchor,
            });
        }
    }
    out
}

/// `reportUnscopedDisables`: ranges that disable `all` rules.
///
/// Assumes the configuration has a `rules` object, as the Stylelint pass does.
pub(crate) fn unscoped_disables(
    table: &RangeTable,
    warnings: &[DisabledWarning],
    setting: &DisableReportSetting,
) -> Vec<DisableReport> {
    let has_exceptions = !setting.except.is_empty();
    if !setting.enabled && !has_exceptions {
        return Vec::new();
    }
    let Some(unscoped) = ranges_of(table, RULE_NAME_ALL) else {
        return Vec::new();
    };
    let report = |anchor: u32| DisableReport {
        rule: RULE_UNSCOPED,
        message: "Configuration comment must be scoped".to_owned(),
        severity: setting.severity(),
        anchor,
    };

    let mut out = Vec::new();
    if has_exceptions && !setting.enabled {
        // Only comments that actually suppressed a problem of an excepted rule.
        let mut already_reported: HashSet<u32> = HashSet::new();
        for warning in warnings {
            if !setting.excepts(&warning.rule) {
                continue;
            }
            for range in unscoped {
                if already_reported.contains(&range.anchor) {
                    continue;
                }
                if range.contains(warning.line) {
                    out.push(report(range.anchor));
                    already_reported.insert(range.anchor);
                }
            }
        }
    } else if setting.enabled {
        out.extend(unscoped.iter().map(|range| report(range.anchor)));
    }
    out
}

/// JavaScript truthiness of a JSON value, used for `secondary.reportDisables`
/// (`Boolean(options[1].reportDisables)`).
#[cfg(test)]
pub(crate) fn js_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::Number(number) => number.as_f64().is_some_and(|n| n != 0.0 && !n.is_nan()),
        Value::String(text) => !text.is_empty(),
        Value::Array(_) | Value::Object(_) => true,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::utils::disables::DisableErrorKind;
    use crate::{lint::DisableReportSetting, utils::rule_options::Matcher};
    use oxc_css_parser::{Allocator, ParserBuilder, Syntax, ast::Stylesheet};
    type Expected<'a> = &'a [(&'a str, &'a [(u32, Option<u32>)])];
    fn comments_of<R>(
        source: &str,
        syntax: Syntax,
        use_comments: impl FnOnce(&[Comment<'_>]) -> R,
    ) -> R {
        let alloc = Allocator::default();
        let mut parser = ParserBuilder::new(&alloc, source)
            .syntax(syntax)
            .comments()
            .build();
        let _ = parser.parse::<Stylesheet>();
        use_comments(parser.comments())
    }
    fn try_parse_with(
        source: &str,
        syntax: Syntax,
        options: &LintOptions,
    ) -> Result<DisableDirectives, DisableError> {
        comments_of(source, syntax, |comments| {
            DisableDirectives::try_parse(comments, source, &LineIndex::new(source), options)
        })
    }
    fn parse_with(source: &str, syntax: Syntax, options: &LintOptions) -> DisableDirectives {
        try_parse_with(source, syntax, options).unwrap()
    }
    fn parse(source: &str, syntax: Syntax) -> DisableDirectives {
        parse_with(source, syntax, &LintOptions::default())
    }
    fn failure(source: &str) -> DisableError {
        try_parse_with(source, Syntax::Css, &LintOptions::default())
            .map(|_| ())
            .unwrap_err()
    }
    fn check_with(syntax: Syntax, source: &str, expected: Expected<'_>) {
        let actual: Vec<_> = parse(source, syntax)
            .ranges
            .iter()
            .map(|(name, ranges)| {
                (
                    name.to_owned(),
                    ranges
                        .iter()
                        .map(|range| (range.start, range.end))
                        .collect::<Vec<_>>(),
                )
            })
            .collect();
        let expected: Vec<_> = expected
            .iter()
            .map(|(name, ranges)| ((*name).to_owned(), ranges.to_vec()))
            .collect();
        assert_eq!(actual, expected, "source:\n{source}");
    }
    fn check(source: &str, expected: Expected<'_>) {
        check_with(Syntax::Css, source, expected);
    }
    // ---- ranges (ported from Stylelint's assignDisabledRanges tests) -------------------
    #[test]
    fn whole_file_ranges() {
        check("a {}", &[("all", &[])]);
        check("/* stylelint-disable */\na {}", &[("all", &[(1, None)])]);
        check(
            "a {}\n/* stylelint-disable */\nb {}\n/* stylelint-enable */\n.foo {}",
            &[("all", &[(2, Some(4))])],
        );
        check(
            "a {}\n/* stylelint-disable */\nb {}\n/* stylelint-enable */\n.foo {}\n/* stylelint-disable */\nb {}\n/* stylelint-enable */\n.foo {}",
            &[("all", &[(2, Some(4)), (6, Some(8))])],
        );
    }
    #[test]
    fn rule_ranges() {
        check(
            "/* stylelint-disable foo-bar */\na {}",
            &[("all", &[]), ("foo-bar", &[(1, None)])],
        );
        check(
            "a {}\n/* stylelint-disable foo-bar */\nb {}\n/* stylelint-enable */\n.foo {}\n/* stylelint-disable foo-bar,baz-maz */\nb {}\n/* stylelint-enable */\n.foo {}",
            &[
                ("all", &[]),
                ("foo-bar", &[(2, Some(4)), (6, Some(8))]),
                ("baz-maz", &[(6, Some(8))]),
            ],
        );
        check(
            "/* stylelint-disable foo-bar, hoo-hah,\n\tslime */\nb {}",
            &[
                ("all", &[]),
                ("foo-bar", &[(1, None)]),
                ("hoo-hah", &[(1, None)]),
                ("slime", &[(1, None)]),
            ],
        );
    }
    #[test]
    fn disable_line() {
        check(
            "a {} /* stylelint-disable-line */",
            &[("all", &[(1, Some(1))])],
        );
        check(
            "a {} /* stylelint-disable-line block-no-empty */",
            &[("all", &[]), ("block-no-empty", &[(1, Some(1))])],
        );
        check(
            "b {}\n\na {} /* stylelint-disable-line block-no-empty, blergh */",
            &[
                ("all", &[]),
                ("block-no-empty", &[(3, Some(3))]),
                ("blergh", &[(3, Some(3))]),
            ],
        );
        check(
            ".foo{\n\t/* stylelint-disable-line */\n\ta/* stylelint-disable-line */\n\t:/* stylelint-disable-line */\n\tb/* stylelint-disable-line */\n\tc/* stylelint-disable-line */\n\t/* stylelint-disable-line */d\n\te(/* stylelint-disable-line */)\n\t;/* stylelint-disable-line*/\n}",
            &[(
                "all",
                &[
                    (2, Some(2)),
                    (3, Some(3)),
                    (4, Some(4)),
                    (5, Some(5)),
                    (6, Some(6)),
                    (7, Some(7)),
                    (8, Some(8)),
                    (9, Some(9)),
                ],
            )],
        );
        check(
            "/* offset by one line */\na,/* stylelint-disable-line */\nb/* stylelint-disable-line */,\nc,/* stylelint-disable-line */\nlong-selector/* stylelint-disable-line */,\n/* stylelint-disable-line */long-selector,\n:is(/* stylelint-disable-line */d),\ne/* stylelint-disable-line */ {}",
            &[(
                "all",
                &[
                    (2, Some(2)),
                    (3, Some(3)),
                    (4, Some(4)),
                    (5, Some(5)),
                    (6, Some(6)),
                    (7, Some(7)),
                    (8, Some(8)),
                ],
            )],
        );
        check(
            "/* offset by one line */\n@a/* stylelint-disable-line */\n/* stylelint-disable-line*/tty,\ntv/* stylelint-disable-line*/,\n(min-width: 20px/* stylelint-disable-line*/),\nscreen,/* stylelint-disable-line*/\nprint/* stylelint-disable-line*/ {}",
            &[(
                "all",
                &[
                    (2, Some(2)),
                    (3, Some(3)),
                    (4, Some(4)),
                    (5, Some(5)),
                    (6, Some(6)),
                    (7, Some(7)),
                ],
            )],
        );
    }
    #[test]
    fn disable_next_line() {
        check(
            "/* stylelint-disable-next-line */\na {} ",
            &[("all", &[(2, Some(2))])],
        );
        check(
            "/* stylelint-disable-next-line block-no-empty */\na {}",
            &[("all", &[]), ("block-no-empty", &[(2, Some(2))])],
        );
        check(
            "\nb {}\n\n/* stylelint-disable-next-line block-no-empty, blergh */\na {}",
            &[
                ("all", &[]),
                ("block-no-empty", &[(5, Some(5))]),
                ("blergh", &[(5, Some(5))]),
            ],
        );
        check(
            "/* stylelint-disable-next-line\n   block-no-empty */\na {}",
            &[("all", &[]), ("block-no-empty", &[(3, Some(3))])],
        );
    }
    #[test]
    fn nested_ranges() {
        check(
            "/* stylelint-disable foo */\n/* stylelint-disable bar */\n/* stylelint-disable baz, hop */\n/* stylelint-enable bar */\n/* stylelint-enable foo, hop */\n/* stylelint-enable baz */",
            &[
                ("all", &[]),
                ("foo", &[(1, Some(5))]),
                ("bar", &[(2, Some(4))]),
                ("baz", &[(3, Some(6))]),
                ("hop", &[(3, Some(5))]),
            ],
        );
        check(
            "/* stylelint-disable */\n/* stylelint-enable bar */\n/* stylelint-disable bar */\n/* stylelint-enable */",
            &[
                ("all", &[(1, Some(4))]),
                ("bar", &[(1, Some(2)), (3, Some(4))]),
            ],
        );
        check(
            "/* stylelint-disable foo */\n/* stylelint-disable bar, baz */\n/* stylelint-enable */",
            &[
                ("all", &[]),
                ("foo", &[(1, Some(3))]),
                ("bar", &[(2, Some(3))]),
                ("baz", &[(2, Some(3))]),
            ],
        );
        check(
            "/* stylelint-disable */\n/* stylelint-enable foo */\n/* stylelint-enable */\n/* stylelint-disable bar */",
            &[
                ("all", &[(1, Some(3))]),
                ("foo", &[(1, Some(2))]),
                ("bar", &[(1, Some(3)), (4, None)]),
            ],
        );
        check(
            "/* stylelint-disable */\n/* stylelint-enable bar */\n/* stylelint-enable foo */\n/* stylelint-disable foo */\n/* stylelint-enable */",
            &[
                ("all", &[(1, Some(5))]),
                ("bar", &[(1, Some(2))]),
                ("foo", &[(1, Some(3)), (4, Some(5))]),
            ],
        );
    }
    #[test]
    fn out_of_order_comments_are_errors() {
        let cases = [
            (
                "/* stylelint-disable */ /* stylelint-disable */",
                DisableErrorKind::AllAlreadyOpen,
            ),
            (
                "/* stylelint-disable foo */ /* stylelint-disable foo*/",
                DisableErrorKind::RuleAlreadyOpen("foo".into()),
            ),
            (
                "/* stylelint-disable */\na {} /* stylelint-disable-line */",
                DisableErrorKind::AllAlreadyOpen,
            ),
            (
                "/* stylelint-disable */\na {} /* stylelint-disable-line foo */",
                DisableErrorKind::AllAlreadyOpen,
            ),
            (
                "/* stylelint-disable foo */\na {} /* stylelint-disable-line foo */",
                DisableErrorKind::RuleAlreadyOpen("foo".into()),
            ),
            (
                "a {} /* stylelint-disable-line foo */\n/* stylelint-enable */",
                DisableErrorKind::NoOpenRange,
            ),
            ("/* stylelint-enable */", DisableErrorKind::NoOpenRange),
            (
                "/* stylelint-enable foo */",
                DisableErrorKind::RuleNotOpen("foo".into()),
            ),
            (
                "/* stylelint-disable */\n/* stylelint-enable bar */\n/* stylelint-enable bar */",
                DisableErrorKind::RuleNotOpen("bar".into()),
            ),
        ];
        for (source, kind) in cases {
            assert_eq!(failure(source).kind(), &kind, "source:\n{source}");
        }
    }
    #[test]
    fn an_error_names_the_offending_comment() {
        // The second comment starts after "/* stylelint-disable */ ".
        assert_eq!(
            failure("/* stylelint-disable */ /* stylelint-disable */").offset(),
            24
        );
    }
    #[test]
    fn the_lenient_parse_drops_all_suppression_on_error() {
        // Transitional (step 7 reports the error instead); delete with `parse`.
        let source = "/* stylelint-disable foo */\n/* stylelint-enable bar */\na {}";
        let d = comments_of(source, Syntax::Css, |comments| {
            DisableDirectives::parse(
                comments,
                source,
                &LineIndex::new(source),
                &LintOptions::default(),
            )
        });
        assert!(!d.has_directives());
        assert!(!d.is_suppressed("foo", 3));
    }
    #[test]
    fn a_rule_disabled_while_all_is_disabled_stays_disabled_after_enable() {
        // Stylelint copies the open `all` range into the rule and then opens a second
        // one; `enable` closes only the last, so the first stays open. Ported as is.
        let source =
            "/* stylelint-disable */\n/* stylelint-disable foo */\n/* stylelint-enable */\na {}";
        check(
            source,
            &[
                ("all", &[(1, Some(3))]),
                ("foo", &[(1, None), (2, Some(3))]),
            ],
        );
        assert!(parse(source, Syntax::Css).is_suppressed("foo", 4));
    }
    #[test]
    fn disabling_all_after_a_rule_leaves_the_first_range_open() {
        let source =
            "/* stylelint-disable foo */\n/* stylelint-disable */\n/* stylelint-enable */\na {}";
        check(
            source,
            &[
                ("all", &[(2, Some(3))]),
                ("foo", &[(1, None), (2, Some(3))]),
            ],
        );
        assert!(parse(source, Syntax::Css).is_suppressed("foo", 4));
    }
    #[test]
    fn ordinary_comments_are_ignored() {
        check("/* note */\n/* stylelint-disabled a */", &[("all", &[])]);
    }
    #[test]
    fn descriptions() {
        check(
            "/* stylelint-disable -- Description */\na {}",
            &[("all", &[(1, None)])],
        );
        check(
            "a {}\n/* stylelint-disable -- Description */\nb {}\n/* stylelint-enable -- Description */\n.foo {}",
            &[("all", &[(2, Some(4))])],
        );
        check(
            "/* stylelint-disable foo-bar -- Description */\na {}",
            &[("all", &[]), ("foo-bar", &[(1, None)])],
        );
        check(
            "/* stylelint-disable foo-bar, hoo-hah,\n\tslime -- Description */\nb {}",
            &[
                ("all", &[]),
                ("foo-bar", &[(1, None)]),
                ("hoo-hah", &[(1, None)]),
                ("slime", &[(1, None)]),
            ],
        );
    }
    #[test]
    fn double_slash_comments() {
        for syntax in [Syntax::Scss, Syntax::Less] {
            check_with(
                syntax,
                "a {\n\tcolor: pink !important; // stylelint-disable-line declaration-no-important\n}",
                &[("all", &[]), ("declaration-no-important", &[(2, Some(2))])],
            );
            check_with(
                syntax,
                "a {\n\tcolor: pink !important; // stylelint-disable-line declaration-no-important -- Description\n}",
                &[("all", &[]), ("declaration-no-important", &[(2, Some(2))])],
            );
            check_with(
                syntax,
                "a {\n\t// stylelint-disable-next-line declaration-no-important\n\t// --\n\t// Long-winded description\n\tcolor: pink !important;\n}",
                &[("all", &[]), ("declaration-no-important", &[(5, Some(5))])],
            );
        }
        let scss = |source, expected| check_with(Syntax::Scss, source, expected);
        scss(
            "a {\n\t// stylelint-disable declaration-no-important\n\n\t// Unrelated\n\tcolor: pink !important;\n}",
            &[("all", &[]), ("declaration-no-important", &[(2, None)])],
        );
        scss(
            "a {\n\t// stylelint-disable declaration-no-important\n\t// Unrelated\n\tcolor: pink !important;\n}",
            &[("all", &[]), ("declaration-no-important", &[(2, None)])],
        );
        scss(
            "a {\n\t/* stylelint-disable declaration-no-important */\n\n\t// Unrelated\n\tcolor: pink !important;\n}",
            &[("all", &[]), ("declaration-no-important", &[(2, None)])],
        );
        scss(
            "a {\n\t// Unrelated\n\t// stylelint-disable declaration-no-important\n\tcolor: pink !important;\n}",
            &[("all", &[]), ("declaration-no-important", &[(3, None)])],
        );
        scss(
            "a {\n\t// stylelint-disable declaration-no-important\n\t// stylelint-disable foo-bar\n\tcolor: pink !important;\n}",
            &[
                ("all", &[]),
                ("declaration-no-important", &[(2, None)]),
                ("foo-bar", &[(3, None)]),
            ],
        );
        scss(
            "a {\n\t// stylelint-disable declaration-no-important --\n\t// Description 1\n\t// stylelint-disable foo-bar\n\t// --\n\t// Description 2\n\tcolor: pink !important;\n}",
            &[
                ("all", &[]),
                ("declaration-no-important", &[(2, None)]),
                ("foo-bar", &[(4, None)]),
            ],
        );
        scss(
            "a {\n\t// stylelint-disable declaration-no-important\n\t// Unrelated\n\t// stylelint-disable foo-bar\n\tcolor: pink !important;\n}",
            &[
                ("all", &[]),
                ("declaration-no-important", &[(2, None)]),
                ("foo-bar", &[(4, None)]),
            ],
        );
    }
    #[test]
    fn oxstyle_prefix_and_all_keyword() {
        check(
            "/* oxstyle-disable-line foo */",
            &[("all", &[]), ("foo", &[(1, Some(1))])],
        );
        check(
            "/* stylelint-disable all */\na {}",
            &[("all", &[(1, None)])],
        );
        check(
            "/* stylelint-disabled */\n/* stylelint-disable-lines foo */",
            &[("all", &[])],
        );
    }
    // ---- suppression lookup ------------------------------------------------------------
    #[test]
    fn suppression_lookup() {
        let d = parse(
            "/* stylelint-disable */\na {}\n/* stylelint-enable foo */\nb {}\n/* stylelint-enable */\nc {}",
            Syntax::Css,
        );
        assert!(d.has_directives());
        assert!(d.is_suppressed("bar", 2) && d.is_suppressed("bar", 5));
        assert!(!d.is_suppressed("bar", 6));
        assert!(d.is_suppressed("foo", 2) && d.is_suppressed("foo", 3));
        assert!(!d.is_suppressed("foo", 4));
        let d = parse("a {} /* stylelint-disable-line foo */\nb {}", Syntax::Css);
        assert!(d.is_suppressed("foo", 1));
        assert!(!d.is_suppressed("foo", 2) && !d.is_suppressed("bar", 1));
        let d = parse("a {}\n/* just a comment */", Syntax::Css);
        assert!(!d.has_directives() && !d.has_directives());
    }
    #[test]
    fn ignore_disables_turns_suppression_off_but_keeps_directives() {
        let options = LintOptions {
            ignore_disables: true,
            ..LintOptions::default()
        };
        let d = parse_with("/* stylelint-disable */\na {}", Syntax::Css, &options);
        assert!(d.has_directives());
        assert!(!d.is_suppressed("foo", 2));
    }
    #[test]
    fn a_custom_configuration_comment_replaces_the_built_in_prefixes() {
        let options = LintOptions {
            configuration_comment: Some("my-lint".into()),
            ..LintOptions::default()
        };
        let source = "/* my-lint-disable-next-line foo */\na {}\n/* stylelint-disable-next-line bar */\nb {}\n/* oxstyle-disable-next-line baz */\nc {}";
        let d = parse_with(source, Syntax::Css, &options);
        assert!(d.is_suppressed("foo", 2));
        assert!(!d.is_suppressed("bar", 4));
        assert!(!d.is_suppressed("baz", 6));
        // An empty custom prefix means "use the defaults".
        let options = LintOptions {
            configuration_comment: Some(String::new()),
            ..LintOptions::default()
        };
        let d = parse_with("/* stylelint-disable foo */", Syntax::Css, &options);
        assert!(d.is_suppressed("foo", 1));
    }
    // ---- report*Disables ---------------------------------------------------------------
    fn enabled() -> Option<DisableReportSetting> {
        Some(DisableReportSetting {
            enabled: true,
            ..DisableReportSetting::default()
        })
    }
    fn scope(enabled: &[&str], report_disables: &[&str]) -> DisableScope {
        let owned = |names: &[&str]| names.iter().map(|n| (*n).to_owned()).collect();
        DisableScope::new(owned(enabled), owned(report_disables))
    }
    /// `(rule, message)` of every disable diagnostic, in report order.
    fn found(
        source: &str,
        syntax: Syntax,
        options: &LintOptions,
        scope: &DisableScope,
    ) -> Vec<(&'static str, String)> {
        parse_with(source, syntax, options)
            .collect_disable_diagnostics(options, scope)
            .into_iter()
            .map(|d| (d.rule, d.message))
            .collect()
    }
    fn needless_count(d: &DisableDirectives) -> usize {
        let options = LintOptions {
            report_needless_disables: enabled(),
            ..LintOptions::default()
        };
        d.collect_disable_diagnostics(&options, &DisableScope::default())
            .len()
    }
    #[test]
    fn nothing_is_reported_by_default() {
        let source = "/* stylelint-disable */\n/* stylelint-disable foo */";
        let none = found(
            source,
            Syntax::Css,
            &LintOptions::default(),
            &DisableScope::default(),
        );
        assert!(none.is_empty());
    }
    #[test]
    fn needless_disables_are_reported_once_per_rule() {
        let options = LintOptions {
            report_needless_disables: enabled(),
            ..LintOptions::default()
        };
        let reports = found(
            "/* stylelint-disable foo, bar */\na {}",
            Syntax::Css,
            &options,
            &DisableScope::default(),
        );
        assert_eq!(
            reports,
            [
                (
                    "--report-needless-disables",
                    "Needless disable for \"foo\"".to_owned()
                ),
                (
                    "--report-needless-disables",
                    "Needless disable for \"bar\"".to_owned()
                ),
            ]
        );
        let reports = found(
            "/* stylelint-disable */",
            Syntax::Css,
            &options,
            &DisableScope::default(),
        );
        assert_eq!(reports[0].1, "Needless disable for \"all\"");
    }
    #[test]
    fn directives_are_reported_in_comment_order() {
        let options = LintOptions {
            report_needless_disables: enabled(),
            ..LintOptions::default()
        };
        let reports = found(
            "/* stylelint-disable b, a */\n/* stylelint-disable-line c */\n",
            Syntax::Css,
            &options,
            &DisableScope::default(),
        );
        let messages: Vec<_> = reports
            .iter()
            .map(|(_, message)| message.as_str())
            .collect();
        assert_eq!(
            messages,
            [
                "Needless disable for \"b\"",
                "Needless disable for \"a\"",
                "Needless disable for \"c\"",
            ]
        );
    }
    #[test]
    fn a_directive_stops_being_needless_once_it_suppresses_something() {
        let d = parse(
            "/* stylelint-disable-next-line foo */\na {}\nb {}",
            Syntax::Css,
        );
        assert_eq!(needless_count(&d), 1);
        // Line 3 is outside the directive's range: no effect.
        assert!(!d.is_suppressed("foo", 3));
        assert_eq!(needless_count(&d), 1);
        assert!(d.is_suppressed("foo", 2));
        assert_eq!(needless_count(&d), 0);
    }
    #[test]
    fn enabling_one_rule_does_not_end_the_all_directive() {
        // `baz` is still suppressed by the `all` directive on line 3, so that directive is
        // useful. The range that `stylelint-enable bar` creates for `bar` ends on line 2 and
        // is anchored at the enable comment. No suppressed warning reaches it, so Stylelint
        // reports it as needless.
        let d = parse(
            "/* stylelint-disable */\n/* stylelint-enable bar */\na {}",
            Syntax::Css,
        );
        assert!(d.is_suppressed("baz", 3));
        let options = LintOptions {
            report_needless_disables: enabled(),
            ..LintOptions::default()
        };
        let reports = d.collect_disable_diagnostics(&options, &DisableScope::default());
        let found: Vec<_> = reports
            .iter()
            .map(|report| (report.message.as_str(), report.span.start))
            .collect();
        assert_eq!(found, [("Needless disable for \"bar\"", 24)]);
    }
    #[test]
    fn ignore_disables_still_records_the_disabled_warning() {
        let options = LintOptions {
            ignore_disables: true,
            report_needless_disables: enabled(),
            ..LintOptions::default()
        };
        let d = parse_with("/* stylelint-disable foo */\na {}", Syntax::Css, &options);
        // Visible, but still inside the range: the directive is not needless.
        assert!(!d.is_suppressed("foo", 2));
        assert!(
            d.collect_disable_diagnostics(&options, &DisableScope::default())
                .is_empty()
        );
    }
    #[test]
    fn a_disabled_report_is_recorded_once_per_rule_and_line() {
        let d = parse("/* stylelint-disable foo */\na {}", Syntax::Css);
        assert!(d.is_suppressed("foo", 2));
        assert!(d.is_suppressed("foo", 2));
        assert!(!d.is_suppressed("bar", 2));
        let recorded = d.disabled_warnings();
        assert_eq!(recorded.len(), 1);
        assert_eq!((recorded[0].rule.as_str(), recorded[0].line), ("foo", 2));
    }
    #[test]
    fn configuration_comment_check_follows_the_prefix_rules() {
        let d = parse("a {}", Syntax::Css);
        assert!(d.is_configuration_comment(" stylelint-disable foo "));
        assert!(d.is_configuration_comment("oxstyle-disable-line"));
        assert!(!d.is_configuration_comment("stylelint-disabled"));
        let options = LintOptions {
            configuration_comment: Some("my-lint".into()),
            ..LintOptions::default()
        };
        let d = parse_with("a {}", Syntax::Css, &options);
        assert!(d.is_configuration_comment("my-lint-disable"));
        assert!(!d.is_configuration_comment("stylelint-disable"));
        assert!(!d.is_configuration_comment("oxstyle-disable"));
    }
    #[test]
    fn unscoped_disables_are_reported_only_for_all() {
        let options = LintOptions {
            report_unscoped_disables: enabled(),
            ..LintOptions::default()
        };
        let scope = DisableScope::default();
        assert_eq!(
            found("/* stylelint-disable */", Syntax::Css, &options, &scope),
            [(
                "--report-unscoped-disables",
                "Configuration comment must be scoped".to_owned()
            )]
        );
        assert_eq!(
            found("/* stylelint-disable all */", Syntax::Css, &options, &scope).len(),
            1
        );
        assert!(found("/* stylelint-disable foo */", Syntax::Css, &options, &scope).is_empty());
    }
    #[test]
    fn descriptionless_disables_are_reported_unless_a_description_follows() {
        let options = LintOptions {
            report_descriptionless_disables: enabled(),
            ..LintOptions::default()
        };
        let scope = DisableScope::default();
        assert_eq!(
            found("/* stylelint-disable foo */", Syntax::Css, &options, &scope),
            [(
                "--report-descriptionless-disables",
                "Disable for \"foo\" is missing a description".to_owned()
            )]
        );
        assert_eq!(
            found("/* stylelint-disable */", Syntax::Css, &options, &scope)[0].1,
            "Disable for \"all\" is missing a description"
        );
        for described in [
            "/* stylelint-disable foo -- because */",
            "/* stylelint-disable -- because */",
        ] {
            assert!(found(described, Syntax::Css, &options, &scope).is_empty());
        }
        // An empty description does not count. (The trailing `--` has no whitespace
        // after it, so Stylelint reads it as part of the rule name; the count is the same.)
        assert_eq!(
            found(
                "/* stylelint-disable foo -- */",
                Syntax::Css,
                &options,
                &scope
            )
            .len(),
            1
        );
    }
    #[test]
    fn a_description_may_continue_on_following_line_comments() {
        let options = LintOptions {
            report_descriptionless_disables: enabled(),
            ..LintOptions::default()
        };
        let scope = DisableScope::default();
        let continued = "// stylelint-disable foo --\n// Long description\na {}";
        assert!(found(continued, Syntax::Scss, &options, &scope).is_empty());
        let empty = "// stylelint-disable foo --\na {}";
        assert_eq!(found(empty, Syntax::Scss, &options, &scope).len(), 1);
    }
    #[test]
    fn disables_of_rules_that_are_not_enabled_are_reported() {
        let options = LintOptions {
            report_invalid_scope_disables: enabled(),
            ..LintOptions::default()
        };
        let source = "/* stylelint-disable foo */";
        assert_eq!(
            found(source, Syntax::Css, &options, &scope(&["bar"], &[])),
            [(
                "--report-invalid-scope-disables",
                "Rule \"foo\" isn't enabled".to_owned()
            )]
        );
        assert!(found(source, Syntax::Css, &options, &scope(&["foo"], &[])).is_empty());
        // `all` has no rule to check.
        assert!(
            found(
                "/* stylelint-disable */",
                Syntax::Css,
                &options,
                &scope(&[], &[])
            )
            .is_empty()
        );
    }
    #[test]
    fn report_disables_flags_directives_for_protected_rules() {
        let reports = found(
            "/* stylelint-disable foo, bar */",
            Syntax::Css,
            &LintOptions::default(),
            &scope(&[], &["foo"]),
        );
        assert_eq!(
            reports,
            [(
                "reportDisables",
                "Rule \"foo\" may not be disabled".to_owned()
            )]
        );
    }
    #[test]
    fn except_narrows_what_is_reported() {
        let options = LintOptions {
            report_needless_disables: Some(DisableReportSetting {
                enabled: true,
                except: vec![Matcher::parse("foo").unwrap()],
                ..DisableReportSetting::default()
            }),
            ..LintOptions::default()
        };
        let reports = found(
            "/* stylelint-disable foo, bar */",
            Syntax::Css,
            &options,
            &DisableScope::default(),
        );
        assert_eq!(reports.len(), 1);
        assert_eq!(reports[0].1, "Needless disable for \"bar\"");
    }
    #[test]
    fn the_configured_severity_is_used() {
        let options = LintOptions {
            report_unscoped_disables: Some(DisableReportSetting {
                enabled: true,
                severity: Some(Severity::Warning),
                ..DisableReportSetting::default()
            }),
            ..LintOptions::default()
        };
        let d = parse_with("/* stylelint-disable */", Syntax::Css, &options);
        let diagnostics = d.collect_disable_diagnostics(&options, &DisableScope::default());
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(diagnostics[0].severity, Severity::Warning);
    }
    #[test]
    fn every_report_kind_works_with_a_custom_configuration_comment() {
        let source = "/* my-lint-disable-next-line block-no-empty, unknown-rule */\na {}\n/* my-lint-disable -- has description */\nb { color: red; }\n";
        let options = LintOptions {
            configuration_comment: Some("my-lint".into()),
            report_needless_disables: enabled(),
            report_invalid_scope_disables: enabled(),
            report_descriptionless_disables: enabled(),
            report_unscoped_disables: enabled(),
            ..LintOptions::default()
        };
        let d = parse_with(source, Syntax::Css, &options);
        assert!(d.is_suppressed("block-no-empty", 2));
        let diagnostics = d.collect_disable_diagnostics(&options, &scope(&["block-no-empty"], &[]));
        let rules: Vec<_> = diagnostics.iter().map(|diag| diag.rule).collect();
        for expected in [
            "--report-invalid-scope-disables",
            "--report-needless-disables",
            "--report-descriptionless-disables",
            "--report-unscoped-disables",
        ] {
            assert!(rules.contains(&expected), "missing {expected}: {rules:?}");
        }
    }
    #[test]
    fn except_accepts_regular_expressions() {
        let options = LintOptions {
            report_needless_disables: Some(DisableReportSetting {
                enabled: true,
                except: vec![Matcher::parse("/^foo/").unwrap()],
                ..DisableReportSetting::default()
            }),
            ..LintOptions::default()
        };
        let reports = found(
            "/* stylelint-disable foo-a, bar */",
            Syntax::Css,
            &options,
            &DisableScope::default(),
        );
        assert_eq!(reports.len(), 1);
        assert_eq!(reports[0].1, "Needless disable for \"bar\"");
    }
}

#[cfg(test)]
mod report_tests {
    use serde_json::json;

    use super::*;
    use crate::utils::rule_options::Matcher;

    fn range(anchor: u32, start: u32, end: Option<u32>) -> RangeView {
        RangeView {
            anchor,
            start,
            end,
            strict_start: false,
            strict_end: false,
            has_description: false,
        }
    }

    fn strict(anchor: u32) -> RangeView {
        RangeView {
            strict_start: true,
            ..range(anchor, 1, None)
        }
    }

    fn table(entries: Vec<(&str, Vec<RangeView>)>) -> RangeTable {
        entries
            .into_iter()
            .map(|(rule, ranges)| (rule.to_owned(), ranges))
            .collect()
    }

    fn setting(enabled: bool, except: &[&str]) -> DisableReportSetting {
        DisableReportSetting {
            enabled,
            severity: Some(Severity::Error),
            except: except
                .iter()
                .map(|pattern| Matcher::parse(pattern).expect("valid matcher"))
                .collect(),
        }
    }

    fn warning(rule: &str, line: u32) -> DisabledWarning {
        DisabledWarning {
            rule: rule.to_owned(),
            line,
        }
    }

    fn found(reports: &[DisableReport]) -> Vec<(&str, u32)> {
        reports
            .iter()
            .map(|report| (report.message.as_str(), report.anchor))
            .collect()
    }

    #[test]
    fn report_disables_flags_every_range_of_a_flagged_rule_but_never_all() {
        let table = table(vec![
            ("all", vec![range(1, 1, None)]),
            ("foo", vec![range(2, 1, None), range(2, 2, None)]),
        ]);
        let reports = report_disables(&table, |rule| rule == "foo", Severity::Error);
        assert_eq!(
            found(&reports),
            [
                ("Rule \"foo\" may not be disabled", 2),
                ("Rule \"foo\" may not be disabled", 2)
            ]
        );
        assert!(reports.iter().all(|r| r.rule == "reportDisables"));
    }

    #[test]
    fn needless_skips_rule_copies_of_an_all_comment() {
        let table = table(vec![
            ("all", vec![range(1, 1, None)]),
            ("foo", vec![range(1, 1, None)]),
        ]);
        let reports = needless_disables(&table, &[], &setting(true, &[]));
        assert_eq!(found(&reports), [("Needless disable for \"all\"", 1)]);
    }

    #[test]
    fn an_all_comment_is_useful_when_any_rule_was_suppressed_inside_it() {
        let table = table(vec![
            ("all", vec![range(1, 1, None)]),
            ("foo", vec![range(1, 1, None)]),
        ]);
        let reports = needless_disables(&table, &[warning("foo", 3)], &setting(true, &[]));
        assert!(reports.is_empty());
    }

    #[test]
    fn a_named_range_is_useful_only_for_warnings_inside_it() {
        let table = table(vec![("foo", vec![range(5, 1, Some(3))])]);
        let inside = needless_disables(&table, &[warning("foo", 2)], &setting(true, &[]));
        assert!(inside.is_empty());
        let outside = needless_disables(&table, &[warning("foo", 4)], &setting(true, &[]));
        assert_eq!(found(&outside), [("Needless disable for \"foo\"", 5)]);
    }

    #[test]
    fn a_warning_of_another_rule_does_not_make_a_named_range_useful() {
        let table = table(vec![("foo", vec![range(5, 1, Some(3))])]);
        let reports = needless_disables(&table, &[warning("bar", 2)], &setting(true, &[]));
        assert_eq!(found(&reports), [("Needless disable for \"foo\"", 5)]);
    }

    #[test]
    fn needless_with_false_checks_only_the_excepted_rules() {
        let table = table(vec![
            ("foo", vec![range(1, 1, None)]),
            ("bar", vec![range(2, 1, None)]),
        ]);
        let reports = needless_disables(&table, &[], &setting(false, &["foo"]));
        assert_eq!(found(&reports), [("Needless disable for \"foo\"", 1)]);
    }

    #[test]
    fn invalid_scope_reports_only_strict_ranges_of_unconfigured_rules() {
        let table = table(vec![
            ("all", vec![strict(1)]),
            ("foo", vec![strict(2)]),
            ("bar", vec![range(3, 1, None)]),
        ]);
        let reports = invalid_scope_disables(&table, |rule| rule == "x", &setting(true, &[]));
        assert_eq!(found(&reports), [("Rule \"foo\" isn't enabled", 2)]);

        let configured = invalid_scope_disables(&table, |rule| rule == "foo", &setting(true, &[]));
        assert!(configured.is_empty());

        let excepted = invalid_scope_disables(&table, |_| false, &setting(true, &["foo"]));
        assert_eq!(found(&excepted), [] as [(&str, u32); 0]);
    }

    #[test]
    fn a_strict_end_alone_makes_a_range_reportable() {
        let closed_by_name = RangeView {
            strict_end: true,
            ..range(4, 1, Some(2))
        };
        let table = table(vec![("foo", vec![closed_by_name])]);
        let reports = invalid_scope_disables(&table, |_| false, &setting(true, &[]));
        assert_eq!(found(&reports), [("Rule \"foo\" isn't enabled", 4)]);
    }

    #[test]
    fn descriptionless_reports_a_comment_once() {
        let table = table(vec![
            ("all", vec![range(1, 1, None)]),
            ("foo", vec![range(1, 1, None)]),
        ]);
        let reports = descriptionless_disables(&table, &setting(true, &[]));
        assert_eq!(
            found(&reports),
            [("Disable for \"all\" is missing a description", 1)]
        );
    }

    #[test]
    fn a_described_comment_is_not_reported() {
        let described = RangeView {
            has_description: true,
            ..range(1, 1, None)
        };
        let table = table(vec![("foo", vec![described])]);
        assert!(descriptionless_disables(&table, &setting(true, &[])).is_empty());
    }

    #[test]
    fn descriptionless_with_false_hides_the_copies_of_an_all_comment() {
        // The `all` range does not match `except`, so it marks the comment as reported;
        // the `foo` copy that does match is then skipped as well.
        let table = table(vec![
            ("all", vec![range(1, 1, None)]),
            ("foo", vec![range(1, 1, None)]),
        ]);
        let reports = descriptionless_disables(&table, &setting(false, &["foo"]));
        assert!(reports.is_empty());
    }

    #[test]
    fn descriptionless_with_false_reports_a_named_excepted_rule() {
        let table = table(vec![("foo", vec![range(1, 1, None)])]);
        let reports = descriptionless_disables(&table, &setting(false, &["foo"]));
        assert_eq!(
            found(&reports),
            [("Disable for \"foo\" is missing a description", 1)]
        );
    }

    #[test]
    fn unscoped_with_true_reports_every_all_range() {
        let table = table(vec![("all", vec![range(1, 1, None), range(1, 1, None)])]);
        let reports = unscoped_disables(&table, &[], &setting(true, &[]));
        assert_eq!(
            found(&reports),
            [
                ("Configuration comment must be scoped", 1),
                ("Configuration comment must be scoped", 1)
            ]
        );
        assert!(
            reports
                .iter()
                .all(|r| r.rule == "--report-unscoped-disables")
        );
    }

    #[test]
    fn unscoped_with_true_ignores_except() {
        let table = table(vec![("all", vec![range(1, 1, None)])]);
        let reports = unscoped_disables(&table, &[], &setting(true, &["foo"]));
        assert_eq!(reports.len(), 1);
    }

    #[test]
    fn unscoped_is_silent_when_disabled_or_without_an_all_range() {
        let with_all = table(vec![("all", vec![range(1, 1, None)])]);
        assert!(unscoped_disables(&with_all, &[], &setting(false, &[])).is_empty());
        let without_all = table(vec![("foo", vec![range(1, 1, None)])]);
        assert!(unscoped_disables(&without_all, &[], &setting(true, &[])).is_empty());
    }

    #[test]
    fn unscoped_with_false_reports_comments_that_suppressed_an_excepted_rule() {
        let table = table(vec![("all", vec![range(1, 1, Some(5))])]);
        let warnings = [warning("foo", 2), warning("bar", 3), warning("foo", 4)];
        let reports = unscoped_disables(&table, &warnings, &setting(false, &["foo"]));
        assert_eq!(
            found(&reports),
            [("Configuration comment must be scoped", 1)]
        );

        let outside = unscoped_disables(&table, &[warning("foo", 9)], &setting(false, &["foo"]));
        assert!(outside.is_empty());
        let other_rule = unscoped_disables(&table, &[warning("bar", 2)], &setting(false, &["foo"]));
        assert!(other_rule.is_empty());
    }

    #[test]
    fn js_truthiness_follows_boolean_of_javascript() {
        for (value, expected) in [
            (json!(null), false),
            (json!(false), false),
            (json!(0), false),
            (json!(0.0), false),
            (json!(""), false),
            (json!(true), true),
            (json!(1), true),
            (json!("false"), true),
            (json!([]), true),
            (json!({}), true),
        ] {
            assert_eq!(js_truthy(&value), expected, "{value}");
        }
    }
}
