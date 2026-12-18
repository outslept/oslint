//! Disallows duplicate font family names (`font-family-no-duplicate-names`).
//!
//! # Checked Constructs
//!
//! 1. **`font-family` and `font` shorthand declarations**: Inspects comma-separated font family
//!    names in `font-family` and after the `font-size` (and optional `/line-height`) component of
//!    the `font` shorthand.
//! 2. **Generic keywords vs. family names**:
//!    - Unquoted generic font family keywords (such as `serif`, `sans-serif`, `monospace`,
//!      `system-ui`, and CSS-wide keywords) are compared case-insensitively in a dedicated keyword
//!      set, so `"sans-serif", sans-serif` is allowed while `sans-serif, sans-serif` is flagged.
//!    - All other family names (quoted or unquoted) are normalized by trimming surrounding quotes
//!      and inner whitespace and compared case-sensitively in a separate set, so `'Arial', "Arial"`
//!      and `Arial, " Arial"` are flagged as duplicates.
//! 3. **Variables and functions**: Ignores segments containing functions (such as `var(...)`),
//!    preprocessor variables (`$sass`, `@less`), or non-standard syntax.
use std::collections::HashSet;

use oxc_css_parser::{Span, ast::Declaration};

use crate::{
    context::LintContext,
    utils::{
        OptionMatcher, ValueToken, ValueTokenKind, font_family_tokens_from_declaration,
        is_generic_font_family_keyword, is_standard_syntax_value, join_value_token_group,
        parse_option_matchers, split_value_tokens_by_comma,
    },
};

/// Formats the diagnostic message when a duplicate font-family name is found.
#[must_use]
pub fn rejected_message(name: &str) -> String {
    format!("Duplicate font-family name \"{name}\"")
}

crate::define_oxstyle_rule! {
    /// Reports repeated family names in a `font-family` or `font` declaration.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/font-family-no-duplicate-names>
    ///
    /// ### What it does
    ///
    /// Set the primary option to `true`. `ignoreFontFamilyNames` accepts a
    /// literal name, a `/regex/`, or an array of either. Unquoted generic
    /// keywords compare case-insensitively and separately from quoted names;
    /// other family names compare case-sensitively, ignoring surrounding quotes.
    ///
    /// ```css
    /// a { font-family: Arial, "Arial", serif; } /* reports the second Arial */
    /// ```
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to avoid font family names that can never be chosen. Browsers try families
    /// in order, so a repeat can't match when the first didn't.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// a { font-family: 'Times', Times, serif; }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// a { font-family: Times, serif; }
    /// ```
    "font-family-no-duplicate-names", suspicious,
    recommended = true,
    short_description = "Disallow duplicate font family names";
    #[derive(Default, Debug, Clone)]
    pub struct FontFamilyNoDuplicateNames {
        /// Patterns for font-family names to ignore.
        pub ignore_font_family_names: Vec<OptionMatcher>,
    }
}

impl FontFamilyNoDuplicateNames {
    /// Constructs the rule configuration from secondary options.
    #[must_use]
    pub fn from_secondary(secondary: Option<&serde_json::Map<String, serde_json::Value>>) -> Self {
        Self {
            ignore_font_family_names: parse_option_matchers(secondary, "ignoreFontFamilyNames"),
        }
    }

    /// Checks a single comma-separated font-family token group and updates `keywords` / `family_names`.
    fn check_family_group(
        &self,
        group: &[ValueToken<'_>],
        keywords: &mut HashSet<String>,
        family_names: &mut HashSet<String>,
        ctx: &mut LintContext<'_>,
    ) {
        if group.is_empty() {
            return;
        }
        if group.iter().any(|t| {
            t.kind == ValueTokenKind::Function
                || t.raw == "("
                || !is_standard_syntax_value(t.raw)
                || t.raw.starts_with('$')
                || t.raw.starts_with('@')
                || t.raw.starts_with("--")
        }) {
            return;
        }
        let is_quoted = group.len() == 1 && group[0].kind == ValueTokenKind::String;
        let family = if is_quoted {
            let raw = group[0].raw;
            if raw.len() < 2 {
                return;
            }
            raw[1..raw.len() - 1].trim().to_string()
        } else {
            join_value_token_group(group)
        };
        if family.is_empty() {
            return;
        }
        if self
            .ignore_font_family_names
            .iter()
            .any(|m| m.is_match(&family))
        {
            return;
        }
        let start = group[0].span.start;
        let raw_len = if is_quoted {
            family.len() + 2
        } else {
            family.len()
        };
        let span = Span {
            start,
            end: start + raw_len as u32,
        };
        if !is_quoted && is_generic_font_family_keyword(&family) {
            if !keywords.insert(family.to_ascii_lowercase()) {
                ctx.report(Self::NAME, span, rejected_message(&family));
            }
            return;
        }
        if !family_names.insert(family.clone()) {
            ctx.report(Self::NAME, span, rejected_message(&family));
        }
    }
}

impl crate::rules::CssRule for FontFamilyNoDuplicateNames {
    fn from_configuration(
        _primary: Option<&serde_json::Value>,
        secondary: Option<&serde_json::Value>,
    ) -> Option<Self> {
        let secondary_map = secondary.and_then(serde_json::Value::as_object);
        Some(FontFamilyNoDuplicateNames::from_secondary(secondary_map))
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

crate::impl_rule_runner!(FontFamilyNoDuplicateNames, run = [Declaration]);

impl FontFamilyNoDuplicateNames {
    fn check_declaration<'a>(&self, decl: &'a Declaration<'a>, ctx: &mut LintContext<'a>) {
        let Some(tokens) = font_family_tokens_from_declaration(ctx.source, decl) else {
            return;
        };
        let mut keywords: HashSet<String> = HashSet::new();
        let mut family_names: HashSet<String> = HashSet::new();
        for group in split_value_tokens_by_comma(&tokens) {
            self.check_family_group(group, &mut keywords, &mut family_names, ctx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{Tester, reject};
    use serde_json::json;

    const RULE_NAME: &str = "font-family-no-duplicate-names";

    #[test]
    fn default_config() {
        let pass = [
            "a { font-family: \"Lucida Grande\", \"Arial\", sans-serif; }",
            "a { font: 1em \"Lucida Grande\", 'Arial', sans-serif; }",
            "a { font: 1em \"Lucida Grande\", 'Arial', \"sans-serif\", sans-serif; }",
            "a { font-family: Times, serif; }",
            "b { font: normal 14px/32px -apple-system, BlinkMacSystemFont, sans-serif; }",
        ];
        let fail = [
            reject(
                "a { font-family: \"Lucida Grande\", 'Arial', sans-serif, sans-serif; }",
                None,
                rejected_message("sans-serif"),
                (1, 56, 1, 66),
            ),
            reject(
                "a { font-family: 'Arial', \"Lucida Grande\", Arial, sans-serif; }",
                None,
                rejected_message("Arial"),
                (1, 44, 1, 49),
            ),
            reject(
                "a { fOnT-fAmIlY: '  Lucida Grande ', \"Lucida Grande\", sans-serif; }",
                None,
                rejected_message("Lucida Grande"),
                (1, 38, 1, 53),
            ),
            reject(
                "a { font-family: 'Times', Times, \"serif\", serif; }",
                None,
                rejected_message("Times"),
                (1, 27, 1, 32),
            ),
            reject(
                "a { FONT: italic 300 16px/30px Arial, \" Arial\", serif; }",
                None,
                rejected_message("Arial"),
                (1, 39, 1, 46),
            ),
            reject(
                "b { font: normal 14px/32px -apple-system, BlinkMacSystemFont, sans-serif, sans-serif; }",
                None,
                rejected_message("sans-serif"),
                (1, 75, 1, 85),
            ),
        ];
        Tester::new(RULE_NAME, json!([true]), pass, fail).test();
    }

    #[test]
    fn ignore_font_family_names_strings_and_regexes() {
        let pass = [
            "pre { font-family: monospace, monospace }",
            "pre { font: 1em monospace, monospace}",
            "pre { font-family: monospace, \"Roberto Mono\", monospace}",
            "pre { font-family: \"my-font\", \"my-font\", sans-serif}",
            "pre { font-family: \"your-font\", \"YOUR-font\", sans-serif}",
        ];
        let fail = [
            reject(
                "pre { font-family: \"Roberto Mono\", \"Roberto Mono\", monospace}",
                None,
                rejected_message("Roberto Mono"),
                (1, 36, 1, 50),
            ),
            reject(
                "pre { font-family: My-font, \"My-font\", sans-serif}",
                None,
                rejected_message("My-font"),
                (1, 29, 1, 38),
            ),
        ];
        Tester::new(
            RULE_NAME,
            json!([true, { "ignoreFontFamilyNames": ["monospace", "/my-/", "/^YOUR-/i"] }]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn ignore_font_family_names_regex() {
        let pass = ["pre { font-family: \"my-font\", \"my-font\", sans-serif}"];
        let fail = [reject(
            "pre { font-family: \"Roberto Mono\", \"Roberto Mono\", monospace}",
            None,
            rejected_message("Roberto Mono"),
            (1, 36, 1, 50),
        )];
        Tester::new(
            RULE_NAME,
            json!([true, { "ignoreFontFamilyNames": ["/my-/"] }]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn extra_comments_commas_important_and_case_sensitivity() {
        let pass = [
            // Custom family names are case-sensitive (`Arial` != `arial`)
            "a { font-family: Arial, arial, sans-serif; }",
            // Comma inside `var(...)` fallback is not a top-level family
            "a { font-family: var(--font, Arial), Arial, sans-serif; }",
            //Quoted generic vs unquoted generic
            "a { font-family: \"serif\", serif; }",
            // System font shorthand without font-size
            "a { font: caption; }",
            "a { font: inherit; }",
        ];
        let fail = [
            // Comment with comma before family name
            reject(
                "a { font-family: /* a, b */ Arial, Arial; }",
                None,
                rejected_message("Arial"),
                (1, 36, 1, 41),
            ),
            // Comma inside quoted family name
            reject(
                "a { font-family: \"Foo, Bar\", \"Foo, Bar\"; }",
                None,
                rejected_message("Foo, Bar"),
                (1, 30, 1, 40),
            ),
            // Comment inside multi-word unquoted family name matches quoted equivalent
            reject(
                "a { font-family: Comic /* comment */ Sans, \"Comic Sans\"; }",
                None,
                rejected_message("Comic Sans"),
                (1, 44, 1, 56),
            ),
            // Case-insensitive `!IMPORTANT`
            reject(
                "a { font-family: Arial, Arial !IMPORTANT; }",
                None,
                rejected_message("Arial"),
                (1, 25, 1, 30),
            ),
            // Case-insensitive generic keywords (`SANS-SERIF` and `sans-serif`)
            reject(
                "a { font-family: SANS-SERIF, sans-serif; }",
                None,
                rejected_message("sans-serif"),
                (1, 30, 1, 40),
            ),
            // Quoted generic keyword duplicated as quoted generic keyword
            reject(
                "a { font-family: \"serif\", 'serif'; }",
                None,
                rejected_message("serif"),
                (1, 27, 1, 34),
            ),
        ];
        Tester::new(RULE_NAME, json!([true]), pass, fail).test();

        // Single string `ignoreFontFamilyNames`
        Tester::new(
            RULE_NAME,
            json!([true, { "ignoreFontFamilyNames": "monospace" }]),
            ["pre { font-family: monospace, monospace; }"],
            [],
        )
        .test();

        // Preprocessor variables ignored
        Tester::new(
            RULE_NAME,
            json!([true]),
            ["a { font-family: $font, $font; }"],
            [],
        )
        .with_custom_syntax("postcss-scss")
        .test();

        Tester::new(
            RULE_NAME,
            json!([true]),
            ["a { font-family: @font, @font; }"],
            [],
        )
        .with_custom_syntax("postcss-less")
        .test();
    }
}
