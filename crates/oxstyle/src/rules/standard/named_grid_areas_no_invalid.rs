//! Disallows invalid named grid areas (`named-grid-areas-no-invalid`).
//!
//! # Checked Constructs
//! 1. **Grid Template Properties (`propertyRegexes.gridAreaNames`)**: Inspects
//!    `grid-template-areas`, `grid-template`, and `grid` declarations
//!    case-insensitively.
//! 2. **Non-Empty Row Strings**: Reports `Expected cell token within string` on every
//!    quoted string that contains no cell tokens (e.g. `""` or `''`).
//! 3. **Consistent Column Counts**: Reports `Expected same number of cell tokens in each string`
//!    on the first row string whose cell count differs from the first row's cell count.
//! 4. **Contiguous Filled Rectangles (`findNotContiguousOrRectangular`)**: Verifies that
//!    every named grid area (excluding null cell tokens composed of `.` characters)
//!    occupies a single contiguous filled-in rectangle, reporting violations in
//!    lexicographical order of area name on the first row string containing that name.
//! 5. **Non-Standard Syntax Exclusions (`isStandardSyntaxValue`)**: Skips declarations
//!    containing arrow functions (`=>`) or SCSS/Less/CSS-in-JS interpolations
//!    (`#{...}`, `@{...}`, `${...}`).

use crate::{
    context::LintContext,
    utils::{ValueTokenKind, tokenize_value},
};
use oxc_css_parser::{
    Span,
    ast::{Declaration, InterpolableIdent},
};

crate::define_oxstyle_rule! {
    /// Require named grid areas to form filled rectangles.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/named-grid-areas-no-invalid>
    ///
    /// ### What it does
    ///
    /// Enable with `true`; there are no rule-specific secondary options. In
    /// `grid-template-areas`, `grid-template`, and `grid`, each quoted row must
    /// contain at least one cell and have the same number of cells as every
    /// other row. Dot-only tokens are empty cells. Values with arrow-function
    /// syntax are skipped.
    ///
    /// Example: `a { grid-template-areas: "x x" "x y"; }` is reported because
    /// `x` forms an L shape rather than a rectangle.
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to avoid grids with no named areas. An invalid `grid-template-areas` value
    /// [invalidates the whole declaration](https://developer.mozilla.org/en-US/docs/Web/CSS/Reference/Properties/grid-template-areas#values).
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// a { grid-template-areas: "" }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// a { grid-template-areas: "a a a"
    ///                          "b b b"; }
    /// ```
    "named-grid-areas-no-invalid", correctness,
    recommended = true,
    short_description = "Disallow invalid named grid areas.";
        #[derive(Debug, Clone)]
    pub struct NamedGridAreasNoInvalid;
}

/// Diagnostic message reported when a grid row string contains no cell tokens.
pub const EXPECTED_TOKEN_MESSAGE: &str = "Expected cell token within string";

/// Diagnostic message reported when grid row strings do not all have the same number of cells.
pub const EXPECTED_SAME_NUMBER_MESSAGE: &str = "Expected same number of cell tokens in each string";

/// Formats the diagnostic message when a named grid area does not form a single filled rectangle.
#[must_use]
pub fn expected_rectangle_message(name: &str) -> String {
    format!("Expected single filled-in rectangle for \"{name}\"")
}

impl crate::rules::CssRule for NamedGridAreasNoInvalid {
    fn from_configuration(
        _primary: Option<&serde_json::Value>,
        _secondary: Option<&serde_json::Value>,
    ) -> Option<Self> {
        Some(NamedGridAreasNoInvalid)
    }
    fn run<'a>(
        &self,
        node: &crate::lint::semantic::AstNode<'a>,
        ctx: &mut crate::lint::context::LintContext<'a>,
    ) {
        let crate::lint::semantic::AstKind::Declaration(decl) = node.kind() else {
            return;
        };
        self.check_declaration(decl, ctx);
    }
}

crate::impl_rule_runner!(NamedGridAreasNoInvalid, run = [Declaration]);

impl NamedGridAreasNoInvalid {
    fn check_declaration<'a>(&self, decl: &'a Declaration<'a>, ctx: &mut LintContext<'a>) {
        let prop_end = if let InterpolableIdent::Literal(ident) = &decl.name {
            let name: &str = ident.name;
            if !name.eq_ignore_ascii_case("grid-template-areas")
                && !name.eq_ignore_ascii_case("grid-template")
                && !name.eq_ignore_ascii_case("grid")
            {
                return;
            }
            ident.span.end
        } else {
            return;
        };

        let value_tokens = tokenize_value(
            ctx.source,
            Span {
                start: prop_end,
                end: decl
                    .important
                    .as_ref()
                    .map_or(decl.span.end, |important| important.span.start),
            },
        );

        let has_non_standard_syntax = value_tokens.windows(2).any(|pair| {
            (pair[0].raw == "=" && pair[1].raw == ">" && pair[0].span.end == pair[1].span.start)
                || ((pair[0].raw == "#" || pair[0].raw == "@" || pair[0].raw == "$")
                    && pair[1].raw.starts_with('{')
                    && pair[0].span.end == pair[1].span.start)
        }) || value_tokens
            .iter()
            .any(|tok| tok.raw.contains("#{") || tok.raw.contains("@{") || tok.raw.contains("${"));
        if has_non_standard_syntax {
            return;
        }

        let mut rows: Vec<(Vec<&str>, Span)> = Vec::new();
        let mut empty_row = false;

        for token in value_tokens {
            if token.kind != ValueTokenKind::String {
                continue;
            }
            let quote = token.raw.as_bytes()[0] as char;
            let content = &token.raw[1..];
            let cells: Vec<_> = content
                .strip_suffix(quote)
                .unwrap_or(content)
                .split_whitespace()
                .collect();
            if cells.is_empty() {
                ctx.report(Self::NAME, token.span, EXPECTED_TOKEN_MESSAGE);
                empty_row = true;
            } else {
                rows.push((cells, token.span));
            }
        }

        if empty_row || rows.is_empty() {
            return;
        }

        let first_cols = rows[0].0.len();
        if let Some((_, mismatch_span)) = rows.iter().find(|(tokens, _)| tokens.len() != first_cols)
        {
            ctx.report(Self::NAME, *mismatch_span, EXPECTED_SAME_NUMBER_MESSAGE);
            return;
        }

        let mut areas: Vec<(&str, Vec<(usize, usize)>)> = Vec::new();
        for (r_idx, (tokens, _)) in rows.iter().enumerate() {
            for (c_idx, &token) in tokens.iter().enumerate() {
                if token.bytes().all(|b| b == b'.') {
                    continue;
                }
                match areas.iter_mut().find(|(name, _)| *name == token) {
                    Some((_, coords)) => coords.push((r_idx, c_idx)),
                    None => areas.push((token, vec![(r_idx, c_idx)])),
                }
            }
        }

        areas.sort_by_key(|(name, _)| *name);

        for (name, coords) in areas {
            let min_r = coords.iter().map(|c| c.0).min().unwrap_or(0);
            let max_r = coords.iter().map(|c| c.0).max().unwrap_or(0);
            let min_c = coords.iter().map(|c| c.1).min().unwrap_or(0);
            let max_c = coords.iter().map(|c| c.1).max().unwrap_or(0);
            let expected_count = (max_r - min_r + 1) * (max_c - min_c + 1);
            if coords.len() != expected_count {
                ctx.report(
                    Self::NAME,
                    rows[coords[0].0].1,
                    expected_rectangle_message(name),
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    #[test]
    fn stylelint_official_suite() {
        let pass = vec![
            r#"a { grid-template-areas: 1fr / auto 1fr auto; }"#,
            r#"a { grid-template-areas: "a a a" "b b b"; }"#,
            r#"a { GRID-TEMPLATE-AREAS: "a a a" "b b b"; }"#,
            "a {\n\tgrid-template-areas: \"head head\"\n\t\t\"nav  main\"\n\t\t\"nav  foot\";\n}",
            "a {\n\tgrid-template-areas:\n\t\t/* \"\" */ \"head head\"\n\t\t\"nav  main\" /* \"a b c\" */\n\t\t\"nav  foot\" /* \"\" */;\n}",
            r#"a { grid-template-areas: none; }"#,
            r#"a { grid-template-areas:    none; }"#,
            r#"a { grid-template-areas: /*comment*/ none /* comment */; }"#,
            r#"a { grid-template-areas: /*comment*/ NONE /* comment */; }"#,
            r#"a { grid-template-areas: NONE; }"#,
            r#"a { grid-template-areas: /* comment "" " */ none; }"#,
            "a {\n\tgrid-template-areas: /* \"comment\" */ none /* \"comment \" */;\n}",
            "a {\n\tgrid-template:\n\t\t\"a a a\" 40px\n\t\t\"b c c\" 40px\n\t\t\"b c c\" 40px / 1fr 1fr 1fr;\n}",
            r#"a { grid-template-areas: ({ $foo }) => ($foo === 'any string with different number of tokens than return values' ? 'a a a' : 'b b b'); }"#,
            ".test-grid {\n\tgrid-template:\n\t\t\"a a a\"\n\t\t\"b b\tb\";\n}",
        ];

        let fail = vec![
            reject(
                r#"a { grid-template-areas: "a a a" "b b"; }"#,
                None,
                EXPECTED_SAME_NUMBER_MESSAGE,
                (1, 34, 1, 39),
            ),
            reject(
                r#"a { grid-template-areas: "a a a" "b b a"; }"#,
                None,
                expected_rectangle_message("a"),
                (1, 26, 1, 33),
            ),
            reject_warnings(
                r#"a { grid-template-areas: "a c a" "c b a"; }"#,
                None,
                vec![
                    (expected_rectangle_message("a"), (1, 26, 1, 33)),
                    (expected_rectangle_message("c"), (1, 26, 1, 33)),
                ],
            ),
            reject(
                "a {\n\tgrid-template-areas: \"header header header header\"\n\t\t\"main main . sidebar\"\n\t\t\"footer footer footer header\";\n}",
                None,
                expected_rectangle_message("header"),
                (2, 23, 2, 52),
            ),
            reject(
                r#"a { grid-template-areas: ""; }"#,
                None,
                EXPECTED_TOKEN_MESSAGE,
                (1, 26, 1, 28),
            ),
            reject(
                r#"a { grid-template-areas: /* "comment" */ ""; }"#,
                None,
                EXPECTED_TOKEN_MESSAGE,
                (1, 42, 1, 44),
            ),
            reject(
                "a { grid-template-areas:\n\t\"\";\n}",
                None,
                EXPECTED_TOKEN_MESSAGE,
                (2, 2, 2, 4),
            ),
            reject_warnings(
                r#"a { grid-template-areas: "" "" ""; }"#,
                None,
                vec![
                    (EXPECTED_TOKEN_MESSAGE.into(), (1, 26, 1, 28)),
                    (EXPECTED_TOKEN_MESSAGE.into(), (1, 29, 1, 31)),
                    (EXPECTED_TOKEN_MESSAGE.into(), (1, 32, 1, 34)),
                ],
            ),
            reject(
                "a {\n\tgrid-template-areas: /* none */\n\t\t\t\"\" /* none */;\n}",
                None,
                EXPECTED_TOKEN_MESSAGE,
                (3, 4, 3, 6),
            ),
            reject(
                r#"a { GRID-TEMPLATE-AREAS: ""; }"#,
                None,
                EXPECTED_TOKEN_MESSAGE,
                (1, 26, 1, 28),
            ),
            reject(
                "a {\n\tgrid-template:\n\t\t\"a a\" 40px\n\t\t\"b c c\" 40px\n\t\t\"b c c\" 40px / 1fr 1fr 1fr;\n}",
                None,
                EXPECTED_SAME_NUMBER_MESSAGE,
                (4, 3, 4, 10),
            ),
            reject(
                r#"a { grid: "" 200px "b" min-content; }"#,
                None,
                EXPECTED_TOKEN_MESSAGE,
                (1, 11, 1, 13),
            ),
        ];

        Tester::new("named-grid-areas-no-invalid", json!(true), &pass, &fail).test();
    }

    #[test]
    fn checks_grid_strings_but_not_comments_or_arrow_functions() {
        Tester::new(
            "named-grid-areas-no-invalid",
            json!(true),
            [
                r#"a { grid-template-areas: /* "" */ "head head" /* "a b c" */ "nav main"; }"#,
                r#"a { grid-template-areas /* : "" */: /* "" */ none; }"#,
                r#"a { grid-template-areas: ({ $foo }) => ($foo ? 'a' : 'b b'); }"#,
                r##"a { grid-template-areas: "#{$row1}" "b b"; }"##,
                r#"a { grid-template-areas: "a ... b" "a . b"; }"#,
            ],
            [reject_warnings(
                r#"a { grid-template-areas: "a" "b b" "" ''; }"#,
                None,
                vec![
                    (EXPECTED_TOKEN_MESSAGE.into(), (1, 36, 1, 38)),
                    (EXPECTED_TOKEN_MESSAGE.into(), (1, 39, 1, 41)),
                ],
            )],
        )
        .test();
    }

    #[test]
    fn reports_on_first_string_with_area_in_name_order() {
        let fail = [
            reject(
                "a { grid-template-areas: \"a a a\" \"b b a\"; }",
                None,
                expected_rectangle_message("a"),
                (1, 26, 1, 33),
            ),
            reject_warnings(
                "a { grid-template-areas: \"c b a\" \"a c a\"; }",
                None,
                vec![
                    (expected_rectangle_message("a"), (1, 26, 1, 33)),
                    (expected_rectangle_message("c"), (1, 26, 1, 33)),
                ],
            ),
            reject(
                "a { grid-template-areas: \"x y\" \"z y\" \"z x\"; }",
                None,
                expected_rectangle_message("x"),
                (1, 26, 1, 31),
            ),
            reject(
                "a { grid-template-areas: \"a a\" \"b b\" \"a a\" !important; }",
                None,
                expected_rectangle_message("a"),
                (1, 26, 1, 31),
            ),
        ];
        Tester::new("named-grid-areas-no-invalid", json!(true), [], fail).test();
    }
}
