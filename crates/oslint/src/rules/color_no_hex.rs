//! Disallow hex colors (`color-no-hex`).
//!
//! # Checked Constructs
//!
//! 1. **Declaration values**: Walks word and function nodes in CSS declaration
//!    values via a `postcss-value-parser`-compatible scanner.
//! 2. **Hex color words**: Reports any standalone word token matching
//!    `/^#[\da-z]+$/i` (including 3-, 4-, 6-, and 8-digit hex colors as well as
//!    malformed alphanumeric `#` tokens of other lengths).
//! 3. **Ignored constructs**: Ignores comments, quoted strings, `url(...)`
//!    function arguments (including fragment identifiers like
//!    `url(../fonts/dashicons.svg#dashicons)`), functions matching
//!    `ignoreFunctions`, and preprocessor interpolations such as `#$type-box`
//!    or `#{$var}`.

use crate::context::LintContext;
use crate::diagnostic::Severity;
use crate::rules::Rule;
use crate::utils::ast::decl_value_raw;
use oxc_css_parser::Span;
use oxc_css_parser::ast::Declaration;
use regex::Regex;
use serde_json::{Map, Value};

/// Matcher supporting exact strings or `/pattern/flags` regular expressions.
#[derive(Debug, Clone)]
enum StringOrRegex {
    /// Exact case-sensitive string match.
    Exact(String),
    /// Compiled regular expression match.
    Regex(Regex),
}

impl StringOrRegex {
    /// Parses a JSON string into either a slash-delimited regex or an exact string matcher.
    #[must_use]
    fn parse(s: &str) -> Option<Self> {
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

    /// Returns `true` if `candidate` matches this matcher.
    #[inline]
    #[must_use]
    fn is_match(&self, candidate: &str) -> bool {
        match self {
            Self::Exact(s) => s == candidate,
            Self::Regex(re) => re.is_match(candidate),
        }
    }
}

crate::define_stx_lint! {
    /// Disallow hex colors.
    ///
    /// Reports `#` tokens followed by ASCII alphanumeric characters (`/^#[\da-z]+$/i`)
    /// in declaration values, while ignoring `url(...)` arguments and functions
    /// matched by `ignoreFunctions`.
    "color-no-hex", restriction,
    short_description = "Disallow hex colors.";

    pub struct ColorNoHex {
        /// Function name matchers from `ignoreFunctions`.
        ignore_functions: Vec<StringOrRegex>,
        /// Diagnostic severity level.
        pub severity: Severity,
    }
}

impl ColorNoHex {
    /// Constructs the rule from primary and secondary configuration options.
    #[must_use]
    pub fn from_config(
        primary: &Value,
        secondary: Option<&Map<String, Value>>,
        severity: Severity,
    ) -> Option<Self> {
        if primary.as_bool() != Some(true) {
            return None;
        }

        let mut ignore_functions = Vec::new();
        if let Some(sec) = secondary
            && let Some(funcs_val) = sec.get("ignoreFunctions")
        {
            if let Some(s) = funcs_val.as_str() {
                if let Some(matcher) = StringOrRegex::parse(s) {
                    ignore_functions.push(matcher);
                }
            } else if let Some(arr) = funcs_val.as_array() {
                for item in arr {
                    if let Some(s) = item.as_str()
                        && let Some(matcher) = StringOrRegex::parse(s)
                    {
                        ignore_functions.push(matcher);
                    }
                }
            }
        }

        Some(Self {
            ignore_functions,
            severity,
        })
    }

    /// Returns `true` if `func_name` matches `ignoreFunctions`.
    #[inline]
    #[must_use]
    fn is_ignored_function(&self, func_name: &str) -> bool {
        self.ignore_functions.iter().any(|m| m.is_match(func_name))
    }
}

/// Formats the diagnostic message when a hex color is disallowed.
#[inline]
#[must_use]
pub fn rejected_msg(hex: &str) -> String {
    format!("Disallowed hex color \"{hex}\"")
}

impl Rule for ColorNoHex {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn check_declaration<'a>(&self, decl: &'a Declaration<'a>, ctx: &mut LintContext<'a>) {
        let Some((val_raw, val_span)) = decl_value_raw(ctx.source, decl) else {
            return;
        };
        if !val_raw.contains('#') {
            return;
        }
        let nodes = parse_value_nodes(val_raw);
        self.walk_nodes(&nodes, val_raw, val_span.start, ctx);
    }
}

impl ColorNoHex {
    /// Walks parsed value nodes, mirroring `postcss-value-parser`'s `.walk()` behavior.
    fn walk_nodes<'a>(
        &self,
        nodes: &[ValueNode],
        raw_source: &str,
        base_offset: u32,
        ctx: &mut LintContext<'a>,
    ) {
        for node in nodes {
            match node {
                ValueNode::Word { start, end } => {
                    let word = &raw_source[*start..*end];
                    if is_hex_color(word) {
                        let span = Span {
                            start: base_offset + *start as u32,
                            end: base_offset + *end as u32,
                        };
                        ctx.report(self.name(), span, rejected_msg(word));
                    }
                }
                ValueNode::Function {
                    name_start,
                    name_end,
                    children,
                } => {
                    let func_name = &raw_source[*name_start..*name_end];
                    if func_name.eq_ignore_ascii_case("url") {
                        continue;
                    }
                    if self.is_ignored_function(func_name) {
                        continue;
                    }
                    self.walk_nodes(children, raw_source, base_offset, ctx);
                }
            }
        }
    }
}

/// Returns `true` if `word` matches Stylelint's `HEX` pattern (`/^#[\da-z]+$/i`).
#[inline]
#[must_use]
fn is_hex_color(word: &str) -> bool {
    word.starts_with('#') && word.len() > 1 && word[1..].bytes().all(|b| b.is_ascii_alphanumeric())
}

/// A parsed `postcss-value-parser` word or function node.
#[derive(Debug)]
enum ValueNode {
    /// A `word` node with byte offsets in the declaration value slice.
    Word { start: usize, end: usize },
    /// A `function` node (including unnamed parenthesized blocks) and its child nodes.
    Function {
        name_start: usize,
        name_end: usize,
        children: Vec<ValueNode>,
    },
}

/// Parses a declaration value string into a tree of `ValueNode` items.
#[must_use]
fn parse_value_nodes(s: &str) -> Vec<ValueNode> {
    let bytes = s.as_bytes();
    let (nodes, _) = parse_value_slice(s, bytes, 0, bytes.len(), false);
    nodes
}

/// Advances past an escape sequence starting at `i` (where `bytes[i] == b'\\'`),
/// respecting UTF-8 character boundaries.
#[inline]
#[must_use]
fn skip_escape(s: &str, i: usize, limit: usize) -> usize {
    if i + 1 >= limit {
        return limit;
    }
    let next_char_len = s[i + 1..limit].chars().next().map_or(1, char::len_utf8);
    (i + 1 + next_char_len).min(limit)
}

/// Recursively parses a slice of a declaration value into `ValueNode` items.
fn parse_value_slice(
    s: &str,
    bytes: &[u8],
    mut i: usize,
    limit: usize,
    stop_at_close_paren: bool,
) -> (Vec<ValueNode>, usize) {
    let mut nodes = Vec::new();
    while i < limit {
        let b = bytes[i];
        if stop_at_close_paren && b == b')' {
            return (nodes, i + 1);
        }

        // Whitespace, dividers, or comments
        if b.is_ascii_whitespace() || matches!(b, b',' | b'/' | b':') {
            if b == b'/' && i + 1 < limit && bytes[i + 1] == b'*' {
                i += 2;
                while i + 1 < limit && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                    i += 1;
                }
                i = (i + 2).min(limit);
                continue;
            }
            if b == b'/' && i + 1 < limit && bytes[i + 1] == b'/' {
                i += 2;
                while i < limit && bytes[i] != b'\n' {
                    i += 1;
                }
                continue;
            }
            i += 1;
            continue;
        }

        // Quoted strings
        if b == b'\'' || b == b'"' {
            let quote = b;
            i += 1;
            while i < limit {
                if bytes[i] == b'\\' {
                    i = skip_escape(s, i, limit);
                    continue;
                }
                if bytes[i] == quote {
                    i += 1;
                    break;
                }
                i += 1;
            }
            continue;
        }

        // Parenthesized block without function name
        if b == b'(' {
            let full_start = i;
            let (children, next_i) = parse_value_slice(s, bytes, i + 1, limit, true);
            nodes.push(ValueNode::Function {
                name_start: full_start,
                name_end: full_start,
                children,
            });
            i = next_i;
            continue;
        }

        // Word or function
        let word_start = i;
        while i < limit {
            let c = bytes[i];
            if c == b'\\' {
                i = skip_escape(s, i, limit);
                continue;
            }
            if c.is_ascii_whitespace()
                || matches!(c, b',' | b'/' | b':' | b'(' | b')' | b'\'' | b'"')
            {
                break;
            }
            i += 1;
        }
        let word_end = i;

        if i < limit && bytes[i] == b'(' {
            let func_name = &s[word_start..word_end];
            if func_name.eq_ignore_ascii_case("url") {
                let next_i = skip_url_args(s, bytes, i + 1, limit);
                nodes.push(ValueNode::Function {
                    name_start: word_start,
                    name_end: word_end,
                    children: Vec::new(),
                });
                i = next_i;
            } else {
                let (children, next_i) = parse_value_slice(s, bytes, i + 1, limit, true);
                nodes.push(ValueNode::Function {
                    name_start: word_start,
                    name_end: word_end,
                    children,
                });
                i = next_i;
            }
        } else if word_end > word_start {
            nodes.push(ValueNode::Word {
                start: word_start,
                end: word_end,
            });
        } else {
            i += 1;
        }
    }
    (nodes, i)
}

/// Skips past the closing `)` of a `url(...)` function call.
fn skip_url_args(s: &str, bytes: &[u8], mut i: usize, limit: usize) -> usize {
    while i < limit && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    if i < limit && (bytes[i] == b'\'' || bytes[i] == b'"') {
        let quote = bytes[i];
        i += 1;
        while i < limit {
            if bytes[i] == b'\\' {
                i = skip_escape(s, i, limit);
                continue;
            }
            if bytes[i] == quote {
                i += 1;
                break;
            }
            i += 1;
        }
        while i < limit && bytes[i] != b')' {
            i += 1;
        }
        return if i < limit && bytes[i] == b')' {
            i + 1
        } else {
            i
        };
    }
    while i < limit && bytes[i] != b')' {
        if bytes[i] == b'\\' {
            i = skip_escape(s, i, limit);
            continue;
        }
        i += 1;
    }
    if i < limit && bytes[i] == b')' {
        i + 1
    } else {
        i
    }
}

#[cfg(test)]
mod tests {
    use super::rejected_msg;
    use crate::tester::{Tester, reject, reject_message, reject_messages, reject_warnings};
    use serde_json::json;

    const NAME: &str = "color-no-hex";

    fn rejected(hex: &str) -> String {
        rejected_msg(hex)
    }

    #[test]
    fn default() {
        let pass = &[
            "a { color: pink; }",
            "a { color: rgba(0, 0, 0, 0); }",
            "a { something: black, white, gray; }",
            "a { padding: 000; }",
            "a::before { content: \"#ababa\"; }",
            "a { border-#$side: 0; }",
            "a { box-sizing: #$type-box; }",
            "@font-face {\nfont-family: dashicons;\nsrc: url(data:application/font-woff;charset=utf-8;base64, ABCDEF==) format(\"woff\"),\nurl(../fonts/dashicons.ttf) format(\"truetype\"),\nurl(../fonts/dashicons.svg#dashicons) format(\"svg\");\nfont-weight: normal;\nfont-style: normal;\n}",
        ];
        let fail = &[
            reject(
                "a { color: #12345; }",
                None,
                rejected("#12345"),
                (1, 12, 1, 18),
            ),
            reject(
                "a { color: #123456a; }",
                None,
                rejected("#123456a"),
                (1, 12, 1, 20),
            ),
            reject(
                "a { color: #cccccc; }",
                None,
                rejected("#cccccc"),
                (1, 12, 1, 19),
            ),
            reject(
                "a { something: #00c, red, white; }",
                None,
                rejected("#00c"),
                (1, 16, 1, 20),
            ),
            reject(
                "a { something: black, #fff1a1, rgb(250, 250, 0); }",
                None,
                rejected("#fff1a1"),
                (1, 23, 1, 30),
            ),
            reject(
                "a { something:black,white,#12345a; }",
                None,
                rejected("#12345a"),
                (1, 27, 1, 34),
            ),
            reject(
                "a { color: #ffff; }",
                None,
                rejected("#ffff"),
                (1, 12, 1, 17),
            ),
            reject(
                "a { color: #ffffffaa; }",
                None,
                rejected("#ffffffaa"),
                (1, 12, 1, 21),
            ),
        ];
        Tester::new(NAME, json!([true]), pass, fail).test();
    }

    #[test]
    #[ignore = "naive-css-in-js is not supported"]
    fn css_in_js() {
        let pass = &[
            "css` color: pink; `;",
            "css` color: rgba(0, 0, 0, 0); `;",
            "css` content: \"#abcdef\"; `;",
            "css` background: url(#aabbcc); `;",
            "css` color: red /* #ff0000 */; `;",
            "css` color: linear-gradient(green, rgb(123, 123, 123), hsl(24, 70%, 80%)); `;",
        ];
        let fail = &[
            reject_message("css` color: #abcdef `;", None, rejected("#abcdef")),
            reject_messages(
                "css` background-color: linear-gradient(#aaa, #ffff, #01234567); `;",
                None,
                vec![rejected("#aaa"), rejected("#ffff"), rejected("#01234567")],
            ),
        ];
        Tester::new(NAME, json!([true]), pass, fail)
            .with_custom_syntax("naive-css-in-js")
            .test();
    }

    #[test]
    fn ignore_functions() {
        let pass = &[
            "a { color: var(--foo, #fff); }",
            "a { color: --foo(#fff); }",
        ];
        let fail = &[reject(
            "a { color: #ffffff; }",
            None,
            rejected("#ffffff"),
            (1, 12, 1, 19),
        )];
        Tester::new(
            NAME,
            json!([true, { "ignoreFunctions": ["var", "/^--/"] }]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn utf8_and_nested_function_edge_cases() {
        let pass = &[
            "a { color: red /* #ff0000 🎨 */; }",
            "a { background: URL(#aabbcc); }",
            "a { background: url('#aabbcc'); }",
            "a { color: #{$var}; }",
            "a { content: \"🎨 \\ä #fff\"; color: pink; }",
        ];
        let fail = &[
            reject(
                "a { color: \\ä(#fff); }",
                None,
                rejected("#fff"),
                (1, 15, 1, 19),
            ),
            reject_warnings(
                "a { background-color: linear-gradient(#aaa, #ffff, #01234567); }",
                None,
                vec![
                    (rejected("#aaa"), (1, 39, 1, 43)),
                    (rejected("#ffff"), (1, 45, 1, 50)),
                    (rejected("#01234567"), (1, 52, 1, 61)),
                ],
            ),
        ];
        Tester::new(NAME, json!([true]), pass, fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }
}
