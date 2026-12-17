use crate::lint::{
    context::LintContext,
    semantic::{AstNode, AstTypesBitset},
};

/// High-level category of a lint rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuleCategory {
    /// Rules that catch invalid, unknown, or broken CSS syntax (`*-no-unknown`, `*-no-invalid`).
    Correctness,
    /// Rules that catch likely mistakes, overrides, or duplicates (`no-duplicate-*`).
    Suspicious,
    /// Rules that enforce stylistic conventions and notations (`*-notation`, `*-pattern`, `*-case`).
    Style,
    /// Rules that restrict specific CSS features (`*-no-vendor-prefix`, `*-allowed-list`, `*-disallowed-list`).
    Restriction,
}

/// Auto-fixing capability of a lint rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuleFixMeta {
    /// Rule does not provide auto-fixes.
    None,
    /// Auto-fix is planned but not yet implemented.
    FixPending,
    /// Rule provides safe auto-fixes.
    Fixable,
    /// Rule provides auto-fixes under certain conditions or options.
    Conditional,
}

/// Static metadata and documentation associated with a lint rule.
pub trait RuleMeta {
    /// Kebab-case key used in a configuration's `rules` object.
    const NAME: &'static str;
    /// Kind of problem the rule reports.
    const CATEGORY: RuleCategory;
    /// Whether the rule can emit edits for the autofix engine.
    const FIX: RuleFixMeta = RuleFixMeta::None;
    /// Whether the rule is enabled by the recommended preset.
    const IS_RECOMMENDED: bool = false;
    /// Optional one-line summary, separate from the full reference.
    const SHORT_DESCRIPTION: &'static str = "";

    /// Returns the rule's reference in Markdown when documentation is provided.
    fn documentation() -> Option<&'static str> {
        None
    }
}

/// Defines a rule type and its [`rules::RuleMeta`](crate::rules::RuleMeta) implementation.
///
/// The leading doc comments are published on the type and returned by
/// [`RuleMeta::documentation`]. The generated `NAME` identifies the rule in
/// configuration and diagnostics; the macro does not implement the rule's lint callbacks.
///
/// # Examples
///
/// ```
/// use oslint::{define_oslint_rule, rules::{RuleCategory, RuleFixMeta, RuleMeta}};
///
/// define_oslint_rule! {
///     /// Flag empty widget blocks.
///     "widget-no-empty", correctness, fix = conditional, recommended = true;
///     pub struct WidgetNoEmpty;
/// }
///
/// assert_eq!(WidgetNoEmpty::NAME, "widget-no-empty");
/// assert_eq!(WidgetNoEmpty::CATEGORY, RuleCategory::Correctness);
/// assert_eq!(WidgetNoEmpty::FIX, RuleFixMeta::Conditional);
/// assert!(WidgetNoEmpty::documentation().unwrap().contains("empty widget blocks"));
/// ```
#[macro_export]
macro_rules! define_oslint_rule {
    (
        $(#[doc = $doc:literal])+
        $rule_name:literal, $category:ident
        $(, fix = $fix:ident)?
        $(, recommended = $recommended:literal)?
        $(, short_description = $short_desc:literal)?
        $(,)?;
        $(#[$attr:meta])* $vis:vis struct $struct_name:ident $($body:tt)*
    ) => {
        $(#[doc = $doc])+
        #[doc(alias = $rule_name)]
        $(#[$attr])*
        $vis struct $struct_name $($body)*

        $crate::declare_stx_lint! {
            $(#[doc = $doc])+
            $struct_name, $rule_name, $category
            $(, fix = $fix)?
            $(, recommended = $recommended)?
            $(, short_description = $short_desc)?
        }
    };
}

/// Implements rule metadata for an existing type. Use [`define_oslint_rule!`] for new rule types.
#[macro_export]
macro_rules! declare_stx_lint {
    (
        $(#[doc = $doc:literal])*
        $struct_name:ident,
        $rule_name:literal,
        $category:ident
        $(, fix = $fix:ident)?
        $(, recommended = $recommended:literal)?
        $(, short_description = $short_desc:literal)?
        $(,)?
    ) => {
        impl $crate::rules::RuleMeta for $struct_name {
            const NAME: &'static str = $rule_name;
            const CATEGORY: $crate::rules::RuleCategory = $crate::declare_stx_lint!(@category $category);
            $(const FIX: $crate::rules::RuleFixMeta = $crate::declare_stx_lint!(@fix $fix);)?
            $(const IS_RECOMMENDED: bool = $recommended;)?
            $(const SHORT_DESCRIPTION: &'static str = $short_desc;)?

            fn documentation() -> Option<&'static str> {
                Some(concat!($($doc, "\n"),*))
            }
        }

        impl $struct_name {
            pub const NAME: &'static str = $rule_name;
        }
    };

    (@category correctness) => { $crate::rules::RuleCategory::Correctness };
    (@category suspicious) => { $crate::rules::RuleCategory::Suspicious };
    (@category style) => { $crate::rules::RuleCategory::Style };
    (@category restriction) => { $crate::rules::RuleCategory::Restriction };

    (@fix none) => { $crate::rules::RuleFixMeta::None };
    (@fix pending) => { $crate::rules::RuleFixMeta::FixPending };
    (@fix fix) => { $crate::rules::RuleFixMeta::Fixable };
    (@fix conditional) => { $crate::rules::RuleFixMeta::Conditional };
}

/// Bitflags describing which execution entrypoints a [`CssRule`] implements.
///
/// Mirrors `oxc_linter::rule::RuleRunFunctionsImplemented`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct RuleRunFunctionsImplemented(u8);

impl RuleRunFunctionsImplemented {
    /// Rule implements neither `run` nor `run_once`.
    pub const EMPTY: Self = Self(0);
    /// Rule implements per-node `run`.
    pub const RUN: Self = Self(1 << 0);
    /// Rule implements per-stylesheet `run_once`.
    pub const RUN_ONCE: Self = Self(1 << 1);
    /// Rule implements both `run` and `run_once`.
    pub const BOTH: Self = Self(Self::RUN.0 | Self::RUN_ONCE.0);

    #[inline]
    pub const fn bits(self) -> u8 {
        self.0
    }

    #[inline]
    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    #[inline]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    #[inline]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }
}

const _: () = assert!(std::mem::size_of::<RuleRunFunctionsImplemented>() == 1);

/// Static-dispatch rule trait for `oslint`.
///
/// Follows the `oxc_linter::Rule` design:
/// - `from_configuration`: deserializes primary & secondary Stylelint JSON options.
/// - `run`: invoked only for AST nodes matching [`RuleRunner::NODE_TYPES`].
/// - `run_once`: invoked once per stylesheet (for rules operating on `CssSymbolTable`,
///   `comments`, `recoverable_errors`, or whole-file invariants).
/// - `should_run`: fast pre-check before registering the rule in `RULE_BUCKETS` for a file.
pub trait CssRule: RuleMeta + Sized {
    /// Constructs the rule from Stylelint primary and optional secondary configuration values.
    ///
    /// Returns `None` if the configuration disables the rule (`false` / `null`) or is invalid.
    /// The caller must not fall back to another engine in that case; use
    /// [`RuleEnum::is_registered`] to tell "unknown rule" from "disabled rule".
    fn from_configuration(
        primary: Option<&serde_json::Value>,
        secondary: Option<&serde_json::Value>,
    ) -> Option<Self>;

    /// Invoked for each AST node whose [`AstType`](crate::lint::semantic::AstType) is present
    /// in [`RuleRunner::NODE_TYPES`].
    #[inline]
    fn run<'a>(&self, _node: &AstNode<'a>, _ctx: &mut LintContext<'a>) {}

    /// Invoked once per stylesheet before/after AST node dispatch.
    #[inline]
    fn run_once<'a>(&self, _ctx: &mut LintContext<'a>) {}

    /// Fast pre-check determining whether this rule needs to run on the current file.
    #[inline]
    fn should_run(&self, _ctx: &LintContext<'_>) -> bool {
        true
    }
}

/// Static dispatch metadata associating a [`CssRule`] with the exact [`AstTypesBitset`]
/// it subscribes to and the [`RuleRunFunctionsImplemented`] bitflags it uses.
pub trait RuleRunner: CssRule {
    /// Bitset of [`AstType`](crate::lint::semantic::AstType)s this rule's `run` method inspects,
    /// or `None` if the rule runs on any node (when `RUN` is set) or only uses `run_once`.
    const NODE_TYPES: Option<AstTypesBitset> = None;

    /// Bitflags indicating whether `run`, `run_once`, or both are implemented.
    const RUN_FUNCTIONS: RuleRunFunctionsImplemented = RuleRunFunctionsImplemented::EMPTY;
}

/// Helper macro to implement [`RuleRunner`] for a [`CssRule`].
#[macro_export]
macro_rules! impl_rule_runner {
    ($rule:ty, run_once) => {
        impl $crate::rules::RuleRunner for $rule {
            const NODE_TYPES: Option<$crate::lint::semantic::AstTypesBitset> = None;
            const RUN_FUNCTIONS: $crate::rules::RuleRunFunctionsImplemented =
                $crate::rules::RuleRunFunctionsImplemented::RUN_ONCE;
        }
    };
    ($rule:ty, run = [$($ast_ty:ident),+ $(,)?]) => {
        impl $crate::rules::RuleRunner for $rule {
            const NODE_TYPES: Option<$crate::lint::semantic::AstTypesBitset> = Some(
                $crate::lint::semantic::AstTypesBitset::from_types(&[
                    $($crate::lint::semantic::AstType::$ast_ty),+
                ]),
            );
            const RUN_FUNCTIONS: $crate::rules::RuleRunFunctionsImplemented =
                $crate::rules::RuleRunFunctionsImplemented::RUN;
        }
    };
    ($rule:ty, run_all) => {
        impl $crate::rules::RuleRunner for $rule {
            const NODE_TYPES: Option<$crate::lint::semantic::AstTypesBitset> =
                Some($crate::lint::semantic::AstTypesBitset::ALL);
            const RUN_FUNCTIONS: $crate::rules::RuleRunFunctionsImplemented =
                $crate::rules::RuleRunFunctionsImplemented::RUN;
        }
    };
    ($rule:ty, both = [$($ast_ty:ident),+ $(,)?]) => {
        impl $crate::rules::RuleRunner for $rule {
            const NODE_TYPES: Option<$crate::lint::semantic::AstTypesBitset> = Some(
                $crate::lint::semantic::AstTypesBitset::from_types(&[
                    $($crate::lint::semantic::AstType::$ast_ty),+
                ]),
            );
            const RUN_FUNCTIONS: $crate::rules::RuleRunFunctionsImplemented =
                $crate::rules::RuleRunFunctionsImplemented::BOTH;
        }
    };
}

/// Declares the static-dispatch `RuleEnum` wrapping all `CssRule` implementations.
///
/// Rules whose struct size is `<= 8` bytes are stored `Inline`; rules with larger configuration
/// payloads (such as `Regex` or `Vec`) are stored `Boxed` (`Box<R>`), guaranteeing that
/// `size_of::<RuleEnum>() == 16` (1-byte tag + 7-byte padding + 8-byte payload).
#[macro_export]
macro_rules! declare_rule_enum {
    (
        $(
            $variant:ident($rule_ty:ty, $storage:ident)
        ),* $(,)?
    ) => {
        #[derive(Debug, Clone)]
        pub enum RuleEnum {
            #[doc(hidden)]
            _AlignmentAnchor(u64),
            #[doc(hidden)]
            _TagAnchor,
            $(
                $variant($crate::declare_rule_enum!(@storage_ty $rule_ty, $storage)),
            )*
        }

        $(
            $crate::declare_rule_enum!(@assert_inline_size $rule_ty, $storage);
        )*

        const _: () = assert!(std::mem::size_of::<RuleEnum>() == 16);

        impl RuleEnum {
            /// Returns the static rule name (e.g., `"color-no-invalid-hex"`).
            #[inline]
            #[allow(dead_code)]
            pub const fn name(&self) -> &'static str {
                match self {
                    Self::_AlignmentAnchor(_) | Self::_TagAnchor => {
                        panic!("_AlignmentAnchor and _TagAnchor are never constructed")
                    }
                    $(
                        Self::$variant(_) => <$rule_ty as $crate::rules::RuleMeta>::NAME,
                    )*
                }
            }

            /// Returns the static rule category.
            #[inline]
            #[allow(dead_code)]
            pub const fn category(&self) -> $crate::rules::RuleCategory {
                match self {
                    Self::_AlignmentAnchor(_) | Self::_TagAnchor => {
                        panic!("_AlignmentAnchor and _TagAnchor are never constructed")
                    }
                    $(
                        Self::$variant(_) => <$rule_ty as $crate::rules::RuleMeta>::CATEGORY,
                    )*
                }
            }

            /// Returns the static autofix metadata for this rule.
            #[inline]
            #[allow(dead_code)]
            pub const fn fix_meta(&self) -> $crate::rules::RuleFixMeta {
                match self {
                    Self::_AlignmentAnchor(_) | Self::_TagAnchor => {
                        panic!("_AlignmentAnchor and _TagAnchor are never constructed")
                    }
                    $(
                        Self::$variant(_) => <$rule_ty as $crate::rules::RuleMeta>::FIX,
                    )*
                }
            }

            /// Returns the bitset of AST node types this rule subscribes to,
            /// or `None` if it subscribes to all nodes or only `run_once`.
            #[inline]
            pub const fn types(&self) -> Option<$crate::lint::semantic::AstTypesBitset> {
                match self {
                    Self::_AlignmentAnchor(_) | Self::_TagAnchor => {
                        panic!("_AlignmentAnchor and _TagAnchor are never constructed")
                    }
                    $(
                        Self::$variant(_) => <$rule_ty as $crate::rules::RuleRunner>::NODE_TYPES,
                    )*
                }
            }

            /// Returns the bitflags describing which entrypoints (`run`, `run_once`) this rule implements.
            #[inline]
            pub const fn run_functions(&self) -> $crate::rules::RuleRunFunctionsImplemented {
                match self {
                    Self::_AlignmentAnchor(_) | Self::_TagAnchor => {
                        panic!("_AlignmentAnchor and _TagAnchor are never constructed")
                    }
                    $(
                        Self::$variant(_) => <$rule_ty as $crate::rules::RuleRunner>::RUN_FUNCTIONS,
                    )*
                }
            }

            /// Returns `true` if this rule should execute on the current file.
            #[inline]
            #[allow(unused_variables)]
            #[allow(dead_code)]
            pub fn should_run(&self, ctx: &$crate::lint::context::LintContext<'_>) -> bool {
                match self {
                    Self::_AlignmentAnchor(_) | Self::_TagAnchor => {
                        panic!("_AlignmentAnchor and _TagAnchor are never constructed")
                    }
                    $(
                        Self::$variant(rule) => {
                            $crate::declare_rule_enum!(@deref rule, $storage).should_run(ctx)
                        }
                    )*
                }
            }

            /// Executes the per-node `run` entrypoint for this rule.
            #[inline]
            #[allow(unused_variables)]
            #[allow(dead_code)]
            pub fn run<'a>(
                &self,
                node: &$crate::lint::semantic::AstNode<'a>,
                ctx: &mut $crate::lint::context::LintContext<'a>,
            ) {
                match self {
                    Self::_AlignmentAnchor(_) | Self::_TagAnchor => {
                        panic!("_AlignmentAnchor and _TagAnchor are never constructed")
                    }
                    $(
                        Self::$variant(rule) => {
                            $crate::declare_rule_enum!(@deref rule, $storage).run(node, ctx)
                        }
                    )*
                }
            }

            /// Executes the per-stylesheet `run_once` entrypoint for this rule.
            #[inline]
            #[allow(unused_variables)]
            #[allow(dead_code)]
            pub fn run_once<'a>(&self, ctx: &mut $crate::lint::context::LintContext<'a>) {
                match self {
                    Self::_AlignmentAnchor(_) | Self::_TagAnchor => {
                        panic!("_AlignmentAnchor and _TagAnchor are never constructed")
                    }
                    $(
                        Self::$variant(rule) => {
                            $crate::declare_rule_enum!(@deref rule, $storage).run_once(ctx)
                        }
                    )*
                }
            }

            /// Returns `true` if `name` belongs to a built-in rule.
            ///
            /// Unlike [`RuleEnum::from_rule_name`] this ignores the configuration, so a
            /// rule that is configured as disabled is still reported as registered.
            #[must_use]
            #[allow(dead_code)]
            pub fn is_registered(name: &str) -> bool {
                match name {
                    $(
                        <$rule_ty as $crate::rules::RuleMeta>::NAME => true,
                    )*
                    _ => false,
                }
            }

            /// Instantiates a `RuleEnum` variant by rule name from its JSON configuration.
            ///
            /// Returns `None` both for unknown names and for disabled/invalid options.
            #[allow(unused_variables)]
            pub fn from_rule_name(
                name: &str,
                primary: Option<&serde_json::Value>,
                secondary: Option<&serde_json::Value>,
            ) -> Option<Self> {
                match name {
                    $(
                        <$rule_ty as $crate::rules::RuleMeta>::NAME => {
                            let instance = <$rule_ty as $crate::rules::CssRule>::from_configuration(
                                primary,
                                secondary,
                            )?;
                            Some(Self::$variant($crate::declare_rule_enum!(
                                @wrap instance,
                                $storage
                            )))
                        }
                    )*
                    _ => None,
                }
            }
        }
    };

    (@storage_ty $rule_ty:ty, Inline) => { $rule_ty };
    (@storage_ty $rule_ty:ty, Boxed) => { Box<$rule_ty> };

    (@assert_inline_size $rule_ty:ty, Inline) => {
        const _: () = assert!(
            std::mem::size_of::<$rule_ty>() <= 8,
            concat!(
                "Inline RuleEnum variant `",
                stringify!($rule_ty),
                "` exceeds 8 bytes; mark it as `Boxed` in declare_rule_enum!"
            )
        );
    };
    (@assert_inline_size $rule_ty:ty, Boxed) => {};

    (@deref $val:ident, Inline) => { $val };
    (@deref $val:ident, Boxed) => { $val.as_ref() };

    (@wrap $val:ident, Inline) => { $val };
    (@wrap $val:ident, Boxed) => { Box::new($val) };
}

// Built-in rules. The `_AlignmentAnchor(u64)` and `_TagAnchor`
// variants keep `size_of::<RuleEnum>() == 16` regardless of the variant list.
declare_rule_enum! {
AlphaValueNotation(crate::rules::standard::alpha_value_notation::AlphaValueNotation, Boxed),
AnnotationNoUnknown(crate::rules::standard::annotation_no_unknown::AnnotationNoUnknown, Boxed),
AtCharsetRuleNoInvalid(crate::rules::standard::at_charset_rule_no_invalid::AtCharsetRuleNoInvalid, Inline),
AtRuleAllowedList(crate::rules::standard::at_rule_allowed_list::AtRuleAllowedList, Boxed),
AtRuleDescriptorNoUnknown(crate::rules::standard::at_rule_descriptor_no_unknown::AtRuleDescriptorNoUnknown, Inline),
AtRuleDescriptorValueNoUnknown(crate::rules::standard::at_rule_descriptor_value_no_unknown::AtRuleDescriptorValueNoUnknown, Inline),
AtRuleDisallowedList(crate::rules::standard::at_rule_disallowed_list::AtRuleDisallowedList, Boxed),
AtRuleEmptyLineBefore(crate::rules::standard::at_rule_empty_line_before::AtRuleEmptyLineBefore, Boxed),
AtRuleNoDeprecated(crate::rules::standard::at_rule_no_deprecated::AtRuleNoDeprecated, Boxed),
AtRuleNoUnknown(crate::rules::standard::at_rule_no_unknown::AtRuleNoUnknown, Boxed),
AtRuleNoVendorPrefix(crate::rules::standard::at_rule_no_vendor_prefix::AtRuleNoVendorPrefix, Boxed),
AtRulePreludeNoInvalid(crate::rules::standard::at_rule_prelude_no_invalid::AtRulePreludeNoInvalid, Boxed),
AtRulePropertyRequiredList(crate::rules::standard::at_rule_property_required_list::AtRulePropertyRequiredList, Boxed),
BlockNoEmpty(crate::rules::standard::block_no_empty::BlockNoEmpty, Inline),
BlockNoRedundantNestedStyleRules(crate::rules::standard::block_no_redundant_nested_style_rules::BlockNoRedundantNestedStyleRules, Inline),
ColorFunctionAliasNotation(crate::rules::standard::color_function_alias_notation::ColorFunctionAliasNotation, Inline),
ColorFunctionNotation(crate::rules::standard::color_function_notation::ColorFunctionNotation, Inline),
ColorHexAlpha(crate::rules::standard::color_hex_alpha::ColorHexAlpha, Inline),
ColorHexLength(crate::rules::standard::color_hex_length::ColorHexLength, Inline),
ColorNamed(crate::rules::standard::color_named::ColorNamed, Boxed),
ColorNoHex(crate::rules::standard::color_no_hex::ColorNoHex, Boxed),
ColorNoInvalidHex(crate::rules::standard::color_no_invalid_hex::ColorNoInvalidHex, Inline),
CommentNoEmpty(crate::rules::standard::comment_no_empty::CommentNoEmpty, Inline),
ContainerNamePattern(crate::rules::standard::container_name_pattern::ContainerNamePattern, Boxed),
CustomMediaPattern(crate::rules::standard::custom_media_pattern::CustomMediaPattern, Boxed),
CommentWhitespaceInside(crate::rules::standard::comment_whitespace_inside::CommentWhitespaceInside, Inline),
CommentWordDisallowedList(crate::rules::standard::comment_word_disallowed_list::CommentWordDisallowedList, Boxed),
DeclarationNoImportant(crate::rules::standard::declaration_no_important::DeclarationNoImportant, Inline),
NoDescendingSpecificity(crate::rules::standard::no_descending_specificity::NoDescendingSpecificity, Boxed),
NoDuplicateSelectors(crate::rules::standard::no_duplicate_selectors::NoDuplicateSelectors, Boxed),
SelectorAnbNoUnmatchable(crate::rules::standard::selector_anb_no_unmatchable::SelectorAnbNoUnmatchable, Inline),
SelectorAttributeNameDisallowedList(crate::rules::standard::selector_attribute_name_disallowed_list::SelectorAttributeNameDisallowedList, Boxed),
SelectorAttributeOperatorAllowedList(crate::rules::standard::selector_attribute_operator_allowed_list::SelectorAttributeOperatorAllowedList, Boxed),
SelectorAttributeOperatorDisallowedList(crate::rules::standard::selector_attribute_operator_disallowed_list::SelectorAttributeOperatorDisallowedList, Boxed),
SelectorAttributeQuotes(crate::rules::standard::selector_attribute_quotes::SelectorAttributeQuotes, Inline),
SelectorClassPattern(crate::rules::standard::selector_class_pattern::SelectorClassPattern, Boxed),
SelectorCombinatorDisallowedList(crate::rules::standard::selector_combinator_disallowed_list::SelectorCombinatorDisallowedList, Boxed),
SelectorIdPattern(crate::rules::standard::selector_id_pattern::SelectorIdPattern, Boxed),
SelectorMaxAttribute(crate::rules::standard::selector_max_attribute::SelectorMaxAttribute, Boxed),
SelectorMaxClass(crate::rules::standard::selector_max_class::SelectorMaxClass, Inline),
SelectorMaxCombinators(crate::rules::standard::selector_max_combinators::SelectorMaxCombinators, Inline),
SelectorMaxCompoundSelectors(crate::rules::standard::selector_max_compound_selectors::SelectorMaxCompoundSelectors, Boxed),
SelectorMaxSpecificity(crate::rules::standard::selector_max_specificity::SelectorMaxSpecificity, Boxed),
SelectorMaxType(crate::rules::standard::selector_max_type::SelectorMaxType, Boxed),
SelectorMaxUniversal(crate::rules::standard::selector_max_universal::SelectorMaxUniversal, Boxed),
SelectorNestedPattern(crate::rules::standard::selector_nested_pattern::SelectorNestedPattern, Boxed),
SelectorNoDeprecated(crate::rules::standard::selector_no_deprecated::SelectorNoDeprecated, Boxed),
SelectorNoInvalid(crate::rules::standard::selector_no_invalid::SelectorNoInvalid, Inline),
SelectorNoQualifyingType(crate::rules::standard::selector_no_qualifying_type::SelectorNoQualifyingType, Inline),
SelectorNoUnmatchable(crate::rules::standard::selector_no_unmatchable::SelectorNoUnmatchable, Inline),
SelectorNoVendorPrefix(crate::rules::standard::selector_no_vendor_prefix::SelectorNoVendorPrefix, Boxed),
SelectorNotNotation(crate::rules::standard::selector_not_notation::SelectorNotNotation, Inline),
SelectorPseudoClassAllowedList(crate::rules::standard::selector_pseudo_class_allowed_list::SelectorPseudoClassAllowedList, Boxed),
SelectorPseudoClassDisallowedList(crate::rules::standard::selector_pseudo_class_disallowed_list::SelectorPseudoClassDisallowedList, Boxed),
SelectorPseudoClassNoUnknown(crate::rules::standard::selector_pseudo_class_no_unknown::SelectorPseudoClassNoUnknown, Boxed),
SelectorPseudoElementAllowedList(crate::rules::standard::selector_pseudo_element_allowed_list::SelectorPseudoElementAllowedList, Boxed),
SelectorPseudoElementColonNotation(crate::rules::standard::selector_pseudo_element_colon_notation::SelectorPseudoElementColonNotation, Inline),
SelectorPseudoElementDisallowedList(crate::rules::standard::selector_pseudo_element_disallowed_list::SelectorPseudoElementDisallowedList, Boxed),
SelectorPseudoElementNoUnknown(crate::rules::standard::selector_pseudo_element_no_unknown::SelectorPseudoElementNoUnknown, Boxed),
SelectorTypeCase(crate::rules::standard::selector_type_case::SelectorTypeCase, Boxed),
SelectorTypeNoUnknown(crate::rules::standard::selector_type_no_unknown::SelectorTypeNoUnknown, Boxed),
CommentEmptyLineBefore(crate::rules::standard::comment_empty_line_before::CommentEmptyLineBefore, Boxed),
CommentPattern(crate::rules::standard::comment_pattern::CommentPattern, Boxed),
CustomPropertyEmptyLineBefore(crate::rules::standard::custom_property_empty_line_before::CustomPropertyEmptyLineBefore, Boxed),
CustomPropertyNoMissingVarFunction(crate::rules::standard::custom_property_no_missing_var_function::CustomPropertyNoMissingVarFunction, Inline),
CustomPropertyPattern(crate::rules::standard::custom_property_pattern::CustomPropertyPattern, Boxed),
DeclarationBlockNoDuplicateCustomProperties(crate::rules::standard::declaration_block_no_duplicate_custom_properties::DeclarationBlockNoDuplicateCustomProperties, Boxed),
DeclarationBlockNoDuplicateProperties(crate::rules::standard::declaration_block_no_duplicate_properties::DeclarationBlockNoDuplicateProperties, Boxed),
DeclarationBlockNoRedundantLonghandProperties(crate::rules::standard::declaration_block_no_redundant_longhand_properties::DeclarationBlockNoRedundantLonghandProperties, Boxed),
DeclarationBlockNoShorthandPropertyOverrides(crate::rules::standard::declaration_block_no_shorthand_property_overrides::DeclarationBlockNoShorthandPropertyOverrides, Inline),
DeclarationEmptyLineBefore(crate::rules::standard::declaration_empty_line_before::DeclarationEmptyLineBefore, Boxed),
DeclarationPropertyCustomPropertyAllowedList(crate::rules::standard::declaration_property_custom_property_allowed_list::DeclarationPropertyCustomPropertyAllowedList, Boxed),
DeclarationPropertyMaxValues(crate::rules::standard::declaration_property_max_values::DeclarationPropertyMaxValues, Boxed),
DeclarationPropertyUnitAllowedList(crate::rules::standard::declaration_property_unit_allowed_list::DeclarationPropertyUnitAllowedList, Boxed),
DeclarationPropertyUnitDisallowedList(crate::rules::standard::declaration_property_unit_disallowed_list::DeclarationPropertyUnitDisallowedList, Boxed),
DeclarationPropertyValueAllowedList(crate::rules::standard::declaration_property_value_allowed_list::DeclarationPropertyValueAllowedList, Boxed),
DeclarationPropertyValueDisallowedList(crate::rules::standard::declaration_property_value_disallowed_list::DeclarationPropertyValueDisallowedList, Boxed),
DeclarationPropertyValueKeywordNoDeprecated(crate::rules::standard::declaration_property_value_keyword_no_deprecated::DeclarationPropertyValueKeywordNoDeprecated, Boxed),
DisplayNotation(crate::rules::standard::display_notation::DisplayNotation, Boxed),
FontFamilyNameQuotes(crate::rules::standard::font_family_name_quotes::FontFamilyNameQuotes, Boxed),
FunctionDisallowedList(crate::rules::standard::function_disallowed_list::FunctionDisallowedList, Boxed),
HueDegreeNotation(crate::rules::standard::hue_degree_notation::HueDegreeNotation, Boxed),
ImportNotation(crate::rules::standard::import_notation::ImportNotation, Boxed),
KeyframesNamePattern(crate::rules::standard::keyframes_name_pattern::KeyframesNamePattern, Boxed),
LayerNamePattern(crate::rules::standard::layer_name_pattern::LayerNamePattern, Boxed),
LightnessNotation(crate::rules::standard::lightness_notation::LightnessNotation, Boxed),
PropertyAllowedList(crate::rules::standard::property_allowed_list::PropertyAllowedList, Boxed),
PropertyDisallowedList(crate::rules::standard::property_disallowed_list::PropertyDisallowedList, Boxed),
DeclarationPropertyValueNoUnknown(crate::rules::standard::declaration_property_value_no_unknown::DeclarationPropertyValueNoUnknown, Boxed),
FontFamilyNoDuplicateNames(crate::rules::standard::font_family_no_duplicate_names::FontFamilyNoDuplicateNames, Boxed),
FontWeightNotation(crate::rules::standard::font_weight_notation::FontWeightNotation, Boxed),
FunctionCalcNoUnspacedOperator(crate::rules::standard::function_calc_no_unspaced_operator::FunctionCalcNoUnspacedOperator, Inline),
FunctionLinearGradientNoNonstandardDirection(crate::rules::standard::function_linear_gradient_no_nonstandard_direction::FunctionLinearGradientNoNonstandardDirection, Inline),
FunctionNameCase(crate::rules::standard::function_name_case::FunctionNameCase, Boxed),
FunctionNoUnknown(crate::rules::standard::function_no_unknown::FunctionNoUnknown, Boxed),
FunctionUrlNoSchemeRelative(crate::rules::standard::function_url_no_scheme_relative::FunctionUrlNoSchemeRelative, Inline),
FunctionUrlQuotes(crate::rules::standard::function_url_quotes::FunctionUrlQuotes, Boxed),
FunctionUrlSchemeAllowedList(crate::rules::standard::function_url_scheme_allowed_list::FunctionUrlSchemeAllowedList, Boxed),
FunctionUrlSchemeDisallowedList(crate::rules::standard::function_url_scheme_disallowed_list::FunctionUrlSchemeDisallowedList, Boxed),
KeyframeBlockNoDuplicateSelectors(crate::rules::standard::keyframe_block_no_duplicate_selectors::KeyframeBlockNoDuplicateSelectors, Inline),
KeyframeSelectorNotation(crate::rules::standard::keyframe_selector_notation::KeyframeSelectorNotation, Boxed),
MediaFeatureNameAllowedList(crate::rules::standard::media_feature_name_allowed_list::MediaFeatureNameAllowedList, Boxed),
MediaFeatureNameDisallowedList(crate::rules::standard::media_feature_name_disallowed_list::MediaFeatureNameDisallowedList, Boxed),
MediaFeatureNameNoUnknown(crate::rules::standard::media_feature_name_no_unknown::MediaFeatureNameNoUnknown, Boxed),
MediaFeatureNameNoVendorPrefix(crate::rules::standard::media_feature_name_no_vendor_prefix::MediaFeatureNameNoVendorPrefix, Boxed),
MediaFeatureNameUnitAllowedList(crate::rules::standard::media_feature_name_unit_allowed_list::MediaFeatureNameUnitAllowedList, Boxed),
MediaFeatureNameValueAllowedList(crate::rules::standard::media_feature_name_value_allowed_list::MediaFeatureNameValueAllowedList, Boxed),
MediaFeatureNameValueNoUnknown(crate::rules::standard::media_feature_name_value_no_unknown::MediaFeatureNameValueNoUnknown, Boxed),
MediaFeatureRangeNotation(crate::rules::standard::media_feature_range_notation::MediaFeatureRangeNotation, Boxed),
MediaQueryNoInvalid(crate::rules::standard::media_query_no_invalid::MediaQueryNoInvalid, Boxed),
MediaTypeNoDeprecated(crate::rules::standard::media_type_no_deprecated::MediaTypeNoDeprecated, Boxed),
NamedGridAreasNoInvalid(crate::rules::standard::named_grid_areas_no_invalid::NamedGridAreasNoInvalid, Inline),
NoDuplicateAtImportRules(crate::rules::standard::no_duplicate_at_import_rules::NoDuplicateAtImportRules, Inline),
NoEmptySource(crate::rules::standard::no_empty_source::NoEmptySource, Inline),
NoInvalidDoubleSlashComments(crate::rules::standard::no_invalid_double_slash_comments::NoInvalidDoubleSlashComments, Inline),
NoInvalidPositionAtImportRule(crate::rules::standard::no_invalid_position_at_import_rule::NoInvalidPositionAtImportRule, Boxed),
NoIrregularWhitespace(crate::rules::standard::no_irregular_whitespace::NoIrregularWhitespace, Inline),
NoUnknownAnimations(crate::rules::standard::no_unknown_animations::NoUnknownAnimations, Inline),
NoUnknownCustomMedia(crate::rules::standard::no_unknown_custom_media::NoUnknownCustomMedia, Inline),
NoUnknownCustomProperties(crate::rules::standard::no_unknown_custom_properties::NoUnknownCustomProperties, Inline),
NumberMaxPrecision(crate::rules::standard::number_max_precision::NumberMaxPrecision, Boxed),
PropertyNoDeprecated(crate::rules::standard::property_no_deprecated::PropertyNoDeprecated, Boxed),
PropertyNoVendorPrefix(crate::rules::standard::property_no_vendor_prefix::PropertyNoVendorPrefix, Boxed),
ShorthandPropertyNoRedundantValues(crate::rules::standard::shorthand_property_no_redundant_values::ShorthandPropertyNoRedundantValues, Boxed),
StringNoNewline(crate::rules::standard::string_no_newline::StringNoNewline, Boxed),
SyntaxStringNoInvalid(crate::rules::standard::syntax_string_no_invalid::SyntaxStringNoInvalid, Inline),
TimeMinMilliseconds(crate::rules::standard::time_min_milliseconds::TimeMinMilliseconds, Boxed),
UnitAllowedList(crate::rules::standard::unit_allowed_list::UnitAllowedList, Boxed),
UnitLayoutMappings(crate::rules::standard::unit_layout_mappings::UnitLayoutMappings, Boxed),
ValueKeywordCase(crate::rules::standard::value_keyword_case::ValueKeywordCase, Boxed),
ValueKeywordLayoutMappings(crate::rules::standard::value_keyword_layout_mappings::ValueKeywordLayoutMappings, Boxed),
ValueNoInvalid(crate::rules::standard::value_no_invalid::ValueNoInvalid, Inline),
ValueNoVendorPrefix(crate::rules::standard::value_no_vendor_prefix::ValueNoVendorPrefix, Boxed),
FontFamilyNoMissingGenericFamilyKeyword(crate::rules::standard::font_family_no_missing_generic_family_keyword::FontFamilyNoMissingGenericFamilyKeyword, Boxed),
FunctionAllowedList(crate::rules::standard::function_allowed_list::FunctionAllowedList, Boxed),
KeyframeDeclarationNoImportant(crate::rules::standard::keyframe_declaration_no_important::KeyframeDeclarationNoImportant, Inline),
LengthZeroNoUnit(crate::rules::standard::length_zero_no_unit::LengthZeroNoUnit, Boxed),
MaxNestingDepth(crate::rules::standard::max_nesting_depth::MaxNestingDepth, Boxed),
NestingSelectorNoMissingScopingRoot(crate::rules::standard::nesting_selector_no_missing_scoping_root::NestingSelectorNoMissingScopingRoot, Boxed),
NoInvalidPositionDeclaration(crate::rules::standard::no_invalid_position_declaration::NoInvalidPositionDeclaration, Boxed),
PropertyLayoutMappings(crate::rules::standard::property_layout_mappings::PropertyLayoutMappings, Boxed),
PropertyNoUnknown(crate::rules::standard::property_no_unknown::PropertyNoUnknown, Boxed),
RelativeSelectorNestingNotation(crate::rules::standard::relative_selector_nesting_notation::RelativeSelectorNestingNotation, Boxed),
RuleNestingAtRuleRequiredList(crate::rules::standard::rule_nesting_at_rule_required_list::RuleNestingAtRuleRequiredList, Boxed),
RuleSelectorPropertyDisallowedList(crate::rules::standard::rule_selector_property_disallowed_list::RuleSelectorPropertyDisallowedList, Boxed),
SelectorCombinatorAllowedList(crate::rules::standard::selector_combinator_allowed_list::SelectorCombinatorAllowedList, Boxed),
SelectorDisallowedList(crate::rules::standard::selector_disallowed_list::SelectorDisallowedList, Boxed),
SelectorMaxId(crate::rules::standard::selector_max_id::SelectorMaxId, Boxed),
SelectorMaxPseudoClass(crate::rules::standard::selector_max_pseudo_class::R, Boxed),
UnitDisallowedList(crate::rules::standard::unit_disallowed_list::UnitDisallowedList, Boxed),
UnitNoUnknown(crate::rules::standard::unit_no_unknown::UnitNoUnknown, Boxed),
ValueTypeCustomPropertyRequiredList(crate::rules::standard::value_type_custom_property_required_list::ValueTypeCustomPropertyRequiredList, Boxed),
RuleEmptyLineBefore(crate::rules::standard::rule_empty_line_before::RuleEmptyLineBefore, Boxed),
Order(crate::rules::order::order::Order, Boxed),
PropertiesOrder(crate::rules::order::properties_order::PropertiesOrder, Boxed),
PropertiesAlphabeticalOrder(crate::rules::order::properties_alphabetical_order::PropertiesAlphabeticalOrder, Inline),
CustomPropertiesAlphabeticalOrder(crate::rules::order::custom_properties_alphabetical_order::CustomPropertiesAlphabeticalOrder, Inline),
LessColorHexCase(crate::rules::less::LessColorHexCase, Boxed),
LessColorNoHex(crate::rules::less::LessColorNoHex, Boxed),
LessColorNoInvalidHex(crate::rules::less::LessColorNoInvalidHex, Boxed),
LessContainerNamePattern(crate::rules::less::LessContainerNamePattern, Boxed),
LessNoDuplicateVariables(crate::rules::less::LessNoDuplicateVariables, Boxed),
    LessDeclarationPropertyValueNoUnknown(crate::rules::less::LessDeclarationPropertyValueNoUnknown, Boxed),
    ScssAtEachKeyValueSingleLine(crate::rules::scss::ScssAtEachKeyValueSingleLine, Boxed),
    ScssAtElseClosingBraceNewlineAfter(crate::rules::scss::ScssAtElseClosingBraceNewlineAfter, Boxed),
    ScssAtElseClosingBraceSpaceAfter(crate::rules::scss::ScssAtElseClosingBraceSpaceAfter, Boxed),
    ScssAtElseEmptyLineBefore(crate::rules::scss::ScssAtElseEmptyLineBefore, Boxed),
    ScssAtElseIfParenthesesSpaceBefore(crate::rules::scss::ScssAtElseIfParenthesesSpaceBefore, Boxed),
    ScssAtExtendNoMissingPlaceholder(crate::rules::scss::ScssAtExtendNoMissingPlaceholder, Boxed),
    ScssAtFunctionNamedArguments(crate::rules::scss::ScssAtFunctionNamedArguments, Boxed),
    ScssAtFunctionParenthesesSpaceBefore(crate::rules::scss::ScssAtFunctionParenthesesSpaceBefore, Boxed),
    ScssAtFunctionPattern(crate::rules::scss::ScssAtFunctionPattern, Boxed),
    ScssAtIfClosingBraceNewlineAfter(crate::rules::scss::ScssAtIfClosingBraceNewlineAfter, Boxed),
    ScssAtIfClosingBraceSpaceAfter(crate::rules::scss::ScssAtIfClosingBraceSpaceAfter, Boxed),
    ScssAtIfNoNull(crate::rules::scss::ScssAtIfNoNull, Boxed),
    ScssAtImportPartialExtensionAllowedList(crate::rules::scss::ScssAtImportPartialExtensionAllowedList, Boxed),
    ScssAtImportPartialExtensionDisallowedList(crate::rules::scss::ScssAtImportPartialExtensionDisallowedList, Boxed),
    ScssAtMixinArgumentlessCallParentheses(crate::rules::scss::ScssAtMixinArgumentlessCallParentheses, Boxed),
    ScssAtMixinNamedArguments(crate::rules::scss::ScssAtMixinNamedArguments, Boxed),
    ScssAtMixinNoRiskyNestingSelector(crate::rules::scss::ScssAtMixinNoRiskyNestingSelector, Boxed),
    ScssAtMixinParenthesesSpaceBefore(crate::rules::scss::ScssAtMixinParenthesesSpaceBefore, Boxed),
    ScssAtMixinPattern(crate::rules::scss::ScssAtMixinPattern, Boxed),
    ScssAtRootNoRedundant(crate::rules::scss::ScssAtRootNoRedundant, Boxed),
    ScssAtRuleConditionalNoParentheses(crate::rules::scss::ScssAtRuleConditionalNoParentheses, Boxed),
    ScssAtRuleNoUnknown(crate::rules::scss::ScssAtRuleNoUnknown, Boxed),
    ScssAtUseNoRedundantAlias(crate::rules::scss::ScssAtUseNoRedundantAlias, Boxed),
    ScssAtUseNoUnnamespaced(crate::rules::scss::ScssAtUseNoUnnamespaced, Boxed),
    ScssBlockNoRedundantNesting(crate::rules::scss::ScssBlockNoRedundantNesting, Boxed),
    ScssCommentNoEmpty(crate::rules::scss::ScssCommentNoEmpty, Boxed),
    ScssCommentNoLoud(crate::rules::scss::ScssCommentNoLoud, Boxed),
    ScssDeclarationNestedPropertiesNoDividedGroups(crate::rules::scss::ScssDeclarationNestedPropertiesNoDividedGroups, Boxed),
    ScssDeclarationNestedProperties(crate::rules::scss::ScssDeclarationNestedProperties, Boxed),
    ScssDeclarationPropertyValueNoUnknown(crate::rules::scss::ScssDeclarationPropertyValueNoUnknown, Boxed),
    ScssDimensionNoNonNumericValues(crate::rules::scss::ScssDimensionNoNonNumericValues, Boxed),
    ScssDollarVariableColonNewlineAfter(crate::rules::scss::ScssDollarVariableColonNewlineAfter, Boxed),
    ScssDollarVariableColonSpaceAfter(crate::rules::scss::ScssDollarVariableColonSpaceAfter, Boxed),
    ScssDollarVariableColonSpaceBefore(crate::rules::scss::ScssDollarVariableColonSpaceBefore, Boxed),
    ScssDollarVariableDefault(crate::rules::scss::ScssDollarVariableDefault, Boxed),
    ScssDollarVariableEmptyLineAfter(crate::rules::scss::ScssDollarVariableEmptyLineAfter, Boxed),
    ScssDollarVariableEmptyLineBefore(crate::rules::scss::ScssDollarVariableEmptyLineBefore, Boxed),
    ScssDollarVariableFirstInBlock(crate::rules::scss::ScssDollarVariableFirstInBlock, Boxed),
    ScssDollarVariableNoMissingInterpolation(crate::rules::scss::ScssDollarVariableNoMissingInterpolation, Boxed),
    ScssDollarVariableNoNamespacedAssignment(crate::rules::scss::ScssDollarVariableNoNamespacedAssignment, Boxed),
    ScssDollarVariablePattern(crate::rules::scss::ScssDollarVariablePattern, Boxed),
    ScssDoubleSlashCommentEmptyLineBefore(crate::rules::scss::ScssDoubleSlashCommentEmptyLineBefore, Boxed),
    ScssDoubleSlashCommentInline(crate::rules::scss::ScssDoubleSlashCommentInline, Boxed),
    ScssDoubleSlashCommentWhitespaceInside(crate::rules::scss::ScssDoubleSlashCommentWhitespaceInside, Boxed),
    ScssFunctionCalculationNoInterpolation(crate::rules::scss::ScssFunctionCalculationNoInterpolation, Boxed),
    ScssFunctionColorChannel(crate::rules::scss::ScssFunctionColorChannel, Boxed),
    ScssFunctionColorRelative(crate::rules::scss::ScssFunctionColorRelative, Boxed),
    ScssFunctionDisallowedList(crate::rules::scss::ScssFunctionDisallowedList, Boxed),
    ScssFunctionNoUnknown(crate::rules::scss::ScssFunctionNoUnknown, Boxed),
    ScssFunctionQuoteNoQuotedStringsInside(crate::rules::scss::ScssFunctionQuoteNoQuotedStringsInside, Boxed),
    ScssFunctionUnquoteNoUnquotedStringsInside(crate::rules::scss::ScssFunctionUnquoteNoUnquotedStringsInside, Boxed),
    ScssLoadNoPartialLeadingUnderscore(crate::rules::scss::ScssLoadNoPartialLeadingUnderscore, Boxed),
    ScssLoadPartialExtension(crate::rules::scss::ScssLoadPartialExtension, Boxed),
    ScssMapKeysQuotes(crate::rules::scss::ScssMapKeysQuotes, Boxed),
    ScssMediaFeatureValueDollarVariable(crate::rules::scss::ScssMediaFeatureValueDollarVariable, Boxed),
    ScssNoDollarVariables(crate::rules::scss::ScssNoDollarVariables, Boxed),
    ScssNoDuplicateDollarVariables(crate::rules::scss::ScssNoDuplicateDollarVariables, Boxed),
    ScssNoDuplicateLoadRules(crate::rules::scss::ScssNoDuplicateLoadRules, Boxed),
    ScssNoDuplicateMixins(crate::rules::scss::ScssNoDuplicateMixins, Boxed),
    ScssNoGlobalFunctionNames(crate::rules::scss::ScssNoGlobalFunctionNames, Boxed),
    ScssNoUnusedPrivateMembers(crate::rules::scss::ScssNoUnusedPrivateMembers, Boxed),
    ScssOperatorNoNewlineAfter(crate::rules::scss::ScssOperatorNoNewlineAfter, Boxed),
    ScssOperatorNoNewlineBefore(crate::rules::scss::ScssOperatorNoNewlineBefore, Boxed),
    ScssOperatorNoUnspaced(crate::rules::scss::ScssOperatorNoUnspaced, Boxed),
    ScssPartialNoImport(crate::rules::scss::ScssPartialNoImport, Boxed),
    ScssPercentPlaceholderPattern(crate::rules::scss::ScssPercentPlaceholderPattern, Boxed),
    ScssPropertyNoUnknown(crate::rules::scss::ScssPropertyNoUnknown, Boxed),
    ScssSelectorClassPattern(crate::rules::scss::ScssSelectorClassPattern, Boxed),
    ScssSelectorNestCombinators(crate::rules::scss::ScssSelectorNestCombinators, Boxed),
    ScssSelectorNoRedundantNestingSelector(crate::rules::scss::ScssSelectorNoRedundantNestingSelector, Boxed),
    ScssSelectorNoUnionClassName(crate::rules::scss::ScssSelectorNoUnionClassName, Boxed),
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        lint::semantic::AstType,
        rules::{RuleCategory, RuleFixMeta},
    };

    mod inner {
        use crate::rules::{RuleCategory, RuleFixMeta};

        use super::*;

        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct SampleUnitRule;

        impl RuleMeta for SampleUnitRule {
            const NAME: &'static str = "sample-unit-rule";
            const CATEGORY: RuleCategory = RuleCategory::Correctness;
            const FIX: RuleFixMeta = RuleFixMeta::None;
        }

        impl CssRule for SampleUnitRule {
            fn from_configuration(
                primary: Option<&serde_json::Value>,
                _secondary: Option<&serde_json::Value>,
            ) -> Option<Self> {
                match primary {
                    Some(serde_json::Value::Bool(false)) | Some(serde_json::Value::Null) => None,
                    _ => Some(Self),
                }
            }
        }

        impl_rule_runner!(SampleUnitRule, run = [Declaration, HexColor]);

        #[derive(Debug, Clone, PartialEq, Eq)]
        pub struct SampleBoxedRule {
            pub pattern: String,
            pub max_count: usize,
            pub extra_flags: [u64; 4],
        }

        impl RuleMeta for SampleBoxedRule {
            const NAME: &'static str = "sample-boxed-rule";
            const CATEGORY: RuleCategory = RuleCategory::Style;
            const FIX: RuleFixMeta = RuleFixMeta::Conditional;
        }

        impl CssRule for SampleBoxedRule {
            fn from_configuration(
                primary: Option<&serde_json::Value>,
                _secondary: Option<&serde_json::Value>,
            ) -> Option<Self> {
                let s = primary?.as_str()?;
                Some(Self {
                    pattern: s.to_string(),
                    max_count: s.len(),
                    extra_flags: [0; 4],
                })
            }
        }

        impl_rule_runner!(SampleBoxedRule, run_once);

        declare_rule_enum! {
            SampleUnit(SampleUnitRule, Inline),
            SampleBoxed(SampleBoxedRule, Boxed),
        }
    }

    #[test]
    fn test_rule_enum_layout_and_metadata() {
        assert_eq!(std::mem::size_of::<RuleEnum>(), 16);
        assert_eq!(std::mem::size_of::<inner::RuleEnum>(), 16);
        assert_eq!(std::mem::size_of::<RuleRunFunctionsImplemented>(), 1);

        let unit = inner::RuleEnum::from_rule_name(
            "sample-unit-rule",
            Some(&serde_json::json!(true)),
            None,
        )
        .expect("should instantiate inline unit rule");
        assert_eq!(unit.name(), "sample-unit-rule");
        assert_eq!(unit.category(), RuleCategory::Correctness);
        assert_eq!(unit.fix_meta(), RuleFixMeta::None);
        assert_eq!(unit.run_functions(), RuleRunFunctionsImplemented::RUN);
        let types = unit.types().expect("should have node types");
        assert!(types.has(AstType::Declaration));
        assert!(types.has(AstType::HexColor));
        assert!(!types.has(AstType::AtRule));

        let disabled = inner::RuleEnum::from_rule_name(
            "sample-unit-rule",
            Some(&serde_json::json!(false)),
            None,
        );
        assert!(disabled.is_none());

        // A disabled rule is still registered: callers must not fall back to
        // another engine for it.
        assert!(inner::RuleEnum::is_registered("sample-unit-rule"));
        assert!(inner::RuleEnum::is_registered("sample-boxed-rule"));
        assert!(!inner::RuleEnum::is_registered("no-such-rule"));

        let boxed = inner::RuleEnum::from_rule_name(
            "sample-boxed-rule",
            Some(&serde_json::json!("^--[a-z]+$")),
            None,
        )
        .expect("should instantiate boxed rule");
        assert_eq!(boxed.name(), "sample-boxed-rule");
        assert_eq!(boxed.category(), RuleCategory::Style);
        assert_eq!(boxed.fix_meta(), RuleFixMeta::Conditional);
        assert_eq!(boxed.run_functions(), RuleRunFunctionsImplemented::RUN_ONCE);
        assert!(boxed.types().is_none());
    }
}
