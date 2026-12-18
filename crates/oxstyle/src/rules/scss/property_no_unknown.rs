//! Disallows unknown properties in SCSS (`scss/property-no-unknown`).

use regex::Regex;
use serde_json::Value;

use super::common::{NodeKind, is_standard_syntax_property_scss, tree};
use crate::{
    context::LintContext,
    rules::CssRule,
    utils::{options_matches, parse_option_matchers, secondary_bool},
};

crate::define_oxstyle_rule! {
    /// Disallow unknown properties while understanding SCSS nested properties.
    ///
    /// Reference: <https://github.com/stylelint-scss/stylelint-scss/blob/master/src/rules/property-no-unknown/README.md>
    ///
    /// ### What it does
    ///
    /// Disallow unknown properties. Should be used instead of Stylelint's
    /// [property-no-unknown](https://stylelint.io/user-guide/rules/property-no-unknown). This
    /// rule considers properties defined in the
    /// [CSS Specifications and browser specific properties](https://github.com/betit/known-css-properties#source)
    /// to be known.
    ///
    /// ### Why is this bad?
    ///
    /// An unknown property is usually a typo and is ignored by browsers; Sass-aware checking
    /// avoids false positives for variables and interpolation.
    ///
    /// ### Examples
    ///
    /// Examples of **incorrect** code for this rule:
    /// ```scss
    /// a {
    ///   colr: blue;
    /// }
    /// ```
    ///
    /// Examples of **correct** code for this rule:
    /// ```scss
    /// a {
    ///   color: green;
    /// }
    /// ```
    "scss/property-no-unknown", correctness;
    #[derive(Debug, Clone)]
    pub struct ScssPropertyNoUnknown {
        ignore_properties: Vec<crate::utils::OptionMatcher>,
        ignore_selectors: Vec<crate::utils::OptionMatcher>,
        ignore_at_rules: Vec<crate::utils::OptionMatcher>,
        check_prefixed: bool,
    }
}

impl CssRule for ScssPropertyNoUnknown {
    fn from_configuration(primary: Option<&Value>, secondary: Option<&Value>) -> Option<Self> {
        if primary?.as_bool() != Some(true) {
            return None;
        }
        let secondary = secondary.and_then(Value::as_object);
        Some(Self {
            ignore_properties: parse_option_matchers(secondary, "ignoreProperties"),
            ignore_selectors: parse_option_matchers(secondary, "ignoreSelectors"),
            ignore_at_rules: parse_option_matchers(secondary, "ignoreAtRules"),
            check_prefixed: secondary_bool(secondary, "checkPrefixed").unwrap_or(false),
        })
    }

    fn run_once<'a>(&self, ctx: &mut LintContext<'a>) {
        let tree = tree(ctx);
        let vendor_re = Regex::new(r"^(-\w+-)").expect("valid regex");
        for (id, _) in tree.nodes.iter().enumerate().skip(1) {
            let Some(decl) = tree.nodes[id].decl() else {
                continue;
            };
            let raw_prop = decl.prop;
            let has_namespace = raw_prop.find('.');
            let unprefixed = has_namespace.map_or(raw_prop, |index| &raw_prop[index + 1..]);
            let mut prop = unprefixed
                .strip_prefix(['*', '_'])
                .unwrap_or(unprefixed)
                .to_string();
            if !is_standard_syntax_property_scss(&prop)
                || prop.starts_with("--")
                || (!self.check_prefixed && vendor_re.is_match(&prop))
                || options_matches(&self.ignore_properties, &prop)
            {
                continue;
            }
            let parent_id = tree.nodes[id].parent.unwrap_or(0);
            if let NodeKind::Rule { selector, .. } = tree.nodes[parent_id].kind
                && options_matches(&self.ignore_selectors, selector)
            {
                continue;
            }
            let mut node = Some(parent_id);
            let mut ignored = false;
            while let Some(current) = node {
                if let Some(rule) = tree.nodes[current].at_rule()
                    && options_matches(&self.ignore_at_rules, rule.name)
                {
                    ignored = true;
                    break;
                }
                node = tree.nodes[current].parent;
            }
            if ignored {
                continue;
            }
            let mut pointer = parent_id;
            let mut custom_property_set = false;
            while pointer != 0 {
                match tree.nodes[pointer].kind {
                    NodeKind::Rule { selector, .. } if selector.ends_with(':') => {
                        if selector.starts_with("--") {
                            custom_property_set = true;
                            break;
                        }
                        prop = format!("{}-{prop}", selector.trim_end_matches(':'));
                        pointer = tree.nodes[pointer].parent.unwrap_or(0);
                    }
                    NodeKind::Declaration {
                        prop: parent_prop, ..
                    } if tree.nodes[pointer].open_brace.is_some() => {
                        if parent_prop.starts_with("--") {
                            custom_property_set = true;
                            break;
                        }
                        prop = format!("{parent_prop}-{prop}");
                        pointer = tree.nodes[pointer].parent.unwrap_or(0);
                    }
                    _ => break,
                }
            }
            if custom_property_set {
                continue;
            }
            if crate::rules::standard::property_no_unknown::is_known_property(&prop)
                || (self.check_prefixed
                    && matches!(
                        prop.to_ascii_lowercase().as_str(),
                        "-webkit-overflow-scrolling" | "-moz-box-flex" | "-khtml-opacity"
                    ))
            {
                continue;
            }
            ctx.report(
                Self::NAME,
                tree.word_span(id, &prop),
                format!("Unexpected unknown property \"{prop}\""),
            );
        }
    }
}

crate::impl_rule_runner!(ScssPropertyNoUnknown, run_once);
