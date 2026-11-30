import { existsSync } from 'node:fs';
import fs from 'node:fs/promises';
import Module from 'node:module';
import path from 'node:path';
import { pathToFileURL } from 'node:url';

const stylelintRoot = process.argv[2];
if (!stylelintRoot) {
  console.error('Usage: node scripts/extract-stylelint-tests.mjs <path-to-stylelint>');
  process.exit(1);
}

const SHIM_URLS = {
  'node:test': 'data:text/javascript,node-test-shim',
  test: 'data:text/javascript,node-test-shim',
  'stylelint-test-rule-node': 'data:text/javascript,test-rule-shim',
};

const SHIM_SOURCES = {
  'data:text/javascript,node-test-shim': `
    const noop = () => {};
    const describe = (_name, fn) => { if (typeof fn === 'function') fn(); };
    describe.only = describe;
    describe.skip = noop;
    const it = noop;
    it.only = noop;
    it.skip = noop;
    export { describe, it, it as test, noop as before, noop as after, noop as beforeEach, noop as afterEach };
    export default { describe, it, test: it, before: noop, after: noop, beforeEach: noop, afterEach: noop };
  `,
  'data:text/javascript,test-rule-shim': `
    const fn = (arg) => globalThis.__stxRecord(arg);
    fn.only = fn;
    fn.skip = () => {};
    export const testRule = fn;
    export const createTestRule = () => fn;
    export const testRuleConfigs = () => {};
    export default fn;
  `,
};

Module.registerHooks({
  resolve(specifier, context, nextResolve) {
    if (SHIM_URLS[specifier]) {
      return {
        shortCircuit: true,
        url: SHIM_URLS[specifier],
        format: 'module',
      };
    }
    return nextResolve(specifier, context);
  },
  load(url, context, nextLoad) {
    if (SHIM_SOURCES[url]) {
      return {
        shortCircuit: true,
        format: 'module',
        source: SHIM_SOURCES[url],
      };
    }
    return nextLoad(url, context);
  },
});

const outDir = path.resolve('fixtures/stylelint');
await fs.rm(outDir, { recursive: true, force: true });
await fs.mkdir(outDir, { recursive: true });

let currentSchemas = [];

const recordRule = (arg) => {
  if (
    arg &&
    (Array.isArray(arg.accept) || Array.isArray(arg.reject) || typeof arg.ruleName === 'string')
  ) {
    currentSchemas.push(arg);
  }
  return recordRule;
};
recordRule.only = recordRule;
recordRule.skip = () => {};

globalThis.__stxRecord = recordRule;
Object.defineProperty(globalThis, 'testRule', {
  get: () => recordRule,
  set: () => {},
  configurable: true,
});
Object.defineProperty(globalThis, 'testRuleConfigs', {
  get: () => () => {},
  set: () => {},
  configurable: true,
});
globalThis.describe = (_name, fn) => {
  if (typeof fn === 'function') fn();
};
globalThis.it = () => {};
globalThis.test = () => {};
globalThis.beforeEach = () => {};
globalThis.afterEach = () => {};

function normalizeValue(val) {
  if (typeof val === 'function') return '__STX_JS_FUNCTION__';
  if (val instanceof RegExp) return val.toString();
  if (Array.isArray(val)) return val.map(normalizeValue);
  if (val && typeof val === 'object') {
    const out = {};
    for (const [k, v] of Object.entries(val)) {
      if (v !== undefined) {
        out[k] = normalizeValue(v);
      }
    }
    return out;
  }
  return val;
}

function normalizeCustomSyntax(cs) {
  if (!cs) return null;
  if (typeof cs === 'string') return cs;
  if (typeof cs === 'function' && cs.name) return cs.name;
  return 'custom-syntax-object';
}

function normalizeMessage(msg) {
  if (msg === undefined || msg === null) return null;
  if (typeof msg === 'function') return '__STX_JS_FUNCTION__';
  return msg instanceof RegExp ? msg.toString() : String(msg);
}

function normalizeWarning(w) {
  return {
    message: normalizeMessage(w.message),
    line: w.line ?? null,
    column: w.column ?? null,
    endLine: w.endLine ?? null,
    endColumn: w.endColumn ?? null,
    editInfo:
      w.fix && Array.isArray(w.fix.range)
        ? { range: w.fix.range, text: w.fix.text }
        : null,
  };
}

function normalizeRejectCase(tc) {
  return {
    code: tc.code,
    description: tc.description ?? null,
    skip: Boolean(tc.skip),
    fixed: tc.fixed ?? null,
    unfixable: Boolean(tc.unfixable),
    warnings: Array.isArray(tc.warnings)
      ? tc.warnings.map(normalizeWarning)
      : [normalizeWarning(tc)],
  };
}

const rulesDir = path.join(path.resolve(stylelintRoot), 'lib', 'rules');
const entries = (await fs.readdir(rulesDir, { withFileTypes: true })).filter((e) =>
  e.isDirectory(),
);

let extractedRules = 0;
let totalAccept = 0;
let totalReject = 0;
const skippedRuleDirs = [];

for (const entry of entries) {
  const ruleName = entry.name;
  const testFile = ['index.mjs', 'index.js']
    .map((f) => path.join(rulesDir, ruleName, '__tests__', f))
    .find((p) => existsSync(p));

  if (!testFile) {
    skippedRuleDirs.push({ ruleName, reason: 'no __tests__/index.{mjs,js}' });
    continue;
  }

  currentSchemas = [];
  try {
    await import(pathToFileURL(testFile).href);
  } catch (err) {
    skippedRuleDirs.push({ ruleName, reason: `import error: ${err.message}` });
    continue;
  }

  if (currentSchemas.length === 0) {
    skippedRuleDirs.push({ ruleName, reason: '0 testRule schemas recorded' });
    continue;
  }

  const groups = currentSchemas.map((s) => {
    const accept = (s.accept ?? []).map((tc) => ({
      code: tc.code,
      description: tc.description ?? null,
      skip: Boolean(tc.skip),
    }));

    const reject = (s.reject ?? []).map(normalizeRejectCase);

    totalAccept += accept.length;
    totalReject += reject.length;

    return {
      ruleName: s.ruleName ?? ruleName,
      config: normalizeValue(s.config ?? null),
      customSyntax: normalizeCustomSyntax(s.customSyntax),
      fix: Boolean(s.fix),
      computeEditInfo: Boolean(s.computeEditInfo),
      accept,
      reject,
    };
  });

  await fs.writeFile(
    path.join(outDir, `${ruleName}.json`),
    `${JSON.stringify(groups, null, 2)}\n`,
    'utf8',
  );
  extractedRules++;
}

console.log(
  `Stylelint rule directories: ${entries.length}, extracted: ${extractedRules}, skipped: ${skippedRuleDirs.length}`,
);
console.log(
  `Total cases: ${totalAccept + totalReject} (accept: ${totalAccept}, reject: ${totalReject}) -> ${outDir}`,
);
if (skippedRuleDirs.length > 0) {
  for (const s of skippedRuleDirs) {
    console.log(`  [skipped rule] ${s.ruleName}: ${s.reason}`);
  }
}
