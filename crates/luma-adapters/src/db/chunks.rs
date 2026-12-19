//! AI 派生片段与检索（FTS5 词法路 + LIKE 单字降级）。

use super::{storage, SqliteStore};
use luma_application::ports::{ChunkRepo, ChunkView, NewChunk, SearchFilters};
use luma_domain::error::{DomainError, DomainResult};
use luma_ipc::ItemKind;
use sqlx::{Row, Sqlite, Transaction};

#[derive(Clone)]
pub struct SqliteChunks {
    store: SqliteStore,
}

impl SqliteChunks {
    pub fn new(store: SqliteStore) -> Self {
        Self { store }
    }
}

fn kind_of(raw: &str) -> ItemKind {
    match raw {
        "series" => ItemKind::Series,
        "episode" => ItemKind::Episode,
        _ => ItemKind::Movie,
    }
}

async fn insert_chunks(
    tx: &mut Transaction<'_, Sqlite>,
    item_id: &str,
    file_id: &str,
    source_kind: &str,
    model_hash: &str,
    prompt_version: &str,
    chunks: &[NewChunk],
) -> DomainResult<i64> {
    for c in chunks {
        sqlx::query(
            "INSERT INTO ai_chunks (item_id, file_id, source_kind, start_ms, end_ms, text, summary, \
             search_text, model_id, model_hash, prompt_version, created_at) \
             VALUES (?,?,?,?,?,?,?,?,?,?,?,?) \
             ON CONFLICT(item_id, file_id, source_kind, start_ms, end_ms, model_hash, prompt_version) \
             DO UPDATE SET text = excluded.text, summary = excluded.summary, search_text = excluded.search_text",
        )
        .bind(item_id)
        .bind(file_id)
        .bind(source_kind)
        .bind(c.start_ms)
        .bind(c.end_ms)
        .bind(&c.text)
        .bind(&c.summary)
        .bind(&c.search_text)
        .bind(&c.model_id)
        .bind(model_hash)
        .bind(prompt_version)
        .bind(luma_application::records::now_ms())
        .execute(&mut **tx)
        .await
        .map_err(storage)?;
    }
    Ok(chunks.len() as i64)
}

#[async_trait::async_trait]
impl ChunkRepo for SqliteChunks {
    async fn replace_chunks(
        &self,
        item_id: &str,
        file_id: &str,
        source_kind: &str,
        model_hash: &str,
        prompt_version: &str,
        chunks: &[NewChunk],
    ) -> DomainResult<i64> {
        let mut tx = self.store.writer().begin().await.map_err(storage)?;
        sqlx::query(
            "DELETE FROM ai_chunks WHERE item_id = ? AND file_id = ? AND source_kind = ? \
             AND model_hash = ? AND prompt_version = ?",
        )
        .bind(item_id)
        .bind(file_id)
        .bind(source_kind)
        .bind(model_hash)
        .bind(prompt_version)
        .execute(&mut *tx)
        .await
        .map_err(storage)?;
        let written = insert_chunks(
            &mut tx,
            item_id,
            file_id,
            source_kind,
            model_hash,
            prompt_version,
            chunks,
        )
        .await?;
        tx.commit().await.map_err(storage)?;
        Ok(written)
    }

    async fn count_for_item(&self, item_id: &str) -> DomainResult<i64> {
        let row = sqlx::query("SELECT COUNT(*) AS n FROM ai_chunks WHERE item_id = ?")
            .bind(item_id)
            .fetch_one(self.store.reader())
            .await
            .map_err(storage)?;
        Ok(row.try_get("n").unwrap_or(0))
    }

    async fn delete_item(&self, item_id: &str) -> DomainResult<()> {
        sqlx::query("DELETE FROM ai_chunks WHERE item_id = ?")
            .bind(item_id)
            .execute(self.store.writer())
            .await
            .map_err(storage)?;
        Ok(())
    }

    async fn stats(&self) -> DomainResult<(i64, i64)> {
        let row = sqlx::query(
            "SELECT COUNT(DISTINCT item_id) AS items, COUNT(*) AS chunks FROM ai_chunks",
        )
        .fetch_one(self.store.reader())
        .await
        .map_err(storage)?;
        Ok((
            row.try_get("items").unwrap_or(0),
            row.try_get("chunks").unwrap_or(0),
        ))
    }

    async fn lex_search(
        &self,
        expr: &str,
        filters: &SearchFilters,
        limit: i64,
    ) -> DomainResult<Vec<(i64, f64)>> {
        if expr.trim().is_empty() {
            return Ok(Vec::new());
        }
        let kind = filters.kind.map(|k| match k {
            ItemKind::Movie => "movie",
            ItemKind::Series => "series",
            ItemKind::Episode => "episode",
        });
        let rows = sqlx::query(
            "SELECT c.id AS chunk_id, bm25(ai_chunks_fts) AS rank \
             FROM ai_chunks_fts \
             JOIN ai_chunks c ON c.id = ai_chunks_fts.rowid \
             JOIN media_items m ON m.id = c.item_id \
             WHERE ai_chunks_fts MATCH ? \
               AND (? IS NULL OR c.item_id = ?) \
               AND (? IS NULL OR m.kind = ?) \
               AND (? IS NULL OR CAST(substr(m.release_date,1,4) AS INTEGER) = ?) \
               AND (? IS NULL OR EXISTS (SELECT 1 FROM media_files f WHERE f.id = c.file_id AND f.source_id = ?)) \
             ORDER BY rank ASC LIMIT ?",
        )
        .bind(expr)
        .bind(&filters.item_id)
        .bind(&filters.item_id)
        .bind(kind)
        .bind(kind)
        .bind(filters.year)
        .bind(filters.year)
        .bind(&filters.source_id)
        .bind(&filters.source_id)
        .bind(limit)
        .fetch_all(self.store.reader())
        .await
        .map_err(|e| {
            // FTS5 表达式语法错误不应让命令失败。
            if e.to_string().contains("fts5") || e.to_string().contains("syntax") {
                DomainError::Invalid("检索表达式无效".into())
            } else {
                storage(e)
            }
        })?;

        let mut out = Vec::new();
        for row in &rows {
            out.push((
                row.try_get::<i64, _>("chunk_id").unwrap_or(0),
                row.try_get::<f64, _>("rank").unwrap_or(0.0),
            ));
        }
        Ok(out)
    }

    async fn like_search(
        &self,
        needle: &str,
        filters: &SearchFilters,
        limit: i64,
    ) -> DomainResult<Vec<(i64, f64)>> {
        let pattern = format!("%{}%", needle.trim());
        let kind = filters.kind.map(|k| match k {
            ItemKind::Movie => "movie",
            ItemKind::Series => "series",
            ItemKind::Episode => "episode",
        });
        let rows = sqlx::query(
            "SELECT c.id AS chunk_id FROM ai_chunks c JOIN media_items m ON m.id = c.item_id \
             WHERE c.text LIKE ? \
               AND (? IS NULL OR c.item_id = ?) \
               AND (? IS NULL OR m.kind = ?) \
               AND (? IS NULL OR CAST(substr(m.release_date,1,4) AS INTEGER) = ?) \
               AND (? IS NULL OR EXISTS (SELECT 1 FROM media_files f WHERE f.id = c.file_id AND f.source_id = ?)) \
             ORDER BY c.item_id, c.start_ms LIMIT ?",
        )
        .bind(pattern)
        .bind(&filters.item_id)
        .bind(&filters.item_id)
        .bind(kind)
        .bind(kind)
        .bind(filters.year)
        .bind(filters.year)
        .bind(&filters.source_id)
        .bind(&filters.source_id)
        .bind(limit)
        .fetch_all(self.store.reader())
        .await
        .map_err(storage)?;
        let mut out = Vec::new();
        for row in &rows {
            out.push((row.try_get::<i64, _>("chunk_id").unwrap_or(0), 0.0));
        }
        Ok(out)
    }

    async fn hydrate(&self, chunk_ids: &[i64]) -> DomainResult<Vec<ChunkView>> {
        if chunk_ids.is_empty() {
            return Ok(Vec::new());
        }
        let placeholders = chunk_ids.iter().map(|_| "?").collect::<Vec<_>>().join(",");
        let sql = format!(
            "SELECT c.id AS chunk_id, c.item_id AS item_id, m.title AS item_title, m.kind AS item_kind, \
             CAST(substr(m.release_date,1,4) AS INTEGER) AS release_year, m.poster_key AS poster_key, \
             m.dominant_color AS dominant_color, c.file_id AS file_id, c.source_kind AS source_kind, \
             c.start_ms AS start_ms, c.end_ms AS end_ms, c.text AS text, c.summary AS summary \
             FROM ai_chunks c JOIN media_items m ON m.id = c.item_id WHERE c.id IN ({placeholders})"
        );
        // SQL 仅由静态片段与占位符拼接，不含用户输入；作为安全断言传给 sqlx 0.9。
        let mut query = sqlx::query(sqlx::AssertSqlSafe(sql));
        for id in chunk_ids {
            query = query.bind(*id);
        }
        let rows = query
            .fetch_all(self.store.reader())
            .await
            .map_err(storage)?;
        let mut out = Vec::new();
        for row in &rows {
            out.push(ChunkView {
                chunk_id: row.try_get("chunk_id").map_err(storage)?,
                item_id: row.try_get("item_id").map_err(storage)?,
                item_title: row.try_get("item_title").map_err(storage)?,
                item_kind: kind_of(&row.try_get::<String, _>("item_kind").unwrap_or_default()),
                year: row.try_get("release_year").ok().flatten(),
                poster_key: row.try_get("poster_key").ok().flatten(),
                dominant_color: row.try_get("dominant_color").ok().flatten(),
                file_id: row.try_get("file_id").map_err(storage)?,
                source_kind: row.try_get("source_kind").map_err(storage)?,
                start_ms: row.try_get("start_ms").unwrap_or(0),
                end_ms: row.try_get("end_ms").unwrap_or(0),
                text: row.try_get("text").unwrap_or_default(),
                summary: row.try_get("summary").unwrap_or_default(),
            });
        }
        Ok(out)
    }
}
