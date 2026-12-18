//! Specify single or double colon notation for applicable pseudo-elements.
use crate::context::LintContext;
use crate::diagnostic::Fix;
use crate::lint::semantic::{AstKind, AstNode};
use crate::lint::standard::standard_selector_rule;
use crate::rules::CssRule;
use crate::utils::{LEVEL_ONE_AND_TWO_PSEUDO_ELEMENTS, in_set_ignore_case};
use oxc_css_parser::{Span, ast::InterpolableIdent};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColonNotationMode {
    Single,
    Double,
}

crate::define_oxstyle_rule! {
    /// Specify single or double colon notation for applicable pseudo-elements.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/selector-pseudo-element-colon-notation>
    ///
    /// ### What it does
    ///
    /// Reports the legacy pseudo-elements `before`, `after`, `first-line` and
    /// `first-letter` written with the wrong number of colons. The primary option
    /// is `"double"` or `"single"`. Other pseudo-elements are never reported,
    /// because they only exist in the double-colon form. Auto-fix changes the
    /// colon count without changing the name.
    ///
    /// ### Why is this bad?
    ///
    /// CSS3 introduced `::` to tell pseudo-elements from pseudo-classes. Mixing
    /// both notations in one code base makes selectors harder to read.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for `"double"`:
    ///
    /// ```css
    /// a:before { color: pink; }
    /// ```
    ///
    /// Examples of **correct** code for `"double"`:
    ///
    /// ```css
    /// a::before { color: pink; }
    /// ```
    "selector-pseudo-element-colon-notation", style, fix = fix,
    short_description = "Specify single or double colon notation for applicable pseudo-elements.";
    #[derive(Debug, Clone)]
    pub struct SelectorPseudoElementColonNotation {
        mode: ColonNotationMode,
    }
}

pub fn expected_message(mode: &str) -> String {
    format!("Expected {mode} colon pseudo-element notation")
}

fn is_level_one_or_two(name: &InterpolableIdent<'_>, source: &str) -> bool {
    matches!(
        name,
        InterpolableIdent::Literal(ident)
            if in_set_ignore_case(LEVEL_ONE_AND_TWO_PSEUDO_ELEMENTS, ident.span.slice(source))
    )
}

impl CssRule for SelectorPseudoElementColonNotation {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let mode = match primary?.as_str()? {
            "single" => ColonNotationMode::Single,
            "double" => ColonNotationMode::Double,
            _ => return None,
        };
        Some(Self { mode })
    }

    fn run<'a>(&self, node: &AstNode<'a>, ctx: &mut LintContext<'a>) {
        let AstKind::SelectorList(own) = node.kind() else {
            return;
        };
        if !ctx.slice(own.span).contains(':') {
            return;
        }
        // Lists nested in `:not()` and the like are covered by the walk below.
        let Some(list) = standard_selector_rule(ctx, node) else {
            return;
        };
        if list.span != own.span {
            return;
        }
        // The legacy pseudo-elements written with a single colon are parsed as
        // pseudo-classes, so both node kinds are looked at.
        let colons: Vec<Span> = ctx
            .nodes()
            .descendants(node.id())
            .filter_map(|inner| {
                let (start, len) = match (self.mode, inner.kind()) {
                    (ColonNotationMode::Double, AstKind::PseudoClassSelector(pseudo))
                        if is_level_one_or_two(&pseudo.name, ctx.source) =>
                    {
                        (pseudo.span.start, 1)
                    }
                    (ColonNotationMode::Single, AstKind::PseudoElementSelector(pseudo))
                        if is_level_one_or_two(&pseudo.name, ctx.source) =>
                    {
                        (pseudo.span.start, 2)
                    }
                    _ => return None,
                };
                Some(Span {
                    start,
                    end: start + len,
                })
            })
            .collect();

        // One fix per rule: the edits would overlap in the rule selector otherwise.
        // A suppressed pseudo-element must not take it, the report is dropped anyway.
        let mut fix_available = true;
        for colon in colons {
            let (line, _) = ctx.line_index.line_col(ctx.source, colon.start);
            if ctx.disables.is_suppressed(Self::NAME, line) {
                continue;
            }
            let (mode_name, edit) = match self.mode {
                ColonNotationMode::Double => ("double", (colon, "::")),
                ColonNotationMode::Single => (
                    "single",
                    (
                        Span {
                            start: colon.start + 1,
                            end: colon.end,
                        },
                        "",
                    ),
                ),
            };
            let fix = fix_available.then(|| Fix::single(edit.0, edit.1.to_string()));
            fix_available = false;
            ctx.report_with_fix(Self::NAME, colon, expected_message(mode_name), fix);
        }
    }
}

crate::impl_rule_runner!(SelectorPseudoElementColonNotation, run = [SelectorList]);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    const RULE_NAME: &str = SelectorPseudoElementColonNotation::NAME;

    #[test]
    fn single_colon() {
        let pass = [
            "a { color: pink; }",
            "a:before { color: pink; }",
            "a:after { color: pink; }",
            "a:first-letter { color: pink; }",
            "a:first-line { color: pink; }",
            "a:before, a[data-before='before'] { color: pink; }",
            "::selection { color: pink; }",
            "a::spelling-error { color: pink; }",
            "a::grammar-error { color: pink; }",
            "li::marker { font-variant-numeric: tabular-nums; }",
            "input::placeholder { color: pink; }",
            concat!(
                "/* stylelint-disable-next-line selector-pseudo-element-colon-notation */\n",
                "a::after, /* stylelint-disable-next-line selector-pseudo-element-colon-notation */\n",
                "a::after,\n",
                "/* stylelint-disable-next-line selector-pseudo-element-colon-notation */\n",
                "a::after\n",
                "{}"
            ),
        ];
        let msg = expected_message("single");
        let fail = [
            reject(
                "a::before { color: pink; }",
                Some("a:before { color: pink; }"),
                &msg,
                (1, 2, 1, 4),
            )
            .with_edit_info(0, (2, 3, "")),
            reject(
                "a::bEfOrE { color: pink; }",
                Some("a:bEfOrE { color: pink; }"),
                &msg,
                (1, 2, 1, 4),
            )
            .with_edit_info(0, (2, 3, "")),
            reject(
                "a::BEFORE { color: pink; }",
                Some("a:BEFORE { color: pink; }"),
                &msg,
                (1, 2, 1, 4),
            )
            .with_edit_info(0, (2, 3, "")),
            reject(
                "a::after { color: pink; }",
                Some("a:after { color: pink; }"),
                &msg,
                (1, 2, 1, 4),
            )
            .with_edit_info(0, (2, 3, "")),
            reject(
                "a::first-line { color: pink; }",
                Some("a:first-line { color: pink; }"),
                &msg,
                (1, 2, 1, 4),
            )
            .with_edit_info(0, (2, 3, "")),
            reject(
                "a::first-letter { color: pink; }",
                Some("a:first-letter { color: pink; }"),
                &msg,
                (1, 2, 1, 4),
            )
            .with_edit_info(0, (2, 3, "")),
            reject_warnings(
                "a::before, a::after, a::first-letter { color: pink; }",
                Some("a:before, a:after, a:first-letter { color: pink; }"),
                vec![
                    (msg.clone(), (1, 2, 1, 4)),
                    (msg.clone(), (1, 13, 1, 15)),
                    (msg.clone(), (1, 23, 1, 25)),
                ],
            )
            .with_edit_info(0, (2, 3, "")),
            reject_warnings(
                concat!(
                    "/* a comment */\n",
                    "a::after, /* a comment */\n",
                    "a::after,\n",
                    "/* a comment */\n",
                    "a::after\n",
                    "{}"
                ),
                Some(concat!(
                    "/* a comment */\n",
                    "a:after, /* a comment */\n",
                    "a:after,\n",
                    "/* a comment */\n",
                    "a:after\n",
                    "{}"
                )),
                vec![
                    (msg.clone(), (2, 2, 2, 4)),
                    (msg.clone(), (3, 2, 3, 4)),
                    (msg.clone(), (5, 2, 5, 4)),
                ],
            )
            .with_edit_info(0, (18, 19, "")),
        ];
        Tester::new(RULE_NAME, json!("single"), pass, fail)
            .with_fix(true)
            .with_compute_edit_info(true)
            .test();
    }

    #[test]
    fn double_colon() {
        let pass = [
            "a { color: pink; }",
            "a::before { color: pink; }",
            "a::after { color: pink; }",
            "a::first-letter { color: pink; }",
            "a::first-line { color: pink; }",
            "a::before, a[data-before='before'] { color: pink; }",
            "::selection { color: pink; }",
            "a::spelling-error { color: pink; }",
            "a::grammar-error { color: pink; }",
            "li::marker { font-variant-numeric: tabular-nums; }",
            "input::placeholder { color: pink; }",
        ];
        let msg = expected_message("double");
        let fail = [
            reject(
                "a:before { color: pink; }",
                Some("a::before { color: pink; }"),
                &msg,
                (1, 2, 1, 3),
            )
            .with_edit_info(0, (1, 2, "::")),
            reject(
                "a:after { color: pink; }",
                Some("a::after { color: pink; }"),
                &msg,
                (1, 2, 1, 3),
            )
            .with_edit_info(0, (1, 2, "::")),
            reject(
                "a:first-line { color: pink; }",
                Some("a::first-line { color: pink; }"),
                &msg,
                (1, 2, 1, 3),
            )
            .with_edit_info(0, (1, 2, "::")),
            reject(
                "a:first-letter { color: pink; }",
                Some("a::first-letter { color: pink; }"),
                &msg,
                (1, 2, 1, 3),
            )
            .with_edit_info(0, (1, 2, "::")),
            reject_warnings(
                "a:before, a:after, a:first-letter { color: pink; }",
                Some("a::before, a::after, a::first-letter { color: pink; }"),
                vec![
                    (msg.clone(), (1, 2, 1, 3)),
                    (msg.clone(), (1, 12, 1, 13)),
                    (msg.clone(), (1, 21, 1, 22)),
                ],
            )
            .with_edit_info(0, (1, 2, "::")),
        ];
        Tester::new(RULE_NAME, json!("double"), pass, fail)
            .with_fix(true)
            .with_compute_edit_info(true)
            .test();
    }

    #[test]
    fn nested_selector_is_checked() {
        Tester::new(
            RULE_NAME,
            json!("double"),
            ["a:not(::before) {}"],
            [reject(
                "a:not(:before) {}",
                None,
                expected_message("double"),
                (1, 7, 1, 8),
            )],
        )
        .test();
    }

    #[test]
    fn less_conditional_rule() {
        Tester::new(
            RULE_NAME,
            json!("double"),
            ["a::before when (@mode = huge) {}"],
            [reject(
                "a:before when (@mode = huge) {}",
                None,
                expected_message("double"),
                (1, 2, 1, 3),
            )],
        )
        .with_custom_syntax("postcss-less")
        .test();
    }
}
