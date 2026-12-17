import type { ChangeEvent } from 'react';
import { FORMATTERS, type LintOptions, type Syntax } from './state';

interface Props {
  options: LintOptions;
  syntax: Syntax;
  onChange: (next: LintOptions) => void;
}

interface TextFieldProps {
  label: string;
  value: string;
  onChange: (value: string) => void;
  placeholder?: string;
  type?: 'text' | 'number';
  min?: number;
  wide?: boolean;
}

function TextField({ label, value, onChange, placeholder, type = 'text', min, wide }: TextFieldProps) {
  return (
    <label className={`field${wide ? ' wide' : ''}`}>
      <span>{label}</span>
      <input
        type={type}
        min={min}
        value={value}
        placeholder={placeholder}
        onChange={(event: ChangeEvent<HTMLInputElement>) => onChange(event.target.value)}
      />
    </label>
  );
}

interface CheckFieldProps {
  label: string;
  checked: boolean;
  onChange: (checked: boolean) => void;
}

function CheckField({ label, checked, onChange }: CheckFieldProps) {
  return (
    <label className="check">
      <input type="checkbox" checked={checked} onChange={(event) => onChange(event.target.checked)} />
      {label}
    </label>
  );
}

export function OptionsPanel({ options, syntax, onChange }: Props) {
  const set = <K extends keyof LintOptions>(key: K, value: LintOptions[K]) =>
    onChange({ ...options, [key]: value });

  return (
    <details className="options" open>
      <summary>Options</summary>
      <div className="options-grid">
        <TextField
          label="filename"
          value={options.codeFilename}
          placeholder={`input.${syntax}`}
          onChange={(value) => set('codeFilename', value)}
        />
        <TextField
          label="custom syntax"
          value={options.customSyntax}
          placeholder={`auto (${syntax})`}
          onChange={(value) => set('customSyntax', value)}
        />
        <label className="field">
          <span>formatter</span>
          <select
            value={options.formatter}
            onChange={(event) => set('formatter', event.target.value as LintOptions['formatter'])}
          >
            {FORMATTERS.map((name) => (
              <option key={name}>{name}</option>
            ))}
          </select>
        </label>
        <label className="field">
          <span>color</span>
          <select
            value={options.color}
            onChange={(event) => set('color', event.target.value as LintOptions['color'])}
          >
            <option value="auto">auto</option>
            <option value="on">on</option>
            <option value="off">off</option>
          </select>
        </label>
        <TextField
          label="max warnings"
          type="number"
          min={0}
          value={options.maxWarnings}
          onChange={(value) => set('maxWarnings', value)}
        />
        <TextField
          label="suppress location"
          value={options.suppressLocation}
          onChange={(value) => set('suppressLocation', value)}
        />
        <TextField
          label="suppress rules"
          value={options.suppressRule}
          placeholder="rule-a, rule-b"
          onChange={(value) => set('suppressRule', value)}
        />
        <TextField
          label="cwd"
          value={options.cwd}
          onChange={(value) => set('cwd', value)}
        />
        <TextField
          label="config basedir"
          value={options.configBasedir}
          onChange={(value) => set('configBasedir', value)}
        />
        <TextField
          label="ignore path"
          value={options.ignorePath}
          onChange={(value) => set('ignorePath', value)}
        />
        <TextField
          label="cache location"
          value={options.cacheLocation}
          onChange={(value) => set('cacheLocation', value)}
        />
        <TextField
          label="cache strategy"
          value={options.cacheStrategy}
          placeholder="metadata"
          onChange={(value) => set('cacheStrategy', value)}
        />
        <label className="field wide">
          <span>ignore patterns</span>
          <textarea
            rows={2}
            value={options.ignorePattern}
            placeholder="one glob per line"
            onChange={(event) => set('ignorePattern', event.target.value)}
          />
        </label>
        <div className="checks">
          <CheckField label="validate" checked={options.validate} onChange={(v) => set('validate', v)} />
          <CheckField
            label="computeEditInfo"
            checked={options.computeEditInfo}
            onChange={(v) => set('computeEditInfo', v)}
          />
          <CheckField label="quiet" checked={options.quiet} onChange={(v) => set('quiet', v)} />
          <CheckField
            label="ignoreDisables"
            checked={options.ignoreDisables}
            onChange={(v) => set('ignoreDisables', v)}
          />
          <CheckField
            label="allowEmptyInput"
            checked={options.allowEmptyInput}
            onChange={(v) => set('allowEmptyInput', v)}
          />
          <CheckField
            label="disableDefaultIgnores"
            checked={options.disableDefaultIgnores}
            onChange={(v) => set('disableDefaultIgnores', v)}
          />
          <CheckField
            label="quietDeprecationWarnings"
            checked={options.quietDeprecationWarnings}
            onChange={(v) => set('quietDeprecationWarnings', v)}
          />
          <CheckField
            label="reportNeedlessDisables"
            checked={options.reportNeedlessDisables}
            onChange={(v) => set('reportNeedlessDisables', v)}
          />
          <CheckField
            label="reportInvalidScopeDisables"
            checked={options.reportInvalidScopeDisables}
            onChange={(v) => set('reportInvalidScopeDisables', v)}
          />
          <CheckField
            label="reportDescriptionlessDisables"
            checked={options.reportDescriptionlessDisables}
            onChange={(v) => set('reportDescriptionlessDisables', v)}
          />
          <CheckField
            label="reportUnscopedDisables"
            checked={options.reportUnscopedDisables}
            onChange={(v) => set('reportUnscopedDisables', v)}
          />
          <CheckField label="cache" checked={options.cache} onChange={(v) => set('cache', v)} />
          <CheckField
            label="suppressAll"
            checked={options.suppressAll}
            onChange={(v) => set('suppressAll', v)}
          />
        </div>
      </div>
    </details>
  );
}
