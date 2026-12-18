//! Disallows unmatchable `An+B` selectors (`selector-anb-no-unmatchable`).

use crate::lint::standard::standard_selector_rule;
use crate::{
    context::LintContext,
    lint::semantic::{AstKind, AstNode},
    rules::CssRule,
    utils::{AN_PLUS_B_NOTATION_PSEUDO_CLASSES, AN_PLUS_B_OF_S_NOTATION_PSEUDO_CLASSES},
};
use oxc_css_parser::{
    Span,
    ast::{InterpolableIdent, NthIndex, PseudoClassSelectorArgKind},
};
use serde_json::Value;

crate::define_oxstyle_rule! {
    /// ### What it does
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/selector-anb-no-unmatchable>
    ///
    /// Reports `An+B` formulas in `:nth-*()` pseudo-classes whose `A` and `B`
    /// are both absent or zero (`0`, `0n`, `+0n`, `-0n`, `0n+0`, `0n-0`), so the
    /// pseudo-class can never select an element. An `of <selector-list>` clause
    /// does not change the result.
    ///
    /// ### Why is this bad?
    ///
    /// A rule that cannot select anything is dead code and usually hides a typo.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    ///
    /// ```css
    /// a:nth-child(0) {}
    /// a:nth-child(0n+0) {}
    /// a:nth-child(0 of a) {}
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    ///
    /// ```css
    /// a:nth-child(1) {}
    /// a:nth-child(0n+1) {}
    /// a:nth-child(2n) {}
    /// ```
    "selector-anb-no-unmatchable", correctness, recommended = true,
    short_description = "Disallow unmatchable An+B selectors.";
    #[derive(Debug, Clone)]
    pub struct SelectorAnbNoUnmatchable {}
}

#[must_use]
pub fn rejected_message(pseudo_class: &str) -> String {
    format!("Unmatchable An+B selector \"{pseudo_class}\"")
}

fn is_an_plus_b_pseudo_class(name: &str) -> bool {
    AN_PLUS_B_NOTATION_PSEUDO_CLASSES
        .iter()
        .chain(AN_PLUS_B_OF_S_NOTATION_PSEUDO_CLASSES.iter())
        .any(|known| known.eq_ignore_ascii_case(name))
}

// The parser stores `A` and `B` as integers, so "absent" and `0`/`-0` are the
// same value, which is exactly how stylelint treats them.
fn is_unmatchable(index: &NthIndex<'_>) -> bool {
    match index {
        NthIndex::AnPlusB(anb) => anb.a == 0 && anb.b == 0,
        NthIndex::Integer(number) => number.value == 0.0,
        NthIndex::Odd(_) | NthIndex::Even(_) => false,
    }
}

impl CssRule for SelectorAnbNoUnmatchable {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        (primary?.as_bool() == Some(true)).then_some(Self {})
    }

    fn run<'a>(&self, node: &AstNode<'a>, ctx: &mut LintContext<'a>) {
        let AstKind::SelectorList(list) = node.kind() else {
            return;
        };
        let Some(own) = standard_selector_rule(ctx, node) else {
            return;
        };
        if list.span != own.span {
            return;
        }

        let mut unmatchable: Vec<Span> = Vec::new();
        for descendant in ctx.nodes().descendants(node.id()) {
            let AstKind::PseudoClassSelector(pseudo) = descendant.kind() else {
                continue;
            };
            let InterpolableIdent::Literal(name) = &pseudo.name else {
                continue;
            };
            if !is_an_plus_b_pseudo_class(name.name) {
                continue;
            }
            let Some(arg) = &pseudo.arg else {
                continue;
            };
            let PseudoClassSelectorArgKind::Nth(nth) = &arg.kind else {
                continue;
            };
            if is_unmatchable(&nth.index) {
                unmatchable.push(pseudo.span);
            }
        }

        for span in unmatchable {
            let message = rejected_message(ctx.slice(span));
            ctx.report(Self::NAME, span, message);
        }
    }
}

crate::impl_rule_runner!(SelectorAnbNoUnmatchable, run = [SelectorList]);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{FailCase, Tester, reject, reject_warnings};
    use serde_json::json;

    const RULE_NAME: &str = SelectorAnbNoUnmatchable::NAME;

    #[test]
    fn default_css() {
        let pass = vec![
            "a:nth-child(1) {}",
            "a:nth-child(0n+1) {}",
            "a:nth-child(0n-1) {}",
            "a:nth-child(2n+0) {}",
            "a:nth-child(2n+2) {}",
            "a:nth-child(2n-0) {}",
            "a:nth-child(1 of a) {}",
            "a:nth-last-child(1) {}",
            "a:nth-of-type(1) {}",
            "a:nth-last-of-type(1) {}",
            "a:nth-child(even) {}",
            "/* stylelint-disable-next-line selector-anb-no-unmatchable */\na:nth-child(0), /* stylelint-disable-next-line selector-anb-no-unmatchable */\nb:nth-child(0),\n/* stylelint-disable-next-line selector-anb-no-unmatchable */\nc:nth-child(0)\n{}",
        ];
        let fail = vec![
            reject(
                "a:nth-child(0) {}",
                None,
                rejected_message(":nth-child(0)"),
                (1, 2, 1, 15),
            ),
            reject(
                "a:nth-child(0n) {}",
                None,
                rejected_message(":nth-child(0n)"),
                (1, 2, 1, 16),
            ),
            reject(
                "a:nth-child(+0n) {}",
                None,
                rejected_message(":nth-child(+0n)"),
                (1, 2, 1, 17),
            ),
            reject(
                "a:nth-child(-0n) {}",
                None,
                rejected_message(":nth-child(-0n)"),
                (1, 2, 1, 17),
            ),
            reject(
                "a:nth-child(0n+0) {}",
                None,
                rejected_message(":nth-child(0n+0)"),
                (1, 2, 1, 18),
            ),
            reject(
                "a:nth-child(0n + 0) {}",
                None,
                rejected_message(":nth-child(0n + 0)"),
                (1, 2, 1, 20),
            ),
            reject(
                "a:nth-child(0n-0) {}",
                None,
                rejected_message(":nth-child(0n-0)"),
                (1, 2, 1, 18),
            ),
            reject(
                "a:nth-child(-0n-0) {}",
                None,
                rejected_message(":nth-child(-0n-0)"),
                (1, 2, 1, 19),
            ),
            reject(
                "a:nth-child(0 of a) {}",
                None,
                rejected_message(":nth-child(0 of a)"),
                (1, 2, 1, 20),
            ),
            reject(
                "a:nth-child(0), a:nth-child(1) {}",
                None,
                rejected_message(":nth-child(0)"),
                (1, 2, 1, 15),
            ),
            reject(
                "a:nth-last-child(0) {}",
                None,
                rejected_message(":nth-last-child(0)"),
                (1, 2, 1, 20),
            ),
            reject(
                "a:nth-of-type(0) {}",
                None,
                rejected_message(":nth-of-type(0)"),
                (1, 2, 1, 17),
            ),
            reject(
                "a:nth-last-of-type(0) {}",
                None,
                rejected_message(":nth-last-of-type(0)"),
                (1, 2, 1, 22),
            ),
            reject_warnings(
                "/* a comment */\na:nth-child(0), /* a comment */\nb:nth-child(0),\n/* a comment */\nc:nth-child(0),\nd:nth-child(0 /* a comment */ of a),\n/* a comment */ e:nth-child(0)\n{}",
                None,
                vec![
                    (rejected_message(":nth-child(0)"), (2, 2, 2, 15)),
                    (rejected_message(":nth-child(0)"), (3, 2, 3, 15)),
                    (rejected_message(":nth-child(0)"), (5, 2, 5, 15)),
                    (
                        rejected_message(":nth-child(0 /* a comment */ of a)"),
                        (6, 2, 6, 36),
                    ),
                    (rejected_message(":nth-child(0)"), (7, 18, 7, 31)),
                ],
            ),
        ];
        Tester::new(RULE_NAME, json!(true), pass, fail).test();
    }

    #[test]
    fn nested_selector_after_of_is_checked() {
        let fail = vec![reject(
            "a:nth-child(1 of b:nth-child(0)) {}",
            None,
            rejected_message(":nth-child(0)"),
            (1, 19, 1, 32),
        )];
        Tester::new(RULE_NAME, json!(true), Vec::<&str>::new(), fail).test();
    }

    #[test]
    fn nested_selector_is_reported_once() {
        let fail = vec![reject(
            "a:not(:nth-child(0)) {}",
            None,
            rejected_message(":nth-child(0)"),
            (1, 7, 1, 20),
        )];
        Tester::new(RULE_NAME, json!(true), Vec::<&str>::new(), fail).test();
    }

    #[test]
    fn non_standard_scss_rules_are_skipped() {
        Tester::new(
            RULE_NAME,
            json!(true),
            vec!["%foo:nth-child(0) {}", ".#{$foo}:nth-child(0) {}"],
            Vec::<FailCase>::new(),
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }

    #[test]
    fn less_conditional_rule_is_checked() {
        let fail = vec![reject(
            "a:nth-child(0) when (@mode = huge) {}",
            None,
            rejected_message(":nth-child(0)"),
            (1, 2, 1, 15),
        )];
        Tester::new(RULE_NAME, json!(true), Vec::<&str>::new(), fail)
            .with_custom_syntax("postcss-less")
            .test();
    }

    // stylelint's accept case "CSSTree parse error not flagged".
    #[test]
    fn malformed_an_plus_b_is_not_flagged() {
        Tester::new(
            RULE_NAME,
            json!(true),
            vec!["a:nth-child(3n + - 6) {}"],
            Vec::<FailCase>::new(),
        )
        .test();
    }
}
