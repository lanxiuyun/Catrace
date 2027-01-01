import { useState, type CSSProperties } from 'react'
import { Button, Card } from '@heroui/react'
import MobileToastCard, { type MobileToastProgressStyle } from '../../../components/MobileToastCard'
import type { BusEvent } from '../../../types/event'
import { useT } from '../../i18n'

const PREVIEW_DURATION_MS = 10000
const PREVIEW_BODY = '您有一张 20 元无门槛优惠券即将到期，点击查看详情。'
const PREVIEW_APP_NAME = 'Catrace 演示应用'
const PREVIEW_PACKAGE = 'com.catrace.preview.demo'
const PREVIEW_TITLE = 'Catrace 演示通知'
const VARIANTS: { style: MobileToastProgressStyle; labelKey: string }[] = [
  { style: 'edge', labelKey: 'debug.mobileToastPreview.edge' },
  { style: 'ring', labelKey: 'debug.mobileToastPreview.ring' },
  { style: 'wash', labelKey: 'debug.mobileToastPreview.wash' },
]

function createPreviewEvent(): BusEvent {
  const now = Date.now()
  return {
    id: `mobile-progress-preview-${now}`,
    event_type: 'mobile.notification',
    source: { type: 'internal' },
    kind: 'mobile',
    display_mode: 'toast',
    level: 'info',
    title: PREVIEW_TITLE,
    body: PREVIEW_BODY,
    actions: [],
    sticky: false,
    payload: {
      device_id: 'preview-device',
      device_name: '预览手机',
      package_name: PREVIEW_PACKAGE,
      app_name: PREVIEW_APP_NAME,
      title: PREVIEW_TITLE,
      body: PREVIEW_BODY,
      notice_kind: 'normal',
      replyable: false,
      can_reply: false,
      posted_at: now,
      auto_hide_ms: PREVIEW_DURATION_MS,
    },
    created_at: now,
    updated_at: now,
    status: 'active',
    revision: 1,
  }
}

export function MobileToastPreview() {
  const t = useT()
  const [event, setEvent] = useState(createPreviewEvent)
  const [hovered, setHovered] = useState<MobileToastProgressStyle | null>(null)
  const previewStyle = { '--toast-auto-hide-ms': `${PREVIEW_DURATION_MS}ms` } as CSSProperties

  return (
    <Card<'section'> render={(props) => <section {...props} />} className="ct-debug-panel">
      <div className="ct-debug-panel-head">
        <h2 className="ct-debug-panel-title">{t('debug.mobileToastPreview.title')}</h2>
        <div className="ct-debug-special-actions">
          <span className="ct-debug-special-hint">{t('debug.mobileToastPreview.hint')}</span>
          <Button size="sm" variant="secondary" onClick={() => setEvent(createPreviewEvent())}>
            {t('debug.mobileToastPreview.replay')}
          </Button>
        </div>
      </div>
      <div className="ct-mobile-preview-grid">
        {VARIANTS.map(({ style, labelKey }) => (
          <div
            key={style}
            className="ct-mobile-preview-item"
            onMouseEnter={() => setHovered(style)}
            onMouseLeave={() => setHovered((current) => (current === style ? null : current))}
          >
            <span className="ct-mobile-preview-label">{t(labelKey)}</span>
            <div className="ct-mobile-preview-card" style={previewStyle}>
              <MobileToastCard event={event} progressStyle={style} isHovered={hovered === style} onClose={() => {}} />
            </div>
          </div>
        ))}
      </div>
    </Card>
  )
}
