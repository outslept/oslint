//! Rule reference and runtime registration.
//!
//! Each rule type documents its settings and examples. Search for the rule's
//! kebab-case configuration key to go directly to its type. A rule is only active
//! when selected by the configuration or a preset.

use std::sync::Arc;

mod executable;
mod rule;
mod rule_set;
mod setting;
#[cfg(test)]
pub(crate) mod tester;
mod validate;

#[cfg(test)]
pub(crate) use executable::CssRuleRunner;
pub(crate) use executable::ExecutableRule;
// `RuleMeta`, `RuleCategory` and `RuleFixMeta` are referenced by the rule macros.
pub(crate) use rule::RuleEnum;
pub use rule::{
    CssRule, RuleCategory, RuleFixMeta, RuleMeta, RuleRunFunctionsImplemented, RuleRunner,
};
pub(crate) use rule_set::RuleSet;
use setting::RuleCustomMessage;
pub(crate) use setting::parse_severity;
pub(crate) use setting::{RuleSetting, RuleSettings, parse_rule_setting};
pub(crate) use validate::validate_setting;

use rule_set::ActiveRule;

pub(crate) mod less;
pub(crate) mod order;
pub(crate) mod scss;
pub(crate) mod standard;
pub(crate) use standard::*;

/// Builds the active rules for a configuration, in deterministic name order.
///
/// A rule whose options disable it (or are invalid) is dropped.
pub(crate) fn build_rule_set(settings: &RuleSettings) -> RuleSet {
    let mut active = Vec::new();
    for (name, setting) in settings {
        if !RuleEnum::is_registered(name) {
            continue;
        }
        let secondary = setting.secondary.clone().map(serde_json::Value::Object);
        if let Some(rule) =
            RuleEnum::from_rule_name(name, setting.primary.as_ref(), secondary.as_ref())
        {
            active.push(ActiveRule::new(
                rule,
                setting.severity.unwrap_or_default(),
                custom_message(setting),
            ));
        }
    }
    RuleSet::new(active)
}

/// The single-string `message` option. Keyed messages are not applied yet.
fn custom_message(setting: &RuleSetting) -> Option<Arc<str>> {
    match &setting.meta.message {
        Some(RuleCustomMessage::Single(message)) => Some(Arc::clone(message)),
        _ => None,
    }
}

/// Whether `name` is a rule this build knows.
pub(crate) fn is_known_rule(name: &str) -> bool {
    RuleEnum::is_registered(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_rules_are_found_by_name() {
        assert!(is_known_rule("block-no-empty"));
        assert!(is_known_rule("comment-no-empty"));
        assert!(!is_known_rule("block-no-emptyy"));
    }
}
