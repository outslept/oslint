//! Locating and reading config files.

use std::{
    borrow::Cow,
    env, fs,
    path::{Component, Path, PathBuf},
};

use serde_json::{Map, Value};

use super::{
    model::{Config, ConfigError},
    presets::{self, Preset},
    raw,
};
use crate::{diagnostic::Issue, rules::RuleSettings};

const PACKAGE_JSON: &str = "package.json";

/// Search places in priority order. `package.json` is first, then oxstyle's own names
/// (`.oxstylerc*`, `.config/oxstylerc*`, `oxstyle.config.*`), then the Stylelint-compatible
/// fallback names (`.stylelintrc*`, `.config/stylelintrc*`, `stylelint.config.*`) so
/// existing Stylelint projects keep working.
///
/// The `.js`/`.ts`/`.cjs`/`.mjs` entries are present even though oxstyle cannot execute
/// them: otherwise a project with `oxstyle.config.mjs` or `stylelint.config.mjs` would
/// silently fall through to a parent config.
const SEARCH_PLACES: &[&str] = &[
    PACKAGE_JSON,
    ".oxstylerc",
    ".oxstylerc.json",
    ".oxstylerc.yaml",
    ".oxstylerc.yml",
    ".oxstylerc.js",
    ".oxstylerc.ts",
    ".oxstylerc.cjs",
    ".oxstylerc.mjs",
    ".config/oxstylerc",
    ".config/oxstylerc.json",
    ".config/oxstylerc.yaml",
    ".config/oxstylerc.yml",
    ".config/oxstylerc.js",
    ".config/oxstylerc.ts",
    ".config/oxstylerc.cjs",
    ".config/oxstylerc.mjs",
    "oxstyle.config.js",
    "oxstyle.config.ts",
    "oxstyle.config.cjs",
    "oxstyle.config.mjs",
    ".stylelintrc",
    ".stylelintrc.json",
    ".stylelintrc.yaml",
    ".stylelintrc.yml",
    ".stylelintrc.js",
    ".stylelintrc.ts",
    ".stylelintrc.cjs",
    ".stylelintrc.mjs",
    ".config/stylelintrc",
    ".config/stylelintrc.json",
    ".config/stylelintrc.yaml",
    ".config/stylelintrc.yml",
    ".config/stylelintrc.js",
    ".config/stylelintrc.ts",
    ".config/stylelintrc.cjs",
    ".config/stylelintrc.mjs",
    "stylelint.config.js",
    "stylelint.config.ts",
    "stylelint.config.cjs",
    "stylelint.config.mjs",
];

/// Search places cosmiconfig uses in the global config directory (`env-paths`).
const GLOBAL_SEARCH_PLACES: &[&str] = &[
    "config",
    "config.json",
    "config.yaml",
    "config.yml",
    "config.js",
    "config.ts",
    "config.cjs",
    "config.mjs",
];

#[derive(Clone, Copy)]
enum Format {
    Json,
    Yaml,
    Unsupported,
}

/// Loader selection exactly like cosmiconfig's `defaultLoaders`: `.json` is JSON,
/// `.yaml`/`.yml` and extensionless files are YAML, everything else has no loader.
fn format_of(path: &Path) -> Format {
    match path.extension().and_then(|extension| extension.to_str()) {
        None => Format::Yaml,
        Some(extension) if extension.eq_ignore_ascii_case("json") => Format::Json,
        Some(extension)
            if extension.eq_ignore_ascii_case("yaml") || extension.eq_ignore_ascii_case("yml") =>
        {
            Format::Yaml
        }
        Some(_) => Format::Unsupported,
    }
}

/// The working directory, or `.` if it cannot be determined.
pub(super) fn current_dir() -> PathBuf {
    env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

/// Makes `path` absolute (against the working directory) and resolves `.`/`..` segments.
pub(super) fn absolute(path: &Path) -> PathBuf {
    let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    normalize(&absolute).into_owned()
}

/// Resolves `.` and `..` segments lexically, like Node's `path.resolve`: symlinks are not
/// followed. Borrows `path` back when it is already in normal form.
///
/// `..` above the root of an absolute path is dropped; in a relative path it is kept.
pub(super) fn normalize(path: &Path) -> Cow<'_, Path> {
    if path.as_os_str().is_empty() {
        return Cow::Borrowed(path);
    }

    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                let after_name = matches!(out.components().next_back(), Some(Component::Normal(_)));
                let at_root = matches!(
                    out.components().next_back(),
                    Some(Component::RootDir | Component::Prefix(_))
                );
                if after_name {
                    out.pop();
                } else if !at_root {
                    out.push(Component::ParentDir);
                }
            }
            other => out.push(other),
        }
    }
    if out.as_os_str().is_empty() {
        out.push(".");
    }
    // `Path::components` hides interior `.` segments and repeated/trailing separators,
    // so the borrowing decision has to compare against the original spelling.
    if out.as_os_str() == path.as_os_str() {
        Cow::Borrowed(path)
    } else {
        Cow::Owned(out)
    }
}

pub(super) fn parent_of(path: &Path) -> PathBuf {
    path.parent().map_or_else(current_dir, Path::to_path_buf)
}

/// cosmiconfig treats any `package.<ext>` (and a file literally named `package`) as a
/// package file whose config lives under the `oxstyle` property, with `stylelint` as the
/// compatible fallback key.
fn is_package_file(path: &Path) -> bool {
    path.file_stem().is_some_and(|stem| stem == "package")
}

fn io_error(path: &Path, source: std::io::Error) -> ConfigError {
    ConfigError::Io {
        path: path.to_path_buf(),
        source,
    }
}

fn parse_error(path: &Path, message: impl Into<String>) -> ConfigError {
    ConfigError::Parse {
        path: path.to_path_buf(),
        message: message.into(),
    }
}

fn is_path_lookup(lookup: &str) -> bool {
    lookup.starts_with("./") || lookup.starts_with("../") || Path::new(lookup).is_absolute()
}

fn append_extension(path: &Path, extension: &str) -> PathBuf {
    let mut text = path.as_os_str().to_os_string();
    text.push(".");
    text.push(extension);
    PathBuf::from(text)
}

fn resolve_existing_target(path: &Path) -> Option<PathBuf> {
    if path.is_file() {
        return Some(absolute(path));
    }
    for extension in ["json", "yaml", "yml"] {
        let candidate = append_extension(path, extension);
        if candidate.is_file() {
            return Some(absolute(&candidate));
        }
    }
    None
}

fn exports_target(value: &Value) -> Option<&str> {
    match value {
        Value::String(target) => Some(target),
        Value::Object(map) => {
            if let Some(dot) = map.get(".") {
                return exports_target(dot);
            }
            for key in ["import", "default", "node", "require"] {
                if let Some(target) = map.get(key).and_then(exports_target) {
                    return Some(target);
                }
            }
            map.values().find_map(exports_target)
        }
        _ => None,
    }
}

fn package_manifest(package_dir: &Path) -> Option<Value> {
    let text = fs::read_to_string(package_dir.join(PACKAGE_JSON)).ok()?;
    serde_json::from_str(&text).ok()
}

fn resolve_package_target(package_dir: &Path, subpath: Option<&str>) -> Option<PathBuf> {
    let manifest = package_manifest(package_dir);
    if let Some(subpath) = subpath.filter(|subpath| !subpath.is_empty()) {
        if let Some(exports) = manifest
            .as_ref()
            .and_then(|manifest| manifest.get("exports"))
        {
            let key = format!("./{subpath}");
            if let Some(target) = exports.get(key).and_then(exports_target)
                && let Some(path) = resolve_existing_target(&package_dir.join(target))
            {
                return Some(path);
            }
        }
        return resolve_existing_target(&package_dir.join(subpath));
    }

    if let Some(manifest) = &manifest {
        if let Some(target) = manifest.get("exports").and_then(exports_target)
            && let Some(path) = resolve_existing_target(&package_dir.join(target))
        {
            return Some(path);
        }
        if let Some(target) = manifest.get("main").and_then(Value::as_str)
            && let Some(path) = resolve_existing_target(&package_dir.join(target))
        {
            return Some(path);
        }
    }
    for name in [
        "index.json",
        "index.yaml",
        "index.yml",
        "index.js",
        "index.cjs",
        "index.mjs",
    ] {
        let candidate = package_dir.join(name);
        if candidate.is_file() {
            return Some(absolute(&candidate));
        }
    }
    if manifest.as_ref().is_some_and(|manifest| {
        ["oxstyle", "stylelint"]
            .into_iter()
            .any(|key| manifest.get(key).is_some_and(|value| !value.is_null()))
    }) {
        return Some(absolute(&package_dir.join(PACKAGE_JSON)));
    }
    None
}

fn resolve_package(lookup: &str, config_dir: &Path, cwd: &Path) -> Option<PathBuf> {
    let normalized = lookup.replace('\\', "/");
    let (package, subpath) = if let Some(rest) = normalized.strip_prefix('@') {
        let mut parts = rest.splitn(3, '/');
        let scope = parts.next()?;
        let name = parts.next()?;
        (format!("@{scope}/{name}"), parts.next())
    } else {
        let mut parts = normalized.splitn(2, '/');
        let name = parts.next()?;
        (name.to_owned(), parts.next())
    };

    for start in [config_dir, cwd] {
        for directory in start.ancestors() {
            let package_dir = directory.join("node_modules").join(&package);
            if package_dir.is_dir()
                && let Some(path) = resolve_package_target(&package_dir, subpath)
            {
                return Some(path);
            }
        }
    }
    None
}

/// Resolves an `extends` lookup against `config_dir`, falling back to `cwd` for
/// package modules. Path-like values resolve to a JSON/YAML file; bare names resolve
/// through `node_modules` using `exports`, `main`, or an index JSON/YAML file.
pub(super) fn resolve_extend_target(
    lookup: &str,
    config_dir: &Path,
    cwd: &Path,
) -> Result<PathBuf, ConfigError> {
    let path = if is_path_lookup(lookup) {
        // Stylelint resolves path-like lookups through Node's module resolver, which
        // requires the filename and extension to be present.
        let joined = config_dir.join(lookup);
        joined.is_file().then(|| absolute(&joined))
    } else {
        resolve_package(lookup, config_dir, cwd)
    };
    path.ok_or_else(|| ConfigError::NotFound {
        lookup: lookup.to_owned(),
    })
}

fn decode_utf16(bytes: &[u8], big_endian: bool) -> String {
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| {
            if big_endian {
                u16::from_be_bytes([pair[0], pair[1]])
            } else {
                u16::from_le_bytes([pair[0], pair[1]])
            }
        })
        .collect();
    String::from_utf16_lossy(&units)
}

/// UTF-16LE/BE with a BOM, as written by PowerShell redirection on Windows, and UTF-8
/// with an optional BOM. A UTF-8 BOM is removed here so every parser sees clean text.
fn decode_text(path: &Path, bytes: Vec<u8>) -> Result<String, ConfigError> {
    let mut text = if bytes.starts_with(&[0xff, 0xfe]) {
        decode_utf16(&bytes[2..], false)
    } else if bytes.starts_with(&[0xfe, 0xff]) {
        decode_utf16(&bytes[2..], true)
    } else {
        String::from_utf8(bytes).map_err(|error| {
            io_error(
                path,
                std::io::Error::new(std::io::ErrorKind::InvalidData, error),
            )
        })?
    };
    if let Some(rest) = text.strip_prefix('\u{feff}') {
        text = rest.to_owned();
    }
    Ok(text)
}

fn parse_json(text: &str) -> Result<Value, String> {
    serde_json::from_str::<Value>(text).map_err(|error| error.to_string())
}

fn parse_config(path: &Path, format: Format, text: &str) -> Result<Value, ConfigError> {
    let parsed = match format {
        Format::Json => parse_json(text),
        Format::Yaml => super::yaml::parse_yaml(text),
        Format::Unsupported => {
            return Err(ConfigError::Unsupported {
                path: path.to_path_buf(),
            });
        }
    };
    parsed.map_err(|message| parse_error(path, message))
}

/// Applies cosmiconfig's loader post-processing: package files yield the `oxstyle`
/// property, falling back to the Stylelint-compatible `stylelint` property; `null` (or a
/// missing package property) means "no config".
fn extract_config(path: &Path, value: Value) -> Option<Value> {
    if is_package_file(path) {
        let Value::Object(mut table) = value else {
            return None;
        };
        for key in ["oxstyle", "stylelint"] {
            if let Some(value) = table.remove(key)
                && !value.is_null()
            {
                return Some(value);
            }
        }
        None
    } else if value.is_null() {
        None
    } else {
        Some(value)
    }
}

fn import_shape_error(containing: &Path) -> ConfigError {
    parse_error(
        containing,
        "Key $import must contain a string or a list of strings",
    )
}

/// Validates and resolves import paths against `containing`, checking for self-imports
/// and cycles in `stack`. `stack` contains `containing` as its last element.
fn validate_imports(
    containing: &Path,
    imports: Value,
    stack: &[PathBuf],
) -> Result<Vec<PathBuf>, ConfigError> {
    let names = match imports {
        Value::String(name) => vec![name],
        Value::Array(items) => {
            let mut names = Vec::with_capacity(items.len());
            for item in items {
                let Value::String(name) = item else {
                    return Err(import_shape_error(containing));
                };
                names.push(name);
            }
            names
        }
        _ => return Err(import_shape_error(containing)),
    };

    let directory = parent_of(containing);
    let mut resolved_paths = Vec::with_capacity(names.len());
    for name in names {
        let resolved = absolute(&directory.join(name));
        if resolved.as_path() == containing {
            return Err(parse_error(
                containing,
                format!("Self-import detected in {}", containing.display()),
            ));
        }
        if let Some(index) = stack.iter().position(|entry| entry == &resolved) {
            let mut chain: Vec<String> = stack[index..]
                .iter()
                .map(|entry| entry.display().to_string())
                .collect();
            chain.push(resolved.display().to_string());
            let numbered = chain
                .iter()
                .enumerate()
                .map(|(number, entry)| format!("{}. {entry}", number + 1))
                .collect::<Vec<_>>()
                .join("\n");
            return Err(parse_error(
                containing,
                format!(
                    "Circular import detected:\n{numbered} (same as {})",
                    index + 1
                ),
            ));
        }
        resolved_paths.push(resolved);
    }
    Ok(resolved_paths)
}

fn merge_into(target: &mut Map<String, Value>, source: Map<String, Value>) {
    for (key, value) in source {
        // Same guard as cosmiconfig's merge: `constructor`/`__proto__` are never copied.
        if key == "__proto__" || key == "constructor" {
            continue;
        }
        match target.get_mut(&key) {
            Some(existing) => merge_value(existing, value),
            None => {
                target.insert(key, value);
            }
        }
    }
}

fn merge_value(target: &mut Value, source: Value) {
    match (target, source) {
        (Value::Array(target), Value::Array(source)) => target.extend(source),
        (Value::Object(target), Value::Object(source)) => merge_into(target, source),
        (target, source) => *target = source,
    }
}

fn resolve_imports(
    path: &Path,
    value: Value,
    stack: &mut Vec<PathBuf>,
) -> Result<Option<Value>, ConfigError> {
    let Value::Object(mut own) = value else {
        return Ok(Some(value));
    };
    let Some(imports) = own.remove("$import") else {
        return Ok(Some(Value::Object(own)));
    };

    let import_paths = validate_imports(path, imports, stack)?;
    let mut merged = Map::new();
    for import_path in import_paths {
        stack.push(import_path.clone());
        let loaded = load_value(&import_path, stack);
        stack.pop();
        let loaded = loaded?;
        let Some(imported) = loaded else {
            return Err(parse_error(&import_path, "imported configuration is empty"));
        };
        let Value::Object(imported) = imported else {
            return Err(ConfigError::NotAnObject { path: import_path });
        };
        // cosmiconfig's `mergeImportArrays` defaults to true: arrays concatenate,
        // plain objects merge recursively, later imports and own keys win for scalars.
        merge_into(&mut merged, imported);
    }
    merge_into(&mut merged, own);
    Ok(Some(Value::Object(merged)))
}

/// Reads and parses one config file, applying package extraction and `$import`.
/// `Ok(None)` means an empty file, `null`, or a package file without a non-null
/// `oxstyle` or `stylelint` value.
pub(super) fn load_value(
    path: &Path,
    stack: &mut Vec<PathBuf>,
) -> Result<Option<Value>, ConfigError> {
    let bytes = fs::read(path).map_err(|source| io_error(path, source))?;
    let text = decode_text(path, bytes)?;
    if text.trim().is_empty() {
        return Ok(None);
    }
    let parsed = parse_config(path, format_of(path), &text)?;
    let Some(value) = extract_config(path, parsed) else {
        return Ok(None);
    };
    resolve_imports(path, value, stack)
}

/// True when the search should stop at `path`: it holds a config (or a non-empty
/// unsupported file whose load error must be surfaced). Empty and `null` configs are
/// ignored, matching cosmiconfig's `ignoreEmptySearchPlaces: true` default.
fn stops_search(path: &Path) -> bool {
    let Ok(bytes) = fs::read(path) else {
        return false;
    };
    let Ok(text) = decode_text(path, bytes) else {
        return false;
    };
    if text.trim().is_empty() {
        return false;
    }
    match format_of(path) {
        Format::Unsupported => true,
        Format::Json => match parse_json(&text) {
            Ok(value) => extract_config(path, value).is_some(),
            // The file exists and is not empty: return it so `from_file` reports the error.
            Err(_) => true,
        },
        Format::Yaml => match super::yaml::parse_yaml(&text) {
            Ok(value) => extract_config(path, value).is_some(),
            Err(_) => true,
        },
    }
}

impl Config {
    /// Reads and validates the config file at `path`.
    ///
    /// `.json` files use strict JSON; `.yaml`, `.yml` and extensionless files
    /// (including `.oxstylerc`) use YAML, which also accepts JSON syntax. For a
    /// `package.<ext>` file the config is the value under its `oxstyle` key, falling
    /// back to its `stylelint` key.
    ///
    /// cosmiconfig's `$import` is resolved first: its value is a path or a list of
    /// paths relative to the containing file. Imports are resolved recursively,
    /// plain objects are deep-merged and arrays concatenated in order, with the
    /// file's own keys applied last. Self-imports and cycles are errors.
    ///
    /// The second element of the result holds the problems found in the content;
    /// callers decide what to do with them.
    ///
    /// # Errors
    ///
    /// [`ConfigError::Unsupported`] for JS/TS or unknown extensions (checked before
    /// reading), [`ConfigError::Io`] if the file or an imported file cannot be read,
    /// [`ConfigError::Parse`] for invalid JSON/YAML or malformed `$import`,
    /// [`ConfigError::NotAnObject`] if the top level (or an imported config) is not an
    /// object, and [`ConfigError::MissingConfigKey`] for a package file without a
    /// non-null `oxstyle` or `stylelint` value.
    pub fn from_file(path: &Path) -> Result<(Config, Vec<Issue>), ConfigError> {
        Self::from_file_with_basedir(path, None)
    }

    /// Like [`Config::from_file`], but resolves relative paths (`overrides[].files`,
    /// `referenceFiles`) against `basedir` instead of the config file's directory,
    /// mirroring Stylelint's `configBasedir`.
    ///
    /// # Errors
    ///
    /// Same as [`Config::from_file`].
    pub fn from_file_with_basedir(
        path: &Path,
        basedir: Option<&Path>,
    ) -> Result<(Config, Vec<Issue>), ConfigError> {
        Self::from_file_with_context(path, basedir, &current_dir())
    }

    pub(crate) fn from_file_with_context(
        path: &Path,
        basedir: Option<&Path>,
        cwd: &Path,
    ) -> Result<(Config, Vec<Issue>), ConfigError> {
        let path = absolute(path);
        if matches!(format_of(&path), Format::Unsupported) {
            return Err(ConfigError::Unsupported { path });
        }
        let mut stack = vec![path.clone()];
        let Some(value) = load_value(&path, &mut stack)? else {
            return Err(if is_package_file(&path) {
                ConfigError::MissingConfigKey { path }
            } else {
                ConfigError::NotAnObject { path }
            });
        };
        let Value::Object(table) = value else {
            return Err(ConfigError::NotAnObject { path });
        };
        let base_dir = basedir.map_or_else(|| parent_of(&path), Path::to_path_buf);
        let mut extend_stack = vec![path];
        let (node, extend_issues) =
            super::extend::resolve_root(table, &base_dir, cwd, &mut extend_stack)?;
        let (config, raw_issues) = raw::build_node(node, base_dir);
        let mut issues = extend_issues;
        issues.extend(raw_issues);
        Ok((config, issues))
    }

    /// The configuration used when no config file exists: the `oxstyle:standard` preset.
    #[must_use]
    pub fn standard() -> Config {
        let mut rules = RuleSettings::new();
        let mut issues = Vec::new();
        presets::apply(Preset::Standard, &mut rules, &mut issues);
        debug_assert!(
            issues.is_empty(),
            "built-in preset produced issues: {issues:?}"
        );
        Config {
            rules,
            ..Config::default()
        }
    }

    /// Finds the nearest config file, walking up from `start`. Within a directory
    /// `package.json` is checked first, then `.oxstylerc*`, `.config/oxstylerc*` and
    /// `oxstyle.config.*`, followed by the Stylelint-compatible `.stylelintrc*`,
    /// `.config/stylelintrc*` and `stylelint.config.*`; after the home directory the
    /// per-user global config directories are checked too.
    ///
    /// Empty and `null` config files are skipped. Unsupported but non-empty JS/TS files
    /// are returned too, so `from_file` can report "use JSON" instead of silently
    /// falling through to a parent config.
    ///
    /// `start` is made absolute and its `.`/`..` segments are resolved first, so the
    /// walk goes through the directories the path actually denotes.
    #[must_use]
    pub fn find(start: &Path) -> Option<PathBuf> {
        let start = absolute(start);
        let home = home_dir();
        for dir in start.ancestors() {
            for name in SEARCH_PLACES {
                let candidate = dir.join(name);
                if stops_search(&candidate) {
                    return Some(candidate);
                }
            }
            // cosmiconfig's `global` search strategy stops after the home directory and
            // then checks the per-user global config directory.
            if home.as_deref() == Some(dir) {
                break;
            }
        }
        for global in global_config_dirs() {
            for name in GLOBAL_SEARCH_PLACES {
                let candidate = global.join(name);
                if stops_search(&candidate) {
                    return Some(candidate);
                }
            }
        }
        None
    }

    /// Builds a config from an already-parsed JSON object (inline configuration).
    /// Relative paths inside it resolve against `base_dir`.
    ///
    /// # Errors
    ///
    /// [`ConfigError::InlineNotAnObject`] if `value` is not an object.
    #[cfg(test)]
    pub(crate) fn from_json(
        value: Value,
        base_dir: &Path,
    ) -> Result<(Config, Vec<Issue>), ConfigError> {
        Self::from_json_with_cwd(value, base_dir, &current_dir())
    }

    pub(crate) fn from_json_with_cwd(
        value: Value,
        base_dir: &Path,
        cwd: &Path,
    ) -> Result<(Config, Vec<Issue>), ConfigError> {
        match value {
            Value::Object(table) => {
                let mut stack = Vec::new();
                let (node, extend_issues) =
                    super::extend::resolve_root(table, base_dir, cwd, &mut stack)?;
                let (config, raw_issues) = raw::build_node(node, base_dir.to_path_buf());
                let mut issues = extend_issues;
                issues.extend(raw_issues);
                Ok((config, issues))
            }
            _ => Err(ConfigError::InlineNotAnObject),
        }
    }

    /// Test-only: a config from a JSON object, with the working directory as base.
    #[cfg(test)]
    pub(crate) fn from_json_for_tests(value: Value) -> (Config, Vec<Issue>) {
        Self::from_json(value, &current_dir()).expect("test config must be an object")
    }
}

/// The search itself, over an explicit list of directories (nearest first). Split out
/// so that tests can bound the walk instead of depending on what lies above `%TEMP%`.
#[cfg(test)]
fn find_in<'a>(dirs: impl IntoIterator<Item = &'a Path>) -> Option<PathBuf> {
    for dir in dirs {
        for name in SEARCH_PLACES {
            let candidate = dir.join(name);
            if stops_search(&candidate) {
                return Some(candidate);
            }
        }
    }
    None
}

fn home_dir() -> Option<PathBuf> {
    env::var_os("HOME")
        .or_else(|| env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

/// Per-user global config directories (`env-paths(name, { suffix: '' }).config`), with
/// oxstyle's directory checked before Stylelint's compatible directory.
fn global_config_dirs() -> Vec<PathBuf> {
    let home = home_dir();
    let mut dirs = Vec::new();
    for name in ["oxstyle", "stylelint"] {
        let dir = if cfg!(target_os = "windows") {
            env::var_os("APPDATA")
                .map(PathBuf::from)
                .or_else(|| {
                    home.as_ref()
                        .map(|home| home.join("AppData").join("Roaming"))
                })
                .map(|base| base.join(name).join("Config"))
        } else if cfg!(target_os = "macos") {
            home.as_ref()
                .map(|home| home.join("Library").join("Preferences").join(name))
        } else {
            env::var_os("XDG_CONFIG_HOME")
                .map(PathBuf::from)
                .or_else(|| home.as_ref().map(|home| home.join(".config")))
                .map(|base| base.join(name))
        };
        if let Some(dir) = dir
            && !dirs.contains(&dir)
        {
            dirs.push(dir);
        }
    }
    dirs
}

#[cfg(test)]
impl Config {
    /// Parses `json` for rule tests. Content errors (unknown rule, invalid option) panic:
    /// a test config that silently loses its rule would make the test pass vacuously.
    pub(crate) fn from_json_str(json: &str) -> Result<Config, serde_json::Error> {
        let value: serde_json::Value = serde_json::from_str(json)?;
        let (config, issues) = Self::from_json_for_tests(value);
        let errors: Vec<String> = issues
            .iter()
            .filter(|issue| issue.is_error())
            .map(ToString::to_string)
            .collect();
        assert!(errors.is_empty(), "invalid test config: {errors:?}");
        Ok(config)
    }
}

#[cfg(test)]
mod tests {
    use std::iter::once;

    use serde_json::json;

    use super::*;

    const JS_TS_EXTENSIONS: &[&str] = &["js", "cjs", "mjs", "ts", "cts", "mts"];

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let dir = env::temp_dir().join(format!("oxstyle-config-{}-{name}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).expect("create temp dir");
            Self(dir)
        }

        /// Writes a file (creating parent directories) and returns its path.
        fn write(&self, name: &str, text: &str) -> PathBuf {
            self.write_bytes(name, text.as_bytes())
        }

        fn write_bytes(&self, name: &str, bytes: &[u8]) -> PathBuf {
            let path = self.0.join(name);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).expect("create parent dir");
            }
            fs::write(&path, bytes).expect("write file");
            path
        }

        fn dir(&self, name: &str) -> PathBuf {
            let path = self.0.join(name);
            fs::create_dir_all(&path).expect("create dir");
            path
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    const RULES: &str = r#"{ "rules": { "length-zero-no-unit": true } }"#;
    const PACKAGE_WITH_CONFIG: &str =
        r#"{ "name": "x", "stylelint": { "rules": { "length-zero-no-unit": true } } }"#;

    fn load_error(path: &Path) -> ConfigError {
        match Config::from_file(path) {
            Err(error) => error,
            Ok(_) => panic!("loading {} must fail", path.display()),
        }
    }

    #[test]
    fn normalize_borrows_paths_without_dot_segments() {
        let path = env::temp_dir().join("a").join("b");
        assert!(matches!(normalize(&path), Cow::Borrowed(_)));
    }

    #[test]
    fn normalize_resolves_dot_segments_lexically() {
        let root = env::temp_dir();
        let dotted = root.join("a").join("..").join("b");
        assert_eq!(normalize(&dotted), root.join("b"));
        assert_eq!(normalize(Path::new("./a/b")), Path::new("a/b"));
        assert_eq!(normalize(Path::new("a/../../b")), Path::new("../b"));
        assert_eq!(normalize(Path::new("a/..")), Path::new("."));
        assert_eq!(normalize(Path::new("../..")), Path::new("../.."));
    }

    #[test]
    fn normalize_resolves_interior_dot_segments_and_redundant_separators() {
        assert_eq!(normalize(Path::new("a/./b")), Path::new("a/b"));
        assert_eq!(normalize(Path::new("a//b/")), Path::new("a/b"));
        assert_eq!(normalize(Path::new("./")), Path::new("."));
    }

    #[cfg(unix)]
    #[test]
    fn normalize_does_not_go_above_the_root() {
        assert_eq!(normalize(Path::new("/a/../../b")), Path::new("/b"));
        assert_eq!(normalize(Path::new("/..")), Path::new("/"));
    }

    #[test]
    fn from_file_reads_json_and_sets_base_dir() {
        let dir = TempDir::new("from-file");
        let path = dir.write(".stylelintrc.json", RULES);
        let (config, issues) = Config::from_file(&path).expect("loads");
        assert!(issues.is_empty());
        assert!(config.rules.contains_key("length-zero-no-unit"));
        assert_eq!(config.base_dir(), dir.0);
    }

    #[test]
    fn from_file_resolves_dot_segments_in_the_path() {
        let dir = TempDir::new("from-file-dots");
        dir.write("a/.stylelintrc.json", RULES);
        let path = dir
            .0
            .join("a")
            .join("..")
            .join("a")
            .join(".stylelintrc.json");
        let (config, _) = Config::from_file(&path).expect("loads");
        assert_eq!(config.base_dir(), dir.0.join("a"));
    }

    #[test]
    fn from_file_returns_content_issues_next_to_the_config() {
        let dir = TempDir::new("issues");
        let path = dir.write(".stylelintrc.json", r#"{ "bogus": 1 }"#);
        let (_, issues) = Config::from_file(&path).expect("loads");
        assert!(
            issues
                .iter()
                .any(|issue| issue.is_error() && issue.to_string().contains("bogus"))
        );
    }

    #[test]
    fn utf8_bom_is_accepted() {
        let dir = TempDir::new("bom");
        let path = dir.write(".stylelintrc", &format!("\u{feff}{RULES}"));
        assert!(Config::from_file(&path).is_ok());
    }

    #[test]
    fn utf16_boms_are_accepted() {
        let dir = TempDir::new("utf16");
        let mut little_endian = vec![0xff, 0xfe];
        for unit in RULES.encode_utf16() {
            little_endian.extend(unit.to_le_bytes());
        }
        let path = dir.write_bytes("le.json", &little_endian);
        assert!(Config::from_file(&path).is_ok());

        let mut big_endian = vec![0xfe, 0xff];
        for unit in RULES.encode_utf16() {
            big_endian.extend(unit.to_be_bytes());
        }
        let path = dir.write_bytes("be.json", &big_endian);
        assert!(Config::from_file(&path).is_ok());
    }

    #[test]
    fn yaml_configs_are_loaded() {
        let dir = TempDir::new("yaml");
        let yaml = "rules:\n  length-zero-no-unit: true\n";
        for name in [".stylelintrc.yaml", ".stylelintrc.yml", ".stylelintrc"] {
            let path = dir.write(name, yaml);
            let (config, issues) = Config::from_file(&path).expect("loads yaml");
            assert!(issues.is_empty(), "{name}: {issues:?}");
            assert!(config.rules.contains_key("length-zero-no-unit"), "{name}");
        }
        let path = dir.write("stylelintrc-json", RULES);
        let (config, issues) = Config::from_file(&path).expect("extensionless JSON is YAML");
        assert!(issues.is_empty(), "{issues:?}");
        assert!(config.rules.contains_key("length-zero-no-unit"));
    }

    #[test]
    fn invalid_yaml_is_a_parse_error() {
        let dir = TempDir::new("bad-yaml");
        let path = dir.write(".stylelintrc.yaml", "rules: [unterminated\n");
        assert!(matches!(load_error(&path), ConfigError::Parse { .. }));
    }

    #[test]
    fn unsupported_formats_say_use_json() {
        let dir = TempDir::new("unsupported");
        for ext in JS_TS_EXTENSIONS {
            let path = dir.write(&format!("stylelint.config.{ext}"), "");
            let error = load_error(&path);
            assert!(matches!(error, ConfigError::Unsupported { .. }), "{ext}");
            assert!(error.to_string().contains("use JSON"), "{ext}");
        }
    }

    #[test]
    fn unknown_extensions_are_unsupported() {
        let dir = TempDir::new("unknown-extension");
        let path = dir.write("stylelint.config.toml", RULES);
        assert!(matches!(load_error(&path), ConfigError::Unsupported { .. }));
    }

    #[test]
    fn unsupported_extension_is_reported_before_reading_and_ignoring_case() {
        // The file does not exist: the extension check must come first.
        let path = env::temp_dir().join("oxstyle-config-never-created.JS");
        assert!(matches!(load_error(&path), ConfigError::Unsupported { .. }));
    }

    #[test]
    fn broken_and_non_object_json_are_errors() {
        let dir = TempDir::new("broken");
        let broken = dir.write("a.json", "{ nope");
        let error = load_error(&broken);
        assert!(matches!(error, ConfigError::Parse { .. }));
        assert!(error.to_string().contains("a.json"));
        let array = dir.write("b.json", "[]");
        assert!(matches!(
            load_error(&array),
            ConfigError::NotAnObject { .. }
        ));
        let missing = dir.0.join("missing.json");
        assert!(matches!(load_error(&missing), ConfigError::Io { .. }));
    }

    #[test]
    fn package_json_uses_the_oxstyle_key_before_the_stylelint_key() {
        let dir = TempDir::new("package");
        let path = dir.write(
            PACKAGE_JSON,
            r#"{ "name": "x", "oxstyle": { "rules": { "block-no-empty": true } }, "stylelint": { "rules": { "length-zero-no-unit": true } } }"#,
        );
        let (config, _) = Config::from_file(&path).expect("loads");
        assert!(config.rules.contains_key("block-no-empty"));
        assert!(!config.rules.contains_key("length-zero-no-unit"));
        assert_eq!(config.base_dir(), dir.0);

        let fallback = TempDir::new("package-fallback");
        let path = fallback.write(PACKAGE_JSON, PACKAGE_WITH_CONFIG);
        let (config, _) = Config::from_file(&path).expect("loads");
        assert!(config.rules.contains_key("length-zero-no-unit"));
        assert_eq!(config.base_dir(), fallback.0);

        let null_fallback = TempDir::new("package-null-fallback");
        let path = null_fallback.write(
            PACKAGE_JSON,
            r#"{ "oxstyle": null, "stylelint": { "rules": { "length-zero-no-unit": true } } }"#,
        );
        let (config, _) = Config::from_file(&path).expect("fallback loads");
        assert!(config.rules.contains_key("length-zero-no-unit"));

        let plain = TempDir::new("package-plain");
        let path = plain.write(PACKAGE_JSON, r#"{ "name": "x" }"#);
        assert!(matches!(
            load_error(&path),
            ConfigError::MissingConfigKey { .. }
        ));

        let null = TempDir::new("package-null");
        let path = null.write(PACKAGE_JSON, r#"{ "oxstyle": null }"#);
        assert!(matches!(
            load_error(&path),
            ConfigError::MissingConfigKey { .. }
        ));

        let legacy_null = TempDir::new("package-legacy-null");
        let path = legacy_null.write(PACKAGE_JSON, r#"{ "stylelint": null }"#);
        assert!(matches!(
            load_error(&path),
            ConfigError::MissingConfigKey { .. }
        ));

        let wrong_type = TempDir::new("package-wrong-type");
        let path = wrong_type.write(PACKAGE_JSON, r#"{ "oxstyle": "config.json" }"#);
        assert!(matches!(load_error(&path), ConfigError::NotAnObject { .. }));
    }

    #[test]
    fn package_yaml_also_extracts_the_oxstyle_and_stylelint_keys() {
        let dir = TempDir::new("package-yaml");
        let path = dir.write(
            "package.yaml",
            "name: x\noxstyle:\n  rules:\n    block-no-empty: true\nstylelint:\n  rules:\n    length-zero-no-unit: true\n",
        );
        let (config, issues) = Config::from_file(&path).expect("loads");
        assert!(issues.is_empty(), "{issues:?}");
        assert!(config.rules.contains_key("block-no-empty"));
        assert!(!config.rules.contains_key("length-zero-no-unit"));

        let fallback = TempDir::new("package-yaml-fallback");
        let path = fallback.write(
            "package.yaml",
            "name: x\nstylelint:\n  rules:\n    length-zero-no-unit: true\n",
        );
        let (config, issues) = Config::from_file(&path).expect("loads");
        assert!(issues.is_empty(), "{issues:?}");
        assert!(config.rules.contains_key("length-zero-no-unit"));
    }

    #[test]
    fn imports_merge_in_order_and_concatenate_arrays() {
        let dir = TempDir::new("imports-order");
        dir.write(
            "base1.json",
            r#"{ "ignoreFiles": ["a/**"], "rules": { "block-no-empty": true, "number-max-precision": 2 } }"#,
        );
        dir.write(
            "base2.json",
            r#"{ "ignoreFiles": ["b/**"], "rules": { "length-zero-no-unit": true } }"#,
        );
        let path = dir.write(
            ".stylelintrc.json",
            r#"{
                "$import": ["./base1.json", "./base2.json"],
                "ignoreFiles": ["c/**"],
                "rules": { "number-max-precision": 3 }
            }"#,
        );
        let (config, issues) = Config::from_file(&path).expect("loads");
        assert!(issues.is_empty(), "{issues:?}");
        assert_eq!(config.ignore_files, ["a/**", "b/**", "c/**"]);
        assert!(config.rules.contains_key("block-no-empty"));
        assert!(config.rules.contains_key("length-zero-no-unit"));
        assert_eq!(config.rules["number-max-precision"].primary, Some(json!(3)));
    }

    #[test]
    fn single_import_resolves_relative_to_the_importing_file() {
        let dir = TempDir::new("import-relative");
        dir.write("shared.json", r#"{ "rules": { "block-no-empty": true } }"#);
        let path = dir.write(
            "configs/.stylelintrc.json",
            r#"{ "$import": "../shared.json", "rules": { "length-zero-no-unit": true } }"#,
        );
        let (config, issues) = Config::from_file(&path).expect("loads");
        assert!(issues.is_empty(), "{issues:?}");
        assert!(config.rules.contains_key("block-no-empty"));
        assert!(config.rules.contains_key("length-zero-no-unit"));
        assert_eq!(config.base_dir(), dir.0.join("configs"));
    }

    #[test]
    fn nested_imports_are_resolved() {
        let dir = TempDir::new("import-nested");
        dir.write("c.json", r#"{ "rules": { "block-no-empty": true } }"#);
        dir.write(
            "b.json",
            r#"{ "$import": "./c.json", "rules": { "length-zero-no-unit": true } }"#,
        );
        let path = dir.write(
            "a.json",
            r#"{ "$import": "./b.json", "rules": { "number-max-precision": 2 } }"#,
        );
        let (config, issues) = Config::from_file(&path).expect("loads");
        assert!(issues.is_empty(), "{issues:?}");
        assert!(config.rules.contains_key("block-no-empty"));
        assert!(config.rules.contains_key("length-zero-no-unit"));
        assert!(config.rules.contains_key("number-max-precision"));
    }

    #[test]
    fn self_import_is_an_error() {
        let dir = TempDir::new("import-self");
        let path = dir.write("self.json", r#"{ "$import": "./self.json" }"#);
        let error = load_error(&path);
        assert!(matches!(error, ConfigError::Parse { .. }));
        assert!(error.to_string().contains("Self-import"), "{error}");
    }

    #[test]
    fn circular_imports_are_an_error() {
        let dir = TempDir::new("import-cycle");
        dir.write("b.json", r#"{ "$import": "./a.json" }"#);
        let path = dir.write("a.json", r#"{ "$import": "./b.json" }"#);
        let error = load_error(&path);
        assert!(matches!(error, ConfigError::Parse { .. }));
        let text = error.to_string();
        assert!(text.contains("Circular import"), "{text}");
        assert!(text.contains("same as 1"), "{text}");
    }

    #[test]
    fn bad_import_shapes_are_errors() {
        let dir = TempDir::new("import-shapes");
        for (name, contents) in [
            ("one.json", r#"{ "$import": 1 }"#),
            ("list.json", r#"{ "$import": [1] }"#),
            ("null.json", r#"{ "$import": null }"#),
        ] {
            let path = dir.write(name, contents);
            let error = load_error(&path);
            assert!(matches!(error, ConfigError::Parse { .. }), "{name}");
            assert!(error.to_string().contains("$import"), "{name}: {error}");
        }
    }

    #[test]
    fn missing_import_is_an_io_error() {
        let dir = TempDir::new("import-missing");
        let path = dir.write(".stylelintrc.json", r#"{ "$import": "./nope.json" }"#);
        assert!(matches!(load_error(&path), ConfigError::Io { .. }));
    }

    #[test]
    fn imported_config_must_be_non_empty_object() {
        let dir = TempDir::new("import-empty");
        dir.write("empty.json", "  \n");
        let path = dir.write("uses-empty.json", r#"{ "$import": "./empty.json" }"#);
        let error = load_error(&path);
        assert!(matches!(error, ConfigError::Parse { .. }));
        assert!(error.to_string().contains("empty"), "{error}");

        dir.write("array.json", "[]");
        let path = dir.write("uses-array.json", r#"{ "$import": "./array.json" }"#);
        assert!(matches!(load_error(&path), ConfigError::NotAnObject { .. }));
    }

    #[test]
    fn package_json_stylelint_can_import() {
        let dir = TempDir::new("import-package-stylelint");
        dir.write("base.json", r#"{ "rules": { "block-no-empty": true } }"#);
        let path = dir.write(
            PACKAGE_JSON,
            r#"{ "name": "x", "stylelint": { "$import": "./base.json", "rules": { "length-zero-no-unit": true } } }"#,
        );
        let (config, issues) = Config::from_file(&path).expect("loads");
        assert!(issues.is_empty(), "{issues:?}");
        assert!(config.rules.contains_key("block-no-empty"));
        assert!(config.rules.contains_key("length-zero-no-unit"));
    }

    #[test]
    fn importing_a_package_json_extracts_its_stylelint_key() {
        let dir = TempDir::new("import-package-file");
        dir.write(PACKAGE_JSON, PACKAGE_WITH_CONFIG);
        let path = dir.write("root.json", r#"{ "$import": "./package.json" }"#);
        let (config, issues) = Config::from_file(&path).expect("loads");
        assert!(issues.is_empty(), "{issues:?}");
        assert!(config.rules.contains_key("length-zero-no-unit"));
    }

    #[test]
    fn inline_config_resolves_against_the_given_base_dir() {
        let base = env::temp_dir().join("oxstyle-inline");
        let (config, issues) =
            Config::from_json(Value::Object(serde_json::Map::new()), &base).expect("object");
        assert!(issues.is_empty());
        assert_eq!(config.base_dir(), base);
    }

    #[test]
    fn inline_config_must_be_an_object() {
        let result = Config::from_json(Value::Array(Vec::new()), &env::temp_dir());
        assert!(matches!(result, Err(ConfigError::InlineNotAnObject)));
    }

    #[test]
    fn find_walks_up_and_returns_the_nearest_config() {
        let dir = TempDir::new("find");
        dir.write(".stylelintrc.json", RULES);
        let nested = dir.dir("a/b");
        let found = Config::find(&nested).expect("found");
        let (config, _) = Config::from_file(&found).expect("loads");
        assert!(config.rules.contains_key("length-zero-no-unit"));
        assert_eq!(config.base_dir(), dir.0);
    }

    #[test]
    fn find_prefers_the_nearest_directory() {
        let dir = TempDir::new("find-nearest");
        dir.write(".stylelintrc.json", RULES);
        let inner = dir.write("a/.stylelintrc.json", RULES);
        let nested = dir.dir("a/b");
        assert_eq!(Config::find(&nested), Some(inner));
    }

    #[test]
    fn find_resolves_parent_segments_in_the_start_path() {
        let dir = TempDir::new("find-dotdot");
        let root_config = dir.write(".stylelintrc.json", RULES);
        dir.write("x/.stylelintrc.json", RULES);
        let y = dir.dir("x/y");
        // `x/y/../..` denotes the root; walking its lexical ancestors would hit `x` first.
        let start = y.join("..").join("..");
        assert_eq!(Config::find(&start), Some(root_config));
    }

    #[test]
    fn find_accepts_a_file_as_the_starting_point() {
        let dir = TempDir::new("find-from-file");
        let config = dir.write(".stylelintrc.json", RULES);
        let file = dir.write("src/a.css", "");
        assert_eq!(Config::find(&file), Some(config));
    }

    #[test]
    fn find_in_returns_none_when_nothing_is_there() {
        let dir = TempDir::new("find-none");
        let nested = dir.dir("a/b");
        // Bounded to the three directories we created: what lies above is irrelevant.
        assert_eq!(find_in(nested.ancestors().take(3)), None);
    }

    #[test]
    fn find_recognises_every_listed_config_name() {
        for name in SEARCH_PLACES {
            let safe = name.replace(['.', '/'], "-");
            let dir = TempDir::new(&format!("name-{safe}"));
            let content = if *name == PACKAGE_JSON {
                PACKAGE_WITH_CONFIG
            } else {
                "{}"
            };
            let expected = dir.write(name, content);
            assert_eq!(find_in(once(dir.0.as_path())), Some(expected), "{name}");
        }
    }

    #[test]
    fn dedicated_config_files_are_ordered_by_priority() {
        let dir = TempDir::new("priority");
        dir.write("stylelint.config.js", "module.exports = {};");
        dir.write(".stylelintrc.json", RULES);
        let first = dir.write(".stylelintrc", RULES);
        assert_eq!(find_in(once(dir.0.as_path())), Some(first));

        dir.write(".oxstylerc.json", RULES);
        let native = dir.write(".oxstylerc", RULES);
        assert_eq!(find_in(once(dir.0.as_path())), Some(native));
    }

    #[test]
    fn oxstyle_config_names_win_over_stylelint_fallback_names() {
        let dir = TempDir::new("priority-oxstyle");
        dir.write(".stylelintrc.json", RULES);
        dir.write("stylelint.config.js", "module.exports = {};");
        let expected = dir.write(".oxstylerc.json", RULES);
        assert_eq!(find_in(once(dir.0.as_path())), Some(expected));

        let config_dir = TempDir::new("priority-oxstyle-config-dir");
        config_dir.write(".config/stylelintrc.json", RULES);
        let expected = config_dir.write(".config/oxstylerc.json", RULES);
        assert_eq!(find_in(once(config_dir.0.as_path())), Some(expected));
    }

    #[test]
    fn package_json_is_checked_before_dedicated_config_files() {
        // cosmiconfig's default searchPlaces list puts `package.json` first.
        let dir = TempDir::new("priority-package");
        let package = dir.write(PACKAGE_JSON, PACKAGE_WITH_CONFIG);
        dir.write(".stylelintrc.json", RULES);
        assert_eq!(find_in(once(dir.0.as_path())), Some(package));
    }

    #[test]
    fn config_directory_files_are_searched_before_stylelint_config() {
        let dir = TempDir::new("priority-config-dir");
        dir.write("stylelint.config.js", "module.exports = {};");
        let expected = dir.write(".config/stylelintrc.json", RULES);
        assert_eq!(find_in(once(dir.0.as_path())), Some(expected));
    }

    #[test]
    fn stylelint_config_json_is_not_a_search_place() {
        let dir = TempDir::new("no-stylelint-config-json");
        dir.write("stylelint.config.json", RULES);
        dir.write("oxstyle.config.json", RULES);
        assert_eq!(find_in(once(dir.0.as_path())), None);
    }

    #[test]
    fn find_uses_package_json_and_skips_unrelated_ones() {
        let dir = TempDir::new("find-package");
        dir.write(PACKAGE_JSON, PACKAGE_WITH_CONFIG);
        let inner = dir.dir("inner");
        fs::write(inner.join(PACKAGE_JSON), r#"{ "name": "unrelated" }"#)
            .expect("write unrelated package.json");
        let found = Config::find(&inner).expect("found");
        let (config, _) = Config::from_file(&found).expect("loads");
        assert_eq!(config.base_dir(), dir.0);
    }

    #[test]
    fn package_json_without_a_stylelint_value_is_not_a_config() {
        let dir = TempDir::new("find-dependency");
        dir.write(
            PACKAGE_JSON,
            r#"{ "devDependencies": { "stylelint": "^16.0.0" } }"#,
        );
        assert_eq!(find_in(once(dir.0.as_path())), None);

        let null = TempDir::new("find-null-value");
        null.write(PACKAGE_JSON, r#"{ "stylelint": null }"#);
        assert_eq!(find_in(once(null.0.as_path())), None);
    }

    #[test]
    fn package_json_with_non_object_stylelint_is_still_a_search_hit() {
        let dir = TempDir::new("find-string-value");
        let package = dir.write(PACKAGE_JSON, r#"{ "stylelint": "x" }"#);
        assert_eq!(find_in(once(dir.0.as_path())), Some(package.clone()));
        assert!(matches!(
            load_error(&package),
            ConfigError::NotAnObject { .. }
        ));
    }

    #[test]
    fn broken_package_json_is_returned_so_load_can_report_it() {
        let dir = TempDir::new("find-broken-package");
        let package = dir.write(PACKAGE_JSON, r#"{ "stylelint": { "#);
        assert_eq!(find_in(once(dir.0.as_path())), Some(package.clone()));
        assert!(matches!(load_error(&package), ConfigError::Parse { .. }));
    }

    #[test]
    fn package_json_with_a_bom_is_found_and_loaded() {
        let dir = TempDir::new("find-bom-package");
        dir.write(PACKAGE_JSON, &format!("\u{feff}{PACKAGE_WITH_CONFIG}"));
        let found = Config::find(&dir.0).expect("found");
        assert!(is_package_file(&found));
        assert!(Config::from_file(&found).is_ok());
    }

    #[test]
    fn empty_and_null_config_files_are_skipped() {
        let dir = TempDir::new("find-skip-empty");
        let root = dir.write(PACKAGE_JSON, PACKAGE_WITH_CONFIG);
        let inner = dir.dir("inner");
        dir.write("inner/.stylelintrc.json", "  \n");
        assert_eq!(Config::find(&inner), Some(root.clone()));

        let null_dir = TempDir::new("find-skip-null");
        let root = null_dir.write(PACKAGE_JSON, PACKAGE_WITH_CONFIG);
        let inner = null_dir.dir("inner");
        null_dir.write("inner/.stylelintrc.json", "null");
        assert_eq!(Config::find(&inner), Some(root));

        let yaml_dir = TempDir::new("find-skip-yaml-comment");
        let root = yaml_dir.write(PACKAGE_JSON, PACKAGE_WITH_CONFIG);
        let inner = yaml_dir.dir("inner");
        yaml_dir.write("inner/.stylelintrc", "# nothing here\n");
        assert_eq!(Config::find(&inner), Some(root));
    }

    #[test]
    fn empty_unsupported_files_are_skipped_by_search() {
        let dir = TempDir::new("find-empty-js");
        dir.write("stylelint.config.js", " \n");
        assert_eq!(find_in(once(dir.0.as_path())), None);
    }

    #[test]
    fn js_config_files_differ_from_stylelint_they_are_unsupported() {
        // D1: Stylelint loads JS/TS configs; oxstyle reads only JSON and YAML.
        for extension in JS_TS_EXTENSIONS {
            for prefix in ["oxstyle", "stylelint"] {
                let dir = TempDir::new(&format!("js-config-{prefix}-{extension}"));
                let path = dir.write(
                    &format!("{prefix}.config.{extension}"),
                    "export default {};",
                );
                assert!(matches!(
                    Config::from_file(&path),
                    Err(ConfigError::Unsupported { .. })
                ));
            }
        }
    }

    #[test]
    fn unsupported_config_found_on_the_way_fails_on_load() {
        let dir = TempDir::new("find-js");
        dir.write("oxstyle.config.js", "module.exports = {}");
        let found = Config::find(&dir.0).expect("found");
        assert_eq!(found, dir.0.join("oxstyle.config.js"));
        assert!(matches!(
            load_error(&found),
            ConfigError::Unsupported { .. }
        ));
    }

    #[test]
    fn config_basedir_overrides_the_config_directory() {
        let dir = TempDir::new("basedir");
        let path = dir.write(
            ".stylelintrc.json",
            r#"{ "referenceFiles": "tokens.scss",
                 "overrides": [{ "files": "*.scss", "rules": { "block-no-empty": true } }] }"#,
        );
        let base = dir.dir("shared/base");
        let (config, issues) = Config::from_file_with_basedir(&path, Some(&base)).expect("loads");
        assert!(issues.is_empty(), "{issues:?}");
        assert_eq!(config.base_dir(), base);
        assert_eq!(config.reference_files, [base.join("tokens.scss")]);
    }

    #[test]
    fn relative_extends_resolve_recursively_and_later_extends_win() {
        let dir = TempDir::new("extends-relative");
        dir.write(
            "nested/base.json",
            r#"{ "rules": {
                "block-no-empty": true,
                "length-zero-no-unit": true,
                "color-named": "always-where-possible",
                "number-max-precision": 2
            } }"#,
        );
        dir.write(
            "middle.json",
            r#"{ "extends": "./nested/base.json",
                 "rules": { "number-max-precision": 3 } }"#,
        );
        dir.write(
            "last.json",
            r#"{ "rules": {
                "block-no-empty": null,
                "number-max-precision": 4
            } }"#,
        );
        let path = dir.write(
            ".stylelintrc.json",
            r#"{ "extends": ["./middle.json", "./last.json"],
                 "rules": { "color-named": "never" } }"#,
        );
        let (config, issues) = Config::from_file(&path).expect("loads");
        assert!(issues.is_empty(), "{issues:?}");
        assert!(!config.rules.contains_key("block-no-empty"));
        assert!(config.null_rules.contains("block-no-empty"));
        assert!(config.rules.contains_key("length-zero-no-unit"));
        assert_eq!(
            config.rules["number-max-precision"].primary,
            Some(serde_json::json!(4))
        );
        assert_eq!(
            config.rules["color-named"].primary,
            Some(serde_json::json!("never"))
        );
    }

    #[test]
    fn extends_are_relative_to_config_basedir_and_rebase_ignore_files() {
        let dir = TempDir::new("extends-basedir");
        dir.write(
            "shared/base.json",
            r#"{ "ignoreFiles": "vendor/**",
                 "rules": { "block-no-empty": true } }"#,
        );
        let path = dir.write(
            "configs/.stylelintrc.json",
            r#"{ "extends": "../shared/base.json" }"#,
        );
        let (config, issues) = Config::from_file(&path).expect("loads");
        assert!(issues.is_empty(), "{issues:?}");
        assert!(config.rules.contains_key("block-no-empty"));
        assert_eq!(config.ignore_files, ["../shared/vendor/**"]);

        let other = dir.write(
            "other/.stylelintrc.json",
            r#"{ "extends": "./base-in-shared.json" }"#,
        );
        dir.write(
            "shared/base-in-shared.json",
            r#"{ "rules": { "length-zero-no-unit": true } }"#,
        );
        let (config, issues) =
            Config::from_file_with_basedir(&other, Some(&dir.0.join("shared"))).expect("loads");
        assert!(issues.is_empty(), "{issues:?}");
        assert!(config.rules.contains_key("length-zero-no-unit"));
        assert_eq!(config.base_dir(), dir.0.join("shared"));
    }

    #[test]
    fn extends_accepts_an_inline_object() {
        let dir = TempDir::new("extends-inline-object");
        let value = serde_json::json!({
            "extends": { "rules": { "block-no-empty": true } }
        });
        let (config, issues) = Config::from_json(value, &dir.0).expect("loads");
        assert!(issues.is_empty(), "{issues:?}");
        assert!(config.rules.contains_key("block-no-empty"));
    }

    #[test]
    fn extends_resolves_json_and_yaml_packages_from_node_modules_ancestors() {
        let dir = TempDir::new("extends-packages");
        dir.write(
            "node_modules/stylelint-config-json/package.json",
            r#"{ "name": "stylelint-config-json", "main": "index.json" }"#,
        );
        dir.write(
            "node_modules/stylelint-config-json/index.json",
            r#"{ "rules": { "block-no-empty": true } }"#,
        );
        dir.write(
            "node_modules/stylelint-config-yaml/package.json",
            r#"{ "name": "stylelint-config-yaml", "stylelint": { "rules": { "length-zero-no-unit": true } } }"#,
        );
        dir.write(
            "node_modules/@scope/stylelint-config/package.json",
            r#"{ "name": "@scope/stylelint-config", "exports": "./index.json" }"#,
        );
        dir.write(
            "node_modules/@scope/stylelint-config/index.json",
            r#"{ "rules": { "color-named": "never" } }"#,
        );
        let path = dir.write(
            "project/configs/.stylelintrc.json",
            r#"{ "extends": [
                "stylelint-config-json",
                "stylelint-config-yaml",
                "@scope/stylelint-config"
            ] }"#,
        );
        let (config, issues) = Config::from_file(&path).expect("loads");
        assert!(issues.is_empty(), "{issues:?}");
        assert!(config.rules.contains_key("block-no-empty"));
        assert!(config.rules.contains_key("length-zero-no-unit"));
        assert!(config.rules.contains_key("color-named"));
    }

    #[test]
    fn missing_package_extends_error_matches_stylelint() {
        let dir = TempDir::new("extends-missing-package");
        let path = dir.write(
            ".stylelintrc.json",
            r#"{ "extends": "stylelint-config-missing" }"#,
        );
        let error = load_error(&path);
        assert!(matches!(error, ConfigError::NotFound { .. }));
        assert_eq!(
            error.to_string(),
            "Could not find \"stylelint-config-missing\". Do you need to install the package, use the \"configBasedir\" option or add the filename and extension to the path?"
        );
    }

    #[test]
    fn validate_false_in_an_extended_config_skips_rule_validation() {
        let dir = TempDir::new("extends-validate");
        dir.write(
            "base.json",
            r#"{ "validate": false, "rules": { "no-such-rule": true } }"#,
        );
        let path = dir.write(".stylelintrc.json", r#"{ "extends": "./base.json" }"#);
        let (config, issues) = Config::from_file(&path).expect("loads");
        assert!(issues.is_empty(), "{issues:?}");
        assert!(config.rules.contains_key("no-such-rule"));
        assert_eq!(config.validate, Some(false));
    }

    #[test]
    fn js_extends_differ_from_stylelint_they_are_unsupported() {
        // D1: Stylelint loads JS/TS configs through its module resolver; oxstyle reads
        // JSON/YAML only and reports the unsupported format instead of executing code.
        let dir = TempDir::new("extends-js");
        dir.write("base.js", "module.exports = { rules: {} };");
        let path = dir.write(".stylelintrc.json", r#"{ "extends": "./base.js" }"#);
        assert!(matches!(load_error(&path), ConfigError::Unsupported { .. }));

        dir.write(
            "node_modules/stylelint-config-js/package.json",
            r#"{ "name": "stylelint-config-js", "main": "index.js" }"#,
        );
        dir.write(
            "node_modules/stylelint-config-js/index.js",
            "module.exports = { rules: {} };",
        );
        let path = dir.write(
            "package.json.config.json",
            r#"{ "extends": "stylelint-config-js" }"#,
        );
        assert!(matches!(load_error(&path), ConfigError::Unsupported { .. }));
    }

    #[test]
    fn path_extends_requires_the_filename_and_extension() {
        let dir = TempDir::new("extends-extension");
        dir.write("base.json", r#"{ "rules": { "block-no-empty": true } }"#);
        let path = dir.write(".stylelintrc.json", r#"{ "extends": "./base" }"#);
        assert!(matches!(load_error(&path), ConfigError::NotFound { .. }));
    }

    #[test]
    fn circular_extends_is_an_error() {
        let dir = TempDir::new("extends-cycle");
        dir.write("b.json", r#"{ "extends": "./a.json" }"#);
        let path = dir.write("a.json", r#"{ "extends": "./b.json" }"#);
        let error = load_error(&path);
        assert!(matches!(error, ConfigError::CircularExtends { .. }));
    }

    fn primary(config: &Config, path: &Path, rule: &str) -> Value {
        let printed = config.print_value(path);
        printed["rules"][rule].clone()
    }

    #[test]
    fn matching_override_extends_apply_after_root_extends() {
        let dir = TempDir::new("extends-override-priority");
        dir.write(
            "precision-4.json",
            r#"{ "rules": { "number-max-precision": 4 } }"#,
        );
        dir.write(
            "precision-8.json",
            r#"{ "rules": { "number-max-precision": 8 } }"#,
        );
        let base = dir.0.clone();
        let file = base.join("style.css");

        let from_override = serde_json::json!({
            "extends": [base.join("precision-4.json")],
            "overrides": [{ "files": ["*.css"], "extends": [base.join("precision-8.json")] }]
        });
        let (config, issues) = Config::from_json(from_override, &base).expect("loads");
        assert!(issues.is_empty(), "{issues:?}");
        assert_eq!(
            primary(&config, &file, "number-max-precision"),
            serde_json::json!([8])
        );

        let own_rule_wins = serde_json::json!({
            "extends": [base.join("precision-4.json")],
            "rules": { "number-max-precision": 1 },
            "overrides": [{ "files": ["*.css"], "extends": [base.join("precision-8.json")] }]
        });
        let (config, _) = Config::from_json(own_rule_wins, &base).expect("loads");
        assert_eq!(
            primary(&config, &file, "number-max-precision"),
            serde_json::json!([1])
        );

        let override_rule_wins = serde_json::json!({
            "extends": [base.join("precision-4.json")],
            "rules": { "number-max-precision": 1 },
            "overrides": [{
                "files": ["*.css"],
                "extends": [base.join("precision-8.json")],
                "rules": { "number-max-precision": 2 }
            }]
        });
        let (config, _) = Config::from_json(override_rule_wins, &base).expect("loads");
        assert_eq!(
            primary(&config, &file, "number-max-precision"),
            serde_json::json!([2])
        );
    }

    #[test]
    fn override_extends_can_reference_a_config_with_its_own_overrides() {
        let dir = TempDir::new("extends-override-nested");
        dir.write(
            "simple-rule.json",
            r#"{ "rules": { "color-named": "always-where-possible" } }"#,
        );
        dir.write(
            "extending-simple-rule.json",
            r#"{ "extends": "./simple-rule.json",
                 "rules": { "block-no-empty": true },
                 "overrides": [{ "files": ["*.css"], "rules": { "color-named": "never" } }] }"#,
        );
        let path = dir.write(
            "extends-in-overrides.json",
            r#"{ "rules": {},
                 "overrides": [{
                     "files": ["*.css"],
                     "extends": "./extending-simple-rule.json"
                 }] }"#,
        );
        let (config, issues) = Config::from_file(&path).expect("loads");
        assert!(issues.is_empty(), "{issues:?}");
        let file = dir.0.join("style.css");
        assert_eq!(
            primary(&config, &file, "block-no-empty"),
            serde_json::json!([true])
        );
        assert_eq!(
            primary(&config, &file, "color-named"),
            serde_json::json!(["never"])
        );
    }

    #[test]
    fn root_own_rules_beat_overrides_from_extended_configs() {
        let dir = TempDir::new("extends-child-override");
        dir.write(
            "base.json",
            r#"{ "rules": { "length-zero-no-unit": true },
                 "overrides": [{ "files": ["*.css"], "rules": { "block-no-empty": null } }] }"#,
        );
        let path = dir.write(
            ".stylelintrc.json",
            r#"{ "extends": "./base.json",
                 "rules": { "block-no-empty": true } }"#,
        );
        let (config, issues) = Config::from_file(&path).expect("loads");
        assert!(issues.is_empty(), "{issues:?}");
        assert_eq!(
            primary(&config, &dir.0.join("style.css"), "block-no-empty"),
            serde_json::json!([true])
        );
    }

    #[test]
    fn standard_config_enables_the_standard_preset() {
        let config = Config::standard();
        assert!(config.rules.len() > 40);
        assert!(config.overrides.is_empty());
        assert!(config.ignore_files.is_empty());
    }

    #[test]
    fn from_json_str_reports_malformed_json_as_an_error() {
        assert!(Config::from_json_str("{").is_err());
    }

    #[test]
    #[should_panic(expected = "invalid test config")]
    fn from_json_str_panics_on_invalid_rule_configuration() {
        let _ = Config::from_json_str(r#"{ "rules": { "no-such-rule": true } }"#);
    }
}
