//! 媒体库、来源与扫描入口。

use crate::context::SharedPorts;
use crate::records::{now_ms, JobSpec};
use luma_domain::error::{DomainError, DomainResult};
use luma_ipc::{LibraryQuery, MediaCardPage, MediaDetail, OnlineState, ScanReceipt, SourceSummary};

pub async fn query(ports: &SharedPorts, q: &LibraryQuery) -> DomainResult<MediaCardPage> {
    ports.library.query(q).await
}

pub async fn continue_watching(ports: &SharedPorts, limit: i64) -> DomainResult<MediaCardPage> {
    let items = ports.library.continue_watching(limit.clamp(1, 50)).await?;
    Ok(MediaCardPage {
        items,
        next_cursor: None,
    })
}

pub async fn detail(ports: &SharedPorts, item_id: &str) -> DomainResult<MediaDetail> {
    ports.library.detail(item_id).await
}

pub async fn list_sources(ports: &SharedPorts) -> DomainResult<Vec<SourceSummary>> {
    ports.sources.list().await
}

pub async fn add_source(ports: &SharedPorts, root_path: &str) -> DomainResult<SourceSummary> {
    let canonical = ports.fs.canonical(root_path)?;
    if !ports.fs.exists(&canonical) {
        return Err(DomainError::MediaNotFound);
    }
    let label = std::path::Path::new(&canonical)
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| canonical.clone());
    ports.sources.add(&canonical, &label).await
}

pub async fn remove_source(ports: &SharedPorts, id: &str) -> DomainResult<()> {
    ports.sources.remove(id).await?;
    ports.events.publish(
        "item_projection_changed",
        serde_json::json!({ "sourceId": id }),
    );
    Ok(())
}

pub async fn start_scan(ports: &SharedPorts, source_id: &str) -> DomainResult<ScanReceipt> {
    let source = ports.sources.get(source_id).await?;
    if source.online_state == OnlineState::Offline && !ports.fs.exists(&source.root_path) {
        return Err(DomainError::MediaNotFound);
    }
    let scan_id = ports.files.create_scan(source_id, "incremental").await?;
    let spec = JobSpec::new(
        "scan.walk",
        format!("scan:{scan_id}"),
        serde_json::json!({ "source_id": source_id, "scan_id": scan_id, "mode": "incremental" }),
        10,
    );
    let job_id = ports
        .jobs
        .enqueue(spec)
        .await?
        .ok_or_else(|| DomainError::Conflict("扫描已在队列中".into()))?;
    ports.events.publish(
        "jobs_changed",
        serde_json::json!({ "scanId": scan_id, "jobId": job_id }),
    );
    // 增量扫描不会重新解析已有文件；已有未识别作品在这里主动补一轮匹配。
    rematch_unmatched(ports).await?;
    Ok(ScanReceipt {
        job_id,
        scan_id,
        accepted: true,
    })
}

/// 为仍未识别（未绑定或待确认）的作品文件重新入队 `item.match`。
///
/// 在线元数据未启用或无可用数据源时直接返回 0；保存/切换元数据设置、扫描与界面手动重试共用，
/// 返回本次新入队的任务数。
pub async fn rematch_unmatched(ports: &SharedPorts) -> DomainResult<u32> {
    if !ports.metadata.status().configured {
        return Ok(0);
    }
    let files = ports.items.files_needing_match().await?;
    if files.is_empty() {
        return Ok(0);
    }
    let stamp = now_ms();
    let mut count = 0u32;
    for file_id in files {
        let key = format!("rematch:{file_id}:{stamp}");
        let enqueued = ports
            .jobs
            .enqueue(JobSpec::new(
                "item.match",
                key,
                serde_json::json!({ "file_id": file_id }),
                0,
            ))
            .await?;
        if enqueued.is_some() {
            count += 1;
        }
    }
    if count > 0 {
        ports.events.publish(
            "jobs_changed",
            serde_json::json!({ "kind": "item.match", "count": count }),
        );
    }
    Ok(count)
}

pub async fn cancel_scan(ports: &SharedPorts, scan_id: &str) -> DomainResult<()> {
    let key = format!("scan:{scan_id}");
    if let Some(job) = ports.jobs.find_by_key(&key).await? {
        ports.jobs.cancel(&job.id, now_ms()).await?;
    }
    ports
        .events
        .publish("jobs_changed", serde_json::json!({ "scanId": scan_id }));
    Ok(())
}
