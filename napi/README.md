# oxstyle

Node.js bindings for [oxstyle](https://github.com/outslept/oxstyle), a CSS, SCSS, Sass and
Less linter written in Rust with a Stylelint-compatible API.

## Install

```sh
npm install --save-dev oxstyle
```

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

## TypeScript

The package includes declarations for the public API and all built-in rules.
`StylelintConfig`, `LinterOptions`, `LinterResult`, `LintResult` and `Warning` match
Stylelint's shapes. `Rules` lists the standard, `stylelint-scss`, `stylelint-less` and
`stylelint-order` rules, with typed primary and secondary options for standard rules. Plugin
rules use the generic `RuleSetting` shape.

```ts
import { lint, type StylelintConfig } from "oxstyle";

const config: StylelintConfig = {
  extends: ["stylelint-config-standard"],
  rules: {
    "block-no-empty": [true, { ignore: ["comments"], severity: "warning" }],
    "color-hex-length": "short",
  },
};

const result = await lint({
  code: "a { color: #FFFFFF; }",
  codeFilename: "a.css",
  config,
});
```

## Configuration

Configuration uses Stylelint's shapes in JSON and YAML files, including `extends`, `overrides`,
`ignoreFiles`, `defaultSeverity`, `languageOptions` and linter options. JavaScript and
TypeScript config files, JavaScript plugins and custom syntax modules are not executed.
`configuration_schema.json` ships with the package for editor completion and validation; set
`"$schema": "./node_modules/oxstyle/configuration_schema.json"` in a JSON config.

## CLI

The package installs the `oxstyle` binary alongside the Node API:

```sh
npx oxstyle "src/**/*.css" --fix
npx oxstyle src/styles --formatter json
npx oxstyle --help
```

## Documentation

The project website has the full CLI, configuration, rule, API and compatibility reference.
See [`CONTRIBUTING.md`](https://github.com/outslept/oxstyle/blob/dev/CONTRIBUTING.md) for
development setup, tests and releases.

## License

MIT.
