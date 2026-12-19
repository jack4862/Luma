//! G1/G2 集成测试：任务队列的幂等、退避、终止、取消、租约回收与 outbox relay 重试。

mod common;

use async_trait::async_trait;
use common::*;
use luma_application::context::JobContext;
use luma_application::jobs::JobHandler;
use luma_application::records::{now_ms, JobRecord, JobSpec, JobState};
use luma_domain::error::{DomainError, DomainResult};
use sqlx::Row;
use std::sync::Arc;
use std::time::Duration;

struct AlwaysOk;

#[async_trait]
impl JobHandler for AlwaysOk {
    fn kind(&self) -> &'static str {
        "test.ok"
    }
    async fn handle(&self, _ctx: &JobContext, _job: &JobRecord) -> DomainResult<()> {
        Ok(())
    }
}

struct FailRetryable;

#[async_trait]
impl JobHandler for FailRetryable {
    fn kind(&self) -> &'static str {
        "test.fail_retryable"
    }
    async fn handle(&self, _ctx: &JobContext, _job: &JobRecord) -> DomainResult<()> {
        Err(DomainError::Unavailable("fake".into()))
    }
}

struct FailTerminal;

#[async_trait]
impl JobHandler for FailTerminal {
    fn kind(&self) -> &'static str {
        "test.fail_terminal"
    }
    async fn handle(&self, _ctx: &JobContext, _job: &JobRecord) -> DomainResult<()> {
        Err(DomainError::Invalid("fake".into()))
    }
}

struct Slow;

#[async_trait]
impl JobHandler for Slow {
    fn kind(&self) -> &'static str {
        "test.slow"
    }
    async fn handle(&self, ctx: &JobContext, job: &JobRecord) -> DomainResult<()> {
        for _ in 0..500 {
            if ctx.cancels.is_cancelled(&job.id) {
                return Ok(());
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        Ok(())
    }
}

fn handlers() -> Vec<Arc<dyn JobHandler>> {
    vec![
        Arc::new(AlwaysOk),
        Arc::new(FailRetryable),
        Arc::new(FailTerminal),
        Arc::new(Slow),
    ]
}

fn spec(kind: &str, key: &str) -> JobSpec {
    JobSpec::new(kind, key, serde_json::json!({ "k": key }), 0)
}

#[tokio::test]
async fn 幂等键保证同一任务只入队一次() {
    let h = Harness::with_extra_handlers(handlers()).await;
    let first = h
        .ports
        .jobs
        .enqueue(spec("test.ok", "same-key"))
        .await
        .unwrap();
    let second = h
        .ports
        .jobs
        .enqueue(spec("test.ok", "same-key"))
        .await
        .unwrap();
    assert!(first.is_some());
    assert!(second.is_none(), "重复的幂等键不应再次入队");
    assert_eq!(h.ports.jobs.count_queued("test.ok").await.unwrap(), 1);
    assert!(h
        .ports
        .jobs
        .find_by_key("same-key")
        .await
        .unwrap()
        .is_some());
}

#[tokio::test]
async fn 可重试失败进入退避队列而不是永久失败() {
    let h = Harness::with_extra_handlers(handlers()).await;
    let id = h
        .ports
        .jobs
        .enqueue(spec("test.fail_retryable", "retry-1"))
        .await
        .unwrap()
        .unwrap();

    assert!(h.dispatcher.tick().await.unwrap());
    let job = h.ports.jobs.get(&id).await.unwrap();
    assert_eq!(job.state, JobState::Queued);
    assert_eq!(job.attempts, 1);
    assert_eq!(job.last_error_kind.as_deref(), Some("UNAVAILABLE"));
    assert!(job.available_at > now_ms(), "应按退避延后执行");
    assert_eq!(h.counter("jobs_failed").await, 1);

    // 退避窗口内不会被再次领取。
    assert!(!h.dispatcher.tick().await.unwrap());
}

#[tokio::test]
async fn 不可重试失败直接终止且允许手动重试() {
    let h = Harness::with_extra_handlers(handlers()).await;
    let id = h
        .ports
        .jobs
        .enqueue(spec("test.fail_terminal", "terminal-1"))
        .await
        .unwrap()
        .unwrap();

    assert!(h.dispatcher.tick().await.unwrap());
    let failed = h.ports.jobs.get(&id).await.unwrap();
    assert_eq!(failed.state, JobState::Failed);
    assert_eq!(failed.last_error_kind.as_deref(), Some("INVALID_ARGUMENT"));

    h.ports.jobs.retry(&id, now_ms()).await.unwrap();
    let requeued = h.ports.jobs.get(&id).await.unwrap();
    assert_eq!(requeued.state, JobState::Queued);
    assert_eq!(requeued.attempts, 0);
    assert!(requeued.last_error_kind.is_none());

    assert!(h.dispatcher.tick().await.unwrap());
    assert_eq!(h.ports.jobs.get(&id).await.unwrap().state, JobState::Failed);
}

#[tokio::test]
async fn 只有失败或取消的任务可以重试() {
    let h = Harness::with_extra_handlers(handlers()).await;
    let id = h
        .ports
        .jobs
        .enqueue(spec("test.ok", "not-retryable"))
        .await
        .unwrap()
        .unwrap();
    let err = h.ports.jobs.retry(&id, now_ms()).await.unwrap_err();
    assert_eq!(err.code().as_str(), "JOB_NOT_RETRYABLE");
}

#[tokio::test]
async fn 排队中的任务可取消且不会被领取() {
    let h = Harness::with_extra_handlers(handlers()).await;
    let id = h
        .ports
        .jobs
        .enqueue(spec("test.ok", "cancel-queued"))
        .await
        .unwrap()
        .unwrap();

    h.ports.jobs.cancel(&id, now_ms()).await.unwrap();
    assert_eq!(
        h.ports.jobs.get(&id).await.unwrap().state,
        JobState::Cancelled
    );
    assert!(!h.dispatcher.tick().await.unwrap(), "已取消任务不应被领取");
    assert_eq!(
        h.ports.jobs.get(&id).await.unwrap().state,
        JobState::Cancelled
    );
}

#[tokio::test]
async fn 运行中的任务被取消后落为已取消() {
    let h = Harness::with_extra_handlers(handlers()).await;
    let id = h
        .ports
        .jobs
        .enqueue(spec("test.slow", "cancel-running"))
        .await
        .unwrap()
        .unwrap();

    let dispatcher = h.dispatcher.clone();
    let tick = tokio::spawn(async move { dispatcher.tick().await.unwrap() });

    // 等任务进入 leased 再取消，避免与调度器的取消标志复位竞争。
    let mut leased = false;
    for _ in 0..200 {
        if h.ports.jobs.get(&id).await.unwrap().state == JobState::Leased {
            leased = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(leased, "任务应进入 leased 状态");
    h.dispatcher.cancels().cancel(&id);

    assert!(tick.await.unwrap(), "调度器应处理了这条任务");
    assert_eq!(
        h.ports.jobs.get(&id).await.unwrap().state,
        JobState::Cancelled
    );
}

#[tokio::test]
async fn 过期租约被回收后任务重新执行() {
    let h = Harness::with_extra_handlers(handlers()).await;
    let id = h
        .ports
        .jobs
        .enqueue(spec("test.ok", "lease-expired"))
        .await
        .unwrap()
        .unwrap();

    let kinds = vec!["test.ok".to_string()];
    let claimed = h.ports.jobs.claim(&kinds, now_ms(), -1_000).await.unwrap();
    assert!(claimed.is_some());
    assert_eq!(h.ports.jobs.get(&id).await.unwrap().state, JobState::Leased);

    let reclaimed = h.ports.jobs.requeue_expired(now_ms()).await.unwrap();
    assert_eq!(reclaimed, 1);
    assert_eq!(h.ports.jobs.get(&id).await.unwrap().state, JobState::Queued);

    assert!(h.dispatcher.tick().await.unwrap());
    assert_eq!(h.ports.jobs.get(&id).await.unwrap().state, JobState::Done);
}

#[tokio::test]
async fn 任务列表按游标分页且计数正确() {
    let h = Harness::with_extra_handlers(handlers()).await;
    for i in 0..3 {
        h.ports
            .jobs
            .enqueue(spec("test.ok", &format!("page-{i}")))
            .await
            .unwrap()
            .unwrap();
    }
    h.settle().await;

    let first = h.ports.jobs.list(Some("test.ok"), None, 2).await.unwrap();
    assert_eq!(first.items.len(), 2);
    let cursor = first.next_cursor.clone().expect("应有下一页");
    let second = h
        .ports
        .jobs
        .list(Some("test.ok"), Some(&cursor), 2)
        .await
        .unwrap();
    assert_eq!(second.items.len(), 1);
    assert!(second.next_cursor.is_none());

    let counts = h.ports.jobs.counts().await.unwrap();
    let kind = counts
        .by_kind
        .iter()
        .find(|k| k.kind == "test.ok")
        .expect("按类型计数");
    assert_eq!(kind.queued, 0);
    assert_eq!(kind.failed, 0);
    assert_eq!(counts.failed, 0);
}

#[tokio::test]
async fn outbox_记录失败后退避并可再次投递() {
    let h = Harness::new().await;
    let now = now_ms();
    sqlx::query(
        "INSERT INTO outbox (id, aggregate_type, aggregate_id, event_type, payload_json, available_at, created_at) \
         VALUES ('ob-1','media_file','file-1','file.discovered','{\"broken\":true}',?,?)",
    )
    .bind(now)
    .bind(now)
    .execute(h.store.writer())
    .await
    .unwrap();

    // 载荷不合法：记录保留、延后重试，而不是被丢弃。
    assert_eq!(h.relay.tick().await.unwrap(), 1);
    let row = sqlx::query(
        "SELECT attempts, available_at, published_at, last_error FROM outbox WHERE id = 'ob-1'",
    )
    .fetch_one(h.store.reader())
    .await
    .unwrap();
    assert_eq!(row.try_get::<i64, _>("attempts").unwrap(), 1);
    assert!(row.try_get::<i64, _>("available_at").unwrap() > now);
    assert!(row
        .try_get::<Option<i64>, _>("published_at")
        .unwrap()
        .is_none());
    assert!(row
        .try_get::<Option<String>, _>("last_error")
        .unwrap()
        .is_some());
    assert_eq!(h.ports.jobs.count_queued("file.parse").await.unwrap(), 0);

    // 修好载荷并立即可用：relay 翻译成解析与探测任务。
    sqlx::query("UPDATE outbox SET payload_json = ?, available_at = ? WHERE id = 'ob-1'")
        .bind(
            serde_json::json!({ "file_id": "file-1", "size_bytes": 10, "mtime_ns": 20 })
                .to_string(),
        )
        .bind(now_ms())
        .execute(h.store.writer())
        .await
        .unwrap();
    assert_eq!(h.relay.tick().await.unwrap(), 1);

    let published: (i64,) =
        sqlx::query_as("SELECT COUNT(*) FROM outbox WHERE published_at IS NOT NULL")
            .fetch_one(h.store.reader())
            .await
            .unwrap();
    assert_eq!(published.0, 1);
    assert_eq!(h.ports.jobs.count_queued("file.parse").await.unwrap(), 1);
    assert_eq!(h.ports.jobs.count_queued("file.probe").await.unwrap(), 1);
}
