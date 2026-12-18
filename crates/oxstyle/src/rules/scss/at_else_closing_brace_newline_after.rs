//! Controls the newline after the closing brace of `@else` (`scss/at-else-closing-brace-newline-after`).

use serde_json::Value;

use super::common::{Tree, tree};
use crate::{
    context::LintContext, diagnostic::Fix, rules::CssRule, utils::options::secondary_bool,
};

crate::define_oxstyle_rule! {
    /// Require a newline after the closing brace of `@else`.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/at-else-closing-brace-newline-after/README.md>
    ///
    /// ### What it does
    ///
    /// Require or disallow a newline after the closing brace of `@else` statements. This rule
    /// might have conflicts with Stylelint's core rule
    /// [`block-closing-brace-newline-after`](https://stylelint.io/user-guide/rules/block-closing-brace-newline-after)
    /// if it doesn't have `"ignoreAtRules": ["else"]` in a `.stylelintrc` config file. That's
    /// because an `@else { ... }` statement can be successfully parsed as an at-rule with a
    /// block. You might also want to set `"ignoreAtRules": ["else"]` for another Stylelint's
    /// core rule -
    /// [`at-rule-empty-line-before`](https://stylelint.io/user-guide/rules/at-rule-empty-line-before)
    /// that could be forcing empty lines before at-rules (including `@else`s that follow `@if`s
    /// or other `@else`s).
    ///
    /// ### Why is this bad?
    ///
    /// Inside an `@if`/`@else` chain, only the final `@else` should have a newline after its
    /// closing brace so the chain reads as one statement.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// a {
    ///   @if ($x == 1) {
    ///     // ...
    ///   } @else {
    ///     // ...
    ///   } width: 10px; // No @else after, so should have a newline
    /// }
    ///
    /// @if ($x == 1) {
    ///   // ...
    /// } @else if { } // Has @else after it, so shouldn't have a newline
    /// @else { }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// a {
    ///   @if ($x == 1) {} @else {}
    ///   width: 10px;
    /// }
    ///
    /// a {
    ///   @if ($x == 1) {
    ///     // ...
    ///   } @else if {
    ///     // ...
    ///   } @else {}
    ///
    ///   width: 10px;
    /// }
    ///
    /// a {
    ///   @if ($x == 1) { } @else if { }@else { }
    ///
    ///   width: 10px;
    /// }
    /// ```
    "scss/at-else-closing-brace-newline-after", style, fix = fix;
    #[derive(Debug, Clone)]
    pub struct ScssAtElseClosingBraceNewlineAfter {
        disable_fix: bool,
    }
}

impl CssRule for ScssAtElseClosingBraceNewlineAfter {
    fn from_configuration(primary: Option<&Value>, secondary: Option<&Value>) -> Option<Self> {
        if primary?.as_str()? != "always-last-in-chain" {
            return None;
        }
        let secondary = secondary.and_then(Value::as_object);
        Some(Self {
            disable_fix: secondary_bool(secondary, "disableFix").unwrap_or(false),
        })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        let newline = if tree.source.contains("\r\n") {
            "\r\n"
        } else {
            "\n"
        };
        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            let Some(rule) = tree.nodes[id].at_rule() else {
                continue;
            };
            if rule.name != "else" {
                continue;
            }
            let Some(next_id) = tree.next_sibling(id) else {
                continue;
            };
            let next = &tree.nodes[next_id];
            let has_newline = next.before.contains('\n');
            let is_else = next
                .at_rule()
                .is_some_and(|rule| rule.name == "else" || rule.name == "elseif");
            let node = &tree.nodes[id];
            let report_span = oxc_css_parser::Span {
                start: node.start + node.text.len() as u32,
                end: node.start + node.text.len() as u32,
            };
            let (message, replacement) = if is_else {
                if !has_newline {
                    continue;
                }
                ("Unexpected newline after \"}\" of @else statement", " ")
            } else {
                if has_newline {
                    continue;
                }
                ("Expected newline after \"}\" of @else statement", newline)
            };
            let fix = (!self.disable_fix).then(|| {
                Fix::single(
                    oxc_css_parser::Span {
                        start: next.before_start,
                        end: next.start,
                    },
                    replacement,
                )
            });
            ctx.report_with_fix(Self::NAME, report_span, message, fix);
            let _ = Tree::<'_>::node_text;
        }
    }
}

crate::impl_rule_runner!(ScssAtElseClosingBraceNewlineAfter, run_once);
