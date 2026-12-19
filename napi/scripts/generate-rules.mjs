// Generates src-js/rules.d.ts from Stylelint's `CoreRules` type and the rule
// reference comments in the Rust rule modules.
//
// Run from `napi/` when the pinned Stylelint package is installed in
// `tasks/bench-linter` (or pass the path to `stylelint/types/stylelint/index.d.ts`):
//
//   node scripts/generate-rules.mjs [path/to/stylelint/index.d.ts]

import { existsSync, readFileSync, readdirSync, statSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const require = createRequire(import.meta.url);
const ts = require("typescript");

const scriptDir = dirname(fileURLToPath(import.meta.url));
const napiDir = resolve(scriptDir, "..");
const repoRoot = resolve(napiDir, "..");

function findStylelintTypes() {
  const candidates = [
    process.argv[2],
    resolve(
      repoRoot,
      "tasks/bench-linter/node_modules/stylelint/types/stylelint/index.d.ts",
    ),
    resolve(
      repoRoot,
      "tasks/conformance/repos/stylelint/types/stylelint/index.d.ts",
    ),
    resolve(napiDir, "node_modules/stylelint/types/stylelint/index.d.ts"),
  ].filter(Boolean);
  const found = candidates.find((candidate) => existsSync(candidate));
  if (!found) {
    throw new Error(
      "Stylelint's types/stylelint/index.d.ts was not found; pass its path as the first argument",
    );
  }
  return found;
}

function stylelintVersion(typesPath) {
  const packageJson = resolve(dirname(typesPath), "../../package.json");
  if (!existsSync(packageJson)) return "unknown";
  return JSON.parse(readFileSync(packageJson, "utf8")).version ?? "unknown";
}

function extractCoreRules(typesPath) {
  const source = ts.createSourceFile(
    typesPath,
    readFileSync(typesPath, "utf8"),
    ts.ScriptTarget.Latest,
    true,
  );
  let coreRules;
  const visit = (node) => {
    if (ts.isTypeAliasDeclaration(node) && node.name.text === "CoreRules") {
      coreRules = node;
      return;
    }
    ts.forEachChild(node, visit);
  };
  visit(source);
  if (!coreRules || !ts.isTypeLiteralNode(coreRules.type)) {
    throw new Error("CoreRules type alias was not found in Stylelint's types");
  }

  const normalize = (node) =>
    node
      .getText(source)
      .replace(/\s+/g, " ")
      .replace(/<\s*(?:\|\s*)?/g, "<")
      .replace(/\s+>/g, ">")
      .trim();
  const rules = new Map();
  for (const member of coreRules.type.members) {
    if (!ts.isPropertySignature(member) || !member.type) continue;
    const name = normalize(member.name).replace(/^['"]|['"]$/g, "");
    const type = member.type;
    if (!ts.isTypeReferenceNode(type) || !ts.isIdentifier(type.typeName)) {
      throw new Error(`Unexpected CoreRules entry for ${name}`);
    }
    const helper = type.typeName.text;
    const args = type.typeArguments ?? [];
    let primary;
    let secondary;
    switch (helper) {
      case "CoreRule":
      case "NotationRule":
        primary = args[0] ? normalize(args[0]) : null;
        secondary = args[1] ? normalize(args[1]) : null;
        break;
      case "PatternRule":
        primary = "StringOrRegex";
        secondary = args[0] ? normalize(args[0]) : null;
        break;
      case "MaxRule":
        primary = "number";
        secondary = args[0] ? normalize(args[0]) : null;
        break;
      default:
        throw new Error(`Unexpected CoreRules helper ${helper} for ${name}`);
    }
    if (!primary) throw new Error(`Missing primary option type for ${name}`);
    const setting =
      !secondary || secondary === "{}"
        ? `RuleSetting<${primary}>`
        : `RuleSetting<${primary}, ${secondary}>`;
    rules.set(name, setting);
  }
  return rules;
}

function rustRuleFiles(dir) {
  const out = [];
  for (const entry of readdirSync(dir)) {
    const path = join(dir, entry);
    if (statSync(path).isDirectory()) out.push(...rustRuleFiles(path));
    else if (entry.endsWith(".rs")) out.push(path);
  }
  return out;
}

function extractRustRuleDocs() {
  const docs = new Map();
  const root = resolve(repoRoot, "crates/oxstyle/src/rules");
  for (const file of rustRuleFiles(root)) {
    const lines = readFileSync(file, "utf8").split(/\r?\n/);
    for (let index = 0; index < lines.length; index++) {
      if (!lines[index].includes("define_oxstyle_rule!")) continue;
      const docLines = [];
      let name = null;
      for (let next = index + 1; next < lines.length; next++) {
        const line = lines[next];
        const doc = line.match(/^\s*\/\/\/\s?(.*)$/);
        if (doc) {
          docLines.push(doc[1]);
          continue;
        }
        const ruleName = line.match(/^\s*"([^"]+)"\s*,/);
        if (ruleName) {
          name = ruleName[1];
          break;
        }
        if (/^\s*(?:pub\s+)?struct\s/.test(line)) break;
      }
      if (!name) continue;
      const summary = docLines.map((line) => line.trim()).find(Boolean) ?? "";
      const referenceLine = docLines.find((line) => /Reference:/.test(line)) ?? "";
      const reference =
        referenceLine.match(/<(https?:\/\/[^>]+)>/)?.[1] ??
        docLines.join("\n").match(/(https?:\/\/[^\s)]+)/)?.[1] ??
        null;
      docs.set(name, { summary, reference });
    }
  }
  return docs;
}

function escapeJSDoc(text) {
  return text.replace(/\*\//g, "*\\/");
}

function ruleDoc(name, docs) {
  const { summary, reference } = docs.get(name) ?? { summary: "", reference: null };
  const lines = [];
  if (summary) lines.push(`  /**`, `   * ${escapeJSDoc(summary)}`);
  if (reference) {
    if (summary) lines.push("   *");
    lines.push(`   * @see ${reference}`);
  }
  if (lines.length === 0) return [];
  lines.push(`   */`);
  return lines;
}

const typesPath = findStylelintTypes();
const version = stylelintVersion(typesPath);
const coreRules = extractCoreRules(typesPath);
const rustDocs = extractRustRuleDocs();
const rustNames = [...rustDocs.keys()].sort();

const missingDocs = rustNames.filter((name) => !rustDocs.get(name)?.summary);
if (missingDocs.length > 0) {
  throw new Error(`Rule summaries missing for: ${missingDocs.join(", ")}`);
}
const missingCoreRules = [...coreRules.keys()].filter((name) => !rustDocs.has(name));
if (missingCoreRules.length > 0) {
  throw new Error(
    `Stylelint rules missing from crates/oxstyle/src/rules: ${missingCoreRules.join(", ")}`,
  );
}

const lines = [
  "/**",
  ` * Rule configuration types for oxstyle, generated from Stylelint ${version} CoreRules`,
  " * and the rule reference comments in crates/oxstyle/src/rules.",
  " *",
  " * Generated by scripts/generate-rules.mjs. Do not edit by hand.",
  " */",
  "",
  "/** Severity of a reported problem. */",
  "export type Severity = 'warning' | 'error'",
  "",
  "/** One value or a list of values. */",
  "export type OneOrMany<T> = T | T[]",
  "",
  "/** A string or a regular expression pattern used to match names or values. */",
  "export type StringOrRegex = string | RegExp",
  "",
  "/** Universal secondary options accepted by every rule. */",
  "export interface RuleSecondaryOptions {",
  "  /**",
  "   * Severity of the problems reported by this rule.",
  "   *",
  "   * Overrides the config's `defaultSeverity`; defaults to `\"error\"` when neither is set.",
  "   */",
  "  severity?: Severity",
  "  /**",
  "   * Custom message for the problems reported by this rule.",
  "   *",
  "   * A string replaces the message template. An object maps message keys to templates;",
  "   * only the string form is applied, keyed messages are accepted but ignored (D8).",
  "   */",
  "  message?: string | Record<string, string>",
  "  /** Documentation URL attached to warnings reported by this rule. */",
  "  url?: string",
  "  /** Report `oxstyle-disable` comments that suppress this rule (`stylelint-disable` is also supported). */",
  "  reportDisables?: boolean",
  "  /** Disable autofix for this rule while still reporting its problems. */",
  "  disableFix?: boolean",
  "}",
  "",
  "/**",
  " * A rule's configuration value.",
  " *",
  " * - `null` turns the rule off. In a configuration that extends another one, it also removes",
  " *   the inherited setting.",
  " * - A primary option value configures the rule.",
  " * - `[primary]` is equivalent to `primary`.",
  " * - `[primary, secondary]` adds rule-specific secondary options and the universal",
  " *   `RuleSecondaryOptions` such as `severity` or `message`. Every rule-specific",
  " *   secondary property is optional.",
  " *",
  " * @example",
  " * ```json",
  " * {",
  " *   \"rules\": {",
  " *     \"block-no-empty\": true,",
  " *     \"color-hex-length\": [\"short\", { \"severity\": \"warning\" }],",
  " *     \"custom-property-pattern\": null",
  " *   }",
  " * }",
  " * ```",
  " */",
  "export type RuleSetting<Primary = unknown, Secondary extends object = {}> =",
  "  | null",
  "  | Primary",
  "  | [Primary]",
  "  | [Primary, RuleSecondaryOptions & Partial<Secondary>]",
  "",
  "/**",
  " * Rule settings keyed by rule name.",
  " *",
  " * Every built-in Stylelint rule, stylelint-scss, stylelint-less and stylelint-order rule is",
  " * listed with its reference summary. Standard rules carry typed primary and secondary options;",
  " * plugin rule entries and other rule names accept a generic `RuleSetting`.",
  " */",
  "export interface Rules {",
];

for (const name of rustNames) {
  lines.push(...ruleDoc(name, rustDocs));
  const type = coreRules.get(name) ?? "RuleSetting";
  lines.push(`  '${name}'?: ${type}`);
}

lines.push("  [ruleName: string]: RuleSetting | undefined", "}", "");

const output = lines.join("\n");
writeFileSync(resolve(napiDir, "src-js/rules.d.ts"), output);
console.log(
  `Wrote src-js/rules.d.ts: ${rustNames.length} rules (${coreRules.size} typed core rules, Stylelint ${version})`,
);
