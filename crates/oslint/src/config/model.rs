//! Configuration data. No parsing or merging logic lives here.

use std::{
    collections::{BTreeMap, BTreeSet},
    error::Error,
    fmt, io,
    path::{Component, Path, PathBuf},
};

use ignore::overrides::Override;
use serde_json::{Map, Value, json};

use crate::{
    diagnostic::Severity,
    lint::{LanguageOptions, LintOptions, LintPatch},
    rules::{RuleSetting, RuleSettings},
};

/// A parsed configuration: the enabled rules and the names of the rules set to `null`,
/// everything already validated and split into fields.
pub struct Config {
    pub(super) rules: RuleSettings,
    /// Rules the config sets to `null`. They do not run, but Stylelint keeps them among
    /// the keys of `config.rules`, which `invalidScopeDisables` reads.
    pub(super) null_rules: BTreeSet<String>,
    pub(super) ignore_files: Vec<String>,
    pub(super) overrides: Vec<ConfigOverride>,
    pub(super) base_dir: PathBuf,
    pub(super) language_options: LanguageOptions,
    pub(super) lint: LintOptions,
    pub(super) reference_files: Vec<PathBuf>,
    /// The `defaultSeverity` of the config; `None` when it sets none.
    pub(super) default_severity: Option<Severity>,
    /// Global Stylelint options that can also come from a config file.
    pub(super) formatter: Option<String>,
    pub(super) max_warnings: Option<usize>,
    pub(super) allow_empty_input: Option<bool>,
    pub(super) cache: Option<bool>,
    /// The `validate` property as written; `None` means the default `true`.
    pub(super) validate: Option<bool>,
    /// Serialized source configuration used as the cache key.
    pub(super) fingerprint: String,
    /// The source object, kept in key order for `--print-config` and `resolveConfig`.
    pub(super) print: Map<String, Value>,
}

/// One entry of `overrides[]`. The glob is compiled and the rules are parsed at load time.
pub(super) struct ConfigOverride {
    pub(super) matcher: Override,
    /// `None` means the rule is switched off in this override.
    pub(super) rules: BTreeMap<String, Option<RuleSetting>>,
    pub(super) language_options: Option<LanguageOptions>,
    pub(super) reference_files: Option<Vec<PathBuf>>,
    pub(super) lint: LintPatch,
    /// The `defaultSeverity` of this override; `None` when it sets none.
    pub(super) default_severity: Option<Severity>,
    /// The raw override object without `files`, for `print_value`.
    pub(super) print: Map<String, Value>,
}

impl Config {
    /// The empty configuration: no rules, no overrides, rooted at `base_dir`.
    ///
    /// Performs no I/O; pass an absolute `base_dir`.
    #[must_use]
    pub fn empty(base_dir: PathBuf) -> Self {
        Self {
            rules: RuleSettings::new(),
            null_rules: BTreeSet::new(),
            ignore_files: Vec::new(),
            overrides: Vec::new(),
            base_dir,
            language_options: LanguageOptions::default(),
            lint: LintOptions::default(),
            reference_files: Vec::new(),
            default_severity: None,
            formatter: None,
            max_warnings: None,
            allow_empty_input: None,
            cache: None,
            validate: None,
            fingerprint: String::new(),
            print: Map::new(),
        }
    }

    /// `ignoreFiles` globs (relative to [`Config::base_dir`]).
    pub fn ignore_files(&self) -> &[String] {
        &self.ignore_files
    }

    /// The directory that `ignoreFiles`, `overrides[].files` and relative `referenceFiles`
    /// are resolved against. Absolute unless the working directory could not be determined
    /// when the config was created.
    pub fn base_dir(&self) -> &Path {
        &self.base_dir
    }

    #[must_use]
    pub fn formatter(&self) -> Option<&str> {
        self.formatter.as_deref()
    }

    #[must_use]
    pub fn max_warnings(&self) -> Option<usize> {
        self.max_warnings
    }

    #[must_use]
    pub fn allow_empty_input(&self) -> Option<bool> {
        self.allow_empty_input
    }

    #[must_use]
    pub fn cache(&self) -> Option<bool> {
        self.cache
    }

    #[must_use]
    pub fn validate(&self) -> Option<bool> {
        self.validate
    }

    /// Stable serialized source configuration for cache invalidation.
    #[must_use]
    pub fn cache_key(&self) -> &str {
        &self.fingerprint
    }

    /// The effective Stylelint-shaped configuration for one file, used by `--print-config`
    /// and `resolveConfig`.
    #[must_use]
    pub fn print_value(&self, path: &Path) -> Value {
        let mut merged = self.print.clone();
        merged.remove("overrides");
        let normalized_path = super::load::normalize(path);
        let mut matched: Vec<&ConfigOverride> = Vec::new();
        for entry in &self.overrides {
            if entry
                .matcher
                .matched(&*normalized_path, false)
                .is_whitelist()
            {
                merge_config_maps(&mut merged, &entry.print);
                matched.push(entry);
            }
        }
        merged.remove("extends");

        let raw_rule_keys: Vec<String> = merged
            .get("rules")
            .and_then(Value::as_object)
            .map(|rules| rules.keys().cloned().collect())
            .unwrap_or_default();
        let mut seen = BTreeSet::new();
        let mut rules = Map::new();
        for name in raw_rule_keys {
            seen.insert(name.clone());
            let value = self.rule_value(&name, &matched);
            rules.insert(name, value);
        }
        for name in self.rules.keys().chain(&self.null_rules) {
            if seen.insert(name.clone()) {
                let value = self.rule_value(name, &matched);
                rules.insert(name.clone(), value);
            }
        }
        for entry in &matched {
            for name in entry.rules.keys() {
                if seen.insert(name.clone()) {
                    let value = self.rule_value(name, &matched);
                    rules.insert(name.clone(), value);
                }
            }
        }
        if merged.contains_key("rules") || !rules.is_empty() {
            merged.insert("rules".into(), Value::Object(rules));
        }

        if let Some(value) = merged.get("ignoreFiles").cloned() {
            merged.insert(
                "ignoreFiles".into(),
                absolutize_ignore_files(&value, &self.base_dir),
            );
        }
        if let Some(value) = merged.get("referenceFiles").cloned() {
            merged.insert(
                "referenceFiles".into(),
                absolutize_reference_files(&value, &self.base_dir),
            );
        }
        Value::Object(merged)
    }

    fn rule_value(&self, name: &str, matched: &[&ConfigOverride]) -> Value {
        if !crate::rules::is_known_rule(name) {
            return json!([]);
        }
        enum Effective<'a> {
            Null,
            Set(&'a RuleSetting),
            Absent,
        }
        let mut state = if let Some(setting) = self.rules.get(name) {
            Effective::Set(setting)
        } else if self.null_rules.contains(name) {
            Effective::Null
        } else {
            Effective::Absent
        };
        for entry in matched {
            if let Some(slot) = entry.rules.get(name) {
                state = match slot {
                    Some(setting) => Effective::Set(setting),
                    None => Effective::Null,
                };
            }
        }
        match state {
            Effective::Set(setting) => match &setting.secondary {
                Some(secondary) => {
                    json!([setting.primary.clone(), Value::Object(secondary.clone())])
                }
                None => json!([setting.primary.clone()]),
            },
            Effective::Null => Value::Null,
            Effective::Absent => json!([]),
        }
    }

    /// Names of every rule the config enables, in the base rules or in any override.
    pub(crate) fn rule_names(&self) -> impl Iterator<Item = &str> {
        let overridden = self.overrides.iter().flat_map(|entry| {
            entry
                .rules
                .iter()
                .filter(|(_, setting)| setting.is_some())
                .map(|(name, _)| name.as_str())
        });
        self.rules.keys().map(String::as_str).chain(overridden)
    }

    /// Enabled rule settings. Test-only: production code goes through `ConfigStore`.
    #[cfg(test)]
    pub(crate) fn rules(&self) -> &RuleSettings {
        &self.rules
    }
}

fn merge_config_maps(target: &mut Map<String, Value>, source: &Map<String, Value>) {
    for (key, value) in source {
        if key == "rules" {
            match (target.get_mut(key), value) {
                (Some(Value::Object(target_rules)), Value::Object(source_rules)) => {
                    for (name, rule) in source_rules {
                        target_rules.insert(name.clone(), rule.clone());
                    }
                }
                _ => {
                    target.insert(key.clone(), value.clone());
                }
            }
            continue;
        }
        if matches!(key.as_str(), "plugins" | "processors" | "extends")
            && let (Some(Value::Array(target_items)), Value::Array(source_items)) =
                (target.get_mut(key), value)
        {
            let mut combined = target_items.clone();
            for item in source_items {
                if !combined.contains(item) {
                    combined.push(item.clone());
                }
            }
            *target_items = combined;
            continue;
        }
        target.insert(key.clone(), value.clone());
    }
}

fn normalize_lexical(path: &Path) -> PathBuf {
    let mut output = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => match output.components().next_back() {
                Some(Component::Normal(_)) => {
                    output.pop();
                }
                Some(Component::RootDir | Component::Prefix(_)) => {}
                _ => output.push(Component::ParentDir),
            },
            other => output.push(other.as_os_str()),
        }
    }
    if output.as_os_str().is_empty() {
        output.push(".");
    }
    output
}

pub(super) fn absolutize_glob(pattern: &str, base_dir: &Path) -> String {
    let negated = pattern.starts_with('!');
    let positive = if negated { &pattern[1..] } else { pattern };
    let joined = if Path::new(positive).is_absolute() {
        PathBuf::from(positive)
    } else {
        base_dir.join(positive)
    };
    let mut text = normalize_lexical(&joined)
        .to_string_lossy()
        .replace('\\', "/");
    if negated {
        text.insert(0, '!');
    }
    text
}

fn absolutize_ignore_files(value: &Value, base_dir: &Path) -> Value {
    match value {
        Value::String(pattern) => json!([absolutize_glob(pattern, base_dir)]),
        Value::Array(items) => Value::Array(
            items
                .iter()
                .map(|item| match item {
                    Value::String(pattern) => Value::String(absolutize_glob(pattern, base_dir)),
                    other => other.clone(),
                })
                .collect(),
        ),
        other => other.clone(),
    }
}

fn absolutize_files_value(files: &Value, base_dir: &Path) -> Value {
    match files {
        Value::Array(items) => Value::Array(
            items
                .iter()
                .map(|item| match item {
                    Value::String(pattern) => Value::String(absolutize_glob(pattern, base_dir)),
                    other => other.clone(),
                })
                .collect(),
        ),
        Value::String(pattern) => json!([absolutize_glob(pattern, base_dir)]),
        other => json!([other.clone()]),
    }
}

fn absolutize_reference_files(value: &Value, base_dir: &Path) -> Value {
    let normalize_entry = |entry: &Value| -> Value {
        match entry {
            Value::String(pattern) => json!({
                "files": [absolutize_glob(pattern, base_dir)]
            }),
            Value::Object(object) => {
                let mut out = Map::new();
                let files = object.get("files").cloned().unwrap_or(Value::Null);
                out.insert("files".into(), absolutize_files_value(&files, base_dir));
                for (key, value) in object {
                    if key != "files" {
                        out.insert(key.clone(), value.clone());
                    }
                }
                Value::Object(out)
            }
            other => other.clone(),
        }
    };
    match value {
        Value::Array(items) => Value::Array(items.iter().map(normalize_entry).collect()),
        other => Value::Array(vec![normalize_entry(other)]),
    }
}

impl fmt::Debug for Config {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Config")
            .field("rules", &self.rules.keys().collect::<Vec<_>>())
            .field("null_rules", &self.null_rules)
            .field("ignore_files", &self.ignore_files)
            .field("overrides", &self.overrides.len())
            .field("base_dir", &self.base_dir)
            .field("reference_files", &self.reference_files)
            .finish_non_exhaustive()
    }
}

/// The empty configuration rooted at the working directory.
///
/// Reads the working directory; prefer [`Config::empty`] where the base is known.
/// This is not what the CLI uses when no config file exists; see [`Config::standard`].
impl Default for Config {
    fn default() -> Self {
        Self::empty(super::load::current_dir())
    }
}

/// Fatal load errors. Problems with the content of a config are `Issue`s, not `ConfigError`s.
#[derive(Debug)]
pub enum ConfigError {
    Io {
        path: PathBuf,
        source: io::Error,
    },
    Parse {
        path: PathBuf,
        message: String,
    },
    Unsupported {
        path: PathBuf,
    },
    NotAnObject {
        path: PathBuf,
    },
    /// An inline configuration (not read from a file) that is not a JSON object.
    InlineNotAnObject,
    MissingStylelintKey {
        path: PathBuf,
    },
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            // The cause is available through `source()`; printing it here as well would
            // duplicate it in error-chain reports.
            Self::Io { path, .. } => write!(f, "Cannot read {}", path.display()),
            Self::Parse { path, message } => {
                write!(f, "Cannot parse {}: {message}", path.display())
            }
            Self::Unsupported { path } => {
                write!(
                    f,
                    "Unsupported config format in {}: use JSON or YAML",
                    path.display()
                )
            }
            Self::NotAnObject { path } => {
                write!(
                    f,
                    "{}: the configuration must be a JSON object",
                    path.display()
                )
            }
            Self::InlineNotAnObject => {
                write!(f, "The inline configuration must be a JSON object")
            }
            Self::MissingStylelintKey { path } => {
                write!(f, "{}: no \"stylelint\" property", path.display())
            }
        }
    }
}

impl Error for ConfigError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::load::current_dir;

    fn path() -> PathBuf {
        PathBuf::from("cfg").join(".stylelintrc.json")
    }

    #[test]
    fn every_file_error_message_names_the_file() {
        let errors = [
            ConfigError::Io {
                path: path(),
                source: io::Error::new(io::ErrorKind::NotFound, "gone"),
            },
            ConfigError::Parse {
                path: path(),
                message: "bad".into(),
            },
            ConfigError::Unsupported { path: path() },
            ConfigError::NotAnObject { path: path() },
            ConfigError::MissingStylelintKey { path: path() },
        ];
        for error in &errors {
            let text = error.to_string();
            assert!(text.contains(".stylelintrc.json"), "{text}");
        }
    }

    #[test]
    fn inline_error_names_no_file() {
        let text = ConfigError::InlineNotAnObject.to_string();
        assert!(text.contains("inline"), "{text}");
        assert!(ConfigError::InlineNotAnObject.source().is_none());
    }

    #[test]
    fn unsupported_message_tells_the_user_what_to_do() {
        let text = ConfigError::Unsupported { path: path() }.to_string();
        assert!(text.contains("use JSON or YAML"), "{text}");
    }

    #[test]
    fn io_error_reports_its_cause_through_source_only() {
        let error = ConfigError::Io {
            path: path(),
            source: io::Error::new(io::ErrorKind::NotFound, "gone"),
        };
        assert!(!error.to_string().contains("gone"));
        let source = error.source().expect("io errors expose their cause");
        assert_eq!(source.to_string(), "gone");
    }

    #[test]
    fn only_io_errors_expose_a_source() {
        assert!(ConfigError::NotAnObject { path: path() }.source().is_none());
    }

    #[test]
    fn empty_config_uses_the_given_base_dir() {
        let base = current_dir().join("somewhere");
        let config = Config::empty(base.clone());
        assert_eq!(config.base_dir(), base);
        assert!(config.rules.is_empty());
        assert!(config.overrides.is_empty());
        assert!(config.ignore_files().is_empty());
        assert!(config.reference_files.is_empty());
    }

    #[test]
    fn default_config_is_empty_and_rooted_in_the_working_directory() {
        let config = Config::default();
        assert!(config.rules.is_empty());
        assert!(config.overrides.is_empty());
        assert!(config.ignore_files().is_empty());
        assert!(config.reference_files.is_empty());
        assert_eq!(config.base_dir(), current_dir());
    }

    #[test]
    fn debug_output_summarises_instead_of_dumping_everything() {
        let text = format!("{:?}", Config::empty(current_dir()));
        assert!(text.starts_with("Config {"), "{text}");
    }
}
