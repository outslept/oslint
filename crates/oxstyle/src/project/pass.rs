//! One stylesheet pass: parses the text, runs the configured rules and applies disable
//! comments. Fix passes reuse these entry points in `project::fix`.

use std::path::Path;

use oxc_css_parser::{
    Allocator, ParserBuilder, Syntax,
    ast::Stylesheet,
    error::{Error as ParseError, ErrorKind},
    token::Comment,
};

use super::execute::execute_rules;
use crate::{
    diagnostic::{Diagnostic, Fix, StylelintWarning},
    lint::{
        DisableScope, LintOptions, context::LintContext, diagnostic::LineIndex,
        disable::DisableDirectives, semantic::CssSemantic,
    },
    rules::RuleSet,
};

/// Result of one lint pass over one file.
#[derive(Default)]
pub(crate) struct LintPass {
    pub warnings: Vec<StylelintWarning>,
    pub fixes: Vec<Fix>,
    /// Fixable diagnostics per rule in this pass, in report order.
    pub fixers: Vec<(&'static str, usize)>,
    /// Fixes applied across all passes of a fix run, per rule, in first-application
    /// order. Empty unless the pass came from `fix_with`.
    pub applied_fixers: Vec<(String, usize)>,
    /// Fatal syntax error. When set, the rules ran over an empty tree (D10).
    pub parse_error: Option<StylelintWarning>,
    /// Number of recoverable syntax errors.
    pub syntax_errors: usize,
}

impl LintPass {
    /// Warnings plus the fatal syntax error, ordered by position and then by rule name.
    pub fn into_warnings(self) -> Vec<StylelintWarning> {
        let mut warnings = self.warnings;
        warnings.extend(self.parse_error);
        warnings
    }
}

/// A warning for the byte range `start..end` of `source`.
fn warning_at(
    source: &str,
    index: &LineIndex,
    (start, end): (u32, u32),
    rule: &'static str,
    severity: &'static str,
    text: String,
) -> StylelintWarning {
    let (line, column) = index.line_col(source, start);
    let (end_line, end_column) = index.line_col(source, end);
    StylelintWarning {
        line,
        column,
        end_line,
        end_column,
        rule,
        severity,
        text,
        fix: None,
    }
}

/// Turns a disable-comment report (`reportDisables` and the `--report-*` rules) into a
/// public warning.
///
/// Unlike rule reports these carry no ` (rule)` suffix: Stylelint's
/// `reportCommentProblem` passes the message to `postcssResult.warn` as is. The warning
/// ends on the last character of the comment, inclusive, as PostCSS reports `source.end`.
fn disable_warning(d: Diagnostic, source: &str, index: &LineIndex) -> StylelintWarning {
    let last = source
        .get(..d.span.end as usize)
        .and_then(|text| text.char_indices().next_back())
        .map_or(d.span.start, |(at, _)| (at as u32).max(d.span.start));
    warning_at(
        source,
        index,
        (d.span.start, last),
        d.rule,
        d.severity.as_str(),
        d.message,
    )
}

/// The `CssSyntaxError` warning for a fatal parser error.
fn syntax_error_warning(input: &str, err: &ParseError) -> StylelintWarning {
    let source = input.strip_prefix('\u{feff}').unwrap_or(input);
    let index = LineIndex::new(source);
    warning_at(
        source,
        &index,
        (err.span.start, err.span.end),
        "CssSyntaxError",
        "error",
        format!("{} (CssSyntaxError)", err.kind),
    )
}

/// `input` with every non-ASCII whitespace character replaced by ASCII spaces of the same
/// byte length, or `None` if there is none. Spans stay valid for the original text.
fn replace_unicode_whitespace(input: &str) -> Option<String> {
    let is_exotic = |c: char| !c.is_ascii() && c.is_whitespace();
    if !input.chars().any(is_exotic) {
        return None;
    }
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        if is_exotic(ch) {
            out.push_str(&"    "[..ch.len_utf8()]);
        } else {
            out.push(ch);
        }
    }
    Some(out)
}

/// `input` with every `@charset` rule replaced by ASCII spaces of the same byte length, or
/// `None` if there is none. Spans stay valid for the original text.
///
/// `oxc_css_parser` is stricter than PostCSS about the prelude of `@charset`
/// (`@charset utf-8;`, `@charset "utf-8" {}`), so such a file is fatal for the parser but fine
/// for Stylelint. This only runs after a fatal error. A rule that inspects `@charset` itself
/// reads the original text, so it still sees the rule.
///
/// A rule ends at the first top-level `;` (included), at the end of its `{ ... }` block
/// (included), at a `}` (excluded), or at the end of the text.
fn blank_charset_rules(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut blanked: Option<Vec<u8>> = None;
    let mut i = 0;
    while i < bytes.len() {
        if let Some(next) = skip_string_or_comment(bytes, i) {
            i = next;
        } else if bytes[i] == b'@' && is_charset_at_word(bytes, i) {
            let end = charset_rule_end(bytes, i + 8);
            blanked.get_or_insert_with(|| bytes.to_vec())[i..end].fill(b' ');
            i = end;
        } else {
            i += 1;
        }
    }
    blanked.and_then(|bytes| String::from_utf8(bytes).ok())
}

/// If a string or a `/* */` comment starts at `at`, the offset right after it.
fn skip_string_or_comment(bytes: &[u8], at: usize) -> Option<usize> {
    match bytes[at] {
        quote @ (b'"' | b'\'') => {
            let mut i = at + 1;
            while i < bytes.len() {
                match bytes[i] {
                    b'\\' => i += 2,
                    byte if byte == quote => return Some(i + 1),
                    _ => i += 1,
                }
            }
            Some(bytes.len())
        }
        b'/' if bytes.get(at + 1) == Some(&b'*') => {
            let close = bytes[at + 2..].windows(2).position(|pair| pair == b"*/");
            Some(close.map_or(bytes.len(), |offset| at + 2 + offset + 2))
        }
        _ => None,
    }
}

/// Is the `@` at `at` the start of the at-word `@charset` (ASCII case-insensitive)?
fn is_charset_at_word(bytes: &[u8], at: usize) -> bool {
    let name_matches = bytes
        .get(at + 1..at + 8)
        .is_some_and(|name| name.eq_ignore_ascii_case(b"charset"));
    let name_continues = bytes.get(at + 8).is_some_and(|&byte| {
        byte.is_ascii_alphanumeric() || !byte.is_ascii() || matches!(byte, b'-' | b'_' | b'\\')
    });
    name_matches && !name_continues
}

/// End offset of the `@charset` rule whose at-word ends at `from`.
fn charset_rule_end(bytes: &[u8], from: usize) -> usize {
    let mut i = from;
    while i < bytes.len() {
        if let Some(next) = skip_string_or_comment(bytes, i) {
            i = next;
            continue;
        }
        match bytes[i] {
            b';' => return i + 1,
            b'}' => return i,
            b'{' => return block_end(bytes, i + 1),
            _ => i += 1,
        }
    }
    bytes.len()
}

/// End offset of the block whose `{` ends right before `from`.
fn block_end(bytes: &[u8], from: usize) -> usize {
    let mut depth = 1usize;
    let mut i = from;
    while i < bytes.len() {
        if let Some(next) = skip_string_or_comment(bytes, i) {
            i = next;
            continue;
        }
        match bytes[i] {
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return i + 1;
                }
            }
            _ => {}
        }
        i += 1;
    }
    bytes.len()
}

/// Does PostCSS parse `input` as a declaration whose property name is empty?
///
/// PostCSS treats a top-level `:...` sequence with no block or semicolon as a
/// declaration (`prop = ""`, `value = "...`), while the CSS parser requires a
/// selector block. Rules that inspect raw text still see the original source.
fn is_top_level_colon_declaration(input: &str) -> bool {
    if !input.trim_start().starts_with(':') {
        return false;
    }
    let bytes = input.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if let Some(next) = skip_string_or_comment(bytes, i) {
            i = next;
            continue;
        }
        if matches!(bytes[i], b'{' | b'}' | b';') {
            return false;
        }
        i += 1;
    }
    true
}

/// Same-length rewrites for constructs PostCSS accepts but `oxc_css_parser` rejects.
/// Spans stay valid for the original text; rules keep reading the original source.
fn sanitize_parser_rejects(input: &str, syntax: Syntax) -> Option<String> {
    let mut bytes = input.as_bytes().to_vec();
    let mut changed = false;
    let len = bytes.len();

    // CSS escapes a newline inside a string with a backslash; the parser keeps
    // reading after CR/LF even when escaped, so replace the escape with spaces.
    let mut i = 0usize;
    while i < len {
        if bytes[i] == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
            i = skip_string_or_comment(&bytes, i).unwrap_or(len);
            continue;
        }
        if matches!(bytes[i], b'"' | b'\'') {
            let quote = bytes[i];
            let mut j = i + 1;
            while j < len {
                if matches!(bytes[j], b'\r' | b'\n') {
                    bytes[j] = b' ';
                    changed = true;
                    j += 1;
                    continue;
                }
                if bytes[j] == b'\\' {
                    if j + 1 < len && matches!(bytes[j + 1], b'\r' | b'\n') {
                        bytes[j] = b' ';
                        j += 1;
                        while j < len && matches!(bytes[j], b'\r' | b'\n') {
                            bytes[j] = b' ';
                            j += 1;
                        }
                        changed = true;
                        continue;
                    }
                    j += 2;
                    continue;
                }
                if bytes[j] == quote {
                    j += 1;
                    break;
                }
                j += 1;
            }
            i = j;
            continue;
        }
        i += 1;
    }

    // SCSS `#$name` interpolation shorthand is rejected by the parser.
    let mut i = 0usize;
    while i + 1 < len {
        if let Some(next) = skip_string_or_comment(&bytes, i) {
            i = next;
            continue;
        }
        if bytes[i] == b'#' && bytes[i + 1] == b'$' {
            bytes[i] = b'x';
            bytes[i + 1] = b'x';
            changed = true;
            i += 2;
            continue;
        }
        i += 1;
    }

    let mut i = 0usize;
    while i < len {
        if let Some(next) = skip_string_or_comment(&bytes, i) {
            i = next;
        } else if bytes[i] == b'@' {
            let name_start = i + 1;
            let mut name_end = name_start;
            while name_end < len
                && (bytes[name_end].is_ascii_alphanumeric()
                    || bytes[name_end] == b'-'
                    || bytes[name_end] == b'_'
                    || bytes[name_end] >= 0x80)
            {
                name_end += 1;
            }
            let name = &input[name_start..name_end];
            let after = bytes[name_end..]
                .iter()
                .position(|&b| !b.is_ascii_whitespace())
                .map_or(len, |offset| name_end + offset);
            let needs_unknown_name = [
                "else",
                "elseif",
                "import",
                "use",
                "forward",
                "supports",
                "property",
                "function",
                "mixin",
                "media",
                "container",
                "page",
                "layer",
                "scope",
                "font-feature-values",
                "custom-media",
            ]
            .iter()
            .any(|keyword| name.eq_ignore_ascii_case(keyword));
            let _ = after;
            if needs_unknown_name && name_end > name_start {
                bytes[name_end - 1] = b'x';
                changed = true;
            }
            i = name_end;
        } else {
            i += 1;
        }
    }

    // `, or (` inside a media query list: Stylelint's PostCSS parser tolerates
    // the stray `or` keyword, while this parser stops before the next query.
    let mut i = 0usize;
    while i < len {
        if let Some(next) = skip_string_or_comment(&bytes, i) {
            i = next;
            continue;
        }
        if bytes[i] == b',' {
            let mut j = i + 1;
            while j < len && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            if bytes
                .get(j..j + 2)
                .is_some_and(|word| word.eq_ignore_ascii_case(b"or"))
                && bytes.get(j + 2).is_some_and(|b| b.is_ascii_whitespace())
            {
                bytes[j] = b' ';
                bytes[j + 1] = b' ';
                changed = true;
                i = j + 2;
                continue;
            }
        }
        i += 1;
    }

    // Replace preprocessor URL argument text that the tokenizer rejects as a bad URL.
    let mut i = 0usize;
    while i < len {
        if let Some(next) = skip_string_or_comment(&bytes, i) {
            i = next;
            continue;
        }
        let ident_start = i;
        while i < len && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'-' || bytes[i] == b'_')
        {
            i += 1;
        }
        if i > ident_start
            && input[ident_start..i].eq_ignore_ascii_case("url")
            && bytes.get(i) == Some(&b'(')
        {
            let open = i;
            let mut close = open + 1;
            while close < len {
                if let Some(next) = skip_string_or_comment(&bytes, close) {
                    close = next;
                    continue;
                }
                if bytes[close] == b')' {
                    break;
                }
                close += 1;
            }
            if close < len {
                let content = &input[open + 1..close];
                if content.contains(['$', '+']) && content.len() >= 3 {
                    bytes[open + 1..close].fill(b' ');
                    bytes[open + 1..open + 4].copy_from_slice(b"\"x\"");
                    changed = true;
                }
                i = close + 1;
                continue;
            }
        }
        if i == ident_start {
            i += 1;
        }
    }

    // Blank unmatched closing parentheses in a declaration value.
    let mut seen_colon = false;
    let mut paren_depth = 0usize;
    let mut i = 0usize;
    while i < len {
        if let Some(next) = skip_string_or_comment(&bytes, i) {
            i = next;
            continue;
        }
        match bytes[i] {
            b'(' => paren_depth += 1,
            b')' if paren_depth > 0 => paren_depth -= 1,
            b')' if seen_colon => {
                bytes[i] = b'x';
                changed = true;
            }
            b':' => seen_colon = true,
            b'{' | b'}' | b';' => {
                seen_colon = false;
                paren_depth = 0;
            }
            _ => {}
        }
        i += 1;
    }

    if syntax == Syntax::Css {
        // PostCSS's CSS tokenizer leaves `//` as plain tokens; the parser treats
        // the line as selector or declaration text and fails. Blank the rest of
        // the line so the surrounding rule still parses.
        let mut i = 0usize;
        while i + 1 < len {
            if let Some(next) = skip_string_or_comment(&bytes, i) {
                i = next;
                continue;
            }
            if bytes[i] == b'/' && bytes[i + 1] == b'/' {
                let previous = i.checked_sub(1).and_then(|at| bytes.get(at)).copied();
                if !matches!(previous, Some(b':' | b'(')) {
                    bytes[i] = b' ';
                    bytes[i + 1] = b' ';
                    i += 2;
                    while i < len && !matches!(bytes[i], b'\n' | b'\r') {
                        if !matches!(bytes[i], b'{' | b'}' | b';') {
                            bytes[i] = b' ';
                        }
                        i += 1;
                    }
                    changed = true;
                    continue;
                }
            }
            i += 1;
        }
    }

    if syntax == Syntax::Less {
        // Less allows `$name` in a declaration where the parser expects a
        // standard property token.
        let mut i = 0usize;
        while i < len {
            if let Some(next) = skip_string_or_comment(&bytes, i) {
                i = next;
                continue;
            }
            if bytes[i] == b'$' {
                bytes[i] = b'x';
                changed = true;
            }
            i += 1;
        }
        // `&:extend(%placeholder);` has no CSS equivalent; blank the statement.
        let mut i = 0usize;
        while i + 8 <= len {
            if let Some(next) = skip_string_or_comment(&bytes, i) {
                i = next;
                continue;
            }
            if bytes[i] == b':' && bytes[i..i + 8].eq_ignore_ascii_case(b":extend(") {
                let mut depth = 1usize;
                let mut j = i + 8;
                while j < len && depth > 0 {
                    if let Some(next) = skip_string_or_comment(&bytes, j) {
                        j = next;
                        continue;
                    }
                    match bytes[j] {
                        b'(' => depth += 1,
                        b')' => depth -= 1,
                        _ => {}
                    }
                    j += 1;
                }
                if depth == 0 {
                    let mut k = j;
                    while k < len && bytes[k].is_ascii_whitespace() {
                        k += 1;
                    }
                    if k < len && bytes[k] == b';' {
                        let mut start = i;
                        while start > 0 && !matches!(bytes[start - 1], b'{' | b'}' | b';') {
                            start -= 1;
                        }
                        for byte in &mut bytes[start..=k] {
                            if !matches!(*byte, b'\n' | b'\r') {
                                *byte = b' ';
                            }
                        }
                        changed = true;
                        i = k + 1;
                        continue;
                    }
                }
            }
            i += 1;
        }
    }

    changed.then(|| String::from_utf8(bytes).ok()).flatten()
}

/// Writes a valid CSS identifier of exactly `slice.len()` bytes into `slice`.
/// Returns `false` when no replacement was written.
fn fill_placeholder_ident(slice: &mut [u8]) -> bool {
    let len = slice.len();
    if len == 0 {
        return false;
    }
    let original = slice.to_vec();
    if len == 1 {
        slice[0] = if original[0] == b'a' { b'b' } else { b'a' };
    } else if len.is_multiple_of(2) {
        for pair in slice.as_chunks_mut::<2>().0 {
            pair[0] = b'\\';
            pair[1] = b'x';
        }
        if slice == original.as_slice() {
            for pair in slice.as_chunks_mut::<2>().0 {
                pair[1] = b'y';
            }
        }
    } else {
        slice[0] = b'a';
        for pair in slice[1..].as_chunks_mut::<2>().0 {
            pair[0] = b'\\';
            pair[1] = b'x';
        }
        if slice == original.as_slice() {
            for pair in slice[1..].as_chunks_mut::<2>().0 {
                pair[1] = b'y';
            }
        }
    }
    slice != original.as_slice()
}

fn is_simple_ident(bytes: &[u8]) -> bool {
    !bytes.is_empty()
        && (bytes[0].is_ascii_alphabetic() || bytes[0] == b'_' || bytes[0] == b'-')
        && bytes[1..]
            .iter()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(*byte, b'_' | b'-'))
}

fn first_significant_byte(bytes: &[u8], start: usize, end: usize) -> Option<usize> {
    let mut i = start;
    loop {
        while i < end && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= end {
            return None;
        }
        if bytes[i] == b'/' && i + 1 < end && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < end && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(end);
            continue;
        }
        if bytes[i] == b'/' && i + 1 < end && bytes[i + 1] == b'/' {
            i += 2;
            while i < end && !matches!(bytes[i], b'\n' | b'\r') {
                i += 1;
            }
            continue;
        }
        return Some(i);
    }
}

/// Skips a `#{...}`, `@{...}` or `${...}` interpolation starting at `open`.
fn skip_interpolation(bytes: &[u8], open: usize) -> usize {
    let len = bytes.len();
    let mut depth = 1usize;
    let mut i = open.saturating_add(1);
    while i < len && depth > 0 {
        if let Some(next) = skip_string_or_comment(bytes, i) {
            i = next;
            continue;
        }
        match bytes[i] {
            b'{' => depth += 1,
            b'}' => depth -= 1,
            _ => {}
        }
        i += 1;
    }
    i
}

fn is_interpolation_start(bytes: &[u8], at: usize) -> bool {
    bytes
        .get(at)
        .is_some_and(|byte| matches!(*byte, b'#' | b'@' | b'$'))
        && bytes.get(at + 1) == Some(&b'{')
}

/// Replaces the selector around a parser error with a same-length placeholder
/// identifier. The AST spans still match the original selector text, which rules
/// read with `ctx.slice`; the original text stays untouched for diagnostics.
fn neutralize_selector(source: &str, error_start: usize) -> Option<String> {
    let bytes = source.as_bytes();
    let len = bytes.len();
    let mut i = error_start.min(len);
    let mut brace = None;
    while i < len {
        if let Some(next) = skip_string_or_comment(bytes, i) {
            i = next;
            continue;
        }
        if is_interpolation_start(bytes, i) {
            i = skip_interpolation(bytes, i + 1);
            continue;
        }
        match bytes[i] {
            b'{' => {
                brace = Some(i);
                break;
            }
            b'}' | b';' => return None,
            _ => i += 1,
        }
    }
    let brace = brace?;
    let mut end = brace;
    while end > 0 && bytes[end - 1].is_ascii_whitespace() {
        end -= 1;
    }
    // Find the start of the statement holding `brace`.
    let mut statement_start = 0usize;
    let mut i = 0usize;
    while i < brace {
        if let Some(next) = skip_string_or_comment(bytes, i) {
            i = next;
            continue;
        }
        if is_interpolation_start(bytes, i) {
            i = skip_interpolation(bytes, i + 1);
            continue;
        }
        match bytes[i] {
            b'{' | b'}' | b';' => statement_start = i + 1,
            _ => {}
        }
        i += 1;
    }
    let start = first_significant_byte(bytes, statement_start, end)?;
    if start >= end || is_simple_ident(&bytes[start..end]) {
        return None;
    }
    if bytes[start] == b'@' {
        return None;
    }
    let mut out = bytes.to_vec();
    if !fill_placeholder_ident(&mut out[start..end]) {
        return None;
    }
    String::from_utf8(out).ok()
}

/// Blanks the balanced `{ ... }` block whose opening brace is at `start`.
fn blank_braced_block(bytes: &mut [u8], start: usize) -> bool {
    let len = bytes.len();
    if start >= len || bytes[start] != b'{' {
        return false;
    }
    let mut depth = 0usize;
    let mut i = start;
    while i < len {
        if let Some(next) = skip_string_or_comment(bytes, i) {
            i = next;
            continue;
        }
        match bytes[i] {
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    for byte in &mut bytes[start..=i] {
                        if !matches!(*byte, b'\n' | b'\r') {
                            *byte = b' ';
                        }
                    }
                    return true;
                }
            }
            _ => {}
        }
        i += 1;
    }
    false
}

/// Patch a single fatal parse error in `source` without changing its byte length.
fn patch_parse_error(source: &str, error: &ParseError) -> Option<String> {
    let bytes = source.as_bytes();
    let start = (error.span.start as usize).min(bytes.len());
    let end = (error.span.end as usize).min(bytes.len());
    let mut out = bytes.to_vec();
    match &error.kind {
        ErrorKind::Unexpected(";", _) | ErrorKind::ExpectComponentValue
            if start > 0
                && (matches!(error.kind, ErrorKind::Unexpected(";", _))
                    || bytes.get(start) == Some(&b'@')) =>
        {
            let mut position = start;
            while position > 0 && bytes[position - 1].is_ascii_whitespace() {
                position -= 1;
            }
            if position < start {
                out[position] = b';';
                return String::from_utf8(out).ok();
            }
        }
        ErrorKind::ExpectSimpleSelector if start < bytes.len() && bytes[start] == b'{' => {
            // Trailing comma before `{`: PostCSS drops the empty selector slot.
            let mut comma = start;
            while comma > 0 && bytes[comma - 1].is_ascii_whitespace() {
                comma -= 1;
            }
            if comma > 0 && bytes[comma - 1] == b',' {
                out[comma - 1] = b' ';
                return String::from_utf8(out).ok();
            }
        }
        ErrorKind::ExpectImportantAnnotation if start < bytes.len() && bytes[start] == b'!' => {
            out[start] = b' ';
            return String::from_utf8(out).ok();
        }
        ErrorKind::ExpectKeyframeBlock if start < bytes.len() && bytes[start] == b'.' => {
            out[start] = b' ';
            return String::from_utf8(out).ok();
        }
        ErrorKind::ExpectRule if start < bytes.len() && bytes[start] == b'{' => {
            if blank_braced_block(&mut out, start) {
                return String::from_utf8(out).ok();
            }
        }
        ErrorKind::ExpectOneOf(_, actual) if matches!(*actual, "$var" | "%") && start < end => {
            if matches!(bytes[start], b'$' | b'%') {
                out[start] = b'x';
                return String::from_utf8(out).ok();
            }
        }
        ErrorKind::UnexpectedWhitespace if start > 0 => {
            let mut colon = start;
            while colon > 0 && bytes[colon - 1].is_ascii_whitespace() {
                colon -= 1;
            }
            if colon > 0 && bytes[colon - 1] == b':' {
                let mut name_start = colon - 1;
                while name_start > 0
                    && (bytes[name_start - 1].is_ascii_alphanumeric()
                        || matches!(bytes[name_start - 1], b'-' | b'_'))
                {
                    name_start -= 1;
                }
                if name_start > 0 && bytes[name_start - 1] == b'.' {
                    out[name_start - 1] = b'x';
                    return String::from_utf8(out).ok();
                }
            }
        }
        _ => {}
    }
    neutralize_selector(source, start)
}

/// Everything one lint run needs besides the text.
struct Run<'r> {
    syntax: Syntax,
    rules: &'r RuleSet,
    quiet: bool,
    options: &'r LintOptions,
    scope: &'r DisableScope,
    collect_fixes: bool,
}

impl Run<'_> {
    /// Parses `parse_source` and lints the result against `input`.
    ///
    /// `parse_source` is `input` itself, or a same-length sanitized copy of it.
    fn parse_and_lint<'a>(
        &self,
        input: &'a str,
        parse_source: &str,
        path: Option<&'a Path>,
    ) -> Result<LintPass, ParseError> {
        let allocator = Allocator::default();
        let mut parser = ParserBuilder::new(&allocator, parse_source)
            .syntax(self.syntax)
            .comments()
            .build();
        let stylesheet = parser.parse::<Stylesheet>()?;
        Ok(self.lint(
            input,
            &stylesheet,
            parser.comments(),
            parser.recoverable_errors(),
            path,
        ))
    }

    fn lint<'a>(
        &self,
        input: &'a str,
        stylesheet: &'a Stylesheet<'a>,
        comments: &'a [Comment<'a>],
        recoverable_errors: &'a [ParseError],
        path: Option<&'a Path>,
    ) -> LintPass {
        let source = input.strip_prefix('\u{feff}').unwrap_or(input);
        let bom_len = (input.len() - source.len()) as u32;

        let semantic = CssSemantic::build(
            source,
            self.syntax,
            stylesheet,
            comments,
            recoverable_errors,
        );
        let line_index = semantic.line_index();
        let disables = DisableDirectives::parse(comments, source, line_index, self.options);
        let mut ctx = LintContext::new(
            source,
            stylesheet,
            comments,
            line_index,
            &disables,
            bom_len != 0,
            self.syntax,
        )
        .with_quiet(self.quiet)
        .with_language(&self.options.language)
        .with_path(path)
        .with_nodes(semantic.nodes());
        execute_rules(&self.rules.active, &semantic, &mut ctx);

        let (fixes, fixers) = if self.collect_fixes {
            (ctx.fixes(), ctx.fixer_counts())
        } else {
            (Vec::new(), Vec::new())
        };
        let mut warnings = ctx.into_warnings(self.quiet);
        // `ctx` is gone, so every `is_suppressed` call has already recorded its
        // `(rule, line)` pair.
        if disables.has_directives() {
            for diagnostic in disables.collect_disable_diagnostics(self.options, self.scope) {
                if self.quiet && diagnostic.severity.as_str() == "warning" {
                    continue;
                }
                warnings.push(disable_warning(diagnostic, source, line_index));
            }
        }

        let mut pass = LintPass {
            warnings,
            fixes,
            fixers,
            applied_fixers: Vec::new(),
            parse_error: None,
            syntax_errors: recoverable_errors.len(),
        };

        // Rules saw offsets into the BOM-less text; fix consumers apply them to `input`.
        if bom_len != 0 {
            for fix in pass
                .fixes
                .iter_mut()
                .chain(pass.warnings.iter_mut().filter_map(|w| w.fix.as_mut()))
            {
                for edit in &mut fix.edits {
                    edit.span.start += bom_len;
                    edit.span.end += bom_len;
                }
            }
        }
        pass
    }
}

/// Lints with default run options: no `ignoreDisables`, no `report*Disables`.
#[cfg(test)]
pub(crate) fn lint_once(input: &str, syntax: Syntax, rules: &RuleSet, quiet: bool) -> LintPass {
    lint_once_with(
        input,
        syntax,
        rules,
        quiet,
        &LintOptions::default(),
        &DisableScope::default(),
    )
}

/// Lints with resolved run options (`ignoreDisables`, `configurationComment`,
/// `report*Disables`, `languageOptions`).
///
/// A fatal syntax error yields a pass with `parse_error` set. Before giving up, the text is
/// retried with constructs `oxc_css_parser` rejects but PostCSS accepts neutralized (exotic
/// Unicode whitespace, `@charset` rules); the rules still read the original text.
///
/// If every retry fails, the rules run over an empty tree and the full text, so rules that
/// scan the raw text still report next to the `CssSyntaxError` (deviation D10).
#[cfg(test)]
pub(crate) fn lint_once_with(
    input: &str,
    syntax: Syntax,
    rules: &RuleSet,
    quiet: bool,
    options: &LintOptions,
    scope: &DisableScope,
) -> LintPass {
    lint_once_with_path(input, syntax, rules, quiet, options, scope, None, true)
}

pub(crate) fn lint_once_with_path<'a>(
    input: &'a str,
    syntax: Syntax,
    rules: &RuleSet,
    quiet: bool,
    options: &LintOptions,
    scope: &DisableScope,
    path: Option<&'a Path>,
    collect_fixes: bool,
) -> LintPass {
    let run = Run {
        syntax,
        rules,
        quiet,
        options,
        scope,
        collect_fixes,
    };
    let err = match run.parse_and_lint(input, input, path) {
        Ok(pass) => return pass,
        Err(err) => err,
    };
    // Retry top-level `:...` input as the empty stylesheet PostCSS's empty-name
    // declaration represents; rules scanning raw text still read `input`.
    if is_top_level_colon_declaration(input) {
        let blanked = " ".repeat(input.len());
        if let Ok(pass) = run.parse_and_lint(input, &blanked, path) {
            return pass;
        }
    }
    // Retry with exotic Unicode whitespace replaced by ASCII spaces of the same byte length.
    let sanitized = replace_unicode_whitespace(input);
    if let Some(sanitized) = &sanitized
        && let Ok(pass) = run.parse_and_lint(input, sanitized, path)
    {
        return pass;
    }
    // Retry with `@charset` rules blanked out: the parser is stricter than PostCSS about them.
    let base = sanitized.as_deref().unwrap_or(input);
    if let Some(blanked) = blank_charset_rules(base)
        && let Ok(pass) = run.parse_and_lint(input, &blanked, path)
    {
        return pass;
    }
    // Retry with constructs PostCSS accepts but the parser rejects neutralized in place.
    let (mut candidate, mut current_error) = match sanitize_parser_rejects(base, syntax) {
        Some(sanitized) => match run.parse_and_lint(input, &sanitized, path) {
            Ok(pass) => return pass,
            Err(error) => (sanitized, error),
        },
        None => (base.to_owned(), err.clone()),
    };
    // Keep patching the next fatal error (such as a missing semicolon before the
    // statement the parser stopped at) until the file parses or no patch applies.
    for _ in 0..32 {
        let Some(patched) = patch_parse_error(&candidate, &current_error) else {
            break;
        };
        match run.parse_and_lint(input, &patched, path) {
            Ok(pass) => return pass,
            Err(error) => {
                candidate = patched;
                current_error = error;
            }
        }
    }
    // No retry helped: run the rules over an empty tree and the full text, so that rules
    // scanning the raw text still report, then attach the syntax error (D10).
    let mut pass = run.parse_and_lint(input, "", path).unwrap_or_default();
    pass.parse_error = Some(syntax_error_warning(input, &err));
    pass
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Config, ConfigStore};
    use crate::lint::LintPatch;

    const BOM: char = '\u{feff}';
    const RULES: &str = r#""rules":{"block-no-empty":true}"#;

    /// One lint pass for `source` under the given JSON config.
    fn lint_with(source: &str, config: &str, quiet: bool) -> LintPass {
        let store = ConfigStore::new(Config::from_json_str(config).unwrap(), LintPatch::default());
        let resolved = store.resolve(None);
        lint_once_with(
            source,
            Syntax::Css,
            resolved.rule_set(),
            quiet,
            &resolved.options,
            &resolved.disable_scope,
        )
    }

    fn lint(source: &str, config: &str) -> LintPass {
        lint_with(source, config, false)
    }

    /// Warnings for `source` under the given JSON config.
    fn warnings(source: &str, config: &str) -> Vec<StylelintWarning> {
        lint(source, config).into_warnings()
    }

    /// Names of the rules that fired for `source` under the given JSON config.
    fn fired(source: &str, config: &str) -> Vec<&'static str> {
        warnings(source, config)
            .into_iter()
            .map(|w| w.rule)
            .collect()
    }

    fn positions(warnings: &[StylelintWarning]) -> Vec<(usize, usize, usize, usize, &'static str)> {
        warnings
            .iter()
            .map(|w| (w.line, w.column, w.end_line, w.end_column, w.rule))
            .collect()
    }

    // ---- disable comments ------------------------------------------------------------

    #[test]
    fn disable_next_line_suppresses_and_counts_as_used() {
        let config = format!(r#"{{{RULES},"reportNeedlessDisables":true}}"#);
        let rules = fired(
            "/* stylelint-disable-next-line block-no-empty */\na {}\n",
            &config,
        );
        assert!(!rules.contains(&"block-no-empty"));
        assert!(!rules.contains(&"--report-needless-disables"));
    }

    #[test]
    fn needless_disable_is_reported() {
        let config = format!(r#"{{{RULES},"reportNeedlessDisables":true}}"#);
        let rules = fired(
            "/* stylelint-disable block-no-empty */\na { color: red; }\n",
            &config,
        );
        assert!(rules.contains(&"--report-needless-disables"));
    }

    #[test]
    fn needless_disable_warning_points_at_the_directive() {
        let config = format!(r#"{{{RULES},"reportNeedlessDisables":true}}"#);
        let found = warnings(
            "/* stylelint-disable block-no-empty */\na { color: red; }\n",
            &config,
        );
        let needless = found
            .iter()
            .find(|w| w.rule == "--report-needless-disables")
            .expect("the needless disable must be reported");
        assert_eq!(needless.line, 1);
        assert_eq!(needless.text, "Needless disable for \"block-no-empty\"");
    }

    #[test]
    fn reports_are_off_by_default() {
        let config = format!("{{{RULES}}}");
        let rules = fired(
            "/* stylelint-disable block-no-empty */\na { color: red; }\n",
            &config,
        );
        assert!(rules.iter().all(|rule| !rule.starts_with("--")));
    }

    #[test]
    fn ignore_disables_still_counts_the_directive_as_used() {
        let config = format!(r#"{{{RULES},"ignoreDisables":true,"reportNeedlessDisables":true}}"#);
        let rules = fired(
            "/* stylelint-disable-next-line block-no-empty */\na {}\n",
            &config,
        );
        assert!(rules.contains(&"block-no-empty"));
        assert!(!rules.contains(&"--report-needless-disables"));
    }

    #[test]
    fn a_quiet_warning_does_not_make_a_directive_useful() {
        let config = r#"{"rules":{"block-no-empty":[true,{"severity":"warning"}]},"reportNeedlessDisables":true}"#;
        let source = "/* stylelint-disable-next-line block-no-empty */\na {}\n";
        let rules: Vec<_> = lint_with(source, config, true)
            .into_warnings()
            .into_iter()
            .map(|w| w.rule)
            .collect();
        assert_eq!(rules, ["--report-needless-disables"]);
    }

    #[test]
    fn ignore_disables_keeps_suppressed_warnings() {
        let config = format!(r#"{{{RULES},"ignoreDisables":true}}"#);
        let rules = fired(
            "/* stylelint-disable-next-line block-no-empty */\na {}\n",
            &config,
        );
        assert!(rules.contains(&"block-no-empty"));
    }

    #[test]
    fn invalid_scope_disable_is_reported() {
        let config = format!(r#"{{{RULES},"reportInvalidScopeDisables":true}}"#);
        let rules = fired(
            "/* stylelint-disable foo-bar */\na { color: red; }\n",
            &config,
        );
        assert!(rules.contains(&"--report-invalid-scope-disables"));
    }

    #[test]
    fn descriptionless_and_unscoped_disables_are_reported() {
        let config = format!(
            r#"{{{RULES},"reportDescriptionlessDisables":true,"reportUnscopedDisables":true}}"#
        );
        let rules = fired("/* stylelint-disable */\na {}\n", &config);
        assert!(rules.contains(&"--report-descriptionless-disables"));
        assert!(rules.contains(&"--report-unscoped-disables"));

        let rules = fired("/* stylelint-disable -- why */\na {}\n", &config);
        assert!(!rules.contains(&"--report-descriptionless-disables"));
    }

    #[test]
    fn per_rule_report_disables_flags_the_directive() {
        let config = r#"{"rules":{"block-no-empty":[true,{"reportDisables":true}]}}"#;
        let rules = fired(
            "/* stylelint-disable-next-line block-no-empty */\na {}\n",
            config,
        );
        assert!(rules.contains(&"reportDisables"));
    }

    #[test]
    fn a_file_without_rules_still_reports_needless_disables() {
        let config = r#"{"rules":{},"reportNeedlessDisables":true}"#;
        let rules = fired("/* stylelint-disable */\na { color: red; }\n", config);
        assert!(rules.contains(&"--report-needless-disables"));
    }

    // ---- rule engines ----------------------------------------------------------------

    #[test]
    fn rule_runs_through_the_engine() {
        let rules = fired(
            "/**/\na { color: red; }\n",
            r#"{"rules":{"comment-no-empty":true}}"#,
        );
        assert_eq!(rules, ["comment-no-empty"]);
    }

    #[test]
    fn disabled_rule_does_not_run() {
        let rules = fired("/**/\n", r#"{"rules":{"comment-no-empty":null}}"#);
        assert!(rules.is_empty());
    }

    #[test]
    fn rule_respects_disable_directives() {
        let rules = fired(
            "/* stylelint-disable-next-line comment-no-empty */\n/**/\n",
            r#"{"rules":{"comment-no-empty":true}}"#,
        );
        assert!(rules.is_empty());
    }

    #[test]
    fn multiple_rules_run_together() {
        let rules = fired(
            "/**/\na {}\n",
            r#"{"rules":{"comment-no-empty":true,"block-no-empty":true}}"#,
        );
        assert_eq!(rules, ["comment-no-empty", "block-no-empty"]);
    }

    /// Severity and custom message must reach every rule.
    #[test]
    fn severity_and_custom_message_apply_to_rules() {
        for rule in ["comment-no-empty", "block-no-empty"] {
            let config = format!(
                r#"{{"rules":{{"{rule}":[true,{{"severity":"warning","message":"custom"}}]}}}}"#
            );
            let found = warnings("/**/\na {}\n", &config);
            assert_eq!(found.len(), 1, "{rule}");
            assert_eq!(found[0].severity, "warning", "{rule}");
            assert_eq!(found[0].text, format!("custom ({rule})"), "{rule}");
        }
    }

    #[test]
    fn quiet_mode_drops_warnings_but_keeps_errors() {
        let config =
            r#"{"rules":{"block-no-empty":[true,{"severity":"warning"}],"comment-no-empty":true}}"#;
        let source = "/**/\na {}\n";
        let loud: Vec<_> = lint_with(source, config, false)
            .into_warnings()
            .into_iter()
            .map(|w| w.rule)
            .collect();
        assert!(loud.contains(&"block-no-empty"));
        assert!(loud.contains(&"comment-no-empty"));

        let quiet: Vec<_> = lint_with(source, config, true)
            .into_warnings()
            .into_iter()
            .map(|w| w.rule)
            .collect();
        assert_eq!(quiet, ["comment-no-empty"]);
    }

    // ---- syntax errors ---------------------------------------------------------------

    /// Inputs that are likely to be fatal for the parser.
    /// If the test below reports that none is fatal, copy an input from the runner tests.
    const BROKEN: [&str; 6] = ["a { color: red", "}", "@media", "a {", "{", "a { b: ( }"];

    #[test]
    fn a_fatal_syntax_error_leaves_tree_based_rules_silent() {
        let configs = [
            r#"{"rules":{"block-no-empty":true,"comment-no-empty":true}}"#,
            r#"{"rules":{}}"#,
        ];
        let mut fatal = 0;
        for config in configs {
            for source in BROKEN {
                let pass = lint(source, config);
                let Some(error) = &pass.parse_error else {
                    continue;
                };
                fatal += 1;
                assert_eq!(error.rule, "CssSyntaxError", "{source:?}");
                assert!(error.text.ends_with("(CssSyntaxError)"), "{source:?}");
                assert!(pass.warnings.is_empty(), "{source:?}");
                assert!(pass.fixes.is_empty(), "{source:?}");
                let all = pass.into_warnings();
                assert_eq!(all.len(), 1, "{source:?}");
                assert_eq!(all[0].rule, "CssSyntaxError", "{source:?}");
            }
        }
        assert!(
            fatal > 0,
            "none of the samples is a fatal syntax error; use an input from the runner tests"
        );
    }

    #[test]
    fn unmatched_closing_parentheses_in_values_do_not_make_the_file_fatal() {
        let config = r#"{"rules":{"length-zero-no-unit":true}}"#;
        let source = "a { right: clamp(50rem, 50vw, 0rem))); }\nb { color: ); }\n";
        let pass = lint(source, config);
        assert!(pass.parse_error.is_none(), "{:?}", pass.parse_error);
        assert!(
            pass.warnings.iter().all(|w| w.rule != "CssSyntaxError"),
            "{:?}",
            pass.warnings
        );
    }

    #[test]
    fn a_trailing_comma_in_a_selector_list_is_tolerated_like_postcss() {
        let config = r#"{"rules":{"no-descending-specificity":true}}"#;
        let source = "b a, { color: red; } a, { color: red; }";
        let pass = lint(source, config);
        assert!(pass.parse_error.is_none(), "{:?}", pass.parse_error);
        assert_eq!(pass.warnings.len(), 1, "{:?}", pass.warnings);
        assert_eq!(pass.warnings[0].line, 1);
        assert_eq!(pass.warnings[0].column, 22);
    }

    #[test]
    fn a_top_level_colon_declaration_is_not_a_fatal_error() {
        let config =
            r#"{"rules":{"selector-no-qualifying-type":true,"no-irregular-whitespace":true}}"#;
        for source in [":lang(a.bar)", ":lang(\"en\u{a0}us \")"] {
            let pass = lint(source, config);
            assert!(
                pass.parse_error.is_none(),
                "{source:?}: {:?}",
                pass.parse_error
            );
            assert!(pass.warnings.is_empty(), "{source:?}: {:?}", pass.warnings);
        }
    }

    // ---- BOM -------------------------------------------------------------------------

    const BOM_CONFIG: &str = r#"{"rules":{"block-no-empty":true,"length-zero-no-unit":true}}"#;
    const BOM_SOURCE: &str = "a {}\nb { margin: 0px; }\n";

    #[test]
    fn a_bom_does_not_shift_reported_positions() {
        let plain = lint(BOM_SOURCE, BOM_CONFIG);
        let with_bom = lint(&format!("{BOM}{BOM_SOURCE}"), BOM_CONFIG);
        assert!(!plain.warnings.is_empty());
        assert_eq!(positions(&plain.warnings), positions(&with_bom.warnings));
    }

    #[test]
    fn fix_spans_account_for_a_leading_bom() {
        let plain = lint(BOM_SOURCE, BOM_CONFIG);
        let with_bom = lint(&format!("{BOM}{BOM_SOURCE}"), BOM_CONFIG);
        let spans = |pass: &LintPass| -> Vec<(u32, u32)> {
            pass.fixes
                .iter()
                .flat_map(|fix| &fix.edits)
                .map(|edit| (edit.span.start, edit.span.end))
                .collect()
        };
        assert!(
            !plain.fixes.is_empty(),
            "length-zero-no-unit should offer a fix; pick another fixable rule"
        );
        let shift = BOM.len_utf8() as u32;
        let expected: Vec<_> = spans(&plain)
            .into_iter()
            .map(|(start, end)| (start + shift, end + shift))
            .collect();
        assert_eq!(spans(&with_bom), expected);
    }

    // ---- LintPass --------------------------------------------------------------------

    #[test]
    fn into_warnings_keeps_report_order_and_appends_the_parse_error() {
        let at = |line, column, rule| StylelintWarning {
            line,
            column,
            end_line: line,
            end_column: column,
            rule,
            severity: "error",
            text: String::new(),
            fix: None,
        };
        let pass = LintPass {
            warnings: vec![at(2, 1, "b"), at(1, 5, "z"), at(1, 5, "a"), at(1, 1, "m")],
            parse_error: Some(at(1, 3, "CssSyntaxError")),
            ..LintPass::default()
        };
        let order: Vec<&str> = pass.into_warnings().iter().map(|w| w.rule).collect();
        assert_eq!(order, ["b", "z", "a", "m", "CssSyntaxError"]);
    }

    // ---- @charset retry --------------------------------------------------------------

    #[test]
    fn blanking_keeps_the_byte_length_and_hides_only_charset_rules() {
        let input = "@charset utf-8;\na { content: \"@charset x;\"; } /* @charset y; */\n@CHARSET \"é\" {}\nb {}";
        let blanked = blank_charset_rules(input).unwrap();
        assert_eq!(blanked.len(), input.len());
        assert!(blanked.starts_with(&format!("{}\n", " ".repeat(15))));
        assert!(blanked.contains("content: \"@charset x;\""));
        assert!(blanked.contains("/* @charset y; */"));
        assert!(!blanked.contains("CHARSET"));
        assert!(blanked.ends_with("\nb {}"));
    }

    #[test]
    fn blanking_stops_at_the_semicolon_the_block_a_brace_or_the_end() {
        let spaces = |count| " ".repeat(count);
        assert_eq!(
            blank_charset_rules("@charset \"a\";b{}").unwrap(),
            format!("{}b{{}}", spaces(13))
        );
        assert_eq!(
            blank_charset_rules("@charset \"a\" {x{}}b{}").unwrap(),
            format!("{}b{{}}", spaces(18))
        );
        assert_eq!(
            blank_charset_rules("a{@charset \"a\"}").unwrap(),
            format!("a{{{}}}", spaces(12))
        );
        assert_eq!(blank_charset_rules("@charset \"a\"").unwrap(), spaces(12));
    }

    #[test]
    fn blanking_ignores_text_that_is_not_a_charset_rule() {
        for input in [
            "a{}",
            "@charsets x;",
            "@charse",
            "a { content: \"@charset x\" }",
        ] {
            assert_eq!(blank_charset_rules(input), None, "{input:?}");
        }
    }

    #[test]
    fn a_charset_prelude_the_parser_rejects_does_not_hide_the_rest_of_the_file() {
        let config = r#"{"rules":{"at-charset-rule-no-invalid":true,"block-no-empty":true}}"#;
        let pass = lint("@charset utf-8;\na {}\n", config);
        assert!(pass.parse_error.is_none(), "{:?}", pass.parse_error);
        assert_eq!(
            fired("@charset utf-8;\na {}\n", config),
            ["at-charset-rule-no-invalid", "block-no-empty"]
        );
    }

    #[test]
    fn a_broken_file_stays_fatal_when_it_also_has_a_charset_rule() {
        let config = r#"{"rules":{"at-charset-rule-no-invalid":true}}"#;
        let mut checked = 0;
        for source in BROKEN {
            if lint(source, config).parse_error.is_none() {
                continue;
            }
            checked += 1;
            let pass = lint(&format!("@charset utf-8;\n{source}"), config);
            assert!(pass.parse_error.is_some(), "{source:?}");
        }
        assert!(checked > 0, "none of the samples is a fatal syntax error");
    }

    #[test]
    fn a_fatal_syntax_error_still_runs_text_scanning_rules_differs_from_stylelint() {
        // Stylelint reports only the `CssSyntaxError` here (D10); the fallback also
        // runs raw-text rules over the original source.
        let config = r#"{"rules":{"string-no-newline":true}}"#;
        let pass = lint("}\na { content: 'one\ntwo'; }", config);
        assert!(pass.parse_error.is_some());
        assert_eq!(pass.warnings.len(), 1, "{:?}", pass.warnings);
        assert_eq!(pass.warnings[0].rule, "string-no-newline");
    }

    #[test]
    fn a_string_with_a_raw_newline_reports_without_a_fatal_error() {
        // PostCSS accepts a newline inside a string; the rule reports it and no
        // `CssSyntaxError` is produced.
        let config = r#"{"rules":{"string-no-newline":true}}"#;
        let pass = lint("a[href^='one\ntwo'] { display: block; }", config);
        assert!(pass.parse_error.is_none(), "{:?}", pass.parse_error);
        assert_eq!(pass.warnings.len(), 1, "{:?}", pass.warnings);
        assert_eq!(pass.warnings[0].rule, "string-no-newline");
    }

    // ---- exotic whitespace -----------------------------------------------------------

    #[test]
    fn exotic_whitespace_is_replaced_by_spaces_of_the_same_byte_length() {
        for ch in ['\u{a0}', '\u{2003}', '\u{3000}'] {
            let input = format!("a{ch}{{}}");
            let sanitized = replace_unicode_whitespace(&input).unwrap();
            assert_eq!(sanitized.len(), input.len(), "{ch:?}");
            assert_eq!(
                sanitized,
                format!("a{}{{}}", " ".repeat(ch.len_utf8())),
                "{ch:?}"
            );
        }
    }

    #[test]
    fn text_without_exotic_whitespace_is_left_alone() {
        for input in ["a { color: red; }", "é { content: \"日本\"; }", "a\tb\r\n"] {
            assert_eq!(replace_unicode_whitespace(input), None, "{input:?}");
        }
    }

    #[test]
    fn exotic_whitespace_never_causes_a_fatal_error() {
        for ch in ['\u{a0}', '\u{2003}', '\u{3000}'] {
            let source = format!("a {{{ch}color: red;{ch}}}\n");
            let pass = lint(&source, r#"{"rules":{"block-no-empty":true}}"#);
            assert!(pass.parse_error.is_none(), "{ch:?}: {:?}", pass.parse_error);
        }
    }
}
