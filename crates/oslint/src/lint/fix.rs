pub use crate::diagnostic::{Edit, Fix};
use crate::{LintPass, lint_once, rules::ConfiguredRule};
use oxc_css_parser::Syntax;

pub fn apply_fixes(source: &str, fixes: &[Fix]) -> (String, bool) {
    let mut edits: Vec<&Edit> = fixes.iter().flat_map(|f| &f.edits).collect();
    if edits.is_empty() {
        return (source.to_string(), false);
    }
    edits.sort_by_key(|e| (e.span.start, e.span.end));
    let mut filtered: Vec<&Edit> = Vec::with_capacity(edits.len());
    let mut last_end = 0u32;
    for edit in edits {
        if edit.span.start < last_end {
            continue;
        }
        if edit.span.end as usize > source.len() || edit.span.start > edit.span.end {
            continue;
        }
        if !source.is_char_boundary(edit.span.start as usize)
            || !source.is_char_boundary(edit.span.end as usize)
        {
            continue;
        }
        last_end = edit.span.end;
        filtered.push(edit);
    }
    if filtered.is_empty() {
        return (source.to_string(), false);
    }
    let mut out = String::with_capacity(source.len());
    let mut cursor = 0usize;
    for edit in filtered {
        let start = edit.span.start as usize;
        let end = edit.span.end as usize;
        out.push_str(&source[cursor..start]);
        out.push_str(&edit.replacement);
        cursor = end;
    }
    out.push_str(&source[cursor..]);
    let changed = out != source;
    (out, changed)
}

/// Computes Stylelint `computeEditInfo` `(start_utf16, end_utf16, replacement)` for a single [`Fix`].
pub fn edit_info(source: &str, fix: &Fix) -> (u32, u32, String) {
    let (fixed, _) = apply_fixes(source, std::slice::from_ref(fix));
    let original: Vec<u16> = source.encode_utf16().collect();
    let updated: Vec<u16> = fixed.encode_utf16().collect();
    let prefix = original
        .iter()
        .zip(&updated)
        .take_while(|(a, b)| a == b)
        .count();
    let suffix = original[prefix..]
        .iter()
        .rev()
        .zip(updated[prefix..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let mut start = prefix;
    let mut end = original.len() - suffix;
    let mut text_start = prefix;
    let mut text_end = updated.len() - suffix;
    if start == end {
        if start > 0 {
            start -= 1;
            text_start -= 1;
        } else if end < original.len() {
            end += 1;
            text_end += 1;
        }
    }
    (
        start as u32,
        end as u32,
        String::from_utf16_lossy(&updated[text_start..text_end]),
    )
}

/// Computes [`edit_info`] and records its UTF-16 range in `seen_ranges` if it does not overlap
/// any previously recorded range in the same pass.
pub fn non_overlapping_edit_info(
    source: &str,
    fix: &Fix,
    seen_ranges: &mut Vec<(u32, u32)>,
) -> Option<(u32, u32, String)> {
    let (start, end, text) = edit_info(source, fix);
    if seen_ranges.iter().any(|&(s, e)| start < e && s < end) {
        return None;
    }
    seen_ranges.push((start, end));
    Some((start, end, text))
}

const MAX_FIX_PASSES: usize = 10;

pub fn fix_from_pass(
    source: &str,
    syntax: Syntax,
    active_rules: &[ConfiguredRule],
    quiet: bool,
    mut pass: LintPass,
) -> (String, LintPass) {
    let mut current = source.to_string();
    for _ in 0..MAX_FIX_PASSES {
        if pass.fixes.is_empty() {
            return (current, pass);
        }
        let fixes = std::mem::take(&mut pass.fixes);
        let (next, changed) = apply_fixes(&current, &fixes);
        if !changed {
            return (current, pass);
        }
        current = next;
        pass = lint_once(&current, syntax, active_rules, quiet);
    }
    (current, pass)
}
