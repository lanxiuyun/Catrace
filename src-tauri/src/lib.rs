mod activity;
mod bus;
mod db;
mod event;
mod event_http;
mod log;
mod media_audio;
mod mobile_bridge;
mod node_runtime;
mod notification_listener;
mod special_day;
mod plugin_api;
mod plugin_commands;
mod plugin_config;
mod plugin_repository;
mod plugin_sidecar;
mod sidecar;
mod plugin_window;
mod plugins;
mod reminder_toast;
mod report;
mod update;
mod rest_plugin;
mod signal;
mod screen_activity;
mod window_manager;

use std::collections::HashMap;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use active_win_pos_rs::get_active_window;
use base64::Engine;
use chrono::Timelike;
use std::fs;
use std::path::Path;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{Emitter, Manager};
use tokio::time::interval;
// 窗口状态由 tauri-plugin-window-state 自动管理（启动恢复 / 退出保存）

#[cfg(target_os = "macos")]
pub(crate) fn accessibility_permission_granted() -> bool {
    macos_accessibility_client::accessibility::application_is_trusted()
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn accessibility_permission_granted() -> bool {
    true
}

#[tauri::command]
fn get_accessibility_permission_status() -> bool {
    accessibility_permission_granted()
}

#[cfg(target_os = "macos")]
#[tauri::command]
fn request_accessibility_permission() -> bool {
    macos_accessibility_client::accessibility::application_is_trusted_with_prompt()
}

#[cfg(not(target_os = "macos"))]
#[tauri::command]
fn request_accessibility_permission() -> bool {
    true
}

fn start_activity_sampling(
    state: Arc<Mutex<ActivityState>>,
    started: Arc<AtomicBool>,
) {
    // Windows/macOS 直接读系统 idle；Linux 用 X11 / GNOME Wayland idle。
    signal::start_activity_sampling(state, started);
}

const FULLSCREEN_SAMPLE_INTERVAL: Duration = Duration::from_secs(2);
const FULLSCREEN_SAMPLE_SECONDS: u32 = 2;
const FULLSCREEN_SECONDS_CAP: u32 = 60;

fn next_fullscreen_seconds(current: u32, fullscreen_open: bool) -> u32 {
    if fullscreen_open {
        current
            .saturating_add(FULLSCREEN_SAMPLE_SECONDS)
            .min(FULLSCREEN_SECONDS_CAP)
    } else {
        current
    }
}

fn start_fullscreen_sampling(state: Arc<Mutex<ActivityState>>, app_handle: tauri::AppHandle) {
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(FULLSCREEN_SAMPLE_INTERVAL).await;
            let fullscreen_open = window_manager::is_fullscreen_reminder_open(&app_handle);
            if fullscreen_open {
                let mut activity = state.lock().unwrap();
                activity.fullscreen_seconds =
                    next_fullscreen_seconds(activity.fullscreen_seconds, fullscreen_open);
            }
        }
    });
}

// ------------------------------------------------------------------
// 媒体计入活跃检测
// ------------------------------------------------------------------

// ---------- 调试结构体 ----------

#[derive(serde::Serialize)]
struct MediaDebugInfo {
    audio_sessions: Vec<media_audio::AudioSessionInfo>,
    audio_active: bool,
    audio_error: Option<String>,

    focus_window_title: String,
    focus_app_name: String,
    focus_process_path: String,

    media_active: bool,
    external_active: bool,
    active_seconds: u32,
    screen_active: Option<bool>,
    active: bool,
}

// ---------- Windows 媒体检测 ----------

/// Windows：枚举有音频输出的进程，若任一进程不在白名单内，则视为媒体活跃。
/// - 无音频输出 → 不活跃（接受静音看视频被误判为不活跃）。
/// - 有音频输出 → 检查每个音频输出进程自身是否在白名单；
///   任一非白名单进程 → 活跃，全部白名单 → 不活跃。
/// - 音频检测失败 → 未知（不写入来源）。
#[cfg(windows)]
fn is_media_active(whitelist: &[String]) -> Option<bool> {
    media_audio::is_media_audio_active(whitelist).ok()
}

/// 非 Windows：目前尚未实现系统级音频检测，媒体计入活跃暂不可用。
#[cfg(not(windows))]
fn is_media_active(_whitelist: &[String]) -> Option<bool> {
    None
}

#[derive(Default)]
pub struct ActivityState {
    /// 当前分钟累计的活跃秒数（2s 采样命中一次记 2 秒）。
    pub active_seconds: u32,
    /// 最近一次 2s 采样判定为活跃的时刻；用于“此刻是否正在使用”接口。
    pub last_active_sample_at: Option<Instant>,
    /// 当前分钟是否至少成功读取过一次系统 idle。
    pub idle_sampled: bool,
    /// 当前分钟全屏休息提醒累计存在的秒数。
    pub fullscreen_seconds: u32,
    /// 最近一次分钟结算时的媒体活跃结果，供 get_activity_snapshot 复用
    pub media_active_snapshot: bool,
    pub screen: activity::ScreenState,
}

/// 本机此刻是否正在使用（`getNow` 口径）：最近一次 idle 活跃样本 3 秒内有效，
/// 再结合媒体快照、屏幕状态与当前全屏休息窗口。WebView 插件、sidecar 插件和
/// 手机通知「仅在使用电脑时提醒」共用同一口径，不等待分钟累计 15 秒。
pub(crate) fn now_active_at(state: &ActivityState, fullscreen_active: bool, now: Instant) -> bool {
    let input_active = activity::input_is_active_now(state.last_active_sample_at, now);
    activity::resolve_now_active(
        input_active,
        state.media_active_snapshot,
        state.screen.active(),
        fullscreen_active,
    )
}

/// 轻量活跃快照，供休息计时卡片每 2 秒轮询使用。
/// 只读活跃秒数、媒体快照、屏幕与全屏状态，避免会话枚举开销。
#[derive(serde::Serialize)]
struct ActivitySnapshot {
    active_seconds: u32,
    media_active: bool,
    external_active: bool,
    fullscreen_active: bool,
    screen_active: Option<bool>,
}

#[tauri::command]
async fn get_activity_snapshot(
    window: tauri::WebviewWindow,
    activity: tauri::State<'_, Arc<Mutex<ActivityState>>>,
    db: tauri::State<'_, db::Db>,
) -> Result<ActivitySnapshot, String> {
    let fullscreen_active = window_manager::is_fullscreen_reminder_open(window.app_handle());
    let external_active = db
        .get_activity_sources(activity::current_record_timestamp())
        .map(|sources| activity::has_active_plugin_source(&sources))
        .unwrap_or(false);
    let s = activity.lock().unwrap();
    Ok(ActivitySnapshot {
        active_seconds: s.active_seconds,
        // 复用最近一次分钟结算的媒体快照，避免每次轮询重复枚举音频会话
        media_active: s.media_active_snapshot,
        external_active,
        fullscreen_active,
        screen_active: s.screen.active(),
    })
}

use rest_plugin::ReminderState;

// ---------- 提醒窗口数据 ----------

#[derive(Default, serde::Serialize, Clone)]
pub struct ReminderWindowData {
    pub kind: String,
    pub boundary: i64,
    pub title: String,
    pub body: String,
    pub break_minutes: i64,
    pub fullscreen_bg: Option<String>,
    pub fullscreen_opacity: i64,
    pub fullscreen_fit_mode: String,
    pub fullscreen_element_transforms: String,
}

pub type ReminderWindowStore = Arc<Mutex<HashMap<String, ReminderWindowData>>>;

// ---------- i18n helpers ----------

fn tray_show(locale: &str) -> &'static str {
    match locale {
        "zh-CN" => "显示主窗口",
        _ => "Show Main Window",
    }
}

fn tray_quit(locale: &str) -> &'static str {
    match locale {
        "zh-CN" => "退出",
        _ => "Quit",
    }
}

/** 获取媒体检测的实时调试信息，供 Debug 页面展示。
 * 音频会话检测有内部超时保护，均无需额外 spawn_blocking。 */
#[tauri::command]
async fn get_media_debug_info(
    window: tauri::WebviewWindow,
    activity: tauri::State<'_, Arc<Mutex<ActivityState>>>,
    db: tauri::State<'_, db::Db>,
    whitelist: tauri::State<'_, Arc<Mutex<Vec<String>>>>,
) -> Result<MediaDebugInfo, String> {
    let (active_seconds, screen_active) = {
        let s = activity.lock().unwrap();
        (s.active_seconds, s.screen.active())
    };
    let external_sources = db
        .get_activity_sources(activity::current_record_timestamp())
        .unwrap_or_default();
    let external_active = activity::has_active_plugin_source(&external_sources);
    let _locale = db.get_setting("locale", "zh-CN");

    // 获取音频会话信息（Windows），避免长时间持有 state 锁
    let whitelist_clone = whitelist.lock().unwrap().clone();
    let (audio_sessions, audio_active, audio_error) = match media_audio::list_audio_sessions() {
        Ok(mut sessions) => {
            for session in &mut sessions {
                session.whitelisted =
                    media_audio::is_session_whitelisted(session, &whitelist_clone);
            }
            let active = media_audio::is_media_audio_active(&whitelist_clone).unwrap_or(false);
            (sessions, active, None)
        }
        Err(e) => (Vec::new(), false, Some(e)),
    };

    // 获取当前焦点窗口信息（仅用于展示，不再参与媒体活跃判定）
    let (focus_title, focus_app, focus_path) = match get_active_window() {
        Ok(win) => {
            let title = win.title;
            let app_name = win.app_name;
            let process_path = win.process_path.to_string_lossy().to_string();
            (title, app_name, process_path)
        }
        Err(_) => (
            "Unknown".to_string(),
            "Unknown".to_string(),
            "Unknown".to_string(),
        ),
    };

    let media_active = db.get_setting("video_active_enabled", "true") == "true"
        && is_media_active(&whitelist_clone).unwrap_or(false);
    let active = activity::resolve_active_with_sources(
        activity::minute_is_active(active_seconds),
        media_active,
        screen_active,
        &external_sources,
        window_manager::is_fullscreen_reminder_open(window.app_handle()),
    );

    Ok(MediaDebugInfo {
        audio_sessions,
        audio_active,
        audio_error,
        focus_window_title: focus_title,
        focus_app_name: focus_app,
        focus_process_path: focus_path,
        media_active,
        external_active,
        active_seconds,
        screen_active,
        active,
    })
}

/** 获取当前运行平台。 */
#[tauri::command]
fn get_platform() -> &'static str {
    std::env::consts::OS
}

/** 获取「媒体计入活跃」开关状态（默认 true）。
 * 底层 key 仍为 video_active_enabled，以兼容老用户设置。 */
#[tauri::command]
fn get_media_active_enabled(db: tauri::State<db::Db>) -> bool {
    db.get_setting("video_active_enabled", "true") == "true"
}

/** 设置「媒体计入活跃」开关状态。 */
#[tauri::command]
fn set_media_active_enabled(enabled: bool, db: tauri::State<db::Db>) -> Result<(), String> {
    db.set_setting("video_active_enabled", &enabled.to_string())
        .map_err(|e| e.to_string())
}

/** 获取媒体排除白名单文本（一行一个进程名，首次读取时自动初始化默认值）。 */
#[tauri::command]
fn get_media_whitelist_text(db: tauri::State<db::Db>) -> String {
    media_audio::whitelist_to_text(&media_audio::load_whitelist(&db))
}

/** 设置媒体排除白名单文本；空文本视为恢复默认白名单。 */
#[tauri::command]
fn set_media_whitelist_text(
    text: String,
    db: tauri::State<db::Db>,
    state: tauri::State<'_, Arc<Mutex<Vec<String>>>>,
) -> Result<(), String> {
    let mut list = media_audio::parse_whitelist_text(&text);
    if list.is_empty() {
        list = media_audio::default_whitelist();
    }
    media_audio::save_whitelist(&db, &list)?;
    *state.lock().unwrap() = list;
    Ok(())
}

/** 打开日志目录，方便用户打包日志文件反馈问题。 */
#[tauri::command]
fn open_logs_dir() -> Result<(), String> {
    if let Some(dir) = log::logs_dir() {
        tauri_plugin_opener::open_path(dir, None::<&str>)
            .map_err(|e| format!("Failed to open logs dir: {}", e))?;
    }
    Ok(())
}

#[derive(serde::Deserialize)]
struct FrontendLogPayload {
    level: String,
    message: String,
}

/** 接收前端 console 日志并写入同一日志文件。 */
#[tauri::command]
fn log_frontend(payload: FrontendLogPayload) {
    let level = payload.level.as_str();
    match level {
        "error" => log_error!("frontend", "{}", payload.message),
        "warn" => log_warn!("frontend", "{}", payload.message),
        // 前端逐条 console 输出是高频源，默认不落盘
        _ => log_debug!("frontend", "{}", payload.message),
    }
}

/// 切换调用窗口自身的 DevTools（F12 触发，前端各窗口共享入口）。
/// `devtools` feature 在 Cargo.toml 无条件开启，dev/release 均可用；
/// 这三个方法以 `any(debug_assertions, feature = "devtools")` 为编译条件，
/// 若有人移除该 feature，本命令会在 release 构建编译失败（fail-fast），
/// 避免静默失去排查能力。
#[tauri::command]
fn toggle_devtools(window: tauri::WebviewWindow) {
    if window.is_devtools_open() {
        window.close_devtools();
    } else {
        window.open_devtools();
    }
}

/** 获取 Toast 调试模式开关状态（默认 false）。 */
#[tauri::command]
fn get_toast_debug_mode(db: tauri::State<db::Db>) -> bool {
    db.get_setting("toast_debug_mode", "false") == "true"
}

/** 设置 Toast 调试模式开关状态。 */
#[tauri::command]
fn set_toast_debug_mode(
    enabled: bool,
    db: tauri::State<db::Db>,
    app: tauri::AppHandle,
) -> Result<(), String> {
    db.set_setting("toast_debug_mode", &enabled.to_string())
        .map_err(|e| e.to_string())?;

    // 通过 Tauri 事件广播状态变更，Toast 窗口前端监听并实时更新背景
    app.emit("catrace-toast-debug-changed", enabled)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn get_today_stats(db: tauri::State<db::Db>) -> Result<serde_json::Value, String> {
    let (active, rest) = db.get_today_stats().map_err(|e| e.to_string())?;
    Ok(serde_json::json!({ "active_minutes": active, "rest_minutes": rest }))
}

#[tauri::command]
fn get_today_records(db: tauri::State<db::Db>) -> Result<Vec<(i64, bool)>, String> {
    let start_of_day = chrono::Local::now()
        .date_naive()
        .and_hms_opt(0, 0, 0)
        .unwrap()
        .and_local_timezone(chrono::Local)
        .unwrap()
        .timestamp();
    db.get_records_since(start_of_day)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn get_app_stats(db: tauri::State<db::Db>) -> Result<Vec<(String, i64)>, String> {
    db.get_app_stats().map_err(|e| e.to_string())
}

#[tauri::command]
fn get_silent_start(db: tauri::State<db::Db>) -> bool {
    db.get_setting("silent_start", "false") == "true"
}

#[tauri::command]
fn set_silent_start(enabled: bool, db: tauri::State<db::Db>) -> Result<(), String> {
    db.set_setting("silent_start", &enabled.to_string())
        .map_err(|e| e.to_string())
}

const LIGHTWEIGHT_MODE_KEY: &str = "lightweight_mode";

/// 轻量模式开关（默认 false）。使用点现读 settings 表，切换后即时生效。
fn lightweight_mode_enabled(app: &tauri::AppHandle) -> bool {
    app.state::<db::Db>()
        .get_setting(LIGHTWEIGHT_MODE_KEY, "false")
        == "true"
}

#[tauri::command]
fn get_lightweight_mode(db: tauri::State<db::Db>) -> bool {
    db.get_setting(LIGHTWEIGHT_MODE_KEY, "false") == "true"
}

#[tauri::command]
fn set_lightweight_mode(enabled: bool, db: tauri::State<db::Db>) -> Result<(), String> {
    db.set_setting(LIGHTWEIGHT_MODE_KEY, &enabled.to_string())
        .map_err(|e| e.to_string())
}

/** 获取「隐藏统计面板」开关状态（默认 false）。 */
#[tauri::command]
fn get_hide_stats(db: tauri::State<db::Db>) -> bool {
    db.get_setting("hide_stats", "false") == "true"
}

/** 设置「隐藏统计面板」开关状态。 */
#[tauri::command]
fn set_hide_stats(enabled: bool, db: tauri::State<db::Db>) -> Result<(), String> {
    db.set_setting("hide_stats", &enabled.to_string())
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn show_main_window(app_handle: tauri::AppHandle) -> Result<(), String> {
    show_or_rebuild_main_window(&app_handle);
    Ok(())
}

#[tauri::command]
fn hide_main_window(app_handle: tauri::AppHandle) -> Result<(), String> {
    if let Some(window) = app_handle.get_webview_window("main") {
        window.hide().map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// 挂主窗事件：关闭时按「轻量模式」分流——普通模式拦截关闭、隐藏到托盘（原行为）；
/// 轻量模式放行关闭让窗口销毁，销毁前保存窗口几何供重建时恢复。
/// 主窗重建后必须重新挂这套回调，setup 与 show_or_rebuild_main_window 共用。
fn attach_main_window_events(app: &tauri::AppHandle, window: &tauri::WebviewWindow) {
    use tauri_plugin_window_state::{AppHandleExt, StateFlags};
    let app = app.clone();
    window.on_window_event(move |event| {
        if let tauri::WindowEvent::CloseRequested { api, .. } = event {
            if lightweight_mode_enabled(&app) {
                // 轻量模式：放行关闭（窗口随之销毁），先落盘窗口几何
                let _ = app.save_window_state(StateFlags::all());
                return;
            }
            api.prevent_close();
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.hide();
            }
        }
    });
}

/// 显示主窗口；轻量模式下主窗可能已被销毁，此时异步重建。
/// 不能同步 build：Windows 上在事件回调里建 WebView 会阻塞主事件循环
/// （同 reminder_toast 的重建先例）。
pub(crate) fn show_or_rebuild_main_window(app: &tauri::AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.set_focus();
        return;
    }
    log_info!("main-win", "main window missing, rebuilding (lightweight mode)");
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        // 镜像 tauri.conf.json 中 main 窗的配置（label 默认 "main"）。
        // 必须先隐藏创建、再 show：与插件后台窗同款（plugin_window.rs）。创建期
        // 立即可见会卡死主线程（白屏未响应，2026-09-28 实测）；位置/尺寸由
        // window-state 插件在 on_window_ready 自动恢复，这里不要手动 restore。
        let builder = tauri::WebviewWindowBuilder::new(
            &app,
            "main",
            tauri::WebviewUrl::App("index.html".into()),
        )
        .title("Catrace")
        .inner_size(800.0, 600.0)
        .min_inner_size(800.0, 600.0)
        .visible(false);
        match builder.build() {
            Ok(window) => {
                log_info!("main-win", "main window built, showing");
                attach_main_window_events(&app, &window);
                let _ = window.show();
                let _ = window.set_focus();
                log_info!("main-win", "main window rebuilt");
            }
            Err(e) => {
                log_error!("main-win", "rebuild main window failed: {}", e);
            }
        }
    });
}

#[tauri::command]
fn get_locale(db: tauri::State<db::Db>) -> Option<String> {
    let val = db.get_setting("locale", "");
    if val.is_empty() {
        None
    } else {
        Some(val)
    }
}

#[tauri::command]
fn set_locale(locale: String, db: tauri::State<db::Db>) -> Result<(), String> {
    db.set_setting("locale", &locale).map_err(|e| e.to_string())
}

// ---------- 提醒模式与自定义文本 ----------

#[tauri::command]
fn get_reminder_mode(db: tauri::State<db::Db>) -> String {
    let mode = db.get_setting("reminder_mode", "toast");
    if mode == "fullscreen" {
        mode
    } else {
        // popup 已下线，遗留值按 toast
        "toast".to_string()
    }
}

#[tauri::command]
fn set_reminder_mode(mode: String, db: tauri::State<db::Db>) -> Result<(), String> {
    let mode = if mode == "fullscreen" {
        mode
    } else {
        "toast".into()
    };
    db.set_setting("reminder_mode", &mode)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn get_reminder_text(app: tauri::AppHandle) -> serde_json::Value {
    let title = plugin_config::get_plugin_config_entry(&app, "rest", "title")
        .ok()
        .flatten()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_default();
    let body = plugin_config::get_plugin_config_entry(&app, "rest", "body")
        .ok()
        .flatten()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_default();
    serde_json::json!({ "title": title, "body": body })
}

#[tauri::command]
fn set_reminder_text(title: String, body: String, app: tauri::AppHandle) -> Result<(), String> {
    plugin_config::set_plugin_config_entry(&app, "rest", "title".into(), title.into())?;
    plugin_config::set_plugin_config_entry(&app, "rest", "body".into(), body.into())
}

// ------------------------------------------------------------------

/// 解析 data URL，返回 (扩展名, 解码后的二进制数据)
fn parse_data_url(data_url: &str) -> Option<(String, Vec<u8>)> {
    let rest = data_url.strip_prefix("data:")?;
    let comma_idx = rest.find(',')?;
    let meta = &rest[..comma_idx];
    let b64_data = &rest[comma_idx + 1..];

    let mime = meta.split(';').next()?;
    let ext = match mime {
        "image/jpeg" => "jpg",
        "image/png" => "png",
        "image/gif" => "gif",
        "image/webp" => "webp",
        "image/svg+xml" => "svg",
        _ => "png",
    };

    let padded = match b64_data.len() % 4 {
        2 => format!("{}==", b64_data),
        3 => format!("{}=", b64_data),
        _ => b64_data.to_string(),
    };
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(&padded)
        .ok()?;
    Some((ext.to_string(), decoded))
}

/// 将 data URL 保存为磁盘文件，返回文件路径
fn save_bg_image_to_disk(app_data_dir: &Path, data_url: &str) -> Result<String, String> {
    let (ext, bytes) =
        parse_data_url(data_url).ok_or_else(|| "Invalid data URL format".to_string())?;

    let bg_dir = app_data_dir.join("bg");
    fs::create_dir_all(&bg_dir).map_err(|e| e.to_string())?;

    remove_bg_image_from_disk(app_data_dir);

    let file_path = bg_dir.join(format!("fullscreen_bg.{}", ext));
    fs::write(&file_path, &bytes).map_err(|e| e.to_string())?;

    Ok(file_path.to_string_lossy().to_string())
}

/// 默认背景图编译进二进制，写入 app_data_dir/bg/，返回文件路径
fn ensure_default_bg(app_data_dir: &Path) -> Result<String, String> {
    let bg_dir = app_data_dir.join("bg");
    fs::create_dir_all(&bg_dir).map_err(|e| e.to_string())?;
    let dest = bg_dir.join("fullscreen_bg.png");
    if !dest.exists() {
        let bytes = include_bytes!("../assets/catrace.png");
        fs::write(&dest, bytes).map_err(|e| e.to_string())?;
    }
    Ok(dest.to_string_lossy().to_string())
}

/// 删除磁盘上的背景图文件（只删文件，保留目录）
fn remove_bg_image_from_disk(app_data_dir: &Path) {
    let bg_dir = app_data_dir.join("bg");
    if bg_dir.exists() {
        if let Ok(entries) = fs::read_dir(&bg_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_file() {
                    if let Err(e) = fs::remove_file(&path) {
                        log_error!("bg", "failed to delete {}: {}", path.display(), e);
                    }
                }
            }
        }
    }
}

/// 将磁盘上的图片文件读取为 data URL
fn file_path_to_data_url(file_path: &str) -> Option<String> {
    let path = Path::new(file_path);
    if !path.exists() {
        log_warn!("bg", "file does NOT exist: {}", file_path);
        return None;
    }
    let bytes = fs::read(path).ok()?;
    let ext = path.extension()?.to_str()?;
    let mime = match ext {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        _ => "image/png",
    };
    let encoded = base64::engine::general_purpose::STANDARD.encode(&bytes);
    Some(format!("data:{};base64,{}", mime, encoded))
}

/// 将 DB 中存储的 bg 值（文件路径或 data URL）解析为 data URL
pub(crate) fn resolve_bg_for_frontend(raw: &str) -> Option<String> {
    if raw.is_empty() {
        None
    } else if raw.starts_with("data:") {
        Some(raw.to_string())
    } else {
        file_path_to_data_url(raw)
    }
}

#[tauri::command]
fn get_fullscreen_settings(db: tauri::State<db::Db>) -> serde_json::Value {
    let bg = db.get_setting("fullscreen_bg_image", "");
    let opacity: i64 = db
        .get_setting("fullscreen_opacity", "80")
        .parse()
        .unwrap_or(80);
    let fit_mode = db.get_setting("fullscreen_fit_mode", "contain");
    let element_transforms = db.get_setting("fullscreen_element_transforms", "");
    let bg_data_url = resolve_bg_for_frontend(&bg).unwrap_or_default();
    serde_json::json!({
        "bg_image": bg_data_url,
        "opacity": opacity,
        "fit_mode": fit_mode,
        "element_transforms": element_transforms,
    })
}

fn validate_fullscreen_settings(opacity: i64, fit_mode: &str) -> Result<(), String> {
    if !(0..=100).contains(&opacity) {
        return Err("opacity must be between 0 and 100".into());
    }
    if !matches!(fit_mode, "contain" | "cover" | "fill") {
        return Err("fit_mode must be one of contain, cover, fill".into());
    }
    Ok(())
}

#[tauri::command]
fn set_fullscreen_settings(
    bg_image: String,
    opacity: i64,
    fit_mode: String,
    element_transforms: String,
    db: tauri::State<db::Db>,
    app_handle: tauri::AppHandle,
) -> Result<(), String> {
    validate_fullscreen_settings(opacity, &fit_mode)?;

    let app_data_dir = app_handle
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?;

    if bg_image.is_empty() {
        remove_bg_image_from_disk(&app_data_dir);
        // 恢复默认背景图（bundled catrace.png）
        match ensure_default_bg(&app_data_dir) {
            Ok(default_path) => {
                db.set_setting("fullscreen_bg_image", &default_path)
                    .map_err(|e| e.to_string())?;
            }
            Err(e) => {
                log_error!("bg", "ensure_default_bg failed: {}, clearing setting", e);
                db.set_setting("fullscreen_bg_image", "")
                    .map_err(|e| e.to_string())?;
            }
        }
    } else if bg_image.starts_with("data:") {
        let file_path = save_bg_image_to_disk(&app_data_dir, &bg_image)?;
        db.set_setting("fullscreen_bg_image", &file_path)
            .map_err(|e| e.to_string())?;
    } else {
        db.set_setting("fullscreen_bg_image", &bg_image)
            .map_err(|e| e.to_string())?;
    }

    db.set_setting("fullscreen_opacity", &opacity.to_string())
        .map_err(|e| e.to_string())?;
    db.set_setting("fullscreen_fit_mode", &fit_mode)
        .map_err(|e| e.to_string())?;
    // 空字符串表示调用方不想修改元素变换（如 Settings.vue 只改背景/透明度/填充模式），
    // 此时保留已有值，避免覆盖用户在 ReminderFullscreen.vue 中调整的位置/缩放/旋转。
    if !element_transforms.is_empty() {
        db.set_setting("fullscreen_element_transforms", &element_transforms)
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
fn get_reminder_data(
    label: String,
    store: tauri::State<ReminderWindowStore>,
) -> Option<ReminderWindowData> {
    store.lock().unwrap().get(&label).cloned()
}

#[tauri::command]
fn close_reminder_window(
    label: String,
    app_handle: tauri::AppHandle,
) -> Result<(), String> {
    log_debug!(
        "toast-win",
        "close_reminder_window[{}] called (前端生命周期结束)",
        label
    );
    if window_manager::is_fullscreen_window_label(&label) {
        window_manager::close_fullscreen_windows(&app_handle);
        return Ok(());
    }
    if let Some(window) = app_handle.get_webview_window(&label) {
        // 轻量模式：Toast 卡片清空后直接销毁窗口，下次通知按需重建；
        // 其余情况（popup、普通模式）复用窗口，隐藏而非关闭，避免下次创建时抢焦点
        if label == window_manager::TOAST_WINDOW_LABEL && lightweight_mode_enabled(&app_handle) {
            log_info!("toast-win", "close_reminder_window[{}] destroying (lightweight mode)", label);
            reminder_toast::request_destroy_toast_window(&app_handle);
        } else if label == window_manager::TOAST_WINDOW_LABEL
            || label == window_manager::POPUP_WINDOW_LABEL
        {
            log_info!("toast-win", "close_reminder_window[{}] hiding (reuse)", label);
            window_manager::set_window_active_mode_internal(&window, false);
            window_manager::hide_window_internal(&app_handle, &window);
            if label == window_manager::TOAST_WINDOW_LABEL {
                reminder_toast::reset_toast_content_size();
            }
            let visible_after = window
                .is_visible()
                .unwrap_or(false);
            log_debug!(
                "toast-win",
                "close_reminder_window[{}] hide returned, tao is_visible={}",
                label,
                visible_after
            );
        } else {
            let r = window.close();
            log_debug!(
                "toast-win",
                "close_reminder_window[{}] window.close() ok={}",
                label,
                r.is_ok()
            );
            r.map_err(|e| e.to_string())?;
        }
    } else {
        log_warn!(
            "toast-win",
            "close_reminder_window[{}] window NOT FOUND (已被销毁?)",
            label
        );
    }
    Ok(())
}

/// 独立全屏窗：先落到指定监视器原点，再 OS fullscreen（含任务栏）。不走 toast 的 SetWindowPos。
fn enter_fullscreen_on_monitor(window: &tauri::WebviewWindow, x: i32, y: i32) {
    log_info!("fullscreen-win", "enter fullscreen monitor=({},{})", x, y);
    // 先退出全屏才能正确移动窗口到目标监视器，再重新进入全屏。
    let _ = window.set_fullscreen(false);
    let _ = window.set_position(tauri::Position::Physical(tauri::PhysicalPosition { x, y }));
    let _ = window.set_fullscreen(true);
}

pub(crate) fn create_fullscreen_window(
    app_handle: &tauri::AppHandle,
    boundary: i64,
    title: &str,
    body: &str,
    break_minutes: i64,
    fullscreen_bg: Option<String>,
    fullscreen_opacity: i64,
    fullscreen_fit_mode: String,
    fullscreen_element_transforms: String,
    store: &ReminderWindowStore,
) {
    let data = ReminderWindowData {
        kind: "rest".to_string(),
        boundary,
        title: title.to_string(),
        body: body.to_string(),
        break_minutes,
        fullscreen_bg,
        fullscreen_opacity,
        fullscreen_fit_mode,
        fullscreen_element_transforms,
    };
    store
        .lock()
        .unwrap()
        .insert(window_manager::FULLSCREEN_DATA_KEY.to_string(), data);

    window_manager::close_fullscreen_windows(app_handle);

    let origins: Vec<(i32, i32)> = match app_handle.available_monitors() {
        Ok(monitors) => monitors
            .iter()
            .map(|monitor| {
                let pos = monitor.position();
                (pos.x, pos.y)
            })
            .collect(),
        Err(e) => {
            log_error!("fullscreen-win", "available_monitors failed: {}", e);
            Vec::new()
        }
    };
    let placements = window_manager::fullscreen_placements(&origins);
    let focus_label = reminder_toast::resolve_cursor_monitor(app_handle)
        .ok()
        .and_then(|monitor| {
            let pos = monitor.position();
            placements
                .iter()
                .find(|p| p.x == pos.x && p.y == pos.y)
                .map(|p| p.label.clone())
        })
        .or_else(|| placements.first().map(|p| p.label.clone()));

    let app = app_handle.clone();
    tauri::async_runtime::spawn(async move {
        let mut focus_window = None;
        for placement in placements {
            let builder = tauri::WebviewWindowBuilder::new(
                &app,
                &placement.label,
                tauri::WebviewUrl::App("index.html#/reminder-fullscreen".into()),
            )
            .title("Catrace")
            .fullscreen(true)
            .decorations(false)
            .always_on_top(true)
            .skip_taskbar(true)
            .resizable(false);

            match builder.build() {
                Ok(window) => {
                    log_info!(
                        "fullscreen-win",
                        "fullscreen window built label={} boundary={}",
                        placement.label,
                        boundary
                    );
                    enter_fullscreen_on_monitor(&window, placement.x, placement.y);
                    if focus_label.as_deref() == Some(placement.label.as_str()) {
                        focus_window = Some(window);
                    }
                }
                Err(e) => {
                    log_error!(
                        "fullscreen-win",
                        "build failed label={}: {}",
                        placement.label,
                        e
                    );
                }
            }
        }
        if let Some(window) = focus_window {
            let _ = window.set_focus();
        }
    });
}

// ------------------------------------------------------------------
// 自动更新检查
// ------------------------------------------------------------------

// 自动检查已移到主窗前端（`useAppUpdateCheck`）：发现新版本只标记侧栏「设置」红点并在
// 设置页软件版本行显示新版号，不再弹出右下角更新 Toast。旧的
// `check_update_and_notify` + `reminder_toast::create_update_toast_window` 保留实现，
// 需要恢复右下角更新卡片时再重新接上。

// ------------------------------------------------------------------
// 主入口
// ------------------------------------------------------------------

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let state = Arc::new(Mutex::new(ActivityState::default()));
    let reminder_state = Arc::new(Mutex::new(ReminderState::default()));
    let activity_sampling_started = Arc::new(AtomicBool::new(false));

    let reminder_state_clone = reminder_state.clone();

    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(window_manager::init())
        .plugin(
            tauri_plugin_window_state::Builder::new()
                // Toast manages its own geometry and visibility; restoring state calls set_focus().
                .with_denylist(&[window_manager::TOAST_WINDOW_LABEL])
                .build(),
        )
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec!["--autostart"]),
        ))
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_store::Builder::new().build())
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            // 单例模式：用户尝试启动第二个实例时聚焦主窗口；轻量模式下主窗
            // 可能已销毁，走重建路径
            show_or_rebuild_main_window(app);
        }))
        .setup(move |app| {
            let settle_state = state.clone();

            // 初始化统一日志系统（写入本地文件）
            let app_data_dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&app_data_dir)?;
            log::init(&app_data_dir);

            // 便携 Node 运行时目录（app_data/runtime/node）：sidecar 解析与
            // 子进程 PATH 都会包含它；Windows 下 node.exe 在目录根，Unix 在 bin/
            {
                let rt = node_runtime::runtime_dir(app.app_handle());
                if let Some(rt) = rt {
                    sidecar::register_managed_bin_dirs(vec![rt.clone(), rt.join("bin")]);
                }
            }

            // 初始化数据库
            let db_path = app_data_dir.join("catrace.db");
            let db = db::Db::new(&db_path).expect("Failed to initialize database");

            // 初始化事件总线
            let event_bus = crate::bus::EventBus::new(app.app_handle().clone());
            app.manage(event_bus);

            // External plugins (local app_data_dir/plugins)
            let plugin_mgr = plugins::PluginManager::new();
            let plugin_windows = plugin_window::PluginWindowManager::new();
            let plugin_sidecars = plugin_sidecar::PluginSidecarManager::new();
            plugins::initial_scan(app.app_handle(), &plugin_mgr);
            app.manage(plugin_mgr.clone());
            app.manage(plugin_windows.clone());
            app.manage(plugin_sidecars.clone());

            // Signal 采集内核（前台 1Hz；活跃判定优先读系统 idle，不依赖键鼠监听）
            let signal_core = Arc::new(signal::SignalCore::new());
            app.manage(signal_core.clone());
            signal::start_foreground_sampling(signal_core.clone());

            // 加载媒体排除白名单（Windows 音频检测使用）
            let media_whitelist = Arc::new(Mutex::new(media_audio::load_whitelist(&db)));
            app.manage(media_whitelist.clone());

            // 首次启动：将 bundled catrace.png 复制为默认全屏背景
            {
                let current_bg = db.get_setting("fullscreen_bg_image", "");
                if current_bg.is_empty() {
                    match ensure_default_bg(&app_data_dir) {
                        Ok(default_path) => {
                            let _ = db.set_setting("fullscreen_bg_image", &default_path);
                        }
                        Err(e) => log_error!("startup", "ensure_default_bg failed: {}", e),
                    }
                }
            }

            // 上报应用启动事件到 UpgradeLink
            report::spawn_report_app_start(app.app_handle().clone(), db.clone());

            let store: ReminderWindowStore = Arc::new(Mutex::new(HashMap::new()));
            app.manage(db.clone());
            app.manage(reminder_state_clone.clone());
            app.manage(state.clone());
            screen_activity::start(state.clone(), &db);
            app.manage(store.clone());
            app.manage(Arc::new(rest_plugin::NotificationTestState::new()));

            // Plugin commands depend on Db and ActivityState, so start background windows only
            // after all command state has been managed. Never build WebViews inside setup:
            // on Windows that can block the main event loop before startup completes.
            plugin_windows.schedule_sync(app.app_handle().clone(), plugin_mgr.clone());
            plugin_sidecars.schedule_sync(app.app_handle().clone(), plugin_mgr.clone());

            start_activity_sampling(
                state.clone(),
                activity_sampling_started.clone(),
            );
            start_fullscreen_sampling(state.clone(), app.app_handle().clone());

            // 预创建 Toast 窗口（隐藏），避免通知到达时动态创建抢焦点；
            // 轻量模式下不预创建，首次通知到达时按需重建
            if !lightweight_mode_enabled(app.app_handle()) {
                reminder_toast::prepare_toast_window(app.app_handle());
            }

            // Fullscreen games bypass desktop composition: defer toasts until the game exits
            let fullscreen_guard_bus = app.state::<crate::bus::EventBus>().inner().clone();
            reminder_toast::start_fullscreen_toast_guard(app.app_handle().clone(), fullscreen_guard_bus);

            // Event SDK HTTP API (127.0.0.1:26526) — external publish/update/resolve
            let event_bus_for_http = app.state::<crate::bus::EventBus>().inner().clone();
            let plugin_mgr_for_http = app.state::<plugins::PluginManager>().inner().clone();
            event_http::start_server(event_bus_for_http, db.clone(), plugin_mgr_for_http);

            // Mobile companion bridge (0.0.0.0:26527): phone pairing, notifications and replies
            let mobile_bus = app.state::<crate::bus::EventBus>().inner().clone();
            let mobile_activity_db = db.clone();
            let mobile_active_state = state.clone();
            let mobile_active_app = app.app_handle().clone();
            let mobile_state = mobile_bridge::BridgeInner::new(
                db.clone(),
                mobile_bridge::tauri_config_store(app.app_handle().clone()),
                mobile_bridge::bus_publisher(mobile_bus, app.app_handle().clone()),
                Arc::new(move || mobile_bridge::record_phone_activity(&mobile_activity_db)),
                Arc::new(move || {
                    let fullscreen_active =
                        window_manager::is_fullscreen_reminder_open(&mobile_active_app);
                    let guard = mobile_active_state.lock().unwrap_or_else(|e| e.into_inner());
                    now_active_at(&guard, fullscreen_active, Instant::now())
                }),
            );
            app.manage(mobile_state);

            // Windows 系统通知转发：设置开启时恢复监听（UserNotificationListener）
            app.manage(notification_listener::NotificationForwardState::default());
            // 按当前开关把系统的通知横幅状态对齐一次：开启接管就抑制，否则还原
            // （上次非正常退出留下的改动也能在这里自愈）
            if let Err(e) = notification_listener::reconcile_takeover(&db) {
                log_warn!("notification", "startup reconcile failed: {}", e);
            }
            #[cfg(windows)]
            notification_listener::maybe_start(app.app_handle(), &db);

            // 每分钟结算一次（在每分钟的00秒触发）
            let db_clone = db.clone();
            let app_handle = app.app_handle().clone();
            let reminder_state_for_settle = reminder_state_clone.clone();
            let store_for_settle = store.clone();
            let media_whitelist_for_settle = media_whitelist.clone();
            let signal_for_settle = signal_core.clone();
            let event_bus_for_settle = app.state::<crate::bus::EventBus>().inner().clone();
            tauri::async_runtime::spawn(async move {
                // 计算距离下一个整分钟还有多少秒
                let now = chrono::Local::now();
                let seconds_until_next_minute = 60 - now.second();
                tokio::time::sleep(Duration::from_secs(seconds_until_next_minute as u64)).await;

                let mut minute = interval(Duration::from_secs(60));
                loop {
                    minute.tick().await;
                    // 在获取 settle_state 锁之前，先完成所有可能阻塞的系统调用。
                    // 如果 is_media_active() 卡住，不会阻塞 idle 采样线程。
                    // 前台应用改由 signal 1Hz 采样，settle 不再同步 get_active_window。
                    let media_enabled =
                        db_clone.get_setting("video_active_enabled", "true") == "true";
                    let media_active = if media_enabled {
                        let whitelist = media_whitelist_for_settle.lock().unwrap().clone();
                        is_media_active(&whitelist)
                    } else {
                        None
                    };
                    let is_fullscreen_now =
                        window_manager::is_fullscreen_reminder_open(&app_handle);
                    let observed_at = chrono::Local::now().timestamp();
                    let timestamp = observed_at / 60 * 60;

                    // Drain completed signal minutes; use dominant app for this settle row.
                    let process_name =
                        signal::persist_drained(&db_clone, &signal_for_settle, timestamp)
                            .filter(|s| !s.is_empty())
                            .unwrap_or_else(|| "unknown".to_string());

                    // 先短暂取出并清零活跃秒数，同时保存媒体/全屏快照，
                    // 后续写 DB、提醒、Toast 都不再持有 ActivityState 锁。
                    // 避免 Toast 定位读取同一个锁导致死锁。
                    let (active_seconds, screen_active, idle_sampled, fullscreen_seconds) = {
                        let mut s = settle_state.lock().unwrap();
                        let active_seconds = s.active_seconds;
                        s.active_seconds = 0;
                        let idle_sampled = s.idle_sampled;
                        s.idle_sampled = false;
                        let fullscreen_seconds = s.fullscreen_seconds;
                        s.fullscreen_seconds = 0;
                        // 保存媒体快照，供 get_activity_snapshot 复用，避免前端轮询重复枚举音频会话
                        s.media_active_snapshot = media_active.unwrap_or(false);
                        (
                            active_seconds,
                            s.screen.active(),
                            idle_sampled,
                            fullscreen_seconds,
                        )
                    };

                    // 先落本地来源；外部插件来源已经按同一分钟写入。最终活跃
                    // 只从来源表融合，避免结算层再维护一套优先级。
                    let input_active = activity::minute_is_active(active_seconds);
                    let mut local_sources = Vec::with_capacity(3);
                    if idle_sampled {
                        local_sources.push((activity::SOURCE_INPUT, input_active));
                    }
                    if let Some(media_active) = media_active {
                        local_sources.push((activity::SOURCE_MEDIA, media_active));
                    }
                    if let Some(screen_active) = screen_active {
                        local_sources.push((activity::SOURCE_SCREEN, screen_active));
                    }
                    for (source, source_active) in local_sources {
                        if let Err(e) = db_clone.upsert_activity_source(
                            timestamp,
                            source,
                            source_active,
                            observed_at,
                        ) {
                            log_error!("db", "Failed to write activity source {source}: {e}");
                        }
                    }
                    let fullscreen_gate = activity::fullscreen_gate_applies(fullscreen_seconds);
                    if fullscreen_gate {
                        if let Err(e) = db_clone.upsert_activity_source(
                            timestamp,
                            activity::SOURCE_FULLSCREEN,
                            true,
                            observed_at,
                        ) {
                            log_error!("db", "Failed to write fullscreen activity gate: {e}");
                        }
                    }
                    let active = match db_clone.settle_record_from_sources(timestamp, &process_name)
                    {
                        Ok(Some(active)) => active,
                        Ok(None) => {
                            log_debug!(
                                "settle",
                                "no activity sources (idle_sampled={idle_sampled}, media_available={}); leaving minute unknown",
                                media_active.is_some()
                            );
                            continue;
                        }
                        Err(e) => {
                            log_error!("db", "Failed to settle activity sources: {e}");
                            continue;
                        }
                    };
                    // 逐分钟结算属高频诊断细节，降为 debug；活跃/休息的可见信号走 reminder/bus
                    log_debug!(
                        "settle",
                        "active_seconds={} media={:?} screen={:?} fullscreen_seconds={} fullscreen_gate={} fscreen_now={} active={}",
                        active_seconds,
                        media_active,
                        screen_active,
                        fullscreen_seconds,
                        fullscreen_gate,
                        is_fullscreen_now,
                        active
                    );
                    let locale = db_clone.get_setting("locale", "zh-CN");
                    rest_plugin::on_minute_settled(
                        active,
                        &app_handle,
                        &reminder_state_for_settle,
                        &locale,
                        &db_clone,
                        &store_for_settle,
                        is_fullscreen_now,
                        &event_bus_for_settle,
                    );

                    // 特殊日彩蛋（6–20 点且当天未弹过时弹出一次）
                    if active {
                        special_day::show_special_day_notification(
                            &app_handle,
                            &locale,
                            &db_clone,
                        );
                    }
                }
            });

            // 主窗口：静默启动时隐藏（轻量模式下直接销毁，界面完全不驻留）；
            // 关闭行为按「轻量模式」开关分流，见 attach_main_window_events
            let window = app.get_webview_window("main").unwrap();
            let args: Vec<String> = std::env::args().collect();
            let is_autostart = args.contains(&"--autostart".to_string());
            let silent_start = db.get_setting("silent_start", "false") == "true";
            if is_autostart && silent_start {
                if lightweight_mode_enabled(app.app_handle()) {
                    let handle = app.app_handle().clone();
                    tauri::async_runtime::spawn(async move {
                        if let Some(w) = handle.get_webview_window("main") {
                            log_info!("main-win", "autostart silent: destroying main window (lightweight mode)");
                            let _ = w.destroy();
                        }
                    });
                } else {
                    let _ = window.hide();
                }
            }

            attach_main_window_events(app.app_handle(), &window);

            // 系统托盘：先移除可能已存在的旧图标，防止重复创建
            let _ = app.remove_tray_by_id("main");

            let locale = db.get_setting("locale", "zh-CN");
            let show_i = MenuItem::with_id(app, "show", tray_show(&locale), true, None::<&str>)?;
            let quit_i = MenuItem::with_id(app, "quit", tray_quit(&locale), true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&show_i, &quit_i])?;
            let _tray = TrayIconBuilder::with_id("main")
                .icon(app.default_window_icon().unwrap().clone())
                .menu(&menu)
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "show" => {
                        show_or_rebuild_main_window(app);
                    }
                    "quit" => app.exit(0),
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let tauri::tray::TrayIconEvent::DoubleClick { .. } = event {
                        show_or_rebuild_main_window(tray.app_handle());
                    }
                })
                .build(app)?;

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            rest_plugin::get_config,
            rest_plugin::set_rest_plugin_enabled,
            rest_plugin::set_config,
            rest_plugin::skip_reminder,
            rest_plugin::snooze_reminder,
            get_silent_start,
            set_silent_start,
            get_lightweight_mode,
            set_lightweight_mode,
            get_hide_stats,
            set_hide_stats,
            get_locale,
            set_locale,
            crate::update::get_update_source,
            crate::update::set_update_source,
            crate::update::check_app_update,
            crate::update::install_app_update,
            get_platform,
            get_accessibility_permission_status,
            request_accessibility_permission,
            node_runtime::get_node_runtime_status,
            node_runtime::install_node_runtime,
            get_media_active_enabled,
            set_media_active_enabled,
            screen_activity::get_screen_activity_status,
            screen_activity::set_screen_active_enabled,
            get_media_whitelist_text,
            set_media_whitelist_text,
            get_toast_debug_mode,
            set_toast_debug_mode,
            open_logs_dir,
            log_frontend,
            show_main_window,
            hide_main_window,
            get_today_stats,
            get_today_records,
            get_app_stats,
            rest_plugin::test_notification,
            rest_plugin::start_notification_test,
            rest_plugin::stop_notification_test,
            get_media_debug_info,
            get_activity_snapshot,
            rest_plugin::dismiss_rest_timer,
            get_reminder_mode,
            set_reminder_mode,
            get_reminder_text,
            set_reminder_text,
            get_fullscreen_settings,
            set_fullscreen_settings,
            get_reminder_data,
            close_reminder_window,
            window_manager::set_window_active_mode,
            window_manager::prepare_window_activation,
            reminder_toast::set_toast_content_size,
            crate::bus::publish_event,
            crate::bus::update_event,
            crate::bus::resolve_event,
            crate::bus::resolve_event_action,
            crate::bus::get_active_events,
            event_http::get_event_sdk_status,
            event_http::set_event_sdk_enabled,
            event_http::rotate_event_sdk_token,
            mobile_bridge::get_mobile_bridge_status,
            mobile_bridge::set_mobile_bridge_enabled,
            mobile_bridge::discover_mobile_phones,
            mobile_bridge::send_mobile_pair_invite,
            mobile_bridge::get_mobile_pair_requests,
            mobile_bridge::respond_mobile_pair_request,
            mobile_bridge::update_mobile_bridge_config,
            mobile_bridge::update_mobile_notification_settings,
            mobile_bridge::block_mobile_app,
            mobile_bridge::block_mobile_title,
            mobile_bridge::clear_mobile_chat_history,
            mobile_bridge::get_mobile_thread_messages,
            mobile_bridge::remove_mobile_device,
            mobile_bridge::rotate_mobile_bridge_token,
            mobile_bridge::send_mobile_bridge_otp_test,
            mobile_bridge::write_clipboard_text,
            mobile_bridge::reply_mobile_bridge,
            notification_listener::get_notification_forward_status,
            notification_listener::set_notification_forward_enabled,
            notification_listener::set_notification_takeover_enabled,
            notification_listener::open_notification_permission_settings,
            notification_listener::trigger_notification_action,
            plugins::list_external_plugins,
            plugins::list_plugin_catalog,
            plugin_repository::list_repository_plugins,
            plugin_repository::install_repository_plugin,
            plugin_repository::update_repository_plugin,
            plugins::uninstall_external_plugin,
            plugins::set_external_plugin_enabled,
            plugins::get_plugin_ui_url,
            plugins::get_plugin_ui_source,
            plugins::get_plugin_settings_source,
            plugins::get_plugin_icon_data_url,
            plugins::get_plugin_config,
            plugins::set_plugin_config,
            plugins::open_plugins_dir,
            plugins::get_plugins_dir,
            plugin_api::plugin_api_get_environment,
            plugin_api::plugin_api_show_open_dialog,
            plugin_api::plugin_api_show_save_dialog,
            plugin_api::plugin_api_get_path,
            plugin_api::plugin_api_clipboard_write_text,
            plugin_api::plugin_api_clipboard_read_text,
            plugin_api::plugin_api_clipboard_write_image,
            plugin_api::plugin_api_clipboard_read_image,
            plugin_api::plugin_api_clipboard_clear,
            plugin_api::plugin_api_window_hide_main,
            plugin_api::plugin_api_window_show_main,
            plugin_api::plugin_api_screen_get_cursor_point,
            plugin_api::plugin_api_screen_get_display_nearest_point,
            plugin_api::plugin_api_screen_get_all_displays,
            plugin_api::plugin_api_shell_beep,
            plugin_api::plugin_api_storage_get,
            plugin_api::plugin_api_storage_set,
            plugin_api::plugin_api_storage_remove,
            plugin_api::plugin_api_shell_open_external,
            plugin_api::plugin_api_shell_open_path,
            plugin_api::plugin_api_shell_show_item_in_folder,
            plugin_api::plugin_api_platform_get_info,
            plugin_api::plugin_api_theme_is_dark,
            plugin_api::plugin_api_i18n_get_locale,
            plugin_api::plugin_api_notification_show,
            plugin_api::plugin_api_event_publish,
            plugin_api::plugin_api_event_close,
            plugin_api::plugin_api_activity_observe,
            plugin_api::plugin_api_get_activity,
            plugin_api::plugin_api_get_activity_now,
            plugin_api::plugin_api_get_last_real_rest,
            plugin_api::plugin_api_get_records,
            plugin_api::plugin_api_audio_play,
            plugin_api::plugin_api_audio_stop,
            plugin_api::plugin_api_audio_pause,
            plugin_api::plugin_api_audio_resume,
            plugin_api::plugin_api_audio_set_volume,
            plugin_api::plugin_api_audio_is_playing,
            plugin_api::plugin_api_get_plugin_dir,
            plugin_api::plugin_api_spawn_process,
            plugin_api::plugin_api_http_get,
            plugin_api::plugin_api_log,
            plugin_sidecar::plugin_sidecar_request,
            plugin_commands::get_plugin_background_source,
            toggle_devtools,
            plugin_commands::plugin_publish_event,
            plugin_commands::plugin_report_memory,
            plugin_commands::plugin_get_activity,
            plugin_commands::plugin_get_last_real_rest,
            plugin_commands::plugin_config_get,
            plugin_commands::plugin_config_get_all,
            plugin_commands::plugin_config_set,
            plugin_commands::plugin_storage_get,
            plugin_commands::plugin_storage_set,
            plugin_commands::plugin_log,
            plugin_commands::plugin_write_clipboard,
            signal::get_signal_runtime_config,
            signal::get_recent_signal_minutes,
        ])
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|app, event| match event {
            // 退出时必须把被压下去的系统通知横幅还给用户：Catrace 不在了就没人转发，
            // 横幅还压着的话通知只能去操作中心翻。
            tauri::RunEvent::Exit => {
                if let Some(db) = app.try_state::<db::Db>() {
                    if let Err(e) = notification_listener::restore_takeover(db.inner()) {
                        log_warn!("notification", "restore takeover on exit failed: {}", e);
                    }
                }
            }
            // 轻量模式销毁主窗后可能没有任何窗口(通知按需创建、插件后台窗已下线),
            // 但应用必须留在托盘继续采样与提醒。只拦截「窗口全部关闭」的隐式退出;
            // 程序化退出(托盘退出 app.exit(0)、更新器 restart())的 code 是 Some,照常放行。
            tauri::RunEvent::ExitRequested { code, api, .. } => {
                if code.is_none() {
                    log_info!("main-win", "all windows closed, staying in tray (lightweight mode)");
                    api.prevent_exit();
                }
            }
            _ => {}
        });
}

#[cfg(test)]
mod tests {
    use super::{
        next_fullscreen_seconds, now_active_at, validate_fullscreen_settings, ActivityState,
    };
    use std::time::{Duration, Instant};

    #[test]
    fn fullscreen_settings_accepts_supported_values() {
        for opacity in [0, 1, 50, 99, 100] {
            for fit_mode in ["contain", "cover", "fill"] {
                assert!(
                    validate_fullscreen_settings(opacity, fit_mode).is_ok(),
                    "opacity={opacity}, fit_mode={fit_mode}"
                );
            }
        }
    }

    #[test]
    fn fullscreen_settings_rejects_invalid_opacity() {
        for opacity in [-1, 101, i64::MAX, i64::MIN] {
            let error = validate_fullscreen_settings(opacity, "contain")
                .expect_err("invalid opacity should fail");
            assert!(error.contains("opacity"));
        }
    }

    #[test]
    fn fullscreen_settings_rejects_invalid_fit_mode() {
        for fit_mode in ["", "Contain", "stretch", " contain", "cover "] {
            let error = validate_fullscreen_settings(50, fit_mode)
                .expect_err("invalid fit_mode should fail");
            assert!(error.contains("fit_mode"));
        }
    }

    #[test]
    fn fullscreen_seconds_stay_unchanged_when_window_closed() {
        for current in [0, 14, 58, 60] {
            assert_eq!(next_fullscreen_seconds(current, false), current);
        }
    }

    #[test]
    fn fullscreen_seconds_accumulate_and_trigger_gate() {
        assert_eq!(next_fullscreen_seconds(0, true), 2);
        let at_gate = next_fullscreen_seconds(14, true);
        assert_eq!(at_gate, 16);
        assert!(crate::activity::fullscreen_gate_applies(at_gate));
    }

    #[test]
    fn fullscreen_seconds_cap_at_sixty() {
        assert_eq!(next_fullscreen_seconds(58, true), 60);
        assert_eq!(next_fullscreen_seconds(60, true), 60);
        assert_eq!(next_fullscreen_seconds(u32::MAX, true), 60);
    }

    #[test]
    fn now_active_requires_a_recent_input_sample_not_minute_accumulation() {
        let now = Instant::now();
        let mut state = ActivityState {
            active_seconds: 30,
            ..Default::default()
        };
        assert!(!now_active_at(&state, false, now));
        state.last_active_sample_at = Some(now - Duration::from_secs(2));
        assert!(now_active_at(&state, false, now));
        assert!(!now_active_at(&state, true, now), "fullscreen reminder forces rest");
        assert!(!now_active_at(&state, false, now + Duration::from_secs(4)));
    }

    #[test]
    fn now_active_can_come_from_media_snapshot() {
        let state = ActivityState {
            media_active_snapshot: true,
            ..Default::default()
        };
        assert!(now_active_at(&state, false, Instant::now()));
        assert!(!now_active_at(&state, true, Instant::now()));
    }
}
