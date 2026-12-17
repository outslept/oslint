use std::{
    collections::{BTreeSet, HashMap, HashSet},
    fmt,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock, PoisonError},
};

use super::{load, model::Config, overrides::OverrideSelector};
use crate::{
    lint::{DisableScope, LintOptions, LintPatch},
    rules::{RuleSet, RuleSettings},
};

type Slot = Arc<OnceLock<Arc<ResolvedConfig>>>;

/// Resolves the effective configuration for each file and caches the result
/// per combination of matching overrides.
pub struct ConfigStore {
    config: Config,
    cli: LintPatch,
    selector: OverrideSelector,
    base: OnceLock<Arc<ResolvedConfig>>,
    variants: Mutex<HashMap<u64, Slot>>,
}

/// The configuration that applies to one file (or to stdin).
pub struct ResolvedConfig {
    rules: RuleSettings,
    /// Engine options, including `language` (custom units, properties, at-rules).
    pub(crate) options: LintOptions,
    pub(crate) reference_files: Vec<PathBuf>,
    pub(crate) disable_scope: DisableScope,
    cache_key: String,
    rule_set: OnceLock<RuleSet>,
}

impl fmt::Debug for ResolvedConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ResolvedConfig")
            .field("rules", &self.rules.keys().collect::<Vec<_>>())
            .field("reference_files", &self.reference_files)
            .finish_non_exhaustive()
    }
}

impl ResolvedConfig {
    /// The `url` secondary option of a rule. It is put on every warning of that rule; an
    /// empty string counts as none, like in JS.
    pub(crate) fn custom_url(&self, rule: &str) -> Option<Arc<str>> {
        self.rules
            .get(rule)
            .and_then(|setting| setting.meta.url.clone())
            .filter(|url| !url.is_empty())
    }

    /// The rule set for these settings. Compiled on first use; every later call, from any
    /// thread, returns the same set.
    pub(crate) fn rule_set(&self) -> &RuleSet {
        self.rule_set
            .get_or_init(|| crate::rules::build_rule_set(&self.rules))
    }

    /// Stable key of the effective configuration for cache invalidation.
    #[must_use]
    pub(crate) fn cache_key(&self) -> &str {
        &self.cache_key
    }
}

impl fmt::Debug for ConfigStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ConfigStore")
            .field("config", &self.config)
            .finish_non_exhaustive()
    }
}

impl ConfigStore {
    /// A store that resolves relative file paths against the current working directory.
    /// Use [`ConfigStore::with_cwd`] to choose the directory explicitly.
    #[must_use]
    pub fn new(config: Config, cli: LintPatch) -> Self {
        Self::with_cwd(config, cli, load::current_dir())
    }

    /// A store that resolves relative file paths against `cwd`. Performs no I/O.
    #[must_use]
    pub fn with_cwd(config: Config, cli: LintPatch, cwd: PathBuf) -> Self {
        let matchers = config
            .overrides
            .iter()
            .map(|entry| entry.matcher.clone())
            .collect();
        let selector = OverrideSelector::new(cwd, matchers);
        Self {
            config,
            cli,
            selector,
            base: OnceLock::new(),
            variants: Mutex::new(HashMap::new()),
        }
    }

    pub fn config(&self) -> &Config {
        &self.config
    }

    /// Returns the shared resolution for `path`; `None` means stdin.
    #[must_use]
    pub fn resolve(&self, path: Option<&Path>) -> Arc<ResolvedConfig> {
        let mask = match path {
            Some(path) if !self.selector.is_empty() => self.selector.select(path),
            _ => 0,
        };
        if mask == 0 {
            return Arc::clone(self.base.get_or_init(|| Arc::new(self.build(0))));
        }
        // The map lock is held only to fetch the slot; the build runs outside it.
        //
        // A poisoned lock is recovered on purpose (an exception to "poisoning is fatal"):
        // the critical section is a single `entry(mask).or_default()`, which cannot leave
        // the map half-updated, and a panic in one worker must not take every other file
        // down with it. `a_poisoned_cache_lock_does_not_break_resolution` pins this.
        let slot = {
            let mut variants = self.variants.lock().unwrap_or_else(PoisonError::into_inner);
            Arc::clone(variants.entry(mask).or_default())
        };
        Arc::clone(slot.get_or_init(|| Arc::new(self.build(mask))))
    }

    fn build(&self, mask: u64) -> ResolvedConfig {
        let config = &self.config;
        let mut rules = config.rules.clone();
        let mut null_rules = config.null_rules.clone();
        let mut reference_files = config.reference_files.clone();
        let mut options = config.lint.clone();
        options.language.clone_from(&config.language_options);
        let mut default_severity = config.default_severity;

        for (index, entry) in config.overrides.iter().enumerate() {
            if (mask >> index) & 1 == 0 {
                continue;
            }
            for (name, setting) in &entry.rules {
                match setting {
                    Some(setting) => {
                        rules.insert(name.clone(), setting.clone());
                    }
                    None => {
                        rules.remove(name);
                        null_rules.insert(name.clone());
                    }
                }
            }
            if let Some(language) = &entry.language_options {
                options.language.clone_from(language);
            }
            if let Some(files) = &entry.reference_files {
                reference_files.clone_from(files);
            }
            if entry.default_severity.is_some() {
                default_severity = entry.default_severity;
            }
            entry.lint.apply(&mut options);
        }
        self.cli.apply(&mut options);

        // Stylelint reads defaultSeverity from the merged config of the file; a rule and a
        // disable report without a severity of their own take it.
        let default_severity = default_severity.unwrap_or_default();
        for setting in rules.values_mut() {
            if setting.severity.is_none() {
                setting.severity = Some(default_severity);
            }
        }
        for setting in [
            &mut options.report_needless_disables,
            &mut options.report_invalid_scope_disables,
            &mut options.report_descriptionless_disables,
            &mut options.report_unscoped_disables,
        ]
        .into_iter()
        .flatten()
        {
            if setting.severity.is_none() {
                setting.severity = Some(default_severity);
            }
        }

        let disable_scope = disable_scope(&rules, &null_rules);
        let cache_key = format!(
            "{}|{}|{}|{}|{}|{}|{}|{:?}|{:?}|{:?}|{:?}|{:?}",
            config.cache_key(),
            config.base_dir().display(),
            mask,
            options.ignore_disables,
            options.quiet,
            options.fix,
            options.compute_edit_info,
            options.configuration_comment,
            options.report_needless_disables,
            options.report_invalid_scope_disables,
            options.report_descriptionless_disables,
            options.report_unscoped_disables,
        );
        ResolvedConfig {
            rules,
            options,
            reference_files,
            disable_scope,
            cache_key,
            rule_set: OnceLock::new(),
        }
    }
}

/// Stylelint reads `Object.keys(config.rules)`: a rule set to `null` is still a key, so a
/// disable comment for it is in scope even though the rule does not run.
fn disable_scope(rules: &RuleSettings, null_rules: &BTreeSet<String>) -> DisableScope {
    let enabled: HashSet<String> = rules.keys().chain(null_rules).cloned().collect();
    let report_disables: HashSet<String> = rules
        .iter()
        .filter(|(_, setting)| setting.meta.report_disables)
        .map(|(name, _)| name.clone())
        .collect();
    DisableScope::new(enabled, report_disables)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::diagnostic::Severity;

    fn store(config: serde_json::Value, cli: LintPatch) -> ConfigStore {
        let (config, issues) = Config::from_json_for_tests(config);
        let errors: Vec<String> = issues
            .iter()
            .filter(|i| i.is_error())
            .map(ToString::to_string)
            .collect();
        assert!(errors.is_empty(), "{errors:?}");
        ConfigStore::new(config, cli)
    }

    fn file(name: &str) -> PathBuf {
        load::current_dir().join(name)
    }

    fn scss_override_config() -> serde_json::Value {
        json!({
            "rules": { "length-zero-no-unit": true, "block-no-empty": true },
            "overrides": [{
                "files": ["*.scss"],
                "rules": { "length-zero-no-unit": null, "max-nesting-depth": [2] }
            }]
        })
    }

    // ---- defaultSeverity --------------------------------------------------------------

    fn rule_severity(resolved: &ResolvedConfig, rule: &str) -> Option<Severity> {
        resolved.rules[rule].severity
    }

    #[test]
    fn rules_take_the_default_severity_of_the_config_that_applies_to_the_file() {
        let store = store(
            json!({
                "defaultSeverity": "warning",
                "rules": {
                    "block-no-empty": true,
                    "length-zero-no-unit": [true, { "severity": "warning" }]
                },
                "overrides": [{ "files": ["*.scss"], "defaultSeverity": "error" }]
            }),
            LintPatch::default(),
        );
        let css = store.resolve(Some(&file("a.css")));
        assert_eq!(
            rule_severity(&css, "block-no-empty"),
            Some(Severity::Warning)
        );
        let scss = store.resolve(Some(&file("a.scss")));
        assert_eq!(
            rule_severity(&scss, "block-no-empty"),
            Some(Severity::Error)
        );
        assert_eq!(
            rule_severity(&scss, "length-zero-no-unit"),
            Some(Severity::Warning)
        );
    }

    #[test]
    fn the_last_matching_override_that_sets_a_default_severity_wins() {
        let with_second = |second: serde_json::Value| {
            store(
                json!({
                    "rules": { "block-no-empty": true },
                    "overrides": [
                        { "files": ["*.css"], "defaultSeverity": "warning" },
                        second
                    ]
                }),
                LintPatch::default(),
            )
        };

        // An override that does not set the key leaves the earlier one in place.
        let kept =
            with_second(json!({ "files": ["*.css"], "rules": { "length-zero-no-unit": true } }));
        let resolved = kept.resolve(Some(&file("a.css")));
        assert_eq!(
            rule_severity(&resolved, "block-no-empty"),
            Some(Severity::Warning)
        );
        assert_eq!(
            rule_severity(&resolved, "length-zero-no-unit"),
            Some(Severity::Warning)
        );

        let replaced = with_second(json!({ "files": ["*.css"], "defaultSeverity": "error" }));
        let resolved = replaced.resolve(Some(&file("a.css")));
        assert_eq!(
            rule_severity(&resolved, "block-no-empty"),
            Some(Severity::Error)
        );
    }

    #[test]
    fn without_a_default_severity_rules_are_errors() {
        let store = store(
            json!({ "rules": { "block-no-empty": true } }),
            LintPatch::default(),
        );
        let resolved = store.resolve(None);
        assert_eq!(
            rule_severity(&resolved, "block-no-empty"),
            Some(Severity::Error)
        );
    }

    #[test]
    fn report_disables_take_the_default_severity_of_the_override() {
        let store = store(
            json!({
                "reportNeedlessDisables": true,
                "overrides": [{ "files": ["*.scss"], "defaultSeverity": "warning" }]
            }),
            LintPatch::default(),
        );
        let scss = store.resolve(Some(&file("a.scss")));
        let severity = scss
            .options
            .report_needless_disables
            .as_ref()
            .map(|setting| setting.severity());
        assert_eq!(severity, Some(Severity::Warning));
    }

    // ---- caching ----------------------------------------------------------------------

    #[test]
    fn files_with_the_same_overrides_share_one_resolution() {
        let store = store(scss_override_config(), LintPatch::default());
        let a = store.resolve(Some(&file("a.scss")));
        let b = store.resolve(Some(&file("src/b.scss")));
        assert!(Arc::ptr_eq(&a, &b));

        let css_1 = store.resolve(Some(&file("a.css")));
        let css_2 = store.resolve(Some(&file("b.css")));
        let stdin = store.resolve(None);
        assert!(Arc::ptr_eq(&css_1, &css_2));
        assert!(Arc::ptr_eq(&css_1, &stdin));
        assert!(!Arc::ptr_eq(&a, &css_1));
    }

    #[test]
    fn relative_paths_are_resolved_against_the_current_directory() {
        let store = store(scss_override_config(), LintPatch::default());
        let relative = store.resolve(Some(Path::new("styles/a.scss")));
        let absolute = store.resolve(Some(&file("styles/a.scss")));
        assert!(Arc::ptr_eq(&relative, &absolute));
    }

    #[test]
    fn relative_paths_are_resolved_against_the_given_cwd() {
        let project = load::current_dir().join("project");
        let build = |cwd: PathBuf| {
            let (config, issues) = Config::from_json(
                json!({
                    "rules": { "block-no-empty": true },
                    "overrides": [{
                        "files": "src/**",
                        "rules": { "max-nesting-depth": [2] }
                    }]
                }),
                &project,
            )
            .expect("object");
            assert!(issues.iter().all(|issue| !issue.is_error()));
            ConfigStore::with_cwd(config, LintPatch::default(), cwd)
        };

        let inside = build(project.clone());
        let resolved = inside.resolve(Some(Path::new("src/a.css")));
        assert!(resolved.rules.contains_key("max-nesting-depth"));

        let elsewhere = build(project.join("elsewhere"));
        let resolved = elsewhere.resolve(Some(Path::new("src/a.css")));
        assert!(!resolved.rules.contains_key("max-nesting-depth"));
    }

    #[test]
    fn concurrent_resolves_of_one_combination_share_one_resolution() {
        let store = store(scss_override_config(), LintPatch::default());
        let path = file("a.scss");
        let resolved: Vec<Arc<ResolvedConfig>> = std::thread::scope(|scope| {
            let handles: Vec<_> =
                std::iter::repeat_with(|| scope.spawn(|| store.resolve(Some(&path))))
                    .take(8)
                    .collect();
            handles
                .into_iter()
                .map(|handle| handle.join().expect("worker panicked"))
                .collect()
        });
        assert!(resolved.iter().all(|r| Arc::ptr_eq(r, &resolved[0])));
    }

    #[test]
    fn a_poisoned_cache_lock_does_not_break_resolution() {
        let store = store(scss_override_config(), LintPatch::default());
        let outcome = std::thread::scope(|scope| {
            scope
                .spawn(|| {
                    let _guard = store.variants.lock().unwrap();
                    panic!("poison the cache lock");
                })
                .join()
        });
        assert!(outcome.is_err());
        assert!(store.variants.is_poisoned());
        let scss = store.resolve(Some(&file("a.scss")));
        assert!(scss.rules.contains_key("max-nesting-depth"));
    }

    // ---- merging ----------------------------------------------------------------------

    #[test]
    fn matching_override_gets_its_own_resolution() {
        let store = store(scss_override_config(), LintPatch::default());
        let scss = store.resolve(Some(&file("a.scss")));
        assert!(!scss.rules.contains_key("length-zero-no-unit"));
        assert!(scss.rules.contains_key("max-nesting-depth"));
        assert!(scss.rules.contains_key("block-no-empty"));
        let css = store.resolve(Some(&file("a.css")));
        assert!(css.rules.contains_key("length-zero-no-unit"));
        assert!(!css.rules.contains_key("max-nesting-depth"));
    }

    #[test]
    fn later_overrides_win_and_resolution_is_per_combination() {
        let store = store(
            json!({
                "rules": { "max-nesting-depth": [5] },
                "overrides": [
                    { "files": "*.scss", "rules": { "max-nesting-depth": [3] } },
                    { "files": "legacy/**", "rules": { "max-nesting-depth": [1] } }
                ]
            }),
            LintPatch::default(),
        );
        let depth = |name: &str| {
            store.resolve(Some(&file(name))).rules["max-nesting-depth"]
                .primary
                .clone()
        };
        assert_eq!(depth("a.css"), json!(5));
        assert_eq!(depth("a.scss"), json!(3));
        assert_eq!(depth("legacy/a.css"), json!(1));
        assert_eq!(depth("legacy/a.scss"), json!(1));
    }

    #[test]
    fn cli_beats_override_beats_config_beats_default() {
        let default = LintOptions::default().ignore_disables;

        let none = store(json!({}), LintPatch::default());
        assert_eq!(none.resolve(None).options.ignore_disables, default);

        let config = store(json!({ "ignoreDisables": !default }), LintPatch::default());
        assert_eq!(config.resolve(None).options.ignore_disables, !default);

        let with_override = store(
            json!({
                "ignoreDisables": true,
                "overrides": [{ "files": "*.scss", "ignoreDisables": false }]
            }),
            LintPatch::default(),
        );
        assert!(
            with_override
                .resolve(Some(&file("a.css")))
                .options
                .ignore_disables
        );
        assert!(
            !with_override
                .resolve(Some(&file("a.scss")))
                .options
                .ignore_disables
        );

        let cli = LintPatch {
            ignore_disables: Some(true),
            ..LintPatch::default()
        };
        let cli_wins = store(
            json!({ "ignoreDisables": false, "overrides": [{ "files": "*.scss", "ignoreDisables": false }] }),
            cli,
        );
        assert!(
            cli_wins
                .resolve(Some(&file("a.scss")))
                .options
                .ignore_disables
        );
    }

    #[test]
    fn report_settings_come_from_config() {
        let store = store(
            json!({
                "reportNeedlessDisables": true,
                "overrides": [{ "files": "*.scss", "reportNeedlessDisables": false }]
            }),
            LintPatch::default(),
        );
        let css = store.resolve(Some(&file("a.css")));
        assert!(
            css.options
                .report_needless_disables
                .as_ref()
                .is_some_and(|s| s.enabled)
        );
        let scss = store.resolve(Some(&file("a.scss")));
        assert!(
            scss.options
                .report_needless_disables
                .as_ref()
                .is_some_and(|s| !s.enabled)
        );
    }

    // Delete together with `reference_files` if the field is removed.
    #[test]
    fn reference_files_follow_overrides() {
        let store = store(
            json!({
                "referenceFiles": ["base.scss"],
                "overrides": [{ "files": "*.scss", "referenceFiles": "over.scss" }]
            }),
            LintPatch::default(),
        );
        assert_eq!(
            store.resolve(Some(&file("a.css"))).reference_files,
            vec![file("base.scss")]
        );
        assert_eq!(
            store.resolve(Some(&file("a.scss"))).reference_files,
            vec![file("over.scss")]
        );
    }

    // ---- disable scope ----------------------------------------------------------------

    #[test]
    fn collects_configured_and_report_disables_rules() {
        let store = store(
            json!({ "rules": {
                "length-zero-no-unit": [true, { "reportDisables": true }],
                "block-no-empty": true,
                "no-empty-source": null
            }}),
            LintPatch::default(),
        );
        let resolved = store.resolve(None);
        assert!(resolved.disable_scope.is_enabled("length-zero-no-unit"));
        assert!(resolved.disable_scope.is_enabled("block-no-empty"));
        // A rule set to `null` does not run but is still a key of `config.rules`.
        assert!(resolved.disable_scope.is_enabled("no-empty-source"));
        assert!(
            resolved
                .disable_scope
                .reports_disables("length-zero-no-unit")
        );
        assert!(!resolved.disable_scope.reports_disables("block-no-empty"));
    }

    #[test]
    fn disable_scope_reflects_the_rules_after_overrides() {
        let store = store(scss_override_config(), LintPatch::default());
        let css = store.resolve(Some(&file("a.css")));
        let scss = store.resolve(Some(&file("a.scss")));
        assert!(css.disable_scope.is_enabled("length-zero-no-unit"));
        assert!(!scss.rules.contains_key("length-zero-no-unit"));
        assert!(scss.disable_scope.is_enabled("length-zero-no-unit"));
        assert!(scss.disable_scope.is_enabled("max-nesting-depth"));
        assert!(!css.disable_scope.is_enabled("max-nesting-depth"));
    }

    // ---- rule set ---------------------------------------------------------------------

    #[test]
    fn rule_set_is_shared_by_all_callers() {
        let store = store(
            json!({ "rules": { "block-no-empty": true } }),
            LintPatch::default(),
        );
        let resolved = store.resolve(None);
        let again = store.resolve(None);
        assert!(std::ptr::eq(resolved.rule_set(), again.rule_set()));
    }

    #[test]
    fn rule_set_is_one_instance_even_under_contention() {
        let store = store(
            json!({ "rules": { "block-no-empty": true } }),
            LintPatch::default(),
        );
        let resolved = store.resolve(None);
        let addresses: Vec<usize> = std::thread::scope(|scope| {
            let handles: Vec<_> = std::iter::repeat_with(|| {
                scope.spawn(|| std::ptr::from_ref(resolved.rule_set()) as usize)
            })
            .take(8)
            .collect();
            handles
                .into_iter()
                .map(|handle| handle.join().expect("worker panicked"))
                .collect()
        });
        assert!(addresses.iter().all(|address| *address == addresses[0]));
    }

    // ---- accessors --------------------------------------------------------------------

    #[test]
    fn config_is_reachable_for_callers_that_need_ignore_files() {
        let store = store(json!({ "ignoreFiles": ["dist/**"] }), LintPatch::default());
        assert_eq!(store.config().ignore_files(), ["dist/**"]);
        assert!(store.config().base_dir().is_absolute());
    }

    #[test]
    fn debug_output_does_not_require_debug_on_the_engine_types() {
        let store = store(
            json!({ "rules": { "block-no-empty": true } }),
            LintPatch::default(),
        );
        assert!(format!("{store:?}").starts_with("ConfigStore {"));
        assert!(format!("{:?}", store.resolve(None)).starts_with("ResolvedConfig {"));
    }
}
