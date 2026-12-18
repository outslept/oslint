//! Conversions between oxstyle coordinates, byte offsets and LSP UTF-16 positions.
//!
//! `oxstyle` warnings count columns in Unicode scalar values (1-based), while LSP
//! positions count UTF-16 code units (0-based). Edits and fixes use UTF-8 byte
//! offsets. Keeping the conversions in one place makes the difference explicit.

use std::path::{Path, PathBuf};

use memchr::memchr;
use oxstyle::diagnostic::LineIndex;
#[cfg(test)]
use oxstyle_report::Warning;
use tower_lsp_server::gen_lsp_types::{Position, Range, TextDocumentContentChangeEvent, Uri};

/// Converts a file URI to a local path.
pub(crate) fn uri_to_file_path(uri: &Uri) -> Option<PathBuf> {
    uri.to_file_path().ok()
}

/// Converts a local path to a file URI.
pub(crate) fn file_path_to_uri(path: &Path) -> Option<Uri> {
    Uri::from_file_path(path).ok()
}

/// Byte offset where the 0-based LSP `line` starts in `source`.
fn line_start(index: &LineIndex, source: &str, line: u32) -> usize {
    index
        .byte_offset(source, line as usize + 1, 1)
        .map_or(source.len(), |offset| offset as usize)
}

/// End of the text of the line that starts at `start`, excluding the line ending.
fn line_content_end(source: &str, start: usize) -> usize {
    let bytes = source.as_bytes();
    let end = memchr(b'\n', &bytes[start..]).map_or(bytes.len(), |offset| start + offset);
    if end > start && bytes[end - 1] == b'\r' {
        end - 1
    } else {
        end
    }
    .max(start)
}

/// LSP position of a 1-based `(line, column)` whose column counts Unicode scalars.
pub(crate) fn position_from_line_col(
    source: &str,
    index: &LineIndex,
    line: usize,
    column: usize,
) -> Position {
    let line_count = index.line_count().max(1);
    let line = line.clamp(1, line_count);
    let start = line_start(index, source, (line - 1) as u32);
    let end = line_content_end(source, start);
    let text = &source[start..end];
    let scalar_offset = column.saturating_sub(1);
    let character = if text.is_ascii() {
        scalar_offset.min(text.len())
    } else {
        let byte = text
            .char_indices()
            .nth(scalar_offset)
            .map_or(text.len(), |(offset, _)| offset);
        text[..byte].encode_utf16().count()
    };
    Position::new((line - 1) as u32, character as u32)
}

/// LSP position of a UTF-8 byte offset in `source`.
pub(crate) fn position_of_byte(source: &str, index: &LineIndex, mut offset: usize) -> Position {
    offset = offset.min(source.len());
    while offset > 0 && !source.is_char_boundary(offset) {
        offset -= 1;
    }
    let line = index.line_of(offset as u32);
    let start = line_start(index, source, (line - 1) as u32);
    let character = if source.is_ascii() {
        offset - start
    } else {
        source[start..offset].encode_utf16().count()
    };
    Position::new((line - 1) as u32, character as u32)
}

/// LSP position of a UTF-16 code unit offset in `source`.
pub(crate) fn position_from_utf16_offset(source: &str, index: &LineIndex, target: u32) -> Position {
    let mut units = 0u32;
    let mut byte = source.len();
    for (offset, ch) in source.char_indices() {
        if units >= target {
            byte = offset;
            break;
        }
        let next = units + ch.len_utf16() as u32;
        if next > target {
            byte = offset;
            break;
        }
        units = next;
    }
    position_of_byte(source, index, byte)
}

/// Converts a warning to an LSP range.
///
/// `source` is the BOM-less text the warning positions belong to. `bom_units` is
/// `1` when the LSP document text starts with a byte order mark, so first-line
/// columns move past it.
#[cfg(test)]
pub(crate) fn range_of_warning(
    source: &str,
    index: &LineIndex,
    warning: &Warning,
    bom_units: u32,
) -> Range {
    range_from_line_cols(
        source,
        index,
        warning.line.unwrap_or(1),
        warning.column.unwrap_or(1),
        warning.end_line.unwrap_or(1),
        warning.end_column.unwrap_or(1),
        bom_units,
    )
}

/// Converts 1-based warning coordinates to an LSP range, applying a BOM shift.
pub(crate) fn range_from_line_cols(
    source: &str,
    index: &LineIndex,
    line: usize,
    column: usize,
    end_line: usize,
    end_column: usize,
    bom_units: u32,
) -> Range {
    let mut start = position_from_line_col(source, index, line, column);
    let mut end = position_from_line_col(source, index, end_line, end_column);
    if bom_units != 0 {
        if start.line == 0 {
            start.character += bom_units;
        }
        if end.line == 0 {
            end.character += bom_units;
        }
    }
    if end < start {
        end = start;
    }
    Range::new(start, end)
}

/// UTF-8 byte offset of an LSP position in `source`.
pub(crate) fn byte_offset_of_position(
    source: &str,
    index: &LineIndex,
    position: Position,
) -> usize {
    let line = position.line as usize + 1;
    if line > index.line_count() {
        return source.len();
    }
    let start = line_start(index, source, position.line);
    let end = line_content_end(source, start);
    let text = &source[start..end];
    let target = position.character as usize;
    let mut units = 0usize;
    for (offset, ch) in text.char_indices() {
        if units >= target {
            return start + offset;
        }
        units += ch.len_utf16();
        if units > target {
            return start + offset;
        }
    }
    end
}

/// Applies LSP `textDocument/didChange` changes in order.
pub(crate) fn apply_content_changes(text: &mut String, changes: &[TextDocumentContentChangeEvent]) {
    for change in changes {
        match change {
            TextDocumentContentChangeEvent::TextDocumentContentChangeWholeDocument(whole) => {
                text.clear();
                text.push_str(&whole.text);
            }
            TextDocumentContentChangeEvent::TextDocumentContentChangePartial(partial) => {
                let index = LineIndex::new(text);
                let start = byte_offset_of_position(text, &index, partial.range.start);
                let end = byte_offset_of_position(text, &index, partial.range.end);
                let (start, end) = if start <= end {
                    (start, end)
                } else {
                    (end, start)
                };
                text.replace_range(start..end, &partial.text);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxstyle::diagnostic::LineIndex;
    use tower_lsp_server::gen_lsp_types::{
        Position, Range, TextDocumentContentChangePartial, TextDocumentContentChangeWholeDocument,
    };

    #[allow(deprecated)]
    fn partial(range: Range, text: &str) -> TextDocumentContentChangeEvent {
        TextDocumentContentChangeEvent::TextDocumentContentChangePartial(
            TextDocumentContentChangePartial {
                range,
                range_length: None,
                text: text.to_owned(),
            },
        )
    }

    #[test]
    fn warning_columns_are_converted_from_scalars_to_utf16() {
        let source = "a { content: \"😀\" }";
        let index = LineIndex::new(source);
        let column = source.chars().position(|c| c == '😀').unwrap() + 1;
        assert_eq!(
            position_from_line_col(source, &index, 1, column),
            Position::new(
                0,
                source[..source.find('😀').unwrap()].encode_utf16().count() as u32
            )
        );
        let bmp = "色";
        let line = format!("a {{ content: \"{bmp}\" }}");
        let index = LineIndex::new(&line);
        let col = line.chars().position(|c| c.to_string() == bmp).unwrap() + 1;
        assert_eq!(
            position_from_line_col(&line, &index, 1, col).character,
            col as u32 - 1
        );
    }

    #[test]
    fn byte_offsets_round_trip_through_lsp_positions() {
        for source in [
            "a\nb",
            "a { color: \"😀\"; }\n.next {}\n",
            "a\r\nb\r\n",
            "色a\n",
        ] {
            let index = LineIndex::new(source);
            for (offset, _) in source
                .char_indices()
                .filter(|(offset, ch)| !matches!(ch, '\r' | '\n') || *offset == 0)
                .chain(std::iter::once((source.len(), '\0')))
            {
                let position = position_of_byte(source, &index, offset);
                assert_eq!(
                    byte_offset_of_position(source, &index, position),
                    offset,
                    "{source:?} at {offset}"
                );
            }
        }
    }

    #[test]
    fn apply_content_changes_handles_whole_and_partial_edits() {
        let mut text = "a { color: red; }\n".to_owned();
        apply_content_changes(
            &mut text,
            &[partial(
                Range::new(Position::new(0, 4), Position::new(0, 14)),
                "color: blue",
            )],
        );
        assert_eq!(text, "a { color: blue; }\n");

        apply_content_changes(
            &mut text,
            &[
                TextDocumentContentChangeEvent::TextDocumentContentChangeWholeDocument(
                    TextDocumentContentChangeWholeDocument {
                        text: "x {}".into(),
                    },
                ),
            ],
        );
        assert_eq!(text, "x {}");

        let mut unicode = "😀a".to_owned();
        apply_content_changes(
            &mut unicode,
            &[partial(
                Range::new(Position::new(0, 2), Position::new(0, 3)),
                "b",
            )],
        );
        assert_eq!(unicode, "😀b");
    }

    #[test]
    fn bom_shifts_first_line_warning_ranges_only() {
        let source = "a {}\nb {}";
        let index = LineIndex::new(source);
        let warning = Warning {
            line: Some(1),
            column: Some(1),
            end_line: Some(2),
            end_column: Some(2),
            rule: Some("block-no-empty".into()),
            ..Warning::default()
        };
        let range = range_of_warning(source, &index, &warning, 1);
        assert_eq!(range.start, Position::new(0, 1));
        assert_eq!(range.end, Position::new(1, 1));
    }

    #[test]
    fn utf16_offsets_become_byte_positions() {
        let source = "😀a\nb";
        let index = LineIndex::new(source);
        assert_eq!(
            position_from_utf16_offset(source, &index, 2),
            Position::new(0, 2)
        );
        assert_eq!(
            position_from_utf16_offset(source, &index, 4),
            Position::new(1, 0)
        );
    }
    #[test]
    fn positions_clamp_out_of_range_lines_columns_and_utf16_offsets() {
        let source = "a\r\nb\n";
        let index = LineIndex::new(source);
        assert_eq!(
            position_from_line_col(source, &index, 99, 99),
            position_from_line_col(source, &index, index.line_count(), 99),
        );
        assert_eq!(
            position_from_line_col("a\nb", &LineIndex::new("a\nb"), 1, 99),
            Position::new(0, 1)
        );
        let index = LineIndex::new("a\nb");
        assert_eq!(
            byte_offset_of_position("a\nb", &index, Position::new(99, 0)),
            3
        );
        assert_eq!(
            byte_offset_of_position("a\nb", &index, Position::new(1, 99)),
            3
        );
        let emoji = LineIndex::new("\u{1F600}a");
        assert_eq!(
            byte_offset_of_position("\u{1F600}a", &emoji, Position::new(0, 1)),
            0,
            "a position inside a surrogate pair clamps to the character start"
        );
        assert_eq!(
            position_from_utf16_offset("\u{1F600}a", &LineIndex::new("\u{1F600}a"), 1),
            Position::new(0, 0)
        );
        assert_eq!(
            position_from_utf16_offset("\u{1F600}a", &LineIndex::new("\u{1F600}a"), 99),
            Position::new(0, 3)
        );
        assert_eq!(
            position_of_byte("\u{1F600}a", &LineIndex::new("\u{1F600}a"), 99),
            Position::new(0, 3)
        );
    }

    #[test]
    fn apply_content_changes_swaps_a_reversed_range() {
        let mut text = "abc".to_owned();
        apply_content_changes(
            &mut text,
            &[partial(
                Range::new(Position::new(0, 3), Position::new(0, 0)),
                "x",
            )],
        );
        assert_eq!(text, "x");
    }

    #[test]
    fn range_of_warning_keeps_a_missing_end_at_the_start() {
        let source = "a {}";
        let index = LineIndex::new(source);
        let warning = Warning {
            line: Some(1),
            column: Some(2),
            ..Warning::default()
        };
        let range = range_of_warning(source, &index, &warning, 1);
        assert_eq!(range.start, Position::new(0, 2));
        assert_eq!(range.end, range.start);
    }
}
