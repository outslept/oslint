//! Disallows missing generic family keywords in `font-family` and `font` declarations
//! (`font-family-no-missing-generic-family-keyword`).
//!

//! # Checked Constructs
//!
//! 1. **`font-family` and `font` shorthand declarations**: Extracts font family nodes (following
//!    Stylelint's `findFontFamily` algorithm) and checks that at least one unquoted generic family
//!    keyword (such as `serif`, `sans-serif`, `monospace`, `system-ui`, `math`, `emoji`,
//!    `fangsong`, or a CSS-wide keyword) is present.
//! 2. **Quoted generic names**: Quoted strings such as `"sans-serif"` or `"serif"` do not count as
//!    generic family keywords.
//! 3. **Exemptions**:
//!    - Declarations directly inside `@font-face` or `@font-palette-values` at-rules.
//!    - `font` shorthand declarations whose value is a CSS system font keyword (`caption`, `icon`,
//!      `menu`, `message-box`, `small-caption`, `status-bar`).
//!    - Declarations whose last comma-separated item is a variable (`var(...)`, `$sass`,
//!      `namespace.$sass`, `@less`) or non-standard syntax.

use oxc_css_parser::{Span, ast::Declaration};

use crate::{
    context::{AstParent, LintContext},
    rules::Rule,
    utils::{
        OptionMatcher, ValueToken, ValueTokenKind, decl_value_span, ident_name,
        is_standard_syntax_value, options_matches, parse_option_matchers, tokenize_value,
    },
};

/// Diagnostic message reported when a `font-family` or `font` declaration lacks a generic family keyword.
pub const REJECTED_MSG: &str = "Missing generic font family";

crate::define_stx_lint! {
    /// Requires a generic fallback in `font-family` lists and `font` shorthands.
    ///
    /// Set the primary option to `true`. `ignoreFontFamilies` accepts a literal
    /// name, a `/regex/`, or an array of either, matched against the extracted
    /// family names with their quotes removed. Quoted names do not count as
    /// generic keywords. Declarations in `@font-face` and `@font-palette-values`
    /// are exempt.
    ///
    /// ```css
    /// a { font-family: Arial; } /* reported */
    /// a { font-family: Arial, sans-serif; } /* passes */
    /// ```
    "font-family-no-missing-generic-family-keyword", suspicious,
    recommended = true,
    short_description = "Disallow missing generic family keyword within font family names";
    #[derive(Default)]
    pub struct FontFamilyNoMissingGenericFamilyKeyword {
        ignore_font_families: Vec<OptionMatcher>,
    }
}

impl FontFamilyNoMissingGenericFamilyKeyword {
    /// Constructs the rule configuration from secondary options.
    #[must_use]
    pub fn from_config(secondary: Option<&serde_json::Map<String, serde_json::Value>>) -> Self {
        Self {
            ignore_font_families: parse_option_matchers(secondary, "ignoreFontFamilies"),
        }
    }

    /// Alias for [`Self::from_config`] for consistency across rule constructors.
    #[must_use]
    pub fn from_secondary(secondary: Option<&serde_json::Map<String, serde_json::Value>>) -> Self {
        Self::from_config(secondary)
    }
}

/// Standard CSS generic font family keywords and CSS-wide keywords (`fontFamilyKeywords`).
const GENERIC_FAMILIES: &[&str] = &[
    "inherit",
    "initial",
    "revert",
    "revert-layer",
    "unset",
    "serif",
    "sans-serif",
    "cursive",
    "fantasy",
    "monospace",
    "system-ui",
    "ui-serif",
    "ui-sans-serif",
    "ui-monospace",
    "ui-rounded",
    "math",
    "emoji",
    "fangsong",
];

/// CSS `font` shorthand system font keywords (`systemFontKeywords`).
const SYSTEM_FONT_KEYWORDS: &[&str] = &[
    "inherit",
    "initial",
    "revert",
    "revert-layer",
    "unset",
    "caption",
    "icon",
    "menu",
    "message-box",
    "small-caption",
    "status-bar",
];

/// Non-family keywords that can precede the family list in a `font` shorthand (`fontShorthandKeywords`).
const FONT_SHORTHAND_KEYWORDS: &[&str] = &[
    "inherit",
    "initial",
    "revert",
    "revert-layer",
    "unset",
    "normal",
    "italic",
    "oblique",
    "small-caps",
    "bold",
    "bolder",
    "lighter",
    "100",
    "200",
    "300",
    "400",
    "500",
    "600",
    "700",
    "800",
    "900",
    "ultra-condensed",
    "extra-condensed",
    "condensed",
    "semi-condensed",
    "semi-expanded",
    "expanded",
    "extra-expanded",
    "ultra-expanded",
    "xx-small",
    "x-small",
    "small",
    "medium",
    "large",
    "x-large",
    "xx-large",
    "xxx-large",
    "-webkit-xxx-large",
    "larger",
    "smaller",
    "math",
    "caption",
    "icon",
    "menu",
    "message-box",
    "small-caption",
    "status-bar",
];

/// Keywords valid as `font-size` in a `font` shorthand (`fontSizeKeywords`).
const FONT_SIZE_KEYWORDS: &[&str] = &[
    "inherit",
    "initial",
    "revert",
    "revert-layer",
    "unset",
    "xx-small",
    "x-small",
    "small",
    "medium",
    "large",
    "x-large",
    "xx-large",
    "xxx-large",
    "-webkit-xxx-large",
    "larger",
    "smaller",
    "math",
];

/// A parsed font family item extracted from a `font-family` or `font` declaration.
#[derive(Debug)]
struct FontFamilyNode {
    /// Unquoted family value (used for keyword and `ignoreFontFamilies` matching).
    value: String,
    /// Whether this node was originally a quoted string literal.
    is_quoted: bool,
    /// Source span of the full family node (including surrounding quotes if quoted).
    span: Span,
}

/// Returns `true` if `token` is a numeric value or dimension (e.g. `16px`, `1.5`, `300`, `16px/30px`).
#[must_use]
fn is_number_or_dimension(token: &str) -> bool {
    let bytes = token.as_bytes();
    if bytes.is_empty() {
        return false;
    }
    let mut i = 0;
    if bytes[i] == b'+' || bytes[i] == b'-' {
        i += 1;
        if i >= bytes.len() {
            return false;
        }
    }
    if bytes[i] == b'.' {
        i += 1;
        if i >= bytes.len() {
            return false;
        }
    }
    bytes[i].is_ascii_digit()
}

/// Returns `true` if the last comma-separated item in `raw_val` is a variable or non-standard syntax
/// (`isLastFontFamilyVariable` in Stylelint).
#[must_use]
fn is_last_font_family_variable(tokens: &[ValueToken<'_>]) -> bool {
    let mut last_group_start = 0usize;
    let mut depth = 0usize;
    for (idx, tok) in tokens.iter().enumerate() {
        match tok.kind {
            ValueTokenKind::Function => depth += 1,
            ValueTokenKind::CloseParen => depth = depth.saturating_sub(1),
            ValueTokenKind::Comma if depth == 0 => last_group_start = idx + 1,
            _ if tok.raw == "(" => depth += 1,
            _ => {}
        }
    }
    let last_group = &tokens[last_group_start..];
    if last_group.is_empty() {
        return false;
    }
    last_group.iter().any(|tok| {
        tok.kind == ValueTokenKind::Function
            || !is_standard_syntax_value(tok.raw)
            || tok.raw.contains('$')
            || tok.raw.starts_with('@')
            || tok.raw.starts_with("--")
    })
}

/// Extracts font family nodes from tokenized declaration value tokens, mirroring Stylelint's
/// `findFontFamily.mjs`.
fn extract_font_families(source: &str, tokens: &[ValueToken<'_>]) -> Vec<FontFamilyNode> {
    let mut groups: Vec<&[ValueToken<'_>]> = Vec::new();
    let mut start = 0usize;
    let mut depth = 0usize;
    for (idx, tok) in tokens.iter().enumerate() {
        match tok.kind {
            ValueTokenKind::Function => depth += 1,
            ValueTokenKind::CloseParen => depth = depth.saturating_sub(1),
            ValueTokenKind::Comma if depth == 0 => {
                groups.push(&tokens[start..idx]);
                start = idx + 1;
            }
            _ if tok.raw == "(" => depth += 1,
            _ => {}
        }
    }
    groups.push(&tokens[start..]);

    let mut families = Vec::new();

    for (group_idx, group) in groups.into_iter().enumerate() {
        if group.is_empty() {
            continue;
        }
        // Skip function/variable groups
        if group.iter().any(|t| {
            t.kind == ValueTokenKind::Function
                || t.raw == "("
                || !is_standard_syntax_value(t.raw)
                || t.raw.contains('$')
                || t.raw.starts_with('@')
                || t.raw.starts_with("--")
        }) {
            continue;
        }

        let slice_group = if group_idx == 0 {
            skip_shorthand_prefix_tokens(group)
        } else {
            group
        };

        if slice_group.is_empty() {
            continue;
        }

        if slice_group.len() == 1 && slice_group[0].kind == ValueTokenKind::String {
            let tok = &slice_group[0];
            if tok.raw.len() >= 2 {
                families.push(FontFamilyNode {
                    value: tok.raw[1..tok.raw.len() - 1].to_string(),
                    is_quoted: true,
                    span: tok.span,
                });
            }
            continue;
        }

        let first_span = slice_group[0].span;
        let last_span = slice_group[slice_group.len() - 1].span;
        let span = Span {
            start: first_span.start,
            end: last_span.end,
        };
        let raw_text = &source[span.start as usize..span.end as usize];
        let value = if raw_text.contains("/*") {
            let mut joined = String::new();
            for (idx, tok) in slice_group.iter().enumerate() {
                if idx > 0 && tok.span.start > slice_group[idx - 1].span.end {
                    joined.push(' ');
                }
                joined.push_str(tok.raw);
            }
            joined
        } else {
            raw_text.trim().to_string()
        };

        if !value.is_empty() {
            families.push(FontFamilyNode {
                value,
                is_quoted: false,
                span,
            });
        }
    }

    families
}

/// Skips leading `font` shorthand tokens (`font-style`, `font-variant`, `font-weight`,
/// `font-stretch`, `font-size`, and `/line-height`) in the first comma-separated group,
/// matching Stylelint's `findFontFamily.mjs`.
fn skip_shorthand_prefix_tokens<'a, 'b>(group: &'b [ValueToken<'a>]) -> &'b [ValueToken<'a>] {
    let mut idx = 0usize;
    while idx < group.len() {
        let tok = &group[idx];
        if tok.kind == ValueTokenKind::String {
            break;
        }

        let raw = tok.raw;
        let lower = raw.to_ascii_lowercase();

        // Check for `/line-height` attached or standalone
        if raw == "/" || raw.starts_with('/') {
            idx += if raw == "/" { 2 } else { 1 };
            continue;
        }
        if raw.ends_with('/') {
            idx += 2;
            continue;
        }
        if raw.contains('/') && is_number_or_dimension(raw) {
            idx += 1;
            continue;
        }

        // Check if followed by standalone `/` (e.g. `math / normal math`)
        let next_is_slash = group
            .get(idx + 1)
            .is_some_and(|next| next.raw == "/" || next.raw.starts_with('/'));

        let is_shorthand_kw = FONT_SHORTHAND_KEYWORDS.contains(&lower.as_str());
        let is_font_size =
            FONT_SIZE_KEYWORDS.contains(&lower.as_str()) || is_number_or_dimension(raw);

        if is_shorthand_kw {
            // If this is the sole remaining keyword (e.g. `font-family: math`, `font: inherit`,
            // or `font: math math` on the second `math`) and not followed by `/`, keep it as the family!
            if idx + 1 == group.len() && !next_is_slash {
                break;
            }
            if next_is_slash {
                let slash_tok = &group[idx + 1];
                idx += if slash_tok.raw == "/" { 3 } else { 2 };
                continue;
            }
            idx += 1;
            continue;
        }

        if is_font_size {
            if next_is_slash {
                let slash_tok = &group[idx + 1];
                idx += if slash_tok.raw == "/" { 3 } else { 2 };
            } else {
                idx += 1;
            }
            continue;
        }

        break;
    }

    if idx >= group.len() {
        &[]
    } else {
        &group[idx..]
    }
}

impl Rule for FontFamilyNoMissingGenericFamilyKeyword {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn check_declaration<'a>(&self, decl: &'a Declaration<'a>, ctx: &mut LintContext<'a>) {
        if let Some(AstParent::AtRule(at)) = ctx.ancestors.last()
            && (at.name.name.eq_ignore_ascii_case("font-face")
                || at.name.name.eq_ignore_ascii_case("font-palette-values"))
        {
            return;
        }

        let Some(prop) = ident_name(&decl.name) else {
            return;
        };
        let is_shorthand = prop.eq_ignore_ascii_case("font");
        if !is_shorthand && !prop.eq_ignore_ascii_case("font-family") {
            return;
        }

        let Some(val_span) = decl_value_span(ctx.source, decl) else {
            return;
        };
        let raw_val = ctx.slice(val_span).trim();
        if raw_val.is_empty() {
            return;
        }

        if is_shorthand
            && SYSTEM_FONT_KEYWORDS
                .iter()
                .any(|kw| kw.eq_ignore_ascii_case(raw_val))
        {
            return;
        }

        let tokens = tokenize_value(ctx.source, val_span);
        if tokens.is_empty() || is_last_font_family_variable(&tokens) {
            return;
        }

        let font_families = extract_font_families(ctx.source, &tokens);
        if font_families.is_empty() {
            return;
        }

        // Check if any extracted family is an unquoted generic family keyword
        if font_families.iter().any(|node| {
            !node.is_quoted
                && !node.value.contains(' ')
                && GENERIC_FAMILIES
                    .iter()
                    .any(|kw| kw.eq_ignore_ascii_case(&node.value))
        }) {
            return;
        }

        // Check if any extracted family matches `ignoreFontFamilies`
        if font_families
            .iter()
            .any(|node| options_matches(&self.ignore_font_families, &node.value))
        {
            return;
        }

        let last_family = &font_families[font_families.len() - 1];
        ctx.report(self.name(), last_family.span, REJECTED_MSG);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{Tester, reject};
    use serde_json::json;

    const RULE_NAME: &str = "font-family-no-missing-generic-family-keyword";

    #[test]
    fn default_config() {
        let pass = [
            "a { font-family: \"Lucida Grande\", \"Arial\", sans-serif; }",
            "a { font: 1em \"Lucida Grande\", 'Arial', sans-serif; }",
            "a { font: 1em \"Lucida Grande\", 'Arial', \"sans-serif\", sans-serif; }",
            "a { font-family: Times, serif; }",
            "b { font-family: inherit; }",
            "b { font-family: initial; }",
            "b { font-family: unset; }",
            "b { font-family: serif; }",
            "b { font-family: sans-serif; }",
            "b { font-family: Courier, monospace; }",
            "b { font: 1em/1.5 \"Whatever Fanciness\", cursive; }",
            "a { font-family: Helvetica Neue, sans-serif, Apple Color Emoji; }",
            "@font-face { font-family: Gentium; }",
            "@FONT-FACE { font-family: Gentium; }",
            "@font-palette-values --foo { font-family: bar; }",
            "@FONT-PALETTE-VALUES --foo { font-family: bar; }",
            "a { font: inherit; }",
            "a { font: caption; }",
            "a { font: icon; }",
            "a { font: menu; }",
            "a { font: message-box; }",
            "a { font: small-caption; }",
            "a { font: status-bar; }",
            "a { font: @font-family; }",
            "a { font: \"font\", @font-family; }",
            "a { font: $font-family; }",
            "a { font: \"font\", $font-family; }",
            "a { font: namespace.$font-family; }",
            "a { font: \"font\", namespace.$font-family; }",
            "a { font-family: var(--font); }",
            "a { font-family: \"font\", var(--font); }",
            "a { font-family: revert }",
            "a { font-family: revert-layer }",
            "a { font-family: \"Apple Color Emoji\", emoji; }",
            "a { font-family: \"Latin Modern Math\", math; }",
            "a { font-family: \"Noto Serif\", fangsong; }",
            "a { font-family: emoji; }",
            "a { font-family: math; }",
            "a { font-family: fangsong; }",
            "a { font: normal 1em oblique emoji; }",
            "a { font: 16px medium math; }",
            "a { font: italic small-caps bold 12px fangsong; }",
            "a { font: math math; }",
            "a { font: math / normal math; }",
            "a { font: math math, math; }",
        ];
        let fail = [
            reject(
                "a { font-family: Arial; }",
                None,
                REJECTED_MSG,
                (1, 18, 1, 23),
            ),
            reject(
                "a { font-family: 'Arial', \"Lucida Grande\", Arial; }",
                None,
                REJECTED_MSG,
                (1, 44, 1, 49),
            ),
            reject(
                "a { fOnT-fAmIlY: '  Lucida Grande '; }",
                None,
                REJECTED_MSG,
                (1, 18, 1, 36),
            ),
            reject(
                "a { font-family: Times; }",
                None,
                REJECTED_MSG,
                (1, 18, 1, 23),
            ),
            reject(
                "a { FONT: italic 300 16px/30px Arial, \" Arial\"; }",
                None,
                REJECTED_MSG,
                (1, 39, 1, 47),
            ),
            reject(
                "a { font: normal 14px/32px -apple-system, BlinkMacSystemFont; }",
                None,
                REJECTED_MSG,
                (1, 43, 1, 61),
            ),
            reject(
                "a { font: 1em Lucida Grande, Arial, \"sans-serif\" }",
                None,
                REJECTED_MSG,
                (1, 37, 1, 49),
            ),
            reject(
                "a { font: 1em \"ruby\"; }",
                None,
                REJECTED_MSG,
                (1, 15, 1, 21),
            ),
            reject(
                "a { font-family: \"Apple Color Emoji\"; }",
                None,
                REJECTED_MSG,
                (1, 18, 1, 37),
            ),
            reject(
                "a { font-family: \"Cambria Math\"; }",
                None,
                REJECTED_MSG,
                (1, 18, 1, 32),
            ),
            reject(
                "a { font-family: \"Noto Serif\"; }",
                None,
                REJECTED_MSG,
                (1, 18, 1, 30),
            ),
            reject(
                "a { font: italic 16px \"SomeFont\"; }",
                None,
                REJECTED_MSG,
                (1, 23, 1, 33),
            ),
        ];

        Tester::new(RULE_NAME, json!([true]), pass, fail).test();
    }

    #[test]
    fn ignores_configured_font_families() {
        let pass = [
            "a { font-family: custom-font; }",
            "a { font: 1em Lucida Grande, Arial, custom-font }",
            "a { font: foo-font }",
            "a { font: baz7 }",
        ];
        let fail = [
            reject(
                "a { font-family: Arial; }",
                None,
                REJECTED_MSG,
                (1, 18, 1, 23),
            ),
            reject(
                "a { font: 1em Lucida Grande, Arial, \"sans-serif\" }",
                None,
                REJECTED_MSG,
                (1, 37, 1, 49),
            ),
            reject("a { font: bar-font }", None, REJECTED_MSG, (1, 11, 1, 19)),
            reject("a { font: baz-7 }", None, REJECTED_MSG, (1, 11, 1, 16)),
        ];

        Tester::new(
            RULE_NAME,
            json!([true, { "ignoreFontFamilies": ["custom-font", "/foo/", "/baz[0-9]/"] }]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn extra_edge_cases() {
        let pass = [
            // `ignoreFontFamilies` matched on an earlier family in the list
            "a { font-family: custom-font, Arial; }",
            // UI generic families
            "a { font-family: Inter, ui-sans-serif; }",
            "a { font-family: Georgia, ui-serif; }",
            "a { font-family: Fira Code, ui-monospace; }",
            "a { font-family: Nunito, ui-rounded; }",
            "a { font-family: system-ui; }",
            // Case-insensitive system font keyword on `font`
            "a { font: CAPTION; }",
        ];
        let fail = [
            // `math` used as `font-size` in `font` shorthand followed by non-generic family
            reject(
                "a { font: math \"Arial\"; }",
                None,
                REJECTED_MSG,
                (1, 16, 1, 23),
            ),
            // Variable in first position, non-generic family in last position
            reject(
                "a { font-family: var(--foo), Arial; }",
                None,
                REJECTED_MSG,
                (1, 30, 1, 35),
            ),
            // Comma inside quoted string and `!IMPORTANT`
            reject(
                "a { font-family: \"Foo, sans-serif\" !IMPORTANT; }",
                None,
                REJECTED_MSG,
                (1, 18, 1, 35),
            ),
            // Comment before last family
            reject(
                "a { font-family: Times, /* comment */ Arial; }",
                None,
                REJECTED_MSG,
                (1, 39, 1, 44),
            ),
            // Nested rule inside `@media` (parent is style rule, not `@font-face`)
            reject(
                "@media (min-width: 0) { a { font-family: Arial; } }",
                None,
                REJECTED_MSG,
                (1, 42, 1, 47),
            ),
        ];

        Tester::new(
            RULE_NAME,
            json!([true, { "ignoreFontFamilies": ["custom-font"] }]),
            pass,
            fail,
        )
        .test();
    }
}
