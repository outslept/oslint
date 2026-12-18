#!/usr/bin/env node
// Extract the Changesets changelog section for a version as GitHub release notes.
//
// Usage: node .github/scripts/changelog-notes.mjs <version> <output-file>

import { readFileSync, writeFileSync } from 'node:fs'
import { fileURLToPath } from 'node:url'
import process from 'node:process'

const [version, output] = process.argv.slice(2)
if (!version || !output) {
  console.error('usage: changelog-notes.mjs <version> <output-file>')
  process.exit(2)
}

const root = fileURLToPath(new URL('../..', import.meta.url))
const lines = readFileSync(`${root}/napi/CHANGELOG.md`, 'utf8').split(/\r?\n/)
const heading = lines.findIndex((line) => line.trim() === `## ${version}`)

let body = ''
if (heading !== -1) {
  let end = heading + 1
  while (end < lines.length && !/^##\s/.test(lines[end])) end += 1
  body = lines.slice(heading + 1, end).join('\n').trim()
} else {
  console.warn(`napi/CHANGELOG.md has no section for ${version}; using a stub release note`)
}

const notes = [`# oxstyle v${version}`, '', body || 'No release notes.', ''].join('\n')
writeFileSync(output, notes)
