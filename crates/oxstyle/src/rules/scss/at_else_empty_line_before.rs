//! Disallows an empty line before `@else` (`scss/at-else-empty-line-before`).

use serde_json::Value;

use super::common::tree;
use crate::{context::LintContext, diagnostic::Fix, rules::CssRule, utils::has_empty_line};

crate::define_oxstyle_rule! {
    /// Disallow an empty line before `@else`.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/at-else-empty-line-before/README.md>
    ///
    /// ### What it does
    ///
    /// Require an empty line or disallow empty lines before `@`-else. `@if` and `@else`
    /// statements might need to have different behavior than all the other at-rules. For that
    /// you might need to set `"ignoreAtRules": ["else"]` for Stylelint's core rule
    /// [`at-rule-empty-line-before`](https://stylelint.io/user-guide/rules/at-rule-empty-line-before).
    /// But that would make you unable to disallow empty lines before `@else` while forcing it
    /// to be on a new line. This rule is designed to solve exactly that.
    ///
    /// ### Why is this bad?
    ///
    /// Blank lines before `@else` should either separate the whole chain or stay out of it;
    /// mixing both splits the branches visually.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// @if ($x == 1) {
    ///   // ...
    /// }
    ///
    /// @else {}
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// @if ($x == 1) {
    ///   // ...
    /// } @else if ($x == 2) {
    ///   // ...
    /// } @else {}
    ///
    /// a {
    ///   @if ($x == 1) {
    ///     // ...
    ///   }
    ///   @else ($x == 2) {
    ///     // ...
    ///   }
    /// }
    /// ```
    "scss/at-else-empty-line-before", style, fix = fix;
    #[derive(Debug, Clone)]
    pub struct ScssAtElseEmptyLineBefore;
}

impl CssRule for ScssAtElseEmptyLineBefore {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        if primary?.as_str()? != "never" {
            return None;
        }
        Some(Self)
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            let Some(rule) = tree.nodes[id].at_rule() else {
                continue;
            };
            if rule.name != "else" {
                continue;
            }
            let node = &tree.nodes[id];
            if !has_empty_line(node.before) {
                continue;
            }
            ctx.report_with_fix(
                Self::NAME,
                tree.word_span(id, "@else"),
                "Unexpected empty line before @else",
                Fix::single(
                    oxc_css_parser::Span {
                        start: node.before_start,
                        end: node.start,
                    },
                    " ",
                ),
            );
        }
    }
}

crate::impl_rule_runner!(ScssAtElseEmptyLineBefore, run_once);
