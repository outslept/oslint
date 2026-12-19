import * as esbuild from 'esbuild'
import { spawnSync } from 'node:child_process'
import { readdirSync, rmSync } from 'node:fs'
import * as path from 'node:path'
import process from 'node:process'
import { fileURLToPath } from 'node:url'

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..')
const testDir = path.join(root, 'test')
const outDir = path.join(root, 'test-dist')

const entries = readdirSync(testDir)
  .filter((name) => name.endsWith('.test.ts'))
  .map((name) => path.join('test', name))

if (entries.length === 0) {
  throw new Error('No TypeScript test files found in test/')
}

rmSync(outDir, { recursive: true, force: true })

await esbuild.build({
  absWorkingDir: root,
  entryPoints: entries,
  outdir: 'test-dist',
  outExtension: { '.js': '.cjs' },
  bundle: true,
  format: 'cjs',
  platform: 'node',
  target: 'node20',
  logLevel: 'info',
})

const outputs = readdirSync(outDir)
  .filter((name) => name.endsWith('.cjs'))
  .map((name) => path.join(outDir, name))

const result = spawnSync(process.execPath, ['--test', ...outputs], {
  cwd: root,
  stdio: 'inherit',
})

rmSync(outDir, { recursive: true, force: true })
process.exit(result.status ?? 1)
