//! Specifies a list of allowed media feature name and unit pairs (`media-feature-name-unit-allowed-list`).
//!

//! # Checked Constructs
//! 1. **`@media` preludes**:
//!    Inspects dimension tokens inside plain `(feature: 50em)` and Media Queries
//!    Level 4 range (`(feature <= 50em)`, `(30em <= feature <= 50em)`) media features
//!    within `@media` (case-insensitive) at-rule preludes.
//! 2. **Matching semantics**:
//!    - Configuration keys are checked in insertion order; the first key matching
//!      the media feature name supplies the allowed unit list.
//!    - Units are compared case-insensitively, while diagnostics preserve the
//!      original spelling of both the unit and the media feature name.
//! 3. **Ignored constructs**:
//!    - Boolean media features (e.g., `@media (color)`) and unitless numeric or
//!      keyword values (e.g., `@media (grid: 0)`, `@media (video-dynamic-range: high)`).
//!    - Invalid media queries and CSS comments.

use oxc_css_parser::{Span, ast::AtRule};

use crate::{
    context::LintContext,
    utils::{OptionMatcher, at_rule_prelude_span, media_feature_groups},
};

crate::define_oxstyle_rule! {
    /// Restrict the units used with configured media features in `@media` queries.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/media-feature-name-unit-allowed-list>
    ///
    /// ### What it does
    ///
    /// The primary option is an object mapping feature names or `/regex/` keys
    /// to a unit string or an array of unit strings. The first matching key
    /// supplies the allowlist; literal names are case-sensitive, but units are
    /// compared case-insensitively. Only dimensions outside function arguments
    /// are checked; unitless values are not restricted. An empty list disallows
    /// all checked units for that feature. No rule-specific secondary options.
    ///
    /// With `{"width": "em"}`, `@media (20em <= width <= 50rem) {}` reports `50rem`.
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to enforce a subset of units for a media feature as a convention. For
    /// example, allow only `em` for `width`, so that breakpoints scale with your users'
    /// settings, as relative units in media queries are
    /// [based on the initial font size](https://drafts.csswg.org/mediaqueries-5/#units).
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// @media (width: 50rem) {}
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// @media (width: 50em) {}
    /// ```
    "media-feature-name-unit-allowed-list", restriction;
    #[derive(Debug, Default, Clone)]
    pub struct MediaFeatureNameUnitAllowedList {
        /// Ordered pairs of `(feature_name_matcher, allowed_lowercase_units)`.
        entries: Vec<(OptionMatcher, Vec<String>)>,
    }
}

impl MediaFeatureNameUnitAllowedList {
    /// Creates a new rule instance from the primary configuration object.
    #[must_use]
    pub fn from_config(primary: &serde_json::Value) -> Option<Self> {
        let object = primary.as_object()?;
        let mut entries = Vec::with_capacity(object.len());
        for (key, value) in object {
            let mut units = Vec::new();
            match value {
                serde_json::Value::String(s) => units.push(s.to_ascii_lowercase()),
                serde_json::Value::Array(items) => {
                    for item in items {
                        if let Some(s) = item.as_str() {
                            units.push(s.to_ascii_lowercase());
                        }
                    }
                }
                _ => {}
            }
            entries.push((OptionMatcher::parse(key), units));
        }
        entries.sort_by_key(|(matcher, _)| matches!(matcher, OptionMatcher::Regex(_)));
        Some(Self { entries })
    }
}

/// Formats the diagnostic message for a disallowed unit on a media feature name.
#[inline]
#[must_use]
pub fn rejected_message(unit: &str, name: &str) -> String {
    format!("Disallowed unit \"{unit}\" for name \"{name}\"")
}

impl crate::rules::CssRule for MediaFeatureNameUnitAllowedList {
    fn from_configuration(
        primary: Option<&serde_json::Value>,
        _secondary: Option<&serde_json::Value>,
    ) -> Option<Self> {
        let primary = primary?;
        MediaFeatureNameUnitAllowedList::from_config(primary)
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

crate::impl_rule_runner!(MediaFeatureNameUnitAllowedList, run = [AtRule]);

impl MediaFeatureNameUnitAllowedList {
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
        for group in media_feature_groups(params) {
            let name = &params[group.name_start..group.name_end];
            let mut units = None;
            for (matcher, value) in &self.entries {
                if matcher.is_match(name) {
                    units = Some(value);
                    break;
                }
            }
            let Some(units) = units else {
                continue;
            };
            for (start, end, unit_start) in group.dimensions {
                let unit = &params[unit_start..end];
                if units.iter().any(|u| u.eq_ignore_ascii_case(unit)) {
                    continue;
                }
                ctx.report(
                    Self::NAME,
                    Span {
                        start: prelude.start + start as u32,
                        end: prelude.start + end as u32,
                    },
                    rejected_message(unit, name),
                );
            }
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
            "@media (width: 50em) {}",
            "@media (width <= 50em) {}",
            "@media (min-width: 50rem) {}",
            "@media (max-width: 50rem) {}",
            "@media (30em <= width <= 50em) {}",
            "@media print and (width: 50em) {}",
            "@media (height: 50rem) {}",
            "@media (min-height: 50rem) {}",
            "@media (max-height: 50rem) {}",
            "@media (30rem <= height <= 50rem) {}",
        ];
        let fail = vec![
            reject(
                "@media (width: 50rem) {}",
                None,
                rejected_message("rem", "width"),
                (1, 16, 1, 21),
            ),
            reject(
                "@media (width <= 50rem) {}",
                None,
                rejected_message("rem", "width"),
                (1, 18, 1, 23),
            ),
            reject_warnings(
                "@media (30rem <= width <= 50rem)  {}",
                None,
                vec![
                    (rejected_message("rem", "width"), (1, 9, 1, 14)),
                    (rejected_message("rem", "width"), (1, 27, 1, 32)),
                ],
            ),
            reject(
                "@media (width: 1000px) {}",
                None,
                rejected_message("px", "width"),
                (1, 16, 1, 22),
            ),
            reject(
                "@media (height: 1000px) {}",
                None,
                rejected_message("px", "height"),
                (1, 17, 1, 23),
            ),
            reject(
                "@media (height <= 1000px) {}",
                None,
                rejected_message("px", "height"),
                (1, 19, 1, 25),
            ),
            reject_warnings(
                "@media (100px <= height <= 1000px)  {}",
                None,
                vec![
                    (rejected_message("px", "height"), (1, 9, 1, 14)),
                    (rejected_message("px", "height"), (1, 28, 1, 34)),
                ],
            ),
            reject(
                "@media (min-height: 1000px) {}",
                None,
                rejected_message("px", "min-height"),
                (1, 21, 1, 27),
            ),
            reject(
                "@media (max-height: 1000px) {}",
                None,
                rejected_message("px", "max-height"),
                (1, 21, 1, 27),
            ),
        ];
        Tester::new(
            "media-feature-name-unit-allowed-list",
            json!({"width": "em", "/height/": ["em", "rem"]}),
            &pass,
            &fail,
        )
        .test();
    }

    #[test]
    fn unitless_values() {
        let pass = vec![
            "@media (prefers-reduced-motion) {}",
            "@media (color) {}",
            "@media (grid: 0) {}",
            "@media (video-dynamic-range: high) {}",
        ];
        Tester::new(
            "media-feature-name-unit-allowed-list",
            json!({"grid": [], "prefers-reduced-motion": [], "video-dynamic-range": []}),
            &pass,
            [],
        )
        .test();
    }

    #[test]
    fn edge_cases() {
        let pass = vec![
            // Case-insensitive unit comparison.
            "@media (width: 50EM) {}",
            // Literal feature key is case-sensitive, so `WIDTH` is not matched by `"width"`.
            "@media (WIDTH: 50rem) {}",
            // Comments inside prelude are ignored.
            "@media (/* width: 50rem */ width: 50em) {}",
            // Non-@media at-rules are ignored.
            "@container (width: 50rem) {}",
        ];
        let fail = vec![
            // Uppercase `@MEDIA` and uppercase unit preserved in diagnostic message.
            reject(
                "@MEDIA (width: 50REM) {}",
                None,
                rejected_message("REM", "width"),
                (1, 16, 1, 21),
            ),
            // Reversed single-comparison range.
            reject(
                "@media (50rem >= width) {}",
                None,
                rejected_message("rem", "width"),
                (1, 9, 1, 14),
            ),
            // Empty unit list disallows all units for that feature.
            reject(
                "@media (resolution: 2dppx) {}",
                None,
                rejected_message("dppx", "resolution"),
                (1, 21, 1, 26),
            ),
        ];
        Tester::new(
            "media-feature-name-unit-allowed-list",
            json!({"width": "em", "resolution": []}),
            &pass,
            &fail,
        )
        .test();

        // First matching key in the configuration object takes precedence.
        Tester::new(
            "media-feature-name-unit-allowed-list",
            json!({"min-width": "em", "/width/": "px"}),
            ["@media (min-width: 50em) {}", "@media (max-width: 50px) {}"],
            &[reject(
                "@media (min-width: 50px) {}",
                None,
                rejected_message("px", "min-width"),
                (1, 20, 1, 24),
            )],
        )
        .test();
    }
}
