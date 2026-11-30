//! Limits the specificity of selectors (`selector-max-specificity`).
//!
//! # Checked Constructs
//!
//! 1. **Standard style rules and resolved nested selectors**: Resolves CSS and
//!    preprocessor nesting (`&`, `@scope`, `@media`, etc.) per
//!    `resolveNestedSelectorsForRule` and computes the `[a, b, c]` specificity
//!    tuple of each resolved selector per `@csstools/selector-specificity`.
//! 2. **Functional pseudo-classes and pseudo-elements**: Accounts for
//!    `:where()` (`0,0,0`), `:is()` / `:not()` / `:matches()` / `:-moz-any()` /
//!    `:-webkit-any()` / `:has()` (maximum argument specificity),
//!    `:nth-child(... of S)` / `:nth-last-child(... of S)`, `:host()` /
//!    `:host-context()`, `::slotted()`, and CSS1/CSS2 legacy single-colon
//!    pseudo-elements (`:before`, `:after`, `:first-line`, `:first-letter`).
//! 3. **Non-standard exclusions**: Skips keyframe blocks, Less detached
//!    rulesets, Less mixins, and rules (or nested children of rules) whose
//!    selectors contain preprocessor interpolations (`#{...}`, `@{...}`).

use oxc_css_parser::{
    Allocator, ParserBuilder, Span,
    ast::{
        ComplexSelector, ComplexSelectorChild, CompoundSelector, PseudoClassSelectorArgKind as Arg,
        PseudoElementSelectorArgKind, QualifiedRule, SelectorList, SimpleSelector, TypeSelector,
    },
};

use super::selector_no_qualifying_type::resolve_nested_selectors;
use crate::{
    context::{AstParent, LintContext},
    rules::Rule,
    utils::{
        LEVEL_ONE_AND_TWO_PSEUDO_ELEMENTS, ident_name, in_set_ignore_case, is_standard_syntax_rule,
    },
};

/// Returns `true` if the current rule is nested inside a `QualifiedRule` or `@scope` at-rule.
pub(super) fn is_nested(ctx: &LintContext<'_>) -> bool {
    ctx.ancestors.iter().any(|parent| {
        matches!(parent, AstParent::QualifiedRule(_))
            || matches!(parent, AstParent::AtRule(rule) if rule.name.name.eq_ignore_ascii_case("scope"))
    })
}

/// Three-component selector specificity `(a, b, c)`.
pub(super) type Specificity = (u64, u64, u64);

#[inline]
fn add((a, b, c): Specificity, (x, y, z): Specificity) -> Specificity {
    (a + x, b + y, c + z)
}

/// Returns the highest specificity among all selectors in `list`.
fn max_specificity(list: &SelectorList<'_>) -> Specificity {
    list.selectors
        .iter()
        .map(specificity)
        .max()
        .unwrap_or_default()
}

/// Computes the `(a, b, c)` specificity of a [`ComplexSelector`].
pub(super) fn specificity(selector: &ComplexSelector<'_>) -> Specificity {
    selector
        .children
        .iter()
        .filter_map(|child| match child {
            ComplexSelectorChild::CompoundSelector(compound) => {
                Some(compound_specificity(compound))
            }
            ComplexSelectorChild::Combinator(_) => None,
        })
        .fold(Specificity::default(), add)
}

/// Computes the `(a, b, c)` specificity of a [`CompoundSelector`].
fn compound_specificity(compound: &CompoundSelector<'_>) -> Specificity {
    compound
        .children
        .iter()
        .map(simple_specificity)
        .fold(Specificity::default(), add)
}

/// Computes the `(a, b, c)` specificity of a single [`SimpleSelector`].
fn simple_specificity(node: &SimpleSelector<'_>) -> Specificity {
    match node {
        SimpleSelector::Id(_) => (1, 0, 0),
        SimpleSelector::Class(_) | SimpleSelector::Attribute(_) => (0, 1, 0),
        SimpleSelector::Type(TypeSelector::TagName(_)) => (0, 0, 1),
        SimpleSelector::PseudoElement(pseudo) => {
            if let Some(arg) = &pseudo.arg
                && let PseudoElementSelectorArgKind::CompoundSelector(compound) = &arg.kind
                && ident_name(&pseudo.name).is_some_and(|name| name.eq_ignore_ascii_case("slotted"))
            {
                return add((0, 0, 1), compound_specificity(compound));
            }
            (0, 0, 1)
        }
        SimpleSelector::PseudoClass(pseudo) => {
            let Some(name) = ident_name(&pseudo.name) else {
                return (0, 0, 0);
            };
            if in_set_ignore_case(LEVEL_ONE_AND_TWO_PSEUDO_ELEMENTS, name) {
                return (0, 0, 1);
            }
            let arg = pseudo.arg.as_ref().map(|arg| &arg.kind);
            match name.to_ascii_lowercase().as_str() {
                "where" => (0, 0, 0),
                "is" | "not" | "matches" | "-moz-any" | "-webkit-any" | "has" | "host"
                | "host-context" => {
                    let argument = match arg {
                        Some(Arg::SelectorList(list)) => max_specificity(list),
                        Some(Arg::RelativeSelectorList(list)) => list
                            .selectors
                            .iter()
                            .map(|relative| specificity(&relative.complex_selector))
                            .max()
                            .unwrap_or_default(),
                        Some(Arg::CompoundSelectorList(list)) => list
                            .selectors
                            .iter()
                            .map(compound_specificity)
                            .max()
                            .unwrap_or_default(),
                        _ => (0, 0, 0),
                    };
                    let host = name.eq_ignore_ascii_case("host")
                        || name.eq_ignore_ascii_case("host-context");
                    add((0, u64::from(host), 0), argument)
                }
                "nth-child" | "nth-last-child" => {
                    let argument = match arg {
                        Some(Arg::Nth(nth)) => nth
                            .matcher
                            .as_ref()
                            .and_then(|m| m.selector.as_ref())
                            .map(max_specificity)
                            .unwrap_or_default(),
                        _ => (0, 0, 0),
                    };
                    add((0, 1, 0), argument)
                }
                _ => (0, 1, 0),
            }
        }
        _ => (0, 0, 0),
    }
}

/// Formats the diagnostic message when a selector exceeds the configured specificity.
#[must_use]
pub fn expected_message(selector: &str, max: &str, resolved_selector: Option<&str>) -> String {
    match resolved_selector.filter(|resolved| !resolved.is_empty() && *resolved != selector) {
        Some(resolved) => {
            format!("Too high specificity in \"{selector}\" (\"{resolved}\"), maximum \"{max}\"")
        }
        None => format!("Too high specificity in \"{selector}\", maximum \"{max}\""),
    }
}

crate::define_stx_lint! {
    /// Limits the specificity of each selector.
    ///
    /// Set to three comma-separated non-negative integers in a string: IDs, classes
    /// (including attributes and pseudo-classes), and types (including pseudo-elements).
    /// Nested selectors are resolved before comparison. Does not fix violations.
    ///
    /// Example: `.a:not(.b, .c) {}` exceeds `"0,1,0"`.
    "selector-max-specificity", restriction;

    #[derive(Debug, Default, Clone)]
    pub struct SelectorMaxSpecificity {
        /// Maximum allowed `(a, b, c)` specificity tuple.
        max: Specificity,
        /// Raw `"a,b,c"` configuration string for diagnostic messages.
        raw: String,
    }
}

impl SelectorMaxSpecificity {
    /// Constructs the rule from its primary `"a,b,c"` configuration string.
    #[must_use]
    pub fn from_config(p: &serde_json::Value) -> Option<Self> {
        let raw = p.as_str()?;
        let parts: Vec<u64> = raw
            .split(',')
            .map(|s| s.trim().parse().ok())
            .collect::<Option<_>>()?;
        if parts.len() != 3 {
            return None;
        }
        Some(Self {
            max: (parts[0], parts[1], parts[2]),
            raw: raw.to_string(),
        })
    }
}

impl Rule for SelectorMaxSpecificity {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn check_qualified_rule<'a>(&self, rule: &'a QualifiedRule<'a>, ctx: &mut LintContext<'a>) {
        if ctx.in_keyframes()
            || ctx.less_detached_depth > 0
            || !is_standard_syntax_rule(ctx.source, rule)
            || ctx.ancestors.iter().any(|parent| {
                matches!(
                    parent,
                    AstParent::QualifiedRule(ancestor)
                        if !is_standard_syntax_rule(ctx.source, ancestor)
                )
            })
        {
            return;
        }

        let resolved = is_nested(ctx).then(|| resolve_nested_selectors(rule, ctx));
        for (i, sel) in rule.selector.selectors.iter().enumerate() {
            let (stripped_span, raw) = strip_selector_span(ctx.source, sel.span);
            let resolved_str = resolved
                .as_ref()
                .and_then(|selectors| selectors.get(i))
                .map_or(raw, |s| s.trim());

            let spec = if raw == resolved_str {
                specificity(sel)
            } else {
                let allocator = Allocator::default();
                let Ok(list) = ParserBuilder::new(&allocator, resolved_str)
                    .build()
                    .parse::<SelectorList>()
                else {
                    continue;
                };
                max_specificity(&list)
            };

            if spec > self.max {
                ctx.report(
                    self.name(),
                    stripped_span,
                    expected_message(
                        raw,
                        &self.raw,
                        (raw != resolved_str).then_some(resolved_str),
                    ),
                );
            }
        }
    }
}

/// Computes the trimmed span and slice of a selector (`getStrippedSelectorSource`).
fn strip_selector_span(source: &str, span: Span) -> (Span, &str) {
    let raw = &source[span.start as usize..span.end as usize];
    let trimmed_start = raw.trim_start();
    let leading = raw.len() - trimmed_start.len();
    let trimmed = trimmed_start.trim_end();
    let new_start = span.start + leading as u32;
    let new_end = new_start + trimmed.len() as u32;
    (
        Span {
            start: new_start,
            end: new_end,
        },
        trimmed,
    )
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::expected_message;
    use crate::tester::{Tester, reject, reject_message, reject_warnings};

    const NAME: &str = super::SelectorMaxSpecificity::NAME;

    fn expected(selector: &str, max: &str) -> String {
        expected_message(selector, max, None)
    }

    fn expected_resolved(selector: &str, max: &str, resolved: &str) -> String {
        expected_message(selector, max, Some(resolved))
    }

    #[test]
    fn max_0_1_0() {
        let pass = [
            ".ab {}",
            "span a {}",
            ":not(.b) {}",
            ":not(.b, .c) {}",
            ":matches(.b) {}",
            ":matches(.b, .c) {}",
            "div div div div div div div div div div div {}",
            "z z z z z z z z z z z z z z z z z z z z z z z z z z z z z z z z z z z z z z z z z z z z z z z z z z z z z z z z z z z z z z z z z z z z z z z z z z z z z z z z z z z z z z z z z z z z z z z z z z z z z {}",
            ":root { --foo: 1px; }",
            "html { --foo: 1px; }",
            ":root { --custom-property-set: {} }",
            "html { --custom-property-set: {} }",
            ":where(.ab .ab) {}",
            ":is(.ab) {}",
            ":nth-child(2n + 1) {}",
            "[value] {}",
            "/* stylelint-disable-next-line selector-max-specificity */\n.ab .ab, /* stylelint-disable-next-line selector-max-specificity */\n.ab .ab,\n/* stylelint-disable-next-line selector-max-specificity */\n.ab .ab\n{}",
            ".foo { @scope (.bar) { .baz {} } }",
        ];
        let fail = [
            reject(
                ".ab .ab {}",
                None,
                expected(".ab .ab", "0,1,0"),
                (1, 1, 1, 8),
            ),
            reject(
                ".ab span {}",
                None,
                expected(".ab span", "0,1,0"),
                (1, 1, 1, 9),
            ),
            reject(
                ".a:not(.b) {}",
                None,
                expected(".a:not(.b)", "0,1,0"),
                (1, 1, 1, 11),
            ),
            reject(
                ".a:not(.b, .c) {}",
                None,
                expected(".a:not(.b, .c)", "0,1,0"),
                (1, 1, 1, 15),
            ),
            reject(
                ":not(.b, .c.d) {}",
                None,
                expected(":not(.b, .c.d)", "0,1,0"),
                (1, 1, 1, 15),
            ),
            reject(
                ".a:matches(.b) {}",
                None,
                expected(".a:matches(.b)", "0,1,0"),
                (1, 1, 1, 15),
            ),
            reject(
                ".a:matches(.b, .c) {}",
                None,
                expected(".a:matches(.b, .c)", "0,1,0"),
                (1, 1, 1, 19),
            ),
            reject(
                ":matches(.b, .c.d) {}",
                None,
                expected(":matches(.b, .c.d)", "0,1,0"),
                (1, 1, 1, 19),
            ),
            reject(
                ":is(.ab .ab) {}",
                None,
                expected(":is(.ab .ab)", "0,1,0"),
                (1, 1, 1, 13),
            ),
            reject(
                ".foo:nth-child(2n + 1) {}",
                None,
                expected(".foo:nth-child(2n + 1)", "0,1,0"),
                (1, 1, 1, 23),
            ),
            reject(
                ":nth-child(2n + 1 of .foo) {}",
                None,
                expected(":nth-child(2n + 1 of .foo)", "0,1,0"),
                (1, 1, 1, 27),
            ),
            reject(
                ".a [value] {}",
                None,
                expected(".a [value]", "0,1,0"),
                (1, 1, 1, 11),
            ),
            reject(
                ".foo { .bar {} }",
                None,
                expected_resolved(".bar", "0,1,0", ".foo .bar"),
                (1, 8, 1, 12),
            ),
            reject_warnings(
                "#foo, .bar { & .baz {} }",
                None,
                vec![
                    (expected("#foo", "0,1,0"), (1, 1, 1, 5)),
                    (
                        expected_resolved("& .baz", "0,1,0", ":is(#foo,.bar) .baz"),
                        (1, 14, 1, 20),
                    ),
                ],
            ),
            reject_warnings(
                "/* a comment */\n.ab .ab, /* a comment */\n.ab .ab,\n/* a comment */\n.ab .ab\n{}",
                None,
                vec![
                    (expected(".ab .ab", "0,1,0"), (2, 1, 2, 8)),
                    (expected(".ab .ab", "0,1,0"), (3, 1, 3, 8)),
                    (expected(".ab .ab", "0,1,0"), (5, 1, 5, 8)),
                ],
            ),
        ];
        Tester::new(NAME, json!(["0,1,0"]), pass, fail).test();

        Tester::new(
            NAME,
            json!(["0,1,0"]),
            [".foo() {\n&.bar {}}", ".foo(@a, @b) {\n&.bar {}}"],
            [],
        )
        .with_custom_syntax("postcss-less")
        .test();
    }

    #[test]
    fn max_0_3_0() {
        let pass = [
            ".ab {}",
            ".ab .cd {}",
            ".ab .cd span {}",
            ".cd div span {}",
            ".cd .de div span a {}",
            ".cd .de div span a > b {}",
            ".cd .de, .cd .ef > b {}",
        ];
        let fail = [
            reject(
                "#jubjub {}",
                None,
                expected("#jubjub", "0,3,0"),
                (1, 1, 1, 8),
            ),
            reject(
                ".thing div .thing .sausages {}",
                None,
                expected(".thing div .thing .sausages", "0,3,0"),
                (1, 1, 1, 28),
            ),
            reject(
                ".thing div .thing, .sausages .burgers .bacon a {}",
                None,
                expected(".sausages .burgers .bacon a", "0,3,0"),
                (1, 20, 1, 47),
            ),
        ];
        Tester::new(NAME, json!(["0,3,0"]), pass, fail).test();
    }

    #[test]
    fn max_0_2_1() {
        let pass = [
            ".cd .de,\n.cd .ef > b {}",
            ".cd { .de {} }",
            "div:hover { .de {} }",
            ".ab, .cd { & > .de {} }",
            ".cd { .de > & {} }",
            ".cd { @media print { .de {} } }",
            "@media print { .cd { .de {} } }",
        ];
        let fail = [
            reject(
                ".thing div .thing,\n.sausages .burgers .bacon a {}",
                None,
                expected(".sausages .burgers .bacon a", "0,2,1"),
                (2, 1, 2, 28),
            ),
            reject(
                ".cd { .de { .fg {} } }",
                None,
                expected_resolved(".fg", "0,2,1", ":is(.cd .de) .fg"),
                (1, 13, 1, 16),
            ),
            reject(
                ".cd { .de { & > .fg {} } }",
                None,
                expected_resolved("& > .fg", "0,2,1", ":is(.cd .de) > .fg"),
                (1, 13, 1, 20),
            ),
            reject(
                ".cd { .de { &:hover > .fg {} } }",
                None,
                expected_resolved("&:hover > .fg", "0,2,1", ":is(.cd .de):hover > .fg"),
                (1, 13, 1, 26),
            ),
            reject(
                ".cd { .de { .fg > & {} } }",
                None,
                expected_resolved(".fg > &", "0,2,1", ".fg > :is(.cd .de)"),
                (1, 13, 1, 20),
            ),
            reject(
                ".cd { @media print { .de { & + .fg {} } } }",
                None,
                expected_resolved("& + .fg", "0,2,1", ":is(.cd .de) + .fg"),
                (1, 28, 1, 35),
            ),
            reject(
                "@media print { li { & + .ab, .ef.ef { .cd {} } } }",
                None,
                expected_resolved(".cd", "0,2,1", ":is(li + .ab,li .ef.ef) .cd"),
                (1, 39, 1, 42),
            ),
        ];
        Tester::new(NAME, json!(["0,2,1"]), pass, fail).test();
    }

    #[test]
    fn max_0_4_1() {
        let pass = [".cd .de {& .fg {}}"];
        let fail = [
            reject(
                ".thing .thing2 {&.nested {#pop {}}}",
                None,
                expected_resolved("#pop", "0,4,1", ".nested:is(.thing .thing2) #pop"),
                (1, 27, 1, 31),
            ),
            reject(
                ".thing .thing2 {#here & {}}",
                None,
                expected_resolved("#here &", "0,4,1", "#here :is(.thing .thing2)"),
                (1, 17, 1, 24),
            ),
            reject(
                ".thing .thing2 .thing3 .thing4 {a.here & {}}",
                None,
                expected_resolved(
                    "a.here &",
                    "0,4,1",
                    "a.here :is(.thing .thing2 .thing3 .thing4)",
                ),
                (1, 33, 1, 41),
            ),
            reject_warnings(
                ".a { #b { #c {} } }",
                None,
                vec![
                    (expected_resolved("#b", "0,4,1", ".a #b"), (1, 6, 1, 8)),
                    (
                        expected_resolved("#c", "0,4,1", ":is(.a #b) #c"),
                        (1, 11, 1, 13),
                    ),
                ],
            ),
        ];
        Tester::new(NAME, json!(["0,4,1"]), pass, fail).test();
    }

    #[test]
    fn max_1_0_1() {
        let pass = ["#foo a {}", "#foo, .bar { a {}}"];
        let fail = [reject(
            ".bar { #foo, a {}} ",
            None,
            expected_resolved("#foo", "1,0,1", ".bar #foo"),
            (1, 8, 1, 12),
        )];
        Tester::new(NAME, json!(["1,0,1"]), pass, fail).test();
    }

    #[test]
    fn scss_max_0_1_1() {
        let pass = [
            "#hello #{$test} {}",
            "@each $a in $b { .#{ map-get($a, b) } { c {} } }",
        ];
        let fail = [
            reject(
                ".ab .ab { @include test {} }",
                None,
                expected(".ab .ab", "0,1,1"),
                (1, 1, 1, 8),
            ),
            reject(
                ".a:not(.b) { @include test {} }",
                None,
                expected(".a:not(.b)", "0,1,1"),
                (1, 1, 1, 11),
            ),
            reject(
                ".a:not(.b, .c) { @include test {} }",
                None,
                expected(".a:not(.b, .c)", "0,1,1"),
                (1, 1, 1, 15),
            ),
            reject(
                ":not(.b, .c.d) { @include test {} }",
                None,
                expected(":not(.b, .c.d)", "0,1,1"),
                (1, 1, 1, 15),
            ),
            reject(
                ".a:matches(.b) { @include test {} }",
                None,
                expected(".a:matches(.b)", "0,1,1"),
                (1, 1, 1, 15),
            ),
            reject(
                ".a:matches(.b, .c) { @include test {} }",
                None,
                expected(".a:matches(.b, .c)", "0,1,1"),
                (1, 1, 1, 19),
            ),
            reject(
                ":matches(.b, .c.d) { @include test {} }",
                None,
                expected(":matches(.b, .c.d)", "0,1,1"),
                (1, 1, 1, 19),
            ),
            reject(
                "@include test { .ab .ab {} }",
                None,
                expected(".ab .ab", "0,1,1"),
                (1, 17, 1, 24),
            ),
        ];
        Tester::new(NAME, json!(["0,1,1"]), pass, fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn scss_max_0_3_0() {
        let pass = [".navigation__item:nth-of-type(4n) .navigation__sub-list {}"];
        Tester::new(NAME, json!(["0,3,0"]), pass, [])
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn less_max_0_1_1() {
        let pass = ["#hello @{test} {}"];
        Tester::new(NAME, json!(["0,1,1"]), pass, [])
            .with_custom_syntax("postcss-less")
            .test();
    }

    #[test]
    fn counts_functional_pseudos() {
        Tester::new(
            NAME,
            json!(["0,1,0"]),
            [
                ":not(.a, .b) {}",
                ":matches(.a, .b) {}",
                ":is(.a) {}",
                ":where(#a p) {}",
                ":nth-child(2n + 1) {}",
            ],
            [
                reject_message(
                    ".a:not(.b, .c) {}",
                    None,
                    "Too high specificity in \".a:not(.b, .c)\", maximum \"0,1,0\"",
                ),
                reject_message(
                    ":has(> .a.b) {}",
                    None,
                    "Too high specificity in \":has(> .a.b)\", maximum \"0,1,0\"",
                ),
                reject_message(
                    ":nth-child(2n of .a) {}",
                    None,
                    "Too high specificity in \":nth-child(2n of .a)\", maximum \"0,1,0\"",
                ),
            ],
        )
        .test();
    }

    #[test]
    fn checks_resolved_specificity_at_the_original_selector() {
        Tester::new(
            NAME,
            json!(["0,2,0"]),
            [".a, .b { & .c {} }", "@scope (#id) { .a {} }"],
            [reject(
                ".a { .b { & > .c {} } }",
                None,
                "Too high specificity in \"& > .c\" (\":is(.a .b) > .c\"), maximum \"0,2,0\"",
                (1, 11, 1, 17),
            )],
        )
        .test();
    }

    #[test]
    fn skips_interpolated_selectors() {
        for (syntax, code) in [
            ("postcss-scss", "#id #{$name} {}"),
            ("postcss-less", "#id @{name} {}"),
        ] {
            Tester::new(NAME, json!(["0,1,0"]), [code], &[])
                .with_custom_syntax(syntax)
                .test();
        }
    }
}
