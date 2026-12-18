use crate::lint::standard::standard_selector_rule;
use oxc_css_parser::Span;
use oxc_css_parser::ast::{CombinatorKind, ComplexSelectorChild};
use serde_json::Value;

use crate::context::LintContext;
use crate::lint::semantic::{AstKind, AstNode};
use crate::rules::CssRule;
use crate::utils::is_js_whitespace;

crate::define_oxstyle_rule! {
    /// Specify a list of disallowed selector combinators.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/selector-combinator-disallowed-list>
    ///
    /// ### What it does
    ///
    /// Reports every combinator that appears in the configured list. The primary option
    /// is a combinator or an array of combinators; use `" "` for the descendant
    /// combinator (it also covers whitespace written as tabs or newlines).
    ///
    /// Leading and trailing combinators of a selector (`> a {}`, `:has(> a)`) and
    /// reference combinators such as `/for/` are not combinators in the standard
    /// sense and are ignored.
    ///
    /// ### Why is this bad?
    ///
    /// Some codebases forbid specific combinators to keep selectors cheap to match
    /// or to avoid tight coupling to the document structure.
    ///
    /// ### Examples
    ///
    /// With `[">", " "]`, the following is reported:
    ///
    /// ```css
    /// a > b {}
    /// a b {}
    /// ```
    ///
    /// The following is accepted:
    ///
    /// ```css
    /// a + b {}
    /// a:has(> b) {}
    /// ```
    "selector-combinator-disallowed-list", restriction,
    short_description = "Specify a list of disallowed selector combinators.";
    #[derive(Debug, Clone)]
    pub struct SelectorCombinatorDisallowedList {
        disallowed: Vec<String>,
    }
}

#[must_use]
pub fn rejected_message(combinator: &str) -> String {
    format!("Disallowed combinator \"{combinator}\"")
}

impl CssRule for SelectorCombinatorDisallowedList {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let disallowed = match primary? {
            Value::String(s) => vec![s.clone()],
            Value::Array(items) => items
                .iter()
                .filter_map(|v| v.as_str().map(String::from))
                .collect(),
            _ => return None,
        };
        Some(Self { disallowed })
    }

    fn run<'a>(&self, node: &AstNode<'a>, ctx: &mut LintContext<'a>) {
        let AstKind::Combinator(combinator) = node.kind() else {
            return;
        };
        if matches!(combinator.kind, CombinatorKind::Slashed) {
            return;
        }
        if is_edge_of_selector(node, combinator.span, ctx) {
            return;
        }
        if standard_selector_rule(ctx, node).is_none() {
            return;
        }

        let source = ctx.source;
        let raw = &source[combinator.span.start as usize..combinator.span.end as usize];

        // The reported range must cover only the combinator itself, even if the
        // parser's span includes surrounding whitespace.
        let (value, span) = if matches!(combinator.kind, CombinatorKind::Descendant) {
            (" ", combinator.span)
        } else {
            let value = raw.trim_matches(is_js_whitespace);
            if value.is_empty() {
                (" ", combinator.span)
            } else {
                let lead = raw.len() - raw.trim_start_matches(is_js_whitespace).len();
                let start = combinator.span.start + lead as u32;
                let end = start + value.len() as u32;
                (value, Span { start, end })
            }
        };

        if !self.disallowed.iter().any(|d| d == value) {
            return;
        }
        ctx.report(Self::NAME, span, rejected_message(value));
    }
}

/// `isStandardSyntaxCombinator`: a combinator that is the first or last node of its
/// container has nothing to combine, so it is not reported.
fn is_edge_of_selector(node: &AstNode<'_>, span: Span, ctx: &LintContext<'_>) -> bool {
    match ctx.nodes().parent_kind(node.id()) {
        Some(AstKind::ComplexSelector(complex)) => {
            let is_this = |child: Option<&ComplexSelectorChild<'_>>| matches!(child, Some(ComplexSelectorChild::Combinator(c)) if c.span == span);
            is_this(complex.children.first()) || is_this(complex.children.last())
        }
        Some(AstKind::RelativeSelector(_)) => true,
        _ => false,
    }
}

crate::impl_rule_runner!(SelectorCombinatorDisallowedList, run = [Combinator]);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{FailCase, Tester, reject, reject_warnings};
    use serde_json::json;

    const RULE_NAME: &str = SelectorCombinatorDisallowedList::NAME;

    #[test]
    fn array_config() {
        let pass = vec![
            "a {}",
            "a, b {}",
            "a /for/ b {}",
            "a + b {}",
            "a:not(b ~ c) {}",
            "/* stylelint-disable-next-line selector-combinator-disallowed-list */\na + b, /* stylelint-disable-next-line selector-combinator-disallowed-list */\na + b,\n/* stylelint-disable-next-line selector-combinator-disallowed-list */\na + b\n{}",
        ];
        let fail = vec![
            reject("a b {}", None, rejected_message(" "), (1, 2, 1, 3)),
            reject("a\tb {}", None, rejected_message(" "), (1, 2, 1, 3)),
            reject("a\n\tb {}", None, rejected_message(" "), (1, 2, 2, 2)),
            reject("a,\nb c {}", None, rejected_message(" "), (2, 2, 2, 3)),
            reject(
                "a:not(b > c) {}",
                None,
                rejected_message(">"),
                (1, 9, 1, 10),
            ),
            reject("a > b {}", None, rejected_message(">"), (1, 3, 1, 4)),
            reject_warnings(
                "/* a comment */\na > b, /* a comment */\na > b,\n/* a comment */\na > b\n{}",
                None,
                vec![
                    (rejected_message(">"), (2, 3, 2, 4)),
                    (rejected_message(">"), (3, 3, 3, 4)),
                    (rejected_message(">"), (5, 3, 5, 4)),
                ],
            ),
        ];
        Tester::new(RULE_NAME, json!([">", " "]), &pass, &fail).test();
    }

    #[test]
    fn string_config() {
        Tester::new(
            RULE_NAME,
            json!(">"),
            ["a {}"],
            [reject(
                "a > b {}",
                None,
                rejected_message(">"),
                (1, 3, 1, 4),
            )],
        )
        .test();
    }

    #[test]
    fn leading_and_trailing_combinators_are_ignored() {
        let pass = vec!["> a {}", "a > {}", "a:has(> b) {}"];
        let fail = vec![reject(
            "a:has(> b > c) {}",
            None,
            rejected_message(">"),
            (1, 11, 1, 12),
        )];
        Tester::new(RULE_NAME, json!(">"), &pass, &fail).test();
    }

    #[test]
    fn less_conditional_rule() {
        Tester::new(
            RULE_NAME,
            json!(">"),
            ["a + b when (@mode = huge) {}"],
            [reject(
                "a > b when (@mode = huge) {}",
                None,
                rejected_message(">"),
                (1, 3, 1, 4),
            )],
        )
        .with_custom_syntax("postcss-less")
        .test();
    }

    #[test]
    fn no_fail_cases_compile_check() {
        Tester::new(RULE_NAME, json!(">"), ["a {}"], Vec::<FailCase>::new()).test();
    }
}
