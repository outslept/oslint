# oxstyle playground

Side-by-side Stylelint / oxstyle linter and AST explorer.

## Run

The playground talks to the local Node-API binding in `../napi`. Build it once
(or point `OXSTYLE_NAPI` at an existing `index.js` / `.node` file), then start Vite:

```sh
pnpm --dir playground install
pnpm --dir playground dev
```

Set `OXSTYLE_NAPI` when the binding is somewhere else:

```sh
OXSTYLE_NAPI=/path/to/oxstyle/index.js pnpm --dir playground dev
```

## Features

- **Code / config** editors with URL-shareable state, optional separate oxstyle
  config, and JSONC config parsing (comments and trailing commas are accepted).
- **Options** panel exposing the Stylelint / oxstyle linter options: filename,
  custom syntax, fix mode (`strict` / `lax`), formatter, color, max warnings,
  disable reports, suppression, caching, ignore paths and patterns, and the
  remaining flags from the Node API.
- **Parser** tab with an expandable, cursor-synchronized AST tree and a raw
  JSON overview (with copy).
- **Stylelint / oxstyle / compare** tabs showing warnings, invalid options,
  deprecations, parse errors, edit info, fixed output and formatter reports.
