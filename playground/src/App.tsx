import { useEffect, useMemo, useState } from 'react';
import { useApi, type LintData } from './api';
import { compare } from './compare';
import { Editor } from './Editor';
import { toMarkers } from './markers';
import type { Selection } from './offsets';
import { OptionsPanel } from './OptionsPanel';
import {
  parseConfig,
  readHash,
  requestOptions,
  SYNTAXES,
  TABS,
  writeHash,
  type FixMode,
  type State,
  type Syntax,
} from './state';
import { CompareTab } from './tabs/CompareTab';
import { LintTab } from './tabs/LintTab';

const monacoLanguage = (syntax: Syntax) => (syntax === 'sass' ? 'scss' : syntax);

export function App() {
  const [state, setState] = useState<State>(readHash);
  const [selection, setSelection] = useState<Selection | null>(null);
  const [configTarget, setConfigTarget] = useState<'stylelint' | 'oxstyle'>('stylelint');

  const patch = (changes: Partial<State>) => setState((previous) => ({ ...previous, ...changes }));

  useEffect(() => {
    const timer = setTimeout(() => writeHash(state), 300);
    return () => clearTimeout(timer);
  }, [state]);

  const { code, syntax, fix, fixMode, tab } = state;
  const split = state.oxstyleConfig !== null;
  const editingOxstyle = split && configTarget === 'oxstyle';
  const editedText = editingOxstyle ? state.oxstyleConfig! : state.config;

  const stylelintConfig = useMemo(() => parseConfig(state.config), [state.config]);
  const oxstyleConfig = useMemo(
    () => parseConfig(state.oxstyleConfig ?? state.config),
    [state.oxstyleConfig, state.config],
  );
  const editedConfig = useMemo(() => parseConfig(editedText), [editedText]);
  const lintOptions = useMemo(
    () => requestOptions(state.options, state.fix, state.fixMode),
    [state.options, state.fix, state.fixMode],
  );

  const wantStylelint = tab === 'stylelint' || tab === 'compare';
  const wantOxstyle = tab === 'oxstyle' || tab === 'compare';

  const stylelint = useApi<LintData>(
    'stylelint',
    wantStylelint && stylelintConfig.ok
      ? { code, syntax, config: stylelintConfig.value, options: lintOptions }
      : null,
  );
  const oxstyle = useApi<LintData>(
    'oxstyle',
    wantOxstyle && oxstyleConfig.ok
      ? { code, syntax, config: oxstyleConfig.value, options: lintOptions }
      : null,
  );

  const markers = useMemo(() => {
    if (tab === 'stylelint') return toMarkers(stylelint.data?.warnings ?? []);
    if (tab === 'oxstyle') return toMarkers(oxstyle.data?.warnings ?? []);
    if (tab === 'compare' && stylelint.data && oxstyle.data) {
      const diff = compare(stylelint.data.warnings, oxstyle.data.warnings);
      return [
        ...toMarkers(diff.onlyStylelint, '[stylelint only] '),
        ...toMarkers(diff.onlyOxstyle, '[oxstyle only] '),
      ];
    }
    return [];
  }, [tab, stylelint.data, oxstyle.data]);

  const select = (next: Selection) => setSelection({ ...next });
  const setConfigText = (text: string) =>
    editingOxstyle ? patch({ oxstyleConfig: text }) : patch({ config: text });

  const currentConfigError =
    tab === 'stylelint'
      ? !stylelintConfig.ok && stylelintConfig.error
      : tab === 'oxstyle'
        ? !oxstyleConfig.ok && oxstyleConfig.error
        : tab === 'compare'
          ? (!stylelintConfig.ok && stylelintConfig.error) ||
            (!oxstyleConfig.ok && oxstyleConfig.error)
          : false;

  return (
    <div className="app">
      <section className="left">
        <div className="bar">
          <select value={syntax} onChange={(e) => patch({ syntax: e.target.value as Syntax })}>
            {SYNTAXES.map((name) => (
              <option key={name}>{name}</option>
            ))}
          </select>
          <label>
            <input
              type="checkbox"
              checked={fix}
              onChange={(e) => patch({ fix: e.target.checked })}
            />{' '}
            fix
          </label>
          <select
            value={fixMode}
            disabled={!fix}
            title="fix mode"
            onChange={(e) => patch({ fixMode: e.target.value as FixMode })}
          >
            <option value="strict">strict</option>
            <option value="lax">lax</option>
          </select>
        </div>
        <div className="pane code-pane">
          <Editor
            value={code}
            language={monacoLanguage(syntax)}
            onChange={(next) => patch({ code: next })}
            markers={markers}
            selection={selection}
          />
        </div>
        <OptionsPanel
          options={state.options}
          syntax={syntax}
          onChange={(options) => patch({ options })}
        />
        <div className="bar">
          <b>Config</b>
          <label>
            <input
              type="checkbox"
              checked={split}
              onChange={(e) => {
                if (!e.target.checked) setConfigTarget('stylelint');
                patch({ oxstyleConfig: e.target.checked ? state.config : null });
              }}
            />{' '}
            separate oxstyle config
          </label>
          {split && (
            <select
              value={configTarget}
              onChange={(e) => setConfigTarget(e.target.value as 'stylelint' | 'oxstyle')}
            >
              <option>stylelint</option>
              <option>oxstyle</option>
            </select>
          )}
          {!editedConfig.ok && <span className="error">{editedConfig.error}</span>}
        </div>
        <div className="pane config-pane">
          <Editor
            key={editingOxstyle ? 'oxstyle' : 'stylelint'}
            value={editedText}
            language="json"
            onChange={setConfigText}
          />
        </div>
      </section>

      <section className="right">
        <div className="bar tabs">
          {TABS.map((name) => (
            <button key={name} className={name === tab ? 'active' : ''} onClick={() => patch({ tab: name })}>
              {name}
            </button>
          ))}
        </div>
        <div className="scroll">
          {currentConfigError ? (
            <div className="tab">
              <pre className="error">Config: {currentConfigError}</pre>
            </div>
          ) : (
            <>
              {tab === 'stylelint' && <LintTab api={stylelint} code={code} onSelect={select} />}
              {tab === 'oxstyle' && <LintTab api={oxstyle} code={code} onSelect={select} />}
              {tab === 'compare' && (
                <CompareTab
                  stylelint={stylelint}
                  oxstyle={oxstyle}
                  code={code}
                  fix={fix}
                  onSelect={select}
                />
              )}
            </>
          )}
        </div>
      </section>
    </div>
  );
}
