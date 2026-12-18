//! Requires or disallows an alpha channel for hex colors (`color-hex-alpha`).
//!
//! # Checked constructs
//!
//! 1. **Hex color words** (`#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa`, case-insensitive) in
//!    declaration values, including SCSS variable declarations (`$var: #fff`).
//! 2. **Ignored**: `url(...)` arguments, words of any other length (`#12`, `#12345`),
//!    interpolations (`#{f}`), comments and strings, selectors and at-rule preludes.

use memchr::{memchr, memchr_iter};
use oxc_css_parser::Span;
use serde_json::Value;

use crate::{
    context::LintContext,
    lint::semantic::{AstKind, AstNode},
    rules::CssRule,
    utils::{
        ast::{decl_value_span, sass_variable_value_span},
        scan::{ValueNode, parse_declaration_value_nodes},
    },
};

/// Primary option of [`ColorHexAlpha`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// Require an alpha channel (`#rgba` or `#rrggbbaa`).
    Always,
    /// Disallow an alpha channel (`#rgb` or `#rrggbb`).
    Never,
}

crate::define_oxstyle_rule! {
    /// Require or disallow alpha channel for hex colors.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/color-hex-alpha>
    ///
    /// ### What it does
    ///
    /// Enforces either `"always"` (4- or 8-digit hex colors) or `"never"` (3- or 6-digit hex
    /// colors) in declaration values, ignoring `url(...)` arguments and interpolations.
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to enforce a convention. A
    /// [hex color](https://developer.mozilla.org/en-US/docs/Web/CSS/Reference/Values/hex-color)
    /// can carry its alpha as a fourth pair of digits, e.g. `#00000080`. Choose one for
    /// consistency.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// a { color: #fff; }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// a { color: #fffa; }
    /// ```
    "color-hex-alpha", style,
    short_description = "Require or disallow alpha channel for hex colors.";
    #[derive(Debug, Clone, Copy)]
    pub struct ColorHexAlpha {
        /// Configured mode (`"always"` or `"never"`).
        mode: Mode,
    }
}

impl ColorHexAlpha {
    /// Message for `"always"`: the hex color has no alpha channel.
    fn expected_message(hex: &str) -> String {
        format!("Expected alpha channel in \"{hex}\"")
    }

    /// Message for `"never"`: the hex color has an alpha channel.
    fn rejected_message(hex: &str) -> String {
        format!("Expected no alpha channel in \"{hex}\"")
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
                    let has_alpha = matches!(word.len(), 5 | 9);
                    let message = match (self.mode, has_alpha) {
                        (Mode::Always, false) => Self::expected_message(word),
                        (Mode::Never, true) => Self::rejected_message(word),
                        _ => continue,
                    };
                    let span = Span {
                        start: base + *start as u32,
                        end: base + *end as u32,
                    };
                    ctx.report(Self::NAME, span, message);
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

impl CssRule for ColorHexAlpha {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let mode = match primary?.as_str()? {
            "always" => Mode::Always,
            "never" => Mode::Never,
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

crate::impl_rule_runner!(ColorHexAlpha, run = [Declaration, SassVariableDeclaration]);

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

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::ColorHexAlpha;
    use crate::{
        rules::CssRule,
        tester::{Tester, reject, reject_warnings},
    };

    const NAME: &str = ColorHexAlpha::NAME;

    fn expected(hex: &str) -> String {
        ColorHexAlpha::expected_message(hex)
    }

    fn rejected(hex: &str) -> String {
        ColorHexAlpha::rejected_message(hex)
    }

    #[test]
    fn stylelint_always() {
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
    fn stylelint_never() {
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
    fn stylelint_always_scss() {
        let pass = &["a { color: #{f}; }", "$var: #ffff;"];
        let fail = &[reject("$var: #fff", None, expected("#fff"), (1, 7, 1, 11))];
        Tester::new(NAME, json!(["always"]), pass, fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn hex_colors_are_whole_words_in_declaration_values() {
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
    }

    #[test]
    fn never_mode_reports_four_and_eight_digit_colors_only() {
        let pass = &[
            "a { background: url(#ffff); }",
            "a { content: \"#ffffffff\"; }",
        ];
        let fail = &[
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
        Tester::new(NAME, json!(["never"]), pass, fail).test();
    }

    #[test]
    fn scss_maps_are_checked_and_mixin_arguments_are_not() {
        let pass = &["@include foo(#fff);"];
        let fail = &[reject(
            "$map: (a: #fff);",
            None,
            expected("#fff"),
            (1, 11, 1, 15),
        )];
        Tester::new(NAME, json!(["always"]), pass, fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn only_always_and_never_enable_the_rule() {
        for primary in [json!("sometimes"), json!(true), json!(1)] {
            assert!(ColorHexAlpha::from_configuration(Some(&primary), None).is_none());
        }
        assert!(ColorHexAlpha::from_configuration(None, None).is_none());
    }
}
