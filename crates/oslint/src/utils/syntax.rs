//! Lexical checks and scans for CSS fragments.
//!
//! The `is_standard_syntax_*` predicates screen out preprocessor and template
//! constructs; they do not validate the CSS grammar. The URL, media feature, and
//! selector scanners return zero-based byte ranges relative to the input fragment,
//! with exclusive ends.

use crate::utils::scan::{ValueToken, ValueTokenKind, tokenize_value};
use crate::utils::text::{skip_comment, skip_quoted};
use std::borrow::Cow;

/// Opening of a browser-extension i18n placeholder (`__MSG_name__`).
const MSG_PLACEHOLDER_OPEN: &str = "__MSG_";
/// Closing of a browser-extension i18n placeholder.
const MSG_PLACEHOLDER_CLOSE: &str = "__";
/// A CSS hex escape (`\26`) has at most this many hex digits.
const MAX_HEX_ESCAPE_DIGITS: usize = 6;
/// The closing delimiter of an interpolation is searched this many bytes after
/// the end of the opener, so `{}` is not an interpolation but `{}}` is.
const MIN_INTERPOLATION_BODY: usize = 1;
/// The name of the `url()` function, in ASCII lowercase.
const URL_FUNCTION_NAME: &[u8] = b"url";
/// The start of a `var()` call, in ASCII lowercase.
#[cfg(test)]
const VAR_CALL_PREFIX: &[u8] = b"var(";
/// The one scheme that does not need `://`.
const DATA_SCHEME: &str = "data";
/// Schemes whose `://` must be followed by a host.
const AUTHORITY_SCHEMES: [&str; 5] = ["http", "https", "ws", "wss", "ftp"];
/// Lengths (without `#`) of valid CSS hex colors.
const HEX_COLOR_LENGTHS: [usize; 4] = [3, 4, 6, 8];
/// Unary or binary operators that may precede a value token.
const VALUE_OPERATORS: [char; 4] = ['+', '-', '*', '/'];
/// Punctuation allowed in a SCSS expression inside `url()`, besides ASCII
/// letters, digits and whitespace.
const URL_EXPRESSION_PUNCTUATION: &[u8] = b"$_+-,./*'\"@#?";

// ---------------------------------------------------------------------------
// Interpolation
// ---------------------------------------------------------------------------

/// Returns `true` if `s` contains Less variable interpolation (`@{...}`).
#[inline]
#[must_use]
pub fn has_less_interpolation(s: &str) -> bool {
    has_delimited(s, "@{", b'}')
}

/// Returns `true` if `s` contains SCSS/Sass interpolation (`#{...}`).
#[inline]
#[must_use]
pub fn has_scss_interpolation(s: &str) -> bool {
    has_delimited(s, "#{", b'}')
}

/// Returns `true` if `s` contains PostCSS simple-vars interpolation (`$(...)`).
#[inline]
#[must_use]
pub fn has_psv_interpolation(s: &str) -> bool {
    has_delimited(s, "$(", b')')
}

/// Returns `true` if `s` contains template literal or brace interpolation (`{...}`).
#[inline]
#[must_use]
pub fn has_tpl_interpolation(s: &str) -> bool {
    has_delimited(s, "{", b'}')
}

/// Returns `true` if `s` contains any supported preprocessor or template interpolation.
///
/// These are delimiter checks, not a parser: they look for a closing delimiter
/// starting one byte after the end of the first opening delimiter of each form.
/// For example, `.a{}` is not considered interpolated, but `.a{b}` and `.a{}}`
/// are.
#[must_use]
pub fn has_interpolation(s: &str) -> bool {
    // Every form needs a `{` or a `(`; most identifiers and values have neither,
    // so one vectorised scan rejects them before the four substring searches.
    memchr::memchr2(b'{', b'(', s.as_bytes()).is_some()
        && (has_less_interpolation(s)
            || has_scss_interpolation(s)
            || has_psv_interpolation(s)
            || has_tpl_interpolation(s))
}

fn has_delimited(s: &str, open: &str, close: u8) -> bool {
    s.find(open)
        .and_then(|i| s.as_bytes().get(i + open.len() + MIN_INTERPOLATION_BODY..))
        .is_some_and(|rest| rest.contains(&close))
}

/// Replaces contiguous runs of interpolation sigils (`#`, `@`, `{`, `}`) with `replacement`.
#[must_use]
pub fn blur_interpolation(source: &str, replacement: &str) -> String {
    let mut out = String::with_capacity(source.len());
    let mut in_run = false;
    for ch in source.chars() {
        if matches!(ch, '#' | '@' | '{' | '}') {
            if !in_run {
                out.push_str(replacement);
                in_run = true;
            }
        } else {
            in_run = false;
            out.push(ch);
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Simple name predicates
// ---------------------------------------------------------------------------

/// Returns `true` if `property` is a SCSS variable (`$var`) or namespaced variable (`ns.$var`).
#[inline]
#[must_use]
pub fn is_scss_variable(property: &str) -> bool {
    property.starts_with('$') || property.contains(".$")
}

/// Returns `true` if `prop` is a CSS custom property (`--*`).
#[inline]
#[must_use]
pub fn is_custom_property(prop: &str) -> bool {
    prop.starts_with("--")
}

/// Returns `true` if `func` is a custom CSS function (`--*`).
#[inline]
#[must_use]
#[cfg(test)]
pub fn is_custom_function(func: &str) -> bool {
    func.starts_with("--")
}

/// Returns `true` if `media_query` is a custom media query (`--*`).
#[inline]
#[must_use]
#[cfg(test)]
pub fn is_custom_media_query(media_query: &str) -> bool {
    media_query.starts_with("--")
}

/// Returns `true` if `selector` is a custom selector (`:--*`).
#[inline]
#[must_use]
#[cfg(test)]
pub fn is_custom_selector(selector: &str) -> bool {
    selector.starts_with(":--")
}

/// Returns `true` if `word` starts with `var(`, ignoring ASCII case.
/// Does not trim the input or check for a closing parenthesis.
#[inline]
#[must_use]
#[cfg(test)]
pub fn is_variable(word: &str) -> bool {
    // Compare bytes: slicing the `str` would panic inside a multi-byte character.
    word.as_bytes()
        .get(..VAR_CALL_PREFIX.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(VAR_CALL_PREFIX))
}

/// Returns `true` if `name` is an ASCII case-insensitive `url` function identifier.
#[inline]
#[must_use]
#[cfg(test)]
pub fn is_url_function(name: &str) -> bool {
    name.as_bytes().eq_ignore_ascii_case(URL_FUNCTION_NAME)
}

/// Returns `true` if `name` is an ASCII case-insensitive `var` function identifier.
#[inline]
#[must_use]
#[cfg(test)]
pub fn is_var_function(name: &str) -> bool {
    name.eq_ignore_ascii_case("var")
}

// ---------------------------------------------------------------------------
// Standard-syntax predicates
// ---------------------------------------------------------------------------

/// Returns `true` if `prop` is a standard CSS property name.
///
/// Rejects SCSS variables (`$foo`, `ns.$foo`), Less variables (`@foo`), Less property
/// merge syntax (`transform+`, `transform+_`), and interpolated identifiers.
#[must_use]
pub fn is_standard_syntax_property(prop: &str) -> bool {
    if is_scss_variable(prop) || prop.starts_with('@') {
        return false;
    }
    if prop.ends_with('+') || prop.ends_with("+_") {
        return false;
    }
    !has_interpolation(prop)
}

/// Returns `true` if `value` is a standard CSS value token or expression.
///
/// Rejects preprocessor variables, namespaced SCSS members, interpolations, and
/// browser extension i18n placeholders (`__MSG_...__`).
#[must_use]
pub fn is_standard_syntax_value(value: &str) -> bool {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return true;
    }
    let normalized = trimmed.strip_prefix(VALUE_OPERATORS).unwrap_or(trimmed);
    if normalized.starts_with(['$', '@']) {
        return false;
    }
    if value.find(".$").is_some_and(|idx| idx > 0) {
        return false;
    }
    !(has_interpolation(normalized)
        || has_msg_placeholder(value)
        || is_namespaced_function_call(value))
}

/// Returns `true` if `value` contains a non-empty, whitespace-free `__MSG_..__`
/// placeholder. Only the first `__MSG_` is examined.
fn has_msg_placeholder(value: &str) -> bool {
    let Some((_, rest)) = value.split_once(MSG_PLACEHOLDER_OPEN) else {
        return false;
    };
    rest.split_once(MSG_PLACEHOLDER_CLOSE)
        .is_some_and(|(body, _)| !body.is_empty() && !body.chars().any(char::is_whitespace))
}

/// Returns `true` if the text before the first `(` ends in `namespace.function`
/// (a SCSS module call such as `math.div(`).
fn is_namespaced_function_call(value: &str) -> bool {
    let Some((before_paren, _)) = value.split_once('(') else {
        return false;
    };
    let Some(dot_idx) = before_paren.rfind('.') else {
        return false;
    };
    if dot_idx == 0 {
        return false;
    }
    let before_dot = &before_paren[..dot_idx];
    let after_dot = &before_paren[dot_idx + 1..];
    let is_name_char = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
    after_dot.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && after_dot.chars().all(is_name_char)
        && before_dot.chars().next_back().is_some_and(is_name_char)
}

/// Returns `true` if `raw` is a standard CSS selector combinator rather than a reference
/// combinator such as `/deep/`.
#[inline]
#[must_use]
#[cfg(test)]
pub fn is_standard_syntax_combinator(raw: &str) -> bool {
    let trimmed = raw.trim();
    !(trimmed.starts_with('/') || trimmed.ends_with('/'))
}

/// Returns `true` if `name` is a standard CSS function name.
#[inline]
#[must_use]
pub fn is_standard_syntax_function(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with("#{")
        && !name.starts_with("${")
        && !name.starts_with('`')
        && !has_interpolation(name)
}

/// Returns `true` if `hex` is a standard hex color token rather than a Less map lookup
/// (e.g. `#colors[primary]`).
#[inline]
#[must_use]
#[cfg(test)]
pub fn is_standard_syntax_hex_color(hex: &str) -> bool {
    !hex.contains('[')
}

/// Returns `true` if `keyframes_name` is free of preprocessor interpolation.
#[inline]
#[must_use]
pub fn is_standard_syntax_keyframes_name(keyframes_name: &str) -> bool {
    !has_interpolation(keyframes_name)
}

/// Returns `true` if `selector` is a standard CSS selector string.
///
/// Rejects interpolations, SCSS placeholder selectors (`%foo`), nested property prefixes,
/// Less `:extend()` and parametric mixin definitions, ERB tags, and `//` line comments.
/// A `//` inside a string, an attribute block, or a `/* */` comment (as in
/// `a[href^="http://"]`) does not count as a line comment.
#[must_use]
pub fn is_standard_syntax_selector(selector: &str) -> bool {
    if has_interpolation(selector) {
        return false;
    }
    let trimmed = selector.trim();
    if trimmed.starts_with('%')
        || trimmed.ends_with(':')
        || trimmed.contains(":extend")
        || trimmed.contains("<%")
        || trimmed.contains("%>")
        || has_line_comment(trimmed)
    {
        return false;
    }
    if trimmed.ends_with(')') && !trimmed.contains(':') {
        return false;
    }
    // A Less mixin definition with a variable parameter: `.foo(@a)`. The `(@`
    // pair can never reach the end of a string that ends in `)`, so no extra
    // position check is needed.
    !(trimmed.ends_with(')') && trimmed.contains("(@"))
}

/// Returns `true` if `s` contains a `//` outside strings, attribute blocks, and
/// `/* */` comments.
fn has_line_comment(s: &str) -> bool {
    let bytes = s.as_bytes();
    if memchr::memchr(b'/', bytes).is_none() {
        return false;
    }
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'/' => match bytes.get(i + 1) {
                Some(b'/') => return true,
                Some(b'*') => i = skip_comment(bytes, i).max(i + 1),
                _ => i += 1,
            },
            b'[' => i = skip_attribute_block(bytes, i).max(i + 1),
            b'"' | b'\'' => i = skip_quoted(bytes, i).max(i + 1),
            _ => i += 1,
        }
    }
    false
}

/// Returns `true` if `url` is a standard CSS `url(...)` argument free of preprocessor
/// variables and interpolations.
#[must_use]
pub fn is_standard_syntax_url(url: &str) -> bool {
    let url = url.trim();
    if url.is_empty() {
        return true;
    }
    if has_scss_interpolation(url) || has_tpl_interpolation(url) || has_psv_interpolation(url) {
        return false;
    }
    // A quoted string is plain CSS here: every interpolation form, including
    // Less `@{...}` (which implies a `{...}` pair), was rejected above.
    if is_quoted(url) {
        return true;
    }
    !(is_less_variable_reference(url) || is_scss_url_expression(url))
}

fn is_quoted(s: &str) -> bool {
    ['\'', '"']
        .iter()
        .any(|&quote| s.starts_with(quote) && s.ends_with(quote))
}

/// Returns `true` for a bare Less variable (`@name`, `@@name`).
fn is_less_variable_reference(url: &str) -> bool {
    let Some(rest) = url.strip_prefix('@') else {
        return false;
    };
    let rest = rest.strip_prefix('@').unwrap_or(rest);
    !rest.is_empty()
        && rest
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// Returns `true` for a SCSS expression such as `$base + 'foo'`.
fn is_scss_url_expression(url: &str) -> bool {
    url.contains('$') && !url.ends_with('/') && url.bytes().all(is_url_expression_byte)
}

fn is_url_expression_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b.is_ascii_whitespace() || URL_EXPRESSION_PUNCTUATION.contains(&b)
}

// ---------------------------------------------------------------------------
// Value checks and splitting
// ---------------------------------------------------------------------------

/// Returns `true` if `value` can be parsed as a finite floating-point number.
#[inline]
#[must_use]
#[cfg(test)]
pub fn is_numbery(value: &str) -> bool {
    let trimmed = value.trim();
    !trimmed.is_empty() && trimmed.parse::<f64>().is_ok_and(f64::is_finite)
}

/// Returns `true` if `value` is a valid 3-, 4-, 6-, or 8-digit CSS hex color starting with `#`.
#[must_use]
pub fn is_valid_hex(value: &str) -> bool {
    let Some(hex) = value.strip_prefix('#') else {
        return false;
    };
    HEX_COLOR_LENGTHS.contains(&hex.len()) && hex.bytes().all(|ch| ch.is_ascii_hexdigit())
}

/// Checks an identifier using ASCII name rules after trimming whitespace and
/// skipping hex and single-byte backslash escapes.
///
/// The remaining bytes must be ASCII letters, digits, `_`, or `-`, and must
/// not start with a digit or `-` followed by a digit. Unescaped non-ASCII
/// letters are rejected, so `foö` does not pass this check.
#[must_use]
pub fn is_valid_identifier(ident: &str) -> bool {
    let s = ident.trim();
    if s.is_empty() {
        return false;
    }
    is_ident_name(&strip_escapes(s.as_bytes()))
}

/// Removes CSS escapes, keeping every other byte. A backslash that does not
/// start an escape (at the end, or before a line break) is kept.
fn strip_escapes(bytes: &[u8]) -> Vec<u8> {
    let mut cleaned = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if let Some(len) = escape_len(bytes, i) {
            i += len;
        } else {
            cleaned.push(bytes[i]);
            i += 1;
        }
    }
    cleaned
}

/// Returns the byte length of the escape starting at `at`, or `None` when
/// `bytes[at]` does not start one.
///
/// A hex escape is a backslash, up to [`MAX_HEX_ESCAPE_DIGITS`] hex digits and
/// one optional whitespace terminator (`\r\n` counts as one). Any other escape
/// is a backslash and one byte, except a line break.
fn escape_len(bytes: &[u8], at: usize) -> Option<usize> {
    if bytes.get(at) != Some(&b'\\') {
        return None;
    }
    let rest = bytes.get(at + 1..)?;
    let first = *rest.first()?;
    let hex_digits = rest
        .iter()
        .take(MAX_HEX_ESCAPE_DIGITS)
        .take_while(|b| b.is_ascii_hexdigit())
        .count();
    if hex_digits > 0 {
        let after = &rest[hex_digits..];
        let terminator = if after.starts_with(b"\r\n") {
            2
        } else {
            usize::from(
                after
                    .first()
                    .is_some_and(|&b| matches!(b, b' ' | b'\t' | b'\r' | b'\n' | b'\x0c')),
            )
        };
        return Some(1 + hex_digits + terminator);
    }
    (!matches!(first, b'\n' | b'\r')).then_some(2)
}

/// ASCII name characters only, not starting with a digit or `-` plus a digit.
fn is_ident_name(cleaned: &[u8]) -> bool {
    cleaned
        .iter()
        .all(|&b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        && !matches!(cleaned, [first, ..] if first.is_ascii_digit())
        && !matches!(cleaned, [b'-', second, ..] if second.is_ascii_digit())
}

/// Extracts the ASCII-lowercase scheme from a raw URL, without quotes or `url()`.
///
/// The scheme must start with an ASCII letter and may contain ASCII letters,
/// digits, `+`, `-`, or `.`. Requires `://` except for `data:`. For `http`,
/// `https`, `ws`, `wss`, and `ftp`, the text after `://` must be nonempty and
/// must not start with `/` or `:`. Returns `None` when these checks fail;
/// the rest of the URL is not validated.
#[must_use]
pub fn get_scheme_from_url(url_str: &str) -> Option<String> {
    let (scheme, rest) = url_str.split_once(':')?;
    let mut chars = scheme.chars();
    if !chars.next()?.is_ascii_alphabetic() {
        return None;
    }
    if !chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.')) {
        return None;
    }
    let authority = rest.strip_prefix("//");
    if authority.is_none() && !scheme.eq_ignore_ascii_case(DATA_SCHEME) {
        return None;
    }
    if let Some(after) = authority
        && AUTHORITY_SCHEMES
            .iter()
            .any(|s| scheme.eq_ignore_ascii_case(s))
        && (after.is_empty() || after.starts_with(['/', ':']))
    {
        return None;
    }
    Some(scheme.to_ascii_lowercase())
}

/// Splits a numeric word token into `(number_literal, unit_suffix)` after stripping
/// legacy IE backslash hacks (`\0`, `\9`) and interpolation sigils.
///
/// The suffix is the rest of the cleaned word, unchanged in case and not
/// validated as a CSS unit. It can be empty or `%`. Returns `None` for words
/// beginning with `#`, non-standard syntax tokens, or words without a leading number.
#[must_use]
pub fn get_dimension(word: &str) -> Option<(String, String)> {
    if word.is_empty() || word.starts_with('#') || !is_standard_syntax_value(word) {
        return None;
    }
    let cleaned = strip_ie_hacks(word);
    let split = number_prefix_len(cleaned.as_bytes())?;
    Some((cleaned[..split].to_owned(), cleaned[split..].to_owned()))
}

/// Removes interpolation sigils and the `\0` / `\9` IE hacks. Borrows when the
/// word has none of the bytes involved.
fn strip_ie_hacks(word: &str) -> Cow<'_, str> {
    if word
        .bytes()
        .any(|b| matches!(b, b'\\' | b'#' | b'@' | b'{' | b'}'))
    {
        blur_interpolation(word, "")
            .replace("\\0", "")
            .replace("\\9", "")
            .into()
    } else {
        word.into()
    }
}

/// Returns the length of the leading CSS number in `bytes`
/// (`[+-]? digits? (. digits)? ([eE] [+-]? digits)?`), or `None` if there is
/// no digit. A dangling `.` or `e` is left for the unit.
fn number_prefix_len(bytes: &[u8]) -> Option<usize> {
    let mut i = usize::from(matches!(bytes.first(), Some(b'+' | b'-')));
    let int_digits = count_digits(&bytes[i..]);
    i += int_digits;
    let mut has_digits = int_digits > 0;
    if bytes.get(i) == Some(&b'.') {
        let frac_digits = count_digits(&bytes[i + 1..]);
        if frac_digits > 0 {
            i += 1 + frac_digits;
            has_digits = true;
        } else if !has_digits {
            return None;
        }
    }
    if !has_digits {
        return None;
    }
    if matches!(bytes.get(i), Some(b'e' | b'E')) {
        let sign = usize::from(matches!(bytes.get(i + 1), Some(b'+' | b'-')));
        let exp_digits = count_digits(&bytes[i + 1 + sign..]);
        if exp_digits > 0 {
            i += 1 + sign + exp_digits;
        }
    }
    Some(i)
}

fn count_digits(bytes: &[u8]) -> usize {
    bytes.iter().take_while(|b| b.is_ascii_digit()).count()
}

// ---------------------------------------------------------------------------
// Scanners
// ---------------------------------------------------------------------------

/// Converts a token offset (`u32`) to an index.
#[inline]
fn to_usize(offset: u32) -> usize {
    offset as usize
}

/// Converts a length to a token offset, saturating at `u32::MAX`.
#[inline]
fn to_span_end(len: usize) -> u32 {
    u32::try_from(len).unwrap_or(u32::MAX)
}

/// Bytes that can continue a CSS identifier (non-ASCII bytes always count).
#[inline]
fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b >= 0x80
}

fn find_closing_paren(bytes: &[u8], open: usize) -> Option<usize> {
    let mut i = open + 1;
    let mut depth = 1usize;
    while i < bytes.len() {
        match bytes[i] {
            b'"' | b'\'' => i = skip_quoted(bytes, i),
            b'(' => {
                depth += 1;
                i += 1;
            }
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
                i += 1;
            }
            _ => i += 1,
        }
    }
    None
}

fn skip_balanced_paren(bytes: &[u8], open: usize) -> usize {
    find_closing_paren(bytes, open).map_or(bytes.len(), |close| close + 1)
}

fn skip_attribute_block(bytes: &[u8], open: usize) -> usize {
    let mut i = open + 1;
    let mut depth = 1usize;
    while i < bytes.len() {
        match bytes[i] {
            b'"' | b'\'' => i = skip_quoted(bytes, i),
            b'[' => {
                depth += 1;
                i += 1;
            }
            b']' => {
                depth -= 1;
                if depth == 0 {
                    return i + 1;
                }
                i += 1;
            }
            _ => i += 1,
        }
    }
    bytes.len()
}

/// Returns the index after a comment, parenthesized group, attribute block, or
/// string starting at `i`, or `None` when `bytes[i]` starts none of them.
fn skip_selector_inert(bytes: &[u8], i: usize) -> Option<usize> {
    match bytes[i] {
        b'/' if bytes.get(i + 1) == Some(&b'*') => Some(skip_comment(bytes, i)),
        b'(' => Some(skip_balanced_paren(bytes, i)),
        b'[' => Some(skip_attribute_block(bytes, i)),
        b'"' | b'\'' => Some(skip_quoted(bytes, i)),
        _ => None,
    }
}

/// Returns the byte ranges of the arguments inside each `url(...)` call in `raw`.
///
/// Matches `url(` ASCII case-insensitively and skips calls with no closing
/// parenthesis. Each range excludes the name and enclosing parentheses but
/// preserves quotes and whitespace inside them. `url()` yields `(4, 4)`.
#[must_use]
pub fn url_arguments(raw: &str) -> Vec<(usize, usize)> {
    let bytes = raw.as_bytes();
    let mut out = Vec::new();
    let mut from = 0usize;
    while let Some(rel) = memchr::memchr(b'(', &bytes[from..]) {
        let open = from + rel;
        from = open + 1;
        if is_url_call(bytes, open)
            && let Some(close) = find_closing_paren(bytes, open)
        {
            out.push((open + 1, close));
            from = close + 1;
        }
    }
    out
}

/// Returns `true` if the `(` at `open` is preceded by a standalone `url`
/// (not `myurl`, `-url` or `_url`).
fn is_url_call(bytes: &[u8], open: usize) -> bool {
    let Some(name_start) = open.checked_sub(URL_FUNCTION_NAME.len()) else {
        return false;
    };
    bytes[name_start..open].eq_ignore_ascii_case(URL_FUNCTION_NAME)
        && name_start
            .checked_sub(1)
            .is_none_or(|before| !is_ident_byte(bytes[before]))
}

/// Returns `(start, end)` byte ranges (relative to `params`) of media feature
/// names inside top-level `(...)` groups.
#[must_use]
pub fn media_feature_names(params: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    for_each_media_group(params, |offset, top| {
        for (idx, token) in top.iter().enumerate() {
            if is_media_feature_name(top, idx) {
                out.push((
                    offset + to_usize(token.span.start),
                    offset + to_usize(token.span.end),
                ));
            }
        }
    });
    out
}

fn is_range_operator(token: &ValueToken<'_>) -> bool {
    token.kind == ValueTokenKind::Other && matches!(token.raw, "<" | ">" | "=")
}

/// Calls `f(offset, tokens)` for each top-level `(...)` group that does not
/// follow an identifier, where `offset` is the index of the first byte inside
/// the parentheses and `tokens` are the tokens outside nested functions.
/// Stops at the first unclosed group.
fn for_each_media_group<'a>(params: &'a str, mut f: impl FnMut(usize, &[ValueToken<'a>])) {
    let bytes = params.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] != b'(' || (i > 0 && is_ident_byte(bytes[i - 1])) {
            i += 1;
            continue;
        }
        let Some(close) = find_closing_paren(bytes, i) else {
            break;
        };
        let top = top_level_tokens(&params[i + 1..close]);
        f(i + 1, &top);
        i = close + 1;
    }
}

/// Tokenizes `inner` and drops everything inside nested function calls (the
/// function token itself is kept).
fn top_level_tokens(inner: &str) -> Vec<ValueToken<'_>> {
    let tokens = tokenize_value(
        inner,
        oxc_css_parser::Span {
            start: 0,
            end: to_span_end(inner.len()),
        },
    );
    let mut top = Vec::new();
    let mut nested = 0usize;
    for token in tokens {
        match token.kind {
            ValueTokenKind::Function => {
                if nested == 0 {
                    top.push(token);
                }
                nested += 1;
            }
            ValueTokenKind::CloseParen => nested = nested.saturating_sub(1),
            _ if nested == 0 => top.push(token),
            _ => {}
        }
    }
    top
}

fn is_media_feature_name(top: &[ValueToken<'_>], idx: usize) -> bool {
    let token = &top[idx];
    if token.kind != ValueTokenKind::Ident {
        return false;
    }
    if token.raw.starts_with("--") || token.raw.starts_with(['$', '@', '#']) {
        return false;
    }
    let prev = idx.checked_sub(1).map(|p| &top[p]);
    let next = top.get(idx + 1);
    let prev_range = prev.is_some_and(is_range_operator);
    let next_range = next.is_some_and(is_range_operator);
    let colon_form = prev.is_none() && next.is_some_and(|t| t.kind == ValueTokenKind::Colon);
    let boolean_form = prev.is_none() && next.is_none();
    prev_range || next_range || colon_form || boolean_form
}

/// Tokens in one media feature group, with byte offsets relative to the media
/// parameters and exclusive range ends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaFeatureGroup {
    /// Start of the feature name.
    pub name_start: usize,
    /// Exclusive end of the feature name.
    pub name_end: usize,
    /// `(start, end, unit_start)` for each dimension, where `unit_start` is the
    /// first byte after the numeric prefix.
    pub dimensions: Vec<(usize, usize, usize)>,
    /// `(start, end)` for identifiers other than the feature name, numbers,
    /// percentages, and dimensions. Dimensions appear in both lists.
    pub values: Vec<(usize, usize)>,
}

/// Finds feature groups in the raw media query parameters, without `@media` or its block.
///
/// Returns one entry per recognized parenthesized group, in source order. Each
/// entry uses the first name candidate in boolean, colon, or range form. Groups
/// without a candidate are skipped, as are tokens inside function arguments.
#[must_use]
pub fn media_feature_groups(params: &str) -> Vec<MediaFeatureGroup> {
    let mut out = Vec::new();
    for_each_media_group(params, |offset, top| {
        let Some(name_index) = (0..top.len()).find(|&idx| is_media_feature_name(top, idx)) else {
            return;
        };
        let mut dimensions = Vec::new();
        let mut values = Vec::new();
        for (idx, token) in top.iter().enumerate() {
            if idx == name_index {
                continue;
            }
            let start = offset + to_usize(token.span.start);
            let end = offset + to_usize(token.span.end);
            match token.kind {
                ValueTokenKind::Dimension { num_len } => {
                    dimensions.push((start, end, start + num_len));
                    values.push((start, end));
                }
                ValueTokenKind::Ident | ValueTokenKind::Number | ValueTokenKind::Percentage => {
                    values.push((start, end));
                }
                _ => {}
            }
        }
        let name_token = &top[name_index];
        out.push(MediaFeatureGroup {
            name_start: offset + to_usize(name_token.span.start),
            name_end: offset + to_usize(name_token.span.end),
            dimensions,
            values,
        });
    });
    out
}

/// Returns `(start, end, normalized_value)` for each combinator in `selector`,
/// skipping parenthesized arguments, attribute blocks, and slash-delimited combinators.
/// The range covers only the operator or whitespace run. A descendant combinator
/// is normalized to one ASCII space.
#[must_use]
#[cfg(test)]
pub fn selector_combinators(selector: &str) -> Vec<(usize, usize, String)> {
    let bytes = selector.as_bytes();
    let len = bytes.len();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < len {
        if let Some(next) = skip_selector_inert(bytes, i) {
            i = next;
            continue;
        }
        let b = bytes[i];
        if b == b'/' {
            if let Some(close) = selector[i + 1..].find('/') {
                i = i + 1 + close + 1;
            } else {
                i += 1;
            }
            continue;
        }
        if matches!(b, b'>' | b'+' | b'~') {
            out.push((i, i + 1, char::from(b).to_string()));
            i += 1;
            continue;
        }
        if b == b'|' && bytes.get(i + 1) == Some(&b'|') {
            out.push((i, i + 2, "||".to_owned()));
            i += 2;
            continue;
        }
        if b.is_ascii_whitespace() {
            let start = i;
            while i < len && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            if is_descendant_combinator(selector, start, i) {
                out.push((start, i, " ".to_owned()));
            }
            continue;
        }
        i += 1;
    }
    out
}

/// A whitespace run is a descendant combinator when it has a non-whitespace
/// byte on both sides and neither neighbour is an operator, slash or paren
/// that already acts as a separator.
#[cfg(test)]
fn is_descendant_combinator(selector: &str, start: usize, end: usize) -> bool {
    let prev = selector[..start]
        .bytes()
        .rev()
        .find(|c| !c.is_ascii_whitespace());
    let next = selector[end..].bytes().find(|c| !c.is_ascii_whitespace());
    let prev_blocks = prev.is_some_and(|c| matches!(c, b'>' | b'+' | b'~' | b'|' | b'/' | b'('));
    let next_blocks = next.is_some_and(|c| matches!(c, b'>' | b'+' | b'~' | b'|' | b'/' | b')'));
    prev.is_some() && next.is_some() && !prev_blocks && !next_blocks
}

/// Returns `(value_start, value_end, name_start, name_end, is_element)` for each
/// pseudo selector outside parentheses and attribute blocks. `value` includes
/// the leading colon(s) but excludes arguments; `name` excludes the colons.
/// `is_element` is true only for `::`, not for legacy single-colon spellings.
#[must_use]
pub fn selector_pseudos(selector: &str) -> Vec<(usize, usize, usize, usize, bool)> {
    let bytes = selector.as_bytes();
    let len = bytes.len();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < len {
        if let Some(next) = skip_selector_inert(bytes, i) {
            i = next;
            continue;
        }
        if bytes[i] == b':' {
            let is_element = bytes.get(i + 1) == Some(&b':');
            let name_start = i + 1 + usize::from(is_element);
            let name_end = pseudo_name_end(bytes, name_start);
            if name_end > name_start {
                out.push((i, name_end, name_start, name_end, is_element));
                i = name_end;
            } else {
                i = name_start;
            }
            continue;
        }
        i += 1;
    }
    out
}

/// Returns the end of the pseudo name starting at `from`: identifier bytes and
/// two-byte backslash escapes.
fn pseudo_name_end(bytes: &[u8], from: usize) -> usize {
    let len = bytes.len();
    let mut j = from;
    while j < len {
        let c = bytes[j];
        if c == b'\\' {
            j = (j + 2).min(len);
        } else if is_ident_byte(c) {
            j += 1;
        } else {
            break;
        }
    }
    j
}

#[cfg(test)]
mod tests {
    use super::*;

    type Group = (
        usize,
        usize,
        Vec<(usize, usize, usize)>,
        Vec<(usize, usize)>,
    );
    type Combo<'a> = (usize, usize, &'a str);
    type Pseudo = (usize, usize, usize, usize, bool);

    fn check(f: fn(&str) -> bool, cases: &[(&str, bool)]) {
        for &(input, want) in cases {
            assert_eq!(f(input), want, "{input:?}");
        }
    }

    fn groups(params: &str) -> Vec<Group> {
        media_feature_groups(params)
            .into_iter()
            .map(|g| (g.name_start, g.name_end, g.dimensions, g.values))
            .collect()
    }

    fn combos(v: &[Combo]) -> Vec<(usize, usize, String)> {
        v.iter().map(|&(s, e, c)| (s, e, c.to_owned())).collect()
    }

    #[test]
    fn has_interpolation_upstream() {
        check(
            has_interpolation,
            &[
                ("(min-width#{$value}: 10px)", true),
                ("(@{value}min-width : 10px)", true),
                ("#{$Attr}-color", true),
                ("@{Attr}-color", true),
                ("#{50% - $n}", true),
                (".n-#{$n}", true),
                (":n-#{$n}", true),
                (".n-@{n}", true),
                ("(min-width: 10px)", false),
                (".a{}", false),
                ("$sass-variable + 'foo'", false),
                ("10px", false),
                ("@less-variable + 'foo'", false),
                ("${value}", true),
                ("${\nvalue\n}", true),
            ],
        );
    }

    #[test]
    fn has_flavored_interpolation() {
        check(
            has_less_interpolation,
            &[
                ("@{a}", true),
                ("x-@{a}-y", true),
                ("@{}", false),
                ("#{a}", false),
                ("@a", false),
            ],
        );
        check(
            has_scss_interpolation,
            &[
                ("#{$a}", true),
                (".n-#{$n}", true),
                ("#{}", false),
                ("@{a}", false),
                ("#a", false),
            ],
        );
        check(
            has_psv_interpolation,
            &[
                ("$(a)", true),
                ("x$(a)y", true),
                ("$()", false),
                ("$a", false),
                ("(a)", false),
            ],
        );
        check(
            has_tpl_interpolation,
            &[
                ("{a}", true),
                ("${a}", true),
                ("{\na}", true),
                ("{}", false),
                ("{a", false),
                ("", false),
            ],
        );
    }

    /// The closing delimiter is searched one byte after the opener, so a `}`
    /// right after `{` does not count but a second `}` does. Stylelint does not
    /// behave this way; the test pins the current behaviour.
    #[test]
    fn a_closing_delimiter_right_after_the_opener_is_skipped() {
        check(
            has_tpl_interpolation,
            &[("{}", false), ("{}}", true), (".a{}}", true)],
        );
        check(has_less_interpolation, &[("@{}", false), ("@{}}", true)]);
        check(has_psv_interpolation, &[("$()", false), ("$())", true)]);
    }

    #[test]
    fn blur_interpolation_upstream() {
        let cases = [
            ("#{$selector}", " ", " $selector "),
            ("#{$selector}", "`", "`$selector`"),
            ("#{$selector * 10px}", " ", " $selector * 10px "),
            (
                "#{$font-size}/#{$line-height}",
                " ",
                " $font-size / $line-height ",
            ),
            ("url(#{$selector * 10px})", " ", "url( $selector * 10px )"),
            ("calc(#{$selector} * 2)", " ", "calc( $selector  * 2)"),
            (
                "filter: progid:DXImageTransform.Microsoft.gradient(enabled='false', startColorstr='#{ie-hex-str($green)}', endColorstr='#{ie-hex-str($translucent-red)}');",
                " ",
                "filter: progid:DXImageTransform.Microsoft.gradient(enabled='false', startColorstr=' ie-hex-str($green) ', endColorstr=' ie-hex-str($translucent-red) ');",
            ),
            ("\"I ate #{5 + 10} pies!\"", " ", "\"I ate  5 + 10  pies!\""),
            ("@{variable}", " ", " variable "),
        ];
        for (input, rep, want) in cases {
            assert_eq!(blur_interpolation(input, rep), want, "{input:?}");
        }
    }

    #[test]
    fn is_scss_variable_upstream() {
        check(
            is_scss_variable,
            &[
                ("$sass-variable", true),
                ("namespace.$sass-variable", true),
                ("#{$Attr}-color", false),
                ("top", false),
                ("border-top-left-radius", false),
                ("-webkit-appearance", false),
                ("--custom-property", false),
                ("@var", false),
                ("transform+", false),
                ("transform+_", false),
            ],
        );
    }

    #[test]
    fn is_custom_property_upstream() {
        check(
            is_custom_property,
            &[
                ("--custom-property", true),
                ("border-top-left-radius", false),
                ("-webkit-appearance", false),
                ("$sass-variable", false),
                ("@less-variable", false),
                ("var(--something)", false),
                ("var(  --something  )", false),
            ],
        );
    }

    #[test]
    fn is_custom_function_upstream() {
        check(
            is_custom_function,
            &[
                ("--custom-function", true),
                ("calc", false),
                ("$sass-variable", false),
                ("@less-variable", false),
                ("var(--something)", false),
                ("var(  --something  )", false),
            ],
        );
    }

    #[test]
    fn is_custom_media_query_upstream() {
        check(
            is_custom_media_query,
            &[
                ("--custom-media-query", true),
                ("border-top-left-radius", false),
                ("-webkit-appearance", false),
                ("$sass-variable", false),
                ("@less-variable", false),
                ("var(--something)", false),
                ("var(  --something  )", false),
            ],
        );
    }

    #[test]
    fn is_custom_selector_upstream() {
        check(
            is_custom_selector,
            &[
                (":--custom-selector", true),
                ("a", false),
                ("#div", false),
                (":hover", false),
                (":before", false),
                ("::before", false),
            ],
        );
    }

    #[test]
    fn is_variable_upstream() {
        check(
            is_variable,
            &[
                ("var(--something)", true),
                ("vAr(--something)", true),
                ("VAR(--something)", true),
                ("var(  --something  )", true),
                ("initial", false),
                ("currentColor", false),
                ("-webkit-appearance", false),
                ("--custom-property", false),
                ("$sass-variable", false),
                ("@less-variable", false),
            ],
        );
    }

    #[test]
    fn is_variable_never_splits_a_character() {
        // Byte 4 falls inside a multi-byte character in each of these; slicing
        // the `str` there used to panic.
        check(
            is_variable,
            &[
                ("abcé", false),
                ("€€", false),
                ("va€r", false),
                ("var(é", true),
                ("var", false),
                ("", false),
            ],
        );
    }

    #[test]
    fn is_url_function_upstream() {
        check(
            is_url_function,
            &[
                ("calc", false),
                ("rem", false),
                ("var", false),
                ("round", false),
                ("URL", true),
                ("url", true),
            ],
        );
    }

    #[test]
    fn is_var_function_cases() {
        check(
            is_var_function,
            &[
                ("var", true),
                ("VAR", true),
                ("vAr", true),
                ("variable", false),
                ("--var", false),
                ("var(", false),
                ("", false),
            ],
        );
    }

    #[test]
    fn is_standard_syntax_property_upstream() {
        check(
            is_standard_syntax_property,
            &[
                ("top", true),
                ("--custom-property", true),
                ("border-top-left-radius", true),
                ("-webkit-appearance", true),
                ("$sass-variable", false),
                ("namespace.$sass-variable", false),
                ("#{$Attr}-color", false),
                ("@{Attr}-color", false),
                ("transform+", false),
                ("transform+_", false),
            ],
        );
    }

    #[test]
    fn is_standard_syntax_value_upstream() {
        check(
            is_standard_syntax_value,
            &[
                ("initial", true),
                ("currentColor", true),
                ("10px", true),
                ("45deg", true),
                ("$sass-variable", false),
                ("namespace.$sass-variable", false),
                ("-$sass-variable", false),
                ("+$sass-variable", false),
                ("@less-variable", false),
                ("-@less-variable", false),
                ("#{$var}", false),
                ("-#{$var}", false),
                ("@{var}", false),
                ("__MSG_@@bidi_dir__", false),
                ("__msg_@@bidi_dir__", true),
            ],
        );
    }

    #[test]
    fn is_standard_syntax_value_rejects_module_calls_and_placeholders() {
        check(
            is_standard_syntax_value,
            &[
                ("math.div(1, 2)", false),
                ("map.get($m, k)", false),
                ("a-b_c.fn(1)", false),
                (".fn(1)", true),
                ("a.1(2)", true),
                ("a.b", true),
                ("__MSG_name__", false),
                ("__MSG_two words__", true),
                ("__MSG____", true),
                ("__MSG_", true),
            ],
        );
    }

    #[test]
    fn is_standard_syntax_combinator_upstream() {
        check(
            is_standard_syntax_combinator,
            &[
                (" ", true),
                ("\t", true),
                ("\n", true),
                (" >> ", true),
                (" > ", true),
                (" + ", true),
                (" ~ ", true),
                (" /for/ ", false),
                (" /fOr/ ", false),
                (" /FOR/ ", false),
            ],
        );
    }

    #[test]
    fn is_standard_syntax_function_upstream() {
        check(
            is_standard_syntax_function,
            &[
                ("calc", true),
                ("url", true),
                ("", false),
                ("#{darken", false),
                ("${", false),
                ("`calc", false),
            ],
        );
    }

    #[test]
    fn is_standard_syntax_hex_color_upstream() {
        check(
            is_standard_syntax_hex_color,
            &[("#000000", true), ("#prop[someprop]", false)],
        );
    }

    #[test]
    fn is_standard_syntax_keyframes_name_upstream() {
        check(
            is_standard_syntax_keyframes_name,
            &[
                ("slidein", true),
                ("slide-in", true),
                ("slide_in", true),
                ("frame-#{$name}", false),
                ("#{$name}-frame", false),
                ("'frame-#{$name}'", false),
                ("'#{$name}-frame'", false),
                ("\"frame-#{$name}\"", false),
                ("\"#{$name}-frame\"", false),
                ("frame-@{name}", false),
                ("@{name}-frame", false),
                ("'frame-@{name}'", false),
                ("'@{name}-frame'", false),
                ("\"frame-@{name}\"", false),
                ("\"@{name}-frame\"", false),
            ],
        );
    }

    #[test]
    fn is_standard_syntax_selector_upstream() {
        check(
            is_standard_syntax_selector,
            &[
                ("a", true),
                (".a", true),
                ("[a=a]", true),
                ("*", true),
                ("a:last-child", true),
                ("a:not(.b)", true),
                ("a::after", true),
                ("a.b", true),
                ("a > b", true),
                ("a, b", true),
                ("#{50% - $n}", false),
                (".n-#{$n}", false),
                (":n-#{$n}", false),
                ("%foo", false),
                (".a { .b }", false),
                (".a { &:hover }", false),
                (".n-@{n}", false),
                (".a:extend(.a)", false),
                (".a:extend(.a all)", false),
                ("a { &:extend(.a all) }", false),
                (".foo()", false),
                (".foo(@a)", false),
                (".foo(@a: 5px)", false),
                ("a\n// comment\nb", false),
                ("a\n//comment\nb", false),
                ("<% COLORS.each do |color| %>\na", false),
                ("<% eng %>\na", false),
            ],
        );
    }

    /// Stylelint rejects a Less mixin call followed by more selector parts; this
    /// implementation accepts them. The test pins the current behaviour.
    #[test]
    fn a_less_mixin_call_followed_by_more_selector_parts_is_standard() {
        for s in [
            ".foo().bar",
            ".foo(@a, @b).bar",
            ".foo()#bar",
            ".foo() bar",
            ".foo() + bar",
            ".foo() > bar",
            ".foo() ~ bar",
            ".foo()[bar]",
            ".foo()[bar='baz']",
        ] {
            assert!(is_standard_syntax_selector(s), "{s:?}");
        }
    }

    #[test]
    fn line_comments_are_found_only_outside_strings_attributes_and_comments() {
        check(
            has_line_comment,
            &[
                ("", false),
                ("a", false),
                ("a / b", false),
                ("a/", false),
                ("a // b", true),
                ("a//b", true),
                ("a\n// c\nb", true),
                ("a /* // */ b", false),
                ("a /* x */ // y", true),
                ("a[href='//x']", false),
                ("a[href=\"http://x\"]", false),
                ("a[href=\"//x\"] // c", true),
                ("a:contains('//')", false),
                ("/*", false),
                ("a[b='//", false),
                ("'//", false),
            ],
        );
    }

    #[test]
    fn a_double_slash_in_an_attribute_value_keeps_a_selector_standard() {
        check(
            is_standard_syntax_selector,
            &[
                ("a[href^=\"http://\"]", true),
                ("a[href^='//cdn']", true),
                ("a // trailing", false),
                ("a[href=\"//x\"] // trailing", false),
            ],
        );
    }

    #[test]
    fn is_standard_syntax_url_upstream() {
        check(
            is_standard_syntax_url,
            &[
                ("", true),
                ("some/path/to/file.png", true),
                ("'some/path/to/file.png'", true),
                ("\"some/path/to/file.png\"", true),
                ("/some/path/to/file.png", true),
                ("//www.domain.com/file.jpg", true),
                ("./some/path/to/file.png", true),
                ("../some/path/to/file.png", true),
                ("https://www.domain.com:8080/file.jpg", true),
                (
                    "data:image/gif;base64,R0lGODlhEAAQAMQAAORHHOVSKudfOulrSOp3WOyDZu6QdvCchPGolfO0o/XBs/fNwfjZ0frl3/zy7////wAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAACH5BAkAABAALAAAAAAQABAAAAVVICSOZGlCQAosJ6mu7fiyZeKqNKToQGDsM8hBADgUXoGAiqhSvp5QAnQKGIgUhwFUYLCVDFCrKUE1lBavAViFIDlTImbKC5Gm2hB0SlBCBMQiB0UjIQA7",
                    true,
                ),
                ("http://domain.com:8080/path/to$to/file$2x.ext?$1=$2", true),
                (
                    "'http://domain.com:8080/path$path/to$to/$file$2x.ext?$1$2=$1$2'",
                    true,
                ),
                (
                    "\"http://domain.com:8080/path$path/to$to/$file$2x.ext?$1$2=$1$2\"",
                    true,
                ),
                ("http://domain.com:8080/path/to@to/file@2x.ext?@1=@2", true),
                (
                    "'http://domain.com:8080/path$path/to@to/$file@2x.ext?@1$2=$1@2'",
                    true,
                ),
                (
                    "\"http://domain.com:8080/path$path/to@to/$file@2x.ext?@1$2=$1@2\"",
                    true,
                ),
                ("\"$url/path\"", true),
                ("\"some/$url/path\"", true),
                ("\"some/$url\"", true),
                ("\"@url/path\"", true),
                ("\"some/@url/path\"", true),
                ("\"some/@url\"", true),
                ("@url/path", true),
                ("some/@url/path", true),
                ("some/@url", true),
                ("@{less-variable}", false),
                ("@{less-variable}/path", false),
                ("some/@{less-variable}/path", false),
                ("some/@{less-variable}", false),
                ("#{$sass-variable}-color/images/bg.png", false),
                ("images/#{$sass-variable}-color/bg.png", false),
                ("images/#{$sass-variable}.png", false),
                ("'#{$sass-variable}-color/images/bg.png'", false),
                ("'images/#{$sass-variable}-color/bg.png'", false),
                ("'images/#{$sass-variable}'", false),
                ("\"#{$sass-variable}-color/images/bg.png\"", false),
                ("\"images/#{$sass-variable}-color/bg.png\"", false),
                ("\"images/#{$sass-variable}\"", false),
                ("$sass-variable", false),
                ("$sass-variable + 'foo'", false),
                ("$sass-variable + \"foo\"", false),
                ("$sass-variable+'foo'", false),
                ("$sass-variable + foo", false),
                ("$sass-variable + 'foo@bar'", false),
                ("$sass-variable + 'foo#bar'", false),
                ("$sass-variable + 'foo?bar'", false),
                ("$sass-variable + 'foo?bar#qux'", false),
                ("test + $sass-variable + foo", false),
                ("#{$sass-variable + foo}", false),
                ("\"#{$sass-variable + foo}\"", false),
                ("@less-variable", false),
                ("\"@{less-variable}\"", false),
                ("\"~@{less-variable}\"", false),
                ("'@{less-variable}-color/images/bg.png'", false),
                ("'images/@{less-variable}-color/bg.png'", false),
                ("'images/@{less-variable}'", false),
                ("\"@{less-variable}-color/images/bg.png\"", false),
                ("\"images/@{less-variable}-color/bg.png\"", false),
                ("\"images/@{less-variable}\"", false),
            ],
        );
    }

    #[test]
    fn is_numbery_upstream() {
        check(
            is_numbery,
            &[
                ("1", true),
                ("21 ", true),
                (" 212", true),
                ("232 ", true),
                ("", false),
                (" ", false),
                ("a", false),
                ("0", true),
                ("-1", true),
                ("0.1", true),
                ("-0.1", true),
                ("NaN", false),
            ],
        );
    }

    #[test]
    fn is_valid_hex_upstream() {
        check(
            is_valid_hex,
            &[
                ("#333", true),
                ("#a3b", true),
                ("#333a", true),
                ("#333afe", true),
                ("#333afeaa", true),
                ("a", false),
                ("aaa", false),
                ("$aaa", false),
                ("@aaa", false),
                ("var(aaa)", false),
                ("#z1", false),
                ("#00000", false),
                ("#000000000", false),
                ("#33z", false),
            ],
        );
    }

    #[test]
    fn is_valid_identifier_upstream() {
        check(
            is_valid_identifier,
            &[
                ("foo", true),
                ("foo1", true),
                ("1", false),
                ("-1", false),
                ("--foo", true),
                ("has a space", false),
                ("", false),
                (" ", false),
                ("foö", false),
                ("\\26 B", true),
                ("\\000026B", true),
                ("te'st", false),
                ("te\"st", false),
                ("te\\'st", true),
                ("te\\\"st", true),
                ("te\\'s\\'t", true),
                ("te\\\"s\\\"t", true),
            ],
        );
    }

    #[test]
    fn is_valid_identifier_edge_cases() {
        check(
            is_valid_identifier,
            &[
                // A lone hyphen passes: nothing follows it.
                ("-", true),
                // An identifier made only of an escape is valid.
                ("\\26", true),
                // At most six hex digits belong to one escape.
                ("\\123456", true),
                ("\\1234567", false),
                // `\r\n` after a hex escape is one terminator.
                ("\\26\r\nB", true),
                // A backslash before a line break, or at the end, is not an escape.
                ("a\\\nb", false),
                ("a\\", false),
            ],
        );
    }

    #[test]
    fn get_scheme_from_url_upstream() {
        let cases = [
            ("", None),
            (":", None),
            ("://", None),
            ("./file.jpg", None),
            ("/path/to/file.jpg", None),
            ("//www.example.com/file.jpg", None),
            ("http://www.example.com/file.jpg", Some("http")),
            ("HTTPS://www.example.com/file.jpg", Some("https")),
            (
                "data:image/gif;base64,R0lGODlhAQABAIAAAAUEBAAAACwAAAAAAQABAAACAkQBADs=",
                Some("data"),
            ),
        ];
        for (input, want) in cases {
            assert_eq!(get_scheme_from_url(input).as_deref(), want, "{input:?}");
        }
    }

    #[test]
    fn get_scheme_from_url_requires_a_host_for_authority_schemes() {
        let cases = [
            ("http://", None),
            ("http:///x", None),
            ("http://:80", None),
            ("ws://h", Some("ws")),
            ("FTP://h", Some("ftp")),
            ("custom://", Some("custom")),
            ("data://", Some("data")),
            ("1http://h", None),
            ("ht tp://h", None),
            ("a+b-c.d://x", Some("a+b-c.d")),
        ];
        for (input, want) in cases {
            assert_eq!(get_scheme_from_url(input).as_deref(), want, "{input:?}");
        }
    }

    #[test]
    fn get_dimension_upstream() {
        let valid = [
            ("1.1s", "1.1", "s"),
            ("1.1000s", "1.1000", "s"),
            ("1.1S", "1.1", "S"),
            ("+1.1s", "+1.1", "s"),
            ("+1.1000s", "+1.1000", "s"),
            ("-1.1s", "-1.1", "s"),
            ("-1.1000s", "-1.1000", "s"),
            ("1.1e10s", "1.1e10", "s"),
            ("+1.1e10s", "+1.1e10", "s"),
            ("-1.1e10s", "-1.1e10", "s"),
            ("1.1e+10s", "1.1e+10", "s"),
            ("1.1e-10s", "1.1e-10", "s"),
            ("+1.1e+10s", "+1.1e+10", "s"),
            ("+1.1e-10s", "+1.1e-10", "s"),
            ("-1.1e-10s", "-1.1e-10", "s"),
            ("-1.1e+10s", "-1.1e+10", "s"),
            ("1px", "1", "px"),
            ("1pX", "1", "pX"),
            ("1PX", "1", "PX"),
            ("+1px", "+1", "px"),
            ("-1px", "-1", "px"),
            ("1e1px", "1e1", "px"),
            ("+1e1px", "+1e1", "px"),
            ("-1e1px", "-1e1", "px"),
            ("1e-1px", "1e-1", "px"),
            ("1e+1px", "1e+1", "px"),
            ("+1e+1px", "+1e+1", "px"),
            ("+1e-1px", "+1e-1", "px"),
            ("-1e-1px", "-1e-1", "px"),
            ("-1e+1px", "-1e+1", "px"),
            (".1s", ".1", "s"),
            ("+.1s", "+.1", "s"),
            ("-.1s", "-.1", "s"),
            ("+.1000s", "+.1000", "s"),
            ("-.1000s", "-.1000", "s"),
            (".1e1s", ".1e1", "s"),
            ("+.1e1s", "+.1e1", "s"),
            ("-.1e1s", "-.1e1", "s"),
            (".1e-1s", ".1e-1", "s"),
            (".1e+1s", ".1e+1", "s"),
            ("+.1e+1s", "+.1e+1", "s"),
            ("+.1e-1s", "+.1e-1", "s"),
            ("-.1e-1s", "-.1e-1", "s"),
            ("-.1e+1s", "-.1e+1", "s"),
            ("100%", "100", "%"),
            ("100", "100", ""),
            ("0\\0", "0", ""),
            ("10px\\9", "10", "px"),
            ("6e-2px", "6e-2", "px"),
            (".0", ".0", ""),
            ("+.0", "+.0", ""),
            ("-.0", "-.0", ""),
            (".0e1", ".0e1", ""),
            ("+.0e1", "+.0e1", ""),
            ("-.0e1", "-.0e1", ""),
        ];
        for (input, number, unit) in valid {
            assert_eq!(
                get_dimension(input),
                Some((number.to_owned(), unit.to_owned())),
                "{input:?}"
            );
        }
        let invalid = [
            "",
            "#fff",
            "#000",
            "#zzzzzz",
            "#F",
            "#PX",
            "\"100\"",
            "\"100px\"",
            " ",
            "/",
            "+",
            "word",
            "px",
            "url()",
            "url()px",
            "$variable",
            "${$variable}",
            "${$variable}px",
            "@variable",
            "e1",
            "wordPX",
            "..0",
        ];
        for input in invalid {
            assert_eq!(get_dimension(input), None, "{input:?}");
        }
    }

    /// A dangling `.` or exponent marker is not part of the number; it lands in
    /// the unit. The test pins the current behaviour.
    #[test]
    fn get_dimension_keeps_a_dangling_dot_or_exponent_in_the_unit() {
        let cases = [
            ("1.", "1", "."),
            ("1e", "1", "e"),
            ("1e+", "1", "e+"),
            ("1.e3", "1", ".e3"),
            ("1.1.1", "1.1", ".1"),
        ];
        for (input, number, unit) in cases {
            assert_eq!(
                get_dimension(input),
                Some((number.to_owned(), unit.to_owned())),
                "{input:?}"
            );
        }
    }

    #[test]
    fn url_arguments_ranges() {
        let cases: [(&str, Vec<(usize, usize)>); 11] = [
            ("", vec![]),
            ("url(a.png)", vec![(4, 9)]),
            ("URL( 'a)b' )", vec![(4, 11)]),
            ("url(\"a\\\")\")", vec![(4, 10)]),
            ("url(a) , url(b)", vec![(4, 5), (13, 14)]),
            ("image-set(url(a))", vec![(14, 15)]),
            ("url(a(b)c)", vec![(4, 9)]),
            ("url()", vec![(4, 4)]),
            ("myurl(a) -url(b) _url(c)", vec![]),
            ("url(a", vec![]),
            ("url", vec![]),
        ];
        for (input, want) in cases {
            assert_eq!(url_arguments(input), want, "{input:?}");
        }
    }

    #[test]
    fn media_feature_names_ranges() {
        let cases: [(&str, Vec<(usize, usize)>); 11] = [
            ("", vec![]),
            ("screen", vec![]),
            ("screen and (min-width: 100px)", vec![(12, 21)]),
            ("(color)", vec![(1, 6)]),
            ("(100px < width <= 900px)", vec![(9, 14)]),
            (
                "not all and (monochrome), (min-resolution: 2dppx)",
                vec![(13, 23), (27, 41)],
            ),
            ("(min-width: calc(1px + 2px))", vec![(1, 10)]),
            ("(width: 'a)b')", vec![(1, 6)]),
            ("(--custom: 1px) and ($var) and (@less)", vec![]),
            ("foo(bar)", vec![]),
            ("(width", vec![]),
        ];
        for (input, want) in cases {
            assert_eq!(media_feature_names(input), want, "{input:?}");
        }
    }

    #[test]
    fn media_feature_groups_ranges() {
        assert!(groups("").is_empty());
        assert!(groups("screen").is_empty());
        assert!(groups("(--foo: 1px)").is_empty());
        assert!(groups("(width").is_empty());
        assert_eq!(
            groups("(min-width: 100px)"),
            vec![(1, 10, vec![(12, 17, 15)], vec![(12, 17)])]
        );
        assert_eq!(
            groups("(orientation: landscape)"),
            vec![(1, 12, vec![], vec![(14, 23)])]
        );
        assert_eq!(
            groups("(400px <= width <= 700px)"),
            vec![(
                10,
                15,
                vec![(1, 6, 4), (19, 24, 22)],
                vec![(1, 6), (19, 24)]
            )]
        );
        assert_eq!(
            groups("(aspect-ratio: 16/9)"),
            vec![(1, 13, vec![], vec![(15, 17), (18, 19)])]
        );
        assert_eq!(
            groups("(min-width: 50%)"),
            vec![(1, 10, vec![], vec![(12, 15)])]
        );
        assert_eq!(
            groups("(min-resolution: 2dppx) and (color)"),
            vec![
                (1, 15, vec![(17, 22, 18)], vec![(17, 22)]),
                (29, 34, vec![], vec![])
            ]
        );
        assert_eq!(
            groups("(min-width: calc(1px + 2px))"),
            vec![(1, 10, vec![], vec![])]
        );
    }

    #[test]
    fn selector_combinators_ranges() {
        let cases: [(&str, Vec<Combo>); 14] = [
            ("", vec![]),
            ("a", vec![]),
            (" a ", vec![]),
            ("a b", vec![(1, 2, " ")]),
            ("a\n\tb", vec![(1, 3, " ")]),
            ("a > b", vec![(2, 3, ">")]),
            ("a+b~c", vec![(1, 2, "+"), (3, 4, "~")]),
            ("a || b", vec![(2, 4, "||")]),
            ("a /deep/ b", vec![]),
            ("a:not(b > c) d", vec![(12, 13, " ")]),
            ("[a~=b] c", vec![(6, 7, " ")]),
            ("[a=\"x > y\"]", vec![]),
            ("a/* > */b", vec![]),
            ("a:is(b, c)+d", vec![(10, 11, "+")]),
        ];
        for (input, want) in cases {
            assert_eq!(selector_combinators(input), combos(&want), "{input:?}");
        }
    }

    #[test]
    fn selector_pseudos_ranges() {
        let cases: [(&str, Vec<Pseudo>); 11] = [
            ("", vec![]),
            ("a", vec![]),
            ("a:hover", vec![(1, 7, 2, 7, false)]),
            ("a::before", vec![(1, 9, 3, 9, true)]),
            ("a:not(:hover)", vec![(1, 5, 2, 5, false)]),
            (
                "a:nth-child(2n+1)::after",
                vec![(1, 11, 2, 11, false), (17, 24, 19, 24, true)],
            ),
            (":hov\\:er", vec![(0, 8, 1, 8, false)]),
            ("[href=':x']:focus", vec![(11, 17, 12, 17, false)]),
            ("a/* :hover */", vec![]),
            ("a:", vec![]),
            ("a::", vec![]),
        ];
        for (input, want) in cases {
            assert_eq!(selector_pseudos(input), want, "{input:?}");
        }
    }

    // -- robustness ---------------------------------------------------------

    /// Characters that exercise every branch of the scanners: multi-byte
    /// characters of 2 and 3 bytes, all sigils and delimiters, quotes, escapes.
    const ALPHABET: [char; 19] = [
        'a', 'é', '€', '#', '@', '{', '(', ')', '[', ']', '$', '\\', '"', '\'', '/', '*', ':', ' ',
        '-',
    ];

    const PREDICATES: [fn(&str) -> bool; 25] = [
        has_less_interpolation,
        has_scss_interpolation,
        has_psv_interpolation,
        has_tpl_interpolation,
        has_interpolation,
        has_line_comment,
        is_scss_variable,
        is_custom_property,
        is_custom_function,
        is_custom_media_query,
        is_custom_selector,
        is_variable,
        is_url_function,
        is_var_function,
        is_standard_syntax_property,
        is_standard_syntax_value,
        is_standard_syntax_combinator,
        is_standard_syntax_function,
        is_standard_syntax_hex_color,
        is_standard_syntax_keyframes_name,
        is_standard_syntax_selector,
        is_standard_syntax_url,
        is_numbery,
        is_valid_hex,
        is_valid_identifier,
    ];

    fn assert_ranges(s: &str, what: &str, ranges: impl IntoIterator<Item = (usize, usize)>) {
        for (start, end) in ranges {
            assert!(
                start <= end && s.get(start..end).is_some(),
                "{what}: invalid range {start}..{end} for {s:?}"
            );
        }
    }

    fn exercise(s: &str) {
        for predicate in PREDICATES {
            let _ = predicate(s);
        }
        let _ = blur_interpolation(s, " ");
        let _ = get_scheme_from_url(s);
        let _ = get_dimension(s);
        let _ = media_feature_names(s);
        let _ = media_feature_groups(s);
        assert_ranges(s, "url_arguments", url_arguments(s));
        assert_ranges(
            s,
            "selector_combinators",
            selector_combinators(s).into_iter().map(|(a, b, _)| (a, b)),
        );
        assert_ranges(
            s,
            "selector_pseudos",
            selector_pseudos(s)
                .into_iter()
                .flat_map(|(a, b, c, d, _)| [(a, b), (c, d)]),
        );
    }

    fn for_each_short_string(max_len: usize, mut f: impl FnMut(&str)) {
        let base = ALPHABET.len();
        let mut buf = String::new();
        for len in 0..=max_len {
            let total = (0..len).fold(1usize, |acc, _| acc * base);
            for mut n in 0..total {
                buf.clear();
                for _ in 0..len {
                    buf.push(ALPHABET[n % base]);
                    n /= base;
                }
                f(&buf);
            }
        }
    }

    /// Exhaustive over every string of up to four characters (about 137k
    /// inputs): no scanner or predicate may panic, and every range returned by
    /// a scanner must lie on character boundaries. Lower `max_len` to 3 if the
    /// debug build is too slow.
    #[test]
    fn scanners_survive_every_short_string() {
        for_each_short_string(4, |s| {
            let outcome = std::panic::catch_unwind(|| exercise(s));
            assert!(outcome.is_ok(), "panicked on {s:?}");
        });
    }
}
