#!/usr/bin/env node

import { spawnSync } from 'node:child_process';
import Module from 'node:module';
import { existsSync } from 'node:fs';
import { readFile, writeFile } from 'node:fs/promises';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const scriptDir = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(scriptDir, '..');
const readmePath = path.join(repoRoot, 'README.md');
const extractorPath = path.join(scriptDir, 'extract-stylelint-tests.mjs');
const stylelintRootArg = process.argv[2];

const START = '<!-- CONFORMANCE_TABLE_START -->';
const END = '<!-- CONFORMANCE_TABLE_END -->';

function usage() {
  console.error('Usage: node scripts/update-conformance-table.mjs <path-to-stylelint-18.1.0>');
  process.exit(64);
}

function run(command, args, { cwd = repoRoot, env = process.env } = {}) {
  const result = spawnSync(command, args, {
    cwd,
    env,
    encoding: 'utf8',
    maxBuffer: 32 * 1024 * 1024,
  });

  if (result.error) throw result.error;

  const stdout = result.stdout ?? '';
  const stderr = result.stderr ?? '';
  if (result.status !== 0) {
    process.stderr.write(stdout);
    process.stderr.write(stderr);
    throw new Error(`${command} exited with status ${result.status ?? 'unknown'}`);
  }

  return { stdout, stderr };
}

function gitValue(cwd, ...args) {
  const result = spawnSync('git', ['-C', cwd, ...args], {
    encoding: 'utf8',
    maxBuffer: 1024 * 1024,
  });
  return result.status === 0 ? result.stdout.trim() : 'unknown';
}

function requireMatch(text, regex, label) {
  const match = text.match(regex);
  if (!match) throw new Error(`Could not read ${label} from conformance-test output.`);
  return match.slice(1);
}

function number(text, regex, label) {
  return Number(requireMatch(text, regex, label)[0]);
}

if (!stylelintRootArg || process.argv.length > 3) usage();

const stylelintRoot = path.resolve(stylelintRootArg);
const stylelintPackagePath = path.join(stylelintRoot, 'package.json');
const stylelintRulesDir = path.join(stylelintRoot, 'lib', 'rules');
if (!existsSync(stylelintPackagePath) || !existsSync(stylelintRulesDir)) {
  throw new Error(`Expected a Stylelint source checkout at ${stylelintRoot}`);
}

const stylelintPackage = JSON.parse(await readFile(stylelintPackagePath, 'utf8'));
if (stylelintPackage.version !== '18.1.0') {
  throw new Error(`Expected Stylelint 18.1.0, found ${stylelintPackage.version ?? 'unknown'}`);
}
if (typeof Module.registerHooks !== 'function') {
  throw new Error('Fixture extraction requires Node 22.15.0 or newer (Module.registerHooks).');
}

// Refresh the fixtures so the table always describes the supplied Stylelint checkout.
const extraction = run(process.execPath, [extractorPath, stylelintRoot]);
process.stdout.write(extraction.stdout);
process.stderr.write(extraction.stderr);

// The full run is required: RULE and VERBOSE would otherwise produce a partial report.
const testEnv = { ...process.env };
delete testEnv.RULE;
delete testEnv.VERBOSE;
const test = run(
  'cargo',
  ['test', '--locked', '--test', 'conformance', '--', '--ignored', '--nocapture'],
  { env: testEnv },
);
const output = `${test.stdout}\n${test.stderr}`;
if (!output.includes('STYLELINT CONFORMANCE REPORT')) {
  throw new Error('The conformance report was not produced; check that fixtures were extracted.');
}

const [strictPerfect, totalRules] = requireMatch(
  output,
  /Rules with 100% strict pass rate:\s*(\d+)\/(\d+)/,
  'perfect-rule count',
).map(Number);
const [strictPassed, evaluated, strictPercent] = requireMatch(
  output,
  /Strict pass rate \(no parse err\):\s*(\d+)\/(\d+)\s+\(([\d.]+)%\)/,
  'strict pass rate',
);
const [matchedIncludingParseErrors, lenientEvaluated, lenientPercent] = requireMatch(
  output,
  /Rule output match \(incl\. PERR\):\s*(\d+)\/(\d+)\s+\(([\d.]+)%\)/,
  'match rate including parser-error cases',
);
const extracted = number(output, /Total extracted from Stylelint:\s*(\d+)/, 'extracted-case count');
const parseErrorPassed = number(
  output,
  /\+ PassedWithParseError \(reject\):\s*(\d+)/,
  'parser-error pass count',
);
const failed = number(output, /\+ Failed:\s*(\d+)/, 'failure count');
const skippedSyntax = number(
  output,
  /\+ Skipped \(customSyntax\):\s*(\d+)/,
  'custom-syntax skip count',
);
const skippedFlag = number(
  output,
  /\+ Skipped \(test\.skip flag\):\s*(\d+)/,
  'test.skip count',
);

const oslintCommit = gitValue(repoRoot, 'rev-parse', '--short', 'HEAD');
const stylelintCommit = gitValue(stylelintRoot, 'rev-parse', '--short', 'HEAD');
const runDate = new Date().toISOString().slice(0, 10);
const skipped = skippedSyntax + skippedFlag;
if (totalRules === 0 || extracted === 0) {
  throw new Error('The conformance run contained no rules or cases; README.md was not changed.');
}
if (Number(evaluated) !== Number(lenientEvaluated)) {
  throw new Error('Strict and parser-error totals do not agree; README.md was not changed.');
}
const table = [
  '<!-- Generated by scripts/update-conformance-table.mjs. -->',
  `**Run:** ${runDate} · oslint \`${oslintCommit}\` · Stylelint \`18.1.0\` (\`${stylelintCommit}\`)`,
  '',
  '| Metric | Result |',
  '| --- | ---: |',
  `| Rules with 100% strict pass | ${strictPerfect}/${totalRules} |`,
  `| Strict pass rate | ${strictPassed}/${evaluated} (${strictPercent}%) |`,
  `| Match including parser-error passes | ${matchedIncludingParseErrors}/${evaluated} (${lenientPercent}%) |`,
  `| Passed with parser error | ${parseErrorPassed} |`,
  `| Failed | ${failed} |`,
  `| Skipped | ${skipped} (custom syntax: ${skippedSyntax}; test.skip cases: ${skippedFlag}) |`,
  `| Extracted cases | ${extracted} |`,
].join('\n');

const readme = await readFile(readmePath, 'utf8');
if (readme.split(START).length !== 2 || readme.split(END).length !== 2) {
  throw new Error('README.md must contain exactly one conformance-table start and end marker.');
}
const start = readme.indexOf(START);
const end = readme.indexOf(END);
if (end < start) throw new Error('README.md conformance-table markers are out of order.');

const replacement = `${START}\n${table}\n${END}`;
const updated = `${readme.slice(0, start)}${replacement}${readme.slice(end + END.length)}`;
await writeFile(readmePath, updated, 'utf8');

console.log(`Updated README.md with the Stylelint 18.1.0 conformance table (${runDate}).`);
