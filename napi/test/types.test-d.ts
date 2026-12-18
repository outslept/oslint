import oxstyle, { formatters, lint, resolveConfig } from "../src-js/index.js";
import type {
  CacheStrategy,
  FixOption,
  Formatter,
  FormatterName,
  LintResult,
  LinterOptions,
  LinterResult,
  ResolveConfigOptions,
  StylelintConfig,
  TextRange,
  Warning,
  WarningSeverity,
  WarningStylelintType,
} from "../src-js/index.js";

declare const options: LinterOptions;
const linted: Promise<LinterResult> = lint(options);
const defaultLint: typeof lint = oxstyle.lint;
const customFormatter: Promise<Formatter> = formatters.compact;
const config: Promise<StylelintConfig | undefined> = resolveConfig("a.css", {
  cwd: ".",
  config: { rules: {} },
});
void linted;
void defaultLint;
void customFormatter;
void config;

const formatterName: FormatterName = "json";
const fixOption: FixOption = "lax";
const cacheStrategy: CacheStrategy = "content";
const severity: WarningSeverity = "warning";
const stylelintType: WarningStylelintType = "parseError";
const range: TextRange = [0, 4];
const resolveOptions: ResolveConfigOptions = {
  cwd: ".",
  configBasedir: ".",
  configFile: "stylelint.config.json",
  config: { rules: {} },
};
const resolvedOptions: LinterOptions = {
  code: "a {}",
  config: { rules: {} },
  formatter: formatterName,
  fix: fixOption,
  cacheStrategy,
  files: ["**/*.css"],
  ignorePath: ["vendor/**"],
  maxWarnings: 0,
};
void resolveOptions;
void resolvedOptions;

const warning: Warning = {
  line: 1,
  column: 1,
  rule: "block-no-empty",
  severity,
  text: "Unexpected empty block (block-no-empty)",
  fix: { range, text: "" },
  stylelintType,
};
const result: LintResult = {
  deprecations: [],
  invalidOptionWarnings: [],
  parseErrors: [],
  errored: true,
  warnings: [warning],
};
void result;

// @ts-expect-error formatter must be one of the built-in names
void lint({ formatter: "github" });
// @ts-expect-error fix only accepts a boolean, "strict" or "lax"
void lint({ fix: "always" });
// @ts-expect-error cacheStrategy only accepts "metadata" or "content"
void lint({ cacheStrategy: "files" });
// @ts-expect-error unknown options are rejected by TypeScript
void lint({ notAnOption: true });
// @ts-expect-error resolveConfig only accepts its documented options
void resolveConfig("a.css", { unknown: true });
// @ts-expect-error warning severity is limited to "warning" or "error"
void ({ line: 1, column: 1, rule: "x", severity: "info", text: "x" } satisfies Warning);
// @ts-expect-error constructors require the documented result arrays
void ({ errored: false, warnings: [] } satisfies LintResult);
