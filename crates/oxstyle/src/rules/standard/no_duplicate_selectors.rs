//! Disallows duplicate selectors within a stylesheet (`no-duplicate-selectors`).
//!
//! # Checked Constructs
//!
//! 1. **Same-Rule Selector Lists (`checkSelectorsInTheSameRule`)**: Reports
//!    duplicate selectors within a single rule's selector list (e.g., `a, a {}`).
//! 2. **Cross-Rule Selector Lists (`checkSelectorListInDifferentRules`)**:
//!    When `disallowInList` is `false` (default), resolves nested selectors,
//!    normalizes and sorts each rule's selector list as a combined unit, and
//!    reports rules whose normalized selector list duplicates an earlier rule in
//!    the same at-rule context (e.g., `a, b {} b, a {}`).
//! 3. **Cross-Rule Individual Selectors (`checkSelectorsInDifferentRules`)**:
//!    When `disallowInList: true`, compares each individual resolved selector
//!    against all previously seen selectors in the same at-rule context
//!    (e.g., `input, textarea {} textarea {}`).
//! 4. **Excluded Constructs**: Skips `@keyframes` blocks and non-standard
//!    preprocessor rules (`isStandardSyntaxRule`).
use std::borrow::Cow;
use std::collections::HashMap;
use std::fmt::Write as _;

use crate::{
    context::LintContext,
    lint::semantic::{AstKind, AstNode},
    rules::CssRule,
    utils::{
        LEVEL_ONE_AND_TWO_PSEUDO_ELEMENTS, OptionMatcher, ident_name, in_set_ignore_case,
        is_standard_syntax_rule, options_matches, parse_option_matchers,
        resolve_single_nested_selector, secondary_bool, skip_comment, skip_escape, skip_quoted,
        strip_vendor_prefix,
    },
};
use oxc_css_parser::{
    Allocator, ParserBuilder, Span,
    ast::{
        CombinatorKind, ComplexSelector, ComplexSelectorChild, PseudoClassSelectorArgKind,
        SelectorList, SimpleSelector, Statement,
    },
};
use serde_json::Value;

crate::define_oxstyle_rule! {
    /// Disallow duplicate selectors within a stylesheet.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/no-duplicate-selectors>
    ///
    /// ### What it does
    ///
    /// Reports a selector that was already used in the same at-rule context.
    /// Without `disallowInList`, the rule checks for repetitions within each
    /// selector list and compares normalized, nested-expanded lists across
    /// rules, so `a, b {}` and `b, a {}` are duplicates. With
    /// `disallowInList: true`, it compares individual expanded selectors across
    /// rules instead. `ignoreSelectors` accepts exact selectors or
    /// slash-delimited regexes. Keyframe blocks are skipped.
    ///
    /// ### Why is this bad?
    ///
    /// A duplicated selector usually means two rules that should have been
    /// merged, or a copy-paste mistake. The later declarations silently
    /// override the earlier ones, which makes the cascade harder to follow.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    ///
    /// ```css
    /// a, b { color: red; }
    /// b, a { color: blue; }
    /// ```
    ///
    /// ```css
    /// .foo { color: red; }
    /// .bar { color: blue; }
    /// .foo { margin: 0; }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    ///
    /// ```css
    /// .foo { color: red; margin: 0; }
    /// .bar { color: blue; }
    /// ```
    ///
    /// ### Known differences from stylelint
    ///
    /// 1. Naive CSS-in-JS templates are not supported.
    /// 2. Less guarded rules (`a when (@mode = huge) {}`) are not compared.
    /// 3. An invalid selector is a fatal syntax error for the parser, so the
    ///    rule never sees it: after a fatal error the rules run over an empty
    ///    tree (D10).
    "no-duplicate-selectors", suspicious,
    recommended = true,
    short_description = "Disallow duplicate selectors within a stylesheet.";
    #[derive(Debug, Clone)]
    pub struct NoDuplicateSelectors {
        disallow_in_list: bool,
        ignore_selectors: Vec<OptionMatcher>,
    }
}

/// Formats the diagnostic message when a duplicate selector is found.
#[inline]
#[must_use]
pub fn rejected_message(selector: &str, first_duplicate_line: usize) -> String {
    format!("Duplicate selector \"{selector}\", first used at line {first_duplicate_line}")
}

impl CssRule for NoDuplicateSelectors {
    fn from_configuration(primary: Option<&Value>, secondary: Option<&Value>) -> Option<Self> {
        if primary?.as_bool() != Some(true) {
            return None;
        }
        let secondary = secondary.and_then(Value::as_object);
        Some(Self {
            disallow_in_list: secondary_bool(secondary, "disallowInList").unwrap_or(false),
            ignore_selectors: parse_option_matchers(secondary, "ignoreSelectors"),
        })
    }

    fn run<'a>(&self, node: &AstNode<'a>, ctx: &mut LintContext<'a>) {
        let AstKind::Stylesheet(stylesheet) = node.kind() else {
            return;
        };
        let allocator = Allocator::default();
        check_statements(
            stylesheet.statements,
            &[],
            false,
            &mut HashMap::new(),
            &allocator,
            self,
            ctx,
        );
    }
}

crate::impl_rule_runner!(NoDuplicateSelectors, run = [Stylesheet]);

/// Normalizes a raw selector fragment by stripping comments, collapsing extraneous
/// whitespace around combinators/delimiters/attribute operators, and canonicalizing
/// CSS escape sequences.
fn normalize_raw(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let len = bytes.len();
    let mut out = String::with_capacity(len);
    let mut i = 0;
    let mut in_attribute = false;
    let mut quote = 0u8;
    let mut pending_space = false;

    while i < len {
        let byte = bytes[i];

        if byte == b'\\' && i + 1 < len {
            if pending_space && !in_attribute {
                out.push(' ');
                pending_space = false;
            }
            i += 1;
            let start = i;
            let mut codepoint = 0u32;
            while i < len && i - start < 6 && bytes[i].is_ascii_hexdigit() {
                codepoint = codepoint * 16 + (bytes[i] as char).to_digit(16).unwrap_or(0);
                i += 1;
            }
            if i > start && i < len && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            let ch = if i > start {
                char::from_u32(codepoint)
                    .filter(|&ch| ch != '\0')
                    .unwrap_or('\u{fffd}')
            } else {
                let ch = raw[i..].chars().next().unwrap_or('\u{fffd}');
                i += ch.len_utf8();
                ch
            };
            if ch.is_ascii()
                && !ch.is_ascii_alphanumeric()
                && !matches!(ch, '_' | '-')
                && (quote == 0 || ch == quote as char || ch == '\\')
            {
                let _ = write!(out, "\\{:06x}", u32::from(ch));
            } else {
                out.push(ch);
            }
            continue;
        }

        if quote != 0 {
            let ch = raw[i..].chars().next().unwrap_or(' ');
            out.push(ch);
            if byte == quote {
                quote = 0;
            }
            i += ch.len_utf8();
            continue;
        }

        if byte == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
            i = skip_comment(bytes, i);
            continue;
        }

        if matches!(byte, b'\'' | b'"') {
            quote = byte;
        }

        if byte == b'[' {
            in_attribute = true;
        } else if byte == b']' {
            in_attribute = false;
        }

        if byte.is_ascii_whitespace() {
            pending_space = true;
            i += 1;
            continue;
        }

        if pending_space {
            if in_attribute {
                let is_attr_op = byte == b'='
                    || (matches!(byte, b'~' | b'^' | b'$' | b'*' | b'|')
                        && i + 1 < len
                        && bytes[i + 1] == b'=');
                if !is_attr_op && byte != b']' && !out.ends_with(['[', '=']) {
                    out.push(' ');
                }
            } else if !matches!(byte, b'>' | b'+' | b'~' | b',' | b')' | b'(' | b']')
                && !out.ends_with(['>', '+', '~', ',', '('])
                && !out.is_empty()
            {
                out.push(' ');
            }
            pending_space = false;
        }

        let ch = raw[i..].chars().next().unwrap_or(' ');
        out.push(ch);
        i += ch.len_utf8();
    }

    out.trim().to_string()
}

/// Normalizes a single selector string into a canonical form for duplicate comparison.
fn normalize_selector(raw: &str, allocator: &Allocator) -> String {
    let stripped = strip_outer_comments(raw);
    let source = stripped.as_ref();
    if let Ok(list) = ParserBuilder::new(allocator, source)
        .build()
        .parse::<SelectorList>()
        && let [selector] = list.selectors
        && source[selector.span.end as usize..].trim().is_empty()
    {
        return normalize_complex(source, selector);
    }
    normalize_raw(source)
}

/// Strips `/* ... */` comments outside strings from `raw` so `oxc_css_parser` can parse
/// selectors containing inline comments.
fn strip_outer_comments(raw: &str) -> Cow<'_, str> {
    if !raw.contains("/*") {
        return Cow::Borrowed(raw);
    }
    let bytes = raw.as_bytes();
    let len = bytes.len();
    let mut out = String::with_capacity(len);
    let mut last = 0;
    let mut i = 0;
    while i < len {
        match bytes[i] {
            b'\\' => i = skip_escape(raw, i),
            b'\'' | b'"' => i = skip_quoted(bytes, i),
            b'/' if i + 1 < len && bytes[i + 1] == b'*' => {
                out.push_str(&raw[last..i]);
                i = skip_comment(bytes, i);
                last = i;
            }
            _ => i += 1,
        }
    }
    out.push_str(&raw[last..]);
    Cow::Owned(out)
}

#[inline]
fn text(raw: &str, span: Span) -> &str {
    &raw[span.start as usize..span.end as usize]
}

/// Canonicalizes a parsed `ComplexSelector` by sorting simple selectors within each
/// compound segment (preserving pseudo-element boundaries) and normalizing arguments.
fn normalize_complex(raw: &str, selector: &ComplexSelector<'_>) -> String {
    let mut out = String::new();
    let mut group = Vec::new();

    for child in selector.children {
        match child {
            ComplexSelectorChild::Combinator(combinator) => {
                out.push_str(if combinator.kind == CombinatorKind::Descendant {
                    " "
                } else {
                    text(raw, combinator.span).trim()
                });
            }
            ComplexSelectorChild::CompoundSelector(compound) => {
                for node in compound.children {
                    let value = text(raw, node.span());

                    if matches!(node, SimpleSelector::PseudoElement(_))
                        || matches!(
                            node,
                            SimpleSelector::PseudoClass(pseudo)
                                if ident_name(&pseudo.name).is_some_and(|name| {
                                    in_set_ignore_case(LEVEL_ONE_AND_TWO_PSEUDO_ELEMENTS, name)
                                })
                        )
                    {
                        append_group(&mut out, &mut group);
                        out.push_str(&normalize_raw(value));
                        continue;
                    }

                    let normalized = match node {
                        SimpleSelector::PseudoClass(pseudo) => {
                            if let Some(arg) = &pseudo.arg
                                && let PseudoClassSelectorArgKind::SelectorList(list) = &arg.kind
                            {
                                let mut args: Vec<_> = list
                                    .selectors
                                    .iter()
                                    .map(|s| normalize_complex(raw, s))
                                    .collect();
                                args.sort_unstable();
                                args.dedup();
                                let prefix = normalize_raw(
                                    &raw[pseudo.span.start as usize..arg.l_paren.end as usize],
                                );
                                format!("{prefix}{})", args.join(","))
                            } else {
                                normalize_raw(value)
                            }
                        }
                        SimpleSelector::Attribute(attribute) => {
                            if let Some(modifier) = &attribute.modifier {
                                let start = attribute.span.start as usize;
                                let end = modifier.span.start as usize;
                                let base = normalize_raw(raw[start..end].trim_end());
                                format!("{base} {}]", text(raw, modifier.span))
                            } else {
                                normalize_raw(value)
                            }
                        }
                        _ => normalize_raw(value),
                    };
                    group.push(normalized);
                }
                append_group(&mut out, &mut group);
            }
        }
    }
    out
}

fn append_group(out: &mut String, group: &mut Vec<String>) {
    group.sort_unstable();
    for node in group.drain(..) {
        out.push_str(&node);
    }
}

/// Checks a rule's `SelectorList` for within-rule and cross-rule duplicates.
fn check_selector_list(
    list: &SelectorList<'_>,
    parents: &[String],
    has_non_standard_ancestor: bool,
    seen: &mut HashMap<String, usize>,
    allocator: &Allocator,
    rule: &NoDuplicateSelectors,
    ctx: &mut LintContext<'_>,
) -> Vec<String> {
    let selectors: Vec<_> = list
        .selectors
        .iter()
        .map(|selector| ctx.slice(selector.span).trim().to_string())
        .collect();
    if selectors.is_empty() {
        return Vec::new();
    }

    let build_expanded = |selectors: &[String]| -> Vec<String> {
        if has_non_standard_ancestor {
            Vec::new()
        } else if parents.is_empty() {
            selectors.to_vec()
        } else {
            let parent_expr = if let [single] = parents {
                single.clone()
            } else {
                format!(":is({})", parents.join(","))
            };
            selectors
                .iter()
                .map(|s| resolve_single_nested_selector(s, &parent_expr))
                .collect()
        }
    };

    if rule.disallow_in_list {
        let expanded = build_expanded(&selectors);
        for (index, selector) in expanded.iter().enumerate() {
            let selector_span = list.selectors[index].span;
            let normalized = normalize_selector(selector, allocator);
            if options_matches(&rule.ignore_selectors, &normalized) {
                continue;
            }
            let line = ctx.line_index.line_col(ctx.source, selector_span.start).0;
            if let Some(first_line) = seen.get(&normalized).copied() {
                let raw = &selectors[index];
                ctx.report(
                    NoDuplicateSelectors::NAME,
                    selector_span,
                    rejected_message(raw, first_line),
                );
            } else {
                seen.insert(normalized, line);
            }
        }
        return expanded;
    }

    let report_combined = |normalized: &mut Vec<String>,
                           seen: &mut HashMap<String, usize>,
                           ctx: &mut LintContext<'_>| {
        normalized.sort_unstable();
        normalized.dedup();
        let key = normalized.join(",");
        let (Some(first), Some(last)) = (list.selectors.first(), list.selectors.last()) else {
            return;
        };
        let mut span = Span {
            start: first.span.start,
            end: last.span.end,
        };
        while span.end > span.start
            && ctx.source.as_bytes()[span.end as usize - 1].is_ascii_whitespace()
        {
            span.end -= 1;
        }
        let line = ctx.line_index.line_col(ctx.source, span.start).0;
        if let Some(first_line) = seen.get(&key).copied() {
            ctx.report(
                NoDuplicateSelectors::NAME,
                span,
                rejected_message(ctx.slice(span).trim(), first_line),
            );
        } else {
            seen.insert(key, line);
        }
    };

    // Top-level selectors (and unexpanded nested lists) can reuse their normalized
    // forms for both the within-list and combined-list checks.
    if parents.is_empty() && !has_non_standard_ancestor {
        let normalized: Vec<String> = selectors
            .iter()
            .map(|selector| normalize_selector(selector, allocator))
            .collect();
        let mut in_list: HashMap<&str, usize> = HashMap::new();
        for (index, normalized_selector) in normalized.iter().enumerate() {
            if options_matches(&rule.ignore_selectors, normalized_selector) {
                continue;
            }
            let selector_span = list.selectors[index].span;
            if let Some(first_line) = in_list.get(normalized_selector.as_str()).copied() {
                let raw = &selectors[index];
                ctx.report(
                    NoDuplicateSelectors::NAME,
                    selector_span,
                    rejected_message(raw, first_line),
                );
            } else {
                let line = ctx.line_index.line_col(ctx.source, selector_span.start).0;
                in_list.insert(normalized_selector.as_str(), line);
            }
        }
        drop(in_list);
        if normalized
            .iter()
            .any(|norm| options_matches(&rule.ignore_selectors, norm))
        {
            return selectors;
        }
        let mut normalized = normalized;
        report_combined(&mut normalized, seen, ctx);
        return selectors;
    }

    let expanded = build_expanded(&selectors);
    let mut in_list = HashMap::new();
    for (index, selector) in selectors.iter().enumerate() {
        let selector_span = list.selectors[index].span;
        let normalized = normalize_selector(selector, allocator);
        if options_matches(&rule.ignore_selectors, &normalized) {
            continue;
        }
        if let Some(first_line) = in_list.get(&normalized).copied() {
            ctx.report(
                NoDuplicateSelectors::NAME,
                selector_span,
                rejected_message(selector, first_line),
            );
        } else {
            let line = ctx.line_index.line_col(ctx.source, selector_span.start).0;
            in_list.insert(normalized, line);
        }
    }

    if expanded.is_empty() {
        return expanded;
    }

    let mut normalized = Vec::with_capacity(expanded.len());
    for selector in &expanded {
        let norm = normalize_selector(selector, allocator);
        if options_matches(&rule.ignore_selectors, &norm) {
            return expanded;
        }
        normalized.push(norm);
    }
    report_combined(&mut normalized, seen, ctx);
    expanded
}

/// Recursively walks `statements`, maintaining per-at-rule duplicate tracking contexts.
fn check_statements(
    statements: &[Statement<'_>],
    parents: &[String],
    has_non_standard_ancestor: bool,
    seen: &mut HashMap<String, usize>,
    allocator: &Allocator,
    rule: &NoDuplicateSelectors,
    ctx: &mut LintContext<'_>,
) {
    for statement in statements {
        match statement {
            Statement::QualifiedRule(qrule) => {
                if !is_standard_syntax_rule(ctx.source, qrule) {
                    check_statements(
                        qrule.block.statements,
                        &[],
                        true,
                        seen,
                        allocator,
                        rule,
                        ctx,
                    );
                    continue;
                }
                let selectors = check_selector_list(
                    &qrule.selector,
                    parents,
                    has_non_standard_ancestor,
                    seen,
                    allocator,
                    rule,
                    ctx,
                );
                check_statements(
                    qrule.block.statements,
                    &selectors,
                    has_non_standard_ancestor,
                    seen,
                    allocator,
                    rule,
                    ctx,
                );
            }
            Statement::AtRule(at_rule) => {
                if strip_vendor_prefix(at_rule.name.name).eq_ignore_ascii_case("keyframes") {
                    continue;
                }
                if let Some(block) = &at_rule.block {
                    let mut scoped_seen = HashMap::new();
                    check_statements(
                        block.statements,
                        parents,
                        has_non_standard_ancestor,
                        &mut scoped_seen,
                        allocator,
                        rule,
                        ctx,
                    );
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{Tester, reject, reject_message, reject_messages, reject_warnings};
    use serde_json::json;

    const RULE_NAME: &str = NoDuplicateSelectors::NAME;

    #[test]
    fn stylelint_official_default_config() {
        let accept = [
            "a {} b {} c {} d, e, f {}",
            ".u-m\\00002b {}",
            ".u-m\\+ {}",
            "a {}\n@media print { a {} }",
            "@keyframes a { 0% {} } @keyframes b { 0% {} }",
            "a { a { a {} } }",
            ".foo .bar {}\n .foo {}\n.bar {}\n.bar .foo {}",
            "a {} a, b {}",
            "a b { top: 0; } a { b, c { color: pink; } }",
            "@mixin foo { &:hover {} } @mixin bar { &:hover {} }",
            "ul, ol {} ul {}",
            "[disabled].foo, [disabled] .foo {}",
            r#"[a=" "] {} [a="  "] {}"#,
            "/* stylelint-disable-next-line no-duplicate-selectors */\na, /* stylelint-disable-next-line no-duplicate-selectors */\na,\n/* stylelint-disable-next-line no-duplicate-selectors */\na\n{}",
            "a {}\n/* stylelint-disable-next-line no-duplicate-selectors */\na {} /* stylelint-disable-next-line no-duplicate-selectors */\na\n/* stylelint-disable-next-line no-duplicate-selectors */ {}\na\n{}",
        ];

        let fail = [
            reject(
                ".u-m\\00002b {} .u-m\\+ {}",
                None,
                rejected_message(".u-m\\+", 1),
                (1, 16, 1, 22),
            ),
            reject(
                ".u-m\\2b {} .u-m\\00002b {}",
                None,
                rejected_message(".u-m\\00002b", 1),
                (1, 12, 1, 23),
            ),
            reject("a, a {}", None, rejected_message("a", 1), (1, 4, 1, 5)),
            reject("a,\na {}", None, rejected_message("a", 1), (2, 1, 2, 2)),
            reject(
                "a, /* test */a {}",
                None,
                rejected_message("a", 1),
                (1, 14, 1, 15),
            ),
            reject("b,\na,\na {}", None, rejected_message("a", 2), (3, 1, 3, 2)),
            reject_warnings(
                ".a, .a, .a {}",
                None,
                vec![
                    (rejected_message(".a", 1), (1, 5, 1, 7)),
                    (rejected_message(".a", 1), (1, 9, 1, 11)),
                ],
            ),
            reject_warnings(
                ".a, .a {} .a {}",
                None,
                vec![
                    (rejected_message(".a", 1), (1, 5, 1, 7)),
                    (rejected_message(".a", 1), (1, 11, 1, 13)),
                ],
            ),
            reject(
                "a {} b {} a {}",
                None,
                rejected_message("a", 1),
                (1, 11, 1, 12),
            ),
            reject(
                "\n\n\n a {}\n b {}\n a {}",
                None,
                rejected_message("a", 4),
                (6, 2, 6, 3),
            ),
            reject(
                "a, b {} b, a {}",
                None,
                rejected_message("b, a", 1),
                (1, 9, 1, 13),
            ),
            reject(
                ":is(a, c), :is(b, c) {} :is(b, c), :is(c, a) {}",
                None,
                rejected_message(":is(b, c), :is(c, a)", 1),
                (1, 25, 1, 45),
            ),
            reject(
                "a b {}\na b {}",
                None,
                rejected_message("a b", 1),
                (2, 1, 2, 4),
            ),
            reject(
                ".foo   a, b\t> .bar,\n#baz {}\n  #baz,\n\n  .foo     a,b>.bar {}",
                None,
                rejected_message("#baz,\n\n  .foo     a,b>.bar", 1),
                (3, 3, 5, 20),
            ),
            reject_warnings(
                ":is(a,b), :is( a,b), :is( a ,b), :is( a , b), :is( a , b ) {}",
                None,
                vec![
                    (rejected_message(":is( a,b)", 1), (1, 11, 1, 20)),
                    (rejected_message(":is( a ,b)", 1), (1, 22, 1, 32)),
                    (rejected_message(":is( a , b)", 1), (1, 34, 1, 45)),
                    (rejected_message(":is( a , b )", 1), (1, 47, 1, 59)),
                ],
            ),
            reject_warnings(
                r#"[a="b"i], [ a="b"i], [ a ="b"i], [ a = "b"i], [ a = "b" i], [ a = "b" i ] {}"#,
                None,
                vec![
                    (rejected_message(r#"[ a="b"i]"#, 1), (1, 11, 1, 20)),
                    (rejected_message(r#"[ a ="b"i]"#, 1), (1, 22, 1, 32)),
                    (rejected_message(r#"[ a = "b"i]"#, 1), (1, 34, 1, 45)),
                    (rejected_message(r#"[ a = "b" i]"#, 1), (1, 47, 1, 59)),
                    (rejected_message(r#"[ a = "b" i ]"#, 1), (1, 61, 1, 74)),
                ],
            ),
            reject(
                "a {}\n@media print { a, a {} }",
                None,
                rejected_message("a", 2),
                (2, 19, 2, 20),
            ),
            reject(
                "a {}\n@media print { a {} a {} }",
                None,
                rejected_message("a", 2),
                (2, 21, 2, 22),
            ),
            reject(
                "a b {} a { b {} }",
                None,
                rejected_message("b", 1),
                (1, 12, 1, 13),
            ),
            reject("a { & {} }", None, rejected_message("&", 1), (1, 5, 1, 6)),
            reject(
                ":is(a, b) c {} a, b { & c {} }",
                None,
                rejected_message("& c", 1),
                (1, 23, 1, 26),
            ),
            reject_warnings(
                "/* a comment */\na, /* a comment */\na,\n/* a comment */\na\n{}",
                None,
                vec![
                    (rejected_message("a", 2), (3, 1, 3, 2)),
                    (rejected_message("a", 2), (5, 1, 5, 2)),
                ],
            ),
            reject_warnings(
                "a {}\n/* a comment */\na {} /* a comment */\na\n/* a comment */ {}\na\n{}",
                None,
                vec![
                    (rejected_message("a", 1), (3, 1, 3, 2)),
                    (rejected_message("a", 1), (4, 1, 4, 2)),
                    (rejected_message("a", 1), (6, 1, 6, 2)),
                ],
            ),
            reject(
                ".foo.bar {} .bar.foo {}",
                None,
                rejected_message(".bar.foo", 1),
                (1, 13, 1, 21),
            ),
            reject(
                ".foo#bar {} #bar.foo {}",
                None,
                rejected_message("#bar.foo", 1),
                (1, 13, 1, 21),
            ),
            reject(
                ".foo[bar] {} [bar].foo {}",
                None,
                rejected_message("[bar].foo", 1),
                (1, 14, 1, 23),
            ),
            reject(
                ".foo > .baz.bar {} .foo > .bar.baz {}",
                None,
                rejected_message(".foo > .bar.baz", 1),
                (1, 20, 1, 35),
            ),
            reject(
                "a:hover:focus {} a:focus:hover {}",
                None,
                rejected_message("a:focus:hover", 1),
                (1, 18, 1, 31),
            ),
        ];

        Tester::new(RULE_NAME, json!(true), accept, &fail).test();

        Tester::new(
            RULE_NAME,
            json!(true),
            [
                "a { background: { color: red } }",
                ".#{foo} { &:last-child { &, & > .#{foo}-bar {} } }",
                "a { b, .#{var} {} b {} }",
            ],
            [],
        )
        .with_custom_syntax("postcss-scss")
        .test();

        Tester::new(
            RULE_NAME,
            json!(true),
            [
                ".@{foo} { .@{foo}-bar {} }",
                ".@{foo} { &:last-child { &, & > .@{foo}-bar {} } }",
                "a { b, .@{var} {} b {} }",
                ".foo() { .bar > & { color: #000; } &.readonly { color: #fff; } }",
            ],
            [],
        )
        .with_custom_syntax("postcss-less")
        .test();
    }

    #[test]
    fn stylelint_official_disallow_in_list() {
        let accept = [
            "input, button {}; textarea {}",
            "*::a {}; a {}",
            "*::a, b {}; a {}",
            "a b, c {}; a {}",
            "a, b {}\n/* stylelint-disable-next-line no-duplicate-selectors */\na, /* stylelint-disable-next-line no-duplicate-selectors */\na,\n/* stylelint-disable-next-line no-duplicate-selectors */\na\n{}",
        ];

        let fail = [
            reject(
                "input, textarea {}; textarea {}",
                None,
                rejected_message("textarea", 1),
                (1, 21, 1, 29),
            ),
            reject(
                "textarea {}; input, textarea {}",
                None,
                rejected_message("textarea", 1),
                (1, 21, 1, 29),
            ),
            reject(
                "input, div {};\n textarea, section {};\n textarea {}",
                None,
                rejected_message("textarea", 2),
                (3, 2, 3, 10),
            ),
            reject_warnings(
                "a, b {}\n/* a comment */\na, /* a comment */\na,\n/* a comment */\na\n{}",
                None,
                vec![
                    (rejected_message("a", 1), (3, 1, 3, 2)),
                    (rejected_message("a", 1), (4, 1, 4, 2)),
                    (rejected_message("a", 1), (6, 1, 6, 2)),
                ],
            ),
        ];

        Tester::new(
            RULE_NAME,
            json!([true, { "disallowInList": true }]),
            accept,
            &fail,
        )
        .test();
    }

    #[test]
    fn stylelint_official_ignore_selectors() {
        let accept = [
            "a, a {}",
            "a {} a {}",
            "a {} a /* foo */ {}",
            "a, b {} b, a {}",
            ".foo {} .foo {}",
        ];

        let fail = [
            reject("b, b {}", None, rejected_message("b", 1), (1, 4, 1, 5)),
            reject(
                "a {} a {} b {} b {}",
                None,
                rejected_message("b", 1),
                (1, 16, 1, 17),
            ),
        ];

        Tester::new(
            RULE_NAME,
            json!([true, { "ignoreSelectors": ["a", "/foo/"] }]),
            accept,
            &fail,
        )
        .test();

        Tester::new(
            RULE_NAME,
            json!([true, { "disallowInList": true, "ignoreSelectors": ["a"] }]),
            ["a, b {} a {}"],
            &[],
        )
        .test();
    }

    #[test]
    fn reports_first_duplicate_line() {
        let fail = [reject_message(
            "a {}\n\na {}",
            None,
            "Duplicate selector \"a\", first used at line 1",
        )];
        Tester::new(RULE_NAME, json!(true), [], &fail).test();

        let fail = [reject_message(
            "b {}\n  b {}",
            None,
            "Duplicate selector \"b\", first used at line 1",
        )];
        Tester::new(RULE_NAME, json!(true), [], &fail).test();
    }

    #[test]
    fn normalizes_lists_escapes_and_attribute_values() {
        let fail = [reject_message(
            ".foo {} .\\66 oo {}",
            None,
            "Duplicate selector \".\\66 oo\", first used at line 1",
        )];
        Tester::new(RULE_NAME, json!(true), [], &fail).test();

        Tester::new(
            RULE_NAME,
            json!(true),
            ["[data-x=\"a  b\"] {} [data-x=\"a b\"] {}"],
            &[],
        )
        .test();
    }

    #[test]
    fn canonicalizes_selector_lists_without_changing_compound_boundaries() {
        let pass = [
            ".foo .bar {} .bar .foo {}",
            "a:hover::before {} a::before:hover {}",
            r".a\.b {} .a.b {}",
            "[a=bi] {} [a=b i] {}",
        ];

        let fail = [
            reject_message(
                ".foo > #bar.baz {} .foo > .baz#bar {}",
                None,
                "Duplicate selector \".foo > .baz#bar\", first used at line 1",
            ),
            reject_message(
                ":is(a, b) c {} b, a { & c {} }",
                None,
                "Duplicate selector \"& c\", first used at line 1",
            ),
            reject_message(
                r#"[a="b"i], [ a = "b" i ] {}"#,
                None,
                r#"Duplicate selector "[ a = "b" i ]", first used at line 1"#,
            ),
            reject_messages(
                ".a, .a {}\n.a {}",
                None,
                vec!["Duplicate selector \".a\", first used at line 1".into(); 2],
            ),
        ];

        Tester::new(RULE_NAME, json!(true), pass, fail).test();
    }

    #[test]
    fn nested_selectors_and_options() {
        let fail = [
            reject_message(
                "a { & .b {} } a .b {}",
                None,
                "Duplicate selector \"a .b\", first used at line 1",
            ),
            reject_message(
                "div { [data-x=\"&\"] {} } div [data-x=\"&\"] {}",
                None,
                "Duplicate selector \"div [data-x=\"&\"]\", first used at line 1",
            ),
        ];
        Tester::new(RULE_NAME, json!(true), [], &fail).test();

        Tester::new(
            RULE_NAME,
            json!([true, {"ignoreSelectors": ["a", "/^\\.skip/"]}]),
            ["a {} a {} .skip {} .skip {}"],
            &[],
        )
        .test();
    }
}
