//! Static-dispatch execution interface shared by `RuleEnum` and `CssRuleRunner`.

#[cfg(test)]
use super::RuleRunner;
use super::{RuleEnum, RuleRunFunctionsImplemented};
use crate::lint::{
    context::LintContext,
    semantic::{AstNode, AstTypesBitset},
};

/// Common static-dispatch execution interface for [`RuleEnum`] and [`CssRuleRunner`].
pub trait ExecutableRule {
    /// Returns the bitset of AST node types this rule subscribes to, or `None` if it
    /// subscribes to all nodes (when `RUN` is set) or only `run_once`.
    fn types(&self) -> Option<AstTypesBitset>;

    /// Returns bitflags describing which entrypoints (`run`, `run_once`) this rule implements.
    fn run_functions(&self) -> RuleRunFunctionsImplemented;

    /// Fast pre-check determining whether this rule should run on the current file.
    fn should_run(&self, ctx: &LintContext<'_>) -> bool;

    /// Executes the per-node `run` entrypoint for this rule.
    fn run<'a>(&self, node: &AstNode<'a>, ctx: &mut LintContext<'a>);

    /// Executes the per-stylesheet `run_once` entrypoint for this rule.
    fn run_once<'a>(&self, ctx: &mut LintContext<'a>);
}

impl ExecutableRule for RuleEnum {
    #[inline]
    fn types(&self) -> Option<AstTypesBitset> {
        Self::types(self)
    }

    #[inline]
    fn run_functions(&self) -> RuleRunFunctionsImplemented {
        Self::run_functions(self)
    }

    #[inline]
    fn should_run(&self, ctx: &LintContext<'_>) -> bool {
        Self::should_run(self, ctx)
    }

    #[inline]
    fn run<'a>(&self, node: &AstNode<'a>, ctx: &mut LintContext<'a>) {
        Self::run(self, node, ctx);
    }

    #[inline]
    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        Self::run_once(self, ctx);
    }
}

/// Adapter wrapping any [`RuleRunner`] implementation for direct execution through
/// `execute_rules`.
#[cfg(test)]
#[derive(Debug, Clone, Copy)]
pub struct CssRuleRunner<R: RuleRunner>(pub R);

#[cfg(test)]
impl<R: RuleRunner> CssRuleRunner<R> {
    #[inline]
    pub const fn new(rule: R) -> Self {
        Self(rule)
    }
}

#[cfg(test)]
impl<R: RuleRunner> ExecutableRule for CssRuleRunner<R> {
    #[inline]
    fn types(&self) -> Option<AstTypesBitset> {
        R::NODE_TYPES
    }

    #[inline]
    fn run_functions(&self) -> RuleRunFunctionsImplemented {
        R::RUN_FUNCTIONS
    }

    #[inline]
    fn should_run(&self, ctx: &LintContext<'_>) -> bool {
        self.0.should_run(ctx)
    }

    #[inline]
    fn run<'a>(&self, node: &AstNode<'a>, ctx: &mut LintContext<'a>) {
        self.0.run(node, ctx);
    }

    #[inline]
    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        self.0.run_once(ctx);
    }
}
