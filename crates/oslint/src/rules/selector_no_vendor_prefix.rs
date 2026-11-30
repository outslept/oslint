use crate::{
    context::LintContext,
    fix::Fix,
    rules::Rule,
    utils::{
        OptionMatcher, SelectorItemKind, is_autoprefixable_selector, is_standard_syntax_rule,
        options_matches, parse_option_matchers, scan_selector_items,
    },
};
use oxc_css_parser::{Span, ast::QualifiedRule};
use serde_json::{Map, Value};

crate::define_stx_lint! {
    /// Disallows vendor prefixes on pseudo-selectors known to Autoprefixer.
    ///
    /// Set to `true`. `ignoreSelectors` matches the selector text, including its colons,
    /// by string or `/regex/` pattern. Auto-fix strips the prefix from reported names;
    /// other vendor-specific pseudos are left alone.
    ///
    /// Example: `::-moz-placeholder {}` is fixed to `::placeholder {}`.
    "selector-no-vendor-prefix", restriction, fix = fix;
    pub struct SelectorNoVendorPrefix {
        ignore_selectors: Vec<OptionMatcher>,
    }
}

impl SelectorNoVendorPrefix {
    pub fn from_secondary(secondary: Option<&Map<String, Value>>) -> Self {
        Self {
            ignore_selectors: parse_option_matchers(secondary, "ignoreSelectors"),
        }
    }
}

fn prefix_len(s: &str) -> Option<usize> {
    let lower = s.to_ascii_lowercase();
    for p in ["-webkit-", "-moz-", "-ms-", "-o-"] {
        if lower.starts_with(p) {
            return Some(p.len());
        }
    }
    None
}

impl Rule for SelectorNoVendorPrefix {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn check_qualified_rule<'a>(&self, rule: &'a QualifiedRule<'a>, ctx: &mut LintContext<'a>) {
        if !is_standard_syntax_rule(ctx.source, rule) {
            return;
        }
        let items = scan_selector_items(ctx.source, rule.selector.span);
        let mut fixed_in_rule = false;
        for item in items {
            let colon_end = match item.kind {
                SelectorItemKind::PseudoClass { colon_span } => colon_span.end,
                SelectorItemKind::PseudoElement { colon_span, .. } => colon_span.end,
                _ => continue,
            };
            let raw = ctx.slice(item.span);
            if is_autoprefixable_selector(raw)
                && !options_matches(&self.ignore_selectors, raw)
                && let Some(len) = prefix_len(item.name)
            {
                let (line, _) = ctx.line_index.line_col(ctx.source, item.span.start);
                if ctx.disables.is_suppressed(self.name(), line) {
                    continue;
                }
                let fix = if !fixed_in_rule {
                    fixed_in_rule = true;
                    let prefix_span = Span {
                        start: colon_end,
                        end: colon_end + len as u32,
                    };
                    Some(Fix::single(prefix_span, String::new()))
                } else {
                    None
                };
                ctx.report_with_fix(
                    self.name(),
                    item.span,
                    format!("Vendor-prefixed selector \"{raw}\""),
                    fix,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    fn rejected(selector: &str) -> String {
        format!("Vendor-prefixed selector \"{selector}\"")
    }

    #[test]
    fn default_config() {
        let pass = [
            ":fullscreen a {}",
            ":root { --foo: 1px; }",
            "html { --foo: 1px; }",
            ":root { --custom-property-set: {} }",
            "html { --custom-property-set: {} }",
            "input::placeholder { color: pink; }",
            "a::before {}",
            "a:hover {}",
            "a[data-foo=\":-webkit-full-screen\"] {}",
            concat!(
                "/* stylelint-disable-next-line selector-no-vendor-prefix */\n",
                ":-ms-fullscreen, /* stylelint-disable-next-line selector-no-vendor-prefix */\n",
                ":-ms-fullscreen,\n",
                "/* stylelint-disable-next-line selector-no-vendor-prefix */\n",
                ":-ms-fullscreen\n",
                "{}"
            ),
        ];

        let fail = [
            reject(
                ":-webkit-full-screen a {}",
                Some(":full-screen a {}"),
                rejected(":-webkit-full-screen"),
                (1, 1, 1, 21),
            )
            .with_edit_info(0, (1, 9, "")),
            reject(
                ":-wEbKiT-fUlL-sCrEeN a {}",
                Some(":fUlL-sCrEeN a {}"),
                rejected(":-wEbKiT-fUlL-sCrEeN"),
                (1, 1, 1, 21),
            )
            .with_edit_info(0, (1, 9, "")),
            reject(
                ":-WEBKIT-FULL-SCREEN a {}",
                Some(":FULL-SCREEN a {}"),
                rejected(":-WEBKIT-FULL-SCREEN"),
                (1, 1, 1, 21),
            )
            .with_edit_info(0, (1, 9, "")),
            reject(
                "body, :-ms-fullscreen a {}",
                Some("body, :fullscreen a {}"),
                rejected(":-ms-fullscreen"),
                (1, 7, 1, 22),
            )
            .with_edit_info(0, (7, 11, "")),
            reject(
                "input::-moz-placeholder, input::placeholder { color: pink; }",
                Some("input::placeholder, input::placeholder { color: pink; }"),
                rejected("::-moz-placeholder"),
                (1, 6, 1, 24),
            )
            .with_edit_info(0, (7, 12, "")),
            reject(
                "input::-moz-placeholder { color: pink; }",
                Some("input::placeholder { color: pink; }"),
                rejected("::-moz-placeholder"),
                (1, 6, 1, 24),
            )
            .with_edit_info(0, (7, 12, "")),
            reject(
                "input::-webkit-input-placeholder { color: pink; }",
                Some("input::input-placeholder { color: pink; }"),
                rejected("::-webkit-input-placeholder"),
                (1, 6, 1, 33),
            )
            .with_edit_info(0, (7, 15, "")),
            reject(
                "input::-ms-clear + input::-moz-placeholder {}",
                Some("input::-ms-clear + input::placeholder {}"),
                rejected("::-moz-placeholder"),
                (1, 25, 1, 43),
            )
            .with_edit_info(0, (26, 31, "")),
            reject_warnings(
                concat!(
                    "/* a comment */\n",
                    ":-ms-fullscreen, /* a comment */\n",
                    ":-ms-fullscreen,\n",
                    "/* a comment */\n",
                    ":-ms-fullscreen\n",
                    "{}"
                ),
                Some(concat!(
                    "/* a comment */\n",
                    ":fullscreen, /* a comment */\n",
                    ":fullscreen,\n",
                    "/* a comment */\n",
                    ":fullscreen\n",
                    "{}"
                )),
                vec![
                    (rejected(":-ms-fullscreen"), (2, 1, 2, 16)),
                    (rejected(":-ms-fullscreen"), (3, 1, 3, 16)),
                    (rejected(":-ms-fullscreen"), (5, 1, 5, 16)),
                ],
            )
            .with_edit_info(0, (17, 21, "")),
        ];

        Tester::new("selector-no-vendor-prefix", json!(true), pass, fail)
            .with_fix(true)
            .with_compute_edit_info(true)
            .test();
    }

    #[test]
    fn ignore_selectors() {
        let config = json!([
            true,
            {
                "ignoreSelectors": [
                    "::-webkit-input-placeholder",
                    "/-moz-.*/",
                    "/-screen$/"
                ]
            }
        ]);

        let pass = [
            "input::-webkit-input-placeholder { color: pink; }",
            "input::-moz-placeholder { color: pink; }",
            ":-webkit-full-screen a {}",
        ];

        let fail = [reject(
            "input::-ms-input-placeholder { color: pink; }",
            Some("input::input-placeholder { color: pink; }"),
            rejected("::-ms-input-placeholder"),
            (1, 6, 1, 29),
        )
        .with_edit_info(0, (7, 11, ""))];

        Tester::new("selector-no-vendor-prefix", config, pass, fail)
            .with_fix(true)
            .with_compute_edit_info(true)
            .test();
    }
}
