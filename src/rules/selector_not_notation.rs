use crate::{
    context::LintContext,
    fix::Fix,
    rules::Rule,
    utils::{is_standard_syntax_rule, is_standard_syntax_selector, split_top_level},
};
use oxc_css_parser::{
    Span,
    ast::{QualifiedRule, UnknownQualifiedRule},
};
use serde_json::Value;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SelectorNotMode {
    Simple,
    Complex,
}

impl SelectorNotMode {
    pub fn from_primary(primary: &Value) -> Option<Self> {
        match primary.as_str() {
            Some("simple") => Some(Self::Simple),
            Some("complex") => Some(Self::Complex),
            _ => None,
        }
    }
}

crate::define_stx_lint! {
    /// Requires `"simple"` or `"complex"` selector list notation inside `:not()`.
    ///
    /// `"simple"` requires a single simple selector per `:not()`, splitting lists into
    /// chained `:not(...)` calls. `"complex"` merges consecutive `:not()` calls on the same
    /// subject into one `:not(a, b)`. Auto-fix rewrites in both directions when safe.
    ///
    /// Example: `"simple"` fixes `:not(a, div)` to `:not(a):not(div)`.
    "selector-not-notation", style, fix = fix;
    pub struct SelectorNotNotation {
        pub mode: SelectorNotMode,
    }
}

impl SelectorNotNotation {
    pub fn new(mode: SelectorNotMode) -> Self {
        Self { mode }
    }
}

impl Rule for SelectorNotNotation {
    fn name(&self) -> &'static str {
        Self::NAME
    }
    fn check_stylesheet<'a>(
        &self,
        ast: &'a oxc_css_parser::ast::Stylesheet<'a>,
        ctx: &mut LintContext<'a>,
    ) {
        if !ast.statements.is_empty() {
            return;
        }
        if let Some(brace) = ctx.source.find('{') {
            let prelude_span = Span {
                start: 0,
                end: brace as u32,
            };
            if is_standard_syntax_selector(ctx.slice(prelude_span)) {
                self.check_selector_span(prelude_span, ctx);
            }
        }
    }
    fn check_qualified_rule<'a>(&self, rule: &'a QualifiedRule<'a>, ctx: &mut LintContext<'a>) {
        if !is_standard_syntax_rule(ctx.source, rule) {
            return;
        }
        self.check_selector_span(rule.selector.span, ctx);
    }
    fn check_unknown_qualified_rule<'a>(
        &self,
        rule: &'a UnknownQualifiedRule<'a>,
        ctx: &mut LintContext<'a>,
    ) {
        let prelude_raw = ctx.slice(rule.prelude.span);
        if !is_standard_syntax_selector(prelude_raw) {
            return;
        }
        self.check_selector_span(rule.prelude.span, ctx);
    }
}

#[derive(Debug, Clone)]
enum SelNodeKind<'a> {
    Pseudo {
        is_double_colon: bool,
        name: &'a str,
        args_span: Option<Span>,
    },
    Combinator,
    Other,
}

#[derive(Debug, Clone)]
struct SelNode<'a> {
    span: Span,
    kind: SelNodeKind<'a>,
}

impl<'a> SelNode<'a> {
    fn is_not(&self) -> bool {
        matches!(
            self.kind,
            SelNodeKind::Pseudo {
                is_double_colon: false,
                name,
                args_span: Some(_),
            } if name.eq_ignore_ascii_case("not")
        )
    }

    fn is_pseudo_element(&self) -> bool {
        match self.kind {
            SelNodeKind::Pseudo {
                is_double_colon: true,
                ..
            } => true,
            SelNodeKind::Pseudo {
                is_double_colon: false,
                name,
                ..
            } => {
                name.eq_ignore_ascii_case("before")
                    || name.eq_ignore_ascii_case("after")
                    || name.eq_ignore_ascii_case("first-line")
                    || name.eq_ignore_ascii_case("first-letter")
            }
            _ => false,
        }
    }

    fn args_span(&self) -> Option<Span> {
        match self.kind {
            SelNodeKind::Pseudo { args_span, .. } => args_span,
            _ => None,
        }
    }
}

fn split_selector_list(source: &str, range: Span) -> Vec<(Span, &str)> {
    let raw = &source[range.start as usize..range.end as usize];
    split_top_level(raw, b',')
        .into_iter()
        .map(|(rel_s, rel_e, slice)| {
            (
                Span {
                    start: range.start + rel_s as u32,
                    end: range.start + rel_e as u32,
                },
                slice,
            )
        })
        .collect()
}

fn parse_selector_nodes<'a>(source: &'a str, range: Span) -> Vec<SelNode<'a>> {
    let bytes = source.as_bytes();
    let mut start = range.start as usize;
    let mut end = range.end as usize;

    while start < end && bytes[start].is_ascii_whitespace() {
        start += 1;
    }
    while end > start && bytes[end - 1].is_ascii_whitespace() {
        end -= 1;
    }

    let mut nodes = Vec::new();
    let mut i = start;

    while i < end {
        let b = bytes[i];

        // Skip comments
        if b == b'/' && i + 1 < end && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < end && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(end);
            continue;
        }

        // Combinators: whitespace or >, +, ~
        if b.is_ascii_whitespace() || matches!(b, b'>' | b'+' | b'~') {
            let comb_start = i;
            while i < end
                && (bytes[i].is_ascii_whitespace() || matches!(bytes[i], b'>' | b'+' | b'~'))
            {
                i += 1;
            }
            nodes.push(SelNode {
                span: Span {
                    start: comb_start as u32,
                    end: i as u32,
                },
                kind: SelNodeKind::Combinator,
            });
            continue;
        }

        // Pseudo-class or pseudo-element
        if b == b':' {
            let pseudo_start = i;
            i += 1;
            let is_double_colon = if i < end && bytes[i] == b':' {
                i += 1;
                true
            } else {
                false
            };
            let name_start = i;
            while i < end && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'-' | b'_')) {
                i += 1;
            }
            let name = &source[name_start..i];
            let args_span = if i < end && bytes[i] == b'(' {
                let args_start = i + 1;
                i += 1;
                let mut depth = 1usize;
                while i < end && depth > 0 {
                    match bytes[i] {
                        b'\\' => {
                            i = (i + 2).min(end);
                            continue;
                        }
                        b'"' | b'\'' => {
                            let q = bytes[i];
                            i += 1;
                            while i < end && bytes[i] != q {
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
                let args_end = if depth == 0 { i - 1 } else { i };
                Some(Span {
                    start: args_start as u32,
                    end: args_end as u32,
                })
            } else {
                None
            };
            nodes.push(SelNode {
                span: Span {
                    start: pseudo_start as u32,
                    end: i as u32,
                },
                kind: SelNodeKind::Pseudo {
                    is_double_colon,
                    name,
                    args_span,
                },
            });
            continue;
        }

        // Attribute selector [...]
        if b == b'[' {
            let attr_start = i;
            i += 1;
            while i < end && bytes[i] != b']' {
                if bytes[i] == b'\\' {
                    i = (i + 2).min(end);
                    continue;
                }
                if matches!(bytes[i], b'"' | b'\'') {
                    let q = bytes[i];
                    i += 1;
                    while i < end && bytes[i] != q {
                        if bytes[i] == b'\\' {
                            i += 1;
                        }
                        i += 1;
                    }
                }
                i += 1;
            }
            if i < end {
                i += 1;
            }
            nodes.push(SelNode {
                span: Span {
                    start: attr_start as u32,
                    end: i as u32,
                },
                kind: SelNodeKind::Other,
            });
            continue;
        }

        // Universal selector *
        if b == b'*' {
            nodes.push(SelNode {
                span: Span {
                    start: i as u32,
                    end: (i + 1) as u32,
                },
                kind: SelNodeKind::Other,
            });
            i += 1;
            continue;
        }

        // Class, ID, or Type selector
        let other_start = i;
        if matches!(b, b'.' | b'#') {
            i += 1;
        }
        while i < end
            && !bytes[i].is_ascii_whitespace()
            && !matches!(
                bytes[i],
                b':' | b'.' | b'#' | b'[' | b',' | b'>' | b'+' | b'~' | b'(' | b')' | b'*'
            )
        {
            if bytes[i] == b'\\' {
                i = (i + 2).min(end);
            } else {
                i += 1;
            }
        }
        if i == other_start {
            i += 1;
        }
        nodes.push(SelNode {
            span: Span {
                start: other_start as u32,
                end: i as u32,
            },
            kind: SelNodeKind::Other,
        });
    }

    nodes
}

fn is_valid_simple_selector(nodes: &[SelNode<'_>], source: &str) -> bool {
    if nodes.len() != 1 {
        return false;
    }
    let first = &nodes[0];
    if first.is_pseudo_element() {
        return false;
    }
    if first.is_not() {
        let Some(args) = first.args_span() else {
            return false;
        };
        let list = split_selector_list(source, args);
        if list.len() != 1 {
            return false;
        }
        let inner_nodes = parse_selector_nodes(source, list[0].0);
        return is_valid_simple_selector(&inner_nodes, source);
    }
    true
}

impl SelectorNotNotation {
    fn check_selector_span<'a>(&self, span: Span, ctx: &mut LintContext<'a>) {
        let mut fixed_in_rule = false;
        match self.mode {
            SelectorNotMode::Simple => {
                self.check_simple_in_range(span, ctx, &mut fixed_in_rule);
            }
            SelectorNotMode::Complex => {
                self.check_complex_in_range(span, ctx, &mut fixed_in_rule);
            }
        }
    }
    fn check_simple_in_range<'a>(
        &self,
        range: Span,
        ctx: &mut LintContext<'a>,
        fixed_in_rule: &mut bool,
    ) {
        for (sel_span, _) in split_selector_list(ctx.source, range) {
            let nodes = parse_selector_nodes(ctx.source, sel_span);
            for node in &nodes {
                if node.is_not()
                    && let Some(args) = node.args_span()
                {
                    let list: Vec<(&str, Vec<SelNode<'_>>)> = split_selector_list(ctx.source, args)
                        .into_iter()
                        .map(|(part_span, part_raw)| {
                            (part_raw.trim(), parse_selector_nodes(ctx.source, part_span))
                        })
                        .collect();
                    let is_empty_not = list.len() == 1 && list[0].1.is_empty();
                    let is_valid = is_empty_not
                        || (list.len() == 1 && is_valid_simple_selector(&list[0].1, ctx.source));
                    if !is_valid {
                        let (line, _) = ctx.line_index.line_col(ctx.source, node.span.start);
                        if !ctx.disables.is_suppressed(self.name(), line) {
                            let can_fix = list.len() > 1
                                && list.iter().all(|(_, n)| {
                                    n.is_empty() || is_valid_simple_selector(n, ctx.source)
                                });
                            let fix = if can_fix && !*fixed_in_rule {
                                *fixed_in_rule = true;
                                let non_empty: Vec<&str> = list
                                    .iter()
                                    .filter_map(|(trimmed, n)| (!n.is_empty()).then_some(*trimmed))
                                    .collect();
                                let replacement = if non_empty.is_empty() {
                                    ":not()".to_string()
                                } else {
                                    non_empty
                                        .iter()
                                        .map(|s| format!(":not({s})"))
                                        .collect::<String>()
                                };
                                Some(make_minimal_fix(
                                    ctx.slice(node.span),
                                    node.span,
                                    &replacement,
                                ))
                            } else {
                                None
                            };
                            ctx.report_with_fix(
                                self.name(),
                                node.span,
                                "Expected simple :not() pseudo-class notation".to_string(),
                                fix,
                            );
                        }
                    }
                }
                if let Some(args) = node.args_span() {
                    self.check_simple_in_range(args, ctx, fixed_in_rule);
                }
            }
        }
    }
    fn check_complex_in_range<'a>(
        &self,
        range: Span,
        ctx: &mut LintContext<'a>,
        fixed_in_rule: &mut bool,
    ) {
        for (sel_span, _) in split_selector_list(ctx.source, range) {
            let nodes = parse_selector_nodes(ctx.source, sel_span);
            for (i, node) in nodes.iter().enumerate() {
                if node.is_not() && i > 0 && nodes[i - 1].is_not() {
                    let (line, _) = ctx.line_index.line_col(ctx.source, node.span.start);
                    if !ctx.disables.is_suppressed(self.name(), line) {
                        let fix = if !*fixed_in_rule {
                            *fixed_in_rule = true;
                            let mut chain_start = i - 1;
                            while chain_start > 0 && nodes[chain_start - 1].is_not() {
                                chain_start -= 1;
                            }
                            let mut chain_end = i;
                            while chain_end + 1 < nodes.len() && nodes[chain_end + 1].is_not() {
                                chain_end += 1;
                            }
                            let mut merged_selectors: Vec<String> = Vec::new();
                            for chain_node in &nodes[chain_start..=chain_end] {
                                if let Some(args) = chain_node.args_span() {
                                    for (part_span, part_raw) in
                                        split_selector_list(ctx.source, args)
                                    {
                                        let sub_nodes = parse_selector_nodes(ctx.source, part_span);
                                        if !sub_nodes.is_empty() {
                                            merged_selectors.push(part_raw.trim().to_string());
                                        }
                                    }
                                }
                            }
                            let full_span = Span {
                                start: nodes[chain_start].span.start,
                                end: nodes[chain_end].span.end,
                            };
                            let replacement = format!(":not({})", merged_selectors.join(", "));
                            Some(make_minimal_fix(
                                ctx.slice(full_span),
                                full_span,
                                &replacement,
                            ))
                        } else {
                            None
                        };
                        ctx.report_with_fix(
                            self.name(),
                            node.span,
                            "Expected complex :not() pseudo-class notation".to_string(),
                            fix,
                        );
                    }
                }
                if let Some(args) = node.args_span() {
                    self.check_complex_in_range(args, ctx, fixed_in_rule);
                }
            }
        }
    }
}

fn make_minimal_fix(old: &str, span: Span, new: &str) -> Fix {
    let old_bytes = old.as_bytes();
    let new_bytes = new.as_bytes();
    let mut prefix = 0;
    while prefix < old_bytes.len()
        && prefix < new_bytes.len()
        && old_bytes[prefix] == new_bytes[prefix]
    {
        prefix += 1;
    }
    let mut suffix = 0;
    while suffix < (old_bytes.len() - prefix)
        && suffix < (new_bytes.len() - prefix)
        && old_bytes[old_bytes.len() - 1 - suffix] == new_bytes[new_bytes.len() - 1 - suffix]
    {
        suffix += 1;
    }
    let edit_span = Span {
        start: span.start + prefix as u32,
        end: span.end - suffix as u32,
    };
    let replacement = new[prefix..new.len() - suffix].to_string();
    Fix::single(edit_span, replacement)
}

#[cfg(test)]
mod tests {
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    fn expected(mode: &str) -> String {
        format!("Expected {mode} :not() pseudo-class notation")
    }

    #[test]
    fn simple() {
        let pass = [
            ":not() {}",
            ":not( a ) {}",
            ":not(a) {}",
            ":not(*) {}",
            ":not(:link) {}",
            ":not(.foo) {}",
            ":not([title]) {}",
            ":not(#foo) {}",
            ":not(:not(a)) :not(b) {}",
        ];

        let msg = expected("simple");
        let fail = [
            reject(":not(:not()) {}", None, &msg, (1, 1, 1, 13)),
            reject(":not(::before) {}", None, &msg, (1, 1, 1, 15)),
            reject(":not(:first-line) {}", None, &msg, (1, 1, 1, 18)),
            reject(
                ":not(a, div) {}",
                Some(":not(a):not(div) {}"),
                &msg,
                (1, 1, 1, 13),
            )
            .with_edit_info(0, (6, 8, "):not(")),
            reject(
                "p, :not(a, div) {}",
                Some("p, :not(a):not(div) {}"),
                &msg,
                (1, 4, 1, 16),
            )
            .with_edit_info(0, (9, 11, "):not(")),
            reject(
                "p, img:not(a\n, div) {}",
                Some("p, img:not(a):not(div) {}"),
                &msg,
                (1, 7, 2, 7),
            )
            .with_edit_info(0, (12, 15, "):not(")),
            reject(
                ":not(.bar, .baz, .foo) {}",
                Some(":not(.bar):not(.baz):not(.foo) {}"),
                &msg,
                (1, 1, 1, 23),
            )
            .with_edit_info(0, (9, 17, "):not(.baz):not(")),
            reject(
                ":not(.bar, .baz, .foo) .qux {}",
                Some(":not(.bar):not(.baz):not(.foo) .qux {}"),
                &msg,
                (1, 1, 1, 23),
            )
            .with_edit_info(0, (9, 17, "):not(.baz):not(")),
            reject(
                ":not(.bar, .baz) .qux :not(.foo) {}",
                Some(":not(.bar):not(.baz) .qux :not(.foo) {}"),
                &msg,
                (1, 1, 1, 17),
            )
            .with_edit_info(0, (9, 11, "):not(")),
            reject(
                ":not(.foo) .qux :not(.bar, .baz) {}",
                Some(":not(.foo) .qux :not(.bar):not(.baz) {}"),
                &msg,
                (1, 17, 1, 33),
            )
            .with_edit_info(0, (25, 27, "):not(")),
            reject(":not(a ,) {}", Some(":not(a) {}"), &msg, (1, 1, 1, 10))
                .with_edit_info(0, (6, 8, "")),
            reject(":not(, a) {}", Some(":not(a) {}"), &msg, (1, 1, 1, 10))
                .with_edit_info(0, (5, 7, "")),
            reject(":not(,) {}", Some(":not() {}"), &msg, (1, 1, 1, 8))
                .with_edit_info(0, (5, 6, "")),
            reject(":not(a.b) {}", None, &msg, (1, 1, 1, 10)),
            reject(":not(a.b, c) {}", None, &msg, (1, 1, 1, 13)),
            reject_warnings(
                ":not(:not(a, b)) {}",
                Some(":not(:not(a):not(b)) {}"),
                vec![(msg.clone(), (1, 1, 1, 17)), (msg.clone(), (1, 6, 1, 16))],
            )
            .with_edit_info(1, (11, 13, "):not(")),
        ];

        Tester::new("selector-not-notation", json!("simple"), pass, fail)
            .with_fix(true)
            .with_compute_edit_info(true)
            .test();
    }

    #[test]
    fn complex() {
        let pass = [
            ":not() {}",
            ":not( a, div ) {}",
            ":not(a, div) {}",
            ":not(a.b, div) {}",
            ":not(:not()) {}",
            ":not() :not(a) {}",
            ":not(a), :not(b) {}",
            "a:not(:hover):focus:not(:enabled) {}",
        ];
        let msg = expected("complex");
        let fail = [
            reject(
                ":not( .foo ,:hover ):not(a,div) {}",
                Some(":not(.foo, :hover, a, div) {}"),
                &msg,
                (1, 21, 1, 32),
            )
            .with_edit_info(0, (5, 27, ".foo, :hover, a, ")),
            reject(":not():not(a) {}", Some(":not(a) {}"), &msg, (1, 7, 1, 14))
                .with_edit_info(0, (5, 11, "")),
            reject(":not(a):not() {}", Some(":not(a) {}"), &msg, (1, 8, 1, 14))
                .with_edit_info(0, (7, 13, "")),
            reject(":not():not() {}", Some(":not() {}"), &msg, (1, 7, 1, 13))
                .with_edit_info(0, (6, 12, "")),
            reject_warnings(
                ":not(.foo):not(.bar):not(.baz) {}",
                Some(":not(.foo, .bar, .baz) {}"),
                vec![(msg.clone(), (1, 11, 1, 21)), (msg.clone(), (1, 21, 1, 31))],
            )
            .with_edit_info(0, (9, 25, ", .bar, ")),
            reject_warnings(
                ":not(:not(a):not(b)):not(c):not(d) {}",
                Some(":not(:not(a, b), c, d) {}"),
                vec![
                    (msg.clone(), (1, 13, 1, 20)),
                    (msg.clone(), (1, 21, 1, 28)),
                    (msg.clone(), (1, 28, 1, 35)),
                ],
            )
            .with_edit_info(0, (11, 17, ", ")),
        ];
        Tester::new("selector-not-notation", json!("complex"), pass, fail)
            .with_fix(true)
            .with_compute_edit_info(true)
            .test();
    }
}
