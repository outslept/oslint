use crate::{
    context::LintContext,
    rules::Rule,
    utils::{
        OptionMatcher, ValueTokenKind, decl_value_span, flow_relative_value_keywords_for_property,
        ident_name, is_standard_syntax_value, options_matches, parse_option_matchers,
        physical_to_flow_relative_value_keyword, tokenize_value,
    },
};

crate::define_stx_lint! {
    /// Enforces physical or flow-relative value keywords for properties with layout mappings.
    ///
    /// Set to `"physical"` to disallow mapped flow-relative keywords, or `"flow-relative"`
    /// to disallow physical keywords with logical equivalents. `ignoreProperties` and
    /// `ignoreKeywords` accept names or `/regex/` patterns. Properties without a mapping
    /// are not checked. Does not fix violations.
    ///
    /// Example: `a { float: left; }` is reported in `"flow-relative"` mode.
    "value-keyword-layout-mappings", restriction;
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

impl Rule for ValueKeywordLayoutMappings {
    fn name(&self) -> &'static str {
        Self::NAME
    }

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
        let kind = if self.physical {
            "flow-relative"
        } else {
            "physical"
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
            ctx.report(
                self.name(),
                token.span,
                format!("Disallowed {kind} keyword \"{keyword}\""),
            );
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
        Tester::new(NAME, json!(["flow-relative"]), [], fail).test();
    }

    #[test]
    fn scss() {
        let pass = ["$foo: left;", "a { float: $foo; }", "a { float: #{$foo}; }"];
        Tester::new(NAME, json!(["flow-relative"]), pass, [])
            .with_custom_syntax("postcss-scss")
            .test();
    }
}
