//! 任务分发与 outbox relay。
//!
//! - claim 只用一条 `UPDATE ... RETURNING` 语句，单写者连接下自带原子性；
//! - 租约由续租任务维护，进程退出会让租约过期并被下一次 claim 回收；
//! - 失败按可重试性与次数决定退避或终止；最终失败保留 `last_error_kind`。

use crate::context::{CancelRegistry, JobContext, SharedPorts};
use crate::records::*;
use async_trait::async_trait;
use luma_domain::error::{DomainError, DomainResult};
use luma_ipc::JobProgress;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

pub const LEASE_MS: i64 = 60_000;
pub const RENEW_EVERY_MS: u64 = 15_000;
/// 策略延后（如 AI 在播放/低内存期间暂停）的再次检查间隔。
pub const DEFER_RETRY_MS: i64 = 15_000;

fn policy_deferral_reason(err: &DomainError) -> Option<String> {
    match err {
        DomainError::Unavailable(message) => message
            .strip_prefix("policy:")
            .map(|reason| reason.to_string()),
        _ => None,
    }
}

fn policy_reason_label(reason: &str) -> &'static str {
    match reason {
        "low_memory" => "可用内存不足",
        "low_disk" => "可用磁盘空间不足",
        "playing" => "正在播放",
        "fullscreen" => "正在全屏播放",
        "on_battery" => "使用电池供电",
        "circuit_open" => "运行时暂时熔断",
        _ => "策略暂停",
    }
}

#[async_trait]
pub trait JobHandler: Send + Sync {
    fn kind(&self) -> &'static str;
    async fn handle(&self, ctx: &JobContext, job: &JobRecord) -> DomainResult<()>;
}

pub fn backoff_ms(attempt: i64) -> i64 {
    let exp = (attempt.max(1) - 1).min(10) as u32;
    let base = 30_000i64.saturating_mul(2i64.pow(exp)).min(30 * 60_000);
    let jitter = (now_ms() % 1000).abs();
    base + jitter
}

pub struct JobDispatcher {
    ctx: JobContext,
    handlers: HashMap<String, Arc<dyn JobHandler>>,
    kinds: Vec<String>,
    shutdown: Arc<AtomicBool>,
    poll_ms: u64,
    ticks: std::sync::atomic::AtomicU64,
}

impl JobDispatcher {
    pub fn new(ports: SharedPorts, handlers: Vec<Arc<dyn JobHandler>>) -> Self {
        let mut map = HashMap::new();
        for h in handlers {
            map.insert(h.kind().to_string(), h);
        }
        let kinds = map.keys().cloned().collect();
        Self {
            ctx: JobContext::new(ports),
            handlers: map,
            kinds,
            shutdown: Arc::new(AtomicBool::new(false)),
            poll_ms: 500,
            ticks: std::sync::atomic::AtomicU64::new(0),
        }
    }

    pub fn cancels(&self) -> CancelRegistry {
        self.ctx.cancels.clone()
    }

    pub fn shutdown_flag(&self) -> Arc<AtomicBool> {
        self.shutdown.clone()
    }

    pub fn shutdown(&self) {
        self.shutdown.store(true, Ordering::SeqCst);
    }

    /// 领取并执行一个任务；没有可领取的任务时返回 Ok(false)。
    pub async fn tick(&self) -> DomainResult<bool> {
        let now = now_ms();
        self.ticks.fetch_add(1, Ordering::Relaxed);
        if self.ticks.load(Ordering::Relaxed).is_multiple_of(30) {
            if let Ok(n) = self.ctx.ports.jobs.requeue_expired(now).await {
                if n > 0 {
                    tracing::warn!(count = n, "reclaimed expired job leases");
                }
            }
        }
        let Some(job) = self
            .ctx
            .ports
            .jobs
            .claim(&self.kinds, now, LEASE_MS)
            .await?
        else {
            return Ok(false);
        };
        self.run_job(job).await;
        Ok(true)
    }

    async fn run_job(&self, job: JobRecord) {
        let Some(handler) = self.handlers.get(&job.kind).cloned() else {
            let _ = self
                .ctx
                .ports
                .jobs
                .fail(
                    &job.id,
                    now_ms(),
                    "UNKNOWN_KIND",
                    "未知任务类型",
                    None,
                    true,
                )
                .await;
            return;
        };

        // 续租任务
        let ports = self.ctx.ports.clone();
        let job_id = job.id.clone();
        let stop_renew = Arc::new(AtomicBool::new(false));
        let stop_renew_clone = stop_renew.clone();
        let renew = tokio::spawn(async move {
            while !stop_renew_clone.load(Ordering::SeqCst) {
                tokio::time::sleep(Duration::from_millis(RENEW_EVERY_MS)).await;
                if stop_renew_clone.load(Ordering::SeqCst) {
                    break;
                }
                if ports.jobs.renew(&job_id, now_ms(), LEASE_MS).await.is_err() {
                    break;
                }
            }
        });

        let cancel_flag = self.ctx.cancels.flag(&job.id);
        cancel_flag.store(false, Ordering::SeqCst);
        self.ctx.ports.diagnostics.incr("jobs_started");
        let result = handler.handle(&self.ctx, &job).await;
        stop_renew.store(true, Ordering::SeqCst);
        renew.abort();

        let cancelled = cancel_flag.load(Ordering::SeqCst);
        self.ctx.cancels.clear(&job.id);
        let now = now_ms();

        match result {
            Ok(()) => {
                if cancelled {
                    let _ = self.ctx.ports.jobs.cancel(&job.id, now).await;
                } else {
                    let _ = self.ctx.ports.jobs.complete(&job.id, now).await;
                }
                self.ctx.ports.diagnostics.incr("jobs_done");
                self.publish_terminal(&job, "done", None);
            }
            Err(err) if policy_deferral_reason(&err).is_some() => {
                let reason = policy_deferral_reason(&err).unwrap_or_default();
                let message = format!("已延后：{}，稍后自动重试", policy_reason_label(&reason));
                let next_at = now + DEFER_RETRY_MS;
                let _ = self
                    .ctx
                    .ports
                    .jobs
                    .defer(&job.id, now, next_at, "DEFERRED", &message)
                    .await;
                self.ctx.ports.diagnostics.incr("jobs_deferred");
                tracing::info!(job_id = %job.id, kind = %job.kind, reason = %reason, "job deferred by policy");
                self.publish_terminal(&job, "queued", Some(message));
            }
            Err(err) => {
                let retryable = err.retryable();
                let attempt = job.attempts + 1;
                let terminal = !retryable || attempt >= job.max_attempts;
                let next_at = if terminal {
                    None
                } else {
                    Some(now + backoff_ms(attempt))
                };
                let kind = err.code().as_str();
                if terminal {
                    tracing::error!(job_id = %job.id, kind = %job.kind, error = %err, "job failed permanently");
                } else {
                    tracing::warn!(job_id = %job.id, kind = %job.kind, attempt, error = %err, "job failed, will retry");
                }
                let _ = self
                    .ctx
                    .ports
                    .jobs
                    .fail(&job.id, now, kind, &err.user_message(), next_at, terminal)
                    .await;
                self.ctx.ports.diagnostics.incr("jobs_failed");
                self.publish_terminal(
                    &job,
                    if terminal { "failed" } else { "queued" },
                    Some(err.user_message()),
                );
            }
        }
        self.ctx
            .ports
            .events
            .publish("jobs_changed", serde_json::json!({ "jobId": job.id }));
    }

    fn publish_terminal(&self, job: &JobRecord, state: &str, message: Option<String>) {
        self.ctx.ports.events.progress(
            &job.id,
            &JobProgress {
                job_id: job.id.clone(),
                kind: job.kind.clone(),
                phase: "finished".into(),
                processed: 0,
                total: None,
                message,
                terminal: true,
                state: state.into(),
            },
        );
    }

    pub fn spawn(self: Arc<Self>) -> tokio::task::JoinHandle<()> {
        tokio::spawn(async move {
            while !self.shutdown.load(Ordering::SeqCst) {
                match self.tick().await {
                    Ok(true) => continue,
                    Ok(false) => tokio::time::sleep(Duration::from_millis(self.poll_ms)).await,
                    Err(err) => {
                        tracing::error!(error = %err, "job dispatcher tick failed");
                        tokio::time::sleep(Duration::from_secs(2)).await;
                    }
                }
            }
        })
    }
}

/// Outbox relay：把已提交的业务事件翻译成下游任务。
pub struct OutboxRelay {
    ports: SharedPorts,
    shutdown: Arc<AtomicBool>,
}

impl OutboxRelay {
    pub fn new(ports: SharedPorts) -> Self {
        Self {
            ports,
            shutdown: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn shutdown(&self) {
        self.shutdown.store(true, Ordering::SeqCst);
    }

    pub async fn tick(&self) -> DomainResult<usize> {
        let now = now_ms();
        let records = self.ports.outbox.claim(now, 200).await?;
        if records.is_empty() {
            return Ok(0);
        }
        let mut published: Vec<String> = Vec::new();
        for rec in &records {
            match self.translate(rec).await {
                Ok(()) => published.push(rec.id.clone()),
                Err(err) => {
                    let next = now + backoff_ms(rec.attempts + 1);
                    let _ = self
                        .ports
                        .outbox
                        .mark_failed(&rec.id, now, next, &err.to_string())
                        .await;
                }
            }
        }
        if !published.is_empty() {
            self.ports.outbox.mark_published(&published, now).await?;
        }
        Ok(records.len())
    }

    async fn translate(&self, rec: &OutboxRecord) -> DomainResult<()> {
        let payload: serde_json::Value = serde_json::from_str(&rec.payload_json)
            .map_err(|_| DomainError::Invalid("outbox payload".into()))?;
        match rec.event_type.as_str() {
            "file.discovered" | "file.changed" => {
                let file_id = payload
                    .get("file_id")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| DomainError::Invalid("file_id".into()))?;
                let size = payload
                    .get("size_bytes")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(0);
                let mtime = payload
                    .get("mtime_ns")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(0);
                self.ports
                    .jobs
                    .enqueue(JobSpec::new(
                        "file.parse",
                        format!("parse:{file_id}:{size}:{mtime}"),
                        serde_json::json!({ "file_id": file_id }),
                        5,
                    ))
                    .await?;
                self.ports
                    .jobs
                    .enqueue(JobSpec::new(
                        "file.probe",
                        format!("probe:{file_id}:{size}:{mtime}"),
                        serde_json::json!({ "file_id": file_id }),
                        3,
                    ))
                    .await?;
            }
            "item.matched" => {
                let item_id = payload
                    .get("item_id")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| DomainError::Invalid("item_id".into()))?;
                // 图片下载优先级低于匹配（0）高于 AI（-5）：扫描后的匹配先完成，慢速图片不阻塞后续条目的匹配。
                if let Some(poster) = payload.get("poster_path").and_then(|v| v.as_str()) {
                    self.ports
                        .jobs
                        .enqueue(JobSpec::new(
                            "image.fetch",
                            format!("image:{poster}:w500"),
                            serde_json::json!({ "tmdb_path": poster, "size": "w500" }),
                            -1,
                        ))
                        .await?;
                }
                if let Some(backdrop) = payload.get("backdrop_path").and_then(|v| v.as_str()) {
                    self.ports
                        .jobs
                        .enqueue(JobSpec::new(
                            "image.fetch",
                            format!("image:{backdrop}:w1280"),
                            serde_json::json!({ "tmdb_path": backdrop, "size": "w1280" }),
                            -1,
                        ))
                        .await?;
                }
                let settings = self.ports.settings.get().await?;
                if settings.ai_enabled {
                    self.ports
                        .jobs
                        .enqueue(JobSpec::new(
                            "ai.subtitle_index",
                            format!("ai:subtitle:{item_id}:v1"),
                            serde_json::json!({ "item_id": item_id }),
                            -5,
                        ))
                        .await?;
                }
            }
            "scan.completed" => {
                self.ports.events.publish(
                    "item_projection_changed",
                    serde_json::json!({ "scanId": rec.aggregate_id }),
                );
            }
            _ => {}
        }
        Ok(())
    }

    pub fn spawn(self: Arc<Self>) -> tokio::task::JoinHandle<()> {
        tokio::spawn(async move {
            while !self.shutdown.load(Ordering::SeqCst) {
                match self.tick().await {
                    Ok(0) => tokio::time::sleep(Duration::from_millis(400)).await,
                    Ok(_) => continue,
                    Err(err) => {
                        tracing::error!(error = %err, "outbox relay tick failed");
                        tokio::time::sleep(Duration::from_secs(2)).await;
                    }
                }
            }
        })
    }
}
