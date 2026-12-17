#!/usr/bin/env node
// Keep the Cargo workspace version and lockfile in sync with napi/package.json.
//
// Run after `changeset version`: changesets updates napi/package.json, this script
// propagates that version to Cargo.toml, Cargo.lock and napi/package-lock.json.

import { execFileSync } from 'node:child_process'
import { readFileSync, writeFileSync } from 'node:fs'
import { fileURLToPath } from 'node:url'
import process from 'node:process'

const root = fileURLToPath(new URL('../..', import.meta.url))
const napiDir = `${root}/napi`

const pkg = JSON.parse(readFileSync(`${napiDir}/package.json`, 'utf8'))
const version = pkg.version
if (typeof version !== 'string' || version.length === 0) {
  console.error('napi/package.json has no version')
  process.exit(1)
}

const cargoTomlPath = `${root}/Cargo.toml`
const cargoToml = readFileSync(cargoTomlPath, 'utf8')
const newline = cargoToml.includes('\r\n') ? '\r\n' : '\n'
let section = ''
const updatedToml = cargoToml
  .split(/\r?\n/)
  .map((line) => {
    const trimmed = line.trim()
    if (trimmed.startsWith('[') && trimmed.endsWith(']')) {
      section = trimmed
      return line
    }
    if (section === '[workspace.package]' && /^version\s*=/.test(trimmed)) {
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
writeFileSync(cargoTomlPath, updatedToml)

const packageLockPath = `${napiDir}/package-lock.json`
const packageLock = JSON.parse(readFileSync(packageLockPath, 'utf8'))
packageLock.version = version
if (packageLock.packages && packageLock.packages['']) {
  packageLock.packages[''].version = version
}
writeFileSync(packageLockPath, `${JSON.stringify(packageLock, null, 2)}\n`)

execFileSync('cargo', ['metadata', '--format-version=1'], {
  cwd: root,
  stdio: ['ignore', 'ignore', 'inherit'],
})

console.log(`Synced Cargo workspace version to ${version}`)
