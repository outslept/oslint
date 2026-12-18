//! Disallow hex colors (`color-no-hex`).
//!
//! # Checked Constructs
//!
//! 1. **Declaration values**: Walks word and function nodes in declaration
//!    values with a `postcss-value-parser`-compatible scanner.
//! 2. **Hex color words**: Reports any standalone word matching `/^#[\da-z]+$/i`
//!    (valid 3-, 4-, 6-, 8-digit colors as well as `#` words of any other length).
//! 3. **Ignored constructs**: Comments, quoted strings, `url(...)` arguments
//!    (including fragments like `url(../fonts/dashicons.svg#dashicons)`),
//!    functions matching `ignoreFunctions`, and interpolations such as
//!    `#$type-box` or `#{$var}`.
use crate::{
    context::LintContext,
    lint::semantic::{AstKind, AstNode},
    rules::CssRule,
    utils::{
        ast::decl_value_raw,
        scan::{ValueNode, parse_declaration_value_nodes},
        text::StringOrRegex,
    },
};
use oxc_css_parser::Span;
use serde_json::Value;

crate::define_oxstyle_rule! {
    /// Disallow hex colors.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/color-no-hex>
    ///
    /// ### What it does
    ///
    /// Reports `#` words followed by ASCII alphanumerics (`/^#[\da-z]+$/i`)
    /// in declaration values, while ignoring `url(...)` arguments and functions
    /// matched by `ignoreFunctions`.
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to enforce a convention. For example, disallow hex colors in favor of
    /// `oklch()`, whose channels you can read and compare.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// a { color: #000; }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// a { color: black; }
    /// ```
    "color-no-hex", restriction,
    short_description = "Disallow hex colors.";
    #[derive(Debug, Clone)]
    pub struct ColorNoHex {
        /// Function name matchers from `ignoreFunctions`.
        ignore_functions: Vec<StringOrRegex>,
    }
}

/// Formats the diagnostic message for a disallowed hex color.
fn rejected_message(hex: &str) -> String {
    format!("Disallowed hex color \"{hex}\"")
}

impl CssRule for ColorNoHex {
    fn from_configuration(primary: Option<&Value>, secondary: Option<&Value>) -> Option<Self> {
        if primary?.as_bool() != Some(true) {
            return None;
        }
        let mut ignore_functions = Vec::new();
        if let Some(matchers) = secondary.and_then(|options| options.get("ignoreFunctions")) {
            StringOrRegex::collect_from_json(matchers, &mut ignore_functions);
        }
        Some(Self { ignore_functions })
    }

    fn run<'a>(&self, node: &AstNode<'a>, ctx: &mut LintContext<'a>) {
        let AstKind::Declaration(decl) = node.kind() else {
            return;
        };
        // `walkDecls` never visits the declaration test of `@supports (...)` or
        // `@import ... supports(...)`: postcss keeps it inside the at-rule params.
        if node.flags().in_supports_decl() {
            return;
        }
        let Some((value, value_span)) = decl_value_raw(ctx.source, decl) else {
            return;
        };
        if !value.contains('#') {
            return;
        }
        let nodes = parse_declaration_value_nodes(value);
        self.walk_nodes(&nodes, value, value_span.start, ctx);
    }
}

impl ColorNoHex {
    /// Mirrors `postcss-value-parser`'s `walk`: `url(...)` and ignored functions
    /// are skipped together with their children.
    fn walk_nodes(
        &self,
        nodes: &[ValueNode],
        value: &str,
        base_offset: u32,
        ctx: &mut LintContext<'_>,
    ) {
        for node in nodes {
            match node {
                ValueNode::Word { start, end } => {
                    let word = &value[*start..*end];
                    if is_hex_color(word) {
                        let span = Span {
                            start: base_offset + *start as u32,
                            end: base_offset + *end as u32,
                        };
                        ctx.report(Self::NAME, span, rejected_message(word));
                    }
                }
                ValueNode::Function {
                    name_start,
                    name_end,
                    children,
                    ..
                } => {
                    let name = &value[*name_start..*name_end];
                    if name.eq_ignore_ascii_case("url") || self.is_ignored_function(name) {
                        continue;
                    }
                    self.walk_nodes(children, value, base_offset, ctx);
                }
            }
        }
    }

    fn is_ignored_function(&self, name: &str) -> bool {
        self.ignore_functions
            .iter()
            .any(|matcher| matcher.is_match(name))
    }
}

/// Stylelint's `HEX` pattern: `/^#[\da-z]+$/i`.
fn is_hex_color(word: &str) -> bool {
    word.strip_prefix('#')
        .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_alphanumeric()))
}

crate::impl_rule_runner!(ColorNoHex, run = [Declaration]);

#[cfg(test)]
mod tests {
    use super::rejected_message;
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    const NAME: &str = "color-no-hex";

    #[test]
    fn stylelint_default_config() {
        let pass = &[
            "a { color: pink; }",
            "a { color: rgba(0, 0, 0, 0); }",
            "a { something: black, white, gray; }",
            "a { padding: 000; }",
            "a::before { content: \"#ababa\"; }",
            // Sass-like interpolation.
            "a { border-#$side: 0; }",
            "a { box-sizing: #$type-box; }",
            "@font-face {\nfont-family: dashicons;\nsrc: url(data:application/font-woff;charset=utf-8;base64, ABCDEF==) format(\"woff\"),\nurl(../fonts/dashicons.ttf) format(\"truetype\"),\nurl(../fonts/dashicons.svg#dashicons) format(\"svg\");\nfont-weight: normal;\nfont-style: normal;\n}",
        ];
        let fail = &[
            reject(
                "a { color: #12345; }",
                None,
                rejected_message("#12345"),
                (1, 12, 1, 18),
            ),
            reject(
                "a { color: #123456a; }",
                None,
                rejected_message("#123456a"),
                (1, 12, 1, 20),
            ),
            reject(
                "a { color: #cccccc; }",
                None,
                rejected_message("#cccccc"),
                (1, 12, 1, 19),
            ),
            reject(
                "a { something: #00c, red, white; }",
                None,
                rejected_message("#00c"),
                (1, 16, 1, 20),
            ),
            reject(
                "a { something: black, #fff1a1, rgb(250, 250, 0); }",
                None,
                rejected_message("#fff1a1"),
                (1, 23, 1, 30),
            ),
            reject(
                "a { something:black,white,#12345a; }",
                None,
                rejected_message("#12345a"),
                (1, 27, 1, 34),
            ),
            reject(
                "a { color: #ffff; }",
                None,
                rejected_message("#ffff"),
                (1, 12, 1, 17),
            ),
            reject(
                "a { color: #ffffffaa; }",
                None,
                rejected_message("#ffffffaa"),
                (1, 12, 1, 21),
            ),
        ];
        Tester::new(NAME, json!([true]), pass, fail).test();
    }

    #[test]
    fn stylelint_ignore_functions() {
        let pass = &[
            "a { color: var(--foo, #fff); }",
            "a { color: --foo(#fff); }",
        ];
        let fail = &[reject(
            "a { color: #ffffff; }",
            None,
            rejected_message("#ffffff"),
            (1, 12, 1, 19),
        )];
        Tester::new(
            NAME,
            json!([true, { "ignoreFunctions": ["var", "/^--/"] }]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn hex_next_to_an_ignored_function_is_still_reported() {
        // Only the function subtree is skipped, not the rest of the value.
        let pass = &["a { color: var(--a, #fff); }"];
        let fail = &[reject(
            "a { color: var(--a, #fff) #000; }",
            None,
            rejected_message("#000"),
            (1, 27, 1, 31),
        )];
        Tester::new(
            NAME,
            json!([true, { "ignoreFunctions": ["var"] }]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn declaration_forms_and_value_boundaries() {
        let pass = &[
            // `walkDecls` sees declarations only, not at-rule parameters.
            "@supports (color: #fff) { a { color: red; } }",
            // `url(...)` arguments are skipped, quoted or not.
            "a { background: url(#aabbcc); }",
            "a { background: url('#aabbcc'); }",
            "a { color: red /* #ff0000 🎨 */; }",
            "a { content: \"🎨 \\ä #fff\"; color: pink; }",
        ];
        let fail = &[
            // Without `ignoreFunctions`, `var()` arguments are walked.
            reject(
                "a { color: var(--foo, #fff); }",
                None,
                rejected_message("#fff"),
                (1, 23, 1, 27),
            ),
            // `!important` is not part of the value.
            reject(
                "a { color: #fff !important; }",
                None,
                rejected_message("#fff"),
                (1, 12, 1, 16),
            ),
            // Custom properties are declarations too.
            reject(
                "a { --x: #fff; }",
                None,
                rejected_message("#fff"),
                (1, 10, 1, 14),
            ),
        ];
        Tester::new(NAME, json!([true]), pass, fail).test();
    }

    #[test]
    fn scss_syntax() {
        let pass = &["a { color: #{$var}; }"];
        let fail = &[reject_warnings(
            "a { background-color: linear-gradient(#aaa, #ffff, #01234567); }",
            None,
            vec![
                (rejected_message("#aaa"), (1, 39, 1, 43)),
                (rejected_message("#ffff"), (1, 45, 1, 50)),
                (rejected_message("#01234567"), (1, 52, 1, 61)),
            ],
        )];
        Tester::new(NAME, json!([true]), pass, fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }
}
