use memchr::memchr_iter;
use oxc_css_parser::Span;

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

    #[inline]
    pub fn line_col(&self, source: &str, byte_offset: u32) -> (usize, usize) {
        let offset_usize = (byte_offset as usize).min(source.len());
        let clamped_offset = offset_usize as u32;
        let line_idx = self
            .line_starts
            .partition_point(|&start| start <= clamped_offset)
            .saturating_sub(1);
        let line_start = self.line_starts[line_idx] as usize;
        let line_number = line_idx + 1;
        let col_number = if self.is_ascii {
            offset_usize.saturating_sub(line_start) + 1
        } else {
            source
                .get(line_start..offset_usize)
                .map_or(0, |s| s.chars().count())
                + 1
        };
        (line_number, col_number)
    }

    /// Converts a byte [`Span`] into 1-based `(line, column, end_line, end_column)`
    /// matching Stylelint warning coordinates.
    #[inline]
    pub fn span_line_col(&self, source: &str, span: Span) -> (usize, usize, usize, usize) {
        let (line, column) = self.line_col(source, span.start);
        let end_offset = if span.end > span.start {
            span.end
        } else {
            span.start + 1
        };
        let (end_line, end_column) = if end_offset as usize == source.len() + 1 {
            let (line, column) = self.line_col(source, source.len() as u32);
            (line, column + 1)
        } else {
            self.line_col(source, end_offset)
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
mod tests {
    use super::LineIndex;
    use oxc_css_parser::Span;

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
        }
        assert_eq!(LineIndex::new("").line_col("", 0), (1, 1));
        assert_eq!(
            index.span_line_col(source, Span { start: 6, end: 6 }),
            (4, 1, 4, 2)
        );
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
}
