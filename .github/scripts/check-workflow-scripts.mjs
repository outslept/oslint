#!/usr/bin/env node
// Run the script checks from .github/workflows/security.yml locally or in CI.
import { execFileSync } from "node:child_process";
import { readdirSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "../..");
const scriptsDir = join(root, ".github", "scripts");

function shellFiles(dir) {
  return readdirSync(dir)
    .filter((name) => name.endsWith(".sh"))
    .sort()
    .map((name) => join(dir, name));
}

const shellScripts = shellFiles(scriptsDir);
const benchDir = join(root, "tasks", "bench-linter");
for (const entry of readdirSync(benchDir, { withFileTypes: true }).sort((a, b) =>
  a.name.localeCompare(b.name),
)) {
  const path = join(benchDir, entry.name);
  if (entry.isFile() && entry.name.endsWith(".sh")) {
    shellScripts.push(path);
  } else if (entry.isDirectory() && entry.name.startsWith("bench-")) {
    shellScripts.push(...shellFiles(path));
  }
}

for (const script of shellScripts) {
  execFileSync("shellcheck", [script], { stdio: "inherit" });
}

const nodeScripts = readdirSync(scriptsDir)
  .filter((name) => name.endsWith(".mjs"))
  .sort()
  .map((name) => join(scriptsDir, name));
for (const script of nodeScripts) {
  execFileSync(process.execPath, ["--check", script], { stdio: "inherit" });
}

console.log(
  `Checked ${shellScripts.length} shell scripts and ${nodeScripts.length} Node scripts.`,
);
