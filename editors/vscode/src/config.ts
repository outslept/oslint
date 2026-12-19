// Shared extension configuration and protocol constants.

export const CLIENT_NAME = 'oxstyle'

export const COMMAND_APPLY_AUTOFIX = 'oxstyle.applyAutoFix'
export const COMMAND_OPEN_RULE_DOC = 'oxstyle.openRuleDoc'
export const COMMAND_LINT_FILES = 'oxstyle.lintFiles'
export const COMMAND_CLEAR_ALL_PROBLEMS = 'oxstyle.clearAllProblems'

export const COMMAND_EXECUTE_AUTOFIX = 'oxstyle.executeAutofix'
export const COMMAND_LINT_ALL_FILES = 'oxstyle.lintAllFiles'
export const COMMAND_LINT_WORKSPACE_FOLDER = 'oxstyle.lintWorkspaceFolder'
export const COMMAND_RESTART = 'oxstyle.restart'
export const COMMAND_SHOW_OUTPUT = 'oxstyle.showOutputChannel'

export const DEFAULT_VALIDATE = ['css', 'postcss']

export const WATCH_PATTERNS = [
  '**/.oxstylerc{,.js,.cjs,.mjs,.ts,.json,.yaml,.yml}',
  '**/oxstyle.config.{js,cjs,mjs,ts,cts,mts}',
  '**/.oxstyleignore',
  '**/.stylelintrc{,.js,.cjs,.mjs,.ts,.json,.yaml,.yml}',
  '**/stylelint.config.{js,cjs,mjs,ts,cts,mts}',
  '**/.stylelintignore',
  '**/{package.json,package-lock.json,yarn.lock,pnpm-lock.yaml,bun.lock}',
  '**/.pnp.{cjs,js}',
  '**/.pnp.loader.mjs',
]

export function documentSelector(): Array<{ scheme: string }> {
  return [{ scheme: 'file' }, { scheme: 'untitled' }]
}

export function languageSelector(validate: unknown): Array<{ language: string }> {
  const languages =
    Array.isArray(validate) && validate.length > 0 ? validate : DEFAULT_VALIDATE
  return languages
    .filter((language): language is string => typeof language === 'string' && language.length > 0)
    .map((language) => ({ language }))
}

export function statusSeverity<T>(
  state: number,
  severity: { Error: T; Warning: T; Information: T },
): T {
  if (state === 3) return severity.Error
  if (state === 2) return severity.Warning
  return severity.Information
}
