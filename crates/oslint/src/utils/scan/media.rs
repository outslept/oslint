//! Media feature scanners.

use super::{
    at_rule::*, declaration::*, gap::*, nesting::*, selector::*, skip::*, unsorted::*, value::*,
};
use crate::utils::{
    at_rule_prelude_span, decl_value_span, is_valid_hex,
    reference::{LEVEL_ONE_AND_TWO_PSEUDO_ELEMENTS, in_set_ignore_case},
    text::{skip_comment, skip_quoted, trim_subslice},
};
use oxc_css_parser::{
    Span,
    ast::{AtRule, Declaration, QualifiedRule, Statement},
    token::Comment,
};

/// Calls `f(feature_name, span)` for every media feature name in an `@media` at-rule,
/// including features nested inside parenthesized media conditions `((a) and (b))`.
pub fn for_each_at_rule_media_feature_name<'a>(
    source: &'a str,
    at_rule: &AtRule<'_>,
    mut f: impl FnMut(&'a str, Span),
) {
    if !at_rule.name.name.eq_ignore_ascii_case("media") {
        return;
    }
    let Some(prelude) = at_rule_prelude_span(source, at_rule) else {
        return;
    };
    let params = &source[prelude.start as usize..prelude.end as usize];
    let tokens = tokenize_value(
        params,
        Span {
            start: 0,
            end: params.len() as u32,
        },
    );
    let mut stack: Vec<(usize, bool, bool)> = Vec::new();
    let mut leaf_groups: Vec<(usize, usize)> = Vec::new();
    let mut had_nested = false;

    for tok in &tokens {
        match tok.kind {
            ValueTokenKind::Function => stack.push((tok.span.start as usize, false, false)),
            ValueTokenKind::Other if tok.raw == "(" => {
                if let Some(parent) = stack.last_mut()
                    && parent.1
                {
                    parent.2 = true;
                    had_nested = true;
                }
                stack.push((tok.span.start as usize, true, false));
            }
            ValueTokenKind::CloseParen => {
                if let Some((open_byte, is_plain, has_child_plain)) = stack.pop()
                    && is_plain
                    && !has_child_plain
                {
                    leaf_groups.push((open_byte, tok.span.end as usize));
                }
            }
            _ => {}
        }
    }

    if !had_nested {
        for (start, end) in crate::utils::syntax::media_feature_names(params) {
            f(
                &params[start..end],
                Span {
                    start: prelude.start + start as u32,
                    end: prelude.start + end as u32,
                },
            );
        }
        return;
    }

    for (g_start, g_end) in leaf_groups {
        for (s, e) in crate::utils::syntax::media_feature_names(&params[g_start..g_end]) {
            let start = g_start + s;
            let end = g_start + e;
            f(
                &params[start..end],
                Span {
                    start: prelude.start + start as u32,
                    end: prelude.start + end as u32,
                },
            );
        }
    }
}

/// Structural representation of a plain or range `<media-feature>` inside `( ... )`.
#[derive(Debug, Clone, Copy)]
pub enum ScannedMediaFeature<'t, 'a> {
    /// `<mf-name> : <mf-value>`
    Plain {
        /// The feature name token preceding `:`.
        name_tok: &'t crate::utils::ValueToken<'a>,
        /// The `:` separator token.
        colon_tok: &'t crate::utils::ValueToken<'a>,
    },
    /// `<mf-name> <op> <mf-value>`, `<mf-value> <op> <mf-name>`, or
    /// `<mf-value> <op1> <mf-name> <op2> <mf-value>`.
    Range {
        /// The feature name token.
        name_tok: &'t crate::utils::ValueToken<'a>,
        /// Whether the range uses a single `=` operator.
        exact_operator: bool,
    },
}

/// Parses the tokens inside `( ... )` as a plain or range `<media-feature>`,
/// validating candidate feature name tokens with `is_name` and value slices with `is_value`.
#[must_use]
pub fn scan_plain_or_range_media_feature<'t, 'a>(
    tokens: &'t [crate::utils::ValueToken<'a>],
    is_name: impl Fn(&crate::utils::ValueToken<'a>) -> bool,
    is_value: impl Fn(&[crate::utils::ValueToken<'a>]) -> bool,
) -> Option<ScannedMediaFeature<'t, 'a>> {
    use crate::utils::ValueTokenKind;

    if tokens.is_empty() {
        return None;
    }
    let mut depth = 0usize;
    let mut colons = Vec::new();
    let mut ops: Vec<(usize, usize, &'static str)> = Vec::new();
    let mut i = 0usize;
    while i < tokens.len() {
        let tok = &tokens[i];
        match tok.kind {
            ValueTokenKind::Function => depth += 1,
            ValueTokenKind::Other if tok.raw == "(" => {
                if depth == 0 {
                    return None;
                }
                depth += 1;
            }
            ValueTokenKind::CloseParen => {
                if depth == 0 {
                    return None;
                }
                depth -= 1;
            }
            ValueTokenKind::Colon if depth == 0 => colons.push(i),
            ValueTokenKind::Other if depth == 0 && matches!(tok.raw, "<" | ">" | "=") => {
                if matches!(tok.raw, "<" | ">")
                    && i + 1 < tokens.len()
                    && tokens[i + 1].kind == ValueTokenKind::Other
                    && tokens[i + 1].raw == "="
                    && tok.span.end == tokens[i + 1].span.start
                {
                    let op = if tok.raw == "<" { "<=" } else { ">=" };
                    ops.push((i, i + 2, op));
                    i += 2;
                    continue;
                }
                if i + 1 < tokens.len()
                    && tokens[i + 1].kind == ValueTokenKind::Other
                    && matches!(tokens[i + 1].raw, "<" | ">" | "=")
                {
                    return None;
                }
                let op = match tok.raw {
                    "<" => "<",
                    ">" => ">",
                    _ => "=",
                };
                ops.push((i, i + 1, op));
            }
            _ => {}
        }
        i += 1;
    }
    if depth != 0 {
        return None;
    }
    if !colons.is_empty() {
        if colons.len() != 1 || !ops.is_empty() || colons[0] != 1 {
            return None;
        }
        let name_tok = &tokens[0];
        let colon_tok = &tokens[1];
        let val_tokens = &tokens[2..];
        if !is_name(name_tok) || !is_value(val_tokens) {
            return None;
        }
        return Some(ScannedMediaFeature::Plain {
            name_tok,
            colon_tok,
        });
    }
    match *ops.as_slice() {
        [(op_start, op_end, op)] => {
            let left = &tokens[..op_start];
            let right = &tokens[op_end..];
            let exact_operator = op == "=";
            if let [name_tok] = left
                && is_name(name_tok)
                && is_value(right)
            {
                return Some(ScannedMediaFeature::Range {
                    name_tok,
                    exact_operator,
                });
            }
            if let [name_tok] = right
                && is_name(name_tok)
                && is_value(left)
            {
                return Some(ScannedMediaFeature::Range {
                    name_tok,
                    exact_operator,
                });
            }
            None
        }
        [(op1_start, op1_end, op1), (op2_start, op2_end, op2)] => {
            let same_dir = (matches!(op1, "<" | "<=") && matches!(op2, "<" | "<="))
                || (matches!(op1, ">" | ">=") && matches!(op2, ">" | ">="));
            if !same_dir {
                return None;
            }
            let left = &tokens[..op1_start];
            let mid = &tokens[op1_end..op2_start];
            let right = &tokens[op2_end..];
            if let [name_tok] = mid
                && is_name(name_tok)
                && is_value(left)
                && is_value(right)
            {
                return Some(ScannedMediaFeature::Range {
                    name_tok,
                    exact_operator: false,
                });
            }
            None
        }
        _ => None,
    }
}
