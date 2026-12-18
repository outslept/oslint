//! Disallows deprecated properties (`property-no-deprecated`).
//!
//! # Checked Constructs
//!
//! 1. **Standard CSS declarations**: Checks each declaration property name
//!    (case-insensitively) against Stylelint's `DEPRECATED_PROPS_REMAP` table:
//!    - Properties with a known replacement (e.g. `grid-gap` → `gap`,
//!      `word-wrap` → `overflow-wrap`, `page-break-before` → `break-before`)
//!      report `Expected "<unfixed>" to be "<fixed>"` and provide an autofix.
//!    - For `page-break-before` and `page-break-after`, the autofix also
//!      rewrites `always` keyword tokens in the declaration value to `page`.
//!    - Properties without a direct replacement (e.g. `clip`, `ime-mode`,
//!      `-moz-box-pack`) report `Deprecated property "<property>"` without an
//!      autofix.
//! 2. **`-webkit-box-orient: vertical` exemption**: Allows `-webkit-box-orient`
//!    when its value is `vertical` (case-insensitively), since it is required
//!    alongside `display: -webkit-box` and `-webkit-line-clamp`.
//! 3. **Non-standard syntax exclusions (`isStandardSyntaxDeclaration`)**:
//!    Preprocessor variable declarations (`$var`, `@var`) and non-standard
//!    declarations are ignored.

use crate::{
    context::LintContext,
    diagnostic::Fix,
    utils::{
        OptionMatcher, ValueTokenKind, decl_value_span, ident_name, options_matches,
        parse_option_matchers,
    },
};
use oxc_css_parser::{Span, ast::Declaration};

/// Mapping of lowercase deprecated property names to their optional modern replacement (`DEPRECATED_PROPS_REMAP`).
const DEPRECATED_PROPS: &[(&str, Option<&str>)] = &[
    ("-khtml-box-align", Some("align-items")),
    ("-khtml-box-direction", None),
    ("-khtml-box-flex", Some("flex-grow")),
    ("-khtml-box-lines", None),
    ("-khtml-box-ordinal-group", Some("order")),
    ("-khtml-box-orient", None),
    ("-khtml-box-pack", None),
    ("-khtml-user-modify", None),
    ("-moz-box-align", Some("align-items")),
    ("-moz-box-direction", None),
    ("-moz-box-flex", Some("flex-grow")),
    ("-moz-box-lines", None),
    ("-moz-box-ordinal-group", Some("order")),
    ("-moz-box-orient", None),
    ("-moz-box-pack", None),
    ("-moz-user-modify", None),
    ("-ms-box-align", Some("align-items")),
    ("-ms-box-direction", None),
    ("-ms-box-flex", Some("flex-grow")),
    ("-ms-box-lines", None),
    ("-ms-box-ordinal-group", Some("order")),
    ("-ms-box-orient", None),
    ("-ms-box-pack", None),
    ("-webkit-box-align", Some("align-items")),
    ("-webkit-box-direction", None),
    ("-webkit-box-flex", Some("flex-grow")),
    ("-webkit-box-lines", None),
    ("-webkit-box-ordinal-group", Some("order")),
    ("-webkit-box-orient", None),
    ("-webkit-box-pack", None),
    ("-webkit-user-modify", None),
    ("grid-column-gap", Some("column-gap")),
    ("grid-gap", Some("gap")),
    ("grid-row-gap", Some("row-gap")),
    ("ime-mode", None),
    ("page-break-after", Some("break-after")),
    ("page-break-before", Some("break-before")),
    ("page-break-inside", Some("break-inside")),
    ("position-try-options", Some("position-try-fallbacks")),
    ("scroll-snap-coordinate", None),
    ("scroll-snap-destination", None),
    ("scroll-snap-margin-bottom", Some("scroll-margin-bottom")),
    ("scroll-snap-margin-left", Some("scroll-margin-left")),
    ("scroll-snap-margin-right", Some("scroll-margin-right")),
    ("scroll-snap-margin-top", Some("scroll-margin-top")),
    ("scroll-snap-margin", Some("scroll-margin")),
    ("scroll-snap-points-x", None),
    ("scroll-snap-points-y", None),
    ("scroll-snap-type-x", None),
    ("scroll-snap-type-y", None),
    ("word-wrap", Some("overflow-wrap")),
    ("clip", None),
];

crate::define_oxstyle_rule! {
    /// Report deprecated properties and replace those with a known equivalent.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/property-no-deprecated>
    ///
    /// ### What it does
    ///
    /// Enable with `true`. `ignoreProperties` accepts exact names or
    /// slash-delimited regexes. Properties without a mapped replacement, such
    /// as `clip`, are reported without a fix. `-webkit-box-orient: vertical`
    /// is exempt. The fix also changes `always` to `page` for `page-break-before`
    /// and `page-break-after`.
    ///
    /// ```css
    /// .grid { grid-gap: 1rem; } /* Fixes to gap */
    /// ```
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to avoid properties that browsers may remove at any time. Some already
    /// have, and a removed property
    /// [invalidates the whole declaration](https://developer.mozilla.org/en-US/docs/Web/CSS/Guides/Syntax/Error_handling#errors_within_css_declaration_blocks).
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// a { clip: rect(0, 0, 0, 0); }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// a { clip-path: rect(0 0 0 0); }
    /// ```
    "property-no-deprecated", correctness, fix = conditional;

    #[derive(Debug, Default, Clone)]
    pub struct PropertyNoDeprecated {
        /// Matcher patterns for `ignoreProperties`.
        ignore: Vec<OptionMatcher>,
    }
}

impl PropertyNoDeprecated {
    /// Creates a new rule instance from the optional secondary configuration object.
    #[must_use]
    pub fn new(secondary: Option<&serde_json::Map<String, serde_json::Value>>) -> Self {
        Self {
            ignore: parse_option_matchers(secondary, "ignoreProperties"),
        }
    }
}

/// Formats the diagnostic message when a deprecated property has a known replacement.
#[inline]
#[must_use]
pub fn expected_message(unfixed: &str, fixed: &str) -> String {
    format!("Expected \"{unfixed}\" to be \"{fixed}\"")
}

/// Formats the diagnostic message when a deprecated property has no replacement.
#[inline]
#[must_use]
pub fn rejected_message(property: &str) -> String {
    format!("Deprecated property \"{property}\"")
}

impl crate::rules::CssRule for PropertyNoDeprecated {
    fn from_configuration(
        _primary: Option<&serde_json::Value>,
        secondary: Option<&serde_json::Value>,
    ) -> Option<Self> {
        let secondary_map = secondary.and_then(serde_json::Value::as_object);
        Some(PropertyNoDeprecated::new(secondary_map))
    }
    fn run<'a>(
        &self,
        node: &crate::lint::semantic::AstNode<'a>,
        ctx: &mut crate::lint::context::LintContext<'a>,
    ) {
        let crate::lint::semantic::AstKind::Declaration(decl) = node.kind() else {
            return;
        };
        self.check_declaration(decl, ctx);
    }
}

crate::impl_rule_runner!(PropertyNoDeprecated, run = [Declaration]);

impl PropertyNoDeprecated {
    fn check_declaration<'a>(&self, decl: &'a Declaration<'a>, ctx: &mut LintContext<'a>) {
        let Some(prop) = ident_name(&decl.name) else {
            return;
        };

        if !ctx.is_standard_declaration(decl) || options_matches(&self.ignore, prop) {
            return;
        }

        let normalized = prop.to_ascii_lowercase();
        let Some(&(_, mapped)) = DEPRECATED_PROPS
            .iter()
            .find(|(name, _)| *name == normalized)
        else {
            return;
        };

        if normalized == "-webkit-box-orient"
            && let Some(value_span) = decl_value_span(ctx.source, decl)
            && is_single_ident_value(ctx.source, value_span, "vertical")
        {
            return;
        }

        let prop_span = decl.name.span();
        let Some(replacement) = mapped else {
            ctx.report(Self::NAME, prop_span, rejected_message(prop));
            return;
        };

        let mut remapped_spans = Vec::new();
        if (normalized == "page-break-before" || normalized == "page-break-after")
            && let Some(value_span) = decl_value_span(ctx.source, decl)
        {
            for token in crate::utils::value_tokens(ctx.source, value_span) {
                if token.kind == ValueTokenKind::Ident && token.raw.eq_ignore_ascii_case("always") {
                    remapped_spans.push(token.span);
                }
            }
        }

        let fix = if remapped_spans.is_empty() {
            Fix::single(prop_span, replacement)
        } else {
            let mut fixed_text = String::from(replacement);
            let mut cursor = prop_span.end as usize;
            for span in remapped_spans {
                fixed_text.push_str(&ctx.source[cursor..span.start as usize]);
                fixed_text.push_str("page");
                cursor = span.end as usize;
            }
            Fix::single(
                Span {
                    start: prop_span.start,
                    end: cursor as u32,
                },
                fixed_text,
            )
        };

        ctx.report_with_fix(
            Self::NAME,
            prop_span,
            expected_message(prop, replacement),
            fix,
        );
    }
}

/// Checks whether the comment-stripped declaration value consists of a single matching identifier.
fn is_single_ident_value(source: &str, value_span: Span, expected: &str) -> bool {
    let mut tokens = crate::utils::value_tokens(source, value_span);
    matches!(
        tokens.next(),
        Some(token) if token.kind == ValueTokenKind::Ident
            && token.raw.eq_ignore_ascii_case(expected)
    ) && tokens.next().is_none()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    #[test]
    fn default_config() {
        let pass = [
            "a { clip-path: rect(0 0 0 0); }",
            "display: -webkit-box;\n-webkit-box-orient: vertical;\n-webkit-line-clamp: 2;",
        ];

        let fail = [
            reject(
                "a { clip: rect(0, 0, 0, 0); }",
                None,
                rejected_message("clip"),
                (1, 5, 1, 9),
            ),
            reject(
                "a { /* comment */ clip: rect(0, 0, 0, 0); }",
                None,
                rejected_message("clip"),
                (1, 19, 1, 23),
            ),
            reject(
                "a { ime-mode: active; }",
                None,
                rejected_message("ime-mode"),
                (1, 5, 1, 13),
            ),
            reject(
                "a { page-break-before: always; }",
                Some("a { break-before: page; }"),
                expected_message("page-break-before", "break-before"),
                (1, 5, 1, 22),
            )
            .with_edit_info(0, (4, 29, "break-before: page")),
            reject(
                "a { page-break-before: always /* foo */; }",
                Some("a { break-before: page /* foo */; }"),
                expected_message("page-break-before", "break-before"),
                (1, 5, 1, 22),
            )
            .with_edit_info(0, (4, 29, "break-before: page")),
            reject_warnings(
                "a {\n\t-moz-box-flex: revert;\n\t-moz-box-pack: start;\n}",
                Some("a {\n\tflex-grow: revert;\n\t-moz-box-pack: start;\n}"),
                vec![
                    (
                        expected_message("-moz-box-flex", "flex-grow"),
                        (2, 2, 2, 15),
                    ),
                    (rejected_message("-moz-box-pack"), (3, 2, 3, 15)),
                ],
            )
            .with_edit_info(0, (5, 18, "flex-grow")),
        ];

        Tester::new("property-no-deprecated", json!([true]), pass, fail).test();
    }

    #[test]
    fn ignore_properties() {
        let pass = [
            "a { grid-column-gap: 1px; }",
            "a { grid-gap: 1px; }",
            "a { grid-row-gap: 1px; }",
            "a { word-wrap: break-word; }",
        ];

        let fail = [reject(
            "a { -webkit-user-modify: read-only; }",
            None,
            rejected_message("-webkit-user-modify"),
            (1, 5, 1, 24),
        )];

        Tester::new(
            "property-no-deprecated",
            json!([true, { "ignoreProperties": ["/^grid-/", "word-wrap"] }]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn case_insensitivity_and_additional_mappings() {
        let pass = [
            "a { -WEBKIT-BOX-ORIENT: VERTICAL; }",
            "a { -webkit-box-orient: vertical /* comment */; }",
            "a { $grid-gap: 10px; }",
        ];

        let fail = [
            reject(
                "a { PAGE-BREAK-AFTER: ALWAYS; }",
                Some("a { break-after: page; }"),
                expected_message("PAGE-BREAK-AFTER", "break-after"),
                (1, 5, 1, 21),
            )
            .with_edit_info(0, (4, 28, "break-after: page")),
            reject(
                "a { -webkit-box-orient: horizontal; }",
                None,
                rejected_message("-webkit-box-orient"),
                (1, 5, 1, 23),
            ),
            reject(
                "a { position-try-options: flip-block; }",
                Some("a { position-try-fallbacks: flip-block; }"),
                expected_message("position-try-options", "position-try-fallbacks"),
                (1, 5, 1, 25),
            ),
            reject(
                "a { scroll-snap-margin-top: 10px; }",
                Some("a { scroll-margin-top: 10px; }"),
                expected_message("scroll-snap-margin-top", "scroll-margin-top"),
                (1, 5, 1, 27),
            ),
        ];

        Tester::new("property-no-deprecated", json!(true), pass, fail).test();
    }
}
