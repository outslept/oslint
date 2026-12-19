//! Specifies a pattern for cascade layer names (`layer-name-pattern`).
//!

//!
//! # Checked Constructs
//! 1. **`@layer` at-rules**: Inspects every layer name in `@layer` statements
//!    (`@layer a, b;`) and block rules (`@layer a {}`), matched ASCII
//!    case-insensitively (`atRuleRegexes.layerName`).
//! 2. **`@import ... layer(...)` functions**: Inspects every layer name word
//!    inside `layer(...)` function calls in `@import` preludes
//!    (`atRuleRegexes.importName` and `mayIncludeRegexes.layerFunction`).
//! 3. **Dotted layer names**: Checks compound names such as `components.buttons`
//!    as a single unit (matching `postcss-value-parser` word tokenization).
//! 4. **Ignored constructs**: Anonymous layers (`@layer {}` and
//!    `@import "..." layer`), string literals (e.g., `@import "layer(Bad).css"`),
//!    and `supports(...)` or media query conditions in `@import`.

use crate::{
    context::LintContext,
    utils::{PatternMatcher, ValueTokenKind, at_rule_prelude_span},
};
use oxc_css_parser::{
    Span,
    ast::{AtRule, AtRulePrelude, ComponentValue, ImportPreludeHref, ImportPreludeLayer},
};

crate::define_oxstyle_rule! {
    /// Require named cascade layers to match a regular expression.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/layer-name-pattern>
    ///
    /// ### What it does
    ///
    /// The primary option is a pattern string. oxstyle checks each name in an
    /// `@layer` list and each name in `@import ... layer(...)`. A dotted name
    /// is checked as a whole. Anonymous layers are ignored.
    ///
    /// With `"/^[a-z][a-z0-9-]*$/"`:
    ///
    /// ```css
    /// @layer components; /* accepted */
    /// @layer Bad, components.buttons; /* reported */
    /// ```
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to enforce a convention. For example, require kebab-case names for
    /// consistency with the specifications' examples.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// @layer Foo;
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// @layer foo;
    /// ```
    "layer-name-pattern", style, short_description = "Specify a pattern for cascade layer names";
    #[derive(Default, Debug, Clone)]
    pub struct LayerNamePattern {
        /// Pattern applied to each layer name, including any dots.
        pub matcher: PatternMatcher,
    }
}

/// Formats the diagnostic message when a cascade layer name does not match the configured pattern.
#[inline]
#[must_use]
fn expected_message(name: &str, pattern: &str) -> String {
    format!("Expected \"{name}\" to match pattern \"{pattern}\"")
}

/// Returns `true` if `token` belongs to a `postcss-value-parser` word token.
#[inline]
#[must_use]
fn is_word_token(kind: &ValueTokenKind, raw: &str) -> bool {
    !matches!(
        kind,
        ValueTokenKind::Function
            | ValueTokenKind::String
            | ValueTokenKind::CloseParen
            | ValueTokenKind::Comma
            | ValueTokenKind::Colon
            | ValueTokenKind::Slash
    ) && raw != "("
}

impl crate::rules::CssRule for LayerNamePattern {
    fn from_configuration(
        primary: Option<&serde_json::Value>,
        _secondary: Option<&serde_json::Value>,
    ) -> Option<Self> {
        let primary = primary?;
        Some(LayerNamePattern {
            matcher: PatternMatcher::new(primary.as_str()),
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

crate::impl_rule_runner!(LayerNamePattern, run = [AtRule]);

impl LayerNamePattern {
    fn check_at_rule<'a>(&self, at_rule: &'a AtRule<'a>, ctx: &mut LintContext<'a>) {
        let name = at_rule.name.span.slice(ctx.source);
        match &at_rule.prelude {
            Some(AtRulePrelude::Layer(layers)) if name.eq_ignore_ascii_case("layer") => {
                for layer in layers.names {
                    self.check_name(layer.span, ctx);
                }
            }
            _ if name.eq_ignore_ascii_case("layer") => {
                if let Some(span) = at_rule_prelude_span(ctx.source, at_rule) {
                    self.check_layer_words(span, ctx);
                }
            }
            Some(AtRulePrelude::Import(import)) if name.eq_ignore_ascii_case("import") => {
                let start = match (&import.href, &import.layer) {
                    (_, Some(ImportPreludeLayer::WithName(layer))) => {
                        for arg in layer.args {
                            if let ComponentValue::LayerName(name) = arg {
                                self.check_name(name.span, ctx);
                            }
                        }
                        layer.span.end
                    }
                    (ImportPreludeHref::Url(url), _) => url.span.end,
                    _ => import.span.start,
                };
                self.check_import_functions(
                    Span {
                        start,
                        end: import.span.end,
                    },
                    ctx,
                );
            }
            _ if name.eq_ignore_ascii_case("import") => {
                if let Some(span) = at_rule_prelude_span(ctx.source, at_rule) {
                    self.check_import_functions(span, ctx);
                }
            }
            _ => {}
        }
    }
}

impl LayerNamePattern {
    /// Checks a single layer name `span` against `self.matcher`.
    fn check_name(&self, span: Span, ctx: &mut LintContext<'_>) {
        let name = ctx.slice(span);
        if !self.matcher.is_match(name) {
            ctx.report(
                Self::NAME,
                span,
                expected_message(name, &self.matcher.raw_pattern),
            );
        }
    }

    /// Scans a raw `@layer` prelude `span` for word tokens and validates each layer name.
    fn check_layer_words(&self, span: Span, ctx: &mut LintContext<'_>) {
        let mut word: Option<Span> = None;
        for token in crate::utils::value_tokens(ctx.source, span) {
            if is_word_token(&token.kind, token.raw) {
                if let Some(word) = &mut word
                    && word.end == token.span.start
                {
                    word.end = token.span.end;
                } else if let Some(previous) = word.replace(token.span) {
                    self.check_name(previous, ctx);
                }
            } else if let Some(previous) = word.take() {
                self.check_name(previous, ctx);
            }
        }
        if let Some(word) = word {
            self.check_name(word, ctx);
        }
    }

    /// Scans an `@import` prelude tail `span` for `layer(...)` function calls and
    /// validates each direct child word token.
    fn check_import_functions(&self, span: Span, ctx: &mut LintContext<'_>) {
        let mut inside_layer = Vec::new();
        let mut word: Option<Span> = None;
        for token in crate::utils::value_tokens(ctx.source, span) {
            if is_word_token(&token.kind, token.raw) && inside_layer.last() == Some(&true) {
                if let Some(word) = &mut word
                    && word.end == token.span.start
                {
                    word.end = token.span.end;
                } else if let Some(previous) = word.replace(token.span) {
                    self.check_name(previous, ctx);
                }
                continue;
            }
            if let Some(word) = word.take() {
                self.check_name(word, ctx);
            }
            match token.kind {
                ValueTokenKind::Function => {
                    inside_layer.push(token.raw.eq_ignore_ascii_case("layer("));
                }
                ValueTokenKind::Other if token.raw == "(" => inside_layer.push(false),
                ValueTokenKind::CloseParen => {
                    inside_layer.pop();
                }
                _ => {}
            }
        }
        if let Some(word) = word {
            self.check_name(word, ctx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::expected_message;
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    const RULE_NAME: &str = "layer-name-pattern";
    const PATTERN: &str = "/^[a-z][a-z0-9-]*$/";

    #[test]
    fn stylelint_regexp_pattern() {
        let pass = [
            "@layer foo;",
            "@layer {}",
            "@layer foo {}",
            "@layer foo-bar {}",
            "@layer foo, bar {}",
            "@import \"foo.css\" layer(foo)",
            "@import \"foo.css\" layer(foo, bar)",
        ];
        let fail = [
            reject(
                "@layer Foo {}",
                None,
                expected_message("Foo", PATTERN),
                (1, 8, 1, 11),
            ),
            reject(
                "@layer foo_bar {}",
                None,
                expected_message("foo_bar", PATTERN),
                (1, 8, 1, 15),
            ),
            reject(
                "@layer foo.Bar {}",
                None,
                expected_message("foo.Bar", PATTERN),
                (1, 8, 1, 15),
            ),
            reject(
                "@layer foo, Bar {}",
                None,
                expected_message("Bar", PATTERN),
                (1, 13, 1, 16),
            ),
            reject_warnings(
                "@layer Foo, Bar {}",
                None,
                vec![
                    (expected_message("Foo", PATTERN), (1, 8, 1, 11)),
                    (expected_message("Bar", PATTERN), (1, 13, 1, 16)),
                ],
            ),
            reject(
                "@import \"foo.css\" layer(foo, Bar)",
                None,
                expected_message("Bar", PATTERN),
                (1, 30, 1, 33),
            ),
            reject_warnings(
                "@import \"foo.css\" layer(Foo, Bar)",
                None,
                vec![
                    (expected_message("Foo", PATTERN), (1, 25, 1, 28)),
                    (expected_message("Bar", PATTERN), (1, 30, 1, 33)),
                ],
            ),
        ];

        Tester::new(RULE_NAME, json!(PATTERN), pass, fail).test();
    }

    #[test]
    fn stylelint_string_pattern() {
        let pattern = "foo";
        let pass = ["@layer foo {}", "@import \"bar.css\" layer(foo)"];
        let fail = [
            reject(
                "@layer bar {}",
                None,
                expected_message("bar", pattern),
                (1, 8, 1, 11),
            ),
            reject(
                "@layer foo, baz {}",
                None,
                expected_message("baz", pattern),
                (1, 13, 1, 16),
            ),
            reject(
                "@import \"foo.css\" layer(bar)",
                None,
                expected_message("bar", pattern),
                (1, 25, 1, 28),
            ),
        ];

        Tester::new(RULE_NAME, json!(pattern), pass, fail).test();
    }

    #[test]
    fn matches_whole_dotted_names_and_individual_list_items() {
        let pass = ["@layer {}", "@layer foo, /* between, */ bar;"];
        let fail = [reject_warnings(
            "@layer\n  foo.bar,\n  /* skip, */ Bad;",
            None,
            vec![
                (expected_message("foo.bar", PATTERN), (2, 3, 2, 10)),
                (expected_message("Bad", PATTERN), (3, 15, 3, 18)),
            ],
        )];
        Tester::new(RULE_NAME, json!(PATTERN), pass, fail).test();
    }

    #[test]
    fn checks_only_names_in_import_layer_functions() {
        let pass = [
            "@import \"layer(Bad).css\" layer supports(display: flex) screen;",
            "@import \"a.css\" layer(foo, bar)",
        ];
        let fail = [
            reject(
                "@import \"foo.css\" layer(Bar)",
                None,
                expected_message("Bar", PATTERN),
                (1, 25, 1, 28),
            ),
            reject_warnings(
                "@import url(foo.css) LaYeR(\n  foo, /* between, ) */\n  Bar.Baz, Qux\n) screen;",
                None,
                vec![
                    (expected_message("Bar.Baz", PATTERN), (3, 3, 3, 10)),
                    (expected_message("Qux", PATTERN), (3, 12, 3, 15)),
                ],
            ),
            reject(
                "/* кириллица 🚀 */ @LAYER Bad;",
                None,
                expected_message("Bad", PATTERN),
                (1, 26, 1, 29),
            ),
        ];
        Tester::new(RULE_NAME, json!(PATTERN), pass, fail).test();
    }
}
