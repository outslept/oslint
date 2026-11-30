//! Specifies a list of disallowed properties (`property-disallowed-list`).
//!
//! # Checked Constructs
//!
//! 1. **Standard and custom CSS declarations**: Checks every declaration's
//!    property name (including custom properties `--*` and vendor-prefixed
//!    properties `-webkit-*`, `-moz-*`, etc.) against the configured disallowlist.
//! 2. **Non-standard syntax exclusions (`isStandardSyntaxProperty`)**:
//!    Preprocessor variables (`$scss`, `namespace.$scss`, `@less`),
//!    interpolated property names (`#{$prop}`), and Less property merges
//!    (`transform+:`, `transform+_:`) are ignored.

use crate::{
    context::LintContext,
    rules::Rule,
    utils::{
        OptionMatcher, ident_name, is_standard_syntax_property, options_matches,
        parse_primary_option_matchers,
    },
};
use oxc_css_parser::ast::Declaration;

crate::define_stx_lint! {
    /// Disallow configured property names.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/property-disallowed-list/>
    ///
    /// Set the primary option to a string or an array of strings. Entries are
    /// case-sensitive exact names or slash-delimited regexes. Custom and
    /// vendor-prefixed properties participate; nonstandard syntax is skipped.
    /// An empty list disallows nothing.
    ///
    /// With `["/^margin-/"]`, `margin-top` is reported here:
    ///
    /// ```css
    /// a { margin-top: 0; }
    /// ```
    "property-disallowed-list", restriction;
    #[derive(Debug, Default, Clone)]
    pub struct PropertyDisallowedList {
        /// Matcher patterns for disallowed property names.
        disallowed: Vec<OptionMatcher>,
    }
}

impl PropertyDisallowedList {
    /// Creates a new rule instance from the primary option configuration.
    #[must_use]
    pub fn from_config(primary: &serde_json::Value) -> Self {
        Self {
            disallowed: parse_primary_option_matchers(primary),
        }
    }
}

/// Formats the diagnostic message for a disallowed property name.
#[inline]
#[must_use]
pub fn rejected_message(property: &str) -> String {
    format!("Disallowed property \"{property}\"")
}

impl Rule for PropertyDisallowedList {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn check_declaration<'a>(&self, decl: &'a Declaration<'a>, ctx: &mut LintContext<'a>) {
        let Some(prop) = ident_name(&decl.name) else {
            return;
        };
        if !is_standard_syntax_property(prop) || prop.contains(".$") {
            return;
        }
        let name_span = decl.name.span();
        let after_name = ctx.source[name_span.end as usize..decl.span.end as usize].trim_start();
        if after_name.starts_with('+') {
            return;
        }
        if !options_matches(&self.disallowed, prop) {
            return;
        }
        ctx.report(self.name(), name_span, rejected_message(prop));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{Tester, reject};
    use serde_json::json;

    #[test]
    fn empty_config() {
        let pass = ["a { color: red; }", "a { --foo: red; }"];
        Tester::new("property-disallowed-list", json!(""), pass, []).test();
        Tester::new("property-disallowed-list", json!([""]), pass, []).test();
        Tester::new("property-disallowed-list", json!([]), pass, []).test();
    }

    #[test]
    fn stylelint_mixed_list() {
        let pass = [
            "a { color: red; }",
            "a { background: red; }",
            "a { top: 0; color: red; }",
            "a { $scss: 0; }",
            "a { @less: 0; }",
            "a { --bar: 0; }",
        ];
        let fail = [
            reject(
                "a { transform: scale(1); }",
                None,
                rejected_message("transform"),
                (1, 5, 1, 14),
            ),
            reject(
                "a { color: red; background-size: cover; }",
                None,
                rejected_message("background-size"),
                (1, 17, 1, 32),
            ),
            reject(
                "a { color: red; -webkit-transform: scale(1); }",
                None,
                rejected_message("-webkit-transform"),
                (1, 17, 1, 34),
            ),
            reject(
                "a { --foo: 0; }",
                None,
                rejected_message("--foo"),
                (1, 5, 1, 10),
            ),
        ];
        Tester::new(
            "property-disallowed-list",
            json!(["/^(-webkit-)?transform$/", "background-size", "--foo"]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn stylelint_regex_patterns() {
        Tester::new(
            "property-disallowed-list",
            json!("/color/"),
            ["a { $scss: 0; }", "a { @less: 0; }", "a { --foo: 0; }"],
            [
                reject(
                    "a { color: red; }",
                    None,
                    rejected_message("color"),
                    (1, 5, 1, 10),
                ),
                reject(
                    "a { background-color: red; }",
                    None,
                    rejected_message("background-color"),
                    (1, 5, 1, 21),
                ),
                reject(
                    "a { --color: red; }",
                    None,
                    rejected_message("--color"),
                    (1, 5, 1, 12),
                ),
            ],
        )
        .test();

        Tester::new(
            "property-disallowed-list",
            json!("/^background/"),
            [
                "a { color: red; }",
                "a { no-background: sure; }",
                "a { $scss: 0; }",
                "a { @less: 0; }",
                "a { --background: red; }",
            ],
            [
                reject(
                    "a { background: red; }",
                    None,
                    rejected_message("background"),
                    (1, 5, 1, 15),
                ),
                reject(
                    "a { background-size: cover; }",
                    None,
                    rejected_message("background-size"),
                    (1, 5, 1, 20),
                ),
                reject(
                    "a { background-image: none; }",
                    None,
                    rejected_message("background-image"),
                    (1, 5, 1, 21),
                ),
            ],
        )
        .test();

        Tester::new(
            "property-disallowed-list",
            json!("/^background/"),
            ["a { color: red; }"],
            [reject(
                "a { background-size: cover; }",
                None,
                rejected_message("background-size"),
                (1, 5, 1, 20),
            )],
        )
        .test();

        Tester::new(
            "property-disallowed-list",
            json!(["/color/"]),
            [
                "a { $color: red; }",
                "a { @color: red; }",
                "a { --margin: 0; }",
            ],
            [reject(
                "a { --color: red; }",
                None,
                rejected_message("--color"),
                (1, 5, 1, 12),
            )],
        )
        .test();
    }

    #[test]
    fn stylelint_vendor_prefixes() {
        Tester::new(
            "property-disallowed-list",
            json!(["-webkit-text-stroke"]),
            ["a { text-stroke: 2px red; }"],
            [reject(
                "a { -webkit-text-stroke: 2px red; }",
                None,
                rejected_message("-webkit-text-stroke"),
                (1, 5, 1, 24),
            )],
        )
        .test();

        Tester::new(
            "property-disallowed-list",
            json!(["/^(-webkit-)?text-stroke$/"]),
            [],
            [
                reject(
                    "a { -webkit-text-stroke: 2px red; }",
                    None,
                    rejected_message("-webkit-text-stroke"),
                    (1, 5, 1, 24),
                ),
                reject(
                    "a { text-stroke: 2px red; }",
                    None,
                    rejected_message("text-stroke"),
                    (1, 5, 1, 16),
                ),
            ],
        )
        .test();
    }

    #[test]
    fn non_standard_preprocessor_properties_and_case_flags() {
        Tester::new(
            "property-disallowed-list",
            json!(["/^transform$/i"]),
            ["a { color: red; }", "a { #{$prop}: scale(2); }"],
            [
                reject(
                    "a { transform: scale(2); }",
                    None,
                    rejected_message("transform"),
                    (1, 5, 1, 14),
                ),
                reject(
                    "a { TRANSFORM: scale(2); }",
                    None,
                    rejected_message("TRANSFORM"),
                    (1, 5, 1, 14),
                ),
            ],
        )
        .with_custom_syntax("postcss-scss")
        .test();

        Tester::new(
            "property-disallowed-list",
            json!(["/^transform$/i"]),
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
