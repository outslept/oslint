use std::{
    fs,
    path::{Path, PathBuf},
};

use super::output::{has_output, max_warnings_exceeded_text, write_output_file};
use super::{CacheChoice, Cli, FixMode, checked_formatter, lint_settings};
use clap::Parser;
use oxstyle::{LintPatch, LoadedConfig};
use oxstyle_report::{
    ColorChoice, Fixable, Formatter, LintResult, Report, Severity, Terminal, Warning,
};
use serde_json::{Value, json};

fn lint_source(
    source: &str,
    path: Option<&Path>,
    config: &LoadedConfig,
    cli: &Cli,
) -> (Report, Option<String>) {
    let label = path.map_or_else(|| "<input css 1>".into(), |path| path.display().to_string());
    let linted = oxstyle::lint_source(source, path, config, lint_settings(cli));
    let fixed = linted.fixed.clone();
    let file = oxstyle::RunFile {
        source: label,
        linted: Some(linted),
        invalid_option_warnings: Vec::new(),
    };
    (Report::from_run_files_without_config_issues([file]), fixed)
}

fn loaded(config: Value) -> LoadedConfig {
    loaded_with(config, LintPatch::default())
}

fn loaded_with(config: Value, patch: LintPatch) -> LoadedConfig {
    LoadedConfig::from_json(config, &std::env::temp_dir(), patch).unwrap()
}

/// A terminal that is no tty, with Unicode symbols enabled.
fn terminal() -> Terminal {
    Terminal {
        stdout_is_tty: false,
        columns: 80,
        hyperlinks: false,
        unicode: true,
    }
}

#[test]
fn cli_exit_codes_follow_error_kinds() {
    use super::error::CliError;
    use oxstyle::{
        CacheError, ConfigFailure, ErrorKind, IoError, LintError, ProjectError, UsageError,
    };

    let exit_code = |error: ProjectError| CliError::from(error).exit_code();
    assert_eq!(
        exit_code(ProjectError::Usage(UsageError::InvalidGlob("bad".into()))),
        64
    );
    assert_eq!(
        exit_code(ProjectError::Config(ConfigFailure::NoConfig {
            subject: PathBuf::from("a.css"),
        })),
        78
    );
    assert_eq!(
        exit_code(ProjectError::Io(IoError::from_source(
            std::io::Error::other("boom")
        ))),
        1
    );
    assert_eq!(
        exit_code(ProjectError::Lint(LintError::InvalidCacheStrategy(
            CacheError::UnsupportedStrategy("foo".into()),
        ))),
        1
    );
    assert_eq!(
        ProjectError::Lint(LintError::NoFilesMatched).kind(),
        ErrorKind::Lint
    );
}

#[test]
fn short_version_and_output_flags_match_stylelint() {
    let error = Cli::try_parse_from(["oxstyle", "-v"])
        .err()
        .expect("-v stops parsing");
    assert_eq!(error.kind(), clap::error::ErrorKind::DisplayVersion);
    let cli = Cli::try_parse_from(["oxstyle", "-o", "report.txt"]).unwrap();
    assert_eq!(
        cli.output_file,
        Some(std::path::PathBuf::from("report.txt"))
    );
}

#[test]
fn cache_flags_parse_and_print_config_errors_match_stylelint() {
    let cli = Cli::try_parse_from(["oxstyle", "--cache"]).unwrap();
    assert_eq!(cli.cache_choice(), CacheChoice::Enabled);
    let cli = Cli::try_parse_from(["oxstyle", "--no-cache"]).unwrap();
    assert_eq!(cli.cache_choice(), CacheChoice::Disabled);
    let cli = Cli::try_parse_from([
        "oxstyle",
        "--cache",
        "--cache-location",
        ".cache",
        "--cache-strategy",
        "content",
    ])
    .unwrap();
    assert_eq!(cli.cache_location.as_deref(), Some(".cache"));
    assert_eq!(cli.cache_strategy.as_deref(), Some("content"));

    let cli = Cli::try_parse_from(["oxstyle", "--print-config"]).unwrap();
    let error = super::print_config(&cli).unwrap_err();
    assert_eq!(
        error.to_string(),
        "The --print-config option must be used with exactly one file path."
    );
    let cli = Cli::try_parse_from(["oxstyle", "--print-config", "*.css"]).unwrap();
    let error = super::print_config(&cli).unwrap_err();
    assert_eq!(
        error.to_string(),
        "The --print-config option does not support globs."
    );
}

#[test]
fn only_the_formatters_of_stylelint_are_accepted() {
    for name in ["compact", "json", "string", "tap", "unix", "verbose"] {
        let cli = Cli::try_parse_from(["oxstyle", "--formatter", name]).unwrap();
        assert_eq!(
            format!("{:?}", checked_formatter(&cli).unwrap()).to_lowercase(),
            name
        );
    }
    for name in ["github", "text", "JSON", "nope"] {
        assert!(
            checked_formatter(&Cli::try_parse_from(["oxstyle", "--formatter", name]).unwrap())
                .is_err(),
            "Expected formatter {name:?} to be rejected"
        );
    }
}

#[test]
fn the_stdin_label_matches_stylelint_input_id() {
    // Stylelint labels input that has no file name with the id PostCSS gives it.
    let config = loaded(json!({ "rules": { "color-no-hex": true } }));
    let cli = Cli::try_parse_from(["oxstyle"]).unwrap();
    let (report, _) = lint_source("a { color: #fff; }", None, &config, &cli);
    assert_eq!(report.results[0].source.as_deref(), Some("<input css 1>"));
}

#[test]
fn rule_metadata_comes_from_the_rules_that_ran() {
    let config = loaded(json!({
        "rules": { "color-hex-length": "short", "color-no-hex": true }
    }));
    let cli = Cli::try_parse_from(["oxstyle"]).unwrap();
    let (report, _) = lint_source("a { color: #ffffff; }", None, &config, &cli);
    let metadata = &report.rule_metadata;
    let mut names: Vec<&str> = metadata.keys().map(String::as_str).collect();
    names.sort_unstable();
    assert_eq!(names, ["color-hex-length", "color-no-hex"]);
    let short = &metadata["color-hex-length"];
    assert_eq!(
        short.url.as_deref(),
        Some("https://stylelint.io/user-guide/rules/color-hex-length/")
    );
    assert_eq!(short.fixable, Fixable::Yes);
    assert!(!short.deprecated);
    assert_eq!(metadata["color-no-hex"].fixable, Fixable::No);
}

#[test]
fn a_custom_url_is_put_on_the_warnings_of_its_rule_only() {
    // Stylelint copies the `url` secondary option of a rule to the warnings of that rule;
    // the warnings of other rules get none.
    let config = loaded(json!({
        "rules": {
            "color-hex-length": "short",
            "color-no-hex": [true, { "url": "https://example.com/hex" }]
        }
    }));
    let cli = Cli::try_parse_from(["oxstyle"]).unwrap();
    let (report, _) = lint_source("a { color: #ffffff; }", None, &config, &cli);
    let cwd = std::env::current_dir().unwrap();
    let text = report.render(Formatter::Json, &cwd, terminal(), ColorChoice::Never);
    let parsed: Value = serde_json::from_str(&text).unwrap();
    let warnings = parsed[0]["warnings"].as_array().unwrap();
    let url_of = |rule: &str| {
        warnings
            .iter()
            .find(|warning| warning["rule"] == rule)
            .map(|warning| warning["url"].clone())
    };
    assert_eq!(
        url_of("color-no-hex"),
        Some(json!("https://example.com/hex"))
    );
    assert_eq!(url_of("color-hex-length"), Some(Value::Null));
    // `url` is the last key of a warning, after `text`.
    assert!(
        text.contains(r#"(color-no-hex)","url":"https://example.com/hex"}"#),
        "{text}"
    );
}

#[test]
fn an_unknown_formatter_is_reported_without_a_stack_differs_from_stylelint() {
    let cli = Cli::try_parse_from(["oxstyle", "--formatter", "github"]).unwrap();
    let message = checked_formatter(&cli).unwrap_err();
    assert_eq!(message, Formatter::invalid_option_message());
    assert!(!message.contains("\n    at "));
}

#[test]
fn the_verbose_formatter_reports_problems_fixed_like_stylelint() {
    let config = loaded(json!({ "rules": { "color-hex-length": "short" } }));
    let cli = Cli::try_parse_from(["oxstyle", "--fix"]).unwrap();
    let (report, fixed) = lint_source("a { color: #ffffff; }", None, &config, &cli);
    assert!(report.results[0].autofixed);
    assert!(fixed.is_some());
    let cwd = std::env::current_dir().unwrap();
    let text = report.render(Formatter::Verbose, &cwd, terminal(), ColorChoice::Never);
    assert!(
        text.contains("1 problem fixed\n  color-hex-length: 1\n"),
        "{text}"
    );
}

fn warning_report(cwd: &Path, file: &str, severity: Severity, text: &str) -> LintResult {
    LintResult {
        source: Some(cwd.join(file).display().to_string()),
        errored: severity == Severity::Error,
        warnings: vec![Warning {
            line: Some(1),
            column: Some(2),
            end_line: Some(1),
            end_column: Some(5),
            rule: Some("example-rule".into()),
            severity: Some(severity),
            text: text.into(),
            ..Warning::default()
        }],
        ..LintResult::default()
    }
}

#[test]
fn verbose_formatter_lists_sources_and_warning_severities() {
    let cwd = std::env::current_dir().unwrap();
    let cli = Cli::try_parse_from(["oxstyle", "--formatter", "verbose"]).unwrap();
    assert_eq!(checked_formatter(&cli), Ok(Formatter::Verbose));
    let report_of = |report: &Report| {
        report.render(
            checked_formatter(&cli).unwrap(),
            &cwd,
            terminal(),
            ColorChoice::Never,
        )
    };
    let one = Report::from_results(vec![warning_report(
        &cwd,
        "a.css",
        Severity::Error,
        "Unexpected foo",
    )]);
    assert_eq!(
        report_of(&one),
        format!(
            "\na.css\n  1:2  \u{2716}  Unexpected foo  example-rule\n\n\u{2716} 1 problem (1 error, 0 warnings)\n\n1 source checked\n  {}\n\n1 error found\n  example-rule: 1\n\n",
            cwd.join("a.css").display()
        )
    );
    let both = Report::from_results(vec![
        warning_report(&cwd, "a.css", Severity::Error, "Unexpected foo"),
        warning_report(&cwd, "b.css", Severity::Warning, "Unexpected 色a"),
    ]);
    let both_text = report_of(&both);
    assert!(
        both_text.contains("a.css\n  1:2  \u{2716}  Unexpected foo  example-rule\n"),
        "{both_text}"
    );
    assert!(
        both_text.contains("b.css\n  1:2  \u{26a0}  Unexpected 色a  example-rule\n"),
        "{both_text}"
    );
    assert!(
        both_text.contains("\n\u{2716} 2 problems (1 error, 1 warning)\n"),
        "{both_text}"
    );
    assert!(
        both_text.contains(&format!(
            "2 sources checked\n  {}\n  {}\n",
            cwd.join("a.css").display(),
            cwd.join("b.css").display()
        )),
        "{both_text}"
    );
}

#[test]
fn only_verbose_text_reports_a_summary_without_warnings() {
    let cwd = std::env::current_dir().unwrap();
    let report = Report::from_results(vec![LintResult {
        source: Some(cwd.join("clean.css").display().to_string()),
        ..LintResult::default()
    }]);
    let report_as = |formatter| report.render(formatter, &cwd, terminal(), ColorChoice::Never);
    assert_eq!(report_as(Formatter::String), "");
    assert_eq!(
        report_as(Formatter::Verbose),
        format!(
            "\n1 source checked\n  {}\n\n0 problems found\n\n",
            cwd.join("clean.css").display()
        )
    );
}

#[test]
fn the_max_warnings_notice_is_plain_without_colour() {
    assert_eq!(
        max_warnings_exceeded_text(5, 3, false, "\n"),
        "\nMax warnings exceeded: 5 found. 3 allowed\n\n"
    );
    assert_eq!(
        max_warnings_exceeded_text(1, 0, false, "\r\n"),
        "\r\nMax warnings exceeded: 1 found. 0 allowed\r\n\r\n"
    );
}

#[test]
fn the_max_warnings_notice_is_red_then_dim_with_colour() {
    let text = max_warnings_exceeded_text(5, 3, true, "\n");
    assert!(
        text.starts_with("\n\u{1b}[31mMax warnings exceeded: "),
        "{text:?}"
    );
    assert!(text.contains("5 found. \u{1b}[2m3 allowed"), "{text:?}");
}

#[test]
fn the_output_file_is_written_for_an_empty_report_when_fixed_code_is_printed() {
    assert!(has_output("", true));
    assert!(has_output("report", false));
    assert!(has_output("report", true));
    assert!(!has_output("", false));
}

#[test]
fn the_output_file_gets_the_report_without_control_sequences_in_new_directories() {
    let dir = std::env::temp_dir().join(format!("oxstyle-output-file-{}", std::process::id()));
    let path = dir.join("nested").join("report.txt");
    write_output_file(&path, "\u{1b}[31mred\u{1b}[39m text\n").unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), "red text\n");
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn json_formatter_serializes_public_warning_fields_without_edit_data() {
    let cwd = Path::new("project");
    let cli = Cli::try_parse_from(["oxstyle", "--formatter", "json"]).unwrap();
    let config = loaded(json!({"rules": {"color-hex-length": "short"}}));
    let linted = oxstyle::lint_source("a { color: #ffffff; }", None, &config, lint_settings(&cli));
    assert!(linted.warnings[0].fix.is_some());
    let report = Report::from_run_files_without_config_issues([oxstyle::RunFile {
        source: "<input css 1>".into(),
        linted: Some(linted),
        invalid_option_warnings: Vec::new(),
    }]);
    let output = report.render(
        checked_formatter(&cli).unwrap(),
        cwd,
        terminal(),
        ColorChoice::Never,
    );
    // `JSON.stringify` output: no trailing newline, no `ignored`/`autofixed` unless true.
    assert!(!output.ends_with('\n'));
    assert_eq!(
        output,
        r##"[{"source":"<input css 1>","deprecations":[],"invalidOptionWarnings":[],"parseErrors":[],"errored":true,"warnings":[{"line":1,"column":12,"endLine":1,"endColumn":19,"rule":"color-hex-length","severity":"error","text":"Expected \"#ffffff\" to be \"#fff\" (color-hex-length)"}]}]"##
    );
}

#[test]
fn compute_edit_info_adds_fix_to_json_output() {
    let cwd = Path::new("project");
    let cli =
        Cli::try_parse_from(["oxstyle", "--formatter", "json", "--compute-edit-info"]).unwrap();
    let config = loaded_with(
        json!({"rules": {"color-hex-length": "short"}}),
        super::cli_patch(&cli),
    );
    let source = "a { color: #ffffff; }";
    let (report, _) = lint_source(source, None, &config, &cli);
    let output = report.render(
        checked_formatter(&cli).unwrap(),
        cwd,
        terminal(),
        ColorChoice::Never,
    );
    let value: Value = serde_json::from_str(&output).unwrap();
    let fix = &value[0]["warnings"][0]["fix"];
    let start = fix["range"][0].as_u64().unwrap() as usize;
    let end = fix["range"][1].as_u64().unwrap() as usize;
    let mut fixed = source.to_owned();
    fixed.replace_range(start..end, fix["text"].as_str().unwrap());
    assert_eq!(fixed, "a { color: #fff; }");
}

#[test]
fn fix_flag_parses_modes() {
    let mode = |args: &[&str]| Cli::try_parse_from(args).unwrap().fix_mode();
    assert_eq!(mode(&["oxstyle"]), None);
    assert_eq!(mode(&["oxstyle", "--fix"]), Some(FixMode::Strict));
    assert_eq!(mode(&["oxstyle", "--fix=strict"]), Some(FixMode::Strict));
    assert_eq!(mode(&["oxstyle", "--fix=lax"]), Some(FixMode::Lax));
    assert!(Cli::try_parse_from(["oxstyle", "--fix=bogus"]).is_err());
    // A bare `--fix` does not swallow the following path.
    let cli = Cli::try_parse_from(["oxstyle", "--fix", "a.css"]).unwrap();
    assert_eq!(cli.fix_mode(), Some(FixMode::Strict));
    assert_eq!(cli.paths, [std::path::PathBuf::from("a.css")]);
}

#[test]
fn fix_applies_safe_fixes_to_the_text() {
    let cli = Cli::try_parse_from(["oxstyle", "--fix=lax"]).unwrap();
    let config = loaded(json!({"rules": {"color-hex-length": "short"}}));
    let (report, fixed) = lint_source("a { color: #ffffff; }", None, &config, &cli);
    assert_eq!(fixed.as_deref(), Some("a { color: #fff; }"));
    assert!(report.results[0].autofixed);
    assert!(
        report.results[0]
            .warnings
            .iter()
            .all(|warning| warning.fix.is_none())
    );
}

#[test]
fn configured_ignore_files_match_paths_under_the_config_directory() {
    let cwd = std::env::current_dir().unwrap();
    let root = cwd.join("project");
    let config = LoadedConfig::from_json(
        json!({"ignoreFiles": ["vendor/**"]}),
        &root,
        LintPatch::default(),
    )
    .unwrap();
    assert!(config.is_ignored(&root.join("vendor/reset.css")));
    assert!(!config.is_ignored(&root.join("src/reset.css")));
    assert!(!config.is_ignored(&cwd.join("vendor/reset.css")));
}

#[test]
fn disable_flags_reach_the_lint_run() {
    let cli = Cli::try_parse_from([
        "oxstyle",
        "--report-needless-disables",
        "--report-unscoped-disables",
    ])
    .unwrap();
    let config = loaded_with(
        json!({"rules": {"block-no-empty": true}}),
        super::cli_patch(&cli),
    );
    let source = "/* stylelint-disable */\na { color: red; }\n";
    let (report, _) = lint_source(source, None, &config, &cli);
    let rules: Vec<_> = report.results[0]
        .warnings
        .iter()
        .map(|warning| warning.rule.as_deref())
        .collect();
    assert!(rules.contains(&Some("--report-needless-disables")));
    assert!(rules.contains(&Some("--report-unscoped-disables")));
}

#[test]
fn a_false_flag_leaves_the_configured_report_alone() {
    let cli = Cli::try_parse_from(["oxstyle"]).unwrap();
    let patch = oxstyle::LintFlags {
        report_needless_disables: Some(false),
        ..oxstyle::LintFlags::default()
    }
    .patch();
    let config = loaded_with(
        json!({"rules": {"block-no-empty": true}, "reportNeedlessDisables": true}),
        patch,
    );
    let source = "/* stylelint-disable */\na { color: red; }\n";
    let (report, _) = lint_source(source, None, &config, &cli);
    assert!(
        report.results[0]
            .warnings
            .iter()
            .any(|warning| warning.rule.as_deref() == Some("--report-needless-disables"))
    );
}

#[test]
fn a_true_flag_replaces_the_configured_report_as_a_whole() {
    let cli = Cli::try_parse_from(["oxstyle"]).unwrap();
    let config_json = json!({
        "rules": {"block-no-empty": true},
        "reportNeedlessDisables": [true, {"except": ["block-no-empty"]}],
    });
    let source = "/* stylelint-disable block-no-empty */\na { color: red; }\n";
    let reports_needless = |patch: LintPatch| {
        let config = loaded_with(config_json.clone(), patch);
        let (report, _) = lint_source(source, None, &config, &cli);
        report.results[0]
            .warnings
            .iter()
            .any(|warning| warning.rule.as_deref() == Some("--report-needless-disables"))
    };
    assert!(!reports_needless(LintPatch::default()));
    let flag = oxstyle::LintFlags {
        report_needless_disables: Some(true),
        ..oxstyle::LintFlags::default()
    }
    .patch();
    assert!(reports_needless(flag));
}

#[test]
fn a_rule_set_to_null_is_in_scope_for_invalid_scope_disables() {
    let cli = Cli::try_parse_from(["oxstyle"]).unwrap();
    let config = loaded_with(
        json!({
            "rules": {"block-no-empty": null},
            "reportInvalidScopeDisables": true,
        }),
        LintPatch::default(),
    );
    let source = "/* stylelint-disable block-no-empty, color-no-hex */\na { color: red; }\n";
    let (report, _) = lint_source(source, None, &config, &cli);
    let invalid: Vec<_> = report.results[0]
        .warnings
        .iter()
        .filter(|warning| warning.rule.as_deref() == Some("--report-invalid-scope-disables"))
        .collect();
    assert_eq!(invalid.len(), 1);
    assert!(
        invalid[0].text.contains("color-no-hex"),
        "{}",
        invalid[0].text
    );
}

#[test]
fn colour_and_validate_flags_parse() {
    assert!(Cli::try_parse_from(["oxstyle", "--color", "--no-color"]).is_err());
    let cli = Cli::try_parse_from(["oxstyle", "--no-color"]).unwrap();
    assert_eq!(cli.color_flag(), ColorChoice::Never);

    let cli = Cli::try_parse_from(["oxstyle", "--no-validate", "--validate"]).unwrap();
    assert!(cli.validate());
    let cli = Cli::try_parse_from(["oxstyle", "--no-validate"]).unwrap();
    assert!(!cli.validate());
}

#[test]
fn custom_syntax_overrides_the_extension() {
    let cli = Cli::try_parse_from(["oxstyle", "--custom-syntax", "postcss-scss"]).unwrap();
    let config = loaded(json!({"rules": {"block-no-empty": true}}));
    let (report, _) = lint_source("a { b { } }", None, &config, &cli);
    assert!(
        report.results[0]
            .warnings
            .iter()
            .all(|warning| warning.rule.as_deref() != Some("CssSyntaxError"))
    );
}
