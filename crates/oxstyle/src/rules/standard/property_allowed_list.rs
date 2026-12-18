//! Specifies a list of allowed properties (`property-allowed-list`).
//!
//! # Checked Constructs
//!
//! 1. **Standard and custom CSS declarations**: Checks every declaration's
//!    property name (including custom properties `--*` and vendor-prefixed
//!    properties `-webkit-*`, `-moz-*`, etc.) against the configured allowlist.
//! 2. **Non-standard syntax exclusions (`isStandardSyntaxProperty`)**:
//!    Preprocessor variables (`$scss`, `namespace.$scss`, `@less`),
//!    interpolated property names (`#{$prop}`), and Less property merges
//!    (`transform+:`, `transform+_:`) are ignored.

use crate::{
    context::LintContext,
    utils::{
        OptionMatcher, options_matches, parse_primary_option_matchers,
        standard_declaration_property,
    },
};
use oxc_css_parser::ast::Declaration;

crate::define_oxstyle_rule! {
    /// Allow only configured property names.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/property-allowed-list>
    ///
    /// ### What it does
    ///
    /// Set the primary option to a string or an array of strings. Entries are
    /// case-sensitive exact names or slash-delimited regexes. Custom and
    /// vendor-prefixed properties participate; nonstandard syntax is skipped.
    /// An empty list allows none of the names this rule checks.
    ///
    /// With `["color"]`, `margin` is reported here:
    ///
    /// ```css
    /// a { color: red; margin: 0; }
    /// ```
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to enforce a subset of properties as a convention. For example, via
    /// `overrides`, allow only `/^--/` in a tokens file; `/^(margin|padding|font)/` in a reset.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// a { color: red; }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// a { display: block; }
    /// ```
    "property-allowed-list", restriction;

    #[derive(Debug, Default, Clone)]
    pub struct PropertyAllowedList {
        /// Matcher patterns for allowed property names.
        allowed: Vec<OptionMatcher>,
    }
}

impl PropertyAllowedList {
    /// Creates a new rule instance from the primary option configuration.
    #[must_use]
    pub fn from_config(primary: &serde_json::Value) -> Self {
        Self {
            allowed: parse_primary_option_matchers(primary),
        }
    }
}

/// Formats the diagnostic message for a disallowed property name.
#[inline]
#[must_use]
pub fn rejected_message(property: &str) -> String {
    format!("Disallowed property \"{property}\"")
}

impl crate::rules::CssRule for PropertyAllowedList {
    fn from_configuration(
        primary: Option<&serde_json::Value>,
        _secondary: Option<&serde_json::Value>,
    ) -> Option<Self> {
        let primary = primary?;
        Some(PropertyAllowedList::from_config(primary))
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

crate::impl_rule_runner!(PropertyAllowedList, run = [Declaration]);

impl PropertyAllowedList {
    fn check_declaration<'a>(&self, decl: &'a Declaration<'a>, ctx: &mut LintContext<'a>) {
        let Some((prop, name_span)) = standard_declaration_property(ctx.source, decl) else {
            return;
        };
        if !options_matches(&self.allowed, prop) {
            ctx.report(Self::NAME, name_span, rejected_message(prop));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{Tester, reject};
    use serde_json::json;

    #[test]
    fn empty_config() {
        let fail = [
            reject(
                "a { color: red; }",
                None,
                rejected_message("color"),
                (1, 5, 1, 10),
            ),
            reject(
                "a { --foo: red; }",
                None,
                rejected_message("--foo"),
                (1, 5, 1, 10),
            ),
        ];
        Tester::new("property-allowed-list", json!([" "][..0]), [], fail.clone()).test();
        Tester::new("property-allowed-list", json!([""]), [], fail.clone()).test();
        Tester::new("property-allowed-list", json!(""), [], fail.clone()).test();
        Tester::new("property-allowed-list", json!([]), [], fail).test();
    }

    #[test]
    fn stylelint_mixed_list() {
        let pass = [
            "a { background-size: cover; }",
            "a { transform: scale(1); }",
            "a { --foo: red; }",
            "a { -webkit-transform: scale(1); }",
            "a { transform: scale(1); background-size: cover; }",
            "a { transform: scale(1); -webkit-transform: scale(1); background-size: cover; }",
            "a { $scss: 0; }",
            "a { @less: 0; }",
        ];
        let fail = [
            reject(
                "a { background: red; }",
                None,
                rejected_message("background"),
                (1, 5, 1, 15),
            ),
            reject(
                "a { color: red; }",
                None,
                rejected_message("color"),
                (1, 5, 1, 10),
            ),
            reject(
                "a { overflow: hidden; background-size: cover; }",
                None,
                rejected_message("overflow"),
                (1, 5, 1, 13),
            ),
            reject(
                "a { color: orange; -webkit-transform: scale(1); }",
                None,
                rejected_message("color"),
                (1, 5, 1, 10),
            ),
            reject(
                "a { --bar: 0; }",
                None,
                rejected_message("--bar"),
                (1, 5, 1, 10),
            ),
        ];
        Tester::new(
            "property-allowed-list",
            json!(["/^(-webkit-)?transform$/", "background-size", "--foo"]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn stylelint_regex_patterns() {
        Tester::new(
            "property-allowed-list",
            json!("/color/"),
            [
                "a { $color: red; }",
                "a { @color: red; }",
                "a { --color: red; }",
                "a { --some-color: red; }",
                "a { --color-of-mine: 0; }",
                "a { --some-color-of-mine: 0; }",
            ],
            [reject(
                "a { --foo: 0; }",
                None,
                rejected_message("--foo"),
                (1, 5, 1, 10),
            )],
        )
        .test();

        Tester::new(
            "property-allowed-list",
            json!("/^background/"),
            [
                "a { background: red; }",
                "a { background-color: red; }",
                "a { background-image: none; }",
                "a { $scss: 0; }",
                "a { @less: 0; }",
            ],
            [
                reject(
                    "a { color: red; }",
                    None,
                    rejected_message("color"),
                    (1, 5, 1, 10),
                ),
                reject(
                    "a { --background: 0; }",
                    None,
                    rejected_message("--background"),
                    (1, 5, 1, 17),
                ),
            ],
        )
        .test();

        Tester::new(
            "property-allowed-list",
            json!("/color$/"),
            [
                "a { $color: red; }",
                "a { @color: red; }",
                "a { --color: red; }",
            ],
            [
                reject(
                    "a { --foo: 0; }",
                    None,
                    rejected_message("--foo"),
                    (1, 5, 1, 10),
                ),
                reject(
                    "a { --color-of-mine: 0; }",
                    None,
                    rejected_message("--color-of-mine"),
                    (1, 5, 1, 20),
                ),
            ],
        )
        .test();

        Tester::new(
            "property-allowed-list",
            json!(["/color/"]),
            [
                "a { $color: red; }",
                "a { @color: red; }",
                "a { --color: red; }",
            ],
            [],
        )
        .test();
    }

    #[test]
    fn stylelint_vendor_prefixes() {
        Tester::new(
            "property-allowed-list",
            json!(["-webkit-text-stroke"]),
            ["a { -webkit-text-stroke: 2px red; }"],
            [reject(
                "a { text-stroke: 2px red; }",
                None,
                rejected_message("text-stroke"),
                (1, 5, 1, 16),
            )],
        )
        .test();

        Tester::new(
            "property-allowed-list",
            json!(["/^(-webkit-)?text-stroke$/"]),
            [
                "a { -webkit-text-stroke: 2px red; }",
                "a { text-stroke: 2px red; }",
            ],
            [],
        )
        .test();
    }

    #[test]
    fn non_standard_preprocessor_properties_and_case_flags() {
        Tester::new(
            "property-allowed-list",
            json!(["/^color$/i"]),
            [
                "a { color: red; }",
                "a { COLOR: red; }",
                "a { #{$prop}: red; }",
            ],
            [reject(
                "a { margin: 0; }",
                None,
                rejected_message("margin"),
                (1, 5, 1, 11),
            )],
        )
        .with_custom_syntax("postcss-scss")
        .test();

        Tester::new(
            "property-allowed-list",
            json!(["/^color$/i"]),
            [
                "a { transform+: scale(2); }",
                "a { transform+_: scale(2); }",
            ],
            [],
        )
        .with_custom_syntax("postcss-less")
        .test();
    }
}
