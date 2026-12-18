use crate::context::LintContext;
use crate::rules::CssRule;
use crate::utils::is_js_whitespace;
use oxc_css_parser::token::CommentKind;
use serde_json::Value;

crate::define_oxstyle_rule! {
    /// Disallow empty comments.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/comment-no-empty>
    ///
    /// ### What it does
    ///
    /// Reports standard CSS block comments (`/* ... */`) whose body is empty
    /// or consists only of whitespace. Single-line `//` comments in SCSS and
    /// Less are ignored.
    ///
    /// ### Why is this bad?
    ///
    /// An empty comment carries no information and is usually a leftover from
    /// editing.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// /**/
    /// /* */
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// /* comment */
    /// ```
    "comment-no-empty", suspicious, recommended = true,
    short_description = "Disallow empty comments.";
    #[derive(Debug, Clone)]
    pub struct CommentNoEmpty {}
}

pub const REJECTED_MSG: &str = "Empty comment";

impl CssRule for CommentNoEmpty {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        (primary?.as_bool() == Some(true)).then_some(Self {})
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let comments = ctx.comments;
        for comment in comments {
            if comment.kind != CommentKind::Block || !comment.content.chars().all(is_js_whitespace)
            {
                continue;
            }
            ctx.report(Self::NAME, comment.span, REJECTED_MSG);
        }
    }
}

crate::impl_rule_runner!(CommentNoEmpty, run_once);

#[cfg(test)]
mod tests {
    use super::{CommentNoEmpty, REJECTED_MSG};
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    const RULE_NAME: &str = CommentNoEmpty::NAME;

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
