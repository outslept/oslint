//! Specifies a list of disallowed media feature names (`media-feature-name-disallowed-list`).

use oxc_css_parser::ast::AtRule;

use crate::{
    context::LintContext,
    utils::{
        OptionMatcher, for_each_at_rule_media_feature_name, options_matches,
        parse_primary_option_matchers,
    },
};

crate::define_oxstyle_rule! {
    /// Disallow configured media feature names in `@media` queries.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/media-feature-name-disallowed-list>
    ///
    /// ### What it does
    ///
    /// Supply a string or array of strings as the primary option. Entries are
    /// case-sensitive literal names or `/regex/` patterns. Names are checked
    /// as written, including `min-`, `max-`, and vendor prefixes. Custom media
    /// names beginning with `--` are skipped. No rule-specific secondary options.
    ///
    /// With `["max-width"]`, `@media (max-width: 50em) {}` is reported and
    /// `@media (min-width: 50em) {}` passes.
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to enforce a convention. For example, disallow `max-width`, so that
    /// queries stay mobile-first; `/device-/`, as those features
    /// [measure the device rather than the viewport](https://developer.mozilla.org/en-US/docs/Web/CSS/Reference/At-rules/@media/device-width).
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// @media (max-width: 50em) {}
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// @media (min-width: 50em) {}
    /// ```
    "media-feature-name-disallowed-list", restriction;

    #[derive(Debug, Default, Clone)]
    pub struct MediaFeatureNameDisallowedList {
        /// Configured matchers for disallowed media feature names.
        disallowed: Vec<OptionMatcher>,
    }
}

impl MediaFeatureNameDisallowedList {
    /// Creates a new rule instance from the primary configuration option.
    #[must_use]
    pub fn from_config(primary: &serde_json::Value) -> Self {
        Self {
            disallowed: parse_primary_option_matchers(primary),
        }
    }
}

/// Formats the diagnostic message for a disallowed media feature name.
#[inline]
#[must_use]
pub fn rejected_message(name: &str) -> String {
    format!("Disallowed media feature name \"{name}\"")
}

impl crate::rules::CssRule for MediaFeatureNameDisallowedList {
    fn from_configuration(
        primary: Option<&serde_json::Value>,
        _secondary: Option<&serde_json::Value>,
    ) -> Option<Self> {
        let primary = primary?;
        Some(MediaFeatureNameDisallowedList::from_config(primary))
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

crate::impl_rule_runner!(MediaFeatureNameDisallowedList, run = [AtRule]);

impl MediaFeatureNameDisallowedList {
    fn check_at_rule<'a>(&self, at_rule: &'a AtRule<'a>, ctx: &mut LintContext<'a>) {
        for_each_at_rule_media_feature_name(ctx.source, at_rule, |name, span| {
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
            "@media (min-width: 50em) { }",
            "@media (MaX-wIdTh: 50em) { }",
            "@media (MiN-wIdTh: 50em) { }",
            "@media (height <= 50em) { }",
            "@media (400px < height < 1000px) { }",
            "@media (--wide-viewport) { }",
            "@media (/* max-width: 50em */ min-width: 50em) { }",
            "@media (monochrome) { }",
        ];
        let fail = vec![
            reject(
                "@media (max-width: 50em) { }",
                None,
                rejected_message("max-width"),
                (1, 9, 1, 18),
            ),
            reject(
                "@media print and (max-width: 50em) { }",
                None,
                rejected_message("max-width"),
                (1, 19, 1, 28),
            ),
            reject(
                "@media print and (/* a comment */max-width: 50em) { }",
                None,
                rejected_message("max-width"),
                (1, 34, 1, 43),
            ),
            reject(
                "@media print and /* a comment */(max-width: 50em) { }",
                None,
                rejected_message("max-width"),
                (1, 34, 1, 43),
            ),
            reject(
                "@media handheld and (min-width: 20em), screen and (max-width: 20em) { }",
                None,
                rejected_message("max-width"),
                (1, 52, 1, 61),
            ),
            reject(
                "@media (my-width: 50em) { }",
                None,
                rejected_message("my-width"),
                (1, 9, 1, 17),
            ),
            reject(
                "@media (color) { }",
                None,
                rejected_message("color"),
                (1, 9, 1, 14),
            ),
            reject(
                "@media (width: 50em) { }",
                None,
                rejected_message("width"),
                (1, 9, 1, 14),
            ),
            reject(
                "@media (20em < width <= 50em) { }",
                None,
                rejected_message("width"),
                (1, 16, 1, 21),
            ),
            reject_warnings(
                "@media (10em < max-width <= 50em) and (width > 50em) { }",
                None,
                vec![
                    (rejected_message("max-width"), (1, 16, 1, 25)),
                    (rejected_message("width"), (1, 40, 1, 45)),
                ],
            ),
        ];
        Tester::new(
            "media-feature-name-disallowed-list",
            json!(["max-width", "--wide-viewport", "width", "/^my-/", "color"]),
            &pass,
            &fail,
        )
        .test();
    }

    #[test]
    fn regex_config() {
        let pass = vec!["@media (min-width: 50em) { }"];
        let fail = vec![
            reject(
                "@media (my-width: 50em) { }",
                None,
                rejected_message("my-width"),
                (1, 9, 1, 17),
            ),
            reject(
                "@media (my-width >= 50em) { }",
                None,
                rejected_message("my-width"),
                (1, 9, 1, 17),
            ),
            reject(
                "@media (10em < my-width <= 50em) { }",
                None,
                rejected_message("my-width"),
                (1, 16, 1, 24),
            ),
            reject(
                "@media (50em < my-width) { }",
                None,
                rejected_message("my-width"),
                (1, 16, 1, 24),
            ),
        ];
        Tester::new(
            "media-feature-name-disallowed-list",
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
            "media-feature-name-disallowed-list",
            json!(["feature-name"]),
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
            "media-feature-name-disallowed-list",
            json!(["feature-name", "width"]),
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
            "@supports (max-width: 50em) { }",
            "@container (max-width: 50em) { }",
            // `and(` without space is a function token, not a media feature.
            "@media only screen and(max-width: 640px) { }",
        ];
        let fail = vec![
            // Uppercase `@MEDIA`.
            reject(
                "@MEDIA (max-width: 50em) { }",
                None,
                rejected_message("max-width"),
                (1, 9, 1, 18),
            ),
            // Nested parentheses with a disallowed feature.
            reject(
                "@media ((max-width: 50em) and (min-width: 10em)) { }",
                None,
                rejected_message("max-width"),
                (1, 10, 1, 19),
            ),
        ];
        Tester::new(
            "media-feature-name-disallowed-list",
            json!("max-width"),
            &pass,
            &fail,
        )
        .test();

        // Case-insensitive regex flag `/i`.
        Tester::new(
            "media-feature-name-disallowed-list",
            json!("/^max-width$/i"),
            ["@media (min-width: 50em) { }"],
            &[reject(
                "@media (MaX-wIdTh: 50em) { }",
                None,
                rejected_message("MaX-wIdTh"),
                (1, 9, 1, 18),
            )],
        )
        .test();
    }
}
