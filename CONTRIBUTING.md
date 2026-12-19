# Contributing to oxstyle

Thanks for taking the time to contribute. oxstyle is a Rust reimplementation of Stylelint for
CSS, SCSS, Sass and Less. The goal is compatibility with Stylelint's CLI, configuration,
rules, diagnostics and fixes, without requiring Node.js at lint time.

Please be respectful and constructive in issues, reviews and discussions.

## Table of contents

- [Ways to contribute](#ways-to-contribute)
- [Getting started](#getting-started)
- [Project structure](#project-structure)
- [Development commands](#development-commands)
- [Adding or fixing a rule](#adding-or-fixing-a-rule)
- [Parser and raw-text changes](#parser-and-raw-text-changes)
- [Testing](#testing)
- [Code style](#code-style)
- [Submitting changes](#submitting-changes)
- [Versioning and releases](#versioning-and-releases)
- [Using AI](#using-ai)
- [Questions](#questions)
- [License](#license)

## Ways to contribute

Contributions are welcome at every level:

- Report incorrect lint results, parser errors, crashes, bad fixes or wrong positions. Include
  the input, syntax, configuration, expected output from Stylelint and the actual oxstyle
  output.
- Add or fix rules, configuration handling, CLI behavior, formatters or editor integration.
- Add regression cases from real stylesheets and port rule tests from upstream Stylelint
  suites.
- Improve documentation, benchmarks and developer tooling.
- Test pre-release changes on real projects and report differences.

For a first contribution, small bug fixes, test cases and documentation updates are the
easiest way to learn the codebase. For a larger change, open an issue first so the approach
can be discussed before you write a lot of code.

## Getting started

### Prerequisites

- [Rust](https://www.rust-lang.org/tools/install). Run `rustup show` in the repository root; it
  installs the toolchain and components pinned by `rust-toolchain.toml`.
- [Node.js](https://nodejs.org/) 22.14 or newer, for the conformance test extractor, Node-API
  package and system tests.
- [just](https://github.com/casey/just) for the project commands.
- Git.

The full `just check` command also uses the tools listed in the `justfile`: `cargo-shear`,
`typos`, `cargo-deny`, `actionlint` and `zizmor`. You can run `cargo test` and
`cargo clippy` while developing without installing all of them.

### Setup

```sh
git clone https://github.com/outslept/oxstyle.git
cd oxstyle
rustup show
just
```

Running `just` with no arguments lists the available recipes. The workspace uses the pinned
`Cargo.lock`; keep it in sync when changing dependencies.

### Dev container

Open the checkout in a Dev Containers-compatible editor. The `.devcontainer/` setup provides
Rust, Node.js and `just`, and installs the toolchain pinned by `rust-toolchain.toml` plus the
`wasm32-wasip2` target on creation.

## Project structure

- `crates/oxstyle` is the linter library. Its modules are layered: `utils`, `lint`, `rules`,
  `config` and `project`. Dependencies point down only; rules do not import `project` or
  `config` outside tests.
  - `src/rules/standard/` contains one file per Stylelint rule, with `scss/`, `less/` and
    `order/` for the built-in plugin rules.
  - `src/rules/tester.rs` is the shared rule test harness.
  - `src/project/pass.rs` parses a file, applies parser retries and runs the rules.
  - `src/utils/scan/` and `src/utils/syntax.rs` contain shared text scanners and syntax helpers.
- `crates/oxstyle_report` owns the result model and Stylelint-compatible formatters.
- `crates/oxstyle_language_server` implements the LSP surface.
- `crates/oxstyle_cli` owns argument parsing, output, exit codes and `--lsp`.
- `napi/` contains the Node-API addon and TypeScript declarations.
- `editors/vscode/` contains the TypeScript VS Code extension client for the language server.
- `editors/zed/` contains the Rust Zed extension for the language server.
- `editors/nvim/` contains the Lua Neovim plugin for the language server.
- `system-tests/` contains Node-API integration snapshots.
- `tasks/conformance/` extracts and runs upstream rule tests; `tasks/bench-linter/` contains
  CLI benchmarks; `tasks/benchmark/` contains Criterion benchmarks.
- `playground/` contains the local browser playground.

Read [`AGENTS.md`](AGENTS.md) before changing shared architecture or parser behavior. It
records the project's compatibility contract, layer rules and implementation rules.

## Development commands

```sh
just fmt               # format Rust code
just test              # workspace tests
just check             # full CI gate
just build             # release oxstyle binary
just conformance       # run conformance suites and refresh snapshots
just conformance-check # verify conformance snapshots with a release build
just system-tests      # Node-API system tests (after building the Node-API package)
just napi              # install, build and test the Node-API package
just vscode            # install, build and test the VS Code extension
just vscode-server     # build the release server and stage it into the extension
just zed               # test, lint and build the Zed extension
just nvim              # run the Neovim plugin headless tests
just benchmark         # Criterion benchmarks
just benchmark-system  # generated-workspace API and CLI benchmarks
just benchmark-rule value-keyword-case lower # one rule benchmark
just deny              # dependency advisories, licenses and bans
just playground        # local playground dev server
```

From `crates/oxstyle`, a focused unit test can be run with:

```sh
cargo test -q --lib <test-name> -- --exact --nocapture
```

For a partial conformance run that leaves snapshots unchanged:

```sh
cargo run --locked -p oxstyle-conformance -- <rule-filter> -v
```

`just check` is the broad local gate. While iterating, run the checks that cover your change:
formatting after every edit, focused unit tests for the affected module, and conformance for
changed rule or parser behavior.

## Adding or fixing a rule

Stylelint is the reference for rule behavior, options, warning text, positions and fixes. The
plain Stylelint rule docs and test files are usually the best place to start. For the built-in
`stylelint-order`, `stylelint-scss` and `stylelint-less` rules, use the corresponding upstream
repository and its tests.

1. Pick a rule from the Stylelint rule list or an existing rule with a failing case. Check
   `crates/oxstyle/src/rules/` to see whether it is already implemented.
2. Add the rule file in the matching namespace directory: `src/rules/standard/`,
   `src/rules/scss/`, `src/rules/less/` or `src/rules/order/`. Files are named after the rule
   in snake case. Declare the module in that directory's `mod.rs` and re-export it from the
   rules root so `rules::<rule>` paths stay stable.
3. Implement the `CssRule` trait. Parse options once in `from_configuration` into a typed
   struct; invalid options are reported through `rules/validate.rs` with Stylelint's wording,
   not panics at lint time. Use the rule runner's node types to keep dispatch narrow.
4. Use the shared message and fix helpers. A rule is fixable exactly when it is fixable in
   Stylelint, and fixes are span edits applied by `project::fix`.
5. Port every `accept` and `reject` case from the upstream test file first, including options,
   message, `line`, `column`, `endLine`, `endColumn` and fix output. Then add any
   oxstyle-specific edge cases. Tests live in the rule file and use `Tester`.

A typical rule test looks like this:

```rust
#[test]
fn option_cases() {
    let pass = vec!["a { }"];
    let fail = vec![reject("a { /* comment */ }", None, MSG, (1, 3, 1, 18))];
    Tester::new(RuleName::NAME, json!([true, { "ignore": ["comments"] }]), &pass, &fail)
        .test();
}
```

Check the neighbouring rule tests for helpers such as `reject_warnings`, custom syntax setup
and `with_fix(true)`.

Avoid changing behavior only to make a custom test pass. If Stylelint actually does something
different, match Stylelint. Do not use `#[ignore]` to hide a known difference; pin the actual
behavior in a test named `..._differs_from_stylelint_...` and keep the test meaningful.

## Parser and raw-text changes

`oxc_css_parser` is stricter than PostCSS, so `project/pass.rs` retries failed parses with
same-length sanitized rewrites. Keep these rules when touching the parser path or a rule that
reads raw text:

- The original source is the single source of truth. Sanitized copies are input for the
  parser only. Names, selectors, values, disable comments, messages and fixes must come from
  the original text, and spans must still point at the original bytes.
- Some PostCSS-accepted inputs become `UnknownQualifiedRule` or raw prelude tokens rather than
  a `SelectorList`. Rules that need that structure scan the original selector or prelude.
- `KNOWN_PARSE_FAILURES` in `rules/tester.rs` is a shrinking allow-list. Remove stale entries
  when parser retries start accepting an input.
- Preserve warning order, byte lengths and minimal fix edits. Add a regression test for the
  parser case and for the rule output.

## Testing

Tests are co-located with source in `#[cfg(test)] mod tests`. Follow the RED -> GREEN ->
REFACTOR loop: write the failing test first, name it after the behavior, and assert the "must
not report" cases before the violations.

- Use `Tester` for rules, table tests for scanners, and integration tests in `tests/` for
  crate-level behavior.
- Include an assertion message naming the input where it helps debugging.
- Do not add `sleep`, `#[ignore]`, or a new test framework (`mockall`, `rstest`, doctests)
  unless the existing helpers cannot express the case.
- Test comments are English and explain why the case exists.

### Conformance suite

`tasks/conformance` extracts rule tests from pinned checkouts of Stylelint, `stylelint-order`,
`stylelint-scss` and `stylelint-less`, runs them against oxstyle, and compares warnings,
positions, fixes and `EditInfo`. The snapshots live in `tasks/conformance/snapshots/`.

- `just conformance` runs all suites and refreshes snapshots.
- `just conformance-check` runs a release verification without writing snapshots.
- Partial runs with a filter leave snapshots unchanged.
- Never edit conformance snapshots by hand. If a behavior change affects conformance, include
  the updated snapshots in the same commit.
- If a conformance failure comes from the extractor measuring the wrong thing, fix the
  extractor and add a test for that case.

### Node API and system tests

The Node-API package has its own tests in `napi/`:

```sh
cd napi
npm ci --ignore-scripts --no-audit --no-fund
npm run build
npm test
npm run test:types
npm run test:schema
```

Or run all of them from the repository root with `just napi`. After building the Node-API
package, run the cross-package snapshots with `just system-tests` (see
[`system-tests/README.md`](system-tests/README.md)). Formatter snapshots are checked
separately with `tasks/conformance/scripts/formatters.mjs`; do not hand-edit
`formatters.snap`.

## Code style

- Run `just fmt` after edits. Rust code uses the workspace formatting configuration; keep
  comments and commit messages in English.
- Keep `cargo check` warning-free and run `just clippy-strict` before submitting a substantial
  change. No `unsafe`, lock-free tricks or new global state without a profile.
- Prefer returning references or spans over allocations on the per-node hot path. Do not
  compile regexes per node; parse options once at rule construction. Check cheap conditions
  before computing ancestors, source slices or line/column. Declare handled node types for
  narrow dispatch.
- Text scanners work on bytes, never panic on short or hostile input, bound recursion with
  `MAX_NESTING`, skip interpolation as a unit and add new scanners to
  `scanners_survive_every_short_string`.
- Keep the public API small. Prefer `pub(crate)` and delete unused items with their tests.
- Keep edits focused. Avoid unrelated formatting or refactors in the same change, and deliver
  complete files without dead code, commented-out code or unowned `TODO`s.

## Submitting changes

1. Create a branch from `dev` (or the current development branch).
2. Make one coherent change per commit, with tests and snapshot updates included.
3. Run the relevant checks. Before a broad change, run `just check`; for a Node-API change,
   also run `just napi` and `just system-tests`.
4. Open a pull request with a clear description of the problem, the change and the
   verification you ran. If the PR addresses an issue, use `Fixes #123` or `Closes #123` in
   the description.

### Commit messages and PR titles

Use English [Conventional Commits](https://www.conventionalcommits.org/) subjects such as
`fix(selector-no-invalid): ...`, `docs: ...`, `refactor(...): ...` or `feat(...): ...`.
Describe the user-visible effect and mention when a change is a bug fix (closer to Stylelint),
a refactor with no output change, or an intentional behavior change with a pinning test.
Avoid mentioning `oxc` in commit names unless the change is specifically about that dependency.

Pull request titles are checked by `.github/workflows/pr.yml`. The allowed types are `build`,
`chore`, `ci`, `docs`, `feat`, `fix`, `perf`, `refactor`, `release`, `revert`, `style` and
`test`. A scope is optional and may use lowercase letters, digits, `/`, `_` and `-`. Add `!`
before the colon for a breaking change, for example `feat(parser)!: ...`.

Keep pull requests small enough to review: one rule, parser case or component change per PR is
usually better than a batch of unrelated fixes. For architectural changes, open an issue before
opening the pull request.

### CI checks

Pull requests run the GitHub Actions checks defined in `.github/workflows/ci.yml`. The Rust job
checks version consistency, formatting, clippy, tests, docs and `cargo package`. Other jobs
verify conformance snapshots, run the hygiene checks (`cargo-shear` and `typos`), and build and
test the Node-API package, system tests and CLI on the native matrix. Matching jobs run when a
pull request touches the relevant paths. The separate `.github/workflows/security.yml` workflow
checks workflow scripts, workflow security and dependency policy.

### Before submitting checklist

- [ ] Formatting passes (`just fmt` and `cargo fmt --all --check`)
- [ ] Relevant unit tests pass
- [ ] `cargo check` and relevant clippy checks are clean
- [ ] Conformance snapshots are updated or verified when behavior changes
- [ ] Node-API tests, type tests and schema check pass when `napi/` changes
- [ ] System tests pass when the Node-API surface changes
- [ ] A changeset is added for user-visible changes (see [Versioning and releases](#versioning-and-releases))
- [ ] The pull request description explains the change and links an issue if one exists

## Versioning and releases

Versions, `napi/CHANGELOG.md` and release notes are managed with
[Changesets](https://github.com/changesets/changesets) in `napi/`. The workspace version in
`Cargo.toml`, the npm package version in `napi/package.json` and the editor extension versions
must all stay equal; `just check` runs `check-versions` to catch mismatches. The extension
changelogs under `editors/` are generated from `napi/CHANGELOG.md` during the release flow and
must not be edited by hand.

### Adding a changeset

Add a changeset for changes that affect users: rule behavior, CLI output, configuration,
Node API, public Rust API, performance fixes or packaging. Documentation, test-only and CI-only
changes normally do not need one.

From the repository root:

```sh
cd napi
npx changeset
```

Choose `oxstyle`, pick the semver bump (`patch`, `minor` or `major`) and write a short
user-facing summary in English. Commit the generated markdown file under `napi/.changeset/`
with the pull request. The summary becomes the changelog entry and GitHub release notes.

Do not edit the version in `Cargo.toml`, `Cargo.lock` or `napi/package.json` by hand. The release
tooling updates them together from `napi/package.json`.

### Release flow

A push to `dev` or `main` runs the Changesets action and creates or updates the `ci: release`
pull request when unreleased changesets exist. That pull request runs the npm `version` script:

```sh
changeset version && node ../.github/scripts/sync-cargo-version.mjs
```

The version script updates `napi/package.json`, `napi/package-lock.json` and
`napi/CHANGELOG.md`, then writes the same version into the Cargo workspace and lockfile, the
VS Code extension manifests, the Zed extension manifests and its lockfile. It also regenerates
`editors/vscode/CHANGELOG.md`, `editors/zed/CHANGELOG.md` and `editors/nvim/CHANGELOG.md` from
`napi/CHANGELOG.md` so the extension changelogs stay generated rather than hand-maintained.

Merging the release pull request runs `.github/workflows/release.yml`. It checks the
repository, builds and tests all targets, packs and smoke-tests the npm packages, attests the
standalone CLI archives, publishes the npm packages and the `oxstyle` crate through trusted
publishing, verifies the published npm package, and creates the `v<version>` GitHub release
with CLI archives, the Neovim plugin archive (`oxstyle-nvim-v<version>.tar.gz`) and
`SHA256SUMS`. The other workspace crates have `publish = false`; only `oxstyle` is published to
crates.io.

After the GitHub release is created, `release.yml` calls the reusable
`.github/workflows/publish-vscode.yml` workflow. It packages platform-specific VSIX files from
the release CLI archives and publishes them in two independent jobs:

- **VS Code Marketplace** uses the `vscode-marketplace` environment and GitHub OIDC trusted
  publishing (`vsce publish --oidc`).
- **Open VSX** uses the `open-vsx` environment and GitHub OIDC trusted publishing
  (`ovsx publish --trusted-publishing`).

Configure a publisher named `oxstyle` in both registries and register this repository/workflow as
a trusted publisher for the extension before publishing VS Code extension releases. The jobs
request `id-token: write`; no PAT secrets are required. The workflow can also be run manually from
the Actions tab for an existing `v<version>` GitHub release with `publish: false` to build VSIX
artifacts without publishing, or with `publish: true` to retry publishing. Republishing skips
targets that already contain the version.

Creating the release pull request requires the repository setting "Allow GitHub Actions to
create and approve pull requests" to be enabled.

### Prereleases

Prereleases use Changesets pre mode. Enter a prerelease from `napi/`, commit the generated
`napi/.changeset/pre.json` through a pull request, and exit pre mode before the final release:

```sh
cd napi
npx changeset pre enter beta
npx changeset pre exit
```

While pre mode is active, versions look like `0.2.0-beta.0`. They are published to npm under
the `next` tag, to crates.io as prereleases, and as GitHub prereleases.

Maintainers can also start the release workflow manually. A manual run is a dry-run by default
(`dry-run: true`); set it to `false` to publish or retry a release. Pushing a tag matching
`v<version>` also releases that version.

## Using AI

AI tools can help with code, tests and documentation, but the contributor remains responsible
for the result. Disclose AI assistance in issues and pull requests, including the tool or model
when known. Review every generated line, run the relevant checks, and make sure you understand
the change before submitting it. Unreviewed or low-quality submissions may be closed.

## Questions

Use [GitHub Issues](https://github.com/outslept/oxstyle/issues) for bug reports, feature
discussions and questions about the codebase. Including a minimal reproduction and the
Stylelint behavior you expect usually gets a faster answer.

## License

By contributing to oxstyle, you agree that your contributions are licensed under the
[MIT License](LICENSE.md).
