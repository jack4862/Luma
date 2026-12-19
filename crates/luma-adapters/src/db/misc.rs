//! 来源、进度、会话、设置与 outbox relay 的 SQLite 实现。

use super::{storage, SqliteStore};
use luma_application::ports::{OutboxRepo, ProgressRepo, SessionRepo, SettingsRepo, SourceRepo};
use luma_application::records::{new_id, now_ms, OutboxRecord, ProgressRecord};
use luma_domain::error::{DomainError, DomainResult};
use luma_domain::settings::AppSettings;
use luma_ipc::{OnlineState, SourceSummary};
use sqlx::Row;

fn normalize_root(path: &str) -> String {
    path.trim_start_matches(r"\\?\").to_lowercase()
}

fn online_state_of(raw: &str) -> OnlineState {
    match raw {
        "online" => OnlineState::Online,
        "offline" => OnlineState::Offline,
        _ => OnlineState::Unknown,
    }
}

fn online_state_str(state: OnlineState) -> &'static str {
    match state {
        OnlineState::Online => "online",
        OnlineState::Offline => "offline",
        OnlineState::Unknown => "unknown",
    }
}

const SOURCE_SQL: &str = r#"
SELECT s.id AS id, s.label AS label, s.root_path AS root_path, s.online_state AS online_state,
       s.enabled AS enabled,
       (SELECT COUNT(*) FROM media_files f WHERE f.source_id = s.id AND f.missing_since IS NULL) AS file_count,
       (SELECT COUNT(DISTINCT CASE WHEN mi.kind = 'episode' THEN mi.parent_id ELSE mi.id END)
          FROM media_files f JOIN media_items mi ON mi.id = f.item_id
         WHERE f.source_id = s.id AND f.item_id IS NOT NULL) AS item_count,
       (SELECT MAX(sc.finished_at) FROM scans sc WHERE sc.source_id = s.id) AS last_scan_at
FROM media_sources s
"#;

fn source_from_row(row: &sqlx::sqlite::SqliteRow) -> DomainResult<SourceSummary> {
    Ok(SourceSummary {
        id: row.try_get("id").map_err(storage)?,
        label: row.try_get("label").map_err(storage)?,
        root_path: row.try_get("root_path").map_err(storage)?,
        online_state: online_state_of(
            &row.try_get::<String, _>("online_state").unwrap_or_default(),
        ),
        enabled: row.try_get::<i64, _>("enabled").unwrap_or(1) != 0,
        file_count: row.try_get("file_count").unwrap_or(0),
        item_count: row.try_get("item_count").unwrap_or(0),
        last_scan_at: row.try_get("last_scan_at").ok().flatten(),
    })
}

#[derive(Clone)]
pub struct SqliteSources {
    store: SqliteStore,
}

impl SqliteSources {
    pub fn new(store: SqliteStore) -> Self {
        Self { store }
    }
}

#[async_trait::async_trait]
impl SourceRepo for SqliteSources {
    async fn list(&self) -> DomainResult<Vec<SourceSummary>> {
        let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
            "{SOURCE_SQL} ORDER BY s.created_at ASC"
        )))
        .fetch_all(self.store.reader())
        .await
        .map_err(storage)?;
        let mut out = Vec::new();
        for row in &rows {
            out.push(source_from_row(row)?);
        }
        Ok(out)
    }

    async fn get(&self, id: &str) -> DomainResult<SourceSummary> {
        let row = sqlx::query(sqlx::AssertSqlSafe(format!("{SOURCE_SQL} WHERE s.id = ?")))
            .bind(id)
            .fetch_optional(self.store.reader())
            .await
            .map_err(storage)?
            .ok_or_else(|| DomainError::NotFound("来源不存在".into()))?;
        source_from_row(&row)
    }

    async fn add(&self, root_path: &str, label: &str) -> DomainResult<SourceSummary> {
        let normalized = normalize_root(root_path);
        let now = now_ms();
        let id = new_id();
        sqlx::query(
            "INSERT INTO media_sources (id, root_path, normalized_root, label, created_at, updated_at) \
             VALUES (?,?,?,?,?,?) ON CONFLICT(normalized_root) DO UPDATE SET updated_at = excluded.updated_at",
        )
        .bind(&id)
        .bind(root_path)
        .bind(&normalized)
        .bind(label)
        .bind(now)
        .bind(now)
        .execute(self.store.writer())
        .await
        .map_err(storage)?;

        let row = sqlx::query(sqlx::AssertSqlSafe(format!(
            "{SOURCE_SQL} WHERE s.normalized_root = ?"
        )))
        .bind(&normalized)
        .fetch_one(self.store.reader())
        .await
        .map_err(storage)?;
        source_from_row(&row)
    }

    async fn remove(&self, id: &str) -> DomainResult<()> {
        sqlx::query("DELETE FROM media_sources WHERE id = ?")
            .bind(id)
            .execute(self.store.writer())
            .await
            .map_err(storage)?;
        // 删除没有文件的孤立作品（不触碰磁盘上的文件）。
        sqlx::query(
            "DELETE FROM media_items WHERE id NOT IN \
             (SELECT item_id FROM media_files WHERE item_id IS NOT NULL) \
             AND id NOT IN (SELECT parent_id FROM media_items WHERE parent_id IS NOT NULL)",
        )
        .execute(self.store.writer())
        .await
        .map_err(storage)?;
        Ok(())
    }

    async fn set_online(&self, id: &str, online: OnlineState) -> DomainResult<()> {
        sqlx::query("UPDATE media_sources SET online_state = ?, updated_at = ? WHERE id = ?")
            .bind(online_state_str(online))
            .bind(now_ms())
            .bind(id)
            .execute(self.store.writer())
            .await
            .map_err(storage)?;
        Ok(())
    }

    async fn all_roots(&self) -> DomainResult<Vec<(String, String)>> {
        let rows = sqlx::query("SELECT id, root_path FROM media_sources WHERE enabled = 1")
            .fetch_all(self.store.reader())
            .await
            .map_err(storage)?;
        let mut out = Vec::new();
        for row in &rows {
            out.push((
                row.try_get::<String, _>("id").unwrap_or_default(),
                row.try_get::<String, _>("root_path").unwrap_or_default(),
            ));
        }
        Ok(out)
    }
}

#[derive(Clone)]
pub struct SqliteProgress {
    store: SqliteStore,
}

impl SqliteProgress {
    pub fn new(store: SqliteStore) -> Self {
        Self { store }
    }
}

#[async_trait::async_trait]
impl ProgressRepo for SqliteProgress {
    async fn get(&self, item_id: &str) -> DomainResult<Option<ProgressRecord>> {
        let row = sqlx::query(
            "SELECT item_id, position_ms, duration_ms, completed FROM playback_progress WHERE item_id = ?",
        )
        .bind(item_id)
        .fetch_optional(self.store.reader())
        .await
        .map_err(storage)?;
        Ok(row.map(|r| ProgressRecord {
            item_id: r.try_get("item_id").unwrap_or_default(),
            position_ms: r.try_get("position_ms").unwrap_or(0),
            duration_ms: r.try_get("duration_ms").ok().flatten(),
            completed: r.try_get::<i64, _>("completed").unwrap_or(0) != 0,
        }))
    }

    async fn upsert(
        &self,
        item_id: &str,
        position_ms: i64,
        duration_ms: Option<i64>,
        completed: bool,
        now: i64,
    ) -> DomainResult<()> {
        sqlx::query(
            "INSERT INTO playback_progress (item_id, position_ms, duration_ms, completed, completed_at, updated_at) \
             VALUES (?,?,?,?,?,?) \
             ON CONFLICT(item_id) DO UPDATE SET position_ms = excluded.position_ms, \
             duration_ms = COALESCE(excluded.duration_ms, playback_progress.duration_ms), \
             completed = excluded.completed, \
             completed_at = CASE WHEN excluded.completed = 1 THEN COALESCE(playback_progress.completed_at, excluded.completed_at) \
                                 ELSE NULL END, \
             updated_at = excluded.updated_at",
        )
        .bind(item_id)
        .bind(position_ms.max(0))
        .bind(duration_ms)
        .bind(if completed { 1 } else { 0 })
        .bind(if completed { Some(now) } else { None })
        .bind(now)
        .execute(self.store.writer())
        .await
        .map_err(storage)?;
        Ok(())
    }
}

#[derive(Clone)]
pub struct SqliteSessions {
    store: SqliteStore,
}

impl SqliteSessions {
    pub fn new(store: SqliteStore) -> Self {
        Self { store }
    }
}

#[async_trait::async_trait]
impl SessionRepo for SqliteSessions {
    async fn create(
        &self,
        session_id: &str,
        item_id: &str,
        file_id: &str,
        generation: i64,
        now: i64,
    ) -> DomainResult<()> {
        sqlx::query(
            "INSERT INTO playback_sessions (id, item_id, file_id, generation, state, started_at, updated_at) \
             VALUES (?,?,?,?,'launching',?,?)",
        )
        .bind(session_id)
        .bind(item_id)
        .bind(file_id)
        .bind(generation)
        .bind(now)
        .bind(now)
        .execute(self.store.writer())
        .await
        .map_err(storage)?;
        Ok(())
    }

    async fn checkpoint(
        &self,
        session_id: &str,
        state: &str,
        checkpoint_ms: i64,
        now: i64,
    ) -> DomainResult<()> {
        sqlx::query(
            "UPDATE playback_sessions SET state = ?, checkpoint_ms = ?, updated_at = ? WHERE id = ?",
        )
        .bind(state)
        .bind(checkpoint_ms.max(0))
        .bind(now)
        .bind(session_id)
        .execute(self.store.writer())
        .await
        .map_err(storage)?;
        Ok(())
    }

    async fn finish(
        &self,
        session_id: &str,
        state: &str,
        exit_kind: &str,
        checkpoint_ms: i64,
        now: i64,
    ) -> DomainResult<()> {
        sqlx::query(
            "UPDATE playback_sessions SET state = ?, exit_kind = ?, checkpoint_ms = ?, updated_at = ? WHERE id = ?",
        )
        .bind(state)
        .bind(exit_kind)
        .bind(checkpoint_ms.max(0))
        .bind(now)
        .bind(session_id)
        .execute(self.store.writer())
        .await
        .map_err(storage)?;
        Ok(())
    }

    async fn mark_interrupted(&self, now: i64) -> DomainResult<i64> {
        let result = sqlx::query(
            "UPDATE playback_sessions SET state = 'crashed', exit_kind = 'crashed', updated_at = ? \
             WHERE state IN ('launching','loading','playing','paused')",
        )
        .bind(now)
        .execute(self.store.writer())
        .await
        .map_err(storage)?;
        Ok(result.rows_affected() as i64)
    }
}

#[derive(Clone)]
pub struct SqliteSettings {
    store: SqliteStore,
}

impl SqliteSettings {
    pub fn new(store: SqliteStore) -> Self {
        Self { store }
    }
}

#[async_trait::async_trait]
impl SettingsRepo for SqliteSettings {
    async fn get(&self) -> DomainResult<AppSettings> {
        let row = sqlx::query("SELECT value_json FROM app_settings WHERE key = 'app'")
            .fetch_optional(self.store.reader())
            .await
            .map_err(storage)?;
        match row {
            Some(r) => {
                let raw: String = r.try_get("value_json").map_err(storage)?;
                Ok(serde_json::from_str(&raw).unwrap_or_default())
            }
            None => Ok(AppSettings::default()),
        }
    }

    async fn put(&self, settings: &AppSettings) -> DomainResult<()> {
        let raw = serde_json::to_string(settings).map_err(storage)?;
        sqlx::query(
            "INSERT INTO app_settings (key, value_json, updated_at) VALUES ('app', ?, ?) \
             ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json, updated_at = excluded.updated_at",
        )
        .bind(raw)
        .bind(now_ms())
        .execute(self.store.writer())
        .await
        .map_err(storage)?;
        Ok(())
    }
}

#[derive(Clone)]
pub struct SqliteOutbox {
    store: SqliteStore,
}

impl SqliteOutbox {
    pub fn new(store: SqliteStore) -> Self {
        Self { store }
    }
}

#[async_trait::async_trait]
impl OutboxRepo for SqliteOutbox {
    async fn claim(&self, now: i64, limit: i64) -> DomainResult<Vec<OutboxRecord>> {
        let rows = sqlx::query(
            "SELECT id, event_type, aggregate_id, payload_json, attempts FROM outbox \
             WHERE published_at IS NULL AND available_at <= ? ORDER BY created_at ASC LIMIT ?",
        )
        .bind(now)
        .bind(limit)
        .fetch_all(self.store.reader())
        .await
        .map_err(storage)?;
        let mut out = Vec::new();
        for row in &rows {
            out.push(OutboxRecord {
                id: row.try_get("id").map_err(storage)?,
                event_type: row.try_get("event_type").map_err(storage)?,
                aggregate_id: row.try_get("aggregate_id").map_err(storage)?,
                payload_json: row.try_get("payload_json").map_err(storage)?,
                attempts: row.try_get("attempts").unwrap_or(0),
            });
        }
        Ok(out)
    }

    async fn mark_published(&self, ids: &[String], now: i64) -> DomainResult<()> {
        for id in ids {
            sqlx::query("UPDATE outbox SET published_at = ?, last_error = NULL WHERE id = ?")
                .bind(now)
                .bind(id)
                .execute(self.store.writer())
                .await
                .map_err(storage)?;
        }
        Ok(())
    }

    async fn mark_failed(&self, id: &str, now: i64, next_at: i64, err: &str) -> DomainResult<()> {
        sqlx::query(
            "UPDATE outbox SET attempts = attempts + 1, available_at = ?, last_error = ?, created_at = created_at \
             WHERE id = ? AND published_at IS NULL",
        )
        .bind(next_at)
        .bind(err)
        .bind(id)
        .execute(self.store.writer())
        .await
        .map_err(storage)?;
        let _ = now;
        Ok(())
    }
}
