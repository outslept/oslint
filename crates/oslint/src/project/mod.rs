//! The parts of a lint run shared by the command line and the Node API.
//!
//! Loading configs, finding the config for a file, ignore handling, linting one text and
//! writing fixes back all live here: `file_kind` maps paths to syntaxes, `walk` expands
//! inputs, `pass`/`execute` run the configured rules, `fix` applies fixes,
//! `runner` lints a file (including embedded `<style>` sections), and `run` is the shared
//! lint-run service over those primitives for the CLI and Node API. Printing, exit codes
//! and the shape of the results belong to the callers.

mod execute;
pub mod file_kind;
pub(crate) mod fix;
pub(crate) mod pass;
mod run;
pub mod runner;
pub mod walk;

pub use self::run::{
    Formatter, MaxWarningsExceeded, RunCache, RunConfig, RunConfigIssue, RunFile, RunIgnores,
    RunInput, RunOutput, RunOverrides, RunRequest, UnknownFormatter, run,
};

use self::{
    file_kind::FileKind,
    runner::{FixMode, RunOptions, edit_infos as compute_edit_infos, lint_file_text_with_path},
    walk::{Gitignore, WalkError, default_ignored, ignore_matcher, ignored_by, resolve_files},
};
use std::{
    collections::HashMap,
    error::Error,
    fmt::{self, Display},
    fs, io,
    path::{Component, Path, PathBuf},
    time::UNIX_EPOCH,
};

use rayon::prelude::*;
use serde_json::Value;

use crate::{
    Syntax,
    config::{Config, ConfigStore},
    diagnostic::{EditInfo, Issue, StylelintWarning},
    lint::{DisableReportSetting, LintPatch},
};

/// The rule name of the warning that reports a syntax error.
const PARSE_ERROR_RULE: &str = "CssSyntaxError";

/// Characters PostCSS treats as a byte order mark when they lead the text.
const BOM_CHARS: [char; 2] = ['\u{feff}', '\u{fffe}'];

/// A failure that ends the run. The caller decides how to present it.
#[derive(Debug)]
pub enum ProjectError {
    /// Bad arguments (for example, a glob that matches nothing).
    Usage(String),
    /// A runtime failure (I/O and the like).
    Failure(String),
    /// A configuration that is missing or cannot be loaded.
    Config(String),
}

impl ProjectError {
    fn failure(error: impl Display) -> Self {
        Self::Failure(error.to_string())
    }

    fn config(error: impl Display) -> Self {
        Self::Config(error.to_string())
    }

    fn io(path: &Path, error: io::Error) -> Self {
        Self::Failure(format!("{}: {error}", path.display()))
    }

    /// No config file applies to `subject`, and discovery has nothing to fall back to.
    ///
    /// The wording follows Stylelint's `No configuration provided for <path>`. Whether
    /// Stylelint prints the file or the search directory is unverified; this is the
    /// single place to change if it turns out to be the latter.
    fn no_config(subject: &Path) -> Self {
        Self::Config(format!(
            "No configuration provided for {}",
            subject.display()
        ))
    }
}

impl Display for ProjectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (Self::Usage(message) | Self::Failure(message) | Self::Config(message)) = self;
        f.write_str(message)
    }
}

impl Error for ProjectError {}

impl From<WalkError> for ProjectError {
    fn from(error: WalkError) -> Self {
        match error {
            WalkError::Usage(message) => Self::Usage(message),
            WalkError::Failed(message) => Self::Failure(message),
        }
    }
}

/// Resolves `path` against `cwd` and removes `.`/`..` components.
pub fn absolute(cwd: &Path, path: &Path) -> PathBuf {
    walk::absolute(cwd, path)
}

/// Source text as the linter sees it: valid UTF-8 without a leading byte order mark.
///
/// This mirrors what Stylelint does before parsing: Node decodes the file as UTF-8,
/// replacing invalid sequences with U+FFFD instead of failing, and PostCSS drops one
/// leading BOM so that offsets and columns are counted without it.
///
/// Decoding is lossy by design, so writing the text back could destroy the original
/// bytes. [`SourceText::is_lossy`] lets callers refuse to do that.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceText {
    text: String,
    bom: Option<char>,
    lossy: bool,
}

impl SourceText {
    /// Decodes `bytes`, replacing invalid UTF-8 with U+FFFD and stripping one leading BOM.
    ///
    /// Never fails: input that is not text (a binary file, UTF-16) simply produces text
    /// that the syntax check will reject for that one file.
    #[must_use]
    pub fn from_bytes(bytes: Vec<u8>) -> Self {
        let (mut text, lossy) = match String::from_utf8(bytes) {
            // Fast path: valid UTF-8 is reused without copying.
            Ok(text) => (text, false),
            Err(error) => (String::from_utf8_lossy(error.as_bytes()).into_owned(), true),
        };
        let bom = text.chars().next().filter(|c| BOM_CHARS.contains(c));
        if let Some(bom) = bom {
            text.drain(..bom.len_utf8());
        }
        Self { text, bom, lossy }
    }

    /// Reads and decodes the file at `path`.
    ///
    /// # Errors
    ///
    /// Returns the underlying I/O error. Invalid UTF-8 is not an error.
    pub fn read(path: &Path) -> io::Result<Self> {
        fs::read(path).map(Self::from_bytes)
    }

    /// The text without its BOM. All offsets and positions refer to this text.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Whether the input started with a BOM.
    #[must_use]
    pub fn has_bom(&self) -> bool {
        self.bom.is_some()
    }

    /// Whether invalid UTF-8 was replaced while decoding.
    #[must_use]
    pub fn is_lossy(&self) -> bool {
        self.lossy
    }

    /// `text` with the original BOM put back, ready to be written out.
    #[must_use]
    pub fn restore_bom(&self, text: &str) -> String {
        match self.bom {
            Some(bom) => {
                let mut out = String::with_capacity(bom.len_utf8() + text.len());
                out.push(bom);
                out.push_str(text);
                out
            }
            None => text.to_owned(),
        }
    }
}

/// Options given on the command line or through the API that beat the config file.
///
/// As in Stylelint's `augmentConfig` (`addOptions`), a flag is applied only when it is true:
/// `None` and `Some(false)` leave the config's value alone, and `Some(true)` for a
/// `report*Disables` flag replaces that setting of the config as a whole.
#[derive(Clone, Copy, Debug, Default)]
pub struct LintFlags {
    pub ignore_disables: Option<bool>,
    pub report_needless_disables: Option<bool>,
    pub report_invalid_scope_disables: Option<bool>,
    pub report_descriptionless_disables: Option<bool>,
    pub report_unscoped_disables: Option<bool>,
    pub compute_edit_info: Option<bool>,
}

impl LintFlags {
    pub fn patch(self) -> LintPatch {
        let truthy = |flag: Option<bool>| flag.filter(|&on| on);
        let report = |flag: Option<bool>| {
            truthy(flag).map(|_| DisableReportSetting {
                enabled: true,
                ..DisableReportSetting::default()
            })
        };
        LintPatch {
            ignore_disables: truthy(self.ignore_disables),
            report_needless_disables: report(self.report_needless_disables),
            report_invalid_scope_disables: report(self.report_invalid_scope_disables),
            report_descriptionless_disables: report(self.report_descriptionless_disables),
            report_unscoped_disables: report(self.report_unscoped_disables),
            compute_edit_info: truthy(self.compute_edit_info),
            ..LintPatch::default()
        }
    }
}

/// A config store together with the ignore matcher built from its `ignoreFiles`.
pub struct LoadedConfig {
    store: ConfigStore,
    ignores: Gitignore,
    issues: Vec<Issue>,
    path: Option<PathBuf>,
}

impl LoadedConfig {
    /// Stable key of the effective configuration for `path`, used by the file cache.
    #[must_use]
    pub fn cache_key(&self, path: &Path) -> String {
        self.store.resolve(Some(path)).cache_key().to_owned()
    }

    /// The configuration of this loaded config (for global options and `--print-config`).
    #[must_use]
    pub fn config(&self) -> &Config {
        self.store.config()
    }

    /// The standard preset.
    ///
    /// Config discovery never falls back to this: a run without a config is an error,
    /// as in Stylelint. It exists for callers that opt in explicitly.
    pub fn standard(patch: LintPatch) -> Self {
        Self {
            store: ConfigStore::new(Config::standard(), patch),
            ignores: Gitignore::empty(),
            issues: Vec::new(),
            path: None,
        }
    }

    pub fn from_file(path: &Path, patch: LintPatch) -> Result<Self, ProjectError> {
        Self::from_file_with_basedir(path, None, patch)
    }

    pub fn from_file_with_basedir(
        path: &Path,
        basedir: Option<&Path>,
        patch: LintPatch,
    ) -> Result<Self, ProjectError> {
        let (config, issues) = Config::from_file_with_basedir(path, basedir)
            .map_err(|error| ProjectError::config(format!("{}: {error}", path.display())))?;
        Self::from_config(config, Some(path.to_path_buf()), issues, patch)
    }

    /// An inline config object. `base_dir` anchors `ignoreFiles` and `overrides[].files`.
    pub fn from_json(
        value: Value,
        base_dir: &Path,
        patch: LintPatch,
    ) -> Result<Self, ProjectError> {
        let (config, issues) = Config::from_json(value, base_dir).map_err(ProjectError::config)?;
        Self::from_config(config, None, issues, patch)
    }

    pub(crate) fn from_config(
        config: Config,
        path: Option<PathBuf>,
        issues: Vec<Issue>,
        patch: LintPatch,
    ) -> Result<Self, ProjectError> {
        let ignores = ignore_matcher(config.base_dir(), &[], config.ignore_files())
            .map_err(ProjectError::config)?;
        Ok(Self {
            store: ConfigStore::new(config, patch),
            ignores,
            issues,
            path,
        })
    }

    /// The file this config was read from; `None` for the preset and inline configs.
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// Problems found while loading. The caller decides which of them are fatal.
    pub fn issues(&self) -> &[Issue] {
        &self.issues
    }

    /// Every rule the config enables, in the base rules or in any override.
    pub fn rule_names(&self) -> impl Iterator<Item = &str> {
        self.store.config().rule_names()
    }

    /// Whether the config's own `ignoreFiles` exclude `path`.
    pub fn is_ignored(&self, path: &Path) -> bool {
        ignored_by(&self.ignores, path)
    }
}

/// Config file selection: an explicit file wins, then the nearest config above the
/// file's directory, then the one found from the working directory.
///
/// Only paths are resolved here; parsing happens once per path in [`ConfigPool`].
struct ConfigLookup {
    explicit: Option<PathBuf>,
    fallback: Option<PathBuf>,
    /// Directory -> config path. Filled for a whole chain of directories at once.
    cache: HashMap<PathBuf, Option<PathBuf>>,
}

impl ConfigLookup {
    fn new(explicit: Option<&Path>, cwd: &Path) -> Self {
        let explicit = explicit.map(|path| walk::absolute(cwd, path));
        let fallback = if explicit.is_some() {
            None
        } else {
            Config::find(cwd)
        };
        Self {
            explicit,
            fallback,
            cache: HashMap::new(),
        }
    }

    fn find(&mut self, directory: &Path) -> Option<PathBuf> {
        if let Some(path) = &self.explicit {
            return Some(path.clone());
        }
        if let Some(hit) = self.cache.get(directory) {
            return hit.clone();
        }
        let (found, stop) = match Config::find(directory) {
            Some(path) => {
                let stop = path.parent().map(Path::to_path_buf);
                (Some(path), stop)
            }
            None => (self.fallback.clone(), None),
        };
        // No config sits between `directory` and the config's own directory, so every
        // directory in that chain resolves to the same file.
        for dir in directory.ancestors() {
            self.cache.insert(dir.to_path_buf(), found.clone());
            if stop.as_deref() == Some(dir) {
                break;
            }
        }
        found
    }
}

/// Every distinct config of a run, loaded once and addressed by index.
pub struct ConfigPool {
    lookup: ConfigLookup,
    patch: LintPatch,
    config_basedir: Option<PathBuf>,
    configs: Vec<LoadedConfig>,
    index_of: HashMap<PathBuf, usize>,
}

impl ConfigPool {
    pub fn new(explicit: Option<&Path>, cwd: &Path, patch: LintPatch) -> Self {
        Self::with_config_basedir(explicit, cwd, patch, None)
    }

    pub fn with_config_basedir(
        explicit: Option<&Path>,
        cwd: &Path,
        patch: LintPatch,
        config_basedir: Option<&Path>,
    ) -> Self {
        Self {
            lookup: ConfigLookup::new(explicit, cwd),
            patch,
            config_basedir: config_basedir.map(Path::to_path_buf),
            configs: Vec::new(),
            index_of: HashMap::new(),
        }
    }

    /// The index of the config that applies to files in `directory`, loading it on first use.
    ///
    /// `subject` is the file being linted (or the working directory for anonymous
    /// stdin). It is only used to name the culprit in the error.
    ///
    /// # Errors
    ///
    /// [`ProjectError::Config`] when no config file applies, or when the one that does
    /// cannot be loaded.
    pub fn config_index(
        &mut self,
        directory: &Path,
        subject: &Path,
    ) -> Result<usize, ProjectError> {
        self.maybe_config_index(directory, subject)?
            .ok_or_else(|| ProjectError::no_config(subject))
    }

    /// Like [`Self::config_index`], but returns `None` when no config is found.
    pub fn maybe_config_index(
        &mut self,
        directory: &Path,
        _subject: &Path,
    ) -> Result<Option<usize>, ProjectError> {
        let Some(path) = self.lookup.find(directory) else {
            return Ok(None);
        };
        if let Some(&index) = self.index_of.get(&path) {
            return Ok(Some(index));
        }
        let loaded = LoadedConfig::from_file_with_basedir(
            &path,
            self.config_basedir.as_deref(),
            self.patch.clone(),
        )?;
        self.configs.push(loaded);
        let index = self.configs.len() - 1;
        self.index_of.insert(path, index);
        Ok(Some(index))
    }

    pub fn configs(&self) -> &[LoadedConfig] {
        &self.configs
    }
}

/// Run-wide ignores: `.stylelintignore` (or the given files), extra patterns and `node_modules`.
pub struct Ignores {
    matcher: Gitignore,
    default_ignores: bool,
}

impl Ignores {
    /// An empty `files` list means `.stylelintignore` in `cwd`.
    pub fn new(
        cwd: &Path,
        files: &[PathBuf],
        patterns: &[String],
        default_ignores: bool,
    ) -> Result<Self, ProjectError> {
        let default = [PathBuf::from(".stylelintignore")];
        let files = if files.is_empty() {
            &default[..]
        } else {
            files
        };
        let matcher = ignore_matcher(cwd, files, patterns).map_err(ProjectError::failure)?;
        Ok(Self {
            matcher,
            default_ignores,
        })
    }

    /// Expands files, directories and globs, dropping everything ignored.
    pub fn list_files(
        &self,
        paths: &[PathBuf],
        cwd: &Path,
        allow_empty_input: bool,
    ) -> Result<Vec<PathBuf>, ProjectError> {
        Ok(resolve_files(
            paths,
            cwd,
            &self.matcher,
            self.default_ignores,
            allow_empty_input,
        )?
        .into_iter()
        .collect())
    }

    /// Run-wide ignores only (`.stylelintignore`, patterns and default `node_modules`).
    pub fn ignores_path_only(&self, path: &Path) -> bool {
        (self.default_ignores && default_ignored(path)) || ignored_by(&self.matcher, path)
    }

    /// For input that did not come from a directory walk (stdin, `code`): run-wide ignores
    /// plus the config's own `ignoreFiles`.
    pub fn ignores_input(&self, path: &Path, config: &LoadedConfig) -> bool {
        self.ignores_path_only(path) || config.is_ignored(path)
    }
}

/// How one text is linted.
#[derive(Clone, Copy, Debug, Default)]
pub struct LintSettings {
    pub custom_syntax: Option<Syntax>,
    pub quiet: bool,
    pub fix: Option<FixMode>,
    pub compute_edit_info: bool,
}

/// A rule that ran on a text, as Stylelint lists it in `ruleMetadata`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunRule {
    /// The rule name.
    pub name: String,
    /// Whether Stylelint declares the rule `fixable`.
    pub fixable: bool,
    /// The `url` secondary option of the rule, which Stylelint puts on the warnings of that rule.
    pub url: Option<std::sync::Arc<str>>,
}

/// The custom `url` of the rule that reported a warning, like `customUrls` in Stylelint.
/// Only a rule that ran has one: the warnings of `CssSyntaxError` and of disable comments
/// never get a `url`.
#[must_use]
pub fn custom_url<'a>(rules: &'a [RunRule], rule: &str) -> Option<&'a str> {
    rules
        .iter()
        .find(|run| run.name == rule)
        .and_then(|run| run.url.as_deref())
}

/// The result of linting one text.
#[derive(Debug)]
pub struct Linted {
    pub warnings: Vec<StylelintWarning>,
    /// Parallel to `warnings`; empty unless edit info was requested and is meaningful.
    pub edit_infos: Vec<Option<EditInfo>>,
    /// The final text; `Some` only when fixing.
    pub fixed: Option<String>,
    pub autofixed: bool,
    /// Rules that applied at least one fix, with the number of applied fixes.
    pub fixed_rules: Vec<(String, usize)>,
    /// The rules that ran; empty when the text does not parse, as in Stylelint.
    pub rules: Vec<RunRule>,
    /// True for a clean result reused from the file cache.
    pub cached: bool,
}

impl Linted {
    /// The empty result Stylelint returns for a file that has not changed since the last run.
    #[must_use]
    pub fn cached() -> Self {
        Self {
            warnings: Vec::new(),
            edit_infos: Vec::new(),
            fixed: None,
            autofixed: false,
            fixed_rules: Vec::new(),
            rules: Vec::new(),
            cached: true,
        }
    }
}

/// Lints one text.
///
/// `source` must not start with a byte order mark: decode raw input with
/// [`SourceText`] first, so that columns and offsets are counted the way Stylelint does.
pub fn lint_source(
    source: &str,
    path: Option<&Path>,
    config: &LoadedConfig,
    settings: LintSettings,
) -> Linted {
    let kind = path.and_then(FileKind::from_path).unwrap_or(FileKind::Css);
    let resolved = config.store.resolve(path);
    let quiet = settings.quiet || resolved.options.quiet;
    let fix = settings
        .fix
        .or_else(|| resolved.options.fix.then_some(FixMode::Strict));
    let compute_edit_info = settings.compute_edit_info || resolved.options.compute_edit_info;
    let run = RunOptions { quiet, fix };
    let outcome =
        lint_file_text_with_path(source, kind, settings.custom_syntax, &resolved, run, path);
    let warnings = outcome.warnings;
    let fixed_rules = if fix.is_some() {
        outcome.fixed_rules
    } else {
        Vec::new()
    };
    let rules = if warnings.iter().any(|w| w.rule == PARSE_ERROR_RULE) {
        Vec::new()
    } else {
        resolved
            .rule_set()
            .names()
            .map(|name| RunRule {
                name: name.to_owned(),
                fixable: crate::rules::RuleSet::fixable_in_stylelint(name),
                url: resolved.custom_url(name),
            })
            .collect()
    };
    // After fixing, warning positions describe the new text, so edit info (which is
    // relative to `source`) is only meaningful without a fix. A syntax error has none.
    let wants_edit_info =
        compute_edit_info && fix.is_none() && !warnings.iter().any(|w| w.rule == PARSE_ERROR_RULE);
    let edit_infos = if wants_edit_info {
        compute_edit_infos(source, &warnings)
    } else {
        Vec::new()
    };
    Linted {
        rules,
        fixed_rules,
        autofixed: outcome
            .fixed
            .as_deref()
            .is_some_and(|fixed| fixed != source),
        fixed: outcome.fixed,
        warnings,
        edit_infos,
        cached: false,
    }
}

/// Reads and lints one file, writing the fixed text back when something was fixed.
/// `None` means the config's `ignoreFiles` exclude the file.
///
/// A file that is not valid UTF-8 is linted as decoded text (invalid bytes become
/// U+FFFD) but is never rewritten: saving the fixed text would replace the original
/// bytes with replacement characters. In that case `autofixed` is reported as `false`.
/// Stylelint writes the file regardless; this is a deliberate divergence.
///
/// # Errors
///
/// [`ProjectError::Failure`] when the file cannot be read or written.
pub fn lint_file(
    path: &Path,
    config: &LoadedConfig,
    settings: LintSettings,
) -> Result<Option<Linted>, ProjectError> {
    if config.is_ignored(path) {
        return Ok(None);
    }
    let source = SourceText::read(path).map_err(|error| ProjectError::io(path, error))?;
    let mut linted = lint_source(source.text(), Some(path), config, settings);
    if let Some(fixed) = &linted.fixed
        && linted.autofixed
    {
        if source.is_lossy() {
            linted.autofixed = false;
        } else {
            fs::write(path, source.restore_bom(fixed))
                .map_err(|error| ProjectError::io(path, error))?;
        }
    }
    Ok(Some(linted))
}

/// Lints files in parallel. Each input is a path plus the index of its config in `configs`.
/// The result is in input order.
pub fn lint_files(
    inputs: &[(PathBuf, usize)],
    configs: &[LoadedConfig],
    settings: LintSettings,
) -> Result<Vec<Option<Linted>>, ProjectError> {
    inputs
        .par_iter()
        .map(|(path, index)| lint_file(path, &configs[*index], settings))
        .collect()
}

/// Lints files in input order, reusing clean results recorded in `cache` and updating the
/// cache file at the end. With `use_cache` false the cache file is removed instead.
pub fn lint_files_cached(
    inputs: &[(PathBuf, usize)],
    configs: &[LoadedConfig],
    settings: LintSettings,
    cache: &mut FileCache,
    use_cache: bool,
) -> Result<Vec<Option<Linted>>, ProjectError> {
    if !use_cache {
        cache.destroy();
        return lint_files(inputs, configs, settings);
    }
    let mut cached_state: Vec<bool> = Vec::with_capacity(inputs.len());
    let mut lint_inputs: Vec<(PathBuf, usize)> = Vec::new();
    for (path, config_index) in inputs {
        let ignored = configs[*config_index].is_ignored(path);
        let config_key = format!("{}|{settings:?}", configs[*config_index].cache_key(path));
        let changed = !ignored && cache.has_file_changed(path, &config_key);
        cached_state.push(!changed && !ignored);
        if changed || ignored {
            lint_inputs.push((path.clone(), *config_index));
        }
    }
    let linted = lint_files(&lint_inputs, configs, settings)?;
    let mut linted_iter = linted.into_iter();
    let mut results = Vec::with_capacity(inputs.len());
    for (index, input) in inputs.iter().enumerate() {
        if cached_state[index] {
            results.push(Some(Linted::cached()));
            continue;
        }
        let result = linted_iter.next().unwrap_or(None);
        match &result {
            // Stylelint leaves the entry of an ignored file alone and keeps a clean one.
            Some(linted) if linted.warnings.is_empty() => {}
            Some(_) => cache.remove_entry(&input.0),
            None => {}
        }
        results.push(result);
    }
    cache.reconcile();
    Ok(results)
}

/// The subset of `FileCache` state persisted between runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CacheStrategy {
    Metadata,
    Content,
}

/// Stylelint's `.stylelintcache` file store: absolute path -> 10-character base64url
/// SHA-256 hash of the config hash plus file metadata or content.
#[derive(Debug)]
pub struct FileCache {
    cache_file: PathBuf,
    strategy: CacheStrategy,
    hashes: Vec<(String, String)>,
    loaded: bool,
    hash_of_config: Option<String>,
}

impl FileCache {
    /// Creates a cache for `cwd`; `cache_location` is a file or directory path relative
    /// to `cwd` (or absolute). Validates `cache_strategy` like Stylelint's `FileCache`.
    ///
    /// # Errors
    ///
    /// A message when `cache_strategy` is neither `"metadata"` nor `"content"`.
    pub fn new(
        cache_location: Option<&str>,
        cache_strategy: &str,
        cwd: &Path,
    ) -> Result<Self, String> {
        let strategy = match cache_strategy {
            "metadata" => CacheStrategy::Metadata,
            "content" => CacheStrategy::Content,
            other => {
                return Err(format!(
                    "\"{other}\" cache strategy is unsupported. Specify either \"metadata\" or \"content\""
                ));
            }
        };
        let default_name = format!(".stylelintcache_{}", short_hash(&cwd.to_string_lossy()));
        let location = cache_location.unwrap_or("./.stylelintcache");
        let looks_like_dir = location.ends_with(std::path::MAIN_SEPARATOR);
        let raw_path = Path::new(location);
        let resolved = if raw_path.is_absolute() {
            normalize_path(raw_path)
        } else {
            normalize_path(&cwd.join(raw_path))
        };
        let cache_file = if looks_like_dir || resolved.is_dir() {
            resolved.join(default_name)
        } else {
            resolved
        };
        Ok(Self {
            cache_file,
            strategy,
            hashes: Vec::new(),
            loaded: false,
            hash_of_config: None,
        })
    }

    /// Loads the cache file on first use; corrupt, missing or old-format files are empty.
    fn load(&mut self) {
        if self.loaded {
            return;
        }
        self.loaded = true;
        let Ok(text) = fs::read_to_string(&self.cache_file) else {
            return;
        };
        let Ok(serde_json::Value::Object(map)) = serde_json::from_str::<serde_json::Value>(&text)
        else {
            return;
        };
        for (key, value) in map {
            let Some(value) = value.as_str() else {
                self.hashes.clear();
                return;
            };
            self.hashes.push((key, value.to_owned()));
        }
    }

    /// Returns whether `path` changed since the previous run, updating its entry.
    pub fn has_file_changed(&mut self, path: &Path, config_key: &str) -> bool {
        self.load();
        let config_hash = self
            .hash_of_config
            .get_or_insert_with(|| {
                short_hash(&format!(
                    "{}_{}",
                    crate::STYLELINT_PARITY_VERSION,
                    config_key
                ))
            })
            .clone();
        let content = match self.strategy {
            CacheStrategy::Content => fs::read(path)
                .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
                .unwrap_or_default(),
            CacheStrategy::Metadata => fs::metadata(path).map_or_else(
                |_| String::new(),
                |metadata| {
                    let mtime = metadata
                        .modified()
                        .ok()
                        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                        .map_or(0.0, |duration| duration.as_secs_f64() * 1000.0);
                    format!("{mtime}:{}", metadata.len())
                },
            ),
        };
        let hash = short_hash(&format!("{config_hash}_{content}"));
        let key = path.to_string_lossy().into_owned();
        let changed = self
            .hashes
            .iter()
            .find(|(cached, _)| *cached == key)
            .is_none_or(|(_, cached)| *cached != hash);
        if let Some((_, entry)) = self.hashes.iter_mut().find(|(cached, _)| *cached == key) {
            *entry = hash;
        } else {
            self.hashes.push((key, hash));
        }
        changed
    }

    /// Drops the entry for `path`.
    pub fn remove_entry(&mut self, path: &Path) {
        self.load();
        let key = path.to_string_lossy();
        self.hashes
            .retain(|(cached, _)| cached.as_str() != key.as_ref());
    }

    /// Removes entries for deleted files and writes the cache file.
    pub fn reconcile(&mut self) {
        self.load();
        self.hashes.retain(|(path, _)| Path::new(path).exists());
        if let Some(parent) = self.cache_file.parent()
            && !parent.as_os_str().is_empty()
        {
            let _ = fs::create_dir_all(parent);
        }
        let mut map = serde_json::Map::new();
        for (path, hash) in &self.hashes {
            map.insert(path.clone(), serde_json::Value::String(hash.clone()));
        }
        if let Ok(text) = serde_json::to_string(&serde_json::Value::Object(map)) {
            let _ = fs::write(&self.cache_file, text);
        }
    }

    /// Forgets all hashes and deletes the cache file.
    pub fn destroy(&mut self) {
        self.hashes.clear();
        self.loaded = true;
        let _ = fs::remove_file(&self.cache_file);
    }
}

fn normalize_path(path: &Path) -> PathBuf {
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

/// SHA-256 of `input` encoded as unpadded base64url and truncated to 10 characters.
fn short_hash(input: &str) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let digest = sha256(input.as_bytes());
    let mut output = String::with_capacity(10);
    let mut index = 0;
    while output.len() < 10 && index < digest.len() {
        let b0 = digest[index];
        let b1 = digest.get(index + 1).copied().unwrap_or(0);
        let b2 = digest.get(index + 2).copied().unwrap_or(0);
        output.push(ALPHABET[(b0 >> 2) as usize] as char);
        if output.len() < 10 {
            output.push(ALPHABET[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize] as char);
        }
        if output.len() < 10 && index + 1 < digest.len() {
            output.push(ALPHABET[(((b1 & 0x0f) << 2) | (b2 >> 6)) as usize] as char);
        }
        if output.len() < 10 && index + 2 < digest.len() {
            output.push(ALPHABET[(b2 & 0x3f) as usize] as char);
        }
        index += 3;
    }
    output
}

fn sha256(input: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut state: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let mut data = input.to_vec();
    let bit_len = (input.len() as u64).wrapping_mul(8);
    data.push(0x80);
    while data.len() % 64 != 56 {
        data.push(0);
    }
    data.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in data.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for (i, word) in w.iter_mut().take(16).enumerate() {
            *word = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = state;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);
            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        for (slot, value) in state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
            *slot = slot.wrapping_add(value);
        }
    }
    let mut output = [0u8; 32];
    for (index, word) in state.iter().enumerate() {
        output[index * 4..index * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const SOURCE: &str = "a { color: #ffffff; }";

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("oslint-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn write(&self, name: &str, bytes: &[u8]) -> PathBuf {
            let path = self.0.join(name);
            fs::write(&path, bytes).unwrap();
            path
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn loaded(config: Value) -> LoadedConfig {
        LoadedConfig::from_config(
            Config::from_json_for_tests(config).0,
            None,
            Vec::new(),
            LintPatch::default(),
        )
        .unwrap()
    }

    fn short_hex() -> LoadedConfig {
        loaded(json!({"rules": {"color-hex-length": "short"}}))
    }

    fn fixing() -> LintSettings {
        LintSettings {
            fix: Some(FixMode::Lax),
            ..LintSettings::default()
        }
    }

    // ---- cache ------------------------------------------------------------------------

    #[test]
    fn config_fix_and_quiet_apply_without_cli_flags() {
        let config = loaded(json!({
            "fix": true,
            "rules": { "color-hex-length": "short" }
        }));
        let linted = super::lint_source(
            "a { color: #ffffff; }",
            None,
            &config,
            LintSettings::default(),
        );
        assert!(linted.autofixed);
        assert_eq!(linted.fixed.as_deref(), Some("a { color: #fff; }"));

        let config = loaded(json!({
            "quiet": true,
            "defaultSeverity": "warning",
            "rules": { "block-no-empty": true }
        }));
        let linted = super::lint_source("a {}", None, &config, LintSettings::default());
        assert!(linted.warnings.is_empty(), "{:?}", linted.warnings);
    }

    #[test]
    fn config_compute_edit_info_is_used() {
        let config = loaded(json!({
            "computeEditInfo": true,
            "rules": { "color-hex-length": "short" }
        }));
        let linted = super::lint_source(
            "a { color: #ffffff; }",
            None,
            &config,
            LintSettings::default(),
        );
        assert_eq!(linted.edit_infos.len(), 1);
        assert!(linted.edit_infos[0].is_some());
    }

    #[test]
    fn short_hash_matches_stylelint() {
        // Expected cache-key hashes.
        assert_eq!(super::short_hash("abc"), "ungWv48Bz-");
        assert_eq!(super::short_hash(""), "47DEQpj8HB");
        assert_eq!(super::short_hash("hello"), "LPJNul-wow");
    }

    #[test]
    fn invalid_cache_strategy_is_rejected_like_stylelint() {
        let dir = TempDir::new("cache-strategy");
        let error = super::FileCache::new(None, "foo", &dir.0).unwrap_err();
        assert_eq!(
            error,
            "\"foo\" cache strategy is unsupported. Specify either \"metadata\" or \"content\""
        );
    }

    #[test]
    fn cache_reuses_clean_files_and_drops_files_with_warnings() {
        let dir = TempDir::new("cache-basic");
        let clean = dir.write("clean.css", b"a { color: red; }");
        let bad = dir.write("bad.css", b"a {}");
        let config = loaded(json!({"rules": {"block-no-empty": true}}));
        let inputs = vec![(clean.clone(), 0), (bad.clone(), 0)];
        let settings = LintSettings::default();
        let mut cache = super::FileCache::new(None, "metadata", &dir.0).unwrap();
        let first =
            super::lint_files_cached(&inputs, &[config], settings, &mut cache, true).unwrap();
        assert_eq!(first.len(), 2);
        assert!(!first[0].as_ref().unwrap().cached);
        assert!(!first[1].as_ref().unwrap().cached);
        assert!(!first[1].as_ref().unwrap().warnings.is_empty());
        let cache_text = std::fs::read_to_string(dir.0.join(".stylelintcache")).unwrap();
        assert!(cache_text.contains("clean.css"), "{cache_text}");
        assert!(!cache_text.contains("bad.css"), "{cache_text}");

        let config = loaded(json!({"rules": {"block-no-empty": true}}));
        let mut cache = super::FileCache::new(None, "metadata", &dir.0).unwrap();
        let second =
            super::lint_files_cached(&inputs, &[config], settings, &mut cache, true).unwrap();
        assert!(second[0].as_ref().unwrap().cached);
        assert!(!second[1].as_ref().unwrap().cached);
    }

    #[test]
    fn cache_directory_location_uses_the_cwd_hash() {
        let dir = TempDir::new("cache-dir");
        let cache_dir = dir.0.join("cache");
        fs::create_dir_all(&cache_dir).unwrap();
        let cache = super::FileCache::new(
            Some(cache_dir.to_string_lossy().as_ref()),
            "metadata",
            &dir.0,
        )
        .unwrap();
        let expected = cache_dir.join(format!(
            ".stylelintcache_{}",
            super::short_hash(&dir.0.to_string_lossy())
        ));
        assert_eq!(cache.cache_file, expected);

        let trailing = format!(
            "{}{}",
            dir.0.join("other").display(),
            std::path::MAIN_SEPARATOR
        );
        let cache = super::FileCache::new(Some(&trailing), "metadata", &dir.0).unwrap();
        assert_eq!(
            cache.cache_file,
            dir.0.join("other").join(format!(
                ".stylelintcache_{}",
                super::short_hash(&dir.0.to_string_lossy())
            ))
        );
    }

    #[test]
    fn content_strategy_rehashes_only_changed_content() {
        let dir = TempDir::new("cache-content");
        let file = dir.write("a.css", b"a { color: red; }");
        let mut cache = super::FileCache::new(None, "content", &dir.0).unwrap();
        assert!(cache.has_file_changed(&file, "config"));
        cache.reconcile();
        let mut cache = super::FileCache::new(None, "content", &dir.0).unwrap();
        assert!(!cache.has_file_changed(&file, "config"));
        fs::write(&file, b"a { color: blue; }").unwrap();
        let mut cache = super::FileCache::new(None, "content", &dir.0).unwrap();
        assert!(cache.has_file_changed(&file, "config"));
    }

    #[test]
    fn config_changes_invalidate_cached_files() {
        let dir = TempDir::new("cache-config");
        let file = dir.write("a.css", b"a { color: red; }");
        let inputs = vec![(file, 0)];
        let config = loaded(json!({"rules": {"block-no-empty": true}}));
        let mut cache = super::FileCache::new(None, "metadata", &dir.0).unwrap();
        let first = super::lint_files_cached(
            &inputs,
            &[config],
            LintSettings::default(),
            &mut cache,
            true,
        )
        .unwrap();
        assert!(!first[0].as_ref().unwrap().cached);

        let changed = loaded(json!({"rules": {"block-no-empty": false}}));
        let mut cache = super::FileCache::new(None, "metadata", &dir.0).unwrap();
        let second = super::lint_files_cached(
            &inputs,
            &[changed],
            LintSettings::default(),
            &mut cache,
            true,
        )
        .unwrap();
        assert!(!second[0].as_ref().unwrap().cached);
    }

    #[test]
    fn disabling_cache_removes_the_cache_file() {
        let dir = TempDir::new("cache-disable");
        let clean = dir.write("clean.css", b"a { color: red; }");
        let config = loaded(json!({"rules": {"block-no-empty": true}}));
        let inputs = vec![(clean, 0)];
        let mut cache = super::FileCache::new(None, "metadata", &dir.0).unwrap();
        let _ = super::lint_files_cached(
            &inputs,
            &[config],
            LintSettings::default(),
            &mut cache,
            true,
        )
        .unwrap();
        assert!(dir.0.join(".stylelintcache").exists());
        let config = loaded(json!({"rules": {"block-no-empty": true}}));
        let mut cache = super::FileCache::new(None, "metadata", &dir.0).unwrap();
        let _ = super::lint_files_cached(
            &inputs,
            &[config],
            LintSettings::default(),
            &mut cache,
            false,
        )
        .unwrap();
        assert!(!dir.0.join(".stylelintcache").exists());
    }

    // ---- SourceText -------------------------------------------------------------------

    #[test]
    fn valid_utf8_is_kept_as_is() {
        let source = SourceText::from_bytes(b"a {}".to_vec());
        assert_eq!(source.text(), "a {}");
        assert!(!source.has_bom());
        assert!(!source.is_lossy());
    }

    #[test]
    fn invalid_utf8_is_replaced_instead_of_rejected() {
        let source = SourceText::from_bytes(b"a { content: \"\xff\" }".to_vec());
        assert_eq!(source.text(), "a { content: \"\u{fffd}\" }");
        assert!(source.is_lossy());
    }

    #[test]
    fn a_truncated_sequence_becomes_one_replacement_character() {
        let source = SourceText::from_bytes(b"\xe2\x82a".to_vec());
        assert_eq!(source.text().matches('\u{fffd}').count(), 1);
    }

    #[test]
    fn utf16_input_does_not_panic() {
        let source = SourceText::from_bytes(vec![0xff, 0xfe, b'a', 0, b'{', 0, b'}', 0]);
        assert!(source.is_lossy());
    }

    #[test]
    fn a_leading_bom_is_stripped_once_and_restored_on_output() {
        let source = SourceText::from_bytes("\u{feff}\u{feff}a".as_bytes().to_vec());
        assert_eq!(source.text(), "\u{feff}a");
        assert!(source.has_bom());
        assert_eq!(source.restore_bom("b"), "\u{feff}b");
    }

    #[test]
    fn the_reversed_bom_is_stripped_like_postcss_does() {
        let source = SourceText::from_bytes("\u{fffe}a".as_bytes().to_vec());
        assert_eq!(source.text(), "a");
        assert_eq!(source.restore_bom("a"), "\u{fffe}a");
    }

    #[test]
    fn without_a_bom_nothing_is_added_on_output() {
        let source = SourceText::from_bytes(b"a".to_vec());
        assert_eq!(source.restore_bom("b"), "b");
    }

    #[test]
    fn empty_and_bom_only_inputs_are_empty_text() {
        assert_eq!(SourceText::from_bytes(Vec::new()).text(), "");
        assert_eq!(
            SourceText::from_bytes("\u{feff}".as_bytes().to_vec()).text(),
            ""
        );
    }

    // ---- missing config ---------------------------------------------------------------

    #[test]
    fn a_run_without_any_config_is_an_error_naming_the_file() {
        // Both the working directory and the file live in a fresh temp directory, so the
        // repository's own config is not found. This assumes that no config file exists
        // in the temp directory's ancestors (true on CI and on ordinary machines).
        let dir = TempDir::new("no-config");
        let file = dir.0.join("a.css");
        let mut pool = ConfigPool::new(None, &dir.0, LintPatch::default());
        let error = pool.config_index(&dir.0, &file).unwrap_err();
        assert!(matches!(error, ProjectError::Config(_)));
        assert_eq!(
            error.to_string(),
            format!("No configuration provided for {}", file.display())
        );
        assert!(pool.configs().is_empty());
    }

    #[test]
    fn a_config_above_the_file_is_found_and_loaded_once() {
        let dir = TempDir::new("pool");
        dir.write(
            ".stylelintrc.json",
            br#"{"rules": {"block-no-empty": true}}"#,
        );
        let nested = dir.0.join("a").join("b");
        fs::create_dir_all(&nested).unwrap();
        let mut pool = ConfigPool::new(None, &dir.0, LintPatch::default());
        let first = pool.config_index(&nested, &nested.join("x.css")).unwrap();
        let second = pool.config_index(&dir.0, &dir.0.join("y.css")).unwrap();
        assert_eq!(first, second);
        assert_eq!(pool.configs().len(), 1);
    }

    #[test]
    fn an_unreadable_explicit_config_is_a_config_error() {
        let dir = TempDir::new("explicit-missing");
        let mut pool = ConfigPool::new(
            Some(Path::new("missing.json")),
            &dir.0,
            LintPatch::default(),
        );
        let error = pool.config_index(&dir.0, &dir.0.join("a.css")).unwrap_err();
        assert!(matches!(error, ProjectError::Config(_)));
    }

    // ---- lint_source ------------------------------------------------------------------

    #[test]
    fn without_fix_the_text_is_reported_and_left_alone() {
        let linted = lint_source(SOURCE, None, &short_hex(), LintSettings::default());
        assert_eq!(linted.warnings.len(), 1);
        assert_eq!(linted.fixed, None);
        assert!(!linted.autofixed);
        assert!(linted.edit_infos.is_empty());
    }

    #[test]
    fn with_fix_the_fixed_text_is_returned() {
        let linted = lint_source(SOURCE, None, &short_hex(), fixing());
        assert_eq!(linted.fixed.as_deref(), Some("a { color: #fff; }"));
        assert!(linted.autofixed);
        assert!(linted.edit_infos.is_empty());
    }

    #[test]
    fn edit_info_is_parallel_to_the_warnings() {
        let settings = LintSettings {
            compute_edit_info: true,
            ..LintSettings::default()
        };
        let linted = lint_source(SOURCE, None, &short_hex(), settings);
        assert_eq!(linted.edit_infos.len(), linted.warnings.len());
        assert!(linted.edit_infos[0].is_some());
    }

    #[test]
    fn a_syntax_error_has_no_edit_info() {
        let settings = LintSettings {
            custom_syntax: super::file_kind::syntax_from_name("postcss-scss"),
            compute_edit_info: true,
            ..LintSettings::default()
        };
        let config = loaded(json!({"rules": {"block-no-empty": true}}));
        let linted = lint_source("a { #{$p}: green !imprtant; }", None, &config, settings);
        assert!(linted.warnings.iter().any(|w| w.rule == PARSE_ERROR_RULE));
        assert!(linted.edit_infos.is_empty());
    }

    // ---- lint_file --------------------------------------------------------------------

    #[test]
    fn a_file_with_invalid_utf8_is_linted_and_not_rewritten() {
        let dir = TempDir::new("lossy");
        let bytes = b"/* \xff */ a { color: #ffffff; }";
        let path = dir.write("a.css", bytes);
        let linted = lint_file(&path, &short_hex(), fixing()).unwrap().unwrap();
        assert_eq!(linted.warnings.len(), 0, "the fixed text is clean");
        assert!(!linted.autofixed);
        assert_eq!(fs::read(&path).unwrap(), bytes, "original bytes survive");
    }

    #[test]
    fn a_bom_does_not_shift_columns() {
        let dir = TempDir::new("bom-columns");
        let plain = dir.write("plain.css", SOURCE.as_bytes());
        let bom = dir.write("bom.css", format!("\u{feff}{SOURCE}").as_bytes());
        let config = short_hex();
        let settings = LintSettings::default();
        let plain = lint_file(&plain, &config, settings).unwrap().unwrap();
        let bom = lint_file(&bom, &config, settings).unwrap().unwrap();
        assert_eq!(plain.warnings[0].column, bom.warnings[0].column);
        assert_eq!(plain.warnings[0].end_column, bom.warnings[0].end_column);
    }

    #[test]
    fn fixing_a_file_keeps_its_bom() {
        let dir = TempDir::new("bom-fix");
        let path = dir.write("a.css", format!("\u{feff}{SOURCE}").as_bytes());
        let linted = lint_file(&path, &short_hex(), fixing()).unwrap().unwrap();
        assert!(linted.autofixed);
        assert_eq!(
            fs::read(&path).unwrap(),
            "\u{feff}a { color: #fff; }".as_bytes()
        );
    }

    #[test]
    fn an_unfixable_file_is_not_touched() {
        let dir = TempDir::new("untouched");
        let path = dir.write("a.css", b"a { color: #fff; }");
        let before = fs::metadata(&path).unwrap().modified().unwrap();
        let linted = lint_file(&path, &short_hex(), fixing()).unwrap().unwrap();
        assert!(!linted.autofixed);
        assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), before);
    }

    // ---- flags, lookup, ignores -------------------------------------------------------

    #[test]
    fn flags_become_a_patch_that_only_sets_what_is_true() {
        let patch = LintFlags::default().patch();
        assert_eq!(patch.ignore_disables, None);
        assert!(patch.report_needless_disables.is_none());
        assert_eq!(patch.compute_edit_info, None);

        // Stylelint's `addOptions` applies a flag only when its value is truthy.
        let patch = LintFlags {
            ignore_disables: Some(false),
            report_needless_disables: Some(false),
            report_invalid_scope_disables: Some(false),
            report_descriptionless_disables: Some(false),
            report_unscoped_disables: Some(false),
            compute_edit_info: Some(false),
        }
        .patch();
        assert_eq!(patch.ignore_disables, None);
        assert!(patch.report_needless_disables.is_none());
        assert!(patch.report_invalid_scope_disables.is_none());
        assert!(patch.report_descriptionless_disables.is_none());
        assert!(patch.report_unscoped_disables.is_none());
        assert_eq!(patch.compute_edit_info, None);

        let patch = LintFlags {
            ignore_disables: Some(true),
            report_unscoped_disables: Some(true),
            compute_edit_info: Some(true),
            ..LintFlags::default()
        }
        .patch();
        assert_eq!(patch.ignore_disables, Some(true));
        assert_eq!(patch.compute_edit_info, Some(true));
        assert_eq!(
            patch.report_unscoped_disables.as_ref().map(|s| s.enabled),
            Some(true)
        );
        assert_eq!(
            patch
                .report_unscoped_disables
                .as_ref()
                .map(|s| s.except.is_empty()),
            Some(true)
        );
        assert!(patch.report_invalid_scope_disables.is_none());
    }

    #[test]
    fn a_lookup_resolves_a_whole_chain_of_directories_at_once() {
        let dir = TempDir::new("lookup");
        let nested = dir.0.join("a").join("b");
        fs::create_dir_all(&nested).unwrap();
        let config = dir.write(".stylelintrc.json", b"{}");

        let mut lookup = ConfigLookup::new(None, &dir.0);
        assert_eq!(lookup.find(&nested), Some(config.clone()));
        assert!(lookup.cache.contains_key(&dir.0.join("a")));
        assert!(lookup.cache.contains_key(&dir.0));
        assert_eq!(lookup.find(&dir.0.join("a")), Some(config));
    }

    #[test]
    fn an_explicit_config_beats_discovery() {
        let cwd = std::env::current_dir().unwrap();
        let mut lookup = ConfigLookup::new(Some(Path::new("custom.json")), &cwd);
        assert_eq!(lookup.find(&cwd), Some(cwd.join("custom.json")));
        assert_eq!(lookup.find(&cwd.join("src")), Some(cwd.join("custom.json")));
    }

    #[test]
    fn run_wide_ignores_cover_node_modules_and_extra_patterns() {
        let cwd = std::env::current_dir().unwrap();
        let config = LoadedConfig::standard(LintPatch::default());
        let patterns = ["vendor/**".to_owned()];

        let ignores = Ignores::new(&cwd, &[], &patterns, true).unwrap();
        assert!(ignores.ignores_input(&cwd.join("node_modules/a.css"), &config));
        assert!(ignores.ignores_input(&cwd.join("vendor/a.css"), &config));
        assert!(!ignores.ignores_input(&cwd.join("src/a.css"), &config));

        let ignores = Ignores::new(&cwd, &[], &patterns, false).unwrap();
        assert!(!ignores.ignores_input(&cwd.join("node_modules/a.css"), &config));
    }
}
