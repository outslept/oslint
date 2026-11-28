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
    rules::Rule,
    utils::{
        OptionMatcher, ValueToken, ValueTokenKind, decl_value_span, font_size_end, ident_name,
        is_standard_syntax_value, parse_option_matchers, tokenize_value,
    },
};

/// Formats the diagnostic message when a duplicate font-family name is found.
#[must_use]
pub fn rejected_message(name: &str) -> String {
    format!("Duplicate font-family name \"{name}\"")
}

crate::define_stx_lint! {
    /// Reports repeated family names in a `font-family` or `font` declaration.
    ///
    /// Set the primary option to `true`. `ignoreFontFamilyNames` accepts a
    /// literal name, a `/regex/`, or an array of either. Unquoted generic
    /// keywords compare case-insensitively and separately from quoted names;
    /// other family names compare case-sensitively, ignoring surrounding quotes.
    ///
    /// ```css
    /// a { font-family: Arial, "Arial", serif; } /* reports the second Arial */
    /// ```
    "font-family-no-duplicate-names", suspicious,
    recommended = true,
    short_description = "Disallow duplicate font family names";
    #[derive(Default)]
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
            let mut joined = String::new();
            for (idx, tok) in group.iter().enumerate() {
                if idx > 0 && tok.span.start > group[idx - 1].span.end {
                    joined.push(' ');
                }
                joined.push_str(tok.raw);
            }
            joined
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

        let family_lower = family.to_ascii_lowercase();
        let is_keyword = !is_quoted && GENERIC_FAMILIES.contains(&family_lower.as_str());

        if is_keyword {
            if !keywords.insert(family_lower) {
                ctx.report(self.name(), span, rejected_message(&family));
            }
            return;
        }

        if !family_names.insert(family.clone()) {
            ctx.report(self.name(), span, rejected_message(&family));
        }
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

impl Rule for FontFamilyNoDuplicateNames {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn check_declaration<'a>(&self, decl: &'a Declaration<'a>, ctx: &mut LintContext<'a>) {
        let Some(prop) = ident_name(&decl.name) else {
            return;
        };
        let is_shorthand = prop.eq_ignore_ascii_case("font");
        if !is_shorthand && !prop.eq_ignore_ascii_case("font-family") {
            return;
        }

        let Some(mut val_span) = decl_value_span(ctx.source, decl) else {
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
        let mut keywords: HashSet<String> = HashSet::new();
        let mut family_names: HashSet<String> = HashSet::new();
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
                    self.check_family_group(&current, &mut keywords, &mut family_names, ctx);
                    current.clear();
                }
                _ => {
                    if tok.raw == "(" {
                        depth += 1;
                    }
                    current.push(tok);
                }
            }
        }
        self.check_family_group(&current, &mut keywords, &mut family_names, ctx);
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
