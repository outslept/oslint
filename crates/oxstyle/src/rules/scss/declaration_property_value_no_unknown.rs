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
    utils::{decl_value_span, ident_span},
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

/// Formats Stylelint's `rejectedParseError` message.
#[must_use]
fn rejected_parse_error_message(property: &str, value: &str) -> String {
    format!("Cannot parse property value \"{value}\" for property \"{property}\"")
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
            if hidden_declaration(node) && !inside_sass_nesting_declaration(node, ctx) {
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
        let value_span = decl_value_span(ctx.source, decl);
        let value = value_span.map_or("", |span| ctx.slice(span));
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
        let compound = nested_property_name(node, prop, ctx);
        let property = compound.as_deref().unwrap_or(prop);
        if (value.contains('$') || (value.starts_with("alpha(") && value.contains('=')))
            && let Some(span) = value_span
        {
            ctx.report(
                Self::NAME,
                span,
                rejected_parse_error_message(property, value),
            );
            return;
        }
        if let Some(compound) = compound {
            self.inner
                .check_declaration_for_prop(node, decl, &compound, state, ctx);
        } else {
            self.inner.check_declaration_for(node, decl, state, ctx);
        }
    }
}

/// Returns the compound property name when `node` sits inside a nested property,
/// mirroring Stylelint's `isNestedProperty(parent.selector) || parent.type === "decl"`.
fn nested_property_name(node: &AstNode<'_>, prop: &str, ctx: &LintContext<'_>) -> Option<String> {
    let selector_part = |text: &str| {
        let mut parts = text.split(' ');
        let has_nested = parts.clone().any(|part| part.ends_with(':'));
        has_nested
            .then(|| parts.find(|part| part.ends_with(':')))
            .flatten()
            .map(str::to_string)
    };
    let parent_candidate = |kind: AstKind<'_>| -> Option<String> {
        match kind {
            AstKind::QualifiedRule(rule) => selector_part(ctx.slice(rule.selector.span).trim()),
            AstKind::UnknownQualifiedRule(rule) => {
                selector_part(ctx.slice(rule.prelude.span).trim())
            }
            AstKind::Declaration(parent_decl) => {
                let name = ctx.slice(ident_span(&parent_decl.name)).trim();
                (!name.is_empty()).then(|| name.to_string())
            }
            _ => None,
        }
    };

    let mut ancestors = ctx
        .nodes()
        .ancestors(node.id())
        .map(AstNode::kind)
        .filter(|kind| {
            !matches!(
                kind,
                AstKind::SimpleBlock(_) | AstKind::SassNestingDeclaration(_)
            )
        });
    let first = ancestors.next()?;
    let is_nested_parent = match first {
        AstKind::QualifiedRule(rule) => {
            selector_part(ctx.slice(rule.selector.span).trim()).is_some()
        }
        AstKind::UnknownQualifiedRule(rule) => {
            selector_part(ctx.slice(rule.prelude.span).trim()).is_some()
        }
        AstKind::Declaration(_) => true,
        _ => false,
    };
    if !is_nested_parent {
        return None;
    }

    let mut compound = prop.to_string();
    let mut current = parent_candidate(first);
    while let Some(selector) = current {
        if selector.starts_with("--") {
            break;
        }
        let prefix = selector.replacen(':', "", 1);
        compound = format!("{prefix}-{compound}");
        current = ancestors.next().and_then(parent_candidate);
    }
    Some(compound)
}

/// Declarations inside a Sass nested property block (`font: { size: 10px }`) are
/// descendants of the parent declaration's value, where the dispatcher normally
/// hides declaration nodes. Stylelint's `walkDecls` still visits them.
fn inside_sass_nesting_declaration(node: &AstNode<'_>, ctx: &LintContext<'_>) -> bool {
    ctx.nodes()
        .ancestors(node.id())
        .any(|ancestor| matches!(ancestor.kind(), AstKind::SassNestingDeclaration(_)))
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
