//! Requires interpolation of variables in certain SCSS contexts
//! (`scss/dollar-variable-no-missing-interpolation`).

use regex::Regex;
use serde_json::Value;

use super::common::{NodeKind, Tree, tree};
use crate::{context::LintContext, diagnostic::Fix, rules::CssRule};

const CUSTOM_IDENT_PROPERTIES: &[&str] = &[
    "animation",
    "animation-name",
    "counter-reset",
    "counter-increment",
    "list-style-type",
    "will-change",
];

crate::define_oxstyle_rule! {
    /// Require `#{...}` interpolation for variables used with custom identifiers.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/dollar-variable-no-missing-interpolation/README.md>
    ///
    /// ### What it does
    ///
    /// Flags four situations where Sass variables need interpolation: string-valued variables
    /// in custom identifier properties, variables in custom identifier at-rules, variables in
    /// `@supports` conditions, and variables in CSS custom properties.
    ///
    /// ### Why is this bad?
    ///
    /// Without interpolation, Sass treats the variable name as literal text where an
    /// interpolated value is expected.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// $foo: "bar"; // String value
    ///
    /// .class {
    ///   animation-name: $foo; // ✗ Requires interpolation
    /// }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// $foo: "bar"; // String value
    ///
    /// .class {
    ///   animation-name: #{$foo}; // ✓ Properly interpolated
    /// }
    /// ```
    "scss/dollar-variable-no-missing-interpolation", correctness, fix = fix;
    #[derive(Debug, Clone)]
    pub struct ScssDollarVariableNoMissingInterpolation;
}

impl CssRule for ScssDollarVariableNoMissingInterpolation {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        (primary?.as_bool() == Some(true)).then_some(Self)
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        let var_ref = Regex::new(r"^(?:[\w-]+\.)?\$[\w-]+$").expect("valid regex");
        let mut string_valued = Vec::new();
        let mut all_vars = Vec::new();
        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            let Some((prop, value, ..)) = tree.nodes[id]
                .decl()
                .map(|d| (d.prop, d.value, d.prop_span, d.value_span))
            else {
                continue;
            };
            if prop.starts_with("--")
                && value.starts_with('$')
                && !all_vars.contains(&value.to_string())
            {
                all_vars.push(value.to_string());
                continue;
            }
            if !prop.starts_with('$') || all_vars.iter().any(|v| v == prop) {
                continue;
            }
            if is_quoted_string(value) {
                string_valued.push(prop.to_string());
            }
            all_vars.push(prop.to_string());
        }
        let mut reported = std::collections::HashSet::new();
        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            match tree.nodes[id].kind {
                NodeKind::Declaration {
                    prop,
                    value,
                    value_span,
                    ..
                } => {
                    let custom = prop.starts_with("--");
                    let custom_ident = CUSTOM_IDENT_PROPERTIES.contains(&prop);
                    if !custom && !custom_ident {
                        continue;
                    }
                    check_value(
                        ctx,
                        &tree,
                        id,
                        prop,
                        value,
                        value_span,
                        &mut reported,
                        &string_valued,
                        &all_vars,
                        &var_ref,
                        custom,
                        |name| {
                            if custom {
                                name.rsplit('.')
                                    .next()
                                    .is_some_and(|part| part.starts_with('$'))
                            } else {
                                string_valued.iter().any(|v| v == name)
                            }
                        },
                    );
                }
                NodeKind::AtRule {
                    name,
                    params,
                    params_span,
                    ..
                } if !all_vars.is_empty()
                    && matches!(name, "supports" | "counter-style" | "keyframes") =>
                {
                    let node_name = format!("@{name}");
                    let string_only = name == "supports";
                    check_value(
                        ctx,
                        &tree,
                        id,
                        &node_name,
                        params,
                        params_span,
                        &mut reported,
                        &string_valued,
                        &all_vars,
                        &var_ref,
                        false,
                        |variable| {
                            if string_only {
                                string_valued.iter().any(|v| v == variable)
                            } else {
                                all_vars.iter().any(|v| v == variable)
                            }
                        },
                    );
                }
                _ => {}
            }
        }
    }
}

fn is_quoted_string(value: &str) -> bool {
    value.len() >= 2
        && ((value.starts_with('"') && value.ends_with('"'))
            || (value.starts_with('\'') && value.ends_with('\'')))
}

fn variable_references(value: &str) -> Vec<(usize, usize, String)> {
    let bytes = value.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    let mut quote = None;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        if b == b'"' || b == b'\'' {
            quote = Some(b);
            i += 1;
            continue;
        }
        if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
            if let Some(end) = value[i + 2..].find("*/") {
                i += 2 + end + 2;
                continue;
            }
            break;
        }
        if b == b'$' {
            let mut start = i;
            let mut end = i + 1;
            while end < bytes.len()
                && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_' || bytes[end] == b'-')
            {
                end += 1;
            }
            while start > 0 {
                let prev = bytes[start - 1];
                if prev.is_ascii_alphanumeric() || prev == b'_' || prev == b'-' || prev == b'.' {
                    start -= 1;
                } else {
                    break;
                }
            }
            if end > i + 1 {
                out.push((start, end, value[start..end].to_string()));
            }
            i = end;
            continue;
        }
        i += 1;
    }
    out
}

fn inside_interpolation(value: &str, offset: usize) -> bool {
    let bytes = &value.as_bytes()[..offset];
    let mut depth = 0usize;
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'#' && bytes.get(i + 1) == Some(&b'{') {
            depth += 1;
            i += 2;
            continue;
        }
        if bytes[i] == b'}' {
            depth = depth.saturating_sub(1);
        }
        i += 1;
    }
    depth > 0
}

fn wrap_variables(value: &str, wrap_functions: bool) -> String {
    let calls = super::common::function_calls(
        value,
        oxc_css_parser::Span {
            start: 0,
            end: value.len() as u32,
        },
    );
    let mut ranges = std::collections::BTreeSet::new();
    for (start, end, _) in variable_references(value)
        .into_iter()
        .filter(|(start, _, _)| !inside_interpolation(value, *start))
    {
        let mut selected = (start, end);
        if wrap_functions {
            let mut enclosing: Vec<&super::common::FunctionCall<'_>> = calls
                .iter()
                .filter(|call| call.open_paren < start as u32 && end as u32 <= call.close_paren)
                .collect();
            enclosing.sort_by_key(|call| call.name_start);
            let last_native = enclosing.iter().rposition(|call| {
                crate::rules::standard::function_no_unknown::is_known_function(call.name)
            });
            let chosen = match last_native {
                Some(native_index) => enclosing
                    .iter()
                    .skip(native_index + 1)
                    .find(|call| {
                        !crate::rules::standard::function_no_unknown::is_known_function(call.name)
                    })
                    .copied(),
                None => enclosing
                    .iter()
                    .find(|call| {
                        !crate::rules::standard::function_no_unknown::is_known_function(call.name)
                    })
                    .copied(),
            };
            if let Some(call) = chosen {
                selected = (call.name_start as usize, call.close_paren as usize + 1);
            }
        }
        ranges.insert(selected);
    }
    let mut out = value.to_string();
    for (start, end) in ranges.into_iter().rev() {
        out.insert(end, '}');
        out.insert_str(start, "#{");
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn check_value(
    ctx: &mut LintContext<'_>,
    tree: &Tree<'_>,
    id: usize,
    node_name: &str,
    value: &str,
    value_span: oxc_css_parser::Span,
    reported: &mut std::collections::HashSet<usize>,
    _string_valued: &[String],
    _all_vars: &[String],
    var_ref: &Regex,
    _custom: bool,
    should_report: impl Fn(&str) -> bool,
) {
    if reported.contains(&id) {
        return;
    }
    let Some((_, _, variable)) = variable_references(value)
        .into_iter()
        .find(|(start, _, name)| {
            var_ref.is_match(name) && !inside_interpolation(value, *start) && should_report(name)
        })
    else {
        return;
    };
    reported.insert(id);
    let fixed = wrap_variables(value, _custom || node_name.starts_with("--"));
    let fix = Fix::single(value_span, fixed).with_node(tree.nodes[id].range);
    ctx.report_with_fix(
        ScssDollarVariableNoMissingInterpolation::NAME,
        tree.word_span(id, &variable),
        format!("Expected variable {variable} to be interpolated when using it with {node_name}"),
        fix,
    );
}

crate::impl_rule_runner!(ScssDollarVariableNoMissingInterpolation, run_once);
