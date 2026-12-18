use std::cell::OnceCell;
use std::collections::HashMap;
use std::ops::Index;

use oxc_css_parser::ast::*;
use oxc_css_parser::{Span, Syntax, token::Comment};

use crate::diagnostic::LineIndex;

macro_rules! define_ast_types {
    (
        $(
            $variant:ident($ast_ty:ty) = $discriminant:literal,
        )+
    ) => {
        /// Discriminant for CSS AST node kinds used for O(1) bitset filtering
        /// and direct indexing into `RULE_BUCKETS`.
        ///
        /// All variants fit within `0..64` so any subset of node types can be
        /// represented by a single 64-bit [`AstTypesBitset`].
        #[repr(u8)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum AstType {
            $(
                $variant = $discriminant,
            )+
        }

        impl AstType {
            /// All [`AstType`] variants in ascending discriminant order.
            pub const ALL: &'static [Self] = &[
                $(
                    Self::$variant,
                )+
            ];

            #[inline]
            pub const fn as_u8(self) -> u8 {
                self as u8
            }

            #[inline]
            pub const fn as_usize(self) -> usize {
                self as usize
            }
        }

        /// Typed reference to an `oxc_css_parser` AST node stored in [`AstNodes`].
        ///
        /// Every variant holds a single thin reference `&'a T`, keeping
        /// `size_of::<AstKind<'_>>() == 16` on 64-bit targets.
        #[derive(Debug, Clone, Copy)]
        pub enum AstKind<'a> {
            $(
                $variant(&'a $ast_ty),
            )+
        }

        impl<'a> AstKind<'a> {
            /// Returns the [`AstType`] discriminant for this [`AstKind`].
            #[inline]
            pub const fn ty(&self) -> AstType {
                match self {
                    $(
                        Self::$variant(_) => AstType::$variant,
                    )+
                }
            }
        }
    };
}

define_ast_types! {
    // --- Root, statements, and blocks (0..=8) ---
    Stylesheet(Stylesheet<'a>) = 0,
    QualifiedRule(QualifiedRule<'a>) = 1,
    UnknownQualifiedRule(UnknownQualifiedRule<'a>) = 2,
    AtRule(AtRule<'a>) = 3,
    Declaration(Declaration<'a>) = 4,
    SimpleBlock(SimpleBlock<'a>) = 5,
    KeyframeBlock(KeyframeBlock<'a>) = 6,
    KeyframeSelector(KeyframeSelector<'a>) = 7,
    ImportantAnnotation(ImportantAnnotation<'a>) = 8,

    // --- Typed at-rule preludes and queries (9..=23) ---
    ImportPrelude(ImportPrelude<'a>) = 9,
    LayerName(LayerName<'a>) = 10,
    CustomMedia(CustomMedia<'a>) = 11,
    CustomSelectorPrelude(CustomSelectorPrelude<'a>) = 12,
    ScopePrelude(ScopePrelude<'a>) = 13,
    UnknownAtRulePrelude(UnknownAtRulePrelude<'a>) = 14,
    MediaQueryList(MediaQueryList<'a>) = 15,
    MediaQuery(MediaQuery<'a>) = 16,
    MediaCondition(MediaCondition<'a>) = 17,
    MediaFeature(MediaFeature<'a>) = 18,
    ContainerPrelude(ContainerPrelude<'a>) = 19,
    ContainerCondition(ContainerCondition<'a>) = 20,
    StyleQuery(StyleQuery<'a>) = 21,
    SupportsCondition(SupportsCondition<'a>) = 22,
    SupportsDecl(SupportsDecl<'a>) = 23,

    // --- Selectors (24..=39) ---
    SelectorList(SelectorList<'a>) = 24,
    ComplexSelector(ComplexSelector<'a>) = 25,
    RelativeSelector(RelativeSelector<'a>) = 26,
    CompoundSelector(CompoundSelector<'a>) = 27,
    Combinator(Combinator) = 28,
    TypeSelector(TypeSelector<'a>) = 29,
    TagNameSelector(TagNameSelector<'a>) = 30,
    UniversalSelector(UniversalSelector<'a>) = 31,
    IdSelector(IdSelector<'a>) = 32,
    ClassSelector(ClassSelector<'a>) = 33,
    AttributeSelector(AttributeSelector<'a>) = 34,
    PseudoClassSelector(PseudoClassSelector<'a>) = 35,
    PseudoElementSelector(PseudoElementSelector<'a>) = 36,
    NestingSelector(NestingSelector<'a>) = 37,
    Nth(Nth<'a>) = 38,
    AnPlusB(AnPlusB) = 39,

    // --- Unpacked ComponentValue payloads (40..=55) ---
    Function(Function<'a>) = 40,
    Calc(Calc<'a>) = 41,
    CalcParenthesized(CalcParenthesized<'a>) = 42,
    Url(Url<'a>) = 43,
    Dimension(Dimension<'a>) = 44,
    Percentage(Percentage) = 45,
    Number(Number) = 46,
    Ratio(Ratio) = 47,
    HexColor(HexColor<'a>) = 48,
    InterpolableStr(InterpolableStr<'a>) = 49,
    Str(Str<'a>) = 50,
    InterpolableIdent(InterpolableIdent<'a>) = 51,
    Ident(Ident<'a>) = 52,
    BracketBlock(BracketBlock<'a>) = 53,
    UnicodeRange(UnicodeRange<'a>) = 54,
    Delimiter(Delimiter) = 55,

    // --- Preprocessor (SCSS/Sass/Less) and template placeholders (56..=63) ---
    SassVariableDeclaration(SassVariableDeclaration<'a>) = 56,
    SassIfAtRule(SassIfAtRule<'a>) = 57,
    SassNestingDeclaration(SassNestingDeclaration<'a>) = 58,
    UnknownSassAtRule(UnknownSassAtRule<'a>) = 59,
    LessVariableDeclaration(LessVariableDeclaration<'a>) = 60,
    LessMixinDefinition(LessMixinDefinition<'a>) = 61,
    LessDetachedRuleset(LessDetachedRuleset<'a>) = 62,
    Placeholder(Placeholder<'a>) = 63,
}

impl<'a> AstKind<'a> {
    /// Returns the source [`Span`] covered by this AST node.
    #[inline]
    pub fn span(&self) -> Span {
        match self {
            Self::Stylesheet(n) => n.span,
            Self::QualifiedRule(n) => n.span,
            Self::UnknownQualifiedRule(n) => n.span,
            Self::AtRule(n) => n.span,
            Self::Declaration(n) => n.span,
            Self::SimpleBlock(n) => n.span,
            Self::KeyframeBlock(n) => n.span,
            Self::KeyframeSelector(n) => keyframe_selector_span(n),
            Self::ImportantAnnotation(n) => n.span,
            Self::ImportPrelude(n) => n.span,
            Self::LayerName(n) => n.span,
            Self::CustomMedia(n) => n.span,
            Self::CustomSelectorPrelude(n) => n.span,
            Self::ScopePrelude(n) => scope_prelude_span(n),
            Self::UnknownAtRulePrelude(n) => unknown_at_rule_prelude_span(n),
            Self::MediaQueryList(n) => n.span,
            Self::MediaQuery(n) => media_query_span(n),
            Self::MediaCondition(n) => n.span,
            Self::MediaFeature(n) => media_feature_span(n),
            Self::ContainerPrelude(n) => n.span,
            Self::ContainerCondition(n) => n.span,
            Self::StyleQuery(n) => style_query_span(n),
            Self::SupportsCondition(n) => n.span,
            Self::SupportsDecl(n) => n.span,
            Self::SelectorList(n) => n.span,
            Self::ComplexSelector(n) => n.span,
            Self::RelativeSelector(n) => n.span,
            Self::CompoundSelector(n) => n.span,
            Self::Combinator(n) => n.span,
            Self::TypeSelector(n) => type_selector_span(n),
            Self::TagNameSelector(n) => n.span,
            Self::UniversalSelector(n) => n.span,
            Self::IdSelector(n) => n.span,
            Self::ClassSelector(n) => n.span,
            Self::AttributeSelector(n) => n.span,
            Self::PseudoClassSelector(n) => n.span,
            Self::PseudoElementSelector(n) => n.span,
            Self::NestingSelector(n) => n.span,
            Self::Nth(n) => n.span,
            Self::AnPlusB(n) => n.span,
            Self::Function(n) => n.span,
            Self::Calc(n) => n.span,
            Self::CalcParenthesized(n) => n.span,
            Self::Url(n) => n.span,
            Self::Dimension(n) => n.span,
            Self::Percentage(n) => n.span,
            Self::Number(n) => n.span,
            Self::Ratio(n) => n.span,
            Self::HexColor(n) => n.span,
            Self::InterpolableStr(n) => interpolable_str_span(n),
            Self::Str(n) => n.span,
            Self::InterpolableIdent(n) => interpolable_ident_span(n),
            Self::Ident(n) => n.span,
            Self::BracketBlock(n) => n.span,
            Self::UnicodeRange(n) => n.span,
            Self::Delimiter(n) => n.span,
            Self::SassVariableDeclaration(n) => n.span,
            Self::SassIfAtRule(n) => n.span,
            Self::SassNestingDeclaration(n) => n.span,
            Self::UnknownSassAtRule(n) => n.span,
            Self::LessVariableDeclaration(n) => n.span,
            Self::LessMixinDefinition(n) => n.span,
            Self::LessDetachedRuleset(n) => n.span,
            Self::Placeholder(n) => n.span,
        }
    }
}

#[inline]
fn interpolable_ident_span(ident: &InterpolableIdent<'_>) -> Span {
    match ident {
        InterpolableIdent::Literal(n) => n.span,
        InterpolableIdent::SassInterpolated(n) => n.span,
        InterpolableIdent::LessInterpolated(n) => n.span,
        InterpolableIdent::Placeholder(n) => n.span,
    }
}

#[inline]
fn interpolable_str_span(s: &InterpolableStr<'_>) -> Span {
    match s {
        InterpolableStr::Literal(n) => n.span,
        InterpolableStr::SassInterpolated(n) => n.span,
        InterpolableStr::LessInterpolated(n) => n.span,
    }
}

#[inline]
fn keyframe_selector_span(sel: &KeyframeSelector<'_>) -> Span {
    match sel {
        KeyframeSelector::Ident(n) => interpolable_ident_span(n),
        KeyframeSelector::Percentage(n) => n.span,
        KeyframeSelector::TimelineRange(n) => n.span,
    }
}

#[inline]
fn scope_prelude_span(scope: &ScopePrelude<'_>) -> Span {
    match scope {
        ScopePrelude::StartOnly(n) => n.span,
        ScopePrelude::EndOnly(n) => n.span,
        ScopePrelude::Both(n) => n.span,
    }
}

#[inline]
fn unknown_at_rule_prelude_span(prelude: &UnknownAtRulePrelude<'_>) -> Span {
    match prelude {
        UnknownAtRulePrelude::ComponentValue(cv) => component_value_span(cv),
        UnknownAtRulePrelude::TokenSeq(ts) => ts.span,
    }
}

#[inline]
fn media_query_span(mq: &MediaQuery<'_>) -> Span {
    match mq {
        MediaQuery::ConditionOnly(n) => n.span,
        MediaQuery::WithType(n) => n.span,
        MediaQuery::Function(n) => n.span,
        MediaQuery::LessVariable(n) => n.span,
        MediaQuery::LessNamespaceValue(n) => n.span,
    }
}

#[inline]
fn media_feature_span(mf: &MediaFeature<'_>) -> Span {
    match mf {
        MediaFeature::Plain(n) => n.span,
        MediaFeature::Boolean(n) => n.span,
        MediaFeature::Range(n) => n.span,
        MediaFeature::RangeInterval(n) => n.span,
    }
}

#[inline]
fn style_query_span(sq: &StyleQuery<'_>) -> Span {
    match sq {
        StyleQuery::Condition(n) => n.span,
        StyleQuery::Feature(n) => n.span,
        StyleQuery::FeatureName(n) => interpolable_ident_span(n),
    }
}

#[inline]
fn type_selector_span(ts: &TypeSelector<'_>) -> Span {
    match ts {
        TypeSelector::TagName(n) => n.span,
        TypeSelector::Universal(n) => n.span,
    }
}

#[inline]
fn less_condition_span(cond: &LessCondition<'_>) -> Span {
    match cond {
        LessCondition::Binary(n) => n.span,
        LessCondition::Negated(n) => n.span,
        LessCondition::Parenthesized(n) => n.span,
        LessCondition::Value(cv) => component_value_span(cv),
    }
}

#[inline]
fn component_value_span(cv: &ComponentValue<'_>) -> Span {
    match cv {
        ComponentValue::BracketBlock(n) => n.span,
        ComponentValue::Calc(n) => n.span,
        ComponentValue::CalcParenthesized(n) => n.span,
        ComponentValue::Delimiter(n) => n.span,
        ComponentValue::Dimension(n) => n.span,
        ComponentValue::Function(n) => n.span,
        ComponentValue::HexColor(n) => n.span,
        ComponentValue::IdSelector(n) => n.span,
        ComponentValue::ImportantAnnotation(n) => n.span,
        ComponentValue::InterpolableIdent(n) => interpolable_ident_span(n),
        ComponentValue::InterpolableStr(n) => interpolable_str_span(n),
        ComponentValue::LayerName(n) => n.span,
        ComponentValue::LessAnonymousMixin(n) => n.span,
        ComponentValue::LessBinaryOperation(n) => n.span,
        ComponentValue::LessCondition(n) => less_condition_span(n),
        ComponentValue::LessDetachedRuleset(n) => n.span,
        ComponentValue::LessEscapedStr(n) => n.span,
        ComponentValue::LessJavaScriptSnippet(n) => n.span,
        ComponentValue::LessList(n) => n.span,
        ComponentValue::LessMixinCall(n) => n.span,
        ComponentValue::LessNamespaceValue(n) => n.span,
        ComponentValue::LessVariableCall(n) => n.span,
        ComponentValue::LessNegativeValue(n) => n.span,
        ComponentValue::LessParenthesizedOperation(n) => n.span,
        ComponentValue::LessPercentKeyword(n) => n.span,
        ComponentValue::LessPropertyVariable(n) => n.span,
        ComponentValue::LessVariable(n) => n.span,
        ComponentValue::LessVariableVariable(n) => n.span,
        ComponentValue::Number(n) => n.span,
        ComponentValue::Percentage(n) => n.span,
        ComponentValue::Placeholder(n) => n.span,
        ComponentValue::PostcssSimpleVar(n) => n.span,
        ComponentValue::Ratio(n) => n.span,
        ComponentValue::SassArbitraryArgument(n) => n.span,
        ComponentValue::SassBinaryExpression(n) => n.span,
        ComponentValue::SassKeywordArgument(n) => n.span,
        ComponentValue::SassList(n) => n.span,
        ComponentValue::SassMap(n) => n.span,
        ComponentValue::SassQualifiedName(n) => n.span,
        ComponentValue::SassNestingDeclaration(n) => n.span,
        ComponentValue::SassParenthesizedExpression(n) => n.span,
        ComponentValue::SassParentSelector(n) => n.span,
        ComponentValue::SassUnaryExpression(n) => n.span,
        ComponentValue::SassVariable(n) => n.span,
        ComponentValue::TokenWithSpan(n) => n.span,
        ComponentValue::UnicodeRange(n) => n.span,
        ComponentValue::Url(n) => n.span,
    }
}

/// Maximum discriminant value of [`AstType`].
pub const AST_TYPE_MAX: u8 = AstType::Placeholder as u8;

/// Total number of [`AstType`] variants.
pub const AST_TYPE_COUNT: usize = (AST_TYPE_MAX as usize) + 1;

const _: () = {
    assert!(
        AST_TYPE_MAX < 64,
        "AstType variants must fit in a 64-bit mask"
    );
    assert!(AstType::ALL.len() == AST_TYPE_COUNT);
};

const ALL_AST_TYPE_BITS: u64 = if AST_TYPE_MAX == 63 {
    u64::MAX
} else {
    (1u64 << (AST_TYPE_MAX + 1)) - 1
};

/// Compact 64-bit bitset of [`AstType`] subscriptions.
///
/// Fits in a single 64-bit register (`size_of::<AstTypesBitset>() == 8`) and
/// can be constructed at compile time via [`AstTypesBitset::from_types`].
#[repr(transparent)]
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub struct AstTypesBitset(u64);

impl AstTypesBitset {
    pub const EMPTY: Self = Self(0);
    pub const ALL: Self = Self(ALL_AST_TYPE_BITS);

    #[inline]
    pub const fn new() -> Self {
        Self::EMPTY
    }

    #[inline]
    pub const fn all() -> Self {
        Self::ALL
    }

    /// Builds a bitset at compile time from a slice of [`AstType`] variants.
    #[inline]
    pub const fn from_types(types: &[AstType]) -> Self {
        let mut bits = 0u64;
        let mut i = 0;
        while i < types.len() {
            bits |= 1u64 << (types[i] as u8);
            i += 1;
        }
        Self(bits)
    }

    #[inline]
    pub const fn with(self, ty: AstType) -> Self {
        Self(self.0 | (1u64 << (ty as u8)))
    }

    #[inline]
    pub const fn insert(&mut self, ty: AstType) {
        self.0 |= 1u64 << (ty as u8);
    }

    #[inline]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    #[inline]
    pub const fn has(&self, ty: AstType) -> bool {
        (self.0 & (1u64 << (ty as u8))) != 0
    }

    #[inline]
    pub const fn intersects(&self, other: &Self) -> bool {
        (self.0 & other.0) != 0
    }

    #[inline]
    pub const fn is_empty(&self) -> bool {
        self.0 == 0
    }

    #[inline]
    pub const fn len(&self) -> u32 {
        self.0.count_ones()
    }

    #[inline]
    pub const fn bits(&self) -> u64 {
        self.0
    }

    /// Returns an iterator over the set bit indices in `O(popcnt)` steps.
    #[inline]
    pub const fn iter(self) -> AstTypesBitsetIter {
        AstTypesBitsetIter(self.0)
    }
}

impl IntoIterator for AstTypesBitset {
    type Item = usize;
    type IntoIter = AstTypesBitsetIter;

    #[inline]
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

/// Iterator over set [`AstType`] discriminant indices in an [`AstTypesBitset`].
#[derive(Debug, Clone, Copy)]
pub struct AstTypesBitsetIter(u64);

impl Iterator for AstTypesBitsetIter {
    type Item = usize;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        if self.0 == 0 {
            return None;
        }
        let bit = self.0.trailing_zeros() as usize;
        self.0 &= self.0 - 1;
        Some(bit)
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        let count = self.0.count_ones() as usize;
        (count, Some(count))
    }
}

impl ExactSizeIterator for AstTypesBitsetIter {}

/// Strongly-typed index of an [`AstNode`] within [`AstNodes`].
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AstNodeId(u32);

impl AstNodeId {
    pub const ROOT: Self = Self(0);
    const NONE_SENTINEL: u32 = u32::MAX;

    #[inline]
    pub const fn new(index: u32) -> Self {
        Self(index)
    }

    #[inline]
    pub const fn index(self) -> usize {
        self.0 as usize
    }

    #[inline]
    pub const fn as_u32(self) -> u32 {
        self.0
    }
}

/// Precomputed ancestor context flags attached to every [`AstNode`].
///
/// Propagated top-down by [`CssSemanticBuilder`] so rules can query enclosing
/// syntactic context in O(1) without walking the parent chain or rescanning text.
#[repr(transparent)]
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub struct NodeFlags(u8);

impl NodeFlags {
    pub const EMPTY: Self = Self(0);
    /// Node is inside an `@keyframes` (or vendor-prefixed `*-keyframes`) block.
    pub const IN_KEYFRAMES: Self = Self(1 << 0);
    /// Node is inside an `@`-rule prelude (`@media (...)`, `@container (...)`, etc.).
    pub const IN_AT_RULE_PRELUDE: Self = Self(1 << 1);
    /// Node is inside a declaration value (`prop: <value>`).
    pub const IN_DECLARATION_VALUE: Self = Self(1 << 2);
    /// Node is inside an `@supports (...)` declaration test.
    pub const IN_SUPPORTS_DECL: Self = Self(1 << 3);
    /// Node is inside a Less detached ruleset (`@detached: { ... };`).
    pub const IN_LESS_DETACHED: Self = Self(1 << 4);
    /// Node or its immediate identifier/string carrier contains Sass/Less interpolation
    /// or a CSS-in-JS template [`Placeholder`].
    pub const HAS_INTERPOLATION: Self = Self(1 << 5);

    #[inline]
    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    #[inline]
    pub const fn intersects(self, other: Self) -> bool {
        (self.0 & other.0) != 0
    }

    #[inline]
    pub const fn with(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    #[inline]
    pub const fn insert(&mut self, other: Self) {
        self.0 |= other.0;
    }

    #[inline]
    pub const fn in_keyframes(self) -> bool {
        self.contains(Self::IN_KEYFRAMES)
    }

    #[inline]
    pub const fn in_at_rule_prelude(self) -> bool {
        self.contains(Self::IN_AT_RULE_PRELUDE)
    }

    #[inline]
    pub const fn in_declaration_value(self) -> bool {
        self.contains(Self::IN_DECLARATION_VALUE)
    }

    #[inline]
    pub const fn in_supports_decl(self) -> bool {
        self.contains(Self::IN_SUPPORTS_DECL)
    }

    #[inline]
    pub const fn in_less_detached(self) -> bool {
        self.contains(Self::IN_LESS_DETACHED)
    }

    #[inline]
    pub const fn has_interpolation(self) -> bool {
        self.contains(Self::HAS_INTERPOLATION)
    }
}

/// Flattened AST node entry stored in [`AstNodes`].
///
/// Layout is 32 bytes (half a 64-byte cache line) on 64-bit targets:
/// - `kind`: 16 bytes
/// - `id`: 4 bytes
/// - `parent_raw`: 4 bytes (`u32::MAX` sentinel for `None`)
/// - `flags`: 1 byte + 7 bytes padding
#[derive(Debug, Clone, Copy)]
pub struct AstNode<'a> {
    kind: AstKind<'a>,
    id: AstNodeId,
    parent_raw: u32,
    flags: NodeFlags,
}

impl<'a> AstNode<'a> {
    #[inline]
    pub const fn new(
        id: AstNodeId,
        parent: Option<AstNodeId>,
        kind: AstKind<'a>,
        flags: NodeFlags,
    ) -> Self {
        let parent_raw = match parent {
            Some(pid) => pid.0,
            None => AstNodeId::NONE_SENTINEL,
        };
        Self {
            kind,
            id,
            parent_raw,
            flags,
        }
    }

    #[inline]
    pub const fn id(&self) -> AstNodeId {
        self.id
    }

    #[inline]
    pub const fn parent(&self) -> Option<AstNodeId> {
        if self.parent_raw == AstNodeId::NONE_SENTINEL {
            None
        } else {
            Some(AstNodeId(self.parent_raw))
        }
    }

    #[inline]
    pub const fn kind(&self) -> AstKind<'a> {
        self.kind
    }

    #[inline]
    pub const fn ty(&self) -> AstType {
        self.kind.ty()
    }

    #[inline]
    pub const fn flags(&self) -> NodeFlags {
        self.flags
    }

    #[inline]
    pub fn span(&self) -> Span {
        self.kind.span()
    }
}

/// Linear indexed arena of all [`AstNode`]s in a parsed stylesheet.
///
/// Mirrors `oxc_semantic::AstNodes`: nodes are stored in pre-order traversal sequence
/// with parent links and a file-level [`AstTypesBitset`] summary for O(1) rule skipping.
#[derive(Debug, Default)]
pub struct AstNodes<'a> {
    nodes: Vec<AstNode<'a>>,
    present_types: AstTypesBitset,
    truncated: bool,
}

impl<'a> AstNodes<'a> {
    /// Returns an iterator over strict dependents of `id` in pre-order.
    ///
    /// Nodes are stored in pre-order, so the subtree is the contiguous run after `id`
    /// whose parent index is not below `id`.
    #[inline]
    pub fn descendants(&self, id: AstNodeId) -> impl Iterator<Item = &AstNode<'a>> + '_ {
        self.nodes
            .get(id.index() + 1..)
            .unwrap_or_default()
            .iter()
            .take_while(move |node| node.parent().is_some_and(|parent| parent >= id))
    }

    #[inline]
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            nodes: Vec::with_capacity(capacity),
            present_types: AstTypesBitset::EMPTY,
            truncated: false,
        }
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    #[inline]
    pub fn as_slice(&self) -> &[AstNode<'a>] {
        &self.nodes
    }

    #[inline]
    pub fn iter(&self) -> std::slice::Iter<'_, AstNode<'a>> {
        self.nodes.iter()
    }

    #[inline]
    pub fn get(&self, id: AstNodeId) -> Option<&AstNode<'a>> {
        self.nodes.get(id.index())
    }

    #[inline]
    pub fn parent_id(&self, id: AstNodeId) -> Option<AstNodeId> {
        self.get(id).and_then(AstNode::parent)
    }

    #[inline]
    pub fn parent_node(&self, id: AstNodeId) -> Option<&AstNode<'a>> {
        let parent_id = self.parent_id(id)?;
        self.get(parent_id)
    }

    #[inline]
    pub fn parent_kind(&self, id: AstNodeId) -> Option<AstKind<'a>> {
        self.parent_node(id).map(AstNode::kind)
    }

    /// Returns an iterator over strict ancestors of `id` (starting at `parent_node(id)`).
    #[inline]
    pub fn ancestors(&self, id: AstNodeId) -> AstNodeAncestors<'_, 'a> {
        AstNodeAncestors {
            nodes: self,
            current: self.parent_id(id),
        }
    }

    /// Bitset of all [`AstType`]s present at least once in this stylesheet.
    #[inline]
    pub const fn present_types(&self) -> AstTypesBitset {
        self.present_types
    }

    /// Whether the builder stopped early because of [`MAX_DEPTH`] or [`MAX_NODES`].
    ///
    /// A truncated arena is incomplete, so rules must not run on it: the caller reports
    /// the file as failed instead of producing partial results.
    // Read by the lint pipeline once it is wired in (step 7); remove this `allow` then.
    #[allow(dead_code)]
    #[inline]
    #[must_use]
    pub const fn is_truncated(&self) -> bool {
        self.truncated
    }

    /// Returns `true` if the stylesheet contains at least one node matching `bitmask`.
    #[inline]
    pub const fn contains_any(&self, bitmask: &AstTypesBitset) -> bool {
        self.present_types.intersects(bitmask)
    }

    #[inline]
    fn push(
        &mut self,
        parent: Option<AstNodeId>,
        kind: AstKind<'a>,
        flags: NodeFlags,
    ) -> AstNodeId {
        // `descend` caps the arena at `MAX_NODES`, far below `u32::MAX`.
        debug_assert!(u32::try_from(self.nodes.len()).is_ok());
        let id = AstNodeId::new(self.nodes.len() as u32);
        self.present_types.insert(kind.ty());
        self.nodes.push(AstNode::new(id, parent, kind, flags));
        id
    }

    /// Returns the selector list of the rule that owns `id`, if `id` is inside
    /// a rule's own selector (the node itself may be that list).
    ///
    /// Covers `QualifiedRule` and `LessConditionalQualifiedRule`, whose selector list
    /// sits directly under a block. Lists in at-rule preludes and in
    /// `:not()`/`:is()` arguments have other parents and are skipped.
    pub fn rule_selector(&self, id: AstNodeId) -> Option<&'a SelectorList<'a>> {
        std::iter::once(self.get(id)?)
            .chain(self.ancestors(id))
            .find_map(|node| {
                let AstKind::SelectorList(list) = node.kind() else {
                    return None;
                };
                match self.parent_kind(node.id())? {
                    AstKind::QualifiedRule(_)
                    | AstKind::SimpleBlock(_)
                    | AstKind::Stylesheet(_) => Some(list),
                    _ => None,
                }
            })
    }
}

impl<'a> Index<AstNodeId> for AstNodes<'a> {
    type Output = AstNode<'a>;

    #[inline]
    fn index(&self, id: AstNodeId) -> &Self::Output {
        &self.nodes[id.index()]
    }
}

impl<'b, 'a> IntoIterator for &'b AstNodes<'a> {
    type Item = &'b AstNode<'a>;
    type IntoIter = std::slice::Iter<'b, AstNode<'a>>;

    #[inline]
    fn into_iter(self) -> Self::IntoIter {
        self.nodes.iter()
    }
}

/// Iterator walking up the parent chain from a given [`AstNodeId`].
#[derive(Debug, Clone, Copy)]
pub struct AstNodeAncestors<'b, 'a> {
    nodes: &'b AstNodes<'a>,
    current: Option<AstNodeId>,
}

impl<'b, 'a> Iterator for AstNodeAncestors<'b, 'a> {
    type Item = &'b AstNode<'a>;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        let id = self.current?;
        let node = self.nodes.get(id)?;
        self.current = node.parent();
        Some(node)
    }
}

/// Maximum number of nested guarded visits before the builder stops descending.
///
/// The builder is recursive, so adversarial input (thousands of nested `:not(`, `{` or `(`)
/// would otherwise overflow the stack, which aborts the process. One syntactic nesting
/// level costs one to three guarded visits. Tune the value together with the stack test.
const MAX_DEPTH: u32 = 256;

/// Maximum bracket nesting accepted in a source file before parsing.
///
/// `oxc_css_parser` is recursive and a stack overflow aborts the process, so deeply
/// nested input has to be rejected before the parser sees it. 22 is half of the
/// shallowest depth that overflowed a 2 MiB debug stack (44 nested blocks), measured
/// by hand; no test guards it, so re-measure when the parser is upgraded.
// Remove the `allow` when the parse call site uses it (step 7).
#[allow(dead_code)]
pub const MAX_SOURCE_NESTING: u32 = 22;

/// Maximum number of nodes in one arena. Keeps node ids far below the `u32::MAX` sentinel.
const MAX_NODES: usize = 1 << 26;

/// Returns `true` if `source` nests brackets deeper than `limit`.
///
/// This is a cheap pre-parse scan, so it must never under-count. It skips comments,
/// quoted strings (which end at an unescaped newline, like CSS strings) and backslash
/// escapes. Closers never push the depth below zero. Over-counting is the safe
/// direction: an apostrophe inside a `//` comment only hides the rest of that line.
// Remove the `allow` when the parse call site uses it (step 7).
#[allow(dead_code)]
#[must_use]
pub fn exceeds_nesting_limit(source: &str, limit: u32) -> bool {
    let bytes = source.as_bytes();
    let mut depth: u32 = 0;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 1,
            b'/' if bytes.get(i + 1) == Some(&b'*') => {
                i += 2;
                while i < bytes.len() && !(bytes[i] == b'*' && bytes.get(i + 1) == Some(&b'/')) {
                    i += 1;
                }
                // Land on the closing `/`; the shared increment below steps past it.
                i += 1;
            }
            quote @ (b'"' | b'\'') => {
                i += 1;
                while i < bytes.len() && bytes[i] != quote && bytes[i] != b'\n' {
                    if bytes[i] == b'\\' {
                        i += 1;
                    }
                    i += 1;
                }
            }
            b'(' | b'[' | b'{' => {
                depth += 1;
                if depth > limit {
                    return true;
                }
            }
            b')' | b']' | b'}' => depth = depth.saturating_sub(1),
            _ => {}
        }
        i += 1;
    }
    false
}

/// Single-pass pre-order builder that flattens an `oxc_css_parser` [`Stylesheet`]
/// into [`AstNodes`].
pub struct CssSemanticBuilder<'a> {
    nodes: AstNodes<'a>,
    current_parent: Option<AstNodeId>,
    current_flags: NodeFlags,
    depth: u32,
    limit_hit: bool,
}

impl<'a> CssSemanticBuilder<'a> {
    /// Builds [`AstNodes`] from a parsed [`Stylesheet`].
    pub fn build_nodes(stylesheet: &'a Stylesheet<'a>) -> AstNodes<'a> {
        let estimated_capacity = (stylesheet.statements.len() * 8).max(32);
        let mut builder = Self {
            nodes: AstNodes::with_capacity(estimated_capacity),
            current_parent: None,
            current_flags: NodeFlags::EMPTY,
            depth: 0,
            limit_hit: false,
        };
        builder.visit_stylesheet(stylesheet);
        builder.nodes.truncated = builder.limit_hit;
        builder.nodes
    }

    #[inline]
    fn push_node(&mut self, kind: AstKind<'a>) -> AstNodeId {
        self.nodes
            .push(self.current_parent, kind, self.current_flags)
    }

    #[inline]
    fn push_node_with_flags(&mut self, kind: AstKind<'a>, extra_flags: NodeFlags) -> AstNodeId {
        self.nodes.push(
            self.current_parent,
            kind,
            self.current_flags.with(extra_flags),
        )
    }

    #[inline]
    fn with_parent<F>(&mut self, parent_id: AstNodeId, extra_flags: NodeFlags, f: F)
    where
        F: FnOnce(&mut Self),
    {
        let prev_parent = self.current_parent;
        let prev_flags = self.current_flags;
        self.current_parent = Some(parent_id);
        self.current_flags = prev_flags.with(extra_flags);
        f(self);
        self.current_parent = prev_parent;
        self.current_flags = prev_flags;
    }

    #[inline]
    fn with_flags<F>(&mut self, extra_flags: NodeFlags, f: F)
    where
        F: FnOnce(&mut Self),
    {
        let prev_flags = self.current_flags;
        self.current_flags = prev_flags.with(extra_flags);
        f(self);
        self.current_flags = prev_flags;
    }

    /// Runs `f` one level deeper, or records that the limits were hit and skips it.
    #[inline]
    fn descend<F>(&mut self, f: F)
    where
        F: FnOnce(&mut Self),
    {
        if self.depth >= MAX_DEPTH || self.nodes.len() >= MAX_NODES {
            self.limit_hit = true;
            return;
        }
        self.depth += 1;
        f(self);
        self.depth -= 1;
    }

    fn visit_stylesheet(&mut self, stylesheet: &'a Stylesheet<'a>) {
        let root_id = self.push_node(AstKind::Stylesheet(stylesheet));
        self.with_parent(root_id, NodeFlags::EMPTY, |this| {
            for stmt in stylesheet.statements {
                this.visit_statement(stmt);
            }
        });
    }

    fn visit_statement(&mut self, stmt: &'a Statement<'a>) {
        self.descend(|this| this.visit_statement_inner(stmt));
    }

    fn visit_statement_inner(&mut self, stmt: &'a Statement<'a>) {
        match stmt {
            Statement::AtRule(at_rule) => self.visit_at_rule(at_rule),
            Statement::QualifiedRule(rule) => self.visit_qualified_rule(rule),
            Statement::UnknownQualifiedRule(rule) => {
                let id = self.push_node(AstKind::UnknownQualifiedRule(rule));
                self.with_parent(id, NodeFlags::EMPTY, |this| {
                    this.visit_simple_block(&rule.block);
                });
            }
            Statement::Declaration(decl) => self.visit_declaration(decl),
            Statement::KeyframeBlock(kf_block) => {
                let id = self.push_node_with_flags(
                    AstKind::KeyframeBlock(kf_block),
                    NodeFlags::IN_KEYFRAMES,
                );
                self.with_parent(id, NodeFlags::IN_KEYFRAMES, |this| {
                    for sel in kf_block.selectors {
                        this.visit_keyframe_selector(sel);
                    }
                    this.visit_simple_block(&kf_block.block);
                });
            }
            Statement::LessConditionalQualifiedRule(rule) => {
                self.visit_selector_list(&rule.selector);
                self.visit_less_conditions(&rule.guard);
                self.visit_simple_block(&rule.block);
            }
            Statement::LessExtendRule(rule) => {
                self.push_node(AstKind::NestingSelector(&rule.nesting_selector));
                self.push_node(AstKind::Ident(&rule.name_of_extend));
                self.visit_less_extend_list(&rule.extend);
            }
            Statement::LessFunctionCall(func) => self.visit_function(func),
            Statement::LessMixinCall(call) => self.visit_less_mixin_call(call),
            Statement::LessMixinDefinition(def) => {
                let id = self.push_node(AstKind::LessMixinDefinition(def));
                self.with_parent(id, NodeFlags::EMPTY, |this| {
                    for param in def.params.params {
                        this.visit_less_mixin_parameter(param);
                    }
                    if let Some(guard) = &def.guard {
                        this.visit_less_conditions(guard);
                    }
                    this.visit_simple_block(&def.block);
                });
            }
            Statement::LessVariableCall(call) => {
                self.push_node(AstKind::Ident(&call.variable.name));
            }
            Statement::LessVariableDeclaration(decl) => {
                let id = self.push_node(AstKind::LessVariableDeclaration(decl));
                self.with_parent(id, NodeFlags::IN_DECLARATION_VALUE, |this| {
                    this.visit_component_value(&decl.value);
                });
            }
            Statement::Placeholder(ph) => {
                self.push_node_with_flags(AstKind::Placeholder(ph), NodeFlags::HAS_INTERPOLATION);
            }
            Statement::PostcssSimpleVarDeclaration(decl) => {
                self.with_flags(NodeFlags::IN_DECLARATION_VALUE, |this| {
                    for cv in decl.value {
                        this.visit_component_value(cv);
                    }
                });
            }
            Statement::SassIfAtRule(sass_if) => {
                let id = self.push_node(AstKind::SassIfAtRule(sass_if));
                self.with_parent(id, NodeFlags::EMPTY, |this| {
                    this.visit_component_value(&sass_if.if_clause.condition);
                    this.visit_simple_block(&sass_if.if_clause.block);
                    for clause in sass_if.else_if_clauses {
                        this.visit_component_value(&clause.condition);
                        this.visit_simple_block(&clause.block);
                    }
                    if let Some(else_block) = &sass_if.else_clause {
                        this.visit_simple_block(else_block);
                    }
                });
            }
            Statement::SassVariableDeclaration(decl) => {
                let id = self.push_node(AstKind::SassVariableDeclaration(decl));
                self.with_parent(id, NodeFlags::IN_DECLARATION_VALUE, |this| {
                    this.visit_component_value(&decl.value);
                });
            }
            Statement::UnknownSassAtRule(rule) => {
                let extra = interpolable_ident_flags(&rule.name);
                let id = self.push_node_with_flags(AstKind::UnknownSassAtRule(rule), extra);
                self.with_parent(id, extra, |this| {
                    this.visit_interpolable_ident(&rule.name);
                    if let Some(prelude) = &rule.prelude {
                        this.with_flags(NodeFlags::IN_AT_RULE_PRELUDE, |inner| {
                            inner.visit_unknown_at_rule_prelude(prelude);
                        });
                    }
                    if let Some(block) = &rule.block {
                        this.visit_simple_block(block);
                    }
                });
            }
        }
    }

    fn visit_simple_block(&mut self, block: &'a SimpleBlock<'a>) {
        let id = self.push_node(AstKind::SimpleBlock(block));
        self.with_parent(id, NodeFlags::EMPTY, |this| {
            for stmt in block.statements {
                this.visit_statement(stmt);
            }
        });
    }

    fn visit_qualified_rule(&mut self, rule: &'a QualifiedRule<'a>) {
        let id = self.push_node(AstKind::QualifiedRule(rule));
        self.with_parent(id, NodeFlags::EMPTY, |this| {
            this.visit_selector_list(&rule.selector);
            this.visit_simple_block(&rule.block);
        });
    }

    fn visit_at_rule(&mut self, at_rule: &'a AtRule<'a>) {
        let is_keyframes = matches!(at_rule.prelude, Some(AtRulePrelude::Keyframes(_)))
            || is_keyframes_at_rule_name(at_rule.name.name);
        let extra = if is_keyframes {
            NodeFlags::IN_KEYFRAMES
        } else {
            NodeFlags::EMPTY
        };
        let id = self.push_node_with_flags(AstKind::AtRule(at_rule), extra);
        self.with_parent(id, extra, |this| {
            this.push_node(AstKind::Ident(&at_rule.name));
            if let Some(prelude) = &at_rule.prelude {
                this.with_flags(NodeFlags::IN_AT_RULE_PRELUDE, |inner| {
                    inner.visit_at_rule_prelude(prelude);
                });
            }
            if let Some(block) = &at_rule.block {
                this.visit_simple_block(block);
            }
        });
    }

    fn visit_at_rule_prelude(&mut self, prelude: &'a AtRulePrelude<'a>) {
        match prelude {
            AtRulePrelude::Charset(s) => {
                self.push_node(AstKind::Str(s));
            }
            AtRulePrelude::ColorProfile(cp) => match cp {
                ColorProfilePrelude::DashedIdent(ident) => self.visit_interpolable_ident(ident),
                ColorProfilePrelude::DeviceCmyk(ident) => {
                    self.push_node(AstKind::Ident(ident));
                }
            },
            AtRulePrelude::Container(container) => {
                let id = self.push_node(AstKind::ContainerPrelude(container));
                self.with_parent(id, NodeFlags::EMPTY, |this| {
                    if let Some(name) = &container.name {
                        this.visit_interpolable_ident(name);
                    }
                    if let Some(cond) = &container.condition {
                        this.visit_container_condition(cond);
                    }
                });
            }
            AtRulePrelude::CounterStyle(ident)
            | AtRulePrelude::FontPaletteValues(ident)
            | AtRulePrelude::PositionTry(ident)
            | AtRulePrelude::Property(ident)
            | AtRulePrelude::ScrollTimeline(ident) => {
                self.visit_interpolable_ident(ident);
            }
            AtRulePrelude::CustomMedia(cm) => {
                let id = self.push_node(AstKind::CustomMedia(cm));
                self.with_parent(id, NodeFlags::EMPTY, |this| {
                    this.visit_interpolable_ident(&cm.name);
                    match &cm.value {
                        CustomMediaValue::MediaQueryList(mql) => this.visit_media_query_list(mql),
                        CustomMediaValue::True(ident) | CustomMediaValue::False(ident) => {
                            this.push_node(AstKind::Ident(ident));
                        }
                    }
                });
            }
            AtRulePrelude::CustomSelector(cs) => {
                let id = self.push_node(AstKind::CustomSelectorPrelude(cs));
                self.with_parent(id, NodeFlags::EMPTY, |this| {
                    this.push_node(AstKind::Ident(&cs.custom_selector.name));
                    this.visit_selector_list(&cs.selector);
                });
            }
            AtRulePrelude::Document(doc) => {
                for matcher in doc.matchers {
                    match matcher {
                        DocumentPreludeMatcher::Url(u) => self.visit_url(u),
                        DocumentPreludeMatcher::Function(f) => self.visit_function(f),
                    }
                }
            }
            AtRulePrelude::FontFeatureValues(ff) => match ff {
                FontFamilyName::Str(s) => self.visit_interpolable_str(s),
                FontFamilyName::Unquoted(unq) => {
                    for ident in unq.idents {
                        self.visit_interpolable_ident(ident);
                    }
                }
            },
            AtRulePrelude::Import(imp) => {
                let id = self.push_node(AstKind::ImportPrelude(imp));
                self.with_parent(id, NodeFlags::EMPTY, |this| {
                    this.visit_import_href(&imp.href);
                    if let Some(layer) = &imp.layer {
                        match layer {
                            ImportPreludeLayer::Empty(ident) => {
                                this.push_node(AstKind::Ident(ident));
                            }
                            ImportPreludeLayer::WithName(func) => this.visit_function(func),
                        }
                    }
                    if let Some(supports) = &imp.supports {
                        match &supports.kind {
                            ImportPreludeSupportsKind::SupportsCondition(cond) => {
                                this.visit_supports_condition(cond);
                            }
                            ImportPreludeSupportsKind::Declaration(decl) => {
                                this.with_flags(NodeFlags::IN_SUPPORTS_DECL, |inner| {
                                    inner.visit_declaration(decl);
                                });
                            }
                        }
                    }
                    if let Some(media) = &imp.media {
                        this.visit_media_query_list(media);
                    }
                    if let Some(modifiers) = &imp.modifiers {
                        for cv in modifiers.values {
                            this.visit_component_value(cv);
                        }
                    }
                });
            }
            AtRulePrelude::Keyframes(kf_name) => match kf_name {
                KeyframesName::Ident(ident) => self.visit_interpolable_ident(ident),
                KeyframesName::Str(s) => self.visit_interpolable_str(s),
                KeyframesName::LessVariable(v) => {
                    self.push_node(AstKind::Ident(&v.name));
                }
                KeyframesName::LessEscapedStr(es) => {
                    self.push_node(AstKind::Str(&es.str));
                }
            },
            AtRulePrelude::Layer(layers) => {
                for layer_name in layers.names {
                    self.visit_layer_name(layer_name);
                }
            }
            AtRulePrelude::LessImport(less_imp) => {
                self.visit_import_href(&less_imp.href);
                for opt in less_imp.options.names {
                    self.push_node(AstKind::Ident(opt));
                }
                if let Some(media) = &less_imp.media {
                    self.visit_media_query_list(media);
                }
            }
            AtRulePrelude::LessPlugin(plugin) => match &plugin.path {
                LessPluginPath::Str(s) => {
                    self.push_node(AstKind::Str(s));
                }
                LessPluginPath::Url(u) => self.visit_url(u),
            },
            AtRulePrelude::Media(mql) => self.visit_media_query_list(mql),
            AtRulePrelude::Namespace(ns) => {
                if let Some(prefix) = &ns.prefix {
                    self.visit_interpolable_ident(prefix);
                }
                match &ns.uri {
                    NamespacePreludeUri::Str(s) => self.visit_interpolable_str(s),
                    NamespacePreludeUri::Url(u) => self.visit_url(u),
                }
            }
            AtRulePrelude::Nest(selectors) => self.visit_selector_list(selectors),
            AtRulePrelude::Page(page_selectors) => {
                for page_sel in page_selectors.selectors {
                    if let Some(name) = &page_sel.name {
                        self.visit_interpolable_ident(name);
                    }
                    for pseudo in page_sel.pseudo {
                        self.visit_interpolable_ident(&pseudo.name);
                    }
                }
            }
            AtRulePrelude::SassAtRoot(at_root) => match &at_root.kind {
                SassAtRootKind::Selector(sel) => self.visit_selector_list(sel),
                SassAtRootKind::Query(q) => {
                    for rule in q.rules {
                        match rule {
                            SassAtRootQueryRule::Ident(id) => self.visit_interpolable_ident(id),
                            SassAtRootQueryRule::Str(s) => self.visit_interpolable_str(s),
                        }
                    }
                }
            },
            AtRulePrelude::SassContent(content) => {
                for arg in content.args {
                    self.visit_component_value(arg);
                }
            }
            AtRulePrelude::SassEach(each) => {
                self.visit_component_value(&each.expr);
            }
            AtRulePrelude::SassExpr(expr) => {
                self.visit_component_value(expr);
            }
            AtRulePrelude::SassExtend(ext) => {
                self.visit_compound_selector_list(&ext.selectors);
            }
            AtRulePrelude::SassFor(sass_for) => {
                self.visit_component_value(&sass_for.start);
                self.visit_component_value(&sass_for.end);
            }
            AtRulePrelude::SassForward(forward) => {
                self.visit_interpolable_str(&forward.path);
                if let Some(cfg) = &forward.config {
                    for item in cfg.items {
                        self.visit_component_value(&item.value);
                    }
                }
            }
            AtRulePrelude::SassFunction(func) => {
                self.push_node(AstKind::Ident(&func.name));
                self.visit_sass_parameters(&func.parameters);
            }
            AtRulePrelude::SassImport(imp) => {
                for path in imp.paths {
                    self.push_node(AstKind::Str(path));
                }
            }
            AtRulePrelude::SassInclude(inc) => {
                if let FunctionName::Ident(ident) = &inc.name {
                    self.visit_interpolable_ident(ident);
                }
                if let Some(args) = &inc.arguments {
                    for arg in args.args {
                        self.visit_component_value(arg);
                    }
                }
                if let Some(content_params) = &inc.content_block_params {
                    self.visit_sass_parameters(&content_params.params);
                }
            }
            AtRulePrelude::SassMixin(mixin) => {
                self.push_node(AstKind::Ident(&mixin.name));
                if let Some(params) = &mixin.parameters {
                    self.visit_sass_parameters(params);
                }
            }
            AtRulePrelude::SassUse(sass_use) => {
                self.visit_interpolable_str(&sass_use.path);
                if let Some(cfg) = &sass_use.config {
                    for item in cfg.items {
                        self.visit_component_value(&item.value);
                    }
                }
            }
            AtRulePrelude::Scope(scope) => {
                let id = self.push_node(AstKind::ScopePrelude(scope));
                self.with_parent(id, NodeFlags::EMPTY, |this| match &**scope {
                    ScopePrelude::StartOnly(start) => {
                        if let Some(sel) = &start.selector {
                            this.visit_selector_list(sel);
                        }
                    }
                    ScopePrelude::EndOnly(end) => {
                        if let Some(sel) = &end.selector {
                            this.visit_selector_list(sel);
                        }
                    }
                    ScopePrelude::Both(both) => {
                        if let Some(sel) = &both.start.selector {
                            this.visit_selector_list(sel);
                        }
                        if let Some(sel) = &both.end.selector {
                            this.visit_selector_list(sel);
                        }
                    }
                });
            }
            AtRulePrelude::Supports(cond) => self.visit_supports_condition(cond),
            AtRulePrelude::Unknown(unk) => self.visit_unknown_at_rule_prelude(unk),
        }
    }

    fn visit_unknown_at_rule_prelude(&mut self, unk: &'a UnknownAtRulePrelude<'a>) {
        let id = self.push_node(AstKind::UnknownAtRulePrelude(unk));
        if let UnknownAtRulePrelude::ComponentValue(cv) = unk {
            self.with_parent(id, NodeFlags::EMPTY, |this| {
                this.visit_component_value(cv);
            });
        }
    }

    fn visit_import_href(&mut self, href: &'a ImportPreludeHref<'a>) {
        match href {
            ImportPreludeHref::Str(s) => self.visit_interpolable_str(s),
            ImportPreludeHref::Url(u) => self.visit_url(u),
            ImportPreludeHref::Function(f) => self.visit_function(f),
        }
    }

    fn visit_layer_name(&mut self, layer: &'a LayerName<'a>) {
        let id = self.push_node(AstKind::LayerName(layer));
        self.with_parent(id, NodeFlags::EMPTY, |this| {
            for ident in layer.idents {
                this.visit_interpolable_ident(ident);
            }
        });
    }

    fn visit_media_query_list(&mut self, mql: &'a MediaQueryList<'a>) {
        let id = self.push_node(AstKind::MediaQueryList(mql));
        self.with_parent(id, NodeFlags::EMPTY, |this| {
            for mq in mql.queries {
                this.visit_media_query(mq);
            }
        });
    }

    fn visit_media_query(&mut self, mq: &'a MediaQuery<'a>) {
        let id = self.push_node(AstKind::MediaQuery(mq));
        self.with_parent(id, NodeFlags::EMPTY, |this| match mq {
            MediaQuery::ConditionOnly(cond) => this.visit_media_condition(cond),
            MediaQuery::WithType(wt) => {
                if let Some(modifier) = &wt.modifier {
                    this.push_node(AstKind::Ident(modifier));
                }
                this.visit_interpolable_ident(&wt.media_type);
                if let Some(after) = &wt.condition {
                    this.visit_media_condition(&after.condition);
                }
            }
            MediaQuery::Function(f) => this.visit_function(f),
            MediaQuery::LessVariable(v) => {
                this.push_node(AstKind::Ident(&v.name));
            }
            MediaQuery::LessNamespaceValue(_) => {}
        });
    }

    fn visit_media_condition(&mut self, cond: &'a MediaCondition<'a>) {
        self.descend(|this| this.visit_media_condition_inner(cond));
    }

    fn visit_media_condition_inner(&mut self, cond: &'a MediaCondition<'a>) {
        let id = self.push_node(AstKind::MediaCondition(cond));
        self.with_parent(id, NodeFlags::EMPTY, |this| {
            for item in cond.conditions {
                let in_parens = match item {
                    MediaConditionKind::MediaInParens(p) => p,
                    MediaConditionKind::And(a) => &a.media_in_parens,
                    MediaConditionKind::Or(o) => &o.media_in_parens,
                    MediaConditionKind::Not(n) => &n.media_in_parens,
                };
                match &in_parens.kind {
                    MediaInParensKind::MediaCondition(nested) => {
                        this.visit_media_condition(nested);
                    }
                    MediaInParensKind::MediaFeature(feature) => {
                        this.visit_media_feature(feature);
                    }
                    MediaInParensKind::GeneralEnclosed(_) => {}
                    MediaInParensKind::Interpolation(ident) => {
                        this.visit_interpolable_ident(ident);
                    }
                }
            }
        });
    }

    fn visit_media_feature(&mut self, feature: &'a MediaFeature<'a>) {
        let id = self.push_node(AstKind::MediaFeature(feature));
        self.with_parent(id, NodeFlags::EMPTY, |this| match feature {
            MediaFeature::Plain(plain) => {
                this.visit_media_feature_name(&plain.name);
                this.visit_component_value(&plain.value);
            }
            MediaFeature::Boolean(boolean) => {
                this.visit_media_feature_name(&boolean.name);
            }
            MediaFeature::Range(range) => {
                this.visit_component_value(&range.left);
                this.visit_component_value(&range.right);
            }
            MediaFeature::RangeInterval(interval) => {
                this.visit_component_value(&interval.left);
                this.visit_media_feature_name(&interval.name);
                this.visit_component_value(&interval.right);
            }
        });
    }

    fn visit_media_feature_name(&mut self, name: &'a MediaFeatureName<'a>) {
        match name {
            MediaFeatureName::Ident(ident) => self.visit_interpolable_ident(ident),
            MediaFeatureName::PostcssSimpleVar(v) => {
                self.push_node(AstKind::Ident(&v.name));
            }
            MediaFeatureName::SassVariable(v) => {
                self.push_node(AstKind::Ident(&v.name));
            }
        }
    }

    fn visit_container_condition(&mut self, cond: &'a ContainerCondition<'a>) {
        self.descend(|this| this.visit_container_condition_inner(cond));
    }

    fn visit_container_condition_inner(&mut self, cond: &'a ContainerCondition<'a>) {
        let id = self.push_node(AstKind::ContainerCondition(cond));
        self.with_parent(id, NodeFlags::EMPTY, |this| {
            for item in cond.conditions {
                let q = match item {
                    ContainerConditionKind::QueryInParens(q) => q,
                    ContainerConditionKind::And(a) => &a.query_in_parens,
                    ContainerConditionKind::Or(o) => &o.query_in_parens,
                    ContainerConditionKind::Not(n) => &n.query_in_parens,
                };
                match &q.kind {
                    QueryInParensKind::ContainerCondition(nested) => {
                        this.visit_container_condition(nested);
                    }
                    QueryInParensKind::SizeFeature(mf) | QueryInParensKind::ScrollState(mf) => {
                        this.visit_media_feature(mf);
                    }
                    QueryInParensKind::StyleQuery(sq) => {
                        this.visit_style_query(sq);
                    }
                    QueryInParensKind::GeneralEnclosed(_) => {}
                }
            }
        });
    }

    fn visit_style_query(&mut self, sq: &'a StyleQuery<'a>) {
        let id = self.push_node(AstKind::StyleQuery(sq));
        self.with_parent(id, NodeFlags::EMPTY, |this| match sq {
            StyleQuery::Condition(cond) => this.visit_style_condition(cond),
            StyleQuery::Feature(decl) => this.visit_declaration(decl),
            StyleQuery::FeatureName(ident) => this.visit_interpolable_ident(ident),
        });
    }

    fn visit_style_condition(&mut self, cond: &'a StyleCondition<'a>) {
        self.descend(|this| this.visit_style_condition_inner(cond));
    }

    fn visit_style_condition_inner(&mut self, cond: &'a StyleCondition<'a>) {
        for item in cond.conditions {
            let in_parens = match item {
                StyleConditionKind::StyleInParens(p) => p,
                StyleConditionKind::And(a) => &a.style_in_parens,
                StyleConditionKind::Or(o) => &o.style_in_parens,
                StyleConditionKind::Not(n) => &n.style_in_parens,
            };
            match &in_parens.kind {
                StyleInParensKind::Condition(nested) => self.visit_style_condition(nested),
                StyleInParensKind::Feature(decl) => self.visit_declaration(decl),
            }
        }
    }

    fn visit_supports_condition(&mut self, cond: &'a SupportsCondition<'a>) {
        self.descend(|this| this.visit_supports_condition_inner(cond));
    }

    fn visit_supports_condition_inner(&mut self, cond: &'a SupportsCondition<'a>) {
        let id = self.push_node(AstKind::SupportsCondition(cond));
        self.with_parent(id, NodeFlags::EMPTY, |this| {
            for item in cond.conditions {
                let in_parens = match item {
                    SupportsConditionKind::Not(n) => &n.condition,
                    SupportsConditionKind::And(a) => &a.condition,
                    SupportsConditionKind::Or(o) => &o.condition,
                    SupportsConditionKind::SupportsInParens(p) => p,
                };
                match &in_parens.kind {
                    SupportsInParensKind::SupportsCondition(nested) => {
                        this.visit_supports_condition(nested);
                    }
                    SupportsInParensKind::Feature(supports_decl) => {
                        let decl_id = this.push_node_with_flags(
                            AstKind::SupportsDecl(supports_decl),
                            NodeFlags::IN_SUPPORTS_DECL,
                        );
                        this.with_parent(decl_id, NodeFlags::IN_SUPPORTS_DECL, |inner| {
                            inner.visit_declaration(&supports_decl.decl);
                        });
                    }
                    SupportsInParensKind::Selector(sel) => this.visit_selector_list(sel),
                    SupportsInParensKind::Function(func) => this.visit_function(func),
                    SupportsInParensKind::GeneralEnclosed(_) => {}
                    SupportsInParensKind::Interpolation(ident) => {
                        this.visit_interpolable_ident(ident);
                    }
                }
            }
        });
    }

    fn visit_declaration(&mut self, decl: &'a Declaration<'a>) {
        let extra = interpolable_ident_flags(&decl.name);
        let id = self.push_node_with_flags(AstKind::Declaration(decl), extra);
        self.with_parent(id, extra, |this| {
            this.visit_interpolable_ident(&decl.name);
            this.with_flags(NodeFlags::IN_DECLARATION_VALUE, |inner| {
                for cv in decl.value {
                    inner.visit_component_value(cv);
                }
            });
            if let Some(imp) = &decl.important {
                this.push_node(AstKind::ImportantAnnotation(imp));
            }
        });
    }

    fn visit_keyframe_selector(&mut self, sel: &'a KeyframeSelector<'a>) {
        let id = self.push_node(AstKind::KeyframeSelector(sel));
        self.with_parent(id, NodeFlags::EMPTY, |this| match sel {
            KeyframeSelector::Ident(ident) => this.visit_interpolable_ident(ident),
            KeyframeSelector::Percentage(pct) => {
                this.visit_percentage(pct);
            }
            KeyframeSelector::TimelineRange(tr) => {
                this.visit_interpolable_ident(&tr.name);
                this.visit_percentage(&tr.percentage);
            }
        });
    }

    fn visit_selector_list(&mut self, list: &'a SelectorList<'a>) {
        self.descend(|this| this.visit_selector_list_inner(list));
    }

    fn visit_selector_list_inner(&mut self, list: &'a SelectorList<'a>) {
        let id = self.push_node(AstKind::SelectorList(list));
        self.with_parent(id, NodeFlags::EMPTY, |this| {
            for complex in list.selectors {
                this.visit_complex_selector(complex);
            }
        });
    }

    fn visit_relative_selector_list(&mut self, list: &'a RelativeSelectorList<'a>) {
        for rel in list.selectors {
            let id = self.push_node(AstKind::RelativeSelector(rel));
            self.with_parent(id, NodeFlags::EMPTY, |this| {
                if let Some(comb) = &rel.combinator {
                    this.push_node(AstKind::Combinator(comb));
                }
                this.visit_complex_selector(&rel.complex_selector);
            });
        }
    }

    fn visit_compound_selector_list(&mut self, list: &'a CompoundSelectorList<'a>) {
        for compound in list.selectors {
            self.visit_compound_selector(compound);
        }
    }

    fn visit_complex_selector(&mut self, complex: &'a ComplexSelector<'a>) {
        let id = self.push_node(AstKind::ComplexSelector(complex));
        self.with_parent(id, NodeFlags::EMPTY, |this| {
            for child in complex.children {
                match child {
                    ComplexSelectorChild::CompoundSelector(compound) => {
                        this.visit_compound_selector(compound);
                    }
                    ComplexSelectorChild::Combinator(comb) => {
                        this.push_node(AstKind::Combinator(comb));
                    }
                }
            }
        });
    }

    fn visit_compound_selector(&mut self, compound: &'a CompoundSelector<'a>) {
        self.descend(|this| this.visit_compound_selector_inner(compound));
    }

    fn visit_compound_selector_inner(&mut self, compound: &'a CompoundSelector<'a>) {
        let id = self.push_node(AstKind::CompoundSelector(compound));
        self.with_parent(id, NodeFlags::EMPTY, |this| {
            for simple in compound.children {
                this.visit_simple_selector(simple);
            }
        });
    }

    fn visit_simple_selector(&mut self, simple: &'a SimpleSelector<'a>) {
        match simple {
            SimpleSelector::Class(cls) => {
                let extra = interpolable_ident_flags(&cls.name);
                let id = self.push_node_with_flags(AstKind::ClassSelector(cls), extra);
                self.with_parent(id, extra, |this| {
                    this.visit_interpolable_ident(&cls.name);
                });
            }
            SimpleSelector::Id(id_sel) => {
                let extra = interpolable_ident_flags(&id_sel.name);
                let id = self.push_node_with_flags(AstKind::IdSelector(id_sel), extra);
                self.with_parent(id, extra, |this| {
                    this.visit_interpolable_ident(&id_sel.name);
                });
            }
            SimpleSelector::Type(ty_sel) => {
                let id = self.push_node(AstKind::TypeSelector(ty_sel));
                self.with_parent(id, NodeFlags::EMPTY, |this| match ty_sel {
                    TypeSelector::TagName(tag) => {
                        let extra = interpolable_ident_flags(&tag.name.name);
                        let tag_id =
                            this.push_node_with_flags(AstKind::TagNameSelector(tag), extra);
                        this.with_parent(tag_id, extra, |inner| {
                            if let Some(prefix) = &tag.name.prefix
                                && let Some(NsPrefixKind::Ident(ns_id)) = &prefix.kind
                            {
                                inner.visit_interpolable_ident(ns_id);
                            }
                            inner.visit_interpolable_ident(&tag.name.name);
                        });
                    }
                    TypeSelector::Universal(univ) => {
                        let univ_id = this.push_node(AstKind::UniversalSelector(univ));
                        this.with_parent(univ_id, NodeFlags::EMPTY, |inner| {
                            if let Some(prefix) = &univ.prefix
                                && let Some(NsPrefixKind::Ident(ns_id)) = &prefix.kind
                            {
                                inner.visit_interpolable_ident(ns_id);
                            }
                        });
                    }
                });
            }
            SimpleSelector::Attribute(attr) => {
                let extra = interpolable_ident_flags(&attr.name.name);
                let id = self.push_node_with_flags(AstKind::AttributeSelector(attr), extra);
                self.with_parent(id, extra, |this| {
                    if let Some(prefix) = &attr.name.prefix
                        && let Some(NsPrefixKind::Ident(ns_id)) = &prefix.kind
                    {
                        this.visit_interpolable_ident(ns_id);
                    }
                    this.visit_interpolable_ident(&attr.name.name);
                    if let Some(val) = &attr.value {
                        match val {
                            AttributeSelectorValue::Ident(id) => this.visit_interpolable_ident(id),
                            AttributeSelectorValue::Str(s) => this.visit_interpolable_str(s),
                            AttributeSelectorValue::Number(n) => {
                                this.push_node(AstKind::Number(n));
                            }
                            AttributeSelectorValue::Dimension(d) => this.visit_dimension(d),
                            AttributeSelectorValue::Percentage(p) => this.visit_percentage(p),
                            AttributeSelectorValue::LessEscapedStr(es) => {
                                this.push_node(AstKind::Str(&es.str));
                            }
                            AttributeSelectorValue::TokenSeq(_) => {}
                        }
                    }
                    if let Some(modifier) = &attr.modifier {
                        this.visit_interpolable_ident(&modifier.ident);
                    }
                });
            }
            SimpleSelector::PseudoClass(pc) => {
                let extra = interpolable_ident_flags(&pc.name);
                let id = self.push_node_with_flags(AstKind::PseudoClassSelector(pc), extra);
                self.with_parent(id, extra, |this| {
                    this.visit_interpolable_ident(&pc.name);
                    if let Some(arg) = &pc.arg {
                        match &arg.kind {
                            PseudoClassSelectorArgKind::CompoundSelectorList(list) => {
                                this.visit_compound_selector_list(list);
                            }
                            PseudoClassSelectorArgKind::Ident(id) => {
                                this.visit_interpolable_ident(id);
                            }
                            PseudoClassSelectorArgKind::LanguageRangeList(lang_list) => {
                                for range in lang_list.ranges {
                                    match range {
                                        LanguageRange::Str(s) => this.visit_interpolable_str(s),
                                        LanguageRange::Ident(id) => {
                                            this.visit_interpolable_ident(id);
                                        }
                                    }
                                }
                            }
                            PseudoClassSelectorArgKind::Nth(nth) => this.visit_nth(nth),
                            PseudoClassSelectorArgKind::Number(n) => {
                                this.push_node(AstKind::Number(n));
                            }
                            PseudoClassSelectorArgKind::RelativeSelectorList(rel_list) => {
                                this.visit_relative_selector_list(rel_list);
                            }
                            PseudoClassSelectorArgKind::SelectorList(sel_list) => {
                                this.visit_selector_list(sel_list);
                            }
                            PseudoClassSelectorArgKind::LessExtendList(ext_list) => {
                                this.visit_less_extend_list(ext_list);
                            }
                            PseudoClassSelectorArgKind::TokenSeq(_) => {}
                        }
                    }
                });
            }
            SimpleSelector::PseudoElement(pe) => {
                let extra = interpolable_ident_flags(&pe.name);
                let id = self.push_node_with_flags(AstKind::PseudoElementSelector(pe), extra);
                self.with_parent(id, extra, |this| {
                    this.visit_interpolable_ident(&pe.name);
                    if let Some(arg) = &pe.arg {
                        match &arg.kind {
                            PseudoElementSelectorArgKind::CompoundSelector(comp) => {
                                this.visit_compound_selector(comp);
                            }
                            PseudoElementSelectorArgKind::CompoundSelectorList(list) => {
                                this.visit_compound_selector_list(list);
                            }
                            PseudoElementSelectorArgKind::Ident(id) => {
                                this.visit_interpolable_ident(id);
                            }
                            PseudoElementSelectorArgKind::IdentList(list) => {
                                for id in list.idents {
                                    this.visit_interpolable_ident(id);
                                }
                            }
                            PseudoElementSelectorArgKind::TokenSeq(_) => {}
                        }
                    }
                });
            }
            SimpleSelector::Nesting(nesting) => {
                let extra = nesting
                    .suffix
                    .as_ref()
                    .map_or(NodeFlags::EMPTY, interpolable_ident_flags);
                let id = self.push_node_with_flags(AstKind::NestingSelector(nesting), extra);
                if let Some(suffix) = &nesting.suffix {
                    self.with_parent(id, extra, |this| {
                        this.visit_interpolable_ident(suffix);
                    });
                }
            }
            SimpleSelector::LessPercentage(pct) => {
                self.visit_percentage(pct);
            }
            SimpleSelector::SassPlaceholder(sp) => {
                self.visit_interpolable_ident(&sp.name);
            }
        }
    }

    fn visit_nth(&mut self, nth: &'a Nth<'a>) {
        let id = self.push_node(AstKind::Nth(nth));
        self.with_parent(id, NodeFlags::EMPTY, |this| {
            match &nth.index {
                NthIndex::Odd(ident) | NthIndex::Even(ident) => {
                    this.push_node(AstKind::Ident(ident));
                }
                NthIndex::Integer(num) => {
                    this.push_node(AstKind::Number(num));
                }
                NthIndex::AnPlusB(anb) => {
                    this.push_node(AstKind::AnPlusB(anb));
                }
            }
            if let Some(matcher) = &nth.matcher
                && let Some(sel_list) = &matcher.selector
            {
                this.visit_selector_list(sel_list);
            }
        });
    }

    fn visit_component_value(&mut self, cv: &'a ComponentValue<'a>) {
        self.descend(|this| this.visit_component_value_inner(cv));
    }

    fn visit_component_value_inner(&mut self, cv: &'a ComponentValue<'a>) {
        match cv {
            ComponentValue::BracketBlock(block) => {
                let id = self.push_node(AstKind::BracketBlock(block));
                self.with_parent(id, NodeFlags::EMPTY, |this| {
                    for item in block.value {
                        this.visit_component_value(item);
                    }
                });
            }
            ComponentValue::Calc(calc) => {
                let id = self.push_node(AstKind::Calc(calc));
                self.with_parent(id, NodeFlags::EMPTY, |this| {
                    this.visit_component_value(&calc.left);
                    this.visit_component_value(&calc.right);
                });
            }
            ComponentValue::CalcParenthesized(paren) => {
                let id = self.push_node(AstKind::CalcParenthesized(paren));
                self.with_parent(id, NodeFlags::EMPTY, |this| {
                    this.visit_component_value(&paren.expr);
                });
            }
            ComponentValue::Delimiter(delim) => {
                self.push_node(AstKind::Delimiter(delim));
            }
            ComponentValue::Dimension(dim) => self.visit_dimension(dim),
            ComponentValue::Function(func) => self.visit_function(func),
            ComponentValue::HexColor(hex) => {
                self.push_node(AstKind::HexColor(hex));
            }
            ComponentValue::IdSelector(id_sel) => {
                let extra = interpolable_ident_flags(&id_sel.name);
                let id = self.push_node_with_flags(AstKind::IdSelector(id_sel), extra);
                self.with_parent(id, extra, |this| {
                    this.visit_interpolable_ident(&id_sel.name);
                });
            }
            ComponentValue::ImportantAnnotation(imp) => {
                self.push_node(AstKind::ImportantAnnotation(imp));
            }
            ComponentValue::InterpolableIdent(ident) => self.visit_interpolable_ident(ident),
            ComponentValue::InterpolableStr(s) => self.visit_interpolable_str(s),
            ComponentValue::LayerName(layer) => self.visit_layer_name(layer),
            ComponentValue::LessAnonymousMixin(mixin) => {
                for param in mixin.params.params {
                    self.visit_less_mixin_parameter(param);
                }
                self.visit_simple_block(&mixin.block);
            }
            ComponentValue::LessBinaryOperation(op) => {
                self.visit_component_value(&op.left);
                self.visit_component_value(&op.right);
            }
            ComponentValue::LessCondition(cond) => self.visit_less_condition(cond),
            ComponentValue::LessDetachedRuleset(detached) => {
                let id = self.push_node_with_flags(
                    AstKind::LessDetachedRuleset(detached),
                    NodeFlags::IN_LESS_DETACHED,
                );
                self.with_parent(id, NodeFlags::IN_LESS_DETACHED, |this| {
                    this.visit_simple_block(&detached.block);
                });
            }
            ComponentValue::LessEscapedStr(es) => {
                self.push_node(AstKind::Str(&es.str));
            }
            ComponentValue::LessJavaScriptSnippet(_) => {}
            ComponentValue::LessList(list) => {
                for el in list.elements {
                    self.visit_component_value(el);
                }
            }
            ComponentValue::LessMixinCall(call) => self.visit_less_mixin_call(call),
            ComponentValue::LessNamespaceValue(_) => {}
            ComponentValue::LessVariableCall(call) => {
                self.push_node(AstKind::Ident(&call.variable.name));
            }
            ComponentValue::LessNegativeValue(neg) => {
                self.visit_component_value(&neg.value);
            }
            ComponentValue::LessParenthesizedOperation(paren) => {
                self.visit_component_value(&paren.operation);
            }
            ComponentValue::LessPercentKeyword(_) => {}
            ComponentValue::LessPropertyVariable(pv) => {
                self.push_node(AstKind::Ident(&pv.name));
            }
            ComponentValue::LessVariable(v) => {
                self.push_node(AstKind::Ident(&v.name));
            }
            ComponentValue::LessVariableVariable(vv) => {
                self.push_node(AstKind::Ident(&vv.variable.name));
            }
            ComponentValue::Number(num) => {
                self.push_node(AstKind::Number(num));
            }
            ComponentValue::Percentage(pct) => self.visit_percentage(pct),
            ComponentValue::Placeholder(ph) => {
                self.push_node_with_flags(AstKind::Placeholder(ph), NodeFlags::HAS_INTERPOLATION);
            }
            ComponentValue::PostcssSimpleVar(v) => {
                self.push_node(AstKind::Ident(&v.name));
            }
            ComponentValue::Ratio(ratio) => {
                let id = self.push_node(AstKind::Ratio(ratio));
                self.with_parent(id, NodeFlags::EMPTY, |this| {
                    this.push_node(AstKind::Number(&ratio.numerator));
                    this.push_node(AstKind::Number(&ratio.denominator));
                });
            }
            ComponentValue::SassArbitraryArgument(arg) => {
                self.visit_component_value(&arg.value);
            }
            ComponentValue::SassBinaryExpression(bin) => {
                self.visit_component_value(&bin.left);
                self.visit_component_value(&bin.right);
            }
            ComponentValue::SassKeywordArgument(kw) => {
                self.visit_component_value(&kw.value);
            }
            ComponentValue::SassList(list) => {
                for el in list.elements {
                    self.visit_component_value(el);
                }
            }
            ComponentValue::SassMap(map) => {
                for item in map.items {
                    self.visit_component_value(&item.key);
                    self.visit_component_value(&item.value);
                }
            }
            ComponentValue::SassQualifiedName(_) => {}
            ComponentValue::SassNestingDeclaration(nesting_decl) => {
                let id = self.push_node(AstKind::SassNestingDeclaration(nesting_decl));
                self.with_parent(id, NodeFlags::EMPTY, |this| {
                    this.visit_simple_block(&nesting_decl.block);
                });
            }
            ComponentValue::SassParenthesizedExpression(paren) => {
                self.visit_component_value(&paren.expr);
            }
            ComponentValue::SassParentSelector(nesting) => {
                self.push_node(AstKind::NestingSelector(nesting));
            }
            ComponentValue::SassUnaryExpression(unary) => {
                self.visit_component_value(&unary.expr);
            }
            ComponentValue::SassVariable(v) => {
                self.push_node(AstKind::Ident(&v.name));
            }
            ComponentValue::TokenWithSpan(_) => {}
            ComponentValue::UnicodeRange(ur) => {
                self.push_node(AstKind::UnicodeRange(ur));
            }
            ComponentValue::Url(url) => self.visit_url(url),
        }
    }

    fn visit_dimension(&mut self, dim: &'a Dimension<'a>) {
        let id = self.push_node(AstKind::Dimension(dim));
        self.with_parent(id, NodeFlags::EMPTY, |this| {
            this.push_node(AstKind::Number(&dim.value));
            this.push_node(AstKind::Ident(&dim.unit));
        });
    }

    fn visit_percentage(&mut self, pct: &'a Percentage) {
        let id = self.push_node(AstKind::Percentage(pct));
        self.with_parent(id, NodeFlags::EMPTY, |this| {
            this.push_node(AstKind::Number(&pct.value));
        });
    }

    fn visit_function(&mut self, func: &'a Function<'a>) {
        let extra = match &func.name {
            FunctionName::Ident(ident) => interpolable_ident_flags(ident),
            _ => NodeFlags::EMPTY,
        };
        let id = self.push_node_with_flags(AstKind::Function(func), extra);
        self.with_parent(id, extra, |this| {
            if let FunctionName::Ident(ident) = &func.name {
                this.visit_interpolable_ident(ident);
            }
            for arg in func.args {
                this.visit_component_value(arg);
            }
        });
    }

    fn visit_url(&mut self, url: &'a Url<'a>) {
        let extra = match &url.value {
            Some(UrlValue::SassInterpolated(_)) => NodeFlags::HAS_INTERPOLATION,
            Some(UrlValue::Str(s)) => interpolable_str_flags(s),
            _ => NodeFlags::EMPTY,
        };
        let id = self.push_node_with_flags(AstKind::Url(url), extra);
        self.with_parent(id, extra, |this| {
            this.push_node(AstKind::Ident(&url.name));
            if let Some(val) = &url.value {
                match val {
                    UrlValue::Raw(_) => {}
                    UrlValue::SassInterpolated(interp) => {
                        for el in interp.elements {
                            if let SassInterpolatedUrlElement::Expression(expr) = el {
                                this.visit_component_value(&expr.expr);
                            }
                        }
                    }
                    UrlValue::Str(s) => this.visit_interpolable_str(s),
                    UrlValue::LessEscapedStr(es) => {
                        this.push_node(AstKind::Str(&es.str));
                    }
                }
            }
            for modifier in url.modifiers {
                match modifier {
                    UrlModifier::Ident(id) => this.visit_interpolable_ident(id),
                    UrlModifier::Function(f) => this.visit_function(f),
                }
            }
        });
    }

    fn visit_interpolable_ident(&mut self, ident: &'a InterpolableIdent<'a>) {
        let extra = interpolable_ident_flags(ident);
        let id = self.push_node_with_flags(AstKind::InterpolableIdent(ident), extra);
        self.with_parent(id, extra, |this| match ident {
            InterpolableIdent::Literal(lit) => {
                this.push_node(AstKind::Ident(lit));
            }
            InterpolableIdent::SassInterpolated(sass) => {
                for el in sass.elements {
                    match el {
                        SassInterpolatedIdentElement::Expression(expr) => {
                            this.visit_component_value(&expr.expr);
                        }
                        SassInterpolatedIdentElement::Placeholder(ph) => {
                            this.push_node_with_flags(
                                AstKind::Placeholder(ph),
                                NodeFlags::HAS_INTERPOLATION,
                            );
                        }
                        SassInterpolatedIdentElement::Static(_) => {}
                    }
                }
            }
            InterpolableIdent::LessInterpolated(_) => {}
            InterpolableIdent::Placeholder(ph) => {
                this.push_node_with_flags(AstKind::Placeholder(ph), NodeFlags::HAS_INTERPOLATION);
            }
        });
    }

    fn visit_interpolable_str(&mut self, s: &'a InterpolableStr<'a>) {
        let extra = interpolable_str_flags(s);
        let id = self.push_node_with_flags(AstKind::InterpolableStr(s), extra);
        self.with_parent(id, extra, |this| match s {
            InterpolableStr::Literal(lit) => {
                this.push_node(AstKind::Str(lit));
            }
            InterpolableStr::SassInterpolated(sass) => {
                for el in sass.elements {
                    if let SassInterpolatedStrElement::Expression(expr) = el {
                        this.visit_component_value(&expr.expr);
                    }
                }
            }
            InterpolableStr::LessInterpolated(_) => {}
        });
    }

    fn visit_sass_parameters(&mut self, params: &'a SassParameters<'a>) {
        for param in params.params {
            if let Some(default_val) = &param.default_value {
                self.visit_component_value(&default_val.value);
            }
        }
    }

    fn visit_less_mixin_call(&mut self, call: &'a LessMixinCall<'a>) {
        if let Some(args) = &call.args {
            for arg in args.args {
                match arg {
                    LessMixinArgument::Named(named) => self.visit_component_value(&named.value),
                    LessMixinArgument::Value(cv) => self.visit_component_value(cv),
                    LessMixinArgument::Variadic(_) => {}
                }
            }
        }
        if let Some(imp) = &call.important {
            self.push_node(AstKind::ImportantAnnotation(imp));
        }
    }

    fn visit_less_mixin_parameter(&mut self, param: &'a LessMixinParameter<'a>) {
        match param {
            LessMixinParameter::Named(named) => {
                if let Some(default_val) = &named.value {
                    self.visit_component_value(&default_val.value);
                }
            }
            LessMixinParameter::Unnamed(unnamed) => {
                self.visit_component_value(&unnamed.value);
            }
            LessMixinParameter::Variadic(_) => {}
        }
    }

    fn visit_less_conditions(&mut self, conds: &'a LessConditions<'a>) {
        for cond in conds.conditions {
            self.visit_less_condition(cond);
        }
    }

    fn visit_less_condition(&mut self, cond: &'a LessCondition<'a>) {
        self.descend(|this| this.visit_less_condition_inner(cond));
    }

    fn visit_less_condition_inner(&mut self, cond: &'a LessCondition<'a>) {
        match cond {
            LessCondition::Binary(bin) => {
                self.visit_less_condition(&bin.left);
                self.visit_less_condition(&bin.right);
            }
            LessCondition::Negated(neg) => self.visit_less_condition(&neg.condition),
            LessCondition::Parenthesized(paren) => self.visit_less_condition(&paren.condition),
            LessCondition::Value(cv) => self.visit_component_value(cv),
        }
    }

    fn visit_less_extend_list(&mut self, list: &'a LessExtendList<'a>) {
        for ext in list.elements {
            self.visit_complex_selector(&ext.selector);
        }
    }
}

/// File-level symbol table for `@keyframes`, `@custom-media`, and `--custom-properties`.
///
/// Constructed lazily via `OnceCell` only when a rule (e.g. `no-unknown-animations`,
/// `value-no-unknown-custom-properties`, `no-duplicate-at-import-rules`) queries it,
/// or when pre-building symbol tables from Stylelint `referenceFiles`.
#[derive(Debug, Clone, Default)]
pub struct CssSymbolTable {
    /// `@keyframes <name>` declarations mapped to their `AtRule` spans.
    pub keyframes: HashMap<String, Vec<Span>>,
    /// `@custom-media <name>` declarations mapped to their `CustomMedia` spans.
    pub custom_media: HashMap<String, Vec<Span>>,
    /// `--custom-property` declarations mapped to their `Declaration` spans.
    pub custom_properties: HashMap<String, Vec<Span>>,
}

impl CssSymbolTable {
    /// Builds the symbol table from an indexed `AstNodes` arena.
    #[must_use]
    pub fn build(nodes: &AstNodes<'_>) -> Self {
        let mut table = Self::default();
        for node in nodes.iter() {
            match node.kind() {
                AstKind::AtRule(at_rule) => {
                    if let Some(AtRulePrelude::Keyframes(kf_name)) = &at_rule.prelude {
                        let name = match kf_name {
                            KeyframesName::Ident(InterpolableIdent::Literal(ident)) => {
                                Some(ident.name)
                            }
                            KeyframesName::Str(InterpolableStr::Literal(s)) => Some(s.value),
                            _ => None,
                        };
                        if let Some(name) = name {
                            table
                                .keyframes
                                .entry(name.to_string())
                                .or_default()
                                .push(at_rule.span);
                        }
                    }
                }
                AstKind::CustomMedia(cm) => {
                    if let InterpolableIdent::Literal(ident) = &cm.name {
                        table
                            .custom_media
                            .entry(ident.name.to_string())
                            .or_default()
                            .push(cm.span);
                    }
                }
                AstKind::Declaration(decl) => {
                    if let InterpolableIdent::Literal(ident) = &decl.name
                        && !decl.name_prefix
                        && !decl.name_suffix
                        && ident.name.starts_with("--")
                    {
                        table
                            .custom_properties
                            .entry(ident.name.to_string())
                            .or_default()
                            .push(decl.span);
                    }
                }
                _ => {}
            }
        }
        table
    }

    /// Merges symbols from another `CssSymbolTable` (used for Stylelint `referenceFiles`).
    #[allow(dead_code)]
    pub fn merge(&mut self, other: &Self) {
        for (k, spans) in &other.keyframes {
            self.keyframes
                .entry(k.clone())
                .or_default()
                .extend_from_slice(spans);
        }
        for (k, spans) in &other.custom_media {
            self.custom_media
                .entry(k.clone())
                .or_default()
                .extend_from_slice(spans);
        }
        for (k, spans) in &other.custom_properties {
            self.custom_properties
                .entry(k.clone())
                .or_default()
                .extend_from_slice(spans);
        }
    }

    /// Returns `true` if a `@keyframes` with `name` is declared.
    #[inline]
    #[allow(dead_code)]
    #[must_use]
    pub fn has_keyframes(&self, name: &str) -> bool {
        self.keyframes.contains_key(name)
    }

    /// Returns `true` if a `@custom-media` with `name` is declared.
    #[inline]
    #[allow(dead_code)]
    #[must_use]
    pub fn has_custom_media(&self, name: &str) -> bool {
        self.custom_media.contains_key(name)
    }

    /// Returns `true` if a `--custom-property` with `name` is declared.
    #[inline]
    #[allow(dead_code)]
    #[must_use]
    pub fn has_custom_property(&self, name: &str) -> bool {
        self.custom_properties.contains_key(name)
    }
}

/// Complete semantic representation of a parsed CSS/SCSS/Less file.
///
/// Exposed to rules via `Deref` on `LintContext`.
// Remove the `allow` when `CssSemantic::build` is called by the engine (step 7).
#[allow(dead_code)]
pub struct CssSemantic<'a> {
    source_text: &'a str,
    syntax: Syntax,
    stylesheet: &'a Stylesheet<'a>,
    recoverable_errors: &'a [oxc_css_parser::error::Error],
    comments: &'a [Comment<'a>],
    nodes: AstNodes<'a>,
    line_index: LineIndex,
    symbols: OnceCell<CssSymbolTable>,
}

// Remove the `allow` when `CssSemantic::build` is called by the engine (step 7).
#[allow(dead_code)]
impl<'a> CssSemantic<'a> {
    /// Builds `CssSemantic` from a parsed `Stylesheet`, source text, comments, and parser errors.
    #[must_use]
    pub fn build(
        source_text: &'a str,
        syntax: Syntax,
        stylesheet: &'a Stylesheet<'a>,
        comments: &'a [Comment<'a>],
        recoverable_errors: &'a [oxc_css_parser::error::Error],
    ) -> Self {
        let nodes = CssSemanticBuilder::build_nodes(stylesheet);
        let line_index = LineIndex::new(source_text);
        Self {
            source_text,
            syntax,
            stylesheet,
            recoverable_errors,
            comments,
            nodes,
            line_index,
            symbols: OnceCell::new(),
        }
    }

    /// Builds `CssSemantic` reusing a precomputed `LineIndex`.
    #[must_use]
    #[allow(dead_code)]
    pub fn with_line_index(
        source_text: &'a str,
        syntax: Syntax,
        stylesheet: &'a Stylesheet<'a>,
        comments: &'a [Comment<'a>],
        recoverable_errors: &'a [oxc_css_parser::error::Error],
        line_index: LineIndex,
    ) -> Self {
        let nodes = CssSemanticBuilder::build_nodes(stylesheet);
        Self {
            source_text,
            syntax,
            stylesheet,
            recoverable_errors,
            comments,
            nodes,
            line_index,
            symbols: OnceCell::new(),
        }
    }

    /// Raw source text of the linted file.
    #[inline]
    #[must_use]
    pub const fn source_text(&self) -> &'a str {
        self.source_text
    }

    /// Syntax mode used to parse the file (CSS, SCSS, Less).
    #[inline]
    #[must_use]
    pub const fn syntax(&self) -> Syntax {
        self.syntax
    }

    /// Root `Stylesheet` AST node.
    #[inline]
    #[must_use]
    pub const fn stylesheet(&self) -> &'a Stylesheet<'a> {
        self.stylesheet
    }

    /// Recoverable parser errors emitted by `oxc_css_parser`.
    #[inline]
    #[allow(dead_code)]
    #[must_use]
    pub const fn recoverable_errors(&self) -> &'a [oxc_css_parser::error::Error] {
        self.recoverable_errors
    }

    /// Extracted comments in source order.
    #[inline]
    #[must_use]
    pub const fn comments(&self) -> &'a [Comment<'a>] {
        self.comments
    }

    /// Returns all comments whose spans fall within `[start, end]` (`O(log comments)`).
    #[inline]
    #[must_use]
    #[allow(dead_code)]
    pub fn comments_in_range(&self, start: u32, end: u32) -> &'a [Comment<'a>] {
        let start_idx = self.comments.partition_point(|c| c.span.start < start);
        let end_idx = self.comments.partition_point(|c| c.span.end <= end);
        if start_idx < end_idx {
            &self.comments[start_idx..end_idx]
        } else {
            &[]
        }
    }

    /// Flattened indexed AST arena.
    #[inline]
    #[must_use]
    pub const fn nodes(&self) -> &AstNodes<'a> {
        &self.nodes
    }

    /// Line/column lookup index (`O(log lines)`).
    #[inline]
    #[must_use]
    pub const fn line_index(&self) -> &LineIndex {
        &self.line_index
    }

    /// Returns the source slice corresponding to `span`.
    #[inline]
    #[must_use]
    #[allow(dead_code)]
    pub fn span_text(&self, span: Span) -> &'a str {
        let start = (span.start as usize).min(self.source_text.len());
        let end = (span.end as usize).min(self.source_text.len());
        if start <= end {
            &self.source_text[start..end]
        } else {
            ""
        }
    }

    /// Lazily builds and returns the file-level symbol table (`@keyframes`, `@custom-media`, `--custom-properties`).
    #[inline]
    #[allow(dead_code)]
    #[must_use]
    pub fn symbols(&self) -> &CssSymbolTable {
        self.symbols
            .get_or_init(|| CssSymbolTable::build(&self.nodes))
    }
}

#[inline]
fn is_keyframes_at_rule_name(name: &str) -> bool {
    name.eq_ignore_ascii_case("keyframes")
        || (name.starts_with('-')
            && name
                .as_bytes()
                .get(name.len().saturating_sub(10)..)
                .is_some_and(|suffix| suffix.eq_ignore_ascii_case(b"-keyframes")))
}

#[inline]
fn interpolable_ident_flags(ident: &InterpolableIdent<'_>) -> NodeFlags {
    match ident {
        InterpolableIdent::Literal(_) => NodeFlags::EMPTY,
        InterpolableIdent::SassInterpolated(_)
        | InterpolableIdent::LessInterpolated(_)
        | InterpolableIdent::Placeholder(_) => NodeFlags::HAS_INTERPOLATION,
    }
}

#[inline]
fn interpolable_str_flags(s: &InterpolableStr<'_>) -> NodeFlags {
    match s {
        InterpolableStr::Literal(_) => NodeFlags::EMPTY,
        InterpolableStr::SassInterpolated(_) | InterpolableStr::LessInterpolated(_) => {
            NodeFlags::HAS_INTERPOLATION
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxc_css_parser::{Allocator, ParserBuilder, Syntax};
    use std::mem::size_of;

    #[test]
    fn memory_layout_invariants() {
        assert_eq!(size_of::<AstType>(), 1);
        assert_eq!(size_of::<AstTypesBitset>(), 8);
        assert_eq!(size_of::<AstKind<'_>>(), 16);
        assert_eq!(size_of::<AstNodeId>(), 4);
        assert_eq!(size_of::<NodeFlags>(), 1);
        assert_eq!(size_of::<AstNode<'_>>(), 32);
        assert!((AST_TYPE_MAX as usize) < 64);
        assert_eq!(AST_TYPE_COUNT, 64);
    }

    #[test]
    fn ast_type_all_discriminants_are_contiguous() {
        for (expected_idx, &ty) in AstType::ALL.iter().enumerate() {
            assert_eq!(ty.as_usize(), expected_idx);
            assert_eq!(ty.as_u8() as usize, expected_idx);
        }
    }

    #[test]
    fn bitset_const_construction_and_lookup() {
        const MASK: AstTypesBitset = AstTypesBitset::from_types(&[
            AstType::Declaration,
            AstType::MediaFeature,
            AstType::Function,
            AstType::Placeholder,
        ]);

        assert!(!MASK.is_empty());
        assert_eq!(MASK.len(), 4);
        assert!(MASK.has(AstType::Declaration));
        assert!(MASK.has(AstType::MediaFeature));
        assert!(MASK.has(AstType::Function));
        assert!(MASK.has(AstType::Placeholder));
        assert!(!MASK.has(AstType::Stylesheet));
        assert!(!MASK.has(AstType::HexColor));

        let collected: Vec<usize> = MASK.iter().collect();
        assert_eq!(
            collected,
            vec![
                AstType::Declaration.as_usize(),
                AstType::MediaFeature.as_usize(),
                AstType::Function.as_usize(),
                AstType::Placeholder.as_usize(),
            ]
        );
    }

    #[test]
    fn bitset_all_and_intersections() {
        let all = AstTypesBitset::all();
        assert_eq!(all.len() as usize, AST_TYPE_COUNT);

        for &ty in AstType::ALL {
            assert!(all.has(ty));
            let single = AstTypesBitset::new().with(ty);
            assert!(all.intersects(&single));
            assert!(single.has(ty));
            assert_eq!(single.len(), 1);
        }

        let a = AstTypesBitset::from_types(&[AstType::AtRule, AstType::SelectorList]);
        let b = AstTypesBitset::from_types(&[AstType::Declaration, AstType::HexColor]);
        assert!(!a.intersects(&b));

        let combined = a.union(b);
        assert_eq!(combined.len(), 4);
        assert!(combined.intersects(&a));
        assert!(combined.intersects(&b));
    }

    #[test]
    fn builder_populates_preludes_values_and_context_flags() {
        let source = r#"
            @media screen and (min-width: 768px) {
                .card > #hero:not(.hidden) {
                    color: rgb(255 0 128 / 50%);
                    background: #fff !important;
                }
            }
            @-webkit-keyframes fade {
                from { opacity: 0; }
                100% { opacity: 1; }
            }
        "#;

        let allocator = Allocator::default();
        let mut parser = ParserBuilder::new(&allocator, source)
            .syntax(Syntax::Css)
            .build();
        let stylesheet = parser.parse::<Stylesheet>().unwrap();
        let nodes = CssSemanticBuilder::build_nodes(&stylesheet);

        assert!(!nodes.is_empty());
        assert_eq!(nodes[AstNodeId::ROOT].ty(), AstType::Stylesheet);
        assert_eq!(nodes[AstNodeId::ROOT].parent(), None);

        let present = nodes.present_types();
        for expected in [
            AstType::Stylesheet,
            AstType::AtRule,
            AstType::MediaQueryList,
            AstType::MediaQuery,
            AstType::MediaCondition,
            AstType::MediaFeature,
            AstType::QualifiedRule,
            AstType::SelectorList,
            AstType::ComplexSelector,
            AstType::CompoundSelector,
            AstType::Combinator,
            AstType::ClassSelector,
            AstType::IdSelector,
            AstType::PseudoClassSelector,
            AstType::Declaration,
            AstType::Function,
            AstType::Dimension,
            AstType::Percentage,
            AstType::Number,
            AstType::HexColor,
            AstType::ImportantAnnotation,
            AstType::KeyframeBlock,
            AstType::KeyframeSelector,
        ] {
            assert!(
                present.has(expected),
                "expected {:?} to be present in AstNodes",
                expected
            );
        }

        // Verify `min-width: 768px` Dimension inside `@media` has `IN_AT_RULE_PRELUDE`.
        let dim_node = nodes
            .iter()
            .find(|n| n.ty() == AstType::Dimension)
            .expect("expected 768px Dimension node");
        assert!(dim_node.flags().in_at_rule_prelude());
        assert!(!dim_node.flags().in_declaration_value());

        // Verify `#fff` HexColor has `IN_DECLARATION_VALUE` and ancestor chain reaches `Stylesheet`.
        let hex_node = nodes
            .iter()
            .find(|n| n.ty() == AstType::HexColor)
            .expect("expected #fff HexColor node");
        assert!(hex_node.flags().in_declaration_value());
        assert!(!hex_node.flags().in_keyframes());

        let ancestor_types: Vec<AstType> =
            nodes.ancestors(hex_node.id()).map(AstNode::ty).collect();
        assert_eq!(ancestor_types.first().copied(), Some(AstType::Declaration));
        assert_eq!(ancestor_types.last().copied(), Some(AstType::Stylesheet));

        // Verify declarations inside `@-webkit-keyframes` carry `IN_KEYFRAMES`.
        let keyframe_decls: Vec<&AstNode<'_>> = nodes
            .iter()
            .filter(|n| n.ty() == AstType::Declaration && n.flags().in_keyframes())
            .collect();
        assert_eq!(keyframe_decls.len(), 2);
    }

    #[test]
    fn semantic_builds_lazy_symbol_table_and_comments() {
        let source = r#"
              /* header comment */
              @custom-media --small-viewport (max-width: 30em);
              @keyframes slide-in {
                  from { transform: translateX(0); }
                  to { transform: translateX(100%); }
              }
              :root {
                  --brand-color: #ff0000;
              }
          "#;

        let allocator = Allocator::default();
        let mut parser = ParserBuilder::new(&allocator, source)
            .syntax(Syntax::Css)
            .build();
        let stylesheet = parser.parse::<Stylesheet>().unwrap();
        let semantic = CssSemantic::build(source, Syntax::Css, &stylesheet, &[], &[]);

        assert!(
            semantic.symbols.get().is_none(),
            "symbol table must be lazy"
        );

        let symbols = semantic.symbols();
        assert!(symbols.has_keyframes("slide-in"));
        assert!(symbols.has_custom_media("--small-viewport"));
        assert!(symbols.has_custom_property("--brand-color"));
        assert!(!symbols.has_keyframes("non-existent"));
        assert!(semantic.symbols.get().is_some());
    }

    #[test]
    fn descendants_cover_exactly_the_subtree() {
        let source = "a:not([x]) [y] { color: red } b[z] {}";
        let allocator = Allocator::default();
        let mut parser = ParserBuilder::new(&allocator, source)
            .syntax(Syntax::Css)
            .build();
        let stylesheet = parser.parse::<Stylesheet>().unwrap();
        let nodes = CssSemanticBuilder::build_nodes(&stylesheet);

        let first_rule = nodes
            .iter()
            .find(|n| n.ty() == AstType::QualifiedRule)
            .unwrap();
        let attributes = nodes
            .descendants(first_rule.id())
            .filter(|n| n.ty() == AstType::AttributeSelector)
            .count();
        assert_eq!(attributes, 2, "`[z]` belongs to the next rule");

        let last = nodes.as_slice().last().unwrap();
        assert_eq!(nodes.descendants(last.id()).count(), 0);
        assert_eq!(nodes.descendants(AstNodeId::ROOT).count(), nodes.len() - 1);
    }

    #[test]
    fn rule_selector_covers_less_guards_and_skips_preludes() {
        fn attribute_has_rule_selector(source: &str, syntax: Syntax) -> bool {
            let allocator = Allocator::default();
            let mut parser = ParserBuilder::new(&allocator, source)
                .syntax(syntax)
                .build();
            let stylesheet = parser.parse::<Stylesheet>().unwrap();
            let nodes = CssSemanticBuilder::build_nodes(&stylesheet);
            let attribute = nodes
                .iter()
                .find(|n| n.ty() == AstType::AttributeSelector)
                .unwrap();
            nodes.rule_selector(attribute.id()).is_some()
        }

        assert!(attribute_has_rule_selector("a:not([x]) {}", Syntax::Css));
        assert!(attribute_has_rule_selector(
            "a[x] when (@mode = huge) {}",
            Syntax::Less
        ));
        assert!(!attribute_has_rule_selector(
            "@scope (.a[x]) {}",
            Syntax::Css
        ));
    }

    #[test]
    fn ordinary_input_is_not_truncated() {
        let source = "a:not(:is(.b, .c)) { color: calc(1px + 2px * 3) }";
        let allocator = Allocator::default();
        let mut parser = ParserBuilder::new(&allocator, source)
            .syntax(Syntax::Css)
            .build();
        let stylesheet = parser.parse::<Stylesheet>().unwrap();
        let nodes = CssSemanticBuilder::build_nodes(&stylesheet);
        assert!(!nodes.is_truncated());
    }

    #[test]
    fn declarations_inside_preludes_are_marked_as_prelude() {
        // PostCSS sees these as at-rule `params`, not as `decl` nodes (S2).
        let source = "@supports (opacity: 50%) {}\n\
                      @container style(--x: 1) {}\n\
                      @media print { a { color: red } }";
        let allocator = Allocator::default();
        let mut parser = ParserBuilder::new(&allocator, source)
            .syntax(Syntax::Css)
            .build();
        let stylesheet = parser.parse::<Stylesheet>().unwrap();
        let nodes = CssSemanticBuilder::build_nodes(&stylesheet);

        let (in_prelude, real): (Vec<_>, Vec<_>) = nodes
            .iter()
            .filter(|n| n.ty() == AstType::Declaration)
            .partition::<Vec<&AstNode<'_>>, _>(|n| n.flags().in_at_rule_prelude());
        assert_eq!(in_prelude.len(), 2, "`opacity` and `--x` are prelude text");
        assert_eq!(real.len(), 1, "`color: red` is a real declaration");
    }
}
