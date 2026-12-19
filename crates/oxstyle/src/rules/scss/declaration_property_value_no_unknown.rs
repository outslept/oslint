//! Disallows unknown property values in SCSS (`scss/declaration-property-value-no-unknown`).

use serde_json::Value;

use crate::{
    context::LintContext,
    lint::semantic::{AstKind, AstNode},
    rules::{
        CssRule,
        standard::declaration_property_value_no_unknown::{
            DeclarationPropertyValueNoUnknown, FileState, hidden_declaration, is_length_property,
        },
    },
    utils::{
        ValueToken, ValueTokenKind, decl_value_span, ident_span, is_math_function, tokenize_value,
    },
};
use oxc_css_parser::Span;

crate::define_oxstyle_rule! {
    /// Disallow unknown values for properties within declarations.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/declaration-property-value-no-unknown/README.md>
    ///
    /// ### What it does
    ///
    /// This rule considers values for properties defined in the CSS Specifications, up to and
    /// including Editor's Drafts, to be known. You can extend the syntax with the `properties`
    /// and `types` of Stylelint's shared
    /// [`languageOptions.syntax`](https://stylelint.io/user-guide/configure#languageoptions)
    /// configuration property, or with the `propertiesSyntax` and `typesSyntax` secondary
    /// options, which take precedence.
    ///
    /// ### Why is this bad?
    ///
    /// A value that does not match the property grammar is ignored by browsers; catching it at
    /// lint time avoids silent breakage.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// a { top: red; }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// a { top: 0; }
    /// ```
    "scss/declaration-property-value-no-unknown", correctness;
    #[derive(Debug, Clone)]
    pub struct ScssDeclarationPropertyValueNoUnknown {
        inner: DeclarationPropertyValueNoUnknown,
    }
}

/// Formats Stylelint's `rejectedMath` message.
#[must_use]
fn rejected_math_message(property: &str, expression: &str) -> String {
    format!("Invalid math expression \"{expression}\" for property \"{property}\"")
}

/// Formats Stylelint's `rejectedParseError` message.
#[must_use]
fn rejected_parse_error_message(property: &str, value: &str) -> String {
    format!("Cannot parse property value \"{value}\" for property \"{property}\"")
}

impl CssRule for ScssDeclarationPropertyValueNoUnknown {
    fn from_configuration(primary: Option<&Value>, secondary: Option<&Value>) -> Option<Self> {
        if primary?.as_bool() != Some(true) {
            return None;
        }
        let secondary = secondary.and_then(Value::as_object);
        Some(Self {
            inner: DeclarationPropertyValueNoUnknown::from_config_for(secondary, Self::NAME, false),
        })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let mut state = FileState::new(ctx.source);
        let nodes = ctx.nodes();
        for node in nodes.iter() {
            let AstKind::Declaration(decl) = node.kind() else {
                continue;
            };
            if hidden_declaration(node) && !inside_sass_nesting_declaration(node, ctx) {
                continue;
            }
            self.check_node(node, decl, &mut state, ctx);
        }
    }
}

impl ScssDeclarationPropertyValueNoUnknown {
    fn check_node<'a>(
        &self,
        node: &AstNode<'_>,
        decl: &'a oxc_css_parser::ast::Declaration<'a>,
        state: &mut FileState,
        ctx: &mut LintContext<'a>,
    ) {
        if !ctx.is_standard_declaration(decl) {
            return;
        }
        let prop = ctx.slice(ident_span(&decl.name)).trim();
        if prop.starts_with("--") {
            return;
        }
        let value_span = decl_value_span(ctx.source, decl);
        let value = value_span.map_or("", |span| ctx.slice(span));
        if value.contains("${")
            || value.contains("#{")
            || value.contains("@{")
            || value.contains("rgba(#")
            || value.contains("rgb(#")
            || contains_dollar_variable(value)
            || has_top_level_math_operator(value)
        {
            return;
        }
        let compound = nested_property_name(node, prop, ctx);
        let property = compound.as_deref().unwrap_or(prop);
        if (value.contains('$') || (value.starts_with("alpha(") && value.contains('=')))
            && let Some(span) = value_span
        {
            ctx.report(
                Self::NAME,
                span,
                rejected_parse_error_message(property, value),
            );
            return;
        }
        if value.contains('(')
            && may_contain_math_function(value)
            && let Some(span) = value_span
        {
            let property_is_length = is_length_property(&property.to_ascii_lowercase());
            if let Some(expression_span) =
                find_invalid_math_expression(ctx.source, span, property_is_length)
            {
                ctx.report(
                    Self::NAME,
                    expression_span,
                    rejected_math_message(property, ctx.slice(expression_span)),
                );
                return;
            }
        }
        if let Some(compound) = compound {
            self.inner
                .check_declaration_for_prop(node, decl, &compound, state, ctx);
        } else {
            self.inner.check_declaration_for(node, decl, state, ctx);
        }
    }
}

/// Returns the compound property name when `node` sits inside a nested property,
/// mirroring Stylelint's `isNestedProperty(parent.selector) || parent.type === "decl"`.
fn nested_property_name(node: &AstNode<'_>, prop: &str, ctx: &LintContext<'_>) -> Option<String> {
    let selector_part = |text: &str| {
        let mut parts = text.split(' ');
        let has_nested = parts.clone().any(|part| part.ends_with(':'));
        has_nested
            .then(|| parts.find(|part| part.ends_with(':')))
            .flatten()
            .map(str::to_string)
    };
    let parent_candidate = |kind: AstKind<'_>| -> Option<String> {
        match kind {
            AstKind::QualifiedRule(rule) => selector_part(ctx.slice(rule.selector.span).trim()),
            AstKind::UnknownQualifiedRule(rule) => {
                selector_part(ctx.slice(rule.prelude.span).trim())
            }
            AstKind::Declaration(parent_decl) => {
                let name = ctx.slice(ident_span(&parent_decl.name)).trim();
                (!name.is_empty()).then(|| name.to_string())
            }
            _ => None,
        }
    };

    let mut ancestors = ctx
        .nodes()
        .ancestors(node.id())
        .map(AstNode::kind)
        .filter(|kind| {
            !matches!(
                kind,
                AstKind::SimpleBlock(_) | AstKind::SassNestingDeclaration(_)
            )
        });
    let first = ancestors.next()?;
    let is_nested_parent = match first {
        AstKind::QualifiedRule(rule) => {
            selector_part(ctx.slice(rule.selector.span).trim()).is_some()
        }
        AstKind::UnknownQualifiedRule(rule) => {
            selector_part(ctx.slice(rule.prelude.span).trim()).is_some()
        }
        AstKind::Declaration(_) => true,
        _ => false,
    };
    if !is_nested_parent {
        return None;
    }

    let mut compound = prop.to_string();
    let mut current = parent_candidate(first);
    while let Some(selector) = current {
        if selector.starts_with("--") {
            break;
        }
        let prefix = selector.replacen(':', "", 1);
        compound = format!("{prefix}-{compound}");
        current = ancestors.next().and_then(parent_candidate);
    }
    Some(compound)
}

/// Declarations inside a Sass nested property block (`font: { size: 10px }`) are
/// descendants of the parent declaration's value, where the dispatcher normally
/// hides declaration nodes. Stylelint's `walkDecls` still visits them.
fn inside_sass_nesting_declaration(node: &AstNode<'_>, ctx: &LintContext<'_>) -> bool {
    ctx.nodes()
        .ancestors(node.id())
        .any(|ancestor| matches!(ancestor.kind(), AstKind::SassNestingDeclaration(_)))
}

fn contains_dollar_variable(value: &str) -> bool {
    let bytes = value.as_bytes();
    for (index, &byte) in bytes.iter().enumerate() {
        if byte == b'$'
            && bytes
                .get(index + 1)
                .is_some_and(|&next| next.is_ascii_alphanumeric() || matches!(next, b'_' | b'-'))
        {
            return true;
        }
    }
    false
}

fn has_top_level_math_operator(value: &str) -> bool {
    let bytes = value.as_bytes();
    let mut depth = 0usize;
    let mut quote = None;
    for (index, &byte) in bytes.iter().enumerate() {
        if let Some(q) = quote {
            if byte == q {
                quote = None;
            }
            continue;
        }
        match byte {
            b'"' | b'\'' => quote = Some(byte),
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth = depth.saturating_sub(1),
            b'+' | b'-' | b'*' | b'/' if depth == 0 => {
                let before_ws = index > 0 && bytes[index - 1].is_ascii_whitespace();
                let after_ws = bytes
                    .get(index + 1)
                    .is_some_and(|next| next.is_ascii_whitespace());
                if before_ws && after_ws {
                    return true;
                }
            }
            _ => {}
        }
    }
    false
}

crate::impl_rule_runner!(ScssDeclarationPropertyValueNoUnknown, run_once);

/// Cheap prefilter for math function calls before tokenizing a declaration value.
fn may_contain_math_function(value: &str) -> bool {
    for &name in &[
        "calc(", "min(", "max(", "clamp(", "round(", "mod(", "rem(", "abs(", "sign(", "sin(",
        "cos(", "tan(", "asin(", "acos(", "atan(", "atan2(", "pow(", "sqrt(", "hypot(", "log(",
        "exp(",
    ] {
        if crate::utils::contains_ascii_case_insensitive(value, name.as_bytes()) {
            return true;
        }
    }
    false
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CalcType {
    Number,
    Dimension,
    Percentage,
    Unknown,
}

#[derive(Debug, Clone, Copy)]
struct CalcExpr {
    ty: CalcType,
    /// Display span used when this expression takes part in an addition/subtraction.
    span: Span,
    /// Span reported when the solved math value has the wrong type for the property.
    result_span: Span,
}

#[derive(Debug, Clone, Copy)]
struct CalcMismatch {
    span: Span,
}

struct MathParser<'a, 's> {
    tokens: &'a [ValueToken<'s>],
    pos: usize,
}

impl<'a, 's> MathParser<'a, 's> {
    fn peek(&self) -> Option<&'a ValueToken<'s>> {
        self.tokens.get(self.pos)
    }

    fn parse_math_function(&mut self) -> Result<CalcExpr, CalcMismatch> {
        let Some(function) = self.peek() else {
            return Ok(unknown_at(Span { start: 0, end: 0 }));
        };
        let function_start = function.span.start;
        let name = function.raw.strip_suffix('(').unwrap_or(function.raw);
        self.pos += 1;
        let mut args = Vec::new();
        loop {
            while self
                .peek()
                .is_some_and(|token| token.raw == "+" || token.raw == "-")
            {
                self.pos += 1;
            }
            let Some(token) = self.peek() else {
                break;
            };
            if token.kind == ValueTokenKind::CloseParen {
                break;
            }
            args.push(self.parse_sum()?);
            match self.peek() {
                Some(token) if token.kind == ValueTokenKind::Comma => {
                    self.pos += 1;
                }
                _ => break,
            }
        }
        while self
            .peek()
            .is_some_and(|token| token.kind != ValueTokenKind::CloseParen)
        {
            self.pos += 1;
        }
        let close_end = self.peek().map_or_else(
            || args.last().map_or(function_start, |arg| arg.span.end),
            |token| token.span.end,
        );
        if self.peek().is_some() {
            self.pos += 1;
        }
        let function_span = Span {
            start: function_start,
            end: close_end,
        };
        Ok(evaluate_math_function(name, &args, function_span))
    }

    fn parse_sum(&mut self) -> Result<CalcExpr, CalcMismatch> {
        let mut left = self.parse_product()?;
        loop {
            let Some(token) = self.peek() else {
                break;
            };
            let Some(op) = operator(token, "+", "-") else {
                break;
            };
            self.pos += 1;
            let right = self.parse_product()?;
            left = combine_add(left, right, op)?;
        }
        Ok(left)
    }

    fn parse_product(&mut self) -> Result<CalcExpr, CalcMismatch> {
        let mut left = self.parse_primary()?;
        loop {
            let Some(token) = self.peek() else {
                break;
            };
            let Some(op) = operator(token, "*", "/") else {
                break;
            };
            self.pos += 1;
            let right = self.parse_primary()?;
            left = combine_mul(left, right, op);
        }
        Ok(left)
    }

    fn parse_primary(&mut self) -> Result<CalcExpr, CalcMismatch> {
        let Some(token) = self.peek() else {
            return Ok(unknown_at(Span { start: 0, end: 0 }));
        };
        match token.kind {
            ValueTokenKind::Function => {
                let name = token.raw.strip_suffix('(').unwrap_or(token.raw);
                if validates_math_function(name) {
                    self.parse_math_function()
                } else {
                    let start = token.span.start;
                    self.pos += 1;
                    let mut depth = 1usize;
                    while let Some(inner) = self.peek() {
                        self.pos += 1;
                        match inner.kind {
                            ValueTokenKind::Function => depth += 1,
                            ValueTokenKind::Other if inner.raw == "(" => depth += 1,
                            ValueTokenKind::CloseParen => {
                                depth -= 1;
                                if depth == 0 {
                                    return Ok(unknown_at(Span {
                                        start,
                                        end: inner.span.end,
                                    }));
                                }
                            }
                            _ => {}
                        }
                    }
                    Ok(unknown_at(Span {
                        start,
                        end: self.tokens.last().map_or(start, |t| t.span.end),
                    }))
                }
            }
            _ if token.raw == "(" => {
                self.pos += 1;
                let inner = self.parse_sum()?;
                if self
                    .peek()
                    .is_some_and(|token| token.kind == ValueTokenKind::CloseParen)
                {
                    self.pos += 1;
                }
                Ok(inner)
            }
            ValueTokenKind::CloseParen | ValueTokenKind::Comma => Ok(unknown_at(token.span)),
            ValueTokenKind::Number => {
                let span = token.span;
                self.pos += 1;
                Ok(CalcExpr {
                    ty: CalcType::Number,
                    span,
                    result_span: span,
                })
            }
            ValueTokenKind::Dimension { .. } => {
                let span = token.span;
                self.pos += 1;
                Ok(CalcExpr {
                    ty: CalcType::Dimension,
                    span,
                    result_span: span,
                })
            }
            ValueTokenKind::Percentage => {
                let span = token.span;
                self.pos += 1;
                Ok(CalcExpr {
                    ty: CalcType::Percentage,
                    span,
                    result_span: span,
                })
            }
            _ => {
                let span = token.span;
                self.pos += 1;
                Ok(unknown_at(span))
            }
        }
    }
}

fn unknown_at(span: Span) -> CalcExpr {
    CalcExpr {
        ty: CalcType::Unknown,
        span,
        result_span: span,
    }
}

fn validates_math_function(name: &str) -> bool {
    is_math_function(name) && !name.eq_ignore_ascii_case("calc-size")
}

fn operator<'a>(token: &'a ValueToken<'a>, first: &'a str, second: &'a str) -> Option<&'a str> {
    let raw = token.raw;
    (raw == first || raw == second).then_some(raw)
}

fn combine_add(left: CalcExpr, right: CalcExpr, _op: &str) -> Result<CalcExpr, CalcMismatch> {
    let is_number = |ty| ty == CalcType::Number;
    let is_unit = |ty| matches!(ty, CalcType::Dimension | CalcType::Percentage);
    if (is_number(left.ty) && is_unit(right.ty)) || (is_unit(left.ty) && is_number(right.ty)) {
        return Err(CalcMismatch {
            span: Span {
                start: left.span.start,
                end: right.span.end,
            },
        });
    }
    let ty = match (left.ty, right.ty) {
        (CalcType::Unknown, _) | (_, CalcType::Unknown) => CalcType::Unknown,
        (CalcType::Dimension, CalcType::Percentage)
        | (CalcType::Percentage, CalcType::Dimension) => CalcType::Unknown,
        (a, b) if a == b => a,
        _ => CalcType::Unknown,
    };
    let span = Span {
        start: left.span.start,
        end: right.span.end,
    };
    Ok(CalcExpr {
        ty,
        span,
        result_span: span,
    })
}

fn combine_mul(left: CalcExpr, right: CalcExpr, op: &str) -> CalcExpr {
    let span = Span {
        start: left.span.start,
        end: right.span.end,
    };
    let ty =
        if op == "/" {
            match (left.ty, right.ty) {
                (_, CalcType::Number) => left.ty,
                _ => CalcType::Unknown,
            }
        } else {
            match (left.ty, right.ty) {
                (CalcType::Number, CalcType::Number) => CalcType::Number,
                (CalcType::Number, CalcType::Dimension)
                | (CalcType::Dimension, CalcType::Number) => CalcType::Dimension,
                (CalcType::Number, CalcType::Percentage)
                | (CalcType::Percentage, CalcType::Number) => CalcType::Percentage,
                _ => CalcType::Unknown,
            }
        };
    CalcExpr {
        ty,
        span,
        result_span: span,
    }
}

fn evaluate_math_function(name: &str, args: &[CalcExpr], function_span: Span) -> CalcExpr {
    let lower = name.to_ascii_lowercase();
    if lower == "calc" {
        let Some(first) = args.first() else {
            return unknown_at(function_span);
        };
        return CalcExpr {
            ty: first.ty,
            span: function_span,
            result_span: first.span,
        };
    }
    if matches!(lower.as_str(), "min" | "max" | "clamp") {
        let ty = args.first().map(|arg| arg.ty).filter(|first| {
            matches!(
                first,
                CalcType::Number | CalcType::Dimension | CalcType::Percentage
            ) && args.iter().all(|arg| arg.ty == *first)
        });
        return CalcExpr {
            ty: ty.unwrap_or(CalcType::Unknown),
            span: function_span,
            result_span: args.first().map_or(function_span, |arg| arg.span),
        };
    }
    unknown_at(function_span)
}

/// Finds the first invalid math expression in `span`, or `None` when no math
/// function presents a known type mismatch or solves to a bare number for a
/// length property.
fn find_invalid_math_expression(
    source: &str,
    span: Span,
    property_is_length: bool,
) -> Option<Span> {
    let tokens = tokenize_value(source, span);
    let mut pos = 0;
    while pos < tokens.len() {
        if tokens[pos].kind == ValueTokenKind::Function {
            let name = tokens[pos].raw.strip_suffix('(').unwrap_or(tokens[pos].raw);
            if validates_math_function(name) {
                let mut parser = MathParser {
                    tokens: &tokens,
                    pos,
                };
                match parser.parse_math_function() {
                    Err(mismatch) => return Some(mismatch.span),
                    Ok(expr) => {
                        if property_is_length && expr.ty == CalcType::Number {
                            return Some(expr.result_span);
                        }
                        pos = parser.pos;
                        continue;
                    }
                }
            }
        }
        pos += 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::rejected_math_message;
    use crate::tester::{Tester, reject};
    use serde_json::json;

    #[test]
    fn calc_math_type_errors_are_reported() {
        let pass = [
            "a { margin-inline: calc(100% - 10px); }",
            "a { height: calc(2px + 1em); }",
        ];
        let fail = [
            reject(
                "a { height: calc(2px + 2); }",
                None,
                rejected_math_message("height", "2px + 2"),
                (1, 18, 1, 25),
            ),
            reject(
                "a { height: calc(2); }",
                None,
                rejected_math_message("height", "2"),
                (1, 18, 1, 19),
            ),
        ];
        Tester::new(
            "scss/declaration-property-value-no-unknown",
            json!([true]),
            pass,
            fail,
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }
}
