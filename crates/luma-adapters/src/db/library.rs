//! 媒体库读取模型（列表、继续观看、详情）。

use super::{storage, SqliteStore};
use crate::db::files::display_path;
use luma_application::ports::LibraryRepo;
use luma_application::records::now_ms;
use luma_domain::error::{DomainError, DomainResult};
use luma_domain::scoring::MatchState;
use luma_ipc::{
    FileSummary, ItemAiStatus, ItemKind, LibraryQuery, MediaCard, MediaCardPage, MediaDetail,
    SortKey,
};
use sqlx::sqlite::SqliteRow;
use sqlx::{QueryBuilder, Row, Sqlite};

const CARD_COLS: &str = r#"
m.id AS id,
m.kind AS kind,
m.title AS title,
m.original_title AS original_title,
CAST(substr(m.release_date, 1, 4) AS INTEGER) AS release_year,
m.poster_key AS poster_key,
m.backdrop_key AS backdrop_key,
m.dominant_color AS dominant_color,
m.match_state AS match_state,
m.updated_at AS updated_at,
m.season_number AS season_number,
m.episode_number AS episode_number,
m.parent_id AS parent_id,
par.title AS parent_title,
p.position_ms AS position_ms,
p.duration_ms AS duration_ms,
p.completed AS completed,
p.updated_at AS progress_updated_at,
(SELECT f.id FROM media_files f WHERE f.item_id = m.id AND f.missing_since IS NULL ORDER BY f.size_bytes DESC LIMIT 1) AS primary_file_id,
(SELECT COUNT(*) FROM media_files f WHERE f.item_id = m.id) AS file_count,
(SELECT COUNT(*) FROM media_files f WHERE f.item_id = m.id AND f.missing_since IS NOT NULL) AS missing_files,
EXISTS(SELECT 1 FROM ai_chunks c WHERE c.item_id = m.id) AS has_ai
"#;

const CARD_FROM: &str = r#"
FROM media_items m
LEFT JOIN playback_progress p ON p.item_id = m.id
LEFT JOIN media_items par ON par.id = m.parent_id
"#;

fn kind_of(raw: &str) -> ItemKind {
    match raw {
        "series" => ItemKind::Series,
        "episode" => ItemKind::Episode,
        _ => ItemKind::Movie,
    }
}

fn match_state_of(raw: &str) -> MatchState {
    match raw {
        "auto" => MatchState::Auto,
        "manual" => MatchState::Manual,
        "review" => MatchState::Review,
        _ => MatchState::Unmatched,
    }
}

pub fn card_from_row(row: &SqliteRow) -> DomainResult<MediaCard> {
    let position: Option<i64> = row.try_get("position_ms").ok().flatten();
    let duration: Option<i64> = row.try_get("duration_ms").ok().flatten();
    let completed: Option<i64> = row.try_get("completed").ok().flatten();
    let ratio = match (position, duration) {
        (Some(p), Some(d)) if d > 0 => Some((p as f64 / d as f64).clamp(0.0, 1.0)),
        _ => None,
    };
    Ok(MediaCard {
        id: row.try_get("id").map_err(storage)?,
        kind: kind_of(&row.try_get::<String, _>("kind").map_err(storage)?),
        title: row.try_get("title").map_err(storage)?,
        original_title: row.try_get("original_title").ok().flatten(),
        year: row.try_get("release_year").ok().flatten(),
        poster_key: row.try_get("poster_key").ok().flatten(),
        backdrop_key: row.try_get("backdrop_key").ok().flatten(),
        dominant_color: row.try_get("dominant_color").ok().flatten(),
        match_state: match_state_of(&row.try_get::<String, _>("match_state").map_err(storage)?),
        progress_ms: position,
        duration_ms: duration,
        completed: completed.unwrap_or(0) != 0,
        progress_ratio: ratio,
        updated_at: row.try_get("updated_at").map_err(storage)?,
        last_watched_at: row.try_get("progress_updated_at").ok().flatten(),
        season_number: row.try_get("season_number").ok().flatten(),
        episode_number: row.try_get("episode_number").ok().flatten(),
        parent_id: row.try_get("parent_id").ok().flatten(),
        parent_title: row.try_get("parent_title").ok().flatten(),
        primary_file_id: row.try_get("primary_file_id").ok().flatten(),
        file_count: row.try_get("file_count").unwrap_or(0),
        missing_files: row.try_get("missing_files").unwrap_or(0),
        has_ai: row.try_get::<i64, _>("has_ai").unwrap_or(0) != 0,
    })
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Cursor {
    k: serde_json::Value,
    id: String,
}

fn encode_cursor(key: serde_json::Value, id: String) -> String {
    serde_json::to_string(&Cursor { k: key, id }).unwrap_or_default()
}

fn decode_cursor(raw: &str) -> DomainResult<Cursor> {
    serde_json::from_str::<Cursor>(raw).map_err(|_| DomainError::Invalid("游标格式错误".into()))
}

#[derive(Clone)]
pub struct SqliteLibrary {
    store: SqliteStore,
}

impl SqliteLibrary {
    pub fn new(store: SqliteStore) -> Self {
        Self { store }
    }
}

#[async_trait::async_trait]
impl LibraryRepo for SqliteLibrary {
    async fn query(&self, q: &LibraryQuery) -> DomainResult<MediaCardPage> {
        let limit = q.limit.unwrap_or(60).clamp(1, 200);
        let cursor = match &q.cursor {
            Some(c) => Some(decode_cursor(c)?),
            None => None,
        };

        // 排序键表达式、方向与游标比较方向。
        let (key_expr, key_order, id_order, cmp) = match q.sort {
            SortKey::UpdatedAtDesc => ("m.updated_at", "DESC", "DESC", "<"),
            SortKey::LastWatchedDesc => ("COALESCE(p.updated_at, 0)", "DESC", "DESC", "<"),
            SortKey::TitleAsc => ("m.title COLLATE NOCASE", "ASC", "ASC", ">"),
            SortKey::YearDesc => (
                "COALESCE(CAST(substr(m.release_date,1,4) AS INTEGER), 0)",
                "DESC",
                "DESC",
                "<",
            ),
        };

        // 第一步只取 id 与排序键：分页游标与排序由索引或窄行排序完成，
        // 昂贵的相关子查询只对最终一页生效。
        let mut qb: QueryBuilder<Sqlite> = QueryBuilder::new("SELECT m.id AS id, ");
        qb.push(key_expr).push(" AS sort_key FROM media_items m");
        if matches!(q.sort, SortKey::LastWatchedDesc) {
            qb.push(" LEFT JOIN playback_progress p ON p.item_id = m.id");
        }
        qb.push(" WHERE 1=1");
        match q.kind {
            Some(ItemKind::Movie) => {
                qb.push(" AND m.kind = 'movie'");
            }
            Some(ItemKind::Series) => {
                qb.push(" AND m.kind = 'series'");
            }
            Some(ItemKind::Episode) => {
                qb.push(" AND m.kind = 'episode'");
            }
            None => {
                qb.push(" AND m.kind IN ('movie','series')");
            }
        }
        if let Some(state) = q.match_state {
            let raw = match state {
                MatchState::Auto => "auto",
                MatchState::Manual => "manual",
                MatchState::Review => "review",
                MatchState::Unmatched => "unmatched",
            };
            qb.push(" AND m.match_state = ").push_bind(raw.to_string());
        }
        if let Some(source) = &q.source_id {
            // 剧集条目的文件挂在分集上：同时匹配直接挂载的文件与子分集的文件。
            qb.push(" AND (EXISTS (SELECT 1 FROM media_files f WHERE f.item_id = m.id AND f.source_id = ")
                .push_bind(source.clone())
                .push(") OR EXISTS (SELECT 1 FROM media_files f2 JOIN media_items e ON e.id = f2.item_id WHERE e.parent_id = m.id AND f2.source_id = ")
                .push_bind(source.clone())
                .push("))");
        }
        if let Some(text) = &q.query {
            let pattern = format!("%{}%", text.trim().to_lowercase());
            qb.push(" AND (LOWER(m.title) LIKE ")
                .push_bind(pattern.clone())
                .push(" OR LOWER(COALESCE(m.original_title,'')) LIKE ")
                .push_bind(pattern)
                .push(")");
        }
        if let Some(c) = &cursor {
            qb.push(" AND (")
                .push(key_expr)
                .push(", m.id) ")
                .push(cmp)
                .push(" (");
            match q.sort {
                SortKey::TitleAsc => {
                    qb.push_bind(c.k.as_str().unwrap_or("").to_string());
                }
                _ => {
                    qb.push_bind(c.k.as_i64().unwrap_or(0));
                }
            }
            qb.push(", ").push_bind(c.id.clone()).push(")");
        }
        qb.push(" ORDER BY ")
            .push(key_expr)
            .push(" ")
            .push(key_order)
            .push(", m.id ")
            .push(id_order)
            .push(" LIMIT ")
            .push_bind(limit + 1);

        let key_rows = qb
            .build()
            .fetch_all(self.store.reader())
            .await
            .map_err(storage)?;
        let has_more = key_rows.len() as i64 > limit;
        let page_rows = &key_rows[..key_rows.len().min(limit as usize)];
        if page_rows.is_empty() {
            return Ok(MediaCardPage {
                items: Vec::new(),
                next_cursor: None,
            });
        }

        // 第二步：按本页 id 批量取卡片列，并保持第一步的顺序。
        let mut ids = Vec::with_capacity(page_rows.len());
        let mut keys = Vec::with_capacity(page_rows.len());
        for row in page_rows {
            ids.push(row.try_get::<String, _>("id").map_err(storage)?);
            keys.push(match q.sort {
                SortKey::TitleAsc => {
                    serde_json::json!(row.try_get::<String, _>("sort_key").map_err(storage)?)
                }
                _ => serde_json::json!(row.try_get::<i64, _>("sort_key").map_err(storage)?),
            });
        }

        let mut card_qb: QueryBuilder<Sqlite> =
            QueryBuilder::new(format!("SELECT {CARD_COLS} {CARD_FROM} WHERE m.id IN ("));
        {
            let mut sep = card_qb.separated(", ");
            for id in &ids {
                sep.push_bind(id.clone());
            }
        }
        card_qb.push(")");
        let rows = card_qb
            .build()
            .fetch_all(self.store.reader())
            .await
            .map_err(storage)?;
        let mut by_id = std::collections::HashMap::with_capacity(rows.len());
        for row in rows {
            let id: String = row.try_get("id").map_err(storage)?;
            by_id.insert(id, row);
        }
        let mut items = Vec::with_capacity(ids.len());
        for id in &ids {
            let row = by_id
                .get(id)
                .ok_or_else(|| DomainError::Storage("分页结果与作品表不一致".into()))?;
            items.push(card_from_row(row)?);
        }

        let next_cursor = if has_more {
            let last = page_rows.len() - 1;
            Some(encode_cursor(keys[last].clone(), ids[last].clone()))
        } else {
            None
        };
        Ok(MediaCardPage { items, next_cursor })
    }

    async fn continue_watching(&self, limit: i64) -> DomainResult<Vec<MediaCard>> {
        let sql = format!(
            "SELECT {CARD_COLS} {CARD_FROM} WHERE p.completed = 0 AND p.position_ms > 0 \
             ORDER BY p.updated_at DESC LIMIT ?"
        );
        let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(limit)
            .fetch_all(self.store.reader())
            .await
            .map_err(storage)?;
        let mut items = Vec::new();
        for row in &rows {
            items.push(card_from_row(row)?);
        }
        Ok(items)
    }

    async fn detail(&self, item_id: &str) -> DomainResult<MediaDetail> {
        let sql = format!("SELECT {CARD_COLS} {CARD_FROM} WHERE m.id = ?");
        let row = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(item_id)
            .fetch_optional(self.store.reader())
            .await
            .map_err(storage)?
            .ok_or_else(|| DomainError::NotFound("作品不存在".into()))?;
        let card = card_from_row(&row)?;

        let extra = sqlx::query(
            "SELECT overview, genres_json, runtime_min, vote_average_x10, release_date, \
             match_score, match_source, metadata_rev, tmdb_id FROM media_items WHERE id = ?",
        )
        .bind(item_id)
        .fetch_one(self.store.reader())
        .await
        .map_err(storage)?;

        let genres: Vec<String> = extra
            .try_get::<String, _>("genres_json")
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default();

        let file_rows = sqlx::query(
            "SELECT id, path, size_bytes, missing_since, probe_state, technical_json \
             FROM media_files WHERE item_id = ? ORDER BY size_bytes DESC",
        )
        .bind(item_id)
        .fetch_all(self.store.reader())
        .await
        .map_err(storage)?;

        let mut files = Vec::new();
        let primary = card.primary_file_id.clone();
        for (idx, f) in file_rows.iter().enumerate() {
            let path: String = f.try_get("path").map_err(storage)?;
            let technical: Option<String> = f.try_get("technical_json").ok().flatten();
            let info: Option<luma_application::records::TechnicalInfo> =
                technical.and_then(|raw| serde_json::from_str(&raw).ok());
            files.push(FileSummary {
                id: f.try_get("id").map_err(storage)?,
                display_path: display_path(&path),
                size_bytes: f.try_get("size_bytes").unwrap_or(0),
                missing: f
                    .try_get::<Option<i64>, _>("missing_since")
                    .ok()
                    .flatten()
                    .is_some(),
                probe_state: f
                    .try_get("probe_state")
                    .unwrap_or_else(|_| "pending".into()),
                resolution: info.as_ref().and_then(|i| i.resolution.clone()),
                video_codec: info.as_ref().and_then(|i| i.video_codec.clone()),
                audio_codec: info.as_ref().and_then(|i| i.audio_codec.clone()),
                duration_ms: info.as_ref().and_then(|i| i.duration_ms),
                is_primary: primary.as_deref() == f.try_get::<String, _>("id").ok().as_deref()
                    || (primary.is_none() && idx == 0),
            });
        }

        // 剧集：子集；单集：同级
        let (episodes, seasons) = if card.kind == ItemKind::Series {
            let ep_sql = format!(
                "SELECT {CARD_COLS} {CARD_FROM} WHERE m.parent_id = ? \
                 ORDER BY m.season_number ASC, m.episode_number ASC"
            );
            let rows = sqlx::query(sqlx::AssertSqlSafe(ep_sql))
                .bind(item_id)
                .fetch_all(self.store.reader())
                .await
                .map_err(storage)?;
            let mut eps = Vec::new();
            for row in &rows {
                eps.push(card_from_row(row)?);
            }
            let mut season_list: Vec<i32> = eps.iter().filter_map(|e| e.season_number).collect();
            season_list.sort_unstable();
            season_list.dedup();
            (eps, season_list)
        } else {
            (Vec::new(), Vec::new())
        };

        let ai_row = sqlx::query(
            "SELECT COUNT(*) AS chunk_count, MAX(model_id) AS model_id, MAX(created_at) AS last_run \
             FROM ai_chunks WHERE item_id = ?",
        )
        .bind(item_id)
        .fetch_one(self.store.reader())
        .await
        .map_err(storage)?;
        let chunk_count: i64 = ai_row.try_get("chunk_count").unwrap_or(0);

        Ok(MediaDetail {
            card,
            overview: extra.try_get("overview").ok().flatten(),
            genres,
            runtime_min: extra.try_get("runtime_min").ok().flatten(),
            vote_average_x10: extra.try_get("vote_average_x10").ok().flatten(),
            release_date: extra.try_get("release_date").ok().flatten(),
            match_score: extra.try_get("match_score").ok().flatten(),
            match_source: extra.try_get("match_source").ok().flatten(),
            metadata_rev: extra.try_get("metadata_rev").unwrap_or(0),
            tmdb_id: extra.try_get("tmdb_id").ok().flatten(),
            files,
            seasons,
            episodes,
            ai: ItemAiStatus {
                indexed: chunk_count > 0,
                chunk_count,
                model_id: ai_row.try_get("model_id").ok().flatten(),
                last_run_at: ai_row.try_get("last_run").ok().flatten(),
            },
        })
    }
}

/// 供测试与命令层复用的时间辅助。
pub fn now() -> i64 {
    now_ms()
}
