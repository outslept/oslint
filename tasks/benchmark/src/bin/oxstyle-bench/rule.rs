//! Single-rule benchmark over local files or cached remote stylesheets.

use std::{
    fs,
    io::Read as _,
    path::{Path, PathBuf},
    time::Instant,
};

use oxstyle::{LintPatch, LintSettings, LoadedConfig, file_kind::syntax_from_name, lint_source};
use serde_json::{Map, Value, json};

const WARMUP_ITERATIONS: usize = 5;
const MEASURED_ITERATIONS: usize = 50;
const DUPLICATE_SOURCE_N_TIMES: usize = 5;

pub struct RuleArgs {
    pub rule: String,
    pub options: String,
    pub sources: Vec<String>,
    pub config: Option<String>,
}

fn parse_rule_option(raw: &str) -> Result<Value, String> {
    let trimmed = raw.trim();
    let looks_json = trimmed.starts_with('[')
        || trimmed.starts_with('{')
        || trimmed == "true"
        || trimmed == "false"
        || trimmed.parse::<f64>().is_ok();
    if looks_json {
        serde_json::from_str(trimmed).map_err(|error| format!("invalid JSON option: {error}"))
    } else {
        Ok(Value::String(trimmed.to_owned()))
    }
}

fn source_cache_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/benchmark-inputs")
}

fn read_source(source: &str) -> Result<String, String> {
    if source.starts_with("http://") || source.starts_with("https://") {
        let file_name = source
            .rsplit('/')
            .next()
            .filter(|name| !name.is_empty())
            .unwrap_or("source.css")
            .chars()
            .map(|character| {
                if character.is_ascii_alphanumeric() || matches!(character, '.' | '-' | '_') {
                    character
                } else {
                    '_'
                }
            })
            .collect::<String>();
        let path = source_cache_dir().join(format!("rule-{file_name}"));
        if let Ok(text) = fs::read_to_string(&path) {
            return Ok(text);
        }
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .map_err(|error| format!("failed to create {}: {error}", parent.display()))?;
        }
        let mut response = ureq::get(source)
            .call()
            .map_err(|error| format!("failed to fetch {source}: {error}"))?;
        let mut text = String::new();
        response
            .body_mut()
            .as_reader()
            .read_to_string(&mut text)
            .map_err(|error| format!("failed to read {source}: {error}"))?;
        fs::write(&path, &text)
            .map_err(|error| format!("failed to cache {}: {error}", path.display()))?;
        Ok(text)
    } else {
        fs::read_to_string(source).map_err(|error| format!("failed to read {source}: {error}"))
    }
}

pub fn run_rule(args: &RuleArgs) -> Result<(), String> {
    let options = parse_rule_option(&args.options)?;
    let mut rules = Map::new();
    rules.insert(args.rule.clone(), options);

    let mut settings = LintSettings::default();
    if let Some(extra) = &args.config {
        let value: Value = serde_json::from_str(extra)
            .map_err(|error| format!("invalid --config JSON: {error}"))?;
        let Value::Object(mut table) = value else {
            return Err("--config must be a JSON object".to_owned());
        };
        if let Some(value) = table.remove("rules") {
            let Value::Object(extra_rules) = value else {
                return Err("--config rules must be an object".to_owned());
            };
            for (name, value) in extra_rules {
                rules.insert(name, value);
            }
        }
        if let Some(value) = table.remove("fix") {
            settings.fix = match value {
                Value::Bool(true) => Some(oxstyle::runner::FixMode::Strict),
                Value::Bool(false) | Value::Null => None,
                Value::String(mode) if mode == "lax" => Some(oxstyle::runner::FixMode::Lax),
                Value::String(mode) if mode == "strict" => Some(oxstyle::runner::FixMode::Strict),
                _ => return Err("--config fix must be a boolean, \"strict\" or \"lax\"".to_owned()),
            };
        }
        if let Some(value) = table.remove("quiet") {
            settings.quiet = value
                .as_bool()
                .ok_or_else(|| "--config quiet must be a boolean".to_owned())?;
        }
        if let Some(value) = table.remove("customSyntax") {
            let name = value
                .as_str()
                .ok_or_else(|| "--config customSyntax must be a string".to_owned())?;
            settings.custom_syntax = Some(
                syntax_from_name(name)
                    .ok_or_else(|| format!("unsupported customSyntax: {name}"))?,
            );
        }
        if let Some(value) = table.remove("computeEditInfo") {
            settings.compute_edit_info = value
                .as_bool()
                .ok_or_else(|| "--config computeEditInfo must be a boolean".to_owned())?;
        }
        for key in ["cache", "formatter"] {
            table.remove(key);
        }
        if !table.is_empty() {
            let keys: Vec<String> = table.keys().cloned().collect();
            return Err(format!("unsupported --config keys: {}", keys.join(", ")));
        }
    }

    let config_value = json!({ "rules": Value::Object(rules) });
    let cwd = std::env::current_dir().map_err(|error| format!("cannot read cwd: {error}"))?;
    let config = LoadedConfig::from_json(config_value, &cwd, LintPatch::default())
        .map_err(|error| format!("invalid configuration: {error}"))?;
    let errors: Vec<String> = config
        .issues()
        .iter()
        .filter(|issue| issue.is_error())
        .map(ToString::to_string)
        .collect();
    if !errors.is_empty() {
        return Err(format!("invalid configuration: {}", errors.join("; ")));
    }
    for issue in config.issues() {
        eprintln!("warning: {issue}");
    }

    let mut contents = Vec::with_capacity(args.sources.len());
    for source in &args.sources {
        contents.push(read_source(source)?);
    }
    let joined = contents.join("\n\n");
    let mut css = String::new();
    for _ in 0..DUPLICATE_SOURCE_N_TIMES {
        css.push_str(&joined);
        css.push_str("\n\n");
    }
    println!(
        "Sources: {} (x{DUPLICATE_SOURCE_N_TIMES})",
        args.sources.join(", ")
    );

    let lint = |source: &str| lint_source(source, None, &config, settings).warnings.len();
    let initial_warnings = lint(&css);
    println!("Warnings: {initial_warnings}");

    for _ in 0..WARMUP_ITERATIONS {
        let _ = lint(&css);
    }
    let mut durations = Vec::with_capacity(MEASURED_ITERATIONS);
    for _ in 0..MEASURED_ITERATIONS {
        let start = Instant::now();
        let _ = lint(&css);
        durations.push(start.elapsed().as_secs_f64() * 1000.0);
    }
    let mean = durations.iter().sum::<f64>() / durations.len() as f64;
    let variance = durations
        .iter()
        .map(|duration| (duration - mean).powi(2))
        .sum::<f64>()
        / durations.len() as f64;
    println!("Mean: {mean:.3} ms");
    println!("Deviation: {:.3} ms", variance.sqrt());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_parse_as_json_or_bare_strings() {
        assert_eq!(parse_rule_option("lower").expect("string"), json!("lower"));
        assert_eq!(
            parse_rule_option("[\"lower\", {\"camelCaseSvgKeywords\": true}]").expect("array"),
            json!(["lower", {"camelCaseSvgKeywords": true}])
        );
        assert_eq!(parse_rule_option("true").expect("bool"), json!(true));
        assert_eq!(parse_rule_option("3").expect("number"), json!(3));
        assert!(parse_rule_option("[").is_err());
    }
}
