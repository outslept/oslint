//! Specifies a list of allowed media feature names (`media-feature-name-allowed-list`).
//!

//! # Checked Constructs
//! 1. **`@media` preludes**:
//!    Inspects all media feature names inside `@media` (case-insensitive) at-rule
//!    preludes, including standard `(feature: value)` expressions, boolean `(feature)`
//!    contexts, and Media Queries Level 4 range syntax (`(feature <= 50em)`,
//!    `(10em < feature <= 50em)`).
//! 2. **Ignored constructs**:
//!    - Custom media queries starting with `--` (e.g., `@media (--wide-viewport)`).
//!    - CSS comments inside `@media` preludes.
//!    - Function tokens such as `and(min-width: 640px)` (missing whitespace after `and`).
//!    - Non-standard preprocessor media feature expressions using SCSS/Less variables,
//!      string concatenation, or interpolations (`$feature`, `#{$feature}`, `@feature`).

use oxc_css_parser::{Span, ast::AtRule};

use crate::{
    context::LintContext,
    rules::Rule,
    utils::{
        OptionMatcher, ValueTokenKind, at_rule_prelude_span, media_feature_names, options_matches,
        parse_primary_option_matchers, tokenize_value,
    },
};

crate::define_stx_lint! {
    /// Allow only configured media feature names in `@media` queries.
    ///
    /// Supply a string or array of strings as the primary option. Entries are
    /// case-sensitive literal names or `/regex/` patterns. Names are checked
    /// as written, including `min-`, `max-`, and vendor prefixes. Custom media
    /// names beginning with `--` are skipped. No rule-specific secondary options.
    ///
    /// With `["max-width"]`, `@media (max-width: 50em) {}` passes and
    /// `@media (min-width: 50em) {}` is reported.
    "media-feature-name-allowed-list", restriction;
    #[derive(Debug, Default)]
    pub struct MediaFeatureNameAllowedList {
        /// Configured matchers for allowed media feature names.
        allowed: Vec<OptionMatcher>,
    }
}

impl MediaFeatureNameAllowedList {
    /// Creates a new rule instance from the primary configuration option.
    #[must_use]
    pub fn from_config(primary: &serde_json::Value) -> Self {
        Self {
            allowed: parse_primary_option_matchers(primary),
        }
    }
}

/// Formats the diagnostic message for a disallowed media feature name.
#[inline]
#[must_use]
pub fn rejected_message(name: &str) -> String {
    format!("Disallowed media feature name \"{name}\"")
}

/// Collects media feature name byte ranges `(start, end)` within `params`,
/// including features nested inside parenthesized media conditions `((a) and (b))`.
fn collect_feature_names(params: &str) -> Vec<(usize, usize)> {
    let tokens = tokenize_value(
        params,
        Span {
            start: 0,
            end: params.len() as u32,
        },
    );
    let mut stack: Vec<(usize, bool, bool)> = Vec::new();
    let mut leaf_groups: Vec<(usize, usize)> = Vec::new();
    let mut had_nested = false;
    for tok in &tokens {
        match tok.kind {
            ValueTokenKind::Function => stack.push((tok.span.start as usize, false, false)),
            ValueTokenKind::Other if tok.raw == "(" => {
                if let Some(parent) = stack.last_mut()
                    && parent.1
                {
                    parent.2 = true;
                    had_nested = true;
                }
                stack.push((tok.span.start as usize, true, false));
            }
            ValueTokenKind::CloseParen => {
                if let Some((open_byte, is_plain, has_child_plain)) = stack.pop()
                    && is_plain
                    && !has_child_plain
                {
                    leaf_groups.push((open_byte, tok.span.end as usize));
                }
            }
            _ => {}
        }
    }
    if !had_nested {
        return media_feature_names(params);
    }
    let mut out = Vec::new();
    for (g_start, g_end) in leaf_groups {
        for (s, e) in media_feature_names(&params[g_start..g_end]) {
            out.push((g_start + s, g_start + e));
        }
    }
    out
}

impl Rule for MediaFeatureNameAllowedList {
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
        let params = ctx.slice(prelude);
        for (start, end) in collect_feature_names(params) {
            let name = &params[start..end];
            if options_matches(&self.allowed, name) {
                continue;
            }
            ctx.report(
                self.name(),
                Span {
                    start: prelude.start + start as u32,
                    end: prelude.start + end as u32,
                },
                rejected_message(name),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    #[test]
    fn default_config() {
        let pass = vec![
            "@media (max-width: 50em) { }",
            "@media (--wide-viewport) { }",
            "@media (/* min-width: 50em */ max-width: 50em) { }",
            "@media (max-width <= 50em) { }",
            "@media (400px < my-width < 1000px) { }",
            "@media (my-width: 50em) { }",
            "@media (my-max-width: 50em) { }",
            "@media print and (max-width: 50em) { }",
            "@media (color) { }",
            "@media only screen and(min-width: 640px) { }",
        ];
        let fail = vec![
            reject(
                "@media (MaX-wIdTh: 50em) { }",
                None,
                rejected_message("MaX-wIdTh"),
                (1, 9, 1, 18),
            ),
            reject(
                "@media (min-width: 50em) { }",
                None,
                rejected_message("min-width"),
                (1, 9, 1, 18),
            ),
            reject(
                "@media screen and (/* a comment */min-width: 50em) { }",
                None,
                rejected_message("min-width"),
                (1, 35, 1, 44),
            ),
            reject(
                "@media screen and /* a comment */(min-width: 50em) { }",
                None,
                rejected_message("min-width"),
                (1, 35, 1, 44),
            ),
            reject(
                "@media (-webkit-min-device-pixel-ratio: 2) { }",
                None,
                rejected_message("-webkit-min-device-pixel-ratio"),
                (1, 9, 1, 39),
            ),
            reject(
                "@media handheld and (max-width: 20em), screen and (min-width: 20em) { }",
                None,
                rejected_message("min-width"),
                (1, 52, 1, 61),
            ),
            reject(
                "@media (monochrome) { }",
                None,
                rejected_message("monochrome"),
                (1, 9, 1, 19),
            ),
            reject(
                "@media (width: 50em) { }",
                None,
                rejected_message("width"),
                (1, 9, 1, 14),
            ),
            reject(
                "@media (50em < width) { }",
                None,
                rejected_message("width"),
                (1, 16, 1, 21),
            ),
            reject(
                "@media (10em < width <= 50em) { }",
                None,
                rejected_message("width"),
                (1, 16, 1, 21),
            ),
            reject(
                "@media (max-width <= 50em) and (10em < min-width < 50em) { }",
                None,
                rejected_message("min-width"),
                (1, 40, 1, 49),
            ),
        ];
        Tester::new(
            "media-feature-name-allowed-list",
            json!(["max-width", "/^my-/", "color"]),
            &pass,
            &fail,
        )
        .test();
    }

    #[test]
    fn regex_config() {
        let pass = vec![
            "@media (my-width: 50em) { }",
            "@media (my-max-width: 50em) { }",
            "@media (my-width >= 50em) { }",
            "@media (10em < my-max-width <= 50em) { }",
        ];
        let fail = vec![reject(
            "@media (MaX-wIdTh: 50em) { }",
            None,
            rejected_message("MaX-wIdTh"),
            (1, 9, 1, 18),
        )];
        Tester::new(
            "media-feature-name-allowed-list",
            json!("/^my-/"),
            &pass,
            &fail,
        )
        .test();
    }

    #[test]
    fn less_syntax() {
        let pass = vec![
            "@media @feature-name and (orientation: landscape) { }",
            "@media @feature-name { }",
        ];
        Tester::new(
            "media-feature-name-allowed-list",
            json!(["max-width", "orientation"]),
            &pass,
            &[],
        )
        .with_custom_syntax("postcss-less")
        .test();
    }

    #[test]
    fn scss_syntax() {
        let pass = vec![
            "@media not all and ($feature-name) { }",
            "@media not all and ($FEATURE-NAME) { }",
            "@media not all and (#{feature-name}) { }",
            "@media not all and (#{FEATURE-NAME}) { }",
            "@media ($feature-name: $value) { }",
            "@media ($FEATURE-NAME: $value) { }",
            "@media (#{$feature-name}: $value) { }",
            "@media (#{$FEATURE-NAME}: $value) { }",
            "@media ('min-' + $width: $value) { }",
            "@media ('MIN-' + $WIDTH: $value) { }",
            "@media ($value + 'width': $value) { }",
            "@media ($VALUE + 'WIDTH': $value) { }",
            "@media (#{$width}: $value) { }",
            "@media (#{$WIDTH}: $value) { }",
            "@media #{$feature-name} { }",
        ];
        Tester::new(
            "media-feature-name-allowed-list",
            json!(["max-width"]),
            &pass,
            &[],
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }

    #[test]
    fn edge_cases() {
        let pass = vec![
            // Non-@media at-rules are ignored.
            "@supports (display: grid) { }",
            "@container (min-width: 50em) { }",
            // Nested parentheses with allowed features.
            "@media ((max-width: 100em) and (max-width: 50em)) { }",
        ];
        let fail = vec![
            // Uppercase `@MEDIA`.
            reject(
                "@MEDIA (min-width: 50em) { }",
                None,
                rejected_message("min-width"),
                (1, 9, 1, 18),
            ),
            // Nested parentheses with a disallowed feature.
            reject(
                "@media ((min-width: 50em) and (max-width: 100em)) { }",
                None,
                rejected_message("min-width"),
                (1, 10, 1, 19),
            ),
            // Multiple disallowed features in a single `@media` prelude.
            reject_warnings(
                "@media (min-width: 10em) and (height: 20em) { }",
                None,
                vec![
                    (rejected_message("min-width"), (1, 9, 1, 18)),
                    (rejected_message("height"), (1, 31, 1, 37)),
                ],
            ),
        ];
        Tester::new(
            "media-feature-name-allowed-list",
            json!("max-width"),
            &pass,
            &fail,
        )
        .test();

        // Case-insensitive regex flag `/i`.
        Tester::new(
            "media-feature-name-allowed-list",
            json!("/^max-width$/i"),
            ["@media (MaX-wIdTh: 50em) { }"],
            &[reject(
                "@media (min-width: 50em) { }",
                None,
                rejected_message("min-width"),
                (1, 9, 1, 18),
            )],
        )
        .test();
    }
}
