#![allow(clippy::print_stdout, clippy::print_stderr)]

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use oslint::config::Config;
use oslint::diagnostic::Fix;
use oslint::rules::build_rules;
use oslint::{Syntax, lint_and_fix, lint_once};
use regex::Regex;
use serde::Deserialize;
use serde_json::Value;

const JS_FN_MARKER: &str = "__STX_JS_FUNCTION__";

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TestGroup {
    rule_name: String,
    config: Value,
    custom_syntax: Option<String>,
    #[serde(default)]
    fix: bool,
    #[serde(default)]
    compute_edit_info: bool,
    #[serde(default)]
    accept: Vec<AcceptCase>,
    #[serde(default)]
    reject: Vec<RejectCase>,
}

#[derive(Debug, Deserialize)]
struct AcceptCase {
    code: String,
    #[allow(dead_code)]
    description: Option<String>,
    #[serde(default)]
    skip: bool,
}

#[derive(Debug, Deserialize)]
struct RejectCase {
    code: String,
    #[allow(dead_code)]
    description: Option<String>,
    #[serde(default)]
    skip: bool,
    fixed: Option<String>,
    #[serde(default)]
    unfixable: bool,
    warnings: Vec<ExpectedWarning>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ExpectedWarning {
    message: Option<String>,
    line: Option<usize>,
    column: Option<usize>,
    end_line: Option<usize>,
    end_column: Option<usize>,
    edit_info: Option<ExpectedEditInfo>,
}

#[derive(Debug, Deserialize)]
struct ExpectedEditInfo {
    range: [u32; 2],
    text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum FailureKind {
    UnsupportedConfig,
    UnsupportedJsConfig,
    ParseErrorOnAccept,
    ParseErrorOnReject,
    UnexpectedWarning,
    WarningCount,
    Message,
    Span,
    Fix,
    EditInfo,
}

impl FailureKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::UnsupportedConfig => "UnsupportedConfig",
            Self::UnsupportedJsConfig => "UnsupportedJsConfig",
            Self::ParseErrorOnAccept => "ParseErrorOnAccept",
            Self::ParseErrorOnReject => "ParseErrorOnReject",
            Self::UnexpectedWarning => "UnexpectedWarning",
            Self::WarningCount => "WarningCount",
            Self::Message => "Message",
            Self::Span => "Span",
            Self::Fix => "Fix",
            Self::EditInfo => "EditInfo",
        }
    }
}

#[derive(Default)]
struct RuleStats {
    extracted: usize,
    strict_passed: usize,
    passed_with_parse_error: usize,
    failed: usize,
    skipped_syntax: usize,
    skipped_flag: usize,
    failures_by_kind: BTreeMap<FailureKind, usize>,
    details: Vec<String>,
}

impl RuleStats {
    fn record_failure(&mut self, kind: FailureKind, detail: String) {
        self.failed += 1;
        *self.failures_by_kind.entry(kind).or_insert(0) += 1;
        if self.details.len() < 15 {
            self.details.push(format!("[{}] {}", kind.as_str(), detail));
        }
    }
}

fn resolve_syntax(custom_syntax: Option<&str>) -> Option<Syntax> {
    match custom_syntax {
        None => Some(Syntax::Css),
        Some("postcss-scss") => Some(Syntax::Scss),
        Some("postcss-sass" | "sugarss") => Some(Syntax::Sass),
        Some("postcss-less") => Some(Syntax::Less),
        Some(_) => None,
    }
}

fn contains_js_function(val: &Value) -> bool {
    match val {
        Value::String(s) => s == JS_FN_MARKER,
        Value::Array(arr) => arr.iter().any(contains_js_function),
        Value::Object(map) => map.values().any(contains_js_function),
        _ => false,
    }
}

fn apply_single_fix(source: &str, fix: &Fix) -> String {
    let mut edits = fix.edits.clone();
    edits.sort_by(|a, b| {
        a.span
            .start
            .cmp(&b.span.start)
            .then_with(|| a.span.end.cmp(&b.span.end))
    });
    let mut out = String::with_capacity(source.len());
    let mut last_pos: u32 = 0;
    for edit in edits {
        if edit.span.start < last_pos {
            continue;
        }
        out.push_str(&source[last_pos as usize..edit.span.start as usize]);
        out.push_str(&edit.replacement);
        last_pos = edit.span.end;
    }
    out.push_str(&source[last_pos as usize..]);
    out
}

fn edit_info(source: &str, fix: &Fix) -> (u32, u32, String) {
    let fixed = apply_single_fix(source, fix);
    let original: Vec<u16> = source.encode_utf16().collect();
    let text: Vec<u16> = fixed.encode_utf16().collect();
    let mut start = original
        .iter()
        .zip(&text)
        .take_while(|(a, b)| a == b)
        .count();
    let mut text_start = start;
    let max_suffix = (original.len() - start).min(text.len() - start);
    let suffix = original
        .iter()
        .rev()
        .zip(text.iter().rev())
        .take(max_suffix)
        .take_while(|(a, b)| a == b)
        .count();
    let mut end = original.len() - suffix;
    let mut text_end = text.len() - suffix;
    if start == end {
        if start > 0 {
            start -= 1;
            text_start -= 1;
        } else if end < original.len() {
            end += 1;
            text_end += 1;
        }
    }
    (
        start as u32,
        end as u32,
        String::from_utf16_lossy(&text[text_start..text_end]),
    )
}

fn message_matches(actual: &str, expected: &str, rule_name: &str) -> bool {
    if actual == expected || actual == format!("{expected} ({rule_name})") {
        return true;
    }
    if expected.starts_with('/')
        && let Some(last_slash) = expected.rfind('/')
        && last_slash > 0
    {
        let pattern = &expected[1..last_slash];
        let flags = &expected[last_slash + 1..];
        let full_pattern = if flags.contains('i') {
            format!("(?i){pattern}")
        } else {
            pattern.to_string()
        };
        if let Ok(re) = Regex::new(&full_pattern) {
            return re.is_match(actual);
        }
    }
    false
}

fn run_group(group: &TestGroup, stats: &mut RuleStats) {
    stats.extracted += group.accept.len() + group.reject.len();

    let Some(syntax) = resolve_syntax(group.custom_syntax.as_deref()) else {
        for tc in &group.accept {
            if tc.skip {
                stats.skipped_flag += 1;
            } else {
                stats.skipped_syntax += 1;
            }
        }
        for tc in &group.reject {
            if tc.skip {
                stats.skipped_flag += 1;
            } else {
                stats.skipped_syntax += 1;
            }
        }
        return;
    };

    if contains_js_function(&group.config) {
        for tc in &group.accept {
            if tc.skip {
                stats.skipped_flag += 1;
            } else {
                stats.record_failure(
                    FailureKind::UnsupportedJsConfig,
                    format!("accept code={:?}, config={}", tc.code, group.config),
                );
            }
        }
        for tc in &group.reject {
            if tc.skip {
                stats.skipped_flag += 1;
            } else {
                stats.record_failure(
                    FailureKind::UnsupportedJsConfig,
                    format!("reject code={:?}, config={}", tc.code, group.config),
                );
            }
        }
        return;
    }

    let config_json = serde_json::json!({
        "rules": {
            &group.rule_name: &group.config
        }
    });

    let Ok(config) = Config::from_json_str(&config_json.to_string()) else {
        for tc in &group.accept {
            if tc.skip {
                stats.skipped_flag += 1;
            } else {
                stats.record_failure(
                    FailureKind::UnsupportedConfig,
                    format!("accept code={:?}, config={}", tc.code, group.config),
                );
            }
        }
        for tc in &group.reject {
            if tc.skip {
                stats.skipped_flag += 1;
            } else {
                stats.record_failure(
                    FailureKind::UnsupportedConfig,
                    format!("reject code={:?}, config={}", tc.code, group.config),
                );
            }
        }
        return;
    };

    let active_rules = build_rules(&config);
    let is_disabled_config = group.config.is_null() || group.config == Value::Bool(false);
    if active_rules.is_empty() && !is_disabled_config {
        for tc in &group.accept {
            if tc.skip {
                stats.skipped_flag += 1;
            } else {
                stats.record_failure(
                    FailureKind::UnsupportedConfig,
                    format!("accept code={:?}, config={}", tc.code, group.config),
                );
            }
        }
        for tc in &group.reject {
            if tc.skip {
                stats.skipped_flag += 1;
            } else {
                stats.record_failure(
                    FailureKind::UnsupportedConfig,
                    format!("reject code={:?}, config={}", tc.code, group.config),
                );
            }
        }
        return;
    }

    for tc in &group.accept {
        if tc.skip {
            stats.skipped_flag += 1;
            continue;
        }

        let pass = lint_once(&tc.code, syntax, &active_rules, false);
        if let Some(parse_err) = &pass.parse_error {
            stats.record_failure(
                FailureKind::ParseErrorOnAccept,
                format!("accept code={:?} -> {}", tc.code, parse_err.text),
            );
            continue;
        }
        if !pass.warnings.is_empty() {
            stats.record_failure(
                FailureKind::UnexpectedWarning,
                format!(
                    "accept code={:?}, config={} -> {:?}",
                    tc.code, group.config, pass.warnings[0].text
                ),
            );
            continue;
        }
        if group.fix {
            let (fixed, after) = lint_and_fix(&tc.code, syntax, &active_rules, false);
            if fixed != tc.code {
                stats.record_failure(
                    FailureKind::Fix,
                    format!("accept code={:?} mutated to {:?}", tc.code, fixed),
                );
                continue;
            }
            if let Some(err) = &after.parse_error {
                stats.record_failure(
                    FailureKind::Fix,
                    format!(
                        "accept code={:?} parse error after fix: {}",
                        tc.code, err.text
                    ),
                );
                continue;
            }
        }
        stats.strict_passed += 1;
    }

    for tc in &group.reject {
        if tc.skip {
            stats.skipped_flag += 1;
            continue;
        }

        let pass = lint_once(&tc.code, syntax, &active_rules, false);
        if pass.warnings.is_empty()
            && let Some(parse_err) = &pass.parse_error
        {
            stats.record_failure(
                FailureKind::ParseErrorOnReject,
                format!("reject code={:?} -> {}", tc.code, parse_err.text),
            );
            continue;
        }

        if pass.warnings.len() != tc.warnings.len() {
            stats.record_failure(
                FailureKind::WarningCount,
                format!(
                    "code={:?}, config={}: expected {}, got {}",
                    tc.code,
                    group.config,
                    tc.warnings.len(),
                    pass.warnings.len()
                ),
            );
            continue;
        }

        let mut case_failed = false;
        let mut edit_ranges: Vec<(u32, u32)> = Vec::new();
        for (actual, expected) in pass.warnings.iter().zip(&tc.warnings) {
            if let Some(exp_msg) = &expected.message {
                if exp_msg == JS_FN_MARKER {
                    stats.record_failure(
                        FailureKind::UnsupportedJsConfig,
                        format!("code={:?}: expected message is a JS function", tc.code),
                    );
                    case_failed = true;
                    break;
                }
                if !message_matches(&actual.text, exp_msg, &group.rule_name) {
                    stats.record_failure(
                        FailureKind::Message,
                        format!(
                            "code={:?}: expected {:?}, got {:?}",
                            tc.code, exp_msg, actual.text
                        ),
                    );
                    case_failed = true;
                    break;
                }
            }

            let line_ok = expected.line.is_none_or(|l| actual.line == l);
            let col_ok = expected.column.is_none_or(|c| actual.column == c);
            let end_line_ok = expected.end_line.is_none_or(|el| actual.end_line == el);
            let end_col_ok = expected.end_column.is_none_or(|ec| actual.end_column == ec);

            if !(line_ok && col_ok && end_line_ok && end_col_ok) {
                stats.record_failure(
                    FailureKind::Span,
                    format!(
                        "code={:?}: expected ({:?}:{:?}-{:?}:{:?}), got ({}:{}-{}:{})",
                        tc.code,
                        expected.line,
                        expected.column,
                        expected.end_line,
                        expected.end_column,
                        actual.line,
                        actual.column,
                        actual.end_line,
                        actual.end_column
                    ),
                );
                case_failed = true;
                break;
            }

            if group.compute_edit_info {
                let edit = actual
                    .fix
                    .as_ref()
                    .map(|fix| edit_info(&tc.code, fix))
                    .filter(|&(start, end, _)| {
                        !edit_ranges.iter().any(|&(s, e)| start < e && s < end)
                    });
                if let Some((start, end, _)) = edit {
                    edit_ranges.push((start, end));
                }
                let want = expected
                    .edit_info
                    .as_ref()
                    .map(|e| (e.range[0], e.range[1], e.text.clone()));
                if edit != want {
                    stats.record_failure(
                        FailureKind::EditInfo,
                        format!("code={:?}: expected {want:?}, got {edit:?}", tc.code),
                    );
                    case_failed = true;
                    break;
                }
            }
        }

        if case_failed {
            continue;
        }

        if group.fix {
            let (fixed, after) = lint_and_fix(&tc.code, syntax, &active_rules, false);
            if tc.unfixable {
                if fixed != tc.code {
                    stats.record_failure(
                        FailureKind::Fix,
                        format!("unfixable code={:?}: mutated to {:?}", tc.code, fixed),
                    );
                    continue;
                }
            } else {
                let Some(expected_fixed) = &tc.fixed else {
                    stats.record_failure(
                        FailureKind::Fix,
                        format!("code={:?}: missing expected 'fixed' string", tc.code),
                    );
                    continue;
                };
                if &fixed != expected_fixed {
                    stats.record_failure(
                        FailureKind::Fix,
                        format!(
                            "code={:?}: expected fixed={:?}, got {:?}",
                            tc.code, expected_fixed, fixed
                        ),
                    );
                    continue;
                }
                if fixed == tc.code {
                    stats.record_failure(
                        FailureKind::Fix,
                        format!("code={:?}: expected a fix, but code is unchanged", tc.code),
                    );
                    continue;
                }
                if pass.parse_error.is_none()
                    && let Some(err) = &after.parse_error
                {
                    stats.record_failure(
                        FailureKind::Fix,
                        format!(
                            "code={:?}: autofix produced unparsable code {:?} ({})",
                            tc.code, fixed, err.text
                        ),
                    );
                    continue;
                }
            }
        }

        if pass.parse_error.is_some() {
            stats.passed_with_parse_error += 1;
        } else {
            stats.strict_passed += 1;
        }
    }
}

#[test]
#[ignore = "Run manually: cargo test --test conformance -- --ignored --nocapture"]
fn stylelint_conformance_suite() {
    let fixtures_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/stylelint");
    if !fixtures_dir.exists() {
        eprintln!(
            "Directory {:?} not found. Run: node scripts/extract-stylelint-tests.mjs <path-to-stylelint>",
            fixtures_dir
        );
        return;
    }

    let rule_filter = std::env::var("RULE").ok();
    let verbose = std::env::var("VERBOSE").is_ok() || rule_filter.is_some();

    let mut entries: Vec<_> = fs::read_dir(&fixtures_dir)
        .expect("failed to read fixtures/stylelint")
        .filter_map(Result::ok)
        .filter(|e| e.path().extension().is_some_and(|ext| ext == "json"))
        .collect();
    entries.sort_by_key(fs::DirEntry::file_name);

    let mut total_extracted = 0usize;
    let mut total_strict_passed = 0usize;
    let mut total_passed_with_parse_error = 0usize;
    let mut total_failed = 0usize;
    let mut total_skipped_syntax = 0usize;
    let mut total_skipped_flag = 0usize;
    let mut strict_perfect_rules = 0usize;
    let mut total_rules = 0usize;
    let mut global_failures: BTreeMap<FailureKind, usize> = BTreeMap::new();
    let mut per_rule_summary = Vec::new();

    for entry in entries {
        let path = entry.path();
        let rule_name = path.file_stem().unwrap().to_string_lossy().into_owned();
        if let Some(filter) = &rule_filter
            && !rule_name.contains(filter)
        {
            continue;
        }

        let content = fs::read_to_string(&path).expect("failed to read fixture file");
        let groups: Vec<TestGroup> =
            serde_json::from_str(&content).expect("failed to parse fixture JSON");

        let mut stats = RuleStats::default();
        for group in &groups {
            run_group(group, &mut stats);
        }

        assert_eq!(
            stats.extracted,
            stats.strict_passed
                + stats.passed_with_parse_error
                + stats.failed
                + stats.skipped_syntax
                + stats.skipped_flag,
            "case accounting mismatch for rule {rule_name}"
        );

        total_rules += 1;
        total_extracted += stats.extracted;
        total_strict_passed += stats.strict_passed;
        total_passed_with_parse_error += stats.passed_with_parse_error;
        total_failed += stats.failed;
        total_skipped_syntax += stats.skipped_syntax;
        total_skipped_flag += stats.skipped_flag;

        if stats.failed == 0 && stats.passed_with_parse_error == 0 && stats.strict_passed > 0 {
            strict_perfect_rules += 1;
        }
        for (&kind, &count) in &stats.failures_by_kind {
            *global_failures.entry(kind).or_insert(0) += count;
        }

        per_rule_summary.push((rule_name, stats));
    }

    println!("\n================================================================================");
    println!("                         STYLELINT CONFORMANCE REPORT");
    println!("================================================================================");
    for (rule_name, stats) in &per_rule_summary {
        let evaluated = stats.strict_passed + stats.passed_with_parse_error + stats.failed;
        if evaluated == 0 {
            continue;
        }
        let strict_pct = (stats.strict_passed as f64 / evaluated as f64) * 100.0;
        let status = if stats.failed == 0 && stats.passed_with_parse_error == 0 {
            "OK  "
        } else if stats.failed == 0 {
            "PERR"
        } else {
            "DIFF"
        };
        let extra = if stats.passed_with_parse_error > 0 {
            format!(" (+{} parse-err)", stats.passed_with_parse_error)
        } else {
            String::new()
        };
        println!(
            "[{status}] {:<46} {:>5}/{:<5} ({:>5.1}%){extra}",
            rule_name, stats.strict_passed, evaluated, strict_pct
        );
        if verbose && !stats.details.is_empty() {
            for detail in &stats.details {
                println!("       - {detail}");
            }
        }
    }

    let total_evaluated = total_strict_passed + total_passed_with_parse_error + total_failed;
    let total_skipped = total_skipped_syntax + total_skipped_flag;
    let strict_pct = if total_evaluated > 0 {
        (total_strict_passed as f64 / total_evaluated as f64) * 100.0
    } else {
        0.0
    };
    let lenient_pct = if total_evaluated > 0 {
        ((total_strict_passed + total_passed_with_parse_error) as f64 / total_evaluated as f64)
            * 100.0
    } else {
        0.0
    };

    assert_eq!(
        total_extracted,
        total_strict_passed + total_passed_with_parse_error + total_failed + total_skipped,
        "global case accounting mismatch"
    );

    println!("--------------------------------------------------------------------------------");
    println!("Rules with 100% strict pass rate:  {strict_perfect_rules}/{total_rules}");
    println!(
        "Strict pass rate (no parse err):   {total_strict_passed}/{total_evaluated} ({strict_pct:.2}%)"
    );
    println!(
        "Rule output match (incl. PERR):    {}/{total_evaluated} ({lenient_pct:.2}%)",
        total_strict_passed + total_passed_with_parse_error
    );
    println!("\nCase accounting balance:");
    println!("  Total extracted from Stylelint:  {total_extracted:>6}");
    println!("  = Strict Passed:                 {total_strict_passed:>6}");
    println!("  + PassedWithParseError (reject): {total_passed_with_parse_error:>6}");
    println!("  + Failed:                        {total_failed:>6}");
    println!("  + Skipped (customSyntax):        {total_skipped_syntax:>6}");
    println!("  + Skipped (test.skip flag):      {total_skipped_flag:>6}");
    if !global_failures.is_empty() {
        println!("\nFailures by category:");
        for (kind, count) in &global_failures {
            println!("  {:<32} {:>6}", kind.as_str(), count);
        }
    }
    println!("================================================================================\n");
}
