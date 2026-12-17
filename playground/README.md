# oslint playground

Side-by-side Stylelint / oslint linter and AST explorer.

## Run

The playground talks to the local Node-API binding in `../napi`. Build it once
(or point `OSLINT_NAPI` at an existing `index.js` / `.node` file), then start Vite:

```sh
pnpm --dir playground install
pnpm --dir playground dev
```

Set `OSLINT_NAPI` when the binding is somewhere else:

```sh
OSLINT_NAPI=/path/to/oslint/index.js pnpm --dir playground dev
```

## Features

- **Code / config** editors with URL-shareable state, optional separate oslint
  config, and JSONC config parsing (comments and trailing commas are accepted).
- **Options** panel exposing the Stylelint / oslint linter options: filename,
  custom syntax, fix mode (`strict` / `lax`), formatter, color, max warnings,
  disable reports, suppression, caching, ignore paths and patterns, and the
  remaining flags from the Node API.
- **Parser** tab with an expandable, cursor-synchronized AST tree and a raw
  JSON overview (with copy).
- **Stylelint / oslint / compare** tabs showing warnings, invalid options,
  deprecations, parse errors, edit info, fixed output and formatter reports.
