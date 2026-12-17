import MonacoEditor, { type Monaco, type OnMount } from '@monaco-editor/react';
import type { editor } from 'monaco-editor';
import { useEffect, useRef, useState } from 'react';
import type { Selection } from './offsets';

interface Props {
  value: string;
  language: string;
  onChange?: (value: string) => void;
  markers?: editor.IMarkerData[];
  /** Pass a new object to move the selection, even to the same range. */
  selection?: Selection | null;
  onCursor?: (offset: number) => void;
  readOnly?: boolean;
}

export function Editor({ value, language, onChange, markers, selection, onCursor, readOnly }: Props) {
  const editorRef = useRef<editor.IStandaloneCodeEditor | null>(null);
  const monacoRef = useRef<Monaco | null>(null);
  const cursorRef = useRef(onCursor);
  const [ready, setReady] = useState(false);

  useEffect(() => {
    cursorRef.current = onCursor;
  }, [onCursor]);

  const onMount: OnMount = (instance, monaco) => {
    editorRef.current = instance;
    monacoRef.current = monaco;
    instance.onDidChangeCursorPosition(() => {
      const model = instance.getModel();
      const position = instance.getPosition();
      if (model && position) cursorRef.current?.(model.getOffsetAt(position));
    });
    setReady(true);
  };

  useEffect(() => {
    if (!ready) return;
    const model = editorRef.current!.getModel();
    if (model) monacoRef.current!.editor.setModelMarkers(model, 'playground', markers ?? []);
  }, [ready, markers]);

  useEffect(() => {
    if (!ready || !selection) return;
    const instance = editorRef.current!;
    const model = instance.getModel();
    if (!model) return;
    const from = model.getPositionAt(selection.from);
    const to = model.getPositionAt(selection.to);
    const range = new (monacoRef.current!.Range)(from.lineNumber, from.column, to.lineNumber, to.column);
    instance.setSelection(range);
    instance.revealRangeInCenterIfOutsideViewport(range);
  }, [ready, selection]);

  return (
    <MonacoEditor
      height="100%"
      language={language}
      value={value}
      onChange={(next) => onChange?.(next ?? '')}
      onMount={onMount}
      options={{
        minimap: { enabled: false },
        automaticLayout: true,
        scrollBeyondLastLine: false,
        readOnly,
        fontSize: 13,
      }}
    />
  );
}
