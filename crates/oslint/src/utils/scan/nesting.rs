//! Nested selector resolution.

use super::{
    at_rule::*, declaration::*, gap::*, media::*, selector::*, skip::*, unsorted::*, value::*,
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

/// Formats the parent selector expression for CSS Nesting substitution, wrapping in `:is(...)`
/// if there are multiple parent selectors or if the single parent selector is complex.
#[must_use]
pub(super) fn format_parent_selector_expr(parents: &[String]) -> Option<String> {
    if parents.is_empty() {
        return None;
    }
    if parents.len() > 1 {
        return Some(format!(":is({})", parents.join(", ")));
    }
    let only = &parents[0];
    if is_complex_selector_str(only) {
        Some(format!(":is({only})"))
    } else {
        Some(only.clone())
    }
}

/// Returns `true` if `selector` parses as a complex selector containing at least one combinator.
#[must_use]
pub(super) fn is_complex_selector_str(selector: &str) -> bool {
    use oxc_css_parser::{Allocator, ParserBuilder, ast::SelectorList};

    let allocator = Allocator::default();
    if let Ok(list) = ParserBuilder::new(&allocator, selector)
        .build()
        .parse::<SelectorList>()
    {
        list.selectors.len() != 1 || list.selectors[0].children.len() > 1
    } else {
        true
    }
}

/// Resolves a single child selector `raw` against `parent_expr` by replacing unescaped `&`
/// occurrences outside strings and comments, or prepending `{parent_expr} ` if `&` is absent.
#[must_use]
pub fn resolve_single_nested_selector(raw: &str, parent_expr: &str) -> String {
    use crate::utils::text::{skip_comment, skip_quoted};

    let bytes = raw.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    let mut last_copy = 0usize;
    let mut out = String::new();
    let mut found_amp = false;
    while i < len {
        match bytes[i] {
            b'\\' => i = skip_escape(raw, i),
            b'"' | b'\'' => i = skip_quoted(bytes, i),
            b'/' if i + 1 < len && bytes[i + 1] == b'*' => i = skip_comment(bytes, i),
            b'&' => {
                found_amp = true;
                out.push_str(&raw[last_copy..i]);
                out.push_str(parent_expr);
                i += 1;
                last_copy = i;
            }
            _ => i += 1,
        }
    }
    if found_amp {
        out.push_str(&raw[last_copy..]);
        out
    } else {
        format!("{parent_expr} {raw}")
    }
}

/// Resolves each selector in `rule` against `parent_selectors` according to CSS Nesting
/// (`@csstools/selector-resolve-nested`).
#[must_use]
pub fn resolve_nested_rule_selectors(
    rule: &oxc_css_parser::ast::QualifiedRule<'_>,
    parent_selectors: Option<&[String]>,
    source: &str,
) -> Vec<String> {
    let parent_expr = parent_selectors.and_then(format_parent_selector_expr);
    rule.selector
        .selectors
        .iter()
        .map(|sel| {
            let raw = source[sel.span.start as usize..sel.span.end as usize].trim();
            match &parent_expr {
                None => raw.to_string(),
                Some(parent) => resolve_single_nested_selector(raw, parent),
            }
        })
        .collect()
}

/// Replaces trailing selector commas immediately preceding `{` (with only whitespace or comments
/// in between) with spaces of the same byte length so `oxc_css_parser` can parse rules like
/// `b a, { color: red; }` while preserving all byte offsets.
#[must_use]
pub fn blank_trailing_selector_commas(source: &str) -> Option<String> {
    use crate::utils::text::{skip_comment, skip_quoted};

    let bytes = source.as_bytes();
    let len = bytes.len();
    let mut commas_to_blank = Vec::new();
    let mut i = 0usize;
    while i < len {
        match bytes[i] {
            b'\\' => i = skip_escape(source, i),
            b'"' | b'\'' => i = skip_quoted(bytes, i),
            b'/' if i + 1 < len && bytes[i + 1] == b'*' => i = skip_comment(bytes, i),
            b'/' if i + 1 < len && bytes[i + 1] == b'/' => {
                i = skip_line_comment_bounded(bytes, i, len);
            }
            b',' => {
                let comma_idx = i;
                let mut j = skip_ws_and_comments_bounded(bytes, i + 1, len);
                while j + 1 < len && bytes[j] == b'/' && bytes[j + 1] == b'/' {
                    j = skip_line_comment_bounded(bytes, j, len);
                    j = skip_ws_and_comments_bounded(bytes, j, len);
                }
                if j < len && bytes[j] == b'{' {
                    commas_to_blank.push(comma_idx);
                }
                i += 1;
            }
            _ => i += 1,
        }
    }
    if commas_to_blank.is_empty() {
        return None;
    }
    let mut out = String::with_capacity(len);
    let mut last = 0usize;
    for idx in commas_to_blank {
        out.push_str(&source[last..idx]);
        out.push(' ');
        last = idx + 1;
    }
    out.push_str(&source[last..]);
    Some(out)
}
