//! Stylelint-style "standard syntax" queries that need the lint context or the
//! ancestor chain of a node.
//!
//! Queries over bare nodes and text live in `crate::utils::ast`.

use oxc_css_parser::{
    Span,
    ast::{InterpolableIdent, SelectorList},
};

use super::context::LintContext;
use super::semantic::{AstKind, AstNode};
use crate::utils::{
    ast::is_standard_syntax_selector_list,
    reference::{NESTING_SUPPORTED_AT_KEYWORDS, in_set_ignore_case},
};

/// Returns `true` if any at-rule ancestor of `node` is absent from
/// `NESTING_SUPPORTED_AT_KEYWORDS` (a descriptor declaration).
pub fn is_descriptor_declaration_node(ctx: &LintContext<'_>, node: &AstNode<'_>) -> bool {
    ctx.nodes().ancestors(node.id()).any(|ancestor| {
        matches!(
            ancestor.kind(),
            AstKind::AtRule(at_rule)
                if !in_set_ignore_case(NESTING_SUPPORTED_AT_KEYWORDS, at_rule.name.name)
        )
    })
}

/// `node` is a `unicode-range` descriptor when its nearest at-rule ancestor is
/// `@font-face`; both names are compared ASCII case-insensitively.
pub fn is_unicode_range_descriptor_node(
    ctx: &LintContext<'_>,
    node: &AstNode<'_>,
    prop_name: &str,
) -> bool {
    if !prop_name.eq_ignore_ascii_case("unicode-range") {
        return false;
    }
    ctx.nodes()
        .ancestors(node.id())
        .find_map(|ancestor| match ancestor.kind() {
            AstKind::AtRule(at_rule) => Some(at_rule),
            _ => None,
        })
        .is_some_and(|at_rule| at_rule.name.name.eq_ignore_ascii_case("font-face"))
}

/// The nearest rule, at-rule, or keyframe block containing `node`.
///
/// Intermediate blocks and preprocessor nodes are skipped.
#[must_use]
pub fn nearest_container_ancestor<'a>(
    ctx: &LintContext<'a>,
    node: &AstNode<'a>,
) -> Option<AstKind<'a>> {
    ctx.nodes()
        .ancestors(node.id())
        .find_map(|ancestor| match ancestor.kind() {
            kind @ (AstKind::QualifiedRule(_) | AstKind::AtRule(_) | AstKind::KeyframeBlock(_)) => {
                Some(kind)
            }
            _ => None,
        })
}

/// A standard-syntax `::name` pseudo-element inside a rule selector.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PseudoElementRef<'a> {
    /// From the first `:` to the end of the name; arguments are excluded.
    pub span: Span,
    /// Source text of `span`, e.g. `::before`.
    pub value: &'a str,
    /// `value` without the leading `::`.
    pub name: &'a str,
}

/// Returns the pseudo-element `node` stands for, if stylelint would visit it.
///
/// Single-colon pseudo-classes, interpolated names and selectors outside
/// standard rules yield `None`.
#[must_use]
pub fn standard_pseudo_element<'a>(
    ctx: &LintContext<'a>,
    node: &AstNode<'a>,
) -> Option<PseudoElementRef<'a>> {
    let AstKind::PseudoElementSelector(pseudo) = node.kind() else {
        return None;
    };
    // Interpolated names (`::#{$x}`) are not standard syntax.
    let InterpolableIdent::Literal(ident) = &pseudo.name else {
        return None;
    };
    standard_selector_rule(ctx, node)?;
    let span = Span {
        start: pseudo.span.start,
        end: ident.span.end,
    };
    let source: &'a str = ctx.source;
    let value = source.get(span.start as usize..span.end as usize)?;
    let name = value.strip_prefix("::")?;
    Some(PseudoElementRef { span, value, name })
}

/// Returns the selector list of the rule that contains `node`, if it is
/// standard syntax. Covers qualified rules and Less guarded rules.
///
/// Mirrors stylelint's `walkRules` + `isStandardSyntaxRule` guard.
#[must_use]
pub fn standard_selector_rule<'a>(
    ctx: &LintContext<'a>,
    node: &AstNode<'a>,
) -> Option<&'a SelectorList<'a>> {
    let list = ctx.nodes().rule_selector(node.id())?;
    is_standard_syntax_selector_list(ctx.source, list).then_some(list)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lint::{
        LintOptions,
        disable::DisableDirectives,
        semantic::{AstKind, CssSemantic},
    };
    use oxc_css_parser::{Allocator, ParserBuilder, Syntax, ast::Stylesheet};

    /// `(is_descriptor_declaration_node, is_unicode_range_descriptor_node)` for
    /// every declaration in `src`, parsed as plain CSS.
    fn descriptor_flags(src: &str) -> Vec<(bool, bool)> {
        let alloc = Allocator::default();
        let mut parser = ParserBuilder::new(&alloc, src)
            .syntax(Syntax::Css)
            .comments()
            .build();
        let sheet = parser
            .parse::<Stylesheet>()
            .unwrap_or_else(|e| panic!("parse failed for {src:?}: {e:?}"));
        let comments = parser.comments();
        let semantic = CssSemantic::build(src, Syntax::Css, &sheet, comments, &[]);
        let disables = DisableDirectives::try_parse(
            comments,
            src,
            semantic.line_index(),
            &LintOptions::default(),
        )
        .unwrap_or_else(|e| panic!("fixture disable comments must parse: {e}"));
        let ctx = LintContext::new(
            src,
            &sheet,
            comments,
            semantic.line_index(),
            &disables,
            false,
            Syntax::Css,
        )
        .with_nodes(semantic.nodes());
        semantic
            .nodes()
            .iter()
            .filter(|node| !node.flags().in_at_rule_prelude() && !node.flags().in_supports_decl())
            .filter_map(|node| {
                let AstKind::Declaration(decl) = node.kind() else {
                    return None;
                };
                let name = crate::utils::ast::ident_name(&decl.name)?;
                Some((
                    is_descriptor_declaration_node(&ctx, node),
                    is_unicode_range_descriptor_node(&ctx, node, name),
                ))
            })
            .collect()
    }

    #[test]
    fn is_descriptor_declaration_node_cases() {
        let cases: &[(&str, bool)] = &[
            ("@font-face { font-weight: 400; }", true),
            (
                "@position-try --custom-bottom-right { @supports (position-area: bottom right) { position-area: bottom right; } }",
                true,
            ),
            ("@Counter-STYLE foo { system:\tcyclic; }", true),
            ("a { color: red; }", false),
            ("@media (min-width: 10px) { a { color: red; } }", false),
            ("a { @media (min-width: 10px) { color: red; } }", false),
            ("@property --x { syntax: '*'; }", true),
            ("@page { margin: 0; }", true),
        ];
        for (src, expected) in cases {
            let got: Vec<_> = descriptor_flags(src).into_iter().map(|(d, _)| d).collect();
            assert_eq!(got, [*expected], "{src:?}");
        }
    }

    /// Stylelint stops at the nearest rule or keyframe block; this search
    /// continues to the enclosing at-rule, so `@keyframes` marks the
    /// declaration as a descriptor.
    #[test]
    fn a_keyframe_block_does_not_stop_the_ancestor_search() {
        let got: Vec<_> = descriptor_flags("@keyframes foo { from { color: red; } }")
            .into_iter()
            .map(|(d, _)| d)
            .collect();
        assert_eq!(got, [true]);
    }

    #[test]
    fn is_unicode_range_descriptor_node_cases() {
        let cases: &[(&str, bool)] = &[
            ("@font-face { unicode-range: U+0025-00FF; }", true),
            ("@FONT-FACE { UNICODE-RANGE: U+0025; }", true),
            ("@font-face { src: url(a.woff); }", false),
            ("a { unicode-range: U+0025; }", false),
            ("unicode-range: U+0025;", false),
            ("@media print { a { unicode-range: U+0025; } }", false),
            (
                "@font-face { @media print { unicode-range: U+0025; } }",
                false,
            ),
        ];
        for (src, expected) in cases {
            let got: Vec<_> = descriptor_flags(src).into_iter().map(|(_, u)| u).collect();
            assert_eq!(got, [*expected], "{src:?}");
        }
    }
}
