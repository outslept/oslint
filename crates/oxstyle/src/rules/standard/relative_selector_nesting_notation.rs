//! Specifies explicit or implicit notation for relative selector nesting (`relative-selector-nesting-notation`).
//!
//! # Checked Constructs
//!
//! 1. **Nested style rules (`isNestedStyleRule`)**: Inspects each selector in
//!    the selector list of a style rule that has at least one ancestor style
//!    rule (including when nested inside `@media` or other at-rules within a
//!    style rule). Top-level style rules and rules only nested inside at-rules
//!    are ignored.
//! 2. **`"explicit"` mode**: Requires every nested selector to contain a
//!    nesting selector (`&`) and not start with a combinator (`>`, `+`, `~`,
//!    `||`). Autofix prepends `& ` before the first non-comment token.
//! 3. **`"implicit"` mode**: Disallows a leading `&` when immediately followed
//!    by a combinator (including a descendant whitespace combinator, even with
//!    intervening comments like `& /* foo */ a`). Selectors where `&` is
//!    attached to a compound selector (such as `&:hover` or `&.foo`) are
//!    preserved. Autofix removes the leading `&` and its trailing whitespace.

use crate::{context::LintContext, diagnostic::Fix, lint::semantic::AstKind};
use oxc_css_parser::{Span, ast::QualifiedRule};

/// Formats the diagnostic message for a relative selector nesting notation violation.
#[inline]
#[must_use]
pub fn expected_message(primary: &str) -> String {
    format!("Expected {primary} nesting notation")
}

crate::define_oxstyle_rule! {
    /// Enforce explicit or implicit notation for nested relative selectors.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/relative-selector-nesting-notation>
    ///
    /// ### What it does
    ///
    /// Set the primary option to `"explicit"` or `"implicit"`.
    /// Explicit mode adds `& ` when `&` is absent or the selector starts with
    /// a combinator. Implicit mode removes a leading `&` used before a
    /// combinator, whitespace, or comment; it leaves forms like `&:hover` intact.
    /// Top-level selectors are not checked.
    ///
    /// In `"explicit"` mode this becomes `a { & > b { color: red; } }`:
    ///
    /// ```css
    /// a { > b { color: red; } }
    /// ```
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to enforce a convention. A nested selector that starts with a combinator,
    /// e.g. `> b`, is
    /// [relative to the parent selector](https://developer.mozilla.org/en-US/docs/Web/CSS/Reference/Selectors/Nesting_selector)
    /// whether or not it begins with `&`.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// a {
    ///   b {}
    /// }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// a {
    ///   & b {}
    /// }
    /// ```
    "relative-selector-nesting-notation", style, fix = fix;

    #[derive(Debug, Default, Clone)]
    pub struct RelativeSelectorNestingNotation {
        /// `true` when `"explicit"` is configured; `false` when `"implicit"` is configured.
        explicit: bool,
    }
}

impl RelativeSelectorNestingNotation {
    /// Creates a new rule instance from the primary option value.
    #[must_use]
    pub fn from_config(primary: &serde_json::Value) -> Option<Self> {
        let explicit = match primary.as_str()? {
            "explicit" => true,
            "implicit" => false,
            _ => return None,
        };
        Some(Self { explicit })
    }
}

/// Strips leading whitespace and `/* ... */` comments from a selector slice.
fn strip_leading_comments(mut selector: &str) -> &str {
    loop {
        let trimmed = selector.trim_start();
        if let Some(comment) = trimmed.strip_prefix("/*")
            && let Some(end) = comment.find("*/")
        {
            selector = &comment[end + 2..];
            continue;
        }
        return trimmed;
    }
}

/// Checks whether a comment-stripped selector starts with an explicit combinator (`>`, `+`, `~`, `||`).
#[inline]
fn starts_with_combinator(selector: &str) -> bool {
    selector.starts_with(['>', '+', '~']) || selector.starts_with("||")
}

/// Checks whether a selector contains an unescaped `&` outside comments and string literals.
fn contains_nesting_selector(selector: &str) -> bool {
    let bytes = selector.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => {
                i += 1;
                if i < bytes.len() {
                    i += selector[i..].chars().next().map_or(1, char::len_utf8);
                }
            }
            b'/' if bytes.get(i + 1) == Some(&b'*') => {
                i += 2;
                while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                    i += 1;
                }
                i = (i + 2).min(bytes.len());
            }
            b'"' | b'\'' => {
                let quote = bytes[i];
                i += 1;
                while i < bytes.len() {
                    if bytes[i] == b'\\' {
                        i = (i + 2).min(bytes.len());
                    } else if bytes[i] == quote {
                        i += 1;
                        break;
                    } else {
                        i += 1;
                    }
                }
            }
            b'&' => return true,
            _ => i += 1,
        }
    }
    false
}

/// Checks whether the slice immediately following a leading `&` begins with a combinator
/// (either whitespace, whitespace/combinator after comments, or an explicit `>`/`+`/`~`/`||`).
fn has_combinator_after_ampersand(rest: &str) -> bool {
    if rest.starts_with(char::is_whitespace) || starts_with_combinator(rest) {
        return true;
    }
    let mut s = rest;
    while let Some(comment) = s.strip_prefix("/*") {
        let Some(end) = comment.find("*/") else {
            return false;
        };
        s = &comment[end + 2..];
        if s.starts_with(char::is_whitespace) || starts_with_combinator(s) {
            return true;
        }
    }
    false
}

impl crate::rules::CssRule for RelativeSelectorNestingNotation {
    fn from_configuration(
        primary: Option<&serde_json::Value>,
        _secondary: Option<&serde_json::Value>,
    ) -> Option<Self> {
        let primary = primary?;
        RelativeSelectorNestingNotation::from_config(primary)
    }

    fn run<'a>(
        &self,
        node: &crate::lint::semantic::AstNode<'a>,
        ctx: &mut crate::lint::context::LintContext<'a>,
    ) {
        let crate::lint::semantic::AstKind::QualifiedRule(rule) = node.kind() else {
            return;
        };
        self.check_qualified_rule(rule, node, ctx);
    }
}

crate::impl_rule_runner!(RelativeSelectorNestingNotation, run = [QualifiedRule]);

impl RelativeSelectorNestingNotation {
    fn check_qualified_rule<'a>(
        &self,
        rule: &'a QualifiedRule<'a>,
        node: &crate::lint::semantic::AstNode<'a>,
        ctx: &mut LintContext<'a>,
    ) {
        if node.flags().in_keyframes()
            || node.flags().in_less_detached()
            || !ctx
                .nodes()
                .ancestors(node.id())
                .any(|ancestor| matches!(ancestor.kind(), AstKind::QualifiedRule(_)))
        {
            return;
        }

        let rule_selector_raw = ctx.slice(rule.selector.span);
        if rule_selector_raw.trim_end().ends_with(':')
            || !crate::utils::is_standard_syntax_selector(rule_selector_raw)
        {
            return;
        }

        let mut prev_end = None;
        for selector in rule.selector.selectors {
            let report_span = match prev_end.replace(selector.span.end) {
                // `postcss-selector-parser` starts subsequent selectors right after the comma and
                // measures them by their trimmed text, leading comments included.
                Some(prev) => {
                    let between = ctx.slice_range(prev, selector.span.start);
                    let start = prev + between.find(',').map_or(0, |i| i + 1) as u32;
                    let text = ctx.slice_range(start, selector.span.end).trim_start();
                    Span {
                        start,
                        end: start + text.len() as u32,
                    }
                }
                None => selector.span,
            };
            let raw = ctx.slice(selector.span);
            let trimmed = raw.trim();
            let leading = strip_leading_comments(trimmed);
            let has_ampersand = contains_nesting_selector(trimmed);
            let explicit_ampersand = leading.strip_prefix('&');
            let implicit_valid =
                explicit_ampersand.is_none_or(|rest| !has_combinator_after_ampersand(rest));
            let valid = if self.explicit {
                has_ampersand && !starts_with_combinator(leading)
            } else {
                implicit_valid
            };
            if valid {
                continue;
            }
            let fix = if self.explicit {
                let at =
                    selector.span.start + (raw.len() - strip_leading_comments(raw).len()) as u32;
                Some(Fix::single(Span { start: at, end: at }, "& ").with_node(rule.span))
            } else if let Some(rest) = explicit_ampersand {
                let amp_start = selector.span.start + (raw.len() - leading.len()) as u32;
                let whitespace = rest.len() - rest.trim_start().len();
                Some(
                    Fix::single(
                        Span {
                            start: amp_start,
                            end: amp_start + 1 + whitespace as u32,
                        },
                        "",
                    )
                    .with_node(rule.span),
                )
            } else {
                None
            };
            let mode = if self.explicit {
                "explicit"
            } else {
                "implicit"
            };
            ctx.report_with_fix(Self::NAME, report_span, expected_message(mode), fix);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::expected_message;
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    #[test]
    fn stylelint_explicit() {
        let pass = [
            "a {}",
            "@media all { a {} }",
            "a { & a {} }",
            "a { & > a {} }",
            "a { &:hover {} }",
            "a { &.foo {} }",
            "a { :not(&) {} }",
            "a { a & {} }",
            "a { & /* foo */ a, .bar /* baz */ & {} }",
            "a { /* bar */ & a, /* baz */ .foo & {} }",
            ".a {\n\t& .foo {\n\t\t& > #bar {}\n\t}\n}",
        ];

        let fail = [
            reject(
                "a { a {} }",
                Some("a { & a {} }"),
                expected_message("explicit"),
                (1, 5, 1, 6),
            )
            .with_edit_info(0, (4, 5, "& a")),
            reject(
                "a { > a {} }",
                Some("a { & > a {} }"),
                expected_message("explicit"),
                (1, 5, 1, 8),
            )
            .with_edit_info(0, (4, 5, "& >")),
            reject(
                "a { [foo] {} }",
                Some("a { & [foo] {} }"),
                expected_message("explicit"),
                (1, 5, 1, 10),
            )
            .with_edit_info(0, (4, 5, "& [")),
            reject(
                "a { + a & {} }",
                Some("a { & + a & {} }"),
                expected_message("explicit"),
                (1, 5, 1, 10),
            )
            .with_edit_info(0, (4, 5, "& +")),
            reject(
                "a { @media all { a {} } }",
                Some("a { @media all { & a {} } }"),
                expected_message("explicit"),
                (1, 18, 1, 19),
            )
            .with_edit_info(0, (17, 18, "& a")),
            reject(
                "a { ~ /* foo */ a {} }",
                Some("a { & ~ /* foo */ a {} }"),
                expected_message("explicit"),
                (1, 5, 1, 18),
            )
            .with_edit_info(0, (4, 5, "& ~")),
            reject_warnings(
                "a { > .foo, /* bar */ + .baz {} }",
                Some("a { & > .foo, /* bar */ & + .baz {} }"),
                vec![
                    (expected_message("explicit"), (1, 5, 1, 11)),
                    (expected_message("explicit"), (1, 12, 1, 28)),
                ],
            )
            .with_edit_info(0, (4, 5, "& >")),
            reject_warnings(
                "a {\n\t>  .foo {}\n\t+\n\t.bar {}\n}",
                Some("a {\n\t& >  .foo {}\n\t& +\n\t.bar {}\n}"),
                vec![
                    (expected_message("explicit"), (2, 2, 2, 9)),
                    (expected_message("explicit"), (3, 2, 4, 6)),
                ],
            )
            .with_edit_info(0, (5, 6, "& >"))
            .with_edit_info(1, (17, 18, "& +")),
        ];

        Tester::new(
            "relative-selector-nesting-notation",
            json!(["explicit"]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn stylelint_implicit() {
        let pass = [
            "a {}",
            "a { a {} }",
            "a { > a {} }",
            "a { &:hover {} }",
            "a { &.foo {} }",
            "a { :not(&) {} }",
            "a { [foo] {} }",
            "a { a & {} }",
            "a { + a & {} }",
            "a { a, .foo /* bar */ {} }",
            "a { /* bar */ a, /* baz */ .foo {} }",
        ];

        let fail = [
            reject(
                "a { & a {} }",
                Some("a { a {} }"),
                expected_message("implicit"),
                (1, 5, 1, 8),
            )
            .with_edit_info(0, (4, 6, "")),
            reject(
                "a { & > a {} }",
                Some("a { > a {} }"),
                expected_message("implicit"),
                (1, 5, 1, 10),
            )
            .with_edit_info(0, (4, 6, "")),
            reject(
                "a { & > a & {} }",
                Some("a { > a & {} }"),
                expected_message("implicit"),
                (1, 5, 1, 12),
            )
            .with_edit_info(0, (4, 6, "")),
            reject(
                "a { & /* foo */ a {} }",
                Some("a { /* foo */ a {} }"),
                expected_message("implicit"),
                (1, 5, 1, 18),
            )
            .with_edit_info(0, (4, 6, "")),
            reject_warnings(
                "a { & .foo, /* bar */ & .baz {} }",
                Some("a { .foo, /* bar */ .baz {} }"),
                vec![
                    (expected_message("implicit"), (1, 5, 1, 11)),
                    (expected_message("implicit"), (1, 12, 1, 28)),
                ],
            )
            .with_edit_info(0, (4, 6, "")),
            reject_warnings(
                "a {\n\t& .foo {}\n\t& .bar {}\n}",
                Some("a {\n\t.foo {}\n\t.bar {}\n}"),
                vec![
                    (expected_message("implicit"), (2, 2, 2, 8)),
                    (expected_message("implicit"), (3, 2, 3, 8)),
                ],
            )
            .with_edit_info(0, (5, 7, ""))
            .with_edit_info(1, (16, 18, "")),
        ];

        Tester::new(
            "relative-selector-nesting-notation",
            json!(["implicit"]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn comments_and_strings_edge_cases() {
        Tester::new(
            "relative-selector-nesting-notation",
            json!(["explicit"]),
            [],
            [
                reject(
                    "a { [data-val=\"a&b\"] {} }",
                    Some("a { & [data-val=\"a&b\"] {} }"),
                    expected_message("explicit"),
                    (1, 5, 1, 21),
                ),
                reject_warnings(
                    "a { > .foo,\n  + .baz {} }",
                    Some("a { & > .foo,\n  & + .baz {} }"),
                    vec![
                        (expected_message("explicit"), (1, 5, 1, 11)),
                        (expected_message("explicit"), (1, 12, 2, 6)),
                    ],
                ),
            ],
        )
        .test();

        Tester::new(
            "relative-selector-nesting-notation",
            json!(["implicit"]),
            ["a { &/* comment */:hover {} }"],
            [],
        )
        .test();
    }
}
