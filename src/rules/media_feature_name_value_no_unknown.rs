//! Disallow unknown values for media features (`media-feature-name-value-no-unknown`).
//!

//!
//! # Checked Constructs
//!
//! 1. **Known media features**: Walks `@media` preludes via `for_each_media_feature`, normalizes
//!    each feature name by lowercasing and stripping vendor prefixes (`-webkit-`, `-moz-`, etc.),
//!    skips unknown media feature names (which are handled by `media-feature-name-no-unknown`),
//!    and strips any `min-` or `max-` prefix before looking up allowed value types and keywords.
//! 2. **Single-token `<mf-value>` nodes**:
//!    - **Identifiers**: Unprefixes and lowercases the keyword and checks it against
//!      `ignoreMediaFeatureNameValues` and `mediaFeatureNameAllowedValueKeywords`.
//!    - **Numbers**: Validates integers (`integer`, `ratio`, `0`/`1` for `mq-boolean`, and `0`
//!      for `length`/`resolution`) and floats (`ratio`, and `0.0` for `length`/`resolution`).
//!    - **Dimensions**: Validates units case-insensitively against `lengthUnits` and
//!      `resolutionUnits` when the feature supports `length` or `resolution`.
//! 3. **Function `<mf-value>` nodes**: Always accepts `env(...)`, and accepts CSS math functions
//!    (`calc()`, `min()`, `max()`, `clamp()`, `sin()`, etc.) when the feature supports `integer`,
//!    `length`, `ratio`, or `resolution`.
//! 4. **Ratio `<mf-value>` nodes**: Validates `<left> / <right>` ratios when the feature supports
//!    `ratio` and both operands are numbers, `env()`, or CSS math functions.
//! 5. **Ignored constructs**: Boolean media features (`@media (color)`), unknown media feature
//!    names, `<general-enclosed>` values (`#foo`, `10%`, `$sm`), and invalid media queries.

use oxc_css_parser::{Span, ast::AtRule};
use serde_json::{Map, Value};

use super::media_feature_name_no_unknown::for_each_media_feature;
use crate::{
    context::LintContext,
    rules::Rule,
    utils::{
        LENGTH_UNITS, MEDIA_FEATURE_NAMES, OptionMatcher, RESOLUTION_UNITS, ValueToken,
        ValueTokenKind, at_rule_prelude_span, in_set_ignore_case, is_math_function,
        media_feature_name_allowed_value_keywords, media_feature_name_allowed_value_types,
        options_matches, parse_primary_option_matchers, unprefixed,
    },
};

crate::define_stx_lint! {
    /// Disallow unknown values for media features.
    ///
    /// Enable with `true`. The secondary `ignoreMediaFeatureNameValues` object
    /// maps feature names or `/regex/` keys to a keyword string or array of
    /// keyword strings and `/regex/` patterns. It matches lowercase names and
    /// keywords without vendor prefixes and strips `min-` or `max-` from names.
    /// This is not a full query validator: unknown features and unrecognized
    /// `<general-enclosed>` values are skipped, and `env()` is accepted as a value.
    ///
    /// ```css
    /// /* Reported: */
    /// @media (orientation: sideways) {}
    /// ```
    "media-feature-name-value-no-unknown", correctness,
    recommended = true,
    short_description = "Disallow unknown values for media features";

    #[derive(Debug, Default)]
    pub struct MediaFeatureNameValueNoUnknown {
        /// Configured `(feature_name_matcher, keyword_value_matchers)` ignore entries.
        ignore: Vec<(OptionMatcher, Vec<OptionMatcher>)>,
    }
}

impl MediaFeatureNameValueNoUnknown {
    /// Creates a new rule instance from optional secondary options.
    #[must_use]
    pub fn new(secondary: Option<&Map<String, Value>>) -> Self {
        let ignore = secondary
            .and_then(|options| options.get("ignoreMediaFeatureNameValues"))
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
            .map(|(name, values)| {
                (
                    OptionMatcher::parse(name),
                    parse_primary_option_matchers(values),
                )
            })
            .collect();
        Self { ignore }
    }

    /// Returns `true` if `tokens` is a valid media feature value for the normalized `name`.
    fn accepts_value(&self, name: &str, tokens: &[ValueToken<'_>]) -> bool {
        let types = media_feature_name_allowed_value_types(name).unwrap_or_default();
        let has = |ty| types.contains(&ty);

        if let Some((left, right)) = split_ratio_tokens(tokens) {
            return has("ratio") && is_ratio_part(left) && is_ratio_part(right);
        }

        if let Some(function) = single_function_name(tokens) {
            return function.eq_ignore_ascii_case("env")
                || (is_math_function(function)
                    && ["integer", "length", "ratio", "resolution"]
                        .iter()
                        .any(|ty| has(ty)));
        }

        let [first] = tokens else {
            return true;
        };

        match first.kind {
            ValueTokenKind::Ident if !first.raw.starts_with(['$', '@']) => {
                let lower = first.raw.to_ascii_lowercase();
                let keyword = unprefixed(&lower);
                self.ignore
                    .iter()
                    .any(|(key, values)| key.is_match(name) && options_matches(values, keyword))
                    || media_feature_name_allowed_value_keywords(name)
                        .is_some_and(|keywords| keywords.contains(&keyword))
            }
            ValueTokenKind::Number => {
                let integer = !first.raw.contains(['.', 'e', 'E']);
                let number = first.raw.parse::<f64>().ok();
                has("ratio")
                    || (integer && has("integer"))
                    || (integer && has("mq-boolean") && matches!(number, Some(0.0 | 1.0)))
                    || (number == Some(0.0) && (has("length") || has("resolution")))
            }
            ValueTokenKind::Dimension { num_len } => {
                let unit = &first.raw[num_len..];
                (has("length") && in_set_ignore_case(LENGTH_UNITS, unit))
                    || (has("resolution") && in_set_ignore_case(RESOLUTION_UNITS, unit))
            }
            _ => true,
        }
    }
}

/// Formats the diagnostic message when a media feature uses an unknown value.
#[inline]
#[must_use]
pub fn rejected_message(name: &str, value: &str) -> String {
    format!("Unknown media feature value \"{value}\" for name \"{name}\"")
}

/// If `tokens` represents a single CSS function call, returns the function name without `(`.
fn single_function_name<'a>(tokens: &[ValueToken<'a>]) -> Option<&'a str> {
    let first = tokens.first()?;
    if first.kind != ValueTokenKind::Function {
        return None;
    }
    let name = &first.raw[..first.raw.len() - 1];
    if tokens.len() == 1 {
        return Some(name);
    }
    let mut depth = 0usize;
    for (idx, tok) in tokens.iter().enumerate() {
        match tok.kind {
            ValueTokenKind::Function => depth += 1,
            ValueTokenKind::Other if tok.raw == "(" => depth += 1,
            ValueTokenKind::CloseParen => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return (idx + 1 == tokens.len()).then_some(name);
                }
            }
            _ => {}
        }
    }
    None
}

/// Splits `tokens` around a single top-level `/` if one is present.
fn split_ratio_tokens<'a>(
    tokens: &'a [ValueToken<'a>],
) -> Option<(&'a [ValueToken<'a>], &'a [ValueToken<'a>])> {
    let mut depth = 0usize;
    let mut slash_idx = None;
    for (idx, tok) in tokens.iter().enumerate() {
        match tok.kind {
            ValueTokenKind::Function => depth += 1,
            ValueTokenKind::Other if tok.raw == "(" => depth += 1,
            ValueTokenKind::CloseParen => depth = depth.saturating_sub(1),
            ValueTokenKind::Slash if depth == 0 => {
                if slash_idx.is_some() {
                    return None;
                }
                slash_idx = Some(idx);
            }
            _ => {}
        }
    }
    let idx = slash_idx?;
    let left = &tokens[..idx];
    let right = &tokens[idx + 1..];
    (!left.is_empty() && !right.is_empty()).then_some((left, right))
}

/// Returns `true` if `tokens` is a valid `<ratio>` operand (a number, `env()`, or math function).
fn is_ratio_part(tokens: &[ValueToken<'_>]) -> bool {
    matches!(tokens, [tok] if tok.kind == ValueTokenKind::Number)
        || single_function_name(tokens)
            .is_some_and(|name| name.eq_ignore_ascii_case("env") || is_math_function(name))
}

impl Rule for MediaFeatureNameValueNoUnknown {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn check_at_rule<'a>(&self, at_rule: &'a AtRule<'a>, ctx: &mut LintContext<'a>) {
        if !at_rule.name.name.eq_ignore_ascii_case("media") {
            return;
        }
        let Some(prelude) = at_rule_prelude_span(ctx.source, at_rule) else {
            return;
        };

        for_each_media_feature(ctx.source, prelude, |name, values| {
            let lower = name.raw.to_ascii_lowercase();
            let normalized = unprefixed(&lower);
            if !MEDIA_FEATURE_NAMES.contains(&normalized) {
                return;
            }
            let base = normalized
                .strip_prefix("min-")
                .or_else(|| normalized.strip_prefix("max-"))
                .unwrap_or(normalized);

            for &tokens in values {
                if self.accepts_value(base, tokens) {
                    continue;
                }
                let (Some(first), Some(last)) = (tokens.first(), tokens.last()) else {
                    continue;
                };
                let span = Span {
                    start: first.span.start,
                    end: last.span.end,
                };
                let value = ctx.slice(span);
                ctx.report(self.name(), span, rejected_message(name.raw, value));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{Tester, reject, reject_message, reject_warnings};
    use serde_json::json;

    #[test]
    fn default_config() {
        let pass = vec![
            "@media screen and (min-width: 768px) {}",
            "@media screen and (min-width: 0) {}",
            "@media screen and ( min-resolution :  2dpcm ) {}",
            "@media screen and ( -moz-min-resolution :  2dpcm ) {}",
            "@media screen and (resolution: 10.1dpcm) {}",
            "@media screen and (min-width: $sm) {}",
            "@media (color) {}",
            "@media (color : 1) {}",
            "@media (aspect-ratio : 1 / 1) {}",
            "@media (aspect-ratio : 1.2) {}",
            "@media (aspect-ratio : 1 / calc(Pi)) {}",
            "@media (width: max(sin(90deg) * 10px, 100px)) {}",
            "@media screen and (min-width <= 768px) {}",
            "@media (hover: #foo) {}",
            "@media (hover: 10%) {}",
            "@media screen and (min-width: env(some-width-variable)) and (hover: env(some-width-variable)) and (aspect-ratio < env(some-number-variable) / 100) {}",
            "@media (-webkit-hover: -webkit-hover) {}",
            "@media (foo: 100px) {}",
            "@media (width: 800px) {}",
            "@media (min-width: 360px) {}",
            "@media (max-width: 1400px) {}",
            "@media (height: 500px) {}",
            "@media (min-height: 400px) {}",
            "@media (max-height: 400px) {}",
            "@media (orientation: portrait) {}",
            "@media (orientation: landscape) {}",
            "@media (display-mode: fullscreen) {}",
            "@media (display-mode: standalone) {}",
            "@media (display-mode: minimal-ui) {}",
            "@media (display-mode: browser) {}",
            "@media (display-mode: picture-in-picture) {}",
            "@media (aspect-ratio: 16/9) {}",
            "@media (color) {}",
            "@media (color: 8) {}",
            "@media (min-color: 8) {}",
            "@media (max-color: 16) {}",
            "@media (grid: 0) {}",
            "@media (grid: 1) {}",
            "@media (monochrome: 0) {}",
            "@media (monochrome) {}",
            "@media (resolution: 72dpi) {}",
            "@media (min-resolution: 300dpi) {}",
            "@media (max-resolution: 150dpi) {}",
            "@media (any-hover: none) {}",
            "@media (any-hover: hover) {}",
            "@media (any-pointer: none) {}",
            "@media (any-pointer: coarse) {}",
            "@media (any-pointer: fine) {}",
            "@media (color-gamut: srgb) {}",
            "@media (color-gamut: p3) {}",
            "@media (color-gamut: rec2020) {}",
            "@media (min-color-index: 15000) {}",
            "@media (max-color-index: 30000) {}",
            "@media (hover: none) {}",
            "@media (hover: hover) {}",
            "@media (overflow-block: none) {}",
            "@media (overflow-block: scroll) {}",
            "@media (overflow-block: paged) {}",
            "@media (overflow-inline: none) {}",
            "@media (overflow-inline: scroll) {}",
            "@media (pointer: none) {}",
            "@media (pointer: coarse) {}",
            "@media (pointer: fine) {}",
            "@media (scan: interlace) {}",
            "@media (scan: progressive) {}",
            "@media (update: none) {}",
            "@media (update: slow) {}",
            "@media (update: fast) {}",
            "@media (dynamic-range: standard) {}",
            "@media (dynamic-range: high) {}",
            "@media (forced-color: none) {}",
            "@media (forced-color: active) {}",
            "@media (horizontal-viewport-segments: 3) {}",
            "@media (environment-blending: opaque) {}",
            "@media (environment-blending: additive) {}",
            "@media (environment-blending: subtractive) {}",
            "@media (inverted-colors: none) {}",
            "@media (inverted-colors: inverted) {}",
            "@media (nav-controls: none) {}",
            "@media (nav-controls: back) {}",
            "@media (prefers-contrast: no-preference) {}",
            "@media (prefers-contrast: more) {}",
            "@media (prefers-contrast: less) {}",
            "@media (prefers-color-scheme: light) {}",
            "@media (prefers-color-scheme: dark) {}",
            "@media (prefers-reduced-data: no-preference) {}",
            "@media (prefers-reduced-data: reduce) {}",
            "@media (prefers-reduced-motion: no-preference) {}",
            "@media (prefers-reduced-motion: reduce) {}",
            "@media (prefers-reduced-transparency: no-preference) {}",
            "@media (prefers-reduced-transparency: reduce) {}",
            "@media (scripting: none) {}",
            "@media (scripting: initial-only) {}",
            "@media (scripting: enabled) {}",
            "@media (vertical-viewport-segments: 3) {}",
            "@media (video-color-gamut: srgb) {}",
            "@media (video-color-gamut: p3) {}",
            "@media (video-color-gamut: rec2020) {}",
            "@media (video-dynamic-range: standard) {}",
            "@media (video-dynamic-range: high) {}",
        ];

        let fail = vec![
            reject(
                "@media screen and (min-width: 1000khz) {}",
                None,
                rejected_message("min-width", "1000khz"),
                (1, 31, 1, 38),
            ),
            reject(
                "@media screen and (width <= 1000khz) {}",
                None,
                rejected_message("width", "1000khz"),
                (1, 29, 1, 36),
            ),
            reject(
                "@media screen and (-webkit-width = 1000khz) {}",
                None,
                rejected_message("-webkit-width", "1000khz"),
                (1, 36, 1, 43),
            ),
            reject(
                "@media (-webkit-hover: -webkit-pointer) {}",
                None,
                rejected_message("-webkit-hover", "-webkit-pointer"),
                (1, 24, 1, 39),
            ),
            reject(
                "@media (color: 1.1) {}",
                None,
                rejected_message("color", "1.1"),
                (1, 16, 1, 19),
            ),
            reject(
                "@media (color: 1 / 1) {}",
                None,
                rejected_message("color", "1 / 1"),
                (1, 16, 1, 21),
            ),
            reject(
                "@media (hover: 15) {}",
                None,
                rejected_message("hover", "15"),
                (1, 16, 1, 18),
            ),
            reject(
                "@media (hover: /* a comment */15) {}",
                None,
                rejected_message("hover", "15"),
                (1, 31, 1, 33),
            ),
            reject(
                "@media (width: 15) {}",
                None,
                rejected_message("width", "15"),
                (1, 16, 1, 18),
            ),
            reject(
                "@media (hover: 10px) {}",
                None,
                rejected_message("hover", "10px"),
                (1, 16, 1, 20),
            ),
            reject(
                "@media (hover: sin(90deg)) {}",
                None,
                rejected_message("hover", "sin(90deg)"),
                (1, 16, 1, 26),
            ),
            reject_warnings(
                "@media (grid: 2) or (grid: -1) {}",
                None,
                vec![
                    (rejected_message("grid", "2"), (1, 15, 1, 16)),
                    (rejected_message("grid", "-1"), (1, 28, 1, 30)),
                ],
            ),
            reject_warnings(
                "@media (color: purple) and (hover: pointer) {}",
                None,
                vec![
                    (rejected_message("color", "purple"), (1, 16, 1, 22)),
                    (rejected_message("hover", "pointer"), (1, 36, 1, 43)),
                ],
            ),
        ];

        Tester::new(
            "media-feature-name-value-no-unknown",
            json!(true),
            &pass,
            &fail,
        )
        .test();
    }

    #[test]
    fn ignore_media_feature_name_values() {
        let pass = vec![
            "@media (color: --foo) {}",
            "@media (color-gamut: --bar-baz) {}",
        ];
        let fail = vec![reject(
            "@media (color: --baz) {}",
            None,
            rejected_message("color", "--baz"),
            (1, 16, 1, 21),
        )];

        Tester::new(
            "media-feature-name-value-no-unknown",
            json!([true, {
                "ignoreMediaFeatureNameValues": {
                    "/^color/": ["--foo", "/^--bar/"]
                }
            }]),
            &pass,
            &fail,
        )
        .test();
    }

    #[test]
    fn value_ignores_match_normalized_features_and_keywords() {
        let pass = vec![
            "@media (-moz-min-color: --FOO) and (COLOR-GAMUT: --BAR-baz) {}",
            "@media (forced-colors: active) and (forced-colors: none) {}",
            "@media (resolution: 0) and (width: 0.0) {}",
        ];
        let fail = vec![
            reject(
                "@media (color: --baz) {}",
                None,
                rejected_message("color", "--baz"),
                (1, 16, 1, 21),
            ),
            reject(
                "@media (1khz < width <= 2px) {}",
                None,
                rejected_message("width", "1khz"),
                (1, 9, 1, 13),
            ),
            reject_message(
                "@media (min-width: 10foo) {}",
                None,
                &rejected_message("min-width", "10foo"),
            ),
            reject_message(
                "@media (prefers-color-scheme: foo) {}",
                None,
                &rejected_message("prefers-color-scheme", "foo"),
            ),
            reject_message(
                "@media (orientation: sideways) {}",
                None,
                &rejected_message("orientation", "sideways"),
            ),
        ];

        Tester::new(
            "media-feature-name-value-no-unknown",
            json!([true, {
                "ignoreMediaFeatureNameValues": {
                    "color": ["--foo"],
                    "/^color/": ["/^--bar/"]
                }
            }]),
            &pass,
            &fail,
        )
        .test();
    }
}
