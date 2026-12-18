//! Specifies a list of disallowed CSS functions (`function-disallowed-list`).

use oxc_css_parser::ast::Declaration;

use crate::{
    context::LintContext,
    utils::{
        OptionMatcher, for_each_declaration_function, options_matches,
        parse_primary_option_matchers,
    },
};

crate::define_oxstyle_rule! {
    /// Disallows specified function calls in declaration values.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/function-disallowed-list>
    ///
    /// ### What it does
    ///
    /// The primary option accepts a function name, a `/regex/`, or an array
    /// of either. Literal names are case-sensitive; omit the parentheses.
    ///
    /// With `"scale"`:
    ///
    /// ```css
    /// a { transform: rotate(7deg); } /* passes */
    /// a { transform: scale(1); } /* reported */
    /// ```
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to enforce a convention. For example, disallow `rgb` and `hsl` in favor of
    /// `oklch`, so that all colors use one color space.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// a { transform: scale(1); }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// a { background: red; }
    /// ```
    "function-disallowed-list", restriction,
    short_description = "Specify a list of disallowed functions";

    #[derive(Debug, Default, Clone)]
    pub struct FunctionDisallowedList {
        /// Disallowed function name matchers configured via the primary option.
        disallowed: Vec<OptionMatcher>,
    }
}

impl FunctionDisallowedList {
    /// Constructs the rule from the primary configuration value.
    #[must_use]
    pub fn from_config(primary: &serde_json::Value) -> Self {
        Self {
            disallowed: parse_primary_option_matchers(primary),
        }
    }
}

/// Formats the diagnostic message reported when a disallowed function is used.
#[inline]
#[must_use]
pub fn rejected_message(name: &str) -> String {
    format!("Disallowed function \"{name}\"")
}

impl crate::rules::CssRule for FunctionDisallowedList {
    fn from_configuration(
        primary: Option<&serde_json::Value>,
        _secondary: Option<&serde_json::Value>,
    ) -> Option<Self> {
        let primary = primary?;
        Some(FunctionDisallowedList::from_config(primary))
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

crate::impl_rule_runner!(FunctionDisallowedList, run = [Declaration]);

impl FunctionDisallowedList {
    fn check_declaration<'a>(&self, decl: &'a Declaration<'a>, ctx: &mut LintContext<'a>) {
        for_each_declaration_function(ctx.source, decl, |name, span| {
            if options_matches(&self.disallowed, name) {
                ctx.report(Self::NAME, span, rejected_message(name));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    #[test]
    fn default_config() {
        let pass = vec![
            "a { color: pink; }",
            "a { transform: SCALE(1); }",
            "a { transform: sCaLe(1); }",
            "a { transform: rotate(7deg) }",
            "a { transform: rOtAtE(7deg) }",
            "a { transform: ROTATE(7deg) }",
            "a { background: -webkit-radial-gradient(red, green, blue); }",
            "a { color: color(rgb(0, 0, 0) lightness(50%)); }",
            "@media (max-width: 10px) { a { color: color(rgb(0, 0, 0) lightness(50%)); } }",
            "$scale: (value, value2)",
        ];
        let fail = vec![
            reject(
                "a { transform: scale(1); }",
                None,
                rejected_message("scale"),
                (1, 16, 1, 21),
            ),
            reject(
                "a { transform : scale(1); }",
                None,
                rejected_message("scale"),
                (1, 17, 1, 22),
            ),
            reject(
                "a\n{ transform: scale(1); }",
                None,
                rejected_message("scale"),
                (2, 14, 2, 19),
            ),
            reject(
                "a { transform:    scale(1); }",
                None,
                rejected_message("scale"),
                (1, 19, 1, 24),
            ),
            reject(
                "  a { transform: scale(1); }",
                None,
                rejected_message("scale"),
                (1, 18, 1, 23),
            ),
            reject(
                "a { color: rgba(0, 0, 0, 0) }",
                None,
                rejected_message("rgba"),
                (1, 12, 1, 16),
            ),
            reject(
                "a { color: color(rgba(0, 0, 0, 0) lightness(50%)); }",
                None,
                rejected_message("rgba"),
                (1, 18, 1, 22),
            ),
            reject(
                "a { background: red, -moz-linear-gradient(45deg, blue, red); }",
                None,
                rejected_message("-moz-linear-gradient"),
                (1, 22, 1, 42),
            ),
            reject(
                "@media (max-width: 10px) { a { color: color(rgba(0, 0, 0) lightness(50%)); } }",
                None,
                rejected_message("rgba"),
                (1, 45, 1, 49),
            ),
        ];

        Tester::new(
            "function-disallowed-list",
            json!(["rgba", "scale", "/^(-moz-)?linear-gradient$/"]),
            &pass,
            &fail,
        )
        .test();
    }

    #[test]
    fn regex_config() {
        let pass = vec!["a { color: hsl(208, 100%, 97%); }"];
        let fail = vec![
            reject(
                "a { color: rgb(0, 0, 0); }",
                None,
                rejected_message("rgb"),
                (1, 12, 1, 15),
            ),
            reject(
                "a { color: rgba(0, 0, 0); }",
                None,
                rejected_message("rgba"),
                (1, 12, 1, 16),
            ),
        ];

        Tester::new("function-disallowed-list", json!("/rgb/"), &pass, &fail).test();
        Tester::new("function-disallowed-list", json!(["/rgb/"]), &pass, &fail).test();
    }

    #[test]
    fn case_sensitive_and_flags() {
        let pass = vec![
            "a { transform: stewX(10deg); }",
            "a { transform: translateY(5px); }",
            "a { transform: scaleX(1); }",
            "a { transform: matrix3d(a1); }",
        ];
        let fail = vec![
            reject(
                "a { transform: skewx(10deg); }",
                None,
                rejected_message("skewx"),
                (1, 16, 1, 21),
            ),
            reject(
                "a { transform: translateX(5px); }",
                None,
                rejected_message("translateX"),
                (1, 16, 1, 26),
            ),
            reject(
                "a { transform: SCALEX(1); }",
                None,
                rejected_message("SCALEX"),
                (1, 16, 1, 22),
            ),
            reject(
                "a { transform: rotatex(60deg); }",
                None,
                rejected_message("rotatex"),
                (1, 16, 1, 23),
            ),
            reject(
                "a { transform: rotateX(60deg); }",
                None,
                rejected_message("rotateX"),
                (1, 16, 1, 23),
            ),
            reject(
                "a { transform: ROTATEX(60deg); }",
                None,
                rejected_message("ROTATEX"),
                (1, 16, 1, 23),
            ),
            reject(
                "a { transform: MATRIX3d(a1); }",
                None,
                rejected_message("MATRIX3d"),
                (1, 16, 1, 24),
            ),
        ];

        Tester::new(
            "function-disallowed-list",
            json!(["skewx", "translateX", "SCALEX", "/rotate/i", "/MATRIX/"]),
            &pass,
            &fail,
        )
        .test();
    }

    #[test]
    fn extra_edge_cases() {
        // Non-array single string primary option & ignored strings/comments/interpolations
        let pass = vec![
            "a { transform: translate(1px); }",
            "a { content: \"scale(1)\"; /* scale(2) */ transform: translate(1px); }",
            "a { transform: #{scale}(1); }",
            "a { transform: ${scale}(1); }",
        ];
        let fail = vec![
            reject(
                "a { transform: scale(1) !important; }",
                None,
                rejected_message("scale"),
                (1, 16, 1, 21),
            ),
            reject(
                "a { content: \"🎨\"; transform: scale(1); }",
                None,
                rejected_message("scale"),
                (1, 30, 1, 35),
            ),
            reject_warnings(
                "a { transform: scale(1) scale(2); }",
                None,
                vec![
                    (rejected_message("scale"), (1, 16, 1, 21)),
                    (rejected_message("scale"), (1, 25, 1, 30)),
                ],
            ),
            reject_warnings(
                "a { width: calc(min(10px, max(20px, 30px))); }",
                None,
                vec![
                    (rejected_message("calc"), (1, 12, 1, 16)),
                    (rejected_message("min"), (1, 17, 1, 20)),
                    (rejected_message("max"), (1, 27, 1, 30)),
                ],
            ),
        ];

        Tester::new(
            "function-disallowed-list",
            json!(["scale", "calc", "min", "max"]),
            &pass,
            &fail,
        )
        .with_custom_syntax("postcss-scss")
        .test();

        // Broad regex still ignores non-standard interpolated function names (`isStandardSyntaxFunction`)
        let interp_pass = vec!["a { transform: #{$fn}(1); }", "a { transform: ${fn}(1); }"];
        let interp_fail = vec![reject(
            "a { transform: scale(1); }",
            None,
            rejected_message("scale"),
            (1, 16, 1, 21),
        )];
        Tester::new(
            "function-disallowed-list",
            json!("/.+/"),
            &interp_pass,
            &interp_fail,
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }
}
