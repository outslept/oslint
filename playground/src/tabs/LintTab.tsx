import type { ApiState, LintData } from '../api';
import { warningRange, type Selection } from '../offsets';

interface Props {
  api: ApiState<LintData>;
  code: string;
  onSelect: (selection: Selection) => void;
}

export function LintTab({ api, code, onSelect }: Props) {
  const { data, error, loading, ms } = api;
  return (
    <div className="tab">
      <div className="muted">
        {loading ? 'running... ' : ''}
        {data &&
          `${data.version} - ${ms} ms - ${data.warnings.length} warning(s)` +
            (data.errored ? ' - errored' : '')}
      </div>
      {error && <pre className="error">{error}</pre>}
      {data && (
        <>
          {data.maxWarningsExceeded && (
            <div className="row error">
              max warnings exceeded: {data.maxWarningsExceeded.foundWarnings} &gt;{' '}
              {data.maxWarningsExceeded.maxWarnings}
            </div>
          )}
          {data.warnings.map((warning, index) => (
            <div
              key={index}
              className={`row ${warning.severity}`}
              onClick={() => onSelect(warningRange(code, warning))}
            >
              <span className="pos">
                {warning.line}:{warning.column}
              </span>
              {warning.text}
              {warning.fix && (
                <span className="muted">
                  {' '}
                  [edit {warning.fix.range[0]}..{warning.fix.range[1]} -&gt; {JSON.stringify(warning.fix.text)}]
                </span>
              )}
            </div>
          ))}
          {data.invalidOptionWarnings.length > 0 && (
            <>
              <h4>Invalid option warnings</h4>
              {data.invalidOptionWarnings.map((item, index) => (
                <div key={index} className="row error">
                  {item.text}
                </div>
              ))}
            </>
          )}
          {data.deprecations.length > 0 && (
            <>
              <h4>Deprecations</h4>
              {data.deprecations.map((item, index) => (
                <div key={index} className="row">
                  {item.text}
                </div>
              ))}
            </>
          )}
          {data.parseErrors.length > 0 && (
            <>
              <h4>Parse errors</h4>
              <pre>{JSON.stringify(data.parseErrors, null, 2)}</pre>
            </>
          )}
          {data.fixed !== null && (
            <>
              <h4>Fixed output</h4>
              <pre>{data.fixed}</pre>
            </>
          )}
          {data.report && (
            <details className="report">
              <summary>Report</summary>
              <pre>{data.report}</pre>
            </details>
          )}
        </>
      )}
    </div>
  );
}
