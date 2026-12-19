use crate::context::LintContext;
use crate::diagnostic::Fix;
use crate::lint::semantic::{AstKind, AstNode};
use crate::lint::standard::standard_selector_rule;
use crate::rules::CssRule;
use crate::utils::is_js_whitespace;
use oxc_css_parser::{
    Span,
    ast::{
        ComplexSelector, ComplexSelectorChild, InterpolableIdent, PseudoClassSelector,
        PseudoClassSelectorArgKind, SimpleSelector,
    },
};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectorNotMode {
    Simple,
    Complex,
}

impl SelectorNotMode {
    fn as_str(self) -> &'static str {
        match self {
            Self::Simple => "simple",
            Self::Complex => "complex",
        }
    }
}

crate::define_oxstyle_rule! {
    /// Specify simple or complex notation for `:not()` pseudo-class selectors.
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/selector-not-notation>
    ///
    /// ### What it does
    ///
    /// With `"simple"`, every `:not()` must contain a single simple selector, so
    /// `:not(a, div)` is reported and fixed to `:not(a):not(div)`. With `"complex"`,
    /// consecutive `:not()` calls in one compound selector are reported and merged,
    /// so `:not(a):not(div)` becomes `:not(a, div)`.
    ///
    /// ### Why is this bad?
    ///
    /// Selector lists inside `:not()` are not supported by older browsers, while
    /// chained `:not()` calls are verbose. The option picks one notation project-wide.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for `"simple"`:
    ///
    /// ```css
    /// :not(a, div) {}
    /// :not(a.foo) {}
    /// ```
    ///
    /// Examples of **correct** code for `"simple"`:
    ///
    /// ```css
    /// :not(a):not(div) {}
    /// :not(.foo) {}
    /// ```
    ///
    /// Examples of **incorrect** code for `"complex"`:
    ///
    /// ```css
    /// :not(a):not(div) {}
    /// ```
    ///
    /// Examples of **correct** code for `"complex"`:
    ///
    /// ```css
    /// :not(a, div) {}
    /// ```
    ///
    /// ### Known differences from stylelint
    ///
    /// The naive css-in-js form (`css\`...\``) is not supported, and `:not()` calls
    /// inside arguments the parser keeps as raw tokens (for example
    /// `:custom-fn(:not(a, b))`) are not visited.
    "selector-not-notation", style, fix = fix,
    short_description = "Specify simple or complex notation for :not() selectors.";
    #[derive(Debug, Clone)]
    pub struct SelectorNotNotation {
        mode: SelectorNotMode,
    }
}

pub fn expected_message(mode: &str) -> String {
    format!("Expected {mode} :not() pseudo-class notation")
}

/// What a check found: `None` means nothing to report, `Some(None)` a report
/// without a fix, `Some(Some((span, text)))` a report with a replacement for `span`.
type Verdict = Option<Option<(Span, String)>>;

#[derive(Clone, Copy)]
struct RawNotCall {
    start: usize,
    open_paren: usize,
    close_paren: usize,
    depth: usize,
}

/// Finds every `:not(...)` pseudo-class in raw selector text, including nested
/// ones, recording its byte range and parenthesis nesting depth.
fn raw_not_calls(source: &str) -> Vec<RawNotCall> {
    let bytes = source.as_bytes();
    let len = bytes.len();
    let mut out = Vec::new();
    let mut i = 0usize;
    let mut depth = 0usize;
    let mut quote: Option<u8> = None;
    while i < len {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == b'\\' {
                i += 2;
                continue;
            }
            if b == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        if matches!(b, b'"' | b'\'') {
            quote = Some(b);
            i += 1;
            continue;
        }
        if b == b'(' {
            depth += 1;
            i += 1;
            continue;
        }
        if b == b')' {
            depth = depth.saturating_sub(1);
            i += 1;
            continue;
        }
        if b == b':' {
            let name_start = i + 1;
            if bytes
                .get(name_start..name_start + 3)
                .is_some_and(|word| word.eq_ignore_ascii_case(b"not"))
                && bytes.get(name_start + 3) == Some(&b'(')
            {
                let open_paren = name_start + 3;
                let mut j = open_paren + 1;
                let mut d = 1usize;
                let mut inner_quote: Option<u8> = None;
                while j < len && d > 0 {
                    let c = bytes[j];
                    if let Some(q) = inner_quote {
                        if c == b'\\' {
                            j += 2;
                            continue;
                        }
                        if c == q {
                            inner_quote = None;
                        }
                        j += 1;
                        continue;
                    }
                    if matches!(c, b'"' | b'\'') {
                        inner_quote = Some(c);
                        j += 1;
                        continue;
                    }
                    match c {
                        b'(' => d += 1,
                        b')' => d -= 1,
                        _ => {}
                    }
                    j += 1;
                }
                if d == 0 {
                    let close_paren = j - 1;
                    out.push(RawNotCall {
                        start: i,
                        open_paren,
                        close_paren,
                        depth,
                    });
                    // Continue inside the arguments so nested calls are found too.
                    i = open_paren + 1;
                    depth += 1;
                    continue;
                }
            }
            i += 1;
            continue;
        }
        i += 1;
    }
    out
}

fn split_top_level_commas(text: &str) -> Vec<&str> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut start = 0usize;
    let mut quote: Option<u8> = None;
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == b'\\' {
                i += 2;
                continue;
            }
            if b == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        match b {
            b'"' | b'\'' => quote = Some(b),
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth = depth.saturating_sub(1),
            b',' if depth == 0 => {
                out.push(&text[start..i]);
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    out.push(&text[start..]);
    out
}

fn has_empty_not_slot(source: &str) -> bool {
    raw_not_calls(source).into_iter().any(|call| {
        let content = &source[call.open_paren + 1..call.close_paren];
        split_top_level_commas(content)
            .into_iter()
            .any(|part| part.trim().is_empty())
    })
}

fn is_ident_text(text: &str) -> bool {
    !text.is_empty()
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

fn raw_simple_selector(text: &str) -> bool {
    let text = text.trim();
    if text.is_empty() {
        return true;
    }
    let bytes = text.as_bytes();
    if bytes
        .iter()
        .any(|b| b.is_ascii_whitespace() || matches!(b, b'>' | b'+' | b'~' | b','))
    {
        return false;
    }
    if let Some(rest) = text.strip_prefix('[') {
        return rest.ends_with(']') && !rest[..rest.len() - 1].contains(']');
    }
    if let Some(rest) = text.strip_prefix('.') {
        return is_ident_text(rest);
    }
    if let Some(rest) = text.strip_prefix('#') {
        return is_ident_text(rest);
    }
    if let Some(rest) = text.strip_prefix(':') {
        if rest.starts_with(':') {
            return false;
        }
        let name_end = rest
            .bytes()
            .position(|b| !(b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')))
            .unwrap_or(rest.len());
        let name = &rest[..name_end];
        if name.eq_ignore_ascii_case("not") {
            return false;
        }
        let tail = &rest[name_end..];
        return !name.is_empty()
            && (tail.is_empty() || (tail.starts_with('(') && tail.ends_with(')')));
    }
    is_ident_text(text) || text == "*"
}

fn check_raw_selector(mode: SelectorNotMode, source: &str, base: u32, ctx: &mut LintContext<'_>) {
    let calls = raw_not_calls(source);
    if calls.is_empty() {
        return;
    }
    let message = expected_message(mode.as_str());
    let mut fix_available = true;
    let mut found: Vec<(Span, Option<Fix>)> = Vec::new();
    match mode {
        SelectorNotMode::Simple => {
            for call in &calls {
                let content = &source[call.open_paren + 1..call.close_paren];
                let parts = split_top_level_commas(content);
                let nonempty: Vec<&str> = parts
                    .iter()
                    .map(|part| part.trim())
                    .filter(|part| !part.is_empty())
                    .collect();
                let args_len = parts.len();
                let simple =
                    args_len == 1 && (nonempty.is_empty() || raw_simple_selector(nonempty[0]));
                if simple {
                    continue;
                }
                let fixable = args_len > 1
                    && (nonempty.len() < args_len
                        || nonempty.iter().all(|part| raw_simple_selector(part)));
                let span = Span {
                    start: base + call.start as u32,
                    end: base + call.close_paren as u32 + 1,
                };
                let edit = if fixable {
                    let head = &source[call.start..call.open_paren];
                    let replacement = if nonempty.is_empty() {
                        format!("{head}()")
                    } else {
                        nonempty
                            .iter()
                            .map(|part| format!("{head}({part})"))
                            .collect::<String>()
                    };
                    Some((span, replacement))
                } else {
                    None
                };
                let (line, _) = ctx.line_index.line_col(ctx.source, span.start);
                if ctx.disables.is_suppressed(SelectorNotNotation::NAME, line) {
                    continue;
                }
                let fix = match edit {
                    Some((s, replacement)) if fix_available => {
                        fix_available = false;
                        Some(make_minimal_fix(ctx.slice(s), s, &replacement))
                    }
                    _ => None,
                };
                found.push((span, fix));
            }
        }
        SelectorNotMode::Complex => {
            let mut index = 0usize;
            while index < calls.len() {
                let first = calls[index];
                let mut end = index + 1;
                while end < calls.len()
                    && calls[end].depth == first.depth
                    && calls[end].start == calls[end - 1].close_paren + 1
                {
                    end += 1;
                }
                let chain = &calls[index..end];
                if chain.len() >= 2 {
                    let chain_start = chain[0].start;
                    let chain_end = chain[chain.len() - 1].close_paren + 1;
                    let items: Vec<&str> = chain
                        .iter()
                        .flat_map(|call| {
                            split_top_level_commas(&source[call.open_paren + 1..call.close_paren])
                                .into_iter()
                                .map(str::trim)
                                .filter(|part| !part.is_empty())
                                .collect::<Vec<_>>()
                        })
                        .collect();
                    let head = &source[chain[0].start..chain[0].open_paren];
                    let replacement = format!("{head}({})", items.join(", "));
                    let chain_span = Span {
                        start: base + chain_start as u32,
                        end: base + chain_end as u32,
                    };
                    for call in &chain[1..] {
                        let span = Span {
                            start: base + call.start as u32,
                            end: base + call.close_paren as u32 + 1,
                        };
                        let (line, _) = ctx.line_index.line_col(ctx.source, span.start);
                        if ctx.disables.is_suppressed(SelectorNotNotation::NAME, line) {
                            continue;
                        }
                        let fix = if fix_available {
                            fix_available = false;
                            Some(make_minimal_fix(
                                ctx.slice(chain_span),
                                chain_span,
                                &replacement,
                            ))
                        } else {
                            None
                        };
                        found.push((span, fix));
                    }
                }
                index = end;
            }
        }
    }
    for (span, fix) in found {
        ctx.report_with_fix(SelectorNotNotation::NAME, span, message.clone(), fix);
    }
}

impl CssRule for SelectorNotNotation {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        let mode = match primary?.as_str()? {
            "simple" => SelectorNotMode::Simple,
            "complex" => SelectorNotMode::Complex,
            _ => return None,
        };
        Some(Self { mode })
    }

    fn run<'a>(&self, node: &AstNode<'a>, ctx: &mut LintContext<'a>) {
        if let AstKind::UnknownQualifiedRule(rule) = node.kind() {
            if node.flags().in_keyframes() {
                return;
            }
            let raw = ctx.slice(rule.prelude.span);
            if contains_not_call(raw) && has_empty_not_slot(raw) {
                check_raw_selector(self.mode, raw, rule.prelude.span.start, ctx);
            }
            return;
        }
        let AstKind::SelectorList(list) = node.kind() else {
            return;
        };
        let Some(own) = standard_selector_rule(ctx, node) else {
            return;
        };
        if list.span != own.span || !contains_not_call(ctx.slice(list.span)) {
            return;
        }
        let raw_selector = ctx.slice(list.span);
        if has_empty_not_slot(raw_selector) {
            check_raw_selector(self.mode, raw_selector, list.span.start, ctx);
            return;
        }

        // One fix per rule: every fix rewrites the same selector, so applying
        // several in one pass would overlap. The next pass picks up the rest.
        let mut fix_available = true;
        let mut found: Vec<(Span, Option<Fix>)> = Vec::new();
        let nodes = ctx.nodes();
        for pseudo_node in nodes.descendants(node.id()) {
            let AstKind::PseudoClassSelector(pseudo) = pseudo_node.kind() else {
                continue;
            };
            if !is_not(pseudo) {
                continue;
            }
            let verdict = match self.mode {
                SelectorNotMode::Simple => simple_verdict(pseudo, ctx),
                SelectorNotMode::Complex => {
                    complex_verdict(pseudo, nodes.parent_kind(pseudo_node.id()), ctx)
                }
            };
            let Some(edit) = verdict else {
                continue;
            };
            let (line, _) = ctx.line_index.line_col(ctx.source, pseudo.span.start);
            if ctx.disables.is_suppressed(Self::NAME, line) {
                continue;
            }
            let fix = match edit {
                Some((span, replacement)) if fix_available => {
                    fix_available = false;
                    Some(make_minimal_fix(ctx.slice(span), span, &replacement))
                }
                _ => None,
            };
            found.push((pseudo.span, fix));
        }

        let message = expected_message(self.mode.as_str());
        for (span, fix) in found {
            ctx.report_with_fix(Self::NAME, span, message.clone(), fix);
        }
    }
}

crate::impl_rule_runner!(
    SelectorNotNotation,
    run = [SelectorList, UnknownQualifiedRule]
);

// Mirrors stylelint's `/:not\(/i` prefilter.
fn contains_not_call(selector: &str) -> bool {
    selector
        .as_bytes()
        .windows(5)
        .any(|window| window.eq_ignore_ascii_case(b":not("))
}

fn is_not(pseudo: &PseudoClassSelector<'_>) -> bool {
    matches!(
        &pseudo.name,
        InterpolableIdent::Literal(ident) if ident.name.eq_ignore_ascii_case("not")
    )
}

/// The items of a `:not(...)` argument list. An empty item (`:not()`,
/// `:not(a ,)`) has no selector, so it is counted separately: the parser
/// recovers from those and drops the empty slot.
struct NotArgs<'n, 'a> {
    selectors: &'n [ComplexSelector<'a>],
    empties: usize,
}

impl NotArgs<'_, '_> {
    fn len(&self) -> usize {
        self.selectors.len() + self.empties
    }
}

fn not_args<'n, 'a>(pseudo: &'n PseudoClassSelector<'a>) -> NotArgs<'n, 'a> {
    match pseudo.arg.as_ref().map(|arg| &arg.kind) {
        Some(PseudoClassSelectorArgKind::SelectorList(list)) => NotArgs {
            selectors: list.selectors,
            empties: (list.comma_spans.len() + 1).saturating_sub(list.selectors.len()),
        },
        _ => NotArgs {
            selectors: &[],
            empties: 1,
        },
    }
}

// postcss-selector-parser counts combinators as nodes too.
fn node_count(selector: &ComplexSelector<'_>) -> usize {
    selector
        .children
        .iter()
        .map(|child| match child {
            ComplexSelectorChild::CompoundSelector(compound) => compound.children.len(),
            ComplexSelectorChild::Combinator(_) => 1,
        })
        .sum()
}

fn is_simple_selector(selector: &SimpleSelector<'_>) -> bool {
    match selector {
        // `:before`, `:after`, `:first-line` and `:first-letter` are pseudo-elements
        // for postcss-selector-parser even with a single colon.
        SimpleSelector::PseudoClass(pseudo) => {
            !is_not(pseudo)
                && !matches!(
                    &pseudo.name,
                    InterpolableIdent::Literal(ident)
                        if ["before", "after", "first-line", "first-letter"]
                            .iter()
                            .any(|name| ident.name.eq_ignore_ascii_case(name))
                )
        }
        SimpleSelector::PseudoElement(_) | SimpleSelector::Nesting(_) => false,
        _ => true,
    }
}

fn is_simple(selector: &ComplexSelector<'_>) -> bool {
    if node_count(selector) != 1 {
        return false;
    }
    match selector.children.first() {
        Some(ComplexSelectorChild::CompoundSelector(compound)) => {
            compound.children.first().is_some_and(is_simple_selector)
        }
        _ => false,
    }
}

fn simple_verdict(pseudo: &PseudoClassSelector<'_>, ctx: &LintContext<'_>) -> Verdict {
    let args = not_args(pseudo);
    if args.len() == 1 && args.selectors.first().is_none_or(is_simple) {
        return None;
    }
    // An empty item can always be dropped; otherwise every item must be a
    // single node to be split into its own `:not()`.
    let fixable = args.len() > 1
        && (args.empties > 0
            || args
                .selectors
                .iter()
                .all(|selector| node_count(selector) <= 1));
    if !fixable {
        return Some(None);
    }
    let head = ctx.slice_range(pseudo.span.start, pseudo.name.span().end);
    let mut replacement: String = args
        .selectors
        .iter()
        .map(|selector| {
            let text = ctx.slice(selector.span).trim_matches(is_js_whitespace);
            format!("{head}({text})")
        })
        .collect();
    if replacement.is_empty() {
        replacement = format!("{head}()");
    }
    Some(Some((pseudo.span, replacement)))
}

fn complex_verdict<'a>(
    pseudo: &PseudoClassSelector<'a>,
    parent: Option<AstKind<'a>>,
    ctx: &LintContext<'a>,
) -> Verdict {
    let Some(AstKind::CompoundSelector(compound)) = parent else {
        return None;
    };
    let siblings = compound.children;
    let index = siblings.iter().position(
        |sibling| matches!(sibling, SimpleSelector::PseudoClass(other) if other.span == pseudo.span),
    )?;
    let not_at = |at: usize| -> Option<&PseudoClassSelector<'a>> {
        match siblings.get(at) {
            Some(SimpleSelector::PseudoClass(other)) if is_not(other) => Some(other),
            _ => None,
        }
    };
    if index == 0 || not_at(index - 1).is_none() {
        return None;
    }

    let mut first = index - 1;
    while first > 0 && not_at(first - 1).is_some() {
        first -= 1;
    }
    let mut last = index;
    while not_at(last + 1).is_some() {
        last += 1;
    }

    let chain: Vec<&PseudoClassSelector<'a>> = (first..=last).filter_map(not_at).collect();
    let (Some(head_pseudo), Some(tail_pseudo)) = (chain.first(), chain.last()) else {
        return None;
    };
    let items: Vec<&str> = chain
        .iter()
        .flat_map(|chained| not_args(chained).selectors)
        .map(|selector| ctx.slice(selector.span).trim_matches(is_js_whitespace))
        .collect();
    let head = ctx.slice_range(head_pseudo.span.start, head_pseudo.name.span().end);
    let span = Span {
        start: head_pseudo.span.start,
        end: tail_pseudo.span.end,
    };
    Some(Some((span, format!("{head}({})", items.join(", ")))))
}

// Narrows a replacement to the bytes that actually differ, so edit infos stay
// minimal. Cut points are moved back to char boundaries.
fn make_minimal_fix(old: &str, span: Span, new: &str) -> Fix {
    let mut prefix = old
        .bytes()
        .zip(new.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    while !(old.is_char_boundary(prefix) && new.is_char_boundary(prefix)) {
        prefix -= 1;
    }
    let max_suffix = old.len().min(new.len()) - prefix;
    let mut suffix = old
        .bytes()
        .rev()
        .zip(new.bytes().rev())
        .take(max_suffix)
        .take_while(|(a, b)| a == b)
        .count();
    while !(old.is_char_boundary(old.len() - suffix) && new.is_char_boundary(new.len() - suffix)) {
        suffix -= 1;
    }
    Fix::single(
        Span {
            start: span.start + prefix as u32,
            end: span.end - suffix as u32,
        },
        new[prefix..new.len() - suffix].to_string(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::{FailCase, Tester, reject, reject_warnings};
    use serde_json::json;

    const RULE_NAME: &str = SelectorNotNotation::NAME;

    #[test]
    fn simple() {
        let pass = [
            ":not() {}",
            ":not( a ) {}",
            ":nOt(a) {}",
            ":not(*) {}",
            ":not(:link) {}",
            ":not(.foo) {}",
            ":not([title]) {}",
            "/* stylelint-disable-next-line selector-not-notation */\n:not(a, div), /* stylelint-disable-next-line selector-not-notation */\n:not(a, div),\n/* stylelint-disable-next-line selector-not-notation */\n:not(a, div)\n{}",
        ];
        let msg = expected_message("simple");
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
            reject(":not(a.foo) {}", None, &msg, (1, 1, 1, 12)),
            reject_warnings(
                "/* a comment */\n:not(a, div), /* a comment */\n:not(a, div),\n/* a comment */\n:not(a, div)\n{}",
                Some(
                    "/* a comment */\n:not(a):not(div), /* a comment */\n:not(a):not(div),\n/* a comment */\n:not(a):not(div)\n{}",
                ),
                vec![
                    (msg.clone(), (2, 1, 2, 13)),
                    (msg.clone(), (3, 1, 3, 13)),
                    (msg.clone(), (5, 1, 5, 13)),
                ],
            )
            .with_edit_info(0, (22, 24, "):not(")),
        ];
        Tester::new(RULE_NAME, json!("simple"), pass, fail)
            .with_fix(true)
            .with_compute_edit_info(true)
            .test();
    }

    #[test]
    fn simple_nested_not_reports_both_levels() {
        let msg = expected_message("simple");
        Tester::new(
            RULE_NAME,
            json!("simple"),
            Vec::<&str>::new(),
            [reject_warnings(
                ":not(:not(a, b)) {}",
                Some(":not(:not(a):not(b)) {}"),
                vec![(msg.clone(), (1, 1, 1, 17)), (msg.clone(), (1, 6, 1, 16))],
            )
            .with_edit_info(1, (11, 13, "):not("))],
        )
        .with_fix(true)
        .with_compute_edit_info(true)
        .test();
    }

    #[test]
    fn simple_nested_not_is_not_simple() {
        let msg = expected_message("simple");
        Tester::new(
            RULE_NAME,
            json!("simple"),
            Vec::<&str>::new(),
            [reject(":not(:not(a)) {}", None, &msg, (1, 1, 1, 14))],
        )
        .with_fix(true)
        .test();
    }

    #[test]
    fn simple_is_unfixable_when_an_item_is_compound_and_none_is_empty() {
        let msg = expected_message("simple");
        Tester::new(
            RULE_NAME,
            json!("simple"),
            Vec::<&str>::new(),
            [reject(":not(a.b, c) {}", None, &msg, (1, 1, 1, 13))],
        )
        .with_fix(true)
        .test();
    }

    #[test]
    fn simple_less_conditional_rule_is_checked() {
        let msg = expected_message("simple");
        Tester::new(
            RULE_NAME,
            json!("simple"),
            Vec::<&str>::new(),
            [reject(
                "a:not(b, c) when (@mode = huge) {}",
                None,
                &msg,
                (1, 2, 1, 12),
            )],
        )
        .with_custom_syntax("postcss-less")
        .test();
    }

    #[test]
    fn complex() {
        let pass = [
            ":not()::after {}",
            ":not(a, div) {}",
            ":not(a.foo) {}",
            ":not(a).foo:not(:empty) {}",
            ":not(a) :not(b) {}",
            ":not(a), :not(b) {}",
        ];
        let msg = expected_message("complex");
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
        Tester::new(RULE_NAME, json!("complex"), pass, fail)
            .with_fix(true)
            .with_compute_edit_info(true)
            .test();
    }

    #[test]
    fn complex_ignores_not_calls_split_by_other_selectors() {
        Tester::new(
            RULE_NAME,
            json!("complex"),
            ["a:not(:hover):focus:not(:enabled) {}"],
            Vec::<FailCase>::new(),
        )
        .test();
    }
}
