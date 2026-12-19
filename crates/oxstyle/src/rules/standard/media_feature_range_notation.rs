//! Specify context or prefix notation for media feature ranges (`media-feature-range-notation`).
//!
//!
//! # Checked Constructs
//!
//! 1. **Plain media features (`MediaFeaturePlain`)**: Checks `(min-width: 1px)`,
//!    `(max-width: 2px)`, and exact `(width: 3px)` when the unprefixed feature name is in
//!    `rangeTypeMediaFeatureNames`.
//! 2. **Range media features (`MediaFeatureRange`)**: Checks 2-operand (`(width >= 1px)`,
//!    `(1px = width)`) and 3-operand (`(1px <= width <= 2px)`) range media features when the
//!    unprefixed feature name is in `rangeTypeMediaFeatureNames`.
//! 3. **Autofix (`"context"` mode)**: Converts plain notation (`min-*`, `max-*`, or exact
//!    unprefixed features) to context range notation (`>=`, `<=`, or `=`), preserving leading
//!    and trailing whitespace/comments around the feature name.
//! 4. **Ignored constructs**: Boolean media features (`@media (color)`), discrete media features
//!    (`@media (pointer: fine)`), `<general-enclosed>` expressions (`@media (1px: width)`), and
//!    invalid media queries.

use oxc_css_parser::{Span, ast::AtRule};

use crate::{
    context::LintContext,
    diagnostic::Fix,
    utils::{
        RANGE_TYPE_MEDIA_FEATURE_NAMES, ScannedMediaFeature, ValueToken, ValueTokenKind,
        at_rule_prelude_span, scan_plain_or_range_media_feature, secondary_str_list,
        single_function_name, split_ratio_tokens, tokenize_value,
    },
};

/// Primary mode for `media-feature-range-notation`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaRangeMode {
    /// Require Media Queries Level 4 range context notation (`(width >= 50em)`).
    Context,
    /// Require legacy `min-`/`max-` prefix notation (`(min-width: 50em)`).
    Prefix,
}

crate::define_oxstyle_rule! {
    /// Specify context or prefix notation for media feature ranges.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/media-feature-range-notation>
    ///
    /// ### What it does
    ///
    /// Set the primary option to `"context"` for comparison operators or
    /// `"prefix"` for colon notation with `min-` and `max-` bounds. Include
    /// `"exact-value"` in the secondary `except` option (a string or array) to
    /// reverse the choice for exact matches such as `(width: 50em)` and
    /// `(width = 50em)`. Without that exception, an exact-only query may be
    /// skipped by the initial range check.
    /// Edits are only emitted when converting colon notation to comparisons.
    ///
    /// ```css
    /// /* With `"context"`, `@media (min-width: 50em) {}` is fixed to: */
    /// @media (width >= 50em) {}
    /// ```
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to enforce a convention. A range media feature can be written with a
    /// `min-` or `max-` prefix, or in the
    /// [context notation](https://developer.mozilla.org/en-US/docs/Web/CSS/Guides/Media_queries/Using#targeting_media_features)
    /// with a comparison operator.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// @media (min-width: 1px) {}
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// @media (width >= 1px) {}
    /// ```
    "media-feature-range-notation", style,
    fix = conditional,
    recommended = false,
    short_description = "Specify context or prefix notation for media feature ranges";
    #[derive(Debug, Clone, Copy)]
    pub struct MediaFeatureRangeNotation {
        /// Primary notation mode (`"context"` or `"prefix"`).
        pub mode: MediaRangeMode,
        /// Whether `except: ["exact-value"]` is enabled.
        pub except_exact_value: bool,
    }
}

/// Formats the diagnostic message when a media feature uses the wrong range notation.
#[inline]
#[must_use]
pub fn expected_message(expected: &str) -> String {
    format!("Expected \"{expected}\" media feature range notation")
}

impl MediaFeatureRangeNotation {
    /// Checks a single media feature `( ... )` token group.
    fn check_feature_group(
        &self,
        open_paren: &ValueToken<'_>,
        close_paren: &ValueToken<'_>,
        inner_tokens: &[ValueToken<'_>],
        at_rule_span: Span,
        ctx: &mut LintContext<'_>,
    ) {
        let Some(parsed) =
            scan_plain_or_range_media_feature(inner_tokens, is_ident, is_valid_mf_value)
        else {
            return;
        };
        let (name_tok, is_plain, exact_op) = match parsed {
            ScannedMediaFeature::Plain {
                name_tok,
                colon_tok: _,
            } => (name_tok, true, false),
            ScannedMediaFeature::Range {
                name_tok,
                exact_operator,
            } => (name_tok, false, exact_operator),
        };
        let feature_name = name_tok.raw.to_ascii_lowercase();
        let unprefixed = feature_name
            .strip_prefix("min-")
            .or_else(|| feature_name.strip_prefix("max-"))
            .unwrap_or(&feature_name);
        if !RANGE_TYPE_MEDIA_FEATURE_NAMES.contains(&unprefixed) {
            return;
        }
        let mut expected = self.mode;
        if self.except_exact_value {
            let plain_unprefixed = is_plain && feature_name.len() == unprefixed.len();
            if exact_op || plain_unprefixed {
                expected = match self.mode {
                    MediaRangeMode::Prefix => MediaRangeMode::Context,
                    MediaRangeMode::Context => MediaRangeMode::Prefix,
                };
            }
        }
        let fix = match (expected, parsed) {
            (MediaRangeMode::Prefix, ScannedMediaFeature::Plain { .. })
            | (MediaRangeMode::Context, ScannedMediaFeature::Range { .. }) => return,
            (
                MediaRangeMode::Context,
                ScannedMediaFeature::Plain {
                    name_tok,
                    colon_tok,
                },
            ) => {
                let op = match &feature_name[..feature_name.len() - unprefixed.len()] {
                    "min-" => ">=",
                    "max-" => "<=",
                    _ => "=",
                };
                let after_raw =
                    &ctx.source[name_tok.span.end as usize..colon_tok.span.start as usize];
                let after = if after_raw.is_empty() { " " } else { after_raw };
                let replace_span = Span {
                    start: name_tok.span.start,
                    end: colon_tok.span.end,
                };
                Some(
                    Fix::single(replace_span, format!("{unprefixed}{after}{op}"))
                        .with_node(at_rule_span),
                )
            }
            (MediaRangeMode::Prefix, ScannedMediaFeature::Range { .. }) => None,
        };
        let full_span = Span {
            start: open_paren.span.start,
            end: close_paren.span.end,
        };
        let expected_str = match expected {
            MediaRangeMode::Prefix => "prefix",
            MediaRangeMode::Context => "context",
        };
        ctx.report_with_fix(Self::NAME, full_span, expected_message(expected_str), fix);
    }
}

/// Returns `true` if `tok` is a standard CSS identifier token (excluding preprocessor variables).
#[inline]
fn is_ident(tok: &ValueToken<'_>) -> bool {
    tok.kind == ValueTokenKind::Ident && !tok.raw.starts_with(['$', '@'])
}

/// Returns `true` if `tokens` is a valid `<mf-value>` slice.
fn is_valid_mf_value(tokens: &[ValueToken<'_>]) -> bool {
    if tokens.is_empty() {
        return false;
    }
    if let [single] = tokens {
        return matches!(
            single.kind,
            ValueTokenKind::Ident | ValueTokenKind::Number | ValueTokenKind::Dimension { .. }
        );
    }
    if single_function_name(tokens).is_some() {
        return true;
    }
    split_ratio_tokens(tokens)
        .is_some_and(|(left, right)| is_ratio_operand(left) && is_ratio_operand(right))
}

/// Returns `true` if `tokens` is a valid `<ratio>` operand (number or function).
fn is_ratio_operand(tokens: &[ValueToken<'_>]) -> bool {
    matches!(tokens, [single] if single.kind == ValueTokenKind::Number)
        || single_function_name(tokens).is_some()
}

/// Walks a single `<media-query>` token slice and visits each valid parenthesized feature group.
fn walk_media_query(
    tokens: &[ValueToken<'_>],
    at_rule_span: Span,
    ctx: &mut LintContext<'_>,
    rule: &MediaFeatureRangeNotation,
) {
    if tokens.is_empty() || is_media_query_invalid(tokens) {
        return;
    }
    // Track `(` tokens: `true` for plain `(`, `false` for `Function(`.
    let mut stack: Vec<(usize, bool)> = Vec::new();
    for (idx, tok) in tokens.iter().enumerate() {
        match tok.kind {
            ValueTokenKind::Function => stack.push((idx, false)),
            ValueTokenKind::Other if tok.raw == "(" => stack.push((idx, true)),
            ValueTokenKind::CloseParen => {
                if let Some((open_idx, is_plain_paren)) = stack.pop()
                    && is_plain_paren
                {
                    rule.check_feature_group(
                        &tokens[open_idx],
                        tok,
                        &tokens[open_idx + 1..idx],
                        at_rule_span,
                        ctx,
                    );
                }
            }
            _ => {}
        }
    }
}

/// Checks whether a `<media-query>` token sequence is structurally invalid at the top level.
fn is_media_query_invalid(tokens: &[ValueToken<'_>]) -> bool {
    let mut depth = 0usize;
    let mut saw_not_before_parens = false;
    let mut saw_parens_after_not = false;
    let mut combinator_kind: Option<&str> = None;
    for tok in tokens {
        match tok.kind {
            ValueTokenKind::Function => depth += 1,
            ValueTokenKind::Other if tok.raw == "(" => depth += 1,
            ValueTokenKind::CloseParen => {
                if depth == 0 {
                    return true;
                }
                depth -= 1;
                if depth == 0 && saw_not_before_parens {
                    saw_parens_after_not = true;
                }
            }
            ValueTokenKind::Ident if depth == 0 => {
                if saw_parens_after_not {
                    // `not (a) and (b)` at top level is invalid without outer parens
                    return true;
                }
                if tok.raw.eq_ignore_ascii_case("not") && combinator_kind.is_none() {
                    saw_not_before_parens = true;
                } else if tok.raw.eq_ignore_ascii_case("and") || tok.raw.eq_ignore_ascii_case("or")
                {
                    let kind = if tok.raw.eq_ignore_ascii_case("and") {
                        "and"
                    } else {
                        "or"
                    };
                    if let Some(prev) = combinator_kind
                        && prev != kind
                    {
                        return true;
                    }
                    combinator_kind = Some(kind);
                }
            }
            _ => {}
        }
    }
    depth != 0
}

impl crate::rules::CssRule for MediaFeatureRangeNotation {
    fn from_configuration(
        primary: Option<&serde_json::Value>,
        secondary: Option<&serde_json::Value>,
    ) -> Option<Self> {
        let primary = primary?;
        let secondary_map = secondary.and_then(serde_json::Value::as_object);
        let mode = if primary.as_str() == Some("prefix") {
            MediaRangeMode::Prefix
        } else {
            MediaRangeMode::Context
        };
        Some(MediaFeatureRangeNotation {
            mode,
            except_exact_value: secondary_str_list(secondary_map, "except")
                .iter()
                .any(|value| value == "exact-value"),
        })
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

crate::impl_rule_runner!(MediaFeatureRangeNotation, run = [AtRule]);

impl MediaFeatureRangeNotation {
    fn check_at_rule<'a>(&self, at_rule: &'a AtRule<'a>, ctx: &mut LintContext<'a>) {
        if !at_rule
            .name
            .span
            .slice(ctx.source)
            .eq_ignore_ascii_case("media")
        {
            return;
        }
        let Some(p_span) = at_rule_prelude_span(ctx.source, at_rule) else {
            return;
        };
        let params = ctx.slice(p_span);
        // Upstream prefilter, skipped when `except: ["exact-value"]` is enabled.
        if !self.except_exact_value {
            let lower = params.to_ascii_lowercase();
            let relevant = match self.mode {
                MediaRangeMode::Prefix => params.contains(['<', '>']),
                MediaRangeMode::Context => lower.contains("min-") || lower.contains("max-"),
            };
            if !relevant {
                return;
            }
        }
        let tokens = tokenize_value(ctx.source, p_span);
        let mut depth = 0usize;
        let mut query_start = 0usize;
        for (i, tok) in tokens.iter().enumerate() {
            match tok.kind {
                ValueTokenKind::Function => depth += 1,
                ValueTokenKind::Other if tok.raw == "(" => depth += 1,
                ValueTokenKind::CloseParen => depth = depth.saturating_sub(1),
                ValueTokenKind::Comma if depth == 0 => {
                    walk_media_query(&tokens[query_start..i], at_rule.span, ctx, self);
                    query_start = i + 1;
                }
                _ => {}
            }
        }
        walk_media_query(&tokens[query_start..], at_rule.span, ctx, self);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{Tester, reject, reject_message, reject_warnings};
    use serde_json::json;

    #[test]
    fn context_mode() {
        let pass = vec![
            "@media {}",
            "@media () {}",
            "@media screen {}",
            "@media (color) {}",
            "@media (color > 0) {}",
            "@media (pointer: fine) {}",
            "@media (width >= 1px) {}",
            "@media screen and (width >= 1px) {}",
            "@media not print, (width >= 1px) {}",
            "@media (1px <= width <= 2px) {}",
        ];

        let fail = vec![
            reject(
                "@media (min-width: 1px) {}",
                "@media (width >= 1px) {}",
                expected_message("context"),
                (1, 8, 1, 24),
            )
            .with_edit_info(0, (8, 18, "width >=")),
            reject(
                "@media screen and (min-width: 1px) {}",
                "@media screen and (width >= 1px) {}",
                expected_message("context"),
                (1, 19, 1, 35),
            )
            .with_edit_info(0, (19, 29, "width >=")),
            reject(
                "@media not print, (min-width: 1px) {}",
                "@media not print, (width >= 1px) {}",
                expected_message("context"),
                (1, 19, 1, 35),
            )
            .with_edit_info(0, (19, 29, "width >=")),
            reject(
                "@media not print, ( min-width  : 1px ) {}",
                "@media not print, ( width  >= 1px ) {}",
                expected_message("context"),
                (1, 19, 1, 39),
            )
            .with_edit_info(0, (20, 32, "width  >=")),
            reject_warnings(
                "@media (min-width: 1px)\n  and (max-width: 2px)\n  and (width: 3px) {}",
                "@media (width >= 1px)\n  and (width <= 2px)\n  and (width = 3px) {}",
                vec![
                    (expected_message("context"), (1, 8, 1, 24)),
                    (expected_message("context"), (2, 7, 2, 23)),
                    (expected_message("context"), (3, 7, 3, 19)),
                ],
            )
            .with_edit_info(0, (8, 18, "width >=")),
        ];

        Tester::new(
            "media-feature-range-notation",
            json!("context"),
            &pass,
            &fail,
        )
        .with_fix(true)
        .test();
    }

    #[test]
    fn context_mode_except_exact_value() {
        let pass = vec![
            "@media (width: 1px) {}",
            "@media (1px: width) {}",
            "@media (width >= 1px) {}",
            "@media (1px <= width <= 2px) {}",
        ];

        let fail = vec![
            reject_message("@media (width = 1px) {}", None, expected_message("prefix")),
            reject_message("@media (1px = width) {}", None, expected_message("prefix")),
            reject(
                "@media (min-width: 1px) {}",
                "@media (width >= 1px) {}",
                expected_message("context"),
                (1, 8, 1, 24),
            )
            .with_edit_info(0, (8, 18, "width >=")),
            reject_warnings(
                "@media (min-width: 1px)\n\tand (max-width: 2px)\n\tand (width: 3px) {}",
                "@media (width >= 1px)\n\tand (width <= 2px)\n\tand (width: 3px) {}",
                vec![
                    (expected_message("context"), (1, 8, 1, 24)),
                    (expected_message("context"), (2, 6, 2, 22)),
                ],
            )
            .with_edit_info(0, (8, 18, "width >=")),
        ];

        Tester::new(
            "media-feature-range-notation",
            json!(["context", { "except": ["exact-value"] }]),
            &pass,
            &fail,
        )
        .with_fix(true)
        .test();
    }

    #[test]
    fn prefix_mode() {
        let pass = vec![
            "@media {}",
            "@media () {}",
            "@media screen {}",
            "@media (color) {}",
            "@media (min-color: 1) {}",
            "@media (pointer: fine) {}",
            "@media (min-width: 1px) {}",
            "@media screen and (min-width: 1px) {}",
            "@media not print, (min-width: 1px) {}",
        ];

        let fail = vec![
            reject(
                "@media (width >= 1px) {}",
                None,
                expected_message("prefix"),
                (1, 8, 1, 22),
            ),
            reject(
                "@media screen and (width >= 1px) {}",
                None,
                expected_message("prefix"),
                (1, 19, 1, 33),
            ),
            reject(
                "@media not print, (width >= 1px) {}",
                None,
                expected_message("prefix"),
                (1, 19, 1, 33),
            ),
            reject(
                "@media (1px < width <= 2px) {}",
                None,
                expected_message("prefix"),
                (1, 8, 1, 28),
            ),
        ];

        Tester::new(
            "media-feature-range-notation",
            json!("prefix"),
            &pass,
            &fail,
        )
        .test();
    }

    #[test]
    fn prefix_mode_except_exact_value() {
        let pass = vec![
            "@media (width = 1px) {}",
            "@media (1px = width) {}",
            "@media (min-width: 1px) {}",
            "@media (pointer: fine) {}",
            "@media (color) {}",
            "@media (width = 1px) {} @media (width = 2px) {}",
            "@media (width = 1px), (width = 2px) {}",
        ];

        let fail = vec![
            reject(
                "@media (width > 1px) {}",
                None,
                expected_message("prefix"),
                (1, 8, 1, 21),
            ),
            reject(
                "@media (width: 1px) {}",
                "@media (width = 1px) {}",
                expected_message("context"),
                (1, 8, 1, 20),
            )
            .with_edit_info(0, (13, 14, " =")),
            reject_warnings(
                "@media (width: 1px), (width: 2px) {}",
                "@media (width = 1px), (width = 2px) {}",
                vec![
                    (expected_message("context"), (1, 8, 1, 20)),
                    (expected_message("context"), (1, 22, 1, 34)),
                ],
            )
            .with_edit_info(0, (13, 14, " =")),
        ];

        Tester::new(
            "media-feature-range-notation",
            json!(["prefix", { "except": ["exact-value"] }]),
            &pass,
            &fail,
        )
        .with_fix(true)
        .test();
    }

    #[test]
    fn extra_edge_cases() {
        let pass = vec![
            // Exact value without min-/max- is skipped by the prefilter when `except` is not set
            "@media (width: 3px) {}",
            // Invalid media query is ignored
            "@media not (min-width: 1px) and (max-width: 2px) {}",
            // Comments containing (min-width: 1px) do not trigger false positives
            "@media /* (min-width: 1px) */ (width >= 1px) {}",
        ];

        let fail = vec![
            // Compact colon without whitespace inserts a space before the operator
            reject_message(
                "@media (max-width:1px) {}",
                "@media (width <=1px) {}",
                expected_message("context"),
            ),
            // Function values (`calc(...)`) inside media features are checked and fixed
            reject(
                "@media (min-width: calc(10px + 20px)) {}",
                "@media (width >= calc(10px + 20px)) {}",
                expected_message("context"),
                (1, 8, 1, 38),
            )
            .with_edit_info(0, (8, 18, "width >=")),
            // Ratio values inside media features are checked and fixed
            reject(
                "@media (min-aspect-ratio: 16 / 9) {}",
                "@media (aspect-ratio >= 16 / 9) {}",
                expected_message("context"),
                (1, 8, 1, 34),
            ),
            // Uppercase feature names are lowercased when unprefixed
            reject(
                "@MEDIA (MIN-WIDTH: 1px) {}",
                "@MEDIA (width >= 1px) {}",
                expected_message("context"),
                (1, 8, 1, 24),
            ),
            // Nested parenthesized media conditions
            reject(
                "@media ((min-width: 1px)) {}",
                "@media ((width >= 1px)) {}",
                expected_message("context"),
                (1, 9, 1, 25),
            ),
            // Comments and UTF-8 before media feature
            reject(
                "@media /* привет */ (min-width: 1px) {}",
                "@media /* привет */ (width >= 1px) {}",
                expected_message("context"),
                (1, 21, 1, 37),
            ),
        ];

        Tester::new(
            "media-feature-range-notation",
            json!("context"),
            &pass,
            &fail,
        )
        .with_fix(true)
        .test();
    }
}
