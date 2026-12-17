import { useEffect, useMemo, useState } from 'react';
import type { ApiState, ParseData } from '../api';
import { byteToUtf16, type OffsetMap, type Selection } from '../offsets';

const ROOT = 'r';
const MAX_CHILDREN = 500;

type Obj = Record<string, unknown>;
type ParserView = 'tree' | 'json';

const isNumber = (value: unknown): value is number => typeof value === 'number';

/** A node range, if it has `start`/`end` or `span.start`/`span.end` (UTF-8 bytes). */
function rangeOf(value: object): [number, number] | null {
  const node = value as Obj;
  if (isNumber(node.start) && isNumber(node.end)) return [node.start, node.end];
  const span = node.span as Obj | undefined;
  if (span && isNumber(span.start) && isNumber(span.end)) return [span.start, span.end];
  return null;
}

/** Finds the path of the deepest node whose range contains `offset`. */
function locate(value: unknown, path: string, offset: number, map: OffsetMap, best: { path: string }): void {
  if (typeof value !== 'object' || value === null) return;
  const range = rangeOf(value);
  if (range) {
    if (offset < map(range[0]) || offset > map(range[1])) return;
    best.path = path;
  }
  for (const [name, child] of Object.entries(value)) {
    locate(child, `${path}/${name}`, offset, map, best);
  }
}

interface Ctx {
  map: OffsetMap;
  cursorPath: string;
  onSelect: (selection: Selection) => void;
}

function Node({ name, value, path, ctx }: { name: string; value: unknown; path: string; ctx: Ctx }) {
  const onPath = ctx.cursorPath === path || ctx.cursorPath.startsWith(`${path}/`);
  const [open, setOpen] = useState(path === ROOT);

  // Open ancestors of the cursor location so tree navigation follows the editor.
  useEffect(() => {
    // oxlint-disable-next-line react/set-state-in-effect
    if (onPath) setOpen(true);
  }, [onPath, ctx.cursorPath]);

  if (typeof value !== 'object' || value === null) {
    return (
      <div className="row leaf">
        <span className="key">{name}</span>: {JSON.stringify(value)}
      </div>
    );
  }

  const range = rangeOf(value);
  const entries = Object.entries(value);
  const node = value as Obj;
  const label = Array.isArray(value) ? `[${value.length}]` : String(node.type ?? node.kind ?? '{...}');
  const focused = ctx.cursorPath === path;

  const select = () => {
    if (range) ctx.onSelect({ from: ctx.map(range[0]), to: ctx.map(range[1]) });
  };

  return (
    <div className="node">
      <div
        className={`row node-row${focused ? ' cursor' : ''}${onPath ? ' on-path' : ''}`}
        onClick={select}
      >
        <button
          type="button"
          className="toggle"
          aria-label={open ? 'Collapse node' : 'Expand node'}
          onClick={(event) => {
            event.stopPropagation();
            setOpen((previous) => !previous);
          }}
        >
          {open ? '▾' : '▸'}
        </button>
        <span className="key">{name}</span>: {label}
        {range && <span className="muted"> {range[0]}..{range[1]}</span>}
      </div>
      {open && (
        <div className="children">
          {entries.slice(0, MAX_CHILDREN).map(([childName, child]) => (
            <Node key={childName} name={childName} value={child} path={`${path}/${childName}`} ctx={ctx} />
          ))}
          {entries.length > MAX_CHILDREN && (
            <div className="muted">... {entries.length - MAX_CHILDREN} more</div>
          )}
        </div>
      )}
    </div>
  );
}

interface Props {
  api: ApiState<ParseData>;
  code: string;
  cursor: number;
  onSelect: (selection: Selection) => void;
}

export function ParserTab({ api, code, cursor, onSelect }: Props) {
  const [view, setView] = useState<ParserView>('tree');
  const [copied, setCopied] = useState(false);
  const map = useMemo(() => byteToUtf16(code), [code]);

  const cursorPath = useMemo(() => {
    if (api.data === undefined) return '';
    const best = { path: '' };
    locate(api.data, ROOT, cursor, map, best);
    return best.path;
  }, [api.data, cursor, map]);

  const ctx = useMemo<Ctx>(() => ({ map, cursorPath, onSelect }), [map, cursorPath, onSelect]);
  const json = useMemo(() => (api.data === undefined ? '' : JSON.stringify(api.data, null, 2)), [api.data]);
  const errors = api.data?.errors ?? [];

  const copyJson = async () => {
    try {
      await navigator.clipboard.writeText(json);
      setCopied(true);
      setTimeout(() => setCopied(false), 1500);
    } catch {
      setCopied(false);
    }
  };

  return (
    <div className="tab">
      <div className="subbar">
        <div className="subtabs">
          <button type="button" className={view === 'tree' ? 'active' : ''} onClick={() => setView('tree')}>
            tree
          </button>
          <button type="button" className={view === 'json' ? 'active' : ''} onClick={() => setView('json')}>
            JSON
          </button>
        </div>
        <span className="muted">
          {api.loading ? 'running... ' : ''}
          {api.ms !== undefined && `${api.ms} ms`}
          {errors.length > 0 && ` - ${errors.length} parse error(s)`}
        </span>
        {view === 'json' && api.data !== undefined && (
          <button type="button" className="link-button" onClick={copyJson}>
            {copied ? 'copied' : 'copy JSON'}
          </button>
        )}
      </div>
      {api.error && <pre className="error">{api.error}</pre>}
      {errors.map((error, index) => (
        <div
          key={index}
          className="row error"
          onClick={() => {
            if (error.span) onSelect({ from: map(error.span.start), to: map(error.span.end) });
          }}
        >
          <span className="pos">
            {error.span ? `${error.span.start}..${error.span.end}` : 'error'}
          </span>
          {error.message}
        </div>
      ))}
      {api.data !== undefined &&
        (view === 'tree' ? (
          <Node name="result" value={api.data} path={ROOT} ctx={ctx} />
        ) : (
          <pre className="json">{json}</pre>
        ))}
    </div>
  );
}
