import { useState } from 'react'
import { Button } from '@heroui/react'
import { publishEvent } from '../../../api/tauri'
import type { BusEvent } from '../../../types/event'
import { useT } from '../../i18n'
import { showToast } from '../../ui/toast'
import { DebugPanel } from './DebugPanel'

function previewEvents(): (Partial<BusEvent> & Pick<BusEvent, 'event_type' | 'kind' | 'title'>)[] {
  const now = Date.now()
  const body = '这是一条调试预览通知，用来检查卡片样式和排版。'
  return [
    {
      event_type: 'reminder.rest.due',
      kind: 'rest',
      title: '该休息一下了',
      body: '已经连续使用电脑一段时间，起来活动一下吧。',
      level: 'warning',
      sticky: false,
      payload: { boundary: now, test_preview: true },
      dedupe_key: 'debug.toast-preview.rest',
    },
    {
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
    {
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
    {
      event_type: 'app.update.available',
      kind: 'update',
      title: '发现新版本',
      body: '更新卡片预览',
      level: 'warning',
      sticky: true,
      payload: { version: '26.12.1', updateBody: '改进提醒卡片与通知显示。', test_preview: true },
      dedupe_key: 'debug.toast-preview.update',
    },
    {
      event_type: 'system.notification.forwarded',
      kind: 'notification',
      title: '系统通知卡片',
      body: '这是一条系统通知预览，用来检查卡片显示效果。',
      level: 'info',
      sticky: false,
      payload: { app_name: '短信', auto_hide_ms: 15000, test_preview: true },
      dedupe_key: 'debug.toast-preview.notification',
    },
    {
      event_type: 'system.special_day',
      kind: 'special',
      title: '节日提醒',
      body: '愿今天也有片刻舒展。',
      level: 'info',
      sticky: true,
      payload: { tag: '生活节日', icon: '🎊', category: 'life', test_preview: true },
      dedupe_key: 'debug.toast-preview.special',
    },
    {
      event_type: 'mobile.notification',
      kind: 'mobile',
      title: '张三',
      body: '晚上回家一起吃饭吗？',
      level: 'info',
      sticky: false,
      payload: {
        app_name: '微信',
        package_name: 'com.tencent.mm',
        device_name: '调试手机',
        title: '张三',
        body: '晚上回家一起吃饭吗？',
        notice_kind: 'normal',
        replyable: false,
        can_reply: false,
        posted_at: now,
        auto_hide_ms: 15000,
        test: true,
        test_preview: true,
      },
      dedupe_key: 'debug.toast-preview.mobile',
    },
  ]
}

export function ToastBatchPreview() {
  const t = useT()
  const [busy, setBusy] = useState(false)

  const showAll = async () => {
    if (busy) return
    setBusy(true)
    try {
      await Promise.all(previewEvents().map((event) => publishEvent({
        source: { type: 'internal' },
        display_mode: 'toast',
        actions: [],
        ...event,
      })))
    } catch (error) {
      showToast(error instanceof Error ? error.message : String(error), 'error')
    } finally {
      setBusy(false)
    }
  }

  return (
    <DebugPanel title={t('debug.toastBatchPreview.title')}>
      <div className="ct-debug-toast-preview-row">
        <p className="ct-debug-row-desc">{t('debug.toastBatchPreview.description')}</p>
        <Button size="sm" variant="secondary" isDisabled={busy} onClick={() => void showAll()}>
          {t(busy ? 'debug.toastBatchPreview.loading' : 'debug.toastBatchPreview.showAll')}
        </Button>
      </div>
    </DebugPanel>
  )
}
