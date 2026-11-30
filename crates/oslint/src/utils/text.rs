//! String manipulation for CSS fragments, including comment removal, vendor prefix
//! extraction, and normalization. Offsets are zero-based UTF-8 byte offsets;
//! range ends are exclusive.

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

/// Strips a vendor prefix (e.g. `-webkit-`, `-moz-`, `-ms-`, `-o-`) from an identifier.
///
/// Returns the original slice if no vendor prefix is present.
#[must_use]
pub fn strip_vendor_prefix(name: &str) -> &str {
    extract_vendor_prefix(name).map_or(name, |prefix| &name[prefix.len()..])
}

/// Returns `true` if `name` starts with a CSS vendor prefix (`-webkit-`, `-moz-`, `-ms-`, `-o-`, etc.).
///
/// Custom properties (`--foo`) are NOT considered vendor-prefixed.
#[must_use]
pub fn has_vendor_prefix(name: &str) -> bool {
    extract_vendor_prefix(name).is_some()
}

/// Extracts the vendor prefix (including leading and trailing `-`) from `name`, if any.
#[must_use]
pub fn extract_vendor_prefix(name: &str) -> Option<&str> {
    let bytes = name.as_bytes();
    if bytes.len() < 3 || bytes[0] != b'-' || bytes[1] == b'-' {
        return None;
    }
    // Find the second '-'
    if let Some(pos) = name[1..].find('-') {
        let vendor = &name[1..=pos];
        if !vendor.is_empty() && vendor.bytes().all(|b| b.is_ascii_alphabetic()) {
            return Some(&name[..=pos + 1]);
        }
    }
    None
}

/// Strips a trailing `!important` (including optional whitespace around `!`) from a declaration value.
#[must_use]
pub fn strip_important(value: &str) -> &str {
    let trimmed = value.trim_end();
    if trimmed.len() < 9 {
        return trimmed;
    }
    let (before_imp, imp) = trimmed.split_at(trimmed.len() - 9);
    if imp.eq_ignore_ascii_case("important") {
        let before_imp = before_imp.trim_end();
        if let Some(before_bang) = before_imp.strip_suffix('!') {
            return before_bang.trim_end();
        }
    }
    trimmed
}

/// Returns `true` if a declaration value ends with `!important` (ignoring case and whitespace).
#[must_use]
pub fn has_important(value: &str) -> bool {
    let trimmed = value.trim_end();
    if trimmed.len() < 9 {
        return false;
    }
    let (before_imp, imp) = trimmed.split_at(trimmed.len() - 9);
    if imp.eq_ignore_ascii_case("important") {
        let before_imp = before_imp.trim_end();
        return before_imp.ends_with('!');
    }
    false
}

/// Trims leading and trailing CSS block comments (`/* ... */`) and whitespace from `s`.
#[must_use]
pub fn trim_comments(mut s: &str) -> &str {
    loop {
        let trimmed = s.trim_start();
        if let Some(rest) = trimmed.strip_prefix("/*")
            && let Some(end) = rest.find("*/")
        {
            s = &rest[end + 2..];
            continue;
        }
        s = trimmed;
        break;
    }
    loop {
        let trimmed = s.trim_end();
        if trimmed.ends_with("*/")
            && let Some(start) = trimmed.rfind("/*")
        {
            s = &trimmed[..start];
            continue;
        }
        s = trimmed;
        break;
    }
    s
}

/// Replaces all CSS block comments (`/* ... */`) and quoted strings with spaces of the same byte length,
/// preserving byte offsets and newlines.
#[must_use]
pub fn replace_comments_and_strings_with_spaces(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
            let end = skip_comment(bytes, i);
            for &b in &bytes[i..end] {
                out.push(if b == b'\n' { b'\n' } else { b' ' });
            }
            i = end;
        } else if bytes[i] == b'"' || bytes[i] == b'\'' {
            let end = skip_quoted(bytes, i);
            for &b in &bytes[i..end] {
                out.push(if b == b'\n' { b'\n' } else { b' ' });
            }
            i = end;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    // SAFETY: We only replaced ASCII comment/string characters with ASCII spaces/newlines,
    // wait - if a comment or string contained multi-byte UTF-8, replacing individual bytes with ' ' is safe!
    // Because ' ' (0x20) is valid UTF-8, and any untouched bytes outside comments/strings are complete UTF-8 sequences.
    String::from_utf8(out).unwrap_or_else(|_| s.to_owned())
}

/// Advances past a quoted string starting at `open` (`"` or `'`), respecting backslash escapes.
///
/// Returns the byte index immediately after the closing quote (or `bytes.len()` if unclosed).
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

/// Returns `true` if `s` contains at least one empty line (two newlines separated only by horizontal whitespace).
#[must_use]
pub fn has_empty_line(s: &str) -> bool {
    let mut lines = s.lines();
    // Skip text before the first newline
    if lines.next().is_none() {
        return false;
    }
    let newline_count = s.bytes().filter(|&b| b == b'\n').count();
    if newline_count < 2 {
        return false;
    }
    // Check lines between the first and last newline
    for line in lines.take(newline_count - 1) {
        if line.trim_matches([' ', '\t', '\r']).is_empty() {
            return true;
        }
    }
    false
}

/// Returns `true` if `s` is on a single line (contains no `\n` or `\r`).
#[must_use]
pub fn is_single_line(s: &str) -> bool {
    !s.bytes().any(|b| b == b'\n' || b == b'\r')
}

/// Computes the 1-based `(line, column)` for a byte offset in `source`.
#[must_use]
pub fn line_col(source: &str, byte_offset: usize) -> (usize, usize) {
    let offset = byte_offset.min(source.len());
    let prefix = &source[..offset];
    let line = prefix.bytes().filter(|&b| b == b'\n').count() + 1;
    let last_nl = prefix.rfind('\n').map_or(0, |pos| pos + 1);
    let col = prefix[last_nl..].chars().count() + 1;
    (line, col)
}

/// Finds the end of the first font-size token in a raw `font` shorthand value.
///
/// Checks ASCII-whitespace-separated tokens for a recognized size keyword or
/// a number with a supported unit, including `%`. Returns `None` when no token
/// matches. The returned byte offset also skips a line height attached to the
/// same token: `"bold 12px/1.5 serif"` returns `Some(13)`.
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
        let token = value[start..i]
            .split('/')
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        if FONT_SIZE_KEYWORDS.contains(&token.as_str())
            || FONT_SIZE_UNITS.iter().any(|unit| {
                token
                    .strip_suffix(unit)
                    .is_some_and(|number| number.parse::<f64>().is_ok())
            })
        {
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
pub fn vendor_prefix(s: &str) -> Option<&str> {
    let bytes = s.as_bytes();
    if bytes.len() < 3 || bytes[0] != b'-' || bytes[1] == b'-' {
        return None;
    }
    let mut i = 1;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'-' {
            if i > 1 {
                return Some(&s[..=i]);
            }
            return None;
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
pub fn unprefixed(s: &str) -> &str {
    if let Some(prefix) = vendor_prefix(s) {
        &s[prefix.len()..]
    } else {
        s
    }
}

/// Replaces block comments (`/* ... */`) with ASCII spaces while preserving exact byte offsets
/// and newline positions.
///
/// Strings (`'...'` and `"..."`) are respected so comment-like sequences inside string literals
/// remain untouched.
pub fn strip_comments_preserving_offsets(raw: &str) -> String {
    let mut out = raw.as_bytes().to_vec();
    let mut i = 0;
    while i < out.len() {
        match out[i] {
            b'\'' | b'"' => i = skip_quoted(&out, i),
            b'/' if out.get(i + 1) == Some(&b'*') => {
                let end = skip_comment(&out, i);
                for ch in &mut out[i..end] {
                    if *ch != b'\n' && *ch != b'\r' {
                        *ch = b' ';
                    }
                }
                i = end;
            }
            _ => i += 1,
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| raw.to_string())
}

/// Removes block comments (`/* ... */`) from a CSS snippet while respecting string literals.
pub fn strip_comments(raw: &str) -> String {
    let bytes = raw.as_bytes();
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
    String::from_utf8(out).unwrap_or_else(|_| raw.to_string())
}

/// Splits `raw` by a top-level byte `delimiter`, ignoring occurrences nested inside parentheses,
/// brackets, braces, string literals, or block comments.
///
/// Use an ASCII separator such as `b','`. Each tuple contains `(start, end, slice)`
/// in byte offsets relative to `raw`. Slices are untrimmed, and empty parts are
/// retained: `"a,"` split on `b','` yields `(0, 1, "a")` and `(2, 2, "")`.
pub fn split_top_level(raw: &str, delimiter: u8) -> Vec<(usize, usize, &str)> {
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
pub fn format_clean_float(val: f64) -> String {
    if (val - val.round()).abs() < 1e-9 {
        return (val.round() as i64).to_string();
    }
    let mut s = format!("{val:.4}");
    let len = s.trim_end_matches('0').trim_end_matches('.').len();
    s.truncate(len);
    if s == "-0" {
        return "0".to_string();
    }
    s
}

/// Returns `true` if `content` is a linter configuration directive comment
/// (`stylelint-disable*`, `stylelint-enable*`, `oslint-disable*`, `oslint-enable*`).
pub fn is_configuration_comment(content: &str) -> bool {
    let trimmed = content.trim();
    for prefix in ["stylelint-", "oslint-"] {
        if let Some(rest) = trimmed.strip_prefix(prefix) {
            let cmd = rest.split_whitespace().next().unwrap_or("");
            if matches!(
                cmd,
                "disable" | "enable" | "disable-line" | "disable-next-line"
            ) {
                return true;
            }
        }
    }
    false
}

/// Returns `true` if `c` is a CSS whitespace character (`' '`, `'\n'`, `'\t'`, `'\r'`, `'\x0c'`).
#[inline]
pub fn is_whitespace(c: char) -> bool {
    matches!(c, ' ' | '\n' | '\t' | '\r' | '\x0c')
}

/// Returns `true` if `input` contains only CSS whitespace characters.
#[inline]
pub fn is_only_whitespace(input: &str) -> bool {
    input.chars().all(is_whitespace)
}

/// Returns `true` if `input` contains no line feed (`\n`) or carriage return (`\r`) characters.
#[inline]
pub fn is_single_line_string(input: &str) -> bool {
    !input.contains(['\n', '\r'])
}

/// Normalizes a pseudo-class or pseudo-element name by stripping leading colons and converting
/// to ASCII lowercase.
#[inline]
pub fn normalize_pseudo_name(value: &str) -> String {
    value.trim_start_matches(':').to_ascii_lowercase()
}

/// Collapses contiguous runs of whitespace in a selector combinator into a single ASCII space.
pub fn normalize_combinator(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut in_ws = false;
    for ch in value.chars() {
        if ch.is_whitespace() {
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

#[cfg(test)]
mod tests {
    use super::*;

    const VALUE: &str = "-1px -1px 1px rgba(0, 0, 0, 0.2) inset";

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
    fn strip_comments_preserving_offsets_cases() {
        for (input, expected) in [
            ("", ""),
            ("a b", "a b"),
            ("a/* x */b", "a       b"),
            ("a/*\n*/b", "a  \n  b"),
            ("a/*\r\n*/b", "a  \r\n  b"),
            ("a/* x", "a    "),
            ("/**/", "    "),
            ("'/* x */'", "'/* x */'"),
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

    #[test]
    fn is_configuration_comment_upstream() {
        for (input, expected) in [
            ("stylelint-disable", true),
            ("stylelint-disable-line", true),
            ("stylelint-disable-next-line", true),
            ("stylelint-enable", true),
            ("stylelint-", false),
            ("stylelint-disable-", false),
            ("stylelint-disable-lineee", false),
            ("stylelint-disable-next", false),
            ("stylelint-enable-", false),
            ("", false),
            (" ", false),
            ("\t", false),
            ("foo", false),
        ] {
            assert_eq!(is_configuration_comment(input), expected, "{input:?}");
        }
    }

    #[test]
    fn is_configuration_comment_extra() {
        for (input, expected) in [
            ("stylelint-disable ", true),
            ("stylelint-disable\t", true),
            ("stylelint-disable --", true),
            ("stylelint-disable color-named -- reason", true),
            ("stylelint-disable-next-line\nfoo", true),
            ("oslint-disable", true),
            ("oslint-enable", true),
            ("oslint-disable-line", true),
            ("oslint-disable-next-line", true),
            ("oslint-", false),
            ("oslint-disablee", false),
            ("Stylelint-disable", false),
            ("stylelint disable", false),
            ("eslint-disable", false),
        ] {
            assert_eq!(is_configuration_comment(input), expected, "{input:?}");
        }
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
        assert!(!is_single_line_string("foo\nbar"));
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
        ] {
            assert_eq!(normalize_combinator(input), expected, "{input:?}");
        }
    }
}
