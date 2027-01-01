# 全屏游戏时推迟 Toast，退出后补投

独占全屏游戏运行期间，桌面合成（DWM）不绘制其他窗口：透明 WebView2 的 Toast 窗虽然 `WS_VISIBLE`、位置和置顶都对、卡片 DOM 也已渲染，但屏幕上只剩游戏画面；连普通不透明置顶窗口也盖不上去（2026-12-27 Dota 2 实测）。如果照常显示，就会留下一个「看不见但仍可点击/右键」的 Toast 窗。

因此全屏游戏期间**不创建、也不保留 Toast 窗口**，事件留在 Event Bus 的 active 注册表里；退出全屏后重建 Toast 窗口，前端 `hydrateActiveEvents` 把仍在 active 的事件补投出来。

## 检测（Windows）

[reminder_toast.rs](../../../src-tauri/src/reminder_toast.rs) 调用 Win32 `SHQueryUserNotificationState`。仅凭它分不清独占全屏和无边框全屏——**无边框全屏游戏 / F11 全屏浏览器同样返回 `QUNS_BUSY` (2)**，而透明 WebView2 在无边框全屏下能正常合成显示。因此判定规则是：

- `QUNS_RUNNING_D3D_FULL_SCREEN` (3)：始终推迟
- `QUNS_PRESENTATION_MODE` (4)：始终推迟
- `QUNS_BUSY` (2)：**仅当**前台全屏窗口同时改了显示模式才推迟（`foreground_fullscreen_changed_display_mode()`：前台窗口矩形覆盖所在显示器，且该显示器 `EnumDisplaySettingsW` 的当前模式与注册表模式在宽/高/刷新率上任一不同——SoundSwitch 用的独占全屏判据）
- 其它状态（`QUNS_ACCEPTS_NOTIFICATIONS` 等）不推迟

不使用 `WS_EX_TOPMOST` 启发式（SoundSwitch 已因误报放弃）。非 Windows 平台 fallback 为 `false`（不改变现有行为）。

> 注意本机 125% 缩放：PowerShell 默认 DPI-unaware，`GetWindowRect` 返回虚拟化坐标；Rust 进程是 per-monitor DPI aware，比较的是物理像素矩形。

## 流程

1. **发布事件**（`bus.rs` → `reminder_toast::ensure_toast_window_visible`）：先检查 `fullscreen_suppresses_toast()`；命中则直接返回，若已有 Toast 窗（普通模式的隐藏复用窗或正在显示的窗）异步销毁（走 `TOAST_MUTEX`），事件照常写入 EventRegistry 并 emit——没有 Toast 窗监听它，事件保持 active。
2. **后台巡检**（`start_fullscreen_toast_guard`，lib.rs setup 启动，每 1 秒查一次状态）：
   - 进入全屏：记日志 `fullscreen guard: exclusive fullscreen active (<原因>) — deferring toasts`（原因：`QUNS_RUNNING_D3D_FULL_SCREEN` / `QUNS_PRESENTATION_MODE` / `QUNS_BUSY + display mode changed`），销毁已有 Toast 窗。
   - 退出全屏：检查 `bus.active_events()` 是否有 `DisplayMode::Toast` 的活跃事件；有则调用 `ensure_toast_window_visible()` 重建窗口，新窗口挂载后 `hydrateActiveEvents` 补投；没有则清掉残留尺寸状态。
3. `prepare_toast_window` / 旧 `create_toast_window` 同样先检查全屏状态，避免全屏时预建或注入卡片。

## 为什么这样解决

- 独占全屏下任何常规窗口都无法叠加显示（透明 WebView2 与不透明 GDI 置顶窗都实测不可见），想在全屏里画卡片只能做游戏内覆盖层（overlay hook），超出宿主能力边界。
- 推迟 + 补投避免了两件事：看不见的窗留在右下角仍拦截点击/右键；以及普通模式隐藏窗在后台把卡片计时到点后静默 resolve 掉。
- 退出后触发的是标准 Toast 窗口重建 + Bus active 水合路径，不需要额外的前端队列或新协议。

## 边界与注意事项

- 只在 Windows 上检测（`#[cfg(windows)]`）；macOS/Linux 返回不推迟。
- 无边框全屏游戏 / F11 全屏浏览器不推迟（即便 `SHQueryUserNotificationState` 返回 `QUNS_BUSY`，没改显示模式就按无边框处理），透明 Toast 正常盖在上面显示（2026-12-28 用无边框全屏测试窗实测：状态 2 下卡片可见、无 deferral 日志）。
- 游戏期间累积的 active 事件在退出时由 EventRegistry 水合；同 dedupe key 的事件按既有规则被后续更新/supersede，不会重复弹旧版本。
- 退出后补投的卡片按各自 `auto_hide_ms` / sticky 规则运行；hover 仍会暂停倒计时。
- 与游戏内「休息提醒太强」的 issue #40 话题相关但不是同一项：这里只处理独占全屏下不可见的 Toast 窗。
