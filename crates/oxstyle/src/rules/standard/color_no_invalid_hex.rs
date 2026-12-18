//! Disallow invalid hex colors (`color-no-invalid-hex`).
//!
//! # Checked Constructs
//!
//! 1. **Declaration values**: Walks word and function nodes in declaration
//!    values with a `postcss-value-parser`-compatible scanner.
//! 2. **Hex color prefixes**: Takes the leading `/^#[\da-z]+/i` prefix of each
//!    word and requires exactly 3, 4, 6 or 8 hexadecimal digits.
//! 3. **Ignored constructs**: Comments, quoted strings, functions whose name
//!    ends with `url` (case-sensitive, like `value.endsWith('url')`), values
//!    ending with `]` (Less map lookups such as `#colors[somecolor]`), and
//!    interpolations such as `#$type-box`.
use crate::{
    context::LintContext,
    lint::semantic::{AstKind, AstNode},
    rules::CssRule,
    utils::{
        ast::decl_value_raw,
        scan::{ValueNode, parse_declaration_value_nodes},
        syntax::is_valid_hex,
    },
};
use oxc_css_parser::Span;
use serde_json::Value;

crate::define_oxstyle_rule! {
    /// Disallow invalid hex colors.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/color-no-invalid-hex>
    ///
    /// ### What it does
    ///
    /// Reports `#` words followed by ASCII alphanumerics (`/^#[\da-z]+/i`)
    /// in declaration values when the prefix is not a valid 3-, 4-, 6- or
    /// 8-digit hexadecimal color.
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to avoid declarations that browsers ignore. An
    /// [invalid hex color](https://developer.mozilla.org/en-US/docs/Web/CSS/Reference/Values/hex-color),
    /// e.g. `#ff`,
    /// [invalidates the whole declaration](https://developer.mozilla.org/en-US/docs/Web/CSS/Guides/Syntax/Error_handling#errors_within_css_declaration_blocks).
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// a { color: #00; }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// a { color: #000; }
    /// ```
    "color-no-invalid-hex", correctness, recommended = true,
    short_description = "Disallow invalid hex colors.";
    #[derive(Debug, Clone)]
    pub struct ColorNoInvalidHex;
}

/// Formats the diagnostic message for an invalid hex color.
fn rejected_message(hex: &str) -> String {
    format!("Invalid hex color \"{hex}\"")
}

impl CssRule for ColorNoInvalidHex {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        (primary?.as_bool() == Some(true)).then_some(Self)
    }

    fn run<'a>(&self, node: &AstNode<'a>, ctx: &mut LintContext<'a>) {
        let AstKind::Declaration(decl) = node.kind() else {
            return;
        };
        let Some((value, value_span)) = decl_value_raw(ctx.source, decl) else {
            return;
        };
        if !value.contains('#') || !is_standard_syntax_hex_color(value.trim()) {
            return;
        }
        let nodes = parse_declaration_value_nodes(value);
        Self::walk_nodes(&nodes, value, value_span.start, ctx);
    }
}

impl ColorNoInvalidHex {
    /// Mirrors `postcss-value-parser`'s `walk`: functions whose name ends with
    /// `url` are skipped together with their children.
    fn walk_nodes(nodes: &[ValueNode], value: &str, base_offset: u32, ctx: &mut LintContext<'_>) {
        for node in nodes {
            match node {
                ValueNode::Word { start, end } => {
                    let word = &value[*start..*end];
                    if let Some(hex) = hex_prefix(word)
                        && !is_valid_hex(hex)
                    {
                        let span = Span {
                            start: base_offset + *start as u32,
                            end: base_offset + (*start + hex.len()) as u32,
                        };
                        ctx.report(Self::NAME, span, rejected_message(hex));
                    }
                }
                ValueNode::Function {
                    name_start,
                    name_end,
                    children,
                    ..
                } => {
                    if value[*name_start..*name_end].ends_with("url") {
                        continue;
                    }
                    Self::walk_nodes(children, value, base_offset, ctx);
                }
            }
        }
    }
}

/// Stylelint's `isStandardSyntaxHexColor`: skips Less map lookups like `#colors[somecolor]`.
fn is_standard_syntax_hex_color(value: &str) -> bool {
    !value.ends_with(']')
}

/// The leading `/^#[\da-z]+/i` match of `word`, if any.
fn hex_prefix(word: &str) -> Option<&str> {
    let rest = word.strip_prefix('#')?;
    let digits = rest
        .bytes()
        .take_while(|byte| byte.is_ascii_alphanumeric())
        .count();
    (digits > 0).then(|| &word[..=digits])
}

crate::impl_rule_runner!(ColorNoInvalidHex, run = [Declaration]);

#[cfg(test)]
mod tests {
    use super::rejected_message;
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    const NAME: &str = "color-no-invalid-hex";

    #[test]
    fn stylelint_default_config() {
        let pass = &[
            "a { color: pink; }",
            "a { color: #000; }",
            "a { something: #000, #fff, #ababab; }",
            // Eight digits.
            "a { color: #0000ffcc; }",
            // Four digits.
            "a { color:#00fc; }",
            "a { padding: 000; }",
            "a::before { content: \"#ababa\"; }",
            // `url(...)` arguments and functions ending with `url`.
            "a { background-image: svg-load('x.svg', fill=url(#a)); }",
            "a { background-image: url(#a); }",
            "a { background-image: url(x.svg#a); }",
            "@font-face {\nfont-family: dashicons;\nsrc: url(data:application/font-woff;charset=utf-8;base64, ABCDEF==) format(\"woff\"),\nurl(../fonts/dashicons.ttf) format(\"truetype\"),\nurl(../fonts/dashicons.svg#dashicons) format(\"svg\");\nfont-weight: normal;\nfont-style: normal;\n}",
        ];
        let fail = &[
            reject(
                "a { color: #ababa; }",
                None,
                rejected_message("#ababa"),
                (1, 12, 1, 18),
            ),
            reject(
                "a { something: #00, #fff, #ababab; }",
                None,
                rejected_message("#00"),
                (1, 16, 1, 19),
            ),
            reject(
                "a { something: #000, #fff1az, #ababab; }",
                None,
                rejected_message("#fff1az"),
                (1, 22, 1, 29),
            ),
            reject(
                "a { something:#000,#fff,#12345aa; }",
                None,
                rejected_message("#12345aa"),
                (1, 25, 1, 33),
            ),
        ];
        Tester::new(NAME, json!([true]), pass, fail).test();
    }

    #[test]
    fn stylelint_less_syntax() {
        // Less map usage.
        let pass = &["a { color: #colors[somecolor]; }"];
        Tester::new(NAME, json!([true]), pass, [])
            .with_custom_syntax("postcss-less")
            .test();
    }

    #[test]
    fn stylelint_scss_syntax() {
        // Sass-like interpolation.
        let pass = &["a { border-#$side: 0; }", "a { box-sizing: #$type-box; }"];
        Tester::new(NAME, json!([true]), pass, [])
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn url_suffix_match_is_case_sensitive() {
        // `value.endsWith('url')` has no `i` flag, so `URL(...)` is walked.
        let pass = &["a { background: image-url(#a); }"];
        let fail = &[reject(
            "a { background: URL(#a); }",
            None,
            rejected_message("#a"),
            (1, 21, 1, 23),
        )];
        Tester::new(NAME, json!([true]), pass, fail).test();
    }

    #[test]
    fn standard_syntax_check_covers_the_whole_value_only() {
        // The value ends with `]`, so the whole declaration is skipped.
        let pass = &["a { color: #colors[x]; }"];
        // The value does not end with `]`, so every word is checked, `#colors[x]` included.
        let fail = &[reject_warnings(
            "a { color: #colors[x] #12; }",
            None,
            vec![
                (rejected_message("#colors"), (1, 12, 1, 19)),
                (rejected_message("#12"), (1, 23, 1, 26)),
            ],
        )];
        Tester::new(NAME, json!([true]), pass, fail).test();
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
            reject(
                "a { color: #1; }",
                None,
                rejected_message("#1"),
                (1, 12, 1, 14),
            ),
            reject(
                "a { color: #12g; }",
                None,
                rejected_message("#12g"),
                (1, 12, 1, 16),
            ),
            reject(
                "a { color: #123456789; }",
                None,
                rejected_message("#123456789"),
                (1, 12, 1, 22),
            ),
            reject(
                "a { color: \\ä(#12); }",
                None,
                rejected_message("#12"),
                (1, 15, 1, 18),
            ),
        ];
        Tester::new(NAME, json!([true]), pass, fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }
}
