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

use oxc_css_parser::{Span, ast::QualifiedRule};
use serde_json::{Map, Value};

use crate::{
    context::LintContext,
    rules::Rule,
    utils::{
        OptionMatcher, has_interpolation, is_standard_syntax_selector, options_matches,
        parse_option_matchers,
    },
};

/// Formats the diagnostic message when a selector exceeds the maximum ID selector count.
#[must_use]
pub fn expected_message(selector: &str, max: usize) -> String {
    format!("Too many ID selectors in \"{selector}\", maximum {max}")
}

crate::define_stx_lint! {
    /// Limits the number of ID selectors in each selector.
    ///
    /// Set to a non-negative integer. `ignoreContextFunctionalPseudoClasses`
    /// takes an array of pseudo-class names or `/regex/` patterns and skips ID
    /// selectors inside matching context-functional pseudo-classes (`:not`,
    /// `:is`, `:where`, `:has`, `:matches`). Does not fix violations.
    ///
    /// Example: `#foo {}` exceeds a maximum of `0`.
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
        let stripped = strip_comments_and_strings(selector_str);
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
                i += 1;
                let mut depth = 1usize;
                while i < len && depth > 0 {
                    if bytes[i] == b'\\' {
                        i = skip_escape(s, i);
                        continue;
                    }
                    if bytes[i] == b'[' {
                        depth += 1;
                    } else if bytes[i] == b']' {
                        depth -= 1;
                    }
                    i += 1;
                }
                continue;
            }

            if b == b':' {
                let start = i;
                i += 1;
                if i < len && bytes[i] == b':' {
                    i += 1;
                }
                while i < len {
                    if bytes[i] == b'\\' {
                        i = skip_escape(s, i);
                    } else if is_ident_char(bytes[i]) {
                        i += 1;
                    } else {
                        break;
                    }
                }
                let pseudo_raw = &s[start..i];
                if i < len && bytes[i] == b'(' {
                    let args_start = i + 1;
                    let close_idx = find_matching_paren(s, i);
                    let inner = &s[args_start..close_idx];
                    i = (close_idx + 1).min(len);
                    if self.is_ignored_context_pseudo(pseudo_raw) {
                        continue;
                    }
                    for arg in split_top_level_commas(inner) {
                        count += self.count_ids_recursive(arg);
                    }
                }
                continue;
            }

            if is_ident_start(b) {
                let start = i;
                while i < len {
                    if bytes[i] == b'\\' {
                        i = skip_escape(s, i);
                    } else if is_ident_char(bytes[i]) {
                        i += 1;
                    } else {
                        break;
                    }
                }
                let ident = &s[start..i];
                if i < len && bytes[i] == b'(' {
                    let args_start = i + 1;
                    let close_idx = find_matching_paren(s, i);
                    let inner = &s[args_start..close_idx];
                    i = (close_idx + 1).min(len);
                    if self.is_ignored_function(ident) {
                        continue;
                    }
                    for arg in split_top_level_commas(inner) {
                        count += self.count_ids_recursive(arg);
                    }
                }
                continue;
            }

            if b == b'#' {
                if i + 1 < len && bytes[i + 1] == b'{' {
                    let close_idx = find_matching_brace(s, i + 1);
                    i = (close_idx + 1).min(len);
                    continue;
                }
                i += 1;
                let id_start = i;
                while i < len {
                    if bytes[i] == b'\\' {
                        i = skip_escape(s, i);
                    } else if is_ident_char(bytes[i]) {
                        i += 1;
                    } else {
                        break;
                    }
                }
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

impl Rule for SelectorMaxId {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn check_qualified_rule<'a>(&self, rule: &'a QualifiedRule<'a>, ctx: &mut LintContext<'a>) {
        if ctx.in_keyframes() || ctx.less_detached_depth > 0 {
            return;
        }

        let prelude_raw = ctx.slice(rule.selector.span);
        if prelude_raw.trim_end().ends_with(':')
            || has_interpolation(prelude_raw)
            || !is_standard_syntax_selector(prelude_raw)
        {
            return;
        }

        for sel in &rule.selector.selectors {
            let (stripped_span, selector_str) = strip_selector_span(ctx.source, sel.span);
            if has_interpolation(selector_str) {
                continue;
            }

            let count = self.count_ids_in_selector(selector_str);
            if count > self.max {
                ctx.report(
                    self.name(),
                    stripped_span,
                    expected_message(selector_str, self.max),
                );
            }
        }
    }
}

/// Checks whether `pseudo_raw` is one of Stylelint's context-functional pseudo-classes
/// (`:has`, `:is`, `:matches`, `:not`, `:where`, including vendor-prefixed variants).
fn is_context_functional_pseudo_class(pseudo_raw: &str) -> bool {
    let without_colons = pseudo_raw.trim_start_matches(':');
    let unprefixed = strip_vendor_prefix(without_colons);
    matches!(
        unprefixed.to_ascii_lowercase().as_str(),
        "has" | "is" | "matches" | "not" | "where"
    )
}

/// Strips a standard vendor prefix (`-webkit-`, `-moz-`, etc.) from `s`.
fn strip_vendor_prefix(s: &str) -> &str {
    if let Some(rest) = s.strip_prefix('-')
        && !rest.starts_with('-')
        && let Some(idx) = rest.find('-')
    {
        return &rest[idx + 1..];
    }
    s
}

/// Advances past a backslash escape sequence in `s`, respecting UTF-8 character boundaries.
#[inline]
fn skip_escape(s: &str, backslash_idx: usize) -> usize {
    if backslash_idx + 1 >= s.len() {
        return s.len();
    }
    backslash_idx
        + 1
        + s[backslash_idx + 1..]
            .chars()
            .next()
            .map_or(1, char::len_utf8)
}

/// Computes the trimmed span and slice of a selector (`getStrippedSelectorSource`).
fn strip_selector_span(source: &str, span: Span) -> (Span, &str) {
    let raw = &source[span.start as usize..span.end as usize];
    let trimmed_start = raw.trim_start();
    let leading = raw.len() - trimmed_start.len();
    let trimmed = trimmed_start.trim_end();
    let new_start = span.start + leading as u32;
    let new_end = new_start + trimmed.len() as u32;
    (
        Span {
            start: new_start,
            end: new_end,
        },
        trimmed,
    )
}

#[inline]
fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_' || b == b'-' || b >= 0x80
}

#[inline]
fn is_ident_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b >= 0x80
}

/// Finds the matching `)` for the `(` at `open_pos` in `s`.
fn find_matching_paren(s: &str, open_pos: usize) -> usize {
    let bytes = s.as_bytes();
    let len = bytes.len();
    let mut i = open_pos + 1;
    let mut depth = 1usize;
    while i < len {
        if bytes[i] == b'\\' {
            i = skip_escape(s, i);
            continue;
        }
        if bytes[i] == b'(' {
            depth += 1;
        } else if bytes[i] == b')' {
            depth -= 1;
            if depth == 0 {
                return i;
            }
        }
        i += 1;
    }
    len
}

/// Finds the matching `}` for the `{` at `open_pos` in `s`.
fn find_matching_brace(s: &str, open_pos: usize) -> usize {
    let bytes = s.as_bytes();
    let len = bytes.len();
    let mut i = open_pos + 1;
    let mut depth = 1usize;
    while i < len {
        if bytes[i] == b'\\' {
            i = skip_escape(s, i);
            continue;
        }
        if bytes[i] == b'{' {
            depth += 1;
        } else if bytes[i] == b'}' {
            depth -= 1;
            if depth == 0 {
                return i;
            }
        }
        i += 1;
    }
    len
}

/// Splits `s` on top-level commas outside `(...)` and `[...]`.
fn split_top_level_commas(s: &str) -> Vec<&str> {
    let bytes = s.as_bytes();
    let len = bytes.len();
    let mut result = Vec::new();
    let mut start = 0;
    let mut i = 0;
    let mut paren_depth = 0usize;
    let mut bracket_depth = 0usize;

    while i < len {
        let b = bytes[i];
        if b == b'\\' {
            i = skip_escape(s, i);
            continue;
        }
        match b {
            b'(' => paren_depth += 1,
            b')' => paren_depth = paren_depth.saturating_sub(1),
            b'[' => bracket_depth += 1,
            b']' => bracket_depth = bracket_depth.saturating_sub(1),
            b',' if paren_depth == 0 && bracket_depth == 0 => {
                result.push(&s[start..i]);
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    result.push(&s[start..len]);
    result
}

/// Replaces block comments and string literals in `s` with spaces so `#` inside
/// comments or strings is never counted as an ID selector.
fn strip_comments_and_strings(s: &str) -> String {
    let bytes = s.as_bytes();
    let len = bytes.len();
    let mut out = String::with_capacity(len);
    let mut i = 0;

    while i < len {
        if bytes[i] == b'\\' {
            let next = skip_escape(s, i);
            out.push_str(&s[i..next]);
            i = next;
            continue;
        }
        if i + 1 < len && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            out.push(' ');
            i += 2;
            while i + 1 < len && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(len);
            continue;
        }
        if bytes[i] == b'"' || bytes[i] == b'\'' {
            let quote = bytes[i];
            out.push(' ');
            i += 1;
            while i < len && bytes[i] != quote {
                if bytes[i] == b'\\' {
                    i = skip_escape(s, i);
                } else {
                    i += 1;
                }
            }
            i = (i + 1).min(len);
            continue;
        }
        let ch = s[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }

    out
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
