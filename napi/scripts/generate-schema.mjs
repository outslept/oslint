// Generates `configuration_schema.json` from the public TypeScript declarations
// (`src-js/header.d.ts` and `src-js/rules.d.ts`) and the rule reference comments
// already embedded in `src-js/rules.d.ts`.
//
// Run from `napi/`:
//
//   node scripts/generate-schema.mjs
//   node scripts/generate-schema.mjs --check

import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const require = createRequire(import.meta.url);
const ts = require("typescript");

const scriptDir = dirname(fileURLToPath(import.meta.url));
const napiDir = resolve(scriptDir, "..");
const headerPath = resolve(napiDir, "src-js/header.d.ts");
const rulesPath = resolve(napiDir, "src-js/rules.d.ts");
const schemaPath = resolve(napiDir, "configuration_schema.json");

const FORMATTER_NAMES = ["compact", "json", "string", "tap", "unix", "verbose"];
const SYNTAX_NAMES = [
  "css",
  "postcss",
  "postcss-safe-parser",
  "scss",
  "postcss-scss",
  "sass",
  "sugarss",
  "postcss-sass",
  "less",
  "postcss-less",
];
const DIRECTIONALITY_VALUES = [
  "top-to-bottom",
  "bottom-to-top",
  "left-to-right",
  "right-to-left",
];

function parse(filePath) {
  return ts.createSourceFile(
    filePath,
    readFileSync(filePath, "utf8"),
    ts.ScriptTarget.Latest,
    true,
  );
}

function propertyName(node, sourceFile) {
  if (
    ts.isIdentifier(node)
    || ts.isStringLiteral(node)
    || ts.isNumericLiteral(node)
    || ts.isNoSubstitutionTemplateLiteral(node)
  ) {
    return node.text;
  }
  return node.getText(sourceFile);
}

function docs(description) {
  if (!description) return {};
  return { description, markdownDescription: description };
}

function appendDocs(doc, text) {
  if (!text) return doc;
  if (!doc.description) return docs(text);
  return {
    description: `${doc.description}\n\n${text}`,
    markdownDescription: `${doc.markdownDescription ?? doc.description}\n\n${text}`,
  };
}

function documented(schema, doc) {
  const out = {};
  if (doc.description) out.description = doc.description;
  if (doc.markdownDescription ?? doc.description) {
    out.markdownDescription = doc.markdownDescription ?? doc.description;
  }
  return { ...out, ...schema };
}

function jsDocInfo(node, sourceFile) {
  const doc = node.jsDoc?.[0];
  if (!doc) return {};
  const comment = (ts.getTextOfJSDocComment(doc.comment) ?? "").trim();
  const raw = doc.getText(sourceFile);
  const defaults = [];
  const sees = [];
  for (const match of raw.matchAll(/@(default|see)\s+([^\r\n*]+)/g)) {
    const value = match[2].trim();
    if (match[1] === "default") defaults.push(value);
    else if (!value.startsWith("{@link")) sees.push(value);
  }
  let description = comment;
  if (defaults.length) {
    description += `${description ? "\n\n" : ""}Default: ${defaults.join(", ")}`;
  }
  if (sees.length) {
    description += `${description ? "\n\n" : ""}See ${sees.join("\n")}`;
  }
  return docs(description);
}

function ruleDocs(member, sourceFile) {
  const doc = member.jsDoc?.[0];
  if (!doc) return {};
  const summary = (ts.getTextOfJSDocComment(doc.comment) ?? "").trim();
  const reference = doc.getText(sourceFile).match(/@see\s+(https?:\/\/\S+)/)?.[1];
  if (!reference) return docs(summary);
  return {
    description: `${summary}\n\nSee ${reference}`,
    markdownDescription: `${summary}\n\nSee [Stylelint documentation](${reference})`,
  };
}

function collectHeaderDocs(sourceFile) {
  const interfaces = new Map();
  const aliases = new Map();
  for (const statement of sourceFile.statements) {
    if (ts.isInterfaceDeclaration(statement)) {
      const properties = new Map();
      for (const member of statement.members) {
        if (ts.isPropertySignature(member) && member.name) {
          properties.set(propertyName(member.name, sourceFile), jsDocInfo(member, sourceFile));
        }
      }
      interfaces.set(statement.name.text, {
        doc: jsDocInfo(statement, sourceFile),
        properties,
      });
    } else if (ts.isTypeAliasDeclaration(statement)) {
      aliases.set(statement.name.text, { doc: jsDocInfo(statement, sourceFile) });
    }
  }
  return { interfaces, aliases };
}

const headerSource = parse(headerPath);
const rulesSource = parse(rulesPath);
const headerDocs = collectHeaderDocs(headerSource);

function interfaceDoc(name) {
  return headerDocs.interfaces.get(name)?.doc ?? {};
}

function propertyDoc(interfaceName, property) {
  return headerDocs.interfaces.get(interfaceName)?.properties.get(property) ?? {};
}

function aliasDoc(name) {
  return headerDocs.aliases.get(name)?.doc ?? {};
}

function findInterface(sourceFile, name) {
  for (const statement of sourceFile.statements) {
    if (ts.isInterfaceDeclaration(statement) && statement.name.text === name) {
      return statement;
    }
  }
  throw new Error(`Interface ${name} was not found`);
}

// ---------------------------------------------------------------------------
// Rule option type conversion (the subset of TypeScript types used by Rules).
// ---------------------------------------------------------------------------

function oneOrMany(item) {
  return { anyOf: [item, { type: "array", items: item }] };
}

function unionSchema(node, sourceFile) {
  const branches = [];
  for (const raw of node.types) {
    const branch = convertType(raw, sourceFile);
    if (!branches.some((existing) => JSON.stringify(existing) === JSON.stringify(branch))) {
      branches.push(branch);
    }
  }
  if (branches.length === 1) return branches[0];
  if (branches.every((branch) => branch.type === "string" && Array.isArray(branch.enum))) {
    return { type: "string", enum: branches.flatMap((branch) => branch.enum) };
  }
  if (branches.every((branch) => branch.type === "boolean" && Array.isArray(branch.enum))) {
    return { type: "boolean", enum: branches.flatMap((branch) => branch.enum) };
  }
  if (branches.every((branch) => branch.type === "number" && Array.isArray(branch.enum))) {
    return { type: "number", enum: branches.flatMap((branch) => branch.enum) };
  }
  return { anyOf: branches };
}

function typeLiteralSchema(node, sourceFile, { allOptional = false } = {}) {
  const properties = {};
  const required = [];
  for (const member of node.members) {
    if (!ts.isPropertySignature(member) || !member.name || !member.type) {
      throw new Error(`Unsupported type literal member: ${member.getText(sourceFile)}`);
    }
    const name = propertyName(member.name, sourceFile);
    properties[name] = convertType(member.type, sourceFile);
    if (!allOptional && !member.questionToken) required.push(name);
  }
  const schema = { type: "object", properties, additionalProperties: false };
  if (required.length > 0) schema.required = required;
  return schema;
}

function convertType(node, sourceFile) {
  switch (node.kind) {
    case ts.SyntaxKind.TrueKeyword:
      return { type: "boolean", enum: [true] };
    case ts.SyntaxKind.FalseKeyword:
      return { type: "boolean", enum: [false] };
    case ts.SyntaxKind.NullKeyword:
      return { type: "null" };
    case ts.SyntaxKind.StringKeyword:
      return { type: "string" };
    case ts.SyntaxKind.NumberKeyword:
      return { type: "number" };
    case ts.SyntaxKind.BooleanKeyword:
      return { type: "boolean" };
    case ts.SyntaxKind.AnyKeyword:
    case ts.SyntaxKind.UnknownKeyword:
      return {};
    case ts.SyntaxKind.ParenthesizedType:
      return convertType(node.type, sourceFile);
    case ts.SyntaxKind.ArrayType:
      return { type: "array", items: convertType(node.elementType, sourceFile) };
    case ts.SyntaxKind.UnionType:
      return unionSchema(node, sourceFile);
    case ts.SyntaxKind.TypeLiteral:
      return typeLiteralSchema(node, sourceFile);
    case ts.SyntaxKind.LiteralType: {
      const literal = node.literal;
      if (literal.kind === ts.SyntaxKind.TrueKeyword) return { type: "boolean", enum: [true] };
      if (literal.kind === ts.SyntaxKind.FalseKeyword) return { type: "boolean", enum: [false] };
      if (ts.isStringLiteral(literal) || ts.isNoSubstitutionTemplateLiteral(literal)) {
        return { type: "string", enum: [literal.text] };
      }
      if (ts.isNumericLiteral(literal)) {
        return { type: "number", enum: [Number(literal.text)] };
      }
      throw new Error(`Unsupported literal type: ${node.getText(sourceFile)}`);
    }
    case ts.SyntaxKind.TypeReference: {
      const name = node.typeName.getText(sourceFile);
      const args = node.typeArguments ?? [];
      switch (name) {
        case "OneOrMany":
          if (args.length !== 1) throw new Error(`OneOrMany expects one argument: ${node.getText(sourceFile)}`);
          return oneOrMany(convertType(args[0], sourceFile));
        case "StringOrRegex":
        case "RegExp":
          return { type: "string" };
        case "Record":
          if (args.length !== 2) throw new Error(`Record expects two arguments: ${node.getText(sourceFile)}`);
          return { type: "object", additionalProperties: convertType(args[1], sourceFile) };
        case "Array":
        case "ReadonlyArray":
          if (args.length !== 1) throw new Error(`${name} expects one argument: ${node.getText(sourceFile)}`);
          return { type: "array", items: convertType(args[0], sourceFile) };
        default:
          throw new Error(`Unsupported type reference ${name}: ${node.getText(sourceFile)}`);
      }
    }
    default:
      throw new Error(`Unsupported TypeScript type node: ${node.getText(sourceFile)}`);
  }
}

const UNIVERSAL_SECONDARY_PROPERTIES = {
  severity: documented(
    { type: "string", enum: ["warning", "error"] },
    docs("Severity of the problems reported by this rule. Overrides the config's `defaultSeverity`; defaults to `error` when neither is set."),
  ),
  message: documented(
    { anyOf: [{ type: "string" }, { type: "object", additionalProperties: { type: "string" } }] },
    docs("Custom message for problems reported by this rule. A string replaces the message; an object maps message keys to templates (only the string form is applied, D8)."),
  ),
  url: documented(
    { type: "string" },
    docs("Documentation URL attached to warnings reported by this rule."),
  ),
  reportDisables: documented(
    { type: "boolean" },
    docs("Report `oxstyle-disable` comments that suppress this rule (`stylelint-disable` is also supported)."),
  ),
  disableFix: documented(
    { type: "boolean" },
    docs("Disable autofix for this rule while still reporting its problems."),
  ),
};

function buildRuleSettingSchema(member, name, sourceFile) {
  const baseDocs = ruleDocs(member, sourceFile);
  const type = member.type;
  if (!ts.isTypeReferenceNode(type) || type.typeName.getText(sourceFile) !== "RuleSetting") {
    throw new Error(`Unexpected type for rule ${name}: ${type.getText(sourceFile)}`);
  }
  const args = type.typeArguments ?? [];
  if (args.length === 0) {
    return documented(
      {},
      appendDocs(
        baseDocs,
        "Primary and secondary options for this plugin rule are not typed in this schema.",
      ),
    );
  }
  if (args.length > 2) {
    throw new Error(`Unexpected RuleSetting arguments for ${name}`);
  }
  const primary = convertType(args[0], sourceFile);
  let ruleSecondary = { properties: {} };
  if (args[1]) {
    if (!ts.isTypeLiteralNode(args[1])) {
      throw new Error(`Unexpected secondary option type for ${name}: ${args[1].getText(sourceFile)}`);
    }
    ruleSecondary = typeLiteralSchema(args[1], sourceFile, { allOptional: true });
  }
  const secondary = {
    type: "object",
    properties: {
      ...UNIVERSAL_SECONDARY_PROPERTIES,
      ...ruleSecondary.properties,
    },
    additionalProperties: false,
  };
  return documented(
    {
      anyOf: [
        { type: "null" },
        primary,
        {
          type: "array",
          minItems: 1,
          maxItems: 1,
          items: [primary],
          additionalItems: false,
        },
        {
          type: "array",
          minItems: 2,
          items: [primary, secondary],
          additionalItems: true,
        },
      ],
    },
    baseDocs,
  );
}

// ---------------------------------------------------------------------------
// Top-level configuration schema.
// ---------------------------------------------------------------------------

function buildDisableOptions() {
  return documented(
    {
      type: "object",
      properties: {
        except: documented(
          oneOrMany({ type: "string" }),
          propertyDoc("DisableOptions", "except"),
        ),
        severity: documented(
          { type: "string", enum: ["warning", "error"] },
          propertyDoc("DisableOptions", "severity"),
        ),
      },
      additionalProperties: false,
    },
    interfaceDoc("DisableOptions"),
  );
}

function buildDisableSettings() {
  return {
    anyOf: [
      { type: "boolean" },
      { $ref: "#/definitions/DisableOptions" },
      {
        type: "array",
        minItems: 1,
        maxItems: 1,
        items: [{ type: "boolean" }],
        additionalItems: false,
      },
      {
        type: "array",
        minItems: 2,
        maxItems: 2,
        items: [{ type: "boolean" }, { $ref: "#/definitions/DisableOptions" }],
        additionalItems: false,
      },
    ],
  };
}

function buildLanguageDefinitions() {
  const atRuleDescriptor = documented(
    {
      type: "object",
      properties: {
        comment: documented({ type: "string" }, propertyDoc("AtRuleSyntaxDescriptor", "comment")),
        prelude: documented({ type: "string" }, propertyDoc("AtRuleSyntaxDescriptor", "prelude")),
        descriptors: documented(
          { type: "object", additionalProperties: { type: "string" } },
          propertyDoc("AtRuleSyntaxDescriptor", "descriptors"),
        ),
      },
      additionalProperties: false,
    },
    interfaceDoc("AtRuleSyntaxDescriptor"),
  );

  const syntaxOptions = documented(
    {
      type: "object",
      properties: {
        atRules: documented(
          { type: "object", additionalProperties: { $ref: "#/definitions/AtRuleSyntaxDescriptor" } },
          propertyDoc("LanguageSyntaxOptions", "atRules"),
        ),
        cssWideKeywords: documented(
          { type: "array", items: { type: "string" } },
          propertyDoc("LanguageSyntaxOptions", "cssWideKeywords"),
        ),
        properties: documented(
          { type: "object", additionalProperties: { type: "string" } },
          propertyDoc("LanguageSyntaxOptions", "properties"),
        ),
        types: documented(
          { type: "object", additionalProperties: { type: "string" } },
          propertyDoc("LanguageSyntaxOptions", "types"),
        ),
        units: documented(
          { type: "object", additionalProperties: oneOrMany({ type: "string" }) },
          propertyDoc("LanguageSyntaxOptions", "units"),
        ),
      },
      additionalProperties: false,
    },
    interfaceDoc("LanguageSyntaxOptions"),
  );

  const directionality = documented(
    {
      type: "object",
      properties: {
        block: documented(
          { type: "string", enum: DIRECTIONALITY_VALUES },
          propertyDoc("LanguageDirectionality", "block"),
        ),
        inline: documented(
          { type: "string", enum: DIRECTIONALITY_VALUES },
          propertyDoc("LanguageDirectionality", "inline"),
        ),
      },
      additionalProperties: false,
    },
    interfaceDoc("LanguageDirectionality"),
  );

  const languageOptions = documented(
    {
      type: "object",
      properties: {
        syntax: documented(
          { $ref: "#/definitions/LanguageSyntaxOptions" },
          propertyDoc("LanguageOptions", "syntax"),
        ),
        directionality: documented(
          { $ref: "#/definitions/LanguageDirectionality" },
          propertyDoc("LanguageOptions", "directionality"),
        ),
      },
      additionalProperties: false,
    },
    interfaceDoc("LanguageOptions"),
  );

  return {
    AtRuleSyntaxDescriptor: atRuleDescriptor,
    LanguageSyntaxOptions: syntaxOptions,
    LanguageDirectionality: directionality,
    LanguageOptions: languageOptions,
  };
}

function buildReferenceFilesDefinitions() {
  const entry = documented(
    {
      type: "object",
      properties: {
        files: documented(
          oneOrMany({ type: "string" }),
          propertyDoc("ReferenceFilesEntry", "files"),
        ),
      },
      required: ["files"],
      additionalProperties: false,
    },
    interfaceDoc("ReferenceFilesEntry"),
  );
  const referenceFiles = documented(
    {
      anyOf: [
        { type: "string" },
        { $ref: "#/definitions/ReferenceFilesEntry" },
        {
          type: "array",
          items: {
            anyOf: [{ type: "string" }, { $ref: "#/definitions/ReferenceFilesEntry" }],
          },
        },
      ],
    },
    aliasDoc("ReferenceFiles"),
  );
  return {
    ReferenceFilesEntry: entry,
    ReferenceFiles: referenceFiles,
  };
}

function configPropertySchemas() {
  const extendsConfigRef = {
    anyOf: [
      { type: "string" },
      { $ref: "#" },
      { type: "array", items: { anyOf: [{ type: "string" }, { $ref: "#" }] } },
    ],
  };
  const disableRef = { $ref: "#/definitions/DisableSettings" };

  const schemas = {
    $schema: { type: "string" },
    $import: oneOrMany({ type: "string" }),
    extends: extendsConfigRef,
    plugins: oneOrMany({ type: "string" }),
    ignoreFiles: oneOrMany({ type: "string" }),
    rules: { $ref: "#/definitions/Rules" },
    defaultSeverity: { type: "string", enum: ["warning", "error"] },
    ignoreDisables: { type: "boolean" },
    reportNeedlessDisables: disableRef,
    reportInvalidScopeDisables: disableRef,
    reportDescriptionlessDisables: disableRef,
    reportUnscopedDisables: disableRef,
    configurationComment: { type: "string" },
    quiet: { type: "boolean" },
    formatter: { type: "string", enum: FORMATTER_NAMES },
    maxWarnings: { type: "integer", minimum: 0 },
    overrides: {
      type: "array",
      items: { $ref: "#/definitions/ConfigOverride" },
    },
    customSyntax: { type: "string", enum: SYNTAX_NAMES },
    processors: { type: "array", items: { type: "string" } },
    referenceFiles: { $ref: "#/definitions/ReferenceFiles" },
    languageOptions: { $ref: "#/definitions/LanguageOptions" },
    allowEmptyInput: { type: "boolean" },
    cache: { type: "boolean" },
    fix: { type: "boolean" },
    computeEditInfo: { type: "boolean" },
    validate: { type: "boolean" },
  };
  return schemas;
}

function buildRootConfigSchema(rulesDefinition) {
  const inertNote = "Accepted silently for Stylelint compatibility; this linter option has no effect inside a configuration file.";
  const unsupportedNote = "Stylelint-only option: oxstyle reports a warning and ignores it inside a configuration file.";
  const schemas = configPropertySchemas();
  const headerConfigProperties = headerDocs.interfaces.get("StylelintConfig")?.properties ?? new Map();
  for (const name of Object.keys(schemas)) {
    if (!headerConfigProperties.has(name)) {
      throw new Error(`StylelintConfig.${name} is missing from header.d.ts`);
    }
  }
  for (const name of headerConfigProperties.keys()) {
    if (!(name in schemas)) {
      throw new Error(`Missing configuration schema for StylelintConfig.${name}`);
    }
  }
  const documentedSchemas = {};
  for (const [name, schema] of Object.entries(schemas)) {
    let doc = propertyDoc("StylelintConfig", name);
    if (name === "formatter") {
      doc = appendDocs(doc, "JSON configuration files accept one of the built-in formatter names.");
    }
    if (name === "customSyntax" || name === "processors") {
      doc = appendDocs(doc, unsupportedNote);
    }
    documentedSchemas[name] = documented(schema, doc);
  }

  const extra = {
    cacheLocation: documented({ type: "string" }, docs(inertNote)),
    cacheStrategy: documented(
      { type: "string", enum: ["metadata", "content"] },
      docs(inertNote),
    ),
    color: documented({ type: "boolean" }, docs(inertNote)),
    quietDeprecationWarnings: documented({ type: "boolean" }, docs(inertNote)),
    codeFilename: documented({ type: "string" }, docs(unsupportedNote)),
    configBasedir: documented({ type: "string" }, docs(unsupportedNote)),
    disableDefaultIgnores: documented({ type: "boolean" }, docs(unsupportedNote)),
    globbyOptions: documented({ type: "object" }, docs(unsupportedNote)),
    ignorePath: documented(oneOrMany({ type: "string" }), docs(unsupportedNote)),
    pluginFunctions: documented({}, docs(unsupportedNote)),
  };

  const rootProperties = { ...documentedSchemas, ...extra };
  for (const name of Object.keys(extra)) {
    if (name in documentedSchemas) {
      throw new Error(`Duplicate config property ${name}`);
    }
  }

  const overrideProperties = {};
  for (const [name, schema] of Object.entries(rootProperties)) {
    if (name === "overrides" || name === "$schema" || name === "$import") continue;
    overrideProperties[name] = schema;
  }
  overrideProperties.files = documented(
    oneOrMany({ type: "string" }),
    docs("Glob or list of globs selecting the files this override applies to. At least one non-negated glob is required."),
  );
  overrideProperties.name = documented(
    { type: "string" },
    docs("Optional label for tooling and reports."),
  );

  const definitions = {
    DisableOptions: buildDisableOptions(),
    DisableSettings: buildDisableSettings(),
    ...buildReferenceFilesDefinitions(),
    ...buildLanguageDefinitions(),
    ConfigOverride: documented(
      {
        type: "object",
        properties: overrideProperties,
        required: ["files"],
        additionalProperties: false,
      },
      aliasDoc("ConfigOverride"),
    ),
    Rules: rulesDefinition,
  };

  const description = "Stylelint-compatible oxstyle configuration for `.oxstylerc.json`, `.oxstylerc.yaml` and `.oxstylerc` files (with `.stylelintrc*` fallback). Point `$schema` at `./node_modules/oxstyle/configuration_schema.json` for editor completion and validation.";

  return {
    $schema: "http://json-schema.org/draft-07/schema#",
    title: "Oxstyle configuration",
    description,
    markdownDescription: description,
    type: "object",
    properties: rootProperties,
    additionalProperties: false,
    definitions,
  };
}

function buildRulesDefinition() {
  const rulesInterface = findInterface(rulesSource, "Rules");
  const properties = {};
  let typedRules = 0;
  for (const member of rulesInterface.members) {
    if (!ts.isPropertySignature(member) || !member.name || !member.type) continue;
    const name = propertyName(member.name, rulesSource);
    properties[name] = buildRuleSettingSchema(member, name, rulesSource);
    const type = member.type;
    if (
      ts.isTypeReferenceNode(type)
      && type.typeArguments
      && type.typeArguments.length > 0
    ) {
      typedRules += 1;
    }
  }
  const additionalRule = documented(
    {},
    docs("Settings for another rule. Unknown rule names are reported as invalid-option warnings."),
  );
  const rulesDefinition = documented(
    {
      type: "object",
      properties,
      additionalProperties: additionalRule,
    },
    jsDocInfo(rulesInterface, rulesSource),
  );
  return { rulesDefinition, typedRules, totalRules: Object.keys(properties).length };
}

const { rulesDefinition, typedRules, totalRules } = buildRulesDefinition();
const schema = buildRootConfigSchema(rulesDefinition);
const output = `${JSON.stringify(schema, null, 2)}\n`;

if (process.argv.includes("--check")) {
  const existing = existsSync(schemaPath) ? readFileSync(schemaPath, "utf8") : "";
  const normalize = (text) => text.replace(/\r\n/g, "\n");
  if (normalize(existing) !== normalize(output)) {
    console.error(
      "configuration_schema.json is out of date. Run `npm run generate:schema` (or `node scripts/generate-schema.mjs`).",
    );
    process.exit(1);
  }
  console.log(
    `configuration_schema.json is up to date (${totalRules} rules, ${typedRules} typed)`,
  );
} else {
  writeFileSync(schemaPath, output);
  console.log(
    `Wrote configuration_schema.json: ${totalRules} rules (${typedRules} typed), ${Buffer.byteLength(output)} bytes`,
  );
}
