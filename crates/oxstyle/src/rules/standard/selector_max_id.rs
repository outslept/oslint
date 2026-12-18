//! Limits the number of ID selectors in a selector (`selector-max-id`).
//!
//! # Checked Constructs
//!
//! 1. **Each complex selector in a standard style rule**: Walks all ID
//!    selectors (`#id`), including those nested inside functional
//!    pseudo-classes (`:not(#foo)`, `:is(#bar)`, `:has(#baz)`, etc.), and
//!    reports a violation when the total count exceeds the configured maximum.
//! 2. **Ignored context-functional pseudo-classes**: Skips ID selectors inside
//!    context-functional pseudo-classes (`:has`, `:is`, `:matches`, `:not`,
//!    `:where`) matching `ignoreContextFunctionalPseudoClasses`.
//! 3. **Non-standard exclusions**: Ignores keyframe blocks, Less detached
//!    rulesets, custom property sets, Less mixins, and selectors containing
//!    preprocessor interpolations (`#{...}`, `@{...}`) per
//!    `isStandardSyntaxRule`.

use oxc_css_parser::ast::QualifiedRule;
use serde_json::{Map, Value};

use crate::{
    context::LintContext,
    utils::{
        OptionMatcher, find_matching_brace_escaped, find_matching_paren_escaped,
        for_each_non_interpolated_selector, is_context_functional_pseudo_class, is_css_ident_start,
        options_matches, parse_option_matchers, skip_escape, skip_ident_with_escapes,
        skip_selector_attribute_brackets, split_selector_top_level_commas,
        strip_selector_comments_and_strings,
    },
};

/// Formats the diagnostic message when a selector exceeds the maximum ID selector count.
#[must_use]
pub fn expected_message(selector: &str, max: usize) -> String {
    format!("Too many ID selectors in \"{selector}\", maximum {max}")
}

crate::define_oxstyle_rule! {
    /// Limits the number of ID selectors in each selector.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/selector-max-id>
    ///
    /// ### What it does
    ///
    /// Set to a non-negative integer. `ignoreContextFunctionalPseudoClasses`
    /// takes an array of pseudo-class names or `/regex/` patterns and skips ID
    /// selectors inside matching context-functional pseudo-classes (`:not`,
    /// `:is`, `:where`, `:has`, `:matches`). Does not fix violations.
    ///
    /// Example: `#foo {}` exceeds a maximum of `0`.
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to enforce a convention. For example, limit selectors to `0` IDs, as one
    /// ID
    /// [outweighs any number of classes](https://developer.mozilla.org/en-US/docs/Web/CSS/Guides/Cascade/Specificity)
    /// and makes overriding hard.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// #foo #bar #baz {}
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// #foo {}
    /// ```
    "selector-max-id", restriction;

    #[derive(Debug, Default, Clone)]
    pub struct SelectorMaxId {
        /// Maximum allowed ID selectors per complex selector.
        max: usize,
        /// Matchers for `ignoreFunctions`.
        ignore_functions: Vec<OptionMatcher>,
        /// Matchers for `ignoreContextFunctionalPseudoClasses`.
        ignore_context_functional_pseudo_classes: Vec<OptionMatcher>,
    }
}

impl SelectorMaxId {
    /// Constructs the rule from primary and optional secondary configuration.
    #[must_use]
    pub fn from_config(primary: &Value, secondary: Option<&Map<String, Value>>) -> Self {
        let max = primary.as_u64().unwrap_or(0) as usize;
        let ignore_functions = parse_option_matchers(secondary, "ignoreFunctions");
        let ignore_context_functional_pseudo_classes =
            parse_option_matchers(secondary, "ignoreContextFunctionalPseudoClasses");
        Self {
            max,
            ignore_functions,
            ignore_context_functional_pseudo_classes,
        }
    }

    /// Returns `true` if `func_name` matches `ignoreFunctions`.
    fn is_ignored_function(&self, func_name: &str) -> bool {
        options_matches(&self.ignore_functions, func_name)
    }

    /// Returns `true` if `pseudo_raw` is a context-functional pseudo-class matching
    /// `ignoreContextFunctionalPseudoClasses` (`isContextFunctionalPseudoClass`).
    fn is_ignored_context_pseudo(&self, pseudo_raw: &str) -> bool {
        is_context_functional_pseudo_class(pseudo_raw)
            && options_matches(&self.ignore_context_functional_pseudo_classes, pseudo_raw)
    }

    /// Counts ID selectors in `selector_str` after stripping comments and strings.
    fn count_ids_in_selector(&self, selector_str: &str) -> usize {
        let stripped = strip_selector_comments_and_strings(selector_str);
        self.count_ids_recursive(&stripped)
    }

    /// Recursively counts `#id` selectors in `s`, respecting ignored pseudo-classes and functions.
    fn count_ids_recursive(&self, s: &str) -> usize {
        let bytes = s.as_bytes();
        let len = bytes.len();
        let mut i = 0;
        let mut count = 0;
        while i < len {
            let b = bytes[i];
            if b == b'[' {
                i = skip_selector_attribute_brackets(s, i);
                continue;
            }
            if b == b':' {
                let start = i;
                i += 1;
                if i < len && bytes[i] == b':' {
                    i += 1;
                }
                i = skip_ident_with_escapes(s, i);
                let pseudo_raw = &s[start..i];
                if i < len && bytes[i] == b'(' {
                    let args_start = i + 1;
                    let close_idx = find_matching_paren_escaped(s, i);
                    let inner = &s[args_start..close_idx];
                    i = (close_idx + 1).min(len);
                    if self.is_ignored_context_pseudo(pseudo_raw) {
                        continue;
                    }
                    for arg in split_selector_top_level_commas(inner) {
                        count += self.count_ids_recursive(arg);
                    }
                }
                continue;
            }
            if is_css_ident_start(b) {
                let start = i;
                i = skip_ident_with_escapes(s, i);
                let ident = &s[start..i];
                if i < len && bytes[i] == b'(' {
                    let args_start = i + 1;
                    let close_idx = find_matching_paren_escaped(s, i);
                    let inner = &s[args_start..close_idx];
                    i = (close_idx + 1).min(len);
                    if self.is_ignored_function(ident) {
                        continue;
                    }
                    for arg in split_selector_top_level_commas(inner) {
                        count += self.count_ids_recursive(arg);
                    }
                }
                continue;
            }
            if b == b'#' {
                if i + 1 < len && bytes[i + 1] == b'{' {
                    let close_idx = find_matching_brace_escaped(s, i + 1);
                    i = (close_idx + 1).min(len);
                    continue;
                }
                let id_start = i + 1;
                i = skip_ident_with_escapes(s, id_start);
                if i > id_start {
                    count += 1;
                }
                continue;
            }
            if b == b'\\' {
                i = skip_escape(s, i);
                continue;
            }
            i += 1;
        }
        count
    }
}

impl crate::rules::CssRule for SelectorMaxId {
    fn from_configuration(
        primary: Option<&serde_json::Value>,
        secondary: Option<&serde_json::Value>,
    ) -> Option<Self> {
        let primary = primary?;
        let secondary_map = secondary.and_then(serde_json::Value::as_object);
        Some(SelectorMaxId::from_config(primary, secondary_map))
    }

    fn run<'a>(
        &self,
        node: &crate::lint::semantic::AstNode<'a>,
        ctx: &mut crate::lint::context::LintContext<'a>,
    ) {
        let crate::lint::semantic::AstKind::QualifiedRule(rule) = node.kind() else {
            return;
        };
        self.check_qualified_rule(rule, node, ctx);
    }
}

crate::impl_rule_runner!(SelectorMaxId, run = [QualifiedRule]);

impl SelectorMaxId {
    fn check_qualified_rule<'a>(
        &self,
        rule: &'a QualifiedRule<'a>,
        node: &crate::lint::semantic::AstNode<'a>,
        ctx: &mut LintContext<'a>,
    ) {
        if node.flags().in_keyframes() || node.flags().in_less_detached() {
            return;
        }
        let source = ctx.source;
        for_each_non_interpolated_selector(source, rule, |stripped_span, selector_str| {
            if self.count_ids_in_selector(selector_str) > self.max {
                ctx.report(
                    Self::NAME,
                    stripped_span,
                    expected_message(selector_str, self.max),
                );
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::expected_message as expected;
    use crate::tester::{Tester, reject, reject_warnings};

    const NAME: &str = super::SelectorMaxId::NAME;

    #[test]
    fn sanity_checks() {
        let pass = [
            "foo {}",
            ".bar {}",
            "foo .bar {}",
            "[foo] {}",
            ":root { --foo: 1px; }",
            "html { --foo: 1px; }",
            ":root { --custom-property-set: {} }",
            "html { --custom-property-set: {} }",
            "/* stylelint-disable-next-line selector-max-id */\n#foo, /* stylelint-disable-next-line selector-max-id */\n#bar,\n/* stylelint-disable-next-line selector-max-id */\n#baz\n{}",
        ];
        let fail = [
            reject("#foo {}", None, expected("#foo", 0), (1, 1, 1, 5)),
            reject(
                ".bar #foo {}",
                None,
                expected(".bar #foo", 0),
                (1, 1, 1, 10),
            ),
            reject(
                ".bar > #foo {}",
                None,
                expected(".bar > #foo", 0),
                (1, 1, 1, 12),
            ),
            reject("#foo.bar {}", None, expected("#foo.bar", 0), (1, 1, 1, 9)),
            reject(
                ".foo, .bar, #foo.baz {}",
                None,
                expected("#foo.baz", 0),
                (1, 13, 1, 21),
            ),
            reject(
                "#foo [lang^=en] {}",
                None,
                expected("#foo [lang^=en]", 0),
                (1, 1, 1, 16),
            ),
            reject(
                "#foo[lang^=en] {}",
                None,
                expected("#foo[lang^=en]", 0),
                (1, 1, 1, 15),
            ),
            reject("* #foo {}", None, expected("* #foo", 0), (1, 1, 1, 7)),
            reject("#foo * {}", None, expected("#foo *", 0), (1, 1, 1, 7)),
            reject("*#foo {}", None, expected("*#foo", 0), (1, 1, 1, 6)),
            reject(
                "#foo:hover {}",
                None,
                expected("#foo:hover", 0),
                (1, 1, 1, 11),
            ),
            reject(
                ":not(#foo) {}",
                None,
                expected(":not(#foo)", 0),
                (1, 1, 1, 11),
            ),
            reject_warnings(
                "/* a comment */\n#foo, /* a comment */\n#bar,\n/* a comment */\n#foo\n{}",
                None,
                vec![
                    (expected("#foo", 0), (2, 1, 2, 5)),
                    (expected("#bar", 0), (3, 1, 3, 5)),
                    (expected("#foo", 0), (5, 1, 5, 5)),
                ],
            ),
        ];
        Tester::new(NAME, json!([0]), pass, fail).test();
    }

    #[test]
    fn standard_tests() {
        let pass = [
            "#foo {}",
            "#foo:hover {}",
            "#foo #bar {}",
            "#foo, \n#bar {}",
            "#foo #bar, \n#bar #foo {}",
            "#foo { #bar {} }",
            "#foo { #bar > & {} }",
            "#foo, #bar { & > #foo {} }",
            "@media print { #foo #bar {} }",
            "#foo { @media print { #bar {} } }",
            ".foo { @media print { #bar #baz {} } }",
            "#foo { #baz { .quux {} } }",
            "#foo { .baz { #quux {} } }",
        ];
        let fail = [
            reject(
                "#foo #bar #baz {}",
                None,
                expected("#foo #bar #baz", 2),
                (1, 1, 1, 15),
            ),
            reject(
                "#foo #bar:not(#baz) {}",
                None,
                expected("#foo #bar:not(#baz)", 2),
                (1, 1, 1, 20),
            ),
            reject(
                ":--foo(#foo) #bar #baz {}",
                None,
                expected(":--foo(#foo) #bar #baz", 2),
                (1, 1, 1, 23),
            ),
            reject(
                "#foo, \n#bar #baz #foo {}",
                None,
                expected("#bar #baz #foo", 2),
                (2, 1, 2, 15),
            ),
            reject(
                "#foo #bar #baz:not(#quux) {}",
                None,
                expected("#foo #bar #baz:not(#quux)", 2),
                (1, 1, 1, 26),
            ),
            reject(
                ".foo { @media print { #bar #baz #foo {} } }",
                None,
                expected("#bar #baz #foo", 2),
                (1, 23, 1, 37),
            ),
        ];
        Tester::new(NAME, json!([2]), pass, fail).test();
    }

    #[test]
    fn scss_max_0() {
        let pass = [
            "@keyframes spin { #{50% - $n} {} }",
            "@for $n from 1 through 10 { .n-#{$n} { content: \"n: #{1 + 1}\"; } }",
            "@for $n from 1 through 10 { .n#{$n}-#{$n} { content: \"n: #{1 + 1}\"; } }",
            "@for $n from 1 through 10 { .n#{$n}n#{$n} { content: \"n: #{1 + 1}\"; } }",
            "@each $n in $vals { .n-#{$n} { content: \"n: #{1 + 1}\"; } }",
            "@while $n < 10 { .n-#{$n} { content: \"n: #{1 + 1}\"; } }",
            "div:nth-child(#{map-get($foo, bar)}) {}",
            "@for $n from 1 through 10 { .n-#{$n} #foo {} }",
        ];
        let fail = [
            reject(
                "#foo { @include test {} }",
                None,
                expected("#foo", 0),
                (1, 1, 1, 5),
            ),
            reject(
                ".bar #foo { @include test {} }",
                None,
                expected(".bar #foo", 0),
                (1, 1, 1, 10),
            ),
            reject(
                ".bar > #foo { @include test {} }",
                None,
                expected(".bar > #foo", 0),
                (1, 1, 1, 12),
            ),
            reject(
                "#foo.bar { @include test {} }",
                None,
                expected("#foo.bar", 0),
                (1, 1, 1, 9),
            ),
            reject(
                ".foo, .bar, #foo.baz { @include test {} }",
                None,
                expected("#foo.baz", 0),
                (1, 13, 1, 21),
            ),
            reject(
                "#foo [lang^=en] { @include test {} }",
                None,
                expected("#foo [lang^=en]", 0),
                (1, 1, 1, 16),
            ),
            reject(
                "#foo[lang^=en] { @include test {} }",
                None,
                expected("#foo[lang^=en]", 0),
                (1, 1, 1, 15),
            ),
            reject(
                "* #foo { @include test {} }",
                None,
                expected("* #foo", 0),
                (1, 1, 1, 7),
            ),
            reject(
                "#foo * { @include test {} }",
                None,
                expected("#foo *", 0),
                (1, 1, 1, 7),
            ),
            reject(
                "*#foo { @include test {} }",
                None,
                expected("*#foo", 0),
                (1, 1, 1, 6),
            ),
            reject(
                "#foo:hover { @include test {} }",
                None,
                expected("#foo:hover", 0),
                (1, 1, 1, 11),
            ),
            reject(
                ":not(#foo) { @include test {} }",
                None,
                expected(":not(#foo)", 0),
                (1, 1, 1, 11),
            ),
            reject(
                "@include test { #foo {} }",
                None,
                expected("#foo", 0),
                (1, 17, 1, 21),
            ),
        ];
        Tester::new(NAME, json!([0]), pass, fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn less_max_0() {
        let pass = [
            ".for(@n: 1) when (@n <= 10) { .n-@{n} { content: %(\"n: %d\", 1 + 1); } .for(@n + 1); }",
            ".for(@n: 1) when (@n <= 10) { .n-@{n}-@{n} { content: %(\"n: %d\", 1 + 1); } .for(@n + 1); }",
            ".for(@n: 1) when (@n <= 10) { .n-@{n}n@{n} { content: %(\"n: %d\", 1 + 1); } .for(@n + 1); }",
            ".each(@vals, @n: 1) when (@n <= length(@vals)) { @val: extract(@vals, @n); .n-@{val} { content: %(\"n: %d\", 1 + 1); } .each(@vals, @n + 1); }",
            ".while(@n: 0) when (@n < 10) { .n-@{n} { content: %(\"n: %d\", 1 + 1); } .while(@n + 1) }",
            ".for(@n: 1) when (@n <= 10) { .n-@{n} #foo {} .for(@n + 1) }",
        ];
        Tester::new(NAME, json!([0]), pass, [])
            .with_custom_syntax("postcss-less")
            .test();
    }

    #[test]
    fn scss_max_2() {
        let pass = [
            "#foo { @if ($p == 1) { #bar {} } }",
            ".foo { @if ($p == 1) { #bar #baz {} } }",
        ];
        let fail = [
            reject(
                "#foo #bar #baz { @if ($p == 1) { #bar {} } }",
                None,
                expected("#foo #bar #baz", 2),
                (1, 1, 1, 15),
            ),
            reject(
                ".foo { @if ($p == 1) { #bar #baz #foo {} } }",
                None,
                expected("#bar #baz #foo", 2),
                (1, 24, 1, 38),
            ),
        ];
        Tester::new(NAME, json!([2]), pass, fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn ignore_context_functional_pseudo_classes() {
        let pass = ["a:not(#foo) {}", "a:has(#foo) {}", "a:not(:is(#foo)) {}"];
        let fail = [reject(
            "a:matches(#foo) {}",
            None,
            expected("a:matches(#foo)", 0),
            (1, 1, 1, 16),
        )];
        Tester::new(
            NAME,
            json!([0, { "ignoreContextFunctionalPseudoClasses": [":not", "/^:(h|H)as$/"] }]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn extra_utf8_and_non_context_pseudo_cases() {
        let pass = ["a[href=\"#foo\"] {}", "a:where(#привет) {}"];
        let fail = [
            reject(
                ":--foo(#foo) {}",
                None,
                expected(":--foo(#foo)", 0),
                (1, 1, 1, 13),
            ),
            reject("#\\я {}", None, expected("#\\я", 0), (1, 1, 1, 4)),
        ];
        Tester::new(
            NAME,
            json!([0, { "ignoreContextFunctionalPseudoClasses": [":where", ":--foo"] }]),
            pass,
            fail,
        )
        .test();
    }
}
