//! Per-file lint options, the patch type used to merge configuration and CLI
//! overrides, and `languageOptions` (custom syntax definitions and directionality).
//!
//! Plain data plus case-insensitive lookups; lookups allocate only when the input
//! contains upper-case ASCII.

use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
};

use serde::{Deserialize, Deserializer};

use crate::{
    diagnostic::Severity,
    utils::{OneOrMany, rule_options::Matcher},
};

/// Stylelint's `DisableSettings`: `boolean | [boolean, { except?, severity? }]`, used by
/// `reportNeedlessDisables`, `reportInvalidScopeDisables`,
/// `reportDescriptionlessDisables` and `reportUnscopedDisables`.
#[derive(Debug, Clone, Default)]
pub struct DisableReportSetting {
    pub enabled: bool,
    /// With `enabled`, rules exempt from the check; without it, the only rules checked.
    /// The strings and regular expressions of the config, in order.
    pub(crate) except: Vec<Matcher>,
    /// The explicit `severity` option; `None` means the config's `defaultSeverity`,
    /// resolved when the config is built for a file.
    pub(crate) severity: Option<Severity>,
}

impl DisableReportSetting {
    /// Mirrors `optionsMatches(options, 'except', rule)`.
    pub(crate) fn excepts(&self, rule: &str) -> bool {
        self.except.iter().any(|matcher| matcher.is_match(rule))
    }

    /// The severity of the report; unresolved settings fall back to `error`.
    pub(crate) fn severity(&self) -> Severity {
        self.severity.unwrap_or_default()
    }
}

/// Effective run options for one file.
#[derive(Debug, Clone, Default)]
pub struct LintOptions {
    pub ignore_disables: bool,
    /// `quiet` from the config/override; a rule warning is dropped when true.
    pub quiet: bool,
    /// `fix` from the config/override; `true` fixes in strict mode unless a CLI/API
    /// `--fix[=lax|strict]` option overrides it.
    pub fix: bool,
    pub report_needless_disables: Option<DisableReportSetting>,
    pub report_invalid_scope_disables: Option<DisableReportSetting>,
    pub report_descriptionless_disables: Option<DisableReportSetting>,
    pub report_unscoped_disables: Option<DisableReportSetting>,
    pub compute_edit_info: bool,
    pub configuration_comment: Option<String>,
    /// `languageOptions`, exposed to rules through `LintContext::language`.
    pub language: LanguageOptions,
}

/// Rule names the disable-comment reports need, computed once per resolved config.
#[derive(Debug, Default, Clone)]
pub struct DisableScope {
    enabled: HashSet<String>,
    report_disables: HashSet<String>,
}

impl DisableScope {
    /// `enabled`: every configured rule. `report_disables`: rules with `reportDisables: true`.
    #[must_use]
    pub fn new(enabled: HashSet<String>, report_disables: HashSet<String>) -> Self {
        Self {
            enabled,
            report_disables,
        }
    }

    /// Whether `rule` is enabled in the config.
    pub(crate) fn is_enabled(&self, rule: &str) -> bool {
        self.enabled.contains(rule)
    }

    /// Whether `reportDisables` is on for `rule`.
    pub(crate) fn reports_disables(&self, rule: &str) -> bool {
        self.report_disables.contains(rule)
    }
}

fn lower(text: &str) -> Cow<'_, str> {
    if text.bytes().any(|byte| byte.is_ascii_uppercase()) {
        Cow::Owned(text.to_ascii_lowercase())
    } else {
        Cow::Borrowed(text)
    }
}

/// Custom at-rule under `languageOptions.syntax.atRules[name]`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct AtRuleSyntaxDescriptor {
    /// Optional documentation string from Stylelint's syntax definition; not used by rules.
    #[serde(default)]
    pub comment: Option<String>,
    /// Prelude syntax definition.
    pub prelude: Option<String>,
    /// Allowed descriptors and their grammars (names lower-cased on load).
    pub descriptors: HashMap<String, String>,
}

/// `languageOptions.syntax`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SyntaxOptions {
    /// Keys lower-cased, without a leading `@`.
    pub at_rules: HashMap<String, AtRuleSyntaxDescriptor>,
    /// Lower-cased.
    pub css_wide_keywords: HashSet<String>,
    /// Keys lower-cased.
    pub properties: HashMap<String, String>,
    /// Kept as written.
    pub types: HashMap<String, String>,
    /// `category -> units`, both lower-cased and trimmed.
    pub units: HashMap<String, Vec<String>>,
    /// Union of all categories, for O(1) lookup.
    pub all_custom_units: HashSet<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
struct RawSyntaxOptions {
    at_rules: HashMap<String, AtRuleSyntaxDescriptor>,
    css_wide_keywords: Vec<String>,
    properties: HashMap<String, String>,
    types: HashMap<String, String>,
    units: HashMap<String, OneOrMany<String>>,
}

impl<'de> Deserialize<'de> for SyntaxOptions {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let raw = RawSyntaxOptions::deserialize(deserializer)?;
        let mut out = Self::default();
        for (name, descriptor) in raw.at_rules {
            let descriptors = descriptor
                .descriptors
                .into_iter()
                .map(|(key, grammar)| (key.to_ascii_lowercase(), grammar))
                .collect();
            out.at_rules.insert(
                name.trim_start_matches('@').to_ascii_lowercase(),
                AtRuleSyntaxDescriptor {
                    comment: descriptor.comment,
                    prelude: descriptor.prelude,
                    descriptors,
                },
            );
        }
        for keyword in raw.css_wide_keywords {
            out.css_wide_keywords.insert(keyword.to_ascii_lowercase());
        }
        for (property, grammar) in raw.properties {
            out.properties
                .insert(property.to_ascii_lowercase(), grammar);
        }
        out.types = raw.types;
        for (category, units) in raw.units {
            let mut normalized = Vec::with_capacity(units.len());
            for unit in units.into_vec() {
                let unit = unit.trim().to_ascii_lowercase();
                if unit.is_empty() {
                    continue;
                }
                out.all_custom_units.insert(unit.clone());
                normalized.push(unit);
            }
            out.units.insert(category.to_ascii_lowercase(), normalized);
        }
        Ok(out)
    }
}

/// `languageOptions.directionality`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct DirectionalityOptions {
    /// Block flow direction, e.g. `"top-to-bottom"`.
    pub block: Option<String>,
    /// Inline flow direction, `"left-to-right"` or `"right-to-left"`.
    pub inline: Option<String>,
}

/// `languageOptions`. A file override replaces the whole value; nothing is merged.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct LanguageOptions {
    pub syntax: SyntaxOptions,
    pub directionality: DirectionalityOptions,
}

impl LanguageOptions {
    /// Whether `name` (with or without a leading `@`) is a custom at-rule.
    #[must_use]
    pub fn is_custom_at_rule(&self, name: &str) -> bool {
        let at_rules = &self.syntax.at_rules;
        !at_rules.is_empty() && at_rules.contains_key(&*lower(name.trim_start_matches('@')))
    }

    /// Whether `descriptor` is declared for the custom at-rule `at_rule`.
    #[must_use]
    pub fn is_custom_at_rule_descriptor(&self, at_rule: &str, descriptor: &str) -> bool {
        let at_rules = &self.syntax.at_rules;
        if at_rules.is_empty() {
            return false;
        }
        at_rules
            .get(&*lower(at_rule.trim_start_matches('@')))
            .is_some_and(|at| at.descriptors.contains_key(&*lower(descriptor)))
    }

    /// Whether `keyword` is a custom CSS-wide keyword.
    #[must_use]
    pub fn is_custom_css_wide_keyword(&self, keyword: &str) -> bool {
        let set = &self.syntax.css_wide_keywords;
        !set.is_empty() && set.contains(&*lower(keyword))
    }

    /// Whether `property` is a custom property name.
    #[must_use]
    pub fn is_custom_property_name(&self, property: &str) -> bool {
        let map = &self.syntax.properties;
        !map.is_empty() && map.contains_key(&*lower(property))
    }

    /// The custom grammar for `property`, if `languageOptions.syntax.properties`
    /// defines one. A grammar starting with `|` extends the default grammar.
    #[must_use]
    pub fn property_grammar(&self, property: &str) -> Option<&str> {
        self.syntax
            .properties
            .get(&*lower(property))
            .map(String::as_str)
    }

    /// Whether `unit` is a custom unit of any category.
    #[must_use]
    pub fn is_custom_unit(&self, unit: &str) -> bool {
        let set = &self.syntax.all_custom_units;
        !set.is_empty() && set.contains(&*lower(unit))
    }
}

/// A partial set of [`LintOptions`]: `None` leaves the current value alone. Patches are
/// applied in order and later ones win.
#[derive(Clone, Debug, Default)]
pub struct LintPatch {
    pub ignore_disables: Option<bool>,
    pub quiet: Option<bool>,
    pub fix: Option<bool>,
    pub report_needless_disables: Option<DisableReportSetting>,
    pub report_invalid_scope_disables: Option<DisableReportSetting>,
    pub report_descriptionless_disables: Option<DisableReportSetting>,
    pub report_unscoped_disables: Option<DisableReportSetting>,
    pub compute_edit_info: Option<bool>,
    pub configuration_comment: Option<String>,
}

impl LintPatch {
    pub(crate) fn apply(&self, options: &mut LintOptions) {
        // Exhaustive on purpose: a new field that is not handled here fails to compile.
        let Self {
            ignore_disables,
            quiet,
            fix,
            report_needless_disables,
            report_invalid_scope_disables,
            report_descriptionless_disables,
            report_unscoped_disables,
            compute_edit_info,
            configuration_comment,
        } = self;
        if let Some(value) = ignore_disables {
            options.ignore_disables = *value;
        }
        if let Some(value) = quiet {
            options.quiet = *value;
        }
        if let Some(value) = fix {
            options.fix = *value;
        }
        if let Some(value) = compute_edit_info {
            options.compute_edit_info = *value;
        }
        if let Some(comment) = configuration_comment {
            options.configuration_comment = Some(comment.clone());
        }
        assign_if_set(
            &mut options.report_needless_disables,
            report_needless_disables.as_ref(),
        );
        assign_if_set(
            &mut options.report_invalid_scope_disables,
            report_invalid_scope_disables.as_ref(),
        );
        assign_if_set(
            &mut options.report_descriptionless_disables,
            report_descriptionless_disables.as_ref(),
        );
        assign_if_set(
            &mut options.report_unscoped_disables,
            report_unscoped_disables.as_ref(),
        );
    }
}

fn assign_if_set(slot: &mut Option<DisableReportSetting>, patch: Option<&DisableReportSetting>) {
    if let Some(setting) = patch {
        *slot = Some(setting.clone());
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    fn setting(except: &[&str]) -> DisableReportSetting {
        DisableReportSetting {
            except: except
                .iter()
                .map(|pattern| Matcher::parse(pattern).unwrap())
                .collect(),
            ..DisableReportSetting::default()
        }
    }

    #[test]
    fn except_matches_literals_and_regular_expressions() {
        let s = setting(&["color-hex-length", "/^at-rule-/"]);
        assert!(s.excepts("color-hex-length"));
        assert!(s.excepts("at-rule-no-unknown"));
        assert!(!s.excepts("block-no-empty"));
        assert!(!s.excepts("Color-Hex-Length"));
    }

    #[test]
    fn an_empty_except_list_excepts_nothing() {
        assert!(!setting(&[]).excepts("any-rule"));
    }

    #[test]
    fn a_setting_defaults_to_off_with_inherited_severity() {
        let s = DisableReportSetting::default();
        assert!(!s.enabled);
        assert_eq!(s.severity, None);
        assert_eq!(s.severity(), Severity::Error);
    }

    #[test]
    fn default_lint_options_are_inert() {
        let options = LintOptions::default();
        assert!(!options.ignore_disables && !options.compute_edit_info);
        assert!(options.configuration_comment.is_none());
        assert!(options.report_needless_disables.is_none());
        assert!(options.report_invalid_scope_disables.is_none());
        assert!(options.report_descriptionless_disables.is_none());
        assert!(options.report_unscoped_disables.is_none());
        assert_eq!(options.language, LanguageOptions::default());
    }

    #[test]
    fn scope_lookups() {
        let scope = DisableScope::new(
            ["a".to_owned(), "b".to_owned()].into(),
            ["a".to_owned()].into(),
        );
        assert!(scope.is_enabled("b") && !scope.is_enabled("c"));
        assert!(scope.reports_disables("a") && !scope.reports_disables("b"));
    }

    #[test]
    fn the_default_scope_knows_no_rules() {
        let scope = DisableScope::default();
        assert!(!scope.is_enabled("a") && !scope.reports_disables("a"));
    }
}

#[cfg(test)]
mod language_tests {
    use super::*;
    use serde_json::{Value, json};

    fn parse(value: Value) -> LanguageOptions {
        serde_json::from_value(value).expect("valid languageOptions")
    }

    fn rejects(value: Value) -> bool {
        serde_json::from_value::<LanguageOptions>(value).is_err()
    }

    #[test]
    fn lower_borrows_unless_there_is_something_to_lower() {
        assert!(matches!(lower("custom-unit"), Cow::Borrowed(_)));
        assert!(matches!(lower(""), Cow::Borrowed(_)));
        assert!(matches!(lower("Custom"), Cow::Owned(ref s) if s == "custom"));
    }

    #[test]
    fn deserializes_and_normalizes() {
        let lang = parse(json!({
            "syntax": {
                "atRules": {
                    "custom-at": {
                        "comment": "documentation only",
                        "prelude": "<custom-ident>",
                        "descriptors": { "custom-desc": "<length>" }
                    }
                },
                "cssWideKeywords": ["custom-global"],
                "properties": { "custom-prop": "<color>" },
                "units": { "length": [" rpx ", "upx"] }
            },
            "directionality": { "block": "top-to-bottom", "inline": "left-to-right" }
        }));
        assert!(lang.is_custom_at_rule("custom-at"));
        assert!(lang.is_custom_at_rule("@CUSTOM-AT"));
        assert!(lang.is_custom_at_rule_descriptor("custom-at", "Custom-Desc"));
        assert!(!lang.is_custom_at_rule_descriptor("custom-at", "other"));
        assert!(lang.is_custom_css_wide_keyword("CUSTOM-GLOBAL"));
        assert!(lang.is_custom_property_name("Custom-Prop"));
        assert!(lang.is_custom_unit("rpx"));
        assert!(lang.is_custom_unit("UPX"));
        assert_eq!(lang.directionality.inline.as_deref(), Some("left-to-right"));
        assert_eq!(
            lang.syntax.at_rules["custom-at"].comment.as_deref(),
            Some("documentation only")
        );
    }

    #[test]
    fn language_option_keys_are_lower_cased_differs_from_stylelint() {
        // D14: Stylelint does not normalise these keys; oslint lower-cases them.
        let lang = parse(json!({"syntax": {
            "atRules": {"@Custom": {}},
            "cssWideKeywords": ["Custom-Global"],
            "properties": {"Custom-Prop": "<color>"},
            "units": {"Length": ["RPX"]}
        }}));
        assert!(lang.syntax.at_rules.contains_key("custom"));
        assert!(lang.syntax.css_wide_keywords.contains("custom-global"));
        assert!(lang.syntax.properties.contains_key("custom-prop"));
        assert!(lang.syntax.units.contains_key("length"));
    }

    #[test]
    fn at_rule_names_are_stored_lower_cased_without_the_at_sign() {
        let lang = parse(json!({"syntax": {"atRules": {"@Custom-At": {}}}}));
        assert!(lang.syntax.at_rules.contains_key("custom-at"));
        assert!(lang.is_custom_at_rule("custom-at"));
        assert!(lang.is_custom_at_rule("@custom-at"));
        assert!(!lang.is_custom_at_rule("custom"));
        assert!(!lang.is_custom_at_rule(""));
    }

    #[test]
    fn descriptors_belong_to_their_own_at_rule() {
        let lang = parse(json!({"syntax": {"atRules": {
            "one": {"descriptors": {"Alpha": "<length>"}},
            "two": {}
        }}}));
        assert!(lang.is_custom_at_rule_descriptor("@ONE", "alpha"));
        assert!(!lang.is_custom_at_rule_descriptor("two", "alpha"));
        assert!(!lang.is_custom_at_rule_descriptor("missing", "alpha"));
    }

    #[test]
    fn units_accept_a_string_or_an_array_and_drop_blank_entries() {
        let lang = parse(json!({"syntax": {"units": {
            "Length": "RPX",
            "angle": ["TWIST", "  ", ""]
        }}}));
        assert!(lang.is_custom_unit("rpx"));
        assert!(lang.is_custom_unit("Twist"));
        assert!(!lang.is_custom_unit(""));
        assert_eq!(lang.syntax.units["length"], ["rpx"]);
        assert_eq!(lang.syntax.units["angle"], ["twist"]);
    }

    #[test]
    fn custom_units_are_the_union_of_every_category() {
        let lang = parse(json!({"syntax": {"units": {
            "length": ["rpx"],
            "resolution": ["ppu"]
        }}}));
        assert_eq!(lang.syntax.all_custom_units.len(), 2);
        assert!(lang.is_custom_unit("rpx") && lang.is_custom_unit("ppu"));
        assert!(!lang.is_custom_unit("px"));
    }

    #[test]
    fn keywords_and_properties_are_lower_cased_and_types_are_kept_as_written() {
        let lang = parse(json!({"syntax": {
            "cssWideKeywords": ["Custom-Global"],
            "properties": {"Custom-Prop": "<color>"},
            "types": {"MyType": "<length>"}
        }}));
        assert!(lang.is_custom_css_wide_keyword("custom-global"));
        assert!(lang.is_custom_property_name("CUSTOM-PROP"));
        assert!(!lang.is_custom_property_name("other"));
        assert_eq!(lang.syntax.types["MyType"], "<length>");
    }

    #[test]
    fn an_empty_object_is_the_default() {
        assert_eq!(parse(json!({})), LanguageOptions::default());
        assert_eq!(parse(json!({"syntax": {}})), LanguageOptions::default());
    }

    #[test]
    fn unknown_keys_are_rejected_at_every_level() {
        assert!(rejects(json!({"sytnax": {}})));
        assert!(rejects(json!({"syntax": {"unit": {}}})));
        assert!(rejects(
            json!({"syntax": {"atRules": {"a": {"prelud": "x"}}}})
        ));
        assert!(rejects(json!({"directionality": {"blok": "x"}})));
    }

    #[test]
    fn values_of_the_wrong_type_are_rejected() {
        assert!(rejects(json!({"syntax": {"cssWideKeywords": "x"}})));
        assert!(rejects(json!({"syntax": {"properties": {"a": 1}}})));
        assert!(rejects(json!({"syntax": "none"})));
    }

    #[test]
    fn empty_options_match_nothing() {
        let lang = LanguageOptions::default();
        assert!(!lang.is_custom_unit("px"));
        assert!(!lang.is_custom_at_rule("@x"));
        assert!(!lang.is_custom_at_rule_descriptor("x", "y"));
        assert!(!lang.is_custom_css_wide_keyword("initial"));
        assert!(!lang.is_custom_property_name("--x"));
    }
}

#[cfg(test)]
mod patch_tests {
    use super::*;

    fn report(enabled: bool) -> DisableReportSetting {
        DisableReportSetting {
            enabled,
            ..DisableReportSetting::default()
        }
    }

    type FieldReader = fn(&LintOptions) -> Option<bool>;

    #[test]
    fn only_set_fields_are_applied() {
        let mut options = LintOptions::default();
        let compute_before = options.compute_edit_info;
        let patch = LintPatch {
            ignore_disables: Some(true),
            ..LintPatch::default()
        };
        patch.apply(&mut options);
        assert!(options.ignore_disables);
        assert_eq!(options.compute_edit_info, compute_before);
    }

    #[test]
    fn empty_patch_keeps_every_existing_value() {
        let base = LintOptions::default();
        let mut options = LintOptions {
            ignore_disables: !base.ignore_disables,
            compute_edit_info: !base.compute_edit_info,
            configuration_comment: Some("base".into()),
            report_needless_disables: Some(report(true)),
            report_invalid_scope_disables: Some(report(true)),
            report_descriptionless_disables: Some(report(true)),
            report_unscoped_disables: Some(report(true)),
            ..base
        };
        let before = (options.ignore_disables, options.compute_edit_info);
        LintPatch::default().apply(&mut options);
        assert_eq!((options.ignore_disables, options.compute_edit_info), before);
        assert_eq!(options.configuration_comment.as_deref(), Some("base"));
        assert!(options.report_needless_disables.is_some());
        assert!(options.report_invalid_scope_disables.is_some());
        assert!(options.report_descriptionless_disables.is_some());
        assert!(options.report_unscoped_disables.is_some());
    }

    #[test]
    fn each_report_field_is_patched_independently() {
        let cases: [(LintPatch, FieldReader); 4] = [
            (
                LintPatch {
                    report_needless_disables: Some(report(true)),
                    ..LintPatch::default()
                },
                |o| o.report_needless_disables.as_ref().map(|s| s.enabled),
            ),
            (
                LintPatch {
                    report_invalid_scope_disables: Some(report(true)),
                    ..LintPatch::default()
                },
                |o| o.report_invalid_scope_disables.as_ref().map(|s| s.enabled),
            ),
            (
                LintPatch {
                    report_descriptionless_disables: Some(report(true)),
                    ..LintPatch::default()
                },
                |o| {
                    o.report_descriptionless_disables
                        .as_ref()
                        .map(|s| s.enabled)
                },
            ),
            (
                LintPatch {
                    report_unscoped_disables: Some(report(true)),
                    ..LintPatch::default()
                },
                |o| o.report_unscoped_disables.as_ref().map(|s| s.enabled),
            ),
        ];
        for (patched, (patch, _)) in cases.iter().enumerate() {
            let mut options = LintOptions::default();
            patch.apply(&mut options);
            for (field, (_, read)) in cases.iter().enumerate() {
                let expected = (field == patched).then_some(true);
                assert_eq!(read(&options), expected, "patch {patched}, field {field}");
            }
        }
    }

    #[test]
    fn a_patch_can_switch_a_report_off() {
        let mut options = LintOptions {
            report_needless_disables: Some(report(true)),
            ..LintOptions::default()
        };
        let patch = LintPatch {
            report_needless_disables: Some(report(false)),
            ..LintPatch::default()
        };
        patch.apply(&mut options);
        assert_eq!(
            options.report_needless_disables.as_ref().map(|s| s.enabled),
            Some(false)
        );
    }

    #[test]
    fn later_patches_win() {
        let mut options = LintOptions::default();
        let config = LintPatch {
            ignore_disables: Some(false),
            configuration_comment: Some("config".into()),
            ..LintPatch::default()
        };
        let cli = LintPatch {
            ignore_disables: Some(true),
            ..LintPatch::default()
        };
        config.apply(&mut options);
        cli.apply(&mut options);
        assert!(options.ignore_disables);
        // The CLI patch did not mention the comment, so the config's value stays.
        assert_eq!(options.configuration_comment.as_deref(), Some("config"));
    }

    #[test]
    fn configuration_comment_is_copied() {
        let mut options = LintOptions::default();
        let patch = LintPatch {
            configuration_comment: Some("oslint".into()),
            ..LintPatch::default()
        };
        patch.apply(&mut options);
        assert_eq!(options.configuration_comment.as_deref(), Some("oslint"));
    }
}
