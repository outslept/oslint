use std::sync::OnceLock;

use serde::Deserialize;
use serde_json::{Map, Value};

use crate::{
    diagnostic::Issue,
    rules::{RuleSettings, parse_rule_setting},
};

const RECOMMENDED_JSON: &str = include_str!("recommended.json");
const STANDARD_JSON: &str = include_str!("standard.json");
const RECOMMENDED_SCSS_JSON: &str = include_str!("recommended-scss.json");
const STANDARD_SCSS_JSON: &str = include_str!("standard-scss.json");
const RECOMMENDED_LESS_JSON: &str = include_str!("recommended-less.json");
const STANDARD_LESS_JSON: &str = include_str!("standard-less.json");

#[derive(Clone, Copy)]
pub(super) enum Preset {
    Recommended,
    Standard,
    RecommendedScss,
    StandardScss,
    RecommendedLess,
    StandardLess,
}

impl Preset {
    #[cfg(test)]
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Recommended => "recommended",
            Self::Standard => "standard",
            Self::RecommendedScss => "recommended-scss",
            Self::StandardScss => "standard-scss",
            Self::RecommendedLess => "recommended-less",
            Self::StandardLess => "standard-less",
        }
    }
}

pub(super) struct Found {
    pub(super) preset: Preset,
}

pub(super) fn lookup(name: &str) -> Option<Found> {
    let preset = match name {
        "oxstyle:recommended" | "stylelint:recommended" | "stylelint-config-recommended" => {
            Preset::Recommended
        }
        "oxstyle:standard" | "stylelint:standard" | "stylelint-config-standard" => Preset::Standard,
        "stylelint-config-recommended-scss" => Preset::RecommendedScss,
        "stylelint-config-standard-scss" => Preset::StandardScss,
        "stylelint-config-recommended-less" => Preset::RecommendedLess,
        "stylelint-config-standard-less" => Preset::StandardLess,
        _ => return None,
    };
    Some(Found { preset })
}

pub(super) fn apply(preset: Preset, rules: &mut RuleSettings, issues: &mut Vec<Issue>) {
    let file = file(preset);
    if let Some(parent) = file.extends.as_deref().and_then(lookup) {
        apply(parent.preset, rules, issues);
    }
    for (name, value) in &file.rules {
        match parse_rule_setting(name, value.clone(), issues) {
            Some(setting) => {
                rules.insert(name.clone(), setting);
            }
            None => {
                rules.remove(name);
            }
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PresetFile {
    #[serde(default)]
    extends: Option<String>,
    rules: Map<String, Value>,
}

struct PresetCell {
    cell: OnceLock<PresetFile>,
    json: &'static str,
}

impl PresetCell {
    const fn new(json: &'static str) -> Self {
        Self {
            cell: OnceLock::new(),
            json,
        }
    }

    fn get(&self) -> &PresetFile {
        self.cell
            .get_or_init(|| serde_json::from_str(self.json).expect("built-in preset is valid JSON"))
    }
}

static RECOMMENDED: PresetCell = PresetCell::new(RECOMMENDED_JSON);
static STANDARD: PresetCell = PresetCell::new(STANDARD_JSON);
static RECOMMENDED_SCSS: PresetCell = PresetCell::new(RECOMMENDED_SCSS_JSON);
static STANDARD_SCSS: PresetCell = PresetCell::new(STANDARD_SCSS_JSON);
static RECOMMENDED_LESS: PresetCell = PresetCell::new(RECOMMENDED_LESS_JSON);
static STANDARD_LESS: PresetCell = PresetCell::new(STANDARD_LESS_JSON);

fn file(preset: Preset) -> &'static PresetFile {
    match preset {
        Preset::Recommended => RECOMMENDED.get(),
        Preset::Standard => STANDARD.get(),
        Preset::RecommendedScss => RECOMMENDED_SCSS.get(),
        Preset::StandardScss => STANDARD_SCSS.get(),
        Preset::RecommendedLess => RECOMMENDED_LESS.get(),
        Preset::StandardLess => STANDARD_LESS.get(),
    }
}

/// The raw JSON shape of a built-in preset, for the `extends` resolver.
pub(super) fn value(preset: Preset) -> Value {
    let file = file(preset);
    let mut map = Map::new();
    if let Some(extends) = &file.extends {
        map.insert("extends".into(), Value::String(extends.clone()));
    }
    map.insert("rules".into(), Value::Object(file.rules.clone()));
    Value::Object(map)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::rules::validate_setting;

    const ALL_PRESETS: [Preset; 6] = [
        Preset::Recommended,
        Preset::Standard,
        Preset::RecommendedScss,
        Preset::StandardScss,
        Preset::RecommendedLess,
        Preset::StandardLess,
    ];

    fn rules_of(preset: Preset) -> RuleSettings {
        let mut rules = RuleSettings::new();
        let mut issues = Vec::new();
        apply(preset, &mut rules, &mut issues);
        let shown: Vec<String> = issues.iter().map(ToString::to_string).collect();
        assert!(shown.is_empty(), "{shown:?}");
        rules
    }

    fn json_of(preset: Preset) -> &'static str {
        match preset {
            Preset::Recommended => RECOMMENDED_JSON,
            Preset::Standard => STANDARD_JSON,
            Preset::RecommendedScss => RECOMMENDED_SCSS_JSON,
            Preset::StandardScss => STANDARD_SCSS_JSON,
            Preset::RecommendedLess => RECOMMENDED_LESS_JSON,
            Preset::StandardLess => STANDARD_LESS_JSON,
        }
    }

    #[test]
    fn standard_extends_recommended() {
        let recommended = rules_of(Preset::Recommended);
        let standard = rules_of(Preset::Standard);
        assert!(recommended.len() >= 40);
        assert!(standard.len() > recommended.len());
        assert!(recommended.keys().all(|name| standard.contains_key(name)));
    }

    #[test]
    fn scss_and_less_presets_include_plugin_rules() {
        let recommended_scss = rules_of(Preset::RecommendedScss);
        let standard_scss = rules_of(Preset::StandardScss);
        assert!(recommended_scss.contains_key("scss/at-rule-no-unknown"));
        assert!(standard_scss.contains_key("scss/dollar-variable-pattern"));
        let recommended_less = rules_of(Preset::RecommendedLess);
        let standard_less = rules_of(Preset::StandardLess);
        assert!(recommended_less.contains_key("less/color-no-invalid-hex"));
        assert!(standard_less.contains_key("less/no-duplicate-variables"));
        assert!(standard_less.contains_key("import-notation"));
    }

    #[test]
    fn parent_chain_is_resolvable_and_finite() {
        for preset in ALL_PRESETS {
            if let Some(parent) = file(preset).extends.as_deref() {
                assert!(lookup(parent).is_some(), "{}", preset.label());
            }
        }
    }

    #[test]
    fn all_preset_rules_are_known_and_accept_their_own_options() {
        for preset in ALL_PRESETS {
            let mut issues = Vec::new();
            for (name, setting) in &rules_of(preset) {
                validate_setting(name, Some(setting), &mut issues);
            }
            let shown: Vec<String> = issues.iter().map(ToString::to_string).collect();
            assert!(shown.is_empty(), "{}: {shown:?}", preset.label());
        }
    }

    #[test]
    fn every_core_preset_entry_is_enabled() {
        let recommended = file(Preset::Recommended).rules.len();
        let standard = file(Preset::Standard).rules.len();
        assert_eq!(rules_of(Preset::Recommended).len(), recommended);
        assert_eq!(rules_of(Preset::Standard).len(), recommended + standard);
    }

    #[test]
    fn standard_does_not_repeat_recommended_rules() {
        let recommended = file(Preset::Recommended);
        let repeated: Vec<&String> = file(Preset::Standard)
            .rules
            .keys()
            .filter(|name| recommended.rules.contains_key(*name))
            .collect();
        assert!(repeated.is_empty(), "{repeated:?}");
    }

    #[test]
    fn preset_json_has_no_duplicate_rule_keys() {
        for preset in ALL_PRESETS {
            let text = json_of(preset);
            let duplicated: Vec<&String> = file(preset)
                .rules
                .keys()
                .filter(|name| text.matches(&format!("\"{name}\":")).count() != 1)
                .collect();
            assert!(duplicated.is_empty(), "{}: {duplicated:?}", preset.label());
        }
    }

    #[test]
    fn applying_a_preset_replaces_matching_rules_and_keeps_the_others() {
        let mut issues = Vec::new();
        let mut rules = RuleSettings::new();
        for (name, value) in [
            ("number-max-precision", json!(2)),
            ("max-nesting-depth", json!(3)),
        ] {
            let setting = parse_rule_setting(name, value, &mut issues).expect("enabled");
            rules.insert(name.to_owned(), setting);
        }
        apply(Preset::Standard, &mut rules, &mut issues);
        assert_eq!(rules["number-max-precision"].primary, Some(json!(4)));
        assert_eq!(rules["max-nesting-depth"].primary, Some(json!(3)));
    }

    #[test]
    fn lookup_knows_exactly_the_documented_names() {
        let cases: [(&str, Option<&str>); 12] = [
            ("oxstyle:recommended", Some("recommended")),
            ("stylelint:recommended", Some("recommended")),
            ("stylelint-config-recommended", Some("recommended")),
            ("oxstyle:standard", Some("standard")),
            ("stylelint:standard", Some("standard")),
            ("stylelint-config-standard", Some("standard")),
            (
                "stylelint-config-recommended-scss",
                Some("recommended-scss"),
            ),
            (
                "stylelint-config-recommended-less",
                Some("recommended-less"),
            ),
            ("stylelint-config-standard-scss", Some("standard-scss")),
            ("stylelint-config-standard-less", Some("standard-less")),
            ("stylelint-config-prettier", None),
            ("", None),
        ];
        for (name, expected) in cases {
            let actual = lookup(name).map(|found| found.preset.label());
            assert_eq!(actual, expected, "{name:?}");
        }
    }
}
