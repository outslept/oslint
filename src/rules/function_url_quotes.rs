//! Requires or disallows quotes for URLs (`function-url-quotes`).
//!
//!
//! # Checked Constructs
//! 1. **At-rule parameters**: Inspects `url(...)` function calls inside at-rule
//!    preludes (`@import`, `@document`, etc.).
//! 2. **Declarations**: Inspects `url(...)` function calls inside standard CSS
//!    declaration values (`isStandardSyntaxDeclaration`).
//! 3. **Ignored constructs**:
//!    - `url(...)` calls with CSS URL modifiers (e.g., `url('foo.svg' crossorigin(anonymous))`
//!      or `url(foo.svg crossorigin(anonymous))`, via `hasUrlModifier`).
//!    - Non-standard URLs containing preprocessor variables, interpolations, or
//!      string concatenations (`$var`, `@var`, `var(...)`, `#{...}`, `@{...}`,
//!      `${...}`, `$(...)`, `$var + 'foo.css'`, `'foo.css' + $var`, via
//!      `isStandardSyntaxUrl`).
//!    - Quoted URLs in `"never"` mode whose contents cannot be tokenized as a
//!      single valid unquoted `<url-token>` (e.g., unescaped spaces, quotes, or
//!      parentheses, via `requiresQuotes`).
use crate::{
    context::LintContext,
    fix::Fix,
    rules::Rule,
    utils::{OptionMatcher, options_matches, parse_option_matchers},
};
use oxc_css_parser::{Span, ast::Stylesheet};
crate::define_stx_lint! {
    /// Require or disallow quotes for urls.
    ///
    /// Set the primary option to `"always"` or `"never"`. Use `except: ["empty"]`
    /// to invert the requirement for empty `url()` arguments.
    ///
    /// ```css
    /// a { background: url("foo.css"); } /* expected with "always" */
    /// a { background: url(foo.css); }   /* expected with "never" */
    /// ```
    "function-url-quotes", style, fix = fix, short_description = "Require or disallow quotes for urls";
    pub struct FunctionUrlQuotes {
        /// Primary mode: `"always"` or `"never"`.
        pub mode: UrlQuoteMode,
        /// Whether `except: ["empty"]` is enabled.
        pub except_empty: bool,
    }
}
/// Primary configuration mode for `function-url-quotes`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum UrlQuoteMode {
    /// Always require quotes around `url(...)` arguments.
    #[default]
    Always,
    /// Never allow quotes around `url(...)` arguments unless syntactically required.
    Never,
}
/// Formats the diagnostic message when quotes are expected around a function argument.
#[inline]
#[must_use]
fn expected_message(func_name: &str) -> String {
    format!("Expected quotes around \"{func_name}\" function argument")
}
/// Formats the diagnostic message when quotes are rejected around a function argument.
#[inline]
#[must_use]
fn rejected_message(func_name: &str) -> String {
    format!("Expected no quotes around \"{func_name}\" function argument")
}
impl FunctionUrlQuotes {
    /// Constructs the rule from primary (`"always"` | `"never"`) and optional
    /// secondary (`except: ["empty"]`) configuration.
    #[must_use]
    pub fn from_config(
        primary: &serde_json::Value,
        secondary: Option<&serde_json::Map<String, serde_json::Value>>,
    ) -> Self {
        let mode = match primary.as_str() {
            Some("never") => UrlQuoteMode::Never,
            _ => UrlQuoteMode::Always,
        };
        let except_matchers: Vec<OptionMatcher> = parse_option_matchers(secondary, "except");
        let except_empty = options_matches(&except_matchers, "empty");
        Self { mode, except_empty }
    }
    /// Scans a block or stylesheet slice for at-rule preludes and standard declarations.
    fn scan_block<'a>(&self, s: &'a str, base: u32, ctx: &mut LintContext<'a>) {
        let bytes = s.as_bytes();
        let len = bytes.len();
        let mut i = 0;

        while i < len {
            while i < len && (bytes[i].is_ascii_whitespace() || bytes[i] == b';') {
                i += 1;
            }
            if i >= len {
                break;
            }
            if bytes[i] == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
                i += 2;
                while i + 1 < len && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                    i += 1;
                }
                i = (i + 2).min(len);
                continue;
            }
            if bytes[i] == b'/' && i + 1 < len && bytes[i + 1] == b'/' {
                i += 2;
                while i < len && bytes[i] != b'\n' {
                    i += 1;
                }
                continue;
            }

            let stmt_start = i;
            let mut paren_depth = 0usize;
            let mut terminator = None;

            while i < len {
                match bytes[i] {
                    b'\\' => {
                        i = skip_escape(s, i);
                    }
                    b'"' | b'\'' => {
                        let quote = bytes[i];
                        i += 1;
                        while i < len {
                            if bytes[i] == b'\\' {
                                i = skip_escape(s, i);
                            } else if bytes[i] == quote {
                                i += 1;
                                break;
                            } else {
                                i += 1;
                            }
                        }
                    }
                    b'/' if i + 1 < len && bytes[i + 1] == b'*' => {
                        i += 2;
                        while i + 1 < len && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                            i += 1;
                        }
                        i = (i + 2).min(len);
                    }
                    b'/' if i + 1 < len && bytes[i + 1] == b'/' => {
                        i += 2;
                        while i < len && bytes[i] != b'\n' {
                            i += 1;
                        }
                    }
                    b'(' => {
                        paren_depth += 1;
                        i += 1;
                    }
                    b')' => {
                        paren_depth = paren_depth.saturating_sub(1);
                        i += 1;
                    }
                    b';' | b'{' if paren_depth == 0 => {
                        terminator = Some(bytes[i]);
                        break;
                    }
                    _ => {
                        i += 1;
                    }
                }
            }

            let head = &s[stmt_start..i];
            let head_base = base + stmt_start as u32;

            if head.starts_with('@') {
                if let Some((offset, params)) = at_rule_params_slice(head)
                    && contains_ascii_case_insensitive(params, b"url(")
                {
                    self.check_source(params, head_base + offset as u32, ctx);
                }
            } else if terminator != Some(b'{') {
                if let Some((offset, val)) = declaration_value_slice(head)
                    && contains_ascii_case_insensitive(val, b"url(")
                {
                    self.check_source(val, head_base + offset as u32, ctx);
                }
            }

            if terminator == Some(b'{') {
                let block_open = i;
                i += 1;
                let body_start = i;
                let mut brace_depth = 1usize;
                while i < len {
                    match bytes[i] {
                        b'\\' => {
                            i = skip_escape(s, i);
                        }
                        b'"' | b'\'' => {
                            let quote = bytes[i];
                            i += 1;
                            while i < len {
                                if bytes[i] == b'\\' {
                                    i = skip_escape(s, i);
                                } else if bytes[i] == quote {
                                    i += 1;
                                    break;
                                } else {
                                    i += 1;
                                }
                            }
                        }
                        b'/' if i + 1 < len && bytes[i + 1] == b'*' => {
                            i += 2;
                            while i + 1 < len && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                                i += 1;
                            }
                            i = (i + 2).min(len);
                        }
                        b'/' if i + 1 < len && bytes[i + 1] == b'/' => {
                            i += 2;
                            while i < len && bytes[i] != b'\n' {
                                i += 1;
                            }
                        }
                        b'{' => {
                            brace_depth += 1;
                            i += 1;
                        }
                        b'}' => {
                            brace_depth -= 1;
                            if brace_depth == 0 {
                                let body = &s[body_start..i];
                                if contains_ascii_case_insensitive(body, b"url(") {
                                    self.scan_block(body, base + (block_open + 1) as u32, ctx);
                                }
                                i += 1;
                                break;
                            }
                            i += 1;
                        }
                        _ => {
                            i += 1;
                        }
                    }
                }
            } else if terminator == Some(b';') {
                i += 1;
            }
        }
    }
    /// Scans `source` (starting at byte offset `base` in the document) for `url(...)`
    /// calls and reports any quote violations.
    fn check_source<'a>(&self, source: &'a str, base: u32, ctx: &mut LintContext<'a>) {
        for call in find_url_calls(source) {
            let args = &source[call.arg_start..call.arg_end];
            let left_trimmed = args.trim_start();
            let trimmed = left_trimmed.trim_end();
            if has_interpolation(trimmed) {
                continue;
            }
            let has_quotes = if trimmed.is_empty() {
                false
            } else if left_trimmed.starts_with(['\'', '"']) {
                // Verify that `trimmed` is a single string literal with no trailing
                // tokens (such as `+ $var` concatenation or `crossorigin(...)` modifier).
                if !is_single_string_literal(trimmed) {
                    continue;
                }
                true
            } else {
                // Unquoted argument: reject if it contains unescaped whitespace
                // (`hasUrlModifier`) or starts with a preprocessor/CSS variable
                // (`isStandardSyntaxUrl`).
                if has_unescaped_whitespace(trimmed) || is_non_standard_unquoted_url(trimmed) {
                    continue;
                }
                false
            };
            let mut expect_quotes = self.mode == UrlQuoteMode::Always;
            if self.except_empty && matches!(trimmed, "" | "''" | "\"\"") {
                expect_quotes = !expect_quotes;
            }
            if has_quotes && requires_quotes(trimmed) {
                continue;
            }
            if expect_quotes == has_quotes {
                continue;
            }
            let leading_ws = args.len() - left_trimmed.len();
            let report_start = base + (call.arg_start + leading_ws) as u32;
            let report_end = base + call.arg_end as u32;
            let diag_end = if report_end == report_start {
                report_start + 1
            } else {
                report_end
            };
            let diag_span = Span {
                start: report_start,
                end: diag_end,
            };
            if expect_quotes {
                let (fix_span, fix_text) = if trimmed.is_empty() {
                    (
                        Span {
                            start: base + call.open_paren as u32,
                            end: base + call.arg_end as u32,
                        },
                        "(\"\"".to_string(),
                    )
                } else {
                    (
                        Span {
                            start: report_start,
                            end: report_start + trimmed.len() as u32,
                        },
                        format!("\"{trimmed}\""),
                    )
                };
                ctx.report_with_fix(
                    Self::NAME,
                    diag_span,
                    expected_message("url"),
                    Fix::single(fix_span, fix_text),
                );
            } else {
                let unquoted = &trimmed[1..trimmed.len() - 1];
                let fix_span = Span {
                    start: report_start,
                    end: report_start + trimmed.len() as u32,
                };
                ctx.report_with_fix(
                    Self::NAME,
                    diag_span,
                    rejected_message("url"),
                    Fix::single(fix_span, unquoted),
                );
            }
        }
    }
}
impl Rule for FunctionUrlQuotes {
    fn name(&self) -> &'static str {
        Self::NAME
    }
    fn check_stylesheet<'a>(&self, _ast: &'a Stylesheet<'a>, ctx: &mut LintContext<'a>) {
        if contains_ascii_case_insensitive(ctx.source, b"url(") {
            self.scan_block(ctx.source, 0, ctx);
        }
    }
}
/// Byte offsets of a `url(...)` call within a scanned slice.
#[derive(Debug, Clone, Copy)]
struct UrlCall {
    /// Byte index of `(` in the slice.
    open_paren: usize,
    /// Byte index immediately after `(`.
    arg_start: usize,
    /// Byte index of the matching `)`.
    arg_end: usize,
}
/// Finds all `url(...)` calls (matched case-insensitively) in `s`, skipping
/// comments and string literals outside `url(...)`.
#[must_use]
fn find_url_calls(s: &str) -> Vec<UrlCall> {
    let bytes = s.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    let mut calls = Vec::new();
    while i < len {
        match bytes[i] {
            b'\\' => {
                i = skip_escape(s, i);
            }
            b'"' | b'\'' => {
                let quote = bytes[i];
                i += 1;
                while i < len {
                    if bytes[i] == b'\\' {
                        i = skip_escape(s, i);
                    } else if bytes[i] == quote {
                        i += 1;
                        break;
                    } else {
                        i += 1;
                    }
                }
            }
            b'/' if i + 1 < len && bytes[i + 1] == b'*' => {
                i += 2;
                while i + 1 < len && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                    i += 1;
                }
                i = (i + 2).min(len);
            }
            b'/' if i + 1 < len && bytes[i + 1] == b'/' => {
                i += 2;
                while i < len && bytes[i] != b'\n' {
                    i += 1;
                }
            }
            b if is_ident_char(b) => {
                let ident_start = i;
                while i < len {
                    if bytes[i] == b'\\' {
                        i = skip_escape(s, i);
                    } else if is_ident_char(bytes[i]) {
                        i += 1;
                    } else {
                        break;
                    }
                }
                let ident = &s[ident_start..i];
                let preceded_by_dot = ident_start > 0 && bytes[ident_start - 1] == b'.';
                if !preceded_by_dot
                    && ident.eq_ignore_ascii_case("url")
                    && i < len
                    && bytes[i] == b'('
                {
                    let open_paren = i;
                    let arg_start = open_paren + 1;
                    let mut j = arg_start;
                    let mut depth = 1usize;
                    while j < len {
                        match bytes[j] {
                            b'\\' => {
                                j = skip_escape(s, j);
                            }
                            b'"' | b'\'' => {
                                let quote = bytes[j];
                                j += 1;
                                while j < len {
                                    if bytes[j] == b'\\' {
                                        j = skip_escape(s, j);
                                    } else if bytes[j] == quote {
                                        j += 1;
                                        break;
                                    } else {
                                        j += 1;
                                    }
                                }
                            }
                            b'(' => {
                                depth += 1;
                                j += 1;
                            }
                            b')' => {
                                depth -= 1;
                                if depth == 0 {
                                    calls.push(UrlCall {
                                        open_paren,
                                        arg_start,
                                        arg_end: j,
                                    });
                                    j += 1;
                                    break;
                                }
                                j += 1;
                            }
                            _ => {
                                j += 1;
                            }
                        }
                    }
                    i = j;
                }
            }
            _ => {
                i += 1;
            }
        }
    }
    calls
}
/// Returns `true` if `trimmed` (starting with `'` or `"`) is a single closed
/// string literal with no extra tokens after its closing quote.
#[must_use]
fn is_single_string_literal(trimmed: &str) -> bool {
    let bytes = trimmed.as_bytes();
    if bytes.len() < 2 {
        return false;
    }
    let quote = bytes[0];
    let mut i = 1;
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            i = skip_escape(trimmed, i);
        } else if bytes[i] == quote {
            return i == bytes.len() - 1;
        } else {
            i += 1;
        }
    }
    false
}
/// Returns `true` if `s` contains any unescaped ASCII whitespace character,
/// matching Stylelint's `/(?:^|[^\\])\s/`.
#[must_use]
fn has_unescaped_whitespace(s: &str) -> bool {
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            i = skip_escape(s, i);
        } else if bytes[i].is_ascii_whitespace() {
            return true;
        } else {
            i += 1;
        }
    }
    false
}
/// Returns `true` if `s` contains preprocessor or template interpolation
/// (`#{...}`, `@{...}`, `${...}`, `$(...)`).
#[inline]
#[must_use]
fn has_interpolation(s: &str) -> bool {
    s.contains("#{") || s.contains("@{") || s.contains("${") || s.contains("$(")
}
/// Returns `true` if an unquoted URL argument starts with a Sass variable (`$`),
/// Less variable (`@`), or CSS `var(` function.
#[inline]
#[must_use]
fn is_non_standard_unquoted_url(trimmed: &str) -> bool {
    trimmed.starts_with('$')
        || trimmed.starts_with('@')
        || (trimmed.len() >= 4 && trimmed[..4].eq_ignore_ascii_case("var("))
}
/// Determines whether a quoted URL requires quotes to remain valid CSS when
/// tokenized as `url(<content>)` according to CSS Syntax Level 3 (§ 4.3.4).
#[must_use]
fn requires_quotes(quoted_url: &str) -> bool {
    if quoted_url.len() < 2 {
        return true;
    }
    let content = &quoted_url[1..quoted_url.len() - 1];
    let rest = content.trim_start_matches(is_css_whitespace_char);
    // If the inner content starts with a quote, `url(` would tokenize as a
    // `<function-token>` rather than a `<url-token>`.
    if rest.starts_with(['\'', '"']) {
        return true;
    }
    let bytes = rest.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    while i < len {
        let b = bytes[i];
        if is_css_whitespace_byte(b) {
            while i < len && is_css_whitespace_byte(bytes[i]) {
                i += 1;
            }
            // Trailing whitespace is allowed only at the very end of the URL content.
            return i != len;
        }
        if matches!(b, b')' | b'(' | b'"' | b'\'') || is_non_printable_byte(b) {
            return true;
        }
        if b == b'\\' {
            if i + 1 >= len {
                return true;
            }
            let next = bytes[i + 1];
            if matches!(next, b'\n' | b'\r' | b'\x0c') {
                return true;
            }
            if next.is_ascii_hexdigit() {
                i += 1;
                let mut hex_count = 0;
                while i < len && hex_count < 6 && bytes[i].is_ascii_hexdigit() {
                    i += 1;
                    hex_count += 1;
                }
                if i < len {
                    if bytes[i] == b'\r' && i + 1 < len && bytes[i + 1] == b'\n' {
                        i += 2;
                    } else if is_css_whitespace_byte(bytes[i]) {
                        i += 1;
                    }
                }
            } else {
                i = skip_escape(rest, i);
            }
        } else {
            i += 1;
        }
    }
    false
}
/// Extracts the prelude/params slice and its starting byte offset from a raw at-rule.
#[must_use]
fn at_rule_params_slice(raw: &str) -> Option<(usize, &str)> {
    let bytes = raw.as_bytes();
    let len = bytes.len();
    if len == 0 || bytes[0] != b'@' {
        return None;
    }
    let mut i = 1;
    while i < len {
        if bytes[i] == b'\\' {
            i = skip_escape(raw, i);
        } else if is_ident_char(bytes[i]) {
            i += 1;
        } else {
            break;
        }
    }
    let params_start = i;
    let mut paren_depth = 0usize;
    while i < len {
        match bytes[i] {
            b'\\' => {
                i = skip_escape(raw, i);
            }
            b'"' | b'\'' => {
                let quote = bytes[i];
                i += 1;
                while i < len {
                    if bytes[i] == b'\\' {
                        i = skip_escape(raw, i);
                    } else if bytes[i] == quote {
                        i += 1;
                        break;
                    } else {
                        i += 1;
                    }
                }
            }
            b'/' if i + 1 < len && bytes[i + 1] == b'*' => {
                i += 2;
                while i + 1 < len && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                    i += 1;
                }
                i = (i + 2).min(len);
            }
            b'/' if i + 1 < len && bytes[i + 1] == b'/' => {
                i += 2;
                while i < len && bytes[i] != b'\n' {
                    i += 1;
                }
            }
            b'(' => {
                paren_depth += 1;
                i += 1;
            }
            b')' => {
                paren_depth = paren_depth.saturating_sub(1);
                i += 1;
            }
            b'{' | b';' if paren_depth == 0 => {
                break;
            }
            _ => {
                i += 1;
            }
        }
    }
    Some((params_start, &raw[params_start..i]))
}
/// Extracts the value slice and its starting byte offset from a standard CSS declaration.
#[must_use]
fn declaration_value_slice(raw: &str) -> Option<(usize, &str)> {
    let trimmed_start = raw.trim_start();
    if trimmed_start.starts_with('$') || trimmed_start.starts_with('@') {
        return None;
    }
    let bytes = raw.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    let mut colon_idx = None;
    while i < len {
        match bytes[i] {
            b'\\' => {
                i = skip_escape(raw, i);
            }
            b'/' if i + 1 < len && bytes[i + 1] == b'*' => {
                i += 2;
                while i + 1 < len && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                    i += 1;
                }
                i = (i + 2).min(len);
            }
            b':' => {
                colon_idx = Some(i);
                break;
            }
            _ => {
                i += 1;
            }
        }
    }
    let colon = colon_idx?;
    let prop = &raw[..colon];
    if has_interpolation(prop) {
        return None;
    }
    let val_start = colon + 1;
    let after_colon = raw[val_start..].trim_end().trim_end_matches(';');
    Some((val_start, after_colon))
}
#[inline]
#[must_use]
fn contains_ascii_case_insensitive(haystack: &str, needle_lower: &[u8]) -> bool {
    haystack
        .as_bytes()
        .windows(needle_lower.len())
        .any(|w| w.eq_ignore_ascii_case(needle_lower))
}
#[inline]
#[must_use]
const fn is_ident_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'$' | b'@') || b >= 0x80
}
#[inline]
#[must_use]
const fn is_css_whitespace_byte(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\r' | b'\x0c')
}
#[inline]
#[must_use]
const fn is_css_whitespace_char(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r' | '\x0c')
}
#[inline]
#[must_use]
const fn is_non_printable_byte(b: u8) -> bool {
    b <= 0x08 || b == 0x0b || (b >= 0x0e && b <= 0x1f) || b == 0x7f
}
/// Advances past a backslash escape sequence in a UTF-8 string.
#[inline]
#[must_use]
fn skip_escape(s: &str, backslash_idx: usize) -> usize {
    if backslash_idx + 1 >= s.len() {
        return s.len();
    }
    backslash_idx
        + 1
        + s[backslash_idx + 1..]
            .chars()
            .next()
            .map_or(1, char::len_utf8)
}
#[cfg(test)]
mod tests {
    use super::{expected_message, rejected_message};
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;
    #[test]
    fn stylelint_always() {
        let pass = [
            "@import url(\"foo.css\");",
            "@import uRl(\"foo.css\");",
            "@import URL(\"foo.css\");",
            "@import url( \"foo.css\" );",
            "@document url(\"http://www.w3.org/\");",
            "@document url( \"http://www.w3.org/\" );",
            "@font-face { font-family: 'foo'; src: url(\"foo.ttf\"); }",
            "@font-face { font-family: 'foo'; src: url( \"foo.ttf\" ); }",
            "a { background: url(\"foo.css\"); }",
            "a { background: uRl(\"foo.css\"); }",
            "a { background: URL(\"foo.css\"); }",
            "a { background: url( \"foo.css\" ); }",
            "a { background: url(  \"foo.css\"  ); }",
            "a { cursor: url(\"foo.png\"); }",
            "a { background-image: url(\"foo.css\"), url(\"bar.css\"), url(\"baz.css\"); }",
            "a { background-image: url( \"foo.css\" ), url( \"bar.css\" ), url( \"baz.css\" ); }",
            "@import url('foo.css');",
            "@import uRl('foo.css');",
            "@import URL('foo.css');",
            "@import url( 'foo.css' );",
            "@document url('http://www.w3.org/');",
            "@document url( 'http://www.w3.org/' );",
            "@font-face { font-family: 'foo'; src: url('foo.ttf'); }",
            "@font-face { font-family: 'foo'; src: url( 'foo.ttf' ); }",
            "a { background: url('foo.css'); }",
            "a { background: uRl('foo.css'); }",
            "a { background: URL('foo.css'); }",
            "a { background: url( 'foo.css' ); }",
            "a { background: url(  'foo.css'  ); }",
            "a { cursor: url('foo.png'); }",
            "a { background-image: url('foo.css'), url('bar.css'), url('baz.css'); }",
            "a { background-image: url( 'foo.css' ), url( 'foo.css' ), url( 'baz.css' ); }",
            "a { background: url(\"/images/my_image@2x.png\"); }",
            "a { background: url(\"\"); }",
            "a { background: url('foo.svg' crossorigin(anonymous)); }",
        ];
        let fail = [
            reject(
                "@import url(foo.css);",
                "@import url(\"foo.css\");",
                expected_message("url"),
                (1, 13, 1, 20),
            )
            .with_edit_info(0, (12, 19, "\"foo.css\"")),
            reject(
                "@import url( foo.css );",
                "@import url( \"foo.css\" );",
                expected_message("url"),
                (1, 14, 1, 22),
            )
            .with_edit_info(0, (13, 20, "\"foo.css\"")),
            reject(
                "@import url(foo\\ .css);",
                "@import url(\"foo\\ .css\");",
                expected_message("url"),
                (1, 13, 1, 22),
            )
            .with_edit_info(0, (12, 21, "\"foo\\ .css\"")),
            reject(
                "@font-face { font-family: 'foo'; src: url(foo.ttf); }",
                "@font-face { font-family: 'foo'; src: url(\"foo.ttf\"); }",
                expected_message("url"),
                (1, 43, 1, 50),
            )
            .with_edit_info(0, (42, 49, "\"foo.ttf\"")),
            reject(
                "@font-face { font-family: 'foo'; src: url( foo.ttf ); }",
                "@font-face { font-family: 'foo'; src: url( \"foo.ttf\" ); }",
                expected_message("url"),
                (1, 44, 1, 52),
            )
            .with_edit_info(0, (43, 50, "\"foo.ttf\"")),
            reject(
                "a { cursor: url(foo.png); }",
                "a { cursor: url(\"foo.png\"); }",
                expected_message("url"),
                (1, 17, 1, 24),
            )
            .with_edit_info(0, (16, 23, "\"foo.png\"")),
            reject(
                "a { background-image: url(foo.css), url(\"bar.css\"), url(\"baz.css\"); }",
                "a { background-image: url(\"foo.css\"), url(\"bar.css\"), url(\"baz.css\"); }",
                expected_message("url"),
                (1, 27, 1, 34),
            )
            .with_edit_info(0, (26, 33, "\"foo.css\"")),
            reject(
                "a { background-image: url( foo.css ), url(\"bar.css\"), url(\"baz.css\"); }",
                "a { background-image: url( \"foo.css\" ), url(\"bar.css\"), url(\"baz.css\"); }",
                expected_message("url"),
                (1, 28, 1, 36),
            )
            .with_edit_info(0, (27, 34, "\"foo.css\"")),
            reject(
                "a { background-image: url(\"foo.css\"), url(bar.css), url(\"baz.css\"); }",
                "a { background-image: url(\"foo.css\"), url(\"bar.css\"), url(\"baz.css\"); }",
                expected_message("url"),
                (1, 43, 1, 50),
            )
            .with_edit_info(0, (42, 49, "\"bar.css\"")),
            reject(
                "a { background-image: url(\"foo.css\"), url( bar.css ), url(\"baz.css\"); }",
                "a { background-image: url(\"foo.css\"), url( \"bar.css\" ), url(\"baz.css\"); }",
                expected_message("url"),
                (1, 44, 1, 52),
            )
            .with_edit_info(0, (43, 50, "\"bar.css\"")),
            reject(
                "a { background-image: url(\"foo.css\"), url(\"bar.css\"), url(baz.css); }",
                "a { background-image: url(\"foo.css\"), url(\"bar.css\"), url(\"baz.css\"); }",
                expected_message("url"),
                (1, 59, 1, 66),
            )
            .with_edit_info(0, (58, 65, "\"baz.css\"")),
            reject(
                "a { background-image: url(\"foo.css\"), url(\"bar.css\"), url( baz.css ); }",
                "a { background-image: url(\"foo.css\"), url(\"bar.css\"), url( \"baz.css\" ); }",
                expected_message("url"),
                (1, 60, 1, 68),
            )
            .with_edit_info(0, (59, 66, "\"baz.css\"")),
            reject_warnings(
                "a { background-image: url(foo.css), url(bar.css); }",
                "a { background-image: url(\"foo.css\"), url(\"bar.css\"); }",
                vec![
                    (expected_message("url"), (1, 27, 1, 34)),
                    (expected_message("url"), (1, 41, 1, 48)),
                ],
            )
            .with_edit_info(0, (26, 33, "\"foo.css\"")),
            reject(
                "a { background: url(); }",
                "a { background: url(\"\"); }",
                expected_message("url"),
                (1, 21, 1, 22),
            )
            .with_edit_info(0, (19, 20, "(\"\"")),
        ];
        Tester::new("function-url-quotes", json!("always"), pass, fail).test();
        let scss_pass = [
            "@import url(@variable);",
            "@import url($variable + 'foo.css');",
            "@import url($variable + \"foo.css\");",
            "@import url('foo.css' + $variable);",
            "@import url(\"foo.css\" + $variable);",
            "@import url($variable-one + 'foo.css' + $variable-two);",
            "@import url($variable-one + \"foo.css\" + $variable-two);",
            "@font-face { font-family: 'foo'; src: url(@variable); }",
            "@font-face { font-family: 'foo'; src: url($variable + 'foo.ttf'); }",
            "@font-face { font-family: 'foo'; src: url($variable + \"foo.ttf\"); }",
            "@font-face { font-family: 'foo'; src: url(\"foo.ttf\" + $variable); }",
            "@font-face { font-family: 'foo'; src: url('foo.ttf' + $variable); }",
            "@font-face { font-family: 'foo'; src: url($variable + 'foo.ttf' + $variable); }",
            "@font-face { font-family: 'foo'; src: url($variable + \"foo.ttf\" + $variable); }",
            "a { background: url($src-prefix + '.eot?#iefix'); }",
            "a { background: url(foo.svg crossorigin(anonymous)); }",
        ];
        Tester::new("function-url-quotes", json!("always"), scss_pass, [])
            .with_custom_syntax("postcss-scss")
            .test();
    }
    #[test]
    fn stylelint_never() {
        let pass = [
            "@import url(foo.css);",
            "@import uRl(foo.css);",
            "@import URL(foo.css);",
            "@import url( foo.css );",
            "@document url(http://www.w3.org/);",
            "@document url( http://www.w3.org/ );",
            "@font-face { font-family: foo; src: url(foo.ttf); }",
            "@font-face { font-family: foo; src: url( foo.ttf ); }",
            "a { background: url(foo.css); }",
            "a { background: uRl(foo.css); }",
            "a { background: URL(foo.css); }",
            "a { background: url( foo.css ); }",
            "a { background: url(  foo.css  ); }",
            "a { cursor: url(foo.png); }",
            "a { background-image: url(foo.css), url(bar.css), url(baz.css); }",
            "a { background-image: url( foo.css ), url( bar.css ), url( baz.css ); }",
            "a { background: url('foo.svg' crossorigin(anonymous)); }",
            "a { background: url(\"data:image/svg+xml;utf8,<svg height=\\\"100\\\" width=\\\"100\\\"></svg>\"); }",
            "a { background: url('data:image/svg+xml;utf8,<svg height=\"100\" width=\"100\"></svg>'); }",
            "a { background-image: url('data:image/svg+xml;utf8,<svg height=\"100\" width=\"100\">\\3c style>.cls-1{}\\3c /style></svg>'); }",
            "a { background-image: url('data:image/svg+xml,<svg height=\"100\" width=\"100\">\\3c style>.cls-1{fill-rule:evenodd;}\\3c /style></svg>'); }",
            "a { background: url(\"image file.png\"); }",
            "a { background: url('image file.png'); }",
            "a { background: url(\"foo(bar).png\"); }",
            "a { background: url('foo(bar).png'); }",
            "a { background: url(\"foo)bogus\"); }",
            "a { background: url(\"'foo'\"); }",
        ];
        let fail = [
            reject(
                "@import url(\"foo.css\");",
                "@import url(foo.css);",
                rejected_message("url"),
                (1, 13, 1, 22),
            )
            .with_edit_info(0, (12, 21, "foo.css")),
            reject(
                "@import uRl(\"foo.css\");",
                "@import uRl(foo.css);",
                rejected_message("url"),
                (1, 13, 1, 22),
            )
            .with_edit_info(0, (12, 21, "foo.css")),
            reject(
                "@import URL(\"foo.css\");",
                "@import URL(foo.css);",
                rejected_message("url"),
                (1, 13, 1, 22),
            )
            .with_edit_info(0, (12, 21, "foo.css")),
            reject(
                "@import url( \"foo.css\" );",
                "@import url( foo.css );",
                rejected_message("url"),
                (1, 14, 1, 24),
            )
            .with_edit_info(0, (13, 22, "foo.css")),
            reject(
                "@import url('foo.css');",
                "@import url(foo.css);",
                rejected_message("url"),
                (1, 13, 1, 22),
            )
            .with_edit_info(0, (12, 21, "foo.css")),
            reject(
                "@import url( 'foo.css' );",
                "@import url( foo.css );",
                rejected_message("url"),
                (1, 14, 1, 24),
            )
            .with_edit_info(0, (13, 22, "foo.css")),
            reject(
                "@document url(\"http://www.w3.org/\");",
                "@document url(http://www.w3.org/);",
                rejected_message("url"),
                (1, 15, 1, 35),
            )
            .with_edit_info(0, (14, 34, "http://www.w3.org/")),
            reject(
                "@document url( \"http://www.w3.org/\" );",
                "@document url( http://www.w3.org/ );",
                rejected_message("url"),
                (1, 16, 1, 37),
            )
            .with_edit_info(0, (15, 35, "http://www.w3.org/")),
            reject(
                "@font-face { font-family: foo; src: url('foo.ttf'); }",
                "@font-face { font-family: foo; src: url(foo.ttf); }",
                rejected_message("url"),
                (1, 41, 1, 50),
            )
            .with_edit_info(0, (40, 49, "foo.ttf")),
            reject(
                "@font-face { font-family: foo; src: url( 'foo.ttf' ); }",
                "@font-face { font-family: foo; src: url( foo.ttf ); }",
                rejected_message("url"),
                (1, 42, 1, 52),
            )
            .with_edit_info(0, (41, 50, "foo.ttf")),
            reject(
                "a { background: url(\"foo.css\"); }",
                "a { background: url(foo.css); }",
                rejected_message("url"),
                (1, 21, 1, 30),
            )
            .with_edit_info(0, (20, 29, "foo.css")),
            reject(
                "a { background: uRl(\"foo.css\"); }",
                "a { background: uRl(foo.css); }",
                rejected_message("url"),
                (1, 21, 1, 30),
            )
            .with_edit_info(0, (20, 29, "foo.css")),
            reject(
                "a { background: URL(\"foo.css\"); }",
                "a { background: URL(foo.css); }",
                rejected_message("url"),
                (1, 21, 1, 30),
            )
            .with_edit_info(0, (20, 29, "foo.css")),
            reject(
                "a { background: url( \"foo.css\" ); }",
                "a { background: url( foo.css ); }",
                rejected_message("url"),
                (1, 22, 1, 32),
            )
            .with_edit_info(0, (21, 30, "foo.css")),
            reject(
                "a { background: url(  \"foo.css\"  ); }",
                "a { background: url(  foo.css  ); }",
                rejected_message("url"),
                (1, 23, 1, 34),
            )
            .with_edit_info(0, (22, 31, "foo.css")),
            reject(
                "a { cursor: url(\"foo.png\"); }",
                "a { cursor: url(foo.png); }",
                rejected_message("url"),
                (1, 17, 1, 26),
            )
            .with_edit_info(0, (16, 25, "foo.png")),
            reject(
                "a { background-image: url('foo.css'), url(bar.css), url(baz.css); }",
                "a { background-image: url(foo.css), url(bar.css), url(baz.css); }",
                rejected_message("url"),
                (1, 27, 1, 36),
            )
            .with_edit_info(0, (26, 35, "foo.css")),
            reject(
                "a { background-image: url( 'foo.css' ), url(bar.css), url(baz.css); }",
                "a { background-image: url( foo.css ), url(bar.css), url(baz.css); }",
                rejected_message("url"),
                (1, 28, 1, 38),
            )
            .with_edit_info(0, (27, 36, "foo.css")),
            reject(
                "a { background-image: url(foo.css), url('bar.css'), url(baz.css); }",
                "a { background-image: url(foo.css), url(bar.css), url(baz.css); }",
                rejected_message("url"),
                (1, 41, 1, 50),
            )
            .with_edit_info(0, (40, 49, "bar.css")),
            reject(
                "a { background-image: url(foo.css), url( 'bar.css' ), url(baz.css); }",
                "a { background-image: url(foo.css), url( bar.css ), url(baz.css); }",
                rejected_message("url"),
                (1, 42, 1, 52),
            )
            .with_edit_info(0, (41, 50, "bar.css")),
            reject(
                "a { background-image: url(foo.css), url(bar.css), url('baz.css'); }",
                "a { background-image: url(foo.css), url(bar.css), url(baz.css); }",
                rejected_message("url"),
                (1, 55, 1, 64),
            )
            .with_edit_info(0, (54, 63, "baz.css")),
            reject(
                "a { background-image: url(foo.css), url(bar.css), url( 'baz.css' ); }",
                "a { background-image: url(foo.css), url(bar.css), url( baz.css ); }",
                rejected_message("url"),
                (1, 56, 1, 66),
            )
            .with_edit_info(0, (55, 64, "baz.css")),
            reject(
                "a { background: url(\"/images/my_image@2x.png\") }",
                "a { background: url(/images/my_image@2x.png) }",
                rejected_message("url"),
                (1, 21, 1, 46),
            )
            .with_edit_info(0, (20, 45, "/images/my_image@2x.png")),
            reject_warnings(
                "a { background-image: url(\"foo.css\"), url('bar.css'); }",
                "a { background-image: url(foo.css), url(bar.css); }",
                vec![
                    (rejected_message("url"), (1, 27, 1, 36)),
                    (rejected_message("url"), (1, 43, 1, 52)),
                ],
            )
            .with_edit_info(0, (26, 35, "foo.css")),
            reject(
                "a { background-image: url( \"data:image/svg+xml,<svg\\ viewBox=\\\"0\\ 0\\ 10\\ 10\\\"></svg>\" ); }",
                "a { background-image: url( data:image/svg+xml,<svg\\ viewBox=\\\"0\\ 0\\ 10\\ 10\\\"></svg> ); }",
                rejected_message("url"),
                (1, 28, 1, 87),
            )
            .with_edit_info(
                0,
                (
                    27,
                    85,
                    "data:image/svg+xml,<svg\\ viewBox=\\\"0\\ 0\\ 10\\ 10\\\"></svg>",
                ),
            ),
            reject(
                "a { background: url(\"\"); }",
                "a { background: url(); }",
                rejected_message("url"),
                (1, 21, 1, 23),
            )
            .with_edit_info(0, (20, 22, "")),
        ];
        Tester::new("function-url-quotes", json!("never"), pass, fail).test();
        let scss_pass = [
            "a { background: url(foo.svg crossorigin(anonymous)); }",
            "@import url(@variable);",
            "@import url($variable + 'foo.css');",
            "@import url($variable + \"foo.css\");",
            "@import url('foo.css' + $variable);",
            "@import url(\"foo.css\" + $variable);",
            "@import url($variable-one + 'foo.css' + $variable-two);",
            "@import url($variable-one + \"foo.css\" + $variable-two);",
            "@font-face { font-family: 'foo'; src: url(@variable); }",
            "@font-face { font-family: 'foo'; src: url($variable + 'foo.ttf'); }",
            "@font-face { font-family: 'foo'; src: url($variable + \"foo.ttf\"); }",
            "@font-face { font-family: 'foo'; src: url(\"foo.ttf\" + $variable); }",
            "@font-face { font-family: 'foo'; src: url('foo.ttf' + $variable); }",
            "@font-face { font-family: 'foo'; src: url($variable + 'foo.ttf' + $variable); }",
            "@font-face { font-family: 'foo'; src: url($variable + \"foo.ttf\" + $variable); }",
        ];
        Tester::new("function-url-quotes", json!("never"), scss_pass, [])
            .with_custom_syntax("postcss-scss")
            .test();
    }
    #[test]
    fn stylelint_always_except_empty() {
        let pass = ["a { background: url() }"];
        let fail = [
            reject(
                "@import url(foo.css);",
                "@import url(\"foo.css\");",
                expected_message("url"),
                (1, 13, 1, 20),
            )
            .with_edit_info(0, (12, 19, "\"foo.css\"")),
            reject(
                "@import url('');",
                "@import url();",
                rejected_message("url"),
                (1, 13, 1, 15),
            )
            .with_edit_info(0, (12, 14, "")),
            reject(
                "@import url(\"\");",
                "@import url();",
                rejected_message("url"),
                (1, 13, 1, 15),
            )
            .with_edit_info(0, (12, 14, "")),
        ];
        Tester::new(
            "function-url-quotes",
            json!(["always", { "except": ["empty"] }]),
            pass,
            fail,
        )
        .test();
    }
    #[test]
    fn stylelint_never_except_empty() {
        let pass = [
            "a { background: url(\"\") }",
            "a { background: url('') }",
            "@import url(foo.css);",
        ];
        let fail = [
            reject(
                "a { background: url() }",
                "a { background: url(\"\") }",
                expected_message("url"),
                (1, 21, 1, 22),
            )
            .with_edit_info(0, (19, 20, "(\"\"")),
            reject(
                "@import url(\"foo.css\");",
                "@import url(foo.css);",
                rejected_message("url"),
                (1, 13, 1, 22),
            )
            .with_edit_info(0, (12, 21, "foo.css")),
            reject(
                "@import url('foo.css');",
                "@import url(foo.css);",
                rejected_message("url"),
                (1, 13, 1, 22),
            )
            .with_edit_info(0, (12, 21, "foo.css")),
        ];
        Tester::new(
            "function-url-quotes",
            json!(["never", { "except": ["empty"] }]),
            pass,
            fail,
        )
        .test();
    }
    #[test]
    fn stylelint_scss_suite() {
        let pass = [
            "$a: (\n\t// foo\n)",
            "@function a(\n\t// foo\n) {}",
            "@forward \"module\" with (\n\t// foo\n)",
            "a { background: url($asset-prefix + 'assets/images/fa_calculator_blue@2x.png') }",
        ];
        Tester::new("function-url-quotes", json!("always"), pass, [])
            .with_custom_syntax("postcss-scss")
            .test();
    }
    #[test]
    fn extra_edge_cases_and_regressions() {
        let pass = [
            // CSS-in-JS / SCSS / Less interpolations and var() inside url()
            "a { background: url(${variable}); }",
            "a { background: url(#{$variable}); }",
            "a { background: url(@{variable}); }",
            "a { background: url(var(--bg-url)); }",
            // Non-url functions containing `url` as a suffix or method call
            "a { background: some-url(foo.png); }",
            "a { background: map.url(foo.png); }",
            // Comments and strings containing `url(foo.png)` are ignored
            "a { content: \"url(foo.png)\"; }",
            "a { /* url(foo.png) */ background: none; }",
        ];
        let fail = [
            // Nested url() inside image-set()
            reject(
                "a { background-image: image-set(url(foo.png) 1x, url(\"bar.png\") 2x); }",
                "a { background-image: image-set(url(\"foo.png\") 1x, url(\"bar.png\") 2x); }",
                expected_message("url"),
                (1, 37, 1, 44),
            )
            .with_edit_info(0, (36, 43, "\"foo.png\"")),
            reject(
                "a { background: /* кириллица 🚀 */ url(foo.png); }",
                "a { background: /* кириллица 🚀 */ url(\"foo.png\"); }",
                expected_message("url"),
                (1, 39, 1, 46),
            )
            .with_edit_info(0, (51, 58, "\"foo.png\"")),
        ];
        Tester::new("function-url-quotes", json!("always"), pass, fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }
}
