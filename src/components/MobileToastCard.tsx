import { useEffect, useRef, useState } from 'react'
import { Button } from '@heroui/react'
import { MessageSquare, TriangleAlert, X } from 'lucide-react'
import { replyMobileBridge } from '../api/tauri'
import { useT } from '../app/i18n'
import type { BusEvent } from '../types/event'
import './MobileToastCard.css'

export interface MobileToastCardProps {
  event: BusEvent
  isHovered?: boolean
  onClose?: () => void
}

interface MobilePayload {
  mode?: string
  device_name?: string
  app_name?: string
  title?: string
  body?: string
  replyable?: boolean
}

/** Phone notification card with inline reply; failures render as a warning notice. */
export default function MobileToastCard({ event, isHovered, onClose }: MobileToastCardProps) {
  const t = useT()
  const payload = (event.payload && typeof event.payload === 'object' ? event.payload : {}) as MobilePayload
  const failed = payload.mode === 'reply_failed'
  const appName = String(payload.app_name || '').trim() || t('mobile.card.appFallback')
  const deviceName = String(payload.device_name || '').trim()
  const title = String(payload.title || event.title || appName).trim()
  const body = String(payload.body ?? event.body ?? '').trim()
  const replyable = !failed && payload.replyable === true && !!event.id
  const [draft, setDraft] = useState('')
  const [sending, setSending] = useState(false)
  const [sent, setSent] = useState(false)
  const [error, setError] = useState('')
  const mounted = useRef(false)
  const sendingRef = useRef(false)
  const closeTimer = useRef<ReturnType<typeof setTimeout> | null>(null)
  const onCloseRef = useRef(onClose)
  onCloseRef.current = onClose

  useEffect(() => {
    mounted.current = true
    return () => {
      mounted.current = false
      if (closeTimer.current) clearTimeout(closeTimer.current)
    }
  }, [])

  const submit = async () => {
    if (!replyable || sendingRef.current || sent) return
    const text = draft.trim()
    if (!text) return
    sendingRef.current = true
    setSending(true)
    setError('')
    try {
      await replyMobileBridge(event.id, text)
      if (!mounted.current) return
      setSent(true)
      setDraft('')
      closeTimer.current = setTimeout(() => {
        if (mounted.current) onCloseRef.current?.()
      }, 500)
    } catch (err) {
      if (mounted.current) setError(err instanceof Error ? err.message : String(err))
    } finally {
      sendingRef.current = false
      if (mounted.current) setSending(false)
    }
  }

  return (
    <div className="ct-mobile-toast-card">
      <div className="mc-head">
        <div className={`mc-tile${failed ? ' is-warn' : ''}`}>
          {failed ? <TriangleAlert size={18} aria-hidden="true" /> : <MessageSquare size={18} aria-hidden="true" />}
        </div>
        <div className="mc-meta">
          <div className="mc-app-line">
            <span className="mc-app">{failed ? t('mobile.card.companionName') : appName}</span>
            {deviceName && (
              <>
                <span className="mc-dot">·</span>
                <span className="mc-device">{deviceName}</span>
              </>
            )}
          </div>
          <h2 className="mc-title" title={title}>
            {title}
          </h2>
        </div>
        <Button
          isIconOnly
          size="sm"
          variant="ghost"
          className="ct-toast-card-close"
          aria-label={t('common.close')}
          onClick={(click) => {
            click.stopPropagation()
            onCloseRef.current?.()
          }}
        >
          <X size={16} />
        </Button>
      </div>
      {!event.sticky && (
        <div className={`mc-progress${isHovered ? ' paused' : ''}`} />
      )}
      {body && <p className="mc-body">{body}</p>}
      {replyable && !sent && (
        <form
          className="mc-reply"
          onSubmit={(submitEvent) => {
            submitEvent.preventDefault()
            submitEvent.stopPropagation()
            void submit()
          }}
          onClick={(click) => click.stopPropagation()}
        >
          <input
            className="mc-input"
            type="text"
            value={draft}
            maxLength={2000}
            disabled={sending}
            placeholder={t('mobile.card.replyPlaceholder', { app: appName })}
            aria-label={t('mobile.card.replyLabel')}
            onChange={(inputEvent) => setDraft(inputEvent.target.value)}
            onKeyDown={(keyEvent) => keyEvent.stopPropagation()}
            onClick={(click) => click.stopPropagation()}
          />
          <Button
            className="mc-send"
            type="submit"
            size="sm"
            variant="secondary"
            isDisabled={sending || !draft.trim()}
          >
            {sending ? t('mobile.card.sending') : t('mobile.card.send')}
          </Button>
        </form>
      )}
      {error && (
        <p className="mc-note is-error" role="alert">
          {t('mobile.card.replyFailed', { error })}
        </p>
      )}
      {sent && (
        <p className="mc-note is-sent" role="status">
          {t('mobile.card.sent')}
        </p>
      )}
    </div>
  )
}
