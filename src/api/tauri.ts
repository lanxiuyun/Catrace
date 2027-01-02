import { Channel, invoke } from '@tauri-apps/api/core'
import { Update, type DownloadEvent } from '@tauri-apps/plugin-updater'

export interface AppConfig {
  enabled?: boolean
  window_minutes: number
  break_minutes: number
  snooze_interval_minutes: number
}

export interface DailyStats {
  active_minutes: number
  rest_minutes: number
}

/** 获取工作窗口与休息判定配置 */
export async function getConfig(): Promise<AppConfig> {
  return invoke('get_config')
}

/** 保存工作窗口与休息判定配置 */
export async function setConfig(config: AppConfig): Promise<void> {
  return invoke('set_config', { config })
}

export async function setRestPluginEnabled(enabled: boolean): Promise<void> {
  return invoke('set_rest_plugin_enabled', { enabled })
}

/** 跳过当前 block 的提醒，直到下一个 block 边界 */
export async function skipReminder(boundary: number): Promise<void> {
  return invoke('skip_reminder', { boundary })
}

/** 推迟提醒 N 分钟 */
export async function snoozeReminder(minutes: number): Promise<void> {
  return invoke('snooze_reminder', { minutes })
}

/** 获取静默启动开关 */
export async function getSilentStart(): Promise<boolean> {
  return invoke('get_silent_start')
}

/** 设置静默启动开关 */
export async function setSilentStart(enabled: boolean): Promise<void> {
  return invoke('set_silent_start', { enabled })
}

/** 获取轻量模式开关 */
export async function getLightweightMode(): Promise<boolean> {
  return invoke('get_lightweight_mode')
}

/** 设置轻量模式开关 */
export async function setLightweightMode(enabled: boolean): Promise<void> {
  return invoke('set_lightweight_mode', { enabled })
}

/** 获取界面语言，未设置时返回 null */
export async function getLocale(): Promise<string | null> {
  return invoke('get_locale')
}

/** 设置界面语言 */
export async function setLocale(locale: string): Promise<void> {
  return invoke('set_locale', { locale })
}

export const UPDATE_SOURCE_IDS = ['auto', 'ghfast', 'ghddlc', 'ghproxy', 'github'] as const
export type UpdateSourceId = (typeof UPDATE_SOURCE_IDS)[number]

export interface AppUpdateMetadata {
  rid: number
  currentVersion: string
  version: string
  date?: string
  body?: string
  rawJson: Record<string, unknown>
}

/** 当前检查/下载更新使用的源 */
export async function getUpdateSource(): Promise<UpdateSourceId> {
  const id = await invoke<string>('get_update_source')
  return (UPDATE_SOURCE_IDS as readonly string[]).includes(id)
    ? (id as UpdateSourceId)
    : 'auto'
}

/** 保存更新源，启动自动检查与手动检查都会用 */
export async function setUpdateSource(source: UpdateSourceId): Promise<void> {
  return invoke('set_update_source', { source })
}

/** 按所选源检查更新；返回 plugin-updater 的 Update，便于 downloadAndInstall */
export async function checkAppUpdate(opts?: {
  source?: string
  timeout?: number
}): Promise<Update | null> {
  const metadata = await invoke<AppUpdateMetadata | null>('check_app_update', {
    source: opts?.source ?? null,
    timeoutMs: opts?.timeout ?? 10000,
  })
  return metadata ? new Update(metadata) : null
}

/** 下载并安装。source=auto 时安装包 URL 按镜像顺序失败换源重试 */
export async function installAppUpdate(
  update: Update,
  source?: string,
  onEvent?: (event: DownloadEvent) => void,
): Promise<void> {
  const channel = new Channel<DownloadEvent>()
  if (onEvent) channel.onmessage = onEvent
  await invoke('install_app_update', {
    rid: update.rid,
    source: source ?? null,
    onEvent: channel,
  })
}

/** 获取「隐藏统计面板」开关 */
export async function getHideStats(): Promise<boolean> {
  return invoke('get_hide_stats')
}

/** 设置「隐藏统计面板」开关 */
export async function setHideStats(enabled: boolean): Promise<void> {
  return invoke('set_hide_stats', { enabled })
}

/** 获取今日活跃/休息分钟数 */
export async function getTodayStats(): Promise<DailyStats> {
  return invoke('get_today_stats')
}

/** 获取今日每分钟记录 */
export async function getTodayRecords(): Promise<[number, boolean][]> {
  return invoke('get_today_records')
}

/** 获取今日应用使用统计 */
export async function getAppStats(): Promise<[string, number][]> {
  return invoke('get_app_stats')
}

/** 打开日志目录 */
export async function openLogsDir(): Promise<void> {
  return invoke('open_logs_dir')
}

/** 前端日志写入后端统一日志文件 */
export async function logFrontend(level: 'info' | 'warn' | 'error', message: string): Promise<void> {
  return invoke('log_frontend', { payload: { level, message } })
}

/** 发送一条测试 Toast 通知 */
export async function testNotification(): Promise<void> {
  return invoke('test_notification')
}

/** 开始循环测试通知，每隔 intervalSeconds 秒触发一次 */
export async function startNotificationTest(intervalSeconds: number): Promise<void> {
  return invoke('start_notification_test', { intervalSeconds })
}

/** 停止循环测试通知 */
export async function stopNotificationTest(): Promise<void> {
  return invoke('stop_notification_test')
}

export interface AudioSessionInfo {
  pid: number
  process_name: string
  peak: number
  whitelisted: boolean
}

export interface MediaDebugInfo {
  audio_sessions: AudioSessionInfo[]
  audio_active: boolean
  audio_error: string | null

  focus_window_title: string
  focus_app_name: string
  focus_process_path: string

  media_active: boolean
  external_active: boolean
  active_seconds: number
  screen_active: boolean | null
  active: boolean
}

/** 获取媒体检测调试信息 */
export async function getMediaDebugInfo(): Promise<MediaDebugInfo> {
  return invoke('get_media_debug_info')
}

/** 轻量活跃快照，供休息计时卡片每 2 秒轮询使用 */
export interface ActivitySnapshot {
  screen_active: boolean | null
  active_seconds: number
  media_active: boolean
  external_active: boolean
  fullscreen_active: boolean
}

export async function getActivitySnapshot(): Promise<ActivitySnapshot> {
  return invoke('get_activity_snapshot')
}

/** 前端手动关闭休息计时卡片后通知后端清理状态 */
export async function dismissRestTimer(): Promise<void> {
  return invoke('dismiss_rest_timer')
}

/** 获取当前运行平台 */
export async function getPlatform(): Promise<string> {
  return invoke('get_platform')
}

/** 获取 macOS 辅助功能权限状态（非 macOS 恒为 true） */
export async function getAccessibilityPermissionStatus(): Promise<boolean> {
  return invoke('get_accessibility_permission_status')
}

/** 请求 macOS 辅助功能权限（非 macOS 恒为 true） */
export async function requestAccessibilityPermission(): Promise<boolean> {
  return invoke('request_accessibility_permission')
}

/** 获取「媒体计入活跃」开关 */
export async function getMediaActiveEnabled(): Promise<boolean> {
  return invoke('get_media_active_enabled')
}

/** 设置「媒体计入活跃」开关 */
export async function setMediaActiveEnabled(enabled: boolean): Promise<void> {
  return invoke('set_media_active_enabled', { enabled })
}

export interface ScreenActivityStatus {
  supported: boolean
  enabled: boolean
  active: boolean | null
}

export async function getScreenActivityStatus(): Promise<ScreenActivityStatus> {
  return invoke('get_screen_activity_status')
}

export async function setScreenActiveEnabled(enabled: boolean): Promise<ScreenActivityStatus> {
  return invoke('set_screen_active_enabled', { enabled })
}

/** 获取媒体排除白名单文本（一行一个进程名） */
export async function getMediaWhitelistText(): Promise<string> {
  return invoke('get_media_whitelist_text')
}

/** 设置媒体排除白名单文本（一行一个进程名） */
export async function setMediaWhitelistText(text: string): Promise<void> {
  return invoke('set_media_whitelist_text', { text })
}

/** 获取 Toast 调试模式开关 */
export async function getToastDebugMode(): Promise<boolean> {
  return invoke('get_toast_debug_mode')
}

/** 设置 Toast 调试模式开关 */
export async function setToastDebugMode(enabled: boolean): Promise<void> {
  return invoke('set_toast_debug_mode', { enabled })
}

export async function getReminderMode(): Promise<string> {
  return invoke('get_reminder_mode')
}

export async function setReminderMode(mode: string): Promise<void> {
  return invoke('set_reminder_mode', { mode })
}

export async function getReminderText(): Promise<{ title: string; body: string }> {
  return invoke('get_reminder_text')
}

export async function setReminderText(title: string, body: string): Promise<void> {
  return invoke('set_reminder_text', { title, body })
}

// 元素变换类型
export interface ElementTransform {
  x: number  // 10-90 百分比
  y: number  // 10-90 百分比
  scale: number  // 0.3-3.0
  rotate: number  // -180 到 180 度
}

export interface ElementTransforms {
  title: ElementTransform
  body: ElementTransform
  countdown: ElementTransform
  actions: ElementTransform
}

// 默认元素变换
export const DEFAULT_ELEMENT_TRANSFORMS: ElementTransforms = {
  title: { x: 50, y: 20, scale: 1.0, rotate: 0 },
  body: { x: 50, y: 40, scale: 1.0, rotate: 0 },
  countdown: { x: 50, y: 60, scale: 1.0, rotate: 0 },
  actions: { x: 50, y: 80, scale: 1.0, rotate: 0 },
}

export async function getFullscreenSettings(): Promise<{ bg_image: string; opacity: number; fit_mode: string; element_transforms: string }> {
  return invoke('get_fullscreen_settings')
}

export async function setFullscreenSettings(bg_image: string, opacity: number, fit_mode: string, element_transforms: string): Promise<void> {
  return invoke('set_fullscreen_settings', { bgImage: bg_image, opacity, fitMode: fit_mode, elementTransforms: element_transforms })
}

export async function getReminderData(label: string): Promise<{
  kind?: string
  boundary: number
  title: string
  body: string
  break_minutes: number
  fullscreen_bg?: string
  fullscreen_opacity: number
  fullscreen_fit_mode?: string
  fullscreen_element_transforms?: string
} | null> {
  return invoke('get_reminder_data', { label })
}

export async function closeReminderWindow(label: string): Promise<void> {
  return invoke('close_reminder_window', { label })
}

/** Toast 小窗：上报内容逻辑尺寸（CSS px），Rust 钉右下并 clamp 到 work_area */
export async function setToastContentSize(width: number, height: number): Promise<void> {
  return invoke('set_toast_content_size', { width, height })
}

// ------------------------------------------------------------------
// 窗口管理（无焦点提醒窗口）
// ------------------------------------------------------------------

/** 显示窗口；noActivate=true 时不抢夺焦点（仅提醒窗口生效） */
export async function showWindow(label: string, noActivate: boolean, pinned: boolean): Promise<void> {
  return invoke('plugin:catrace-window|show_window', { label, noActivate, pinned })
}

/** 隐藏窗口 */
export async function hideWindow(label: string): Promise<void> {
  return invoke('plugin:catrace-window|hide_window', { label })
}

/** 动态切换当前 WebView 窗口激活模式；active=true 恢复可聚焦 */
export async function setWindowActiveMode(active: boolean): Promise<void> {
  return invoke('set_window_active_mode', { active })
}

/** 预激活当前 WebView 窗口：仅移除 NOACTIVATE 样式让下次点击能原生激活，不抢当前前台焦点 */
export async function prepareWindowActivation(): Promise<void> {
  return invoke('prepare_window_activation')
}

// ---------- Event Bus ----------

import type { BusEvent, EventPatch, EventResolution } from '../types/event'

export async function publishEvent(event: Partial<BusEvent> & Pick<BusEvent, 'event_type' | 'kind' | 'title'>): Promise<BusEvent> {
  return invoke('publish_event', { event })
}

export async function updateEvent(id: string, patch: EventPatch): Promise<BusEvent> {
  return invoke('update_event', { id, patch })
}

export async function resolveEvent(id: string, resolution: EventResolution): Promise<BusEvent> {
  return invoke('resolve_event', { id, resolution })
}

export async function resolveEventAction(
  id: string,
  actionId: string,
  payload?: unknown,
): Promise<BusEvent> {
  return invoke('resolve_event_action', { id, actionId, payload })
}

export async function getActiveEvents(): Promise<BusEvent[]> {
  return invoke('get_active_events')
}

// ---------- Event SDK HTTP ----------

export interface EventSdkStatus {
  enabled: boolean
  port: number
  token: string
  base_url: string
}

export async function getEventSdkStatus(): Promise<EventSdkStatus> {
  return invoke('get_event_sdk_status')
}

export async function setEventSdkEnabled(enabled: boolean): Promise<void> {
  return invoke('set_event_sdk_enabled', { enabled })
}

export async function rotateEventSdkToken(): Promise<string> {
  return invoke('rotate_event_sdk_token')
}

// ---------- Windows 系统通知转发 ----------

export interface NotificationForwardStatus {
  enabled: boolean
  takeover: boolean
  running: boolean
  access: 'granted' | 'denied' | 'unspecified' | 'unavailable' | 'unknown'
}

export async function getNotificationForwardStatus(): Promise<NotificationForwardStatus> {
  return invoke('get_notification_forward_status')
}

export async function setNotificationForwardEnabled(
  enabled: boolean,
): Promise<NotificationForwardStatus> {
  return invoke('set_notification_forward_enabled', { enabled })
}

export async function setNotificationTakeoverEnabled(enabled: boolean): Promise<void> {
  return invoke('set_notification_takeover_enabled', { enabled })
}

export async function openNotificationPermissionSettings(): Promise<void> {
  return invoke('open_notification_permission_settings')
}

/** 点击转发通知卡片上的按钮（成功后端会 resolve 事件，卡片随之消失） */
export async function triggerNotificationAction(eventId: string, actionId: string): Promise<void> {
  return invoke('trigger_notification_action', { eventId, actionId })
}

// ---------- Mobile companion bridge ----------

export interface MobileBridgeLink {
  ip: string
  url: string
  uri: string
}

export interface MobileBridgeDevice {
  id: string
  name: string
  online: boolean
  screen_on: boolean | null
  last_seen_at: number
  last_notification_at: number
}

export interface MobileBridgeStats {
  notifications: number
  replies: number
  reply_results: number
}

export interface MobileBridgeStatus {
  enabled: boolean
  running: boolean
  port: number
  listen_error: string
  token: string
  desktop_name: string
  hostname: string
  addresses: string[]
  links: MobileBridgeLink[]
  devices: MobileBridgeDevice[]
  stats: MobileBridgeStats
  card_duration_sec: number
  only_push_when_active: boolean
  chat_apps: string[]
  blocked_apps: string[]
  blocked_titles: string[]
}

export interface MobileChatMessage {
  id: string
  speaker: string
  text: string
  at: number
}

export interface MobileThreadMessagesPage {
  messages: MobileChatMessage[]
  has_more: boolean
}

export interface MobileNotificationSettings {
  card_duration_sec: number
  only_push_when_active: boolean
  chat_apps: string[]
  blocked_apps: string[]
  blocked_titles: string[]
}

export async function getMobileBridgeStatus(): Promise<MobileBridgeStatus> {
  return invoke('get_mobile_bridge_status')
}

export interface MobilePairRequest {
  request_id: string
  device_id: string
  device_name: string
}

export interface DiscoveredPhone {
  device_id: string
  device_name: string
  host: string
}

export async function discoverMobilePhones(): Promise<DiscoveredPhone[]> {
  return invoke('discover_mobile_phones')
}

export async function sendMobilePairInvite(deviceId: string, deviceName: string): Promise<string> {
  return invoke('send_mobile_pair_invite', { deviceId, deviceName })
}

export async function getMobilePairRequests(): Promise<MobilePairRequest[]> {
  return invoke('get_mobile_pair_requests')
}

export async function respondMobilePairRequest(requestId: string, approve: boolean): Promise<void> {
  return invoke('respond_mobile_pair_request', { requestId, approve })
}

export async function setMobileBridgeEnabled(enabled: boolean): Promise<MobileBridgeStatus> {
  return invoke('set_mobile_bridge_enabled', { enabled })
}

export async function updateMobileBridgeConfig(
  port: number,
  desktopName: string,
): Promise<MobileBridgeStatus> {
  return invoke('update_mobile_bridge_config', { port, desktopName })
}

export async function rotateMobileBridgeToken(): Promise<MobileBridgeStatus> {
  return invoke('rotate_mobile_bridge_token')
}

export async function removeMobileDevice(deviceId: string): Promise<MobileBridgeStatus> {
  return invoke('remove_mobile_device', { deviceId })
}

export async function sendMobileBridgeOtpTest(): Promise<void> {
  return invoke('send_mobile_bridge_otp_test')
}

export async function writeClipboardText(text: string): Promise<void> {
  return invoke('write_clipboard_text', { text })
}

export async function replyMobileBridge(eventId: string, text: string): Promise<void> {
  return invoke('reply_mobile_bridge', { eventId, text })
}

export async function updateMobileNotificationSettings(
  settings: MobileNotificationSettings,
): Promise<MobileBridgeStatus> {
  return invoke('update_mobile_notification_settings', { settings })
}

export async function blockMobileApp(appName: string, packageName: string): Promise<MobileBridgeStatus> {
  return invoke('block_mobile_app', { appName, packageName })
}

export async function blockMobileTitle(title: string): Promise<MobileBridgeStatus> {
  return invoke('block_mobile_title', { title })
}

export async function clearMobileChatHistory(): Promise<void> {
  return invoke('clear_mobile_chat_history')
}

export async function getMobileThreadMessages(
  threadKey: string,
  beforeId = '',
  limit = 20,
): Promise<MobileThreadMessagesPage> {
  return invoke('get_mobile_thread_messages', { threadKey, beforeId, limit })
}

// ---------- External plugins ----------

export interface ExternalPluginInfo {
  id: string
  name: string
  version: string
  description: string
  main?: string | null
  background?: string | null
  settings?: string | null
  icon?: string | null
  sidecar?: unknown | null
  events: string[]
  enabled: boolean
  enabledByDefault: boolean
  dir: string
  sourceRepository?: string | null
  sourceCommit?: string | null
  hasUi: boolean
  hasBackground: boolean
  hasSettings: boolean
  /** Max mtime of ui/settings sources (ms); used to bust frontend blob cache on edit. */
  contentMtimeMs?: number
  anomalous: boolean
  error?: string | null
}

export async function listExternalPlugins(opts?: {
  restartSidecars?: boolean
}): Promise<ExternalPluginInfo[]> {
  return invoke('list_external_plugins', {
    restartSidecars: opts?.restartSidecars ?? false,
  })
}

/** 已安装插件目录条目：清单 + 本地图标 data URL。 */
export interface PluginCatalogEntry {
  info: ExternalPluginInfo
  iconDataUrl?: string | null
}

/** 只读扫描插件目录：返回已安装插件，不加载、不运行、不写运行时缓存。 */
export async function listPluginCatalog(): Promise<PluginCatalogEntry[]> {
  return invoke('list_plugin_catalog')
}

export interface PluginInstallResult {
  id: string
  name: string
  version: string
  overwritten: boolean
  path: string
  /** 文件已更新，但运行时没能在更新后重新起来（插件被留在停用态）。 */
  restartError?: string
}

export interface RepositoryPluginInfo {
  id: string
  name: string
  version: string
  description: string
  hasUi: boolean
  hasBackground: boolean
  hasSettings: boolean
  hasSidecar: boolean
}

export const DEFAULT_PLUGIN_REPOSITORY = 'lanxiuyun/catrace-plugin'

export interface RepositoryPluginCatalog {
  repository: string
  commit: string
  plugins: RepositoryPluginInfo[]
}

/** Validate a public GitHub or Gitee repository and read plugins at its default-branch HEAD.
 * `mirror` is a validated GitHub mirror site host (e.g. `gh-proxy.com`) or null for a direct download. */
export async function listRepositoryPlugins(
  repository = DEFAULT_PLUGIN_REPOSITORY, mirror: string | null = null,
): Promise<RepositoryPluginCatalog> {
  return invoke('list_repository_plugins', { repository, mirror })
}

/** Pin both source and commit, even if the selected source changes later. */
export async function installRepositoryPlugin(
  id: string, commit: string, repository = DEFAULT_PLUGIN_REPOSITORY, mirror: string | null = null,
): Promise<PluginInstallResult> {
  return invoke('install_repository_plugin', { id, commit, repository, mirror })
}

/** Replace an installed plugin with the repository snapshot; settings and enabled state are kept. */
export async function updateRepositoryPlugin(
  id: string, commit: string, repository = DEFAULT_PLUGIN_REPOSITORY, mirror: string | null = null,
): Promise<PluginInstallResult> {
  return invoke('update_repository_plugin', { id, commit, repository, mirror })
}

/** Stop the plugin, remove its installation, and retain its saved configuration. */
export async function uninstallExternalPlugin(id: string): Promise<void> {
  return invoke('uninstall_external_plugin', { id })
}

// ---------- Node runtime (plugin sidecars) ----------

export interface NodeRuntimeStatus {
  available: boolean
  path: string | null
  /** Pinned version the installer would provision. */
  version: string
  installing: boolean
}

export async function getNodeRuntimeStatus(): Promise<NodeRuntimeStatus> {
  return invoke('get_node_runtime_status')
}

export async function installNodeRuntime(): Promise<void> {
  return invoke('install_node_runtime')
}

/** True when a plugin sidecar runs through the bare `node` command. */
export function sidecarNeedsNode(sidecar: unknown): boolean {
  const cmd =
    (sidecar as { command?: string } | null | undefined)?.command ?? ''
  return /^node(\.exe)?$/i.test(String(cmd).trim())
}

export async function setExternalPluginEnabled(
  id: string,
  enabled: boolean,
): Promise<ExternalPluginInfo> {
  return invoke('set_external_plugin_enabled', { id, enabled })
}

/** Plugin icon as a base64 data URL (SVG/PNG/JPG/WebP/ICO in the plugin dir). */
export async function getPluginIconDataUrl(id: string): Promise<string | null> {
  try {
    return await invoke<string>('get_plugin_icon_data_url', { id })
  } catch {
    return null
  }
}

export async function getPluginUiUrl(id: string): Promise<string> {
  return invoke('get_plugin_ui_url', { id })
}

/** Read plugin ui.mjs source text (host loads via Blob URL). */
export async function getPluginUiSource(id: string): Promise<string> {
  return invoke('get_plugin_ui_source', { id })
}

/** Read plugin settings.mjs source text (host loads via Blob URL). */
export async function getPluginSettingsSource(id: string): Promise<string> {
  return invoke('get_plugin_settings_source', { id })
}

/** Whole-object plugin config for main window / settings.mjs. */
export async function getPluginConfig(pluginId: string): Promise<unknown | null> {
  return invoke('get_plugin_config', { pluginId })
}

export async function setPluginConfig(pluginId: string, value: unknown): Promise<void> {
  return invoke('set_plugin_config', { pluginId, value })
}

export async function openPluginsDir(): Promise<void> {
  return invoke('open_plugins_dir')
}

export async function getPluginsDir(): Promise<string> {
  return invoke('get_plugins_dir')
}

// ---------- Signal ----------

export interface SignalRuntimeConfig {
  snapshot: Record<string, unknown>
}

export interface SignalMinuteRecord {
  timestamp: number
  dominant_process_name: string
  foreground_sample_count: number
  foreground_counts_json: string | null
  collector_version: number
}

export async function getSignalRuntimeConfig(): Promise<SignalRuntimeConfig> {
  return invoke('get_signal_runtime_config')
}

export async function getRecentSignalMinutes(limit = 30): Promise<SignalMinuteRecord[]> {
  return invoke('get_recent_signal_minutes', { limit })
}
