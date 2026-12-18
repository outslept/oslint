//! Disallows non-standard direction values in linear gradient functions (`function-linear-gradient-no-nonstandard-direction`).
//!

//!
//! # Checked Constructs
//!
//! 1. **Standard `linear-gradient()`**: Requires side or corner directions in
//!    unprefixed `linear-gradient()` calls to be prefixed with `to ` (e.g.
//!    `to top`, `to bottom right`), and rejects repeated sides (e.g.
//!    `to top top`).
//! 2. **Vendor-prefixed `-*-linear-gradient()`**: Requires legacy side or
//!    corner directions in `-webkit-`, `-moz-`, `-o-`, and `-ms-linear-gradient()`
//!    calls to omit the `to ` prefix (e.g. `top`, `bottom right`).
//! 3. **Angle arguments**: If the first argument begins with a digit or `.`,
//!    it must be a valid angle with a `deg`, `grad`, `rad`, or `turn` unit.
//! 4. **Ignored constructs**: Skips `repeating-linear-gradient()`, `url(...)`,
//!    first arguments starting with `var(`, modern color space interpolation
//!    clauses containing the `in` keyword (e.g. `to right in oklab`), color-stop
//!    first arguments (e.g. `#fff`, `rgba(...)`), and non-standard preprocessor
//!    values (`$var`, `@var`, `#{...}`).

use oxc_css_parser::{Span, ast::Declaration};

use crate::{
    context::LintContext,
    utils::{ValueTokenKind, is_standard_syntax_value, tokenize_value},
};

const NAME: &str = FunctionLinearGradientNoNonstandardDirection::NAME;
const SIDES: [&str; 4] = ["top", "left", "bottom", "right"];

/// Diagnostic message reported when a linear-gradient direction is non-standard.
pub const REJECTED_MESSAGE: &str = "Nonstandard direction";

crate::define_oxstyle_rule! {
    /// Reports nonstandard directions in `linear-gradient()` and its vendor-prefixed forms.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/function-linear-gradient-no-nonstandard-direction>
    ///
    /// ### What it does
    ///
    /// Set the primary option to `true`. Use `to` before sides in unprefixed
    /// gradients, omit it in legacy prefixed forms, and include units with
    /// numeric angles. The rule skips `repeating-linear-gradient()` and
    /// first arguments containing a color interpolation clause such as `in oklab`.
    ///
    /// ```css
    /// a { background: linear-gradient(top, red, blue); } /* reported */
    /// a { background: linear-gradient(to top, red, blue); } /* passes */
    /// ```
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to avoid declarations that browsers ignore. A direction without `to`, e.g.
    /// `linear-gradient(top, red, blue)`,
    /// [invalidates the whole declaration](https://developer.mozilla.org/en-US/docs/Web/CSS/Reference/Values/gradient/linear-gradient#side-or-corner).
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// .foo { background: linear-gradient(top, #fff, #000); }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// .foo { background: linear-gradient(to top, #fff, #000); }
    /// ```
    "function-linear-gradient-no-nonstandard-direction", correctness,
    recommended = true,
    short_description = "Disallow non-standard direction values in linear gradient functions";

    #[derive(Debug, Default, Clone)]
    pub struct FunctionLinearGradientNoNonstandardDirection;
}

impl crate::rules::CssRule for FunctionLinearGradientNoNonstandardDirection {
    fn from_configuration(
        _primary: Option<&serde_json::Value>,
        _secondary: Option<&serde_json::Value>,
    ) -> Option<Self> {
        Some(FunctionLinearGradientNoNonstandardDirection)
    }
    fn run<'a>(
        &self,
        node: &crate::lint::semantic::AstNode<'a>,
        ctx: &mut crate::lint::context::LintContext<'a>,
    ) {
        let crate::lint::semantic::AstKind::Declaration(decl) = node.kind() else {
            return;
        };
        self.check_declaration(decl, ctx);
    }
}

crate::impl_rule_runner!(
    FunctionLinearGradientNoNonstandardDirection,
    run = [Declaration]
);

impl FunctionLinearGradientNoNonstandardDirection {
    fn check_declaration<'a>(&self, decl: &'a Declaration<'a>, ctx: &mut LintContext<'a>) {
        let span = Span {
            start: decl.colon_span.end,
            end: decl
                .important
                .as_ref()
                .map_or(decl.span.end, |imp| imp.span.start),
        };
        if !ctx.slice(span).contains('(') {
            return;
        }

        let tokens = tokenize_value(ctx.source, span);
        let mut url_depth = 0usize;

        for (i, token) in tokens.iter().enumerate() {
            if url_depth > 0 {
                if token.kind == ValueTokenKind::Function || token.raw == "(" {
                    url_depth += 1;
                } else if token.raw == ")" {
                    url_depth -= 1;
                }
                continue;
            }
            if token.kind != ValueTokenKind::Function {
                continue;
            }

            let name = token.raw.to_ascii_lowercase();
            let legacy = match name.as_str() {
                "linear-gradient(" => false,
                "-webkit-linear-gradient("
                | "-moz-linear-gradient("
                | "-o-linear-gradient("
                | "-ms-linear-gradient(" => true,
                "url(" => {
                    url_depth = 1;
                    continue;
                }
                _ => continue,
            };

            let mut depth = 0usize;
            let mut end = span.end;
            for arg in &tokens[i + 1..] {
                match arg.raw {
                    "," | ")" if depth == 0 => {
                        end = arg.span.start;
                        break;
                    }
                    "(" | "[" | "{" => depth += 1,
                    ")" | "]" | "}" => depth = depth.saturating_sub(1),
                    _ if arg.kind == ValueTokenKind::Function => depth += 1,
                    _ => {}
                }
            }

            let start = token.span.end;
            let arg = ctx.slice_range(start, end).trim_end();
            if is_nonstandard(arg.trim_start(), legacy) {
                ctx.report(
                    NAME,
                    Span {
                        start,
                        end: start + arg.len() as u32,
                    },
                    REJECTED_MESSAGE,
                );
            }
        }
    }
}

/// Returns `true` if `arg` (the trimmed first argument of a linear gradient)
/// is a non-standard direction or angle.
#[must_use]
fn is_nonstandard(arg: &str, legacy: bool) -> bool {
    if !is_standard_syntax_value(arg) {
        return false;
    }

    let arg = arg.to_ascii_lowercase();
    if arg.starts_with("var(")
        || arg
            .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .any(|word| word == "in")
    {
        return false;
    }

    let angle_char = |c: char| c.is_ascii_digit() || c == '.';
    if arg.starts_with(angle_char) {
        return !matches!(
            arg.trim_start_matches(angle_char),
            "deg" | "grad" | "rad" | "turn"
        );
    }

    if !SIDES.iter().any(|side| arg.contains(side)) {
        return false;
    }

    let direction = if legacy {
        arg.as_str()
    } else if let Some(direction) = arg.strip_prefix("to ") {
        direction
    } else {
        return true;
    };

    let mut sides = direction.split(' ');
    let first = sides.next().unwrap_or_default();
    !SIDES.contains(&first)
        || sides
            .next()
            .is_some_and(|second| second == first || !SIDES.contains(&second))
        || sides.next().is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    #[test]
    fn stylelint_standard_suite() {
        let pass = vec![
            ".foo { background: linear-gradient(to top, #fff, #000); }",
            ".foo { background: lInEaR-gRaDiEnT(to top, #fff, #000); }",
            ".foo { background: LINEAR-GRADIENT(to top, #fff, #000); }",
            ".foo { background: linear-gradient(to bottom, #fff, #000); }",
            ".foo { background: linear-gradient(  to right, #fff, #000); }",
            ".foo { background: linear-gradient(to left  , #fff, #000); }",
            ".foo { background: linear-gradient( to top left, #fff, #000); }",
            ".foo { background: linear-gradient(\n\tto left top, \n\t#fff, #000); }",
            ".foo { background: linear-gradient(to bottom right, #fff, #000); }",
            ".foo { background: linear-gradient(to right bottom, #fff, #000); }",
            ".foo { background: linear-gradient(45deg, #fff, #000); }",
            ".foo { background: linear-gradient(100grad, #fff, #000); }",
            ".foo { background: linear-gradient(0.25turn, #fff, #000); }",
            ".foo { background: linear-gradient(1.57rad, #fff, #000); }",
            ".foo { background: linear-gradient(#fff, #000); }",
            ".foo { background: linear-gradient(black, white); }",
            ".foo { background: linear-gradient(in srgb to top, #fff, #000); }",
            ".foo { background: linear-gradient(to top in srgb, #fff, #000); }",
            ".foo { background: linear-gradient(rgba(255, 255, 255, 0.5) 0%, #000); }",
            ".foo { background: -webkit-linear-gradient(top, #fff, #000); }",
            ".foo { background: -moz-linear-gradient(top, #fff, #000); }",
            ".foo { background: -o-linear-gradient(top, #fff, #000); }",
            ".foo { background: url(foo.png), -webkit-linear-gradient(bottom, #fff, #000 ); }",
            ".foo { background: -webkit-linear-gradient(bottom, #fff, #000 ), url(foo.png); }",
            ".foo { background: url(foo.png), -moz-linear-gradient(bottom, #fff, #000 ); }",
            ".foo { background: -moz-linear-gradient(bottom, #fff, #000 ), url(foo.png); }",
            ".foo { background: url(foo.png), -o-linear-gradient(bottom, #fff, #000 ); }",
            ".foo { background: -o-linear-gradient(bottom, #fff, #000 ), url(foo.png); }",
            ".foo { background: url(foo.png), -webkit-linear-gradient(bottom, #fff, #000 ), url(bar.png); }",
            ".foo { background: url(foo.png), -moz-linear-gradient(bottom, #fff, #000 ), url(bar.png); }",
            ".foo { background: url(foo.png), -o-linear-gradient(bottom, #fff, #000 ), url(bar.png); }",
            ".foo { background: url(foo.png), -ms-linear-gradient(bottom, #fff, #000 ), url(bar.png); }",
            ".foo { background: linear-gradient(var(--stop)); }",
            ".foo { background: linear-gradient(var(--tw-gradient-stops)); }",
            ".foo { background: linear-gradient(var(--gradient-stop-1), var(--gradient-stop-2)); }",
            ".foo { background: linear-gradient(var(--stop-color)); }",
        ];

        let fail = vec![
            reject(
                ".foo { background: linear-gradient(bottom, #fff, #000); }",
                None,
                REJECTED_MESSAGE,
                (1, 36, 1, 42),
            ),
            reject(
                ".foo { background: lInEaR-gRaDiEnT(bottom, #fff, #000); }",
                None,
                REJECTED_MESSAGE,
                (1, 36, 1, 42),
            ),
            reject(
                ".foo { background: LINEAR-GRADIENT(bottom, #fff, #000); }",
                None,
                REJECTED_MESSAGE,
                (1, 36, 1, 42),
            ),
            reject(
                ".foo { background: linear-gradient(bOtToM, #fff, #000); }",
                None,
                REJECTED_MESSAGE,
                (1, 36, 1, 42),
            ),
            reject(
                ".foo { background: linear-gradient(BOTTOM, #fff, #000); }",
                None,
                REJECTED_MESSAGE,
                (1, 36, 1, 42),
            ),
            reject(
                ".foo { background: linear-gradient(top, #fff, #000); }",
                None,
                REJECTED_MESSAGE,
                (1, 36, 1, 39),
            ),
            reject(
                ".foo { background: linear-gradient(left, #fff, #000); }",
                None,
                REJECTED_MESSAGE,
                (1, 36, 1, 40),
            ),
            reject(
                ".foo { background: linear-gradient(right, #fff, #000); }",
                None,
                REJECTED_MESSAGE,
                (1, 36, 1, 41),
            ),
            reject(
                ".foo { background: linear-gradient(to top top, #fff, #000); }",
                None,
                REJECTED_MESSAGE,
                (1, 36, 1, 46),
            ),
            reject(
                ".foo { background: linear-gradient(45, #fff, #000); }",
                None,
                REJECTED_MESSAGE,
                (1, 36, 1, 38),
            ),
            reject(
                ".foo { background: linear-gradient(0.25, #fff, #000); }",
                None,
                REJECTED_MESSAGE,
                (1, 36, 1, 40),
            ),
            reject(
                ".foo { background: linear-gradient(1.577, #fff, #000); }",
                None,
                REJECTED_MESSAGE,
                (1, 36, 1, 41),
            ),
            reject(
                ".foo { background: linear-gradient(topin, #fff, #000); }",
                None,
                REJECTED_MESSAGE,
                (1, 36, 1, 41),
            ),
            reject(
                ".foo { background: -webkit-linear-gradient(to bottom, #fff, #000 ); }",
                None,
                REJECTED_MESSAGE,
                (1, 44, 1, 53),
            ),
            reject(
                ".foo { background: -moz-linear-gradient(to bottom, #fff, #000 ); }",
                None,
                REJECTED_MESSAGE,
                (1, 41, 1, 50),
            ),
            reject(
                ".foo { background: -o-linear-gradient(to bottom, #fff, #000 ); }",
                None,
                REJECTED_MESSAGE,
                (1, 39, 1, 48),
            ),
            reject(
                ".foo { background: url(foo.png), -webkit-linear-gradient(to bottom, #fff, #000); }",
                None,
                REJECTED_MESSAGE,
                (1, 58, 1, 67),
            ),
            reject(
                ".foo { background: url(foo.png), -moz-linear-gradient(to bottom, #fff, #000); }",
                None,
                REJECTED_MESSAGE,
                (1, 55, 1, 64),
            ),
            reject(
                ".foo { background: url(foo.png), -o-linear-gradient(to bottom, #fff, #000); }",
                None,
                REJECTED_MESSAGE,
                (1, 53, 1, 62),
            ),
            reject(
                ".foo { background: -webkit-linear-gradient(to bottom, #fff, #000), url(foo.png); }",
                None,
                REJECTED_MESSAGE,
                (1, 44, 1, 53),
            ),
            reject(
                ".foo { background: url(foo.png), -moz-linear-gradient(to bottom, #fff, #000), url(foo.png); }",
                None,
                REJECTED_MESSAGE,
                (1, 55, 1, 64),
            ),
            reject(
                ".foo { background: -o-linear-gradient(to bottom, #fff, #000 ), url(foo.png); }",
                None,
                REJECTED_MESSAGE,
                (1, 39, 1, 48),
            ),
            reject(
                ".foo { background: url(foo.png), -webkit-linear-gradient(to bottom, #fff, #000), url(bar.png); }",
                None,
                REJECTED_MESSAGE,
                (1, 58, 1, 67),
            ),
            reject(
                ".foo { background: url(foo.png), -moz-linear-gradient(to bottom, #fff, #000), url(bar.png); }",
                None,
                REJECTED_MESSAGE,
                (1, 55, 1, 64),
            ),
            reject(
                ".foo { background: url(foo.png), -o-linear-gradient(to bottom, #fff, #000), url(bar.png); }",
                None,
                REJECTED_MESSAGE,
                (1, 53, 1, 62),
            ),
            reject(
                ".foo { background: url(foo.png), -ms-linear-gradient(to bottom, #fff, #000), url(bar.png); }",
                None,
                REJECTED_MESSAGE,
                (1, 54, 1, 63),
            ),
        ];

        Tester::new(NAME, json!(true), &pass, &fail).test();
    }

    #[test]
    fn stylelint_scss_suite() {
        let pass = vec![
            ".foo { background: linear-gradient($purple-top, $purple-bottom); }",
            ".foo { background: linear-gradient(    $purple-top, $purple-bottom); }",
            ".foo { background: linear-gradient($to-top, $purple-bottom); }",
        ];
        let fail = vec![reject(
            ".foo { background: linear-gradient(top, $purple-bottom); }",
            None,
            REJECTED_MESSAGE,
            (1, 36, 1, 39),
        )];

        Tester::new(NAME, json!(true), &pass, &fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn distinguishes_modern_and_legacy_directions_from_color_stops() {
        Tester::new(
            NAME,
            json!(true),
            [
                "a { x: -WebKit-linear-gradient(bottom right, red, blue); }",
                "a { x: linear-gradient(to right in oklab, red, blue); }",
                "a { x: linear-gradient(.25turn, red, blue); }",
                "a { x: linear-gradient(var(--top, red), blue); }",
                "a { x: linear-gradient(rgb(1, 2, 3), blue); }",
                "a { x: repeating-linear-gradient(bottom, red, blue); }",
                "a { x: url(linear-gradient(top, red, blue)); }",
                "a { x: linear-gradient(#{$direction}, red, blue); }",
                "a { x: linear-gradient(@top-color, red, blue); }",
            ],
            [
                reject(
                    "a { x: linear-gradient(  top  , red, blue); }",
                    None,
                    REJECTED_MESSAGE,
                    (1, 24, 1, 29),
                ),
                reject(
                    "a { x: -ms-linear-gradient(to top, red, blue); }",
                    None,
                    REJECTED_MESSAGE,
                    (1, 28, 1, 34),
                ),
                reject(
                    "a { x: linear-gradient(45px, red, blue); }",
                    None,
                    REJECTED_MESSAGE,
                    (1, 24, 1, 28),
                ),
                reject(
                    "a { x: linear-gradient(to top bottom right, red, blue) !important; }",
                    None,
                    REJECTED_MESSAGE,
                    (1, 24, 1, 43),
                ),
                reject_warnings(
                    "a { x: linear-gradient(top, red, blue), -webkit-linear-gradient(to left, red, blue); }",
                    None,
                    vec![
                        (REJECTED_MESSAGE.to_string(), (1, 24, 1, 27)),
                        (REJECTED_MESSAGE.to_string(), (1, 65, 1, 72)),
                    ],
                ),
            ],
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }
}
