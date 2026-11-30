//! Port of Stylelint's `assignDisabledRanges` + `isDisabledOnLine`, extended with
//! custom `configurationComment`, usage tracking, and `report*Disables` diagnostics.

use std::{cell::Cell, collections::HashSet};

use oxc_css_parser::{
    Span,
    token::{Comment, CommentKind},
};

use crate::{
    config::DisableReportSetting,
    diagnostic::{Diagnostic, Severity},
    line_index::LineIndex,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Range {
    start: usize,
    end: Option<usize>,
}

/// Command kind of a parsed disable comment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisableCommand {
    Disable,
    DisableLine,
    DisableNextLine,
}

impl DisableCommand {
    /// Returns the Stylelint command suffix.
    #[inline]
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Disable => "disable",
            Self::DisableLine => "disable-line",
            Self::DisableNextLine => "disable-next-line",
        }
    }
}

/// Metadata for a single rule (or `all`) entry inside a disable comment.
#[derive(Debug, Clone)]
pub struct DisableDirectiveEntry {
    /// Byte span of the comment that introduced this directive.
    pub span: Span,
    /// Directive command kind.
    pub command: DisableCommand,
    /// Scoped rule name, or `None` when the directive applies to `all` rules.
    pub rule: Option<String>,
    /// 1-based starting line where suppression begins.
    pub start_line: usize,
    /// 1-based ending line where suppression ends (`None` until closed or EOF).
    pub end_line: Cell<Option<usize>>,
    /// Whether the comment included a non-empty `-- description`.
    pub has_description: bool,
    /// Set to `true` when at least one diagnostic is suppressed by this directive.
    pub used: Cell<bool>,
}

/// Configuration for reporting disable-comment violations (`report*Disables`).
#[derive(Debug, Clone)]
pub struct DisableReportConfig<'a> {
    pub needless: Option<&'a DisableReportSetting>,
    pub invalid_scope: Option<&'a DisableReportSetting>,
    pub descriptionless: Option<&'a DisableReportSetting>,
    pub unscoped: Option<&'a DisableReportSetting>,
    /// Set of rule names enabled in the current configuration (used by `reportInvalidScopeDisables`).
    pub enabled_rules: &'a HashSet<String>,
    /// Set of rule names that have `reportDisables: true` in their secondary options.
    pub report_disables_rules: &'a HashSet<String>,
}

/// Disabled ranges keyed by rule name; `None` is the `all` entry and is always first.
#[derive(Debug, Default)]
pub struct DisableDirectives {
    ranges: Vec<(Option<String>, Vec<Range>)>,
    directives: Vec<DisableDirectiveEntry>,
    ignore_disables: bool,
}

impl DisableDirectives {
    /// Parses disable directives using the default `"stylelint"` / `"oslint"` comment prefixes.
    #[must_use]
    pub fn parse(comments: &[Comment<'_>], source: &str, line_index: &LineIndex) -> Self {
        Self::parse_with_options(comments, source, line_index, None, false)
    }

    /// Parses disable directives with an optional custom `configurationComment` prefix
    /// and `ignoreDisables` flag.
    #[must_use]
    pub fn parse_with_options(
        comments: &[Comment<'_>],
        source: &str,
        line_index: &LineIndex,
        configuration_comment: Option<&str>,
        ignore_disables: bool,
    ) -> Self {
        let mut this = Self {
            ranges: vec![(None, Vec::new())],
            directives: Vec::new(),
            ignore_disables,
        };
        let custom_prefix = configuration_comment.filter(|s| !s.is_empty());
        let line = |offset: u32| line_index.line_col(source, offset).0;
        let mut i = 0;

        while i < comments.len() {
            let c = &comments[i];
            let mut text = c.content.trim().to_string();
            let start_line = line(c.span.start);
            let mut end_line = line(c.span.end.saturating_sub(1));
            let mut span = c.span;
            i += 1;

            // Merge a `//` directive with the following `//` lines of its multi-line description.
            if c.kind == CommentKind::Line
                && is_config_comment_with_prefix(&text, custom_prefix)
                && let Some(next) = comments.get(i)
                && next.kind == CommentKind::Line
                && adjacent(source, c, next)
                && (text.contains("--") || next.content.trim().starts_with("--"))
            {
                let mut prev = c;
                while let Some(cur) = comments.get(i) {
                    let cur_line = line(cur.span.end.saturating_sub(1));
                    if cur.kind != CommentKind::Line
                        || is_config_comment_with_prefix(cur.content.trim(), custom_prefix)
                        || !adjacent(source, prev, cur)
                        || cur_line != end_line + 1
                    {
                        break;
                    }
                    text.push('\n');
                    text.push_str(cur.content.trim());
                    end_line = cur_line;
                    span.end = cur.span.end;
                    prev = cur;
                    i += 1;
                }
            }
            this.check_comment(&text, span, start_line, end_line, custom_prefix);
        }
        this
    }

    fn check_comment(
        &mut self,
        text: &str,
        span: Span,
        start_line: usize,
        end_line: usize,
        custom_prefix: Option<&str>,
    ) {
        let Some((command, rest)) = split_command_with_prefix(text, custom_prefix) else {
            return;
        };
        let has_description = rest
            .split_once("--")
            .is_some_and(|(_, desc)| !desc.trim().is_empty());
        let rules = rule_list(rest);

        match command {
            "disable-line" => {
                for r in rules {
                    self.record_directive(
                        span,
                        DisableCommand::DisableLine,
                        r,
                        start_line,
                        Some(start_line),
                        has_description,
                    );
                    self.disable_line(start_line, r);
                }
            }
            "disable-next-line" => {
                let target_line = end_line + 1;
                for r in rules {
                    self.record_directive(
                        span,
                        DisableCommand::DisableNextLine,
                        r,
                        target_line,
                        Some(target_line),
                        has_description,
                    );
                    self.disable_line(target_line, r);
                }
            }
            "disable" => {
                for r in rules {
                    self.record_directive(
                        span,
                        DisableCommand::Disable,
                        r,
                        start_line,
                        None,
                        has_description,
                    );
                    self.disable(start_line, r);
                }
            }
            _ => {
                for r in rules {
                    self.enable(end_line, r);
                }
            }
        }
    }

    fn record_directive(
        &mut self,
        span: Span,
        command: DisableCommand,
        rule: Option<&str>,
        start_line: usize,
        end_line: Option<usize>,
        has_description: bool,
    ) {
        self.directives.push(DisableDirectiveEntry {
            span,
            command,
            rule: rule.map(str::to_owned),
            start_line,
            end_line: Cell::new(end_line),
            has_description,
            used: Cell::new(false),
        });
    }

    // shortcut: Stylelint throws on invalid sequences ("already disabled", "not disabled");
    // STX ignores the offending command.
    fn disable_line(&mut self, line: usize, rule: Option<&str>) {
        if self.is_disabled(None) {
            return;
        }
        match rule {
            None => {
                for idx in 0..self.ranges.len() {
                    if !last_open(&self.ranges[idx].1) {
                        self.ranges[idx].1.push(Range {
                            start: line,
                            end: Some(line),
                        });
                    }
                }
            }
            Some(name) if !self.is_disabled(Some(name)) => {
                self.entry(name).push(Range {
                    start: line,
                    end: Some(line),
                });
            }
            Some(_) => {}
        }
    }

    fn disable(&mut self, line: usize, rule: Option<&str>) {
        if self.is_disabled(rule) {
            return;
        }
        match rule {
            None => self.ranges.iter_mut().for_each(|(_, r)| {
                r.push(Range {
                    start: line,
                    end: None,
                })
            }),
            Some(name) => self.entry(name).push(Range {
                start: line,
                end: None,
            }),
        }
    }

    fn enable(&mut self, line: usize, rule: Option<&str>) {
        let Some(name) = rule else {
            for (_, ranges) in &mut self.ranges {
                if let Some(last) = ranges.last_mut().filter(|r| r.end.is_none()) {
                    last.end = Some(line);
                }
            }
            for entry in self.directives.iter().rev() {
                if entry.command == DisableCommand::Disable && entry.end_line.get().is_none() {
                    entry.end_line.set(Some(line));
                }
            }
            return;
        };
        if self.is_disabled(None) && self.position(name).is_none() {
            let copy = self.ranges[0].1.clone();
            self.ranges.push((Some(name.to_string()), copy));
        } else if !self.is_disabled(Some(name)) {
            return;
        }
        if let Some(last) = self.entry(name).last_mut() {
            last.end = Some(line);
        }
        for entry in self.directives.iter().rev() {
            if entry.command == DisableCommand::Disable
                && entry.end_line.get().is_none()
                && (entry.rule.as_deref() == Some(name) || entry.rule.is_none())
            {
                entry.end_line.set(Some(line));
                break;
            }
        }
    }

    fn position(&self, name: &str) -> Option<usize> {
        self.ranges
            .iter()
            .position(|(n, _)| n.as_deref() == Some(name))
    }

    /// Ranges of `name`, created from a copy of the `all` ranges on first use.
    fn entry(&mut self, name: &str) -> &mut Vec<Range> {
        let idx = self.position(name).unwrap_or_else(|| {
            let copy = self.ranges[0].1.clone();
            self.ranges.push((Some(name.to_string()), copy));
            self.ranges.len() - 1
        });
        &mut self.ranges[idx].1
    }

    fn is_disabled(&self, rule: Option<&str>) -> bool {
        let ranges = match rule {
            None => Some(&self.ranges[0].1),
            Some(name) => self.position(name).map(|i| &self.ranges[i].1),
        };
        ranges.is_some_and(|r| last_open(r))
    }

    /// Returns `true` if `rule_name` is suppressed at 1-based `line`, marking matching
    /// directive entries as used.
    pub fn is_suppressed(&self, rule_name: &str, line: usize) -> bool {
        if self.ignore_disables {
            return false;
        }
        let ranges = self
            .position(rule_name)
            .map_or(&self.ranges[0].1, |i| &self.ranges[i].1);
        let suppressed = ranges
            .iter()
            .any(|r| r.start <= line && r.end.is_none_or(|end| end >= line));

        if suppressed {
            for entry in &self.directives {
                let matches_rule = entry.rule.is_none() || entry.rule.as_deref() == Some(rule_name);
                let in_line_range =
                    entry.start_line <= line && entry.end_line.get().is_none_or(|end| end >= line);
                if matches_rule && in_line_range {
                    entry.used.set(true);
                }
            }
        }

        suppressed
    }

    /// Returns all parsed disable directive entries in source order.
    #[inline]
    #[must_use]
    pub fn directives(&self) -> &[DisableDirectiveEntry] {
        &self.directives
    }

    /// Evaluates Stylelint's `reportNeedlessDisables`, `reportInvalidScopeDisables`,
    /// `reportDescriptionlessDisables`, `reportUnscopedDisables`, and per-rule `reportDisables`.
    #[must_use]
    pub fn collect_disable_diagnostics(
        &self,
        report_cfg: &DisableReportConfig<'_>,
    ) -> Vec<Diagnostic> {
        let mut out = Vec::new();

        for entry in &self.directives {
            let rule_key = entry.rule.as_deref().unwrap_or("all");

            // 1. Per-rule `reportDisables: true`
            if let Some(rule_name) = entry.rule.as_deref()
                && report_cfg.report_disables_rules.contains(rule_name)
            {
                out.push(Diagnostic {
                    rule: "--report-disables",
                    severity: Severity::Error,
                    span: entry.span,
                    message: format!("Rule \"{rule_name}\" may not be disabled"),
                    fix: None,
                });
            }

            // 2. `reportUnscopedDisables`
            if entry.rule.is_none()
                && let Some(setting) = report_cfg.unscoped
                && setting.should_report_rule("all")
            {
                out.push(Diagnostic {
                    rule: "--report-unscoped-disables",
                    severity: setting.severity,
                    span: entry.span,
                    message: "Configuration comment must be scoped to a rule".to_string(),
                    fix: None,
                });
            }

            // 3. `reportDescriptionlessDisables`
            if !entry.has_description
                && let Some(setting) = report_cfg.descriptionless
                && setting.should_report_rule(rule_key)
            {
                out.push(Diagnostic {
                    rule: "--report-descriptionless-disables",
                    severity: setting.severity,
                    span: entry.span,
                    message: format!("Disable for \"{rule_key}\" is missing a description"),
                    fix: None,
                });
            }

            // 4. `reportInvalidScopeDisables`
            if let Some(rule_name) = entry.rule.as_deref()
                && let Some(setting) = report_cfg.invalid_scope
                && setting.should_report_rule(rule_name)
                && !report_cfg.enabled_rules.contains(rule_name)
            {
                out.push(Diagnostic {
                    rule: "--report-invalid-scope-disables",
                    severity: setting.severity,
                    span: entry.span,
                    message: format!("Rule \"{rule_name}\" isn't enabled"),
                    fix: None,
                });
            }

            // 5. `reportNeedlessDisables`
            if !entry.used.get()
                && let Some(setting) = report_cfg.needless
                && setting.should_report_rule(rule_key)
            {
                out.push(Diagnostic {
                    rule: "--report-needless-disables",
                    severity: setting.severity,
                    span: entry.span,
                    message: format!("Needless disable for \"{rule_key}\""),
                    fix: None,
                });
            }
        }

        out
    }
}

fn last_open(ranges: &[Range]) -> bool {
    ranges.last().is_some_and(|r| r.end.is_none())
}

fn adjacent(source: &str, a: &Comment<'_>, b: &Comment<'_>) -> bool {
    source
        .get(a.span.end as usize..b.span.start as usize)
        .is_some_and(|gap| gap.trim().is_empty())
}

fn is_config_comment_with_prefix(text: &str, custom_prefix: Option<&str>) -> bool {
    split_command_with_prefix(text, custom_prefix).is_some()
}

fn split_command_with_prefix<'a>(
    text: &'a str,
    custom_prefix: Option<&str>,
) -> Option<(&'static str, &'a str)> {
    let rest = if let Some(prefix) = custom_prefix {
        text.strip_prefix(prefix)?.strip_prefix('-')?
    } else {
        text.strip_prefix("stylelint-")
            .or_else(|| text.strip_prefix("oslint-"))?
    };
    ["disable-next-line", "disable-line", "disable", "enable"]
        .into_iter()
        .find_map(|cmd| {
            let after = rest.strip_prefix(cmd)?;
            (after.is_empty() || after.starts_with(char::is_whitespace)).then_some((cmd, after))
        })
}

/// Rule names before the `--` description; an empty list means all rules (`None`).
fn rule_list(rest: &str) -> Vec<Option<&str>> {
    let list = rest.split("--").next().unwrap_or("");
    let rules: Vec<_> = list
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| (s != "all").then_some(s))
        .collect();
    if rules.is_empty() { vec![None] } else { rules }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxc_css_parser::{Allocator, ParserBuilder, Syntax, ast::Stylesheet};
    use serde_json::json;

    type Expected<'a> = &'a [(&'a str, &'a [(usize, Option<usize>)])];

    fn parse(source: &str, syntax: Syntax) -> DisableDirectives {
        let alloc = Allocator::default();
        let mut parser = ParserBuilder::new(&alloc, source)
            .syntax(syntax)
            .comments()
            .build();
        let _ = parser.parse::<Stylesheet>();
        DisableDirectives::parse(parser.comments(), source, &LineIndex::new(source))
    }

    fn check_with(syntax: Syntax, source: &str, expected: Expected<'_>) {
        let actual: Vec<_> = parse(source, syntax)
            .ranges
            .into_iter()
            .map(|(name, ranges)| {
                let name = name.unwrap_or_else(|| "all".into());
                (
                    name,
                    ranges
                        .into_iter()
                        .map(|r| (r.start, r.end))
                        .collect::<Vec<_>>(),
                )
            })
            .collect();
        let expected: Vec<_> = expected
            .iter()
            .map(|(name, ranges)| (name.to_string(), ranges.to_vec()))
            .collect();
        assert_eq!(actual, expected, "source:\n{source}");
    }

    fn check(source: &str, expected: Expected<'_>) {
        check_with(Syntax::Css, source, expected);
    }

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
    fn invalid_sequences_are_ignored() {
        check(
            "a {} /* stylelint-disable-line block-no-empty */\n/* stylelint-enable */",
            &[("all", &[]), ("block-no-empty", &[(1, Some(1))])],
        );
        check(
            "/* stylelint-disable */\na {} /* stylelint-disable-line */",
            &[("all", &[(1, None)])],
        );
        check(
            "/* stylelint-disable */\na {} /* stylelint-disable-line foo */",
            &[("all", &[(1, None)])],
        );
        check(
            "/* stylelint-disable foo */\na {} /* stylelint-disable-line foo */",
            &[("all", &[]), ("foo", &[(1, None)])],
        );
        check(
            "/* stylelint-disable */ /* stylelint-disable */",
            &[("all", &[(1, None)])],
        );
        check(
            "/* stylelint-disable foo */ /* stylelint-disable foo*/",
            &[("all", &[]), ("foo", &[(1, None)])],
        );
        check("/* stylelint-enable */", &[("all", &[])]);
        check("/* stylelint-enable foo */", &[("all", &[])]);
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
    fn stx_prefix_and_all_keyword() {
        check(
            "/* oslint-disable-line foo */",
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

    #[test]
    fn suppression_lookup() {
        let d = parse(
            "/* stylelint-disable */\na {}\n/* stylelint-enable foo */\nb {}\n/* stylelint-enable */\nc {}",
            Syntax::Css,
        );
        assert!(d.is_suppressed("bar", 2) && d.is_suppressed("bar", 5));
        assert!(!d.is_suppressed("bar", 6));
        assert!(d.is_suppressed("foo", 2) && d.is_suppressed("foo", 3));
        assert!(!d.is_suppressed("foo", 4));
        let d = parse("a {} /* stylelint-disable-line foo */\nb {}", Syntax::Css);
        assert!(d.is_suppressed("foo", 1));
        assert!(!d.is_suppressed("foo", 2) && !d.is_suppressed("bar", 1));
    }

    #[test]
    fn custom_configuration_comment_and_disable_reporting() {
        let source = "/* my-lint-disable-next-line block-no-empty, unknown-rule */\na {}\n/* my-lint-disable -- has description */\nb { color: red; }\n";
        let alloc = Allocator::default();
        let mut parser = ParserBuilder::new(&alloc, source)
            .syntax(Syntax::Css)
            .comments()
            .build();
        let _ = parser.parse::<Stylesheet>();
        let d = DisableDirectives::parse_with_options(
            parser.comments(),
            source,
            &LineIndex::new(source),
            Some("my-lint"),
            false,
        );

        // `block-no-empty` is suppressed on line 2 (marks that entry as used)
        assert!(d.is_suppressed("block-no-empty", 2));

        let enabled_rules: HashSet<String> = ["block-no-empty".to_string()].into_iter().collect();
        let report_disables_rules: HashSet<String> = HashSet::new();
        let setting =
            DisableReportSetting::from_json_value(&json!(true), Severity::Warning).unwrap();

        let diags = d.collect_disable_diagnostics(&DisableReportConfig {
            needless: Some(&setting),
            invalid_scope: Some(&setting),
            descriptionless: Some(&setting),
            unscoped: Some(&setting),
            enabled_rules: &enabled_rules,
            report_disables_rules: &report_disables_rules,
        });

        let rules_reported: Vec<&str> = diags.iter().map(|diag| diag.rule).collect();
        assert!(rules_reported.contains(&"--report-invalid-scope-disables"));
        assert!(rules_reported.contains(&"--report-needless-disables"));
        assert!(rules_reported.contains(&"--report-descriptionless-disables"));
        assert!(rules_reported.contains(&"--report-unscoped-disables"));
    }
}
