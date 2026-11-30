//! Specifies a list of disallowed media feature names (`media-feature-name-disallowed-list`).
//!

//! # Checked Constructs
//! 1. **`@media` preludes**:
//!    Inspects all media feature names inside `@media` (case-insensitive) at-rule
//!    preludes, including standard `(feature: value)` expressions, boolean `(feature)`
//!    contexts, and Media Queries Level 4 range syntax (`(20em < feature <= 50em)`).
//! 2. **Ignored constructs**:
//!    - Custom media queries starting with `--` (e.g., `@media (--wide-viewport)`),
//!      even if listed in the primary option (`isCustomMediaQuery`).
//!    - CSS comments inside `@media` preludes.
//!    - Function tokens such as `and(max-width: 640px)` (missing whitespace after `and`).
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
    /// Disallow configured media feature names in `@media` queries.
    ///
    /// Supply a string or array of strings as the primary option. Entries are
    /// case-sensitive literal names or `/regex/` patterns. Names are checked
    /// as written, including `min-`, `max-`, and vendor prefixes. Custom media
    /// names beginning with `--` are skipped. No rule-specific secondary options.
    ///
    /// With `["max-width"]`, `@media (max-width: 50em) {}` is reported and
    /// `@media (min-width: 50em) {}` passes.
    "media-feature-name-disallowed-list", restriction;
    #[derive(Debug, Default)]
    pub struct MediaFeatureNameDisallowedList {
        /// Configured matchers for disallowed media feature names.
        disallowed: Vec<OptionMatcher>,
    }
}

impl MediaFeatureNameDisallowedList {
    /// Creates a new rule instance from the primary configuration option.
    #[must_use]
    pub fn from_config(primary: &serde_json::Value) -> Self {
        Self {
            disallowed: parse_primary_option_matchers(primary),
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

impl Rule for MediaFeatureNameDisallowedList {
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
            if !options_matches(&self.disallowed, name) {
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
            "@media (min-width: 50em) { }",
            "@media (MaX-wIdTh: 50em) { }",
            "@media (MiN-wIdTh: 50em) { }",
            "@media (height <= 50em) { }",
            "@media (400px < height < 1000px) { }",
            "@media (--wide-viewport) { }",
            "@media (/* max-width: 50em */ min-width: 50em) { }",
            "@media (monochrome) { }",
        ];
        let fail = vec![
            reject(
                "@media (max-width: 50em) { }",
                None,
                rejected_message("max-width"),
                (1, 9, 1, 18),
            ),
            reject(
                "@media print and (max-width: 50em) { }",
                None,
                rejected_message("max-width"),
                (1, 19, 1, 28),
            ),
            reject(
                "@media print and (/* a comment */max-width: 50em) { }",
                None,
                rejected_message("max-width"),
                (1, 34, 1, 43),
            ),
            reject(
                "@media print and /* a comment */(max-width: 50em) { }",
                None,
                rejected_message("max-width"),
                (1, 34, 1, 43),
            ),
            reject(
                "@media handheld and (min-width: 20em), screen and (max-width: 20em) { }",
                None,
                rejected_message("max-width"),
                (1, 52, 1, 61),
            ),
            reject(
                "@media (my-width: 50em) { }",
                None,
                rejected_message("my-width"),
                (1, 9, 1, 17),
            ),
            reject(
                "@media (color) { }",
                None,
                rejected_message("color"),
                (1, 9, 1, 14),
            ),
            reject(
                "@media (width: 50em) { }",
                None,
                rejected_message("width"),
                (1, 9, 1, 14),
            ),
            reject(
                "@media (20em < width <= 50em) { }",
                None,
                rejected_message("width"),
                (1, 16, 1, 21),
            ),
            reject_warnings(
                "@media (10em < max-width <= 50em) and (width > 50em) { }",
                None,
                vec![
                    (rejected_message("max-width"), (1, 16, 1, 25)),
                    (rejected_message("width"), (1, 40, 1, 45)),
                ],
            ),
        ];
        Tester::new(
            "media-feature-name-disallowed-list",
            json!(["max-width", "--wide-viewport", "width", "/^my-/", "color"]),
            &pass,
            &fail,
        )
        .test();
    }

    #[test]
    fn regex_config() {
        let pass = vec!["@media (min-width: 50em) { }"];
        let fail = vec![
            reject(
                "@media (my-width: 50em) { }",
                None,
                rejected_message("my-width"),
                (1, 9, 1, 17),
            ),
            reject(
                "@media (my-width >= 50em) { }",
                None,
                rejected_message("my-width"),
                (1, 9, 1, 17),
            ),
            reject(
                "@media (10em < my-width <= 50em) { }",
                None,
                rejected_message("my-width"),
                (1, 16, 1, 24),
            ),
            reject(
                "@media (50em < my-width) { }",
                None,
                rejected_message("my-width"),
                (1, 16, 1, 24),
            ),
        ];
        Tester::new(
            "media-feature-name-disallowed-list",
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
            "media-feature-name-disallowed-list",
            json!(["feature-name"]),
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
            "media-feature-name-disallowed-list",
            json!(["feature-name", "width"]),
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
            "@supports (max-width: 50em) { }",
            "@container (max-width: 50em) { }",
            // `and(` without space is a function token, not a media feature.
            "@media only screen and(max-width: 640px) { }",
        ];
        let fail = vec![
            // Uppercase `@MEDIA`.
            reject(
                "@MEDIA (max-width: 50em) { }",
                None,
                rejected_message("max-width"),
                (1, 9, 1, 18),
            ),
            // Nested parentheses with a disallowed feature.
            reject(
                "@media ((max-width: 50em) and (min-width: 10em)) { }",
                None,
                rejected_message("max-width"),
                (1, 10, 1, 19),
            ),
        ];
        Tester::new(
            "media-feature-name-disallowed-list",
            json!("max-width"),
            &pass,
            &fail,
        )
        .test();

        // Case-insensitive regex flag `/i`.
        Tester::new(
            "media-feature-name-disallowed-list",
            json!("/^max-width$/i"),
            ["@media (min-width: 50em) { }"],
            &[reject(
                "@media (MaX-wIdTh: 50em) { }",
                None,
                rejected_message("MaX-wIdTh"),
                (1, 9, 1, 18),
            )],
        )
        .test();
    }
}
