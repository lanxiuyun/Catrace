import assert from 'node:assert/strict'
import { existsSync, readFileSync, readdirSync, statSync } from 'node:fs'
import { dirname, extname, join, posix, relative, resolve, sep } from 'node:path'
import { fileURLToPath } from 'node:url'
import { test } from 'node:test'

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), '..')
const MANIFEST = '.agent/manifest.yaml'
const KNOWLEDGE_DIRS = ['features', 'architecture', 'reference', 'skills', 'bugs', 'devlog']

function normalizeRel(filePath) {
  return posix.normalize(filePath.replaceAll('\\', '/'))
}

function toRepoPath(absPath) {
  return normalizeRel(relative(ROOT, absPath).split(sep).join('/'))
}

function markdownFiles(dirAbs) {
  if (!existsSync(dirAbs)) return []
  const out = []
  for (const entry of readdirSync(dirAbs, { withFileTypes: true })) {
    const full = join(dirAbs, entry.name)
    if (entry.isDirectory()) {
      out.push(...markdownFiles(full))
    } else if (entry.isFile() && extname(entry.name).toLowerCase() === '.md') {
      out.push(full)
    }
  }
  return out
}

function manifestDocPaths(text) {
  const paths = new Set()
  for (const line of text.replace(/^\uFEFF/, '').split(/\r?\n/)) {
    const match = line.trim().match(/^-\s+['"]?(\.agent\/.+?\.md)['"]?$/)
    if (match) paths.add(normalizeRel(match[1]))
  }
  return paths
}

function maskNonNewlines(text) {
  return text.replace(/[^\r\n]/g, ' ')
}

function maskFencedCodeBlocks(text) {
  const lines = text.split('\n')
  let fence = null
  const masked = lines.map((line) => {
    const bare = line.endsWith('\r') ? line.slice(0, -1) : line
    if (fence) {
      const close = bare.match(/^ {0,3}(`+|~+)[ \t]*$/)
      if (close && close[1][0] === fence.char && close[1].length >= fence.length) {
        fence = null
      }
      return maskNonNewlines(line)
    }
    const open = bare.match(/^ {0,3}(`{3,}|~{3,})(.*)$/)
    if (open && !(open[1][0] === '`' && open[2].includes('`'))) {
      fence = { char: open[1][0], length: open[1].length }
      return maskNonNewlines(line)
    }
    return line
  })
  return masked.join('\n')
}

function maskInlineCode(text) {
  const chars = text.split('')
  let index = 0
  while (index < chars.length) {
    if (chars[index] !== '`') {
      index++
      continue
    }
    let runLength = 0
    while (chars[index + runLength] === '`') runLength++
    let cursor = index + runLength
    let close = -1
    while (cursor < chars.length) {
      if (chars[cursor] === '\n') {
        let next = cursor + 1
        if (chars[next] === '\r') next++
        if (chars[next] === '\n') break
      }
      if (chars[cursor] !== '`') {
        cursor++
        continue
      }
      let closeRunLength = 0
      while (chars[cursor + closeRunLength] === '`') closeRunLength++
      if (closeRunLength === runLength) {
        close = cursor
        break
      }
      cursor += closeRunLength
    }
    if (close < 0) {
      index += runLength
      continue
    }
    for (let i = index; i < close + runLength; i++) {
      if (chars[i] !== '\n' && chars[i] !== '\r') chars[i] = ' '
    }
    index = close + runLength
  }
  return chars.join('')
}

function isEscaped(text, index) {
  let slashes = 0
  for (let i = index - 1; i >= 0 && text[i] === '\\'; i--) slashes++
  return slashes % 2 === 1
}

function findClosingBracket(text, openIndex) {
  let depth = 0
  for (let i = openIndex; i < text.length; i++) {
    const char = text[i]
    if (char === '\\') {
      i++
      continue
    }
    if (char === '\n' || char === '\r') return -1
    if (char === '[') depth++
    else if (char === ']') {
      depth--
      if (depth === 0) return i
    }
  }
  return -1
}

function findLinkClose(text, fromIndex) {
  let i = fromIndex
  while (i < text.length) {
    const char = text[i]
    if (char === '\n' || char === '\r') return -1
    if (char === '\\') {
      i += 2
      continue
    }
    if (char === '"' || char === "'") {
      const quote = char
      i++
      while (i < text.length && text[i] !== quote) {
        if (text[i] === '\n' || text[i] === '\r') return -1
        if (text[i] === '\\') i++
        i++
      }
      if (text[i] !== quote) return -1
      i++
      continue
    }
    if (char === ')') return i
    i++
  }
  return -1
}

function parseLinkDestination(text, openParenIndex) {
  let i = openParenIndex + 1
  while (text[i] === ' ' || text[i] === '\t') i++
  if (text[i] === '\n' || text[i] === '\r') return null

  if (text[i] === '<') {
    const start = i + 1
    let end = start
    while (end < text.length && text[end] !== '>' && text[end] !== '\n' && text[end] !== '\r') {
      if (text[end] === '\\') end++
      end++
    }
    if (text[end] !== '>') return null
    const close = findLinkClose(text, end + 1)
    if (close < 0) return null
    return { target: text.slice(start, end), end: close + 1 }
  }

  const start = i
  let depth = 0
  while (i < text.length) {
    const char = text[i]
    if (char === '\\') {
      i += 2
      continue
    }
    if (char === '\n' || char === '\r') return null
    if (char === '(') {
      depth++
      i++
      continue
    }
    if (char === ')') {
      if (depth === 0) {
        const target = text.slice(start, i).trim()
        return target ? { target, end: i + 1 } : null
      }
      depth--
      i++
      continue
    }
    if (/\s/.test(char) && depth === 0) break
    i++
  }
  const target = text.slice(start, i).trim()
  if (!target) return null
  const close = findLinkClose(text, i)
  if (close < 0) return null
  return { target, end: close + 1 }
}

function extractMarkdownLinks(maskedText) {
  const links = []
  for (let i = 0; i < maskedText.length; i++) {
    if (maskedText[i] !== '[' || isEscaped(maskedText, i)) continue
    const closeBracket = findClosingBracket(maskedText, i)
    if (closeBracket < 0 || maskedText[closeBracket + 1] !== '(') continue
    const destination = parseLinkDestination(maskedText, closeBracket + 1)
    if (!destination) continue
    links.push({ index: i, target: destination.target })
    i = destination.end - 1
  }
  return links
}

function lineNumberAt(text, index) {
  let line = 1
  for (let i = 0; i < index; i++) {
    if (text[i] === '\n') line++
  }
  return line
}

function shouldIgnoreTarget(target) {
  if (!target) return true
  if (target.startsWith('#')) return true
  if (target.startsWith('//')) return true
  return /^(?:https?:|mailto:)/i.test(target)
}

test('manifest lists every .agent knowledge markdown file and only existing files', () => {
  const manifestAbs = join(ROOT, MANIFEST)
  assert.ok(existsSync(manifestAbs), `${MANIFEST} is missing`)
  const manifestPaths = manifestDocPaths(readFileSync(manifestAbs, 'utf8'))
  assert.ok(manifestPaths.size > 0, `${MANIFEST} contains no .agent markdown paths`)

  const missing = [...manifestPaths]
    .filter((rel) => {
      const abs = join(ROOT, rel)
      return !existsSync(abs) || !statSync(abs).isFile()
    })
    .sort()
  if (missing.length) {
    assert.fail(
      `manifest references missing file(s):\n${missing.map((rel) => `  - ${rel}`).join('\n')}`,
    )
  }

  const actual = new Set()
  for (const dir of KNOWLEDGE_DIRS) {
    for (const abs of markdownFiles(join(ROOT, '.agent', dir))) {
      actual.add(toRepoPath(abs))
    }
  }
  const unlisted = [...actual].filter((rel) => !manifestPaths.has(rel)).sort()
  if (unlisted.length) {
    assert.fail(
      `unlisted markdown file(s) (not in ${MANIFEST}):\n${unlisted.map((rel) => `  - ${rel}`).join('\n')}`,
    )
  }
})

test('relative Markdown links in AGENTS.md and .agent resolve to existing files', () => {
  const sources = [
    join(ROOT, 'AGENTS.md'),
    ...markdownFiles(join(ROOT, '.agent')),
  ].filter((abs) => existsSync(abs))

  const failures = []
  for (const sourceAbs of sources) {
    const text = readFileSync(sourceAbs, 'utf8').replace(/^\uFEFF/, '')
    const masked = maskInlineCode(maskFencedCodeBlocks(text))
    for (const link of extractMarkdownLinks(masked)) {
      const rawTarget = link.target.trim()
      if (shouldIgnoreTarget(rawTarget)) continue

      const pathPart = rawTarget.split('#')[0]
      let decoded
      try {
        decoded = decodeURIComponent(pathPart)
      } catch {
        failures.push({
          file: toRepoPath(sourceAbs),
          line: lineNumberAt(masked, link.index),
          target: rawTarget,
          resolved: '(invalid URL encoding)',
        })
        continue
      }
      if (!decoded) continue

      const targetAbs = resolve(dirname(sourceAbs), decoded)
      if (!existsSync(targetAbs)) {
        failures.push({
          file: toRepoPath(sourceAbs),
          line: lineNumberAt(masked, link.index),
          target: rawTarget,
          resolved: toRepoPath(targetAbs),
        })
      }
    }
  }

  if (failures.length) {
    assert.fail(
      `broken relative Markdown link(s):\n${failures
        .map(({ file, line, target, resolved }) => `  - ${file}:${line} -> ${target} (resolved to ${resolved})`)
        .join('\n')}`,
    )
  }
})
