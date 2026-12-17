import type { Warning } from './api';

export interface Diff {
  both: Warning[];
  onlyStylelint: Warning[];
  onlyOslint: Warning[];
}

const key = (w: Warning) =>
  [w.rule, w.severity, w.line, w.column, w.endLine, w.endColumn, w.text].join('|');

const byPosition = (a: Warning, b: Warning) => a.line - b.line || a.column - b.column;

/** Multiset comparison: duplicates must match one to one. */
export function compare(stylelint: Warning[], oslint: Warning[]): Diff {
  const pool = new Map<string, Warning[]>();
  for (const warning of oslint) {
    const k = key(warning);
    const list = pool.get(k);
    if (list) list.push(warning);
    else pool.set(k, [warning]);
  }
  const both: Warning[] = [];
  const onlyStylelint: Warning[] = [];
  for (const warning of stylelint) {
    if (pool.get(key(warning))?.pop()) both.push(warning);
    else onlyStylelint.push(warning);
  }
  const onlyOslint = [...pool.values()].flat().sort(byPosition);
  return { both, onlyStylelint, onlyOslint };
}
