import { useMemo } from 'react';
import type { ApiState, LintData, Warning } from '../api';
import { compare } from '../compare';
import { warningRange, type Selection } from '../offsets';

interface Props {
  stylelint: ApiState<LintData>;
  oxstyle: ApiState<LintData>;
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

export function CompareTab({ stylelint, oxstyle, code, fix, onSelect }: Props) {
  const diff = useMemo(
    () => (stylelint.data && oxstyle.data ? compare(stylelint.data.warnings, oxstyle.data.warnings) : null),
    [stylelint.data, oxstyle.data],
  );
  const loading = stylelint.loading || oxstyle.loading;

  return (
    <div className="tab">
      <div className="muted">
        {loading ? 'running... ' : ''}
        {stylelint.data && `stylelint ${stylelint.data.version} (${stylelint.ms} ms)`}
        {oxstyle.data && ` - oxstyle ${oxstyle.data.version} (${oxstyle.ms} ms)`}
      </div>
      {stylelint.error && <pre className="error">stylelint: {stylelint.error}</pre>}
      {oxstyle.error && <pre className="error">oxstyle: {oxstyle.error}</pre>}
      {diff && (
        <>
          <Section title="Only in stylelint" items={diff.onlyStylelint} code={code} onSelect={onSelect} tone="warning" />
          <Section title="Only in oxstyle" items={diff.onlyOxstyle} code={code} onSelect={onSelect} tone="warning" />
          <Section title="Same in both" items={diff.both} code={code} onSelect={onSelect} tone="ok" />
          {stylelint.data && oxstyle.data && (
            <div className="muted">
              warnings: stylelint {stylelint.data.warnings.length} / oxstyle {oxstyle.data.warnings.length}
              {' - '}invalid options: stylelint {stylelint.data.invalidOptionWarnings.length} / oxstyle{' '}
              {oxstyle.data.invalidOptionWarnings.length}
              {' - '}parse errors: stylelint {stylelint.data.parseErrors.length} / oxstyle{' '}
              {oxstyle.data.parseErrors.length}
            </div>
          )}
        </>
      )}
      {fix && stylelint.data && oxstyle.data && (
        <>
          <h4>Fixed output</h4>
          {stylelint.data.fixed === oxstyle.data.fixed ? (
            <div className="ok">identical</div>
          ) : (
            <div className="cols">
              <div>
                <b>stylelint</b>
                <pre>{stylelint.data.fixed}</pre>
              </div>
              <div>
                <b>oxstyle</b>
                <pre>{oxstyle.data.fixed}</pre>
              </div>
            </div>
          )}
        </>
      )}
    </div>
  );
}
