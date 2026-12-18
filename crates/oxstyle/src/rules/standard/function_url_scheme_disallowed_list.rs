//! Specifies a list of disallowed URL schemes in declaration `url()` arguments (`function-url-scheme-disallowed-list`).

use oxc_css_parser::ast::Declaration;

use crate::{
    context::LintContext,
    utils::{
        OptionMatcher, for_each_declaration_url_scheme, options_matches,
        parse_primary_option_matchers,
    },
};

crate::define_oxstyle_rule! {
    /// Disallows specified explicit schemes in declaration `url()` arguments.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/function-url-scheme-disallowed-list>
    ///
    /// ### What it does
    ///
    /// The primary option accepts a scheme, a `/regex/`, or an array of either.
    /// Match against the lowercase scheme without its colon. The rule recognizes
    /// `data:` and schemes followed by `://`; relative and scheme-relative URLs
    /// are not checked. This rule does not check `@import` targets.
    ///
    /// With `"http"`:
    ///
    /// ```css
    /// a { background: url(HTTP://example.com/file.jpg); } /* reported */
    /// ```
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to enforce a convention. For example, disallow `http`, as browsers
    /// [block those assets on secure pages](https://developer.mozilla.org/en-US/docs/Web/Security/Defenses/Mixed_content#blockable_content);
    /// `data`, which inlines large assets into stylesheets.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// a { background-image: url('ftp://www.example.com/file.jpg'); }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// a { background-image: url('data:image/gif;base64,R0lGODlhAQABAIAAAAUEBAAAACwAAAAAAQABAAACAkQBADs='); }
    /// ```
    "function-url-scheme-disallowed-list", restriction,
    short_description = "Specify a list of disallowed URL schemes";

    #[derive(Debug, Default, Clone)]
    pub struct FunctionUrlSchemeDisallowedList {
        /// Compiled string or regular-expression matchers from the primary option.
        disallowed: Vec<OptionMatcher>,
    }
}

impl FunctionUrlSchemeDisallowedList {
    /// Constructs the rule from the primary configuration value (`string | RegExp | Array`).
    #[must_use]
    pub fn from_config(primary: &serde_json::Value) -> Self {
        Self {
            disallowed: parse_primary_option_matchers(primary),
        }
    }
}

/// Formats the diagnostic message for a `url()` argument whose scheme matches the disallow list.
#[inline]
#[must_use]
pub fn rejected_message(scheme: &str) -> String {
    format!("Disallowed URL scheme \"{scheme}:\"")
}

impl crate::rules::CssRule for FunctionUrlSchemeDisallowedList {
    fn from_configuration(
        primary: Option<&serde_json::Value>,
        _secondary: Option<&serde_json::Value>,
    ) -> Option<Self> {
        let primary = primary?;
        Some(FunctionUrlSchemeDisallowedList::from_config(primary))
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

crate::impl_rule_runner!(FunctionUrlSchemeDisallowedList, run = [Declaration]);

impl FunctionUrlSchemeDisallowedList {
    fn check_declaration<'a>(&self, decl: &'a Declaration<'a>, ctx: &mut LintContext<'a>) {
        if self.disallowed.is_empty() {
            return;
        }
        let raw = ctx.slice(decl.span);
        for_each_declaration_url_scheme(raw, decl.span.start, |scheme, span| {
            if options_matches(&self.disallowed, scheme) {
                ctx.report(Self::NAME, span, rejected_message(scheme));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    #[test]
    fn empty_config() {
        Tester::new(
            "function-url-scheme-disallowed-list",
            json!([]),
            ["a { background: url('http://www.example.com/file.jpg'); }"],
            [],
        )
        .test();

        Tester::new(
            "function-url-scheme-disallowed-list",
            json!(""),
            ["a { background: url('http://www.example.com/file.jpg'); }"],
            [],
        )
        .test();
    }

    #[test]
    fn default_config() {
        let pass = vec![
            "a { background: url(); }",
            "a { background: url(''); }",
            "a { background: url(\"\"); }",
            "a { background: url(:); }",
            "a { background: url(://); }",
            "a { background: url(//); }",
            "a { background: url(/); }",
            "a { background: url(./); }",
            "a { background: url(./file.jpg); }",
            "a { background: url(../file.jpg); }",
            "a { background: URL(../file.jpg); }",
            "a { background: url('../file.jpg'); }",
            "a { background: url(\"../file.jpg\"); }",
            "a { background: url('/path/to/file.jpg'); }",
            "a { background: url(//www.example.com/file.jpg); }",
            "a { background: url(\"//www.example.com/file.jpg\"); }",
            "a { background: url('http://www.example.com/file.jpg'); }",
            "a { background-image: url('http://example.com:3000'); }",
            "a { background-image: url('//example.com:3000'); }",
            "@font-face { font-family: 'foo'; src: url('/path/to/foo.ttf'); }",
            "a { background: url(HTTP://example.com/file.jpg); }",
            "a { background: some-url(); }",
            "a { background: url($image); }",
            "a { background: url(@image); }",
            "a { background: url(http://#{$host}/path); }",
            "a { background: url('http://@{host}/path'); }",
            "a { background: url(http://$(host)/path); }",
            "a { background: url(var(--image)); }",
            "a { background: url(example.com); }",
            "a { background: url(example.com:3000); }",
            "a { background: url(http://example.com:3000); }",
        ];

        let fail = vec![
            reject(
                "a { background-image: url('data:image/gif;base64,R0lGODlhAQABAIAAAAUEBAAAACwAAAAAAQABAAACAkQBADs='); }",
                None,
                rejected_message("data"),
                (1, 27, 1, 99),
            ),
            reject(
                "a { background: url(HTTPS://www.example.com/file.jpg); }",
                None,
                rejected_message("https"),
                (1, 21, 1, 53),
            ),
            reject(
                "a { background: url('https://www.example.com/file.jpg'); }",
                None,
                rejected_message("https"),
                (1, 21, 1, 55),
            ),
            reject(
                "a { background: url(\"https://www.example.com/file.jpg\"); }",
                None,
                rejected_message("https"),
                (1, 21, 1, 55),
            ),
            reject(
                "a { background: url('https://example.com:3000'); }",
                None,
                rejected_message("https"),
                (1, 21, 1, 47),
            ),
            reject(
                "@font-face { font-family: 'foo'; src: url('https://www.example.com/file.jpg'); }",
                None,
                rejected_message("https"),
                (1, 43, 1, 77),
            ),
            reject(
                "a { background: no-repeat center/80% url('https://www.example.com/file.jpg'); }",
                None,
                rejected_message("https"),
                (1, 42, 1, 76),
            ),
        ];

        Tester::new(
            "function-url-scheme-disallowed-list",
            json!(["https", "data"]),
            &pass,
            &fail,
        )
        .test();
    }

    #[test]
    fn regex_config() {
        let pass = vec![
            "a { background-image: url('data:image/gif;base64,R0lGODlhAQABAIAAAAUEBAAAACwAAAAAAQABAAACAkQBADs='); }",
            "a { background: url(./file.jpg); }",
        ];

        for config in [json!(["/^http/"]), json!("/^http/")] {
            let fail = vec![
                reject(
                    "a { background: url(https://example.com/file.jpg); }",
                    None,
                    rejected_message("https"),
                    (1, 21, 1, 49),
                ),
                reject(
                    "a { background: url(HTTPS://example.com/file.jpg); }",
                    None,
                    rejected_message("https"),
                    (1, 21, 1, 49),
                ),
                reject(
                    "a { background: url(http://example.com/file.jpg); }",
                    None,
                    rejected_message("http"),
                    (1, 21, 1, 48),
                ),
            ];

            Tester::new("function-url-scheme-disallowed-list", config, &pass, &fail).test();
        }
    }

    #[test]
    fn edge_cases() {
        let pass = vec![
            // `@import` at-rules are not declarations and must not be checked
            "@import url('https://www.example.com/file.css');",
            // Uppercase `VAR()` inside `url()` is skipped as non-standard syntax
            "a { background: url(VAR(--image)); }",
            // `url(...)` inside comments or strings is ignored
            "a { /* url(https://www.example.com/file.jpg) */ content: 'url(https://www.example.com/file.jpg)'; }",
            // Allowed scheme when single string primary option is configured
            "a { background: url(http://www.example.com/file.jpg); }",
        ];

        let fail = vec![
            // Multiple `url()` calls in a single declaration: only disallowed schemes are reported
            reject_warnings(
                "a { background-image: url('http://example.com/a.jpg'), url('https://example.com/b.jpg'), url('HTTPS://example.com/c.jpg'); }",
                None,
                vec![
                    (rejected_message("https"), (1, 60, 1, 87)),
                    (rejected_message("https"), (1, 94, 1, 121)),
                ],
            ),
            // Padded whitespace inside `url(...)`: span covers full raw argument slice `args`
            reject(
                "a { background: url(  'https://www.example.com/file.jpg'  ); }",
                None,
                rejected_message("https"),
                (1, 21, 1, 59),
            ),
            // Mixed-case `uRl` and `HtTpS` scheme reported as lowercase `"https"`
            reject(
                "a { background: uRl('HtTpS://www.example.com/file.jpg'); }",
                None,
                rejected_message("https"),
                (1, 21, 1, 55),
            ),
            // Multi-byte UTF-8 before disallowed `url()` preserves exact column calculation
            reject(
                "/* привет */ a { background: url(https://www.example.com/file.jpg); }",
                None,
                rejected_message("https"),
                (1, 34, 1, 66),
            ),
        ];

        Tester::new(
            "function-url-scheme-disallowed-list",
            json!("https"),
            &pass,
            &fail,
        )
        .test();
    }
}
