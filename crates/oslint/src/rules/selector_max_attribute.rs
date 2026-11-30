//! Limits the number of attribute selectors in a selector (`selector-max-attribute`).
//!
//! # Checked Constructs
//!
//! 1. **Each selector in a standard style rule**: Counts all `[...]` attribute
//!    selectors within each top-level complex selector (including inside
//!    functional pseudo-classes such as `:not(...)`, `:is(...)`, `:where(...)`,
//!    and `:has(...)`).
//! 2. **Ignored attributes (`ignoreAttributes`)**: Attribute selectors whose
//!    attribute name (`node.attribute`) matches any string or `/regex/` in
//!    `ignoreAttributes` are excluded from the count.
//! 3. **Non-standard exclusions**: Ignores keyframe rules, Less detached
//!    rulesets, custom property sets, and selectors containing preprocessor
//!    interpolations (`#{...}`, `@{...}`) per `isStandardSyntaxRule`.

use oxc_css_parser::{Span, ast::QualifiedRule};

use crate::{
    context::LintContext,
    rules::Rule,
    utils::{
        OptionMatcher, has_interpolation, is_standard_syntax_selector, options_matches,
        parse_option_matchers, selector_attribute_blocks_nested,
    },
};

/// Formats the diagnostic message when a selector exceeds the maximum attribute selector count.
#[must_use]
pub fn expected_message(selector: &str, max: u64) -> String {
    format!("Too many attribute selectors in \"{selector}\", maximum {max}")
}

/// Returns the byte index immediately following a CSS backslash escape sequence.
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

crate::define_stx_lint! {
    /// Limits the number of attribute selectors in each selector.
    ///
    /// Set to a non-negative integer. `ignoreAttributes` omits matching attribute names
    /// using strings or `/regex/` patterns. Selectors with interpolation are skipped.
    /// Does not fix violations.
    ///
    /// Example: `[foo] {}` exceeds a maximum of `0`.
    "selector-max-attribute", restriction;

    #[derive(Debug, Default, Clone)]
    pub struct SelectorMaxAttribute {
        /// Maximum allowed attribute selectors per complex selector.
        max: u64,
        /// Matchers for `ignoreAttributes`.
        ignore: Vec<OptionMatcher>,
    }
}

impl SelectorMaxAttribute {
    /// Constructs the rule from primary and optional secondary configuration.
    #[must_use]
    pub fn from_config(
        p: &serde_json::Value,
        s: Option<&serde_json::Map<String, serde_json::Value>>,
    ) -> Option<Self> {
        Some(Self {
            max: p.as_u64()?,
            ignore: parse_option_matchers(s, "ignoreAttributes"),
        })
    }

    /// Extracts `node.attribute` (excluding any `ns|` namespace prefix and leading comments)
    /// from the interior slice `start..end` of an attribute selector.
    fn name_in(raw: &str, (start, end): (usize, usize)) -> &str {
        let bytes = raw.as_bytes();
        let mut i = start;

        // Skip leading whitespace and `/* ... */` comments.
        while i < end {
            if bytes[i].is_ascii_whitespace() {
                i += 1;
            } else if i + 1 < end && bytes[i] == b'/' && bytes[i + 1] == b'*' {
                i += 2;
                while i + 1 < end && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                    i += 1;
                }
                i = (i + 2).min(end);
            } else {
                break;
            }
        }

        let mut attr_start = i;
        while i < end {
            if bytes[i] == b'\\' {
                i = skip_escape(raw, i).min(end);
                continue;
            }
            // Namespace separator `ns|attr` (where `|` is not part of `|=`).
            if bytes[i] == b'|' && (i + 1 >= end || bytes[i + 1] != b'=') {
                i += 1;
                attr_start = i;
                continue;
            }
            if bytes[i].is_ascii_whitespace()
                || matches!(bytes[i], b'~' | b'|' | b'^' | b'$' | b'*' | b'=')
                || (i + 1 < end && bytes[i] == b'/' && bytes[i + 1] == b'*')
            {
                break;
            }
            i += 1;
        }

        &raw[attr_start..i]
    }
}

impl Rule for SelectorMaxAttribute {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn check_qualified_rule<'a>(&self, rule: &'a QualifiedRule<'a>, ctx: &mut LintContext<'a>) {
        if ctx.in_keyframes() || ctx.less_detached_depth > 0 {
            return;
        }

        let full_raw = ctx.slice(rule.selector.span);
        if full_raw.trim_end().ends_with(':') || !is_standard_syntax_selector(full_raw) {
            return;
        }

        for sel in &rule.selector.selectors {
            let raw = ctx.slice(sel.span);
            let leading_ws = raw.len() - raw.trim_start().len();
            let s = raw.trim();
            if has_interpolation(s) {
                continue;
            }

            let mut count = 0u64;
            for block in selector_attribute_blocks_nested(s) {
                let name = Self::name_in(s, block);
                if options_matches(&self.ignore, name) {
                    continue;
                }
                count += 1;
            }

            if count > self.max {
                let span = Span {
                    start: sel.span.start + leading_ws as u32,
                    end: sel.span.start + (leading_ws + s.len()) as u32,
                };
                ctx.report(self.name(), span, expected_message(s, self.max));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::expected_message;
    use crate::tester::{Tester, reject, reject_warnings};

    #[test]
    fn stylelint_sanity_checks_max_0() {
        let pass = vec![
            "foo {}",
            ".bar {}",
            "foo .bar {}",
            ":root { --foo: 1px; }",
            "html { --foo: 1px; }",
            ":root { --custom-property-set: {} }",
            "html { --custom-property-set: {} }",
            "/* stylelint-disable-next-line selector-max-attribute */\n[foo], /* stylelint-disable-next-line selector-max-attribute */\n[bar],\n/* stylelint-disable-next-line selector-max-attribute */\n[foo]\n{}",
        ];
        let fail = vec![
            reject("[foo] {}", None, expected_message("[foo]", 0), (1, 1, 1, 6)),
            reject(
                "a[rel=\"external\"] {}",
                None,
                expected_message("a[rel=\"external\"]", 0),
                (1, 1, 1, 18),
            ),
            reject(
                "a, .foo[type=\"text\"] {}",
                None,
                expected_message(".foo[type=\"text\"]", 0),
                (1, 4, 1, 21),
            ),
            reject(
                "a > [foo] {}",
                None,
                expected_message("a > [foo]", 0),
                (1, 1, 1, 10),
            ),
            reject(
                "a[rel='external'] {}",
                None,
                expected_message("a[rel='external']", 0),
                (1, 1, 1, 18),
            ),
            reject(
                "@include test { a[rel='external'] {} }",
                None,
                expected_message("a[rel='external']", 0),
                (1, 17, 1, 34),
            ),
            reject_warnings(
                "/* a comment */\n[foo], /* a comment */\n[bar],\n/* a comment */\n[foo]\n{}",
                None,
                vec![
                    (expected_message("[foo]", 0), (2, 1, 2, 6)),
                    (expected_message("[bar]", 0), (3, 1, 3, 6)),
                    (expected_message("[foo]", 0), (5, 1, 5, 6)),
                ],
            ),
        ];
        Tester::new("selector-max-attribute", json!([0]), &pass, &fail).test();
    }

    #[test]
    fn stylelint_standard_max_2() {
        let pass = vec![
            "[type=\"text\"] {}",
            "[type=\"text\"][disabled]:hover {}",
            "[type=\"text\"][name=\"message\"] {}",
            "[type=\"text\"][disabled] {}",
            "[type=\"text\"] [type=\"number\"] {}",
            "[type=\"text\"], \n[type=\"number\"] {}",
            "[type=\"text\"][name=\"message\"], \n[type=\"password\"][name=\"password\"] {}",
            "[type=\"text\"][disabled], \n[type=\"password\"][disabled] {}",
            "[type=\"text\"] { [name=\"message\"] {} }",
            "[type=\"text\"] { [name=\"message\"] > & {} }",
            "[type=\"text\"], [name=\"message\"] { & > [data-attribute=\"value\"] {} }",
            "[type=\"text\"] { &:hover > [data-attribute=\"value\"][data-attribute-2=\"value\"] {} }",
            "@media print { [type=\"text\"][name=\"message\"] {} }",
            "[type=\"text\"] { @media print { [name=\"message\"] {} } }",
        ];
        let fail = vec![
            reject(
                "[type=\"text\"][name=\"message\"][data-attribute=\"value\"] {}",
                None,
                expected_message(
                    "[type=\"text\"][name=\"message\"][data-attribute=\"value\"]",
                    2,
                ),
                (1, 1, 1, 54),
            ),
            reject(
                "[type=\"text\"][name=\"message\"]:not([type=\"number\"][name=\"quality\"]) {}",
                None,
                expected_message(
                    "[type=\"text\"][name=\"message\"]:not([type=\"number\"][name=\"quality\"])",
                    2,
                ),
                (1, 1, 1, 67),
            ),
            reject(
                "[type=\"text\"][name=\"message\"][disabled] {}",
                None,
                expected_message("[type=\"text\"][name=\"message\"][disabled]", 2),
                (1, 1, 1, 40),
            ),
            reject(
                "[type=\"text\"] [name=\"message\"] [data-attribute=\"value\"] {}",
                None,
                expected_message(
                    "[type=\"text\"] [name=\"message\"] [data-attribute=\"value\"]",
                    2,
                ),
                (1, 1, 1, 56),
            ),
            reject(
                "[type=\"text\"], \n[type=\"number\"][name=\"quality\"][data-attribute=\"value\"] {}",
                None,
                expected_message(
                    "[type=\"number\"][name=\"quality\"][data-attribute=\"value\"]",
                    2,
                ),
                (2, 1, 2, 56),
            ),
            reject(
                "[type=\"text\"], \n[type=\"number\"][name=\"quality\"][disabled] {}",
                None,
                expected_message("[type=\"number\"][name=\"quality\"][disabled]", 2),
                (2, 1, 2, 42),
            ),
            reject(
                ":not([type=\"text\"][name=\"message\"][data-attribute=\"value\"]) {}",
                None,
                expected_message(
                    ":not([type=\"text\"][name=\"message\"][data-attribute=\"value\"])",
                    2,
                ),
                (1, 1, 1, 60),
            ),
            reject(
                ":not([type=\"text\"][name=\"message\"][disabled]) {}",
                None,
                expected_message(":not([type=\"text\"][name=\"message\"][disabled])", 2),
                (1, 1, 1, 46),
            ),
            reject(
                "[type=\"text\"][name=\"message\"][data-attribute=\"value\"] :not([data-attribute-2=\"value\"]) {}",
                None,
                expected_message(
                    "[type=\"text\"][name=\"message\"][data-attribute=\"value\"] :not([data-attribute-2=\"value\"])",
                    2,
                ),
                (1, 1, 1, 87),
            ),
            reject(
                "[type=\"text\"][name=\"message\"][data-attribute=\"value\"]:not([disabled]) {}",
                None,
                expected_message(
                    "[type=\"text\"][name=\"message\"][data-attribute=\"value\"]:not([disabled])",
                    2,
                ),
                (1, 1, 1, 70),
            ),
        ];
        Tester::new("selector-max-attribute", json!([2]), &pass, &fail).test();
    }

    #[test]
    fn stylelint_scss() {
        let pass = vec![
            ".[#{interpolation}] {}",
            "#{$interpolation}[type=\"text\"] {}",
            "[type=\"text\"]#{$interpolation} { margin: { left: 0; top: 0; }; }",
        ];
        let fail = vec![reject(
            "@include test { [type=\"text\"][name=\"message\"] {} }",
            None,
            expected_message("[type=\"text\"][name=\"message\"]", 0),
            (1, 17, 1, 46),
        )];
        Tester::new("selector-max-attribute", json!([0]), &pass, &fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn stylelint_ignore_attributes() {
        let pass = vec![
            "[dir] {}",
            "[dir=\"rtl\"] {}",
            "[my-attr] {}",
            "[my-other-attr] {}",
            "[my-attr] { --foo: 1px; }",
            "[my-attr] { --custom-property-set: {} }",
        ];
        let fail = vec![
            reject("[foo] {}", None, expected_message("[foo]", 0), (1, 1, 1, 6)),
            reject(
                "[not-my-attr] {}",
                None,
                expected_message("[not-my-attr]", 0),
                (1, 1, 1, 14),
            ),
        ];
        Tester::new(
            "selector-max-attribute",
            json!([0, { "ignoreAttributes": ["dir", "dir=\"rtl\"", "/^my-/"] }]),
            &pass,
            &fail,
        )
        .test();

        Tester::new(
            "selector-max-attribute",
            json!([0, { "ignoreAttributes": ["/^my-/"] }]),
            ["[my-attr] {}"],
            [reject(
                "[foo] {}",
                None,
                expected_message("[foo]", 0),
                (1, 1, 1, 6),
            )],
        )
        .test();
    }

    #[test]
    fn namespace_and_comment_inside_attribute() {
        let pass = vec![
            "[xml|dir=\"rtl\"] {}",
            "[dir|=\"rtl\"] {}",
            "[/* comment */ dir = \"rtl\"] {}",
        ];
        let fail = vec![reject(
            "[xml|foo=\"bar\"] {}",
            None,
            expected_message("[xml|foo=\"bar\"]", 0),
            (1, 1, 1, 16),
        )];
        Tester::new(
            "selector-max-attribute",
            json!([0, { "ignoreAttributes": ["dir"] }]),
            &pass,
            &fail,
        )
        .test();
    }
}
