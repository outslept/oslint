//! Limits the number of decimal places allowed in numbers (`number-max-precision`).
//!
//! # Checked Constructs
//!
//! 1. **Declaration values**: Inspects all `<number-token>`, `<percentage-token>`,
//!    and `<dimension-token>` values in declarations.
//! 2. **At-rule preludes**: Inspects all numeric tokens in at-rule parameters
//!    (such as `@media (min-width: 5.123em)`), excluding `@import` rules.
//! 3. **Strings, comments, and `url(...)`**: Strings, comments, and `url(...)`
//!    function arguments are ignored.
//! 4. **Function-scoped precision (`insideFunctions`)**: Tracks function
//!    nesting and applies per-function precision overrides (inheriting the
//!    enclosing function's precision when a nested function has no override).

use crate::{
    context::LintContext,
    utils::{
        OptionMatcher, ValueTokenKind, at_rule_prelude_span, declaration_value_span,
        options_matches, parse_option_matchers, tokenize_value,
    },
};
use oxc_css_parser::{
    Span,
    ast::{AtRule, Declaration, InterpolableIdent},
};
use serde_json::{Map, Value};
use std::fmt::Display;

/// Formats the diagnostic message when a number exceeds the configured precision.
#[inline]
#[must_use]
pub fn expected_message(actual: impl Display, expected: impl Display) -> String {
    format!("Expected \"{actual}\" to be \"{expected}\"")
}

crate::define_oxstyle_rule! {
    /// Limit the number of decimal places in declaration values and at-rule preludes.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/number-max-precision>
    ///
    /// ### What it does
    ///
    /// Set the primary option to a nonnegative integer. If it is not an unsigned
    /// integer, the rule uses `4`. `ignoreProperties` and `ignoreUnits` accept
    /// exact strings or slash-delimited regexes; use `%` for percentages.
    /// `insideFunctions` maps function names or slash-delimited regexes to
    /// per-function limits, inherited by nested functions without an override.
    /// The check skips `url()` contents and `@import` preludes.
    ///
    /// With `4`, this reports `1.23456` and suggests `1.2346` without changing the source:
    ///
    /// ```css
    /// a { width: 1.23456px; }
    /// ```
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to enforce a convention. For example, limit numbers to `4` decimal places,
    /// as the extra digits rarely change what's rendered.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// a { top: 3.245px; }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// a { top: 3.24px; }
    /// ```
    "number-max-precision", restriction;
    #[derive(Debug, Clone)]
    pub struct NumberMaxPrecision {
        /// Maximum number of decimal places allowed by default.
        pub max: usize,
        /// Matcher patterns for `ignoreProperties`.
        ignore_properties: Vec<OptionMatcher>,
        /// Matcher patterns for `ignoreUnits`.
        ignore_units: Vec<OptionMatcher>,
        /// Per-function precision overrides from `insideFunctions`.
        inside_functions: Vec<(OptionMatcher, usize)>,
    }
}

impl Default for NumberMaxPrecision {
    fn default() -> Self {
        Self {
            max: 4,
            ignore_properties: Vec::new(),
            ignore_units: Vec::new(),
            inside_functions: Vec::new(),
        }
    }
}

impl NumberMaxPrecision {
    /// Creates a configured rule instance from primary and secondary options.
    #[must_use]
    pub fn from_config(primary: &Value, secondary: Option<&Map<String, Value>>) -> Self {
        let inside_functions = secondary
            .and_then(|map| map.get("insideFunctions"))
            .and_then(Value::as_object)
            .into_iter()
            .flat_map(|map| map.iter())
            .filter_map(|(name, precision)| {
                Some((
                    OptionMatcher::parse(name),
                    usize::try_from(precision.as_u64()?).ok()?,
                ))
            })
            .collect();
        Self {
            max: primary
                .as_u64()
                .and_then(|n| usize::try_from(n).ok())
                .unwrap_or(4),
            ignore_properties: parse_option_matchers(secondary, "ignoreProperties"),
            ignore_units: parse_option_matchers(secondary, "ignoreUnits"),
            inside_functions,
        }
    }

    /// Resolves the precision limit for `function_name` (lowercased), falling
    /// back to `current_precision` if no `insideFunctions` entry matches.
    #[must_use]
    fn precision_inside_function(&self, function_name: &str, current_precision: usize) -> usize {
        for (matcher, precision) in &self.inside_functions {
            if let OptionMatcher::Exact(exact) = matcher
                && exact == function_name
            {
                return *precision;
            }
        }
        for (matcher, precision) in &self.inside_functions {
            if matcher.is_match(function_name) {
                return *precision;
            }
        }
        current_precision
    }

    /// Checks whether `num_str` has more than `max` decimal digits in its mantissa,
    /// returning `(actual_display, expected_display)` if it violates the limit.
    #[must_use]
    fn check_number_str(&self, num_str: &str, max: usize) -> Option<(String, String)> {
        let mantissa = match num_str.find(['e', 'E']) {
            Some(idx) => &num_str[..idx],
            None => num_str,
        };
        let dot_idx = mantissa.find('.')?;
        let decimals = &mantissa[dot_idx + 1..];
        if decimals.len() <= max || !decimals.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }

        let val = num_str.parse::<f64>().ok()?;
        let exp = i32::try_from(max).unwrap_or(i32::MAX);
        let factor = 10f64.powi(exp);
        let mut rounded = (val * factor).round() / factor;
        if rounded == 0.0 {
            rounded = 0.0;
        }
        let expected = format!("{rounded:.max$}");
        let actual = format!("{val}");
        Some((actual, expected))
    }

    /// Scans all tokens within `val_span` and reports numbers exceeding their precision limit.
    fn check_value_span<'a>(&self, val_span: Span, ctx: &mut LintContext<'a>) {
        let slice = ctx.slice(val_span);
        if !slice.contains('.') {
            return;
        }

        let tokens = tokenize_value(ctx.source, val_span);
        let mut functions: Vec<(bool, usize)> = Vec::new();

        for tok in tokens {
            match tok.kind {
                ValueTokenKind::Function => {
                    let raw_name = tok.raw[..tok.raw.len() - 1].trim_start_matches(['$', '@']);
                    let lower_name = raw_name.to_ascii_lowercase();
                    let inherited = functions.last().copied().unwrap_or((false, self.max));
                    let ignored = inherited.0 || lower_name == "url";
                    let precision = if ignored {
                        inherited.1
                    } else {
                        self.precision_inside_function(&lower_name, inherited.1)
                    };
                    functions.push((ignored, precision));
                    continue;
                }
                ValueTokenKind::Other if tok.raw == "(" => {
                    let inherited = functions.last().copied().unwrap_or((false, self.max));
                    functions.push(inherited);
                    continue;
                }
                ValueTokenKind::CloseParen => {
                    functions.pop();
                    continue;
                }
                _ => {}
            }

            let (ignored, precision) = functions.last().copied().unwrap_or((false, self.max));
            if ignored {
                continue;
            }

            let (num_str, num_len) = match tok.kind {
                ValueTokenKind::Number => (tok.raw, tok.raw.len()),
                ValueTokenKind::Percentage => {
                    if options_matches(&self.ignore_units, "%") {
                        continue;
                    }
                    (&tok.raw[..tok.raw.len() - 1], tok.raw.len() - 1)
                }
                ValueTokenKind::Dimension { num_len } => {
                    if options_matches(&self.ignore_units, &tok.raw[num_len..]) {
                        continue;
                    }
                    (&tok.raw[..num_len], num_len)
                }
                _ => continue,
            };

            if let Some((actual, expected)) = self.check_number_str(num_str, precision) {
                let len_u32 = u32::try_from(num_len).unwrap_or(0);
                ctx.report(
                    Self::NAME,
                    Span {
                        start: tok.span.start,
                        end: tok.span.start + len_u32,
                    },
                    expected_message(actual, expected),
                );
            }
        }
    }
}

impl crate::rules::CssRule for NumberMaxPrecision {
    fn from_configuration(
        primary: Option<&serde_json::Value>,
        secondary: Option<&serde_json::Value>,
    ) -> Option<Self> {
        let primary = primary?;
        let secondary_map = secondary.and_then(serde_json::Value::as_object);
        Some(NumberMaxPrecision::from_config(primary, secondary_map))
    }

    fn run<'a>(
        &self,
        node: &crate::lint::semantic::AstNode<'a>,
        ctx: &mut crate::lint::context::LintContext<'a>,
    ) {
        match node.kind() {
            crate::lint::semantic::AstKind::Declaration(decl) => self.check_declaration(decl, ctx),
            crate::lint::semantic::AstKind::AtRule(at_rule) => self.check_at_rule(at_rule, ctx),
            _ => {}
        }
    }
}

crate::impl_rule_runner!(NumberMaxPrecision, run = [Declaration, AtRule]);

impl NumberMaxPrecision {
    fn check_at_rule<'a>(&self, at_rule: &'a AtRule<'a>, ctx: &mut LintContext<'a>) {
        if at_rule.name.name.eq_ignore_ascii_case("import") {
            return;
        }
        let Some(prelude_span) = at_rule_prelude_span(ctx.source, at_rule) else {
            return;
        };
        self.check_value_span(prelude_span, ctx);
    }

    fn check_declaration<'a>(&self, decl: &'a Declaration<'a>, ctx: &mut LintContext<'a>) {
        let InterpolableIdent::Literal(ident) = &decl.name else {
            return;
        };
        if options_matches(&self.ignore_properties, ident.name) {
            return;
        }
        let imp_start = decl.important.as_ref().map(|i| i.span.start);
        let Some(val_span) =
            declaration_value_span(ctx.source, ident.span.end, decl.span.end, imp_start)
        else {
            return;
        };
        self.check_value_span(val_span, ctx);
    }
}

#[cfg(test)]
mod tests {
    use super::expected_message;
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    #[test]
    fn stylelint_precision_2() {
        Tester::new(
            "number-max-precision",
            json!([2]),
            [
                "a { top: 3px /* 3.12345px */; }",
                "a::before { content: \"3.12345px\"; }",
                "a::before { cOnTeNt: \"3.12345px\"; }",
                "a::before { CONTENT: \"3.12345px\"; }",
                "a { top: 3%; }",
                "a { top: 3.1%; }",
                "a { top: 3.12%; }",
                "a { padding: 6.1% 3.12%; }",
                "@media (min-width: 5.12em) {}",
                "@import '1.123.css'",
                "@IMPORT '1.123.css'",
                "a { background: url(1.123.jpg) url(\"foo\" 1.123.jpg); }",
                "a { my-string: \"1.2345\"; }",
            ],
            [
                reject(
                    "a { top: 3.123%; }",
                    None,
                    expected_message(3.123, 3.12),
                    (1, 10, 1, 15),
                ),
                reject(
                    "a { padding: 6.123% 3.1%; }",
                    None,
                    expected_message(6.123, 6.12),
                    (1, 14, 1, 19),
                ),
                reject(
                    "@media (min-width: 5.123em) {}",
                    None,
                    expected_message(5.123, 5.12),
                    (1, 20, 1, 25),
                ),
            ],
        )
        .test();
    }

    #[test]
    fn stylelint_precision_4() {
        Tester::new(
            "number-max-precision",
            json!([4]),
            [
                "a { top: 3px /* 3.12345px */; }",
                "a::before { content: \"3.12345px\"; }",
                "a { top: 3%; }",
                "a { top: 3.1%; }",
                "a { top: 3.12%; }",
                "a { top: 3.123%; }",
                "a { top: 3.1234%; }",
                "a { padding: 6.123% 3.1234%; }",
                "@media (min-width: 5.1234em) {}",
            ],
            [
                reject(
                    "a { top: 3.12345%; }",
                    None,
                    expected_message(3.12345, 3.1235),
                    (1, 10, 1, 17),
                ),
                reject(
                    "a { padding: 6.12345% 3.1234%; }",
                    None,
                    expected_message(6.12345, 3.1235_f64 + 3.0),
                    (1, 14, 1, 21),
                ),
                reject(
                    "@media (min-width: 5.12345em) {}",
                    None,
                    expected_message(5.12345, 5.1235),
                    (1, 20, 1, 27),
                ),
            ],
        )
        .test();
    }

    #[test]
    fn stylelint_precision_0() {
        Tester::new(
            "number-max-precision",
            json!([0]),
            ["a { top: 3%; }"],
            [reject(
                "a { top: 3.1%; }",
                None,
                expected_message(3.1, 3),
                (1, 10, 1, 13),
            )],
        )
        .test();
    }

    #[test]
    fn stylelint_ignore_units() {
        Tester::new(
            "number-max-precision",
            json!([0, { "ignoreUnits": ["%", "/^my-/"] }]),
            [
                "a { top: 3%; }",
                "a { top: 3.1%; }",
                "a { top: 3.123456%; }",
                "a { top: 3px; }",
                "a { color: #ff00; }",
                "a { padding: 6.123% 3.1234%; }",
                "a { top: 3.245my-unit; }",
            ],
            [
                reject(
                    "a { top: 3.1px; }",
                    None,
                    expected_message(3.1, 3),
                    (1, 10, 1, 13),
                ),
                reject(
                    "a { top: 3.123em; }",
                    None,
                    expected_message(3.123, 3),
                    (1, 10, 1, 15),
                ),
                reject_warnings(
                    "a { padding: 6.123px 3.1234px; }",
                    None,
                    vec![
                        (expected_message(6.123, 6), (1, 14, 1, 19)),
                        (expected_message(3.1234, 3), (1, 22, 1, 28)),
                    ],
                ),
                reject(
                    "a { top: 6.123other-unit; }",
                    None,
                    expected_message(6.123, 6),
                    (1, 10, 1, 15),
                ),
            ],
        )
        .test();

        Tester::new(
            "number-max-precision",
            json!([0, { "ignoreUnits": ["/^my-/"] }]),
            ["a { top: 3.245my-unit; }"],
            [reject(
                "a { top: 6.123other-unit; }",
                None,
                expected_message(6.123, 6),
                (1, 10, 1, 15),
            )],
        )
        .test();
    }

    #[test]
    fn stylelint_ignore_properties() {
        Tester::new(
            "number-max-precision",
            json!([0, { "ignoreProperties": ["letter-spacing", "/^my-/"] }]),
            ["a { letter-spacing: 1.2px; }", "a { my-prop: 3.1%; }"],
            [
                reject(
                    "a { top: 3.1px; }",
                    None,
                    expected_message(3.1, 3),
                    (1, 10, 1, 13),
                ),
                reject(
                    "a { top: 3.123em; }",
                    None,
                    expected_message(3.123, 3),
                    (1, 10, 1, 15),
                ),
                reject_warnings(
                    "a { myprop: 6.123px 3.1234px; }",
                    None,
                    vec![
                        (expected_message(6.123, 6), (1, 13, 1, 18)),
                        (expected_message(3.1234, 3), (1, 21, 1, 27)),
                    ],
                ),
            ],
        )
        .test();

        Tester::new(
            "number-max-precision",
            json!([
                0,
                {
                    "ignoreProperties": ["letter-spacing", "/^my-/"],
                    "ignoreUnits": ["%", "/^my-/"]
                }
            ]),
            [
                "a { letter-spacing: 1.2px; }",
                "a { my-prop: 3.1%; }",
                "a { top: 1.2%; }",
                "a { top: 1.2my-unit; }",
            ],
            [
                reject(
                    "a { top: 3.1px; }",
                    None,
                    expected_message(3.1, 3),
                    (1, 10, 1, 13),
                ),
                reject(
                    "a { top: 3.123em; }",
                    None,
                    expected_message(3.123, 3),
                    (1, 10, 1, 15),
                ),
                reject_warnings(
                    "a { myprop: 6.123px 3.1234px; }",
                    None,
                    vec![
                        (expected_message(6.123, 6), (1, 13, 1, 18)),
                        (expected_message(3.1234, 3), (1, 21, 1, 27)),
                    ],
                ),
            ],
        )
        .test();
    }

    #[test]
    fn stylelint_inside_functions() {
        Tester::new(
            "number-max-precision",
            json!([
                2,
                {
                    "insideFunctions": {
                        "oklch": 4,
                        "zero": 0,
                        "one": 1,
                        "/^two/": 2,
                        "/^three/i": 3
                    }
                }
            ]),
            [
                "a { color: oklch(0.1234 0.1234 0.1234); }",
                "a { color: oklch(calc(0.1234 + 1.0001) 0.1234 0.1234); }",
                "a { color: zero(0, one(1.1, two(2.22%, three(3.333px)))); }",
                "a { color: ONE(1.1); }",
                "a { color: two(2.22) two-percentage(2.22%); }",
                "a { color: ThReE(3.333px) three-percentage(3.333%); }",
                "a { color: three(zero(0) 3.333); }",
            ],
            [
                reject(
                    "a { color: oklch(0.12345 0.1234 0.1234); }",
                    None,
                    expected_message(0.12345, 0.1235),
                    (1, 18, 1, 25),
                ),
                reject(
                    "a { color: zero(0, one(1.1, two(2.22, ThReE(3.333, zero(calc(0.1)))))); }",
                    None,
                    expected_message(0.1, 0),
                    (1, 62, 1, 65),
                ),
            ],
        )
        .test();
    }

    #[test]
    fn reports_number_spans_without_units() {
        let fail = vec![
            reject(
                "a { width: 1.23456px; }",
                None,
                "Expected \"1.23456\" to be \"1.2346\"",
                (1, 12, 1, 19),
            ),
            reject(
                "a { opacity: 0.12345%; }",
                None,
                "Expected \"0.12345\" to be \"0.1235\"",
                (1, 14, 1, 21),
            ),
        ];
        Tester::new("number-max-precision", json!(4), [], &fail).test();
    }

    #[test]
    fn preserves_ignore_units_and_nested_parentheses() {
        Tester::new(
            "number-max-precision",
            json!([2, { "ignoreUnits": ["px"], "insideFunctions": { "oklch": 4 } }]),
            [
                "a { width: 1.23456px; }",
                "a { color: oklch(calc((0.1234 + 0.0001) * 1) 0.1234 0.1234); }",
            ],
            [reject(
                "a { color: oklch(calc((0.1234 + 0.0001) * 1) 0.12345 0.1234); }",
                None,
                expected_message(0.12345, 0.1235),
                (1, 46, 1, 53),
            )],
        )
        .test();
    }
}
