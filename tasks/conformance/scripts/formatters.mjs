// Records `snapshots/formatters.snap`: what the real formatters of Stylelint print for
// fixed inputs. The tests of `crates/oxstyle_report/src/format.rs` compare the Rust formatters
// with it.
//
//   node tasks/conformance/scripts/formatters.mjs
//
// Reads the pinned clone in `tasks/conformance/repos/stylelint` and writes
// `tasks/conformance/snapshots/formatters.snap`.
//
// It needs no dependencies and no `npm ci`: the formatters import only `node:` modules and
// relative files. Every variant runs in its own process with a minimal environment, so the
// result does not depend on the shell it was generated in. A platform other than the host's
// is simulated by overriding `process.platform`; `node:path` keeps the behaviour of the host.
import { execFileSync } from 'node:child_process';
import { readFileSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { pathToFileURL } from 'node:url';

const scriptDir = import.meta.dirname;
const conformanceDir = path.resolve(scriptDir, '..');
const stylelintRoot = path.join(conformanceDir, 'repos/stylelint');
const snapshotPath = path.join(conformanceDir, 'snapshots/formatters.snap');
const worker = process.argv[2] === 'worker';
const variantArg = worker ? process.argv[3] : null;
const CWD = '/work';
const log = (...parts) => process.stdout.write(`${parts.join(' ')}\n`);

const warn = (line, column, rule, severity, text, url) => ({
  line,
  column,
  endLine: line,
  endColumn: column + 1,
  rule,
  severity,
  text,
  ...(url ? { url } : {}),
});

const res = (source, warnings, extra = {}) => {
  const invalid = extra.invalidOptionWarnings ?? [];
  const parseErrors = extra.parseErrors ?? [];

  return {
    source,
    deprecations: extra.deprecations ?? [],
    invalidOptionWarnings: invalid,
    parseErrors,
    errored:
      extra.errored ??
      (invalid.length > 0 ||
        parseErrors.length > 0 ||
        warnings.some((w) => w.severity === 'error')),
    warnings,
    ...(extra.ignored ? { ignored: true } : {}),
    ...(extra.autofixed ? { autofixed: true } : {}),
  };
};

const meta = (...entries) =>
  Object.fromEntries(
    entries.map((entry) => {
      const [name, extra] = typeof entry === 'string' ? [entry, {}] : entry;

      return [name, { url: `https://stylelint.io/user-guide/rules/${name}/`, ...extra }];
    }),
  );

const long =
  'Expected "' + 'very-long-value '.repeat(12) + '" to be shorter (declaration-property-value-no-unknown)';

const hex = (n) => `Unexpected invalid hex color "#${n}" (color-no-invalid-hex)`;
const empty = 'Unexpected empty block (block-no-empty)';

const cases = [
  { name: 'empty', results: [], ruleMetadata: {} },
  {
    name: 'one-error',
    results: [res('/work/a.css', [warn(1, 1, 'color-no-invalid-hex', 'error', hex('00'))])],
    ruleMetadata: meta('color-no-invalid-hex'),
  },
  {
    name: 'mixed-unsorted',
    results: [
      res('/work/src/a.css', [
        warn(3, 5, 'block-no-empty', 'warning', empty),
        warn(1, 2, 'color-no-invalid-hex', 'error', hex('0')),
        warn(1, 1, 'indentation', 'warning', 'Expected indentation of 2 spaces (indentation)'),
      ]),
      res('/work/src/b.css', []),
    ],
    ruleMetadata: meta('block-no-empty', 'color-no-invalid-hex', 'indentation'),
  },
  {
    name: 'positionless',
    results: [
      res('/work/a.css', [
        warn(2, 3, 'block-no-empty', 'error', empty),
        warn(0, 0, 'CssSyntaxError', 'error', 'Unknown word (CssSyntaxError)'),
      ]),
    ],
    ruleMetadata: meta('block-no-empty'),
  },
  {
    name: 'long-text',
    results: [res('/work/a.css', [warn(4, 9, 'declaration-property-value-no-unknown', 'error', long)])],
    ruleMetadata: meta('declaration-property-value-no-unknown'),
  },
  {
    name: 'unicode',
    results: [
      res('/work/µùÑµ£¼Φ¬₧.css', [
        warn(1, 1, 'color-no-invalid-hex', 'error', 'τäíσè╣πü¬Φë▓ "#00" ≡ƒÿÇ (color-no-invalid-hex)'),
        warn(2, 10, 'block-no-empty', 'warning', empty),
      ]),
    ],
    ruleMetadata: meta('color-no-invalid-hex', 'block-no-empty'),
  },
  {
    name: 'ignored-and-autofixed',
    results: [
      res('/work/ignored.css', [], { ignored: true }),
      res('/work/fixed.css', [], { autofixed: true }),
      res('/work/clean.css', []),
    ],
    ruleMetadata: {},
  },
  {
    name: 'many-rules',
    results: [
      res('/work/a.css', [
        warn(1, 1, 'color-no-invalid-hex', 'error', hex('0')),
        warn(2, 1, 'color-no-invalid-hex', 'error', hex('1')),
        warn(3, 1, 'color-no-invalid-hex', 'error', hex('2')),
        warn(4, 1, 'block-no-empty', 'warning', empty),
      ]),
      res('/work/b.css', [warn(1, 1, 'block-no-empty', 'warning', empty)]),
    ],
    ruleMetadata: meta('color-no-invalid-hex', 'block-no-empty'),
  },
  {
    name: 'fixable-and-deprecated-metadata',
    results: [
      res('/work/a.css', [
        warn(
          1,
          1,
          'color-hex-length',
          'error',
          'Expected "#FFFFFF" to be "#fff" (color-hex-length)',
        ),
        warn(2, 1, 'legacy-rule', 'warning', 'Unexpected legacy thing (legacy-rule)'),
      ]),
    ],
    ruleMetadata: meta(
      ['color-hex-length', { fixable: true, deprecated: true }],
      ['legacy-rule', { fixable: 1 }],
    ),
  },
  {
    name: 'missing-source',
    results: [res(undefined, [warn(1, 1, 'block-no-empty', 'error', empty)])],
    ruleMetadata: meta('block-no-empty'),
  },
  {
    name: 'parse-errors',
    results: [
      res('/work/a.css', [], {
        parseErrors: [{ stylelintType: 'CssSyntaxError', text: 'Unknown word' }],
      }),
    ],
    ruleMetadata: {},
  },
  {
    name: 'minimal-warning',
    results: [
      {
        source: '/work/a.css',
        deprecations: [],
        invalidOptionWarnings: [],
        parseErrors: [],
        errored: true,
        warnings: [{ text: 'Anonymous warning' }],
      },
    ],
    ruleMetadata: {},
  },
  {
    name: 'duplicate-diagnostics',
    results: [
      res('/work/a.css', [warn(1, 1, 'block-no-empty', 'error', empty)], {
        deprecations: [{ text: 'Deprecated x', reference: '' }],
        invalidOptionWarnings: [{ text: 'Invalid option x' }],
      }),
      res('/work/b.css', [warn(1, 1, 'block-no-empty', 'error', empty)], {
        deprecations: [{ text: 'Deprecated x', reference: 'https://stylelint.io/x' }],
        invalidOptionWarnings: [{ text: 'Invalid option x' }],
      }),
    ],
    ruleMetadata: meta('block-no-empty'),
  },
  {
    name: 'warning-with-fix',
    results: [
      res('/work/a.css', [
        {
          line: 1,
          column: 1,
          endLine: 1,
          endColumn: 8,
          fix: { range: [0, 7], text: '#fff' },
          rule: 'color-hex-length',
          severity: 'error',
          text: 'Expected "#ffffff" to be "#fff" (color-hex-length)',
        },
      ]),
    ],
    ruleMetadata: meta('color-hex-length'),
  },
  {
    name: 'ignored-with-warning',
    results: [
      res('/work/ignored.css', [warn(1, 1, 'block-no-empty', 'error', empty)], {
        ignored: true,
      }),
    ],
    ruleMetadata: meta('block-no-empty'),
  },
  {
    name: 'fatal-severity',
    results: [
      res('/work/a.css', [
        warn(1, 1, 'block-no-empty', 'fatal', 'Unexpected fatal severity (block-no-empty)'),
      ]),
    ],
    ruleMetadata: meta('block-no-empty'),
  },
  {
    name: 'deprecations-and-invalid-options',
    results: [
      res('/work/a.css', [warn(1, 1, 'block-no-empty', 'error', empty)], {
        deprecations: [
          { text: 'Deprecated rule "x"', reference: 'https://stylelint.io/x' },
          { text: 'Deprecated without a link' },
        ],
        invalidOptionWarnings: [{ text: 'Invalid option "foo" for rule "bar"' }],
      }),
    ],
    ruleMetadata: meta('block-no-empty'),
  },
  {
    name: 'custom-url',
    results: [
      res('/work/a.css', [
        warn(1, 1, 'color-no-invalid-hex', 'error', hex('00'), 'https://example.com/hex'),
        warn(2, 1, 'block-no-empty', 'warning', empty),
        warn(3, 1, 'indentation', 'warning', 'Expected indentation of 2 spaces (indentation)', 'https://example.com/indent?a=1&b="2"'),
      ]),
      res('/work/b.css', [warn(1, 1, 'block-no-empty', 'error', empty, 'https://example.com/empty')]),
    ],
    ruleMetadata: meta('color-no-invalid-hex', 'block-no-empty', 'indentation'),
  },
  {
    name: 'stdin-label',
    results: [res('<input css 1>', [warn(1, 1, 'block-no-empty', 'error', empty)])],
    ruleMetadata: meta('block-no-empty'),
  },
];

const variants = [
  { platform: 'win32', env: {} },
  { platform: 'win32', env: { WT_SESSION: '1' } },
  { platform: 'win32', env: { FORCE_COLOR: '1', WT_SESSION: '1' } },
  { platform: 'linux', env: {} },
  { platform: 'linux', env: { TERM: 'linux' } },
  { platform: 'linux', env: { FORCE_COLOR: '1' } },
];

if (worker) {
  const variant = JSON.parse(variantArg);

  if (variant.platform !== process.platform) {
    Object.defineProperty(process, 'platform', { value: variant.platform });
  }

  const formatters = (
    await import(pathToFileURL(path.join(stylelintRoot, 'lib/formatters/index.mjs')).href)
  ).default;

  const outputs = [];

  for (const c of cases) {
    for (const name of Object.keys(formatters)) {
      const format = await formatters[name];
      const results = structuredClone(c.results);

      const returnValue = {
        cwd: CWD,
        errored: results.some((r) => r.errored),
        results,
        report: '',
        code: undefined,
        ruleMetadata: structuredClone(c.ruleMetadata),
      };

      let expected = null;
      let thrown = null;

      try {
        expected = await format(results, returnValue);
      } catch (error) {
        thrown = String(error && error.message);
      }

      outputs.push({ case: c.name, formatter: name, expected, ...(thrown === null ? {} : { thrown }) });
    }
  }

  process.stdout.write(JSON.stringify(outputs));
} else {
  const base = {};

  for (const key of ['SystemRoot', 'windir']) {
    if (process.env[key] !== undefined) {base[key] = process.env[key];}
  }

  const outputs = [];

  for (const variant of variants) {
    const stdout = execFileSync(
      process.execPath,
      [process.argv[1], 'worker', JSON.stringify(variant)],
      { env: { ...base, ...variant.env }, encoding: 'utf8', maxBuffer: 1 << 26 },
    );

    for (const o of JSON.parse(stdout)) {outputs.push({ ...o, variant });}
  }

  const stylelint = JSON.parse(readFileSync(path.join(stylelintRoot, 'package.json'), 'utf8')).version;
  const doc = { stylelint, node: process.version, cwd: CWD, variants, cases, outputs };
  writeFileSync(snapshotPath, JSON.stringify(doc, null, 1) + '\n');
  const thrown = outputs.filter((o) => o.thrown);
  log('stylelint', stylelint, 'node', process.version, 'host', process.platform);
  log('cases', cases.length, 'variants', variants.length, 'outputs', outputs.length, 'thrown', thrown.length);

  for (const o of thrown) {
    log('THROWN', o.case, o.formatter, JSON.stringify(o.variant), o.thrown);
  }
}
