import { compressToEncodedURIComponent, decompressFromEncodedURIComponent } from 'lz-string';

export const SYNTAXES = ['css', 'scss', 'sass', 'less'] as const;
export type Syntax = (typeof SYNTAXES)[number];

export const TABS = ['parser', 'stylelint', 'oxstyle', 'compare'] as const;
export type Tab = (typeof TABS)[number];

export const FORMATTERS = ['compact', 'json', 'string', 'tap', 'unix', 'verbose'] as const;
export type FormatterName = (typeof FORMATTERS)[number];

export type FixMode = 'strict' | 'lax';
export type ColorOption = 'auto' | 'on' | 'off';

export interface LintOptions {
  codeFilename: string;
  customSyntax: string;
  computeEditInfo: boolean;
  ignoreDisables: boolean;
  reportDescriptionlessDisables: boolean;
  reportNeedlessDisables: boolean;
  reportInvalidScopeDisables: boolean;
  reportUnscopedDisables: boolean;
  maxWarnings: string;
  formatter: FormatterName;
  color: ColorOption;
  disableDefaultIgnores: boolean;
  allowEmptyInput: boolean;
  quiet: boolean;
  quietDeprecationWarnings: boolean;
  validate: boolean;
  suppressAll: boolean;
  suppressLocation: string;
  suppressRule: string;
  cwd: string;
  configBasedir: string;
  ignorePath: string;
  ignorePattern: string;
  cache: boolean;
  cacheLocation: string;
  cacheStrategy: string;
}

export const DEFAULT_OPTIONS: LintOptions = {
  codeFilename: '',
  customSyntax: '',
  computeEditInfo: false,
  ignoreDisables: false,
  reportDescriptionlessDisables: false,
  reportNeedlessDisables: false,
  reportInvalidScopeDisables: false,
  reportUnscopedDisables: false,
  maxWarnings: '',
  formatter: 'string',
  color: 'auto',
  disableDefaultIgnores: false,
  allowEmptyInput: false,
  quiet: false,
  quietDeprecationWarnings: false,
  validate: true,
  suppressAll: false,
  suppressLocation: '',
  suppressRule: '',
  cwd: '',
  configBasedir: '',
  ignorePath: '',
  ignorePattern: '',
  cache: false,
  cacheLocation: '',
  cacheStrategy: '',
};

export interface State {
  code: string;
  syntax: Syntax;
  config: string;
  /** `null` means "the oxstyle tab uses the same config as Stylelint". */
  oxstyleConfig: string | null;
  fix: boolean;
  fixMode: FixMode;
  options: LintOptions;
  tab: Tab;
}

export const DEFAULT_STATE: State = {
  code: 'a {\n  color: rgba(0, 0, 0, 0.5);\n  margin: 0px;\n  width: 1px !imprtant;\n}\n',
  syntax: 'css',
  config: JSON.stringify(
    {
      rules: {
        'alpha-value-notation': 'percentage',
        'annotation-no-unknown': true,
        'length-zero-no-unit': true,
      },
    },
    null,
    2,
  ),
  oxstyleConfig: null,
  fix: false,
  fixMode: 'strict',
  options: { ...DEFAULT_OPTIONS },
  tab: 'compare',
};

const freshDefault = (): State => ({
  ...DEFAULT_STATE,
  options: { ...DEFAULT_OPTIONS },
});

export function readHash(): State {
  try {
    const raw = location.hash.slice(1);
    if (!raw) return freshDefault();
    const json = decompressFromEncodedURIComponent(raw);
    if (!json) return freshDefault();
    const parsed = JSON.parse(json) as Partial<State>;
    return {
      ...freshDefault(),
      ...parsed,
      syntax: SYNTAXES.includes(parsed.syntax as Syntax)
        ? (parsed.syntax as Syntax)
        : DEFAULT_STATE.syntax,
      tab: TABS.includes(parsed.tab as Tab) ? (parsed.tab as Tab) : DEFAULT_STATE.tab,
      fix: typeof parsed.fix === 'boolean' ? parsed.fix : DEFAULT_STATE.fix,
      fixMode: parsed.fixMode === 'lax' ? 'lax' : 'strict',
      options: { ...DEFAULT_OPTIONS, ...(parsed.options ?? {}) },
    };
  } catch {
    return freshDefault();
  }
}

export function writeHash(state: State): void {
  history.replaceState(null, '', `#${compressToEncodedURIComponent(JSON.stringify(state))}`);
}

export type ParsedConfig = { ok: true; value: unknown } | { ok: false; error: string };

/** Strips JSONC comments and trailing commas; config snippets are easier to edit. */
function stripJsonc(text: string): string {
  const source = text.replace(/^\uFEFF/, '');
  let withoutComments = '';
  let inString = false;

  for (let i = 0; i < source.length; i++) {
    const char = source[i];
    if (inString) {
      withoutComments += char;
      if (char === '\\') {
        if (i + 1 < source.length) withoutComments += source[++i];
      } else if (char === '"') {
        inString = false;
      }
      continue;
    }
    if (char === '"') {
      inString = true;
      withoutComments += char;
      continue;
    }
    if (char === '/' && source[i + 1] === '/') {
      i += 2;
      while (i < source.length && source[i] !== '\n') i++;
      if (i < source.length) withoutComments += '\n';
      continue;
    }
    if (char === '/' && source[i + 1] === '*') {
      i += 2;
      while (i < source.length && !(source[i] === '*' && source[i + 1] === '/')) i++;
      i++;
      continue;
    }
    withoutComments += char;
  }

  let cleaned = '';
  inString = false;
  for (let i = 0; i < withoutComments.length; i++) {
    const char = withoutComments[i];
    if (inString) {
      cleaned += char;
      if (char === '\\') {
        if (i + 1 < withoutComments.length) cleaned += withoutComments[++i];
      } else if (char === '"') {
        inString = false;
      }
      continue;
    }
    if (char === '"') {
      inString = true;
      cleaned += char;
      continue;
    }
    if (char === ',') {
      let j = i + 1;
      while (j < withoutComments.length && /\s/.test(withoutComments[j])) j++;
      if (withoutComments[j] === ']' || withoutComments[j] === '}') continue;
    }
    cleaned += char;
  }
  return cleaned;
}

export function parseConfig(text: string): ParsedConfig {
  const trimmed = text.trim();
  if (!trimmed) return { ok: true, value: {} };
  try {
    const value: unknown = JSON.parse(stripJsonc(text));
    if (typeof value !== 'object' || value === null || Array.isArray(value)) {
      return { ok: false, error: 'Config must be a JSON object' };
    }
    return { ok: true, value };
  } catch (error) {
    return { ok: false, error: error instanceof Error ? error.message : String(error) };
  }
}

/** Converts the editor's option fields into the LinterOptions payload sent to the server. */
export function requestOptions(
  options: LintOptions,
  fix: boolean,
  fixMode: FixMode,
): Record<string, unknown> {
  const result: Record<string, unknown> = {
    fix: fix ? fixMode : false,
    computeEditInfo: options.computeEditInfo,
    ignoreDisables: options.ignoreDisables,
    reportDescriptionlessDisables: options.reportDescriptionlessDisables,
    reportNeedlessDisables: options.reportNeedlessDisables,
    reportInvalidScopeDisables: options.reportInvalidScopeDisables,
    reportUnscopedDisables: options.reportUnscopedDisables,
    formatter: options.formatter,
    disableDefaultIgnores: options.disableDefaultIgnores,
    allowEmptyInput: options.allowEmptyInput,
    quiet: options.quiet,
    quietDeprecationWarnings: options.quietDeprecationWarnings,
    validate: options.validate,
    suppressAll: options.suppressAll,
    cache: options.cache,
  };

  const addText = (key: string, value: string) => {
    const trimmed = value.trim();
    if (trimmed) result[key] = trimmed;
  };
  addText('codeFilename', options.codeFilename);
  addText('customSyntax', options.customSyntax);
  addText('suppressLocation', options.suppressLocation);
  addText('cwd', options.cwd);
  addText('configBasedir', options.configBasedir);
  addText('ignorePath', options.ignorePath);
  addText('cacheLocation', options.cacheLocation);
  addText('cacheStrategy', options.cacheStrategy);

  if (options.maxWarnings.trim()) {
    const max = Number(options.maxWarnings);
    if (Number.isInteger(max) && max >= 0) result.maxWarnings = max;
  }
  if (options.color !== 'auto') result.color = options.color === 'on';
  if (options.suppressRule.trim()) {
    result.suppressRule = options.suppressRule
      .split(/[\n,]/)
      .map((rule) => rule.trim())
      .filter(Boolean);
  }
  if (options.ignorePattern.trim()) {
    result.ignorePattern = options.ignorePattern
      .split(/\r?\n/)
      .map((pattern) => pattern.trim())
      .filter(Boolean);
  }
  return result;
}
