//! Specifies lowercase or uppercase for CSS function names (`function-name-case`).
//!

//!
//! # Checked Constructs
//!
//! 1. **Standard declaration value functions**: Walks all function calls in
//!    standard declaration values and enforces `"lower"` or `"upper"` casing.
//! 2. **Canonical camelCase transform functions**: When the primary option is
//!    `"lower"`, the CSS Transforms specification's camelCase function names
//!    (`translateX`, `translateY`, `translateZ`, `scaleX`, `scaleY`, `scaleZ`,
//!    `rotateX`, `rotateY`, `rotateZ`, `skewX`, `skewY`) are normalized to
//!    their canonical camelCase spelling rather than all-lowercase.
//! 3. **Ignored constructs**: Skips non-standard declaration values (such as
//!    Sass maps, lists, or values containing preprocessor interpolation),
//!    non-standard function syntax (`#{...}(...)`, `${...}(...)`), tokens
//!    inside `url(...)` arguments, and function names matching
//!    `ignoreFunctions`.

use oxc_css_parser::ast::Declaration;
use serde_json::{Map, Value};

use crate::{
    context::LintContext,
    diagnostic::Fix,
    utils::{
        CAMEL_CASE_FUNCTIONS, OptionMatcher, ValueTokenKind, decl_value_span,
        is_standard_syntax_function, is_standard_syntax_value, options_matches,
        parse_option_matchers, tokenize_value,
    },
};

const NAME: &str = FunctionNameCase::NAME;

/// Target casing mode for [`FunctionNameCase`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaseMode {
    /// Enforce lowercase function names (preserving canonical camelCase transform functions).
    Lower,
    /// Enforce uppercase function names.
    Upper,
}

crate::define_oxstyle_rule! {
    /// Enforces lowercase or uppercase CSS function names in declaration values.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/function-name-case>
    ///
    /// ### What it does
    ///
    /// Set the primary option to `"lower"` or `"upper"`. In `"lower"` mode,
    /// known camel-case spellings such as `translateX` are preserved. Use
    /// `ignoreFunctions` with a literal name, a `/regex/`, or an array of
    /// either. Auto-fix rewrites the name without changing its arguments.
    ///
    /// ```css
    /// a { transform: TranslateX(0); } /* fixes to translateX(0) with "lower" */
    /// ```
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to enforce a convention, as function names are
    /// [case-insensitive](https://www.w3.org/TR/CSS21/syndata.html#characters). For example,
    /// require lowercase, as the specifications write them.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// a {
    ///   width: Calc(5% - 10em);
    /// }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// a {
    ///   width: calc(5% - 10em);
    /// }
    /// ```
    "function-name-case", style,
    fix = fix,
    short_description = "Specify lowercase or uppercase for function names";

    #[derive(Debug, Clone)]
    pub struct FunctionNameCase {
        /// Target case mode (`"lower"` or `"upper"`).
        mode: CaseMode,
        /// Function name matchers exempted via `ignoreFunctions`.
        ignore_functions: Vec<OptionMatcher>,
    }
}

impl FunctionNameCase {
    /// Constructs the rule from the primary [`CaseMode`] and optional secondary options.
    #[must_use]
    pub fn new(mode: CaseMode, secondary: Option<&Map<String, Value>>) -> Self {
        Self {
            mode,
            ignore_functions: parse_option_matchers(secondary, "ignoreFunctions"),
        }
    }
}

/// Formats the diagnostic message when a function name does not match the expected case.
#[inline]
#[must_use]
pub fn expected_message(actual: &str, expected: &str) -> String {
    format!("Expected \"{actual}\" to be \"{expected}\"")
}

impl crate::rules::CssRule for FunctionNameCase {
    fn from_configuration(
        primary: Option<&serde_json::Value>,
        secondary: Option<&serde_json::Value>,
    ) -> Option<Self> {
        let primary = primary?;
        let secondary_map = secondary.and_then(serde_json::Value::as_object);
        let mode = if primary.as_str() == Some("upper") {
            CaseMode::Upper
        } else {
            CaseMode::Lower
        };
        Some(FunctionNameCase::new(mode, secondary_map))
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

crate::impl_rule_runner!(FunctionNameCase, run = [Declaration]);

impl FunctionNameCase {
    fn check_declaration<'a>(&self, decl: &'a Declaration<'a>, ctx: &mut LintContext<'a>) {
        let Some(value_span) = decl_value_span(ctx.source, decl) else {
            return;
        };
        let value = ctx.slice(value_span);
        if !value.contains('(') || !is_standard_syntax_value(value) {
            return;
        }

        let mut url_depth = 0usize;
        for token in tokenize_value(ctx.source, value_span) {
            if url_depth > 0 {
                if token.kind == ValueTokenKind::CloseParen {
                    url_depth -= 1;
                } else if token.kind == ValueTokenKind::Function || token.raw == "(" {
                    url_depth += 1;
                }
                continue;
            }
            if token.kind != ValueTokenKind::Function {
                continue;
            }

            let name = token.raw.strip_suffix('(').unwrap_or(token.raw);
            url_depth = usize::from(name.eq_ignore_ascii_case("url"));
            if !is_standard_syntax_function(name) || options_matches(&self.ignore_functions, name) {
                continue;
            }

            let expected = match self.mode {
                CaseMode::Lower => CAMEL_CASE_FUNCTIONS
                    .iter()
                    .find(|known| known.eq_ignore_ascii_case(name))
                    .map_or_else(|| name.to_lowercase(), |known| (*known).to_owned()),
                CaseMode::Upper => name.to_uppercase(),
            };

            if name != expected {
                let mut span = token.span;
                span.end -= 1;
                ctx.report_with_fix(
                    NAME,
                    span,
                    expected_message(name, &expected),
                    Fix::single(span, expected),
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    #[test]
    fn stylelint_lower_suite() {
        let pass = vec![
            "a { margin: calc(5% - 10em); }",
            "a { margin: calc(5%/*comment*/ - 10em); }",
            "a { background-image: linear-gradient(to right, white calc(100% - 50em), silver); }",
            "$map: (key: value,key2: value2)",
            "$map: (Key: Value, Key2: Value2)",
            "$list: (value, value2)",
            "$list: (Value, Value2)",
            "a::before { content: attr(data-foo\n); }",
            "a { padding: calc(1px * 2) calc(1px * 2); }",
            "a { padding: some-function(5px); }",
            "a { background: -webkit-radial-gradient(red, green, blue); }",
            "@media (max-width: 10px) { a { color: color(rgb(0, 0, 0) lightness(50%)); } }",
            "a { transform: translateX(0); }",
            "a { transform: scaleX(0); }",
            "a { transform: rotateX(0); }",
            "a { transform: skewX(0); }",
        ];

        let fail = vec![
            reject(
                "a { margin: Calc(5% - 10em); }",
                "a { margin: calc(5% - 10em); }",
                expected_message("Calc", "calc"),
                (1, 13, 1, 17),
            )
            .with_edit_info(0, (12, 13, "c")),
            reject(
                "a { margin: Calc(5%/*comment*/ - 10em); }",
                "a { margin: calc(5%/*comment*/ - 10em); }",
                expected_message("Calc", "calc"),
                (1, 13, 1, 17),
            )
            .with_edit_info(0, (12, 13, "c")),
            reject(
                "a { margin: cAlC(5% - 10em); }",
                "a { margin: calc(5% - 10em); }",
                expected_message("cAlC", "calc"),
                (1, 13, 1, 17),
            )
            .with_edit_info(0, (13, 16, "alc")),
            reject(
                "a { Margin: CALC(5% - 10em); }",
                "a { Margin: calc(5% - 10em); }",
                expected_message("CALC", "calc"),
                (1, 13, 1, 17),
            )
            .with_edit_info(0, (12, 16, "calc")),
            reject(
                "a { background-image: linear-gradient(to right, white Calc(100% - 50em), silver); }",
                "a { background-image: linear-gradient(to right, white calc(100% - 50em), silver); }",
                expected_message("Calc", "calc"),
                (1, 55, 1, 59),
            )
            .with_edit_info(0, (54, 55, "c")),
            reject(
                "a { background-image: linear-gradient(to right, white cAlC(100% - 50em), silver); }",
                "a { background-image: linear-gradient(to right, white calc(100% - 50em), silver); }",
                expected_message("cAlC", "calc"),
                (1, 55, 1, 59),
            )
            .with_edit_info(0, (55, 58, "alc")),
            reject(
                "a { background-image: linear-gradient(to right, white CALC(100% - 50em), silver); }",
                "a { background-image: linear-gradient(to right, white calc(100% - 50em), silver); }",
                expected_message("CALC", "calc"),
                (1, 55, 1, 59),
            )
            .with_edit_info(0, (54, 58, "calc")),
            reject(
                "a::before { content: Attr(data-foo\n); }",
                "a::before { content: attr(data-foo\n); }",
                expected_message("Attr", "attr"),
                (1, 22, 1, 26),
            )
            .with_edit_info(0, (21, 22, "a")),
            reject(
                "a::before { content: aTtR(data-foo\n); }",
                "a::before { content: attr(data-foo\n); }",
                expected_message("aTtR", "attr"),
                (1, 22, 1, 26),
            )
            .with_edit_info(0, (22, 25, "ttr")),
            reject(
                "a::before { content: ATTR(data-foo\n); }",
                "a::before { content: attr(data-foo\n); }",
                expected_message("ATTR", "attr"),
                (1, 22, 1, 26),
            )
            .with_edit_info(0, (21, 25, "attr")),
            reject(
                "a { padding: Calc(1px * 2) calc(1px * 2); }",
                "a { padding: calc(1px * 2) calc(1px * 2); }",
                expected_message("Calc", "calc"),
                (1, 14, 1, 18),
            )
            .with_edit_info(0, (13, 14, "c")),
            reject(
                "a { padding: calc(1px * 2) Calc(1px * 2); }",
                "a { padding: calc(1px * 2) calc(1px * 2); }",
                expected_message("Calc", "calc"),
                (1, 28, 1, 32),
            )
            .with_edit_info(0, (27, 28, "c")),
            reject(
                "a { padding: Some-function(5px); }",
                "a { padding: some-function(5px); }",
                expected_message("Some-function", "some-function"),
                (1, 14, 1, 27),
            )
            .with_edit_info(0, (13, 14, "s")),
            reject(
                "a { padding: some-Function(5px); }",
                "a { padding: some-function(5px); }",
                expected_message("some-Function", "some-function"),
                (1, 14, 1, 27),
            )
            .with_edit_info(0, (18, 19, "f")),
            reject(
                "a { padding: SOME-FUNCTION(5px); }",
                "a { padding: some-function(5px); }",
                expected_message("SOME-FUNCTION", "some-function"),
                (1, 14, 1, 27),
            )
            .with_edit_info(0, (13, 26, "some-function")),
            reject(
                "a { background: -WEBKIT-radial-gradient(red, green, blue); }",
                "a { background: -webkit-radial-gradient(red, green, blue); }",
                expected_message("-WEBKIT-radial-gradient", "-webkit-radial-gradient"),
                (1, 17, 1, 40),
            )
            .with_edit_info(0, (17, 23, "webkit")),
            reject(
                "@media (max-width: 10px) { a { color: Color(rgb(0, 0, 0) lightness(50%)); } }",
                "@media (max-width: 10px) { a { color: color(rgb(0, 0, 0) lightness(50%)); } }",
                expected_message("Color", "color"),
                (1, 39, 1, 44),
            )
            .with_edit_info(0, (38, 39, "c")),
            reject(
                "@media (max-width: 10px) { a { color: color(Rgb(0, 0, 0) lightness(50%)); } }",
                "@media (max-width: 10px) { a { color: color(rgb(0, 0, 0) lightness(50%)); } }",
                expected_message("Rgb", "rgb"),
                (1, 45, 1, 48),
            )
            .with_edit_info(0, (44, 45, "r")),
            reject(
                "@media (max-width: 10px) { a { color: color(rgb(0, 0, 0) Lightness(50%)); } }",
                "@media (max-width: 10px) { a { color: color(rgb(0, 0, 0) lightness(50%)); } }",
                expected_message("Lightness", "lightness"),
                (1, 58, 1, 67),
            )
            .with_edit_info(0, (57, 58, "l")),
            reject(
                "a { transform: TranslateX(0); }",
                "a { transform: translateX(0); }",
                expected_message("TranslateX", "translateX"),
                (1, 16, 1, 26),
            )
            .with_edit_info(0, (15, 16, "t")),
            reject(
                "a { transform: tRaNsLaTeX(0); }",
                "a { transform: translateX(0); }",
                expected_message("tRaNsLaTeX", "translateX"),
                (1, 16, 1, 26),
            )
            .with_edit_info(0, (16, 23, "ranslat")),
            reject(
                "a { transform: TRANSLATEX(0); }",
                "a { transform: translateX(0); }",
                expected_message("TRANSLATEX", "translateX"),
                (1, 16, 1, 26),
            )
            .with_edit_info(0, (15, 24, "translate")),
        ];

        Tester::new(NAME, json!("lower"), &pass, &fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_lower_ignore_functions() {
        let pass = vec![
            "a { color: somefunction(); }",
            "a { color: someFunction(); }",
            "a { color: getDefaultColor(); }",
            "a { color: get_default_color(); }",
        ];
        let fail = vec![
            reject(
                "a { color: OTHER-SOME-FUNCTION(); }",
                "a { color: other-some-function(); }",
                expected_message("OTHER-SOME-FUNCTION", "other-some-function"),
                (1, 12, 1, 31),
            )
            .with_edit_info(0, (11, 30, "other-some-function")),
            reject(
                "a { color: SoMeFuNcTiOn(); }",
                "a { color: somefunction(); }",
                expected_message("SoMeFuNcTiOn", "somefunction"),
                (1, 12, 1, 24),
            )
            .with_edit_info(0, (11, 22, "somefunctio")),
            reject(
                "a { color: SOMEFUNCTION(); }",
                "a { color: somefunction(); }",
                expected_message("SOMEFUNCTION", "somefunction"),
                (1, 12, 1, 24),
            )
            .with_edit_info(0, (11, 23, "somefunction")),
            reject(
                "a { color: GetColor(); }",
                "a { color: getcolor(); }",
                expected_message("GetColor", "getcolor"),
                (1, 12, 1, 20),
            )
            .with_edit_info(0, (11, 15, "getc")),
            reject(
                "a { color: Get_COLOR(); }",
                "a { color: get_color(); }",
                expected_message("Get_COLOR", "get_color"),
                (1, 12, 1, 21),
            )
            .with_edit_info(0, (11, 20, "get_color")),
        ];

        Tester::new(
            NAME,
            json!(["lower", {"ignoreFunctions": ["someFunction", "/^get.*$/"]}]),
            &pass,
            &fail,
        )
        .with_fix(true)
        .test();

        let regex_pass = vec!["a { color: someFunction(); }"];
        let regex_fail = vec![
            reject(
                "a { color: SoMeFuNcTiOn(); }",
                "a { color: somefunction(); }",
                expected_message("SoMeFuNcTiOn", "somefunction"),
                (1, 12, 1, 24),
            )
            .with_edit_info(0, (11, 22, "somefunctio")),
            reject(
                "a { color: SOMEFUNCTION(); }",
                "a { color: somefunction(); }",
                expected_message("SOMEFUNCTION", "somefunction"),
                (1, 12, 1, 24),
            )
            .with_edit_info(0, (11, 23, "somefunction")),
        ];

        Tester::new(
            NAME,
            json!(["lower", {"ignoreFunctions": ["/someFunction/"]}]),
            &regex_pass,
            &regex_fail,
        )
        .with_fix(true)
        .test();
    }

    #[test]
    fn stylelint_upper_suite() {
        let pass = vec![
            "a { margin: CALC(5% - 10em); }",
            "a { margin: CALC(5%/*comment*/ - 10em); }",
            "a { background-image: LINEAR-GRADIENT(to right, white CALC(100% - 50em), silver); }",
            "$map: (key: value,key2: value2)",
            "$map: (Key: Value, Key2: Value2)",
            "$list: (value, value2)",
            "$list: (Value, Value2)",
            "a::before { content: ATTR(data-foo\n); }",
            "a { padding: CALC(1px * 2) CALC(1px * 2); }",
            "a { padding: SOME-FUNCTION(5px); }",
            "a { background: -WEBKIT-RADIAL-GRADIENT(red, green, blue); }",
            "@media (max-width: 10px) { a { color: COLOR(RGB(0, 0, 0) LIGHTNESS(50%)); } }",
            "a { transform: TRANSLATEX(0); }",
        ];

        let fail = vec![
            reject(
                "a { margin: Calc(5% - 10em); }",
                "a { margin: CALC(5% - 10em); }",
                expected_message("Calc", "CALC"),
                (1, 13, 1, 17),
            )
            .with_edit_info(0, (13, 16, "ALC")),
            reject(
                "a { margin: cAlC(5% - 10em); }",
                "a { margin: CALC(5% - 10em); }",
                expected_message("cAlC", "CALC"),
                (1, 13, 1, 17),
            )
            .with_edit_info(0, (12, 15, "CAL")),
            reject(
                "a { Margin: calc(5% - 10em); }",
                "a { Margin: CALC(5% - 10em); }",
                expected_message("calc", "CALC"),
                (1, 13, 1, 17),
            )
            .with_edit_info(0, (12, 16, "CALC")),
            reject(
                "a { margin: CalC(5%/*comment*/ - 10em); }",
                "a { margin: CALC(5%/*comment*/ - 10em); }",
                expected_message("CalC", "CALC"),
                (1, 13, 1, 17),
            )
            .with_edit_info(0, (13, 15, "AL")),
            reject(
                "a { background-image: LINEAR-GRADIENT(to right, white Calc(100% - 50em), silver); }",
                "a { background-image: LINEAR-GRADIENT(to right, white CALC(100% - 50em), silver); }",
                expected_message("Calc", "CALC"),
                (1, 55, 1, 59),
            )
            .with_edit_info(0, (55, 58, "ALC")),
            reject(
                "a { background-image: LINEAR-GRADIENT(to right, white cAlC(100% - 50em), silver); }",
                "a { background-image: LINEAR-GRADIENT(to right, white CALC(100% - 50em), silver); }",
                expected_message("cAlC", "CALC"),
                (1, 55, 1, 59),
            )
            .with_edit_info(0, (54, 57, "CAL")),
            reject(
                "a { background-image: LINEAR-GRADIENT(to right, white calc(100% - 50em), silver); }",
                "a { background-image: LINEAR-GRADIENT(to right, white CALC(100% - 50em), silver); }",
                expected_message("calc", "CALC"),
                (1, 55, 1, 59),
            )
            .with_edit_info(0, (54, 58, "CALC")),
            reject(
                "a::before { content: Attr(data-foo\n); }",
                "a::before { content: ATTR(data-foo\n); }",
                expected_message("Attr", "ATTR"),
                (1, 22, 1, 26),
            )
            .with_edit_info(0, (22, 25, "TTR")),
            reject(
                "a::before { content: aTtR(data-foo\n); }",
                "a::before { content: ATTR(data-foo\n); }",
                expected_message("aTtR", "ATTR"),
                (1, 22, 1, 26),
            )
            .with_edit_info(0, (21, 24, "ATT")),
            reject(
                "a::before { content: attr(data-foo\n); }",
                "a::before { content: ATTR(data-foo\n); }",
                expected_message("attr", "ATTR"),
                (1, 22, 1, 26),
            )
            .with_edit_info(0, (21, 25, "ATTR")),
            reject(
                "a { padding: Calc(1px * 2) CALC(1px * 2); }",
                "a { padding: CALC(1px * 2) CALC(1px * 2); }",
                expected_message("Calc", "CALC"),
                (1, 14, 1, 18),
            )
            .with_edit_info(0, (14, 17, "ALC")),
            reject(
                "a { padding: CALC(1px * 2) Calc(1px * 2); }",
                "a { padding: CALC(1px * 2) CALC(1px * 2); }",
                expected_message("Calc", "CALC"),
                (1, 28, 1, 32),
            )
            .with_edit_info(0, (28, 31, "ALC")),
            reject(
                "a { padding: Some-function(5px); }",
                "a { padding: SOME-FUNCTION(5px); }",
                expected_message("Some-function", "SOME-FUNCTION"),
                (1, 14, 1, 27),
            )
            .with_edit_info(0, (14, 26, "OME-FUNCTION")),
            reject(
                "a { padding: some-Function(5px); }",
                "a { padding: SOME-FUNCTION(5px); }",
                expected_message("some-Function", "SOME-FUNCTION"),
                (1, 14, 1, 27),
            )
            .with_edit_info(0, (13, 26, "SOME-FUNCTION")),
            reject(
                "a { padding: some-function(5px); }",
                "a { padding: SOME-FUNCTION(5px); }",
                expected_message("some-function", "SOME-FUNCTION"),
                (1, 14, 1, 27),
            )
            .with_edit_info(0, (13, 26, "SOME-FUNCTION")),
            reject(
                "a { background: -WEBKIT-radial-gradient(red, green, blue); }",
                "a { background: -WEBKIT-RADIAL-GRADIENT(red, green, blue); }",
                expected_message("-WEBKIT-radial-gradient", "-WEBKIT-RADIAL-GRADIENT"),
                (1, 17, 1, 40),
            )
            .with_edit_info(0, (24, 39, "RADIAL-GRADIENT")),
            reject(
                "@media (max-width: 10px) { a { color: Color(RGB(0, 0, 0) LIGHTNESS(50%)); } }",
                "@media (max-width: 10px) { a { color: COLOR(RGB(0, 0, 0) LIGHTNESS(50%)); } }",
                expected_message("Color", "COLOR"),
                (1, 39, 1, 44),
            )
            .with_edit_info(0, (39, 43, "OLOR")),
            reject(
                "@media (max-width: 10px) { a { color: COLOR(Rgb(0, 0, 0) LIGHTNESS(50%)); } }",
                "@media (max-width: 10px) { a { color: COLOR(RGB(0, 0, 0) LIGHTNESS(50%)); } }",
                expected_message("Rgb", "RGB"),
                (1, 45, 1, 48),
            )
            .with_edit_info(0, (45, 47, "GB")),
            reject(
                "@media (max-width: 10px) { a { color: COLOR(RGB(0, 0, 0) Lightness(50%)); } }",
                "@media (max-width: 10px) { a { color: COLOR(RGB(0, 0, 0) LIGHTNESS(50%)); } }",
                expected_message("Lightness", "LIGHTNESS"),
                (1, 58, 1, 67),
            )
            .with_edit_info(0, (58, 66, "IGHTNESS")),
            reject(
                "a { transform: TranslateX(0); }",
                "a { transform: TRANSLATEX(0); }",
                expected_message("TranslateX", "TRANSLATEX"),
                (1, 16, 1, 26),
            )
            .with_edit_info(0, (16, 24, "RANSLATE")),
            reject(
                "a { transform: tRaNsLaTeX(0); }",
                "a { transform: TRANSLATEX(0); }",
                expected_message("tRaNsLaTeX", "TRANSLATEX"),
                (1, 16, 1, 26),
            )
            .with_edit_info(0, (15, 24, "TRANSLATE")),
            reject(
                "a { transform: translateX(0); }",
                "a { transform: TRANSLATEX(0); }",
                expected_message("translateX", "TRANSLATEX"),
                (1, 16, 1, 26),
            )
            .with_edit_info(0, (15, 24, "TRANSLATE")),
        ];

        Tester::new(NAME, json!("upper"), &pass, &fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_upper_ignore_functions() {
        let pass = vec![
            "a { color: Some-function(); }",
            "a { color: sOmE-FuNcTiOn(); }",
            "a { color: SOME-FUNCTION(); }",
            "a { color: some-function(); }",
            "a { color: getDefaultColor(); }",
            "a { color: get_default_color(); }",
        ];
        let fail = vec![
            reject(
                "a { color: other-some-function(); }",
                "a { color: OTHER-SOME-FUNCTION(); }",
                expected_message("other-some-function", "OTHER-SOME-FUNCTION"),
                (1, 12, 1, 31),
            )
            .with_edit_info(0, (11, 30, "OTHER-SOME-FUNCTION")),
            reject(
                "a { color: SoMe-FuNcTiOn(); }",
                "a { color: SOME-FUNCTION(); }",
                expected_message("SoMe-FuNcTiOn", "SOME-FUNCTION"),
                (1, 12, 1, 25),
            )
            .with_edit_info(0, (12, 24, "OME-FUNCTION")),
            reject(
                "a { color: GetColor(); }",
                "a { color: GETCOLOR(); }",
                expected_message("GetColor", "GETCOLOR"),
                (1, 12, 1, 20),
            )
            .with_edit_info(0, (12, 19, "ETCOLOR")),
            reject(
                "a { color: Get_COLOR(); }",
                "a { color: GET_COLOR(); }",
                expected_message("Get_COLOR", "GET_COLOR"),
                (1, 12, 1, 21),
            )
            .with_edit_info(0, (12, 14, "ET")),
        ];

        Tester::new(
            NAME,
            json!([
                "upper",
                {
                    "ignoreFunctions": [
                        "Some-function",
                        "sOmE-FuNcTiOn",
                        "some-function",
                        "/^get.*$/"
                    ]
                }
            ]),
            &pass,
            &fail,
        )
        .with_fix(true)
        .test();
    }

    #[test]
    fn ignores_scss_interpolation() {
        Tester::new(
            NAME,
            json!("upper"),
            ["a { margin: cAlC(5% - #{$size2}); }"],
            [],
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }

    #[test]
    fn extra_edge_cases() {
        let pass = vec![
            // All 11 canonical camelCase transform functions preserved in "lower" mode
            "a { transform: translateX(0) translateY(0) translateZ(0) scaleX(1) scaleY(1) scaleZ(1) rotateX(0) rotateY(0) rotateZ(0) skewX(0) skewY(0); }",
            // Parentheses inside unquoted url(...) arguments are not treated as functions
            "a { background: url(Foo(Bar).png); }",
            // Case-insensitive regex in ignoreFunctions
            "a { color: CustomFunc(1); }",
        ];
        let fail = vec![
            // URL(...) itself is checked while its unquoted argument content is preserved
            reject(
                "a { background: URL(Foo(Bar).png); }",
                "a { background: url(Foo(Bar).png); }",
                expected_message("URL", "url"),
                (1, 17, 1, 20),
            )
            .with_edit_info(0, (16, 19, "url")),
            // Lowercase camelCase function normalized to canonical camelCase in "lower" mode
            reject_warnings(
                "a { transform: translatex(0) scaley(1) rotatez(0) skewy(0) !important; }",
                "a { transform: translateX(0) scaleY(1) rotateZ(0) skewY(0) !important; }",
                vec![
                    (expected_message("translatex", "translateX"), (1, 16, 1, 26)),
                    (expected_message("scaley", "scaleY"), (1, 30, 1, 36)),
                    (expected_message("rotatez", "rotateZ"), (1, 40, 1, 47)),
                    (expected_message("skewy", "skewY"), (1, 51, 1, 56)),
                ],
            )
            .with_edit_info(0, (24, 25, "X")),
        ];

        Tester::new(
            NAME,
            json!(["lower", {"ignoreFunctions": "/^customfunc$/i"}]),
            &pass,
            &fail,
        )
        .with_fix(true)
        .test();
    }
}
