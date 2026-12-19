//! 作品绑定：占位创建、匹配应用、清除与影响范围。
//!
//! 人工确认与自动匹配共用一条事务路径：只在数据库内改绑定，
//! 不移动文件、不删除观看进度。

use super::files::insert_outbox;
use super::{storage, SqliteStore};
use luma_application::ports::ItemRepo;
use luma_application::records::{image_cache_key, new_id, now_ms, MatchApply, VideoResourceRow};
use luma_domain::error::{DomainError, DomainResult};
use luma_domain::parser::ParsedName;
use luma_domain::scoring::{CandidateKind, MatchState};
use luma_ipc::MatchImpact;
use sqlx::{Row, Sqlite, Transaction};

#[derive(Clone)]
pub struct SqliteItems {
    store: SqliteStore,
}

impl SqliteItems {
    pub fn new(store: SqliteStore) -> Self {
        Self { store }
    }
}

async fn find_or_create_series(
    tx: &mut Transaction<'_, Sqlite>,
    title: &str,
    now: i64,
) -> DomainResult<String> {
    let existing = sqlx::query(
        "SELECT id FROM media_items WHERE kind = 'series' AND title = ? \
         ORDER BY (tmdb_id IS NOT NULL) DESC, created_at ASC LIMIT 1",
    )
    .bind(title)
    .fetch_optional(&mut **tx)
    .await
    .map_err(storage)?;
    if let Some(row) = existing {
        return row.try_get("id").map_err(storage);
    }
    let id = new_id();
    sqlx::query(
        "INSERT INTO media_items (id, kind, title, created_at, updated_at) VALUES (?, 'series', ?, ?, ?)",
    )
    .bind(&id)
    .bind(title)
    .bind(now)
    .bind(now)
    .execute(&mut **tx)
    .await
    .map_err(storage)?;
    Ok(id)
}

async fn upsert_episode(
    tx: &mut Transaction<'_, Sqlite>,
    series_id: &str,
    season: i32,
    episode: i32,
    now: i64,
) -> DomainResult<String> {
    let title = format!("第{season}季 第{episode}集");
    sqlx::query(
        "INSERT INTO media_items (id, kind, parent_id, season_number, episode_number, title, created_at, updated_at) \
         VALUES (?, 'episode', ?, ?, ?, ?, ?, ?) \
         ON CONFLICT(parent_id, season_number, episode_number) WHERE kind = 'episode' \
         DO UPDATE SET updated_at = excluded.updated_at",
    )
    .bind(new_id())
    .bind(series_id)
    .bind(season)
    .bind(episode)
    .bind(title)
    .bind(now)
    .bind(now)
    .execute(&mut **tx)
    .await
    .map_err(storage)?;

    let row = sqlx::query(
        "SELECT id FROM media_items WHERE kind = 'episode' AND parent_id = ? \
         AND season_number = ? AND episode_number = ?",
    )
    .bind(series_id)
    .bind(season)
    .bind(episode)
    .fetch_one(&mut **tx)
    .await
    .map_err(storage)?;
    row.try_get("id").map_err(storage)
}

async fn delete_orphan_tx(tx: &mut Transaction<'_, Sqlite>, item_id: &str) -> DomainResult<()> {
    let row = sqlx::query("SELECT kind, parent_id FROM media_items WHERE id = ?")
        .bind(item_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(storage)?;
    let Some(row) = row else { return Ok(()) };
    let kind: String = row.try_get("kind").map_err(storage)?;
    let has_files = sqlx::query("SELECT 1 FROM media_files WHERE item_id = ? LIMIT 1")
        .bind(item_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(storage)?
        .is_some();
    if has_files {
        return Ok(());
    }
    if kind == "series" {
        let has_children = sqlx::query("SELECT 1 FROM media_items WHERE parent_id = ? LIMIT 1")
            .bind(item_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(storage)?
            .is_some();
        if has_children {
            return Ok(());
        }
    }
    if kind == "episode" {
        let parent: Option<String> = row.try_get("parent_id").ok().flatten();
        sqlx::query("DELETE FROM media_items WHERE id = ?")
            .bind(item_id)
            .execute(&mut **tx)
            .await
            .map_err(storage)?;
        if let Some(parent) = parent {
            Box::pin(delete_orphan_tx(tx, &parent)).await?;
        }
        return Ok(());
    }
    sqlx::query("DELETE FROM media_items WHERE id = ?")
        .bind(item_id)
        .execute(&mut **tx)
        .await
        .map_err(storage)?;
    Ok(())
}

#[async_trait::async_trait]
impl ItemRepo for SqliteItems {
    async fn ensure_placeholder(&self, file_id: &str, parsed: &ParsedName) -> DomainResult<String> {
        let mut tx = self.store.writer().begin().await.map_err(storage)?;
        let now = now_ms();

        let existing = sqlx::query("SELECT item_id FROM media_files WHERE id = ?")
            .bind(file_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(storage)?
            .and_then(|r| r.try_get::<Option<String>, _>(0).ok().flatten());
        if let Some(id) = existing {
            tx.commit().await.map_err(storage)?;
            return Ok(id);
        }

        let item_id = if parsed.is_series {
            let series_id = find_or_create_series(&mut tx, &parsed.title, now).await?;
            let season = parsed.season.unwrap_or(1).max(0);
            let episode = parsed.episode.unwrap_or(1).max(1);
            upsert_episode(&mut tx, &series_id, season, episode, now).await?
        } else {
            let id = new_id();
            sqlx::query(
                "INSERT INTO media_items (id, kind, title, release_date, created_at, updated_at) \
                 VALUES (?, 'movie', ?, ?, ?, ?)",
            )
            .bind(&id)
            .bind(&parsed.title)
            .bind(parsed.year.map(|y| format!("{y}-01-01")))
            .bind(now)
            .bind(now)
            .execute(&mut *tx)
            .await
            .map_err(storage)?;
            id
        };

        sqlx::query("UPDATE media_files SET item_id = ?, updated_at = ? WHERE id = ?")
            .bind(&item_id)
            .bind(now)
            .bind(file_id)
            .execute(&mut *tx)
            .await
            .map_err(storage)?;
        tx.commit().await.map_err(storage)?;
        Ok(item_id)
    }

    async fn apply_match(&self, apply: &MatchApply) -> DomainResult<String> {
        let mut tx = self.store.writer().begin().await.map_err(storage)?;
        let now = now_ms();

        let old_item: Option<String> = sqlx::query("SELECT item_id FROM media_files WHERE id = ?")
            .bind(&apply.file_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(storage)?
            .and_then(|r| r.try_get::<Option<String>, _>(0).ok().flatten());
        let old_parent: Option<String> = match &old_item {
            Some(old) => sqlx::query("SELECT parent_id FROM media_items WHERE id = ?")
                .bind(old)
                .fetch_optional(&mut *tx)
                .await
                .map_err(storage)?
                .and_then(|r| r.try_get::<Option<String>, _>(0).ok().flatten()),
            None => None,
        };

        let state = if apply.manual {
            "manual"
        } else {
            match apply.match_state {
                Some(MatchState::Review) => "review",
                _ => "auto",
            }
        };

        // 1) 解析目标根作品（电影或剧集）
        let root_id = match apply.kind {
            CandidateKind::Movie => {
                let existing =
                    sqlx::query("SELECT id FROM media_items WHERE kind = 'movie' AND tmdb_id = ?")
                        .bind(apply.tmdb_id)
                        .fetch_optional(&mut *tx)
                        .await
                        .map_err(storage)?;
                match existing {
                    Some(row) => row.try_get::<String, _>("id").map_err(storage)?,
                    None => {
                        let placeholder = match &old_item {
                            Some(old) => sqlx::query(
                                "SELECT id, tmdb_id FROM media_items WHERE id = ? AND kind = 'movie'",
                            )
                            .bind(old)
                            .fetch_optional(&mut *tx)
                            .await
                            .map_err(storage)?,
                            None => None,
                        };
                        match placeholder {
                            Some(row)
                                if row
                                    .try_get::<Option<i64>, _>("tmdb_id")
                                    .ok()
                                    .flatten()
                                    .is_none() =>
                            {
                                row.try_get::<String, _>("id").map_err(storage)?
                            }
                            _ => {
                                let id = new_id();
                                sqlx::query(
                                    "INSERT INTO media_items (id, kind, title, created_at, updated_at) \
                                     VALUES (?, 'movie', ?, ?, ?)",
                                )
                                .bind(&id)
                                .bind(&apply.title)
                                .bind(now)
                                .bind(now)
                                .execute(&mut *tx)
                                .await
                                .map_err(storage)?;
                                id
                            }
                        }
                    }
                }
            }
            CandidateKind::Series => {
                let existing =
                    sqlx::query("SELECT id FROM media_items WHERE kind = 'series' AND tmdb_id = ?")
                        .bind(apply.tmdb_id)
                        .fetch_optional(&mut *tx)
                        .await
                        .map_err(storage)?;
                match existing {
                    Some(row) => row.try_get::<String, _>("id").map_err(storage)?,
                    None => {
                        let placeholder_id = old_parent.clone().or_else(|| old_item.clone());
                        let reusable = match &placeholder_id {
                            Some(id) => sqlx::query(
                                "SELECT id FROM media_items WHERE id = ? AND kind = 'series' AND tmdb_id IS NULL",
                            )
                            .bind(id)
                            .fetch_optional(&mut *tx)
                            .await
                            .map_err(storage)?,
                            None => None,
                        };
                        match reusable {
                            Some(row) => row.try_get::<String, _>("id").map_err(storage)?,
                            None => {
                                let id = new_id();
                                sqlx::query(
                                    "INSERT INTO media_items (id, kind, title, created_at, updated_at) \
                                     VALUES (?, 'series', ?, ?, ?)",
                                )
                                .bind(&id)
                                .bind(&apply.title)
                                .bind(now)
                                .bind(now)
                                .execute(&mut *tx)
                                .await
                                .map_err(storage)?;
                                id
                            }
                        }
                    }
                }
            }
        };

        // 2) 更新根作品元数据
        let details = apply.details.clone();
        let poster_key = details
            .as_ref()
            .and_then(|d| d.poster_path.clone())
            .map(|p| image_cache_key(&p, "w500"));
        let backdrop_key = details
            .as_ref()
            .and_then(|d| d.backdrop_path.clone())
            .map(|p| image_cache_key(&p, "w1280"));
        let genres_json = details
            .as_ref()
            .map(|d| serde_json::to_string(&d.genres).unwrap_or_else(|_| "[]".into()))
            .unwrap_or_else(|| "[]".into());
        let release_date = details
            .as_ref()
            .and_then(|d| d.release_date.clone())
            .or_else(|| apply.year.map(|y| format!("{y}-01-01")));

        sqlx::query(
            "UPDATE media_items SET title = ?, original_title = COALESCE(?, original_title), \
             overview = COALESCE(?, overview), release_date = COALESCE(?, release_date), \
             runtime_min = COALESCE(?, runtime_min), vote_average_x10 = COALESCE(?, vote_average_x10), \
             genres_json = ?, poster_key = COALESCE(?, poster_key), backdrop_key = COALESCE(?, backdrop_key), \
             dominant_color = COALESCE(?, dominant_color), tmdb_id = ?, match_state = ?, match_score = ?, \
             match_source = ?, metadata_rev = metadata_rev + 1, updated_at = ? WHERE id = ?",
        )
        .bind(&apply.title)
        .bind(&apply.original_title)
        .bind(details.as_ref().and_then(|d| d.overview.clone()))
        .bind(release_date)
        .bind(details.as_ref().and_then(|d| d.runtime_min))
        .bind(details.as_ref().and_then(|d| d.vote_average_x10))
        .bind(genres_json)
        .bind(poster_key)
        .bind(backdrop_key)
        .bind(details.as_ref().and_then(|d| d.dominant_color.clone()))
        .bind(apply.tmdb_id)
        .bind(state)
        .bind(apply.match_score)
        .bind(if apply.manual { "manual" } else { "auto" })
        .bind(now)
        .bind(&root_id)
        .execute(&mut *tx)
        .await
        .map_err(storage)?;

        // 3) 剧集：确保目标单集存在并绑定文件
        let target_id = if apply.kind == CandidateKind::Series {
            let season = apply.season.unwrap_or(1).max(0);
            let episode = apply.episode.unwrap_or(1).max(1);
            upsert_episode(&mut tx, &root_id, season, episode, now).await?
        } else {
            root_id.clone()
        };

        // 4) 观看进度跟随：目标作品没有进度时继承旧进度
        if let Some(old) = &old_item {
            if old != &target_id {
                sqlx::query(
                    "INSERT INTO playback_progress (item_id, position_ms, duration_ms, completed, completed_at, updated_at) \
                     SELECT ?, position_ms, duration_ms, completed, completed_at, updated_at \
                     FROM playback_progress WHERE item_id = ? \
                     ON CONFLICT(item_id) DO NOTHING",
                )
                .bind(&target_id)
                .bind(old)
                .execute(&mut *tx)
                .await
                .map_err(storage)?;
            }
        }

        // 5) 绑定文件
        sqlx::query("UPDATE media_files SET item_id = ?, updated_at = ? WHERE id = ?")
            .bind(&target_id)
            .bind(now)
            .bind(&apply.file_id)
            .execute(&mut *tx)
            .await
            .map_err(storage)?;

        // 6) outbox：同一事务写入，供 relay 生成图片与 AI 任务
        insert_outbox(
            &mut tx,
            "item.matched",
            &target_id,
            serde_json::json!({
                "item_id": root_id,
                "poster_path": details.as_ref().and_then(|d| d.poster_path.clone()),
                "backdrop_path": details.as_ref().and_then(|d| d.backdrop_path.clone())
            }),
        )
        .await?;

        // 7) 清理旧占位
        if let Some(old) = &old_item {
            if old != &target_id {
                delete_orphan_tx(&mut tx, old).await?;
            }
        }
        if let Some(parent) = &old_parent {
            if parent != &root_id {
                delete_orphan_tx(&mut tx, parent).await?;
            }
        }

        tx.commit().await.map_err(storage)?;
        Ok(target_id)
    }

    async fn clear_match(&self, file_id: &str) -> DomainResult<()> {
        let mut tx = self.store.writer().begin().await.map_err(storage)?;
        let old_item: Option<String> = sqlx::query("SELECT item_id FROM media_files WHERE id = ?")
            .bind(file_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(storage)?
            .and_then(|r| r.try_get::<Option<String>, _>(0).ok().flatten());
        let old_parent = match &old_item {
            Some(old) => sqlx::query("SELECT parent_id FROM media_items WHERE id = ?")
                .bind(old)
                .fetch_optional(&mut *tx)
                .await
                .map_err(storage)?
                .and_then(|r| r.try_get::<Option<String>, _>(0).ok().flatten()),
            None => None,
        };
        sqlx::query("UPDATE media_files SET item_id = NULL, updated_at = ? WHERE id = ?")
            .bind(now_ms())
            .bind(file_id)
            .execute(&mut *tx)
            .await
            .map_err(storage)?;
        if let Some(old) = &old_item {
            delete_orphan_tx(&mut tx, old).await?;
        }
        if let Some(parent) = &old_parent {
            delete_orphan_tx(&mut tx, parent).await?;
        }
        tx.commit().await.map_err(storage)?;
        Ok(())
    }

    async fn item_for_file(&self, file_id: &str) -> DomainResult<Option<String>> {
        let row = sqlx::query("SELECT item_id FROM media_files WHERE id = ?")
            .bind(file_id)
            .fetch_optional(self.store.reader())
            .await
            .map_err(storage)?
            .ok_or_else(|| DomainError::NotFound("文件不存在".into()))?;
        Ok(row.try_get::<Option<String>, _>(0).ok().flatten())
    }

    async fn item_without_tmdb(&self, item_id: &str) -> DomainResult<bool> {
        // 单集本身不写 tmdb_id（绑定在父剧集上），因此按单集所属父剧集判断。
        let row = sqlx::query(
            "SELECT CASE WHEN mi.kind = 'episode' THEN COALESCE(p.tmdb_id, 0) ELSE COALESCE(mi.tmdb_id, 0) END AS bound \
             FROM media_items mi LEFT JOIN media_items p ON p.id = mi.parent_id WHERE mi.id = ?",
        )
        .bind(item_id)
        .fetch_optional(self.store.reader())
        .await
        .map_err(storage)?;
        Ok(match row {
            None => true,
            Some(r) => r.try_get::<i64, _>("bound").unwrap_or(0) == 0,
        })
    }

    async fn impact(
        &self,
        file_id: &str,
        preview_title: &str,
        will_create_series: bool,
    ) -> DomainResult<MatchImpact> {
        let row = sqlx::query(
            "SELECT f.item_id AS item_id, f.parsed_title AS parsed_title, \
             (SELECT COUNT(*) FROM media_files f2 WHERE f2.parsed_title = f.parsed_title) AS affected \
             FROM media_files f WHERE f.id = ?",
        )
        .bind(file_id)
        .fetch_optional(self.store.reader())
        .await
        .map_err(storage)?
        .ok_or_else(|| DomainError::NotFound("文件不存在".into()))?;
        Ok(MatchImpact {
            file_id: file_id.to_string(),
            current_item_id: row.try_get("item_id").ok().flatten(),
            preview_title: preview_title.to_string(),
            will_create_series,
            affected_files: row.try_get("affected").unwrap_or(1),
            will_keep_progress: true,
        })
    }

    async fn delete_orphan(&self, item_id: &str) -> DomainResult<()> {
        let mut tx = self.store.writer().begin().await.map_err(storage)?;
        delete_orphan_tx(&mut tx, item_id).await?;
        tx.commit().await.map_err(storage)?;
        Ok(())
    }

    async fn needs_match(&self, file_id: &str) -> DomainResult<bool> {
        // 单集的绑定记录在父剧集上，不能只看单集自身的 match_state。
        let row = sqlx::query(
            "SELECT CASE WHEN m.kind = 'episode' THEN COALESCE(p.match_state, m.match_state) \
             ELSE m.match_state END AS state \
             FROM media_files f \
             JOIN media_items m ON m.id = f.item_id \
             LEFT JOIN media_items p ON p.id = m.parent_id \
             WHERE f.id = ?",
        )
        .bind(file_id)
        .fetch_optional(self.store.reader())
        .await
        .map_err(storage)?;
        Ok(match row {
            None => false,
            Some(r) => {
                let state: String = r.try_get("state").unwrap_or_else(|_| "unmatched".into());
                state != "manual" && state != "auto"
            }
        })
    }

    async fn files_needing_match(&self) -> DomainResult<Vec<String>> {
        let rows = sqlx::query(
            "SELECT f.id AS id FROM media_files f \
             JOIN media_items m ON m.id = f.item_id \
             LEFT JOIN media_items p ON p.id = m.parent_id \
             WHERE f.missing_since IS NULL \
               AND COALESCE(CASE WHEN m.kind = 'episode' THEN p.match_state ELSE m.match_state END, \
                            m.match_state) NOT IN ('manual', 'auto') \
             ORDER BY f.id ASC",
        )
        .fetch_all(self.store.reader())
        .await
        .map_err(storage)?;
        let mut out = Vec::with_capacity(rows.len());
        for row in &rows {
            out.push(row.try_get::<String, _>("id").map_err(storage)?);
        }
        Ok(out)
    }

    async fn list_video_resources(&self) -> DomainResult<Vec<VideoResourceRow>> {
        let rows = sqlx::query(
            "SELECT f.id AS file_id, f.path AS path, f.size_bytes AS size_bytes, \
                    f.parsed_title AS parsed_title, f.parsed_year AS parsed_year, \
                    f.parsed_season AS parsed_season, f.parsed_episode AS parsed_episode, \
                    m.match_state AS item_match_state, m.title AS item_title, \
                    m.original_title AS item_original_title, m.release_date AS item_release_date, \
                    m.tmdb_id AS item_tmdb_id, m.kind AS item_kind, m.poster_key AS item_poster_key, \
                    p.match_state AS parent_match_state, p.title AS parent_title, \
                    p.original_title AS parent_original_title, \
                    p.release_date AS parent_release_date, p.tmdb_id AS parent_tmdb_id, \
                    p.kind AS parent_kind, p.poster_key AS parent_poster_key \
             FROM media_files f \
             LEFT JOIN media_items m ON m.id = f.item_id \
             LEFT JOIN media_items p ON p.id = m.parent_id \
             WHERE f.missing_since IS NULL \
             ORDER BY f.updated_at DESC, f.id ASC",
        )
        .fetch_all(self.store.reader())
        .await
        .map_err(storage)?;
        let mut out = Vec::with_capacity(rows.len());
        for row in &rows {
            out.push(VideoResourceRow {
                file_id: row.try_get("file_id").map_err(storage)?,
                path: row.try_get("path").map_err(storage)?,
                size_bytes: row.try_get("size_bytes").unwrap_or(0),
                parsed_title: row.try_get("parsed_title").ok().flatten(),
                parsed_year: row.try_get("parsed_year").ok().flatten(),
                parsed_season: row.try_get("parsed_season").ok().flatten(),
                parsed_episode: row.try_get("parsed_episode").ok().flatten(),
                item_match_state: row.try_get("item_match_state").ok().flatten(),
                item_title: row.try_get("item_title").ok().flatten(),
                item_original_title: row.try_get("item_original_title").ok().flatten(),
                item_release_date: row.try_get("item_release_date").ok().flatten(),
                item_tmdb_id: row.try_get("item_tmdb_id").ok().flatten(),
                item_kind: row.try_get("item_kind").ok().flatten(),
                item_poster_key: row.try_get("item_poster_key").ok().flatten(),
                parent_match_state: row.try_get("parent_match_state").ok().flatten(),
                parent_title: row.try_get("parent_title").ok().flatten(),
                parent_original_title: row.try_get("parent_original_title").ok().flatten(),
                parent_release_date: row.try_get("parent_release_date").ok().flatten(),
                parent_tmdb_id: row.try_get("parent_tmdb_id").ok().flatten(),
                parent_kind: row.try_get("parent_kind").ok().flatten(),
                parent_poster_key: row.try_get("parent_poster_key").ok().flatten(),
            });
        }
        Ok(out)
    }

    async fn mark_review(
        &self,
        item_id: &str,
        score: Option<f64>,
        reason: Option<&str>,
    ) -> DomainResult<()> {
        sqlx::query(
            "UPDATE media_items SET match_state = 'review', match_score = ?, match_source = ?, updated_at = ? \
             WHERE id = ? AND match_state NOT IN ('manual','auto')",
        )
        .bind(score)
        .bind(reason)
        .bind(now_ms())
        .bind(item_id)
        .execute(self.store.writer())
        .await
        .map_err(storage)?;
        Ok(())
    }
}
