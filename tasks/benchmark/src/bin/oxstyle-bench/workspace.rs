//! Deterministic synthetic workspace generation for system benchmarks.

use std::{
    fs,
    path::{Path, PathBuf},
};

use serde_json::{Map, Value, json};

use super::config::{
    AVAILABLE_RULES, CSS_TEMPLATES, REFERENCE_FILE_TEMPLATE, WorkspaceSizeConfig, size_config,
};

const DEFAULT_SEED: u32 = 0x6c69_6e74; // "lint"
const DIR_NAMES: [&str; 7] = [
    "components",
    "features",
    "layouts",
    "pages",
    "shared",
    "styles",
    "utils",
];
const PREFIXES: [&str; 9] = [
    "app", "common", "core", "feature", "layout", "page", "shared", "ui", "widget",
];
const SUFFIXES: [&str; 20] = [
    "alert",
    "badge",
    "banner",
    "button",
    "card",
    "container",
    "footer",
    "form",
    "header",
    "hero",
    "list",
    "menu",
    "modal",
    "nav",
    "panel",
    "section",
    "sidebar",
    "table",
    "tag",
    "wrapper",
];

pub struct Workspace {
    pub path: PathBuf,
    pub config_path: PathBuf,
    pub size: String,
    pub config: WorkspaceSizeConfig,
}

/// Small deterministic PRNG matching the reference generator's mulberry32 stream.
pub struct SeededRandom {
    state: u32,
}

impl SeededRandom {
    #[must_use]
    pub const fn new(seed: u32) -> Self {
        Self { state: seed }
    }

    pub fn next(&mut self) -> f64 {
        self.state = self.state.wrapping_add(0x6d2b_79f5);
        let mut t = self.state ^ (self.state >> 15);
        t = t.wrapping_mul(1 | t);
        t ^= t.wrapping_add((t ^ (t >> 7)).wrapping_mul(61 | t));
        f64::from(t ^ (t >> 14)) / 4_294_967_296.0
    }

    fn index(&mut self, len: usize) -> usize {
        (self.next() * len as f64) as usize % len
    }
}

fn generate_directory_tree(
    base: &Path,
    depth: usize,
    max_depth: usize,
    dirs_per_level: usize,
) -> Result<Vec<PathBuf>, String> {
    let mut dirs = vec![base.to_path_buf()];
    if depth >= max_depth {
        return Ok(dirs);
    }
    for name in DIR_NAMES.iter().take(dirs_per_level.min(DIR_NAMES.len())) {
        let path = base.join(name);
        fs::create_dir_all(&path)
            .map_err(|error| format!("failed to create {}: {error}", path.display()))?;
        dirs.extend(generate_directory_tree(
            &path,
            depth + 1,
            max_depth,
            dirs_per_level.saturating_sub(1),
        )?);
    }
    Ok(dirs)
}

fn extensions_for(syntaxes: usize) -> Vec<&'static str> {
    match syntaxes {
        0 => vec![".css"],
        1 => vec![".css", ".scss"],
        2 => vec![".css", ".scss", ".less"],
        _ => vec![".css", ".scss", ".less", ".pcss"],
    }
}

fn rule_setting(rule: &str) -> Value {
    if rule == "font-family-name-quotes" {
        json!("always-unless-keyword")
    } else if rule == "color-hex-length" {
        json!("short")
    } else if rule == "declaration-property-max-values" {
        json!({ "margin": 2 })
    } else if rule == "selector-max-specificity" {
        json!("0,1,0")
    } else if matches!(rule, "value-keyword-case" | "function-name-case") {
        json!("lower")
    } else if matches!(rule, "color-hex-alpha" | "color-named") || rule.contains("-quotes") {
        json!("never")
    } else if rule.contains("-before") {
        json!("always")
    } else if rule.contains("max-") || rule.contains("min-") {
        json!(3)
    } else if rule.contains("-list") || rule.contains("-notation") {
        Value::Null
    } else {
        Value::Bool(true)
    }
}

fn preset_names(count: usize) -> Vec<Value> {
    let names = [
        "stylelint-config-standard",
        "stylelint-config-recommended",
        "stylelint-config-standard-scss",
    ];
    names
        .iter()
        .take(count.min(names.len()))
        .map(|name| Value::String((*name).to_owned()))
        .collect()
}

fn generate_config(
    workspace: &Path,
    config: &WorkspaceSizeConfig,
    files: &[PathBuf],
    extensions: &[&str],
) -> Result<Value, String> {
    let selected: Vec<&str> = AVAILABLE_RULES.iter().take(config.rules).copied().collect();
    let mut rules = Map::new();
    for rule in &selected {
        rules.insert((*rule).to_owned(), rule_setting(rule));
    }

    let mut root = Map::new();
    if config.extends > 0 {
        root.insert(
            "extends".to_owned(),
            Value::Array(preset_names(config.extends)),
        );
    }
    root.insert("rules".to_owned(), Value::Object(rules.clone()));

    if config.reference_files > 0 {
        let mut unique_extensions: Vec<&str> = Vec::new();
        for extension in extensions {
            if !unique_extensions.contains(extension) {
                unique_extensions.push(extension);
            }
        }
        let patterns: Vec<Value> = unique_extensions
            .iter()
            .map(|extension| Value::String(format!("src/tokens/*{extension}")))
            .collect();
        root.insert("referenceFiles".to_owned(), Value::Array(patterns));
    }

    if config.overrides > 0 && !files.is_empty() && !selected.is_empty() {
        let directories: Vec<&str> = DIR_NAMES
            .iter()
            .take(config.dirs_per_level.min(DIR_NAMES.len()))
            .copied()
            .collect();
        let mut patterns = vec!["**/*.css".to_owned()];
        for directory in &directories {
            for extension in extensions {
                patterns.push(format!("**/{directory}/**/*{extension}"));
            }
        }
        let mut by_pattern: Vec<(String, Map<String, Value>)> = Vec::new();
        for index in 0..config.overrides {
            let pattern = &patterns[index % patterns.len()];
            let slot = by_pattern
                .iter()
                .position(|(existing, _)| existing == pattern)
                .unwrap_or_else(|| {
                    by_pattern.push((pattern.clone(), Map::new()));
                    by_pattern.len() - 1
                });
            let override_rules = &mut by_pattern[slot].1;
            for offset in 0..selected.len().min(3) {
                let rule = selected[(index + offset) % selected.len()];
                match rules.get(rule) {
                    Some(Value::Bool(true)) => {
                        override_rules.insert(rule.to_owned(), Value::Null);
                    }
                    Some(Value::Null) if rule.contains("no-") => {
                        override_rules.insert(rule.to_owned(), Value::Bool(true));
                    }
                    _ => {}
                }
            }
        }
        let overrides: Vec<Value> = by_pattern
            .into_iter()
            .map(|(pattern, rules)| {
                json!({
                    "files": [pattern],
                    "rules": Value::Object(rules),
                })
            })
            .collect();
        root.insert("overrides".to_owned(), Value::Array(overrides));
    }

    let _ = workspace;
    Ok(Value::Object(root))
}

pub fn generate_workspace(
    workspace_path: &Path,
    size: &str,
    logger: &dyn Fn(&str),
) -> Result<Workspace, String> {
    let config = size_config(size).ok_or_else(|| format!("unknown workspace size: {size}"))?;
    logger(&format!("  Generating {} workspace...", config.name));

    if workspace_path.exists() {
        fs::remove_dir_all(workspace_path).map_err(|error| {
            format!(
                "failed to remove old workspace {}: {error}",
                workspace_path.display()
            )
        })?;
    }
    fs::create_dir_all(workspace_path).map_err(|error| {
        format!(
            "failed to create workspace {}: {error}",
            workspace_path.display()
        )
    })?;

    let src_dir = workspace_path.join("src");
    fs::create_dir_all(&src_dir)
        .map_err(|error| format!("failed to create {}: {error}", src_dir.display()))?;
    let directories =
        generate_directory_tree(&src_dir, 0, config.max_depth, config.dirs_per_level)?;
    let extensions = extensions_for(config.syntaxes);

    let mut random = SeededRandom::new(DEFAULT_SEED);
    let mut files = Vec::new();
    if config.reference_files > 0 {
        let tokens_dir = src_dir.join("tokens");
        fs::create_dir_all(&tokens_dir)
            .map_err(|error| format!("failed to create {}: {error}", tokens_dir.display()))?;
        for index in 0..config.reference_files {
            let extension = extensions[index % extensions.len()];
            let name = format!("tokens-{index}");
            let path = tokens_dir.join(format!("{name}{extension}"));
            let content = REFERENCE_FILE_TEMPLATE.replace("{{name}}", &name);
            fs::write(&path, content)
                .map_err(|error| format!("failed to write {}: {error}", path.display()))?;
            files.push(path);
        }
    }

    let files_per_dir = config.files.div_ceil(directories.len().max(1));
    for directory in &directories {
        let remaining = config.files.saturating_sub(files.len());
        if remaining == 0 {
            break;
        }
        let count = files_per_dir.min(remaining);
        for _ in 0..count {
            let name = format!(
                "{}-{}-{}",
                PREFIXES[random.index(PREFIXES.len())],
                SUFFIXES[random.index(SUFFIXES.len())],
                random.index(1000)
            );
            let extension = extensions[random.index(extensions.len())];
            let template = CSS_TEMPLATES[random.index(CSS_TEMPLATES.len())];
            let path = directory.join(format!("{name}{extension}"));
            fs::write(&path, template.replace("{{name}}", &name))
                .map_err(|error| format!("failed to write {}: {error}", path.display()))?;
            files.push(path);
        }
    }

    let root_config = generate_config(workspace_path, &config, &files, &extensions)?;
    let config_path = workspace_path.join("stylelint.config.json");
    let config_text = serde_json::to_string_pretty(&root_config)
        .map_err(|error| format!("failed to serialize config: {error}"))?;
    fs::write(&config_path, format!("{config_text}\n"))
        .map_err(|error| format!("failed to write {}: {error}", config_path.display()))?;

    logger(&format!(
        "    Created {} files in {} directories ({} rules, {} overrides, {} reference files)",
        files.len(),
        directories.len(),
        config.rules,
        config.overrides,
        config.reference_files
    ));

    Ok(Workspace {
        path: workspace_path.to_path_buf(),
        config_path,
        size: size.to_owned(),
        config,
    })
}

pub fn existing_workspace(workspace_path: &Path, size: &str) -> Result<Workspace, String> {
    let config = size_config(size).ok_or_else(|| format!("unknown workspace size: {size}"))?;
    let config_path = workspace_path.join("stylelint.config.json");
    if !config_path.exists() {
        return Err(format!(
            "workspace {} is missing; run without --benchmark-only first",
            workspace_path.display()
        ));
    }
    Ok(Workspace {
        path: workspace_path.to_path_buf(),
        config_path,
        size: size.to_owned(),
        config,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_generator_is_deterministic() {
        let mut first = SeededRandom::new(DEFAULT_SEED);
        let mut second = SeededRandom::new(DEFAULT_SEED);
        for _ in 0..100 {
            assert_eq!(first.next().to_bits(), second.next().to_bits());
        }
    }

    #[test]
    fn small_workspace_has_the_requested_number_of_files() {
        let dir = std::env::temp_dir().join(format!(
            "oxstyle-bench-workspace-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        let workspace = generate_workspace(&dir, "small", &|_| {}).expect("workspace");
        fn count_files(dir: &Path) -> usize {
            fs::read_dir(dir)
                .expect("read dir")
                .map(|entry| {
                    let path = entry.expect("entry").path();
                    if path.is_dir() { count_files(&path) } else { 1 }
                })
                .sum()
        }
        assert_eq!(count_files(&workspace.path.join("src")), 20);
        let config: Value =
            serde_json::from_str(&fs::read_to_string(&workspace.config_path).expect("config"))
                .expect("json");
        assert!(
            config["rules"]
                .as_object()
                .is_some_and(|rules| rules.len() == 10)
        );
        fs::remove_dir_all(&dir).expect("cleanup");
    }
}
