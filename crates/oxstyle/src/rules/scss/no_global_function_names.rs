//! Disallows global Sass function names in favor of module-qualified ones
//! (`scss/no-global-function-names`).

use serde_json::Value;

use super::common::{function_calls, tree};
use crate::{context::LintContext, rules::CssRule};

crate::define_oxstyle_rule! {
    /// Prefer module-qualified built-in Sass functions.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/no-global-function-names/README.md>
    ///
    /// ### What it does
    ///
    /// Disallows the use of global function names, as these global functions are now located
    /// inside built-in Sass modules. A full list of disallowed names (and their alternatives)
    /// is located
    /// [here](https://github.com/sass/sass/blob/main/accepted/module-system.md#built-in-modules-1).
    ///
    /// ### Why is this bad?
    ///
    /// Global Sass functions are deprecated in favor of module-qualified calls such as
    /// `color.adjust()`, and unqualified names can conflict with CSS functions.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// a {
    ///     background: adjust-color(#6b717f, $red: 15);
    /// }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// @use "sass:color";
    /// a {
    ///     background: color.adjust(#6b717f, $red: 15);
    /// }
    /// ```
    "scss/no-global-function-names", style;
    #[derive(Debug, Clone)]
    pub struct ScssNoGlobalFunctionNames;
}

impl CssRule for ScssNoGlobalFunctionNames {
    fn from_configuration(primary: Option<&Value>, _secondary: Option<&Value>) -> Option<Self> {
        (primary?.as_bool() == Some(true)).then_some(Self)
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        let source = tree.source;
        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            let span = if let Some(decl) = tree.nodes[id].decl() {
                decl.value_span
            } else if let Some(rule) = tree.nodes[id].at_rule() {
                rule.params_span
            } else {
                continue;
            };
            for call in function_calls(source, span) {
                let clean = call.name.trim_start_matches("#{").trim();
                if clean.is_empty() {
                    continue;
                }
                if let Some(message) = error_message(clean) {
                    ctx.report(Self::NAME, tree.word_span(id, clean), message);
                }
            }
        }
    }
}

fn error_message(name: &str) -> Option<String> {
    let package = package_of(name)?;
    if let Some((old_rule, new_rule)) = rule_mapping(name) {
        return Some(format!(
            "Expected {package}.{new_rule} instead of {old_rule}"
        ));
    }
    if let Some(rename) = renamed(name) {
        return Some(format!("Expected {package}.{rename} instead of {name}"));
    }
    Some(format!("Expected {package}.{name} instead of {name}"))
}

fn package_of(name: &str) -> Option<&'static str> {
    Some(match name {
        "red" | "blue" | "green" | "mix" | "hue" | "saturation" | "lightness" | "complement"
        | "adjust-color" | "scale-color" | "change-color" | "ie-hex-str" | "lighten"
        | "adjust-hue" | "darken" | "desaturate" | "opacify" | "transparentize" => "color",
        "map-get" | "map-merge" | "map-remove" | "map-keys" | "map-values" | "map-has-key" => "map",
        "unquote" | "quote" | "str-length" | "str-insert" | "str-index" | "str-slice"
        | "to-upper-case" | "to-lower-case" | "unique-id" => "string",
        "percentage" | "ceil" | "floor" | "abs" | "random" | "unit" | "unitless" | "comparable" => {
            "math"
        }
        "length" | "nth" | "set-nth" | "join" | "append" | "zip" | "index" | "list-separator" => {
            "list"
        }
        "feature-exists"
        | "variable-exists"
        | "global-variable-exists"
        | "function-exists"
        | "mixin-exists"
        | "inspect"
        | "get-function"
        | "type-of"
        | "call"
        | "content-exists"
        | "keywords" => "meta",
        "selector-nest" | "selector-append" | "selector-replace" | "selector-unify"
        | "is-superselector" | "simple-selectors" | "selector-parse" | "selector-extend" => {
            "selector"
        }
        _ => return None,
    })
}

fn renamed(name: &str) -> Option<&'static str> {
    Some(match name {
        "adjust-color" => "adjust",
        "scale-color" => "scale",
        "change-color" => "change",
        "map-get" => "get",
        "map-merge" => "merge",
        "map-remove" => "remove",
        "map-keys" => "keys",
        "map-values" => "values",
        "map-has-key" => "has-key",
        "str-length" => "length",
        "str-insert" => "insert",
        "str-index" => "index",
        "str-slice" => "slice",
        "unitless" => "is-unitless",
        "comparable" => "compatible",
        "list-separator" => "separator",
        "selector-nest" => "nest",
        "selector-append" => "append",
        "selector-replace" => "replace",
        "selector-unify" => "unify",
        "selector-parse" => "parse",
        "selector-extend" => "extend",
        "lighten" | "adjust-hue" | "darken" | "desaturate" | "opacify" | "saturate"
        | "transparentize" => "adjust",
        _ => return None,
    })
}

fn rule_mapping(name: &str) -> Option<(&'static str, &'static str)> {
    Some(match name {
        "lighten" => (
            "lighten($color, $amount)",
            "adjust($color, $lightness: $amount)",
        ),
        "adjust-hue" => (
            "adjust-hue($color, $amount)",
            "adjust($color, $hue: $amount)",
        ),
        "darken" => (
            "darken($color, $amount)",
            "adjust($color, $lightness: -$amount)",
        ),
        "desaturate" => (
            "desaturate($color, $amount)",
            "adjust($color, $saturation: -$amount)",
        ),
        "opacify" => (
            "opacify($color, $amount)",
            "adjust($color, $alpha: -$amount)",
        ),
        "saturate" => (
            "saturate($color, $amount)",
            "adjust($color, $saturation: $amount)",
        ),
        "transparentize" => (
            "transparentize($color, $amount)",
            "adjust($color, $alpha: -$amount)",
        ),
        _ => return None,
    })
}

crate::impl_rule_runner!(ScssNoGlobalFunctionNames, run_once);
