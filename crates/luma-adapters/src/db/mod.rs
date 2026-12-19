//! SQLite 存储：单写者 + 只读连接池、迁移、备份与一致性检查。

pub mod chunks;
pub mod files;
pub mod items;
pub mod jobs;
pub mod library;
pub mod misc;

use luma_domain::error::{DomainError, DomainResult};
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous};
use sqlx::{Row, SqlitePool};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub fn storage<E: std::fmt::Display>(err: E) -> DomainError {
    DomainError::Storage(err.to_string())
}

#[derive(Clone)]
pub struct SqliteStore {
    writer: SqlitePool,
    reader: SqlitePool,
    path: PathBuf,
}

impl SqliteStore {
    pub async fn open(path: &Path) -> DomainResult<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(storage)?;
        }
        let writer_opts = SqliteConnectOptions::new()
            .filename(path)
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal)
            .synchronous(SqliteSynchronous::Normal)
            .busy_timeout(Duration::from_millis(5000))
            .foreign_keys(true)
            .pragma("temp_store", "MEMORY")
            .pragma("wal_autocheckpoint", "1000");
        let reader_opts = writer_opts.clone().read_only(true);

        let writer = SqlitePoolOptions::new()
            .max_connections(1)
            .acquire_timeout(Duration::from_secs(15))
            .connect_with(writer_opts)
            .await
            .map_err(storage)?;
        let reader = SqlitePoolOptions::new()
            .max_connections(4)
            .acquire_timeout(Duration::from_secs(15))
            .connect_with(reader_opts)
            .await
            .map_err(storage)?;

        let store = Self {
            writer,
            reader,
            path: path.to_path_buf(),
        };
        store.migrate().await?;
        Ok(store)
    }

    /// 测试用：内存库（读写共用一个连接）。
    pub async fn open_in_memory() -> DomainResult<Self> {
        let opts = SqliteConnectOptions::new()
            .filename(":memory:")
            .foreign_keys(true)
            .journal_mode(SqliteJournalMode::Memory);
        let writer = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(opts)
            .await
            .map_err(storage)?;
        let store = Self {
            reader: writer.clone(),
            writer,
            path: PathBuf::from(":memory:"),
        };
        store.migrate().await?;
        Ok(store)
    }

    async fn migrate(&self) -> DomainResult<Self> {
        sqlx::migrate!("../../migrations")
            .run(&self.writer)
            .await
            .map_err(|e| DomainError::MigrationFailed(e.to_string()))?;
        Ok(self.clone())
    }

    pub fn writer(&self) -> &SqlitePool {
        &self.writer
    }

    pub fn reader(&self) -> &SqlitePool {
        &self.reader
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub async fn schema_version(&self) -> DomainResult<i64> {
        let row = sqlx::query("SELECT COALESCE(MAX(version), 0) AS v FROM _sqlx_migrations")
            .fetch_one(&self.reader)
            .await
            .map_err(storage)?;
        Ok(row.try_get::<i64, _>("v").unwrap_or(0))
    }

    pub async fn quick_check(&self) -> DomainResult<bool> {
        let row = sqlx::query("PRAGMA quick_check")
            .fetch_one(&self.writer)
            .await
            .map_err(storage)?;
        let result: String = row.try_get(0).map_err(storage)?;
        Ok(result == "ok")
    }

    /// 一致性备份：`VACUUM INTO` 产出独立快照。
    pub async fn backup(&self, dest: &Path) -> DomainResult<()> {
        if dest.exists() {
            std::fs::remove_file(dest).map_err(storage)?;
        }
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent).map_err(storage)?;
        }
        let dest_str = dest.to_string_lossy().to_string();
        sqlx::query("VACUUM INTO ?")
            .bind(dest_str)
            .execute(&self.writer)
            .await
            .map_err(storage)?;
        Ok(())
    }

    pub async fn close(&self) {
        self.writer.close().await;
        self.reader.close().await;
    }
}
