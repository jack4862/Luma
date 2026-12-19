//! 任务队列：claim 使用单条 `UPDATE ... RETURNING`，自带原子性。

use super::{storage, SqliteStore};
use luma_application::ports::JobRepo;
use luma_application::records::{new_id, now_ms, JobRecord, JobSpec, JobState};
use luma_domain::error::{DomainError, DomainResult};
use luma_ipc::{JobCounts, JobSummary, JobSummaryPage, KindCount};
use sqlx::Row;

#[derive(Clone)]
pub struct SqliteJobs {
    store: SqliteStore,
}

impl SqliteJobs {
    pub fn new(store: SqliteStore) -> Self {
        Self { store }
    }
}

const JOB_COLS: &str = "id, kind, payload_json, state, attempts, max_attempts, available_at, \
                         lease_until, last_error_kind, last_error_message, created_at, updated_at";

fn job_record(row: &sqlx::sqlite::SqliteRow) -> DomainResult<JobRecord> {
    let state_raw: String = row.try_get("state").map_err(storage)?;
    let state = match state_raw.as_str() {
        "queued" => JobState::Queued,
        "leased" => JobState::Leased,
        "done" => JobState::Done,
        "failed" => JobState::Failed,
        "cancelled" => JobState::Cancelled,
        _ => JobState::Queued,
    };
    Ok(JobRecord {
        id: row.try_get("id").map_err(storage)?,
        kind: row.try_get("kind").map_err(storage)?,
        payload_json: row.try_get("payload_json").map_err(storage)?,
        state,
        attempts: row.try_get("attempts").unwrap_or(0),
        max_attempts: row.try_get("max_attempts").unwrap_or(5),
        available_at: row.try_get("available_at").unwrap_or(0),
        lease_until: row.try_get("lease_until").ok().flatten(),
        last_error_kind: row.try_get("last_error_kind").ok().flatten(),
        last_error_message: row.try_get("last_error_message").ok().flatten(),
        created_at: row.try_get("created_at").unwrap_or(0),
        updated_at: row.try_get("updated_at").unwrap_or(0),
    })
}

#[async_trait::async_trait]
impl JobRepo for SqliteJobs {
    async fn enqueue(&self, spec: JobSpec) -> DomainResult<Option<String>> {
        let id = new_id();
        let now = now_ms();
        let result = sqlx::query(
            "INSERT INTO jobs (id, kind, priority, payload_json, idempotency_key, state, available_at, \
             max_attempts, created_at, updated_at) VALUES (?,?,?,?,?,'queued',?,?,?,?) \
             ON CONFLICT(idempotency_key) DO NOTHING",
        )
        .bind(&id)
        .bind(&spec.kind)
        .bind(spec.priority)
        .bind(&spec.payload_json)
        .bind(&spec.idempotency_key)
        .bind(spec.available_at)
        .bind(spec.max_attempts)
        .bind(now)
        .bind(now)
        .execute(self.store.writer())
        .await
        .map_err(storage)?;
        if result.rows_affected() == 0 {
            Ok(None)
        } else {
            Ok(Some(id))
        }
    }

    async fn claim(
        &self,
        kinds: &[String],
        now: i64,
        lease_ms: i64,
    ) -> DomainResult<Option<JobRecord>> {
        let kinds_json = serde_json::to_string(kinds).map_err(storage)?;
        let row = sqlx::query(sqlx::AssertSqlSafe(format!(
            "UPDATE jobs SET state = 'leased', lease_until = ?, attempts = attempts + 1, updated_at = ? \
             WHERE id = (SELECT id FROM jobs WHERE state = 'queued' \
                         AND kind IN (SELECT value FROM json_each(?)) AND available_at <= ? \
                         ORDER BY priority DESC, available_at ASC, id ASC LIMIT 1) \
             RETURNING {JOB_COLS}"
        )))
        .bind(lease_ms + now)
        .bind(now)
        .bind(kinds_json)
        .bind(now)
        .fetch_optional(self.store.writer())
        .await
        .map_err(storage)?;
        match row {
            Some(r) => Ok(Some(job_record(&r)?)),
            None => Ok(None),
        }
    }

    async fn requeue_expired(&self, now: i64) -> DomainResult<i64> {
        let result = sqlx::query(
            "UPDATE jobs SET state = 'queued', lease_until = NULL, updated_at = ? \
             WHERE state = 'leased' AND lease_until IS NOT NULL AND lease_until < ?",
        )
        .bind(now)
        .bind(now)
        .execute(self.store.writer())
        .await
        .map_err(storage)?;
        Ok(result.rows_affected() as i64)
    }

    async fn renew(&self, job_id: &str, now: i64, lease_ms: i64) -> DomainResult<()> {
        sqlx::query(
            "UPDATE jobs SET lease_until = ?, updated_at = ? WHERE id = ? AND state = 'leased'",
        )
        .bind(now + lease_ms)
        .bind(now)
        .bind(job_id)
        .execute(self.store.writer())
        .await
        .map_err(storage)?;
        Ok(())
    }

    async fn complete(&self, job_id: &str, now: i64) -> DomainResult<()> {
        sqlx::query(
            "UPDATE jobs SET state = 'done', lease_until = NULL, updated_at = ? WHERE id = ?",
        )
        .bind(now)
        .bind(job_id)
        .execute(self.store.writer())
        .await
        .map_err(storage)?;
        Ok(())
    }

    async fn fail(
        &self,
        job_id: &str,
        now: i64,
        kind: &str,
        message: &str,
        next_available_at: Option<i64>,
        terminal: bool,
    ) -> DomainResult<()> {
        if terminal {
            sqlx::query(
                "UPDATE jobs SET state = 'failed', lease_until = NULL, last_error_kind = ?, \
                 last_error_message = ?, updated_at = ? WHERE id = ?",
            )
            .bind(kind)
            .bind(message)
            .bind(now)
            .bind(job_id)
            .execute(self.store.writer())
            .await
            .map_err(storage)?;
        } else {
            sqlx::query(
                "UPDATE jobs SET state = 'queued', lease_until = NULL, available_at = ?, last_error_kind = ?, \
                 last_error_message = ?, updated_at = ? WHERE id = ?",
            )
            .bind(next_available_at.unwrap_or(now))
            .bind(kind)
            .bind(message)
            .bind(now)
            .bind(job_id)
            .execute(self.store.writer())
            .await
            .map_err(storage)?;
        }
        Ok(())
    }

    async fn cancel(&self, job_id: &str, now: i64) -> DomainResult<()> {
        sqlx::query(
            "UPDATE jobs SET state = 'cancelled', lease_until = NULL, updated_at = ? \
             WHERE id = ? AND state IN ('queued','leased')",
        )
        .bind(now)
        .bind(job_id)
        .execute(self.store.writer())
        .await
        .map_err(storage)?;
        Ok(())
    }

    async fn defer(
        &self,
        job_id: &str,
        now: i64,
        next_available_at: i64,
        kind: &str,
        message: &str,
    ) -> DomainResult<()> {
        sqlx::query(
            "UPDATE jobs SET state = 'queued', lease_until = NULL, available_at = ?, last_error_kind = ?, \
             last_error_message = ?, updated_at = ?, attempts = CASE WHEN attempts > 0 THEN attempts - 1 ELSE 0 END \
             WHERE id = ?",
        )
        .bind(next_available_at)
        .bind(kind)
        .bind(message)
        .bind(now)
        .bind(job_id)
        .execute(self.store.writer())
        .await
        .map_err(storage)?;
        Ok(())
    }

    async fn retry(&self, job_id: &str, now: i64) -> DomainResult<()> {
        let job = self.get(job_id).await?;
        if job.state != JobState::Failed && job.state != JobState::Cancelled {
            return Err(DomainError::JobNotRetryable(format!("{:?}", job.state)));
        }
        sqlx::query(
            "UPDATE jobs SET state = 'queued', attempts = 0, available_at = ?, lease_until = NULL, \
             last_error_kind = NULL, last_error_message = NULL, updated_at = ? WHERE id = ?",
        )
        .bind(now)
        .bind(now)
        .bind(job_id)
        .execute(self.store.writer())
        .await
        .map_err(storage)?;
        Ok(())
    }

    async fn list(
        &self,
        kind: Option<&str>,
        cursor: Option<&str>,
        limit: i64,
    ) -> DomainResult<JobSummaryPage> {
        let limit = limit.clamp(1, 200);
        let mut sql = format!("SELECT {JOB_COLS} FROM jobs WHERE 1=1");
        if kind.is_some() {
            sql.push_str(" AND kind = ?");
        }
        if cursor.is_some() {
            sql.push_str(" AND (updated_at, id) < (?, ?)");
        }
        sql.push_str(" ORDER BY updated_at DESC, id DESC LIMIT ?");

        // 仅拼接静态 WHERE/ORDER 片段，值全部走绑定参数。
        let mut query = sqlx::query(sqlx::AssertSqlSafe(sql));
        if let Some(k) = kind {
            query = query.bind(k.to_string());
        }
        if let Some(c) = cursor {
            let mut parts = c.rsplitn(2, '|');
            let id = parts.next().unwrap_or("").to_string();
            let updated = parts.next().unwrap_or("0").parse::<i64>().unwrap_or(0);
            query = query.bind(updated).bind(id);
        }
        let rows = query
            .bind(limit + 1)
            .fetch_all(self.store.reader())
            .await
            .map_err(storage)?;

        let has_more = rows.len() as i64 > limit;
        let mut items = Vec::new();
        for row in rows.iter().take(limit as usize) {
            let record = job_record(row)?;
            items.push(JobSummary {
                id: record.id,
                kind: record.kind,
                state: record.state.as_str().to_string(),
                attempts: record.attempts,
                max_attempts: record.max_attempts,
                available_at: record.available_at,
                last_error_kind: record.last_error_kind,
                last_error_message: record.last_error_message,
                created_at: record.created_at,
                updated_at: record.updated_at,
            });
        }
        let next_cursor = if has_more {
            items.last().map(|j| format!("{}|{}", j.updated_at, j.id))
        } else {
            None
        };
        Ok(JobSummaryPage { items, next_cursor })
    }

    async fn counts(&self) -> DomainResult<JobCounts> {
        let rows = sqlx::query(
            "SELECT kind, SUM(state = 'queued') AS queued, SUM(state = 'leased') AS running, \
             SUM(state = 'failed') AS failed FROM jobs GROUP BY kind",
        )
        .fetch_all(self.store.reader())
        .await
        .map_err(storage)?;

        let mut by_kind = Vec::new();
        let mut queued = 0i64;
        let mut running = 0i64;
        let mut failed = 0i64;
        for row in &rows {
            let q: i64 = row.try_get("queued").unwrap_or(0);
            let r: i64 = row.try_get("running").unwrap_or(0);
            let f: i64 = row.try_get("failed").unwrap_or(0);
            queued += q;
            running += r;
            failed += f;
            by_kind.push(KindCount {
                kind: row.try_get("kind").unwrap_or_default(),
                queued: q,
                running: r,
                failed: f,
            });
        }
        Ok(JobCounts {
            queued,
            running,
            failed,
            by_kind,
        })
    }

    async fn get(&self, job_id: &str) -> DomainResult<JobRecord> {
        let row = sqlx::query(sqlx::AssertSqlSafe(format!(
            "SELECT {JOB_COLS} FROM jobs WHERE id = ?"
        )))
        .bind(job_id)
        .fetch_optional(self.store.reader())
        .await
        .map_err(storage)?
        .ok_or_else(|| DomainError::NotFound("任务不存在".into()))?;
        job_record(&row)
    }

    async fn find_by_key(&self, key: &str) -> DomainResult<Option<JobRecord>> {
        let row = sqlx::query(sqlx::AssertSqlSafe(format!(
            "SELECT {JOB_COLS} FROM jobs WHERE idempotency_key = ?"
        )))
        .bind(key)
        .fetch_optional(self.store.reader())
        .await
        .map_err(storage)?;
        match row {
            Some(r) => Ok(Some(job_record(&r)?)),
            None => Ok(None),
        }
    }

    async fn count_queued(&self, kind: &str) -> DomainResult<i64> {
        let row = sqlx::query(
            "SELECT COUNT(*) AS n FROM jobs WHERE kind = ? AND state IN ('queued','leased')",
        )
        .bind(kind)
        .fetch_one(self.store.reader())
        .await
        .map_err(storage)?;
        Ok(row.try_get("n").unwrap_or(0))
    }
}
