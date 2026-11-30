use crate::{
    context::LintContext,
    rules::Rule,
    utils::{
        OptionMatcher, at_rule_prelude_span, is_standard_syntax_at_rule, is_standard_syntax_rule,
        options_matches, parse_primary_option_matchers, selector_pseudos,
    },
};
use oxc_css_parser::{
    Span,
    ast::{AtRule, QualifiedRule},
};

fn reject_msg(value: &str) -> String {
    format!("Disallowed pseudo-class \"{value}\"")
}

crate::define_stx_lint! {
    /// Disallows listed pseudo-classes in selectors and `@page` preludes.
    ///
    /// Set to a name or a list of names and `/regex/` patterns, without the leading
    /// colon or any arguments. Literal name matching is case-sensitive.
    /// Does not fix violations.
    ///
    /// Example: `a:has(> img) {}` is disallowed by `"has"`.
    "selector-pseudo-class-disallowed-list", restriction;
    pub struct SelectorPseudoClassDisallowedList {
        disallowed: Vec<OptionMatcher>,
    }
}

impl SelectorPseudoClassDisallowedList {
    pub fn from_config(primary: &serde_json::Value) -> Self {
        Self {
            disallowed: parse_primary_option_matchers(primary),
        }
    }
    fn check<'a>(&self, raw: &'a str, base: u32, ctx: &mut LintContext<'a>) {
        for (value_start, value_end, name_start, name_end, is_element) in selector_pseudos(raw) {
            if is_element {
                continue;
            }
            let name = &raw[name_start..name_end];
            if !options_matches(&self.disallowed, name) {
                continue;
            }
            ctx.report(
                self.name(),
                Span {
                    start: base + value_start as u32,
                    end: base + value_end as u32,
                },
                reject_msg(&raw[value_start..value_end]),
            );
        }
    }
}

impl Rule for SelectorPseudoClassDisallowedList {
    fn name(&self) -> &'static str {
        Self::NAME
    }
    fn check_stylesheet<'a>(
        &self,
        ast: &'a oxc_css_parser::ast::Stylesheet<'a>,
        ctx: &mut LintContext<'a>,
    ) {
        if !ast.statements.is_empty() {
            return;
        }
        if let Some(brace) = ctx.source.find('{') {
            let raw = &ctx.source[..brace];
            self.check(raw, 0, ctx);
        }
    }
    fn check_qualified_rule<'a>(&self, rule: &'a QualifiedRule<'a>, ctx: &mut LintContext<'a>) {
        if !is_standard_syntax_rule(ctx.source, rule) {
            return;
        }
        let span = rule.selector.span;
        let raw = ctx.slice(span);
        self.check(raw, span.start, ctx);
    }
    fn check_unknown_qualified_rule<'a>(
        &self,
        rule: &'a oxc_css_parser::ast::UnknownQualifiedRule<'a>,
        ctx: &mut LintContext<'a>,
    ) {
        let span = rule.prelude.span;
        let raw = ctx.slice(span);
        self.check(raw, span.start, ctx);
    }
    fn check_at_rule<'a>(&self, at_rule: &'a AtRule<'a>, ctx: &mut LintContext<'a>) {
        if !at_rule.name.name.eq_ignore_ascii_case("page") {
            return;
        }
        if !is_standard_syntax_at_rule(ctx.source, at_rule) {
            return;
        }
        if let Some(prelude) = at_rule_prelude_span(ctx.source, at_rule) {
            let raw = ctx.slice(prelude);
            self.check(raw, prelude.start, ctx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    #[test]
    fn default_config() {
        let pass = [
            "a {}",
            "a:hover {}",
            "a:nth-child(5) {}",
            "div:nth-LAST-child {}",
            "input:-Ms-INPUT-placeholder {}",
            ":root {}",
            "a:HOVER {}",
            "a:hover, a:nth-child(5) {}",
            "a::before {}",
            "a:nth-child(5)::before {}",
            "a:-moz-placeholder {}",
            "a:-MOZ-PLACEholder {}",
            ":root { --foo: 1px; }",
            "html { --foo: 1px; }",
            ":root { --custom-property-set: {} }",
            "html { --custom-property-set: {} }",
            concat!(
                "/* stylelint-disable-next-line selector-pseudo-class-disallowed-list */\n",
                ":focus, /* stylelint-disable-next-line selector-pseudo-class-disallowed-list */\n",
                ":focus,\n",
                "/* stylelint-disable-next-line selector-pseudo-class-disallowed-list */\n",
                ":focus\n",
                "{}"
            ),
        ];

        let fail = [
            reject("a:focus {}", None, reject_msg(":focus"), (1, 2, 1, 8)),
            reject("a,\n:global {}", None, reject_msg(":global"), (2, 1, 2, 8)),
            reject(
                "input:-ms-input-placeholder {}",
                None,
                reject_msg(":-ms-input-placeholder"),
                (1, 6, 1, 28),
            ),
            reject(
                "a:not(::selection) {}",
                None,
                reject_msg(":not"),
                (1, 2, 1, 6),
            ),
            reject("a:has(> img) {}", None, reject_msg(":has"), (1, 2, 1, 6)),
            reject_warnings(
                concat!(
                    "/* a comment */\n",
                    ":focus, /* a comment */\n",
                    ":focus,\n",
                    "/* a comment */\n",
                    ":focus\n",
                    "{}"
                ),
                None,
                vec![
                    (reject_msg(":focus"), (2, 1, 2, 7)),
                    (reject_msg(":focus"), (3, 1, 3, 7)),
                    (reject_msg(":focus"), (5, 1, 5, 7)),
                ],
            ),
        ];

        Tester::new(
            "selector-pseudo-class-disallowed-list",
            json!([
                "focus",
                "global",
                "/^(-ms-)?input-placeholder$/",
                "not",
                "nth-last-child",
                "has"
            ]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn regex_string_config() {
        let pass = ["a {}", "a:first-child() {}", "a:nth-LAST-child(5) {}"];
        let fail = [
            reject(
                "a:last-child {}",
                None,
                reject_msg(":last-child"),
                (1, 2, 1, 13),
            ),
            reject(
                "a:last-of-child {}",
                None,
                reject_msg(":last-of-child"),
                (1, 2, 1, 16),
            ),
        ];

        Tester::new(
            "selector-pseudo-class-disallowed-list",
            json!("/^last/"),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn regex_config() {
        let pass = ["a {}"];
        let fail = [reject(
            "a:last-child {}",
            None,
            reject_msg(":last-child"),
            (1, 2, 1, 13),
        )];

        Tester::new(
            "selector-pseudo-class-disallowed-list",
            json!("/^last/"),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn page_at_rule_config() {
        let pass = ["@media all {}", "@page {}", "@page :blank {}"];
        let fail = [
            reject("@page :first {}", None, reject_msg(":first"), (1, 7, 1, 13)),
            reject(
                "@page  qux:first {}",
                None,
                reject_msg(":first"),
                (1, 11, 1, 17),
            ),
        ];

        Tester::new(
            "selector-pseudo-class-disallowed-list",
            json!(["first"]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn page_at_rule_scss() {
        let pass = ["@page #{$foo} {}"];
        let fail = [];

        Tester::new(
            "selector-pseudo-class-disallowed-list",
            json!(["first"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }

    #[test]
    fn functional_pseudo_classes_regex() {
        let pass = ["a:focus {}"];
        let fail = [
            reject("a:not() {}", None, reject_msg(":not"), (1, 2, 1, 6)),
            reject_warnings(
                "body:not(div):has(span) {}",
                None,
                vec![
                    (reject_msg(":not"), (1, 5, 1, 9)),
                    (reject_msg(":has"), (1, 14, 1, 18)),
                ],
            ),
            reject(
                "body:nt(div):not(span) {}",
                None,
                reject_msg(":not"),
                (1, 13, 1, 17),
            ),
            reject("a:has() {}", None, reject_msg(":has"), (1, 2, 1, 6)),
            reject(
                "a:matches() {}",
                None,
                reject_msg(":matches"),
                (1, 2, 1, 10),
            ),
        ];

        Tester::new(
            "selector-pseudo-class-disallowed-list",
            json!(["/(not|matches|has)/"]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn scss_interpolation() {
        let pass = [":#{$variable} {}", ":#{$VARIABLE} {}", "a:#{$variable} {}"];
        let fail = [];

        Tester::new(
            "selector-pseudo-class-disallowed-list",
            json!(["variable"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }
}
