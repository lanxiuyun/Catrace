import assert from 'node:assert/strict'
import { existsSync, readdirSync, readFileSync } from 'node:fs'
import { dirname, join, relative, sep } from 'node:path'
import { fileURLToPath } from 'node:url'
import { test } from 'node:test'

const root = dirname(dirname(fileURLToPath(import.meta.url)))
const rel = path => relative(root, path).split(sep).join('/')

function readRequired(path) {
  const full = join(root, path)
  assert.ok(existsSync(full), `${path} must exist`)
  const content = readFileSync(full, 'utf8')
  assert.ok(content.trim().length > 0, `${path} must be non-empty`)
  return content
}

const workflowReferences = [
  '.agent/architecture/ai-engineering/README.md',
  '.agent/skills/bug-fix/README.md',
  '.agent/skills/feature-development/README.md',
  '.agent/skills/constraint-hardening/README.md',
]
const skillDocs = workflowReferences.filter(path => path.startsWith('.agent/skills/'))

test('AGENTS.md defines the default workflow and references existing docs', () => {
  const agents = readRequired('AGENTS.md')
  assert.match(agents, /^##\s+默认开发流程\s*$/m, 'AGENTS.md must contain heading "## 默认开发流程"')
  for (const path of workflowReferences) {
    assert.ok(agents.includes(path), `AGENTS.md must reference ${path}`)
    readRequired(path)
  }
})

test('workflow skill READMEs contain Markdown headings', () => {
  for (const path of skillDocs) {
    const content = readRequired(path)
    assert.match(content, /^#{1,6}\s+\S/m, `${path} must contain at least one Markdown heading`)
  }
})

test('package.json exposes the verify gate and its script exists', () => {
  const pkg = JSON.parse(readRequired('package.json'))
  const script = pkg.scripts?.verify
  assert.equal(typeof script, 'string', 'package.json scripts.verify must be a string')
  assert.ok(script.includes('scripts/verify.mjs'), 'package.json scripts.verify must point to scripts/verify.mjs')
  readRequired('scripts/verify.mjs')
})

test('every .agent/skills directory has a non-empty README.md', () => {
  const skillsRoot = join(root, '.agent/skills')
  assert.ok(existsSync(skillsRoot), '.agent/skills must exist')
  for (const entry of readdirSync(skillsRoot, { withFileTypes: true })) {
    if (!entry.isDirectory()) continue
    const readme = join(skillsRoot, entry.name, 'README.md')
    assert.ok(existsSync(readme), `${rel(readme)} must exist`)
    assert.ok(readFileSync(readme, 'utf8').trim().length > 0, `${rel(readme)} must be non-empty`)
  }
})

test('scripts/verify.mjs covers typecheck, test, build and cargo test', () => {
  const source = readRequired('scripts/verify.mjs')
  for (const marker of ['typecheck', 'test', 'build']) {
    assert.ok(source.includes(marker), `scripts/verify.mjs must include the ${marker} check`)
  }
  assert.match(
    source,
    /cargo[\s\S]{0,200}\btest\b|\btest\b[\s\S]{0,200}cargo/,
    'scripts/verify.mjs must include a cargo test check',
  )
})
