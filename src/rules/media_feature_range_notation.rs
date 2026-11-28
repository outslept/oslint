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
    fix::Fix,
    rules::Rule,
    utils::{
        RANGE_TYPE_MEDIA_FEATURE_NAMES, ValueToken, ValueTokenKind, at_rule_prelude_span,
        tokenize_value,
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

crate::define_stx_lint! {
    /// Specify context or prefix notation for media feature ranges.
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

/// Parsed representation of a plain or range media feature inside `( ... )`.
enum ParsedFeature<'a> {
    /// `<mf-name> : <mf-value>`
    Plain {
        name_tok: &'a ValueToken<'a>,
        colon_tok: &'a ValueToken<'a>,
    },
    /// `<mf-name> <op> <mf-value>`, `<mf-value> <op> <mf-name>`, or `<mf-value> <op> <mf-name> <op> <mf-value>`
    Range {
        name_tok: &'a ValueToken<'a>,
        exact_operator: bool,
    },
}

impl MediaFeatureRangeNotation {
    /// Checks a single media feature `( ... )` token group.
    fn check_feature_group(
        &self,
        open_paren: &ValueToken<'_>,
        close_paren: &ValueToken<'_>,
        inner_tokens: &[ValueToken<'_>],
        ctx: &mut LintContext<'_>,
    ) {
        let Some(parsed) = parse_plain_or_range_feature(inner_tokens) else {
            return;
        };

        let (name_tok, is_plain, exact_op) = match parsed {
            ParsedFeature::Plain {
                name_tok,
                colon_tok: _,
            } => (name_tok, true, false),
            ParsedFeature::Range {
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
            (MediaRangeMode::Prefix, ParsedFeature::Plain { .. })
            | (MediaRangeMode::Context, ParsedFeature::Range { .. }) => return,
            (
                MediaRangeMode::Context,
                ParsedFeature::Plain {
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
                Some(Fix::single(
                    replace_span,
                    format!("{unprefixed}{after}{op}"),
                ))
            }
            (MediaRangeMode::Prefix, ParsedFeature::Range { .. }) => None,
        };

        let full_span = Span {
            start: open_paren.span.start,
            end: close_paren.span.end,
        };
        let expected_str = match expected {
            MediaRangeMode::Prefix => "prefix",
            MediaRangeMode::Context => "context",
        };
        ctx.report_with_fix(self.name(), full_span, expected_message(expected_str), fix);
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
    // Single token: Ident, Number, or Dimension
    if let [single] = tokens {
        return matches!(
            single.kind,
            ValueTokenKind::Ident | ValueTokenKind::Number | ValueTokenKind::Dimension { .. }
        );
    }
    // Single function call: `[Function, ..., CloseParen]`
    if is_single_function(tokens) {
        return true;
    }
    // Ratio: `<left> / <right>` at depth 0
    let mut depth = 0usize;
    let mut slash_idx = None;
    for (i, tok) in tokens.iter().enumerate() {
        match tok.kind {
            ValueTokenKind::Function => depth += 1,
            ValueTokenKind::Other if tok.raw == "(" => depth += 1,
            ValueTokenKind::CloseParen => depth = depth.saturating_sub(1),
            ValueTokenKind::Slash if depth == 0 => {
                if slash_idx.is_some() {
                    return false;
                }
                slash_idx = Some(i);
            }
            _ => {}
        }
    }
    if let Some(idx) = slash_idx {
        let left = &tokens[..idx];
        let right = &tokens[idx + 1..];
        return is_ratio_operand(left) && is_ratio_operand(right);
    }
    false
}

/// Returns `true` if `tokens` is a valid `<ratio>` operand (number or function).
fn is_ratio_operand(tokens: &[ValueToken<'_>]) -> bool {
    matches!(tokens, [single] if single.kind == ValueTokenKind::Number)
        || is_single_function(tokens)
}

/// Returns `true` if `tokens` forms a single balanced CSS function call.
fn is_single_function(tokens: &[ValueToken<'_>]) -> bool {
    let Some(first) = tokens.first() else {
        return false;
    };
    if first.kind != ValueTokenKind::Function {
        return false;
    }
    if tokens.len() == 1 {
        return true;
    }
    let mut depth = 0usize;
    for (i, tok) in tokens.iter().enumerate() {
        match tok.kind {
            ValueTokenKind::Function => depth += 1,
            ValueTokenKind::Other if tok.raw == "(" => depth += 1,
            ValueTokenKind::CloseParen => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return i + 1 == tokens.len();
                }
            }
            _ => {}
        }
    }
    false
}

/// Parses the tokens inside `( ... )` as a `MediaFeaturePlain` or `MediaFeatureRange`.
fn parse_plain_or_range_feature<'a>(tokens: &'a [ValueToken<'a>]) -> Option<ParsedFeature<'a>> {
    if tokens.is_empty() {
        return None;
    }

    let mut depth = 0usize;
    let mut colons = Vec::new();
    let mut ops: Vec<(usize, usize, &'static str)> = Vec::new();
    let mut i = 0usize;

    while i < tokens.len() {
        let tok = &tokens[i];
        match tok.kind {
            ValueTokenKind::Function => depth += 1,
            ValueTokenKind::Other if tok.raw == "(" => {
                if depth == 0 {
                    // Nested media condition parens inside `( ... )`
                    return None;
                }
                depth += 1;
            }
            ValueTokenKind::CloseParen => depth = depth.saturating_sub(1),
            ValueTokenKind::Colon if depth == 0 => colons.push(i),
            ValueTokenKind::Other if depth == 0 && matches!(tok.raw, "<" | ">" | "=") => {
                if matches!(tok.raw, "<" | ">")
                    && i + 1 < tokens.len()
                    && tokens[i + 1].kind == ValueTokenKind::Other
                    && tokens[i + 1].raw == "="
                    && tok.span.end == tokens[i + 1].span.start
                {
                    let op = if tok.raw == "<" { "<=" } else { ">=" };
                    ops.push((i, i + 2, op));
                    i += 2;
                    continue;
                }
                let op = match tok.raw {
                    "<" => "<",
                    ">" => ">",
                    _ => "=",
                };
                ops.push((i, i + 1, op));
            }
            _ => {}
        }
        i += 1;
    }

    if !colons.is_empty() {
        if colons.len() != 1 || !ops.is_empty() || colons[0] != 1 {
            return None;
        }
        let name_tok = &tokens[0];
        let colon_tok = &tokens[1];
        let val_tokens = &tokens[2..];
        if !is_ident(name_tok) || !is_valid_mf_value(val_tokens) {
            return None;
        }
        return Some(ParsedFeature::Plain {
            name_tok,
            colon_tok,
        });
    }

    match ops.as_slice() {
        &[(op_start, op_end, op)] => {
            let left = &tokens[..op_start];
            let right = &tokens[op_end..];
            let exact_operator = op == "=";
            if let [name_tok] = left
                && is_ident(name_tok)
                && is_valid_mf_value(right)
            {
                return Some(ParsedFeature::Range {
                    name_tok,
                    exact_operator,
                });
            }
            if let [name_tok] = right
                && is_ident(name_tok)
                && is_valid_mf_value(left)
            {
                return Some(ParsedFeature::Range {
                    name_tok,
                    exact_operator,
                });
            }
            None
        }
        &[(op1_start, op1_end, op1), (op2_start, op2_end, op2)] => {
            let same_dir = (matches!(op1, "<" | "<=") && matches!(op2, "<" | "<="))
                || (matches!(op1, ">" | ">=") && matches!(op2, ">" | ">="));
            if !same_dir {
                return None;
            }
            let left = &tokens[..op1_start];
            let mid = &tokens[op1_end..op2_start];
            let right = &tokens[op2_end..];
            if let [name_tok] = mid
                && is_ident(name_tok)
                && is_valid_mf_value(left)
                && is_valid_mf_value(right)
            {
                return Some(ParsedFeature::Range {
                    name_tok,
                    exact_operator: false,
                });
            }
            None
        }
        _ => None,
    }
}

/// Walks a single `<media-query>` token slice and visits each valid parenthesized feature group.
fn walk_media_query(
    tokens: &[ValueToken<'_>],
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

impl Rule for MediaFeatureRangeNotation {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn check_at_rule<'a>(&self, at_rule: &'a AtRule<'a>, ctx: &mut LintContext<'a>) {
        if !at_rule.name.name.eq_ignore_ascii_case("media") {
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
                    walk_media_query(&tokens[query_start..i], ctx, self);
                    query_start = i + 1;
                }
                _ => {}
            }
        }
        walk_media_query(&tokens[query_start..], ctx, self);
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
            reject_message("@media (width = 1px) {}", None, &expected_message("prefix")),
            reject_message("@media (1px = width) {}", None, &expected_message("prefix")),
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
                &expected_message("context"),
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
