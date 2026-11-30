//! Disallows the nesting selector `&` when it has no scoping root (`nesting-selector-no-missing-scoping-root`).
//!
//! # Checked Constructs
//! 1. **Style Rule Selectors**: Checks every nesting selector `&` in top-level style rules
//!    (and style rules nested only inside non-scoping at-rules such as `@media` or `@supports`).
//! 2. **`@scope` Preludes**: Checks every nesting selector `&` inside `<scope-start>` and
//!    `<scope-end>` selector lists of `@scope` at-rules that lack an outer scoping root.
//! 3. **Valid Scoping Roots (`hasValidScopingRoot`)**: An ancestor style rule, an ancestor
//!    `@scope` at-rule, or an ancestor at-rule matching `ignoreAtRules` satisfies the scoping
//!    requirement.
//! 4. **Ignored Constructs**: Comments (`/* & */`), quoted strings (`[data-x="&"]`), escaped
//!    ampersands (`\.foo\&bar`), and non-standard preprocessor interpolations (`#{...}`, `@{...}`)
//!    are ignored.

use crate::{
    context::{AstParent, LintContext},
    rules::Rule,
    utils::{OptionMatcher, at_rule_prelude_span, options_matches, parse_option_matchers},
};
use oxc_css_parser::{
    Span,
    ast::{AtRule, QualifiedRule},
};

crate::define_stx_lint! {
    /// Disallow the nesting selector `&` when it has no scoping root.
    ///
    /// Enable with `true`. The secondary `ignoreAtRules` option accepts a string
    /// or array of at-rule names without `@` and `/regex/` patterns. A matching ancestor at-rule,
    /// an enclosing style rule, or an enclosing `@scope` satisfies the check.
    /// This checks the text of style selectors and `@scope` preludes, not
    /// declarations or other at-rule preludes.
    ///
    /// Example: `& .item {}` is reported, but `.list { & .item {} }` passes.
    "nesting-selector-no-missing-scoping-root", correctness,
    short_description = "Disallow missing scoping root for nesting selectors.";
    #[derive(Debug, Default)]
    pub struct NestingSelectorNoMissingScopingRoot {
        /// Patterns for ancestor at-rules that count as valid scoping roots (`ignoreAtRules`).
        ignore_at_rules: Vec<OptionMatcher>,
    }
}

/// Diagnostic message reported when a nesting selector `&` has no scoping root.
pub const REJECTED_MESSAGE: &str = "Missing scoping root";

impl NestingSelectorNoMissingScopingRoot {
    /// Creates a new rule instance from secondary options.
    #[must_use]
    pub fn new(s: Option<&serde_json::Map<String, serde_json::Value>>) -> Self {
        Self {
            ignore_at_rules: parse_option_matchers(s, "ignoreAtRules"),
        }
    }

    /// Returns `true` if the current node is nested inside a valid scoping root
    /// (an ancestor style rule, `@scope`, or an at-rule matching `ignoreAtRules`).
    #[must_use]
    fn has_root(&self, ctx: &LintContext<'_>) -> bool {
        ctx.ancestors.iter().any(|p| match p {
            AstParent::QualifiedRule(_) => true,
            AstParent::AtRule(a) => {
                a.name.name.eq_ignore_ascii_case("scope")
                    || options_matches(&self.ignore_at_rules, a.name.name)
            }
            _ => false,
        })
    }

    /// Scans `raw` for unescaped nesting selectors `&` outside strings and comments.
    /// When `require_parens` is `true` (for `@scope` preludes), only `&` inside `(...)`
    /// selector groups are reported.
    fn report_ampersands<'a>(
        &self,
        raw: &'a str,
        base: u32,
        require_parens: bool,
        ctx: &mut LintContext<'a>,
    ) {
        if has_non_standard_interpolation(raw) {
            return;
        }

        let bytes = raw.as_bytes();
        let len = bytes.len();
        let mut i = 0usize;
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
                b'&' => {
                    if !require_parens || paren_depth > 0 {
                        let start = base + i as u32;
                        ctx.report(
                            self.name(),
                            Span {
                                start,
                                end: start + 1,
                            },
                            REJECTED_MESSAGE,
                        );
                    }
                    i += 1;
                }
                _ => {
                    i += 1;
                }
            }
        }
    }
}

/// Advances past a backslash escape sequence in `s` starting at `backslash_idx`.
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

/// Returns `true` if `s` contains SCSS (`#{`), Less (`@{`), or CSS-in-JS (`${`) interpolation.
#[inline]
fn has_non_standard_interpolation(s: &str) -> bool {
    s.contains("#{") || s.contains("@{") || s.contains("${")
}

impl Rule for NestingSelectorNoMissingScopingRoot {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn check_qualified_rule<'a>(&self, rule: &'a QualifiedRule<'a>, ctx: &mut LintContext<'a>) {
        let raw = ctx.slice(rule.selector.span);
        if !raw.contains('&') || self.has_root(ctx) {
            return;
        }
        self.report_ampersands(raw, rule.selector.span.start, false, ctx);
    }

    fn check_at_rule<'a>(&self, at_rule: &'a AtRule<'a>, ctx: &mut LintContext<'a>) {
        if !at_rule.name.name.eq_ignore_ascii_case("scope") {
            return;
        }
        let Some(sp) = at_rule_prelude_span(ctx.source, at_rule) else {
            return;
        };
        let raw = ctx.slice(sp);
        if !raw.contains('&') || self.has_root(ctx) {
            return;
        }
        self.report_ampersands(raw, sp.start, true, ctx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    #[test]
    fn default_config() {
        let pass = vec![
            "a {}",
            "a /* & */ {}",
            "a { & {} }",
            "a { && {} }",
            "a { & .foo {} }",
            "a { .foo & {} }",
            "a { .foo & .bar {} }",
            "a { :not(&) {} }",
            "a { &.foo, &.bar {} }",
            "a { :is(&.foo, &.bar) {} }",
            "a { .foo { & {} } }",
            "a { @media all { & {} } }",
            "@scope (a) { & {} }",
            "a { @scope (&) {} }",
            "a { @scope (.foo) to (&) {} }",
            "a { @scope (&) to (.foo) {} }",
        ];
        let fail = vec![
            reject("& {}", None, REJECTED_MESSAGE, (1, 1, 1, 2)),
            reject_warnings(
                "&& {}",
                None,
                vec![
                    (REJECTED_MESSAGE.to_string(), (1, 1, 1, 2)),
                    (REJECTED_MESSAGE.to_string(), (1, 2, 1, 3)),
                ],
            ),
            reject("& .foo {}", None, REJECTED_MESSAGE, (1, 1, 1, 2)),
            reject(".foo & {}", None, REJECTED_MESSAGE, (1, 6, 1, 7)),
            reject(".foo & .bar {}", None, REJECTED_MESSAGE, (1, 6, 1, 7)),
            reject(":not(&) {}", None, REJECTED_MESSAGE, (1, 6, 1, 7)),
            reject_warnings(
                "&.foo, &.bar {}",
                None,
                vec![
                    (REJECTED_MESSAGE.to_string(), (1, 1, 1, 2)),
                    (REJECTED_MESSAGE.to_string(), (1, 8, 1, 9)),
                ],
            ),
            reject_warnings(
                ":is(&.foo, &.bar) {}",
                None,
                vec![
                    (REJECTED_MESSAGE.to_string(), (1, 5, 1, 6)),
                    (REJECTED_MESSAGE.to_string(), (1, 12, 1, 13)),
                ],
            ),
            reject(
                "@media all { & {} }",
                None,
                REJECTED_MESSAGE,
                (1, 14, 1, 15),
            ),
            reject_warnings(
                "@media all { & {} .foo & {} }",
                None,
                vec![
                    (REJECTED_MESSAGE.to_string(), (1, 14, 1, 15)),
                    (REJECTED_MESSAGE.to_string(), (1, 24, 1, 25)),
                ],
            ),
            reject("@scope (&) {}", None, REJECTED_MESSAGE, (1, 9, 1, 10)),
            reject(
                "@scope (&) to (a) {}",
                None,
                REJECTED_MESSAGE,
                (1, 9, 1, 10),
            ),
            reject(
                "@scope (a) to (&) {}",
                None,
                REJECTED_MESSAGE,
                (1, 16, 1, 17),
            ),
            reject_warnings(
                "@scope (&) to (&) {}",
                None,
                vec![
                    (REJECTED_MESSAGE.to_string(), (1, 9, 1, 10)),
                    (REJECTED_MESSAGE.to_string(), (1, 16, 1, 17)),
                ],
            ),
        ];
        Tester::new(
            "nesting-selector-no-missing-scoping-root",
            json!(true),
            &pass,
            &fail,
        )
        .test();
    }

    #[test]
    fn ignore_at_rules() {
        let pass = vec!["@--foo { & {} }", "@--bar-baz qux { & {} }"];
        let fail = vec![
            reject(
                "@media all { & {} }",
                None,
                REJECTED_MESSAGE,
                (1, 14, 1, 15),
            ),
            reject("@--baz { & {} }", None, REJECTED_MESSAGE, (1, 10, 1, 11)),
        ];
        Tester::new(
            "nesting-selector-no-missing-scoping-root",
            json!([true, { "ignoreAtRules": ["--foo", "/^--bar-/"] }]),
            &pass,
            &fail,
        )
        .test();
    }

    #[test]
    fn comments_strings_escapes_and_interpolations() {
        let pass = vec![
            "a, /* & */ b {}",
            r#"[data-amp="&"] {}"#,
            r".foo\&bar {}",
            "#{&} {}",
            "@{amp} & {}",
            r#"@scope (a /* & */ [data-amp="&"]) {}"#,
            "@SCOPE (a) { & {} }",
        ];
        let fail = vec![
            reject(
                r#"[data-amp="&"] & {}"#,
                None,
                REJECTED_MESSAGE,
                (1, 16, 1, 17),
            ),
            reject("@SCOPE (&) {}", None, REJECTED_MESSAGE, (1, 9, 1, 10)),
            reject(
                "@media all { @supports (display: grid) { & {} } }",
                None,
                REJECTED_MESSAGE,
                (1, 42, 1, 43),
            ),
        ];
        Tester::new(
            "nesting-selector-no-missing-scoping-root",
            json!(true),
            &pass,
            &fail,
        )
        .test();
    }
}
