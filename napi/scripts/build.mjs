import { createBuildCommand } from '@napi-rs/cli'

const buildTarget = process.env.CARGO_BUILD_TARGET
const target = buildTarget
  ? ['--target', buildTarget]
  : process.platform === 'win32' && process.arch === 'x64'
    ? ['--target', 'x86_64-pc-windows-msvc']
    : []
const crossCompile = buildTarget?.endsWith('-musl') ? ['--cross-compile'] : []

await createBuildCommand([
  '--platform',
  '--release',
  '--no-const-enum',
  '--output-dir',
  'src-js',
  '--js',
  'bindings.js',
  '--dts',
  'index.d.ts',
  ...target,
  ...crossCompile,
  '--',
  '--locked',
  ...process.argv.slice(2),
]).execute()
