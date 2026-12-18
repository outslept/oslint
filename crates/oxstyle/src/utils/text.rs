//! String manipulation for CSS fragments, including comment removal, vendor prefix
//! extraction, and normalization. Offsets are zero-based UTF-8 byte offsets;
//! range ends are exclusive.

use std::borrow::Cow;

use memchr::memchr;
#[cfg(test)]
use memchr::memchr3;
use regex::{Regex, RegexBuilder};

const FONT_SIZE_KEYWORDS: &[&str] = &[
    "xx-small",
    "x-small",
    "small",
    "medium",
    "large",
    "x-large",
    "xx-large",
    "xxx-large",
    "larger",
    "smaller",
];

const FONT_SIZE_UNITS: &[&str] = &[
    "px", "em", "rem", "%", "pt", "pc", "in", "cm", "mm", "vh", "vw", "ch", "ex",
];

/// The keyword of an `!important` annotation, without the `!`.
const IMPORTANT: &str = "important";

/// Length of the shortest complete block comment, `/**/`.
const MIN_COMMENT_LEN: usize = "/**/".len();

/// Length of the shortest vendor prefix, such as `-o-`.
const MIN_VENDOR_PREFIX_LEN: usize = "-o-".len();

/// Numbers closer than this to a whole number print without decimals.
const FLOAT_EPSILON: f64 = 1e-9;

/// Most decimal places [`format_clean_float`] prints.
const MAX_DECIMALS: usize = 4;

/// Compiles a `/pattern/flags` regex literal into a [`Regex`].
///
/// Returns `None` if `raw` is not wrapped in `/.../` with valid JavaScript
/// regular expression flags or if the pattern fails to compile.
#[must_use]
pub fn parse_regex_literal(raw: &str) -> Option<Regex> {
    let rest = raw.strip_prefix('/')?;
    let rel_last_slash = rest.rfind('/')?;
    let pattern = &rest[..rel_last_slash];
    let flags = &rest[rel_last_slash + 1..];
    if !flags
        .bytes()
        .all(|b| matches!(b, b'd' | b'g' | b'i' | b'm' | b's' | b'u' | b'v' | b'y'))
    {
        return None;
    }
    let mut builder = RegexBuilder::new(pattern);
    builder.case_insensitive(flags.contains('i'));
    builder.multi_line(flags.contains('m'));
    builder.dot_matches_new_line(flags.contains('s'));
    builder.build().ok()
}

/// Compiles either a `/pattern/flags` regex literal or a plain regex string into a [`Regex`].
#[must_use]
pub fn compile_pattern(raw: &str) -> Option<Regex> {
    parse_regex_literal(raw).or_else(|| Regex::new(raw).ok())
}

/// Strips a vendor prefix (e.g. `-webkit-`, `-moz-`) from an identifier.
///
/// Same as [`unprefixed`].
#[inline]
#[must_use]
pub fn strip_vendor_prefix(name: &str) -> &str {
    unprefixed(name)
}

/// Returns `true` if `name` starts with a CSS vendor prefix.
///
/// Custom properties (`--foo`) are NOT considered vendor-prefixed.
#[inline]
#[must_use]
#[cfg(test)]
pub fn has_vendor_prefix(name: &str) -> bool {
    vendor_prefix(name).is_some()
}

/// Extracts the vendor prefix from `name`, if any.
///
/// Same as [`vendor_prefix`].
#[inline]
#[must_use]
#[cfg(test)]
pub fn extract_vendor_prefix(name: &str) -> Option<&str> {
    vendor_prefix(name)
}

/// Returns the part of `value` before a trailing `!important`, or `None` if
/// the value does not end with it. Whitespace around `!` is allowed.
fn before_important(value: &str) -> Option<&str> {
    let trimmed = value.trim_end();
    let cut = trimmed.len().checked_sub(IMPORTANT.len())?;
    // Compare bytes first: when the tail is ASCII `important`, `cut` is
    // necessarily a character boundary, so the slice below cannot panic.
    if !trimmed.as_bytes()[cut..].eq_ignore_ascii_case(IMPORTANT.as_bytes()) {
        return None;
    }
    trimmed[..cut]
        .trim_end()
        .strip_suffix('!')
        .map(str::trim_end)
}

/// Strips a trailing `!important` (including optional whitespace around `!`) from a declaration value.
#[must_use]
pub fn strip_important(value: &str) -> &str {
    before_important(value).unwrap_or_else(|| value.trim_end())
}

/// Returns `true` if a declaration value ends with `!important` (ignoring case and whitespace).
#[must_use]
#[cfg(test)]
pub fn has_important(value: &str) -> bool {
    before_important(value).is_some()
}

/// Start of the block comment that ends exactly at the end of `s`, if any.
///
/// Scans forward because comments do not nest: in `/* a /* b */` the comment
/// starts at the first `/*`.
fn trailing_comment_start(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut i = 0;
    while i + 1 < bytes.len() {
        if bytes[i] == b'/' && bytes[i + 1] == b'*' {
            let end = skip_comment(bytes, i);
            // A complete comment is at least `/**/`; this rejects `/*/`, whose
            // `*` cannot open and close.
            if end == bytes.len() && end >= i + MIN_COMMENT_LEN && bytes.ends_with(b"*/") {
                return Some(i);
            }
            i = end;
        } else {
            i += 1;
        }
    }
    None
}

/// Trims leading and trailing CSS block comments (`/* ... */`) and whitespace from `s`.
#[must_use]
pub fn trim_comments(mut s: &str) -> &str {
    loop {
        s = s.trim_start();
        match s.strip_prefix("/*").and_then(|rest| rest.split_once("*/")) {
            Some((_, after)) => s = after,
            None => break,
        }
    }
    loop {
        s = s.trim_end();
        match trailing_comment_start(s) {
            Some(start) => s = &s[..start],
            None => break,
        }
    }
    s
}

/// Replaces block comments, and optionally quoted strings, with ASCII spaces.
///
/// Byte offsets, `\n` and `\r` are preserved. Strings are always skipped
/// as units so comment-like sequences inside them stay untouched unless
/// `blank_strings` is set.
#[cfg(test)]
fn blank_out(raw: &str, blank_strings: bool) -> String {
    let bytes = raw.as_bytes();
    let has_candidate = if blank_strings {
        memchr3(b'/', b'"', b'\'', bytes)
    } else {
        memchr(b'/', bytes)
    }
    .is_some();
    if !has_candidate {
        return raw.to_owned();
    }
    let mut out = bytes.to_vec();
    let mut i = 0;
    while i < out.len() {
        let end = match out[i] {
            b'"' | b'\'' => {
                let end = skip_quoted(&out, i);
                if !blank_strings {
                    i = end;
                    continue;
                }
                end
            }
            b'/' if out.get(i + 1) == Some(&b'*') => skip_comment(&out, i),
            _ => {
                i += 1;
                continue;
            }
        };
        for b in &mut out[i..end] {
            if *b != b'\n' && *b != b'\r' {
                *b = b' ';
            }
        }
        i = end;
    }
    // Only whole comments or strings were overwritten, and their delimiters are
    // ASCII, so the result is valid UTF-8; the fallback is unreachable.
    String::from_utf8(out).unwrap_or_else(|_| raw.to_owned())
}

/// Replaces all CSS block comments (`/* ... */`) and quoted strings with spaces of the same
/// byte length, preserving byte offsets, `\n` and `\r`.
#[must_use]
#[cfg(test)]
pub fn replace_comments_and_strings_with_spaces(s: &str) -> String {
    blank_out(s, true)
}

/// Replaces block comments (`/* ... */`) with ASCII spaces while preserving exact byte offsets,
/// `\n` and `\r`.
///
/// Strings (`'...'` and `"..."`) are respected so comment-like sequences inside string literals
/// remain untouched.
#[must_use]
#[cfg(test)]
pub fn strip_comments_preserving_offsets(raw: &str) -> String {
    blank_out(raw, false)
}

/// Advances past a quoted string starting at `open` (`"` or `'`), respecting backslash escapes.
///
/// Returns the byte index immediately after the closing quote (or `bytes.len()` if unclosed).
/// The result is always greater than `open`.
///
/// # Panics
///
/// Panics if `open` is not a valid index into `bytes`.
#[inline]
#[must_use]
pub(crate) fn skip_quoted(bytes: &[u8], open: usize) -> usize {
    let quote = bytes[open];
    let mut i = open + 1;
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            i = (i + 2).min(bytes.len());
            continue;
        }
        if bytes[i] == quote {
            return i + 1;
        }
        i += 1;
    }
    bytes.len()
}

/// Advances past a CSS block comment starting at `open` (`/*`).
///
/// Returns the byte index immediately after the closing `*/` (or `bytes.len()` if unclosed).
#[inline]
#[must_use]
pub(crate) fn skip_comment(bytes: &[u8], open: usize) -> usize {
    let mut i = open + 2;
    while i < bytes.len() {
        if bytes[i] == b'*' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            return i + 2;
        }
        i += 1;
    }
    bytes.len()
}

/// Removes block comments (`/* ... */`) from a CSS snippet while respecting string literals.
#[must_use]
pub fn strip_comments(raw: &str) -> String {
    let bytes = raw.as_bytes();
    if memchr(b'/', bytes).is_none() {
        return raw.to_owned();
    }
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\'' | b'"' => {
                let end = skip_quoted(bytes, i);
                out.extend_from_slice(&bytes[i..end]);
                i = end;
            }
            b'/' if bytes.get(i + 1) == Some(&b'*') => {
                i = skip_comment(bytes, i);
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| raw.to_owned())
}

/// Returns `true` if `s` contains at least one empty line: a line made only of
/// spaces, tabs and carriage returns, terminated by `\n` and preceded by another `\n`.
#[must_use]
pub fn has_empty_line(s: &str) -> bool {
    let bytes = s.as_bytes();
    let Some(first) = memchr(b'\n', bytes) else {
        return false;
    };
    let mut line_start = first + 1;
    loop {
        let blank_len = bytes[line_start..]
            .iter()
            .take_while(|&&b| matches!(b, b' ' | b'\t' | b'\r'))
            .count();
        let blank_end = line_start + blank_len;
        if bytes.get(blank_end) == Some(&b'\n') {
            return true;
        }
        match memchr(b'\n', &bytes[blank_end..]) {
            Some(rel) => line_start = blank_end + rel + 1,
            None => return false,
        }
    }
}

/// Returns `true` if `s` is on a single line (contains no `\n` or `\r`).
#[must_use]
pub fn is_single_line(s: &str) -> bool {
    !s.bytes().any(|b| b == b'\n' || b == b'\r')
}

/// Computes the 1-based `(line, column)` for a byte offset in `source`.
///
/// Offsets past the end are clamped, and offsets inside a multi-byte character
/// are moved back to the start of that character.
#[must_use]
#[cfg(test)]
pub fn line_col(source: &str, byte_offset: usize) -> (usize, usize) {
    let mut offset = byte_offset.min(source.len());
    while !source.is_char_boundary(offset) {
        offset -= 1;
    }
    let prefix = &source[..offset];
    let line = prefix.bytes().filter(|&b| b == b'\n').count() + 1;
    let last_nl = prefix.rfind('\n').map_or(0, |pos| pos + 1);
    let col = prefix[last_nl..].chars().count() + 1;
    (line, col)
}

/// Returns `true` if `s` is an unsigned or signed decimal number, optionally
/// with an exponent. Unlike `str::parse::<f64>`, rejects `inf` and `nan`.
fn is_plain_number(s: &str) -> bool {
    s.bytes()
        .all(|b| b.is_ascii_digit() || matches!(b, b'.' | b'+' | b'-' | b'e' | b'E'))
        && s.parse::<f64>().is_ok()
}

/// Returns `true` if a whitespace-separated token of a `font` shorthand is a font size.
fn is_font_size(token: &str) -> bool {
    let size = token.split_once('/').map_or(token, |(size, _)| size);
    if FONT_SIZE_KEYWORDS
        .iter()
        .any(|keyword| size.eq_ignore_ascii_case(keyword))
    {
        return true;
    }
    FONT_SIZE_UNITS.iter().any(|unit| {
        size.len() > unit.len()
            && size
                .get(size.len() - unit.len()..)
                .is_some_and(|tail| tail.eq_ignore_ascii_case(unit))
            && is_plain_number(&size[..size.len() - unit.len()])
    })
}

/// Finds the end of the first font-size token in a raw `font` shorthand value.
///
/// Checks ASCII-whitespace-separated tokens for a recognized size keyword or
/// a number with a supported unit, including `%`. Returns `None` when no token
/// matches. The returned byte offset also skips a line height attached to the
/// same token: `"bold 12px/1.5 serif"` returns `Some(13)`.
#[must_use]
pub fn font_size_end(value: &str) -> Option<usize> {
    let bytes = value.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let start = i;
        while i < bytes.len() && !bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if is_font_size(&value[start..i]) {
            return Some(i);
        }
    }
    None
}

/// Extracts a leading CSS vendor prefix (e.g., `"-webkit-"`, `"-moz-"`, `"-ms-"`, `"-o-"`).
///
/// The result includes both hyphens and preserves the original case. The text
/// between them must contain only ASCII letters, digits, or underscores and need
/// not name a known vendor. Returns `None` for custom properties (`--*`) or
/// when the prefix shape does not match.
#[must_use]
pub fn vendor_prefix(s: &str) -> Option<&str> {
    let bytes = s.as_bytes();
    if bytes.len() < MIN_VENDOR_PREFIX_LEN || bytes[0] != b'-' || bytes[1] == b'-' {
        return None;
    }
    let mut i = 1;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'-' {
            return Some(&s[..=i]);
        }
        if !b.is_ascii_alphanumeric() && b != b'_' {
            return None;
        }
        i += 1;
    }
    None
}

/// Returns `s` with its leading vendor prefix removed, if present.
#[inline]
#[must_use]
pub fn unprefixed(s: &str) -> &str {
    vendor_prefix(s).map_or(s, |prefix| &s[prefix.len()..])
}

/// Splits `raw` by a top-level ASCII byte `delimiter`, ignoring occurrences nested inside
/// parentheses, brackets, braces, string literals, or block comments.
///
/// Each tuple contains `(start, end, slice)` in byte offsets relative to `raw`.
/// Slices are untrimmed, and empty parts are retained: `"a,"` split on `b','`
/// yields `(0, 1, "a")` and `(2, 2, "")`.
///
/// # Panics
///
/// Panics in debug builds if `delimiter` is not ASCII. In release builds a
/// non-ASCII delimiter that matches inside a multi-byte character panics when
/// the part is sliced.
#[must_use]
#[cfg(test)]
pub fn split_top_level(raw: &str, delimiter: u8) -> Vec<(usize, usize, &str)> {
    debug_assert!(
        delimiter.is_ascii(),
        "a non-ASCII delimiter can split a character"
    );
    let bytes = raw.as_bytes();
    let mut parts = Vec::new();
    let mut start = 0usize;
    let mut i = 0usize;
    let mut depth = 0i32;
    while i < bytes.len() {
        match bytes[i] {
            b'\'' | b'"' => {
                i = skip_quoted(bytes, i);
                continue;
            }
            b'/' if bytes.get(i + 1) == Some(&b'*') => {
                i = skip_comment(bytes, i);
                continue;
            }
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => {
                if depth > 0 {
                    depth -= 1;
                }
            }
            b if b == delimiter && depth == 0 => {
                parts.push((start, i, &raw[start..i]));
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    parts.push((start, bytes.len(), &raw[start..]));
    parts
}

/// Trims ASCII whitespace from `&raw[start..end]` and returns `(trimmed_start, trimmed_end, slice)`.
///
/// An all-whitespace range returns `(end, end, "")`.
///
/// # Panics
///
/// Panics unless `start..end` is an in-bounds range on UTF-8 character boundaries.
#[must_use]
pub fn trim_subslice(raw: &str, start: usize, end: usize) -> (usize, usize, &str) {
    let bytes = raw.as_bytes();
    let mut s = start;
    let mut e = end;
    while s < e && bytes[s].is_ascii_whitespace() {
        s += 1;
    }
    while e > s && bytes[e - 1].is_ascii_whitespace() {
        e -= 1;
    }
    (s, e, &raw[s..e])
}

/// Formats a floating-point number to at most 4 decimal places with trailing zeros stripped.
///
/// A value within `1e-9` of a whole number prints as that integer. Integers
/// beyond the `i64` range saturate: `1e300` gives `9223372036854775807`.
#[must_use]
pub fn format_clean_float(val: f64) -> String {
    if (val - val.round()).abs() < FLOAT_EPSILON {
        return (val.round() as i64).to_string();
    }
    let mut s = format!("{val:.prec$}", prec = MAX_DECIMALS);
    let len = s.trim_end_matches('0').trim_end_matches('.').len();
    s.truncate(len);
    if s == "-0" {
        return "0".to_string();
    }
    s
}

/// Returns `true` if `c` is a CSS whitespace character (`' '`, `'\n'`, `'\t'`, `'\r'`, `'\x0c'`).
#[inline]
#[must_use]
pub fn is_whitespace(c: char) -> bool {
    matches!(c, ' ' | '\n' | '\t' | '\r' | '\x0c')
}

/// Returns `true` if `input` contains only CSS whitespace characters.
#[inline]
#[must_use]
pub fn is_only_whitespace(input: &str) -> bool {
    input.chars().all(is_whitespace)
}

/// Returns `true` if `input` contains no line feed (`\n`) or carriage return (`\r`) characters.
///
/// Same as [`is_single_line`].
#[inline]
#[must_use]
pub fn is_single_line_string(input: &str) -> bool {
    is_single_line(input)
}

/// Normalizes a pseudo-class or pseudo-element name by stripping leading colons and converting
/// to ASCII lowercase.
#[inline]
#[must_use]
pub fn normalize_pseudo_name(value: &str) -> String {
    value.trim_start_matches(':').to_ascii_lowercase()
}

/// Collapses contiguous runs of CSS whitespace in a selector combinator into a single ASCII space.
#[must_use]
pub fn normalize_combinator(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut in_ws = false;
    for ch in value.chars() {
        if is_whitespace(ch) {
            if !in_ws {
                out.push(' ');
                in_ws = true;
            }
        } else {
            in_ws = false;
            out.push(ch);
        }
    }
    out
}

/// Matcher supporting exact case-sensitive strings or `/pattern/flags` regular expressions.
#[derive(Debug, Clone)]
pub enum StringOrRegex {
    /// Exact case-sensitive string match.
    Exact(String),
    /// Compiled regular expression match.
    Regex(Regex),
}

impl StringOrRegex {
    /// Parses a string into either a slash-delimited regex or an exact string matcher.
    ///
    /// A pattern that fails to compile silently falls back to an exact match.
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        if s.starts_with('/')
            && s.len() >= 2
            && let Some(last_slash) = s[1..].rfind('/')
        {
            let pattern = &s[1..=last_slash];
            let flags = &s[last_slash + 2..];
            let mut prefix = String::new();
            for flag in ['i', 'm', 's'] {
                if flags.contains(flag) {
                    prefix.push(flag);
                }
            }
            let full_pattern = if prefix.is_empty() {
                pattern.to_string()
            } else {
                format!("(?{prefix}){pattern}")
            };
            if let Ok(re) = Regex::new(&full_pattern) {
                return Some(Self::Regex(re));
            }
        }
        Some(Self::Exact(s.to_string()))
    }

    /// Collects [`StringOrRegex`] matchers from a JSON string or array of strings.
    pub fn collect_from_json(val: &serde_json::Value, out: &mut Vec<Self>) {
        if let Some(s) = val.as_str() {
            if let Some(matcher) = Self::parse(s) {
                out.push(matcher);
            }
        } else if let Some(arr) = val.as_array() {
            for item in arr {
                if let Some(s) = item.as_str()
                    && let Some(matcher) = Self::parse(s)
                {
                    out.push(matcher);
                }
            }
        }
    }

    /// Returns `true` if `candidate` matches this matcher.
    #[inline]
    #[must_use]
    pub fn is_match(&self, candidate: &str) -> bool {
        match self {
            Self::Exact(s) => s == candidate,
            Self::Regex(re) => re.is_match(candidate),
        }
    }
}

/// Removes ANSI/VT control sequences: OSC sequences (terminated by BEL, ST or
/// the C1 string terminator) and CSI-style sequences. Every other byte is kept
/// as is.
///
/// Sequences without a terminator or final byte are left untouched, as are
/// lone escape bytes that do not form a recognized sequence.
#[must_use]
pub fn strip_terminal_sequences(text: &str) -> Cow<'_, str> {
    let bytes = text.as_bytes();
    let mut output: Option<String> = None;
    let mut copied = 0;
    let mut index = 0;
    while index < bytes.len() {
        if starts_sequence(bytes, index)
            && let Some(end) = sequence_end(text, index)
        {
            output
                .get_or_insert_with(|| String::with_capacity(text.len()))
                .push_str(&text[copied..index]);
            copied = end;
            index = end;
        } else {
            index += 1;
        }
    }
    match output {
        Some(mut output) => {
            output.push_str(&text[copied..]);
            Cow::Owned(output)
        }
        None => Cow::Borrowed(text),
    }
}

const ESC: u8 = 0x1B;
const C1_CSI: u8 = 0x9B;
const C1_ST: u8 = 0x9C;

/// Whether `index` starts an escape sequence: ESC, or the C1 CSI control
/// character encoded as UTF-8.
fn starts_sequence(bytes: &[u8], index: usize) -> bool {
    bytes[index] == ESC || (bytes[index] == 0xC2 && bytes.get(index + 1) == Some(&C1_CSI))
}

/// End offset of the sequence starting at `start`, or `None` if it is not a
/// complete sequence.
fn sequence_end(text: &str, start: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    // OSC: ESC `]`, then any bytes up to the first BEL, ST or C1 ST.
    if bytes[start] == ESC && bytes.get(start + 1) == Some(&b']') {
        let mut index = start + 2;
        while index < bytes.len() {
            match bytes[index] {
                0x07 => return Some(index + 1),
                ESC if bytes.get(index + 1) == Some(&b'\\') => return Some(index + 2),
                0xC2 if bytes.get(index + 1) == Some(&C1_ST) => return Some(index + 2),
                _ => index += 1,
            }
        }
    }

    let intro_len = if bytes[start] == ESC { 1 } else { 2 };
    let mut params = start + intro_len;
    while params < bytes.len()
        && matches!(
            bytes[params],
            b'[' | b']' | b'(' | b')' | b'#' | b';' | b'?'
        )
    {
        params += 1;
    }
    csi_end(bytes, params)
}

/// Matches an optional parameter list (1 to 4 digits, then any number of
/// `;`/`:` groups of 0 to 4 digits) followed by a final byte.
fn csi_end(bytes: &[u8], params: usize) -> Option<usize> {
    let mut best = None;
    let mut states = Vec::new();
    let mut consider = |position: usize| {
        if position < bytes.len() && is_final_byte(bytes[position]) {
            let end = position + 1;
            best = Some(best.map_or(end, |current: usize| current.max(end)));
        }
    };

    if params < bytes.len() && bytes[params].is_ascii_digit() {
        let mut index = params;
        let mut digits = 0;
        while index < bytes.len() && bytes[index].is_ascii_digit() && digits < 4 {
            index += 1;
            digits += 1;
            states.push(index);
            consider(index);
        }
    }

    let mut next = 0;
    while next < states.len() {
        let position = states[next];
        next += 1;
        if position < bytes.len() && matches!(bytes[position], b';' | b':') {
            let separator_end = position + 1;
            states.push(separator_end);
            consider(separator_end);
            let mut index = separator_end;
            let mut digits = 0;
            while index < bytes.len() && bytes[index].is_ascii_digit() && digits < 4 {
                index += 1;
                digits += 1;
                states.push(index);
                consider(index);
            }
        }
    }

    if best.is_some() {
        return best;
    }
    if params < bytes.len() && is_final_byte(bytes[params]) {
        return Some(params + 1);
    }
    None
}

fn is_final_byte(byte: u8) -> bool {
    matches!(
        byte,
        b'0'..=b'9'
            | b'A'..=b'P'
            | b'R'..=b'T'
            | b'Z'
            | b'c'
            | b'f'..=b'n'
            | b'q'..=b'u'
            | b'y'
            | b'='
            | b'>'
            | b'<'
            | b'~'
    )
}

#[cfg(test)]
mod strip_terminal_sequences_tests {
    use super::strip_terminal_sequences;

    #[test]
    fn strips_csi_ending_in_a_digit_and_keeps_introducers_without_a_final_character() {
        let cases = [
            ("%\u{9b}(\u{1b}\\<0\u{9b}9:\\1", "%\u{9b}(\u{1b}\\<0:\\1"),
            ("\u{1b}A\u{7}z(KHBAH:#]/", "\u{7}z(KHBAH:#]/"),
            ("\u{9b}\u{7})@:\u{9b}z", "\u{9b}\u{7})@:\u{9b}z"),
            ("\u{e9}\u{1b})\u{9c}B30%", "\u{e9}\u{1b})\u{9c}B30%"),
            (
                "<9-?\u{1b}z.1--\u{e9}]\u{1b}\u{7}",
                "<9-?\u{1b}z.1--\u{e9}]\u{1b}\u{7}",
            ),
            (
                "m#0\u{9b}\u{9c}0:\u{9b}9&)1\u{1b}",
                "m#0\u{9b}\u{9c}0:&)1\u{1b}",
            ),
        ];
        for (text, expected) in cases {
            assert_eq!(strip_terminal_sequences(text), expected, "{text:?}");
        }
    }

    #[test]
    fn strips_escape_sequences_and_keeps_plain_text() {
        let cases = [
            ("\u{1b}[31mabc\u{1b}[39m", "abc"),
            ("\u{1b}[2m\u{1b}[0m", ""),
            ("ab\u{1b}]8;;http://x\u{7}link\u{1b}]8;;\u{7}", "ablink"),
            ("\u{1b}[", "\u{1b}["),
            ("\u{9b}31m", ""),
            ("x\u{1b}", "x\u{1b}"),
            ("\u{1b}[1;31;4mx\u{1b}[0m", "x"),
            ("\u{1b}(Bx", "x"),
            ("\u{1b}]0;title\u{1b}\\x", "x"),
            ("\r\n", "\r\n"),
        ];
        for (text, expected) in cases {
            assert_eq!(strip_terminal_sequences(text), expected, "{text:?}");
        }
        assert!(matches!(
            strip_terminal_sequences("plain"),
            std::borrow::Cow::Borrowed("plain")
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const VALUE: &str = "-1px -1px 1px rgba(0, 0, 0, 0.2) inset";

    #[test]
    fn regex_literal_parsing() {
        assert!(parse_regex_literal("/^a+$/i").is_some_and(|re| re.is_match("AA")));
        assert!(parse_regex_literal("/a/").is_some_and(|re| !re.is_match("A")));
        assert!(parse_regex_literal("/a.b/s").is_some_and(|re| re.is_match("a\nb")));
        assert!(parse_regex_literal("/^b/m").is_some_and(|re| re.is_match("a\nb")));
        assert!(parse_regex_literal("/a/gi").is_some());
        for bad in ["", "/", "a", "/a", "/a/x", "/(/"] {
            assert!(parse_regex_literal(bad).is_none(), "{bad:?}");
        }
    }

    #[test]
    fn compile_pattern_accepts_literals_and_plain_regexes() {
        assert!(compile_pattern("/a/i").is_some_and(|re| re.is_match("A")));
        assert!(compile_pattern("^a+$").is_some_and(|re| re.is_match("aa")));
        assert!(compile_pattern("(").is_none());
        assert!(compile_pattern("/(/").is_none());
    }

    #[test]
    fn vendor_prefix_upstream() {
        assert_eq!(vendor_prefix("-moz-color"), Some("-moz-"));
        assert_eq!(vendor_prefix("color"), None);
        assert_eq!(vendor_prefix(VALUE), None);
    }

    #[test]
    fn vendor_prefix_edge_cases() {
        for (input, expected) in [
            ("-webkit-box-shadow", Some("-webkit-")),
            ("-ms-", Some("-ms-")),
            ("-o-x", Some("-o-")),
            ("-a_b-c", Some("-a_b-")),
            ("--custom-prop", None),
            ("--", None),
            ("-", None),
            ("", None),
            ("-moz", None),
            ("-é-x", None),
        ] {
            assert_eq!(vendor_prefix(input), expected, "{input:?}");
        }
    }

    #[test]
    fn unprefixed_upstream() {
        assert_eq!(unprefixed("-moz-color"), "color");
        assert_eq!(unprefixed("color"), "color");
        assert_eq!(unprefixed(VALUE), VALUE);
    }

    #[test]
    fn unprefixed_edge_cases() {
        assert_eq!(unprefixed("-webkit-box-shadow"), "box-shadow");
        assert_eq!(unprefixed("--custom"), "--custom");
        assert_eq!(unprefixed("-ms-"), "");
        assert_eq!(unprefixed(""), "");
    }

    #[test]
    fn vendor_prefix_wrappers_agree_with_the_core() {
        for input in [
            "-webkit-box",
            "-moz-",
            "--custom",
            "color",
            "",
            "-a_b-c",
            "-é-x",
        ] {
            assert_eq!(
                extract_vendor_prefix(input),
                vendor_prefix(input),
                "{input:?}"
            );
            assert_eq!(strip_vendor_prefix(input), unprefixed(input), "{input:?}");
            assert_eq!(
                has_vendor_prefix(input),
                vendor_prefix(input).is_some(),
                "{input:?}"
            );
        }
    }

    #[test]
    fn strip_important_cases() {
        for (input, expected) in [
            ("red !important", "red"),
            ("red ! IMPORTANT ", "red"),
            ("red!important", "red"),
            ("red", "red"),
            ("red  ", "red"),
            ("important", "important"),
            ("!important", ""),
            ("", ""),
            // Eleven bytes: the cut point for `important` is inside `é`.
            ("ééééé", "ééééé"),
            ("é !important", "é"),
        ] {
            assert_eq!(strip_important(input), expected, "{input:?}");
        }
    }

    #[test]
    fn has_important_cases() {
        for (input, expected) in [
            ("red !important", true),
            ("red ! IMPORTANT ", true),
            ("red!important", true),
            ("!important", true),
            ("red important", false),
            ("important", false),
            ("red", false),
            ("", false),
            ("ééééé", false),
            ("é !important", true),
        ] {
            assert_eq!(has_important(input), expected, "{input:?}");
        }
    }

    #[test]
    fn trim_comments_cases() {
        for (input, expected) in [
            ("", ""),
            ("  a  ", "a"),
            ("/* c */ a", "a"),
            ("a /* c */", "a"),
            ("/* a */ /* b */ x /* c */ /* d */", "x"),
            // Comments do not nest.
            ("/* a /* b */", ""),
            ("x /* a /* b */", "x"),
            // Not closed comments stay.
            ("/*/", "/*/"),
            ("a */", "a */"),
            ("/* open a", "/* open a"),
            ("é /* ü */ é", "é /* ü */ é"),
            ("/*/ x */ y", "y"),
        ] {
            assert_eq!(trim_comments(input), expected, "{input:?}");
        }
    }

    #[test]
    fn strip_comments_preserving_offsets_cases() {
        for (input, expected) in [
            ("", ""),
            ("a b", "a b"),
            ("a/b", "a/b"),
            ("a/* x */b", "a       b"),
            ("a/*\n*/b", "a  \n  b"),
            ("a/*\r\n*/b", "a  \r\n  b"),
            ("a/* x", "a    "),
            ("/**/", "    "),
            ("'/* x */'", "'/* x */'"),
            ("'abc", "'abc"),
            ("\"a\\\"/*\"/*c*/", "\"a\\\"/*\"     "),
            ("é/*ü*/x", "é      x"),
            ("a /* 1 */ b /* 2 */", "a         b        "),
        ] {
            let out = strip_comments_preserving_offsets(input);
            assert_eq!(out, expected, "{input:?}");
            assert_eq!(out.len(), input.len(), "{input:?}");
        }
    }

    #[test]
    fn replace_comments_and_strings_with_spaces_cases() {
        for (input, expected) in [
            ("", ""),
            ("a/b", "a/b"),
            ("a 'b' c", "a     c"),
            ("a/* x */b", "a       b"),
            ("\"é\"", "    "),
            ("a\n'b\nc'", "a\n  \n  "),
            ("/* a\r\n */", "    \r\n   "),
        ] {
            let out = replace_comments_and_strings_with_spaces(input);
            assert_eq!(out, expected, "{input:?}");
            assert_eq!(out.len(), input.len(), "{input:?}");
        }
    }

    #[test]
    fn strip_comments_cases() {
        for (input, expected) in [
            ("", ""),
            ("a b", "a b"),
            ("a/* x */b", "ab"),
            ("a/*\n*/b", "ab"),
            ("a/* x", "a"),
            ("/**/", ""),
            ("a/*/b", "a"),
            ("'/* x */'", "'/* x */'"),
            ("\"a\\\"/*\"/*c*/", "\"a\\\"/*\""),
            ("'a\\", "'a\\"),
            ("é/*ü*/x", "éx"),
            ("a /* 1 */ b /* 2 */", "a  b "),
        ] {
            assert_eq!(strip_comments(input), expected, "{input:?}");
        }
    }

    #[test]
    fn skip_quoted_cases() {
        // (input, index of the opening quote, expected end)
        for (input, open, expected) in [
            ("'ab' c", 0, 4),
            ("\"a\\\"b\" c", 0, 6),
            ("'abc", 0, 4),
            ("'a\\", 0, 3),
            ("'", 0, 1),
            ("x 'a'", 2, 5),
        ] {
            let end = skip_quoted(input.as_bytes(), open);
            assert_eq!(end, expected, "{input:?}");
            assert!(end > open, "{input:?} must move forward");
        }
    }

    #[test]
    fn skip_comment_cases() {
        for (input, open, expected) in [
            ("/* a */x", 0, 7),
            ("a/* x */", 1, 8),
            ("/**/", 0, 4),
            ("/*/", 0, 3),
            ("/*", 0, 2),
            ("/* open", 0, 7),
        ] {
            assert_eq!(skip_comment(input.as_bytes(), open), expected, "{input:?}");
        }
    }

    #[test]
    fn has_empty_line_cases() {
        for (input, expected) in [
            ("", false),
            ("a", false),
            ("\n", false),
            ("a\nb", false),
            ("a\nb\n", false),
            ("a\n b\n", false),
            ("a\n\nb", true),
            ("a\n \t\nb", true),
            ("a\r\n\r\nb", true),
            ("a\n\n", true),
            ("\n\n", true),
            ("a\nb\n\nc", true),
            // Form feed is not horizontal whitespace here.
            ("a\n\x0c\nb", false),
        ] {
            assert_eq!(has_empty_line(input), expected, "{input:?}");
        }
    }

    #[test]
    fn is_single_line_cases() {
        assert!(is_single_line(""));
        assert!(is_single_line("a b"));
        assert!(!is_single_line("a\nb"));
        assert!(!is_single_line("a\rb"));
    }

    #[test]
    fn line_col_cases() {
        for (source, offset, expected) in [
            ("", 0, (1, 1)),
            ("ab", 0, (1, 1)),
            ("ab", 2, (1, 3)),
            ("ab", 99, (1, 3)),
            ("a\n", 2, (2, 1)),
            ("a\nbc", 3, (2, 2)),
            ("é", 1, (1, 1)),
            ("éa", 2, (1, 2)),
            ("\n\n", 2, (3, 1)),
        ] {
            assert_eq!(line_col(source, offset), expected, "{source:?}@{offset}");
        }
    }

    #[test]
    fn font_size_end_cases() {
        for (input, expected) in [
            ("bold 12px/1.5 serif", Some(13)),
            ("12px", Some(4)),
            ("12PX", Some(4)),
            ("50%", Some(3)),
            ("medium", Some(6)),
            ("x-large", Some(7)),
            ("larger", Some(6)),
            ("italic LARGE serif", Some(12)),
            ("1.5e2em", Some(7)),
            (".5rem/2 x", Some(7)),
            ("é 12px", Some(7)),
            ("bold serif", None),
            ("inherit", None),
            ("px", None),
            ("", None),
            ("  ", None),
            // `f64::from_str` accepts these; CSS numbers do not.
            ("infpx", None),
            ("nanem", None),
            ("infinityrem", None),
            ("1é", None),
            ("éé", None),
        ] {
            assert_eq!(font_size_end(input), expected, "{input:?}");
        }
    }

    #[test]
    fn split_top_level_cases() {
        assert_eq!(split_top_level("", b','), vec![(0, 0, "")]);
        assert_eq!(split_top_level("a", b','), vec![(0, 1, "a")]);
        assert_eq!(
            split_top_level("a,b,", b','),
            vec![(0, 1, "a"), (2, 3, "b"), (4, 4, "")]
        );
        assert_eq!(
            split_top_level("a, f(b, [c, {d, e}]), 'x,y', \"p,q\", /* m, n */ z", b','),
            vec![
                (0, 1, "a"),
                (2, 20, " f(b, [c, {d, e}])"),
                (21, 27, " 'x,y'"),
                (28, 34, " \"p,q\""),
                (35, 48, " /* m, n */ z"),
            ]
        );
        assert_eq!(
            split_top_level("'a\\',b',c", b','),
            vec![(0, 7, "'a\\',b'"), (8, 9, "c")]
        );
        assert_eq!(
            split_top_level("a,/* b, c", b','),
            vec![(0, 1, "a"), (2, 9, "/* b, c")]
        );
        assert_eq!(
            split_top_level("a,'b, c", b','),
            vec![(0, 1, "a"), (2, 7, "'b, c")]
        );
        assert_eq!(
            split_top_level("a) ,b", b','),
            vec![(0, 3, "a) "), (4, 5, "b")]
        );
        assert_eq!(split_top_level("é,ü", b','), vec![(0, 2, "é"), (3, 5, "ü")]);
        assert_eq!(
            split_top_level("a b(c d)", b' '),
            vec![(0, 1, "a"), (2, 8, "b(c d)")]
        );
    }

    #[test]
    fn trim_subslice_cases() {
        assert_eq!(trim_subslice("  ab  ", 0, 6), (2, 4, "ab"));
        assert_eq!(trim_subslice("x \t\nab\n y", 1, 8), (4, 6, "ab"));
        assert_eq!(trim_subslice("   ", 0, 3), (3, 3, ""));
        assert_eq!(trim_subslice("", 0, 0), (0, 0, ""));
        assert_eq!(trim_subslice("a b", 1, 1), (1, 1, ""));
        assert_eq!(trim_subslice(" é ", 0, 4), (1, 3, "é"));
    }

    #[test]
    fn format_clean_float_cases() {
        for (input, expected) in [
            (0.0, "0"),
            (50.0, "50"),
            (-3.0, "-3"),
            (0.5, "0.5"),
            (-2.5, "-2.5"),
            (33.333_333, "33.3333"),
            (1.234_56, "1.2346"),
            (0.1 + 0.2, "0.3"),
            (1e-10, "0"),
            (-0.000_01, "0"),
            (12.300_000_1, "12.3"),
        ] {
            assert_eq!(format_clean_float(input), expected, "{input}");
        }
    }

    /// Pins the saturating `as i64` cast.
    #[test]
    fn format_clean_float_saturates_beyond_i64() {
        assert_eq!(format_clean_float(1e300), "9223372036854775807");
    }

    #[test]
    fn is_whitespace_cases() {
        for c in [' ', '\n', '\t', '\r', '\x0c'] {
            assert!(is_whitespace(c), "{c:?}");
        }
        for c in ['a', '\x0b', '\u{a0}', '\u{2003}', '\0', '.'] {
            assert!(!is_whitespace(c), "{c:?}");
        }
    }

    #[test]
    fn is_only_whitespace_upstream() {
        assert!(is_only_whitespace("\r\n \t \n   "));
        assert!(!is_only_whitespace("   s"));
        assert!(!is_only_whitespace("s\t"));
        assert!(!is_only_whitespace("\n  .\t"));
    }

    #[test]
    fn is_only_whitespace_extra() {
        assert!(is_only_whitespace(""));
        assert!(is_only_whitespace("\x0c"));
        assert!(!is_only_whitespace("\u{a0}"));
    }

    #[test]
    fn is_single_line_string_upstream() {
        assert!(is_single_line_string("foo"));
        assert!(is_single_line_string("foo bar"));
        assert!(!is_single_line_string("foo\nbar"));
        assert!(!is_single_line_string("foo\rbar"));
    }

    #[test]
    fn is_single_line_string_extra() {
        assert!(is_single_line_string(""));
        assert!(is_single_line_string("a\tb\x0c"));
        assert!(!is_single_line_string("\r\n"));
    }

    #[test]
    fn normalize_pseudo_name_cases() {
        for (input, expected) in [
            ("hover", "hover"),
            (":Hover", "hover"),
            ("::BEFORE", "before"),
            (":::x", "x"),
            ("-WEBKIT-scrollbar", "-webkit-scrollbar"),
            ("NTH-CHILD", "nth-child"),
            ("a:b", "a:b"),
            ("", ""),
            ("::", ""),
            (":É", "É"),
        ] {
            assert_eq!(normalize_pseudo_name(input), expected, "{input:?}");
        }
    }

    #[test]
    fn normalize_combinator_upstream() {
        for (input, expected) in [
            ("   ", " "),
            ("\n\t ", " "),
            (">\n", "> "),
            (">", ">"),
            ("+", "+"),
            ("~", "~"),
        ] {
            assert_eq!(normalize_combinator(input), expected, "{input:?}");
        }
    }

    #[test]
    fn normalize_combinator_extra() {
        for (input, expected) in [
            ("", ""),
            (" > ", " > "),
            ("\r\n~\x0c", " ~ "),
            ("|| ", "|| "),
            (" >>> ", " >>> "),
            // Only CSS whitespace collapses; U+00A0 is an identifier character.
            ("a\u{a0}b", "a\u{a0}b"),
        ] {
            assert_eq!(normalize_combinator(input), expected, "{input:?}");
        }
    }

    #[test]
    fn string_or_regex_parse() -> Result<(), &'static str> {
        assert!(matches!(
            StringOrRegex::parse("foo"),
            Some(StringOrRegex::Exact(s)) if s == "foo"
        ));
        assert!(matches!(
            StringOrRegex::parse("/"),
            Some(StringOrRegex::Exact(_))
        ));
        let re = StringOrRegex::parse("/^a.c$/is").ok_or("parse returned None")?;
        assert!(matches!(re, StringOrRegex::Regex(_)));
        assert!(re.is_match("A\nC"));
        assert!(!re.is_match("abd"));
        Ok(())
    }

    #[test]
    fn string_or_regex_falls_back_to_an_exact_match_for_an_invalid_pattern()
    -> Result<(), &'static str> {
        // Pins the silent fallback; see the config-error decision for invalid regexes.
        let matcher = StringOrRegex::parse("/(/").ok_or("parse returned None")?;
        assert!(matches!(&matcher, StringOrRegex::Exact(s) if s == "/(/"));
        assert!(matcher.is_match("/(/"));
        assert!(!matcher.is_match("("));
        Ok(())
    }

    #[test]
    fn string_or_regex_collects_strings_and_arrays_of_strings() {
        let mut out = Vec::new();
        StringOrRegex::collect_from_json(&json!(["a", 1, "/b/i", null]), &mut out);
        assert_eq!(out.len(), 2);
        StringOrRegex::collect_from_json(&json!("c"), &mut out);
        assert_eq!(out.len(), 3);
        StringOrRegex::collect_from_json(&json!(5), &mut out);
        assert_eq!(out.len(), 3);
        assert!(out[0].is_match("a"));
        assert!(out[1].is_match("B"));
        assert!(!out[2].is_match("C"));
    }
}
