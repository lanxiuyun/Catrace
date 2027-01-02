#!/usr/bin/env node
import { spawnSync } from 'node:child_process'
import { dirname } from 'node:path'
import { fileURLToPath } from 'node:url'

const root = dirname(dirname(fileURLToPath(import.meta.url)))
const isWindows = process.platform === 'win32'
// Windows 上 pnpm 可能是 pnpm.exe（winget）或 pnpm.cmd（npm）；shell 会按 PATHEXT 自动解析。
const pnpm = 'pnpm'

const steps = [
  { title: 'Typecheck', command: pnpm, args: ['typecheck'], shell: isWindows },
  { title: 'Node tests', command: pnpm, args: ['test'], shell: isWindows },
  { title: 'Frontend build', command: pnpm, args: ['build'], shell: isWindows },
  {
    title: 'Rust library tests',
    command: 'cargo',
    args: ['test', '--locked', '--manifest-path', 'src-tauri/Cargo.toml', '--lib'],
    shell: false,
  },
]

for (const [index, step] of steps.entries()) {
  console.log(`\n[verify ${index + 1}/${steps.length}] ${step.title}`)
  const result = spawnSync(step.command, step.args, {
    cwd: root,
    stdio: 'inherit',
    shell: step.shell,
  })
  if (result.error) {
    console.error(`[verify] Failed to start ${step.title}: ${result.error.message}`)
    process.exit(1)
  }
  if (result.status !== 0) {
    process.exit(result.status ?? 1)
  }
}

console.log('\n[verify] All checks passed.')
