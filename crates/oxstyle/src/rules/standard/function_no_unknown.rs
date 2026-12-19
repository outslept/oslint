//! Disallows unknown functions (`function-no-unknown`).
//!

//!
//! # Checked Constructs
//! 1. **Declaration values**: Tokenizes standard CSS declaration values and
//!    inspects every function call, including nested functions and functions
//!    inside custom property values (`--*`).
//! 2. **Known CSS functions**: Case-insensitively matches function names
//!    against the CSS specifications and `css-tree` syntax definitions.
//! 3. **Ignored constructs**: Skips non-standard interpolated values (`#{...}`,
//!    `@{...}`), CSS custom functions (`--*`), vendor-prefixed functions
//!    (`-webkit-*`, `-moz-*`, etc.), SCSS module-namespaced functions
//!    (`color.adjust()`, `math.div()`), and raw `url(...)` arguments.

use crate::{
    context::LintContext,
    utils::{
        OptionMatcher, ValueTokenKind, declaration_value_span, ident_span,
        is_standard_syntax_value, options_matches, parse_option_matchers,
    },
};
use oxc_css_parser::{Span, ast::Declaration};

crate::define_oxstyle_rule! {
    /// Disallow unknown functions.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/function-no-unknown>
    ///
    /// ### What it does
    ///
    /// Set the primary option to `true`. Known names are recognized regardless
    /// of case. Names beginning with `-` or preceded by a SCSS module namespace
    /// dot are skipped. Use `ignoreFunctions` with a literal name, a `/regex/`,
    /// or an array of either for project-specific names.
    ///
    /// ```css
    /// a { transform: theme(1px); } /* reported unless theme is ignored */
    /// ```
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to avoid mistyped functions, e.g. `rgbaa()`. Browsers
    /// [ignore the whole declaration](https://developer.mozilla.org/en-US/docs/Web/CSS/Guides/Syntax/Error_handling#errors_within_css_declaration_blocks).
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// a { transform: unknown(1); }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// a { transform: scale(1); }
    /// ```
    "function-no-unknown", correctness, recommended = true, short_description = "Disallow unknown functions";
        #[derive(Debug, Clone)]
    pub struct FunctionNoUnknown {
        /// Patterns matching function names to ignore (`ignoreFunctions`).
        ignore_functions: Vec<OptionMatcher>,
    }
}

/// Formats the diagnostic message when an unknown function name is encountered.
#[inline]
#[must_use]
fn rejected_message(name: &str) -> String {
    format!("Unknown function \"{name}\"")
}

/// Sorted list of known lowercase CSS function names from W3C specifications and `css-tree`.
///
/// Must remain in strict ASCII lexicographical order for [`binary_search`](slice::binary_search).
const KNOWN_FUNCTIONS: &[&str] = &[
    "abs",
    "acos",
    "alpha",
    "anchor",
    "anchor-size",
    "annotation",
    "asin",
    "atan",
    "atan2",
    "attr",
    "blur",
    "brightness",
    "calc",
    "calc-mix",
    "calc-size",
    "character-variant",
    "circle",
    "clamp",
    "color",
    "color-contrast",
    "color-mix",
    "color-stop",
    "conic-gradient",
    "container-progress",
    "content",
    "contrast",
    "contrast-color",
    "cos",
    "counter",
    "counters",
    "cross-fade",
    "cubic-bezier",
    "device-cmyk",
    "domain",
    "drop-shadow",
    "dynamic-range-limit-mix",
    "element",
    "ellipse",
    "env",
    "exp",
    "first-valid",
    "fit-content",
    "font-format",
    "font-tech",
    "format",
    "from",
    "grayscale",
    "hsl",
    "hsla",
    "hue-rotate",
    "hwb",
    "hypot",
    "if",
    "image",
    "image-set",
    "inset",
    "invert",
    "lab",
    "layer",
    "lch",
    "leader",
    "light-dark",
    "linear",
    "linear-gradient",
    "local",
    "log",
    "matrix",
    "matrix3d",
    "max",
    "media",
    "media-document",
    "media-progress",
    "min",
    "minmax",
    "mix",
    "mod",
    "oklab",
    "oklch",
    "opacity",
    "ornaments",
    "paint",
    "palette-mix",
    "path",
    "perspective",
    "polygon",
    "pow",
    "progress",
    "radial-gradient",
    "random",
    "ray",
    "rect",
    "regexp",
    "rem",
    "repeat",
    "repeating-conic-gradient",
    "repeating-linear-gradient",
    "repeating-radial-gradient",
    "rgb",
    "rgba",
    "rotate",
    "rotate3d",
    "rotatex",
    "rotatey",
    "rotatez",
    "round",
    "running",
    "saturate",
    "scale",
    "scale3d",
    "scalex",
    "scaley",
    "scalez",
    "scroll",
    "scroll-state",
    "selector",
    "sepia",
    "shape",
    "sibling-count",
    "sibling-index",
    "sign",
    "sin",
    "skew",
    "skewx",
    "skewy",
    "sqrt",
    "src",
    "steps",
    "string",
    "stripes",
    "style",
    "styleset",
    "stylistic",
    "superellipse",
    "supports",
    "swash",
    "symbols",
    "tan",
    "target-counter",
    "target-counters",
    "target-text",
    "tech",
    "to",
    "toggle",
    "transform-mix",
    "translate",
    "translate3d",
    "translatex",
    "translatey",
    "translatez",
    "type",
    "url",
    "url-prefix",
    "var",
    "view",
    "xywh",
];

/// Returns `true` if `name` is a recognized standard CSS function (case-insensitive).
#[inline]
#[must_use]
pub(crate) fn is_known_function(name: &str) -> bool {
    if name.bytes().all(|b| !b.is_ascii_uppercase()) {
        KNOWN_FUNCTIONS.binary_search(&name).is_ok()
    } else {
        let lower = name.to_ascii_lowercase();
        KNOWN_FUNCTIONS.binary_search(&lower.as_str()).is_ok()
    }
}

/// Returns `true` if a syntax grammar defines a function called `name`.
///
/// Mirrors Stylelint collecting `Function` nodes from every type, property, at-rule
/// prelude, and at-rule descriptor grammar in the configured lexer.
#[must_use]
fn grammar_defines_function(grammar: &str, name: &str) -> bool {
    let bytes = grammar.as_bytes();
    let name = name.as_bytes();
    if name.is_empty() || bytes.len() < name.len() {
        return false;
    }
    let is_name_byte = |byte: u8| {
        byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'\\') || byte >= 0x80
    };
    for start in 0..=bytes.len() - name.len() {
        if !bytes[start..start + name.len()].eq_ignore_ascii_case(name) {
            continue;
        }
        if start > 0 && is_name_byte(bytes[start - 1]) {
            continue;
        }
        if bytes.get(start + name.len()) == Some(&b'(') {
            return true;
        }
    }
    false
}

/// Returns `true` if the configured `languageOptions.syntax` defines function `name`.
fn language_defines_function(ctx: &LintContext<'_>, name: &str) -> bool {
    let syntax = &ctx.language().syntax;
    if syntax
        .types
        .values()
        .any(|g| grammar_defines_function(g, name))
        || syntax
            .properties
            .values()
            .any(|g| grammar_defines_function(g, name))
    {
        return true;
    }
    syntax.at_rules.values().any(|at_rule| {
        at_rule
            .prelude
            .as_deref()
            .is_some_and(|g| grammar_defines_function(g, name))
            || at_rule
                .descriptors
                .values()
                .any(|g| grammar_defines_function(g, name))
    })
}

/// Returns `true` if the function starting at `func_start` in `val_raw` is immediately
/// preceded by a SCSS module namespace (`<namespace>.`), such as `color.adjust(...)`.
#[inline]
#[must_use]
fn is_preceded_by_namespace_dot(val_raw: &str, func_start: usize) -> bool {
    let bytes = val_raw.as_bytes();
    if func_start < 2 || bytes[func_start - 1] != b'.' {
        return false;
    }

    let mut i = func_start - 1;
    while i > 0 {
        let b = bytes[i - 1];
        if b.is_ascii_alphanumeric() || b == b'-' || b == b'_' {
            i -= 1;
        } else {
            break;
        }
    }

    i < func_start - 1 && (bytes[i].is_ascii_alphabetic() || bytes[i] == b'-' || bytes[i] == b'_')
}

impl FunctionNoUnknown {
    /// Constructs the rule from optional secondary configuration options.
    #[must_use]
    pub fn from_config(secondary: Option<&serde_json::Map<String, serde_json::Value>>) -> Self {
        Self {
            ignore_functions: parse_option_matchers(secondary, "ignoreFunctions"),
        }
    }
}

impl crate::rules::CssRule for FunctionNoUnknown {
    fn from_configuration(
        _primary: Option<&serde_json::Value>,
        secondary: Option<&serde_json::Value>,
    ) -> Option<Self> {
        let secondary_map = secondary.and_then(serde_json::Value::as_object);
        Some(FunctionNoUnknown::from_config(secondary_map))
    }
    fn run<'a>(
        &self,
        node: &crate::lint::semantic::AstNode<'a>,
        ctx: &mut crate::lint::context::LintContext<'a>,
    ) {
        let crate::lint::semantic::AstKind::Declaration(decl) = node.kind() else {
            return;
        };
        self.check_declaration(decl, ctx);
    }
}

crate::impl_rule_runner!(FunctionNoUnknown, run = [Declaration]);

impl FunctionNoUnknown {
    fn check_declaration<'a>(&self, decl: &'a Declaration<'a>, ctx: &mut LintContext<'a>) {
        let Some(val_span) = declaration_value_span(
            ctx.source,
            ident_span(&decl.name).end,
            decl.span.end,
            decl.important.as_ref().map(|imp| imp.span.start),
        ) else {
            return;
        };
        let val_raw = ctx.slice(val_span);
        if !val_raw.contains('(') {
            return;
        }
        if !is_standard_syntax_value(val_raw) {
            return;
        }
        let mut url_depth: usize = 0;
        for token in crate::utils::value_tokens(ctx.source, val_span) {
            match token.kind {
                ValueTokenKind::Function => {
                    if url_depth > 0 {
                        url_depth += 1;
                        continue;
                    }
                    let name = token.raw.strip_suffix('(').unwrap_or(token.raw);
                    if name.eq_ignore_ascii_case("url") {
                        url_depth = 1;
                        continue;
                    }
                    let func_name = name.trim();
                    let rel_start = (token.span.start - val_span.start) as usize;
                    if func_name.is_empty()
                        || func_name.starts_with('-')
                        || func_name.contains('.')
                        || is_preceded_by_namespace_dot(val_raw, rel_start)
                    {
                        continue;
                    }
                    if options_matches(&self.ignore_functions, func_name)
                        || is_known_function(func_name)
                        || language_defines_function(ctx, func_name)
                    {
                        continue;
                    }
                    let name_span = Span {
                        start: token.span.start,
                        end: token.span.start + func_name.len() as u32,
                    };
                    ctx.report(Self::NAME, name_span, rejected_message(func_name));
                }
                _ if token.raw == "(" => {
                    if url_depth > 0 {
                        url_depth += 1;
                    }
                }
                ValueTokenKind::CloseParen => {
                    url_depth = url_depth.saturating_sub(1);
                }
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{KNOWN_FUNCTIONS, rejected_message};
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    #[test]
    fn known_functions_list_is_strictly_sorted() {
        for pair in KNOWN_FUNCTIONS.windows(2) {
            assert!(
                pair[0] < pair[1],
                "KNOWN_FUNCTIONS is not strictly sorted: {:?} >= {:?}",
                pair[0],
                pair[1]
            );
        }
    }

    #[test]
    fn stylelint_default_config() {
        let pass = [
            "a { transform: translate(1px); }",
            "a { transform: TRANSLATE(1px); }",
            "a { transform: --custom-function(1px); }",
            "a { transform: scale(0.5) translate(-100%, -100%); }",
            "a { animation-timeline: scroll(); }",
            "a { background: -webkit-gradient(linear, 0 50%, 0 100%, from(white), color-stop(0.5, yellow), to(red)); }",
            "a { height: calc(10px*(5*(10 - 5))); }",
            "a { top: anchor(bottom); }",
            "a { position: running(); }",
            "a { min-width: anchor-size(--button width); }",
            "a { transform: color.adjust(1px); transform: rgb(color.adjust(1px)); }",
            "a { color: light-dark(#777, #000); }",
            "a { offset-path: xywh(20px 30% 150% 200%); }",
            "a { animation-timing-function: linear(0, 0.25, 1); }",
            "h1 { string-set: Chapter content(); }",
            "@top-right { content: string(Chapter); }",
            "a { --color: if(media(width >= 1px): red; else: green); }",
            "a { color: contrast-color(var(--qux)); }",
        ];

        let fail = [
            reject(
                "a { transform: unknown(4); }",
                None,
                rejected_message("unknown"),
                (1, 16, 1, 23),
            ),
            reject(
                "a { transform: UNKNOWN(4); }",
                None,
                rejected_message("UNKNOWN"),
                (1, 16, 1, 23),
            ),
            reject(
                "a { width: calc(10% * unknown(1)); }",
                None,
                rejected_message("unknown"),
                (1, 23, 1, 30),
            ),
            reject(
                "a { top: bar(5px); }",
                None,
                rejected_message("bar"),
                (1, 10, 1, 13),
            ),
        ];

        Tester::new("function-no-unknown", json!(true), pass, fail).test();
    }

    #[test]
    fn stylelint_scss_syntax() {
        let pass = [
            "a { $list: (list) }",
            "a { --primary-color: #{theme(1px)}; }",
        ];

        Tester::new("function-no-unknown", json!(true), pass, [])
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn stylelint_ignore_functions() {
        let pass = [
            "a { transform: translate(1px); }",
            "a { transform: theme(1px); }",
            "a { transform: foo-func(1px); }",
            "a { transform: bar(1px); }",
            "a { transform: BAR(1px); }",
        ];

        let fail = [
            reject(
                "a { transform: unknown(1px); }",
                None,
                rejected_message("unknown"),
                (1, 16, 1, 23),
            ),
            reject(
                "a { transform: theme-custom(1px); }",
                None,
                rejected_message("theme-custom"),
                (1, 16, 1, 28),
            ),
        ];

        Tester::new(
            "function-no-unknown",
            json!([true, { "ignoreFunctions": ["theme", "/^foo-/", "/^bar$/i"] }]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn stylelint_language_options_syntax_functions() {
        let pass = ["a { top: foo(5px); }", "@bar { baz: qux(5px); }"];
        let fail = [reject(
            "a { top: bar(5px); }",
            None,
            rejected_message("bar"),
            (1, 10, 1, 13),
        )];
        Tester::new("function-no-unknown", json!(true), pass, fail)
            .with_language_options(json!({
                "syntax": {
                    "atRules": { "bar": { "descriptors": { "baz": "qux( <length> )" } } },
                    "properties": { "top": "| <foo()>" },
                    "types": { "foo()": "foo( <length-percentage> )" }
                }
            }))
            .test();
    }

    #[test]
    fn edge_cases_and_regressions() {
        let pass = [
            // Arbitrary SCSS module-namespaced functions at top-level and nested
            "a { width: math.div(10px, 2); height: calc(math.div(10px, 2) + 1px); }",
            "a { content: string.quote(hello); z-index: list.nth($items, 1); }",
            // Strings, comments, and url() arguments containing unknown function names
            "a { content: \"unknown(1px)\"; }",
            "a { /* unknown(1px) */ transform: translate(1px); }",
            "a { background: url(unknown(1px)); }",
            "a { background: url(\"unknown(1px)\"); }",
            // Vendor-prefixed functions
            "a { background: -moz-element(#id); }",
            "a { background: -ms-linear-gradient(top, #fff, #000); }",
        ];

        let fail = [
            // Multiple and nested unknown functions in a single declaration
            reject_warnings(
                "a { transform: foo(1px) bar(baz(2px)); }",
                None,
                vec![
                    (rejected_message("foo"), (1, 16, 1, 19)),
                    (rejected_message("bar"), (1, 25, 1, 28)),
                    (rejected_message("baz"), (1, 29, 1, 32)),
                ],
            ),
            // Unknown function after url() in the same declaration
            reject(
                "a { background: url(img.png), unknown(1px); }",
                None,
                rejected_message("unknown"),
                (1, 31, 1, 38),
            ),
            // Unknown function inside a custom property declaration
            reject(
                "a { --my-prop: unknown(1px); }",
                None,
                rejected_message("unknown"),
                (1, 16, 1, 23),
            ),
            // Un-namespaced `adjust()` is not a standard CSS function
            reject(
                "a { transform: adjust(1px); }",
                None,
                rejected_message("adjust"),
                (1, 16, 1, 22),
            ),
            // Multi-byte UTF-8 comment before an unknown function preserves exact byte spans
            reject(
                "a { transform: /* кириллица 🚀 */ unknown(1px); }",
                None,
                rejected_message("unknown"),
                (1, 34, 1, 41),
            ),
        ];

        Tester::new("function-no-unknown", json!(true), pass, fail).test();
    }
}
