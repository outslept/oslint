//! Disallows specified attribute names in attribute selectors (`selector-attribute-name-disallowed-list`).
//!
//! # Checked Constructs
//!
//! 1. **Attribute selectors in standard CSS rules**: Inspects every attribute
//!    selector (`[...]`) inside standard style rules (`isStandardSyntaxRule`)
//!    and checks its `qualifiedAttribute` name (including any namespace prefix
//!    such as `xml|lang`) against the configured disallowed patterns.
//! 2. **Non-standard syntax exclusions**: Skips rules with non-standard
//!    preprocessor selectors (such as SCSS `%placeholder` selectors,
//!    interpolations `#{...}` / `@{...}`, and Less mixin definitions).

use crate::{
    context::LintContext,
    rules::Rule,
    utils::{
        OptionMatcher, is_standard_syntax_selector, options_matches, parse_primary_option_matchers,
        selector_attribute_blocks,
    },
};
use oxc_css_parser::{Span, ast::QualifiedRule};

/// Formats the diagnostic message when a disallowed attribute name is used.
#[must_use]
pub fn rejected_message(name: &str) -> String {
    format!("Disallowed name \"{name}\"")
}

/// Advances `idx` past a backslash escape sequence in `s`.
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

/// Extracts the byte range `(start, end)` of the `qualifiedAttribute` name inside
/// an attribute selector block `(block_start, block_end)`.
fn attribute_name(selector: &str, (start, end): (usize, usize)) -> Option<(usize, usize)> {
    let bytes = selector.as_bytes();
    let mut i = start;

    // Skip leading whitespace and comments inside `[`
    while i < end {
        if bytes[i].is_ascii_whitespace() {
            i += 1;
        } else if i + 1 < end && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < end && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = if i + 1 < end { i + 2 } else { end };
        } else {
            break;
        }
    }

    let name_start = i;
    while i < end {
        let b = bytes[i];
        if b == b'\\' {
            i = skip_escape(selector, i).min(end);
            continue;
        }
        // Stop at comment start `/*`
        if b == b'/' && i + 1 < end && bytes[i + 1] == b'*' {
            break;
        }
        // Allow universal namespace prefix `*|` at the start of the qualified attribute
        if b == b'*' && i == name_start && i + 1 < end && bytes[i + 1] == b'|' {
            i += 2;
            continue;
        }
        // Allow namespace separator `|` unless it is the `|=` operator
        if b == b'|' {
            if i + 1 < end && bytes[i + 1] == b'=' {
                break;
            }
            i += 1;
            continue;
        }
        if b.is_ascii_whitespace() || matches!(b, b'~' | b'^' | b'$' | b'*' | b'=') {
            break;
        }
        i += 1;
    }

    if i == name_start {
        None
    } else {
        Some((name_start, i.min(end)))
    }
}

crate::define_stx_lint! {
    /// Disallows attribute selectors by attribute name.
    ///
    /// Set to a name or a list of names and `/regex/` patterns. Matches the name, not
    /// the operator or value. Does not fix violations.
    ///
    /// Example: `a[data-auto] {}` is disallowed by `/^data-/`.
    "selector-attribute-name-disallowed-list", restriction;

    #[derive(Debug, Default, Clone)]
    pub struct SelectorAttributeNameDisallowedList {
        /// Compiled string or regex matchers for disallowed attribute names.
        disallowed: Vec<OptionMatcher>,
    }
}

impl SelectorAttributeNameDisallowedList {
    /// Creates a new rule instance from the primary configuration value.
    #[must_use]
    pub fn from_config(primary: &serde_json::Value) -> Self {
        Self {
            disallowed: parse_primary_option_matchers(primary),
        }
    }

    /// Checks all attribute selectors within `selector_span`.
    fn check_selector_span(&self, selector_span: Span, ctx: &mut LintContext<'_>) {
        let raw = ctx.slice(selector_span);
        if raw.trim_end().ends_with(':') || !is_standard_syntax_selector(raw) {
            return;
        }

        for block in selector_attribute_blocks(raw) {
            let Some((start, end)) = attribute_name(raw, block) else {
                continue;
            };
            let name = &raw[start..end];
            if !options_matches(&self.disallowed, name) {
                continue;
            }
            ctx.report(
                self.name(),
                Span {
                    start: selector_span.start + start as u32,
                    end: selector_span.start + end as u32,
                },
                rejected_message(name),
            );
        }
    }
}

impl Rule for SelectorAttributeNameDisallowedList {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn check_qualified_rule<'a>(&self, rule: &'a QualifiedRule<'a>, ctx: &mut LintContext<'a>) {
        self.check_selector_span(rule.selector.span, ctx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    #[test]
    fn stylelint_default_config() {
        let pass = [
            "a[title] { }",
            "a[target=\"_blank\"] { }",
            "a[href$=\".pdf\"] { }",
            "div[lang~=\"en-us\"] { }",
            "/* stylelint-disable-next-line selector-attribute-name-disallowed-list */\ndiv[class*=\"foo\"], /* stylelint-disable-next-line selector-attribute-name-disallowed-list */\ndiv[id*=\"foo\"],\n/* stylelint-disable-next-line selector-attribute-name-disallowed-list */\ndiv[data-foo*=\"foo\"]\n{ color: red; }",
        ];
        let fail = [
            reject(
                "[class*=\"foo\"] { }",
                None,
                rejected_message("class"),
                (1, 2, 1, 7),
            ),
            reject(
                "[ class*=\"foo\" ] { }",
                None,
                rejected_message("class"),
                (1, 3, 1, 8),
            ),
            reject(
                "[class *= \"foo\"] { }",
                None,
                rejected_message("class"),
                (1, 2, 1, 7),
            ),
            reject(
                "[disabled] { }",
                None,
                rejected_message("disabled"),
                (1, 2, 1, 10),
            ),
            reject(
                "[id~=\"bar\"] { }",
                None,
                rejected_message("id"),
                (1, 2, 1, 4),
            ),
            reject(
                "[data-foo*=\"bar\"] { }",
                None,
                rejected_message("data-foo"),
                (1, 2, 1, 10),
            ),
            reject(
                "[ data-foo *= \"bar\" ] { }",
                None,
                rejected_message("data-foo"),
                (1, 3, 1, 11),
            ),
            reject_warnings(
                "/* a comment */\ndiv[class*=\"foo\"], /* a comment */\ndiv[id*=\"foo\"],\n/* a comment */\ndiv[data-foo*=\"foo\"]\n{ color: red; }",
                None,
                vec![
                    (rejected_message("class"), (2, 5, 2, 10)),
                    (rejected_message("id"), (3, 5, 3, 7)),
                    (rejected_message("data-foo"), (5, 5, 5, 13)),
                ],
            ),
        ];
        Tester::new(
            "selector-attribute-name-disallowed-list",
            json!(["class", "disabled", "id", "/^data-/"]),
            pass,
            fail,
        )
        .test();

        Tester::new(
            "selector-attribute-name-disallowed-list",
            json!("/^data-/"),
            ["a[title] { }"],
            [reject(
                "a[data-foo=\"bar\"] { }",
                None,
                rejected_message("data-foo"),
                (1, 3, 1, 11),
            )],
        )
        .test();
    }

    #[test]
    fn namespaces_comments_utf8_and_non_standard_rules() {
        let pass = ["a[lang|=\"en\"] { }", "a[\\f00] { }"];
        let fail = [
            reject(
                "a[xml|lang=\"en\"] { }",
                None,
                rejected_message("xml|lang"),
                (1, 3, 1, 11),
            ),
            reject(
                "a[/* comment */class/* comment */=\"foo\"] { }",
                None,
                rejected_message("class"),
                (1, 16, 1, 21),
            ),
            reject(
                "a[data-\\абв=\"1\"] { }",
                None,
                rejected_message("data-\\абв"),
                (1, 3, 1, 12),
            ),
        ];
        Tester::new(
            "selector-attribute-name-disallowed-list",
            json!(["class", "xml|lang", "/^data-/"]),
            pass,
            fail,
        )
        .test();

        Tester::new(
            "selector-attribute-name-disallowed-list",
            json!(["class"]),
            ["%placeholder[class] { }", ".#{$foo}[class] { }"],
            [],
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }
}
