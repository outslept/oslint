//! Disallows deprecated media types in `@media` queries (`media-type-no-deprecated`).
//!
//! # Checked Constructs
//! 1. **Media Queries with Types (`isMediaQueryWithType`)**: Inspects each top-level
//!    comma-separated media query inside `@media` preludes that follows the standard
//!    `[ not | only ]? <media-type> [ and <media-condition-without-or> ]?` grammar.
//! 2. **Deprecated Media Types (`DEPRECATED_MEDIA_TYPES_NAMES`)**: Flags known
//!    deprecated media types (`aural`, `braille`, `embossed`, `handheld`,
//!    `projection`, `speech`, `tty`, `tv`) case-insensitively.
//! 3. **Non-Standard Syntax Exclusions (`isStandardSyntaxAtRule`)**: Ignores `@media`
//!    rules containing SCSS (`#{...}`) or Less (`@{...}`) interpolation, as well as
//!    media feature queries without a media type (e.g. `@media (speech) {}` or
//!    `@media not (speech) {}`).

use oxc_css_parser::ast::AtRule;

use crate::{
    context::LintContext,
    utils::{
        DEPRECATED_MEDIA_TYPES_NAMES, OptionMatcher, ValueToken, ValueTokenKind,
        at_rule_prelude_span, options_matches, parse_option_matchers, tokenize_value,
    },
};

crate::define_oxstyle_rule! {
    /// Disallow deprecated media types in `@media` queries.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/media-type-no-deprecated>
    ///
    /// ### What it does
    ///
    /// Enable with `true`. `ignoreMediaTypes` accepts a name or array of names
    /// and `/regex/` patterns. Deprecation is checked case-insensitively, but
    /// the ignore list matches the original spelling. This rule checks known
    /// deprecated types, including `speech`, not unknown media types.
    ///
    /// Example: `@media handheld {}` is reported; `@media screen {}` passes.
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to avoid `@media` blocks that never apply. Browsers accept deprecated
    /// media types as valid but
    /// [match nothing](https://drafts.csswg.org/mediaqueries-5/#media-types). They are `aural`,
    /// `braille`, `embossed`, `handheld`, `projection`, `speech`, `tty`, and `tv`.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// @media tty {}
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// @media screen {}
    /// ```
    "media-type-no-deprecated", restriction,
    short_description = "Disallow deprecated media types.";
    #[derive(Debug, Default, Clone)]
    pub struct MediaTypeNoDeprecated {
        /// Patterns for deprecated media types to ignore (`ignoreMediaTypes`).
        ignore: Vec<OptionMatcher>,
    }
}

impl MediaTypeNoDeprecated {
    /// Creates a new rule instance from secondary options.
    #[must_use]
    pub fn new(secondary: Option<&serde_json::Map<String, serde_json::Value>>) -> Self {
        Self {
            ignore: parse_option_matchers(secondary, "ignoreMediaTypes"),
        }
    }
}

/// Formats the diagnostic message for a deprecated media type.
#[must_use]
pub fn rejected_message(media_type: &str) -> String {
    format!("Deprecated media type \"{media_type}\"")
}

impl crate::rules::CssRule for MediaTypeNoDeprecated {
    fn from_configuration(
        _primary: Option<&serde_json::Value>,
        secondary: Option<&serde_json::Value>,
    ) -> Option<Self> {
        let secondary_map = secondary.and_then(serde_json::Value::as_object);
        Some(MediaTypeNoDeprecated::new(secondary_map))
    }
    fn run<'a>(
        &self,
        node: &crate::lint::semantic::AstNode<'a>,
        ctx: &mut crate::lint::context::LintContext<'a>,
    ) {
        let crate::lint::semantic::AstKind::AtRule(at_rule) = node.kind() else {
            return;
        };
        self.check_at_rule(at_rule, ctx);
    }
}

crate::impl_rule_runner!(MediaTypeNoDeprecated, run = [AtRule]);

impl MediaTypeNoDeprecated {
    fn check_at_rule<'a>(&self, at_rule: &'a AtRule<'a>, ctx: &mut LintContext<'a>) {
        if !at_rule
            .name
            .span
            .slice(ctx.source)
            .eq_ignore_ascii_case("media")
        {
            return;
        }

        let Some(prelude) = at_rule_prelude_span(ctx.source, at_rule) else {
            return;
        };

        let params = ctx.slice(prelude);
        if has_interpolation(params) {
            return;
        }

        let tokens = tokenize_value(ctx.source, prelude);
        if tokens.is_empty() {
            return;
        }

        let mut query_start = 0usize;
        let mut depth = 0usize;

        for (idx, token) in tokens.iter().enumerate() {
            match &token.kind {
                ValueTokenKind::Function => depth += 1,
                ValueTokenKind::Other if token.raw == "(" => depth += 1,
                ValueTokenKind::CloseParen => depth = depth.saturating_sub(1),
                ValueTokenKind::Comma if depth == 0 => {
                    self.check_media_query(&tokens[query_start..idx], ctx);
                    query_start = idx + 1;
                }
                _ => {}
            }
        }

        self.check_media_query(&tokens[query_start..], ctx);
    }
}

impl MediaTypeNoDeprecated {
    /// Checks a single comma-separated media query token slice for a deprecated media type.
    fn check_media_query<'a>(&self, query_tokens: &[ValueToken<'a>], ctx: &mut LintContext<'a>) {
        let Some(media_type_token) = extract_media_type(query_tokens) else {
            return;
        };

        let media_type = media_type_token.raw;
        if !DEPRECATED_MEDIA_TYPES_NAMES
            .iter()
            .any(|name| name.eq_ignore_ascii_case(media_type))
        {
            return;
        }

        if options_matches(&self.ignore, media_type) {
            return;
        }

        ctx.report(
            Self::NAME,
            media_type_token.span,
            rejected_message(media_type),
        );
    }
}

/// Returns `true` if `s` contains SCSS (`#{`) or Less (`@{`) interpolation.
#[inline]
fn has_interpolation(s: &str) -> bool {
    s.contains("#{") || s.contains("@{")
}

/// Extracts the `<media-type>` token from a media query if it matches the
/// `[ not | only ]? <media-type> [ and <media-condition-without-or> ]?` grammar.
fn extract_media_type<'a>(query_tokens: &'a [ValueToken<'a>]) -> Option<&'a ValueToken<'a>> {
    let first = query_tokens.first()?;
    if !matches!(first.kind, ValueTokenKind::Ident) {
        return None;
    }

    let (media_type_token, rest_start) =
        if first.raw.eq_ignore_ascii_case("not") || first.raw.eq_ignore_ascii_case("only") {
            let second = query_tokens.get(1)?;
            if !matches!(second.kind, ValueTokenKind::Ident) {
                return None;
            }
            (second, 2usize)
        } else {
            (first, 1usize)
        };

    if is_reserved_media_keyword(media_type_token.raw) {
        return None;
    }

    let rest = &query_tokens[rest_start..];
    if rest.is_empty() {
        return Some(media_type_token);
    }

    if !matches!(rest[0].kind, ValueTokenKind::Ident) || !rest[0].raw.eq_ignore_ascii_case("and") {
        return None;
    }

    if !is_valid_media_condition_without_or(&rest[1..]) {
        return None;
    }

    Some(media_type_token)
}

/// Returns `true` if `ident` is a reserved keyword that cannot be a `<media-type>`.
#[inline]
fn is_reserved_media_keyword(ident: &str) -> bool {
    ident.eq_ignore_ascii_case("only")
        || ident.eq_ignore_ascii_case("not")
        || ident.eq_ignore_ascii_case("and")
        || ident.eq_ignore_ascii_case("or")
        || ident.eq_ignore_ascii_case("layer")
}

/// Validates `<media-condition-without-or>`:
/// `not <media-in-parens>` or `<media-in-parens> [ and <media-in-parens> ]*`.
fn is_valid_media_condition_without_or(tokens: &[ValueToken<'_>]) -> bool {
    if tokens.is_empty() {
        return false;
    }

    if matches!(tokens[0].kind, ValueTokenKind::Ident) && tokens[0].raw.eq_ignore_ascii_case("not")
    {
        return consume_media_in_parens(tokens, 1) == Some(tokens.len());
    }

    let Some(mut idx) = consume_media_in_parens(tokens, 0) else {
        return false;
    };

    while idx < tokens.len() {
        if !matches!(tokens[idx].kind, ValueTokenKind::Ident)
            || !tokens[idx].raw.eq_ignore_ascii_case("and")
        {
            return false;
        }

        let Some(next_idx) = consume_media_in_parens(tokens, idx + 1) else {
            return false;
        };
        idx = next_idx;
    }

    true
}

/// Consumes a single `<media-in-parens>` (parenthesized group or `<general-enclosed>`
/// function call) starting at `start_idx`, returning the index immediately after its
/// closing parenthesis.
fn consume_media_in_parens(tokens: &[ValueToken<'_>], start_idx: usize) -> Option<usize> {
    let first = tokens.get(start_idx)?;
    let is_open = matches!(first.kind, ValueTokenKind::Function)
        || (matches!(first.kind, ValueTokenKind::Other) && first.raw == "(");
    if !is_open {
        return None;
    }

    let mut depth = 1usize;
    let mut i = start_idx + 1;
    while i < tokens.len() {
        match &tokens[i].kind {
            ValueTokenKind::Function => depth += 1,
            ValueTokenKind::Other if tokens[i].raw == "(" => depth += 1,
            ValueTokenKind::CloseParen => {
                depth -= 1;
                if depth == 0 {
                    // Require at least one token inside `(...)`.
                    return (i > start_idx + 1).then_some(i + 1);
                }
            }
            _ => {}
        }
        i += 1;
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    #[test]
    fn default_config() {
        let pass = vec![
            "@media all {}",
            "@media screen {}",
            "@media print {}",
            "@media {}",
            "@media screen and (min-width: 600px) {}",
            "@media all and (color: 8) {} ",
            "@media screen and (min-width: 600px), print and (max-width: 800px) {}",
        ];

        let fail = vec![
            reject(
                "@media tty {}",
                None,
                rejected_message("tty"),
                (1, 8, 1, 11),
            ),
            reject("@media tv {}", None, rejected_message("tv"), (1, 8, 1, 10)),
            reject_warnings(
                "@media handheld and (max-width: 800px), projection and (min-width: 1200px) {}",
                None,
                vec![
                    (rejected_message("handheld"), (1, 8, 1, 16)),
                    (rejected_message("projection"), (1, 41, 1, 51)),
                ],
            ),
            reject(
                "@media braille {}",
                None,
                rejected_message("braille"),
                (1, 8, 1, 15),
            ),
            reject(
                "@media embossed {}",
                None,
                rejected_message("embossed"),
                (1, 8, 1, 16),
            ),
            reject(
                "@media aural {}",
                None,
                rejected_message("aural"),
                (1, 8, 1, 13),
            ),
            reject(
                "@media speech {}",
                None,
                rejected_message("speech"),
                (1, 8, 1, 14),
            ),
            reject(
                "@media screen, print, tty {}",
                None,
                rejected_message("tty"),
                (1, 23, 1, 26),
            ),
            reject_warnings(
                "@media screen, tty, print, tv {}",
                None,
                vec![
                    (rejected_message("tty"), (1, 16, 1, 19)),
                    (rejected_message("tv"), (1, 28, 1, 30)),
                ],
            ),
            reject_warnings(
                "@media tty, all, tv {}",
                None,
                vec![
                    (rejected_message("tty"), (1, 8, 1, 11)),
                    (rejected_message("tv"), (1, 18, 1, 20)),
                ],
            ),
            reject_warnings(
                "@media tty, all, tty {}",
                None,
                vec![
                    (rejected_message("tty"), (1, 8, 1, 11)),
                    (rejected_message("tty"), (1, 18, 1, 21)),
                ],
            ),
        ];

        Tester::new("media-type-no-deprecated", json!(true), &pass, &fail).test();
    }

    #[test]
    fn ignore_media_types() {
        let pass = vec!["@media speech {}", "@media tty {}", "@media tv {}"];

        let fail = vec![reject(
            "@media aural {}",
            None,
            rejected_message("aural"),
            (1, 8, 1, 13),
        )];

        Tester::new(
            "media-type-no-deprecated",
            json!([true, {"ignoreMediaTypes": ["speech", "/^t/"]}]),
            &pass,
            &fail,
        )
        .test();
    }

    #[test]
    fn edge_cases_modifiers_comments_and_non_standard_syntax() {
        let pass = vec![
            "@media (speech) {}",
            "@media not (speech) {}",
            "@media tty(100px) {}",
            "@media screen /* , tty */ {}",
            "@media tty or (min-width: 600px) {}",
            "@media tty and {}",
            "@media #{$tty} {}",
            "@media @{tty} {}",
        ];

        let fail = vec![
            reject(
                "@media only speech {}",
                None,
                rejected_message("speech"),
                (1, 13, 1, 19),
            ),
            reject(
                "@media NOT Speech {}",
                None,
                rejected_message("Speech"),
                (1, 12, 1, 18),
            ),
            reject(
                "@media /* comment */ tty {}",
                None,
                rejected_message("tty"),
                (1, 22, 1, 25),
            ),
            reject(
                "@media only /* comment */ braille and (min-width: 600px) and (max-width: 900px) {}",
                None,
                rejected_message("braille"),
                (1, 27, 1, 34),
            ),
            reject(
                "@media handheld and not (color) {}",
                None,
                rejected_message("handheld"),
                (1, 8, 1, 16),
            ),
        ];

        Tester::new("media-type-no-deprecated", json!(true), &pass, &fail).test();
    }
}
