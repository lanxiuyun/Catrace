use std::collections::{HashMap, VecDeque};
use std::io::Read;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, RwLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::json;
use tauri::State;
use uuid::Uuid;

use crate::bus::EventBus;
use crate::db::Db;
use crate::event::{now_ms, BusEvent, DisplayMode, EventLevel, EventSource, EventStatus};
use crate::{log_info, log_warn};

pub const MOBILE_BRIDGE_DEFAULT_PORT: u16 = 26527;
const PLUGIN_ID: &str = "mobile";
const MIN_PORT: u16 = 1024;
const MAX_PORT: u16 = 65535;
const DEVICES_SETTING_KEY: &str = "mobile_devices";
const MAX_BODY_BYTES: usize = 128 * 1024;
const MAX_COMMAND_QUEUE: usize = 100;
const MAX_REPLY_TARGETS: usize = 200;
const MAX_REPLY_CHARS: usize = 2000;
const ONLINE_WINDOW_MS: i64 = 45_000;
const COMMAND_WAIT_MAX_SECS: u64 = 25;
const ACTIVITY_TICK_PERIOD: Duration = Duration::from_secs(30);
const ACTIVITY_TICKER_SLEEP: Duration = Duration::from_millis(80);
const ACTIVITY_SOURCE_PLUGIN: &str = "mobile";
const ACTIVITY_SOURCE: &str = "phone";
pub const MOBILE_DISCOVERY_PORT: u16 = 26528;
const PAIR_REQUEST_TTL: Duration = Duration::from_secs(120);
const DISCOVERY_REQUEST_MARKER: &str = "catrace-mobile-discover";
const PHONE_DISCOVERY_MARKER: &str = "catrace-phone-discover";
const PHONE_ANNOUNCE_SERVICE: &str = "catrace-mobile-app";
const SMS_PACKAGES: &[&str] = &[
    "com.android.mms",
    "com.android.messaging",
    "com.google.android.apps.messaging",
    "com.samsung.android.messaging",
    "com.oneplus.mms",
    "com.miui.smsextra",
    "com.coloros.mms",
    "com.huawei.mms",
    "com.hihonor.mms",
    "com.meizu.flyme.mms",
];

pub type PublishFn = Arc<dyn Fn(OutgoingToast) -> Result<String, String> + Send + Sync>;
pub type ActivityFn = Arc<dyn Fn() + Send + Sync>;

/// Card data handed to the host publisher (EventBus in production, a recorder in tests).
#[derive(Clone, Debug)]
pub struct OutgoingToast {
    pub event_type: String,
    pub kind: String,
    pub title: String,
    pub body: String,
    pub level: EventLevel,
    pub sticky: bool,
    pub payload: serde_json::Value,
    pub dedupe_key: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteCommand {
    pub id: String,
    #[serde(default = "default_command_kind")]
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub channel: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reply_key: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    pub text: String,
    #[serde(skip)]
    pub device_id: Option<String>,
}

fn default_command_kind() -> String {
    "reply".into()
}

#[derive(Clone, Debug)]
struct ReplyTarget {
    device_id: String,
    channel: String,
    reply_key: Option<String>,
    to: Option<String>,
}

#[derive(Clone, Debug)]
enum PairDecision {
    Pending,
    Approved {
        token: String,
        desktop_name: String,
        port: u16,
    },
    Rejected,
}

#[derive(Clone, Debug)]
struct PairRequestState {
    id: String,
    device_id: String,
    device_name: String,
    created_at: Instant,
    decision: PairDecision,
}

#[derive(Clone, Debug)]
struct PhoneInviteState {
    id: String,
    device_id: String,
    created_at: Instant,
}

#[derive(Default)]
struct PairingState {
    requests: Vec<PairRequestState>,
    invites: Vec<PhoneInviteState>,
}

#[derive(Clone, Debug, Serialize)]
pub struct PairRequestView {
    pub request_id: String,
    pub device_id: String,
    pub device_name: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct DiscoveredPhone {
    pub device_id: String,
    pub device_name: String,
    pub host: String,
}

#[derive(Debug, Deserialize)]
struct PhonePairRequestBody {
    #[serde(rename = "deviceId")]
    device_id: Option<String>,
    #[serde(rename = "deviceName")]
    device_name: Option<String>,
}

#[derive(Debug, Deserialize)]
struct InviteConfirmBody {
    #[serde(rename = "inviteId")]
    invite_id: Option<String>,
    #[serde(rename = "deviceId")]
    device_id: Option<String>,
    #[serde(rename = "deviceName")]
    device_name: Option<String>,
}

#[derive(Debug, Deserialize)]
struct InviteRejectBody {
    #[serde(rename = "inviteId")]
    invite_id: Option<String>,
    #[serde(rename = "deviceId")]
    device_id: Option<String>,
}

#[derive(Debug, Deserialize)]
struct PhoneAnnounce {
    service: String,
    #[serde(rename = "deviceId")]
    device_id: String,
    #[serde(rename = "deviceName")]
    device_name: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MobilePluginConfig {
    #[serde(default = "default_enabled")]
    enabled: bool,
    #[serde(default = "default_port")]
    port: u16,
    #[serde(default)]
    token: String,
    #[serde(default)]
    desktop_name: String,
}

fn default_enabled() -> bool {
    true
}

fn default_port() -> u16 {
    MOBILE_BRIDGE_DEFAULT_PORT
}

impl Default for MobilePluginConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            port: MOBILE_BRIDGE_DEFAULT_PORT,
            token: String::new(),
            desktop_name: String::new(),
        }
    }
}

/// Persistence boundary for the built-in plugin config (`plugin_config:mobile` in production).
pub trait MobileConfigStore: Send + Sync {
    fn load(&self) -> MobilePluginConfig;
    fn save(&self, config: &MobilePluginConfig) -> Result<(), String>;
    fn set_enabled(&self, enabled: bool) -> Result<(), String>;
}

struct TauriConfigStore {
    app: tauri::AppHandle,
}

impl MobileConfigStore for TauriConfigStore {
    fn load(&self) -> MobilePluginConfig {
        crate::plugin_config::get_plugin_config::<MobilePluginConfig>(&self.app, PLUGIN_ID)
            .ok()
            .flatten()
            .unwrap_or_default()
    }

    fn save(&self, config: &MobilePluginConfig) -> Result<(), String> {
        crate::plugin_config::set_plugin_config(&self.app, PLUGIN_ID, config)
    }

    fn set_enabled(&self, enabled: bool) -> Result<(), String> {
        crate::plugin_config::set_plugin_config_entry(
            &self.app,
            PLUGIN_ID,
            "enabled".into(),
            serde_json::Value::Bool(enabled),
        )
    }
}

pub fn tauri_config_store(app: tauri::AppHandle) -> Arc<dyn MobileConfigStore> {
    Arc::new(TauriConfigStore { app })
}

#[derive(Clone, Debug)]
struct BridgeConfig {
    enabled: bool,
    port: u16,
    token: String,
    desktop_name: String,
}

#[derive(Clone, Debug)]
struct DeviceState {
    id: String,
    name: String,
    screen_on: Option<bool>,
    last_seen_at: i64,
    last_notification_at: i64,
    last_poll_at: i64,
}

impl DeviceState {
    fn new(id: &str, name: &str) -> Self {
        Self {
            id: id.to_string(),
            name: if name.trim().is_empty() {
                "Android".into()
            } else {
                name.trim().to_string()
            },
            screen_on: None,
            last_seen_at: 0,
            last_notification_at: 0,
            last_poll_at: 0,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct DeviceRecord {
    id: String,
    name: String,
    #[serde(default)]
    last_seen_at: i64,
    #[serde(default)]
    last_notification_at: i64,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct MobileBridgeStats {
    pub notifications: u64,
    pub replies: u64,
    pub reply_results: u64,
}

#[derive(Clone, Debug, Serialize)]
pub struct MobileBridgeDeviceView {
    pub id: String,
    pub name: String,
    pub online: bool,
    pub screen_on: Option<bool>,
    pub last_seen_at: i64,
    pub last_notification_at: i64,
}

#[derive(Clone, Debug, Serialize)]
pub struct MobileBridgeLink {
    pub ip: String,
    pub url: String,
    pub uri: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct MobileBridgeStatus {
    pub enabled: bool,
    pub running: bool,
    pub port: u16,
    pub listen_error: String,
    pub token: String,
    pub desktop_name: String,
    pub hostname: String,
    pub addresses: Vec<String>,
    pub links: Vec<MobileBridgeLink>,
    pub devices: Vec<MobileBridgeDeviceView>,
    pub stats: MobileBridgeStats,
}

struct ServerRuntime {
    stop: Arc<AtomicBool>,
    join: JoinHandle<()>,
}

pub struct BridgeInner {
    config: RwLock<BridgeConfig>,
    config_store: Arc<dyn MobileConfigStore>,
    hostname: String,
    db: Db,
    publish: PublishFn,
    observe_activity: ActivityFn,
    commands: Mutex<VecDeque<RemoteCommand>>,
    command_cond: Condvar,
    devices: Mutex<HashMap<String, DeviceState>>,
    reply_targets: Mutex<HashMap<String, ReplyTarget>>,
    pairing: Mutex<PairingState>,
    stats: Mutex<MobileBridgeStats>,
    server: Mutex<Option<ServerRuntime>>,
    listen_error: Mutex<String>,
    command_seq: AtomicU64,
    activity_last: Mutex<Option<Instant>>,
    activity_period: Duration,
}

#[derive(Debug, Deserialize)]
struct PhoneEventRaw {
    #[serde(rename = "type")]
    kind: Option<String>,
    #[serde(rename = "deviceId")]
    device_id: Option<String>,
    #[serde(rename = "deviceName")]
    device_name: Option<String>,
    #[serde(rename = "packageName")]
    package_name: Option<String>,
    #[serde(rename = "appName")]
    app_name: Option<String>,
    title: Option<String>,
    body: Option<String>,
    id: Option<String>,
    #[serde(rename = "postedAt")]
    posted_at: Option<i64>,
    #[serde(rename = "canReply")]
    can_reply: Option<bool>,
    #[serde(rename = "replyKey")]
    reply_key: Option<String>,
    #[serde(rename = "screenOn")]
    screen_on: Option<bool>,
    at: Option<i64>,
    #[serde(rename = "commandId")]
    command_id: Option<String>,
    ok: Option<bool>,
    error: Option<String>,
}

#[derive(Debug, PartialEq)]
enum NormalizedEvent {
    Presence {
        device_id: String,
        device_name: String,
        screen_on: bool,
        at: i64,
    },
    Notification {
        device_id: String,
        device_name: String,
        package_name: String,
        app_name: String,
        title: String,
        body: String,
        id: String,
        posted_at: i64,
        can_reply: bool,
        reply_key: String,
        sms_sender: String,
        at: i64,
    },
    ReplyResult {
        device_id: String,
        device_name: String,
        command_id: String,
        ok: bool,
        error: String,
        at: i64,
    },
}

fn clip(value: Option<&str>, max_chars: usize) -> String {
    value
        .unwrap_or("")
        .trim()
        .chars()
        .take(max_chars)
        .collect::<String>()
}

fn normalize_port(port: u16) -> u16 {
    if (MIN_PORT..=MAX_PORT).contains(&port) {
        port
    } else {
        MOBILE_BRIDGE_DEFAULT_PORT
    }
}

fn effective_desktop_name(custom: &str, hostname: &str) -> String {
    let custom = custom.trim();
    if !custom.is_empty() {
        return custom.to_string();
    }
    let host = hostname.trim();
    if !host.is_empty() {
        return host.to_string();
    }
    "Catrace".into()
}

fn local_hostname() -> String {
    std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "Catrace".into())
}

fn generate_token() -> String {
    format!(
        "{}{}",
        Uuid::new_v4().simple(),
        Uuid::new_v4().simple()
    )
}

fn new_pairing_id() -> String {
    Uuid::new_v4().simple().to_string()
}

fn start_discovery_responder(inner: &Arc<BridgeInner>, port: u16) {
    let weak = Arc::downgrade(inner);
    thread::spawn(move || {
        let socket = match std::net::UdpSocket::bind(("0.0.0.0", port)) {
            Ok(socket) => socket,
            Err(error) => {
                log_warn!(
                    "mobile-bridge",
                    "discovery listener bind 0.0.0.0:{} failed: {}",
                    port,
                    error
                );
                return;
            }
        };
        let _ = socket.set_read_timeout(Some(Duration::from_millis(200)));
        let mut buffer = [0u8; 1024];
        loop {
            match socket.recv_from(&mut buffer) {
                Ok((size, addr)) => {
                    let Some(inner) = weak.upgrade() else {
                        break;
                    };
                    let text = String::from_utf8_lossy(&buffer[..size]);
                    if !text.contains(DISCOVERY_REQUEST_MARKER) {
                        continue;
                    }
                    let info = inner.config.read().map(|config| {
                        (
                            config.enabled,
                            config.port,
                            effective_desktop_name(&config.desktop_name, &inner.hostname),
                        )
                    });
                    let Ok((enabled, listen_port, name)) = info else {
                        continue;
                    };
                    if !enabled {
                        continue;
                    }
                    let payload = json!({
                        "service": "catrace-mobile-bridge",
                        "version": 1,
                        "name": name,
                        "port": listen_port,
                        "pairing": true,
                    });
                    if let Ok(data) = serde_json::to_vec(&payload) {
                        let _ = socket.send_to(&data, addr);
                    }
                }
                Err(error)
                    if error.kind() == std::io::ErrorKind::WouldBlock
                        || error.kind() == std::io::ErrorKind::TimedOut =>
                {
                    continue;
                }
                Err(_) => {
                    thread::sleep(Duration::from_millis(100));
                }
            }
        }
    });
}

fn load_config(store: &dyn MobileConfigStore) -> BridgeConfig {
    let raw = store.load();
    let port = normalize_port(raw.port);
    let mut token = raw.token.trim().to_string();
    if token.is_empty() {
        token = generate_token();
        let persisted = MobilePluginConfig {
            enabled: raw.enabled,
            port,
            token: token.clone(),
            desktop_name: raw.desktop_name.trim().chars().take(60).collect(),
        };
        if let Err(e) = store.save(&persisted) {
            log_warn!("mobile-bridge", "persist generated token failed: {}", e);
        }
    }
    BridgeConfig {
        enabled: raw.enabled,
        port,
        token,
        desktop_name: raw.desktop_name.trim().chars().take(60).collect(),
    }
}

fn load_devices(db: &Db) -> HashMap<String, DeviceState> {
    let raw = db.get_setting(DEVICES_SETTING_KEY, "");
    if raw.trim().is_empty() {
        return HashMap::new();
    }
    let records: Vec<DeviceRecord> = match serde_json::from_str(&raw) {
        Ok(value) => value,
        Err(e) => {
            log_warn!("mobile-bridge", "ignoring malformed device snapshot: {}", e);
            return HashMap::new();
        }
    };
    let mut out = HashMap::new();
    for record in records {
        if record.id.trim().is_empty() {
            continue;
        }
        out.insert(
            record.id.clone(),
            DeviceState {
                id: record.id,
                name: if record.name.trim().is_empty() {
                    "Android".into()
                } else {
                    record.name
                },
                screen_on: None,
                last_seen_at: record.last_seen_at,
                last_notification_at: record.last_notification_at,
                last_poll_at: 0,
            },
        );
    }
    out
}

fn save_devices(db: &Db, devices: &HashMap<String, DeviceState>) {
    let mut records: Vec<DeviceRecord> = devices
        .values()
        .map(|device| DeviceRecord {
            id: device.id.clone(),
            name: device.name.clone(),
            last_seen_at: device.last_seen_at,
            last_notification_at: device.last_notification_at,
        })
        .collect();
    records.sort_by(|a, b| a.id.cmp(&b.id));
    if let Ok(raw) = serde_json::to_string(&records) {
        if let Err(e) = db.set_setting(DEVICES_SETTING_KEY, &raw) {
            log_warn!("mobile-bridge", "persist devices failed: {}", e);
        }
    }
}

fn is_sms_package(package_name: &str) -> bool {
    let lower = package_name.trim().to_ascii_lowercase();
    SMS_PACKAGES.iter().any(|pkg| *pkg == lower)
}

fn is_likely_sms_number(value: &str) -> bool {
    let text = value.trim();
    let chars: Vec<char> = text.chars().collect();
    if !(3..=24).contains(&chars.len()) {
        return false;
    }
    let mut digits = 0;
    for (index, ch) in chars.iter().enumerate() {
        if ch.is_ascii_digit() {
            digits += 1;
            continue;
        }
        if *ch == '+' {
            if index != 0 {
                return false;
            }
            continue;
        }
        if *ch == ' ' || *ch == '-' || *ch == '(' || *ch == ')' {
            continue;
        }
        return false;
    }
    digits >= 3
}

fn percent_encode(value: &str) -> String {
    let mut out = String::new();
    for byte in value.as_bytes() {
        let ch = *byte as char;
        if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.' | '~') {
            out.push(ch);
        } else {
            out.push_str(&format!("%{:02X}", byte));
        }
    }
    out
}

fn percent_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[index + 1..index + 3]).ok();
            if let Some(byte) = hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(byte);
                index += 3;
                continue;
            }
        }
        if bytes[index] == b'+' {
            out.push(b' ');
        } else {
            out.push(bytes[index]);
        }
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn build_pairing_link(ip: &str, port: u16, token: &str, name: &str) -> MobileBridgeLink {
    let url = format!("http://{ip}:{port}");
    let uri = format!(
        "catrace://pair?url={}&token={}&name={}",
        percent_encode(&url),
        percent_encode(token),
        percent_encode(name)
    );
    MobileBridgeLink {
        ip: ip.to_string(),
        url,
        uri,
    }
}

fn address_priority(ip: std::net::Ipv4Addr) -> u8 {
    let octets = ip.octets();
    if octets[0] == 192 && octets[1] == 168 {
        0
    } else if octets[0] == 10 {
        1
    } else if octets[0] == 172 && (16..=31).contains(&octets[1]) {
        2
    } else {
        3
    }
}

fn local_ipv4_addresses() -> Vec<String> {
    let mut ips: Vec<std::net::Ipv4Addr> = Vec::new();
    if let Ok(interfaces) = if_addrs::get_if_addrs() {
        for iface in interfaces {
            if let if_addrs::IfAddr::V4(v4) = iface.addr {
                if v4.ip.is_loopback() || v4.ip.is_link_local() || v4.ip.is_unspecified() {
                    continue;
                }
                if !ips.contains(&v4.ip) {
                    ips.push(v4.ip);
                }
            }
        }
    }
    if ips.is_empty() {
        // Fallback: UDP connect only performs route selection; no packet is sent.
        if let Ok(socket) = std::net::UdpSocket::bind("0.0.0.0:0") {
            if socket.connect("192.168.1.1:80").is_ok() {
                if let Ok(addr) = socket.local_addr() {
                    if let std::net::IpAddr::V4(v4) = addr.ip() {
                        if !v4.is_loopback() {
                            ips.push(v4);
                        }
                    }
                }
            }
        }
    }
    ips.sort_by_key(|ip| (address_priority(*ip), *ip));
    ips.into_iter().map(|ip| ip.to_string()).collect()
}

fn build_pairing_links(addresses: &[String], port: u16, token: &str, name: &str) -> Vec<MobileBridgeLink> {
    if addresses.is_empty() {
        return vec![build_pairing_link("127.0.0.1", port, token, name)];
    }
    let mut seen = Vec::new();
    for ip in addresses {
        let trimmed = ip.trim();
        if trimmed.is_empty() || seen.iter().any(|item: &String| item == trimmed) {
            continue;
        }
        seen.push(trimmed.to_string());
    }
    if seen.is_empty() {
        return vec![build_pairing_link("127.0.0.1", port, token, name)];
    }
    seen.iter()
        .map(|ip| build_pairing_link(ip, port, token, name))
        .collect()
}

fn normalize_phone_event(raw: PhoneEventRaw) -> Result<NormalizedEvent, String> {
    let kind = clip(raw.kind.as_deref(), 40);
    if kind.is_empty() {
        return Err("missing type".into());
    }
    let device_id = clip(raw.device_id.as_deref(), 80);
    if device_id.is_empty() {
        return Err("missing deviceId".into());
    }
    let device_name = {
        let name = clip(raw.device_name.as_deref(), 60);
        if name.is_empty() {
            "Android".into()
        } else {
            name
        }
    };
    let at = raw.at.filter(|v| *v > 0).unwrap_or_else(now_ms);

    match kind.as_str() {
        "presence" => {
            let screen_on = raw
                .screen_on
                .ok_or_else(|| "screenOn must be boolean".to_string())?;
            Ok(NormalizedEvent::Presence {
                device_id,
                device_name,
                screen_on,
                at,
            })
        }
        "notification" => {
            let title = clip(raw.title.as_deref(), 200);
            let body = clip(raw.body.as_deref(), 4000);
            if title.is_empty() && body.is_empty() {
                return Err("title or body required".into());
            }
            let package_name = {
                let pkg = clip(raw.package_name.as_deref(), 200);
                if pkg.is_empty() {
                    "unknown".into()
                } else {
                    pkg
                }
            };
            let app_name = {
                let app = clip(raw.app_name.as_deref(), 100);
                if app.is_empty() {
                    package_name.clone()
                } else {
                    app
                }
            };
            let reply_key = clip(raw.reply_key.as_deref(), 500);
            let can_reply = raw.can_reply == Some(true) && !reply_key.is_empty();
            let sms_sender = if is_sms_package(&package_name) && is_likely_sms_number(&title) {
                title.clone()
            } else {
                String::new()
            };
            let title = if title.is_empty() {
                app_name.clone()
            } else {
                title
            };
            let posted_at = raw.posted_at.filter(|v| *v > 0).unwrap_or_else(now_ms);
            Ok(NormalizedEvent::Notification {
                device_id,
                device_name,
                package_name,
                app_name,
                title,
                body,
                id: clip(raw.id.as_deref(), 80),
                posted_at,
                can_reply,
                reply_key,
                sms_sender,
                at,
            })
        }
        "reply-result" => Ok(NormalizedEvent::ReplyResult {
            device_id,
            device_name,
            command_id: clip(raw.command_id.as_deref(), 100),
            ok: raw.ok == Some(true),
            error: clip(raw.error.as_deref(), 200),
            at,
        }),
        other => Err(format!("unknown type: {other}")),
    }
}

fn command_matches(command: &RemoteCommand, device_id: &str) -> bool {
    match command.device_id.as_deref() {
        None | Some("") => true,
        Some(target) => device_id.is_empty() || target == device_id,
    }
}

fn take_command_for(commands: &mut VecDeque<RemoteCommand>, device_id: &str) -> Option<RemoteCommand> {
    let index = commands.iter().position(|cmd| command_matches(cmd, device_id))?;
    commands.remove(index)
}

fn bearer_matches(header: &str, expected: &str) -> bool {
    if expected.is_empty() {
        return false;
    }
    let raw = header.trim();
    let bytes = raw.as_bytes();
    let token = if bytes.len() >= 7 && bytes[..7].eq_ignore_ascii_case(b"bearer ") {
        raw[7..].trim()
    } else {
        raw
    };
    let a = token.as_bytes();
    let b = expected.as_bytes();
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn split_url(url: &str) -> (String, String) {
    match url.split_once('?') {
        Some((path, query)) => (path.to_string(), query.to_string()),
        None => (url.to_string(), String::new()),
    }
}

fn query_param(query: &str, key: &str) -> Option<String> {
    for pair in query.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        if percent_decode(k) == key {
            return Some(percent_decode(v));
        }
    }
    None
}

fn auth_header(request: &tiny_http::Request) -> String {
    request
        .headers()
        .iter()
        .find(|h| h.field.equiv("Authorization"))
        .map(|h| h.value.as_str().to_string())
        .unwrap_or_default()
}

fn respond_json(request: tiny_http::Request, status: u16, value: serde_json::Value) {
    let data = serde_json::to_vec(&value).unwrap_or_else(|_| b"{}".to_vec());
    let mut response = tiny_http::Response::from_data(data).with_status_code(status);
    if let Ok(header) =
        tiny_http::Header::from_bytes(&b"Content-Type"[..], &b"application/json; charset=utf-8"[..])
    {
        response.add_header(header);
    }
    if let Ok(header) = tiny_http::Header::from_bytes(&b"Connection"[..], &b"close"[..]) {
        response.add_header(header);
    }
    let _ = request.respond(response);
}

fn read_body(request: &mut tiny_http::Request) -> Result<Vec<u8>, (u16, String)> {
    let mut buffer = Vec::new();
    request
        .as_reader()
        .take((MAX_BODY_BYTES + 1) as u64)
        .read_to_end(&mut buffer)
        .map_err(|_| (400u16, "failed to read body".to_string()))?;
    if buffer.len() > MAX_BODY_BYTES {
        return Err((413, "body too large".into()));
    }
    Ok(buffer)
}

/// Records the phone's screen-on evidence as a minute activity source.
pub fn record_phone_activity(db: &Db) {
    let now = chrono::Local::now().timestamp();
    let timestamp = crate::activity::record_timestamp_for_observation(now);
    let source = format!("plugin.{ACTIVITY_SOURCE_PLUGIN}.{ACTIVITY_SOURCE}");
    if let Err(e) = db.upsert_activity_source(timestamp, &source, true, now) {
        log_warn!("mobile-bridge", "activity source write failed: {}", e);
        return;
    }
    let create_if_missing = timestamp <= now / 60 * 60;
    if let Err(e) = db.recompute_record_active(timestamp, create_if_missing) {
        log_warn!("mobile-bridge", "activity recompute failed: {}", e);
    }
}

/// Broadcasts on UDP 26528 looking for phones showing the pairing screen.
pub fn discover_phones(timeout: Duration) -> Vec<DiscoveredPhone> {
    let socket = match std::net::UdpSocket::bind("0.0.0.0:0") {
        Ok(socket) => socket,
        Err(_) => return Vec::new(),
    };
    let _ = socket.set_broadcast(true);
    let _ = socket.set_read_timeout(Some(Duration::from_millis(200)));
    let payload = json!({
        "service": PHONE_DISCOVERY_MARKER,
        "version": 1,
    })
    .to_string();
    let mut targets = vec![std::net::SocketAddr::from((
        [255, 255, 255, 255],
        MOBILE_DISCOVERY_PORT,
    ))];
    if let Ok(interfaces) = if_addrs::get_if_addrs() {
        for iface in interfaces {
            if let if_addrs::IfAddr::V4(v4) = iface.addr {
                if let Some(broadcast) = v4.broadcast {
                    targets.push(std::net::SocketAddr::new(
                        std::net::IpAddr::V4(broadcast),
                        MOBILE_DISCOVERY_PORT,
                    ));
                }
            }
        }
    }
    let deadline = Instant::now() + timeout;
    let mut next_send = Instant::now();
    let mut found: Vec<DiscoveredPhone> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    while Instant::now() < deadline {
        if Instant::now() >= next_send {
            for target in &targets {
                let _ = socket.send_to(payload.as_bytes(), target);
            }
            next_send = Instant::now() + Duration::from_millis(400);
        }
        let mut buffer = [0u8; 1024];
        match socket.recv_from(&mut buffer) {
            Ok((size, addr)) => {
                let text = String::from_utf8_lossy(&buffer[..size]);
                let Ok(announce) = serde_json::from_str::<PhoneAnnounce>(&text) else {
                    continue;
                };
                if announce.service != PHONE_ANNOUNCE_SERVICE {
                    continue;
                }
                let device_id = announce.device_id.trim().to_string();
                if device_id.is_empty() || seen.contains(&device_id) {
                    continue;
                }
                seen.push(device_id.clone());
                found.push(DiscoveredPhone {
                    device_id,
                    device_name: if announce.device_name.trim().is_empty() {
                        "Android".into()
                    } else {
                        announce.device_name.trim().chars().take(60).collect()
                    },
                    host: addr.ip().to_string(),
                });
            }
            Err(error)
                if error.kind() == std::io::ErrorKind::WouldBlock
                    || error.kind() == std::io::ErrorKind::TimedOut =>
            {
                continue;
            }
            Err(_) => break,
        }
    }
    found
}

impl BridgeInner {
    fn build(
        db: Db,
        config_store: Arc<dyn MobileConfigStore>,
        hostname: String,
        publish: PublishFn,
        observe_activity: ActivityFn,
        activity_period: Duration,
        discovery_port: u16,
    ) -> Arc<Self> {
        let config = load_config(config_store.as_ref());
        let devices = load_devices(&db);
        let inner = Arc::new(Self {
            config: RwLock::new(config),
            config_store,
            hostname,
            db,
            publish,
            observe_activity,
            commands: Mutex::new(VecDeque::new()),
            command_cond: Condvar::new(),
            devices: Mutex::new(devices),
            reply_targets: Mutex::new(HashMap::new()),
            pairing: Mutex::new(PairingState::default()),
            stats: Mutex::new(MobileBridgeStats::default()),
            server: Mutex::new(None),
            listen_error: Mutex::new(String::new()),
            command_seq: AtomicU64::new(0),
            activity_last: Mutex::new(None),
            activity_period,
        });
        start_discovery_responder(&inner, discovery_port);
        inner
    }

    pub fn new(
        db: Db,
        config_store: Arc<dyn MobileConfigStore>,
        publish: PublishFn,
        observe_activity: ActivityFn,
    ) -> Arc<Self> {
        let inner = Self::build(
            db,
            config_store,
            local_hostname(),
            publish,
            observe_activity,
            ACTIVITY_TICK_PERIOD,
            MOBILE_DISCOVERY_PORT,
        );
        let startup = inner.config.read().map(|c| (c.enabled, c.port)).ok();
        if let Some((true, port)) = startup {
            if let Err(error) = inner.start_server(port) {
                if let Ok(mut guard) = inner.listen_error.lock() {
                    *guard = error.clone();
                }
                log_warn!("mobile-bridge", "{}", error);
            }
        }
        start_activity_ticker(&inner);
        inner
    }

    fn status(&self) -> MobileBridgeStatus {
        let config = self.config.read().map(|c| c.clone()).unwrap_or(BridgeConfig {
            enabled: true,
            port: MOBILE_BRIDGE_DEFAULT_PORT,
            token: String::new(),
            desktop_name: String::new(),
        });
        let name = effective_desktop_name(&config.desktop_name, &self.hostname);
        let addresses = local_ipv4_addresses();
        let links = build_pairing_links(&addresses, config.port, &config.token, &name);
        let now = now_ms();
        let mut devices: Vec<MobileBridgeDeviceView> = self
            .devices
            .lock()
            .map(|map| {
                map.values()
                    .map(|device| MobileBridgeDeviceView {
                        id: device.id.clone(),
                        name: device.name.clone(),
                        online: device.last_poll_at > 0 && now - device.last_poll_at < ONLINE_WINDOW_MS,
                        screen_on: device.screen_on,
                        last_seen_at: device.last_seen_at,
                        last_notification_at: device.last_notification_at,
                    })
                    .collect()
            })
            .unwrap_or_default();
        devices.sort_by(|a, b| b.last_seen_at.cmp(&a.last_seen_at));
        let running = self
            .server
            .lock()
            .map(|guard| guard.is_some())
            .unwrap_or(false);
        let listen_error = self
            .listen_error
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_default();
        let stats = self.stats.lock().map(|s| s.clone()).unwrap_or_default();
        MobileBridgeStatus {
            enabled: config.enabled,
            running,
            port: config.port,
            listen_error,
            token: config.token,
            desktop_name: name,
            hostname: self.hostname.clone(),
            addresses,
            links,
            devices,
            stats,
        }
    }

    fn start_server(self: &Arc<Self>, port: u16) -> Result<(), String> {
        let server = tiny_http::Server::http(&format!("0.0.0.0:{port}"))
            .map_err(|e| format!("监听端口 {port} 失败：{e}"))?;
        let runtime = self.spawn_server(server);
        if let Ok(mut guard) = self.server.lock() {
            *guard = Some(runtime);
        }
        if let Ok(mut guard) = self.listen_error.lock() {
            guard.clear();
        }
        Ok(())
    }

    fn spawn_server(self: &Arc<Self>, server: tiny_http::Server) -> ServerRuntime {
        let stop = Arc::new(AtomicBool::new(false));
        let stop_thread = stop.clone();
        let weak = Arc::downgrade(self);
        let join = thread::spawn(move || {
            while !stop_thread.load(Ordering::SeqCst) {
                match server.recv_timeout(Duration::from_millis(200)) {
                    Ok(Some(request)) => {
                        let Some(inner) = weak.upgrade() else {
                            break;
                        };
                        thread::spawn(move || handle_request(request, &inner));
                    }
                    Ok(None) => {}
                    Err(e) => {
                        log_warn!("mobile-bridge", "http recv error: {}", e);
                        thread::sleep(Duration::from_millis(100));
                    }
                }
            }
        });
        ServerRuntime { stop, join }
    }

    fn stop_server(&self) {
        let runtime = self.server.lock().ok().and_then(|mut guard| guard.take());
        if let Some(runtime) = runtime {
            runtime.stop.store(true, Ordering::SeqCst);
            let _ = runtime.join.join();
        }
    }

    #[cfg(test)]
    pub fn stop(&self) {
        self.stop_server();
    }

    fn observe_activity_now(&self) {
        if let Ok(mut last) = self.activity_last.lock() {
            *last = Some(Instant::now());
        }
        (self.observe_activity)();
    }

    fn handle_event(&self, event: NormalizedEvent) {
        match event {
            NormalizedEvent::Presence {
                device_id,
                device_name,
                screen_on,
                at,
            } => {
                let snapshot = {
                    let mut devices = match self.devices.lock() {
                        Ok(guard) => guard,
                        Err(_) => return,
                    };
                    let device = devices
                        .entry(device_id.clone())
                        .or_insert_with(|| DeviceState::new(&device_id, &device_name));
                    if !device_name.trim().is_empty() {
                        device.name = device_name.trim().chars().take(60).collect();
                    }
                    device.screen_on = Some(screen_on);
                    device.last_seen_at = at;
                    devices.clone()
                };
                save_devices(&self.db, &snapshot);
                if screen_on {
                    self.observe_activity_now();
                }
                log_info!(
                    "mobile-bridge",
                    "presence {}: screen {}",
                    device_id,
                    if screen_on { "on" } else { "off" }
                );
            }
            NormalizedEvent::Notification {
                device_id,
                device_name,
                package_name,
                app_name,
                title,
                body,
                id,
                posted_at,
                can_reply,
                reply_key,
                sms_sender,
                at,
            } => {
                let snapshot = {
                    let mut devices = match self.devices.lock() {
                        Ok(guard) => guard,
                        Err(_) => return,
                    };
                    let device = devices
                        .entry(device_id.clone())
                        .or_insert_with(|| DeviceState::new(&device_id, &device_name));
                    if !device_name.trim().is_empty() {
                        device.name = device_name.trim().chars().take(60).collect();
                    }
                    device.last_seen_at = at;
                    device.last_notification_at = now_ms();
                    devices.clone()
                };
                save_devices(&self.db, &snapshot);

                let replyable = can_reply || !sms_sender.is_empty();
                let reply_channel = if sms_sender.is_empty() { "notification" } else { "sms" };
                let auto_hide_ms = if replyable { 0 } else { 8000 };
                let payload = json!({
                    "device_id": device_id,
                    "device_name": device_name,
                    "package_name": package_name,
                    "app_name": app_name,
                    "title": title,
                    "body": body,
                    "posted_at": posted_at,
                    "can_reply": can_reply,
                    "replyable": replyable,
                    "reply_key": reply_key,
                    "reply_channel": reply_channel,
                    "reply_to": sms_sender,
                    "auto_hide_ms": auto_hide_ms,
                });
                let dedupe_suffix = if id.is_empty() {
                    format!("{posted_at}-{title}")
                } else {
                    id.clone()
                };
                let toast = OutgoingToast {
                    event_type: "mobile.notification".into(),
                    kind: "mobile".into(),
                    title: title.clone(),
                    body: body.clone(),
                    level: EventLevel::Info,
                    sticky: replyable,
                    payload,
                    dedupe_key: Some(format!("mobile:{device_id}:{dedupe_suffix}")),
                };
                let title_len = title.chars().count();
                match (self.publish)(toast) {
                    Ok(event_id) => {
                        if replyable {
                            self.remember_reply_target(
                                event_id,
                                ReplyTarget {
                                    device_id: device_id.clone(),
                                    channel: reply_channel.to_string(),
                                    reply_key: if reply_key.is_empty() {
                                        None
                                    } else {
                                        Some(reply_key)
                                    },
                                    to: if sms_sender.is_empty() {
                                        None
                                    } else {
                                        Some(sms_sender)
                                    },
                                },
                            );
                        }
                        if let Ok(mut stats) = self.stats.lock() {
                            stats.notifications += 1;
                        }
                        log_info!(
                            "mobile-bridge",
                            "notification forwarded: device={} app={} title_len={} replyable={}",
                            device_id,
                            app_name,
                            title_len,
                            replyable
                        );
                    }
                    Err(error) => {
                        log_warn!("mobile-bridge", "publish notification failed: {}", error);
                    }
                }
            }
            NormalizedEvent::ReplyResult {
                device_id,
                device_name,
                command_id,
                ok,
                error,
                at,
            } => {
                if let Ok(mut devices) = self.devices.lock() {
                    if let Some(device) = devices.get_mut(&device_id) {
                        device.last_seen_at = at;
                        if !device_name.trim().is_empty() {
                            device.name = device_name.trim().chars().take(60).collect();
                        }
                    }
                }
                if let Ok(mut stats) = self.stats.lock() {
                    stats.reply_results += 1;
                }
                log_info!(
                    "mobile-bridge",
                    "reply result: command={} ok={}",
                    command_id,
                    ok
                );
                if ok {
                    return;
                }
                let reason = if error.is_empty() {
                    "未知错误".to_string()
                } else {
                    error
                };
                let toast = OutgoingToast {
                    event_type: "mobile.reply_failed".into(),
                    kind: "mobile".into(),
                    title: "回复发送失败".into(),
                    body: format!("{device_name}：{reason}"),
                    level: EventLevel::Warning,
                    sticky: false,
                    payload: json!({
                        "mode": "reply_failed",
                        "device_id": device_id,
                        "device_name": device_name,
                        "command_id": command_id,
                        "error": reason,
                        "auto_hide_ms": 8000,
                    }),
                    dedupe_key: Some(format!("mobile:fail:{command_id}:{}", now_ms())),
                };
                if let Err(e) = (self.publish)(toast) {
                    log_warn!("mobile-bridge", "publish reply-failed card failed: {}", e);
                }
            }
        }
    }

    fn remember_reply_target(&self, event_id: String, target: ReplyTarget) {
        if let Ok(mut guard) = self.reply_targets.lock() {
            if guard.len() >= MAX_REPLY_TARGETS && !guard.contains_key(&event_id) {
                if let Some(oldest) = guard.keys().next().cloned() {
                    guard.remove(&oldest);
                }
            }
            guard.insert(event_id, target);
        }
    }

    fn enqueue_command(&self, mut command: RemoteCommand) -> RemoteCommand {
        let seq = self.command_seq.fetch_add(1, Ordering::SeqCst) + 1;
        if command.id.trim().is_empty() {
            command.id = format!("cmd-{seq}");
        }
        if command.kind.trim().is_empty() {
            command.kind = default_command_kind();
        }
        if let Ok(mut queue) = self.commands.lock() {
            queue.push_back(command.clone());
            while queue.len() > MAX_COMMAND_QUEUE {
                queue.pop_front();
            }
        }
        self.command_cond.notify_all();
        command
    }

    fn handle_commands(&self, request: tiny_http::Request, query: &str) {
        let device_id = query_param(query, "deviceId").unwrap_or_default();
        let wait = query_param(query, "wait")
            .and_then(|raw| raw.parse::<u64>().ok())
            .unwrap_or(0)
            .min(COMMAND_WAIT_MAX_SECS);
        let device_id = device_id.trim().chars().take(80).collect::<String>();
        if !device_id.is_empty() {
            if let Ok(mut devices) = self.devices.lock() {
                let device = devices
                    .entry(device_id.clone())
                    .or_insert_with(|| DeviceState::new(&device_id, "Android"));
                device.last_poll_at = now_ms();
            }
        }
        let queue = self.commands.lock().ok();
        let Some(mut queue) = queue else {
            respond_json(request, 500, json!({"ok": false, "error": "queue unavailable"}));
            return;
        };
        if let Some(command) = take_command_for(&mut queue, &device_id) {
            respond_json(request, 200, json!({ "commands": [command] }));
            return;
        }
        if wait == 0 {
            respond_json(request, 200, json!({ "commands": [] }));
            return;
        }
        let deadline = Instant::now() + Duration::from_secs(wait);
        loop {
            if let Some(command) = take_command_for(&mut queue, &device_id) {
                respond_json(request, 200, json!({ "commands": [command] }));
                return;
            }
            let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
                respond_json(request, 200, json!({ "commands": [] }));
                return;
            };
            let (guard, timeout) = match self.command_cond.wait_timeout(queue, remaining) {
                Ok(result) => result,
                Err(_) => break,
            };
            queue = guard;
            if timeout.timed_out() {
                let response = match take_command_for(&mut queue, &device_id) {
                    Some(command) => json!({ "commands": [command] }),
                    None => json!({ "commands": [] }),
                };
                respond_json(request, 200, response);
                return;
            }
        }
        respond_json(request, 200, json!({ "commands": [] }));
    }

    fn persist_config(&self) -> Result<(), String> {
        let config = self.config.read().map_err(|e| e.to_string())?.clone();
        self.config_store.save(&MobilePluginConfig {
            enabled: config.enabled,
            port: config.port,
            token: config.token,
            desktop_name: config.desktop_name,
        })
    }

    pub fn update_config(
        self: &Arc<Self>,
        port: u16,
        desktop_name: &str,
    ) -> Result<MobileBridgeStatus, String> {
        if !(MIN_PORT..=MAX_PORT).contains(&port) {
            return Err(format!("端口范围应为 {MIN_PORT}–{MAX_PORT}"));
        }
        let name: String = desktop_name.trim().chars().take(60).collect();
        let (port_changed, enabled) = {
            let mut config = self.config.write().map_err(|e| e.to_string())?;
            let changed = config.port != port;
            config.port = port;
            config.desktop_name = name;
            (changed, config.enabled)
        };
        self.persist_config()?;
        let has_server = self
            .server
            .lock()
            .map(|guard| guard.is_some())
            .unwrap_or(false);
        if enabled && (port_changed || !has_server) {
            self.stop_server();
            if let Err(error) = self.start_server(port) {
                if let Ok(mut guard) = self.listen_error.lock() {
                    *guard = error.clone();
                }
                log_warn!("mobile-bridge", "{}", error);
            }
        }
        Ok(self.status())
    }

    pub fn rotate_token(&self) -> Result<MobileBridgeStatus, String> {
        let token = generate_token();
        {
            let mut config = self.config.write().map_err(|e| e.to_string())?;
            config.token = token;
        }
        self.persist_config()?;
        log_info!("mobile-bridge", "pairing token rotated");
        Ok(self.status())
    }

    pub fn set_enabled(self: &Arc<Self>, enabled: bool) -> Result<MobileBridgeStatus, String> {
        self.config_store.set_enabled(enabled)?;
        let port = {
            let mut config = self.config.write().map_err(|e| e.to_string())?;
            config.enabled = enabled;
            config.port
        };
        if enabled {
            let has_server = self
                .server
                .lock()
                .map(|guard| guard.is_some())
                .unwrap_or(false);
            if !has_server {
                if let Err(error) = self.start_server(port) {
                    if let Ok(mut guard) = self.listen_error.lock() {
                        *guard = error.clone();
                    }
                    log_warn!("mobile-bridge", "{}", error);
                }
            }
        } else {
            self.stop_server();
            if let Ok(mut devices) = self.devices.lock() {
                for device in devices.values_mut() {
                    device.screen_on = None;
                }
            }
            if let Ok(mut last) = self.activity_last.lock() {
                *last = None;
            }
        }
        log_info!("mobile-bridge", "plugin enabled={}", enabled);
        Ok(self.status())
    }

    fn prune_pairing_state(state: &mut PairingState) {
        let now = Instant::now();
        state
            .requests
            .retain(|request| now.duration_since(request.created_at) < PAIR_REQUEST_TTL);
        state
            .invites
            .retain(|invite| now.duration_since(invite.created_at) < PAIR_REQUEST_TTL);
    }

    fn register_paired_device(&self, device_id: &str, device_name: &str) {
        let snapshot = match self.devices.lock() {
            Ok(mut devices) => {
                let device = devices
                    .entry(device_id.to_string())
                    .or_insert_with(|| DeviceState::new(device_id, device_name));
                if !device_name.trim().is_empty() {
                    device.name = device_name.trim().chars().take(60).collect();
                }
                device.last_seen_at = now_ms();
                devices.clone()
            }
            Err(_) => return,
        };
        save_devices(&self.db, &snapshot);
    }

    fn auth_material(&self) -> (String, String, u16) {
        self.config
            .read()
            .map(|config| {
                (
                    config.token.clone(),
                    effective_desktop_name(&config.desktop_name, &self.hostname),
                    config.port,
                )
            })
            .unwrap_or_else(|_| (String::new(), "Catrace".into(), MOBILE_BRIDGE_DEFAULT_PORT))
    }

    /// Phone-initiated pairing: the phone asks, and the desktop user approves or rejects in the app.
    pub fn create_pair_request(&self, device_id: &str, device_name: &str) -> Result<(String, String), String> {
        let id = new_pairing_id();
        let name = if device_name.trim().is_empty() {
            "Android".to_string()
        } else {
            device_name.trim().chars().take(60).collect()
        };
        {
            let mut state = self.pairing.lock().map_err(|e| e.to_string())?;
            Self::prune_pairing_state(&mut state);
            while state.requests.len() >= 20 {
                state.requests.remove(0);
            }
            state.requests.push(PairRequestState {
                id: id.clone(),
                device_id: device_id.to_string(),
                device_name: name.clone(),
                created_at: Instant::now(),
                decision: PairDecision::Pending,
            });
        }
        let (_, desktop_name, _) = self.auth_material();
        log_info!("mobile-bridge", "pair request received: device={} ({})", device_id, name);
        Ok((id, desktop_name))
    }

    pub fn pair_request_status_json(&self, request_id: &str) -> Option<serde_json::Value> {
        let mut state = self.pairing.lock().ok()?;
        Self::prune_pairing_state(&mut state);
        let request = state.requests.iter().find(|r| r.id == request_id)?;
        let value = match &request.decision {
            PairDecision::Pending => json!({ "ok": true, "state": "pending" }),
            PairDecision::Approved {
                token,
                desktop_name,
                port,
            } => json!({
                "ok": true,
                "state": "approved",
                "token": token,
                "desktopName": desktop_name,
                "port": port,
            }),
            PairDecision::Rejected => json!({ "ok": true, "state": "rejected" }),
        };
        Some(value)
    }

    pub fn pending_pair_requests(&self) -> Vec<PairRequestView> {
        let Ok(mut state) = self.pairing.lock() else {
            return Vec::new();
        };
        Self::prune_pairing_state(&mut state);
        state
            .requests
            .iter()
            .filter(|request| matches!(request.decision, PairDecision::Pending))
            .map(|request| PairRequestView {
                request_id: request.id.clone(),
                device_id: request.device_id.clone(),
                device_name: request.device_name.clone(),
            })
            .collect()
    }

    pub fn respond_pair_request(&self, request_id: &str, approve: bool) -> Result<(), String> {
        let (token, desktop_name, port) = self.auth_material();
        let mut state = self.pairing.lock().map_err(|e| e.to_string())?;
        Self::prune_pairing_state(&mut state);
        let request = state
            .requests
            .iter_mut()
            .find(|request| request.id == request_id)
            .ok_or_else(|| "配对请求已过期".to_string())?;
        if !matches!(request.decision, PairDecision::Pending) {
            return Err("配对请求已处理".into());
        }
        if approve {
            request.decision = PairDecision::Approved {
                token,
                desktop_name,
                port,
            };
            self.register_paired_device(&request.device_id, &request.device_name);
        } else {
            request.decision = PairDecision::Rejected;
        }
        log_info!(
            "mobile-bridge",
            "pair request {} {}",
            request.id,
            if approve { "approved" } else { "rejected" }
        );
        Ok(())
    }

    /// Desktop-initiated pairing: create an invite the phone will see on its next poll.
    pub fn send_phone_invite(&self, device_id: &str, _device_name: &str) -> Result<String, String> {
        let id = new_pairing_id();
        {
            let mut state = self.pairing.lock().map_err(|e| e.to_string())?;
            Self::prune_pairing_state(&mut state);
            state
                .invites
                .retain(|invite| invite.device_id != device_id);
            state.invites.push(PhoneInviteState {
                id: id.clone(),
                device_id: device_id.to_string(),
                created_at: Instant::now(),
            });
        }
        log_info!("mobile-bridge", "pair invite sent: device={}", device_id);
        Ok(id)
    }

    pub fn pending_invite_json(&self, device_id: &str) -> serde_json::Value {
        let Ok(mut state) = self.pairing.lock() else {
            return json!({ "ok": true, "invite": null });
        };
        Self::prune_pairing_state(&mut state);
        let invite = state
            .invites
            .iter()
            .find(|invite| invite.device_id == device_id);
        match invite {
            Some(invite) => {
                let (_, desktop_name, _) = self.auth_material();
                json!({
                    "ok": true,
                    "invite": { "id": invite.id, "desktopName": desktop_name }
                })
            }
            None => json!({ "ok": true, "invite": null }),
        }
    }

    pub fn confirm_phone_invite(
        &self,
        invite_id: &str,
        device_id: &str,
        device_name: &str,
    ) -> Result<(String, String, u16), String> {
        let index = {
            let mut state = self.pairing.lock().map_err(|e| e.to_string())?;
            Self::prune_pairing_state(&mut state);
            state
                .invites
                .iter()
                .position(|invite| invite.id == invite_id && invite.device_id == device_id)
                .ok_or_else(|| "配对请求已过期".to_string())?
        };
        let mut state = self.pairing.lock().map_err(|e| e.to_string())?;
        if index < state.invites.len() {
            state.invites.remove(index);
        }
        drop(state);
        self.register_paired_device(device_id, device_name);
        log_info!("mobile-bridge", "pair invite confirmed: device={}", device_id);
        Ok(self.auth_material())
    }

    pub fn reject_phone_invite(&self, invite_id: &str, device_id: &str) -> Result<(), String> {
        let mut state = self.pairing.lock().map_err(|e| e.to_string())?;
        Self::prune_pairing_state(&mut state);
        state
            .invites
            .retain(|invite| !(invite.id == invite_id && invite.device_id == device_id));
        log_info!("mobile-bridge", "pair invite rejected by phone: device={}", device_id);
        Ok(())
    }

    pub fn reply(&self, event_id: &str, text: &str) -> Result<(), String> {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return Err("回复内容为空".into());
        }
        if trimmed.chars().count() > MAX_REPLY_CHARS {
            return Err("回复内容过长".into());
        }
        let target = self
            .reply_targets
            .lock()
            .map_err(|e| e.to_string())?
            .remove(event_id)
            .ok_or_else(|| "这条通知已失效，无法回复".to_string())?;
        let command = self.enqueue_command(RemoteCommand {
            id: String::new(),
            kind: "reply".into(),
            channel: Some(target.channel.clone()),
            reply_key: target.reply_key,
            to: target.to,
            text: trimmed.to_string(),
            device_id: Some(target.device_id),
        });
        if let Ok(mut stats) = self.stats.lock() {
            stats.replies += 1;
        }
        log_info!(
            "mobile-bridge",
            "reply queued: command={} channel={} len={}",
            command.id,
            command.channel.as_deref().unwrap_or(""),
            trimmed.chars().count()
        );
        Ok(())
    }

    pub fn send_test(&self) -> Result<(), String> {
        let title = "测试通知";
        let body = "Catrace Link 已就绪：手机上的通知会这样弹到电脑上。";
        let toast = OutgoingToast {
            event_type: "mobile.notification".into(),
            kind: "mobile".into(),
            title: title.into(),
            body: body.into(),
            level: EventLevel::Info,
            sticky: false,
            payload: json!({
                "mode": "test",
                "device_id": "test-device",
                "device_name": "测试手机",
                "package_name": "com.android.mms",
                "app_name": "信息",
                "title": title,
                "body": body,
                "can_reply": false,
                "replyable": false,
                "test": true,
                "auto_hide_ms": 8000,
            }),
            dedupe_key: Some(format!("mobile:test:{}", now_ms())),
        };
        (self.publish)(toast)
            .map(|_| ())
            .map_err(|e| format!("发布测试通知失败：{e}"))
    }
}

fn start_activity_ticker(inner: &Arc<BridgeInner>) {
    let weak = Arc::downgrade(inner);
    thread::spawn(move || loop {
        thread::sleep(ACTIVITY_TICKER_SLEEP);
        let Some(inner) = weak.upgrade() else {
            break;
        };
        let enabled = inner
            .config
            .read()
            .map(|config| config.enabled)
            .unwrap_or(false);
        let any_on = enabled
            && inner
                .devices
                .lock()
                .map(|devices| devices.values().any(|d| d.screen_on == Some(true)))
                .unwrap_or(false);
        if !any_on {
            if let Ok(mut last) = inner.activity_last.lock() {
                *last = None;
            }
            continue;
        }
        let due = match inner.activity_last.lock() {
            Ok(mut last) => match *last {
                None => {
                    *last = Some(Instant::now());
                    true
                }
                Some(previous) => {
                    if previous.elapsed() >= inner.activity_period {
                        *last = Some(Instant::now());
                        true
                    } else {
                        false
                    }
                }
            },
            Err(_) => false,
        };
        if due {
            (inner.observe_activity)();
        }
    });
}

fn handle_request(mut request: tiny_http::Request, inner: &Arc<BridgeInner>) {
    let method = request.method().as_str().to_ascii_uppercase();
    let url = request.url().to_string();
    let (path, query) = split_url(&url);
    let expected = inner.config.read().map(|c| c.token.clone()).unwrap_or_default();
    let authorized = bearer_matches(&auth_header(&request), &expected);

    match (method.as_str(), path.as_str()) {
        ("POST", "/v1/pair/request") => {
            let body = match read_body(&mut request) {
                Ok(bytes) => bytes,
                Err((status, message)) => {
                    respond_json(request, status, json!({ "ok": false, "error": message }));
                    return;
                }
            };
            let raw: PhonePairRequestBody = match serde_json::from_slice(&body) {
                Ok(value) => value,
                Err(error) => {
                    respond_json(
                        request,
                        400,
                        json!({ "ok": false, "error": format!("invalid json: {error}") }),
                    );
                    return;
                }
            };
            let device_id = clip(raw.device_id.as_deref(), 80);
            if device_id.is_empty() {
                respond_json(request, 400, json!({ "ok": false, "error": "missing deviceId" }));
                return;
            }
            match inner.create_pair_request(&device_id, &clip(raw.device_name.as_deref(), 60)) {
                Ok((request_id, desktop_name)) => respond_json(
                    request,
                    200,
                    json!({ "ok": true, "requestId": request_id, "desktopName": desktop_name }),
                ),
                Err(error) => respond_json(request, 500, json!({ "ok": false, "error": error })),
            }
        }
        ("GET", p) if p.starts_with("/v1/pair/request/") => {
            let request_id = &p["/v1/pair/request/".len()..];
            if request_id.is_empty() || request_id.contains('/') {
                respond_json(request, 404, json!({ "ok": false, "error": "not found" }));
                return;
            }
            match inner.pair_request_status_json(request_id) {
                Some(value) => respond_json(request, 200, value),
                None => respond_json(
                    request,
                    404,
                    json!({ "ok": false, "error": "配对请求不存在或已过期" }),
                ),
            }
        }
        ("GET", "/v1/pair/invite") => {
            let device_id = clip(query_param(&query, "deviceId").as_deref(), 80);
            if device_id.is_empty() {
                respond_json(request, 400, json!({ "ok": false, "error": "missing deviceId" }));
                return;
            }
            respond_json(request, 200, inner.pending_invite_json(&device_id));
        }
        ("POST", "/v1/pair/invite/confirm") => {
            let body = match read_body(&mut request) {
                Ok(bytes) => bytes,
                Err((status, message)) => {
                    respond_json(request, status, json!({ "ok": false, "error": message }));
                    return;
                }
            };
            let raw: InviteConfirmBody = match serde_json::from_slice(&body) {
                Ok(value) => value,
                Err(error) => {
                    respond_json(
                        request,
                        400,
                        json!({ "ok": false, "error": format!("invalid json: {error}") }),
                    );
                    return;
                }
            };
            let invite_id = clip(raw.invite_id.as_deref(), 80);
            let device_id = clip(raw.device_id.as_deref(), 80);
            let device_name = clip(raw.device_name.as_deref(), 60);
            if invite_id.is_empty() || device_id.is_empty() {
                respond_json(
                    request,
                    400,
                    json!({ "ok": false, "error": "missing inviteId or deviceId" }),
                );
                return;
            }
            match inner.confirm_phone_invite(&invite_id, &device_id, &device_name) {
                Ok((token, desktop_name, port)) => respond_json(
                    request,
                    200,
                    json!({
                        "ok": true,
                        "token": token,
                        "desktopName": desktop_name,
                        "port": port,
                    }),
                ),
                Err(error) => respond_json(request, 401, json!({ "ok": false, "error": error })),
            }
        }
        ("POST", "/v1/pair/invite/reject") => {
            let body = match read_body(&mut request) {
                Ok(bytes) => bytes,
                Err((status, message)) => {
                    respond_json(request, status, json!({ "ok": false, "error": message }));
                    return;
                }
            };
            let raw: InviteRejectBody = match serde_json::from_slice(&body) {
                Ok(value) => value,
                Err(error) => {
                    respond_json(
                        request,
                        400,
                        json!({ "ok": false, "error": format!("invalid json: {error}") }),
                    );
                    return;
                }
            };
            let invite_id = clip(raw.invite_id.as_deref(), 80);
            let device_id = clip(raw.device_id.as_deref(), 80);
            if invite_id.is_empty() || device_id.is_empty() {
                respond_json(
                    request,
                    400,
                    json!({ "ok": false, "error": "missing inviteId or deviceId" }),
                );
                return;
            }
            match inner.reject_phone_invite(&invite_id, &device_id) {
                Ok(()) => respond_json(request, 200, json!({ "ok": true })),
                Err(error) => respond_json(request, 500, json!({ "ok": false, "error": error })),
            }
        }
        ("GET", "/v1/ping") => {
            if !authorized {
                respond_json(request, 401, json!({ "ok": false, "error": "unauthorized" }));
                return;
            }
            let name = inner
                .config
                .read()
                .map(|c| effective_desktop_name(&c.desktop_name, &inner.hostname))
                .unwrap_or_else(|_| "Catrace".into());
            respond_json(
                request,
                200,
                json!({
                    "ok": true,
                    "service": "catrace-mobile-bridge",
                    "version": 1,
                    "name": name,
                }),
            );
        }
        ("POST", "/v1/mobile/events") => {
            if !authorized {
                respond_json(request, 401, json!({ "ok": false, "error": "unauthorized" }));
                return;
            }
            let body = match read_body(&mut request) {
                Ok(bytes) => bytes,
                Err((status, message)) => {
                    respond_json(request, status, json!({ "ok": false, "error": message }));
                    return;
                }
            };
            let raw: PhoneEventRaw = match serde_json::from_slice(&body) {
                Ok(value) => value,
                Err(error) => {
                    respond_json(
                        request,
                        400,
                        json!({ "ok": false, "error": format!("invalid json: {error}") }),
                    );
                    return;
                }
            };
            match normalize_phone_event(raw) {
                Ok(event) => {
                    inner.handle_event(event);
                    respond_json(request, 200, json!({ "ok": true }));
                }
                Err(error) => {
                    respond_json(request, 400, json!({ "ok": false, "error": error }));
                }
            }
        }
        ("GET", "/v1/mobile/commands") => {
            if !authorized {
                respond_json(request, 401, json!({ "ok": false, "error": "unauthorized" }));
                return;
            }
            inner.handle_commands(request, &query);
        }
        _ => {
            respond_json(request, 404, json!({ "ok": false, "error": "not found" }));
        }
    }
}

// ---------- Tauri commands ----------

#[tauri::command]
pub fn get_mobile_bridge_status(state: State<'_, Arc<BridgeInner>>) -> MobileBridgeStatus {
    state.status()
}

#[tauri::command]
pub fn set_mobile_bridge_enabled(
    state: State<'_, Arc<BridgeInner>>,
    enabled: bool,
) -> Result<MobileBridgeStatus, String> {
    state.inner().set_enabled(enabled)
}

#[tauri::command]
pub fn update_mobile_bridge_config(
    state: State<'_, Arc<BridgeInner>>,
    port: u16,
    desktop_name: String,
) -> Result<MobileBridgeStatus, String> {
    state.inner().update_config(port, &desktop_name)
}

#[tauri::command]
pub fn rotate_mobile_bridge_token(
    state: State<'_, Arc<BridgeInner>>,
) -> Result<MobileBridgeStatus, String> {
    state.rotate_token()
}

#[tauri::command]
pub async fn discover_mobile_phones() -> Result<Vec<DiscoveredPhone>, String> {
    tauri::async_runtime::spawn_blocking(|| discover_phones(Duration::from_millis(1600)))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn send_mobile_pair_invite(
    state: State<'_, Arc<BridgeInner>>,
    device_id: String,
    device_name: String,
) -> Result<String, String> {
    state.send_phone_invite(&device_id, &device_name)
}

#[tauri::command]
pub fn get_mobile_pair_requests(state: State<'_, Arc<BridgeInner>>) -> Vec<PairRequestView> {
    state.pending_pair_requests()
}

#[tauri::command]
pub fn respond_mobile_pair_request(
    state: State<'_, Arc<BridgeInner>>,
    request_id: String,
    approve: bool,
) -> Result<(), String> {
    state.respond_pair_request(&request_id, approve)
}

#[tauri::command]
pub fn send_mobile_bridge_test(state: State<'_, Arc<BridgeInner>>) -> Result<(), String> {
    state.send_test()
}

#[tauri::command]
pub fn reply_mobile_bridge(
    state: State<'_, Arc<BridgeInner>>,
    event_id: String,
    text: String,
) -> Result<(), String> {
    state.reply(&event_id, &text)
}

/// Builds the EventBus publish closure used by the running host.
pub fn bus_publisher(bus: EventBus) -> PublishFn {
    Arc::new(move |toast: OutgoingToast| {
        let event = BusEvent {
            id: String::new(),
            event_type: toast.event_type,
            source: EventSource::Internal,
            kind: toast.kind,
            display_mode: DisplayMode::Toast,
            level: toast.level,
            title: toast.title,
            body: toast.body,
            actions: Vec::new(),
            progress: None,
            sticky: Some(toast.sticky),
            payload: toast.payload,
            created_at: 0,
            updated_at: 0,
            status: EventStatus::Active,
            revision: 1,
            resolved_at: None,
            resolution: None,
            expires_at: None,
            correlation_id: None,
            dedupe_key: toast.dedupe_key,
        };
        bus.publish(event).map(|published| published.id)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::net::{TcpListener, TcpStream};

    fn temp_db() -> (Db, std::path::PathBuf) {
        let path = std::env::temp_dir().join(format!(
            "catrace-mobile-bridge-test-{}.db",
            Uuid::new_v4().simple()
        ));
        let db = Db::new(&path).expect("create test db");
        (db, path)
    }

    fn raw_request(port: u16, request: &str) -> (u16, String) {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connect bridge");
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        stream.write_all(request.as_bytes()).unwrap();
        stream.flush().unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        let status = response
            .split_whitespace()
            .nth(1)
            .and_then(|s| s.parse::<u16>().ok())
            .unwrap_or(0);
        let body = response
            .split_once("\r\n\r\n")
            .map(|(_, b)| b.to_string())
            .unwrap_or_default();
        (status, body)
    }

    fn get_request(port: u16, path: &str, token: Option<&str>) -> (u16, String) {
        let auth = token
            .map(|t| format!("Authorization: Bearer {t}\r\n"))
            .unwrap_or_default();
        raw_request(
            port,
            &format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\n{auth}Connection: close\r\n\r\n"),
        )
    }

    fn post_json(port: u16, path: &str, token: &str, body: &str) -> (u16, String) {
        raw_request(
            port,
            &format!(
                "POST {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            ),
        )
    }

    struct MemoryConfigStore {
        config: Mutex<MobilePluginConfig>,
    }

    impl MemoryConfigStore {
        fn new(config: MobilePluginConfig) -> Self {
            Self {
                config: Mutex::new(config),
            }
        }

        fn snapshot(&self) -> MobilePluginConfig {
            self.config.lock().unwrap().clone()
        }
    }

    impl MobileConfigStore for MemoryConfigStore {
        fn load(&self) -> MobilePluginConfig {
            self.snapshot()
        }

        fn save(&self, config: &MobilePluginConfig) -> Result<(), String> {
            *self.config.lock().unwrap() = config.clone();
            Ok(())
        }

        fn set_enabled(&self, enabled: bool) -> Result<(), String> {
            self.config.lock().unwrap().enabled = enabled;
            Ok(())
        }
    }

    struct TestBridge {
        inner: Arc<BridgeInner>,
        db_path: std::path::PathBuf,
        store: Arc<MemoryConfigStore>,
        port: u16,
        discovery_port: u16,
        published: Arc<Mutex<Vec<OutgoingToast>>>,
        activity: Arc<AtomicU64>,
    }

    impl Drop for TestBridge {
        fn drop(&mut self) {
            self.inner.stop();
            let _ = std::fs::remove_file(&self.db_path);
        }
    }

    fn start_test_bridge(period: Duration) -> TestBridge {
        start_test_bridge_with(None, period, false)
    }

    fn ensure_logging() {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            let dir = std::env::temp_dir().join("catrace-mobile-bridge-test-logs");
            crate::log::init(&dir);
        });
    }

    fn start_test_bridge_with(
        token: Option<&str>,
        period: Duration,
        start_ticker: bool,
    ) -> TestBridge {
        ensure_logging();
        let (db, db_path) = temp_db();
        let store = Arc::new(MemoryConfigStore::new(MobilePluginConfig {
            enabled: true,
            port: MOBILE_BRIDGE_DEFAULT_PORT,
            token: token.unwrap_or("test-token").to_string(),
            desktop_name: String::new(),
        }));
        let published = Arc::new(Mutex::new(Vec::new()));
        let published_sink = published.clone();
        let activity = Arc::new(AtomicU64::new(0));
        let activity_sink = activity.clone();
        let udp_probe = std::net::UdpSocket::bind("127.0.0.1:0").expect("bind udp probe");
        let discovery_port = udp_probe.local_addr().unwrap().port();
        drop(udp_probe);
        let inner = BridgeInner::build(
            db.clone(),
            store.clone(),
            "TEST-HOST".into(),
            Arc::new(move |toast| {
                let mut guard = published_sink.lock().unwrap();
                guard.push(toast);
                Ok(format!("evt-{}", guard.len()))
            }),
            Arc::new(move || {
                activity_sink.fetch_add(1, Ordering::SeqCst);
            }),
            period,
            discovery_port,
        );
        let server = tiny_http::Server::http("127.0.0.1:0").expect("bind test server");
        let port = server
            .server_addr()
            .to_ip()
            .map(|addr| addr.port())
            .expect("ephemeral port");
        {
            let runtime = inner.spawn_server(server);
            *inner.server.lock().unwrap() = Some(runtime);
        }
        if let Ok(mut config) = inner.config.write() {
            config.port = port;
        }
        store.config.lock().unwrap().port = port;
        if start_ticker {
            start_activity_ticker(&inner);
        }
        TestBridge {
            inner,
            db_path,
            store,
            port,
            discovery_port,
            published,
            activity,
        }
    }

    #[test]
    fn normalize_phone_event_validates_and_normalizes() {
        let base = || PhoneEventRaw {
            kind: Some("presence".into()),
            device_id: Some("dev-1".into()),
            device_name: Some("Pixel 6".into()),
            package_name: None,
            app_name: None,
            title: None,
            body: None,
            id: None,
            posted_at: None,
            can_reply: None,
            reply_key: None,
            screen_on: Some(true),
            at: Some(1000),
            command_id: None,
            ok: None,
            error: None,
        };
        assert_eq!(
            normalize_phone_event(base()).unwrap(),
            NormalizedEvent::Presence {
                device_id: "dev-1".into(),
                device_name: "Pixel 6".into(),
                screen_on: true,
                at: 1000,
            }
        );
        let mut missing_screen = base();
        missing_screen.screen_on = None;
        assert!(normalize_phone_event(missing_screen).is_err());
        let mut missing_device = base();
        missing_device.device_id = Some("  ".into());
        assert!(normalize_phone_event(missing_device).is_err());

        let sms = normalize_phone_event(PhoneEventRaw {
            kind: Some("notification".into()),
            device_id: Some("dev-1".into()),
            device_name: None,
            package_name: Some("com.android.mms".into()),
            app_name: None,
            title: Some("10086".into()),
            body: Some("话费账单".into()),
            id: Some("n1".into()),
            posted_at: Some(123),
            can_reply: Some(true),
            reply_key: Some("".into()),
            screen_on: None,
            at: None,
            command_id: None,
            ok: None,
            error: None,
        })
        .unwrap();
        match sms {
            NormalizedEvent::Notification {
                can_reply,
                reply_key,
                sms_sender,
                app_name,
                device_name,
                ..
            } => {
                assert!(!can_reply, "canReply requires replyKey");
                assert!(reply_key.is_empty());
                assert_eq!(sms_sender, "10086");
                assert_eq!(app_name, "com.android.mms");
                assert_eq!(device_name, "Android");
            }
            _ => panic!("expected notification"),
        }

        let empty = PhoneEventRaw {
            kind: Some("notification".into()),
            device_id: Some("dev-1".into()),
            device_name: None,
            package_name: None,
            app_name: None,
            title: Some("   ".into()),
            body: Some("".into()),
            id: None,
            posted_at: None,
            can_reply: None,
            reply_key: None,
            screen_on: None,
            at: None,
            command_id: None,
            ok: None,
            error: None,
        };
        assert!(normalize_phone_event(empty).is_err());
    }

    #[test]
    fn sms_fallback_and_pairing_helpers() {
        assert!(is_sms_package("com.android.mms"));
        assert!(is_sms_package("COM.GOOGLE.ANDROID.APPS.MESSAGING"));
        assert!(!is_sms_package("com.tencent.mm"));
        assert!(is_likely_sms_number("10086"));
        assert!(is_likely_sms_number("+86 138-0013-8000"));
        assert!(!is_likely_sms_number("张三"));
        assert!(!is_likely_sms_number("12"));

        let link = build_pairing_link("192.168.1.20", 26527, "a b+c", "书房 电脑");
        assert_eq!(link.url, "http://192.168.1.20:26527");
        assert_eq!(
            link.uri,
            "catrace://pair?url=http%3A%2F%2F192.168.1.20%3A26527&token=a%20b%2Bc&name=%E4%B9%A6%E6%88%BF%20%E7%94%B5%E8%84%91"
        );
        let fallback = build_pairing_links(&[], 26527, "t", "n");
        assert_eq!(fallback[0].ip, "127.0.0.1");
        let deduped = build_pairing_links(
            &["192.168.1.20".into(), "192.168.1.20".into(), "10.0.0.2".into()],
            26527,
            "t",
            "n",
        );
        assert_eq!(deduped.len(), 2);

        assert_eq!(address_priority(std::net::Ipv4Addr::new(192, 168, 1, 2)), 0);
        assert_eq!(address_priority(std::net::Ipv4Addr::new(10, 0, 0, 2)), 1);
        assert_eq!(address_priority(std::net::Ipv4Addr::new(172, 20, 0, 1)), 2);
        assert_eq!(address_priority(std::net::Ipv4Addr::new(198, 18, 0, 1)), 3);
        assert_eq!(effective_desktop_name(" 书房 ", "HOST"), "书房");
        assert_eq!(effective_desktop_name("", "HOST"), "HOST");
        assert_eq!(effective_desktop_name("", ""), "Catrace");
        assert_eq!(normalize_port(80), MOBILE_BRIDGE_DEFAULT_PORT);
        assert_eq!(normalize_port(26600), 26600);
        assert_eq!(query_param("deviceId=dev%2F1&wait=5", "deviceId").as_deref(), Some("dev/1"));
        assert_eq!(query_param("deviceId=d1&wait=5", "wait").as_deref(), Some("5"));
    }

    #[test]
    fn bearer_tokens_are_checked() {
        assert!(bearer_matches("Bearer secret", "secret"));
        assert!(bearer_matches("bearer secret", "secret"));
        assert!(bearer_matches("secret", "secret"));
        assert!(!bearer_matches("Bearer wrong", "secret"));
        assert!(!bearer_matches("", "secret"));
        assert!(!bearer_matches("Bearer secret", ""));
    }

    #[test]
    fn command_queue_is_fifo_targeted_and_bounded() {
        let mut queue = VecDeque::new();
        let make = |id: &str, device: Option<&str>| RemoteCommand {
            id: id.into(),
            kind: "reply".into(),
            channel: Some("notification".into()),
            reply_key: Some("k".into()),
            to: None,
            text: id.into(),
            device_id: device.map(|d| d.to_string()),
        };
        queue.push_back(make("one", Some("d1")));
        queue.push_back(make("two", Some("d2")));
        queue.push_back(make("three", None));
        assert_eq!(take_command_for(&mut queue, "d2").unwrap().id, "two");
        assert_eq!(take_command_for(&mut queue, "d2").unwrap().id, "three");
        assert_eq!(take_command_for(&mut queue, "d1").unwrap().id, "one");
        assert!(queue.is_empty());
    }

    #[test]
    fn http_ping_presence_notification_and_reply_roundtrip() {
        let bridge = start_test_bridge_with(Some("pair-token"), Duration::from_millis(60), true);
        let base_port = bridge.port;

        let (status, _) = get_request(base_port, "/v1/ping", None);
        assert_eq!(status, 401);
        let (status, _) = get_request(base_port, "/v1/ping", Some("wrong"));
        assert_eq!(status, 401);
        let (status, body) = get_request(base_port, "/v1/ping", Some("pair-token"));
        assert_eq!(status, 200);
        let json: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(json["service"], "catrace-mobile-bridge");
        assert_eq!(json["name"], "TEST-HOST");

        // presence turns activity observations on; the ticker keeps reporting while on.
        let (status, _) = post_json(
            base_port,
            "/v1/mobile/events",
            "pair-token",
            r#"{"type":"presence","deviceId":"dev-1","deviceName":"Pixel 6","screenOn":true,"at":1000}"#,
        );
        assert_eq!(status, 200);
        std::thread::sleep(Duration::from_millis(260));
        assert!(
            bridge.activity.load(Ordering::SeqCst) >= 2,
            "activity observations keep firing while screen on"
        );
        let status_info = bridge.inner.status();
        assert_eq!(status_info.devices.len(), 1);
        assert_eq!(status_info.devices[0].name, "Pixel 6");
        assert_eq!(status_info.devices[0].screen_on, Some(true));
        assert_eq!(status_info.devices[0].online, false, "presence is not a poll");

        // notification publishes a replyable card
        let (status, _) = post_json(
            base_port,
            "/v1/mobile/events",
            "pair-token",
            r#"{"type":"notification","deviceId":"dev-1","deviceName":"Pixel 6","id":"evt-1","packageName":"com.tencent.mm","appName":"微信","title":"张三","body":"今晚回家吃饭吗","postedAt":1700000000000,"canReply":true,"replyKey":"k1"}"#,
        );
        assert_eq!(status, 200);
        let toast = {
            let published = bridge.published.lock().unwrap();
            published.last().cloned().expect("notification toast")
        };
        assert_eq!(toast.event_type, "mobile.notification");
        assert_eq!(toast.kind, "mobile");
        assert_eq!(toast.title, "张三");
        assert_eq!(toast.body, "今晚回家吃饭吗");
        assert!(toast.sticky);
        assert_eq!(toast.payload["app_name"], "微信");
        assert_eq!(toast.payload["device_name"], "Pixel 6");
        assert_eq!(toast.payload["replyable"], true);
        assert_eq!(toast.payload["reply_channel"], "notification");
        assert_eq!(toast.payload["reply_key"], "k1");

        // long-poll waits for a reply command queued by the toast card
        let port = base_port;
        let poll_thread = std::thread::spawn(move || {
            raw_request(
                port,
                "GET /v1/mobile/commands?deviceId=dev-1&wait=5 HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer pair-token\r\nConnection: close\r\n\r\n",
            )
        });
        std::thread::sleep(Duration::from_millis(150));
        bridge.inner.reply("evt-1", " 好的，马上到 ").unwrap();
        let (status, body) = poll_thread.join().unwrap();
        assert_eq!(status, 200);
        let json: serde_json::Value = serde_json::from_str(&body).unwrap();
        let command = &json["commands"][0];
        assert!(command["id"].as_str().unwrap().starts_with("cmd-"));
        assert_eq!(command["kind"], "reply");
        assert_eq!(command["channel"], "notification");
        assert_eq!(command["replyKey"], "k1");
        assert_eq!(command["text"], "好的，马上到");
        assert!(command.get("deviceId").is_none());

        // repeated reply for the same card is rejected
        assert!(bridge.inner.reply("evt-1", "再来一次").is_err());

        // reply-result: ok logs only, failure publishes warning card
        let before = bridge.published.lock().unwrap().len();
        let (status, _) = post_json(
            base_port,
            "/v1/mobile/events",
            "pair-token",
            r#"{"type":"reply-result","deviceId":"dev-1","deviceName":"Pixel 6","commandId":"cmd-1","ok":true}"#,
        );
        assert_eq!(status, 200);
        assert_eq!(bridge.published.lock().unwrap().len(), before);
        let (status, _) = post_json(
            base_port,
            "/v1/mobile/events",
            "pair-token",
            r#"{"type":"reply-result","deviceId":"dev-1","deviceName":"Pixel 6","commandId":"cmd-2","ok":false,"error":"短信发送超时"}"#,
        );
        assert_eq!(status, 200);
        let failed = bridge.published.lock().unwrap().last().cloned().unwrap();
        assert_eq!(failed.event_type, "mobile.reply_failed");
        assert_eq!(failed.level, EventLevel::Warning);
        assert!(!failed.sticky);
        assert_eq!(failed.payload["error"], "短信发送超时");

        // screen off stops activity observations
        let count_before_off = bridge.activity.load(Ordering::SeqCst);
        let (status, _) = post_json(
            base_port,
            "/v1/mobile/events",
            "pair-token",
            r#"{"type":"presence","deviceId":"dev-1","deviceName":"Pixel 6","screenOn":false}"#,
        );
        assert_eq!(status, 200);
        std::thread::sleep(Duration::from_millis(160));
        let count_after_off = bridge.activity.load(Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(260));
        assert_eq!(bridge.activity.load(Ordering::SeqCst), count_after_off);
        assert!(count_after_off >= count_before_off);
        assert_eq!(
            bridge.inner.status().devices[0].screen_on,
            Some(false)
        );
    }

    #[test]
    fn sms_notification_marks_sms_channel_and_plain_notification_auto_hides() {
        let bridge = start_test_bridge(Duration::from_secs(30));
        let port = bridge.port;
        let (status, _) = post_json(
            port,
            "/v1/mobile/events",
            "test-token",
            r#"{"type":"notification","deviceId":"dev-1","packageName":"com.android.mms","appName":"信息","title":"10086","body":"话费账单","canReply":false,"replyKey":""}"#,
        );
        assert_eq!(status, 200);
        let toast = bridge.published.lock().unwrap().last().cloned().unwrap();
        assert!(toast.sticky);
        assert_eq!(toast.payload["replyable"], true);
        assert_eq!(toast.payload["reply_channel"], "sms");
        assert_eq!(toast.payload["reply_to"], "10086");

        let (status, _) = post_json(
            port,
            "/v1/mobile/events",
            "test-token",
            r#"{"type":"notification","deviceId":"dev-1","packageName":"com.example.news","appName":"新闻","title":"今日头条","body":"内容","canReply":false,"replyKey":""}"#,
        );
        assert_eq!(status, 200);
        let toast = bridge.published.lock().unwrap().last().cloned().unwrap();
        assert!(!toast.sticky);
        assert_eq!(toast.payload["replyable"], false);
        assert_eq!(toast.payload["auto_hide_ms"], 8000);
    }

    #[test]
    fn malformed_requests_and_unknown_routes_are_rejected() {
        let bridge = start_test_bridge(Duration::from_secs(30));
        let port = bridge.port;
        let (status, _) = post_json(port, "/v1/mobile/events", "test-token", "{oops");
        assert_eq!(status, 400);
        let (status, _) = post_json(
            port,
            "/v1/mobile/events",
            "test-token",
            r#"{"type":"presence","deviceId":"d1","screenOn":"yes"}"#,
        );
        assert_eq!(status, 400);
        let (status, _) = get_request(port, "/nope", Some("test-token"));
        assert_eq!(status, 404);
        let (status, body) = get_request(port, "/v1/mobile/commands?deviceId=d1&wait=0", Some("test-token"));
        assert_eq!(status, 200);
        assert!(body.contains("\"commands\":[]"));
    }

    #[test]
    fn config_update_rotates_port_and_token_and_send_test_publishes() {
        let bridge = start_test_bridge_with(Some("pair-token"), Duration::from_secs(30), false);
        let old_port = bridge.port;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let new_port = listener.local_addr().unwrap().port();
        drop(listener);

        let updated = bridge.inner.update_config(new_port, "新电脑").unwrap();
        assert_eq!(updated.port, new_port);
        assert!(updated.running);
        assert_eq!(updated.desktop_name, "新电脑");
        let persisted = bridge.store.snapshot();
        assert_eq!(persisted.port, new_port);
        assert_eq!(persisted.desktop_name, "新电脑");
        assert_eq!(persisted.token, "pair-token");

        let (status, body) = get_request(new_port, "/v1/ping", Some("pair-token"));
        assert_eq!(status, 200);
        assert!(body.contains("新电脑"));
        let mut old = TcpStream::connect(("127.0.0.1", old_port));
        // The old listener is torn down; a connection may fail or close immediately.
        if let Ok(stream) = old.as_mut() {
            stream.set_read_timeout(Some(Duration::from_millis(300))).ok();
            let _ = stream.write_all(b"GET /v1/ping HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n");
            let mut buf = [0u8; 1];
            let _ = stream.read(&mut buf);
        }

        let rotated = bridge.inner.rotate_token().unwrap();
        assert_eq!(rotated.token.len(), 64);
        assert_ne!(rotated.token, "pair-token");
        let (status, _) = get_request(new_port, "/v1/ping", Some("pair-token"));
        assert_eq!(status, 401);
        let (status, _) = get_request(new_port, "/v1/ping", Some(&rotated.token));
        assert_eq!(status, 200);

        bridge.inner.send_test().unwrap();
        let test_toast = bridge.published.lock().unwrap().last().cloned().unwrap();
        assert_eq!(test_toast.event_type, "mobile.notification");
        assert_eq!(test_toast.payload["test"], true);
        assert!(!test_toast.sticky);

        // invalid port rejected
        assert!(bridge.inner.update_config(80, "x").is_err());
        assert_eq!(bridge.store.snapshot().token, rotated.token);
    }

    #[test]
    fn load_config_generates_and_persists_missing_token() {
        let store = MemoryConfigStore::new(MobilePluginConfig {
            token: String::new(),
            ..Default::default()
        });
        let config = load_config(&store);
        assert_eq!(config.token.len(), 64);
        assert_eq!(store.snapshot().token, config.token);
        assert!(config.enabled);
        assert_eq!(config.port, MOBILE_BRIDGE_DEFAULT_PORT);
    }

    #[test]
    fn disabling_plugin_stops_listener_activity_and_enabling_restarts() {
        let bridge = start_test_bridge_with(Some("pair-token"), Duration::from_millis(60), true);
        let port = bridge.port;
        let (status, _) = post_json(
            port,
            "/v1/mobile/events",
            "pair-token",
            r#"{"type":"presence","deviceId":"dev-1","deviceName":"Pixel 6","screenOn":true}"#,
        );
        assert_eq!(status, 200);
        std::thread::sleep(Duration::from_millis(220));
        assert!(bridge.activity.load(Ordering::SeqCst) >= 2);

        let disabled = bridge.inner.set_enabled(false).unwrap();
        assert!(!disabled.enabled);
        assert!(!disabled.running);
        assert!(!bridge.store.snapshot().enabled);
        assert_eq!(
            bridge.inner.status().devices[0].screen_on,
            None,
            "disabling clears stale screen state"
        );
        std::thread::sleep(Duration::from_millis(120));
        let after_disable = bridge.activity.load(Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(240));
        assert_eq!(bridge.activity.load(Ordering::SeqCst), after_disable);
        assert!(
            TcpStream::connect(("127.0.0.1", port)).is_err(),
            "listener is closed while the plugin is disabled"
        );

        let enabled = bridge.inner.set_enabled(true).unwrap();
        assert!(enabled.enabled);
        assert!(enabled.running);
        assert!(bridge.store.snapshot().enabled);
        let (status, _) = get_request(port, "/v1/ping", Some("pair-token"));
        assert_eq!(status, 200);
    }

    #[test]
    fn discovery_responder_announces_enabled_bridge_and_stays_silent_when_disabled() {
        let bridge = start_test_bridge_with(Some("pair-token"), Duration::from_secs(30), false);
        let socket = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        socket
            .set_read_timeout(Some(Duration::from_millis(400)))
            .unwrap();
        let request = br#"{"service":"catrace-mobile-discover","version":1}"#;
        let mut buffer = [0u8; 1024];
        let mut response = None;
        for _ in 0..10 {
            socket
                .send_to(request, ("127.0.0.1", bridge.discovery_port))
                .unwrap();
            if let Ok((size, _)) = socket.recv_from(&mut buffer) {
                response = Some(String::from_utf8_lossy(&buffer[..size]).into_owned());
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let response = response.expect("discovery response");
        let json: serde_json::Value = serde_json::from_str(&response).unwrap();
        assert_eq!(json["service"], "catrace-mobile-bridge");
        assert_eq!(json["name"], "TEST-HOST");
        assert_eq!(json["port"], bridge.port);

        bridge.inner.set_enabled(false).unwrap();
        socket
            .set_read_timeout(Some(Duration::from_millis(300)))
            .unwrap();
        socket
            .send_to(request, ("127.0.0.1", bridge.discovery_port))
            .unwrap();
        assert!(socket.recv_from(&mut buffer).is_err(), "disabled bridge ignores discovery");
    }

    #[test]
    fn phone_initiated_pair_request_is_approved_or_rejected_by_desktop() {
        let bridge = start_test_bridge_with(Some("pair-token"), Duration::from_secs(30), false);
        let port = bridge.port;

        let bad = post_json(port, "/v1/pair/request", "unused", r#"{"deviceName":"Pixel"}"#);
        assert_eq!(bad.0, 400);

        let created = post_json(
            port,
            "/v1/pair/request",
            "unused",
            r#"{"deviceId":"dev-new","deviceName":"Pixel 6"}"#,
        );
        assert_eq!(created.0, 200);
        let json: serde_json::Value = serde_json::from_str(&created.1).unwrap();
        let request_id = json["requestId"].as_str().unwrap().to_string();
        assert_eq!(json["desktopName"], "TEST-HOST");
        assert_eq!(bridge.inner.pending_pair_requests().len(), 1);

        let status = get_request(port, &format!("/v1/pair/request/{request_id}"), None);
        assert_eq!(status.0, 200);
        assert!(status.1.contains("\"pending\""));

        bridge.inner.respond_pair_request(&request_id, true).unwrap();
        let approved = get_request(port, &format!("/v1/pair/request/{request_id}"), None);
        assert_eq!(approved.0, 200);
        let json: serde_json::Value = serde_json::from_str(&approved.1).unwrap();
        assert_eq!(json["state"], "approved");
        assert_eq!(json["token"], "pair-token");
        assert_eq!(json["desktopName"], "TEST-HOST");
        assert_eq!(json["port"], port);
        assert!(bridge.inner.pending_pair_requests().is_empty());
        assert!(bridge.inner.status().devices.iter().any(|d| d.id == "dev-new" && d.name == "Pixel 6"));
        assert!(bridge.inner.respond_pair_request(&request_id, true).is_err(), "already handled");

        let created2 = post_json(
            port,
            "/v1/pair/request",
            "unused",
            r#"{"deviceId":"dev-reject","deviceName":"Pixel 7"}"#,
        );
        let json: serde_json::Value = serde_json::from_str(&created2.1).unwrap();
        let request2 = json["requestId"].as_str().unwrap().to_string();
        bridge.inner.respond_pair_request(&request2, false).unwrap();
        let rejected = get_request(port, &format!("/v1/pair/request/{request2}"), None);
        assert!(rejected.1.contains("\"rejected\""));
        assert_eq!(get_request(port, "/v1/pair/request/missing", None).0, 404);
    }

    #[test]
    fn desktop_initiated_pair_invite_is_confirmed_or_rejected_by_phone() {
        let bridge = start_test_bridge_with(Some("pair-token"), Duration::from_secs(30), false);
        let port = bridge.port;
        let invite_id = bridge.inner.send_phone_invite("dev-phone", "Pixel 9").unwrap();

        let pending = get_request(port, "/v1/pair/invite?deviceId=dev-phone", None);
        assert_eq!(pending.0, 200);
        let json: serde_json::Value = serde_json::from_str(&pending.1).unwrap();
        assert_eq!(json["invite"]["id"], invite_id);
        assert_eq!(json["invite"]["desktopName"], "TEST-HOST");
        let other = get_request(port, "/v1/pair/invite?deviceId=other", None);
        assert!(other.1.contains("\"invite\":null"));
        assert_eq!(get_request(port, "/v1/pair/invite", None).0, 400);

        let wrong = post_json(
            port,
            "/v1/pair/invite/confirm",
            "unused",
            &format!(r#"{{"inviteId":"{invite_id}","deviceId":"other","deviceName":"Other"}}"#),
        );
        assert_eq!(wrong.0, 401);

        let confirmed = post_json(
            port,
            "/v1/pair/invite/confirm",
            "unused",
            &format!(r#"{{"inviteId":"{invite_id}","deviceId":"dev-phone","deviceName":"Pixel 9"}}"#),
        );
        assert_eq!(confirmed.0, 200);
        let json: serde_json::Value = serde_json::from_str(&confirmed.1).unwrap();
        assert_eq!(json["ok"], true);
        assert_eq!(json["token"], "pair-token");
        assert_eq!(json["desktopName"], "TEST-HOST");
        assert_eq!(json["port"], port);
        assert!(bridge.inner.status().devices.iter().any(|d| d.id == "dev-phone"));
        let after = get_request(port, "/v1/pair/invite?deviceId=dev-phone", None);
        assert!(after.1.contains("\"invite\":null"), "invite is consumed");

        let invite2 = bridge.inner.send_phone_invite("dev-phone", "Pixel 9").unwrap();
        let rejected = post_json(
            port,
            "/v1/pair/invite/reject",
            "unused",
            &format!(r#"{{"inviteId":"{invite2}","deviceId":"dev-phone"}}"#),
        );
        assert_eq!(rejected.0, 200);
        let after_reject = get_request(port, "/v1/pair/invite?deviceId=dev-phone", None);
        assert!(after_reject.1.contains("\"invite\":null"));
    }
}
