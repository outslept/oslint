//! Disallows parentheses around conditional at-rule expressions
//! (`scss/at-rule-conditional-no-parentheses`).

use serde_json::Value;

use super::common::tree;
use crate::{context::LintContext, diagnostic::Fix, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Disallow parentheses around `@if`, `@else if`, and `@while` expressions.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/at-rule-conditional-no-parentheses/README.md>
    ///
    /// ### What it does
    ///
    /// Reports parentheses around the condition in `@if`, `@else if`, and `@while` rules.
    ///
    /// ### Why is this bad?
    ///
    /// Sass conditionals do not need parentheses around the condition; extra parentheses add
    /// punctuation that can be mistaken for a function call.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// @if(true)
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// @if true
    /// ```
    "scss/at-rule-conditional-no-parentheses", style, fix = fix;
    #[derive(Debug, Clone)]
    pub struct ScssAtRuleConditionalNoParentheses;
}

impl CssRule for ScssAtRuleConditionalNoParentheses {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        (primary?.as_bool() == Some(true)).then_some(Self)
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            let Some(rule) = tree.nodes[id].at_rule() else {
                continue;
            };
            if !matches!(rule.name, "if" | "while" | "else") {
                continue;
            }
            let (should_report, start_index, prefix) = if rule.name == "else" {
                let Some(if_len) = else_if_prefix_len(rule.params) else {
                    continue;
                };
                let should = has_outer_parens(rule.params, if_len);
                (should, if_len, "if ")
            } else {
                (has_outer_parens(rule.params, 0), 0, "")
            };
            if !should_report {
                continue;
            }
            let node = &tree.nodes[id];
            let new_params = format!(
                "{prefix}{}",
                remove_outer_parens(&rule.params[start_index..])
            );
            let replacement = if rule.name == "else" {
                format!("@{}{}{}", rule.name, rule.after_name, new_params)
            } else {
                format!("@{} {new_params}", rule.name)
            };
            let header_span = oxc_css_parser::Span {
                start: node.start,
                end: rule.params_span.end,
            };
            let fix = Fix::single(header_span, replacement).with_node(node.range);
            let word = remove_first_if(rule.params);
            ctx.report_with_fix(
                Self::NAME,
                tree.word_span(id, &word),
                "Unexpected () used to surround statements for @-rules",
                fix,
            );
        }
    }
}

crate::impl_rule_runner!(ScssAtRuleConditionalNoParentheses, run_once);

fn else_if_prefix_len(params: &str) -> Option<usize> {
    let rest = params.strip_prefix("if")?;
    Some(if rest.starts_with(' ') { 3 } else { 2 })
}

fn remove_first_if(params: &str) -> String {
    let bytes = params.as_bytes();
    for index in 0..bytes.len() {
        if bytes[index] != b'i' || params.get(index..index + 2) != Some("if") {
            continue;
        }
        let before_ok =
            index == 0 || !(bytes[index - 1].is_ascii_alphanumeric() || bytes[index - 1] == b'_');
        let after_ok = bytes
            .get(index + 2)
            .is_none_or(|b| !(b.is_ascii_alphanumeric() || *b == b'_'));
        if before_ok && after_ok {
            return format!("{}{}", &params[..index], &params[index + 2..]);
        }
    }
    params.to_string()
}

fn has_outer_parens(params: &str, start_index: usize) -> bool {
    let trimmed = params.get(start_index..).unwrap_or("").trim();
    is_outer_parens(trimmed)
}

fn is_outer_parens(value: &str) -> bool {
    value.starts_with('(') && value.ends_with(')') && !value.contains('\n') && !value.contains('\r')
}

fn strip_outer_parens(value: &str) -> &str {
    value[1..value.len() - 1].trim()
}

fn process_logical_expression(value: &str) -> String {
    let bytes = value.as_bytes();
    let Some(keyword_len) = ["and", "or", "not"].iter().find_map(|keyword| {
        if bytes.len() < keyword.len() || !value[..keyword.len()].eq_ignore_ascii_case(keyword) {
            return None;
        }
        let mut end = keyword.len();
        if !bytes.get(end).is_some_and(u8::is_ascii_whitespace) {
            return None;
        }
        while end < bytes.len() && bytes[end].is_ascii_whitespace() {
            end += 1;
        }
        Some(end)
    }) else {
        return value.to_string();
    };
    let keyword = &value[..keyword_len];
    let after = value[keyword_len..].trim();
    if is_outer_parens(after) {
        format!("{keyword}{}", strip_outer_parens(after))
    } else {
        format!("{keyword}{}", process_logical_expression(after))
    }
}

fn remove_outer_parens(value: &str) -> String {
    let trimmed = value.trim();
    if !is_outer_parens(trimmed) {
        return value.to_string();
    }
    let bytes = trimmed.as_bytes();
    let mut depth = 0usize;
    let mut end_index = 0usize;
    for (index, &byte) in bytes.iter().enumerate() {
        if byte == b'(' {
            depth += 1;
        } else if byte == b')' {
            depth = depth.saturating_sub(1);
        }
        if depth == 0 {
            end_index = index;
            break;
        }
    }
    let inside = trimmed[1..end_index].trim();
    let after = trimmed[end_index + 1..].trim();
    if after.is_empty() {
        inside.to_string()
    } else {
        format!("{inside} {}", process_logical_expression(after))
    }
}
