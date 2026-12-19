# oxstyle for Zed

CSS, SCSS, Sass and Less linting for [Zed](https://zed.dev), powered by the native
[oxstyle](https://github.com/outslept/oxstyle) language server.

## Features

- Inline diagnostics with rule codes and documentation links.
- Quick fixes for auto-fixable problems and generated `oxstyle-disable` / `oxstyle-enable`
  comments (`stylelint-disable` directives are also recognized).
- Fix all problems on save with the `source.fixAll.oxstyle` code action.
- Document formatting through the oxstyle formatter service.
- Completion snippets for `oxstyle-disable*` comments.
- Configuration discovery using `.oxstylerc*`, `oxstyle.config.*`, the `"oxstyle"` field in
  `package.json` and `.oxstyleignore`, with Stylelint-compatible names as fallback.

## Installation

Install the extension from Zed's extension marketplace, or install it locally as a dev extension
from `editors/zed`.

## Language server

The extension resolves the oxstyle language server in this order:

1. The explicit `lsp.oxstyle.binary.path` setting.
2. An `oxstyle` binary found on the worktree `PATH` (including a workspace-installed npm
   package's bin directory when present on `PATH`).
3. The latest oxstyle release binary downloaded from GitHub for the current platform.

The managed download uses the release archives published at
[`outslept/oxstyle` releases](https://github.com/outslept/oxstyle/releases). Prebuilt binaries are
available for macOS, Linux and Windows on x86_64 and aarch64.

Local binaries communicate with Zed over stdio using `--lsp`. You can pass custom arguments or
environment variables with `binary.arguments` and `binary.env`:

```json
{
  "lsp": {
    "oxstyle": {
      "binary": {
        "path": "/absolute/path/to/oxstyle",
        "arguments": ["--lsp"],
        "env": {
          "OXSTYLE_LOG_LEVEL": "debug"
        }
      }
    }
  }
}
```

## Configuration

Settings under `lsp.oxstyle.settings` use the same fields as the oxstyle language server. The
default `validate` list enables `css` and `postcss`; add `scss`, `less`, or `sass` to lint those
languages too:

```json
{
  "lsp": {
    "oxstyle": {
      "settings": {
        "validate": ["css", "postcss", "scss", "less", "sass"],
        "config": null,
        "configFile": "",
        "configBasedir": "",
        "customSyntax": "",
        "ignorePath": "",
        "ignoreDisables": false,
        "reportNeedlessDisables": false,
        "reportInvalidScopeDisables": false,
        "reportDescriptionlessDisables": false,
        "snippet": ["css", "postcss"],
        "codeAction": {
          "disableRuleComment": {
            "location": "separateLine"
          }
        },
        "rules": {
          "customizations": []
        }
      }
    }
  }
}
```

Configuration files use oxstyle's `.oxstylerc*` / `oxstyle.config.*` names, the `"oxstyle"`
field in `package.json`, and `.oxstyleignore`, falling back to `.stylelintrc*`,
`stylelint.config.*`, the `"stylelint"` field and `.stylelintignore` for existing projects.
Disable comments use `oxstyle-disable*`; existing `stylelint-disable*` comments are recognized
too.

### Linting SCSS, Less and Sass

Add the language identifiers to `validate` and the extension's language server to the language
settings in Zed:

```json
{
  "lsp": {
    "oxstyle": {
      "settings": {
        "validate": ["css", "postcss", "scss", "less", "sass"]
      }
    }
  },
  "languages": {
    "SCSS": {
      "language_servers": ["oxstyle", "..."]
    },
    "LESS": {
      "language_servers": ["oxstyle", "..."]
    },
    "Sass": {
      "language_servers": ["oxstyle", "..."]
    }
  }
}
```

### Fix on save

Enable the oxstyle fix-all code action in your language formatter chain:

```json
{
  "languages": {
    "CSS": {
      "formatter": [
        { "code_action": "source.fixAll.oxstyle" }
      ]
    }
  }
}
```

## Publishing

The extension is published under the ID `oxstyle-lsp` (language-server extensions use an `-lsp`
suffix in the Zed registry). This directory is the extension root inside the oxstyle repository,
so the `zed-industries/extensions` entry points at the repository submodule with
`path = "editors/zed"`. The extension code is MIT-licensed; see [`LICENSE`](LICENSE). The
version and `CHANGELOG.md` are generated from `napi/CHANGELOG.md` by the release version script;
do not update them manually.

## Development

Build and test the extension:

```sh
cd editors/zed
cargo test --locked
cargo clippy --locked --target wasm32-wasip2 -- -D warnings
cargo build --locked --release --target wasm32-wasip2
```

The Wasm artifact is written to `target/wasm32-wasip2/release/oxstyle_zed.wasm`. To test in Zed,
open the extensions page, choose **Install Dev Extension**, and select `editors/zed`.
