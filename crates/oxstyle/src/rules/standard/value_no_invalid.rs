use crate::{
    context::LintContext,
    utils::{
        ValueToken, ValueTokenKind, decl_value_span, ident_name, is_custom_property,
        is_standard_syntax_property, is_standard_syntax_value, tokenize_value,
    },
};
use oxc_css_parser::{Span, ast::Declaration};

crate::define_oxstyle_rule! {
    /// Reports selected syntax and arithmetic errors in declaration values.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/value-no-invalid>
    ///
    /// ### What it does
    ///
    /// Set to `true`. Checks cases such as adding or subtracting a unitless number
    /// and a dimension in math functions; it does not validate each property's value
    /// grammar. Does not fix violations.
    ///
    /// Example: `a { width: calc(20px + 10); }` is reported for incompatible operands.
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to avoid declarations that browsers ignore. A value that can't be parsed,
    /// e.g. `calc(1px + 2)`,
    /// [invalidates the whole declaration](https://developer.mozilla.org/en-US/docs/Web/CSS/Guides/Syntax/Error_handling#errors_within_css_declaration_blocks).
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// a { top: ); }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// a { top: 0; }
    /// ```
    "value-no-invalid", correctness;
        #[derive(Debug, Clone)]
    pub struct ValueNoInvalid;
}

fn is_dim(kind: &ValueTokenKind) -> bool {
    matches!(
        kind,
        ValueTokenKind::Dimension { .. } | ValueTokenKind::Percentage
    )
}

fn is_math_function(token: &ValueToken<'_>) -> bool {
    if token.kind != ValueTokenKind::Function {
        return false;
    }
    let name = token.raw.strip_suffix('(').unwrap_or(token.raw);
    matches!(
        name.to_ascii_lowercase().as_str(),
        "calc" | "min" | "max" | "clamp"
    )
}

fn is_unparsable_function(token: &ValueToken<'_>) -> bool {
    if token.kind != ValueTokenKind::Function {
        return false;
    }
    let name = token.raw.strip_suffix('(').unwrap_or(token.raw);
    name.starts_with("--") || matches!(name.to_ascii_lowercase().as_str(), "attr" | "if")
}

fn is_numeric_random(tokens: &[ValueToken<'_>], start: usize) -> bool {
    let Some([function, lower, comma, upper, close]) = tokens.get(start..start + 5) else {
        return false;
    };
    function.kind == ValueTokenKind::Function
        && function.raw.eq_ignore_ascii_case("random(")
        && lower.kind == ValueTokenKind::Number
        && comma.kind == ValueTokenKind::Comma
        && upper.kind == ValueTokenKind::Number
        && close.kind == ValueTokenKind::CloseParen
}

impl ValueNoInvalid {
    fn check_prop_value_span<'a>(&self, prop: &str, span: Span, ctx: &mut LintContext<'a>) {
        if !is_standard_syntax_property(prop) {
            return;
        }
        let value = ctx.slice(span);
        if !is_standard_syntax_value(value) {
            return;
        }
        let tokens = tokenize_value(ctx.source, span);
        let mut syntax_error = None;
        let check_syntax = !is_custom_property(prop);
        // (is_math, is_unparsable, index of the function token)
        let mut function_stack: Vec<(bool, bool, usize)> = Vec::new();
        let mut math_depth = 0usize;
        let mut unparsable_depth = 0usize;
        // css-calc stops at the first error of a math expression.
        let mut reported = false;
        for (index, token) in tokens.iter().enumerate() {
            if token.kind == ValueTokenKind::Function || token.raw == "(" {
                let math = is_math_function(token);
                let unparsable = is_unparsable_function(token);
                function_stack.push((math, unparsable, index));
                math_depth += usize::from(math);
                unparsable_depth += usize::from(unparsable);
                continue;
            }
            if check_syntax
                && unparsable_depth == 0
                && syntax_error.is_none()
                && token.raw == "="
                && function_stack
                    .last()
                    .is_some_and(|&(_, _, open)| tokens[open].raw.eq_ignore_ascii_case("alpha("))
            {
                syntax_error = Some((token.span, "\")\" is expected"));
            }
            let closed = if token.kind == ValueTokenKind::CloseParen {
                let Some((math, unparsable, open)) = function_stack.pop() else {
                    if check_syntax && unparsable_depth == 0 {
                        syntax_error.get_or_insert((token.span, "unexpected input"));
                    }
                    continue;
                };
                math_depth -= usize::from(math);
                unparsable_depth -= usize::from(unparsable);
                Some((math, open))
            } else {
                None
            };
            if reported || math_depth == 0 || index + 2 >= tokens.len() {
                continue;
            }
            let operator = &tokens[index + 1];
            let right = &tokens[index + 2];
            if !matches!(operator.raw, "+" | "-") {
                continue;
            }
            let (left_start, left_is_dim, left_is_number) = match closed {
                Some((math, open)) => (
                    tokens[open].span.start,
                    math && tokens[open..index].iter().any(|t| is_dim(&t.kind)),
                    index == open + 4 && is_numeric_random(&tokens, open),
                ),
                None => (
                    token.span.start,
                    is_dim(&token.kind),
                    token.kind == ValueTokenKind::Number,
                ),
            };
            let right_end = if left_is_number && is_dim(&right.kind)
                || left_is_dim && right.kind == ValueTokenKind::Number
            {
                right.span.end
            } else if left_is_dim && is_numeric_random(&tokens, index + 2) {
                tokens[index + 6].span.end
            } else {
                continue;
            };
            reported = true;
            let range = Span {
                start: left_start,
                end: right_end,
            };
            let subject = ctx.slice(range);
            let action = if operator.raw == "+" {
                "added"
            } else {
                "subtracted"
            };
            let reason = format!("a number and a dimension or percentage cannot be {action}");
            ctx.report(
                Self::NAME,
                range,
                format!("Invalid value \"{subject}\", {reason}"),
            );
        }
        if let Some((span, reason)) = syntax_error {
            ctx.report(
                Self::NAME,
                span,
                format!("Invalid value \"{value}\", {reason}"),
            );
        }
    }
}

impl crate::rules::CssRule for ValueNoInvalid {
    fn from_configuration(
        _primary: Option<&serde_json::Value>,
        _secondary: Option<&serde_json::Value>,
    ) -> Option<Self> {
        Some(ValueNoInvalid)
    }
    fn run_once<'a>(&self, ctx: &mut crate::lint::context::LintContext<'a>) {
        let stylesheet = ctx.stylesheet;
        self.check_stylesheet(stylesheet, ctx);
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

crate::impl_rule_runner!(ValueNoInvalid, both = [Declaration]);

impl ValueNoInvalid {
    fn check_stylesheet<'a>(
        &self,
        ast: &'a oxc_css_parser::ast::Stylesheet<'a>,
        ctx: &mut LintContext<'a>,
    ) {
        if !ast.statements.is_empty() {
            return;
        }
        let Some(open_brace) = ctx.source.find('{') else {
            return;
        };
        let after_brace = open_brace + 1;
        let Some(rel_colon) = ctx.source[after_brace..].find(':') else {
            return;
        };
        let colon = after_brace + rel_colon;
        let prop = ctx.source[after_brace..colon].trim();
        let after_colon = colon + 1;
        let end_delim = ctx.source[after_colon..]
            .find([';', '}'])
            .map_or(ctx.source.len(), |i| after_colon + i);
        let raw_val = &ctx.source[after_colon..end_delim];
        let leading = raw_val.len() - raw_val.trim_start().len();
        let trimmed = raw_val.trim();
        if !trimmed.is_empty() {
            let start = (after_colon + leading) as u32;
            let end = start + trimmed.len() as u32;
            self.check_prop_value_span(prop, Span { start, end }, ctx);
        }
    }

    fn check_declaration<'a>(&self, decl: &'a Declaration<'a>, ctx: &mut LintContext<'a>) {
        if !ctx.is_standard_declaration(decl) {
            return;
        }
        let Some(prop) = ident_name(&decl.name) else {
            return;
        };
        let Some(span) = decl_value_span(ctx.source, decl) else {
            return;
        };
        self.check_prop_value_span(prop, span, ctx);
    }
}

#[cfg(test)]
mod tests {
    use super::ValueNoInvalid;
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    const NAME: &str = ValueNoInvalid::NAME;
    const ADDITION: &str = "a number and a dimension or percentage cannot be added";
    const SUBTRACTION: &str = "a number and a dimension or percentage cannot be subtracted";

    fn rejected(value: &str, reason: &str) -> String {
        if reason.is_empty() {
            format!("Invalid value \"{value}\"")
        } else {
            format!("Invalid value \"{value}\", {reason}")
        }
    }

    #[test]
    fn default_config() {
        let pass = [
            "a { top: 0; }",
            "a { top: var(--foo); }",
            "a { --foo: {a: b}; }",
            "a { color: red /* ) */; }",
            "a { content: attr(data-foo type(<string>)); }",
            "a { color: if(media(all): red;); }",
            "a { top: --foo(1; 2); }",
            "@font-face { unicode-range: U+0025-00FF; }",
            "a { top: calc(1px + 2px); }",
            "a { top: calc(100% - 10px); }",
            "a { top: calc(2 * 3px); }",
            "a { top: calc(var(--foo) + 2); }",
            "a { top: calc(env(--foo) + 10px); }",
            "a { top: min(1px + 2px, 5px); }",
            "a { top: clamp(1rem, 1vw + 1rem, 3rem); }",
            "a { top: calc(); }",
            "a { height: calc-size(max-content, size + 2rem); }",
        ];

        let fail = [
            reject(
                "a { top: ); }",
                None,
                rejected(")", "unexpected input"),
                (1, 10, 1, 11),
            ),
            reject(
                "a { filter: alpha(opacity=30); }",
                None,
                rejected("alpha(opacity=30)", "\")\" is expected"),
                (1, 26, 1, 27),
            ),
            reject_warnings(
                "a { filter: alpha(opacity=calc(20px + 10)); }",
                None,
                vec![
                    (rejected("20px + 10", ADDITION), (1, 32, 1, 41)),
                    (
                        rejected("alpha(opacity=calc(20px + 10))", "\")\" is expected"),
                        (1, 26, 1, 27),
                    ),
                ],
            ),
            reject(
                "@font-face { src: ); }",
                None,
                rejected(")", "unexpected input"),
                (1, 19, 1, 20),
            ),
            reject(
                "a { content: attr(data-foo) ); }",
                None,
                rejected("attr(data-foo) )", "unexpected input"),
                (1, 29, 1, 30),
            ),
            reject(
                "a { height: calc(2px + 2); }",
                None,
                rejected("2px + 2", ADDITION),
                (1, 18, 1, 25),
            ),
            reject(
                "a { top: calc(random(10, 50) + 1px); }",
                None,
                rejected("random(10, 50) + 1px", ADDITION),
                (1, 15, 1, 35),
            ),
            reject(
                "a { top: --foo(calc(1px + 2)); }",
                None,
                rejected("1px + 2", ADDITION),
                (1, 21, 1, 28),
            ),
            reject(
                "a { --foo: calc(1px + 2); }",
                None,
                rejected("1px + 2", ADDITION),
                (1, 17, 1, 24),
            ),
            reject(
                "a { height: calc(2 + 2px); }",
                None,
                rejected("2 + 2px", ADDITION),
                (1, 18, 1, 25),
            ),
            reject(
                "a { height: calc(2px - 2); }",
                None,
                rejected("2px - 2", SUBTRACTION),
                (1, 18, 1, 25),
            ),
            reject(
                "a { height: calc(2% + 2); }",
                None,
                rejected("2% + 2", ADDITION),
                (1, 18, 1, 24),
            ),
            reject(
                "a { height: calc(min(1px + 1, 2px)); }",
                None,
                rejected("1px + 1", ADDITION),
                (1, 22, 1, 29),
            ),
            reject(
                "a { height: min(calc(1px + 1), 2px); }",
                None,
                rejected("1px + 1", ADDITION),
                (1, 22, 1, 29),
            ),
            reject(
                "a { height: calc(max(10px, 5px) + 2 + 3px); }",
                None,
                rejected("max(10px, 5px) + 2", ADDITION),
                (1, 18, 1, 36),
            ),
            reject(
                "a { height: min(1px + 2, 5px); }",
                None,
                rejected("1px + 2", ADDITION),
                (1, 17, 1, 24),
            ),
            reject(
                "a { height: clamp(1px, 2 + 3px, 10px); }",
                None,
                rejected("2 + 3px", ADDITION),
                (1, 24, 1, 31),
            ),
            reject(
                "a { width: calc(10% - 5); }",
                None,
                rejected("10% - 5", SUBTRACTION),
                (1, 17, 1, 24),
            ),
        ];

        Tester::new(NAME, json!(true), pass, fail).test();
    }
}
