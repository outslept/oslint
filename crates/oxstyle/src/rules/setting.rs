//! A rule's configured value, as the rule engine receives it.
//!
//! Config loading produces these; rule set construction consumes them. The type lives here so
//! that `rules` does not depend on `config`.

use std::{
    collections::{BTreeMap, HashMap},
    sync::Arc,
};

use serde_json::{Map, Value};

use crate::{
    diagnostic::{Issue, Severity},
    utils::rule_options::{Normalized, PrimaryKind, normalize},
};

/// Enabled rules only, ordered by name (so rule execution order is deterministic).
pub type RuleSettings = BTreeMap<String, RuleSetting>;

pub(crate) fn parse_severity(value: &str) -> Option<Severity> {
    match value {
        "warning" => Some(Severity::Warning),
        "error" => Some(Severity::Error),
        _ => None,
    }
}

/// Custom diagnostic message from a rule's secondary `message` option: a single string,
/// or a map of message keys (`expected`, `rejected`, ...).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RuleCustomMessage {
    Single(Arc<str>),
    Keyed(HashMap<String, Arc<str>>),
}

impl RuleCustomMessage {
    fn parse(value: &Value) -> Result<Self, &'static str> {
        match value {
            Value::String(text) => Ok(Self::Single(Arc::from(text.as_str()))),
            Value::Object(map) if map.is_empty() => Err("must not be an empty object"),
            Value::Object(map) => {
                let mut keyed = HashMap::with_capacity(map.len());
                for (key, value) in map {
                    let text = value.as_str().ok_or("object values must be strings")?;
                    keyed.insert(key.clone(), Arc::from(text));
                }
                Ok(Self::Keyed(keyed))
            }
            _ => Err("must be a string or an object of strings"),
        }
    }

    /// The template for `key`, or the single message.
    #[cfg(test)]
    pub fn template(&self, key: Option<&str>) -> Option<&Arc<str>> {
        match self {
            Self::Single(message) => Some(message),
            Self::Keyed(map) => key.and_then(|key| map.get(key)),
        }
    }

    /// Substitutes `%s` placeholders in the template with `args`. Missing arguments leave
    /// the placeholder as is.
    #[cfg(test)]
    pub fn format(&self, key: Option<&str>, args: &[&str]) -> Option<String> {
        let template = self.template(key)?.as_ref();
        if args.is_empty() || !template.contains("%s") {
            return Some(template.to_owned());
        }
        let mut out = String::with_capacity(template.len() + 16);
        let mut segments = template.split("%s");
        if let Some(first) = segments.next() {
            out.push_str(first);
        }
        for (index, segment) in segments.enumerate() {
            out.push_str(args.get(index).copied().unwrap_or("%s"));
            out.push_str(segment);
        }
        Some(out)
    }
}

/// Universal secondary options shared by all rules (everything except `severity`, which
/// is stored on [`RuleSetting`]). Parsed once, at load time.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CommonOptions {
    pub message: Option<RuleCustomMessage>,
    pub url: Option<Arc<str>>,
    /// `oxstyle-disable` (and compatible `stylelint-disable`) comments for this rule are
    /// themselves reported.
    pub report_disables: bool,
    pub disable_fix: bool,
}

impl CommonOptions {
    fn parse(secondary: &Map<String, Value>, rule: &str, issues: &mut Vec<Issue>) -> Self {
        let mut meta = Self::default();
        let mut bad = |key: &str, message: &str| {
            issues.push(Issue::error(format!("rules.{rule}.{key}"), message));
        };
        if let Some(value) = secondary.get("message") {
            match RuleCustomMessage::parse(value) {
                Ok(message) => meta.message = Some(message),
                Err(why) => bad("message", why),
            }
        }
        if let Some(value) = secondary.get("url") {
            match value.as_str() {
                Some(url) => meta.url = Some(Arc::from(url)),
                None => bad("url", "must be a string"),
            }
        }
        if let Some(value) = secondary.get("reportDisables") {
            match value.as_bool() {
                Some(flag) => meta.report_disables = flag,
                None => bad("reportDisables", "must be a boolean"),
            }
        }
        if let Some(value) = secondary.get("disableFix") {
            match value.as_bool() {
                Some(flag) => meta.disable_fix = flag,
                None => bad("disableFix", "must be a boolean"),
            }
        }
        meta
    }
}

#[derive(Debug, Clone)]
pub struct RuleSetting {
    pub primary: Option<Value>,
    pub secondary: Option<Map<String, Value>>,
    /// The `severity` secondary option. `None` means the `defaultSeverity` of the
    /// configuration that applies to the file, or `error` when it has none.
    pub severity: Option<Severity>,
    pub meta: CommonOptions,
}

impl RuleSetting {
    /// Builds a setting, deriving `meta` from `secondary` (invalid meta values are
    /// ignored; use [`parse_rule_setting`] when problems must be reported).
    #[cfg(test)]
    pub fn new(
        primary: Value,
        secondary: Option<Map<String, Value>>,
        severity: Option<Severity>,
    ) -> Self {
        let meta = secondary
            .as_ref()
            .map(|secondary| CommonOptions::parse(secondary, "", &mut Vec::new()))
            .unwrap_or_default();
        Self {
            primary: Some(primary),
            secondary,
            severity,
            meta,
        }
    }
}

/// Parses one entry of `rules`. `None` means the rule is off (`null` or `[null, ..]`) or
/// its value was unusable; unusable values add an error to `issues`.
///
/// The shape of the value is Stylelint's `normalizeRuleSettings`. Two of its results have
/// no representation in a [`RuleSetting`]: no primary option (`[]`) and a secondary option
/// that is not an object (`[x, 5]`). Stylelint runs the rule and reports an invalid option
/// on every file; until that is ported they are configuration errors here.
pub fn parse_rule_setting(
    name: &str,
    value: Value,
    issues: &mut Vec<Issue>,
) -> Option<RuleSetting> {
    let path = || format!("rules.{name}");
    let Normalized { primary, secondary } = normalize(value, primary_kind(name))?;
    let secondary = match secondary {
        None => None,
        Some(Value::Object(map)) => Some(map),
        Some(_) => {
            issues.push(Issue::error(
                path(),
                "the secondary option must be an object",
            ));
            return None;
        }
    };

    let mut severity = None;
    let meta = match &secondary {
        Some(secondary) => {
            if let Some(value) = secondary.get("severity") {
                match value.as_str().and_then(parse_severity) {
                    Some(parsed) => severity = Some(parsed),
                    None => issues.push(Issue::error(
                        format!("rules.{name}.severity"),
                        "must be \"error\" or \"warning\"",
                    )),
                }
            }
            CommonOptions::parse(secondary, name, issues)
        }
        None => CommonOptions::default(),
    };

    if primary.is_none() {
        // A rule with no primary option can still run when its constructor accepts
        // an absent primary (for example `string-no-newline`); rules that require a
        // primary option keep reporting the configuration error (D17).
        let probe_secondary = secondary.clone().map(Value::Object);
        if super::RuleEnum::from_rule_name(name, None, probe_secondary.as_ref()).is_none() {
            issues.push(Issue::error(
                path(),
                "the rule has no primary option; use null to turn the rule off",
            ));
            return None;
        }
    }

    Some(RuleSetting {
        primary,
        secondary,
        severity,
        meta,
    })
}

/// The shape of the rule's primary option.
fn primary_kind(name: &str) -> PrimaryKind {
    if is_list_primary(name) {
        PrimaryKind::List
    } else {
        PrimaryKind::Single
    }
}

/// Rules whose primary option is itself an array (`primaryOptionArray` in Stylelint).
/// For them a one-element array (`["rgb"]`) is the list, not `[primary]`.
fn is_list_primary(name: &str) -> bool {
    matches!(
        name,
        "at-rule-allowed-list"
            | "at-rule-disallowed-list"
            | "comment-word-disallowed-list"
            | "function-allowed-list"
            | "function-disallowed-list"
            | "function-url-scheme-allowed-list"
            | "function-url-scheme-disallowed-list"
            | "media-feature-name-allowed-list"
            | "media-feature-name-disallowed-list"
            | "order/order"
            | "order/properties-order"
            | "property-allowed-list"
            | "property-disallowed-list"
            | "rule-nesting-at-rule-required-list"
            | "selector-attribute-name-disallowed-list"
            | "selector-attribute-operator-allowed-list"
            | "selector-attribute-operator-disallowed-list"
            | "selector-combinator-allowed-list"
            | "selector-combinator-disallowed-list"
            | "selector-disallowed-list"
            | "selector-pseudo-class-allowed-list"
            | "selector-pseudo-class-disallowed-list"
            | "selector-pseudo-element-allowed-list"
            | "selector-pseudo-element-disallowed-list"
            | "unit-allowed-list"
            | "unit-disallowed-list"
            | "value-type-custom-property-required-list"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn parse(name: &str, value: Value) -> (Option<RuleSetting>, Vec<Issue>) {
        let mut issues = Vec::new();
        let setting = parse_rule_setting(name, value, &mut issues);
        (setting, issues)
    }

    /// The primary option of a value that must parse cleanly.
    fn primary_of(name: &str, value: Value) -> Value {
        let (setting, issues) = parse(name, value);
        assert!(issues.is_empty(), "{issues:?}");
        setting
            .expect("the rule is enabled")
            .primary
            .expect("primary option")
    }

    #[test]
    fn one_element_array_is_a_list_only_for_list_rules() {
        let (list, _) = parse("function-allowed-list", json!(["rgb"]));
        assert_eq!(list.unwrap().primary, Some(json!(["rgb"])));
        let (plain, _) = parse("color-hex-length", json!(["short"]));
        assert_eq!(plain.unwrap().primary, Some(json!("short")));
    }

    #[test]
    fn primary_with_options_and_severity() {
        let (setting, issues) = parse(
            "unit-allowed-list",
            json!([["px", "em"], {"severity": "warning"}]),
        );
        let setting = setting.unwrap();
        assert!(issues.is_empty());
        assert_eq!(setting.primary, Some(json!(["px", "em"])));
        assert_eq!(setting.severity, Some(Severity::Warning));
    }

    #[test]
    fn plain_rule_values_follow_normalize_rule_settings() {
        for (value, primary) in [
            (json!(2), json!(2)),
            (json!([2]), json!(2)),
            (json!("always"), json!("always")),
            (json!(["always"]), json!("always")),
            (json!(true), json!(true)),
            (json!([false]), json!(false)),
        ] {
            assert_eq!(
                primary_of("block-no-empty", value.clone()),
                primary,
                "{value}"
            );
        }
        for (value, primary) in [
            (json!([2, {"severity": "warning"}]), json!(2)),
            (json!(["always", {"severity": "warning"}]), json!("always")),
            (json!([true, {"severity": "warning"}]), json!(true)),
            (
                json!(["alphabetical", {"severity": "warning"}]),
                json!("alphabetical"),
            ),
        ] {
            let (setting, issues) = parse("block-no-empty", value.clone());
            let setting = setting.expect("enabled");
            assert!(issues.is_empty(), "{value}: {issues:?}");
            assert_eq!(setting.primary, Some(primary), "{value}");
            assert_eq!(setting.severity, Some(Severity::Warning), "{value}");
        }
    }

    #[test]
    fn list_rule_values_follow_normalize_rule_settings() {
        let name = "function-allowed-list";
        for (value, primary) in [
            (json!(["calc", "rgba"]), json!(["calc", "rgba"])),
            (json!([["calc", "rgba"]]), json!(["calc", "rgba"])),
            (
                json!([{"foo": 1}, {"foo": 2}]),
                json!([{"foo": 1}, {"foo": 2}]),
            ),
        ] {
            assert_eq!(primary_of(name, value.clone()), primary, "{value}");
        }
        for (value, primary) in [
            (
                json!([["calc", "rgba"], {"severity": "warning"}]),
                json!(["calc", "rgba"]),
            ),
            (
                json!([[{"foo": 1}, {"foo": 2}], {"severity": "warning"}]),
                json!([{"foo": 1}, {"foo": 2}]),
            ),
        ] {
            let (setting, issues) = parse(name, value.clone());
            let setting = setting.expect("enabled");
            assert!(issues.is_empty(), "{value}: {issues:?}");
            assert_eq!(setting.primary, Some(primary), "{value}");
            assert_eq!(setting.severity, Some(Severity::Warning), "{value}");
        }
    }

    #[test]
    fn off_forms() {
        for name in ["block-no-empty", "function-allowed-list"] {
            for value in [json!(null), json!([null])] {
                assert!(parse(name, value).0.is_none());
            }
        }
    }

    #[test]
    fn the_string_off_is_a_primary_option_not_a_switch() {
        let (setting, issues) = parse("block-no-empty", json!("off"));
        assert!(issues.is_empty(), "{issues:?}");
        assert_eq!(setting.unwrap().primary, Some(json!("off")));
    }

    #[test]
    fn empty_array_is_the_list_for_list_rules() {
        let (list, issues) = parse("unit-disallowed-list", json!([]));
        assert_eq!(list.unwrap().primary, Some(json!([])));
        assert!(issues.is_empty());
    }

    #[test]
    fn empty_array_differs_from_stylelint_it_is_a_config_error() {
        let (setting, issues) = parse("block-no-empty", json!([]));
        assert!(setting.is_none());
        assert_eq!(issues.len(), 1, "{issues:?}");
        assert!(issues[0].is_error());
        assert_eq!(issues[0].path, "rules.block-no-empty");
    }

    #[test]
    fn empty_array_runs_a_rule_that_accepts_no_primary() {
        let (setting, issues) = parse("string-no-newline", json!([]));
        let setting = setting.expect("the rule is enabled");
        assert_eq!(setting.primary, None);
        assert!(issues.is_empty(), "{issues:?}");
    }

    #[test]
    fn non_object_secondary_differs_from_stylelint_it_is_a_config_error() {
        let (setting, issues) = parse("block-no-empty", json!([true, 5]));
        assert!(setting.is_none());
        assert_eq!(issues.len(), 1, "{issues:?}");
        assert!(issues[0].is_error());
    }

    #[test]
    fn items_after_the_secondary_option_are_ignored() {
        let (setting, issues) = parse("block-no-empty", json!(["a", {"severity": "warning"}, "c"]));
        let setting = setting.unwrap();
        assert!(issues.is_empty(), "{issues:?}");
        assert_eq!(setting.primary, Some(json!("a")));
        assert_eq!(setting.severity, Some(Severity::Warning));
    }

    #[test]
    fn invalid_severity_differs_from_stylelint_it_is_a_config_error() {
        let (setting, issues) = parse("block-no-empty", json!([true, {"severity": "fatal"}]));
        assert_eq!(setting.unwrap().severity, None);
        assert_eq!(issues[0].path, "rules.block-no-empty.severity");
    }

    #[test]
    fn severity_is_left_to_the_config_when_the_rule_sets_none() {
        let (setting, issues) = parse("block-no-empty", json!(true));
        assert!(issues.is_empty(), "{issues:?}");
        assert_eq!(setting.unwrap().severity, None);
    }

    #[test]
    fn keyed_message_is_parsed_once() {
        let (setting, issues) = parse(
            "color-hex-length",
            json!(["short", {"message": {"expected": "Expected %s to be %s"}, "reportDisables": true}]),
        );
        let setting = setting.unwrap();
        assert!(issues.is_empty(), "{issues:?}");
        assert!(setting.meta.report_disables);
        let message = setting.meta.message.unwrap();
        assert_eq!(
            message
                .format(Some("expected"), &["#ffffff", "#fff"])
                .as_deref(),
            Some("Expected #ffffff to be #fff")
        );
    }

    #[test]
    fn invalid_meta_values_differ_from_stylelint_they_are_config_errors() {
        let (_, issues) = parse(
            "block-no-empty",
            json!([true, {"message": 1, "url": 2, "reportDisables": "yes", "disableFix": 3}]),
        );
        assert_eq!(issues.len(), 4, "{issues:?}");
    }
}
