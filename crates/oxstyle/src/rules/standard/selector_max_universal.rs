use crate::lint::standard::standard_selector_rule;
use crate::{
    context::LintContext,
    lint::semantic::{AstKind, AstNode},
    rules::CssRule,
    utils::{OptionMatcher, is_js_whitespace, options_matches, parse_option_matchers},
};
use serde_json::Value;

crate::define_oxstyle_rule! {
    /// Limit the number of universal selectors in a selector.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/selector-max-universal>
    ///
    /// ### What it does
    ///
    /// Counts the universal selectors (`*`) of every complex selector,
    /// including those compounded with other selectors (`*.foo`, `.foo*`) and
    /// those inside functional pseudo-classes (`:not(*)`, `:has(> *)`). The
    /// primary option is the maximum allowed count. `ignoreAfterCombinators`
    /// takes combinators (`">"`, `"+"`, `"~"`, `" "`) or `/regex/` patterns; a
    /// universal selector directly after one of them is not counted.
    ///
    /// ### Why is this bad?
    ///
    /// Universal selectors match every element, so they are slow to evaluate
    /// and have no specificity of their own, which makes the cascade harder
    /// to reason about.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code with a maximum of `1`:
    ///
    /// ```css
    /// * * {}
    /// .foo * > * {}
    /// ```
    ///
    /// Examples of **correct** code with a maximum of `1`:
    ///
    /// ```css
    /// * {}
    /// .foo * {}
    /// ```
    "selector-max-universal", restriction,
    short_description = "Limit the number of universal selectors in a selector.";
    #[derive(Debug, Clone)]
    pub struct SelectorMaxUniversal {
        max: u64,
        ignore_after: Vec<OptionMatcher>,
    }
}

#[must_use]
pub fn expected_message(selector: &str, max: u64) -> String {
    format!("Too many universal selectors in \"{selector}\", maximum {max}")
}

/// The descendant combinator has whitespace (or nothing) as its text, but
/// stylelint compares it as a single space.
fn combinator_value(text: &str) -> &str {
    let trimmed = text.trim_matches(is_js_whitespace);
    if trimmed.is_empty() { " " } else { trimmed }
}

impl SelectorMaxUniversal {
    fn count<'a>(&self, node: &AstNode<'a>, ctx: &LintContext<'a>) -> u64 {
        // The flattened subtree is in source order, so "the previous sibling
        // is a combinator" becomes "a combinator was seen and the next
        // compound selector has not been entered yet".
        let mut count = 0;
        let mut pending: Option<bool> = None;
        let mut after_ignored = false;
        let mut at_compound_start = false;
        for desc in ctx.nodes().descendants(node.id()) {
            match desc.kind() {
                AstKind::Combinator(combinator) => {
                    let value = combinator_value(ctx.slice(combinator.span));
                    pending = Some(options_matches(&self.ignore_after, value));
                    at_compound_start = false;
                }
                // Wrappers between a combinator and its compound selector
                // (`:has(> *)`) keep the pending state.
                AstKind::ComplexSelector(_) | AstKind::RelativeSelector(_) => {}
                AstKind::CompoundSelector(_) => {
                    after_ignored = pending.take().unwrap_or(false);
                    at_compound_start = true;
                }
                AstKind::TypeSelector(_) => {}
                AstKind::UniversalSelector(_) => {
                    if !(at_compound_start && after_ignored) {
                        count += 1;
                    }
                    at_compound_start = false;
                }
                _ => {
                    pending = None;
                    at_compound_start = false;
                }
            }
        }
        count
    }
}

impl CssRule for SelectorMaxUniversal {
    fn from_configuration(primary: Option<&Value>, secondary: Option<&Value>) -> Option<Self> {
        Some(Self {
            max: primary?.as_u64()?,
            ignore_after: parse_option_matchers(
                secondary.and_then(Value::as_object),
                "ignoreAfterCombinators",
            ),
        })
    }

    fn run<'a>(&self, node: &AstNode<'a>, ctx: &mut LintContext<'a>) {
        let AstKind::ComplexSelector(selector) = node.kind() else {
            return;
        };
        // Only complex selectors of the rule's own list; nested ones are
        // counted as part of their ancestor.
        let Some(AstKind::SelectorList(own)) = ctx.nodes().parent_kind(node.id()) else {
            return;
        };
        let Some(list) = standard_selector_rule(ctx, node) else {
            return;
        };
        if list.span != own.span {
            return;
        }
        if self.count(node, ctx) <= self.max {
            return;
        }
        let text = ctx.slice(selector.span).to_owned();
        ctx.report(Self::NAME, selector.span, expected_message(&text, self.max));
    }
}

crate::impl_rule_runner!(SelectorMaxUniversal, run = [ComplexSelector]);

#[cfg(test)]
mod tests {
    use super::expected_message as expected;
    use super::*;
    use crate::tester::{Tester, reject, reject_message, reject_warnings};
    use serde_json::json;

    const RULE_NAME: &str = SelectorMaxUniversal::NAME;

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
        Tester::new(RULE_NAME, json!([0]), pass, fail).test();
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
        Tester::new(RULE_NAME, json!([2]), pass, fail).test();
    }

    #[test]
    fn ignore_after_child_combinator() {
        let pass = ["*.foo {}", "*.foo > * {}"];
        let fail = [reject(
            "*.foo * {}",
            None,
            expected("*.foo *", 1),
            (1, 1, 1, 8),
        )];
        Tester::new(
            RULE_NAME,
            json!([1, { "ignoreAfterCombinators": [">"] }]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn ignore_after_all_combinators() {
        let pass = [
            ".foo {}",
            ".foo * {}",
            ".foo ~ * {}",
            ".foo + * {}",
            ".foo > * {}",
        ];
        let fail = [reject("* {}", None, expected("*", 0), (1, 1, 1, 2))];
        Tester::new(
            RULE_NAME,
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
        Tester::new(RULE_NAME, json!([0]), [], fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn ignore_applies_only_directly_after_a_combinator() {
        Tester::new(
            RULE_NAME,
            json!([0, { "ignoreAfterCombinators": [" ", "~", "+", ">"] }]),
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
            RULE_NAME,
            json!([1, { "ignoreAfterCombinators": ">" }]),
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

    #[test]
    fn less_conditional_rule() {
        Tester::new(
            RULE_NAME,
            json!([0]),
            [".foo when (@mode = huge) {}"],
            [reject(
                "*.foo when (@mode = huge) {}",
                None,
                expected("*.foo", 0),
                (1, 1, 1, 6),
            )],
        )
        .with_custom_syntax("postcss-less")
        .test();
    }
}
