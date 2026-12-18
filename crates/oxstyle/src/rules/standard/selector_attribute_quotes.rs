use crate::lint::standard::standard_selector_rule;
use std::borrow::Cow;

use crate::{
    context::LintContext,
    diagnostic::Fix,
    lint::semantic::{AstKind, AstNode},
    rules::CssRule,
    utils::is_valid_identifier,
};
use oxc_css_parser::ast::AttributeSelectorValue;
use serde_json::Value;

crate::define_oxstyle_rule! {
    /// Require or disallow quotes for attribute values.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/selector-attribute-quotes>
    ///
    /// ### What it does
    ///
    /// With `"always"`, reports attribute values written without quotes. With
    /// `"never"`, reports quoted values whose contents are a valid CSS
    /// identifier, so removing the quotes keeps the selector valid. Presence
    /// selectors such as `[title]` have no value and are never reported.
    ///
    /// ### Why is this bad?
    ///
    /// Mixing quoted and unquoted values makes a codebase inconsistent. Quotes
    /// are also easy to forget on values that are not identifiers, such as
    /// `[data-id=1]`.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code with `"always"`:
    ///
    /// ```css
    /// [title=flower] {}
    /// [class^=top] {}
    /// ```
    ///
    /// Examples of **correct** code with `"always"`:
    ///
    /// ```css
    /// [title="flower"] {}
    /// [class^='top'] {}
    /// ```
    ///
    /// Examples of **incorrect** code with `"never"`:
    ///
    /// ```css
    /// [target="_blank"] {}
    /// ```
    ///
    /// Examples of **correct** code with `"never"`:
    ///
    /// ```css
    /// [target=_blank] {}
    /// [href="te'st"] {}
    /// ```
    "selector-attribute-quotes", style, fix = fix,
    short_description = "Require or disallow quotes for attribute values.";
    #[derive(Debug, Clone)]
    pub struct SelectorAttributeQuotes {
        mode: QuoteMode,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum QuoteMode {
    Always,
    Never,
}

#[must_use]
pub fn expected_message(value: &str) -> String {
    format!("Expected quotes around \"{value}\"")
}

#[must_use]
pub fn rejected_message(value: &str) -> String {
    format!("Expected no quotes around \"{value}\"")
}

/// Removes simple `\x` escapes. Values with hex escapes are left untouched,
/// because `\41` cannot be unescaped by dropping the backslash.
fn unescape(raw: &str) -> Cow<'_, str> {
    let has_hex_escape = raw
        .as_bytes()
        .windows(2)
        .any(|w| w[0] == b'\\' && w[1].is_ascii_hexdigit());
    if !raw.contains('\\') || has_hex_escape {
        return raw.into();
    }
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(c) = chars.next() {
        out.push(if c == '\\' {
            chars.next().unwrap_or(c)
        } else {
            c
        });
    }
    out.into()
}

impl CssRule for SelectorAttributeQuotes {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let mode = match primary?.as_str()? {
            "always" => QuoteMode::Always,
            "never" => QuoteMode::Never,
            _ => return None,
        };
        Some(Self { mode })
    }

    fn run<'a>(&self, node: &AstNode<'a>, ctx: &mut LintContext<'a>) {
        let AstKind::AttributeSelector(attr) = node.kind() else {
            return;
        };
        // stylelint only looks at selectors that have both an operator and a value.
        if attr.matcher.is_none() {
            return;
        }
        let Some(value) = &attr.value else {
            return;
        };
        let quoted = match value {
            AttributeSelectorValue::Str(_) => true,
            AttributeSelectorValue::LessEscapedStr(_) | AttributeSelectorValue::TokenSeq(_) => {
                return;
            }
            _ => false,
        };
        if quoted == (self.mode == QuoteMode::Always) {
            return;
        }

        let span = value.span();
        let source = ctx.source;
        let Some(raw) = source.get(span.start as usize..span.end as usize) else {
            return;
        };
        if standard_selector_rule(ctx, node).is_none() {
            return;
        }

        match self.mode {
            QuoteMode::Always => {
                let value = unescape(raw);
                let quoted_text = match &value {
                    Cow::Owned(v) => v.replace('\\', "\\\\").replace('"', "\\\""),
                    Cow::Borrowed(v) => (*v).to_string(),
                };
                ctx.report_with_fix(
                    Self::NAME,
                    span,
                    expected_message(&value),
                    Some(Fix::single(span, format!("\"{quoted_text}\""))),
                );
            }
            QuoteMode::Never => {
                // The raw text still contains escapes, which is what decides
                // whether the unquoted form is a valid identifier (stylelint#4300).
                let Some(inner) = raw.get(1..raw.len().saturating_sub(1)) else {
                    return;
                };
                if inner.is_empty() || !is_valid_identifier(inner) {
                    return;
                }
                ctx.report_with_fix(
                    Self::NAME,
                    span,
                    rejected_message(&unescape(inner)),
                    Some(Fix::single(span, inner.to_string())),
                );
            }
        }
    }
}

crate::impl_rule_runner!(SelectorAttributeQuotes, run = [AttributeSelector]);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    const RULE_NAME: &str = SelectorAttributeQuotes::NAME;

    #[test]
    fn always() {
        let pass = [
            "[title] { }",
            "a[target=\"_blank\"] { }",
            "a[ target=\"_blank\" ] { }",
            "[class|=\"top\"] { }",
            "[class |= \"top\"] { }",
            "[title~='text'] { }",
            "[data-attribute='component'] { }",
            "[frame=\"hsides\" i] { }",
            "[frame='hsides' i] { }",
            "[data-style='value'][data-loading] { }",
            ":root { --foo: 1px; }",
            "html { --foo: 1px; }",
            ":root { --custom-property-set: {} }",
            "html { --custom-property-set: {} }",
            "a[href=\"te's't\"] { }",
            "a[href='te\"s\"t'] { }",
            "/* stylelint-disable-next-line selector-attribute-quotes */\na[title=flower], /* stylelint-disable-next-line selector-attribute-quotes */\na[class^=top],\n/* stylelint-disable-next-line selector-attribute-quotes */\na[title~=text]\n{ }",
        ];
        let fail = [
            reject(
                "a[title=flower] { }",
                "a[title=\"flower\"] { }",
                expected_message("flower"),
                (1, 9, 1, 15),
            )
            .with_edit_info(0, (8, 14, "\"flower\"")),
            reject(
                "a[ title=flower ] { }",
                "a[ title=\"flower\" ] { }",
                expected_message("flower"),
                (1, 10, 1, 16),
            )
            .with_edit_info(0, (9, 15, "\"flower\"")),
            reject(
                "[class^=top] { }",
                "[class^=\"top\"] { }",
                expected_message("top"),
                (1, 9, 1, 12),
            )
            .with_edit_info(0, (8, 11, "\"top\"")),
            reject(
                "[class ^= top] { }",
                "[class ^= \"top\"] { }",
                expected_message("top"),
                (1, 11, 1, 14),
            )
            .with_edit_info(0, (10, 13, "\"top\"")),
            reject(
                "[frame=hsides i] { }",
                "[frame=\"hsides\" i] { }",
                expected_message("hsides"),
                (1, 8, 1, 14),
            )
            .with_edit_info(0, (7, 13, "\"hsides\"")),
            reject(
                "[data-style=value][data-loading] { }",
                "[data-style=\"value\"][data-loading] { }",
                expected_message("value"),
                (1, 13, 1, 18),
            )
            .with_edit_info(0, (12, 17, "\"value\"")),
            reject(
                r#"[href=te\'s\"t] { }"#,
                r#"[href="te's\"t"] { }"#,
                expected_message("te's\"t"),
                (1, 7, 1, 15),
            )
            .with_edit_info(0, (6, 14, r#""te's\"t""#)),
            reject(
                r#"[href=\"test\"] { }"#,
                r#"[href="\"test\""] { }"#,
                expected_message("\"test\""),
                (1, 7, 1, 15),
            )
            .with_edit_info(0, (6, 13, r#""\"test\""#)),
            reject(
                r"[href=\'test\'] { }",
                r#"[href="'test'"] { }"#,
                expected_message("'test'"),
                (1, 7, 1, 15),
            )
            .with_edit_info(0, (6, 14, r#""'test'""#)),
            reject_warnings(
                "/* a comment */\na[title=flower], /* a comment */\na[class^=top],\n/* a comment */\na[title~=text]\n{ }",
                "/* a comment */\na[title=\"flower\"], /* a comment */\na[class^=\"top\"],\n/* a comment */\na[title~=\"text\"]\n{ }",
                vec![
                    (expected_message("flower"), (2, 9, 2, 15)),
                    (expected_message("top"), (3, 10, 3, 13)),
                    (expected_message("text"), (5, 10, 5, 14)),
                ],
            )
            .with_edit_info(0, (24, 30, "\"flower\"")),
        ];
        Tester::new(RULE_NAME, json!("always"), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn never() {
        let pass = [
            "[title] { }",
            "[title=flower] { }",
            "[class^=top] { }",
            "[frame=hsides i] { }",
            "[data-style=value][data-loading] { }",
            r#"a[href=te\'s\"t] { }"#,
            r#"[href=\"test\"] { }"#,
            r"[href=\'test\'] { }",
            r#"[href="te'st"] { }"#,
            r#"[href='te"st'] { }"#,
        ];
        let fail = [
            reject(
                "a[target=\"_blank\"] { }",
                "a[target=_blank] { }",
                rejected_message("_blank"),
                (1, 10, 1, 18),
            )
            .with_edit_info(0, (9, 17, "_blank")),
            reject(
                "a[ target=\"_blank\" ] { }",
                "a[ target=_blank ] { }",
                rejected_message("_blank"),
                (1, 11, 1, 19),
            )
            .with_edit_info(0, (10, 18, "_blank")),
            reject(
                "[class|=\"top\"] { }",
                "[class|=top] { }",
                rejected_message("top"),
                (1, 9, 1, 14),
            )
            .with_edit_info(0, (8, 13, "top")),
            reject(
                "[class |= \"top\"] { }",
                "[class |= top] { }",
                rejected_message("top"),
                (1, 11, 1, 16),
            )
            .with_edit_info(0, (10, 15, "top")),
            reject(
                "[title~='text'] { }",
                "[title~=text] { }",
                rejected_message("text"),
                (1, 9, 1, 15),
            )
            .with_edit_info(0, (8, 14, "text")),
            reject(
                "[data-attribute='component'] { }",
                "[data-attribute=component] { }",
                rejected_message("component"),
                (1, 17, 1, 28),
            )
            .with_edit_info(0, (16, 27, "component")),
            reject(
                "[frame=\"hsides\" i] { }",
                "[frame=hsides i] { }",
                rejected_message("hsides"),
                (1, 8, 1, 16),
            )
            .with_edit_info(0, (7, 15, "hsides")),
            reject(
                "[frame='hsides' i] { }",
                "[frame=hsides i] { }",
                rejected_message("hsides"),
                (1, 8, 1, 16),
            )
            .with_edit_info(0, (7, 15, "hsides")),
            reject(
                "[data-style='value'][data-loading] { }",
                "[data-style=value][data-loading] { }",
                rejected_message("value"),
                (1, 13, 1, 20),
            )
            .with_edit_info(0, (12, 19, "value")),
            reject(
                r"[href='te\'s\'t'] { }",
                r"[href=te\'s\'t] { }",
                rejected_message("te's't"),
                (1, 7, 1, 17),
            )
            .with_edit_info(0, (6, 16, r"te\'s\'t")),
            reject(
                r#"[href="te\"s\"t"] { }"#,
                r#"[href=te\"s\"t] { }"#,
                rejected_message("te\"s\"t"),
                (1, 7, 1, 17),
            )
            .with_edit_info(0, (6, 16, r#"te\"s\"t"#)),
            reject(
                "a[target=\"_blank\"], /* comment */ a { }",
                "a[target=_blank], /* comment */ a { }",
                rejected_message("_blank"),
                (1, 10, 1, 18),
            )
            .with_edit_info(0, (9, 17, "_blank")),
        ];
        Tester::new(RULE_NAME, json!("never"), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn scss_interpolation_is_not_checked() {
        let always = [
            "[class=\"#{$variable}\"] { }",
            "[data-attribute^='#{$variable}'] { }",
            "[class=#{$variable}] { } { }",
        ];
        Tester::new(RULE_NAME, json!("always"), always, [])
            .with_custom_syntax("postcss-scss")
            .test();
        let never = [
            "[class=#{$variable}] { }",
            "[data-attribute^=#{$variable}] { }",
            "[class=\"#{$variable}\"] { }",
        ];
        Tester::new(RULE_NAME, json!("never"), never, [])
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn less_interpolation_is_not_checked() {
        let always = [
            "[class=\"@{variable}\"] { }",
            "[data-attribute^='@{variable}'] { }",
            "[class=@{variable}] { }",
        ];
        Tester::new(RULE_NAME, json!("always"), always, [])
            .with_custom_syntax("postcss-less")
            .test();
        let never = [
            "[class=@{variable}] { }",
            "[data-attribute^=@{variable}] { }",
            "[class=\"@{variable}\"] { }",
        ];
        Tester::new(RULE_NAME, json!("never"), never, [])
            .with_custom_syntax("postcss-less")
            .test();
    }
}
