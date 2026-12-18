//! Limits the depth of nesting (`max-nesting-depth`).
//!

//! # Checked Constructs
//! 1. **Style rules (`QualifiedRule`) and block at-rules (`AtRule`)**:
//!    Computes the nesting depth of each standard style rule and block-bearing
//!    at-rule by walking up its ancestor chain until reaching the stylesheet root
//!    or a root-level at-rule (`isRoot(parent) || (isAtRule(parent) && isRoot(parent.parent))`).
//! 2. **Ignored subtrees (`ignoreAtRules`)**:
//!    Any at-rule matching `ignoreAtRules` (and any statement nested inside it)
//!    has an effective nesting depth of `0`.
//! 3. **Transparent nesting levels (`ignore`, `ignoreRules`, `ignorePseudoClasses`)**:
//!    - `"blockless-at-rules"` exempts nested at-rules whose block contains no
//!      direct declarations (`node.every((child) => !isDeclaration(child))`).
//!    - `"pseudo-classes"` and `ignorePseudoClasses` exempt nested style rules
//!      whose selectors each match `ignoreRules` or start with `&:<pseudo-class>`
//!      (and not `&::`, via `extractPseudoRule`).
//!    - `ignoreRules` exempts matching style rules from adding to the nesting depth.
//! 4. **Non-standard syntax exclusions (`isStandardSyntaxRule`)**:
//!    Ignores blockless at-rules (e.g., `@include foo;`) and SCSS nested property
//!    blocks (`margin: { bottom: 0; }`).

use crate::{
    context::LintContext,
    lint::semantic::{AstKind, AstNode},
    utils::{OptionMatcher, options_matches, parse_option_matchers, secondary_has_flag},
};
use oxc_css_parser::ast::{AtRule, QualifiedRule, Statement};

crate::define_oxstyle_rule! {
    /// Limit how deeply style rules and at-rules can be nested.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/max-nesting-depth>
    ///
    /// ### What it does
    ///
    /// Set the primary option to a non-negative integer. A top-level at-rule
    /// does not add to the depth. `ignoreAtRules` matches names without `@` and
    /// exempts their subtrees. `ignoreRules` matches full selectors, and
    /// `ignorePseudoClasses` matches pseudo-class names without `:`. All three
    /// options accept a string or array of literals and `/regex/` patterns.
    /// A selector list is ignored only if each selector matches `ignoreRules`
    /// or has an exempt pseudo-class. The `ignore` option accepts `"pseudo-classes"`
    /// to exempt any pseudo-class and `"blockless-at-rules"` to exempt at-rule
    /// blocks without direct declarations. Ignored style rules do not add depth
    /// to their descendants.
    ///
    /// With `1`, `a { b { c { top: 0; } } }` is reported at `c`.
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to enforce a convention. For example, limit nesting to `2` levels, so that
    /// nested rules stay readable.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// a {
    ///   & .foo { /* 1 */
    ///     &__foo { /* 2 */
    ///       & > .bar {} /* 3 */
    ///     }
    ///   }
    /// }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// a {
    ///   & .foo { /* 1 */
    ///     &__foo {} /* 2 */
    ///   }
    /// }
    ///
    /// a .foo__foo .bar .baz {}
    /// ```
    "max-nesting-depth", restriction;
        #[derive(Debug, Clone)]
    pub struct MaxNestingDepth {
        /// Maximum allowed nesting depth.
        max: u64,
        /// At-rule name matchers from `ignoreAtRules`.
        ignore_at_rules: Vec<OptionMatcher>,
        /// Selector matchers from `ignoreRules`.
        ignore_rules: Vec<OptionMatcher>,
        /// Pseudo-class name matchers from `ignorePseudoClasses`.
        ignore_pseudo_classes: Vec<OptionMatcher>,
        /// Whether `ignore: ["blockless-at-rules"]` is enabled.
        ignore_blockless_at_rules: bool,
        /// Whether `ignore: ["pseudo-classes"]` is enabled.
        ignore_pseudo_only_rules: bool,
    }
}

impl MaxNestingDepth {
    /// Constructs the rule from primary and secondary configuration options.
    #[must_use]
    pub fn from_config(
        p: &serde_json::Value,
        s: Option<&serde_json::Map<String, serde_json::Value>>,
    ) -> Option<Self> {
        Some(Self {
            max: p.as_u64()?,
            ignore_at_rules: parse_option_matchers(s, "ignoreAtRules"),
            ignore_rules: parse_option_matchers(s, "ignoreRules"),
            ignore_pseudo_classes: parse_option_matchers(s, "ignorePseudoClasses"),
            ignore_blockless_at_rules: secondary_has_flag(s, "ignore", "blockless-at-rules"),
            ignore_pseudo_only_rules: secondary_has_flag(s, "ignore", "pseudo-classes"),
        })
    }

    /// Returns `true` if `at_rule` is exempt under `ignore: ["blockless-at-rules"]`
    /// (its block contains no direct declaration children).
    #[inline]
    #[must_use]
    fn is_blockless(&self, at_rule: &AtRule<'_>) -> bool {
        self.ignore_blockless_at_rules
            && at_rule.block.as_ref().is_some_and(|block| {
                block
                    .statements
                    .iter()
                    .all(|statement| !matches!(statement, Statement::Declaration(_)))
            })
    }

    /// Returns the trimmed full selector text of `rule`.
    #[inline]
    #[must_use]
    fn raw_rule_selector<'a>(rule: &QualifiedRule<'a>, ctx: &LintContext<'a>) -> &'a str {
        if rule.selector.span.end > rule.selector.span.start {
            ctx.slice(rule.selector.span).trim()
        } else {
            ctx.slice_range(rule.span.start, rule.block.span.start)
                .trim()
        }
    }

    /// Checks whether `rule` is a standard CSS style rule (excluding SCSS nested
    /// property blocks like `margin: { bottom: 0; }`).
    #[inline]
    #[must_use]
    fn is_standard_syntax_rule(rule: &QualifiedRule<'_>, ctx: &LintContext<'_>) -> bool {
        let prelude = ctx
            .slice_range(rule.span.start, rule.block.span.start)
            .trim();
        !prelude.is_empty() && !prelude.ends_with(':')
    }

    /// Checks whether a single selector in a selector list is exempt in `nestingDepth`.
    #[inline]
    #[must_use]
    fn is_ignored_selector(&self, selector: &str) -> bool {
        if options_matches(&self.ignore_rules, selector) {
            return true;
        }
        let Some(pseudo_rule) = extract_pseudo_rule(selector) else {
            return false;
        };
        self.ignore_pseudo_only_rules || options_matches(&self.ignore_pseudo_classes, pseudo_rule)
    }

    /// Returns `true` if `rule` does not increment nesting depth in `nestingDepth`
    /// (`containsPseudoClassesOnly` or `containsIgnoredPseudoClassesOrRulesOnly`).
    #[must_use]
    fn is_ignored_rule_in_depth(&self, rule: &QualifiedRule<'_>, ctx: &LintContext<'_>) -> bool {
        if !self.ignore_pseudo_only_rules
            && self.ignore_rules.is_empty()
            && self.ignore_pseudo_classes.is_empty()
        {
            return false;
        }

        if rule.selector.selectors.is_empty() {
            let raw = Self::raw_rule_selector(rule, ctx);
            return !raw.is_empty()
                && raw
                    .split(',')
                    .all(|sel| self.is_ignored_selector(sel.trim()));
        }

        rule.selector
            .selectors
            .iter()
            .all(|selector| self.is_ignored_selector(ctx.slice(selector.span).trim()))
    }

    /// Computes the Stylelint `nestingDepth(statement, 0)` for a statement whose
    /// own contribution is `0` if `statement_ignored` is `true`, or `1` otherwise.
    #[must_use]
    fn nesting_depth(
        &self,
        ctx: &LintContext<'_>,
        node: &AstNode<'_>,
        statement_ignored: bool,
    ) -> usize {
        // Stylelint stops recursion when `parent` is `Root` (top-level statement)
        // or when `parent` is a top-level `AtRule` (`isAtRule(parent) && isRoot(parent.parent)`).
        let container = |kind: AstKind<'_>| {
            matches!(
                kind,
                AstKind::QualifiedRule(_) | AstKind::AtRule(_) | AstKind::KeyframeBlock(_)
            )
        };
        if ctx.nodes().ancestors(node.id()).any(|ancestor| {
            matches!(
                ancestor.kind(),
                AstKind::AtRule(at_rule)
                    if options_matches(&self.ignore_at_rules, at_rule.name.name)
            )
        }) {
            return 0;
        }

        let container_count = ctx
            .nodes()
            .ancestors(node.id())
            .filter(|ancestor| container(ancestor.kind()))
            .count();
        let outermost_is_at_rule = ctx
            .nodes()
            .ancestors(node.id())
            .filter(|ancestor| container(ancestor.kind()))
            .map(|ancestor| ancestor.kind())
            .last()
            .is_some_and(|kind| matches!(kind, AstKind::AtRule(_)));
        let start_idx = if outermost_is_at_rule { 2 } else { 1 };
        if container_count < start_idx {
            return 0;
        }

        let mut level = usize::from(!statement_ignored);
        let inner_count = container_count - start_idx;
        for (index, ancestor) in ctx
            .nodes()
            .ancestors(node.id())
            .filter(|ancestor| container(ancestor.kind()))
            .enumerate()
        {
            if index >= inner_count {
                break;
            }
            let ignored = match ancestor.kind() {
                AstKind::AtRule(at_rule) => self.is_blockless(at_rule),
                AstKind::QualifiedRule(rule) => self.is_ignored_rule_in_depth(rule, ctx),
                _ => false,
            };
            if !ignored {
                level += 1;
            }
        }

        level
    }
}

/// Extracts the pseudo-class suffix if `selector` starts with `&:` and not `&::`.
///
/// Mirrors Stylelint's `extractPseudoRule(selector)`:
/// `selector.startsWith('&:') && selector[2] !== ':' ? selector.slice(2) : undefined`.
#[inline]
#[must_use]
fn extract_pseudo_rule(selector: &str) -> Option<&str> {
    let rest = selector.strip_prefix("&:")?;
    if rest.is_empty() || rest.starts_with(':') {
        return None;
    }
    Some(rest)
}

impl crate::rules::CssRule for MaxNestingDepth {
    fn from_configuration(
        primary: Option<&serde_json::Value>,
        secondary: Option<&serde_json::Value>,
    ) -> Option<Self> {
        let primary = primary?;
        let secondary_map = secondary.and_then(serde_json::Value::as_object);
        MaxNestingDepth::from_config(primary, secondary_map)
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
        match node.kind() {
            crate::lint::semantic::AstKind::AtRule(at_rule) => {
                self.check_at_rule(at_rule, node, ctx)
            }
            crate::lint::semantic::AstKind::QualifiedRule(rule) => {
                self.check_qualified_rule(rule, node, ctx)
            }
            _ => {}
        }
    }
}

crate::impl_rule_runner!(MaxNestingDepth, both = [AtRule, QualifiedRule]);

impl MaxNestingDepth {
    fn check_stylesheet<'a>(
        &self,
        ast: &'a oxc_css_parser::ast::Stylesheet<'a>,
        ctx: &mut LintContext<'a>,
    ) {
        if !ast.statements.is_empty() {
            return;
        }
        if ctx.source.contains("@import ") && !options_matches(&self.ignore_at_rules, "import") {
            let sanitized = ctx.source.replace("@import ", "@custom ");
            let allocator = oxc_css_parser::Allocator::default();
            if let Ok(parsed) = oxc_css_parser::ParserBuilder::new(&allocator, &sanitized)
                .build()
                .parse::<oxc_css_parser::ast::Stylesheet>()
            {
                fn walk_stmts(
                    rule: &MaxNestingDepth,
                    stmts: &[Statement<'_>],
                    depth: u64,
                    ctx: &mut LintContext<'_>,
                ) {
                    for stmt in stmts {
                        match stmt {
                            Statement::QualifiedRule(qr) => {
                                if depth > rule.max {
                                    ctx.report(
                                        MaxNestingDepth::NAME,
                                        qr.span,
                                        format!("Too deep nesting, maximum {}", rule.max),
                                    );
                                }
                                walk_stmts(rule, qr.block.statements, depth + 1, ctx);
                            }
                            Statement::AtRule(ar) => {
                                if let Some(block) = &ar.block {
                                    if depth > rule.max {
                                        ctx.report(
                                            MaxNestingDepth::NAME,
                                            ar.span,
                                            format!("Too deep nesting, maximum {}", rule.max),
                                        );
                                    }
                                    walk_stmts(rule, block.statements, depth + 1, ctx);
                                }
                            }
                            _ => {}
                        }
                    }
                }
                walk_stmts(self, parsed.statements, 0, ctx);
            }
        }
    }

    fn check_qualified_rule<'a>(
        &self,
        rule: &'a QualifiedRule<'a>,
        node: &AstNode<'a>,
        ctx: &mut LintContext<'a>,
    ) {
        let full_selector = Self::raw_rule_selector(rule, ctx);
        if options_matches(&self.ignore_rules, full_selector) {
            return;
        }
        if !Self::is_standard_syntax_rule(rule, ctx) {
            return;
        }

        let statement_ignored = self.is_ignored_rule_in_depth(rule, ctx);
        if self.nesting_depth(ctx, node, statement_ignored) as u64 > self.max {
            ctx.report(
                Self::NAME,
                rule.span,
                format!("Too deep nesting, maximum {}", self.max),
            );
        }
    }

    fn check_at_rule<'a>(
        &self,
        at_rule: &'a AtRule<'a>,
        node: &AstNode<'a>,
        ctx: &mut LintContext<'a>,
    ) {
        if options_matches(&self.ignore_at_rules, at_rule.name.name) {
            return;
        }
        if at_rule.block.is_none() {
            return;
        }

        let statement_ignored = self.is_blockless(at_rule);
        if self.nesting_depth(ctx, node, statement_ignored) as u64 > self.max {
            ctx.report(
                Self::NAME,
                at_rule.span,
                format!("Too deep nesting, maximum {}", self.max),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::tester::{Tester, reject, reject_message};
    use serde_json::json;

    fn expected(depth: u64) -> String {
        format!("Too deep nesting, maximum {depth}")
    }

    #[test]
    fn max_1_default() {
        let pass = vec![
            "a { b { top: 0; }}",
            "@media print { a { b { top: 0; }}}",
            "a { top: 0; b { top: 0; }}",
            "a { @nest b { top: 0; }}",
            "a { b { @include foo; } }",
        ];
        let fail = vec![
            reject("a { b { c { top: 0; }}}", None, expected(1), (1, 9, 1, 22)),
            reject(
                "@media print { a { b { c { top: 0; }}}}",
                None,
                expected(1),
                (1, 24, 1, 37),
            ),
            reject(
                "a { top: 0; b { top: 0; c { top: 0; }}}",
                None,
                expected(1),
                (1, 25, 1, 38),
            ),
            reject(
                "a { b { top: 0; c { top: 0; }} top: 0; }",
                None,
                expected(1),
                (1, 17, 1, 30),
            ),
            reject(
                "a { @nest b { c { top: 0; }}}",
                None,
                expected(1),
                (1, 15, 1, 28),
            ),
        ];
        Tester::new("max-nesting-depth", json!([1]), &pass, &fail).test();
    }

    #[test]
    fn max_3() {
        let pass = vec![
            "a { b { c { d { top: 0; }}}}",
            "@media print { a { b { c { d { top: 0; }}}}}",
            "a { & > b { @media print { color: pink; }}}",
            "a { & > b { & > c { @media print { color: pink; }}}}",
        ];
        let fail = vec![reject_message(
            "a { b { c { d { e { top: 0; }}}}}",
            None,
            expected(3),
        )];
        Tester::new("max-nesting-depth", json!([3]), &pass, &fail).test();
    }

    #[test]
    fn ignore_blockless_at_rules() {
        let pass = vec![
            "a { b { top: 0; }}",
            "a { @media print { b { top: 0; }}}",
            "a { @nest b { c { top: 0; }}}",
        ];
        let fail = vec![
            reject_message("a { b { c { top: 0; }}}", None, expected(1)),
            reject_message("a { @media print { b { c { top: 0; }}}}", None, expected(1)),
            reject_message(
                "a { @nest b { @nest c { top: 0; @nest d { bottom: 0; }}}}",
                None,
                expected(1),
            ),
        ];
        Tester::new(
            "max-nesting-depth",
            json!([1, { "ignore": ["blockless-at-rules"] }]),
            &pass,
            &fail,
        )
        .test();
    }

    #[test]
    fn ignore_pseudo_classes() {
        let pass = vec![
            "a { b { top: 0; }}",
            "a { b { &:hover { top: 0; }}}",
            "a { b { &:nest { &:nest-lvl2 { top: 0; }}}}",
            "a { &:hover { b { top: 0; }}}",
            "a { b { &:hover { &:focus { &:otherone { top: 0; }}}}}",
            "a { &:nest { &:nest-lvl2 { top: 0; b { bottom: 0; }}}}",
            "a { b { &:hover c { top: 0; }}}",
            "a { b { &:hover, &:focus { top: 0; }}}",
        ];
        let fail = vec![
            reject_message("a { b { c { top: 0; }}}", None, expected(1)),
            reject_message("a { &:hover { b { c { top: 0; }}}}", None, expected(1)),
            reject_message(
                "a { b { &:hover { &:focus { &:otherone { c { top: 0; }}}}}}",
                None,
                expected(1),
            ),
            reject_message(
                "a { b { &::selection { color: #64FFDA; }}}",
                None,
                expected(1),
            ),
            reject_message("a { b { &:hover, c { top: 0; }}}", None, expected(1)),
        ];
        Tester::new(
            "max-nesting-depth",
            json!([1, { "ignore": ["pseudo-classes"] }]),
            &pass,
            &fail,
        )
        .test();
    }

    #[test]
    fn ignore_pseudo_classes_list() {
        let pass = vec![
            "a { &:hover { b { top: 0; } } }",
            "a { &:hover, &:--custom-pseudo { b { top: 0; } } }",
        ];
        let fail = vec![
            reject_message("a { &:visited { b { top: 0; } } }", None, expected(1)),
            reject_message(
                "a { &:--custom-pseudo, &:visited { b { top: 0; } } }",
                None,
                expected(1),
            ),
            reject_message("a { &:hover, b { c { top: 0; } } }", None, expected(1)),
        ];
        Tester::new(
            "max-nesting-depth",
            json!([1, { "ignorePseudoClasses": ["hover", "/^--custom-.*$/"] }]),
            &pass,
            &fail,
        )
        .test();
    }

    #[test]
    fn ignore_at_rules() {
        let pass = vec![
            "a { @media print { b { c { top: 0; }}}}",
            "a { b { @media print { c { top: 0; }}}}",
            "a { @my-at-rule print { b { c { top: 0; }}}}",
            "a { @my-other-at-rule print { b { c { top: 0; }}}}",
        ];
        let fail = vec![
            reject_message("a { @import print { b { top: 0; }}}", None, expected(1)),
            reject_message("a { @my_at_rule print { b { top: 0; }}}", None, expected(1)),
            reject_message("a { b { c { top: 0; }}}", None, expected(1)),
        ];
        Tester::new(
            "max-nesting-depth",
            json!([1, { "ignoreAtRules": ["media", "/^my-/"] }]),
            &pass,
            &fail,
        )
        .test();
    }

    #[test]
    fn ignore_at_rules_regex() {
        let pass = vec!["a { @my-at-rule print { b { c { top: 0; }}}}"];
        let fail = vec![reject_message(
            "a { @my_at_rule print { b { top: 0; }}}",
            None,
            expected(1),
        )];
        Tester::new(
            "max-nesting-depth",
            json!([1, { "ignoreAtRules": ["/^my-/"] }]),
            &pass,
            &fail,
        )
        .test();
    }

    #[test]
    fn ignore_rules() {
        let pass = vec![
            "a { b { top: 0; }}",
            "a { b { .my-selector { top: 0; }}}",
            "a { b { .my-selector { .some-selector { top: 0; }}}}",
            "a { .some-selector { b { top: 0; }}}",
            "a { b { .some-selector { .some-sel { .my-selector { top: 0; }}}}}",
            "a { .some-sel { .my-selector { top: 0; b { bottom: 0; }}}}",
            "a { b { .my-selector, .some-sel { top: 0; }}}",
        ];
        let fail = vec![
            reject_message("a { b { .my-selector c { top: 0; }}}", None, expected(1)),
            reject_message("a { b { c { top: 0; }}}", None, expected(1)),
            reject_message("a { .my-selector { b { c { top: 0; }}}}", None, expected(1)),
            reject_message(
                "a { b { .some-sel { .my-selector { .some-selector { c { top: 0; }}}}}}",
                None,
                expected(1),
            ),
            reject_message(
                "a { b { .not-ignore-selector { color: #64FFDA; }}}",
                None,
                expected(1),
            ),
            reject_message("a { b { .my-selector, c { top: 0; }}}", None, expected(1)),
            reject(
                ".foo {\n\t.baz {\n\t\t.my-selector {\n\t\t\topacity: 0.4;\n\t\t}\n\t\t.bar {\n\t\t\tcolor: red;\n\t\t}\n\t}\n}",
                None,
                expected(1),
                (6, 3, 8, 4),
            ),
        ];
        Tester::new(
            "max-nesting-depth",
            json!([1, { "ignoreRules": ["/^.some-sel/", ".my-selector"] }]),
            &pass,
            &fail,
        )
        .test();
    }

    #[test]
    fn ignore_rules_ampersand_with_pseudo_classes() {
        let pass = vec![
            "a {\n\tcolor: red;\n\t& { color: blue; }\n\tb {\n\t\tcolor: gray;\n\t\t& { color: white; }\n\t\t&:hover { color: orange; }\n\t\t&, &:hover { color: purple; }\n\t}\n}",
        ];
        Tester::new(
            "max-nesting-depth",
            json!([1, { "ignoreRules": ["&"], "ignore": ["pseudo-classes"] }]),
            &pass,
            &[],
        )
        .test();
    }

    #[test]
    fn ignore_rules_ampersand_only() {
        let fail = vec![reject(
            "a {\n\tcolor: red;\n\t& { color: blue; }\n\tb {\n\t\tcolor: gray;\n\t\t& { color: white; }\n\t\t&, &:hover { color: purple; }\n\t}\n}",
            None,
            expected(1),
            (7, 3, 7, 32),
        )];
        Tester::new(
            "max-nesting-depth",
            json!([1, { "ignoreRules": ["&"] }]),
            [],
            &fail,
        )
        .test();
    }

    #[test]
    fn ignore_rules_and_ignore_pseudo_classes_combined() {
        let pass = vec!["a { &:--custom-pseudo, .my-selector { b { top: 0; } } }"];
        Tester::new(
            "max-nesting-depth",
            json!([
                1,
                {
                    "ignoreRules": ["/^.some-sel/", ".my-selector"],
                    "ignorePseudoClasses": ["hover", "/^--custom-.*$/"],
                }
            ]),
            &pass,
            &[],
        )
        .test();
    }

    #[test]
    fn scss_nested_properties() {
        let pass = vec![".foo { .bar { margin: { bottom: 0; } } }"];
        Tester::new("max-nesting-depth", json!([1]), &pass, &[]).test();
    }

    #[test]
    fn edge_cases_and_regressions() {
        // 1. Ignored pseudo-class does not hide deeper nesting.
        Tester::new(
            "max-nesting-depth",
            json!([1, { "ignorePseudoClasses": ["hover"] }]),
            [],
            &[
                reject_message("a { &:hover { b { c {} } } }", None, expected(1)),
                // Non-`&:` pseudo-classes and compound/complex selectors are not exempt.
                reject_message("a { :hover { b { top: 0; } } }", None, expected(1)),
                reject_message("a { b:hover { c { top: 0; } } }", None, expected(1)),
                reject_message("a { &:hover c { b { top: 0; } } }", None, expected(1)),
                reject_message("a { &:visited:hover { b { top: 0; } } }", None, expected(1)),
            ],
        )
        .test();

        // 2. Top-level blockless `@media` must not be subtracted twice under `ignore: ["blockless-at-rules"]`.
        Tester::new(
            "max-nesting-depth",
            json!([1, { "ignore": ["blockless-at-rules"] }]),
            ["@media print { a { b { top: 0; } } }"],
            &[reject_message(
                "@media print { a { b { c { top: 0; } } } }",
                None,
                expected(1),
            )],
        )
        .test();

        // 3. Top-level rule matching `ignoreRules` must not reduce nesting depth of its descendants.
        Tester::new(
            "max-nesting-depth",
            json!([1, { "ignoreRules": [".my-selector"] }]),
            [".my-selector { a { top: 0; } }"],
            &[reject_message(
                ".my-selector { a { b { top: 0; } } }",
                None,
                expected(1),
            )],
        )
        .test();
    }
}
