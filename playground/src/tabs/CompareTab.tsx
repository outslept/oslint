import { useMemo } from 'react';
import type { ApiState, LintData, Warning } from '../api';
import { compare } from '../compare';
import { warningRange, type Selection } from '../offsets';

interface Props {
  stylelint: ApiState<LintData>;
  oslint: ApiState<LintData>;
  code: string;
  fix: boolean;
  onSelect: (selection: Selection) => void;
}

function Section({
  title,
  items,
  code,
  onSelect,
  tone,
}: {
  title: string;
  items: Warning[];
  code: string;
  onSelect: (selection: Selection) => void;
  tone: string;
}) {
  return (
    <>
      <h4>
        {title} ({items.length})
      </h4>
      {items.map((warning, index) => (
        <div key={index} className={`row ${tone}`} onClick={() => onSelect(warningRange(code, warning))}>
          <span className="pos">
            {warning.line}:{warning.column}
          </span>
          {warning.text}
        </div>
      ))}
    </>
  );
}

export function CompareTab({ stylelint, oslint, code, fix, onSelect }: Props) {
  const diff = useMemo(
    () => (stylelint.data && oslint.data ? compare(stylelint.data.warnings, oslint.data.warnings) : null),
    [stylelint.data, oslint.data],
  );
  const loading = stylelint.loading || oslint.loading;

  return (
    <div className="tab">
      <div className="muted">
        {loading ? 'running... ' : ''}
        {stylelint.data && `stylelint ${stylelint.data.version} (${stylelint.ms} ms)`}
        {oslint.data && ` - oslint ${oslint.data.version} (${oslint.ms} ms)`}
      </div>
      {stylelint.error && <pre className="error">stylelint: {stylelint.error}</pre>}
      {oslint.error && <pre className="error">oslint: {oslint.error}</pre>}
      {diff && (
        <>
          <Section title="Only in stylelint" items={diff.onlyStylelint} code={code} onSelect={onSelect} tone="warning" />
          <Section title="Only in oslint" items={diff.onlyOslint} code={code} onSelect={onSelect} tone="warning" />
          <Section title="Same in both" items={diff.both} code={code} onSelect={onSelect} tone="ok" />
          {stylelint.data && oslint.data && (
            <div className="muted">
              warnings: stylelint {stylelint.data.warnings.length} / oslint {oslint.data.warnings.length}
              {' - '}invalid options: stylelint {stylelint.data.invalidOptionWarnings.length} / oslint{' '}
              {oslint.data.invalidOptionWarnings.length}
              {' - '}parse errors: stylelint {stylelint.data.parseErrors.length} / oslint{' '}
              {oslint.data.parseErrors.length}
            </div>
          )}
        </>
      )}
      {fix && stylelint.data && oslint.data && (
        <>
          <h4>Fixed output</h4>
          {stylelint.data.fixed === oslint.data.fixed ? (
            <div className="ok">identical</div>
          ) : (
            <div className="cols">
              <div>
                <b>stylelint</b>
                <pre>{stylelint.data.fixed}</pre>
              </div>
              <div>
                <b>oslint</b>
                <pre>{oslint.data.fixed}</pre>
              </div>
            </div>
          )}
        </>
      )}
    </div>
  );
}
