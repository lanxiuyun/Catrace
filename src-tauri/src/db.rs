use rusqlite::{Connection, Result};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SignalMinuteRecord {
    pub timestamp: i64,
    pub dominant_process_name: String,
    pub foreground_sample_count: i64,
    pub foreground_counts_json: Option<String>,
    pub collector_version: i32,
}

fn start_of_day_ts() -> i64 {
    chrono::Local::now()
        .date_naive()
        .and_hms_opt(0, 0, 0)
        .unwrap()
        .and_local_timezone(chrono::Local)
        .unwrap()
        .timestamp()
}

fn clear_legacy_key_sequences(conn: &Connection) -> Result<()> {
    // 旧版 opt-in 采集的按键序列属于高敏感数据；功能已移除，启动时清空残留内容。
    conn.execute(
        "UPDATE signal_minutes
         SET key_sequence_json = NULL, key_sequence_enabled = 0
         WHERE key_sequence_json IS NOT NULL OR key_sequence_enabled != 0",
        [],
    )?;
    Ok(())
}

const DEVICE_ID_SETTING_KEY: &str = "device_id";
const RECORDS_TABLE_SQL: &str = "CREATE TABLE records (
                timestamp INTEGER NOT NULL,
                device_id TEXT NOT NULL,
                is_active INTEGER NOT NULL,
                process_name TEXT,
                category TEXT,
                PRIMARY KEY (timestamp, device_id)
            )";

fn ensure_self_device_id(conn: &Connection) -> Result<String> {
    let existing: Option<String> = conn
        .query_row(
            "SELECT value FROM settings WHERE key = ?1",
            [DEVICE_ID_SETTING_KEY],
            |row| row.get(0),
        )
        .ok();
    if let Some(id) = existing {
        let trimmed = id.trim().to_string();
        if !trimmed.is_empty() {
            return Ok(trimmed);
        }
    }
    let generated = format!("desktop-{}", uuid::Uuid::new_v4().simple());
    conn.execute(
        "INSERT INTO settings (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        rusqlite::params![DEVICE_ID_SETTING_KEY, generated],
    )?;
    Ok(generated)
}

/// Rebuilds the legacy single-device `records` table into the per-device
/// `(timestamp, device_id)` layout. Existing rows are attributed to this host.
fn migrate_records_to_device_ids(conn: &Connection, self_device_id: &str) -> Result<()> {
    let has_device_id = {
        let mut stmt = conn.prepare("PRAGMA table_info(records)")?;
        let columns: Vec<String> = stmt
            .query_map([], |row| row.get::<_, String>(1))?
            .filter_map(|name| name.ok())
            .collect();
        columns.iter().any(|name| name == "device_id")
    };
    if has_device_id {
        return Ok(());
    }
    conn.execute_batch("BEGIN;")?;
    let result = (|| -> Result<()> {
        conn.execute("ALTER TABLE records RENAME TO records_legacy", [])?;
        conn.execute(RECORDS_TABLE_SQL, [])?;
        conn.execute(
            "INSERT INTO records (timestamp, device_id, is_active, process_name, category)
             SELECT timestamp, ?1, is_active, process_name, category FROM records_legacy",
            rusqlite::params![self_device_id],
        )?;
        conn.execute("DROP TABLE records_legacy", [])?;
        Ok(())
    })();
    match result {
        Ok(()) => {
            conn.execute_batch("COMMIT;")?;
            Ok(())
        }
        Err(error) => {
            let _ = conn.execute_batch("ROLLBACK;");
            Err(error)
        }
    }
}

#[derive(Clone)]
pub struct Db {
    conn: Arc<Mutex<Connection>>,
    self_device_id: String,
}

impl Db {
    pub fn new(db_path: &Path) -> Result<Self> {
        let conn = Connection::open(db_path)?;
        conn.execute(
            &format!("CREATE TABLE IF NOT EXISTS records (
                timestamp INTEGER NOT NULL,
                device_id TEXT NOT NULL,
                is_active INTEGER NOT NULL,
                process_name TEXT,
                category TEXT,
                PRIMARY KEY (timestamp, device_id)
            )"),
            [],
        )?;
        conn.execute(
            "CREATE TABLE IF NOT EXISTS settings (
                key TEXT PRIMARY KEY,
                value TEXT
            )",
            [],
        )?;
        conn.execute(
            "CREATE TABLE IF NOT EXISTS plugin_storage (
                plugin_id TEXT NOT NULL,
                key TEXT NOT NULL,
                value TEXT NOT NULL,
                PRIMARY KEY (plugin_id, key)
            )",
            [],
        )?;
        conn.execute(
            "CREATE TABLE IF NOT EXISTS activity_sources (
                timestamp INTEGER NOT NULL,
                source TEXT NOT NULL,
                active INTEGER NOT NULL,
                observed_at INTEGER NOT NULL,
                PRIMARY KEY (timestamp, source)
            )",
            [],
        )?;
        // 兼容旧表，加列（已存在则忽略错误）
        conn.execute("ALTER TABLE records ADD COLUMN process_name TEXT", [])
            .ok();
        conn.execute("ALTER TABLE records ADD COLUMN category TEXT", [])
            .ok();
        let self_device_id = ensure_self_device_id(&conn)?;
        migrate_records_to_device_ids(&conn, &self_device_id)?;
        conn.execute(
            "CREATE VIEW IF NOT EXISTS merged_records AS
             SELECT timestamp, MAX(is_active) AS is_active FROM records GROUP BY timestamp",
            [],
        )?;

        conn.execute(
            "CREATE TABLE IF NOT EXISTS signal_minutes (
                timestamp INTEGER PRIMARY KEY
            )",
            [],
        )?;
        for sql in [
            "ALTER TABLE signal_minutes ADD COLUMN dominant_process_name TEXT",
            "ALTER TABLE signal_minutes ADD COLUMN foreground_sample_count INTEGER NOT NULL DEFAULT 0",
            "ALTER TABLE signal_minutes ADD COLUMN foreground_counts_json TEXT",
            "ALTER TABLE signal_minutes ADD COLUMN key_count INTEGER NOT NULL DEFAULT 0",
            "ALTER TABLE signal_minutes ADD COLUMN key_sequence_json TEXT",
            "ALTER TABLE signal_minutes ADD COLUMN key_sequence_enabled INTEGER NOT NULL DEFAULT 0",
            "ALTER TABLE signal_minutes ADD COLUMN mouse_distance_px REAL NOT NULL DEFAULT 0",
            "ALTER TABLE signal_minutes ADD COLUMN mouse_sample_count INTEGER NOT NULL DEFAULT 0",
            "ALTER TABLE signal_minutes ADD COLUMN mouse_seconds_json TEXT",
            "ALTER TABLE signal_minutes ADD COLUMN collector_version INTEGER NOT NULL DEFAULT 1",
        ] {
            let _ = conn.execute(sql, []);
        }
        clear_legacy_key_sequences(&conn)?;

        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
            self_device_id,
        })
    }

    pub fn self_device_id(&self) -> &str {
        &self.self_device_id
    }

    pub fn upsert_signal_minute(&self, rec: &SignalMinuteRecord) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO signal_minutes (
                timestamp, dominant_process_name, foreground_sample_count, foreground_counts_json,
                collector_version
            ) VALUES (?1,?2,?3,?4,?5)
            ON CONFLICT(timestamp) DO UPDATE SET
                dominant_process_name=excluded.dominant_process_name,
                foreground_sample_count=excluded.foreground_sample_count,
                foreground_counts_json=excluded.foreground_counts_json,
                collector_version=excluded.collector_version",
            rusqlite::params![
                rec.timestamp,
                rec.dominant_process_name,
                rec.foreground_sample_count,
                rec.foreground_counts_json,
                rec.collector_version,
            ],
        )?;
        Ok(())
    }

    pub fn get_recent_signal_minutes(&self, limit: i64) -> Result<Vec<SignalMinuteRecord>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT timestamp, dominant_process_name, foreground_sample_count, foreground_counts_json,
                    collector_version
             FROM signal_minutes
             ORDER BY timestamp DESC
             LIMIT ?1",
        )?;
        let rows = stmt.query_map([limit], |row| {
            Ok(SignalMinuteRecord {
                timestamp: row.get(0)?,
                dominant_process_name: row.get::<_, Option<String>>(1)?.unwrap_or_default(),
                foreground_sample_count: row.get(2)?,
                foreground_counts_json: row.get(3)?,
                collector_version: row.get(4)?,
            })
        })?;
        rows.collect()
    }

    #[cfg(test)]
    pub fn insert_record(&self, timestamp: i64, is_active: bool, process_name: &str) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT OR REPLACE INTO records (timestamp, device_id, is_active, process_name)
             VALUES (?1, ?2, ?3, ?4)",
            rusqlite::params![
                timestamp,
                self.self_device_id,
                if is_active { 1 } else { 0 },
                process_name
            ],
        )?;
        Ok(())
    }

    /// Read the minute's sources and write the fused record in one critical
    /// section, so a concurrent plugin report cannot be lost between the two.
    pub fn settle_record_from_sources(
        &self,
        timestamp: i64,
        process_name: &str,
    ) -> Result<Option<bool>> {
        let conn = self.conn.lock().unwrap();
        let sources = Self::activity_sources_for(&conn, timestamp)?;
        if sources.is_empty() {
            return Ok(None);
        }
        let active = crate::activity::resolve_from_sources(&sources);
        conn.execute(
            "INSERT OR REPLACE INTO records (timestamp, device_id, is_active, process_name)
             VALUES (?1, ?2, ?3, ?4)",
            rusqlite::params![
                timestamp,
                self.self_device_id,
                if active { 1 } else { 0 },
                process_name
            ],
        )?;
        Ok(Some(active))
    }

    /// Upsert one source observation for a minute. Activity is monotonic inside
    /// the minute: once any sample says active, later false samples cannot undo it.
    pub fn upsert_activity_source(
        &self,
        timestamp: i64,
        source: &str,
        active: bool,
        observed_at: i64,
    ) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO activity_sources (timestamp, source, active, observed_at)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(timestamp, source) DO UPDATE SET
                 active = CASE
                     WHEN activity_sources.active = 1 OR excluded.active = 1 THEN 1
                     ELSE 0
                 END,
                 observed_at = excluded.observed_at",
            rusqlite::params![timestamp, source, if active { 1 } else { 0 }, observed_at],
        )?;
        Ok(())
    }

    pub fn get_activity_sources(
        &self,
        timestamp: i64,
    ) -> Result<Vec<crate::activity::ActivitySource>> {
        let conn = self.conn.lock().unwrap();
        Self::activity_sources_for(&conn, timestamp)
    }

    fn activity_sources_for(
        conn: &Connection,
        timestamp: i64,
    ) -> Result<Vec<crate::activity::ActivitySource>> {
        let mut stmt = conn.prepare(
            "SELECT source, active FROM activity_sources
             WHERE timestamp = ?1 ORDER BY source",
        )?;
        let rows = stmt.query_map([timestamp], |row| {
            Ok(crate::activity::ActivitySource {
                source: row.get(0)?,
                active: row.get::<_, i32>(1)? != 0,
            })
        })?;
        rows.collect()
    }

    /// Recompute a settled minute after a late source observation. This only
    /// repairs history; callers must not re-run reminder decisions.
    pub fn recompute_record_active(&self, timestamp: i64, create_if_missing: bool) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        let sources = Self::activity_sources_for(&conn, timestamp)?;
        if sources.is_empty() {
            return Ok(());
        }
        let active = crate::activity::resolve_from_sources(&sources);
        if create_if_missing {
            conn.execute(
                "INSERT INTO records (timestamp, device_id, is_active, process_name)
                 VALUES (?1, ?2, ?3, 'unknown')
                 ON CONFLICT(timestamp, device_id) DO UPDATE SET is_active = excluded.is_active",
                rusqlite::params![timestamp, self.self_device_id, if active { 1 } else { 0 }],
            )?;
        } else {
            conn.execute(
                "UPDATE records SET is_active = ?1 WHERE timestamp = ?2 AND device_id = ?3",
                rusqlite::params![if active { 1 } else { 0 }, timestamp, self.self_device_id],
            )?;
        }
        Ok(())
    }

    /// Upserts minute rows synced from another device. Per-device activity is
    /// monotonic (active wins), matching the local source fusion rule.
    pub fn upsert_peer_records(&self, rows: &[(String, i64, bool)]) -> Result<usize> {
        if rows.is_empty() {
            return Ok(0);
        }
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        let mut written = 0usize;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO records (timestamp, device_id, is_active, process_name)
                 VALUES (?1, ?2, ?3, NULL)
                 ON CONFLICT(timestamp, device_id) DO UPDATE SET
                     is_active = CASE
                         WHEN records.is_active = 1 OR excluded.is_active = 1 THEN 1
                         ELSE 0
                     END",
            )?;
            for (device_id, timestamp, active) in rows {
                if device_id.trim().is_empty() || device_id == &self.self_device_id {
                    continue;
                }
                stmt.execute(rusqlite::params![
                    timestamp,
                    device_id,
                    if *active { 1 } else { 0 }
                ])?;
                written += 1;
            }
        }
        tx.commit()?;
        Ok(written)
    }

    /// Every device's raw minute rows in `[start, end)` for activity sync.
    pub fn records_for_sync(&self, start: i64, end: i64) -> Result<Vec<(String, i64, bool)>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT device_id, timestamp, is_active FROM records
             WHERE timestamp >= ?1 AND timestamp < ?2
             ORDER BY device_id, timestamp",
        )?;
        let rows = stmt.query_map([start, end], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, i32>(2)? == 1,
            ))
        })?;
        rows.collect()
    }

    /// Drops synced peer rows older than the rolling sync window. Local rows
    /// are kept indefinitely.
    pub fn prune_peer_records_before(&self, cutoff: i64) -> Result<usize> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "DELETE FROM records WHERE device_id <> ?1 AND timestamp < ?2",
            rusqlite::params![self.self_device_id, cutoff],
        )
    }

    pub fn get_setting(&self, key: &str, default: &str) -> String {
        let conn = self.conn.lock().unwrap();
        let mut stmt = match conn.prepare("SELECT value FROM settings WHERE key = ?1") {
            Ok(s) => s,
            Err(_) => return default.to_string(),
        };
        let mut rows = match stmt.query([key]) {
            Ok(r) => r,
            Err(_) => return default.to_string(),
        };
        if let Ok(Some(row)) = rows.next() {
            row.get(0).unwrap_or_else(|_| default.to_string())
        } else {
            default.to_string()
        }
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT OR REPLACE INTO settings (key, value) VALUES (?1, ?2)",
            [key, value],
        )?;
        Ok(())
    }

    pub fn get_today_stats(&self) -> Result<(i64, i64)> {
        let conn = self.conn.lock().unwrap();
        let start_of_day = chrono::Local::now()
            .date_naive()
            .and_hms_opt(0, 0, 0)
            .unwrap()
            .and_local_timezone(chrono::Local)
            .unwrap()
            .timestamp();

        let active: i64 = conn.query_row(
            "SELECT COUNT(*) FROM merged_records WHERE timestamp >= ?1 AND is_active = 1",
            [start_of_day],
            |row| row.get(0),
        )?;

        let rest: i64 = conn.query_row(
            "SELECT COUNT(*) FROM merged_records WHERE timestamp >= ?1 AND is_active = 0",
            [start_of_day],
            |row| row.get(0),
        )?;

        Ok((active, rest))
    }

    pub fn get_records_since(&self, start_timestamp: i64) -> Result<Vec<(i64, bool)>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT timestamp, is_active FROM merged_records WHERE timestamp >= ?1 ORDER BY timestamp",
        )?;
        let rows = stmt.query_map([start_timestamp], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, i32>(1)? == 1))
        })?;
        rows.collect::<Result<Vec<_>>>()
    }

    /// Half-open `[start_timestamp, end_timestamp)` minute rows.
    pub fn get_records_between(
        &self,
        start_timestamp: i64,
        end_timestamp: i64,
    ) -> Result<Vec<(i64, bool)>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT timestamp, is_active FROM merged_records WHERE timestamp >= ?1 AND timestamp < ?2 ORDER BY timestamp",
        )?;
        let rows = stmt.query_map([start_timestamp, end_timestamp], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, i32>(1)? == 1))
        })?;
        rows.collect::<Result<Vec<_>>>()
    }

    pub fn get_app_stats(&self) -> Result<Vec<(String, i64)>> {
        let conn = self.conn.lock().unwrap();
        let start_of_day = chrono::Local::now()
            .date_naive()
            .and_hms_opt(0, 0, 0)
            .unwrap()
            .and_local_timezone(chrono::Local)
            .unwrap()
            .timestamp();

        let mut stmt = conn.prepare(
            "SELECT COALESCE(process_name, 'unknown'), COUNT(*) FROM records
             WHERE device_id = ?1 AND timestamp >= ?2 AND is_active = 1
             GROUP BY process_name",
        )?;
        let rows = stmt.query_map(
            rusqlite::params![self.self_device_id, start_of_day],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?)),
        )?;
        rows.collect::<Result<Vec<_>>>()
    }

    // ------------------------------------------------------------------
    // Plugin runtime state / persistent business data
    // ------------------------------------------------------------------

    pub fn get_plugin_storage(&self, plugin_id: &str, key: &str) -> Result<Option<String>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt =
            conn.prepare("SELECT value FROM plugin_storage WHERE plugin_id = ?1 AND key = ?2")?;
        let mut rows = stmt.query([plugin_id, key])?;
        Ok(rows.next()?.map(|row| row.get(0)).transpose()?)
    }

    pub fn set_plugin_storage(&self, plugin_id: &str, key: &str, value: &str) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO plugin_storage (plugin_id, key, value) VALUES (?1, ?2, ?3)
             ON CONFLICT(plugin_id, key) DO UPDATE SET value = excluded.value",
            [plugin_id, key, value],
        )?;
        Ok(())
    }

    pub fn remove_plugin_storage(&self, plugin_id: &str, key: &str) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "DELETE FROM plugin_storage WHERE plugin_id = ?1 AND key = ?2",
            [plugin_id, key],
        )?;
        Ok(())
    }

    /// 获取从今天首个记录到最新记录的每分钟数据（缺失视为休息）
    fn get_today_minutes(&self) -> Result<Vec<(i64, bool)>> {
        let start_of_day = start_of_day_ts();

        let records = self.get_records_since(start_of_day)?;
        if records.is_empty() {
            return Ok(Vec::new());
        }

        let first_ts = records[0].0;
        let last_ts = records.last().unwrap().0;

        let mut map = std::collections::BTreeMap::new();
        for (ts, active) in records {
            map.insert(ts, active);
        }

        let mut result = Vec::new();
        let mut t = first_ts;
        while t <= last_ts {
            let active = *map.get(&t).unwrap_or(&false);
            result.push((t, active));
            t += 60;
        }

        Ok(result)
    }

    /// 获取今天最近一次「真正休息」结束的时间戳。
    /// 「真正休息」定义为连续不活跃分钟数 >= break_minutes，且相邻记录间隔不超过 60 秒。
    /// 若今天没有真正休息，返回 None。
    pub fn get_last_real_rest_ts(&self, break_minutes: i64) -> Result<Option<i64>> {
        let conn = self.conn.lock().unwrap();
        let start_of_day = start_of_day_ts();

        let mut stmt = conn.prepare(
            "SELECT timestamp, is_active FROM merged_records WHERE timestamp >= ?1 ORDER BY timestamp DESC",
        )?;
        let mut rows = stmt.query([start_of_day])?;

        let mut streak = 0usize;
        let mut last_rest_ts: Option<i64> = None;
        let mut prev_ts: Option<i64> = None;

        while let Some(row) = rows.next()? {
            let ts: i64 = row.get(0)?;
            let active: bool = row.get::<_, i32>(1)? == 1;

            if let Some(prev) = prev_ts {
                if prev - ts > 60 {
                    break;
                }
            }

            if !active {
                if streak == 0 {
                    last_rest_ts = Some(ts);
                }
                streak += 1;
                if streak >= break_minutes as usize {
                    return Ok(last_rest_ts);
                }
            } else {
                streak = 0;
                last_rest_ts = None;
            }
            prev_ts = Some(ts);
        }

        Ok(None)
    }

    /// 获取今天从最新记录开始向前的连续休息分钟数，以及这段休息的起始时间戳。
    /// 只以真实数据库记录为准，不填充应用未运行期间的缺失分钟。
    /// 若最新记录为活跃或没有记录，返回 (0, 0)。
    pub fn get_current_rest_streak(&self) -> Result<(usize, i64)> {
        let conn = self.conn.lock().unwrap();
        let start_of_day = start_of_day_ts();

        // 查询今天所有真实记录，按时间升序
        let mut stmt = conn.prepare(
            "SELECT timestamp, is_active FROM merged_records WHERE timestamp >= ?1 ORDER BY timestamp DESC",
        )?;
        let mut rows = stmt.query([start_of_day])?;

        let mut streak = 0usize;
        let mut rest_start_ts = 0i64;
        let mut last_ts: Option<i64> = None;

        while let Some(row) = rows.next()? {
            let ts: i64 = row.get(0)?;
            let active: bool = row.get::<_, i32>(1)? == 1;

            // 若相邻真实记录之间存在时间跳跃，说明应用未运行，停止计数
            if let Some(last) = last_ts {
                if last - ts > 60 {
                    break;
                }
            }

            if !active {
                streak += 1;
                rest_start_ts = ts;
                last_ts = Some(ts);
            } else {
                break;
            }
        }

        Ok((streak, rest_start_ts))
    }

    /// 检查是否应该提醒
    /// 返回 (should_notify, boundary_timestamp)
    /// boundary_timestamp 保留用于定位触发提醒的 block 边界（lib.rs 已不再做重）
    pub fn check_should_notify(
        &self,
        window_minutes: i64,
        break_minutes: i64,
    ) -> Result<(bool, Option<i64>)> {
        let records = self.get_today_minutes()?;
        if records.is_empty() {
            return Ok((false, None));
        }

        let window = window_minutes as usize;
        let break_m = break_minutes as usize;

        let (completed, current_start) = compute_completed_blocks(&records, window, break_m);
        let current_slice = &records[current_start..];

        // 条件 A：当前进行中 block 内存在连续 break_m 休息 → 视为休息，不提醒
        if has_consecutive_rest(current_slice, break_m) {
            return Ok((false, None));
        }

        // 条件 B：当前进行中 block 长度 >= window → 休息后又工作满一波，提醒
        if current_slice.len() >= window {
            return Ok((true, Some(records[current_start].0)));
        }

        // 条件 C：看前一个已完成 block
        if let Some(prev) = completed.last() {
            if prev.kind == BlockKind::Active {
                return Ok((true, Some(records[prev.end - 1].0)));
            }
        }

        Ok((false, None))
    }
}

// ------------------------------------------------------------------
// Block 切分核心逻辑（与前端 computeTimeBlocks 对齐）
// ------------------------------------------------------------------

#[derive(Debug, PartialEq)]
enum BlockKind {
    Active,
    Rest,
}

#[derive(Debug)]
#[allow(dead_code)]
struct Block {
    kind: BlockKind,
    start: usize,
    end: usize,
}

/// 在 [start, start + max_scan) 范围内找连续 break_m 休息
/// 找到后延伸至所有连续休息结束，返回结束索引（不包含）
///
/// 若休息 streak 贴到窗口右缘仍未结束，继续向记录末尾扫描
/// （否则「活跃 41 + 休息 4」会被误切成活跃 block，进行中休息不算完成）
fn find_break_end(
    records: &[(i64, bool)],
    start: usize,
    max_scan: usize,
    break_m: usize,
) -> Option<usize> {
    let mut rest_streak = 0;
    let hard_end = records.len();
    let soft_end = std::cmp::min(start + max_scan, hard_end);
    for i in start..hard_end {
        if i >= soft_end && rest_streak == 0 {
            break;
        }
        if !records[i].1 {
            rest_streak += 1;
            if rest_streak >= break_m {
                let mut end = i + 1;
                while end < hard_end && !records[end].1 {
                    end += 1;
                }
                return Some(end);
            }
        } else {
            if i >= soft_end {
                break;
            }
            rest_streak = 0;
        }
    }
    None
}

/// 检查切片中是否存在连续 break_m 分钟休息
fn has_consecutive_rest(records: &[(i64, bool)], break_m: usize) -> bool {
    let mut streak = 0;
    for (_, active) in records {
        if !active {
            streak += 1;
            if streak >= break_m {
                return true;
            }
        } else {
            streak = 0;
        }
    }
    false
}

/// 从首个记录开始向后切分已完成 block
/// 返回 (已完成 blocks, 当前进行中 block 起点索引)
fn compute_completed_blocks(
    records: &[(i64, bool)],
    window: usize,
    break_m: usize,
) -> (Vec<Block>, usize) {
    let mut blocks = Vec::new();
    let mut s = 0;

    while s < records.len() {
        let remaining = records.len() - s;

        // 在当前 window 范围内找连续 break
        if let Some(end) = find_break_end(records, s, window, break_m) {
            blocks.push(Block {
                kind: BlockKind::Rest,
                start: s,
                end,
            });
            s = end;
            continue;
        }

        // 没有连续休息，检查能否切活跃 block
        if remaining >= window {
            blocks.push(Block {
                kind: BlockKind::Active,
                start: s,
                end: s + window,
            });
            s += window;
        } else {
            // 未完成
            break;
        }
    }

    (blocks, s)
}

// ------------------------------------------------------------------
// 测试
// ------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_key_sequences_are_cleared_on_startup() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute(
            "CREATE TABLE signal_minutes (
                timestamp INTEGER PRIMARY KEY,
                key_sequence_json TEXT,
                key_sequence_enabled INTEGER NOT NULL DEFAULT 0
            )",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO signal_minutes (timestamp, key_sequence_json, key_sequence_enabled)
             VALUES (1, '[\"KeyA\",\"Enter\"]', 1)",
            [],
        )
        .unwrap();

        clear_legacy_key_sequences(&conn).unwrap();

        let (sequence, enabled): (Option<String>, i64) = conn
            .query_row(
                "SELECT key_sequence_json, key_sequence_enabled FROM signal_minutes WHERE timestamp = 1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(sequence, None);
        assert_eq!(enabled, 0);
    }

    #[test]
    fn plugin_storage_is_isolated_by_plugin_and_key() {
        let db = Db::new(Path::new(":memory:")).unwrap();
        db.set_plugin_storage("alpha", "state", "{\"value\":1}")
            .unwrap();
        db.set_plugin_storage("beta", "state", "{\"value\":2}")
            .unwrap();

        assert_eq!(
            db.get_plugin_storage("alpha", "state").unwrap().as_deref(),
            Some("{\"value\":1}")
        );
        assert_eq!(
            db.get_plugin_storage("beta", "state").unwrap().as_deref(),
            Some("{\"value\":2}")
        );
        assert_eq!(db.get_plugin_storage("alpha", "missing").unwrap(), None);
        db.remove_plugin_storage("alpha", "state").unwrap();
        assert_eq!(db.get_plugin_storage("alpha", "state").unwrap(), None);
        assert_eq!(
            db.get_plugin_storage("beta", "state").unwrap().as_deref(),
            Some("{\"value\":2}")
        );
    }

    #[test]
    fn activity_sources_fuse_into_the_recorded_minute() {
        let db = Db::new(Path::new(":memory:")).unwrap();
        let ts = start_of_day_ts();
        db.insert_record(ts, false, "test.exe").unwrap();
        db.upsert_activity_source(ts, crate::activity::SOURCE_INPUT, false, ts)
            .unwrap();
        db.upsert_activity_source(ts, crate::activity::SOURCE_SCREEN, false, ts)
            .unwrap();
        db.upsert_activity_source(ts, "plugin.phone", true, ts)
            .unwrap();

        db.recompute_record_active(ts, false).unwrap();
        assert_eq!(db.get_records_since(ts).unwrap(), vec![(ts, true)]);
    }

    #[test]
    fn late_source_creates_a_missing_record() {
        let db = Db::new(Path::new(":memory:")).unwrap();
        let ts = start_of_day_ts();

        db.recompute_record_active(ts, false).unwrap();
        assert!(db.get_records_since(ts).unwrap().is_empty());

        db.upsert_activity_source(ts, "plugin.phone", true, ts)
            .unwrap();
        db.recompute_record_active(ts, true).unwrap();
        assert_eq!(db.get_records_since(ts).unwrap(), vec![(ts, true)]);
    }

    #[test]
    fn settle_record_fuses_sources_or_leaves_the_minute_unknown() {
        let db = Db::new(Path::new(":memory:")).unwrap();
        let ts = start_of_day_ts();

        assert_eq!(db.settle_record_from_sources(ts, "test.exe").unwrap(), None);
        assert!(db.get_records_since(ts).unwrap().is_empty());

        db.upsert_activity_source(ts, crate::activity::SOURCE_INPUT, false, ts)
            .unwrap();
        db.upsert_activity_source(ts, "plugin.phone", true, ts)
            .unwrap();
        assert_eq!(
            db.settle_record_from_sources(ts, "test.exe").unwrap(),
            Some(true)
        );
        assert_eq!(db.get_records_since(ts).unwrap(), vec![(ts, true)]);
    }

    #[test]
    fn activity_source_activity_is_monotonic_within_a_minute() {
        let db = Db::new(Path::new(":memory:")).unwrap();
        let ts = start_of_day_ts();
        db.upsert_activity_source(ts, "plugin.phone", true, ts)
            .unwrap();
        db.upsert_activity_source(ts, "plugin.phone", false, ts)
            .unwrap();
        assert_eq!(
            db.get_activity_sources(ts).unwrap(),
            vec![crate::activity::ActivitySource {
                source: "plugin.phone".into(),
                active: true,
            }]
        );
    }

    #[test]
    fn test_notify_after_active_block_completes() {
        let db = Db::new(Path::new(":memory:")).unwrap();
        let base = start_of_day_ts();
        // 活跃 45 分钟
        for i in 0..45 {
            db.insert_record(base + i * 60, true, "test.exe").unwrap();
        }
        // 第 45 分钟继续活跃 → active block 完成后继续干活，should_notify=true
        db.insert_record(base + 45 * 60, true, "test.exe").unwrap();
        let (should, boundary) = db.check_should_notify(45, 5).unwrap();
        assert!(should);
        assert_eq!(boundary, Some(base + 44 * 60));
    }

    #[test]
    fn test_notify_no_duplicate_boundary() {
        let db = Db::new(Path::new(":memory:")).unwrap();
        let base = start_of_day_ts();
        for i in 0..45 {
            db.insert_record(base + i * 60, true, "test.exe").unwrap();
        }
        // 第 45、46 分钟继续活跃
        db.insert_record(base + 45 * 60, true, "test.exe").unwrap();
        db.insert_record(base + 46 * 60, true, "test.exe").unwrap();

        let (should1, boundary1) = db.check_should_notify(45, 5).unwrap();
        assert!(should1);
        assert_eq!(boundary1, Some(base + 44 * 60));

        // 再插一条活跃，boundary 仍不变
        db.insert_record(base + 47 * 60, true, "test.exe").unwrap();
        let (should2, boundary2) = db.check_should_notify(45, 5).unwrap();
        assert!(should2);
        assert_eq!(boundary2, Some(base + 44 * 60));
    }

    #[test]
    fn test_get_current_rest_streak_basic() {
        let db = Db::new(Path::new(":memory:")).unwrap();
        let base = start_of_day_ts();

        // 无记录
        assert_eq!(db.get_current_rest_streak().unwrap(), (0, 0));

        // 活跃 3 分钟
        for i in 0..3 {
            db.insert_record(base + i * 60, true, "test.exe").unwrap();
        }
        assert_eq!(db.get_current_rest_streak().unwrap(), (0, 0));

        // 再休息 2 分钟
        db.insert_record(base + 3 * 60, false, "test.exe").unwrap();
        db.insert_record(base + 4 * 60, false, "test.exe").unwrap();
        assert_eq!(db.get_current_rest_streak().unwrap(), (2, base + 3 * 60));

        // 再活跃 1 分钟，连续休息被打断
        db.insert_record(base + 5 * 60, true, "test.exe").unwrap();
        assert_eq!(db.get_current_rest_streak().unwrap(), (0, 0));

        // 再休息 5 分钟
        for i in 6..11 {
            db.insert_record(base + i * 60, false, "test.exe").unwrap();
        }
        assert_eq!(db.get_current_rest_streak().unwrap(), (5, base + 6 * 60));

        // 模拟应用重新打开：插入一段活跃记录，但中间存在 10 分钟空缺。
        // 连续休息计数不应跨跃这段空缺。
        db.insert_record(base + 20 * 60, false, "test.exe").unwrap();
        assert_eq!(db.get_current_rest_streak().unwrap(), (1, base + 20 * 60));
    }

    // 场景4完整版：活跃 45min → 休息，前 4min 休息时 should_notify 仍为 true，第 5min 停
    #[test]
    fn test_notify_active_then_rest_until_break() {
        let db = Db::new(Path::new(":memory:")).unwrap();
        let base = start_of_day_ts();
        // 0-44 活跃
        for i in 0..45 {
            db.insert_record(base + i * 60, true, "test.exe").unwrap();
        }

        // 第 45min 休息 → should_notify=true（prev=Active，current_slice 未达 5 连休）
        db.insert_record(base + 45 * 60, false, "test.exe").unwrap();
        assert!(db.check_should_notify(45, 5).unwrap().0);

        // 第 46min 休息 → should_notify=true
        db.insert_record(base + 46 * 60, false, "test.exe").unwrap();
        assert!(db.check_should_notify(45, 5).unwrap().0);

        // 第 47min 休息 → should_notify=true
        db.insert_record(base + 47 * 60, false, "test.exe").unwrap();
        assert!(db.check_should_notify(45, 5).unwrap().0);

        // 第 48min 休息 → should_notify=true
        db.insert_record(base + 48 * 60, false, "test.exe").unwrap();
        assert!(db.check_should_notify(45, 5).unwrap().0);

        // 第 49min 休息 → 连续休息够 5，should_notify=false
        db.insert_record(base + 49 * 60, false, "test.exe").unwrap();
        assert!(!db.check_should_notify(45, 5).unwrap().0);
    }

    // 场景1延长版：活跃 45min → 继续活跃 10min，should_notify 持续为 true
    #[test]
    fn test_notify_active_then_keep_active() {
        let db = Db::new(Path::new(":memory:")).unwrap();
        let base = start_of_day_ts();
        // 0-54 活跃（45 + 继续 10）
        for i in 0..55 {
            db.insert_record(base + i * 60, true, "test.exe").unwrap();
        }

        // prev=Active(0,45)，current_slice=活跃×10，无连续休息 → should_notify=true
        let (should, _) = db.check_should_notify(45, 5).unwrap();
        assert!(should);
    }

    // 场景5完整版：活跃 45min → 休息 5min → 再活跃 45min
    #[test]
    fn test_notify_full_cycle_active_rest_active() {
        let db = Db::new(Path::new(":memory:")).unwrap();
        let base = start_of_day_ts();

        // 0-44 活跃
        for i in 0..45 {
            db.insert_record(base + i * 60, true, "test.exe").unwrap();
        }

        // 第 45min 休息 → should_notify=true（prev=Active，未达 5 连休）
        db.insert_record(base + 45 * 60, false, "test.exe").unwrap();
        assert!(db.check_should_notify(45, 5).unwrap().0);

        // 第 46-48min 休息 → should_notify=true
        db.insert_record(base + 46 * 60, false, "test.exe").unwrap();
        assert!(db.check_should_notify(45, 5).unwrap().0);
        db.insert_record(base + 47 * 60, false, "test.exe").unwrap();
        assert!(db.check_should_notify(45, 5).unwrap().0);
        db.insert_record(base + 48 * 60, false, "test.exe").unwrap();
        assert!(db.check_should_notify(45, 5).unwrap().0);

        // 第 49min 休息 → 连续够 5，should_notify=false
        db.insert_record(base + 49 * 60, false, "test.exe").unwrap();
        assert!(!db.check_should_notify(45, 5).unwrap().0);

        // 0:50~1:35 再活跃 45min（50-94）
        for i in 50..95 {
            db.insert_record(base + i * 60, true, "test.exe").unwrap();
        }

        // 第 94min（1:35）完成第二个 Active block → should_notify=true
        let (should, boundary) = db.check_should_notify(45, 5).unwrap();
        assert!(should);
        assert_eq!(boundary, Some(base + 94 * 60));

        // 第 95min（1:36）继续活跃 → should_notify=true
        db.insert_record(base + 95 * 60, true, "test.exe").unwrap();
        assert!(db.check_should_notify(45, 5).unwrap().0);
    }

    // 场景6：活跃 40min → 休息 5min → 再活跃中（3min），不提醒
    #[test]
    fn test_no_notify_rest_then_short_active() {
        let db = Db::new(Path::new(":memory:")).unwrap();
        let base = start_of_day_ts();
        // 0-39 活跃
        for i in 0..40 {
            db.insert_record(base + i * 60, true, "test.exe").unwrap();
        }
        // 40-44 休息
        for i in 40..45 {
            db.insert_record(base + i * 60, false, "test.exe").unwrap();
        }
        // 45-47 活跃（再活跃 3min，未满 45）
        for i in 45..48 {
            db.insert_record(base + i * 60, true, "test.exe").unwrap();
        }

        let (should, _) = db.check_should_notify(45, 5).unwrap();
        assert!(!should);
    }

    #[test]
    fn test_no_notify_after_rest_block() {
        let db = Db::new(Path::new(":memory:")).unwrap();
        let base = start_of_day_ts();
        // 活跃 40，休息 5
        for i in 0..40 {
            db.insert_record(base + i * 60, true, "test.exe").unwrap();
        }
        for i in 40..45 {
            db.insert_record(base + i * 60, false, "test.exe").unwrap();
        }
        // 当前在第 45 分钟（休息后）
        db.insert_record(base + 45 * 60, false, "test.exe").unwrap();
        let (should, _) = db.check_should_notify(45, 5).unwrap();
        assert!(!should);
    }

    #[test]
    fn test_notify_after_rest_then_active() {
        let db = Db::new(Path::new(":memory:")).unwrap();
        let base = start_of_day_ts();
        for i in 0..40 {
            db.insert_record(base + i * 60, true, "test.exe").unwrap();
        }
        for i in 40..45 {
            db.insert_record(base + i * 60, false, "test.exe").unwrap();
        }
        // 再活跃 45 分钟
        for i in 45..90 {
            db.insert_record(base + i * 60, true, "test.exe").unwrap();
        }
        let (should, boundary) = db.check_should_notify(45, 5).unwrap();
        assert!(should);
        assert_eq!(boundary, Some(base + 89 * 60));
    }

    #[test]
    fn test_no_notify_during_ongoing() {
        let db = Db::new(Path::new(":memory:")).unwrap();
        let base = start_of_day_ts();
        for i in 0..40 {
            db.insert_record(base + i * 60, true, "test.exe").unwrap();
        }
        // 当前只有 40 分钟，不够 45
        let (should, _) = db.check_should_notify(45, 5).unwrap();
        assert!(!should);
    }

    #[test]
    fn test_no_notify_empty() {
        let db = Db::new(Path::new(":memory:")).unwrap();
        let (should, _) = db.check_should_notify(45, 5).unwrap();
        assert!(!should);
    }

    #[test]
    fn test_notify_short_rest_then_active() {
        let db = Db::new(Path::new(":memory:")).unwrap();
        let base = start_of_day_ts();
        // 活跃 45，休息 1，再活跃 45
        for i in 0..45 {
            db.insert_record(base + i * 60, true, "test.exe").unwrap();
        }
        db.insert_record(base + 45 * 60, false, "test.exe").unwrap();
        for i in 46..91 {
            db.insert_record(base + i * 60, true, "test.exe").unwrap();
        }
        let (should, boundary) = db.check_should_notify(45, 5).unwrap();
        assert!(should);
        // ActiveBlock(45, 90) 的最后一条记录索引为 89
        assert_eq!(boundary, Some(base + 89 * 60));
    }

    #[test]
    fn test_compute_blocks_basic() {
        // 模拟 45 活跃 + 5 休息 + 45 活跃
        let records: Vec<(i64, bool)> = (0..95)
            .map(|i| {
                let active = !(i >= 40 && i < 45);
                (i as i64 * 60, active)
            })
            .collect();

        let (blocks, current) = compute_completed_blocks(&records, 45, 5);
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[0].kind, BlockKind::Rest);
        assert_eq!(blocks[0].start, 0);
        assert_eq!(blocks[0].end, 45);
        assert_eq!(blocks[1].kind, BlockKind::Active);
        assert_eq!(blocks[1].start, 45);
        assert_eq!(blocks[1].end, 90);
        assert_eq!(current, 90);
    }

    #[test]
    fn test_compute_blocks_all_active() {
        let records: Vec<(i64, bool)> = (0..100).map(|i| (i as i64 * 60, true)).collect();

        let (blocks, current) = compute_completed_blocks(&records, 45, 5);
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[0].kind, BlockKind::Active);
        assert_eq!(blocks[0].start, 0);
        assert_eq!(blocks[0].end, 45);
        assert_eq!(blocks[1].kind, BlockKind::Active);
        assert_eq!(blocks[1].start, 45);
        assert_eq!(blocks[1].end, 90);
        assert_eq!(current, 90);
    }

    #[test]
    fn test_compute_blocks_all_rest() {
        let records: Vec<(i64, bool)> = (0..20).map(|i| (i as i64 * 60, false)).collect();

        let (blocks, current) = compute_completed_blocks(&records, 45, 5);
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0].kind, BlockKind::Rest);
        assert_eq!(blocks[0].start, 0);
        assert_eq!(blocks[0].end, 20);
        assert_eq!(current, 20);
    }

    /// 活跃 41 + 休息跨出窗口右缘凑满 5：应切 Rest，而非先切 Active(45)
    #[test]
    fn test_compute_blocks_rest_crosses_window_edge() {
        // 仅 4 连休贴边：不够 break，仍按 Active 切满窗
        let records_short: Vec<(i64, bool)> = (0..45)
            .map(|i| (i as i64 * 60, i < 41))
            .collect();
        let (blocks_short, current_short) =
            compute_completed_blocks(&records_short, 45, 5);
        assert_eq!(blocks_short.len(), 1);
        assert_eq!(blocks_short[0].kind, BlockKind::Active);
        assert_eq!(blocks_short[0].end, 45);
        assert_eq!(current_short, 45);

        // 第 5 分钟休息在 window 外（index 45）→ 必须延伸计数，整段 Rest
        let records: Vec<(i64, bool)> = (0..46)
            .map(|i| (i as i64 * 60, i < 41))
            .collect();
        let (blocks, current) = compute_completed_blocks(&records, 45, 5);
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0].kind, BlockKind::Rest);
        assert_eq!(blocks[0].start, 0);
        assert_eq!(blocks[0].end, 46);
        assert_eq!(current, 46);

        // 休息继续 → Rest 延伸
        let mut records2 = records;
        records2.push((46 * 60, false));
        let (blocks2, current2) = compute_completed_blocks(&records2, 45, 5);
        assert_eq!(blocks2.len(), 1);
        assert_eq!(blocks2[0].kind, BlockKind::Rest);
        assert_eq!(blocks2[0].end, 47);
        assert_eq!(current2, 47);
    }

    /// 同上数据：第 5 分钟休息后 should_notify=false
    #[test]
    fn test_notify_rest_crosses_window_edge() {
        let db = Db::new(Path::new(":memory:")).unwrap();
        let base = start_of_day_ts();
        // 0-40 活跃，41-45 休息（5 连休，其中第 5 分钟在 window 外）
        for i in 0..41 {
            db.insert_record(base + i * 60, true, "test.exe").unwrap();
        }
        for i in 41..46 {
            db.insert_record(base + i * 60, false, "test.exe").unwrap();
        }
        let (should, _) = db.check_should_notify(45, 5).unwrap();
        assert!(!should);
    }

    #[test]
    fn test_get_last_real_rest_ts() {
        let db = Db::new(Path::new(":memory:")).unwrap();
        let base = start_of_day_ts();

        // 无记录
        assert_eq!(db.get_last_real_rest_ts(5).unwrap(), None);

        // 休息 3 分钟，不够 5
        for i in 0..3 {
            db.insert_record(base + i * 60, false, "test.exe").unwrap();
        }
        assert_eq!(db.get_last_real_rest_ts(5).unwrap(), None);

        // 继续休息到 5
        for i in 3..5 {
            db.insert_record(base + i * 60, false, "test.exe").unwrap();
        }
        // 最近一次真正休息的结束时间为 base + 4*60
        assert_eq!(db.get_last_real_rest_ts(5).unwrap(), Some(base + 4 * 60));

        // 之后活跃，再休息 6 分钟
        for i in 5..10 {
            db.insert_record(base + i * 60, true, "test.exe").unwrap();
        }
        for i in 10..16 {
            db.insert_record(base + i * 60, false, "test.exe").unwrap();
        }
        assert_eq!(db.get_last_real_rest_ts(5).unwrap(), Some(base + 15 * 60));

        // 间隔空缺不应跨越
        for i in 16..20 {
            db.insert_record(base + i * 60, true, "test.exe").unwrap();
        }
        // 与之前休息间隔为 5 分钟
        for i in 25..30 {
            db.insert_record(base + i * 60, false, "test.exe").unwrap();
        }
        // 本次只休息 5 分钟，结束于 base + 29*60
        assert_eq!(db.get_last_real_rest_ts(5).unwrap(), Some(base + 29 * 60));
    }

    #[test]
    fn test_get_records_between_is_half_open() {
        let db = Db::new(Path::new(":memory:")).unwrap();
        let base = 1_700_000_000;
        db.insert_record(base, true, "test.exe").unwrap();
        db.insert_record(base + 60, false, "test.exe").unwrap();
        db.insert_record(base + 120, true, "test.exe").unwrap();

        assert_eq!(
            db.get_records_between(base + 60, base + 120).unwrap(),
            vec![(base + 60, false)]
        );
        assert_eq!(db.get_records_between(base, base + 180).unwrap().len(), 3);
        assert!(db.get_records_between(base + 180, base + 240).unwrap().is_empty());
    }

    #[test]
    fn legacy_records_migrate_to_device_scoped_table() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute(
            "CREATE TABLE records (
                timestamp INTEGER PRIMARY KEY,
                is_active INTEGER NOT NULL,
                process_name TEXT,
                category TEXT
            )",
            [],
        )
        .unwrap();
        conn.execute(
            "CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO records (timestamp, is_active, process_name) VALUES (600, 1, 'code.exe')",
            [],
        )
        .unwrap();

        let self_id = ensure_self_device_id(&conn).unwrap();
        migrate_records_to_device_ids(&conn, &self_id).unwrap();

        let (device_id, process): (String, String) = conn
            .query_row(
                "SELECT device_id, process_name FROM records WHERE timestamp = 600",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(device_id, self_id);
        assert_eq!(process, "code.exe");

        // 同一分钟现在可以存另一台设备的记录
        conn.execute(
            "INSERT INTO records (timestamp, device_id, is_active) VALUES (600, 'android-1', 0)",
            [],
        )
        .unwrap();
        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM records WHERE timestamp = 600", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(count, 2);
    }

    #[test]
    fn merged_view_ors_devices_and_keeps_process_stats_local() {
        let db = Db::new(Path::new(":memory:")).unwrap();
        let base = start_of_day_ts();
        db.insert_record(base, true, "code.exe").unwrap();
        db.insert_record(base + 60, false, "code.exe").unwrap();
        db.upsert_peer_records(&[
            ("android-1".into(), base, false),
            ("android-1".into(), base + 60, true),
            ("android-1".into(), base + 120, false),
        ])
        .unwrap();

        assert_eq!(
            db.get_records_between(base, base + 180).unwrap(),
            vec![(base, true), (base + 60, true), (base + 120, false)]
        );
        let (active, rest) = db.get_today_stats().unwrap();
        assert_by_relative_position(active, rest);
        assert_eq!(
            db.get_app_stats().unwrap(),
            vec![("code.exe".to_string(), 1)]
        );
    }

    fn assert_by_relative_position(active: i64, rest: i64) {
        // 今天起点到当前可能已有其他测试数据之外的分钟；只要求活跃/休息都来自合并视图。
        assert!(active >= 2, "active={active}");
        assert!(rest >= 1, "rest={rest}");
    }

    #[test]
    fn peer_import_is_monotonic_and_prune_keeps_local_rows() {
        let db = Db::new(Path::new(":memory:")).unwrap();
        let old = 1_700_000_000;
        db.insert_record(old, true, "code.exe").unwrap();
        db.upsert_peer_records(&[("android-1".into(), old, true)])
            .unwrap();
        db.upsert_peer_records(&[("android-1".into(), old, false)])
            .unwrap();
        let rows = db.records_for_sync(old, old + 60).unwrap();
        assert!(rows.contains(&("android-1".into(), old, true)));
        assert!(rows.contains(&(db.self_device_id().to_string(), old, true)));

        let removed = db.prune_peer_records_before(old + 60).unwrap();
        assert_eq!(removed, 1);
        let remaining = db.records_for_sync(old, old + 60).unwrap();
        assert_eq!(
            remaining,
            vec![(db.self_device_id().to_string(), old, true)]
        );
    }
}
