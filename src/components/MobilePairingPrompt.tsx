import { useEffect, useRef, useState } from 'react'
import { AlertDialog, Button } from '@heroui/react'
import {
  getMobilePairRequests,
  respondMobilePairRequest,
  type MobilePairRequest,
} from '../api/tauri'
import { useT } from '../app/i18n'
import { showToast } from '../app/ui/toast'

/** Polls the built-in mobile bridge for phone-initiated pairing requests and asks the desktop user. */
export default function MobilePairingPrompt() {
  const t = useT()
  const [request, setRequest] = useState<MobilePairRequest | null>(null)
  const [busy, setBusy] = useState(false)
  const pollBusy = useRef(false)
  const answering = useRef(false)

  useEffect(() => {
    let alive = true
    const poll = async () => {
      if (pollBusy.current) return
      pollBusy.current = true
      try {
        const list = await getMobilePairRequests()
        if (!alive) return
        setRequest((current) => {
          if (current && list.some((item) => item.request_id === current.request_id)) return current
          return list[0] ?? null
        })
      } catch {
        /* bridge state is not available before the plugin is ready */
      } finally {
        pollBusy.current = false
      }
    }
    void poll()
    const timer = setInterval(() => void poll(), 1000)
    return () => {
      alive = false
      clearInterval(timer)
    }
  }, [])

  const answer = async (approve: boolean) => {
    if (!request || answering.current) return
    answering.current = true
    setBusy(true)
    try {
      await respondMobilePairRequest(request.request_id, approve)
      setRequest(null)
      showToast(
        approve
          ? t('mobilePair.approved', { name: request.device_name })
          : t('mobilePair.rejected', { name: request.device_name }),
      )
    } catch (error) {
      showToast(error instanceof Error ? error.message : String(error), 'error')
    } finally {
      answering.current = false
      setBusy(false)
    }
  }

  return (
    <AlertDialog.Backdrop
      isOpen={!!request}
      onOpenChange={(open) => {
        if (!open) void answer(false)
      }}
    >
      <AlertDialog.Container>
        <AlertDialog.Dialog>
          <AlertDialog.CloseTrigger />
          <AlertDialog.Header>
            <AlertDialog.Icon status="warning" />
            <AlertDialog.Heading>{t('mobilePair.title')}</AlertDialog.Heading>
          </AlertDialog.Header>
          <AlertDialog.Body>
            <p>{t('mobilePair.body', { name: request?.device_name || 'Android' })}</p>
          </AlertDialog.Body>
          <AlertDialog.Footer>
            <Button variant="tertiary" isDisabled={busy} onClick={() => void answer(false)}>
              {t('mobilePair.reject')}
            </Button>
            <Button variant="primary" isDisabled={busy} onClick={() => void answer(true)}>
              {t('mobilePair.allow')}
            </Button>
          </AlertDialog.Footer>
        </AlertDialog.Dialog>
      </AlertDialog.Container>
    </AlertDialog.Backdrop>
  )
}
