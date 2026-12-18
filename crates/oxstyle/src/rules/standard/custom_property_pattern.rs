//! Specifies a pattern for custom properties (`custom-property-pattern`).
//!
//! # Checked Constructs
//!
//! 1. **Declaration values (`var(...)`)**: Checks the first argument of every
//!    `var(...)` function call (case-insensitively) when it is a custom
//!    property (`--*`) with standard syntax.
//! 2. **Declaration properties**: Checks custom property declarations (`--*`)
//!    with standard syntax (`isStandardSyntaxProperty`), testing the name
//!    after stripping the leading `--`.
//! 3. **`@property` at-rules**: Checks every custom property word token in the
//!    prelude of `@property` at-rules.
//! 4. **Preprocessor interpolations**: Skips non-standard properties containing
//!    SCSS (`#{...}`), Less (`@{...}`), or PostCSS/JS (`$(...)`, `${...}`)
//!    interpolation, as well as `$var` and `@var` tokens.

use oxc_css_parser::Span;
use regex::Regex;
use serde_json::{Map, Value};

use crate::context::LintContext;
use crate::rules::CssRule;
use crate::utils::scan::{
    CustomPropertyStmt, ValNode, for_each_declaration_and_at_property, parse_value_nodes,
};
use crate::utils::syntax::is_standard_syntax_property;
use crate::utils::text::compile_pattern;

crate::define_oxstyle_rule! {
    /// Require custom property names to match a regular expression.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/custom-property-pattern>
    ///
    /// ### What it does
    ///
    /// Supply a bare regex string or `/pattern/` with optional `i` as the
    /// primary option. There are no secondary options. The match excludes
    /// the initial `--` and checks declarations, `@property` registrations,
    /// and names used as the first argument to `var()`. Nonstandard property
    /// syntax, such as preprocessor interpolation, is skipped.
    ///
    /// With `"^[a-z-]+$"`:
    ///
    /// ```css
    /// :root { --AccentColor: red; } /* reported */
    /// :root { --accent-color: red; } /* accepted */
    /// ```
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to enforce a convention. For example, require kebab-case names for
    /// consistency with the specifications' examples; a namespace, e.g. `^foo-`, so that a
    /// library's properties can't collide with a consumer's.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// :root { --boo-bar: 0; }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// :root { --foo-bar: 0; }
    /// ```
    "custom-property-pattern", style, short_description = "Specify a pattern for custom properties";
    #[derive(Debug, Clone)]
    pub struct CustomPropertyPattern {
        /// Compiled regular expression tested against the custom property name without `--`.
        regex: Regex,
        /// Original pattern string used in diagnostic messages.
        raw_pattern: String,
    }
}

impl CustomPropertyPattern {
    /// Constructs the rule from the primary and secondary configuration options.
    #[must_use]
    pub fn from_config(primary: &Value, _secondary: Option<&Map<String, Value>>) -> Option<Self> {
        let raw_pattern = primary.as_str()?.to_string();
        let regex = compile_pattern(&raw_pattern)?;
        Some(Self { regex, raw_pattern })
    }

    /// Returns `true` if `property` is either not a standard custom property or
    /// matches the configured pattern after stripping the leading `--`.
    #[inline]
    #[must_use]
    fn check_prop(&self, property: &str) -> bool {
        if !property.starts_with("--") || !is_standard_syntax_property(property) {
            return true;
        }
        self.regex.is_match(&property[2..])
    }

    /// Recursively walks a parsed value node tree and checks the first argument of `var(...)` calls.
    fn walk_value_node<'a>(
        &self,
        node: &ValNode<'a>,
        value_start: usize,
        ctx: &mut LintContext<'a>,
    ) {
        if let ValNode::Function { name, args } = node {
            if name.eq_ignore_ascii_case("var")
                && let Some(ValNode::Word { value, offset }) = args.first()
                && !self.check_prop(value)
            {
                let start = (value_start + *offset) as u32;
                let end = start + value.len() as u32;
                ctx.report(
                    Self::NAME,
                    Span { start, end },
                    expected_message(value, &self.raw_pattern),
                );
            }
            for arg in args {
                self.walk_value_node(arg, value_start, ctx);
            }
        }
    }
}

/// Formats the diagnostic message when a custom property does not match `pattern`.
#[must_use]
pub fn expected_message(property: &str, pattern: &str) -> String {
    format!("Expected \"{property}\" to match pattern \"{pattern}\"")
}

/// Fast, zero-allocation check for `/var\(/i` (`mayIncludeRegexes.varFunction`).
#[inline]
#[must_use]
fn contains_var_function(s: &str) -> bool {
    s.as_bytes()
        .windows(4)
        .any(|w| w.eq_ignore_ascii_case(b"var("))
}

impl CssRule for CustomPropertyPattern {
    fn from_configuration(primary: Option<&Value>, secondary: Option<&Value>) -> Option<Self> {
        Self::from_config(primary?, secondary.and_then(Value::as_object))
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let mut at_properties: Vec<(&'a str, usize)> = Vec::new();

        for_each_declaration_and_at_property(ctx.source, |stmt| match stmt {
            CustomPropertyStmt::AtProperty {
                params,
                params_start,
            } => {
                at_properties.push((params, params_start));
            }
            CustomPropertyStmt::Declaration {
                prop,
                prop_start,
                value,
                value_start,
            } => {
                if contains_var_function(value) {
                    for node in &parse_value_nodes(value, 0) {
                        self.walk_value_node(node, value_start, ctx);
                    }
                }
                if !self.check_prop(prop) {
                    let start = prop_start as u32;
                    let end = start + prop.len() as u32;
                    ctx.report(
                        Self::NAME,
                        Span { start, end },
                        expected_message(prop, &self.raw_pattern),
                    );
                }
            }
        });

        // Stylelint runs `root.walkAtRules(atRuleRegexes.propertyName, ...)` after `root.walkDecls`.
        for (params, params_start) in at_properties {
            for node in parse_value_nodes(params, 0) {
                if let ValNode::Word { value, offset } = node
                    && !self.check_prop(value)
                {
                    let start = (params_start + offset) as u32;
                    let end = start + value.len() as u32;
                    ctx.report(
                        Self::NAME,
                        Span { start, end },
                        expected_message(value, &self.raw_pattern),
                    );
                }
            }
        }
    }
}

crate::impl_rule_runner!(CustomPropertyPattern, run_once);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::expected_message;
    use crate::tester::{Tester, reject, reject_warnings};

    const NAME: &str = "custom-property-pattern";

    fn expected(property: &str, pattern: &str) -> String {
        expected_message(property, pattern)
    }

    #[test]
    fn custom_property_pattern_regex_foo() {
        let pattern = "/foo-.+/";
        let pass = [
            ":root { --foo-bar: 0; }",
            ":root { --boo-foo-bar: 0; }",
            ":root { --foo-color: #f00; } a { color: var(--foo-color); }",
            ":root { --foo-sub-color: #f00; } a { color: var(--foo-color, var(--foo-sub-color)); }",
            "a { --foo-color: var(); }",
        ];
        let fail = [
            reject(
                ":root { --boo-bar: 0; }",
                None,
                expected("--boo-bar", pattern),
                (1, 9, 1, 18),
            ),
            reject(
                ":root { --foo-: 0; }",
                None,
                expected("--foo-", pattern),
                (1, 9, 1, 15),
            ),
            reject(
                ":root { --foo-color: #f00; } a { color: var(--boo-color); }",
                None,
                expected("--boo-color", pattern),
                (1, 45, 1, 56),
            ),
            reject(
                ":root { --foo-sub-color: #f00; } a { color: var(--foo-color, var(--boo-sub-color)); }",
                None,
                expected("--boo-sub-color", pattern),
                (1, 66, 1, 81),
            ),
            reject(
                ":root { --foo-color: #f00; } a { color: VAR(--boo-color)); }",
                None,
                expected("--boo-color", pattern),
                (1, 45, 1, 56),
            ),
            reject_warnings(
                ":root { --foo-color: #f00; } a { color: var(--boo-color), var(--boo-sub-color)); }",
                None,
                vec![
                    (expected("--boo-color", pattern), (1, 45, 1, 56)),
                    (expected("--boo-sub-color", pattern), (1, 63, 1, 78)),
                ],
            ),
        ];
        Tester::new(NAME, json!([pattern]), pass, fail).test();
    }

    #[test]
    fn custom_property_pattern_string_foo() {
        let pattern = "foo-.+";
        let pass = [":root { --foo-bar: 0; }", ":root { --boo-foo-bar: 0; }"];
        let fail = [
            reject(
                ":root { --boo-bar: 0; }",
                None,
                expected("--boo-bar", pattern),
                (1, 9, 1, 18),
            ),
            reject(
                ":root { --foo-: 0; }",
                None,
                expected("--foo-", pattern),
                (1, 9, 1, 15),
            ),
        ];
        Tester::new(NAME, json!([pattern]), pass, fail).test();
    }

    #[test]
    fn custom_property_pattern_case_sensitive() {
        let pattern = "/^[A-Z][a-z]+-[a-z][a-zA-Z]+$/";
        let pass = [":root { --Foo-bar: 0; }", ":root { --Foo-barBaz: 0; }"];
        let fail = [
            reject(
                ":root { --boo-Foo-bar: 0; }",
                None,
                expected("--boo-Foo-bar", pattern),
                (1, 9, 1, 22),
            ),
            reject(
                ":root { --foo-bar: 0; }",
                None,
                expected("--foo-bar", pattern),
                (1, 9, 1, 18),
            ),
            reject(
                ":root { --Foo-Bar: 0; }",
                None,
                expected("--Foo-Bar", pattern),
                (1, 9, 1, 18),
            ),
        ];
        Tester::new(NAME, json!([pattern]), pass, fail).test();
    }

    #[test]
    fn custom_property_pattern_scss() {
        let pass = [
            "a { color: var($foo-color); }",
            "a { color: var(bar.$baz); }",
            "a { --#{$bar}: 0; }",
            "a { color: var( #{$bar} ); }",
            "a { color: var( --#{$bar} ); }",
        ];
        Tester::new(NAME, json!(["/foo-.+/"]), pass, [])
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn custom_property_pattern_at_property() {
        let pattern = "/^[a-z]+(?:-[a-z]+)*$/";
        let pass = ["@property --foo-bar {}", "@property --foo, --bar {}"];
        let fail = [
            reject(
                "@property --Foo-bar {}",
                None,
                expected("--Foo-bar", pattern),
                (1, 11, 1, 20),
            ),
            reject(
                "@property --foo- {}",
                None,
                expected("--foo-", pattern),
                (1, 11, 1, 17),
            ),
            reject(
                "@property --foo, --Bar {}",
                None,
                expected("--Bar", pattern),
                (1, 18, 1, 23),
            ),
        ];
        Tester::new(NAME, json!([pattern]), pass, fail).test();
    }

    #[test]
    fn custom_property_pattern_edge_cases() {
        // Case-insensitive regex flag `/i`
        let ci_pattern = "/^foo-[a-z]+$/i";
        let ci_pass = [":root { --FOO-BAR: 0; }", "a { color: var(--Foo-Bar); }"];
        let ci_fail = [reject(
            ":root { --BAR-FOO: 0; }",
            None,
            expected("--BAR-FOO", ci_pattern),
            (1, 9, 1, 18),
        )];
        Tester::new(NAME, json!([ci_pattern]), ci_pass, ci_fail).test();

        // Comments around custom property declaration and `@property` prelude, plus reporting order
        let pattern = "/^foo-.+$/";
        let pass = [
            // Multi-byte UTF-8 escapes in selectors and strings
            ":root { --foo-цвет: 1; } a.\\ä { content: \"\\🎨\"; color: var(--foo-цвет); }",
        ];
        let fail = [
            reject(
                ":root { /* c */ --boo-bar /* c */: 0; }",
                None,
                expected("--boo-bar", pattern),
                (1, 17, 1, 26),
            ),
            reject_warnings(
                "@property --Bad-one {}\na { --bad-two: 0; }",
                None,
                vec![
                    (expected("--bad-two", pattern), (2, 5, 2, 14)),
                    (expected("--Bad-one", pattern), (1, 11, 1, 20)),
                ],
            ),
        ];
        Tester::new(NAME, json!([pattern]), pass, fail).test();

        // Less interpolation and single-line `//` comments
        let less_pass = [
            "a { --@{bar}: 0; }",
            "a { color: var(--@{bar}); }",
            "// :root { --boo-bar: 0; }\n:root { --foo-bar: 0; }",
        ];
        Tester::new(NAME, json!([pattern]), less_pass, [])
            .with_custom_syntax("postcss-less")
            .test();
    }
}
