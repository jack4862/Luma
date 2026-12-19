//! 任务处理器：扫描、解析、探测、匹配、图片。

use crate::context::JobContext;
use crate::jobs::JobHandler;
use crate::ports::NewChunk;
use crate::records::*;
use async_trait::async_trait;
use luma_domain::error::{DomainError, DomainResult};
use luma_domain::parser::parse_file_name;
use luma_domain::scoring::{decide, CandidateKind, MatchState};
use luma_domain::tokenizer::build_search_text;
use luma_ipc::{JobProgress, OnlineState};
use std::sync::atomic::Ordering;
use std::sync::Arc;

pub fn path_parts(path: &str) -> (String, Option<String>, Option<String>) {
    let p = std::path::Path::new(path);
    let name = p
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let parent = p
        .parent()
        .and_then(|d| d.file_name())
        .map(|s| s.to_string_lossy().to_string());
    let grandparent = p
        .parent()
        .and_then(|d| d.parent())
        .and_then(|d| d.file_name())
        .map(|s| s.to_string_lossy().to_string());
    (name, parent, grandparent)
}

fn payload_of<T: serde::de::DeserializeOwned>(job: &JobRecord) -> DomainResult<T> {
    serde_json::from_str(&job.payload_json)
        .map_err(|_| DomainError::Invalid("任务参数无法解析".into()))
}

pub struct ScanWalkHandler;

#[async_trait]
impl JobHandler for ScanWalkHandler {
    fn kind(&self) -> &'static str {
        "scan.walk"
    }

    async fn handle(&self, ctx: &JobContext, job: &JobRecord) -> DomainResult<()> {
        let payload: ScanRequestPayload = payload_of(job)?;
        let source = ctx.ports.sources.get(&payload.source_id).await?;
        let settings = ctx.ports.settings.get().await?;
        let cancel = ctx.cancels.flag(&job.id);

        let progress = {
            let events = ctx.ports.events.clone();
            let job_id = job.id.clone();
            Arc::new(move |n: i64| {
                events.progress(
                    &job_id,
                    &JobProgress {
                        job_id: job_id.clone(),
                        kind: "scan.walk".into(),
                        phase: "walking".into(),
                        processed: n,
                        total: None,
                        message: None,
                        terminal: false,
                        state: "leased".into(),
                    },
                );
            })
        };

        let outcome = async {
            let files = ctx
                .ports
                .fs
                .collect(
                    &source.root_path,
                    &settings.scan_ignore_extensions,
                    cancel.clone(),
                    progress,
                )
                .await?;
            let total = files.len() as i64;
            let mut added = 0i64;
            let mut updated = 0i64;
            let mut processed = 0i64;
            for batch in files.chunks(500) {
                if cancel.load(Ordering::SeqCst) {
                    return Ok::<(i64, i64, i64, bool), DomainError>((added, updated, 0, true));
                }
                let (a, u) = ctx
                    .ports
                    .files
                    .upsert_seen(&source.id, &payload.scan_id, batch)
                    .await?;
                added += a;
                updated += u;
                processed += batch.len() as i64;
                ctx.ports.events.progress(
                    &job.id,
                    &JobProgress {
                        job_id: job.id.clone(),
                        kind: "scan.walk".into(),
                        phase: "reconciling".into(),
                        processed,
                        total: Some(total),
                        message: None,
                        terminal: false,
                        state: "leased".into(),
                    },
                );
            }
            let missing = ctx
                .ports
                .files
                .mark_missing(&source.id, &payload.scan_id, settings.offline_grace_hours)
                .await?;
            Ok((added, updated, missing, false))
        }
        .await;

        match outcome {
            Ok((added, updated, missing, cancelled)) => {
                let state = if cancelled { "cancelled" } else { "done" };
                ctx.ports
                    .files
                    .finish_scan(&payload.scan_id, state, added, updated, missing, None)
                    .await?;
                if !cancelled {
                    ctx.ports
                        .sources
                        .set_online(&source.id, OnlineState::Online)
                        .await?;
                    ctx.ports.events.publish(
                        "item_projection_changed",
                        serde_json::json!({ "sourceId": source.id, "scanId": payload.scan_id }),
                    );
                }
                Ok(())
            }
            Err(err) => {
                if matches!(err, DomainError::MediaNotFound) {
                    let _ = ctx
                        .ports
                        .sources
                        .set_online(&source.id, OnlineState::Offline)
                        .await;
                }
                let _ = ctx
                    .ports
                    .files
                    .finish_scan(
                        &payload.scan_id,
                        "failed",
                        0,
                        0,
                        0,
                        Some(err.code().as_str()),
                    )
                    .await;
                Err(err)
            }
        }
    }
}

pub struct ParseHandler;

#[async_trait]
impl JobHandler for ParseHandler {
    fn kind(&self) -> &'static str {
        "file.parse"
    }

    async fn handle(&self, ctx: &JobContext, job: &JobRecord) -> DomainResult<()> {
        let payload: FileJobPayload = payload_of(job)?;
        let file = ctx.ports.files.get(&payload.file_id).await?;
        if file.missing_since.is_some() {
            return Ok(());
        }
        let (name, parent, grandparent) = path_parts(&file.path);
        let parsed = parse_file_name(&name, parent.as_deref(), grandparent.as_deref());
        let state = if parsed.confidence_x1000 >= 600 {
            "parsed"
        } else {
            "ambiguous"
        };
        ctx.ports
            .files
            .set_parse_result(&file.id, &parsed, state)
            .await?;
        ctx.ports
            .items
            .ensure_placeholder(&file.id, &parsed)
            .await?;

        if ctx.ports.metadata.status().configured {
            ctx.ports
                .jobs
                .enqueue(JobSpec::new(
                    "item.match",
                    format!("match:{}:{}", file.id, parsed.parser_version),
                    serde_json::json!({ "file_id": file.id }),
                    0,
                ))
                .await?;
        }
        ctx.ports.events.publish(
            "item_projection_changed",
            serde_json::json!({ "fileId": file.id }),
        );
        Ok(())
    }
}

pub struct ProbeHandler;

#[async_trait]
impl JobHandler for ProbeHandler {
    fn kind(&self) -> &'static str {
        "file.probe"
    }

    async fn handle(&self, ctx: &JobContext, job: &JobRecord) -> DomainResult<()> {
        let payload: FileJobPayload = payload_of(job)?;
        let file = ctx.ports.files.get(&payload.file_id).await?;
        if file.missing_since.is_some() {
            return Ok(());
        }
        match ctx.ports.prober.probe(&file.path).await {
            Ok(info) => {
                ctx.ports.files.set_probe_result(&file.id, &info).await?;
                Ok(())
            }
            Err(err) => {
                let _ = ctx
                    .ports
                    .files
                    .set_probe_failed(&file.id, err.code().as_str())
                    .await;
                Err(DomainError::MediaUnsupported(err.to_string()))
            }
        }
    }
}

pub struct MatchHandler;

#[async_trait]
impl JobHandler for MatchHandler {
    fn kind(&self) -> &'static str {
        "item.match"
    }

    async fn handle(&self, ctx: &JobContext, job: &JobRecord) -> DomainResult<()> {
        let payload: FileJobPayload = payload_of(job)?;
        let file = ctx.ports.files.get(&payload.file_id).await?;
        if !ctx.ports.items.needs_match(&file.id).await? {
            return Ok(());
        }
        let title = file
            .parsed_title
            .clone()
            .ok_or_else(|| DomainError::Invalid("缺少解析标题".into()))?;
        let is_series = file.parsed_season.is_some() || file.parsed_episode.is_some();
        let kind = if is_series {
            CandidateKind::Series
        } else {
            CandidateKind::Movie
        };

        let candidates = ctx
            .ports
            .metadata
            .search(&title, file.parsed_year, kind)
            .await?;
        let parsed = luma_domain::parser::ParsedName {
            title: title.clone(),
            normalized_title: luma_domain::parser::normalize_for_match(&title),
            year: file.parsed_year,
            season: file.parsed_season,
            episode: file.parsed_episode,
            episode_end: None,
            is_series,
            confidence_x1000: 800,
            evidence: vec![],
            parser_version: luma_domain::parser::PARSER_VERSION,
        };
        let decision = decide(&parsed, &candidates);
        let Some(item_id) = ctx.ports.items.item_for_file(&file.id).await? else {
            return Ok(());
        };

        match decision.state {
            MatchState::Auto => {
                let Some(best) = decision.best else {
                    return Ok(());
                };
                let details = ctx
                    .ports
                    .metadata
                    .details(best.candidate.tmdb_id, kind)
                    .await?;
                // 绑定可能复用占位条目，也可能新建条目并删除旧占位：后续写入必须以返回的目标条目为准。
                let target_item_id = ctx
                    .ports
                    .items
                    .apply_match(&MatchApply {
                        file_id: file.id.clone(),
                        tmdb_id: best.candidate.tmdb_id,
                        kind,
                        title: best.candidate.title.clone(),
                        original_title: best.candidate.original_title.clone(),
                        year: best.candidate.year,
                        season: file.parsed_season,
                        episode: file.parsed_episode,
                        match_state: Some(MatchState::Auto),
                        match_score: Some(best.score.total),
                        details: details.clone(),
                        manual: false,
                    })
                    .await?;
                if let Some(details) = details {
                    write_metadata_chunk(&ctx.ports, &file.id, &target_item_id, &details).await?;
                }
                ctx.ports.events.publish(
                    "item_projection_changed",
                    serde_json::json!({ "itemId": target_item_id, "fileId": file.id, "refresh": true }),
                );
            }
            MatchState::Review => {
                ctx.ports
                    .items
                    .mark_review(
                        &item_id,
                        decision.best.as_ref().map(|b| b.score.total),
                        Some(&decision.reason),
                    )
                    .await?;
                // 匹配结果（待确认）同样需要让列表/详情立即刷新，而不是等用户手动点“有新内容”。
                ctx.ports.events.publish(
                    "item_projection_changed",
                    serde_json::json!({ "itemId": item_id, "fileId": file.id, "refresh": true }),
                );
            }
            MatchState::Unmatched | MatchState::Manual => {}
        }
        Ok(())
    }
}

/// 把 TMDB 标题与简介写入 metadata 片段，保证没有字幕时也能按片名/简介检索。
pub async fn write_metadata_chunk(
    ports: &crate::context::SharedPorts,
    file_id: &str,
    item_id: &str,
    details: &MetadataDetails,
) -> DomainResult<()> {
    let mut text = details.title.clone();
    if let Some(original) = &details.original_title {
        if original != &details.title {
            text.push(' ');
            text.push_str(original);
        }
    }
    if let Some(overview) = &details.overview {
        text.push(' ');
        text.push_str(overview);
    }
    if let Some(date) = &details.release_date {
        text.push(' ');
        text.push_str(date);
    }
    let search_text = build_search_text(&text);
    let chunks = vec![NewChunk {
        source_kind: "metadata".into(),
        start_ms: 0,
        end_ms: 0,
        text: text.clone(),
        summary: details.title.clone(),
        search_text,
        model_id: "tmdb-metadata".into(),
        model_hash: "none".into(),
        prompt_version: "v1".into(),
    }];
    ports
        .chunks
        .replace_chunks(item_id, file_id, "metadata", "none", "v1", &chunks)
        .await?;
    Ok(())
}

pub struct ImageHandler;

#[async_trait]
impl JobHandler for ImageHandler {
    fn kind(&self) -> &'static str {
        "image.fetch"
    }

    async fn handle(&self, ctx: &JobContext, job: &JobRecord) -> DomainResult<()> {
        let payload: ImageJobPayload = payload_of(job)?;
        match ctx
            .ports
            .images
            .request(&payload.tmdb_path, &payload.size)
            .await?
        {
            ImageState::Ready { .. } => Ok(()),
            ImageState::Pending => Err(DomainError::Unavailable("图片下载未完成".into())),
            ImageState::Failed => Err(DomainError::NotFound("图片不存在".into())),
        }
    }
}
