import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { test } from 'node:test'
import { runInNewContext } from 'node:vm'
import React from 'react'
import * as jsxRuntime from 'react/jsx-runtime'
import { renderToStaticMarkup } from 'react-dom/server'
import ts from 'typescript'

// Execute the real TSX and shared validator. Only host I/O, hook scheduling and time
// are controlled: no browser, network, AppData, dev server or extra dependencies.
// Radix Themes / lucide stand-ins: the cards now compose Radix components. Rendering the real
// package would hand this harness' hooks to another React copy, so keep DOM-shaped stand-ins.
const Radix = {
  Theme: ({ children }) => children,
  Button: ({ variant, children, ...rest }) => React.createElement('button', { ...rest, className: `rt-Button rt-variant-${variant ?? 'solid'}` }, children),
  IconButton: ({ variant, children, ...rest }) => React.createElement('button', { ...rest, className: 'rt-IconButton' }, children),
  TextField: { Root: rest => React.createElement('input', rest) },
  Select: {
    Root: ({ value, onValueChange, disabled, children }) => React.createElement('select', { value, disabled, onChange: event => onValueChange?.(event.currentTarget.value) }, children),
    Trigger: () => null,
    Content: ({ children }) => React.createElement(React.Fragment, null, children),
    Item: ({ value, children }) => React.createElement('option', { value }, children),
  },
}

// HeroUI v3 stand-ins for the cards. HeroUI's Select is a compound tree, so the stub keeps
// the root component shape and exposes value/onChange directly for the tests.
class ToastQueueStub {
  constructor() { this.seq = 0 }
  add() { return `notice-${++this.seq}` }
  close() {}
  destroy() {}
}
const HeroUI = {
  Button: ({ variant, children, className, ...rest }) => React.createElement('button', { ...rest, className: ['button', `button--${variant ?? 'primary'}`, className].filter(Boolean).join(' ') }, children),
  Select: ({ value, onChange, isDisabled, className }) => React.createElement('div', { className, 'data-value': value, 'data-disabled': isDisabled, onChange }),
  ListBox: { Item: ({ children }) => React.createElement('div', null, children), ItemIndicator: () => null },
  Toast: { Provider: ({ children }) => React.createElement(React.Fragment, null, children) },
  ToastQueue: ToastQueueStub,
}

const sources = new Map()
function compiled(relative) {
  if (sources.has(relative)) return sources.get(relative)
  const source = readFileSync(new URL(relative, import.meta.url), 'utf8')
  const result = ts.transpileModule(source.replaceAll('import.meta.env.DEV', 'false'), {
    compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022, jsx: ts.JsxEmit.ReactJSX },
    transformers: { before: [context => {
      const visit = node => ts.isCallExpression(node) && node.expression.kind === ts.SyntaxKind.ImportKeyword
        ? ts.factory.createCallExpression(ts.factory.createPropertyAccessExpression(ts.factory.createIdentifier('globalThis'), '__testImport'), undefined, node.arguments)
        : ts.visitEachChild(node, visit, context)
      return node => ts.visitNode(node, visit)
    }] },
  }).outputText
  sources.set(relative, result)
  return result
}

const flush = async () => { for (let i = 0; i < 30; i++) await Promise.resolve() }
const deferred = () => {
  let resolve, reject
  const promise = new Promise((yes, no) => { resolve = yes; reject = no })
  return { promise, resolve, reject }
}
function clock() {
  const timers = new Map()
  let now = 0, nextId = 0
  return {
    Date: class extends Date { static now() { return now } },
    setTimeout(fn, delay) { const id = ++nextId; timers.set(id, { at: now + delay, fn }); return id },
    clearTimeout(id) { timers.delete(id) },
    advance(ms) {
      const target = now + ms
      while (true) {
        const next = [...timers].filter(([, item]) => item.at <= target).sort((a, b) => a[1].at - b[1].at)[0]
        if (!next) break
        now = next[1].at
        timers.delete(next[0])
        next[1].fn()
      }
      now = target
    },
    get pending() { return timers.size },
  }
}
function hooks() {
  const slots = []
  let cursor = 0, effects = []
  const changed = (old, next) => !old || !next || old.length !== next.length || next.some((value, i) => !Object.is(value, old[i]))
  const useEffect = (effect, deps) => {
    const index = cursor++
    const previous = slots[index]
    if (!previous || changed(previous.deps, deps)) {
      slots[index] = { deps }
      effects.push(() => { previous?.cleanup?.(); slots[index].cleanup = effect() })
    }
  }
  return {
    begin() { cursor = 0 },
    flushEffects() { const pending = effects; effects = []; for (const run of pending) run() },
    unmount() { for (const slot of slots) slot?.cleanup?.() },
    api: {
      useState(initial) {
        const index = cursor++
        if (!slots[index]) slots[index] = { value: typeof initial === 'function' ? initial() : initial }
        return [slots[index].value, next => { slots[index].value = typeof next === 'function' ? next(slots[index].value) : next }]
      },
      useRef(initial) {
        const index = cursor++
        if (!slots[index]) slots[index] = { current: initial }
        return slots[index]
      },
      useEffect, useLayoutEffect: useEffect,
      useSyncExternalStore(subscribe, snapshot) {
        const index = cursor++
        if (!slots[index]) slots[index] = { cleanup: subscribe(() => {}) }
        return snapshot()
      },
    },
  }
}

function harness() {
  const time = clock()
  const modules = new Map(), instances = new Map(), listeners = new Map()
  let active, nextId = 0
  const state = {
    registry: new Map(), reads: [], imports: [], created: [], revoked: [], warnings: [],
    source: async () => 'export default function Card() {}',
    module: { default: () => React.createElement('div', null, 'Imported React card') },
    importer: null,
    updateSource: 'auto', savedSources: [], opened: [], failSaveSource: false,
    replyCalls: [], failReply: false,
    blockedApps: [], blockedTitles: [], clipboard: [],
    threadPages: {},
  }
  const registry = { getPlugin: id => state.registry.get(id) }
  const usePluginRegistry = select => select(registry)
  usePluginRegistry.getState = () => registry
  const react = {
    ...React,
    useId: () => `test-${++nextId}`,
    ...Object.fromEntries(['useState', 'useRef', 'useEffect', 'useLayoutEffect', 'useSyncExternalStore'].map(name => [name, (...args) => active.api[name](...args)])),
  }
  const dependencies = {
    react, 'react/jsx-runtime': jsxRuntime,
    '../app/i18n': { useT: () => key => key === 'common.close' ? 'Close' : key },
    '../stores/pluginRegistry': { usePluginRegistry },
    '../api/tauri': {
      getPluginUiSource: async id => { state.reads.push(id); return state.source(id) },
      getUpdateSource: async () => state.updateSource,
      replyMobileBridge: async (eventId, text) => {
        if (state.failReply) throw new Error('通知已失效')
        state.replyCalls.push([eventId, text])
      },
      blockMobileApp: async (appName, packageName) => {
        state.blockedApps.push([appName, packageName])
        return {}
      },
      blockMobileTitle: async (title) => {
        state.blockedTitles.push(title)
        return {}
      },
      getMobileThreadMessages: async (threadKey, beforeId, limit) => {
        const page = state.threadPages[`${threadKey}|${beforeId}`] || { messages: [], has_more: false }
        return typeof page === 'function' ? page(limit) : page
      },
      setUpdateSource: async source => {
        if (state.failSaveSource) throw new Error('intentional source save failure')
        state.savedSources.push(source)
      },
    },
    '@tauri-apps/plugin-opener': { openUrl: async url => { state.opened.push(url) } },
    'react-aria': { UNSAFE_PortalProvider: ({ children }) => React.createElement(React.Fragment, null, children) },
    '../plugins/pluginRuntime': { ensurePluginRuntime() {} },
    '../plugins/pluginApi': { wrapPluginSource: (_id, source) => source },
    '@radix-ui/themes': Radix,
    '@heroui/react': HeroUI,
    'lucide-react': {
      X: () => React.createElement('span', { 'data-icon': 'x' }),
      MessageSquare: () => React.createElement('span', { 'data-icon': 'message' }),
      TriangleAlert: () => React.createElement('span', { 'data-icon': 'alert' }),
    },
  }
  function evaluate(relative) {
    if (modules.has(relative)) return modules.get(relative)
    const exports = {}
    runInNewContext(compiled(relative), {
      exports,
      require(id) {
        if (id.endsWith('.css')) return {}
        if (Object.hasOwn(dependencies, id)) return dependencies[id]
        if (id === '../plugins/pluginComponent') return evaluate('../src/plugins/pluginComponent.ts')
        if (id.startsWith('./')) {
          const name = id.slice(2)
          return evaluate(`../src/components/${name}.${name === 'pluginHostCardCache' ? 'ts' : 'tsx'}`)
        }
        throw new Error(`Unexpected dependency ${id} in ${relative}`)
      },
      console: { warn: (...args) => state.warnings.push(args), error: (...args) => state.warnings.push(args) },
      Blob, Date: time.Date, setTimeout: time.setTimeout, clearTimeout: time.clearTimeout,
      URL: {
        createObjectURL() { const url = `blob:card-${state.created.length + 1}`; state.created.push(url); return url },
        revokeObjectURL(url) { state.revoked.push(url) },
      },
      window: {
        addEventListener(name, callback) { listeners.set(name, callback) },
        removeEventListener(name, callback) { if (listeners.get(name) === callback) listeners.delete(name) },
      },
      navigator: {
        clipboard: { writeText: async text => { state.clipboard.push(text) } },
      },
      async __testImport(url) { state.imports.push(url); return state.importer ? state.importer(url) : state.module },
    }, { filename: relative })
    modules.set(relative, exports)
    if (relative.endsWith('ToastCardHeader.tsx')) expandable.add(exports.ToastCardHeader)
    if (relative.endsWith('ToastCloseButton.tsx')) expandable.add(exports.ToastCloseButton)
    return exports
  }
  const component = name => evaluate(`../src/components/${name}.tsx`).default
  return {
    state, time, listeners, component,
    cache: () => evaluate('../src/components/pluginHostCardCache.ts'),
    validator: () => evaluate('../src/plugins/pluginComponent.ts'),
    render(name, props, key = name, runEffects = true) {
      if (!instances.has(key)) instances.set(key, hooks())
      active = instances.get(key)
      active.begin()
      const element = component(name)(props)
      if (runEffects) active.flushEffects()
      return element
    },
    unmount(key) { instances.get(key)?.unmount() },
  }
}

const expandable = new WeakSet()
function descendants(node) {
  if (!React.isValidElement(node)) return []
  const rendered = expandable.has(node.type) ? [node.type(node.props)] : React.Children.toArray(node.props.children)
  return [node, ...rendered.flatMap(descendants)]
}
const radixButtonTypes = new Set([Radix.Button, Radix.IconButton, HeroUI.Button])
const buttons = node => descendants(node).filter(item => item.type === 'button' || radixButtonTypes.has(item.type))
const byClass = (node, name) => descendants(node).find(item => item.props.className?.split(' ').includes(name))
const byText = (node, text) => descendants(node).find(item => item.props.children === text)
const pluginEvent = {
  id: 'event-1', kind: 'test', event_type: 'test.tick', source: { type: 'plugin', name: 'test' },
  title: 'Plugin', body: '', level: 'info', sticky: false, actions: [{ id: 'ack', label: 'Done' }],
}
const owner = (extra = {}) => ({ manifest: { name: 'test', events: ['test'], version: '1' }, external: true, enabled: true, ...extra })

test('rest card preserves close, snooze, skip and hover-paused progress', () => {
  const h = harness(), calls = []
  const tree = h.render('RestToastCard', { title: 'Rest', body: 'Break', isHovered: true, onClose: () => calls.push('close'), onSnooze: minutes => calls.push(minutes), onSkip: () => calls.push('skip') })
  buttons(tree).forEach(button => button.props.onClick({ stopPropagation() {} }))
  assert.deepEqual(calls, ['close', 5, 10, 'skip'])
  assert.equal(byClass(tree, 'close-progress').props['data-paused'], true)
  const resumed = h.render('RestToastCard', { title: 'Rest', body: 'Break', isHovered: false })
  assert.equal(byClass(resumed, 'close-progress').props['data-paused'], undefined)
})

test('SDK card preserves sticky mode, bounded progress and action IDs', () => {
  const h = harness(), actions = [{ id: 'first', label: 'First' }, { id: 'last', label: 'Last' }]
  let action
  const tree = h.render('SdkToastCard', { title: 'SDK', body: 'Body', sticky: true, progress: { current: 25, total: 10 }, actions, onAction: id => { action = id } })
  buttons(tree).at(-1).props.onClick()
  assert.equal(action, 'last')
  const html = renderToStaticMarkup(tree)
  assert.match(html, /width:100%/)
  assert.equal(byClass(tree, 'close-progress'), undefined)
  assert.equal(buttons(tree).at(-1).props.variant, 'primary')
})

test('notification card keeps body activation separate from close and full action payloads', () => {
  const h = harness(), actions = [{ id: 'reply', label: 'Reply', payload: { target: 'source' } }]
  let activated = 0, closed = 0, stopped = 0, received
  const tree = h.render('NotificationToastCard', { title: 'Title', body: 'Title', appName: 'Messenger', bodyAction: true, isHovered: true, actions, onActivate: () => activated++, onClose: () => closed++, onAction: action => { received = action } })
  const event = { stopPropagation() { stopped++ } }
  tree.props.onClick()
  buttons(tree)[0].props.onClick(event)
  buttons(tree)[1].props.onClick(event)
  assert.equal(activated, 1)
  assert.equal(closed, 1)
  assert.equal(stopped, 2)
  assert.equal(received, actions[0])
  assert.doesNotMatch(renderToStaticMarkup(tree), /notif-body/)
  assert.equal(byClass(tree, 'close-progress').props['data-paused'], true)
})

test('mobile card renders transferred icons and hides a duplicate large avatar', () => {
  const h = harness()
  const icon = 'data:image/png;base64,AAAA'
  const appIcon = 'data:image/png;base64,BBBB'
  const basePayload = {
    app_name: 'QQ', package_name: 'com.tencent.mobileqq', title: '张三', body: '你好',
    notice_kind: 'normal',
  }
  const distinct = {
    id: 'icon-1', kind: 'mobile', sticky: false, title: '张三', body: '你好',
    payload: { ...basePayload, icon_data_url: icon, app_icon_data_url: appIcon },
  }
  const html = renderToStaticMarkup(h.render('MobileToastCard', { event: distinct }, 'MobileToastCard-icon'))
  assert.equal((html.match(/avatar-img/g) || []).length, 2)
  assert.match(html, /data:image\/png;base64,AAAA/)
  assert.match(html, /data:image\/png;base64,BBBB/)
  h.unmount('MobileToastCard-icon')

  const identical = {
    id: 'icon-2', kind: 'mobile', sticky: false, title: '张三', body: '你好',
    payload: { ...basePayload, icon_data_url: icon, app_icon_data_url: icon },
  }
  const single = renderToStaticMarkup(h.render('MobileToastCard', { event: identical }, 'MobileToastCard-icon-same'))
  assert.equal((single.match(/avatar-img/g) || []).length, 1)
  assert.match(single, /class="avatar[^"]*mini has-icon"/)
  h.unmount('MobileToastCard-icon-same')
})

test('mobile card replies through the backend, shows sent state, closes and keeps drafts on failure', async () => {
  const h = harness()
  const event = {
    id: 'mobile-1', kind: 'mobile', event_type: 'mobile.notification', sticky: true, title: '张三', body: '今晚回家吃饭吗',
    payload: { device_name: 'Pixel 6', app_name: '微信', title: '张三', body: '今晚回家吃饭吗', replyable: true },
  }
  let closed = 0
  const props = { event, isHovered: false, onClose: () => closed++ }
  let tree = h.render('MobileToastCard', props)
  assert.match(renderToStaticMarkup(tree), /微/)
  assert.doesNotMatch(renderToStaticMarkup(tree), /Pixel 6/)
  assert.match(renderToStaticMarkup(tree), /微信/)
  assert.match(renderToStaticMarkup(tree), /张三/)
  assert.match(renderToStaticMarkup(tree), /今晚回家吃饭吗/)
  const input = descendants(tree).find(item => item.type === 'input')
  input.props.onChange({ target: { value: ' 好的 ' } })
  tree = h.render('MobileToastCard', props)
  descendants(tree).find(item => item.type === 'form').props.onSubmit({ preventDefault() {}, stopPropagation() {} })
  await flush()
  assert.deepEqual(h.state.replyCalls, [['mobile-1', '好的']])
  tree = h.render('MobileToastCard', props)
  assert.match(renderToStaticMarkup(tree), /mobile.card.sent/)
  h.time.advance(500)
  assert.equal(closed, 1)
  h.unmount('MobileToastCard')
  assert.equal(h.time.pending, 0)

  h.state.failReply = true
  const failedKey = 'MobileToastCard-fail'
  tree = h.render('MobileToastCard', props, failedKey)
  const retryInput = descendants(tree).find(item => item.type === 'input')
  retryInput.props.onChange({ target: { value: '重试' } })
  tree = h.render('MobileToastCard', props, failedKey)
  descendants(tree).find(item => item.type === 'form').props.onSubmit({ preventDefault() {}, stopPropagation() {} })
  await flush()
  tree = h.render('MobileToastCard', props, failedKey)
  assert.match(renderToStaticMarkup(tree), /mobile\.card\.replyFailed/)
  assert.equal(descendants(tree).find(item => item.type === 'input').props.value, '重试')
  h.unmount(failedKey)
})

test('mobile failure card renders warning without reply controls', () => {
  const h = harness()
  const tree = h.render('MobileToastCard', {
    event: {
      id: 'fail-1', kind: 'mobile', sticky: false, title: '回复发送失败', body: 'Pixel 6：短信发送超时',
      payload: { mode: 'reply_failed', device_name: 'Pixel 6', title: '回复发送失败', body: 'Pixel 6：短信发送超时' },
    },
  })
  assert.match(renderToStaticMarkup(tree), /回复发送失败/)
  assert.equal(descendants(tree).some(item => item.type === 'input'), false)
  assert.equal(descendants(tree).some(item => item.type === 'form'), false)
})

test('mobile OTP card shows the code with copy action and no reply form', async () => {
  const h = harness()
  const tree = h.render('MobileToastCard', {
    event: {
      id: 'otp-1', kind: 'mobile', sticky: false, title: '95588', body: '您的验证码是 654321',
      payload: {
        device_name: 'Pixel 6', app_name: '信息', package_name: 'com.android.mms', title: '95588', body: '您的验证码是 654321',
        notice_kind: 'otp', otp: '654321', replyable: false, auto_hide_ms: 10000,
      },
    },
  })
  const html = renderToStaticMarkup(tree)
  assert.match(html, /otp-chip/)
  assert.match(html, /654321/)
  assert.match(html, /close-progress/)
  assert.equal(descendants(tree).some(item => item.type === 'input'), false)
  const copyButton = buttons(tree).find(item => item.props.className === 'copy-btn')
  copyButton.props.onClick({ stopPropagation() {} })
  await flush()
  assert.deepEqual(h.state.clipboard, ['654321'])
  const afterCopy = renderToStaticMarkup(h.render('MobileToastCard', {
    event: {
      id: 'otp-1', kind: 'mobile', sticky: false, title: '95588', body: '您的验证码是 654321',
      payload: { app_name: '信息', title: '95588', notice_kind: 'otp', otp: '654321', replyable: false },
    },
  }))
  assert.match(afterCopy, /copy-btn/)
  assert.doesNotMatch(afterCopy, /mobile\.card\.copied/)
  h.unmount('MobileToastCard')
})

test('mobile chat card merges bubbles, loads older history and keeps reply', async () => {
  const h = harness()
  const event = {
    id: 'chat-1', kind: 'mobile', sticky: true, title: '张三', body: '晚上吃啥',
    payload: {
      device_name: 'Pixel 6', app_name: '微信', package_name: 'com.tencent.mm', title: '张三', body: '晚上吃啥',
      notice_kind: 'chat', replyable: true, thread_key: 'mobile:thread:dev-1:com.tencent.mm:张三',
      thread_count: 2, has_more: true, messages: [{ id: 'm2', text: '晚上吃啥', at: 2000 }],
    },
  }
  h.state.threadPages['mobile:thread:dev-1:com.tencent.mm:张三|m2'] = {
    messages: [{ id: 'm1', text: '在吗', at: 1000 }], has_more: false,
  }
  const key = 'MobileToastCard-chat'
  let tree = h.render('MobileToastCard', { event }, key)
  let html = renderToStaticMarkup(tree)
  assert.match(html, /class="thread/)
  assert.match(html, /晚上吃啥/)
  assert.ok(descendants(tree).some(item => item.type === 'form'))
  const more = buttons(tree).find(item => item.props.className === 'thread-up')
  more.props.onClick({ stopPropagation() {} })
  await flush()
  tree = h.render('MobileToastCard', { event }, key)
  html = renderToStaticMarkup(tree)
  assert.match(html, /在吗/)
  assert.match(html, /晚上吃啥/)
  assert.equal(buttons(tree).some(item => item.props.className === 'thread-up'), false)
  h.unmount(key)
})

test('mobile card block actions persist the app or title and close the card', async () => {
  const h = harness()
  const event = {
    id: 'block-1', kind: 'mobile', sticky: false, title: '张三', body: '你好',
    payload: {
      device_name: 'Pixel 6', app_name: '微信', package_name: 'com.tencent.mm', title: '张三', body: '你好',
      notice_kind: 'normal', replyable: false,
    },
  }
  let closed = 0
  const key = 'MobileToastCard-block'
  let tree = h.render('MobileToastCard', { event, onClose: () => closed++ }, key)
  const actions = () => buttons(tree).filter(item => (item.props.className || '').startsWith('block-btn'))
  assert.equal(actions().length, 2)
  actions()[0].props.onClick({ stopPropagation() {} })
  tree = h.render('MobileToastCard', { event, onClose: () => closed++ }, key)
  assert.match(renderToStaticMarkup(tree), /is-armed/)
  assert.equal(closed, 0)
  actions()[0].props.onClick({ stopPropagation() {} })
  await flush()
  assert.deepEqual(h.state.blockedApps, [['微信', 'com.tencent.mm']])
  assert.equal(closed, 1)
  h.unmount(key)

  closed = 0
  const key2 = 'MobileToastCard-block-title'
  tree = h.render('MobileToastCard', { event, onClose: () => closed++ }, key2)
  actions()[1].props.onClick({ stopPropagation() {} })
  tree = h.render('MobileToastCard', { event, onClose: () => closed++ }, key2)
  actions()[1].props.onClick({ stopPropagation() {} })
  await flush()
  assert.deepEqual(h.state.blockedTitles, ['张三'])
  assert.equal(closed, 1)
  h.unmount(key2)
})

test('rest timer clamps progress and each SVG uses unique definitions; special day retains the flag', () => {
  const h = harness()
  const complete = renderToStaticMarkup(h.render('RestTimerBall', { restStreak: 5, breakMinutes: 5 }, 'ball-a'))
  const empty = renderToStaticMarkup(h.render('RestTimerBall', { restStreak: 0, breakMinutes: 0 }, 'ball-b'))
  assert.match(complete, /rest-timer--complete/)
  assert.match(complete, /stroke-dashoffset="0"/)
  assert.doesNotMatch(empty, /rest-timer--complete/)
  assert.notEqual(complete.match(/id="(rest-progress-gradient-[^"]+)"/)[1], empty.match(/id="(rest-progress-gradient-[^"]+)"/)[1])
  const special = h.render('SpecialDayToastCard', { title: 'Day', body: 'Text', tag: 'Tag', icon: 'CN', category: 'history' })
  assert.match(renderToStaticMarkup(special), /class="cn-flag"/)
  const lifeSpecial = renderToStaticMarkup(h.render('SpecialDayToastCard', { title: 'Day', body: 'Text', icon: '🎉', category: 'life' }, 'life'))
  assert.match(lifeSpecial, /background:color-mix\(in oklab, var\(--ct-info\) 10%, var\(--ct-surface\)\)/, 'life card must use an opaque tinted background')
  let closed = 0
  const timer = h.render('RestTimerToastCard', { title: 'Timer', body: 'Resting', restStreak: 1, breakMinutes: 5, onClose: () => closed++ })
  buttons(timer)[0].props.onClick({ stopPropagation() {} })
  assert.equal(closed, 1)
})

test('update card preserves source persistence, install, details, resize and busy state', async () => {
  const h = harness()
  h.state.updateSource = 'github'
  let installed, sourceChanged, toggled = 0, resized = 0
  const props = { version: '1.2.3', onInstall: source => { installed = source }, onSourceChange: source => { sourceChanged = source }, onToggleDetails: () => toggled++, onResize: () => resized++ }
  h.render('UpdateToastCard', props)
  await flush()
  let tree = h.render('UpdateToastCard', props)
  assert.equal(descendants(tree).find(item => item.type === HeroUI.Select).props.value, 'github')
  buttons(tree).at(-1).props.onClick()
  buttons(tree).at(-2).props.onClick()
  assert.equal(installed, 'github')
  assert.equal(toggled, 1)
  assert.equal(resized, 1)
  descendants(tree).find(item => item.type === HeroUI.Select).props.onChange('ghfast')
  await flush()
  assert.deepEqual(h.state.savedSources, ['ghfast'])
  assert.equal(sourceChanged, 'ghfast')
  tree = h.render('UpdateToastCard', { ...props, updateInstalling: true, downloadProgress: 42 })
  assert.equal(buttons(tree).filter(item => item.props['aria-label'] === 'Close').length, 0)
  assert.match(renderToStaticMarkup(tree), /42%/)
  assert.equal(buttons(tree).at(-1).props.isDisabled, true)
  h.unmount('UpdateToastCard')
  assert.equal(h.listeners.size, 0)
})

test('update notes load on request and its timeout, fallback and browser link remain usable', async () => {
  const h = harness(), props = { showUpdateBody: true, updateBody: 'Fallback notes' }
  let tree = h.render('UpdateToastCard', props)
  assert.equal(descendants(tree).some(item => item.type === 'iframe'), false)
  byText(tree, '加载官网最新说明').props.onClick()
  tree = h.render('UpdateToastCard', props)
  const frame = descendants(tree).find(item => item.type === 'iframe')
  assert.equal(frame.props.sandbox, 'allow-same-origin allow-scripts')
  assert.equal(h.time.pending, 1)
  frame.props.onLoad()
  assert.equal(h.time.pending, 0)
  buttons(tree).find(item => item.props.children === '浏览器打开 ↗').props.onClick()
  await flush()
  assert.deepEqual(h.state.opened, ['https://lanxiuyun.github.io/Catrace/latest/'])
  // A subsequent explicit request which never loads must expose retry and fallback text.
  frame.props.onError()
  tree = h.render('UpdateToastCard', props)
  byText(tree, '重试加载').props.onClick()
  h.time.advance(8000)
  tree = h.render('UpdateToastCard', props)
  assert.match(renderToStaticMarkup(tree), /Fallback notes/)
  assert.equal(descendants(tree).some(item => item.type === 'iframe'), false)
  h.unmount('UpdateToastCard')
  assert.equal(h.time.pending, 0)
})

test('update notes open at the full height first and settle on the height the site reports', () => {
  const h = harness(), props = { showUpdateBody: true, updateBody: 'Fallback notes' }
  const collapsed = h.render('UpdateToastCard', props)
  assert.equal(descendants(collapsed).some(item => item.type === 'iframe'), false)
  byText(collapsed, '加载官网最新说明').props.onClick()
  let tree = h.render('UpdateToastCard', props)
  let frame = descendants(tree).find(item => item.type === 'iframe')
  // 点击后说明区直接按上限撑开并给出加载提示，不能先塞一个矮的深色 iframe。
  assert.equal(frame.props.style.height, '27.5rem')
  assert.match(renderToStaticMarkup(tree), /正在加载官网最新说明…/)
  assert.doesNotMatch(readFileSync(new URL('../src/components/UpdateToastCard.css', import.meta.url), 'utf8'), /#11100f/)
  const contentWindow = {}
  frame.props.ref.current = { contentWindow }
  h.listeners.get('message')({ origin: 'https://lanxiuyun.github.io', source: contentWindow, data: { type: 'catrace-release-notes-height', height: 300 } })
  tree = h.render('UpdateToastCard', props)
  frame = descendants(tree).find(item => item.type === 'iframe')
  assert.equal(frame.props.style.height, '18.75rem')
  assert.doesNotMatch(renderToStaticMarkup(tree), /正在加载官网最新说明…/)
  assert.equal(h.time.pending, 0)
  h.unmount('UpdateToastCard')
})

for (const [kind, make] of [
  ['function', () => props => React.createElement('span', null, `${props.event.title}:function`)],
  ['memo', () => React.memo(props => React.createElement('span', null, `${props.event.title}:memo`))],
  ['forwardRef', () => React.forwardRef((props, ref) => React.createElement('span', { ref }, `${props.event.title}:forwardRef`))],
]) {
  test(`plugin host renders an enabled React ${kind} from the registry and forwards card callbacks`, () => {
    const h = harness(), Card = make(), calls = []
    h.state.registry.set('test', owner({ CardComponent: Card }))
    const tree = h.render('PluginHostCard', { event: pluginEvent, remainingMs: 2000, totalMs: 8000, onClose: () => calls.push('close'), onAction: (id, payload) => calls.push([id, payload]) })
    assert.match(renderToStaticMarkup(tree), new RegExp(`Plugin:${kind}`))
    assert.equal(tree.props.card, Card)
    assert.equal(tree.props.cardProps.remainingMs, 2000)
    tree.props.cardProps.onClose()
    tree.props.cardProps.onAction('reply', { text: 'yes' })
    assert.deepEqual(calls, ['close', ['reply', { text: 'yes' }]])
    assert.equal(h.state.reads.length, 0)
    assert.equal(h.state.imports.length, 0)
  })

  test(`plugin host dynamically loads a React ${kind}, caches it and revokes its Blob URL`, async () => {
    const h = harness(), Card = make()
    h.state.registry.set('test', owner())
    h.state.module = { Card }
    h.render('PluginHostCard', { event: pluginEvent })
    await flush()
    const tree = h.render('PluginHostCard', { event: { ...pluginEvent, id: 'event-2' } })
    assert.match(renderToStaticMarkup(tree), new RegExp(`Plugin:${kind}`))
    assert.equal(h.state.reads.length, 1)
    assert.equal(h.state.imports.length, 1)
    assert.equal(h.cache().getPluginHostCardCache().get('test'), Card)
    assert.deepEqual(h.state.revoked, h.state.created)
    assert.equal(h.time.pending, 0)
  })
}

test('disabled and uninstalled plugins never render cached modules or start source reads', () => {
  const h = harness()
  let executions = 0
  const Card = () => { executions++; return React.createElement('span', null, 'Active') }
  h.state.registry.set('test', owner({ CardComponent: Card }))
  renderToStaticMarkup(h.render('PluginHostCard', { event: pluginEvent }))
  assert.equal(executions, 1)
  for (const next of [owner({ enabled: false, CardComponent: Card }), undefined]) {
    if (next) h.state.registry.set('test', next)
    else h.state.registry.delete('test')
    const tree = h.render('PluginHostCard', { event: pluginEvent })
    assert.equal(tree.type, h.component('SdkToastCard'))
    renderToStaticMarkup(tree)
    assert.equal(executions, 1)
    assert.equal(h.cache().getPluginHostCardCache().has('test'), false)
    assert.equal(h.state.reads.length, 0)
    assert.equal(h.state.imports.length, 0)
  }
})

for (const stage of ['source', 'import']) {
  for (const revoke of ['disable', 'uninstall', 'generation']) {
    test(`pending plugin ${stage} cannot repopulate the cache after ${revoke}`, async () => {
      const h = harness(), pending = deferred()
      h.state.registry.set('test', owner())
      if (stage === 'source') h.state.source = () => pending.promise
      else h.state.importer = () => pending.promise
      h.render('PluginHostCard', { event: pluginEvent })
      await flush()
      if (revoke === 'disable') h.state.registry.set('test', owner({ enabled: false }))
      if (revoke === 'uninstall') h.state.registry.delete('test')
      if (revoke === 'generation') h.cache().clearPluginHostCardCache()
      pending.resolve(stage === 'source' ? 'module source' : h.state.module)
      await flush()
      assert.equal(h.cache().getPluginHostCardCache().size, 0)
      assert.equal(h.state.imports.length, stage === 'source' ? 0 : 1)
      assert.deepEqual(h.state.revoked, h.state.created)
      assert.equal(h.time.pending, 0)
    })
  }

  test(`plugin ${stage} timeout renders SDK error and late completion cannot cache a component`, async () => {
    const h = harness(), pending = deferred()
    h.state.registry.set('test', owner())
    if (stage === 'source') h.state.source = () => pending.promise
    else h.state.importer = () => pending.promise
    h.render('PluginHostCard', { event: pluginEvent })
    await flush()
    h.time.advance(10_000)
    await flush()
    const tree = h.render('PluginHostCard', { event: pluginEvent })
    assert.equal(tree.type, h.component('SdkToastCard'))
    assert.equal(tree.props.level, 'error')
    assert.match(tree.props.body, /Failed to load/)
    pending.resolve(stage === 'source' ? 'module source' : h.state.module)
    await flush()
    assert.equal(h.cache().getPluginHostCardCache().size, 0)
    assert.equal(h.state.imports.length, stage === 'source' ? 0 : 1)
    assert.deepEqual(h.state.revoked, h.state.created)
    assert.equal(h.time.pending, 0)
  })
}

test('Vue options-object exports fail to SDK fallback and never enter the React cache', async () => {
  const h = harness()
  h.state.registry.set('test', owner())
  h.state.module = { default: { setup() {}, render() {} } }
  h.render('PluginHostCard', { event: pluginEvent })
  await flush()
  const tree = h.render('PluginHostCard', { event: pluginEvent })
  assert.equal(tree.type, h.component('SdkToastCard'))
  assert.equal(tree.props.level, 'error')
  assert.equal(h.cache().getPluginHostCardCache().size, 0)
  assert.deepEqual(h.state.revoked, h.state.created)
  assert.equal(h.validator().isPluginComponent(h.state.module.default), false)
})

test('cache generation notifies subscribers and causes mounted host keys to change', () => {
  const h = harness(), Card = () => React.createElement('span', null, 'Card')
  h.state.registry.set('test', owner({ CardComponent: Card }))
  const first = h.render('PluginHostCard', { event: pluginEvent })
  const cache = h.cache(), before = cache.getPluginHostCardCacheGeneration()
  let notifications = 0
  const unsubscribe = cache.subscribePluginHostCardCache(() => notifications++)
  cache.clearPluginHostCardCache()
  assert.equal(cache.getPluginHostCardCache().size, 0)
  assert.equal(cache.getPluginHostCardCacheGeneration(), before + 1)
  assert.equal(notifications, 1)
  const second = h.render('PluginHostCard', { event: pluginEvent })
  assert.notEqual(first.key, second.key)
  unsubscribe()
  cache.clearPluginHostCardCache()
  assert.equal(notifications, 1)
})
