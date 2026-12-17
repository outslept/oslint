//! OSlint lints and fixes CSS, SCSS, Sass, and Less stylesheets.
//!
//! See [`rules`] for rule configuration and CSS examples, and [`utils`] for the
//! source, AST, and configuration helpers used by rule implementations.

pub mod cli;
pub mod config;
pub mod format;
mod lint;
pub mod project;
pub mod rules;
pub mod utils;

pub use lint::LintPatch;
pub(crate) use lint::context;
pub use lint::diagnostic;
pub use lint::diagnostic::LineIndex;
pub use oxc_css_parser::Syntax;
pub use project::{file_kind, runner, walk};
#[cfg(test)]
pub(crate) use rules::tester;
use std::path::Path;

/// The Stylelint release whose behavior oslint mirrors.
///
/// Rule messages, option shapes, defaults and the order of results are ported from this
/// version. Changing it is a deliberate act: re-run the conformance suite against the new
/// release and update the "Known deviations" table in `AGENTS.md` in the same change.
pub const STYLELINT_PARITY_VERSION: &str = "18.2.0";

/// Syntax of a stylesheet file, or `None` for unknown and embedded kinds.
pub fn syntax_for_path(path: &Path) -> Option<Syntax> {
    file_kind::FileKind::from_path(path)
        .filter(|kind| !kind.is_embedded())
        .map(file_kind::FileKind::syntax)
}

#[cfg(test)]
mod tests {
    use crate::{
        config::{Config, ConfigStore},
        lint::LintPatch,
        project::pass::{LintPass, lint_once},
        rules::RuleSet,
    };
    use oxc_css_parser::Syntax;

    /// Lints `source` under a JSON config.
    fn lint(source: &str, syntax: Syntax, config: &str) -> LintPass {
        let store = ConfigStore::new(Config::from_json_str(config).unwrap(), LintPatch::default());
        let resolved = store.resolve(None);
        lint_once(source, syntax, resolved.rule_set(), false)
    }

    fn lines_with_warnings(source: &str, syntax: Syntax) -> Vec<usize> {
        lint(source, syntax, r#"{"rules":{"color-hex-length":"short"}}"#)
            .warnings
            .iter()
            .map(|w| w.line)
            .collect()
    }

    #[test]
    fn disable_comments_suppress_warnings() {
        let scss = "// stylelint-disable-next-line color-hex-length\na { color: #FFFFFF; }\nb { color: #FFFFFF; }\n";
        assert_eq!(lines_with_warnings(scss, Syntax::Scss), [3]);

        let less = "a { color: #FFFFFF; } // stylelint-disable-line color-hex-length\nb { color: #FFFFFF; }\n";
        assert_eq!(lines_with_warnings(less, Syntax::Less), [2]);

        let reenabled = "/* stylelint-disable */\na { color: #FFFFFF; }\n/* stylelint-enable color-hex-length */\nb { color: #FFFFFF; }\n";
        assert_eq!(lines_with_warnings(reenabled, Syntax::Css), [4]);
    }

    #[test]
    fn prioritized_secondary_options_are_applied() {
        for (source, config) in [
            (
                "a { unknown-property: 0; }",
                r#"{"rules":{"property-no-unknown":[true,{"ignoreProperties":["unknown-property"]}]}}"#,
            ),
            (
                "a { width: calc(0px); }",
                r#"{"rules":{"length-zero-no-unit":[true,{"ignoreFunctions":["calc"]}]}}"#,
            ),
            (
                "a { opacity: round(0.12345); }",
                r#"{"rules":{"number-max-precision":[2,{"insideFunctions":{"round":5}}]}}"#,
            ),
            (
                "a {}",
                r#"{"rules":{"selector-max-type":[0,{"ignoreTypes":["a"]}]}}"#,
            ),
            (
                "a { &:hover { a { color: red; } } }",
                r#"{"rules":{"max-nesting-depth":[1,{"ignorePseudoClasses":["hover"]}]}}"#,
            ),
            (
                "a { width: custom(1xyz); }",
                r#"{"rules":{"unit-no-unknown":[true,{"ignoreFunctions":["custom"]}]}}"#,
            ),
        ] {
            let pass = lint(source, Syntax::Css, config);
            assert!(pass.warnings.is_empty(), "{source}: {:?}", pass.warnings);
        }
    }

    #[test]
    fn default_severity_and_custom_message_are_applied() {
        let pass = lint(
            "a {}",
            Syntax::Css,
            r#"{"defaultSeverity":"warning","rules":{"block-no-empty":[true,{"message":"Custom text"}]}}"#,
        );
        assert_eq!(pass.warnings.len(), 1);
        assert_eq!(pass.warnings[0].severity, "warning");
        assert_eq!(pass.warnings[0].text, "Custom text (block-no-empty)");
    }

    #[test]
    fn fatal_parse_failure_reports_syntax_error() {
        let pass = lint_once(", a {}", Syntax::Css, &RuleSet::default(), true);
        let warning = pass.parse_error.expect("expected a syntax error");
        assert_eq!(warning.rule, "CssSyntaxError");
        assert_eq!((warning.line, warning.column), (1, 1));
        assert_eq!(warning.severity, "error");
        assert!(
            lint_once("a {}", Syntax::Css, &RuleSet::default(), false)
                .parse_error
                .is_none()
        );
    }

    #[test]
    fn top_level_src_entries_match_layers() {
        const TOP_LEVEL: &[&str] = &[
            "cli.rs",
            "config",
            "format.rs",
            "lib.rs",
            "lint",
            "main.rs",
            "project",
            "rules",
            "utils",
        ];
        let mut entries: Vec<_> = std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/src"))
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        entries.sort();
        assert_eq!(entries, TOP_LEVEL);
    }
}
