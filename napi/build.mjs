import { createBuildCommand } from '@napi-rs/cli'

const target = process.env.CARGO_BUILD_TARGET
  ? ['--target', process.env.CARGO_BUILD_TARGET]
  : process.platform === 'win32' && process.arch === 'x64'
    ? ['--target', 'x86_64-pc-windows-msvc']
    : []

await createBuildCommand([
  '--platform', '--release', '--no-const-enum', ...target, '--', '--locked', ...process.argv.slice(2),
]).execute()
