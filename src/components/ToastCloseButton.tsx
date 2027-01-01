import { useT } from '../app/i18n'
import './ToastCloseButton.css'

interface ToastCloseButtonProps {
  onClose?: () => void
  countdown?: boolean
  isHovered?: boolean
  countdownKey?: string | number
}

export function ToastCloseButton({ onClose, countdown, isHovered, countdownKey }: ToastCloseButtonProps) {
  const t = useT()
  const label = t('common.close')
  return (
    <button
      type="button"
      className="ct-toast-close"
      title={label}
      aria-label={label}
      onClick={(event) => {
        event.stopPropagation()
        onClose?.()
      }}
    >
      {countdown && (
        <svg
          key={countdownKey}
          className="close-progress"
          data-paused={isHovered || undefined}
          viewBox="0 0 22 22"
          aria-hidden="true"
        >
          <circle cx="11" cy="11" r="10" pathLength="100" />
        </svg>
      )}
      <svg className="close-icon" viewBox="0 0 24 24" aria-hidden="true">
        <path d="M7 7l10 10M17 7L7 17" stroke="currentColor" strokeWidth="1.7" strokeLinecap="round" />
      </svg>
    </button>
  )
}
