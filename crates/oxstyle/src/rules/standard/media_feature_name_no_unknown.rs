//! Disallows unknown media feature names (`media-feature-name-no-unknown`).
//!

//! # Checked Constructs
//! 1. **`@media` preludes**:
//!    Inspects media feature names inside `@media` (case-insensitive) at-rule
//!    preludes across boolean `(feature)`, plain `(feature: value)`, and Media
//!    Queries Level 4 range (`(width < 100px)`, `(10px >= width <= 100px)`) contexts.
//! 2. **Known and exempt names**:
//!    - Standard CSS media feature names in [`MEDIA_FEATURE_NAMES`] (matched
//!      case-insensitively).
//!    - Vendor-prefixed media feature names (e.g., `-webkit-min-device-pixel-ratio`).
//!    - Custom media queries starting with `--` (e.g., `--viewport-medium`).
//!    - Preprocessor variables and interpolations in feature name position
//!      (e.g., `$feature`, `#{$feature}`, `@feature`), while still validating
//!      standard identifiers compared against preprocessor variables
//!      (e.g., `($tablet = unknown)` or `(@mobile <= unknown < @tablet)`).

use crate::{
    context::LintContext,
    utils::{
        MEDIA_FEATURE_NAMES, OptionMatcher, ValueToken, ValueTokenKind, at_rule_prelude_span,
        in_set_ignore_case, options_matches, parse_option_matchers, tokenize_value, vendor_prefix,
    },
};
use oxc_css_parser::{Span, ast::AtRule};
use serde_json::{Map, Value};

crate::define_oxstyle_rule! {
    /// Disallow unknown media feature names in `@media` queries.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/media-feature-name-no-unknown>
    ///
    /// ### What it does
    ///
    /// Enable with `true`. `ignoreMediaFeatureNames` accepts a name or array
    /// of names and `/regex/` patterns matched against the original spelling.
    /// Built-in names are recognized case-insensitively. Vendor-prefixed
    /// features and custom media names beginning with `--` are skipped.
    ///
    /// Example: `@media (10em < unknown <= 50em) {}` is reported.
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to avoid mistyped media feature names, e.g. `min-widht`. Browsers
    /// [evaluate the query to `unknown`](https://drafts.csswg.org/mediaqueries-5/#error-handling),
    /// so its block never applies.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// @media screen and (unknown) {}
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// @media all and (monochrome) {}
    /// ```
    "media-feature-name-no-unknown", correctness, recommended = true;
        #[derive(Debug, Clone)]
    pub struct MediaFeatureNameNoUnknown {
        /// Configured matchers from `ignoreMediaFeatureNames`.
        ignore: Vec<OptionMatcher>,
    }
}

/// Formats the diagnostic message for an unknown media feature name.
#[inline]
#[must_use]
fn rejected_message(name: &str) -> String {
    format!("Unknown media feature name \"{name}\"")
}

impl MediaFeatureNameNoUnknown {
    /// Creates a new rule instance from secondary options.
    #[must_use]
    pub fn new(secondary: Option<&Map<String, Value>>) -> Self {
        Self {
            ignore: parse_option_matchers(secondary, "ignoreMediaFeatureNames"),
        }
    }
}

impl crate::rules::CssRule for MediaFeatureNameNoUnknown {
    fn from_configuration(
        _primary: Option<&serde_json::Value>,
        secondary: Option<&serde_json::Value>,
    ) -> Option<Self> {
        let secondary_map = secondary.and_then(serde_json::Value::as_object);
        Some(MediaFeatureNameNoUnknown::new(secondary_map))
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

crate::impl_rule_runner!(MediaFeatureNameNoUnknown, run = [AtRule]);

impl MediaFeatureNameNoUnknown {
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
        for_each_media_feature(ctx.source, prelude, |name, _| {
            let raw = name.raw;
            if !raw.starts_with("--")
                && vendor_prefix(raw).is_none()
                && !in_set_ignore_case(MEDIA_FEATURE_NAMES, raw)
                && !options_matches(&self.ignore, raw)
            {
                ctx.report(Self::NAME, name.span, rejected_message(raw));
            }
        });
    }
}

/// Walks each media feature in a `@media` prelude, invoking `visit` with the feature
/// name token and its associated value token slices (0 slices for boolean context,
/// 1 for plain or single-comparison range, 2 for double-comparison range).
pub(super) fn for_each_media_feature<'a>(
    source: &'a str,
    prelude: Span,
    mut visit: impl FnMut(&ValueToken<'a>, &[&[ValueToken<'a>]]),
) {
    let tokens = tokenize_value(source, prelude);
    let mut closes = vec![None; tokens.len()];
    let mut stack = Vec::new();
    for (i, token) in tokens.iter().enumerate() {
        match token.raw {
            "(" | "[" | "{" => stack.push((i, token.raw)),
            ")" | "]" | "}" => {
                let open = match token.raw {
                    ")" => "(",
                    "]" => "[",
                    _ => "{",
                };
                if stack.last().is_some_and(|&(_, kind)| kind == open) {
                    let (start, _) = stack.pop().unwrap();
                    closes[start] = Some(i);
                }
            }
            _ if token.kind == ValueTokenKind::Function => stack.push((i, "(")),
            _ => {}
        }
    }
    let mut components = Vec::new();
    let mut i = 0;
    while let Some(token) = tokens.get(i) {
        let Some(close) = closes[i] else {
            i += 1;
            continue;
        };
        if token.raw != "(" {
            i = close + 1;
            continue;
        }
        if tokens[i + 1].raw == "(" || tokens[i + 1].raw.eq_ignore_ascii_case("not") {
            i += 1;
            continue;
        }
        components.clear();
        i += 1;
        while i < close {
            let mut component = tokens[i];
            if let Some(end) = closes[i] {
                i = end;
                component.span.end = tokens[end].span.end;
            }
            components.push(component);
            i += 1;
        }
        visit_feature(&components, &mut visit);
        i = close + 1;
    }
}

/// Returns the single identifier token if `tokens` represents a valid CSS media
/// feature name (excluding preprocessor variables and media query keywords).
#[inline]
#[must_use]
fn feature_name<'t, 'a>(tokens: &'t [ValueToken<'a>]) -> Option<&'t ValueToken<'a>> {
    let [token] = tokens else { return None };
    (token.kind == ValueTokenKind::Ident
        && !token.raw.starts_with(['$', '@'])
        && !["not", "only", "and", "or"]
            .iter()
            .any(|k| token.raw.eq_ignore_ascii_case(k)))
    .then_some(token)
}

/// Parses the top-level tokens inside a media feature parenthesized block and
/// dispatches the feature name and value slices to `visit`.
fn visit_feature<'a>(
    tokens: &[ValueToken<'a>],
    visit: &mut impl FnMut(&ValueToken<'a>, &[&[ValueToken<'a>]]),
) {
    let mut operands = Vec::new();
    let mut start = 0;
    let mut i = 0;
    let end = tokens.len();
    while i < end {
        let token = &tokens[i];
        if token.kind == ValueTokenKind::Colon && operands.is_empty() {
            if let Some(name) = feature_name(&tokens[start..i]) {
                visit(name, &[&tokens[i + 1..end]]);
            }
            return;
        }
        if matches!(token.raw, "<" | ">" | "=") {
            if i == start || operands.len() == 2 {
                return;
            }
            operands.push(&tokens[start..i]);
            if token.raw != "="
                && i + 1 < end
                && tokens[i + 1].raw == "="
                && token.span.end == tokens[i + 1].span.start
            {
                i += 1;
            }
            start = i + 1;
        }
        i += 1;
    }
    if start == end {
        return;
    }
    let last = &tokens[start..end];
    match operands.as_slice() {
        [] => {
            if let Some(name) = feature_name(last) {
                visit(name, &[]);
            }
        }
        [first] => {
            if let Some(name) = feature_name(first) {
                visit(name, &[last]);
            } else if let Some(name) = feature_name(last) {
                visit(name, &[first]);
            }
        }
        [first, middle] => {
            if let Some(name) = feature_name(middle) {
                visit(name, &[first, last]);
            }
        }
        _ => unreachable!(),
    }
}

#[cfg(test)]
mod tests {
    use super::rejected_message;
    use crate::tester::{Tester, reject};
    use serde_json::json;

    const RULE: &str = "media-feature-name-no-unknown";

    #[test]
    fn stylelint_default_config() {
        let pass = vec![
            "@media all and (monochrome) { }",
            "@media all and (MONOCHROME) { }",
            "@media (min-width: 700px) { }",
            "@media (MIN-WIDTH: 700px) { }",
            "@media (width < 100px) { }",
            "@media (width = 100px) { }",
            "@media (width <= 100px) { }",
            "@media (10px >= width <= 100px) { }",
            "@media (min-width: 700px) and (orientation: landscape) { }",
            "@media (MIN-WIDTH: 700px) and (ORIENTATION: landscape) { }",
            "@media (-webkit-min-device-pixel-ratio: 2) { }",
            "@media (--viewport-medium) { }",
            "@media (forced-colors: active) { }",
            "@media not (width) { }",
            "@media (not (width)) { }",
            "@media (width) or (height) { }",
            "@media ((width) or (height)) { }",
            "@media () { }",
            "@media (grid: 1) {}",
            "@media (environment-blending: additive) {}",
            "@media (nav-controls: none) {}",
            "@media (prefers-reduced-data: reduce) {}",
            "@media (video-color-gamut: p3) {}",
        ];
        let fail = vec![
            reject(
                "@media screen and (unknown) { }",
                None,
                rejected_message("unknown"),
                (1, 20, 1, 27),
            ),
            reject(
                "@media screen and (/* a comment */unknown) { }",
                None,
                rejected_message("unknown"),
                (1, 35, 1, 42),
            ),
            reject(
                "@media screen and /* a comment */(unknown) { }",
                None,
                rejected_message("unknown"),
                (1, 35, 1, 42),
            ),
            reject(
                "@media screen and (UNKNOWN) { }",
                None,
                rejected_message("UNKNOWN"),
                (1, 20, 1, 27),
            ),
            reject(
                "@media screen and (unknown: 2) { }",
                None,
                rejected_message("unknown"),
                (1, 20, 1, 27),
            ),
            reject(
                "@media screen and (UNKNOWN: 2) { }",
                None,
                rejected_message("UNKNOWN"),
                (1, 20, 1, 27),
            ),
            reject(
                "@media (min-width: 700px) and (unknown: landscape) { }",
                None,
                rejected_message("unknown"),
                (1, 32, 1, 39),
            ),
            reject(
                "@media (min-width: 700px) and (UNKNOWN: landscape) { }",
                None,
                rejected_message("UNKNOWN"),
                (1, 32, 1, 39),
            ),
            reject(
                "@media (UNKNOWN >= 50em) { }",
                None,
                rejected_message("UNKNOWN"),
                (1, 9, 1, 16),
            ),
            reject(
                "@media (10em < unknown <= 50em) { }",
                None,
                rejected_message("unknown"),
                (1, 16, 1, 23),
            ),
            reject(
                "@media (10em < width < 50em) and (50em < unknown) { }",
                None,
                rejected_message("unknown"),
                (1, 42, 1, 49),
            ),
            reject(
                "@media (min-grid: 1) { }",
                None,
                rejected_message("min-grid"),
                (1, 9, 1, 17),
            ),
        ];
        Tester::new(RULE, json!(true), &pass, &fail).test();
    }

    #[test]
    fn stylelint_less_syntax() {
        let pass = vec![
            "@media (min-width: @tablet) { }",
            "@media (@feature: @tablet) { }",
            "@media (@feature: 100px) { }",
            "@media (@feature = @tablet) { }",
            "@media (@feature = 100px) { }",
            "@media (@feature < @tablet) { }",
            "@media (@mobile < @feature < @tablet) { }",
            "@media (10px < @feature < 100px) { }",
            "@media @smartphones and (orientation: landscape) { }",
            "@media @smartphones { }",
            "@media (@smartphones) { }",
        ];
        let fail = vec![
            reject(
                "@media (unknown: @tablet) { }",
                None,
                rejected_message("unknown"),
                (1, 9, 1, 16),
            ),
            reject(
                "@media (unknown < @tablet) { }",
                None,
                rejected_message("unknown"),
                (1, 9, 1, 16),
            ),
            reject(
                "@media (unknown = @tablet) { }",
                None,
                rejected_message("unknown"),
                (1, 9, 1, 16),
            ),
            reject(
                "@media (@tablet = unknown) { }",
                None,
                rejected_message("unknown"),
                (1, 19, 1, 26),
            ),
            reject(
                "@media (@mobile <= unknown < @tablet) { }",
                None,
                rejected_message("unknown"),
                (1, 20, 1, 27),
            ),
        ];
        Tester::new(RULE, json!(true), &pass, &fail)
            .with_custom_syntax("postcss-less")
            .test();
    }

    #[test]
    fn stylelint_scss_syntax() {
        let pass = vec![
            "@media not all and ($monochrome) { }",
            "@media not all and (#{$monochrome}) { }",
            "@media (min-width: $var) { }",
            "@media ($feature-name: $value) { }",
            "@media (#{$feature-name}: $value) { }",
            "@media (#{$width}: $value) { }",
            "@media (#{$WIDTH}: $value) { }",
            "@media #{$feature-name} { }",
            "@media ($feature: 100px) { }",
            "@media ($feature = $tablet) { }",
            "@media ($feature = 100px) { }",
            "@media ($feature < $tablet) { }",
            "@media ($mobile < $feature < $tablet) { }",
            "@media (10px < $feature < 100px) { }",
            "@media ($feature < namespace.$var) { }",
            "@media ($feature: namespace.$var) { }",
            "@media (namespace.$min < width < namespace.$max) { }",
        ];
        let fail = vec![
            reject(
                "@media (unknown: $var) { }",
                None,
                rejected_message("unknown"),
                (1, 9, 1, 16),
            ),
            reject(
                "@media (unknown < $tablet) { }",
                None,
                rejected_message("unknown"),
                (1, 9, 1, 16),
            ),
            reject(
                "@media (unknown = $tablet) { }",
                None,
                rejected_message("unknown"),
                (1, 9, 1, 16),
            ),
            reject(
                "@media ($tablet = unknown) { }",
                None,
                rejected_message("unknown"),
                (1, 19, 1, 26),
            ),
            reject(
                "@media ($mobile <= unknown < $tablet) { }",
                None,
                rejected_message("unknown"),
                (1, 20, 1, 27),
            ),
        ];
        Tester::new(RULE, json!(true), &pass, &fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn stylelint_ignore_media_feature_names() {
        let pass = vec![
            "@media screen and (my-media-feature-name) { }",
            "@media screen and (custom: 10px) { }",
            "@media screen and (YOUR-custom: 10px) { }",
            "@media screen and (your-custom: 10px) { }",
        ];
        let fail = vec![
            reject(
                "@media screen and (unknown) { }",
                None,
                rejected_message("unknown"),
                (1, 20, 1, 27),
            ),
            reject(
                "@media screen and (MY-MEDIA-FEATURE-NAME) { }",
                None,
                rejected_message("MY-MEDIA-FEATURE-NAME"),
                (1, 20, 1, 41),
            ),
            reject(
                "@media screen and (CUSTOM: 10px) { }",
                None,
                rejected_message("CUSTOM"),
                (1, 20, 1, 26),
            ),
            reject(
                "@media screen and (UNKNOWN) { }",
                None,
                rejected_message("UNKNOWN"),
                (1, 20, 1, 27),
            ),
        ];
        Tester::new(
            RULE,
            json!([
                true,
                { "ignoreMediaFeatureNames": ["/^my-/", "custom", "/^YOUR-/i"] }
            ]),
            &pass,
            &fail,
        )
        .test();
    }

    #[test]
    fn stylelint_ignore_media_feature_names_regex() {
        let pass = vec!["@media screen and (my-media-feature-name) { }"];
        let fail = vec![reject(
            "@media screen and (unknown) { }",
            None,
            rejected_message("unknown"),
            (1, 20, 1, 27),
        )];
        Tester::new(
            RULE,
            json!([true, { "ignoreMediaFeatureNames": ["/^my-/"] }]),
            &pass,
            &fail,
        )
        .test();
    }

    #[test]
    fn finds_the_name_in_commented_and_reversed_features() {
        Tester::new(
            RULE,
            json!(true),
            ["@media (width: calc(1px + (bogus))) and (--custom) {}"],
            [
                reject(
                    "@media (/* ) */unknown) {}",
                    None,
                    rejected_message("unknown"),
                    (1, 16, 1, 23),
                ),
                reject(
                    "@media (10em < unknown <= 50em) {}",
                    None,
                    rejected_message("unknown"),
                    (1, 16, 1, 23),
                ),
            ],
        )
        .test();
    }
}
