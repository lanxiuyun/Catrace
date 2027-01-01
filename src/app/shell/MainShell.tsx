import { NavLink, Outlet } from 'react-router-dom'
import { Bug, ChartPie, Plug, Settings } from 'lucide-react'
import { useT } from '../i18n'
import { canUseViewTransition } from '../lib/viewTransition'
import { Toaster } from '../ui/toast'
import MobilePairingPrompt from '../../components/MobilePairingPrompt'
import { useAppUpdateCheck } from '../useAppUpdateCheck'
import { useAppUpdateStore } from '../../stores/appUpdate'
import './shell.css'

const NAV_ITEMS = [
  { to: '/dashboard', labelKey: 'nav.overview', Icon: ChartPie },
  { to: '/plugins', labelKey: 'nav.plugins', Icon: Plug },
  { to: '/settings', labelKey: 'nav.systemSettings', Icon: Settings },
  { to: '/debug', labelKey: 'nav.debug', Icon: Bug },
] as const

/**
 * 主窗外壳：macOS 风格透光侧边栏 + 工作区。
 * 宽窗口侧栏带文字（10rem）；窄于 62rem 收成 3.75rem 图标栏，
 * 名称由 aria-label 提供给读屏，鼠标悬停显示 data-label 做的浮层。
 *
 * 它是路由里的布局组件（页面由 <Outlet /> 决定）：切页时侧栏不重建，
 * 选中态、键盘焦点和 <Toaster /> 都留在原地。导航项带 viewTransition，
 * 切页由 react-router 交给 document.startViewTransition 做交叉淡入淡出，
 * 动效规则统一在 shell.css；WebView 不支持该 API 时退化成瞬切，不影响交互。
 * Linux 的 WebKitGTK 实现了该 API 但一调用就段错误，所以按内核一并排除，
 * 判断收在 lib/viewTransition.ts。
 */
export function MainShell() {
  const t = useT()
  const viewTransition = canUseViewTransition()
  // 自动检查发现的新版本：设置图标右下角点一个红点，点进设置页看版本行。
  const updateNotice = useAppUpdateStore((state) => state.notice)
  useAppUpdateCheck()

  return (
    <div className="ct-app">
      <aside className="ct-sidebar">
        <nav className="ct-sidebar-nav" aria-label="Primary navigation">
          {NAV_ITEMS.map(({ to, labelKey, Icon }) => (
            <NavLink
              key={to}
              to={to}
              viewTransition={viewTransition}
              aria-label={t(labelKey)}
              data-label={t(labelKey)}
              className={({ isActive }) => `ct-sidebar-item${isActive ? ' is-active' : ''}`}
            >
              <span className="ct-sidebar-item-icon">
                <Icon size={18} strokeWidth={1.8} aria-hidden="true" />
                {to === '/settings' && updateNotice && (
                  <span
                    className="ct-sidebar-item-dot"
                    title={t('settings.update.newVersion', { version: updateNotice.version })}
                  />
                )}
              </span>
              <span className="ct-sidebar-item-label">{t(labelKey)}</span>
            </NavLink>
          ))}
        </nav>
      </aside>

      <main className="ct-workspace">
        <Outlet />
      </main>
      <Toaster />
      <MobilePairingPrompt />
    </div>
  )
}
