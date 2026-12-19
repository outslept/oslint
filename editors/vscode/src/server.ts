// Resolve which oxstyle language server the extension should launch.
//
// The extension prefers a server configured by the user, then an oxstyle
// package installed in the workspace, then a server bundled with the
// extension, then a checkout build (useful when developing oxstyle itself),
// and finally `oxstyle` on PATH.

import { existsSync } from 'node:fs'
import * as path from 'node:path'
import process from 'node:process'

import type { Executable } from 'vscode-languageclient/node'

export const SERVER_ARGS = ['--lsp']

export interface ServerLaunchOptions {
  env: NodeJS.ProcessEnv
  cwd?: string
}

export interface ServerLaunch {
  kind: 'executable' | 'node'
  command: string
  args: string[]
  options: ServerLaunchOptions
}

export interface ServerError {
  error: string
}

export type ServerResolution = ServerLaunch | ServerError

export interface ResolveServerInput {
  extensionPath?: string
  workspaceFolders?: readonly string[]
  serverPath?: string | null
  runtime?: string | null
  execArgv?: readonly string[] | null
  logLevel?: string | null
  env?: NodeJS.ProcessEnv
  platform?: NodeJS.Platform
  arch?: string
  cwd?: string
  nodePath?: string
  exists?: (candidate: string) => boolean
}

export function isServerError(result: ServerResolution): result is ServerError {
  return 'error' in result
}

export function executableName(platform: NodeJS.Platform = process.platform): string {
  return platform === 'win32' ? 'oxstyle.exe' : 'oxstyle'
}

export function platformKey(platform: NodeJS.Platform = process.platform, arch: string = process.arch): string {
  return `${platform}-${arch}`
}

export function expandWorkspaceFolder(value: string, folder: string | undefined): string {
  return value.replaceAll('${workspaceFolder}', folder ?? '')
}

export function ancestorDirectories(start: string): string[] {
  const directories: string[] = []
  let current = path.resolve(start)
  for (;;) {
    directories.push(current)
    const parent = path.dirname(current)
    if (parent === current) return directories
    current = parent
  }
}

function workspaceCliPath(folder: string): string {
  return path.join(folder, 'node_modules', 'oxstyle', 'src-js', 'cli.js')
}

export interface WorkspaceServer {
  script: string
  folder: string
}

export function findWorkspaceServer(
  folders: readonly string[] = [],
  exists: (candidate: string) => boolean = existsSync,
): WorkspaceServer | undefined {
  for (const folder of folders) {
    if (typeof folder !== 'string' || folder.length === 0) continue
    for (const directory of ancestorDirectories(folder)) {
      const candidate = workspaceCliPath(directory)
      if (exists(candidate)) return { script: candidate, folder }
    }
  }
  return undefined
}

export function bundledServerCandidates(
  extensionPath: string,
  platform: NodeJS.Platform,
  arch: string,
): string[] {
  const exe = executableName(platform)
  return [
    path.join(extensionPath, 'bin', platformKey(platform, arch), exe),
    path.join(extensionPath, 'bin', platform, arch, exe),
    path.join(extensionPath, 'bin', exe),
  ]
}

export function findBundledServer(
  extensionPath: string,
  platform: NodeJS.Platform,
  arch: string,
  exists: (candidate: string) => boolean = existsSync,
): string | undefined {
  for (const candidate of bundledServerCandidates(extensionPath, platform, arch)) {
    if (exists(candidate)) return candidate
  }
  return undefined
}

export function devServerCandidates(extensionPath: string, platform: NodeJS.Platform): string[] {
  const exe = executableName(platform)
  const root = path.resolve(extensionPath, '..', '..')
  return [path.join(root, 'target', 'release', exe), path.join(root, 'target', 'debug', exe)]
}

export function findDevServer(
  extensionPath: string,
  platform: NodeJS.Platform,
  exists: (candidate: string) => boolean = existsSync,
): string | undefined {
  for (const candidate of devServerCandidates(extensionPath, platform)) {
    if (exists(candidate)) return candidate
  }
  return undefined
}

function normalizeStringList(value: unknown): string[] {
  if (!Array.isArray(value)) return []
  return value.filter((item): item is string => typeof item === 'string')
}

function normalizeString(value: unknown): string {
  return typeof value === 'string' ? value.trim() : ''
}

function baseEnv(input: ResolveServerInput): NodeJS.ProcessEnv {
  const env: NodeJS.ProcessEnv = { ...(input.env ?? process.env) }
  if (typeof input.logLevel === 'string' && input.logLevel.length > 0) {
    env.OXSTYLE_LOG_LEVEL = input.logLevel
  }
  return env
}

function optionsFor(env: NodeJS.ProcessEnv, cwd: string | undefined): ServerLaunchOptions {
  return cwd ? { env, cwd } : { env }
}

function executableLaunch(
  command: string,
  input: ResolveServerInput,
  cwd: string | undefined,
): ServerLaunch {
  return {
    kind: 'executable',
    command,
    args: [...SERVER_ARGS],
    options: optionsFor(baseEnv(input), cwd),
  }
}

function nodeLaunch(
  script: string,
  input: ResolveServerInput,
  cwd: string | undefined,
): ServerLaunch {
  const runtime = normalizeString(input.runtime)
  const command = runtime || input.nodePath || process.execPath
  const env = baseEnv(input)
  if (!runtime) {
    // VS Code's extension host executable is Electron. Forking it as Node needs
    // these variables; plain Node ignores them.
    env.ELECTRON_RUN_AS_NODE = env.ELECTRON_RUN_AS_NODE ?? '1'
    env.ELECTRON_NO_ASAR = env.ELECTRON_NO_ASAR ?? '1'
  }
  const args = [...normalizeStringList(input.execArgv), script, ...SERVER_ARGS]
  return {
    kind: 'node',
    command,
    args,
    options: optionsFor(env, cwd),
  }
}

function configuredLaunch(
  configuredPath: string,
  input: ResolveServerInput,
  cwd: string | undefined,
  workspaceFolders: readonly string[],
  exists: (candidate: string) => boolean,
): ServerResolution {
  const folder = workspaceFolders[0] ?? cwd ?? process.cwd()
  const expanded = expandWorkspaceFolder(configuredPath, folder)
  const resolved = path.resolve(folder, expanded)
  const hasSeparator = /[\\/]/.test(expanded) || path.isAbsolute(expanded)
  if (!hasSeparator && !exists(resolved)) {
    return executableLaunch(expanded, input, cwd)
  }
  if (!exists(resolved)) {
    return {
      error: `Configured oxstyle.serverPath does not exist: ${expanded}`,
    }
  }
  if (/\.(?:c|m)?js$/i.test(resolved)) {
    return nodeLaunch(resolved, input, cwd)
  }
  return executableLaunch(resolved, input, cwd)
}

export function resolveServer(input: ResolveServerInput): ServerResolution {
  const platform = input.platform ?? process.platform
  const arch = input.arch ?? process.arch
  const exists = input.exists ?? existsSync
  const workspaceFolders = (input.workspaceFolders ?? [])
    .filter((folder): folder is string => typeof folder === 'string' && folder.length > 0)
    .map((folder) => path.resolve(folder))
  const cwd = input.cwd ?? workspaceFolders[0]
  const normalizedInput: ResolveServerInput = {
    ...input,
    nodePath: input.nodePath ?? process.execPath,
  }

  const configuredPath = normalizeString(input.serverPath)
  if (configuredPath.length > 0) {
    return configuredLaunch(configuredPath, normalizedInput, cwd, workspaceFolders, exists)
  }

  const workspace = findWorkspaceServer(workspaceFolders, exists)
  if (workspace) {
    return nodeLaunch(workspace.script, normalizedInput, workspace.folder)
  }

  const extensionPath = input.extensionPath ?? process.cwd()
  const bundled = findBundledServer(extensionPath, platform, arch, exists)
  if (bundled) {
    return executableLaunch(bundled, normalizedInput, cwd)
  }

  const development = findDevServer(extensionPath, platform, exists)
  if (development) {
    return executableLaunch(development, normalizedInput, cwd)
  }

  return executableLaunch('oxstyle', normalizedInput, cwd)
}

export function toLanguageClientServerOptions(launch: ServerLaunch): Executable {
  return {
    command: launch.command,
    args: launch.args,
    options: launch.options,
  }
}
