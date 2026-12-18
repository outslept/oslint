# System tests

Real-world Stylelint-compatible scenarios for the Node API (`napi/src-js/index.js`). Each
test asserts the normalized public result against a `node:test` snapshot.

Run from the repository root after building the Node-API package (`just napi` or
`npm --prefix napi run build`):

```shell
just system-tests
node --test "system-tests/**/*.test.*js"
```

The `cwd` field in snapshots is relative to the process working directory, so the
tests must run from the repository root.

Update a snapshot after an intentional output change:

```shell
node --test --test-update-snapshots system-tests/001/fs.test.mjs
```

## Cases

| Case | Scenario | Status |
| --- | --- | --- |
| 001 | valid sanitize.css with the full config | fs and no-fs snapshots |
| 002 | invalid Bootstrap buttons SCSS | fs and no-fs snapshots; passes the built-in `postcss-scss` name because JavaScript syntax modules are D2 |
| 003 | Zen Garden CSS with standard config and `fix: true` | fs and no-fs snapshots, including fixed `code` |
| 004 | needless-disable reporting on and off | fs and no-fs snapshots |
| 005 | CommonJS config | D1 deviation: the `.cjs` config is rejected before linting |
| 006 | Yarn PnP templates | D1 deviation: the `.mjs` config is rejected; the package-resolution runner is not ported because oxstyle distributes native bindings as separate platform packages |
| 007 | TypeScript config | D1 deviation: the `.ts` config is rejected before linting |

Cases 005-007 keep their fixtures and pin the D1 behavior in tests whose names
contain `differs_from_stylelint`.
