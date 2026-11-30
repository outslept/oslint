pub use crate::diagnostic::{Edit, EditInfo, Fix};
use crate::{LintPass, lint_once, rules::ConfiguredRule};
use oxc_css_parser::{Allocator, ParserBuilder, Span, Syntax, ast::Stylesheet};

/// Stylelint v16+ autofix execution mode (`fix?: boolean | "lax" | "strict"` and `computeEditInfo?: boolean`).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum FixMode {
    /// Do not apply fixes or compute `EditInfo`.
    #[default]
    Disabled,
    /// Do not mutate source text, but compute single-range `EditInfo` for warnings.
    ComputeEditInfo,
    /// Apply non-overlapping fixes across up to `MAX_FIX_PASSES` passes (`fix: true | "lax"`).
    ApplyLax,
    /// Apply fixes only if the resulting stylesheet re-parses without syntax errors (`fix: "strict"`).
    ApplyStrict,
}

impl FixMode {
    /// Returns `true` if fixes should be applied to the source text.
    #[inline]
    #[must_use]
    pub const fn should_apply(self) -> bool {
        matches!(self, Self::ApplyLax | Self::ApplyStrict)
    }

    /// Returns `true` if `EditInfo` should be computed for individual warnings.
    #[inline]
    #[must_use]
    pub const fn should_compute_edit_info(self) -> bool {
        matches!(self, Self::ComputeEditInfo)
    }
}

/// Ergonomic builder passed to rule fix closures (modeled after `RuleFixer` in `oxc_linter`).
#[derive(Debug, Clone, Copy)]
pub struct RuleFixer<'a> {
    source_text: &'a str,
}

impl<'a> RuleFixer<'a> {
    /// Creates a new `RuleFixer` bound to `source_text`.
    #[inline]
    #[must_use]
    pub const fn new(source_text: &'a str) -> Self {
        Self { source_text }
    }

    /// Returns the full source text of the file being linted.
    #[inline]
    #[must_use]
    pub const fn source_text(self) -> &'a str {
        self.source_text
    }

    /// Returns the source slice covered by `span`.
    #[inline]
    #[must_use]
    pub fn slice(self, span: Span) -> &'a str {
        let start = (span.start as usize).min(self.source_text.len());
        let end = (span.end as usize).min(self.source_text.len());
        if start <= end {
            &self.source_text[start..end]
        } else {
            ""
        }
    }

    /// Replaces `span` with `text`.
    #[inline]
    #[must_use]
    pub fn replace(self, span: Span, text: impl Into<String>) -> Fix {
        Fix::single(span, text)
    }

    /// Replaces the byte range `[start, end]` with `text`.
    #[inline]
    #[must_use]
    pub fn replace_range(self, start: u32, end: u32, text: impl Into<String>) -> Fix {
        Fix::single(Span { start, end }, text)
    }

    /// Deletes `span`.
    #[inline]
    #[must_use]
    pub fn delete(self, span: Span) -> Fix {
        Fix::delete(span)
    }

    /// Deletes the byte range `[start, end]`.
    #[inline]
    #[must_use]
    pub fn delete_range(self, start: u32, end: u32) -> Fix {
        Fix::delete(Span { start, end })
    }

    /// Inserts `text` immediately before `span`.
    #[inline]
    #[must_use]
    pub fn insert_before(self, span: Span, text: impl Into<String>) -> Fix {
        Fix::insert_before(span, text)
    }

    /// Inserts `text` immediately after `span`.
    #[inline]
    #[must_use]
    pub fn insert_after(self, span: Span, text: impl Into<String>) -> Fix {
        Fix::insert_after(span, text)
    }

    /// Combines multiple [`Edit`]s into a single atomic [`Fix`].
    #[inline]
    #[must_use]
    pub fn composite(self, edits: impl IntoIterator<Item = Edit>) -> Fix {
        Fix::from_edits(edits.into_iter().collect())
    }

    /// Returns an empty no-op [`Fix`].
    #[inline]
    #[must_use]
    pub const fn noop(self) -> Fix {
        Fix::empty()
    }
}

/// Applies all non-overlapping fixes to `source` in a single pass.
///
/// Multi-edit [`Fix`]es are first normalized into a single atomic [`Edit`] over
/// `[min_start, max_end]` so a composite fix from one rule can never partially
/// interleave with an edit from another rule.
#[must_use]
pub fn apply_fixes(source: &str, fixes: &[Fix]) -> (String, bool) {
    if fixes.is_empty() {
        return (source.to_string(), false);
    }

    let mut edits: Vec<Edit> = fixes
        .iter()
        .filter_map(|f| f.normalize_to_single_edit(source))
        .collect();

    if edits.is_empty() {
        return (source.to_string(), false);
    }

    edits.sort_by_key(|e| (e.span.start, e.span.end));

    let mut filtered: Vec<&Edit> = Vec::with_capacity(edits.len());
    let mut last_end = 0u32;
    let mut last_was_insertion = false;
    let mut has_prev = false;

    for edit in &edits {
        if has_prev {
            if edit.span.start < last_end {
                continue;
            }
            // Prevent two distinct rules from performing zero-width insertions at the exact same offset.
            if edit.is_insertion() && last_was_insertion && edit.span.start == last_end {
                continue;
            }
        }
        last_end = edit.span.end;
        last_was_insertion = edit.is_insertion();
        has_prev = true;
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

/// Applies fixes according to `mode`, validating syntax in [`FixMode::ApplyStrict`].
#[must_use]
pub fn apply_fixes_with_mode(
    source: &str,
    syntax: Syntax,
    fixes: &[Fix],
    mode: FixMode,
) -> (String, bool) {
    if !mode.should_apply() {
        return (source.to_string(), false);
    }
    let (candidate, changed) = apply_fixes(source, fixes);
    if !changed {
        return (candidate, false);
    }
    if mode == FixMode::ApplyStrict && !can_parse_stylesheet(&candidate, syntax) {
        return (source.to_string(), false);
    }
    (candidate, true)
}

#[inline]
fn can_parse_stylesheet(source: &str, syntax: Syntax) -> bool {
    let allocator = Allocator::default();
    let mut parser = ParserBuilder::new(&allocator, source)
        .syntax(syntax)
        .build();
    parser.parse::<Stylesheet>().is_ok()
}

/// Computes Stylelint `computeEditInfo` `(start_utf16, end_utf16, replacement)` for a single [`Fix`].
#[must_use]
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

/// Computes a typed [`EditInfo`] for a single [`Fix`] if it does not overlap `seen_ranges`.
#[must_use]
pub fn compute_edit_info(
    source: &str,
    fix: &Fix,
    seen_ranges: &mut Vec<(u32, u32)>,
) -> Option<EditInfo> {
    let (start, end, text) = non_overlapping_edit_info(source, fix, seen_ranges)?;
    Some(EditInfo {
        range: [start, end],
        text,
    })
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn composite_fix_normalizes_and_prevents_partial_interleaving() {
        let source = "a { color: RGB(0, 0, 0); }";
        let fixer = RuleFixer::new(source);

        // Rule 1 emits a composite fix touching "RGB(" and ")"
        let composite = fixer.composite([
            Edit::new(Span { start: 11, end: 14 }, "rgb"),
            Edit::new(Span { start: 22, end: 23 }, " /*ok*/)"),
        ]);
        let normalized = composite.normalize_to_single_edit(source).unwrap();
        assert_eq!(normalized.span, Span { start: 11, end: 23 });
        assert_eq!(normalized.replacement, "rgb(0, 0, 0 /*ok*/)");

        // Rule 2 emits an edit inside `(0, 0, 0)` at [15..16].
        // Because Rule 1's composite fix spans [11..23], Rule 2's interior edit
        // is skipped in this pass rather than corrupting Rule 1's composite edit.
        let interior = fixer.replace_range(15, 16, "255");
        let (fixed, changed) = apply_fixes(source, &[composite, interior]);
        assert!(changed);
        assert_eq!(fixed, "a { color: rgb(0, 0, 0 /*ok*/); }");
    }

    #[test]
    fn duplicate_zero_width_insertions_at_same_offset_do_not_double_insert() {
        let source = "a { color: red }";
        let fixer = RuleFixer::new(source);
        let ins1 = fixer.insert_after(Span { start: 14, end: 14 }, ";");
        let ins2 = fixer.insert_after(Span { start: 14, end: 14 }, ";");

        let (fixed, changed) = apply_fixes(source, &[ins1, ins2]);
        assert!(changed);
        assert_eq!(fixed, "a { color: red; }");
    }

    #[test]
    fn strict_fix_mode_rejects_broken_syntax() {
        let source = "a { color: red; }";
        let fixer = RuleFixer::new(source);
        let broken = fixer.replace_range(2, 3, ""); // deletes opening `{`

        let (strict_out, strict_changed) =
            apply_fixes_with_mode(source, Syntax::Css, &[broken.clone()], FixMode::ApplyStrict);
        assert!(!strict_changed);
        assert_eq!(strict_out, source);

        let (_, lax_changed) =
            apply_fixes_with_mode(source, Syntax::Css, &[broken], FixMode::ApplyLax);
        assert!(lax_changed);
    }
}
