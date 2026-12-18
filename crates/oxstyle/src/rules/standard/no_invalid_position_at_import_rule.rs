//! Disallows invalid position `@import` rules (`no-invalid-position-at-import-rule`).
//!
//! # Checked Constructs
//!
//! 1. **Pre-order AST walk (`root.walk`)**: Walks statements in document order
//!    (including nested blocks) and tracks whether any preceding statement has
//!    invalidated the `@import` position.
//! 2. **Allowed preceding constructs**: Comments, `@charset` rules, `@import`
//!    rules, blockless `@layer` statements (`@layer foo;`), at-rules matching
//!    `ignoreAtRules`, declarations (such as `$var: 1` in SCSS), and
//!    non-standard preprocessor rules/at-rules (`isStandardSyntaxAtRule` /
//!    `isStandardSyntaxRule`) do not invalidate the `@import` position.
//! 3. **Disallowed preceding constructs**: Any standard style rule or any
//!    standard at-rule other than `@charset`, `@import`, blockless `@layer`, or
//!    an `ignoreAtRules` match marks all subsequent `@import` rules as invalid.
use crate::{
    context::LintContext,
    utils::{
        OptionMatcher, options_matches, parse_option_matchers, skip_block_comment_bounded,
        skip_line_comment_bounded, skip_string_bounded,
    },
};
use oxc_css_parser::ast::{AtRule, QualifiedRule, Statement, Stylesheet};
use serde_json::{Map, Value};

/// Diagnostic message emitted when an `@import` rule appears in an invalid position.
pub const REJECTED_MESSAGE: &str = "Invalid position for @import rule";

crate::define_oxstyle_rule! {
    /// Disallow invalid position `@import` rules.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/no-invalid-position-at-import-rule>
    ///
    /// ### What it does
    ///
    /// Enable with `true`. `@charset` and blockless `@layer` statements may
    /// precede `@import` rules. `ignoreAtRules` accepts exact names or
    /// slash-delimited regexes without `@` for additional at-rules that may
    /// precede imports.
    ///
    /// ```css
    /// a { color: red; }
    /// @import "base.css"; /* Rejected */
    /// ```
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to avoid stylesheets that never load. An `@import` after other rules,
    /// except `@charset` and `@layer`, is
    /// [ignored](https://developer.mozilla.org/en-US/docs/Web/CSS/Reference/At-rules/@import).
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// a {}
    /// @import 'foo.css';
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// @import 'foo.css';
    /// a {}
    /// ```
    "no-invalid-position-at-import-rule", correctness, recommended = true;
        #[derive(Debug, Clone)]
    pub struct NoInvalidPositionAtImportRule {
        /// Matcher patterns from `ignoreAtRules` secondary option.
        ignore_at_rules: Vec<OptionMatcher>,
    }
}

impl NoInvalidPositionAtImportRule {
    /// Creates a new rule instance from secondary options.
    #[must_use]
    pub fn from_config(secondary: Option<&Map<String, Value>>) -> Self {
        Self {
            ignore_at_rules: parse_option_matchers(secondary, "ignoreAtRules"),
        }
    }

    /// Walks a slice of statements in pre-order depth-first order, mirroring
    /// Stylelint's `root.walk(...)`.
    fn walk_statements<'a>(
        &self,
        statements: &'a [Statement<'a>],
        invalid_position: &mut bool,
        ctx: &mut LintContext<'a>,
    ) {
        let source = ctx.source;
        for stmt in statements {
            match stmt {
                Statement::AtRule(at_rule) => {
                    let name: &str = at_rule.name.name;
                    if !name.eq_ignore_ascii_case("charset")
                        && !name.eq_ignore_ascii_case("import")
                        && !(name.eq_ignore_ascii_case("layer") && at_rule.block.is_none())
                        && !options_matches(&self.ignore_at_rules, name)
                        && is_standard_syntax_at_rule(at_rule, source)
                    {
                        *invalid_position = true;
                    } else if name.eq_ignore_ascii_case("import") && *invalid_position {
                        ctx.report(Self::NAME, at_rule.span, REJECTED_MESSAGE);
                    }
                    if let Some(block) = &at_rule.block {
                        self.walk_statements(block.statements, invalid_position, ctx);
                    }
                }
                Statement::QualifiedRule(rule) => {
                    if is_standard_syntax_rule(rule, source) {
                        *invalid_position = true;
                    }
                    self.walk_statements(rule.block.statements, invalid_position, ctx);
                }
                Statement::KeyframeBlock(kf) => {
                    self.walk_statements(kf.block.statements, invalid_position, ctx);
                }
                _ => {}
            }
        }
    }
}

impl crate::rules::CssRule for NoInvalidPositionAtImportRule {
    fn from_configuration(
        _primary: Option<&serde_json::Value>,
        secondary: Option<&serde_json::Value>,
    ) -> Option<Self> {
        let secondary_map = secondary.and_then(serde_json::Value::as_object);
        Some(NoInvalidPositionAtImportRule::from_config(secondary_map))
    }
    fn run_once<'a>(&self, ctx: &mut crate::lint::context::LintContext<'a>) {
        let stylesheet = ctx.stylesheet;
        self.check_stylesheet(stylesheet, ctx);
    }
}

crate::impl_rule_runner!(NoInvalidPositionAtImportRule, run_once);

impl NoInvalidPositionAtImportRule {
    fn check_stylesheet<'a>(&self, stylesheet: &'a Stylesheet<'a>, ctx: &mut LintContext<'a>) {
        let mut invalid_position = false;
        self.walk_statements(stylesheet.statements, &mut invalid_position, ctx);
    }
}

/// Mirrors Stylelint's `isStandardSyntaxAtRule(node)`.
///
/// Ignores:
/// - SCSS `@content` (and other blockless, parameterless at-rules)
/// - Less variable declarations and detached rulesets (`@var: 1;`, `@ruleset: {};`)
/// - Less mixin calls (`@mixin();`)
/// - At-rules with interpolation in their name (`@#{foo}`, `@@var`, `@@{var}`)
#[must_use]
fn is_standard_syntax_at_rule(at_rule: &AtRule<'_>, source: &str) -> bool {
    let name_start = at_rule.name.span.start as usize;
    let name_end = at_rule.name.span.end as usize;
    let after_name_end = at_rule
        .block
        .as_ref()
        .map_or(at_rule.span.end as usize, |b| b.span.start as usize);
    if name_start >= name_end || name_end > after_name_end || after_name_end > source.len() {
        return false;
    }
    let raw_name = &source[name_start..name_end];
    if has_interpolation(raw_name) || raw_name.starts_with('@') {
        return false;
    }
    let after_name = &source[name_end..after_name_end];
    if after_name.starts_with("#{") || after_name.starts_with("@{") {
        return false;
    }
    let trimmed_after_name = strip_comments(after_name);
    let trimmed_after_name = trimmed_after_name.trim();
    // Less variable declaration or detached ruleset (`@var: 10px;`, `@detached: {};`)
    if trimmed_after_name.starts_with(':') {
        return false;
    }
    if at_rule.block.is_none() {
        // Less mixin call (`@mixin();`)
        if after_name.starts_with('(') {
            return false;
        }
        // SCSS `@content;` or blockless at-rule with empty params
        let params = trimmed_after_name
            .strip_suffix(';')
            .unwrap_or(trimmed_after_name)
            .trim();
        if params.is_empty() {
            return false;
        }
    }
    true
}

/// Mirrors Stylelint's `isStandardSyntaxRule(node)`.
///
/// Ignores:
/// - Selectors containing preprocessor interpolation (`#{...}`, `@{...}`, `${...}`, `$`)
/// - Less `:extend(...)` rules
/// - Less mixin definitions/calls and guarded rulesets (`.mixin() {}`, `... when (...) {}`)
/// - Custom property sets / Less detached rulesets / SCSS nested properties (`--foo: {}`)
#[must_use]
fn is_standard_syntax_rule(rule: &QualifiedRule<'_>, source: &str) -> bool {
    let start = rule.span.start as usize;
    let end = rule.block.span.start as usize;
    if start >= end || end > source.len() {
        return false;
    }
    let stripped = strip_comments(&source[start..end]);
    let selector = stripped.trim();
    if selector.is_empty() || has_interpolation(selector) {
        return false;
    }
    if selector.ends_with(':') || selector.ends_with(')') {
        return false;
    }
    if selector.contains(":extend(") || selector.contains(" when ") || selector.contains(" when(") {
        return false;
    }
    true
}

/// Returns `true` if `s` contains SCSS/Less/CSS-in-JS interpolation or variable syntax.
#[inline]
#[must_use]
fn has_interpolation(s: &str) -> bool {
    s.contains("#{") || s.contains("@{") || s.contains("${") || s.contains('$')
}

/// Strips `/* ... */` and `// ...` comments from `s`, preserving strings.
#[must_use]
fn strip_comments(s: &str) -> String {
    let bytes = s.as_bytes();
    let len = bytes.len();
    let mut out = String::with_capacity(len);
    let mut i = 0;
    while i < len {
        match bytes[i] {
            b'\'' | b'"' => {
                let start = i;
                i = skip_string_bounded(bytes, i, len);
                out.push_str(&s[start..i]);
            }
            b'/' if i + 1 < len && bytes[i + 1] == b'*' => {
                i = skip_block_comment_bounded(bytes, i, len);
            }
            b'/' if i + 1 < len && bytes[i + 1] == b'/' => {
                i = skip_line_comment_bounded(bytes, i, len);
            }
            _ => {
                let ch_len = s[i..].chars().next().map_or(1, char::len_utf8);
                out.push_str(&s[i..i + ch_len]);
                i += ch_len;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::REJECTED_MESSAGE;
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    #[test]
    fn stylelint_default_options() {
        Tester::new(
            "no-invalid-position-at-import-rule",
            json!(true),
            [
                "@import 'foo.css';\na {}",
                "/* some comment */\n@import 'foo.css';",
                "@charset 'utf-8';\n@import 'foo.css';",
                "@import 'foo.css';\n@import 'bar.css';",
                "@CHARSET 'utf-8';\n@imPORT 'foo.css';\n@import 'bar.css';",
                "@layer default;\n@import url(theme.css) layer(theme);",
            ],
            [
                reject(
                    "a {}\n@import 'foo.css';",
                    None,
                    REJECTED_MESSAGE,
                    (2, 1, 2, 18),
                ),
                reject(
                    "@media print {}\n@import url('foo.css');",
                    None,
                    REJECTED_MESSAGE,
                    (2, 1, 2, 23),
                ),
                reject(
                    "@layer foo {}\n@import url('foo.css');",
                    None,
                    REJECTED_MESSAGE,
                    (2, 1, 2, 23),
                ),
                reject(
                    "@media print {}\n@imPort URl('foo.css');",
                    None,
                    REJECTED_MESSAGE,
                    (2, 1, 2, 23),
                ),
                reject(
                    "@import 'foo.css';\na {}\n@import 'bar.css';",
                    None,
                    REJECTED_MESSAGE,
                    (3, 1, 3, 18),
                ),
                reject_warnings(
                    "a {}\n@import 'foo.css';\n@import 'bar.css';",
                    None,
                    vec![
                        (REJECTED_MESSAGE.to_string(), (2, 1, 2, 18)),
                        (REJECTED_MESSAGE.to_string(), (3, 1, 3, 18)),
                    ],
                ),
            ],
        )
        .test();
    }

    #[test]
    fn stylelint_ignore_at_rules() {
        Tester::new(
            "no-invalid-position-at-import-rule",
            json!([true, { "ignoreAtRules": ["bar", "/^my-/", "/foo/"] }]),
            [
                "@bar 'bar.css';\n@import 'foo.css';",
                "@foofoo 'bar.css';\n@import 'foo.css';",
                "@my-custom-rule {};\n@import 'foo.css';",
            ],
            [
                reject(
                    "@baz 'bar.css';\n@import 'foo.css';",
                    None,
                    REJECTED_MESSAGE,
                    (2, 1, 2, 18),
                ),
                reject(
                    "@bar 'bar.css';\n@baz 'bar.css';\n@import 'foo.css';",
                    None,
                    REJECTED_MESSAGE,
                    (3, 1, 3, 18),
                ),
            ],
        )
        .test();
    }

    #[test]
    fn stylelint_scss() {
        Tester::new(
            "no-invalid-position-at-import-rule",
            json!(true),
            [
                "$foo: 1;\n@import 'bar.css';",
                "// comment\n@import 'foo.css';",
            ],
            [reject(
                "a {}\n$foo: 0;\n@import 'bar.css';",
                None,
                REJECTED_MESSAGE,
                (3, 1, 3, 18),
            )],
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }

    #[test]
    fn ignored_at_rules_do_not_block_or_unblock_imports() {
        Tester::new(
            "no-invalid-position-at-import-rule",
            json!([true, {"ignoreAtRules": ["bar", "/^my-/i"]}]),
            ["@bar 'bar.css';\n@MY-custom {}\n@import 'foo.css';"],
            [
                reject(
                    "@BAR 'bar.css';\n@import 'foo.css';",
                    None,
                    REJECTED_MESSAGE,
                    (2, 1, 2, 18),
                ),
                reject(
                    "@baz 'bar.css';\n@my-custom {}\n@import 'foo.css';",
                    None,
                    REJECTED_MESSAGE,
                    (3, 1, 3, 18),
                ),
            ],
        )
        .test();
    }

    #[test]
    fn sass_variables_do_not_change_import_position() {
        Tester::new(
            "no-invalid-position-at-import-rule",
            json!(true),
            ["$theme: 1;\n@import 'foo.css';"],
            [reject(
                "a {}\n$theme: 1;\n@import 'foo.css';",
                None,
                REJECTED_MESSAGE,
                (3, 1, 3, 18),
            )],
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }

    #[test]
    fn nested_imports_and_non_standard_preprocessor_constructs() {
        Tester::new(
            "no-invalid-position-at-import-rule",
            json!([true, { "ignoreAtRules": ["my-wrapper", "use", "forward"] }]),
            [
                "@use 'vars';\n@forward 'mixins';\n@import 'foo.css';",
                "@my-wrapper {\n  @import 'foo.css';\n}",
                "@content;\n@import 'foo.css';",
                "@#{interpolated} {}\n@import 'foo.css';",
                "#{$selector} {}\n@import 'foo.css';",
            ],
            [
                reject(
                    "a {\n  @import 'foo.css';\n}",
                    None,
                    REJECTED_MESSAGE,
                    (2, 3, 2, 20),
                ),
                reject(
                    "@media print {\n  @import 'foo.css';\n}",
                    None,
                    REJECTED_MESSAGE,
                    (2, 3, 2, 20),
                ),
                reject(
                    "@my-wrapper {\n  a {}\n}\n@import 'foo.css';",
                    None,
                    REJECTED_MESSAGE,
                    (4, 1, 4, 18),
                ),
            ],
        )
        .with_custom_syntax("postcss-scss")
        .test();

        Tester::new(
            "no-invalid-position-at-import-rule",
            json!(true),
            [".mixin() {}\n@import 'foo.css';"],
            [],
        )
        .with_custom_syntax("postcss-less")
        .test();
    }
}
