//! Stylelint conformance runner and snapshot ratchet for `oslint`.
//!
//! Evaluates extracted Stylelint rule test suites against `oslint` across all
//! supported syntaxes (`css`, `scss`, `sass`, `less`), isolating panics per
//! test case and writing deterministic snapshot files under
//! `tasks/conformance/snapshots/`:
//!
//! - `summary.snap`  — global metrics, per-syntax breakdown, failure kind
//!                     distribution, and per-rule conformance table.
//! - `failures.snap` — one-line-per-case ledger of every failing or panicking
//!                     test case with canonical coordinates for `git diff`.
//!
//! ```text
//! cargo run --release -p oslint-conformance                  # full run, write snapshots
//! cargo run --release -p oslint-conformance -- --check       # CI mode: verify snapshots match
//! cargo run --release -p oslint-conformance -- color -v      # filter rules & print failures
//! cargo run --release -p oslint-conformance -- --sync        # fetch pinned stylelint & extract
//! cargo run --release -p oslint-conformance -- --clean       # remove cloned upstream repo
//! ```

#![allow(clippy::print_stdout, clippy::print_stderr)]

use std::any::Any;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::io;
use std::panic::{self, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use clap::Parser;
use oslint::config::Config;
use oslint::diagnostic::Fix;
use oslint::rules::{ConfiguredRule, build_rules};
use oslint::{Syntax, lint_and_fix, lint_once};
use regex::Regex;
use serde::Deserialize;
use serde_json::Value;

/// Pinned upstream Stylelint repository and commit SHA.
/// Bump deliberately when updating the conformance corpus.
const STYLELINT_REPO_URL: &str = "https://github.com/stylelint/stylelint.git";
const STYLELINT_SHA: &str = "b42fb68828fb4badf5fb8f17c100cd92f98f46c9";

/// Marker emitted by `extract-stylelint-tests.mjs` when a test configuration
/// or message expectation is a dynamic JavaScript function.
const JS_FN_MARKER: &str = "__oslint_JS_FUNCTION__";

/// Stack size (64 MiB) for the conformance worker thread so deeply nested CSS
/// fixtures do not overflow the default stack on Windows (1 MiB) or Linux (8 MiB).
const WORKER_STACK_SIZE: usize = 64 * 1024 * 1024;

/// Maximum character length for single-line CSS previews in `failures.snap`.
const MAX_CODE_PREVIEW_CHARS: usize = 100;

#[derive(Parser, Debug)]
#[command(
    name = "oslint-conformance",
    about = "Stylelint conformance suite runner"
)]
struct Cli {
    /// Filter rules by substring (e.g. `color`, `block-no-empty`).
    /// Partial runs print to stdout and leave snapshot files untouched.
    filters: Vec<String>,

    /// Print individual failure records to stdout.
    /// Automatically enabled when rule filters are provided.
    #[arg(short, long)]
    verbose: bool,

    /// Verify that generated snapshots match `tasks/conformance/snapshots/*.snap`
    /// and that zero panics occurred. Returns non-zero exit code on mismatch.
    #[arg(long)]
    check: bool,

    /// Clone/fetch upstream Stylelint at the pinned SHA and re-run the extractor.
    #[arg(long)]
    sync: bool,

    /// Only clone/update upstream Stylelint to `tasks/conformance/repos/stylelint`.
    #[arg(long)]
    clone: bool,

    /// Remove `tasks/conformance/repos`.
    #[arg(long)]
    clean: bool,
}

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
    Panic,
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
            Self::Panic => "Panic",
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

/// Syntax bucket used for per-syntax accounting. Includes `Unsupported` so the
/// sum across syntax buckets always equals the global total.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SyntaxSlot {
    Supported(Syntax),
    Unsupported,
}

impl SyntaxSlot {
    fn as_str(self) -> &'static str {
        match self {
            Self::Supported(Syntax::Css) => "css",
            Self::Supported(Syntax::Scss) => "scss",
            Self::Supported(Syntax::Sass) => "sass",
            Self::Supported(Syntax::Less) => "less",
            Self::Unsupported => "other",
        }
    }
}

/// Case accounting counters.
///
/// Mathematical invariant:
/// `extracted == strict + perr + failed + panic + skip_syntax + skip_flag`
#[derive(Default, Debug, Clone, PartialEq, Eq)]
struct Tally {
    extracted: usize,
    strict: usize,
    perr: usize,
    failed: usize,
    panic: usize,
    skip_syntax: usize,
    skip_flag: usize,
}

impl Tally {
    fn evaluated(&self) -> usize {
        self.strict + self.perr + self.failed + self.panic
    }

    fn skipped(&self) -> usize {
        self.skip_syntax + self.skip_flag
    }

    fn accounted(&self) -> usize {
        self.evaluated() + self.skipped()
    }

    fn strict_pct(&self) -> f64 {
        let eval = self.evaluated();
        if eval == 0 {
            0.0
        } else {
            (self.strict as f64 / eval as f64) * 100.0
        }
    }

    fn lenient_pct(&self) -> f64 {
        let eval = self.evaluated();
        if eval == 0 {
            0.0
        } else {
            ((self.strict + self.perr) as f64 / eval as f64) * 100.0
        }
    }

    fn add(&mut self, other: &Self) {
        self.extracted += other.extracted;
        self.strict += other.strict;
        self.perr += other.perr;
        self.failed += other.failed;
        self.panic += other.panic;
        self.skip_syntax += other.skip_syntax;
        self.skip_flag += other.skip_flag;
    }

    fn assert_balanced(&self, context: &str) {
        assert_eq!(
            self.extracted,
            self.accounted(),
            "case accounting mismatch in {context}: extracted={}, accounted={} \
             (strict={}, perr={}, failed={}, panic={}, skip_syntax={}, skip_flag={})",
            self.extracted,
            self.accounted(),
            self.strict,
            self.perr,
            self.failed,
            self.panic,
            self.skip_syntax,
            self.skip_flag,
        );
    }
}

#[derive(Default, Debug, Clone)]
struct BySyntax {
    css: Tally,
    scss: Tally,
    sass: Tally,
    less: Tally,
    unsupported: Tally,
}

impl BySyntax {
    fn slot_mut(&mut self, slot: SyntaxSlot) -> &mut Tally {
        match slot {
            SyntaxSlot::Supported(Syntax::Css) => &mut self.css,
            SyntaxSlot::Supported(Syntax::Scss) => &mut self.scss,
            SyntaxSlot::Supported(Syntax::Sass) => &mut self.sass,
            SyntaxSlot::Supported(Syntax::Less) => &mut self.less,
            SyntaxSlot::Unsupported => &mut self.unsupported,
        }
    }

    fn add(&mut self, other: &Self) {
        self.css.add(&other.css);
        self.scss.add(&other.scss);
        self.sass.add(&other.sass);
        self.less.add(&other.less);
        self.unsupported.add(&other.unsupported);
    }

    fn total(&self) -> Tally {
        let mut sum = Tally::default();
        sum.add(&self.css);
        sum.add(&self.scss);
        sum.add(&self.sass);
        sum.add(&self.less);
        sum.add(&self.unsupported);
        sum
    }
}

/// A single failing or panicking test case with canonical coordinates.
#[derive(Debug, Clone)]
struct FailureRecord {
    kind: FailureKind,
    /// Canonical coordinate: `<rule>[g<group_idx>.<accept|reject>#<case_idx>]`
    coord: String,
    syntax: &'static str,
    detail: String,
    code_preview: String,
}

#[derive(Default)]
struct RuleReport {
    rule_name: String,
    tally: Tally,
    by_syntax: BySyntax,
    failures_by_kind: BTreeMap<FailureKind, usize>,
    failures: Vec<FailureRecord>,
}

impl RuleReport {
    fn new(rule_name: String) -> Self {
        Self {
            rule_name,
            ..Self::default()
        }
    }

    fn status_tag(&self) -> &'static str {
        if self.tally.panic > 0 {
            "PANIC"
        } else if self.tally.evaluated() == 0 {
            "SKIP "
        } else if self.tally.failed == 0 && self.tally.perr == 0 {
            "PASS "
        } else if self.tally.failed == 0 {
            "PERR "
        } else {
            "FAIL "
        }
    }

    fn record_skip_flag(&mut self, slot: SyntaxSlot) {
        self.tally.skip_flag += 1;
        self.by_syntax.slot_mut(slot).skip_flag += 1;
    }

    fn record_skip_syntax(&mut self, slot: SyntaxSlot) {
        self.tally.skip_syntax += 1;
        self.by_syntax.slot_mut(slot).skip_syntax += 1;
    }

    fn record_strict_pass(&mut self, slot: SyntaxSlot) {
        self.tally.strict += 1;
        self.by_syntax.slot_mut(slot).strict += 1;
    }

    fn record_perr_pass(&mut self, slot: SyntaxSlot) {
        self.tally.perr += 1;
        self.by_syntax.slot_mut(slot).perr += 1;
    }

    fn record_failure(
        &mut self,
        slot: SyntaxSlot,
        kind: FailureKind,
        coord: String,
        code: &str,
        detail: String,
    ) {
        if kind == FailureKind::Panic {
            self.tally.panic += 1;
            self.by_syntax.slot_mut(slot).panic += 1;
        } else {
            self.tally.failed += 1;
            self.by_syntax.slot_mut(slot).failed += 1;
        }
        *self.failures_by_kind.entry(kind).or_insert(0) += 1;
        self.failures.push(FailureRecord {
            kind,
            coord,
            syntax: slot.as_str(),
            detail,
            code_preview: sanitize_code_preview(code),
        });
    }
}

enum CaseOutcome {
    StrictPass,
    PassWithParseError,
    Failed(FailureKind, String),
}

fn manifest_dir() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn workspace_root() -> PathBuf {
    manifest_dir().join("../..")
}

fn repos_dir() -> PathBuf {
    manifest_dir().join("repos")
}

fn snapshots_dir() -> PathBuf {
    manifest_dir().join("snapshots")
}

/// Locate `fixtures/stylelint`: checks `tasks/conformance/fixtures/stylelint`
/// first, then falls back to `<workspace_root>/fixtures/stylelint`.
fn resolve_fixtures_dir() -> PathBuf {
    let local = manifest_dir().join("fixtures/stylelint");
    if local.is_dir() {
        return local;
    }
    workspace_root().join("fixtures/stylelint")
}

fn git(dir: &Path, args: &[&str]) -> io::Result<std::process::Output> {
    Command::new("git").arg("-C").arg(dir).args(args).output()
}

fn git_ok(dir: &Path, args: &[&str]) -> io::Result<()> {
    let output = git(dir, args)?;
    if output.status.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "`git {}` failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        )))
    }
}

/// Sparse + blobless checkout of upstream Stylelint at [`STYLELINT_SHA`].
fn ensure_stylelint_repo() -> io::Result<PathBuf> {
    let dir = repos_dir().join("stylelint");
    if !dir.join(".git").is_dir() {
        fs::create_dir_all(&dir)?;
        git_ok(&dir, &["init", "-q"])?;
    }
    let has_origin = git(&dir, &["remote", "get-url", "origin"]).is_ok_and(|o| o.status.success());
    if !has_origin {
        git_ok(&dir, &["remote", "add", "origin", STYLELINT_REPO_URL])?;
    }
    if let Ok(out) = git(&dir, &["rev-parse", "HEAD"])
        && out.status.success()
        && String::from_utf8_lossy(&out.stdout).trim() == STYLELINT_SHA
    {
        println!("stylelint repo already at {}", &STYLELINT_SHA[..12]);
        return Ok(dir);
    }

    println!(
        "fetching stylelint ({}) into {}...",
        &STYLELINT_SHA[..12],
        dir.display()
    );
    git_ok(&dir, &["sparse-checkout", "init", "--cone"])?;
    git_ok(&dir, &["sparse-checkout", "set", "lib/rules"])?;
    git_ok(
        &dir,
        &[
            "fetch",
            "-q",
            "--depth",
            "1",
            "--filter=blob:none",
            "origin",
            STYLELINT_SHA,
        ],
    )?;
    git_ok(&dir, &["checkout", "-q", "FETCH_HEAD"])?;
    Ok(dir)
}

fn run_extractor(stylelint_repo: &Path) -> io::Result<()> {
    let root = workspace_root();
    let script = root.join("scripts/extract-stylelint-tests.mjs");
    if !script.exists() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("extractor script not found at {}", script.display()),
        ));
    }
    println!("extracting fixtures via {}...", script.display());
    let status = Command::new("node")
        .current_dir(&root)
        .arg(&script)
        .arg(stylelint_repo)
        .status()?;
    if !status.success() {
        return Err(io::Error::other(
            "extract-stylelint-tests.mjs exited with non-zero status",
        ));
    }
    Ok(())
}

fn resolve_syntax(custom_syntax: Option<&str>) -> SyntaxSlot {
    match custom_syntax {
        None => SyntaxSlot::Supported(Syntax::Css),
        Some("postcss-scss") => SyntaxSlot::Supported(Syntax::Scss),
        Some("postcss-sass" | "sugarss") => SyntaxSlot::Supported(Syntax::Sass),
        Some("postcss-less") => SyntaxSlot::Supported(Syntax::Less),
        Some(_) => SyntaxSlot::Unsupported,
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

fn sanitize_code_preview(code: &str) -> String {
    let mut out = String::with_capacity(code.len().min(MAX_CODE_PREVIEW_CHARS + 16));
    for (idx, ch) in code.chars().enumerate() {
        if idx >= MAX_CODE_PREVIEW_CHARS {
            out.push_str("...");
            break;
        }
        match ch {
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\\' => out.push_str("\\\\"),
            c => out.push(c),
        }
    }
    out
}

fn panic_payload_message(payload: &(dyn Any + Send)) -> String {
    let raw = if let Some(&s) = payload.downcast_ref::<&'static str>() {
        s
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.as_str()
    } else {
        "unknown panic payload"
    };
    sanitize_code_preview(raw)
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

fn evaluate_accept_case(
    tc: &AcceptCase,
    group: &TestGroup,
    syntax: Syntax,
    active_rules: &[ConfiguredRule],
) -> CaseOutcome {
    let pass = lint_once(&tc.code, syntax, active_rules, false);
    if let Some(parse_err) = &pass.parse_error {
        return CaseOutcome::Failed(
            FailureKind::ParseErrorOnAccept,
            format!("parse error: {}", parse_err.text),
        );
    }
    if let Some(first_warning) = pass.warnings.first() {
        return CaseOutcome::Failed(
            FailureKind::UnexpectedWarning,
            format!(
                "config={} -> unexpected {:?}",
                group.config, first_warning.text
            ),
        );
    }
    if group.fix {
        let (fixed, after) = lint_and_fix(&tc.code, syntax, active_rules, false);
        if fixed != tc.code {
            return CaseOutcome::Failed(
                FailureKind::Fix,
                format!("accept code mutated to {:?}", sanitize_code_preview(&fixed)),
            );
        }
        if let Some(err) = &after.parse_error {
            return CaseOutcome::Failed(
                FailureKind::Fix,
                format!("parse error after fix: {}", err.text),
            );
        }
    }
    CaseOutcome::StrictPass
}

fn evaluate_reject_case(
    tc: &RejectCase,
    group: &TestGroup,
    syntax: Syntax,
    active_rules: &[ConfiguredRule],
) -> CaseOutcome {
    let pass = lint_once(&tc.code, syntax, active_rules, false);
    if pass.warnings.is_empty()
        && let Some(parse_err) = &pass.parse_error
    {
        return CaseOutcome::Failed(
            FailureKind::ParseErrorOnReject,
            format!("parse error: {}", parse_err.text),
        );
    }
    if pass.warnings.len() != tc.warnings.len() {
        return CaseOutcome::Failed(
            FailureKind::WarningCount,
            format!(
                "config={}: expected {} warning(s), got {}",
                group.config,
                tc.warnings.len(),
                pass.warnings.len()
            ),
        );
    }

    let mut edit_ranges: Vec<(u32, u32)> = Vec::new();
    for (actual, expected) in pass.warnings.iter().zip(&tc.warnings) {
        if let Some(exp_msg) = &expected.message {
            if exp_msg == JS_FN_MARKER {
                return CaseOutcome::Failed(
                    FailureKind::UnsupportedJsConfig,
                    "expected message is a JS function".to_string(),
                );
            }
            if !message_matches(&actual.text, exp_msg, &group.rule_name) {
                return CaseOutcome::Failed(
                    FailureKind::Message,
                    format!("expected {:?}, got {:?}", exp_msg, actual.text),
                );
            }
        }
        let line_ok = expected.line.is_none_or(|l| actual.line == l);
        let col_ok = expected.column.is_none_or(|c| actual.column == c);
        let end_line_ok = expected.end_line.is_none_or(|el| actual.end_line == el);
        let end_col_ok = expected.end_column.is_none_or(|ec| actual.end_column == ec);
        if !(line_ok && col_ok && end_line_ok && end_col_ok) {
            return CaseOutcome::Failed(
                FailureKind::Span,
                format!(
                    "expected ({:?}:{:?}-{:?}:{:?}), got ({}:{}-{}:{})",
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
        }
        if group.compute_edit_info {
            let edit = actual
                .fix
                .as_ref()
                .map(|fix| edit_info(&tc.code, fix))
                .filter(|&(start, end, _)| !edit_ranges.iter().any(|&(s, e)| start < e && s < end));
            if let Some((start, end, _)) = edit {
                edit_ranges.push((start, end));
            }
            let want = expected
                .edit_info
                .as_ref()
                .map(|e| (e.range[0], e.range[1], e.text.clone()));
            if edit != want {
                return CaseOutcome::Failed(
                    FailureKind::EditInfo,
                    format!("expected {want:?}, got {edit:?}"),
                );
            }
        }
    }

    if group.fix {
        let (fixed, after) = lint_and_fix(&tc.code, syntax, active_rules, false);
        if tc.unfixable {
            if fixed != tc.code {
                return CaseOutcome::Failed(
                    FailureKind::Fix,
                    format!(
                        "unfixable case mutated to {:?}",
                        sanitize_code_preview(&fixed)
                    ),
                );
            }
        } else {
            let Some(expected_fixed) = &tc.fixed else {
                return CaseOutcome::Failed(
                    FailureKind::Fix,
                    "missing expected 'fixed' string".to_string(),
                );
            };
            if &fixed != expected_fixed {
                return CaseOutcome::Failed(
                    FailureKind::Fix,
                    format!(
                        "expected fixed={:?}, got {:?}",
                        sanitize_code_preview(expected_fixed),
                        sanitize_code_preview(&fixed)
                    ),
                );
            }
            if fixed == tc.code {
                return CaseOutcome::Failed(
                    FailureKind::Fix,
                    "expected a fix, but code is unchanged".to_string(),
                );
            }
            if pass.parse_error.is_none()
                && let Some(err) = &after.parse_error
            {
                return CaseOutcome::Failed(
                    FailureKind::Fix,
                    format!("autofix produced unparsable code ({})", err.text),
                );
            }
        }
    }

    if pass.parse_error.is_some() {
        CaseOutcome::PassWithParseError
    } else {
        CaseOutcome::StrictPass
    }
}

fn record_group_level_failure(
    group: &TestGroup,
    group_idx: usize,
    slot: SyntaxSlot,
    kind: FailureKind,
    reason: &str,
    report: &mut RuleReport,
) {
    for (case_idx, tc) in group.accept.iter().enumerate() {
        if tc.skip {
            report.record_skip_flag(slot);
        } else {
            let coord = format!("{}[g{group_idx}.accept#{case_idx}]", group.rule_name);
            report.record_failure(slot, kind, coord, &tc.code, reason.to_string());
        }
    }
    for (case_idx, tc) in group.reject.iter().enumerate() {
        if tc.skip {
            report.record_skip_flag(slot);
        } else {
            let coord = format!("{}[g{group_idx}.reject#{case_idx}]", group.rule_name);
            report.record_failure(slot, kind, coord, &tc.code, reason.to_string());
        }
    }
}

fn run_group(group: &TestGroup, group_idx: usize, report: &mut RuleReport) {
    let group_cases = group.accept.len() + group.reject.len();
    let slot = resolve_syntax(group.custom_syntax.as_deref());

    report.tally.extracted += group_cases;
    report.by_syntax.slot_mut(slot).extracted += group_cases;

    let SyntaxSlot::Supported(syntax) = slot else {
        for tc in &group.accept {
            if tc.skip {
                report.record_skip_flag(slot);
            } else {
                report.record_skip_syntax(slot);
            }
        }
        for tc in &group.reject {
            if tc.skip {
                report.record_skip_flag(slot);
            } else {
                report.record_skip_syntax(slot);
            }
        }
        return;
    };

    if contains_js_function(&group.config) {
        let reason = format!("JS function in config={}", group.config);
        record_group_level_failure(
            group,
            group_idx,
            slot,
            FailureKind::UnsupportedJsConfig,
            &reason,
            report,
        );
        return;
    }

    let config_json = serde_json::json!({
        "rules": {
            &group.rule_name: &group.config
        }
    });

    let rules_result = panic::catch_unwind(AssertUnwindSafe(|| {
        Config::from_json_str(&config_json.to_string()).map(|cfg| build_rules(&cfg))
    }));

    let active_rules = match rules_result {
        Err(payload) => {
            let reason = format!("panic building config: {}", panic_payload_message(&payload));
            record_group_level_failure(group, group_idx, slot, FailureKind::Panic, &reason, report);
            return;
        }
        Ok(Err(_)) => {
            let reason = format!("unsupported config={}", group.config);
            record_group_level_failure(
                group,
                group_idx,
                slot,
                FailureKind::UnsupportedConfig,
                &reason,
                report,
            );
            return;
        }
        Ok(Ok(rules)) => rules,
    };

    let is_disabled_config = group.config.is_null() || group.config == Value::Bool(false);
    if active_rules.is_empty() && !is_disabled_config {
        let reason = format!("rule inactive for config={}", group.config);
        record_group_level_failure(
            group,
            group_idx,
            slot,
            FailureKind::UnsupportedConfig,
            &reason,
            report,
        );
        return;
    }

    for (case_idx, tc) in group.accept.iter().enumerate() {
        if tc.skip {
            report.record_skip_flag(slot);
            continue;
        }
        let coord = format!("{}[g{group_idx}.accept#{case_idx}]", group.rule_name);
        let outcome = panic::catch_unwind(AssertUnwindSafe(|| {
            evaluate_accept_case(tc, group, syntax, &active_rules)
        }));
        match outcome {
            Ok(CaseOutcome::StrictPass) => report.record_strict_pass(slot),
            Ok(CaseOutcome::PassWithParseError) => report.record_perr_pass(slot),
            Ok(CaseOutcome::Failed(kind, detail)) => {
                report.record_failure(slot, kind, coord, &tc.code, detail);
            }
            Err(payload) => {
                let msg = format!("panic: {}", panic_payload_message(&payload));
                report.record_failure(slot, FailureKind::Panic, coord, &tc.code, msg);
            }
        }
    }

    for (case_idx, tc) in group.reject.iter().enumerate() {
        if tc.skip {
            report.record_skip_flag(slot);
            continue;
        }
        let coord = format!("{}[g{group_idx}.reject#{case_idx}]", group.rule_name);
        let outcome = panic::catch_unwind(AssertUnwindSafe(|| {
            evaluate_reject_case(tc, group, syntax, &active_rules)
        }));
        match outcome {
            Ok(CaseOutcome::StrictPass) => report.record_strict_pass(slot),
            Ok(CaseOutcome::PassWithParseError) => report.record_perr_pass(slot),
            Ok(CaseOutcome::Failed(kind, detail)) => {
                report.record_failure(slot, kind, coord, &tc.code, detail);
            }
            Err(payload) => {
                let msg = format!("panic: {}", panic_payload_message(&payload));
                report.record_failure(slot, FailureKind::Panic, coord, &tc.code, msg);
            }
        }
    }
}

fn syntax_table_header(first_col: &str) -> String {
    format!(
        "{first_col:<14} {:>8} {:>8} {:>8} {:>6} {:>7} {:>6} {:>7} {:>8}",
        "extract", "eval", "strict", "perr", "failed", "panic", "skip", "strict%"
    )
}

fn syntax_table_row(label: &str, t: &Tally) -> String {
    format!(
        "{label:<14} {:>8} {:>8} {:>8} {:>6} {:>7} {:>6} {:>7} {:>7.2}%",
        t.extracted,
        t.evaluated(),
        t.strict,
        t.perr,
        t.failed,
        t.panic,
        t.skipped(),
        t.strict_pct()
    )
}

fn render_summary_snapshot(
    rule_reports: &[RuleReport],
    total: &Tally,
    by_syntax: &BySyntax,
    global_failures: &BTreeMap<FailureKind, usize>,
) -> String {
    let mut out = String::with_capacity(32 * 1024);
    let total_rules = rule_reports.len();
    let strict_perfect_rules = rule_reports
        .iter()
        .filter(|r| {
            r.tally.failed == 0 && r.tally.panic == 0 && r.tally.perr == 0 && r.tally.strict > 0
        })
        .count();

    let _ = writeln!(
        out,
        "# oslint stylelint conformance — `cargo run --release -p oslint-conformance`"
    );
    let _ = writeln!(out, "# upstream: {STYLELINT_REPO_URL}");
    let _ = writeln!(out, "# stylelint_sha: {STYLELINT_SHA}");
    let _ = writeln!(
        out,
        "# status: PASS = 100% strict; PERR = passed with parse errors; FAIL = mismatches; PANIC = crash"
    );
    let _ = writeln!(out);
    let _ = writeln!(
        out,
        "rules_100_pct_strict: {strict_perfect_rules}/{total_rules} ({:.2}%)",
        if total_rules == 0 {
            0.0
        } else {
            (strict_perfect_rules as f64 / total_rules as f64) * 100.0
        }
    );
    let _ = writeln!(
        out,
        "strict_pass_rate:     {}/{} ({:.2}%)",
        total.strict,
        total.evaluated(),
        total.strict_pct()
    );
    let _ = writeln!(
        out,
        "lenient_pass_rate:    {}/{} ({:.2}%)",
        total.strict + total.perr,
        total.evaluated(),
        total.lenient_pct()
    );
    let _ = writeln!(
        out,
        "accounting_balance:   extracted={} = strict({}) + perr({}) + failed({}) + panic({}) + skip_syntax({}) + skip_flag({})",
        total.extracted,
        total.strict,
        total.perr,
        total.failed,
        total.panic,
        total.skip_syntax,
        total.skip_flag
    );

    let _ = writeln!(out, "\n# by syntax");
    let _ = writeln!(out, "{}", syntax_table_header("syntax"));
    let _ = writeln!(out, "{}", "-".repeat(80));
    let _ = writeln!(out, "{}", syntax_table_row("css", &by_syntax.css));
    let _ = writeln!(out, "{}", syntax_table_row("scss", &by_syntax.scss));
    let _ = writeln!(out, "{}", syntax_table_row("sass", &by_syntax.sass));
    let _ = writeln!(out, "{}", syntax_table_row("less", &by_syntax.less));
    let _ = writeln!(
        out,
        "{}",
        syntax_table_row("other (skip)", &by_syntax.unsupported)
    );
    let _ = writeln!(out, "{}", "-".repeat(80));
    let _ = writeln!(out, "{}", syntax_table_row("total", total));

    let _ = writeln!(out, "\n# failures by category");
    let total_non_pass = total.failed + total.panic;
    if global_failures.is_empty() {
        let _ = writeln!(out, "none");
    } else {
        let _ = writeln!(out, "{:<24} {:>8} {:>9}", "category", "count", "share%");
        let _ = writeln!(out, "{}", "-".repeat(43));
        for (kind, &count) in global_failures {
            let pct = if total_non_pass == 0 {
                0.0
            } else {
                (count as f64 / total_non_pass as f64) * 100.0
            };
            let _ = writeln!(out, "{:<24} {:>8} {:>8.2}%", kind.as_str(), count, pct);
        }
    }

    let _ = writeln!(out, "\n# by rule");
    let _ = writeln!(
        out,
        "{:<7} {:<46} {:>6} {:>6} {:>5} {:>6} {:>5} {:>5} {:>8}",
        "status", "rule", "strict", "eval", "perr", "failed", "panic", "skip", "strict%"
    );
    let _ = writeln!(out, "{}", "-".repeat(102));
    for report in rule_reports {
        let t = &report.tally;
        let _ = writeln!(
            out,
            "[{}] {:<46} {:>6} {:>6} {:>5} {:>6} {:>5} {:>5} {:>7.1}%",
            report.status_tag(),
            report.rule_name,
            t.strict,
            t.evaluated(),
            t.perr,
            t.failed,
            t.panic,
            t.skipped(),
            t.strict_pct()
        );
    }

    out
}

fn render_failures_snapshot(rule_reports: &[RuleReport], total: &Tally) -> String {
    let mut out = String::with_capacity(64 * 1024);
    let _ = writeln!(
        out,
        "# oslint stylelint conformance failures — stylelint_sha: {STYLELINT_SHA}"
    );
    let _ = writeln!(
        out,
        "# total_failures: {} (failed: {}, panic: {})",
        total.failed + total.panic,
        total.failed,
        total.panic
    );
    let _ = writeln!(out);

    let mut count = 0usize;
    for report in rule_reports {
        for f in &report.failures {
            count += 1;
            let _ = writeln!(
                out,
                "{:<21} {:<48} ({:<4}) {} | code: {}",
                f.kind.as_str(),
                f.coord,
                f.syntax,
                f.detail,
                f.code_preview
            );
        }
    }
    assert_eq!(
        count,
        total.failed + total.panic,
        "failures.snap line count mismatch"
    );
    if count == 0 {
        let _ = writeln!(out, "none");
    }
    out
}

fn normalize_newlines(text: &str) -> String {
    text.replace("\r\n", "\n")
}

fn verify_snapshot_file(path: &Path, expected_content: &str) -> bool {
    let Ok(disk_raw) = fs::read_to_string(path) else {
        eprintln!("snapshot missing on disk: {}", path.display());
        return false;
    };
    let disk = normalize_newlines(&disk_raw);
    let expected = normalize_newlines(expected_content);
    if disk == expected {
        return true;
    }

    eprintln!("snapshot mismatch in {}:", path.display());
    let disk_lines: Vec<&str> = disk.lines().collect();
    let exp_lines: Vec<&str> = expected.lines().collect();
    let max_lines = disk_lines.len().max(exp_lines.len());
    let mut shown = 0usize;
    for idx in 0..max_lines {
        let d = disk_lines.get(idx).copied();
        let e = exp_lines.get(idx).copied();
        if d != e {
            eprintln!("  line {}:", idx + 1);
            if let Some(d_line) = d {
                eprintln!("    - disk:     {d_line}");
            }
            if let Some(e_line) = e {
                eprintln!("    + current:  {e_line}");
            }
            shown += 1;
            if shown >= 15 {
                eprintln!("  ... (further diff lines omitted)");
                break;
            }
        }
    }
    false
}

fn execute_suite(cli: &Cli, fixtures_dir: &Path) -> ExitCode {
    let mut entries: Vec<_> = match fs::read_dir(fixtures_dir) {
        Ok(dir) => dir
            .filter_map(Result::ok)
            .filter(|e| e.path().extension().is_some_and(|ext| ext == "json"))
            .collect(),
        Err(err) => {
            eprintln!("failed to read {}: {err}", fixtures_dir.display());
            return ExitCode::FAILURE;
        }
    };
    entries.sort_by_key(fs::DirEntry::file_name);

    let full_run = cli.filters.is_empty();
    let verbose = cli.verbose || !full_run || std::env::var_os("VERBOSE").is_some();

    let mut total = Tally::default();
    let mut total_by_syntax = BySyntax::default();
    let mut global_failures: BTreeMap<FailureKind, usize> = BTreeMap::new();
    let mut rule_reports: Vec<RuleReport> = Vec::with_capacity(entries.len());

    for entry in entries {
        let path = entry.path();
        let Some(stem) = path.file_stem() else {
            continue;
        };
        let rule_name = stem.to_string_lossy().into_owned();
        if !full_run && !cli.filters.iter().any(|f| rule_name.contains(f.as_str())) {
            continue;
        }

        let content = match fs::read_to_string(&path) {
            Ok(c) => c,
            Err(err) => {
                eprintln!("failed to read {}: {err}", path.display());
                return ExitCode::FAILURE;
            }
        };
        let groups: Vec<TestGroup> = match serde_json::from_str(&content) {
            Ok(g) => g,
            Err(err) => {
                eprintln!("failed to parse {}: {err}", path.display());
                return ExitCode::FAILURE;
            }
        };

        let mut report = RuleReport::new(rule_name);
        for (group_idx, group) in groups.iter().enumerate() {
            run_group(group, group_idx, &mut report);
        }

        // Invariant 1: Per-rule balance
        report.tally.assert_balanced(&report.rule_name);
        // Invariant 2: Per-rule syntax sum matches rule tally
        assert_eq!(
            report.tally,
            report.by_syntax.total(),
            "syntax breakdown mismatch for rule {}",
            report.rule_name
        );
        // Invariant 3: Failure records match failed + panic count
        assert_eq!(
            report.failures.len(),
            report.tally.failed + report.tally.panic,
            "failure record count mismatch for rule {}",
            report.rule_name
        );

        total.add(&report.tally);
        total_by_syntax.add(&report.by_syntax);
        for (&kind, &count) in &report.failures_by_kind {
            *global_failures.entry(kind).or_insert(0) += count;
        }
        rule_reports.push(report);
    }

    // Invariant 4: Global balances
    total.assert_balanced("global total");
    assert_eq!(
        total,
        total_by_syntax.total(),
        "global syntax breakdown mismatch"
    );
    assert_eq!(
        global_failures.values().sum::<usize>(),
        total.failed + total.panic,
        "global failure kind sum mismatch"
    );

    let summary_text =
        render_summary_snapshot(&rule_reports, &total, &total_by_syntax, &global_failures);
    let failures_text = render_failures_snapshot(&rule_reports, &total);

    println!("\n{summary_text}");

    if verbose {
        let mut printed = 0usize;
        for report in &rule_reports {
            if report.failures.is_empty() {
                continue;
            }
            println!(
                "--- {} ({} failures) ---",
                report.rule_name,
                report.failures.len()
            );
            for f in &report.failures {
                println!(
                    "  [{:<19}] {} ({}) {} | code: {}",
                    f.kind.as_str(),
                    f.coord,
                    f.syntax,
                    f.detail,
                    f.code_preview
                );
                printed += 1;
            }
        }
        if printed > 0 {
            println!();
        }
    }

    let snap_dir = snapshots_dir();
    let summary_path = snap_dir.join("summary.snap");
    let failures_path = snap_dir.join("failures.snap");

    if cli.check {
        if !full_run {
            eprintln!("error: `--check` cannot be combined with rule filters");
            return ExitCode::FAILURE;
        }
        let summary_ok = verify_snapshot_file(&summary_path, &summary_text);
        let failures_ok = verify_snapshot_file(&failures_path, &failures_text);
        if total.panic > 0 {
            eprintln!(
                "error: {} case(s) panicked during conformance run",
                total.panic
            );
            return ExitCode::FAILURE;
        }
        if summary_ok && failures_ok {
            println!("conformance snapshots are up to date.");
            return ExitCode::SUCCESS;
        }
        eprintln!(
            "\nsnapshots out of date. Run `cargo run --release -p oslint-conformance` and review `git diff`."
        );
        return ExitCode::FAILURE;
    }

    if full_run {
        if let Err(err) = fs::create_dir_all(&snap_dir) {
            eprintln!("failed to create {}: {err}", snap_dir.display());
            return ExitCode::FAILURE;
        }
        if let Err(err) = fs::write(&summary_path, &summary_text) {
            eprintln!("failed to write {}: {err}", summary_path.display());
            return ExitCode::FAILURE;
        }
        if let Err(err) = fs::write(&failures_path, &failures_text) {
            eprintln!("failed to write {}: {err}", failures_path.display());
            return ExitCode::FAILURE;
        }
        println!("snapshots written to {}", snap_dir.display());
    } else {
        println!("(partial run — snapshots left unchanged)");
    }

    if total.panic > 0 {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

fn main() -> ExitCode {
    let mut cli = Cli::parse();
    if cli.filters.is_empty()
        && let Ok(env_rule) = std::env::var("RULE")
        && !env_rule.is_empty()
    {
        cli.filters.push(env_rule);
    }

    if cli.clean {
        let dir = repos_dir();
        match fs::remove_dir_all(&dir) {
            Ok(()) => println!("removed {}", dir.display()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => println!("nothing to remove"),
            Err(e) => {
                eprintln!("failed to remove {}: {e}", dir.display());
                return ExitCode::FAILURE;
            }
        }
        return ExitCode::SUCCESS;
    }

    if cli.clone {
        return match ensure_stylelint_repo() {
            Ok(_) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("failed to clone stylelint: {e}");
                ExitCode::FAILURE
            }
        };
    }

    let fixtures_dir = resolve_fixtures_dir();
    if cli.sync || !fixtures_dir.is_dir() {
        match ensure_stylelint_repo().and_then(|repo| run_extractor(&repo)) {
            Ok(()) => {}
            Err(e) => {
                eprintln!(
                    "failed to sync fixtures ({e}). Ensure `fixtures/stylelint` exists or run with network access."
                );
                return ExitCode::FAILURE;
            }
        }
    }

    let prev_hook = panic::take_hook();
    panic::set_hook(Box::new(|_| {}));

    let worker = std::thread::Builder::new()
        .name("oslint-conformance".to_string())
        .stack_size(WORKER_STACK_SIZE)
        .spawn(move || execute_suite(&cli, &fixtures_dir));

    let exit_code = match worker {
        Ok(handle) => handle.join().unwrap_or_else(|_| {
            eprintln!("conformance worker thread crashed unexpectedly");
            ExitCode::FAILURE
        }),
        Err(err) => {
            eprintln!("failed to spawn conformance worker thread: {err}");
            ExitCode::FAILURE
        }
    };

    panic::set_hook(prev_hook);
    exit_code
}
