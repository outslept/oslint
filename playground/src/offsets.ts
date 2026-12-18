import type { Warning } from './api';

/** A range in UTF-16 code units, as the editor sees it. */
export interface Selection {
  from: number;
  to: number;
}

/** Converts a 1-based line/column (UTF-16 columns, as Stylelint reports) to an offset. */
export function lineColumnToOffset(code: string, line: number, column: number): number {
  let offset = 0;
  for (let current = 1; current < line; current++) {
    const newline = code.indexOf('\n', offset);
    if (newline < 0) return code.length;
    offset = newline + 1;
  }
  return Math.min(offset + column - 1, code.length);
}

export function warningRange(code: string, warning: Warning): Selection {
  return {
    from: lineColumnToOffset(code, warning.line, warning.column),
    to: lineColumnToOffset(
      code,
      warning.endLine ?? warning.line,
      warning.endColumn ?? warning.column + 1,
    ),
  };
}
