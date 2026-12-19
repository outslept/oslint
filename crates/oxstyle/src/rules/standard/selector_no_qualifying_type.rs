use crate::lint::standard::standard_selector_rule;
use std::borrow::Cow;

use oxc_css_parser::{
    Allocator, ParserBuilder, Span,
    ast::{
        ComplexSelector, ComplexSelectorChild, Ident, InterpolableIdent, PseudoClassSelector,
        PseudoClassSelectorArgKind, QualifiedRule, SelectorList, SimpleSelector, TypeSelector,
    },
};
use serde_json::Value;

use crate::{
    context::LintContext,
    lint::semantic::{AstKind, AstNode},
    rules::CssRule,
    utils::{
        LEVEL_ONE_AND_TWO_PSEUDO_ELEMENTS, ident_name, in_set_ignore_case, is_standard_syntax_rule,
        is_standard_syntax_selector, secondary_has_flag,
    },
};

const MAX_ALTERNATIVES: usize = 10_000;

#[must_use]
pub fn rejected_message(selector: &str, tag: &str) -> String {
    format!("Disallowed qualifying type selector \"{tag}\" in \"{selector}\"")
}

crate::define_oxstyle_rule! {
    /// ### What it does
    ///
    /// Reference: <https://stylelint.io/user-guide/rules/selector-no-qualifying-type>
    ///
    /// Reports a type selector that shares a compound selector with an ID, class or
    /// attribute selector (`a.foo`, `div#bar`, `a[href]`). Nesting (`&`) is resolved
    /// against the enclosing rules and `@scope` first. Compound-joining pseudo-classes
    /// (`:is()`, `:matches()`, `:not()`, `:where()`, `:host()`) are expanded into their
    /// branches, and selectors inside `:has()` are checked on their own. `@keyframes`,
    /// SCSS placeholders (`%foo`) and selectors with interpolation are skipped.
    ///
    /// Set the primary option to `true`. The secondary option `ignore` accepts
    /// `"attribute"`, `"class"` and `"id"` and exempts type selectors qualified by
    /// that kind of selector.
    ///
    /// ### Why is this bad?
    ///
    /// A type qualifier adds specificity and ties the style to one element, which
    /// makes the rule harder to override and to reuse.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code:
    ///
    /// ```css
    /// a[href='place'] {}
    /// div#thing {}
    /// ul.list:hover {}
    /// ```
    ///
    /// Examples of **correct** code:
    ///
    /// ```css
    /// [href='place'] {}
    /// #thing {}
    /// a:hover .class {}
    /// ```
    ///
    /// ### Known differences from stylelint
    ///
    /// The text fallback that used to run when a stylesheet produced no AST was removed.
    "selector-no-qualifying-type", restriction,
    short_description = "Disallow qualifying a selector by type.";
    #[derive(Debug, Clone)]
    pub struct SelectorNoQualifyingType {
        ignore_id: bool,
        ignore_class: bool,
        ignore_attribute: bool,
    }
}

#[derive(Clone, Copy)]
struct Tag<'a> {
    ident: &'a Ident<'a>,
    original: &'a [SimpleSelector<'a>],
}

#[derive(Clone, Default)]
struct Branch<'a> {
    has_node: bool,
    qualified: bool,
    tags: Vec<Tag<'a>>,
}

fn is_pseudo_element(node: &SimpleSelector<'_>) -> bool {
    match node {
        SimpleSelector::PseudoElement(_) => true,
        SimpleSelector::PseudoClass(pseudo) => ident_name(&pseudo.name)
            .is_some_and(|name| in_set_ignore_case(LEVEL_ONE_AND_TWO_PSEUDO_ELEMENTS, name)),
        _ => false,
    }
}

fn joins_compound(pseudo: &PseudoClassSelector<'_>) -> bool {
    pseudo.arg.is_some()
        && ident_name(&pseudo.name).is_some_and(|name| {
            in_set_ignore_case(&["is", "matches", "not", "where", "host"], name)
        })
}

fn keep_in_message(node: &SimpleSelector<'_>) -> bool {
    match node {
        SimpleSelector::Type(TypeSelector::TagName(_))
        | SimpleSelector::Class(_)
        | SimpleSelector::Id(_)
        | SimpleSelector::Attribute(_) => true,
        SimpleSelector::PseudoClass(pseudo) => joins_compound(pseudo),
        _ => false,
    }
}

fn append_qualified<'a>(branches: Vec<Branch<'a>>, tags: &mut Vec<Tag<'a>>) {
    for branch in branches {
        if branch.qualified {
            tags.extend(branch.tags);
        }
    }
}

fn text(source: &str, span: Span) -> &str {
    &source[span.start as usize..span.end as usize]
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum SelectorOrder {
    Universal,
    Tag,
    PseudoElement,
    Nesting,
    Id,
    Class,
    Attribute,
    Other,
}

fn selector_order(node: &SimpleSelector<'_>) -> SelectorOrder {
    match node {
        SimpleSelector::Type(TypeSelector::Universal(_)) => SelectorOrder::Universal,
        SimpleSelector::Type(TypeSelector::TagName(_)) => SelectorOrder::Tag,
        SimpleSelector::Nesting(_) => SelectorOrder::Nesting,
        SimpleSelector::Id(_) => SelectorOrder::Id,
        SimpleSelector::Class(_) => SelectorOrder::Class,
        SimpleSelector::Attribute(_) => SelectorOrder::Attribute,
        _ if is_pseudo_element(node) => SelectorOrder::PseudoElement,
        _ => SelectorOrder::Other,
    }
}

struct Nesting<'a> {
    source: &'a str,
    parent: &'a str,
    wrapped: String,
    parent_nodes: &'a [SimpleSelector<'a>],
}

impl<'a> Nesting<'a> {
    fn render(&self, selector: &ComplexSelector<'_>, in_has: bool, nested: &mut bool) -> String {
        let mut output = String::new();
        for child in selector.children {
            let compound = match child {
                ComplexSelectorChild::CompoundSelector(compound) => compound,
                ComplexSelectorChild::Combinator(combinator) => {
                    output.push(' ');
                    let name = text(self.source, combinator.span).trim();
                    if !name.is_empty() {
                        output.push_str(name);
                        output.push(' ');
                    }
                    continue;
                }
            };
            let mut parts = Vec::with_capacity(compound.children.len());
            let mut substituted = false;
            for node in compound.children {
                if let SimpleSelector::Nesting(nesting) = node
                    && !self.parent.is_empty()
                {
                    *nested = true;
                    if nesting.suffix.is_none() {
                        substituted = true;
                        if in_has || self.parent_nodes.is_empty() {
                            parts
                                .push((SelectorOrder::Other, Cow::Borrowed(self.wrapped.as_str())));
                        } else {
                            parts.extend(self.parent_nodes.iter().map(|node| {
                                let raw = text(self.parent, node.span());
                                (selector_order(node), Cow::Borrowed(raw))
                            }));
                        }
                        continue;
                    }
                }
                parts.push((selector_order(node), self.render_simple(node, nested)));
            }
            if substituted {
                for segment in parts.split_mut(|(order, _)| *order == SelectorOrder::PseudoElement)
                {
                    let mut seen_tag = false;
                    for (order, value) in &mut *segment {
                        if *order == SelectorOrder::Tag && std::mem::replace(&mut seen_tag, true) {
                            *order = SelectorOrder::Other;
                            *value = Cow::Owned(format!(":is({value})"));
                        }
                    }
                    segment.sort_by_key(|(order, _)| *order);
                }
            }
            for (_, part) in parts {
                output.push_str(&part);
            }
        }
        output
    }

    fn render_simple<'b>(&'b self, node: &SimpleSelector<'_>, nested: &mut bool) -> Cow<'b, str> {
        let raw = text(self.source, node.span());
        let SimpleSelector::PseudoClass(pseudo) = node else {
            return Cow::Borrowed(raw);
        };
        let Some(arg) = &pseudo.arg else {
            return Cow::Borrowed(raw);
        };
        let args: Vec<_> = match &arg.kind {
            PseudoClassSelectorArgKind::SelectorList(list) => list
                .selectors
                .iter()
                .map(|selector| self.render(selector, false, nested))
                .collect(),
            PseudoClassSelectorArgKind::RelativeSelectorList(list) => list
                .selectors
                .iter()
                .map(|relative| {
                    let selector = self.render(&relative.complex_selector, true, nested);
                    if let Some(combinator) = &relative.combinator {
                        format!(" {} {selector}", text(self.source, combinator.span).trim())
                    } else {
                        selector
                    }
                })
                .collect(),
            _ => return Cow::Borrowed(raw),
        };
        let prefix = &raw[..(arg.l_paren.end - pseudo.span.start) as usize];
        Cow::Owned(format!("{prefix}{})", args.join(",")))
    }

    fn resolve(&self, selector: &ComplexSelector<'_>) -> String {
        let mut nested = false;
        let resolved = self.render(selector, false, &mut nested);
        let leading_combinator = matches!(
            selector.children.first(),
            Some(ComplexSelectorChild::Combinator(_))
        );
        if !self.parent.is_empty() && (!nested || leading_combinator) {
            let parent = if self.parent_nodes.is_empty() {
                &self.wrapped
            } else {
                self.parent
            };
            format!("{parent} {}", resolved.trim_start())
        } else {
            resolved
        }
    }
}

pub fn resolve_nested(parent: &str, list: &SelectorList<'_>, source: &str) -> Vec<String> {
    let repeats = list.selectors.len()
        + text(source, list.span)
            .bytes()
            .filter(|&byte| byte == b'&')
            .count();
    let parent = if parent.len().saturating_mul(repeats) > 1 << 20 {
        ""
    } else {
        parent
    };
    let allocator = Allocator::default();
    let parsed = ParserBuilder::new(&allocator, parent)
        .build()
        .parse::<SelectorList>();
    let parent_nodes = parsed
        .as_ref()
        .ok()
        .and_then(|parents| {
            let [selector] = parents.selectors else {
                return None;
            };
            let [ComplexSelectorChild::CompoundSelector(compound)] = selector.children else {
                return None;
            };
            (!compound.children.iter().any(is_pseudo_element)).then_some(compound.children)
        })
        .unwrap_or_default();
    let nesting = Nesting {
        source,
        parent,
        wrapped: format!(":is({parent})"),
        parent_nodes,
    };
    list.selectors
        .iter()
        .map(|selector| nesting.resolve(selector))
        .collect()
}

/// A rule or `@scope` that encloses a selector list and contributes to `&`.
pub(crate) enum Enclosing<'a> {
    Rule(&'a QualifiedRule<'a>),
    Scope,
}

/// Enclosing rules and `@scope` at-rules of `list`, outermost first. The order
/// comes from node indices (pre-order), not from the iteration order of `ancestors`.
pub(crate) fn enclosing_chain<'a>(
    ctx: &LintContext<'a>,
    node: &AstNode<'a>,
    list: &SelectorList<'_>,
) -> Vec<Enclosing<'a>> {
    let mut chain: Vec<(usize, Enclosing<'a>)> = ctx
        .nodes()
        .ancestors(node.id())
        .filter_map(|ancestor| {
            let enclosing = match ancestor.kind() {
                AstKind::QualifiedRule(rule) if rule.selector.span != list.span => {
                    Enclosing::Rule(rule)
                }
                AstKind::AtRule(at_rule) if at_rule.name.name.eq_ignore_ascii_case("scope") => {
                    Enclosing::Scope
                }
                _ => return None,
            };
            Some((ancestor.id().index(), enclosing))
        })
        .collect();
    chain.sort_by_key(|(index, _)| *index);
    chain.into_iter().map(|(_, enclosing)| enclosing).collect()
}

impl SelectorNoQualifyingType {
    fn ignores_everything(&self) -> bool {
        self.ignore_id && self.ignore_class && self.ignore_attribute
    }

    fn group_selector<'a>(
        &self,
        selector: &'a ComplexSelector<'a>,
        original: Option<&'a [SimpleSelector<'a>]>,
        tags: &mut Vec<Tag<'a>>,
    ) -> Vec<Branch<'a>> {
        let mut branches = Vec::new();
        for child in selector.children {
            match child {
                ComplexSelectorChild::CompoundSelector(compound) => {
                    for (index, nodes) in compound.children.split(is_pseudo_element).enumerate() {
                        append_qualified(std::mem::take(&mut branches), tags);
                        branches = self.group_compound(nodes, original, tags);
                        if index != 0 {
                            for branch in &mut branches {
                                branch.has_node = true;
                            }
                        }
                    }
                }
                ComplexSelectorChild::Combinator(_) => {
                    append_qualified(std::mem::take(&mut branches), tags);
                }
            }
        }
        branches
    }

    fn group_compound<'a>(
        &self,
        nodes: &'a [SimpleSelector<'a>],
        original: Option<&'a [SimpleSelector<'a>]>,
        tags: &mut Vec<Tag<'a>>,
    ) -> Vec<Branch<'a>> {
        let original = original.unwrap_or_else(|| {
            let end = nodes.iter().rposition(keep_in_message).map_or(0, |i| i + 1);
            &nodes[..end]
        });
        let mut branches = vec![Branch::default()];
        for node in nodes {
            if let SimpleSelector::PseudoClass(pseudo) = node {
                match pseudo.arg.as_ref().map(|arg| &arg.kind) {
                    Some(PseudoClassSelectorArgKind::SelectorList(list))
                        if joins_compound(pseudo) =>
                    {
                        let mut alternatives = Vec::new();
                        for selector in list.selectors {
                            for next in self.group_selector(selector, Some(original), tags) {
                                if !next.has_node {
                                    continue;
                                }
                                let remaining = MAX_ALTERNATIVES - alternatives.len();
                                for prior in branches.iter().take(remaining) {
                                    let mut combined = prior.clone();
                                    combined.has_node = true;
                                    combined.qualified |= next.qualified;
                                    combined.tags.extend_from_slice(&next.tags);
                                    alternatives.push(combined);
                                }
                            }
                        }
                        if !alternatives.is_empty() {
                            branches = alternatives;
                        }
                        continue;
                    }
                    Some(PseudoClassSelectorArgKind::RelativeSelectorList(list)) => {
                        for relative in list.selectors {
                            let relative_branches =
                                self.group_selector(&relative.complex_selector, None, tags);
                            append_qualified(relative_branches, tags);
                        }
                        continue;
                    }
                    _ => {}
                }
            }
            let qualifies = match node {
                SimpleSelector::Id(_) => !self.ignore_id,
                SimpleSelector::Class(_) => !self.ignore_class,
                SimpleSelector::Attribute(_) => !self.ignore_attribute,
                _ => false,
            };
            for branch in &mut branches {
                branch.has_node = true;
                branch.qualified |= qualifies;
                if let SimpleSelector::Type(TypeSelector::TagName(tag)) = node
                    && let InterpolableIdent::Literal(ident) = &tag.name.name
                    && !ident.name.starts_with('%')
                {
                    branch.tags.push(Tag { ident, original });
                }
            }
        }
        branches
    }

    fn report_raw_unknown_rule(&self, raw: &str, base: u32, ctx: &mut LintContext<'_>) {
        if self.ignores_everything()
            || !is_standard_syntax_selector(raw)
            || !raw.contains([',', '.', '#', '['])
        {
            return;
        }
        let trimmed = raw.trim();
        let leading = raw.len() - raw.trim_start().len();
        let bytes = trimmed.as_bytes();
        let len = bytes.len();
        if len == 0 || !bytes[0].is_ascii_alphabetic() {
            return;
        }
        let mut tag_end = 1usize;
        while tag_end < len
            && (bytes[tag_end].is_ascii_alphanumeric() || matches!(bytes[tag_end], b'-' | b'_'))
        {
            tag_end += 1;
        }
        let tag = &trimmed[..tag_end];
        let mut compound_end = tag_end;
        let mut qualified = false;
        let mut saw_empty_comma = false;
        let mut i = tag_end;
        while i < len {
            match bytes[i] {
                b'.' | b'#' => {
                    if bytes[i] == b'.' {
                        qualified |= !self.ignore_class;
                    } else {
                        qualified |= !self.ignore_id;
                    }
                    i += 1;
                    while i < len
                        && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'-' | b'_'))
                    {
                        i += 1;
                    }
                    compound_end = i;
                }
                b'[' => {
                    qualified |= !self.ignore_attribute;
                    let mut j = i + 1;
                    while j < len && bytes[j] != b']' {
                        j += 1;
                    }
                    i = (j + 1).min(len);
                    compound_end = i;
                }
                b':' => {
                    let mut j = i + 1;
                    if bytes.get(j) == Some(&b':') {
                        j += 1;
                    }
                    let name_start = j;
                    while j < len
                        && (bytes[j].is_ascii_alphanumeric() || matches!(bytes[j], b'-' | b'_'))
                    {
                        j += 1;
                    }
                    let name = &trimmed[name_start..j];
                    if bytes.get(j) != Some(&b'(') {
                        i = j;
                        continue;
                    }
                    let mut depth = 1usize;
                    let mut k = j + 1;
                    while k < len && depth > 0 {
                        match bytes[k] {
                            b'(' => depth += 1,
                            b')' => depth -= 1,
                            _ => {}
                        }
                        if depth > 0 {
                            k += 1;
                        }
                    }
                    if depth != 0 {
                        break;
                    }
                    let arg = &trimmed[j + 1..k];
                    if arg.contains(',') && arg.split(',').all(|part| part.trim().is_empty()) {
                        saw_empty_comma = true;
                        if in_set_ignore_case(&["is", "matches", "not", "where", "host"], name) {
                            compound_end = k + 1;
                        }
                        break;
                    }
                    i = k + 1;
                }
                b if b.is_ascii_whitespace() || matches!(b, b'>' | b'+' | b'~' | b',') => {
                    break;
                }
                _ => i += 1,
            }
        }
        if !qualified || !saw_empty_comma {
            return;
        }
        let compound = trimmed[..compound_end.min(len)].trim_end();
        let tag_start = base + leading as u32;
        let span = Span {
            start: tag_start,
            end: tag_start + tag_end as u32,
        };
        ctx.report(Self::NAME, span, rejected_message(compound, tag));
    }

    fn report_selector(
        &self,
        selector: &ComplexSelector<'_>,
        source: &str,
        nested_span: Option<Span>,
        ctx: &mut LintContext<'_>,
    ) {
        let mut tags = Vec::new();
        let branches = self.group_selector(selector, None, &mut tags);
        append_qualified(branches, &mut tags);
        for Tag { ident, original } in tags {
            let compound: String = original
                .iter()
                .map(|node| text(source, node.span()))
                .collect();
            let raw = ident.span.slice(source);
            let span = nested_span.unwrap_or_else(|| {
                let mut span = ident.span;
                if raw != ident.name
                    && let Some((end, _)) = raw.char_indices().nth(ident.name.chars().count())
                {
                    span.end = span.start + end as u32;
                }
                span
            });
            ctx.report(
                Self::NAME,
                span,
                rejected_message(compound.trim(), ident.name),
            );
        }
    }
}

impl CssRule for SelectorNoQualifyingType {
    fn from_configuration(primary: Option<&Value>, secondary: Option<&Value>) -> Option<Self> {
        if primary?.as_bool() != Some(true) {
            return None;
        }
        let secondary = secondary.and_then(Value::as_object);
        Some(Self {
            ignore_id: secondary_has_flag(secondary, "ignore", "id"),
            ignore_class: secondary_has_flag(secondary, "ignore", "class"),
            ignore_attribute: secondary_has_flag(secondary, "ignore", "attribute"),
        })
    }

    fn run<'a>(&self, node: &AstNode<'a>, ctx: &mut LintContext<'a>) {
        if self.ignores_everything() || node.flags().in_keyframes() {
            return;
        }
        if let AstKind::UnknownQualifiedRule(rule) = node.kind() {
            self.report_raw_unknown_rule(
                ctx.slice(rule.prelude.span),
                rule.prelude.span.start,
                ctx,
            );
            return;
        }
        let AstKind::SelectorList(list) = node.kind() else {
            return;
        };
        let Some(own) = standard_selector_rule(ctx, node) else {
            return;
        };
        let source = ctx.source;
        if list.span != own.span || !text(source, list.span).contains(['#', '.', '[']) {
            return;
        }

        let mut parent = String::new();
        for enclosing in enclosing_chain(ctx, node, list) {
            match enclosing {
                Enclosing::Rule(rule) => {
                    if !is_standard_syntax_rule(source, rule)
                        || text(source, rule.selector.span)
                            .trim_start()
                            .starts_with('%')
                    {
                        return;
                    }
                    parent = resolve_nested(&parent, &rule.selector, source).join(",");
                }
                Enclosing::Scope => parent = ":where(:scope)".into(),
            }
        }

        if parent.is_empty() {
            for selector in list.selectors {
                self.report_selector(selector, source, None, ctx);
            }
            return;
        }

        let resolved = resolve_nested(&parent, list, source);
        for (selector, resolved) in list.selectors.iter().zip(resolved) {
            let stripped_span = strip_selector_span(source, selector.span);
            let allocator = Allocator::default();
            if let Ok(resolved_list) = ParserBuilder::new(&allocator, &resolved)
                .build()
                .parse::<SelectorList>()
            {
                for resolved_selector in resolved_list.selectors {
                    self.report_selector(resolved_selector, &resolved, Some(stripped_span), ctx);
                }
            } else {
                self.report_selector(selector, source, Some(stripped_span), ctx);
            }
        }
    }
}

crate::impl_rule_runner!(
    SelectorNoQualifyingType,
    run = [SelectorList, UnknownQualifiedRule]
);

fn strip_selector_span(source: &str, span: Span) -> Span {
    let raw = &source[span.start as usize..span.end as usize];
    let trimmed_start = raw.trim_start();
    let leading = raw.len() - trimmed_start.len();
    let trimmed = trimmed_start.trim_end();
    let start = span.start + leading as u32;
    let end = start + trimmed.len() as u32;
    Span { start, end }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{SelectorNoQualifyingType, rejected_message as rejected};
    use crate::tester::{FailCase, Tester, reject, reject_start, reject_warnings};

    const RULE_NAME: &str = SelectorNoQualifyingType::NAME;

    fn warning<'a>(
        code: &'a str,
        compound: &str,
        tag: &str,
        span: (usize, usize, usize, usize),
    ) -> FailCase<'a> {
        reject(code, None, rejected(compound, tag), span)
    }

    fn warning_start<'a>(
        code: &'a str,
        compound: &str,
        tag: &str,
        pos: (usize, usize),
    ) -> FailCase<'a> {
        reject_start(code, None, rejected(compound, tag), pos)
    }

    #[test]
    fn default_config() {
        let pass = [
            ".class { }",
            ".foo.class > .foo.class { }",
            ".foo#id { }",
            ".class[target] { }",
            ".class#id[target] { }",
            "#id { }",
            "#id.class { }",
            "#id.class[target] { }",
            "* { }",
            "p { }",
            "div, p { }",
            ".class, p { }",
            "div, .class { }",
            ".class, .class { }",
            "#id, p { }",
            "div, #id { }",
            "#id, #id { }",
            "[attribute], p { }",
            "div, [attribute] { }",
            "[attribute], [src] { }",
            "div p { }",
            ".class p { }",
            "div .class { }",
            ".class .class { }",
            "#id p { }",
            "div #id { }",
            "#id #id { }",
            "[attribute] p { }",
            "div [attribute] { }",
            "[attribute] [src] { }",
            "div > p { }",
            ".class > p { }",
            "div > .class { }",
            ".class > .class { }",
            "#id > p { }",
            "div > #id { }",
            "#id > #id { }",
            "[attribute] > p { }",
            "div > [attribute] { }",
            "[attribute] > [src] { }",
            "div + p { }",
            ".class + p { }",
            "div + .class { }",
            ".class + .class { }",
            "#id + p { }",
            "div + #id { }",
            "#id + #id { }",
            "[attribute] + p { }",
            "div + [attribute] { }",
            "[attribute] + [src] { }",
            "div ~ p { }",
            ".class ~ p { }",
            "div ~ .class { }",
            ".class ~ .class { }",
            "#id ~ p { }",
            "div ~ #id { }",
            "#id ~ #id { }",
            "[attribute] ~ p { }",
            "div ~ [attribute] { }",
            "[attribute] ~ [src] { }",
            "[target] { }",
            "[target].class { }",
            "#id[target] { }",
            "#id.class[target] { }",
            "[target=_blank] { }",
            "[title~=flower] { }",
            "[lang|=en] { }",
            "[href^=https] { }",
            "[href$=.pdf] { }",
            "[href*=w3schools] { }",
            "a:active { }",
            "p::after { }",
            ":not(p) { }",
            "::selection { }",
            "a:hover .class { }",
            "a:hover #id { }",
            "a:hover [attribute] { }",
            ":root { --foo: 1px; }",
            "html { --foo: 1px; }",
            ":root { --custom-property-set: {} }",
            "html { --custom-property-set: {} }",
            "/* stylelint-disable-next-line selector-no-qualifying-type */\ndiv#thing, /* stylelint-disable-next-line selector-no-qualifying-type */\ndiv#thing,\n/* stylelint-disable-next-line selector-no-qualifying-type */\ndiv#thing\n{}",
            ":lang(a.bar)",
            "a:is([attribute] :hover) {}",
            "[attribute]:is(a :hover) {}",
            ":is(a, [attribute]) {}",
            ".foo:has(a) {}",
            ".foo:has(a:hover) {}",
        ];
        let repeated = "a:is(:is(.b, .c), :is(.d, .e))";
        let fail = [
            warning("div#thing { }", "div#thing", "div", (1, 1, 1, 4)),
            warning(
                "@media (min-width: 700px) { div#thing {} }",
                "div#thing",
                "div",
                (1, 29, 1, 32),
            ),
            warning("div#thing, a { }", "div#thing", "div", (1, 1, 1, 4)),
            warning("a, div#thing { }", "div#thing", "div", (1, 4, 1, 7)),
            warning("div#thing a { }", "div#thing", "div", (1, 1, 1, 4)),
            warning("a div#thing { }", "div#thing", "div", (1, 3, 1, 6)),
            warning("div#thing > a { }", "div#thing", "div", (1, 1, 1, 4)),
            warning("a > div#thing { }", "div#thing", "div", (1, 5, 1, 8)),
            warning("div#thing + a { }", "div#thing", "div", (1, 1, 1, 4)),
            warning("a + div#thing { }", "div#thing", "div", (1, 5, 1, 8)),
            warning("div#thing ~ a { }", "div#thing", "div", (1, 1, 1, 4)),
            warning("a ~ div#thing { }", "div#thing", "div", (1, 5, 1, 8)),
            warning("div#thing:hover { }", "div#thing", "div", (1, 1, 1, 4)),
            warning(
                "div:hover#thing { }",
                "div:hover#thing",
                "div",
                (1, 1, 1, 4),
            ),
            warning(
                "div:hover#thing a { }",
                "div:hover#thing",
                "div",
                (1, 1, 1, 4),
            ),
            warning("a:hover div#thing { }", "div#thing", "div", (1, 9, 1, 12)),
            warning(
                "div#thing:nth-child(2n+1) { }",
                "div#thing",
                "div",
                (1, 1, 1, 4),
            ),
            warning("div#thing::before { }", "div#thing", "div", (1, 1, 1, 4)),
            warning("ul.list { }", "ul.list", "ul", (1, 1, 1, 3)),
            warning(
                "@media (min-width: 700px) { ul.list {} }",
                "ul.list",
                "ul",
                (1, 29, 1, 31),
            ),
            warning("ul.list, a { }", "ul.list", "ul", (1, 1, 1, 3)),
            warning(
                "ul.list.list--modifier, a { }",
                "ul.list.list--modifier",
                "ul",
                (1, 1, 1, 3),
            ),
            warning("a, ul.list { }", "ul.list", "ul", (1, 4, 1, 6)),
            warning("ul.list a { }", "ul.list", "ul", (1, 1, 1, 3)),
            warning("a ul.list { }", "ul.list", "ul", (1, 3, 1, 5)),
            warning("ul.list > a { }", "ul.list", "ul", (1, 1, 1, 3)),
            warning("a > ul.list { }", "ul.list", "ul", (1, 5, 1, 7)),
            warning("ul.list + a { }", "ul.list", "ul", (1, 1, 1, 3)),
            warning("a + ul.list { }", "ul.list", "ul", (1, 5, 1, 7)),
            warning("ul.list ~ a { }", "ul.list", "ul", (1, 1, 1, 3)),
            warning("a ~ ul.list { }", "ul.list", "ul", (1, 5, 1, 7)),
            warning("ul.list:hover { }", "ul.list", "ul", (1, 1, 1, 3)),
            warning("a:hover ul.list { }", "ul.list", "ul", (1, 9, 1, 11)),
            warning("ul.list:nth-child(2n+1) { }", "ul.list", "ul", (1, 1, 1, 3)),
            warning("ul.list::before { }", "ul.list", "ul", (1, 1, 1, 3)),
            warning("a[href='place'] { }", "a[href='place']", "a", (1, 1, 1, 2)),
            warning(
                "@media (min-width: 700px) { a[href='place'] {} }",
                "a[href='place']",
                "a",
                (1, 29, 1, 30),
            ),
            warning(
                "a[href='place'], a { }",
                "a[href='place']",
                "a",
                (1, 1, 1, 2),
            ),
            warning(
                "a, a[href='place'] { }",
                "a[href='place']",
                "a",
                (1, 4, 1, 5),
            ),
            warning(
                "a[href='place'] a { }",
                "a[href='place']",
                "a",
                (1, 1, 1, 2),
            ),
            warning(
                "a a[href='place'] { }",
                "a[href='place']",
                "a",
                (1, 3, 1, 4),
            ),
            warning(
                "a[href='place'] > a { }",
                "a[href='place']",
                "a",
                (1, 1, 1, 2),
            ),
            warning(
                "div > a[href='place'] { }",
                "a[href='place']",
                "a",
                (1, 7, 1, 8),
            ),
            warning(
                "a[href='place'] + a { }",
                "a[href='place']",
                "a",
                (1, 1, 1, 2),
            ),
            warning(
                "a + a[href='place'] { }",
                "a[href='place']",
                "a",
                (1, 5, 1, 6),
            ),
            warning(
                "a[href='place'] ~ a { }",
                "a[href='place']",
                "a",
                (1, 1, 1, 2),
            ),
            warning(
                "a ~ a[href='place'] { }",
                "a[href='place']",
                "a",
                (1, 5, 1, 6),
            ),
            warning(
                "a[href='place']:hover { }",
                "a[href='place']",
                "a",
                (1, 1, 1, 2),
            ),
            warning(
                "div:hover a[href='place'] { }",
                "a[href='place']",
                "a",
                (1, 11, 1, 12),
            ),
            warning(
                "a[href='place']:nth-child(2n+1) { }",
                "a[href='place']",
                "a",
                (1, 1, 1, 2),
            ),
            warning(
                "a[href='place']::before { }",
                "a[href='place']",
                "a",
                (1, 1, 1, 2),
            ),
            reject_warnings(
                "/* a comment */\ndiv#thing, /* a comment */\ndiv#thing,\n/* a comment */\ndiv#thing\n{}",
                None,
                vec![
                    (rejected("div#thing", "div"), (2, 1, 2, 4)),
                    (rejected("div#thing", "div"), (3, 1, 3, 4)),
                    (rejected("div#thing", "div"), (5, 1, 5, 4)),
                ],
            ),
            warning(
                "div a { &[attribute] {} }",
                "[attribute]:is(div a)",
                "a",
                (1, 9, 1, 21),
            ),
            warning(
                "a:is([attribute]) {}",
                "a:is([attribute])",
                "a",
                (1, 1, 1, 2),
            ),
            reject_warnings(
                "a :is(a, [attribute]):is(b, .class) a {}",
                None,
                vec![
                    (
                        rejected(":is(a, [attribute]):is(b, .class)", "b"),
                        (1, 26, 1, 27),
                    ),
                    (
                        rejected(":is(a, [attribute]):is(b, .class)", "a"),
                        (1, 7, 1, 8),
                    ),
                ],
            ),
            warning(
                "[attribute]:is(a) {}",
                "[attribute]:is(a)",
                "a",
                (1, 16, 1, 17),
            ),
            warning(
                ".class/* comment */:is(a) {}",
                ".class:is(a)",
                "a",
                (1, 24, 1, 25),
            ),
            warning(".foo:has(a.bar) {}", "a.bar", "a", (1, 10, 1, 11)),
            reject_warnings(
                ".foo:has(a.bar, a.baz) {}",
                None,
                vec![
                    (rejected("a.bar", "a"), (1, 10, 1, 11)),
                    (rejected("a.baz", "a"), (1, 17, 1, 18)),
                ],
            ),
            warning("a/* comment */.class {}", "a.class", "a", (1, 1, 1, 2)),
            warning("a.class:is(,) {}", "a.class:is(,)", "a", (1, 1, 1, 2)),
            warning("a.class:has(,) {}", "a.class", "a", (1, 1, 1, 2)),
            reject_warnings(
                "a:is(:is(.b, .c), :is(.d, .e)) {}",
                None,
                vec![(rejected(repeated, "a"), (1, 1, 1, 2)); 4],
            ),
        ];
        Tester::new(RULE_NAME, json!(true), pass, fail).test();
    }

    #[test]
    fn ignore_id() {
        let pass = [
            ".class { }",
            ".foo.class { }",
            ".foo#id { }",
            ".class[target] { }",
            ".class#id[target] { }",
            "#id { }",
            "#id.class { }",
            "#id.class[target] { }",
            "* { }",
            "p { }",
            "div, p { }",
            ".class, p { }",
            "div, .class { }",
            ".class, .class { }",
            "#id, p { }",
            "div, #id { }",
            "#id, #id { }",
            "[attribute], p { }",
            "div, [attribute] { }",
            "[attribute], [src] { }",
            "div p { }",
            ".class p { }",
            "div .class { }",
            ".class .class { }",
            "#id p { }",
            "div #id { }",
            "#id #id { }",
            "[attribute] p { }",
            "div [attribute] { }",
            "[attribute] [src] { }",
            "div > p { }",
            ".class > p { }",
            "div > .class { }",
            ".class > .class { }",
            "#id > p { }",
            "div > #id { }",
            "#id > #id { }",
            "[attribute] > p { }",
            "div > [attribute] { }",
            "[attribute] > [src] { }",
            "div + p { }",
            ".class + p { }",
            "div + .class { }",
            ".class + .class { }",
            "#id + p { }",
            "div + #id { }",
            "#id + #id { }",
            "[attribute] + p { }",
            "div + [attribute] { }",
            "[attribute] + [src] { }",
            "div ~ p { }",
            ".class ~ p { }",
            "div ~ .class { }",
            ".class ~ .class { }",
            "#id ~ p { }",
            "div ~ #id { }",
            "#id ~ #id { }",
            "[attribute] ~ p { }",
            "div ~ [attribute] { }",
            "[attribute] ~ [src] { }",
            "[target] { }",
            "[target].class { }",
            "#id[target] { }",
            "#id.class[target] { }",
            "[target=_blank] { }",
            "[title~=flower] { }",
            "[lang|=en] { }",
            "[href^=https] { }",
            "[href$=.pdf] { }",
            "[href*=w3schools] { }",
            "a:active { }",
            "p::after { }",
            ":not(p) { }",
            "::selection { }",
            "a:hover .class { }",
            "a:hover #id { }",
            "a:hover [attribute] { }",
            "div#thing { }",
            "@media (min-width: 700px) { div#thing {} }",
            "div#thing, a { }",
            "a, div#thing { }",
            "div#thing a { }",
            "a div#thing { }",
            "div#thing > a { }",
            "a > div#thing { }",
            "div#thing + a { }",
            "a + div#thing { }",
            "div#thing ~ a { }",
            "a ~ div#thing { }",
            "div#thing:hover { }",
            "a:hover div#thing { }",
            "div#thing:nth-child(2n+1) { }",
            "div#thing::before { }",
        ];
        let fail = [
            warning_start("ul.list { }", "ul.list", "ul", (1, 1)),
            warning_start(
                "@media (min-width: 700px) { ul.list {} }",
                "ul.list",
                "ul",
                (1, 29),
            ),
            warning_start("ul.list, a { }", "ul.list", "ul", (1, 1)),
            warning_start("a, ul.list { }", "ul.list", "ul", (1, 4)),
            warning_start("ul.list a { }", "ul.list", "ul", (1, 1)),
            warning_start("a ul.list { }", "ul.list", "ul", (1, 3)),
            warning_start("ul.list > a { }", "ul.list", "ul", (1, 1)),
            warning_start("a > ul.list { }", "ul.list", "ul", (1, 5)),
            warning_start("ul.list + a { }", "ul.list", "ul", (1, 1)),
            warning_start("a + ul.list { }", "ul.list", "ul", (1, 5)),
            warning_start("ul.list ~ a { }", "ul.list", "ul", (1, 1)),
            warning_start("a ~ ul.list { }", "ul.list", "ul", (1, 5)),
            warning_start("ul.list:hover { }", "ul.list", "ul", (1, 1)),
            warning_start("a:hover ul.list { }", "ul.list", "ul", (1, 9)),
            warning_start("ul.list:nth-child(2n+1) { }", "ul.list", "ul", (1, 1)),
            warning_start("ul.list::before { }", "ul.list", "ul", (1, 1)),
            warning_start("a[href='place'] { }", "a[href='place']", "a", (1, 1)),
            warning_start(
                "@media (min-width: 700px) { a[href='place'] {} }",
                "a[href='place']",
                "a",
                (1, 29),
            ),
            warning_start("a[href='place'], a { }", "a[href='place']", "a", (1, 1)),
            warning_start("a, a[href='place'] { }", "a[href='place']", "a", (1, 4)),
            warning_start("a[href='place'] a { }", "a[href='place']", "a", (1, 1)),
            warning_start("a a[href='place'] { }", "a[href='place']", "a", (1, 3)),
            warning_start("a[href='place'] > a { }", "a[href='place']", "a", (1, 1)),
            warning_start("div > a[href='place'] { }", "a[href='place']", "a", (1, 7)),
            warning_start("a[href='place'] + a { }", "a[href='place']", "a", (1, 1)),
            warning_start("a + a[href='place'] { }", "a[href='place']", "a", (1, 5)),
            warning_start("a[href='place'] ~ a { }", "a[href='place']", "a", (1, 1)),
            warning_start("a ~ a[href='place'] { }", "a[href='place']", "a", (1, 5)),
            warning_start("a[href='place']:hover { }", "a[href='place']", "a", (1, 1)),
            warning_start(
                "div:hover a[href='place'] { }",
                "a[href='place']",
                "a",
                (1, 11),
            ),
            warning_start(
                "a[href='place']:nth-child(2n+1) { }",
                "a[href='place']",
                "a",
                (1, 1),
            ),
            warning_start(
                "a[href='place']::before { }",
                "a[href='place']",
                "a",
                (1, 1),
            ),
        ];
        Tester::new(RULE_NAME, json!([true, { "ignore": ["id"] }]), pass, fail).test();
    }

    #[test]
    fn ignore_class() {
        let pass = [
            ".class { }",
            ".foo.class { }",
            ".foo#id { }",
            ".class[target] { }",
            ".class#id[target] { }",
            "#id { }",
            "#id.class { }",
            "#id.class[target] { }",
            "* { }",
            "p { }",
            "div, p { }",
            ".class, p { }",
            "div, .class { }",
            ".class, .class { }",
            "#id, p { }",
            "div, #id { }",
            "#id, #id { }",
            "[attribute], p { }",
            "div, [attribute] { }",
            "[attribute], [src] { }",
            "div p { }",
            ".class p { }",
            "div .class { }",
            ".class .class { }",
            "#id p { }",
            "div #id { }",
            "#id #id { }",
            "[attribute] p { }",
            "div [attribute] { }",
            "[attribute] [src] { }",
            "div > p { }",
            ".class > p { }",
            "div > .class { }",
            ".class > .class { }",
            "#id > p { }",
            "div > #id { }",
            "#id > #id { }",
            "[attribute] > p { }",
            "div > [attribute] { }",
            "[attribute] > [src] { }",
            "div + p { }",
            ".class + p { }",
            "div + .class { }",
            ".class + .class { }",
            "#id + p { }",
            "div + #id { }",
            "#id + #id { }",
            "[attribute] + p { }",
            "div + [attribute] { }",
            "[attribute] + [src] { }",
            "div ~ p { }",
            ".class ~ p { }",
            "div ~ .class { }",
            ".class ~ .class { }",
            "#id ~ p { }",
            "div ~ #id { }",
            "#id ~ #id { }",
            "[attribute] ~ p { }",
            "div ~ [attribute] { }",
            "[attribute] ~ [src] { }",
            "[target] { }",
            "[target].class { }",
            "#id[target] { }",
            "#id.class[target] { }",
            "[target=_blank] { }",
            "[title~=flower] { }",
            "[lang|=en] { }",
            "[href^=https] { }",
            "[href$=.pdf] { }",
            "[href*=w3schools] { }",
            "a:active { }",
            "p::after { }",
            ":not(p) { }",
            "::selection { }",
            "a:hover .class { }",
            "a:hover #id { }",
            "a:hover [attribute] { }",
            "ul.list { }",
            "ul.list.class { }",
            "@media (min-width: 700px) { ul.list {} }",
            "ul.list, a { }",
            "a, ul.list { }",
            "ul.list a { }",
            "a ul.list { }",
            "ul.list > a { }",
            "a > ul.list { }",
            "ul.list + a { }",
            "a + ul.list { }",
            "ul.list ~ a { }",
            "a ~ ul.list { }",
            "ul.list:hover { }",
            "a:hover ul.list { }",
            "ul.list:nth-child(2n+1) { }",
            "ul.list::before { }",
        ];
        let fail = [
            warning_start("div#thing { }", "div#thing", "div", (1, 1)),
            warning_start("div.class#thing { }", "div.class#thing", "div", (1, 1)),
            warning_start(
                "@media (min-width: 700px) { div#thing {} }",
                "div#thing",
                "div",
                (1, 29),
            ),
            warning_start("div#thing, a { }", "div#thing", "div", (1, 1)),
            warning_start("a, div#thing { }", "div#thing", "div", (1, 4)),
            warning_start("div#thing a { }", "div#thing", "div", (1, 1)),
            warning_start("a div#thing { }", "div#thing", "div", (1, 3)),
            warning_start("div#thing > a { }", "div#thing", "div", (1, 1)),
            warning_start("a > div#thing { }", "div#thing", "div", (1, 5)),
            warning_start("div#thing + a { }", "div#thing", "div", (1, 1)),
            warning_start("a + div#thing { }", "div#thing", "div", (1, 5)),
            warning_start("div#thing ~ a { }", "div#thing", "div", (1, 1)),
            warning_start("a ~ div#thing { }", "div#thing", "div", (1, 5)),
            warning_start("div#thing:hover { }", "div#thing", "div", (1, 1)),
            warning_start("a:hover div#thing { }", "div#thing", "div", (1, 9)),
            warning_start("div#thing:nth-child(2n+1) { }", "div#thing", "div", (1, 1)),
            warning_start("div#thing::before { }", "div#thing", "div", (1, 1)),
            warning_start("a[href='place'] { }", "a[href='place']", "a", (1, 1)),
            warning_start(
                "a.class[data='place'] { }",
                "a.class[data='place']",
                "a",
                (1, 1),
            ),
            warning_start(
                "@media (min-width: 700px) { a[href='place'] {} }",
                "a[href='place']",
                "a",
                (1, 29),
            ),
            warning_start("a[href='place'], a { }", "a[href='place']", "a", (1, 1)),
            warning_start("a, a[href='place'] { }", "a[href='place']", "a", (1, 4)),
            warning_start("a[href='place'] a { }", "a[href='place']", "a", (1, 1)),
            warning_start("a a[href='place'] { }", "a[href='place']", "a", (1, 3)),
            warning_start("a[href='place'] > a { }", "a[href='place']", "a", (1, 1)),
            warning_start("div > a[href='place'] { }", "a[href='place']", "a", (1, 7)),
            warning_start("a[href='place'] + a { }", "a[href='place']", "a", (1, 1)),
            warning_start("a + a[href='place'] { }", "a[href='place']", "a", (1, 5)),
            warning_start("a[href='place'] ~ a { }", "a[href='place']", "a", (1, 1)),
            warning_start("a ~ a[href='place'] { }", "a[href='place']", "a", (1, 5)),
            warning_start("a[href='place']:hover { }", "a[href='place']", "a", (1, 1)),
            warning_start(
                "div:hover a[href='place'] { }",
                "a[href='place']",
                "a",
                (1, 11),
            ),
            warning_start(
                "a[href='place']:nth-child(2n+1) { }",
                "a[href='place']",
                "a",
                (1, 1),
            ),
            warning_start(
                "a[href='place']::before { }",
                "a[href='place']",
                "a",
                (1, 1),
            ),
        ];
        Tester::new(
            RULE_NAME,
            json!([true, { "ignore": ["class"] }]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn ignore_attribute() {
        let pass = [
            ".class { }",
            ".foo.class { }",
            ".foo#id { }",
            ".class[target] { }",
            ".class#id[target] { }",
            "#id { }",
            "#id.class { }",
            "#id.class[target] { }",
            "* { }",
            "p { }",
            "div, p { }",
            ".class, p { }",
            "div, .class { }",
            ".class, .class { }",
            "#id, p { }",
            "div, #id { }",
            "#id, #id { }",
            "[attribute], p { }",
            "div, [attribute] { }",
            "[attribute], [src] { }",
            "div p { }",
            ".class p { }",
            "div .class { }",
            ".class .class { }",
            "#id p { }",
            "div #id { }",
            "#id #id { }",
            "[attribute] p { }",
            "div [attribute] { }",
            "[attribute] [src] { }",
            "div > p { }",
            ".class > p { }",
            "div > .class { }",
            ".class > .class { }",
            "#id > p { }",
            "div > #id { }",
            "#id > #id { }",
            "[attribute] > p { }",
            "div > [attribute] { }",
            "[attribute] > [src] { }",
            "div + p { }",
            ".class + p { }",
            "div + .class { }",
            ".class + .class { }",
            "#id + p { }",
            "div + #id { }",
            "#id + #id { }",
            "[attribute] + p { }",
            "div + [attribute] { }",
            "[attribute] + [src] { }",
            "div ~ p { }",
            ".class ~ p { }",
            "div ~ .class { }",
            ".class ~ .class { }",
            "#id ~ p { }",
            "div ~ #id { }",
            "#id ~ #id { }",
            "[attribute] ~ p { }",
            "div ~ [attribute] { }",
            "[attribute] ~ [src] { }",
            "[target] { }",
            "[target].class { }",
            "#id[target] { }",
            "#id.class[target] { }",
            "[target=_blank] { }",
            "[title~=flower] { }",
            "[lang|=en] { }",
            "[href^=https] { }",
            "[href$=.pdf] { }",
            "[href*=w3schools] { }",
            "a:active { }",
            "p::after { }",
            ":not(p) { }",
            "::selection { }",
            "a:hover .class { }",
            "a:hover #id { }",
            "a:hover [attribute] { }",
            "a[href='place'] { }",
            "a[href='place'][data='place'] { }",
            "a[target][data='place'] { }",
            "@media (min-width: 700px) { a[href='place'] {} }",
            "a[href='place'], a { }",
            "a, a[href='place'] { }",
            "a[href='place'] a { }",
            "a a[href='place'] { }",
            "a[href='place'] > a { }",
            "div > a[href='place'] { }",
            "a[href='place'] + a { }",
            "a + a[href='place'] { }",
            "a[href='place'] ~ a { }",
            "a ~ a[href='place'] { }",
            "a[href='place']:hover { }",
            "div:hover a[href='place'] { }",
            "a[href='place']:nth-child(2n+1) { }",
            "a[href='place']::before { }",
        ];
        let fail = [
            warning_start("div#thing { }", "div#thing", "div", (1, 1)),
            warning_start("div[target]#thing { }", "div[target]#thing", "div", (1, 1)),
            warning_start(
                "div[target=_blank]#thing { }",
                "div[target=_blank]#thing",
                "div",
                (1, 1),
            ),
            warning_start(
                "@media (min-width: 700px) { div#thing {} }",
                "div#thing",
                "div",
                (1, 29),
            ),
            warning_start("div#thing, a { }", "div#thing", "div", (1, 1)),
            warning_start("a, div#thing { }", "div#thing", "div", (1, 4)),
            warning_start("div#thing a { }", "div#thing", "div", (1, 1)),
            warning_start("a div#thing { }", "div#thing", "div", (1, 3)),
            warning_start("div#thing > a { }", "div#thing", "div", (1, 1)),
            warning_start("a > div#thing { }", "div#thing", "div", (1, 5)),
            warning_start("div#thing + a { }", "div#thing", "div", (1, 1)),
            warning_start("a + div#thing { }", "div#thing", "div", (1, 5)),
            warning_start("div#thing ~ a { }", "div#thing", "div", (1, 1)),
            warning_start("a ~ div#thing { }", "div#thing", "div", (1, 5)),
            warning_start("div#thing:hover { }", "div#thing", "div", (1, 1)),
            warning_start("a:hover div#thing { }", "div#thing", "div", (1, 9)),
            warning_start("div#thing:nth-child(2n+1) { }", "div#thing", "div", (1, 1)),
            warning_start("div#thing::before { }", "div#thing", "div", (1, 1)),
            warning_start("ul.list { }", "ul.list", "ul", (1, 1)),
            warning_start("ul[target].class { }", "ul[target].class", "ul", (1, 1)),
            warning_start(
                "ul[target=_blank].class { }",
                "ul[target=_blank].class",
                "ul",
                (1, 1),
            ),
            warning_start(
                "@media (min-width: 700px) { ul.list {} }",
                "ul.list",
                "ul",
                (1, 29),
            ),
            warning_start("ul.list, a { }", "ul.list", "ul", (1, 1)),
            warning_start("a, ul.list { }", "ul.list", "ul", (1, 4)),
            warning_start("ul.list a { }", "ul.list", "ul", (1, 1)),
            warning_start("a ul.list { }", "ul.list", "ul", (1, 3)),
            warning_start("ul.list > a { }", "ul.list", "ul", (1, 1)),
            warning_start("a > ul.list { }", "ul.list", "ul", (1, 5)),
            warning_start("ul.list + a { }", "ul.list", "ul", (1, 1)),
            warning_start("a + ul.list { }", "ul.list", "ul", (1, 5)),
            warning_start("ul.list ~ a { }", "ul.list", "ul", (1, 1)),
            warning_start("a ~ ul.list { }", "ul.list", "ul", (1, 5)),
            warning_start("ul.list:hover { }", "ul.list", "ul", (1, 1)),
            warning_start("a:hover ul.list { }", "ul.list", "ul", (1, 9)),
            warning_start("ul.list:nth-child(2n+1) { }", "ul.list", "ul", (1, 1)),
            warning_start("ul.list::before { }", "ul.list", "ul", (1, 1)),
        ];
        Tester::new(
            RULE_NAME,
            json!([true, { "ignore": ["attribute"] }]),
            pass,
            fail,
        )
        .test();
    }

    #[test]
    fn less_syntax() {
        let pass = [
            "[target] { &[attribute] {} }",
            "[target] { &.class {} }",
            "[target] { &#id {} }",
            ".class { &[attribute] {} }",
            ".class { &.class-two {} }",
            ".class { &#id {} }",
            "#id { &[attribute] {} }",
            "#id { &.class-two {} }",
            ".some-class:extend(a) {}",
            "a@{variable}:extend(.bucket) {}",
        ];
        let fail = [
            warning("a { &[attribute] {} }", "a[attribute]", "a", (1, 5, 1, 17)),
            warning("a { &.class {} }", "a.class", "a", (1, 5, 1, 12)),
            warning("a { &#id {} }", "a#id", "a", (1, 5, 1, 9)),
            warning(
                "div a { &[attribute] {} }",
                "[attribute]:is(div a)",
                "a",
                (1, 9, 1, 21),
            ),
            warning(
                "div a { &.class {} }",
                ".class:is(div a)",
                "a",
                (1, 9, 1, 16),
            ),
            warning("div a { &#id {} }", "#id:is(div a)", "a", (1, 9, 1, 13)),
            warning(
                "div { & > a { &[attribute] {} } }",
                "[attribute]:is(div > a)",
                "a",
                (1, 15, 1, 27),
            ),
            warning(
                "div { & > a { &.class {} } }",
                ".class:is(div > a)",
                "a",
                (1, 15, 1, 22),
            ),
            warning(
                "div { & > a { &#id {} } }",
                "#id:is(div > a)",
                "a",
                (1, 15, 1, 19),
            ),
        ];
        Tester::new(RULE_NAME, json!(true), pass, fail)
            .with_custom_syntax("postcss-less")
            .test();
    }

    #[test]
    fn scss_syntax() {
        let pass = [
            "[target] { &[attribute] {} }",
            "[target] { &.class {} }",
            "[target] { &#id {} }",
            ".class { &[attribute] {} }",
            ".class { &.class-two {} }",
            ".class { &#id {} }",
            "#id { &[attribute] {} }",
            "#id { &.class-two {} }",
            "a#{$selector}.class { }",
            "#{$selector}.class { }",
            "a.class#{$selector}.class { }",
            "%foo { &.bar {} }",
            ".foo { &--bar {} }",
        ];
        let fail = [
            warning("a { &[attribute] {} }", "a[attribute]", "a", (1, 5, 1, 17)),
            warning("a { &.class {} }", "a.class", "a", (1, 5, 1, 12)),
            warning("a { &#id {} }", "a#id", "a", (1, 5, 1, 9)),
            warning(
                "div a { &[attribute] {} }",
                "[attribute]:is(div a)",
                "a",
                (1, 9, 1, 21),
            ),
            warning(
                "div a { &.class {} }",
                ".class:is(div a)",
                "a",
                (1, 9, 1, 16),
            ),
            warning("div a { &#id {} }", "#id:is(div a)", "a", (1, 9, 1, 13)),
            warning(
                "div { & > a { &[attribute] {} } }",
                "[attribute]:is(div > a)",
                "a",
                (1, 15, 1, 27),
            ),
            warning(
                "div { & > a { &.class {} } }",
                ".class:is(div > a)",
                "a",
                (1, 15, 1, 22),
            ),
            warning(
                "div { & > a { &#id {} } }",
                "#id:is(div > a)",
                "a",
                (1, 15, 1, 19),
            ),
            warning(
                "div {\n\tdiv {\n\t\ta#id {}\n\t}\n}",
                "a#id",
                "a",
                (3, 3, 3, 7),
            ),
        ];
        Tester::new(RULE_NAME, json!(true), pass, fail)
            .with_custom_syntax("postcss-scss")
            .test();
    }

    #[test]
    fn less_conditional_rule_is_checked() {
        Tester::new(
            RULE_NAME,
            json!(true),
            Vec::<&str>::new(),
            [warning(
                "a.b when (@mode = huge) {}",
                "a.b",
                "a",
                (1, 1, 1, 2),
            )],
        )
        .with_custom_syntax("postcss-less")
        .test();
    }

    #[test]
    fn scope_at_rule_counts_as_enclosing_rule() {
        Tester::new(
            RULE_NAME,
            json!(true),
            Vec::<&str>::new(),
            [warning(
                "@scope (.a) { div#x {} }",
                "div#x",
                "div",
                (1, 15, 1, 20),
            )],
        )
        .test();
    }
}
