> [!WARNING]
> This project is a WIP.

# oslint

CSS, SCSS, Sass, and Less linter with 153 rules corresponding to Stylelint 18.1.0.
It ships as a single binary and as a Node-API addon, so the same engine serves
`oslint` on the command line and `lint()` inside Node.

- **153 rules**: the registered rule names match Stylelint 18.1.0.
- **Presets**: `recommended` (47 rules) and `standard` (70).
- **Autofix** for 40 rules (30 unconditional, 10 option-dependent), through `oslint --fix`
  or `lint(code, { fix: true })`.
- **Stylelint config discovery**: recognizes familiar config locations, but currently
  reads JSON only. See [configuration](#configuration) for the exact behavior.
- **Stylelint compatibility**: known behavior differences are documented in
  [Compatibility with Stylelint](#compatibility-with-stylelint).

Jump to: [install](#install) | [quick start](#quick-start) | [CLI](#command-line) |
[config](#configuration) | [JavaScript API](#javascript-api) | [current state](#current-state) |
[compatibility](#compatibility-with-stylelint) | [development](#development)

## Install

```sh
npm install --save-dev oslint     # provides the `oslint` binary
```

```sh
cargo install --path . --bin oslint         # from a checkout
```

Prebuilt binaries for Linux (x64, arm64), macOS (x64, arm64), and Windows (x64) are
attached to each release. The Node addon requires Node 22.14 or newer.

## Quick start

1. Install the package.
2. Create a config next to your styles:

   ```json
   {
     "extends": "stylelint-config-recommended",
     "rules": {
       "color-hex-length": "short"
     }
   }
   ```

3. Run it:

   ```sh
   npx oslint "src/**/*.css"
   ```

4. Fix what can be fixed:

   ```sh
   npx oslint "src/**/*.css" --fix
   ```

The report goes to stderr, so redirecting stdout does not capture it. See
[output](#output) for the reason.

## Command line

| Flag | Meaning |
| --- | --- |
| `PATH_OR_GLOB...` | files, directories, or quoted globs; prefix with `!` to exclude |
| `-c, --config <PATH>` | JSON config file to use instead of discovery |
| `-f, --fix` | apply fixes in place, or write fixed stdin to stdout |
| `--formatter <STRING\|JSON\|VERBOSE>` | report format, default `string`, alias `text` for `verbose` |
| `-q, --quiet` | only report rules with `error` severity |
| `--stdin`, `--stdin-filename <PATH>` | read from stdin; the virtual filename sets syntax and config lookup |
| `--allow-empty-input` | succeed when nothing matched |
| `-i, --ignore-path <PATH>` | read ignore patterns from this file instead of `.stylelintignore` |
| `--ignore-pattern <GLOB>` | extra ignore pattern, repeatable |
| `--disable-default-ignores` | stop skipping `node_modules` automatically |
| `--max-warnings <N>` | exit with code 2 when the warning count exceeds `N` |
| `--output-file <PATH>` | also write the report to a file |

Calling `oslint` with no paths and no piped input prints the help and exits 0.

### Exit codes

| Code | Meaning |
| --- | --- |
| `0` | no problems, or `--help` / `--version` |
| `1` | runtime failure: unreadable file, failed write, `--stdin` with no pipe, no files matched |
| `2` | at least one warning has `error` severity, or `--max-warnings` was exceeded |
| `64` | invalid command line: bad arguments or an invalid glob |
| `78` | config problem: unreadable, invalid JSON, validation error, bad ignore pattern |

Stylelint uses 1 and 2 for the same situations and has no 64 or 78. Wrappers that test
zero versus non-zero are unaffected; wrappers that branch on 1 versus 2 will see config
errors as 78 instead of 2.

## Configuration

Discovery walks up from each linted file and takes the first match, in this order:
`.stylelintrc`, `.stylelintrc.json`, `stylelint.config.json`, `.stxrc`, `.stxrc.json`,
`.stylelintrc.yaml`, `.stylelintrc.yml`, `.stylelintrc.js`, `.stylelintrc.cjs`,
`.stylelintrc.mjs`, `stylelint.config.js`, `stylelint.config.cjs`, `stylelint.config.mjs`,
`stylelint.config.ts`, `stylelint.config.cts`, `stylelint.config.mts`, then a
`stylelint` key inside `package.json`.

Only JSON is read. A `.yaml`, `.js`, `.cjs`, `.mjs`, `.ts`, `.cts`, or `.mts` config is
found by discovery and then rejected with `Unsupported config format` and exit 78. This
avoids silently linting with the wrong settings, but means a project using a TypeScript or
JavaScript config cannot use `oslint` yet.

### Supported keys

| Key | Behaviour |
| --- | --- |
| `rules` | read; `null` disables a rule, an array gives primary and secondary options, a string sets severity |
| `extends` | read; only names containing `standard` or `recommended` map to a built-in preset, anything else is ignored |
| `defaultSeverity` | read |
| `ignoreFiles` | read, becomes a gitignore-style matcher rooted at that config's directory |
| `overrides` | read; `files` globs matched against the linted path, rules merged on top |
| `plugins`, `processors`, `customSyntax`, `languageOptions`, `cache`, `reportNeedlessDisables`, `reportInvalidScopeDisables`, `reportDescriptionlessDisables` | not read, ignored silently |

```json
{
  "extends": ["stylelint-config-standard"],
  "defaultSeverity": "warning",
  "rules": {
    "block-no-empty": true,
    "color-hex-length": "short",
    "declaration-block-no-duplicate-properties": [true, { "ignore": ["consecutive-duplicates"] }]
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

`extends` takes a string or an array of strings. Each entry is matched by substring
against the two built-in presets, so `stylelint-config-recommended` and
`stylelint-config-standard` both resolve, and an unknown package name is ignored without
a warning.

## Which files get linted

| Rule | Behaviour |
| --- | --- |
| Extensions | `.css`, `.pcss`, `.postcss`, `.scss`, `.sass`, `.sss`, `.sugarss`, `.less`; anything else is skipped, even when an explicit glob matches it |
| `node_modules` | skipped, hard-coded; `--disable-default-ignores` turns this off |
| Hidden files and directories | skipped by the directory walker |
| `.gitignore` | not read |
| `.stylelintignore` | read from the working directory when `--ignore-path` is absent |
| `--ignore-path`, `--ignore-pattern` | replace and extend the ignore file, gitignore syntax, repeatable |
| `ignoreFiles` from config | applied per config directory |
| `!glob` on the command line | treated as an exclude |
| Nothing matched | exit 1, unless `--allow-empty-input` |

## Output

| Surface | Behaviour |
| --- | --- |
| Report stream | stderr, always |
| stdout | only the fixed source, and only for `--stdin --fix` |
| `--output-file` | writes the same report to a file as well |
| `--formatter` | `string`, `json`, `verbose`, alias `text` |
| Warning order | sorted for regular CLI output |

The report goes to stderr because stdout belongs to the fixed source in the stdin case.
`oslint src/ > report.txt` therefore writes an empty file, not a report.

```sh
oslint --formatter json src/ 2> report.json
```

## Fixing

| Item | Behaviour |
| --- | --- |
| Passes | up to 10, stopping when the source stops changing |
| Overlapping edits | an edit that starts before the previous edit ended is dropped |
| Fix metadata | on `LintPass.fixes` in the library, absent from JSON output |
| `computeEditInfo` equivalent | none in the public API |

## Disable directives

| Item | Behaviour |
| --- | --- |
| Granularity | line ranges, not source ranges |
| Same-line `disable` and `enable` pair | does not cancel the rule, unlike Stylelint |
| Invalid sequences: already disabled, not disabled | ignored silently, Stylelint reports them |
| `// stylelint-disable` in SCSS and Less | supported, including multi-line `// --` descriptions |
| `stylelint-enable` for one rule after a disable-all | supported |

## Parse failures

When the parser rejects a stylesheet, the run emits a `CssSyntaxError` diagnostic (not a
configurable rule) and then runs the rules on an empty tree. Two consequences: rules with a
source-text fallback can still report, and comments are lost in that path, so disable
directives stop working for that file.

## JavaScript API

```js
const { lint } = require('oslint')

const result = lint('a { color: #FFFFFF; }', {
  config: { rules: { 'color-hex-length': 'short' } },
  fix: true,
  syntax: 'css',        // 'css' | 'scss' | 'sass' | 'less'
  filename: 'a.css',
})

// { code: 'a { color: #FFF; }', errored: true, warnings: [...] }
```

Without `config`, the `standard` preset is used. Warnings carry `line`, `column`,
`endLine`, `endColumn`, `rule`, `severity`, and `text`.

## Syntaxes

| `.css` `.pcss` `.postcss` | `.scss` | `.sass` `.sss` `.sugarss` | `.less` |
| --- | --- | --- | --- |
| CSS | SCSS | Sass (indented) | Less |

Selected by file extension, or by `--stdin-filename` / the `syntax` option.

## Current state

Snapshot: `dev` at commit `6324822` (2026-11-30).

### Implemented

- 153 Stylelint 18.1.0 rule names; built-in presets contain 47 (`recommended`) and 70 (`standard`) rules.
- CSS, SCSS, Sass, and Less linting through the CLI and Node-API addon.
- JSON configuration for `rules`, `extends`, `overrides`, `defaultSeverity`, and `ignoreFiles`.
- Stylelint disable directives, including multi-line `// --` descriptions in SCSS and Less.

### Limitations

- Per-rule option schemas are not fully validated. Unknown rule names are rejected, but invalid secondary options may pass silently.
- On a parser error, rules run on an empty tree; some malformed selectors therefore cannot be reported.
- `extends` supports only the built-in `recommended` and `standard` presets. Other names are ignored.
- No IDE integration or source-map support for embedded styles.

## Compatibility with Stylelint

Where behaviour differs, it is listed here rather than left to be discovered.

<!-- CONFORMANCE_TABLE_START -->
<!-- Generated by scripts/update-conformance-table.mjs. -->
**Run:** 2026-11-30 · oslint `6324822` · Stylelint `18.1.0` (`df483b4`)

| Metric | Result |
| --- | ---: |
| Rules with 100% strict pass | 99/153 |
| Strict pass rate | 8324/8675 (95.95%) |
| Match including parser-error passes | 8385/8675 (96.66%) |
| Passed with parser error | 61 |
| Failed | 290 |
| Skipped | 115 (custom syntax: 111; test.skip cases: 4) |
| Extracted cases | 8790 |
<!-- CONFORMANCE_TABLE_END -->

## Development

```sh
just check      # format, clippy, tests: the same commands CI runs
just napi       # build and test the Node-API addon
just example    # lint the example project
just deny       # advisories, licenses, banned crates
```

## License

MIT.
