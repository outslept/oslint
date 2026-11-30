//! Specifies short or long notation for hex colors (`color-hex-length`).
//!
//!
//! # Checked Constructs
//!
//! 1. **Hex color tokens in declaration values**: Inspects valid 3-, 4-, 6-, and
//!    8-digit hex color words (`#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa`, matched
//!    case-insensitively) inside declaration values:
//!    - In `"short"` mode, 6- and 8-digit hex colors whose digit pairs repeat
//!      case-insensitively (e.g. `#FFFFFF`, `#FfaAFF`, `#00ffAAaa`) must be
//!      shortened to 3 or 4 digits (`#FFF`, `#FaF`, `#0fAa`), preserving the
//!      first character of each pair.
//!    - In `"long"` mode, 3- and 4-digit hex colors (e.g. `#FFF`, `#Ffa`,
//!      `#0fAa`) must be expanded to 6 or 8 digits (`#FFFFFF`, `#FFffaa`,
//!      `#00ffAAaa`) by duplicating each digit.
//! 2. **Ignored constructs**:
//!    - `url(...)` function arguments (`isUrlFunction(node)`), such as
//!      `url(somefile.swvg#abcdef)` or `url(#abc)`.
//!    - 6- or 8-digit hex colors that cannot be shortened losslessly in `"short"`
//!      mode (e.g. `#123456`).
//!    - Invalid hex lengths (`#ff`, `#ffffffa`, `#fffffffffff`) and non-hex words.
//!    - Preprocessor interpolations (`#$type-box`, `#{...}`).
//!    - Hex-like tokens inside comments or quoted strings.

use oxc_css_parser::ast::Stylesheet;
use serde_json::Value;

use crate::{
    context::{Fix, LintContext},
    rules::Rule,
    utils::scan::for_each_hex_color_in_declarations,
};

/// Primary option mode for [`ColorHexLength`].
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum HexLengthMode {
    /// Prefer 3- or 4-digit hex colors (`#rgb`, `#rgba`) where possible.
    #[default]
    Short,
    /// Prefer 6- or 8-digit hex colors (`#rrggbb`, `#rrggbbaa`).
    Long,
}

crate::define_stx_lint! {
    /// Specify short or long notation for hex colors.
    ///
    /// Enforces either `"short"` (3- or 4-digit hex notation where digit pairs repeat) or `"long"`
    /// (6- or 8-digit hex notation) across declaration values, ignoring `url(...)` arguments and
    /// preprocessor interpolations.
    "color-hex-length", style, fix = fix,
    short_description = "Specify short or long notation for hex colors.";
    #[derive(Debug, Default, Clone)]
    pub struct ColorHexLength {
        /// Configured hex length mode (`"short"` or `"long"`).
        pub mode: HexLengthMode,
    }
}

impl ColorHexLength {
    /// Constructs [`ColorHexLength`] from the rule's primary option.
    ///
    /// Returns `None` if the primary option is neither `"short"` nor `"long"`.
    #[must_use]
    pub fn from_primary(primary: &Value) -> Option<Self> {
        let mode = match primary.as_str()? {
            "short" => HexLengthMode::Short,
            "long" => HexLengthMode::Long,
            _ => return None,
        };
        Some(Self { mode })
    }

    /// Formats the diagnostic message matching Stylelint's `messages.expected`.
    #[inline]
    #[must_use]
    fn expected_message(actual: &str, expected: &str) -> String {
        format!("Expected \"{actual}\" to be \"{expected}\"")
    }
}

impl Rule for ColorHexLength {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn check_stylesheet<'a>(&self, _ast: &'a Stylesheet<'a>, ctx: &mut LintContext<'a>) {
        for_each_hex_color_in_declarations(ctx.source, |hex_value, span| match self.mode {
            HexLengthMode::Long => {
                if hex_value.len() == 4 || hex_value.len() == 5 {
                    let expected_hex = longer(hex_value);
                    ctx.report_with_fix(
                        self.name(),
                        span,
                        Self::expected_message(hex_value, &expected_hex),
                        Some(Fix::single(span, expected_hex)),
                    );
                }
            }
            HexLengthMode::Short => {
                if hex_value.len() >= 6 && can_shrink(hex_value) {
                    let expected_hex = shorter(hex_value);
                    ctx.report_with_fix(
                        self.name(),
                        span,
                        Self::expected_message(hex_value, &expected_hex),
                        Some(Fix::single(span, expected_hex)),
                    );
                }
            }
        });
    }
}

/// Returns `true` if a 6- or 8-digit hex color can be shortened to 3 or 4 digits.
#[inline]
#[must_use]
fn can_shrink(hex: &str) -> bool {
    let b = hex.as_bytes();
    (b.len() == 7 || b.len() == 9)
        && b[1].eq_ignore_ascii_case(&b[2])
        && b[3].eq_ignore_ascii_case(&b[4])
        && b[5].eq_ignore_ascii_case(&b[6])
        && (b.len() == 7 || b[7].eq_ignore_ascii_case(&b[8]))
}

/// Converts a 6- or 8-digit hex color into its 3- or 4-digit form.
#[must_use]
fn shorter(hex: &str) -> String {
    let b = hex.as_bytes();
    let mut out = String::with_capacity(1 + (b.len() - 1) / 2);
    out.push('#');
    let mut i = 1;
    while i < b.len() {
        out.push(b[i] as char);
        i += 2;
    }
    out
}

/// Converts a 3- or 4-digit hex color into its 6- or 8-digit form.
#[must_use]
fn longer(hex: &str) -> String {
    let b = hex.as_bytes();
    let mut out = String::with_capacity(1 + (b.len() - 1) * 2);
    out.push('#');
    for &ch in &b[1..] {
        out.push(ch as char);
        out.push(ch as char);
    }
    out
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::ColorHexLength;
    use crate::tester::{Tester, reject, reject_message, reject_warnings};

    const NAME: &str = ColorHexLength::NAME;

    fn expected(actual: &str, expected: &str) -> String {
        ColorHexLength::expected_message(actual, expected)
    }

    #[test]
    fn short() {
        let pass = &[
            "a { color: pink; }",
            "a { color: #000; }",
            "a { color: #FFF; }",
            "a { color: #fFf; }",
            "a { color: #fffa; }",
            "a { color: #f00; }",
            "a { color: #0000; }",
            "a { color: #FFFF; }",
            "a { color: #f000; }",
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

        // Shared Sass-like interpolation tests from `index.test.mjs`.
        Tester::new(
            NAME,
            json!(["short"]),
            ["a { border-#$side: 0; }", "a { box-sizing: #$type-box; }"],
            &[],
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }

    #[test]
    fn long() {
        let pass = &[
            "a { color: pink; }",
            "a { color: #000000; }",
            "a { color: #FFFFFF; }",
            "a { color: #fFfFfF; }",
            "a { color: #ffffffaa; }",
            "a { color: #f00000; }",
            "a { color: #00000000; }",
            "a { color: #FFFFFFFF; }",
            "a { color: #f0000000; }",
            "a { something: #000000, #ffffff, #ababab; }",
            "a { color: #ff; }",
            "a { color: #ffffffa; }",
            "a { color: #fffffffffff; }",
            "a { padding: 000; }",
            "a::before { content: \"#ABA\"; }",
            "a { color: white /* #FFF */; }",
            "a { background: url(somefile.swvg#abc)}",
            "a { background: url('data:image/svg+xml;utf8,<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 64 64\"><path fill=\"#000\" d=\"M32 2a24 24 0 0 0-24 24c0 16.2 21.6 34.8 22.5 35.5a2.4 2.4 0 0 0 3 0C34.4 60.8 56 42.2 56 26A24 24 0 0 0 32 2zm0 32a8 8 0 1 1 8-8 8 8 0 0 1-8 8z\"/></svg>'); }",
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
            reject(
                "a { something: #000000, #ffffff, #aba; }",
                "a { something: #000000, #ffffff, #aabbaa; }",
                expected("#aba", "#aabbaa"),
                (1, 34, 1, 38),
            )
            .with_edit_info(0, (35, 36, "abba")),
            reject(
                "a { background: url('data:image/svg+xml;utf8,<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 64 64\"><path fill=\"#000\" d=\"M32 2a24 24 0 0 0-24 24c0 16.2 21.6 34.8 22.5 35.5a2.4 2.4 0 0 0 3 0C34.4 60.8 56 42.2 56 26A24 24 0 0 0 32 2zm0 32a8 8 0 1 1 8-8 8 8 0 0 1-8 8z\"/></svg>') #fff; }",
                "a { background: url('data:image/svg+xml;utf8,<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 64 64\"><path fill=\"#000\" d=\"M32 2a24 24 0 0 0-24 24c0 16.2 21.6 34.8 22.5 35.5a2.4 2.4 0 0 0 3 0C34.4 60.8 56 42.2 56 26A24 24 0 0 0 32 2zm0 32a8 8 0 1 1 8-8 8 8 0 0 1-8 8z\"/></svg>') #ffffff; }",
                expected("#fff", "#ffffff"),
                (1, 283, 1, 287),
            )
            .with_edit_info(0, (285, 286, "ffff")),
        ];

        Tester::new(NAME, json!(["long"]), pass, fail)
            .with_fix(true)
            .with_compute_edit_info(true)
            .test();

        // Shared Sass-like interpolation tests from `index.test.mjs`.
        Tester::new(
            NAME,
            json!(["long"]),
            ["a { border-#$side: 0; }", "a { box-sizing: #$type-box; }"],
            &[],
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }

    #[test]
    #[ignore = "naive-css-in-js is not supported"]
    fn short_css_in_js() {
        let pass = &[
            "css` color: #aaa; `;",
            "css` color: #ababab; `;",
            "css` stroke: url(#aaaaaa); `;",
            "css` color: darkred; `;",
            "css` background: linear-gradient(#aaa, #ffff, #01234567); `;",
            "css` content: \"#aabbcc\"; `;",
            "css` color: white /* #ffffff */; `;",
        ];
        let fail = &[reject_message(
            "css` color: #aaaaaa; `;",
            "css` color: #aaa; `;",
            expected("#aaaaaa", "#aaa"),
        )];

        Tester::new(NAME, json!(["short"]), pass, fail)
            .with_custom_syntax("naive-css-in-js")
            .with_fix(true)
            .test();
    }

    #[test]
    #[ignore = "naive-css-in-js is not supported"]
    fn long_css_in_js() {
        let pass = &[
            "css` color: #aaaaaa; `;",
            "css` color: #abababab; `;",
            "css` stroke: url(#aaa); `;",
            "css` color: pink; `;",
            "css` background: linear-gradient(#aaaaaa, #ffffffff, #01234567); `;",
            "css` content: \"#abc\"; `;",
            "css` color: white /* #fff */; `;",
        ];
        let fail = &[reject_message(
            "css` color: #aaa; `;",
            "css` color: #aaaaaa; `;",
            expected("#aaa", "#aaaaaa"),
        )];

        Tester::new(NAME, json!(["long"]), pass, fail)
            .with_custom_syntax("naive-css-in-js")
            .with_fix(true)
            .test();
    }

    #[test]
    fn edge_cases_utf8_and_word_boundaries() {
        let short_pass = &[
            "/* 日本語 #ffffff */ a { color: #fff; }",
            "a { stroke: URL(#aaaaaa); }",
            "a { background: linear-gradient(#aaa, #ffff, #01234567); }",
            "a { mask: icon#ffffff; }",
        ];

        let short_fail = &[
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

        Tester::new(NAME, json!(["short"]), short_pass, short_fail)
            .with_fix(true)
            .test();

        let long_pass = &[
            "/* 日本語 #fff */ a { color: #ffffff; }",
            "a { stroke: URL(#aaa); }",
            "a { background: linear-gradient(#aaaaaa, #ffffffff, #01234567); }",
            "a { mask: icon#fff; }",
        ];

        let long_fail = &[reject_warnings(
            "a { background: linear-gradient(#abc, #00fc); }",
            "a { background: linear-gradient(#aabbcc, #0000ffcc); }",
            vec![
                (expected("#abc", "#aabbcc"), (1, 33, 1, 37)),
                (expected("#00fc", "#0000ffcc"), (1, 39, 1, 44)),
            ],
        )];

        Tester::new(NAME, json!(["long"]), long_pass, long_fail)
            .with_fix(true)
            .test();
    }
}
