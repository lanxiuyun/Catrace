use device_query::DeviceQuery;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex as StdMutex;
use std::time::Duration;
use tokio::sync::Mutex;

use tauri::Manager;

use crate::{
    accessibility_permission_granted, log_debug, log_error, log_info, log_warn, window_manager,
    ReminderWindowData, ReminderWindowStore,
};

/// Windows `SHQueryUserNotificationState` alone cannot separate exclusive fullscreen
/// from borderless fullscreen: QUNS_BUSY (2) is also returned for borderless games /
/// fullscreen browsers, where the transparent toast window composites normally.
/// - QUNS_RUNNING_D3D_FULL_SCREEN (3) / QUNS_PRESENTATION_MODE (4) always defer.
/// - QUNS_BUSY (2) only defers when the foreground fullscreen window also forced a
///   display mode change (the SoundSwitch heuristic for true exclusive fullscreen).
fn should_defer_for_notification_state(state: i32, display_mode_changed: bool) -> bool {
    match state {
        3 | 4 => true,
        2 => display_mode_changed,
        _ => false,
    }
}

fn rect_covers_monitor(
    window: (i32, i32, i32, i32),
    monitor: (i32, i32, i32, i32),
) -> bool {
    const TOLERANCE: i32 = 2;
    let (wl, wt, wr, wb) = window;
    let (ml, mt, mr, mb) = monitor;
    wl <= ml + TOLERANCE
        && wt <= mt + TOLERANCE
        && wr >= mr - TOLERANCE
        && wb >= mb - TOLERANCE
}

#[cfg(windows)]
fn foreground_fullscreen_changed_display_mode() -> bool {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Gdi::{
        EnumDisplaySettingsW, GetMonitorInfoW, MonitorFromWindow, DEVMODEW,
        ENUM_CURRENT_SETTINGS, ENUM_REGISTRY_SETTINGS, MONITORINFOEXW, MONITOR_DEFAULTTONEAREST,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindowRect, GetWindowThreadProcessId,
    };
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.0.is_null() {
            return false;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == std::process::id() {
            return false;
        }
        let mut rect = RECT::default();
        if GetWindowRect(hwnd, &mut rect).is_err() {
            return false;
        }
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        if monitor.0.is_null() {
            return false;
        }
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
        if !GetMonitorInfoW(monitor, &mut info.monitorInfo as *mut _).as_bool() {
            return false;
        }
        let m = info.monitorInfo.rcMonitor;
        if !rect_covers_monitor(
            (rect.left, rect.top, rect.right, rect.bottom),
            (m.left, m.top, m.right, m.bottom),
        ) {
            return false;
        }
        let device = windows::core::PCWSTR(info.szDevice.as_ptr());
        let mut current = DEVMODEW::default();
        current.dmSize = std::mem::size_of::<DEVMODEW>() as u16;
        let mut registry = DEVMODEW::default();
        registry.dmSize = std::mem::size_of::<DEVMODEW>() as u16;
        let ok_current = EnumDisplaySettingsW(device, ENUM_CURRENT_SETTINGS, &mut current).as_bool();
        let ok_registry =
            EnumDisplaySettingsW(device, ENUM_REGISTRY_SETTINGS, &mut registry).as_bool();
        if !ok_current || !ok_registry {
            return false;
        }
        current.dmPelsWidth != registry.dmPelsWidth
            || current.dmPelsHeight != registry.dmPelsHeight
            || current.dmDisplayFrequency != registry.dmDisplayFrequency
    }
}

#[cfg(windows)]
fn fullscreen_suppression_reason() -> Option<&'static str> {
    use windows::Win32::UI::Shell::SHQueryUserNotificationState;
    let state = match unsafe { SHQueryUserNotificationState() } {
        Ok(state) => state.0,
        Err(_) => return None,
    };
    let mode_changed = if state == 2 {
        foreground_fullscreen_changed_display_mode()
    } else {
        false
    };
    if !should_defer_for_notification_state(state, mode_changed) {
        return None;
    }
    match state {
        3 => Some("QUNS_RUNNING_D3D_FULL_SCREEN"),
        4 => Some("QUNS_PRESENTATION_MODE"),
        2 => Some("QUNS_BUSY + display mode changed"),
        _ => None,
    }
}

#[cfg(windows)]
fn fullscreen_suppresses_toast() -> bool {
    fullscreen_suppression_reason().is_some()
}

#[cfg(not(windows))]
fn fullscreen_suppresses_toast() -> bool {
    false
}

#[cfg(not(windows))]
fn fullscreen_suppression_reason() -> Option<&'static str> {
    None
}

fn has_active_toast_events(events: &[crate::event::BusEvent]) -> bool {
    events
        .iter()
        .any(|event| matches!(event.display_mode, crate::event::DisplayMode::Toast))
}

const TOAST_WINDOW_LABEL: &str = window_manager::TOAST_WINDOW_LABEL;

/// 逻辑像素：卡片 360 + 左右阴影出血 16×2。
const TOAST_WINDOW_WIDTH_LOGICAL: f64 = 392.0;
/// 逻辑像素：单卡约 128 + 上下出血 16×2。
const TOAST_WINDOW_MIN_HEIGHT_LOGICAL: f64 = 160.0;

/// 重建弹窗后的前台巡检时刻表（相邻两拍的间隔毫秒，累计 ~0.15–4s 分六拍）。
/// 首拍要快（抢夺发生后用户键击正落进 Toast），间隔递增兜底稍晚的二次抢夺；
/// 总覆盖要 ≥4s（慢机器上 WebView2 控制器初始化完成得晚）。
const FOREGROUND_PATROL_TICKS_MS: [u64; 6] = [150, 250, 500, 700, 1000, 1500];

/// CSS 逻辑尺寸 → 物理像素。`text_scale` 是 Windows「文本大小」（默认 1.0）。
fn physical_content_px(logical: f64, dpi_scale: f64, text_scale: f64, max: u32) -> u32 {
    let scaled = logical * dpi_scale * text_scale;
    if !scaled.is_finite() || scaled <= 0.0 {
        return 1;
    }
    (scaled.round() as u32).clamp(1, max.max(1))
}

/// 全局异步锁，串行化所有 Toast 窗口的创建/显示/追加操作。
/// 防止快速连续触发时并发操作 WebviewWindow 导致崩溃。
static TOAST_MUTEX: Mutex<()> = Mutex::const_new(());

struct ToastContentSize {
    width: f64,
    height: f64,
}

/// 前端最近一次上报的内容逻辑尺寸（未 clamp）。
static TOAST_CONTENT: StdMutex<ToastContentSize> = StdMutex::new(ToastContentSize {
    width: TOAST_WINDOW_WIDTH_LOGICAL,
    height: TOAST_WINDOW_MIN_HEIGHT_LOGICAL,
});

/// `fit` 期间 SetWindowPos 会同步触发 WM_DPICHANGED → ScaleFactorChanged；
/// 重入时跳过，避免事件回调再 fit 形成循环。
static TOAST_REFITTING: AtomicBool = AtomicBool::new(false);

/// 跨平台取窗口句柄描述（仅 Windows 有意义，macOS 返回占位）。
#[cfg(target_os = "windows")]
fn toast_hwnd_debug(window: &tauri::WebviewWindow) -> String {
    format!("{:?}", window.hwnd())
}
#[cfg(not(target_os = "windows"))]
fn toast_hwnd_debug(_window: &tauri::WebviewWindow) -> String {
    "n/a".to_string()
}

fn toast_content_size() -> ToastContentSize {
    let guard = TOAST_CONTENT.lock().unwrap_or_else(|e| e.into_inner());
    ToastContentSize {
        width: guard.width,
        height: guard.height,
    }
}

fn store_toast_content_size(width: f64, height: f64) -> bool {
    let width = if width.is_finite() && width > 0.0 {
        width
    } else {
        TOAST_WINDOW_WIDTH_LOGICAL
    };
    let height = if height.is_finite() && height > 0.0 {
        height
    } else {
        TOAST_WINDOW_MIN_HEIGHT_LOGICAL
    };
    let mut guard = TOAST_CONTENT.lock().unwrap_or_else(|e| e.into_inner());
    if (guard.width - width).abs() < f64::EPSILON && (guard.height - height).abs() < f64::EPSILON {
        return false;
    }
    guard.width = width;
    guard.height = height;
    true
}

pub fn reset_toast_content_size() {
    let mut guard = TOAST_CONTENT.lock().unwrap_or_else(|e| e.into_inner());
    guard.width = TOAST_WINDOW_WIDTH_LOGICAL;
    guard.height = TOAST_WINDOW_MIN_HEIGHT_LOGICAL;
}

fn monitor_containing<'a>(
    monitors: &'a [tauri::Monitor],
    x: i32,
    y: i32,
) -> Option<&'a tauri::Monitor> {
    monitors.iter().find(|m| {
        let pos = m.position();
        let size = m.size();
        let left = pos.x;
        let top = pos.y;
        let right = left + size.width as i32;
        let bottom = top + size.height as i32;
        x >= left && x < right && y >= top && y < bottom
    })
}

pub(crate) fn resolve_cursor_monitor(app_handle: &tauri::AppHandle) -> Result<tauri::Monitor, String> {
    let monitors = app_handle.available_monitors().map_err(|e| e.to_string())?;
    if monitors.is_empty() {
        return Err("No monitors available".to_string());
    }

    if accessibility_permission_granted() {
        let (mouse_x, mouse_y) = {
            let device_state = device_query::DeviceState::new();
            let mouse = device_state.get_mouse();
            mouse.coords
        };
        if let Some(m) = monitor_containing(&monitors, mouse_x, mouse_y) {
            return Ok(m.clone());
        }
    }

    Ok(monitors.into_iter().next().unwrap())
}

fn resolve_window_monitor(
    window: &tauri::WebviewWindow,
    app_handle: &tauri::AppHandle,
) -> Result<tauri::Monitor, String> {
    let monitors = app_handle.available_monitors().map_err(|e| e.to_string())?;
    if monitors.is_empty() {
        return Err("No monitors available".to_string());
    }
    if let Ok(pos) = window.outer_position() {
        if let Some(m) = monitor_containing(&monitors, pos.x, pos.y) {
            return Ok(m.clone());
        }
    }
    resolve_cursor_monitor(app_handle)
}

struct ToastRefitGuard;

impl Drop for ToastRefitGuard {
    fn drop(&mut self) {
        TOAST_REFITTING.store(false, Ordering::SeqCst);
    }
}

/// 把 Toast 小窗钉在目标显示器工作区右下角。
/// 宽高来自前端上报的内容逻辑尺寸，高度不超过 work_area。
fn fit_toast_window(
    window: &tauri::WebviewWindow,
    app_handle: &tauri::AppHandle,
    follow_cursor: bool,
) -> Result<(), String> {
    if TOAST_REFITTING.swap(true, Ordering::SeqCst) {
        return Ok(());
    }
    let _guard = ToastRefitGuard;

    let monitor = if follow_cursor {
        resolve_cursor_monitor(app_handle)?
    } else {
        resolve_window_monitor(window, app_handle)?
    };

    let area = monitor.work_area();
    let scale = monitor.scale_factor();
    let content = toast_content_size();

    let max_w = area.size.width.max(1);
    let max_h = area.size.height.max(1);
    let text_scale = window_manager::os_text_scale_factor();
    let width = physical_content_px(content.width, scale, text_scale, max_w);
    let height = physical_content_px(content.height, scale, text_scale, max_h);
    let x = area.position.x + area.size.width as i32 - width as i32;
    let y = area.position.y + area.size.height as i32 - height as i32;

    log_debug!(
        "toast-win",
        "fit: work_area=({},{},{}x{}) scale={} text_scale={} content_logical={}x{} physical=({},{},{}x{}) follow_cursor={}",
        area.position.x,
        area.position.y,
        area.size.width,
        area.size.height,
        scale,
        text_scale,
        content.width,
        content.height,
        x,
        y,
        width,
        height,
        follow_cursor
    );

    window_manager::set_window_rect_physical(window, x, y, width, height)
}

/// 前端上报 Toast 内容逻辑尺寸（CSS px）。高度随卡片变化，Rust 负责钉右下并 clamp。
#[tauri::command]
pub fn set_toast_content_size(app: tauri::AppHandle, width: f64, height: f64) {
    let changed = store_toast_content_size(width, height);
    let Some(window) = app.get_webview_window(TOAST_WINDOW_LABEL) else {
        return;
    };
    if !changed && window.is_visible().unwrap_or(false) {
        // 尺寸没变且已可见：不必反复 SetWindowPos。
        return;
    }
    if let Err(e) = fit_toast_window(&window, &app, false) {
        log_error!("toast-win", "content-size fit failed: {}", e);
    }
}

/// 挂载 Toast 窗口生命周期诊断日志：窗口是否被真正销毁（前端兜底 close 会走这条路），
/// 以及是否收到意外的 CloseRequested。
fn attach_toast_diagnostics(window: &tauri::WebviewWindow) {
    let win = window.clone();
    let app = window.app_handle().clone();
    window.on_window_event(move |event| {
        match event {
            tauri::WindowEvent::CloseRequested { .. } => {
                log_warn!(
                    "toast-win",
                    "on_window_event: CloseRequested (前端可能兜底调了 webview.close())"
                );
            }
            tauri::WindowEvent::Destroyed => {
                log_warn!(
                    "toast-win",
                    "on_window_event: Destroyed — 窗口已销毁，下次显示会重建"
                );
            }
            tauri::WindowEvent::ScaleFactorChanged { .. } => {
                // 切屏后 tao 会为保持逻辑尺寸改物理大小；可见时立刻按当前窗所在屏重钉。
                if win.is_visible().unwrap_or(false) {
                    if let Err(e) = fit_toast_window(&win, &app, false) {
                        log_error!("toast-win", "dpi-change refit failed: {}", e);
                    }
                }
            }
            _ => {}
        }
    });
}

fn build_toast_window(app: &tauri::AppHandle) -> tauri::Result<tauri::WebviewWindow> {
    tauri::WebviewWindowBuilder::new(
        app,
        TOAST_WINDOW_LABEL,
        tauri::WebviewUrl::App("index.html#/reminder-toast".into()),
    )
    .title("Catrace")
    .inner_size(TOAST_WINDOW_WIDTH_LOGICAL, TOAST_WINDOW_MIN_HEIGHT_LOGICAL)
    .decorations(false)
    .always_on_top(true)
    .transparent(true)
    .accept_first_mouse(true)
    .focused(false)
    .visible_on_all_workspaces(true)
    .maximizable(false)
    .background_color(tauri::window::Color(0, 0, 0, 0))
    .shadow(false)
    .visible(false)
    .skip_taskbar(true)
    .resizable(false)
    .build()
}

/// 在应用启动时预创建 Toast 窗口（隐藏），避免通知到达时才动态创建导致抢焦点。
pub fn prepare_toast_window(app_handle: &tauri::AppHandle) {
    log_debug!("toast-win", "prepare: start");

    if fullscreen_suppresses_toast() {
        log_info!("toast-win", "prepare: deferred while fullscreen app owns display");
        return;
    }

    if app_handle.get_webview_window(TOAST_WINDOW_LABEL).is_some() {
        log_debug!("toast-win", "prepare: window already exists, skip build");
        return;
    }

    let app = app_handle.clone();
    tauri::async_runtime::spawn(async move {
        match build_toast_window(&app) {
            Ok(window) => {
                log_info!("toast-win", "prepare: built fresh window");
                attach_toast_diagnostics(&window);
                if let Err(e) = fit_toast_window(&window, &app, true) {
                    log_error!("toast-win", "prepare: fit failed: {}", e);
                }
                // Windows 上 .visible(false) 偶尔不会立即生效，创建后再显式 hide 一次作为防御
                let hide_ok = window.hide().is_ok();
                let visible_after = window.is_visible().unwrap_or(false);
                log_debug!(
                    "toast-win",
                    "prepare: hide ok={} visible_after={}",
                    hide_ok,
                    visible_after
                );
            }
            Err(e) => {
                log_error!("toast-win", "prepare failed: {}", e);
            }
        }
    });
}

/// 确保 Toast 窗口存在并显示（不向页面注入通知内容）。
/// Event Bus 路径：内容由前端 listen `catrace:event` 渲染；此处只负责窗口生命周期。
pub fn ensure_toast_window_visible(app_handle: &tauri::AppHandle) {
    // Fullscreen games bypass desktop composition: never leave an invisible toast window.
    // The event stays active on the bus and is replayed by the fullscreen guard on exit.
    if fullscreen_suppresses_toast() {
        log_debug!(
            "toast-win",
            "ensure: deferred while fullscreen app owns display"
        );
        release_toast_window_for_fullscreen(app_handle);
        return;
    }

    // 已可见：连点堆叠时不必反复抢 mutex / Win32 show / eval
    if let Some(window) = app_handle.get_webview_window(TOAST_WINDOW_LABEL) {
        if window.is_visible().unwrap_or(false) {
            // sticky 卡跨过锁屏后窗口仍可见，不会再走 show；这里补回可能被 DWM 清掉的 TOPMOST。
            window_manager::ensure_reminder_topmost(&window);
            return;
        }
    }

    let app = app_handle.clone();
    tauri::async_runtime::spawn(async move {
        let _guard = TOAST_MUTEX.lock().await;
        log_debug!("toast-win", "ensure: acquired TOAST_MUTEX");

        if let Some(window) = app.get_webview_window(TOAST_WINDOW_LABEL) {
            if window.is_visible().unwrap_or(false) {
                log_debug!("toast-win", "ensure: already visible (double-check under lock), skip");
                window_manager::ensure_reminder_topmost(&window);
                return;
            }
            log_debug!(
                "toast-win",
                "ensure: reuse existing window, hwnd={}",
                toast_hwnd_debug(&window)
            );
            let route_js = "window.__CATRACE_REMINDER_TYPE__ = 'toast'; if (!location.hash.includes('reminder-toast')) { location.hash = '#/reminder-toast'; }";
            let _ = window.eval(route_js);
            if let Err(e) = fit_toast_window(&window, &app, true) {
                log_error!("toast-win", "ensure: reuse fit failed: {}", e);
            }
            window_manager::show_reminder_no_activate(&app, &window);
            log_info!("toast-win", "ensure: shown (reuse path)");
            return;
        }

        if app.get_webview_window(TOAST_WINDOW_LABEL).is_some() {
            log_debug!("toast-win", "ensure: window appeared between checks, skip");
            return;
        }
        log_warn!(
            "toast-win",
            "ensure: window does NOT exist — previous instance destroyed, rebuilding"
        );

        // WebView2 控制器在新窗口里异步初始化完成时会把焦点切进自己的 child
        // HWND，把 Toast 顶成前台；该抢夺发生在 build() 内部、早于 NOACTIVATE
        // 样式应用，所以轻量模式每次按需重建都抢焦点，而复用路径从不抢。
        // 先记下弹出前的前台窗口，show 后分几拍巡检归还：前台一旦不是 Toast
        // 本尊（没被抢 / 用户已切走 / 已归还）即自动 no-op。
        let prev_fg = window_manager::current_foreground();
        match build_toast_window(&app) {
            Ok(window) => {
                log_info!("toast-win", "ensure: built fresh window (rebuild path)");
                let toast_hwnd = window_manager::reminder_hwnd_id(&window);
                attach_toast_diagnostics(&window);
                if let Err(e) = fit_toast_window(&window, &app, true) {
                    log_error!("toast-win", "ensure: build fit failed: {}", e);
                }
                window_manager::show_reminder_no_activate(&app, &window);

                tauri::async_runtime::spawn(async move {
                    for ms in FOREGROUND_PATROL_TICKS_MS {
                        tokio::time::sleep(Duration::from_millis(ms)).await;
                        window_manager::restore_foreground_if_taken(toast_hwnd, prev_fg);
                    }
                });

                tokio::time::sleep(Duration::from_millis(100)).await;
                let route_js = "window.__CATRACE_REMINDER_TYPE__ = 'toast'; window.location.hash = '#/reminder-toast';";
                let eval_ok = window.eval(route_js).is_ok();
                log_debug!(
                    "toast-win",
                    "ensure: rebuild path route eval ok={}",
                    eval_ok
                );
            }
            Err(e) => {
                log_error!("toast-win", "build failed: {}", e);
            }
        }
    });
}

fn release_toast_window_for_fullscreen(app_handle: &tauri::AppHandle) {
    if app_handle.get_webview_window(TOAST_WINDOW_LABEL).is_none() {
        return;
    }
    let app = app_handle.clone();
    tauri::async_runtime::spawn(async move {
        let _guard = TOAST_MUTEX.lock().await;
        if let Some(window) = app.get_webview_window(TOAST_WINDOW_LABEL) {
            log_info!(
                "toast-win",
                "fullscreen: destroying toast window to defer active cards"
            );
            if let Err(e) = window.destroy() {
                log_warn!("toast-win", "fullscreen: destroy toast window failed: {}", e);
            }
            reset_toast_content_size();
        }
    });
}

/// Watches Windows notification state: while a fullscreen game owns the display no
/// toast window is created or kept; after exit, active Toast events are replayed by
/// building the toast window (its frontend hydrates Event Bus active events).
pub fn start_fullscreen_toast_guard(
    app_handle: tauri::AppHandle,
    bus: crate::bus::EventBus,
) {
    std::thread::spawn(move || {
        let mut suppressed = fullscreen_suppresses_toast();
        if suppressed {
            log_info!(
                "toast-win",
                "fullscreen guard: fullscreen app active at startup — toasts deferred"
            );
            release_toast_window_for_fullscreen(&app_handle);
        }
        loop {
            std::thread::sleep(Duration::from_millis(1000));
            let now = fullscreen_suppresses_toast();
            if now == suppressed {
                continue;
            }
            suppressed = now;
            if now {
                log_info!(
                    "toast-win",
                    "fullscreen guard: exclusive fullscreen active ({}) — deferring toasts",
                    fullscreen_suppression_reason().unwrap_or("unknown")
                );
                release_toast_window_for_fullscreen(&app_handle);
            } else {
                let has_pending = bus
                    .active_events()
                    .map(|events| has_active_toast_events(&events))
                    .unwrap_or(false);
                log_info!(
                    "toast-win",
                    "fullscreen guard: fullscreen app exited — replay pending toasts={}",
                    has_pending
                );
                if has_pending {
                    ensure_toast_window_visible(&app_handle);
                } else {
                    reset_toast_content_size();
                }
            }
        }
    });
}

/// 轻量模式：卡片清空后销毁 Toast 窗口（而非 hide 复用），下次通知由
/// ensure_toast_window_visible 按需重建。走 TOAST_MUTEX 与 ensure/create 串行，
/// 防止销毁与重建并发竞争窗口句柄。
pub fn request_destroy_toast_window(app: &tauri::AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let _guard = TOAST_MUTEX.lock().await;
        if let Some(window) = app.get_webview_window(TOAST_WINDOW_LABEL) {
            log_info!("toast-win", "destroy: lightweight mode, destroying toast window");
            if let Err(e) = window.destroy() {
                log_warn!("toast-win", "destroy: toast window destroy failed: {}", e);
            }
        }
        reset_toast_content_size();
    });
}

/// 旧路径：创建或复用 toast 并通过 eval 注入通知（agent/update 等尚未迁 Bus 时使用）。
/// - 窗口已存在时直接复用（优先）。
/// - 窗口不存在时兜底创建。
/// - 调试背景由前端 CSS 控制，Rust 侧窗口背景始终透明。
#[allow(dead_code)]
pub fn create_toast_window(
    app_handle: &tauri::AppHandle,
    boundary: i64,
    title: &str,
    body: &str,
    kind: &str,
    store: &ReminderWindowStore,
) {
    if fullscreen_suppresses_toast() {
        log_debug!(
            "toast-win",
            "create_toast_window: deferred while fullscreen app owns display"
        );
        return;
    }
    let data = ReminderWindowData {
        kind: kind.to_string(),
        boundary,
        title: title.to_string(),
        body: body.to_string(),
        break_minutes: 0,
        fullscreen_bg: None,
        fullscreen_opacity: 0,
        fullscreen_fit_mode: String::new(),
        fullscreen_element_transforms: String::new(),
    };
    store
        .lock()
        .unwrap()
        .insert(TOAST_WINDOW_LABEL.to_string(), data.clone());

    let app = app_handle.clone();
    tauri::async_runtime::spawn(async move {
        // 串行化 WebviewWindow 操作，防止快速连续触发导致并发崩溃
        let _guard = TOAST_MUTEX.lock().await;

        if let Some(window) = app.get_webview_window(TOAST_WINDOW_LABEL) {
            log_debug!("toast-win", "create_toast_window: reuse, injecting kind={}", data.kind);
            let payload = serde_json::json!({
                "kind": data.kind,
                "boundary": data.boundary,
                "title": data.title,
                "body": data.body,
            });
            let js = format!(
                "if (window.addToastNotification) {{ window.addToastNotification({}); }}",
                payload
            );
            let _ = window.eval(&js);
            let route_js = "window.__CATRACE_REMINDER_TYPE__ = 'toast'; window.location.hash = '#/reminder-toast';";
            let _ = window.eval(route_js);
            if let Err(e) = fit_toast_window(&window, &app, true) {
                log_error!("toast-win", "create_toast_window: reuse fit failed: {}", e);
            }
            window_manager::show_reminder_no_activate(&app, &window);
            log_info!("toast-win", "create_toast_window: shown (reuse path)");
            return;
        }

        if app.get_webview_window(TOAST_WINDOW_LABEL).is_some() {
            log_debug!("toast-win", "create_toast_window: appeared between checks, skip");
            return;
        }
        log_warn!(
            "toast-win",
            "create_toast_window: window missing — legacy fallback creating fresh"
        );

        // ⚠️ 本旧路径的重建没有接前台巡检：WebView2 控制器初始化会把新窗口顶成
        // 前台（根因与对策见 ensure_toast_window_visible 重建分支的注释）。
        // 复活本函数前必须照抄那段 current_foreground + restore_foreground_if_taken
        // 巡检，否则「轻量模式每次弹窗必抢焦点」会从这里无声回归。
        match build_toast_window(&app) {
            Ok(window) => {
                log_info!("toast-win", "create_toast_window: built fresh window");
                attach_toast_diagnostics(&window);
                if let Err(e) = fit_toast_window(&window, &app, true) {
                    log_error!("toast-win", "create_toast_window: fit failed: {}", e);
                }
                window_manager::show_reminder_no_activate(&app, &window);

                tokio::time::sleep(Duration::from_millis(100)).await;
                let route_js = "window.__CATRACE_REMINDER_TYPE__ = 'toast'; window.location.hash = '#/reminder-toast';";
                let _ = window.eval(route_js);
            }
            Err(e) => {
                log_error!("toast-win", "build failed: {}", e);
            }
        }
    });
}

fn try_publish_toast_event(app_handle: &tauri::AppHandle, event: crate::event::BusEvent) -> bool {
    use tauri::Manager;
    log_debug!(
        "toast-win",
        "bus.publish event_type={} kind={} sticky={:?} dedupe={:?}",
        event.event_type,
        event.kind,
        event.sticky,
        event.dedupe_key
    );
    if let Some(bus) = app_handle.try_state::<crate::bus::EventBus>() {
        match bus.inner().publish(event) {
            Ok(_) => true,
            Err(e) => {
                log_error!("toast-win", "bus.publish failed: {}", e);
                false
            }
        }
    } else {
        log_error!("toast-win", "EventBus state missing");
        false
    }
}

/// 弹出「发现新版本」更新通知 Toast。经 Event Bus 下发。
/// 暂时停用：自动检查改为设置图标红点 + 设置页版本行提示，不再弹右下角更新卡片；
/// 保留实现，需要恢复时在 `check_update_and_notify` 里重新接上即可。
#[allow(dead_code)]
pub fn create_update_toast_window(
    app_handle: &tauri::AppHandle,
    version: &str,
    changelog: &str,
) {
    use crate::event::{
        BusEvent, DisplayMode, EventLevel, EventSource, EventStatus,
    };

    let bus_event = BusEvent {
        id: String::new(),
        event_type: "system.update.available".into(),
        source: EventSource::Internal,
        kind: "update".into(),
        display_mode: DisplayMode::Toast,
        level: EventLevel::Info,
        title: String::new(),
        body: String::new(),
        actions: vec![],
        progress: None,
        sticky: Some(true),
        payload: serde_json::json!({
            "version": version,
            "updateBody": changelog,
        }),
        created_at: 0,
        updated_at: 0,
        status: EventStatus::Active,
        revision: 0,
        resolved_at: None,
        resolution: None,
        expires_at: None,
        correlation_id: None,
        dedupe_key: Some(format!("system.update:{version}")),
    };

    if !try_publish_toast_event(app_handle, bus_event) {
        ensure_toast_window_visible(app_handle);
    }
}

#[cfg(test)]
mod tests {
    use super::{
        has_active_toast_events, physical_content_px, rect_covers_monitor,
        should_defer_for_notification_state, FOREGROUND_PATROL_TICKS_MS,
    };

    #[test]
    fn borderless_fullscreen_does_not_defer_but_exclusive_modes_do() {
        // QUNS_BUSY is also returned by borderless fullscreen games/browsers.
        assert!(
            !should_defer_for_notification_state(2, false),
            "QUNS_BUSY without a display mode change = borderless, keep toasts visible"
        );
        assert!(
            should_defer_for_notification_state(2, true),
            "QUNS_BUSY + display mode change = exclusive fullscreen"
        );
        assert!(should_defer_for_notification_state(3, false), "QUNS_RUNNING_D3D_FULL_SCREEN");
        assert!(should_defer_for_notification_state(4, false), "QUNS_PRESENTATION_MODE");
        assert!(!should_defer_for_notification_state(1, false), "QUNS_NOT_PRESENT");
        assert!(!should_defer_for_notification_state(5, false), "QUNS_ACCEPTS_NOTIFICATIONS");
        assert!(!should_defer_for_notification_state(6, false), "QUNS_QUIET_TIME");
        assert!(!should_defer_for_notification_state(7, false), "QUNS_APP");
        assert!(!should_defer_for_notification_state(0, false), "invalid/unknown");
    }

    #[test]
    fn monitor_coverage_check_uses_small_tolerance() {
        let monitor = (0, 0, 2560, 1440);
        assert!(rect_covers_monitor((0, 0, 2560, 1440), monitor));
        assert!(rect_covers_monitor((-1, 0, 2560, 1441), monitor));
        assert!(!rect_covers_monitor((0, 0, 2557, 1440), monitor));
        assert!(!rect_covers_monitor((100, 100, 2560, 1440), monitor));
    }

    #[test]
    fn active_toast_filter_only_matches_toast_display_mode() {
        use crate::event::{BusEvent, DisplayMode, EventLevel, EventSource, EventStatus};
        let base = |display_mode: DisplayMode| BusEvent {
            id: "id".into(),
            event_type: "test.event".into(),
            source: EventSource::Internal,
            kind: "sdk".into(),
            display_mode,
            level: EventLevel::Info,
            title: "t".into(),
            body: String::new(),
            actions: vec![],
            progress: None,
            sticky: None,
            payload: serde_json::json!({}),
            created_at: 0,
            updated_at: 0,
            status: EventStatus::Active,
            revision: 1,
            resolved_at: None,
            resolution: None,
            expires_at: None,
            correlation_id: None,
            dedupe_key: None,
        };
        assert!(!has_active_toast_events(&[]));
        assert!(!has_active_toast_events(&[base(DisplayMode::Popup)]));
        assert!(has_active_toast_events(&[
            base(DisplayMode::Popup),
            base(DisplayMode::Toast)
        ]));
    }

    #[test]
    fn physical_size_matches_dpi_only_when_text_scale_is_default() {
        assert_eq!(physical_content_px(392.0, 1.5, 1.0, 2560), 588);
        assert_eq!(physical_content_px(339.0, 1.5, 1.0, 1528), 509);
    }

    #[test]
    fn physical_size_grows_with_windows_text_scale() {
        // 150% DPI + 125% 文本大小：339 * 1.5 * 1.25 = 635.625 → 636
        assert_eq!(physical_content_px(339.0, 1.5, 1.25, 1528), 636);
        assert_eq!(physical_content_px(392.0, 1.5, 1.25, 2560), 735);
    }

    #[test]
    fn physical_size_clamps_to_work_area() {
        assert_eq!(physical_content_px(2000.0, 1.5, 2.25, 1528), 1528);
    }

    #[test]
    fn patrol_schedule_starts_fast_and_covers_four_seconds() {
        // 首拍要快：抢夺发生到首拍之间用户的键击会落进 Toast，窗口越短损失越小
        assert!(
            FOREGROUND_PATROL_TICKS_MS[0] <= 250,
            "首拍 {}ms 太晚",
            FOREGROUND_PATROL_TICKS_MS[0]
        );
        // 总覆盖 ≥4s：慢机器上 WebView2 控制器初始化完成得晚，巡检要先于它结束
        let total: u64 = FOREGROUND_PATROL_TICKS_MS.iter().sum();
        assert!(total >= 4000, "巡检总覆盖 {total}ms 不足 4s");
        // 间隔严格递增：早期拍密（快追回），后期稀疏（兜底二次抢夺）
        for pair in FOREGROUND_PATROL_TICKS_MS.windows(2) {
            assert!(pair[0] < pair[1], "巡检间隔必须严格递增: {pair:?}");
        }
    }
}
