---
"oxstyle": minor
---

Add oxstyle-branded configuration discovery (`.oxstylerc*`, `.config/oxstylerc*`, `oxstyle.config.*` and `"oxstyle"` in `package.json`), `.oxstyleignore`, `oxstyle-disable*` directives and the `oxstyle.*` language-server namespace while keeping Stylelint-compatible fallbacks.

Add native editor integrations for VS Code, Zed and Neovim, automated extension changelogs, VS Code Marketplace/Open VSX publishing and Neovim plugin release archives.

Improve PostCSS-compatible parser fallback handling for malformed selectors, at-rule preludes, declarations and preprocessor literals; fix Stylelint parity across selector, value, SCSS, reporting and fix-edit rules; and preserve warning and fix ordering.

Ship the Node-API configuration JSON schema with enriched public types, documentation and validation, and reduce allocations across the linter, formatter, CLI and language server.
