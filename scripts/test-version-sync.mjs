import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { test } from 'node:test'

const root = dirname(dirname(fileURLToPath(import.meta.url)))
const versionPattern = /^\d+\.\d+\.\d+(?:[-+][0-9A-Za-z.]+)?$/
const read = path => readFileSync(join(root, path), 'utf8')

function jsonVersion(path) {
  const data = JSON.parse(read(path))
  assert.equal(typeof data.version, 'string', `${path}: version must be a string`)
  return data.version
}

function cargoPackageVersion(source) {
  let inPackage = false
  for (const line of source.replace(/\r\n?/g, '\n').split('\n')) {
    const section = line.match(/^\s*\[([^\]]+)\]\s*$/)
    if (section) {
      inPackage = section[1].trim() === 'package'
      continue
    }
    if (!inPackage) continue
    const match = line.match(/^version\s*=\s*"([^"]+)"\s*$/)
    if (match) return match[1]
  }
  assert.fail('src-tauri/Cargo.toml: [package] version not found')
}

function cargoLockVersion(source, packageName = 'catrace') {
  const packages = source.replace(/\r\n?/g, '\n').split(/^\[\[package\]\]$/m).slice(1)
  const matches = packages.filter(block => {
    const name = block.match(/^name\s*=\s*"([^"]+)"\s*$/m)
    return name?.[1] === packageName
  })
  assert.equal(matches.length, 1, `Cargo.lock: expected exactly one package named ${packageName}`)
  const version = matches[0].match(/^version\s*=\s*"([^"]+)"\s*$/m)
  assert.ok(version, `Cargo.lock: version missing for ${packageName}`)
  return version[1]
}

test('app version matches across package.json, Tauri, Cargo and Cargo.lock', () => {
  const versions = {
    'package.json': jsonVersion('package.json'),
    'src-tauri/tauri.conf.json': jsonVersion('src-tauri/tauri.conf.json'),
    'src-tauri/Cargo.toml': cargoPackageVersion(read('src-tauri/Cargo.toml')),
    'src-tauri/Cargo.lock': cargoLockVersion(read('src-tauri/Cargo.lock')),
  }
  for (const [path, version] of Object.entries(versions)) {
    assert.match(version, versionPattern, `${path}: invalid version ${version}`)
  }
  const expected = versions['package.json']
  for (const [path, version] of Object.entries(versions)) {
    assert.equal(version, expected, `${path}: expected ${expected}, got ${version}`)
  }
})

test('Cargo.lock parser selects only the catrace package and accepts CRLF', () => {
  const source = [
    'version = 4',
    '',
    '[[package]]',
    'name = "catrace-extra"',
    'version = "0.0.1"',
    '',
    '[[package]]',
    'name = "catrace"',
    'version = "1.2.3"',
  ].join('\r\n')
  assert.equal(cargoLockVersion(source), '1.2.3')
})
