//! Disallows missing `var` function for custom properties (`custom-property-no-missing-var-function`).
//!
//! # Checked Constructs
//!
//! 1. **Known custom property collection (`getDeclaredCustomPropertyNames`)**:
//!    Collects all custom property names (`--*`) declared as declaration
//!    properties or registered via `@property` at-rules within the same
//!    stylesheet.
//! 2. **Skipped properties (`isPropertyAcceptingDashedIdent`)**:
//!    Skips declarations whose property grammar natively accepts a
//!    `<dashed-ident>` or `<custom-ident>` (such as `transition`,
//!    `animation-name`, `container-name`, `scroll-timeline-name`,
//!    `view-transition-name`, `position-try`, `anchor-name`, `grid-area`, etc.).
//! 3. **Special function argument positions**:
//!    - `var(--foo, <fallback>)`: Skips the first argument (`--foo`) and
//!      recursively checks fallback arguments.
//!    - `running(...)`: Skips `<custom-ident>` arguments such as
//!      `running(--foo)`, only drilling into fallback arguments when the first
//!      argument is `var(...)` (`running(var(--foo, --bar))`).
//!    - `anchor(...)` and `anchor-size(...)`: Skips `<anchor-name>` dashed
//!      identifiers appearing before the fallback comma, while still checking
//!      expressions (e.g. `calc(50% + --foo)`) and fallback arguments after
//!      the comma.
//!    - `style(...)`: Skips the custom property name before `:` in container
//!      style queries (`style(--foo: ...)`), while checking the value after `:`.

use std::collections::HashSet;

use oxc_css_parser::Span;

use crate::context::LintContext;
use crate::rules::CssRule;
use crate::utils::scan::{
    CustomPropertyStmt, ValNode, for_each_declaration_and_at_property, parse_value_nodes,
};
use crate::utils::text::strip_important;

crate::define_oxstyle_rule! {
    /// Flag references to known custom properties that omit `var()`.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/custom-property-no-missing-var-function>
    ///
    /// ### What it does
    ///
    /// Enable with `true`; there are no rule-specific secondary options. The
    /// rule only knows names declared or registered in the same stylesheet.
    /// It skips properties that accept dashed identifiers, such as `animation-name`,
    /// and dashed names in special function positions, such as an `anchor()` name.
    ///
    /// ```css
    /// :root { --accent: red; }
    /// a { color: --accent; }      /* reported */
    /// a { color: var(--accent); } /* accepted */
    /// ```
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to avoid declarations that browsers ignore. A custom property without
    /// [`var()`](https://developer.mozilla.org/en-US/docs/Web/CSS/Reference/Values/var), e.g.
    /// `--foo` alone, is a plain identifier that
    /// [most properties reject](https://developer.mozilla.org/en-US/docs/Web/CSS/Guides/Syntax/Error_handling#errors_within_css_declaration_blocks).
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// :root { --foo: red; }
    /// a { color: --foo; }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// :root { --foo: red; }
    /// a { color: var(--foo); }
    /// ```
    "custom-property-no-missing-var-function", correctness, recommended = true, short_description = "Disallow missing var function for custom properties";
    #[derive(Debug, Default, Clone)]
    pub struct CustomPropertyNoMissingVarFunction;
}

/// Formats the diagnostic message when a known custom property is used without `var()`.
#[must_use]
pub fn rejected_message(custom_property: &str) -> String {
    format!("Missing var function for \"{custom_property}\"")
}

/// CSS properties whose grammar accepts `<dashed-ident>` or `<custom-ident>`
/// when matched against `--test` by `css-tree`.
const PROPERTIES_ACCEPTING_DASHED_IDENT: &[&str] = &[
    "transition",
    "transition-property",
    "-webkit-transition",
    "-webkit-transition-property",
    "-moz-transition",
    "-moz-transition-property",
    "-o-transition",
    "-o-transition-property",
    "animation",
    "animation-name",
    "-webkit-animation",
    "-webkit-animation-name",
    "-moz-animation",
    "-moz-animation-name",
    "-o-animation",
    "-o-animation-name",
    "animation-timeline",
    "view-transition-name",
    "view-transition-class",
    "container",
    "container-name",
    "scroll-timeline",
    "scroll-timeline-name",
    "view-timeline",
    "view-timeline-name",
    "timeline-scope",
    "position-try",
    "position-try-fallbacks",
    "position-anchor",
    "anchor-name",
    "anchor-scope",
    "counter-reset",
    "counter-increment",
    "counter-set",
    "list-style",
    "list-style-type",
    "grid",
    "grid-row",
    "grid-row-start",
    "grid-row-end",
    "grid-column",
    "grid-column-start",
    "grid-column-end",
    "grid-area",
    "grid-template",
    "grid-template-areas",
    "grid-template-rows",
    "grid-template-columns",
    "will-change",
    "font-palette",
    "font-family",
    "color-profile",
    "voice-family",
    "page",
];

/// Returns `true` if `prop` natively accepts a `<dashed-ident>` or `<custom-ident>`.
#[inline]
#[must_use]
fn is_property_accepting_dashed_ident(prop: &str, ctx: &LintContext<'_>) -> bool {
    if PROPERTIES_ACCEPTING_DASHED_IDENT
        .iter()
        .any(|p| p.eq_ignore_ascii_case(prop))
    {
        return true;
    }
    ctx.language()
        .property_grammar(prop)
        .is_some_and(|grammar| {
            grammar.contains("<dashed-ident>") || grammar.contains("<custom-ident>")
        })
}

/// A scanned declaration record within the stylesheet.
struct DeclRecord<'a> {
    prop: &'a str,
    value: &'a str,
    value_start: usize,
}

/// Recursively checks a parsed value node for known custom properties missing `var()`.
fn check_node<'a>(
    node: &ValNode<'a>,
    value_start: usize,
    known: &HashSet<&'a str>,
    rule_name: &'static str,
    ctx: &mut LintContext<'a>,
) {
    match node {
        ValNode::Function { name, args } => {
            if name.eq_ignore_ascii_case("var") {
                for arg in args.iter().skip(1) {
                    check_node(arg, value_start, known, rule_name, ctx);
                }
                return;
            }
            if name.eq_ignore_ascii_case("running") {
                if let Some(ValNode::Function {
                    name: child_name,
                    args: child_args,
                }) = args.first()
                    && child_name.eq_ignore_ascii_case("var")
                {
                    for arg in child_args.iter().skip(1) {
                        check_node(arg, value_start, known, rule_name, ctx);
                    }
                }
                return;
            }
            if name.eq_ignore_ascii_case("anchor") || name.eq_ignore_ascii_case("anchor-size") {
                let comma_index = args.iter().position(ValNode::is_comma);
                for (idx, arg) in args.iter().enumerate() {
                    let is_anchor_name =
                        arg.is_dashed_ident() && comma_index.is_none_or(|c| idx < c);
                    if !is_anchor_name {
                        check_node(arg, value_start, known, rule_name, ctx);
                    }
                }
                return;
            }
            if name.eq_ignore_ascii_case("style") {
                let mut found_colon = false;
                for arg in args {
                    if let ValNode::Div { value: ":" } = arg {
                        found_colon = true;
                    } else if !found_colon && arg.is_dashed_ident() {
                        // Skip the custom property name before `:` in a `style()` query.
                    } else if found_colon {
                        check_node(arg, value_start, known, rule_name, ctx);
                    }
                }
                return;
            }
            for arg in args {
                check_node(arg, value_start, known, rule_name, ctx);
            }
        }
        ValNode::Word { value, offset } => {
            if !value.starts_with("--") {
                return;
            }
            // `postcss-value-parser` includes trailing semicolons in word tokens (e.g. inside `if(...)`).
            let clean_value = value.trim_end_matches(';');
            if !known.contains(clean_value) {
                return;
            }
            let start = (value_start + *offset) as u32;
            let end = start + clean_value.len() as u32;
            ctx.report(
                rule_name,
                Span { start, end },
                rejected_message(clean_value),
            );
        }
        ValNode::Div { .. } => {}
    }
}

impl CssRule for CustomPropertyNoMissingVarFunction {
    fn from_configuration(
        primary: Option<&serde_json::Value>,
        _secondary: Option<&serde_json::Value>,
    ) -> Option<Self> {
        (primary?.as_bool() == Some(true)).then_some(Self)
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let mut known_custom_properties: HashSet<&'a str> = HashSet::new();
        let mut decls: Vec<DeclRecord<'a>> = Vec::new();

        for_each_declaration_and_at_property(ctx.source, |stmt| match stmt {
            CustomPropertyStmt::AtProperty { params, .. } => {
                for node in parse_value_nodes(params, 0) {
                    if let ValNode::Word { value, .. } = node
                        && value.starts_with("--")
                    {
                        known_custom_properties.insert(value);
                    }
                }
            }
            CustomPropertyStmt::Declaration {
                prop,
                value,
                value_start,
                ..
            } => {
                if prop.starts_with("--") {
                    known_custom_properties.insert(prop);
                }
                decls.push(DeclRecord {
                    prop,
                    value: strip_important(value),
                    value_start,
                });
            }
        });

        if known_custom_properties.is_empty() {
            return;
        }

        for decl in decls {
            if !decl.value.contains("--") || is_property_accepting_dashed_ident(decl.prop, ctx) {
                continue;
            }
            for node in &parse_value_nodes(decl.value, 0) {
                check_node(
                    node,
                    decl.value_start,
                    &known_custom_properties,
                    Self::NAME,
                    ctx,
                );
            }
        }
    }
}

crate::impl_rule_runner!(CustomPropertyNoMissingVarFunction, run_once);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::rejected_message;
    use crate::tester::{Tester, reject, reject_warnings};

    const NAME: &str = "custom-property-no-missing-var-function";

    fn rejected(custom_property: &str) -> String {
        rejected_message(custom_property)
    }

    #[test]
    fn custom_property_no_missing_var_function_default() {
        let pass = [
            "a { color: --foo; }",
            "a { color: var(--foo); }",
            "a { color: env(--foo); }",
            "a { color: color(--foo 0% 0% 0% 0%); }",
            "a { color: calc(var(--foo) + var(--bar)); }",
            "a { color: var(--foo, red); }",
            "a { color: var(--foo, var(--bar)); }",
            "a { --foo: var(--bar); }",
            ":root { --foo: red; } a { color: var(--foo); }",
            "@property --foo {} a { color: var(--foo); }",
            ":--foo {}",
            "@media(--foo) {}",
            "@property --foo {} a { transition: --foo; }",
            "@property --foo {} a { position: running(--foo); }",
            "@property --foo {} a { view-transition-name: --foo; }",
            "@property --qux {} a { container-name: --qux; }",
            "@property --foo {} a { scroll-timeline-name: --foo; }",
            "@property --foo {} a { SCROLL-TIMELINE-NAME: --foo; }",
            "a { color: calc(var(--foo) + 100px); }",
            "a { color: var(--foo, calc(var(--bar) + 20px)); }",
            "a { color: calc(100px + var(--foo)); }",
            "a { color: var(--foo, var(--bar, var(--foobar, #000))); }",
            "button { --state: normal; background-color: if(style(--state: hover): gray; else: white;); }",
            "@property --state {} button { background-color: if(style(--state: hover): gray; else: white;); }",
            ":root { --theme: dark; } a { color: if(style(--theme: light): black; else: white;); }",
            "a { --foo: 1; --bar: 2; color: if(style(--foo: 1): if(style(--bar: 2): red; else: blue;); else: green;); }",
            "a { --foo: 1; --bar: 2; color: if(style(--foo: var(--bar)): red; else: green;); }",
            "a { --foo: 1; --color: red; color: if(style(--foo: 1): var(--color); else: green;); }",
            "a { animation-timeline: --foo; }",
            "a { timeline-scope: --foo; }",
            "@property --foo {} a { position-try: most-width --foo; }",
            "@property --foo {} a { top: anchor(--foo bottom); }",
        ];

        let fail = [
            reject(
                "a { --foo: red; color: --foo; }",
                None,
                rejected("--foo"),
                (1, 24, 1, 29),
            ),
            reject(
                "@property --foo {} a { color: --foo; }",
                None,
                rejected("--foo"),
                (1, 31, 1, 36),
            ),
            reject(
                "@property --foo, --bar {} a { color: --bar; }",
                None,
                rejected("--bar"),
                (1, 38, 1, 43),
            ),
            reject(
                ":root { --bar: 0; } a { --foo: --bar; }",
                None,
                rejected("--bar"),
                (1, 32, 1, 37),
            ),
            reject(
                ":root { --bar: 0px; } a { color: calc(var(--foo) + --bar); }",
                None,
                rejected("--bar"),
                (1, 52, 1, 57),
            ),
            reject(
                ":root { --foo: pink; }  a { color: --foo, red; }",
                None,
                rejected("--foo"),
                (1, 36, 1, 41),
            ),
            reject(
                ":root { --bar: 0; } a { color: --foo(--bar); }",
                None,
                rejected("--bar"),
                (1, 38, 1, 43),
            ),
            reject_warnings(
                ":root {\n\t--bar: 0;\n\t--baz: 0;\n}\na {\n\t--foo: --bar;\n\tcolor: --baz;\n}",
                None,
                vec![
                    (rejected("--bar"), (6, 9, 6, 14)),
                    (rejected("--baz"), (7, 9, 7, 14)),
                ],
            ),
            reject_warnings(
                "@property --bar {}\n@property --baz {}\na {\n\t--foo: --bar;\n\tcolor: --baz;\n}",
                None,
                vec![
                    (rejected("--bar"), (4, 9, 4, 14)),
                    (rejected("--baz"), (5, 9, 5, 14)),
                ],
            ),
            reject(
                "a {\n\t--foo: red;\n\t--bar: blue;\n\tcolor: var(--foo, --bar);\n}",
                None,
                rejected("--bar"),
                (4, 20, 4, 25),
            ),
            reject(
                "a {\n\t--foo: qux;\n\t--bar: baz;\n\tposition: running(var(--foo, --bar));\n}",
                None,
                rejected("--bar"),
                (4, 31, 4, 36),
            ),
            reject(
                "a {\n\t--foo: red;\n\t--bar: blue;\n\t--baz: green;\n\tcolor: var(--foo, var(--bar, --baz));\n}",
                None,
                rejected("--baz"),
                (5, 31, 5, 36),
            ),
            reject(
                "a { --foo: 1; --bar: 2; color: if(style(--foo: --bar): red; else: green;); }",
                None,
                rejected("--bar"),
                (1, 48, 1, 53),
            ),
            reject(
                "a { --foo: 1; --color: red; color: if(style(--foo: 1): --color; else: green;); }",
                None,
                rejected("--color"),
                (1, 56, 1, 63),
            ),
            reject(
                "a { --foo: 10px; --bar: 0; top: anchor(--bar bottom, --foo); }",
                None,
                rejected("--foo"),
                (1, 54, 1, 59),
            ),
            reject(
                "a { --foo: 10px; --bar: 0; width: anchor-size(--bar width, --foo); }",
                None,
                rejected("--foo"),
                (1, 60, 1, 65),
            ),
            reject(
                "a { --foo: 10px; --bar: 0; top: anchor(--bar calc(50% + --foo)); }",
                None,
                rejected("--foo"),
                (1, 57, 1, 62),
            ),
        ];

        Tester::new(NAME, json!([true]), pass, fail).test();
    }

    #[test]
    fn custom_property_no_missing_var_function_language_options() {
        let pass = [":root { --foo: red; } a { color: --foo; }"];
        Tester::new(NAME, json!([true]), pass, [])
            .with_language_options(json!({
                "syntax": { "properties": { "color": "| <dashed-ident>" } }
            }))
            .test();
    }

    #[test]
    fn custom_property_no_missing_var_function_edge_cases() {
        let pass = [
            // Unquoted and quoted `url(...)` containing `--foo` must not be treated as a bare custom property
            ":root { --foo: red; } a { background: url(http://example.com/--foo); }",
            ":root { --foo: red; } a { background: url(\"--foo\"); }",
            // Vendor-prefixed and additional properties accepting `<dashed-ident>` / `<custom-ident>`
            "@property --foo {} a { -webkit-animation-name: --foo; }",
            "@property --foo {} a { -webkit-transition-property: --foo; }",
            "@property --foo {} a { font-family: --foo; }",
            // Case-insensitive special functions (`VAR`, `RUNNING`, `ANCHOR`, `ANCHOR-SIZE`, `STYLE`)
            ":root { --foo: red; } a { color: VAR(--foo); }",
            "@property --foo {} a { position: RUNNING(--foo); }",
            "@property --foo {} a { top: ANCHOR(--foo bottom); }",
            "@property --foo {} a { width: ANCHOR-SIZE(--foo width); }",
            ":root { --theme: dark; } a { color: if(STYLE(--theme: light): black; else: white;); }",
            // Multi-byte UTF-8 escapes in selectors, strings, and values
            ":root { --цвет: red; } a.\\ä { content: \"\\🎨 --цвет\"; color: var(--цвет); }",
        ];

        let fail = [
            // Trailing `!important` without whitespace before `!`
            reject(
                ":root { --foo: red; } a { color: --foo!important; }",
                None,
                rejected("--foo"),
                (1, 34, 1, 39),
            ),
            // Comments inside `@property` prelude and between property name and `:`
            reject(
                "@property /* c */ --foo {} a { --bar /* c */: 1; color: --foo; }",
                None,
                rejected("--foo"),
                (1, 57, 1, 62),
            ),
            // Multi-byte UTF-8 custom property name
            reject(
                ":root { --цвет: red; } a { color: --цвет; }",
                None,
                rejected("--цвет"),
                (1, 35, 1, 41),
            ),
        ];

        Tester::new(NAME, json!([true]), pass, fail).test();

        // SCSS single-line `//` comments should neither declare custom properties nor be checked
        let scss_pass = [
            "// :root { --foo: red; }\na { color: --foo; }",
            ":root { --foo: red; }\na {\n  // color: --foo;\n  color: var(--foo);\n}",
        ];
        Tester::new(NAME, json!([true]), scss_pass, [])
            .with_custom_syntax("postcss-scss")
            .test();
    }
}
