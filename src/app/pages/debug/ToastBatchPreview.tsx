import { useState } from 'react'
import { Button } from '@heroui/react'
import { publishEvent, sendMobileBridgeOtpTest } from '../../../api/tauri'
import type { BusEvent } from '../../../types/event'
import { useT } from '../../i18n'
import { showToast } from '../../ui/toast'
import { DebugPanel } from './DebugPanel'

type PreviewEvent = Partial<BusEvent> & Pick<BusEvent, 'event_type' | 'kind' | 'title'>
type PreviewLabelKey =
  | 'debug.toastBatchPreview.rest'
  | 'debug.toastBatchPreview.sdk'
  | 'debug.toastBatchPreview.restTimer'
  | 'debug.toastBatchPreview.notification'
  | 'debug.toastBatchPreview.special'
  | 'debug.toastBatchPreview.mobile'

interface PreviewToast {
  key: string
  labelKey: PreviewLabelKey
  event: PreviewEvent
}

function previewToasts(): PreviewToast[] {
  const now = Date.now()
  const body = '这是一条调试预览通知，用来检查卡片样式和排版。'
  return [
    {
      key: 'rest',
      labelKey: 'debug.toastBatchPreview.rest',
      event: {
        event_type: 'reminder.rest.due',
        kind: 'rest',
        title: '该休息一下了',
        body: '已经连续使用电脑一段时间，起来活动一下吧。',
        level: 'warning',
        sticky: false,
        payload: { boundary: now, test_preview: true },
        dedupe_key: 'debug.toast-preview.rest',
      },
    },
    {
      key: 'sdk',
      labelKey: 'debug.toastBatchPreview.sdk',
      event: {
        event_type: 'debug.toast.sdk',
        kind: 'sdk',
        title: 'SDK 通知预览',
        body,
        level: 'info',
        sticky: false,
        actions: [{ id: 'ack', label: '收到' }],
        payload: { auto_hide_ms: 15000, test_preview: true },
        dedupe_key: 'debug.toast-preview.sdk',
      },
    },
    {
      key: 'rest-timer',
      labelKey: 'debug.toastBatchPreview.restTimer',
      event: {
        event_type: 'reminder.rest.timer',
        kind: 'rest-timer',
        title: '休息计时',
        body: '休息 1 分钟，已连续休息 3 次。',
        level: 'success',
        sticky: true,
        payload: {
          break_minutes: 5,
          rest_start_ts: now - 60000,
          rest_streak: 3,
          remaining_minutes: 4,
          is_complete: false,
          test_preview: true,
        },
        dedupe_key: 'debug.toast-preview.rest-timer',
      },
    },
    {
      key: 'notification',
      labelKey: 'debug.toastBatchPreview.notification',
      event: {
        event_type: 'system.notification.forwarded',
        kind: 'notification',
        title: '系统通知卡片',
        body: '这是一条系统通知预览，用来检查卡片显示效果。',
        level: 'info',
        sticky: false,
        payload: { app_name: '短信', auto_hide_ms: 15000, test_preview: true },
        dedupe_key: 'debug.toast-preview.notification',
      },
    },
    {
      key: 'special',
      labelKey: 'debug.toastBatchPreview.special',
      event: {
        event_type: 'system.special_day',
        kind: 'special',
        title: '节日提醒',
        body: '愿今天也有片刻舒展。',
        level: 'info',
        sticky: true,
        payload: { tag: '生活节日', icon: '🎊', category: 'life', test_preview: true },
        dedupe_key: 'debug.toast-preview.special',
      },
    },
    {
      key: 'mobile',
      labelKey: 'debug.toastBatchPreview.mobile',
      event: {
        event_type: 'mobile.notification',
        kind: 'mobile',
        title: 'Catrace 演示联系人',
        body: '晚上回家一起吃饭吗？',
        level: 'info',
        sticky: false,
        payload: {
          app_name: 'Catrace 演示应用',
          package_name: 'com.catrace.preview.demo',
          device_name: '调试手机',
          title: 'Catrace 演示联系人',
          body: '晚上回家一起吃饭吗？',
          notice_kind: 'normal',
          replyable: false,
          can_reply: false,
          posted_at: now,
          auto_hide_ms: 15000,
          test_preview: true,
        },
        dedupe_key: 'debug.toast-preview.mobile',
      },
    },
  ]
}

function publishPreview(event: PreviewEvent) {
  return publishEvent({
    source: { type: 'internal' },
    display_mode: 'toast',
    actions: [],
    ...event,
  })
}

export function ToastBatchPreview() {
  const t = useT()
  const [allBusy, setAllBusy] = useState(false)
  const [busyKey, setBusyKey] = useState('')

  const showAll = async () => {
    if (allBusy) return
    setAllBusy(true)
    try {
      await Promise.all([
        ...previewToasts().map(({ event }) => publishPreview(event)),
        sendMobileBridgeOtpTest(),
      ])
    } catch (error) {
      showToast(error instanceof Error ? error.message : String(error), 'error')
    } finally {
      setAllBusy(false)
    }
  }

  const showOne = async (key: string) => {
    if (busyKey) return
    setBusyKey(key)
    try {
      if (key === 'otp') {
        await sendMobileBridgeOtpTest()
      } else {
        const item = previewToasts().find((toast) => toast.key === key)
        if (item) await publishPreview(item.event)
      }
    } catch (error) {
      showToast(error instanceof Error ? error.message : String(error), 'error')
    } finally {
      setBusyKey('')
    }
  }

  const disabled = allBusy || busyKey !== ''

  return (
    <DebugPanel title={t('debug.toastBatchPreview.title')}>
      <div className="ct-debug-toast-preview-row">
        <p className="ct-debug-row-desc">{t('debug.toastBatchPreview.description')}</p>
        <div className="ct-debug-row-control">
          <Button size="sm" variant="secondary" isDisabled={disabled} onClick={() => void showAll()}>
            {t(allBusy ? 'debug.toastBatchPreview.loading' : 'debug.toastBatchPreview.showAll')}
          </Button>
        </div>
      </div>
      <div className="ct-debug-toast-buttons">
        {previewToasts().map((toast) => (
          <Button
            key={toast.key}
            size="sm"
            variant="secondary"
            isDisabled={disabled}
            onClick={() => void showOne(toast.key)}
          >
            {t(toast.labelKey)}
          </Button>
        ))}
        <Button size="sm" variant="secondary" isDisabled={disabled} onClick={() => void showOne('otp')}>
          {t('debug.toastBatchPreview.otp')}
        </Button>
      </div>
    </DebugPanel>
  )
}
