import { useEffect, useRef, useState, type ReactNode } from 'react'
import { Button, Toast, ToastQueue } from '@heroui/react'
import { UNSAFE_PortalProvider } from 'react-aria'
import {
  blockMobileApp,
  blockMobileTitle,
  getMobileThreadMessages,
  replyMobileBridge,
  writeClipboardText,
} from '../api/tauri'
import { useT } from '../app/i18n'
import type { BusEvent } from '../types/event'
import { ToastCloseButton } from './ToastCloseButton'
import './MobileToastCard.css'

export interface MobileToastCardProps {
  event: BusEvent
  isHovered?: boolean
  onClose?: () => void
  progressStyle?: MobileToastProgressStyle
}

export type MobileToastProgressStyle = 'edge' | 'ring' | 'wash'

interface MobilePayload {
  mode?: string
  device_name?: string
  package_name?: string
  app_name?: string
  title?: string
  body?: string
  replyable?: boolean
  notice_kind?: string
  otp?: string
  otp_copied?: boolean
  thread_key?: string
  thread_count?: number
  messages?: unknown
  has_more?: boolean
  posted_at?: number
  deferred?: boolean
  test?: boolean
  icon_data_url?: string
  app_icon_data_url?: string
}

interface MobileMessage {
  id: string
  speaker: string
  text: string
  at: number
}

type Translate = ReturnType<typeof useT>
type BlockKind = 'app' | 'title'

const TIME_SEGMENT_MS = 2 * 60 * 1000
const ARM_CONFIRM_MS = 5000
const LAG_BADGE_MS = 10000

function parseMessages(raw: unknown): MobileMessage[] {
  if (!Array.isArray(raw)) return []
  const out: MobileMessage[] = []
  for (const item of raw) {
    if (!item || typeof item !== 'object') continue
    const record = item as Record<string, unknown>
    const id = typeof record.id === 'string' ? record.id.trim() : ''
    const speaker = typeof record.speaker === 'string' ? record.speaker.trim() : ''
    const text = typeof record.text === 'string' ? record.text.trim() : ''
    const at = typeof record.at === 'number' && Number.isFinite(record.at) ? record.at : 0
    if (!id || !text) continue
    out.push({ id, speaker, text, at })
  }
  return out
}

function mergeMessages(...lists: MobileMessage[][]): MobileMessage[] {
  const merged: MobileMessage[] = []
  const seen = new Set<string>()
  for (const list of lists) {
    for (const msg of list) {
      if (seen.has(msg.id)) continue
      seen.add(msg.id)
      merged.push(msg)
    }
  }
  return merged.sort((a, b) => a.at - b.at)
}

/** Accumulate messages that arrive while the same toast card stays open. */
function mergeLiveMessages(previous: MobileMessage[], incoming: MobileMessage[]): MobileMessage[] {
  let changed = false
  const byId = new Map(previous.map((msg) => [msg.id, msg]))
  for (const msg of incoming) {
    const existing = byId.get(msg.id)
    if (existing && existing.text === msg.text && existing.speaker === msg.speaker && existing.at === msg.at) {
      continue
    }
    byId.set(msg.id, msg)
    changed = true
  }
  if (!changed) return previous
  return Array.from(byId.values()).sort((a, b) => a.at - b.at)
}

function pad2(value: number): string {
  return String(value).padStart(2, '0')
}

function formatClockSeconds(ms: number): string {
  if (!Number.isFinite(ms) || ms <= 0) return ''
  const date = new Date(ms)
  return `${pad2(date.getHours())}:${pad2(date.getMinutes())}:${pad2(date.getSeconds())}`
}

function startOfLocalDay(ms: number): number {
  const date = new Date(ms)
  date.setHours(0, 0, 0, 0)
  return date.getTime()
}

/** QQ-style divider: HH:mm / 昨天 HH:mm / 周一 HH:mm / M月D日 HH:mm. */
function formatChatStamp(ms: number): string {
  if (!Number.isFinite(ms) || ms <= 0) return ''
  const date = new Date(ms)
  const hm = `${pad2(date.getHours())}:${pad2(date.getMinutes())}`
  const today0 = startOfLocalDay(Date.now())
  const that0 = startOfLocalDay(ms)
  const dayDiff = Math.round((today0 - that0) / 86400000)
  if (dayDiff <= 0) return hm
  if (dayDiff === 1) return `昨天 ${hm}`
  if (dayDiff < 7) {
    const week = ['周日', '周一', '周二', '周三', '周四', '周五', '周六']
    return `${week[date.getDay()]} ${hm}`
  }
  const md = `${date.getMonth() + 1}月${date.getDate()}日 ${hm}`
  if (date.getFullYear() === new Date().getFullYear()) return md
  return `${date.getFullYear()}年${md}`
}

function shouldShowTimeDivider(curr: MobileMessage, prev: MobileMessage | null): boolean {
  if (!prev) return true
  if (!curr.at || !prev.at) return true
  return Math.floor(curr.at / TIME_SEGMENT_MS) !== Math.floor(prev.at / TIME_SEGMENT_MS)
}

function formatDuration(ms: number, t: Translate): string {
  const sec = Math.max(1, Math.round(ms / 1000))
  if (sec < 60) return t('mobile.card.delaySeconds', { n: sec })
  const minutes = Math.floor(sec / 60)
  const rest = sec % 60
  if (!rest) return t('mobile.card.delayMinutes', { n: minutes })
  return `${t('mobile.card.delayMinutes', { n: minutes })}${t('mobile.card.delaySeconds', { n: rest })}`
}

function hashHue(value: string): number {
  let hash = 0
  for (let i = 0; i < value.length; i++) hash = (hash * 31 + value.charCodeAt(i)) >>> 0
  return hash % 360
}

function resolveBrand(appName: string, packageName: string) {
  const source = `${appName} ${packageName}`.toLowerCase()
  if (/tencent\.mobileqq|com\.tencent\.qq|(\b|^)qq(\b|$)/i.test(source) && !/weixin|wechat|tim/i.test(source)) {
    return { className: 'avatar is-qq', style: undefined, text: 'QQ' }
  }
  if (/weixin|wechat|com\.tencent\.mm/i.test(source)) {
    return { className: 'avatar', style: { background: 'linear-gradient(160deg,#3fd168,#07c160)' }, text: '微' }
  }
  if (/sms|mms|messaging|telephony|短信|信息|讯息/i.test(source)) {
    return { className: 'avatar', style: { background: 'linear-gradient(160deg,#60a5fa,#3b82f6)' }, text: '信' }
  }
  return null
}

function avatarInitials(appName: string, packageName: string): string {
  const name = appName.trim()
  if (name) {
    const ascii = name.match(/[A-Za-z0-9]+/g)
    if (ascii && ascii.join('').length >= 2) return ascii.join('').slice(0, 2).toUpperCase()
    if (ascii && ascii[0]) return ascii[0].slice(0, 2).toUpperCase()
    return Array.from(name)[0] || '·'
  }
  const tail = packageName.split('.').filter(Boolean).pop() || 'N'
  return tail.slice(0, 2).toUpperCase()
}

function avatarProps(appName: string, packageName: string) {
  const brand = resolveBrand(appName, packageName)
  if (brand) return brand
  const key = appName || packageName || 'app'
  const hue = hashHue(key)
  return {
    className: 'avatar',
    style: {
      background: `linear-gradient(145deg, hsl(${hue} 58% 54%), hsl(${(hue + 24) % 360} 55% 42%))`,
    },
    text: avatarInitials(appName, packageName),
  }
}

function svgIcon(paths: ReactNode) {
  return (
    <svg viewBox="0 0 24 24" fill="none" xmlns="http://www.w3.org/2000/svg" aria-hidden="true">
      {paths}
    </svg>
  )
}

function IconCopy() {
  return svgIcon(
    <>
      <rect x="9" y="9" width="10" height="10" rx="1.6" stroke="currentColor" strokeWidth="1.7" />
      <path
        d="M7 15H6.2A1.2 1.2 0 0 1 5 13.8V6.2A1.2 1.2 0 0 1 6.2 5h7.6A1.2 1.2 0 0 1 15 6.2V7"
        stroke="currentColor"
        strokeWidth="1.7"
        strokeLinecap="round"
      />
    </>,
  )
}

function IconBan() {
  return svgIcon(
    <>
      <circle cx="12" cy="12" r="8.5" stroke="currentColor" strokeWidth="1.6" />
      <path d="M5.6 5.6l12.8 12.8" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" />
    </>,
  )
}

function IconWarn() {
  return svgIcon(
    <path
      d="M12 9v4m0 4h.01M10.29 3.86 1.82 18a2 2 0 0 0 1.71 3h16.94a2 2 0 0 0 1.71-3L13.71 3.86a2 2 0 0 0-3.42 0Z"
      stroke="currentColor"
      strokeWidth="1.8"
      strokeLinecap="round"
      strokeLinejoin="round"
    />,
  )
}

/** Phone notification card modeled on SmsForwarder: avatar, tag, time, OTP chip, chat thread, footer actions. */
export default function MobileToastCard({ event, isHovered, onClose, progressStyle = 'ring' }: MobileToastCardProps) {
  const t = useT()
  const payload = (event.payload && typeof event.payload === 'object' ? event.payload : {}) as MobilePayload
  const failed = payload.mode === 'reply_failed'
  const rawAppName = String(payload.app_name || '').trim()
  const packageName = String(payload.package_name || '').trim()
  const appName = rawAppName || packageName || t('mobile.card.appFallback')
  const title = String(payload.title || event.title || appName).trim()
  const sender = title || appName
  const body = String(payload.body ?? event.body ?? '').trim()
  const replyable = !failed && payload.replyable === true && !!event.id
  const noticeKind = String(payload.notice_kind || '')
  const iconUrl = typeof payload.icon_data_url === 'string' && payload.icon_data_url.startsWith('data:image/')
    ? payload.icon_data_url
    : ''
  const appIconUrl = typeof payload.app_icon_data_url === 'string' && payload.app_icon_data_url.startsWith('data:image/')
    ? payload.app_icon_data_url
    : ''
  const otp = String(payload.otp || '').trim()
  const isOtp = !failed && noticeKind === 'otp' && !!otp
  const autoCopiedOtp = isOtp && payload.otp_copied === true
  const isChat = !failed && noticeKind === 'chat'
  const threadKey = String(payload.thread_key || '').trim()
  const latestMessages = parseMessages(payload.messages)
  const isTest = payload.test === true
  const canBlockApp = !failed && !!(rawAppName || packageName)
  const canBlockTitle = !failed && !!sender
  const postedAt = typeof payload.posted_at === 'number' && payload.posted_at > 0
    ? payload.posted_at
    : 0
  const clock = formatClockSeconds(postedAt)
  const lagMs = postedAt > 0 ? Math.max(0, Date.now() - postedAt) : 0
  const showLag = !failed && postedAt > 0 && (payload.deferred === true || lagMs >= LAG_BADGE_MS)
  const lagLabel = payload.deferred === true && lagMs < LAG_BADGE_MS
    ? t('mobile.card.deferred')
    : t('mobile.card.delay', { duration: formatDuration(lagMs, t) })

  const [draft, setDraft] = useState('')
  const [sending, setSending] = useState(false)
  const [sent, setSent] = useState(false)
  const [error, setError] = useState('')
  const [older, setOlder] = useState<MobileMessage[]>([])
  const [liveMessages, setLiveMessages] = useState<MobileMessage[]>(latestMessages)
  const liveThreadKey = useRef(threadKey)
  const [olderHasMore, setOlderHasMore] = useState<boolean | null>(null)
  const [olderLoading, setOlderLoading] = useState(false)
  const [threadExpanded, setThreadExpanded] = useState(false)
  const [copiedBubbleId, setCopiedBubbleId] = useState('')
  const [noticeQueue] = useState(() => new ToastQueue({ maxVisibleToasts: 1 }))
  const [noticeHost, setNoticeHost] = useState<HTMLDivElement | null>(null)
  const [armed, setArmed] = useState<BlockKind | null>(null)
  const [blocking, setBlocking] = useState<BlockKind | null>(null)
  const [actionError, setActionError] = useState('')
  const [iconFailed, setIconFailed] = useState(false)
  const [miniIconFailed, setMiniIconFailed] = useState(false)
  const mounted = useRef(false)
  const sendingRef = useRef(false)
  const closeTimer = useRef<ReturnType<typeof setTimeout> | null>(null)
  const bubbleTimer = useRef<ReturnType<typeof setTimeout> | null>(null)
  const noticeKey = useRef<string | null>(null)
  const armTimer = useRef<ReturnType<typeof setTimeout> | null>(null)
  const onCloseRef = useRef(onClose)
  const threadRef = useRef<HTMLDivElement | null>(null)
  const pendingAnchor = useRef<{ previousHeight: number; previousTop: number } | null>(null)
  onCloseRef.current = onClose

  const messages = isChat ? mergeMessages(liveMessages, older) : []
  const hasMore = olderHasMore ?? (payload.has_more === true)

  const showNotice = () => {
    if (noticeKey.current) noticeQueue.close(noticeKey.current)
    noticeKey.current = noticeQueue.add(
      { title: t('mobile.card.copiedToClipboard'), variant: 'success' },
      { timeout: 2600 },
    )
  }

  useEffect(() => {
    mounted.current = true
    return () => {
      mounted.current = false
      if (closeTimer.current) clearTimeout(closeTimer.current)
      if (bubbleTimer.current) clearTimeout(bubbleTimer.current)
      if (armTimer.current) clearTimeout(armTimer.current)
    }
  }, [])

  useEffect(() => () => { noticeQueue.destroy() }, [noticeQueue])

  useEffect(() => {
    setIconFailed(false)
    setMiniIconFailed(false)
  }, [iconUrl, appIconUrl])

  useEffect(() => {
    setOlder([])
    setOlderHasMore(null)
    setOlderLoading(false)
    setThreadExpanded(false)
    setCopiedBubbleId('')
    setArmed(null)
    setActionError('')
  }, [threadKey])

  // A new message in the same thread upserts this card in place; keep the
  // bubbles already shown during this card's lifetime and append the new one.
  useEffect(() => {
    const incoming = parseMessages(payload.messages)
    if (liveThreadKey.current !== threadKey) {
      liveThreadKey.current = threadKey
      setLiveMessages(incoming)
      return
    }
    if (!incoming.length) return
    setLiveMessages((previous) => mergeLiveMessages(previous, incoming))
  }, [event.id, event.revision, threadKey])

  useEffect(() => {
    const element = threadRef.current
    if (!element) return
    if (pendingAnchor.current) {
      const { previousHeight, previousTop } = pendingAnchor.current
      pendingAnchor.current = null
      element.scrollTop = previousHeight > 0
        ? element.scrollHeight - previousHeight + previousTop
        : Math.max(previousTop, 8)
      return
    }
    element.scrollTop = element.scrollHeight
  }, [messages.length, threadKey])

  const autoNoticeKey = useRef('')
  useEffect(() => {
    if (!autoCopiedOtp) return
    const key = `${event.id}:${otp}`
    if (autoNoticeKey.current === key) return
    autoNoticeKey.current = key
    showNotice()
  }, [autoCopiedOtp, event.id, otp])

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

  const writeClipboard = async (text: string): Promise<boolean> => {
    try {
      await writeClipboardText(text)
      return true
    } catch {
      /* Fall back to the webview clipboard API. */
    }
    try {
      if (typeof navigator === 'undefined' || !navigator.clipboard) return false
      await navigator.clipboard.writeText(text)
      return true
    } catch {
      return false
    }
  }

  const copyOtp = async () => {
    if (!otp) return
    const ok = await writeClipboard(otp)
    if (!ok || !mounted.current) return
    showNotice()
  }

  const copyBubble = async (text: string, id: string) => {
    const value = text.trim()
    if (!value) return
    const ok = await writeClipboard(value)
    if (!ok || !mounted.current) return
    setCopiedBubbleId(id)
    if (bubbleTimer.current) clearTimeout(bubbleTimer.current)
    bubbleTimer.current = setTimeout(() => {
      if (mounted.current) setCopiedBubbleId('')
    }, 1200)
  }

  const loadOlder = async () => {
    if (!threadKey || !messages.length || olderLoading || !hasMore) return
    setOlderLoading(true)
    try {
      const page = await getMobileThreadMessages(threadKey, messages[0].id, 20)
      if (!mounted.current) return
      if (page.messages.length) {
        const element = threadRef.current
        pendingAnchor.current = {
          previousHeight: element?.scrollHeight ?? 0,
          previousTop: element?.scrollTop ?? 0,
        }
        setOlder((previous) => mergeMessages(page.messages, previous))
      }
      setOlderHasMore(page.has_more)
    } catch {
      if (mounted.current) setOlderHasMore(false)
    } finally {
      if (mounted.current) setOlderLoading(false)
    }
  }

  const runBlock = async (kind: BlockKind) => {
    if (blocking) return
    if (isTest) {
      onCloseRef.current?.()
      return
    }
    setBlocking(kind)
    setActionError('')
    try {
      if (kind === 'app') await blockMobileApp(rawAppName || packageName, packageName)
      else await blockMobileTitle(sender)
      if (mounted.current) onCloseRef.current?.()
    } catch (err) {
      if (mounted.current) setActionError(err instanceof Error ? err.message : String(err))
    } finally {
      if (mounted.current) setBlocking(null)
    }
  }

  const handleBlockClick = (kind: BlockKind) => {
    if (armed === kind) {
      if (armTimer.current) clearTimeout(armTimer.current)
      armTimer.current = null
      setArmed(null)
      void runBlock(kind)
      return
    }
    setArmed(kind)
    if (armTimer.current) clearTimeout(armTimer.current)
    armTimer.current = setTimeout(() => {
      if (mounted.current) setArmed(null)
    }, ARM_CONFIRM_MS)
  }

  const threadItems: ReactNode[] = []
  for (let index = 0; index < messages.length; index++) {
    const message = messages[index]
    const previous = index > 0 ? messages[index - 1] : null
    if (shouldShowTimeDivider(message, previous)) {
      const stamp = formatChatStamp(message.at)
      if (stamp) {
        threadItems.push(
          <div key={`time-${message.id}`} className="time-divider">
            <span>{stamp}</span>
          </div>,
        )
      }
    }
    const copied = copiedBubbleId === message.id
    const showSpeaker = !!message.speaker
      && message.speaker !== sender
      && (!previous || previous.speaker !== message.speaker)
    threadItems.push(
      <div key={message.id} className="bubble-row">
        {showSpeaker && (
          <div className="bubble-name" title={message.speaker}>{message.speaker}</div>
        )}
        <div className="bubble-wrap">
          <div className="bubble">{message.text}</div>
          <button
            type="button"
            className={`bubble-copy${copied ? ' is-ok' : ''}`}
            title={copied ? t('mobile.card.copied') : t('mobile.card.copyMessage')}
            aria-label={copied ? t('mobile.card.copied') : t('mobile.card.copyMessage')}
            onClick={(click) => {
              click.stopPropagation()
              void copyBubble(message.text, message.id)
            }}
          >
            {IconCopy()}
          </button>
        </div>
      </div>,
    )
  }

  const avatar = failed
    ? { className: 'avatar is-warn', style: undefined, text: '!' }
    : avatarProps(rawAppName || packageName, packageName)
  const avatarIconSrc = !failed && iconUrl && !iconFailed
    ? iconUrl
    : (!failed && appIconUrl && !miniIconFailed ? appIconUrl : '')
  const miniIconSrc = !failed && appIconUrl && !miniIconFailed
    ? appIconUrl
    : (!failed && iconUrl && !iconFailed ? iconUrl : '')
  const hideLargeAvatar = !!avatarIconSrc && avatarIconSrc === miniIconSrc
  const avatarContent = avatarIconSrc
    ? (
      <img
        className="avatar-img"
        src={avatarIconSrc}
        alt=""
        draggable={false}
        onError={() => setIconFailed(true)}
      />
    )
    : avatar.text
  const miniContent = miniIconSrc
    ? (
      <img
        className="avatar-img"
        src={miniIconSrc}
        alt=""
        draggable={false}
        onError={() => setMiniIconFailed(true)}
      />
    )
    : avatar.text
  const headerAppName = failed ? t('mobile.card.companionName') : (rawAppName || packageName || appName)

  const blockButton = (kind: BlockKind, label: string, confirmLabel: string) => (
    <Button
      key={kind}
      type="button"
      size="sm"
      variant={armed === kind ? 'danger' : 'ghost'}
      className={`block-btn${armed === kind ? ' is-armed' : ''}`}
      isDisabled={blocking !== null}
      onClick={(click) => {
        click.stopPropagation()
        handleBlockClick(kind)
      }}
    >
      {IconBan()}
      {armed === kind ? confirmLabel : label}
    </Button>
  )

  return (
    <div className={`ct-mobile-toast-card progress-${progressStyle}`}>
      {progressStyle === 'wash' && !event.sticky && (
        <div key={`wash-${event.id}-${event.revision}`} className={`wash${isHovered ? ' paused' : ''}`} aria-hidden="true" />
      )}
      <div className="nt-header">
        <div className="nt-app">
          <div
            className={`${avatar.className} mini${miniIconSrc ? ' has-icon' : ''}`}
            style={miniIconSrc ? undefined : avatar.style}
            aria-hidden="true"
          >
            {miniContent}
          </div>
          <span className="nt-app-name" title={headerAppName}>{headerAppName}</span>
        </div>
        <div className="nt-header-right">
          {showLag && (
            <span className="lag-badge">
              {IconWarn()}
              {lagLabel}
            </span>
          )}
          {clock && <span className="clock">{clock}</span>}
          <ToastCloseButton
            onClose={onClose}
            countdown={progressStyle === 'ring' && !event.sticky}
            isHovered={isHovered}
            countdownKey={`${event.id}-${event.revision}`}
          />
        </div>
      </div>
      {!event.sticky && progressStyle === 'edge' && (
        <div key={`${event.id}-${event.revision}`} className={`bar${isHovered ? ' paused' : ''}`} />
      )}
      <div className="ct-card-notice" ref={setNoticeHost}>
        {noticeHost && (
          <UNSAFE_PortalProvider getContainer={() => noticeHost}>
            <Toast.Provider queue={noticeQueue} placement="top" />
          </UNSAFE_PortalProvider>
        )}
      </div>
      <div className="nt-body">
        {!hideLargeAvatar && (
          <div
            className={`${avatar.className}${avatarIconSrc ? ' has-icon' : ''}`}
            style={avatarIconSrc ? undefined : avatar.style}
            title={failed ? t('mobile.card.companionName') : (rawAppName || packageName)}
          >
            {avatarContent}
          </div>
        )}
        <div className="nt-content">
          <h2 className="sender" title={sender}>{sender}</h2>
          {isChat && messages.length ? (
            <div className="thread-shell">
              <div
                className={`thread${threadExpanded ? ' is-expanded' : ''}`}
                ref={threadRef}
                onScroll={(scrollEvent) => {
                  if (scrollEvent.currentTarget.scrollTop < 48) void loadOlder()
                }}
                onWheel={(wheelEvent) => {
                  if (wheelEvent.deltaY >= 0) return
                  setThreadExpanded(true)
                  if (wheelEvent.currentTarget.scrollTop <= 8) void loadOlder()
                }}
              >
                <div className="thread-inner">
                  {(hasMore || olderLoading) && (
                    <button
                      type="button"
                      className="thread-up"
                      disabled={olderLoading}
                      title={olderLoading ? t('mobile.card.loadingOlder') : t('mobile.card.loadOlder')}
                      aria-label={olderLoading ? t('mobile.card.loadingOlder') : t('mobile.card.loadOlder')}
                      onClick={(click) => {
                        click.stopPropagation()
                        setThreadExpanded(true)
                        void loadOlder()
                      }}
                    >
                      {olderLoading ? '…' : '>'}
                    </button>
                  )}
                  {threadItems}
                </div>
              </div>
            </div>
          ) : body ? (
            <p className="msg">{body}</p>
          ) : null}
          {isOtp && <div className="otp-chip">{otp}</div>}
        </div>
      </div>
      {!failed && !isOtp && replyable && !sent && (
        <form
          className="reply-box"
          onSubmit={(submitEvent) => {
            submitEvent.preventDefault()
            submitEvent.stopPropagation()
            void submit()
          }}
          onClick={(click) => click.stopPropagation()}
        >
          <input
            className="reply-input"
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
          <button className="reply-send" type="submit" disabled={sending || !draft.trim()}>
            {sending ? t('mobile.card.sending') : t('mobile.card.send')}
          </button>
        </form>
      )}
      <div className="row-foot">
        {isOtp ? (
          <button
            type="button"
            className="copy-btn"
            title={t('mobile.card.copyCode')}
            onClick={(click) => {
              click.stopPropagation()
              void copyOtp()
            }}
          >
            {IconCopy()}
            {t('mobile.card.copyCode')}
          </button>
        ) : (
          <div />
        )}
        <div className="foot-right">
          {!failed && !isTest && (canBlockApp || canBlockTitle) && (
            <div className="foot-actions">
              {canBlockApp && blockButton('app', t('mobile.card.blockApp'), t('mobile.card.confirmBlockApp'))}
              {canBlockTitle && blockButton('title', t('mobile.card.blockTitle'), t('mobile.card.confirmBlockTitle'))}
            </div>
          )}
        </div>
      </div>
      {error && (
        <p className="mc-note is-error" role="alert">
          {t('mobile.card.replyFailed', { error })}
        </p>
      )}
      {actionError && (
        <p className="mc-note is-error" role="alert">
          {actionError}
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
