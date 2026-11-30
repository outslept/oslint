//! Specifies a list of disallowed selector combinators (`selector-combinator-disallowed-list`).
//!
//! # Checked Constructs
//!
//! 1. **Standard combinators in style rules**: Inspects combinators (`>`, `+`,
//!    `~`, descendant whitespace normalized to `" "`, etc.) inside top-level
//!    and nested functional pseudo-class selectors (`:not(...)`, `:is(...)`,
//!    `:where(...)`, `:has(...)`).
//! 2. **Non-standard exclusions**: Ignores non-standard rules
//!    (`isStandardSyntaxRule`), reference combinators such as `/for/` or
//!    `/deep/`, and leading or trailing combinators in a selector container
//!    (e.g. `> a {}` or `:has(> a)`) per `isStandardSyntaxCombinator`.

use oxc_css_parser::{Span, ast::QualifiedRule};

use crate::{
    context::LintContext,
    rules::Rule,
    utils::{is_standard_syntax_selector, selector_combinators},
};

/// Extracts a list of strings from a JSON string or array of strings.
fn strings_from(value: &serde_json::Value) -> Vec<String> {
    match value {
        serde_json::Value::String(s) => vec![s.clone()],
        serde_json::Value::Array(items) => items
            .iter()
            .filter_map(|v| v.as_str().map(String::from))
            .collect(),
        _ => Vec::new(),
    }
}

/// Formats the diagnostic message when a selector combinator is in the disallowed list.
#[must_use]
pub fn rejected_message(combinator: &str) -> String {
    format!("Disallowed combinator \"{combinator}\"")
}

/// Skips leading ASCII whitespace and `/* ... */` block comments in `s`.
fn trim_leading_ws_and_comments(mut s: &str) -> &str {
    loop {
        let trimmed = s.trim_start_matches([' ', '\t', '\n', '\r', '\x0C']);
        if let Some(after_open) = trimmed.strip_prefix("/*") {
            if let Some(end_idx) = after_open.find("*/") {
                s = &after_open[end_idx + 2..];
                continue;
            }
            return "";
        }
        return trimmed;
    }
}

/// Skips trailing ASCII whitespace and `/* ... */` block comments in `s`.
fn trim_trailing_ws_and_comments(mut s: &str) -> &str {
    loop {
        let trimmed = s.trim_end_matches([' ', '\t', '\n', '\r', '\x0C']);
        if let Some(before_close) = trimmed.strip_suffix("*/")
            && let Some(start_idx) = before_close.rfind("/*")
        {
            s = &before_close[..start_idx];
            continue;
        }
        return trimmed;
    }
}

/// Returns `true` if the combinator at `start..end` is the first or last node
/// in its selector container (`isStandardSyntaxCombinator`).
fn is_first_or_last_in_container(raw: &str, start: usize, end: usize) -> bool {
    let before = trim_trailing_ws_and_comments(&raw[..start]);
    if before.is_empty() || before.ends_with(['(', ',']) {
        return true;
    }

    let after = trim_leading_ws_and_comments(&raw[end..]);
    after.is_empty() || after.starts_with([')', ','])
}

crate::define_stx_lint! {
    /// Disallows listed selector combinators.
    ///
    /// Set to a literal combinator or list of combinators. Use `" "` to disallow descendant
    /// combinators, including those written with tabs or newlines. Does not fix violations.
    ///
    /// Example: `a > b {}` is disallowed with `[">", " "]`.
    "selector-combinator-disallowed-list", restriction;

    #[derive(Debug, Default, Clone)]
    pub struct SelectorCombinatorDisallowedList {
        /// Disallowed normalized combinator strings.
        disallowed: Vec<String>,
    }
}

impl SelectorCombinatorDisallowedList {
    /// Constructs the rule from the primary configuration value.
    #[must_use]
    pub fn from_config(primary: &serde_json::Value) -> Self {
        Self {
            disallowed: strings_from(primary),
        }
    }

    /// Checks all combinators within a single complex selector span.
    fn check_complex_span(&self, span: Span, ctx: &mut LintContext<'_>) {
        let raw = ctx.slice(span);
        for (start, end, value) in selector_combinators(raw) {
            if is_first_or_last_in_container(raw, start, end) {
                continue;
            }
            if !self.disallowed.contains(&value) {
                continue;
            }
            ctx.report(
                self.name(),
                Span {
                    start: span.start + start as u32,
                    end: span.start + end as u32,
                },
                rejected_message(&value),
            );
        }
        let bytes = raw.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'(' {
                let open = i;
                let mut depth = 1usize;
                i += 1;
                while i < bytes.len() && depth > 0 {
                    match bytes[i] {
                        b'\\' => i += 1,
                        b'(' => depth += 1,
                        b')' => depth -= 1,
                        _ => {}
                    }
                    i += 1;
                }
                if depth == 0 {
                    let close = i - 1;
                    self.check_complex_span(
                        Span {
                            start: span.start + (open + 1) as u32,
                            end: span.start + close as u32,
                        },
                        ctx,
                    );
                }
            } else {
                i += 1;
            }
        }
    }
}

impl Rule for SelectorCombinatorDisallowedList {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn check_stylesheet<'a>(
        &self,
        ast: &'a oxc_css_parser::ast::Stylesheet<'a>,
        ctx: &mut LintContext<'a>,
    ) {
        if !ast.statements.is_empty() {
            return;
        }
        if let Some(brace) = ctx.source.find('{') {
            let span = Span {
                start: 0,
                end: brace as u32,
            };
            let full_selector = ctx.slice(span);
            if full_selector.trim_end().ends_with(':')
                || !is_standard_syntax_selector(full_selector)
            {
                return;
            }
            self.check_complex_span(span, ctx);
        }
    }

    fn check_qualified_rule<'a>(&self, rule: &'a QualifiedRule<'a>, ctx: &mut LintContext<'a>) {
        if ctx.in_keyframes() || ctx.less_detached_depth > 0 {
            return;
        }
        let full_selector = ctx.slice(rule.selector.span);
        if full_selector.trim_end().ends_with(':') || !is_standard_syntax_selector(full_selector) {
            return;
        }
        for sel in &rule.selector.selectors {
            self.check_complex_span(sel.span, ctx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    #[test]
    fn stylelint_array_and_string_configs() {
        let pass = vec![
            "a {}",
            "a, b {}",
            "a /for/ b {}",
            "a + b {}",
            "a:not(b ~ c) {}",
            "/* stylelint-disable-next-line selector-combinator-disallowed-list */\na + b, /* stylelint-disable-next-line selector-combinator-disallowed-list */\na + b,\n/* stylelint-disable-next-line selector-combinator-disallowed-list */\na + b\n{}",
        ];
        let fail = vec![
            reject("a b {}", None, rejected_message(" "), (1, 2, 1, 3)),
            reject("a\tb {}", None, rejected_message(" "), (1, 2, 1, 3)),
            reject("a\n\tb {}", None, rejected_message(" "), (1, 2, 2, 2)),
            reject("a,\nb c {}", None, rejected_message(" "), (2, 2, 2, 3)),
            reject(
                "a:not(b > c) {}",
                None,
                rejected_message(">"),
                (1, 9, 1, 10),
            ),
            reject("a > b {}", None, rejected_message(">"), (1, 3, 1, 4)),
            reject_warnings(
                "/* a comment */\na > b, /* a comment */\na > b,\n/* a comment */\na > b\n{}",
                None,
                vec![
                    (rejected_message(">"), (2, 3, 2, 4)),
                    (rejected_message(">"), (3, 3, 3, 4)),
                    (rejected_message(">"), (5, 3, 5, 4)),
                ],
            ),
        ];
        Tester::new(
            "selector-combinator-disallowed-list",
            json!([">", " "]),
            &pass,
            &fail,
        )
        .test();

        Tester::new(
            "selector-combinator-disallowed-list",
            json!(">"),
            ["a {}"],
            [reject(
                "a > b {}",
                None,
                rejected_message(">"),
                (1, 3, 1, 4),
            )],
        )
        .test();
    }

    #[test]
    fn ignores_leading_trailing_and_non_standard_selectors() {
        let pass = vec!["> a {}", "a > {}", "a:has(> b) {}"];
        let fail = vec![reject(
            "a:has(> b > c) {}",
            None,
            rejected_message(">"),
            (1, 11, 1, 12),
        )];
        Tester::new(
            "selector-combinator-disallowed-list",
            json!(">"),
            &pass,
            &fail,
        )
        .test();

        Tester::new(
            "selector-combinator-disallowed-list",
            json!(">"),
            ["a > #{$b} {}"],
            [],
        )
        .with_custom_syntax("postcss-scss")
        .test();

        Tester::new(
            "selector-combinator-disallowed-list",
            json!(">"),
            [".mixin() {}"],
            [],
        )
        .with_custom_syntax("postcss-less")
        .test();
    }
}
