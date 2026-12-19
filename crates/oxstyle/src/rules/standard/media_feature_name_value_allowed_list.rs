//! Specify a list of allowed media feature name and value pairs (`media-feature-name-value-allowed-list`).
//!
//!
//! # Checked Constructs
//!
//! 1. **Plain media features**: Checks the `<mf-value>` in `(feature: value)` inside `@media`
//!    preludes when the feature name matches a configured key.
//! 2. **Range media features**: Checks single-bound `(feature < value)` / `(value < feature)`
//!    and double-bound `(val1 < feature < val2)` range contexts.
//! 3. **Composite values**: Evaluates ratios (`16/9`, `16 / 9`) and functions (`calc(...)`) as a
//!    single media feature value span, matching `@csstools/media-query-list-parser`.
//! 4. **Ignored constructs**: Ignores boolean media features such as `@media (color)` (even when
//!    configured with an empty allowlist `[]`), invalid media queries, and non-`@media` at-rules.
use super::media_feature_name_no_unknown::for_each_media_feature;
use crate::{
    context::LintContext,
    utils::{OptionMatcher, at_rule_prelude_span, options_matches},
};
use oxc_css_parser::{
    Span,
    ast::{AtRule, Stylesheet},
};
crate::define_oxstyle_rule! {
    /// Specify a list of allowed media feature name and value pairs.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/media-feature-name-value-allowed-list>
    ///
    /// ### What it does
    ///
    /// The primary option is an object mapping feature names or `/regex/` keys
    /// to a value string or an array of value strings. Values can also be
    /// `/regex/` patterns. The first matching key wins, and literal matches
    /// are case-sensitive. Boolean features have no value to check, even with
    /// an empty allowlist. No rule-specific secondary options.
    ///
    /// ```css
    /// /* With `{"min-width": "768px"}`, this is reported: */
    /// @media (min-width: 1000px) {}
    /// ```
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to enforce a subset of values for a media feature as a convention. For
    /// example, allow only `48em` and `64em` for `min-width`, so that every query uses one of
    /// your breakpoints.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// @media screen and (min-width: 1000px) {}
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// @media screen and (min-width: 768px) {}
    /// ```
    "media-feature-name-value-allowed-list", restriction,
    short_description = "Specify a list of allowed media feature name and value pairs";
    #[derive(Debug, Default, Clone)]
    pub struct MediaFeatureNameValueAllowedList {
        /// Ordered list of `(feature_name_matcher, allowed_value_matchers)` pairs.
        entries: Vec<(OptionMatcher, Vec<OptionMatcher>)>,
    }
}
impl MediaFeatureNameValueAllowedList {
    /// Parses the primary configuration object mapping feature names to allowed values.
    #[must_use]
    pub fn from_config(primary: &serde_json::Value) -> Option<Self> {
        let object = primary.as_object()?;
        let mut entries = Vec::with_capacity(object.len());
        for (key, value) in object {
            let mut allowed = Vec::new();
            match value {
                serde_json::Value::String(s) => allowed.push(OptionMatcher::parse(s)),
                serde_json::Value::Array(items) => {
                    for item in items {
                        if let Some(s) = item.as_str() {
                            allowed.push(OptionMatcher::parse(s));
                        }
                    }
                }
                _ => return None,
            }
            entries.push((OptionMatcher::parse(key), allowed));
        }
        entries.sort_by_key(|(matcher, _)| matches!(matcher, OptionMatcher::Regex(_)));
        Some(Self { entries })
    }
    /// Checks a `@media` prelude span for disallowed media feature values.
    fn check_prelude(&self, prelude: Span, ctx: &mut LintContext<'_>) {
        if has_invalid_not_condition(ctx.slice(prelude)) {
            return;
        }
        for_each_media_feature(ctx.source, prelude, |name_tok, value_slices| {
            if let [left, right] = value_slices
                && let (Some(l_last), Some(r_first)) = (left.last(), right.first())
            {
                let op1 = &ctx.source[l_last.span.end as usize..name_tok.span.start as usize];
                let op2 = &ctx.source[name_tok.span.end as usize..r_first.span.start as usize];
                if (op1.contains('<') && op2.contains('>'))
                    || (op1.contains('>') && op2.contains('<'))
                {
                    return;
                }
            }
            let name = name_tok.raw;
            let Some((_, allowed)) = self
                .entries
                .iter()
                .find(|(matcher, _)| matcher.is_match(name))
            else {
                return;
            };
            for val_tokens in value_slices {
                let (Some(first), Some(last)) = (val_tokens.first(), val_tokens.last()) else {
                    continue;
                };
                let span = Span {
                    start: first.span.start,
                    end: last.span.end,
                };
                let value = ctx.slice(span);
                if options_matches(allowed, value) {
                    continue;
                }
                ctx.report(Self::NAME, span, rejected_message(name, value));
            }
        });
    }
}

/// Returns `true` if a `@media` prelude starts a `<media-condition>` with
/// `not <media-in-parens>` followed by `and` or `or` at the same level
/// (e.g. `@media not (min-width: 1000px) and (max-width: 2000px)`), which is
/// rejected as invalid by `@csstools/media-query-list-parser`.
#[must_use]
fn has_invalid_not_condition(prelude: &str) -> bool {
    let trimmed = prelude.trim();
    if trimmed.len() <= 3 || !trimmed[..3].eq_ignore_ascii_case("not") {
        return false;
    }
    let after_not = trimmed[3..].trim_start();
    if !after_not.starts_with('(') {
        return false;
    }
    let bytes = after_not.as_bytes();
    let mut depth = 0usize;
    let mut close_idx = None;
    for (i, &b) in bytes.iter().enumerate() {
        match b {
            b'(' => depth += 1,
            b')' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    close_idx = Some(i);
                    break;
                }
            }
            _ => {}
        }
    }
    let Some(end_paren) = close_idx else {
        return false;
    };
    let tail = after_not[end_paren + 1..].trim_start();
    !tail.is_empty() && !tail.starts_with(',')
}

/// Formats the diagnostic message when a media feature uses a disallowed value.
#[inline]
#[must_use]
pub fn rejected_message(name: &str, value: &str) -> String {
    format!("Disallowed value \"{value}\" for name \"{name}\"")
}
impl crate::rules::CssRule for MediaFeatureNameValueAllowedList {
    fn from_configuration(
        primary: Option<&serde_json::Value>,
        _secondary: Option<&serde_json::Value>,
    ) -> Option<Self> {
        let primary = primary?;
        MediaFeatureNameValueAllowedList::from_config(primary)
    }

    fn run_once<'a>(&self, ctx: &mut crate::lint::context::LintContext<'a>) {
        let stylesheet = ctx.stylesheet;
        self.check_stylesheet(stylesheet, ctx);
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

crate::impl_rule_runner!(MediaFeatureNameValueAllowedList, both = [AtRule]);

impl MediaFeatureNameValueAllowedList {
    fn check_stylesheet<'a>(&self, ast: &'a Stylesheet<'a>, ctx: &mut LintContext<'a>) {
        if !ast.statements.is_empty() {
            return;
        }
        let trimmed = ctx.source.trim_start();
        let lead = ctx.source.len() - trimmed.len();
        if trimmed.len() > 6 && trimmed[..6].eq_ignore_ascii_case("@media") {
            let start = (lead + 6) as u32;
            let end = ctx.source.len() as u32;
            if start < end {
                self.check_prelude(Span { start, end }, ctx);
            }
        }
    }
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
        self.check_prelude(prelude, ctx);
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
            "@media screen and (min-width: 768px) {}",
            "@media screen and  (   min-width  :   768px ) {}",
            "@media screen and (max-width: 1000px) {}",
            "@media screen and ( min-resolution :  2dpcm ) {}",
            "@media screen and (resolution: 10.1dpcm) {}",
            "@media screen and (-webkit-resolution: 10.1dpcm) {}",
            "@media (color) {}",
            "@media (update) {}",
            "@media (update /* pw:need */) {}",
            "@media screen and (min-width <= 768px) {}",
        ];
        let fail = vec![
            reject(
                "@media screen and (min-width: 1000px) {}",
                None,
                rejected_message("min-width", "1000px"),
                (1, 31, 1, 37),
            ),
            reject(
                "@media screen and (min-width: 768px) and (min-width: 1000px) {}",
                None,
                rejected_message("min-width", "1000px"),
                (1, 54, 1, 60),
            ),
            reject(
                "@media screen and (min-width: 768px)\nand (min-width: 1000px) {}",
                None,
                rejected_message("min-width", "1000px"),
                (2, 17, 2, 23),
            ),
            reject(
                "@media screen and (min-width: 768PX) {}",
                None,
                rejected_message("min-width", "768PX"),
                (1, 31, 1, 36),
            ),
            reject(
                "@media screen and (min-resolution:  2dpi) {}",
                None,
                rejected_message("min-resolution", "2dpi"),
                (1, 37, 1, 41),
            ),
            reject(
                "@media screen and (-webkit-min-resolution:  2dpi) {}",
                None,
                rejected_message("-webkit-min-resolution", "2dpi"),
                (1, 45, 1, 49),
            ),
            reject(
                "@media screen and (min-width > 500px) {}",
                None,
                rejected_message("min-width", "500px"),
                (1, 32, 1, 37),
            ),
            reject(
                "@media screen and (400px < min-width) {}",
                None,
                rejected_message("min-width", "400px"),
                (1, 20, 1, 25),
            ),
            reject_warnings(
                "@media (400px < min-width < 500px) and (min-width < 1200px)",
                None,
                vec![
                    (rejected_message("min-width", "400px"), (1, 9, 1, 14)),
                    (rejected_message("min-width", "500px"), (1, 29, 1, 34)),
                    (rejected_message("min-width", "1200px"), (1, 53, 1, 59)),
                ],
            ),
        ];
        Tester::new(
            "media-feature-name-value-allowed-list",
            json!([{
                "min-width": ["768px"],
                "/^(-webkit-)?min-resolution$/": "/dpcm$/",
                "color": [],
                "width": [],
            }]),
            &pass,
            &fail,
        )
        .test();
    }
    #[test]
    fn regex_feature_and_regex_value_array() {
        let pass = vec![
            "@media screen and (min-width: 768px) {}",
            "@media screen and ( min-resolution :  2dpcm ) {}",
            "@media screen and (resolution: 10.1dpcm) {}",
        ];
        let fail = vec![
            reject(
                "@media screen and (min-resolution:  2dpi) {}",
                None,
                rejected_message("min-resolution", "2dpi"),
                (1, 37, 1, 41),
            ),
            reject(
                "@media screen and (min-resolution >  2dpi) {}",
                None,
                rejected_message("min-resolution", "2dpi"),
                (1, 38, 1, 42),
            ),
        ];
        Tester::new(
            "media-feature-name-value-allowed-list",
            json!([{
                "/resolution/": ["/dpcm$/"],
            }]),
            &pass,
            &fail,
        )
        .test();
    }
    #[test]
    fn ratios_functions_and_edge_cases() {
        let pass = vec![
            "@media (aspect-ratio: 16/9) {}",
            "@media (aspect-ratio: 16 / 9) {}",
            "@media (min-width: calc(768px + 10px)) {}",
            "@MEDIA (min-width: 768px) {}",
            // Invalid media queries are ignored by @csstools/media-query-list-parser
            "@media (400px < min-width > 500px) {}",
            "@media not (min-width: 1000px) and (max-width: 2000px) {}",
            // Non-@media at-rules are ignored
            "@container (min-width: 1000px) {}",
            "@supports (min-width: 1000px) {}",
        ];
        let fail = vec![
            reject(
                "@media (aspect-ratio: 4/3) {}",
                None,
                rejected_message("aspect-ratio", "4/3"),
                (1, 23, 1, 26),
            ),
            reject(
                "@media (aspect-ratio: 4 / 3) {}",
                None,
                rejected_message("aspect-ratio", "4 / 3"),
                (1, 23, 1, 28),
            ),
            reject(
                "@media (min-width: calc(500px + 10px)) {}",
                None,
                rejected_message("min-width", "calc(500px + 10px)"),
                (1, 20, 1, 38),
            ),
            reject(
                "@media (width < 100px) {}",
                None,
                rejected_message("width", "100px"),
                (1, 17, 1, 22),
            ),
            reject(
                "@MEDIA /* привет */ (min-width: 1000px) {}",
                None,
                rejected_message("min-width", "1000px"),
                (1, 33, 1, 39),
            ),
        ];
        Tester::new(
            "media-feature-name-value-allowed-list",
            json!([{
                "min-width": ["768px", "calc(768px + 10px)"],
                "aspect-ratio": ["16/9", "16 / 9"],
                "width": [],
            }]),
            &pass,
            &fail,
        )
        .test();
    }
}
