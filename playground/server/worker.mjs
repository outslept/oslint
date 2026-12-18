import { existsSync, readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { parentPort } from 'node:worker_threads';

const require = createRequire(import.meta.url);

// ---- oxstyle binding ----------------------------------------------------------------

function bindingCandidates() {
  const fromHere = (relative) => fileURLToPath(new URL(relative, import.meta.url));
  return [
    process.env.OXSTYLE_NAPI && resolve(process.cwd(), process.env.OXSTYLE_NAPI),
    fromHere('../../napi/index.js'),
    fromHere('../../napi/oxstyle.win32-x64-msvc.node'),
  ].filter(Boolean);
}

let binding = null;

function loadBinding() {
  if (binding) return binding;
  const tried = [];
  for (const candidate of bindingCandidates()) {
    if (existsSync(candidate)) {
      binding = require(candidate);
      return binding;
    }
    tried.push(candidate);
  }
  throw new Error(
    `oxstyle binding not found. Tried:\n${tried.join('\n')}\n` +
      'Set OXSTYLE_NAPI to the path of index.js or of the .node file.',
  );
}

function exported(name) {
  const b = loadBinding();
  if (typeof b[name] !== 'function') {
    throw new Error(`the oxstyle binding has no "${name}" export (exports: ${Object.keys(b).join(', ')})`);
  }
  return b[name];
}

// ---- helpers -----------------------------------------------------------------------

const plain = (value) => (value === undefined ? undefined : JSON.parse(JSON.stringify(value)));
const decode = (value) => (typeof value === 'string' ? JSON.parse(value) : value);

function pickWarning(w) {
  return {
    line: w.line,
    column: w.column,
    endLine: w.endLine,
    endColumn: w.endColumn,
    rule: w.rule,
    severity: w.severity,
    text: w.text,
    ...(w.fix ? { fix: { range: w.fix.range, text: w.fix.text } } : {}),
  };
}

function lintData(result, fix, version) {
  const first = result.results?.[0] ?? {};
  return {
    version,
    warnings: (first.warnings ?? []).map(pickWarning),
    parseErrors: plain(first.parseErrors ?? []),
    invalidOptionWarnings: plain(first.invalidOptionWarnings ?? []),
    deprecations: plain(first.deprecations ?? []),
    report: result.report ?? '',
    errored: Boolean(result.errored),
    maxWarningsExceeded: plain(result.maxWarningsExceeded) ?? null,
    fixed: fix ? (result.code ?? result.output ?? null) : null,
  };
}

function stylelintVersion() {
  try {
    const file = fileURLToPath(new URL('../node_modules/stylelint/package.json', import.meta.url));
    return JSON.parse(readFileSync(file, 'utf8')).version;
  } catch {
    return 'unknown';
  }
}

async function stylelintSyntax(syntax) {
  if (syntax === 'scss' || syntax === 'postcss-scss') return (await import('postcss-scss')).default;
  if (syntax === 'less' || syntax === 'postcss-less') return (await import('postcss-less')).default;
  return undefined;
}

function requestOptions(options) {
  const copy = { ...options };
  for (const key of Object.keys(copy)) {
    if (copy[key] === undefined || copy[key] === null || copy[key] === '') delete copy[key];
  }
  return copy;
}

// ---- handlers ----------------------------------------------------------------------

const handlers = {
  async parse({ code, syntax }) {
    return decode(await exported('parse')(code, syntax));
  },

  async stylelint({ code, syntax, config, options = {} }) {
    const { default: stylelint } = await import('stylelint');
    const lintOptions = requestOptions(options);
    if (!lintOptions.codeFilename) lintOptions.codeFilename = `input.${syntax}`;
    lintOptions.customSyntax = await stylelintSyntax(lintOptions.customSyntax || syntax);
    const result = await stylelint.lint({
      ...lintOptions,
      code,
      config,
    });
    return lintData(result, lintOptions.fix, stylelintVersion());
  },

  async oxstyle({ code, syntax, config, options = {} }) {
    const lint = exported('lint');
    const lintOptions = requestOptions(options);
    if (!lintOptions.codeFilename) lintOptions.codeFilename = `input.${syntax}`;
    if (!lintOptions.customSyntax) lintOptions.customSyntax = syntax;
    const result = decode(await lint({ ...lintOptions, code, config }));
    const version = typeof binding.version === 'function' ? binding.version() : 'workspace build';
    return lintData(result, lintOptions.fix, version);
  },
};

parentPort.on('message', async ({ id, kind, payload }) => {
  try {
    const data = await handlers[kind](payload);
    parentPort.postMessage({ id, ok: true, data });
  } catch (error) {
    parentPort.postMessage({
      id,
      ok: false,
      error: error instanceof Error ? error.message : String(error),
    });
  }
});
