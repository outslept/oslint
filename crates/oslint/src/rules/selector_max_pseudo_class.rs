//! Limits the number of pseudo-classes in a selector (`selector-max-pseudo-class`).
//!
//! # Checked Constructs
//!
//! 1. **Each complex selector in a standard style rule**: Walks all pseudo
//!    selectors, including those nested inside functional pseudo-classes and
//!    pseudo-elements (`:not(:first-child:lang(en))`, `::slotted(:hover)`),
//!    and counts every pseudo-class.
//! 2. **Pseudo-element exclusions**: Excludes CSS3 double-colon pseudo-elements
//!    (`::before`, `::after`, `::slotted(...)`, etc.) and CSS1/CSS2 legacy
//!    single-colon pseudo-elements (`:before`, `:after`, `:first-line`,
//!    `:first-letter`, matched case-insensitively) per
//!    `levelOneAndTwoPseudoElements`.
//! 3. **Non-standard exclusions**: Ignores keyframe blocks, Less detached
//!    rulesets, Less mixins, and selectors containing preprocessor
//!    interpolations (`#{...}`, `@{...}`) per `isStandardSyntaxRule`.

use oxc_css_parser::{Span, ast::QualifiedRule};

use crate::{
    context::LintContext,
    rules::Rule,
    utils::{has_interpolation, is_standard_syntax_selector},
};

/// Type alias for the [`R`] rule struct.
pub type SelectorMaxPseudoClass = R;

/// Formats the diagnostic message when a selector exceeds the maximum pseudo-class count.
#[must_use]
pub fn expected_message(selector: &str, max: u64) -> String {
    format!("Too many pseudo-classes in \"{selector}\", maximum {max}")
}

crate::define_stx_lint! {
    /// Limits the number of pseudo-classes in each selector.
    ///
    /// Set to a non-negative integer. Legacy single-colon pseudo-elements such as
    /// `:before` do not count. Does not fix violations.
    ///
    /// Example: `a:hover {}` exceeds a maximum of `0`.
    "selector-max-pseudo-class", restriction;

    #[derive(Debug, Default, Clone)]
    pub struct R {
        /// Maximum allowed pseudo-classes per complex selector.
        max: u64,
    }
}

impl R {
    /// Constructs the rule from its primary configuration value.
    #[must_use]
    pub fn from_config(p: &serde_json::Value) -> Option<Self> {
        Some(Self { max: p.as_u64()? })
    }
}

impl Rule for R {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn check_qualified_rule<'a>(&self, rule: &'a QualifiedRule<'a>, ctx: &mut LintContext<'a>) {
        if ctx.in_keyframes() || ctx.less_detached_depth > 0 {
            return;
        }

        let prelude_raw = ctx.slice(rule.selector.span);
        if prelude_raw.trim_end().ends_with(':')
            || has_interpolation(prelude_raw)
            || !is_standard_syntax_selector(prelude_raw)
        {
            return;
        }

        for sel in &rule.selector.selectors {
            let (stripped_span, selector_str) = strip_selector_span(ctx.source, sel.span);
            if has_interpolation(selector_str) {
                continue;
            }

            let c = count_pseudo_classes(selector_str);
            if c as u64 > self.max {
                ctx.report(
                    self.name(),
                    stripped_span,
                    expected_message(selector_str, self.max),
                );
            }
        }
    }
}

/// Counts pseudo-classes in `selector_str` after stripping comments and string literals.
fn count_pseudo_classes(selector_str: &str) -> usize {
    let stripped = strip_comments_and_strings(selector_str);
    count_pseudo_classes_recursive(&stripped)
}

/// Recursively counts pseudo-classes in `s`, excluding `::*` pseudo-elements and
/// legacy single-colon pseudo-elements (`:before`, `:after`, `:first-line`, `:first-letter`).
fn count_pseudo_classes_recursive(s: &str) -> usize {
    let bytes = s.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    let mut count = 0;

    while i < len {
        let b = bytes[i];

        if b == b'\\' {
            i = skip_escape(s, i);
            continue;
        }

        if b == b'[' {
            i += 1;
            let mut depth = 1usize;
            while i < len && depth > 0 {
                if bytes[i] == b'\\' {
                    i = skip_escape(s, i);
                    continue;
                }
                if bytes[i] == b'[' {
                    depth += 1;
                } else if bytes[i] == b']' {
                    depth -= 1;
                }
                i += 1;
            }
            continue;
        }

        if b == b':' {
            let colon_start = i;
            while i < len && bytes[i] == b':' {
                i += 1;
            }
            let colon_count = i - colon_start;
            let name_start = i;
            while i < len {
                if bytes[i] == b'\\' {
                    i = skip_escape(s, i);
                } else if is_ident_char(bytes[i]) {
                    i += 1;
                } else {
                    break;
                }
            }
            let name = &s[name_start..i];
            if colon_count == 1 && !name.is_empty() && !is_level_one_or_two_pseudo_element(name) {
                count += 1;
            }

            if i < len && bytes[i] == b'(' {
                let args_start = i + 1;
                let close_idx = find_matching_paren(s, i);
                let inner = &s[args_start..close_idx];
                i = (close_idx + 1).min(len);
                count += count_pseudo_classes_recursive(inner);
            }
            continue;
        }

        i += 1;
    }

    count
}

/// Checks whether `name` (without leading `:`) is a CSS1/CSS2 single-colon
/// pseudo-element (`levelOneAndTwoPseudoElements`).
#[inline]
fn is_level_one_or_two_pseudo_element(name: &str) -> bool {
    name.eq_ignore_ascii_case("before")
        || name.eq_ignore_ascii_case("after")
        || name.eq_ignore_ascii_case("first-line")
        || name.eq_ignore_ascii_case("first-letter")
}

#[inline]
fn is_ident_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b >= 0x80
}

/// Advances past a backslash escape sequence in `s`, respecting UTF-8 character boundaries.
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

/// Finds the matching `)` for the `(` at `open_pos` in `s`.
fn find_matching_paren(s: &str, open_pos: usize) -> usize {
    let bytes = s.as_bytes();
    let len = bytes.len();
    let mut i = open_pos + 1;
    let mut depth = 1usize;
    while i < len {
        if bytes[i] == b'\\' {
            i = skip_escape(s, i);
            continue;
        }
        if bytes[i] == b'(' {
            depth += 1;
        } else if bytes[i] == b')' {
            depth -= 1;
            if depth == 0 {
                return i;
            }
        }
        i += 1;
    }
    len
}

/// Computes the trimmed span and slice of a selector (`getStrippedSelectorSource`).
fn strip_selector_span(source: &str, span: Span) -> (Span, &str) {
    let raw = &source[span.start as usize..span.end as usize];
    let trimmed_start = raw.trim_start();
    let leading = raw.len() - trimmed_start.len();
    let trimmed = trimmed_start.trim_end();
    let new_start = span.start + leading as u32;
    let new_end = new_start + trimmed.len() as u32;
    (
        Span {
            start: new_start,
            end: new_end,
        },
        trimmed,
    )
}

/// Replaces block comments and string literals in `s` with spaces so `:` inside
/// comments or strings is never counted as a pseudo-class.
fn strip_comments_and_strings(s: &str) -> String {
    let bytes = s.as_bytes();
    let len = bytes.len();
    let mut out = String::with_capacity(len);
    let mut i = 0;

    while i < len {
        if bytes[i] == b'\\' {
            let next = skip_escape(s, i);
            out.push_str(&s[i..next]);
            i = next;
            continue;
        }
        if i + 1 < len && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            out.push(' ');
            i += 2;
            while i + 1 < len && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(len);
            continue;
        }
        if bytes[i] == b'"' || bytes[i] == b'\'' {
            let quote = bytes[i];
            out.push(' ');
            i += 1;
            while i < len && bytes[i] != quote {
                if bytes[i] == b'\\' {
                    i = skip_escape(s, i);
                } else {
                    i += 1;
                }
            }
            i = (i + 1).min(len);
            continue;
        }
        let ch = s[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }

    out
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::expected_message as expected;
    use crate::tester::{Tester, reject, reject_warnings};

    const NAME: &str = super::R::NAME;

    #[test]
    fn max_0() {
        let pass = [
            "",
            "a {}",
            "@import \"foo.css\";",
            "a {}",
            ".foo { .bar { .baz {} } }",
            "a:before {}",
            "a::before {}",
            "/* stylelint-disable-next-line selector-max-pseudo-class */\na:first-child, /* stylelint-disable-next-line selector-max-pseudo-class */\na:first-child,\n/* stylelint-disable-next-line selector-max-pseudo-class */\na:first-child\n{}",
        ];
        let fail = [
            reject(":global {}", None, expected(":global", 0), (1, 1, 1, 8)),
            reject(
                "a:first-child {}",
                None,
                expected("a:first-child", 0),
                (1, 1, 1, 14),
            ),
            reject(
                "a,\na:first-child {}",
                None,
                expected("a:first-child", 0),
                (2, 1, 2, 14),
            ),
        ];
        Tester::new(NAME, json!([0]), pass, fail).test();
    }

    #[test]
    fn scss_max_0() {
        let fail = [
            reject(
                "a { &:hover {}}",
                None,
                expected("&:hover", 0),
                (1, 5, 1, 12),
            ),
            reject(
                ":global { @include test {} }",
                None,
                expected(":global", 0),
                (1, 1, 1, 8),
            ),
            reject(
                "a:first-child { @include test {} }",
                None,
                expected("a:first-child", 0),
                (1, 1, 1, 14),
            ),
            reject(
                "a,\na:first-child { @include test {} }",
                None,
                expected("a:first-child", 0),
                (2, 1, 2, 14),
            ),
            reject(
                "@include test { a { &:hover {}} }",
                None,
                expected("&:hover", 0),
                (1, 21, 1, 28),
            ),
            reject_warnings(
                "/* a comment */\na:first-child, /* a comment */\na:first-child,\n/* a comment */\na:first-child\n{}",
                None,
                vec![
                    (expected("a:first-child", 0), (2, 1, 2, 14)),
                    (expected("a:first-child", 0), (3, 1, 3, 14)),
                    (expected("a:first-child", 0), (5, 1, 5, 14)),
                ],
            ),
        ];
        Tester::new(NAME, json!([0]), [], fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn max_1() {
        let pass = [
            "a:first-child {}",
            ".foo .bar:first-child {}",
            ".foo > .bar:first-child {}",
            "a::before:hover {}",
            ".foo:hover, \n.bar:hover {}",
        ];
        let fail = [
            reject(
                "a:first:focus {}",
                None,
                expected("a:first:focus", 1),
                (1, 1, 1, 14),
            ),
            reject(
                "a:not(:first-child) {}",
                None,
                expected("a:not(:first-child)", 1),
                (1, 1, 1, 20),
            ),
            reject(
                "a::before:first:focus {}",
                None,
                expected("a::before:first:focus", 1),
                (1, 1, 1, 22),
            ),
            reject(
                ".foo .bar:first-child:hover {}",
                None,
                expected(".foo .bar:first-child:hover", 1),
                (1, 1, 1, 28),
            ),
            reject(
                ".foo > bar:nth-child(2):focus {}",
                None,
                expected(".foo > bar:nth-child(2):focus", 1),
                (1, 1, 1, 30),
            ),
            reject(
                "input[type=file]:first-of-type:focus {}",
                None,
                expected("input[type=file]:first-of-type:focus", 1),
                (1, 1, 1, 37),
            ),
            reject(
                "a:not(:first-child:lang(en)) {}",
                None,
                expected("a:not(:first-child:lang(en))", 1),
                (1, 1, 1, 29),
            ),
        ];
        Tester::new(NAME, json!([1]), pass, fail).test();
    }

    #[test]
    fn scss_max_1() {
        let pass = [".foo:last-child { .bar:first-child { .baz:visited {} } }"];
        Tester::new(NAME, json!([1]), pass, [])
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn max_2() {
        let pass = ["a:first:hover {}"];
        let fail = [reject(
            "input:first-of-type:read-only:hover {}",
            None,
            expected("input:first-of-type:read-only:hover", 2),
            (1, 1, 1, 36),
        )];
        Tester::new(NAME, json!([2]), pass, fail).test();
    }

    #[test]
    fn extra_edge_cases() {
        let pass = [
            "a:BEFORE {}",
            "a:After {}",
            "a:first-line {}",
            "a:first-letter {}",
            "a[href=\"http://example.com\"] {}",
            "a\\:hover {}",
        ];
        let fail = [reject(
            "::slotted(a:hover) {}",
            None,
            expected("::slotted(a:hover)", 0),
            (1, 1, 1, 19),
        )];
        Tester::new(NAME, json!([0]), pass, fail).test();
    }
}
