//! Disallows unknown property values in SCSS (`scss/declaration-property-value-no-unknown`).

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
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/declaration-property-value-no-unknown/README.md>
    ///
    /// ### What it does
    ///
    /// This rule considers values for properties defined in the CSS Specifications, up to and
    /// including Editor's Drafts, to be known. You can extend the syntax with the `properties`
    /// and `types` of Stylelint's shared
    /// [`languageOptions.syntax`](https://stylelint.io/user-guide/configure#languageoptions)
    /// configuration property, or with the `propertiesSyntax` and `typesSyntax` secondary
    /// options, which take precedence.
    ///
    /// ### Why is this bad?
    ///
    /// A value that does not match the property grammar is ignored by browsers; catching it at
    /// lint time avoids silent breakage.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```css
    /// a { top: red; }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```css
    /// a { top: 0; }
    /// ```
    "scss/declaration-property-value-no-unknown", correctness;
    #[derive(Debug, Clone)]
    pub struct ScssDeclarationPropertyValueNoUnknown {
        inner: DeclarationPropertyValueNoUnknown,
    }
}

impl CssRule for ScssDeclarationPropertyValueNoUnknown {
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

impl ScssDeclarationPropertyValueNoUnknown {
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
        if prop.starts_with("--") {
            return;
        }
        let value = ctx
            .source
            .get(decl.colon_span.end as usize..decl.span.end as usize)
            .unwrap_or("");
        if value.contains("${")
            || value.contains("#{")
            || value.contains("@{")
            || value.contains("rgba(#")
            || value.contains("rgb(#")
            || contains_dollar_variable(value)
            || has_top_level_math_operator(value)
        {
            return;
        }
        let mut parents = Vec::new();
        for ancestor in ctx.nodes().ancestors(node.id()) {
            if let AstKind::Declaration(parent_decl) = ancestor.kind() {
                let parent_prop = ctx.slice(ident_span(&parent_decl.name)).trim();
                if parent_prop.starts_with("--") {
                    return;
                }
                if !parent_prop.is_empty() {
                    parents.push(parent_prop.to_string());
                }
            }
        }
        if parents.is_empty() {
            self.inner.check_declaration_for(node, decl, state, ctx);
        } else {
            parents.reverse();
            let compound = format!("{}-{prop}", parents.join("-"));
            self.inner
                .check_declaration_for_prop(node, decl, &compound, state, ctx);
        }
    }
}

fn contains_dollar_variable(value: &str) -> bool {
    let bytes = value.as_bytes();
    for (index, &byte) in bytes.iter().enumerate() {
        if byte == b'$'
            && bytes
                .get(index + 1)
                .is_some_and(|&next| next.is_ascii_alphanumeric() || matches!(next, b'_' | b'-'))
        {
            return true;
        }
    }
    false
}

fn has_top_level_math_operator(value: &str) -> bool {
    let bytes = value.as_bytes();
    let mut depth = 0usize;
    let mut quote = None;
    for (index, &byte) in bytes.iter().enumerate() {
        if let Some(q) = quote {
            if byte == q {
                quote = None;
            }
            continue;
        }
        match byte {
            b'"' | b'\'' => quote = Some(byte),
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth = depth.saturating_sub(1),
            b'+' | b'-' | b'*' | b'/' if depth == 0 => {
                let before_ws = index > 0 && bytes[index - 1].is_ascii_whitespace();
                let after_ws = bytes
                    .get(index + 1)
                    .is_some_and(|next| next.is_ascii_whitespace());
                if before_ws && after_ws {
                    return true;
                }
            }
            _ => {}
        }
    }
    false
}

crate::impl_rule_runner!(ScssDeclarationPropertyValueNoUnknown, run_once);

#[cfg(test)]
mod tests {
    use crate::tester::Tester;
    use serde_json::json;

    #[test]
    fn calc_math_type_errors_are_not_reported_differs_from_stylelint() {
        Tester::new(
            "scss/declaration-property-value-no-unknown",
            json!([true]),
            ["a { height: calc(2px + 2); }", "a { height: calc(2); }"],
            [],
        )
        .with_custom_syntax("postcss-scss")
        .test();
    }
}
