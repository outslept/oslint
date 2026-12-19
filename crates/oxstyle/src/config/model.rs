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
    /// The parsed config tree used to apply file-specific overrides and their `extends`.
    pub(super) node: ConfigNode,
}

/// The fields that take part in the `extends`/`overrides` merge for one config.
#[derive(Clone, Debug, Default)]
pub(super) struct ConfigFragment {
    pub(super) rules: BTreeMap<String, Option<RuleSetting>>,
    pub(super) language_options: Option<LanguageOptions>,
    pub(super) reference_files: Option<Vec<PathBuf>>,
    pub(super) lint: LintPatch,
    pub(super) default_severity: Option<Severity>,
}

impl ConfigFragment {
    /// Overlays `higher` onto `self` following Stylelint's `mergeConfigs`.
    pub(super) fn overlay(&mut self, higher: &ConfigFragment) {
        for (name, setting) in &higher.rules {
            self.rules.insert(name.clone(), setting.clone());
        }
        if higher.language_options.is_some() {
            self.language_options.clone_from(&higher.language_options);
        }
        if higher.reference_files.is_some() {
            self.reference_files.clone_from(&higher.reference_files);
        }
        if higher.default_severity.is_some() {
            self.default_severity = higher.default_severity;
        }
        overlay_lint(&mut self.lint, &higher.lint);
    }

    /// The fragment contributed by an override's own fields.
    fn from_override(entry: &ConfigOverride) -> Self {
        let mut rules = BTreeMap::new();
        for (name, setting) in &entry.rules {
            rules.insert(name.clone(), setting.clone());
        }
        Self {
            rules,
            language_options: entry.language_options.clone(),
            reference_files: entry.reference_files.clone(),
            lint: entry.lint.clone(),
            default_severity: entry.default_severity,
        }
    }
}

fn overlay_lint(lower: &mut LintPatch, higher: &LintPatch) {
    let LintPatch {
        ignore_disables,
        quiet,
        fix,
        report_needless_disables,
        report_invalid_scope_disables,
        report_descriptionless_disables,
        report_unscoped_disables,
        compute_edit_info,
        configuration_comment,
    } = higher;
    if ignore_disables.is_some() {
        lower.ignore_disables = *ignore_disables;
    }
    if quiet.is_some() {
        lower.quiet = *quiet;
    }
    if fix.is_some() {
        lower.fix = *fix;
    }
    if compute_edit_info.is_some() {
        lower.compute_edit_info = *compute_edit_info;
    }
    if configuration_comment.is_some() {
        lower
            .configuration_comment
            .clone_from(configuration_comment);
    }
    if report_needless_disables.is_some() {
        lower
            .report_needless_disables
            .clone_from(report_needless_disables);
    }
    if report_invalid_scope_disables.is_some() {
        lower
            .report_invalid_scope_disables
            .clone_from(report_invalid_scope_disables);
    }
    if report_descriptionless_disables.is_some() {
        lower
            .report_descriptionless_disables
            .clone_from(report_descriptionless_disables);
    }
    if report_unscoped_disables.is_some() {
        lower
            .report_unscoped_disables
            .clone_from(report_unscoped_disables);
    }
}

/// A parsed config node: its own fields, extended configs and overrides.
#[derive(Clone, Default)]
pub(super) struct ConfigNode {
    pub(super) own: ConfigFragment,
    pub(super) ignore_files: Option<Vec<String>>,
    pub(super) formatter: Option<String>,
    pub(super) max_warnings: Option<usize>,
    pub(super) allow_empty_input: Option<bool>,
    pub(super) cache: Option<bool>,
    pub(super) validate: Option<bool>,
    pub(super) extends: Vec<ConfigNode>,
    pub(super) overrides: Vec<ConfigOverride>,
}

impl ConfigNode {
    /// Evaluates this config for a file with the given override-mask. Bit positions
    /// follow the pre-order assigned at parse time.
    pub(super) fn evaluate(&self, mask: u64) -> ConfigFragment {
        let mut own = self.own.clone();
        let mut override_extends: Vec<&ConfigNode> = Vec::new();
        for entry in &self.overrides {
            if (mask >> entry.slot) & 1 == 0 {
                continue;
            }
            own.overlay(&ConfigFragment::from_override(entry));
            for child in &entry.extends {
                override_extends.push(child);
            }
        }

        let mut extended = ConfigFragment::default();
        for child in &self.extends {
            extended.overlay(&child.evaluate(mask));
        }
        for child in override_extends {
            extended.overlay(&child.evaluate(mask));
        }
        extended.overlay(&own);
        extended
    }
}

/// One entry of `overrides[]`. The glob is compiled and the rules are parsed at load time.
#[derive(Clone)]
pub(super) struct ConfigOverride {
    pub(super) matcher: Override,
    /// Bit position in the override mask used by [`ConfigStore`](super::ConfigStore).
    pub(super) slot: usize,
    /// `None` means the rule is switched off in this override.
    pub(super) rules: BTreeMap<String, Option<RuleSetting>>,
    pub(super) language_options: Option<LanguageOptions>,
    pub(super) reference_files: Option<Vec<PathBuf>>,
    pub(super) lint: LintPatch,
    /// The `defaultSeverity` of this override; `None` when it sets none.
    pub(super) default_severity: Option<Severity>,
    /// Configs extended by this override.
    pub(super) extends: Vec<ConfigNode>,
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
            node: ConfigNode::default(),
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
        merged.remove("extends");
        let normalized_path = super::load::normalize(path);
        merge_matched_prints(&self.node, &normalized_path, &mut merged);

        let matchers = self.override_matchers();
        let mut mask = 0u64;
        for (index, matcher) in matchers.iter().enumerate() {
            if index < 64 && matcher.matched(&*normalized_path, false).is_whitelist() {
                mask |= 1u64 << index;
            }
        }
        let fragment = self.node.evaluate(mask);

        let mut raw_rule_keys: Vec<String> = merged
            .get("rules")
            .and_then(Value::as_object)
            .map(|rules| rules.keys().cloned().collect())
            .unwrap_or_default();
        for name in fragment.rules.keys() {
            if !raw_rule_keys.contains(name) {
                raw_rule_keys.push(name.clone());
            }
        }
        let mut rules = Map::new();
        for name in raw_rule_keys {
            let value = rule_value_from_fragment(&fragment, &name);
            rules.insert(name, value);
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

    /// Names of every rule the config enables, in the base rules or in any override.
    pub(crate) fn rule_names(&self) -> impl Iterator<Item = &str> {
        fn collect<'a>(node: &'a ConfigNode, names: &mut Vec<&'a str>) {
            for entry in &node.overrides {
                for (name, setting) in &entry.rules {
                    if setting.is_some() {
                        names.push(name.as_str());
                    }
                }
                for child in &entry.extends {
                    collect(child, names);
                }
            }
            for child in &node.extends {
                collect(child, names);
            }
        }
        let mut names = Vec::new();
        collect(&self.node, &mut names);
        self.rules
            .keys()
            .map(String::as_str)
            .chain(names)
            .collect::<Vec<_>>()
            .into_iter()
    }

    /// Override matchers in slot order, used to select the matching overrides for a file.
    pub(super) fn override_matchers(&self) -> Vec<Override> {
        fn collect(node: &ConfigNode, out: &mut Vec<Override>) {
            for entry in &node.overrides {
                out.push(entry.matcher.clone());
                for child in &entry.extends {
                    collect(child, out);
                }
            }
            for child in &node.extends {
                collect(child, out);
            }
        }
        let mut matchers = Vec::new();
        collect(&self.node, &mut matchers);
        matchers
    }

    /// The fragment that applies to a file; `None` means stdin and no overrides.
    pub(super) fn fragment_for(&self, mask: u64) -> ConfigFragment {
        self.node.evaluate(mask)
    }

    /// Enabled rule settings. Test-only: production code goes through `ConfigStore`.
    #[cfg(test)]
    pub(crate) fn rules(&self) -> &RuleSettings {
        &self.rules
    }
}

fn merge_matched_prints(node: &ConfigNode, path: &Path, target: &mut Map<String, Value>) {
    for child in &node.extends {
        merge_matched_prints(child, path, target);
    }
    for entry in &node.overrides {
        if !entry.matcher.matched(path, false).is_whitelist() {
            continue;
        }
        for child in &entry.extends {
            merge_matched_prints(child, path, target);
        }
        merge_config_maps(target, &entry.print);
    }
}

fn rule_value_from_fragment(fragment: &ConfigFragment, name: &str) -> Value {
    if !crate::rules::is_known_rule(name) {
        return json!([]);
    }
    match fragment.rules.get(name) {
        Some(Some(setting)) => match (&setting.primary, &setting.secondary) {
            (Some(primary), Some(secondary)) => {
                json!([primary.clone(), Value::Object(secondary.clone())])
            }
            (Some(primary), None) => json!([primary.clone()]),
            (None, _) => json!([]),
        },
        Some(None) => Value::Null,
        None => json!([]),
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
    MissingConfigKey {
        path: PathBuf,
    },
    NotFound {
        lookup: String,
    },
    CircularExtends {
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
            Self::MissingConfigKey { path } => {
                write!(
                    f,
                    "{}: no \"oxstyle\" or \"stylelint\" property",
                    path.display()
                )
            }
            Self::NotFound { lookup } => {
                write!(
                    f,
                    "Could not find \"{lookup}\". Do you need to install the package, use the \"configBasedir\" option or add the filename and extension to the path?"
                )
            }
            Self::CircularExtends { path } => {
                write!(f, "Circular extends detected in {}", path.display())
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
            ConfigError::MissingConfigKey { path: path() },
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
