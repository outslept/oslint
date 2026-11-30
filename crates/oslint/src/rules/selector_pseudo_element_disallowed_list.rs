use crate::{
    context::LintContext,
    rules::Rule,
    utils::{
        OptionMatcher, is_standard_syntax_rule, options_matches, parse_primary_option_matchers,
    },
};
use oxc_css_parser::{Span, ast::QualifiedRule};
fn reject_msg(value: &str) -> String {
    format!("Disallowed pseudo-element \"{value}\"")
}
crate::define_stx_lint! {
    /// Disallows listed pseudo-elements in selectors.
    ///
    /// Set to a name or a list of names and `/regex/` patterns, without leading
    /// colons or arguments. Checks double-colon notation only, with case-sensitive
    /// literal name matching. Does not fix violations.
    ///
    /// Example: `a::before {}` is disallowed when `"before"` is listed.
    "selector-pseudo-element-disallowed-list", restriction;
    pub struct SelectorPseudoElementDisallowedList {
        disallowed: Vec<OptionMatcher>,
    }
}
impl SelectorPseudoElementDisallowedList {
    pub fn from_config(primary: &serde_json::Value) -> Self {
        Self {
            disallowed: parse_primary_option_matchers(primary),
        }
    }
}
fn scan_double_colon_pseudos(raw: &str) -> Vec<(usize, usize, usize, usize)> {
    let bytes = raw.as_bytes();
    let len = bytes.len();
    let mut out = Vec::new();
    let mut i = 0;
    while i < len {
        match bytes[i] {
            b'\\' => {
                i = (i + 2).min(len);
            }
            b'/' if i + 1 < len && bytes[i + 1] == b'*' => {
                i += 2;
                while i + 1 < len && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                    i += 1;
                }
                i = (i + 2).min(len);
            }
            b'"' | b'\'' => {
                let q = bytes[i];
                i += 1;
                while i < len && bytes[i] != q {
                    if bytes[i] == b'\\' {
                        i += 1;
                    }
                    i += 1;
                }
                i = (i + 1).min(len);
            }
            b'[' => {
                i += 1;
                while i < len && bytes[i] != b']' {
                    if bytes[i] == b'\\' {
                        i += 1;
                    }
                    i += 1;
                }
                i = (i + 1).min(len);
            }
            b':' if i + 1 < len && bytes[i + 1] == b':' => {
                let value_start = i;
                i += 2;
                let name_start = i;
                while i < len
                    && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'-' | b'_'))
                {
                    i += 1;
                }
                let name_end = i;
                if name_end > name_start {
                    out.push((value_start, name_end, name_start, name_end));
                }
            }
            _ => {
                i += 1;
            }
        }
    }
    out
}
impl Rule for SelectorPseudoElementDisallowedList {
    fn name(&self) -> &'static str {
        Self::NAME
    }
    fn check_qualified_rule<'a>(&self, rule: &'a QualifiedRule<'a>, ctx: &mut LintContext<'a>) {
        let span = rule.selector.span;
        let raw = ctx.slice(span);
        if !raw.contains("::") || !is_standard_syntax_rule(ctx.source, rule) {
            return;
        }
        for (value_start, value_end, name_start, name_end) in scan_double_colon_pseudos(raw) {
            let name = &raw[name_start..name_end];
            if !options_matches(&self.disallowed, name) {
                continue;
            }
            ctx.report(
                self.name(),
                Span {
                    start: span.start + value_start as u32,
                    end: span.start + value_end as u32,
                },
                reject_msg(&raw[value_start..value_end]),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    #[test]
    fn default_config() {
        let pass = [
            "a {}",
            "a:hover {}",
            "a::BEFORE {}",
            "a::after {}",
            "::first-line {}",
            "::-webkit-first-line {}",
            "a:not(::first-line) {}",
            "a::their-pseudo-element {}",
            "a::THEIR-other-pseudo-element {}",
            concat!(
                "/* stylelint-disable-next-line selector-pseudo-element-disallowed-list */\n",
                "a::before, /* stylelint-disable-next-line selector-pseudo-element-disallowed-list */\n",
                "a::before,\n",
                "/* stylelint-disable-next-line selector-pseudo-element-disallowed-list */\n",
                "a::before\n",
                "{}"
            ),
        ];

        let fail = [
            reject("a::before {}", None, reject_msg("::before"), (1, 2, 1, 10)),
            reject(
                "a,\nb::before {}",
                None,
                reject_msg("::before"),
                (2, 2, 2, 10),
            ),
            reject(
                "::selection {}",
                None,
                reject_msg("::selection"),
                (1, 1, 1, 12),
            ),
            reject(
                "::-webkit-selection {}",
                None,
                reject_msg("::-webkit-selection"),
                (1, 1, 1, 20),
            ),
            reject(
                "a:not(::selection) {}",
                None,
                reject_msg("::selection"),
                (1, 7, 1, 18),
            ),
            reject(
                "a::my-pseudo-element {}",
                None,
                reject_msg("::my-pseudo-element"),
                (1, 2, 1, 21),
            ),
            reject(
                "a::MY-OTHER-pseudo-element {}",
                None,
                reject_msg("::MY-OTHER-pseudo-element"),
                (1, 2, 1, 27),
            ),
            reject_warnings(
                concat!(
                    "/* a comment */\n",
                    "a::before, /* a comment */\n",
                    "a::before,\n",
                    "/* a comment */\n",
                    "a::before\n",
                    "{}"
                ),
                None,
                vec![
                    (reject_msg("::before"), (2, 2, 2, 10)),
                    (reject_msg("::before"), (3, 2, 3, 10)),
                    (reject_msg("::before"), (5, 2, 5, 10)),
                ],
            ),
        ];

        Tester::new(
            "selector-pseudo-element-disallowed-list",
            json!(["before", "/^(-webkit-)?selection$/", "/^my/i"]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn scss_interpolation() {
        let pass = [
            "::#{$variable} {}",
            "::#{$VARIABLE} {}",
            "a::#{$variable} {}",
        ];
        let fail = [];

        Tester::new(
            "selector-pseudo-element-disallowed-list",
            json!("before"),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }
}
