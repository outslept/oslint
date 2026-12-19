//! Fix application: `Safe` selection, rollback on broken syntax, fixpoint loop.

use std::path::Path;

use oxc_css_parser::{Span, Syntax};

#[cfg(test)]
use super::pass::lint_once_with;
use super::pass::{LintPass, lint_once_with_path};
use crate::{
    diagnostic::{Edit, Fix, FixKind},
    lint::{DisableScope, LintOptions},
    rules::RuleSet,
};

/// How `--fix` treats syntax errors (stylelint 17: `strict` by default, or `lax`).
///
/// In stylelint, `lax` parses the file with `postcss-safe-parser`. We have no
/// equivalent: a file with a fatal parser error is not fixed in either mode.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum FixMode {
    /// Fixes only files without syntax errors; the result must also parse without errors.
    #[default]
    Strict,
    /// Also fixes files with recoverable errors; rolls back only if the error count grows.
    Lax,
}

/// Applies non-overlapping fixes in a single pass, or `None` if nothing changes.
///
/// A multi-edit [`Fix`] is first normalized into a single [`Edit`] over
/// `[min_start, max_end]`, so it can never interleave with edits from other rules.
/// With `safe_only`, fixes that are not [`FixKind::Safe`] are skipped. Edits that are
/// out of range or not on char boundaries are dropped.
fn apply_fixes(source: &str, fixes: &[Fix], safe_only: bool) -> Option<String> {
    let mut edits: Vec<Edit> = fixes
        .iter()
        .filter(|fix| !safe_only || fix.kind == FixKind::Safe)
        .filter_map(|fix| fix.normalize_to_single_edit(source))
        .collect();
    if edits.is_empty() {
        return None;
    }
    edits.sort_by_key(|edit| (edit.span.start, edit.span.end));

    let mut out = String::with_capacity(source.len());
    // End of the last accepted edit.
    let mut cursor = 0usize;
    let mut last_was_insertion = false;
    for edit in &edits {
        let (start, end) = (edit.span.start as usize, edit.span.end as usize);
        if start < cursor
            || start > end
            || !source.is_char_boundary(start)
            || !source.is_char_boundary(end)
        {
            continue;
        }
        // Never take two zero-width insertions at the same offset from different rules.
        if edit.is_insertion() && last_was_insertion && start == cursor {
            continue;
        }
        out.push_str(&source[cursor..start]);
        out.push_str(&edit.replacement);
        cursor = end;
        last_was_insertion = edit.is_insertion();
    }
    out.push_str(&source[cursor..]);
    (out != source).then_some(out)
}

/// Byte length of the longest common prefix of `a` and `b`, in whole characters.
fn common_prefix_len(a: &str, b: &str) -> usize {
    let mut len = 0;
    for (x, y) in a.chars().zip(b.chars()) {
        if x != y {
            break;
        }
        len += x.len_utf8();
    }
    len
}

/// Byte length of the longest common suffix of `a` and `b`, in whole characters.
fn common_suffix_len(a: &str, b: &str) -> usize {
    let mut len = 0;
    for (x, y) in a.chars().rev().zip(b.chars().rev()) {
        if x != y {
            break;
        }
        len += x.len_utf8();
    }
    len
}

/// Length of `text` in UTF-16 code units.
fn utf16_len(text: &str) -> u32 {
    if text.is_ascii() {
        text.len() as u32
    } else {
        text.chars().map(|c| c.len_utf16() as u32).sum()
    }
}

/// Range and replacement text of a pure insertion or deletion of the text `extra`
/// (the non-empty one of `removed` and `added`) at byte `at`, as a diff of the whole
/// file reports it: slid forward over text that repeats `extra`.
///
/// `removed` is the deleted text that starts at `at`; it is empty for an insertion.
fn slid_edit(source: &str, at: usize, removed: &str, added: &str) -> (usize, usize, String) {
    let extra = if removed.is_empty() { added } else { removed };
    let tail = &source[at + removed.len()..];
    // Length of the common prefix of `tail` and `extra + tail`.
    let slide: usize = tail
        .chars()
        .zip(extra.chars().chain(tail.chars()))
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.len_utf8())
        .sum();
    let from = at + slide;
    if removed.is_empty() {
        let text = if slide >= extra.len() {
            tail[slide - extra.len()..slide].to_owned()
        } else {
            format!("{}{}", &extra[slide..], &tail[..slide])
        };
        (from, from, text)
    } else {
        (from, from + removed.len(), String::new())
    }
}

/// Stylelint `computeEditInfo`: `(start_utf16, end_utf16, replacement)` for a single [`Fix`].
///
/// The range is the smallest differing piece of the fix's edit, so it never splits a
/// surrogate pair. Like a diff of the whole file, a pure insertion or deletion slides
/// forward over text equal to the inserted or deleted text. An empty range (a pure
/// insertion) is widened by one character.
/// Only the edited region is diffed, so the cost does not depend on the file size
/// beyond one scan to convert the byte offset to UTF-16.
///
/// `None` for fixes that are out of range or change nothing.
fn edit_info(source: &str, fix: &Fix) -> Option<(u32, u32, String)> {
    let edit = fix.normalize_to_single_edit(source)?;
    let (start, end) = (edit.span.start as usize, edit.span.end as usize);
    if start > end
        || end > source.len()
        || !source.is_char_boundary(start)
        || !source.is_char_boundary(end)
    {
        return None;
    }

    let old = &source[start..end];
    let new = edit.replacement.as_str();
    if old == new {
        return None;
    }
    let prefix = common_prefix_len(old, new);
    let (mut from, mut to, inserted) = if prefix < old.len().min(new.len()) {
        // The texts differ inside both: the common suffix bounds the changed piece.
        let suffix = common_suffix_len(&old[prefix..], &new[prefix..]);
        let inserted = new[prefix..new.len() - suffix].to_owned();
        (start + prefix, end - suffix, inserted)
    } else {
        // One text is a prefix of the other: a pure insertion or deletion.
        slid_edit(source, start + prefix, &old[prefix..], &new[prefix..])
    };

    // Context characters kept around a pure insertion. Stylelint widens toward
    // the right when the insertion starts at the fixed node, otherwise toward the
    // left, falling back to the other side at the source edge.
    let (mut before, mut after) = ("", "");
    if from == to {
        let at_node_start = fix.node.is_some_and(|node| node.start as usize == from);
        let right = if at_node_start {
            source[to..].chars().next().map(|ch| to + ch.len_utf8())
        } else {
            None
        };
        if let Some(widened) = right {
            after = &source[to..widened];
            to = widened;
        } else if let Some(ch) = source[..from].chars().next_back() {
            let widened = from - ch.len_utf8();
            before = &source[widened..from];
            from = widened;
        } else if let Some(ch) = source[to..].chars().next() {
            let widened = to + ch.len_utf8();
            after = &source[to..widened];
            to = widened;
        }
    }

    let mut text = String::with_capacity(before.len() + inserted.len() + after.len());
    text.push_str(before);
    text.push_str(&inserted);
    text.push_str(after);

    let start_utf16 = utf16_len(&source[..from]);
    let end_utf16 = start_utf16 + utf16_len(&source[from..to]);
    Some((start_utf16, end_utf16, text))
}

/// The UTF-16 range of the byte `span`, or `None` if it is out of range or splits a char.
fn utf16_span(source: &str, span: Span) -> Option<(u32, u32)> {
    let (from, to) = (span.start as usize, span.end as usize);
    if from > to
        || to > source.len()
        || !source.is_char_boundary(from)
        || !source.is_char_boundary(to)
    {
        return None;
    }
    let start = utf16_len(&source[..from]);
    Some((start, start + utf16_len(&source[from..to])))
}

/// Computes [`edit_info`] and records its UTF-16 range in `seen_ranges`
/// if it does not overlap any previously recorded range.
///
/// As in Stylelint's edit info, the range checked for an overlap is the one of the
/// fix's node (`Fix::node`) when the rule gave one, and otherwise the narrowed range
/// of the edit. The range recorded is always the narrowed one.
pub(crate) fn non_overlapping_edit_info(
    source: &str,
    fix: &Fix,
    seen_ranges: &mut Vec<(u32, u32)>,
) -> Option<(u32, u32, String)> {
    let (start, end, text) = edit_info(source, fix)?;
    let (from, to) = fix
        .node
        .and_then(|node| utf16_span(source, node))
        .unwrap_or((start, end));
    if seen_ranges.iter().any(|&(s, e)| from < e && s < to) {
        return None;
    }
    seen_ranges.push((start, end));
    Some((start, end, text))
}

const MAX_FIX_PASSES: usize = 10;

/// Everything the intermediate fixpoint passes need (the same options as the first pass).
pub(crate) struct FixRun<'a> {
    pub syntax: Syntax,
    pub rules: &'a RuleSet,
    pub quiet: bool,
    pub options: &'a LintOptions,
    pub scope: &'a DisableScope,
    pub path: Option<&'a Path>,
    pub mode: FixMode,
}

/// Fixpoint over `Safe` fixes, up to [`MAX_FIX_PASSES`] passes.
///
/// - A fatal parser error in the source: nothing is fixed.
/// - `Strict` and any recoverable error in the source: nothing is fixed.
/// - A pass that introduces a fatal error or increases the error count is rolled
///   back and the loop stops.
///
/// Returns the final text and the pass that corresponds exactly to it.
pub(crate) fn fix_with(source: &str, run: &FixRun<'_>, mut pass: LintPass) -> (String, LintPass) {
    let mut current = source.to_owned();
    if pass.parse_error.is_some() || (run.mode == FixMode::Strict && pass.syntax_errors > 0) {
        return (current, pass);
    }

    let mut applied_fixers: Vec<(String, usize)> = Vec::new();
    for _ in 0..MAX_FIX_PASSES {
        let Some(next) = apply_fixes(&current, &pass.fixes, true) else {
            break;
        };
        let candidate = lint_once_with_path(
            &next,
            run.syntax,
            run.rules,
            run.quiet,
            run.options,
            run.scope,
            run.path,
            true,
        );
        if candidate.parse_error.is_some() || candidate.syntax_errors > pass.syntax_errors {
            break;
        }
        for &(rule, count) in &pass.fixers {
            match applied_fixers.iter_mut().find(|(name, _)| name == rule) {
                Some((_, total)) => *total += count,
                None => applied_fixers.push((rule.to_owned(), count)),
            }
        }
        current = next;
        pass = candidate;
    }
    pass.applied_fixers = applied_fixers;
    (current, pass)
}

/// Lints `source` with default options and applies `Safe` fixes (`Lax` mode).
#[cfg(test)]
pub(crate) fn lint_and_fix(
    source: &str,
    syntax: Syntax,
    rules: &RuleSet,
    quiet: bool,
) -> (String, LintPass) {
    lint_and_fix_with(
        source,
        syntax,
        rules,
        quiet,
        &LintOptions::default(),
        &DisableScope::default(),
    )
}

/// Lints `source` under `options` and `scope` and applies `Safe` fixes (`Lax` mode).
#[cfg(test)]
pub(crate) fn lint_and_fix_with(
    source: &str,
    syntax: Syntax,
    rules: &RuleSet,
    quiet: bool,
    options: &LintOptions,
    scope: &DisableScope,
) -> (String, LintPass) {
    let run = FixRun {
        syntax,
        rules,
        quiet,
        options,
        scope,
        path: None,
        mode: FixMode::Lax,
    };
    let pass = lint_once_with(source, syntax, rules, quiet, options, scope);
    fix_with(source, &run, pass)
}

#[cfg(test)]
mod tests {
    use oxc_css_parser::Span;

    use super::*;
    use crate::{
        config::{Config, ConfigStore},
        diagnostic::StylelintWarning,
        lint::LintPatch,
    };

    const RED: &str = "a { color: red; }";
    const ZERO_UNIT: &str = r#"{"rules":{"length-zero-no-unit":true}}"#;

    fn span(start: u32, end: u32) -> Span {
        Span { start, end }
    }

    fn pass_with(source: &str, fixes: Vec<Fix>) -> LintPass {
        let mut pass = lint_once_with(
            source,
            Syntax::Css,
            &RuleSet::default(),
            false,
            &LintOptions::default(),
            &DisableScope::default(),
        );
        pass.fixes = fixes;
        pass
    }

    fn run_in<'a>(
        rules: &'a RuleSet,
        options: &'a LintOptions,
        scope: &'a DisableScope,
        mode: FixMode,
    ) -> FixRun<'a> {
        FixRun {
            syntax: Syntax::Css,
            rules,
            quiet: false,
            options,
            scope,
            path: None,
            mode,
        }
    }

    fn fatal_error() -> StylelintWarning {
        StylelintWarning {
            line: 1,
            column: 1,
            end_line: 1,
            end_column: 1,
            rule: "CssSyntaxError",
            severity: "error",
            text: String::new(),
            fix: None,
        }
    }

    /// `lint_and_fix` under a JSON config, returning only the fixed text.
    fn fixed(source: &str, config: &str) -> String {
        let store = ConfigStore::new(Config::from_json_str(config).unwrap(), LintPatch::default());
        let resolved = store.resolve(None);
        lint_and_fix(source, Syntax::Css, resolved.rule_set(), false).0
    }

    // ---- apply_fixes -----------------------------------------------------------------

    #[test]
    fn composite_fix_normalizes_and_prevents_partial_interleaving() {
        let source = "a { color: RGB(0, 0, 0); }";
        let composite = Fix::from_edits(vec![
            Edit::new(span(11, 14), "rgb"),
            Edit::new(span(22, 23), " /*ok*/)"),
        ]);
        let normalized = composite.normalize_to_single_edit(source).unwrap();
        assert_eq!(normalized.span, span(11, 23));
        assert_eq!(normalized.replacement, "rgb(0, 0, 0 /*ok*/)");

        // The interior edit is skipped because the composite fix covers [11..23].
        let interior = Fix::single(span(15, 16), "255");
        let fixed = apply_fixes(source, &[composite, interior], false).unwrap();
        assert_eq!(fixed, "a { color: rgb(0, 0, 0 /*ok*/); }");
    }

    #[test]
    fn duplicate_zero_width_insertions_at_same_offset_do_not_double_insert() {
        let source = "a { color: red }";
        let ins1 = Fix::insert_after(span(14, 14), ";");
        let ins2 = Fix::insert_after(span(14, 14), ";");
        let fixed = apply_fixes(source, &[ins1, ins2], false).unwrap();
        assert_eq!(fixed, "a { color: red; }");
    }

    #[test]
    fn edits_are_applied_in_source_order_regardless_of_input_order() {
        let source = "a { color: red; margin: 0px; }";
        let color = Fix::single(span(11, 14), "blue");
        let margin = Fix::single(span(24, 27), "0");
        let expected = "a { color: blue; margin: 0; }";

        let forward = apply_fixes(source, &[color.clone(), margin.clone()], false);
        let backward = apply_fixes(source, &[margin, color], false);
        assert_eq!(forward.as_deref(), Some(expected));
        assert_eq!(backward.as_deref(), Some(expected));
    }

    #[test]
    fn an_edit_that_overlaps_an_earlier_one_is_skipped() {
        let outer = Fix::single(span(11, 14), "blue");
        let inner = Fix::single(span(12, 13), "x");
        for fixes in [[outer.clone(), inner.clone()], [inner, outer]] {
            assert_eq!(
                apply_fixes(RED, &fixes, false).as_deref(),
                Some("a { color: blue; }")
            );
        }
    }

    #[test]
    fn edits_after_multibyte_text_land_on_the_right_bytes() {
        // `é` is two bytes.
        let fix = Fix::single(span(3, 4), "b");
        assert_eq!(apply_fixes("é a", &[fix], false).as_deref(), Some("é b"));
    }

    #[test]
    fn invalid_edits_are_dropped_instead_of_panicking() {
        let source = "é a";
        // Inside `é`, past the end, and inverted.
        for fix in [
            Fix::single(span(1, 1), "x"),
            Fix::single(span(0, 99), "x"),
            Fix::single(span(3, 2), "x"),
        ] {
            assert_eq!(apply_fixes(source, std::slice::from_ref(&fix), false), None);
            assert_eq!(edit_info(source, &fix), None);
        }
    }

    #[test]
    fn suggestions_are_not_applied_by_safe_fixing() {
        let fix = Fix::single(span(11, 14), "blue").suggestion();
        assert_eq!(apply_fixes(RED, std::slice::from_ref(&fix), true), None);
        // Without the `Safe` filter every kind is applied.
        assert_eq!(
            apply_fixes(RED, std::slice::from_ref(&fix), false).as_deref(),
            Some("a { color: blue; }")
        );
    }

    // ---- fix_with --------------------------------------------------------------------

    #[test]
    fn a_clean_pass_is_applied_in_both_modes() {
        let fix = Fix::single(span(11, 14), "blue");
        let (options, scope) = (LintOptions::default(), DisableScope::default());
        let rules = RuleSet::default();
        for mode in [FixMode::Strict, FixMode::Lax] {
            let run = run_in(&rules, &options, &scope, mode);
            let (out, _) = fix_with(RED, &run, pass_with(RED, vec![fix.clone()]));
            assert_eq!(out, "a { color: blue; }");
        }
    }

    #[test]
    fn a_pass_that_breaks_the_syntax_is_rolled_back() {
        // Deletes the opening `{`.
        let broken = Fix::delete(span(2, 3));
        let (options, scope) = (LintOptions::default(), DisableScope::default());
        let rules = RuleSet::default();
        for mode in [FixMode::Strict, FixMode::Lax] {
            let run = run_in(&rules, &options, &scope, mode);
            let (out, _) = fix_with(RED, &run, pass_with(RED, vec![broken.clone()]));
            assert_eq!(out, RED);
        }
    }

    #[test]
    fn strict_mode_refuses_recoverable_errors_and_lax_mode_fixes_anyway() {
        let fix = Fix::single(span(11, 14), "blue");
        let (options, scope) = (LintOptions::default(), DisableScope::default());
        let rules = RuleSet::default();
        // Pretend the parser recovered from one error in the source.
        let recovered = || {
            let mut pass = pass_with(RED, vec![fix.clone()]);
            pass.syntax_errors = 1;
            pass
        };

        let strict = run_in(&rules, &options, &scope, FixMode::Strict);
        assert_eq!(fix_with(RED, &strict, recovered()).0, RED);

        let lax = run_in(&rules, &options, &scope, FixMode::Lax);
        assert_eq!(fix_with(RED, &lax, recovered()).0, "a { color: blue; }");
    }

    #[test]
    fn a_fatal_error_blocks_fixing_in_both_modes() {
        let fix = Fix::single(span(11, 14), "blue");
        let (options, scope) = (LintOptions::default(), DisableScope::default());
        let rules = RuleSet::default();
        for mode in [FixMode::Strict, FixMode::Lax] {
            let run = run_in(&rules, &options, &scope, mode);
            let mut pass = pass_with(RED, vec![fix.clone()]);
            pass.parse_error = Some(fatal_error());
            assert_eq!(fix_with(RED, &run, pass).0, RED);
        }
    }

    // ---- lint_and_fix with a real rule ------------------------------------------------

    #[test]
    fn lint_and_fix_applies_a_rules_fix_end_to_end() {
        assert_eq!(fixed("a { margin: 0px; }", ZERO_UNIT), "a { margin: 0; }");
    }

    #[test]
    fn fixing_is_idempotent() {
        let once = fixed("a { margin: 0px; padding: 0em; }", ZERO_UNIT);
        assert_eq!(fixed(&once, ZERO_UNIT), once);
    }

    #[test]
    fn disabled_ranges_are_not_fixed() {
        let source = "/* stylelint-disable-next-line length-zero-no-unit */\na { margin: 0px; }\n";
        assert_eq!(fixed(source, ZERO_UNIT), source);
    }

    // ---- edit_info -------------------------------------------------------------------

    #[test]
    fn edit_info_never_splits_a_surrogate_pair() {
        // "x😀y" in UTF-16: x, D83D, DE00, y.
        let source = "x😀y";
        let insert = Fix::single(span(5, 5), "!");
        assert_eq!(edit_info(source, &insert), Some((1, 3, "😀!".to_owned())));

        let replace = Fix::single(span(1, 5), "😁");
        assert_eq!(edit_info(source, &replace), Some((1, 3, "😁".to_owned())));
    }

    #[test]
    fn edit_info_trims_the_unchanged_edges_of_a_replacement() {
        let source = "a { color: #ffffff; }";
        let shorten = Fix::single(span(11, 18), "#fff");
        assert_eq!(edit_info(source, &shorten), Some((15, 18, String::new())));

        // Offsets are UTF-16 units, not bytes: `é` is two bytes but one unit.
        let source = "é#ffffff";
        let shorten = Fix::single(span(2, 9), "#fff");
        assert_eq!(edit_info(source, &shorten), Some((5, 8, String::new())));
    }

    #[test]
    fn edit_info_widens_a_pure_insertion_by_one_char() {
        assert_eq!(
            edit_info("ab", &Fix::single(span(0, 0), "x")),
            Some((0, 1, "xa".to_owned()))
        );
        assert_eq!(
            edit_info("ab", &Fix::single(span(1, 1), "x")),
            Some((0, 1, "ax".to_owned()))
        );
    }

    #[test]
    fn edit_info_widens_a_pure_insertion_at_the_node_start_to_the_right() {
        let source = "a { a {} }";
        let insert = Fix::single(span(4, 4), "& ").with_node(span(4, 7));
        assert_eq!(edit_info(source, &insert), Some((4, 5, "& a".to_owned())));
    }

    #[test]
    fn edit_info_of_a_no_op_fix_is_none() {
        assert_eq!(edit_info(RED, &Fix::single(span(11, 14), "red")), None);
    }

    // ---- non_overlapping_edit_info ---------------------------------------------------

    #[test]
    fn non_overlapping_edit_info_records_ranges_and_rejects_overlaps() {
        let mut seen = Vec::new();
        let first = Fix::single(span(11, 14), "blue");
        let overlapping = Fix::single(span(12, 13), "x");
        let adjacent = Fix::single(span(14, 15), "!");

        assert_eq!(
            non_overlapping_edit_info(RED, &first, &mut seen),
            Some((11, 14, "blue".to_owned()))
        );
        assert_eq!(
            non_overlapping_edit_info(RED, &overlapping, &mut seen),
            None
        );
        assert_eq!(seen, [(11, 14)]);

        // Touching ranges do not overlap.
        assert_eq!(
            non_overlapping_edit_info(RED, &adjacent, &mut seen),
            Some((14, 15, "!".to_owned()))
        );
        assert_eq!(seen, [(11, 14), (14, 15)]);
    }

    #[test]
    fn an_insertion_slides_forward_over_equal_text() {
        // A diff cannot tell the new line from the one that follows it.
        assert_eq!(
            edit_info("a\nb", &Fix::single(span(1, 1), "\n")),
            Some((1, 2, "\n\n".to_owned()))
        );
        assert_eq!(
            edit_info("a--b", &Fix::single(span(1, 1), "-")),
            Some((2, 3, "--".to_owned()))
        );
    }

    #[test]
    fn a_deletion_slides_forward_over_equal_text() {
        assert_eq!(
            edit_info("a---b", &Fix::single(span(1, 2), "")),
            Some((3, 4, String::new()))
        );
    }

    #[test]
    fn a_fix_node_is_checked_for_overlap_but_the_narrowed_range_is_recorded() {
        // Stylelint compares the node of a fix, not the narrowed edit.
        let source = "a { color: red; top: 0; }";
        let mut seen = Vec::new();
        let first = Fix::single(span(11, 14), "blue").with_node(span(4, 15));
        let second = Fix::single(span(4, 9), "COLOR");

        assert_eq!(
            non_overlapping_edit_info(source, &first, &mut seen),
            Some((11, 14, "blue".to_owned()))
        );
        assert_eq!(seen, [(11, 14)]);

        // The node of the second fix covers the range of the first one: no edit info.
        let same_node = second.clone().with_node(span(4, 15));
        assert_eq!(
            non_overlapping_edit_info(source, &same_node, &mut seen),
            None
        );
        assert_eq!(seen, [(11, 14)]);

        // Without a node the narrowed ranges [4, 9] and [11, 14] do not overlap.
        assert_eq!(
            non_overlapping_edit_info(source, &second, &mut seen),
            Some((4, 9, "COLOR".to_owned()))
        );
    }

    #[test]
    fn fix_node_offsets_are_converted_to_utf16() {
        // The `é` is two bytes but one UTF-16 unit: the node ends at byte 14, which is unit 13.
        let source = "\u{e9} a { color: red; }";
        let mut seen = Vec::new();
        let first = Fix::single(span(14, 17), "blue");
        let second = Fix::single(span(7, 12), "COLOR").with_node(span(7, 14));

        assert_eq!(
            non_overlapping_edit_info(source, &first, &mut seen),
            Some((13, 16, "blue".to_owned()))
        );
        assert_eq!(
            non_overlapping_edit_info(source, &second, &mut seen),
            Some((6, 11, "COLOR".to_owned()))
        );
    }

    #[test]
    fn a_no_op_fix_does_not_reserve_a_range() {
        let mut seen = Vec::new();
        let no_op = Fix::single(span(11, 14), "red");
        assert_eq!(non_overlapping_edit_info(RED, &no_op, &mut seen), None);
        assert!(seen.is_empty());
    }
}
