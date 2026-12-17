//! Resolving `extends`: built-in presets, JSON/YAML config files and JSON/YAML
//! packages. The resolver works on raw config objects before `raw::build` parses
//! them into [`super::Config`].
//!
//! The result keeps the config hierarchy instead of flattening it: a config has its
//! own fields, its extended configs in order, and its override entries (each with an
//! optional list of extended configs of its own). That shape mirrors Stylelint's
//! `extendConfig`/`applyOverrides` pipeline, where own fields beat all extended
//! configs and matching overrides contribute both their own fields and their
//! `extends` list.

use std::path::{Component, Path, PathBuf};

use serde_json::{Map, Value};

use super::{load, presets};
use crate::{config::model::ConfigError, diagnostic::Issue};

/// A raw config node after resolving its `extends` targets.
pub(super) struct RawNode {
    /// Fields written in this config (without `extends` and `overrides`).
    pub(super) own: Map<String, Value>,
    /// Extended configs in application order; later entries win over earlier ones.
    pub(super) extends: Vec<RawNode>,
    /// Override entries written in this config.
    pub(super) overrides: Vec<RawOverride>,
    /// A non-array `overrides` value, reported by the parser.
    pub(super) overrides_shape_error: Option<Value>,
}

/// One entry of an `overrides` array.
pub(super) enum RawOverride {
    Entry {
        own: Map<String, Value>,
        extends: Vec<RawNode>,
    },
    Invalid(Value),
}

impl RawNode {
    /// A serializable view of the resolved tree, used as part of the cache fingerprint.
    pub(super) fn to_value(&self) -> Value {
        let mut object = self.own.clone();
        if !self.extends.is_empty() {
            object.insert(
                "extends".into(),
                Value::Array(self.extends.iter().map(Self::to_value).collect()),
            );
        }
        if let Some(error) = &self.overrides_shape_error {
            object.insert("overrides".into(), error.clone());
        } else if !self.overrides.is_empty() {
            object.insert(
                "overrides".into(),
                Value::Array(
                    self.overrides
                        .iter()
                        .map(|entry| match entry {
                            RawOverride::Entry { own, extends } => {
                                let mut object = own.clone();
                                if !extends.is_empty() {
                                    object.insert(
                                        "extends".into(),
                                        Value::Array(extends.iter().map(Self::to_value).collect()),
                                    );
                                }
                                Value::Object(object)
                            }
                            RawOverride::Invalid(value) => value.clone(),
                        })
                        .collect(),
                ),
            );
        }
        Value::Object(object)
    }
}

enum ExtendSource {
    Lookup(String),
    Inline(Map<String, Value>),
}

/// Resolves all `extends` and `overrides[].extends` of a root config table.
pub(super) fn resolve_root(
    table: Map<String, Value>,
    root_dir: &Path,
    cwd: &Path,
    stack: &mut Vec<PathBuf>,
) -> Result<(RawNode, Vec<Issue>), ConfigError> {
    let mut issues = Vec::new();
    let node = resolve_node(table, root_dir, root_dir, cwd, stack, &mut issues)?;
    Ok((node, issues))
}

fn resolve_node(
    mut table: Map<String, Value>,
    dir: &Path,
    root_dir: &Path,
    cwd: &Path,
    stack: &mut Vec<PathBuf>,
    issues: &mut Vec<Issue>,
) -> Result<RawNode, ConfigError> {
    rebase_top_level_paths(&mut table, dir, root_dir);

    let mut overrides = Vec::new();
    let mut overrides_shape_error = None;
    match table.remove("overrides") {
        None => {}
        Some(Value::Array(items)) => {
            let mut index = 0;
            for item in items {
                let Value::Object(mut entry) = item else {
                    overrides.push(RawOverride::Invalid(item));
                    index += 1;
                    continue;
                };
                let prefix = format!("overrides[{index}].extends");
                let sources = take_extends(&mut entry, &prefix, issues);
                let mut extends = Vec::with_capacity(sources.len());
                for source in sources {
                    extends.push(resolve_source(source, dir, root_dir, cwd, stack, issues)?);
                }
                rebase_override_paths(&mut entry, dir, root_dir);
                overrides.push(RawOverride::Entry {
                    own: entry,
                    extends,
                });
                index += 1;
            }
        }
        Some(other) => overrides_shape_error = Some(other),
    }

    let sources = take_extends(&mut table, "extends", issues);
    let mut extends = Vec::with_capacity(sources.len());
    for source in sources {
        extends.push(resolve_source(source, dir, root_dir, cwd, stack, issues)?);
    }

    Ok(RawNode {
        own: table,
        extends,
        overrides,
        overrides_shape_error,
    })
}

fn resolve_source(
    source: ExtendSource,
    dir: &Path,
    root_dir: &Path,
    cwd: &Path,
    stack: &mut Vec<PathBuf>,
    issues: &mut Vec<Issue>,
) -> Result<RawNode, ConfigError> {
    match source {
        ExtendSource::Lookup(lookup) => resolve_lookup(&lookup, dir, root_dir, cwd, stack, issues),
        ExtendSource::Inline(map) => resolve_node(map, dir, root_dir, cwd, stack, issues),
    }
}

fn take_extends(
    table: &mut Map<String, Value>,
    path_prefix: &str,
    issues: &mut Vec<Issue>,
) -> Vec<ExtendSource> {
    let Some(value) = table.remove("extends") else {
        return Vec::new();
    };
    let mut out = Vec::new();
    match value {
        Value::String(lookup) => out.push(ExtendSource::Lookup(lookup)),
        Value::Object(map) => out.push(ExtendSource::Inline(map)),
        Value::Array(items) => {
            for (index, item) in items.into_iter().enumerate() {
                match item {
                    Value::String(lookup) => out.push(ExtendSource::Lookup(lookup)),
                    Value::Object(map) => out.push(ExtendSource::Inline(map)),
                    _ => issues.push(Issue::error(
                        format!("{path_prefix}[{index}]"),
                        "must be a string",
                    )),
                }
            }
        }
        _ => issues.push(Issue::error(
            path_prefix,
            "must be a string or array of strings",
        )),
    }
    out
}

fn resolve_lookup(
    lookup: &str,
    dir: &Path,
    root_dir: &Path,
    cwd: &Path,
    stack: &mut Vec<PathBuf>,
    issues: &mut Vec<Issue>,
) -> Result<RawNode, ConfigError> {
    if let Some(found) = presets::lookup(lookup) {
        let Value::Object(map) = presets::value(found.preset) else {
            unreachable!("a built-in preset is always an object");
        };
        return resolve_node(map, dir, root_dir, cwd, stack, issues);
    }

    let path = load::resolve_extend_target(lookup, dir, cwd)?;
    if stack.iter().any(|entry| entry == &path) {
        return Err(ConfigError::CircularExtends { path });
    }
    stack.push(path.clone());
    let result = (|| {
        let mut import_stack = vec![path.clone()];
        let Some(value) = load::load_value(&path, &mut import_stack)? else {
            return Ok(RawNode {
                own: Map::new(),
                extends: Vec::new(),
                overrides: Vec::new(),
                overrides_shape_error: None,
            });
        };
        let Value::Object(map) = value else {
            return Err(ConfigError::NotAnObject { path: path.clone() });
        };
        let child_dir = load::parent_of(&path);
        resolve_node(map, &child_dir, root_dir, cwd, stack, issues)
    })();
    stack.pop();
    result
}

fn rebase_top_level_paths(table: &mut Map<String, Value>, dir: &Path, root_dir: &Path) {
    if dir == root_dir {
        return;
    }
    for key in ["ignoreFiles", "referenceFiles"] {
        if let Some(value) = table.get_mut(key) {
            rebase_field(value, dir, root_dir, key == "ignoreFiles");
        }
    }
}

/// Override `files` globs are deliberately not rebased: Stylelint matches every
/// `overrides[].files` glob, including those from extended configs, against the root
/// config directory. `referenceFiles`, on the other hand, are absolutized against the
/// directory of the config that declared them.
fn rebase_override_paths(table: &mut Map<String, Value>, dir: &Path, root_dir: &Path) {
    if dir == root_dir {
        return;
    }
    if let Some(value) = table.get_mut("referenceFiles") {
        rebase_field(value, dir, root_dir, false);
    }
}

fn rebase_field(value: &mut Value, dir: &Path, root_dir: &Path, ignore_files: bool) {
    match value {
        Value::String(_) => rebase_string_or_array(value, dir, root_dir),
        Value::Array(items) => {
            for item in items {
                if item.is_string() {
                    rebase_string_or_array(item, dir, root_dir);
                }
            }
        }
        Value::Object(object) if !ignore_files => {
            if let Some(files) = object.get_mut("files") {
                rebase_field(files, dir, root_dir, false);
            }
        }
        _ => {}
    }
}

fn rebase_string_or_array(value: &mut Value, dir: &Path, root_dir: &Path) {
    match value {
        Value::String(pattern) => {
            *pattern = rebase_glob(pattern, dir, root_dir);
        }
        Value::Array(items) => {
            for item in items {
                if let Value::String(pattern) = item {
                    *pattern = rebase_glob(pattern, dir, root_dir);
                }
            }
        }
        _ => {}
    }
}

fn rebase_glob(pattern: &str, dir: &Path, root_dir: &Path) -> String {
    let (negated, positive) = match pattern.strip_prefix('!') {
        Some(rest) => (true, rest),
        None => (false, pattern),
    };
    let path = Path::new(positive);
    let absolute = if path.is_absolute() {
        normalize_lexical(path)
    } else {
        normalize_lexical(&dir.join(path))
    };
    let relative = relative_path(root_dir, &absolute);
    if negated {
        format!("!{relative}")
    } else {
        relative
    }
}

fn relative_path(base: &Path, target: &Path) -> String {
    let base = normalize_lexical(base);
    let target = normalize_lexical(target);
    let base_components: Vec<_> = base.components().collect();
    let target_components: Vec<_> = target.components().collect();
    if base_components.first() != target_components.first() {
        return target.to_string_lossy().replace('\\', "/");
    }
    let common = base_components
        .iter()
        .zip(&target_components)
        .take_while(|(left, right)| left == right)
        .count();
    let mut relative = PathBuf::new();
    for _ in common..base_components.len() {
        relative.push("..");
    }
    for component in &target_components[common..] {
        relative.push(component.as_os_str());
    }
    let text = relative.to_string_lossy().replace('\\', "/");
    if text.is_empty() {
        ".".to_owned()
    } else {
        text
    }
}

fn normalize_lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => match out.components().next_back() {
                Some(Component::Normal(_)) => {
                    out.pop();
                }
                Some(Component::RootDir | Component::Prefix(_)) => {}
                _ => out.push(Component::ParentDir),
            },
            other => out.push(other.as_os_str()),
        }
    }
    if out.as_os_str().is_empty() {
        out.push(".");
    }
    out
}
