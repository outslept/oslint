use crate::{
    context::LintContext,
    fix::Fix,
    rules::{Rule, function_name_case::CaseMode},
    utils::{
        OptionMatcher, SelectorItemKind, is_standard_syntax_rule, options_matches,
        scan_selector_items,
    },
};
use oxc_css_parser::{
    Span,
    ast::{QualifiedRule, UnknownQualifiedRule},
};

crate::define_stx_lint! {
    /// Enforces the case of type selectors.
    ///
    /// Set to `"lower"` or `"upper"`. `ignoreTypes` accepts names and `/regex/`
    /// patterns. Canonical camel-case SVG tags, keyframes, and `An+B` formulas are
    /// exempt. Auto-fix converts the reported type name to the configured case.
    ///
    /// Example: `"lower"` changes `:nth-child(2N of DIV) {}` to `:nth-child(2N of div) {}`.
    "selector-type-case", style, fix = fix;
    pub struct SelectorTypeCase {
        pub mode: CaseMode,
        pub ignore_types: Vec<OptionMatcher>,
    }
}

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

fn anb_end(args: &str) -> usize {
    let bytes = args.as_bytes();
    let mut depth = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        if depth == 0
            && i > 0
            && bytes[i..]
                .get(..2)
                .is_some_and(|word| word.eq_ignore_ascii_case(b"of"))
            && bytes[i - 1].is_ascii_whitespace()
            && bytes.get(i + 2).is_some_and(u8::is_ascii_whitespace)
        {
            return i + 2;
        }
        match bytes[i] {
            b'(' => depth += 1,
            b')' if depth == 0 => return i,
            b')' => depth -= 1,
            _ => {}
        }
        i += 1;
    }
    bytes.len()
}

fn is_nth_anb_item(source: &str, position: usize) -> bool {
    let lower = source[..position].to_ascii_lowercase();
    let Some((start, needle)) = [
        ":nth-child(",
        ":nth-last-child(",
        ":nth-of-type(",
        ":nth-last-of-type(",
    ]
    .iter()
    .filter_map(|needle| lower.rfind(needle).map(|start| (start, *needle)))
    .max_by_key(|(start, _)| *start) else {
        return false;
    };
    let args_start = start + needle.len();
    position < args_start + anb_end(&source[args_start..])
}

impl SelectorTypeCase {
    fn check_prelude<'a>(&self, prelude_span: Span, ctx: &mut LintContext<'a>) {
        let items = scan_selector_items(ctx.source, prelude_span);
        let mut fixed_in_rule = false;
        for item in items {
            if item.kind != SelectorItemKind::Type {
                continue;
            }
            let (tag_span, tag_name) = if !item.name.starts_with('$')
                && item.span.start > prelude_span.start
                && ctx.source.as_bytes()[(item.span.start - 1) as usize] == b'$'
            {
                let span = Span {
                    start: item.span.start - 1,
                    end: item.span.end,
                };
                (span, ctx.slice(span))
            } else {
                (item.span, item.name)
            };
            // `&-bar` / `&a` suffixes and `%placeholder`s are not standard type selectors.
            let before = &ctx.source.as_bytes()[..tag_span.start as usize];
            if is_nth_anb_item(ctx.source, tag_span.start as usize)
                || before.ends_with(b"&")
                || before.ends_with(b"&-")
                || before.ends_with(b"%")
                || tag_name.starts_with('%')
            {
                continue;
            }
            if CAMEL_CASE_SVG_TAGS.contains(&tag_name)
                || options_matches(&self.ignore_types, tag_name)
            {
                continue;
            }
            let expected = match self.mode {
                CaseMode::Lower => tag_name.to_ascii_lowercase(),
                CaseMode::Upper => tag_name.to_ascii_uppercase(),
            };
            if tag_name != expected {
                let (line, _) = ctx.line_index.line_col(ctx.source, tag_span.start);
                if ctx.disables.is_suppressed(self.name(), line) {
                    continue;
                }
                let fix = if !fixed_in_rule {
                    fixed_in_rule = true;
                    Some(Fix::single(tag_span, expected.clone()))
                } else {
                    None
                };
                ctx.report_with_fix(
                    self.name(),
                    tag_span,
                    format!("Expected \"{}\" to be \"{}\"", tag_name, expected),
                    fix,
                );
            }
        }
    }
}

impl Rule for SelectorTypeCase {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn check_qualified_rule<'a>(&self, rule: &'a QualifiedRule<'a>, ctx: &mut LintContext<'a>) {
        if ctx.in_keyframes() || !is_standard_syntax_rule(ctx.source, rule) {
            return;
        }
        self.check_prelude(rule.selector.span, ctx);
    }

    fn check_unknown_qualified_rule<'a>(
        &self,
        rule: &'a UnknownQualifiedRule<'a>,
        ctx: &mut LintContext<'a>,
    ) {
        if ctx.in_keyframes() {
            return;
        }
        let raw = ctx.slice(rule.prelude.span).trim();
        if raw.is_empty() || raw.ends_with(':') || raw.ends_with(')') {
            return;
        }
        self.check_prelude(rule.prelude.span, ctx);
    }

    fn check_stylesheet<'a>(
        &self,
        ast: &'a oxc_css_parser::ast::Stylesheet<'a>,
        ctx: &mut LintContext<'a>,
    ) {
        if !ast.statements.is_empty() {
            return;
        }
        if let Some(brace) = ctx.source.find('{') {
            let prelude_span = Span {
                start: 0,
                end: brace as u32,
            };
            self.check_prelude(prelude_span, ctx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::is_nth_anb_item;
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    fn expected(actual: &str, expected: &str) -> String {
        format!("Expected \"{actual}\" to be \"{expected}\"")
    }

    #[test]
    fn lower() {
        Tester::new(
            "selector-type-case",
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
                reject("A {}", "a {}", expected("A", "a"), (1, 1, 1, 2))
                    .with_edit_info(0, (0, 1, "a")),
                reject(
                    "DIV::before {}",
                    "div::before {}",
                    expected("DIV", "div"),
                    (1, 1, 1, 4),
                )
                .with_edit_info(0, (0, 3, "div")),
                reject("a B {}", "a b {}", expected("B", "b"), (1, 3, 1, 4))
                    .with_edit_info(0, (2, 3, "b")),
                reject(
                    "a { & B {}}",
                    "a { & b {}}",
                    expected("B", "b"),
                    (1, 7, 1, 8),
                )
                .with_edit_info(0, (6, 7, "b")),
                reject(
                    "A:nth-child(even) {}",
                    "a:nth-child(even) {}",
                    expected("A", "a"),
                    (1, 1, 1, 2),
                )
                .with_edit_info(0, (0, 1, "a")),
                reject(
                    "A:nth-child(-n) {}",
                    "a:nth-child(-n) {}",
                    expected("A", "a"),
                    (1, 1, 1, 2),
                )
                .with_edit_info(0, (0, 1, "a")),
                reject(
                    "A { &:nth-child(3n + 1) {} }",
                    "a { &:nth-child(3n + 1) {} }",
                    expected("A", "a"),
                    (1, 1, 1, 2),
                )
                .with_edit_info(0, (0, 1, "a")),
                reject(
                    "a /*comments */\n B {}",
                    "a /*comments */\n b {}",
                    expected("B", "b"),
                    (2, 2, 2, 3),
                )
                .with_edit_info(0, (17, 18, "b")),
                reject_warnings(
                    "/* a comment */\nA, /* a comment */\nA,\n/* a comment */\nA\n{}",
                    "/* a comment */\na, /* a comment */\na,\n/* a comment */\na\n{}",
                    vec![
                        (expected("A", "a"), (2, 1, 2, 2)),
                        (expected("A", "a"), (3, 1, 3, 2)),
                        (expected("A", "a"), (5, 1, 5, 2)),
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
            "selector-type-case",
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
                reject("a {}", "A {}", expected("a", "A"), (1, 1, 1, 2))
                    .with_edit_info(0, (0, 1, "A")),
                reject(
                    "div::before {}",
                    "DIV::before {}",
                    expected("div", "DIV"),
                    (1, 1, 1, 4),
                )
                .with_edit_info(0, (0, 3, "DIV")),
                reject("a B {}", "A B {}", expected("a", "A"), (1, 1, 1, 2))
                    .with_edit_info(0, (0, 1, "A")),
                reject(
                    "a { & B {}}",
                    "A { & B {}}",
                    expected("a", "A"),
                    (1, 1, 1, 2),
                )
                .with_edit_info(0, (0, 1, "A")),
                reject(
                    "a:nth-child(even) {}",
                    "A:nth-child(even) {}",
                    expected("a", "A"),
                    (1, 1, 1, 2),
                )
                .with_edit_info(0, (0, 1, "A")),
                reject(
                    "a:nth-child(-n) {}",
                    "A:nth-child(-n) {}",
                    expected("a", "A"),
                    (1, 1, 1, 2),
                )
                .with_edit_info(0, (0, 1, "A")),
                reject(
                    "a { &:nth-child(3n + 1) {} }",
                    "A { &:nth-child(3n + 1) {} }",
                    expected("a", "A"),
                    (1, 1, 1, 2),
                )
                .with_edit_info(0, (0, 1, "A")),
                reject(
                    "A, /*comments */\n b {}",
                    "A, /*comments */\n B {}",
                    expected("b", "B"),
                    (2, 2, 2, 3),
                )
                .with_edit_info(0, (18, 19, "B")),
                reject(
                    "A /*comments */\n b {}",
                    "A /*comments */\n B {}",
                    expected("b", "B"),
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
            "selector-type-case",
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
            "selector-type-case",
            json!(["lower", { "ignoreTypes": ["$childClass", "/(p|P)arent.*/", "/foo$/i"] }]),
            [
                "myParentClass { color: pink; }",
                "$childClass { color: pink; }",
                "myFoo { color: pink; }",
            ],
            [reject(
                "DIV::before {}",
                "div::before {}",
                expected("DIV", "div"),
                (1, 1, 1, 4),
            )
            .with_edit_info(0, (0, 3, "div"))],
        )
        .with_fix(true)
        .with_compute_edit_info(true)
        .test();
    }

    #[test]
    fn ignores_anb_keywords_without_ignoring_of_selectors() {
        let selector = ":nth-child(2N of DIV)";
        assert!(is_nth_anb_item(selector, 12));
        assert!(!is_nth_anb_item(selector, 17));
        let selector = ":nth-child(2N\nOF DIV)";
        assert!(is_nth_anb_item(selector, selector.find('N').unwrap()));
        assert!(!is_nth_anb_item(selector, selector.find("DIV").unwrap()));
        Tester::new(
            "selector-type-case",
            json!("lower"),
            [":nth-child(ODD), :nth-child(2N + 1) {}"],
            [],
        )
        .test();
    }
}
