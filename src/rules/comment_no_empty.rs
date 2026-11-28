//! Disallow empty comments (`comment-no-empty`).
//!
//! # Checked Constructs
//!
//! 1. **Standard block comments (`/* ... */`)**: Reports any CSS block comment
//!    whose interior text is empty or consists solely of whitespace
//!    (`comment.text.length === 0`).
//! 2. **Ignored comments**: Ignores non-standard single-line comments (`//`)
//!    in preprocessors such as SCSS and Less (`isStandardSyntaxComment`).

use crate::context::LintContext;
use crate::diagnostic::Severity;
use crate::rules::Rule;
use oxc_css_parser::token::{Comment, CommentKind};
use serde_json::Value;

crate::define_stx_lint! {
    /// Disallow empty comments.
    ///
    /// Reports standard CSS block comments (`/* ... */`) that contain no text
    /// or only whitespace, while ignoring preprocessor single-line (`//`)
    /// comments.
    "comment-no-empty", suspicious, recommended = true,
    short_description = "Disallow empty comments.";

    pub struct CommentNoEmpty {
        /// Diagnostic severity level.
        pub severity: Severity,
    }
}

/// Diagnostic message reported when a block comment is empty.
pub const REJECTED_MSG: &str = "Empty comment";

impl CommentNoEmpty {
    /// Constructs the rule from its primary configuration option.
    #[must_use]
    pub fn from_config(primary: &Value, severity: Severity) -> Option<Self> {
        if primary.as_bool() != Some(true) {
            return None;
        }
        Some(Self { severity })
    }
}

impl Rule for CommentNoEmpty {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn check_comment<'a>(&self, comment: &'a Comment<'a>, ctx: &mut LintContext<'a>) {
        if comment.kind != CommentKind::Block {
            return;
        }
        if !comment.content.trim().is_empty() {
            return;
        }
        ctx.report(self.name(), comment.span, REJECTED_MSG.to_string());
    }
}

#[cfg(test)]
mod tests {
    use super::REJECTED_MSG;
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    const RULE_NAME: &str = "comment-no-empty";

    #[test]
    fn default_config() {
        let pass = [
            "/* comment */",
            "/*\n multi-line comment\n */\n",
            "a { color: red; /* comment */ }",
        ];
        let fail = [
            reject("/**/", None, REJECTED_MSG, (1, 1, 1, 5)),
            reject(" /* */", None, REJECTED_MSG, (1, 2, 1, 7)),
            reject("\n/*\n*/", None, REJECTED_MSG, (2, 1, 3, 3)),
            reject("\n /*\r\n*/", None, REJECTED_MSG, (2, 2, 3, 3)),
            reject("/*\t\t*/", None, REJECTED_MSG, (1, 1, 1, 7)),
            reject(
                "a {/*\r\n*/\n color: red;}",
                None,
                REJECTED_MSG,
                (1, 4, 2, 3),
            ),
        ];
        Tester::new(RULE_NAME, json!([true]), pass, fail).test();
    }

    #[test]
    fn scss_syntax() {
        let pass = ["//", "a { color: red; } // "];
        Tester::new(RULE_NAME, json!([true]), pass, [])
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn less_and_utf8_edge_cases() {
        let pass = ["//", "a { color: red; } //   ", "/* 🎨 */", "/* ! */"];
        let fail = [reject_warnings(
            "a /* */ { color: /*\t*/ red; }",
            None,
            vec![
                (REJECTED_MSG.to_string(), (1, 3, 1, 8)),
                (REJECTED_MSG.to_string(), (1, 18, 1, 23)),
            ],
        )];
        Tester::new(RULE_NAME, json!([true]), pass, fail)
            .with_custom_syntax("postcss-less")
            .test();
    }
}
