# oxstyle - oxidized stylelint

oxstyle is a CSS, SCSS, Sass and Less linter written in Rust and a drop-in replacement for
Stylelint. 

The built-in rule set contains 234 rules: 153 standard Stylelint rules, 4 rules from
`stylelint-order`, 71 from `stylelint-scss` and 6 from `stylelint-less`.

## Install

Install the npm package, which provides the `oxstyle` binary and Node API:

```sh
npm install --save-dev oxstyle
```

From a checkout, install the standalone CLI:

```sh
cargo install --path crates/oxstyle_cli --bin oxstyle
```

## Documentation

- [Quick start](#quick-start) walks through linting and fixing one stylesheet.
- [Command line reference](#command-line-reference), [Configuration reference](#configuration-reference)
  and [Files and ignores](#files-and-ignores) cover flags, config keys and syntax handling.
- [Editor integration](#editor-integration) covers usage outside the CLI.
- [Conformance](#conformance) explains how compatibility is measured. Development setup and
  contribution workflow live in [CONTRIBUTING.md](CONTRIBUTING.md).

## Quick start

This walkthrough takes one stylesheet from a lint error to a fixed file.

1. Install the package and create `.oxstylerc.json` in your project:

   ```sh
   npm install --save-dev oxstyle
   ```

   ```json
   {
     "rules": {
       "color-hex-length": "short"
     }
   }
   ```

2. Create `styles.css` with a long hex colour:

   ```css
   a { color: #ffffff; }
   ```

3. Run `npx oxstyle styles.css`. oxstyle reports `Expected "#ffffff" to be "#fff"
   (color-hex-length)` on stderr and exits with code 2.

4. Run `npx oxstyle styles.css --fix`. The file becomes `a { color: #fff; }`, and the next run
   exits with code 0.

The report goes to stderr. With `--stdin --fix`, stdout carries only the fixed stylesheet, so
redirecting stdout does not mix in the report.

## Command line reference

`oxstyle [OPTIONS] [PATH_OR_GLOB]...`

Paths can be files, directories or quoted globs; prefix a glob with `!` to exclude it. With no
paths and no piped input, oxstyle prints help and exits 0.

| Option | Meaning |
| --- | --- |
| `-c, --config <PATH>` | Use this config file instead of config discovery |
| `--config-basedir <DIR>` | Base directory for relative paths in the config |
| `--fix[=strict\|lax]` | Apply fixes in place, or write fixed stdin to stdout; defaults to `strict` |
| `--compute-edit-info` | Attach edit info to warnings in JSON output (ignored with `--fix`) |
| `-f, --formatter <NAME>` | Report format: `compact`, `json`, `string`, `tap`, `unix` or `verbose` |
| `--color`, `--no-color` | Force or disable colored output |
| `-q, --quiet` | Report only problems with `error` severity |
| `--validate`, `--no-validate` | Fail or continue on config validation errors |
| `--custom-syntax <NAME>` | Parse every file as a built-in syntax (`css`, `scss`, `sass`/`sugarss`, `less` and their `postcss-*` aliases) |
| `--stdin`, `--stdin-filename <PATH>` | Read from stdin; the virtual filename selects syntax and config lookup |
| `--allow-empty-input` | Succeed when no files matched |
| `--cache`, `--no-cache`, `--cache-location <PATH>`, `--cache-strategy <STRATEGY>` | Use or remove the lint cache; strategy is `metadata` or `content` |
| `--print-config` | Print the effective config for one non-glob file path |
| `-i, --ignore-path <PATH>`, `--ignore-pattern <GLOB>`, `--disable-default-ignores` | Ignore file, extra patterns and automatic `node_modules` skipping |
| `--max-warnings <N>` | Exit with code 2 when the warning count exceeds `N` |
| `--ignore-disables` and `--report-needless-disables`, `--report-invalid-scope-disables`, `--report-descriptionless-disables`, `--report-unscoped-disables` | Ignore disable comments or report suspicious ones |
| `-o, --output-file <PATH>` | Also write the uncolored report to a file |
| `--lsp` | Start the oxstyle language server over stdio |

Exit codes are 0 for success, 1 for a runtime failure, 2 for lint problems or an exceeded
`--max-warnings` limit, 64 for invalid command-line usage and 78 for a configuration error.

## Configuration reference

Config discovery walks up from each linted file and checks `package.json` (the `oxstyle`
field, falling back to `stylelint`), `.oxstylerc`, `.oxstylerc.json`, `.oxstylerc.yaml`,
`.oxstylerc.yml`, the same names under `.config/`, and `oxstyle.config.*`, followed by the
Stylelint-compatible `.stylelintrc*`, `.config/stylelintrc*` and `stylelint.config.*` names.
`--config` selects a file explicitly. JSON files use JSON; `.yaml`, `.yml` and extensionless
`.oxstylerc`/`.stylelintrc` files use YAML, which also accepts JSON. JavaScript and TypeScript
config files and `extends` targets exit 78 with an error instead of silently falling through
to a parent config.

Rules, `extends`, `overrides`, `ignoreFiles`, `defaultSeverity`, `languageOptions`,
`referenceFiles`, `$import`, `$schema`, `plugins` and Stylelint's linter options use Stylelint's
shapes. Unknown keys are errors. `plugins` accepts the built-in `stylelint-order`,
`stylelint-scss` and `stylelint-less` names; other entries warn and are ignored.

`extends` accepts the built-in `stylelint-config-recommended`, `stylelint-config-standard` and
SCSS/Less presets, relative JSON/YAML files, JSON/YAML packages installed under `node_modules`,
inline objects and arrays. `$import` loads additional JSON/YAML configs with deep object merge
and array concatenation; cycles are errors.

The npm package ships `configuration_schema.json` for editor completion and validation:

```json
{
  "$schema": "./node_modules/oxstyle/configuration_schema.json",
  "extends": ["stylelint-config-standard"],
  "rules": { "color-hex-length": "short" }
}
```

Disable comments support `oxstyle-disable`, `oxstyle-enable`, `oxstyle-disable-line` and
`oxstyle-disable-next-line`. Stylelint's `stylelint-disable`, `stylelint-enable`,
`stylelint-disable-line` and `stylelint-disable-next-line` spellings are accepted for
compatibility, including rule lists, `--` descriptions and the `report*Disables` options.
`// oxstyle-disable` and `// stylelint-disable` work in SCSS and Less.

### Files and ignores

The stylesheet extensions are `.css`, `.pcss`, `.postcss`, `.scss`, `.sass`, `.sss`,
`.sugarss` and `.less`. `<style>` blocks in `.vue`, `.svelte`, `.astro`, `.html`, `.htm` and
`.xhtml` files are extracted and positions map back to the file. Directory walks skip
`node_modules` (override with `--disable-default-ignores`) and `.git`; `.oxstyleignore` is
read from the working directory (falling back to `.stylelintignore`), `--ignore-path` replaces
it, `--ignore-pattern` adds patterns, `ignoreFiles` applies per config directory and `!glob`
excludes matches on the command line.
Nothing matched exits 1 unless `--allow-empty-input` is set.

## Editor integration

### Visual Studio Code

The extension in [`editors/vscode`](editors/vscode/README.md) turns oxstyle into a native
VS Code linter: diagnostics, quick fixes, disable-comment actions, fix-all on save,
formatting, disable-comment completions, workspace lint commands and problem matchers.
Settings and commands use the `oxstyle.*` namespace. See the
[extension README](editors/vscode/README.md) for installation, settings and development
instructions.

### Zed

The extension in [`editors/zed`](editors/zed/README.md) provides oxstyle linting for Zed:
diagnostics, quick fixes, disable-comment actions, fix-all code actions, formatting and
disable-comment completions. The language server settings live under `lsp.oxstyle`. It uses an
explicit `lsp.oxstyle.binary.path`, `oxstyle` on the worktree `PATH`, or downloads the matching
oxstyle release binary from GitHub. See the [extension README](editors/zed/README.md) for
installation, settings and development instructions.

### Neovim

The plugin in [`editors/nvim`](editors/nvim/README.md) configures Neovim's built-in LSP client
for oxstyle: diagnostics, quick fixes, disable-comment actions, formatting, completion snippets
and the `:OxstyleFixAll`, `:OxstyleRestart`, `:OxstyleLintWorkspace` and
`:OxstyleClearProblems` commands. Add the directory to `runtimepath` and call
`require('oxstyle').setup()`; server settings are passed through `setup({ settings = ... })`.
Release archives are attached to GitHub releases as `oxstyle-nvim-v<version>.tar.gz`. See the
[plugin README](editors/nvim/README.md) for installation, settings and development instructions.

### Other editors

Start the language server over stdio:

```sh
oxstyle --lsp
```

The server implements the Stylelint language-server protocol surface and publishes
diagnostics, quick fixes, disable-comment completions and fix-all code actions. It handles
workspace configuration and file-watch events and accepts commands for applying autofixes,
opening rule documentation, linting workspace files and clearing problems.

## Conformance

`tasks/conformance` runs test suites from pinned checkouts of Stylelint, `stylelint-order`,
`stylelint-scss` and `stylelint-less`. Each upstream repository is cloned shallowly into
git-ignored `tasks/conformance/repos/`, and its rule tests are extracted at runtime with Node;
no `npm install` or fixture corpus is needed. Snapshots live in
`tasks/conformance/snapshots/`.

The current extraction covers 233 rule test files and extracts 12,253 cases. Of those, 12,084
evaluated cases pass in strict mode with 0 panics; 150 need syntaxes outside the built-in set
and 19 are skipped upstream. Formatter output is checked separately against the pinned
Stylelint checkout by `tasks/conformance/scripts/formatters.mjs`.

```sh
just conformance                               # run all suites and refresh snapshots
just conformance-check                         # verify snapshots and fail on any panic
just conformance -- --suite stylelint-scss     # run one upstream suite (repeatable)
just conformance -- --clone                    # clone or update pinned repositories only
just conformance -- --clean                    # remove cloned repositories
```

## License

MIT.
