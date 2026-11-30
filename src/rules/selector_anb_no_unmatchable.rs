//! Disallows unmatchable `An+B` selectors (`selector-anb-no-unmatchable`).
//!
//! # Checked Constructs
//!
//! 1. **`:nth-*()` pseudo-classes**: Inspects `:nth-child()`,
//!    `:nth-last-child()`, `:nth-of-type()`, `:nth-last-of-type()`,
//!    `:nth-col()`, and `:nth-last-col()` in standard CSS style rules.
//! 2. **Zero-valued `An+B` expressions (`isUnmatchableNth`)**: Reports
//!    pseudo-classes whose `An+B` formula has both `A` and `B` absent or equal
//!    to `0` / `+0` / `-0` (such as `0`, `0n`, `+0n`, `-0n`, `0n+0`, `0n-0`,
//!    `-0n-0`), including when followed by an `of <selector-list>` clause in
//!    `:nth-child()` or `:nth-last-child()`.
//! 3. **Syntax error & preprocessor exclusions**: Ignores malformed `An+B`
//!    expressions that fail CSSTree parsing (e.g. `3n + - 6`) as well as
//!    non-standard preprocessor rules (`isStandardSyntaxRule`).

use crate::{context::LintContext, rules::Rule, utils::is_standard_syntax_selector};
use oxc_css_parser::{Span, ast::QualifiedRule};

/// Formats the diagnostic message when an unmatchable `An+B` pseudo-class is found.
#[must_use]
pub fn rejected_message(pseudo_class: &str) -> String {
    format!("Unmatchable An+B selector \"{pseudo_class}\"")
}

/// Advances `idx` past a backslash escape sequence in `s`.
#[inline]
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

/// Advances `*pos` past any ASCII whitespace and `/* ... */` comments.
/// Returns `true` if at least one byte was skipped.
fn skip_ws_and_comments(bytes: &[u8], pos: &mut usize) -> bool {
    let start = *pos;
    while *pos < bytes.len() {
        if bytes[*pos].is_ascii_whitespace() {
            *pos += 1;
        } else if *pos + 1 < bytes.len() && bytes[*pos] == b'/' && bytes[*pos + 1] == b'*' {
            *pos += 2;
            while *pos + 1 < bytes.len() && !(bytes[*pos] == b'*' && bytes[*pos + 1] == b'/') {
                *pos += 1;
            }
            if *pos + 1 < bytes.len() {
                *pos += 2;
            } else {
                *pos = bytes.len();
            }
        } else {
            break;
        }
    }
    *pos > start
}

/// Returns `Some(allows_of)` if `name` is one of the six `An+B` pseudo-classes.
#[inline]
fn classify_nth_pseudo_class(name: &str) -> Option<bool> {
    if name.eq_ignore_ascii_case("nth-child") || name.eq_ignore_ascii_case("nth-last-child") {
        Some(true)
    } else if name.eq_ignore_ascii_case("nth-of-type")
        || name.eq_ignore_ascii_case("nth-last-of-type")
        || name.eq_ignore_ascii_case("nth-col")
        || name.eq_ignore_ascii_case("nth-last-col")
    {
        Some(false)
    } else {
        None
    }
}

/// Returns `true` if `arg` parses as a valid `An+B` (with optional `of <selector-list>`
/// when `allows_of` is `true`) whose `a` and `b` components are both absent or `'0'`/`'-0'`.
fn is_unmatchable_anb(arg: &str, allows_of: bool) -> bool {
    let bytes = arg.as_bytes();
    let mut pos = 0usize;

    skip_ws_and_comments(bytes, &mut pos);
    if pos >= bytes.len() {
        return false;
    }

    // Optional leading sign attached directly to A or B
    if matches!(bytes[pos], b'+' | b'-') {
        pos += 1;
    }

    let a_digits_start = pos;
    while pos < bytes.len() && bytes[pos].is_ascii_digit() {
        pos += 1;
    }
    let a_digits = &arg[a_digits_start..pos];

    // Both `0` and `0n...` require the leading digit sequence to be `"0"`
    if a_digits != "0" {
        return false;
    }

    if pos < bytes.len() && bytes[pos].eq_ignore_ascii_case(&b'n') {
        pos += 1;
        skip_ws_and_comments(bytes, &mut pos);

        // Optional `+ 0` or `- 0` offset after `0n`
        if pos < bytes.len() && matches!(bytes[pos], b'+' | b'-') {
            pos += 1;
            skip_ws_and_comments(bytes, &mut pos);

            let b_digits_start = pos;
            while pos < bytes.len() && bytes[pos].is_ascii_digit() {
                pos += 1;
            }
            let b_digits = &arg[b_digits_start..pos];
            if b_digits != "0" {
                return false;
            }
        }
    }

    let had_sep = skip_ws_and_comments(bytes, &mut pos);
    if pos == bytes.len() {
        return true;
    }

    if allows_of
        && had_sep
        && pos + 2 <= bytes.len()
        && arg[pos..pos + 2].eq_ignore_ascii_case("of")
    {
        pos += 2;
        if !skip_ws_and_comments(bytes, &mut pos) {
            return false;
        }
        return pos < bytes.len();
    }

    false
}

/// Finds the byte index of the matching closing `)` starting from the byte after `(`,
/// skipping nested parentheses, strings, and comments.
fn find_matching_paren(selector: &str, open_paren_after: usize) -> Option<usize> {
    let bytes = selector.as_bytes();
    let mut i = open_paren_after;
    let mut depth = 1usize;

    while i < bytes.len() {
        match bytes[i] {
            b'/' if i + 1 < bytes.len() && bytes[i + 1] == b'*' => {
                i += 2;
                while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                    i += 1;
                }
                i = if i + 1 < bytes.len() {
                    i + 2
                } else {
                    bytes.len()
                };
            }
            b'"' | b'\'' => {
                let quote = bytes[i];
                i += 1;
                while i < bytes.len() {
                    if bytes[i] == b'\\' {
                        i = skip_escape(selector, i);
                    } else if bytes[i] == quote {
                        i += 1;
                        break;
                    } else {
                        i += 1;
                    }
                }
            }
            b'\\' => {
                i = skip_escape(selector, i);
            }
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
            _ => {
                i += 1;
            }
        }
    }

    None
}

crate::define_stx_lint! {
    /// Reports `An+B` formulas that cannot select any element or column.
    ///
    /// Set to `true`. Checks formulas in `:nth-*()` pseudo-classes, not the selector after `of`.
    /// Does not fix violations.
    ///
    /// Example: `li:nth-child(0) {}` cannot match a child.
    "selector-anb-no-unmatchable", correctness, recommended = true;

    #[derive(Debug, Default, Clone, Copy)]
    pub struct SelectorAnbNoUnmatchable;
}

impl SelectorAnbNoUnmatchable {
    /// Scans a rule's selector list for unmatchable `:nth-*()` pseudo-classes.
    fn check_selector_span(&self, selector_span: Span, ctx: &mut LintContext<'_>) {
        let selector = ctx.slice(selector_span);
        if selector.trim_end().ends_with(':') || !is_standard_syntax_selector(selector) {
            return;
        }

        let bytes = selector.as_bytes();
        let mut i = 0usize;

        while i < bytes.len() {
            match bytes[i] {
                b'/' if i + 1 < bytes.len() && bytes[i + 1] == b'*' => {
                    i += 2;
                    while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                        i += 1;
                    }
                    i = if i + 1 < bytes.len() {
                        i + 2
                    } else {
                        bytes.len()
                    };
                }
                b'"' | b'\'' => {
                    let quote = bytes[i];
                    i += 1;
                    while i < bytes.len() {
                        if bytes[i] == b'\\' {
                            i = skip_escape(selector, i);
                        } else if bytes[i] == quote {
                            i += 1;
                            break;
                        } else {
                            i += 1;
                        }
                    }
                }
                b'\\' => {
                    i = skip_escape(selector, i);
                }
                b':' => {
                    let pseudo_start = i;
                    i += 1;
                    let name_start = i;
                    while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'-')
                    {
                        i += 1;
                    }
                    let name = &selector[name_start..i];
                    if let Some(allows_of) = classify_nth_pseudo_class(name)
                        && i < bytes.len()
                        && bytes[i] == b'('
                        && let Some(close_paren) = find_matching_paren(selector, i + 1)
                    {
                        let arg = &selector[i + 1..close_paren];
                        if is_unmatchable_anb(arg, allows_of) {
                            let full_pseudo = &selector[pseudo_start..=close_paren];
                            ctx.report(
                                self.name(),
                                Span {
                                    start: selector_span.start + pseudo_start as u32,
                                    end: selector_span.start + (close_paren + 1) as u32,
                                },
                                rejected_message(full_pseudo),
                            );
                        }
                        // Continue scanning after `(` so any nested selectors inside `of ...` are also visited
                        i += 1;
                    }
                }
                _ => {
                    i += 1;
                }
            }
        }
    }
}

impl Rule for SelectorAnbNoUnmatchable {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn check_qualified_rule<'a>(&self, rule: &'a QualifiedRule<'a>, ctx: &mut LintContext<'a>) {
        self.check_selector_span(rule.selector.span, ctx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    #[test]
    fn stylelint_suite() {
        let pass = vec![
            "a:nth-child(1) {}",
            "a:nth-child(0n+1) {}",
            "a:nth-child(0n-1) {}",
            "a:nth-child(2n+0) {}",
            "a:nth-child(2n+2) {}",
            "a:nth-child(2n-0) {}",
            "a:nth-child(1 of a) {}",
            "a:nth-last-child(1) {}",
            "a:nth-of-type(1) {}",
            "a:nth-last-of-type(1) {}",
            "a:nth-child(even) {}",
            "a:nth-child(3n + - 6) {}",
            "/* stylelint-disable-next-line selector-anb-no-unmatchable */\na:nth-child(0), /* stylelint-disable-next-line selector-anb-no-unmatchable */\nb:nth-child(0),\n/* stylelint-disable-next-line selector-anb-no-unmatchable */\nc:nth-child(0)\n{}",
        ];

        let fail = vec![
            reject(
                "a:nth-child(0) {}",
                None,
                rejected_message(":nth-child(0)"),
                (1, 2, 1, 15),
            ),
            reject(
                "a:nth-child(0n) {}",
                None,
                rejected_message(":nth-child(0n)"),
                (1, 2, 1, 16),
            ),
            reject(
                "a:nth-child(+0n) {}",
                None,
                rejected_message(":nth-child(+0n)"),
                (1, 2, 1, 17),
            ),
            reject(
                "a:nth-child(-0n) {}",
                None,
                rejected_message(":nth-child(-0n)"),
                (1, 2, 1, 17),
            ),
            reject(
                "a:nth-child(0n+0) {}",
                None,
                rejected_message(":nth-child(0n+0)"),
                (1, 2, 1, 18),
            ),
            reject(
                "a:nth-child(0n + 0) {}",
                None,
                rejected_message(":nth-child(0n + 0)"),
                (1, 2, 1, 20),
            ),
            reject(
                "a:nth-child(0n-0) {}",
                None,
                rejected_message(":nth-child(0n-0)"),
                (1, 2, 1, 18),
            ),
            reject(
                "a:nth-child(-0n-0) {}",
                None,
                rejected_message(":nth-child(-0n-0)"),
                (1, 2, 1, 19),
            ),
            reject(
                "a:nth-child(0 of a) {}",
                None,
                rejected_message(":nth-child(0 of a)"),
                (1, 2, 1, 20),
            ),
            reject(
                "a:nth-child(0), a:nth-child(1) {}",
                None,
                rejected_message(":nth-child(0)"),
                (1, 2, 1, 15),
            ),
            reject(
                "a:nth-last-child(0) {}",
                None,
                rejected_message(":nth-last-child(0)"),
                (1, 2, 1, 20),
            ),
            reject(
                "a:nth-of-type(0) {}",
                None,
                rejected_message(":nth-of-type(0)"),
                (1, 2, 1, 17),
            ),
            reject(
                "a:nth-last-of-type(0) {}",
                None,
                rejected_message(":nth-last-of-type(0)"),
                (1, 2, 1, 22),
            ),
            reject_warnings(
                "/* a comment */\na:nth-child(0), /* a comment */\nb:nth-child(0),\n/* a comment */\nc:nth-child(0),\nd:nth-child(0 /* a comment */ of a),\n/* a comment */ e:nth-child(0)\n{}",
                None,
                vec![
                    (rejected_message(":nth-child(0)"), (2, 2, 2, 15)),
                    (rejected_message(":nth-child(0)"), (3, 2, 3, 15)),
                    (rejected_message(":nth-child(0)"), (5, 2, 5, 15)),
                    (
                        rejected_message(":nth-child(0 /* a comment */ of a)"),
                        (6, 2, 6, 36),
                    ),
                    (rejected_message(":nth-child(0)"), (7, 18, 7, 31)),
                ],
            ),
        ];

        Tester::new("selector-anb-no-unmatchable", json!(true), &pass, &fail).test();
    }

    #[test]
    fn nth_col_nested_selectors_and_exclusions() {
        let pass = vec![
            "td:nth-col(1) {}",
            "td:nth-last-col(2n+1) {}",
            "a[data-sel=\":nth-child(0)\"] {}",
            "a /* :nth-child(0) */ {}",
            "a:nth-of-type(0 of a) {}",
        ];

        let fail = vec![
            reject(
                "td:nth-col(0) {}",
                None,
                rejected_message(":nth-col(0)"),
                (1, 3, 1, 14),
            ),
            reject(
                "td:nth-last-col(0n) {}",
                None,
                rejected_message(":nth-last-col(0n)"),
                (1, 3, 1, 20),
            ),
            reject(
                "a:nth-child(1 of b:nth-child(0)) {}",
                None,
                rejected_message(":nth-child(0)"),
                (1, 19, 1, 32),
            ),
        ];

        Tester::new("selector-anb-no-unmatchable", json!(true), &pass, &fail).test();

        // Non-standard SCSS rules are skipped
        Tester::new(
            "selector-anb-no-unmatchable",
            json!(true),
            ["%foo:nth-child(0) {}", ".#{$foo}:nth-child(0) {}"],
            &[],
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }
}
