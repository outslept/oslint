use crate::{
    context::LintContext,
    diagnostic::Fix,
    utils::{
        FLOW_RELATIVE_UNITS, OptionMatcher, ValueTokenKind, decl_value_span,
        is_standard_syntax_value, options_matches, parse_option_matchers,
        physical_to_flow_relative_unit, tokenize_value,
    },
};
use oxc_css_parser::Span;

#[derive(Debug, Clone, Copy)]
pub enum LayoutMode {
    Physical,
    FlowRelative,
}

crate::define_oxstyle_rule! {
    /// Enforces physical or flow-relative units where the two forms have layout mappings.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/unit-layout-mappings>
    ///
    /// ### What it does
    ///
    /// Set to `"physical"` to disallow flow-relative units, or `"flow-relative"` to
    /// disallow physical units with logical equivalents. `ignoreUnits` accepts names
    /// or `/regex/` patterns. Checks declaration dimensions, not media queries.
    /// With `languageOptions.directionality.inline` set, `"flow-relative"` mode reports
    /// `Expected "vw" to be "vi"` and fixes the unit; without it, every physical unit is
    /// reported as disallowed and nothing is fixed.
    ///
    /// Example: `a { margin-inline-start: 0vh; }` is reported in `"flow-relative"` mode.
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to enforce a convention. Physical units like `vw` and `vh` are tied to the
    /// viewport, while flow-relative units like `vi` and `vb` follow the writing mode.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// a { margin-inline-start: 10vw; }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// a { margin-inline-start: 10vi; }
    /// ```
    "unit-layout-mappings", restriction;
        #[derive(Debug, Clone)]
    pub struct UnitLayoutMappings {
        mode: LayoutMode,
        ignore_units: Vec<OptionMatcher>,
    }
}

impl UnitLayoutMappings {
    pub fn from_config(
        primary: &serde_json::Value,
        secondary: Option<&serde_json::Map<String, serde_json::Value>>,
    ) -> Option<Self> {
        let mode = match primary.as_str()? {
            "physical" => LayoutMode::Physical,
            "flow-relative" => LayoutMode::FlowRelative,
            _ => return None,
        };
        Some(Self {
            mode,
            ignore_units: parse_option_matchers(secondary, "ignoreUnits"),
        })
    }
}

/// Whether `languageOptions.directionality.inline` runs along the horizontal axis.
/// `None` when it is not configured (an empty string counts as missing). Any value other
/// than the two horizontal directions counts as vertical, as in Stylelint.
fn inline_is_horizontal(ctx: &LintContext<'_>) -> Option<bool> {
    let inline = ctx.language().directionality.inline.as_deref()?;
    if inline.is_empty() {
        return None;
    }
    Some(matches!(inline, "left-to-right" | "right-to-left"))
}

impl crate::rules::CssRule for UnitLayoutMappings {
    fn from_configuration(
        primary: Option<&serde_json::Value>,
        secondary: Option<&serde_json::Value>,
    ) -> Option<Self> {
        let primary = primary?;
        let secondary_map = secondary.and_then(serde_json::Value::as_object);
        UnitLayoutMappings::from_config(primary, secondary_map)
    }

    fn run<'a>(
        &self,
        node: &crate::lint::semantic::AstNode<'a>,
        ctx: &mut crate::lint::context::LintContext<'a>,
    ) {
        let crate::lint::semantic::AstKind::Declaration(decl) = node.kind() else {
            return;
        };
        self.check_declaration(decl, ctx);
    }
}

crate::impl_rule_runner!(UnitLayoutMappings, run = [Declaration]);

impl UnitLayoutMappings {
    fn check_declaration<'a>(
        &self,
        decl: &'a oxc_css_parser::ast::Declaration<'a>,
        ctx: &mut LintContext<'a>,
    ) {
        if !ctx.is_standard_declaration(decl) {
            return;
        }
        let Some(vspan) = decl_value_span(ctx.source, decl) else {
            return;
        };
        let horizontal_inline = inline_is_horizontal(ctx);
        let tokens = tokenize_value(ctx.source, vspan);
        for (i, token) in tokens.iter().enumerate() {
            let ValueTokenKind::Dimension { num_len } = token.kind else {
                continue;
            };
            if !is_standard_syntax_value(token.raw) {
                continue;
            }
            let mut span = token.span;
            for next in &tokens[i + 1..] {
                if next.span.start != span.end || !matches!(next.raw, "}" | "]") {
                    break;
                }
                span.end = next.span.end;
            }
            let unit = &ctx.source[span.start as usize + num_len..span.end as usize];
            if options_matches(&self.ignore_units, unit) {
                continue;
            }
            let lower = unit.to_ascii_lowercase();
            let unit_span = Span {
                start: span.start + num_len as u32,
                end: span.end,
            };
            match self.mode {
                LayoutMode::Physical => {
                    if FLOW_RELATIVE_UNITS.contains(&lower.as_str()) {
                        ctx.report(
                            Self::NAME,
                            unit_span,
                            format!("Disallowed flow-relative unit \"{unit}\""),
                        );
                    }
                }
                LayoutMode::FlowRelative => {
                    let Some(units) = physical_to_flow_relative_unit(&lower) else {
                        continue;
                    };
                    let Some(is_horizontal) = horizontal_inline else {
                        ctx.report(
                            Self::NAME,
                            unit_span,
                            format!("Disallowed physical unit \"{unit}\""),
                        );
                        continue;
                    };
                    let expected = if is_horizontal { units.0 } else { units.1 };
                    ctx.report_with_fix(
                        Self::NAME,
                        unit_span,
                        format!("Expected \"{unit}\" to be \"{expected}\""),
                        Fix::single(unit_span, expected),
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    #[test]
    fn physical() {
        let pass = vec!["a { margin-top: 0vh; }", "a { width: 0vmin; }"];
        let fail = vec![
            reject(
                "a { margin-top: 0vb; }",
                None,
                "Disallowed flow-relative unit \"vb\"",
                (1, 18, 1, 20),
            ),
            reject(
                "a { margin-top: 0vi; }",
                None,
                "Disallowed flow-relative unit \"vi\"",
                (1, 18, 1, 20),
            ),
            reject(
                "a { margin-top: 0VB; }",
                None,
                "Disallowed flow-relative unit \"VB\"",
                (1, 18, 1, 20),
            ),
        ];
        Tester::new("unit-layout-mappings", json!(["physical"]), &pass, &fail).test();
    }

    #[test]
    fn flow_relative() {
        let pass = vec![
            "a { margin-inline-start: 0vb; }",
            "a { width: 0vmin; }",
            "a { margin-inline-start: 0px; }",
            "a { width: 0cqmin; }",
        ];
        let fail = vec![
            reject(
                "a { margin-inline-start: 0vh; }",
                None,
                "Disallowed physical unit \"vh\"",
                (1, 27, 1, 29),
            ),
            reject(
                "a { margin-inline-start: calc(100vw - 10px); }",
                None,
                "Disallowed physical unit \"vw\"",
                (1, 34, 1, 36),
            ),
            reject(
                "a { margin-inline-start: 0VH; }",
                None,
                "Disallowed physical unit \"VH\"",
                (1, 27, 1, 29),
            ),
            reject_warnings(
                "a { padding-inline: 0vw 0vh; }",
                None,
                vec![
                    (
                        "Disallowed physical unit \"vw\"".to_string(),
                        (1, 22, 1, 24),
                    ),
                    (
                        "Disallowed physical unit \"vh\"".to_string(),
                        (1, 26, 1, 28),
                    ),
                ],
            ),
        ];
        Tester::new(
            "unit-layout-mappings",
            json!(["flow-relative"]),
            &pass,
            &fail,
        )
        .test();
    }

    #[test]
    fn ignore_units() {
        let pass = vec![
            "a { margin-inline-start: 0vh; }",
            "a { min-inline-size: 0cqw; }",
        ];
        let fail = vec![reject(
            "a { margin-inline-start: 0vw; }",
            None,
            "Disallowed physical unit \"vw\"",
            (1, 27, 1, 29),
        )];
        Tester::new(
            "unit-layout-mappings",
            json!(["flow-relative", { "ignoreUnits": ["vh", "/^cq/"] }]),
            &pass,
            &fail,
        )
        .test();
    }

    #[test]
    fn empty_directionality() {
        let fail = vec![reject(
            "a { margin-inline-start: 0vw; }",
            None,
            "Disallowed physical unit \"vw\"",
            (1, 27, 1, 29),
        )];
        Tester::new("unit-layout-mappings", json!(["flow-relative"]), [], &fail)
            .with_language_options(json!({ "directionality": {} }))
            .test();
    }

    fn directionality(block: &str, inline: &str) -> serde_json::Value {
        json!({ "directionality": { "block": block, "inline": inline } })
    }

    #[test]
    fn stylelint_flow_relative_with_a_horizontal_inline_direction() {
        let pass = vec!["a { margin-inline-start: 0vi; }", "a { block-size: 0vb; }"];
        let fail = vec![
            reject(
                "a { margin-inline-start: 0vw; }",
                "a { margin-inline-start: 0vi; }",
                "Expected \"vw\" to be \"vi\"",
                (1, 27, 1, 29),
            )
            .with_edit_info(0, (27, 28, "i")),
            reject(
                "a { block-size: 0vh; }",
                "a { block-size: 0vb; }",
                "Expected \"vh\" to be \"vb\"",
                (1, 18, 1, 20),
            )
            .with_edit_info(0, (18, 19, "b")),
            reject(
                "a { min-inline-size: 0cqw; }",
                "a { min-inline-size: 0cqi; }",
                "Expected \"cqw\" to be \"cqi\"",
                (1, 23, 1, 26),
            )
            .with_edit_info(0, (24, 25, "i")),
            reject(
                "a { margin-inline-start: 0VW; }",
                "a { margin-inline-start: 0vi; }",
                "Expected \"VW\" to be \"vi\"",
                (1, 27, 1, 29),
            )
            .with_edit_info(0, (26, 28, "vi")),
            reject(
                "a { margin-inline-start: 0svw; }",
                "a { margin-inline-start: 0svi; }",
                "Expected \"svw\" to be \"svi\"",
                (1, 27, 1, 30),
            )
            .with_edit_info(0, (28, 29, "i")),
        ];
        Tester::new(
            "unit-layout-mappings",
            json!(["flow-relative"]),
            &pass,
            &fail,
        )
        .with_language_options(directionality("top-to-bottom", "left-to-right"))
        .with_fix(true)
        .with_compute_edit_info(true)
        .test();

        // Stylelint expects no edit info on the second fix of a declaration; whether oxstyle
        // matches is not asserted here, only the messages, positions and the fixed text.
        let fail = vec![reject_warnings(
            "a { padding-inline: 0vw /* foo */ 0vh; }",
            "a { padding-inline: 0vi /* foo */ 0vb; }",
            vec![
                ("Expected \"vw\" to be \"vi\"".to_string(), (1, 22, 1, 24)),
                ("Expected \"vh\" to be \"vb\"".to_string(), (1, 36, 1, 38)),
            ],
        )];
        Tester::new("unit-layout-mappings", json!(["flow-relative"]), [], &fail)
            .with_language_options(directionality("top-to-bottom", "left-to-right"))
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_flow_relative_with_a_vertical_inline_direction() {
        let pass = vec!["a { margin-inline-start: 0vb; }", "a { block-size: 0vi; }"];
        let fail = vec![
            reject(
                "a { margin-inline-start: 0vw; }",
                "a { margin-inline-start: 0vb; }",
                "Expected \"vw\" to be \"vb\"",
                (1, 27, 1, 29),
            )
            .with_edit_info(0, (27, 28, "b")),
            reject(
                "a { block-size: 0vh; }",
                "a { block-size: 0vi; }",
                "Expected \"vh\" to be \"vi\"",
                (1, 18, 1, 20),
            )
            .with_edit_info(0, (18, 19, "i")),
        ];
        Tester::new(
            "unit-layout-mappings",
            json!(["flow-relative"]),
            &pass,
            &fail,
        )
        .with_language_options(directionality("right-to-left", "top-to-bottom"))
        .with_fix(true)
        .with_compute_edit_info(true)
        .test();

        let fail = vec![reject_warnings(
            "a { padding-inline: 0vw /* foo */ 0vh; }",
            "a { padding-inline: 0vb /* foo */ 0vi; }",
            vec![
                ("Expected \"vw\" to be \"vb\"".to_string(), (1, 22, 1, 24)),
                ("Expected \"vh\" to be \"vi\"".to_string(), (1, 36, 1, 38)),
            ],
        )];
        Tester::new("unit-layout-mappings", json!(["flow-relative"]), [], &fail)
            .with_language_options(directionality("right-to-left", "top-to-bottom"))
            .with_fix(true)
            .test();
    }
}
