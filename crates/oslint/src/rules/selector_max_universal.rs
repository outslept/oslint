//! Limits the number of universal selectors in a selector (`selector-max-universal`).
//!
//! # Checked Constructs
//!
//! 1. **Each complex selector in a standard style rule**: Counts all universal
//!    selectors (`*`), including those compounded with other selectors (`*.bar`,
//!    `*[lang^=en]`, `*#id`, `*:hover`, `.foo*`) and those nested inside
//!    functional pseudo-classes (`:not(*)`, `:is(*)`, `:has(> *)`).
//! 2. **Combinator exemptions**: Supports `ignoreAfterCombinators` to ignore
//!    universal selectors immediately following specified combinators (`">"`,
//!    `"+"`, `"~"`, `" "`).
//! 3. **Non-standard exclusions**: Skips non-standard preprocessor rules via
//!    `is_standard_syntax_rule`.

use oxc_css_parser::{
    Span,
    ast::{ComplexSelector, QualifiedRule, SimpleSelector, TypeSelector},
};
use serde_json::{Map, Value};

use super::selector_max_compound_selectors::{SelectorNode, walk_selector};
use crate::{context::LintContext, rules::Rule, utils::*};

/// Type alias for the [`R`] rule struct.
pub type SelectorMaxUniversal = R;

/// Formats the diagnostic message when a selector exceeds the maximum universal selector count.
#[must_use]
pub fn expected_message(selector: &str, max: u64) -> String {
    format!("Too many universal selectors in \"{selector}\", maximum {max}")
}

crate::define_stx_lint! {
    /// Limits the number of universal selectors in each selector.
    ///
    /// Set to a non-negative integer. `ignoreAfterCombinators` takes combinator strings
    /// or `/regex/` patterns; use `" "` for a descendant combinator. A leading `*`
    /// has no preceding combinator to ignore. Does not fix violations.
    ///
    /// Example: `* {}` exceeds a maximum of `0`.
    "selector-max-universal", restriction;

    #[derive(Debug, Default, Clone)]
    pub struct R {
        /// Maximum allowed universal selectors per complex selector.
        max: u64,
        /// Combinator matchers configured via `ignoreAfterCombinators`.
        ignore_after: Vec<OptionMatcher>,
    }
}

impl R {
    /// Constructs the rule from primary and optional secondary configuration.
    #[must_use]
    pub fn from_config(p: &Value, secondary: Option<&Map<String, Value>>) -> Option<Self> {
        Some(Self {
            max: p.as_u64()?,
            ignore_after: parse_option_matchers(secondary, "ignoreAfterCombinators"),
        })
    }

    /// Counts universal selectors in `selector`, honoring `ignoreAfterCombinators`.
    fn count(&self, selector: &ComplexSelector<'_>, ctx: &LintContext<'_>) -> usize {
        if self.ignore_after.is_empty() {
            return count_selector_universals(ctx.slice(selector.span));
        }

        let mut count = 0;
        let mut after_ignored = false;
        walk_selector(selector, &mut |node| {
            if matches!(
                node,
                SelectorNode::Simple(SimpleSelector::Type(TypeSelector::Universal(_)))
            ) && !after_ignored
            {
                count += 1;
            }
            after_ignored = matches!(node, SelectorNode::Combinator(_))
                && options_matches(&self.ignore_after, node.value(ctx));
        });
        count
    }
}

impl Rule for R {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn check_qualified_rule<'a>(&self, rule: &'a QualifiedRule<'a>, ctx: &mut LintContext<'a>) {
        if !is_standard_syntax_rule(ctx.source, rule) {
            return;
        }

        for sel in &rule.selector.selectors {
            let c = self.count(sel, ctx);
            if c as u64 > self.max {
                let (stripped_span, s) = strip_selector_span(ctx.source, sel.span);
                ctx.report(self.name(), stripped_span, expected_message(s, self.max));
            }
        }
    }
}

/// Computes the trimmed span and slice of a selector (`getStrippedSelectorSource`).
fn strip_selector_span(source: &str, span: Span) -> (Span, &str) {
    let raw = &source[span.start as usize..span.end as usize];
    let trimmed_start = raw.trim_start();
    let leading = raw.len() - trimmed_start.len();
    let trimmed = trimmed_start.trim_end();
    let new_start = span.start + leading as u32;
    let new_end = new_start + trimmed.len() as u32;
    (
        Span {
            start: new_start,
            end: new_end,
        },
        trimmed,
    )
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::expected_message as expected;
    use crate::tester::{Tester, reject, reject_message, reject_warnings};

    const NAME: &str = super::R::NAME;

    #[test]
    fn sanity_checks() {
        let pass = [
            "foo {}",
            ".bar {}",
            "foo .bar {}",
            ".foo,/* .class, */.bar {}",
            "#foo {}",
            "[foo] {}",
            ":root { --foo: 1px; }",
            "html { --foo: 1px; }",
            ":root { --custom-property-set: {} }",
            "html { --custom-property-set: {} }",
            "/* stylelint-disable-next-line selector-max-universal */\n*, /* stylelint-disable-next-line selector-max-universal */\n*,\n/* stylelint-disable-next-line selector-max-universal */\n*\n{}",
        ];
        let fail = [
            reject("* {}", None, expected("*", 0), (1, 1, 1, 2)),
            reject(".bar * {}", None, expected(".bar *", 0), (1, 1, 1, 7)),
            reject("*.bar {}", None, expected("*.bar", 0), (1, 1, 1, 6)),
            reject(
                "* [lang^=en] {}",
                None,
                expected("* [lang^=en]", 0),
                (1, 1, 1, 13),
            ),
            reject(
                "*[lang^=en] {}",
                None,
                expected("*[lang^=en]", 0),
                (1, 1, 1, 12),
            ),
            reject(
                ".foo, .bar, *.baz {}",
                None,
                expected("*.baz", 0),
                (1, 13, 1, 18),
            ),
            reject("* #id {}", None, expected("* #id", 0), (1, 1, 1, 6)),
            reject("*#id {}", None, expected("*#id", 0), (1, 1, 1, 5)),
            reject(".foo* {}", None, expected(".foo*", 0), (1, 1, 1, 6)),
            reject("*:hover {}", None, expected("*:hover", 0), (1, 1, 1, 8)),
            reject(":not(*) {}", None, expected(":not(*)", 0), (1, 1, 1, 8)),
            reject_warnings(
                "/* a comment */\n*, /* a comment */\n*,\n/* a comment */\n*\n{}",
                None,
                vec![
                    (expected("*", 0), (2, 1, 2, 2)),
                    (expected("*", 0), (3, 1, 3, 2)),
                    (expected("*", 0), (5, 1, 5, 2)),
                ],
            ),
        ];
        Tester::new(NAME, json!([0]), pass, fail).test();
    }

    #[test]
    fn standard_tests() {
        let pass = [
            "* {}",
            "*:hover {}",
            "* * {}",
            "*, \n* {}",
            "* *, \n* * {}",
            "* { * {} }",
            "* { * > & {} }",
            "*, * { & > * {} }",
            "@media print { * * {} }",
            "* { @media print { * {} } }",
            "* + * {}",
            "* > * {}",
            "* ~ * {}",
        ];
        let fail = [
            reject_message("* *:not(*) {}", None, expected("* *:not(*)", 2)),
            reject("* * * {}", None, expected("* * *", 2), (1, 1, 1, 6)),
            reject(
                "* + * + * {}",
                None,
                expected("* + * + *", 2),
                (1, 1, 1, 10),
            ),
            reject(
                "* > * > * {}",
                None,
                expected("* > * > *", 2),
                (1, 1, 1, 10),
            ),
            reject(
                "* ~ * ~ * {}",
                None,
                expected("* ~ * ~ *", 2),
                (1, 1, 1, 10),
            ),
            reject("*, \n* * * {}", None, expected("* * *", 2), (2, 1, 2, 6)),
            reject(
                "* * *:not(*) {}",
                None,
                expected("* * *:not(*)", 2),
                (1, 1, 1, 13),
            ),
        ];
        Tester::new(NAME, json!([2]), pass, fail).test();
    }

    #[test]
    fn ignore_after_combinators_child() {
        let pass = ["*.foo {}", "*.foo > * {}"];
        let fail = [reject(
            "*.foo * {}",
            None,
            expected("*.foo *", 1),
            (1, 1, 1, 8),
        )];
        Tester::new(
            NAME,
            json!([1, { "ignoreAfterCombinators": [">"] }]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn ignore_after_combinators_all() {
        let pass = [
            ".foo {}",
            ".foo * {}",
            ".foo ~ * {}",
            ".foo + * {}",
            ".foo > * {}",
        ];
        let fail = [reject("* {}", None, expected("*", 0), (1, 1, 1, 2))];
        Tester::new(
            NAME,
            json!([0, { "ignoreAfterCombinators": ["~", "+", ">", " "] }]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn scss_max_0() {
        let fail = [
            reject(
                "* { @include test {} }",
                None,
                expected("*", 0),
                (1, 1, 1, 2),
            ),
            reject(
                ".bar * { @include test {} }",
                None,
                expected(".bar *", 0),
                (1, 1, 1, 7),
            ),
            reject(
                "*.bar { @include test {} }",
                None,
                expected("*.bar", 0),
                (1, 1, 1, 6),
            ),
            reject(
                "* [lang^=en] { @include test {} }",
                None,
                expected("* [lang^=en]", 0),
                (1, 1, 1, 13),
            ),
            reject(
                "*[lang^=en] { @include test {} }",
                None,
                expected("*[lang^=en]", 0),
                (1, 1, 1, 12),
            ),
            reject(
                ".foo, .bar, *.baz { @include test {} }",
                None,
                expected("*.baz", 0),
                (1, 13, 1, 18),
            ),
            reject(
                "* #id { @include test {} }",
                None,
                expected("* #id", 0),
                (1, 1, 1, 6),
            ),
            reject(
                "*#id { @include test {} }",
                None,
                expected("*#id", 0),
                (1, 1, 1, 5),
            ),
            reject(
                ".foo* { @include test {} }",
                None,
                expected(".foo*", 0),
                (1, 1, 1, 6),
            ),
            reject(
                "*:hover { @include test {} }",
                None,
                expected("*:hover", 0),
                (1, 1, 1, 8),
            ),
            reject(
                ":not(*) { @include test {} }",
                None,
                expected(":not(*)", 0),
                (1, 1, 1, 8),
            ),
            reject(
                "@include test { * {} }",
                None,
                expected("*", 0),
                (1, 17, 1, 18),
            ),
        ];
        Tester::new(NAME, json!([0]), [], fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn ignores_only_universals_immediately_after_configured_combinators() {
        Tester::new(
            NAME,
            json!([0, {"ignoreAfterCombinators": [" ", "~", "+", ">"]}]),
            [
                ".foo\n  * {}",
                ".foo ~ * {}",
                ".foo + * {}",
                ".foo > * {}",
                ":has(> *) {}",
            ],
            [reject_message(
                "* {}",
                None,
                "Too many universal selectors in \"*\", maximum 0",
            )],
        )
        .test();

        Tester::new(
            NAME,
            json!([1, {"ignoreAfterCombinators": ">"}]),
            ["*.foo > * {}"],
            [
                reject_message(
                    "*.foo * {}",
                    None,
                    "Too many universal selectors in \"*.foo *\", maximum 1",
                ),
                reject_message(
                    "* > :is(.foo > *, *) {}",
                    None,
                    "Too many universal selectors in \"* > :is(.foo > *, *)\", maximum 1",
                ),
            ],
        )
        .test();
    }
}
