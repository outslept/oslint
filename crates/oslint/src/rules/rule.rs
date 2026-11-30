use std::sync::Arc;

use oxc_css_parser::{
    ast::{
        AtRule, ComplexSelector, ComponentValue, CompoundSelector, Declaration, KeyframeBlock,
        QualifiedRule, SassVariableDeclaration, SelectorList, SimpleBlock, SimpleSelector,
        Stylesheet, UnknownQualifiedRule,
    },
    token::Comment,
};

use crate::{
    config::options::RuleMetaOverrides,
    context::LintContext,
    diagnostic::Severity,
    lint::semantic::{AstNode, AstTypesBitset},
    rules::meta::{RuleCategory, RuleFixMeta, RuleMeta},
};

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

/// Next-generation static-dispatch rule trait for `oslint`.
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
        impl $crate::rules::rule::RuleRunner for $rule {
            const NODE_TYPES: Option<$crate::lint::semantic::AstTypesBitset> = None;
            const RUN_FUNCTIONS: $crate::rules::rule::RuleRunFunctionsImplemented =
                $crate::rules::rule::RuleRunFunctionsImplemented::RUN_ONCE;
        }
    };
    ($rule:ty, run = [$($ast_ty:ident),+ $(,)?]) => {
        impl $crate::rules::rule::RuleRunner for $rule {
            const NODE_TYPES: Option<$crate::lint::semantic::AstTypesBitset> = Some(
                $crate::lint::semantic::AstTypesBitset::from_types(&[
                    $($crate::lint::semantic::AstType::$ast_ty),+
                ]),
            );
            const RUN_FUNCTIONS: $crate::rules::rule::RuleRunFunctionsImplemented =
                $crate::rules::rule::RuleRunFunctionsImplemented::RUN;
        }
    };
    ($rule:ty, run_all) => {
        impl $crate::rules::rule::RuleRunner for $rule {
            const NODE_TYPES: Option<$crate::lint::semantic::AstTypesBitset> =
                Some($crate::lint::semantic::AstTypesBitset::ALL);
            const RUN_FUNCTIONS: $crate::rules::rule::RuleRunFunctionsImplemented =
                $crate::rules::rule::RuleRunFunctionsImplemented::RUN;
        }
    };
    ($rule:ty, both = [$($ast_ty:ident),+ $(,)?]) => {
        impl $crate::rules::rule::RuleRunner for $rule {
            const NODE_TYPES: Option<$crate::lint::semantic::AstTypesBitset> = Some(
                $crate::lint::semantic::AstTypesBitset::from_types(&[
                    $($crate::lint::semantic::AstType::$ast_ty),+
                ]),
            );
            const RUN_FUNCTIONS: $crate::rules::rule::RuleRunFunctionsImplemented =
                $crate::rules::rule::RuleRunFunctionsImplemented::BOTH;
        }
    };
}

/// Declares the static-dispatch `RuleEnum` wrapping all migrated `CssRule` implementations.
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
            pub const fn name(&self) -> &'static str {
                match self {
                    Self::_AlignmentAnchor(_) | Self::_TagAnchor => {
                        panic!("_AlignmentAnchor and _TagAnchor are never constructed")
                    }
                    $(
                        Self::$variant(_) => <$rule_ty as $crate::rules::meta::RuleMeta>::NAME,
                    )*
                }
            }

            /// Returns the static rule category.
            #[inline]
            pub const fn category(&self) -> $crate::rules::meta::RuleCategory {
                match self {
                    Self::_AlignmentAnchor(_) | Self::_TagAnchor => {
                        panic!("_AlignmentAnchor and _TagAnchor are never constructed")
                    }
                    $(
                        Self::$variant(_) => <$rule_ty as $crate::rules::meta::RuleMeta>::CATEGORY,
                    )*
                }
            }

            /// Returns the static autofix metadata for this rule.
            #[inline]
            pub const fn fix_meta(&self) -> $crate::rules::meta::RuleFixMeta {
                match self {
                    Self::_AlignmentAnchor(_) | Self::_TagAnchor => {
                        panic!("_AlignmentAnchor and _TagAnchor are never constructed")
                    }
                    $(
                        Self::$variant(_) => <$rule_ty as $crate::rules::meta::RuleMeta>::FIX,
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
                        Self::$variant(_) => <$rule_ty as $crate::rules::rule::RuleRunner>::NODE_TYPES,
                    )*
                }
            }

            /// Returns the bitflags describing which entrypoints (`run`, `run_once`) this rule implements.
            #[inline]
            pub const fn run_functions(&self) -> $crate::rules::rule::RuleRunFunctionsImplemented {
                match self {
                    Self::_AlignmentAnchor(_) | Self::_TagAnchor => {
                        panic!("_AlignmentAnchor and _TagAnchor are never constructed")
                    }
                    $(
                        Self::$variant(_) => <$rule_ty as $crate::rules::rule::RuleRunner>::RUN_FUNCTIONS,
                    )*
                }
            }

            /// Returns `true` if this rule should execute on the current file.
            #[inline]
            #[allow(unused_variables)]
            pub fn should_run(&self, ctx: &$crate::context::LintContext<'_>) -> bool {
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
            pub fn run<'a>(
                &self,
                node: &$crate::lint::semantic::AstNode<'a>,
                ctx: &mut $crate::context::LintContext<'a>,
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
            pub fn run_once<'a>(&self, ctx: &mut $crate::context::LintContext<'a>) {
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

            /// Instantiates a `RuleEnum` variant by rule name from its JSON configuration.
            #[allow(unused_variables)]
            pub fn from_rule_name(
                name: &str,
                primary: Option<&serde_json::Value>,
                secondary: Option<&serde_json::Value>,
            ) -> Option<Self> {
                match name {
                    $(
                        <$rule_ty as $crate::rules::meta::RuleMeta>::NAME => {
                            let instance = <$rule_ty as $crate::rules::rule::CssRule>::from_configuration(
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

// Initially empty until rules are migrated in Milestone 5; the `_AlignmentAnchor(u64)`
// and `_TagAnchor` variants keep `size_of::<RuleEnum>() == 16` from day one.
declare_rule_enum! {}

/// A configured static-dispatch rule paired with its severity and Stylelint meta overrides.
#[derive(Debug, Clone)]
pub struct StaticConfiguredRule {
    pub rule: RuleEnum,
    pub severity: Severity,
    pub meta: RuleMetaOverrides,
}

impl StaticConfiguredRule {
    #[inline]
    pub fn new(rule: RuleEnum) -> Self {
        Self {
            rule,
            severity: Severity::Error,
            meta: RuleMetaOverrides::default(),
        }
    }

    #[inline]
    pub fn with_severity(mut self, severity: Severity) -> Self {
        self.severity = severity;
        self
    }

    #[inline]
    pub fn with_meta(mut self, meta: RuleMetaOverrides) -> Self {
        self.meta = meta;
        self
    }
}

pub trait Rule: Send + Sync {
    fn name(&self) -> &'static str;
    fn check_stylesheet<'a>(&self, _ast: &'a Stylesheet<'a>, _ctx: &mut LintContext<'a>) {}
    fn check_comment<'a>(&self, _comment: &'a Comment<'a>, _ctx: &mut LintContext<'a>) {}
    fn check_qualified_rule<'a>(&self, _rule: &'a QualifiedRule<'a>, _ctx: &mut LintContext<'a>) {}
    /// A `$variable: value` declaration, which postcss-scss parses as a declaration.
    fn check_sass_variable_declaration<'a>(
        &self,
        _decl: &'a SassVariableDeclaration<'a>,
        _ctx: &mut LintContext<'a>,
    ) {
    }
    /// A style rule whose selector the parser could not read.
    fn check_unknown_qualified_rule<'a>(
        &self,
        _rule: &'a UnknownQualifiedRule<'a>,
        _ctx: &mut LintContext<'a>,
    ) {
    }
    fn check_at_rule<'a>(&self, _at_rule: &'a AtRule<'a>, _ctx: &mut LintContext<'a>) {}
    fn check_keyframe_block<'a>(&self, _block: &'a KeyframeBlock<'a>, _ctx: &mut LintContext<'a>) {}
    fn check_simple_block<'a>(&self, _block: &'a SimpleBlock<'a>, _ctx: &mut LintContext<'a>) {}
    fn check_selector_list<'a>(
        &self,
        _selectors: &'a SelectorList<'a>,
        _ctx: &mut LintContext<'a>,
    ) {
    }
    fn check_complex_selector<'a>(
        &self,
        _selector: &'a ComplexSelector<'a>,
        _ctx: &mut LintContext<'a>,
    ) {
    }
    fn check_compound_selector<'a>(
        &self,
        _selector: &'a CompoundSelector<'a>,
        _ctx: &mut LintContext<'a>,
    ) {
    }
    fn check_simple_selector<'a>(
        &self,
        _selector: &'a SimpleSelector<'a>,
        _ctx: &mut LintContext<'a>,
    ) {
    }
    fn check_declaration<'a>(&self, _decl: &'a Declaration<'a>, _ctx: &mut LintContext<'a>) {}
    fn check_component_value<'a>(
        &self,
        _value: &'a ComponentValue<'a>,
        _ctx: &mut LintContext<'a>,
    ) {
    }
}

pub struct ConfiguredRule {
    pub rule: Box<dyn Rule>,
    pub severity: Severity,
    pub custom_message: Option<Arc<str>>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lint::semantic::AstType;

    mod inner {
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
