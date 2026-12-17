//! Items not yet assigned to a module (temporary, to be emptied).

#[cfg(test)]
use crate::utils::text::{skip_comment, skip_quoted};

#[inline]
#[cfg(test)]
pub(super) fn skip_comment_or_string(bytes: &[u8], i: usize, end: usize) -> Option<usize> {
    let slice = &bytes[..end];
    match slice[i] {
        b'/' if slice.get(i + 1) == Some(&b'*') => Some(skip_comment(slice, i)),
        b'"' | b'\'' => Some(skip_quoted(slice, i)),
        _ => None,
    }
}

pub(super) const fn is_ident_start_byte(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_' || b >= 0x80
}

pub(super) const fn is_ident_char_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b >= 0x80
}
