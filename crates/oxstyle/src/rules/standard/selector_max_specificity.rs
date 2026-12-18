use crate::lint::standard::standard_selector_rule;
use oxc_css_parser::{
    Allocator, ParserBuilder,
    ast::{
        ComplexSelector, ComplexSelectorChild, CompoundSelector, InterpolableIdent,
        PseudoClassSelector, PseudoClassSelectorArgKind, PseudoElementSelector,
        PseudoElementSelectorArgKind, SelectorList, SimpleSelector, TypeSelector,
    },
};
use serde_json::Value;

use crate::{
    context::LintContext,
    lint::semantic::{AstKind, AstNode},
    rules::CssRule,
    utils::{is_standard_syntax_rule, strip_selector_span},
};

use super::selector_no_qualifying_type::{Enclosing, enclosing_chain, resolve_nested};

crate::define_oxstyle_rule! {
    /// Limit the specificity of selectors.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/selector-max-specificity>
    ///
    /// ### What it does
    ///
    /// Reports every selector whose specificity (`id`, `class`, `type`) is higher
    /// than the configured maximum, given as `"a,b,c"`. Nested selectors are
    /// resolved against their parents first, so `.a { .b { & > .c {} } }` is
    /// measured as `:is(.a .b) > .c`.
    ///
    /// ### Why is this bad?
    ///
    /// Highly specific selectors are hard to override and push a stylesheet
    /// towards `!important` and ever more specific counter-selectors.
    ///
    /// ### Examples
    ///
    /// Given `"0,1,0"`, the following is **incorrect**:
    ///
    /// ```css
    /// #foo {}
    /// a.b {}
    /// .a:not(.b, .c) {}
    /// ```
    ///
    /// Given `"0,1,0"`, the following is **correct**:
    ///
    /// ```css
    /// .a {}
    /// :where(#foo .bar) {}
    /// ```
    ///
    /// ### Known differences from stylelint
    ///
    /// 1. Specificity is computed here from the AST instead of by
    ///    `@csstools/selector-specificity`. The `:where`, `:is`/`:not`/`:has`,
    ///    `:host`, `::slotted` and `:nth-child(... of S)` rules follow the
    ///    specification but were not cross-checked against that package.
    /// 2. Selectors inside raw-token arguments (`TokenSeq`) of unknown
    ///    functional pseudo-classes are not visited; such a pseudo-class counts
    ///    as a single class.
    /// 3. A selector the parser rejects is a fatal syntax error for the whole
    ///    file, so the rule never sees it.
    "selector-max-specificity", restriction,
    short_description = "Limit the specificity of selectors.";
    #[derive(Debug, Clone)]
    pub struct SelectorMaxSpecificity {
        max: Specificity,
        max_text: String,
    }
}

pub(crate) type Specificity = (u64, u64, u64);

const NONE: Specificity = (0, 0, 0);
const LEVEL_ONE_AND_TWO_PSEUDO_ELEMENTS: [&str; 4] =
    ["before", "after", "first-line", "first-letter"];
const SPECIFICITY_OF_ARGUMENT: [&str; 6] =
    ["is", "not", "matches", "-moz-any", "-webkit-any", "has"];

pub fn expected_message(selector: &str, max: &str, resolved_selector: Option<&str>) -> String {
    match resolved_selector.filter(|resolved| !resolved.is_empty() && *resolved != selector) {
        Some(resolved) => {
            format!("Too high specificity in \"{selector}\" (\"{resolved}\"), maximum \"{max}\"")
        }
        None => format!("Too high specificity in \"{selector}\", maximum \"{max}\""),
    }
}

fn parse_max(text: &str) -> Option<Specificity> {
    let parts: Vec<&str> = text.split(',').collect();
    let [a, b, c] = parts.as_slice() else {
        return None;
    };
    let number = |part: &str| {
        (!part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
            .then(|| part.parse::<u64>().ok())
            .flatten()
    };
    Some((number(a)?, number(b)?, number(c)?))
}

impl CssRule for SelectorMaxSpecificity {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let max_text = primary?.as_str()?;
        Some(Self {
            max: parse_max(max_text)?,
            max_text: max_text.to_string(),
        })
    }

    fn run<'a>(&self, node: &AstNode<'a>, ctx: &mut LintContext<'a>) {
        let AstKind::SelectorList(list) = node.kind() else {
            return;
        };
        if node.flags().in_keyframes() {
            return;
        }
        let Some(own) = standard_selector_rule(ctx, node) else {
            return;
        };
        if list.span != own.span {
            return;
        }

        let source = ctx.source;
        let mut parent = String::new();
        for enclosing in enclosing_chain(ctx, node, list) {
            match enclosing {
                Enclosing::Rule(rule) => {
                    if !is_standard_syntax_rule(source, rule)
                        || ctx.slice(rule.selector.span).starts_with('%')
                    {
                        return;
                    }
                    parent = resolve_nested(&parent, &rule.selector, source).join(",");
                }
                Enclosing::Scope => parent = ":where(:scope)".to_string(),
            }
        }

        let resolved = if parent.is_empty() {
            Vec::new()
        } else {
            resolve_nested(&parent, list, source)
        };

        for (index, complex) in list.selectors.iter().enumerate() {
            let resolved_text = resolved.get(index).map(String::as_str);
            let actual = resolved_text
                .and_then(resolved_specificity)
                .unwrap_or_else(|| specificity(complex));
            if actual <= self.max {
                continue;
            }
            let (span, selector) = strip_selector_span(source, complex.span);
            let message = expected_message(selector, &self.max_text, resolved_text);
            ctx.report(Self::NAME, span, message);
        }
    }
}

/// Re-parses a resolved selector; `None` when it does not parse, so the caller
/// falls back to the selector as written.
fn resolved_specificity(text: &str) -> Option<Specificity> {
    let allocator = Allocator::default();
    let list = ParserBuilder::new(&allocator, text)
        .build()
        .parse::<SelectorList>()
        .ok()?;
    list.selectors.iter().map(specificity).max()
}

fn add(a: Specificity, b: Specificity) -> Specificity {
    (a.0 + b.0, a.1 + b.1, a.2 + b.2)
}

fn max_of(iter: impl Iterator<Item = Specificity>) -> Specificity {
    iter.max().unwrap_or(NONE)
}

fn is_any_of(name: &str, set: &[&str]) -> bool {
    set.iter()
        .any(|candidate| candidate.eq_ignore_ascii_case(name))
}

fn literal_name<'s>(ident: &'s InterpolableIdent<'_>) -> Option<&'s str> {
    match ident {
        InterpolableIdent::Literal(ident) => Some(ident.name),
        _ => None,
    }
}

pub(crate) fn specificity(complex: &ComplexSelector<'_>) -> Specificity {
    complex
        .children
        .iter()
        .fold(NONE, |acc, child| match child {
            ComplexSelectorChild::CompoundSelector(compound) => {
                add(acc, compound_specificity(compound))
            }
            ComplexSelectorChild::Combinator(_) => acc,
        })
}

fn compound_specificity(compound: &CompoundSelector<'_>) -> Specificity {
    compound
        .children
        .iter()
        .fold(NONE, |acc, simple| add(acc, simple_specificity(simple)))
}

fn simple_specificity(simple: &SimpleSelector<'_>) -> Specificity {
    match simple {
        SimpleSelector::Id(_) => (1, 0, 0),
        SimpleSelector::Class(_)
        | SimpleSelector::Attribute(_)
        | SimpleSelector::SassPlaceholder(_) => (0, 1, 0),
        SimpleSelector::Type(TypeSelector::TagName(_)) => (0, 0, 1),
        SimpleSelector::Type(TypeSelector::Universal(_))
        | SimpleSelector::Nesting(_)
        | SimpleSelector::LessPercentage(_) => NONE,
        SimpleSelector::PseudoElement(pseudo) => pseudo_element_specificity(pseudo),
        SimpleSelector::PseudoClass(pseudo) => pseudo_class_specificity(pseudo),
    }
}

fn pseudo_class_specificity(pseudo: &PseudoClassSelector<'_>) -> Specificity {
    let class = (0, 1, 0);
    let Some(name) = literal_name(&pseudo.name) else {
        return class;
    };
    let argument = pseudo
        .arg
        .as_ref()
        .map_or(NONE, |arg| argument_specificity(&arg.kind));

    if is_any_of(name, &LEVEL_ONE_AND_TWO_PSEUDO_ELEMENTS) {
        (0, 0, 1)
    } else if name.eq_ignore_ascii_case("where") {
        NONE
    } else if is_any_of(name, &SPECIFICITY_OF_ARGUMENT) {
        argument
    } else if is_any_of(
        name,
        &["host", "host-context", "nth-child", "nth-last-child"],
    ) {
        add(class, argument)
    } else {
        class
    }
}

fn argument_specificity(kind: &PseudoClassSelectorArgKind<'_>) -> Specificity {
    match kind {
        PseudoClassSelectorArgKind::SelectorList(list) => {
            max_of(list.selectors.iter().map(specificity))
        }
        PseudoClassSelectorArgKind::CompoundSelectorList(list) => {
            max_of(list.selectors.iter().map(compound_specificity))
        }
        PseudoClassSelectorArgKind::RelativeSelectorList(list) => max_of(
            list.selectors
                .iter()
                .map(|relative| specificity(&relative.complex_selector)),
        ),
        PseudoClassSelectorArgKind::Nth(nth) => nth
            .matcher
            .as_ref()
            .and_then(|matcher| matcher.selector.as_ref())
            .map_or(NONE, |list| max_of(list.selectors.iter().map(specificity))),
        _ => NONE,
    }
}

fn pseudo_element_specificity(pseudo: &PseudoElementSelector<'_>) -> Specificity {
    let element = (0, 0, 1);
    if !literal_name(&pseudo.name).is_some_and(|name| name.eq_ignore_ascii_case("slotted")) {
        return element;
    }
    let argument = match pseudo.arg.as_ref().map(|arg| &arg.kind) {
        Some(PseudoElementSelectorArgKind::CompoundSelector(compound)) => {
            compound_specificity(compound)
        }
        Some(PseudoElementSelectorArgKind::CompoundSelectorList(list)) => {
            max_of(list.selectors.iter().map(compound_specificity))
        }
        _ => NONE,
    };
    add(element, argument)
}

crate::impl_rule_runner!(SelectorMaxSpecificity, run = [SelectorList]);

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
