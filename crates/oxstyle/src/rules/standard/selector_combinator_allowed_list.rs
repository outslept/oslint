//! Specifies a list of allowed selector combinators (`selector-combinator-allowed-list`).
//!
//! # Checked Constructs
//!
//! 1. **Standard combinators in style rules**: Inspects combinators (`>`, `+`,
//!    `~`, descendant whitespace normalized to `" "`, etc.) inside top-level
//!    and nested functional pseudo-class selectors (`:not(...)`, `:is(...)`,
//!    `:where(...)`, `:has(...)`).
//! 2. **Non-standard exclusions**: Ignores non-standard rules
//!    (`isStandardSyntaxRule`), reference combinators such as `/for/` or
//!    `/deep/`, and leading or trailing combinators in a selector container
//!    (e.g. `> a {}` or `:has(> a)`) per `isStandardSyntaxCombinator`.

use crate::{
    context::LintContext,
    utils::{
        OptionMatcher, has_interpolation, is_standard_syntax_selector, options_matches,
        parse_primary_option_matchers,
    },
};
use oxc_css_parser::{Span, ast::SelectorList};

#[must_use]
#[cfg(test)]
pub fn rejected_message(combinator: &str) -> String {
    format!("Disallowed combinator \"{combinator}\"")
}

crate::define_oxstyle_rule! {
    /// Enforces an allowlist of selector combinators.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/selector-combinator-allowed-list>
    ///
    /// ### What it does
    ///
    /// Set to a combinator or list of combinators (such as `">"`, `"+"`, `"~"`, or `" "` for
    /// descendant), or `/regex/` patterns. Whitespace in descendant combinators is normalized to a
    /// single space. Does not fix violations.
    ///
    /// Example: `[">", " "]` reports `a ~ b {}`.
    ///
    /// ### Why is this bad?
    ///
    /// Use this rule to enforce a subset of combinators as a convention. For example, allow
    /// only `>`, so that styles can't reach deep into the markup.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// a + b {}
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// a > b {}
    /// ```
    "selector-combinator-allowed-list", restriction;
        #[derive(Debug, Clone)]
    pub struct SelectorCombinatorAllowedList {
        pub list: Vec<OptionMatcher>,
    }
}

impl SelectorCombinatorAllowedList {
    pub fn from_config(primary: &serde_json::Value) -> Self {
        Self {
            list: parse_primary_option_matchers(primary),
        }
    }
    fn check_selector_span<'a>(&self, span: Span, ctx: &mut LintContext<'a>) {
        let raw = ctx.slice(span);
        if raw.trim().is_empty()
            || !is_standard_syntax_selector(raw)
            || has_interpolation(raw)
            || is_non_standard_rule_prelude(raw)
        {
            return;
        }
        for_each_top_level_combinator(raw, span.start, |comb_span, normalized| {
            if !options_matches(&self.list, normalized) {
                ctx.report(
                    Self::NAME,
                    comb_span,
                    format!("Disallowed combinator \"{normalized}\""),
                );
            }
        });
    }
}

impl crate::rules::CssRule for SelectorCombinatorAllowedList {
    fn from_configuration(
        primary: Option<&serde_json::Value>,
        _secondary: Option<&serde_json::Value>,
    ) -> Option<Self> {
        let primary = primary?;
        Some(SelectorCombinatorAllowedList::from_config(primary))
    }

    fn run_once<'a>(&self, ctx: &mut crate::lint::context::LintContext<'a>) {
        let stylesheet = ctx.stylesheet;
        self.check_stylesheet(stylesheet, ctx);
    }

    fn run<'a>(
        &self,
        node: &crate::lint::semantic::AstNode<'a>,
        ctx: &mut crate::lint::context::LintContext<'a>,
    ) {
        match node.kind() {
            crate::lint::semantic::AstKind::SelectorList(list) => {
                self.check_selector_list(list, node, ctx)
            }
            crate::lint::semantic::AstKind::UnknownQualifiedRule(rule) => {
                self.check_unknown_qualified_rule(rule, node, ctx)
            }
            _ => {}
        }
    }
}

crate::impl_rule_runner!(
    SelectorCombinatorAllowedList,
    both = [SelectorList, UnknownQualifiedRule]
);

impl SelectorCombinatorAllowedList {
    fn check_stylesheet<'a>(
        &self,
        ast: &'a oxc_css_parser::ast::Stylesheet<'a>,
        ctx: &mut LintContext<'a>,
    ) {
        if !ast.statements.is_empty() {
            return;
        }
        if let Some(brace) = ctx.source.find('{') {
            self.check_selector_span(
                Span {
                    start: 0,
                    end: brace as u32,
                },
                ctx,
            );
        }
    }
    fn check_selector_list<'a>(
        &self,
        list: &'a SelectorList<'a>,
        node: &crate::lint::semantic::AstNode<'a>,
        ctx: &mut LintContext<'a>,
    ) {
        if node.flags().in_keyframes() || node.flags().in_less_detached() {
            return;
        }
        self.check_selector_span(list.span, ctx);
    }
    fn check_unknown_qualified_rule<'a>(
        &self,
        rule: &'a oxc_css_parser::ast::UnknownQualifiedRule<'a>,
        node: &crate::lint::semantic::AstNode<'a>,
        ctx: &mut LintContext<'a>,
    ) {
        if node.flags().in_keyframes() || node.flags().in_less_detached() {
            return;
        }
        self.check_selector_span(rule.prelude.span, ctx);
    }
}

pub(crate) fn is_non_standard_rule_prelude(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.ends_with(':') {
        return true;
    }
    if trimmed.contains(") when") {
        return true;
    }
    for part in trimmed.split(',') {
        let part = part.trim();
        for token in part.split_whitespace() {
            if (token.starts_with('.') || token.starts_with('#'))
                && token.ends_with(')')
                && token.contains('(')
            {
                return true;
            }
        }
    }
    false
}

/// Scans `source` for top-level selector combinators (`>`, `+`, `~`, `||`, or descendant whitespace)
/// outside `[...]` and `(...)` (except recursing into `:has(...)`, whose `RelativeSelectorList` is
/// not visited via `check_selector_list`).
pub(crate) fn for_each_top_level_combinator<F>(source: &str, base_offset: u32, mut f: F)
where
    F: FnMut(Span, &str),
{
    for_each_combinator_inner(source, base_offset, &mut f);
}

fn for_each_combinator_inner<F>(source: &str, base_offset: u32, f: &mut F)
where
    F: FnMut(Span, &str),
{
    let bytes = source.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    let mut saw_token_in_selector = false;
    while i < len {
        let b = bytes[i];
        if b == b'\\' {
            saw_token_in_selector = true;
            i = (i + 2).min(len);
            continue;
        }
        if b == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < len && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(len);
            continue;
        }
        if b == b'/' && i + 1 < len && bytes[i + 1] == b'/' {
            while i < len && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if matches!(b, b'"' | b'\'') {
            saw_token_in_selector = true;
            let q = b;
            i += 1;
            while i < len && bytes[i] != q {
                if bytes[i] == b'\\' {
                    i += 1;
                }
                i += 1;
            }
            i = (i + 1).min(len);
            continue;
        }
        if b == b'[' {
            saw_token_in_selector = true;
            i += 1;
            let mut depth = 1usize;
            while i < len && depth > 0 {
                match bytes[i] {
                    b'\\' => i += 1,
                    b'"' | b'\'' => {
                        let q = bytes[i];
                        i += 1;
                        while i < len && bytes[i] != q {
                            if bytes[i] == b'\\' {
                                i += 1;
                            }
                            i += 1;
                        }
                    }
                    b'[' => depth += 1,
                    b']' => depth -= 1,
                    _ => {}
                }
                i += 1;
            }
            continue;
        }
        if b == b'(' {
            let is_has = source[..i].to_ascii_lowercase().ends_with(":has");
            saw_token_in_selector = true;
            let open_paren = i;
            i += 1;
            let mut depth = 1usize;
            while i < len && depth > 0 {
                match bytes[i] {
                    b'\\' => i += 1,
                    b'"' | b'\'' => {
                        let q = bytes[i];
                        i += 1;
                        while i < len && bytes[i] != q {
                            if bytes[i] == b'\\' {
                                i += 1;
                            }
                            i += 1;
                        }
                    }
                    b'(' => depth += 1,
                    b')' => depth -= 1,
                    _ => {}
                }
                i += 1;
            }
            if is_has && depth == 0 && i > open_paren + 1 {
                let inner = &source[open_paren + 1..i - 1];
                for_each_combinator_inner(inner, base_offset + open_paren as u32 + 1, f);
            }
            continue;
        }
        if b == b',' {
            saw_token_in_selector = false;
            i += 1;
            continue;
        }
        if b.is_ascii_whitespace() || matches!(b, b'>' | b'+' | b'~' | b'|') {
            if b == b'|' && (i + 1 >= len || bytes[i + 1] != b'|') {
                saw_token_in_selector = true;
                i += 1;
                continue;
            }
            let ws_start = i;
            let mut explicit_span: Option<(usize, usize, &'static str)> = None;
            while i < len {
                let cur = bytes[i];
                if cur.is_ascii_whitespace() {
                    i += 1;
                } else if cur == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
                    i += 2;
                    while i + 1 < len && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                        i += 1;
                    }
                    i = (i + 2).min(len);
                } else if cur == b'/' && i + 1 < len && bytes[i + 1] == b'/' {
                    while i < len && bytes[i] != b'\n' {
                        i += 1;
                    }
                } else if explicit_span.is_none() && matches!(cur, b'>' | b'+' | b'~') {
                    let s = match cur {
                        b'>' => ">",
                        b'+' => "+",
                        _ => "~",
                    };
                    explicit_span = Some((i, i + 1, s));
                    i += 1;
                } else if explicit_span.is_none()
                    && cur == b'|'
                    && i + 1 < len
                    && bytes[i + 1] == b'|'
                {
                    explicit_span = Some((i, i + 2, "||"));
                    i += 2;
                } else {
                    break;
                }
            }
            let ws_end = i;
            let has_selector_token_ahead = i < len && bytes[i] != b',';
            if saw_token_in_selector && has_selector_token_ahead {
                if let Some((exp_s, exp_e, exp_str)) = explicit_span {
                    f(
                        Span {
                            start: base_offset + exp_s as u32,
                            end: base_offset + exp_e as u32,
                        },
                        exp_str,
                    );
                } else {
                    f(
                        Span {
                            start: base_offset + ws_start as u32,
                            end: base_offset + ws_end as u32,
                        },
                        " ",
                    );
                }
            }
            continue;
        }
        saw_token_in_selector = true;
        i += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::rejected_message;
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    #[test]
    fn stylelint_array_and_string_configs() {
        let pass = vec![
            "a {}",
            "a, b {}",
            "a /for/ b {}",
            "a > b {}",
            "a:not(b > c) {}",
            "a b {}",
            "a\tb {}",
            "a\nb {}",
            "/* stylelint-disable-next-line selector-combinator-allowed-list */\na + b, /* stylelint-disable-next-line selector-combinator-allowed-list */\na + b,\n/* stylelint-disable-next-line selector-combinator-allowed-list */\na + b\n{}",
        ];
        let fail = vec![
            reject("a ~ b {}", None, rejected_message("~"), (1, 3, 1, 4)),
            reject(
                "a:not(b ~ c) {}",
                None,
                rejected_message("~"),
                (1, 9, 1, 10),
            ),
            reject("a,\nb + c {}", None, rejected_message("+"), (2, 3, 2, 4)),
            reject_warnings(
                "/* a comment */\na + b, /* a comment */\na + b,\n/* a comment */\na + b\n{}",
                None,
                vec![
                    (rejected_message("+"), (2, 3, 2, 4)),
                    (rejected_message("+"), (3, 3, 3, 4)),
                    (rejected_message("+"), (5, 3, 5, 4)),
                ],
            ),
        ];
        Tester::new(
            "selector-combinator-allowed-list",
            json!([">", " "]),
            &pass,
            &fail,
        )
        .test();

        let fail_tilde = vec![
            reject("a b {}", None, rejected_message(" "), (1, 2, 1, 3)),
            reject("a\tb {}", None, rejected_message(" "), (1, 2, 1, 3)),
            reject("a\n\tb {}", None, rejected_message(" "), (1, 2, 2, 2)),
        ];
        Tester::new(
            "selector-combinator-allowed-list",
            json!("~"),
            ["a ~ b {}"],
            &fail_tilde,
        )
        .test();
    }

    #[test]
    fn ignores_leading_trailing_and_non_standard_selectors() {
        let pass = vec!["> a {}", "a > {}", "a:has(> b) {}"];
        let fail = vec![reject(
            "a:has(> b + c) {}",
            None,
            rejected_message("+"),
            (1, 11, 1, 12),
        )];
        Tester::new(
            "selector-combinator-allowed-list",
            json!([">", " "]),
            &pass,
            &fail,
        )
        .test();

        Tester::new(
            "selector-combinator-allowed-list",
            json!([">", " "]),
            ["a + #{$b} {}"],
            [],
        )
        .with_custom_syntax("postcss-scss")
        .test();

        Tester::new(
            "selector-combinator-allowed-list",
            json!([">", " "]),
            [".mixin() {}"],
            [],
        )
        .with_custom_syntax("postcss-less")
        .test();
    }
}
