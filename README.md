> [!WARNING]
> oxstyle is a work in progress.

# oxstyle

oxstyle is a CSS, SCSS, Sass and Less linter written in Rust. The name is short for
"oxidized stylelint". It follows the rule names, configuration model and reporting
conventions of Stylelint 18.2.0, using `oxc_css_parser` for parsing. It is a separate
implementation and does not run JavaScript.

The built-in rule set contains 234 rules: 153 standard Stylelint rules, 4 rules from
`stylelint-order`, 71 from `stylelint-scss` and 6 from `stylelint-less`. The same
engine runs as a standalone binary and as a Node-API addon.

Because there is no JavaScript runtime, configurations and extensions that need one
are outside its scope. The supported surface and known differences from Stylelint are
described below.

## Rules and presets

| Namespace | Rules | Upstream |
| --- | --- | --- |
| (none) | 153 | Stylelint 18.2.0 |
| `order/` | 4 | `stylelint-order` 9.0.0 |
| `scss/` | 71 | `stylelint-scss` 7.5.0 |
| `less/` | 6 | `stylelint-less` 5.0.0 |

The built-in presets are `recommended` (47 rules) and `standard` (adds 39 rules to
`recommended`). The SCSS and Less presets are available under their shareable config
names:

- `stylelint-config-recommended-scss`
- `stylelint-config-standard-scss`
- `stylelint-config-recommended-less`
- `stylelint-config-standard-less`

`extends` accepts these names, plus `oxstyle:recommended`, `stylelint:recommended`,
`stylelint-config-recommended`, `oxstyle:standard`, `stylelint:standard` and
`stylelint-config-standard`. It also accepts relative JSON/YAML files, JSON/YAML
packages installed under `node_modules` (resolved from the config directory and then
the working directory), inline config objects and arrays of those. A missing target is
a configuration error with Stylelint's message. JavaScript/TypeScript targets are D1.

Autofix is available for rules that are fixable upstream, through `oxstyle --fix` or
the Node `fix` option.

## Install

```sh
npm install --save-dev oxstyle    # provides the `oxstyle` binary and Node API
```

```sh
cargo install --path crates/oxstyle_cli --bin oxstyle
```

Release builds are published for Linux (x64 and arm64), macOS (x64 and arm64) and
Windows (x64). The Node addon requires Node 22.14 or newer.

## Quick start

Create a config next to your stylesheets:

```json
{
  "extends": "stylelint-config-standard",
  "rules": {
    "color-hex-length": "short"
  }
}
```

Run oxstyle and optionally apply safe fixes:

```sh
npx oxstyle "src/**/*.css"
npx oxstyle "src/**/*.css" --fix
```

The report is written to stderr. In `--stdin --fix` mode, stdout carries only the fixed
stylesheet, so redirecting stdout does not capture the report.

## Command line

| Flag | Meaning |
| --- | --- |
| `PATH_OR_GLOB...` | Files, directories, or quoted globs; prefix a glob with `!` to exclude it |
| `-c, --config <PATH>` | Config file to use instead of discovery |
| `--config-basedir <DIR>` | Base directory for relative paths in the config |
| `--fix[=strict\|lax]` | Apply fixes in place, or write fixed stdin to stdout; defaults to `strict` |
| `--compute-edit-info` | Attach edit info to warnings in JSON output (ignored with `--fix`) |
| `-f, --formatter <NAME>` | Report format: `compact`, `json`, `string`, `tap`, `unix` or `verbose` |
| `--color`, `--no-color` | Force or disable colored output |
| `-q, --quiet` | Only report problems with `error` severity |
| `--validate`, `--no-validate` | Fail or continue on config validation errors |
| `--custom-syntax <NAME>` | Parse every file as a built-in syntax (`css`, `scss`, `sass`/`sugarss`, `less` and their `postcss-*` aliases) |
| `--stdin`, `--stdin-filename <PATH>` | Read from stdin; the virtual filename sets syntax and config lookup |
| `--allow-empty-input` | Succeed when no files matched |
| `--cache`, `--no-cache` | Use or remove the lint cache |
| `--cache-location <PATH>`, `--cache-strategy <STRATEGY>` | Cache file or directory, and `metadata` or `content` strategy |
| `--print-config` | Print the effective config for one non-glob file path |
| `-i, --ignore-path <PATH>` | Read ignore patterns from this file instead of `.stylelintignore` |
| `--ignore-pattern <GLOB>` | Extra Git-ignore pattern, repeatable |
| `--disable-default-ignores` | Stop skipping `node_modules` automatically |
| `--max-warnings <N>` | Exit with code 2 when the warning count exceeds `N` |
| `--ignore-disables` | Ignore `stylelint-disable` comments |
| `--report-needless-disables`, `--report-invalid-scope-disables`, `--report-descriptionless-disables`, `--report-unscoped-disables` | Report suspicious disable comments |
| `-o, --output-file <PATH>` | Also write the uncolored report to a file |
| `--lsp` | Start the Stylelint-compatible language server over stdio |
| `-v, --version` | Print the version |

With no paths and no piped input, oxstyle prints help and exits 0.

## Editor integration

Start the Stylelint-compatible language server over stdio with:

```sh
oxstyle --lsp
```

The server follows the `@stylelint/language-server` protocol surface, so existing editor
settings under `stylelint.*` apply (`config`, `configFile`, `configBasedir`, `customSyntax`,
`ignorePath`, `run`, `validate`, `snippet`, `rules.customizations`, `lintFiles.glob` and
`codeAction.disableRuleComment.location`). It publishes diagnostics, offers quick fixes,
disable-comment completions, fix-all code actions, the `stylelint.applyAutoFix`,
`stylelint.openRuleDoc`, `stylelint.lintFiles` and `stylelint.clearAllProblems` commands, and
maps `workspace/configuration` and file-watch events.

### Exit codes

| Code | Meaning |
| --- | --- |
| `0` | No problems, or `--help` / `--version` |
| `1` | Runtime failure: unreadable file, failed write, `--stdin` without a pipe, no files matched |
| `2` | At least one warning has `error` severity, or `--max-warnings` was exceeded |
| `64` | Invalid command line: bad arguments, invalid glob, unsupported custom syntax name |
| `78` | Configuration problem: unreadable file, invalid JSON/YAML, validation error, bad ignore pattern |

Stylelint uses 1 and 2 for the same situations and has no 64 or 78. Wrappers that only
check zero versus non-zero see the same result; wrappers that branch on the exact code
may see a config error as 78 instead of 2.

## Configuration

Discovery walks up from each linted file and checks `package.json` (the `stylelint`
property), then `.stylelintrc`, `.stylelintrc.json`, `.stylelintrc.yaml`,
`.stylelintrc.yml`, `.stylelintrc.js`, `.stylelintrc.ts`, `.stylelintrc.cjs`,
`.stylelintrc.mjs`, the same names under `.config/stylelintrc*`, and
`stylelint.config.js`, `stylelint.config.ts`, `stylelint.config.cjs`,
`stylelint.config.mjs`. After reaching the home directory it also checks the per-user
config directory.

`.json` files are read as JSON. `.yaml`, `.yml` and extensionless files such as
`.stylelintrc` are read as YAML, which also accepts JSON syntax. JavaScript and
TypeScript config files (including `extends` targets in those formats) are rejected with
`Unsupported config format in ...: use JSON or YAML` and exit 78, so they do not
silently fall through to a parent config.

`$import` in a config accepts a path or a list of paths relative to the containing
file. Imports are resolved recursively. Objects merge deeply and arrays concatenate,
with the containing file applied last. Self-imports and cycles are errors.

### Supported keys

| Key | Behaviour |
| --- | --- |
| `$import` | Read first: a path or list of paths to JSON/YAML configs, merged deeply with arrays concatenated and the containing file applied last |
| `$schema` | Accepted silently; point it at `node_modules/oxstyle/configuration_schema.json` for JSON editor completion and validation |
| `rules` | Read; `null` disables a rule, an array gives primary and secondary options, a string sets severity |
| `extends` | Read; preset names, relative JSON/YAML files, JSON/YAML packages, inline objects or arrays; resolved recursively with later entries taking precedence over earlier ones, and the config's own fields over all of them |
| `defaultSeverity` | Read |
| `ignoreFiles` | Read; becomes a Git-ignore style matcher rooted at the config directory |
| `overrides` | Read; `files` globs match the linted path, and rules, reference files, lint options and `extends` merge on top with Stylelint's priority (own rules beat extended configs); `languageOptions` replaces the base entry (D7) |
| `languageOptions` | Read; custom syntax definitions and directionality |
| `referenceFiles` | Read and resolved, for future rule use; rules do not consume it yet |
| `plugins` | The built-in names `stylelint-order`, `stylelint-scss` and `stylelint-less` are accepted silently; other entries produce a warning and are ignored |
| `formatter`, `maxWarnings`, `allowEmptyInput`, `cache`, `fix`, `quiet`, `validate`, `ignoreDisables`, `computeEditInfo`, `configurationComment`, `reportNeedlessDisables`, `reportInvalidScopeDisables`, `reportDescriptionlessDisables`, `reportUnscopedDisables` | Read as linter options |
| `cacheLocation`, `cacheStrategy`, `color`, `quietDeprecationWarnings` | Accepted silently; they have no effect inside a config file |
| `processors`, `customSyntax`, `pluginFunctions`, `ignorePath`, `disableDefaultIgnores`, `globbyOptions`, `codeFilename`, `configBasedir` | Produce a warning and are ignored in a config file |

Unknown keys are errors. `plugins` accepts the built-in plugin names without adding
new rules dynamically because those rule sets are already compiled into the binary.

The npm package ships `configuration_schema.json`, generated from the same declarations
and rule documentation as the TypeScript types. Add
`"$schema": "./node_modules/oxstyle/configuration_schema.json"` to a JSON config for
completion and validation in editors.

Example:

```json
{
  "extends": ["stylelint-config-standard"],
  "defaultSeverity": "warning",
  "rules": {
    "block-no-empty": true,
    "color-hex-length": "short",
    "declaration-block-no-duplicate-properties": [
      true,
      { "ignore": ["consecutive-duplicates"] }
    ]
  },
  "ignoreFiles": ["**/*.min.css"],
  "overrides": [
    {
      "files": ["**/*.scss"],
      "rules": { "at-rule-no-unknown": null }
    }
  ]
}
```

## Files and ignore rules

| Item | Behaviour |
| --- | --- |
| Stylesheet extensions | `.css`, `.pcss`, `.postcss` (CSS); `.scss` (SCSS); `.sass`, `.sss`, `.sugarss` (Sass); `.less` (Less) |
| Embedded styles | `.vue`, `.svelte`, `.astro`, `.html`, `.htm`, `.xhtml` style blocks are extracted and linted, with positions mapped back to the file |
| Directory walks | Filtered by the extensions above |
| Explicit paths and glob matches | Taken as written |
| `node_modules` | Skipped by default; `--disable-default-ignores` turns this off |
| `.git` | Always skipped by directory walks |
| Hidden files and directories | Walked; they are not excluded automatically |
| `.gitignore` | Not read |
| `.stylelintignore` | Read from the working directory when `--ignore-path` is absent |
| `--ignore-path`, `--ignore-pattern` | Replace and extend the ignore file; Git-ignore syntax |
| `ignoreFiles` from config | Applied per config directory |
| `!glob` on the command line | Treated as an exclude |
| Nothing matched | Exit 1 unless `--allow-empty-input` |

## Output and fixing

| Surface | Behaviour |
| --- | --- |
| Report stream | stderr, always |
| stdout | The fixed source only for `--stdin --fix`; `--print-config` prints JSON here |
| `--output-file` | Writes the same uncolored report to a file as well |
| `--formatter` | `compact`, `json`, `string` (CLI default), `tap`, `unix`, `verbose`; the Node API defaults to `json` |
| Warning order | Sorted by position for CLI output |
| Fix passes | Up to 10, stopping when the source stops changing |
| Overlapping edits | An edit that starts before the previous edit ended is dropped |
| Fix mode | `strict` is default. `lax` can fix files with recoverable parser errors; files with a fatal parser error are left untouched in both modes (see D4) |

## Disable comments

`stylelint-disable`, `stylelint-enable`, `stylelint-disable-line` and
`stylelint-disable-next-line` are supported, including rule lists, `--` descriptions,
`configurationComment` and the four `report*Disables` options. `// stylelint-disable`
works in SCSS and Less. A same-line `disable` and `enable` pair does not cancel the
rule, and repeated or unmatched disable sequences are ignored silently rather than
reported; these two details differ from Stylelint.

Mind that a fatal syntax error falls back to an empty tree, so disable comments do not
apply in that file (see D10).

## JavaScript API

```js
const oxstyle = require('oxstyle')

const result = await oxstyle.lint({
  code: 'a { color: #FFFFFF; }',
  codeFilename: 'a.css',
  config: { rules: { 'color-hex-length': 'short' } },
  fix: true,
  formatter: 'string',
})

console.log(result.code) // 'a { color: #fff; }'
console.log(result.results[0].warnings)
```

`lint(options)` returns a promise resolving to a result with `cwd`, `results`,
`errored`, `report`, optional `code` after fixing, `maxWarningsExceeded` and
`ruleMetadata`. Each entry in `results` has `source`, `warnings`, `parseErrors`,
`deprecations`, `invalidOptionWarnings`, `errored` and optional `ignored` or
`autofixed`.

Input is supplied with either `code` (with optional `codeFilename`) or `files`. An
inline `config` applies to every input. Without it, oxstyle loads `configFile` or
discovers a config from `cwd`, and errors if none exists. The main options follow
Stylelint: `fix` (`boolean`, `'strict'` or `'lax'`), `customSyntax` (a built-in syntax
name), `formatter` (a built-in name or a function or promise of one), `cwd`,
`configBasedir`, `ignorePath`, `ignorePattern`, `disableDefaultIgnores`, the cache
options, disable-report options and the lint flags. The package also exports
`resolveConfig(filePath, options)`, `formatters`, and `version`.

The package ships complete TypeScript declarations with JSDoc for every option and
result field. `StylelintConfig` describes the configuration object, `LinterOptions`
and `ResolveConfigOptions` describe the API inputs, and `Rules` lists every built-in
standard, `stylelint-scss`, `stylelint-less` and `stylelint-order` rule with its
summary and typed primary and secondary options for standard rules:

```ts
import { lint, type StylelintConfig } from 'oxstyle'

const config: StylelintConfig = {
  extends: ['stylelint-config-standard'],
  rules: {
    'color-hex-length': ['short', { severity: 'warning' }],
  },
}

const result = await lint({ code: 'a { color: #FFFFFF; }', config, fix: true })
```

See [`napi/README.md`](napi/README.md) for the package overview and API examples.

## Syntaxes

| Extension | Syntax |
| --- | --- |
| `.css`, `.pcss`, `.postcss` | CSS |
| `.scss` | SCSS |
| `.sass`, `.sss`, `.sugarss` | Sass (indented) |
| `.less` | Less |
| `.vue`, `.svelte`, `.astro`, `.html`, `.htm`, `.xhtml` | CSS/SCSS/Sass/Less style blocks inside the markup |

The syntax comes from the file extension, `--stdin-filename`, or `--custom-syntax` /
the Node `customSyntax` option.

## Conformance

`tasks/conformance` runs test suites from Stylelint, `stylelint-order`,
`stylelint-scss` and `stylelint-less` against oxstyle. Each upstream repository is
pinned by URL and commit SHA, cloned shallowly into git-ignored
`tasks/conformance/repos/`, and its JavaScript rule tests are extracted at runtime
(requires Node; no `npm install` or committed fixture corpus). Snapshots live in
`tasks/conformance/snapshots/`. The current run covers 233 rule test files and
12,253 extracted cases:

| Metric | Result |
| --- | --- |
| Strictly passing cases | 11,656 / 12,098 (96.35%) |
| Lenient pass rate (parse-error cases counted as passing) | 11,694 / 12,098 (96.66%) |
| Rule files at 100% strict | 152 / 233 (65.24%) |
| Panics | 0 |
| CSS | 8,554 / 8,857 (96.58%) |
| SCSS | 2,804 / 2,940 (95.37%) |
| Sass | 4 / 4 (100%) |
| Less | 294 / 297 (98.99%) |

Failures are mostly parser acceptance differences and the known gaps listed below.
The snapshot also tracks skipped syntax cases, per-rule counts and every failure
record. Formatter output is pinned separately in
`tasks/conformance/snapshots/formatters.snap`, recorded from the pinned Stylelint
checkout by `tasks/conformance/scripts/formatters.mjs`.

```sh
just conformance                               # run all suites and refresh snapshots
just conformance-check                         # verify snapshots match disk and no panic occurred
just conformance -- --suite stylelint-scss     # run one upstream suite (repeatable)
just conformance -- --clone                    # clone/update pinned repositories only
just conformance -- --clean                    # remove cloned repositories
```

## Known differences from Stylelint

These are the current user-visible differences from Stylelint 18.2.0. Some come from
not embedding a JavaScript runtime or not porting `css-tree`; others are implementation
gaps. They are pinned by tests with names ending in
`..._differs_from_stylelint_...`.

| Id | Difference |
| --- | --- |
| D1 | `.stylelintrc*`, `stylelint.config.*` and `extends` targets in JS/TS are not executed; the error asks for JSON or YAML. JSON, YAML (`.stylelintrc`, `.yaml`, `.yml`), relative and `node_modules` JSON/YAML `extends`, inline `extends` objects and `package.json` `$import` configs are read. |
| D2 | JS plugins, `customSyntax` paths/modules, `processors`, JS `formatter` modules and JS plugin-authoring exports (`rules`, `createPlugin`, `utils`, `reference`) are unsupported. The built-in `stylelint-order`, `stylelint-scss` and `stylelint-less` plugin names (and path/index forms) are accepted in `plugins`; other plugin entries warn and are ignored. Built-in formatter/syntax names and formatter functions passed to the Node wrapper work. Stylelint-only config keys that are not implemented produce a warning. |
| D4 | `--fix=lax` cannot repair files with fatal syntax errors because there is no `postcss-safe-parser` fallback. |
| D5 | Less mixin calls with trailing selector parts, interpolated property names, Less maps, Sass nested-property parents and bare `@content` are treated as standard syntax, while Stylelint treats them as non-standard (verify). |
| D6 | Raw scanners never treat `//` after `:` or `(` as a line comment, so constructs like `url(//host)` and `a://b` are safe, but SCSS `$m: (// note` reads the comment as value text. |
| D7 | `overrides[].languageOptions` replaces the base entry instead of merging with it (verify). |
| D8 | Only the single-string `message` secondary option is applied; keyed message objects are not. |
| D9 | An invalid regex in options falls back to an exact string match instead of failing the configuration. |
| D10 | After a fatal syntax error the parser retries, and if that fails the rules still run over an empty tree and the raw text, so text-scanning rules can report next to `CssSyntaxError` and disable comments do not apply in that file. For inputs PostCSS accepts but the parser rejects, `--fix` leaves the file untouched even when Stylelint would fix it. |
| D11 | In `*-pattern` primary options a string such as `"/re/"` is read as a regex literal. Stylelint constructs `new RegExp(string)`, which would match the slashes literally; JSON cannot carry `RegExp` objects. |
| D12 | `custom-media-pattern` skips an at-rule whose params do not match `/^--(\S+)\b/`; Stylelint throws an error instead. |
| D13 | `at-rule-prelude-no-invalid` checks preludes against a hand-written subset of the `css-tree` grammars. Other at-rules are accepted without grammar checks. |
| D14 | Keys of `languageOptions.syntax` (`atRules`, `cssWideKeywords`, `properties`, `units`) are lower-cased on load; Stylelint does not normalise them (verify). |
| D16 | A prelude with an empty `:is()`, `:matches()` or `:-webkit-any()` argument is not parsed as selectors when another `:` follows, so selector rules do not see it: `:is(), :matches() {}` and `a:matches() {}` produce no warnings, and `.Foo` in `a:is(), .Foo {}` is not checked. Without a following `:` (`:-webkit-any() {}`) the file gets a `CssSyntaxError` (see D10). |
| D17 | A rule value with no primary option (`[]`) or a secondary option that is not an object (`[x, 5]`) is a configuration error. Stylelint runs the rule and reports an invalid option on each file. |
| D18 | `severity`, `message`, `url`, `reportDisables` and `disableFix` are type-checked when the config loads, and a bad value is a configuration error. Stylelint does not check these keys there, so it handles the same values differently (verify the output for `severity: "fatal"`). |
| D21 | An unknown `--formatter` prints only the message `You must use a valid formatter option: "compact", "json", "string", "tap", "unix", "verbose" or a function` and exits with 1. Stylelint prints the whole Node stack trace and exits with 1. |
| D22 | `scss/declaration-property-value-no-unknown` and `less/declaration-property-value-no-unknown` delegate to the standard rule's property grammar instead of porting `css-tree` and `@csstools/css-calc`. `calc()` math operand types and unsupported CSS value grammars are not reported. |

## Development

```sh
just check          # formatting, clippy, tests, conformance check, dependency and spelling checks
just build          # release binary
just conformance    # run the conformance suite and refresh snapshots
just benchmark      # run the Criterion benchmarks
just benchmark-system # generated-workspace API/CLI benchmarks
just benchmark-rule value-keyword-case lower # single-rule benchmark
just napi           # install, build and test the Node-API package
just example        # lint the example project
just playground     # run the local playground dev server
just deny           # advisories, licenses and banned crate checks
```

Cargo profiles: the default `dev` profile keeps line tables but omits dependency
debug info; `release` enables fat LTO and strips symbols; `release-with-debug`
inherits `release` with symbols (`cargo build --profile=release-with-debug`).

`just check` expects the workspace tools listed in `justfile` (including Node,
`cargo-shear`, `typos` and optionally `cargo-deny`).

Real-world CLI benchmarks against Stylelint live in
[`tasks/bench-linter`](tasks/bench-linter/README.md): run `./init.sh` once, then
`./bench-all.sh` (requires `hyperfine`).

## Releasing

Versions and `napi/CHANGELOG.md` are managed by Changesets in `napi/`:

```sh
cd napi
npx changeset          # add a changeset for your change and commit it with the PR
```

A push to `dev` or `main` makes `changesets/action` create or update a release pull
request (`ci: release`). The release pull request bumps `napi/package.json`, updates
`napi/package-lock.json` and `napi/CHANGELOG.md`, and syncs the version into
`Cargo.toml` and `Cargo.lock`. Merging it runs the release workflow: it checks the
repository, builds and tests all targets, attests the CLI archives, publishes the npm
packages (trusted publishing through the `npm` environment), publishes the `oxstyle`
crate to crates.io (trusted publishing through the `crates` environment), verifies the
published npm package before creating the `v<version>` tag and GitHub release from the
changelog. Creating the release pull
request requires the repository setting "Allow GitHub Actions to create and approve pull
requests" to be enabled.

Prereleases use Changesets pre mode:

```sh
cd napi
npx changeset pre enter beta   # commit napi/.changeset/pre.json and merge it through a PR
npx changeset pre exit         # leave pre mode before the final release
```

While pre mode is active, the release pull request produces versions such as
`0.2.0-beta.0`. They are published to npm under the `next` tag, to crates.io as
prereleases, and as GitHub prereleases.

Manual runs are dry-runs by default (`workflow_dispatch` with `dry-run: true`): they
build and pack everything without publishing. Set `dry-run` to `false` to retry or
publish manually. Pushing a matching `v<version>` tag also releases that version.
Only the `oxstyle` crate is published to crates.io; the report, CLI, LSP and benchmark
crates are `publish = false`.

## License

MIT.
