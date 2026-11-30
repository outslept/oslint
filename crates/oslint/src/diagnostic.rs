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

/// Stylelint v16+ `EditInfo` attached to a warning when `computeEditInfo` is enabled.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EditInfo {
    /// Half-open UTF-16 code unit range `[start, end]`.
    pub range: [u32; 2],
    /// Replacement text for the range.
    pub text: String,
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
}

impl Fix {
    /// Creates an empty no-op fix.
    #[inline]
    #[must_use]
    pub const fn empty() -> Self {
        Self { edits: Vec::new() }
    }

    /// Creates a fix with a single replacement edit.
    #[inline]
    #[must_use]
    pub fn single(span: Span, replacement: impl Into<String>) -> Self {
        Self {
            edits: vec![Edit::new(span, replacement)],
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
        Self { edits }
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
