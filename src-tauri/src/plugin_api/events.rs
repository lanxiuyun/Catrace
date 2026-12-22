use std::sync::{Arc, Mutex};
use std::time::Instant;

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

fn build_activity_snapshot(
    active: bool,
    state: &ActivityState,
    fullscreen_active: bool,
) -> PluginApiActivitySnapshot {
    PluginApiActivitySnapshot {
        active,
        active_seconds: state.active_seconds,
        count: state.active_seconds,
        media_active: state.media_active_snapshot,
        fullscreen_active,
    }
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
    let now = chrono::Local::now().timestamp();
    record_plugin_activity_observation_at(db, plugin_id, source, at, active, now)
}

fn record_plugin_activity_observation_at(
    db: &Db,
    plugin_id: &str,
    source: &str,
    at: i64,
    active: bool,
    now: i64,
) -> Result<(), String> {
    crate::activity::validate_plugin_source(source)?;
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
    let fullscreen_gate = crate::activity::fullscreen_gate_applies(state.fullscreen_seconds);
    let active = crate::activity::resolve_minute_active(
        state.active_seconds,
        state.media_active_snapshot,
        state.screen.active(),
        &sources,
        fullscreen_gate,
    );
    Ok(build_activity_snapshot(active, &state, fullscreen_active))
}

#[tauri::command]
pub fn plugin_api_get_activity_now(
    window: tauri::WebviewWindow,
    plugins: State<'_, PluginManager>,
    activity: State<'_, Arc<Mutex<ActivityState>>>,
    plugin_id: String,
) -> Result<PluginApiActivitySnapshot, String> {
    require_plugin_api(&window, &plugins, &plugin_id)?;
    let fullscreen_active = crate::window_manager::is_fullscreen_reminder_open(window.app_handle());
    let state = activity.lock().map_err(|e| e.to_string())?;
    let input_active = crate::activity::input_is_active_now(
        state.last_active_sample_at,
        Instant::now(),
    );
    let active = crate::activity::resolve_now_active(
        input_active,
        state.media_active_snapshot,
        state.screen.active(),
        fullscreen_active,
    );
    Ok(build_activity_snapshot(active, &state, fullscreen_active))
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
    use super::{record_plugin_activity_observation_at, validate_records_range};
    use crate::activity::{
        record_timestamp_for_observation, resolve_from_sources, ActivitySource, SOURCE_INPUT,
    };
    use crate::db::Db;
    use std::path::Path;

    const NOW: i64 = 1_700_000_100;

    fn source(name: &str, active: bool) -> ActivitySource {
        ActivitySource {
            source: name.into(),
            active,
        }
    }

    #[test]
    fn records_range_rejects_empty_and_oversize() {
        assert!(validate_records_range(10, 10).is_err());
        assert!(validate_records_range(20, 10).is_err());
        assert!(validate_records_range(0, 31 * 24 * 60 * 60 + 1).is_err());
        assert!(validate_records_range(0, 31 * 24 * 60 * 60).is_ok());
        assert!(validate_records_range(1_700_000_000, 1_700_000_000 + 86_400).is_ok());
    }

    #[test]
    fn stores_current_and_late_observations_in_their_minute_buckets() {
        let db = Db::new(Path::new(":memory:")).unwrap();
        let current_ts = record_timestamp_for_observation(NOW);
        let late_at = NOW - 60;
        let late_ts = record_timestamp_for_observation(late_at);

        record_plugin_activity_observation_at(&db, "phone", "screen", NOW, true, NOW).unwrap();
        record_plugin_activity_observation_at(&db, "phone", "lock", late_at, false, NOW).unwrap();

        assert_eq!(
            db.get_activity_sources(current_ts).unwrap(),
            vec![source("plugin.phone.screen", true)]
        );
        assert_eq!(
            db.get_activity_sources(late_ts).unwrap(),
            vec![source("plugin.phone.lock", false)]
        );
    }

    #[test]
    fn enforces_observation_age_and_future_window() {
        let db = Db::new(Path::new(":memory:")).unwrap();

        record_plugin_activity_observation_at(&db, "phone", "old-ok", NOW - 180, true, NOW)
            .unwrap();
        let old = record_plugin_activity_observation_at(
            &db,
            "phone",
            "old-bad",
            NOW - 181,
            true,
            NOW,
        )
        .unwrap_err();
        assert!(old.contains("too old"));

        record_plugin_activity_observation_at(&db, "phone", "future-ok", NOW + 5, true, NOW)
            .unwrap();
        let future = record_plugin_activity_observation_at(
            &db,
            "phone",
            "future-bad",
            NOW + 6,
            true,
            NOW,
        )
        .unwrap_err();
        assert!(future.contains("future"));
    }

    #[test]
    fn rejects_invalid_plugin_sources() {
        let db = Db::new(Path::new(":memory:")).unwrap();
        for invalid in ["", "   ", "phone room", &"x".repeat(33)] {
            let result = record_plugin_activity_observation_at(
                &db, "phone", invalid, NOW, true, NOW,
            );
            assert!(
                result.is_err(),
                "source {invalid:?} should be rejected"
            );
        }
    }

    #[test]
    fn current_minute_observation_does_not_create_record_before_settle() {
        let db = Db::new(Path::new(":memory:")).unwrap();
        let current_ts = record_timestamp_for_observation(NOW);

        record_plugin_activity_observation_at(&db, "phone", "screen", NOW, true, NOW).unwrap();

        assert_eq!(
            db.get_activity_sources(current_ts).unwrap(),
            vec![source("plugin.phone.screen", true)]
        );
        assert!(db.get_records_since(0).unwrap().is_empty());
    }

    #[test]
    fn late_observation_creates_missing_record_with_unknown_process() {
        let db = Db::new(Path::new(":memory:")).unwrap();
        // Db::get_app_stats filters by the local calendar day. Keep the injected
        // clock fixed far in the future so this test does not depend on today's date.
        let now = 4_102_444_800;
        let late_at = now - 61;
        let ts = record_timestamp_for_observation(late_at);

        record_plugin_activity_observation_at(&db, "phone", "screen", late_at, true, now).unwrap();

        assert_eq!(db.get_records_since(ts).unwrap(), vec![(ts, true)]);
        assert_eq!(
            db.get_app_stats().unwrap(),
            vec![("unknown".to_string(), 1)]
        );
    }

    #[test]
    fn late_observation_recomputes_existing_record_from_fused_sources() {
        let db = Db::new(Path::new(":memory:")).unwrap();
        let ts = record_timestamp_for_observation(NOW - 61);
        let late_at = ts - 1;

        db.upsert_activity_source(ts, SOURCE_INPUT, false, ts)
            .unwrap();
        assert_eq!(
            db.settle_record_from_sources(ts, "work.exe").unwrap(),
            Some(false)
        );

        record_plugin_activity_observation_at(&db, "phone", "screen", late_at, true, NOW).unwrap();

        let sources = db.get_activity_sources(ts).unwrap();
        assert!(sources.contains(&source("plugin.phone.screen", true)));
        assert!(resolve_from_sources(&sources));
        assert_eq!(db.get_records_since(ts).unwrap(), vec![(ts, true)]);
    }
}
