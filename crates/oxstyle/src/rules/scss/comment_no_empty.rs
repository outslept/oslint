//! Disallows empty comments (`scss/comment-no-empty`).

use serde_json::Value;

use super::common::{NodeKind, tree};
use crate::{context::LintContext, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Disallow empty comments.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/comment-no-empty/README.md>
    ///
    /// ### What it does
    ///
    /// Reports empty block comments and empty `//` comments. It replaces Stylelint's
    /// [`comment-no-empty`](https://stylelint.io/user-guide/rules/comment-no-empty), which
    /// ignores SCSS-like comments.
    ///
    /// ### Why is this bad?
    ///
    /// An empty comment carries no information and is usually a leftover from editing.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// /**/
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// /* comment */
    /// ```
    "scss/comment-no-empty", suspicious;
    #[derive(Debug, Clone)]
    pub struct ScssCommentNoEmpty;
}

impl CssRule for ScssCommentNoEmpty {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        (primary?.as_bool() == Some(true)).then_some(Self)
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            if let NodeKind::Comment { text, .. } = tree.nodes[id].kind
                && text.trim().is_empty()
            {
                ctx.report(Self::NAME, tree.nodes[id].range, "Unexpected empty comment");
            }
        }
    }
}

crate::impl_rule_runner!(ScssCommentNoEmpty, run_once);
