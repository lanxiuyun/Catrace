use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::{Map, Value};
use std::sync::{Mutex, MutexGuard};
use tauri::AppHandle;
use tauri_plugin_store::StoreExt;

pub const SETTINGS_STORE_PATH: &str = "settings.json";
const PLUGIN_CONFIG_PREFIX: &str = "plugin_config:";
static PLUGIN_CONFIG_LOCK: Mutex<()> = Mutex::new(());

fn plugin_key(plugin_id: &str) -> String {
    format!("{PLUGIN_CONFIG_PREFIX}{plugin_id}")
}

fn lock_plugin_config() -> Result<MutexGuard<'static, ()>, String> {
    PLUGIN_CONFIG_LOCK.lock().map_err(|e| e.to_string())
}

fn read_plugin_config_unlocked<T: DeserializeOwned>(
    app: &AppHandle,
    plugin_id: &str,
) -> Result<Option<T>, String> {
    let store = app.store(SETTINGS_STORE_PATH).map_err(|e| e.to_string())?;
    store
        .get(plugin_key(plugin_id))
        .map(serde_json::from_value)
        .transpose()
        .map_err(|e| e.to_string())
}

fn write_plugin_config_unlocked<T: Serialize>(
    app: &AppHandle,
    plugin_id: &str,
    config: &T,
) -> Result<(), String> {
    let store = app.store(SETTINGS_STORE_PATH).map_err(|e| e.to_string())?;
    let value = serde_json::to_value(config).map_err(|e| e.to_string())?;
    store.set(plugin_key(plugin_id), value);
    store.save().map_err(|e| e.to_string())
}

pub fn get_plugin_config<T: DeserializeOwned>(
    app: &AppHandle,
    plugin_id: &str,
) -> Result<Option<T>, String> {
    let _guard = lock_plugin_config()?;
    read_plugin_config_unlocked(app, plugin_id)
}

pub fn set_plugin_config<T: Serialize>(
    app: &AppHandle,
    plugin_id: &str,
    config: &T,
) -> Result<(), String> {
    let _guard = lock_plugin_config()?;
    write_plugin_config_unlocked(app, plugin_id, config)
}

pub fn get_plugin_config_entry(
    app: &AppHandle,
    plugin_id: &str,
    key: &str,
) -> Result<Option<Value>, String> {
    let _guard = lock_plugin_config()?;
    let config = read_plugin_config_unlocked::<Map<String, Value>>(app, plugin_id)?
        .unwrap_or_default();
    Ok(config.get(key).cloned())
}

pub fn set_plugin_config_entry(
    app: &AppHandle,
    plugin_id: &str,
    key: String,
    value: Value,
) -> Result<(), String> {
    let _guard = lock_plugin_config()?;
    let mut config = read_plugin_config_unlocked::<Map<String, Value>>(app, plugin_id)?
        .unwrap_or_default();
    config.insert(key, value);
    write_plugin_config_unlocked(app, plugin_id, &config)
}

pub(crate) fn merge_plugin_config_preserving_enabled(
    existing: Option<&Map<String, Value>>,
    mut incoming: Map<String, Value>,
) -> Map<String, Value> {
    if !incoming.contains_key("enabled") {
        if let Some(enabled) = existing.and_then(|config| config.get("enabled")) {
            incoming.insert("enabled".into(), enabled.clone());
        }
    }
    incoming
}

pub fn set_plugin_config_preserving_enabled(
    app: &AppHandle,
    plugin_id: &str,
    incoming: Map<String, Value>,
) -> Result<(), String> {
    let _guard = lock_plugin_config()?;
    let existing = read_plugin_config_unlocked::<Map<String, Value>>(app, plugin_id)?;
    let merged = merge_plugin_config_preserving_enabled(existing.as_ref(), incoming);
    write_plugin_config_unlocked(app, plugin_id, &merged)
}

#[cfg(test)]
mod tests {
    use super::merge_plugin_config_preserving_enabled;
    use serde_json::{json, Map, Value};

    fn object(value: Value) -> Map<String, Value> {
        value
            .as_object()
            .cloned()
            .expect("test value must be an object")
    }

    #[test]
    fn missing_existing_config_and_enabled_stays_absent() {
        let merged =
            merge_plugin_config_preserving_enabled(None, object(json!({ "title": "Focus" })));

        assert_eq!(merged, object(json!({ "title": "Focus" })));
    }

    #[test]
    fn missing_enabled_preserves_existing_boolean() {
        for enabled in [true, false] {
            let existing = object(json!({ "enabled": enabled, "title": "Old" }));
            let merged = merge_plugin_config_preserving_enabled(
                Some(&existing),
                object(json!({ "title": "New" })),
            );

            assert_eq!(
                merged,
                object(json!({ "enabled": enabled, "title": "New" }))
            );
        }
    }

    #[test]
    fn explicit_enabled_overrides_existing_value() {
        let existing = object(json!({ "enabled": true }));
        let disabled = merge_plugin_config_preserving_enabled(
            Some(&existing),
            object(json!({ "enabled": false })),
        );
        assert_eq!(disabled, object(json!({ "enabled": false })));

        let existing = object(json!({ "enabled": false }));
        let enabled = merge_plugin_config_preserving_enabled(
            Some(&existing),
            object(json!({ "enabled": true })),
        );
        assert_eq!(enabled, object(json!({ "enabled": true })));
    }

    #[test]
    fn other_fields_come_from_incoming_config() {
        let existing = object(json!({
            "enabled": true,
            "title": "Old",
            "removed": "old-only",
        }));
        let merged = merge_plugin_config_preserving_enabled(
            Some(&existing),
            object(json!({
                "title": "New",
                "interval": 20,
                "nested": { "value": 1 },
            })),
        );

        assert_eq!(
            merged,
            object(json!({
                "enabled": true,
                "title": "New",
                "interval": 20,
                "nested": { "value": 1 },
            }))
        );
    }
}
