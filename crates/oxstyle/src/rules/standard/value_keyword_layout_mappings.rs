use crate::{
    context::LintContext,
    diagnostic::Fix,
    utils::{
        OptionMatcher, ValueTokenKind, decl_value_span, flow_relative_value_keywords_for_property,
        ident_name, is_standard_syntax_value, options_matches, parse_option_matchers,
        physical_to_flow_relative_value_keyword, tokenize_value,
    },
};

crate::define_oxstyle_rule! {
    /// Enforces physical or flow-relative value keywords for properties with layout mappings.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/value-keyword-layout-mappings>
    ///
    /// ### What it does
    ///
    /// Set to `"physical"` to disallow mapped flow-relative keywords, or `"flow-relative"`
    /// to disallow physical keywords with logical equivalents. `ignoreProperties` and
    /// `ignoreKeywords` accept names or `/regex/` patterns. Properties without a mapping
    /// are not checked. In `"flow-relative"` mode a physical keyword is fixed to its
    /// flow-relative counterpart for the `languageOptions.directionality` of the run; without
    /// a directionality it is only reported.
    ///
    /// Example: `a { float: left; }` is reported in `"flow-relative"` mode.
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to enforce a convention. Physical keywords like `left` and `top` are tied
    /// to the screen, while flow-relative keywords like `inline-start` and `block-start` follow
    /// the writing mode.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// a { float: left; }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// a { float: inline-start; }
    /// ```
    "value-keyword-layout-mappings", restriction;
        #[derive(Debug, Clone)]
    pub struct ValueKeywordLayoutMappings {
        physical: bool,
        ignore_properties: Vec<OptionMatcher>,
        ignore_keywords: Vec<OptionMatcher>,
    }
}

impl ValueKeywordLayoutMappings {
    pub fn from_config(
        primary: &serde_json::Value,
        secondary: Option<&serde_json::Map<String, serde_json::Value>>,
    ) -> Option<Self> {
        let physical = match primary.as_str()? {
            "physical" => true,
            "flow-relative" => false,
            _ => return None,
        };
        Some(Self {
            physical,
            ignore_properties: parse_option_matchers(secondary, "ignoreProperties"),
            ignore_keywords: parse_option_matchers(secondary, "ignoreKeywords"),
        })
    }
}

/// The physical sides of the block and inline axes, resolved from
/// `languageOptions.directionality`.
#[derive(Clone, Copy)]
struct Flow {
    block: (&'static str, &'static str),
    inline: (&'static str, &'static str),
    inline_is_horizontal: bool,
}

/// Maps a `languageOptions.directionality` direction to its `(start, end)` physical sides.
fn direction_sides(direction: &str) -> Option<(&'static str, &'static str)> {
    match direction {
        "top-to-bottom" => Some(("top", "bottom")),
        "bottom-to-top" => Some(("bottom", "top")),
        "left-to-right" => Some(("left", "right")),
        "right-to-left" => Some(("right", "left")),
        _ => None,
    }
}

/// `None` unless both `block` and `inline` are configured (an empty string counts as
/// missing) and name a known direction.
fn resolve_directionality(ctx: &LintContext<'_>) -> Option<Flow> {
    let directionality = &ctx.language().directionality;
    let block = directionality.block.as_deref().filter(|d| !d.is_empty())?;
    let inline = directionality.inline.as_deref().filter(|d| !d.is_empty())?;
    Some(Flow {
        block: direction_sides(block)?,
        inline: direction_sides(inline)?,
        inline_is_horizontal: matches!(inline, "left-to-right" | "right-to-left"),
    })
}

fn pick(
    keyword: &str,
    sides: (&'static str, &'static str),
    start: &'static str,
    end: &'static str,
) -> Option<&'static str> {
    if keyword == sides.0 {
        Some(start)
    } else if keyword == sides.1 {
        Some(end)
    } else {
        None
    }
}

/// The flow-relative keyword that replaces the physical `keyword` of `property`, if the
/// directionality has one.
fn expected_keyword(property: &str, keyword: &str, flow: Flow) -> Option<&'static str> {
    match property {
        "offset-anchor" | "offset-position" => {
            pick(keyword, flow.block, "block-start", "block-end")
                .or_else(|| pick(keyword, flow.inline, "inline-start", "inline-end"))
        }
        "clear" | "float" if flow.inline_is_horizontal => {
            pick(keyword, flow.inline, "inline-start", "inline-end")
        }
        "resize" => {
            let along_inline = (keyword == "horizontal") == flow.inline_is_horizontal;
            match keyword {
                "horizontal" | "vertical" => Some(if along_inline { "inline" } else { "block" }),
                _ => None,
            }
        }
        "text-align" | "text-align-last" if flow.inline_is_horizontal => {
            pick(keyword, flow.inline, "start", "end")
        }
        _ => None,
    }
}

impl crate::rules::CssRule for ValueKeywordLayoutMappings {
    fn from_configuration(
        primary: Option<&serde_json::Value>,
        secondary: Option<&serde_json::Value>,
    ) -> Option<Self> {
        let primary = primary?;
        let secondary_map = secondary.and_then(serde_json::Value::as_object);
        ValueKeywordLayoutMappings::from_config(primary, secondary_map)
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

crate::impl_rule_runner!(ValueKeywordLayoutMappings, run = [Declaration]);

impl ValueKeywordLayoutMappings {
    fn check_declaration<'a>(
        &self,
        decl: &'a oxc_css_parser::ast::Declaration<'a>,
        ctx: &mut LintContext<'a>,
    ) {
        let Some(prop) = ident_name(&decl.name) else {
            return;
        };
        if !ctx.is_standard_declaration(decl) {
            return;
        }
        if options_matches(&self.ignore_properties, prop) {
            return;
        }
        let prop_lower = prop.to_ascii_lowercase();
        let Some(flow_list) = flow_relative_value_keywords_for_property(&prop_lower) else {
            return;
        };
        let Some(vspan) = decl_value_span(ctx.source, decl) else {
            return;
        };
        let flow = if self.physical {
            None
        } else {
            resolve_directionality(ctx)
        };

        for token in tokenize_value(ctx.source, vspan) {
            if token.kind != ValueTokenKind::Ident {
                continue;
            }
            if token.span.start > vspan.start {
                let prev = ctx.source.as_bytes()[token.span.start as usize - 1];
                if matches!(prev, b'$' | b'@' | b'{') {
                    continue;
                }
            }
            let keyword = token.raw;
            if !is_standard_syntax_value(keyword) {
                continue;
            }
            let lower = keyword.to_ascii_lowercase();
            let is_disallowed = if self.physical {
                flow_list.contains(&lower.as_str())
            } else {
                physical_to_flow_relative_value_keyword(&prop_lower, &lower).is_some()
            };
            if !is_disallowed {
                continue;
            }
            if options_matches(&self.ignore_keywords, keyword) {
                continue;
            }
            let expected = flow.and_then(|flow| expected_keyword(&prop_lower, &lower, flow));
            if self.physical {
                ctx.report(
                    Self::NAME,
                    token.span,
                    format!("Disallowed flow-relative keyword \"{keyword}\""),
                );
            } else if let Some(expected) = expected {
                ctx.report_with_fix(
                    Self::NAME,
                    token.span,
                    format!("Expected \"{keyword}\" to be \"{expected}\""),
                    Fix::single(token.span, expected),
                );
            } else {
                ctx.report(
                    Self::NAME,
                    token.span,
                    format!("Disallowed physical keyword \"{keyword}\""),
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::ValueKeywordLayoutMappings;
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    const NAME: &str = ValueKeywordLayoutMappings::NAME;

    fn rejected(kind: &str, keyword: &str) -> String {
        format!("Disallowed {kind} keyword \"{keyword}\"")
    }

    #[test]
    fn physical() {
        let pass = [
            "a { float: left; }",
            "a { text-align: right; }",
            "a { resize: horizontal; }",
            "a { caption-side: top; }",
            "a { caption-side: block-start; }",
        ];
        let fail = [
            reject(
                "a { float: inline-start; }",
                None,
                rejected("flow-relative", "inline-start"),
                (1, 12, 1, 24),
            ),
            reject(
                "a { clear: inline-end; }",
                None,
                rejected("flow-relative", "inline-end"),
                (1, 12, 1, 22),
            ),
            reject(
                "a { resize: inline; }",
                None,
                rejected("flow-relative", "inline"),
                (1, 13, 1, 19),
            ),
            reject(
                "a { text-align: start; }",
                None,
                rejected("flow-relative", "start"),
                (1, 17, 1, 22),
            ),
            reject(
                "a { text-align-last: end; }",
                None,
                rejected("flow-relative", "end"),
                (1, 22, 1, 25),
            ),
            reject_warnings(
                "a { offset-anchor: block-start inline-end; }",
                None,
                vec![
                    (rejected("flow-relative", "block-start"), (1, 20, 1, 31)),
                    (rejected("flow-relative", "inline-end"), (1, 32, 1, 42)),
                ],
            ),
        ];
        Tester::new(NAME, json!(["physical"]), pass, fail).test();
    }

    #[test]
    fn flow_relative() {
        let pass = [
            "a { float: inline-start; }",
            "a { resize: inline; }",
            "a { text-align: start; }",
            "a { float: var(--left); }",
            "a { caption-side: top; }",
            "a { caption-side: block-end; }",
            "a { text-align: -webkit-left; }",
            "a { margin-left: 0; }",
        ];
        let fail = [
            reject(
                "a { float: left; }",
                None,
                rejected("physical", "left"),
                (1, 12, 1, 16),
            ),
            reject(
                "a { resize: horizontal; }",
                None,
                rejected("physical", "horizontal"),
                (1, 13, 1, 23),
            ),
            reject(
                "a { text-align: left; }",
                None,
                rejected("physical", "left"),
                (1, 17, 1, 21),
            ),
            reject_warnings(
                "a { offset-anchor: top left; }",
                None,
                vec![
                    (rejected("physical", "top"), (1, 20, 1, 23)),
                    (rejected("physical", "left"), (1, 24, 1, 28)),
                ],
            ),
        ];
        Tester::new(NAME, json!(["flow-relative"]), pass, fail).test();
    }

    #[test]
    fn ignore_properties() {
        let pass = ["a { text-align: left; }", "a { offset-anchor: top left; }"];
        let fail = [reject(
            "a { float: left; }",
            None,
            rejected("physical", "left"),
            (1, 12, 1, 16),
        )];
        Tester::new(
            NAME,
            json!(["flow-relative", { "ignoreProperties": ["text-align", "/^offset-/"] }]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn ignore_keywords() {
        let pass = ["a { float: left; }", "a { resize: horizontal; }"];
        let fail = [reject(
            "a { float: right; }",
            None,
            rejected("physical", "right"),
            (1, 12, 1, 17),
        )];
        Tester::new(
            NAME,
            json!(["flow-relative", { "ignoreKeywords": ["left", "/^hor/"] }]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn empty_directionality() {
        let fail = [reject(
            "a { float: left; }",
            None,
            rejected("physical", "left"),
            (1, 12, 1, 16),
        )];
        Tester::new(NAME, json!(["flow-relative"]), [], fail)
            .with_language_options(json!({ "directionality": {} }))
            .test();
    }

    fn expected(actual: &str, expected: &str) -> String {
        format!("Expected \"{actual}\" to be \"{expected}\"")
    }

    #[test]
    fn stylelint_flow_relative_with_a_left_to_right_inline_direction() {
        let pass = vec!["a { float: inline-start; }", "a { caption-side: top; }"];
        let fail = vec![
            reject(
                "a { float: left; }",
                "a { float: inline-start; }",
                expected("left", "inline-start"),
                (1, 12, 1, 16),
            )
            .with_edit_info(0, (11, 14, "inline-star")),
            reject(
                "a { float: right; }",
                "a { float: inline-end; }",
                expected("right", "inline-end"),
                (1, 12, 1, 17),
            )
            .with_edit_info(0, (11, 16, "inline-end")),
            reject(
                "a { resize: horizontal; }",
                "a { resize: inline; }",
                expected("horizontal", "inline"),
                (1, 13, 1, 23),
            )
            .with_edit_info(0, (12, 22, "inline")),
            reject(
                "a { text-align: right; }",
                "a { text-align: end; }",
                expected("right", "end"),
                (1, 17, 1, 22),
            )
            .with_edit_info(0, (16, 21, "end")),
        ];
        Tester::new(NAME, json!(["flow-relative"]), pass, fail)
            .with_fix(true)
            .with_compute_edit_info(true)
            .with_language_options(json!({
                "directionality": { "block": "top-to-bottom", "inline": "left-to-right" }
            }))
            .test();
    }

    #[test]
    fn stylelint_flow_relative_with_a_right_to_left_inline_direction() {
        let fail = vec![
            reject(
                "a { float: left; }",
                "a { float: inline-end; }",
                expected("left", "inline-end"),
                (1, 12, 1, 16),
            )
            .with_edit_info(0, (11, 15, "inline-end")),
            reject(
                "a { text-align: left; }",
                "a { text-align: end; }",
                expected("left", "end"),
                (1, 17, 1, 21),
            )
            .with_edit_info(0, (16, 20, "end")),
        ];
        Tester::new(NAME, json!(["flow-relative"]), [], fail)
            .with_fix(true)
            .with_compute_edit_info(true)
            .with_language_options(json!({
                "directionality": { "block": "top-to-bottom", "inline": "right-to-left" }
            }))
            .test();
    }

    #[test]
    fn stylelint_flow_relative_with_a_vertical_inline_direction() {
        let fail = vec![
            reject(
                "a { resize: vertical; }",
                "a { resize: inline; }",
                expected("vertical", "inline"),
                (1, 13, 1, 21),
            )
            .with_edit_info(0, (12, 20, "inline")),
            reject(
                "a { clear: left; }",
                None,
                rejected("physical", "left"),
                (1, 12, 1, 16),
            ),
            reject(
                "a { float: right; }",
                None,
                rejected("physical", "right"),
                (1, 12, 1, 17),
            ),
            reject(
                "a { text-align: left; }",
                None,
                rejected("physical", "left"),
                (1, 17, 1, 21),
            ),
        ];
        Tester::new(NAME, json!(["flow-relative"]), [], fail)
            .with_fix(true)
            .with_compute_edit_info(true)
            .with_language_options(json!({
                "directionality": { "block": "left-to-right", "inline": "top-to-bottom" }
            }))
            .test();
    }

    #[test]
    fn scss() {
        let pass = ["$foo: left;", "a { float: $foo; }", "a { float: #{$foo}; }"];
        Tester::new(NAME, json!(["flow-relative"]), pass, [])
            .with_custom_syntax("postcss-scss")
            .test();
    }
}
