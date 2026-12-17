//! Diagnostics, fixes, severities and configuration issues.
//!
//! Configuration validation produces [`Issue`]s without I/O; lint rules produce
//! [`Diagnostic`]s that the engine turns into [`StylelintWarning`]s.

use std::fmt;

use memchr::memchr_iter;
use oxc_css_parser::Span;
use serde::{Deserialize, Serialize};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    #[default]
    Error,
    Warning,
}

impl Severity {
    #[inline]
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warning => "warning",
        }
    }
}

/// `EditInfo` attached to a warning when `computeEditInfo` is enabled.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EditInfo {
    /// Half-open UTF-16 code unit range `[start, end]`.
    pub range: [u32; 2],
    /// Replacement text for the range.
    pub text: String,
}

/// Kind of a fix. `--fix` applies only `Safe` fixes; `Suggestion` fixes are
/// visible only through edit info.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum FixKind {
    #[default]
    Safe,
    Suggestion,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edit {
    pub span: Span,
    pub replacement: String,
}

impl Edit {
    /// Creates a new replacement edit covering `span`.
    #[inline]
    #[must_use]
    pub fn new(span: Span, replacement: impl Into<String>) -> Self {
        Self {
            span,
            replacement: replacement.into(),
        }
    }

    /// Creates a deletion edit covering `span`.
    #[inline]
    #[must_use]
    pub fn delete(span: Span) -> Self {
        Self {
            span,
            replacement: String::new(),
        }
    }

    /// Returns `true` if this edit is a zero-length insertion (`span.start == span.end`).
    #[inline]
    #[must_use]
    pub const fn is_insertion(&self) -> bool {
        self.span.start == self.span.end
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Fix {
    pub edits: Vec<Edit>,
    pub kind: FixKind,
    /// The range the fix is about when it is wider than its edits (Stylelint's `fix.node`).
    /// It only decides whether edit info is skipped because of an overlap with an earlier
    /// fix; it does not change what is applied.
    pub node: Option<Span>,
}

impl Fix {
    /// Creates an empty no-op fix.
    #[inline]
    #[must_use]
    pub const fn empty() -> Self {
        Self {
            edits: Vec::new(),
            kind: FixKind::Safe,
            node: None,
        }
    }

    /// Creates a fix with a single replacement edit.
    #[inline]
    #[must_use]
    pub fn single(span: Span, replacement: impl Into<String>) -> Self {
        Self {
            edits: vec![Edit::new(span, replacement)],
            kind: FixKind::Safe,
            node: None,
        }
    }

    /// Creates a fix that deletes `span`.
    #[inline]
    #[must_use]
    pub fn delete(span: Span) -> Self {
        Self::single(span, String::new())
    }

    /// Creates a fix that inserts `text` immediately before `span`.
    #[inline]
    #[must_use]
    pub fn insert_before(span: Span, text: impl Into<String>) -> Self {
        Self::single(
            Span {
                start: span.start,
                end: span.start,
            },
            text,
        )
    }

    /// Creates a fix that inserts `text` immediately after `span`.
    #[inline]
    #[must_use]
    pub fn insert_after(span: Span, text: impl Into<String>) -> Self {
        Self::single(
            Span {
                start: span.end,
                end: span.end,
            },
            text,
        )
    }

    /// Creates a composite fix from multiple edits.
    #[inline]
    #[must_use]
    pub fn from_edits(edits: Vec<Edit>) -> Self {
        Self {
            edits,
            kind: FixKind::Safe,
            node: None,
        }
    }

    /// Marks the fix as a suggestion: `--fix` does not apply it.
    #[inline]
    #[must_use]
    pub fn suggestion(mut self) -> Self {
        self.kind = FixKind::Suggestion;
        self
    }

    /// Names the range the fix is about, as Stylelint's `fix.node` does. Edit info is skipped
    /// when this range overlaps the range of an earlier fix.
    #[inline]
    #[must_use]
    pub fn with_node(mut self, node: Span) -> Self {
        self.node = Some(node);
        self
    }

    /// Returns `true` if the fix contains no edits.
    #[inline]
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.edits.is_empty()
    }

    /// Merges all edits of this fix into a single contiguous [`Edit`] over `source`.
    ///
    /// Modeled after `CompositeFix::normalize_to_single_edit` in `oxc_linter`:
    /// ensures multi-part fixes emitted by a single rule diagnostic are applied
    /// atomically and never interleave with edits from other rules.
    ///
    /// Returns `None` if the fix is empty, any edit has out-of-bounds/invalid UTF-8
    /// boundaries, or edits within the same fix overlap one another.
    #[must_use]
    pub fn normalize_to_single_edit(&self, source: &str) -> Option<Edit> {
        match self.edits.as_slice() {
            [] => None,
            [only] => {
                if !is_valid_span(source, only.span) {
                    return None;
                }
                Some(only.clone())
            }
            many => {
                let mut sorted: Vec<&Edit> = many.iter().collect();
                sorted.sort_by_key(|e| (e.span.start, e.span.end));

                let mut prev_end = 0u32;
                let mut has_prev = false;
                for edit in &sorted {
                    if !is_valid_span(source, edit.span) {
                        return None;
                    }
                    if has_prev && edit.span.start < prev_end {
                        return None;
                    }
                    prev_end = edit.span.end;
                    has_prev = true;
                }

                let min_start = sorted.first()?.span.start;
                let max_end = sorted.last()?.span.end;
                let mut replacement =
                    String::with_capacity((max_end.saturating_sub(min_start)) as usize + 16);
                let mut cursor = min_start as usize;
                for edit in sorted {
                    let start = edit.span.start as usize;
                    let end = edit.span.end as usize;
                    replacement.push_str(&source[cursor..start]);
                    replacement.push_str(&edit.replacement);
                    cursor = end;
                }
                Some(Edit {
                    span: Span {
                        start: min_start,
                        end: max_end,
                    },
                    replacement,
                })
            }
        }
    }
}

#[inline]
fn is_valid_span(source: &str, span: Span) -> bool {
    let start = span.start as usize;
    let end = span.end as usize;
    start <= end
        && end <= source.len()
        && source.is_char_boundary(start)
        && source.is_char_boundary(end)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub rule: &'static str,
    pub severity: Severity,
    pub span: Span,
    pub message: String,
    pub fix: Option<Fix>,
    /// Explicit 1-based coordinates for the rare Stylelint warnings whose end
    /// column lies past the end of the line (indented Sass blocks).
    pub(crate) position: Option<(usize, usize, usize, usize)>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StylelintWarning {
    pub line: usize,
    pub column: usize,
    #[serde(rename = "endLine")]
    pub end_line: usize,
    #[serde(rename = "endColumn")]
    pub end_column: usize,
    pub rule: &'static str,
    pub severity: &'static str,
    pub text: String,
    #[serde(skip)]
    pub fix: Option<Fix>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StylelintResult<'a> {
    pub source: &'a str,
    pub errored: bool,
    pub warnings: Vec<StylelintWarning>,
}

/// Severity of a configuration [`Issue`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Error,
    Warning,
}

/// A problem found while loading or validating configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Issue {
    pub level: Level,
    /// Location in the config, e.g. `rules.color-hex-length` or `overrides[0].files`.
    /// Empty when the problem concerns the whole file.
    pub path: String,
    pub message: String,
}

impl Issue {
    pub fn error(path: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            level: Level::Error,
            path: path.into(),
            message: message.into(),
        }
    }

    pub fn warning(path: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            level: Level::Warning,
            path: path.into(),
            message: message.into(),
        }
    }

    pub fn is_error(&self) -> bool {
        self.level == Level::Error
    }

    /// Prepends `prefix` to the path (`rules.x` becomes `overrides[0].rules.x`).
    pub(crate) fn within(mut self, prefix: &str) -> Self {
        self.path = if self.path.is_empty() {
            prefix.to_owned()
        } else {
            format!("{prefix}.{}", self.path)
        };
        self
    }
}

impl fmt::Display for Issue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.path.is_empty() {
            f.write_str(&self.message)
        } else {
            write!(f, "{}: {}", self.path, self.message)
        }
    }
}

/// Line start offsets of one source text. Columns count Unicode scalar values.
pub struct LineIndex {
    line_starts: Vec<u32>,
    is_ascii: bool,
}

impl LineIndex {
    pub fn new(source: &str) -> Self {
        let bytes = source.as_bytes();
        let is_ascii = source.is_ascii();
        let mut line_starts = Vec::with_capacity(bytes.len() / 32 + 1);
        line_starts.push(0);
        for pos in memchr_iter(b'\n', bytes) {
            line_starts.push((pos + 1) as u32);
        }
        Self {
            line_starts,
            is_ascii,
        }
    }

    #[inline]
    pub fn line_count(&self) -> usize {
        self.line_starts.len()
    }

    /// 1-based line of `byte_offset`; offsets past the end map to the last line.
    ///
    /// Cheaper than [`LineIndex::line_col`]: no column, no character counting.
    #[inline]
    pub fn line_of(&self, byte_offset: u32) -> usize {
        // `line_starts[0] == 0`, so the partition point is always at least 1.
        self.line_starts
            .partition_point(|&start| start <= byte_offset)
    }

    /// 1-based `(line, column)`. An offset inside a character maps to that character.
    #[inline]
    pub fn line_col(&self, source: &str, byte_offset: u32) -> (usize, usize) {
        let offset = (byte_offset as usize).min(source.len());
        let line = self.line_of(offset as u32);
        let line_start = self.line_starts[line - 1] as usize;
        let chars_before = if self.is_ascii {
            offset - line_start
        } else {
            let mut end = offset;
            // `line_start` follows a `\n` (or is 0), so this loop stops at or after it.
            while !source.is_char_boundary(end) {
                end -= 1;
            }
            source[line_start..end].chars().count()
        };
        (line, chars_before + 1)
    }

    /// Converts a byte [`Span`] into 1-based `(line, column, end_line, end_column)`
    /// matching Stylelint warning coordinates.
    ///
    /// A zero-width span is widened to the character that starts at its offset
    /// (or by one column at the end of the file).
    #[inline]
    pub fn span_line_col(&self, source: &str, span: Span) -> (usize, usize, usize, usize) {
        let (line, column) = self.line_col(source, span.start);
        let end = if span.end > span.start {
            span.end as usize
        } else {
            let start = span.start as usize;
            let width = source
                .get(start..)
                .and_then(|rest| rest.chars().next())
                .map_or(1, char::len_utf8);
            start + width
        };
        let (end_line, end_column) = if end == source.len() + 1 {
            let (line, column) = self.line_col(source, source.len() as u32);
            (line, column + 1)
        } else {
            self.line_col(source, end as u32)
        };
        (line, column, end_line, end_column)
    }

    /// Converts 1-based `(line, column)` (where `column` counts Unicode scalar values)
    /// back into a UTF-8 byte offset, or `None` if `line` is out of bounds.
    pub fn byte_offset(&self, source: &str, line: usize, column: usize) -> Option<u32> {
        let line_idx = line.checked_sub(1)?;
        let line_start = *self.line_starts.get(line_idx)? as usize;
        let line_end = self
            .line_starts
            .get(line_idx + 1)
            .map_or(source.len(), |&next| next as usize);
        let col_offset = column.saturating_sub(1);
        if self.is_ascii {
            Some((line_start + col_offset).min(line_end) as u32)
        } else {
            let slice = source.get(line_start..line_end)?;
            let rel_byte = slice
                .char_indices()
                .nth(col_offset)
                .map_or(slice.len(), |(idx, _)| idx);
            Some((line_start + rel_byte) as u32)
        }
    }
}

#[cfg(test)]
mod issue_tests {
    use super::*;

    #[test]
    fn display_and_prefix() {
        let issue = Issue::error("rules.a", "bad");
        assert_eq!(issue.to_string(), "rules.a: bad");
        assert_eq!(issue.within("overrides[1]").path, "overrides[1].rules.a");
        assert_eq!(Issue::warning("", "w").to_string(), "w");
        assert_eq!(Issue::warning("", "w").within("x").path, "x");
    }
}

#[cfg(test)]
mod line_index_tests {
    use super::LineIndex;
    use oxc_css_parser::Span;

    const SAMPLES: &[&str] = &[
        "",
        "a",
        "a\n",
        "\n\n",
        "a\r\n\nb\n",
        "line one\nline two",
        "é😀x\r\nz\n界",
        "\u{feff}a {}",
    ];

    /// Reference implementation: walks the text one character at a time.
    fn naive_line_col(source: &str, offset: usize) -> (usize, usize) {
        let (mut line, mut column) = (1, 1);
        for (index, ch) in source.char_indices() {
            // Stop at the character that contains `offset`.
            if index + ch.len_utf8() > offset {
                break;
            }
            if ch == '\n' {
                line += 1;
                column = 1;
            } else {
                column += 1;
            }
        }
        (line, column)
    }

    fn span(start: u32, end: u32) -> Span {
        Span { start, end }
    }

    #[test]
    fn handles_mixed_line_endings_and_clamps_past_eof() {
        let source = "a\r\n\nb\n";
        let index = LineIndex::new(source);
        assert_eq!(index.line_count(), 4);
        for (offset, expected) in [
            (0, (1, 1)),
            (3, (2, 1)),
            (4, (3, 1)),
            (5, (3, 2)),
            (6, (4, 1)),
            (u32::MAX, (4, 1)),
        ] {
            assert_eq!(index.line_col(source, offset), expected, "offset {offset}");
            assert_eq!(index.line_of(offset), expected.0, "offset {offset}");
        }
        assert_eq!(LineIndex::new("").line_col("", 0), (1, 1));
        assert_eq!(index.span_line_col(source, span(6, 6)), (4, 1, 4, 2));
    }

    #[test]
    fn counts_unicode_scalars_instead_of_utf8_bytes() {
        let source = "é😀x\r\n界z";
        let index = LineIndex::new(source);
        for (offset, (line, col)) in [
            (0, (1, 1)),
            (2, (1, 2)),
            (6, (1, 3)),
            (9, (2, 1)),
            (12, (2, 2)),
            (13, (2, 3)),
        ] {
            assert_eq!(
                index.line_col(source, offset),
                (line, col),
                "offset {offset}"
            );
            assert_eq!(
                index.byte_offset(source, line, col),
                Some(offset),
                "line {line}, col {col}"
            );
        }
        assert_eq!(index.byte_offset(source, 0, 1), None);
        assert_eq!(index.byte_offset(source, 3, 1), None);
    }

    #[test]
    fn offsets_inside_a_character_map_to_that_character() {
        let source = "éa";
        let index = LineIndex::new(source);
        // Byte 1 is the second byte of `é`.
        assert_eq!(index.line_col(source, 1), (1, 1));
        // A zero-width span widens to the whole character, not to a half of it.
        assert_eq!(index.span_line_col(source, span(0, 0)), (1, 1, 1, 2));
    }

    #[test]
    fn line_col_agrees_with_a_character_walk_at_every_offset() {
        for source in SAMPLES {
            let index = LineIndex::new(source);
            // Two offsets past the end check the clamping as well.
            for offset in 0..=source.len() + 2 {
                let expected = naive_line_col(source, offset.min(source.len()));
                assert_eq!(
                    index.line_col(source, offset as u32),
                    expected,
                    "{source:?} at {offset}"
                );
                assert_eq!(index.line_of(offset as u32), expected.0);
            }
        }
    }

    #[test]
    fn byte_offset_inverts_line_col_on_char_boundaries() {
        for source in SAMPLES {
            let index = LineIndex::new(source);
            for offset in (0..=source.len()).filter(|&o| source.is_char_boundary(o)) {
                let (line, column) = index.line_col(source, offset as u32);
                assert_eq!(
                    index.byte_offset(source, line, column),
                    Some(offset as u32),
                    "{source:?} at {offset}"
                );
            }
        }
    }

    #[test]
    fn byte_offset_clamps_a_column_past_the_end_of_the_line() {
        for source in ["ab\ncd", "é\ncd"] {
            let index = LineIndex::new(source);
            let line_two_start = source.find('\n').unwrap() as u32 + 1;
            assert_eq!(index.byte_offset(source, 1, 99), Some(line_two_start));
            assert_eq!(index.byte_offset(source, 2, 99), Some(source.len() as u32));
        }
    }

    #[test]
    fn a_line_start_belongs_to_the_new_line() {
        let index = LineIndex::new("ab\ncd\n");
        assert_eq!(index.line_of(2), 1, "the `\\n` itself is on line 1");
        assert_eq!(index.line_of(3), 2);
        assert_eq!(index.line_of(6), 3, "the empty last line");
    }

    #[test]
    fn spans_across_lines_report_both_ends() {
        let source = "ab\ncd";
        let index = LineIndex::new(source);
        assert_eq!(index.span_line_col(source, span(1, 4)), (1, 2, 2, 2));
        // A span that ends exactly at the end of the file.
        assert_eq!(index.span_line_col(source, span(3, 5)), (2, 1, 2, 3));
    }

    #[test]
    fn a_zero_width_span_is_widened_to_the_character_at_its_offset() {
        let source = "a😀b";
        let index = LineIndex::new(source);
        // Offset 1 is the start of the emoji: one column wide, not four.
        assert_eq!(index.span_line_col(source, span(1, 1)), (1, 2, 1, 3));
        // At the end of the file there is no character: widened by one column.
        assert_eq!(index.span_line_col(source, span(6, 6)), (1, 4, 1, 5));
    }

    #[test]
    fn a_zero_width_span_at_a_line_end_ends_on_the_next_line() {
        // The widened end covers the `\n`, so it lands at the start of line 2.
        // Pinned so that a change of this convention is deliberate.
        let source = "a\nb";
        let index = LineIndex::new(source);
        assert_eq!(index.span_line_col(source, span(1, 1)), (1, 2, 2, 1));
    }
}
