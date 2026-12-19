import * as esbuild from 'esbuild'
import { rmSync } from 'node:fs'
import * as path from 'node:path'
import process from 'node:process'
import { fileURLToPath } from 'node:url'

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..')
const args = new Set(process.argv.slice(2))

const options: esbuild.BuildOptions = {
  absWorkingDir: root,
  entryPoints: ['src/extension.ts'],
  bundle: true,
  outfile: 'dist/extension.cjs',
  external: ['vscode'],
  format: 'cjs',
  platform: 'node',
  target: 'node20',
  sourcemap: args.has('--sourcemap'),
  minify: args.has('--minify'),
  logLevel: 'info',
}

if (!args.has('--watch')) {
  rmSync(path.join(root, 'dist'), { recursive: true, force: true })
}

try {
  if (args.has('--watch')) {
    const context = await esbuild.context(options)
    await context.watch()
  } else {
    await esbuild.build(options)
  }
} catch (error) {
  console.error(error)
  process.exit(1)
}
