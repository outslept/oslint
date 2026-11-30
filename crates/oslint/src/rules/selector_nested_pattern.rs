//! Specifies a pattern for selectors of rules nested within other rules (`selector-nested-pattern`).
//!
//! # Checked Constructs
//!
//! 1. **Style rules directly nested inside another style rule**: Checks rules whose
//!    immediate parent is a `QualifiedRule` (`isRule(ruleNode.parent)`). Top-level
//!    rules and rules directly inside at-rules (such as `@media print { a {} }`)
//!    are ignored unless they are themselves nested inside a style rule
//!    (e.g. `@media print { a { b {} } }`).
//! 2. **Whole selector list vs individual selectors**: By default, tests the
//!    entire selector string of the nested rule. When `splitList: true` is set,
//!    splits the selector list on commas and checks each trimmed selector
//!    individually (`getStrippedSelectorSource`).
//! 3. **Non-standard exclusions**: Skips non-standard preprocessor rules and
//!    selectors containing interpolation (`#{...}`, `@{...}`) via
//!    `is_standard_syntax_rule` and `has_interpolation`.

use oxc_css_parser::{Span, ast::QualifiedRule};
use regex::Regex;

use crate::{
    context::{AstParent, LintContext},
    rules::Rule,
    utils::{has_interpolation, is_standard_syntax_rule, secondary_bool},
};

/// Formats the diagnostic message when a nested selector does not match the configured pattern.
#[must_use]
pub fn expected_message(selector: &str, pattern: &str) -> String {
    format!("Expected \"{selector}\" to match pattern \"{pattern}\"")
}

/// Compiles a primary pattern option (string or `/regex/flags`) into a [`Regex`] and its raw display string.
fn compile(primary: &serde_json::Value) -> Option<(Regex, String)> {
    let raw = primary.as_str()?;
    if raw.starts_with('/')
        && let Some(last) = raw.rfind('/')
        && last > 0
    {
        let pattern = &raw[1..last];
        let flags = &raw[last + 1..];
        let mut flag_prefix = String::new();
        for flag in ['i', 'm', 's'] {
            if flags.contains(flag) {
                flag_prefix.push(flag);
            }
        }
        let pat = if flag_prefix.is_empty() {
            pattern.to_string()
        } else {
            format!("(?{flag_prefix}){pattern}")
        };
        return Regex::new(&pat).ok().map(|r| (r, raw.to_string()));
    }
    Regex::new(raw).ok().map(|r| (r, raw.to_string()))
}

crate::define_stx_lint! {
    /// Requires selectors nested directly inside another style rule to match a regular expression.
    ///
    /// Set to a bare regex string or `/regex/i`. Matches the whole trimmed selector list
    /// by default; set `splitList: true` to check each selector separately. Interpolated
    /// text is skipped. Does not fix violations.
    ///
    /// Example: `a { b {} }` does not match `"/^[A-Z]+$/"` because `b` is lowercase.
    "selector-nested-pattern", style;

    #[derive(Debug, Default, Clone)]
    pub struct SelectorNestedPattern {
        /// Compiled regular expression for the nested selector pattern.
        regex: Option<Regex>,
        /// Raw pattern string used in diagnostic messages.
        raw: String,
        /// Whether comma-separated selector lists are checked per selector (`splitList`).
        split_list: bool,
    }
}

impl SelectorNestedPattern {
    /// Constructs the rule from primary and optional secondary configuration.
    #[must_use]
    pub fn from_config(
        primary: &serde_json::Value,
        secondary: Option<&serde_json::Map<String, serde_json::Value>>,
    ) -> Self {
        let (regex, raw) =
            compile(primary).unwrap_or_else(|| (Regex::new(".*").unwrap(), primary.to_string()));
        Self {
            regex: Some(regex),
            raw,
            split_list: secondary_bool(secondary, "splitList").unwrap_or(false),
        }
    }

    /// Validates a single selector (or full selector list) against `self.regex`.
    fn check<'a>(&self, value: &str, span: Span, ctx: &mut LintContext<'a>) {
        if has_interpolation(value) {
            return;
        }
        if let Some(re) = &self.regex
            && re.is_match(value)
        {
            return;
        }
        ctx.report(self.name(), span, expected_message(value, &self.raw));
    }
}

impl Rule for SelectorNestedPattern {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn check_qualified_rule<'a>(&self, rule: &'a QualifiedRule<'a>, ctx: &mut LintContext<'a>) {
        if !matches!(ctx.ancestors.last(), Some(AstParent::QualifiedRule(_))) {
            return;
        }
        if !is_standard_syntax_rule(ctx.source, rule) {
            return;
        }

        if self.split_list {
            for sel in &rule.selector.selectors {
                let (stripped_span, stripped) = strip_selector_span(ctx.source, sel.span);
                self.check(stripped, stripped_span, ctx);
            }
        } else {
            let (trimmed_span, trimmed) = strip_whitespace_span(ctx.source, rule.selector.span);
            self.check(trimmed, trimmed_span, ctx);
        }
    }
}

/// Trims leading and trailing whitespace from `span`.
fn strip_whitespace_span(source: &str, span: Span) -> (Span, &str) {
    let raw = &source[span.start as usize..span.end as usize];
    let trimmed_start = raw.trim_start();
    let leading = raw.len() - trimmed_start.len();
    let trimmed = trimmed_start.trim_end();
    let start = span.start + leading as u32;
    let end = start + trimmed.len() as u32;
    (Span { start, end }, trimmed)
}

/// Strips leading/trailing whitespace and `/* ... */` comments from a selector span (`getStrippedSelectorSource`).
fn strip_selector_span(source: &str, span: Span) -> (Span, &str) {
    let raw = &source[span.start as usize..span.end as usize];
    let bytes = raw.as_bytes();
    let len = bytes.len();
    let mut start = 0usize;
    loop {
        while start < len && bytes[start].is_ascii_whitespace() {
            start += 1;
        }
        if start + 1 < len
            && bytes[start] == b'/'
            && bytes[start + 1] == b'*'
            && let Some(close) = raw[start + 2..].find("*/")
        {
            start += 2 + close + 2;
            continue;
        }
        break;
    }

    let mut end = len;
    loop {
        while end > start && bytes[end - 1].is_ascii_whitespace() {
            end -= 1;
        }
        if end >= start + 4
            && bytes[end - 2] == b'*'
            && bytes[end - 1] == b'/'
            && let Some(open) = raw[start..end - 2].rfind("/*")
        {
            end = start + open;
            continue;
        }
        break;
    }

    let slice = &raw[start..end];
    let new_start = span.start + start as u32;
    let new_end = span.start + end as u32;
    (
        Span {
            start: new_start,
            end: new_end,
        },
        slice,
    )
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::expected_message as expected;
    use crate::tester::{Tester, reject, reject_warnings};

    const NAME: &str = super::SelectorNestedPattern::NAME;

    const BASIC_AZ_ACCEPT: &[&str] = &[
        "a {}",
        "a {} b {}",
        "@media print { a {} b {} }",
        "a { B {} }",
        "a { DIV { SPAN {} } }",
        ":root { --foo: 1px; }",
        "html { --foo: 1px; }",
        ":root { --custom-property-set: {} }",
        "html { --custom-property-set: {} }",
        "a {\n\t/* stylelint-disable-next-line selector-nested-pattern */\n\tb /* stylelint-disable-next-line selector-nested-pattern */\n\tb\n\t/* stylelint-disable-next-line selector-nested-pattern */\n\tb\n\t{}\n}",
    ];

    #[test]
    fn basic_az_regex() {
        let pat = "/^[A-Z]+$/";
        let fail = [
            reject("a { b {} }", None, expected("b", pat), (1, 5, 1, 6)),
            reject(
                "a {\n\tDIV {\n\t\tspan {}\n\t}\n}",
                None,
                expected("span", pat),
                (3, 3, 3, 7),
            ),
            reject(
                "@media print { a { b {} } }",
                None,
                expected("b", pat),
                (1, 20, 1, 21),
            ),
            reject_warnings(
                "a { b /* a comment */ b {} }",
                None,
                vec![(expected("b /* a comment */ b", pat), (1, 5, 1, 24))],
            ),
        ];
        Tester::new(NAME, json!([pat]), BASIC_AZ_ACCEPT, fail).test();
    }

    #[test]
    fn basic_az_string() {
        let pat = "^[A-Z]+$";
        let fail = [
            reject("a { b {} }", None, expected("b", pat), (1, 5, 1, 6)),
            reject(
                "a {\n\tDIV {\n\t\tspan {}\n\t}\n}",
                None,
                expected("span", pat),
                (3, 3, 3, 7),
            ),
            reject(
                "@media print { a { b {} } }",
                None,
                expected("b", pat),
                (1, 20, 1, 21),
            ),
        ];
        Tester::new(NAME, json!([pat]), BASIC_AZ_ACCEPT, fail).test();
    }

    #[test]
    fn hover_or_focus_default_split_list_false() {
        let pat = "^&:(?:hover|focus)$";
        let pass = [
            ".foo { &:hover {} }",
            ".foo { &:focus {} }",
            ".foo { &:hover {} &:focus {} }",
        ];
        let fail = [
            reject(
                ".foo { .bar {} }",
                None,
                expected(".bar", pat),
                (1, 8, 1, 12),
            ),
            reject(
                ".foo { .bar:hover {} }",
                None,
                expected(".bar:hover", pat),
                (1, 8, 1, 18),
            ),
            reject(
                ".foo { &:hover, &:focus {} }",
                None,
                expected("&:hover, &:focus", pat),
                (1, 8, 1, 24),
            ),
        ];
        Tester::new(NAME, json!([pat]), pass, fail).test();
    }

    #[test]
    fn hover_or_focus_split_list_true() {
        let pat = "^&:(?:hover|focus)$";
        let pass = [
            ".foo { &:hover {} }",
            ".foo { &:hover, &:focus {} }",
            ".foo {\n\t/* stylelint-disable-next-line selector-nested-pattern */\n\t.bar, /* stylelint-disable-next-line selector-nested-pattern */\n\t.bar,\n\t/* stylelint-disable-next-line selector-nested-pattern */\n\t.bar\n\t{}\n}",
        ];
        let fail = [
            reject(
                ".foo { .bar:hover {} }",
                None,
                expected(".bar:hover", pat),
                (1, 8, 1, 18),
            ),
            reject(
                ".foo { .bar:hover, &:focus {} }",
                None,
                expected(".bar:hover", pat),
                (1, 8, 1, 18),
            ),
            reject_warnings(
                ".foo {\n\t/* a comment */\n\t.bar, /* a comment */\n\t.bar,\n\t/* a comment */\n\t.bar\n\t{}\n}",
                None,
                vec![
                    (expected(".bar", pat), (3, 2, 3, 6)),
                    (expected(".bar", pat), (4, 2, 4, 6)),
                    (expected(".bar", pat), (6, 2, 6, 6)),
                ],
            ),
        ];
        Tester::new(NAME, json!([pat, { "splitList": true }]), pass, fail).test();
    }

    #[test]
    fn ignores_scss_interpolation() {
        Tester::new(
            NAME,
            json!(["/^[A-Z]+$/"]),
            ["a { &:#{something} {} }", "a { &:#{ $state } {} }"],
            [],
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }

    #[test]
    fn extra_case_insensitive_and_less_mixins() {
        Tester::new(
            NAME,
            json!(["/^[a-z]+$/i"]),
            ["a { b {} }", "a { B {} }"],
            [reject(
                "a { .foo {} }",
                None,
                expected(".foo", "/^[a-z]+$/i"),
                (1, 5, 1, 9),
            )],
        )
        .test();

        Tester::new(NAME, json!(["/^[A-Z]+$/"]), ["a { .mixin() {} }"], [])
            .with_custom_syntax("postcss-less")
            .test();
    }
}
