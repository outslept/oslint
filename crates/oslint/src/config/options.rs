//! Typed Stylelint configuration primitives, option matchers, and `languageOptions`.
//!
//! Provides reusable `serde::Deserialize` wrappers over [`OptionMatcher`] and
//! [`PatternMatcher`] so individual lint rules can deserialize `[primary, secondary]`
//! configurations into compact typed structs without manual JSON traversal.

use std::{
    collections::{HashMap, HashSet},
    fmt,
    ops::Deref,
    path::PathBuf,
    sync::Arc,
};

use serde::{
    Deserialize, Deserializer,
    de::{self, MapAccess, SeqAccess, Visitor},
};
use serde_json::{Map, Value};

use crate::{
    diagnostic::Severity,
    utils::{OptionMatcher, PatternMatcher},
};

// =============================================================================
// `OneOrMany<T>`
// =============================================================================

/// Represents Stylelint's `type OneOrMany<T> = T | T[]`.
///
/// Deserializes from either a single value `T` or a JSON array `[T, ...]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OneOrMany<T>(pub Vec<T>);

impl<T> Default for OneOrMany<T> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<T> OneOrMany<T> {
    /// Creates an empty `OneOrMany`.
    #[inline]
    #[must_use]
    pub const fn new() -> Self {
        Self(Vec::new())
    }

    /// Consumes the wrapper and returns the underlying vector.
    #[inline]
    #[must_use]
    pub fn into_vec(self) -> Vec<T> {
        self.0
    }

    /// Returns a slice of the contained elements.
    #[inline]
    #[must_use]
    pub fn as_slice(&self) -> &[T] {
        &self.0
    }
}

impl<T> Deref for OneOrMany<T> {
    type Target = [T];

    #[inline]
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl<T> From<T> for OneOrMany<T> {
    fn from(value: T) -> Self {
        Self(vec![value])
    }
}

impl<T> From<Vec<T>> for OneOrMany<T> {
    fn from(values: Vec<T>) -> Self {
        Self(values)
    }
}

impl<'de, T> Deserialize<'de> for OneOrMany<T>
where
    T: Deserialize<'de>,
{
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Repr<T> {
            One(T),
            Many(Vec<T>),
        }

        match Repr::<T>::deserialize(deserializer)? {
            Repr::One(item) => Ok(Self(vec![item])),
            Repr::Many(items) => Ok(Self(items)),
        }
    }
}

// =============================================================================
// `StringOrRegex`, `MatcherList`, `MatcherMap`, `PatternOption`
// =============================================================================

/// Deserializable wrapper around [`OptionMatcher`] (`String | RegExp` in Stylelint).
///
/// Strings enclosed in `/pattern/flags` are compiled as regular expressions;
/// all other strings are matched as exact literals.
#[derive(Debug, Clone)]
pub struct StringOrRegex(pub OptionMatcher);

impl StringOrRegex {
    /// Parses a raw string as either a `/regex/flags` literal or an exact string.
    #[inline]
    #[must_use]
    pub fn parse(raw: &str) -> Self {
        Self(OptionMatcher::parse(raw))
    }

    /// Returns `true` if `input` matches (case-sensitive for literal strings).
    #[inline]
    #[must_use]
    pub fn is_match(&self, input: &str) -> bool {
        self.0.is_match(input)
    }

    /// Returns `true` if `input` matches (ASCII case-insensitive for literal strings).
    #[inline]
    #[must_use]
    pub fn is_match_ignore_ascii_case(&self, input: &str) -> bool {
        self.0.is_match_ignore_ascii_case(input)
    }
}

impl Deref for StringOrRegex {
    type Target = OptionMatcher;

    #[inline]
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl<'de> Deserialize<'de> for StringOrRegex {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let raw = String::deserialize(deserializer)?;
        Ok(Self::parse(&raw))
    }
}

/// Compiled list of [`OptionMatcher`]s deserialized from `OneOrMany<StringOrRegex>`.
///
/// Used for Stylelint secondary options such as `ignoreAtRules`, `ignoreProperties`,
/// `ignoreFunctions`, `ignoreUnits`, `ignoreTypes`, and `except`.
#[derive(Debug, Clone, Default)]
pub struct MatcherList(Vec<OptionMatcher>);

impl MatcherList {
    /// Creates an empty `MatcherList`.
    #[inline]
    #[must_use]
    pub const fn new() -> Self {
        Self(Vec::new())
    }

    /// Parses a `MatcherList` permissively from a JSON [`Value`] (ignoring non-string elements).
    #[must_use]
    pub fn from_json_value(val: &Value) -> Self {
        Self(crate::utils::parse_primary_option_matchers(val))
    }

    /// Returns `true` if the list contains no matchers.
    #[inline]
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Returns the number of matchers in the list.
    #[inline]
    #[must_use]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Returns a slice of the underlying [`OptionMatcher`]s.
    #[inline]
    #[must_use]
    pub fn as_slice(&self) -> &[OptionMatcher] {
        &self.0
    }

    /// Returns `true` if `input` matches any entry (case-sensitive for literal strings).
    #[inline]
    #[must_use]
    pub fn matches(&self, input: &str) -> bool {
        crate::utils::options_matches(&self.0, input)
    }

    /// Returns `true` if `input` matches any entry (ASCII case-insensitive for literal strings).
    #[inline]
    #[must_use]
    pub fn matches_ignore_ascii_case(&self, input: &str) -> bool {
        crate::utils::options_matches_ignore_case(&self.0, input)
    }
}

impl<'de> Deserialize<'de> for MatcherList {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let items = OneOrMany::<StringOrRegex>::deserialize(deserializer)?;
        Ok(Self(items.0.into_iter().map(|item| item.0).collect()))
    }
}

/// Compiled key-value matcher map deserialized from `Record<string, OneOrMany<StringOrRegex>>`.
///
/// Used for Stylelint options such as `ignoreProperties: { "color": ["/^--/"] }` or
/// `declaration-property-value-allowed-list`.
#[derive(Debug, Clone, Default)]
pub struct MatcherMap(Vec<(OptionMatcher, MatcherList)>);

impl MatcherMap {
    /// Creates an empty `MatcherMap`.
    #[inline]
    #[must_use]
    pub const fn new() -> Self {
        Self(Vec::new())
    }

    /// Returns `true` if the map has no entries.
    #[inline]
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Returns `true` if any entry's key matches `key` and its value list matches `value`
    /// (case-sensitive for literal strings).
    #[must_use]
    pub fn matches(&self, key: &str, value: &str) -> bool {
        self.0
            .iter()
            .any(|(k, v)| k.is_match(key) && v.matches(value))
    }

    /// Returns `true` if any entry's key matches `key` and its value list matches `value`
    /// (ASCII case-insensitive for literal strings).
    #[must_use]
    pub fn matches_ignore_ascii_case(&self, key: &str, value: &str) -> bool {
        self.0
            .iter()
            .any(|(k, v)| k.is_match_ignore_ascii_case(key) && v.matches_ignore_ascii_case(value))
    }

    /// Returns all value matcher lists whose key matcher matches `key`.
    pub fn matching_values<'a>(&'a self, key: &'a str) -> impl Iterator<Item = &'a MatcherList> {
        self.0
            .iter()
            .filter(move |(k, _)| k.is_match(key))
            .map(|(_, v)| v)
    }
}

impl<'de> Deserialize<'de> for MatcherMap {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct MatcherMapVisitor;

        impl<'de> Visitor<'de> for MatcherMapVisitor {
            type Value = MatcherMap;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a map of string/regex keys to string/regex matchers")
            }

            fn visit_map<M>(self, mut access: M) -> Result<Self::Value, M::Error>
            where
                M: MapAccess<'de>,
            {
                let mut entries = Vec::with_capacity(access.size_hint().unwrap_or(0));
                while let Some((key, list)) = access.next_entry::<String, MatcherList>()? {
                    entries.push((OptionMatcher::parse(&key), list));
                }
                Ok(MatcherMap(entries))
            }
        }

        deserializer.deserialize_map(MatcherMapVisitor)
    }
}

/// Deserializable wrapper around [`PatternMatcher`] used by `*-pattern` rules.
#[derive(Debug, Clone, Default)]
pub struct PatternOption(pub PatternMatcher);

impl PatternOption {
    /// Creates a `PatternOption` from an optional pattern string.
    #[inline]
    #[must_use]
    pub fn new<S: AsRef<str>>(pattern: Option<S>) -> Self {
        Self(PatternMatcher::new(pattern))
    }

    /// Returns `true` if `input` matches the configured pattern.
    #[inline]
    #[must_use]
    pub fn is_match(&self, input: &str) -> bool {
        self.0.is_match(input)
    }

    /// Returns the raw pattern string for diagnostic formatting.
    #[inline]
    #[must_use]
    pub fn raw_pattern(&self) -> &str {
        &self.0.raw_pattern
    }
}

impl Deref for PatternOption {
    type Target = PatternMatcher;

    #[inline]
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl<'de> Deserialize<'de> for PatternOption {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let raw = String::deserialize(deserializer)?;
        Ok(Self(PatternMatcher::new(Some(raw))))
    }
}

// =============================================================================
// Custom Rule Messages & Secondary Metadata Overrides
// =============================================================================

/// Custom diagnostic message configured via a rule's secondary `message` option.
///
/// Stylelint supports either a single string (`"message": "Custom text"`) or a map of
/// message keys (`"message": { "expected": "Expected %s to be %s", "rejected": "..." }`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RuleCustomMessage {
    /// Single message template applied to all diagnostics emitted by the rule.
    Single(Arc<str>),
    /// Keyed message templates (`expected`, `rejected`, etc.).
    Keyed(HashMap<String, Arc<str>>),
}

impl RuleCustomMessage {
    /// Parses a `RuleCustomMessage` from a JSON [`Value`].
    #[must_use]
    pub fn from_json_value(val: &Value) -> Option<Self> {
        match val {
            Value::String(s) => Some(Self::Single(Arc::from(s.as_str()))),
            Value::Object(map) => {
                let mut keyed = HashMap::with_capacity(map.len());
                for (k, v) in map {
                    if let Some(s) = v.as_str() {
                        keyed.insert(k.clone(), Arc::from(s));
                    }
                }
                if keyed.is_empty() {
                    None
                } else {
                    Some(Self::Keyed(keyed))
                }
            }
            _ => None,
        }
    }

    /// Resolves the template for `key` (or falls back to the single message).
    #[must_use]
    pub fn template(&self, key: Option<&str>) -> Option<&Arc<str>> {
        match self {
            Self::Single(msg) => Some(msg),
            Self::Keyed(map) => key.and_then(|k| map.get(k)),
        }
    }

    /// Formats a custom message template by substituting `%s` placeholders with `args`.
    #[must_use]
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
        for (idx, segment) in segments.enumerate() {
            if let Some(arg) = args.get(idx) {
                out.push_str(arg);
            } else {
                out.push_str("%s");
            }
            out.push_str(segment);
        }
        Some(out)
    }
}

/// Universal Stylelint secondary metadata options shared by all rules:
/// `severity`, `message`, `url`, `reportDisables`, and `disableFix`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RuleMetaOverrides {
    /// Per-rule severity override (`"error"` or `"warning"`).
    pub severity: Option<Severity>,
    /// Custom diagnostic message or keyed message map.
    pub message: Option<RuleCustomMessage>,
    /// Custom documentation URL attached to warnings.
    pub url: Option<Arc<str>>,
    /// Whether `stylelint-disable` comments for this rule should themselves be reported.
    pub report_disables: bool,
    /// Whether autofixing is disabled for this specific rule.
    pub disable_fix: bool,
}

impl RuleMetaOverrides {
    /// Extracts universal secondary metadata from a secondary options object.
    #[must_use]
    pub fn from_secondary(secondary: Option<&Map<String, Value>>) -> Self {
        let Some(sec) = secondary else {
            return Self::default();
        };

        let severity = sec.get("severity").and_then(|v| match v.as_str() {
            Some("warning") => Some(Severity::Warning),
            Some("error") => Some(Severity::Error),
            _ => None,
        });

        let message = sec
            .get("message")
            .and_then(RuleCustomMessage::from_json_value);

        let url = sec.get("url").and_then(Value::as_str).map(Arc::<str>::from);

        let report_disables = sec
            .get("reportDisables")
            .and_then(Value::as_bool)
            .unwrap_or(false);

        let disable_fix = sec
            .get("disableFix")
            .and_then(Value::as_bool)
            .unwrap_or(false);

        Self {
            severity,
            message,
            url,
            report_disables,
            disable_fix,
        }
    }
}

// =============================================================================
// `DisableReportSetting` (Stylelint `DisableSettings`)
// =============================================================================

/// Stylelint's `DisableSettings`:
/// `boolean | [boolean, { except?: OneOrMany<StringOrRegex>; severity?: Severity }]`.
///
/// Controls `reportNeedlessDisables`, `reportInvalidScopeDisables`,
/// `reportDescriptionlessDisables`, and `reportUnscopedDisables`.
#[derive(Debug, Clone)]
pub struct DisableReportSetting {
    /// Whether reporting is enabled.
    pub enabled: bool,
    /// Rules exempted from this disable check (or included when `enabled == false`).
    pub except: MatcherList,
    /// Diagnostic severity emitted when a violation is reported.
    pub severity: Severity,
}

impl Default for DisableReportSetting {
    fn default() -> Self {
        Self {
            enabled: false,
            except: MatcherList::new(),
            severity: Severity::Error,
        }
    }
}

impl DisableReportSetting {
    /// Parses a `DisableReportSetting` from a JSON [`Value`], using `default_severity`
    /// when no explicit `severity` is provided in the secondary object.
    #[must_use]
    pub fn from_json_value(val: &Value, default_severity: Severity) -> Option<Self> {
        match val {
            Value::Bool(enabled) => Some(Self {
                enabled: *enabled,
                except: MatcherList::new(),
                severity: default_severity,
            }),
            Value::Array(arr) if !arr.is_empty() => {
                let enabled = arr.first()?.as_bool()?;
                let mut except = MatcherList::new();
                let mut severity = default_severity;

                if let Some(sec) = arr.get(1).and_then(Value::as_object) {
                    if let Some(ex_val) = sec.get("except") {
                        except = MatcherList::from_json_value(ex_val);
                    }
                    if let Some(sev_str) = sec.get("severity").and_then(Value::as_str) {
                        severity = match sev_str {
                            "warning" => Severity::Warning,
                            _ => Severity::Error,
                        };
                    }
                }

                Some(Self {
                    enabled,
                    except,
                    severity,
                })
            }
            _ => None,
        }
    }

    /// Returns `true` if disable reporting should run for `rule_name`.
    ///
    /// In Stylelint:
    /// - `[true, { except: [...] }]` reports all rules *except* those matching `except`.
    /// - `[false, { except: [...] }]` reports *only* rules matching `except`.
    #[must_use]
    pub fn should_report_rule(&self, rule_name: &str) -> bool {
        let in_except = self.except.matches(rule_name);
        if self.enabled { !in_except } else { in_except }
    }
}

// =============================================================================
// Stylelint v16+ `LanguageOptions`
// =============================================================================

/// Custom at-rule syntax definition under `languageOptions.syntax.atRules[name]`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AtRuleSyntaxDescriptor {
    /// Custom prelude syntax definition string.
    pub prelude: Option<String>,
    /// Allowed descriptor names and their syntax grammar strings.
    pub descriptors: HashMap<String, String>,
}

/// Custom CSS syntax extensions under `languageOptions.syntax`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SyntaxOptions {
    /// Custom at-rules and their allowed descriptors (keys normalized to ASCII lowercase).
    pub at_rules: HashMap<String, AtRuleSyntaxDescriptor>,
    /// Additional CSS-wide keywords (normalized to ASCII lowercase).
    pub css_wide_keywords: HashSet<String>,
    /// Custom property syntax definitions (keys normalized to ASCII lowercase).
    pub properties: HashMap<String, String>,
    /// Custom CSS data type definitions.
    pub types: HashMap<String, String>,
    /// Custom unit categories (`category -> [units]`, units normalized to ASCII lowercase).
    pub units: HashMap<String, Vec<String>>,
    /// Flattened set of all custom units across all categories for `O(1)` lookup.
    pub all_custom_units: HashSet<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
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

        for (at_name, desc) in raw.at_rules {
            let normalized_descriptors = desc
                .descriptors
                .into_iter()
                .map(|(k, v)| (k.to_ascii_lowercase(), v))
                .collect();
            out.at_rules.insert(
                at_name.trim_start_matches('@').to_ascii_lowercase(),
                AtRuleSyntaxDescriptor {
                    prelude: desc.prelude,
                    descriptors: normalized_descriptors,
                },
            );
        }

        for kw in raw.css_wide_keywords {
            out.css_wide_keywords.insert(kw.to_ascii_lowercase());
        }

        for (prop, grammar) in raw.properties {
            out.properties.insert(prop.to_ascii_lowercase(), grammar);
        }

        for (ty, grammar) in raw.types {
            out.types.insert(ty, grammar);
        }

        for (category, unit_list) in raw.units {
            let mut normalized = Vec::with_capacity(unit_list.len());
            for u in unit_list.into_vec() {
                let lower = u.to_ascii_lowercase();
                out.all_custom_units.insert(lower.clone());
                normalized.push(lower);
            }
            out.units.insert(category.to_ascii_lowercase(), normalized);
        }

        Ok(out)
    }
}

impl SyntaxOptions {
    /// Merges another `SyntaxOptions` into `self` (used when applying file overrides).
    pub fn merge(&mut self, other: &Self) {
        for (at_name, desc) in &other.at_rules {
            let entry = self.at_rules.entry(at_name.clone()).or_default();
            if desc.prelude.is_some() {
                entry.prelude.clone_from(&desc.prelude);
            }
            for (d_name, d_val) in &desc.descriptors {
                entry.descriptors.insert(d_name.clone(), d_val.clone());
            }
        }
        self.css_wide_keywords
            .extend(other.css_wide_keywords.iter().cloned());
        for (prop, grammar) in &other.properties {
            self.properties.insert(prop.clone(), grammar.clone());
        }
        for (ty, grammar) in &other.types {
            self.types.insert(ty.clone(), grammar.clone());
        }
        for (cat, units) in &other.units {
            let entry = self.units.entry(cat.clone()).or_default();
            for u in units {
                if !entry.contains(u) {
                    entry.push(u.clone());
                }
                self.all_custom_units.insert(u.clone());
            }
        }
    }
}

/// Directionality configuration under `languageOptions.directionality`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DirectionalityOptions {
    /// Block flow direction (e.g. `"top-to-bottom"`).
    pub block: Option<String>,
    /// Inline flow direction (e.g. `"left-to-right"` or `"right-to-left"`).
    pub inline: Option<String>,
}

impl DirectionalityOptions {
    /// Merges another `DirectionalityOptions` into `self`.
    pub fn merge(&mut self, other: &Self) {
        if other.block.is_some() {
            self.block.clone_from(&other.block);
        }
        if other.inline.is_some() {
            self.inline.clone_from(&other.inline);
        }
    }
}

/// Stylelint v16+ `languageOptions` configuration (`syntax` + `directionality`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LanguageOptions {
    /// Custom CSS syntax definitions (`atRules`, `cssWideKeywords`, `properties`, `types`, `units`).
    pub syntax: SyntaxOptions,
    /// Document block and inline directionality settings.
    pub directionality: DirectionalityOptions,
}

impl LanguageOptions {
    /// Returns `true` if `name` (without leading `@`) is declared in `languageOptions.syntax.atRules`.
    #[inline]
    #[must_use]
    pub fn is_custom_at_rule(&self, name: &str) -> bool {
        if self.syntax.at_rules.is_empty() {
            return false;
        }
        let clean = name.trim_start_matches('@').to_ascii_lowercase();
        self.syntax.at_rules.contains_key(&clean)
    }

    /// Returns `true` if `descriptor` is declared under `languageOptions.syntax.atRules[at_rule].descriptors`.
    #[inline]
    #[must_use]
    pub fn is_custom_at_rule_descriptor(&self, at_rule: &str, descriptor: &str) -> bool {
        if self.syntax.at_rules.is_empty() {
            return false;
        }
        let clean_at = at_rule.trim_start_matches('@').to_ascii_lowercase();
        let Some(at_desc) = self.syntax.at_rules.get(&clean_at) else {
            return false;
        };
        let clean_desc = descriptor.to_ascii_lowercase();
        at_desc.descriptors.contains_key(&clean_desc)
    }

    /// Returns `true` if `keyword` is declared in `languageOptions.syntax.cssWideKeywords`.
    #[inline]
    #[must_use]
    pub fn is_custom_css_wide_keyword(&self, keyword: &str) -> bool {
        if self.syntax.css_wide_keywords.is_empty() {
            return false;
        }
        self.syntax
            .css_wide_keywords
            .contains(&keyword.to_ascii_lowercase())
    }

    /// Returns `true` if `property` is declared in `languageOptions.syntax.properties`.
    #[inline]
    #[must_use]
    pub fn is_custom_property_name(&self, property: &str) -> bool {
        if self.syntax.properties.is_empty() {
            return false;
        }
        self.syntax
            .properties
            .contains_key(&property.to_ascii_lowercase())
    }

    /// Returns `true` if `unit` is declared in `languageOptions.syntax.units`.
    #[inline]
    #[must_use]
    pub fn is_custom_unit(&self, unit: &str) -> bool {
        if self.syntax.all_custom_units.is_empty() {
            return false;
        }
        self.syntax
            .all_custom_units
            .contains(&unit.to_ascii_lowercase())
    }

    /// Merges another `LanguageOptions` onto `self`.
    pub fn merge(&mut self, other: &Self) {
        self.syntax.merge(&other.syntax);
        self.directionality.merge(&other.directionality);
    }
}

/// Parses Stylelint's `referenceFiles` option (`string | { files: string } | Array<string | { files: string }>`).
#[must_use]
pub fn parse_reference_files(val: &Value) -> Vec<PathBuf> {
    let mut out = Vec::new();
    collect_reference_files(val, &mut out);
    out
}

fn collect_reference_files(val: &Value, out: &mut Vec<PathBuf>) {
    match val {
        Value::String(s) if !s.is_empty() => out.push(PathBuf::from(s)),
        Value::Object(map) => {
            if let Some(files_val) = map.get("files") {
                collect_reference_files(files_val, out);
            }
        }
        Value::Array(arr) => {
            for item in arr {
                collect_reference_files(item, out);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn one_or_many_deserializes_scalar_and_array() {
        let single: OneOrMany<String> = serde_json::from_value(json!("px")).unwrap();
        assert_eq!(single.as_slice(), &["px"]);

        let many: OneOrMany<String> = serde_json::from_value(json!(["px", "em", "rem"])).unwrap();
        assert_eq!(many.as_slice(), &["px", "em", "rem"]);
    }

    #[test]
    fn matcher_list_and_map_deserialize_and_match() {
        let list: MatcherList = serde_json::from_value(json!(["foo", "/^bar-[0-9]+$/i"])).unwrap();
        assert!(list.matches("foo"));
        assert!(!list.matches("FOO"));
        assert!(list.matches_ignore_ascii_case("FOO"));
        assert!(list.matches("BAR-42"));
        assert!(!list.matches("bar-abc"));

        let map: MatcherMap = serde_json::from_value(json!({
            "color": ["/^--brand-/", "inherit"],
            "/^margin/": "0"
        }))
        .unwrap();
        assert!(map.matches("color", "--brand-primary"));
        assert!(map.matches("color", "inherit"));
        assert!(!map.matches("color", "red"));
        assert!(map.matches("margin-top", "0"));
        assert!(!map.matches("margin-top", "10px"));
    }

    #[test]
    fn custom_messages_and_meta_overrides() {
        let sec = json!({
            "severity": "warning",
            "message": {
                "expected": "Expected %s to equal %s",
                "rejected": "Unexpected %s"
            },
            "url": "https://example.com/rule",
            "reportDisables": true,
            "disableFix": true
        });
        let meta = RuleMetaOverrides::from_secondary(sec.as_object());
        assert_eq!(meta.severity, Some(Severity::Warning));
        assert_eq!(meta.url.as_deref(), Some("https://example.com/rule"));
        assert!(meta.report_disables);
        assert!(meta.disable_fix);

        let msg = meta.message.unwrap();
        assert_eq!(
            msg.format(Some("expected"), &["#ffffff", "#fff"])
                .as_deref(),
            Some("Expected #ffffff to equal #fff")
        );
        assert_eq!(
            msg.format(Some("rejected"), &["important"]).as_deref(),
            Some("Unexpected important")
        );
    }

    #[test]
    fn disable_report_setting_handles_bool_and_tuple() {
        let s1 = DisableReportSetting::from_json_value(&json!(true), Severity::Error).unwrap();
        assert!(s1.enabled);
        assert!(s1.should_report_rule("color-no-invalid-hex"));

        let s2 = DisableReportSetting::from_json_value(
            &json!([true, {"except": ["color-hex-length", "/^at-rule-/"], "severity": "warning"}]),
            Severity::Error,
        )
        .unwrap();
        assert_eq!(s2.severity, Severity::Warning);
        assert!(!s2.should_report_rule("color-hex-length"));
        assert!(!s2.should_report_rule("at-rule-no-unknown"));
        assert!(s2.should_report_rule("block-no-empty"));

        let s3 = DisableReportSetting::from_json_value(
            &json!([false, {"except": "block-no-empty"}]),
            Severity::Error,
        )
        .unwrap();
        assert!(s3.should_report_rule("block-no-empty"));
        assert!(!s3.should_report_rule("color-no-invalid-hex"));
    }

    #[test]
    fn language_options_deserializes_and_merges() {
        let lang: LanguageOptions = serde_json::from_value(json!({
            "syntax": {
                "atRules": {
                    "custom-at": {
                        "prelude": "<custom-ident>",
                        "descriptors": {
                            "custom-desc": "<length>"
                        }
                    }
                },
                "cssWideKeywords": ["custom-global"],
                "properties": {
                    "custom-prop": "<color>"
                },
                "units": {
                    "length": [" rpx ", "upx"]
                }
            },
            "directionality": {
                "block": "top-to-bottom",
                "inline": "left-to-right"
            }
        }))
        .unwrap();

        assert!(lang.is_custom_at_rule("custom-at"));
        assert!(lang.is_custom_at_rule("@CUSTOM-AT"));
        assert!(lang.is_custom_at_rule_descriptor("custom-at", "Custom-Desc"));
        assert!(!lang.is_custom_at_rule_descriptor("custom-at", "other"));
        assert!(lang.is_custom_css_wide_keyword("CUSTOM-GLOBAL"));
        assert!(lang.is_custom_property_name("Custom-Prop"));
        assert!(lang.is_custom_unit("UPX"));
        assert_eq!(lang.directionality.inline.as_deref(), Some("left-to-right"));
    }

    #[test]
    fn reference_files_supports_string_object_and_array() {
        let files = parse_reference_files(&json!([
            "tokens.css",
            {"files": "theme/vars.css"},
            {"files": ["a.css", "b.css"]}
        ]));
        assert_eq!(
            files,
            vec![
                PathBuf::from("tokens.css"),
                PathBuf::from("theme/vars.css"),
                PathBuf::from("a.css"),
                PathBuf::from("b.css"),
            ]
        );
    }
}
