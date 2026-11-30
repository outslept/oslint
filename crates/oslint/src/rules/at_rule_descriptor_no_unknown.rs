//! Disallows unknown descriptors for at-rules (`at-rule-descriptor-no-unknown`).
//!
//! # Checked Constructs
//!
//! 1. Standard-syntax declarations inside any enclosing at-rule that does not support
//!    general selector nesting (`NESTING_SUPPORTED_AT_KEYWORDS`) and has a defined
//!    descriptor set in `at_rule_descriptors` (such as `@font-face`, `@property`,
//!    `@counter-style`, `@page`, `@view-transition`, `@position-try`,
//!    `@font-palette-values`, `@color-profile`, and `@font-feature-values`).
//! 2. Inside `@page`, page-context properties (`PAGE_CONTEXT_PROPERTIES`) are permitted in
//!    addition to `@page` descriptors.
//! 3. Inside a `@page` margin at-rule (`PAGE_MARGIN_AT_KEYWORDS`), margin-context
//!    properties (`MARGIN_CONTEXT_PROPERTIES`) are permitted.
//! 4. Inside a `@font-feature-values` feature-value type at-rule
//!    (`FONT_FEATURE_VALUE_TYPES`, such as `@styleset` or `@swash`), arbitrary custom
//!    identifier names are permitted.
//! 5. Non-standard declarations (such as SCSS `$var` or Less `@var` declarations and
//!    interpolated `#{$prop}` names) are ignored via `isStandardSyntaxDeclaration`.

use oxc_css_parser::ast::Stylesheet;

use crate::{
    config::RuleSetting,
    context::LintContext,
    rules::Rule,
    utils::{
        FONT_FEATURE_VALUE_TYPES, MARGIN_CONTEXT_PROPERTIES, PAGE_CONTEXT_PROPERTIES,
        PAGE_MARGIN_AT_KEYWORDS, for_each_at_rule_descriptor_declaration, in_set,
        in_set_ignore_case,
    },
};

#[inline]
#[must_use]
fn unknown_at_rule_descriptor_diagnostic(at_rule: &str, descriptor: &str) -> String {
    format!("Unknown descriptor \"{descriptor}\" for at-rule \"@{at_rule}\"")
}

crate::define_stx_lint! {
    /// Disallows unknown descriptors for at-rules.
    ///
    /// Reports any standard-syntax declaration inside a descriptor-bearing at-rule whose
    /// property name is not a recognized descriptor (or valid page, margin, or font-feature
    /// context property) for that at-rule.
    "at-rule-descriptor-no-unknown", correctness, recommended = true,
    short_description = "Disallow unknown descriptors for at-rules.";

    #[derive(Debug, Default, Clone, Copy)]
    pub struct AtRuleDescriptorNoUnknown;
}

impl AtRuleDescriptorNoUnknown {
    /// Creates a new [`AtRuleDescriptorNoUnknown`] rule instance from the given
    /// [`RuleSetting`].
    #[must_use]
    pub const fn from_setting(_setting: &RuleSetting) -> Option<Self> {
        Some(Self)
    }
}

impl Rule for AtRuleDescriptorNoUnknown {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn check_stylesheet<'a>(&self, _ast: &'a Stylesheet<'a>, ctx: &mut LintContext<'a>) {
        for_each_at_rule_descriptor_declaration(ctx.source, |decl| {
            if is_page_context_property_in_page_at_rule(decl.at_rule_name, decl.prop) {
                return;
            }
            if let Some(parent_name) = decl.parent_at_rule
                && (is_margin_context_property_in_margin_at_rule(
                    decl.at_rule_name,
                    decl.prop,
                    parent_name,
                ) || is_font_feature_value_type(decl.at_rule_name, parent_name))
            {
                return;
            }
            if in_set_ignore_case(decl.descriptors, decl.prop) {
                return;
            }
            ctx.report(
                Self::NAME,
                decl.prop_span,
                unknown_at_rule_descriptor_diagnostic(decl.at_rule_name, decl.prop),
            );
        });
    }
}

/// Checks whether `prop` is a valid page context property inside `@page`.
#[inline]
#[must_use]
fn is_page_context_property_in_page_at_rule(at_rule_name: &str, prop: &str) -> bool {
    at_rule_name.eq_ignore_ascii_case("page") && in_set(PAGE_CONTEXT_PROPERTIES, prop)
}

/// Checks whether `prop` is a valid margin context property inside a page-margin
/// at-rule nested within `@page`.
#[inline]
#[must_use]
fn is_margin_context_property_in_margin_at_rule(
    at_rule_name: &str,
    prop: &str,
    parent_name: &str,
) -> bool {
    at_rule_name.eq_ignore_ascii_case("page")
        && in_set_ignore_case(PAGE_MARGIN_AT_KEYWORDS, parent_name)
        && in_set(MARGIN_CONTEXT_PROPERTIES, prop)
}

/// Checks whether `parent_name` is a font-feature-value type at-rule nested inside
/// `@font-feature-values`.
#[inline]
#[must_use]
fn is_font_feature_value_type(at_rule_name: &str, parent_name: &str) -> bool {
    at_rule_name.eq_ignore_ascii_case("font-feature-values")
        && in_set_ignore_case(FONT_FEATURE_VALUE_TYPES, parent_name)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{AtRuleDescriptorNoUnknown, unknown_at_rule_descriptor_diagnostic};
    use crate::tester::{Tester, reject, reject_warnings};

    fn rejected(at_rule: &str, descriptor: &str) -> String {
        unknown_at_rule_descriptor_diagnostic(
            at_rule.strip_prefix('@').unwrap_or(at_rule),
            descriptor,
        )
    }

    #[test]
    fn default_config() {
        let pass = &[
            "a { unknown: 0; }",
            "@counter-style foo { system: cyclic; symbols: url(bar.svg); suffix: \" \"; }",
            "@property --foo { syntax: \"<integer>\"; inherits: false; initial-value: 0; }",
            "@view-transition { navigation: auto; }",
            "@foo { bar: 0 }",
            "@media (width > 400px) { a { color: red; } }",
            "a { @media (width > 400px) { color: red; } }",
            "@page { size: landscape; }",
            "@page { color: red; }",
            "@page { @top-center { content: \"foo\"; } }",
            "@font-feature-values foo { @styleset { bar: 1; } }",
        ];

        let fail = &[
            reject(
                "@counter-style foo { bar: 0; }",
                None,
                rejected("@counter-style", "bar"),
                (1, 22, 1, 25),
            ),
            reject(
                "@property --foo { bar: 0; }",
                None,
                rejected("@property", "bar"),
                (1, 19, 1, 22),
            ),
            reject_warnings(
                "@property --foo { bar: 0; baz: 0; }",
                None,
                vec![
                    (rejected("@property", "bar"), (1, 19, 1, 22)),
                    (rejected("@property", "baz"), (1, 27, 1, 30)),
                ],
            ),
            reject(
                "@property --foo { system: cyclic; }",
                None,
                rejected("@property", "system"),
                (1, 19, 1, 25),
            ),
            reject(
                "@position-try --foo { @supports (bar: 0) { bar: 0 } }",
                None,
                rejected("@position-try", "bar"),
                (1, 44, 1, 47),
            ),
            reject(
                "@page { bar: 0; }",
                None,
                rejected("@page", "bar"),
                (1, 9, 1, 12),
            ),
            reject(
                "@page { margin-block: 2px 1px; }",
                None,
                rejected("@page", "margin-block"),
                (1, 9, 1, 21),
            ),
            reject(
                "@page { content: \"foo\"; }",
                None,
                rejected("@page", "content"),
                (1, 9, 1, 16),
            ),
            reject(
                "@page { @top-center { bar: 0; } }",
                None,
                rejected("@page", "bar"),
                (1, 23, 1, 26),
            ),
            reject_warnings(
                "@page { foo: 0; @top-center { bar: 0; } }",
                None,
                vec![
                    (rejected("@page", "foo"), (1, 9, 1, 12)),
                    (rejected("@page", "bar"), (1, 31, 1, 34)),
                ],
            ),
            reject(
                "@mixin --qux-baz(@contents) {\n\t@supports (overflow-anchor: auto) {\n\t\t@contents;\n\t}\n}\n\nbody {\n\t@apply --qux-baz {\n\t\t@font-face {\n\t\t  foo: normal;\n\t\t}\n\t}\n}",
                None,
                rejected("@font-face", "foo"),
                (10, 5, 10, 8),
            ),
        ];

        Tester::new(AtRuleDescriptorNoUnknown::NAME, json!(true), pass, fail).test();
    }

    #[test]
    #[ignore = "indirection via @mixin/@apply not supported"]
    fn with_indirection() {
        let fail = &[reject(
            "@mixin --qux-baz(@contents) {\n\t@supports (overflow-anchor: auto) {\n\t\t@font-face {\n\t\t\t@contents;\n\t\t}\n\t}\n}\n\nbody {\n\t@apply --qux-baz {\n\t\tfoo: normal;\n\t}\n}",
            None,
            rejected("@font-face", "foo"),
            (11, 3, 11, 6),
        )];

        Tester::new(AtRuleDescriptorNoUnknown::NAME, json!(true), [], fail).test();
    }

    #[test]
    fn edge_cases_and_preprocessors() {
        let pass = &[
            "@font-face { font-family: 'Inter'; src: url('inter.woff2'); font-display: swap; }",
            "@FONT-FACE { FONT-FAMILY: 'Inter'; }",
            "@font-palette-values --foo { font-family: 'Inter'; base-palette: 1; }",
            "@color-profile --swop5c { src: url('swop5c.icc'); rendering-intent: relative-colorimetric; }",
            "@keyframes fade { from { opacity: 0; } to { opacity: 1; } }",
        ];

        let fail = &[
            reject(
                "@FONT-FACE { foo: normal; }",
                None,
                rejected("@FONT-FACE", "foo"),
                (1, 14, 1, 17),
            ),
            reject(
                "@property --foo { bar /* comment */ : 0; }",
                None,
                rejected("@property", "bar"),
                (1, 19, 1, 22),
            ),
        ];

        Tester::new(AtRuleDescriptorNoUnknown::NAME, json!(true), pass, fail).test();

        Tester::new(
            AtRuleDescriptorNoUnknown::NAME,
            json!(true),
            [
                "@font-face {\n  $family: 'Inter';\n  // unknown: 0;\n  font-family: $family;\n}",
                "@font-face { #{$prop}: normal; }",
            ],
            &[reject(
                "@font-face {\n  // comment\n  foo: normal;\n}",
                None,
                rejected("@font-face", "foo"),
                (3, 3, 3, 6),
            )],
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }
}
