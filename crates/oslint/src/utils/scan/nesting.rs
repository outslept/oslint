//! Nested selector resolution.

use super::skip::*;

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
