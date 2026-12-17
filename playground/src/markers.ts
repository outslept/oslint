import type { editor } from 'monaco-editor';
import type { Warning } from './api';

const ERROR = 8;
const WARNING = 4;

export function toMarkers(warnings: Warning[], prefix = ''): editor.IMarkerData[] {
  return warnings.map((warning) => ({
    severity: warning.severity === 'error' ? ERROR : WARNING,
    message: prefix + warning.text,
    startLineNumber: warning.line,
    startColumn: warning.column,
    endLineNumber: warning.endLine ?? warning.line,
    endColumn: warning.endColumn ?? warning.column + 1,
  }));
}
