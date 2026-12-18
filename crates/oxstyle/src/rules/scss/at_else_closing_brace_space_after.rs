//! Controls the space after the closing brace of `@else` (`scss/at-else-closing-brace-space-after`).

use serde_json::Value;

use super::common::{Tree, tree};
use crate::{context::LintContext, diagnostic::Fix, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Require or reject a single space after the closing brace of `@else` before `@else`.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/at-else-closing-brace-space-after/README.md>
    ///
    /// ### What it does
    ///
    /// Require a single space or disallow whitespace after the closing brace of `@else`
    /// statements. This rule might have conflicts with Stylelint's core
    /// [`block-closing-brace-space-after`](https://stylelint.io/user-guide/rules/block-closing-brace-space-after)
    /// rule if the latter is set up in your `.stylelintrc` config file.
    ///
    /// ### Why is this bad?
    ///
    /// Consistent spacing after `@else` braces keeps chained conditions readable.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// @if ($x == 1) {
    ///   // ...
    /// } @else if ($x == 2) {
    ///   // ...
    /// }@else {}
    ///
    /// @if ($x == 1) {
    ///   // ...
    /// } @else if ($x == 2) {
    ///   // ...
    /// }
    /// @else { }
    ///
    /// // `@else if` has a space and a newline after the closing brace
    /// @if ($x == 1) {
    ///   // ...
    /// } @else if ($x == 2) {
    ///   // ...
    /// }
    /// @else { }
    ///
    /// @if ($x == 1) {
    ///   // ...
    /// } @else if ($x == 2) {
    ///   // ...
    /// }  @else { } // Two spaces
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
    ///   } @else ($x == 2) {
    ///     // ...
    ///   }
    ///   width: 10px;
    /// }
    ///
    /// @if ($x == 1) { } @else if ($x == 2) {
    ///   // ...
    /// } @include x;
    ///
    /// @if ($x == 1) {
    ///   // ...
    /// } @else if ($x == 2) {
    ///   // ...
    /// } @include x;
    /// ```
    "scss/at-else-closing-brace-space-after", style, fix = fix;
    #[derive(Debug, Clone)]
    pub struct ScssAtElseClosingBraceSpaceAfter {
        always: bool,
    }
}

impl CssRule for ScssAtElseClosingBraceSpaceAfter {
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
            if !next.at_rule().is_some_and(|rule| rule.name == "else") {
                continue;
            }
            let has_space_after = next.before == " ";
            let has_whitespace_after = !next.before.is_empty();
            let (message, replacement) = if self.always && !has_space_after {
                ("Expected single space after \"}\" of @else statement", " ")
            } else if !self.always && has_whitespace_after {
                ("Unexpected space after \"}\" of @else statement", "")
            } else {
                continue;
            };
            let node = &tree.nodes[id];
            let report_span = oxc_css_parser::Span {
                start: node.start + node.text.len() as u32,
                end: node.start + node.text.len() as u32,
            };
            ctx.report_with_fix(
                Self::NAME,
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
            let _ = Tree::<'_>::node_text;
        }
    }
}

crate::impl_rule_runner!(ScssAtElseClosingBraceSpaceAfter, run_once);
