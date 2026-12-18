//! Disallows loud comments (`/* */`) in Sass (`scss/comment-no-loud`).

use serde_json::Value;

use super::common::tree;
use crate::{context::LintContext, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Require `//` comments instead of `/* */`.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/comment-no-loud/README.md>
    ///
    /// ### What it does
    ///
    /// Disallow `/*`-comments. This rule only works on CSS comments (`/* */`) and ignores all
    /// double-slash (`//`) comments.
    ///
    /// ### Why is this bad?
    ///
    /// Loud `/* */` comments stay in the compiled CSS; `//` comments are stripped, which keeps
    /// the output clean.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// /* comment */
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// // comment
    /// ```
    "scss/comment-no-loud", style;
    #[derive(Debug, Clone)]
    pub struct ScssCommentNoLoud;
}

impl CssRule for ScssCommentNoLoud {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        (primary?.as_bool() == Some(true)).then_some(Self)
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            if tree.nodes[id].is_comment() && !tree.nodes[id].is_line_comment() {
                ctx.report(
                    Self::NAME,
                    tree.nodes[id].range,
                    "Expected // for comments instead of /*",
                );
            }
        }
    }
}

crate::impl_rule_runner!(ScssCommentNoLoud, run_once);
