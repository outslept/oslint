//! Requires or disallows an alpha channel for hex colors (`color-hex-alpha`).
//!
//!
//! # Checked Constructs
//!
//! 1. **Hex color tokens in declaration values**: Inspects valid 3-, 4-, 6-, and
//!    8-digit hex color words (`#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa`, matched
//!    case-insensitively) inside CSS declarations and preprocessor variable
//!    declarations (such as SCSS `$var: #fff`).
//! 2. **Ignored constructs**:
//!    - `url(...)` function arguments (`isUrlFunction(node)`), such as
//!      `url(#fff)` or `url(icon.svg#fff)`.
//!    - Invalid hex lengths (`#12`, `#12345`, `#1234567`) and non-hex tokens.
//!    - SCSS interpolations such as `#{f}` or `#{$var}`.
//!    - Hex-like tokens inside comments or quoted strings.

use oxc_css_parser::ast::Stylesheet;
use serde_json::Value;

use crate::{context::LintContext, rules::Rule, utils::scan::for_each_hex_color_in_declarations};

/// Primary option mode for [`ColorHexAlpha`].
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// Require an alpha channel in all hex colors (`#rgba` or `#rrggbbaa`).
    Always,
    /// Disallow an alpha channel in all hex colors (`#rgb` or `#rrggbb`).
    #[default]
    Never,
}

crate::define_stx_lint! {
    /// Require or disallow alpha channel for hex colors.
    ///
    /// Enforces either `"always"` (4- or 8-digit hex colors with an explicit alpha channel) or
    /// `"never"` (3- or 6-digit hex colors without an alpha channel) across declaration values,
    /// ignoring `url(...)` functions and preprocessor interpolations.
    "color-hex-alpha", style,
    short_description = "Require or disallow alpha channel for hex colors.";
    #[derive(Debug, Default, Clone)]
    pub struct ColorHexAlpha {
        /// Configured hex alpha mode (`"always"` or `"never"`).
        mode: Mode,
    }
}

impl ColorHexAlpha {
    /// Constructs [`ColorHexAlpha`] from the rule's primary option.
    ///
    /// Returns `None` if the primary option is neither `"always"` nor `"never"`.
    #[must_use]
    pub fn from_primary(primary: &Value) -> Option<Self> {
        let mode = match primary.as_str()? {
            "always" => Mode::Always,
            "never" => Mode::Never,
            _ => return None,
        };
        Some(Self { mode })
    }

    /// Formats the diagnostic message when `"always"` is configured and a hex color lacks alpha.
    #[inline]
    #[must_use]
    fn expected_message(hex: &str) -> String {
        format!("Expected alpha channel in \"{hex}\"")
    }

    /// Formats the diagnostic message when `"never"` is configured and a hex color has alpha.
    #[inline]
    #[must_use]
    fn rejected_message(hex: &str) -> String {
        format!("Expected no alpha channel in \"{hex}\"")
    }
}

impl Rule for ColorHexAlpha {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn check_stylesheet<'a>(&self, _ast: &'a Stylesheet<'a>, ctx: &mut LintContext<'a>) {
        for_each_hex_color_in_declarations(ctx.source, |word, span| {
            let has_alpha = has_alpha_channel(word);
            match self.mode {
                Mode::Always if !has_alpha => {
                    ctx.report(self.name(), span, Self::expected_message(word));
                }
                Mode::Never if has_alpha => {
                    ctx.report(self.name(), span, Self::rejected_message(word));
                }
                _ => {}
            }
        });
    }
}

/// Returns `true` if `hex` has an alpha channel (4-digit `#rgba` or 8-digit `#rrggbbaa`).
#[inline]
#[must_use]
fn has_alpha_channel(hex: &str) -> bool {
    hex.len() == 5 || hex.len() == 9
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::ColorHexAlpha;
    use crate::tester::{Tester, reject, reject_warnings};

    const NAME: &str = ColorHexAlpha::NAME;

    fn expected(hex: &str) -> String {
        ColorHexAlpha::expected_message(hex)
    }

    fn rejected(hex: &str) -> String {
        ColorHexAlpha::rejected_message(hex)
    }

    #[test]
    fn always() {
        let pass = &[
            "a { color: #ffff; }",
            "a { color: #ffffffff; }",
            "a { background: linear-gradient(to left, #fffa, #000000aa 100%); }",
            "a { background: url(#fff); }",
        ];

        let fail = &[
            reject("a { color: #fff; }", None, expected("#fff"), (1, 12, 1, 16)),
            reject(
                "a { color: #ffffff; }",
                None,
                expected("#ffffff"),
                (1, 12, 1, 19),
            ),
            reject_warnings(
                "a { background: linear-gradient(to left, #fff, #000000 100%); }",
                None,
                vec![
                    (expected("#fff"), (1, 42, 1, 46)),
                    (expected("#000000"), (1, 48, 1, 55)),
                ],
            ),
        ];

        Tester::new(NAME, json!(["always"]), pass, fail).test();
    }

    #[test]
    fn never() {
        let pass = &["a { color: #fff; }", "a { color: #ffffff; }"];

        let fail = &[reject(
            "a { color: #ffff; }",
            None,
            rejected("#ffff"),
            (1, 12, 1, 17),
        )];

        Tester::new(NAME, json!(["never"]), pass, fail).test();
    }

    #[test]
    fn always_scss() {
        let pass = &["a { color: #{f}; }", "$var: #ffff;"];
        let fail = &[reject("$var: #fff", None, expected("#fff"), (1, 7, 1, 11))];

        Tester::new(NAME, json!(["always"]), pass, fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn edge_cases_utf8_and_word_boundaries() {
        let pass = &[
            "/* 日本語 #fff */ a { color: #ffff; }",
            "a { content: \"#fff\"; }",
            "a { background: URL(#fff); }",
            "a { color: #12; }",
            "a { color: #12345; }",
            "a { color: #1234567; }",
            "a { color: #ggg; }",
            "a#fff { color: #ffff; }",
            "a:hover, b#fff { color: #ffff; }",
            "a { mask: icon#fff; }",
        ];

        let fail = &[
            reject(
                "/* Кириллица */ a { color: #FFF; }",
                None,
                expected("#FFF"),
                (1, 28, 1, 32),
            ),
            reject(
                "a { color: var(--цвет, #abcdef); }",
                None,
                expected("#abcdef"),
                (1, 24, 1, 31),
            ),
        ];

        Tester::new(NAME, json!(["always"]), pass, fail).test();

        let never_pass = &[
            "a { background: url(#ffff); }",
            "a { content: \"#ffffffff\"; }",
        ];
        let never_fail = &[
            reject(
                "a { color: #FFFFFFFF; }",
                None,
                rejected("#FFFFFFFF"),
                (1, 12, 1, 21),
            ),
            reject_warnings(
                "a { background: linear-gradient(#fffa, #000000aa); }",
                None,
                vec![
                    (rejected("#fffa"), (1, 33, 1, 38)),
                    (rejected("#000000aa"), (1, 40, 1, 49)),
                ],
            ),
        ];

        Tester::new(NAME, json!(["never"]), never_pass, never_fail).test();
    }
}
