import oxstyle, { formatters, lint, resolveConfig } from "../src-js/index.js";
import type {
  CacheStrategy,
  ConfigOverride,
  DisableSettings,
  FixMode,
  FixOption,
  Formatter,
  FormatterName,
  FormatterOption,
  Formatters,
  LanguageOptions,
  LintResult,
  LinterOptions,
  LinterResult,
  OneOrMany,
  PublicApi,
  ReferenceFiles,
  ResolveConfigOptions,
  RuleSecondaryOptions,
  RuleSetting,
  Rules,
  Severity,
  StringOrRegex,
  StylelintConfig,
  StylelintWarningType,
  SyntaxName,
  TextRange,
  Warning,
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
const fixMode: FixMode = "lax";
const fixOption: FixOption = "strict";
const cacheStrategy: CacheStrategy = "content";
const syntaxName: SyntaxName = "postcss-sass";
const severity: Severity = "warning";
const stylelintType: StylelintWarningType = "parseError";
const range: TextRange = [0, 4];
const oneOrMany: OneOrMany<string> = ["color", "background"];
const pattern: StringOrRegex = /^--/;
void oneOrMany;
void pattern;

const secondary: RuleSecondaryOptions = {
  severity: "warning",
  message: "Custom message",
  url: "https://example.com/rule",
  reportDisables: true,
  disableFix: true,
};
void secondary;

const setting: RuleSetting<
  "short" | "long",
  { ignoreProperties: OneOrMany<StringOrRegex> }
> = ["short", { severity: "warning", ignoreProperties: "color" }];
void setting;

const rules: Rules = {
  "alpha-value-notation": "percentage",
  "block-no-empty": [true, { ignore: ["comments"], severity: "warning" }],
  "color-hex-length": "short",
  "custom-property-pattern": null,
  "max-nesting-depth": [2, { ignore: ["pseudo-classes"] }],
  "scss/at-else-empty-line-before": "never",
  "custom/unknown-rule": true,
  "custom/null-rule": null,
};
void rules;

const override: ConfigOverride = {
  files: ["*.scss", "src/**"],
  name: "scss",
  rules: { "color-hex-length": "long" },
  defaultSeverity: "warning",
};
void override;

const disableSettings: DisableSettings[] = [
  true,
  { except: ["color-named"], severity: "warning" },
  [true],
  [false, { except: /^scss\// }],
];
void disableSettings;

const languageOptions: LanguageOptions = {
  syntax: {
    atRules: {
      "custom-rule": {
        comment: "Custom at-rule.",
        prelude: "<declaration-value>?",
        descriptors: { foo: "<number>" },
      },
    },
    cssWideKeywords: ["my-keyword"],
    properties: { "my-property": "<length>" },
    types: { "my-type": "<number>" },
    units: { custom: "px" },
  },
  directionality: { block: "top-to-bottom", inline: "left-to-right" },
};
void languageOptions;

const referenceFiles: ReferenceFiles = { files: ["src/**/*.css"] };
const referenceFilesForms: ReferenceFiles[] = [
  "src/tokens.css",
  ["src/a.css", "src/b.css"],
  { files: ["src/**/*.css"] },
];
void referenceFiles;
void referenceFilesForms;

const fullConfig: StylelintConfig = {
  $schema: "https://example.com/schema.json",
  $import: ["./base.json"],
  extends: ["stylelint-config-standard", { rules: { "block-no-empty": null } }],
  plugins: ["stylelint-scss"],
  ignoreFiles: ["dist/**"],
  defaultSeverity: "warning",
  reportNeedlessDisables: [true, { except: ["color-named"] }],
  reportInvalidScopeDisables: { severity: "warning" },
  reportDescriptionlessDisables: false,
  reportUnscopedDisables: [true, { except: /^scss\// }],
  configurationComment: "custom-disable",
  quiet: false,
  formatter: "json",
  maxWarnings: 10,
  customSyntax: "scss",
  processors: [],
  referenceFiles,
  languageOptions,
  allowEmptyInput: true,
  cache: false,
  fix: true,
  computeEditInfo: true,
  validate: true,
  rules,
  overrides: [override],
};
void fullConfig;

const resolveOptions: ResolveConfigOptions = {
  cwd: ".",
  configBasedir: ".",
  configFile: "stylelint.config.json",
  config: { rules: {} },
};
void resolveOptions;

const customFormatterOption: FormatterOption = (results) => JSON.stringify(results);
const promisedFormatter: FormatterOption = formatters.json;
const resolvedOptions: LinterOptions = {
  code: "a {}",
  codeFilename: "a.css",
  config: fullConfig,
  formatter: customFormatterOption,
  fix: fixOption,
  cacheStrategy,
  files: ["**/*.css"],
  globbyOptions: { ignore: ["vendor/**"] },
  ignorePath: ["vendor/**"],
  ignorePattern: ["**/*.min.css"],
  maxWarnings: 0,
  customSyntax: syntaxName,
};
const promisedOptions: LinterOptions = { code: "a {}", formatter: promisedFormatter };
void resolvedOptions;
void promisedOptions;
void fixMode;

const api: PublicApi = {
  version: oxstyle.version,
  lint,
  resolveConfig,
  formatters,
};
void api;
const builtinFormatters: Formatters = formatters;
void builtinFormatters;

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

const resultMetadata: LinterResult["ruleMetadata"] = {
  "block-no-empty": { url: "https://stylelint.io/user-guide/rules/block-no-empty" },
};
void resultMetadata;

// @ts-expect-error lint requires an options object
void lint();
// @ts-expect-error lint options cannot be null
void lint(null);
// @ts-expect-error formatter must be a built-in name or formatter function
void lint({ formatter: "github" });
// @ts-expect-error fix only accepts a boolean, "strict" or "lax"
void lint({ fix: "always" });
// @ts-expect-error cacheStrategy only accepts "metadata" or "content"
void lint({ cacheStrategy: "files" });
// @ts-expect-error customSyntax only accepts built-in syntax names
void lint({ customSyntax: "postcss-html" });
// @ts-expect-error unknown options are rejected by TypeScript
void lint({ notAnOption: true });
// @ts-expect-error resolveConfig requires a file path
void resolveConfig();
// @ts-expect-error resolveConfig only accepts its documented options
void resolveConfig("a.css", { unknown: true });
// @ts-expect-error warning severity is limited to "warning" or "error"
void ({ line: 1, column: 1, rule: "x", severity: "info", text: "x" } satisfies Warning);
// @ts-expect-error constructors require the documented result arrays
void ({ errored: false, warnings: [] } satisfies LintResult);

// @ts-expect-error color-hex-length only accepts "short" or "long"
const badColorRule: Rules = { "color-hex-length": "medium" };
// @ts-expect-error block-no-empty only accepts the primary option true
const badBlockRule: Rules = { "block-no-empty": false };
// @ts-expect-error block-no-empty only ignores comments
const badBlockIgnore: Rules = { "block-no-empty": [true, { ignore: ["nested"] }] };
// @ts-expect-error unknown secondary options are rejected for typed rules
const badSecondary: Rules = { "color-hex-length": ["short", { unknown: true }] };
// @ts-expect-error severity must be "warning" or "error"
const badSeverity: Rules = { "color-hex-length": ["short", { severity: "info" }] };
// @ts-expect-error max-nesting-depth takes a number primary option
const badMaxDepth: Rules = { "max-nesting-depth": "two" };
// @ts-expect-error overrides require files
const badOverride: ConfigOverride = { rules: { "block-no-empty": true } };
// @ts-expect-error languageOptions directionality has a closed set of values
const badDirectionality: LanguageOptions = { directionality: { block: "diagonal" } };
// @ts-expect-error disable report settings only allow booleans, options or tuples
const badDisable: DisableSettings = "yes";
// @ts-expect-error customSyntax is a closed set of built-in names
const badSyntax: StylelintConfig = { customSyntax: "postcss-html" };
// @ts-expect-error extends only accepts locators or config objects
const badExtends: StylelintConfig = { extends: 42 };
void badColorRule;
void badBlockRule;
void badBlockIgnore;
void badSecondary;
void badSeverity;
void badMaxDepth;
void badOverride;
void badDirectionality;
void badDisable;
void badSyntax;
void badExtends;
