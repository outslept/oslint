import type { Warning } from './api';

/** A range in UTF-16 code units, as the editor sees it. */
export interface Selection {
  from: number;
  to: number;
}

export type OffsetMap = (byte: number) => number;

/**
 * Parser spans are UTF-8 byte offsets; the editor works in UTF-16 code units.
 * Pure ASCII needs no table.
 */
export function byteToUtf16(code: string): OffsetMap {
  let ascii = true;
  for (let i = 0; i < code.length; i++) {
    if (code.charCodeAt(i) > 0x7f) {
      ascii = false;
      break;
    }
  }
  if (ascii) return (byte) => byte;
  const table: number[] = [];
  let index = 0;
  for (const char of code) {
    const point = char.codePointAt(0)!;
    const length = point < 0x80 ? 1 : point < 0x800 ? 2 : point < 0x10000 ? 3 : 4;
    for (let i = 0; i < length; i++) table.push(index);
    index += char.length;
  }
  table.push(index);
  return (byte) => table[Math.min(byte, table.length - 1)];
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

/** Converts a UTF-16 offset to a 1-based line/column. */
export function offsetToLineColumn(
  code: string,
  offset: number,
): { line: number; column: number } {
  const clamped = Math.max(0, Math.min(offset, code.length));
  const prefix = code.slice(0, clamped);
  const newline = prefix.lastIndexOf('\n');
  return {
    line: prefix.split('\n').length,
    column: clamped - newline,
  };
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
