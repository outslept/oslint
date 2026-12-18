use crate::{
    context::LintContext,
    utils::{is_standard_syntax_selector, options_matches, parse_option_matchers},
};
use oxc_css_parser::{Span, Syntax, ast::Stylesheet};
use serde_json::{Map, Value};

crate::define_oxstyle_rule! {
    /// Reports unescaped line breaks inside quoted strings.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/string-no-newline>
    ///
    /// ### What it does
    ///
    /// Set to `true`. Use `ignore` with `"at-rule-preludes"` or `"declaration-values"`
    /// to exempt those contexts. Escaped line breaks are allowed. Does not fix violations.
    ///
    /// The literal newline in this CSS is reported:
    ///
    /// ```css
    /// a { content: "broken
    /// value"; }
    /// ```
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to avoid declarations that browsers ignore. An unescaped newline in a
    /// string
    /// [invalidates the whole declaration](https://drafts.csswg.org/css-syntax/#consume-string-token).
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// a {
    ///   content: "foo
    ///     bar";
    /// }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// a {
    ///   content: "foo\Abar";
    /// }
    /// ```
    "string-no-newline", correctness, recommended = true;
        #[derive(Debug, Clone)]
    pub struct StringNoNewline {
        ignore_preludes: bool,
        ignore_values: bool,
    }
}

impl StringNoNewline {
    pub fn from_config(secondary: Option<&Map<String, Value>>) -> Self {
        let ignore = parse_option_matchers(secondary, "ignore");
        Self {
            ignore_preludes: options_matches(&ignore, "at-rule-preludes"),
            ignore_values: options_matches(&ignore, "declaration-values"),
        }
    }

    fn check_range<'a>(&self, bytes: &[u8], mut i: usize, len: usize, ctx: &mut LintContext<'a>) {
        let mut head = None;
        let mut colon = false;
        let mut brackets = 0usize;
        let mut value_braces = 0usize;
        let mut pending = Vec::new();

        while i <= len {
            let byte = bytes.get(i).copied().unwrap_or(b';');

            if i + 1 < len && bytes[i] == b'<' && bytes[i + 1] == b'%' {
                i += 2;
                while i + 1 < len && !(bytes[i] == b'%' && bytes[i + 1] == b'>') {
                    i += 1;
                }
                i = (i + 2).min(len);
                continue;
            }

            if i + 1 < len && bytes[i] == b'/' && bytes[i + 1] == b'*' {
                i += 2;
                while i + 1 < len && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                    i += 1;
                }
                i += 2;
                continue;
            }

            if ctx.syntax != Syntax::Css
                && brackets == 0
                && byte == b'/'
                && bytes.get(i + 1) == Some(&b'/')
            {
                i += 2;
                while i < len && bytes[i] != b'\n' {
                    i += 1;
                }
                continue;
            }

            if brackets == 0 && colon {
                if byte == b'{'
                    && (value_braces > 0
                        || head.is_some_and(|start| bytes[start..].starts_with(b"--")))
                {
                    value_braces += 1;
                    i += 1;
                    continue;
                }
                if byte == b'}' && value_braces > 0 {
                    value_braces -= 1;
                    i += 1;
                    continue;
                }
            }

            if brackets == 0
                && value_braces == 0
                && (matches!(byte, b'{' | b'}' | b';')
                    || (ctx.syntax == Syntax::Sass && byte == b'\n'))
            {
                if !colon || byte == b'{' {
                    let is_valid_sel = head.is_none_or(|start| {
                        let sel = &ctx.source[start..i.min(len)];
                        is_standard_syntax_selector(sel.trim())
                    });
                    for span in pending.drain(..) {
                        if is_valid_sel {
                            ctx.report(Self::NAME, span, "Newline in string");
                        }
                    }
                } else {
                    pending.clear();
                }
                head = None;
                colon = false;
                i += 1;
                continue;
            }

            if !byte.is_ascii_whitespace() {
                head.get_or_insert(i);
            }

            match byte {
                b'(' | b'[' => brackets += 1,
                b')' | b']' => brackets = brackets.saturating_sub(1),
                b':' if brackets == 0 => colon = true,
                b'\\' => {
                    i += 2;
                    continue;
                }
                _ => {}
            }

            if matches!(byte, b'"' | b'\'') {
                let quote = byte;
                let start = i;
                let mut reported = false;
                i += 1;
                while i < len {
                    if bytes[i] == b'\\' {
                        if i + 1 < len
                            && bytes[i + 1] == b'\r'
                            && i + 2 < len
                            && bytes[i + 2] == b'\n'
                        {
                            i += 3;
                        } else {
                            i += 2;
                        }
                        continue;
                    }
                    if bytes[i] == quote {
                        i += 1;
                        break;
                    }
                    if !reported && matches!(bytes[i], b'\n' | b'\r') {
                        let span = Span {
                            start: start as u32,
                            end: i as u32,
                        };
                        if head.is_some_and(|start| bytes[start] == b'@') {
                            if !self.ignore_preludes {
                                ctx.report(Self::NAME, span, "Newline in string");
                            }
                        } else if self.ignore_values && colon {
                            pending.push(span);
                        } else {
                            ctx.report(Self::NAME, span, "Newline in string");
                        }
                        reported = true;
                    }
                    i += 1;
                }
                continue;
            }
            i += 1;
        }
    }
}

impl crate::rules::CssRule for StringNoNewline {
    fn from_configuration(
        _primary: Option<&serde_json::Value>,
        secondary: Option<&serde_json::Value>,
    ) -> Option<Self> {
        let secondary_map = secondary.and_then(serde_json::Value::as_object);
        Some(StringNoNewline::from_config(secondary_map))
    }
    fn run_once<'a>(&self, ctx: &mut crate::lint::context::LintContext<'a>) {
        let stylesheet = ctx.stylesheet;
        self.check_stylesheet(stylesheet, ctx);
    }
}

crate::impl_rule_runner!(StringNoNewline, run_once);

impl StringNoNewline {
    fn check_stylesheet<'a>(&self, _ast: &'a Stylesheet<'a>, ctx: &mut LintContext<'a>) {
        let bytes = ctx.source.as_bytes();
        if !bytes.contains(&b'\n') && !bytes.contains(&b'\r') {
            return;
        }
        let trimmed = ctx.source.trim_start();
        if trimmed.starts_with('<') && !trimmed.starts_with("<%") {
            let lower = ctx.source.to_ascii_lowercase();
            let mut search_from = 0usize;
            while let Some(rel_start) = lower[search_from..].find("<style") {
                let tag_start = search_from + rel_start;
                let Some(rel_gt) = lower[tag_start..].find('>') else {
                    break;
                };
                let content_start = tag_start + rel_gt + 1;
                let content_end = lower[content_start..]
                    .find("</style>")
                    .map_or(bytes.len(), |rel_end| content_start + rel_end);
                self.check_range(bytes, content_start, content_end, ctx);
                search_from = (content_end + 8).min(bytes.len());
            }
            return;
        }
        self.check_range(bytes, 0, bytes.len(), ctx);
    }
}

#[cfg(test)]
mod tests {
    use crate::{
        config::Config,
        project::pass::lint_once,
        tester::{Tester, reject},
    };
    use oxc_css_parser::Syntax;
    use serde_json::json;

    const REJECTED: &str = "Newline in string";

    #[test]
    fn default_options() {
        Tester::new(
            "string-no-newline",
            json!(true),
            [
                "a::before { content: 'one'; }",
                "a::before { content: 'one\\\ntwo'; }",
                "a::before { content: 'one\\Atwo'; }",
                "a[href^='one\\\r\ntwo'] { display: block; }",
                "a::before {\n\tcontent: 'one\\\n\ttwo';\n}",
                "p[href^=\"https://\"]:before {\n\ttop: 0;\n}",
            ],
            [
                reject(
                    "a::before { content: 'one\ntwo'; }",
                    None,
                    REJECTED,
                    (1, 22, 1, 26),
                ),
                reject(
                    "a::before { content: 'one\r\ntwo'; }",
                    None,
                    REJECTED,
                    (1, 22, 1, 26),
                ),
                reject(
                    "a[href^='one\r\ntwo'] { display: block; }",
                    None,
                    REJECTED,
                    (1, 9, 1, 13),
                ),
                reject("@import 'foo\n.css';", None, REJECTED, (1, 9, 1, 13)),
            ],
        )
        .test();
    }

    #[test]
    fn scss_syntax() {
        Tester::new(
            "string-no-newline",
            json!(true),
            ["/// it's within a comment\na {}"],
            [],
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }

    #[test]
    fn html_syntax() {
        Tester::new(
            "string-no-newline",
            json!(true),
            [
                "<span\n\tclass=\"\n\t\tclassName\n\t\"\n/>\n<style>\n\t.selector {\n\t\t--property: value;\n\t}\n</style>",
                "<p>this is fine.</p>\n<p>this isn't.</p>\n<span>this line is still affected.</span>\n<div style=\"ttt: auto\">actual issues are still reported</div>",
                "<style>\n.highlight {\n\tpadding: 2px;\n}\n<%- SEVERITY_COLORS.each do |severity, color| %>\n.severity.<%= severity %> {\n\tcolor: <%= color %>;\n}\n.highlight.<%= severity %> {\n\tbackground-color: <%= color.fade_out(0.4) %>;\n}\n</style>",
            ],
            [],
        )
        .with_custom_syntax("postcss-html")
        .test();
    }

    #[test]
    fn ignore_at_rule_preludes() {
        Tester::new(
            "string-no-newline",
            json!([true, { "ignore": ["at-rule-preludes"] }]),
            [
                "@import 'foo\n.css';",
                "@import 'foo\r\n.css';",
                "@import 'foo\n.css';",
            ],
            [
                reject(
                    "a::before { content: 'foo\nbar'; }",
                    None,
                    REJECTED,
                    (1, 22, 1, 26),
                ),
                reject("a[href^='foo\r\nbar'] {}", None, REJECTED, (1, 9, 1, 13)),
            ],
        )
        .test();
    }

    #[test]
    fn ignore_declaration_values() {
        Tester::new(
            "string-no-newline",
            json!([true, { "ignore": ["declaration-values"] }]),
            [
                "a::before { content: 'foo\nbar'; }",
                "a::before { content: 'foo\r\nbar'; }",
                "a::before {\n\tcontent: 'foo\n\tbar';\n}",
            ],
            [
                reject("a[href^='foo\r\nbar'] {}", None, REJECTED, (1, 9, 1, 13)),
                reject("@import 'foo\n.css';", None, REJECTED, (1, 9, 1, 13)),
            ],
        )
        .test();
    }

    #[test]
    fn ignore_is_scoped_to_the_requested_field() {
        let code = "@import 'foo\r\n.css';\na:is([href='one\ntwo']) { content: 'foo\nbar'; }";
        for (ignore, expected) in [
            ("at-rule-preludes", [(3, 12, 3, 16), (4, 19, 4, 23)]),
            ("declaration-values", [(1, 9, 1, 13), (3, 12, 3, 16)]),
        ] {
            let config = Config::from_json_str(
                &json!({"rules": {"string-no-newline": [true, {"ignore": [ignore]}]}}).to_string(),
            )
            .unwrap();
            let pass = lint_once(
                code,
                Syntax::Css,
                &crate::rules::build_rule_set(config.rules()),
                false,
            );
            let spans: Vec<_> = pass
                .warnings
                .iter()
                .map(|w| (w.line, w.column, w.end_line, w.end_column))
                .collect();
            assert_eq!(spans, expected);
        }
        Tester::new(
            "string-no-newline",
            json!([true, {"ignore": ["declaration-values"]}]),
            ["a { --foo: { 'one\ntwo' }; content: 'foo\nbar'; }"],
            [],
        )
        .test();
    }

    #[test]
    fn newline_span() {
        Tester::new(
            "string-no-newline",
            json!(true),
            ["a { content: \"line\\Aline\"; }"],
            [reject(
                "a { content: \"broken\nvalue\"; }",
                None,
                "Newline in string",
                (1, 14, 1, 21),
            )],
        )
        .test();
    }
}
