//! G1/G2 集成测试：AI 字幕基线索引、策略闸门与 FTS5 混合检索（含降级路径）。

mod common;

use common::*;
use luma_application::records::{JobSpec, JobState};
use luma_application::{ai, search, settings};
use luma_domain::parser::parse_file_name;
use luma_domain::settings::AppSettings;
use luma_ipc::{ItemKind, SearchRequest};

const MOVIE_FILE: &str = "The.Matrix.1999.1080p.BluRay.x264.mkv";
const MOVIE_TMDB: i64 = 603;

fn lines() -> Vec<String> {
    let mut out = Vec::new();
    for i in 0..12 {
        out.push(format!(
            "第{i}句：潮汐之后他离开了港口，matrix 的密码藏在灯塔里。"
        ));
    }
    out
}

async fn indexed_harness() -> (Harness, String, String) {
    let h = Harness::new().await;
    let parsed = parse_file_name(MOVIE_FILE, None, None);
    h.metadata
        .add_candidate(movie_candidate(MOVIE_TMDB, &parsed.title, 1999));
    h.metadata
        .set_details(MOVIE_TMDB, details(&parsed.title, 1999));
    h.write_media(MOVIE_FILE, b"movie-bytes");

    let all_lines = lines();
    let refs: Vec<&str> = all_lines.iter().map(|s| s.as_str()).collect();
    h.subtitles.set_embedded(
        vec![luma_application::records::SubtitleTrackRef {
            stream_index: 2,
            language: Some("zh".into()),
            title: None,
            codec: Some("subrip".into()),
        }],
        &srt(&refs),
    );

    h.add_source_and_scan().await;
    let file = h.file_by_name(MOVIE_FILE).await;
    let item_id = file.item_id.clone().expect("文件已绑定作品");

    let app_settings = AppSettings {
        ai_enabled: true,
        ..AppSettings::default()
    };
    settings::update(&h.ports, app_settings).await.unwrap();

    ai::enqueue(&h.ports, &item_id).await.unwrap();
    h.settle().await;
    (h, item_id, file.id)
}

fn request(query: &str) -> SearchRequest {
    SearchRequest {
        query: query.into(),
        kind: None,
        year: None,
        item_id: None,
        source_id: None,
        cursor: None,
        limit: None,
    }
}

/// 导出片段行，便于失败时定位差异。
async fn dump_chunks(
    h: &Harness,
    item_id: &str,
) -> Vec<(String, i64, i64, String, String, String)> {
    use sqlx::Row;
    let rows = sqlx::query(
        "SELECT source_kind, start_ms, end_ms, model_hash, prompt_version, text FROM ai_chunks \
         WHERE item_id = ? ORDER BY source_kind, start_ms, end_ms",
    )
    .bind(item_id)
    .fetch_all(h.store.reader())
    .await
    .unwrap();
    rows.iter()
        .map(|r| {
            (
                r.get::<String, _>(0),
                r.get::<i64, _>(1),
                r.get::<i64, _>(2),
                r.get::<String, _>(3),
                r.get::<String, _>(4),
                r.get::<String, _>(5).chars().take(24).collect(),
            )
        })
        .collect()
}

#[tokio::test]
async fn 字幕索引写入片段并可被词法检索命中() {
    let (h, item_id, _) = indexed_harness().await;

    let chunks = h.ports.chunks.count_for_item(&item_id).await.unwrap();
    assert!(chunks > 1, "字幕应被切成多个片段，实际 {chunks}");
    assert_eq!(h.counter("ai_chunks_written").await, 1);

    let status = ai::status(&h.ports, false, false).await.unwrap();
    assert!(status.enabled);
    assert!(
        !status.runtime_available,
        "未内置 ML 运行时必须如实报告不可用"
    );
    assert_eq!(status.indexed_items, 1);
    assert_eq!(status.chunk_count, chunks);

    // 多字查询走 FTS5 词法路；没有语义路时如实降级。
    let page = search::search(&h.ports, &request("潮汐")).await.unwrap();
    assert!(!page.items.is_empty(), "应命中字幕片段");
    assert!(!page.semantic_available);
    assert_eq!(page.degraded, "lexicalOnly");
    assert!(page
        .items
        .iter()
        .any(|r| r.source_kind == "transcript" && r.item_id == item_id));
    assert!(page.items.iter().all(|r| r.score > 0.0));
    assert!(page.next_cursor.is_none());

    // 字幕里的英文词元同样可检索。
    let ascii = search::search(&h.ports, &request("matrix")).await.unwrap();
    assert!(!ascii.items.is_empty());
}

#[tokio::test]
async fn 单字查询降级为限定范围匹配且空查询不报错() {
    let (h, _, _) = indexed_harness().await;

    let single = search::search(&h.ports, &request("潮")).await.unwrap();
    assert_eq!(single.degraded, "like");
    assert!(!single.items.is_empty());

    let empty = search::search(&h.ports, &request("   ")).await.unwrap();
    assert!(empty.items.is_empty());
    assert!(empty.next_cursor.is_none());
    assert_eq!(empty.degraded, "none");

    let miss = search::search(&h.ports, &request("完全不存在的词xyzzy"))
        .await
        .unwrap();
    assert!(miss.items.is_empty());
}

#[tokio::test]
async fn 检索支持筛选游标分页与游标校验() {
    let (h, item_id, _) = indexed_harness().await;

    let page = search::search(&h.ports, &request("潮汐")).await.unwrap();
    assert!(page.items.len() >= 2, "应有多条片段用于分页验证");

    let mut paged = request("潮汐");
    paged.limit = Some(1);
    let first = search::search(&h.ports, &paged).await.unwrap();
    assert_eq!(first.items.len(), 1);
    let cursor = first.next_cursor.clone().expect("应有下一页");
    paged.cursor = Some(cursor);
    let second = search::search(&h.ports, &paged).await.unwrap();
    assert_eq!(second.items.len(), 1);
    assert_ne!(first.items[0].chunk_id, second.items[0].chunk_id);

    // 游标与查询绑定：换查询必须报错。
    let mut mismatched = request("matrix");
    mismatched.cursor = first.next_cursor.clone();
    let err = search::search(&h.ports, &mismatched).await.unwrap_err();
    assert_eq!(err.code().as_str(), "INVALID_ARGUMENT");

    // 作品、年份、类型筛选。
    let mut by_item = request("潮汐");
    by_item.item_id = Some(item_id.clone());
    assert!(!search::search(&h.ports, &by_item)
        .await
        .unwrap()
        .items
        .is_empty());

    let mut other_item = request("潮汐");
    other_item.item_id = Some("不存在的作品".into());
    assert!(search::search(&h.ports, &other_item)
        .await
        .unwrap()
        .items
        .is_empty());

    let mut by_year = request("潮汐");
    by_year.year = Some(1999);
    assert!(!search::search(&h.ports, &by_year)
        .await
        .unwrap()
        .items
        .is_empty());
    by_year.year = Some(1988);
    assert!(search::search(&h.ports, &by_year)
        .await
        .unwrap()
        .items
        .is_empty());

    let mut by_kind = request("潮汐");
    by_kind.kind = Some(ItemKind::Movie);
    assert!(!search::search(&h.ports, &by_kind)
        .await
        .unwrap()
        .items
        .is_empty());
    by_kind.kind = Some(ItemKind::Series);
    assert!(search::search(&h.ports, &by_kind)
        .await
        .unwrap()
        .items
        .is_empty());
}

#[tokio::test]
async fn 重复索引不会产生重复片段且删除派生数据后可重建() {
    let (h, item_id, _) = indexed_harness().await;
    let before = h.ports.chunks.count_for_item(&item_id).await.unwrap();
    let before_rows = dump_chunks(&h, &item_id).await;

    ai::enqueue(&h.ports, &item_id).await.unwrap();
    h.settle().await;
    let after = h.ports.chunks.count_for_item(&item_id).await.unwrap();
    let after_rows = dump_chunks(&h, &item_id).await;
    assert_eq!(
        before, after,
        "重复索引必须替换而不是叠加：before={before_rows:?} after={after_rows:?}"
    );
    assert_eq!(before_rows, after_rows, "片段内容不应变化");

    // 删除派生数据：整批清除（含匹配时写入的 metadata 片段），不影响核心库。
    let transcript_before: Vec<_> = before_rows
        .iter()
        .filter(|row| row.0 == "transcript")
        .cloned()
        .collect();
    assert!(!transcript_before.is_empty());

    ai::delete(&h.ports, &item_id).await.unwrap();
    assert_eq!(h.ports.chunks.count_for_item(&item_id).await.unwrap(), 0);
    assert!(search::search(&h.ports, &request("潮汐"))
        .await
        .unwrap()
        .items
        .is_empty());

    // 重新索引只重建字幕片段；metadata 片段要等下一次匹配才会重新写入。
    ai::enqueue(&h.ports, &item_id).await.unwrap();
    h.settle().await;
    let rebuilt = dump_chunks(&h, &item_id).await;
    assert_eq!(rebuilt, transcript_before, "重建后应恢复全部字幕片段");
}

#[tokio::test]
async fn 播放期间策略闸门延后任务而不是永久失败() {
    let (h, item_id, file_id) = indexed_harness().await;
    ai::delete(&h.ports, &item_id).await.unwrap();

    let receipt = h.playback.play(&file_id, Some(0)).await.unwrap();
    let job = h
        .ports
        .jobs
        .enqueue(JobSpec::new(
            "ai.subtitle_index",
            format!("ai:policy:{}", receipt.session_id),
            serde_json::json!({ "item_id": item_id }),
            -5,
        ))
        .await
        .unwrap()
        .unwrap();
    assert!(h.dispatcher.tick().await.unwrap());

    let record = h.ports.jobs.get(&job).await.unwrap();
    assert_eq!(record.state, JobState::Queued, "策略暂停应延后重试");
    assert_eq!(record.last_error_kind.as_deref(), Some("DEFERRED"));
    assert_eq!(
        record.last_error_message.as_deref(),
        Some("已延后：正在播放，稍后自动重试")
    );
    assert_eq!(record.attempts, 0, "延后不消耗重试次数");
    assert_eq!(h.ports.chunks.count_for_item(&item_id).await.unwrap(), 0);

    // 仍处于策略暂停时再次到期：继续延后，attempts 不增长（旧实现会累计到上限后永久失败）。
    sqlx::query("UPDATE jobs SET available_at = ? WHERE id = ?")
        .bind(luma_application::records::now_ms())
        .bind(&job)
        .execute(h.store.writer())
        .await
        .unwrap();
    assert!(h.dispatcher.tick().await.unwrap());
    let record = h.ports.jobs.get(&job).await.unwrap();
    assert_eq!(record.state, JobState::Queued);
    assert_eq!(record.attempts, 0, "多次延后仍不消耗重试次数");

    h.playback.stop(&receipt.session_id).await.unwrap();

    // 停止播放后任务恢复执行并写入片段。
    h.ports
        .jobs
        .enqueue(JobSpec::at(
            "ai.subtitle_index",
            format!("ai:policy-again:{}", receipt.session_id),
            serde_json::json!({ "item_id": item_id }),
            -5,
            luma_application::records::now_ms(),
        ))
        .await
        .unwrap();
    // 让延后的那条也立即可执行，便于一次收敛。
    sqlx::query("UPDATE jobs SET available_at = ? WHERE id = ?")
        .bind(luma_application::records::now_ms())
        .bind(&job)
        .execute(h.store.writer())
        .await
        .unwrap();
    h.settle().await;
    assert!(h.ports.chunks.count_for_item(&item_id).await.unwrap() > 0);
}

#[tokio::test]
async fn 关闭_ai_后索引任务被策略拒绝并终止() {
    let (h, item_id, _) = indexed_harness().await;
    let mut app_settings = h.ports.settings.get().await.unwrap();
    app_settings.ai_enabled = false;
    settings::update(&h.ports, app_settings).await.unwrap();

    let job = h
        .ports
        .jobs
        .enqueue(JobSpec::new(
            "ai.subtitle_index",
            "ai:disabled",
            serde_json::json!({ "item_id": item_id }),
            -5,
        ))
        .await
        .unwrap()
        .unwrap();
    assert!(h.dispatcher.tick().await.unwrap());

    let record = h.ports.jobs.get(&job).await.unwrap();
    assert_eq!(record.state, JobState::Failed);
    assert_eq!(record.last_error_kind.as_deref(), Some("AI_POLICY_BLOCKED"));

    let status = ai::status(&h.ports, false, false).await.unwrap();
    assert!(!status.enabled);
    assert_eq!(status.reason, "user_disabled");
}
