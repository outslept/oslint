//! Sizes, deterministic workspace inputs and rules used by the system benchmark.

use serde::{Deserialize, Serialize};

pub const BENCHMARK_ITERATIONS: usize = 10;
pub const BENCHMARK_WARMUP: usize = 2;
pub const DEFAULT_MODES: [&str; 2] = ["api", "cli"];

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceSizeConfig {
    pub name: String,
    pub description: String,
    pub files: usize,
    pub max_depth: usize,
    pub dirs_per_level: usize,
    pub rules: usize,
    pub overrides: usize,
    pub extends: usize,
    pub syntaxes: usize,
    pub reference_files: usize,
}

pub const SIZE_NAMES: [&str; 4] = ["small", "medium", "large", "xlarge"];

#[must_use]
pub fn size_config(size: &str) -> Option<WorkspaceSizeConfig> {
    let config = match size {
        "small" => WorkspaceSizeConfig {
            name: "Small".to_owned(),
            description: "20 files, simple config, no overrides".to_owned(),
            files: 20,
            max_depth: 2,
            dirs_per_level: 2,
            rules: 10,
            overrides: 0,
            extends: 0,
            syntaxes: 0,
            reference_files: 0,
        },
        "medium" => WorkspaceSizeConfig {
            name: "Medium".to_owned(),
            description: "100 files, moderate config, 10 overrides".to_owned(),
            files: 100,
            max_depth: 4,
            dirs_per_level: 3,
            rules: 25,
            overrides: 10,
            extends: 1,
            syntaxes: 1,
            reference_files: 1,
        },
        "large" => WorkspaceSizeConfig {
            name: "Large".to_owned(),
            description: "500 files, complex config, 25 overrides".to_owned(),
            files: 500,
            max_depth: 6,
            dirs_per_level: 4,
            rules: 50,
            overrides: 25,
            extends: 2,
            syntaxes: 2,
            reference_files: 3,
        },
        "xlarge" => WorkspaceSizeConfig {
            name: "X-Large".to_owned(),
            description: "1000 files, stress test config, 50 overrides".to_owned(),
            files: 1000,
            max_depth: 7,
            dirs_per_level: 5,
            rules: 80,
            overrides: 50,
            extends: 3,
            syntaxes: 3,
            reference_files: 10,
        },
        _ => return None,
    };
    Some(config)
}

pub const CSS_TEMPLATES: [&str; 5] = [
    r#"/* Component: {{name}} */
@layer components {
  @scope (.{{name}}) to (.content) {
    :scope {
      --color-fill-vivid: var(--color-primary-fill-vivid);
      --height: var(--size-xl);
      --width: 0.8;

      accent-color: var(--blue);
      background-color: #fff;
      border: 1px solid #e0e0e0;
      border-radius: 4px;
      color-scheme: light dark;
      display: block flex;
      flex-direction: column;
      margin: 0 auto;
      padding: 1rem;
    }

    header {
      color: light-dark(oklch(50% 0.12 250deg), oklch(70% 0.12 250deg));
      font-size: 1.25rem;
      font-weight: 650;
      margin-bottom: 0.5rem;

      h2 {
        letter-spacing: calc(progress(1em, 1rem, 3rem) * -0.04em);
        line-height: calc(var(--length-6-8) + 2ex);
      }
    }

    .content {
      flex: 1;
      padding: 1rem 0;
    }

    footer {
      border-top: 1px solid #e0e0e0;
      padding-top: 0.5rem;
      text-align: right;
    }
  }
}
"#,
    r#"/* Button: {{name}} */
.btn-{{name}} {
  align-items: center;
  border-radius: 0.25rem;
  cursor: pointer;
  display: inline flex;
  font-size: 0.875rem;
  font-weight: 500;
  justify-content: center;
  line-height: 1.5;
  padding: 0.5rem 1rem;
  transition: all 0.15s ease-in-out;

  &:hover {
    opacity: 0.9;
    transform: translateY(-1px);
  }

  &:active {
    transform: translateY(0);
  }

  &:disabled {
    cursor: not-allowed;
    opacity: 0.5;
  }

  &.primary {
    background-color: #007bff;
    border: none;
    color: #fff;
  }

  &.secondary {
    background-color: transparent;
    border: 1px solid #007bff;
    color: #007bff;
  }
}
"#,
    r#"/* Form: {{name}} */
.form-{{name}} {
  margin: 0 auto;
  max-inline-size: 400px;

  .form-group {
    margin-bottom: 1rem;

    label {
      color: #495057;
      display: block flow;
      font-weight: 500;
      margin-bottom: 0.25rem;
    }

    input,
    textarea,
    select {
      background-color: #fff;
      border: 1px solid #ced4da;
      border-radius: 0.25rem;
      color: #495057;
      font-size: 1rem;
      line-height: 1.5;
      padding: 0.5rem 0.75rem;
      width: 100%;

      &:focus {
        border-color: #80bdff;
        box-shadow: 0 0 0 0.2rem rgb(0 123 255 / 25%);
        outline: 0;
      }
    }
  }
}
"#,
    r#"/* Grid: {{name}} */
.root {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(250px, 1fr));
  gap: 1.5rem;
  padding: 1rem;
}

.item {
  background: #f8f9fa;
  border-radius: 8px;
  padding: 1.5rem;
  box-shadow: 0 2px 4px rgba(0, 0, 0, 0.1);
}

.item:hover {
  box-shadow: 0 4px 8px rgba(0, 0, 0, 0.15);
}

@media (max-width: 768px) {
  .root {
    grid-template-columns: 1fr;
    gap: 1rem;
  }
}
"#,
    r#"/* Nav: {{name}} */
.nav-{{name}} {
  display: flex;
  align-items: center;
  padding: 0.5rem 1rem;
  background-color: #343a40;
}

.nav-{{name}}__brand {
  font-size: 1.25rem;
  font-weight: 700;
  color: #ffffff;
  text-decoration: none;
  margin-right: 2rem;
}

.nav-{{name}}__links {
  display: flex;
  list-style: none;
  margin: 0;
  padding: 0;
  gap: 1rem;
}

.nav-{{name}}__link {
  color: rgba(255, 255, 255, 0.8);
  text-decoration: none;
  padding: 0.5rem;
  transition: color 0.15s;
}

.nav-{{name}}__link:hover,
.nav-{{name}}__link--active {
  color: #ffffff;
}
"#,
];

pub const REFERENCE_FILE_TEMPLATE: &str = r#"/* Tokens: {{name}} */
:root {
  --blue: oklch(60% 0.15 250deg);
  --color-primary-fill-vivid: light-dark(oklch(50% 0.2 250deg), oklch(70% 0.2 250deg));
  --length-6-8: 1.5rem;
  --size-xl: 3rem;
  --{{name}}-duration: 150ms;
  --{{name}}-font-body: system-ui, sans-serif;
  --{{name}}-radius: 0.25rem;
  --{{name}}-shadow: 0 2px 4px rgb(0 0 0 / 10%);
  --{{name}}-space-1: 0.25rem;
  --{{name}}-space-2: 0.5rem;
  --{{name}}-space-3: 1rem;
}

@property --{{name}}-progress {
  syntax: "<number>";
  inherits: false;
  initial-value: 0;
}

@custom-media --{{name}}-narrow (width < 768px);
@custom-media --{{name}}-wide (width >= 1200px);

@keyframes {{name}}-fade-in {
  from {
    opacity: 0;
  }

  to {
    opacity: 1;
  }
}

@keyframes {{name}}-slide-up {
  from {
    transform: translateY(1rem);
  }

  to {
    transform: translateY(0);
  }
}
"#;

pub const AVAILABLE_RULES: [&str; 83] = [
    "alpha-value-notation",
    "at-rule-allowed-list",
    "at-rule-disallowed-list",
    "at-rule-empty-line-before",
    "block-no-empty",
    "color-function-notation",
    "color-hex-alpha",
    "color-hex-length",
    "color-named",
    "color-no-hex",
    "color-no-invalid-hex",
    "comment-empty-line-before",
    "comment-no-empty",
    "comment-word-disallowed-list",
    "custom-property-empty-line-before",
    "declaration-block-no-duplicate-properties",
    "declaration-block-no-shorthand-property-overrides",
    "declaration-empty-line-before",
    "declaration-no-important",
    "declaration-property-max-values",
    "declaration-property-unit-allowed-list",
    "declaration-property-value-disallowed-list",
    "declaration-property-value-no-unknown",
    "font-family-name-quotes",
    "font-family-no-duplicate-names",
    "function-calc-no-unspaced-operator",
    "function-disallowed-list",
    "function-name-case",
    "function-url-no-scheme-relative",
    "function-url-quotes",
    "function-url-scheme-disallowed-list",
    "import-notation",
    "keyframe-declaration-no-important",
    "keyframe-selector-notation",
    "length-zero-no-unit",
    "max-nesting-depth",
    "media-feature-name-disallowed-list",
    "media-feature-name-no-unknown",
    "media-feature-name-unit-allowed-list",
    "media-feature-name-value-allowed-list",
    "media-feature-range-notation",
    "no-descending-specificity",
    "no-duplicate-at-import-rules",
    "no-duplicate-selectors",
    "no-empty-source",
    "no-invalid-double-slash-comments",
    "no-unknown-animations",
    "no-unknown-custom-media",
    "no-unknown-custom-properties",
    "number-max-precision",
    "property-disallowed-list",
    "property-no-unknown",
    "rule-empty-line-before",
    "rule-selector-property-disallowed-list",
    "selector-attribute-name-disallowed-list",
    "selector-attribute-operator-disallowed-list",
    "selector-combinator-disallowed-list",
    "selector-disallowed-list",
    "selector-max-attribute",
    "selector-max-class",
    "selector-max-combinators",
    "selector-max-compound-selectors",
    "selector-max-id",
    "selector-max-pseudo-class",
    "selector-max-specificity",
    "selector-max-type",
    "selector-max-universal",
    "selector-no-qualifying-type",
    "selector-no-vendor-prefix",
    "selector-not-notation",
    "selector-pseudo-class-disallowed-list",
    "selector-pseudo-class-no-unknown",
    "selector-pseudo-element-colon-notation",
    "selector-pseudo-element-disallowed-list",
    "selector-pseudo-element-no-unknown",
    "selector-type-no-unknown",
    "shorthand-property-no-redundant-values",
    "string-no-newline",
    "time-min-milliseconds",
    "unit-disallowed-list",
    "unit-no-unknown",
    "value-keyword-case",
    "value-no-vendor-prefix",
];

pub const DEFAULT_RULE_SOURCES: [&str; 3] = [
    "https://cdn.jsdelivr.net/npm/bootstrap@5.3.0/dist/css/bootstrap.css",
    "https://cdn.jsdelivr.net/npm/@awesome.me/webawesome@3.2.1/dist-cdn/styles/native.css",
    "https://cdn.jsdelivr.net/npm/kelpui@1.17.2/css/kelp.css",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_cover_the_stylelint_matrix() {
        for name in SIZE_NAMES {
            let config = size_config(name).expect("known size");
            assert!(config.files > 0);
            assert!(config.rules <= AVAILABLE_RULES.len());
        }
        assert!(size_config("huge").is_none());
    }

    #[test]
    fn sizes_are_ordered_from_small_to_xlarge() {
        let files: Vec<usize> = SIZE_NAMES
            .iter()
            .map(|name| size_config(name).expect("known size").files)
            .collect();
        assert_eq!(files, [20, 100, 500, 1000]);
    }
}
