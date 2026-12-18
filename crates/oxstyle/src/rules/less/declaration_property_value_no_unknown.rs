//! Disallows unknown property values in Less (`less/declaration-property-value-no-unknown`).

use serde_json::Value;

use crate::{
    context::LintContext,
    lint::semantic::{AstKind, AstNode},
    rules::{
        CssRule,
        standard::declaration_property_value_no_unknown::{
            DeclarationPropertyValueNoUnknown, FileState, hidden_declaration,
        },
    },
    utils::ident_span,
};

crate::define_oxstyle_rule! {
    /// Disallow unknown values for properties within declarations.
    ///
    /// Reference: <https://github.com/stylelint-less/stylelint-less/blob/main/packages/stylelint-less/src/rules/declaration-property-value-no-unknown/README.md>
    ///
    /// ### What it does
    ///
    /// This rule considers values for properties defined within the CSS specifications to be
    /// known. You can use the `propertiesSyntax` and `typesSyntax` secondary options to extend
    /// the syntax.
    ///
    /// ### Why is this bad?
    ///
    /// A value that does not match the property grammar is ignored by browsers; catching it at
    /// lint time avoids silent breakage.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```less
    /// a {
    ///   top: red;
    /// }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```less
    /// a {
    ///   top: 0;
    /// }
    /// ```
    "less/declaration-property-value-no-unknown", correctness;
    #[derive(Debug, Clone)]
    pub struct LessDeclarationPropertyValueNoUnknown {
        inner: DeclarationPropertyValueNoUnknown,
    }
}

impl CssRule for LessDeclarationPropertyValueNoUnknown {
    fn from_configuration(primary: Option<&Value>, secondary: Option<&Value>) -> Option<Self> {
        if primary?.as_bool() != Some(true) {
            return None;
        }
        let secondary = secondary.and_then(Value::as_object);
        Some(Self {
            inner: DeclarationPropertyValueNoUnknown::from_config_for(secondary, Self::NAME, false),
        })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let mut state = FileState::new(ctx.source);
        let nodes = ctx.nodes();
        for node in nodes.iter() {
            let AstKind::Declaration(decl) = node.kind() else {
                continue;
            };
            if hidden_declaration(node) {
                continue;
            }
            self.check_node(node, decl, &mut state, ctx);
        }
    }
}

impl LessDeclarationPropertyValueNoUnknown {
    fn check_node<'a>(
        &self,
        node: &AstNode<'_>,
        decl: &'a oxc_css_parser::ast::Declaration<'a>,
        state: &mut FileState,
        ctx: &mut LintContext<'a>,
    ) {
        if !ctx.is_standard_declaration(decl) {
            return;
        }
        let prop = ctx.slice(ident_span(&decl.name)).trim();
        if prop.starts_with('@') {
            return;
        }
        let value = ctx
            .source
            .get(decl.colon_span.end as usize..decl.span.end as usize)
            .unwrap_or("");
        if value.contains("@{") || value.contains('@') {
            return;
        }
        self.inner.check_declaration_for(node, decl, state, ctx);
    }
}

crate::impl_rule_runner!(LessDeclarationPropertyValueNoUnknown, run_once);
