use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use tauri::{Manager, State};

use super::require_plugin_api;
use crate::bus::EventBus;
use crate::db::Db;
use crate::event::{BusEvent, DisplayMode, EventLevel, EventSource, EventStatus};
use crate::plugin_commands::{publish_plugin_event, PluginPublishInput};
use crate::plugins::PluginManager;
use crate::ActivityState;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginNotificationInput {
    title: String,
    #[serde(default)]
    body: String,
    #[serde(default)]
    level: EventLevel,
    sticky: Option<bool>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginApiActivitySnapshot {
    active: bool,
    active_seconds: u32,
    /// Deprecated alias for `active_seconds`; kept for older plugins.
    count: u32,
    media_active: bool,
    fullscreen_active: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginActivityObservation {
    source: String,
    at: Option<i64>,
    active: bool,
}

const OBSERVATION_MAX_AGE_SECS: i64 = 180;
const OBSERVATION_FUTURE_SKEW_SECS: i64 = 5;

pub(crate) fn record_plugin_activity_observation(
    db: &Db,
    plugin_id: &str,
    source: &str,
    at: i64,
    active: bool,
) -> Result<(), String> {
    crate::activity::validate_plugin_source(source)?;
    let now = chrono::Local::now().timestamp();
    if at < now - OBSERVATION_MAX_AGE_SECS {
        return Err("activity observation is too old".into());
    }
    if at > now + OBSERVATION_FUTURE_SKEW_SECS {
        return Err("activity observation is in the future".into());
    }

    let timestamp = crate::activity::record_timestamp_for_observation(at);
    let source = format!("plugin.{plugin_id}.{}", source.trim());
    db.upsert_activity_source(timestamp, &source, active, now)
        .map_err(|e| e.to_string())?;
    // Late observations repair the minute's history, but never re-run reminders.
    // Only an already-finished minute may create a missing row; the current
    // minute is written by the settle loop with its real process name.
    let create_if_missing = timestamp <= now / 60 * 60;
    db.recompute_record_active(timestamp, create_if_missing)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn plugin_api_activity_observe(
    window: tauri::WebviewWindow,
    plugins: State<'_, PluginManager>,
    db: State<'_, Db>,
    plugin_id: String,
    observation: PluginActivityObservation,
) -> Result<(), String> {
    require_plugin_api(&window, &plugins, &plugin_id)?;
    let at = observation
        .at
        .unwrap_or_else(|| chrono::Local::now().timestamp());
    record_plugin_activity_observation(
        db.inner(),
        &plugin_id,
        &observation.source,
        at,
        observation.active,
    )
}

#[tauri::command]
pub fn plugin_api_notification_show(
    window: tauri::WebviewWindow,
    plugins: State<'_, PluginManager>,
    bus: State<'_, EventBus>,
    plugin_id: String,
    options: PluginNotificationInput,
) -> Result<BusEvent, String> {
    require_plugin_api(&window, &plugins, &plugin_id)?;
    let event_type = format!("{plugin_id}.notification");
    plugins.allows_event(&plugin_id, &plugin_id, &event_type)?;
    bus.publish(BusEvent {
        id: String::new(),
        event_type,
        source: EventSource::Plugin {
            name: plugin_id.clone(),
        },
        kind: plugin_id,
        display_mode: DisplayMode::Toast,
        level: options.level,
        title: options.title,
        body: options.body,
        actions: Vec::new(),
        progress: None,
        sticky: options.sticky,
        payload: serde_json::Value::Null,
        created_at: 0,
        updated_at: 0,
        status: EventStatus::Active,
        revision: 1,
        resolved_at: None,
        resolution: None,
        expires_at: None,
        correlation_id: None,
        dedupe_key: None,
    })
}

/// Close an active event created by this plugin.
#[tauri::command]
pub fn plugin_api_event_close(
    window: tauri::WebviewWindow,
    plugins: State<'_, PluginManager>,
    bus: State<'_, EventBus>,
    plugin_id: String,
    event_id: String,
) -> Result<BusEvent, String> {
    require_plugin_api(&window, &plugins, &plugin_id)?;
    let event = bus
        .active_events()?
        .into_iter()
        .find(|event| event.id == event_id)
        .ok_or_else(|| format!("active event not found: {event_id}"))?;
    if event.source != (crate::event::EventSource::Plugin { name: plugin_id.clone() }) {
        return Err("plugin may only close its own event".into());
    }
    bus.resolve(
        event.id,
        crate::event::EventResolution {
            kind: crate::event::ResolutionKind::Dismissed,
            action_id: None,
            payload: None,
        },
    )
}

#[tauri::command]
pub fn plugin_api_event_publish(
    window: tauri::WebviewWindow,
    plugins: State<'_, PluginManager>,
    bus: State<'_, EventBus>,
    plugin_id: String,
    event: PluginPublishInput,
) -> Result<BusEvent, String> {
    require_plugin_api(&window, &plugins, &plugin_id)?;
    publish_plugin_event(window.app_handle(), &plugins, &bus, &plugin_id, event)
}

#[tauri::command]
pub fn plugin_api_get_activity(
    window: tauri::WebviewWindow,
    plugins: State<'_, PluginManager>,
    activity: State<'_, Arc<Mutex<ActivityState>>>,
    db: State<'_, Db>,
    plugin_id: String,
) -> Result<PluginApiActivitySnapshot, String> {
    require_plugin_api(&window, &plugins, &plugin_id)?;
    let fullscreen_active = crate::window_manager::is_fullscreen_reminder_open(window.app_handle());
    let sources = db
        .get_activity_sources(crate::activity::current_record_timestamp())
        .unwrap_or_default();
    let state = activity.lock().map_err(|e| e.to_string())?;
    let active = crate::activity::resolve_active_with_sources(
        state.active_seconds > 0,
        state.media_active_snapshot,
        state.screen.active(),
        &sources,
        fullscreen_active,
    );
    Ok(PluginApiActivitySnapshot {
        active,
        active_seconds: state.active_seconds,
        count: state.active_seconds,
        media_active: state.media_active_snapshot,
        fullscreen_active,
    })
}

/// Last end-ts of a continuous idle streak ≥ rest plugin `break_minutes` (today).
#[tauri::command]
pub fn plugin_api_get_last_real_rest(
    window: tauri::WebviewWindow,
    plugins: State<'_, PluginManager>,
    db: State<'_, Db>,
    plugin_id: String,
) -> Result<Option<i64>, String> {
    require_plugin_api(&window, &plugins, &plugin_id)?;
    let break_minutes = crate::rest_plugin::load_config(window.app_handle())
        .break_minutes
        .clamp(1, 24 * 60);
    db.get_last_real_rest_ts(break_minutes)
        .map_err(|e| e.to_string())
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginApiActivityRecord {
    timestamp: i64,
    active: bool,
}

const MAX_RECORDS_SPAN_SECS: i64 = 31 * 24 * 60 * 60;

fn validate_records_range(from: i64, to: i64) -> Result<(), String> {
    if from >= to {
        return Err("from must be less than to".into());
    }
    let span = to
        .checked_sub(from)
        .ok_or_else(|| "record range must not exceed 31 days".to_string())?;
    if span > MAX_RECORDS_SPAN_SECS {
        return Err("record range must not exceed 31 days".into());
    }
    Ok(())
}

/// Historical minute records. `from`/`to` are unix seconds, half-open `[from, to)`.
/// Max span 31 days. Sparse: missing minutes are omitted.
#[tauri::command]
pub fn plugin_api_get_records(
    window: tauri::WebviewWindow,
    plugins: State<'_, PluginManager>,
    db: State<'_, Db>,
    plugin_id: String,
    from: i64,
    to: i64,
) -> Result<Vec<PluginApiActivityRecord>, String> {
    require_plugin_api(&window, &plugins, &plugin_id)?;
    validate_records_range(from, to)?;
    db.get_records_between(from, to)
        .map(|rows| {
            rows.into_iter()
                .map(|(timestamp, active)| PluginApiActivityRecord { timestamp, active })
                .collect()
        })
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::validate_records_range;

    #[test]
    fn records_range_rejects_empty_and_oversize() {
        assert!(validate_records_range(10, 10).is_err());
        assert!(validate_records_range(20, 10).is_err());
        assert!(validate_records_range(0, 31 * 24 * 60 * 60 + 1).is_err());
        assert!(validate_records_range(0, 31 * 24 * 60 * 60).is_ok());
        assert!(validate_records_range(1_700_000_000, 1_700_000_000 + 86_400).is_ok());
    }
}
