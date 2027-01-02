import assert from 'node:assert/strict'
import { readdirSync, readFileSync } from 'node:fs'
import { dirname, extname, join, relative, resolve, sep } from 'node:path'
import { fileURLToPath } from 'node:url'
import { test } from 'node:test'
import ts from 'typescript'

const root = dirname(dirname(fileURLToPath(import.meta.url)))
const rel = path => relative(root, path).split(sep).join('/')

function files(dir, extensions) {
  return readdirSync(dir, { withFileTypes: true }).flatMap(entry => {
    const path = join(dir, entry.name)
    if (entry.isDirectory()) return files(path, extensions)
    return extensions.has(extname(entry.name)) ? [path] : []
  })
}

function parseSource(path) {
  const kind = path.endsWith('.tsx') ? ts.ScriptKind.TSX : ts.ScriptKind.TS
  return ts.createSourceFile(path, readFileSync(path, 'utf8'), ts.ScriptTarget.Latest, true, kind)
}

function registeredHandlers() {
  const source = readFileSync(join(root, 'src-tauri/src/lib.rs'), 'utf8')
  const match = source.match(/tauri::generate_handler!\s*\[([\s\S]*?)\]/)
  assert.ok(match, 'src-tauri/src/lib.rs: tauri::generate_handler! not found')
  const body = match[1]
    .replace(/\/\/.*$/gm, '')
    .replace(/\/\*[\s\S]*?\*\//g, '')
  const handlers = new Set()
  for (const entry of body.split(',')) {
    const item = entry.trim()
    if (!item) continue
    const name = item.match(/([A-Za-z_][A-Za-z0-9_]*)$/)?.[1]
    assert.ok(name, `cannot parse Tauri handler entry: ${item}`)
    handlers.add(name)
  }
  return handlers
}

function invokedCommands() {
  const commands = new Map()
  for (const path of files(join(root, 'src'), new Set(['.ts', '.tsx']))) {
    const ast = parseSource(path)
    const visit = node => {
      if (ts.isCallExpression(node) && ts.isIdentifier(node.expression) && node.expression.text === 'invoke') {
        const argument = node.arguments[0]
        if (argument && (ts.isStringLiteral(argument) || ts.isNoSubstitutionTemplateLiteral(argument))) {
          const command = argument.text
          if (!command.startsWith('plugin:')) {
            const uses = commands.get(command) ?? new Set()
            uses.add(rel(path))
            commands.set(command, uses)
          }
        }
      }
      ts.forEachChild(node, visit)
    }
    visit(ast)
  }
  return commands
}

function normalizedImportTarget(path, specifier) {
  return rel(resolve(dirname(path), specifier)).replace(/\.(?:[cm]?[jt]sx?)$/, '')
}

function toastImportViolation(fileRel, target) {
  const name = target.split('/').at(-1)
  if (name === 'ReminderToast' || target.endsWith('/toast/controller')) {
    return 'main-window pages must not import ReminderToast or toast/controller'
  }
  if (!target.startsWith('src/components/') || !name.endsWith('ToastCard')) return null
  if (fileRel === 'src/app/pages/debug/SpecialDayPreview.tsx' && name === 'SpecialDayToastCard') return null
  if (fileRel === 'src/app/pages/debug/MobileToastPreview.tsx' && name === 'MobileToastCard') return null
  return 'main-window pages must not import *ToastCard from components'
}

test('every literal invoke command is registered in tauri::generate_handler!', () => {
  const handlers = registeredHandlers()
  assert.ok(handlers.size > 0, 'tauri::generate_handler! must register at least one command')
  const invoked = invokedCommands()
  assert.ok(invoked.size > 0, 'at least one literal invoke command must be found under src/')
  const missing = [...invoked.entries()]
    .filter(([command]) => !handlers.has(command))
    .map(([command, uses]) => `${command} <- ${[...uses].join(', ')}`)
  assert.equal(
    missing.length,
    0,
    `literal invoke commands missing from tauri::generate_handler!:\n${missing.join('\n')}`,
  )
})

test('main-window pages have no second Toast renderer or card imports', () => {
  const violations = []
  const pages = files(join(root, 'src/app/pages'), new Set(['.ts', '.tsx']))
  for (const path of pages) {
    const fileRel = rel(path)
    const ast = parseSource(path)
    const visit = node => {
      if (ts.isImportDeclaration(node) && ts.isStringLiteral(node.moduleSpecifier)) {
        const specifier = node.moduleSpecifier.text
        const target = normalizedImportTarget(path, specifier)
        const reason = toastImportViolation(fileRel, target)
        if (reason) violations.push(`${fileRel}: "${specifier}" (${reason})`)
      }
      ts.forEachChild(node, visit)
    }
    visit(ast)
  }
  assert.equal(
    violations.length,
    0,
    `主窗页面不能创建第二份 Toast 渲染器或卡片；Toast 必须由独立 Toast 窗口经 Event Bus 渲染，页面内轻量提示请使用 ui/toast 的 showToast:\n${violations.join('\n')}`,
  )
})
