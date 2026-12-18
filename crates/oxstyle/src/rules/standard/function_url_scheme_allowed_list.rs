//! Specifies a list of allowed URL schemes in declaration `url()` arguments (`function-url-scheme-allowed-list`).

use oxc_css_parser::ast::Declaration;

use crate::{
    context::LintContext,
    utils::{
        OptionMatcher, for_each_declaration_url_scheme, options_matches,
        parse_primary_option_matchers,
    },
};

crate::define_oxstyle_rule! {
    /// Restricts explicit schemes in declaration `url()` arguments to an allow list.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/function-url-scheme-allowed-list>
    ///
    /// ### What it does
    ///
    /// The primary option accepts a scheme, a `/regex/`, or an array of either.
    /// Match against the lowercase scheme without its colon. The rule recognizes
    /// `data:` and schemes followed by `://`; relative and scheme-relative URLs
    /// are not checked. This rule does not check `@import` targets.
    ///
    /// With `["https", "data"]`:
    ///
    /// ```css
    /// a { background: url(http://www.example.com/file.jpg); } /* reported */
    /// ```
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to enforce a subset of URL schemes as a convention. For example, allow
    /// only `https` and `data`, as browsers
    /// [block `http` assets in `url()` on secure pages](https://developer.mozilla.org/en-US/docs/Web/Security/Defenses/Mixed_content#blockable_content).
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// a { background-image: url('file://file.jpg'); }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// a { background-image: url('example.com/file.jpg'); }
    /// ```
    "function-url-scheme-allowed-list", restriction,
    short_description = "Specify a list of allowed URL schemes";

    #[derive(Debug, Default, Clone)]
    pub struct FunctionUrlSchemeAllowedList {
        /// Compiled string or regular-expression matchers from the primary option.
        allowed: Vec<OptionMatcher>,
    }
}

impl FunctionUrlSchemeAllowedList {
    /// Constructs the rule from the primary configuration value (`string | RegExp | Array`).
    #[must_use]
    pub fn from_config(primary: &serde_json::Value) -> Self {
        Self {
            allowed: parse_primary_option_matchers(primary),
        }
    }
}

/// Formats the diagnostic message for a `url()` argument whose scheme is not in the allow list.
#[inline]
#[must_use]
pub fn rejected_message(scheme: &str) -> String {
    format!("Disallowed URL scheme \"{scheme}:\"")
}

impl crate::rules::CssRule for FunctionUrlSchemeAllowedList {
    fn from_configuration(
        primary: Option<&serde_json::Value>,
        _secondary: Option<&serde_json::Value>,
    ) -> Option<Self> {
        let primary = primary?;
        Some(FunctionUrlSchemeAllowedList::from_config(primary))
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

crate::impl_rule_runner!(FunctionUrlSchemeAllowedList, run = [Declaration]);

impl FunctionUrlSchemeAllowedList {
    fn check_declaration<'a>(&self, decl: &'a Declaration<'a>, ctx: &mut LintContext<'a>) {
        let raw = ctx.slice(decl.span);
        for_each_declaration_url_scheme(raw, decl.span.start, |scheme, span| {
            if !options_matches(&self.allowed, scheme) {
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
            "a { background: url('https://www.example.com/file.jpg'); }",
            "a { background-image: url('data:image/gif;base64,R0lGODlhAQABAIAAAAUEBAAAACwAAAAAAQABAAACAkQBADs='); }",
            "a { background-image: url('https://example.com:3000'); }",
            "a { background-image: url('//example.com:3000'); }",
            "@font-face { font-family: 'foo'; src: url('/path/to/foo.ttf'); }",
            "a { background: url(HTTPS://example.com/file.jpg); }",
            "a { background: some-url(); }",
            "a { background: url($image); }",
            "a { background: url(@image); }",
            "a { background: url(http://#{$host}/path); }",
            "a { background: url('http://@{host}/path'); }",
            "a { background: url(http://$(host)/path); }",
            "a { background: url(var(--image)); }",
            "a { background: url(example.com); }",
            "a { background: url(example.com:3000); }",
            "a { background: url(https://example.com:3000); }",
        ];

        let fail = vec![
            reject(
                "a { background: url(http://www.example.com/file.jpg); }",
                None,
                rejected_message("http"),
                (1, 21, 1, 52),
            ),
            reject(
                "a { background: url('http://www.example.com/file.jpg'); }",
                None,
                rejected_message("http"),
                (1, 21, 1, 54),
            ),
            reject(
                "a { background: url(\"http://www.example.com/file.jpg\"); }",
                None,
                rejected_message("http"),
                (1, 21, 1, 54),
            ),
            reject(
                "a { background: url('http://example.com:3000'); }",
                None,
                rejected_message("http"),
                (1, 21, 1, 46),
            ),
            reject(
                "@font-face { font-family: 'foo'; src: url('http://www.example.com/file.jpg'); }",
                None,
                rejected_message("http"),
                (1, 43, 1, 76),
            ),
            reject(
                "a { background: no-repeat center/80% url('http://www.example.com/file.jpg'); }",
                None,
                rejected_message("http"),
                (1, 42, 1, 75),
            ),
        ];

        Tester::new(
            "function-url-scheme-allowed-list",
            json!(["https", "data"]),
            &pass,
            &fail,
        )
        .test();
    }

    #[test]
    fn empty_config() {
        let pass = vec![
            "a { background: url('/path/to/file.jpg'); }",
            "a { background: url(//www.example.com/file.jpg); }",
            "a { background: url(\"//www.example.com/file.jpg\"); }",
            "a { background: url(example.com:3000); }",
        ];

        for config in [json!([]), json!("")] {
            let fail = vec![
                reject(
                    "a { background: url('https://www.example.com/file.jpg'); }",
                    None,
                    rejected_message("https"),
                    (1, 21, 1, 55),
                ),
                reject(
                    "a { background-image: url('data:image/gif;base64,R0lGODlhAQABAIAAAAUEBAAAACwAAAAAAQABAAACAkQBADs='); }",
                    None,
                    rejected_message("data"),
                    (1, 27, 1, 99),
                ),
            ];

            Tester::new("function-url-scheme-allowed-list", config, &pass, &fail).test();
        }
    }

    #[test]
    fn regex_and_extra_schemes() {
        let fail = vec![reject(
            "a { background: url(http://example.com/file.jpg); }",
            None,
            rejected_message("http"),
            (1, 21, 1, 48),
        )];

        Tester::new(
            "function-url-scheme-allowed-list",
            json!(["uri", "file", "https"]),
            ["a { background: url(https://example.com/file.jpg); }"],
            &fail,
        )
        .test();

        let pass = vec![
            "a { background: url(http://example.com/file.jpg); }",
            "a { background: url(HTTP://example.com/file.jpg); }",
            "a { background: url(https://example.com/file.jpg); }",
        ];

        for config in [json!(["/^http/"]), json!("/^http/")] {
            let fail = vec![
                reject(
                    "a { background: url(ftp://example.com/file.jpg); }",
                    None,
                    rejected_message("ftp"),
                    (1, 21, 1, 47),
                ),
                reject(
                    "a { background-image: url('data:image/gif;base64,R0lGODlhAQABAIAAAAUEBAAAACwAAAAAAQABAAACAkQBADs='); }",
                    None,
                    rejected_message("data"),
                    (1, 27, 1, 99),
                ),
            ];

            Tester::new("function-url-scheme-allowed-list", config, &pass, &fail).test();
        }
    }

    #[test]
    fn edge_cases() {
        let pass = vec![
            // `@import` at-rules are not declarations and must not be checked
            "@import url('http://www.example.com/file.css');",
            // Uppercase `VAR()` inside `url()` is skipped as non-standard syntax
            "a { background: url(VAR(--image)); }",
            // `url(...)` inside comments or strings is ignored
            "a { /* url(http://www.example.com/file.jpg) */ content: 'url(http://www.example.com/file.jpg)'; }",
            // Single string primary option (non-array)
            "a { background: url(https://www.example.com/file.jpg); }",
        ];

        let fail = vec![
            // Multiple `url()` calls in a single declaration: only disallowed schemes are reported
            reject_warnings(
                "a { background-image: url('https://example.com/a.jpg'), url('http://example.com/b.jpg'), url('ftp://example.com/c.jpg'); }",
                None,
                vec![
                    (rejected_message("http"), (1, 61, 1, 87)),
                    (rejected_message("ftp"), (1, 94, 1, 119)),
                ],
            ),
            // Padded whitespace inside `url(...)`: span covers full raw argument slice `args`
            reject(
                "a { background: url(  'http://www.example.com/file.jpg'  ); }",
                None,
                rejected_message("http"),
                (1, 21, 1, 58),
            ),
            // Mixed-case `uRl` and `HtTp` scheme reported as lowercase `"http"`
            reject(
                "a { background: uRl('HtTp://www.example.com/file.jpg'); }",
                None,
                rejected_message("http"),
                (1, 21, 1, 54),
            ),
            // Multi-byte UTF-8 before disallowed `url()` preserves exact column calculation
            reject(
                "/* привет */ a { background: url(http://www.example.com/file.jpg); }",
                None,
                rejected_message("http"),
                (1, 34, 1, 65),
            ),
        ];

        Tester::new(
            "function-url-scheme-allowed-list",
            json!("https"),
            &pass,
            &fail,
        )
        .test();
    }
}
