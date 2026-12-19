//! Disallows unknown custom properties (`no-unknown-custom-properties`).
//!
//! # Checked Constructs
//!
//! 1. **Declared custom properties (`getDeclaredCustomPropertyNames`)**:
//!    Collects all custom property declarations (`--*: ...`) and `@property`
//!    registrations (`@property --foo` or `@property --foo, --bar`) across the
//!    stylesheet regardless of selector scope or source order.
//! 2. **Custom property usages (`var()`)**: Walks all declaration values and
//!    inspects `var(...)` function calls (case-insensitively). Any `var(--foo)`
//!    reference without a fallback whose custom property is not declared in the
//!    stylesheet is reported.
//! 3. **Fallback exemption**: `var(--foo, <fallback>)` is allowed even when
//!    `--foo` is undeclared, while any nested `var(--bar)` inside `<fallback>`
//!    is still checked.

use crate::{
    context::LintContext,
    utils::{ValueTokenKind, at_rule_prelude_span, decl_value_span, tokenize_value},
};
use oxc_css_parser::ast::{Statement, Stylesheet};
use std::collections::HashSet;

crate::define_oxstyle_rule! {
    /// Report `var()` references to undeclared custom properties without a fallback.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/no-unknown-custom-properties>
    ///
    /// ### What it does
    ///
    /// Enable with `true`; there are no rule-specific options. Custom property
    /// declarations and `@property` registrations anywhere in the same stylesheet
    /// count, regardless of selector scope or order. Other stylesheets are not checked.
    ///
    /// ```css
    /// a { color: var(--link-color); } /* Reported if --link-color is undeclared */
    /// b { color: var(--link-color, blue); } /* Has a fallback */
    /// ```
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to avoid custom properties in `var()` that match no definition. Browsers
    /// [reset the property to its initial or inherited value](https://developer.mozilla.org/en-US/docs/Web/CSS/Guides/Syntax/Error_handling#invalid_custom_properties)
    /// when there is no fallback.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// a { color: var(--foo); }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// a { --foo: #f00; color: var(--foo); }
    /// ```
    "no-unknown-custom-properties", correctness;
    #[derive(Debug, Default, Clone)]
    pub struct NoUnknownCustomProperties;
}

/// Formats the diagnostic message for an unknown custom property.
#[inline]
#[must_use]
pub fn rejected_message(property: &str) -> String {
    format!("Unknown custom property \"{property}\"")
}

impl crate::rules::CssRule for NoUnknownCustomProperties {
    fn from_configuration(
        _primary: Option<&serde_json::Value>,
        _secondary: Option<&serde_json::Value>,
    ) -> Option<Self> {
        Some(NoUnknownCustomProperties)
    }
    fn run_once<'a>(&self, ctx: &mut crate::lint::context::LintContext<'a>) {
        let stylesheet = ctx.stylesheet;
        self.check_stylesheet(stylesheet, ctx);
    }
}

crate::impl_rule_runner!(NoUnknownCustomProperties, run_once);

impl NoUnknownCustomProperties {
    fn check_stylesheet<'a>(&self, _ast: &'a Stylesheet<'a>, ctx: &mut LintContext<'a>) {
        let stylesheet = ctx.stylesheet;
        let source = ctx.source;
        let mut declared = HashSet::new();
        collect_statements(stylesheet.statements, source, &mut declared);
        check_statements(stylesheet.statements, &declared, ctx);
    }
}

/// Recursively collects all custom property names from declarations and `@property` rules.
fn collect_statements<'a>(
    statements: &'a [Statement<'a>],
    source: &'a str,
    declared: &mut HashSet<&'a str>,
) {
    for statement in statements {
        match statement {
            Statement::Declaration(decl) => {
                let span = decl.name.span();
                let name = source[span.start as usize..span.end as usize].trim();
                if name.starts_with("--") && name.len() > 2 {
                    declared.insert(name);
                }
            }
            Statement::QualifiedRule(rule) => {
                collect_statements(rule.block.statements, source, declared);
            }
            Statement::AtRule(at_rule) => {
                if at_rule
                    .name
                    .span
                    .slice(source)
                    .eq_ignore_ascii_case("property")
                    && let Some(prelude) = at_rule_prelude_span(source, at_rule)
                {
                    for tok in crate::utils::value_tokens(source, prelude) {
                        if tok.kind == ValueTokenKind::Ident
                            && tok.raw.starts_with("--")
                            && tok.raw.len() > 2
                        {
                            declared.insert(tok.raw);
                        }
                    }
                }
                if let Some(block) = &at_rule.block {
                    collect_statements(block.statements, source, declared);
                }
            }
            Statement::KeyframeBlock(block) => {
                collect_statements(block.block.statements, source, declared);
            }
            _ => {}
        }
    }
}

/// Recursively checks all `var(...)` calls across declarations in the stylesheet.
fn check_statements<'a>(
    statements: &'a [Statement<'a>],
    declared: &HashSet<&'a str>,
    ctx: &mut LintContext<'a>,
) {
    let source = ctx.source;
    for statement in statements {
        match statement {
            Statement::Declaration(decl) => {
                let Some(value_span) = decl_value_span(source, decl) else {
                    continue;
                };
                let tokens = tokenize_value(source, value_span);
                for (index, token) in tokens.iter().enumerate() {
                    if token.kind != ValueTokenKind::Function {
                        continue;
                    }
                    if !token
                        .raw
                        .strip_suffix('(')
                        .unwrap_or(token.raw)
                        .eq_ignore_ascii_case("var")
                    {
                        continue;
                    }
                    let Some(first) = tokens.get(index + 1) else {
                        continue;
                    };
                    if first.kind == ValueTokenKind::CloseParen || !first.raw.starts_with("--") {
                        continue;
                    }
                    if tokens.get(index + 2).is_some_and(|next| {
                        next.kind == ValueTokenKind::Comma
                            || (next.kind == ValueTokenKind::Other && matches!(next.raw, "/" | ":"))
                    }) {
                        continue;
                    }
                    if declared.contains(first.raw) {
                        continue;
                    }
                    ctx.report(
                        NoUnknownCustomProperties::NAME,
                        first.span,
                        rejected_message(first.raw),
                    );
                }
            }
            Statement::QualifiedRule(rule) => {
                check_statements(rule.block.statements, declared, ctx);
            }
            Statement::AtRule(at_rule) => {
                if let Some(block) = &at_rule.block {
                    check_statements(block.statements, declared, ctx);
                }
            }
            Statement::KeyframeBlock(block) => {
                check_statements(block.block.statements, declared, ctx);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    #[test]
    fn default_config() {
        let pass = [
            "a { --foo: #f00; color: var(--foo); }",
            "a { --foo: #f00; border: solid var(--foo); }",
            "a { color: var(--foo, #f00); }",
            "a { --foo: #f00; color: var(--bar, var(--foo)); }",
            "@property --foo { syntax: \"<color>\"; inherits: false; initial-value: #f00; }\na { color: var(--foo); }",
            "@property --foo, --bar { syntax: \"<color>\"; inherits: false; initial-value: #f00; }\na { color: var(--bar); }",
            "a { color: var(); }",
        ];
        let fail = [
            reject(
                "a { color: var(--foo); }",
                None,
                rejected_message("--foo"),
                (1, 16, 1, 21),
            ),
            reject(
                "a { border: solid var(--foo); }",
                None,
                rejected_message("--foo"),
                (1, 23, 1, 28),
            ),
            reject(
                "a { color: var(--foo, var(--bar)); }",
                None,
                rejected_message("--bar"),
                (1, 27, 1, 32),
            ),
        ];
        Tester::new("no-unknown-custom-properties", json!(true), pass, fail).test();
    }

    #[test]
    fn order_independence_comments_and_case_insensitivity() {
        Tester::new(
            "no-unknown-custom-properties",
            json!(true),
            [
                "a { color: VAR(--late); } :root { --late: green; }",
                "@PROPERTY /* c */ --foo /* c */, --bar { syntax: \"*\"; inherits: false; }\na { color: var(/* c */ --foo); }",
            ],
            [reject_warnings(
                "a { margin: VAR(--missing-a) var(--missing-b); }",
                None,
                vec![
                    (rejected_message("--missing-a"), (1, 17, 1, 28)),
                    (rejected_message("--missing-b"), (1, 34, 1, 45)),
                ],
            )],
        )
        .test();
    }
}
