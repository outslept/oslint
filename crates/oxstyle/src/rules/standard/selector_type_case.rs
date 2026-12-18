use crate::context::LintContext;
use crate::diagnostic::Fix;
use crate::lint::semantic::{AstKind, AstNode};
use crate::lint::standard::standard_selector_rule;
use crate::rules::CssRule;
use crate::utils::{OptionMatcher, options_matches, parse_option_matchers};
use oxc_css_parser::{Span, ast::InterpolableIdent};
use serde_json::Value;

crate::define_oxstyle_rule! {
    /// Enforces the case of type selectors.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/selector-type-case>
    ///
    /// ### What it does
    ///
    /// Set to `"lower"` or `"upper"`. `ignoreTypes` accepts names and `/regex/`
    /// patterns. Canonical camel-case SVG tags are exempt. Auto-fix converts the
    /// reported type name to the configured case; only the first unsuppressed
    /// warning of a rule carries the fix, the rest are fixed on later passes.
    ///
    /// ### Why is this bad?
    ///
    /// Mixed-case type selectors make a stylesheet inconsistent. HTML type
    /// selectors are case-insensitive, so the case carries no meaning.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for `"lower"`:
    ///
    /// ```css
    /// A {}
    /// LI {}
    /// a:not(B) {}
    /// ```
    ///
    /// Examples of **correct** code for `"lower"`:
    ///
    /// ```css
    /// a {}
    /// li {}
    /// foreignObject {}
    /// ```
    ///
    /// ### Known differences from stylelint
    ///
    /// Selectors the parser cannot read as a selector list are not checked.
    "selector-type-case", style, fix = fix,
    short_description = "Specify lowercase or uppercase for type selectors.";
    #[derive(Debug, Clone)]
    pub struct SelectorTypeCase {
        mode: Case,
        ignore_types: Vec<OptionMatcher>,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Case {
    Lower,
    Upper,
}

// Case-sensitive on purpose: only the canonical spelling is exempt.
const CAMEL_CASE_SVG_TAGS: &[&str] = &[
    "altGlyph",
    "altGlyphDef",
    "altGlyphItem",
    "animateColor",
    "animateMotion",
    "animateTransform",
    "clipPath",
    "feBlend",
    "feColorMatrix",
    "feComponentTransfer",
    "feComposite",
    "feConvolveMatrix",
    "feDiffuseLighting",
    "feDisplacementMap",
    "feDistantLight",
    "feDropShadow",
    "feFlood",
    "feFuncA",
    "feFuncB",
    "feFuncG",
    "feFuncR",
    "feGaussianBlur",
    "feImage",
    "feMerge",
    "feMergeNode",
    "feMorphology",
    "feOffset",
    "fePointLight",
    "feSpecularLighting",
    "feSpotLight",
    "feTile",
    "feTurbulence",
    "foreignObject",
    "glyphRef",
    "linearGradient",
    "radialGradient",
    "textPath",
];

fn expected_message(actual: &str, expected: &str) -> String {
    format!("Expected \"{actual}\" to be \"{expected}\"")
}

struct Found {
    span: Span,
    text: String,
    expected: String,
}

impl CssRule for SelectorTypeCase {
    fn from_configuration(primary: Option<&Value>, secondary: Option<&Value>) -> Option<Self> {
        let mode = match primary?.as_str()? {
            "lower" => Case::Lower,
            "upper" => Case::Upper,
            _ => return None,
        };
        let ignore_types =
            parse_option_matchers(secondary.and_then(Value::as_object), "ignoreTypes");
        Some(Self { mode, ignore_types })
    }

    fn run<'a>(&self, node: &AstNode<'a>, ctx: &mut LintContext<'a>) {
        let AstKind::SelectorList(own) = node.kind() else {
            return;
        };
        if node.flags().in_keyframes() {
            return;
        }
        // Cheap prefilter: nothing to report without a character of the wrong case.
        let source = ctx.slice(own.span);
        let may_differ = match self.mode {
            Case::Lower => source.chars().any(char::is_uppercase),
            Case::Upper => source.chars().any(char::is_lowercase),
        };
        if !may_differ {
            return;
        }
        let Some(list) = standard_selector_rule(ctx, node) else {
            return;
        };
        // Nested lists (`:not(...)`) are reached through `descendants` of the rule list.
        if list.span != own.span {
            return;
        }

        let mut found = Vec::new();
        for desc in ctx.nodes().descendants(node.id()) {
            let AstKind::TagNameSelector(tag) = desc.kind() else {
                continue;
            };
            let InterpolableIdent::Literal(ident) = &tag.name.name else {
                continue;
            };
            let text = ctx.slice(ident.span);
            if CAMEL_CASE_SVG_TAGS.contains(&text) || options_matches(&self.ignore_types, text) {
                continue;
            }
            let expected = match self.mode {
                Case::Lower => text.to_lowercase(),
                Case::Upper => text.to_uppercase(),
            };
            if text == expected {
                continue;
            }
            found.push(Found {
                span: ident.span,
                text: text.to_owned(),
                expected,
            });
        }

        let mut fix_available = true;
        for item in found {
            let (line, _) = ctx.line_index.line_col(ctx.source, item.span.start);
            if ctx.disables.is_suppressed(Self::NAME, line) {
                continue;
            }
            let fix = fix_available.then(|| Fix::single(item.span, item.expected.clone()));
            fix_available = false;
            ctx.report_with_fix(
                Self::NAME,
                item.span,
                expected_message(&item.text, &item.expected),
                fix,
            );
        }
    }
}

crate::impl_rule_runner!(SelectorTypeCase, run = [SelectorList]);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    const RULE_NAME: &str = SelectorTypeCase::NAME;

    #[test]
    fn lower() {
        Tester::new(
            RULE_NAME,
            json!("lower"),
            [
                "a {}",
                "a::before {}",
                "&a {}",
                ".foo {}",
                "#bar {}",
                ".FOO {}",
                "#BAR {}",
                "a.FOO {}",
                "a b {}",
                "a { & b {}}",
                "a, b, * {}",
                "a:nth-child(3n + 1) {}",
                "a:nth-child(n) {}",
                "a:nth-child(odd) {}",
                "a:nth-child(even) {}",
                "a:nth-child(-n) {}",
                "a { &:nth-child(3n + 1) {} }",
                "@keyframes spin { 0% {} }",
                "@keyframes spin { to {} from {} }",
                "@keyframes a { ENTRY 0%, EXIT 48.59% {} }",
                ":root { --foo: 1px; }",
                "html { --foo: 1px; }",
                ":root { --custom-property-set: {} }",
                "html { --custom-property-set: {} }",
                "a, /*comments */\n b {}",
                "a /*comments */\n b {}",
                "foreignObject {}",
                "html textPath { fill: red; }",
                "/* stylelint-disable-next-line selector-type-case */\nA, /* stylelint-disable-next-line selector-type-case */\nA,\n/* stylelint-disable-next-line selector-type-case */\nA\n{}",
            ],
            [
                reject("A {}", "a {}", expected_message("A", "a"), (1, 1, 1, 2))
                    .with_edit_info(0, (0, 1, "a")),
                reject(
                    "DIV::before {}",
                    "div::before {}",
                    expected_message("DIV", "div"),
                    (1, 1, 1, 4),
                )
                .with_edit_info(0, (0, 3, "div")),
                reject("a B {}", "a b {}", expected_message("B", "b"), (1, 3, 1, 4))
                    .with_edit_info(0, (2, 3, "b")),
                reject(
                    "a { & B {}}",
                    "a { & b {}}",
                    expected_message("B", "b"),
                    (1, 7, 1, 8),
                )
                .with_edit_info(0, (6, 7, "b")),
                reject(
                    "A:nth-child(even) {}",
                    "a:nth-child(even) {}",
                    expected_message("A", "a"),
                    (1, 1, 1, 2),
                )
                .with_edit_info(0, (0, 1, "a")),
                reject(
                    "A:nth-child(-n) {}",
                    "a:nth-child(-n) {}",
                    expected_message("A", "a"),
                    (1, 1, 1, 2),
                )
                .with_edit_info(0, (0, 1, "a")),
                reject(
                    "A { &:nth-child(3n + 1) {} }",
                    "a { &:nth-child(3n + 1) {} }",
                    expected_message("A", "a"),
                    (1, 1, 1, 2),
                )
                .with_edit_info(0, (0, 1, "a")),
                reject(
                    "a /*comments */\n B {}",
                    "a /*comments */\n b {}",
                    expected_message("B", "b"),
                    (2, 2, 2, 3),
                )
                .with_edit_info(0, (17, 18, "b")),
                reject_warnings(
                    "/* a comment */\nA, /* a comment */\nA,\n/* a comment */\nA\n{}",
                    "/* a comment */\na, /* a comment */\na,\n/* a comment */\na\n{}",
                    vec![
                        (expected_message("A", "a"), (2, 1, 2, 2)),
                        (expected_message("A", "a"), (3, 1, 3, 2)),
                        (expected_message("A", "a"), (5, 1, 5, 2)),
                    ],
                )
                .with_edit_info(0, (16, 17, "a")),
            ],
        )
        .with_fix(true)
        .with_compute_edit_info(true)
        .test();
    }

    #[test]
    fn upper() {
        Tester::new(
            RULE_NAME,
            json!("upper"),
            [
                "A {}",
                "A::before {}",
                "&A {}",
                "&LI {}",
                ".foo {}",
                "#bar {}",
                ".FOO {}",
                "#BAR {}",
                "A.FOO {}",
                "A B {}",
                "A { & B {}}",
                "A, B, * {}",
                "A:nth-child(3n + 1) {}",
                "A:nth-child(n) {}",
                "A:nth-child(odd) {}",
                "A:nth-child(even) {}",
                "A:nth-child(-n) {}",
                "A { &:nth-child(3n + 1) {} }",
                "@keyframes spin { 0% {} }",
                "@keyframes spin { to {} from {} }",
                ":root { --custom-property-set: {} }",
                "A, /*comments */\n B {}",
                "A /*comments */\n B {}",
            ],
            [
                reject("a {}", "A {}", expected_message("a", "A"), (1, 1, 1, 2))
                    .with_edit_info(0, (0, 1, "A")),
                reject(
                    "div::before {}",
                    "DIV::before {}",
                    expected_message("div", "DIV"),
                    (1, 1, 1, 4),
                )
                .with_edit_info(0, (0, 3, "DIV")),
                reject("a B {}", "A B {}", expected_message("a", "A"), (1, 1, 1, 2))
                    .with_edit_info(0, (0, 1, "A")),
                reject(
                    "a { & B {}}",
                    "A { & B {}}",
                    expected_message("a", "A"),
                    (1, 1, 1, 2),
                )
                .with_edit_info(0, (0, 1, "A")),
                reject(
                    "a:nth-child(even) {}",
                    "A:nth-child(even) {}",
                    expected_message("a", "A"),
                    (1, 1, 1, 2),
                )
                .with_edit_info(0, (0, 1, "A")),
                reject(
                    "a:nth-child(-n) {}",
                    "A:nth-child(-n) {}",
                    expected_message("a", "A"),
                    (1, 1, 1, 2),
                )
                .with_edit_info(0, (0, 1, "A")),
                reject(
                    "a { &:nth-child(3n + 1) {} }",
                    "A { &:nth-child(3n + 1) {} }",
                    expected_message("a", "A"),
                    (1, 1, 1, 2),
                )
                .with_edit_info(0, (0, 1, "A")),
                reject(
                    "A, /*comments */\n b {}",
                    "A, /*comments */\n B {}",
                    expected_message("b", "B"),
                    (2, 2, 2, 3),
                )
                .with_edit_info(0, (18, 19, "B")),
                reject(
                    "A /*comments */\n b {}",
                    "A /*comments */\n B {}",
                    expected_message("b", "B"),
                    (2, 2, 2, 3),
                )
                .with_edit_info(0, (17, 18, "B")),
            ],
        )
        .with_fix(true)
        .with_compute_edit_info(true)
        .test();
    }

    #[test]
    fn ignores_non_standard_scss_type_selectors() {
        Tester::new(
            RULE_NAME,
            json!("upper"),
            [
                ".foo { &-bar {} }",
                "#{$variable} {}",
                "%foo {}",
                ".foo, %foo {}",
            ],
            [],
        )
        .with_custom_syntax("postcss-scss")
        .with_fix(true)
        .test();
    }

    #[test]
    fn ignore_types() {
        Tester::new(
            RULE_NAME,
            json!(["lower", { "ignoreTypes": ["$childClass", "/(p|P)arent.*/", "/foo$/i"] }]),
            [
                "myParentClass { color: pink; }",
                "$childClass { color: pink; }",
                "myFoo { color: pink; }",
            ],
            [reject(
                "DIV::before {}",
                "div::before {}",
                expected_message("DIV", "div"),
                (1, 1, 1, 4),
            )
            .with_edit_info(0, (0, 3, "div"))],
        )
        .with_fix(true)
        .with_compute_edit_info(true)
        .test();
    }

    #[test]
    fn nested_selector_is_checked() {
        Tester::new(
            RULE_NAME,
            json!("lower"),
            ["a:not(b) {}"],
            [reject(
                "a:not(B) {}",
                "a:not(b) {}",
                expected_message("B", "b"),
                (1, 7, 1, 8),
            )],
        )
        .with_fix(true)
        .test();
    }

    #[test]
    fn nth_child_of_selector_is_checked() {
        Tester::new(
            RULE_NAME,
            json!("lower"),
            [":nth-child(ODD), :nth-child(2N + 1) {}"],
            [reject(
                ":nth-child(2N of DIV) {}",
                ":nth-child(2N of div) {}",
                expected_message("DIV", "div"),
                (1, 18, 1, 21),
            )],
        )
        .with_fix(true)
        .test();
    }

    #[test]
    fn less_conditional_rule() {
        Tester::new(
            RULE_NAME,
            json!("lower"),
            ["a when (@mode = huge) {}"],
            [reject(
                "A when (@mode = huge) {}",
                "a when (@mode = huge) {}",
                expected_message("A", "a"),
                (1, 1, 1, 2),
            )],
        )
        .with_custom_syntax("postcss-less")
        .with_fix(true)
        .test();
    }
}
