//! Disallows invalid position declarations (`no-invalid-position-declaration`).
//!
//! # Checked Constructs
//!
//! 1. **Root-level declarations**: Standard CSS declarations and custom
//!    properties placed directly at the stylesheet root (outside any rule or
//!    at-rule block) are disallowed.
//! 2. **Nesting-supported at-rules (`nestingSupportedAtKeywords`)**:
//!    Declarations placed directly inside conditional/group at-rules such as
//!    `@media`, `@supports`, `@container`, `@layer`, `@starting-style`, and
//!    `@apply` are only allowed when nested inside an enclosing style rule, a
//!    declaration-containing at-rule (such as `@scope`, `@mixin`, `@page`, or
//!    `@font-face`), or an at-rule matching `ignoreAtRules`.
//! 3. **Declaration-containing and other at-rules**: Declarations inside style
//!    rules, `@keyframes` blocks, `declarationContainingAtKeywords` (`@page`,
//!    `@font-face`, `@property`, `@counter-style`, `@font-palette-values`,
//!    `@scope`, `@mixin`, `@function`, `@position-try`, `@view-transition`,
//!    etc.), and at-rules not in `nestingSupportedAtKeywords` are allowed.
//! 4. **Non-standard syntax exclusions (`isStandardSyntaxDeclaration`)**:
//!    Preprocessor variable declarations (`$var: 1`, `ns.$var: 1`, `@var: 1`),
//!    SCSS nested properties (`font: { size: 12px; }`), Less `:extend(...)`,
//!    and Less property merges (`transform+_: scale(2)`) are ignored.

use crate::{
    context::{AstParent, LintContext},
    rules::Rule,
    utils::{
        OptionMatcher, options_matches, parse_option_matchers,
        reference::{
            DECLARATION_CONTAINING_AT_KEYWORDS, NESTING_SUPPORTED_AT_KEYWORDS, in_set_ignore_case,
        },
    },
};
use oxc_css_parser::{
    Span,
    ast::{AtRule, Declaration},
};
use serde_json::{Map, Value};

/// Diagnostic message emitted when a declaration appears in an invalid position.
pub const REJECTED_MESSAGE: &str = "Invalid position for declaration";

crate::define_stx_lint! {
    /// Report declarations outside a rule or at-rule that can contain them.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/no-invalid-position-declaration/>
    ///
    /// Enable with `true`. Declarations inside style rules, keyframes, and
    /// supported at-rule contexts such as `@font-face` and `@page` are allowed.
    /// `ignoreAtRules` accepts exact names or slash-delimited regexes without
    /// `@`; a matching ancestor exempts the declaration.
    ///
    /// ```css
    /// @media print { color: red; } /* Needs a style rule inside @media */
    /// ```
    "no-invalid-position-declaration", correctness, recommended = true;
    pub struct NoInvalidPositionDeclaration {
        /// Matcher patterns from `ignoreAtRules` secondary option.
        ignore_at_rules: Vec<OptionMatcher>,
    }
}

impl NoInvalidPositionDeclaration {
    /// Creates a new rule instance from secondary options.
    #[must_use]
    pub fn from_config(secondary: Option<&Map<String, Value>>) -> Self {
        Self {
            ignore_at_rules: parse_option_matchers(secondary, "ignoreAtRules"),
        }
    }

    /// Returns `true` if `at_rule` matches any pattern in `ignoreAtRules`.
    #[inline]
    #[must_use]
    fn is_ignored_at_rule(&self, at_rule: &AtRule<'_>) -> bool {
        options_matches(&self.ignore_at_rules, at_rule.name.name)
    }
}

/// Returns `true` if `at_rule` is in `DECLARATION_CONTAINING_AT_KEYWORDS` (or a vendor-prefixed alias).
#[inline]
#[must_use]
fn is_declaration_containing_at_rule(at_rule: &AtRule<'_>) -> bool {
    in_set_ignore_case(DECLARATION_CONTAINING_AT_KEYWORDS, at_rule.name.name)
        || at_rule.name.name.eq_ignore_ascii_case("-ms-viewport")
}

impl Rule for NoInvalidPositionDeclaration {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn check_declaration<'a>(&self, decl: &'a Declaration<'a>, ctx: &mut LintContext<'a>) {
        if ctx.in_keyframes() || ctx.less_detached_depth > 0 {
            return;
        }

        if !is_standard_syntax_declaration(decl, ctx) {
            return;
        }

        match ctx.ancestors.last() {
            Some(AstParent::QualifiedRule(_) | AstParent::KeyframeBlock(_)) => return,
            Some(AstParent::AtRule(parent)) => {
                if is_declaration_containing_at_rule(parent) {
                    return;
                }
                // Nesting-supported at-rules only allow declarations when nested inside a rule,
                // a declaration-containing at-rule, or an ignored at-rule.
                if in_set_ignore_case(NESTING_SUPPORTED_AT_KEYWORDS, parent.name.name) {
                    let has_valid_ancestor = ctx.ancestors.iter().any(|ancestor| match ancestor {
                        AstParent::QualifiedRule(_) | AstParent::KeyframeBlock(_) => true,
                        AstParent::AtRule(at_rule) => {
                            is_declaration_containing_at_rule(at_rule)
                                || self.is_ignored_at_rule(at_rule)
                        }
                    });
                    if has_valid_ancestor {
                        return;
                    }
                } else {
                    return;
                }
            }
            None => {}
        }

        let span = decl.span();
        let end = span.end + u32::from(ctx.source.as_bytes().get(span.end as usize) == Some(&b';'));
        ctx.report(self.name(), Span { end, ..span }, REJECTED_MESSAGE);
    }
}

/// Mirrors Stylelint's `isStandardSyntaxDeclaration(decl)`.
#[must_use]
fn is_standard_syntax_declaration(decl: &Declaration<'_>, ctx: &LintContext<'_>) -> bool {
    let prop = ctx.slice(decl.name.span()).trim();
    if prop.is_empty() {
        return false;
    }
    // Sass variable (`$var: x`) or namespaced Sass variable (`namespace.$var: x`)
    if prop.starts_with('$') || prop.contains(".$") {
        return false;
    }
    // Less variable (`@var: x`), excluding interpolation (`@{var}`)
    if prop.starts_with('@') && !prop.starts_with("@{") {
        return false;
    }
    // Less property merge (`transform+: scale(2)`, `transform+_: scale(2)`)
    if prop.ends_with('+') || prop.ends_with("+_") {
        return false;
    }
    // Less `&:extend(...)` parsed as a declaration
    if prop == "&" {
        return false;
    }
    // Top-level SCSS nested properties (`font: { size: 12px; }`) parsed as a declaration
    let after_name =
        ctx.source[decl.name.span().end as usize..decl.span().end as usize].trim_start();
    if let Some(after_colon) = after_name.strip_prefix(':')
        && after_colon.trim_start().starts_with('{')
        && !prop.starts_with("--")
    {
        return false;
    }
    // SCSS nested properties (`font: { size: 12px; }`) or other untracked sub-blocks
    if is_in_untracked_block(ctx.source, &ctx.ancestors, decl.span().start) {
        return false;
    }
    true
}

/// Checks whether `decl_start` lies inside an untracked `{ ... }` block (such as
/// `Statement::SassNestedProperties`) within the innermost `AstParent`.
#[must_use]
fn is_in_untracked_block(source: &str, ancestors: &[AstParent<'_>], decl_start: u32) -> bool {
    let scan_start = match ancestors.last() {
        Some(AstParent::QualifiedRule(rule)) => (rule.block.span.start as usize).saturating_add(1),
        Some(AstParent::KeyframeBlock(kf)) => (kf.block.span.start as usize).saturating_add(1),
        Some(AstParent::AtRule(at_rule)) => at_rule
            .block
            .as_ref()
            .map_or(0, |b| (b.span.start as usize).saturating_add(1)),
        None => 0,
    };

    let scan_end = (decl_start as usize).min(source.len());
    if scan_start >= scan_end {
        return false;
    }

    let bytes = source.as_bytes();
    let mut i = scan_start;
    let mut depth = 0usize;

    while i < scan_end {
        match bytes[i] {
            b'\'' | b'"' => {
                let quote = bytes[i];
                i += 1;
                while i < scan_end {
                    if bytes[i] == b'\\' {
                        i = skip_escape(source, i);
                        continue;
                    }
                    if bytes[i] == quote {
                        i += 1;
                        break;
                    }
                    i += 1;
                }
            }
            b'/' if i + 1 < scan_end && bytes[i + 1] == b'*' => {
                i += 2;
                while i + 1 < scan_end && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                    i += 1;
                }
                i = (i + 2).min(scan_end);
            }
            b'/' if i + 1 < scan_end && bytes[i + 1] == b'/' => {
                i += 2;
                while i < scan_end && bytes[i] != b'\n' {
                    i += 1;
                }
            }
            b'{' => {
                depth += 1;
                i += 1;
            }
            b'}' => {
                depth = depth.saturating_sub(1);
                i += 1;
            }
            _ => {
                i += 1;
            }
        }
    }

    depth > 0
}

/// Advances past a backslash escape sequence in a UTF-8 safe manner.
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
    use super::REJECTED_MESSAGE;
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    #[test]
    fn stylelint_default_options() {
        Tester::new(
            "no-invalid-position-declaration",
            json!(true),
            [
                "a { --foo: red; }",
                ":root { --foo: red; }",
                "@media all { a { color: red; } }",
                "@supports (color: red) { a { color: red; } }",
                "@container (width > 10em) { a { color: red; } }",
                "@layer { a { color: red; } }",
                "a { @apply --foo { color: red; } }",
                "@keyframes foo {\n\t0% { color: red; }\n}",
                "@page {\n\tsize: 11in;\n\t@top-right {\n\t\tcontent: \"foo\";\n\t}\n}",
                "@font-face {\n\tfont-family: \"foo\";\n\tsrc: url(\"bar.woff\");\n}",
                "@mixin --foo() {\n\tcolor: red;\n}",
                "@scope (.foo) {\n\tcolor: red;\n}",
                "@media all {\n\t@supports (color: red) {\n\t\ta { color: red; }\n\t}\n}",
                "a {\n\t@media all {\n\t\tcolor: red;\n\t}\n}",
                "@mixin --foo() {\n\t@supports (text-wrap: pretty) {\n\t\ttext-wrap: pretty;\n\t}\n}",
                "@scope (.foo) {\n\t@media all {\n\t\tcolor: red;\n\t}\n}",
            ],
            [
                reject("--foo: red;", None, REJECTED_MESSAGE, (1, 1, 1, 12)),
                reject("color: red;", None, REJECTED_MESSAGE, (1, 1, 1, 12)),
                reject(
                    "--foo: red;\na { color: blue; }",
                    None,
                    REJECTED_MESSAGE,
                    (1, 1, 1, 12),
                ),
                reject(
                    "color: red;\na { color: blue; }",
                    None,
                    REJECTED_MESSAGE,
                    (1, 1, 1, 12),
                ),
                reject(
                    "a { color: blue; }\n--foo: red;",
                    None,
                    REJECTED_MESSAGE,
                    (2, 1, 2, 12),
                ),
                reject(
                    "a { color: blue; }\ncolor: red;",
                    None,
                    REJECTED_MESSAGE,
                    (2, 1, 2, 12),
                ),
                reject_warnings(
                    "--foo: red;\ncolor: blue;",
                    None,
                    vec![
                        (REJECTED_MESSAGE.to_string(), (1, 1, 1, 12)),
                        (REJECTED_MESSAGE.to_string(), (2, 1, 2, 13)),
                    ],
                ),
                reject(
                    "@import url(\"foo.css\");\n--foo: red;\na { color: blue; }",
                    None,
                    REJECTED_MESSAGE,
                    (2, 1, 2, 12),
                ),
                reject(
                    "@import url(\"foo.css\");\ncolor: red;\na { color: blue; }",
                    None,
                    REJECTED_MESSAGE,
                    (2, 1, 2, 12),
                ),
                reject_warnings(
                    "--foo: red;\n\na {\n\tcolor: blue;\n}\n\ncolor: pink;",
                    None,
                    vec![
                        (REJECTED_MESSAGE.to_string(), (1, 1, 1, 12)),
                        (REJECTED_MESSAGE.to_string(), (7, 1, 7, 13)),
                    ],
                ),
                reject(
                    "/* Comment */\n--foo: red;\n/* Another comment */",
                    None,
                    REJECTED_MESSAGE,
                    (2, 1, 2, 12),
                ),
                reject(
                    "@charset \"UTF-8\";\ncolor: red;",
                    None,
                    REJECTED_MESSAGE,
                    (2, 1, 2, 12),
                ),
                reject(
                    "@media all { color: red; }",
                    None,
                    REJECTED_MESSAGE,
                    (1, 14, 1, 25),
                ),
                reject(
                    "@supports (color: red) { color: red; }",
                    None,
                    REJECTED_MESSAGE,
                    (1, 26, 1, 37),
                ),
                reject(
                    "@container (width > 10em) { color: red; }",
                    None,
                    REJECTED_MESSAGE,
                    (1, 29, 1, 40),
                ),
                reject(
                    "@layer { color: red; }",
                    None,
                    REJECTED_MESSAGE,
                    (1, 10, 1, 21),
                ),
                reject(
                    "@apply --foo { color: red; }",
                    None,
                    REJECTED_MESSAGE,
                    (1, 16, 1, 27),
                ),
                reject(
                    "@starting-style { color:red; }",
                    None,
                    REJECTED_MESSAGE,
                    (1, 19, 1, 29),
                ),
                reject_warnings(
                    "@media all {\n\tcolor: red;\n\tcolor: blue;\n}",
                    None,
                    vec![
                        (REJECTED_MESSAGE.to_string(), (2, 2, 2, 13)),
                        (REJECTED_MESSAGE.to_string(), (3, 2, 3, 14)),
                    ],
                ),
                reject(
                    "@supports (color: red) {\n\ta { color: red; }\n\tcolor: blue;\n}",
                    None,
                    REJECTED_MESSAGE,
                    (3, 2, 3, 14),
                ),
                reject(
                    "@media all {\n\t@supports (color: red) {\n\t\tcolor: red;\n\t}\n}",
                    None,
                    REJECTED_MESSAGE,
                    (3, 3, 3, 14),
                ),
            ],
        )
        .test();
    }

    #[test]
    fn stylelint_ignore_at_rules() {
        Tester::new(
            "no-invalid-position-declaration",
            json!([true, { "ignoreAtRules": ["--foo", "/^--bar-/"] }]),
            [
                "@--foo { @media all { color: red; } }",
                "@--bar-baz qux { @media all { color: red; } }",
            ],
            [
                reject(
                    "@foo { @media all { color: red; } }",
                    None,
                    REJECTED_MESSAGE,
                    (1, 21, 1, 32),
                ),
                reject(
                    "@--bar { @media all { color: red; } }",
                    None,
                    REJECTED_MESSAGE,
                    (1, 23, 1, 34),
                ),
                reject(
                    "@media all { color: red; }",
                    None,
                    REJECTED_MESSAGE,
                    (1, 14, 1, 25),
                ),
            ],
        )
        .test();
    }

    #[test]
    fn declaration_contexts_and_span() {
        let fail = [
            reject_warnings(
                "color: red;\n@layer { color: blue; }",
                None,
                vec![
                    (REJECTED_MESSAGE.into(), (1, 1, 1, 12)),
                    (REJECTED_MESSAGE.into(), (2, 10, 2, 22)),
                ],
            ),
            reject_warnings(
                "color: red",
                None,
                vec![(REJECTED_MESSAGE.into(), (1, 1, 1, 11))],
            ),
        ];
        Tester::new(
            "no-invalid-position-declaration",
            json!(true),
            [
                "a { color: red; }",
                "@font-face { font-family: x; }",
                "@page { margin: 1px; }",
                "@page { @top-right { content: \"foo\"; } }",
                "@keyframes foo { 0% { color: red; } }",
                "@property --x { initial-value: 1px; }",
            ],
            &fail,
        )
        .test();
    }

    #[test]
    fn ignores_configured_at_rules_and_non_standard_declarations() {
        Tester::new(
            "no-invalid-position-declaration",
            json!([true, {"ignoreAtRules": ["layer", "/^custom-/"]}]),
            [
                "@layer { color: red; } @custom-rule { color: blue; }",
                "$var: 10px;",
                "a { font: { size: 12px; } }",
                "font: { size: 12px; }",
            ],
            &[],
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }
}
