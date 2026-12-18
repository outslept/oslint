//! Disallows selectors of lower specificity from coming after overriding selectors of higher
//! specificity (`no-descending-specificity`).
//!
//! # Checked Constructs
//! 1. **Style Rules with Declarations (`hasDeclaration`)**: Only checks standard style rules
//!    that contain declarations directly or inside nested at-rules.
//! 2. **Last Compound Selector Comparison (`lastCompoundSelectorWithoutPseudoClasses`)**:
//!    Normalizes and compares selectors that share the same final compound selector after
//!    stripping pseudo-classes (while preserving pseudo-elements such as `::before`, `:after`,
//!    and `::-webkit-slider-thumb`).
//! 3. **CSS Nesting Resolution (`resolveNestedSelectorsForRule`)**: Resolves nested selectors
//!    according to CSS Nesting (`@csstools/selector-resolve-nested`), wrapping complex or
//!    multi-selector parents in `:is(...)`.
//! 4. **At-Rule Context Isolation (`findAtRuleContext`)**: Evaluates each at-rule block in its
//!    own specificity comparison context.
use std::collections::HashMap;

use oxc_css_parser::{
    Allocator, ParserBuilder,
    ast::{
        ComplexSelector, ComplexSelectorChild, QualifiedRule, SelectorList, SimpleSelector,
        Statement,
    },
};
use serde_json::Value;

use super::selector_max_specificity::{Specificity, specificity};
use crate::{
    context::LintContext,
    lint::semantic::{AstKind, AstNode},
    rules::CssRule,
    utils::{
        LEVEL_ONE_AND_TWO_PSEUDO_ELEMENTS, OptionMatcher, ident_name, in_set_ignore_case,
        is_standard_syntax_rule, options_matches, parse_option_matchers,
        resolve_nested_rule_selectors,
    },
};

crate::define_oxstyle_rule! {
    /// Disallow selectors of lower specificity from coming after overriding selectors of
    /// higher specificity.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/no-descending-specificity>
    ///
    /// ### What it does
    ///
    /// Reports a selector that comes after a more specific selector with the same final
    /// compound selector (pseudo-classes are ignored, pseudo-elements are kept). Nested
    /// selectors are resolved against their parents first, and every at-rule block is
    /// compared separately. Only rules that contain declarations are checked.
    ///
    /// The `ignore` option accepts exact selectors or slash-delimited regexes;
    /// `"selectors-within-list"` skips rules whose selector list has more than one selector.
    ///
    /// ### Why is this bad?
    ///
    /// The later, less specific selector is overridden by the earlier one, so the order of
    /// the source no longer matches the order of the cascade, which is usually a mistake.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    ///
    /// ```css
    /// nav a { color: red; }
    /// a { color: blue; }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    ///
    /// ```css
    /// a { color: blue; }
    /// nav a { color: red; }
    /// ```
    ///
    /// ### Known differences from stylelint
    ///
    /// 1. A selector list with a trailing comma (`b a, {}`) and a selector without a block at
    ///    the end of the file are fatal syntax errors for the parser, so the rule never sees
    ///    them. The old text workarounds for both were removed.
    /// 2. Less guarded rules (`a when (@mode = huge) {}`) are not compared.
    /// 3. `naive-css-in-js` is not supported.
    /// 4. Specificity comes from `selector_max_specificity` and was not cross-checked against
    ///    `@csstools/selector-specificity`.
    "no-descending-specificity", suspicious,
    recommended = true,
    short_description = "Disallow selectors of lower specificity from coming after overriding selectors of higher specificity.";
    #[derive(Debug, Clone)]
    pub struct NoDescendingSpecificity {
        ignore: Vec<OptionMatcher>,
        ignore_selectors_within_list: bool,
    }
}

/// Formats the diagnostic message when a lower-specificity selector follows a higher-specificity one.
#[cfg(test)]
#[must_use]
pub fn expected_message(
    subsequent: &str,
    prior: &str,
    prior_line: usize,
    subsequent_resolved: Option<&str>,
    prior_resolved: Option<&str>,
) -> String {
    let sub_label = match subsequent_resolved.filter(|s| !s.is_empty() && *s != subsequent) {
        Some(res) => format!("\"{subsequent}\" (\"{res}\")"),
        None => format!("\"{subsequent}\""),
    };
    let prior_label = match prior_resolved.filter(|s| !s.is_empty() && *s != prior) {
        Some(res) => format!("\"{prior}\" (\"{res}\")"),
        None => format!("\"{prior}\""),
    };
    format!(
        "Expected selector {sub_label} to come before selector {prior_label}, at line {prior_line}"
    )
}

/// Returns `true` if `statements` contain at least one declaration directly or inside a nested at-rule.
fn has_declarations(statements: &[Statement<'_>]) -> bool {
    statements.iter().any(|stmt| match stmt {
        Statement::Declaration(_) => true,
        Statement::AtRule(rule) => rule
            .block
            .as_ref()
            .is_some_and(|block| has_declarations(block.statements)),
        _ => false,
    })
}

/// Computes the normalized comparison key for the final compound selector after stripping
/// pseudo-classes (while retaining Level 1/2/3/vendor pseudo-elements).
fn comparison_key(selector: &ComplexSelector<'_>, source: &str) -> Option<String> {
    let ComplexSelectorChild::CompoundSelector(compound) = selector.children.last()? else {
        return None;
    };
    let mut parts: Vec<_> = compound
        .children
        .iter()
        .filter_map(|node| {
            let pseudo_element = match node {
                SimpleSelector::PseudoClass(pseudo) => {
                    if !ident_name(&pseudo.name).is_some_and(|name| {
                        in_set_ignore_case(LEVEL_ONE_AND_TWO_PSEUDO_ELEMENTS, name)
                    }) {
                        return None;
                    }
                    true
                }
                SimpleSelector::PseudoElement(_) => true,
                _ => false,
            };
            let span = node.span();
            Some((
                pseudo_element,
                &source[span.start as usize..span.end as usize],
            ))
        })
        .collect();
    if parts.is_empty() {
        return None;
    }
    for segment in parts.split_mut(|(pseudo_element, _)| *pseudo_element) {
        segment.sort_unstable();
    }
    Some(parts.into_iter().map(|(_, raw)| raw).collect())
}

/// Recorded entry for a previously seen selector in the same comparison context.
struct Entry {
    label: String,
    specificity: Specificity,
    line: usize,
}

type Seen = HashMap<String, Vec<Entry>>;

impl CssRule for NoDescendingSpecificity {
    fn from_configuration(primary: Option<&Value>, secondary: Option<&Value>) -> Option<Self> {
        if primary?.as_bool() != Some(true) {
            return None;
        }
        let ignore = parse_option_matchers(secondary.and_then(Value::as_object), "ignore");
        Some(Self {
            ignore_selectors_within_list: options_matches(&ignore, "selectors-within-list"),
            ignore,
        })
    }

    // The comparison state (`Seen`) lives across rules, so the whole stylesheet is walked
    // from its root instead of dispatching per rule.
    fn run<'a>(&self, node: &AstNode<'a>, ctx: &mut LintContext<'a>) {
        let AstKind::Stylesheet(stylesheet) = node.kind() else {
            return;
        };
        self.check_statements(stylesheet.statements, &mut Seen::new(), None, ctx);
    }
}

impl NoDescendingSpecificity {
    /// Checks a single `QualifiedRule` and records its selectors in `seen`.
    fn check_rule<'a>(
        &self,
        rule: &QualifiedRule<'_>,
        resolved_selectors: &[String],
        seen: &mut Seen,
        ctx: &mut LintContext<'a>,
    ) {
        if (self.ignore_selectors_within_list && rule.selector.selectors.len() > 1)
            || !has_declarations(rule.block.statements)
        {
            return;
        }
        let source = ctx.source;
        let line = ctx.line_index.line_col(source, rule.span.start).0;
        for (i, sel) in rule.selector.selectors.iter().enumerate() {
            let raw = ctx.slice(sel.span).trim();
            if options_matches(&self.ignore, raw) {
                continue;
            }
            let resolved = resolved_selectors.get(i).map_or(raw, |s| s.as_str().trim());
            let mut compare = |selector: &ComplexSelector<'_>, sel_source: &str| {
                let Some(key) = comparison_key(selector, sel_source) else {
                    return;
                };
                let spec = specificity(selector);
                let entries = seen.entry(key).or_default();
                let label = if raw == resolved {
                    format!("\"{raw}\"")
                } else {
                    format!("\"{raw}\" (\"{resolved}\")")
                };
                if let Some(prev) = entries.iter().find(|prev| prev.specificity > spec) {
                    ctx.report(
                        Self::NAME,
                        sel.span,
                        format!(
                            "Expected selector {label} to come before selector {}, at line {}",
                            prev.label, prev.line
                        ),
                    );
                }
                entries.push(Entry {
                    label,
                    specificity: spec,
                    line,
                });
            };
            if raw == resolved {
                compare(sel, source);
            } else {
                let allocator = Allocator::default();
                if let Ok(list) = ParserBuilder::new(&allocator, resolved)
                    .build()
                    .parse::<SelectorList>()
                {
                    for selector in list.selectors {
                        compare(selector, resolved);
                    }
                }
            }
        }
    }

    /// Recursively walks `statements`, maintaining the current at-rule `seen` context and
    /// resolved ancestor selector list.
    fn check_statements<'a>(
        &self,
        statements: &[Statement<'_>],
        seen: &mut Seen,
        parent_selectors: Option<&[String]>,
        ctx: &mut LintContext<'a>,
    ) {
        for stmt in statements {
            match stmt {
                Statement::QualifiedRule(rule) => {
                    if !is_standard_syntax_rule(ctx.source, rule) {
                        continue;
                    }
                    let resolved =
                        resolve_nested_rule_selectors(rule, parent_selectors, ctx.source);
                    self.check_rule(rule, &resolved, seen, ctx);
                    if !rule.block.statements.is_empty() {
                        self.check_statements(rule.block.statements, seen, Some(&resolved), ctx);
                    }
                }
                Statement::AtRule(rule) => {
                    if let Some(block) = &rule.block {
                        self.check_statements(
                            block.statements,
                            &mut Seen::new(),
                            parent_selectors,
                            ctx,
                        );
                    }
                }
                _ => {}
            }
        }
    }
}

crate::impl_rule_runner!(NoDescendingSpecificity, run = [Stylesheet]);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{Tester, reject, reject_message, reject_warnings};
    use serde_json::json;

    const RULE_NAME: &str = NoDescendingSpecificity::NAME;

    #[test]
    fn stylelint_official_default_config() {
        let pass = vec![
            "a { color: red; } b a { color: red; }",
            "a b { color: red; } a b a b a b a b a b a b { color: red; }",
            "a { color: red; } a b { color: red; }",
            "a { color: red; } a + a { color: red; }",
            "a { color: red; } a[foo] { color: red; }",
            "a[foo] { color: red; } a { color: red; }",
            "a { b { color: red; } } c + b { color: red; }",
            "b a { color: red; } @media print { a { color: red; } }",
            "a { color: red; } a::after { color: red; }",
            "a { color: red; } a:hover { color: red; }",
            "a:hover { color: red; } a:hover::before { color: red; }",
            "a:hover::before { color: red; } a:hover { color: red; }",
            "a:not(.foo):hover { color: red; } a::before { color: red; }",
            "a::before { color: red; } a:not(.foo):hover { color: red; } ",
            "a::before { color: red; } a { color: red; } a:hover a:hover::before { color: red; } ",
            ".m:hover { color: red; } .b { color: red; }",
            ".menu:hover { color: red; } .burger { color: red; }",
            ".foo.bar, .foo.bar:focus { @mixin: foo; } .baz.bar, .baz.bar:focus {}",
            // Commented out: `.selector, { color: red; }` has a trailing comma, which is a
            // fatal syntax error for the parser. See "Known differences from stylelint".
            ".a:not(.b) .c:matches(.d, .e) .f:unknown(.g, .h) { color: red; } .a { color: red; }",
            ":is(.buildResultsSummaryTable) span { color: red; } :is(.buildResultsSummaryTable) span:nth-child(2) { color: red; }",
            "a:hover { color: red; } a::before { color: red; }",
            "a:hover { color: red; } a::-webkit-slider-thumb { color: red; }",
            "p::-moz-focus-inner { color: red; } p { color: red; }",
            ":where(a :is(b, i)) { color: red; } :where(a) { color: red; }",
            "a :where(a, b) { color: red; } :where(c, d) { color: red; }",
            "a b :is(.foo) { color: red; } a :is(.bar) { color: red; }",
            ":is(.foo) { color: red; } :host { .bar { color: red; } }",
            "a { .foo.bar & { color: red; } } b { .foo & { color: red; } }",
            ".foo { & h2 { & + p { color: red; } } } h1 { & h2 { & + #baz { color: red; } } }",
            "b a {} a {}",
            "b a, b aa, b aaa { color: red; }\n/* stylelint-disable-next-line no-descending-specificity */\na, /* stylelint-disable-next-line no-descending-specificity */\naa,\n/* stylelint-disable-next-line no-descending-specificity */\naaa\n{ color: red; }",
            "a { b, & { i { color: red; } } }",
            "a { i { color: red; &:hover { color: red; } } } b { i { color: red; &:hover { color: red; } } }",
            ".tng-button {\n\t&:where(:not(.is-md, .is-lg)),\n\t.is-sm {\n\t\t.tng-icon {\n\t\t\tcolor: red;\n\t\t}\n\t}\n}",
            "nav {\n\ta {\n\t\tcolor: green;\n\t\t&:hover {\n\t\t\tbackground-color: #ccc;\n\t\t}\n\t}\n}\naside {\n\ta {\n\t\tcolor: blue;\n\t\t&:hover {\n\t\t\ttext-decoration: underline;\n\t\t}\n\t}\n}",
            ".foo.bar { color: red; } .bar.foo { color: red; }",
        ];
        let fail = vec![
            reject(
                "b a { color: red; } a { color: red; }",
                None,
                expected_message("a", "b a", 1, None, None),
                (1, 21, 1, 22),
            ),
            // Commented out: `b a, { color: red; } a, { color: red; }` has trailing commas,
            // which are a fatal syntax error for the parser. Expected: `a` before `b a`,
            // (1, 22, 1, 23).
            reject(
                "a + a { color: red; } a { color: red; }",
                None,
                expected_message("a", "a + a", 1, None, None),
                (1, 23, 1, 24),
            ),
            reject(
                "b > a[foo] { color: red; } a[foo] { color: red; }",
                None,
                expected_message("a[foo]", "b > a[foo]", 1, None, None),
                (1, 28, 1, 34),
            ),
            reject(
                "e > f, b + e + a { color: red; } c { color: red; } a d { color: red; } z, f + a, y { color: red; }",
                None,
                expected_message("f + a", "b + e + a", 1, None, None),
                (1, 75, 1, 80),
            ),
            reject(
                "a { & > b { color: red; } } b { color: red; }",
                None,
                expected_message("b", "& > b", 1, None, Some("a > b")),
                (1, 29, 1, 30),
            ),
            reject(
                "b a { color: red; } @media print { #c a { color: red; } a { color: red; } }",
                None,
                expected_message("a", "#c a", 1, None, None),
                (1, 57, 1, 58),
            ),
            reject(
                "a:hover { color: red; } a { color: red; } ",
                None,
                expected_message("a", "a:hover", 1, None, None),
                (1, 25, 1, 26),
            ),
            // Commented out: the stylelint case ends with a dangling `a:hover ` (no block),
            // which is a fatal syntax error for the parser. The same check without the tail
            // is in `compares_last_compounds_without_pseudo_classes`.
            reject(
                "#foo .bar.baz { color: red; } .baz.bar { color: red; }",
                None,
                expected_message(".baz.bar", "#foo .bar.baz", 1, None, None),
                (1, 31, 1, 39),
            ),
            reject(
                "a { b:first-of-type { &:hover i::after { color: red; } } b:last-of-type { i::after { color: red; } } }",
                None,
                expected_message(
                    "i::after",
                    "&:hover i::after",
                    1,
                    Some(":is(a b:last-of-type) i::after"),
                    Some(":is(a b:first-of-type):hover i::after"),
                ),
                (1, 75, 1, 83),
            ),
            reject_warnings(
                ".a .b .c { color: red; } .b .c { color: red; } .c { color: red; }",
                None,
                vec![
                    (
                        expected_message(".b .c", ".a .b .c", 1, None, None),
                        (1, 26, 1, 31),
                    ),
                    (
                        expected_message(".c", ".a .b .c", 1, None, None),
                        (1, 48, 1, 50),
                    ),
                ],
            ),
            reject_warnings(
                ".a .b .c { color: red; } .b .c { color: red; } .c { color: red; } .d .b .c { color: red; } .b .c { color: red; } .c { color: red; }",
                None,
                vec![
                    (
                        expected_message(".b .c", ".a .b .c", 1, None, None),
                        (1, 26, 1, 31),
                    ),
                    (
                        expected_message(".c", ".a .b .c", 1, None, None),
                        (1, 48, 1, 50),
                    ),
                    (
                        expected_message(".b .c", ".a .b .c", 1, None, None),
                        (1, 92, 1, 97),
                    ),
                    (
                        expected_message(".c", ".a .b .c", 1, None, None),
                        (1, 114, 1, 116),
                    ),
                ],
            ),
            reject_warnings(
                "a { .foo.bar & { color: red; } } a { color: red; .foo & { color: red; } }",
                None,
                vec![
                    (
                        expected_message("a", ".foo.bar &", 1, None, Some(".foo.bar a")),
                        (1, 34, 1, 35),
                    ),
                    (
                        expected_message(
                            ".foo &",
                            ".foo.bar &",
                            1,
                            Some(".foo a"),
                            Some(".foo.bar a"),
                        ),
                        (1, 50, 1, 56),
                    ),
                ],
            ),
            reject(
                ".foo { & h2 { @media { color: red; } } } h1 { & h2 { @media { color: blue; } } }",
                None,
                expected_message("& h2", "& h2", 1, Some("h1 h2"), Some(".foo h2")),
                (1, 47, 1, 51),
            ),
            reject_warnings(
                "b a, b aa, b aaa { color: red; }\n/* a comment */\na, /* a comment */\naa,\n/* a comment */\naaa\n{ color: red; }",
                None,
                vec![
                    (expected_message("a", "b a", 1, None, None), (3, 1, 3, 2)),
                    (expected_message("aa", "b aa", 1, None, None), (4, 1, 4, 3)),
                    (
                        expected_message("aaa", "b aaa", 1, None, None),
                        (6, 1, 6, 4),
                    ),
                ],
            ),
            reject(
                "a {color: red }\n/* a comment */\nb:hover { color: red; }\nc { color: red; }\n/* b comment */\nb { color: red; }",
                None,
                expected_message("b", "b:hover", 3, None, None),
                (6, 1, 6, 2),
            ),
        ];
        Tester::new(RULE_NAME, json!(true), &pass, &fail).test();
    }

    #[test]
    fn scss_syntax() {
        Tester::new(
            RULE_NAME,
            json!(true),
            [
                ".foo { &--a, &--a#{&}--b {  div { color: red; } } }",
                "a,\n// comment2\nb { color: red; }",
            ],
            [],
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }

    #[test]
    fn less_syntax() {
        Tester::new(
            RULE_NAME,
            json!(true),
            ["a,\n// comment2\nb { color: red; }"],
            [],
        )
        .with_custom_syntax("postcss-less")
        .test();
    }

    #[test]
    fn stylelint_official_ignore_selectors_within_list() {
        let pass = vec![
            "b a { color: red; } h1, h2, h3, a { color: red; }",
            "b a { color: red; } a, h1, h2, h3 { color: red; }",
        ];
        let fail = vec![reject(
            "b a { color: red; } h1 { color: red; } h2 { color: red; } h3 { color: red; } a { color: red; }",
            None,
            expected_message("a", "b a", 1, None, None),
            (1, 78, 1, 79),
        )];
        Tester::new(
            RULE_NAME,
            json!([true, { "ignore": ["selectors-within-list"] }]),
            &pass,
            &fail,
        )
        .test();
    }

    #[test]
    fn includes_previous_selector_line() {
        let fail = [reject_message(
            "#a .bar { color: red; }\n.foo .bar { color: blue; }",
            None,
            "Expected selector \".foo .bar\" to come before selector \"#a .bar\", at line 1",
        )];
        Tester::new(RULE_NAME, json!(true), [], &fail).test();
    }

    #[test]
    fn compares_last_compounds_without_pseudo_classes() {
        Tester::new(
            RULE_NAME,
            json!(true),
            ["a:hover::before { color: red; } a:hover { color: red; }"],
            [
                reject(
                    "a:hover::before { color: red; } a::before { color: red; } a { color: red; }",
                    None,
                    "Expected selector \"a::before\" to come before selector \"a:hover::before\", at line 1",
                    (1, 33, 1, 42),
                ),
                reject_message(
                    "#a .foo.bar { color: red; } .bar.foo { color: blue; }",
                    None,
                    "Expected selector \".bar.foo\" to come before selector \"#a .foo.bar\", at line 1",
                ),
            ],
        )
        .test();
    }

    #[test]
    fn compares_resolved_selectors_within_the_same_at_rule_context() {
        Tester::new(
            RULE_NAME,
            json!(true),
            [
                "b a {} a {}",
                "@media print { b a { color: red; } } a { color: blue; }",
            ],
            [
                reject_message(
                    "a { & > b { color: red; } } b { color: blue; }",
                    None,
                    "Expected selector \"b\" to come before selector \"& > b\" (\"a > b\"), at line 1",
                ),
                reject_message(
                    ".foo { & h2 { @media { color: red; } } } h1 { & h2 { @media { color: blue; } } }",
                    None,
                    "Expected selector \"& h2\" (\"h1 h2\") to come before selector \"& h2\" (\".foo h2\"), at line 1",
                ),
            ],
        )
        .test();
    }

    #[test]
    fn ignores_configured_selectors() {
        Tester::new(
            RULE_NAME,
            json!([true, {"ignore": ["#a .bar", "/^\\.foo/"]}]),
            ["#a .bar { color: red; } .foo .bar { color: blue; }"],
            &[],
        )
        .test();
        Tester::new(
            RULE_NAME,
            json!([true, {"ignore": ["selectors-within-list"]}]),
            [
                "#a .bar, .foo .bar { color: red; } .bar { color: blue; }",
                "b a { color: red; } a, b { color: blue; }",
            ],
            &[],
        )
        .test();
    }
}
