import type { LintResult, LinterOptions, LinterResult } from './index'

export declare const version: string
export declare function lint(options?: LinterOptions | undefined | null): Promise<LinterResult>

export interface ResolveConfigOptions {
  cwd?: string
  config?: Record<string, unknown>
  configBasedir?: string
  configFile?: string
}

export declare function resolveConfig(
  filePath?: string,
  options?: ResolveConfigOptions,
): Promise<Record<string, unknown> | undefined>

export type Formatter = (results: LintResult[], returnValue: LinterResult) => string

export declare const formatters: {
  readonly compact: Promise<Formatter>
  readonly json: Promise<Formatter>
  readonly string: Promise<Formatter>
  readonly tap: Promise<Formatter>
  readonly unix: Promise<Formatter>
  readonly verbose: Promise<Formatter>
}

declare const oxstyle: {
  version: string
  lint: typeof lint
  resolveConfig: typeof resolveConfig
  formatters: typeof formatters
}

export default oxstyle
