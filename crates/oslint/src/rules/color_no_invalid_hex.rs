//! Disallow invalid hex colors (`color-no-invalid-hex`).
//!
//! # Checked Constructs
//!
//! 1. **Declaration values**: Walks word and function nodes in CSS declaration
//!    values via a `postcss-value-parser`-compatible scanner.
//! 2. **Hex color prefixes**: Extracts any leading `/^#[\da-z]+/i` prefix from
//!    word tokens and validates that it consists of exactly 3, 4, 6, or 8
//!    ASCII hexadecimal digits (`0-9`, `a-f`, `A-F`).
//! 3. **Ignored constructs**: Ignores comments, quoted strings, functions
//!    whose name ends with `url` (such as `url(#a)` and
//!    `svg-load('x.svg', fill=url(#a))`), Less map lookups ending with `]`
//!    (such as `#colors[somecolor]`), and Sass variable interpolations after
//!    `#` (such as `#$type-box`).

use crate::{
    context::LintContext,
    diagnostic::Severity,
    rules::Rule,
    utils::{
        ast::decl_value_raw,
        scan::{ValueNode, parse_declaration_value_nodes},
        syntax::is_valid_hex,
    },
};
use oxc_css_parser::{Span, ast::Declaration};
use serde_json::Value;

crate::define_stx_lint! {
    /// Disallow invalid hex colors.
    ///
    /// Reports `#` tokens followed by ASCII alphanumeric characters (`/^#[\da-z]+/i`)
    /// in declaration values when the token is not a valid 3-, 4-, 6-, or 8-digit
    /// hexadecimal color.
    "color-no-invalid-hex", correctness, recommended = true,
    short_description = "Disallow invalid hex colors.";
    pub struct ColorNoInvalidHex {
        /// Diagnostic severity level.
        pub severity: Severity,
    }
}

impl ColorNoInvalidHex {
    /// Constructs the rule from its primary configuration option.
    #[must_use]
    pub fn from_config(primary: &Value, severity: Severity) -> Option<Self> {
        if primary.as_bool() != Some(true) {
            return None;
        }
        Some(Self { severity })
    }
}

/// Formats the diagnostic message when an invalid hex color is encountered.
#[inline]
#[must_use]
pub fn rejected_msg(hex: &str) -> String {
    format!("Invalid hex color \"{hex}\"")
}

impl Rule for ColorNoInvalidHex {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn check_declaration<'a>(&self, decl: &'a Declaration<'a>, ctx: &mut LintContext<'a>) {
        let Some((val_raw, val_span)) = decl_value_raw(ctx.source, decl) else {
            return;
        };
        if !val_raw.contains('#') || !is_standard_syntax_hex_color(val_raw.trim()) {
            return;
        }
        let nodes = parse_declaration_value_nodes(val_raw);
        self.walk_nodes(&nodes, val_raw, val_span.start, ctx);
    }
}

impl ColorNoInvalidHex {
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
                    if !is_standard_syntax_hex_color(word) {
                        continue;
                    }
                    if let Some(hex_value) = extract_hex_prefix(word)
                        && !is_valid_hex(hex_value)
                    {
                        let span = Span {
                            start: base_offset + *start as u32,
                            end: base_offset + (*start + hex_value.len()) as u32,
                        };
                        ctx.report(self.name(), span, rejected_msg(hex_value));
                    }
                }
                ValueNode::Function {
                    name_start,
                    name_end,
                    children,
                    ..
                } => {
                    let func_name = &raw_source[*name_start..*name_end];
                    if func_name.to_ascii_lowercase().ends_with("url") {
                        continue;
                    }
                    self.walk_nodes(children, raw_source, base_offset, ctx);
                }
            }
        }
    }
}

/// Mirrors Stylelint's `isStandardSyntaxHexColor(hex)`, which skips Less map
/// lookups such as `#colors[somecolor]`.
#[inline]
#[must_use]
fn is_standard_syntax_hex_color(s: &str) -> bool {
    !s.ends_with(']')
}

/// Extracts the leading `/^#[\da-z]+/i` prefix from `word`, if present.
#[must_use]
fn extract_hex_prefix(word: &str) -> Option<&str> {
    if !word.starts_with('#') {
        return None;
    }
    let alnum_len = word[1..]
        .bytes()
        .take_while(|b| b.is_ascii_alphanumeric())
        .count();
    if alnum_len == 0 {
        return None;
    }
    Some(&word[..1 + alnum_len])
}

#[cfg(test)]
mod tests {
    use super::rejected_msg;
    use crate::tester::{Tester, reject, reject_message};
    use serde_json::json;

    const NAME: &str = "color-no-invalid-hex";

    fn rejected(hex: &str) -> String {
        rejected_msg(hex)
    }

    #[test]
    fn default() {
        let pass = &[
            "a { color: pink; }",
            "a { color: #000; }",
            "a { something: #000, #fff, #ababab; }",
            "a { color: #0000ffcc; }",
            "a { color:#00fc; }",
            "a { padding: 000; }",
            "a::before { content: \"#ababa\"; }",
            "a { background-image: svg-load('x.svg', fill=url(#a)); }",
            "a { background-image: url(#a); }",
            "a { background-image: url(x.svg#a); }",
            "@font-face {\nfont-family: dashicons;\nsrc: url(data:application/font-woff;charset=utf-8;base64, ABCDEF==) format(\"woff\"),\nurl(../fonts/dashicons.ttf) format(\"truetype\"),\nurl(../fonts/dashicons.svg#dashicons) format(\"svg\");\nfont-weight: normal;\nfont-style: normal;\n}",
        ];
        let fail = &[
            reject(
                "a { color: #ababa; }",
                None,
                rejected("#ababa"),
                (1, 12, 1, 18),
            ),
            reject(
                "a { something: #00, #fff, #ababab; }",
                None,
                rejected("#00"),
                (1, 16, 1, 19),
            ),
            reject(
                "a { something: #000, #fff1az, #ababab; }",
                None,
                rejected("#fff1az"),
                (1, 22, 1, 29),
            ),
            reject(
                "a { something:#000,#fff,#12345aa; }",
                None,
                rejected("#12345aa"),
                (1, 25, 1, 33),
            ),
        ];
        Tester::new(NAME, json!([true]), pass, fail).test();
    }

    #[test]
    fn less() {
        let pass = &["a { color: #colors[somecolor]; }"];
        Tester::new(NAME, json!([true]), pass, [])
            .with_custom_syntax("postcss-less")
            .test();
    }

    #[test]
    fn scss() {
        let pass = &["a { border-#$side: 0; }", "a { box-sizing: #$type-box; }"];
        Tester::new(NAME, json!([true]), pass, [])
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    #[ignore = "naive-css-in-js is not supported"]
    fn css_in_js() {
        let pass = &["css` color: #ffff; `;"];
        let fail = &[reject_message(
            "css` color: #fffff; `;",
            None,
            rejected("#fffff"),
        )];
        Tester::new(NAME, json!([true]), pass, fail)
            .with_custom_syntax("naive-css-in-js")
            .test();
    }

    #[test]
    fn utf8_and_hex_prefix_edge_cases() {
        let pass = &[
            "a { color: #ABCDEF; }",
            "a { color: #ABC; }",
            "a { color: #ABCD; }",
            "a { color: #ABCDEF01; }",
            "a { color: /* #ababa 🎨 */ #fff; }",
            "a { content: \"🎨 \\ä #ababa\"; color: #fff; }",
        ];
        let fail = &[
            reject("a { color: #1; }", None, rejected("#1"), (1, 12, 1, 14)),
            reject("a { color: #12g; }", None, rejected("#12g"), (1, 12, 1, 16)),
            reject(
                "a { color: #123456789; }",
                None,
                rejected("#123456789"),
                (1, 12, 1, 22),
            ),
            reject(
                "a { color: \\ä(#12); }",
                None,
                rejected("#12"),
                (1, 15, 1, 18),
            ),
        ];
        Tester::new(NAME, json!([true]), pass, fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }
}
