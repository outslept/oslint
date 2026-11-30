use oxc_css_parser::{Span, ast::QualifiedRule};

use crate::{
    context::LintContext,
    rules::Rule,
    utils::{
        OptionMatcher, is_standard_syntax_rule, options_matches, parse_primary_option_matchers,
        selector_pseudos,
    },
};

fn reject_msg(value: &str) -> String {
    format!("Disallowed pseudo-element \"{value}\"")
}

crate::define_stx_lint! {
    /// Allows only listed pseudo-elements in selectors.
    ///
    /// Set to a name or a list of names and `/regex/` patterns, without leading
    /// colons or arguments. Checks double-colon notation only, with case-sensitive
    /// literal name matching. Does not fix violations.
    ///
    /// Example: `a::after {}` is disallowed if only `"before"` is listed.
    "selector-pseudo-element-allowed-list", restriction;
    pub struct SelectorPseudoElementAllowedList {
        allowed: Vec<OptionMatcher>,
    }
}

impl SelectorPseudoElementAllowedList {
    pub fn from_config(primary: &serde_json::Value) -> Self {
        Self {
            allowed: parse_primary_option_matchers(primary),
        }
    }
}

impl Rule for SelectorPseudoElementAllowedList {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn check_qualified_rule<'a>(&self, rule: &'a QualifiedRule<'a>, ctx: &mut LintContext<'a>) {
        let span = rule.selector.span;
        let raw = ctx.slice(span);
        if !raw.contains("::") || !is_standard_syntax_rule(ctx.source, rule) {
            return;
        }
        for (value_start, value_end, name_start, name_end, is_element) in selector_pseudos(raw) {
            if !is_element {
                continue;
            }
            let name = &raw[name_start..name_end];
            if options_matches(&self.allowed, name) {
                continue;
            }
            ctx.report(
                self.name(),
                Span {
                    start: span.start + value_start as u32,
                    end: span.start + value_end as u32,
                },
                reject_msg(&raw[value_start..value_end]),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{Tester, reject, reject_start, reject_warnings};
    use serde_json::json;

    #[test]
    fn default_config() {
        let pass = [
            "a {}",
            "a:hover {}",
            "a::before {}",
            "::selection {}",
            "::-webkit-selection {}",
            "a:not(::selection) {}",
            "a::my-pseudo-element {}",
            "a::MY-other-pseudo-element {}",
            concat!(
                "/* stylelint-disable-next-line selector-pseudo-element-allowed-list */\n",
                "a::after, /* stylelint-disable-next-line selector-pseudo-element-allowed-list */\n",
                "a::after,\n",
                "/* stylelint-disable-next-line selector-pseudo-element-allowed-list */\n",
                "a::after\n",
                "{}"
            ),
        ];

        let fail = [
            reject("a::BEFORE {}", None, reject_msg("::BEFORE"), (1, 2, 1, 10)),
            reject("a::after {}", None, reject_msg("::after"), (1, 2, 1, 9)),
            reject("a::AFTER {}", None, reject_msg("::AFTER"), (1, 2, 1, 9)),
            reject("a,\nb::after {}", None, reject_msg("::after"), (2, 2, 2, 9)),
            reject(
                "a::not-my-pseudo-element {}",
                None,
                reject_msg("::not-my-pseudo-element"),
                (1, 2, 1, 25),
            ),
            reject_warnings(
                concat!(
                    "/* a comment */\n",
                    "a::after, /* a comment */\n",
                    "a::after,\n",
                    "/* a comment */\n",
                    "a::after\n",
                    "{}"
                ),
                None,
                vec![
                    (reject_msg("::after"), (2, 2, 2, 9)),
                    (reject_msg("::after"), (3, 2, 3, 9)),
                    (reject_msg("::after"), (5, 2, 5, 9)),
                ],
            ),
        ];

        Tester::new(
            "selector-pseudo-element-allowed-list",
            json!(["before", "/^(-webkit-)?selection$/", "/^my/i"]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn regex_config() {
        let pass = ["::before {}", "::before-custom {}"];
        let fail = [
            reject_start("a::after {}", None, reject_msg("::after"), (1, 2)),
            reject_start("a::not-before {}", None, reject_msg("::not-before"), (1, 2)),
        ];

        Tester::new(
            "selector-pseudo-element-allowed-list",
            json!("/^before/"),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn vendor_prefix_scss() {
        let pass = ["::-moz-focus-inner {}"];
        let fail = [reject_start(
            "a::focus-inner {}",
            None,
            reject_msg("::focus-inner"),
            (1, 2),
        )];

        Tester::new(
            "selector-pseudo-element-allowed-list",
            json!(["-moz-focus-inner"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }

    #[test]
    fn scss_interpolation() {
        let pass = [
            "::#{$variable} {}",
            "::#{$VARIABLE} {}",
            "a::#{$variable} {}",
        ];
        let fail = [reject_start(
            "a::after {}",
            None,
            reject_msg("::after"),
            (1, 2),
        )];

        Tester::new(
            "selector-pseudo-element-allowed-list",
            json!(["before"]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }
}
