//! Specifies a pattern for keyframe names (`keyframes-name-pattern`).
//!

//!
//! # Checked Constructs
//! 1. **`@keyframes` preludes**: Inspects the animation name parameter of
//!    `@keyframes` at-rules, including case variations (`@KeyFrames`,
//!    `@KEYFRAMES`) and vendor-prefixed variants (`@-webkit-keyframes`,
//!    `@-moz-keyframes`, `@-o-keyframes`, matching Stylelint's
//!    `atRuleRegexes.keyframesName`).
//! 2. **Source spelling**: Matches the raw prelude spelling as written in the
//!    stylesheet (including surrounding quotes when written as a string literal).
//! 3. **Ignored constructs**: Keyframe names containing preprocessor
//!    interpolations (`#{...}`, `@{...}`, `${...}`, `$(...)`, via
//!    `isStandardSyntaxKeyframesName`) and non-keyframe at-rules.

use super::keyframe_block_no_duplicate_selectors::is_keyframes;
use crate::{
    context::LintContext,
    utils::{PatternMatcher, at_rule_prelude_span, ident_span, is_standard_syntax_keyframes_name},
};
use oxc_css_parser::ast::{AtRule, AtRulePrelude, InterpolableStr, KeyframesName};

crate::define_oxstyle_rule! {
    /// Requires `@keyframes` names to match a configured regular expression.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/keyframes-name-pattern>
    ///
    /// ### What it does
    ///
    /// Supply a bare regex string or `/regex/flags` as the primary option.
    /// The rule matches the source spelling, including any surrounding quotes,
    /// also in vendor-prefixed keyframes. Interpolated names are skipped.
    /// If no pattern string is supplied or it cannot compile, the rule
    /// checks for lowercase kebab-case instead.
    ///
    /// With `"/^foo-bar$/"`:
    ///
    /// ```css
    /// @keyframes foo-bar { from { opacity: 0; } } /* passes */
    /// @keyframes FOO-bar { from { opacity: 0; } } /* reported */
    /// ```
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to enforce a convention. For example, require kebab-case names for
    /// consistency with the specifications' examples; a namespace, e.g. `^foo-`, as
    /// `@keyframes` names are global and can collide across stylesheets.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// @keyframes foo {}
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// @keyframes foo-bar {}
    /// ```
    "keyframes-name-pattern", style, short_description = "Specify a pattern for keyframe names";
    #[derive(Default, Debug, Clone)]
    pub struct KeyframesNamePattern {
        /// Compiled regular expression matcher for keyframe names.
        pub matcher: PatternMatcher,
    }
}

/// Formats the diagnostic message when a keyframe name does not match the configured pattern.
#[inline]
#[must_use]
fn expected_message(keyframe_name: &str, pattern: &str) -> String {
    format!("Expected \"{keyframe_name}\" to match pattern \"{pattern}\"")
}

impl crate::rules::CssRule for KeyframesNamePattern {
    fn from_configuration(
        primary: Option<&serde_json::Value>,
        _secondary: Option<&serde_json::Value>,
    ) -> Option<Self> {
        let primary = primary?;
        Some(KeyframesNamePattern {
            matcher: PatternMatcher::new(primary.as_str()),
        })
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

crate::impl_rule_runner!(KeyframesNamePattern, run = [AtRule]);

impl KeyframesNamePattern {
    fn check_at_rule<'a>(&self, at_rule: &'a AtRule<'a>, ctx: &mut LintContext<'a>) {
        if !is_keyframes(at_rule, ctx.source) {
            return;
        }
        let span = match &at_rule.prelude {
            Some(AtRulePrelude::Keyframes(KeyframesName::Ident(name))) => ident_span(name),
            Some(AtRulePrelude::Keyframes(KeyframesName::Str(InterpolableStr::Literal(name)))) => {
                name.span
            }
            _ => {
                let Some(span) = at_rule_prelude_span(ctx.source, at_rule) else {
                    return;
                };
                span
            }
        };
        let name = ctx.slice(span);
        if is_standard_syntax_keyframes_name(name) && !self.matcher.is_match(name) {
            ctx.report(
                Self::NAME,
                span,
                expected_message(name, &self.matcher.raw_pattern),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::expected_message;
    use crate::tester::{Tester, reject};
    use serde_json::json;

    const RULE_NAME: &str = "keyframes-name-pattern";
    const PATTERN: &str = "/^foo-bar$/";

    #[test]
    fn stylelint_string_pattern() {
        let pattern = "foo-.+";
        let pass = [
            "@keyframes foo-bar {}",
            " @keyframes   foo-bar   {}",
            " @KeyFrames foo-bar {}",
            "@-webkit-keyframes foo-bar {}",
        ];
        let fail = [
            reject(
                "@keyframes foo {}",
                None,
                expected_message("foo", pattern),
                (1, 12, 1, 15),
            ),
            reject(
                "@keyframes bar {}",
                None,
                expected_message("bar", pattern),
                (1, 12, 1, 15),
            ),
            reject(
                "@keyframes FOO-bar {}",
                None,
                expected_message("FOO-bar", pattern),
                (1, 12, 1, 19),
            ),
            reject(
                "@-webkit-keyframes bar {}",
                None,
                expected_message("bar", pattern),
                (1, 20, 1, 23),
            ),
        ];

        Tester::new(RULE_NAME, json!(pattern), pass, fail).test();
    }

    #[test]
    fn stylelint_regexp_pattern() {
        let pass = ["@keyframes foo-bar {}"];
        let fail = [reject(
            "@keyframes foo-baz {}",
            None,
            expected_message("foo-baz", PATTERN),
            (1, 12, 1, 19),
        )];

        Tester::new(RULE_NAME, json!(PATTERN), pass, fail).test();
    }

    #[test]
    fn stylelint_scss_interpolation() {
        let pass = ["@keyframes foo-#{$bar} {}"];

        Tester::new(
            RULE_NAME,
            json!("^([a-z][a-z0-9]*)(-[a-z0-9]+)*$"),
            pass,
            [],
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }

    #[test]
    fn matches_the_original_name() {
        let pass = [" @KeyFrames   foo-bar   {}", "@-moz-keyframes foo-bar {}"];
        let fail = [
            reject(
                "@-webkit-keyframes FOO-bar {}",
                None,
                expected_message("FOO-bar", PATTERN),
                (1, 20, 1, 27),
            ),
            reject(
                "@keyframes /* before */\n  \"foo-bar\" /* after */ {}",
                None,
                expected_message("\"foo-bar\"", PATTERN),
                (2, 3, 2, 12),
            ),
            reject(
                "@keyframes foo-bar extra {}",
                None,
                expected_message("foo-bar extra", PATTERN),
                (1, 12, 1, 25),
            ),
        ];
        Tester::new(RULE_NAME, json!(PATTERN), pass, fail).test();
    }

    #[test]
    fn scss_and_extra_edge_cases() {
        let pass = ["@keyframes foo-#{$bar} {}", "@non-keyframes FOO {}"];
        let fail = [
            reject(
                "@keyframes Foo-bar {}",
                None,
                expected_message("Foo-bar", PATTERN),
                (1, 12, 1, 19),
            ),
            reject(
                "/* кириллица 🚀 */ @keyframes Foo-bar {}",
                None,
                expected_message("Foo-bar", PATTERN),
                (1, 30, 1, 37),
            ),
        ];
        Tester::new(RULE_NAME, json!(PATTERN), pass, fail)
            .with_custom_syntax("postcss-scss")
            .test();
        Tester::new(RULE_NAME, json!(PATTERN), ["@keyframes foo-@{bar} {}"], [])
            .with_custom_syntax("postcss-less")
            .test();
    }
}
