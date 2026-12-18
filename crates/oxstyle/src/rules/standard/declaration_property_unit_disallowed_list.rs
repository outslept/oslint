//! Specifies a list of disallowed units for a declaration property
//! (`declaration-property-unit-disallowed-list`).

use serde_json::Value;

use crate::{
    context::LintContext,
    lint::semantic::{AstKind, AstNode},
    rules::CssRule,
    utils::{OptionMatcher, for_each_declaration_property_unit, parse_property_unit_entries},
};

crate::define_oxstyle_rule! {
    /// Disallows specified units in declarations for configured properties.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/declaration-property-unit-disallowed-list>
    ///
    /// ### What it does
    ///
    /// The primary option maps property names or `/regex/` patterns to a unit
    /// or an array of units. The first matching entry applies. Units are
    /// case-insensitive; use `"%"` for percentages. Unitless numbers and
    /// `url()` arguments are not checked.
    ///
    /// With `{"font-size": "px"}`:
    ///
    /// ```css
    /// a { font-size: 1.2rem; } /* passes */
    /// a { font-size: 12px; } /* reported */
    /// ```
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to enforce a convention. For example, disallow `px` for `font-size`, so
    /// that text scales with your users' settings; `s` for `/^(transition|animation)/`, so that
    /// every duration is in `ms`.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// a { font-size: 1em; }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// a { font-size: 1.2rem; }
    /// ```
    "declaration-property-unit-disallowed-list", restriction,
    short_description = "Specify a list of disallowed units for a declaration property";

    #[derive(Debug, Default, Clone)]
    pub struct DeclarationPropertyUnitDisallowedList {
        /// Ordered list of property matchers and their lowercase disallowed units.
        entries: Vec<(OptionMatcher, Vec<String>)>,
    }
}

impl DeclarationPropertyUnitDisallowedList {
    /// Creates a rule instance from the primary configuration option.
    #[must_use]
    pub fn from_config(primary: &Value) -> Option<Self> {
        Some(Self {
            entries: parse_property_unit_entries(primary)?,
        })
    }
}

/// Formats the diagnostic message when a disallowed unit is used for a property.
#[must_use]
pub fn rejected_message(property: &str, unit: &str) -> String {
    format!("Disallowed unit \"{unit}\" for property \"{property}\"")
}

impl CssRule for DeclarationPropertyUnitDisallowedList {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        Self::from_config(primary?)
    }

    fn run<'a>(&self, node: &AstNode<'a>, ctx: &mut LintContext<'a>) {
        let AstKind::Declaration(decl) = node.kind() else {
            return;
        };
        for_each_declaration_property_unit(
            ctx.source,
            decl,
            &self.entries,
            /* ignore_inside_function */ false,
            |prop, disallowed, unit, span| {
                if disallowed.iter().any(|u| u.eq_ignore_ascii_case(unit)) {
                    ctx.report(Self::NAME, span, rejected_message(prop, unit));
                }
            },
        );
    }
}

crate::impl_rule_runner!(DeclarationPropertyUnitDisallowedList, run = [Declaration]);

#[cfg(test)]
mod tests {
    use super::rejected_message;
    use crate::tester::{Tester, reject, reject_message};
    use serde_json::json;

    const RULE_NAME: &str = "declaration-property-unit-disallowed-list";

    #[test]
    fn default_config() {
        let pass = [
            "a { color: pink; }",
            "a { top: 0; }",
            "a { color: #000; }",
            "a { margin: 0 0 0 0 }",
            "a { margin: 0 10px 5rem 2in; }",
            "a { margin: 0 10pX 5rem 2in; }",
            "a { margin: 0 10PX 5rem 2in; }",
            "a { background-position: top right, 1em 5vh; }",
            "a { margin: calc(30vh - 10vh); }",
            "a { animation: animation-name 300ms ease; }",
            "a { -webkit-animation: animation-name 300ms ease; }",
            "a { animation-duration: 3s; }",
            "a { -webkit-animation-duration: 3s; }",
            "a { font-size: /* 100px */ 1.2rem; }",
            "a::before { font-size: \"10px\"}",
            "a { font-size: $fs10px; }",
            "a { font-size: --some-fs-10px; }",
        ];
        let fail = [
            reject(
                "a { font-size: 12px; }",
                None,
                rejected_message("font-size", "px"),
                (1, 16, 1, 20),
            ),
            reject(
                "a { font-size: 12pX; }",
                None,
                rejected_message("font-size", "pX"),
                (1, 16, 1, 20),
            ),
            reject(
                "a { font-size: 12PX; }",
                None,
                rejected_message("font-size", "PX"),
                (1, 16, 1, 20),
            ),
            reject(
                "a { margin: 10px 0 5em; }",
                None,
                rejected_message("margin", "em"),
                (1, 20, 1, 23),
            ),
            reject(
                "a { background-position: 0 10%; }",
                None,
                rejected_message("background-position", "%"),
                (1, 28, 1, 31),
            ),
            reject(
                "a { background-position: top right, 0 10%; }",
                None,
                rejected_message("background-position", "%"),
                (1, 39, 1, 42),
            ),
            reject(
                "a { margin: calc(10vh - 10em); }",
                None,
                rejected_message("margin", "em"),
                (1, 25, 1, 29),
            ),
            reject(
                "a { animation: foo 3s; }",
                None,
                rejected_message("animation", "s"),
                (1, 20, 1, 22),
            ),
            reject(
                "a { -webkit-animation: foo 3s; }",
                None,
                rejected_message("-webkit-animation", "s"),
                (1, 28, 1, 30),
            ),
        ];
        Tester::new(
            RULE_NAME,
            json!([{
                "font-size": ["px", "em"],
                "margin": "em",
                "background-position": ["%"],
                "/^(-webkit-)?animation$/": ["s"],
            }]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn animation_units() {
        let pass = [
            "a { animation: animation-name 300ms ease; }",
            "a { -webkit-animation: animation-name 300ms ease; }",
            "a { animation-duration: 300ms; }",
            "a { -webkit-animation-duration: 300ms; }",
        ];
        let fail = [
            reject_message(
                "a { animation: animation-name 3s ease; }",
                None,
                rejected_message("animation", "s"),
            ),
            reject_message(
                "a { -webkit-animation: animation-name 3s ease; }",
                None,
                rejected_message("-webkit-animation", "s"),
            ),
            reject_message(
                "a { animation-duration: 3s; }",
                None,
                rejected_message("animation-duration", "s"),
            ),
            reject_message(
                "a { -webkit-animation-duration: 3s; }",
                None,
                rejected_message("-webkit-animation-duration", "s"),
            ),
        ];
        Tester::new(
            RULE_NAME,
            json!([{
                "/^(-webkit-)?animation/": ["s"],
            }]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn urls_nested_parens_and_hack_units() {
        let pass = [
            "a { background: url(https://example.com/100px/20em.png) 1rem 2rem; }",
            "a { background: url(\"https://example.com/100px.png\") 1rem 2rem; }",
            "a { font-size: 1.2rem\\9; }",
            "a { line-height: 1.5; }",
        ];
        let fail = [
            reject(
                "a { font-size: 12px\\9; }",
                None,
                rejected_message("font-size", "px"),
                (1, 16, 1, 22),
            ),
            reject(
                "a { font-size: calc((1rem + 12px) * 2); }",
                None,
                rejected_message("font-size", "px"),
                (1, 29, 1, 33),
            ),
            reject(
                "a { background: url(https://example.com/100px.png) 10px 2rem; }",
                None,
                rejected_message("background", "px"),
                (1, 52, 1, 56),
            ),
        ];
        Tester::new(
            RULE_NAME,
            json!([{
                "font-size": ["px"],
                "background": ["px"],
                "line-height": [],
            }]),
            pass,
            fail,
        )
        .test();
    }
}
