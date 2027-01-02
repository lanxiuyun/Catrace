import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { test } from 'node:test'
import { runInNewContext } from 'node:vm'
import ts from 'typescript'

// Compile the real modules, but supply every I/O dependency from this test.
// No Tauri runtime, AppData, persistent Store, network, browser, or dev server is used.
const compile = (path) => ts.transpileModule(readFileSync(new URL(path, import.meta.url), 'utf8'), {
  compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022 },
}).outputText
const sourceModule = compile('../src/app/pages/plugins/pluginRepositorySource.ts')
const catalogModule = compile('../src/app/pages/plugins/usePluginCatalog.ts')
const OFFICIAL = 'lanxiuyun/catrace-plugin'
const CUSTOM = 'example/custom-plugins'
const KEY = 'plugin_repository'
const MIRROR_KEY = 'plugin_github_mirror'
const CACHE_KEY = 'plugin_catalog_cache'
const OLD_SHA = '1'.repeat(40)
const NEW_SHA = '2'.repeat(40)
const catalog = (repository, commit = OLD_SHA) => ({
  repository,
  commit,
  plugins: [{
    id: 'timer', name: 'Timer', version: '1', description: '',
    hasUi: false, hasBackground: false, hasSettings: false, hasSidecar: false,
  }],
})
const deferred = () => {
  let resolve, reject
  const promise = new Promise((yes, no) => { resolve = yes; reject = no })
  return { promise, resolve, reject }
}
const flush = async () => { for (let i = 0; i < 60; i++) await Promise.resolve() }

// State and refs persist across manual renders. Effects/callbacks respect dependencies,
// so rendering a hook snapshot does not accidentally restart its mount requests.
function reactHooks() {
  const slots = []
  let cursor = 0
  let effects = []
  const changed = (old, next) => !old || !next || old.length !== next.length || next.some((value, i) => !Object.is(value, old[i]))
  return {
    begin() { cursor = 0 },
    flushEffects() { const pending = effects; effects = []; for (const run of pending) run() },
    unmount() { for (const slot of slots) slot?.cleanup?.() },
    api: {
      useState(initial) {
        const i = cursor++
        if (!slots[i]) slots[i] = { value: typeof initial === 'function' ? initial() : initial }
        return [slots[i].value, next => { slots[i].value = typeof next === 'function' ? next(slots[i].value) : next }]
      },
      useRef(initial) {
        const i = cursor++
        if (!slots[i]) slots[i] = { current: initial }
        return slots[i]
      },
      useCallback(callback, deps) {
        const i = cursor++
        if (!slots[i] || changed(slots[i].deps, deps)) slots[i] = { value: callback, deps }
        return slots[i].value
      },
      useEffect(effect, deps) {
        const i = cursor++
        if (!slots[i] || changed(slots[i].deps, deps)) {
          const previous = slots[i]
          slots[i] = { deps }
          effects.push(() => { previous?.cleanup?.(); slots[i].cleanup = effect() })
        }
      },
    },
  }
}

function harness(stored, cachedCatalog, storedMirror) {
  const hooks = reactHooks()
  const memory = new Map(stored === undefined ? [] : [[KEY, stored]])
  if (storedMirror !== undefined) memory.set(MIRROR_KEY, storedMirror)
  if (cachedCatalog) memory.set(CACHE_KEY, cachedCatalog)
  const disk = new Map(memory)
  const state = {
    memory, disk, lists: [], mirrorCalls: [], localLists: [], toggles: [], installs: [], updates: [], moduleReloads: [], storeCalls: [], toasts: [], errors: [], listeners: [],
    onList: async repository => catalog(repository),
    onLocalList: async () => [],
    onToggle: async () => {},
    onInstall: async id => ({ id, name: 'Timer', version: '1' }),
    onUpdate: async id => ({ id, name: 'Timer', version: '2' }),
    onSave: async () => {},
  }
  const store = {
    async get(key) { state.storeCalls.push(['get', key]); return memory.get(key) },
    async set(key, value) { state.storeCalls.push(['set', key, value]); memory.set(key, value) },
    async delete(key) { state.storeCalls.push(['delete', key]); memory.delete(key) },
    async save() {
      state.storeCalls.push(['save', memory.get(KEY)])
      await state.onSave()
      disk.clear()
      for (const [key, value] of memory) disk.set(key, value)
    },
  }
  const api = {
    DEFAULT_PLUGIN_REPOSITORY: OFFICIAL,
    listPluginCatalog: async () => {
      state.localLists.push(true)
      return state.onLocalList()
    },
    listExternalPlugins: async () => [],
    listRepositoryPlugins: async (repository, mirror) => {
      state.lists.push(repository)
      state.mirrorCalls.push(mirror)
      return state.onList(repository, mirror)
    },
    installRepositoryPlugin: async (...args) => {
      state.installs.push(args)
      return state.onInstall(...args)
    },
    updateRepositoryPlugin: async (...args) => {
      state.updates.push(args)
      return state.onUpdate(...args)
    },
    setExternalPluginEnabled: async (id, enabled) => {
      state.toggles.push([id, enabled])
      return state.onToggle(id, enabled)
    },
    uninstallExternalPlugin: async () => { throw new Error('Unexpected uninstall in repository-source test') },
  }
  const evaluate = (compiled, dependencies, filename) => {
    const exports = {}
    runInNewContext(compiled, {
      exports,
      require(id) {
        assert.ok(Object.hasOwn(dependencies, id), `Unexpected dependency ${id} in ${filename}`)
        return dependencies[id]
      },
      console: { warn: (...args) => state.errors.push(args), error: (...args) => state.errors.push(args) },
    }, { filename })
    return exports
  }
  const settings = evaluate(sourceModule, {
    '../../../api/tauri': api,
    '../../lib/settingsStore': { getSettingsStore: async () => store },
  }, 'pluginRepositorySource.mock.cjs')
  const translate = key => key
  const hook = evaluate(catalogModule, {
    react: hooks.api,
    '@tauri-apps/api/event': {
      listen: async (name, callback) => {
        const listener = { name, callback, disposed: false }
        state.listeners.push(listener)
        return () => { listener.disposed = true }
      },
      emit: async () => {},
    },
    '../../../api/tauri': api,
    '../../../plugins/loadExternalPlugins': { loadExternalPlugins: async (...args) => { state.moduleReloads.push(args); return [] } },
    '../../i18n': { useT: () => translate },
    '../../ui/toast': { showToast: (...args) => state.toasts.push(args) },
    './pluginRepositorySource': settings,
  }, 'usePluginCatalog.mock.cjs')
  const render = () => { hooks.begin(); const value = hook.usePluginCatalog(); hooks.flushEffects(); return value }
  return {
    state, settings,
    get current() { return render() },
    async mount() { render(); await flush(); return render() },
    unmount: hooks.unmount,
  }
}

for (const stored of [undefined, null, '', '   ', 42]) {
  test(`missing or invalid saved source falls back to official (${JSON.stringify(stored)})`, async () => {
    const h = harness(stored)
    assert.equal(await h.settings.readPluginRepository(), OFFICIAL)
    const current = await h.mount()
    assert.equal(current.source, OFFICIAL)
    assert.equal(current.repository.repository, OFFICIAL)
    assert.deepEqual(h.state.lists, [OFFICIAL])
    assert.equal(h.state.storeCalls.some(([action]) => action === 'save'), false)
  })
}

test('saved repository is restored on mount, not silently reset to official', async () => {
  const h = harness(CUSTOM)
  const current = await h.mount()
  assert.equal(current.source, CUSTOM)
  assert.equal(current.repository.repository, CUSTOM)
  assert.deepEqual(h.state.lists, [CUSTOM])
  assert.equal(h.state.disk.get(KEY), CUSTOM)
})

test('source changes only after validation AND Store.save both succeed', async () => {
  const h = harness(OFFICIAL)
  await h.mount()
  const oldCatalog = h.current.repository
  const validation = deferred()
  const saving = deferred()
  const nextCatalog = catalog(CUSTOM, NEW_SHA)
  h.state.onList = async () => validation.promise
  h.state.onSave = async () => saving.promise
  const operation = h.current.changeSource('  https://github.com/example/custom-plugins  ')
  await flush()
  assert.equal(h.current.sourceBusy, true)
  assert.equal(h.current.source, OFFICIAL)
  assert.equal(h.current.repository, oldCatalog)
  assert.equal(h.state.memory.get(KEY), OFFICIAL)
  assert.equal(h.state.storeCalls.some(([action]) => action === 'save'), false)
  assert.equal(h.state.lists.at(-1), 'https://github.com/example/custom-plugins')
  validation.resolve(nextCatalog)
  await flush()
  assert.equal(h.state.memory.get(KEY), CUSTOM)
  assert.equal(h.state.disk.get(KEY), OFFICIAL)
  assert.equal(h.current.source, OFFICIAL)
  assert.equal(h.current.repository, oldCatalog)
  saving.resolve()
  await operation
  assert.equal(h.current.source, CUSTOM)
  assert.equal(h.current.repository, nextCatalog)
  assert.equal(h.state.disk.get(KEY), CUSTOM)
  assert.equal(h.current.sourceBusy, false)
})

test('backend validation failure retains old source/catalog and never writes Store', async () => {
  const h = harness(OFFICIAL)
  await h.mount()
  const before = h.current.repository
  h.state.onList = async () => { throw new Error('invalid repository') }
  await assert.rejects(h.current.changeSource('bad/source'), /invalid repository/)
  assert.equal(h.current.source, OFFICIAL)
  assert.equal(h.current.repository, before)
  assert.equal(h.current.sourceBusy, false)
  assert.equal(h.state.memory.get(KEY), OFFICIAL)
  assert.equal(h.state.disk.get(KEY), OFFICIAL)
  // 只关心插件源写入：目录缓存（plugin_catalog_cache）是刷新成功后的旁路缓存，不算源被写。
  assert.equal(h.state.storeCalls.some(([action, key]) => action === 'save' || (action === 'set' && key === KEY)), false)
})

test('save failure retains old catalog and restores both in-memory and persisted source', async () => {
  const h = harness(OFFICIAL)
  await h.mount()
  const before = h.current.repository
  let attempts = 0
  h.state.onSave = async () => { if (++attempts === 1) throw new Error('disk full') }
  await assert.rejects(h.current.changeSource(CUSTOM, null), /disk full/)
  assert.equal(h.current.source, OFFICIAL)
  assert.equal(h.current.repository, before)
  assert.equal(h.current.sourceBusy, false)
  assert.equal(h.state.memory.get(KEY), OFFICIAL)
  assert.equal(h.state.disk.get(KEY), OFFICIAL)
  assert.equal(h.state.memory.has(MIRROR_KEY), false)
  assert.equal(h.state.disk.has(MIRROR_KEY), false)
  assert.deepEqual(h.state.storeCalls.filter(([action]) => action === 'save'), [['save', CUSTOM], ['save', OFFICIAL]])
  assert.equal(h.state.toasts.some(([message]) => message === 'pluginMarket.sourceSaved'), false)
})

test('failed first-ever save deletes the new in-memory key rather than leaving an autoSave trap', async () => {
  const h = harness()
  await h.mount()
  let attempts = 0
  h.state.onSave = async () => { if (++attempts === 1) throw new Error('cannot save') }
  await assert.rejects(h.current.changeSource(CUSTOM, null), /cannot save/)
  assert.equal(h.state.memory.has(KEY), false)
  assert.equal(h.state.disk.has(KEY), false)
  assert.ok(h.state.storeCalls.some(([action, key]) => action === 'delete' && key === KEY))
  assert.equal(h.current.source, OFFICIAL)
})

test('even if rollback save also fails, in-memory source is restored and original error propagates', async () => {
  const h = harness(OFFICIAL)
  await h.mount()
  h.state.onSave = async () => { throw new Error('persistent save failure') }
  await assert.rejects(h.current.changeSource(CUSTOM, null), /persistent save failure/)
  assert.equal(h.state.memory.get(KEY), OFFICIAL)
  assert.equal(h.state.disk.get(KEY), OFFICIAL)
  assert.equal(h.current.source, OFFICIAL)
  assert.equal(h.state.errors.length, 1)
})

test('restoring official source persists it and survives a later catalog refresh', async () => {
  const h = harness(CUSTOM)
  await h.mount()
  await h.current.changeSource(OFFICIAL)
  assert.equal(h.current.source, OFFICIAL)
  assert.equal(h.state.disk.get(KEY), OFFICIAL)
  await h.current.refreshRemote()
  assert.equal(h.state.lists.at(-1), OFFICIAL)
  assert.equal(h.current.repository.repository, OFFICIAL)
})

for (const lateFailure of [false, true]) {
  test(`old source refresh cannot overwrite switched source (${lateFailure ? 'late rejection' : 'late success'})`, async () => {
    const h = harness(OFFICIAL)
    await h.mount()
    const oldRequest = deferred()
    h.state.onList = async repository => repository === OFFICIAL ? oldRequest.promise : catalog(repository, NEW_SHA)
    const refreshing = h.current.refreshRemote()
    await flush()
    await h.current.changeSource(CUSTOM, null)
    if (lateFailure) oldRequest.reject(new Error('old source timeout'))
    else oldRequest.resolve(catalog(OFFICIAL, '3'.repeat(40)))
    await refreshing
    assert.equal(h.current.source, CUSTOM)
    assert.equal(h.current.repository.repository, CUSTOM)
    assert.equal(h.current.repository.commit, NEW_SHA)
    assert.equal(h.current.remoteError, '')
    assert.equal(h.current.loadingRemote, false)
  })
}

test('install passes the catalog snapshot repository and commit explicitly', async () => {
  const h = harness(CUSTOM)
  h.state.onList = async repository => catalog(repository, NEW_SHA)
  await h.mount()
  await h.current.install('timer')
  assert.deepEqual(h.state.installs, [['timer', NEW_SHA, CUSTOM, null]])
})

test('an install callback captured before switching source cannot install from stale cards', async () => {
  const h = harness(OFFICIAL)
  await h.mount()
  const staleInstall = h.current.install
  await h.current.changeSource(CUSTOM, null)
  await staleInstall('timer')
  assert.deepEqual(h.state.installs, [])
  assert.ok(h.state.toasts.some(([message, kind]) => message === 'pluginMarket.operationFailed' && kind === 'error'))
})

test('source validation holds the operation lock against install and another source switch', async () => {
  const h = harness(OFFICIAL)
  await h.mount()
  const validation = deferred()
  h.state.onList = async () => validation.promise
  const switching = h.current.changeSource(CUSTOM, null)
  await h.current.install('timer')
  await assert.rejects(h.current.changeSource('another/source'), /pluginMarket.sourceWait/)
  assert.deepEqual(h.state.installs, [])
  assert.deepEqual(h.state.lists, [OFFICIAL, CUSTOM])
  validation.resolve(catalog(CUSTOM, NEW_SHA))
  await switching
  await h.current.install('timer')
  assert.deepEqual(h.state.installs, [['timer', NEW_SHA, CUSTOM, null]])
})

test('installation holds the lock against source switches until it settles', async () => {
  const h = harness(OFFICIAL)
  await h.mount()
  const installing = deferred()
  h.state.onInstall = async () => installing.promise
  const operation = h.current.install('timer')
  assert.equal(h.current.busyId, 'timer')
  await assert.rejects(h.current.changeSource(CUSTOM, null), /pluginMarket.sourceWait/)
  assert.deepEqual(h.state.lists, [OFFICIAL])
  assert.equal(h.state.memory.get(KEY), OFFICIAL)
  installing.resolve({ id: 'timer', name: 'Timer' })
  await operation
  assert.equal(h.current.busyId, null)
  await h.current.changeSource(CUSTOM, null)
  assert.equal(h.current.source, CUSTOM)
})

test('hook unmount unsubscribes mocked Tauri events', async () => {
  const h = harness(OFFICIAL)
  await h.mount()
  assert.deepEqual(h.state.listeners.map(item => item.name), ['plugins-reloaded', 'plugin-enabled-changed'])
  h.unmount()
  assert.ok(h.state.listeners.every(item => item.disposed))
})

test('update replaces the installed package from the same snapshot and reloads modules', async () => {
  const h = harness(CUSTOM)
  h.state.onList = async repository => catalog(repository, NEW_SHA)
  await h.mount()
  assert.equal(await h.current.update('timer'), true)
  assert.deepEqual(h.state.updates, [['timer', NEW_SHA, CUSTOM, null]])
  assert.equal(h.state.moduleReloads.length, 1)
  assert.equal(h.state.moduleReloads[0][0].force, true)
  assert.ok(h.state.toasts.some(([message]) => message === 'pluginMarket.updatedMessage'))
  assert.equal(h.current.busyId, null)
})

test('update refuses to run without a catalog snapshot', async () => {
  const h = harness(OFFICIAL)
  h.state.onList = async () => { throw new Error('offline') }
  await h.mount()
  assert.equal(h.current.repository, null)
  assert.equal(await h.current.update('timer'), false)
  assert.deepEqual(h.state.updates, [])
  assert.ok(h.state.toasts.some(([message, kind]) => message === 'pluginMarket.operationFailed' && kind === 'error'))
})

test('cached catalog shows versions before the refreshed catalog arrives', async () => {
  const h = harness(OFFICIAL, catalog(OFFICIAL, OLD_SHA))
  const refresh = deferred()
  h.state.onList = async () => refresh.promise
  await h.mount()
  assert.equal(h.current.repository.commit, OLD_SHA)
  assert.equal(h.current.loadingRemote, true)
  refresh.resolve(catalog(OFFICIAL, NEW_SHA))
  await flush()
  assert.equal(h.current.repository.commit, NEW_SHA)
  assert.equal(h.current.loadingRemote, false)
})

test('a just-fetched cached catalog skips the automatic refresh', async () => {
  const h = harness(OFFICIAL, { ...catalog(OFFICIAL, OLD_SHA), fetchedAt: Date.now() })
  await h.mount()
  assert.deepEqual(h.state.lists, [])
  assert.equal(h.current.repository.commit, OLD_SHA)
  assert.equal(h.current.loadingRemote, false)
  // 手动刷新仍然会去拉一次目录。
  await h.current.refreshRemote()
  assert.deepEqual(h.state.lists, [OFFICIAL])
})

test('mirror rate limiting gets its own message instead of a generic failure', async () => {
  const h = harness(OFFICIAL)
  h.state.onList = async () => { throw new Error('source_rate_limited') }
  await h.mount()
  assert.equal(h.current.remoteError, 'pluginMarket.sourceRateLimited')
  assert.equal(h.current.repository, null)
})

test('missing or invalid saved mirror settings default to disabled with the built-in site', async () => {
  for (const stored of [undefined, null, false, {}, { enabled: true }, { enabled: true, site: 'http://bad' }, 'not a site']) {
    const h = harness(OFFICIAL, undefined, stored)
    const settings = await h.settings.readGithubMirror()
    assert.equal(settings.enabled, false, `enabled for ${JSON.stringify(stored)}`)
    assert.equal(settings.site, h.settings.DEFAULT_GITHUB_MIRROR_SITE)
  }
})

test('mirror site input accepts bare host or https site root and rejects non-site values', () => {
  const h = harness(OFFICIAL)
  for (const input of ['gh-proxy.com', 'gh-proxy.com/', 'https://gh-proxy.com', 'https://gh-proxy.com/', '  HTTPS://GH-PROXY.COM/  ']) {
    assert.equal(h.settings.normalizeMirrorSite(input), 'gh-proxy.com')
  }
  for (const input of [
    '', '   ', 'http://gh-proxy.com', 'gh-proxy.com/mirror', 'gh-proxy.com?x=1', 'gh-proxy.com#frag',
    'user@gh-proxy.com', 'localhost', '127.0.0.1', 'gh-proxy', 'gh-proxy..com', '-gh.com', 'gh-.com',
    'gh-proxy.com:8443',
  ]) {
    assert.equal(h.settings.normalizeMirrorSite(input), null, `accepted ${JSON.stringify(input)}`)
  }
})

test('legacy saved mirror boolean migrates to the default mirror site', async () => {
  const h = harness(OFFICIAL, undefined, true)
  const current = await h.mount()
  assert.equal(current.mirror, h.settings.DEFAULT_GITHUB_MIRROR_SITE)
  assert.equal(current.mirrorSite, h.settings.DEFAULT_GITHUB_MIRROR_SITE)
  assert.deepEqual(h.state.mirrorCalls, [h.settings.DEFAULT_GITHUB_MIRROR_SITE])
})

test('saved custom mirror site is restored and passed to catalog, install and update', async () => {
  const h = harness(OFFICIAL, undefined, { enabled: true, site: 'gh-proxy.org' })
  h.state.onList = async repository => catalog(repository, NEW_SHA)
  const current = await h.mount()
  assert.equal(current.mirror, 'gh-proxy.org')
  assert.equal(current.mirrorSite, 'gh-proxy.org')
  assert.deepEqual(h.state.mirrorCalls, ['gh-proxy.org'])
  await current.install('timer')
  await current.update('timer')
  assert.deepEqual(h.state.installs, [['timer', NEW_SHA, OFFICIAL, 'gh-proxy.org']])
  assert.deepEqual(h.state.updates, [['timer', NEW_SHA, OFFICIAL, 'gh-proxy.org']])
})

test('switching to mirror acceleration saves the normalized site and official keeps it for next time', async () => {
  const h = harness(OFFICIAL)
  await h.mount()
  await h.current.changeSource(OFFICIAL, 'https://gh-proxy.org/')
  assert.equal(h.current.mirror, 'gh-proxy.org')
  assert.equal(h.current.mirrorSite, 'gh-proxy.org')
  assert.equal(h.state.mirrorCalls.at(-1), 'gh-proxy.org')
  assert.equal(h.state.disk.get(MIRROR_KEY).enabled, true)
  assert.equal(h.state.disk.get(MIRROR_KEY).site, 'gh-proxy.org')

  await h.current.changeSource(OFFICIAL, null)
  assert.equal(h.current.mirror, null)
  assert.equal(h.current.mirrorSite, 'gh-proxy.org')
  assert.equal(h.state.disk.get(MIRROR_KEY).enabled, false)
  assert.equal(h.state.disk.get(MIRROR_KEY).site, 'gh-proxy.org')
  await h.current.refreshRemote()
  assert.equal(h.state.mirrorCalls.at(-1), null)

  // 再次开启镜像加速时沿用上次保存的镜像站。
  await h.current.changeSource(OFFICIAL, 'gh-proxy.org')
  assert.equal(h.current.mirror, 'gh-proxy.org')
  assert.equal(h.state.disk.get(MIRROR_KEY).enabled, true)
  assert.equal(h.state.disk.get(MIRROR_KEY).site, 'gh-proxy.org')
})

test('invalid mirror site is rejected before validating the source or saving', async () => {
  const h = harness(OFFICIAL)
  await h.mount()
  const listsBefore = h.state.lists.length
  await assert.rejects(h.current.changeSource(OFFICIAL, 'http://gh-proxy.com'), /pluginMarket.mirrorSiteInvalid/)
  assert.equal(h.state.lists.length, listsBefore)
  assert.equal(h.current.mirror, null)
  assert.equal(h.current.sourceBusy, false)
  assert.equal(h.state.memory.has(MIRROR_KEY), false)
})

test('mirror validation failure retains old source and mirror without saving', async () => {
  const h = harness(OFFICIAL)
  await h.mount()
  h.state.onList = async () => { throw new Error('repository request failed') }
  await assert.rejects(h.current.changeSource(OFFICIAL, 'dead-mirror.example'), /repository request failed/)
  assert.equal(h.current.mirror, null)
  assert.equal(h.current.source, OFFICIAL)
  assert.equal(h.current.sourceBusy, false)
  assert.equal(h.state.memory.has(MIRROR_KEY), false)
  assert.equal(h.state.disk.has(MIRROR_KEY), false)
})

test('custom repository sources never use a saved mirror route', async () => {
  const h = harness(CUSTOM, undefined, { enabled: true, site: 'gh-proxy.org' })
  const current = await h.mount()
  assert.equal(current.mirror, null)
  assert.equal(current.mirrorSite, 'gh-proxy.org')
  assert.deepEqual(h.state.mirrorCalls, [null])
})

const pluginEntry = enabled => ({
  info: { id: 'demo', name: 'Demo', version: '1', enabled },
  iconDataUrl: null,
})

test('toggle waits for backend persistence before quietly refreshing the local catalog', async () => {
  const h = harness(OFFICIAL)
  let persisted = false
  const pending = deferred()
  h.state.onLocalList = async () => [pluginEntry(persisted)]
  h.state.onToggle = async (_id, enabled) => {
    await pending.promise
    persisted = enabled
  }
  const current = await h.mount()
  assert.equal(current.installed[0].info.enabled, false)

  const operation = current.toggle('demo', true)
  await flush()
  assert.equal(h.current.busyId, 'demo')
  assert.deepEqual(h.state.toggles, [['demo', true]])
  assert.equal(h.state.localLists.length, 1, 'catalog is not refreshed before the backend confirms')
  assert.equal(h.current.installed[0].info.enabled, false, 'the switch does not optimistically flip')

  pending.resolve()
  assert.equal(await operation, true)
  assert.equal(h.state.localLists.length, 2, 'catalog is reloaded after persistence succeeds')
  assert.equal(h.current.installed[0].info.enabled, true)
  assert.equal(h.current.busyId, null)
})

test('toggle failure reports an error and reloads backend truth without flipping the switch', async () => {
  const h = harness(OFFICIAL)
  h.state.onLocalList = async () => [pluginEntry(false)]
  h.state.onToggle = async () => { throw new Error('disk full') }
  const current = await h.mount()

  assert.equal(await current.toggle('demo', true), false)
  assert.equal(h.state.localLists.length, 2)
  assert.equal(h.current.installed[0].info.enabled, false)
  assert.equal(h.current.busyId, null)
  assert.equal(h.state.toasts.length, 1)
  assert.equal(h.state.toasts[0][1], 'error')
})
