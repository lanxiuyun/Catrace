//! Desktop behavior signal collection (foreground / system idle).
//!
//! Minute bucket key: floor(unix_secs / 60) * 60  (same convention as records.timestamp).
//! Coordinates and key sequences never leave this module except via controlled DB fields.

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use active_win_pos_rs::get_active_window;
#[cfg(target_os = "linux")]
use x11rb::connection::Connection;

use crate::db::{self, SignalMinuteRecord};
use crate::ActivityState;

const COLLECTOR_VERSION: i32 = 1;
const IDLE_SAMPLE_INTERVAL: Duration = Duration::from_secs(2);
const IDLE_ACTIVE_SECONDS: u32 = 2;
const ACTIVE_SECONDS_CAP: u32 = 60;
const UNKNOWN_APP: &str = "unknown";

fn add_active_sample(current: u32) -> u32 {
    (current + IDLE_ACTIVE_SECONDS).min(ACTIVE_SECONDS_CAP)
}

fn apply_idle_sample(state: &mut ActivityState, idle_seconds: f64, sampled_at: Instant) {
    state.idle_sampled = true;
    if idle_seconds < IDLE_SAMPLE_INTERVAL.as_secs_f64() {
        state.active_seconds = add_active_sample(state.active_seconds);
        state.last_active_sample_at = Some(sampled_at);
    } else {
        state.last_active_sample_at = None;
    }
}

#[derive(Debug, Clone)]
struct MinuteBucket {
    /// Bucket start: floor(unix/60)*60
    minute_ts: i64,
    foreground_counts: HashMap<String, u32>,
    foreground_sample_count: u32,
    latest_foreground: Option<String>,
}

impl MinuteBucket {
    fn new(minute_ts: i64) -> Self {
        Self {
            minute_ts,
            foreground_counts: HashMap::new(),
            foreground_sample_count: 0,
            latest_foreground: None,
        }
    }

    fn into_record(self) -> SignalMinuteRecord {
        let dominant = dominant_process(
            &self.foreground_counts,
            self.latest_foreground.as_deref(),
        );
        let foreground_counts_json = serde_json::to_string(&self.foreground_counts).ok();
        // records.timestamp is the settle minute (end of the measured window).
        // Bucket key is the window start → persist as start+60 to join with records.
        SignalMinuteRecord {
            timestamp: self.minute_ts + 60,
            dominant_process_name: dominant,
            foreground_sample_count: self.foreground_sample_count as i64,
            foreground_counts_json,
            collector_version: COLLECTOR_VERSION,
        }
    }
}

fn dominant_process(counts: &HashMap<String, u32>, latest: Option<&str>) -> String {
    let mut pairs: Vec<(String, u32)> = counts
        .iter()
        .filter(|(n, _)| n.as_str() != UNKNOWN_APP)
        .map(|(n, c)| (n.clone(), *c))
        .collect();
    if pairs.is_empty() {
        return latest.unwrap_or(UNKNOWN_APP).to_string();
    }
    pairs.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let top_c = pairs[0].1;
    if let Some(l) = latest {
        if counts.get(l).copied() == Some(top_c) {
            return l.to_string();
        }
    }
    pairs[0].0.clone()
}

fn minute_bucket_ts(unix_secs: i64) -> i64 {
    unix_secs / 60 * 60
}

fn now_unix() -> i64 {
    chrono::Local::now().timestamp()
}

fn normalize_process_name(path: &std::path::Path, app_name: &str) -> String {
    path.file_name()
        .and_then(|n| n.to_str())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .filter(|s| s != UNKNOWN_APP)
        .or_else(|| {
            let t = app_name.trim();
            if t.is_empty() {
                None
            } else {
                Some(t.to_string())
            }
        })
        .unwrap_or_else(|| UNKNOWN_APP.to_string())
}

/// macOS permission-free idle probe:
/// CGEventSourceSecondsSinceLastEventType is the standard idle-time API
/// (same source as Electron's powerMonitor.getSystemIdleTime).
#[cfg(target_os = "macos")]
mod macos_perm_free {
    extern "C" {
        // Symbols resolve via the CoreGraphics/CoreFoundation frameworks already
        // linked by device_query (core-graphics / core-foundation) on macOS.
        fn CGEventSourceSecondsSinceLastEventType(state_id: i32, event_type: u32) -> f64;
    }

    /// Seconds since the last user input (keys / trackpad / mouse).
    pub fn seconds_since_last_input() -> f64 {
        // kCGEventSourceStateCombinedSessionState = 0, kCGAnyInputEventType = -1
        unsafe { CGEventSourceSecondsSinceLastEventType(0, u32::MAX) }
    }
}

#[cfg(windows)]
fn windows_idle_seconds() -> Option<f64> {
    use windows::Win32::System::SystemInformation::GetTickCount;
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};

    let mut info = LASTINPUTINFO {
        cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    unsafe {
        if !GetLastInputInfo(&mut info).as_bool() {
            return None;
        }
        let idle_ms = GetTickCount().wrapping_sub(info.dwTime);
        Some(idle_ms as f64 / 1000.0)
    }
}

#[cfg(target_os = "macos")]
fn macos_idle_seconds() -> Option<f64> {
    let idle = macos_perm_free::seconds_since_last_input();
    (idle >= 0.0).then_some(idle)
}

#[cfg(windows)]
struct IdleProbe;

#[cfg(windows)]
impl IdleProbe {
    fn new() -> Self {
        Self
    }

    fn idle_seconds(&mut self) -> Option<f64> {
        windows_idle_seconds()
    }
}

#[cfg(target_os = "macos")]
struct IdleProbe;

#[cfg(target_os = "macos")]
impl IdleProbe {
    fn new() -> Self {
        Self
    }

    fn idle_seconds(&mut self) -> Option<f64> {
        macos_idle_seconds()
    }
}

#[cfg(target_os = "linux")]
struct IdleProbe {
    x11: Option<(x11rb::rust_connection::RustConnection, u32)>,
    dbus: Option<dbus::blocking::Connection>,
}

#[cfg(target_os = "linux")]
impl IdleProbe {
    fn new() -> Self {
        let x11 = x11rb::connect(None).ok().and_then(|(connection, screen_num)| {
            let root = connection.setup().roots.get(screen_num)?.root;
            Some((connection, root))
        });
        let dbus = dbus::blocking::Connection::new_session().ok();
        Self { x11, dbus }
    }

    fn idle_seconds(&mut self) -> Option<f64> {
        if is_wayland_session() {
            if is_gnome_session() {
                self.gnome_idle_seconds()
            } else {
                None
            }
        } else {
            self.x11_idle_seconds().or_else(|| {
                if is_gnome_session() {
                    self.gnome_idle_seconds()
                } else {
                    None
                }
            })
        }
    }

    fn gnome_idle_seconds(&self) -> Option<f64> {
        use dbus::blocking::BlockingSender;

        let connection = self.dbus.as_ref()?;
        let mut message = dbus::Message::new_method_call(
            "org.gnome.Mutter.IdleMonitor",
            "/org/gnome/Mutter/IdleMonitor/Core",
            "org.gnome.Mutter.IdleMonitor",
            "GetIdletime",
        )
        .ok()?;
        message.set_auto_start(false);
        let reply = connection
            .send_with_reply_and_block(message, Duration::from_millis(500))
            .ok()?;
        let idle_ms = reply.read1::<u64>().ok()?;
        Some(idle_ms as f64 / 1000.0)
    }

    fn x11_idle_seconds(&self) -> Option<f64> {
        use x11rb::protocol::screensaver::ConnectionExt as _;

        let (connection, root) = self.x11.as_ref()?;
        let info = connection
            .screensaver_query_info(*root)
            .ok()?
            .reply()
            .ok()?;
        Some(info.ms_since_user_input as f64 / 1000.0)
    }
}

#[cfg(target_os = "linux")]
fn is_wayland_session() -> bool {
    match std::env::var("XDG_SESSION_TYPE").as_deref() {
        Ok("wayland") => true,
        Ok("x11") => false,
        _ => std::env::var_os("WAYLAND_DISPLAY").is_some(),
    }
}

#[cfg(target_os = "linux")]
fn is_gnome_session() -> bool {
    std::env::var("XDG_CURRENT_DESKTOP")
        .unwrap_or_default()
        .split(':')
        .any(|desktop| desktop.eq_ignore_ascii_case("gnome"))
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
struct IdleProbe;

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
impl IdleProbe {
    fn new() -> Self {
        Self
    }

    fn idle_seconds(&mut self) -> Option<f64> {
        None
    }
}

pub struct SignalCore {
    current: Mutex<MinuteBucket>,
    /// Completed buckets waiting for settle drain.
    pending: Mutex<Vec<MinuteBucket>>,
    foreground_started: AtomicBool,
}

impl SignalCore {
    pub fn new() -> Self {
        let ts = minute_bucket_ts(now_unix());
        Self {
            current: Mutex::new(MinuteBucket::new(ts)),
            pending: Mutex::new(Vec::new()),
            foreground_started: AtomicBool::new(false),
        }
    }

    fn rotate_if_needed(&self, now_secs: i64) {
        let ts = minute_bucket_ts(now_secs);
        let mut cur = self.current.lock().unwrap();
        if cur.minute_ts == ts {
            return;
        }
        // Move old bucket to pending if it has any data or we crossed a minute
        let old = std::mem::replace(&mut *cur, MinuteBucket::new(ts));
        drop(cur);
        if old.foreground_sample_count > 0
            || old.minute_ts > 0
        {
            self.pending.lock().unwrap().push(old);
        }
    }

    fn with_current<R>(&self, now_secs: i64, f: impl FnOnce(&mut MinuteBucket) -> R) -> R {
        self.rotate_if_needed(now_secs);
        let mut cur = self.current.lock().unwrap();
        f(&mut cur)
    }

    pub fn record_foreground(&self, name: String) {
        let now = now_unix();
        self.with_current(now, |b| {
            *b.foreground_counts.entry(name.clone()).or_insert(0) += 1;
            b.foreground_sample_count += 1;
            b.latest_foreground = Some(name);
        });
    }

    /// Drain completed minute buckets (not the in-progress minute).
    pub fn drain_completed(&self, before_ts: i64) -> Vec<SignalMinuteRecord> {
        // Rotate so anything older than current minute is pending
        self.rotate_if_needed(now_unix());
        let mut pending = self.pending.lock().unwrap();
        let mut kept = Vec::new();
        let mut out = Vec::new();
        for b in pending.drain(..) {
            if b.minute_ts < before_ts {
                out.push(b.into_record());
            } else {
                kept.push(b);
            }
        }
        *pending = kept;
        out.sort_by_key(|r| r.timestamp);
        out
    }

    /// Snapshot stats for debug (no key sequence contents).
    pub fn debug_snapshot(&self) -> serde_json::Value {
        let cur = self.current.lock().unwrap();
        serde_json::json!({
            "minute_ts": cur.minute_ts,
            "foreground_sample_count": cur.foreground_sample_count,
            "pending_buckets": self.pending.lock().unwrap().len(),
        })
    }
}

pub fn start_foreground_sampling(signal: Arc<SignalCore>) {
    if signal.foreground_started.swap(true, Ordering::SeqCst) {
        return;
    }
    thread::spawn(move || loop {
        thread::sleep(Duration::from_secs(1));
        let name = match get_active_window() {
            Ok(win) => normalize_process_name(Path::new(&win.process_path), &win.app_name),
            Err(_) => UNKNOWN_APP.to_string(),
        };
        signal.record_foreground(name);
    });
}

/// Activity detection uses the OS idle clock and adds two seconds per active
/// two-second sample. A minute is active at 15 seconds (`>= 8` active samples).
/// X11 and GNOME Wayland are supported on Linux; unsupported desktops leave
/// activity sampling off instead of guessing from keyboard/mouse events.
pub fn start_activity_sampling(
    activity: Arc<Mutex<ActivityState>>,
    started: Arc<AtomicBool>,
) {
    if started.swap(true, Ordering::SeqCst) {
        return;
    }

    thread::spawn(move || {
        let mut probe = IdleProbe::new();
        if probe.idle_seconds().is_none() {
            eprintln!("[activity] system idle unavailable; activity sampling disabled");
            return;
        }
        eprintln!("[activity] system idle sampling started");
        loop {
            thread::sleep(IDLE_SAMPLE_INTERVAL);
            let Some(idle_seconds) = probe.idle_seconds() else {
                continue;
            };
            let sampled_at = Instant::now();
            let mut s = activity.lock().unwrap();
            apply_idle_sample(&mut s, idle_seconds, sampled_at);
        }
    });
}

// ---------- Tauri commands ----------

#[tauri::command]
pub fn get_signal_runtime_config(
    signal: tauri::State<'_, Arc<SignalCore>>,
) -> Result<serde_json::Value, String> {
    Ok(serde_json::json!({
        "snapshot": signal.debug_snapshot(),
    }))
}

#[tauri::command]
pub fn get_recent_signal_minutes(
    limit: Option<i64>,
    db: tauri::State<'_, db::Db>,
) -> Result<Vec<SignalMinuteRecord>, String> {
    db.get_recent_signal_minutes(limit.unwrap_or(30))
        .map_err(|e| e.to_string())
}

/// Persist drained signal minutes. Returns dominant process for `settle_timestamp` if present.
pub fn persist_drained(
    db: &db::Db,
    signal: &SignalCore,
    settle_timestamp: i64,
) -> Option<String> {
    // settle_timestamp is the records row ts (= current minute floor at settle).
    // Completed buckets have minute_ts < settle_timestamp (window start).
    let records = signal.drain_completed(settle_timestamp);
    let mut dominant_for_settle = None;
    for rec in records {
        if rec.timestamp == settle_timestamp {
            dominant_for_settle = Some(rec.dominant_process_name.clone());
        }
        if let Err(e) = db.upsert_signal_minute(&rec) {
            crate::log_error!("signal", "upsert_signal_minute failed: {}", e);
        }
    }
    dominant_for_settle
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minute_bucket_floor() {
        assert_eq!(minute_bucket_ts(100), 60);
        assert_eq!(minute_bucket_ts(120), 120);
        assert_eq!(minute_bucket_ts(0), 0);
    }

    #[test]
    fn two_second_idle_samples_add_two_active_seconds() {
        assert_eq!(add_active_sample(0), 2);
        assert_eq!(add_active_sample(14), 16);
        assert_eq!(add_active_sample(60), 60);
    }

    #[test]
    fn idle_sample_updates_recent_input_state() {
        let now = Instant::now();
        let mut state = ActivityState::default();

        apply_idle_sample(&mut state, 0.5, now);
        assert!(state.idle_sampled);
        assert_eq!(state.active_seconds, 2);
        assert_eq!(state.last_active_sample_at, Some(now));

        apply_idle_sample(&mut state, 2.0, now);
        assert_eq!(state.active_seconds, 2);
        assert_eq!(state.last_active_sample_at, None);
    }

    #[test]
    fn dominant_ignores_unknown_when_known_exists() {
        let mut m = HashMap::new();
        m.insert("unknown".into(), 50);
        m.insert("Code.exe".into(), 10);
        assert_eq!(dominant_process(&m, Some("Code.exe")), "Code.exe");
    }

    #[test]
    fn dominant_prefers_latest_on_tie() {
        let mut m = HashMap::new();
        m.insert("a.exe".into(), 5);
        m.insert("b.exe".into(), 5);
        assert_eq!(dominant_process(&m, Some("b.exe")), "b.exe");
    }

    #[test]
    fn rotate_and_drain() {
        let core = SignalCore::new();
        // Force a bucket at t=0
        {
            let mut cur = core.current.lock().unwrap();
            *cur = MinuteBucket::new(0);
            cur.foreground_sample_count = 3;
        }
        // Simulate time jump by directly rotating via with_current on later ts
        // record into a later minute by manipulating now is hard; call rotate via drain path:
        {
            let mut cur = core.current.lock().unwrap();
            let old = std::mem::replace(&mut *cur, MinuteBucket::new(60));
            core.pending.lock().unwrap().push(old);
        }
        let drained = core.drain_completed(60);
        assert_eq!(drained.len(), 1);
        // persisted ts = bucket start + 60
        assert_eq!(drained[0].timestamp, 60);
        assert_eq!(drained[0].foreground_sample_count, 3);
    }
}
