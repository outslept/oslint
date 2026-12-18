//! Disallows `null` comparisons in `@if` (`scss/at-if-no-null`).

use serde_json::Value;

use super::common::tree;
use crate::{context::LintContext, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Disallow `@if ... == null` and `@if ... != null`.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/at-if-no-null/README.md>
    ///
    /// ### What it does
    ///
    /// Compare a value directly in the condition instead of checking it against `null`.
    ///
    /// ### Why is this bad?
    ///
    /// In Sass `null` is falsey, so explicit comparisons with `null` are usually redundant.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// a {
    ///     @if $x == null {}
    /// }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// a {
    ///     @if $x {}
    /// }
    /// ```
    "scss/at-if-no-null", style;
    #[derive(Debug, Clone)]
    pub struct ScssAtIfNoNull;
}

impl CssRule for ScssAtIfNoNull {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        (primary?.as_bool() == Some(true)).then_some(Self)
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            let Some(rule) = tree.nodes[id].at_rule() else {
                continue;
            };
            if rule.name != "if" && rule.name != "else" {
                continue;
            }
            let condition = if rule.name == "if" {
                rule.params.trim()
            } else {
                let Some(rest) = rule.params.strip_prefix("if") else {
                    continue;
                };
                if rest
                    .as_bytes()
                    .first()
                    .is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_' || *b == b'-')
                {
                    continue;
                }
                rest.trim()
            };
            if condition.is_empty() || has_null_guard(condition) {
                continue;
            }
            let message = if has_equals_null(condition) {
                "Expected @if not statement rather than @if statement == null"
            } else if has_not_equals_null(condition) {
                "Expected @if statement rather than @if statement != null"
            } else {
                continue;
            };
            ctx.report(Self::NAME, tree.word_span(id, condition), message);
        }
    }
}

crate::impl_rule_runner!(ScssAtIfNoNull, run_once);

fn token_ends_here(rest: &str) -> bool {
    !rest
        .as_bytes()
        .first()
        .is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_' || *b == b'-')
}

fn after_operator<'a>(condition: &'a str, operator: &str) -> impl Iterator<Item = &'a str> {
    condition
        .match_indices(operator)
        .filter_map(move |(index, _)| {
            let rest = condition.get(index + operator.len()..)?;
            Some(rest.trim_start())
        })
}

fn has_equals_null(condition: &str) -> bool {
    after_operator(condition, "==").any(|rest| {
        rest.strip_prefix("null").is_some_and(token_ends_here)
            && rest.len() >= 4
            && !condition_has_other(condition, rest)
    })
}

fn condition_has_other(_condition: &str, _rest: &str) -> bool {
    false
}

fn has_not_equals_null(condition: &str) -> bool {
    after_operator(condition, "!=")
        .any(|rest| rest.strip_prefix("null").is_some_and(token_ends_here))
}

fn has_null_guard(condition: &str) -> bool {
    after_operator(condition, "!=").any(|rest| {
        let Some(tail) = rest.strip_prefix("null") else {
            return false;
        };
        let trimmed = tail.trim_start();
        if trimmed.len() == tail.len() {
            return false;
        }
        let Some(after_and) = trimmed.strip_prefix("and") else {
            return false;
        };
        token_ends_here(after_and)
    })
}
