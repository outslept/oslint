//! Mapping between Stylelint language-server operations and the `oslint` engine.

use std::path::{Path, PathBuf};

use oslint::{
    LintPatch, Syntax,
    diagnostic::{EditInfo, LineIndex, StylelintWarning},
    file_kind::{FileKind, syntax_from_name},
    project::{
        self, ConfigPool, Ignores, LintFlags, LintSettings, LoadedConfig, SourceText, custom_url,
    },
    runner::FixMode,
};
use serde_json::Value;
use tower_lsp_server::gen_lsp_types::{
    Code, CodeDescription, Diagnostic, DiagnosticSeverity, Message, Range, Uri,
};

use crate::{
    Options,
    position::{position_from_utf16_offset, range_of_warning},
    settings::Settings,
};

#[derive(Debug, Clone)]
pub(crate) struct Notice {
    pub error: bool,
    pub message: String,
}

impl Notice {
    fn error(message: impl Into<String>) -> Self {
        Self {
            error: true,
            message: message.into(),
        }
    }

    fn warning(message: impl Into<String>) -> Self {
        Self {
            error: false,
            message: message.into(),
        }
    }
}

#[derive(Clone)]
pub(crate) struct WarningEntry {
    pub warning: StylelintWarning,
    pub diagnostic: Diagnostic,
    pub edit_info: Option<EditInfo>,
}

#[derive(Clone)]
pub(crate) struct Document {
    pub uri: Uri,
    pub path: Option<PathBuf>,
    pub language_id: String,
    pub version: i32,
    pub text: String,
    pub entries: Vec<WarningEntry>,
    pub diagnostics: Vec<Diagnostic>,
}

#[derive(Default)]
pub(crate) struct LintOutput {
    pub diagnostics: Vec<Diagnostic>,
    pub entries: Vec<WarningEntry>,
    pub fixed: Option<String>,
    pub notices: Vec<Notice>,
    pub fatal: bool,
}

struct Effective {
    custom_syntax: Option<Syntax>,
    quiet: bool,
    validate: bool,
}

enum InlineConfig {
    Absent,
    Ready(Box<LoadedConfig>),
    Failed,
}

pub(crate) struct CachedWorkspace {
    folder: PathBuf,
    effective: Effective,
    inline_config: InlineConfig,
    pool: ConfigPool,
    ignores: Option<Ignores>,
}

pub(crate) struct FileDiagnostics {
    pub path: PathBuf,
    pub diagnostics: Vec<Diagnostic>,
    pub entries: Vec<WarningEntry>,
    pub fatal: bool,
}

impl CachedWorkspace {
    pub(crate) fn build(
        options: &Options,
        settings: &Settings,
        folder: &Path,
    ) -> (Self, Vec<Notice>) {
        let mut notices = Vec::new();
        let folder_text = folder.to_string_lossy();
        let resolve = |value: &str| {
            let value = value.replace("${workspaceFolder}", &folder_text);
            let path = PathBuf::from(value);
            if path.is_absolute() {
                path
            } else {
                folder.join(path)
            }
        };
        let config = settings
            .config_file
            .as_deref()
            .filter(|path| !path.trim().is_empty())
            .map(&resolve)
            .or_else(|| options.config.clone());
        let config_basedir = settings
            .config_basedir
            .as_deref()
            .filter(|path| !path.trim().is_empty())
            .map(&resolve)
            .or_else(|| options.config_basedir.clone());
        let custom_syntax = match settings
            .custom_syntax
            .as_deref()
            .filter(|name| !name.trim().is_empty())
        {
            Some(name) => match syntax_from_name(name) {
                Some(syntax) => Some(syntax),
                None => {
                    notices.push(Notice::error(format!("Unsupported customSyntax: {name}")));
                    options.custom_syntax
                }
            },
            None => options.custom_syntax,
        };
        let mut patch = options.patch.clone();
        patch.fix = Some(false);
        if settings.ignore_disables == Some(true) {
            patch.ignore_disables = Some(true);
        }
        let flags = LintFlags {
            ignore_disables: None,
            report_needless_disables: settings.report_needless_disables,
            report_invalid_scope_disables: settings.report_invalid_scope_disables,
            report_descriptionless_disables: settings.report_descriptionless_disables,
            report_unscoped_disables: settings.report_unscoped_disables,
            compute_edit_info: None,
        }
        .patch();
        if flags.report_needless_disables.is_some() {
            patch.report_needless_disables = flags.report_needless_disables;
        }
        if flags.report_invalid_scope_disables.is_some() {
            patch.report_invalid_scope_disables = flags.report_invalid_scope_disables;
        }
        if flags.report_descriptionless_disables.is_some() {
            patch.report_descriptionless_disables = flags.report_descriptionless_disables;
        }
        if flags.report_unscoped_disables.is_some() {
            patch.report_unscoped_disables = flags.report_unscoped_disables;
        }
        let inline_value = settings
            .config
            .as_ref()
            .filter(|value| !value.is_null())
            .cloned();
        let inline_config = match &inline_value {
            Some(value) => match LoadedConfig::from_json(value.clone(), folder, patch.clone()) {
                Ok(config) => InlineConfig::Ready(Box::new(config)),
                Err(error) => {
                    notices.push(Notice::error(error.to_string()));
                    InlineConfig::Failed
                }
            },
            None => InlineConfig::Absent,
        };
        let ignore_paths = match settings
            .ignore_path
            .as_deref()
            .filter(|path| !path.trim().is_empty())
        {
            Some(path) => vec![resolve(path)],
            None => options.ignore_path.clone(),
        };
        let effective = Effective {
            custom_syntax,
            quiet: options.quiet,
            validate: options.validate,
        };
        let pool = ConfigPool::with_config_basedir(
            config.as_deref(),
            folder,
            patch,
            config_basedir.as_deref(),
        );
        let ignores = match Ignores::new(
            folder,
            &ignore_paths,
            &options.ignore_pattern,
            options.default_ignores,
        ) {
            Ok(ignores) => Some(ignores),
            Err(error) => {
                notices.push(Notice::error(error.to_string()));
                None
            }
        };
        (
            Self {
                folder: folder.to_path_buf(),
                effective,
                inline_config,
                pool,
                ignores,
            },
            notices,
        )
    }

    fn load_config(&mut self, path: Option<&Path>) -> Result<ConfigSource, ConfigError> {
        match &self.inline_config {
            InlineConfig::Ready(_) => return Ok(ConfigSource::Inline),
            InlineConfig::Failed => return Err(ConfigError::InlineFailed),
            InlineConfig::Absent => {}
        }
        let directory = path.and_then(Path::parent).unwrap_or(&self.folder);
        let subject = path.unwrap_or(&self.folder);
        match self.pool.maybe_config_index(directory, subject) {
            Ok(Some(index)) => Ok(ConfigSource::Pool(index)),
            Ok(None) => Err(ConfigError::NoConfig(subject.to_path_buf())),
            Err(error) => Err(ConfigError::Load(error.to_string())),
        }
    }

    fn config(&self, source: ConfigSource) -> Option<&LoadedConfig> {
        match source {
            ConfigSource::Inline => match &self.inline_config {
                InlineConfig::Ready(config) => Some(config),
                _ => None,
            },
            ConfigSource::Pool(index) => self.pool.configs().get(index),
        }
    }
}

enum ConfigSource {
    Inline,
    Pool(usize),
}

enum ConfigError {
    InlineFailed,
    NoConfig(PathBuf),
    Load(String),
}

fn syntax_for_language_id(language_id: &str) -> Option<Syntax> {
    match language_id.to_ascii_lowercase().as_str() {
        "css" | "postcss" => Some(Syntax::Css),
        "scss" => Some(Syntax::Scss),
        "sass" | "sugarss" => Some(Syntax::Sass),
        "less" => Some(Syntax::Less),
        _ => None,
    }
}

pub(crate) fn language_id_for_path(path: &Path) -> &'static str {
    match FileKind::from_path(path) {
        Some(FileKind::Scss) => "scss",
        Some(FileKind::Sass) => "sass",
        Some(FileKind::Less) => "less",
        Some(FileKind::Vue) => "vue",
        Some(FileKind::Svelte) => "svelte",
        Some(FileKind::Astro) => "astro",
        Some(FileKind::Html) => "html",
        _ => "css",
    }
}

pub(crate) fn lint_text(
    workspace: &mut CachedWorkspace,
    settings: &Settings,
    path: Option<&Path>,
    language_id: &str,
    text: &str,
    fix: Option<FixMode>,
) -> LintOutput {
    let mut output = LintOutput::default();
    if !settings.validates(language_id) && fix.is_none() {
        return output;
    }
    let path_kind = path.and_then(FileKind::from_path);
    let language_syntax = syntax_for_language_id(language_id);
    if path_kind.is_none() && language_syntax.is_none() {
        return output;
    }
    let validate = workspace.effective.validate;
    let custom_syntax = workspace.effective.custom_syntax;
    let quiet = workspace.effective.quiet;
    let source = match workspace.load_config(path) {
        Ok(source) => source,
        Err(ConfigError::InlineFailed) => {
            output.fatal = true;
            return output;
        }
        Err(ConfigError::NoConfig(subject)) => {
            output.fatal = true;
            output.notices.push(Notice::error(format!(
                "No configuration provided for {}",
                subject.display()
            )));
            return output;
        }
        Err(ConfigError::Load(message)) => {
            output.fatal = true;
            output.notices.push(Notice::error(message));
            return output;
        }
    };
    let ignores = workspace.ignores.as_ref();
    let Some(config) = workspace.config(source) else {
        output.fatal = true;
        return output;
    };
    let mut has_error_issue = false;
    for issue in config.issues() {
        if issue.is_error() {
            has_error_issue = true;
            output.notices.push(Notice::error(issue.to_string()));
        } else {
            output.notices.push(Notice::warning(issue.to_string()));
        }
    }
    if has_error_issue && validate {
        output.fatal = true;
        return output;
    }
    if let Some(path) = path
        && let Some(ignores) = ignores
        && ignores.ignores_input(path, config)
    {
        return output;
    }

    let (source, has_bom) = text
        .strip_prefix('\u{feff}')
        .map_or((text, false), |rest| (rest, true));
    let syntax_override = if custom_syntax.is_some() {
        custom_syntax
    } else if path_kind.is_some() {
        None
    } else {
        language_syntax
    };
    let mut linted = project::lint_source(
        source,
        path,
        config,
        LintSettings {
            custom_syntax: syntax_override,
            quiet,
            fix,
            compute_edit_info: fix.is_none(),
        },
    );
    if fix.is_some() {
        if linted.autofixed
            && let Some(fixed) = linted.fixed
        {
            output.fixed = Some(if has_bom {
                format!("\u{feff}{fixed}")
            } else {
                fixed
            });
        }
        return output;
    }

    let index = LineIndex::new(source);
    let bom_units = u32::from(has_bom);
    let edit_infos = std::mem::take(&mut linted.edit_infos);
    let rules = linted.rules;
    for (position, warning) in linted.warnings.into_iter().enumerate() {
        let original = if warning.severity == "warning" {
            DiagnosticSeverity::Warning
        } else {
            DiagnosticSeverity::Error
        };
        let Some(severity) = settings.customize_severity(warning.rule, original) else {
            continue;
        };
        let range = range_of_warning(source, &index, &warning, bom_units);
        let url = custom_url(&rules, warning.rule)
            .map(str::to_owned)
            .or_else(|| {
                rules
                    .iter()
                    .any(|rule| rule.name == warning.rule)
                    .then(|| format!("https://stylelint.io/user-guide/rules/{}/", warning.rule))
            });
        let code_description = url
            .and_then(|url| url.parse::<Uri>().ok())
            .map(CodeDescription::new);
        let edit_info = edit_infos.get(position).cloned().flatten();
        let diagnostic = Diagnostic {
            range,
            severity: Some(severity),
            code: Some(Code::String(warning.rule.to_owned())),
            code_description,
            source: Some("Stylelint".to_owned()),
            message: Message::String(warning.text.clone()),
            tags: None,
            related_information: None,
            data: None,
        };
        output.entries.push(WarningEntry {
            warning,
            diagnostic: diagnostic.clone(),
            edit_info,
        });
        output.diagnostics.push(diagnostic);
    }
    output
}

pub(crate) fn lint_in_inline_config(
    folder: &Path,
    path: Option<&Path>,
    language_id: &str,
    text: &str,
    rules: Value,
) -> LintOutput {
    let options = Options {
        cwd: folder.to_path_buf(),
        config: None,
        config_basedir: None,
        patch: LintPatch::default(),
        custom_syntax: None,
        quiet: false,
        validate: true,
        ignore_path: Vec::new(),
        ignore_pattern: Vec::new(),
        default_ignores: false,
    };
    let settings = Settings {
        config: Some(serde_json::json!({ "rules": rules })),
        ..Settings::default()
    };
    let (mut workspace, mut notices) = CachedWorkspace::build(&options, &settings, folder);
    let mut output = lint_text(
        &mut workspace,
        &settings,
        path,
        language_id,
        text,
        Some(FixMode::Strict),
    );
    notices.extend(output.notices);
    output.notices = notices;
    output
}

pub(crate) fn lint_files(
    options: &Options,
    settings: &Settings,
    folder: &Path,
    glob: &str,
) -> (Vec<FileDiagnostics>, Vec<Notice>) {
    let (mut workspace, mut notices) = CachedWorkspace::build(options, settings, folder);
    let pattern = folder.join(glob);
    let files = match &workspace.ignores {
        Some(ignores) => match ignores.list_files(&[pattern], folder, true) {
            Ok(files) => files,
            Err(error) => {
                notices.push(Notice::error(error.to_string()));
                return (Vec::new(), notices);
            }
        },
        None => return (Vec::new(), notices),
    };
    let mut results = Vec::new();
    for file in files {
        let Ok(source) = SourceText::read(&file) else {
            continue;
        };
        let language_id = language_id_for_path(&file);
        let output = lint_text(
            &mut workspace,
            settings,
            Some(&file),
            language_id,
            source.text(),
            None,
        );
        notices.extend(output.notices.iter().cloned());
        results.push(FileDiagnostics {
            path: file,
            diagnostics: output.diagnostics,
            entries: output.entries,
            fatal: output.fatal,
        });
    }
    (results, notices)
}

pub(crate) fn range_from_utf16_offsets(
    source_without_bom: &str,
    start: u32,
    end: u32,
    bom_units: u32,
) -> Range {
    let index = LineIndex::new(source_without_bom);
    let mut start_pos = position_from_utf16_offset(source_without_bom, &index, start);
    let mut end_pos = position_from_utf16_offset(source_without_bom, &index, end);
    if bom_units != 0 {
        if start_pos.line == 0 {
            start_pos.character += bom_units;
        }
        if end_pos.line == 0 {
            end_pos.character += bom_units;
        }
    }
    if end_pos < start_pos {
        end_pos = start_pos;
    }
    Range::new(start_pos, end_pos)
}
