//! Enforces a quoting convention for family names in `font-family` and `font` (`font-family-name-quotes`).
//!

//! # Checked Constructs
//!
//! 1. **`font-family` and `font` shorthand declarations**: Inspects comma-separated font family
//!    names in `font-family` and after the `font-size` (and optional `/line-height`) component of
//!    the `font` shorthand.
//! 2. **Generic and system font keywords**: CSS generic font family keywords (such as `serif`,
//!    `sans-serif`, `system-ui`, `math`), CSS-wide keywords (`inherit`, `initial`, `unset`,
//!    `revert`, `revert-layer`), vendor-prefixed system fonts (`-apple-system`, `-moz-button`,
//!    etc.), and `BlinkMacSystemFont` must never be quoted in any mode.
//! 3. **Variables and functions**: Ignores preprocessor variables (`$sass`, `@less`), custom
//!    properties (`--foo`), functions (`var(...)`), and non-standard interpolated values.
//! 4. **Conditional autofix**: Adds double quotes or removes surrounding quotes unless a family
//!    name is split by an interior block comment (`Comic /* foo */ Sans`), in which case the
//!    violation is reported without a fix.

use oxc_css_parser::{
    Span,
    ast::{Declaration, InterpolableIdent},
};

use crate::{
    context::LintContext,
    fix::Fix,
    rules::Rule,
    utils::{
        ValueToken, ValueTokenKind, declaration_value_span, font_size_end,
        is_standard_syntax_value, tokenize_value,
    },
};

/// Quoting mode for `font-family-name-quotes`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FontFamilyQuoteMode {
    /// Quote family names that contain whitespace, digits, or punctuation other than hyphens.
    AlwaysWhereRecommended,
    /// Quote every family name that is not a keyword or system font keyword.
    AlwaysUnlessKeyword,
    /// Quote family names only when required to form valid unquoted CSS identifiers.
    AlwaysWhereRequired,
}

/// Formats the diagnostic message when quotes are required around `family`.
#[must_use]
pub fn expected_message(family: &str) -> String {
    format!("Expected quotes around \"{family}\"")
}

/// Formats the diagnostic message when quotes must be removed around `family`.
#[must_use]
pub fn rejected_message(family: &str) -> String {
    format!("Expected no quotes around \"{family}\"")
}

crate::define_stx_lint! {
    /// Enforces a quoting convention for family names in `font-family` and `font`.
    ///
    /// Primary options:
    ///
    /// - `"always-unless-keyword"`: quote all family names other than keywords.
    /// - `"always-where-required"`: leave valid sequences of unquoted identifiers
    ///   unquoted, including multiword names such as `Times New Roman`.
    /// - `"always-where-recommended"`: also quote multiword names and names with
    ///   characters beyond ASCII letters and interior single hyphens.
    ///
    /// Keywords such as `serif` are unquoted in every mode. Auto-fix adds or
    /// removes quotes; violations in names split by comments are not fixed.
    ///
    /// ```css
    /// a { font-family: Times New Roman, serif; } /* quotes Times New Roman with "always-where-recommended" */
    /// ```
    "font-family-name-quotes", style,
    fix = conditional,
    short_description = "Specify whether or not quotation marks should be used around font family names";
    pub struct FontFamilyNameQuotes {
        /// Active quoting policy.
        pub mode: FontFamilyQuoteMode,
    }
}

impl Default for FontFamilyNameQuotes {
    fn default() -> Self {
        Self {
            mode: FontFamilyQuoteMode::AlwaysWhereRecommended,
        }
    }
}

/// Standard CSS generic font family keywords and CSS-wide keywords.
const FONT_FAMILY_KEYWORDS: &[&str] = &[
    "serif",
    "sans-serif",
    "monospace",
    "cursive",
    "fantasy",
    "system-ui",
    "ui-serif",
    "ui-sans-serif",
    "ui-monospace",
    "ui-rounded",
    "math",
    "emoji",
    "fangsong",
    "inherit",
    "initial",
    "unset",
    "revert",
    "revert-layer",
];

/// Returns `true` if `s` is a generic font-family keyword or system font keyword.
#[inline]
#[must_use]
fn is_keyword(s: &str) -> bool {
    FONT_FAMILY_KEYWORDS
        .iter()
        .any(|k| k.eq_ignore_ascii_case(s))
        || crate::utils::PREFIXED_SYSTEM_FONTS.contains(&s)
        || s == "BlinkMacSystemFont"
}

/// Mirrors Stylelint's `!quotesRecommended(family)` (`/^[a-z-]+$/i`).
#[inline]
#[must_use]
fn is_recommended_unquoted(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphabetic() || b == b'-')
}

/// Mirrors Stylelint's `!quotesRequired(family)`:
/// returns `true` when every whitespace-separated word is a valid unquoted CSS identifier
/// (`!/^(?:-?\d|--)/` and `/^[-\w\u{00A0}-\u{10FFFF}]+$/u`).
#[must_use]
fn is_valid_unquoted_ident_sequence(s: &str) -> bool {
    if s.is_empty() {
        return false;
    }
    for part in s.split_whitespace() {
        let bytes = part.as_bytes();
        if bytes.is_empty() || bytes[0].is_ascii_digit() {
            return false;
        }
        if bytes[0] == b'-'
            && bytes
                .get(1)
                .is_some_and(|&b| b.is_ascii_digit() || b == b'-')
        {
            return false;
        }
        if !part.chars().all(|c| {
            c.is_ascii_alphanumeric()
                || c == '-'
                || c == '_'
                || ('\u{00A0}'..='\u{10FFFF}').contains(&c)
        }) {
            return false;
        }
    }
    true
}

impl FontFamilyNameQuotes {
    /// Constructs the rule from its primary configuration string.
    #[must_use]
    pub fn from_primary(primary: &serde_json::Value) -> Option<Self> {
        let mode = match primary.as_str()? {
            "always-where-recommended" => FontFamilyQuoteMode::AlwaysWhereRecommended,
            "always-unless-keyword" => FontFamilyQuoteMode::AlwaysUnlessKeyword,
            "always-where-required" => FontFamilyQuoteMode::AlwaysWhereRequired,
            _ => return None,
        };
        Some(Self { mode })
    }

    /// Checks a single comma-separated font-family token group.
    fn check_family_group(&self, group: &[ValueToken<'_>], ctx: &mut LintContext<'_>) {
        if group.is_empty() {
            return;
        }
        if group.iter().any(|t| {
            t.kind == ValueTokenKind::Function
                || t.raw.starts_with('$')
                || t.raw.starts_with('@')
                || t.raw.starts_with("--")
        }) {
            return;
        }

        if group.len() == 1 && group[0].kind == ValueTokenKind::String {
            let tok = &group[0];
            if tok.raw.len() < 2 {
                return;
            }
            let inner = &tok.raw[1..tok.raw.len() - 1];
            if is_keyword(inner) {
                ctx.report_with_fix(
                    self.name(),
                    tok.span,
                    rejected_message(inner),
                    Fix::single(tok.span, inner.to_string()),
                );
                return;
            }
            let should_unquote = match self.mode {
                FontFamilyQuoteMode::AlwaysWhereRecommended => is_recommended_unquoted(inner),
                FontFamilyQuoteMode::AlwaysUnlessKeyword => false,
                FontFamilyQuoteMode::AlwaysWhereRequired => is_valid_unquoted_ident_sequence(inner),
            };
            if should_unquote {
                ctx.report_with_fix(
                    self.name(),
                    tok.span,
                    rejected_message(inner),
                    Fix::single(tok.span, inner.to_string()),
                );
            }
            return;
        }

        let first_span = group[0].span;
        let last_span = group[group.len() - 1].span;
        let full_span = Span {
            start: first_span.start,
            end: last_span.end,
        };
        let raw_family = ctx.slice(full_span).trim();

        if raw_family.contains("/*") {
            // Comments join words like spaces; such names are reported without a fix.
            let name = group
                .iter()
                .map(|t| match t.kind {
                    ValueTokenKind::String if t.raw.len() >= 2 => &t.raw[1..t.raw.len() - 1],
                    _ => t.raw,
                })
                .collect::<Vec<_>>()
                .join(" ");
            let message = if group[0].kind == ValueTokenKind::String {
                let unquote = is_keyword(&name)
                    || match self.mode {
                        FontFamilyQuoteMode::AlwaysWhereRecommended => {
                            is_recommended_unquoted(&name)
                        }
                        FontFamilyQuoteMode::AlwaysUnlessKeyword => false,
                        FontFamilyQuoteMode::AlwaysWhereRequired => {
                            is_valid_unquoted_ident_sequence(&name)
                        }
                    };
                unquote.then(|| rejected_message(&name))
            } else {
                let quote = !is_keyword(&name)
                    && match self.mode {
                        FontFamilyQuoteMode::AlwaysWhereRecommended => {
                            !is_recommended_unquoted(&name)
                        }
                        FontFamilyQuoteMode::AlwaysUnlessKeyword => true,
                        FontFamilyQuoteMode::AlwaysWhereRequired => {
                            !is_valid_unquoted_ident_sequence(&name)
                        }
                    };
                quote.then(|| expected_message(&name))
            };
            if let Some(message) = message {
                ctx.report(self.name(), first_span, message);
            }
            return;
        }

        if is_keyword(raw_family) {
            return;
        }

        let needs_quotes = match self.mode {
            FontFamilyQuoteMode::AlwaysWhereRecommended => !is_recommended_unquoted(raw_family),
            FontFamilyQuoteMode::AlwaysUnlessKeyword => true,
            FontFamilyQuoteMode::AlwaysWhereRequired => {
                !is_valid_unquoted_ident_sequence(raw_family)
            }
        };
        if needs_quotes {
            let expected = format!("\"{raw_family}\"");
            ctx.report_with_fix(
                self.name(),
                full_span,
                expected_message(raw_family),
                Fix::single(full_span, expected),
            );
        }
    }
}

impl Rule for FontFamilyNameQuotes {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn check_declaration<'a>(&self, decl: &'a Declaration<'a>, ctx: &mut LintContext<'a>) {
        let InterpolableIdent::Literal(ident) = &decl.name else {
            return;
        };
        let prop: &str = ident.name;
        let is_shorthand = prop.eq_ignore_ascii_case("font");
        if !is_shorthand && !prop.eq_ignore_ascii_case("font-family") {
            return;
        }

        let imp_start = decl.important.as_ref().map(|i| i.span.start);
        let Some(mut val_span) =
            declaration_value_span(ctx.source, ident.span.end, decl.span.end, imp_start)
        else {
            return;
        };
        if !is_standard_syntax_value(ctx.slice(val_span)) {
            return;
        }

        if is_shorthand {
            let Some(offset) = font_size_end(ctx.slice(val_span)) else {
                return;
            };
            let mut start = val_span.start as usize + offset;
            while ctx
                .source
                .as_bytes()
                .get(start)
                .is_some_and(u8::is_ascii_whitespace)
            {
                start += 1;
            }
            val_span.start = start as u32;
        }

        let tokens = tokenize_value(ctx.source, val_span);
        let mut current = Vec::new();
        let mut depth = 0usize;

        for tok in tokens {
            match tok.kind {
                ValueTokenKind::Function => {
                    depth += 1;
                    current.push(tok);
                }
                ValueTokenKind::CloseParen => {
                    depth = depth.saturating_sub(1);
                    current.push(tok);
                }
                ValueTokenKind::Comma if depth == 0 => {
                    self.check_family_group(&current, ctx);
                    current.clear();
                }
                _ => current.push(tok),
            }
        }
        self.check_family_group(&current, ctx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{Tester, reject, reject_message, reject_messages, reject_warnings};
    use serde_json::json;

    const SCSS_POSITIVE_TESTS: &[&str] = &[
        "a { font-family: $sassy-font-family; }",
        "$font-family: map-get($font-stacks, default); $default-font-family: pink",
        "a { font: #{customFunc($some-length)} \"Times\", \"Arial\"; }",
    ];

    const LESS_POSITIVE_TESTS: &[&str] = &[
        "a { font-family: @less-666; }",
        "@font-family: map-get(@font-stacks, default); @default-font-family: pink",
    ];

    #[test]
    fn always_unless_keyword() {
        let pass = [
            "a { font-family: $sassy-font-family; }",
            "a { font-family: var(--ff1); }",
            "a { font-family: \"Lucida Grande\", \"Arial\", sans-serif; }",
            "a { font: 1em \"Lucida Grande\", \"Arial\", sans-serif; }",
            "a { fOnT: 1em \"Lucida Grande\", \"Arial\", sans-serif; }",
            "a { font: italic small-caps bolder condensed 16px/3 \"Lucida Grande\", \"Arial\", sans-serif; }",
            "a { fOnT-fAmIlY: \"Lucida Grande\", \"Arial\", sans-serif; }",
            "a { FONT-FAMILY: \"Lucida Grande\", \"Arial\", sans-serif; }",
            "a { font-family: 'Hawaii 5-0', \"Arial\", cursive; }",
            "a { font-family: \"Times\", 'Arial', serif; }",
            "a { font-family: \"Times\", \"Arial\", fantasy; }",
            "a { font-family: 'Times', \"Arial\", cursive; }",
            "a { font-family: inherit; }",
            "a { font-family: 'Lucida Grande', \"Arial\", sans-serif; }",
            "a { font-family: \"Lucida Grande\", 'Arial', sans-serif; }",
            "a { font-family: system-ui, -apple-system, BlinkMacSystemFont, 'Segoe UI', 'Roboto', sans-serif; }",
            "a { fonts: \"Arial\", sans-serif; }",
            "a { font: italic 300 16px/30px \"Arial\", serif; }",
            "a { font: -webkit-xxx-large \"Arial\"; }",
            "a { font-family: \"\u{1100}\"; }",
            "a { font-family: \"ሀ\"; }",
        ];
        let fail = [
            reject(
                "a { font-family: \"Lucida Grande\", \"Arial\", \"sans-serif\"; }",
                None,
                rejected_message("sans-serif"),
                (1, 44, 1, 56),
            ),
            reject(
                "a { font: 1em \"Lucida Grande\", \"Arial\", \"sans-serif\"; }",
                None,
                rejected_message("sans-serif"),
                (1, 41, 1, 53),
            ),
            reject(
                "a { fOnT-fAmIlY: \"Lucida Grande\", \"Arial\", \"sans-serif\"; }",
                None,
                rejected_message("sans-serif"),
                (1, 44, 1, 56),
            ),
            reject(
                "a { font-family: Lucida Grande, \"Arial\", sans-serif; }",
                None,
                expected_message("Lucida Grande"),
                (1, 18, 1, 31),
            ),
            reject(
                "a { font-family: 'Lucida Grande', Arial, sans-serif; }",
                None,
                expected_message("Arial"),
                (1, 35, 1, 40),
            ),
            reject(
                "a { font-family: \"inherit\"; }",
                None,
                rejected_message("inherit"),
                (1, 18, 1, 27),
            ),
            reject(
                "a { font-family: 'system-ui', -apple-system, BlinkMacSystemFont, 'Segoe UI', 'Roboto', sans-serif; }",
                None,
                rejected_message("system-ui"),
                (1, 18, 1, 29),
            ),
            reject(
                "a { font-family: system-ui, '-apple-system', BlinkMacSystemFont, 'Segoe UI', 'Roboto', sans-serif; }",
                None,
                rejected_message("-apple-system"),
                (1, 29, 1, 44),
            ),
            reject(
                "a { font-family: system-ui, -apple-system, 'BlinkMacSystemFont', 'Segoe UI', 'Roboto', sans-serif; }",
                None,
                rejected_message("BlinkMacSystemFont"),
                (1, 44, 1, 64),
            ),
            reject(
                "a { font: italic 300 16px/30px Arial, serif; }",
                None,
                expected_message("Arial"),
                (1, 32, 1, 37),
            ),
            reject(
                "a { font: italic 1000 16px/30px Arial, serif; }",
                None,
                expected_message("Arial"),
                (1, 33, 1, 38),
            ),
            reject(
                "a { font: italic 892 16px/30px Arial, serif; }",
                None,
                expected_message("Arial"),
                (1, 32, 1, 37),
            ),
            reject(
                "a { font-family: \u{1100}; }",
                None,
                expected_message("\u{1100}"),
                (1, 18, 1, 19),
            ),
            reject(
                "a { font-family: ሀ; }",
                None,
                expected_message("ሀ"),
                (1, 18, 1, 19),
            ),
        ];

        Tester::new(
            "font-family-name-quotes",
            json!("always-unless-keyword"),
            &pass,
            &fail,
        )
        .test();

        Tester::new(
            "font-family-name-quotes",
            json!("always-unless-keyword"),
            SCSS_POSITIVE_TESTS,
            [],
        )
        .with_custom_syntax("postcss-scss")
        .test();

        Tester::new(
            "font-family-name-quotes",
            json!("always-unless-keyword"),
            LESS_POSITIVE_TESTS,
            [],
        )
        .with_custom_syntax("postcss-less")
        .test();
    }

    #[test]
    fn always_where_recommended() {
        let pass = [
            "a { font-family: $sassy-font-family; }",
            "a { font-family: var(--ff1); }",
            "a { font: 1em \"Lucida Grande\", Arial, sans-serif; }",
            "a { font-family: \"Lucida Grande\", Arial, sans-serif; }",
            "a { fOnT-fAmIlY: \"Lucida Grande\", Arial, sans-serif; }",
            "a { FONT-FAMILY: \"Lucida Grande\", Arial, sans-serif; }",
            "a { font-family: Times, \"Times New Roman\", serif; }",
            "a { font-family: \"Something6\"; }",
            "a { font-family: \"snake_case\"; }",
            "a { font-family: \"Red/Black\", Arial, sans-serif; }",
            "a { font-family: Arial, \"Ahem!\", sans-serif; }",
            "a { font-family: \"Hawaii 5-0\", Arial, sans-serif; }",
            "a { font-family: 'Red/Black', Arial, sans-serif; }",
            "a { font-family: Arial, 'Ahem!', sans-serif; }",
            "a { font-family: 'Hawaii 5-0', Arial, sans-serif; }",
            "a { font-family: Times, 'Times New Roman', serif; }",
            "a { font-family: 'Something6'; }",
            "a { font-family: 'snake_case'; }",
            "a { font-family: -apple-system, BlinkMacSystemFont, 'Segoe UI', Roboto, sans-serif; }",
        ];
        let fail = [
            reject(
                "a { font: 1em Lucida Grande, Arial, sans-serif; }",
                None,
                expected_message("Lucida Grande"),
                (1, 15, 1, 28),
            ),
            reject(
                "a { font-family: Lucida Grande, Arial, sans-serif; }",
                None,
                expected_message("Lucida Grande"),
                (1, 18, 1, 31),
            ),
            reject(
                "a { fOnT-fAmIlY: Lucida Grande, Arial, sans-serif; }",
                None,
                expected_message("Lucida Grande"),
                (1, 18, 1, 31),
            ),
            reject(
                "a { FONT-FAMILY: Lucida Grande, Arial, sans-serif; }",
                None,
                expected_message("Lucida Grande"),
                (1, 18, 1, 31),
            ),
            reject(
                "a { font-family: \"Lucida Grande\", Arial, \"sans-serif\"; }",
                None,
                rejected_message("sans-serif"),
                (1, 42, 1, 54),
            ),
            reject(
                "a { font-family: Red/Black, Arial, sans-serif; }",
                None,
                expected_message("Red/Black"),
                (1, 18, 1, 27),
            ),
            reject(
                "a { font-family: Arial, Ahem!, sans-serif; }",
                None,
                expected_message("Ahem!"),
                (1, 25, 1, 30),
            ),
            reject(
                "a { font-family: Hawaii 5-0, Arial, sans-serif; }",
                None,
                expected_message("Hawaii 5-0"),
                (1, 18, 1, 28),
            ),
            reject(
                "a { font-family: Times, Times New Roman, serif; }",
                None,
                expected_message("Times New Roman"),
                (1, 25, 1, 40),
            ),
            reject(
                "a { font-family: Something6; }",
                None,
                expected_message("Something6"),
                (1, 18, 1, 28),
            ),
            reject(
                "a { font-family: snake_case; }",
                None,
                expected_message("snake_case"),
                (1, 18, 1, 28),
            ),
            reject(
                "a { font-family: \"Arial\"; }",
                None,
                rejected_message("Arial"),
                (1, 18, 1, 25),
            ),
            reject(
                "a { font-family: '-apple-system', BlinkMacSystemFont, 'Segoe UI', Roboto, sans-serif; }",
                None,
                rejected_message("-apple-system"),
                (1, 18, 1, 33),
            ),
            reject(
                "a { font-family: -apple-system, 'BlinkMacSystemFont', 'Segoe UI', Roboto, sans-serif; }",
                None,
                rejected_message("BlinkMacSystemFont"),
                (1, 33, 1, 53),
            ),
        ];

        Tester::new(
            "font-family-name-quotes",
            json!("always-where-recommended"),
            &pass,
            &fail,
        )
        .test();

        Tester::new(
            "font-family-name-quotes",
            json!("always-where-recommended"),
            SCSS_POSITIVE_TESTS,
            [],
        )
        .with_custom_syntax("postcss-scss")
        .test();

        Tester::new(
            "font-family-name-quotes",
            json!("always-where-recommended"),
            LESS_POSITIVE_TESTS,
            [],
        )
        .with_custom_syntax("postcss-less")
        .test();
    }

    #[test]
    fn always_where_required() {
        let pass = [
            "a { font-family: $sassy-font-family; }",
            "a { font-family: var(--ff1); }",
            "a { font: 1em Lucida Grande, Arial, sans-serif; }",
            "a { font-family: Lucida Grande, Arial, sans-serif; }",
            "a { fOnT-fAmIlY: Lucida Grande, Arial, sans-serif; }",
            "a { FONT-FAMILY: Lucida Grande, Arial, sans-serif; }",
            "a { font-family: \"Red/Black\", Arial, sans-serif; }",
            "a { font-family: Arial, \"Ahem!\", sans-serif; }",
            "a { font-family: \"Hawaii 5-0\", Arial, sans-serif; }",
            "a { font-family: 'Red/Black', Arial, sans-serif; }",
            "a { font-family: Arial, 'Ahem!', sans-serif; }",
            "a { font-family: 'Hawaii 5-0', Arial, sans-serif; }",
            "a { font-family: -apple-system, BlinkMacSystemFont, Segoe UI, Roboto, sans-serif; }",
        ];
        let fail = [
            reject(
                "a { font: 1em \"Lucida Grande\", Arial, sans-serif; }",
                None,
                rejected_message("Lucida Grande"),
                (1, 15, 1, 30),
            ),
            reject(
                "a { font-family: \"Lucida Grande\", Arial, sans-serif; }",
                None,
                rejected_message("Lucida Grande"),
                (1, 18, 1, 33),
            ),
            reject(
                "a { fOnT-fAmIlY: \"Lucida Grande\", Arial, sans-serif; }",
                None,
                rejected_message("Lucida Grande"),
                (1, 18, 1, 33),
            ),
            reject(
                "a { FONT-FAMILY: \"Lucida Grande\", Arial, sans-serif; }",
                None,
                rejected_message("Lucida Grande"),
                (1, 18, 1, 33),
            ),
            reject(
                "a { font-family: Lucida Grande, Arial, \"sans-serif\"; }",
                None,
                rejected_message("sans-serif"),
                (1, 40, 1, 52),
            ),
            reject(
                "a { font-family: Red/Black, Arial, sans-serif; }",
                None,
                expected_message("Red/Black"),
                (1, 18, 1, 27),
            ),
            reject(
                "a { font-family: Arial, Ahem!, sans-serif; }",
                None,
                expected_message("Ahem!"),
                (1, 25, 1, 30),
            ),
            reject(
                "a { font-family: Hawaii 5-0, Arial, sans-serif; }",
                None,
                expected_message("Hawaii 5-0"),
                (1, 18, 1, 28),
            ),
            reject(
                "a { font-family: '-apple-system', BlinkMacSystemFont, Segoe UI, Roboto, sans-serif; }",
                None,
                rejected_message("-apple-system"),
                (1, 18, 1, 33),
            ),
            reject(
                "a { font-family: -apple-system, 'BlinkMacSystemFont', Segoe UI, Roboto, sans-serif; }",
                None,
                rejected_message("BlinkMacSystemFont"),
                (1, 33, 1, 53),
            ),
        ];

        Tester::new(
            "font-family-name-quotes",
            json!("always-where-required"),
            &pass,
            &fail,
        )
        .test();

        Tester::new(
            "font-family-name-quotes",
            json!("always-where-required"),
            SCSS_POSITIVE_TESTS,
            [],
        )
        .with_custom_syntax("postcss-scss")
        .test();

        Tester::new(
            "font-family-name-quotes",
            json!("always-where-required"),
            LESS_POSITIVE_TESTS,
            [],
        )
        .with_custom_syntax("postcss-less")
        .test();
    }

    #[test]
    fn always_unless_keyword_fix() {
        let fail = [
            reject_message(
                "a { font-family: \"Lucida Grande\", \"Arial\", \"sans-serif\"; }",
                "a { font-family: \"Lucida Grande\", \"Arial\", sans-serif; }",
                rejected_message("sans-serif"),
            )
            .with_edit_info(0, (43, 55, "sans-serif")),
            reject_message(
                "a { font: 1em \"Lucida Grande\", \"Arial\", \"sans-serif\"; }",
                "a { font: 1em \"Lucida Grande\", \"Arial\", sans-serif; }",
                rejected_message("sans-serif"),
            )
            .with_edit_info(0, (40, 52, "sans-serif")),
            reject_message(
                "a { fOnT-fAmIlY: \"Lucida Grande\", \"Arial\", \"sans-serif\"; }",
                "a { fOnT-fAmIlY: \"Lucida Grande\", \"Arial\", sans-serif; }",
                rejected_message("sans-serif"),
            )
            .with_edit_info(0, (43, 55, "sans-serif")),
            reject_message(
                "a { font-family: Lucida Grande, \"Arial\", sans-serif; }",
                "a { font-family: \"Lucida Grande\", \"Arial\", sans-serif; }",
                expected_message("Lucida Grande"),
            )
            .with_edit_info(0, (17, 30, "\"Lucida Grande\"")),
            reject_message(
                "a { font-family: Arial /* foo */, serif; }",
                "a { font-family: \"Arial\" /* foo */, serif; }",
                expected_message("Arial"),
            )
            .with_edit_info(0, (17, 22, "\"Arial\"")),
            reject_message(
                "a { font-family: Arial, /* foo */ serif; }",
                "a { font-family: \"Arial\", /* foo */ serif; }",
                expected_message("Arial"),
            )
            .with_edit_info(0, (17, 22, "\"Arial\"")),
            reject_message(
                "a { font-family: \"Arial\" /* foo */, \"serif\"; }",
                "a { font-family: \"Arial\" /* foo */, serif; }",
                rejected_message("serif"),
            )
            .with_edit_info(0, (36, 43, "serif")),
            reject_message(
                "a { font-family: Comic /* foo */ Sans, serif; }",
                None,
                expected_message("Comic Sans"),
            ),
            reject_message(
                "a { font-family: Comic/* foo */Sans, serif; }",
                None,
                expected_message("Comic Sans"),
            ),
            reject_message(
                "a { font-family: \"math\" /* foo */, serif; }",
                "a { font-family: math /* foo */, serif; }",
                rejected_message("math"),
            )
            .with_edit_info(0, (17, 23, "math")),
            reject_message(
                "a { font-family: 'Lucida Grande', Arial, sans-serif; }",
                "a { font-family: 'Lucida Grande', \"Arial\", sans-serif; }",
                expected_message("Arial"),
            )
            .with_edit_info(0, (34, 39, "\"Arial\"")),
            reject_message(
                "a { font-family: \"inherit\"; }",
                "a { font-family: inherit; }",
                rejected_message("inherit"),
            )
            .with_edit_info(0, (17, 26, "inherit")),
            reject_message(
                "a { font-family: 'system-ui', -apple-system, BlinkMacSystemFont, 'Segoe UI', 'Roboto', sans-serif; }",
                "a { font-family: system-ui, -apple-system, BlinkMacSystemFont, 'Segoe UI', 'Roboto', sans-serif; }",
                rejected_message("system-ui"),
            )
            .with_edit_info(0, (17, 28, "system-ui")),
            reject_message(
                "a { font-family: system-ui, '-apple-system', BlinkMacSystemFont, 'Segoe UI', 'Roboto', sans-serif; }",
                "a { font-family: system-ui, -apple-system, BlinkMacSystemFont, 'Segoe UI', 'Roboto', sans-serif; }",
                rejected_message("-apple-system"),
            )
            .with_edit_info(0, (28, 43, "-apple-system")),
            reject_message(
                "a { font-family: system-ui, -apple-system, 'BlinkMacSystemFont', 'Segoe UI', 'Roboto', sans-serif; }",
                "a { font-family: system-ui, -apple-system, BlinkMacSystemFont, 'Segoe UI', 'Roboto', sans-serif; }",
                rejected_message("BlinkMacSystemFont"),
            )
            .with_edit_info(0, (43, 63, "BlinkMacSystemFont")),
            reject_warnings(
                "a { font-family: '-webkit-control', '-moz-button'; }",
                "a { font-family: -webkit-control, -moz-button; }",
                vec![
                    (rejected_message("-webkit-control"), (1, 18, 1, 35)),
                    (rejected_message("-moz-button"), (1, 37, 1, 50)),
                ],
            )
            .with_edit_info(0, (17, 34, "-webkit-control")),
            reject_message(
                "a { font: italic 300 16px/30px Arial, serif; }",
                "a { font: italic 300 16px/30px \"Arial\", serif; }",
                expected_message("Arial"),
            )
            .with_edit_info(0, (31, 36, "\"Arial\"")),
            reject_message(
                "a { font: italic 1000 16px/30px Arial, serif; }",
                "a { font: italic 1000 16px/30px \"Arial\", serif; }",
                expected_message("Arial"),
            )
            .with_edit_info(0, (32, 37, "\"Arial\"")),
            reject_message(
                "a { font: italic 892 16px/30px Arial, serif; }",
                "a { font: italic 892 16px/30px \"Arial\", serif; }",
                expected_message("Arial"),
            )
            .with_edit_info(0, (31, 36, "\"Arial\"")),
            reject_message(
                "a { font-family: \u{1100}; }",
                "a { font-family: \"\u{1100}\"; }",
                expected_message("\u{1100}"),
            ),
            reject_message(
                "a { font-family: ሀ; }",
                "a { font-family: \"ሀ\"; }",
                expected_message("ሀ"),
            ),
            reject_messages(
                "a { font-family: -apple-system, Hawaii 5-0, 'BlinkMacSystemFont', Segoe UI, 'Roboto', 'sans-serif'; }",
                "a { font-family: -apple-system, \"Hawaii 5-0\", BlinkMacSystemFont, \"Segoe UI\", 'Roboto', sans-serif; }",
                vec![
                    expected_message("Hawaii 5-0"),
                    rejected_message("BlinkMacSystemFont"),
                    expected_message("Segoe UI"),
                    rejected_message("sans-serif"),
                ],
            )
            .with_edit_info(0, (32, 42, "\"Hawaii 5-0\"")),
        ];

        Tester::new(
            "font-family-name-quotes",
            json!("always-unless-keyword"),
            [],
            &fail,
        )
        .with_fix(true)
        .test();
    }

    #[test]
    fn always_where_recommended_fix() {
        let fail = [
            reject_message(
                "a { font: 1em Lucida Grande, Arial, sans-serif; }",
                "a { font: 1em \"Lucida Grande\", Arial, sans-serif; }",
                expected_message("Lucida Grande"),
            )
            .with_edit_info(0, (14, 27, "\"Lucida Grande\"")),
            reject_message(
                "a { font-family: Lucida Grande, Arial, sans-serif; }",
                "a { font-family: \"Lucida Grande\", Arial, sans-serif; }",
                expected_message("Lucida Grande"),
            )
            .with_edit_info(0, (17, 30, "\"Lucida Grande\"")),
            reject_message(
                "a { fOnT-fAmIlY: Lucida Grande, Arial, sans-serif; }",
                "a { fOnT-fAmIlY: \"Lucida Grande\", Arial, sans-serif; }",
                expected_message("Lucida Grande"),
            )
            .with_edit_info(0, (17, 30, "\"Lucida Grande\"")),
            reject_message(
                "a { FONT-FAMILY: Lucida Grande, Arial, sans-serif; }",
                "a { FONT-FAMILY: \"Lucida Grande\", Arial, sans-serif; }",
                expected_message("Lucida Grande"),
            )
            .with_edit_info(0, (17, 30, "\"Lucida Grande\"")),
            reject_message(
                "a { font-family: \"Lucida Grande\", Arial, \"sans-serif\"; }",
                "a { font-family: \"Lucida Grande\", Arial, sans-serif; }",
                rejected_message("sans-serif"),
            )
            .with_edit_info(0, (41, 53, "sans-serif")),
            reject_message(
                "a { font-family: Red/Black, Arial, sans-serif; }",
                "a { font-family: \"Red/Black\", Arial, sans-serif; }",
                expected_message("Red/Black"),
            )
            .with_edit_info(0, (17, 26, "\"Red/Black\"")),
            reject_message(
                "a { font-family: Arial, Ahem!, sans-serif; }",
                "a { font-family: Arial, \"Ahem!\", sans-serif; }",
                expected_message("Ahem!"),
            )
            .with_edit_info(0, (24, 29, "\"Ahem!\"")),
            reject_message(
                "a { font-family: Hawaii 5-0, Arial, sans-serif; }",
                "a { font-family: \"Hawaii 5-0\", Arial, sans-serif; }",
                expected_message("Hawaii 5-0"),
            )
            .with_edit_info(0, (17, 27, "\"Hawaii 5-0\"")),
            reject_message(
                "a { font-family: Times, Times New Roman, serif; }",
                "a { font-family: Times, \"Times New Roman\", serif; }",
                expected_message("Times New Roman"),
            )
            .with_edit_info(0, (24, 39, "\"Times New Roman\"")),
            reject_message(
                "a { font-family: Something6; }",
                "a { font-family: \"Something6\"; }",
                expected_message("Something6"),
            )
            .with_edit_info(0, (17, 27, "\"Something6\"")),
            reject_message(
                "a { font-family: snake_case; }",
                "a { font-family: \"snake_case\"; }",
                expected_message("snake_case"),
            )
            .with_edit_info(0, (17, 27, "\"snake_case\"")),
            reject_message(
                "a { font-family: \"Arial\"; }",
                "a { font-family: Arial; }",
                rejected_message("Arial"),
            )
            .with_edit_info(0, (17, 24, "Arial")),
            reject_message(
                "a { font-family: '-apple-system', BlinkMacSystemFont, 'Segoe UI', Roboto, sans-serif; }",
                "a { font-family: -apple-system, BlinkMacSystemFont, 'Segoe UI', Roboto, sans-serif; }",
                rejected_message("-apple-system"),
            )
            .with_edit_info(0, (17, 32, "-apple-system")),
            reject_message(
                "a { font-family: -apple-system, 'BlinkMacSystemFont', 'Segoe UI', Roboto, sans-serif; }",
                "a { font-family: -apple-system, BlinkMacSystemFont, 'Segoe UI', Roboto, sans-serif; }",
                rejected_message("BlinkMacSystemFont"),
            )
            .with_edit_info(0, (32, 52, "BlinkMacSystemFont")),
            reject_messages(
                "a { font-family: -apple-system, Hawaii 5-0, 'BlinkMacSystemFont', Segoe UI, 'Roboto', 'sans-serif'; }",
                "a { font-family: -apple-system, \"Hawaii 5-0\", BlinkMacSystemFont, \"Segoe UI\", Roboto, sans-serif; }",
                vec![
                    expected_message("Hawaii 5-0"),
                    rejected_message("BlinkMacSystemFont"),
                    expected_message("Segoe UI"),
                    rejected_message("Roboto"),
                    rejected_message("sans-serif"),
                ],
            )
            .with_edit_info(0, (32, 42, "\"Hawaii 5-0\"")),
        ];

        Tester::new(
            "font-family-name-quotes",
            json!("always-where-recommended"),
            [],
            &fail,
        )
        .with_fix(true)
        .test();
    }

    #[test]
    fn always_where_required_fix() {
        let fail = [
            reject_message(
                "a { font: 1em \"Lucida Grande\", Arial, sans-serif; }",
                "a { font: 1em Lucida Grande, Arial, sans-serif; }",
                rejected_message("Lucida Grande"),
            )
            .with_edit_info(0, (14, 29, "Lucida Grande")),
            reject_message(
                "a { font-family: \"Lucida Grande\", Arial, sans-serif; }",
                "a { font-family: Lucida Grande, Arial, sans-serif; }",
                rejected_message("Lucida Grande"),
            )
            .with_edit_info(0, (17, 32, "Lucida Grande")),
            reject_message(
                "a { fOnT-fAmIlY: \"Lucida Grande\", Arial, sans-serif; }",
                "a { fOnT-fAmIlY: Lucida Grande, Arial, sans-serif; }",
                rejected_message("Lucida Grande"),
            )
            .with_edit_info(0, (17, 32, "Lucida Grande")),
            reject_message(
                "a { FONT-FAMILY: \"Lucida Grande\", Arial, sans-serif; }",
                "a { FONT-FAMILY: Lucida Grande, Arial, sans-serif; }",
                rejected_message("Lucida Grande"),
            )
            .with_edit_info(0, (17, 32, "Lucida Grande")),
            reject_message(
                "a { font-family: Lucida Grande, Arial, \"sans-serif\"; }",
                "a { font-family: Lucida Grande, Arial, sans-serif; }",
                rejected_message("sans-serif"),
            )
            .with_edit_info(0, (39, 51, "sans-serif")),
            reject_message(
                "a { font-family: \"Comic\" /* foo */ Sans, serif; }",
                None,
                rejected_message("Comic Sans"),
            ),
            reject_message(
                "a { font-family: Red/Black, Arial, sans-serif; }",
                "a { font-family: \"Red/Black\", Arial, sans-serif; }",
                expected_message("Red/Black"),
            )
            .with_edit_info(0, (17, 26, "\"Red/Black\"")),
            reject_message(
                "a { font-family: Arial, Ahem!, sans-serif; }",
                "a { font-family: Arial, \"Ahem!\", sans-serif; }",
                expected_message("Ahem!"),
            )
            .with_edit_info(0, (24, 29, "\"Ahem!\"")),
            reject_message(
                "a { font-family: Hawaii 5-0, Arial, sans-serif; }",
                "a { font-family: \"Hawaii 5-0\", Arial, sans-serif; }",
                expected_message("Hawaii 5-0"),
            )
            .with_edit_info(0, (17, 27, "\"Hawaii 5-0\"")),
            reject_message(
                "a { font-family: '-apple-system', BlinkMacSystemFont, Segoe UI, Roboto, sans-serif; }",
                "a { font-family: -apple-system, BlinkMacSystemFont, Segoe UI, Roboto, sans-serif; }",
                rejected_message("-apple-system"),
            )
            .with_edit_info(0, (17, 32, "-apple-system")),
            reject_message(
                "a { font-family: -apple-system, 'BlinkMacSystemFont', Segoe UI, Roboto, sans-serif; }",
                "a { font-family: -apple-system, BlinkMacSystemFont, Segoe UI, Roboto, sans-serif; }",
                rejected_message("BlinkMacSystemFont"),
            )
            .with_edit_info(0, (32, 52, "BlinkMacSystemFont")),
            reject_messages(
                "a { font-family: -apple-system, Hawaii 5-0, 'BlinkMacSystemFont', Segoe UI, 'Roboto', 'sans-serif'; }",
                "a { font-family: -apple-system, \"Hawaii 5-0\", BlinkMacSystemFont, Segoe UI, Roboto, sans-serif; }",
                vec![
                    expected_message("Hawaii 5-0"),
                    rejected_message("BlinkMacSystemFont"),
                    rejected_message("Roboto"),
                    rejected_message("sans-serif"),
                ],
            )
            .with_edit_info(0, (32, 42, "\"Hawaii 5-0\"")),
        ];

        Tester::new(
            "font-family-name-quotes",
            json!("always-where-required"),
            [],
            &fail,
        )
        .with_fix(true)
        .test();
    }

    #[test]
    fn extra_unicode_and_identifier_edge_cases() {
        // Non-ASCII >= U+00A0 is valid unquoted in `always-where-required`
        let required_pass = [
            "a { font-family: \u{1100}; }",
            "a { font-family: ሀ; }",
            "a { font-family: --custom-font; }",
        ];
        let required_fail = [
            reject(
                "a { font-family: \"\u{1100}\"; }",
                "a { font-family: \u{1100}; }",
                rejected_message("\u{1100}"),
                (1, 18, 1, 21),
            ),
            reject(
                "a { font-family: \"--bad-ident\"; }",
                None,
                expected_message(""),
                (1, 1, 1, 1),
            ),
        ];
        Tester::new(
            "font-family-name-quotes",
            json!("always-where-required"),
            &required_pass,
            &required_fail[..1],
        )
        .with_fix(true)
        .test();

        // Quoted `--bad-ident` and `-5font` require quotes in `always-where-required`
        let required_keep_quotes = [
            "a { font-family: \"--bad-ident\"; }",
            "a { font-family: \"-5font\"; }",
            "a { font-family: \"5font\"; }",
        ];
        Tester::new(
            "font-family-name-quotes",
            json!("always-where-required"),
            &required_keep_quotes,
            [],
        )
        .test();

        // `!important` preservation and UI generic keywords
        let rec_pass = [
            "a { font-family: ui-serif, ui-sans-serif, ui-monospace, ui-rounded, emoji, fangsong !important; }",
        ];
        let rec_fail = [
            reject(
                "a { font-family: 'ui-monospace' !important; }",
                "a { font-family: ui-monospace !important; }",
                rejected_message("ui-monospace"),
                (1, 18, 1, 32),
            ),
            reject(
                "a { font-family: 'revert-layer' !important; }",
                "a { font-family: revert-layer !important; }",
                rejected_message("revert-layer"),
                (1, 18, 1, 32),
            ),
        ];
        Tester::new(
            "font-family-name-quotes",
            json!("always-where-recommended"),
            &rec_pass,
            &rec_fail,
        )
        .with_fix(true)
        .test();
    }
}
