//! Specify a pattern for comments (`comment-pattern`).
//!
//! # Checked Constructs
//!
//! 1. **All comments (`root.walkComments`)**:
//!    - Checks both standard CSS block comments (`/* ... */`) and preprocessor
//!      single-line comments (`// ...` in SCSS and Less).
//!    - Strips the comment delimiters (`/*` and `*/`, or leading `//`) and trims
//!      leading and trailing whitespace to match PostCSS's `comment.text` property
//!      before testing against the configured regular expression.

use crate::context::LintContext;
use crate::rules::CssRule;
use regex::{Regex, RegexBuilder};
use serde_json::Value;

crate::define_oxstyle_rule! {
    /// Specify a pattern for comments.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/comment-pattern>
    ///
    /// ### What it does
    ///
    /// Requires the trimmed text inside every CSS block comment (`/* ... */`) and
    /// preprocessor line comment (`// ...`) to match the configured regular expression.
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to enforce a convention. For example, require `^[A-Z]`, so that comments
    /// read as sentences.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// /*not starting with foo*/
    /// a { color: red; }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// /*foo at the beginning*/
    /// a { color: red; }
    /// ```
    "comment-pattern", style,
    short_description = "Specify a pattern for comments.";
    #[derive(Debug, Clone)]
    pub struct CommentPattern {
        /// Raw pattern string as configured, preserved for diagnostic formatting.
        raw_pattern: String,
        /// Compiled regular expression used to test trimmed comment text.
        regex: Regex,
    }
}

/// Formats the diagnostic message when a comment does not match `pattern`.
#[must_use]
#[inline]
pub fn expected_msg(pattern: &str) -> String {
    format!("Expected comment to match pattern \"{pattern}\"")
}

impl CommentPattern {
    /// Constructs a [`CommentPattern`] rule instance from the primary configuration value.
    pub fn from_config(primary: &Value) -> Option<Self> {
        let s = primary.as_str()?;
        let regex = compile_pattern(s)?;
        Some(Self {
            raw_pattern: s.to_string(),
            regex,
        })
    }
}

/// Compiles a primary option string into a [`Regex`], supporting both plain strings
/// (`"foo-.+"`) and JavaScript `/pattern/flags` literals (`"/foo-.+/i"`).
fn compile_pattern(s: &str) -> Option<Regex> {
    if let Some(rest) = s.strip_prefix('/')
        && let Some(rel_last_slash) = rest.rfind('/')
        && rel_last_slash > 0
    {
        let pattern = &rest[..rel_last_slash];
        let flags = &rest[rel_last_slash + 1..];
        if flags
            .bytes()
            .all(|b| matches!(b, b'd' | b'g' | b'i' | b'm' | b's' | b'u' | b'v' | b'y'))
            && let Ok(re) = RegexBuilder::new(pattern)
                .case_insensitive(flags.contains('i'))
                .multi_line(flags.contains('m'))
                .dot_matches_new_line(flags.contains('s'))
                .build()
        {
            return Some(re);
        }
    }
    Regex::new(s).ok()
}

impl CssRule for CommentPattern {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        Self::from_config(primary?)
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let comments = ctx.comments;
        for comment in comments {
            let raw = ctx.slice(comment.span);
            let text = extract_comment_text(raw);
            if self.regex.is_match(text) {
                continue;
            }
            ctx.report(Self::NAME, comment.span, expected_msg(&self.raw_pattern));
        }
    }
}

crate::impl_rule_runner!(CommentPattern, run_once);

#[must_use]
#[inline]
fn extract_comment_text(raw: &str) -> &str {
    if raw.len() >= 4 && raw.starts_with("/*") && raw.ends_with("*/") {
        raw[2..raw.len() - 2].trim()
    } else if let Some(rest) = raw.strip_prefix("/*") {
        rest.trim()
    } else if let Some(rest) = raw.strip_prefix("//") {
        rest.trim()
    } else {
        raw.trim()
    }
}

#[cfg(test)]
mod tests {
    use super::expected_msg;
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    const RULE_NAME: &str = "comment-pattern";

    #[test]
    fn regex_pattern() {
        let pattern = "/foo-.+/";
        let pass = [
            "/* foo-valid yay */",
            "/* foo--\nmulti-line\n\n\r\n\r\n\n\r\n\t\n*/",
        ];
        let fail = [
            reject("/* not foo- */", None, expected_msg(pattern), (1, 1, 1, 15)),
            reject("/**/", None, expected_msg(pattern), (1, 1, 1, 5)),
        ];
        Tester::new(RULE_NAME, json!([pattern]), pass, fail).test();
    }

    #[test]
    fn string_pattern() {
        let pattern = "foo-.+";
        let pass = [
            "/* foo-valid yay */",
            "/* foo--\nmulti-line\n\n\r\n\r\n\n\r\n\t\n*/",
        ];
        let fail = [
            reject("/* not foo- */", None, expected_msg(pattern), (1, 1, 1, 15)),
            reject("/**/", None, expected_msg(pattern), (1, 1, 1, 5)),
        ];
        Tester::new(RULE_NAME, json!([pattern]), pass, fail).test();
    }

    #[test]
    fn scss() {
        let pattern = "/foo-.+/";
        let pass = ["a {} // foo-ok", "// foo-ok"];
        let fail = [reject(
            "a {} // not-foo",
            None,
            expected_msg(pattern),
            (1, 6, 1, 16),
        )];
        Tester::new(RULE_NAME, json!([pattern]), pass, fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn less() {
        let pattern = "/^todo:/i";
        let pass = ["a {} // TODO: refactor", "/* todo: check */"];
        let fail = [reject(
            "a {} // note: refactor",
            None,
            expected_msg(pattern),
            (1, 6, 1, 23),
        )];
        Tester::new(RULE_NAME, json!([pattern]), pass, fail)
            .with_custom_syntax("postcss-less")
            .test();
    }

    #[test]
    fn regex_flags_case_insensitive_multiline_dotall() {
        let pass = ["/* TODO: fix */", "/* todo: fix */", "/* ToDo: fix */"];
        let fail = [reject(
            "/* NOTE: fix */",
            None,
            expected_msg("/^todo:/i"),
            (1, 1, 1, 16),
        )];
        Tester::new(RULE_NAME, json!(["/^todo:/i"]), pass, fail).test();

        let pass_dotall = ["/* start\nmiddle\nend */"];
        let fail_dotall = [reject(
            "/* start\nmiddle */",
            None,
            expected_msg("/^start.*end$/s"),
            (1, 1, 2, 10),
        )];
        Tester::new(
            RULE_NAME,
            json!(["/^start.*end$/s"]),
            pass_dotall,
            fail_dotall,
        )
        .test();

        let pass_multiline = ["/* header\nfoo-line\nfooter */"];
        let fail_multiline = [reject(
            "/* header\nbar-line\nfooter */",
            None,
            expected_msg("/^foo-line$/m"),
            (1, 1, 3, 10),
        )];
        Tester::new(
            RULE_NAME,
            json!(["/^foo-line$/m"]),
            pass_multiline,
            fail_multiline,
        )
        .test();
    }

    #[test]
    fn plain_string_with_slashes_not_treated_as_regex_flags() {
        let pattern = "/path/to/file";
        let pass = ["/* see /path/to/file for details */"];
        let fail = [
            reject(
                "/* see /path/to/other */",
                None,
                expected_msg(pattern),
                (1, 1, 1, 25),
            ),
            reject(
                "/* see /PATH/TO/FILE */",
                None,
                expected_msg(pattern),
                (1, 1, 1, 24),
            ),
        ];
        Tester::new(RULE_NAME, json!([pattern]), pass, fail).test();
    }

    #[test]
    fn double_slash_string_pattern_not_treated_as_empty_regex() {
        let pattern = "//";
        let pass = ["/* https://example.com */"];
        let fail = [reject(
            "/* plain comment */",
            None,
            expected_msg(pattern),
            (1, 1, 1, 20),
        )];
        Tester::new(RULE_NAME, json!([pattern]), pass, fail).test();
    }

    #[test]
    fn important_and_whitespace_only_comments() {
        let pattern = "^!";
        let pass = ["/*! copyright 2026 */"];
        let fail = [
            reject(
                "/* copyright 2026 */",
                None,
                expected_msg(pattern),
                (1, 1, 1, 21),
            ),
            reject("/*   \n\t  */", None, expected_msg(pattern), (1, 1, 2, 6)),
        ];
        Tester::new(RULE_NAME, json!([pattern]), pass, fail).test();
    }

    #[test]
    fn unicode_and_multiple_comments() {
        let pattern = "^Привет";
        let pass = ["/* Привет мир */ a { color: red; } /* Привет снова */"];
        let fail = [reject_warnings(
            "/* Здравствуйте */ a { color: red; } /* Пока */",
            None,
            vec![
                (expected_msg(pattern), (1, 1, 1, 19)),
                (expected_msg(pattern), (1, 38, 1, 48)),
            ],
        )];
        Tester::new(RULE_NAME, json!([pattern]), pass, fail).test();
    }
}
