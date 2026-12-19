# AGENTS.md - AI Assistant Guide for oxstyle

`oxstyle` is a **drop-in replacement for Stylelint**: same CLI, config files, rule names,
options, messages, positions, fixes and exit codes, in Rust. It parses with `oxc_css_parser`
(an AST, without compiling preprocessor syntax) and runs rules over that AST.

## Compatibility contract

Stylelint is the single owner of behaviour. When oxstyle and Stylelint differ, oxstyle is
wrong even if its answer looks more sensible; match bugs users depend on.

- **Rule names/options:** same names, option shapes, defaults and invalid-option errors.
- **Warnings:** same text (including `(rule-name)` suffix), `line`/`column`/`endLine`/`endColumn`,
  severity and report order.
- **Fixes:** same output as `stylelint --fix`; a rule fixable upstream must be fixable here.
- **Disable comments:** `oxstyle-disable*` forms, plus Stylelint-compatible `stylelint-disable*`
  forms, and report flags.
- **Config:** discovery (`.oxstylerc*`/`oxstyle.config.*` with Stylelint-compatible fallback),
  `extends`, `overrides`, `ignoreFiles`, `defaultSeverity`, severity forms and `.oxstyleignore`
  (with `.stylelintignore` fallback).
- **CLI:** same flags, exit codes (0 ok, 1 fatal, 2 lint problems, 64 usage, 78 config) and
  formatter names/output.
- **Syntaxes:** CSS, SCSS, Sass, Less and Stylelint's extension-to-syntax mapping.

Do not invent flags, options, rules or config keys. Do not guess unknown Stylelint behaviour.
Never hide a known difference: fix it, or pin it in a test named
`..._differs_from_stylelint_...`. Never use `#[ignore]` for a known difference.

## Repository map

- `crates/oxstyle` - linter library (layers below).
- `crates/oxstyle_report` - canonical result model and Stylelint-compatible formatters.
- `crates/oxstyle_language_server` - Stylelint-compatible LSP library.
- `crates/oxstyle_cli` - `oxstyle` binary, argument parsing, printing, exit codes, `--lsp`.
- `napi/` - Node bindings; `system-tests/` - Node-API system tests; `tasks/` - conformance
  and benchmark tooling.
- `editors/vscode/` - TypeScript VS Code client for the language server (settings and commands
  under `oxstyle.*`).
- `editors/zed/` - Rust/Zed extension for `oxstyle`, with settings under `lsp.oxstyle`.
- `editors/nvim/` - Lua Neovim plugin for `oxstyle`, configured with `require('oxstyle').setup()`.

Core library layers (dependencies point down only; a lower layer never names a higher one):

```
utils   lint::diagnostic
   |
 lint        context, options, disable, diagnostic, semantic, standard
   |
 rules       CssRule, RuleEnum, setting/validate, RuleSet, rules, tester
   |
 config      load, extend, raw, model, overrides, store, resolver, presets
   |
 project     mod, pass, execute, fix, runner, run, walk, file_kind
```

- `crates/oxstyle/src` has only `lib.rs` and `config`, `lint`, `project`, `rules`, `utils`.
  `top_level_src_entries_match_layers` in `lib.rs` pins this.
- `lint` must not import `rules`, `project` or `config`; `config` must not import `project`;
  rules touch `project`/`config` only in `#[cfg(test)]` (`rules::tester`).
- `fs`/`env` in the core only in `project::{mod, walk}` and `config/load.rs`.
- The CLI prints issues and exits; `oxstyle` never prints or exits.
- Domain errors use `ProjectError::kind()` (`Usage`, `Config`, `Io`, `Lint`); never recover a
  category from message text.
- Keep public API minimal: prefer `pub(crate)`; delete unused items with their tests.

## Parser fallback contract

`project/pass.rs` retries failed parses with **same-length** sanitized rewrites so AST spans map
to the original text. The sanitized copy is parser input only: names, selectors, values,
messages, disable comments and fixes must come from original source (`ctx.slice(...)`).

- PostCSS accepts more than the parser; some inputs become `UnknownQualifiedRule` or raw
  prelude tokens instead of `SelectorList`. Rules needing them scan the raw original selector
  or prelude.
- `KNOWN_PARSE_FAILURES` in `rules/tester.rs` is a shrinking allow-list; the tester fails on
  stale entries. Remove entries when retries start accepting them.
- Retry/raw-fallback changes must preserve byte lengths, spans, warning order and minimal fix
  edits, with tests for both parser and rule output.

## Commands

```
just fmt               # cargo fmt --all after edits
just test              # cargo test --locked --workspace --all-targets --all-features
just conformance       # full conformance run, refresh snapshots
just conformance-check # release conformance verification, zero panics
just system-tests      # Node-API system tests (after building Node-API)
just check             # full CI gate
```

From `crates/oxstyle`: `cargo check`, `cargo test -q --lib` (add path/name to filter), `cargo
test -q`, `cargo fmt`. Partial conformance: `cargo run --locked -p oxstyle-conformance --
<rule-filter> -v` (leaves snapshots unchanged). Pick checks from changed code; a `utils` change
runs `utils::` plus importing rule modules, a run-engine change runs `project::` and `lint::`.

## Implementation rules

- **Port rules from Stylelint source and tests:** same options, check order, message, and every
  `accept`/`reject` case (positions and fix output) before oxstyle-specific cases. Tests first:
  RED -> GREEN -> REFACTOR, name tests after behaviour, assert the "must not report" side first.
- Parse options once at rule construction, never per node. Messages use shared helpers for
  `message`/`url`/`severity`. Fixes are span edits applied by `project::fix`.
- Prefer `ctx.language()` and `lint::standard` over local syntax checks.
- **Performance:** cheap checks first; delay ancestors/line-column/slices until reporting; no
  per-node allocations or regexes; declare handled node types for narrow dispatch; byte-oriented
  scanning with `memchr`; no `unsafe`, lock-free tricks or global state without a profile. No
  new benchmarks unless asked. Debug builds compare bucketed and unbucketed results.
- **Text scanners:** never panic (char boundaries, clamp offsets, empty reversed windows);
  bounded recursion (`MAX_NESTING`), skip interpolation as a unit, one shared `//` comment rule
  (`line_comment_end`), and add every new scanner to `scanners_survive_every_short_string`.
  `utils/scan/` layout: `skip`, `gap`, `at_rule`, `value`, `declaration`, `selector`, `media`,
  `nesting`; shared helpers stay `pub(super)`.
- **Config:** accept everything Stylelint accepts; no oxstyle-only keys. `ConfigStore::resolve`
  caches `Arc<ResolvedConfig>`; compiled `RuleSet` is built lazily once per resolved config.
  `Config::from_json_str` is test-only; production goes through `extend::resolve_root` and
  `raw::build_node` and returns issues.
- Keep tests co-located and use existing harnesses: `Tester` for rules, scanner table tests,
  integration tests in `tests/`, conformance snapshots via the runner. Do not add test
  frameworks (`mockall`, `rstest`, doctests) unless existing helpers cannot express the case.
- Never hand-edit conformance snapshots or `formatters.snap`; behavior changes include updated
  snapshots/tests in the same commit. Formatter snapshots are regenerated with
  `node tasks/conformance/scripts/formatters.mjs`. System snapshot:
  `node --test --test-update-snapshots system-tests/<case>/<file>.test.mjs`.
