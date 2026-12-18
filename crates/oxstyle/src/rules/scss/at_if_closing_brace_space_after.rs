//! Controls the space after the closing brace of `@if` (`scss/at-if-closing-brace-space-after`).

use serde_json::Value;

use super::common::{Tree, tree};
use crate::{context::LintContext, diagnostic::Fix, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Require or reject a single space after the closing brace of `@if` before `@else`.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/at-if-closing-brace-space-after/README.md>
    ///
    /// ### What it does
    ///
    /// Require a single space or disallow whitespace after the closing brace of `@if`
    /// statements. This rule might have conflicts with Stylelint's core
    /// [`block-closing-brace-space-after`](https://stylelint.io/user-guide/rules/block-closing-brace-space-after)
    /// rule if the latter is set up in your `.stylelintrc` config file.
    ///
    /// ### Why is this bad?
    ///
    /// A consistent space after `@if` braces keeps conditionals from running together on one
    /// line.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// @if ($x == 1) {
    ///   // ...
    /// }@else {}
    ///
    /// @if ($x == 1) {
    ///   // ...
    /// }
    /// @else { }
    ///
    /// // `@if` has a space and a newline after the closing brace
    /// @if ($x == 1) {
    ///   // ...
    /// }
    /// @else { }
    ///
    /// @if ($x == 1) {
    ///   // ...
    /// }  @else { } // Two spaces
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// @if ($x == 1) {
    ///   // ...
    /// } @else {}
    ///
    /// a {
    ///   @if ($x == 1) {}
    ///   width: 10px;
    /// }
    ///
    /// @if ($x == 1) { }@include x;
    ///
    /// @if ($x == 1) {
    ///   // ...
    /// } @include x;
    /// ```
    "scss/at-if-closing-brace-space-after", style, fix = fix;
    #[derive(Debug, Clone)]
    pub struct ScssAtIfClosingBraceSpaceAfter {
        always: bool,
    }
}

impl CssRule for ScssAtIfClosingBraceSpaceAfter {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let always = match primary?.as_str()? {
            "always-intermediate" => true,
            "never-intermediate" => false,
            _ => return None,
        };
        Some(Self { always })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        check_conditional_brace_space(
            ctx,
            &tree,
            "if",
            self.always,
            "Expected single space after \"}\" of @if statement",
            "Unexpected space after \"}\" of @if statement",
        );
    }
}

crate::impl_rule_runner!(ScssAtIfClosingBraceSpaceAfter, run_once);

pub(super) fn check_conditional_brace_space(
    ctx: &mut LintContext<'_>,
    tree: &Tree<'_>,
    at_rule_name: &str,
    always: bool,
    expected: &'static str,
    rejected: &'static str,
) {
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
        if !next.at_rule().is_some_and(|rule| rule.name == "else") {
            continue;
        }
        let has_space_after = next.before == " ";
        let has_whitespace_after = !next.before.is_empty();
        let (message, replacement) = if always && !has_space_after {
            (expected, " ")
        } else if !always && has_whitespace_after {
            (rejected, "")
        } else {
            continue;
        };
        let node = &tree.nodes[id];
        let report_span = oxc_css_parser::Span {
            start: node.start + node.text.len() as u32,
            end: node.start + node.text.len() as u32,
        };
        ctx.report_with_fix(
            "scss/at-if-closing-brace-space-after",
            report_span,
            message,
            Fix::single(
                oxc_css_parser::Span {
                    start: next.before_start,
                    end: next.start,
                },
                replacement,
            ),
        );
    }
}
