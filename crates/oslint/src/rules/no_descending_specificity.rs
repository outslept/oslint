//! Disallows selectors of lower specificity from coming after overriding selectors of higher
//! specificity (`no-descending-specificity`).
//!
//! # Checked Constructs
//! 1. **Style Rules with Declarations (`hasDeclaration`)**: Only checks standard style rules
//!    that contain declarations directly or inside nested at-rules.
//! 2. **Last Compound Selector Comparison (`lastCompoundSelectorWithoutPseudoClasses`)**:
//!    Normalizes and compares selectors that share the same final compound selector after
//!    stripping pseudo-classes (while preserving pseudo-elements such as `::before`, `:after`,
//!    and `::-webkit-slider-thumb`).
//! 3. **CSS Nesting Resolution (`resolveNestedSelectorsForRule`)**: Resolves nested selectors
//!    according to CSS Nesting (`@csstools/selector-resolve-nested`), wrapping complex or
//!    multi-selector parents in `:is(...)`.
//! 4. **At-Rule Context Isolation (`findAtRuleContext`)**: Evaluates each at-rule block in its
//!    own specificity comparison context.

use std::collections::HashMap;

use oxc_css_parser::{
    Allocator, ParserBuilder,
    ast::{
        ComplexSelector, ComplexSelectorChild, QualifiedRule, SelectorList, SimpleSelector,
        Statement, Stylesheet,
    },
};
use serde_json::{Map, Value};

use super::selector_max_specificity::{Specificity, specificity};
use crate::{
    context::LintContext,
    rules::Rule,
    utils::{
        LEVEL_ONE_AND_TWO_PSEUDO_ELEMENTS, OptionMatcher, ident_name, in_set_ignore_case,
        is_standard_syntax_rule, options_matches, parse_option_matchers,
    },
};

crate::define_stx_lint! {
    /// Report a less specific selector that follows a more specific selector with
    /// a comparable final compound.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/no-descending-specificity>
    ///
    /// Enable with `true`. The `ignore` option accepts exact selectors or
    /// slash-delimited regexes; `selectors-within-list` skips selector lists with
    /// more than one selector. Nested selectors are resolved, and each at-rule
    /// block is checked separately. This compares selectors in rules with
    /// declarations, not which properties they set or whether their elements overlap.
    ///
    /// `a` is reported here:
    ///
    /// ```css
    /// nav a { color: red; }
    /// a { color: blue; }
    /// ```
    "no-descending-specificity", suspicious,
    recommended = true,
    short_description = "Disallow selectors of lower specificity from coming after overriding selectors of higher specificity.";
    #[derive(Debug, Default)]
    pub struct NoDescendingSpecificity {
        /// Patterns for `ignore`.
        ignore: Vec<OptionMatcher>,
        /// Whether `"selectors-within-list"` is enabled in `ignore`.
        ignore_selectors_within_list: bool,
    }
}

/// Formats the diagnostic message when a lower-specificity selector follows a higher-specificity one.
#[must_use]
pub fn expected_message(
    subsequent: &str,
    prior: &str,
    prior_line: usize,
    subsequent_resolved: Option<&str>,
    prior_resolved: Option<&str>,
) -> String {
    let sub_label = match subsequent_resolved.filter(|s| !s.is_empty() && *s != subsequent) {
        Some(res) => format!("\"{subsequent}\" (\"{res}\")"),
        None => format!("\"{subsequent}\""),
    };
    let prior_label = match prior_resolved.filter(|s| !s.is_empty() && *s != prior) {
        Some(res) => format!("\"{prior}\" (\"{res}\")"),
        None => format!("\"{prior}\""),
    };
    format!(
        "Expected selector {sub_label} to come before selector {prior_label}, at line {prior_line}"
    )
}

/// Returns `true` if `statements` contain at least one declaration directly or inside a nested at-rule.
fn has_declarations(statements: &[Statement<'_>]) -> bool {
    statements.iter().any(|stmt| match stmt {
        Statement::Declaration(_) => true,
        Statement::AtRule(rule) => rule
            .block
            .as_ref()
            .is_some_and(|block| has_declarations(&block.statements)),
        _ => false,
    })
}

/// Computes the normalized comparison key for the final compound selector after stripping
/// pseudo-classes (while retaining Level 1/2/3/vendor pseudo-elements).
fn comparison_key(selector: &ComplexSelector<'_>, source: &str) -> Option<String> {
    let ComplexSelectorChild::CompoundSelector(compound) = selector.children.last()? else {
        return None;
    };
    let mut parts: Vec<_> = compound
        .children
        .iter()
        .filter_map(|node| {
            let pseudo_element = match node {
                SimpleSelector::PseudoClass(pseudo) => {
                    if !ident_name(&pseudo.name).is_some_and(|name| {
                        in_set_ignore_case(LEVEL_ONE_AND_TWO_PSEUDO_ELEMENTS, name)
                    }) {
                        return None;
                    }
                    true
                }
                SimpleSelector::PseudoElement(_) => true,
                _ => false,
            };
            let span = node.span();
            Some((
                pseudo_element,
                &source[span.start as usize..span.end as usize],
            ))
        })
        .collect();
    if parts.is_empty() {
        return None;
    }
    for segment in parts.split_mut(|(pseudo_element, _)| *pseudo_element) {
        segment.sort_unstable();
    }
    Some(parts.into_iter().map(|(_, raw)| raw).collect())
}

/// Recorded entry for a previously seen selector in the same comparison context.
struct Entry {
    label: String,
    specificity: Specificity,
    line: usize,
}

type Seen = HashMap<String, Vec<Entry>>;

impl NoDescendingSpecificity {
    /// Creates a new rule instance from secondary options.
    #[must_use]
    pub fn from_config(secondary: Option<&Map<String, Value>>) -> Self {
        let ignore = parse_option_matchers(secondary, "ignore");
        Self {
            ignore_selectors_within_list: options_matches(&ignore, "selectors-within-list"),
            ignore,
        }
    }

    /// Resolves each selector in `rule` against `parent_selectors` according to CSS Nesting
    /// (`@csstools/selector-resolve-nested`).
    fn resolve_rule_selectors(
        rule: &QualifiedRule<'_>,
        parent_selectors: Option<&[String]>,
        source: &str,
    ) -> Vec<String> {
        let parent_expr = parent_selectors.and_then(format_parent_selector_expr);
        rule.selector
            .selectors
            .iter()
            .map(|sel| {
                let raw = source[sel.span.start as usize..sel.span.end as usize].trim();
                match &parent_expr {
                    None => raw.to_string(),
                    Some(parent) => resolve_single_nested_selector(raw, parent),
                }
            })
            .collect()
    }

    /// Checks a single `QualifiedRule` and records its selectors in `seen`.
    fn check_rule<'a>(
        &self,
        rule: &QualifiedRule<'_>,
        resolved_selectors: &[String],
        seen: &mut Seen,
        ctx: &mut LintContext<'a>,
    ) {
        if (self.ignore_selectors_within_list && rule.selector.selectors.len() > 1)
            || !has_declarations(&rule.block.statements)
        {
            return;
        }
        let source = ctx.source;
        let line = ctx.line_index.line_col(source, rule.span.start).0;
        for (i, sel) in rule.selector.selectors.iter().enumerate() {
            let raw = ctx.slice(sel.span).trim();
            if options_matches(&self.ignore, raw) {
                continue;
            }
            let resolved = resolved_selectors.get(i).map_or(raw, |s| s.as_str().trim());
            let mut compare = |selector: &ComplexSelector<'_>, sel_source: &str| {
                let Some(key) = comparison_key(selector, sel_source) else {
                    return;
                };
                let spec = specificity(selector);
                let entries = seen.entry(key).or_default();
                let label = if raw == resolved {
                    format!("\"{raw}\"")
                } else {
                    format!("\"{raw}\" (\"{resolved}\")")
                };
                if let Some(prev) = entries.iter().find(|prev| prev.specificity > spec) {
                    ctx.report(
                        self.name(),
                        sel.span,
                        format!(
                            "Expected selector {label} to come before selector {}, at line {}",
                            prev.label, prev.line
                        ),
                    );
                }
                entries.push(Entry {
                    label,
                    specificity: spec,
                    line,
                });
            };
            if raw == resolved {
                compare(sel, source);
            } else {
                let allocator = Allocator::default();
                if let Ok(list) = ParserBuilder::new(&allocator, resolved)
                    .build()
                    .parse::<SelectorList>()
                {
                    for selector in &list.selectors {
                        compare(selector, resolved);
                    }
                }
            }
        }
    }

    /// Recursively walks `statements`, maintaining the current at-rule `seen` context and
    /// resolved ancestor selector list.
    fn check_statements<'a>(
        &self,
        statements: &[Statement<'_>],
        seen: &mut Seen,
        parent_selectors: Option<&[String]>,
        ctx: &mut LintContext<'a>,
    ) {
        for stmt in statements {
            match stmt {
                Statement::QualifiedRule(rule) => {
                    if !is_standard_syntax_rule(ctx.source, rule) {
                        continue;
                    }
                    let resolved = Self::resolve_rule_selectors(rule, parent_selectors, ctx.source);
                    self.check_rule(rule, &resolved, seen, ctx);
                    if !rule.block.statements.is_empty() {
                        self.check_statements(&rule.block.statements, seen, Some(&resolved), ctx);
                    }
                }
                Statement::AtRule(rule) => {
                    if let Some(block) = &rule.block {
                        self.check_statements(
                            &block.statements,
                            &mut Seen::new(),
                            parent_selectors,
                            ctx,
                        );
                    }
                }
                _ => {}
            }
        }
    }
}

/// Formats the parent selector expression for CSS Nesting substitution:
/// wraps in `:is(...)` if there are multiple parent selectors or if the single parent
/// selector is a complex selector (contains a top-level combinator).
fn format_parent_selector_expr(parents: &[String]) -> Option<String> {
    if parents.is_empty() {
        return None;
    }
    if parents.len() > 1 {
        return Some(format!(":is({})", parents.join(", ")));
    }
    let only = &parents[0];
    if is_complex_selector(only) {
        Some(format!(":is({only})"))
    } else {
        Some(only.clone())
    }
}

/// Returns `true` if `selector` parses as a complex selector containing at least one combinator.
fn is_complex_selector(selector: &str) -> bool {
    let allocator = Allocator::default();
    if let Ok(list) = ParserBuilder::new(&allocator, selector)
        .build()
        .parse::<SelectorList>()
    {
        list.selectors.len() != 1 || list.selectors[0].children.len() > 1
    } else {
        true
    }
}

/// Resolves a single child selector `raw` against `parent_expr` by replacing unescaped `&`
/// occurrences outside strings and comments, or prepending `{parent_expr} ` if `&` is absent.
fn resolve_single_nested_selector(raw: &str, parent_expr: &str) -> String {
    let bytes = raw.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    let mut last_copy = 0usize;
    let mut out = String::new();
    let mut found_amp = false;
    while i < len {
        match bytes[i] {
            b'\\' => {
                i = skip_escape(raw, i);
            }
            b'"' | b'\'' => {
                let quote = bytes[i];
                i += 1;
                while i < len {
                    if bytes[i] == b'\\' {
                        i = skip_escape(raw, i);
                    } else if bytes[i] == quote {
                        i += 1;
                        break;
                    } else {
                        i += 1;
                    }
                }
            }
            b'/' if i + 1 < len && bytes[i + 1] == b'*' => {
                i += 2;
                while i + 1 < len && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                    i += 1;
                }
                i = (i + 2).min(len);
            }
            b'&' => {
                found_amp = true;
                out.push_str(&raw[last_copy..i]);
                out.push_str(parent_expr);
                i += 1;
                last_copy = i;
            }
            _ => {
                i += 1;
            }
        }
    }
    if found_amp {
        out.push_str(&raw[last_copy..]);
        out
    } else {
        format!("{parent_expr} {raw}")
    }
}

/// Advances past a backslash escape sequence in `s` starting at `backslash_idx`.
#[inline]
fn skip_escape(s: &str, backslash_idx: usize) -> usize {
    if backslash_idx + 1 >= s.len() {
        return s.len();
    }
    backslash_idx
        + 1
        + s[backslash_idx + 1..]
            .chars()
            .next()
            .map_or(1, char::len_utf8)
}

/// Replaces trailing selector commas immediately preceding `{` (with only whitespace or comments
/// in between) with spaces of the same byte length so `oxc_css_parser` can parse rules like
/// `b a, { color: red; }` while preserving all byte offsets.
fn blank_trailing_selector_commas(source: &str) -> Option<String> {
    let bytes = source.as_bytes();
    let len = bytes.len();
    let mut commas_to_blank = Vec::new();
    let mut i = 0usize;
    while i < len {
        match bytes[i] {
            b'\\' => {
                i = skip_escape(source, i);
            }
            b'"' | b'\'' => {
                let quote = bytes[i];
                i += 1;
                while i < len {
                    if bytes[i] == b'\\' {
                        i = skip_escape(source, i);
                    } else if bytes[i] == quote {
                        i += 1;
                        break;
                    } else {
                        i += 1;
                    }
                }
            }
            b'/' if i + 1 < len && bytes[i + 1] == b'*' => {
                i += 2;
                while i + 1 < len && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                    i += 1;
                }
                i = (i + 2).min(len);
            }
            b'/' if i + 1 < len && bytes[i + 1] == b'/' => {
                i += 2;
                while i < len && bytes[i] != b'\n' {
                    i += 1;
                }
            }
            b',' => {
                let comma_idx = i;
                let mut j = i + 1;
                loop {
                    while j < len && bytes[j].is_ascii_whitespace() {
                        j += 1;
                    }
                    if j + 1 < len && bytes[j] == b'/' && bytes[j + 1] == b'*' {
                        j += 2;
                        while j + 1 < len && !(bytes[j] == b'*' && bytes[j + 1] == b'/') {
                            j += 1;
                        }
                        j = (j + 2).min(len);
                    } else if j + 1 < len && bytes[j] == b'/' && bytes[j + 1] == b'/' {
                        j += 2;
                        while j < len && bytes[j] != b'\n' {
                            j += 1;
                        }
                    } else {
                        break;
                    }
                }
                if j < len && bytes[j] == b'{' {
                    commas_to_blank.push(comma_idx);
                }
                i += 1;
            }
            _ => {
                i += 1;
            }
        }
    }
    if commas_to_blank.is_empty() {
        return None;
    }
    let mut out = String::with_capacity(len);
    let mut last = 0usize;
    for idx in commas_to_blank {
        out.push_str(&source[last..idx]);
        out.push(' ');
        last = idx + 1;
    }
    out.push_str(&source[last..]);
    Some(out)
}

impl Rule for NoDescendingSpecificity {
    fn name(&self) -> &'static str {
        Self::NAME
    }
    fn check_stylesheet<'a>(&self, stylesheet: &'a Stylesheet<'a>, ctx: &mut LintContext<'a>) {
        if let Some(sanitized) = blank_trailing_selector_commas(ctx.source) {
            let allocator = Allocator::default();
            if let Ok(parsed) = ParserBuilder::new(&allocator, &sanitized)
                .build()
                .parse::<Stylesheet>()
            {
                self.check_statements(&parsed.statements, &mut Seen::new(), None, ctx);
                return;
            }
        }
        if stylesheet.statements.is_empty()
            && let Some(last_brace) = ctx.source.rfind('}')
            && !ctx.source[last_brace + 1..].trim().is_empty()
        {
            let truncated = &ctx.source[..=last_brace];
            let allocator = Allocator::default();
            if let Ok(parsed) = ParserBuilder::new(&allocator, truncated)
                .build()
                .parse::<Stylesheet>()
            {
                self.check_statements(&parsed.statements, &mut Seen::new(), None, ctx);
                return;
            }
        }
        self.check_statements(&stylesheet.statements, &mut Seen::new(), None, ctx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{Tester, reject, reject_message, reject_warnings};
    use serde_json::json;

    #[test]
    fn stylelint_official_default_config() {
        let pass = vec![
            "a { color: red; } b a { color: red; }",
            "a b { color: red; } a b a b a b a b a b a b { color: red; }",
            "a { color: red; } a b { color: red; }",
            "a { color: red; } a + a { color: red; }",
            "a { color: red; } a[foo] { color: red; }",
            "a[foo] { color: red; } a { color: red; }",
            "a { b { color: red; } } c + b { color: red; }",
            "b a { color: red; } @media print { a { color: red; } }",
            "a { color: red; } a::after { color: red; }",
            "a { color: red; } a:hover { color: red; }",
            "a:hover { color: red; } a:hover::before { color: red; }",
            "a:hover::before { color: red; } a:hover { color: red; }",
            "a:not(.foo):hover { color: red; } a::before { color: red; }",
            "a::before { color: red; } a:not(.foo):hover { color: red; } ",
            "a::before { color: red; } a { color: red; } a:hover a:hover::before { color: red; } ",
            ".m:hover { color: red; } .b { color: red; }",
            ".menu:hover { color: red; } .burger { color: red; }",
            ".foo.bar, .foo.bar:focus { @mixin: foo; } .baz.bar, .baz.bar:focus {}",
            ".selector, { color: red; }",
            ".a:not(.b) .c:matches(.d, .e) .f:unknown(.g, .h) { color: red; } .a { color: red; }",
            ":root { --foo: {}; }",
            ":root { foo: { color: red; }; }",
            ":is(.buildResultsSummaryTable) span { color: red; } :is(.buildResultsSummaryTable) span:nth-child(2) { color: red; }",
            "a:hover { color: red; } a::before { color: red; }",
            "a:hover { color: red; } a::-webkit-slider-thumb { color: red; }",
            "p::-moz-focus-inner { color: red; } p { color: red; }",
            ":where(a :is(b, i)) { color: red; } :where(a) { color: red; }",
            "a :where(a, b) { color: red; } :where(c, d) { color: red; }",
            "a b :is(.foo) { color: red; } a :is(.bar) { color: red; }",
            ":is(.foo) { color: red; } :host { .bar { color: red; } }",
            "a { .foo.bar & { color: red; } } b { .foo & { color: red; } }",
            ".foo { & h2 { & + p { color: red; } } } h1 { & h2 { & + #baz { color: red; } } }",
            "b a {} a {}",
            "b a, b aa, b aaa { color: red; }\n/* stylelint-disable-next-line no-descending-specificity */\na, /* stylelint-disable-next-line no-descending-specificity */\naa,\n/* stylelint-disable-next-line no-descending-specificity */\naaa\n{ color: red; }",
            "a { b, & { i { color: red; } } }",
            "a { i { color: red; &:hover { color: red; } } } b { i { color: red; &:hover { color: red; } } }",
            ".tng-button {\n\t&:where(:not(.is-md, .is-lg)),\n\t.is-sm {\n\t\t.tng-icon {\n\t\t\tcolor: red;\n\t\t}\n\t}\n}",
            "nav {\n\ta {\n\t\tcolor: green;\n\t\t&:hover {\n\t\t\tbackground-color: #ccc;\n\t\t}\n\t}\n}\naside {\n\ta {\n\t\tcolor: blue;\n\t\t&:hover {\n\t\t\ttext-decoration: underline;\n\t\t}\n\t}\n}",
            ".foo.bar { color: red; } .bar.foo { color: red; }",
        ];
        let fail = vec![
            reject(
                "b a { color: red; } a { color: red; }",
                None,
                expected_message("a", "b a", 1, None, None),
                (1, 21, 1, 22),
            ),
            reject(
                "b a, { color: red; } a, { color: red; }",
                None,
                expected_message("a", "b a", 1, None, None),
                (1, 22, 1, 23),
            ),
            reject(
                "a + a { color: red; } a { color: red; }",
                None,
                expected_message("a", "a + a", 1, None, None),
                (1, 23, 1, 24),
            ),
            reject(
                "b > a[foo] { color: red; } a[foo] { color: red; }",
                None,
                expected_message("a[foo]", "b > a[foo]", 1, None, None),
                (1, 28, 1, 34),
            ),
            reject(
                "e > f, b + e + a { color: red; } c { color: red; } a d { color: red; } z, f + a, y { color: red; }",
                None,
                expected_message("f + a", "b + e + a", 1, None, None),
                (1, 75, 1, 80),
            ),
            reject(
                "a { & > b { color: red; } } b { color: red; }",
                None,
                expected_message("b", "& > b", 1, None, Some("a > b")),
                (1, 29, 1, 30),
            ),
            reject(
                "b a { color: red; } @media print { #c a { color: red; } a { color: red; } }",
                None,
                expected_message("a", "#c a", 1, None, None),
                (1, 57, 1, 58),
            ),
            reject(
                "a:hover { color: red; } a { color: red; } ",
                None,
                expected_message("a", "a:hover", 1, None, None),
                (1, 25, 1, 26),
            ),
            reject(
                "a:hover::before { color: red; } a::before { color: red; } a { color: red; } a:hover ",
                None,
                expected_message("a::before", "a:hover::before", 1, None, None),
                (1, 33, 1, 42),
            ),
            reject(
                "#foo .bar.baz { color: red; } .baz.bar { color: red; }",
                None,
                expected_message(".baz.bar", "#foo .bar.baz", 1, None, None),
                (1, 31, 1, 39),
            ),
            reject(
                "a { b:first-of-type { &:hover i::after { color: red; } } b:last-of-type { i::after { color: red; } } }",
                None,
                expected_message(
                    "i::after",
                    "&:hover i::after",
                    1,
                    Some(":is(a b:last-of-type) i::after"),
                    Some(":is(a b:first-of-type):hover i::after"),
                ),
                (1, 75, 1, 83),
            ),
            reject_warnings(
                ".a .b .c { color: red; } .b .c { color: red; } .c { color: red; }",
                None,
                vec![
                    (
                        expected_message(".b .c", ".a .b .c", 1, None, None),
                        (1, 26, 1, 31),
                    ),
                    (
                        expected_message(".c", ".a .b .c", 1, None, None),
                        (1, 48, 1, 50),
                    ),
                ],
            ),
            reject_warnings(
                ".a .b .c { color: red; } .b .c { color: red; } .c { color: red; } .d .b .c { color: red; } .b .c { color: red; } .c { color: red; }",
                None,
                vec![
                    (
                        expected_message(".b .c", ".a .b .c", 1, None, None),
                        (1, 26, 1, 31),
                    ),
                    (
                        expected_message(".c", ".a .b .c", 1, None, None),
                        (1, 48, 1, 50),
                    ),
                    (
                        expected_message(".b .c", ".a .b .c", 1, None, None),
                        (1, 92, 1, 97),
                    ),
                    (
                        expected_message(".c", ".a .b .c", 1, None, None),
                        (1, 114, 1, 116),
                    ),
                ],
            ),
            reject_warnings(
                "a { .foo.bar & { color: red; } } a { color: red; .foo & { color: red; } }",
                None,
                vec![
                    (
                        expected_message("a", ".foo.bar &", 1, None, Some(".foo.bar a")),
                        (1, 34, 1, 35),
                    ),
                    (
                        expected_message(
                            ".foo &",
                            ".foo.bar &",
                            1,
                            Some(".foo a"),
                            Some(".foo.bar a"),
                        ),
                        (1, 50, 1, 56),
                    ),
                ],
            ),
            reject(
                ".foo { & h2 { @media { color: red; } } } h1 { & h2 { @media { color: blue; } } }",
                None,
                expected_message("& h2", "& h2", 1, Some("h1 h2"), Some(".foo h2")),
                (1, 47, 1, 51),
            ),
            reject_warnings(
                "b a, b aa, b aaa { color: red; }\n/* a comment */\na, /* a comment */\naa,\n/* a comment */\naaa\n{ color: red; }",
                None,
                vec![
                    (expected_message("a", "b a", 1, None, None), (3, 1, 3, 2)),
                    (expected_message("aa", "b aa", 1, None, None), (4, 1, 4, 3)),
                    (
                        expected_message("aaa", "b aaa", 1, None, None),
                        (6, 1, 6, 4),
                    ),
                ],
            ),
            reject(
                "a {color: red }\n/* a comment */\nb:hover { color: red; }\nc { color: red; }\n/* b comment */\nb { color: red; }",
                None,
                expected_message("b", "b:hover", 3, None, None),
                (6, 1, 6, 2),
            ),
        ];
        Tester::new("no-descending-specificity", json!(true), &pass, &fail).test();

        Tester::new(
            "no-descending-specificity",
            json!(true),
            [
                ".foo { &--a, &--a#{&}--b {  div { color: red; } } }",
                "a,\n// comment2\nb { color: red; }",
            ],
            [],
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }

    #[test]
    fn stylelint_official_ignore_selectors_within_list() {
        let pass = vec![
            "b a { color: red; } h1, h2, h3, a { color: red; }",
            "b a { color: red; } a, h1, h2, h3 { color: red; }",
        ];
        let fail = vec![reject(
            "b a { color: red; } h1 { color: red; } h2 { color: red; } h3 { color: red; } a { color: red; }",
            None,
            expected_message("a", "b a", 1, None, None),
            (1, 78, 1, 79),
        )];
        Tester::new(
            "no-descending-specificity",
            json!([true, { "ignore": ["selectors-within-list"] }]),
            &pass,
            &fail,
        )
        .test();
    }

    #[test]
    fn includes_previous_selector_line() {
        let fail = [reject_message(
            "#a .bar { color: red; }\n.foo .bar { color: blue; }",
            None,
            "Expected selector \".foo .bar\" to come before selector \"#a .bar\", at line 1",
        )];
        Tester::new("no-descending-specificity", json!(true), [], &fail).test();
    }

    #[test]
    fn compares_last_compounds_without_pseudo_classes() {
        Tester::new(
            "no-descending-specificity",
            json!(true),
            ["a:hover::before { color: red; } a:hover { color: red; }"],
            [
                reject(
                    "a:hover::before { color: red; } a::before { color: red; } a { color: red; }",
                    None,
                    "Expected selector \"a::before\" to come before selector \"a:hover::before\", at line 1",
                    (1, 33, 1, 42),
                ),
                reject_message(
                    "#a .foo.bar { color: red; } .bar.foo { color: blue; }",
                    None,
                    "Expected selector \".bar.foo\" to come before selector \"#a .foo.bar\", at line 1",
                ),
            ],
        )
        .test();
    }

    #[test]
    fn compares_resolved_selectors_within_the_same_at_rule_context() {
        Tester::new(
            "no-descending-specificity",
            json!(true),
            [
                "b a {} a {}",
                "@media print { b a { color: red; } } a { color: blue; }",
            ],
            [
                reject_message(
                    "a { & > b { color: red; } } b { color: blue; }",
                    None,
                    "Expected selector \"b\" to come before selector \"& > b\" (\"a > b\"), at line 1",
                ),
                reject_message(
                    ".foo { & h2 { @media { color: red; } } } h1 { & h2 { @media { color: blue; } } }",
                    None,
                    "Expected selector \"& h2\" (\"h1 h2\") to come before selector \"& h2\" (\".foo h2\"), at line 1",
                ),
            ],
        )
        .test();
    }

    #[test]
    fn ignores_configured_selectors() {
        Tester::new(
            "no-descending-specificity",
            json!([true, {"ignore": ["#a .bar", "/^\\.foo/"]}]),
            ["#a .bar { color: red; } .foo .bar { color: blue; }"],
            &[],
        )
        .test();
        Tester::new(
            "no-descending-specificity",
            json!([true, {"ignore": ["selectors-within-list"]}]),
            [
                "#a .bar, .foo .bar { color: red; } .bar { color: blue; }",
                "b a { color: red; } a, b { color: blue; }",
            ],
            &[],
        )
        .test();
    }
}
