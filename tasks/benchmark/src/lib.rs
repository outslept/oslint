//! Shared inputs and harness re-exports for oslint benchmarks.
//!
//! Like the oxc benchmarks, real-world inputs are pinned by URL and cached in
//! `target/benchmark-inputs` on first use, so repeated runs are offline.

use std::{
    fs,
    io::Read as _,
    path::{Path, PathBuf},
};

pub use criterion::{BenchmarkId, Criterion, black_box, criterion_group, criterion_main};
use oslint::{LintPatch, Syntax, project::LoadedConfig};

pub struct BenchmarkFile {
    pub name: String,
    pub source: String,
    pub syntax: Syntax,
}

const INPUTS: &[(&str, &str, Syntax)] = &[
    (
        "normalize.css",
        "https://cdn.jsdelivr.net/npm/normalize.css@8.0.1/normalize.css",
        Syntax::Css,
    ),
    (
        "bootstrap-reboot.css",
        "https://cdn.jsdelivr.net/npm/bootstrap@5.3.8/dist/css/bootstrap-reboot.css",
        Syntax::Css,
    ),
    (
        "github-markdown.css",
        "https://cdn.jsdelivr.net/npm/github-markdown-css@5.8.1/github-markdown.css",
        Syntax::Css,
    ),
    (
        "bootstrap-grid.css",
        "https://cdn.jsdelivr.net/npm/bootstrap@5.3.8/dist/css/bootstrap-grid.css",
        Syntax::Css,
    ),
    (
        "bootstrap-v5-variables.scss",
        "https://cdn.jsdelivr.net/gh/twbs/bootstrap@v5.3.8/scss/_variables.scss",
        Syntax::Scss,
    ),
    (
        "bootstrap-v5-reboot.scss",
        "https://cdn.jsdelivr.net/gh/twbs/bootstrap@v5.3.8/scss/_reboot.scss",
        Syntax::Scss,
    ),
    (
        "bootstrap-v3-scaffolding.less",
        "https://cdn.jsdelivr.net/gh/twbs/bootstrap@v3.4.1/less/scaffolding.less",
        Syntax::Less,
    ),
    (
        "bulma-card.sass",
        "https://cdn.jsdelivr.net/npm/bulma@0.9.4/sass/components/card.sass",
        Syntax::Sass,
    ),
];

/// The standard preset matching a file's syntax, including plugin rules.
pub fn config_for(syntax: Syntax) -> LoadedConfig {
    let preset = match syntax {
        Syntax::Css => "stylelint-config-standard",
        Syntax::Scss | Syntax::Sass => "stylelint-config-standard-scss",
        Syntax::Less => "stylelint-config-standard-less",
    };
    let value = serde_json::json!({ "extends": preset });
    LoadedConfig::from_json(
        value,
        Path::new(env!("CARGO_MANIFEST_DIR")),
        LintPatch::default(),
    )
    .expect("standard preset config is valid")
}

fn data_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/benchmark-inputs")
}

fn load(name: &str, url: &str) -> String {
    let path = data_dir().join(name);
    if let Ok(source) = fs::read_to_string(&path) {
        return source;
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("failed to create benchmark input directory");
    }
    let mut response = ureq::get(url)
        .call()
        .unwrap_or_else(|error| panic!("failed to download {url}: {error}"));
    let mut source = String::new();
    response
        .body_mut()
        .as_reader()
        .read_to_string(&mut source)
        .unwrap_or_else(|error| panic!("failed to read response body for {url}: {error}"));
    fs::write(&path, &source).unwrap_or_else(|error| {
        panic!(
            "failed to cache benchmark input {}: {error}",
            path.display()
        )
    });
    source
}

pub fn inputs() -> Vec<BenchmarkFile> {
    INPUTS
        .iter()
        .map(|&(name, url, syntax)| BenchmarkFile {
            name: name.to_string(),
            source: load(name, url),
            syntax,
        })
        .collect()
}
