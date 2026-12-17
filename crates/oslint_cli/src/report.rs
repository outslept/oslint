//! Conversion from CLI lint results to formatter input.

use std::borrow::Cow;
use std::collections::HashMap;
use std::path::Path;

use oslint::{
    diagnostic::{EditInfo, StylelintWarning},
    format::{
        ColorChoice, Context, Entry, Fixable, FixedRule, Formatter, Item, ItemFix, RuleMetadata,
        Severity, Terminal, render,
    },
    project,
};

use super::FileReport;

/// What Stylelint reports as `ruleMetadata`: the rules that ran.
pub(super) fn rule_metadata_of(reports: &[FileReport]) -> HashMap<String, RuleMetadata> {
    reports
        .iter()
        .flat_map(|report| &report.rules)
        .map(|rule| {
            let fixable = if rule.fixable {
                Fixable::Yes
            } else {
                Fixable::No
            };
            (rule.name.clone(), RuleMetadata::new(&rule.name, fixable))
        })
        .collect()
}

fn warning_item<'a>(
    report: &'a FileReport,
    warning: &'a StylelintWarning,
    info: Option<&'a EditInfo>,
) -> Item<'a> {
    Item {
        line: Some(warning.line),
        column: Some(warning.column),
        end_line: Some(warning.end_line),
        end_column: Some(warning.end_column),
        fix: info.map(|info| ItemFix {
            range: info.range,
            text: &info.text,
        }),
        rule: Some(warning.rule),
        severity: Severity::from_name(warning.severity),
        text: Cow::Borrowed(&warning.text),
        url: project::custom_url(&report.rules, warning.rule),
    }
}

pub(super) fn format_report(
    cwd: &Path,
    reports: &[FileReport],
    formatter: Formatter,
    color: ColorChoice,
    terminal: &Terminal,
) -> String {
    let entries: Vec<Entry<'_>> = reports
        .iter()
        .map(|report| Entry {
            source: Some(&report.source),
            errored: report.errored,
            warnings: report
                .warnings
                .iter()
                .enumerate()
                .map(|(index, warning)| {
                    let info = report.edit_infos.get(index).and_then(Option::as_ref);
                    warning_item(report, warning, info)
                })
                .collect(),
            fixed_rules: report
                .fixed_rules
                .iter()
                .map(|(rule, count)| FixedRule {
                    rule,
                    count: *count,
                })
                .collect(),
            ignored: report.ignored,
            autofixed: report.autofixed,
            ..Entry::default()
        })
        .collect();
    let rule_metadata = rule_metadata_of(reports);
    let process_cwd = std::env::current_dir().unwrap_or_else(|_| cwd.to_path_buf());
    let mut ctx = Context::new(cwd, &process_cwd, *terminal, &rule_metadata);
    ctx.color = color;
    render(formatter, &entries, &ctx)
}
