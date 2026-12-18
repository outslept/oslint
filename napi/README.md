# oxstyle Node API

Node.js bindings for [oxstyle](https://github.com/outslept/oxstyle), a CSS, SCSS, Sass and Less linter with a Stylelint-compatible API.

## Installation

```sh
npm install oxstyle
```

The package ships prebuilt native bindings for the supported platforms. Node.js 22.14 or newer is required.

## Usage

```js
import stylelint from "oxstyle";

const result = await stylelint.lint({
  code: "a { color: #FFFFFF; }",
  config: { rules: { "color-hex-length": "short" } },
  fix: true,
});

console.log(result.code); // "a { color: #FFF; }"
console.log(result.errored);
```

CommonJS is supported too:

```js
const stylelint = require("oxstyle");
```

### API

- `lint(options)` — lints code or files and returns a `Promise<LinterResult>`.
- `resolveConfig(filePath, options)` — resolves the effective configuration as a JSON object.
- `formatters` — built-in Stylelint formatter functions: `compact`, `json`, `string`, `tap`, `unix`, `verbose`.
- `version` — the published package version.

The CLI entry point is installed as `oxstyle`:

```sh
npx oxstyle "src/**/*.css"
```

See the [repository README](https://github.com/outslept/oxstyle#readme) for configuration, CLI flags and the Stylelint compatibility notes.

## License

MIT
