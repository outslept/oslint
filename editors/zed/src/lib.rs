use std::fs;

use zed_extension_api::{self as zed, LanguageServerId, Result, settings::LspSettings};

const GITHUB_REPOSITORY: &str = "outslept/oxstyle";
const EXECUTABLE_NAME: &str = "oxstyle";
const LANGUAGE_SERVER_ARGS: &[&str] = &["--lsp"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ReleaseTarget {
    target_triple: &'static str,
    executable: &'static str,
}

impl ReleaseTarget {
    fn asset_name(self) -> String {
        format!("{EXECUTABLE_NAME}-{}.tar.gz", self.target_triple)
    }

    fn binary_path(self, release_version: &str) -> String {
        format!(
            "{}/{executable}",
            version_directory(release_version),
            executable = self.executable
        )
    }
}

fn release_target(platform: zed::Os, architecture: zed::Architecture) -> Option<ReleaseTarget> {
    let (target_triple, executable) = match (platform, architecture) {
        (zed::Os::Mac, zed::Architecture::Aarch64) => ("aarch64-apple-darwin", EXECUTABLE_NAME),
        (zed::Os::Mac, zed::Architecture::X8664) => ("x86_64-apple-darwin", EXECUTABLE_NAME),
        (zed::Os::Linux, zed::Architecture::Aarch64) => {
            ("aarch64-unknown-linux-musl", EXECUTABLE_NAME)
        }
        (zed::Os::Linux, zed::Architecture::X8664) => {
            ("x86_64-unknown-linux-musl", EXECUTABLE_NAME)
        }
        (zed::Os::Windows, zed::Architecture::Aarch64) => {
            ("aarch64-pc-windows-msvc", "oxstyle.exe")
        }
        (zed::Os::Windows, zed::Architecture::X8664) => ("x86_64-pc-windows-msvc", "oxstyle.exe"),
        _ => return None,
    };
    Some(ReleaseTarget {
        target_triple,
        executable,
    })
}

fn version_directory(release_version: &str) -> String {
    let version = release_version.trim_start_matches('v');
    format!("{EXECUTABLE_NAME}-{version}")
}

fn build_command(
    command: String,
    arguments: Option<Vec<String>>,
    env: Vec<(String, String)>,
) -> zed::Command {
    let args = arguments.unwrap_or_else(|| {
        LANGUAGE_SERVER_ARGS
            .iter()
            .map(|argument| (*argument).to_owned())
            .collect()
    });
    zed::Command { command, args, env }
}

struct OxstyleExtension {
    cached_binary_path: Option<String>,
}

impl OxstyleExtension {
    fn managed_binary_path(&mut self, language_server_id: &LanguageServerId) -> Result<String> {
        if let Some(path) = &self.cached_binary_path
            && fs::metadata(path).is_ok_and(|stat| stat.is_file())
        {
            return Ok(path.clone());
        }

        zed::set_language_server_installation_status(
            language_server_id,
            &zed::LanguageServerInstallationStatus::CheckingForUpdate,
        );
        let release = zed::latest_github_release(
            GITHUB_REPOSITORY,
            zed::GithubReleaseOptions {
                require_assets: true,
                pre_release: false,
            },
        )?;

        let (platform, architecture) = zed::current_platform();
        let target = release_target(platform, architecture).ok_or_else(|| {
            format!(
                "oxstyle does not publish a prebuilt binary for {platform:?} ({architecture:?}). \
                 Set `lsp.oxstyle.binary.path` or put `oxstyle` on your worktree PATH."
            )
        })?;
        let asset_name = target.asset_name();
        let asset = release
            .assets
            .iter()
            .find(|asset| asset.name == asset_name)
            .ok_or_else(|| {
                format!(
                    "oxstyle {} has no release asset named {asset_name}",
                    release.version
                )
            })?;

        let binary_path = target.binary_path(&release.version);
        if !fs::metadata(&binary_path).is_ok_and(|stat| stat.is_file()) {
            zed::set_language_server_installation_status(
                language_server_id,
                &zed::LanguageServerInstallationStatus::Downloading,
            );
            let directory = version_directory(&release.version);
            zed::download_file(
                &asset.download_url,
                &directory,
                zed::DownloadedFileType::GzipTar,
            )
            .map_err(|error| format!("failed to download oxstyle {}: {error}", release.version))?;
            zed::make_file_executable(&binary_path)?;
        }

        self.cached_binary_path = Some(binary_path.clone());
        Ok(binary_path)
    }
}

impl zed::Extension for OxstyleExtension {
    fn new() -> Self {
        Self {
            cached_binary_path: None,
        }
    }

    fn language_server_command(
        &mut self,
        language_server_id: &LanguageServerId,
        worktree: &zed::Worktree,
    ) -> Result<zed::Command> {
        let lsp_settings = LspSettings::for_worktree(language_server_id.as_ref(), worktree).ok();
        let binary_settings = lsp_settings.as_ref().and_then(|lsp| lsp.binary.as_ref());
        let arguments = binary_settings.and_then(|binary| binary.arguments.clone());
        let mut env: Vec<(String, String)> = binary_settings
            .and_then(|binary| binary.env.clone())
            .unwrap_or_default()
            .into_iter()
            .collect();
        env.sort_by(|left, right| left.0.cmp(&right.0));

        if let Some(path) = binary_settings
            .and_then(|binary| binary.path.clone())
            .filter(|path| !path.trim().is_empty())
        {
            return Ok(build_command(path, arguments, env));
        }

        if let Some(path) = worktree.which(EXECUTABLE_NAME) {
            return Ok(build_command(path, arguments, env));
        }

        let path = self.managed_binary_path(language_server_id)?;
        Ok(build_command(path, arguments, env))
    }

    fn language_server_initialization_options(
        &mut self,
        language_server_id: &LanguageServerId,
        worktree: &zed::Worktree,
    ) -> Result<Option<zed::serde_json::Value>> {
        Ok(
            LspSettings::for_worktree(language_server_id.as_ref(), worktree)
                .ok()
                .and_then(|settings| settings.initialization_options),
        )
    }

    fn language_server_workspace_configuration(
        &mut self,
        language_server_id: &LanguageServerId,
        worktree: &zed::Worktree,
    ) -> Result<Option<zed::serde_json::Value>> {
        Ok(
            LspSettings::for_worktree(language_server_id.as_ref(), worktree)
                .ok()
                .and_then(|settings| settings.settings),
        )
    }
}

zed::register_extension!(OxstyleExtension);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_targets_match_published_assets() {
        let cases = [
            (
                zed::Os::Mac,
                zed::Architecture::Aarch64,
                "oxstyle-aarch64-apple-darwin.tar.gz",
                "oxstyle-0.0.3/oxstyle",
            ),
            (
                zed::Os::Mac,
                zed::Architecture::X8664,
                "oxstyle-x86_64-apple-darwin.tar.gz",
                "oxstyle-0.0.3/oxstyle",
            ),
            (
                zed::Os::Linux,
                zed::Architecture::Aarch64,
                "oxstyle-aarch64-unknown-linux-musl.tar.gz",
                "oxstyle-0.0.3/oxstyle",
            ),
            (
                zed::Os::Linux,
                zed::Architecture::X8664,
                "oxstyle-x86_64-unknown-linux-musl.tar.gz",
                "oxstyle-0.0.3/oxstyle",
            ),
            (
                zed::Os::Windows,
                zed::Architecture::Aarch64,
                "oxstyle-aarch64-pc-windows-msvc.tar.gz",
                "oxstyle-0.0.3/oxstyle.exe",
            ),
            (
                zed::Os::Windows,
                zed::Architecture::X8664,
                "oxstyle-x86_64-pc-windows-msvc.tar.gz",
                "oxstyle-0.0.3/oxstyle.exe",
            ),
        ];

        for (platform, architecture, asset, binary) in cases {
            let target = release_target(platform, architecture).expect("supported target");
            assert_eq!(target.asset_name(), asset);
            assert_eq!(target.binary_path("v0.0.3"), binary);
        }
    }

    #[test]
    fn unsupported_architectures_have_no_release_target() {
        assert_eq!(release_target(zed::Os::Linux, zed::Architecture::X86), None);
    }

    #[test]
    fn version_directory_strips_a_leading_v() {
        assert_eq!(version_directory("v0.0.3"), "oxstyle-0.0.3");
        assert_eq!(version_directory("0.0.3"), "oxstyle-0.0.3");
    }

    #[test]
    fn default_command_uses_lsp_args() {
        let command = build_command("oxstyle".to_owned(), None, Vec::new());
        assert_eq!(command.command, "oxstyle");
        assert_eq!(command.args, vec!["--lsp".to_owned()]);
        assert!(command.env.is_empty());
    }

    #[test]
    fn custom_command_args_replace_the_default() {
        let command = build_command(
            "oxstyle".to_owned(),
            Some(vec!["--lsp".to_owned(), "--config".to_owned()]),
            vec![("OXSTYLE_LOG_LEVEL".to_owned(), "debug".to_owned())],
        );
        assert_eq!(
            command.args,
            vec!["--lsp".to_owned(), "--config".to_owned()]
        );
        assert_eq!(
            command.env,
            vec![("OXSTYLE_LOG_LEVEL".to_owned(), "debug".to_owned())]
        );
    }
}
