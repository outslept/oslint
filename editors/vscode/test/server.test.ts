import assert from 'node:assert/strict'
import * as path from 'node:path'
import process from 'node:process'
import { test } from 'node:test'

import {
  type ServerLaunch,
  ancestorDirectories,
  bundledServerCandidates,
  devServerCandidates,
  executableName,
  expandWorkspaceFolder,
  findBundledServer,
  findDevServer,
  findWorkspaceServer,
  isServerError,
  platformKey,
  resolveServer,
  toLanguageClientServerOptions,
} from '../src/server.ts'

const hostPlatform = process.platform
const exe = executableName(hostPlatform)

test('expands workspace folder placeholders and lists ancestor directories', () => {
  assert.equal(expandWorkspaceFolder('${workspaceFolder}/bin/oxstyle', '/repo'), '/repo/bin/oxstyle')
  assert.equal(expandWorkspaceFolder('${workspaceFolder}/x', undefined), '/x')

  const folder = path.resolve('repo', 'packages', 'app')
  const ancestors = ancestorDirectories(folder)
  assert.equal(ancestors[0], folder)
  assert.ok(ancestors.includes(path.dirname(folder)))
  assert.ok(ancestors.includes(path.parse(folder).root))
})

test('resolves a configured native executable relative to the workspace folder', () => {
  const folder = path.resolve('workspace')
  const expected = path.join(folder, 'bin', exe)
  const result = resolveServer({
    extensionPath: path.resolve('extension'),
    workspaceFolders: [folder],
    serverPath: '${workspaceFolder}/bin/' + exe,
    logLevel: 'debug',
    platform: hostPlatform,
    arch: 'x64',
    exists: (candidate) => candidate === expected,
  })
  assert.ok(!isServerError(result))
  assert.equal(result.kind, 'executable')
  assert.equal(result.command, expected)
  assert.deepEqual(result.args, ['--lsp'])
  assert.equal(result.options.cwd, folder)
  assert.equal(result.options.env.OXSTYLE_LOG_LEVEL, 'debug')
})

test('resolves a configured JavaScript module with runtime and execArgv', () => {
  const folder = path.resolve('workspace')
  const script = path.join(folder, 'server.mjs')
  const result = resolveServer({
    extensionPath: path.resolve('extension'),
    workspaceFolders: [folder],
    serverPath: script,
    runtime: '/custom/node',
    execArgv: ['--inspect=0', '--trace-warnings'],
    platform: hostPlatform,
    arch: 'x64',
    exists: (candidate) => candidate === script,
  })
  assert.ok(!isServerError(result))
  assert.equal(result.kind, 'node')
  assert.equal(result.command, '/custom/node')
  assert.deepEqual(result.args, ['--inspect=0', '--trace-warnings', script, '--lsp'])
})

test('reports a missing configured server path', () => {
  const folder = path.resolve('workspace')
  const result = resolveServer({
    extensionPath: path.resolve('extension'),
    workspaceFolders: [folder],
    serverPath: './missing/oxstyle',
    platform: hostPlatform,
    arch: 'x64',
    exists: () => false,
  })
  assert.ok(isServerError(result))
  assert.match(result.error, /does not exist/)
})

test('prefers a workspace-installed oxstyle package over a bundled server', () => {
  const folder = path.resolve('workspace')
  const cli = path.join(folder, 'node_modules', 'oxstyle', 'src-js', 'cli.js')
  const extensionPath = path.resolve('extension')
  const bundled = bundledServerCandidates(extensionPath, hostPlatform, 'x64')[0]
  const result = resolveServer({
    extensionPath,
    workspaceFolders: [folder],
    platform: hostPlatform,
    arch: 'x64',
    nodePath: '/node',
    exists: (candidate) => candidate === cli || candidate === bundled,
  })
  assert.ok(!isServerError(result))
  assert.equal(result.kind, 'node')
  assert.equal(result.command, '/node')
  assert.deepEqual(result.args, [cli, '--lsp'])
  assert.equal(result.options.cwd, folder)
  assert.equal(result.options.env.ELECTRON_RUN_AS_NODE, '1')
})

test('finds a workspace package from a parent directory', () => {
  const repo = path.resolve('repo')
  const folder = path.join(repo, 'packages', 'app')
  const cli = path.join(repo, 'node_modules', 'oxstyle', 'src-js', 'cli.js')
  const found = findWorkspaceServer([folder], (candidate) => candidate === cli)
  assert.deepEqual(found, { script: cli, folder })
})

test('finds bundled and development server binaries', () => {
  const extensionPath = path.resolve('repo', 'editors', 'vscode')
  const bundled = bundledServerCandidates(extensionPath, hostPlatform, 'x64')[0]
  assert.equal(
    findBundledServer(extensionPath, hostPlatform, 'x64', (candidate) => candidate === bundled),
    bundled,
  )

  const devCandidates = devServerCandidates(extensionPath, hostPlatform)
  assert.equal(devCandidates[0], path.join(path.resolve('repo'), 'target', 'release', exe))
  assert.equal(findDevServer(extensionPath, hostPlatform, (candidate) => candidate === devCandidates[0]), devCandidates[0])
})

test('falls back to oxstyle on PATH', () => {
  const result = resolveServer({
    extensionPath: path.resolve('extension'),
    workspaceFolders: [],
    platform: hostPlatform,
    arch: 'x64',
    exists: () => false,
  })
  assert.ok(!isServerError(result))
  assert.equal(result.kind, 'executable')
  assert.equal(result.command, 'oxstyle')
  assert.deepEqual(result.args, ['--lsp'])
})

test('maps a launch to language client executable options', () => {
  const launch: ServerLaunch = {
    kind: 'executable',
    command: '/bin/oxstyle',
    args: ['--lsp'],
    options: { env: {}, cwd: '/repo' },
  }
  const options = toLanguageClientServerOptions(launch)
  assert.equal(options.command, '/bin/oxstyle')
  assert.deepEqual(options.args, ['--lsp'])
  assert.equal(options.options?.cwd, '/repo')
  assert.equal(platformKey('linux', 'arm64'), 'linux-arm64')
})
