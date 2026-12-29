import { useEffect, useRef, useState, type ChangeEvent } from 'react'
import { Button } from '@heroui/react'
import { Armchair, Smartphone } from 'lucide-react'
import {
  getConfig, getFullscreenSettings, getMobileBridgeStatus, getReminderMode, getReminderText, setConfig,
  setFullscreenSettings, setMobileBridgeEnabled, setReminderMode, setReminderText, setRestPluginEnabled,
  testNotification, type AppConfig, type MobileBridgeStatus,
} from '../../api/tauri'
import { useT } from '../i18n'
import { showToast } from '../ui/toast'
import { PluginCenter } from './plugins/PluginCenter'
import {
  RestSettings, type FullscreenState, type ReminderMode, type ReminderText,
} from './plugins/RestSettings'
import { MobileSettings } from './plugins/MobileSettings'
import './plugins.css'

const SAVE_DEBOUNCE_MS = 500
const DEFAULT_CONFIG: AppConfig = {
  enabled: true, window_minutes: 45, break_minutes: 5, snooze_interval_minutes: 3,
}
const DEFAULT_FULLSCREEN: FullscreenState = { bg: '', opacity: 80, fitMode: 'contain', elementTransforms: '' }
const DEFAULT_TEXT: ReminderText = { title: '', body: '' }

/** Built-in plugins (rest reminder, phone companion) keep native React settings inside the plugin center. */
export function Plugins() {
  const t = useT()
  const [config, setConfigState] = useState<AppConfig>(DEFAULT_CONFIG)
  const [mode, setModeState] = useState<ReminderMode>('toast')
  const [fullscreen, setFullscreenState] = useState<FullscreenState>(DEFAULT_FULLSCREEN)
  const [text, setTextState] = useState<ReminderText>(DEFAULT_TEXT)
  const [testing, setTesting] = useState(false)
  const [restBusy, setRestBusy] = useState(true)
  const [restReady, setRestReady] = useState(false)
  const [loadError, setLoadError] = useState(false)
  const [loadAttempt, setLoadAttempt] = useState(0)
  const restOperation = useRef(false)
  const [mobileStatus, setMobileStatus] = useState<MobileBridgeStatus | null>(null)
  const [mobileBusy, setMobileBusy] = useState(true)
  const [mobileReady, setMobileReady] = useState(false)
  const mobileOperation = useRef(false)
  const timers = useRef<{
    config?: ReturnType<typeof setTimeout>
    fullscreen?: ReturnType<typeof setTimeout>
    text?: ReturnType<typeof setTimeout>
  }>({})
  const enabled = config.enabled ?? true

  useEffect(() => {
    let alive = true
    setRestBusy(true)
    setRestReady(false)
    setLoadError(false)
    void (async () => {
      try {
        const [nextConfig, nextMode, nextFullscreen, nextText] = await Promise.all([
          getConfig(), getReminderMode(), getFullscreenSettings(), getReminderText(),
        ])
        if (!alive) return
        setConfigState({
          enabled: nextConfig.enabled ?? true,
          window_minutes: Number(nextConfig.window_minutes) || 45,
          break_minutes: Number(nextConfig.break_minutes) || 5,
          snooze_interval_minutes: Number(nextConfig.snooze_interval_minutes) || 3,
        })
        setModeState(nextMode === 'fullscreen' ? 'fullscreen' : 'toast')
        setFullscreenState({
          bg: nextFullscreen.bg_image || '',
          opacity: nextFullscreen.opacity ?? 80,
          fitMode: nextFullscreen.fit_mode || 'contain',
          elementTransforms: nextFullscreen.element_transforms || '',
        })
        setTextState({ title: nextText.title || '', body: nextText.body || '' })
        setRestReady(true)
      } catch (error) {
        if (!alive) return
        setLoadError(true)
        console.error('Failed to load rest plugin settings', error)
        showToast(t('settings.messages.loadFailed'), 'error')
      } finally {
        if (alive) setRestBusy(false)
      }
    })()
    return () => {
      alive = false
      // Flush the latest debounced changes rather than losing them on navigation.
      for (const timer of Object.values(timers.current)) if (timer) clearTimeout(timer)
      for (const save of Object.values(pendingSaves.current)) if (save) void save()
      pendingSaves.current = {}
    }
  }, [t, loadAttempt])

  useEffect(() => {
    let alive = true
    setMobileBusy(true)
    setMobileReady(false)
    void (async () => {
      try {
        const next = await getMobileBridgeStatus()
        if (!alive) return
        setMobileStatus(next)
      } catch (error) {
        console.error('Failed to load mobile plugin settings', error)
        if (alive) showToast(t('settings.messages.loadFailed'), 'error')
      } finally {
        if (alive) {
          setMobileReady(true)
          setMobileBusy(false)
        }
      }
    })()
    return () => { alive = false }
  }, [t])

  const pendingSaves = useRef<Record<string, (() => Promise<void>) | undefined>>({})
  const debounceSave = (key: 'config' | 'fullscreen' | 'text', save: () => Promise<void>) => {
    if (timers.current[key]) clearTimeout(timers.current[key])
    pendingSaves.current[key] = save
    timers.current[key] = setTimeout(() => {
      delete pendingSaves.current[key]
      void save()
    }, SAVE_DEBOUNCE_MS)
  }

  const updateConfig = (patch: Partial<AppConfig>) => {
    const next = { ...config, ...patch }
    setConfigState(next)
    debounceSave('config', async () => {
      try {
        await setConfig({ window_minutes: next.window_minutes, break_minutes: next.break_minutes, snooze_interval_minutes: next.snooze_interval_minutes })
      } catch { showToast(t('settings.messages.saveFailed'), 'error') }
    })
  }
  const updateFullscreen = (patch: Partial<FullscreenState>) => {
    const next = { ...fullscreen, ...patch }
    setFullscreenState(next)
    debounceSave('fullscreen', async () => {
      try {
        // Empty transforms means preserve the layout edited in the real fullscreen window.
        await setFullscreenSettings(next.bg, next.opacity, next.fitMode, '')
        if (!next.bg) {
          // Clearing the image restores the bundled default on the backend.
          const saved = await getFullscreenSettings()
          setFullscreenState((current) => current === next
            ? { ...current, bg: saved.bg_image || '' }
            : current)
        }
      } catch { showToast(t('settings.messages.saveFailed'), 'error') }
    })
  }
  const updateText = (patch: Partial<ReminderText>) => {
    const next = { ...text, ...patch }
    setTextState(next)
    debounceSave('text', async () => {
      try {
        await setReminderText(next.title, next.body)
      } catch { showToast(t('settings.messages.saveFailed'), 'error') }
    })
  }
  const toggleRest = async (value: boolean) => {
    if (restOperation.current) return
    restOperation.current = true
    setRestBusy(true)
    try {
      await setRestPluginEnabled(value)
      setConfigState((previous) => ({ ...previous, enabled: value }))
      window.dispatchEvent(new CustomEvent('catrace:plugin-enabled-changed', { detail: { id: 'rest', enabled: value } }))
    } catch { showToast(t('settings.messages.saveFailed'), 'error') }
    finally { restOperation.current = false; setRestBusy(false) }
  }
  const toggleMobile = async (value: boolean) => {
    if (mobileOperation.current) return
    mobileOperation.current = true
    setMobileBusy(true)
    try {
      const next = await setMobileBridgeEnabled(value)
      setMobileStatus(next)
      window.dispatchEvent(new CustomEvent('catrace:plugin-enabled-changed', { detail: { id: 'mobile', enabled: value } }))
    } catch { showToast(t('settings.messages.saveFailed'), 'error') }
    finally { mobileOperation.current = false; setMobileBusy(false) }
  }
  const changeMode = async (next: ReminderMode) => {
    const previous = mode
    setModeState(next)
    try { await setReminderMode(next) }
    catch { setModeState(previous); showToast(t('settings.messages.saveFailed'), 'error') }
  }
  const sendTest = async () => {
    if (testing) return
    setTesting(true)
    try { await testNotification(); showToast(t('pluginsCenter.testSent')) }
    catch { showToast(t('settings.messages.notifyFailed'), 'error') }
    finally { setTesting(false) }
  }
  const handleBgFile = (event: ChangeEvent<HTMLInputElement>) => {
    const file = event.target.files?.[0]
    if (!file) return
    const reader = new FileReader()
    reader.onload = () => updateFullscreen({ bg: String(reader.result ?? '') })
    reader.readAsDataURL(file)
    event.target.value = ''
  }

  const restContent = !restReady ? <div className="ct-market-settings-status" role={loadError ? 'alert' : 'status'}>
    <p>{t(loadError ? 'settings.messages.loadFailed' : 'pluginMarket.loadingSettings')}</p>
    {loadError && <Button variant="tertiary" onClick={() => setLoadAttempt((value) => value + 1)}>{t('pluginMarket.retry')}</Button>}
  </div> : <RestSettings
    enabled={enabled} config={config} mode={mode} fullscreen={fullscreen} text={text}
    testing={testing} onUpdateConfig={updateConfig} onUpdateFullscreen={updateFullscreen}
    onUpdateText={updateText} onChangeMode={(next) => void changeMode(next)}
    onBgFile={handleBgFile} onTest={() => void sendTest()}
  />
  const mobileContent = !mobileReady
    ? <div className="ct-market-settings-status" role="status"><p>{t('pluginMarket.loadingSettings')}</p></div>
    : <MobileSettings status={mobileStatus} onStatusChange={setMobileStatus} />

  return (
    <PluginCenter builtins={[
      {
        id: 'rest',
        name: t('plugins.rest.name'),
        description: t('plugins.rest.subtitle'),
        icon: <Armchair aria-hidden="true" />,
        enabled,
        busy: restBusy,
        ready: restReady,
        onToggle: (value) => void toggleRest(value),
        content: restContent,
      },
      {
        id: 'mobile',
        name: t('plugins.mobile.name'),
        description: t('plugins.mobile.subtitle'),
        icon: <Smartphone aria-hidden="true" />,
        enabled: mobileStatus?.enabled !== false,
        busy: mobileBusy,
        ready: mobileReady,
        onToggle: (value) => void toggleMobile(value),
        content: mobileContent,
      },
    ]} />
  )
}
