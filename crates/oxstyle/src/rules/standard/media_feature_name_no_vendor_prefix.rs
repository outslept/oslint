//! Disallows vendor prefixes for media feature names (`media-feature-name-no-vendor-prefix`).
//!

//! # Checked Constructs
//! 1. **`@media` preludes**:
//!    Scans `@media` (case-insensitive) at-rule preludes for Autoprefixer-recognized
//!    vendor-prefixed `device-pixel-ratio` media feature names:
//!    - `-webkit-device-pixel-ratio`, `-webkit-min-device-pixel-ratio`, `-webkit-max-device-pixel-ratio`
//!    - `-o-device-pixel-ratio`, `-o-min-device-pixel-ratio`, `-o-max-device-pixel-ratio`
//!    - `-moz-device-pixel-ratio`, `min--moz-device-pixel-ratio`, `max--moz-device-pixel-ratio`
//! 2. **Autofix behavior**:
//!    Removes the `-webkit-`, `-moz-`, or `-o-` vendor prefix from each matched
//!    media feature name while preserving the casing of the remaining identifier.

use std::sync::OnceLock;

use crate::{
    context::LintContext,
    diagnostic::Fix,
    utils::{OptionMatcher, at_rule_prelude_span, options_matches, parse_option_matchers},
};
use oxc_css_parser::{Span, ast::AtRule};
use regex::Regex;
use serde_json::{Map, Value};

crate::define_oxstyle_rule! {
    /// Disallow legacy vendor-prefixed device pixel ratio features in `@media`.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/media-feature-name-no-vendor-prefix>
    ///
    /// ### What it does
    ///
    /// Enable with `true`. `ignoreMediaFeatureNames` accepts a name or array
    /// of names and `/regex/` patterns matched against the original spelling.
    /// Only recognized Mozilla, Opera, and WebKit device pixel ratio variants
    /// are checked. The fix strips the vendor prefix from the first occurrence
    /// of each matched spelling; it does not convert the feature to `resolution`.
    ///
    /// Example: `@media (-webkit-min-device-pixel-ratio: 1) {}` is fixed to
    /// `@media (min-device-pixel-ratio: 1) {}`.
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to enforce a convention. For example, leave prefixing to a tool such as
    /// Autoprefixer, so that your styles only have the prefixes your browsers need.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// @media (-webkit-min-device-pixel-ratio: 1) {}
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// @media (min-resolution: 96dpi) {}
    /// ```
    "media-feature-name-no-vendor-prefix", style, fix = fix;
        #[derive(Debug, Clone)]
    pub struct MediaFeatureNameNoVendorPrefix {
        /// Configured matchers from `ignoreMediaFeatureNames`.
        ignore_media_feature_names: Vec<OptionMatcher>,
    }
}

/// Diagnostic message reported for a vendor-prefixed media feature name.
const REJECTED_MESSAGE: &str = "Vendor-prefixed media feature name";

impl MediaFeatureNameNoVendorPrefix {
    /// Creates a new rule instance from secondary options.
    #[must_use]
    pub fn from_secondary(secondary: Option<&Map<String, Value>>) -> Self {
        Self {
            ignore_media_feature_names: parse_option_matchers(secondary, "ignoreMediaFeatureNames"),
        }
    }
}

/// Returns the regex matching all Autoprefixer-recognized vendor-prefixed
/// `device-pixel-ratio` media feature names.
fn features() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(concat!(
            "(?i)-webkit-device-pixel-ratio|-webkit-min-device-pixel-ratio",
            "|-webkit-max-device-pixel-ratio|-o-device-pixel-ratio|-o-min-device-pixel-ratio",
            "|-o-max-device-pixel-ratio|min--moz-device-pixel-ratio",
            "|max--moz-device-pixel-ratio|-moz-device-pixel-ratio",
        ))
        .unwrap()
    })
}

/// Returns the regex matching the `-moz-`, `-o-`, or `-webkit-` vendor prefix.
fn prefix() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new("(?i)-moz-|-o-|-webkit-").unwrap())
}

impl crate::rules::CssRule for MediaFeatureNameNoVendorPrefix {
    fn from_configuration(
        _primary: Option<&serde_json::Value>,
        secondary: Option<&serde_json::Value>,
    ) -> Option<Self> {
        let secondary_map = secondary.and_then(serde_json::Value::as_object);
        Some(MediaFeatureNameNoVendorPrefix::from_secondary(
            secondary_map,
        ))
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

crate::impl_rule_runner!(MediaFeatureNameNoVendorPrefix, run = [AtRule]);

impl MediaFeatureNameNoVendorPrefix {
    fn check_at_rule<'a>(&self, at_rule: &'a AtRule<'a>, ctx: &mut LintContext<'a>) {
        if !at_rule
            .name
            .span
            .slice(ctx.source)
            .eq_ignore_ascii_case("media")
        {
            return;
        }
        let Some(params_span) = at_rule_prelude_span(ctx.source, at_rule) else {
            return;
        };
        let params = ctx.slice(params_span);
        if !params.to_ascii_lowercase().contains("device-pixel-ratio") {
            return;
        }
        let node = ctx.slice_range(at_rule.span.start, at_rule.span.end);
        for found in features().find_iter(params) {
            let matched = found.as_str();
            if options_matches(&self.ignore_media_feature_names, matched) {
                continue;
            }
            // Like upstream (`atRule.toString().indexOf(match)`), the diagnostic span
            // points to the first occurrence of `matched` in the at-rule text.
            let span = node
                .find(matched)
                .map(|i| Span {
                    start: at_rule.span.start + i as u32,
                    end: at_rule.span.start + (i + matched.len()) as u32,
                })
                .unwrap_or(at_rule.span);

            let fix = prefix().find(matched).map(|p| {
                let start = params_span.start + (found.start() + p.start()) as u32;
                let end = params_span.start + (found.start() + p.end()) as u32;
                Fix::single(Span { start, end }, String::new()).with_node(at_rule.span)
            });
            ctx.report_with_fix(Self::NAME, span, REJECTED_MESSAGE, fix);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::REJECTED_MESSAGE;
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    const RULE: &str = "media-feature-name-no-vendor-prefix";

    #[test]
    fn stylelint_default_config() {
        let pass = vec![
            "@media (device-pixel-ratio: 2) {}",
            "@media (min-device-pixel-ratio: 2) {}",
            "@media (max-device-pixel-ratio: 2) {}",
            "@media (resolution > 100dpi) {}",
        ];
        let fail = vec![
            reject(
                "@media (-webkit-device-pixel-ratio: 1) {}",
                "@media (device-pixel-ratio: 1) {}",
                REJECTED_MESSAGE,
                (1, 9, 1, 35),
            )
            .with_edit_info(0, (8, 16, "")),
            reject(
                "@media (-wEbKiT-dEvIcE-pIxEl-rAtIo: 1) {}",
                "@media (dEvIcE-pIxEl-rAtIo: 1) {}",
                REJECTED_MESSAGE,
                (1, 9, 1, 35),
            )
            .with_edit_info(0, (8, 16, "")),
            reject(
                "@media (-WEBKIT-DEVICE-PIXEL-RATIO: 1) {}",
                "@media (DEVICE-PIXEL-RATIO: 1) {}",
                REJECTED_MESSAGE,
                (1, 9, 1, 35),
            )
            .with_edit_info(0, (8, 16, "")),
            reject(
                "@media (/* a comment */-webkit-min-device-pixel-ratio: 1) {}",
                "@media (/* a comment */min-device-pixel-ratio: 1) {}",
                REJECTED_MESSAGE,
                (1, 24, 1, 54),
            )
            .with_edit_info(0, (23, 31, "")),
            reject(
                "@media /* a comment */(-webkit-min-device-pixel-ratio: 1) {}",
                "@media /* a comment */(min-device-pixel-ratio: 1) {}",
                REJECTED_MESSAGE,
                (1, 24, 1, 54),
            )
            .with_edit_info(0, (23, 31, "")),
            reject_warnings(
                "@media\n\t(min--moz-device-pixel-ratio: 1),\n\t(-o-max-device-pixel-ratio: 1) {}",
                "@media\n\t(min-device-pixel-ratio: 1),\n\t(max-device-pixel-ratio: 1) {}",
                vec![
                    (REJECTED_MESSAGE.to_string(), (2, 3, 2, 30)),
                    (REJECTED_MESSAGE.to_string(), (3, 3, 3, 28)),
                ],
            )
            .with_edit_info(0, (12, 17, ""))
            .with_edit_info(1, (42, 45, "")),
            reject(
                "@media (-o-device-pixel-ratio > 1) {}",
                "@media (device-pixel-ratio > 1) {}",
                REJECTED_MESSAGE,
                (1, 9, 1, 30),
            )
            .with_edit_info(0, (8, 11, "")),
            reject(
                "@media (1 < -moz-device-pixel-ratio < 2) {}",
                "@media (1 < device-pixel-ratio < 2) {}",
                REJECTED_MESSAGE,
                (1, 13, 1, 36),
            )
            .with_edit_info(0, (12, 17, "")),
        ];
        Tester::new(RULE, json!(true), &pass, &fail)
            .with_fix(true)
            .test();
    }

    #[test]
    fn stylelint_ignore_media_feature_names() {
        let pass = vec![
            "@media (-webkit-device-pixel-ratio: 1) {}",
            "@media (-o-device-pixel-ratio: 1) {}",
            "@media (-o-max-device-pixel-ratio: 1) {}",
            "@media (MAX--MOZ-device-pixel-ratio: 1) {}",
            "@media (max--moz-device-pixel-ratio: 1) {}",
        ];
        let fail = vec![
            reject(
                "@media (-webkit-min-device-pixel-ratio: 1) {}",
                "@media (min-device-pixel-ratio: 1) {}",
                REJECTED_MESSAGE,
                (1, 9, 1, 39),
            )
            .with_edit_info(0, (8, 16, "")),
            reject(
                "@media (-WEBKIT-DEVICE-PIXEL-RATIO: 1) {}",
                "@media (DEVICE-PIXEL-RATIO: 1) {}",
                REJECTED_MESSAGE,
                (1, 9, 1, 35),
            )
            .with_edit_info(0, (8, 16, "")),
        ];
        Tester::new(
            RULE,
            json!([
                true,
                {
                    "ignoreMediaFeatureNames": [
                        "-webkit-device-pixel-ratio",
                        "/^-o-/",
                        "/max--moz/i"
                    ]
                }
            ]),
            &pass,
            &fail,
        )
        .with_fix(true)
        .test();
    }

    #[test]
    fn stylelint_ignore_media_feature_names_regex() {
        let pass = vec!["@media (min--moz-device-pixel-ratio: 1) {}"];
        let fail = vec![
            reject(
                "@media (-webkit-min-device-pixel-ratio: 1) {}",
                "@media (min-device-pixel-ratio: 1) {}",
                REJECTED_MESSAGE,
                (1, 9, 1, 39),
            )
            .with_edit_info(0, (8, 16, "")),
        ];
        Tester::new(
            RULE,
            json!([true, { "ignoreMediaFeatureNames": ["/^min--moz/"] }]),
            &pass,
            &fail,
        )
        .with_fix(true)
        .test();
    }

    #[test]
    fn edge_cases() {
        let fail = vec![
            reject(
                "@media (/* a comment */MIN--moz-device-pixel-ratio: 1) {}",
                "@media (/* a comment */MIN-device-pixel-ratio: 1) {}",
                REJECTED_MESSAGE,
                (1, 24, 1, 51),
            )
            .with_edit_info(0, (27, 32, "")),
            reject_warnings(
                "@MEDIA (-webkit-min-device-pixel-ratio: 1), (-webkit-min-device-pixel-ratio: 2) {}",
                "@MEDIA (min-device-pixel-ratio: 1), (min-device-pixel-ratio: 2) {}",
                vec![
                    (REJECTED_MESSAGE.to_string(), (1, 9, 1, 39)),
                    (REJECTED_MESSAGE.to_string(), (1, 9, 1, 39)),
                ],
            ),
        ];
        Tester::new(RULE, json!(true), [], &fail)
            .with_fix(true)
            .test();
    }
}
