import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import { mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from 'node:fs'
import { createRequire } from 'node:module'
import { tmpdir } from 'node:os'
import { dirname, join } from 'node:path'
import { test } from 'node:test'
import stylelint, { lint } from 'oxstyle'

const config = { rules: { 'color-hex-length': 'short' } }
const code = 'a { color: #FFFFFF; }'

test('loads from ESM and CommonJS', async () => {
  assert.equal(createRequire(import.meta.url)('oxstyle').lint, lint)
  assert.equal(stylelint.lint, lint)
  const result = await lint({ code: 'a {}', config: { rules: { 'block-no-empty': true } } })
  assert.equal(result.errored, true)
  assert.equal(result.results[0].warnings[0].rule, 'block-no-empty')
  assert.equal(
    result.ruleMetadata['block-no-empty'].url,
    'https://stylelint.io/user-guide/rules/block-no-empty/',
  )
})

test('reports diagnostics, edit info, and fixes CSS in memory', async () => {
  const linted = await lint({ code, config })
  assert.equal(linted.errored, true)
  assert.equal(linted.code, undefined)
  assert.deepEqual(linted.results, [{
    source: '<input css 1>',
    deprecations: [],
    invalidOptionWarnings: [],
    parseErrors: [],
    errored: true,
    warnings: [{
      line: 1,
      column: 12,
      endLine: 1,
      endColumn: 19,
      rule: 'color-hex-length',
      severity: 'error',
      text: 'Expected "#FFFFFF" to be "#FFF" (color-hex-length)',
    }],
  }])

  const withEditInfo = await lint({ code, config, computeEditInfo: true })
  assert.deepEqual(withEditInfo.results[0].warnings[0].fix, {
    range: [15, 18],
    text: '',
  })

  const fixed = await lint({ code, config, fix: true })
  assert.equal(fixed.errored, false)
  assert.equal(fixed.code, 'a { color: #FFF; }')
  assert.equal(fixed.results[0].autofixed, true)
  assert.deepEqual(fixed.results[0].warnings, [])
})

test('keeps the BOM and non-ASCII text when fixing', async () => {
  const source = '\uFEFF.≡ƒÿÇ { color: /* µùÑµ£¼Φ¬₧ */ #FFFFFF; }'
  const result = await lint({ code: source, config, fix: 'lax' })
  assert.equal(result.code, source.replace('#FFFFFF', '#FFF'))
})

test('uses codeFilename and customSyntax for syntax and rule overrides', async () => {
  const source = '// stylelint-disable-next-line color-hex-length\n' + code
  const disabled = await lint({ code: source, codeFilename: 'src/style.scss', config })
  assert.deepEqual(disabled.results[0].warnings, [])

  const sass = await lint({
    code: 'a\n  color: #FFFFFF',
    customSyntax: 'postcss-sass',
    config,
  })
  assert.equal(sass.results[0].warnings[0].rule, 'color-hex-length')

  const overridden = await lint({
    code,
    codeFilename: 'src/style.css',
    config: { ...config, overrides: [{ files: 'src/*.css', rules: { 'color-hex-length': null } }] },
  })
  assert.deepEqual(overridden.results[0].warnings, [])
})

test('reports syntax errors, invalidOptionWarnings, and rejects bad options', async () => {
  const syntaxErr = await lint({ code: ', a {}', config })
  assert.equal(syntaxErr.errored, true)
  assert.equal(syntaxErr.results[0].warnings[0].rule, 'CssSyntaxError')
  assert.equal(syntaxErr.results[0].errored, true)

  const badRule = await lint({ code, config: { rules: { 'not-a-rule': true } } })
  assert.equal(badRule.errored, true)
  assert.equal(badRule.results[0].errored, true)
  assert.match(badRule.results[0].invalidOptionWarnings[0].text, /Unknown rule/)

  const unvalidated = await lint({
    code,
    validate: false,
    config: { rules: { 'not-a-rule': true } },
  })
  assert.deepEqual(unvalidated.results[0].invalidOptionWarnings, [])

  await assert.rejects(() => lint({ code, config: [] }), /config must be an object/)
  await assert.rejects(() => lint({ code, customSyntax: 'html' }), /Unsupported customSyntax/)
  await assert.rejects(() => lint({}), /files.*code/)
  await assert.rejects(() => lint({ code, files: '*.css' }), /Cannot use both/)
})

test('maps typed errors to node error codes', async (t) => {
  await assert.rejects(
    () => lint({ code, customSyntax: 'html' }),
    (error) => error.code === 'InvalidArg' && /Unsupported customSyntax/.test(error.message),
  )
  await assert.rejects(
    () => lint({ code, config: [] }),
    (error) => error.code === 'InvalidArg' && /config must be an object/.test(error.message),
  )
  const cwd = realpathSync(mkdtempSync(join(tmpdir(), 'oxstyle-errors-')))
  t.after(() => rmSync(cwd, { recursive: true, force: true }))
  await assert.rejects(
    () => lint({ cwd, files: 'missing/**/*.css' }),
    (error) => error.code === 'GenericFailure' && /No files matching/.test(error.message),
  )
})

const cliPath = join(dirname(createRequire(import.meta.url).resolve('oxstyle')), 'cli.cjs')

function cliProject(t, files) {
  const cwd = realpathSync(mkdtempSync(join(tmpdir(), 'oxstyle-cli-')))
  t.after(() => rmSync(cwd, { recursive: true, force: true }))
  for (const [name, contents] of Object.entries(files)) {
    const path = join(cwd, name)
    mkdirSync(dirname(path), { recursive: true })
    writeFileSync(path, contents)
  }
  return {
    cwd,
    read: (name) => readFileSync(join(cwd, name), 'utf8'),
    run(args = [], input) {
      const child = spawnSync(process.execPath, [cliPath, ...args], { cwd, input, encoding: 'utf8', timeout: 10_000 })
      assert.ifError(child.error)
      return child
    },
  }
}

test('lints files on disk with globs, formatters, and maxWarnings', async (t) => {
  const project = cliProject(t, {
    '.stylelintrc.json': JSON.stringify({
      rules: { 'color-hex-length': ['short', { severity: 'warning' }] },
    }),
    'a.css': code,
    'b.css': 'a { color: #fff; }',
  })

  const res = await lint({
    cwd: project.cwd,
    files: '*.css',
    maxWarnings: 0,
    formatter: 'json',
  })
  // Like Stylelint, maxWarningsExceeded does not make the lint result errored.
  assert.equal(res.errored, false)
  assert.deepEqual(res.maxWarningsExceeded, { maxWarnings: 0, foundWarnings: 1 })
  assert.equal(JSON.parse(res.report).length, 2)

  const fixed = await lint({
    cwd: project.cwd,
    files: ['a.css'],
    fix: true,
  })
  assert.equal(fixed.results[0].autofixed, true)
  assert.equal(project.read('a.css'), 'a { color: #FFF; }')
})

test('CLI expands quoted globs, subtracts exclusions, and finds the nearest JSON config', (t) => {
  const project = cliProject(t, {
    '.stylelintrc.json': JSON.stringify(config),
    '.stylelintignore': 'vendor/\n',
    '.hidden/style.css': code,
    'node_modules/dep/style.css': code,
    'docker/style.css': code,
    'vendor/style.css': code,
    'top.css': code,
    'src/.stylelintrc.json': JSON.stringify({ rules: { 'color-hex-length': 'long' } }),
    'src/style.scss': code,
    'src/style.sass': 'a\n  color: #FFFFFF\n',
  })
  const result = project.run(['top.css', '**/*.{css,scss,sass}', '!**/docker/**', 'docker/style.css', '-f', 'json'])
  assert.equal(result.status, 2, result.stderr)
  assert.equal(result.stdout, '')
  const reports = JSON.parse(result.stderr)
  assert.deepEqual(reports.map(({ source }) => source), ['.hidden/style.css', 'src/style.sass', 'src/style.scss', 'top.css'].map((name) => join(project.cwd, name)))
  assert.deepEqual(reports.map(({ errored }) => errored), [true, false, false, true])
  const top = project.run(['*.css', '--formatter=json'])
  assert.deepEqual(JSON.parse(top.stderr).map(({ source }) => source), [join(project.cwd, 'top.css')])
})

test('CLI fixes files in place and can save the stderr report', (t) => {
  const project = cliProject(t, {
    'explicit.json': JSON.stringify({ ...config, ignoreFiles: ['ignored.css'] }),
    '.stylelintrc.json': JSON.stringify({ rules: {} }),
    'style.css': code,
    'ignored.css': code,
  })
  const result = project.run(['*.css', '--config', 'explicit.json', '--fix', '-f', 'json', '--output-file', 'report.json'])
  assert.equal(result.status, 0, result.stderr)
  assert.equal(result.stdout, '')
  assert.equal(project.read('style.css'), 'a { color: #FFF; }')
  assert.equal(project.read('ignored.css'), code)
  assert.equal(project.read('report.json'), result.stderr)
  const [ignored, fixed] = JSON.parse(result.stderr)
  assert.equal(ignored.ignored, true)
  assert.equal(fixed.autofixed, true)
})

test('CLI reads piped CSS and keeps fixed code separate from reports', (t) => {
  const project = cliProject(t, {
    'src/.stylelintrc.json': JSON.stringify(config),
  })
  const args = ['--stdin-filename', 'src/virtual.scss', '--fix', '-f', 'json']
  const result = project.run(args, `// comment\n${code}`)
  assert.equal(result.status, 0, result.stderr)
  assert.equal(result.stdout, '// comment\na { color: #FFF; }')
  const [report] = JSON.parse(result.stderr)
  assert.equal(report.source, join(project.cwd, 'src/virtual.scss'))
  assert.deepEqual(report.warnings, [])
  const empty = project.run([...args, '--stdin'], '')
  assert.equal(empty.status, 0, empty.stderr)
  assert.equal(empty.stdout, '')
  const invalid = project.run(args, ', a {}')
  assert.equal(invalid.status, 2, invalid.stderr)
  assert.equal(invalid.stdout, ', a {}')
  assert.equal(JSON.parse(invalid.stderr)[0].warnings[0].rule, 'CssSyntaxError')
})

test('CLI distinguishes usage, config, and lint failures', (t) => {
  const project = cliProject(t, {
    'style.css': code,
    'invalid.json': '{',
    'src/style.css': code,
    'src/stylelint.config.mjs': 'export default {}',
    '.stylelintrc.json': JSON.stringify({ ...config, defaultSeverity: 'warning' }),
  })
  assert.equal(project.run(['absent/**/*.css']).status, 1)
  const empty = project.run(['absent/**/*.css', '--allow-empty-input', '-f', 'json'])
  assert.equal(empty.status, 0, empty.stderr)
  assert.deepEqual(JSON.parse(empty.stderr), [])
  assert.equal(project.run(['--wrong-option']).status, 64)
  assert.equal(project.run(['style.css', '--config', 'invalid.json']).status, 78)
  const unsupported = project.run(['src/style.css'])
  assert.equal(unsupported.status, 78)
  assert.match(unsupported.stderr, /use JSON/)
  const budget = project.run(['style.css', '--max-warnings', '0'])
  assert.equal(budget.status, 2)
  assert.match(budget.stderr, /Max warnings exceeded/)
  const quiet = project.run(['style.css', '--quiet'])
  assert.equal(quiet.status, 0, quiet.stderr)
  assert.equal(quiet.stderr, '')
})
