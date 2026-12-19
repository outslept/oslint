//! Stylelint conformance runner and snapshot ratchet for `oxstyle`.
//!
//! Evaluates upstream rule test suites (Stylelint standard, `stylelint-order`,
//! `stylelint-scss`, `stylelint-less`) against `oxstyle` across all supported
//! syntaxes (`css`, `scss`, `sass`, `less`), isolating panics per test case and
//! writing deterministic snapshot files under `tasks/conformance/snapshots/`.
//!
//! Upstream repositories are pinned by URL and commit SHA, cloned shallowly
//! into git-ignored `tasks/conformance/repos/`, and their JavaScript rule tests
//! are extracted at runtime with `scripts/extract-tests.mjs` (Node, no `node_modules`).
//! No generated fixture corpus is committed.
//!
//! - `summary.snap` - global metrics, per-syntax breakdown, failure kind
//!   distribution, and per-rule conformance table.
//! - `failures.snap` - one-line-per-case ledger of every failing or panicking
//!   test case with canonical coordinates for `git diff`.
//!
//! ```text
//! cargo run --release -p oxstyle-conformance                    # full run, write snapshots
//! cargo run --release -p oxstyle-conformance -- --check         # CI mode: verify snapshots match
//! cargo run --release -p oxstyle-conformance -- color -v        # filter rules & print failures
//! cargo run --release -p oxstyle-conformance -- --suite scss    # only selected upstream suite(s)
//! cargo run --release -p oxstyle-conformance -- --clone         # clone/update pinned repos only
//! cargo run --release -p oxstyle-conformance -- --clean         # remove cloned upstream repos
//! ```

#![allow(clippy::print_stdout, clippy::print_stderr)]

use std::any::Any;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::io::{self, Write as _};
use std::panic::{self, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use clap::Parser;
use oxstyle::{
    LintPatch, LintSettings, LoadedConfig, Syntax, lint_source,
    runner::{FixMode, edit_infos},
};
use regex::Regex;
use serde::Deserialize;
use serde_json::Value;

/// An upstream test corpus, pinned to a fixed commit.
struct Suite {
    /// Directory name under `tasks/conformance/repos/` and the `--suite` selector.
    name: &'static str,
    /// Git remote to clone from.
    url: &'static str,
    /// Pinned commit SHA. Bump deliberately to ingest upstream changes.
    sha: &'static str,
    /// Cone-mode sparse-checkout directories; empty means a full checkout.
    sparse: &'static [&'static str],
    /// Extracted rule-group key; `standard` has no report prefix.
    key: &'static str,
}

/// The conformance corpora, pinned by tag-independent commit SHAs.
const SUITES: &[Suite] = &[
    Suite {
        name: "stylelint",
        url: "https://github.com/stylelint/stylelint.git",
        sha: "02f81bf67fe4f4b388ef1f87d66839d39269d57c",
        sparse: &["lib"],
        key: "standard",
    },
    Suite {
        name: "stylelint-order",
        url: "https://github.com/hudochenkov/stylelint-order.git",
        sha: "ec82b0c75369d26f84125fa2b46f80b2c79f681c",
        sparse: &["rules", "utils"],
        key: "order",
    },
    Suite {
        name: "stylelint-scss",
        url: "https://github.com/stylelint-scss/stylelint-scss.git",
        sha: "f45bafce3aac0b15dc66cb0db40076395c503015",
        sparse: &["src"],
        key: "scss",
    },
    Suite {
        name: "stylelint-less",
        url: "https://github.com/stylelint-less/stylelint-less.git",
        sha: "ac56c8bdb027ded5d73275dc2f0640d4cbe5d6e4",
        sparse: &["packages/stylelint-less/src"],
        key: "less",
    },
];

/// Marker emitted by `scripts/extract-tests.mjs` when a test configuration
/// or message expectation is a dynamic JavaScript function.
const JS_FN_MARKER: &str = "__oxstyle_JS_FUNCTION__";

/// Stack size (64 MiB) for the conformance worker thread so deeply nested CSS
/// fixtures do not overflow the default stack on Windows (1 MiB) or Linux (8 MiB).
const WORKER_STACK_SIZE: usize = 64 * 1024 * 1024;

/// Maximum character length for single-line CSS previews in `failures.snap`.
const MAX_CODE_PREVIEW_CHARS: usize = 100;

#[derive(Parser, Debug)]
#[command(
    name = "oxstyle-conformance",
    about = "Stylelint conformance suite runner"
)]
struct Cli {
    /// Filter rules by substring (e.g. `color`, `block-no-empty`).
    /// Partial runs print to stdout and leave snapshot files untouched.
    filters: Vec<String>,

    /// Only run the named upstream suite(s): stylelint, stylelint-order,
    /// stylelint-scss, stylelint-less. Repeatable; defaults to all suites.
    #[arg(short, long = "suite", value_name = "NAME")]
    suites: Vec<String>,

    /// Print individual failure records to stdout.
    /// Automatically enabled when rule filters or suite selection are provided.
    #[arg(short, long)]
    verbose: bool,

    /// Verify that generated snapshots match `tasks/conformance/snapshots/*.snap`
    /// and that zero panics occurred. Returns non-zero exit code on mismatch.
    #[arg(long)]
    check: bool,

    /// Only clone/update the selected upstream suites at their pinned SHAs.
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
    #[serde(default)]
    language_options: Option<Value>,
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
#[serde(rename_all = "camelCase")]
struct AcceptCase {
    code: String,
    #[serde(default)]
    code_filename: Option<String>,
    #[allow(dead_code)]
    description: Option<String>,
    #[serde(default)]
    skip: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RejectCase {
    code: String,
    #[serde(default)]
    code_filename: Option<String>,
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
    /// Whether the test object has an explicit `fix` property. Stylelint's test
    /// harness only compares edit info when the expected warning declares `fix`
    /// (including `fix: undefined`).
    #[serde(default)]
    has_fix: bool,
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

/// Clone or update `suite` to its pinned SHA. Returns `Ok(true)` if a network
/// fetch happened, `Ok(false)` if the checkout was already at the pinned SHA.
fn ensure_repo(suite: &Suite) -> io::Result<bool> {
    let dir = repos_dir().join(suite.name);

    if !dir.join(".git").is_dir() {
        fs::create_dir_all(&dir)?;
        git_ok(&dir, &["init", "-q"])?;
    }

    let has_origin = git(&dir, &["remote", "get-url", "origin"]).is_ok_and(|o| o.status.success());
    if !has_origin {
        git_ok(&dir, &["remote", "add", "origin", suite.url])?;
    }

    if let Ok(out) = git(&dir, &["rev-parse", "HEAD"])
        && out.status.success()
        && String::from_utf8_lossy(&out.stdout).trim() == suite.sha
    {
        return Ok(false);
    }

    let sparse = !suite.sparse.is_empty();
    if sparse {
        git_ok(&dir, &["sparse-checkout", "init", "--cone"])?;
        let mut args = vec!["sparse-checkout", "set"];
        args.extend_from_slice(suite.sparse);
        git_ok(&dir, &args)?;
    }

    let mut fetch = vec!["fetch", "-q", "--depth", "1"];
    if sparse {
        fetch.push("--filter=blob:none");
    }
    fetch.extend_from_slice(&["origin", suite.sha]);
    git_ok(&dir, &fetch)?;
    git_ok(&dir, &["checkout", "-q", "FETCH_HEAD"])?;
    Ok(true)
}

fn extract_all() -> io::Result<BTreeMap<String, Vec<TestGroup>>> {
    let script = manifest_dir().join("scripts").join("extract-tests.mjs");
    if !script.exists() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("extractor script not found at {}", script.display()),
        ));
    }
    let output = Command::new("node").arg(&script).output()?;
    if !output.stderr.is_empty() {
        eprint!("{}", String::from_utf8_lossy(&output.stderr));
    }
    if !output.status.success() {
        return Err(io::Error::other(format!(
            "extract-tests.mjs failed (exit {})",
            output.status
        )));
    }
    serde_json::from_slice(&output.stdout)
        .map_err(|err| io::Error::other(format!("failed to parse extracted tests: {err}")))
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

fn lint_with(
    code: &str,
    syntax: Syntax,
    config: &LoadedConfig,
    fix: bool,
    compute_edit_info: bool,
    path: Option<&Path>,
) -> oxstyle::Linted {
    lint_source(
        code,
        path,
        config,
        LintSettings {
            custom_syntax: Some(syntax),
            fix: fix.then_some(FixMode::Lax),
            compute_edit_info,
            ..LintSettings::default()
        },
    )
}

fn parse_error_warning(
    warnings: &[oxstyle::diagnostic::StylelintWarning],
) -> Option<&oxstyle::diagnostic::StylelintWarning> {
    warnings
        .iter()
        .find(|warning| warning.rule == "CssSyntaxError")
}

fn rule_warnings(
    warnings: Vec<oxstyle::diagnostic::StylelintWarning>,
) -> Vec<oxstyle::diagnostic::StylelintWarning> {
    warnings
        .into_iter()
        .filter(|warning| warning.rule != "CssSyntaxError")
        .collect()
}

fn evaluate_accept_case(
    tc: &AcceptCase,
    group: &TestGroup,
    syntax: Syntax,
    config: &LoadedConfig,
) -> CaseOutcome {
    let path = tc.code_filename.as_deref().map(Path::new);
    let linted = lint_with(
        &tc.code,
        syntax,
        config,
        false,
        group.compute_edit_info,
        path,
    );
    if let Some(parse_err) = parse_error_warning(&linted.warnings) {
        return CaseOutcome::Failed(
            FailureKind::ParseErrorOnAccept,
            format!("parse error: {}", parse_err.text),
        );
    }
    if let Some(first_warning) = linted.warnings.first() {
        return CaseOutcome::Failed(
            FailureKind::UnexpectedWarning,
            format!(
                "config={} -> unexpected {:?}",
                group.config, first_warning.text
            ),
        );
    }
    if group.fix {
        let fixed_linted = lint_with(&tc.code, syntax, config, true, false, path);
        let fixed = fixed_linted.fixed.unwrap_or_else(|| tc.code.clone());
        if fixed != tc.code {
            return CaseOutcome::Failed(
                FailureKind::Fix,
                format!("accept code mutated to {:?}", sanitize_code_preview(&fixed)),
            );
        }
        if let Some(err) = parse_error_warning(&fixed_linted.warnings) {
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
    config: &LoadedConfig,
) -> CaseOutcome {
    let path = tc.code_filename.as_deref().map(Path::new);
    let linted = lint_with(
        &tc.code,
        syntax,
        config,
        false,
        group.compute_edit_info,
        path,
    );
    let parse_error = parse_error_warning(&linted.warnings).cloned();
    let warnings = rule_warnings(linted.warnings);
    if warnings.is_empty()
        && let Some(parse_err) = &parse_error
    {
        return CaseOutcome::Failed(
            FailureKind::ParseErrorOnReject,
            format!("parse error: {}", parse_err.text),
        );
    }
    if warnings.len() != tc.warnings.len() {
        return CaseOutcome::Failed(
            FailureKind::WarningCount,
            format!(
                "config={}: expected {} warning(s), got {}",
                group.config,
                tc.warnings.len(),
                warnings.len()
            ),
        );
    }
    let edit_infos = if group.compute_edit_info {
        edit_infos(&tc.code, &warnings)
    } else {
        Vec::new()
    };
    for (w_idx, (actual, expected)) in warnings.iter().zip(&tc.warnings).enumerate() {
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
        if group.compute_edit_info && expected.has_fix {
            let actual_edit = edit_infos
                .get(w_idx)
                .and_then(|edit| edit.as_ref())
                .map(|edit| (edit.range[0], edit.range[1], edit.text.clone()));
            let expected_edit = expected
                .edit_info
                .as_ref()
                .map(|ei| (ei.range[0], ei.range[1], ei.text.clone()));
            if actual_edit != expected_edit {
                return CaseOutcome::Failed(
                    FailureKind::EditInfo,
                    format!(
                        "warning #{w_idx} EditInfo mismatch: expected {expected_edit:?}, got {actual_edit:?}"
                    ),
                );
            }
        }
    }

    if group.fix {
        let fixed_linted = lint_with(&tc.code, syntax, config, true, false, path);
        let fixed = fixed_linted.fixed.unwrap_or_else(|| tc.code.clone());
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
            if parse_error.is_none() {
                let after = lint_with(&fixed, syntax, config, false, false, path);
                if let Some(err) = parse_error_warning(&after.warnings) {
                    return CaseOutcome::Failed(
                        FailureKind::Fix,
                        format!("autofix produced unparsable code ({})", err.text),
                    );
                }
            }
        }
    }

    if parse_error.is_some() {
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

    let mut config_object = serde_json::Map::new();
    config_object.insert(
        "rules".to_string(),
        serde_json::json!({
            &group.rule_name: &group.config
        }),
    );
    if let Some(language_options) = &group.language_options {
        config_object.insert("languageOptions".to_string(), language_options.clone());
    }
    let config_json = Value::Object(config_object);

    let base_dir = workspace_root();
    let rules_result = panic::catch_unwind(AssertUnwindSafe(|| {
        LoadedConfig::from_json(config_json, &base_dir, LintPatch::default())
    }));

    let active_rules = match rules_result {
        Err(payload) => {
            let reason = format!("panic building config: {}", panic_payload_message(&payload));
            record_group_level_failure(group, group_idx, slot, FailureKind::Panic, &reason, report);
            return;
        }
        Ok(Err(err)) => {
            let reason = format!("unsupported config={}: {err}", group.config);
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
        Ok(Ok(config)) => {
            if let Some(issue) = config.issues().iter().find(|issue| issue.is_error()) {
                let reason = format!("unsupported config={}: {issue}", group.config);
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
            config
        }
    };

    let is_disabled_config = group.config.is_null() || group.config == Value::Bool(false);
    if active_rules.rule_names().next().is_none() && !is_disabled_config {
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
        "# oxstyle stylelint conformance - `cargo run --release -p oxstyle-conformance`"
    );
    for suite in SUITES {
        let _ = writeln!(out, "# upstream: {} @ {}", suite.url, suite.sha);
    }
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
    let _ = writeln!(out, "# oxstyle stylelint conformance failures");
    for suite in SUITES {
        let _ = writeln!(out, "# upstream: {} @ {}", suite.url, suite.sha);
    }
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

fn execute_suite(
    cli: &Cli,
    extracted: &BTreeMap<String, Vec<TestGroup>>,
    full_run: bool,
) -> ExitCode {
    let verbose = cli.verbose || !full_run || std::env::var_os("VERBOSE").is_some();

    let mut total = Tally::default();
    let mut total_by_syntax = BySyntax::default();
    let mut global_failures: BTreeMap<FailureKind, usize> = BTreeMap::new();
    let mut rule_reports: Vec<RuleReport> = Vec::with_capacity(extracted.len());

    for (rule_name, groups) in extracted {
        if !cli.filters.is_empty() && !cli.filters.iter().any(|f| rule_name.contains(f.as_str())) {
            continue;
        }

        let mut report = RuleReport::new(rule_name.clone());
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
            eprintln!("error: `--check` cannot be combined with rule filters or suite selection");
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
            "\nsnapshots out of date. Run `cargo run --release -p oxstyle-conformance` and review `git diff`."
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

    let available = SUITES
        .iter()
        .map(|suite| suite.name)
        .collect::<Vec<_>>()
        .join(", ");
    if let Some(unknown) = cli
        .suites
        .iter()
        .find(|name| !SUITES.iter().any(|s| s.name == name.as_str()))
    {
        eprintln!("unknown suite `{unknown}`; available: {available}");
        return ExitCode::FAILURE;
    }
    let selected: Vec<&Suite> = SUITES
        .iter()
        .filter(|suite| cli.suites.is_empty() || cli.suites.iter().any(|name| name == suite.name))
        .collect();
    if cli.check && (!cli.filters.is_empty() || selected.len() != SUITES.len()) {
        eprintln!("error: `--check` cannot be combined with rule filters or suite selection");
        return ExitCode::FAILURE;
    }

    let clone_targets: Vec<&Suite> = if cli.clone {
        selected.clone()
    } else {
        SUITES.iter().collect()
    };

    println!("cloning into {}", repos_dir().display());
    let mut clone_failed = false;
    for suite in &clone_targets {
        print!("  {:<16} {}  ", suite.name, &suite.sha[..12]);
        io::stdout().flush().ok();
        match ensure_repo(suite) {
            Ok(true) => println!("fetched"),
            Ok(false) => println!("up-to-date"),
            Err(err) => {
                println!("ERROR: {err}");
                clone_failed = true;
            }
        }
    }
    if clone_failed {
        eprintln!("\none or more clones failed (network?); re-run or use `--clone` to retry.");
        return ExitCode::FAILURE;
    }

    if cli.clone {
        return ExitCode::SUCCESS;
    }

    println!("extracting tests");
    let mut extracted = match extract_all() {
        Ok(groups) => groups,
        Err(err) => {
            eprintln!("failed to extract tests: {err}");
            return ExitCode::FAILURE;
        }
    };

    if selected.len() != SUITES.len() {
        extracted.retain(|rule_name, _| {
            selected.iter().any(|suite| {
                if suite.key == "standard" {
                    !["order__", "scss__", "less__"]
                        .iter()
                        .any(|prefix| rule_name.starts_with(prefix))
                } else {
                    rule_name.starts_with(&format!("{}__", suite.key))
                }
            })
        });
    }

    let full_run = cli.filters.is_empty() && selected.len() == SUITES.len();
    let prev_hook = panic::take_hook();
    panic::set_hook(Box::new(|_| {}));

    let worker = std::thread::Builder::new()
        .name("oxstyle-conformance".to_string())
        .stack_size(WORKER_STACK_SIZE)
        .spawn(move || execute_suite(&cli, &extracted, full_run));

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
