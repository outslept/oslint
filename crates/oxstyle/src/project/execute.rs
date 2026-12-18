//! Rule execution: bucketed per-node-type dispatch plus the debug cross-check.

use std::cell::RefCell;

use crate::{
    lint::{
        context::LintContext,
        semantic::{AST_TYPE_MAX, AstNode, AstType, CssSemantic},
    },
    rules::{ExecutableRule, RuleRunFunctionsImplemented},
};

/// Per-thread scratch buckets mapping [`AstType`](crate::lint::semantic::AstType)
/// discriminants to active rule indices.
///
/// Reused across files on the same worker thread to avoid per-file heap allocations.
struct RuleBuckets {
    by_type: Box<[Vec<usize>; AST_TYPE_MAX as usize + 1]>,
    any_type: Vec<usize>,
    /// Indices into the rule slice of rules selected for this pass.
    active: Vec<usize>,
}

impl RuleBuckets {
    fn new() -> Self {
        Self {
            by_type: Box::new(std::array::from_fn(|_| Vec::new())),
            any_type: Vec::new(),
            active: Vec::new(),
        }
    }

    fn clear(&mut self) {
        for vec in self.by_type.iter_mut() {
            vec.clear();
        }
        self.any_type.clear();
        self.active.clear();
    }
}

thread_local! {
    static RULE_BUCKETS: RefCell<RuleBuckets> = RefCell::new(RuleBuckets::new());
}

/// Executes static-dispatch rules over `semantic` using `RULE_BUCKETS` node-type dispatch.
///
/// 1. Filters out rules whose required AST node types are absent
///    (`!semantic.nodes().contains_any(&ast_types)`) or whose `should_run(ctx)` is `false`.
/// 2. Invokes `run_once` once for rules implementing `RUN_ONCE`.
/// 3. Dispatches each node in `semantic.nodes()` only to rules subscribed to `node.kind().ty()`.
/// 4. Under `debug_assertions`, re-runs the same rules without bucketing in a fresh context
///    and asserts that both runs report identical diagnostics.
///
/// `semantic` is borrowed for `'a` because every [`LintContext<'a>`] keeps a
/// reference to its nodes.
pub(super) fn execute_rules<'a, R: ExecutableRule>(
    rules: &[R],
    semantic: &'a CssSemantic<'a>,
    ctx: &mut LintContext<'a>,
) {
    if rules.is_empty() {
        return;
    }

    let has_active = RULE_BUCKETS.with_borrow_mut(|buckets| {
        buckets.clear();
        for (index, rule) in rules.iter().enumerate() {
            // A rule that only has `run` cannot do anything without its node types.
            // Rules with `run_once` must stay: they do not depend on nodes.
            if rule.run_functions() == RuleRunFunctionsImplemented::RUN
                && let Some(ast_types) = rule.types()
                && !semantic.nodes().contains_any(&ast_types)
            {
                continue;
            }
            if rule.should_run(ctx) {
                buckets.active.push(index);
            }
        }
        !buckets.active.is_empty()
    });
    if !has_active {
        return;
    }

    #[cfg(debug_assertions)]
    let first_new = ctx.diagnostics().len();

    run_bucketed(rules, semantic, ctx);

    #[cfg(debug_assertions)]
    RULE_BUCKETS.with_borrow(|buckets| {
        cross_check(rules, &buckets.active, semantic, ctx, first_new);
    });
}

/// Runs pre-filtered rules with `RULE_BUCKETS` node-type dispatch.
fn run_bucketed<'a, R: ExecutableRule>(
    rules: &[R],
    semantic: &CssSemantic<'a>,
    ctx: &mut LintContext<'a>,
) {
    RULE_BUCKETS.with_borrow_mut(|buckets| {
        for position in 0..buckets.active.len() {
            let rule_index = buckets.active[position];
            let rule = &rules[rule_index];
            let run_info = rule.run_functions();
            let is_run_implemented = run_info.contains(RuleRunFunctionsImplemented::RUN);
            if let Some(ast_types) = rule.types()
                && is_run_implemented
            {
                for ty in ast_types {
                    buckets.by_type[ty].push(rule_index);
                }
            } else if is_run_implemented {
                buckets.any_type.push(rule_index);
            }
            if run_info.contains(RuleRunFunctionsImplemented::RUN_ONCE) {
                rule.run_once(ctx);
            }
        }

        for node in semantic.nodes() {
            if hidden_from_rules(node) {
                continue;
            }
            ctx.set_node_flags(node.flags());
            for &rule_index in &buckets.by_type[node.kind().ty() as usize] {
                rules[rule_index].run(node, ctx);
            }
            for &rule_index in &buckets.any_type {
                rules[rule_index].run(node, ctx);
            }
        }
    });
}

/// Nodes that exist only in preludes or nested declaration values and are never
/// visited by Stylelint's `walkDecls`/`walkRules` (`@supports (...)`, `@scope (...)`).
#[inline]
fn hidden_from_rules(node: &AstNode<'_>) -> bool {
    if node.flags().in_at_rule_prelude() || node.flags().in_supports_decl() {
        return true;
    }
    node.ty() == AstType::Declaration
        && node.flags().in_declaration_value()
        && !node.flags().in_less_detached()
}

/// Reference implementation for the cross-check: every rule sees every visible node.
#[cfg(debug_assertions)]
fn run_unbucketed<'a, R: ExecutableRule>(
    rules: &[R],
    active: &[usize],
    semantic: &CssSemantic<'a>,
    ctx: &mut LintContext<'a>,
) {
    for &rule_index in active {
        let rule = &rules[rule_index];
        rule.run_once(ctx);
        for node in semantic.nodes() {
            if hidden_from_rules(node) {
                continue;
            }
            ctx.set_node_flags(node.flags());
            rule.run(node, ctx);
        }
    }
}

/// Re-runs `rules` without bucketing and compares with what the bucketed run reported
/// (`ctx.diagnostics()[first_new..]`).
#[cfg(debug_assertions)]
fn cross_check<'a, R: ExecutableRule>(
    rules: &[R],
    active: &[usize],
    semantic: &CssSemantic<'a>,
    ctx: &LintContext<'a>,
    first_new: usize,
) {
    use crate::diagnostic::Diagnostic;

    type Key<'d> = (
        u32,
        u32,
        &'static str,
        &'static str,
        &'d str,
        Vec<(u32, u32, &'d str)>,
        Option<(usize, usize, usize, usize)>,
    );

    fn key(d: &Diagnostic) -> Key<'_> {
        let edits = d
            .fix
            .as_ref()
            .map(|fix| {
                fix.edits
                    .iter()
                    .map(|e| (e.span.start, e.span.end, e.replacement.as_str()))
                    .collect()
            })
            .unwrap_or_default();
        (
            d.span.start,
            d.span.end,
            d.rule,
            d.severity.as_str(),
            d.message.as_str(),
            edits,
            d.position,
        )
    }

    let mut unbucketed_ctx = ctx.fresh();
    run_unbucketed(rules, active, semantic, &mut unbucketed_ctx);

    let mut bucketed: Vec<&Diagnostic> = ctx.diagnostics()[first_new..].iter().collect();
    let mut unbucketed: Vec<&Diagnostic> = unbucketed_ctx.diagnostics().iter().collect();
    assert_eq!(
        bucketed.len(),
        unbucketed.len(),
        "Running with and without runtime optimizations produced a different number of diagnostics"
    );

    bucketed.sort_by(|a, b| key(a).cmp(&key(b)));
    unbucketed.sort_by(|a, b| key(a).cmp(&key(b)));
    for (fast, slow) in bucketed.iter().zip(&unbucketed) {
        assert_eq!(key(fast), key(slow));
    }
}

#[allow(clippy::missing_const_for_thread_local)]
#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use oxc_css_parser::{Allocator, ParserBuilder, Span, Syntax, ast::Stylesheet};

    use super::*;
    use crate::{
        declare_rule_enum,
        diagnostic::StylelintWarning,
        impl_rule_runner,
        lint::{
            LintOptions,
            disable::DisableDirectives,
            semantic::{AstKind, AstNode, AstType, AstTypesBitset},
        },
        rules::{CssRule, RuleCategory, RuleFixMeta, RuleMeta},
    };

    thread_local! {
        static HEX_SHOULD_RUN_CALLS: Cell<usize> = const { Cell::new(0) };
        static HEX_RUN_CALLS: Cell<usize> = const { Cell::new(0) };
        static ONCE_RUN_ONCE_CALLS: Cell<usize> = const { Cell::new(0) };
        static ONCE_RUN_CALLS: Cell<usize> = const { Cell::new(0) };
        static BOTH_RUN_ONCE_CALLS: Cell<usize> = const { Cell::new(0) };
        static BOTH_RUN_CALLS: Cell<usize> = const { Cell::new(0) };
    }

    fn reset_counters() {
        HEX_SHOULD_RUN_CALLS.with(|c| c.set(0));
        HEX_RUN_CALLS.with(|c| c.set(0));
        ONCE_RUN_ONCE_CALLS.with(|c| c.set(0));
        ONCE_RUN_CALLS.with(|c| c.set(0));
        BOTH_RUN_ONCE_CALLS.with(|c| c.set(0));
        BOTH_RUN_CALLS.with(|c| c.set(0));
    }

    #[derive(Debug, Clone, Copy)]
    pub struct HexOnlyRule;

    impl RuleMeta for HexOnlyRule {
        const NAME: &'static str = "test/hex-only";
        const CATEGORY: RuleCategory = RuleCategory::Correctness;
        const FIX: RuleFixMeta = RuleFixMeta::None;
    }

    impl CssRule for HexOnlyRule {
        fn from_configuration(
            _primary: Option<&serde_json::Value>,
            _secondary: Option<&serde_json::Value>,
        ) -> Option<Self> {
            Some(Self)
        }

        fn should_run(&self, _ctx: &LintContext<'_>) -> bool {
            HEX_SHOULD_RUN_CALLS.with(|c| c.set(c.get() + 1));
            true
        }

        fn run<'a>(&self, node: &AstNode<'a>, ctx: &mut LintContext<'a>) {
            HEX_RUN_CALLS.with(|c| c.set(c.get() + 1));
            if let AstKind::HexColor(hex) = node.kind() {
                ctx.report(Self::NAME, hex.span, "found hex color");
            }
        }
    }

    impl_rule_runner!(HexOnlyRule, run = [HexColor]);

    #[derive(Debug, Clone)]
    pub struct StylesheetOnceRule {
        pub message: String,
        #[allow(dead_code)]
        pub padding: [u64; 2],
    }

    impl RuleMeta for StylesheetOnceRule {
        const NAME: &'static str = "test/stylesheet-once";
        const CATEGORY: RuleCategory = RuleCategory::Suspicious;
        const FIX: RuleFixMeta = RuleFixMeta::None;
    }

    impl CssRule for StylesheetOnceRule {
        fn from_configuration(
            primary: Option<&serde_json::Value>,
            _secondary: Option<&serde_json::Value>,
        ) -> Option<Self> {
            let msg = primary.and_then(|v| v.as_str()).unwrap_or("once");
            Some(Self {
                message: msg.to_string(),
                padding: [0; 2],
            })
        }

        fn run<'a>(&self, _node: &AstNode<'a>, _ctx: &mut LintContext<'a>) {
            ONCE_RUN_CALLS.with(|c| c.set(c.get() + 1));
        }

        fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
            ONCE_RUN_ONCE_CALLS.with(|c| c.set(c.get() + 1));
            ctx.report(Self::NAME, ctx.stylesheet.span, self.message.clone());
        }
    }

    impl_rule_runner!(StylesheetOnceRule, run_once);

    #[derive(Debug, Clone, Copy)]
    pub struct AtRuleBothRule;

    impl RuleMeta for AtRuleBothRule {
        const NAME: &'static str = "test/at-rule-both";
        const CATEGORY: RuleCategory = RuleCategory::Style;
        const FIX: RuleFixMeta = RuleFixMeta::None;
    }

    impl CssRule for AtRuleBothRule {
        fn from_configuration(
            _primary: Option<&serde_json::Value>,
            _secondary: Option<&serde_json::Value>,
        ) -> Option<Self> {
            Some(Self)
        }

        fn run<'a>(&self, node: &AstNode<'a>, ctx: &mut LintContext<'a>) {
            BOTH_RUN_CALLS.with(|c| c.set(c.get() + 1));
            if let AstKind::AtRule(at_rule) = node.kind() {
                ctx.report(Self::NAME, at_rule.name.span, "at-rule node");
            }
        }

        fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
            BOTH_RUN_ONCE_CALLS.with(|c| c.set(c.get() + 1));
            let end = ctx.stylesheet.span.end;
            ctx.report(Self::NAME, Span { start: end, end }, "at-rule once");
        }
    }

    impl_rule_runner!(AtRuleBothRule, both = [AtRule]);

    #[derive(Debug, Clone, Copy)]
    pub struct DisabledByShouldRunRule;

    impl RuleMeta for DisabledByShouldRunRule {
        const NAME: &'static str = "test/should-not-run";
        const CATEGORY: RuleCategory = RuleCategory::Restriction;
        const FIX: RuleFixMeta = RuleFixMeta::None;
    }

    impl CssRule for DisabledByShouldRunRule {
        fn from_configuration(
            _primary: Option<&serde_json::Value>,
            _secondary: Option<&serde_json::Value>,
        ) -> Option<Self> {
            Some(Self)
        }

        fn should_run(&self, _ctx: &LintContext<'_>) -> bool {
            false
        }

        fn run<'a>(&self, node: &AstNode<'a>, ctx: &mut LintContext<'a>) {
            ctx.report(Self::NAME, node.span(), "must never be reported");
        }

        fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
            ctx.report(
                Self::NAME,
                ctx.stylesheet.span,
                "must never be reported in run_once",
            );
        }
    }

    impl_rule_runner!(DisabledByShouldRunRule, both = [Declaration]);

    declare_rule_enum! {
        HexOnly(HexOnlyRule, Inline),
        StylesheetOnce(StylesheetOnceRule, Boxed),
        AtRuleBoth(AtRuleBothRule, Inline),
        DisabledByShouldRun(DisabledByShouldRunRule, Inline),
    }

    impl ExecutableRule for RuleEnum {
        fn types(&self) -> Option<AstTypesBitset> {
            Self::types(self)
        }

        fn run_functions(&self) -> RuleRunFunctionsImplemented {
            Self::run_functions(self)
        }

        fn should_run(&self, ctx: &LintContext<'_>) -> bool {
            Self::should_run(self, ctx)
        }

        fn run<'a>(&self, node: &AstNode<'a>, ctx: &mut LintContext<'a>) {
            Self::run(self, node, ctx);
        }

        fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
            Self::run_once(self, ctx);
        }
    }

    /// Parses `source` as CSS and hands the semantic model and a fresh context to `body`.
    ///
    /// The parser, the AST and the semantic model all live on this stack frame,
    /// so the test body gets them through a closure instead of a returned struct.
    fn with_context<R>(
        source: &str,
        body: impl for<'a> FnOnce(&'a CssSemantic<'a>, LintContext<'a>) -> R,
    ) -> R {
        let allocator = Allocator::default();
        let mut parser = ParserBuilder::new(&allocator, source)
            .syntax(Syntax::Css)
            .comments()
            .build();
        let stylesheet = parser.parse::<Stylesheet>().unwrap();
        let comments = parser.comments();
        let semantic = CssSemantic::build(
            source,
            Syntax::Css,
            &stylesheet,
            comments,
            parser.recoverable_errors(),
        );
        let disables = DisableDirectives::try_parse(
            comments,
            source,
            semantic.line_index(),
            &LintOptions::default(),
        )
        .unwrap_or_else(|error| panic!("the fixture's disable comments must be in order: {error}"));
        let ctx = LintContext::new(
            source,
            &stylesheet,
            comments,
            semantic.line_index(),
            &disables,
            false,
            Syntax::Css,
        );
        body(&semantic, ctx)
    }

    fn rule(name: &str, primary: Option<&str>) -> RuleEnum {
        let primary = primary.map(|text| serde_json::json!(text));
        RuleEnum::from_rule_name(name, primary.as_ref(), None).unwrap()
    }

    /// Rule names of `warnings`, sorted, so the assertions do not depend on positions.
    fn sorted_names(warnings: Vec<StylelintWarning>) -> Vec<&'static str> {
        let mut names: Vec<&'static str> = warnings.iter().map(|w| w.rule).collect();
        names.sort_unstable();
        names
    }

    /// Runs all given rules through the bucket dispatcher without `should_run` filtering.
    fn run_bucketed_for_tests<'a>(
        rules: &[RuleEnum],
        semantic: &CssSemantic<'a>,
        ctx: &mut LintContext<'a>,
    ) {
        RULE_BUCKETS.with_borrow_mut(|buckets| {
            buckets.clear();
            buckets.active.extend(0..rules.len());
        });
        run_bucketed(rules, semantic, ctx);
    }

    #[test]
    fn buckets_dispatch_only_subscribed_node_types_and_run_once() {
        let source = "@media screen { .btn { color: #ff00aa; margin: 0; } }";
        let names = with_context(source, |semantic, mut ctx| {
            let rules = [
                rule("test/hex-only", None),
                rule("test/stylesheet-once", Some("file-check")),
                rule("test/at-rule-both", None),
            ];
            reset_counters();
            run_bucketed_for_tests(&rules, semantic, &mut ctx);

            assert_eq!(HEX_RUN_CALLS.with(Cell::get), 1);
            assert_eq!(ONCE_RUN_ONCE_CALLS.with(Cell::get), 1);
            assert_eq!(ONCE_RUN_CALLS.with(Cell::get), 0);
            assert_eq!(BOTH_RUN_ONCE_CALLS.with(Cell::get), 1);
            assert_eq!(BOTH_RUN_CALLS.with(Cell::get), 1);

            RULE_BUCKETS.with_borrow(|buckets| {
                assert_eq!(buckets.by_type[AstType::HexColor.as_usize()], vec![0]);
                assert_eq!(buckets.by_type[AstType::AtRule.as_usize()], vec![2]);
                assert!(buckets.by_type[AstType::Declaration.as_usize()].is_empty());
                assert!(buckets.any_type.is_empty());
            });

            sorted_names(ctx.into_warnings(false))
        });

        assert_eq!(
            names,
            [
                "test/at-rule-both",
                "test/at-rule-both",
                "test/hex-only",
                "test/stylesheet-once",
            ]
        );
    }

    #[test]
    fn buckets_are_cleared_between_files() {
        with_context("a { color: #fff; }", |semantic, mut ctx| {
            let rules = [rule("test/hex-only", None)];
            run_bucketed_for_tests(&rules, semantic, &mut ctx);
            RULE_BUCKETS.with_borrow(|buckets| {
                assert_eq!(buckets.by_type[AstType::HexColor.as_usize()], vec![0]);
            });
        });

        // A second file on the same thread with a different rule set must not see stale indices.
        let names = with_context(
            "@media screen { a { color: red; } }",
            |semantic, mut ctx| {
                let rules = [rule("test/stylesheet-once", Some("second"))];
                run_bucketed_for_tests(&rules, semantic, &mut ctx);
                RULE_BUCKETS.with_borrow(|buckets| {
                    assert!(buckets.by_type.iter().all(Vec::is_empty));
                    assert!(buckets.any_type.is_empty());
                });
                sorted_names(ctx.into_warnings(false))
            },
        );
        assert_eq!(names, ["test/stylesheet-once"]);
    }

    #[test]
    fn an_empty_rule_list_does_nothing() {
        let warnings = with_context("a { color: red; }", |semantic, mut ctx| {
            execute_rules::<RuleEnum>(&[], semantic, &mut ctx);
            ctx.into_warnings(false)
        });
        assert!(warnings.is_empty());
    }

    #[test]
    fn execute_rules_skips_absent_ast_types_and_respects_should_run() {
        let source = "@media print { .card { color: red; padding: 4px; } }";
        reset_counters();

        let warnings = with_context(source, |semantic, mut ctx| {
            let rules = [
                rule("test/hex-only", None),
                rule("test/stylesheet-once", Some("header")),
                rule("test/at-rule-both", None),
                rule("test/should-not-run", None),
            ];
            execute_rules(&rules, semantic, &mut ctx);
            ctx.into_warnings(false)
        });

        assert_eq!(
            HEX_SHOULD_RUN_CALLS.with(Cell::get),
            0,
            "should_run must not be called when subscribed AST types are absent"
        );
        assert_eq!(HEX_RUN_CALLS.with(Cell::get), 0);

        let rule_names: Vec<&str> = warnings.iter().map(|w| w.rule).collect();
        assert_eq!(
            rule_names,
            vec![
                "test/stylesheet-once",
                "test/at-rule-both",
                "test/at-rule-both"
            ]
        );
    }

    #[test]
    fn execute_rules_handles_out_of_order_rule_and_node_diagnostics() {
        let source =
            "@media screen {\n  .a { color: #123456; }\n  .b { background: #abcdef; }\n}\n";

        // In debug builds `execute_rules` also runs the unbucketed cross-check.
        let names = with_context(source, |semantic, mut ctx| {
            let rules = [
                rule("test/hex-only", None),
                rule("test/at-rule-both", None),
                rule("test/stylesheet-once", Some("once-check")),
            ];
            execute_rules(&rules, semantic, &mut ctx);
            sorted_names(ctx.into_warnings(false))
        });

        assert_eq!(
            names,
            [
                "test/at-rule-both",
                "test/at-rule-both",
                "test/hex-only",
                "test/hex-only",
                "test/stylesheet-once",
            ]
        );
    }

    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(
        expected = "Running with and without runtime optimizations produced a different number of diagnostics"
    )]
    fn debug_cross_check_catches_undeclared_ast_type_subscription() {
        use crate::rules::CssRuleRunner;

        #[derive(Debug, Clone, Copy)]
        struct MisdeclaredRule;

        impl RuleMeta for MisdeclaredRule {
            const NAME: &'static str = "test/misdeclared";
            const CATEGORY: RuleCategory = RuleCategory::Correctness;
            const FIX: RuleFixMeta = RuleFixMeta::None;
        }

        impl CssRule for MisdeclaredRule {
            fn from_configuration(
                _primary: Option<&serde_json::Value>,
                _secondary: Option<&serde_json::Value>,
            ) -> Option<Self> {
                Some(Self)
            }

            fn run<'a>(&self, node: &AstNode<'a>, ctx: &mut LintContext<'a>) {
                if let AstKind::AtRule(at_rule) = node.kind() {
                    ctx.report(Self::NAME, at_rule.span, "undeclared at-rule check");
                }
            }
        }

        // Declares `HexColor` but actually inspects `AtRule` nodes.
        impl_rule_runner!(MisdeclaredRule, run = [HexColor]);

        with_context(
            "@media screen { .a { color: #fff; } }",
            |semantic, mut ctx| {
                let rules = [CssRuleRunner::new(MisdeclaredRule)];
                execute_rules(&rules, semantic, &mut ctx);
            },
        );
    }
}
