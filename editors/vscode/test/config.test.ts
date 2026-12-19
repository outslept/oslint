import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import path from 'node:path'
import process from 'node:process'
import { test } from 'node:test'

import {
  COMMAND_CLEAR_ALL_PROBLEMS,
  COMMAND_EXECUTE_AUTOFIX,
  COMMAND_LINT_ALL_FILES,
  COMMAND_LINT_WORKSPACE_FOLDER,
  COMMAND_RESTART,
  COMMAND_SHOW_OUTPUT,
  WATCH_PATTERNS,
  documentSelector,
  languageSelector,
  statusSeverity,
} from '../src/config.ts'

test('contributes only oxstyle settings, commands and problem matchers', () => {
  const pkg = JSON.parse(
    readFileSync(path.join(process.cwd(), 'package.json'), 'utf8'),
  ) as {
    contributes: {
      configuration: { properties: Record<string, { type?: unknown; default?: unknown }> }
      commands: Array<{ command: string }>
      languages: Array<{ id: string; filenames: string[] }>
      problemPatterns: Array<{ name: string }>
      problemMatchers: Array<{ name: string; owner: string; source: string; pattern: string }>
    }
  }
  const properties = Object.keys(pkg.contributes.configuration.properties)
  assert.ok(properties.length > 0)
  for (const key of properties) assert.match(key, /^oxstyle\./)
  assert.equal(pkg.contributes.configuration.properties['oxstyle.serverPath']?.type, 'string')
  assert.equal(pkg.contributes.configuration.properties['oxstyle.serverPath']?.default, '')

  for (const command of pkg.contributes.commands) {
    assert.match(command.command, /^oxstyle\./)
  }
  for (const pattern of pkg.contributes.problemPatterns) {
    assert.match(pattern.name, /^oxstyle-/)
  }
  for (const matcher of pkg.contributes.problemMatchers) {
    assert.match(matcher.name, /^oxstyle-/)
    assert.equal(matcher.owner, 'oxstyle')
    assert.equal(matcher.source, 'oxstyle')
    assert.match(matcher.pattern, /^\$oxstyle-/)
  }
  const ignoreLanguage = pkg.contributes.languages.find((language) => language.id === 'ignore')
  assert.ok(ignoreLanguage?.filenames.includes('.oxstyleignore'))
  assert.ok(ignoreLanguage?.filenames.includes('.stylelintignore'))
})

test('defines oxstyle command ids and watched files', () => {
  for (const command of [
    COMMAND_EXECUTE_AUTOFIX,
    COMMAND_LINT_ALL_FILES,
    COMMAND_LINT_WORKSPACE_FOLDER,
    COMMAND_CLEAR_ALL_PROBLEMS,
    COMMAND_RESTART,
    COMMAND_SHOW_OUTPUT,
  ]) {
    assert.match(command, /^oxstyle\./)
  }
  assert.ok(WATCH_PATTERNS.some((pattern) => pattern.includes('.oxstylerc')))
  assert.ok(WATCH_PATTERNS.some((pattern) => pattern.includes('oxstyle.config')))
  assert.ok(WATCH_PATTERNS.some((pattern) => pattern.includes('.oxstyleignore')))
  assert.ok(WATCH_PATTERNS.some((pattern) => pattern.includes('.stylelintrc')))
  assert.ok(WATCH_PATTERNS.some((pattern) => pattern.includes('.stylelintignore')))
  assert.ok(WATCH_PATTERNS.some((pattern) => pattern.includes('package.json')))
})

test('builds document and language selectors', () => {
  assert.deepEqual(documentSelector(), [{ scheme: 'file' }, { scheme: 'untitled' }])
  assert.deepEqual(languageSelector(undefined), [{ language: 'css' }, { language: 'postcss' }])
  assert.deepEqual(languageSelector(['scss', '', 3]), [{ language: 'scss' }])
})

test('maps server status states to language status severities', () => {
  const severity = { Error: 2, Warning: 1, Information: 0 }
  assert.equal(statusSeverity(3, severity), 2)
  assert.equal(statusSeverity(2, severity), 1)
  assert.equal(statusSeverity(1, severity), 0)
})
