//! Disallows scheme-relative URLs (`function-url-no-scheme-relative`).
//!

//!
//! # Checked Constructs
//! 1. **Declarations**: Inspects every `url(...)` function call inside CSS
//!    declarations (`root.walkDecls`).
//! 2. **`@import` at-rules**: Inspects `url(...)` arguments inside `@import`
//!    preludes (matched case-insensitively via `atRuleRegexes.importName`).
//! 3. **Ignored constructs**: Skips non-standard URLs containing preprocessor
//!    variables or interpolations (`$var`, `@var`, `#{...}`, `@{...}`, `${...}`,
//!    `var(...)`, via `isStandardSyntaxUrl`), empty `url()` calls, path-relative
//!    URLs (`/`, `./`, `../`), and URLs with explicit schemes (`http://`,
//!    `https://`, `data:`).

use crate::{
    context::LintContext,
    utils::{is_standard_syntax_url, url_arguments},
};
use oxc_css_parser::{
    Span,
    ast::{AtRule, Declaration},
};

crate::define_oxstyle_rule! {
    /// Disallow scheme-relative urls.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/function-url-no-scheme-relative>
    ///
    /// ### What it does
    ///
    /// Set the primary option to `true`. This checks `url()` arguments in
    /// declarations and `@import` rules for a leading `//` with or without
    /// quotes. Path-relative URLs, URLs with an explicit scheme, and bare
    /// string `@import` targets are not checked.
    ///
    /// ```css
    /// @import url('//www.example.org/foo.css'); /* reported */
    /// @import url('../foo.css'); /* passes */
    /// ```
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to enforce a convention, as a
    /// [scheme-relative URL](https://url.spec.whatwg.org/#syntax-url-scheme-relative) takes its
    /// scheme from the page and so fails when the page is opened from disk.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// a {
    ///   background: url("//www.example.org/file.jpg");
    /// }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// a {
    ///   background: url("../file.jpg");
    /// }
    /// ```
    "function-url-no-scheme-relative", restriction, short_description = "Disallow scheme-relative urls";
        #[derive(Debug, Clone)]
    pub struct FunctionUrlNoSchemeRelative;
}

/// Diagnostic message reported when a `url()` uses a scheme-relative URL (`//...`).
const REJECTED_MESSAGE: &str = "Disallowed scheme-relative url";

/// Strips leading and trailing single or double quotes from a trimmed URL slice.
#[inline]
#[must_use]
fn strip_quotes(value: &str) -> &str {
    value
        .trim_start_matches(['\'', '"'])
        .trim_end_matches(['\'', '"'])
}

/// Scans `raw` for `url(...)` arguments and reports any standard scheme-relative URL.
fn check<'a>(raw: &'a str, base: u32, ctx: &mut LintContext<'a>) {
    for (start, end) in url_arguments(raw) {
        let url = strip_quotes(raw[start..end].trim());
        if !is_standard_syntax_url(url) || !url.starts_with("//") {
            continue;
        }
        ctx.report(
            FunctionUrlNoSchemeRelative::NAME,
            Span {
                start: base + start as u32,
                end: base + end as u32,
            },
            REJECTED_MESSAGE,
        );
    }
}

impl crate::rules::CssRule for FunctionUrlNoSchemeRelative {
    fn from_configuration(
        _primary: Option<&serde_json::Value>,
        _secondary: Option<&serde_json::Value>,
    ) -> Option<Self> {
        Some(FunctionUrlNoSchemeRelative)
    }
    fn run<'a>(
        &self,
        node: &crate::lint::semantic::AstNode<'a>,
        ctx: &mut crate::lint::context::LintContext<'a>,
    ) {
        match node.kind() {
            crate::lint::semantic::AstKind::Declaration(decl) => self.check_declaration(decl, ctx),
            crate::lint::semantic::AstKind::AtRule(at_rule) => self.check_at_rule(at_rule, ctx),
            _ => {}
        }
    }
}

crate::impl_rule_runner!(FunctionUrlNoSchemeRelative, run = [Declaration, AtRule]);

impl FunctionUrlNoSchemeRelative {
    fn check_declaration<'a>(&self, decl: &'a Declaration<'a>, ctx: &mut LintContext<'a>) {
        let raw = ctx.slice(decl.span);
        check(raw, decl.span.start, ctx);
    }

    fn check_at_rule<'a>(&self, at_rule: &'a AtRule<'a>, ctx: &mut LintContext<'a>) {
        if !at_rule.name.name.eq_ignore_ascii_case("import") {
            return;
        }
        let raw = ctx.slice(at_rule.span);
        check(raw, at_rule.span.start, ctx);
    }
}

#[cfg(test)]
mod tests {
    use super::REJECTED_MESSAGE;
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    #[test]
    fn stylelint_default_config() {
        let pass = [
            "a { background: url(); }",
            "a { background: url(''); }",
            "a { background: url(\"\"); }",
            "a { background: url(/); }",
            "a { background: url(./); }",
            "a { background: url(./file.jpg); }",
            "a { background: url(../file.jpg); }",
            "a { background: URL(../file.jpg); }",
            "a { background: url('../file.jpg'); }",
            "a { background: url(\"../file.jpg\"); }",
            "a { background: url('/path/to/file.jpg'); }",
            "a { background: url('https://www.example.org/file.jpg'); }",
            "a { background: url('http://www.example.org/file.jpg'); }",
            "a { background-image: url('data:image/gif;base64,R0lGODlhAQABAIAAAAUEBAAAACwAAAAAAQABAAACAkQBADs='); }",
            "@font-face { font-family: 'foo'; src: url('/path/to/foo.ttf'); }",
            "a { background: some-url(); }",
            "a { background: url($image); }",
            "a { background: url(@image); }",
            "a { background: url(var(--image)); }",
            "@import url('../foo.css');",
            "@import url(\"../foo.css\");",
            "@import url('/path/to/foo.css');",
            "@import url('https://www.example.org/foo.css');",
            "@import url('http://www.example.org/foo.css');",
        ];

        let fail = [
            reject(
                "a { background: url(//); }",
                None,
                REJECTED_MESSAGE,
                (1, 21, 1, 23),
            ),
            reject(
                "a { background: url(//www.example.org/file.jpg); }",
                None,
                REJECTED_MESSAGE,
                (1, 21, 1, 47),
            ),
            reject(
                "a { background: url('//www.example.org/file.jpg'); }",
                None,
                REJECTED_MESSAGE,
                (1, 21, 1, 49),
            ),
            reject(
                "a { background: url(\"//www.example.org/file.jpg\"); }",
                None,
                REJECTED_MESSAGE,
                (1, 21, 1, 49),
            ),
            reject(
                "a { background: url( \"//www.example.org/file.jpg\" ); }",
                None,
                REJECTED_MESSAGE,
                (1, 21, 1, 51),
            ),
            reject(
                "@font-face { font-family: 'foo'; src: url('//www.example.org/file.jpg'); }",
                None,
                REJECTED_MESSAGE,
                (1, 43, 1, 71),
            ),
            reject(
                "a { background: no-repeat center/80% url('//www.example.org/file.jpg'); }",
                None,
                REJECTED_MESSAGE,
                (1, 42, 1, 70),
            ),
            reject(
                "@import url('//www.example.org/foo.css')",
                None,
                REJECTED_MESSAGE,
                (1, 13, 1, 40),
            ),
            reject(
                "@import url(\"//www.example.org/foo.css\") screen and (min-width: 768px);",
                None,
                REJECTED_MESSAGE,
                (1, 13, 1, 40),
            ),
        ];

        Tester::new("function-url-no-scheme-relative", json!(true), pass, fail).test();
    }

    #[test]
    fn edge_cases_and_regressions() {
        let pass = [
            // Bare string @import (without url()) is not checked by this rule
            "@import '//www.example.org/foo.css';",
            // Other at-rules besides @import are not checked directly
            "@document url('//www.example.org/foo.css') {}",
            // Preprocessor / template interpolations inside url()
            "a { background: url(${variable}); }",
            "a { background: url('#{$host}/file.jpg'); }",
            "a { background: url('@{host}/file.jpg'); }",
            // Comments containing url(//...)
            "a { /* url('//www.example.org/file.jpg') */ background: none; }",
            // Function names containing `url` as a substring
            "a { background: my-url('//www.example.org/file.jpg'); }",
        ];

        let fail = [
            // Case-insensitive URL() and @IMPORT
            reject(
                "a { background: URL('//www.example.org/file.jpg'); }",
                None,
                REJECTED_MESSAGE,
                (1, 21, 1, 49),
            ),
            reject(
                "@IMPORT URL('//www.example.org/foo.css');",
                None,
                REJECTED_MESSAGE,
                (1, 13, 1, 40),
            ),
            // Multiple url() arguments in a single declaration
            reject_warnings(
                "a { background: url('/ok.jpg'), url('//a.example.org/1.jpg'), url(//b.example.org/2.jpg); }",
                None,
                vec![
                    (REJECTED_MESSAGE.to_string(), (1, 37, 1, 60)),
                    (REJECTED_MESSAGE.to_string(), (1, 67, 1, 88)),
                ],
            ),
            reject(
                "a { background: /* кириллица 🚀 */ url('//www.example.org/file.jpg'); }",
                None,
                REJECTED_MESSAGE,
                (1, 39, 1, 67),
            ),
        ];

        Tester::new("function-url-no-scheme-relative", json!(true), pass, fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }
}
