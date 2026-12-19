//! AI Lab：策略闸门、字幕基线索引与派生数据删除。
//!
//! 1.0 的必做基线是“字幕/转录原文 → 分段 → CJK 双字 FTS5 检索”，不需要任何 ML 推理。

use crate::context::{JobContext, SharedPorts};
use crate::jobs::JobHandler;
use crate::ports::NewChunk;
use crate::records::*;
use async_trait::async_trait;
use luma_domain::error::{DomainError, DomainResult};
use luma_domain::policy::{evaluate, PolicyDecision, PolicyInput};
use luma_domain::subtitle::{chunk_cues, parse_cues};
use luma_domain::tokenizer::build_search_text;
use luma_ipc::AiStatus;

pub const SUBTITLE_MODEL_ID: &str = "subtitle-baseline";
pub const SUBTITLE_MODEL_HASH: &str = "none";
pub const SUBTITLE_PROMPT_VERSION: &str = "v1";

pub async fn policy_input(
    ports: &SharedPorts,
    playing: bool,
    fullscreen: bool,
    circuit_open: bool,
) -> DomainResult<PolicyInput> {
    let settings = ports.settings.get().await?;
    let sys = ports.system.snapshot(&ports.data_dir);
    Ok(PolicyInput {
        ai_enabled: settings.ai_enabled,
        playing,
        fullscreen,
        on_battery: sys.on_battery,
        charging: sys.charging,
        free_memory_ratio: sys.free_memory_ratio,
        free_disk_ratio: sys.free_disk_ratio,
        circuit_open,
    })
}

pub async fn status(
    ports: &SharedPorts,
    playing: bool,
    fullscreen: bool,
) -> DomainResult<AiStatus> {
    let input = policy_input(ports, playing, fullscreen, false).await?;
    let outcome = evaluate(&input);
    let (items, chunks) = ports.chunks.stats().await?;
    let queued = ports.jobs.count_queued("ai.subtitle_index").await?;
    let caps = ports.ai_runtime.capabilities().await.ok().flatten();
    Ok(AiStatus {
        enabled: input.ai_enabled,
        runtime_available: caps.is_some(),
        decision: outcome.decision,
        reason: outcome.reason,
        indexed_items: items,
        chunk_count: chunks,
        queued_jobs: queued,
        model_id: caps.map(|c| c.model_id),
    })
}

pub async fn enqueue(ports: &SharedPorts, item_id: &str) -> DomainResult<()> {
    ports
        .jobs
        .enqueue(JobSpec::new(
            "ai.subtitle_index",
            format!("ai:subtitle:{item_id}:{}", now_ms()),
            serde_json::json!({ "item_id": item_id }),
            -5,
        ))
        .await?;
    ports
        .events
        .publish("jobs_changed", serde_json::json!({ "itemId": item_id }));
    Ok(())
}

pub async fn delete(ports: &SharedPorts, item_id: &str) -> DomainResult<()> {
    ports.chunks.delete_item(item_id).await?;
    if ports.vector.available() {
        ports.vector.delete_item(item_id).await?;
    }
    ports.events.publish(
        "item_projection_changed",
        serde_json::json!({ "itemId": item_id }),
    );
    Ok(())
}

fn pick_track<'a>(tracks: &'a [SubtitleTrackRef], preferred: &str) -> Option<&'a SubtitleTrackRef> {
    if tracks.is_empty() {
        return None;
    }
    tracks
        .iter()
        .find(|t| {
            t.language
                .as_deref()
                .map(|l| l.eq_ignore_ascii_case(preferred) || l.starts_with(preferred))
                .unwrap_or(false)
        })
        .or_else(|| tracks.first())
}

/// 提取字幕并写入 transcript 片段，返回写入条数。
pub async fn index_item(ctx: &JobContext, item_id: &str) -> DomainResult<i64> {
    let files = ctx.ports.files.files_for_item(item_id).await?;
    let file = files
        .into_iter()
        .find(|f| f.missing_since.is_none())
        .ok_or(DomainError::MediaNotFound)?;
    let settings = ctx.ports.settings.get().await?;

    let tracks = ctx.ports.subtitles.list_embedded(&file.path).await?;
    let text = match pick_track(&tracks, &settings.subtitle_language) {
        Some(track) => {
            ctx.ports
                .subtitles
                .extract(&file.path, track.stream_index)
                .await?
        }
        None => {
            let root = ctx
                .ports
                .sources
                .get(&file.source_id)
                .await
                .map(|s| s.root_path)
                .unwrap_or_default();
            ctx.ports
                .subtitles
                .sidecar_text(&file.path, &root)
                .await?
                .unwrap_or_default()
        }
    };
    if text.trim().is_empty() {
        return Ok(0);
    }

    let cues = parse_cues(&text);
    let chunks = chunk_cues(&cues);
    if chunks.is_empty() {
        return Ok(0);
    }
    let new_chunks: Vec<NewChunk> = chunks
        .iter()
        .map(|c| {
            let summary: String = c.text.chars().take(60).collect();
            NewChunk {
                source_kind: "transcript".into(),
                start_ms: c.start_ms,
                end_ms: c.end_ms,
                text: c.text.clone(),
                summary,
                search_text: build_search_text(&c.text),
                model_id: SUBTITLE_MODEL_ID.into(),
                model_hash: SUBTITLE_MODEL_HASH.into(),
                prompt_version: SUBTITLE_PROMPT_VERSION.into(),
            }
        })
        .collect();

    ctx.ports
        .chunks
        .replace_chunks(
            item_id,
            &file.id,
            "transcript",
            SUBTITLE_MODEL_HASH,
            SUBTITLE_PROMPT_VERSION,
            &new_chunks,
        )
        .await
}

pub struct AiSubtitleHandler;

#[async_trait]
impl JobHandler for AiSubtitleHandler {
    fn kind(&self) -> &'static str {
        "ai.subtitle_index"
    }

    async fn handle(&self, ctx: &JobContext, job: &JobRecord) -> DomainResult<()> {
        let payload: ItemJobPayload = serde_json::from_str(&job.payload_json)
            .map_err(|_| DomainError::Invalid("任务参数无法解析".into()))?;
        let settings = ctx.ports.settings.get().await?;
        if !settings.ai_enabled {
            return Err(DomainError::AiPolicyBlocked("ai disabled".into()));
        }
        let playing = ctx.ports.player.active_session().is_some();
        let input = policy_input(&ctx.ports, playing, false, false).await?;
        let outcome = evaluate(&input);
        if outcome.decision != PolicyDecision::Run {
            // 策略暂停时延后重试，而不是把任务标记为永久失败。
            return Err(DomainError::Unavailable(format!(
                "policy:{}",
                outcome.reason
            )));
        }
        let written = index_item(ctx, &payload.item_id).await?;
        ctx.ports.diagnostics.incr("ai_chunks_written");
        ctx.ports.events.publish(
            "item_projection_changed",
            serde_json::json!({ "itemId": payload.item_id, "chunks": written }),
        );
        Ok(())
    }
}
