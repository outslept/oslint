use crate::context::LintContext;
use crate::lint::semantic::{AstKind, AstNode};
use crate::lint::standard::standard_selector_rule;
use crate::rules::CssRule;
use crate::utils::{OptionMatcher, options_matches, parse_option_matchers};
use oxc_css_parser::ast::InterpolableIdent;
use serde_json::Value;

crate::define_oxstyle_rule! {
    /// Limit the number of attribute selectors in a selector.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/selector-max-attribute>
    ///
    /// ### What it does
    ///
    /// Counts attribute selectors in each selector of a rule, including those
    /// inside `:not()`, `:is()`, `:where()` and `:has()`, and reports selectors
    /// that exceed the configured maximum. Attribute names listed in
    /// `ignoreAttributes` are not counted.
    ///
    /// ### Why is this bad?
    ///
    /// Selectors with many attribute conditions are hard to read, have high
    /// specificity and are expensive to match.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for the primary option `2`:
    ///
    /// ```css
    /// [type="text"][disabled][name] {}
    /// ```
    ///
    /// Examples of **correct** code for the primary option `2`:
    ///
    /// ```css
    /// [type="text"][disabled]:hover {}
    /// ```
    "selector-max-attribute", restriction,
    short_description = "Limit the number of attribute selectors in a selector.";
    #[derive(Debug, Clone)]
    pub struct SelectorMaxAttribute {
        max: u64,
        ignore: Vec<OptionMatcher>,
    }
}

pub fn expected_message(selector: &str, max: u64) -> String {
    format!("Too many attribute selectors in \"{selector}\", maximum {max}")
}

impl CssRule for SelectorMaxAttribute {
    fn from_configuration(primary: Option<&Value>, secondary: Option<&Value>) -> Option<Self> {
        let max = primary?.as_u64()?;
        let ignore =
            parse_option_matchers(secondary.and_then(Value::as_object), "ignoreAttributes");
        Some(Self { max, ignore })
    }

    fn run<'a>(&self, node: &AstNode<'a>, ctx: &mut LintContext<'a>) {
        let AstKind::ComplexSelector(complex) = node.kind() else {
            return;
        };

        // Only the rule's own selectors are checked; complex selectors nested in
        // `:not()` and friends are already counted as part of the outer one.
        let Some(AstKind::SelectorList(list)) = ctx.nodes().parent_kind(node.id()) else {
            return;
        };

        let count = ctx
            .nodes()
            .descendants(node.id())
            .filter_map(|descendant| match descendant.kind() {
                AstKind::AttributeSelector(attribute) => Some(attribute),
                _ => None,
            })
            .filter(|attribute| !self.is_ignored(&attribute.name.name))
            .count() as u64;
        if count <= self.max {
            return;
        }

        let Some(rule_list) = standard_selector_rule(ctx, node) else {
            return;
        };
        if list.span.start != rule_list.span.start || list.span.end != rule_list.span.end {
            return;
        }

        let message = expected_message(ctx.slice(complex.span), self.max);
        ctx.report(Self::NAME, complex.span, message);
    }
}

impl SelectorMaxAttribute {
    // Compared without the `ns|` prefix, like stylelint's `node.attribute`.
    fn is_ignored(&self, name: &InterpolableIdent<'_>) -> bool {
        match name {
            InterpolableIdent::Literal(ident) => options_matches(&self.ignore, ident.name),
            _ => false,
        }
    }
}

crate::impl_rule_runner!(SelectorMaxAttribute, run = [ComplexSelector]);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    const RULE_NAME: &str = SelectorMaxAttribute::NAME;

    #[test]
    fn max_zero() {
        Tester::new(
            RULE_NAME,
            json!(0),
            [
                "foo {}",
                ".bar {}",
                "foo .bar {}",
                "html { --foo: 1px; }",
                "html { --custom-property-set: {} }",
                // Each selector is reported on its own line, so each directive applies.
                "/* stylelint-disable-next-line selector-max-attribute */\n[foo], /* stylelint-disable-next-line selector-max-attribute */\n[bar],\n/* stylelint-disable-next-line selector-max-attribute */\n[foo]\n{}",
            ],
            vec![
                reject("[foo] {}", None, expected_message("[foo]", 0), (1, 1, 1, 6)),
                reject(
                    r#"a[rel="external"] {}"#,
                    None,
                    expected_message(r#"a[rel="external"]"#, 0),
                    (1, 1, 1, 18),
                ),
                reject(
                    r#"a, .foo[type="text"] {}"#,
                    None,
                    expected_message(r#".foo[type="text"]"#, 0),
                    (1, 4, 1, 21),
                ),
                reject(
                    "a > [foo] {}",
                    None,
                    expected_message("a > [foo]", 0),
                    (1, 1, 1, 10),
                ),
                reject(
                    "a[rel='external'] {}",
                    None,
                    expected_message("a[rel='external']", 0),
                    (1, 1, 1, 18),
                ),
                reject(
                    "@include test { a[rel='external'] {} }",
                    None,
                    expected_message("a[rel='external']", 0),
                    (1, 17, 1, 34),
                ),
            ],
        )
        .test();
    }

    #[test]
    fn every_over_limit_selector_is_reported_around_comments() {
        Tester::new(
            RULE_NAME,
            json!(0),
            Vec::<&str>::new(),
            vec![reject_warnings(
                "/* a comment */\n[foo], /* a comment */\n[bar],\n/* a comment */\n[foo]\n{}",
                None,
                vec![
                    (expected_message("[foo]", 0), (2, 1, 2, 6)),
                    (expected_message("[bar]", 0), (3, 1, 3, 6)),
                    (expected_message("[foo]", 0), (5, 1, 5, 6)),
                ],
            )],
        )
        .test();
    }

    #[test]
    fn max_two() {
        Tester::new(
            RULE_NAME,
            json!(2),
            [
                r#"[type="text"] {}"#,
                r#"[type="text"][disabled]:hover {}"#,
                r#"[type="text"][name="message"] {}"#,
                r#"[type="text"][disabled] {}"#,
                r#"[type="text"] [type="number"] {}"#,
                "[type=\"text\"], \n[type=\"number\"] {}",
                "[type=\"text\"][name=\"message\"], \n[type=\"password\"][name=\"password\"] {}",
                "[type=\"text\"][disabled], \n[type=\"password\"][disabled] {}",
                r#"[type="text"] { [name="message"] {} }"#,
                r#"[type="text"] { [name="message"] > & {} }"#,
                r#"[type="text"], [name="message"] { & > [data-attribute="value"] {} }"#,
                r#"[type="text"] { &:hover > [data-attribute="value"][data-attribute-2="value"] {} }"#,
                r#"@media print { [type="text"][name="message"] {} }"#,
                r#"[type="text"] { @media print { [name="message"] {} } }"#,
            ],
            vec![
                reject(
                    r#"[type="text"][name="message"][data-attribute="value"] {}"#,
                    None,
                    expected_message(r#"[type="text"][name="message"][data-attribute="value"]"#, 2),
                    (1, 1, 1, 54),
                ),
                reject(
                    r#"[type="text"][name="message"]:not([type="number"][name="quality"]) {}"#,
                    None,
                    expected_message(
                        r#"[type="text"][name="message"]:not([type="number"][name="quality"])"#,
                        2,
                    ),
                    (1, 1, 1, 67),
                ),
                reject(
                    r#"[type="text"][name="message"][disabled] {}"#,
                    None,
                    expected_message(r#"[type="text"][name="message"][disabled]"#, 2),
                    (1, 1, 1, 40),
                ),
                reject(
                    r#"[type="text"] [name="message"] [data-attribute="value"] {}"#,
                    None,
                    expected_message(r#"[type="text"] [name="message"] [data-attribute="value"]"#, 2),
                    (1, 1, 1, 56),
                ),
                reject(
                    "[type=\"text\"], \n[type=\"number\"][name=\"quality\"][data-attribute=\"value\"] {}",
                    None,
                    expected_message(r#"[type="number"][name="quality"][data-attribute="value"]"#, 2),
                    (2, 1, 2, 56),
                ),
                reject(
                    "[type=\"text\"], \n[type=\"number\"][name=\"quality\"][disabled] {}",
                    None,
                    expected_message(r#"[type="number"][name="quality"][disabled]"#, 2),
                    (2, 1, 2, 42),
                ),
                reject(
                    r#":not([type="text"][name="message"][data-attribute="value"]) {}"#,
                    None,
                    expected_message(r#":not([type="text"][name="message"][data-attribute="value"])"#, 2),
                    (1, 1, 1, 60),
                ),
                reject(
                    r#":not([type="text"][name="message"][disabled]) {}"#,
                    None,
                    expected_message(r#":not([type="text"][name="message"][disabled])"#, 2),
                    (1, 1, 1, 46),
                ),
                reject(
                    r#"[type="text"][name="message"][data-attribute="value"] :not([data-attribute-2="value"]) {}"#,
                    None,
                    expected_message(
                        r#"[type="text"][name="message"][data-attribute="value"] :not([data-attribute-2="value"])"#,
                        2,
                    ),
                    (1, 1, 1, 87),
                ),
                reject(
                    r#"[type="text"][name="message"][data-attribute="value"]:not([disabled]) {}"#,
                    None,
                    expected_message(
                        r#"[type="text"][name="message"][data-attribute="value"]:not([disabled])"#,
                        2,
                    ),
                    (1, 1, 1, 70),
                ),
            ],
        )
        .test();
    }

    #[test]
    fn scss_interpolation_and_nesting() {
        Tester::new(
            RULE_NAME,
            json!(0),
            [
                ".[#{$interpolation}] {}",
                r#"#{$interpolation}[type="text"] {}"#,
                r#"[type="text"]#{$interpolation} { margin: { left: 0; top: 0; }; }"#,
            ],
            vec![reject(
                r#"@include test { [type="text"][name="message"] {} }"#,
                None,
                expected_message(r#"[type="text"][name="message"]"#, 0),
                (1, 17, 1, 46),
            )],
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }

    #[test]
    fn ignore_attributes() {
        Tester::new(
            RULE_NAME,
            json!([0, { "ignoreAttributes": ["dir", "dir=\"rtl\"", "/^my-/"] }]),
            [
                "[dir] {}",
                r#"[dir="rtl"] {}"#,
                "[my-attr] {}",
                "[my-other-attr] {}",
                "[my-attr] { --foo: 1px; }",
                "[my-attr] { --custom-property-set: {} }",
            ],
            vec![
                reject("[foo] {}", None, expected_message("[foo]", 0), (1, 1, 1, 6)),
                reject(
                    "[not-my-attr] {}",
                    None,
                    expected_message("[not-my-attr]", 0),
                    (1, 1, 1, 14),
                ),
            ],
        )
        .test();
    }

    #[test]
    fn ignore_attributes_regex_only() {
        Tester::new(
            RULE_NAME,
            json!([0, { "ignoreAttributes": ["/^my-/"] }]),
            ["[my-attr] {}"],
            vec![reject(
                "[foo] {}",
                None,
                expected_message("[foo]", 0),
                (1, 1, 1, 6),
            )],
        )
        .test();
    }

    #[test]
    fn less_conditional_rule() {
        Tester::new(
            RULE_NAME,
            json!(0),
            ["a when (@mode = huge) {}"],
            [reject(
                "a[x] when (@mode = huge) {}",
                None,
                expected_message("a[x]", 0),
                (1, 1, 1, 5),
            )],
        )
        .with_custom_syntax("postcss-less")
        .test();
    }

    #[test]
    fn empty_pseudo_class_argument_hides_selector_differs_from_stylelint() {
        // The parser keeps `a:is(), [foo]` as an unknown rule, so this AST-based
        // rule does not inspect it; Stylelint reports the attribute selector (D16).
        Tester::new(RULE_NAME, json!(0), ["a:is(), [foo] {}"], []).test();
    }
}
