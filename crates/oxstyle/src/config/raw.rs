//! A JSON object → [`Config`] plus a list of `Issue`s. A pure function: no `fs`, no `env`,
//! no printing.
//!
//! Principles:
//! * nothing is dropped silently — every shape error gets an `Issue` with a path;
//! * parsing does not stop at the first error;
//! * Stylelint-only keys: harmless ones are ignored, ones that change results get a warning;
//! * presets go through the same `parse_rule_setting` as user rules.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

use serde_json::{Map, Value};

use super::{
    extend::{RawNode, RawOverride},
    model::{Config, ConfigFragment, ConfigNode, ConfigOverride},
    overrides::{MAX_OVERRIDES, compile},
};
use crate::{
    diagnostic::{Issue, Severity},
    lint::{DisableReportSetting, LanguageOptions, LintOptions, LintPatch},
    rules::{RuleSetting, RuleSettings, parse_rule_setting, parse_severity, validate_setting},
    utils::rule_options::{Matcher, Matchers},
};

type Table = Map<String, Value>;

/// Do not affect the config object - accepted silently like Stylelint, which does not
/// validate unknown root keys. `cacheLocation`, `cacheStrategy`, `color` and
/// `quietDeprecationWarnings` are linter options only, not config properties.
const STYLELINT_INERT_KEYS: &[&str] = &[
    "$schema",
    "cacheLocation",
    "cacheStrategy",
    "color",
    "quietDeprecationWarnings",
];

/// Affect results in Stylelint but are not implemented in oxstyle — a warning.
const STYLELINT_UNSUPPORTED_KEYS: &[&str] = &[
    "codeFilename",
    "configBasedir",
    "customSyntax",
    "disableDefaultIgnores",
    "globbyOptions",
    "ignorePath",
    "pluginFunctions",
    "processors",
];

pub(super) fn build_node(raw: RawNode, base_dir: PathBuf) -> (Config, Vec<Issue>) {
    let fingerprint = serde_json::to_string(&raw.to_value()).unwrap_or_default();
    let print = base_print(&raw);
    let validate = effective_validate(&raw);
    let mut scope = Scope::default();
    let mut node = parse_node(raw, &base_dir, validate, &mut scope);
    let mut budget = MAX_OVERRIDES;
    let mut dropped = false;
    trim_overrides(&mut node, &mut budget, &mut dropped);
    if dropped {
        scope.error(
            "overrides",
            format!("at most {MAX_OVERRIDES} overrides are supported"),
        );
    }
    let mut slots = 0;
    assign_slots(&mut node, &mut slots);
    let base = base_values(&node);

    let mut rules = RuleSettings::new();
    let mut null_rules = BTreeSet::new();
    for (name, setting) in base.fragment.rules {
        match setting {
            Some(setting) => {
                rules.insert(name, setting);
            }
            None => {
                rules.remove(&name);
                null_rules.insert(name);
            }
        }
    }
    let mut lint = LintOptions::default();
    base.fragment.lint.apply(&mut lint);

    let overrides = node.overrides.clone();
    let config = Config {
        rules,
        null_rules,
        ignore_files: base.ignore_files.unwrap_or_default(),
        overrides,
        base_dir,
        language_options: base.fragment.language_options.unwrap_or_default(),
        lint,
        reference_files: base.fragment.reference_files.unwrap_or_default(),
        default_severity: base.fragment.default_severity,
        formatter: base.formatter,
        max_warnings: base.max_warnings,
        allow_empty_input: base.allow_empty_input,
        cache: base.cache,
        validate: base.validate,
        fingerprint,
        print,
        node,
    };
    (config, scope.issues)
}

fn effective_validate(node: &RawNode) -> bool {
    fn value(node: &RawNode) -> Option<bool> {
        let mut inherited = None;
        for child in &node.extends {
            if let Some(child_value) = value(child) {
                inherited = Some(child_value);
            }
        }
        if let Some(raw) = node.own.get("validate") {
            return Some(raw.as_bool().unwrap_or(true));
        }
        inherited
    }
    value(node).unwrap_or(true)
}

fn parse_node(raw: RawNode, base_dir: &Path, validate: bool, scope: &mut Scope) -> ConfigNode {
    let RawNode {
        own,
        extends,
        overrides,
        overrides_shape_error,
    } = raw;
    let mut node = scope.node_fields(own, base_dir, validate);
    if overrides_shape_error.is_some() {
        scope.error("overrides", "must be an array");
    }
    node.extends = extends
        .into_iter()
        .map(|child| parse_node(child, base_dir, validate, scope))
        .collect();
    let mut items = overrides;
    if items.len() > MAX_OVERRIDES {
        scope.error(
            "overrides",
            format!("at most {MAX_OVERRIDES} overrides are supported"),
        );
        items.truncate(MAX_OVERRIDES);
    }
    for (index, item) in items.into_iter().enumerate() {
        let prefix = format!("overrides[{index}]");
        let entry = match item {
            RawOverride::Invalid(value) => scope.nested(prefix, |scope| {
                scope.override_entry(value, base_dir, validate, Vec::new())
            }),
            RawOverride::Entry { own, extends } => {
                let extends = extends
                    .into_iter()
                    .map(|child| parse_node(child, base_dir, validate, scope))
                    .collect();
                let value = Value::Object(own);
                scope.nested(prefix, |scope| {
                    scope.override_entry(value, base_dir, validate, extends)
                })
            }
        };
        if let Some(entry) = entry {
            node.overrides.push(entry);
        }
    }
    node
}

fn trim_overrides(node: &mut ConfigNode, budget: &mut usize, dropped: &mut bool) {
    let entries = std::mem::take(&mut node.overrides);
    for mut entry in entries {
        if *budget == 0 {
            *dropped = true;
            continue;
        }
        *budget -= 1;
        for child in &mut entry.extends {
            trim_overrides(child, budget, dropped);
        }
        node.overrides.push(entry);
    }
    for child in &mut node.extends {
        trim_overrides(child, budget, dropped);
    }
}

fn assign_slots(node: &mut ConfigNode, next: &mut usize) {
    for entry in &mut node.overrides {
        entry.slot = *next;
        *next += 1;
        for child in &mut entry.extends {
            assign_slots(child, next);
        }
    }
    for child in &mut node.extends {
        assign_slots(child, next);
    }
}

#[derive(Default)]
struct BaseValues {
    fragment: ConfigFragment,
    ignore_files: Option<Vec<String>>,
    formatter: Option<String>,
    max_warnings: Option<usize>,
    allow_empty_input: Option<bool>,
    cache: Option<bool>,
    validate: Option<bool>,
}

impl BaseValues {
    fn overlay_node(&mut self, node: &ConfigNode) {
        self.fragment.overlay(&node.own);
        if node.ignore_files.is_some() {
            self.ignore_files.clone_from(&node.ignore_files);
        }
        if node.formatter.is_some() {
            self.formatter.clone_from(&node.formatter);
        }
        if node.max_warnings.is_some() {
            self.max_warnings = node.max_warnings;
        }
        if node.allow_empty_input.is_some() {
            self.allow_empty_input = node.allow_empty_input;
        }
        if node.cache.is_some() {
            self.cache = node.cache;
        }
        if node.validate.is_some() {
            self.validate = node.validate;
        }
    }

    fn overlay_values(&mut self, higher: &BaseValues) {
        self.fragment.overlay(&higher.fragment);
        if higher.ignore_files.is_some() {
            self.ignore_files.clone_from(&higher.ignore_files);
        }
        if higher.formatter.is_some() {
            self.formatter.clone_from(&higher.formatter);
        }
        if higher.max_warnings.is_some() {
            self.max_warnings = higher.max_warnings;
        }
        if higher.allow_empty_input.is_some() {
            self.allow_empty_input = higher.allow_empty_input;
        }
        if higher.cache.is_some() {
            self.cache = higher.cache;
        }
        if higher.validate.is_some() {
            self.validate = higher.validate;
        }
    }
}

fn base_values(node: &ConfigNode) -> BaseValues {
    let mut merged = BaseValues::default();
    for child in &node.extends {
        merged.overlay_values(&base_values(child));
    }
    merged.overlay_node(node);
    merged
}

fn base_print(node: &RawNode) -> Table {
    let mut merged = Table::new();
    for child in &node.extends {
        merge_print(&mut merged, &base_print(child));
    }
    merge_print(&mut merged, &node.own);
    merged
}

fn merge_print(lower: &mut Table, higher: &Table) {
    for (key, value) in higher {
        match key.as_str() {
            "rules" => match (lower.get_mut(key), value) {
                (Some(Value::Object(rules)), Value::Object(higher_rules)) => {
                    for (name, setting) in higher_rules {
                        rules.insert(name.clone(), setting.clone());
                    }
                }
                _ => {
                    lower.insert(key.clone(), value.clone());
                }
            },
            "plugins" | "processors" => {
                let mut combined = match lower.remove(key) {
                    Some(Value::Array(items)) => items,
                    Some(other) => vec![other],
                    None => Vec::new(),
                };
                let higher_items: Vec<Value> = match value {
                    Value::Array(items) => items.clone(),
                    other => vec![other.clone()],
                };
                for item in higher_items {
                    if !combined.contains(&item) {
                        combined.push(item);
                    }
                }
                lower.insert(key.clone(), Value::Array(combined));
            }
            _ => {
                lower.insert(key.clone(), value.clone());
            }
        }
    }
}

fn severity_of(value: &Value) -> Option<Severity> {
    value.as_str().and_then(parse_severity)
}

/// The keys left in `table`, sorted so that reports are deterministic regardless of the
/// map's iteration order.
fn sorted_keys(table: Table) -> Vec<String> {
    let mut keys: Vec<String> = table.into_iter().map(|(key, _)| key).collect();
    keys.sort_unstable();
    keys
}

/// Collects issues and tracks the current path prefix (`overrides[1]`).
#[derive(Default)]
struct Scope {
    prefix: String,
    issues: Vec<Issue>,
}

impl Scope {
    fn path(&self, key: &str) -> String {
        match (self.prefix.is_empty(), key.is_empty()) {
            (true, _) => key.to_owned(),
            (false, true) => self.prefix.clone(),
            (false, false) => format!("{}.{key}", self.prefix),
        }
    }

    fn error(&mut self, key: &str, message: impl Into<String>) {
        let path = self.path(key);
        self.issues.push(Issue::error(path, message));
    }

    fn warning(&mut self, key: &str, message: impl Into<String>) {
        let path = self.path(key);
        self.issues.push(Issue::warning(path, message));
    }

    /// Issues from the `rules` layer arrive with paths like `rules.<name>...`; add the prefix.
    fn append(&mut self, issues: Vec<Issue>) {
        if self.prefix.is_empty() {
            self.issues.extend(issues);
        } else {
            let prefix = &self.prefix;
            self.issues
                .extend(issues.into_iter().map(|issue| issue.within(prefix)));
        }
    }

    fn nested<T>(&mut self, prefix: String, f: impl FnOnce(&mut Self) -> T) -> T {
        let saved = std::mem::replace(&mut self.prefix, prefix);
        let result = f(self);
        self.prefix = saved;
        result
    }

    // ---- primitives -------------------------------------------------------------------

    fn bool(&mut self, table: &mut Table, key: &str) -> Option<bool> {
        match table.remove(key)? {
            Value::Bool(value) => Some(value),
            _ => {
                self.error(key, "must be a boolean");
                None
            }
        }
    }

    fn string(&mut self, table: &mut Table, key: &str) -> Option<String> {
        match table.remove(key)? {
            Value::String(value) => Some(value),
            _ => {
                self.error(key, "must be a string");
                None
            }
        }
    }

    fn non_negative_integer(&mut self, table: &mut Table, key: &str) -> Option<usize> {
        match table.remove(key)? {
            Value::Number(value) => match value.as_u64().and_then(|n| usize::try_from(n).ok()) {
                Some(number) => Some(number),
                None => {
                    self.error(key, "must be a non-negative integer");
                    None
                }
            },
            _ => {
                self.error(key, "must be a non-negative integer");
                None
            }
        }
    }

    fn severity(&mut self, table: &mut Table, key: &str) -> Option<Severity> {
        let value = table.remove(key)?;
        let parsed = severity_of(&value);
        if parsed.is_none() {
            self.error(key, format!("Invalid {key} value {value}"));
        }
        parsed
    }

    fn string_list(&mut self, table: &mut Table, key: &str) -> Option<Vec<String>> {
        let value = table.remove(key)?;
        self.strings(value, key)
    }

    fn strings(&mut self, value: Value, key: &str) -> Option<Vec<String>> {
        match value {
            Value::String(value) => Some(vec![value]),
            Value::Array(items) => {
                let mut out = Vec::with_capacity(items.len());
                for (index, item) in items.into_iter().enumerate() {
                    match item {
                        Value::String(value) => out.push(value),
                        _ => self.error(&format!("{key}[{index}]"), "must be a string"),
                    }
                }
                Some(out)
            }
            _ => {
                self.error(key, "must be a string or array of strings");
                None
            }
        }
    }

    // ---- compound keys ----------------------------------------------------------------

    fn rules(&mut self, value: Value, validate: bool) -> BTreeMap<String, Option<RuleSetting>> {
        let Value::Object(map) = value else {
            self.error("rules", "must be an object");
            return BTreeMap::new();
        };
        let mut parsed = BTreeMap::new();
        let mut found = Vec::new();
        for (name, value) in map {
            let setting = parse_rule_setting(&name, value, &mut found);
            if validate {
                validate_setting(&name, setting.as_ref(), &mut found);
            }
            parsed.insert(name, setting);
        }
        self.append(found);
        parsed
    }

    fn language_options(&mut self, table: &mut Table) -> Option<LanguageOptions> {
        let value = table.remove("languageOptions")?;
        match serde_json::from_value(value) {
            Ok(options) => Some(options),
            Err(error) => {
                self.error("languageOptions", error.to_string());
                None
            }
        }
    }

    /// A string, an array of strings, or an object `{ "files": … }`. Relative paths resolve
    /// against `base_dir`.
    fn reference_files(&mut self, table: &mut Table, base_dir: &Path) -> Option<Vec<PathBuf>> {
        let value = table.remove("referenceFiles")?;
        let paths = match value {
            Value::Object(mut object) => {
                let files = object
                    .remove("files")
                    .and_then(|value| self.strings(value, "referenceFiles.files"));
                for key in sorted_keys(object) {
                    self.error(&format!("referenceFiles.{key}"), "Unknown option");
                }
                files
            }
            other => self.strings(other, "referenceFiles"),
        };
        paths.map(|paths| paths.into_iter().map(|path| base_dir.join(path)).collect())
    }

    fn lint_patch(&mut self, table: &mut Table) -> LintPatch {
        LintPatch {
            ignore_disables: self.bool(table, "ignoreDisables"),
            quiet: self.bool(table, "quiet"),
            fix: self.bool(table, "fix"),
            compute_edit_info: self.bool(table, "computeEditInfo"),
            configuration_comment: self.string(table, "configurationComment"),
            report_needless_disables: self.disable_report(table, "reportNeedlessDisables"),
            report_invalid_scope_disables: self.disable_report(table, "reportInvalidScopeDisables"),
            report_descriptionless_disables: self
                .disable_report(table, "reportDescriptionlessDisables"),
            report_unscoped_disables: self.disable_report(table, "reportUnscopedDisables"),
        }
    }

    /// `true`/`false`, `{ except, severity }` or `[true, { except, severity }]`.
    fn disable_report(&mut self, table: &mut Table, key: &str) -> Option<DisableReportSetting> {
        let value = table.remove(key)?;
        let Some((enabled, options)) = split_report(value) else {
            self.error(
                key,
                "must be a boolean, an options object, or [boolean, options]",
            );
            return None;
        };
        let mut except: Vec<Matcher> = Vec::new();
        let mut severity = None;
        if let Some(mut options) = options {
            if let Some(value) = options.remove("except") {
                // `validateDisableSettings` takes `options.except || []`: "" is falsy.
                match serde_json::from_value::<Matchers>(value) {
                    Ok(matchers) if matchers.is_falsy() => {}
                    Ok(matchers) => except = matchers.iter().cloned().collect(),
                    Err(error) => self.error(&format!("{key}.except"), error.to_string()),
                }
            }
            if let Some(value) = options.remove("severity") {
                match severity_of(&value) {
                    Some(parsed) => severity = Some(parsed),
                    None => {
                        self.error(
                            &format!("{key}.severity"),
                            format!("Invalid severity {value}"),
                        );
                    }
                }
            }
            for name in sorted_keys(options) {
                self.error(&format!("{key}.{name}"), "Unknown option");
            }
        }
        Some(DisableReportSetting {
            enabled,
            except,
            severity,
        })
    }

    fn node_fields(&mut self, mut table: Table, base_dir: &Path, validate: bool) -> ConfigNode {
        let default_severity = self.severity(&mut table, "defaultSeverity");
        let validate_value = self.bool(&mut table, "validate");
        let rules = match table.remove("rules") {
            Some(value) => self.rules(value, validate),
            None => BTreeMap::new(),
        };
        let ignore_files = self.string_list(&mut table, "ignoreFiles");
        let language_options = self.language_options(&mut table);
        let reference_files = self.reference_files(&mut table, base_dir);
        let lint = self.lint_patch(&mut table);
        let formatter = self.string(&mut table, "formatter");
        let max_warnings = self.non_negative_integer(&mut table, "maxWarnings");
        let allow_empty_input = self.bool(&mut table, "allowEmptyInput");
        let cache = self.bool(&mut table, "cache");
        let plugins = table.remove("plugins");
        self.plugins(plugins);
        self.unknown_root_keys(table);
        ConfigNode {
            own: ConfigFragment {
                rules,
                language_options,
                reference_files,
                lint,
                default_severity,
            },
            ignore_files,
            formatter,
            max_warnings,
            allow_empty_input,
            cache,
            validate: validate_value,
            extends: Vec::new(),
            overrides: Vec::new(),
        }
    }

    fn override_entry(
        &mut self,
        item: Value,
        base_dir: &Path,
        validate: bool,
        extends: Vec<ConfigNode>,
    ) -> Option<ConfigOverride> {
        let Value::Object(mut table) = item else {
            self.error("", "must be an object");
            return None;
        };

        let patterns = match table.remove("files") {
            None => {
                self.error("files", "is required");
                None
            }
            Some(value) => match self.strings(value, "files") {
                Some(patterns) if patterns.is_empty() => {
                    self.error("files", "must not be empty");
                    None
                }
                // A list of only negations matches nothing (see `overrides.rs`).
                Some(patterns) if patterns.iter().all(|glob| glob.starts_with('!')) => {
                    self.error("files", "must include at least one non-negated glob");
                    None
                }
                other => other,
            },
        };
        let matcher = patterns.and_then(|patterns| match compile(base_dir, &patterns) {
            Ok(matcher) => Some(matcher),
            Err(error) => {
                self.error("files", format!("Invalid glob: {error}"));
                None
            }
        });
        let print = table.clone();

        // `name` is a Stylelint override label for tooling; it has no lint effect.
        if let Some(name) = table.remove("name")
            && !name.is_string()
        {
            self.error("name", "must be a string");
        }
        let own_severity = self.severity(&mut table, "defaultSeverity");
        let rules = match table.remove("rules") {
            Some(value) => self.rules(value, validate),
            None => BTreeMap::new(),
        };
        let language_options = self.language_options(&mut table);
        let reference_files = self.reference_files(&mut table, base_dir);
        let lint = self.lint_patch(&mut table);
        // Global options accepted on a root config are ignored in overrides, except the
        // per-file `fix`/`quiet` pair handled by `lint_patch`.
        for key in [
            "formatter",
            "maxWarnings",
            "allowEmptyInput",
            "cache",
            "cacheLocation",
            "cacheStrategy",
            "quietDeprecationWarnings",
            "color",
        ] {
            let _ = table.remove(key);
        }

        if table.remove("extends").is_some() {
            self.error("extends", "is not supported inside overrides");
        }
        for key in sorted_keys(table) {
            self.error(&key, "Unknown override property");
        }

        Some(ConfigOverride {
            matcher: matcher?,
            slot: 0,
            rules,
            language_options,
            reference_files,
            lint,
            default_severity: own_severity,
            extends,
            print,
        })
    }

    fn plugins(&mut self, value: Option<Value>) {
        let Some(value) = value else { return };
        let supported = match value {
            Value::Array(items) => items
                .iter()
                .all(|item| item.as_str().is_some_and(is_builtin_plugin)),
            other => other.as_str().is_some_and(is_builtin_plugin),
        };
        if !supported {
            self.warning(
                "plugins",
                "is a Stylelint option that oxstyle does not support; it is ignored",
            );
        }
    }

    fn unknown_root_keys(&mut self, table: Table) {
        for key in sorted_keys(table) {
            if STYLELINT_INERT_KEYS.contains(&key.as_str()) {
                continue;
            }
            if STYLELINT_UNSUPPORTED_KEYS.contains(&key.as_str()) {
                self.warning(
                    &key,
                    "is a Stylelint option that oxstyle does not support; it is ignored",
                );
            } else {
                self.error(&key, "Unknown config property");
            }
        }
    }
}

/// Plugins built into oxstyle: `stylelint-order`, `stylelint-scss` and `stylelint-less`.
fn is_builtin_plugin(name: &str) -> bool {
    let name = name.trim_end_matches(['/', '\\']);
    ["stylelint-order", "stylelint-scss", "stylelint-less"]
        .iter()
        .any(|plugin| {
            name == *plugin
                || name.ends_with(&format!("/{plugin}"))
                || name.ends_with(&format!("\\{plugin}"))
                || name == format!("{plugin}/index.js")
                || name.ends_with(&format!("/{plugin}/index.js"))
                || name.ends_with(&format!("\\{plugin}\\index.js"))
        })
}

fn split_report(value: Value) -> Option<(bool, Option<Table>)> {
    match value {
        Value::Bool(enabled) => Some((enabled, None)),
        Value::Object(options) => Some((true, Some(options))),
        Value::Array(mut items) => {
            let enabled = items.first()?.as_bool()?;
            match items.len() {
                1 => Some((enabled, None)),
                2 => match items.pop()? {
                    Value::Object(options) => Some((enabled, Some(options))),
                    _ => None,
                },
                _ => None,
            }
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use std::panic::{AssertUnwindSafe, catch_unwind};

    use serde_json::json;

    use super::*;
    use crate::config::load::current_dir;

    // ---- helpers ----------------------------------------------------------------------

    fn parse_at(base: &Path, value: Value) -> (Config, Vec<Issue>) {
        crate::config::Config::from_json(value, base)
            .expect("test config must load without a fatal error")
    }

    fn parse(value: Value) -> (Config, Vec<Issue>) {
        parse_at(&current_dir(), value)
    }

    fn object<'a>(entries: impl IntoIterator<Item = (&'a str, Value)>) -> Value {
        Value::Object(
            entries
                .into_iter()
                .map(|(key, value)| (key.to_owned(), value))
                .collect(),
        )
    }

    /// A config with a single root key (the key name is not a `json!` literal).
    fn parse_entry(key: &str, value: Value) -> (Config, Vec<Issue>) {
        parse(object([(key, value)]))
    }

    fn errors(issues: &[Issue]) -> Vec<String> {
        issues
            .iter()
            .filter(|i| i.is_error())
            .map(ToString::to_string)
            .collect()
    }

    fn warnings(issues: &[Issue]) -> Vec<String> {
        issues
            .iter()
            .filter(|i| !i.is_error())
            .map(ToString::to_string)
            .collect()
    }

    fn assert_clean(issues: &[Issue]) {
        let all: Vec<String> = issues.iter().map(ToString::to_string).collect();
        assert!(all.is_empty(), "unexpected issues: {all:?}");
    }

    fn has(list: &[String], needle: &str) -> bool {
        list.iter().any(|message| message.contains(needle))
    }

    // ---- root keys --------------------------------------------------------------------

    #[test]
    fn stylelint_config_shapes() {
        let (config, issues) = parse(json!({
            "extends": ["stylelint-config-standard"],
            "ignoreFiles": "dist/**",
            "rules": {
                "block-no-empty": null,
                "length-zero-no-unit": [true, { "severity": "warning" }],
                "color-hex-length": null
            }
        }));
        assert_clean(&issues);
        assert!(!config.rules.contains_key("block-no-empty"));
        assert!(!config.rules.contains_key("color-hex-length"));
        assert!(config.rules.contains_key("function-name-case"));
        assert_eq!(
            config.rules["length-zero-no-unit"].severity,
            Some(Severity::Warning)
        );
        assert_eq!(config.ignore_files, ["dist/**"]);
    }

    #[test]
    fn null_rule_is_recorded_and_not_enabled() {
        let (config, issues) = parse(json!({
            "ignoreFiles": "dist/**",
            "rules": {
                "block-no-empty": null,
                "length-zero-no-unit": [true, { "severity": "warning" }]
            }
        }));
        assert_clean(&issues);
        assert!(!config.rules.contains_key("block-no-empty"));
        assert!(config.null_rules.contains("block-no-empty"));
        assert_eq!(
            config.rules["length-zero-no-unit"].severity,
            Some(Severity::Warning)
        );
        assert_eq!(config.ignore_files, ["dist/**"]);
    }

    #[test]
    fn ignore_files_accepts_a_list() {
        let (config, issues) = parse(json!({ "ignoreFiles": ["a/**", "b/**"] }));
        assert_clean(&issues);
        assert_eq!(config.ignore_files, ["a/**", "b/**"]);
    }

    #[test]
    fn default_severity_is_kept_apart_from_the_rules() {
        let (config, issues) = parse(json!({
            "defaultSeverity": "warning",
            "rules": {
                "length-zero-no-unit": true,
                "max-nesting-depth": [3, { "severity": "error" }]
            }
        }));
        assert_clean(&issues);
        assert_eq!(config.default_severity, Some(Severity::Warning));
        assert_eq!(config.rules["length-zero-no-unit"].severity, None);
        assert_eq!(
            config.rules["max-nesting-depth"].severity,
            Some(Severity::Error)
        );
    }

    #[test]
    fn extended_rules_carry_no_severity_until_the_config_is_resolved() {
        let (config, issues) =
            parse(json!({ "defaultSeverity": "warning", "extends": "oxstyle:recommended" }));
        assert_clean(&issues);
        assert!(!config.rules.is_empty());
        assert!(config.rules.values().all(|s| s.severity.is_none()));
    }

    #[test]
    fn invalid_default_severity_is_an_error() {
        let (_, issues) = parse(json!({ "defaultSeverity": "fatal" }));
        assert!(has(
            &errors(&issues),
            "defaultSeverity: Invalid defaultSeverity value \"fatal\""
        ));
    }

    #[test]
    fn unknown_root_keys_are_errors() {
        let (_, issues) = parse(json!({ "bogus": 1 }));
        assert!(has(&errors(&issues), "bogus: Unknown config property"));
    }

    #[test]
    fn a_missing_extended_package_is_a_fatal_load_error() {
        let error = Config::from_json(json!({ "extends": "nope" }), &current_dir())
            .expect_err("missing package must fail");
        assert!(error.to_string().contains("Could not find \"nope\""));
    }

    #[test]
    fn a_non_string_in_extends_is_reported_and_the_rest_still_applies() {
        let (config, issues) = parse(json!({ "extends": ["oxstyle:standard", 1] }));
        assert!(has(&errors(&issues), "extends[1]: must be a string"));
        assert!(config.rules.contains_key("function-name-case"));
    }

    #[test]
    fn named_presets_are_accepted() {
        for name in [
            "stylelint:recommended",
            "oxstyle:recommended",
            "stylelint-config-recommended",
            "stylelint:standard",
            "oxstyle:standard",
            "stylelint-config-standard",
        ] {
            let (config, issues) = parse(json!({ "extends": name }));
            assert_clean(&issues);
            assert!(!config.rules.is_empty(), "{name}");
        }
    }

    #[test]
    fn syntax_specific_presets_apply_their_own_rules() {
        for name in [
            "stylelint-config-recommended-scss",
            "stylelint-config-standard-scss",
            "stylelint-config-recommended-less",
            "stylelint-config-standard-less",
        ] {
            let (config, issues) = parse(json!({ "extends": name }));
            assert_clean(&issues);
            assert!(!config.rules.is_empty(), "{name}");
        }
        let (config, _) = parse(json!({ "extends": "stylelint-config-standard-scss" }));
        assert!(config.rules.contains_key("scss/at-rule-no-unknown"));
        let (config, _) = parse(json!({ "extends": "stylelint-config-standard-less" }));
        assert!(config.rules.contains_key("less/no-duplicate-variables"));
    }

    #[test]
    fn stylelint_only_keys_are_inert_or_warned() {
        let (_, issues) = parse(json!({ "$schema": "x", "plugins": ["x"] }));
        assert!(errors(&issues).is_empty());
        let warnings = warnings(&issues);
        assert_eq!(warnings.len(), 1);
        assert!(has(&warnings, "plugins:"));
    }

    #[test]
    fn builtin_plugins_are_accepted() {
        for plugins in [
            json!(["stylelint-order"]),
            json!("stylelint-order"),
            json!(["node_modules/stylelint-order/index.js"]),
            json!(["node_modules\\stylelint-order"]),
            json!(["stylelint-scss"]),
            json!(["stylelint-less"]),
            json!(["stylelint-order", "stylelint-scss", "stylelint-less"]),
        ] {
            let (_, issues) = parse(json!({ "plugins": plugins }));
            assert_clean(&issues);
        }
    }

    #[test]
    fn global_options_are_read_from_the_config() {
        let (config, issues) = parse(json!({
            "formatter": "json",
            "maxWarnings": 3,
            "allowEmptyInput": true,
            "cache": true,
            "quiet": true,
            "fix": true
        }));
        assert_clean(&issues);
        assert_eq!(config.formatter(), Some("json"));
        assert_eq!(config.max_warnings(), Some(3));
        assert_eq!(config.allow_empty_input(), Some(true));
        assert_eq!(config.cache(), Some(true));
        assert!(config.lint.quiet);
        assert!(config.lint.fix);
    }

    #[test]
    fn linter_only_options_are_inert_in_a_config() {
        let (config, issues) = parse(json!({
            "cacheLocation": ".cache/stylelint",
            "cacheStrategy": "content",
            "quietDeprecationWarnings": true,
            "color": false
        }));
        assert_clean(&issues);
        assert_eq!(config.cache(), None);
    }

    #[test]
    fn print_value_keeps_raw_keys_order_and_normalizes_rules() {
        let base = current_dir().join("project");
        let (config, issues) = parse_at(
            &base,
            json!({
                "formatter": "json",
                "quiet": false,
                "$schema": "x",
                "rules": {
                    "block-no-empty": true,
                    "unknown-rule": true,
                    "color-named": null
                },
                "overrides": [{
                    "files": "*.scss",
                    "quiet": true,
                    "rules": { "color-named": "never", "color-hex-length": "short" }
                }]
            }),
        );
        assert!(
            errors(&issues)
                .iter()
                .all(|error| error.contains("unknown-rule"))
        );

        let css = config.print_value(&base.join("a.css"));
        let css_object = css.as_object().expect("object");
        assert_eq!(
            css_object.keys().map(String::as_str).collect::<Vec<_>>(),
            ["formatter", "quiet", "$schema", "rules"]
        );
        assert_eq!(css_object["quiet"], json!(false));
        let rules = css_object["rules"].as_object().expect("rules");
        assert_eq!(
            rules.keys().map(String::as_str).collect::<Vec<_>>(),
            ["block-no-empty", "unknown-rule", "color-named"]
        );
        assert_eq!(rules["block-no-empty"], json!([true]));
        assert_eq!(rules["unknown-rule"], json!([]));
        assert_eq!(rules["color-named"], Value::Null);

        let scss = config.print_value(&base.join("a.scss"));
        let scss_object = scss.as_object().expect("object");
        assert_eq!(scss_object["quiet"], json!(true));
        let rules = scss_object["rules"].as_object().expect("rules");
        assert_eq!(rules["color-named"], json!(["never"]));
        assert_eq!(rules["color-hex-length"], json!(["short"]));
        assert!(!scss_object.contains_key("overrides"));
    }

    #[test]
    fn print_value_absolutizes_ignore_files() {
        let base = current_dir().join("project");
        let (config, issues) = parse_at(
            &base,
            json!({ "rules": {}, "ignoreFiles": ["dist/**", "!keep/**"] }),
        );
        assert_clean(&issues);
        let value = config.print_value(&base.join("a.css"));
        let ignore_files = value["ignoreFiles"].as_array().expect("array");
        let expected_dist = crate::config::model::absolutize_glob("dist/**", &base);
        let expected_keep = crate::config::model::absolutize_glob("!keep/**", &base);
        assert_eq!(ignore_files[0], json!(expected_dist));
        assert_eq!(ignore_files[1], json!(expected_keep));
        assert!(expected_keep.starts_with('!'));
    }

    #[test]
    fn global_options_report_bad_shapes() {
        let (_, issues) = parse(json!({
            "formatter": 1,
            "maxWarnings": -1,
            "allowEmptyInput": "yes",
            "cache": "yes",
            "quiet": "yes",
            "fix": "yes"
        }));
        let errors = errors(&issues);
        for key in [
            "formatter: must be a string",
            "maxWarnings: must be a non-negative integer",
            "allowEmptyInput: must be a boolean",
            "cache: must be a boolean",
            "quiet: must be a boolean",
            "fix: must be a boolean",
        ] {
            assert!(has(&errors, key), "{key}: {errors:?}");
        }
    }

    #[test]
    fn stylelint_only_key_lists_are_consistent() {
        for key in STYLELINT_INERT_KEYS {
            assert!(
                !STYLELINT_UNSUPPORTED_KEYS.contains(key),
                "{key} is in both lists"
            );
            let (_, issues) = parse_entry(key, json!(true));
            assert_clean(&issues);
        }
        for key in STYLELINT_UNSUPPORTED_KEYS {
            let (_, issues) = parse_entry(key, json!(true));
            assert!(errors(&issues).is_empty(), "{key}");
            let warnings = warnings(&issues);
            assert_eq!(warnings.len(), 1, "{key}");
            assert!(has(&warnings, key), "{key}");
        }
    }

    #[test]
    fn unknown_keys_are_reported_in_sorted_order() {
        let (_, issues) = parse(json!({ "zeta": 1, "alpha": 1 }));
        let errors = errors(&issues);
        assert_eq!(errors.len(), 2);
        assert!(errors[0].contains("alpha"));
        assert!(errors[1].contains("zeta"));
    }

    #[test]
    fn invalid_shapes_are_reported_with_paths() {
        let (_, issues) = parse(json!({
            "ignoreFiles": ["a", 1],
            "extends": 5,
            "reportNeedlessDisables": "yes",
            "referenceFiles": 7,
            "rules": []
        }));
        let errors = errors(&issues);
        assert!(has(&errors, "ignoreFiles[1]: must be a string"));
        assert!(has(
            &errors,
            "extends: must be a string or array of strings"
        ));
        assert!(has(&errors, "reportNeedlessDisables: must be a boolean"));
        assert!(has(
            &errors,
            "referenceFiles: must be a string or array of strings"
        ));
        assert!(has(&errors, "rules: must be an object"));
    }

    #[test]
    fn wrong_value_types_are_reported_per_key() {
        let cases = [
            (
                "ignoreDisables",
                json!("yes"),
                "ignoreDisables: must be a boolean",
            ),
            (
                "computeEditInfo",
                json!(1),
                "computeEditInfo: must be a boolean",
            ),
            ("validate", json!("no"), "validate: must be a boolean"),
            (
                "configurationComment",
                json!(1),
                "configurationComment: must be a string",
            ),
            ("overrides", json!("x"), "overrides: must be an array"),
            ("languageOptions", json!(1), "languageOptions:"),
        ];
        for (key, value, expected) in cases {
            let (_, issues) = parse_entry(key, value);
            assert!(has(&errors(&issues), expected), "{key}: {issues:?}");
        }
    }

    // ---- rules and validation ---------------------------------------------------------

    #[test]
    fn rule_options_are_validated_through_config() {
        let (_, issues) = parse(json!({ "rules": { "max-nesting-depth": "deep" } }));
        assert!(has(&errors(&issues), "max-nesting-depth"));
        let (_, issues) = parse(json!({ "rules": { "no-such-rule": true } }));
        assert!(has(&errors(&issues), "Unknown rule no-such-rule"));
    }

    #[test]
    fn rules_with_special_primary_options_are_accepted() {
        let (config, issues) = parse(json!({
            "rules": {
                "selector-class-pattern": ["^a", { "resolveNestedSelectors": true }],
                "property-no-unknown": [true, { "ignoreProperties": ["x"] }]
            }
        }));
        assert!(errors(&issues).is_empty(), "{:?}", errors(&issues));
        assert_eq!(config.rules.len(), 2);
    }

    #[test]
    fn validate_false_skips_rule_validation_only() {
        let (config, issues) =
            parse(json!({ "validate": false, "rules": { "no-such-rule": true } }));
        assert_clean(&issues);
        assert!(config.rules.contains_key("no-such-rule"));

        let (_, issues) = parse(json!({ "validate": false, "bogus": 1 }));
        assert!(has(&errors(&issues), "bogus: Unknown config property"));
    }

    #[test]
    fn config_rules_override_preset_rules() {
        let (config, _) = parse(json!({
            "extends": "oxstyle:standard",
            "rules": { "number-max-precision": 2 }
        }));
        assert_eq!(config.rules["number-max-precision"].primary, Some(json!(2)));
    }

    // ---- overrides --------------------------------------------------------------------

    #[test]
    fn invalid_override_glob_is_an_error() {
        let (config, issues) = parse(json!({ "overrides": [{ "files": ["["] }] }));
        assert!(has(&errors(&issues), "overrides[0].files: Invalid glob"));
        assert!(config.overrides.is_empty());
    }

    #[test]
    fn override_with_only_negated_globs_is_an_error() {
        let (config, issues) = parse(json!({ "overrides": [{ "files": ["!*.min.css"] }] }));
        assert!(has(
            &errors(&issues),
            "overrides[0].files: must include at least one non-negated glob"
        ));
        assert!(config.overrides.is_empty());

        let (config, issues) =
            parse(json!({ "overrides": [{ "files": ["*.css", "!*.min.css"] }] }));
        assert_clean(&issues);
        assert_eq!(config.overrides.len(), 1);
    }

    #[test]
    fn a_broken_override_does_not_drop_its_neighbours() {
        let (config, issues) = parse(json!({
            "overrides": [
                { "files": ["["] },
                { "files": "*.css", "rules": { "block-no-empty": true } }
            ]
        }));
        assert!(has(&errors(&issues), "overrides[0].files: Invalid glob"));
        assert_eq!(config.overrides.len(), 1);
        assert!(config.overrides[0].rules.contains_key("block-no-empty"));
    }

    #[test]
    fn override_name_is_accepted_and_ignored() {
        let (config, issues) =
            parse(json!({ "overrides": [{ "files": "*.css", "name": "styles" }] }));
        assert_clean(&issues);
        assert_eq!(config.overrides.len(), 1);
    }

    #[test]
    fn override_shape_errors() {
        let (_, issues) = parse(json!({
            "overrides": [
                { "rules": {} },
                { "files": [] },
                { "files": 1 },
                { "files": "*.css", "extends": "oxstyle:standard", "bogus": true }
            ]
        }));
        let errors = errors(&issues);
        assert!(has(&errors, "overrides[0].files: is required"));
        assert!(has(&errors, "overrides[1].files: must not be empty"));
        assert!(has(
            &errors,
            "overrides[2].files: must be a string or array of strings"
        ));
        assert!(has(
            &errors,
            "overrides[3].bogus: Unknown override property"
        ));
    }

    #[test]
    fn override_entries_must_be_objects_with_object_rules() {
        let (_, issues) = parse(json!({ "overrides": [1] }));
        assert!(has(&errors(&issues), "overrides[0]: must be an object"));

        let (_, issues) = parse(json!({ "overrides": [{ "files": "*.css", "rules": [] }] }));
        assert!(has(
            &errors(&issues),
            "overrides[0].rules: must be an object"
        ));
    }

    #[test]
    fn override_default_severity_is_kept_on_the_override() {
        let (config, issues) = parse(json!({
            "rules": { "length-zero-no-unit": true },
            "overrides": [{
                "files": ["*.scss"],
                "defaultSeverity": "warning",
                "rules": { "length-zero-no-unit": null, "max-nesting-depth": [2] }
            }]
        }));
        assert_clean(&issues);
        let entry = &config.overrides[0];
        assert!(entry.rules["length-zero-no-unit"].is_none());
        let depth = entry.rules["max-nesting-depth"].as_ref().expect("enabled");
        assert_eq!(entry.default_severity, Some(Severity::Warning));
        assert_eq!(depth.severity, None);
    }

    #[test]
    fn invalid_override_default_severity_is_scoped_to_the_override() {
        let (_, issues) = parse(json!({
            "overrides": [{ "files": "*.css", "defaultSeverity": "fatal" }]
        }));
        assert!(has(
            &errors(&issues),
            "overrides[0].defaultSeverity: Invalid defaultSeverity value"
        ));
    }

    #[test]
    fn rule_issues_inside_an_override_carry_the_override_path() {
        let (_, issues) = parse(json!({
            "overrides": [{ "files": "*.css", "rules": { "no-such-rule": true } }]
        }));
        assert!(
            errors(&issues)
                .iter()
                .any(|m| m.contains("overrides[0]") && m.contains("Unknown rule no-such-rule")),
            "{issues:?}"
        );
    }

    #[test]
    fn validate_false_also_applies_inside_overrides() {
        let (config, issues) = parse(json!({
            "validate": false,
            "overrides": [{ "files": "*.css", "rules": { "no-such-rule": true } }]
        }));
        assert_clean(&issues);
        assert!(config.overrides[0].rules.contains_key("no-such-rule"));
    }

    #[test]
    fn the_override_limit_is_inclusive() {
        let build_overrides = |count: usize| -> Vec<Value> {
            std::iter::repeat_n(json!({ "files": "*.css" }), count).collect()
        };
        let (config, issues) = parse(json!({ "overrides": build_overrides(MAX_OVERRIDES) }));
        assert_clean(&issues);
        assert_eq!(config.overrides.len(), MAX_OVERRIDES);

        let (config, issues) = parse(json!({ "overrides": build_overrides(MAX_OVERRIDES + 1) }));
        assert!(has(
            &errors(&issues),
            &format!("at most {MAX_OVERRIDES} overrides")
        ));
        assert_eq!(config.overrides.len(), MAX_OVERRIDES);
    }

    // ---- lint options and disable reports ---------------------------------------------

    #[test]
    fn language_options_and_disable_settings_in_config_and_overrides() {
        let (config, issues) = parse(json!({
            "languageOptions": {},
            "ignoreDisables": true,
            "computeEditInfo": false,
            "configurationComment": "oxstyle",
            "reportNeedlessDisables": true,
            "reportInvalidScopeDisables": [true, { "severity": "warning" }],
            "reportDescriptionlessDisables": { "except": ["a"], "severity": "warning" },
            "overrides": [{
                "files": "*.scss",
                "ignoreDisables": false,
                "reportNeedlessDisables": false,
                "languageOptions": {}
            }]
        }));
        assert_clean(&issues);
        assert!(config.lint.ignore_disables);
        assert!(!config.lint.compute_edit_info);
        assert_eq!(
            config.lint.configuration_comment.as_deref(),
            Some("oxstyle")
        );
        assert!(
            config
                .lint
                .report_needless_disables
                .as_ref()
                .is_some_and(|s| s.enabled)
        );
        let invalid_scope = config
            .lint
            .report_invalid_scope_disables
            .as_ref()
            .expect("set");
        assert!(invalid_scope.enabled);
        assert!(matches!(invalid_scope.severity, Some(Severity::Warning)));
        assert!(config.lint.report_descriptionless_disables.is_some());

        let entry = &config.overrides[0];
        assert_eq!(entry.lint.ignore_disables, Some(false));
        assert!(
            entry
                .lint
                .report_needless_disables
                .as_ref()
                .is_some_and(|s| !s.enabled)
        );
        assert!(entry.language_options.is_some());
    }

    #[test]
    fn unknown_language_option_is_an_error() {
        let (_, issues) = parse(json!({ "languageOptions": { "bogus": 1 } }));
        assert!(has(&errors(&issues), "languageOptions:"));
    }

    #[test]
    fn disable_report_accepts_every_documented_shape() {
        let cases = [
            (json!(true), true),
            (json!(false), false),
            (json!({}), true),
            (json!([true]), true),
            (json!([false]), false),
            (json!([false, {}]), false),
            (json!([true, { "severity": "warning" }]), true),
        ];
        for (value, expected) in cases {
            let (config, issues) = parse_entry("reportNeedlessDisables", value.clone());
            assert_clean(&issues);
            let enabled = config
                .lint
                .report_needless_disables
                .as_ref()
                .map(|s| s.enabled);
            assert_eq!(enabled, Some(expected), "{value}");
        }
    }

    #[test]
    fn disable_report_rejects_every_other_shape() {
        let cases = [
            json!([]),
            json!([1]),
            json!([true, 1]),
            json!([true, {}, {}]),
            json!("yes"),
            json!(5),
        ];
        for value in cases {
            let (config, issues) = parse_entry("reportNeedlessDisables", value.clone());
            assert!(
                has(
                    &errors(&issues),
                    "reportNeedlessDisables: must be a boolean"
                ),
                "{value}"
            );
            assert!(config.lint.report_needless_disables.is_none(), "{value}");
        }
    }

    #[test]
    fn disable_report_shape_errors() {
        let (_, issues) = parse(json!({
            "reportNeedlessDisables": [true, { "severity": "loud", "bogus": 1 }],
            "reportUnscopedDisables": [true, 1, 2]
        }));
        let errors = errors(&issues);
        assert!(has(
            &errors,
            "reportNeedlessDisables.severity: Invalid severity"
        ));
        assert!(has(&errors, "reportNeedlessDisables.bogus: Unknown option"));
        assert!(has(&errors, "reportUnscopedDisables: must be a boolean"));
    }

    #[test]
    fn disable_report_except_must_be_a_matcher_list() {
        let (_, issues) = parse(json!({ "reportNeedlessDisables": { "except": 5 } }));
        assert!(has(&errors(&issues), "reportNeedlessDisables.except:"));

        let (_, issues) = parse(json!({ "reportNeedlessDisables": { "except": ["a", "b"] } }));
        assert_clean(&issues);
    }

    #[test]
    fn disable_report_keeps_an_explicit_severity_and_defers_the_default() {
        let (config, issues) = parse(json!({
            "defaultSeverity": "warning",
            "reportNeedlessDisables": true,
            "reportUnscopedDisables": [true, { "severity": "error" }]
        }));
        assert_clean(&issues);
        let needless = config.lint.report_needless_disables.as_ref().expect("set");
        let unscoped = config.lint.report_unscoped_disables.as_ref().expect("set");
        assert_eq!(needless.severity, None);
        assert_eq!(unscoped.severity, Some(Severity::Error));
    }

    // ---- reference files --------------------------------------------------------------

    #[test]
    fn reference_files_supports_string_object_and_array() {
        let base = current_dir();
        let (config, issues) = parse(json!({ "referenceFiles": "a.scss" }));
        assert_clean(&issues);
        assert_eq!(config.reference_files, vec![base.join("a.scss")]);

        let (config, _) = parse(json!({ "referenceFiles": ["a.scss", "b.scss"] }));
        assert_eq!(
            config.reference_files,
            vec![base.join("a.scss"), base.join("b.scss")]
        );

        let (config, issues) = parse(json!({ "referenceFiles": { "files": ["c.scss"] } }));
        assert_clean(&issues);
        assert_eq!(config.reference_files, vec![base.join("c.scss")]);

        let (_, issues) = parse(json!({ "referenceFiles": { "paths": [] } }));
        assert!(has(
            &errors(&issues),
            "referenceFiles.paths: Unknown option"
        ));
    }

    // Delete together with `reference_files` if the field is removed.
    #[test]
    fn reference_files_resolve_against_the_config_directory() {
        let base = current_dir().join("config-base");
        let absolute = current_dir().join("absolute.scss");
        let (config, issues) = parse_at(
            &base,
            json!({
                "referenceFiles": ["a.scss", absolute.to_str().unwrap()],
                "overrides": [
                    { "files": "*.scss", "referenceFiles": "b.scss" },
                    { "files": "*.css" }
                ]
            }),
        );
        assert_clean(&issues);
        assert_eq!(config.reference_files, vec![base.join("a.scss"), absolute]);
        assert_eq!(
            config.overrides[0].reference_files,
            Some(vec![base.join("b.scss")])
        );
        assert_eq!(config.overrides[1].reference_files, None);
    }

    // ---- internals --------------------------------------------------------------------

    #[test]
    fn scope_paths_join_prefix_and_key_and_restore_the_prefix() {
        let mut scope = Scope::default();
        assert_eq!(scope.path("a"), "a");
        let (key, bare) = scope.nested("overrides[1]".into(), |s| (s.path("files"), s.path("")));
        assert_eq!(key, "overrides[1].files");
        assert_eq!(bare, "overrides[1]");
        assert_eq!(scope.path("x"), "x");
    }

    #[test]
    fn no_json_shape_makes_the_parser_panic() {
        let shapes = [
            json!(null),
            json!(true),
            json!(0),
            json!(-1.5),
            json!(""),
            json!("x"),
            json!([]),
            json!([null]),
            json!([true]),
            json!([1, {}]),
            json!([true, 1]),
            json!([true, {}, {}]),
            json!({}),
            json!({ "severity": 1 }),
            json!({ "files": 1 }),
        ];
        let root_keys = [
            "defaultSeverity",
            "validate",
            "extends",
            "rules",
            "ignoreFiles",
            "languageOptions",
            "referenceFiles",
            "ignoreDisables",
            "computeEditInfo",
            "configurationComment",
            "reportNeedlessDisables",
            "reportInvalidScopeDisables",
            "reportDescriptionlessDisables",
            "reportUnscopedDisables",
            "overrides",
            "files",
        ];
        let rule_names = [
            "block-no-empty",
            "max-nesting-depth",
            "selector-class-pattern",
            "property-no-unknown",
            "length-zero-no-unit",
        ];

        let mut panicked = Vec::new();
        let mut attempt = |label: String, config: Value| {
            if catch_unwind(AssertUnwindSafe(|| {
                let _ = Config::from_json(config, &current_dir());
            }))
            .is_err()
            {
                panicked.push(label);
            }
        };
        for key in root_keys {
            for shape in &shapes {
                attempt(format!("{key} = {shape}"), object([(key, shape.clone())]));
                let entry = object([("files", json!("*.css")), (key, shape.clone())]);
                attempt(
                    format!("overrides[0].{key} = {shape}"),
                    object([("overrides", Value::Array(vec![entry]))]),
                );
            }
        }
        for name in rule_names {
            for shape in &shapes {
                let rules = object([(name, shape.clone())]);
                attempt(
                    format!("rules.{name} = {shape}"),
                    object([("rules", rules)]),
                );
            }
        }
        assert!(panicked.is_empty(), "panicked on: {panicked:#?}");
    }
}
