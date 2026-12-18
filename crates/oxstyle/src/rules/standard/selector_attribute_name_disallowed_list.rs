use crate::lint::standard::standard_selector_rule;
use crate::{
    context::LintContext,
    lint::semantic::{AstKind, AstNode},
    rules::CssRule,
    utils::{OptionMatcher, options_matches, parse_primary_option_matchers},
};
use serde_json::Value;

crate::define_oxstyle_rule! {
    /// Specify a list of disallowed attribute names.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/selector-attribute-name-disallowed-list>
    ///
    /// ### What it does
    ///
    /// Reports attribute selectors whose name matches one of the configured
    /// strings or `/regex/` patterns. Only the name is matched, not the
    /// operator or the value. A namespaced name is matched as written, for
    /// example `xml|lang`.
    ///
    /// ### Why is this bad?
    ///
    /// Selecting by some attributes couples styles to markup details, such as
    /// `class` or `data-*` hooks used by scripts, so style guides ban them.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code with `["class", "/^data-/"]`:
    ///
    /// ```css
    /// [class*="col-"] {}
    /// a[data-foo="bar"] {}
    /// ```
    ///
    /// Examples of **correct** code with the same configuration:
    ///
    /// ```css
    /// a[title] {}
    /// a[href$=".pdf"] {}
    /// ```
    "selector-attribute-name-disallowed-list", restriction,
    short_description = "Specify a list of disallowed attribute names.";
    #[derive(Debug, Clone)]
    pub struct SelectorAttributeNameDisallowedList {
        disallowed: Vec<OptionMatcher>,
    }
}

#[must_use]
pub fn rejected_message(name: &str) -> String {
    format!("Disallowed name \"{name}\"")
}

impl CssRule for SelectorAttributeNameDisallowedList {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let primary = primary?;
        matches!(primary, Value::String(_) | Value::Array(_)).then(|| Self {
            disallowed: parse_primary_option_matchers(primary),
        })
    }

    fn run<'a>(&self, node: &AstNode<'a>, ctx: &mut LintContext<'a>) {
        let AstKind::AttributeSelector(attr) = node.kind() else {
            return;
        };
        let span = attr.name.span;
        let Some(name) = ctx.source.get(span.start as usize..span.end as usize) else {
            return;
        };
        if !options_matches(&self.disallowed, name) {
            return;
        }
        if standard_selector_rule(ctx, node).is_some() {
            ctx.report(Self::NAME, span, rejected_message(name));
        }
    }
}

crate::impl_rule_runner!(
    SelectorAttributeNameDisallowedList,
    run = [AttributeSelector]
);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    const RULE_NAME: &str = SelectorAttributeNameDisallowedList::NAME;

    #[test]
    fn array_config() {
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
            RULE_NAME,
            json!(["class", "disabled", "id", "/^data-/"]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn regex_config() {
        Tester::new(
            RULE_NAME,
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
    fn name_is_matched_with_namespace_prefix() {
        Tester::new(
            RULE_NAME,
            json!(["xml|lang"]),
            ["a[lang=\"en\"] { }"],
            [reject(
                "a[xml|lang=\"en\"] { }",
                None,
                rejected_message("xml|lang"),
                (1, 3, 1, 11),
            )],
        )
        .test();
    }

    #[test]
    fn non_standard_selector_is_ignored() {
        Tester::new(
            RULE_NAME,
            json!(["class"]),
            ["%placeholder[class] { }", ".#{$foo}[class] { }"],
            [],
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }

    #[test]
    fn less_conditional_rule() {
        Tester::new(
            RULE_NAME,
            json!(["x"]),
            ["a[y] when (@mode = huge) {}"],
            [reject(
                "a[x] when (@mode = huge) {}",
                None,
                rejected_message("x"),
                (1, 3, 1, 4),
            )],
        )
        .with_custom_syntax("postcss-less")
        .test();
    }
}
