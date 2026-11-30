//! Specifies a list of disallowed URL schemes in declaration `url()` arguments (`function-url-scheme-disallowed-list`).
//!

//! # Checked Constructs
//!
//! 1. **Declaration `url()` arguments**: Walks every CSS declaration (`root.walkDecls`) and
//!    extracts the argument slice of each `url(...)` function call (case-insensitively) via
//!    [`url_arguments`], ignoring hyphenated function names such as `some-url(...)` as well as
//!    `@import` at-rules.
//! 2. **Non-standard syntax exclusions**: Skips `url(...)` arguments that fail
//!    [`is_standard_syntax_url`] (such as preprocessor variables `$image` / `@image`,
//!    interpolations `#{...}` / `@{...}` / `$(...)`, and CSS `var(...)` calls).
//! 3. **Scheme extraction**: Strips surrounding single or double quotes and extracts the lowercase
//!    scheme via [`get_scheme_from_url`] (`data:` or `<scheme>://`). Relative URLs,
//!    scheme-relative URLs (`//example.com`), and schemeless `host:port` values (`example.com:3000`)
//!    yield `None` and are ignored.

use oxc_css_parser::{Span, ast::Declaration};

use crate::{
    context::LintContext,
    rules::Rule,
    utils::{
        OptionMatcher, get_scheme_from_url, is_standard_syntax_url, options_matches,
        parse_primary_option_matchers,
    },
};

crate::define_stx_lint! {
    /// Disallows specified explicit schemes in declaration `url()` arguments.
    ///
    /// The primary option accepts a scheme, a `/regex/`, or an array of either.
    /// Match against the lowercase scheme without its colon. The rule recognizes
    /// `data:` and schemes followed by `://`; relative and scheme-relative URLs
    /// are not checked. This rule does not check `@import` targets.
    ///
    /// With `"http"`:
    ///
    /// ```css
    /// a { background: url(HTTP://example.com/file.jpg); } /* reported */
    /// ```
    "function-url-scheme-disallowed-list", restriction,
    short_description = "Specify a list of disallowed URL schemes";

    #[derive(Debug, Default)]
    pub struct FunctionUrlSchemeDisallowedList {
        /// Compiled string or regular-expression matchers from the primary option.
        disallowed: Vec<OptionMatcher>,
    }
}

impl FunctionUrlSchemeDisallowedList {
    /// Constructs the rule from the primary configuration value (`string | RegExp | Array`).
    #[must_use]
    pub fn from_config(primary: &serde_json::Value) -> Self {
        Self {
            disallowed: parse_primary_option_matchers(primary),
        }
    }
}

/// Formats the diagnostic message for a `url()` argument whose scheme matches the disallow list.
#[inline]
#[must_use]
pub fn rejected_message(scheme: &str) -> String {
    format!("Disallowed URL scheme \"{scheme}:\"")
}

/// Strips leading and trailing single or double quote characters (`^['"]+|['"]+$`).
#[inline]
#[must_use]
fn strip_quotes(value: &str) -> &str {
    value.trim_matches(['\'', '"'])
}

/// Extracts `(start, end)` byte offsets for every `url(...)` argument in `raw`,
/// skipping top-level comments and string literals.
#[must_use]
fn decl_url_arguments(raw: &str) -> Vec<(usize, usize)> {
    let bytes = raw.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    let mut result = Vec::new();
    while i < len {
        match bytes[i] {
            b'\\' => {
                i += 1;
                if i < len {
                    i += raw[i..].chars().next().map_or(1, char::len_utf8);
                }
            }
            b'"' | b'\'' => {
                let quote = bytes[i];
                i += 1;
                while i < len {
                    if bytes[i] == b'\\' {
                        i += 1;
                        if i < len {
                            i += raw[i..].chars().next().map_or(1, char::len_utf8);
                        }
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
            b if b.is_ascii_alphabetic() || b == b'_' || b == b'-' || b >= 0x80 => {
                let start = i;
                while i < len
                    && (bytes[i].is_ascii_alphanumeric()
                        || matches!(bytes[i], b'_' | b'-')
                        || bytes[i] >= 0x80)
                {
                    i += 1;
                }
                if raw[start..i].eq_ignore_ascii_case("url") && i < len && bytes[i] == b'(' {
                    let arg_start = i + 1;
                    let mut j = arg_start;
                    let mut depth = 1usize;
                    while j < len {
                        match bytes[j] {
                            b'\\' => {
                                j += 1;
                                if j < len {
                                    j += raw[j..].chars().next().map_or(1, char::len_utf8);
                                }
                            }
                            b'"' | b'\'' => {
                                let q = bytes[j];
                                j += 1;
                                while j < len {
                                    if bytes[j] == b'\\' {
                                        j += 1;
                                        if j < len {
                                            j += raw[j..].chars().next().map_or(1, char::len_utf8);
                                        }
                                    } else if bytes[j] == q {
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
                                    result.push((arg_start, j));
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
    result
}

impl Rule for FunctionUrlSchemeDisallowedList {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn check_declaration<'a>(&self, decl: &'a Declaration<'a>, ctx: &mut LintContext<'a>) {
        if self.disallowed.is_empty() {
            return;
        }

        let raw = ctx.slice(decl.span);

        for (start, end) in decl_url_arguments(raw) {
            let unspaced = raw[start..end].trim();
            let lower = unspaced.to_ascii_lowercase();
            if !is_standard_syntax_url(&lower) {
                continue;
            }

            let Some(scheme) = get_scheme_from_url(strip_quotes(&lower)) else {
                continue;
            };

            if !options_matches(&self.disallowed, &scheme) {
                continue;
            }

            ctx.report(
                Self::NAME,
                Span {
                    start: decl.span.start + start as u32,
                    end: decl.span.start + end as u32,
                },
                rejected_message(&scheme),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    #[test]
    fn empty_config() {
        Tester::new(
            "function-url-scheme-disallowed-list",
            json!([]),
            ["a { background: url('http://www.example.com/file.jpg'); }"],
            [],
        )
        .test();

        Tester::new(
            "function-url-scheme-disallowed-list",
            json!(""),
            ["a { background: url('http://www.example.com/file.jpg'); }"],
            [],
        )
        .test();
    }

    #[test]
    fn default_config() {
        let pass = vec![
            "a { background: url(); }",
            "a { background: url(''); }",
            "a { background: url(\"\"); }",
            "a { background: url(:); }",
            "a { background: url(://); }",
            "a { background: url(//); }",
            "a { background: url(/); }",
            "a { background: url(./); }",
            "a { background: url(./file.jpg); }",
            "a { background: url(../file.jpg); }",
            "a { background: URL(../file.jpg); }",
            "a { background: url('../file.jpg'); }",
            "a { background: url(\"../file.jpg\"); }",
            "a { background: url('/path/to/file.jpg'); }",
            "a { background: url(//www.example.com/file.jpg); }",
            "a { background: url(\"//www.example.com/file.jpg\"); }",
            "a { background: url('http://www.example.com/file.jpg'); }",
            "a { background-image: url('http://example.com:3000'); }",
            "a { background-image: url('//example.com:3000'); }",
            "@font-face { font-family: 'foo'; src: url('/path/to/foo.ttf'); }",
            "a { background: url(HTTP://example.com/file.jpg); }",
            "a { background: some-url(); }",
            "a { background: url($image); }",
            "a { background: url(@image); }",
            "a { background: url(http://#{$host}/path); }",
            "a { background: url('http://@{host}/path'); }",
            "a { background: url(http://$(host)/path); }",
            "a { background: url(var(--image)); }",
            "a { background: url(example.com); }",
            "a { background: url(example.com:3000); }",
            "a { background: url(http://example.com:3000); }",
        ];

        let fail = vec![
            reject(
                "a { background-image: url('data:image/gif;base64,R0lGODlhAQABAIAAAAUEBAAAACwAAAAAAQABAAACAkQBADs='); }",
                None,
                rejected_message("data"),
                (1, 27, 1, 99),
            ),
            reject(
                "a { background: url(HTTPS://www.example.com/file.jpg); }",
                None,
                rejected_message("https"),
                (1, 21, 1, 53),
            ),
            reject(
                "a { background: url('https://www.example.com/file.jpg'); }",
                None,
                rejected_message("https"),
                (1, 21, 1, 55),
            ),
            reject(
                "a { background: url(\"https://www.example.com/file.jpg\"); }",
                None,
                rejected_message("https"),
                (1, 21, 1, 55),
            ),
            reject(
                "a { background: url('https://example.com:3000'); }",
                None,
                rejected_message("https"),
                (1, 21, 1, 47),
            ),
            reject(
                "@font-face { font-family: 'foo'; src: url('https://www.example.com/file.jpg'); }",
                None,
                rejected_message("https"),
                (1, 43, 1, 77),
            ),
            reject(
                "a { background: no-repeat center/80% url('https://www.example.com/file.jpg'); }",
                None,
                rejected_message("https"),
                (1, 42, 1, 76),
            ),
        ];

        Tester::new(
            "function-url-scheme-disallowed-list",
            json!(["https", "data"]),
            &pass,
            &fail,
        )
        .test();
    }

    #[test]
    fn regex_config() {
        let pass = vec![
            "a { background-image: url('data:image/gif;base64,R0lGODlhAQABAIAAAAUEBAAAACwAAAAAAQABAAACAkQBADs='); }",
            "a { background: url(./file.jpg); }",
        ];

        for config in [json!(["/^http/"]), json!("/^http/")] {
            let fail = vec![
                reject(
                    "a { background: url(https://example.com/file.jpg); }",
                    None,
                    rejected_message("https"),
                    (1, 21, 1, 49),
                ),
                reject(
                    "a { background: url(HTTPS://example.com/file.jpg); }",
                    None,
                    rejected_message("https"),
                    (1, 21, 1, 49),
                ),
                reject(
                    "a { background: url(http://example.com/file.jpg); }",
                    None,
                    rejected_message("http"),
                    (1, 21, 1, 48),
                ),
            ];

            Tester::new("function-url-scheme-disallowed-list", config, &pass, &fail).test();
        }
    }

    #[test]
    fn edge_cases() {
        let pass = vec![
            // `@import` at-rules are not declarations and must not be checked
            "@import url('https://www.example.com/file.css');",
            // Uppercase `VAR()` inside `url()` is skipped as non-standard syntax
            "a { background: url(VAR(--image)); }",
            // `url(...)` inside comments or strings is ignored
            "a { /* url(https://www.example.com/file.jpg) */ content: 'url(https://www.example.com/file.jpg)'; }",
            // Allowed scheme when single string primary option is configured
            "a { background: url(http://www.example.com/file.jpg); }",
        ];

        let fail = vec![
            // Multiple `url()` calls in a single declaration: only disallowed schemes are reported
            reject_warnings(
                "a { background-image: url('http://example.com/a.jpg'), url('https://example.com/b.jpg'), url('HTTPS://example.com/c.jpg'); }",
                None,
                vec![
                    (rejected_message("https"), (1, 60, 1, 87)),
                    (rejected_message("https"), (1, 94, 1, 121)),
                ],
            ),
            // Padded whitespace inside `url(...)`: span covers full raw argument slice `args`
            reject(
                "a { background: url(  'https://www.example.com/file.jpg'  ); }",
                None,
                rejected_message("https"),
                (1, 21, 1, 59),
            ),
            // Mixed-case `uRl` and `HtTpS` scheme reported as lowercase `"https"`
            reject(
                "a { background: uRl('HtTpS://www.example.com/file.jpg'); }",
                None,
                rejected_message("https"),
                (1, 21, 1, 55),
            ),
            // Multi-byte UTF-8 before disallowed `url()` preserves exact column calculation
            reject(
                "/* привет */ a { background: url(https://www.example.com/file.jpg); }",
                None,
                rejected_message("https"),
                (1, 34, 1, 66),
            ),
        ];

        Tester::new(
            "function-url-scheme-disallowed-list",
            json!("https"),
            &pass,
            &fail,
        )
        .test();
    }
}
