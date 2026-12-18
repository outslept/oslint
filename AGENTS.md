# AGENTS.md - AI Assistant Guide for oxstyle

`oxstyle` is a **drop-in replacement for Stylelint**: same CLI, same config files, same rule
names, options, messages, positions, fixes and exit codes, implemented in Rust for speed.
It parses with `oxc_css_parser` (an AST, no compilation of preprocessor syntax) and runs rules
over that AST. The workspace has `crates/oxstyle` (the linter library), `crates/oxstyle_report`
(the canonical result model and Stylelint-compatible formatters), `crates/oxstyle_cli`
(the `oxstyle` binary and CLI: argument parsing, reporting, exit codes, `--lsp`),
`crates/oxstyle_language_server` (the Stylelint-compatible LSP library built on
`tower-lsp-server`), and `tasks/*` (conformance and benchmark tooling).

Conversation with the maintainer is in Russian. **Everything in the repository is English**:
code comments (`//`, `///`, `//!`), test comments, commit messages, docs, this file.

## Compatibility contract (read first)

A user must be able to replace `stylelint` with `oxstyle` in `package.json` scripts, CI and
editor settings and get the same results. Therefore:

- **Stylelint is the single owner of behaviour.** When oxstyle and Stylelint differ, oxstyle is
  wrong, even if oxstyle's answer looks more sensible. Match bugs that users' output depends on;
  do not "improve" a rule.
- **A deviation is allowed only when it is listed in "Known deviations" below** with an id,
  the reason (technical impossibility or a scheduled gap) and the test that pins it. No silent
  deviations, no new ones without a table row.
- Compatibility surface, in priority order:

| Surface | Contract |
| --- | --- |
| Rule names and primary/secondary options | Same names, same option shapes, same defaults, same validation errors for invalid options |
| Reported text | Same message text (including the `(rule-name)` suffix handling), same `line`/`column`/`endLine`/`endColumn`, same severity handling, same ordering of warnings |
| Fixes | Same output as `stylelint --fix` for every fixable rule; a rule that is fixable upstream must be fixable here |
| Disable comments | `stylelint-disable`, `-enable`, `-disable-line`, `-disable-next-line`, rule lists, `--` descriptions, `reportNeedlessDisables`, `reportInvalidScopeDisables`, `reportDescriptionlessDisables` |
| Config | Same discovery, `extends`, `overrides`, `ignoreFiles`, `defaultSeverity`, `rules` severity forms (`[primary, {severity, message, url, reportDisables, disableFix}]`), `.stylelintignore` |
| CLI | Same flags, same exit codes (0 ok, 1 fatal, 2 lint problems, 64 usage, 78 config), same formatter names and output shape |
| Syntaxes | CSS, SCSS, Sass, Less, plus the file-extension to syntax mapping Stylelint uses |

- Do not invent flags, options, rules or config keys that Stylelint does not have. An
  oxstyle-only extension is a deviation and needs a table row and an owner decision.
- Where Stylelint behaviour is unknown, say so and ask the maintainer to run Stylelint on the
  case; do not guess and do not assume the AST parser's behaviour equals postcss.

### Known deviations

Keep this table current. Every row has a test whose name says what differs.

| Id | Deviation | Reason | Status |
| --- | --- | --- | --- |
| D1 | `.stylelintrc*`, `stylelint.config.*` and `extends` targets in JS/TS are unsupported ("use JSON or YAML"); JSON, YAML (`.stylelintrc`, `.yaml`, `.yml`), relative and `node_modules` JSON/YAML `extends`, inline `extends` objects and `$import` configs are read | no JS runtime in the binary | permanent for JS/TS; pinned by `js_config_files_differ_from_stylelint_they_are_unsupported`, `js_extends_differ_from_stylelint_they_are_unsupported` and system tests `005`, `006` and `007` |
| D2 | JS plugins, `customSyntax` paths/modules, `processors`, JS `formatter` modules, and the JS plugin-authoring exports (`rules`, `createPlugin`, `utils`, `reference`) are not supported; the built-in plugins `stylelint-order`, `stylelint-scss` and `stylelint-less` (including their path/index forms) are accepted in `plugins` and their rules are built in, while other plugin entries warn; built-in formatter and syntax names and formatter functions passed to the Node wrapper are; Stylelint-only config keys produce a warning `Issue` | no JS runtime | permanent; must stay a warning, never a silent drop; pinned by `js_custom_syntax_modules_differ_from_stylelint_they_are_not_supported` |
| D4 | `--fix=lax` cannot repair files with syntax errors (no `postcss-safe-parser`) | parser | gap |
| D5 | Less mixin calls with trailing selector parts, interpolated property names, Less maps, Sass nested-property parents and bare `@content` are treated as standard syntax; Stylelint treats them as non-standard (verify) | scanner heuristic | gap; align and flip the pinning tests |
| D6 | `//` after `:` or `(` is never a line comment in raw scanners (`url(//host)`, `a://b`) | scanners are syntax-agnostic | known; SCSS `$m: (// note` reads the comment as value text |
| D7 | `overrides[].languageOptions` replaces the base entry instead of merging (verify) | simplification | gap |
| D8 | Keyed `message` objects are not applied, only the single-string form | unfinished | gap |
| D9 | Invalid regex in options silently falls back to an exact match | legacy | gap; Stylelint fails the config |
| D10 | After a fatal syntax error the rules run over an empty tree and the full text, so rules that scan raw text report next to the `CssSyntaxError`; `stylelint-disable` comments do not apply in that file. Stylelint reports only the `CssSyntaxError` (verify). For inputs PostCSS accepts but the parser rejects, `--fix` leaves the file untouched while Stylelint fixes it | the parser rejects inputs PostCSS accepts (`KNOWN_PARSE_FAILURES`); the fallback keeps their raw-text diagnostics | gap; pinned by `a_fatal_syntax_error_still_runs_text_scanning_rules_differs_from_stylelint` and `a_stray_closing_paren_skips_the_autofix_differs_from_stylelint` |
| D11 | In the primary option of the `*-pattern` rules a string such as `"/re/"` is read as a regex literal; Stylelint builds `new RegExp(string)` from it, so the slashes would be matched literally (checked in `custom-media-pattern` and `container-name-pattern`) | the upstream tests pass `RegExp` objects, which JSON cannot carry; the literal form lets a JSON config spell them | gap; maintainer decision pending; pinned by `regex_literal_strings_differ_from_stylelint_regexp_objects` and `regex_literal_string_differs_from_stylelint_regexp_object` |
| D12 | `custom-media-pattern` skips an at-rule whose params do not match `/^--(\S+)\b/`; Stylelint throws `Unexpected at-rule params: "<params>"` | oxstyle rules do not throw; the original code skips | gap; decide: skip, report or fail the file; pinned by `malformed_params_differ_from_stylelint_throw` |
| D13 | `at-rule-prelude-no-invalid` checks preludes against a hand-written subset of the `css-tree` grammars (list in the module docs); every other at-rule is accepted | no `css-tree` port | gap; pinned by `media_prelude_grammar_is_not_checked_differs_from_stylelint` |
| D14 | The keys of `languageOptions.syntax` (`atRules`, `cssWideKeywords`, `properties`, `units`) are lower-cased on load; Stylelint does not normalise them (verify) | simplification so the rules compare lower-case names | gap; pinned by `language_option_keys_are_lower_cased_differs_from_stylelint` |
| D16 | A prelude that contains an empty `:is()`, `:matches()` or `:-webkit-any()` argument is not parsed as selectors when another `:` follows, so no selector rule sees it: `:is(), :matches() {}` and `a:matches() {}` produce no warnings, and `.Foo` in `a:is(), .Foo {}` is not checked. Without a following `:` (`:-webkit-any() {}`) the file gets a `CssSyntaxError` (see D10). Stylelint reports `:matches` and both `-any` pseudo-classes | the parser rejects an empty pseudo-class argument that PostCSS accepts; the failed rule is kept without selectors | gap; pinned by `an_empty_pseudo_class_argument_hides_the_selector_differs_from_stylelint` |
| D17 | A rule value with no primary option (`[]`) or with a secondary option that is not an object (`[x, 5]`) is a configuration error; Stylelint runs the rule and reports an invalid option on every file | `RuleSetting.primary` is not optional and invalid options are not reported per file yet | gap; closes with the per-file invalid-option warnings of the result layer; pinned by `empty_array_differs_from_stylelint_it_is_a_config_error` and `non_object_secondary_differs_from_stylelint_it_is_a_config_error` |
| D18 | `severity`, `message`, `url`, `reportDisables` and `disableFix` are type-checked when the config is loaded and a bad value is a configuration error; outside the rules Stylelint does not check them (`validateOptions` ignores the keys, `lintPostcssResult` takes `secondary.severity` as it is) (verify the output for `severity: "fatal"`) | simplification: `Severity` holds two values and the options are parsed once | gap; maintainer decision pending; pinned by `invalid_severity_differs_from_stylelint_it_is_a_config_error` and `invalid_meta_values_differ_from_stylelint_they_are_config_errors` |
| D21 | An unknown `--formatter` makes the CLI print only the message `You must use a valid formatter option: "compact", "json", "string", "tap", "unix", "verbose" or a function` and exit with 1; Stylelint prints the whole stack trace of the thrown `Error` and exits with 1 | a stack trace of Node code means nothing for a Rust binary | gap; pinned by `an_unknown_formatter_is_reported_without_a_stack_differs_from_stylelint` |
| D22 | `scss/declaration-property-value-no-unknown` and `less/declaration-property-value-no-unknown` delegate to the standard rule's property grammar instead of porting `css-tree` and `@csstools/css-calc`; `calc()` math operand types and unsupported CSS value grammars are not reported | no `css-tree`/`css-calc` port | gap; pinned by `calc_math_type_errors_are_not_reported_differs_from_stylelint` |
| D23 | A TTY with unknown columns assumes 80 columns (`ASSUMED_COLUMNS`); Stylelint computes `NaN` widths and wraps unpredictably | terminal size probe returns an `Option`, no JS `undefined` column value exists in the model | known; pinned by `unknown_terminal_columns_use_assumed_width_differs_from_stylelint` |
| D24 | `Severity::Info`, `Severity::Success` and unknown severity strings panic in the `string`/`verbose` formatters with `Unknown severity: "..."`; Stylelint throws an `Error` there | Rust formatter API returns `String`, matching the throw with a panic | gap; pinned by `non_error_warning_severities_panic_differs_from_stylelint_they_throw` |
| D25 | Windows `path.relative` drive letters and case folding are not modelled: different drives produce `..` segments followed by `D:/\...`; POSIX paths are exact | lexical component normalization without Windows drive/case handling | gap; pinned by `windows_relative_path_differs_from_stylelint_for_other_drives` |
| D26 | Warning locations with a missing column are ordered totally (missing column before a present one); Stylelint's comparator returns `0` when either column is `undefined`, so `Array.prototype.sort` may keep insertion order | no inconsistent comparator; the difference requires a warning Stylelint never produces | known; pinned by `warning_order_with_missing_column_differs_from_stylelint` |

A row is removed only together with the fix and the flipped test.

## Working agreement

- Text the maintainer pasted is the source of truth. If a file was not pasted, ask for it with a
  command (`Get-Content`, `rg -n`); never say it is unavailable and never reconstruct it from memory.
- Do not refactor blind. A function pinned by tests is moved or changed from its real text only.
- Deliver full files after a refactor, with no leftovers (no dead code, no commented-out code,
  no `TODO` without an owner). Prefer a script for mass edits.
- Public API is minimal: anything not used outside its module is private, anything not used
  anywhere is deleted together with its tests.
- Behaviour changes are explicit: the commit says "bug fix" (closer to Stylelint), "refactor"
  (no output change) or "deviation" (needs a table row).
- Errors and open work are tracked as a table (id, file, change), not as prose.

## Layers

Dependencies point down only. A lower layer never names a higher one.

```
utils   lint::diagnostic              leaves: no crate-internal dependencies upward
   |
 lint        context, options, disable, diagnostic, semantic, standard
   |
 rules       CssRule trait, RuleEnum, setting/validate, RuleSet, ~230 rule files,
             tester (cfg(test) harness in rules::tester)
   |
 config      load, extend, raw, model, overrides, store, resolver, presets
   |
 project     mod (ignores, cache, SourceText),
             pass (parse + lint pass), execute, fix,
             runner (per-file pipeline, embedded sections),
             run (shared lint-run service), walk, file_kind
```

Workspace crates above the core library:

- `crates/oxstyle_report` — the canonical owned result model (`Report`, `LintResult`,
  `Warning`, ...) and the six Stylelint-compatible formatters; depends on `oxstyle` for
  engine results and terminal text helpers. The CLI, Node API and LSP depend on it; core
  does not depend on it.
- `crates/oxstyle_language_server` — library with no `main.rs`; depends on `oxstyle` and
  `oxstyle_report` and owns
  the Stylelint-compatible LSP surface (settings under `stylelint`, diagnostics, code
  actions, completions, formatting, commands).
- `crates/oxstyle_cli` - the `oxstyle` binary and CLI app crate (`src/lib.rs` plus a thin
  `src/main.rs`, with flat `error`, `lsp` and `output` modules); owns argument
  parsing, printing issues, exit codes and `--lsp`; depends on `oxstyle`, `oxstyle_report` and
  `oxstyle_language_server`.
- `crates/oxstyle` — the linter library only. The root of `crates/oxstyle/src` stays flat and
  small: `lib.rs` and the module directories `config`, `lint`, `project`, `rules`, `utils`.
  Internal modules are private; the public surface is re-exported from `lib.rs`
  (`diagnostic`, `file_kind`, `runner` and rule-authoring traits remain module paths;
  `Formatter` is the run-level formatter selector re-exported for `oxstyle_report`). `diagnostic`
  (with `LineIndex` and `Issue`) is part of `lint`; `LintPatch` lives with `LintOptions` in
  `lint/options.rs`. `file_kind`, `runner`, `pass`, `fix`, `walk` and `run` live under
  `project`.
- The CLI prints issues and picks exit codes. Nothing in `oxstyle` prints or exits.
- Domain errors are typed in `project/error.rs`: `ProjectError::kind()` returns
  `Usage`, `Config`, `Io` or `Lint`; the CLI maps the kind to its exit code, NAPI to its
  node error status, and LSP notices keep the kind. Never recover a category from message
  text. The config resolver returns its own `config::ResolveError`; `ProjectError` maps it
  into `ConfigFailure` so `config` does not name `project`.
- `fs` / `env` access in the core library only in `project::{mod, walk}` and `config/load.rs`;
  the CLI crate may use them in its `lib`/`main` modules. Everything else takes text and values.
- `lint` is the rule-facing API and has no `crate::rules|project|config` imports.
  `config` has no `crate::project` imports. Rules touch `project`/`config` only under
  `#[cfg(test)]` (the `rules::tester` module).
- `top_level_src_entries_match_layers` in `lib.rs` pins the top-level `src/` entries. A new
  top-level entry must be assigned a layer there.
- `lib.rs` exposes only what the CLI crate, tests and embedders need. Prefer `pub(crate)`; a
  plain `pub` item needs a reason.

## Behaviour owners

| Concern | Owner |
| --- | --- |
| What a rule reports, its options, messages, fixes | Stylelint: the rule's docs **and its own test file** |
| CLI flags, config shapes, disable comments, exit codes | Stylelint docs |
| How CSS/SCSS/Sass/Less text is structured | `oxc_css_parser` AST |
| Text-level scanning where the AST has no node (raw preludes, interpolation, hacks) | `utils::scan` / `utils::syntax`, pinned by tests |

- Do not re-parse strings that the AST already typed. Raw-text scanners exist only for shapes
  the parser keeps as raw tokens or where positions are needed.
- Standard-syntax decisions (`is_standard_syntax_*`) follow Stylelint's `isStandardSyntax*`
  utilities; see D5 for the known differences.
- Never use `#[ignore]` to record a known difference. Assert the actual behaviour in a test
  named `..._differs_from_stylelint_...` and add the row to "Known deviations".

## Performance rules (applies to every change)

Lint cost is paid per node, per rule, per file. Speed is the reason this crate exists, but it
never buys a compatibility deviation.

1. **Cheap checks first.** Compare lengths, first bytes and enum tags before touching strings;
   check `ctx.language()` / syntax before anything else when a rule is syntax-specific.
2. **Delay context.** Do not compute ancestors, line/column, source slices or `to_string()`
   until a check has already decided to report.
3. **No allocation on the hot path.** No `String`/`Vec`/`format!` per node; return `&str` or
   spans; allocate only when reporting. No `regex` in a per-node path: compile once at rule
   construction (`PatternMatcher`, `OptionMatcher`) and prefer byte matching for fixed shapes.
4. **Narrow dispatch.** A rule declares the node types it handles (`types()`) and its run
   mode; the engine buckets rules by type and skips the rest. Do not register a rule for
   all nodes to look at one.
5. **Byte-oriented scanning.** Scanners work on `&[u8]` with `memchr` where it helps, and slice
   `&str` only at known char boundaries.
6. **No `unsafe`, no lock-free cleverness, no new global state** without a profile.
7. Optimisations need a measurement. Do not add benchmarks to a PR unless asked.

In debug builds the engine re-runs rules without bucketing and compares results; a rule whose
output depends on which other nodes exist in the file is a bug.

## Robustness rules for text scanners (`utils`)

- Never panic on any input: slice on char boundaries (`is_char_boundary`), clamp offsets to the
  source length, windows with `start > end` return empty.
- Recursion is bounded (`MAX_NESTING`); deep input degrades, it does not overflow the stack.
- The `//` line comment is recognised by one rule (`line_comment_end`), see D6. Do not add
  private variants.
- Interpolation (`#{}`, `@{}`, `${}`) is skipped as a unit by every scanner.
- `scanners_survive_every_short_string` (in `utils/scan/mod.rs`) calls every scanner on all
  short strings over a hostile alphabet. A new scanner is added to it.

### `utils/scan/` layout

`skip` (primitives) / `gap` (blank-line and comment context before a node) / `at_rule` /
`value` (tokenizer and value-level scanners) / `declaration` / `selector` / `media` /
`nesting`. `mod.rs` re-exports every public name so callers use `crate::utils::scan::X`.
Helpers shared between files are `pub(super)`; do not widen further.

## Rules

- One file per rule in `src/rules/standard/`, named after the Stylelint rule (kebab to snake case). Rule modules are declared in `rules/standard/mod.rs` and re-exported at the `rules` root, so `rules::<rule>` paths stay stable.
- **Port the rule from Stylelint's source and tests**: same option handling, same ordering of
  checks, same message. Port every `accept` and `reject` case of Stylelint's test file for
  that rule (code, options, message, line, column, endLine, endColumn, fix output) before
  adding oxstyle-specific cases.
- Options are parsed once into a typed struct when the rule is built, never per node. Invalid
  options are config errors reported through `rules/validate.rs` with Stylelint's wording
  (`Invalid option value ... for rule ...`), not panics at lint time.
- Messages go through the shared helpers so `message`/`url`/`severity` secondary options work.
- A rule is fixable exactly when the Stylelint rule is; fixes are edits with spans, applied by
  `project::fix`.
- Prefer `ctx.language()` queries over local copies of "is this a custom property / at-rule /
  unit" checks, and `lint::standard` over local `is_standard_*` helpers.
- Test the "must not report" side first, then every option, then every syntax the rule claims.

## Config

- Loading: `config::resolver::{LoadedConfig, ConfigPool}` discovers, loads and caches configs;
  `Config::from_file`, `Config::from_file_with_basedir`, `Config::find(start)` and
  `Config::standard()` (the default when no config is found) sit below. JSON, YAML,
  `package.json` and `$import` are read; JS/TS configs and `extends` targets are D1.
  `extends` resolves built-in presets, relative JSON/YAML files, JSON/YAML packages under
  `node_modules` (from the config directory, then `cwd`), inline objects and arrays
  recursively, including `overrides[].extends`. Presets are JSON under `config/presets/`.
- Goal: accept every config Stylelint accepts. Current config gaps are D1 (JS/TS only), D7,
  D8, D9, D17 and D18; do not add oxstyle-only keys.
- Overrides are limited to `MAX_OVERRIDES` (64) across the resolved config tree; `files` made
  only of `!` globs is an error. `extends` inside an override follows Stylelint's merge
  order (root and override own fields beat all extended configs; later extends win).
- `ConfigStore::resolve(path)` returns a cached `Arc<ResolvedConfig>`; the compiled `RuleSet`
  is built lazily once per resolved config.
- `Config::from_json_str` is `#[cfg(test)]` and panics on error-level issues; production code
  goes through `extend::resolve_root` and `raw::build_node`, and returns the issues.

## Testing

Tests are co-located (`#[cfg(test)] mod tests`) and follow RED -> GREEN -> REFACTOR: write the
failing test first, keep it, name it after the behaviour.

- Rule tests are Stylelint's own cases first (see "Rules"); oxstyle-only cases are additions.
- `assert_eq!` with a message naming the input; `Result`-returning tests with `?` where setup
  can fail; independent tests; no `sleep`; no `#[ignore]`.
- Table tests for scanners: one `cases` list, the input printed on failure.
- Test comments are English and say why the case exists (the bug or the Stylelint behaviour).
- Do not add a test framework (`mockall`, `rstest`, doctests) unless the existing helpers
  cannot express the case.

| Command (from `crates/oxstyle`) | Covers |
| --- | --- |
| `cargo check` | compile + warnings (dead code and unused imports are bugs) |
| `cargo test -q --lib utils::scan` | a layer or file: swap the path |
| `cargo test -q --lib` | all unit tests |
| `cargo test -q` | plus integration tests in `tests/` |
| `cargo test -q --lib <name> -- --exact --nocapture` | one test with output |
| `cargo fmt` | formatting, run after every edit |

Pick checks from what changed: a `utils` change runs `utils::` plus every rule module that
imports the changed name; a run-engine change runs `project::` and `lint::`.

### System tests

The Stylelint-compatible Node-API system tests live in `system-tests/` and are documented in
`system-tests/README.md`. From the repository root, after building the Node-API package:
`just system-tests` (or `node --test "system-tests/**/*.test.*js"`). Update one snapshot
with `node --test --test-update-snapshots system-tests/<case>/<file>.test.mjs`.

### Formatter conformance

The formatters are compared with the real ones. `tasks/conformance/scripts/formatters.mjs`
runs the formatters of the pinned Stylelint checkout on Node for fixed cases, each in its own
process with a minimal environment and a host or simulated platform, and writes
`tasks/conformance/snapshots/formatters.snap`. The test
`the_formatters_match_the_output_of_stylelint_for_every_case` in
`crates/oxstyle_report/src/format.rs` renders every case with the Rust formatters and compares
the text byte for byte. It needs no `npm ci`: the
formatters import only `node:` modules.

- Regenerate from the repository root after cloning the pinned Stylelint suite:
  `node tasks/conformance/scripts/formatters.mjs` (fixed paths:
  `tasks/conformance/repos/stylelint` and `tasks/conformance/snapshots/formatters.snap`).
  The script prints the case, variant and output counts and `thrown 0`; anything else is a bug.
- Never edit `formatters.snap` by hand. A formatter change comes with a case in the
  generator, the regenerated snapshot and a green test, in one commit.
- Not covered, so check by hand: the terminal width and the tty check (the test passes
  `columns: 80` and no tty), the unknown `--formatter` message (D21), and any input that is
  not a case of the generator.
