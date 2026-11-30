use crate::{
    context::LintContext,
    fix::Fix,
    rules::Rule,
    utils::{
        LEVEL_ONE_AND_TWO_PSEUDO_ELEMENTS, SelectorItemKind, in_set_ignore_case,
        is_standard_syntax_rule, scan_selector_items,
    },
};
use oxc_css_parser::{Span, ast::QualifiedRule};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColonNotationMode {
    Single,
    Double,
}

crate::define_stx_lint! {
    /// Enforces single- or double-colon notation for pseudo-elements.
    ///
    /// Set to `"double"` or `"single"`. Single-colon mode applies only to `before`,
    /// `after`, `first-line`, and `first-letter`; newer pseudo-elements keep `::`.
    /// Auto-fix changes the colon count without changing the name.
    ///
    /// Example: `"double"` changes `a:before {}` to `a::before {}`.
    "selector-pseudo-element-colon-notation", style, fix = fix;
    pub struct SelectorPseudoElementColonNotation {
        pub mode: ColonNotationMode,
    }
}

impl Default for SelectorPseudoElementColonNotation {
    fn default() -> Self {
        Self {
            mode: ColonNotationMode::Double,
        }
    }
}

impl Rule for SelectorPseudoElementColonNotation {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn check_qualified_rule<'a>(&self, rule: &'a QualifiedRule<'a>, ctx: &mut LintContext<'a>) {
        if !ctx.slice(rule.selector.span).contains(':')
            || !is_standard_syntax_rule(ctx.source, rule)
        {
            return;
        }

        let items = scan_selector_items(ctx.source, rule.selector.span);
        let mut fixed_in_rule = false;

        for item in items {
            let SelectorItemKind::PseudoElement {
                colon_span,
                single_colon,
            } = item.kind
            else {
                continue;
            };

            if !in_set_ignore_case(LEVEL_ONE_AND_TWO_PSEUDO_ELEMENTS, item.name) {
                continue;
            }

            match self.mode {
                ColonNotationMode::Double => {
                    if single_colon {
                        let (line, _) = ctx.line_index.line_col(ctx.source, colon_span.start);
                        if ctx.disables.is_suppressed(self.name(), line) {
                            continue;
                        }
                        let fix = if !fixed_in_rule {
                            fixed_in_rule = true;
                            Some(Fix::single(colon_span, "::".to_string()))
                        } else {
                            None
                        };
                        ctx.report_with_fix(
                            self.name(),
                            colon_span,
                            "Expected double colon pseudo-element notation".to_string(),
                            fix,
                        );
                    }
                }
                ColonNotationMode::Single => {
                    if !single_colon {
                        let (line, _) = ctx.line_index.line_col(ctx.source, colon_span.start);
                        if ctx.disables.is_suppressed(self.name(), line) {
                            continue;
                        }
                        let fix = if !fixed_in_rule {
                            fixed_in_rule = true;
                            let second_colon_span = Span {
                                start: colon_span.start + 1,
                                end: colon_span.end,
                            };
                            Some(Fix::single(second_colon_span, String::new()))
                        } else {
                            None
                        };
                        ctx.report_with_fix(
                            self.name(),
                            colon_span,
                            "Expected single colon pseudo-element notation".to_string(),
                            fix,
                        );
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    fn expected(mode: &str) -> String {
        format!("Expected {mode} colon pseudo-element notation")
    }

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
            r"a\:before { color: pink; }",
            "li::marker { font-variant-numeric: tabular-nums; }",
            "input::placeholder { color: pink; }",
            ":root { --foo: 1px; }",
            "html { --foo: 1px; }",
            ":root { --custom-property-set: {} }",
            "html { --custom-property-set: {} }",
            concat!(
                "/* stylelint-disable-next-line selector-pseudo-element-colon-notation */\n",
                "a::after, /* stylelint-disable-next-line selector-pseudo-element-colon-notation */\n",
                "a::after,\n",
                "/* stylelint-disable-next-line selector-pseudo-element-colon-notation */\n",
                "a::after\n",
                "{}"
            ),
        ];

        let msg = expected("single");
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
            reject(
                r"a\:before-none::before { color: pink; }",
                Some(r"a\:before-none:before { color: pink; }"),
                &msg,
                (1, 15, 1, 17),
            )
            .with_edit_info(0, (15, 16, "")),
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

        Tester::new(
            "selector-pseudo-element-colon-notation",
            json!("single"),
            pass,
            fail,
        )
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

        let msg = expected("double");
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

        Tester::new(
            "selector-pseudo-element-colon-notation",
            json!("double"),
            pass,
            fail,
        )
        .with_fix(true)
        .with_compute_edit_info(true)
        .test();
    }
}
