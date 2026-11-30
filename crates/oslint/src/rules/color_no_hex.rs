//! Disallow hex colors (`color-no-hex`).
//!
//! # Checked Constructs
//!
//! 1. **Declaration values**: Walks word and function nodes in CSS declaration
//!    values via a `postcss-value-parser`-compatible scanner.
//! 2. **Hex color words**: Reports any standalone word token matching
//!    `/^#[\da-z]+$/i` (including 3-, 4-, 6-, and 8-digit hex colors as well as
//!    malformed alphanumeric `#` tokens of other lengths).
//! 3. **Ignored constructs**: Ignores comments, quoted strings, `url(...)`
//!    function arguments (including fragment identifiers like
//!    `url(../fonts/dashicons.svg#dashicons)`), functions matching
//!    `ignoreFunctions`, and preprocessor interpolations such as `#$type-box`
//!    or `#{$var}`.

use crate::{
    context::LintContext,
    diagnostic::Severity,
    rules::Rule,
    utils::{
        ast::decl_value_raw,
        scan::{ValueNode, parse_declaration_value_nodes},
        text::StringOrRegex,
    },
};
use oxc_css_parser::{Span, ast::Declaration};
use serde_json::{Map, Value};

crate::define_stx_lint! {
    /// Disallow hex colors.
    ///
    /// Reports `#` tokens followed by ASCII alphanumeric characters (`/^#[\da-z]+$/i`)
    /// in declaration values, while ignoring `url(...)` arguments and functions
    /// matched by `ignoreFunctions`.
    "color-no-hex", restriction,
    short_description = "Disallow hex colors.";
    pub struct ColorNoHex {
        /// Function name matchers from `ignoreFunctions`.
        ignore_functions: Vec<StringOrRegex>,
        /// Diagnostic severity level.
        pub severity: Severity,
    }
}

impl ColorNoHex {
    /// Constructs the rule from primary and secondary configuration options.
    #[must_use]
    pub fn from_config(
        primary: &Value,
        secondary: Option<&Map<String, Value>>,
        severity: Severity,
    ) -> Option<Self> {
        if primary.as_bool() != Some(true) {
            return None;
        }
        let mut ignore_functions = Vec::new();
        if let Some(sec) = secondary
            && let Some(funcs_val) = sec.get("ignoreFunctions")
        {
            StringOrRegex::collect_from_json(funcs_val, &mut ignore_functions);
        }
        Some(Self {
            ignore_functions,
            severity,
        })
    }

    /// Returns `true` if `func_name` matches `ignoreFunctions`.
    #[inline]
    #[must_use]
    fn is_ignored_function(&self, func_name: &str) -> bool {
        self.ignore_functions.iter().any(|m| m.is_match(func_name))
    }
}

/// Formats the diagnostic message when a hex color is disallowed.
#[inline]
#[must_use]
pub fn rejected_msg(hex: &str) -> String {
    format!("Disallowed hex color \"{hex}\"")
}

impl Rule for ColorNoHex {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn check_declaration<'a>(&self, decl: &'a Declaration<'a>, ctx: &mut LintContext<'a>) {
        let Some((val_raw, val_span)) = decl_value_raw(ctx.source, decl) else {
            return;
        };
        if !val_raw.contains('#') {
            return;
        }
        let nodes = parse_declaration_value_nodes(val_raw);
        self.walk_nodes(&nodes, val_raw, val_span.start, ctx);
    }
}

impl ColorNoHex {
    /// Walks parsed value nodes, mirroring `postcss-value-parser`'s `.walk()` behavior.
    fn walk_nodes<'a>(
        &self,
        nodes: &[ValueNode],
        raw_source: &str,
        base_offset: u32,
        ctx: &mut LintContext<'a>,
    ) {
        for node in nodes {
            match node {
                ValueNode::Word { start, end } => {
                    let word = &raw_source[*start..*end];
                    if is_hex_color(word) {
                        let span = Span {
                            start: base_offset + *start as u32,
                            end: base_offset + *end as u32,
                        };
                        ctx.report(self.name(), span, rejected_msg(word));
                    }
                }
                ValueNode::Function {
                    name_start,
                    name_end,
                    children,
                    ..
                } => {
                    let func_name = &raw_source[*name_start..*name_end];
                    if func_name.eq_ignore_ascii_case("url") || self.is_ignored_function(func_name)
                    {
                        continue;
                    }
                    self.walk_nodes(children, raw_source, base_offset, ctx);
                }
            }
        }
    }
}

/// Returns `true` if `word` matches Stylelint's `HEX` pattern (`/^#[\da-z]+$/i`).
#[inline]
#[must_use]
fn is_hex_color(word: &str) -> bool {
    word.starts_with('#') && word.len() > 1 && word[1..].bytes().all(|b| b.is_ascii_alphanumeric())
}

#[cfg(test)]
mod tests {
    use super::rejected_msg;
    use crate::tester::{Tester, reject, reject_message, reject_messages, reject_warnings};
    use serde_json::json;

    const NAME: &str = "color-no-hex";

    fn rejected(hex: &str) -> String {
        rejected_msg(hex)
    }

    #[test]
    fn default() {
        let pass = &[
            "a { color: pink; }",
            "a { color: rgba(0, 0, 0, 0); }",
            "a { something: black, white, gray; }",
            "a { padding: 000; }",
            "a::before { content: \"#ababa\"; }",
            "a { border-#$side: 0; }",
            "a { box-sizing: #$type-box; }",
            "@font-face {\nfont-family: dashicons;\nsrc: url(data:application/font-woff;charset=utf-8;base64, ABCDEF==) format(\"woff\"),\nurl(../fonts/dashicons.ttf) format(\"truetype\"),\nurl(../fonts/dashicons.svg#dashicons) format(\"svg\");\nfont-weight: normal;\nfont-style: normal;\n}",
        ];
        let fail = &[
            reject(
                "a { color: #12345; }",
                None,
                rejected("#12345"),
                (1, 12, 1, 18),
            ),
            reject(
                "a { color: #123456a; }",
                None,
                rejected("#123456a"),
                (1, 12, 1, 20),
            ),
            reject(
                "a { color: #cccccc; }",
                None,
                rejected("#cccccc"),
                (1, 12, 1, 19),
            ),
            reject(
                "a { something: #00c, red, white; }",
                None,
                rejected("#00c"),
                (1, 16, 1, 20),
            ),
            reject(
                "a { something: black, #fff1a1, rgb(250, 250, 0); }",
                None,
                rejected("#fff1a1"),
                (1, 23, 1, 30),
            ),
            reject(
                "a { something:black,white,#12345a; }",
                None,
                rejected("#12345a"),
                (1, 27, 1, 34),
            ),
            reject(
                "a { color: #ffff; }",
                None,
                rejected("#ffff"),
                (1, 12, 1, 17),
            ),
            reject(
                "a { color: #ffffffaa; }",
                None,
                rejected("#ffffffaa"),
                (1, 12, 1, 21),
            ),
        ];
        Tester::new(NAME, json!([true]), pass, fail).test();
    }

    #[test]
    #[ignore = "naive-css-in-js is not supported"]
    fn css_in_js() {
        let pass = &[
            "css` color: pink; `;",
            "css` color: rgba(0, 0, 0, 0); `;",
            "css` content: \"#abcdef\"; `;",
            "css` background: url(#aabbcc); `;",
            "css` color: red /* #ff0000 */; `;",
            "css` color: linear-gradient(green, rgb(123, 123, 123), hsl(24, 70%, 80%)); `;",
        ];
        let fail = &[
            reject_message("css` color: #abcdef `;", None, rejected("#abcdef")),
            reject_messages(
                "css` background-color: linear-gradient(#aaa, #ffff, #01234567); `;",
                None,
                vec![rejected("#aaa"), rejected("#ffff"), rejected("#01234567")],
            ),
        ];
        Tester::new(NAME, json!([true]), pass, fail)
            .with_custom_syntax("naive-css-in-js")
            .test();
    }

    #[test]
    fn ignore_functions() {
        let pass = &[
            "a { color: var(--foo, #fff); }",
            "a { color: --foo(#fff); }",
        ];
        let fail = &[reject(
            "a { color: #ffffff; }",
            None,
            rejected("#ffffff"),
            (1, 12, 1, 19),
        )];
        Tester::new(
            NAME,
            json!([true, { "ignoreFunctions": ["var", "/^--/"] }]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn utf8_and_nested_function_edge_cases() {
        let pass = &[
            "a { color: red /* #ff0000 🎨 */; }",
            "a { background: URL(#aabbcc); }",
            "a { background: url('#aabbcc'); }",
            "a { color: #{$var}; }",
            "a { content: \"🎨 \\ä #fff\"; color: pink; }",
        ];
        let fail = &[
            reject(
                "a { color: \\ä(#fff); }",
                None,
                rejected("#fff"),
                (1, 15, 1, 19),
            ),
            reject_warnings(
                "a { background-color: linear-gradient(#aaa, #ffff, #01234567); }",
                None,
                vec![
                    (rejected("#aaa"), (1, 39, 1, 43)),
                    (rejected("#ffff"), (1, 45, 1, 50)),
                    (rejected("#01234567"), (1, 52, 1, 61)),
                ],
            ),
        ];
        Tester::new(NAME, json!([true]), pass, fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }
}
