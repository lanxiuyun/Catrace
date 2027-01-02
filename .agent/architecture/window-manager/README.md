# window_manager 模块框架

Tauri 插件形式注册、跨平台（Windows 不夺焦 + macOS/Linux 回退）的窗口管理模块。本文档只描述模块结构和代码模式，不涉及具体窗口行为和使用流程。

## 模块结构

```
window_manager/
├── mod.rs          # 插件入口 init()，#[command] 包装函数，导出供 lib.rs 使用
├── shared.rs       # 窗口标签常量 + is_reminder_window 守卫 + 通用显示/隐藏辅助
├── windows.rs      # Windows：WS_EX_NOACTIVATE + SW_SHOWNOACTIVATE 实现
└── macos.rs        # macOS：回退到 shared_show_window
```

## 插件注册

`catrace-window` 仍以 Tauri 插件形式初始化（保留插件名用于日志/生命周期识别），但**命令注册在 app 级 `generate_handler!`**，原因是 inline plugin 没有配置 Tauri v2 capability 权限时，前端调用 `plugin:catrace-window|...` 会被拒绝：

```rust
// lib.rs
.plugin(window_manager::init())
.invoke_handler(tauri::generate_handler![
    // ...
    window_manager::set_window_active_mode,
    // ...
])

// mod.rs
pub fn init<R: Runtime>() -> TauriPlugin<R> {
    Builder::new("catrace-window").build()
}
```

前端按普通 app command 调用（命令由 Tauri 注入调用方当前 `WebviewWindow`，不接受 `label`）：

```ts
invoke('set_window_active_mode', { active: true })
invoke('prepare_window_activation')
```

详见踩坑记录 [inline plugin 命令必须配置 capability 权限](#inline-plugin-命令必须配置-capability-权限)。

## `generate_handler!` 与子模块 `#[command]`

Tauri 的 `generate_handler!` 要求命令标注 `#[command]` 且在 `generate_handler!` 所在模块的作用域内可见。子模块（`windows.rs`/`macos.rs`）中的函数不能被 `mod.rs` 的 `generate_handler!` 直接引用。

**方案**：子模块只暴露 `*_internal` 函数（无 `#[command]`），`mod.rs` 中定义 `#[command]` 包装函数转发调用：

```rust
// mod.rs
#[command]
pub async fn set_window_active_mode<R: Runtime>(window: WebviewWindow<R>, active: bool) {
    platform::set_window_active_mode_internal(&window, active);
}
```

同时通过 `pub use platform::{hide_window_internal, show_reminder_no_activate}` 导出供 `lib.rs` 直接调用。

## inline plugin 命令必须配置 capability 权限

`catrace-window` 是手工 `Builder::new("catrace-window")` 的 inline plugin，没有独立的权限清单。Tauri v2 要求插件命令在 capability 中显式授权，否则前端调用会报：

```
catrace-window.set_window_active_mode not allowed. Plugin not found
```

**解决**：把需要前端调用的命令提升为 app command，注册到 `lib.rs` 的 `generate_handler!`，由命令自身的调用方检查约束；插件 capability 不代替 app command 的校验：

```rust
// lib.rs
.invoke_handler(tauri::generate_handler![
    // ...
    window_manager::set_window_active_mode,
])
```

```ts
// 前端不再带 plugin 前缀
invoke('set_window_active_mode', { active: true })
```

详情见 [bug 记录](../../bugs/2026-08-27-toast点击卡片无法抢焦点因inline-plugin命令未授权capability.md)。

## `cast_to_wry` 类型擦除

内部函数需要把泛型 `WebviewWindow<R>` / `AppHandle<R>` 转为 `WebviewWindow<Wry>`（Win32 API 需要具体类型）。通过裸指针转换：

```rust
fn cast_to_wry<R: Runtime>(window: &WebviewWindow<R>) -> &WebviewWindow<tauri::Wry> {
    unsafe { &*(window as *const WebviewWindow<R> as *const WebviewWindow<tauri::Wry>) }
}
```

## `is_reminder_window` 守卫

```rust
pub fn is_reminder_window<R: Runtime>(window: &WebviewWindow<R>) -> bool {
    is_reminder_window_label(window.label())
}
```

所有内部命令函数（`show_window_internal` / `hide_window_internal` / `set_window_active_mode_internal`）都先用 `is_reminder_window` 守卫：
- true → 走无焦点逻辑
- false → 回退到 `shared_show_window` / `shared_hide_window` / 直接返回

## 跨平台 dispatch

```rust
#[cfg(target_os = "windows")]
mod windows;
#[cfg(not(target_os = "windows"))]
mod macos;

#[cfg(target_os = "windows")]
use windows as platform;
#[cfg(not(target_os = "windows"))]
use macos as platform;
```

## Z 序约束（重要）

窗口在 `WebviewWindowBuilder::always_on_top(true)` 时已获得 `WS_EX_TOPMOST`，平时应保持在 topmost 层。**不要每次 show 都 `SetWindowPos(HWND_TOPMOST)` 推高 Z 序**（全屏独占游戏会被切出）。

例外：锁屏/解锁可能清掉复用 HWND 的 `WS_EX_TOPMOST`。`ensure_topmost_style` **只在该位缺失时**补一次 `HWND_TOPMOST` + `SWP_NOACTIVATE`。

- `apply_no_activate_style`：`Some(HWND(null))` + `SWP_NOZORDER`，只应用样式不动 Z 序
- `show_no_activate`：先 `ShowWindow(SW_SHOWNOACTIVATE)` 路径上检查 TOPMOST，缺了才补
- `restore_normal_style`：`Some(HWND(null))` + `SWP_NOZORDER`，只去掉 `WS_EX_NOACTIVATE` 不动 Z 序
- `ensure_toast_window_visible` 已可见短路：sticky 卡过夜时也要跑同一检查

为什么这样设计详见 [无焦点弹出特性](../../features/window-manager/README.md)。
