//! Selector text helpers: comment and string stripping, top-level comma splitting, pseudo-class scanning.

use super::{
    at_rule::*, declaration::*, gap::*, media::*, nesting::*, skip::*, unsorted::*, value::*,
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

/// Calls `f(span, raw_pseudo, pseudo_name)` for each pseudo-class (`:hover`,
/// `:not(...)`, etc., excluding `::` pseudo-elements) in a raw selector slice
/// starting at `base`.
pub fn for_each_selector_pseudo_class<'a>(
    raw: &'a str,
    base: u32,
    mut f: impl FnMut(Span, &'a str, &'a str),
) {
    for (value_start, value_end, name_start, name_end, is_element) in
        crate::utils::syntax::selector_pseudos(raw)
    {
        if is_element {
            continue;
        }
        let span = Span {
            start: base + value_start as u32,
            end: base + value_end as u32,
        };
        f(
            span,
            &raw[value_start..value_end],
            &raw[name_start..name_end],
        );
    }
}

/// Calls `f(span, raw_pseudo, pseudo_name)` for each pseudo-class in a
/// standard `@page` at-rule prelude.
pub fn for_each_at_page_pseudo_class<'a>(
    source: &'a str,
    at_rule: &AtRule<'a>,
    f: impl FnMut(Span, &'a str, &'a str),
) {
    if !at_rule.name.name.eq_ignore_ascii_case("page")
        || !crate::utils::is_standard_syntax_at_rule(source, at_rule)
    {
        return;
    }
    let Some(prelude) = crate::utils::at_rule_prelude_span(source, at_rule) else {
        return;
    };
    let raw = &source[prelude.start as usize..prelude.end as usize];
    for_each_selector_pseudo_class(raw, prelude.start, f);
}

/// Computes the trimmed span and slice of a selector (`getStrippedSelectorSource`).
#[must_use]
pub fn strip_selector_span(source: &str, span: Span) -> (Span, &str) {
    let raw = &source[span.start as usize..span.end as usize];
    let trimmed_start = raw.trim_start();
    let leading = raw.len() - trimmed_start.len();
    let trimmed = trimmed_start.trim_end();
    let new_start = span.start + leading as u32;
    let new_end = new_start + trimmed.len() as u32;
    (
        Span {
            start: new_start,
            end: new_end,
        },
        trimmed,
    )
}

/// Calls `f(stripped_span, selector_str)` for each non-interpolated complex
/// selector in `rule` when the rule's selector list is standard syntax and not
/// a custom property set (`--foo: {}`).
pub fn for_each_non_interpolated_selector<'a>(
    source: &'a str,
    rule: &'a QualifiedRule<'a>,
    mut f: impl FnMut(Span, &'a str),
) {
    let prelude_raw = &source[rule.selector.span.start as usize..rule.selector.span.end as usize];
    if prelude_raw.trim_end().ends_with(':')
        || crate::utils::syntax::has_interpolation(prelude_raw)
        || !crate::utils::syntax::is_standard_syntax_selector(prelude_raw)
    {
        return;
    }
    for sel in rule.selector.selectors {
        let (stripped_span, selector_str) = strip_selector_span(source, sel.span);
        if !crate::utils::syntax::has_interpolation(selector_str) {
            f(stripped_span, selector_str);
        }
    }
}

/// Replaces block comments and string literals in `s` with spaces while
/// preserving backslash escape sequences.
#[must_use]
pub fn strip_selector_comments_and_strings(s: &str) -> String {
    let bytes = s.as_bytes();
    let len = bytes.len();
    let mut out = String::with_capacity(len);
    let mut i = 0;
    while i < len {
        if bytes[i] == b'\\' {
            let next = skip_escape(s, i);
            out.push_str(&s[i..next]);
            i = next;
            continue;
        }
        if i + 1 < len && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            out.push(' ');
            i = skip_comment(bytes, i);
            continue;
        }
        if bytes[i] == b'"' || bytes[i] == b'\'' {
            let quote = bytes[i];
            out.push(' ');
            i += 1;
            while i < len && bytes[i] != quote {
                if bytes[i] == b'\\' {
                    i = skip_escape(s, i);
                } else {
                    i += 1;
                }
            }
            i = (i + 1).min(len);
            continue;
        }
        let ch = s[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// Skips a bracketed attribute selector `[...]` starting at `open_bracket_idx`
/// in `s`, respecting nested brackets and backslash escapes.
#[must_use]
pub fn skip_selector_attribute_brackets(s: &str, open_bracket_idx: usize) -> usize {
    let bytes = s.as_bytes();
    let len = bytes.len();
    let mut i = open_bracket_idx + 1;
    let mut depth = 1usize;
    while i < len && depth > 0 {
        if bytes[i] == b'\\' {
            i = skip_escape(s, i);
            continue;
        }
        if bytes[i] == b'[' {
            depth += 1;
        } else if bytes[i] == b']' {
            depth -= 1;
        }
        i += 1;
    }
    i
}

/// Advances past a CSS identifier starting at `start` in `s`, respecting
/// backslash escape sequences.
#[must_use]
pub fn skip_ident_with_escapes(s: &str, start: usize) -> usize {
    let bytes = s.as_bytes();
    let len = bytes.len();
    let mut i = start;
    while i < len {
        if bytes[i] == b'\\' {
            i = skip_escape(s, i);
        } else if is_css_ident_char(bytes[i]) {
            i += 1;
        } else {
            break;
        }
    }
    i
}

/// Finds the matching `)` for the `(` at `open_pos` in `s`, respecting
/// backslash escapes, or returns `s.len()` if unclosed.
#[must_use]
pub fn find_matching_paren_escaped(s: &str, open_pos: usize) -> usize {
    let bytes = s.as_bytes();
    let len = bytes.len();
    let mut i = open_pos + 1;
    let mut depth = 1usize;
    while i < len {
        if bytes[i] == b'\\' {
            i = skip_escape(s, i);
            continue;
        }
        if bytes[i] == b'(' {
            depth += 1;
        } else if bytes[i] == b')' {
            depth -= 1;
            if depth == 0 {
                return i;
            }
        }
        i += 1;
    }
    len
}

/// Finds the matching `}` for the `{` at `open_pos` in `s`, respecting
/// backslash escapes, or returns `s.len()` if unclosed.
#[must_use]
pub fn find_matching_brace_escaped(s: &str, open_pos: usize) -> usize {
    let bytes = s.as_bytes();
    let len = bytes.len();
    let mut i = open_pos + 1;
    let mut depth = 1usize;
    while i < len {
        if bytes[i] == b'\\' {
            i = skip_escape(s, i);
            continue;
        }
        if bytes[i] == b'{' {
            depth += 1;
        } else if bytes[i] == b'}' {
            depth -= 1;
            if depth == 0 {
                return i;
            }
        }
        i += 1;
    }
    len
}

/// Splits `s` on top-level commas outside `(...)` and `[...]`, respecting
/// backslash escapes.
#[must_use]
pub fn split_selector_top_level_commas(s: &str) -> Vec<&str> {
    let bytes = s.as_bytes();
    let len = bytes.len();
    let mut result = Vec::new();
    let mut start = 0;
    let mut i = 0;
    let mut paren_depth = 0usize;
    let mut bracket_depth = 0usize;
    while i < len {
        let b = bytes[i];
        if b == b'\\' {
            i = skip_escape(s, i);
            continue;
        }
        match b {
            b'(' => paren_depth += 1,
            b')' => paren_depth = paren_depth.saturating_sub(1),
            b'[' => bracket_depth += 1,
            b']' => bracket_depth = bracket_depth.saturating_sub(1),
            b',' if paren_depth == 0 && bracket_depth == 0 => {
                result.push(&s[start..i]);
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    result.push(&s[start..len]);
    result
}
