//! 匹配：候选、影响范围预览、人工确认与清除。
//!
//! 人工确认只改变数据库绑定，绝不移动文件、绝不删除观看进度。

use crate::context::SharedPorts;
use crate::handlers::{path_parts, write_metadata_chunk};
use crate::records::{image_cache_key, ImageState, MatchApply};
use luma_domain::error::{DomainError, DomainResult};
use luma_domain::parser::{normalize_for_match, parse_file_name};
use luma_domain::scoring::{decide, rank, string_similarity, Candidate, CandidateKind, MatchState};
use luma_ipc::{
    ManualMetadataResult, ManualSearchPage, ManualSearchRequest, ManualVideoResource,
    MatchCandidateDto, MatchCandidatePage, MatchConfirmRequest, MatchImpact,
};
use std::path::Path;
use std::time::Duration;

pub async fn candidates(ports: &SharedPorts, file_id: &str) -> DomainResult<MatchCandidatePage> {
    let file = ports.files.get(file_id).await?;
    let (name, parent, grandparent) = path_parts(&file.path);
    let parsed = parse_file_name(&name, parent.as_deref(), grandparent.as_deref());
    let kind = if parsed.is_series {
        CandidateKind::Series
    } else {
        CandidateKind::Movie
    };

    let cands = if ports.metadata.status().configured {
        ports
            .metadata
            .search(&parsed.title, parsed.year, kind)
            .await
            .unwrap_or_default()
    } else {
        Vec::new()
    };

    let decision = decide(&parsed, &cands);
    let ranked = rank(&parsed, &cands);
    let best_id = decision.best.as_ref().map(|b| b.candidate.tmdb_id);

    let candidates = ranked
        .into_iter()
        .take(10)
        .map(|sc| {
            let is_best = Some(sc.candidate.tmdb_id) == best_id;
            let decision_state = if !is_best {
                MatchState::Unmatched
            } else {
                decision.state
            };
            MatchCandidateDto {
                tmdb_id: sc.candidate.tmdb_id,
                kind: sc.candidate.kind,
                title: sc.candidate.title.clone(),
                original_title: sc.candidate.original_title.clone(),
                year: sc.candidate.year,
                overview: None,
                poster_path: None,
                score: sc.score.total,
                breakdown: sc.score.clone(),
                hard_conflicts: sc.score.hard_conflicts.clone(),
                decision: decision_state,
            }
        })
        .collect();

    Ok(MatchCandidatePage {
        parsed_title: parsed.title,
        parsed_year: parsed.year,
        parsed_season: parsed.season,
        parsed_episode: parsed.episode,
        parser_version: parsed.parser_version as i32,
        decision: decision.state,
        reason: decision.reason,
        candidates,
    })
}

pub async fn preview(ports: &SharedPorts, req: &MatchConfirmRequest) -> DomainResult<MatchImpact> {
    let will_create_series = req.kind == CandidateKind::Series;
    ports
        .items
        .impact(&req.file_id, &req.title, will_create_series)
        .await
}

pub async fn confirm(ports: &SharedPorts, req: &MatchConfirmRequest) -> DomainResult<()> {
    let file = ports.files.get(&req.file_id).await?;
    let details = ports
        .metadata
        .details(req.tmdb_id, req.kind)
        .await
        .ok()
        .flatten();
    let item_id = ports
        .items
        .apply_match(&MatchApply {
            file_id: req.file_id.clone(),
            tmdb_id: req.tmdb_id,
            kind: req.kind,
            title: req.title.clone(),
            original_title: req.original_title.clone(),
            year: req.year,
            season: file.parsed_season,
            episode: file.parsed_episode,
            match_state: None,
            match_score: None,
            details: details.clone(),
            manual: true,
        })
        .await?;
    if let Some(details) = details {
        write_metadata_chunk(ports, &req.file_id, &item_id, &details).await?;
    }
    ports.events.publish(
        "item_projection_changed",
        serde_json::json!({ "itemId": item_id, "fileId": req.file_id, "refresh": true }),
    );
    Ok(())
}

pub async fn clear(ports: &SharedPorts, file_id: &str) -> DomainResult<()> {
    if ports.files.get(file_id).await.is_err() {
        return Err(DomainError::NotFound("文件不存在".into()));
    }
    // 未匹配占位条目（作品及其父剧集都没有 TMDB 绑定）强行清除会解绑文件并删除占位条目，
    // 导致作品从媒体库消失。这里保持幂等空操作，前端也只在已匹配时提供该按钮。
    // 注意：单集的绑定记录在父剧集上，不能用单集自己的 match_state 判断。
    if let Ok(Some(item_id)) = ports.items.item_for_file(file_id).await {
        if ports
            .items
            .item_without_tmdb(&item_id)
            .await
            .unwrap_or(false)
        {
            return Ok(());
        }
    }
    ports.items.clear_match(file_id).await?;
    ports.events.publish(
        "item_projection_changed",
        serde_json::json!({ "fileId": file_id, "refresh": true }),
    );
    Ok(())
}

fn tokens_of(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|token| !token.is_empty())
        .map(|token| token.to_lowercase())
        .collect()
}

/// 本地视频资源匹配规则：编号/名称精准 → 文件名或标题前缀 → 多词/子串/相似度模糊 → 年份编号。
/// 返回 `(匹配方式, 相关度)`；`None` 表示不匹配。
fn rank_video_text(
    query: &str,
    file_name: &str,
    path: &str,
    parsed_title: &str,
    metadata_title: Option<&str>,
    metadata_original_title: Option<&str>,
    year: Option<i32>,
) -> Option<(&'static str, f64)> {
    let q_raw = query.trim().to_lowercase();
    if q_raw.is_empty() {
        return None;
    }
    let q_norm = normalize_for_match(&q_raw);
    let stem = Path::new(file_name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(file_name)
        .to_lowercase();
    let exact_fields = [
        file_name.to_lowercase(),
        stem.clone(),
        parsed_title.trim().to_lowercase(),
        metadata_title.unwrap_or("").trim().to_lowercase(),
        metadata_original_title.unwrap_or("").trim().to_lowercase(),
    ];
    if exact_fields
        .iter()
        .any(|value| !value.is_empty() && value.as_str() == q_raw.as_str())
    {
        return Some(("编号精准匹配", 1.0));
    }
    let q_tokens = tokens_of(&q_raw);
    // 仅把带数字的词元（如 v1 / v2 / 0042 / s01e02）当作“编号精准匹配”，普通单词继续走前缀/模糊匹配。
    if q_tokens.len() == 1 && q_tokens[0].chars().any(|c| c.is_ascii_digit()) {
        let mut hay_tokens = tokens_of(&stem);
        hay_tokens.extend(tokens_of(parsed_title));
        if let Some(title) = metadata_title {
            hay_tokens.extend(tokens_of(title));
        }
        if let Some(title) = metadata_original_title {
            hay_tokens.extend(tokens_of(title));
        }
        if hay_tokens.iter().any(|token| *token == q_tokens[0]) {
            return Some(("编号精准匹配", 0.97));
        }
    }
    if exact_fields
        .iter()
        .any(|value| !value.is_empty() && value.starts_with(&q_raw))
    {
        return Some(("前缀匹配", 0.9));
    }
    if !q_norm.is_empty()
        && exact_fields
            .iter()
            .any(|value| normalize_for_match(value).starts_with(&q_norm))
    {
        return Some(("前缀匹配", 0.88));
    }
    let hay = format!(
        "{} {} {} {} {}",
        file_name.to_lowercase(),
        path.to_lowercase(),
        parsed_title.to_lowercase(),
        metadata_title.unwrap_or("").to_lowercase(),
        metadata_original_title.unwrap_or("").to_lowercase()
    );
    if q_tokens.len() > 1 && q_tokens.iter().all(|token| hay.contains(token.as_str())) {
        return Some(("模糊匹配", 0.82));
    }
    if hay.contains(&q_raw) {
        return Some(("模糊匹配", 0.8));
    }
    if !q_norm.is_empty() {
        let best = [
            parsed_title.to_string(),
            metadata_title.unwrap_or("").to_string(),
            metadata_original_title.unwrap_or("").to_string(),
            stem.clone(),
        ]
        .iter()
        .map(|value| string_similarity(&q_norm, &normalize_for_match(value)))
        .fold(0.0f64, f64::max);
        if best >= 0.5 {
            return Some(("模糊匹配", 0.45 + best * 0.3));
        }
    }
    if let Some(year) = year {
        if q_raw == year.to_string() {
            return Some(("编号精准匹配", 0.85));
        }
    }
    None
}

/// 在线元数据候选匹配规则：编号精准 → 标题精准 → 前缀 → 包含/多词 → 相似度 → 来源推荐顺序。
fn rank_metadata_candidate(query: &str, candidate: &Candidate) -> (&'static str, f64) {
    let q_raw = query.trim().to_lowercase();
    let q_norm = normalize_for_match(query);
    if !q_raw.is_empty()
        && q_raw.chars().all(|c| c.is_ascii_digit())
        && candidate.tmdb_id.to_string() == q_raw
    {
        return ("编号精准匹配", 1.0);
    }
    let titles: Vec<String> = [
        Some(candidate.title.as_str()),
        candidate.original_title.as_deref(),
    ]
    .into_iter()
    .flatten()
    .filter(|title| !title.trim().is_empty())
    .map(|title| title.trim().to_lowercase())
    .collect();
    let norms: Vec<String> = titles
        .iter()
        .map(|title| normalize_for_match(title))
        .collect();
    if titles.iter().any(|title| title.as_str() == q_raw.as_str())
        || (!q_norm.is_empty() && norms.iter().any(|title| title.as_str() == q_norm.as_str()))
    {
        return ("精准匹配", 0.99);
    }
    if titles
        .iter()
        .any(|title| !q_raw.is_empty() && title.starts_with(&q_raw))
        || (!q_norm.is_empty() && norms.iter().any(|title| title.starts_with(&q_norm)))
    {
        return ("前缀匹配", 0.92);
    }
    let q_tokens = tokens_of(&q_raw);
    if q_tokens.len() > 1
        && titles
            .iter()
            .any(|title| q_tokens.iter().all(|token| title.contains(token.as_str())))
    {
        return ("模糊匹配", 0.84);
    }
    if (!q_raw.is_empty() && titles.iter().any(|title| title.contains(&q_raw)))
        || (!q_norm.is_empty() && norms.iter().any(|title| title.contains(&q_norm)))
    {
        return ("模糊匹配", 0.8);
    }
    if !q_norm.is_empty() {
        let best = norms
            .iter()
            .map(|title| string_similarity(&q_norm, title))
            .fold(0.0f64, f64::max);
        if best >= 0.5 {
            return ("模糊匹配", 0.5 + best * 0.25);
        }
    }
    (
        "来源推荐",
        0.35 + candidate.popularity_prior.clamp(0.0, 1.0) * 0.1,
    )
}

/// 为元数据候选补缩略图：并行下载到本地图片缓存（单张 4 秒超时，失败/超时不阻塞结果）。
async fn attach_posters(
    ports: &SharedPorts,
    results: &mut [ManualMetadataResult],
    posters: &[Option<String>],
) {
    let mut set: tokio::task::JoinSet<(usize, Option<String>)> = tokio::task::JoinSet::new();
    for (index, poster) in posters.iter().enumerate() {
        let Some(path) = poster.clone() else {
            continue;
        };
        let images = ports.images.clone();
        set.spawn(async move {
            let size = "w185";
            let state =
                tokio::time::timeout(Duration::from_secs(4), images.request(&path, size)).await;
            let key = match state {
                Ok(Ok(ImageState::Ready { .. })) => Some(image_cache_key(&path, size)),
                _ => None,
            };
            (index, key)
        });
    }
    while let Some(joined) = set.join_next().await {
        if let Ok((index, key)) = joined {
            if let Some(item) = results.get_mut(index) {
                item.poster_key = key;
            }
        }
    }
}

/// 手动搜索匹配：输入任意关键词/代号/编号，同时搜索全量本地视频资源库与在线元数据资源。
pub async fn manual_search(
    ports: &SharedPorts,
    req: &ManualSearchRequest,
) -> DomainResult<ManualSearchPage> {
    let file = ports.files.get(&req.file_id).await?;
    let target_display_path = file
        .path
        .strip_prefix(r"\\?\")
        .unwrap_or(&file.path)
        .to_string();
    let target_file_name = Path::new(&file.path)
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let query: String = req.query.trim().chars().take(120).collect();
    let mut page = ManualSearchPage {
        query: query.clone(),
        target_file_id: file.id.clone(),
        target_file_name,
        target_display_path,
        metadata: Vec::new(),
        local_videos: Vec::new(),
        metadata_error: None,
    };
    if query.is_empty() {
        return Ok(page);
    }

    // 1) 全量本地视频资源库搜索（跨全部来源与目录）。
    let rows = ports.items.list_video_resources().await.unwrap_or_default();
    for row in rows {
        let is_episode = row.item_kind.as_deref() == Some("episode");
        let (state_raw, title, original, release, tmdb_id, kind_raw, poster_key) = if is_episode {
            (
                row.parent_match_state
                    .clone()
                    .or(row.item_match_state.clone()),
                row.parent_title.clone().or(row.item_title.clone()),
                row.parent_original_title
                    .clone()
                    .or(row.item_original_title.clone()),
                row.parent_release_date
                    .clone()
                    .or(row.item_release_date.clone()),
                row.parent_tmdb_id.or(row.item_tmdb_id),
                row.parent_kind.clone().or(row.item_kind.clone()),
                row.parent_poster_key
                    .clone()
                    .or(row.item_poster_key.clone()),
            )
        } else {
            (
                row.item_match_state.clone(),
                row.item_title.clone(),
                row.item_original_title.clone(),
                row.item_release_date.clone(),
                row.item_tmdb_id,
                row.item_kind.clone(),
                row.item_poster_key.clone(),
            )
        };
        let file_name = Path::new(&row.path)
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        let display_path = row
            .path
            .strip_prefix(r"\\?\")
            .unwrap_or(&row.path)
            .to_string();
        let parsed_title = row.parsed_title.clone().unwrap_or_else(|| {
            Path::new(&file_name)
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default()
        });
        let state = match state_raw.as_deref() {
            Some("auto") => MatchState::Auto,
            Some("manual") => MatchState::Manual,
            Some("review") => MatchState::Review,
            _ => MatchState::Unmatched,
        };
        let bound = tmdb_id.is_some() && matches!(state, MatchState::Auto | MatchState::Manual);
        let metadata_title = if bound {
            title.filter(|value| !value.trim().is_empty())
        } else {
            None
        };
        let metadata_original_title = if bound {
            original.filter(|value| !value.trim().is_empty())
        } else {
            None
        };
        let metadata_year = if bound {
            release
                .as_deref()
                .and_then(|date| date.get(0..4))
                .and_then(|year| year.parse::<i32>().ok())
        } else {
            None
        };
        let kind = if bound {
            match kind_raw.as_deref() {
                Some("movie") => Some(CandidateKind::Movie),
                Some("series") => Some(CandidateKind::Series),
                _ => None,
            }
        } else {
            None
        };
        let Some((match_kind, relevance)) = rank_video_text(
            &query,
            &file_name,
            &display_path,
            &parsed_title,
            metadata_title.as_deref(),
            metadata_original_title.as_deref(),
            metadata_year.or(row.parsed_year),
        ) else {
            continue;
        };
        page.local_videos.push(ManualVideoResource {
            file_id: row.file_id.clone(),
            file_name,
            display_path,
            parsed_title,
            parsed_year: row.parsed_year,
            size_bytes: row.size_bytes,
            match_state: state,
            metadata_title,
            metadata_original_title,
            metadata_year,
            tmdb_id: if bound { tmdb_id } else { None },
            kind,
            poster_key: if bound { poster_key } else { None },
            is_current: row.file_id == file.id,
            match_kind: match_kind.to_string(),
            relevance,
        });
    }
    page.local_videos.sort_by(|a, b| {
        b.relevance
            .partial_cmp(&a.relevance)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.file_name.to_lowercase().cmp(&b.file_name.to_lowercase()))
    });
    page.local_videos.truncate(40);

    // 2) 在线元数据资源搜索（TMDB / 免费公开源，由元数据端口按当前设置聚合）。
    if ports.metadata.status().configured {
        match ports.metadata.manual_search(&query).await {
            Ok(candidates) => {
                let mut ranked: Vec<(Candidate, &'static str, f64)> = candidates
                    .into_iter()
                    .map(|candidate| {
                        let (match_kind, relevance) = rank_metadata_candidate(&query, &candidate);
                        (candidate, match_kind, relevance)
                    })
                    .collect();
                ranked.sort_by(|a, b| {
                    b.2.partial_cmp(&a.2)
                        .unwrap_or(std::cmp::Ordering::Equal)
                        .then_with(|| {
                            b.0.popularity_prior
                                .partial_cmp(&a.0.popularity_prior)
                                .unwrap_or(std::cmp::Ordering::Equal)
                        })
                });
                ranked.truncate(18);
                let mut results: Vec<ManualMetadataResult> = Vec::with_capacity(ranked.len());
                let mut posters: Vec<Option<String>> = Vec::with_capacity(ranked.len());
                for (candidate, match_kind, relevance) in ranked {
                    let source = if (candidate.tmdb_id >> 51) != 0 {
                        "免费公开源"
                    } else {
                        "TMDB"
                    }
                    .to_string();
                    results.push(ManualMetadataResult {
                        tmdb_id: candidate.tmdb_id,
                        kind: candidate.kind,
                        title: candidate.title,
                        original_title: candidate.original_title,
                        year: candidate.year,
                        overview: candidate.overview,
                        poster_key: None,
                        source,
                        match_kind: match_kind.to_string(),
                        relevance,
                    });
                    posters.push(candidate.poster_path);
                }
                attach_posters(ports, &mut results, &posters).await;
                page.metadata = results;
            }
            Err(err) => {
                page.metadata_error = Some(err.to_string());
            }
        }
    }
    Ok(page)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candidate(id: i64, title: &str, original: Option<&str>) -> Candidate {
        Candidate {
            tmdb_id: id,
            kind: CandidateKind::Movie,
            title: title.into(),
            original_title: original.map(str::to_string),
            year: Some(2026),
            popularity_prior: 0.5,
            seasons: Vec::new(),
            poster_path: None,
            overview: None,
        }
    }

    #[test]
    fn video_ranking_matches_codes_prefix_numbers_and_fuzzy() {
        let exact = rank_video_text(
            "v2",
            "V2.2026.HC1080P.X265.mp4",
            r"E:\media\V2.2026.HC1080P.X265.mp4",
            "V2",
            Some("V2"),
            None,
            Some(2026),
        )
        .expect("v2 应精确匹配代号");
        assert_eq!(exact.0, "编号精准匹配");
        assert!(exact.1 >= 0.97);

        let v1 = rank_video_text("v1", "v1.mp4", r"E:\media\v1.mp4", "v1", None, None, None)
            .expect("v1 应命中");
        assert_eq!(v1.0, "编号精准匹配");

        let prefix = rank_video_text(
            "cli",
            "Clip_0042.mkv",
            r"E:\media\Clip_0042.mkv",
            "Clip 0042",
            None,
            None,
            None,
        )
        .expect("前缀应命中");
        assert_eq!(prefix.0, "前缀匹配");

        let number = rank_video_text(
            "0042",
            "Clip_0042.mkv",
            r"E:\media\Clip_0042.mkv",
            "Clip 0042",
            None,
            None,
            None,
        )
        .expect("编号应精确命中");
        assert_eq!(number.0, "编号精准匹配");

        let fuzzy = rank_video_text(
            "spider",
            "Spider.Man.Brand.New.Day.2026.1080p.mp4",
            r"E:\media\Spider.Man.Brand.New.Day.2026.1080p.mp4",
            "Spider Man Brand New Day",
            Some("蜘蛛侠：崭新之日"),
            Some("Spider-Man: Brand New Day"),
            Some(2026),
        )
        .expect("模糊/前缀应命中");
        assert!(matches!(fuzzy.0, "前缀匹配" | "模糊匹配"));

        assert!(rank_video_text(
            "zzzz-not-exist",
            "V2.2026.mp4",
            r"E:\media\V2.2026.mp4",
            "V2",
            None,
            None,
            Some(2026),
        )
        .is_none());
    }

    #[test]
    fn metadata_ranking_prefers_exact_code_prefix_and_id() {
        let v2 = candidate(969681, "V2", Some("V2"));
        assert_eq!(rank_metadata_candidate("v2", &v2).0, "精准匹配");

        let prefix = candidate(1, "蜘蛛侠：崭新之日", Some("Spider-Man: Brand New Day"));
        assert_eq!(rank_metadata_candidate("蜘蛛侠", &prefix).0, "前缀匹配");
        assert_eq!(
            rank_metadata_candidate("Spider-Man: Brand New Day", &prefix).0,
            "精准匹配"
        );
        assert_eq!(
            rank_metadata_candidate("27205", &candidate(27205, "盗梦空间", None)).0,
            "编号精准匹配"
        );
        assert_eq!(
            rank_metadata_candidate("incepton", &candidate(27205, "Inception", None)).0,
            "模糊匹配"
        );
    }
}
