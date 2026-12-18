# oxstyle

[![npm version](https://img.shields.io/npm/v/oxstyle?logo=npm&logoColor=fff)](https://www.npmjs.com/package/oxstyle)
[![CI](https://github.com/outslept/oxstyle/actions/workflows/ci.yml/badge.svg)](https://github.com/outslept/oxstyle/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/outslept/oxstyle#license)

Native Node.js bindings for [oxstyle](https://github.com/outslept/oxstyle), a fast CSS, SCSS, Sass and Less linter with a Stylelint-compatible API.

oxstyle is a drop-in replacement for Stylelint: it uses the same CLI, configuration files, rule names, options, messages, fixes and exit codes. The Node package ships prebuilt native bindings and complete TypeScript declarations with JSDoc for every option and result field.

## Installation

```sh
npm install --save-dev oxstyle
```

The package requires Node.js 22.14 or newer and installs the native binding for your platform automatically. The `oxstyle` CLI is installed alongside the Node API.

## Quick start

```js
import stylelint from "oxstyle";

const result = await stylelint.lint({
  code: "a { color: #FFFFFF; }",
  config: { rules: { "color-hex-length": "short" } },
  fix: true,
});

console.log(result.code); // "a { color: #FFF; }"
console.log(result.errored); // false
```

CommonJS works too:

```js
const stylelint = require("oxstyle");
```

## TypeScript

The package includes full TypeScript declarations. `StylelintConfig`, `LinterOptions`, `LinterResult`, `LintResult` and `Warning` mirror Stylelint's shapes, and `Rules` lists every built-in core, `stylelint-scss`, `stylelint-less` and `stylelint-order` rule with its summary and typed options for standard rules:

```ts
import { lint, type Rules, type StylelintConfig } from "oxstyle";

const rules: Rules = {
  "block-no-empty": [true, { ignore: ["comments"], severity: "warning" }],
  "color-hex-length": "short",
  "scss/at-else-empty-line-before": "never",
};

const config: StylelintConfig = {
  extends: ["stylelint-config-standard"],
  rules,
  overrides: [
    {
      files: ["*.scss"],
      rules: { "color-hex-length": "long" },
    },
  ],
};

const result = await lint({
  code: "a { color: #FFFFFF; }",
  codeFilename: "a.css",
  config,
  formatter: "json",
});

console.log(result.results[0]?.warnings);
```

Invalid options for standard rules, severities, formatters, syntax names and unknown options are rejected at compile time as well as validated at runtime. Plugin rules are listed with their summaries and accept the generic `RuleSetting` shape. Generated bindings are separate from the handwritten public declarations; see `src-js/index.d.ts` after building the package.

## API

### `lint(options)`

Lints source text or files and returns `Promise<LinterResult>`.

- Supply either `code` (with optional `codeFilename`) or `files` (a path, directory, glob or list of them), not both.
- Configure the run with an inline `config` object, `configFile`, or configuration discovery from `cwd`.
- `fix` accepts `boolean`, `"strict"` or `"lax"`; with `code` input the fixed source is returned in `result.code`.
- `formatter` accepts the built-in names `compact`, `json`, `string`, `tap`, `unix` and `verbose`, or a custom formatter function or promise of one.
- `customSyntax` accepts the built-in syntax names (`css`, `postcss`, `postcss-safe-parser`, `scss`, `postcss-scss`, `sass`, `sugarss`, `postcss-sass`, `less`, `postcss-less`).
- Other Stylelint linter options include `maxWarnings`, `computeEditInfo`, `ignoreDisables`, `ignorePath`, `ignorePattern`, `disableDefaultIgnores`, `allowEmptyInput`, `quiet`, `quietDeprecationWarnings`, `validate`, cache options, globby options and the `report*Disables` options.

The result has `cwd`, `results`, `errored`, `report`, optional `code` after fixing, `maxWarningsExceeded`, `reportedDisables`, `color` and `ruleMetadata`. Each entry in `results` has `source`, `warnings`, `parseErrors`, `deprecations`, `invalidOptionWarnings`, `errored` and optional `ignored` or `autofixed`.

### `resolveConfig(filePath, options?)`

Resolves the effective configuration for a file as an object, including `extends` and matching `overrides`, or resolves to `undefined` when no configuration applies. `options` accepts `cwd`, `config`, `configBasedir` and `configFile`.

### `formatters`

Built-in Stylelint-compatible formatter functions exposed as lazy promises, matching Stylelint's API:

```js
const format = await stylelint.formatters.string;
console.log(format(result.results, result));
```

### `version`

The published `oxstyle` package version.

## Configuration

Configuration files use the same shapes as Stylelint. JSON and YAML files (`.stylelintrc`, `.stylelintrc.json`, `.stylelintrc.yaml`, `.stylelintrc.yml`, `package.json` `stylelint` and explicit `--config` files) are supported; JavaScript and TypeScript configuration files and `extends` targets are not executed.

```json
{
  "extends": ["stylelint-config-standard"],
  "rules": {
    "block-no-empty": true,
    "color-hex-length": ["short", { "severity": "warning" }]
  },
  "overrides": [
    {
      "files": ["*.scss"],
      "rules": {
        "color-hex-length": "long"
      }
    }
  ]
}
```

A rule is turned off with `null`. Secondary options include the universal `severity`, `message`, `url`, `reportDisables` and `disableFix` keys. `languageOptions`, `referenceFiles`, `ignoreFiles`, `defaultSeverity`, `configurationComment` and the `report*Disables` settings follow Stylelint's shapes. The built-in `stylelint-order`, `stylelint-scss` and `stylelint-less` plugin names are accepted in `plugins`; other JavaScript plugins and custom syntax modules are not supported.

The package ships `configuration_schema.json` for JSON editors, generated from the public type declarations and rule documentation. Point `$schema` at it to get completion and validation:

```json
{
  "$schema": "./node_modules/oxstyle/configuration_schema.json",
  "rules": {
    "block-no-empty": true,
    "color-hex-length": ["short", { "severity": "warning" }]
  }
}
```

See the [repository README](https://github.com/outslept/oxstyle#readme) for the full configuration reference, CLI flags, conformance results and the documented differences from Stylelint (D1–D26).

## CLI

The package installs the `oxstyle` binary:

```sh
npx oxstyle "src/**/*.css" --fix
npx oxstyle src/styles --formatter json
npx oxstyle --help
```

The CLI accepts the same flags, configuration files, formatters and exit codes as Stylelint (0 for success, 1 for fatal errors, 2 for lint problems, 64 for usage errors and 78 for configuration errors).

## Development

From the `napi/` directory:

```sh
npm ci --ignore-scripts --no-audit --no-fund
npm run build        # builds the native binding and runs publint
npm test             # runtime tests
npm run test:types   # TypeScript declaration tests
```

`src-js/bindings.js`, `src-js/index.d.ts` and the compiled `.node` bindings are generated by `npm run build`. `src-js/rules.d.ts` is generated from Stylelint's `CoreRules` type and the Rust rule reference comments by `npm run generate:rules`; `npm run generate:schema` regenerates `configuration_schema.json` from `header.d.ts` and `rules.d.ts`. `npm run test:schema` verifies that the checked-in schema is current.

## License

MIT
