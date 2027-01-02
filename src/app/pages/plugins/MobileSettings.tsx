import { useEffect, useRef, useState } from 'react'
import { AlertDialog, Button, Chip, Input, Modal, Switch } from '@heroui/react'
import { openUrl } from '@tauri-apps/plugin-opener'
import qrcode from 'qrcode-generator'
import {
  clearMobileChatHistory,
  discoverMobilePhones,
  getMobileBridgeStatus,
  removeMobileDevice,
  rotateMobileBridgeToken,
  sendMobilePairInvite,
  updateMobileBridgeConfig,
  updateMobileNotificationSettings,
  type DiscoveredPhone,
  type MobileBridgeStatus,
  type MobileNotificationSettings,
} from '../../../api/tauri'
import { SettingsCard, SettingsCardRow } from '../../../components/SettingsCard'
import { useT } from '../../i18n'
import { showToast } from '../../ui/toast'

const MIN_PORT = 1024
const MAX_PORT = 65535
const MAX_CARD_DURATION = 600
const LINK_ANDROID_DOWNLOAD_URL = 'https://github.com/lanxiuyun/catrace-mobile/releases/latest'

function buildDownloadQr(url: string) {
  const qr = qrcode(0, 'M')
  qr.addData(url)
  qr.make()
  const modules = qr.getModuleCount()
  const margin = 4
  const size = modules + margin * 2
  let path = ''
  for (let row = 0; row < modules; row += 1) {
    for (let col = 0; col < modules; col += 1) {
      if (qr.isDark(row, col)) path += `M${col + margin} ${row + margin}h1v1h-1z`
    }
  }
  return { path, size }
}

const LINK_DOWNLOAD_QR = buildDownloadQr(LINK_ANDROID_DOWNLOAD_URL)

type ListField = 'blockedApps' | 'blockedTitles' | 'chatApps'

interface RuleDraft {
  duration: string
  onlyActive: boolean
  chatApps: string[]
  blockedApps: string[]
  blockedTitles: string[]
}

function fromStatus(status: MobileBridgeStatus | null): RuleDraft {
  return {
    duration: String(status?.card_duration_sec ?? 10),
    onlyActive: status?.only_push_when_active === true,
    chatApps: status?.chat_apps ?? ['微信', 'QQ'],
    blockedApps: status?.blocked_apps ?? [],
    blockedTitles: status?.blocked_titles ?? [],
  }
}

function toSettings(draft: RuleDraft): MobileNotificationSettings | null {
  if (!/^\d+$/.test(draft.duration.trim())) return null
  const duration = Number(draft.duration)
  if (!Number.isInteger(duration) || duration < 0 || duration > MAX_CARD_DURATION) return null
  return {
    card_duration_sec: duration,
    only_push_when_active: draft.onlyActive,
    chat_apps: draft.chatApps,
    blocked_apps: draft.blockedApps,
    blocked_titles: draft.blockedTitles,
  }
}

function formatClock(ms: number): string {
  if (!Number.isFinite(ms) || ms <= 0) return ''
  const date = new Date(ms)
  const now = new Date()
  const pad = (value: number) => String(value).padStart(2, '0')
  const clock = `${pad(date.getHours())}:${pad(date.getMinutes())}`
  return date.toDateString() === now.toDateString()
    ? clock
    : `${date.getMonth() + 1}-${date.getDate()} ${clock}`
}

function hasValue(list: string[], value: string): boolean {
  const lower = value.toLowerCase()
  return list.some((item) => item.toLowerCase() === lower)
}

/** Catrace Link 内置插件详情：只保留设备配对与通知规则，连接参数收进折叠的高级区。 */
export function MobileSettings({
  status,
  onStatusChange,
}: {
  status: MobileBridgeStatus | null
  onStatusChange: (status: MobileBridgeStatus) => void
}) {
  const t = useT()
  const [nameDraft, setNameDraft] = useState(status?.desktop_name ?? '')
  const [portDraft, setPortDraft] = useState(String(status?.port ?? ''))
  const [saving, setSaving] = useState(false)
  const [busy, setBusy] = useState('')
  const [showToken, setShowToken] = useState(false)
  const [rotateOpen, setRotateOpen] = useState(false)
  const [clearOpen, setClearOpen] = useState(false)
  const [downloadOpen, setDownloadOpen] = useState(false)
  const [phones, setPhones] = useState<DiscoveredPhone[]>([])
  const [phoneScanning, setPhoneScanning] = useState(false)
  const [phoneScanDone, setPhoneScanDone] = useState(false)
  const [invited, setInvited] = useState<{ deviceId: string; deviceName: string; sentAt: number } | null>(null)
  const [rules, setRules] = useState<RuleDraft>(() => fromStatus(status))
  const [rulesSaving, setRulesSaving] = useState(false)
  const [appDraft, setAppDraft] = useState('')
  const [titleDraft, setTitleDraft] = useState('')
  const [chatDraft, setChatDraft] = useState('')
  const edited = useRef(false)
  const rulesEdited = useRef(false)
  const statusRef = useRef(status)
  statusRef.current = status
  const invitedRef = useRef(invited)
  invitedRef.current = invited

  useEffect(() => {
    if (edited.current) return
    setNameDraft(status?.desktop_name ?? '')
    setPortDraft(String(status?.port ?? ''))
  }, [status?.desktop_name, status?.port])

  useEffect(() => {
    if (rulesEdited.current) return
    setRules(fromStatus(status))
  }, [status])

  const scanPhones = async () => {
    if (phoneScanning) return
    setPhoneScanning(true)
    setInvited(null)
    try {
      const list = await discoverMobilePhones()
      setPhones(list)
    } catch (error) {
      showToast(error instanceof Error ? error.message : String(error), 'error')
    } finally {
      setPhoneScanning(false)
      setPhoneScanDone(true)
    }
  }

  const invitePhone = async (phone: DiscoveredPhone) => {
    try {
      await sendMobilePairInvite(phone.device_id, phone.device_name || 'Android')
      setInvited({ deviceId: phone.device_id, deviceName: phone.device_name || 'Android', sentAt: Date.now() })
      showToast(t('plugins.mobile.inviteSent', { name: phone.device_name || 'Android' }))
    } catch (error) {
      showToast(error instanceof Error ? error.message : t('settings.messages.saveFailed'), 'error')
    }
  }

  const refresh = async () => {
    try {
      const next = await getMobileBridgeStatus()
      if (!edited.current) {
        setNameDraft(next.desktop_name || '')
        setPortDraft(String(next.port || ''))
      }
      onStatusChange(next)
      const pending = invitedRef.current
      if (pending) {
        const confirmed = next.devices.some(
          (device) => device.id === pending.deviceId && device.last_seen_at >= pending.sentAt - 2000,
        )
        if (confirmed) {
          invitedRef.current = null
          setInvited(null)
          setPhones((previous) => previous.filter((phone) => phone.device_id !== pending.deviceId))
          setPhoneScanDone(false)
          showToast(t('plugins.mobile.paired', { name: pending.deviceName }))
        } else if (Date.now() - pending.sentAt > 120000) {
          invitedRef.current = null
          setInvited(null)
          showToast(t('plugins.mobile.inviteExpired'), 'warning')
        }
      }
    } catch (error) {
      console.error('Failed to refresh mobile bridge status', error)
    }
  }

  useEffect(() => {
    let alive = true
    void (async () => {
      try {
        const next = await getMobileBridgeStatus()
        if (alive) onStatusChange(next)
      } catch (error) {
        console.error('Failed to refresh mobile bridge status', error)
      }
    })()
    const onFocus = () => {
      if (!edited.current) void refresh()
    }
    window.addEventListener('focus', onFocus)
    return () => {
      alive = false
      window.removeEventListener('focus', onFocus)
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [])

  useEffect(() => {
    const timer = setInterval(() => {
      void refresh()
    }, 2000)
    return () => clearInterval(timer)
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [])

  const persistRules = async (next: RuleDraft, announce = false): Promise<boolean> => {
    const settings = toSettings(next)
    if (!settings) {
      showToast(t('plugins.mobile.invalidDuration'), 'error')
      return false
    }
    rulesEdited.current = true
    setRules(next)
    setRulesSaving(true)
    try {
      const updated = await updateMobileNotificationSettings(settings)
      rulesEdited.current = false
      setRules(fromStatus(updated))
      onStatusChange(updated)
      if (announce) showToast(t('plugins.mobile.saved'))
      return true
    } catch (error) {
      rulesEdited.current = false
      setRules(fromStatus(statusRef.current))
      showToast(error instanceof Error ? error.message : t('settings.messages.saveFailed'), 'error')
      return false
    } finally {
      setRulesSaving(false)
    }
  }

  const addTag = async (
    field: ListField,
    raw: string,
    clear: () => void,
  ) => {
    const value = raw.trim()
    if (!value) return
    if (hasValue(rules[field], value)) {
      clear()
      return
    }
    const ok = await persistRules({ ...rules, [field]: [...rules[field], value] })
    if (ok) clear()
  }

  const removeTag = (field: ListField, value: string) => {
    void persistRules({ ...rules, [field]: rules[field].filter((item) => item !== value) })
  }

  const copyText = async (text: string, okMessage: string) => {
    if (!text) {
      showToast(t('plugins.mobile.copyFailed'), 'warning')
      return
    }
    try {
      await navigator.clipboard.writeText(text)
      showToast(okMessage)
    } catch {
      showToast(t('plugins.mobile.copyFailed'), 'error')
    }
  }

  const saveConfig = async () => {
    const port = Number(portDraft)
    if (!Number.isInteger(port) || port < MIN_PORT || port > MAX_PORT) {
      showToast(t('plugins.mobile.invalidPort'), 'error')
      return
    }
    setSaving(true)
    try {
      const next = await updateMobileBridgeConfig(port, nameDraft.trim())
      edited.current = false
      onStatusChange(next)
      if (next.listen_error) {
        showToast(t('plugins.mobile.listenError', { error: next.listen_error }), 'warning')
      } else {
        showToast(t('plugins.mobile.saved'))
      }
    } catch (error) {
      showToast(error instanceof Error ? error.message : t('settings.messages.saveFailed'), 'error')
    } finally {
      setSaving(false)
    }
  }

  const rotateToken = () => {
    setBusy('rotate')
    void (async () => {
      try {
        const next = await rotateMobileBridgeToken()
        onStatusChange(next)
        showToast(t('plugins.mobile.rotated'))
      } catch {
        showToast(t('settings.messages.saveFailed'), 'error')
      } finally {
        setBusy('')
      }
    })()
  }

  const removeDevice = async (deviceId: string) => {
    try {
      const next = await removeMobileDevice(deviceId)
      onStatusChange(next)
    } catch (error) {
      showToast(error instanceof Error ? error.message : String(error), 'error')
    }
  }

  const clearHistory = () => {
    void (async () => {
      try {
        await clearMobileChatHistory()
        showToast(t('plugins.mobile.clearedHistory'))
      } catch (error) {
        showToast(error instanceof Error ? error.message : String(error), 'error')
      }
    })()
  }

  const renderTags = (items: string[], field: ListField) => (
    items.length ? (
      <div className="ct-mobile-tags">
        {items.map((item) => (
          <span key={item} className="ct-mobile-tag">
            <span className="ct-mobile-tag-text">{item}</span>
            <button
              type="button"
              className="ct-mobile-tag-remove"
              aria-label={`${t('plugins.mobile.remove')} ${item}`}
              disabled={rulesSaving}
              onClick={() => removeTag(field, item)}
            >
              ×
            </button>
          </span>
        ))}
      </div>
    ) : (
      <p className="ct-mobile-empty">{t('plugins.mobile.rulesEmpty')}</p>
    )
  )

  const devices = status?.devices ?? []
  const links = status?.links ?? []
  const token = status?.token ?? ''
  const maskedToken = '\u2022'.repeat(Math.min(28, token.length || 28))
  const enabled = status?.enabled !== false
  const running = status?.running === true

  return (
    <div className="ct-mobile-settings">
      <SettingsCard title={t('plugins.mobile.deviceSection')}>
        <SettingsCardRow
          title={t('plugins.mobile.downloadTitle')}
          description={t('plugins.mobile.downloadDesc')}
          control={
            <Button
              size="sm"
              variant="secondary"
              onClick={() => setDownloadOpen(true)}
            >
              {t('plugins.mobile.downloadButton')}
            </Button>
          }
        />
        <SettingsCardRow
          title={t('plugins.mobile.statusTitle')}
          description={
            status?.listen_error
              ? t('plugins.mobile.listenError', { error: status.listen_error })
              : t('plugins.mobile.statusDesc')
          }
          control={
            <div className="ct-settings-side">
              <Chip color={running ? 'success' : 'default'} size="sm" variant="soft">
                {running ? t('plugins.mobile.running') : t('plugins.mobile.stopped')}
              </Chip>
              <Button
                size="sm"
                variant="tertiary"
                isDisabled={busy === 'refresh'}
                onClick={() => {
                  setBusy('refresh')
                  void refresh().finally(() => setBusy(''))
                }}
              >
                {t('plugins.mobile.refresh')}
              </Button>
            </div>
          }
        />
        <SettingsCardRow
          stack
          title={t('plugins.mobile.nearbyPhonesTitle')}
          description={t('plugins.mobile.nearbyPhonesDesc')}
          control={
            <div className="ct-mobile-phones">
              <div className="ct-mobile-phones-head">
                <Button
                  size="sm"
                  variant="secondary"
                  isDisabled={phoneScanning || !enabled || !running}
                  onClick={() => void scanPhones()}
                >
                  {phoneScanning ? t('plugins.mobile.scanningPhones') : t('plugins.mobile.scanPhones')}
                </Button>
                {phoneScanning && (
                  <span className="ct-mobile-code-expiry">{t('plugins.mobile.scanningPhonesHint')}</span>
                )}
              </div>
              {invited && (
                <p className="ct-mobile-invite-note">
                  {t('plugins.mobile.inviteWaiting', { name: invited.deviceName })}
                </p>
              )}
              {phones.length ? (
                <div className="ct-mobile-links">
                  {phones.map((phone) => (
                    <div key={phone.device_id} className="ct-mobile-link">
                      <div className="ct-mobile-link-copy">
                        <span className="ct-mobile-link-label">{phone.device_name || 'Android'}</span>
                        <code className="ct-mobile-mono">
                          {phone.device_id.slice(0, 8)}… · {phone.host}
                        </code>
                      </div>
                      <Button
                        size="sm"
                        variant="tertiary"
                        isDisabled={!enabled || !running}
                        onClick={() => void invitePhone(phone)}
                      >
                        {invited?.deviceId === phone.device_id
                          ? t('plugins.mobile.inviteAgain')
                          : t('plugins.mobile.invitePhone')}
                      </Button>
                    </div>
                  ))}
                </div>
              ) : phoneScanDone ? (
                <p className="ct-mobile-empty">{t('plugins.mobile.noPhones')}</p>
              ) : null}
            </div>
          }
        />
        <SettingsCardRow
          stack
          title={t('plugins.mobile.devicesTitle')}
          description={t('plugins.mobile.devicesDesc')}
          control={
            <div className="ct-mobile-devices-wrap">
              {devices.length ? (
                <div className="ct-mobile-devices">
                  {devices.map((device) => (
                    <div key={device.id} className="ct-mobile-device">
                      <span className="ct-mobile-device-name" title={device.name}>
                        {device.name}
                      </span>
                      <Chip size="sm" variant="soft" color={device.online ? 'success' : 'default'}>
                        {device.online ? t('plugins.mobile.online') : t('plugins.mobile.offline')}
                      </Chip>
                      <Chip
                        size="sm"
                        variant="soft"
                        color={
                          device.screen_on === true
                            ? 'success'
                            : device.screen_on === false
                              ? 'default'
                              : 'warning'
                        }
                      >
                        {device.screen_on === true
                          ? t('plugins.mobile.screenOn')
                          : device.screen_on === false
                            ? t('plugins.mobile.screenOff')
                            : t('plugins.mobile.screenUnknown')}
                      </Chip>
                      <span className="ct-mobile-device-meta">
                        {device.last_seen_at
                          ? t('plugins.mobile.lastSeen', { time: formatClock(device.last_seen_at) })
                          : ''}
                      </span>
                      <Button
                        size="sm"
                        variant="tertiary"
                        onClick={() => void removeDevice(device.id)}
                      >
                        {t('plugins.mobile.removeDevice')}
                      </Button>
                    </div>
                  ))}
                </div>
              ) : (
                <p className="ct-mobile-empty">{t('plugins.mobile.devicesEmpty')}</p>
              )}
            </div>
          }
        />
      </SettingsCard>

      <SettingsCard title={t('plugins.mobile.rulesSection')}>
        <SettingsCardRow
          title={t('plugins.mobile.cardDurationTitle')}
          description={t('plugins.mobile.cardDurationDesc')}
          control={
            <div className="ct-mobile-duration">
              <Input
                className="ct-mobile-duration-input"
                value={rules.duration}
                maxLength={3}
                inputMode="numeric"
                aria-label={t('plugins.mobile.cardDurationTitle')}
                onChange={(event) => {
                  rulesEdited.current = true
                  setRules({ ...rules, duration: event.target.value.replace(/[^0-9]/g, '') })
                }}
              />
              <span className="ct-mobile-duration-unit">{t('plugins.mobile.cardDurationUnit')}</span>
              <Button
                size="sm"
                variant="secondary"
                isDisabled={rulesSaving}
                onClick={() => void persistRules(rules, true)}
              >
                {t('plugins.mobile.save')}
              </Button>
            </div>
          }
        />
        <SettingsCardRow
          title={t('plugins.mobile.onlyActiveTitle')}
          description={t('plugins.mobile.onlyActiveDesc')}
          control={
            <Switch
              size="sm"
              isSelected={rules.onlyActive}
              aria-label={t('plugins.mobile.onlyActiveTitle')}
              onChange={(value) => void persistRules({ ...rules, onlyActive: value })}
            >
              <Switch.Content>
                <Switch.Control>
                  <Switch.Thumb />
                </Switch.Control>
              </Switch.Content>
            </Switch>
          }
        />
        <SettingsCardRow
          stack
          title={t('plugins.mobile.blockAppsTitle')}
          description={t('plugins.mobile.blockAppsDesc')}
          control={
            <div className="ct-mobile-rule-list">
              {renderTags(rules.blockedApps, 'blockedApps')}
              <div className="ct-mobile-tag-add">
                <Input
                  className="ct-mobile-tag-input"
                  value={appDraft}
                  placeholder={t('plugins.mobile.listPlaceholderApp')}
                  aria-label={t('plugins.mobile.blockAppsTitle')}
                  onChange={(event) => setAppDraft(event.target.value)}
                  onKeyDown={(event) => {
                    if (event.key === 'Enter') {
                      event.preventDefault()
                      void addTag('blockedApps', appDraft, () => setAppDraft(''))
                    }
                  }}
                />
                <Button
                  size="sm"
                  variant="tertiary"
                  isDisabled={rulesSaving || !appDraft.trim()}
                  onClick={() => void addTag('blockedApps', appDraft, () => setAppDraft(''))}
                >
                  {t('plugins.mobile.add')}
                </Button>
              </div>
            </div>
          }
        />
        <SettingsCardRow
          stack
          title={t('plugins.mobile.blockTitlesTitle')}
          description={t('plugins.mobile.blockTitlesDesc')}
          control={
            <div className="ct-mobile-rule-list">
              {renderTags(rules.blockedTitles, 'blockedTitles')}
              <div className="ct-mobile-tag-add">
                <Input
                  className="ct-mobile-tag-input"
                  value={titleDraft}
                  placeholder={t('plugins.mobile.listPlaceholderTitle')}
                  aria-label={t('plugins.mobile.blockTitlesTitle')}
                  onChange={(event) => setTitleDraft(event.target.value)}
                  onKeyDown={(event) => {
                    if (event.key === 'Enter') {
                      event.preventDefault()
                      void addTag('blockedTitles', titleDraft, () => setTitleDraft(''))
                    }
                  }}
                />
                <Button
                  size="sm"
                  variant="tertiary"
                  isDisabled={rulesSaving || !titleDraft.trim()}
                  onClick={() => void addTag('blockedTitles', titleDraft, () => setTitleDraft(''))}
                >
                  {t('plugins.mobile.add')}
                </Button>
              </div>
            </div>
          }
        />
        <SettingsCardRow
          stack
          title={t('plugins.mobile.chatAppsTitle')}
          description={t('plugins.mobile.chatAppsDesc')}
          control={
            <div className="ct-mobile-rule-list">
              {renderTags(rules.chatApps, 'chatApps')}
              <div className="ct-mobile-tag-add">
                <Input
                  className="ct-mobile-tag-input"
                  value={chatDraft}
                  placeholder={t('plugins.mobile.listPlaceholderChat')}
                  aria-label={t('plugins.mobile.chatAppsTitle')}
                  onChange={(event) => setChatDraft(event.target.value)}
                  onKeyDown={(event) => {
                    if (event.key === 'Enter') {
                      event.preventDefault()
                      void addTag('chatApps', chatDraft, () => setChatDraft(''))
                    }
                  }}
                />
                <Button
                  size="sm"
                  variant="tertiary"
                  isDisabled={rulesSaving || !chatDraft.trim()}
                  onClick={() => void addTag('chatApps', chatDraft, () => setChatDraft(''))}
                >
                  {t('plugins.mobile.add')}
                </Button>
              </div>
            </div>
          }
        />
        <SettingsCardRow
          title={t('plugins.mobile.clearHistory')}
          description={t('plugins.mobile.clearHistoryBody')}
          control={
            <Button size="sm" variant="tertiary" onClick={() => setClearOpen(true)}>
              {t('plugins.mobile.clearHistory')}
            </Button>
          }
        />
      </SettingsCard>

      <SettingsCard title={t('plugins.mobile.advancedTitle')} description={t('plugins.mobile.advancedDesc')}>
            <SettingsCardRow
              title={t('plugins.mobile.nameTitle')}
              description={t('plugins.mobile.nameDesc')}
              control={
                <Input
                  className="ct-mobile-name-input"
                  value={nameDraft}
                  maxLength={60}
                  placeholder={status?.hostname || t('plugins.mobile.namePlaceholder')}
                  aria-label={t('plugins.mobile.nameTitle')}
                  onChange={(event) => {
                    edited.current = true
                    setNameDraft(event.target.value)
                  }}
                />
              }
            />
            <SettingsCardRow
              title={t('plugins.mobile.portTitle')}
              description={t('plugins.mobile.portDesc')}
              control={
                <div className="ct-settings-side">
                  <Input
                    className="ct-mobile-port-input"
                    value={portDraft}
                    maxLength={5}
                    aria-label={t('plugins.mobile.portTitle')}
                    onChange={(event) => {
                      edited.current = true
                      setPortDraft(event.target.value.replace(/[^0-9]/g, ''))
                    }}
                  />
                  <Button size="sm" variant="secondary" isDisabled={saving} onClick={() => void saveConfig()}>
                    {t('plugins.mobile.save')}
                  </Button>
                </div>
              }
            />
            <SettingsCardRow
              stack
              title={t('plugins.mobile.tokenTitle')}
              description={t('plugins.mobile.tokenDesc')}
              control={
                <div className="ct-mobile-token-row">
                  <Input
                    className="ct-mobile-token-input"
                    readOnly
                    value={showToken ? token : maskedToken}
                    aria-label={t('plugins.mobile.tokenTitle')}
                  />
                  <Button size="sm" variant="tertiary" onClick={() => setShowToken((value) => !value)}>
                    {showToken ? t('plugins.mobile.hide') : t('plugins.mobile.show')}
                  </Button>
                  <Button size="sm" onClick={() => void copyText(token, t('plugins.mobile.copiedToken'))}>
                    {t('plugins.mobile.copy')}
                  </Button>
                  <Button
                    size="sm"
                    variant="tertiary"
                    isDisabled={!token || busy === 'rotate'}
                    onClick={() => setRotateOpen(true)}
                  >
                    {t('plugins.mobile.rotate')}
                  </Button>
                </div>
              }
            />

        <SettingsCardRow
          stack
          title={t('plugins.mobile.linksTitle')}
          description={t('plugins.mobile.linksDesc')}
          control={
            links.length ? (
              <div className="ct-mobile-links">
                {links.map((link) => (
                  <div key={link.ip} className="ct-mobile-link">
                    <div className="ct-mobile-link-copy">
                      <span className="ct-mobile-link-label">
                        {t('plugins.mobile.linkLabel', { ip: link.ip })}
                      </span>
                      <code className="ct-mobile-mono">{link.uri}</code>
                    </div>
                    <Button
                      size="sm"
                      variant="tertiary"
                      onClick={() => void copyText(link.uri, t('plugins.mobile.copiedLink'))}
                    >
                      {t('plugins.mobile.copyLink')}
                    </Button>
                  </div>
                ))}
              </div>
            ) : (
              <p className="ct-mobile-empty">
                {running && enabled
                  ? t('plugins.mobile.noLan')
                  : t('plugins.mobile.notRunningHint')}
              </p>
            )
          }
        />
      </SettingsCard>

      <Modal.Backdrop isOpen={downloadOpen} onOpenChange={setDownloadOpen}>
        <Modal.Container size="sm">
          <Modal.Dialog>
            <Modal.CloseTrigger />
            <Modal.Header>
              <Modal.Heading>{t('plugins.mobile.downloadModalTitle')}</Modal.Heading>
            </Modal.Header>
            <Modal.Body>
              <div className="ct-mobile-download">
                <svg
                  className="ct-mobile-qr"
                  viewBox={`0 0 ${LINK_DOWNLOAD_QR.size} ${LINK_DOWNLOAD_QR.size}`}
                  role="img"
                  aria-label={t('plugins.mobile.downloadModalTitle')}
                  shapeRendering="crispEdges"
                >
                  <rect width={LINK_DOWNLOAD_QR.size} height={LINK_DOWNLOAD_QR.size} fill="#fff" />
                  <path d={LINK_DOWNLOAD_QR.path} fill="#111" />
                </svg>
                <div className="ct-mobile-download-copy">
                  <p className="ct-mobile-download-lead">{t('plugins.mobile.downloadModalLead')}</p>
                  <ol className="ct-mobile-download-steps">
                    <li>{t('plugins.mobile.downloadStepScan')}</li>
                    <li>{t('plugins.mobile.downloadStepInstall')}</li>
                    <li>{t('plugins.mobile.downloadStepOpen')}</li>
                  </ol>
                  <p className="ct-mobile-download-note">{t('plugins.mobile.downloadModalNote')}</p>
                  <code className="ct-mobile-download-url">{LINK_ANDROID_DOWNLOAD_URL}</code>
                </div>
              </div>
            </Modal.Body>
            <Modal.Footer>
              <Button slot="close" variant="tertiary">
                {t('plugins.mobile.cancel')}
              </Button>
              <Button
                variant="secondary"
                onClick={() => {
                  void openUrl(LINK_ANDROID_DOWNLOAD_URL).catch((error) => {
                    console.warn('[mobile-settings] open download url failed', error)
                  })
                }}
              >
                {t('plugins.mobile.downloadOpenBrowser')}
              </Button>
            </Modal.Footer>
          </Modal.Dialog>
        </Modal.Container>
      </Modal.Backdrop>

      <AlertDialog.Backdrop isOpen={rotateOpen} onOpenChange={setRotateOpen}>
        <AlertDialog.Container>
          <AlertDialog.Dialog>
            <AlertDialog.CloseTrigger />
            <AlertDialog.Header>
              <AlertDialog.Icon status="danger" />
              <AlertDialog.Heading>{t('plugins.mobile.rotateTitle')}</AlertDialog.Heading>
            </AlertDialog.Header>
            <AlertDialog.Body>
              <p>{t('plugins.mobile.rotateBody')}</p>
            </AlertDialog.Body>
            <AlertDialog.Footer>
              <Button slot="close" variant="tertiary">
                {t('plugins.mobile.cancel')}
              </Button>
              <Button slot="close" variant="danger" onClick={rotateToken}>
                {t('plugins.mobile.rotateOk')}
              </Button>
            </AlertDialog.Footer>
          </AlertDialog.Dialog>
        </AlertDialog.Container>
      </AlertDialog.Backdrop>

      <AlertDialog.Backdrop isOpen={clearOpen} onOpenChange={setClearOpen}>
        <AlertDialog.Container>
          <AlertDialog.Dialog>
            <AlertDialog.CloseTrigger />
            <AlertDialog.Header>
              <AlertDialog.Icon status="danger" />
              <AlertDialog.Heading>{t('plugins.mobile.clearHistoryTitle')}</AlertDialog.Heading>
            </AlertDialog.Header>
            <AlertDialog.Body>
              <p>{t('plugins.mobile.clearHistoryBody')}</p>
            </AlertDialog.Body>
            <AlertDialog.Footer>
              <Button slot="close" variant="tertiary">
                {t('plugins.mobile.cancel')}
              </Button>
              <Button slot="close" variant="danger" onClick={clearHistory}>
                {t('plugins.mobile.clearHistoryOk')}
              </Button>
            </AlertDialog.Footer>
          </AlertDialog.Dialog>
        </AlertDialog.Container>
      </AlertDialog.Backdrop>
    </div>
  )
}
