//! Specifies short or long notation for hex colors (`color-hex-length`).
//!
//! # Checked constructs
//!
//! 1. **Hex color words** (`#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa`, case-insensitive) in
//!    declaration values, including SCSS variable declarations:
//!    - `"short"`: 6- and 8-digit colors whose digit pairs repeat (case-insensitively) must
//!      become 3- or 4-digit (`#FfaAFF` → `#FaF`), keeping the first digit of each pair.
//!    - `"long"`: 3- and 4-digit colors must be expanded by doubling each digit
//!      (`#Ffa` → `#FFffaa`).
//! 2. **Ignored**: `url(...)` arguments, colors that cannot be shortened losslessly
//!    (`#123456`), words of any other length, interpolations, comments and strings.

use memchr::{memchr, memchr_iter};
use oxc_css_parser::Span;
use serde_json::Value;

use crate::{
    context::LintContext,
    diagnostic::Fix,
    lint::semantic::{AstKind, AstNode},
    rules::CssRule,
    utils::{
        ast::{decl_value_span, sass_variable_value_span},
        scan::{ValueNode, parse_declaration_value_nodes},
    },
};

/// Primary option of [`ColorHexLength`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// Prefer 3- or 4-digit notation where it is lossless.
    Short,
    /// Prefer 6- or 8-digit notation.
    Long,
}

crate::define_oxstyle_rule! {
    /// Specify short or long notation for hex colors.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/color-hex-length>
    ///
    /// ### What it does
    ///
    /// Enforces either `"short"` (3- or 4-digit notation where digit pairs repeat) or `"long"`
    /// (6- or 8-digit notation) in declaration values, ignoring `url(...)` arguments and
    /// interpolations.
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to enforce a convention. A
    /// [hex color](https://developer.mozilla.org/en-US/docs/Web/CSS/Reference/Values/hex-color)
    /// can be shortened when each pair of digits repeats, e.g. `#fff` for `#ffffff`.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// a { color: #ffffff; }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// a { color: #fff; }
    /// ```
    "color-hex-length", style, fix = fix,
    short_description = "Specify short or long notation for hex colors.";
    #[derive(Debug, Clone, Copy)]
    pub struct ColorHexLength {
        /// Configured mode (`"short"` or `"long"`).
        mode: Mode,
    }
}

impl ColorHexLength {
    /// Message matching Stylelint's `messages.expected`.
    fn expected_message(actual: &str, expected: &str) -> String {
        format!("Expected \"{actual}\" to be \"{expected}\"")
    }

    /// Walks value nodes like `valueParser(...).walk(...)`: `url(...)` is not entered.
    fn check_nodes<'a>(
        &self,
        nodes: &[ValueNode],
        raw: &str,
        base: u32,
        ctx: &mut LintContext<'a>,
    ) {
        for node in nodes {
            match node {
                ValueNode::Word { start, end } => {
                    let word = &raw[*start..*end];
                    if !is_hex_color(word) {
                        continue;
                    }
                    let replacement = match self.mode {
                        Mode::Long if matches!(word.len(), 4 | 5) => longer(word),
                        Mode::Short if word.len() >= 6 && can_shrink(word) => shorter(word),
                        _ => continue,
                    };
                    let span = Span {
                        start: base + *start as u32,
                        end: base + *end as u32,
                    };
                    ctx.report_with_fix(
                        Self::NAME,
                        span,
                        Self::expected_message(word, &replacement),
                        Some(Fix::single(span, replacement)),
                    );
                }
                ValueNode::Function {
                    name_start,
                    name_end,
                    children,
                    ..
                } => {
                    if raw[*name_start..*name_end].eq_ignore_ascii_case("url") {
                        continue;
                    }
                    self.check_nodes(children, raw, base, ctx);
                }
            }
        }
    }
}

impl CssRule for ColorHexLength {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let mode = match primary?.as_str()? {
            "short" => Mode::Short,
            "long" => Mode::Long,
            _ => return None,
        };
        Some(Self { mode })
    }

    fn should_run(&self, ctx: &LintContext<'_>) -> bool {
        memchr(b'#', ctx.source.as_bytes()).is_some()
    }

    fn run<'a>(&self, node: &AstNode<'a>, ctx: &mut LintContext<'a>) {
        let source = ctx.source;
        let span = match node.kind() {
            AstKind::Declaration(decl) => decl_value_span(source, decl),
            AstKind::SassVariableDeclaration(decl) => sass_variable_value_span(source, decl),
            _ => None,
        };
        let Some(span) = span else { return };
        let value = &source[span.start as usize..span.end as usize];
        if !may_include_hex(value) {
            return;
        }
        let nodes = parse_declaration_value_nodes(value);
        self.check_nodes(&nodes, value, span.start, ctx);
    }
}

crate::impl_rule_runner!(ColorHexLength, run = [Declaration, SassVariableDeclaration]);

/// Returns `true` if `word` is `#` followed by 3, 4, 6 or 8 hex digits.
fn is_hex_color(word: &str) -> bool {
    let Some(digits) = word.strip_prefix('#') else {
        return false;
    };
    matches!(digits.len(), 3 | 4 | 6 | 8) && digits.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Cheap prefilter: a `#` followed by at least three hex digits.
fn may_include_hex(value: &str) -> bool {
    let bytes = value.as_bytes();
    memchr_iter(b'#', bytes).any(|i| {
        bytes
            .get(i + 1..i + 4)
            .is_some_and(|digits| digits.iter().all(u8::is_ascii_hexdigit))
    })
}

/// Returns `true` if a 6- or 8-digit hex color can be written with 3 or 4 digits.
fn can_shrink(hex: &str) -> bool {
    let b = hex.as_bytes();
    (b.len() == 7 || b.len() == 9)
        && b[1].eq_ignore_ascii_case(&b[2])
        && b[3].eq_ignore_ascii_case(&b[4])
        && b[5].eq_ignore_ascii_case(&b[6])
        && (b.len() == 7 || b[7].eq_ignore_ascii_case(&b[8]))
}

/// Converts a 6- or 8-digit hex color into its 3- or 4-digit form (first digit of each pair).
fn shorter(hex: &str) -> String {
    let mut out = String::with_capacity(5);
    out.push('#');
    out.extend(hex.bytes().skip(1).step_by(2).map(char::from));
    out
}

/// Converts a 3- or 4-digit hex color into its 6- or 8-digit form (each digit doubled).
fn longer(hex: &str) -> String {
    let mut out = String::with_capacity(9);
    out.push('#');
    for byte in hex.bytes().skip(1) {
        out.push(char::from(byte));
        out.push(char::from(byte));
    }
    out
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::ColorHexLength;
    use crate::{
        rules::CssRule,
        tester::{Tester, reject, reject_warnings},
    };

    const NAME: &str = ColorHexLength::NAME;

    fn expected(actual: &str, expected: &str) -> String {
        ColorHexLength::expected_message(actual, expected)
    }

    const SVG: &str = "url('data:image/svg+xml;utf8,<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 64 64\"><path fill=\"#000\" d=\"M32 2a24 24 0 0 0-24 24c0 16.2 21.6 34.8 22.5 35.5a2.4 2.4 0 0 0 3 0C34.4 60.8 56 42.2 56 26A24 24 0 0 0 32 2zm0 32a8 8 0 1 1 8-8 8 8 0 0 1-8 8z\"/></svg>')";

    #[test]
    fn stylelint_short() {
        let pass = &[
            "a { color: pink; }",
            "a { color: #000; }",
            "a { color: #FFF; }",
            "a { color: #fFf; }",
            "a { color: #fffa; }",
            "a { something: #000, #fff, #aba; }",
            "a { color: #ff; }",
            "a { color: #ffffffa; }",
            "a { color: #fffffffffff; }",
            "a { padding: 000000; }",
            "a::before { content: \"#ABABAB\"; }",
            "a { color: white /* #FFFFFF */; }",
            "a { background: url(somefile.swvg#abcdef)}",
        ];
        let fail = &[
            reject(
                "a { color: #FFFFFF; }",
                "a { color: #FFF; }",
                expected("#FFFFFF", "#FFF"),
                (1, 12, 1, 19),
            )
            .with_edit_info(0, (15, 18, "")),
            reject(
                "a { color: #FfaAFF; }",
                "a { color: #FaF; }",
                expected("#FfaAFF", "#FaF"),
                (1, 12, 1, 19),
            )
            .with_edit_info(0, (13, 17, "a")),
            reject(
                "a { color: #00aa00aa; }",
                "a { color: #0a0a; }",
                expected("#00aa00aa", "#0a0a"),
                (1, 12, 1, 21),
            )
            .with_edit_info(0, (13, 19, "a0")),
            reject(
                "a { something: #fff, #aba, #00ffAAaa; }",
                "a { something: #fff, #aba, #0fAa; }",
                expected("#00ffAAaa", "#0fAa"),
                (1, 28, 1, 37),
            )
            .with_edit_info(0, (29, 35, "fA")),
        ];
        Tester::new(NAME, json!(["short"]), pass, fail)
            .with_fix(true)
            .with_compute_edit_info(true)
            .test();
    }

    #[test]
    fn stylelint_short_sass_like_interpolation() {
        Tester::new(
            NAME,
            json!(["short"]),
            ["a { border-#$side: 0; }", "a { box-sizing: #$type-box; }"],
            &[],
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .with_compute_edit_info(true)
        .test();
    }

    #[test]
    fn stylelint_long() {
        let pass = &[
            "a { color: pink; }",
            "a { color: #000000; }",
            "a { color: #FFFFFF; }",
            "a { color: #fFfFfF; }",
            "a { color: #ffffffaa; }",
            "a { something: #000000, #ffffff, #ababab; }",
            "a { color: #ff; }",
            "a { color: #ffffffa; }",
            "a { color: #fffffffffff; }",
            "a { padding: 000; }",
            "a::before { content: \"#ABA\"; }",
            "a { color: white /* #FFF */; }",
            "a { background: url(somefile.swvg#abc)}",
        ];
        let fail = &[
            reject(
                "a { color: #FFF; }",
                "a { color: #FFFFFF; }",
                expected("#FFF", "#FFFFFF"),
                (1, 12, 1, 16),
            )
            .with_edit_info(0, (14, 15, "FFFF")),
            reject(
                "a { color: #Ffa; }",
                "a { color: #FFffaa; }",
                expected("#Ffa", "#FFffaa"),
                (1, 12, 1, 16),
            )
            .with_edit_info(0, (13, 14, "Fffa")),
            reject(
                "a { color: #0a0a; }",
                "a { color: #00aa00aa; }",
                expected("#0a0a", "#00aa00aa"),
                (1, 12, 1, 17),
            )
            .with_edit_info(0, (13, 15, "0aa00a")),
            reject(
                "a { something: #ffffff, #aabbaa, #0fAa; }",
                "a { something: #ffffff, #aabbaa, #00ffAAaa; }",
                expected("#0fAa", "#00ffAAaa"),
                (1, 34, 1, 39),
            )
            .with_edit_info(0, (35, 37, "0ffAAa")),
        ];
        Tester::new(NAME, json!(["long"]), pass, fail)
            .with_fix(true)
            .with_compute_edit_info(true)
            .test();
    }

    #[test]
    fn stylelint_long_sass_like_interpolation() {
        Tester::new(
            NAME,
            json!(["long"]),
            ["a { border-#$side: 0; }", "a { box-sizing: #$type-box; }"],
            &[],
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .with_compute_edit_info(true)
        .test();
    }

    #[test]
    fn short_mode_keeps_short_and_non_shrinkable_colors() {
        let pass = &[
            "a { color: #f00; }",
            "a { color: #0000; }",
            "a { color: #FFFF; }",
            "a { color: #f000; }",
            "a { color: #123456; }",
            "a { color: #11223345; }",
        ];
        Tester::new(NAME, json!(["short"]), pass, &[])
            .with_fix(true)
            .test();
    }

    #[test]
    fn long_mode_keeps_long_colors() {
        let svg_pass = format!("a {{ background: {SVG}; }}");
        let pass = &[
            "a { color: #f00000; }",
            "a { color: #00000000; }",
            "a { color: #FFFFFFFF; }",
            "a { color: #f0000000; }",
            svg_pass.as_str(),
        ];
        Tester::new(NAME, json!(["long"]), pass, &[])
            .with_fix(true)
            .test();
    }

    #[test]
    fn a_data_uri_with_quotes_does_not_hide_a_later_hex_color() {
        let code = format!("a {{ background: {SVG} #fff; }}");
        let fixed = format!("a {{ background: {SVG} #ffffff; }}");
        let fail = &[reject(
            code.as_str(),
            fixed.as_str(),
            expected("#fff", "#ffffff"),
            (1, 283, 1, 287),
        )
        .with_edit_info(0, (285, 286, "ffff"))];
        Tester::new(NAME, json!(["long"]), [], fail)
            .with_fix(true)
            .with_compute_edit_info(true)
            .test();
    }

    #[test]
    fn short_mode_utf8_text_and_word_boundaries() {
        let pass = &[
            "/* 日本語 #ffffff */ a { color: #fff; }",
            "a { stroke: URL(#aaaaaa); }",
            "a { background: linear-gradient(#aaa, #ffff, #01234567); }",
            "a { mask: icon#ffffff; }",
        ];
        let fail = &[
            reject(
                "/* Кириллица */ a { color: var(--цвет, #aaaaaa); }",
                "/* Кириллица */ a { color: var(--цвет, #aaa); }",
                expected("#aaaaaa", "#aaa"),
                (1, 40, 1, 47),
            ),
            reject_warnings(
                "a { background: linear-gradient(#aabbcc, #0000ffcc); }",
                "a { background: linear-gradient(#abc, #00fc); }",
                vec![
                    (expected("#aabbcc", "#abc"), (1, 33, 1, 40)),
                    (expected("#0000ffcc", "#00fc"), (1, 42, 1, 51)),
                ],
            ),
        ];
        Tester::new(NAME, json!(["short"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn long_mode_utf8_text_and_word_boundaries() {
        let pass = &[
            "/* 日本語 #fff */ a { color: #ffffff; }",
            "a { stroke: URL(#aaa); }",
            "a { background: linear-gradient(#aaaaaa, #ffffffff, #01234567); }",
            "a { mask: icon#fff; }",
        ];
        let fail = &[reject_warnings(
            "a { background: linear-gradient(#abc, #00fc); }",
            "a { background: linear-gradient(#aabbcc, #0000ffcc); }",
            vec![
                (expected("#abc", "#aabbcc"), (1, 33, 1, 37)),
                (expected("#00fc", "#0000ffcc"), (1, 39, 1, 44)),
            ],
        )];
        Tester::new(NAME, json!(["long"]), pass, fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn only_short_and_long_enable_the_rule() {
        for primary in [json!("medium"), json!(true), json!(1)] {
            assert!(ColorHexLength::from_configuration(Some(&primary), None).is_none());
        }
        assert!(ColorHexLength::from_configuration(None, None).is_none());
    }
}
