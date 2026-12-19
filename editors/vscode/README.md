# oxstyle for Visual Studio Code

CSS, SCSS, Sass, Less and Stylelint-compatible linting for VS Code, powered by the native
[oxstyle](https://github.com/outslept/oxstyle) language server.

## Features

- Inline diagnostics with rule codes and documentation links.
- Quick fixes for auto-fixable problems and generated `oxstyle-disable` / `oxstyle-enable`
  comments (`stylelint-disable` directives are also recognized).
- Fix all problems on save with `source.fixAll.oxstyle` in `editor.codeActionsOnSave`.
- Document formatting through the oxstyle formatter service.
- Completion snippets for `oxstyle-disable*` comments.
- Commands for linting the workspace, linting all files matching a glob, clearing diagnostics,
  restarting the server, showing the output channel and applying autofixes.
- Configuration discovery using `.oxstylerc*`, `oxstyle.config.*`, the `"oxstyle"` field in
  `package.json` and `.oxstyleignore`, with Stylelint-compatible names as fallback.

## Requirements

The extension needs an oxstyle language server. It resolves one in this order:

1. `oxstyle.serverPath` (an executable, or a JavaScript CLI module if you want to run a
   workspace-installed npm package).
2. A workspace-installed `oxstyle` npm package (`node_modules/oxstyle/src-js/cli.js`).
3. A platform binary bundled at `bin/<platform>-<arch>/oxstyle` (release packaging).
4. A checkout build at `target/release/oxstyle` or `target/debug/oxstyle` relative to the
   repository root (useful while developing the extension).
5. `oxstyle` on `PATH`.

When using the workspace npm package, `oxstyle.runtime` selects a custom Node.js binary and
`oxstyle.execArgv` passes extra Node.js arguments. The native binary does not need Node.js.

## Settings

Settings live under the `oxstyle.*` namespace. They are translated into the language server's
configuration request, so the same options are available as in the standalone CLI.
The most commonly used settings are:

| Setting | Default | Description |
| --- | --- | --- |
| `oxstyle.enable` | `true` | Enable or disable the extension. |
| `oxstyle.run` | `"onType"` | Lint on each change (`onType`) or only on save (`onSave`). |
| `oxstyle.validate` | `["css", "postcss"]` | Language identifiers to lint. Add `scss`, `less`, `sass`, etc. as needed. |
| `oxstyle.snippet` | `["css", "postcss"]` | Language identifiers that receive disable-comment completions. |
| `oxstyle.serverPath` | `""` | Path to an oxstyle executable or JavaScript CLI module. Supports `${workspaceFolder}`. |
| `oxstyle.runtime` | `null` | Node.js binary used only when launching the workspace npm package. |
| `oxstyle.execArgv` | `null` | Extra Node.js arguments used only when launching the workspace npm package. |
| `oxstyle.logLevel` | `"info"` | Log level for the extension and server. |
| `oxstyle.config` | `null` | Inline configuration object; when set, config-file lookup is skipped. |
| `oxstyle.configFile` | `""` | Explicit configuration file path. |
| `oxstyle.configBasedir` | `""` | Base directory for relative `extends` and `plugins` paths. |
| `oxstyle.customSyntax` | `""` | Built-in syntax name (`css`, `scss`, `sass`, `less`, and their aliases). |
| `oxstyle.ignorePath` | `""` | Path to an ignore file replacing `.oxstyleignore` discovery (`.stylelintignore` is used as fallback). |
| `oxstyle.ignoreDisables` | `false` | Ignore disable comments and report the problems they suppress. |
| `oxstyle.reportNeedlessDisables` | `false` | Report disable comments that suppress nothing. |
| `oxstyle.reportInvalidScopeDisables` | `false` | Report disable comments for rules not in the configuration. |
| `oxstyle.reportDescriptionlessDisables` | `false` | Report disable comments without a description. |
| `oxstyle.codeAction.disableRuleComment.location` | `"separateLine"` | Add disable comments on a separate line or the same line. |
| `oxstyle.rules.customizations` | `[]` | Override diagnostic severities by rule name or wildcard. |
| `oxstyle.lintFiles.glob` | `"**/*.css"` | Glob used by **Lint All Files** and **Lint Workspace Folder**. |

All extension settings use the `oxstyle.*` namespace. oxstyle reads `.oxstylerc*` or
`oxstyle.config.*` and the `"oxstyle"` field in `package.json`, falling back to Stylelint's
`.stylelintrc*`, `stylelint.config.*` and `"stylelint"` field so existing projects keep
working. Directive comments use `oxstyle-disable*`; existing `stylelint-disable*` comments
are recognized too.

For example, to lint SCSS as well:

```json
{
  "oxstyle.validate": ["css", "postcss", "scss"],
  "oxstyle.lintFiles.glob": "**/*.{css,scss}"
}
```

## Commands

- **oxstyle: Fix All Auto-fixable Problems** (`oxstyle.executeAutofix`)
- **oxstyle: Lint All Files** (`oxstyle.lintAllFiles`)
- **oxstyle: Lint Workspace Folder** (`oxstyle.lintWorkspaceFolder`)
- **oxstyle: Clear All Problems** (`oxstyle.clearAllProblems`)
- **oxstyle: Restart oxstyle Server** (`oxstyle.restart`)
- **oxstyle: Show Output Channel** (`oxstyle.showOutputChannel`)

## Auto-fix on save

```json
{
  "editor.codeActionsOnSave": {
    "source.fixAll.oxstyle": "explicit"
  }
}
```

Disable it for specific languages if needed:

```json
{
  "[html]": {
    "editor.codeActionsOnSave": {
      "source.fixAll.oxstyle": "never"
    }
  }
}
```

## Problem matchers

Tasks can turn oxstyle formatter output into the Problems panel using the contributed
`$oxstyle-compact` and `$oxstyle-unix` problem matchers.

## Development

```sh
cd editors/vscode
npm install --ignore-scripts --no-audit --no-fund
npm run typecheck
npm test
npm run build
```

For local manual testing, build the Rust server and stage it into the extension, then open this
directory in VS Code and press `F5`:

```sh
cargo build --release --bin oxstyle
cd editors/vscode
npm run stage-server
```

You can also point `oxstyle.serverPath` at `target/debug/oxstyle` (or `oxstyle.exe` on Windows)
without staging.

To package a platform-specific VSIX after building and staging the matching server binary:

```sh
node scripts/stage-server.ts --from /path/to/oxstyle --platform linux --arch x64
npm exec -- vsce package --no-dependencies --target linux-x64 \
  --out dist-vsix/oxstyle-vscode-0.0.3-linux-x64.vsix
```

Supported VS Code targets are `linux-x64`, `linux-arm64`, `alpine-x64`, `alpine-arm64`,
`darwin-x64`, `darwin-arm64`, `win32-x64` and `win32-arm64`. The release pipeline packages
these targets and publishes them to the VS Code Marketplace and Open VSX through
`.github/workflows/publish-vscode.yml`.

The extension currently uses the same native language server as `oxstyle --lsp`. JavaScript or
TypeScript configuration files, JavaScript plugins and custom syntax modules are part of the
oxstyle roadmap; the native server reads JSON/YAML configuration files and built-in syntaxes.

## License

MIT
