//! Controls whitespace before `(` in mixin declarations (`scss/at-mixin-parentheses-space-before`).

use serde_json::Value;

use super::common::{space_before_violation, tree};
use crate::{context::LintContext, diagnostic::Fix, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Require or disallow a space before `(` in `@mixin`.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/at-mixin-parentheses-space-before/README.md>
    ///
    /// ### What it does
    ///
    /// Require or disallow a space before `@mixin` parentheses.
    ///
    /// ### Why is this bad?
    ///
    /// Consistent spacing before `@mixin` parentheses matches the rest of the file.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// @mixin foo($arg) { }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// @mixin foo ($arg) { }
    /// ```
    "scss/at-mixin-parentheses-space-before", style, fix = fix;
    #[derive(Debug, Clone)]
    pub struct ScssAtMixinParenthesesSpaceBefore {
        always: bool,
    }
}

impl CssRule for ScssAtMixinParenthesesSpaceBefore {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let always = match primary?.as_str()? {
            "always" => true,
            "never" => false,
            _ => return None,
        };
        Some(Self { always })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            let Some(rule) = tree.nodes[id].at_rule() else {
                continue;
            };
            if rule.name != "mixin" {
                continue;
            }
            let Some(index) = rule.params.find('(') else {
                continue;
            };
            if !space_before_violation(rule.params, index, self.always) {
                continue;
            }
            let message = if self.always {
                "Expected a single space before parentheses in mixin declaration"
            } else {
                "Unexpected whitespace before parentheses in mixin declaration"
            };
            let name = rule.params[..index].trim_end();
            let new_params = format!(
                "{name}{}{}",
                if self.always { " " } else { "" },
                &rule.params[index..]
            );
            let fix = Fix::single(rule.params_span, new_params).with_node(tree.nodes[id].range);
            let report_index = 1 + rule.name.len() + rule.after_name.len() + index;
            ctx.report_with_fix(
                Self::NAME,
                tree.index_span(id, report_index, Some(report_index)),
                message,
                fix,
            );
        }
    }
}

crate::impl_rule_runner!(ScssAtMixinParenthesesSpaceBefore, run_once);
