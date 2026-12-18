import { useEffect, useState } from 'react';

export interface EditInfo {
  range: [number, number];
  text: string;
}

export interface Warning {
  line: number;
  column: number;
  endLine?: number;
  endColumn?: number;
  rule: string;
  severity: 'error' | 'warning';
  text: string;
  fix?: EditInfo | null;
}

export interface ParseError {
  message: string;
  span?: { start: number; end: number };
  kind?: unknown;
}

export interface ParseData {
  ast: unknown;
  comments: unknown[];
  errors: ParseError[];
}

export interface LintData {
  version: string;
  warnings: Warning[];
  parseErrors: unknown[];
  invalidOptionWarnings: { text: string }[];
  deprecations: { text: string; reference?: string }[];
  report: string;
  errored: boolean;
  maxWarningsExceeded: { maxWarnings: number; foundWarnings: number } | null;
  fixed: string | null;
}

export interface ApiState<T> {
  data?: T;
  error?: string;
  loading: boolean;
  ms?: number;
}

export type Kind = 'parse' | 'stylelint' | 'oxstyle';

const DEBOUNCE_MS = 250;

/**
 * Posts `body` to `/api/{kind}` after a short pause. `null` disables the request and
 * clears the previous result so stale warnings never look current.
 */
export function useApi<T>(kind: Kind, body: object | null): ApiState<T> {
  const [state, setState] = useState<ApiState<T>>({ loading: false });
  const key = body === null ? null : JSON.stringify(body);

  useEffect(() => {
    if (key === null) return;
    const controller = new AbortController();
    // oxlint-disable-next-line react/set-state-in-effect
    setState((previous) => ({ ...previous, loading: true, error: undefined }));
    const timer = setTimeout(async () => {
      try {
        const response = await fetch(`/api/${kind}`, {
          method: 'POST',
          headers: { 'content-type': 'application/json' },
          body: key,
          signal: controller.signal,
        });
        const json = await response.json();
        if (json.ok) setState({ data: json.data as T, loading: false, ms: json.ms });
        else setState({ error: String(json.error), loading: false });
      } catch (error) {
        if (!controller.signal.aborted) setState({ error: String(error), loading: false });
      }
    }, DEBOUNCE_MS);
    return () => {
      clearTimeout(timer);
      controller.abort();
    };
  }, [kind, key]);

  return key === null ? { loading: false } : state;
}
