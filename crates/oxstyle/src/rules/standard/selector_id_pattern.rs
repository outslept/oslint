use crate::lint::standard::standard_selector_rule;
use crate::{
    context::LintContext,
    lint::semantic::{AstKind, AstNode},
    rules::CssRule,
    utils::PatternMatcher,
};
use oxc_css_parser::ast::InterpolableIdent;
use serde_json::Value;

crate::define_oxstyle_rule! {
    /// Specify a pattern for ID selectors.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/selector-id-pattern>
    ///
    /// ### What it does
    ///
    /// Matches the name of every ID selector, without the leading `#`, against
    /// the configured regular expression. The pattern may be a bare regex
    /// string or a slash-delimited literal. IDs inside functional
    /// pseudo-classes such as `:not(#foo)` are checked as well.
    ///
    /// ### Why is this bad?
    ///
    /// Inconsistent ID naming (`#fooBar`, `#foo_bar`, `#foo-bar`) makes
    /// selectors harder to search for and to keep consistent across a project.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code with `^[A-Z]+$`:
    ///
    /// ```css
    /// #foo {}
    /// a #bar {}
    /// ```
    ///
    /// Examples of **correct** code with the same configuration:
    ///
    /// ```css
    /// #FOO {}
    /// a #BAR {}
    /// ```
    "selector-id-pattern", style,
    short_description = "Specify a pattern for ID selectors.";
    #[derive(Debug, Clone)]
    pub struct SelectorIdPattern {
        matcher: PatternMatcher,
    }
}

#[must_use]
pub fn expected_message(selector: &str, pattern: &str) -> String {
    format!("Expected \"{selector}\" to match pattern \"{pattern}\"")
}

impl CssRule for SelectorIdPattern {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        Some(Self {
            matcher: PatternMatcher::new(primary?.as_str()),
        })
    }

    fn run<'a>(&self, node: &AstNode<'a>, ctx: &mut LintContext<'a>) {
        let AstKind::IdSelector(id) = node.kind() else {
            return;
        };
        // Interpolated names (`#a#{$n}`) are not standard syntax.
        let InterpolableIdent::Literal(ident) = &id.name else {
            return;
        };
        let name: &str = ident.name;
        if self.matcher.is_match(name) || standard_selector_rule(ctx, node).is_none() {
            return;
        }
        ctx.report(
            Self::NAME,
            id.span,
            expected_message(&format!("#{name}"), &self.matcher.raw_pattern),
        );
    }
}

crate::impl_rule_runner!(SelectorIdPattern, run = [IdSelector]);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{Tester, reject, reject_start, reject_warnings};
    use serde_json::json;

    const RULE_NAME: &str = SelectorIdPattern::NAME;

    const CSS_PASS: &[&str] = &[
        "a {}",
        ".foo {}",
        "[foo='bar'] {}",
        "#FOO {}",
        "a .foo > [foo='bar'], #FOO {}",
        "a /* #foo */ {}",
        ":root { --foo: 1px; }",
        "html { --foo: 1px; }",
        ":root { --custom-property-set: {} }",
        "html { --custom-property-set: {} }",
        "/* stylelint-disable-next-line selector-id-pattern */\na #foo, /* stylelint-disable-next-line selector-id-pattern */\na #bar,\n/* stylelint-disable-next-line selector-id-pattern */\na #foo\n{}",
    ];

    #[test]
    fn regex_config() {
        let pattern = "/^[A-Z]+$/";
        let fail = [
            reject(
                "a #foo {}",
                None,
                expected_message("#foo", pattern),
                (1, 3, 1, 7),
            ),
            reject(
                "#ABABA > #bar {}",
                None,
                expected_message("#bar", pattern),
                (1, 10, 1, 14),
            ),
            reject_warnings(
                "/* a comment */\na #foo, /* a comment */\na #bar,\n/* a comment */\na #foo\n{}",
                None,
                vec![
                    (expected_message("#foo", pattern), (2, 3, 2, 7)),
                    (expected_message("#bar", pattern), (3, 3, 3, 7)),
                    (expected_message("#foo", pattern), (5, 3, 5, 7)),
                ],
            ),
        ];
        Tester::new(RULE_NAME, json!([pattern]), CSS_PASS, fail).test();
    }

    #[test]
    fn string_config() {
        let pattern = "^[A-Z]+$";
        let fail = [
            reject_start("a #foo {}", None, expected_message("#foo", pattern), (1, 3)),
            reject_start(
                "#ABABA > #bar {}",
                None,
                expected_message("#bar", pattern),
                (1, 10),
            ),
        ];
        Tester::new(RULE_NAME, json!([pattern]), CSS_PASS, fail).test();
    }

    #[test]
    fn scss_syntax() {
        let pattern = "/^[A-Z]+$/";
        let pass = [
            "@for $n from 1 through 5 { #a#{$n} {} }",
            ".#{$a} {}",
            ".foo { .#{$a} {} }",
            "a { #ABABA {} }",
        ];
        let fail = [reject_start(
            "a { #bar {} }",
            None,
            expected_message("#bar", pattern),
            (1, 5),
        )];
        Tester::new(RULE_NAME, json!([pattern]), pass, fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn less_mixins_and_functional_pseudo_classes() {
        let pattern = "/^[A-Z]+$/";
        let pass = ["#mixin() {}", "#mixin(@a) {}", "a:is(#FOO, #BAR) {}"];
        let fail = [reject(
            "a:not(#bar) {}",
            None,
            expected_message("#bar", pattern),
            (1, 7, 1, 11),
        )];
        Tester::new(RULE_NAME, json!([pattern]), pass, fail)
            .with_custom_syntax("postcss-less")
            .test();
    }

    #[test]
    fn less_conditional_rule() {
        Tester::new(
            RULE_NAME,
            json!("^[a-z]+$"),
            ["a#foo when (@mode = huge) {}"],
            [reject(
                "a#Foo when (@mode = huge) {}",
                None,
                expected_message("#Foo", "^[a-z]+$"),
                (1, 2, 1, 6),
            )],
        )
        .with_custom_syntax("postcss-less")
        .test();
    }
}
