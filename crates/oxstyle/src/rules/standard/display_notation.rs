//! Enforces short or expanded keyword notation for `display` values (`display-notation`).
//!

//! # Checked Constructs
//!
//! 1. **Standard `display` declarations**: Inspects `display` declarations (case-insensitively)
//!    whose values consist solely of standard CSS identifier tokens (plus optional whitespace and
//!    comments).
//! 2. **Keyword normalization**: Sorts keywords by CSS Display Level 3 category
//!    (`display-outside` -> `display-inside` -> `display-list-item`), lowercases them, and looks
//!    up the normalized sequence in the mode's replacement table (`SHORT_TO_LONG` or
//!    `LONG_TO_SHORT`).
//! 3. **Ignored values**: Skips non-standard preprocessor values (such as Sass `$vars`, Less
//!    `@vars`, or interpolations), values containing functions (such as `var()`), and keyword
//!    combinations without a short/full equivalent (such as `none` or `run-in flow-root`).
//! 4. **Comment-preserving autofix**: Replaces the span from the first keyword to the last
//!    keyword with the target notation while preserving any block comments that appeared between
//!    the original keywords.

use oxc_css_parser::{Span, ast::Declaration};

use crate::{
    context::LintContext,
    diagnostic::Fix,
    utils::{
        DISPLAY_INSIDE_KEYWORDS, DISPLAY_LIST_ITEM_KEYWORD, DISPLAY_OUTSIDE_KEYWORDS,
        ValueTokenKind, decl_value_span, ident_name, is_standard_syntax_value, tokenize_value,
    },
};

/// Primary mode for `display-notation`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisplayMode {
    /// Require shortened `display` keyword notation (e.g. `block`, `inline-flex`).
    Short,
    /// Require expanded multi-keyword `display` notation (e.g. `block flow`, `inline flex`).
    Full,
}

/// Mapping from normalized short `display` values to their expanded `"full"` equivalents.
const SHORT_TO_LONG: &[(&str, &str)] = &[
    ("block list-item", "block flow list-item"),
    ("block", "block flow"),
    ("flex", "block flex"),
    ("flow list-item", "block flow list-item"),
    ("flow", "block flow"),
    ("flow-root", "block flow-root"),
    ("grid", "block grid"),
    ("inline list-item", "inline flow list-item"),
    ("inline", "inline flow"),
    ("inline-block", "inline flow-root"),
    ("inline-flex", "inline flex"),
    ("inline-grid", "inline grid"),
    ("inline-table", "inline table"),
    ("list-item", "block flow list-item"),
    ("ruby", "inline ruby"),
    ("run-in", "run-in flow"),
    ("table", "block table"),
];

/// Mapping from normalized expanded `display` values to their `"short"` equivalents.
const LONG_TO_SHORT: &[(&str, &str)] = &[
    ("block flex", "flex"),
    ("block flow list-item", "list-item"),
    ("block flow", "block"),
    ("block flow-root", "flow-root"),
    ("block grid", "grid"),
    ("block list-item", "list-item"),
    ("block table", "table"),
    ("flow list-item", "list-item"),
    ("inline flex", "inline-flex"),
    ("inline flow list-item", "inline list-item"),
    ("inline flow", "inline"),
    ("inline flow-root", "inline-block"),
    ("inline grid", "inline-grid"),
    ("inline ruby", "ruby"),
    ("inline table", "inline-table"),
    ("run-in flow", "run-in"),
];

/// Formats the diagnostic message when a `display` value does not match the configured notation.
#[must_use]
pub fn expected_message(unexpected: &str, expected: &str) -> String {
    format!("Expected \"{unexpected}\" to be \"{expected}\"")
}

/// Returns the canonical CSS Display sorting weight for a keyword (`outside` = 1, `inside` = 2,
/// `list-item` = 3, other = 0).
#[inline]
#[must_use]
fn keyword_order(keyword: &str) -> u8 {
    if DISPLAY_OUTSIDE_KEYWORDS
        .iter()
        .any(|k| k.eq_ignore_ascii_case(keyword))
    {
        1
    } else if DISPLAY_INSIDE_KEYWORDS
        .iter()
        .any(|k| k.eq_ignore_ascii_case(keyword))
    {
        2
    } else if DISPLAY_LIST_ITEM_KEYWORD
        .iter()
        .any(|k| k.eq_ignore_ascii_case(keyword))
    {
        3
    } else {
        0
    }
}

crate::define_oxstyle_rule! {
    /// Enforces short or expanded keyword notation for `display` values.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/display-notation>
    ///
    /// ### What it does
    ///
    /// Set the primary option to `"short"` or `"full"`. Auto-fix rewrites
    /// recognized equivalents and leaves other values, such as `none`, alone.
    ///
    /// ```css
    /// a { display: inline flex; } /* fixes to inline-flex with "short" */
    /// a { display: inline-flex; } /* fixes to inline flex with "full" */
    /// ```
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to enforce a convention. The `display` property accepts a
    /// [multi-keyword syntax](https://developer.mozilla.org/en-US/docs/Web/CSS/Guides/Display/Multi-keyword_syntax)
    /// that names the
    /// [outer and inner display types](https://drafts.csswg.org/css-display-3/#the-display-properties)
    /// separately, e.g. `inline flex`. Each single keyword maps to
    /// [such a pair](https://drafts.csswg.org/css-display-3/#display-value-summary), e.g.
    /// `inline-flex` to `inline flex` and `block` to `block flow`.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// a { display: block; }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// a { display: block flow; }
    /// ```
    "display-notation", style,
    fix = fix,
    short_description = "Specify short or long notation for the display property";
        #[derive(Debug, Clone)]
    pub struct DisplayNotation {
        mode: DisplayMode,
    }
}

impl DisplayNotation {
    /// Constructs the rule from the primary configuration value (`"short"` or `"full"`).
    #[must_use]
    pub fn from_primary(primary: &serde_json::Value) -> Option<Self> {
        let mode = match primary.as_str()? {
            "short" => DisplayMode::Short,
            "full" => DisplayMode::Full,
            _ => return None,
        };
        Some(Self { mode })
    }
}

impl crate::rules::CssRule for DisplayNotation {
    fn from_configuration(
        primary: Option<&serde_json::Value>,
        _secondary: Option<&serde_json::Value>,
    ) -> Option<Self> {
        let primary = primary?;
        DisplayNotation::from_primary(primary)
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

crate::impl_rule_runner!(DisplayNotation, run = [Declaration]);

impl DisplayNotation {
    fn check_declaration<'a>(&self, decl: &'a Declaration<'a>, ctx: &mut LintContext<'a>) {
        let Some(prop) = ident_name(&decl.name) else {
            return;
        };
        if !prop.eq_ignore_ascii_case("display") {
            return;
        }

        let Some(value_span) = decl_value_span(ctx.source, decl) else {
            return;
        };
        let value_raw = ctx.slice(value_span);
        if !is_standard_syntax_value(value_raw) {
            return;
        }

        let mut tokens = tokenize_value(ctx.source, value_span);
        if tokens.is_empty() || tokens.len() > 3 {
            return;
        }
        if tokens.iter().any(|token| {
            token.kind != ValueTokenKind::Ident || !is_standard_syntax_value(token.raw)
        }) {
            return;
        }

        let first_span = tokens[0].span;
        let last_span = tokens[tokens.len() - 1].span;

        tokens.sort_by_key(|token| keyword_order(token.raw));

        let mut normalized = String::with_capacity(value_raw.len());
        for (idx, token) in tokens.iter().enumerate() {
            if idx > 0 {
                normalized.push(' ');
            }
            for ch in token.raw.chars() {
                normalized.push(ch.to_ascii_lowercase());
            }
        }

        let table = match self.mode {
            DisplayMode::Short => LONG_TO_SHORT,
            DisplayMode::Full => SHORT_TO_LONG,
        };
        let Some(&(_, replacement)) = table.iter().find(|(key, _)| *key == normalized) else {
            return;
        };

        let span = Span {
            start: first_span.start,
            end: last_span.end,
        };

        let mut fix_value = String::from(replacement);
        append_comments_between(&mut fix_value, ctx.source, first_span.end, last_span.start);

        ctx.report_with_fix(
            Self::NAME,
            span,
            expected_message(&normalized, replacement),
            Fix::single(span, fix_value),
        );
    }
}

/// Appends any block comments (`/* ... */`) found in `source[start..end]` to `out`.
fn append_comments_between(out: &mut String, source: &str, start: u32, end: u32) {
    let bytes = source.as_bytes();
    let mut i = start as usize;
    let end = end as usize;

    while i + 1 < end {
        if bytes[i] == b'/' && bytes[i + 1] == b'*' {
            let comment_start = i;
            i += 2;
            while i + 1 < end && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(end);
            out.push_str(&source[comment_start..i]);
        } else {
            i += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{Tester, reject};
    use serde_json::json;

    #[test]
    fn short() {
        let pass = vec![
            "a { display: block; }",
            "a { display: run-in flow-root; }",
            "a { display: flow-root list-item; }",
            "a { display: ; }",
            "a { display: /* block */; }",
            "a { display: block var(--foo, flow); }",
            "a { display: none; }",
            "a { display: inline-block; }",
            "a { display: list-item; }",
        ];
        let fail = vec![
            reject(
                "a { display: block flow; }",
                "a { display: block; }",
                expected_message("block flow", "block"),
                (1, 14, 1, 24),
            )
            .with_edit_info(0, (18, 23, "")),
            reject(
                "a { display: inline flow-root; }",
                "a { display: inline-block; }",
                expected_message("inline flow-root", "inline-block"),
                (1, 14, 1, 30),
            )
            .with_edit_info(0, (19, 29, "-block")),
            reject(
                "a { display: block list-item; }",
                "a { display: list-item; }",
                expected_message("block list-item", "list-item"),
                (1, 14, 1, 29),
            )
            .with_edit_info(0, (13, 19, "")),
            reject(
                "a { display: flow list-item; }",
                "a { display: list-item; }",
                expected_message("flow list-item", "list-item"),
                (1, 14, 1, 28),
            )
            .with_edit_info(0, (13, 18, "")),
            reject(
                "a { display: /* foo */block/* bar */flow/* baz */; }",
                "a { display: /* foo */block/* bar *//* baz */; }",
                expected_message("block flow", "block"),
                (1, 23, 1, 41),
            )
            .with_edit_info(0, (36, 40, "")),
        ];

        Tester::new("display-notation", json!(["short"]), &pass, &fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn full() {
        let pass = vec![
            "a { display: block flow; }",
            "a { display: run-in flow-root; }",
            "a { display: block flow-root list-item; }",
            "a { display: none; }",
            "a { display: inline flow root; }",
            "a { display: block flow list-item; }",
        ];
        let fail = vec![
            reject(
                "a { display: block; }",
                "a { display: block flow; }",
                expected_message("block", "block flow"),
                (1, 14, 1, 19),
            )
            .with_edit_info(0, (17, 18, "k flow")),
            reject(
                "a { display: inline-block; }",
                "a { display: inline flow-root; }",
                expected_message("inline-block", "inline flow-root"),
                (1, 14, 1, 26),
            )
            .with_edit_info(0, (19, 25, " flow-root")),
            reject(
                "a { display: list-item; }",
                "a { display: block flow list-item; }",
                expected_message("list-item", "block flow list-item"),
                (1, 14, 1, 23),
            )
            .with_edit_info(0, (12, 13, " block flow ")),
            reject(
                "a { display: flow list-item; }",
                "a { display: block flow list-item; }",
                expected_message("flow list-item", "block flow list-item"),
                (1, 14, 1, 28),
            )
            .with_edit_info(0, (12, 13, " block ")),
            reject(
                "a { display: /* foo */block/* bar */; }",
                "a { display: /* foo */block flow/* bar */; }",
                expected_message("block", "block flow"),
                (1, 23, 1, 28),
            )
            .with_edit_info(0, (26, 27, "k flow")),
        ];

        Tester::new("display-notation", json!(["full"]), &pass, &fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn scss_syntax() {
        Tester::new(
            "display-notation",
            json!(["short"]),
            ["a { display: $block; }"],
            [],
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }

    #[test]
    fn extra_reordered_case_insensitive_and_all_mappings() {
        let short_pass = vec![
            "a { display: flex; }",
            "a { display: grid; }",
            "a { display: inline-list-item; }",
            "a { color: block; }",
        ];
        let short_fail = vec![
            // Reordered keywords (`flow block` -> normalized `block flow` -> `block`)
            reject(
                "a { display: flow block; }",
                "a { display: block; }",
                expected_message("block flow", "block"),
                (1, 14, 1, 24),
            ),
            // Reordered 3 keywords (`list-item flow inline` -> `inline flow list-item` -> `inline list-item`)
            reject(
                "a { display: list-item flow inline; }",
                "a { display: inline list-item; }",
                expected_message("inline flow list-item", "inline list-item"),
                (1, 14, 1, 35),
            ),
            // Case-insensitive property & keywords + `!important`
            reject(
                "a { DISPLAY: INLINE FLEX !important; }",
                "a { DISPLAY: inline-flex !important; }",
                expected_message("inline flex", "inline-flex"),
                (1, 14, 1, 25),
            ),
            // Multiple UTF-8 comments between 3 keywords
            reject(
                "a { display: block /* привет */ flow /* 🎨 */ list-item; }",
                "a { display: list-item/* привет *//* 🎨 */; }",
                expected_message("block flow list-item", "list-item"),
                (1, 14, 1, 55),
            ),
            // Remaining LONG_TO_SHORT mappings
            reject(
                "a { display: block flex; }",
                "a { display: flex; }",
                expected_message("block flex", "flex"),
                (1, 14, 1, 24),
            ),
            reject(
                "a { display: block grid; }",
                "a { display: grid; }",
                expected_message("block grid", "grid"),
                (1, 14, 1, 24),
            ),
            reject(
                "a { display: inline ruby; }",
                "a { display: ruby; }",
                expected_message("inline ruby", "ruby"),
                (1, 14, 1, 25),
            ),
            reject(
                "a { display: run-in flow; }",
                "a { display: run-in; }",
                expected_message("run-in flow", "run-in"),
                (1, 14, 1, 25),
            ),
        ];

        Tester::new(
            "display-notation",
            json!(["short"]),
            &short_pass,
            &short_fail,
        )
        .with_fix(true)
        .test();

        let full_fail = vec![
            reject(
                "a { display: inline-flex; }",
                "a { display: inline flex; }",
                expected_message("inline-flex", "inline flex"),
                (1, 14, 1, 25),
            ),
            reject(
                "a { display: inline-grid; }",
                "a { display: inline grid; }",
                expected_message("inline-grid", "inline grid"),
                (1, 14, 1, 25),
            ),
            reject(
                "a { display: inline-table; }",
                "a { display: inline table; }",
                expected_message("inline-table", "inline table"),
                (1, 14, 1, 26),
            ),
            reject(
                "a { display: list-item inline; }",
                "a { display: inline flow list-item; }",
                expected_message("inline list-item", "inline flow list-item"),
                (1, 14, 1, 30),
            ),
        ];

        Tester::new("display-notation", json!(["full"]), [], &full_fail)
            .with_fix(true)
            .test();

        // Preprocessor interpolations should be ignored
        Tester::new(
            "display-notation",
            json!(["full"]),
            [
                "a { display: #{$display}; }",
                "a { display: block #{$flow}; }",
            ],
            [],
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }
}
