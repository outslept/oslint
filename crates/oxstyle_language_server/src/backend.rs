//! Tower language-server backend implementing the oxstyle LSP surface.

use std::{
    borrow::Cow,
    collections::{BTreeSet, HashMap, HashSet},
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use oxstyle::{diagnostic::LineIndex, runner::FixMode};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tower_lsp_server::{
    Client, LanguageServer,
    gen_lsp_types::{
        ClientInfo, Code, CodeAction, CodeActionKind, CodeActionOptions, CodeActionParams,
        CodeActionProvider, CodeActionResponse, Command, CompletionItem, CompletionItemKind,
        CompletionOptions, CompletionParams, CompletionResponse, ConfigurationItem, Diagnostic,
        DidChangeConfigurationParams, DidChangeConfigurationRegistrationOptions,
        DidChangeTextDocumentParams, DidChangeWatchedFilesParams, DidChangeWorkspaceFoldersParams,
        DidCloseTextDocumentParams, DidOpenTextDocumentParams, DidSaveTextDocumentParams,
        DocumentChange, DocumentFilter, DocumentFormattingParams, DocumentFormattingProvider,
        DocumentFormattingRegistrationOptions, Documentation, Edit, ExecuteCommandOptions,
        ExecuteCommandParams, GlobPattern, InitializeParams, InitializeResult, InitializedParams,
        InsertTextFormat, LspAny, LspNotificationMethod, MarkupContent, MarkupKind, Message,
        MessageDirection, MessageType, Notification as LspNotification,
        OptionalVersionedTextDocumentIdentifier, Position, Range, Registration, Section,
        ServerCapabilities, ShowDocumentParams, TextDocumentEdit, TextDocumentFilterPattern,
        TextDocumentIdentifier, TextDocumentRegistrationOptions, TextDocumentSync,
        TextDocumentSyncKind, TextEdit, Unregistration, Uri, WorkspaceEdit, WorkspaceFolder,
        WorkspaceFolders,
    },
    jsonrpc::{Error, Result},
};

use crate::{
    Options,
    lint::{self, CachedWorkspace, Document, Notice},
    position::{
        apply_content_changes, byte_offset_of_position, file_path_to_uri, position_of_byte,
        uri_to_file_path,
    },
    settings::{DisableRuleLocation, RunMode, Settings},
};

const SOURCE_FIX_ALL_OXSTYLE: &str = "source.fixAll.oxstyle";
const COMMAND_APPLY_AUTOFIX: &str = "oxstyle.applyAutoFix";
const COMMAND_OPEN_RULE_DOC: &str = "oxstyle.openRuleDoc";
const COMMAND_LINT_FILES: &str = "oxstyle.lintFiles";
const COMMAND_CLEAR_ALL_PROBLEMS: &str = "oxstyle.clearAllProblems";
const STATUS_OK: u32 = 1;
const STATUS_ERROR: u32 = 3;

#[derive(Debug, Serialize, Deserialize)]
struct StatusParams {
    uri: Uri,
    state: u32,
}

struct StatusNotification;

impl LspNotification for StatusNotification {
    type Params = StatusParams;
    const METHOD: LspNotificationMethod<'static> = LspNotificationMethod::Custom("oxstyle/status");
    const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ServerToClient;
}

struct ServerState {
    options: Options,
    root: PathBuf,
    folders: Vec<PathBuf>,
    global_settings: Arc<Settings>,
    supports_configuration: bool,
    settings_cache: HashMap<Uri, Arc<Settings>>,
    documents: HashMap<Uri, Document>,
    workspaces: HashMap<Uri, CachedWorkspace>,
    published: HashSet<Uri>,
    warned_empty_config: HashSet<PathBuf>,
    warned_invalid_settings: HashSet<Uri>,
    format_dynamic: bool,
    format_registrations: HashMap<Uri, String>,
    format_counter: u64,
    client_info: Option<ClientInfo>,
    show_document_support: bool,
}

pub(crate) struct Backend {
    client: Client,
    state: Arc<tokio::sync::Mutex<ServerState>>,
    debounce: Duration,
}

impl Backend {
    pub(crate) fn new(client: Client, options: Options) -> Self {
        let root = options.cwd.clone();
        Self {
            client,
            state: Arc::new(tokio::sync::Mutex::new(ServerState {
                options,
                root,
                folders: Vec::new(),
                global_settings: Arc::new(Settings::default()),
                supports_configuration: false,
                settings_cache: HashMap::new(),
                documents: HashMap::new(),
                workspaces: HashMap::new(),
                published: HashSet::new(),
                warned_empty_config: HashSet::new(),
                warned_invalid_settings: HashSet::new(),
                format_dynamic: false,
                format_registrations: HashMap::new(),
                format_counter: 0,
                client_info: None,
                show_document_support: false,
            })),
            debounce: Duration::from_millis(300),
        }
    }

    async fn settings_for(&self, uri: &Uri) -> Arc<Settings> {
        settings_for(&self.client, &self.state, uri).await
    }

    async fn validate(&self, uri: Uri) {
        validate_document(self.client.clone(), Arc::clone(&self.state), uri).await;
    }

    async fn validate_all(&self) {
        let uris = {
            let state = self.state.lock().await;
            let mut uris: Vec<Uri> = state.documents.keys().cloned().collect();
            uris.sort_by(|a, b| a.as_str().cmp(b.as_str()));
            uris
        };
        for uri in uris {
            self.validate(uri).await;
        }
    }

    async fn fixed_text(
        &self,
        uri: &Uri,
        settings: &Arc<Settings>,
        doc: &Document,
    ) -> Result<Option<String>> {
        let (workspace, settings, path, language_id, text, version) = {
            let mut state = self.state.lock().await;
            let folder = workspace_folder(&state.folders, &state.root, doc.path.as_deref());
            let workspace = state
                .workspaces
                .remove(uri)
                .unwrap_or_else(|| CachedWorkspace::build(&state.options, settings, &folder).0);
            (
                workspace,
                Arc::clone(settings),
                doc.path.clone(),
                doc.language_id.clone(),
                Arc::clone(&doc.text),
                doc.version,
            )
        };
        let (workspace, fixed, version) = tokio::task::spawn_blocking(move || {
            let mut workspace = workspace;
            let output = lint::lint_text(
                &mut workspace,
                &settings,
                path.as_deref(),
                &language_id,
                &text,
                Some(FixMode::Strict),
            );
            (workspace, output.fixed, version)
        })
        .await
        .map_err(|_| Error::internal_error())?;
        let current_version = {
            let mut state = self.state.lock().await;
            if state.documents.contains_key(uri) {
                state.workspaces.insert(uri.clone(), workspace);
            }
            state.documents.get(uri).map(|doc| doc.version)
        };
        if current_version == Some(version) {
            Ok(fixed)
        } else {
            Ok(None)
        }
    }

    async fn register_open_formatters(&self) {
        let uris = {
            let state = self.state.lock().await;
            let mut uris: Vec<Uri> = state.documents.keys().cloned().collect();
            uris.sort_by(|a, b| a.as_str().cmp(b.as_str()));
            uris
        };
        for uri in uris {
            self.register_formatter(&uri).await;
        }
    }

    async fn register_formatter(&self, uri: &Uri) {
        let settings = self.settings_for(uri).await;
        let mut state = self.state.lock().await;
        if !state.format_dynamic
            || state.format_registrations.contains_key(uri)
            || !state
                .documents
                .get(uri)
                .is_some_and(|doc| settings.validates(&doc.language_id))
        {
            return;
        }
        state.format_counter += 1;
        let id = format!("oxstyle-format-{}", state.format_counter);
        state.format_registrations.insert(uri.clone(), id.clone());
        let scheme = uri.scheme().to_owned();
        let path = uri_to_file_path(uri)
            .map(|path| path.to_string_lossy().replace('\\', "/"))
            .unwrap_or_else(|| uri.path().to_owned());
        let pattern: String = path
            .chars()
            .map(|ch| {
                if matches!(ch, '[' | ']' | '{' | '}') {
                    '?'
                } else {
                    ch
                }
            })
            .collect();
        let options = DocumentFormattingRegistrationOptions {
            text_document_registration_options: TextDocumentRegistrationOptions {
                document_selector: Some(vec![DocumentFilter::TextDocumentFilter(
                    tower_lsp_server::gen_lsp_types::TextDocumentFilter::Pattern(
                        TextDocumentFilterPattern::new(
                            None,
                            Some(scheme),
                            GlobPattern::Pattern(pattern),
                        ),
                    ),
                )]),
            },
            document_formatting_options: Default::default(),
        };
        let registration = Registration {
            id,
            method: "textDocument/formatting".to_owned(),
            register_options: Some(json!(options)),
        };
        drop(state);
        let _ = self.client.register_capability(vec![registration]).await;
    }

    async fn deregister_formatter(&self, uri: &Uri) {
        let id = {
            let mut state = self.state.lock().await;
            state.format_registrations.remove(uri)
        };
        if let Some(id) = id {
            let _ = self
                .client
                .unregister_capability(vec![Unregistration {
                    id,
                    method: "textDocument/formatting".to_owned(),
                }])
                .await;
        }
    }

    async fn deregister_all_formatters(&self) {
        let ids: Vec<String> = {
            let mut state = self.state.lock().await;
            state
                .format_registrations
                .drain()
                .map(|(_, id)| id)
                .collect()
        };
        if !ids.is_empty() {
            let unregisterations = ids
                .into_iter()
                .map(|id| Unregistration {
                    id,
                    method: "textDocument/formatting".to_owned(),
                })
                .collect();
            let _ = self.client.unregister_capability(unregisterations).await;
        }
    }

    async fn maybe_warn_empty_config(&self, uri: &Uri) {
        let settings = self.settings_for(uri).await;
        if !matches!(&settings.config, Some(Value::Object(map)) if map.is_empty()) {
            return;
        }
        let folder = {
            let state = self.state.lock().await;
            let path = state.documents.get(uri).and_then(|doc| doc.path.clone());
            workspace_folder(&state.folders, &state.root, path.as_deref())
        };
        let first = {
            let mut state = self.state.lock().await;
            state.warned_empty_config.insert(folder.clone())
        };
        if !first {
            return;
        }
        let message = "The \"oxstyle.config\" setting is set to an empty object ({}). This overrides config file lookup and may cause \"No rules found\" errors. Remove this setting from User, Remote, or Workspace settings to let oxstyle find your configuration file.";
        let is_vscode = {
            let state = self.state.lock().await;
            state
                .client_info
                .as_ref()
                .is_some_and(|info| info.name == "Visual Studio Code")
        };
        let can_show_document = self.state.lock().await.show_document_support;
        if is_vscode && can_show_document {
            if let Ok(Some(action)) = self
                .client
                .show_message_request(
                    MessageType::Warning,
                    message,
                    Some(vec![tower_lsp_server::gen_lsp_types::MessageActionItem {
                        title: "Open Settings".to_owned(),
                        properties: HashMap::new(),
                    }]),
                )
                .await
                && action.title == "Open Settings"
                && let Ok(uri) = "vscode://settings/oxstyle.config".parse::<Uri>()
            {
                let _ = self
                    .client
                    .show_document(ShowDocumentParams {
                        uri,
                        external: Some(true),
                        take_focus: Some(true),
                        selection: None,
                    })
                    .await;
            }
        } else {
            self.client
                .show_message(MessageType::Warning, message)
                .await;
        }
    }
}

fn workspace_folder(folders: &[PathBuf], root: &Path, path: Option<&Path>) -> PathBuf {
    if let Some(path) = path {
        if let Some(folder) = folders
            .iter()
            .filter(|folder| path.starts_with(folder))
            .max_by_key(|folder| folder.components().count())
        {
            return folder.clone();
        }
        if let Some(parent) = path.parent() {
            return parent.to_path_buf();
        }
    }
    root.to_path_buf()
}

async fn settings_for(
    client: &Client,
    state: &Arc<tokio::sync::Mutex<ServerState>>,
    uri: &Uri,
) -> Arc<Settings> {
    let (supports, cached, global) = {
        let state = state.lock().await;
        (
            state.supports_configuration,
            state.settings_cache.get(uri).cloned(),
            Arc::clone(&state.global_settings),
        )
    };
    if !supports {
        return global;
    }
    if let Some(settings) = cached {
        return settings;
    }
    let settings = match client
        .configuration(vec![ConfigurationItem::new(
            Some(uri.clone()),
            Some("oxstyle".to_owned()),
        )])
        .await
    {
        Ok(mut values) if !values.is_empty() => {
            let value = values.remove(0);
            match Settings::from_json(&value) {
                Ok(settings) => Arc::new(settings),
                Err(error) => {
                    let first = {
                        let mut state = state.lock().await;
                        state.warned_invalid_settings.insert(uri.clone())
                    };
                    if first {
                        client
                            .show_message(
                                MessageType::Warning,
                                format!("oxstyle: invalid settings: {error}"),
                            )
                            .await;
                    }
                    Arc::clone(&global)
                }
            }
        }
        _ => Arc::new(Settings::default()),
    };
    state
        .lock()
        .await
        .settings_cache
        .insert(uri.clone(), Arc::clone(&settings));
    settings
}

struct ValidationOutcome {
    publish: Option<Vec<Diagnostic>>,
    version: Option<i32>,
    status: Option<u32>,
    messages: Vec<(MessageType, String)>,
}

struct ValidationJob {
    workspace: CachedWorkspace,
    settings: Arc<Settings>,
    path: Option<PathBuf>,
    language_id: String,
    #[allow(clippy::rc_buffer)]
    text: Arc<String>,
    version: i32,
    notices: Vec<Notice>,
}

enum PreparedValidation {
    Immediate(ValidationOutcome),
    Lint(Box<ValidationJob>),
}

struct ValidationResult {
    workspace: CachedWorkspace,
    entries: Vec<lint::WarningEntry>,
    diagnostics: Vec<Diagnostic>,
    fatal: bool,
    version: i32,
    notices: Vec<Notice>,
}

fn notice_messages(notices: Vec<Notice>) -> Vec<(MessageType, String)> {
    notices
        .into_iter()
        .map(|notice| {
            let is_error = notice.is_error();
            let text = if is_error {
                format!("oxstyle: {}", notice.message)
            } else {
                notice.message
            };
            (
                if is_error {
                    MessageType::Error
                } else {
                    MessageType::Warning
                },
                text,
            )
        })
        .collect()
}

fn prepare_validation(
    state: &mut ServerState,
    uri: &Uri,
    settings: &Arc<Settings>,
) -> PreparedValidation {
    let ServerState {
        options,
        root,
        folders,
        documents,
        workspaces,
        ..
    } = state;
    let Some(doc) = documents.get_mut(uri) else {
        return PreparedValidation::Immediate(ValidationOutcome {
            publish: None,
            version: None,
            status: None,
            messages: Vec::new(),
        });
    };
    if !settings.validates(&doc.language_id) {
        let had = !doc.entries.is_empty();
        doc.entries = Arc::from(Vec::new());
        workspaces.remove(uri);
        return PreparedValidation::Immediate(ValidationOutcome {
            publish: had.then(Vec::new),
            version: Some(doc.version),
            status: None,
            messages: Vec::new(),
        });
    }
    let folder = workspace_folder(folders, root, doc.path.as_deref());
    let mut notices = Vec::new();
    let workspace = if let Some(workspace) = workspaces.remove(uri) {
        workspace
    } else {
        let (workspace, build_notices) = CachedWorkspace::build(options, settings, &folder);
        notices.extend(build_notices);
        workspace
    };
    let path = doc.path.clone();
    let language_id = doc.language_id.clone();
    let text = Arc::clone(&doc.text);
    let version = doc.version;
    PreparedValidation::Lint(Box::new(ValidationJob {
        workspace,
        settings: Arc::clone(settings),
        path,
        language_id,
        text,
        version,
        notices,
    }))
}

fn finish_validation(
    state: &mut ServerState,
    uri: &Uri,
    result: ValidationResult,
) -> ValidationOutcome {
    let ValidationResult {
        workspace,
        entries,
        diagnostics,
        fatal,
        version,
        notices,
    } = result;
    let Some(current_version) = state.documents.get(uri).map(|doc| doc.version) else {
        return ValidationOutcome {
            publish: None,
            version: None,
            status: None,
            messages: Vec::new(),
        };
    };
    state.workspaces.insert(uri.clone(), workspace);
    if current_version != version {
        return ValidationOutcome {
            publish: None,
            version: None,
            status: None,
            messages: Vec::new(),
        };
    }
    let messages = notice_messages(notices);
    if fatal {
        return ValidationOutcome {
            publish: None,
            version: None,
            status: Some(STATUS_ERROR),
            messages,
        };
    }
    let Some(doc) = state.documents.get_mut(uri) else {
        return ValidationOutcome {
            publish: None,
            version: None,
            status: None,
            messages: Vec::new(),
        };
    };
    doc.entries = Arc::from(entries);
    ValidationOutcome {
        publish: Some(diagnostics),
        version: Some(doc.version),
        status: Some(STATUS_OK),
        messages,
    }
}

async fn validate_document(client: Client, state: Arc<tokio::sync::Mutex<ServerState>>, uri: Uri) {
    let settings = settings_for(&client, &state, &uri).await;
    let prepared = {
        let mut state = state.lock().await;
        prepare_validation(&mut state, &uri, &settings)
    };
    let outcome = match prepared {
        PreparedValidation::Immediate(outcome) => outcome,
        PreparedValidation::Lint(job) => {
            let ValidationJob {
                mut workspace,
                settings,
                path,
                language_id,
                text,
                version,
                notices,
            } = *job;
            let linted = tokio::task::spawn_blocking(move || {
                let output = lint::lint_text(
                    &mut workspace,
                    &settings,
                    path.as_deref(),
                    &language_id,
                    text.as_str(),
                    None,
                );
                let mut notices = notices;
                let mut output = output;
                notices.append(&mut output.notices);
                ValidationResult {
                    workspace,
                    entries: output.entries,
                    diagnostics: output.diagnostics,
                    fatal: output.fatal,
                    version,
                    notices,
                }
            })
            .await;
            let result = match linted {
                Ok(result) => result,
                Err(_) => {
                    client
                        .show_message(MessageType::Error, "oxstyle: internal error")
                        .await;
                    return;
                }
            };
            let mut state = state.lock().await;
            finish_validation(&mut state, &uri, result)
        }
    };
    {
        let mut state = state.lock().await;
        if let Some(diagnostics) = &outcome.publish {
            if diagnostics.is_empty() {
                state.published.remove(&uri);
            } else {
                state.published.insert(uri.clone());
            }
        }
    }
    for (kind, message) in outcome.messages {
        client.show_message(kind, message).await;
    }
    if let Some(diagnostics) = outcome.publish {
        client
            .publish_diagnostics(uri.clone(), diagnostics, outcome.version)
            .await;
    }
    if let Some(status) = outcome.status {
        client
            .send_notification::<StatusNotification>(StatusParams { uri, state: status })
            .await;
    }
}

fn line_ending() -> &'static str {
    if cfg!(windows) { "\r\n" } else { "\n" }
}

fn stripped_text(text: &str) -> &str {
    text.strip_prefix('\u{feff}').unwrap_or(text)
}

fn bom_units(text: &str) -> u32 {
    u32::from(text.starts_with('\u{feff}'))
}

fn workspace_edit(uri: &Uri, version: i32, edits: Vec<TextEdit>) -> WorkspaceEdit {
    WorkspaceEdit {
        changes: None,
        document_changes: Some(vec![DocumentChange::TextDocumentEdit(TextDocumentEdit {
            text_document: OptionalVersionedTextDocumentIdentifier {
                version: Some(version),
                text_document_identifier: TextDocumentIdentifier { uri: uri.clone() },
            },
            edits: edits.into_iter().map(Edit::TextEdit).collect(),
        })]),
        change_annotations: None,
    }
}

fn create_text_edits(current: &str, new_contents: &str) -> Vec<TextEdit> {
    if current == new_contents {
        return Vec::new();
    }
    let mut prefix = 0usize;
    for (a, b) in current.chars().zip(new_contents.chars()) {
        if a != b {
            break;
        }
        prefix += a.len_utf8();
    }
    let mut current_end = current.len();
    let mut new_end = new_contents.len();
    while current_end > prefix && new_end > prefix {
        let Some(a) = current[..current_end].chars().next_back() else {
            break;
        };
        let Some(b) = new_contents[..new_end].chars().next_back() else {
            break;
        };
        if a != b {
            break;
        }
        current_end -= a.len_utf8();
        new_end -= b.len_utf8();
    }
    let index = LineIndex::new(current);
    let range = Range::new(
        position_of_byte(current, &index, prefix),
        position_of_byte(current, &index, current_end),
    );
    vec![TextEdit {
        range,
        new_text: new_contents[prefix..new_end].to_owned(),
    }]
}

fn kind_str(kind: &CodeActionKind) -> &str {
    match kind {
        CodeActionKind::QuickFix => "quickfix",
        CodeActionKind::Source => "source",
        CodeActionKind::SourceFixAll => "source.fixAll",
        CodeActionKind::Custom(value) => value.as_ref(),
        _ => "",
    }
}

fn is_disable_report_rule(rule: &str) -> bool {
    matches!(
        rule,
        "--report-needless-disables"
            | "--report-invalid-scope-disables"
            | "--report-descriptionless-disables"
            | "--report-unscoped-disables"
            | "reportDisables"
    )
}

fn code_as_str(code: Option<&Code>) -> Option<&str> {
    match code {
        Some(Code::String(code)) => Some(code.as_str()),
        _ => None,
    }
}

fn message_as_str(message: &Message) -> &str {
    match message {
        Message::String(message) => message.as_str(),
        Message::MarkupContent(content) => content.value.as_str(),
    }
}

fn get_disable_diagnostic_rule(diagnostic: &Diagnostic) -> Option<&str> {
    let code = code_as_str(diagnostic.code.as_ref())?;
    let message = message_as_str(&diagnostic.message);
    let between = |prefix: &str, suffix: &str| {
        message
            .strip_prefix(prefix)
            .and_then(|rest| rest.strip_suffix(suffix))
    };
    match code {
        "--report-needless-disables" => between("Needless disable for \"", "\""),
        "--report-invalid-scope-disables" => between("Rule \"", "\" isn't enabled"),
        "--report-descriptionless-disables" => {
            between("Disable for \"", "\" is missing a description")
        }
        "reportDisables" => between("Rule \"", "\" may not be disabled"),
        _ => None,
    }
}

fn get_disable_type(before: &str, after: &str) -> Option<&'static str> {
    let comment_start = before.rfind("/*")?;
    let inside = &before[comment_start + 2..];
    let trimmed = inside.trim_start();
    for kind in [
        "oxstyle-disable-next-line",
        "oxstyle-disable-line",
        "oxstyle-disable",
        "stylelint-disable-next-line",
        "stylelint-disable-line",
        "stylelint-disable",
    ] {
        let Some(rest) = trimmed.strip_prefix(kind) else {
            continue;
        };
        if rest.chars().next().is_some_and(|ch| !ch.is_whitespace()) {
            continue;
        }
        let allowed =
            |ch: char| ch.is_ascii_lowercase() || matches!(ch, '-' | '/' | ',' | ' ') || ch == '\t';
        if !rest.chars().all(allowed) {
            continue;
        }
        let after = after.trim_start_matches(allowed);
        if after.starts_with("*/") {
            return Some(kind);
        }
    }
    None
}

fn disable_completion_item(kind: &str, rule: &str) -> CompletionItem {
    let rule = if rule.is_empty() { "rule" } else { rule };
    let insert_text = if kind == "oxstyle-disable" {
        format!("/* oxstyle-disable ${{0:{rule}}} */\n/* oxstyle-enable ${{0:{rule}}} */")
    } else {
        format!("/* {kind} ${{0:{rule}}} */")
    };
    let (detail, markdown) = if kind == "oxstyle-disable" {
        (
            "Turn off all oxstyle or individual rules, after which you do not need to re-enable oxstyle. (oxstyle)",
            format!("```css\n/* oxstyle-disable {rule} */\n/* oxstyle-enable {rule} */\n```"),
        )
    } else if kind == "oxstyle-disable-line" {
        (
            "Turn off oxstyle rules for individual lines only, after which you do not need to explicitly re-enable them. (oxstyle)",
            format!("```css\n/* oxstyle-disable-line {rule} */\n```"),
        )
    } else {
        (
            "Turn off oxstyle rules for the next line only, after which you do not need to explicitly re-enable them. (oxstyle)",
            format!("```css\n/* oxstyle-disable-next-line {rule} */\n```"),
        )
    };
    CompletionItem {
        label: kind.to_owned(),
        kind: Some(CompletionItemKind::Snippet),
        detail: Some(detail.to_owned()),
        documentation: Some(Documentation::MarkupContent(MarkupContent {
            kind: MarkupKind::Markdown,
            value: markdown,
        })),
        insert_text: Some(insert_text),
        insert_text_format: Some(InsertTextFormat::Snippet),
        ..CompletionItem::default()
    }
}

#[derive(Deserialize)]
struct AutoFixArgs {
    uri: Uri,
    version: i32,
}

impl LanguageServer for Backend {
    async fn initialize(&self, params: InitializeParams) -> Result<InitializeResult> {
        let mut folders = Vec::new();
        if let Some(WorkspaceFolders::WorkspaceFolderList(list)) =
            params.workspace_folders_initialize_params.workspace_folders
        {
            for folder in list {
                if let Some(path) = uri_to_file_path(&folder.uri) {
                    folders.push(path);
                }
            }
        }
        if folders.is_empty() {
            #[allow(deprecated)]
            if let Some(uri) = &params.root_uri
                && let Some(path) = uri_to_file_path(uri)
            {
                folders.push(path);
            }
        }
        let supports_configuration = params
            .capabilities
            .workspace
            .as_ref()
            .and_then(|workspace| workspace.configuration)
            .unwrap_or(false);
        let format_dynamic = params
            .capabilities
            .text_document
            .as_ref()
            .and_then(|text| text.formatting.as_ref())
            .and_then(|formatting| formatting.dynamic_registration)
            .unwrap_or(false);
        let show_document_support = params
            .capabilities
            .window
            .as_ref()
            .and_then(|window| window.show_document.as_ref())
            .is_some_and(|show| show.support);
        let mut state = self.state.lock().await;
        state.supports_configuration = supports_configuration;
        state.format_dynamic = format_dynamic;
        state.client_info = params.client_info;
        state.show_document_support = show_document_support;
        if !folders.is_empty() {
            state.root = folders[0].clone();
            state.folders = folders;
        } else {
            state.folders = vec![state.root.clone()];
        }
        if let Some(options) = &params.initialization_options
            && !options.is_null()
            && let Ok(settings) = Settings::from_json(options)
        {
            state.global_settings = Arc::new(settings);
        }
        drop(state);
        Ok(InitializeResult {
            capabilities: ServerCapabilities {
                text_document_sync: Some(TextDocumentSync::Kind(TextDocumentSyncKind::Full)),
                completion_provider: Some(CompletionOptions::default()),
                code_action_provider: Some(CodeActionProvider::CodeActionOptions(
                    CodeActionOptions {
                        code_action_kinds: Some(vec![
                            CodeActionKind::QuickFix,
                            CodeActionKind::Custom(Cow::Borrowed(SOURCE_FIX_ALL_OXSTYLE)),
                        ]),
                        ..CodeActionOptions::default()
                    },
                )),
                document_formatting_provider: Some(DocumentFormattingProvider::Bool(
                    !format_dynamic,
                )),
                execute_command_provider: Some(ExecuteCommandOptions {
                    commands: vec![
                        COMMAND_APPLY_AUTOFIX.to_owned(),
                        COMMAND_OPEN_RULE_DOC.to_owned(),
                        COMMAND_LINT_FILES.to_owned(),
                        COMMAND_CLEAR_ALL_PROBLEMS.to_owned(),
                    ],
                    ..ExecuteCommandOptions::default()
                }),
                ..ServerCapabilities::default()
            },
            server_info: None,
        })
    }

    async fn initialized(&self, _params: InitializedParams) {
        if self.state.lock().await.supports_configuration {
            let registration = Registration {
                id: "oxstyle-configuration".to_owned(),
                method: "workspace/didChangeConfiguration".to_owned(),
                register_options: Some(json!(DidChangeConfigurationRegistrationOptions {
                    section: Some(Section::String("oxstyle".to_owned())),
                })),
            };
            let _ = self.client.register_capability(vec![registration]).await;
        }
    }

    async fn shutdown(&self) -> Result<()> {
        self.deregister_all_formatters().await;
        Ok(())
    }

    async fn did_open(&self, params: DidOpenTextDocumentParams) {
        let item = params.text_document;
        let uri = item.uri.clone();
        let document = Document {
            uri: uri.clone(),
            path: uri_to_file_path(&uri),
            language_id: String::from(item.language_id),
            version: item.version,
            text: Arc::new(item.text),
            entries: Arc::from(Vec::new()),
        };
        self.state
            .lock()
            .await
            .documents
            .insert(uri.clone(), document);
        self.maybe_warn_empty_config(&uri).await;
        self.validate(uri.clone()).await;
        self.register_formatter(&uri).await;
    }

    async fn did_change(&self, params: DidChangeTextDocumentParams) {
        let uri = params.text_document.text_document_identifier.uri;
        let version = params.text_document.version;
        {
            let mut state = self.state.lock().await;
            let Some(document) = state.documents.get_mut(&uri) else {
                return;
            };
            apply_content_changes(Arc::make_mut(&mut document.text), &params.content_changes);
            document.version = version;
        }
        self.register_formatter(&uri).await;
        let settings = self.settings_for(&uri).await;
        if settings.run_mode() != RunMode::OnType {
            return;
        }
        let client = self.client.clone();
        let state = Arc::clone(&self.state);
        let debounce = self.debounce;
        tokio::spawn(async move {
            if !debounce.is_zero() {
                tokio::time::sleep(debounce).await;
            }
            let current = state
                .lock()
                .await
                .documents
                .get(&uri)
                .map(|document| document.version);
            if current == Some(version) {
                validate_document(client, state, uri).await;
            }
        });
    }

    async fn did_save(&self, params: DidSaveTextDocumentParams) {
        let uri = params.text_document.uri;
        {
            let mut state = self.state.lock().await;
            if let Some(document) = state.documents.get_mut(&uri)
                && let Some(text) = params.text
            {
                document.text = Arc::new(text);
            }
        }
        self.register_formatter(&uri).await;
        let settings = self.settings_for(&uri).await;
        if settings.run_mode() == RunMode::OnSave {
            self.validate(uri).await;
        }
    }

    async fn did_close(&self, params: DidCloseTextDocumentParams) {
        let uri = params.text_document.uri;
        {
            let mut state = self.state.lock().await;
            state.documents.remove(&uri);
            state.workspaces.remove(&uri);
            state.settings_cache.remove(&uri);
            state.warned_invalid_settings.remove(&uri);
            state.published.remove(&uri);
        }
        self.deregister_formatter(&uri).await;
        self.client.publish_diagnostics(uri, Vec::new(), None).await;
    }

    async fn did_change_configuration(&self, params: DidChangeConfigurationParams) {
        let error = {
            let mut state = self.state.lock().await;
            state.settings_cache.clear();
            state.workspaces.clear();
            state.warned_empty_config.clear();
            state.warned_invalid_settings.clear();
            match Settings::from_json(&params.settings) {
                Ok(settings) => {
                    state.global_settings = Arc::new(settings);
                    None
                }
                Err(error) => Some(error),
            }
        };
        if let Some(error) = error {
            self.client
                .show_message(
                    MessageType::Warning,
                    format!("oxstyle: invalid settings: {error}"),
                )
                .await;
        }
        self.deregister_all_formatters().await;
        self.validate_all().await;
        self.register_open_formatters().await;
    }

    async fn did_change_watched_files(&self, _params: DidChangeWatchedFilesParams) {
        {
            let mut state = self.state.lock().await;
            state.workspaces.clear();
        }
        self.validate_all().await;
    }

    async fn did_change_workspace_folders(&self, params: DidChangeWorkspaceFoldersParams) {
        {
            let mut state = self.state.lock().await;
            for removed in &params.event.removed {
                if let Some(path) = uri_to_file_path(&removed.uri) {
                    state.folders.retain(|folder| folder != &path);
                }
            }
            for added in &params.event.added {
                if let Some(path) = uri_to_file_path(&added.uri) {
                    state.folders.push(path);
                }
            }
            if let Some(first) = state.folders.first() {
                state.root = first.clone();
            }
            state.settings_cache.clear();
            state.workspaces.clear();
            state.warned_empty_config.clear();
            state.warned_invalid_settings.clear();
        }
        self.deregister_all_formatters().await;
        self.validate_all().await;
        self.register_open_formatters().await;
    }

    async fn completion(&self, params: CompletionParams) -> Result<Option<CompletionResponse>> {
        let uri = params.text_document_position_params.text_document.uri;
        let position = params.text_document_position_params.position;
        let settings = self.settings_for(&uri).await;
        let state = self.state.lock().await;
        let Some(document) = state.documents.get(&uri) else {
            return Ok(Some(Vec::new().into()));
        };
        if !settings.validates(&document.language_id) || !settings.completes(&document.language_id)
        {
            return Ok(Some(Vec::new().into()));
        }
        let text = document.text.as_str();
        let index = LineIndex::new(text);
        let line_start = byte_offset_of_position(text, &index, Position::new(position.line, 0));
        let line_end =
            byte_offset_of_position(text, &index, Position::new(position.line, u32::MAX));
        let cursor = byte_offset_of_position(text, &index, position).min(text.len());
        let before = &text[line_start.min(cursor)..cursor];
        let after = &text[cursor..line_end.max(cursor).min(text.len())];
        let disable_type = get_disable_type(before, after);
        let needless: Vec<(&str, Range)> = document
            .entries
            .iter()
            .filter(|entry| {
                code_as_str(entry.diagnostic.code.as_ref()) == Some("--report-needless-disables")
            })
            .filter_map(|entry| {
                get_disable_diagnostic_rule(&entry.diagnostic)
                    .map(|rule| (rule, entry.diagnostic.range))
            })
            .collect();
        let mut this_line = BTreeSet::new();
        let mut next_line = BTreeSet::new();
        for entry in document.entries.iter() {
            let diagnostic = &entry.diagnostic;
            let Some(code) = code_as_str(diagnostic.code.as_ref()) else {
                continue;
            };
            if code == "CssSyntaxError" || is_disable_report_rule(code) {
                continue;
            }
            if needless
                .iter()
                .any(|(rule, range)| *rule == code && *range == diagnostic.range)
            {
                continue;
            }
            if diagnostic.range.start.line == position.line {
                this_line.insert(code);
            } else if diagnostic.range.start.line == position.line.saturating_add(1) {
                next_line.insert(code);
            }
        }
        let mut items = Vec::new();
        match disable_type {
            Some("oxstyle-disable-line" | "stylelint-disable-line") => {
                for rule in this_line {
                    items.push(CompletionItem {
                        label: rule.to_owned(),
                        kind: Some(CompletionItemKind::Snippet),
                        detail: Some(format!("disable {rule} rule. (oxstyle)")),
                        ..CompletionItem::default()
                    });
                }
            }
            Some(
                "oxstyle-disable"
                | "oxstyle-disable-next-line"
                | "stylelint-disable"
                | "stylelint-disable-next-line",
            ) => {
                for rule in next_line {
                    items.push(CompletionItem {
                        label: rule.to_owned(),
                        kind: Some(CompletionItemKind::Snippet),
                        detail: Some(format!("disable {rule} rule. (oxstyle)")),
                        ..CompletionItem::default()
                    });
                }
            }
            _ => {
                let line_rule = if this_line.len() == 1 {
                    this_line.iter().next().copied().unwrap_or("rule")
                } else {
                    "rule"
                };
                let next_rule = if next_line.len() == 1 {
                    next_line.iter().next().copied().unwrap_or("rule")
                } else {
                    "rule"
                };
                items.push(disable_completion_item("oxstyle-disable-line", line_rule));
                items.push(disable_completion_item(
                    "oxstyle-disable-next-line",
                    next_rule,
                ));
                items.push(disable_completion_item("oxstyle-disable", ""));
            }
        }
        Ok(Some(CompletionResponse::CompletionItemList(items)))
    }

    async fn code_action(
        &self,
        params: CodeActionParams,
    ) -> Result<Option<Vec<CodeActionResponse>>> {
        let uri = params.text_document.uri;
        let settings = self.settings_for(&uri).await;
        let doc = {
            let state = self.state.lock().await;
            state.documents.get(&uri).cloned()
        };
        let Some(mut doc) = doc else {
            return Ok(Some(Vec::new()));
        };
        if !settings.validates(&doc.language_id) {
            return Ok(Some(Vec::new()));
        }
        let only: Option<HashSet<&str>> = params
            .context
            .only
            .as_ref()
            .map(|kinds| kinds.iter().map(kind_str).collect());
        let wants_fix_all = only.as_ref().is_some_and(|only| {
            only.contains("source.fixAll") || only.contains(SOURCE_FIX_ALL_OXSTYLE)
        });
        let wants_source = only.as_ref().is_some_and(|only| only.contains("source"));
        let quickfix_allowed = only.is_none()
            || only.as_ref().is_some_and(|only| {
                only.contains("quickfix")
                    || only.contains("source.fixAll")
                    || only.contains(SOURCE_FIX_ALL_OXSTYLE)
                    || only.contains("source")
            });
        let mut actions: Vec<CodeActionResponse> = Vec::new();
        if wants_fix_all {
            if let Some(fixed) = self.fixed_text(&uri, &settings, &doc).await? {
                let edits = create_text_edits(&doc.text, &fixed);
                if !edits.is_empty() {
                    actions.push(CodeActionResponse::CodeAction(CodeAction {
                        title: "Fix all oxstyle auto-fixable problems".to_owned(),
                        kind: Some(CodeActionKind::Custom(Cow::Borrowed(
                            SOURCE_FIX_ALL_OXSTYLE,
                        ))),
                        edit: Some(workspace_edit(&uri, doc.version, edits)),
                        ..CodeAction::default()
                    }));
                }
            }
            let latest = {
                let state = self.state.lock().await;
                state.documents.get(&uri).cloned()
            };
            let Some(latest) = latest else {
                return Ok(Some(Vec::new()));
            };
            doc = latest;
        }
        let source = stripped_text(&doc.text);
        let units = bom_units(&doc.text);
        if wants_source {
            let command = Command {
                title: "Fix all oxstyle auto-fixable problems".to_owned(),
                tooltip: None,
                command: COMMAND_APPLY_AUTOFIX.to_owned(),
                arguments: Some(vec![json!({
                    "uri": uri,
                    "version": doc.version,
                })]),
            };
            actions.push(CodeActionResponse::CodeAction(CodeAction {
                title: "Fix all oxstyle auto-fixable problems".to_owned(),
                kind: Some(CodeActionKind::Source),
                command: Some(command),
                ..CodeAction::default()
            }));
        }
        if quickfix_allowed {
            let location = settings.disable_rule_location();
            let eol = line_ending();
            let source_index = LineIndex::new(source);
            let mut seen_line: HashSet<(&str, u32)> = HashSet::new();
            let mut seen_file: HashSet<&str> = HashSet::new();
            let mut seen_docs: HashSet<&str> = HashSet::new();
            for diagnostic in &params.context.diagnostics {
                if diagnostic.source.as_deref() != Some("oxstyle") {
                    continue;
                }
                let Some(code) = code_as_str(diagnostic.code.as_ref()) else {
                    continue;
                };
                let Some(entry) = doc.entries.iter().find(|entry| {
                    entry.diagnostic.range == diagnostic.range
                        && entry.diagnostic.code == diagnostic.code
                        && entry.diagnostic.message == diagnostic.message
                }) else {
                    continue;
                };
                if let Some(edit_info) = &entry.fix {
                    let range = lint::range_from_utf16_offsets(
                        source,
                        &source_index,
                        edit_info.range[0],
                        edit_info.range[1],
                        units,
                    );
                    actions.push(CodeActionResponse::CodeAction(CodeAction {
                        title: format!("Fix this {code} problem"),
                        kind: Some(CodeActionKind::QuickFix),
                        edit: Some(workspace_edit(
                            &uri,
                            doc.version,
                            vec![TextEdit {
                                range,
                                new_text: edit_info.text.clone(),
                            }],
                        )),
                        ..CodeAction::default()
                    }));
                }
                if !is_disable_report_rule(code) {
                    let line = diagnostic.range.start.line;
                    if seen_line.insert((code, line)) {
                        actions.push(CodeActionResponse::CodeAction(disable_line_action(
                            &doc,
                            source,
                            &source_index,
                            units,
                            diagnostic.range.start.line,
                            code,
                            location,
                            eol,
                        )));
                    }
                    if seen_file.insert(code) {
                        actions.push(CodeActionResponse::CodeAction(disable_file_action(
                            &doc, source, units, code, eol,
                        )));
                    }
                }
                if seen_docs.insert(code)
                    && let Some(href) = diagnostic
                        .code_description
                        .as_ref()
                        .map(|description| description.href.clone())
                {
                    let command = Command {
                        title: format!("Open documentation for {code}"),
                        tooltip: None,
                        command: COMMAND_OPEN_RULE_DOC.to_owned(),
                        arguments: Some(vec![json!({ "uri": href })]),
                    };
                    actions.push(CodeActionResponse::CodeAction(CodeAction {
                        title: format!("Show documentation for {code}"),
                        kind: Some(CodeActionKind::QuickFix),
                        command: Some(command),
                        ..CodeAction::default()
                    }));
                }
            }
            add_fix_all_for_rule_actions(&doc, &mut actions, source, &source_index, units);
        }
        Ok(Some(actions))
    }

    async fn formatting(&self, params: DocumentFormattingParams) -> Result<Option<Vec<TextEdit>>> {
        let uri = params.text_document.uri;
        let settings = self.settings_for(&uri).await;
        let doc = {
            let state = self.state.lock().await;
            state.documents.get(&uri).cloned()
        };
        let Some(doc) = doc else {
            return Ok(None);
        };
        if !settings.validates(&doc.language_id) {
            return Ok(None);
        }
        let text = Arc::clone(&doc.text);
        let options = params.options;
        let fixed_text = tokio::task::spawn_blocking(move || {
            crate::formatting::format_document(text.as_str(), &options)
        })
        .await
        .map_err(|_| Error::internal_error())?;
        Ok(Some(create_text_edits(&doc.text, &fixed_text)))
    }

    async fn execute_command(&self, params: ExecuteCommandParams) -> Result<Option<LspAny>> {
        let arguments = params.arguments.unwrap_or_default();
        match params.command.as_str() {
            COMMAND_APPLY_AUTOFIX => {
                let Some(args) = arguments
                    .first()
                    .cloned()
                    .and_then(|value| serde_json::from_value::<AutoFixArgs>(value).ok())
                else {
                    return Ok(None);
                };
                let settings = self.settings_for(&args.uri).await;
                let doc = {
                    let state = self.state.lock().await;
                    state.documents.get(&args.uri).cloned()
                };
                let Some(doc) = doc else {
                    return Ok(None);
                };
                if doc.version != args.version || !settings.validates(&doc.language_id) {
                    return Ok(None);
                }
                let Some(fixed) = self.fixed_text(&args.uri, &settings, &doc).await? else {
                    return Ok(None);
                };
                let edits = create_text_edits(&doc.text, &fixed);
                if edits.is_empty() {
                    return Ok(None);
                }
                let edit = workspace_edit(&args.uri, doc.version, edits);
                let _ = self.client.apply_edit(edit).await;
            }
            COMMAND_OPEN_RULE_DOC => {
                let Some(uri) = arguments
                    .first()
                    .and_then(|value| value.get("uri"))
                    .and_then(Value::as_str)
                    .and_then(|uri| uri.parse::<Uri>().ok())
                else {
                    return Ok(None);
                };
                let params = ShowDocumentParams {
                    uri,
                    external: Some(true),
                    take_focus: Some(true),
                    selection: None,
                };
                if !self.client.show_document(params).await.unwrap_or(false) {
                    return Err(Error::internal_error());
                }
            }
            COMMAND_CLEAR_ALL_PROBLEMS => {
                let uris: Vec<Uri> = {
                    let mut state = self.state.lock().await;
                    let uris: Vec<Uri> = state.published.drain().collect();
                    for uri in &uris {
                        if let Some(doc) = state.documents.get_mut(uri) {
                            doc.entries = Arc::from(Vec::new());
                        }
                    }
                    uris
                };
                for uri in uris {
                    self.client.publish_diagnostics(uri, Vec::new(), None).await;
                }
            }
            COMMAND_LINT_FILES => {
                let folder_arg = arguments
                    .first()
                    .and_then(Value::as_str)
                    .and_then(|uri| uri.parse::<Uri>().ok())
                    .and_then(|uri| uri_to_file_path(&uri));
                let folders: Vec<PathBuf> = match folder_arg {
                    Some(folder) => vec![folder],
                    None => match self.client.workspace_folders().await {
                        Ok(Some(folders)) => folders
                            .into_iter()
                            .filter_map(|folder: WorkspaceFolder| uri_to_file_path(&folder.uri))
                            .collect(),
                        _ => Vec::new(),
                    },
                };
                for folder in folders {
                    let folder_uri = file_path_to_uri(&folder);
                    let settings = match &folder_uri {
                        Some(uri) => self.settings_for(uri).await,
                        None => Arc::clone(&self.state.lock().await.global_settings),
                    };
                    let glob = settings.lint_files_glob().to_owned();
                    let options = self.state.lock().await.options.clone();
                    let (results, notices) = tokio::task::spawn_blocking(move || {
                        lint::lint_files(&options, &settings, &folder, &glob)
                    })
                    .await
                    .map_err(|_| Error::internal_error())?;
                    for notice in notices {
                        let is_error = notice.is_error();
                        let text = if is_error {
                            format!("oxstyle: {}", notice.message)
                        } else {
                            notice.message
                        };
                        self.client
                            .show_message(
                                if is_error {
                                    MessageType::Error
                                } else {
                                    MessageType::Warning
                                },
                                text,
                            )
                            .await;
                    }
                    for result in results {
                        if result.fatal {
                            continue;
                        }
                        let Some(uri) = file_path_to_uri(&result.path) else {
                            continue;
                        };
                        let version = {
                            let mut state = self.state.lock().await;
                            if let Some(doc) = state.documents.get_mut(&uri) {
                                doc.entries = Arc::from(result.entries);
                                Some(doc.version)
                            } else {
                                None
                            }
                        };
                        if !result.diagnostics.is_empty() {
                            self.state.lock().await.published.insert(uri.clone());
                        }
                        self.client
                            .publish_diagnostics(uri, result.diagnostics, version)
                            .await;
                    }
                }
            }
            _ => {}
        }
        Ok(None)
    }
}

fn disable_line_action(
    document: &Document,
    source: &str,
    index: &LineIndex,
    units: u32,
    line: u32,
    rule: &str,
    location: DisableRuleLocation,
    eol: &str,
) -> CodeAction {
    let (range, new_text) = match location {
        DisableRuleLocation::SameLine => (
            Range::new(Position::new(line, u32::MAX), Position::new(line, u32::MAX)),
            format!(" /* oxstyle-disable-line {rule} */"),
        ),
        DisableRuleLocation::SeparateLine => {
            let prefix_units = if line == 0 { units } else { 0 };
            let line_start = byte_offset_of_position(source, index, Position::new(line, 0));
            let line_end = byte_offset_of_position(source, index, Position::new(line, u32::MAX));
            let line_text = &source[line_start..line_end];
            let indentation: String = line_text
                .chars()
                .take_while(|ch| *ch == ' ' || *ch == '\t')
                .collect();
            (
                Range::new(
                    Position::new(line, prefix_units),
                    Position::new(line, prefix_units),
                ),
                format!("{indentation}/* oxstyle-disable-next-line {rule} */{eol}"),
            )
        }
    };
    CodeAction {
        title: format!("Disable {rule} for this line"),
        kind: Some(CodeActionKind::QuickFix),
        edit: Some(workspace_edit(
            &document.uri,
            document.version,
            vec![TextEdit { range, new_text }],
        )),
        ..CodeAction::default()
    }
}

fn disable_file_action(
    document: &Document,
    source: &str,
    units: u32,
    rule: &str,
    eol: &str,
) -> CodeAction {
    let shebang = source.starts_with("#!");
    let (line, character) = if shebang { (1, 0) } else { (0, units) };
    CodeAction {
        title: format!("Disable {rule} for the entire file"),
        kind: Some(CodeActionKind::QuickFix),
        edit: Some(workspace_edit(
            &document.uri,
            document.version,
            vec![TextEdit {
                range: Range::new(
                    Position::new(line, character),
                    Position::new(line, character),
                ),
                new_text: format!("/* oxstyle-disable {rule} */{eol}"),
            }],
        )),
        ..CodeAction::default()
    }
}

type RuleEditBatches<'a> = Vec<(&'a str, Vec<(u32, u32, TextEdit)>)>;

fn add_fix_all_for_rule_actions(
    document: &Document,
    actions: &mut Vec<CodeActionResponse>,
    source: &str,
    source_index: &LineIndex,
    units: u32,
) {
    let mut by_rule: RuleEditBatches<'_> = Vec::new();
    for entry in document.entries.iter() {
        let Some(edit_info) = &entry.fix else {
            continue;
        };
        let range = lint::range_from_utf16_offsets(
            source,
            source_index,
            edit_info.range[0],
            edit_info.range[1],
            units,
        );
        let rule = code_as_str(entry.diagnostic.code.as_ref()).unwrap_or_default();
        let edit = (
            edit_info.range[0],
            edit_info.range[1],
            TextEdit {
                range,
                new_text: edit_info.text.clone(),
            },
        );
        match by_rule.iter_mut().find(|(existing, _)| *existing == rule) {
            Some((_, edits)) => edits.push(edit),
            None => by_rule.push((rule, vec![edit])),
        }
    }
    for (rule, mut edits) in by_rule {
        if edits.len() < 2 {
            continue;
        }
        edits.sort_by_key(|(start, end, _)| (*start, *end));
        let mut non_overlapping = Vec::new();
        let mut last_end = 0u32;
        let mut has_previous = false;
        for (start, end, edit) in edits {
            if has_previous && start < last_end {
                continue;
            }
            non_overlapping.push(edit);
            last_end = end;
            has_previous = true;
        }
        if non_overlapping.len() < 2 {
            continue;
        }
        actions.push(CodeActionResponse::CodeAction(CodeAction {
            title: format!("Fix all {rule} problems"),
            kind: Some(CodeActionKind::QuickFix),
            edit: Some(workspace_edit(
                &document.uri,
                document.version,
                non_overlapping,
            )),
            ..CodeAction::default()
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxstyle::LintPatch;
    use std::collections::VecDeque;
    use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};
    use tower_lsp_server::Server;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("oxstyle-lsp-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn write(&self, name: &str, text: &str) -> PathBuf {
            let path = self.0.join(name);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).unwrap();
            }
            std::fs::write(&path, text).unwrap();
            path
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn options(cwd: PathBuf) -> Options {
        Options {
            cwd,
            config: None,
            config_basedir: None,
            patch: LintPatch::default(),
            custom_syntax: None,
            quiet: false,
            validate: true,
            ignore_path: Vec::new(),
            ignore_pattern: Vec::new(),
            default_ignores: true,
        }
    }

    struct TestClient {
        req: DuplexStream,
        res: DuplexStream,
        responses: VecDeque<String>,
        buffer: Vec<u8>,
    }

    impl TestClient {
        fn spawn(options: Options) -> Self {
            let (req_client, req_server) = tokio::io::duplex(4096);
            let (res_server, res_client) = tokio::io::duplex(4096);
            let (service, socket) = tower_lsp_server::LspService::new(|client| {
                let mut backend = Backend::new(client, options);
                backend.debounce = Duration::ZERO;
                backend
            });
            tokio::spawn(Server::new(req_server, res_server, socket).serve(service));
            Self {
                req: req_client,
                res: res_client,
                responses: VecDeque::new(),
                buffer: Vec::new(),
            }
        }

        fn encode(payload: &str) -> String {
            format!("Content-Length: {}\r\n\r\n{payload}", payload.len())
        }

        fn decode(buffer: &mut Vec<u8>) -> Vec<String> {
            let mut out = Vec::new();
            while let Some(pos) = buffer.windows(4).position(|w| w == b"\r\n\r\n") {
                let header = std::str::from_utf8(&buffer[..pos]).unwrap();
                let len: usize = header
                    .strip_prefix("Content-Length: ")
                    .unwrap()
                    .parse()
                    .unwrap();
                let body_start = pos + 4;
                let body_end = body_start + len;
                if buffer.len() < body_end {
                    break;
                }
                let body = String::from_utf8(buffer[body_start..body_end].to_vec()).unwrap();
                out.push(body);
                buffer.drain(..body_end);
            }
            out
        }

        async fn send(&mut self, value: Value) {
            let text = serde_json::to_string(&value).unwrap();
            let frame = Self::encode(&text);
            self.req.write_all(frame.as_bytes()).await.unwrap();
        }

        async fn recv(&mut self) -> Value {
            while self.responses.is_empty() {
                let mut buf = vec![0u8; 8192];
                let n = self.res.read(&mut buf).await.unwrap();
                assert_ne!(n, 0, "server closed the connection");
                self.buffer.extend_from_slice(&buf[..n]);
                for body in Self::decode(&mut self.buffer) {
                    self.responses.push_back(body);
                }
            }
            let body = self.responses.pop_front().unwrap();
            serde_json::from_str(&body).unwrap()
        }

        async fn recv_method(&mut self, method: &str) -> Value {
            loop {
                let value = tokio::time::timeout(Duration::from_secs(5), self.recv())
                    .await
                    .unwrap_or_else(|_| panic!("timed out waiting for {method}"));
                if value.get("method").and_then(Value::as_str) == Some(method) {
                    return value;
                }
            }
        }
    }

    #[tokio::test]
    async fn initialize_matches_the_oxstyle_language_server_capabilities() {
        let dir = TempDir::new("init");
        let mut client = TestClient::spawn(options(dir.0.clone()));
        client
            .send(json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "initialize",
                "params": {
                    "processId": null,
                    "rootUri": null,
                    "capabilities": {},
                    "workspaceFolders": [{
                        "uri": file_path_to_uri(&dir.0).unwrap(),
                        "name": "workspace"
                    }]
                }
            }))
            .await;
        let response = client.recv().await;
        assert_eq!(
            response["result"]["capabilities"],
            json!({
                "codeActionProvider": {
                    "codeActionKinds": ["quickfix", "source.fixAll.oxstyle"]
                },
                "completionProvider": {},
                "documentFormattingProvider": true,
                "executeCommandProvider": {
                    "commands": [
                        "oxstyle.applyAutoFix",
                        "oxstyle.openRuleDoc",
                        "oxstyle.lintFiles",
                        "oxstyle.clearAllProblems"
                    ]
                },
                "textDocumentSync": 1
            })
        );
        assert!(response["result"].get("serverInfo").is_none());
    }

    #[tokio::test]
    async fn diagnostics_code_actions_completions_and_close_follow_oxstyle() {
        let dir = TempDir::new("flow");
        dir.write(
            ".oxstylerc.json",
            r#"{"rules":{"block-no-empty":true,"color-hex-length":"short"}}"#,
        );
        let uri = file_path_to_uri(&dir.0.join("a.css")).unwrap();
        let mut client = TestClient::spawn(options(dir.0.clone()));
        client
            .send(json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "initialize",
                "params": {
                    "processId": null,
                    "rootUri": null,
                    "capabilities": {},
                    "workspaceFolders": [{"uri": file_path_to_uri(&dir.0).unwrap(), "name": "w"}]
                }
            }))
            .await;
        let _ = client.recv().await;
        client
            .send(json!({"jsonrpc":"2.0","method":"initialized","params":{}}))
            .await;
        client
            .send(json!({
                "jsonrpc": "2.0",
                "method": "textDocument/didOpen",
                "params": {
                    "textDocument": {
                        "uri": uri,
                        "languageId": "css",
                        "version": 1,
                        "text": "a { color: #FFFFFF; }"
                    }
                }
            }))
            .await;
        let publish = client.recv_method("textDocument/publishDiagnostics").await;
        let diagnostics = publish["params"]["diagnostics"].as_array().unwrap();
        assert_eq!(diagnostics.len(), 1);
        let diagnostic = &diagnostics[0];
        assert_eq!(diagnostic["source"], "oxstyle");
        assert_eq!(diagnostic["code"], "color-hex-length");
        assert_eq!(diagnostic["severity"], 1);
        assert_eq!(
            diagnostic["codeDescription"]["href"],
            "https://stylelint.io/user-guide/rules/color-hex-length/"
        );
        assert!(
            diagnostic["message"]
                .as_str()
                .unwrap()
                .contains("color-hex-length")
        );
        let status = client.recv_method("oxstyle/status").await;
        assert_eq!(status["params"]["state"], 1);

        client
            .send(json!({
                "jsonrpc": "2.0",
                "id": 2,
                "method": "textDocument/codeAction",
                "params": {
                    "textDocument": {"uri": uri},
                    "range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 0}},
                    "context": {"diagnostics": [diagnostic], "only": null}
                }
            }))
            .await;
        let response = client.recv().await;
        let actions = response["result"].as_array().unwrap();
        let titles: Vec<&str> = actions
            .iter()
            .map(|action| action["title"].as_str().unwrap())
            .collect();
        assert!(
            titles.contains(&"Fix this color-hex-length problem"),
            "{titles:?}"
        );
        assert!(
            titles.contains(&"Disable color-hex-length for this line"),
            "{titles:?}"
        );
        assert!(
            titles.contains(&"Disable color-hex-length for the entire file"),
            "{titles:?}"
        );
        assert!(
            titles.contains(&"Show documentation for color-hex-length"),
            "{titles:?}"
        );

        client
            .send(json!({
                "jsonrpc": "2.0",
                "id": 3,
                "method": "textDocument/codeAction",
                "params": {
                    "textDocument": {"uri": uri},
                    "range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 0}},
                    "context": {"diagnostics": [], "only": ["source.fixAll.oxstyle"]}
                }
            }))
            .await;
        let response = client.recv().await;
        let action = &response["result"][0];
        assert_eq!(action["title"], "Fix all oxstyle auto-fixable problems");
        assert_eq!(action["kind"], "source.fixAll.oxstyle");
        assert!(action["edit"]["documentChanges"][0]["edits"].is_array());

        client
            .send(json!({
                "jsonrpc": "2.0",
                "id": 4,
                "method": "textDocument/completion",
                "params": {
                    "textDocument": {"uri": uri},
                    "position": {"line": 0, "character": 0}
                }
            }))
            .await;
        let response = client.recv().await;
        let items = response["result"].as_array().unwrap();
        let labels: Vec<&str> = items
            .iter()
            .map(|item| item["label"].as_str().unwrap())
            .collect();
        assert_eq!(
            labels,
            [
                "oxstyle-disable-line",
                "oxstyle-disable-next-line",
                "oxstyle-disable"
            ]
        );
        assert!(items[0]["detail"].as_str().unwrap().contains("(oxstyle)"));
        assert!(
            items[0]["textEdit"]["newText"]
                .as_str()
                .or_else(|| items[0]["insertText"].as_str())
                .is_some_and(|text| text.contains("oxstyle-disable-line"))
        );

        client
            .send(json!({
                "jsonrpc": "2.0",
                "id": 5,
                "method": "textDocument/formatting",
                "params": {
                    "textDocument": {"uri": uri},
                    "options": {
                        "tabSize": 2,
                        "insertSpaces": true,
                        "trimTrailingWhitespace": true,
                        "insertFinalNewline": true
                    }
                }
            }))
            .await;
        let response = client.recv().await;
        let edits = response["result"].as_array().unwrap();
        assert_eq!(edits.len(), 1);
        assert_eq!(edits[0]["newText"], "\n");
        assert_eq!(
            edits[0]["range"],
            json!({
                "start": {"line": 0, "character": 21},
                "end": {"line": 0, "character": 21}
            })
        );

        client
            .send(json!({
                "jsonrpc": "2.0",
                "method": "textDocument/didChange",
                "params": {
                    "textDocument": {"uri": uri, "version": 2},
                    "contentChanges": [{"text": "b {}"}]
                }
            }))
            .await;
        let publish = loop {
            let value = client.recv_method("textDocument/publishDiagnostics").await;
            if value["params"]["version"] == 2 {
                break value;
            }
        };
        assert_eq!(
            publish["params"]["diagnostics"][0]["code"],
            "block-no-empty"
        );

        client
            .send(json!({
                "jsonrpc": "2.0",
                "method": "textDocument/didClose",
                "params": {"textDocument": {"uri": uri}}
            }))
            .await;
        let empty = client.recv_method("textDocument/publishDiagnostics").await;
        assert_eq!(empty["params"]["diagnostics"], json!([]));
    }

    #[tokio::test]
    async fn malformed_configuration_warns_and_keeps_the_previous_settings() {
        let dir = TempDir::new("bad-settings");
        dir.write(
            ".oxstylerc.json",
            r#"{"rules":{"color-hex-length":"short"}}"#,
        );
        let uri = file_path_to_uri(&dir.0.join("a.css")).unwrap();
        let mut client = TestClient::spawn(options(dir.0.clone()));
        client
            .send(json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "initialize",
                "params": {
                    "processId": null,
                    "rootUri": null,
                    "capabilities": {},
                    "workspaceFolders": [{"uri": file_path_to_uri(&dir.0).unwrap(), "name": "w"}]
                }
            }))
            .await;
        let _ = client.recv().await;
        client
            .send(json!({"jsonrpc":"2.0","method":"initialized","params":{}}))
            .await;
        client
            .send(json!({
                "jsonrpc": "2.0",
                "method": "workspace/didChangeConfiguration",
                "params": {
                    "settings": {
                        "oxstyle": { "validate": 5 }
                    }
                }
            }))
            .await;
        let warning = client.recv_method("window/showMessage").await;
        assert_eq!(warning["params"]["type"], 2);
        assert!(
            warning["params"]["message"]
                .as_str()
                .unwrap()
                .starts_with("oxstyle: invalid settings: "),
            "{warning}"
        );

        client
            .send(json!({
                "jsonrpc": "2.0",
                "method": "textDocument/didOpen",
                "params": {
                    "textDocument": {
                        "uri": uri,
                        "languageId": "css",
                        "version": 1,
                        "text": "a { color: #FFFFFF; }"
                    }
                }
            }))
            .await;
        let publish = client.recv_method("textDocument/publishDiagnostics").await;
        assert_eq!(
            publish["params"]["diagnostics"][0]["code"], "color-hex-length",
            "the previous default settings still validate CSS"
        );
    }

    #[tokio::test]
    async fn dynamic_formatter_is_reregistered_after_configuration_change() {
        let dir = TempDir::new("dynamic-format");
        dir.write(".oxstylerc.json", r#"{"rules":{"block-no-empty":true}}"#);
        let uri = file_path_to_uri(&dir.0.join("a.css")).unwrap();
        let mut client = TestClient::spawn(options(dir.0.clone()));
        client
            .send(json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "initialize",
                "params": {
                    "processId": null,
                    "rootUri": null,
                    "capabilities": {
                        "textDocument": {"formatting": {"dynamicRegistration": true}}
                    },
                    "workspaceFolders": [{"uri": file_path_to_uri(&dir.0).unwrap(), "name": "w"}]
                }
            }))
            .await;
        let response = client.recv().await;
        assert_eq!(
            response["result"]["capabilities"]["documentFormattingProvider"],
            false
        );
        client
            .send(json!({"jsonrpc":"2.0","method":"initialized","params":{}}))
            .await;
        client
            .send(json!({
                "jsonrpc": "2.0",
                "method": "textDocument/didOpen",
                "params": {
                    "textDocument": {
                        "uri": uri,
                        "languageId": "css",
                        "version": 1,
                        "text": "a {}"
                    }
                }
            }))
            .await;
        let register = client.recv_method("client/registerCapability").await;
        assert_eq!(
            register["params"]["registrations"][0]["method"],
            "textDocument/formatting"
        );
        client
            .send(json!({
                "jsonrpc": "2.0",
                "id": register["id"].clone(),
                "result": null
            }))
            .await;

        client
            .send(json!({
                "jsonrpc": "2.0",
                "method": "workspace/didChangeConfiguration",
                "params": {"settings": {}}
            }))
            .await;
        let unregister = client.recv_method("client/unregisterCapability").await;
        client
            .send(json!({
                "jsonrpc": "2.0",
                "id": unregister["id"].clone(),
                "result": null
            }))
            .await;
        let reregister = client.recv_method("client/registerCapability").await;
        assert_eq!(
            reregister["params"]["registrations"][0]["method"], "textDocument/formatting",
            "open documents are registered again after the cache reset"
        );
        client
            .send(json!({
                "jsonrpc": "2.0",
                "id": reregister["id"].clone(),
                "result": null
            }))
            .await;
    }

    #[tokio::test]
    async fn clear_all_problems_command_clears_published_diagnostics() {
        let dir = TempDir::new("clear-problems");
        dir.write(".oxstylerc.json", r#"{"rules":{"block-no-empty":true}}"#);
        let uri = file_path_to_uri(&dir.0.join("a.css")).unwrap();
        let mut client = TestClient::spawn(options(dir.0.clone()));
        client
            .send(json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "initialize",
                "params": {
                    "processId": null,
                    "rootUri": null,
                    "capabilities": {},
                    "workspaceFolders": [{"uri": file_path_to_uri(&dir.0).unwrap(), "name": "w"}]
                }
            }))
            .await;
        let _ = client.recv().await;
        client
            .send(json!({"jsonrpc":"2.0","method":"initialized","params":{}}))
            .await;
        client
            .send(json!({
                "jsonrpc": "2.0",
                "method": "textDocument/didOpen",
                "params": {
                    "textDocument": {
                        "uri": uri,
                        "languageId": "css",
                        "version": 1,
                        "text": "a {}"
                    }
                }
            }))
            .await;
        let publish = client.recv_method("textDocument/publishDiagnostics").await;
        assert_eq!(
            publish["params"]["diagnostics"].as_array().unwrap().len(),
            1
        );
        let _ = client.recv_method("oxstyle/status").await;
        client
            .send(json!({
                "jsonrpc": "2.0",
                "id": 2,
                "method": "workspace/executeCommand",
                "params": {"command": "oxstyle.clearAllProblems", "arguments": []}
            }))
            .await;
        let cleared = client.recv_method("textDocument/publishDiagnostics").await;
        assert_eq!(cleared["params"]["diagnostics"], json!([]));
    }

    #[tokio::test]
    async fn lint_files_command_lints_files_on_disk() {
        let dir = TempDir::new("files");
        dir.write(".oxstylerc.json", r#"{"rules":{"block-no-empty":true}}"#);
        let css = dir.write("x.css", "a {}");
        let css_uri = file_path_to_uri(&css).unwrap();
        let mut client = TestClient::spawn(options(dir.0.clone()));
        client
            .send(json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "initialize",
                "params": {
                    "processId": null,
                    "rootUri": null,
                    "capabilities": {},
                    "workspaceFolders": [{"uri": file_path_to_uri(&dir.0).unwrap(), "name": "w"}]
                }
            }))
            .await;
        let _ = client.recv().await;
        client
            .send(json!({"jsonrpc":"2.0","method":"initialized","params":{}}))
            .await;
        client
            .send(json!({
                "jsonrpc": "2.0",
                "id": 2,
                "method": "workspace/executeCommand",
                "params": {
                    "command": "oxstyle.lintFiles",
                    "arguments": [file_path_to_uri(&dir.0).unwrap()]
                }
            }))
            .await;
        let publish = client.recv_method("textDocument/publishDiagnostics").await;
        assert_eq!(publish["params"]["uri"], css_uri.as_str());
        assert_eq!(
            publish["params"]["diagnostics"][0]["code"],
            "block-no-empty"
        );
    }

    #[tokio::test]
    async fn configuration_customizations_are_applied() {
        let dir = TempDir::new("settings");
        dir.write(
            ".oxstylerc.json",
            r#"{"rules":{"color-hex-length":"short"}}"#,
        );
        let uri = file_path_to_uri(&dir.0.join("a.css")).unwrap();
        let mut client = TestClient::spawn(options(dir.0.clone()));
        client
            .send(json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "initialize",
                "params": {
                    "processId": null,
                    "rootUri": null,
                    "capabilities": {},
                    "workspaceFolders": [{"uri": file_path_to_uri(&dir.0).unwrap(), "name": "w"}]
                }
            }))
            .await;
        let _ = client.recv().await;
        client
            .send(json!({"jsonrpc":"2.0","method":"initialized","params":{}}))
            .await;
        client
            .send(json!({
                "jsonrpc": "2.0",
                "method": "textDocument/didOpen",
                "params": {
                    "textDocument": {
                        "uri": uri,
                        "languageId": "css",
                        "version": 1,
                        "text": "a { color: #FFFFFF; }"
                    }
                }
            }))
            .await;
        let publish = client.recv_method("textDocument/publishDiagnostics").await;
        assert_eq!(publish["params"]["diagnostics"][0]["severity"], 1);
        let _ = client.recv_method("oxstyle/status").await;
        client
            .send(json!({
                "jsonrpc": "2.0",
                "method": "workspace/didChangeConfiguration",
                "params": {
                    "settings": {
                        "oxstyle": {
                            "rules": {
                                "customizations": [{
                                    "rule": "color-hex-length",
                                    "severity": "off"
                                }]
                            }
                        }
                    }
                }
            }))
            .await;
        let publish = client.recv_method("textDocument/publishDiagnostics").await;
        assert_eq!(publish["params"]["diagnostics"], json!([]));
    }
    fn fix_all_entry(rule: &str, start: u32, end: u32) -> lint::WarningEntry {
        lint::WarningEntry {
            fix: Some(oxstyle_report::WarningFix {
                range: [start, end],
                text: "x".to_owned(),
            }),
            diagnostic: Diagnostic {
                code: Some(Code::String(rule.to_owned())),
                ..Diagnostic::default()
            },
        }
    }

    #[test]
    fn fix_all_rule_actions_preserve_first_seen_rule_order() {
        let uri = "file:///a.css".parse::<Uri>().expect("file uri");
        let document = Document {
            uri,
            path: None,
            language_id: "css".to_owned(),
            version: 1,
            text: Arc::new("abcd".to_owned()),
            entries: Arc::from(vec![
                fix_all_entry("zeta", 0, 1),
                fix_all_entry("alpha", 0, 1),
                fix_all_entry("zeta", 2, 3),
                fix_all_entry("alpha", 2, 3),
            ]),
        };
        let mut actions = Vec::new();
        add_fix_all_for_rule_actions(&document, &mut actions, "abcd", &LineIndex::new("abcd"), 0);
        let titles: Vec<&str> = actions
            .iter()
            .map(|action| match action {
                CodeActionResponse::CodeAction(action) => action.title.as_str(),
                _ => panic!("expected code action"),
            })
            .collect();
        assert_eq!(titles, ["Fix all zeta problems", "Fix all alpha problems"]);
    }
    fn first_text_edit(action: CodeAction) -> (Range, String) {
        let edit = action.edit.expect("workspace edit");
        let Some(DocumentChange::TextDocumentEdit(change)) = edit
            .document_changes
            .and_then(|changes| changes.into_iter().next())
        else {
            panic!("expected a text document edit");
        };
        let Some(Edit::TextEdit(TextEdit { range, new_text })) = change.edits.into_iter().next()
        else {
            panic!("expected a text edit");
        };
        (range, new_text)
    }

    #[test]
    fn disable_completion_recognizes_oxstyle_and_stylelint_comments() {
        assert_eq!(
            get_disable_type("/* oxstyle-disable-next-line ", "*/"),
            Some("oxstyle-disable-next-line")
        );
        assert_eq!(
            get_disable_type("/* stylelint-disable-line ", "*/"),
            Some("stylelint-disable-line")
        );
        assert_eq!(get_disable_type("/* comment */", ""), None);
    }

    #[test]
    fn disable_actions_keep_a_leading_bom_first() {
        let uri = "file:///a.css".parse::<Uri>().expect("file uri");
        let document = Document {
            uri,
            path: None,
            language_id: "css".to_owned(),
            version: 1,
            text: Arc::new("\u{feff}a {}".to_owned()),
            entries: Arc::from(Vec::new()),
        };
        let source = stripped_text(&document.text);
        let index = LineIndex::new(source);
        let units = bom_units(&document.text);
        let (range, new_text) = first_text_edit(disable_file_action(
            &document,
            source,
            units,
            "block-no-empty",
            "\n",
        ));
        assert_eq!(range.start, Position::new(0, 1));
        assert_eq!(range.end, Position::new(0, 1));
        assert_eq!(new_text, "/* oxstyle-disable block-no-empty */\n");

        let (range, new_text) = first_text_edit(disable_line_action(
            &document,
            source,
            &index,
            units,
            0,
            "block-no-empty",
            DisableRuleLocation::SeparateLine,
            "\n",
        ));
        assert_eq!(range.start, Position::new(0, 1));
        assert_eq!(range.end, Position::new(0, 1));
        assert_eq!(new_text, "/* oxstyle-disable-next-line block-no-empty */\n");

        let mut shebang = document.clone();
        shebang.text = Arc::new("\u{feff}#!/usr/bin/css\na {}".to_owned());
        let shebang_source = stripped_text(&shebang.text);
        let (range, _) = first_text_edit(disable_file_action(
            &shebang,
            shebang_source,
            bom_units(&shebang.text),
            "block-no-empty",
            "\n",
        ));
        assert_eq!(range.start, Position::new(1, 0));
    }
}
