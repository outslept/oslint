//! Specifies the alphabetical order of properties
//! (`order/properties-alphabetical-order`).

use std::borrow::Cow;

use serde_json::Value;

use super::common::{
    ChildKind, Container, PropertySortMode, check_alphabetical_order, collect_containers,
    has_children, normalized_property_name, sort_properties,
};
use crate::{context::LintContext, rules::CssRule};

const NAME: &str = "order/properties-alphabetical-order";

crate::define_oxstyle_rule! {
    /// Specify the alphabetical order of properties within declaration blocks.
    ///
    /// Reference: <https://github.com/hudochenkov/stylelint-order/blob/master/rules/properties-alphabetical-order/README.md>
    ///
    /// ### What it does
    ///
    /// Set the primary option to `true`. Shorthand properties must precede their
    /// longhands and prefixed properties must precede the unprefixed form. Custom
    /// properties and preprocessor variables are ignored.
    ///
    /// ### Why is this bad?
    ///
    /// Alphabetical properties make declaration blocks predictable and easy to scan.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// a {
    /// 	top: 0;
    /// 	color: pink;
    /// }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// a {
    /// 	color: pink;
    /// 	top: 0;
    /// }
    /// ```
    "order/properties-alphabetical-order", style, fix = fix;
    #[derive(Debug, Clone)]
    pub struct PropertiesAlphabeticalOrder;
}

impl CssRule for PropertiesAlphabeticalOrder {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        (primary?.as_bool() == Some(true)).then_some(Self)
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let containers = collect_containers(ctx);
        for container in &containers {
            check_container(container, ctx);
        }
    }
}

crate::impl_rule_runner!(PropertiesAlphabeticalOrder, run_once);

fn check_container<'a>(container: &Container<'a>, ctx: &mut LintContext<'_>) {
    if !has_children(container) {
        return;
    }
    let mut previous: Option<(&'a str, Cow<'a, str>)> = None;
    let mut cached_inner: Option<Option<String>> = None;
    for child in &container.children {
        let ChildKind::Declaration {
            prop,
            is_custom: false,
            is_standard: true,
            ..
        } = child.kind
        else {
            continue;
        };
        let unprefixed: Cow<'a, str> = normalized_property_name(prop);
        if let Some((previous_name, previous_unprefixed)) = &previous
            && !check_alphabetical_order(
                previous_name,
                previous_unprefixed.as_ref(),
                prop,
                unprefixed.as_ref(),
            )
        {
            let fix = cached_inner
                .get_or_insert_with(|| sort_properties(container, PropertySortMode::Alphabetical))
                .clone()
                .map(|inner| container.fix_inner(inner));
            ctx.report_with_fix(
                NAME,
                child.report_span,
                expected_message(prop, previous_name),
                fix,
            );
        }
        previous = Some((prop, unprefixed));
    }
}

#[must_use]
pub fn expected_message(first: &str, second: &str) -> String {
    format!("Expected {first} to come before {second}")
}

#[cfg(test)]
mod tests {
    use super::expected_message;
    use crate::tester::{Tester, reject_message};
    use serde_json::json;

    const NAME: &str = "order/properties-alphabetical-order";

    #[test]
    fn stylelint_order_basic() {
        let pass = [
            "a { color: pink; }",
            "a { color: pink; color: red; }",
            "a { color: pink; top: 0; }",
            "a { border: 1px solid pink; border-left-width: 0; }",
            "a { color: pink; top: 0; transform: scale(1); }",
            "a { border-color: transparent; border-bottom-color: pink; }",
            "a { -moz-transform: scale(1); -webkit-transform: scale(1); transform: scale(1); }",
            "a { color: pink; -webkit-font-smoothing: antialiased; top: 0; }",
            "a { color: red; width: 0; &:hover { color: red; top: 0; } }",
            "a { align: center; Border-width: 1px; Border-top-width: 2px; color: red; }",
        ];
        let fail = [
            reject_message(
                "a { top: 0; color: pink; }",
                Some("a { color: pink; top: 0; }"),
                expected_message("color", "top"),
            ),
            reject_message(
                "a { color: pink; transform: scale(1); top: 0; }",
                Some("a { color: pink; top: 0; transform: scale(1); }"),
                expected_message("top", "transform"),
            ),
            reject_message(
                "a { border-bottom-color: pink; border-color: transparent; }",
                Some("a { border-color: transparent; border-bottom-color: pink; }"),
                expected_message("border-color", "border-bottom-color"),
            ),
            reject_message(
                "a { color: pink; top: 0; -moz-transform: scale(1); transform: scale(1); -webkit-transform: scale(1); }",
                Some(
                    "a { color: pink; top: 0; -moz-transform: scale(1); -webkit-transform: scale(1); transform: scale(1); }",
                ),
                expected_message("-webkit-transform", "transform"),
            ),
            reject_message(
                "a { -webkit-font-smoothing: antialiased; color: pink;  top: 0; }",
                Some("a { color: pink; -webkit-font-smoothing: antialiased;  top: 0; }"),
                expected_message("color", "-webkit-font-smoothing"),
            ),
            reject_message(
                "a { &:hover { top: 0; color: red; }  }",
                Some("a { &:hover { color: red; top: 0; }  }"),
                expected_message("color", "top"),
            ),
            reject_message(
                "a { align: center; Border-top-width: 2px; Border-width: 1px; color: red; }",
                Some("a { align: center; Border-width: 1px; Border-top-width: 2px; color: red; }"),
                expected_message("Border-width", "Border-top-width"),
            ),
        ];
        Tester::new(NAME, json!(true), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn ignores_variables_and_custom_properties() {
        let pass = [
            "a { $scss: 0; $a: 0; alpha: 0; }",
            "a { --custom-property: 0; --another: 0; alpha: 0; }",
            "a { font-size: 1px; -moz-osx-font-smoothing: grayscale; -webkit-font-smoothing: antialiased; font-weight: bold; }",
        ];
        Tester::new(NAME, json!(true), pass, [])
            .with_custom_syntax("postcss-scss")
            .test();
    }
}
