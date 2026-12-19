#!/usr/bin/env node
// Keep every release-tracked version and generated changelog in sync with napi/package.json.
//
// Run after `changeset version`: changesets updates napi/package.json and
// napi/CHANGELOG.md; this script propagates the version to the Cargo workspace,
// napi/package-lock.json, the VS Code extension and the Zed extension, and
// regenerates both extension CHANGELOG.md files from napi/CHANGELOG.md.
//
// Pass --check to verify the files are already in sync without writing them.

import { execFileSync } from 'node:child_process'
import { readFileSync, writeFileSync } from 'node:fs'
import { fileURLToPath } from 'node:url'
import process from 'node:process'

const check = process.argv.includes('--check')
const root = fileURLToPath(new URL('../..', import.meta.url))
const napiDir = `${root}/napi`

const pkg = JSON.parse(readFileSync(`${napiDir}/package.json`, 'utf8'))
const version = pkg.version
if (typeof version !== 'string' || version.length === 0) {
  console.error('napi/package.json has no version')
  process.exit(1)
}

function newlineOf(text) {
  return text.includes('\r\n') ? '\r\n' : '\n'
}

function updateCargoWorkspaceVersion(text) {
  const newline = newlineOf(text)
  let section = ''
  let updated = false
  const output = text
    .split(/\r?\n/)
    .map((line) => {
      const trimmed = line.trim()
      if (trimmed.startsWith('[') && trimmed.endsWith(']')) {
        section = trimmed
        return line
      }
      if (section === '[workspace.package]' && /^version\s*=/.test(trimmed)) {
        updated = true
        return line.replace(/(version\s*=\s*")[^"]*(")/, `$1${version}$2`)
      }
      if (
        section === '[workspace.dependencies]' &&
        /^\w+\s*=\s*\{.*\bpath\s*=.*\bversion\s*=/.test(trimmed)
      ) {
        return line.replace(/(version\s*=\s*")[^"]*(")/, `$1${version}$2`)
      }
      return line
    })
    .join(newline)
  if (!updated) {
    console.error('Cargo.toml has no version in [workspace.package]')
    process.exit(1)
  }
  return output
}

function updateVersionInSection(text, sectionName) {
  const newline = newlineOf(text)
  let section = ''
  let updated = false
  const output = text
    .split(/\r?\n/)
    .map((line) => {
      const trimmed = line.trim()
      if (trimmed.startsWith('[') && trimmed.endsWith(']')) {
        section = trimmed
        return line
      }
      if (section === sectionName && /^version\s*=/.test(trimmed)) {
        updated = true
        return line.replace(/(version\s*=\s*")[^"]*(")/, `$1${version}$2`)
      }
      return line
    })
    .join(newline)
  if (!updated) {
    console.error(`TOML file has no version in ${sectionName}`)
    process.exit(1)
  }
  return output
}

function updateTopLevelTomlVersion(text) {
  const newline = newlineOf(text)
  let inSection = false
  let updated = false
  const output = text
    .split(/\r?\n/)
    .map((line) => {
      const trimmed = line.trim()
      if (trimmed.startsWith('[') && trimmed.endsWith(']')) {
        inSection = true
        return line
      }
      if (!inSection && /^version\s*=/.test(trimmed)) {
        updated = true
        return line.replace(/(version\s*=\s*")[^"]*(")/, `$1${version}$2`)
      }
      return line
    })
    .join(newline)
  if (!updated) {
    console.error('extension.toml has no top-level version')
    process.exit(1)
  }
  return output
}

function updateLockPackageVersion(text, packageName) {
  const newline = newlineOf(text)
  const lines = text.split(/\r?\n/)
  let updated = false
  let index = 0
  while (index < lines.length) {
    if (lines[index].trim() !== '[[package]]') {
      index += 1
      continue
    }
    let end = index + 1
    while (end < lines.length && lines[end].trim() !== '[[package]]') {
      end += 1
    }
    const isPackage = lines
      .slice(index + 1, end)
      .some((line) => line.trim() === `name = "${packageName}"`)
    if (isPackage) {
      for (let lineIndex = index + 1; lineIndex < end; lineIndex += 1) {
        if (/^version\s*=/.test(lines[lineIndex].trim())) {
          lines[lineIndex] = lines[lineIndex].replace(
            /(version\s*=\s*")[^"]*(")/,
            `$1${version}$2`,
          )
          updated = true
          break
        }
      }
    }
    index = end
  }
  if (!updated) {
    console.error(`Cargo.lock has no version for package ${packageName}`)
    process.exit(1)
  }
  return lines.join(newline)
}

function updatePackageJsonVersion(text, { lock }) {
  const json = JSON.parse(text)
  json.version = version
  if (lock && json.packages && json.packages['']) {
    json.packages[''].version = version
  }
  return `${JSON.stringify(json, null, 2)}\n`
}

function renderExtensionChangelog(label) {
  const source = readFileSync(`${napiDir}/CHANGELOG.md`, 'utf8').trimEnd()
  const lines = source.split(/\r?\n/)
  if (!lines[0].startsWith('# ')) {
    console.error('napi/CHANGELOG.md has no heading')
    process.exit(1)
  }
  lines[0] = '# Change Log'
  const marker = `<!-- Generated for ${label} from napi/CHANGELOG.md by .github/scripts/sync-cargo-version.mjs. Do not edit manually. -->`
  return `${lines[0]}\n\n${marker}\n\n${lines.slice(1).join('\n').replace(/^\n+/, '')}\n`
}

function updateFile(path, transform) {
  return { path, content: transform(readFileSync(path, 'utf8')) }
}

function generatedFile(path, content) {
  return { path, content, generated: true }
}

const updates = [
  updateFile(`${root}/Cargo.toml`, updateCargoWorkspaceVersion),
  updateFile(`${napiDir}/package-lock.json`, (text) =>
    updatePackageJsonVersion(text, { lock: true }),
  ),
  updateFile(`${root}/editors/vscode/package.json`, (text) =>
    updatePackageJsonVersion(text, { lock: false }),
  ),
  updateFile(`${root}/editors/vscode/package-lock.json`, (text) =>
    updatePackageJsonVersion(text, { lock: true }),
  ),
  generatedFile(
    `${root}/editors/vscode/CHANGELOG.md`,
    renderExtensionChangelog('the VS Code extension'),
  ),
  updateFile(`${root}/editors/zed/extension.toml`, updateTopLevelTomlVersion),
  updateFile(`${root}/editors/zed/Cargo.toml`, (text) =>
    updateVersionInSection(text, '[package]'),
  ),
  updateFile(`${root}/editors/zed/Cargo.lock`, (text) =>
    updateLockPackageVersion(text, 'oxstyle-zed'),
  ),
  generatedFile(
    `${root}/editors/zed/CHANGELOG.md`,
    renderExtensionChangelog('the Zed extension'),
  ),
  generatedFile(
    `${root}/editors/nvim/CHANGELOG.md`,
    renderExtensionChangelog('the Neovim plugin'),
  ),
]

const mismatches = []
for (const update of updates) {
  let current = null
  try {
    current = readFileSync(update.path, 'utf8')
  } catch (error) {
    if (error.code !== 'ENOENT') throw error
  }
  if (current === update.content) continue
  if (check) {
    if (current === null && update.generated) continue
    mismatches.push(update.path.replace(`${root}/`, ''))
  } else {
    writeFileSync(update.path, update.content)
  }
}

if (check) {
  if (mismatches.length > 0) {
    console.error(
      `Release metadata is out of sync with napi/package.json (${version}):\n` +
        mismatches.map((path) => `- ${path}`).join('\n') +
        '\nRun `cd napi && npm run version` to regenerate it.',
    )
    process.exit(1)
  }
  execFileSync('cargo', ['metadata', '--locked', '--no-deps', '--format-version', '1'], {
    cwd: root,
    stdio: ['ignore', 'ignore', 'inherit'],
  })
  console.log(`Release metadata agrees: ${version}`)
} else {
  execFileSync('cargo', ['metadata', '--format-version=1'], {
    cwd: root,
    stdio: ['ignore', 'ignore', 'inherit'],
  })
  console.log(`Synced release metadata to ${version}`)
}
