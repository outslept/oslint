//! Disallows specified attribute names in attribute selectors (`selector-attribute-name-disallowed-list`).

use oxc_css_parser::ast::QualifiedRule;

use crate::{
    context::LintContext,
    rules::Rule,
    utils::{
        OptionMatcher, for_each_selector_attribute_name, options_matches,
        parse_primary_option_matchers,
    },
};

/// Formats the diagnostic message when a disallowed attribute name is used.
#[must_use]
pub fn rejected_message(name: &str) -> String {
    format!("Disallowed name \"{name}\"")
}

crate::define_stx_lint! {
    /// Disallows attribute selectors by attribute name.
    ///
    /// Set to a name or a list of names and `/regex/` patterns. Matches the name, not
    /// the operator or value. Does not fix violations.
    ///
    /// Example: `a[data-auto] {}` is disallowed by `/^data-/`.
    "selector-attribute-name-disallowed-list", restriction;

    #[derive(Debug, Default, Clone)]
    pub struct SelectorAttributeNameDisallowedList {
        /// Compiled string or regex matchers for disallowed attribute names.
        disallowed: Vec<OptionMatcher>,
    }
}

impl SelectorAttributeNameDisallowedList {
    /// Creates a new rule instance from the primary configuration value.
    #[must_use]
    pub fn from_config(primary: &serde_json::Value) -> Self {
        Self {
            disallowed: parse_primary_option_matchers(primary),
        }
    }
}

impl Rule for SelectorAttributeNameDisallowedList {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn check_qualified_rule<'a>(&self, rule: &'a QualifiedRule<'a>, ctx: &mut LintContext<'a>) {
        let raw = ctx.slice(rule.selector.span);
        for_each_selector_attribute_name(raw, rule.selector.span.start, |name, span| {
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
    fn stylelint_default_config() {
        let pass = [
            "a[title] { }",
            "a[target=\"_blank\"] { }",
            "a[href$=\".pdf\"] { }",
            "div[lang~=\"en-us\"] { }",
            "/* stylelint-disable-next-line selector-attribute-name-disallowed-list */\ndiv[class*=\"foo\"], /* stylelint-disable-next-line selector-attribute-name-disallowed-list */\ndiv[id*=\"foo\"],\n/* stylelint-disable-next-line selector-attribute-name-disallowed-list */\ndiv[data-foo*=\"foo\"]\n{ color: red; }",
        ];
        let fail = [
            reject(
                "[class*=\"foo\"] { }",
                None,
                rejected_message("class"),
                (1, 2, 1, 7),
            ),
            reject(
                "[ class*=\"foo\" ] { }",
                None,
                rejected_message("class"),
                (1, 3, 1, 8),
            ),
            reject(
                "[class *= \"foo\"] { }",
                None,
                rejected_message("class"),
                (1, 2, 1, 7),
            ),
            reject(
                "[disabled] { }",
                None,
                rejected_message("disabled"),
                (1, 2, 1, 10),
            ),
            reject(
                "[id~=\"bar\"] { }",
                None,
                rejected_message("id"),
                (1, 2, 1, 4),
            ),
            reject(
                "[data-foo*=\"bar\"] { }",
                None,
                rejected_message("data-foo"),
                (1, 2, 1, 10),
            ),
            reject(
                "[ data-foo *= \"bar\" ] { }",
                None,
                rejected_message("data-foo"),
                (1, 3, 1, 11),
            ),
            reject_warnings(
                "/* a comment */\ndiv[class*=\"foo\"], /* a comment */\ndiv[id*=\"foo\"],\n/* a comment */\ndiv[data-foo*=\"foo\"]\n{ color: red; }",
                None,
                vec![
                    (rejected_message("class"), (2, 5, 2, 10)),
                    (rejected_message("id"), (3, 5, 3, 7)),
                    (rejected_message("data-foo"), (5, 5, 5, 13)),
                ],
            ),
        ];
        Tester::new(
            "selector-attribute-name-disallowed-list",
            json!(["class", "disabled", "id", "/^data-/"]),
            pass,
            fail,
        )
        .test();

        Tester::new(
            "selector-attribute-name-disallowed-list",
            json!("/^data-/"),
            ["a[title] { }"],
            [reject(
                "a[data-foo=\"bar\"] { }",
                None,
                rejected_message("data-foo"),
                (1, 3, 1, 11),
            )],
        )
        .test();
    }

    #[test]
    fn namespaces_comments_utf8_and_non_standard_rules() {
        let pass = ["a[lang|=\"en\"] { }", "a[\\f00] { }"];
        let fail = [
            reject(
                "a[xml|lang=\"en\"] { }",
                None,
                rejected_message("xml|lang"),
                (1, 3, 1, 11),
            ),
            reject(
                "a[/* comment */class/* comment */=\"foo\"] { }",
                None,
                rejected_message("class"),
                (1, 16, 1, 21),
            ),
            reject(
                "a[data-\\абв=\"1\"] { }",
                None,
                rejected_message("data-\\абв"),
                (1, 3, 1, 12),
            ),
        ];
        Tester::new(
            "selector-attribute-name-disallowed-list",
            json!(["class", "xml|lang", "/^data-/"]),
            pass,
            fail,
        )
        .test();

        Tester::new(
            "selector-attribute-name-disallowed-list",
            json!(["class"]),
            ["%placeholder[class] { }", ".#{$foo}[class] { }"],
            [],
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }
}
