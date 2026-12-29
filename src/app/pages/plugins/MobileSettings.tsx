import { useEffect, useRef, useState } from 'react'
import { AlertDialog, Button, Chip, Input } from '@heroui/react'
import {
  discoverMobilePhones,
  getMobileBridgeStatus,
  rotateMobileBridgeToken,
  sendMobilePairInvite,
  sendMobileBridgeTest,
  updateMobileBridgeConfig,
  type DiscoveredPhone,
  type MobileBridgeStatus,
} from '../../../api/tauri'
import { SettingsCard, SettingsCardRow } from '../../../components/SettingsCard'
import { useT } from '../../i18n'
import { showToast } from '../../ui/toast'

const MIN_PORT = 1024
const MAX_PORT = 65535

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

/** Catrace Link 内置插件详情：与久坐提醒共用插件中心外壳和 SettingsCard 行语言。 */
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
  const [phones, setPhones] = useState<DiscoveredPhone[]>([])
  const [phoneScanning, setPhoneScanning] = useState(false)
  const [phoneScanDone, setPhoneScanDone] = useState(false)
  const [invited, setInvited] = useState<{ deviceId: string; deviceName: string } | null>(null)
  const edited = useRef(false)
  const statusRef = useRef(status)
  statusRef.current = status

  useEffect(() => {
    if (edited.current) return
    setNameDraft(status?.desktop_name ?? '')
    setPortDraft(String(status?.port ?? ''))
  }, [status?.desktop_name, status?.port])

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
      setInvited({ deviceId: phone.device_id, deviceName: phone.device_name || 'Android' })
      showToast(t('plugins.mobile.inviteSent', { name: phone.device_name || 'Android' }))
    } catch (error) {
      showToast(error instanceof Error ? error.message : t('settings.messages.saveFailed'), 'error')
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

  const refresh = async () => {
    try {
      const next = await getMobileBridgeStatus()
      if (!edited.current) {
        setNameDraft(next.desktop_name || '')
        setPortDraft(String(next.port || ''))
      }
      onStatusChange(next)
    } catch (error) {
      console.error('Failed to refresh mobile bridge status', error)
    }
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

  const sendTest = () => {
    setBusy('test')
    void (async () => {
      try {
        await sendMobileBridgeTest()
        showToast(t('plugins.mobile.testSent'))
      } catch (error) {
        showToast(error instanceof Error ? error.message : String(error), 'error')
      } finally {
        setBusy('')
      }
    })()
  }

  const links = status?.links ?? []
  const devices = status?.devices ?? []
  const token = status?.token ?? ''
  const maskedToken = '\u2022'.repeat(Math.min(28, token.length || 28))
  const enabled = status?.enabled !== false
  const running = status?.running === true

  return (
    <div className="ct-mobile-settings">
      <SettingsCard title={t('plugins.mobile.connectionSection')}>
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

      <SettingsCard title={t('plugins.mobile.devicesSection')}>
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
                    </div>
                  ))}
                </div>
              ) : (
                <p className="ct-mobile-empty">{t('plugins.mobile.devicesEmpty')}</p>
              )}
              <p className="ct-mobile-stats">
                {t('plugins.mobile.stats', {
                  notifications: status?.stats?.notifications ?? 0,
                  replies: status?.stats?.replies ?? 0,
                })}
              </p>
            </div>
          }
        />
      </SettingsCard>

      <SettingsCard title={t('plugins.mobile.testSection')}>
        <SettingsCardRow
          title={t('plugins.mobile.testTitle')}
          description={t('plugins.mobile.testDesc')}
          control={
            <Button
              size="sm"
              variant="tertiary"
              isDisabled={!enabled || !running || busy === 'test'}
              onClick={sendTest}
            >
              {t('plugins.mobile.testButton')}
            </Button>
          }
        />
      </SettingsCard>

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
    </div>
  )
}
