import { ToastCloseButton } from './ToastCloseButton'
import './SpecialDayToastCard.css'

export type SpecialDayCategory = 'history' | 'life'

export interface SpecialDayToastCardProps {
  title: string
  body: string
  tag?: string
  icon: string
  category: SpecialDayCategory
  onClose?: () => void
}

const THEMES = {
  history: {
    title: 'var(--ct-text)', body: 'var(--ct-text-muted)',
    iconBg: 'rgba(42, 43, 46, 0.08)',
    bg: 'linear-gradient(135deg, var(--ct-bg) 0%, var(--ct-bg) 60%, var(--ct-border) 100%)',
    border: 'rgba(42, 43, 46, 0.12)', shadow: 'rgba(42, 43, 46, 0.10)',
  },
  life: {
    title: 'var(--ct-info)', body: 'var(--ct-info)',
    iconBg: 'rgba(0, 82, 217, 0.08)',
    // 混入不透明 surface：HeroUI 的 --accent-soft 是 12–15% 透明色，直接铺底会透出桌面。
    bg: 'color-mix(in oklab, var(--ct-info) 10%, var(--ct-surface))',
    border: 'rgba(0, 82, 217, 0.14)', shadow: 'rgba(0, 82, 217, 0.12)',
  },
} as const

export default function SpecialDayToastCard({ title, body, icon, category, onClose }: SpecialDayToastCardProps) {
  const theme = THEMES[category]
  // Windows WebView2 may render a flag emoji as letters; retain the SVG token.
  const isCnFlag = icon === 'flag-cn' || icon === 'CN' || icon.includes('🇨🇳')
  return (
    <div className="ct-special-day-toast-card" style={{ background: theme.bg, borderColor: theme.border, boxShadow: `0 0.5rem 1.5rem ${theme.shadow}, 0 0.125rem 0.375rem rgba(0,0,0,0.04)` }}>
      <div className="special-header">
        <div className="special-title-row">
          <span className={`special-icon${isCnFlag ? ' special-icon-flag' : ''}`} style={{ background: isCnFlag ? 'transparent' : theme.iconBg }} aria-hidden="true">
            {isCnFlag ? <svg className="cn-flag" viewBox="0 0 30 20" xmlns="http://www.w3.org/2000/svg">
              <rect width="30" height="20" fill="#DE2910" />
              <g fill="#FFDE00">
                <polygon points="5,2 5.9,4.7 3.2,3.1 6.8,3.1 4.1,4.7" />
                <polygon transform="translate(8.2,1.8) rotate(20) scale(0.35)" points="5,2 5.9,4.7 3.2,3.1 6.8,3.1 4.1,4.7" />
                <polygon transform="translate(9.8,3.6) rotate(40) scale(0.35)" points="5,2 5.9,4.7 3.2,3.1 6.8,3.1 4.1,4.7" />
                <polygon transform="translate(9.8,5.8) rotate(0) scale(0.35)" points="5,2 5.9,4.7 3.2,3.1 6.8,3.1 4.1,4.7" />
                <polygon transform="translate(8.2,7.4) rotate(-20) scale(0.35)" points="5,2 5.9,4.7 3.2,3.1 6.8,3.1 4.1,4.7" />
              </g>
            </svg> : icon}
          </span>
          <h2 className="title" style={{ color: theme.title }}>{title}</h2>
        </div>
        <ToastCloseButton onClose={onClose} />
      </div>
      <p className="body-text" style={{ color: theme.body }}>{body}</p>
    </div>
  )
}
