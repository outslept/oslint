use crate::context::LintContext;
use crate::lint::semantic::{AstKind, AstNode};
use crate::lint::standard::standard_selector_rule;
use crate::rules::CssRule;
use crate::utils::PatternMatcher;
use oxc_css_parser::ast::InterpolableIdent;
use serde_json::Value;

crate::define_oxstyle_rule! {
    /// Specify a pattern for class selectors.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/selector-class-pattern>
    ///
    /// ### What it does
    ///
    /// Matches the name of every class selector (without the leading `.`) against
    /// the configured pattern. The primary option is a regex string such as
    /// `"^[A-Z]+$"` or a regex literal such as `"/^[A-Z]+$/"`. Classes inside
    /// `:not()`, `:is()` and `:has()` are checked too. Keyframe selectors,
    /// interpolated class names and Less mixin definitions or calls are not
    /// class selectors and are skipped. The rule does not fix violations.
    ///
    /// ### Why is this bad?
    ///
    /// Inconsistent class names make a stylesheet harder to read and search.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for `"^[A-Z]+$"`:
    ///
    /// ```css
    /// .foo {}
    /// a .foo > .BAR {}
    /// ```
    ///
    /// Examples of **correct** code for `"^[A-Z]+$"`:
    ///
    /// ```css
    /// .FOO {}
    /// #foo {}
    /// @keyframes a { .5% {} }
    /// ```
    "selector-class-pattern", style,
    short_description = "Specify a pattern for class selectors.";
    #[derive(Debug, Clone)]
    pub struct SelectorClassPattern {
        matcher: PatternMatcher,
    }
}

fn expected_message(selector: &str, pattern: &str) -> String {
    format!("Expected \"{selector}\" to match pattern \"{pattern}\"")
}

impl CssRule for SelectorClassPattern {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        Some(Self {
            matcher: PatternMatcher::new(primary?.as_str()),
        })
    }

    fn run<'a>(&self, node: &AstNode<'a>, ctx: &mut LintContext<'a>) {
        let AstKind::SelectorList(own) = node.kind() else {
            return;
        };
        if node.flags().in_keyframes() {
            return;
        }
        // Cheap prefilter: no dot, no class selector.
        if !ctx.slice(own.span).contains('.') {
            return;
        }
        let Some(list) = standard_selector_rule(ctx, node) else {
            return;
        };
        // Nested lists (`:not(...)`) are reached through `descendants` of the rule list.
        if list.span != own.span {
            return;
        }

        let mut found = Vec::new();
        for desc in ctx.nodes().descendants(node.id()) {
            let AstKind::ClassSelector(class) = desc.kind() else {
                continue;
            };
            let InterpolableIdent::Literal(ident) = &class.name else {
                continue;
            };
            if self.matcher.is_match(ident.name) {
                continue;
            }
            found.push(class.span);
        }

        for span in found {
            let message = expected_message(ctx.slice(span), &self.matcher.raw_pattern);
            ctx.report(Self::NAME, span, message);
        }
    }
}

crate::impl_rule_runner!(SelectorClassPattern, run = [SelectorList]);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    const RULE_NAME: &str = SelectorClassPattern::NAME;

    fn basic_az_accept() -> Vec<&'static str> {
        vec![
            "a {}",
            "#foo {}",
            "[foo='bar'] {}",
            ".FOO {}",
            "a #foo > [foo='bar'], .FOO {}",
            "a /* .foo */ {}",
            ":root { --foo: 1px; }",
            "html { --foo: 1px; }",
            ":root { --custom-property-set: {} }",
            "html { --custom-property-set: {} }",
            "@keyframes a { 0%, 48.59% {} }",
            "@keyframes a { .5% {} }",
            "@keyframes a { entry 0%, exit 48.59% {} }",
            "/* stylelint-disable-next-line selector-class-pattern */\na .foo, /* stylelint-disable-next-line selector-class-pattern */\na .foo,\n/* stylelint-disable-next-line selector-class-pattern */\na .foo\n{}",
            "a {\n\t/* stylelint-disable-next-line selector-class-pattern */\n\t& .foo, /* stylelint-disable-next-line selector-class-pattern */\n\t& .foo,\n\t/* stylelint-disable-next-line selector-class-pattern */\n\t& .foo\n\t{}\n}",
        ]
    }

    #[test]
    fn stylelint_regex_and_string_configs() {
        let pass = basic_az_accept();
        let fail_regex = vec![
            reject(
                "a .foo {}",
                None,
                expected_message(".foo", "/^[A-Z]+$/"),
                (1, 3, 1, 7),
            ),
            reject(
                ".foo.BAR {}",
                None,
                expected_message(".foo", "/^[A-Z]+$/"),
                (1, 1, 1, 5),
            ),
            reject(
                "a, .foo {}",
                None,
                expected_message(".foo", "/^[A-Z]+$/"),
                (1, 4, 1, 8),
            ),
            reject(
                "a,\n\t.foo {}",
                None,
                expected_message(".foo", "/^[A-Z]+$/"),
                (2, 2, 2, 6),
            ),
            reject(
                ".ABABA > .bar {}",
                None,
                expected_message(".bar", "/^[A-Z]+$/"),
                (1, 10, 1, 14),
            ),
            reject_warnings(
                "/* a comment */\na .foo, /* a comment */\na .bar,\n/* a comment */\na .foo\n{}",
                None,
                vec![
                    (expected_message(".foo", "/^[A-Z]+$/"), (2, 3, 2, 7)),
                    (expected_message(".bar", "/^[A-Z]+$/"), (3, 3, 3, 7)),
                    (expected_message(".foo", "/^[A-Z]+$/"), (5, 3, 5, 7)),
                ],
            ),
        ];
        Tester::new(RULE_NAME, json!("/^[A-Z]+$/"), &pass, &fail_regex).test();

        let fail_string = vec![
            reject(
                "a .foo {}",
                None,
                expected_message(".foo", "^[A-Z]+$"),
                (1, 3, 1, 7),
            ),
            reject(
                ".ABABA > .bar {}",
                None,
                expected_message(".bar", "^[A-Z]+$"),
                (1, 10, 1, 14),
            ),
        ];
        Tester::new(RULE_NAME, json!("^[A-Z]+$"), &pass, &fail_string).test();
    }

    #[test]
    fn stylelint_scss_and_less() {
        Tester::new(
            RULE_NAME,
            json!("/^[A-Z]+$/"),
            [
                "@for $n from 1 through 5 { .A#{$n} {} }",
                "@for $n from 1 through 5 { .A { &B#{$n} {} }}",
                ".#{$a} {}",
                ".A#{$B} { &C {} &D, &E {} }",
            ],
            &[],
        )
        .with_custom_syntax("postcss-scss")
        .test();

        Tester::new(
            RULE_NAME,
            json!("/^[A-Z]+$/"),
            [
                ".mixin-name() { }",
                ".A { .mixin-name; }",
                ".A { .mixin-name(@var); }",
                "#mixin-name() { }",
                ".A { #mixin-name; }",
                "#namespace { .mixin-name() {} }",
                ".A { #namespace > .mixin-name; }",
                ".A { #namespace .mixin-name; }",
                ".A { #namespace.mixin-name; }",
            ],
            &[],
        )
        .with_custom_syntax("postcss-less")
        .test();
    }

    #[test]
    fn vendor_prefixed_keyframes_and_nested_pseudo_classes() {
        let pass = vec!["@-webkit-keyframes a { .5% {} }", ":is(.FOO, .BAR) {}"];
        let fail = vec![
            reject(
                ":is(.FOO, .bar) {}",
                None,
                expected_message(".bar", "/^[A-Z]+$/"),
                (1, 11, 1, 15),
            ),
            reject(
                "a:has(> .baz) {}",
                None,
                expected_message(".baz", "/^[A-Z]+$/"),
                (1, 9, 1, 13),
            ),
            reject(
                "A:not(.baz) {}",
                None,
                expected_message(".baz", "/^[A-Z]+$/"),
                (1, 7, 1, 11),
            ),
        ];
        Tester::new(RULE_NAME, json!("/^[A-Z]+$/"), &pass, &fail).test();
    }

    #[test]
    fn less_conditional_rule() {
        Tester::new(
            RULE_NAME,
            json!("/^[A-Z]+$/"),
            [".FOO when (@mode = huge) {}"],
            [reject(
                ".foo when (@mode = huge) {}",
                None,
                expected_message(".foo", "/^[A-Z]+$/"),
                (1, 1, 1, 5),
            )],
        )
        .with_custom_syntax("postcss-less")
        .test();
    }
}
