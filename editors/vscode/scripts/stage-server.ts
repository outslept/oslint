import { chmodSync, copyFileSync, existsSync, mkdirSync, statSync } from 'node:fs'
import * as path from 'node:path'
import process from 'node:process'
import { fileURLToPath } from 'node:url'

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..')
const repoRoot = path.resolve(root, '..', '..')
const args = process.argv.slice(2)
const optional = args.includes('--optional')

let source = process.env.OXSTYLE_SERVER_BINARY
const fromIndex = args.indexOf('--from')
if (!source && fromIndex !== -1) {
  source = args[fromIndex + 1]
}
if (!source) {
  source = args.find((arg) => !arg.startsWith('--'))
}

const exe = process.platform === 'win32' ? 'oxstyle.exe' : 'oxstyle'
const candidates = source
  ? [path.resolve(source)]
  : [
      path.join(repoRoot, 'target', 'release', exe),
      path.join(repoRoot, 'target', 'debug', exe),
    ]

const binary = candidates.find(
  (candidate) => existsSync(candidate) && statSync(candidate).isFile(),
)
if (!binary) {
  const message = `oxstyle server binary not found in:\n  ${candidates.join('\n  ')}\nBuild it with \`cargo build --release --bin oxstyle\` or pass --from <path>.`
  if (optional) {
    console.warn(message)
    process.exit(0)
  }
  console.error(message)
  process.exit(1)
}

const platformKey = `${process.platform}-${process.arch}`
const destinationDir = path.join(root, 'bin', platformKey)
const destination = path.join(destinationDir, exe)
mkdirSync(destinationDir, { recursive: true })
copyFileSync(binary, destination)
if (process.platform !== 'win32') chmodSync(destination, 0o755)
console.log(`Staged ${path.relative(root, destination)}`)
