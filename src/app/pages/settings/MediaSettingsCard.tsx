import { useEffect, useState } from 'react'
import { AlertDialog, Button, Separator, Switch, TextArea } from '@heroui/react'
import {
  getMediaActiveEnabled,
  getMediaWhitelistText,
  getPlatform,
  setMediaActiveEnabled,
  setMediaWhitelistText,
} from '../../../api/tauri'
import { useT } from '../../i18n'
import { showToast } from '../../ui/toast'
import { PreferenceRow } from './PreferenceRow'
import { PreferenceCard } from './PreferenceCard'
import { ScreenActivitySetting } from './ScreenActivitySetting'
import { useAutoSaveSetting } from './useAutoSaveSetting'

/** Activity detection: media playback, Windows exclusions, and screen mode. */
export function MediaSettingsCard() {
  const t = useT()
  const [platform, setPlatform] = useState('')
  const [saving, setSaving] = useState(false)
  const [resetOpen, setResetOpen] = useState(false)

  useEffect(() => {
    void getPlatform()
      .then(setPlatform)
      .catch((error) => console.error(error))
  }, [])

  const isWindows = platform === 'windows'

  const enabled = useAutoSaveSetting<boolean>({
    initialValue: true,
    load: getMediaActiveEnabled,
    save: setMediaActiveEnabled,
    debounce: 0,
    onError: () => showToast(t('settings.messages.setFailed'), 'error'),
  })

  const whitelist = useAutoSaveSetting<string>({
    initialValue: '',
    load: getMediaWhitelistText,
    save: setMediaWhitelistText,
    onError: () => showToast(t('mediaWhitelist.saveFailed'), 'error'),
  })

  const resetWhitelist = async () => {
    setSaving(true)
    try {
      await setMediaWhitelistText('')
      whitelist.setValue(await getMediaWhitelistText())
    } catch (error) {
      console.error(error)
      showToast(t('mediaWhitelist.saveFailed'), 'error')
    } finally {
      setSaving(false)
    }
  }

  const exclusionCount = whitelist.value
    .split(/\r?\n/)
    .filter((line) => line.trim().length > 0).length

  return (
    <PreferenceCard label={t('settings.groups.media')}>
      <PreferenceRow title={t('settings.media.enabledTitle')} desc={t('settings.media.enabledDesc')}>
        <Switch
          isSelected={enabled.value}
          isDisabled={!enabled.ready}
          aria-label={t('settings.media.enabledTitle')}
          onChange={(value) => enabled.setValue(value)}
        >
          <Switch.Content>
            <Switch.Control><Switch.Thumb /></Switch.Control>
          </Switch.Content>
        </Switch>
      </PreferenceRow>

      {isWindows && enabled.value && (
        <div className="ct-media-exclusions">
          <div className="ct-media-exclusions-head">
            <div className="ct-media-exclusions-heading">
              <span className="ct-media-exclusions-title">{t('mediaWhitelist.title')}</span>
              {whitelist.ready && (
                <span className="ct-media-exclusions-count">
                  {t('mediaWhitelist.summary', { n: exclusionCount })}
                </span>
              )}
            </div>
            <Button
              size="sm"
              variant="tertiary"
              isDisabled={saving}
              onClick={() => setResetOpen(true)}
            >
              {t('mediaWhitelist.resetDefault')}
            </Button>
          </div>
          <div className="ct-media-exclusions-desc">{t('mediaWhitelist.desc')}</div>
          <TextArea
            fullWidth
            rows={6}
            className="ct-media-exclusions-textarea"
            aria-label={t('mediaWhitelist.title')}
            placeholder={t('mediaWhitelist.placeholder')}
            value={whitelist.value}
            onChange={(event) => whitelist.setValue(event.target.value)}
          />
        </div>
      )}

      {platform && !isWindows && (
        <>
          <div className="ct-settings-hint">{t('settings.media.unsupportedPlatformHint')}</div>
        </>
      )}
      <Separator elementType="hr" isDecorative />
      <div className="ct-settings-block">
        <ScreenActivitySetting />
      </div>

      <AlertDialog.Backdrop
        isOpen={resetOpen}
        onOpenChange={(open) => {
          if (!open) setResetOpen(false)
        }}
      >
        <AlertDialog.Container>
          <AlertDialog.Dialog>
            <AlertDialog.CloseTrigger />
            <AlertDialog.Header>
              <AlertDialog.Icon status="danger" />
              <AlertDialog.Heading>{t('mediaWhitelist.resetTitle')}</AlertDialog.Heading>
            </AlertDialog.Header>
            <AlertDialog.Body>
              <p>{t('mediaWhitelist.confirmReset')}</p>
            </AlertDialog.Body>
            <AlertDialog.Footer>
              <Button slot="close" variant="tertiary">
                {t('mediaWhitelist.cancel')}
              </Button>
              <Button
                slot="close"
                variant="danger"
                isDisabled={saving}
                onClick={() => void resetWhitelist()}
              >
                {t('mediaWhitelist.resetDefault')}
              </Button>
            </AlertDialog.Footer>
          </AlertDialog.Dialog>
        </AlertDialog.Container>
      </AlertDialog.Backdrop>
    </PreferenceCard>
  )
}
