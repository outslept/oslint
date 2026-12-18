//! Controls the newline after the closing brace of `@if` (`scss/at-if-closing-brace-newline-after`).

use serde_json::Value;

use super::common::{Tree, tree};
use crate::{
    context::LintContext, diagnostic::Fix, rules::CssRule, utils::options::secondary_bool,
};

crate::define_oxstyle_rule! {
    /// Require a newline after the closing brace of `@if` unless followed by `@else`.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/at-if-closing-brace-newline-after/README.md>
    ///
    /// ### What it does
    ///
    /// Require or disallow a newline after the closing brace of `@if` statements. This rule
    /// might have conflicts with Stylelint's core rule
    /// [`block-closing-brace-newline-after`](https://stylelint.io/user-guide/rules/block-closing-brace-newline-after)
    /// if it doesn't have `"ignoreAtRules": ["if"]` in a `.stylelintrc` config file. That's
    /// because an `@if { ... }` statement can be successfully parsed as an at-rule with a
    /// block. You might also want to set `"ignoreAtRules": ["else"]` for another stylelint's
    /// core rule -
    /// [`at-rule-empty-line-before`](https://stylelint.io/user-guide/rules/at-rule-empty-line-before)
    /// that could be forcing empty lines before at-rules (including `@else`s that follow `@if`s
    /// or other `@else`s).
    ///
    /// ### Why is this bad?
    ///
    /// The newline after an `@if` closing brace separates the block from the following code and
    /// keeps nested conditionals readable.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// a {
    ///   @if ($x == 1) {
    ///     // ...
    ///   } width: 10px; // No @else - should have a newline
    /// }
    ///
    /// @if ($x == 1) {
    ///   // ...
    /// } // Has @else - shouldn't have a newline
    /// @else { }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// a {
    ///   @if ($x == 1) {}
    ///   width: 10px;
    /// }
    ///
    /// @if ($x == 1) {
    ///   // ...
    /// } @else {} // Has @else, so no newline needed
    ///
    /// @if ($x == 1) { }@else { }
    /// ```
    "scss/at-if-closing-brace-newline-after", style, fix = fix;
    #[derive(Debug, Clone)]
    pub struct ScssAtIfClosingBraceNewlineAfter {
        disable_fix: bool,
    }
}

impl CssRule for ScssAtIfClosingBraceNewlineAfter {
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
        check_conditional_brace_newline(
            ctx,
            &tree,
            "if",
            "Expected newline after \"}\" of @if statement",
            "Unexpected newline after \"}\" of @if statement",
            self.disable_fix,
        );
    }
}

crate::impl_rule_runner!(ScssAtIfClosingBraceNewlineAfter, run_once);

pub(super) fn check_conditional_brace_newline(
    ctx: &mut LintContext<'_>,
    tree: &Tree<'_>,
    at_rule_name: &str,
    expected: &'static str,
    rejected: &'static str,
    disable_fix: bool,
) {
    let newline = if tree.source.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    for (id, _) in tree.nodes.iter().enumerate().skip(1) {
        let Some(rule) = tree.nodes[id].at_rule() else {
            continue;
        };
        if rule.name != at_rule_name {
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
            (rejected, " ")
        } else {
            if has_newline {
                continue;
            }
            (expected, newline)
        };
        let fix = (!disable_fix).then(|| {
            Fix::single(
                oxc_css_parser::Span {
                    start: next.before_start,
                    end: next.start,
                },
                replacement,
            )
        });
        ctx.report_with_fix(
            "scss/at-if-closing-brace-newline-after",
            report_span,
            message,
            fix,
        );
        let _ = newline;
    }
}
