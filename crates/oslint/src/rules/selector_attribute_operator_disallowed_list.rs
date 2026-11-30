//! Disallows specified operators in attribute selectors (`selector-attribute-operator-disallowed-list`).
//!
//! # Checked Constructs
//!
//! 1. **Attribute selectors with operators**: Inspects every attribute
//!    selector (`[...]`) in standard CSS style rules (`isStandardSyntaxRule`)
//!    that specifies an operator (`=`, `~=`, `|=`, `^=`, `$=`, `*=`), and
//!    reports any operator included in the configured disallowed list.
//! 2. **Presence-only attribute selectors**: Attribute selectors without an
//!    operator (e.g. `a[target]`) are ignored.
//! 3. **Non-standard syntax exclusions**: Ignores rules with non-standard
//!    preprocessor selectors (`%placeholder`, `#{...}`, `@{...}`, `.mixin()`)
//!    and custom property sets (`--foo: {}`).

use crate::{
    context::LintContext,
    rules::Rule,
    utils::{is_standard_syntax_selector, selector_attribute_blocks},
};
use oxc_css_parser::{Span, ast::QualifiedRule};

/// Formats the diagnostic message when a disallowed attribute operator is used.
#[must_use]
pub fn rejected_message(operator: &str) -> String {
    format!("Disallowed operator \"{operator}\"")
}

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

/// Finds the byte range `(start, end)` of the attribute operator inside `(block_start, block_end)`.
fn operator(selector: &str, (start, end): (usize, usize)) -> Option<(usize, usize)> {
    let bytes = selector.as_bytes();
    let mut i = start;
    let mut quote = 0u8;
    while i < end {
        let b = bytes[i];
        if quote != 0 {
            if b == b'\\' {
                i = skip_escape(selector, i).min(end);
                continue;
            }
            if b == quote {
                quote = 0;
            }
            i += 1;
            continue;
        }
        if b == b'\\' {
            i = skip_escape(selector, i).min(end);
            continue;
        }
        if b == b'/' && i + 1 < end && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < end && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = if i + 1 < end { i + 2 } else { end };
            continue;
        }
        if b == b'"' || b == b'\'' {
            quote = b;
            i += 1;
            continue;
        }
        if matches!(b, b'~' | b'|' | b'^' | b'$' | b'*') && i + 1 < end && bytes[i + 1] == b'=' {
            return Some((i, i + 2));
        }
        if b == b'=' {
            return Some((i, i + 1));
        }
        i += 1;
    }
    None
}

crate::define_stx_lint! {
    /// Disallows listed operators in attribute selectors.
    ///
    /// Set to a literal operator or a list of operators, such as `["*=", "~="]`.
    /// Attribute presence selectors have no operator and are not checked. Does not fix violations.
    ///
    /// Example: `[class*="foo"] {}` is disallowed when `*=` is listed.
    "selector-attribute-operator-disallowed-list", restriction;

    #[derive(Debug, Default, Clone)]
    pub struct SelectorAttributeOperatorDisallowedList {
        /// Disallowed attribute selector operators.
        disallowed: Vec<String>,
    }
}

impl SelectorAttributeOperatorDisallowedList {
    /// Creates a new rule instance from the primary configuration value.
    #[must_use]
    pub fn from_config(primary: &serde_json::Value) -> Self {
        Self {
            disallowed: strings_from(primary),
        }
    }

    /// Checks all attribute selector operators within `selector_span`.
    fn check_selector_span(&self, selector_span: Span, ctx: &mut LintContext<'_>) {
        let raw = ctx.slice(selector_span);
        if raw.trim_end().ends_with(':') || !is_standard_syntax_selector(raw) {
            return;
        }

        for block in selector_attribute_blocks(raw) {
            let Some((start, end)) = operator(raw, block) else {
                continue;
            };
            let value = &raw[start..end];
            if !self.disallowed.iter().any(|o| o == value) {
                continue;
            }
            ctx.report(
                self.name(),
                Span {
                    start: selector_span.start + start as u32,
                    end: selector_span.start + end as u32,
                },
                rejected_message(value),
            );
        }
    }
}

impl Rule for SelectorAttributeOperatorDisallowedList {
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
        let pass = vec![
            "a[target] { }",
            "a[target=\"_blank\"] { }",
            "[class|=\"top\"] { }",
            "[class^=top] { }",
            "[class$=\"test\"] { }",
            ":root { --foo: 1px; }",
            "html { --foo: 1px; }",
            ":root { --custom-property-set: {} }",
            "html { --custom-property-set: {} }",
            "/* stylelint-disable-next-line selector-attribute-operator-disallowed-list */\na[class*=\"foo\"], /* stylelint-disable-next-line selector-attribute-operator-disallowed-list */\na[id~=\"foo\"],\n/* stylelint-disable-next-line selector-attribute-operator-disallowed-list */\na[data-foo*=\"foo\"]\n{ }",
        ];
        let fail = vec![
            reject(
                "[title~=\"flower\"] { }",
                None,
                rejected_message("~="),
                (1, 7, 1, 9),
            ),
            reject(
                "[ title~=\"flower\" ] { }",
                None,
                rejected_message("~="),
                (1, 8, 1, 10),
            ),
            reject(
                "[title ~= \"flower\"] { }",
                None,
                rejected_message("~="),
                (1, 8, 1, 10),
            ),
            reject(
                "[class*=test] { }",
                None,
                rejected_message("*="),
                (1, 7, 1, 9),
            ),
            reject_warnings(
                "/* a comment */\na[class*=\"foo\"], /* a comment */\na[id~=\"foo\"],\n/* a comment */\na[data-foo*=\"foo\"]\n{ }",
                None,
                vec![
                    (rejected_message("*="), (2, 8, 2, 10)),
                    (rejected_message("~="), (3, 5, 3, 7)),
                    (rejected_message("*="), (5, 11, 5, 13)),
                ],
            ),
        ];
        Tester::new(
            "selector-attribute-operator-disallowed-list",
            json!(["*=", "~="]),
            &pass,
            &fail,
        )
        .test();

        Tester::new(
            "selector-attribute-operator-disallowed-list",
            json!("*="),
            ["a[target=\"_blank\"] { }"],
            [reject(
                "[title*=\"foo\"] { }",
                None,
                rejected_message("*="),
                (1, 7, 1, 9),
            )],
        )
        .test();
    }

    #[test]
    fn escapes_comments_and_non_standard_rules() {
        let pass = vec!["a[data\\*=foo] { }", "a[/* *= */ target=\"_blank\"] { }"];
        let fail = vec![reject(
            "a[/* comment */ title*=\"flower\"] { }",
            None,
            rejected_message("*="),
            (1, 22, 1, 24),
        )];
        Tester::new(
            "selector-attribute-operator-disallowed-list",
            json!(["*="]),
            &pass,
            &fail,
        )
        .test();

        Tester::new(
            "selector-attribute-operator-disallowed-list",
            json!(["*="]),
            [
                "%foo[title*=\"flower\"] { }",
                ".#{$foo}[title*=\"flower\"] { }",
            ],
            &[],
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }
}
