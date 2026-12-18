# oxstyle playground

Side-by-side Stylelint / oxstyle linter.

## Run

The playground uses the published `oxstyle` npm package:

```sh
pnpm --dir playground install
pnpm --dir playground dev
```

## Features

- **Code / config** editors with URL-shareable state, optional separate oxstyle
  config, and JSONC config parsing (comments and trailing commas are accepted).
- **Options** panel exposing the Stylelint / oxstyle linter options: filename,
  custom syntax, fix mode (`strict` / `lax`), formatter, color, max warnings,
  disable reports, suppression, caching, ignore paths and patterns, and the
  remaining flags from the Node API.
- **Stylelint / oxstyle / compare** tabs showing warnings, invalid options,
  deprecations, parse errors, edit info, fixed output and formatter reports.
