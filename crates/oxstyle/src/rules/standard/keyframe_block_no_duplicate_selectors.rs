//! Disallows duplicate selectors within keyframe blocks (`keyframe-block-no-duplicate-selectors`).
//!

//! # Checked Constructs
//!
//! 1. **`@keyframes` and vendor-prefixed `@-*-keyframes` at-rules**: Walks all keyframe rules
//!    within each `@keyframes` block (matching `/^(?:-\w+-)?keyframes$/i`), resetting the seen
//!    selector set for each separate `@keyframes` rule.
//! 2. **Case-insensitive selector comparison**: Normalizes each keyframe selector (`from`, `to`,
//!    `0%`, `100%`, etc.) to lowercase before checking for duplicates across both selector lists
//!    (`0%, 0% {}`) and separate keyframe blocks (`from {} FROM {}`). Keyword selectors (`from`,
//!    `to`) and percentage selectors (`0%`, `100%`) are treated as distinct.
//! 3. **Non-standard syntax exclusions**: Keyframe blocks whose selector prelude contains
//!    preprocessor interpolations (such as `#{$bar}`) fail [`is_standard_syntax_selector`] and are
//!    skipped.

use std::collections::HashSet;

use oxc_css_parser::{
    Span,
    ast::{AtRule, KeyframeBlock, KeyframeSelector, SimpleBlock, Statement},
};

use crate::{
    context::LintContext,
    utils::{ident_span, is_standard_syntax_selector, strip_comments},
};

crate::define_oxstyle_rule! {
    /// Disallows repeated selectors within a single `@keyframes` rule.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/keyframe-block-no-duplicate-selectors>
    ///
    /// ### What it does
    ///
    /// Set the primary option to `true`. Selectors are compared case-insensitively
    /// both within a list and across blocks, including in vendor-prefixed
    /// keyframes. `from` and `0%` are distinct, as are `to` and `100%`.
    ///
    /// ```css
    /// @keyframes fade { from, FROM { opacity: 0; } } /* reports FROM */
    /// ```
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to avoid keyframe declarations that a later block overrides. Declarations
    /// in blocks at the same offset
    /// [cascade together](https://developer.mozilla.org/en-US/docs/Web/CSS/Reference/At-rules/@keyframes#resolving_duplicates).
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// @keyframes foo { 0% {} 0% {} }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// @keyframes foo { 0% {} 100% {} }
    /// ```
    "keyframe-block-no-duplicate-selectors", suspicious,
    recommended = true,
    short_description = "Disallow duplicate selectors within keyframe blocks";

    #[derive(Debug, Default, Clone, Copy)]
    pub struct KeyframeBlockNoDuplicateSelectors;
}

/// Formats the diagnostic message for a duplicate keyframe selector.
#[inline]
#[must_use]
pub fn rejected_message(selector: &str) -> String {
    format!("Duplicate keyframe selector \"{selector}\"")
}

/// Returns `true` if `at_rule` is `@keyframes` or a vendor-prefixed `@-*-keyframes` at-rule
/// (`/^(?:-\w+-)?keyframes$/i`).
#[must_use]
pub(super) fn is_keyframes(at_rule: &AtRule<'_>, source: &str) -> bool {
    let raw = at_rule.name.span.slice(source);
    if raw.eq_ignore_ascii_case("keyframes") {
        return true;
    }
    if raw.len() > "-keyframes".len() + 1 && raw.starts_with('-') {
        let prefix_and_rest = &raw[1..];
        if let Some(dash_pos) = prefix_and_rest.find('-') {
            let vendor = &prefix_and_rest[..dash_pos];
            let suffix = &prefix_and_rest[dash_pos + 1..];
            return !vendor.is_empty()
                && vendor
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_')
                && suffix.eq_ignore_ascii_case("keyframes");
        }
    }
    false
}

/// Recursively walks all [`KeyframeBlock`] statements nested inside `block`.
pub(super) fn walk_keyframe_blocks<'a>(
    block: &'a SimpleBlock<'a>,
    visit: &mut impl FnMut(&'a KeyframeBlock<'a>),
) {
    for statement in block.statements {
        match statement {
            Statement::KeyframeBlock(frame) => {
                visit(frame);
                walk_keyframe_blocks(&frame.block, visit);
            }
            Statement::AtRule(rule) => {
                if let Some(block) = &rule.block {
                    walk_keyframe_blocks(block, visit);
                }
            }
            Statement::QualifiedRule(rule) => walk_keyframe_blocks(&rule.block, visit),
            Statement::SassIfAtRule(rule) => {
                walk_keyframe_blocks(&rule.if_clause.block, visit);
                for clause in rule.else_if_clauses {
                    walk_keyframe_blocks(&clause.block, visit);
                }
                if let Some(block) = &rule.else_clause {
                    walk_keyframe_blocks(block, visit);
                }
            }
            _ => {}
        }
    }
}

/// Returns the source [`Span`] of a single [`KeyframeSelector`].
#[inline]
#[must_use]
pub(super) fn selector_span(selector: &KeyframeSelector<'_>) -> Span {
    match selector {
        KeyframeSelector::Ident(name) => ident_span(name),
        KeyframeSelector::Percentage(percentage) => percentage.span,
        KeyframeSelector::TimelineRange(range) => range.span,
    }
}

impl crate::rules::CssRule for KeyframeBlockNoDuplicateSelectors {
    fn from_configuration(
        _primary: Option<&serde_json::Value>,
        _secondary: Option<&serde_json::Value>,
    ) -> Option<Self> {
        Some(KeyframeBlockNoDuplicateSelectors)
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

crate::impl_rule_runner!(KeyframeBlockNoDuplicateSelectors, run = [AtRule]);

impl KeyframeBlockNoDuplicateSelectors {
    fn check_at_rule<'a>(&self, at_rule: &'a AtRule<'a>, ctx: &mut LintContext<'a>) {
        if !is_keyframes(at_rule, ctx.source) {
            return;
        }
        let Some(block) = &at_rule.block else {
            return;
        };

        let mut seen = HashSet::new();
        walk_keyframe_blocks(block, &mut |frame| {
            let header = ctx.slice_range(frame.span.start, frame.block.span.start);
            let stripped;
            let header = if header.contains("/*") {
                stripped = strip_comments(header);
                &stripped
            } else {
                header
            };
            if !is_standard_syntax_selector(header) {
                return;
            }

            for selector in frame.selectors {
                let span = selector_span(selector);
                let raw = ctx.slice(span);
                if !seen.insert(raw.to_lowercase()) {
                    ctx.report(Self::NAME, span, rejected_message(raw));
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    const RULE_NAME: &str = "keyframe-block-no-duplicate-selectors";

    #[test]
    fn stylelint_suite() {
        let pass = [
            "@keyframes foo { 0% {} 100% {} }",
            "@keyframes foo { from {} to {} }",
            "@keyframes foo {\n\tfrom {}\n\t/* stylelint-disable-next-line keyframe-block-no-duplicate-selectors */\n\tfrom, /* stylelint-disable-next-line keyframe-block-no-duplicate-selectors */\n\tfrom,\n\t/* stylelint-disable-next-line keyframe-block-no-duplicate-selectors */\n\tfrom\n\t{}\n}",
        ];

        let fail = [
            reject(
                "@keyframes foo { from {} from {} }",
                None,
                rejected_message("from"),
                (1, 26, 1, 30),
            ),
            reject(
                "@keyframes foo { 0% {} 0% {} }",
                None,
                rejected_message("0%"),
                (1, 24, 1, 26),
            ),
            reject(
                "@keyframes foo { from {} FROM {} }",
                None,
                rejected_message("FROM"),
                (1, 26, 1, 30),
            ),
            reject(
                "@keyframes foo { from {} to {} to {} }",
                None,
                rejected_message("to"),
                (1, 32, 1, 34),
            ),
            reject(
                "@keyframes foo { 0% {} 0% {} 100% {} }",
                None,
                rejected_message("0%"),
                (1, 24, 1, 26),
            ),
            reject(
                "@-webkit-keyframes foo { 0% {} 0% {} 100% {} }",
                None,
                rejected_message("0%"),
                (1, 32, 1, 34),
            ),
            reject(
                "@-moz-keyframes foo { 0% {} 0% {} 100% {} }",
                None,
                rejected_message("0%"),
                (1, 29, 1, 31),
            ),
            reject(
                "@keyframes foo { 0% {} 0%, 100% {} }",
                None,
                rejected_message("0%"),
                (1, 24, 1, 26),
            ),
            reject_warnings(
                "@keyframes foo {\n\tfrom {}\n\t/* a comment */\n\tfrom, /* a comment */\n\tfrom,\n\t/* a comment */\n\tfrom\n\t{}\n}",
                None,
                vec![
                    (rejected_message("from"), (4, 2, 4, 6)),
                    (rejected_message("from"), (5, 2, 5, 6)),
                    (rejected_message("from"), (7, 2, 7, 6)),
                ],
            ),
        ];

        Tester::new(RULE_NAME, json!(true), pass, fail).test();
    }

    #[test]
    fn duplicates_across_blocks_and_lists() {
        let pass = [
            "@keyframes foo { from {} 0% {} to {} 100% {} }",
            "@keyframes one { from {} } @keyframes two { FROM {} }",
        ];

        let fail = [
            reject_warnings(
                "@keyframes foo {\n  from {}\n  /* before, { */\n  FROM /* after, } */, /* between, */\n  50%, from,\n  /* before */\n  from {}\n}",
                None,
                vec![
                    (rejected_message("FROM"), (4, 3, 4, 7)),
                    (rejected_message("from"), (5, 8, 5, 12)),
                    (rejected_message("from"), (7, 3, 7, 7)),
                ],
            ),
            reject(
                "@-MS-KEYFRAMES foo {\n  0%, 0% {}\n}",
                None,
                rejected_message("0%"),
                (2, 7, 2, 9),
            ),
            reject(
                "@-o-keyframes foo {\n  50% {}\n  50% {}\n}",
                None,
                rejected_message("50%"),
                (3, 3, 3, 6),
            ),
        ];

        Tester::new(RULE_NAME, json!(true), pass, fail).test();
    }

    #[test]
    fn scss_interpolated_selectors() {
        let pass = [
            "@keyframes foo { #{$bar} {} #{$bar} {} }",
            "@keyframes foo { from, #{$bar} {} from {} }",
        ];

        let fail = [reject(
            "@keyframes foo {\n  #{$bar} {}\n  @if $ok { from {} }\n  FROM {}\n}",
            None,
            rejected_message("FROM"),
            (4, 3, 4, 7),
        )];

        Tester::new(RULE_NAME, json!(true), pass, fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }
}
