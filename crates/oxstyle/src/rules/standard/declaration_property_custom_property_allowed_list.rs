//! Specifies a list of allowed custom properties for a declaration property
//! (`declaration-property-custom-property-allowed-list`).
//!
//! # Checked Constructs
//!
//! 1. **`var()` custom property references**: inspects the first argument of
//!    every `var(...)` call (case-insensitive, including nested fallbacks and
//!    calls inside other functions such as `calc()`) within standard CSS
//!    declarations whose property name matches one or more configured keys.
//! 2. **Combined allow-lists**: if multiple property keys (literal strings or
//!    `/regex/` patterns) match a declaration's property name, their allowed
//!    custom property lists are combined.
//! 3. **Ignored constructs**:
//!    - Declarations whose property does not match any configured key.
//!    - Non-standard declarations, properties, or interpolated custom property
//!      values (`$var`, `@var`, `--#{$foo}`).
//!    - Empty `var()` calls or `var()` calls whose first token is not a custom
//!      property (`--*`).

use serde_json::Value;

use crate::{
    context::LintContext,
    lint::semantic::{AstKind, AstNode},
    rules::CssRule,
    utils::{
        OptionMatcher, ValueTokenKind, decl_value_span, ident_name, is_custom_property,
        is_standard_syntax_property, is_standard_syntax_value, parse_property_matcher_entries,
        tokenize_value,
    },
};

crate::define_oxstyle_rule! {
    /// Restricts which custom properties a declaration may reference with `var()`.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/declaration-property-custom-property-allowed-list>
    ///
    /// ### What it does
    ///
    /// The primary option maps property names or `/regex/` patterns to one or
    /// more allowed custom property names or `/regex/` patterns. All matching
    /// entries contribute to the allow list. Declarations with no matching
    /// entry are unrestricted; nested `var()` calls are also checked.
    ///
    /// With `{"color": "--accent"}`:
    ///
    /// ```css
    /// a { color: var(--accent); } /* passes */
    /// a { color: var(--other); } /* reported */
    /// ```
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to enforce a subset of custom properties for a property as a convention.
    /// For example, allow only `/^--radius-/` for `/radius$/`, so that only radius tokens are
    /// used for radii; `/^--space-/` for `/^(margin|padding|gap)/`, so that only spacing tokens
    /// are used for spacing.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// a { color: var(--bar); }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// a { color: var(--foo-baz); }
    /// ```
    "declaration-property-custom-property-allowed-list", restriction, short_description = "Specify a list of allowed custom properties for a declaration property";

    #[derive(Debug, Default, Clone)]
    pub struct DeclarationPropertyCustomPropertyAllowedList {
        /// Configured `(property_matcher, allowed_custom_property_matchers)` pairs.
        entries: Vec<(OptionMatcher, Vec<OptionMatcher>)>,
    }
}

impl DeclarationPropertyCustomPropertyAllowedList {
    /// Parses the primary configuration object mapping property patterns to allowed custom properties.
    #[must_use]
    pub fn from_config(primary: &Value) -> Option<Self> {
        Some(Self {
            entries: parse_property_matcher_entries(primary)?,
        })
    }
}

/// Formats the diagnostic message for a disallowed custom property reference.
#[must_use]
pub fn rejected_message(property: &str, custom_property: &str) -> String {
    format!("Disallowed custom property \"{custom_property}\" for property \"{property}\"")
}

/// Fast zero-allocation pre-check equivalent to Stylelint's `mayIncludeRegexes.varFunction`.
#[inline]
fn contains_var_function(s: &str) -> bool {
    s.as_bytes()
        .windows(4)
        .any(|w| w.eq_ignore_ascii_case(b"var("))
}

impl CssRule for DeclarationPropertyCustomPropertyAllowedList {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        Self::from_config(primary?)
    }

    fn run<'a>(&self, node: &AstNode<'a>, ctx: &mut LintContext<'a>) {
        let AstKind::Declaration(decl) = node.kind() else {
            return;
        };
        let Some(prop) = ident_name(&decl.name) else {
            return;
        };
        let Some(value_span) = decl_value_span(ctx.source, decl) else {
            return;
        };
        if !contains_var_function(ctx.slice(value_span)) {
            return;
        }
        if !ctx.is_standard_declaration(decl) || !is_standard_syntax_property(prop) {
            return;
        }
        let mut any_match = false;
        let mut allowed: Vec<&OptionMatcher> = Vec::new();
        for (key, allowed_for_key) in &self.entries {
            if key.is_match(prop) {
                any_match = true;
                allowed.extend(allowed_for_key);
            }
        }
        if !any_match {
            return;
        }
        let tokens = tokenize_value(ctx.source, value_span);
        let bytes = ctx.source.as_bytes();
        let max_end = value_span.end as usize;
        for (index, token) in tokens.iter().enumerate() {
            if token.kind != ValueTokenKind::Function {
                continue;
            }
            let function_name = token.raw.strip_suffix('(').unwrap_or(token.raw);
            if !function_name.eq_ignore_ascii_case("var") {
                continue;
            }
            let Some(first) = tokens.get(index + 1) else {
                continue;
            };
            let start = first.span.start as usize;
            let mut end = start;
            while end < max_end {
                let b = bytes[end];
                if b.is_ascii_whitespace()
                    || matches!(b, b',' | b'(' | b')' | b':' | b'"' | b'\'' | b';' | b'/')
                {
                    break;
                }
                end += 1;
            }
            let custom_property = &ctx.source[start..end];
            if !is_custom_property(custom_property) || !is_standard_syntax_value(custom_property) {
                continue;
            }
            if allowed
                .iter()
                .any(|matcher| matcher.is_match(custom_property))
            {
                continue;
            }
            ctx.report(
                Self::NAME,
                oxc_css_parser::Span {
                    start: first.span.start,
                    end: end as u32,
                },
                rejected_message(prop, custom_property),
            );
        }
    }
}

crate::impl_rule_runner!(
    DeclarationPropertyCustomPropertyAllowedList,
    run = [Declaration]
);

#[cfg(test)]
mod tests {
    use super::{DeclarationPropertyCustomPropertyAllowedList, rejected_message};
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    const RULE_NAME: &str = DeclarationPropertyCustomPropertyAllowedList::NAME;

    #[test]
    fn stylelint_default_config() {
        let pass = [
            "a { color: red; }",
            "a { color: var(); }",
            "a { color: var(--foo-baz); }",
            "a { background-color: var(--foo-baz); }",
            "a { border: var(--foo-baz) solid var(--bar); }",
            "a { top: var(--baz); }",
        ];
        let fail = [
            reject(
                "a { color: var(--bar); }",
                None,
                rejected_message("color", "--bar"),
                (1, 16, 1, 21),
            ),
            reject(
                "a { background-color: var(--bar); }",
                None,
                rejected_message("background-color", "--bar"),
                (1, 27, 1, 32),
            ),
            reject_warnings(
                "a { border: var(--baz) solid var(--qux); }",
                None,
                vec![
                    (rejected_message("border", "--baz"), (1, 17, 1, 22)),
                    (rejected_message("border", "--qux"), (1, 34, 1, 39)),
                ],
            ),
            reject(
                "a { border: calc(var(--baz) * 2) solid; }",
                None,
                rejected_message("border", "--baz"),
                (1, 22, 1, 27),
            ),
            reject(
                "a { background-color: var(--foo-baz, var(--qux)); }",
                None,
                rejected_message("background-color", "--qux"),
                (1, 42, 1, 47),
            ),
            reject(
                "a { color: VAR(--baz); }",
                None,
                rejected_message("color", "--baz"),
                (1, 16, 1, 21),
            ),
        ];
        Tester::new(
            RULE_NAME,
            json!([{
                "/color/": ["/^--foo-/"],
                "border": ["/^--foo-/", "--bar"],
            }]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn additional_edge_cases() {
        // Overlapping property patterns combine their allowed lists; scalar string values work; empty array disallows all
        let pass = [
            "a { background-color: var(--color-primary); }",
            "a { background-color: var(--bg-surface); }",
            "a { content: \"var(--disallowed)\"; }",
            "a { color: red /* var(--disallowed) */; }",
        ];
        let fail = [
            reject(
                "a { background-color: var(--other); }",
                None,
                rejected_message("background-color", "--other"),
                (1, 27, 1, 34),
            ),
            reject(
                "a { display: var(--any); }",
                None,
                rejected_message("display", "--any"),
                (1, 18, 1, 23),
            ),
        ];
        Tester::new(
            RULE_NAME,
            json!([{
                "/color/": "--color-primary",
                "background-color": ["--bg-surface"],
                "display": [],
            }]),
            pass,
            fail,
        )
        .test();

        // Non-standard SCSS syntax is ignored
        Tester::new(
            RULE_NAME,
            json!([{ "color": ["--allowed"] }]),
            [
                "a { $color: var(--disallowed); }",
                "a { color: var(--#{$interpolated}); }",
            ],
            [reject(
                "a { color: var(--disallowed); }",
                None,
                rejected_message("color", "--disallowed"),
                (1, 16, 1, 28),
            )],
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }
}
