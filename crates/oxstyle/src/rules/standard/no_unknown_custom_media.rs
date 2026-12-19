//! Disallows unknown custom media queries (`no-unknown-custom-media`).
//!
//! # Checked Constructs
//!
//! 1. **Custom media declarations (`getDeclaredCustomMediaQueries`)**: Walks
//!    all `@custom-media` rules across the stylesheet (case-insensitively) and
//!    collects valid `<extension-name>` (`--*`) definitions.
//! 2. **Media feature queries (`@media`)**: Walks all `@media` rules and
//!    inspects media feature names starting with `--`. Any custom media query
//!    name not declared in the stylesheet is reported.
//! 3. **Comments and function arguments**: Custom property references inside
//!    functions (such as `var(--foo)` or `env(--bar)`) and comments are ignored.
use super::media_feature_name_no_unknown::for_each_media_feature;
use crate::{
    context::LintContext,
    utils::{ValueTokenKind, at_rule_prelude_span, collect_stylesheet_at_rules},
};
use oxc_css_parser::{Span, ast::Stylesheet};
use std::collections::HashSet;

/// Formats the diagnostic message for an unknown custom media query name.
#[inline]
#[must_use]
pub fn rejected_message(media_name: &str) -> String {
    format!("Unknown custom media query \"{media_name}\"")
}

crate::define_oxstyle_rule! {
    /// Report custom media references in `@media` without a matching `@custom-media`.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/no-unknown-custom-media>
    ///
    /// ### What it does
    ///
    /// Enable with `true`; there are no rule-specific options. Names are matched
    /// case-sensitively against definitions anywhere in the same stylesheet.
    /// Definitions in other stylesheets are not considered.
    ///
    /// ```css
    /// @media (--narrow) { .layout { display: block; } } /* Needs @custom-media --narrow */
    /// ```
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to avoid custom media queries that match no `@custom-media` rule. Browsers
    /// [can't evaluate them](https://drafts.csswg.org/mediaqueries-5/#evaluating), so their
    /// `@media` blocks never apply.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// @media (--sm) {}
    ///
    /// @media (--sm), (max-height: 40rem) {}
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// @custom-media --sm (min-width: 40rem);
    ///
    /// @media (--sm), (max-height: 40rem) {}
    /// ```
    "no-unknown-custom-media", correctness;
    #[derive(Debug, Default, Clone)]
    pub struct NoUnknownCustomMedia;
}

/// Extracts the custom media query name (`--*`) from a `@custom-media` prelude
/// if it is followed by a media query list or `true`/`false`.
#[must_use]
fn parse_custom_media_name(source: &str, prelude_span: Span) -> Option<&str> {
    let mut tokens = crate::utils::value_tokens(source, prelude_span);
    let first = tokens.next()?;
    if first.kind == ValueTokenKind::Ident
        && first.raw.starts_with("--")
        && first.raw.len() > 2
        && tokens.next().is_some()
    {
        Some(first.raw)
    } else {
        None
    }
}

impl crate::rules::CssRule for NoUnknownCustomMedia {
    fn from_configuration(
        _primary: Option<&serde_json::Value>,
        _secondary: Option<&serde_json::Value>,
    ) -> Option<Self> {
        Some(NoUnknownCustomMedia)
    }
    fn run_once<'a>(&self, ctx: &mut crate::lint::context::LintContext<'a>) {
        let stylesheet = ctx.stylesheet;
        self.check_stylesheet(stylesheet, ctx);
    }
}

crate::impl_rule_runner!(NoUnknownCustomMedia, run_once);

impl NoUnknownCustomMedia {
    fn check_stylesheet<'a>(&self, _ast: &'a Stylesheet<'a>, ctx: &mut LintContext<'a>) {
        let stylesheet = ctx.stylesheet;
        let source = ctx.source;
        let at_rules = collect_stylesheet_at_rules(stylesheet.statements);
        let mut declared = HashSet::new();
        for at_rule in &at_rules {
            if at_rule
                .name
                .span
                .slice(ctx.source)
                .eq_ignore_ascii_case("custom-media")
                && let Some(sp) = at_rule_prelude_span(source, at_rule)
                && let Some(name) = parse_custom_media_name(source, sp)
            {
                declared.insert(name);
            }
        }
        for at_rule in at_rules {
            if !at_rule
                .name
                .span
                .slice(ctx.source)
                .eq_ignore_ascii_case("media")
            {
                continue;
            }
            let Some(sp) = at_rule_prelude_span(source, at_rule) else {
                continue;
            };
            let params = &source[sp.start as usize..sp.end as usize];
            if !params.contains("--") {
                continue;
            }
            for_each_media_feature(source, sp, |name_tok, _| {
                let name = name_tok.raw;
                if name.starts_with("--") && name.len() > 2 && !declared.contains(name) {
                    ctx.report(Self::NAME, name_tok.span, rejected_message(name));
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::rejected_message;
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    #[test]
    fn stylelint_default_config() {
        let pass = [
            "@media all {};",
            "@custom-media --foo (max-width: 30em); @media (--foo) {};",
            "@CUSTOM-MEDIA --foo (max-width: 30em); @media (--foo) {};",
            "@cUStOM-mEDiA --foo (max-width: 30em); @media (--foo) {};",
            "@custom-media --modern (color), (hover);\n@media (--modern) and (width > 1024px) {}",
            "@custom-media --narrow-window (max-width: 30em);\n@media (--narrow-window) {}\n@media (--narrow-window) and (script) {}",
            "@keyframes foo {} a { animation-name: foo; }",
            "@media screen and (--bar) {}; @custom-media --bar (max-width: 30em);",
        ];
        let fail = [
            reject(
                "@custom-media --foo (max-width: 30em); @media screen and (--bar) {};",
                None,
                rejected_message("--bar"),
                (1, 59, 1, 64),
            ),
            reject(
                "@custom-media --foo (max-width: 30em); @media (--bar) {};",
                None,
                rejected_message("--bar"),
                (1, 48, 1, 53),
            ),
            reject(
                "@media (--bar) {};",
                None,
                rejected_message("--bar"),
                (1, 9, 1, 14),
            ),
            reject_warnings(
                "@media (--bar), (--baz) {};",
                None,
                vec![
                    (rejected_message("--bar"), (1, 9, 1, 14)),
                    (rejected_message("--baz"), (1, 18, 1, 23)),
                ],
            ),
            reject(
                "@media (--bar), (min-width: 40rem) {};",
                None,
                rejected_message("--bar"),
                (1, 9, 1, 14),
            ),
            reject(
                "@custom-media --narrow-window (max-width: 30em);\n@media (--narrow-windows) {}\n@media (--narrow-window) and (script) {}",
                None,
                rejected_message("--narrow-windows"),
                (2, 9, 2, 25),
            ),
        ];
        Tester::new("no-unknown-custom-media", json!([true]), pass, fail).test();
    }

    #[test]
    fn comments_and_function_arguments_are_ignored() {
        Tester::new(
            "no-unknown-custom-media",
            json!(true),
            [
                "@media /* (--bar) */ all {}",
                "@media (min-width: env(--safe-area)) {}",
                "@custom-media /* comment */ --foo true; @media (/* comment */ --foo) {}",
            ],
            [reject(
                "@media (/* comment */ --bar) {}",
                None,
                rejected_message("--bar"),
                (1, 23, 1, 28),
            )],
        )
        .test();
    }
}
