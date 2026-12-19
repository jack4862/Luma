//! 文件、扫描与 outbox 写入（同一事务）。

use super::{storage, SqliteStore};
use luma_application::ports::FileRepo;
use luma_application::records::{new_id, now_ms, FileRecord, ScannedFile, TechnicalInfo};
use luma_domain::error::{DomainError, DomainResult};
use luma_domain::parser::ParsedName;
use sqlx::{Row, Sqlite, Transaction};

pub fn display_path(path: &str) -> String {
    let p = std::path::Path::new(path);
    let file = p
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let parent = p
        .parent()
        .and_then(|d| d.file_name())
        .map(|s| s.to_string_lossy().to_string());
    match parent {
        Some(dir) => format!("{dir}/{file}"),
        None => file,
    }
}

pub async fn insert_outbox(
    tx: &mut Transaction<'_, Sqlite>,
    event_type: &str,
    aggregate_id: &str,
    payload: serde_json::Value,
) -> DomainResult<()> {
    sqlx::query(
        "INSERT INTO outbox (id, aggregate_type, aggregate_id, event_type, payload_json, available_at, created_at) \
         VALUES (?, 'media_file', ?, ?, ?, ?, ?)",
    )
    .bind(new_id())
    .bind(aggregate_id)
    .bind(event_type)
    .bind(payload.to_string())
    .bind(now_ms())
    .bind(now_ms())
    .execute(&mut **tx)
    .await
    .map_err(storage)?;
    Ok(())
}

#[derive(Clone)]
pub struct SqliteFiles {
    store: SqliteStore,
}

impl SqliteFiles {
    pub fn new(store: SqliteStore) -> Self {
        Self { store }
    }
}

fn file_record(row: &sqlx::sqlite::SqliteRow) -> DomainResult<FileRecord> {
    Ok(FileRecord {
        id: row.try_get("id").map_err(storage)?,
        source_id: row.try_get("source_id").map_err(storage)?,
        item_id: row.try_get("item_id").ok().flatten(),
        path: row.try_get("path").map_err(storage)?,
        size_bytes: row.try_get("size_bytes").unwrap_or(0),
        mtime_ns: row.try_get("mtime_ns").unwrap_or(0),
        missing_since: row.try_get("missing_since").ok().flatten(),
        parse_state: row
            .try_get("parse_state")
            .unwrap_or_else(|_| "pending".into()),
        probe_state: row
            .try_get("probe_state")
            .unwrap_or_else(|_| "pending".into()),
        parsed_title: row.try_get("parsed_title").ok().flatten(),
        parsed_year: row.try_get("parsed_year").ok().flatten(),
        parsed_season: row.try_get("parsed_season").ok().flatten(),
        parsed_episode: row.try_get("parsed_episode").ok().flatten(),
    })
}

const FILE_COLS: &str = "id, source_id, item_id, path, size_bytes, mtime_ns, missing_since, \
                         parse_state, probe_state, parsed_title, parsed_year, parsed_season, parsed_episode";

#[async_trait::async_trait]
impl FileRepo for SqliteFiles {
    async fn upsert_seen(
        &self,
        source_id: &str,
        scan_id: &str,
        files: &[ScannedFile],
    ) -> DomainResult<(i64, i64)> {
        let mut tx = self.store.writer().begin().await.map_err(storage)?;
        let now = now_ms();
        let mut added = 0i64;
        let mut updated = 0i64;

        for f in files {
            let existing = sqlx::query(
                "SELECT id, size_bytes, mtime_ns FROM media_files WHERE source_id = ? AND normalized_path = ?",
            )
            .bind(source_id)
            .bind(&f.normalized_path)
            .fetch_optional(&mut *tx)
            .await
            .map_err(storage)?;

            match existing {
                None => {
                    let id = new_id();
                    sqlx::query(
                        "INSERT INTO media_files (id, source_id, path, normalized_path, volume_serial, file_index, \
                         size_bytes, mtime_ns, last_seen_scan_id, created_at, updated_at) \
                         VALUES (?,?,?,?,?,?,?,?,?,?,?)",
                    )
                    .bind(&id)
                    .bind(source_id)
                    .bind(&f.path)
                    .bind(&f.normalized_path)
                    .bind(&f.volume_serial)
                    .bind(&f.file_index)
                    .bind(f.size_bytes)
                    .bind(f.mtime_ns)
                    .bind(scan_id)
                    .bind(now)
                    .bind(now)
                    .execute(&mut *tx)
                    .await
                    .map_err(storage)?;
                    insert_outbox(
                        &mut tx,
                        "file.discovered",
                        &id,
                        serde_json::json!({
                            "file_id": id,
                            "size_bytes": f.size_bytes,
                            "mtime_ns": f.mtime_ns
                        }),
                    )
                    .await?;
                    added += 1;
                }
                Some(row) => {
                    let id: String = row.try_get("id").map_err(storage)?;
                    let size: i64 = row.try_get("size_bytes").unwrap_or(0);
                    let mtime: i64 = row.try_get("mtime_ns").unwrap_or(0);
                    if size != f.size_bytes || mtime != f.mtime_ns {
                        sqlx::query(
                            "UPDATE media_files SET size_bytes = ?, mtime_ns = ?, volume_serial = ?, file_index = ?, \
                             last_seen_scan_id = ?, missing_since = NULL, parse_state = 'pending', \
                             probe_state = 'pending', updated_at = ? WHERE id = ?",
                        )
                        .bind(f.size_bytes)
                        .bind(f.mtime_ns)
                        .bind(&f.volume_serial)
                        .bind(&f.file_index)
                        .bind(scan_id)
                        .bind(now)
                        .bind(&id)
                        .execute(&mut *tx)
                        .await
                        .map_err(storage)?;
                        insert_outbox(
                            &mut tx,
                            "file.changed",
                            &id,
                            serde_json::json!({
                                "file_id": id,
                                "size_bytes": f.size_bytes,
                                "mtime_ns": f.mtime_ns
                            }),
                        )
                        .await?;
                        updated += 1;
                    } else {
                        sqlx::query(
                            "UPDATE media_files SET last_seen_scan_id = ?, missing_since = NULL, updated_at = ? WHERE id = ?",
                        )
                        .bind(scan_id)
                        .bind(now)
                        .bind(&id)
                        .execute(&mut *tx)
                        .await
                        .map_err(storage)?;
                    }
                }
            }
        }

        sqlx::query(
            "UPDATE scans SET total_seen = total_seen + ?, added_count = added_count + ?, \
             updated_count = updated_count + ? WHERE id = ?",
        )
        .bind(files.len() as i64)
        .bind(added)
        .bind(updated)
        .bind(scan_id)
        .execute(&mut *tx)
        .await
        .map_err(storage)?;

        tx.commit().await.map_err(storage)?;
        Ok((added, updated))
    }

    async fn mark_missing(
        &self,
        source_id: &str,
        scan_id: &str,
        grace_hours: i64,
    ) -> DomainResult<i64> {
        let now = now_ms();
        let cutoff = now - grace_hours.max(0) * 3_600_000;
        let result = sqlx::query(
            "UPDATE media_files SET missing_since = ?, updated_at = ? \
             WHERE source_id = ? AND missing_since IS NULL \
             AND (last_seen_scan_id IS NULL OR last_seen_scan_id <> ?) \
             AND updated_at <= ?",
        )
        .bind(now)
        .bind(now)
        .bind(source_id)
        .bind(scan_id)
        .bind(cutoff)
        .execute(self.store.writer())
        .await
        .map_err(storage)?;
        Ok(result.rows_affected() as i64)
    }

    async fn get(&self, file_id: &str) -> DomainResult<FileRecord> {
        let row = sqlx::query(sqlx::AssertSqlSafe(format!(
            "SELECT {FILE_COLS} FROM media_files WHERE id = ?"
        )))
        .bind(file_id)
        .fetch_optional(self.store.reader())
        .await
        .map_err(storage)?
        .ok_or_else(|| DomainError::NotFound("文件不存在".into()))?;
        file_record(&row)
    }

    async fn pending_parse(&self, limit: i64) -> DomainResult<Vec<FileRecord>> {
        let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
            "SELECT {FILE_COLS} FROM media_files WHERE parse_state = 'pending' ORDER BY updated_at LIMIT ?"
        )))
        .bind(limit)
        .fetch_all(self.store.reader())
        .await
        .map_err(storage)?;
        let mut out = Vec::new();
        for row in &rows {
            out.push(file_record(row)?);
        }
        Ok(out)
    }

    async fn set_parse_result(
        &self,
        file_id: &str,
        parsed: &ParsedName,
        state: &str,
    ) -> DomainResult<()> {
        sqlx::query(
            "UPDATE media_files SET parsed_title = ?, parsed_year = ?, parsed_season = ?, parsed_episode = ?, \
             parse_confidence_x1000 = ?, parse_state = ?, updated_at = ? WHERE id = ?",
        )
        .bind(&parsed.title)
        .bind(parsed.year)
        .bind(parsed.season)
        .bind(parsed.episode)
        .bind(parsed.confidence_x1000)
        .bind(state)
        .bind(now_ms())
        .bind(file_id)
        .execute(self.store.writer())
        .await
        .map_err(storage)?;
        Ok(())
    }

    async fn set_probe_result(&self, file_id: &str, info: &TechnicalInfo) -> DomainResult<()> {
        let json = serde_json::to_string(info).map_err(storage)?;
        sqlx::query("UPDATE media_files SET technical_json = ?, probe_state = 'probed', updated_at = ? WHERE id = ?")
            .bind(json)
            .bind(now_ms())
            .bind(file_id)
            .execute(self.store.writer())
            .await
            .map_err(storage)?;
        Ok(())
    }

    async fn set_probe_failed(&self, file_id: &str, _reason: &str) -> DomainResult<()> {
        sqlx::query("UPDATE media_files SET probe_state = 'failed', updated_at = ? WHERE id = ?")
            .bind(now_ms())
            .bind(file_id)
            .execute(self.store.writer())
            .await
            .map_err(storage)?;
        Ok(())
    }

    async fn files_for_item(&self, item_id: &str) -> DomainResult<Vec<FileRecord>> {
        let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
            "SELECT {FILE_COLS} FROM media_files WHERE item_id = ? ORDER BY size_bytes DESC"
        )))
        .bind(item_id)
        .fetch_all(self.store.reader())
        .await
        .map_err(storage)?;
        let mut out = Vec::new();
        for row in &rows {
            out.push(file_record(row)?);
        }
        Ok(out)
    }

    async fn count_for_source(&self, source_id: &str) -> DomainResult<i64> {
        let row = sqlx::query(
            "SELECT COUNT(*) AS n FROM media_files WHERE source_id = ? AND missing_since IS NULL",
        )
        .bind(source_id)
        .fetch_one(self.store.reader())
        .await
        .map_err(storage)?;
        Ok(row.try_get("n").unwrap_or(0))
    }

    async fn scan_state(&self, scan_id: &str) -> DomainResult<Option<String>> {
        let row = sqlx::query("SELECT state FROM scans WHERE id = ?")
            .bind(scan_id)
            .fetch_optional(self.store.reader())
            .await
            .map_err(storage)?;
        Ok(row.and_then(|r| r.try_get::<String, _>("state").ok()))
    }

    async fn create_scan(&self, source_id: &str, mode: &str) -> DomainResult<String> {
        let id = new_id();
        let now = now_ms();
        sqlx::query(
            "INSERT INTO scans (id, source_id, mode, state, started_at, created_at) VALUES (?,?,?,'walking',?,?)",
        )
        .bind(&id)
        .bind(source_id)
        .bind(mode)
        .bind(now)
        .bind(now)
        .execute(self.store.writer())
        .await
        .map_err(storage)?;
        sqlx::query("UPDATE media_sources SET last_scan_id = ?, updated_at = ? WHERE id = ?")
            .bind(&id)
            .bind(now)
            .bind(source_id)
            .execute(self.store.writer())
            .await
            .map_err(storage)?;
        Ok(id)
    }

    async fn finish_scan(
        &self,
        scan_id: &str,
        state: &str,
        _added: i64,
        _updated: i64,
        missing: i64,
        error: Option<&str>,
    ) -> DomainResult<()> {
        sqlx::query(
            "UPDATE scans SET state = ?, finished_at = ?, missing_count = ?, error_code = ? WHERE id = ?",
        )
        .bind(state)
        .bind(now_ms())
        .bind(missing)
        .bind(error)
        .bind(scan_id)
        .execute(self.store.writer())
        .await
        .map_err(storage)?;
        Ok(())
    }
}
