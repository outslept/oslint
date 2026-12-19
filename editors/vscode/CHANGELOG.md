# Change Log

<!-- Generated for the VS Code extension from napi/CHANGELOG.md by .github/scripts/sync-cargo-version.mjs. Do not edit manually. -->

## 0.1.0

### Minor Changes

- [`f663ce0`](https://github.com/outslept/oxstyle/commit/f663ce0e1cb544b516768debfe9353df7015e297) Thanks [@outslept](https://github.com/outslept)! - Add oxstyle-branded configuration discovery (`.oxstylerc*`, `.config/oxstylerc*`, `oxstyle.config.*` and `"oxstyle"` in `package.json`), `.oxstyleignore`, `oxstyle-disable*` directives and the `oxstyle.*` language-server namespace while keeping Stylelint-compatible fallbacks.
  
  Add native editor integrations for VS Code, Zed and Neovim, automated extension changelogs, VS Code Marketplace/Open VSX publishing and Neovim plugin release archives.
  
  Improve PostCSS-compatible parser fallback handling for malformed selectors, at-rule preludes, declarations and preprocessor literals; fix Stylelint parity across selector, value, SCSS, reporting and fix-edit rules; and preserve warning and fix ordering.
  
  Ship the Node-API configuration JSON schema with enriched public types, documentation and validation, and reduce allocations across the linter, formatter, CLI and language server.

## 0.0.3

### Patch Changes

- Rename the project, workspace crates and published crate to oxstyle.

## 0.0.2

### Patch Changes

- Release 0.0.2 with platform packages under the `oxstyle-napi` prefix after the bootstrap npm packages were removed.

## 0.0.1

### Patch Changes

- [`88968c9`](https://github.com/outslept/oxstyle/commit/88968c9bc4f81e09fc48fe4914311446957953e7) Thanks [@outslept](https://github.com/outslept)! - Initial public release of oxstyle, a Stylelint-compatible CSS, SCSS, Sass and Less linter with CLI, Node-API bindings, LSP server and release automation.
