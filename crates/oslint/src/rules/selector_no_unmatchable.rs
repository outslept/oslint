use super::selector_no_qualifying_type::resolve_nested_selectors;
use crate::{
    context::{AstParent, LintContext},
    rules::Rule,
    utils::{
        ELEMENT_REPRESENTING_PSEUDO_ELEMENTS, HTML_TYPE_SELECTORS,
        LEVEL_ONE_AND_TWO_PSEUDO_ELEMENTS, TREE_STRUCTURAL_PSEUDO_CLASSES, ident_name,
        in_set_ignore_case, is_standard_syntax_rule, normalize_combinator, normalize_pseudo_name,
        strip_comments, trim_subslice,
    },
};
use oxc_css_parser::{
    Allocator, ParserBuilder, Span,
    ast::{
        ComplexSelector, ComplexSelectorChild, CompoundSelector, InterpolableIdent,
        PseudoClassSelector, PseudoClassSelectorArgKind, PseudoElementSelector,
        PseudoElementSelectorArgKind, QualifiedRule, SelectorList, SimpleSelector, TypeSelector,
    },
};

crate::define_stx_lint! {
    /// Reports selector combinations that cannot match an element or pseudo-element.
    ///
    /// Set to `true`. Checks known incompatible selectors, including after resolving
    /// nesting. It does not determine whether a selector matches a particular document
    /// and does not fix violations.
    ///
    /// Example: `:is(::before) {}` cannot match because `:is()` cannot represent pseudo-elements.
    "selector-no-unmatchable", correctness;
    pub struct SelectorNoUnmatchable;
}

fn text(source: &str, span: Span) -> &str {
    &source[span.start as usize..span.end as usize]
}

fn pseudo_class_value<'a>(source: &'a str, pseudo: &PseudoClassSelector<'_>) -> &'a str {
    text(
        source,
        Span {
            start: pseudo.span.start,
            end: pseudo.name.span().end,
        },
    )
}

fn is_pseudo_element(node: &SimpleSelector<'_>) -> bool {
    match node {
        SimpleSelector::PseudoElement(_) => true,
        SimpleSelector::PseudoClass(pseudo) => ident_name(&pseudo.name).is_some_and(|name| {
            in_set_ignore_case(
                LEVEL_ONE_AND_TWO_PSEUDO_ELEMENTS,
                &normalize_pseudo_name(name),
            )
        }),
        _ => false,
    }
}

fn pseudo_element_name(node: &SimpleSelector<'_>) -> Option<String> {
    match node {
        SimpleSelector::PseudoElement(pseudo) => {
            ident_name(&pseudo.name).map(normalize_pseudo_name)
        }
        SimpleSelector::PseudoClass(pseudo) => ident_name(&pseudo.name)
            .map(normalize_pseudo_name)
            .filter(|name| in_set_ignore_case(LEVEL_ONE_AND_TWO_PSEUDO_ELEMENTS, name)),
        _ => None,
    }
}

fn is_forgiving_pseudo_class(name: &str) -> bool {
    matches!(name, "is" | "where")
}

fn is_matches_like_pseudo_class(name: &str) -> bool {
    matches!(name, "is" | "where" | "matches" | "any")
}

fn is_negation_or_relational_pseudo_class(name: &str) -> bool {
    matches!(name, "has" | "not")
}

fn applicable_elements(name: &str) -> &'static [&'static str] {
    match name {
        "any-link" | "link" | "visited" => &["a", "area"],
        "autofill" | "optional" | "required" => &["input", "select", "textarea"],
        "checked" => &["input", "option"],
        "default" => &["button", "input", "option"],
        "disabled" | "enabled" => &[
            "button", "fieldset", "input", "optgroup", "option", "select", "textarea",
        ],
        "in-range" | "out-of-range" => &["input"],
        "invalid" | "user-invalid" | "user-valid" | "valid" => {
            &["button", "fieldset", "form", "input", "select", "textarea"]
        }
        "placeholder-shown" => &["input", "textarea"],
        _ => &[],
    }
}

fn html_type_selector_name<'a>(node: &'a SimpleSelector<'a>) -> Option<(&'a str, &'a str)> {
    let SimpleSelector::Type(TypeSelector::TagName(tag)) = node else {
        return None;
    };
    if tag.name.prefix.is_some() {
        return None;
    }
    let InterpolableIdent::Literal(lit) = &tag.name.name else {
        return None;
    };
    if lit.name.starts_with('%') || !in_set_ignore_case(HTML_TYPE_SELECTORS, lit.name) {
        return None;
    }
    Some((lit.name, lit.raw))
}

fn is_feature_selector(node: &SimpleSelector<'_>) -> bool {
    match node {
        SimpleSelector::Type(TypeSelector::TagName(tag)) => {
            matches!(&tag.name.name, InterpolableIdent::Literal(lit) if !lit.name.starts_with('%'))
        }
        SimpleSelector::Class(_) | SimpleSelector::Id(_) | SimpleSelector::Attribute(_) => true,
        _ => false,
    }
}

fn find_compound_feature_sibling<'a>(
    nodes: &'a [SimpleSelector<'a>],
    index: usize,
) -> Option<&'a SimpleSelector<'a>> {
    nodes[..index]
        .iter()
        .rev()
        .find(|node| is_feature_selector(node))
        .or_else(|| {
            nodes[index + 1..]
                .iter()
                .take_while(|node| !is_pseudo_element(node))
                .find(|node| is_feature_selector(node))
        })
}

fn contains_host_pseudo_class(slotted: &PseudoElementSelector<'_>) -> bool {
    let Some(arg) = &slotted.arg else {
        return false;
    };
    let PseudoElementSelectorArgKind::CompoundSelectorList(list) = &arg.kind else {
        return false;
    };
    list.selectors.iter().any(|compound| {
        compound.children.iter().any(|node| {
            matches!(
                node,
                SimpleSelector::PseudoClass(pseudo)
                    if ident_name(&pseudo.name)
                        .is_some_and(|name| normalize_pseudo_name(name) == "host")
            )
        })
    })
}

/// Checks `selector` and (when `nested`) `resolved_selectors` for pseudo-elements
/// inside `:is()`, `:where()`, or represented by `&`.
fn check_unrepresentable_pseudo_elements(
    selector: &ComplexSelector<'_>,
    resolved_selectors: Option<&[ComplexSelector<'_>]>,
    nested: bool,
) -> Option<String> {
    let mut ancestors = Vec::new();
    if let Some(reason) = find_unrepresentable_in_complex(selector, &mut ancestors) {
        return Some(reason);
    }
    if !nested {
        return None;
    }
    resolved_selectors.and_then(find_unrepresentable_nesting_selector)
}

fn find_unrepresentable_in_complex(
    selector: &ComplexSelector<'_>,
    ancestors: &mut Vec<String>,
) -> Option<String> {
    for child in &selector.children {
        if let ComplexSelectorChild::CompoundSelector(compound) = child
            && let Some(reason) = find_unrepresentable_in_compound(compound, ancestors)
        {
            return Some(reason);
        }
    }
    None
}

fn find_unrepresentable_in_compound(
    compound: &CompoundSelector<'_>,
    ancestors: &mut Vec<String>,
) -> Option<String> {
    for node in &compound.children {
        if is_pseudo_element(node)
            && !ancestors
                .iter()
                .any(|name| is_negation_or_relational_pseudo_class(name))
            && let Some(nearest) = ancestors.last()
            && is_forgiving_pseudo_class(nearest)
        {
            return Some(format!(
                "pseudo-elements cannot be represented by \":{nearest}()\""
            ));
        }
        if let SimpleSelector::PseudoClass(pseudo) = node
            && let Some(name) = ident_name(&pseudo.name)
        {
            let norm = normalize_pseudo_name(name);
            ancestors.push(norm);
            let res = find_unrepresentable_in_pseudo_arg(pseudo, ancestors);
            ancestors.pop();
            if res.is_some() {
                return res;
            }
        }
    }
    None
}

fn find_unrepresentable_in_pseudo_arg(
    pseudo: &PseudoClassSelector<'_>,
    ancestors: &mut Vec<String>,
) -> Option<String> {
    let arg = pseudo.arg.as_ref()?;
    match &arg.kind {
        PseudoClassSelectorArgKind::SelectorList(list) => list
            .selectors
            .iter()
            .find_map(|sel| find_unrepresentable_in_complex(sel, ancestors)),
        PseudoClassSelectorArgKind::RelativeSelectorList(list) => list
            .selectors
            .iter()
            .find_map(|rel| find_unrepresentable_in_complex(&rel.complex_selector, ancestors)),
        PseudoClassSelectorArgKind::CompoundSelectorList(list) => list
            .selectors
            .iter()
            .find_map(|comp| find_unrepresentable_in_compound(comp, ancestors)),
        _ => None,
    }
}

fn find_unrepresentable_nesting_selector(selectors: &[ComplexSelector<'_>]) -> Option<String> {
    let mut ancestors = Vec::new();
    selectors
        .iter()
        .find_map(|sel| find_unrepresentable_nesting_in_complex(sel, &mut ancestors))
}

fn find_unrepresentable_nesting_in_complex(
    selector: &ComplexSelector<'_>,
    ancestors: &mut Vec<String>,
) -> Option<String> {
    for child in &selector.children {
        if let ComplexSelectorChild::CompoundSelector(compound) = child
            && let Some(reason) = find_unrepresentable_nesting_in_compound(compound, ancestors)
        {
            return Some(reason);
        }
    }
    None
}

fn find_unrepresentable_nesting_in_compound(
    compound: &CompoundSelector<'_>,
    ancestors: &mut Vec<String>,
) -> Option<String> {
    for node in &compound.children {
        let SimpleSelector::PseudoClass(pseudo) = node else {
            continue;
        };
        let Some(name) = ident_name(&pseudo.name) else {
            continue;
        };
        let norm = normalize_pseudo_name(name);
        if is_forgiving_pseudo_class(&norm)
            && !ancestors
                .iter()
                .any(|a| is_negation_or_relational_pseudo_class(a))
            && let Some(arg) = &pseudo.arg
            && let PseudoClassSelectorArgKind::SelectorList(list) = &arg.kind
            && list.selectors.iter().any(|member| {
                member.children.iter().any(|child| {
                    matches!(
                        child,
                        ComplexSelectorChild::CompoundSelector(comp)
                            if comp.children.iter().any(is_pseudo_element)
                    )
                })
            })
        {
            return Some("\"&\" cannot represent pseudo-elements".into());
        }
        ancestors.push(norm);
        let res = match pseudo.arg.as_ref().map(|a| &a.kind) {
            Some(PseudoClassSelectorArgKind::SelectorList(list)) => list
                .selectors
                .iter()
                .find_map(|sel| find_unrepresentable_nesting_in_complex(sel, ancestors)),
            Some(PseudoClassSelectorArgKind::RelativeSelectorList(list)) => {
                list.selectors.iter().find_map(|rel| {
                    find_unrepresentable_nesting_in_complex(&rel.complex_selector, ancestors)
                })
            }
            Some(PseudoClassSelectorArgKind::CompoundSelectorList(list)) => list
                .selectors
                .iter()
                .find_map(|comp| find_unrepresentable_nesting_in_compound(comp, ancestors)),
            _ => None,
        };
        ancestors.pop();
        if res.is_some() {
            return res;
        }
    }
    None
}

/// Checks shadow-DOM constraints on `:host` and `::slotted()`.
fn check_shadow(source: &str, selectors: &[ComplexSelector<'_>]) -> Option<String> {
    let mut ancestors = Vec::new();
    for selector in selectors {
        match check_shadow_in_complex(source, selector, false, &mut ancestors) {
            ShadowWalk::Found(reason) => return Some(reason),
            ShadowWalk::Stop => return None,
            ShadowWalk::Continue => {}
        }
    }
    None
}

enum ShadowWalk {
    Continue,
    Stop,
    Found(String),
}

fn check_shadow_in_complex(
    source: &str,
    selector: &ComplexSelector<'_>,
    has_leading_combinator: bool,
    ancestors: &mut Vec<String>,
) -> ShadowWalk {
    let mut after_combinator = has_leading_combinator;
    for child in &selector.children {
        match child {
            ComplexSelectorChild::Combinator(_) => after_combinator = true,
            ComplexSelectorChild::CompoundSelector(compound) => {
                match check_shadow_in_compound(source, compound, after_combinator, ancestors) {
                    ShadowWalk::Continue => {}
                    other => return other,
                }
            }
        }
    }
    ShadowWalk::Continue
}

fn check_shadow_in_compound(
    source: &str,
    compound: &CompoundSelector<'_>,
    after_combinator: bool,
    ancestors: &mut Vec<String>,
) -> ShadowWalk {
    for (i, node) in compound.children.iter().enumerate() {
        if let SimpleSelector::PseudoElement(pseudo) = node
            && pseudo_element_name(node).as_deref() == Some("slotted")
        {
            if contains_host_pseudo_class(pseudo) {
                return ShadowWalk::Found("slotted elements are never the shadow host".into());
            }
            return ShadowWalk::Stop;
        }
        if let SimpleSelector::PseudoClass(pseudo) = node
            && let Some(name) = ident_name(&pseudo.name)
        {
            let norm = normalize_pseudo_name(name);
            if norm == "host"
                && !ancestors
                    .iter()
                    .any(|a| is_negation_or_relational_pseudo_class(a))
            {
                if after_combinator {
                    return ShadowWalk::Found(
                        "the shadow host has no ancestors or siblings in its shadow tree".into(),
                    );
                }
                if let Some(feature) = find_compound_feature_sibling(&compound.children, i) {
                    return ShadowWalk::Found(format!(
                        "\"{}\" never matches the shadow host",
                        text(source, feature.span()).trim()
                    ));
                }
            }
            if let Some(arg) = &pseudo.arg {
                ancestors.push(norm);
                let walk = match &arg.kind {
                    PseudoClassSelectorArgKind::SelectorList(list) => {
                        let mut res = ShadowWalk::Continue;
                        for sel in &list.selectors {
                            res = check_shadow_in_complex(source, sel, false, ancestors);
                            if !matches!(res, ShadowWalk::Continue) {
                                break;
                            }
                        }
                        res
                    }
                    PseudoClassSelectorArgKind::RelativeSelectorList(list) => {
                        let mut res = ShadowWalk::Continue;
                        for rel in &list.selectors {
                            res = check_shadow_in_complex(
                                source,
                                &rel.complex_selector,
                                rel.combinator.is_some(),
                                ancestors,
                            );
                            if !matches!(res, ShadowWalk::Continue) {
                                break;
                            }
                        }
                        res
                    }
                    PseudoClassSelectorArgKind::CompoundSelectorList(list) => {
                        let mut res = ShadowWalk::Continue;
                        for comp in &list.selectors {
                            res = check_shadow_in_compound(source, comp, false, ancestors);
                            if !matches!(res, ShadowWalk::Continue) {
                                break;
                            }
                        }
                        res
                    }
                    _ => ShadowWalk::Continue,
                };
                ancestors.pop();
                if !matches!(walk, ShadowWalk::Continue) {
                    return walk;
                }
            }
        }
    }
    ShadowWalk::Continue
}

/// Checks that tree-structural pseudo-classes are not applied to non-element-representing pseudo-elements.
fn check_pseudo_classing_pseudo_elements<'a>(
    source: &str,
    compounds: &[Vec<&'a SimpleSelector<'a>>],
) -> Option<String> {
    for compound_nodes in compounds {
        let Some(&first_node) = compound_nodes.first() else {
            continue;
        };
        let Some(pe_name) = pseudo_element_name(first_node) else {
            continue;
        };
        if in_set_ignore_case(ELEMENT_REPRESENTING_PSEUDO_ELEMENTS, &pe_name) {
            continue;
        }
        for &node in &compound_nodes[1..] {
            if let SimpleSelector::PseudoClass(pseudo) = node
                && let Some(name) = ident_name(&pseudo.name)
                && in_set_ignore_case(TREE_STRUCTURAL_PSEUDO_CLASSES, &normalize_pseudo_name(name))
            {
                let value = pseudo_class_value(source, pseudo);
                return Some(format!("\"{value}\" never matches pseudo-elements"));
            }
        }
    }
    None
}

/// Checks that element-restricted pseudo-classes are only combined with compatible HTML elements and pseudo-classes.
fn check_applicable_elements<'a>(
    source: &str,
    compounds: &[Vec<&'a SimpleSelector<'a>>],
) -> Option<String> {
    for compound_nodes in compounds {
        let Some(&first_node) = compound_nodes.first() else {
            continue;
        };
        if is_pseudo_element(first_node) {
            continue;
        }
        let mut applicable_pseudos = Vec::new();
        for &node in compound_nodes {
            if let SimpleSelector::PseudoClass(pseudo) = node
                && !is_pseudo_element(node)
                && let Some(name) = ident_name(&pseudo.name)
            {
                let elements = applicable_elements(&normalize_pseudo_name(name));
                if !elements.is_empty() {
                    applicable_pseudos.push((pseudo_class_value(source, pseudo), elements));
                }
            }
        }
        if applicable_pseudos.is_empty() {
            continue;
        }
        if let Some((tag_name, tag_raw)) = compound_nodes
            .iter()
            .find(|node| matches!(node, SimpleSelector::Type(TypeSelector::TagName(_))))
            .and_then(|node| html_type_selector_name(node))
        {
            for &(pseudo_value, elements) in &applicable_pseudos {
                if !in_set_ignore_case(elements, tag_name) {
                    return Some(format!(
                        "\"{pseudo_value}\" never matches \"{tag_raw}\" elements"
                    ));
                }
            }
        }
        for (i, &(first_value, first_elements)) in applicable_pseudos.iter().enumerate() {
            for &(second_value, second_elements) in &applicable_pseudos[i + 1..] {
                if !first_elements.iter().any(|el| second_elements.contains(el)) {
                    return Some(format!(
                        "\"{first_value}\" and \"{second_value}\" never match the same element"
                    ));
                }
            }
        }
    }
    None
}

/// Rust port of Stylelint's `groupByCompoundSelectors(selector, { groupNegationArguments: false })`.
fn group_by_compound_selectors<'a>(
    selectors: &'a [ComplexSelector<'a>],
) -> Vec<Vec<&'a SimpleSelector<'a>>> {
    let mut compounds = Vec::new();
    for selector in selectors {
        let tail = group_complex_selector(selector, &mut compounds);
        compounds.extend(tail.into_iter().filter(|branch| !branch.is_empty()));
    }
    compounds
}

fn group_complex_selector<'a>(
    selector: &'a ComplexSelector<'a>,
    out: &mut Vec<Vec<&'a SimpleSelector<'a>>>,
) -> Vec<Vec<&'a SimpleSelector<'a>>> {
    let mut current_branches: Vec<Vec<&'a SimpleSelector<'a>>> = vec![Vec::new()];
    let mut pending_inner: Vec<Vec<&'a SimpleSelector<'a>>> = Vec::new();

    for child in &selector.children {
        match child {
            ComplexSelectorChild::Combinator(_) => {
                out.extend(
                    current_branches
                        .into_iter()
                        .filter(|branch| !branch.is_empty()),
                );
                out.append(&mut pending_inner);
                current_branches = vec![Vec::new()];
            }
            ComplexSelectorChild::CompoundSelector(compound) => {
                group_compound_selector(compound, &mut current_branches, &mut pending_inner, out);
            }
        }
    }

    out.extend(
        current_branches
            .into_iter()
            .filter(|branch| !branch.is_empty()),
    );
    out.append(&mut pending_inner);
    Vec::new()
}

fn group_complex_selector_for_branching<'a>(
    selector: &'a ComplexSelector<'a>,
    out: &mut Vec<Vec<&'a SimpleSelector<'a>>>,
) -> Vec<Vec<&'a SimpleSelector<'a>>> {
    let mut current_branches: Vec<Vec<&'a SimpleSelector<'a>>> = vec![Vec::new()];
    let mut pending_inner: Vec<Vec<&'a SimpleSelector<'a>>> = Vec::new();

    for child in &selector.children {
        match child {
            ComplexSelectorChild::Combinator(_) => {
                out.extend(
                    current_branches
                        .into_iter()
                        .filter(|branch| !branch.is_empty()),
                );
                out.append(&mut pending_inner);
                current_branches = vec![Vec::new()];
            }
            ComplexSelectorChild::CompoundSelector(compound) => {
                group_compound_selector(compound, &mut current_branches, &mut pending_inner, out);
            }
        }
    }

    out.append(&mut pending_inner);
    current_branches
        .into_iter()
        .filter(|branch| !branch.is_empty())
        .collect()
}

fn group_compound_selector<'a>(
    compound: &'a CompoundSelector<'a>,
    current_branches: &mut Vec<Vec<&'a SimpleSelector<'a>>>,
    pending_inner: &mut Vec<Vec<&'a SimpleSelector<'a>>>,
    out: &mut Vec<Vec<&'a SimpleSelector<'a>>>,
) {
    for node in &compound.children {
        if is_pseudo_element(node) {
            out.extend(
                std::mem::take(current_branches)
                    .into_iter()
                    .filter(|branch| !branch.is_empty()),
            );
            out.append(pending_inner);
            *current_branches = vec![vec![node]];
            if let SimpleSelector::PseudoElement(pe) = node
                && let Some(arg) = &pe.arg
                && let PseudoElementSelectorArgKind::CompoundSelectorList(list) = &arg.kind
            {
                for inner_comp in &list.selectors {
                    let mut inner_branches = vec![Vec::new()];
                    let mut inner_pending = Vec::new();
                    group_compound_selector(
                        inner_comp,
                        &mut inner_branches,
                        &mut inner_pending,
                        pending_inner,
                    );
                    pending_inner.extend(
                        inner_branches
                            .into_iter()
                            .filter(|branch| !branch.is_empty()),
                    );
                    pending_inner.append(&mut inner_pending);
                }
            }
            continue;
        }

        if let SimpleSelector::PseudoClass(pseudo) = node
            && let Some(name) = ident_name(&pseudo.name)
        {
            let norm = normalize_pseudo_name(name);
            if norm == "not" {
                for branch in current_branches.iter_mut() {
                    branch.push(node);
                }
                continue;
            }
            if is_matches_like_pseudo_class(&norm)
                && let Some(arg) = &pseudo.arg
                && let PseudoClassSelectorArgKind::SelectorList(list) = &arg.kind
                && !list.selectors.is_empty()
            {
                let mut arg_tails = Vec::new();
                for inner_sel in &list.selectors {
                    let tails = group_complex_selector_for_branching(inner_sel, out);
                    arg_tails.extend(tails);
                }
                if !arg_tails.is_empty() {
                    let prev_branches = std::mem::take(current_branches);
                    let mut combined = Vec::with_capacity(prev_branches.len() * arg_tails.len());
                    for prefix in &prev_branches {
                        for suffix in &arg_tails {
                            if suffix.first().is_some_and(|first| is_pseudo_element(first))
                                && !prefix.is_empty()
                            {
                                out.push(prefix.clone());
                                combined.push(suffix.clone());
                            } else {
                                let mut merged = Vec::with_capacity(prefix.len() + suffix.len());
                                merged.extend_from_slice(prefix);
                                merged.extend_from_slice(suffix);
                                combined.push(merged);
                            }
                        }
                    }
                    *current_branches = combined;
                    continue;
                }
            }

            for branch in current_branches.iter_mut() {
                branch.push(node);
            }
            if let Some(arg) = &pseudo.arg {
                match &arg.kind {
                    PseudoClassSelectorArgKind::SelectorList(list) => {
                        for inner_sel in &list.selectors {
                            group_complex_selector(inner_sel, pending_inner);
                        }
                    }
                    PseudoClassSelectorArgKind::RelativeSelectorList(list) => {
                        for rel in &list.selectors {
                            group_complex_selector(&rel.complex_selector, pending_inner);
                        }
                    }
                    PseudoClassSelectorArgKind::CompoundSelectorList(list) => {
                        for inner_comp in &list.selectors {
                            let mut inner_branches = vec![Vec::new()];
                            let mut inner_pending = Vec::new();
                            group_compound_selector(
                                inner_comp,
                                &mut inner_branches,
                                &mut inner_pending,
                                pending_inner,
                            );
                            pending_inner.extend(
                                inner_branches
                                    .into_iter()
                                    .filter(|branch| !branch.is_empty()),
                            );
                            pending_inner.append(&mut inner_pending);
                        }
                    }
                    _ => {}
                }
            }
            continue;
        }

        for branch in current_branches.iter_mut() {
            branch.push(node);
        }
    }
}

impl Rule for SelectorNoUnmatchable {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn check_qualified_rule<'a>(&self, rule: &'a QualifiedRule<'a>, ctx: &mut LintContext<'a>) {
        if ctx.in_keyframes() || !is_standard_syntax_rule(ctx.source, rule) {
            return;
        }

        let nested = ctx.ancestors.iter().any(|parent| {
            matches!(parent, AstParent::QualifiedRule(_))
                || matches!(parent, AstParent::AtRule(at_rule) if at_rule.name.name.eq_ignore_ascii_case("scope"))
        });
        let resolved_list = nested.then(|| resolve_nested_selectors(rule, ctx));

        for (i, selector) in rule.selector.selectors.iter().enumerate() {
            let (start, end, selector_text) = trim_subslice(
                ctx.source,
                selector.span.start as usize,
                selector.span.end as usize,
            );
            let raw_resolved = resolved_list
                .as_ref()
                .map(|list| list[i].trim())
                .unwrap_or(selector_text);

            if !raw_resolved.contains(':') {
                continue;
            }

            let mut cleaned_resolved: Option<String> = None;
            if nested && raw_resolved.contains("/*") {
                let alloc = Allocator::default();
                if let Ok(list) = ParserBuilder::new(&alloc, raw_resolved)
                    .syntax(ctx.syntax)
                    .build()
                    .parse::<SelectorList>()
                {
                    for sel in list.selectors.iter().rev() {
                        for child in sel.children.iter().rev() {
                            if let ComplexSelectorChild::Combinator(combinator) = child
                                && let value = text(raw_resolved, combinator.span)
                                && value.contains("/*")
                            {
                                cleaned_resolved
                                    .get_or_insert_with(|| raw_resolved.to_owned())
                                    .replace_range(
                                        combinator.span.start as usize
                                            ..combinator.span.end as usize,
                                        &normalize_combinator(&strip_comments(value)),
                                    );
                            }
                        }
                    }
                }
            }

            let resolved_str = cleaned_resolved.as_deref().unwrap_or(raw_resolved);

            let allocator = Allocator::default();
            let parsed_resolved = if nested {
                ParserBuilder::new(&allocator, resolved_str)
                    .syntax(ctx.syntax)
                    .build()
                    .parse::<SelectorList>()
                    .ok()
            } else {
                None
            };

            let resolved_selectors: &[ComplexSelector<'_>] = match &parsed_resolved {
                Some(list) => list.selectors.as_slice(),
                None => std::slice::from_ref(selector),
            };
            let resolved_source = if parsed_resolved.is_some() {
                resolved_str
            } else {
                ctx.source
            };

            let reason = check_unrepresentable_pseudo_elements(
                selector,
                parsed_resolved
                    .as_ref()
                    .map(|list| list.selectors.as_slice()),
                nested,
            )
            .or_else(|| check_shadow(resolved_source, resolved_selectors))
            .or_else(|| {
                let compounds = group_by_compound_selectors(resolved_selectors);
                check_pseudo_classing_pseudo_elements(resolved_source, &compounds)
                    .or_else(|| check_applicable_elements(resolved_source, &compounds))
            });

            if let Some(reason) = reason {
                let formatted_selector = if nested {
                    format!("\"{selector_text}\" (\"{resolved_str}\")")
                } else {
                    format!("\"{selector_text}\"")
                };
                ctx.report(
                    self.name(),
                    Span {
                        start: start as u32,
                        end: end as u32,
                    },
                    format!("Unmatchable selector {formatted_selector}, {reason}"),
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::tester::{Tester, reject, reject_warnings};
    use serde_json::json;

    fn rejected(selector: &str, resolved_selector: &str, reason: &str) -> String {
        let sel = if resolved_selector.is_empty() {
            format!("\"{selector}\"")
        } else {
            format!("\"{selector}\" (\"{resolved_selector}\")")
        };
        if reason.is_empty() {
            format!("Unmatchable selector {sel}")
        } else {
            format!("Unmatchable selector {sel}, {reason}")
        }
    }

    #[test]
    fn default_css() {
        let pass = [
            "a {}",
            "a:hover {}",
            "a::before {}",
            "a { .foo {} }",
            "a { &::before {} }",
            "@keyframes foo { to {} }",
            "::slotted(a):hover {}",
            "::slotted(a):first-child {}",
            "::before:hover {}",
            "a:first-child::before {}",
            ":host {}",
            ":host(.foo) {}",
            ":host:hover {}",
            ":host a {}",
            "*:host {}",
            "a:not(:host) {}",
            "input:checked {}",
            "input:required:valid {}",
            "custom-element:checked {}",
            "svg|path:checked {}",
            "a:not(:checked) {}",
            ".foo:has(::before) {}",
            ":not(::before) {}",
        ];

        let fail = [
            reject(
                ":is(::before) {}",
                None,
                rejected(
                    ":is(::before)",
                    "",
                    "pseudo-elements cannot be represented by \":is()\"",
                ),
                (1, 1, 1, 14),
            ),
            reject(
                ":is(.foo, ::before) {}",
                None,
                rejected(
                    ":is(.foo, ::before)",
                    "",
                    "pseudo-elements cannot be represented by \":is()\"",
                ),
                (1, 1, 1, 20),
            ),
            reject(
                ":where(input::placeholder) {}",
                None,
                rejected(
                    ":where(input::placeholder)",
                    "",
                    "pseudo-elements cannot be represented by \":where()\"",
                ),
                (1, 1, 1, 27),
            ),
            reject(
                ".foo:hover :is(a::before) {}",
                None,
                rejected(
                    ".foo:hover :is(a::before)",
                    "",
                    "pseudo-elements cannot be represented by \":is()\"",
                ),
                (1, 1, 1, 26),
            ),
            reject(
                "a::before { .foo:hover & {} }",
                None,
                rejected(
                    ".foo:hover &",
                    ".foo:hover :is(a::before)",
                    "\"&\" cannot represent pseudo-elements",
                ),
                (1, 13, 1, 25),
            ),
            reject(
                "a::before { &:hover {} }",
                None,
                rejected(
                    "&:hover",
                    ":is(a::before):hover",
                    "\"&\" cannot represent pseudo-elements",
                ),
                (1, 13, 1, 20),
            ),
            reject(
                "a::before { .foo {} }",
                None,
                rejected(
                    ".foo",
                    ":is(a::before) .foo",
                    "\"&\" cannot represent pseudo-elements",
                ),
                (1, 13, 1, 17),
            ),
            reject(
                "a { &:is(::after) {} }",
                None,
                rejected(
                    "&:is(::after)",
                    "a:is(::after)",
                    "pseudo-elements cannot be represented by \":is()\"",
                ),
                (1, 5, 1, 18),
            ),
            reject(
                "a, a::before { &:hover {} }",
                None,
                rejected(
                    "&:hover",
                    ":is(a,a::before):hover",
                    "\"&\" cannot represent pseudo-elements",
                ),
                (1, 16, 1, 23),
            ),
            reject(
                ":is(a, a::before):hover {}",
                None,
                rejected(
                    ":is(a, a::before):hover",
                    "",
                    "pseudo-elements cannot be represented by \":is()\"",
                ),
                (1, 1, 1, 24),
            ),
            reject(
                "::before:first-child {}",
                None,
                rejected(
                    "::before:first-child",
                    "",
                    "\":first-child\" never matches pseudo-elements",
                ),
                (1, 1, 1, 21),
            ),
            reject(
                "a :host {}",
                None,
                rejected(
                    "a :host",
                    "",
                    "the shadow host has no ancestors or siblings in its shadow tree",
                ),
                (1, 1, 1, 8),
            ),
            reject(
                "a { & :host {} }",
                None,
                rejected(
                    "& :host",
                    "a :host",
                    "the shadow host has no ancestors or siblings in its shadow tree",
                ),
                (1, 5, 1, 12),
            ),
            reject(
                "a { & /* foo */ :host {} }",
                None,
                rejected(
                    "& /* foo */ :host",
                    "a :host",
                    "the shadow host has no ancestors or siblings in its shadow tree",
                ),
                (1, 5, 1, 22),
            ),
            reject(
                "a:host {}",
                None,
                rejected("a:host", "", "\"a\" never matches the shadow host"),
                (1, 1, 1, 7),
            ),
            reject(
                ":host.foo {}",
                None,
                rejected(":host.foo", "", "\".foo\" never matches the shadow host"),
                (1, 1, 1, 10),
            ),
            reject(
                "::slotted(:host) {}",
                None,
                rejected(
                    "::slotted(:host)",
                    "",
                    "slotted elements are never the shadow host",
                ),
                (1, 1, 1, 17),
            ),
            reject(
                "label:enabled {}",
                None,
                rejected(
                    "label:enabled",
                    "",
                    "\":enabled\" never matches \"label\" elements",
                ),
                (1, 1, 1, 14),
            ),
            reject(
                "label { &:enabled {} }",
                None,
                rejected(
                    "&:enabled",
                    "label:enabled",
                    "\":enabled\" never matches \"label\" elements",
                ),
                (1, 9, 1, 18),
            ),
            reject(
                ":is(label):enabled {}",
                None,
                rejected(
                    ":is(label):enabled",
                    "",
                    "\":enabled\" never matches \"label\" elements",
                ),
                (1, 1, 1, 19),
            ),
            reject(
                ":is(label, button):enabled {}",
                None,
                rejected(
                    ":is(label, button):enabled",
                    "",
                    "\":enabled\" never matches \"label\" elements",
                ),
                (1, 1, 1, 27),
            ),
            reject(
                "LABEL:ENABLED {}",
                None,
                rejected(
                    "LABEL:ENABLED",
                    "",
                    "\":ENABLED\" never matches \"LABEL\" elements",
                ),
                (1, 1, 1, 14),
            ),
            reject(
                "label/* foo */:enabled {}",
                None,
                rejected(
                    "label/* foo */:enabled",
                    "",
                    "\":enabled\" never matches \"label\" elements",
                ),
                (1, 1, 1, 23),
            ),
            reject(
                ":any-link:checked {}",
                None,
                rejected(
                    ":any-link:checked",
                    "",
                    "\":any-link\" and \":checked\" never match the same element",
                ),
                (1, 1, 1, 18),
            ),
            reject(
                "a:has(label:enabled) {}",
                None,
                rejected(
                    "a:has(label:enabled)",
                    "",
                    "\":enabled\" never matches \"label\" elements",
                ),
                (1, 1, 1, 21),
            ),
            reject_warnings(
                "label:enabled, p:checked {}",
                None,
                vec![
                    (
                        rejected(
                            "label:enabled",
                            "",
                            "\":enabled\" never matches \"label\" elements",
                        ),
                        (1, 1, 1, 14),
                    ),
                    (
                        rejected("p:checked", "", "\":checked\" never matches \"p\" elements"),
                        (1, 16, 1, 25),
                    ),
                ],
            ),
        ];

        Tester::new("selector-no-unmatchable", json!(true), pass, fail).test();
    }

    #[test]
    fn scss_syntax() {
        let pass = [
            "#{$foo}:enabled {}",
            "%foo:host {}",
            "a { #{&}::before {} }",
            "@mixin foo { &:first-child {} }",
        ];

        Tester::new(
            "selector-no-unmatchable",
            json!(true),
            pass,
            Vec::<crate::tester::FailCase>::new(),
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }
}
