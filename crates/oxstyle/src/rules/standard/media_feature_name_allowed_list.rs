//! Specifies a list of allowed media feature names (`media-feature-name-allowed-list`).

use oxc_css_parser::ast::AtRule;

use crate::{
    context::LintContext,
    utils::{
        OptionMatcher, for_each_at_rule_media_feature_name, options_matches,
        parse_primary_option_matchers,
    },
};

crate::define_oxstyle_rule! {
    /// Allow only configured media feature names in `@media` queries.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/media-feature-name-allowed-list>
    ///
    /// ### What it does
    ///
    /// Supply a string or array of strings as the primary option. Entries are
    /// case-sensitive literal names or `/regex/` patterns. Names are checked
    /// as written, including `min-`, `max-`, and vendor prefixes. Custom media
    /// names beginning with `--` are skipped. No rule-specific secondary options.
    ///
    /// With `["max-width"]`, `@media (max-width: 50em) {}` passes and
    /// `@media (min-width: 50em) {}` is reported.
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to enforce a subset of media features as a convention. For example, allow
    /// only `width`, `prefers-reduced-motion` and `prefers-color-scheme` if those are the only
    /// features you test.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// @media (min-width: 50em) {}
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// @media (max-width: 50em) {}
    /// ```
    "media-feature-name-allowed-list", restriction;

    #[derive(Debug, Default, Clone)]
    pub struct MediaFeatureNameAllowedList {
        /// Configured matchers for allowed media feature names.
        allowed: Vec<OptionMatcher>,
    }
}

impl MediaFeatureNameAllowedList {
    /// Creates a new rule instance from the primary configuration option.
    #[must_use]
    pub fn from_config(primary: &serde_json::Value) -> Self {
        Self {
            allowed: parse_primary_option_matchers(primary),
        }
    }
}

/// Formats the diagnostic message for a disallowed media feature name.
#[inline]
#[must_use]
pub fn rejected_message(name: &str) -> String {
    format!("Disallowed media feature name \"{name}\"")
}

impl crate::rules::CssRule for MediaFeatureNameAllowedList {
    fn from_configuration(
        primary: Option<&serde_json::Value>,
        _secondary: Option<&serde_json::Value>,
    ) -> Option<Self> {
        let primary = primary?;
        Some(MediaFeatureNameAllowedList::from_config(primary))
    }

    fn run<'a>(
        &self,
        node: &crate::lint::semantic::AstNode<'a>,
        ctx: &mut crate::lint::context::LintContext<'a>,
    ) {
        let crate::lint::semantic::AstKind::AtRule(at_rule) = node.kind() else {
            return;
        };
        self.check_at_rule(at_rule, ctx);
    }
}

crate::impl_rule_runner!(MediaFeatureNameAllowedList, run = [AtRule]);

impl MediaFeatureNameAllowedList {
    fn check_at_rule<'a>(&self, at_rule: &'a AtRule<'a>, ctx: &mut LintContext<'a>) {
        for_each_at_rule_media_feature_name(ctx.source, at_rule, |name, span| {
            if !options_matches(&self.allowed, name) {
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
            "@media (max-width: 50em) { }",
            "@media (--wide-viewport) { }",
            "@media (/* min-width: 50em */ max-width: 50em) { }",
            "@media (max-width <= 50em) { }",
            "@media (400px < my-width < 1000px) { }",
            "@media (my-width: 50em) { }",
            "@media (my-max-width: 50em) { }",
            "@media print and (max-width: 50em) { }",
            "@media (color) { }",
            "@media only screen and(min-width: 640px) { }",
        ];
        let fail = vec![
            reject(
                "@media (MaX-wIdTh: 50em) { }",
                None,
                rejected_message("MaX-wIdTh"),
                (1, 9, 1, 18),
            ),
            reject(
                "@media (min-width: 50em) { }",
                None,
                rejected_message("min-width"),
                (1, 9, 1, 18),
            ),
            reject(
                "@media screen and (/* a comment */min-width: 50em) { }",
                None,
                rejected_message("min-width"),
                (1, 35, 1, 44),
            ),
            reject(
                "@media screen and /* a comment */(min-width: 50em) { }",
                None,
                rejected_message("min-width"),
                (1, 35, 1, 44),
            ),
            reject(
                "@media (-webkit-min-device-pixel-ratio: 2) { }",
                None,
                rejected_message("-webkit-min-device-pixel-ratio"),
                (1, 9, 1, 39),
            ),
            reject(
                "@media handheld and (max-width: 20em), screen and (min-width: 20em) { }",
                None,
                rejected_message("min-width"),
                (1, 52, 1, 61),
            ),
            reject(
                "@media (monochrome) { }",
                None,
                rejected_message("monochrome"),
                (1, 9, 1, 19),
            ),
            reject(
                "@media (width: 50em) { }",
                None,
                rejected_message("width"),
                (1, 9, 1, 14),
            ),
            reject(
                "@media (50em < width) { }",
                None,
                rejected_message("width"),
                (1, 16, 1, 21),
            ),
            reject(
                "@media (10em < width <= 50em) { }",
                None,
                rejected_message("width"),
                (1, 16, 1, 21),
            ),
            reject(
                "@media (max-width <= 50em) and (10em < min-width < 50em) { }",
                None,
                rejected_message("min-width"),
                (1, 40, 1, 49),
            ),
        ];
        Tester::new(
            "media-feature-name-allowed-list",
            json!(["max-width", "/^my-/", "color"]),
            &pass,
            &fail,
        )
        .test();
    }

    #[test]
    fn regex_config() {
        let pass = vec![
            "@media (my-width: 50em) { }",
            "@media (my-max-width: 50em) { }",
            "@media (my-width >= 50em) { }",
            "@media (10em < my-max-width <= 50em) { }",
        ];
        let fail = vec![reject(
            "@media (MaX-wIdTh: 50em) { }",
            None,
            rejected_message("MaX-wIdTh"),
            (1, 9, 1, 18),
        )];
        Tester::new(
            "media-feature-name-allowed-list",
            json!("/^my-/"),
            &pass,
            &fail,
        )
        .test();
    }

    #[test]
    fn less_syntax() {
        let pass = vec![
            "@media @feature-name and (orientation: landscape) { }",
            "@media @feature-name { }",
        ];
        Tester::new(
            "media-feature-name-allowed-list",
            json!(["max-width", "orientation"]),
            &pass,
            &[],
        )
        .with_custom_syntax("postcss-less")
        .test();
    }

    #[test]
    fn scss_syntax() {
        let pass = vec![
            "@media not all and ($feature-name) { }",
            "@media not all and ($FEATURE-NAME) { }",
            "@media not all and (#{feature-name}) { }",
            "@media not all and (#{FEATURE-NAME}) { }",
            "@media ($feature-name: $value) { }",
            "@media ($FEATURE-NAME: $value) { }",
            "@media (#{$feature-name}: $value) { }",
            "@media (#{$FEATURE-NAME}: $value) { }",
            "@media ('min-' + $width: $value) { }",
            "@media ('MIN-' + $WIDTH: $value) { }",
            "@media ($value + 'width': $value) { }",
            "@media ($VALUE + 'WIDTH': $value) { }",
            "@media (#{$width}: $value) { }",
            "@media (#{$WIDTH}: $value) { }",
            "@media #{$feature-name} { }",
        ];
        Tester::new(
            "media-feature-name-allowed-list",
            json!(["max-width"]),
            &pass,
            &[],
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }

    #[test]
    fn edge_cases() {
        let pass = vec![
            // Non-@media at-rules are ignored.
            "@supports (display: grid) { }",
            "@container (min-width: 50em) { }",
            // Nested parentheses with allowed features.
            "@media ((max-width: 100em) and (max-width: 50em)) { }",
        ];
        let fail = vec![
            // Uppercase `@MEDIA`.
            reject(
                "@MEDIA (min-width: 50em) { }",
                None,
                rejected_message("min-width"),
                (1, 9, 1, 18),
            ),
            // Nested parentheses with a disallowed feature.
            reject(
                "@media ((min-width: 50em) and (max-width: 100em)) { }",
                None,
                rejected_message("min-width"),
                (1, 10, 1, 19),
            ),
            // Multiple disallowed features in a single `@media` prelude.
            reject_warnings(
                "@media (min-width: 10em) and (height: 20em) { }",
                None,
                vec![
                    (rejected_message("min-width"), (1, 9, 1, 18)),
                    (rejected_message("height"), (1, 31, 1, 37)),
                ],
            ),
        ];
        Tester::new(
            "media-feature-name-allowed-list",
            json!("max-width"),
            &pass,
            &fail,
        )
        .test();

        // Case-insensitive regex flag `/i`.
        Tester::new(
            "media-feature-name-allowed-list",
            json!("/^max-width$/i"),
            ["@media (MaX-wIdTh: 50em) { }"],
            &[reject(
                "@media (min-width: 50em) { }",
                None,
                rejected_message("min-width"),
                (1, 9, 1, 18),
            )],
        )
        .test();
    }
}
