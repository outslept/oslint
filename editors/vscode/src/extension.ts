// VS Code client for the oxstyle language server.
//
// Settings, commands and actions live under the oxstyle namespace. The client
// launches the native oxstyle language server, or a workspace-installed oxstyle
// Node wrapper when one is available.

import * as vscode from 'vscode'
import { LanguageClient, State } from 'vscode-languageclient/node'
import type { LanguageClientOptions } from 'vscode-languageclient/node'

import {
  CLIENT_NAME,
  COMMAND_APPLY_AUTOFIX,
  COMMAND_CLEAR_ALL_PROBLEMS,
  COMMAND_EXECUTE_AUTOFIX,
  COMMAND_LINT_ALL_FILES,
  COMMAND_LINT_FILES,
  COMMAND_LINT_WORKSPACE_FOLDER,
  COMMAND_RESTART,
  COMMAND_SHOW_OUTPUT,
  DEFAULT_VALIDATE,
  WATCH_PATTERNS,
  documentSelector,
  languageSelector,
  statusSeverity,
} from './config.ts'
import { isServerError, resolveServer, toLanguageClientServerOptions } from './server.ts'

const OUTPUT_NAME = 'oxstyle'
const SETTINGS_SECTION = 'oxstyle'
const AUTOFIX_ERROR =
  'Failed to apply oxstyle fixes to the document. Please consider opening an issue with steps to reproduce.'
const LINT_FILES_ERROR =
  'Failed to lint files. Please consider opening an issue with steps to reproduce.'
const LINT_FOLDER_ERROR =
  'Failed to lint workspace folder. Please consider opening an issue with steps to reproduce.'

let client: LanguageClient | undefined
let outputChannel: vscode.LogOutputChannel | undefined
let statusItem: vscode.LanguageStatusItem | undefined
let extensionContext: vscode.ExtensionContext | undefined
let clientState: State | undefined
let activated = false
let needsRecreate = false
const documentStatuses = new Map<string, number>()
const disposables: vscode.Disposable[] = []
let restartSnapshot: string | undefined

function configuration(scope?: vscode.ConfigurationScope | null): vscode.WorkspaceConfiguration {
  return vscode.workspace.getConfiguration(SETTINGS_SECTION, scope)
}

function isEnabled(): boolean {
  return configuration().get<boolean>('enable', true)
}

function validateLanguages(): unknown {
  return configuration().get('validate', DEFAULT_VALIDATE)
}

function writeLog(message: string): void {
  outputChannel?.appendLine(`[oxstyle] ${message}`)
}

function logError(error: unknown): void {
  const message = error instanceof Error ? (error.stack ?? error.message) : String(error)
  writeLog(message)
}

function showServerError(error: unknown): void {
  logError(error)
  const message = error instanceof Error ? error.message : String(error)
  void vscode.window.showErrorMessage(`oxstyle: ${message}`)
}

function workspaceFolderPaths(): string[] {
  return (vscode.workspace.workspaceFolders ?? []).map((folder) => folder.uri.fsPath)
}

function createClient(): LanguageClient {
  if (!extensionContext) throw new Error('oxstyle extension is not activated')
  if (!outputChannel) throw new Error('oxstyle output channel is unavailable')

  const settings = configuration()
  const launch = resolveServer({
    extensionPath: extensionContext.extensionPath,
    workspaceFolders: workspaceFolderPaths(),
    serverPath: settings.get<string>('serverPath', ''),
    runtime: settings.get<string | null>('runtime', null),
    execArgv: settings.get<string[] | null>('execArgv', null),
    logLevel: settings.get<string>('logLevel', 'info'),
    env: process.env,
    platform: process.platform,
    arch: process.arch,
  })
  if (isServerError(launch)) throw new Error(launch.error)

  writeLog(`Launching ${launch.command} ${launch.args.join(' ')}`)

  const serverOptions = toLanguageClientServerOptions(launch)
  const clientOptions: LanguageClientOptions = {
    documentSelector: documentSelector(),
    diagnosticCollectionName: 'oxstyle',
    outputChannel,
    synchronize: {
      fileEvents: WATCH_PATTERNS.map((pattern) =>
        vscode.workspace.createFileSystemWatcher(pattern),
      ),
    },
  }
  return new LanguageClient(CLIENT_NAME, serverOptions, clientOptions)
}

function registerClientHandlers(current: LanguageClient): void {
  current.onDidChangeState((event) => {
    if (event.newState === State.Running) {
      clientState = State.Running
    } else if (event.newState === State.Stopped) {
      clientState = State.Stopped
    } else {
      clientState = State.Starting
    }
    updateLanguageStatus()
  })

  current.onNotification('oxstyle/status', (params: unknown) => {
    if (
      params !== null &&
      typeof params === 'object' &&
      typeof (params as { uri?: unknown }).uri === 'string' &&
      typeof (params as { state?: unknown }).state === 'number'
    ) {
      const status = params as { uri: string; state: number }
      documentStatuses.set(status.uri, status.state)
      updateLanguageStatus()
    }
  })
}

async function startClient(): Promise<void> {
  if (!isEnabled()) return
  if (needsRecreate) {
    await disposeClient()
    needsRecreate = false
  }
  if (!client) {
    client = createClient()
    registerClientHandlers(client)
  }
  try {
    await client.start()
  } catch (error) {
    const failed = client
    client = undefined
    needsRecreate = true
    try {
      await failed?.dispose()
    } catch {
      // Ignore cleanup failure after a failed start.
    }
    updateLanguageStatus()
    throw error
  }
}

async function stopClient(): Promise<void> {
  if (!client) return
  try {
    if (client.needsStop()) await client.stop()
  } catch (error) {
    if (!isInactiveClientError(error)) throw error
  }
  updateLanguageStatus()
}

async function disposeClient(): Promise<void> {
  if (!client) return
  const current = client
  client = undefined
  try {
    if (current.needsStop()) await current.stop()
  } catch (error) {
    if (!isInactiveClientError(error)) throw error
  }
  try {
    await current.dispose()
  } catch (error) {
    if (!isInactiveClientError(error)) throw error
  }
  updateLanguageStatus()
}

function isInactiveClientError(error: unknown): boolean {
  if (!(error instanceof Error)) return false
  return (
    error.message.includes('connection got disposed') ||
    error.message.includes("can't be stopped")
  )
}

async function executeServerCommand(
  command: string,
  args: unknown[],
  errorMessage?: string,
): Promise<void> {
  if (!client) {
    if (errorMessage) await vscode.window.showErrorMessage(errorMessage)
    return
  }
  try {
    await client.sendRequest('workspace/executeCommand', {
      command,
      arguments: args,
    })
  } catch (error) {
    logError(error)
    if (errorMessage) await vscode.window.showErrorMessage(errorMessage)
  }
}

function registerCommands(): void {
  disposables.push(
    vscode.commands.registerCommand(COMMAND_EXECUTE_AUTOFIX, async () => {
      const editor = vscode.window.activeTextEditor
      if (!editor) return
      await executeServerCommand(
        COMMAND_APPLY_AUTOFIX,
        [
          {
            uri: editor.document.uri.toString(),
            version: editor.document.version,
          },
        ],
        AUTOFIX_ERROR,
      )
    }),
    vscode.commands.registerCommand(COMMAND_RESTART, async () => {
      await restartClient()
    }),
    vscode.commands.registerCommand(COMMAND_LINT_ALL_FILES, async () => {
      await executeServerCommand(COMMAND_LINT_FILES, [], LINT_FILES_ERROR)
    }),
    vscode.commands.registerCommand(
      COMMAND_LINT_WORKSPACE_FOLDER,
      async (workspaceFolder?: vscode.WorkspaceFolder) => {
        const folder =
          workspaceFolder ??
          (vscode.workspace.workspaceFolders?.length === 1
            ? vscode.workspace.workspaceFolders[0]
            : await vscode.window.showWorkspaceFolderPick())
        if (!folder) return
        await executeServerCommand(
          COMMAND_LINT_FILES,
          [folder.uri.toString()],
          LINT_FOLDER_ERROR,
        )
      },
    ),
    vscode.commands.registerCommand(COMMAND_CLEAR_ALL_PROBLEMS, async () => {
      await executeServerCommand(COMMAND_CLEAR_ALL_PROBLEMS, [])
    }),
    vscode.commands.registerCommand(COMMAND_SHOW_OUTPUT, () => {
      outputChannel?.show()
    }),
  )
}

async function restartClient(): Promise<void> {
  try {
    await disposeClient()
  } catch (error) {
    if (!isInactiveClientError(error)) {
      showServerError(error)
      return
    }
  }
  documentStatuses.clear()
  needsRecreate = false
  updateLanguageStatus()
  if (isEnabled()) {
    try {
      await startClient()
    } catch (error) {
      showServerError(error)
    }
  }
}

function createLanguageStatusItem(): void {
  statusItem = vscode.languages.createLanguageStatusItem('oxstyle.languageStatus', languageSelector(validateLanguages()))
  statusItem.name = 'oxstyle'
  statusItem.text = 'oxstyle'
  statusItem.command = {
    title: 'Show oxstyle Output Channel',
    command: COMMAND_SHOW_OUTPUT,
  }
  statusItem.severity = vscode.LanguageStatusSeverity.Information
}

function updateLanguageStatus(): void {
  if (!statusItem) return
  if (!isEnabled()) {
    statusItem.severity = vscode.LanguageStatusSeverity.Information
    statusItem.detail = 'Disabled'
    return
  }
  if (clientState === State.Stopped) {
    statusItem.severity = vscode.LanguageStatusSeverity.Error
    statusItem.detail = 'Server stopped'
    return
  }
  if (clientState === State.Starting) {
    statusItem.severity = vscode.LanguageStatusSeverity.Information
    statusItem.detail = 'Server starting…'
    return
  }
  const activeUri = vscode.window.activeTextEditor?.document.uri.toString()
  if (!activeUri) {
    statusItem.severity = vscode.LanguageStatusSeverity.Information
    statusItem.detail = undefined
    return
  }
  const state = documentStatuses.get(activeUri) ?? 1
  statusItem.severity = statusSeverity(state, vscode.LanguageStatusSeverity)
  statusItem.detail = undefined
}

function nextRestartSnapshot(): string {
  const settings = configuration()
  return JSON.stringify({
    runtime: settings.get<string | null>('runtime', null),
    execArgv: settings.get<string[] | null>('execArgv', null),
    serverPath: settings.get<string>('serverPath', ''),
    logLevel: settings.get<string>('logLevel', 'info'),
  })
}

function registerConfigurationHandlers(): void {
  restartSnapshot = nextRestartSnapshot()

  disposables.push(
    vscode.workspace.onDidChangeConfiguration(async (event) => {
      if (event.affectsConfiguration(`${SETTINGS_SECTION}.enable`)) {
        const enabled = isEnabled()
        if (enabled) {
          try {
            if (needsRecreate) {
              needsRecreate = false
              await disposeClient()
            }
            await startClient()
          } catch (error) {
            needsRecreate = true
            showServerError(error)
          }
        } else {
          try {
            await stopClient()
          } catch (error) {
            if (!isInactiveClientError(error)) showServerError(error)
          }
        }
        updateLanguageStatus()
      }

      if (event.affectsConfiguration(SETTINGS_SECTION) && client) {
        void client
          .sendNotification('workspace/didChangeConfiguration', { settings: null })
          .catch((error: unknown) => {
            logError(error)
          })
      }

      if (
        event.affectsConfiguration(`${SETTINGS_SECTION}.validate`) ||
        event.affectsConfiguration(`${SETTINGS_SECTION}.snippet`)
      ) {
        if (statusItem) statusItem.selector = languageSelector(validateLanguages())
      }

      if (
        event.affectsConfiguration(`${SETTINGS_SECTION}.runtime`) ||
        event.affectsConfiguration(`${SETTINGS_SECTION}.execArgv`) ||
        event.affectsConfiguration(`${SETTINGS_SECTION}.serverPath`) ||
        event.affectsConfiguration(`${SETTINGS_SECTION}.logLevel`)
      ) {
        const next = nextRestartSnapshot()
        const previous = restartSnapshot
        restartSnapshot = next
        if (previous !== undefined && previous !== next) {
          needsRecreate = true
          if (
            isEnabled() &&
            !event.affectsConfiguration(`${SETTINGS_SECTION}.enable`)
          ) {
            const choice = await vscode.window.showInformationMessage(
              'oxstyle server settings have changed. Restart the oxstyle server for the change to take effect.',
              'Restart oxstyle Server',
            )
            if (choice === 'Restart oxstyle Server') {
              await vscode.commands.executeCommand(COMMAND_RESTART)
            }
          }
        }
      }
    }),
    vscode.window.onDidChangeActiveTextEditor(() => {
      updateLanguageStatus()
    }),
    vscode.workspace.onDidCloseTextDocument((document) => {
      documentStatuses.delete(document.uri.toString())
      updateLanguageStatus()
    }),
  )
}

export async function activate(context: vscode.ExtensionContext): Promise<void> {
  if (activated) return
  activated = true
  extensionContext = context
  outputChannel = vscode.window.createOutputChannel(OUTPUT_NAME, { log: true })
  context.subscriptions.push(outputChannel)

  registerCommands()
  createLanguageStatusItem()
  registerConfigurationHandlers()
  context.subscriptions.push(...disposables)
  context.subscriptions.push({
    dispose() {
      statusItem?.dispose()
      statusItem = undefined
    },
  })

  if (isEnabled()) {
    try {
      await startClient()
    } catch (error) {
      needsRecreate = true
      showServerError(error)
    }
  } else {
    updateLanguageStatus()
  }
}

export async function deactivate(): Promise<void> {
  if (!activated) return
  activated = false
  try {
    await disposeClient()
  } catch (error) {
    if (!isInactiveClientError(error)) showServerError(error)
  }
  for (const disposable of disposables) {
    try {
      disposable.dispose()
    } catch {
      // Best-effort cleanup.
    }
  }
  disposables.length = 0
  try {
    statusItem?.dispose()
  } catch {
    // Best-effort cleanup.
  }
  statusItem = undefined
  outputChannel = undefined
  extensionContext = undefined
  documentStatuses.clear()
  clientState = undefined
  needsRecreate = false
  restartSnapshot = undefined
}
