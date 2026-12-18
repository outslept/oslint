use crate::lint::standard::standard_selector_rule;
use oxc_css_parser::Span;
use serde_json::Value;

use crate::context::LintContext;
use crate::lint::semantic::{AstKind, AstNode};
use crate::rules::CssRule;
use crate::utils::{PatternMatcher, is_js_whitespace, strip_selector_span};

crate::define_oxstyle_rule! {
    /// Specify a pattern for the selectors of rules nested directly inside another rule.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/selector-nested-pattern>
    ///
    /// ### What it does
    ///
    /// Checks selectors of style rules whose direct parent is another style rule
    /// (`a { b {} }`). Top-level rules and rules directly inside at-rules
    /// (`@media print { a {} }`) are not checked, but a rule nested inside a style rule
    /// is checked wherever that parent lives (`@media print { a { b {} } }`).
    ///
    /// The primary option is a regular expression, either a bare pattern or `/regex/flags`.
    /// By default the whole selector list of the nested rule is matched; with the secondary
    /// option `splitList: true` each selector of the list is matched separately.
    ///
    /// ### Why is this bad?
    ///
    /// Nested selectors that do not follow a convention (for example `&:hover` only)
    /// make nesting hard to read and easy to misuse.
    ///
    /// ### Examples
    ///
    /// With the pattern `^&:(?:hover|focus)$`, the following is reported:
    ///
    /// ```css
    /// .foo { .bar {} }
    /// ```
    ///
    /// The following is accepted:
    ///
    /// ```css
    /// .foo { &:hover {} }
    /// ```
    "selector-nested-pattern", style,
    short_description = "Specify a pattern for the selectors of rules nested within other rules.";
    #[derive(Debug, Clone)]
    pub struct SelectorNestedPattern {
        matcher: PatternMatcher,
        split_list: bool,
    }
}

#[must_use]
pub fn expected_message(selector: &str, pattern: &str) -> String {
    format!("Expected \"{selector}\" to match pattern \"{pattern}\"")
}

impl CssRule for SelectorNestedPattern {
    fn from_configuration(primary: Option<&Value>, secondary: Option<&Value>) -> Option<Self> {
        Some(Self {
            matcher: PatternMatcher::new(primary?.as_str()),
            split_list: secondary
                .and_then(|options| options.get("splitList"))
                .and_then(Value::as_bool)
                .unwrap_or(false),
        })
    }

    fn run<'a>(&self, node: &AstNode<'a>, ctx: &mut LintContext<'a>) {
        let AstKind::SelectorList(own) = node.kind() else {
            return;
        };
        if !is_directly_inside_rule(node, ctx) {
            return;
        }
        let Some(list) = standard_selector_rule(ctx, node) else {
            return;
        };
        // Lists inside `:not()` and friends are not rule selectors.
        if list.span != own.span {
            return;
        }

        let source = ctx.source;
        if self.split_list {
            for selector in list.selectors {
                let (span, text) = strip_selector_span(source, selector.span);
                self.check(text, span, ctx);
            }
        } else {
            let (span, text) = trim_span(source, list.span);
            self.check(text, span, ctx);
        }
    }
}

impl SelectorNestedPattern {
    fn check<'a>(&self, text: &str, span: Span, ctx: &mut LintContext<'a>) {
        if self.matcher.is_match(text) {
            return;
        }
        ctx.report(
            Self::NAME,
            span,
            expected_message(text, &self.matcher.raw_pattern),
        );
    }
}

/// `ruleNode.parent` is a rule: the chain is `SelectorList -> [QualifiedRule] ->
/// SimpleBlock -> QualifiedRule`. The first `QualifiedRule` is absent for Less guarded
/// rules, whose selector list sits directly in the enclosing block.
fn is_directly_inside_rule(node: &AstNode<'_>, ctx: &LintContext<'_>) -> bool {
    let mut kinds = ctx
        .nodes()
        .ancestors(node.id())
        .filter(|ancestor| ancestor.id() != node.id())
        .map(|ancestor| ancestor.kind());

    let mut next = kinds.next();
    if matches!(next, Some(AstKind::QualifiedRule(_))) {
        next = kinds.next();
    }
    if !matches!(next, Some(AstKind::SimpleBlock(_))) {
        return false;
    }
    matches!(kinds.next(), Some(AstKind::QualifiedRule(_)))
}

fn trim_span(source: &str, span: Span) -> (Span, &str) {
    let raw = &source[span.start as usize..span.end as usize];
    let without_start = raw.trim_start_matches(is_js_whitespace);
    let leading = raw.len() - without_start.len();
    let trimmed = without_start.trim_end_matches(is_js_whitespace);
    let start = span.start + leading as u32;
    let end = start + trimmed.len() as u32;
    (Span { start, end }, trimmed)
}

crate::impl_rule_runner!(SelectorNestedPattern, run = [SelectorList]);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{FailCase, Tester, reject, reject_warnings};
    use serde_json::json;

    const RULE_NAME: &str = SelectorNestedPattern::NAME;

    const BASIC_AZ_ACCEPT: &[&str] = &[
        "a {}",
        "a {} b {}",
        "@media print { a {} b {} }",
        "a { B {} }",
        "a { DIV { SPAN {} } }",
        "a {\n\t/* stylelint-disable-next-line selector-nested-pattern */\n\tb /* stylelint-disable-next-line selector-nested-pattern */\n\tb\n\t/* stylelint-disable-next-line selector-nested-pattern */\n\tb\n\t{}\n}",
    ];

    #[test]
    fn basic_az_regex() {
        let pat = "/^[A-Z]+$/";
        let fail = [
            reject("a { b {} }", None, expected_message("b", pat), (1, 5, 1, 6)),
            reject(
                "a {\n\tDIV {\n\t\tspan {}\n\t}\n}",
                None,
                expected_message("span", pat),
                (3, 3, 3, 7),
            ),
            reject(
                "@media print { a { b {} } }",
                None,
                expected_message("b", pat),
                (1, 20, 1, 21),
            ),
            reject_warnings(
                "a { b /* a comment */ b {} }",
                None,
                vec![(expected_message("b /* a comment */ b", pat), (1, 5, 1, 24))],
            ),
        ];
        Tester::new(RULE_NAME, json!([pat]), BASIC_AZ_ACCEPT, fail).test();
    }

    #[test]
    fn basic_az_string() {
        let pat = "^[A-Z]+$";
        let fail = [
            reject("a { b {} }", None, expected_message("b", pat), (1, 5, 1, 6)),
            reject(
                "a {\n\tDIV {\n\t\tspan {}\n\t}\n}",
                None,
                expected_message("span", pat),
                (3, 3, 3, 7),
            ),
            reject(
                "@media print { a { b {} } }",
                None,
                expected_message("b", pat),
                (1, 20, 1, 21),
            ),
        ];
        Tester::new(RULE_NAME, json!([pat]), BASIC_AZ_ACCEPT, fail).test();
    }

    #[test]
    fn hover_or_focus_whole_list() {
        let pat = "^&:(?:hover|focus)$";
        let pass = [
            ".foo { &:hover {} }",
            ".foo { &:focus {} }",
            ".foo { &:hover {} &:focus {} }",
        ];
        let fail = [
            reject(
                ".foo { .bar {} }",
                None,
                expected_message(".bar", pat),
                (1, 8, 1, 12),
            ),
            reject(
                ".foo { .bar:hover {} }",
                None,
                expected_message(".bar:hover", pat),
                (1, 8, 1, 18),
            ),
            reject(
                ".foo { &:hover, &:focus {} }",
                None,
                expected_message("&:hover, &:focus", pat),
                (1, 8, 1, 24),
            ),
        ];
        Tester::new(RULE_NAME, json!([pat]), pass, fail).test();
    }

    #[test]
    fn hover_or_focus_split_list() {
        let pat = "^&:(?:hover|focus)$";
        let pass = [
            ".foo { &:hover {} }",
            ".foo { &:hover, &:focus {} }",
            ".foo {\n\t/* stylelint-disable-next-line selector-nested-pattern */\n\t.bar, /* stylelint-disable-next-line selector-nested-pattern */\n\t.bar,\n\t/* stylelint-disable-next-line selector-nested-pattern */\n\t.bar\n\t{}\n}",
        ];
        let fail = [
            reject(
                ".foo { .bar:hover {} }",
                None,
                expected_message(".bar:hover", pat),
                (1, 8, 1, 18),
            ),
            reject(
                ".foo { .bar:hover, &:focus {} }",
                None,
                expected_message(".bar:hover", pat),
                (1, 8, 1, 18),
            ),
            reject_warnings(
                ".foo {\n\t/* a comment */\n\t.bar, /* a comment */\n\t.bar,\n\t/* a comment */\n\t.bar\n\t{}\n}",
                None,
                vec![
                    (expected_message(".bar", pat), (3, 2, 3, 6)),
                    (expected_message(".bar", pat), (4, 2, 4, 6)),
                    (expected_message(".bar", pat), (6, 2, 6, 6)),
                ],
            ),
        ];
        Tester::new(RULE_NAME, json!([pat, { "splitList": true }]), pass, fail).test();
    }

    #[test]
    fn rule_inside_at_rule_inside_rule_is_not_directly_nested() {
        Tester::new(
            RULE_NAME,
            json!(["^[A-Z]+$"]),
            ["a { @media print { b {} } }"],
            Vec::<FailCase>::new(),
        )
        .test();
    }

    #[test]
    fn every_level_of_rule_nesting_is_checked() {
        Tester::new(
            RULE_NAME,
            json!(["^[A-Z]+$"]),
            Vec::<&str>::new(),
            [reject_warnings(
                "a { b { c {} } }",
                None,
                vec![
                    (expected_message("b", "^[A-Z]+$"), (1, 5, 1, 6)),
                    (expected_message("c", "^[A-Z]+$"), (1, 9, 1, 10)),
                ],
            )],
        )
        .test();
    }

    #[test]
    fn scss_interpolation_is_ignored() {
        Tester::new(
            RULE_NAME,
            json!(["/^[A-Z]+$/"]),
            ["a { &:#{something} {} }"],
            [],
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }

    #[test]
    fn less_conditional_rule() {
        Tester::new(
            RULE_NAME,
            json!(["^[A-Z]+$"]),
            ["a { B when (@mode = huge) {} }"],
            [reject(
                "a { b when (@mode = huge) {} }",
                None,
                expected_message("b", "^[A-Z]+$"),
                (1, 5, 1, 6),
            )],
        )
        .with_custom_syntax("postcss-less")
        .test();
    }
}
