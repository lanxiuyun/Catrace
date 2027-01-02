import { DEFAULT_PLUGIN_REPOSITORY, type RepositoryPluginCatalog } from '../../../api/tauri'
import { getSettingsStore } from '../../lib/settingsStore'

const SOURCE_KEY = 'plugin_repository'
const MIRROR_KEY = 'plugin_github_mirror'
const CATALOG_CACHE_KEY = 'plugin_catalog_cache'

/** 内置 GitHub 镜像站；输入框默认填它，用户可以换成任意 https 镜像站域名。 */
export const DEFAULT_GITHUB_MIRROR_SITE = 'gh-proxy.com'

export interface GithubMirrorSettings {
  /** 是否通过镜像站下载 GitHub raw 文件与归档（API 调用始终直连 GitHub）。 */
  enabled: boolean
  /** 镜像站域名（如 `gh-proxy.com`）；关闭镜像时也保留，方便下次打开时回填输入框。 */
  site: string
}

/**
 * 把用户填写的镜像站规整为裸域名：接受 `gh-proxy.com`、`gh-proxy.com/` 或
 * `https://gh-proxy.com/`；只允许 https 站点根地址，路径、端口、账号与其他协议都返回 null。
 */
export function normalizeMirrorSite(input: string): string | null {
  if (typeof input !== 'string') return null
  const trimmed = input.trim().toLowerCase()
  if (!trimmed) return null
  const host = trimmed.startsWith('https://') ? trimmed.slice('https://'.length) : trimmed
  if (host.includes('://')) return null
  const root = host.endsWith('/') ? host.slice(0, -1) : host
  if (!root || root.length > 253) return null
  const labels = root.split('.')
  const labelValid = (label: string) => label.length > 0 && label.length <= 63
    && !label.startsWith('-') && !label.endsWith('-') && /^[a-z0-9-]+$/.test(label)
  if (labels.length < 2 || !labels.every(labelValid) || !/[a-z]/.test(labels[labels.length - 1])) return null
  return root
}

const mirrorSettingsFromStored = (value: unknown): GithubMirrorSettings => {
  // 旧版本只存布尔值：true 表示走内置镜像（原 ghfast.top，已失效，迁移到新默认镜像站）。
  if (value === true) return { enabled: true, site: DEFAULT_GITHUB_MIRROR_SITE }
  if (typeof value === 'string') {
    const site = normalizeMirrorSite(value)
    if (site) return { enabled: true, site }
  }
  if (value && typeof value === 'object') {
    const record = value as { enabled?: unknown; site?: unknown }
    const site = typeof record.site === 'string' ? normalizeMirrorSite(record.site) : null
    if (typeof record.enabled === 'boolean' && site) return { enabled: record.enabled, site }
  }
  return { enabled: false, site: DEFAULT_GITHUB_MIRROR_SITE }
}

export async function readPluginRepository(): Promise<string> {
  const store = await getSettingsStore()
  const value = await store.get<unknown>(SOURCE_KEY)
  return typeof value === 'string' && value.trim() ? value : DEFAULT_PLUGIN_REPOSITORY
}

/** 读取镜像加速开关与镜像站域名；旧版布尔值 `true` 迁移为默认镜像站。 */
export async function readGithubMirror(): Promise<GithubMirrorSettings> {
  const store = await getSettingsStore()
  return mirrorSettingsFromStored(await store.get<unknown>(MIRROR_KEY))
}

/** Validate first, then persist the repository and its download route together.
 * `mirror` is the normalized mirror site host, or null to download directly from GitHub. */
export async function savePluginRepository(repository: string, mirror: string | null): Promise<void> {
  const store = await getSettingsStore()
  const previousSource = await store.get<unknown>(SOURCE_KEY)
  const previousMirror = await store.get<unknown>(MIRROR_KEY)
  const previousSettings = mirrorSettingsFromStored(previousMirror)
  const nextMirror: GithubMirrorSettings = mirror === null
    ? { enabled: false, site: previousSettings.site }
    : { enabled: true, site: mirror }
  try {
    await store.set(SOURCE_KEY, repository)
    await store.set(MIRROR_KEY, nextMirror)
    await store.save()
  } catch (error) {
    // autoSave shares the same in-memory Store: restore both settings if saving failed.
    try {
      if (previousSource === undefined) await store.delete(SOURCE_KEY)
      else await store.set(SOURCE_KEY, previousSource)
      if (previousMirror === undefined) await store.delete(MIRROR_KEY)
      else await store.set(MIRROR_KEY, previousMirror)
      await store.save()
    } catch (restoreError) {
      console.error('Failed to restore plugin source settings', restoreError)
    }
    throw error
  }
}

/** 上一次成功拉到的仓库目录，附带写入时间，用来决定是否需要自动刷新。 */
export interface CachedPluginCatalog extends RepositoryPluginCatalog {
  fetchedAt: number
}

const isCachedPluginEntry = (value: unknown): value is RepositoryPluginCatalog['plugins'][number] => {
  if (!value || typeof value !== 'object') return false
  const entry = value as Record<string, unknown>
  return typeof entry.id === 'string' && typeof entry.name === 'string'
    && typeof entry.version === 'string' && typeof entry.description === 'string'
    && [entry.hasUi, entry.hasBackground, entry.hasSettings, entry.hasSidecar]
      .every((flag) => typeof flag === 'boolean')
}

/**
 * 上一次成功拉到的仓库目录。插件中心打开时先用它显示版本和更新提示，随后按新鲜度决定是否后台刷新：
 * 只接受同一插件源，结构不对或读失败都返回 null，绝不阻塞刷新。
 */
export async function readPluginCatalogCache(repository: string): Promise<CachedPluginCatalog | null> {
  try {
    const store = await getSettingsStore()
    const value = await store.get<unknown>(CATALOG_CACHE_KEY)
    if (!value || typeof value !== 'object') return null
    const cache = value as { repository?: unknown; commit?: unknown; plugins?: unknown; fetchedAt?: unknown }
    if (cache.repository !== repository || typeof cache.commit !== 'string' || !Array.isArray(cache.plugins)) return null
    const plugins = cache.plugins.filter(isCachedPluginEntry)
    if (plugins.length !== cache.plugins.length) return null
    return {
      repository,
      commit: cache.commit,
      plugins,
      fetchedAt: typeof cache.fetchedAt === 'number' && Number.isFinite(cache.fetchedAt) ? cache.fetchedAt : 0,
    }
  } catch {
    return null
  }
}

/** 目录缓存只是让下次打开更快（settings Store 已开 autoSave），写失败只记日志，不影响本次刷新。 */
export async function savePluginCatalogCache(catalog: RepositoryPluginCatalog): Promise<void> {
  try {
    const store = await getSettingsStore()
    // Store 是 autoSave：这里只写内存并落盘在后台，不再触发 source 那套「保存失败回滚」。
    await store.set(CATALOG_CACHE_KEY, { ...catalog, fetchedAt: Date.now() })
  } catch (error) {
    console.warn('Failed to cache plugin catalog', error)
  }
}
