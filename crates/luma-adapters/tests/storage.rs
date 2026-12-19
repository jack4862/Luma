//! G1/G2 集成测试：备份与恢复、损坏库、会话中断标记、来源删除与设置/凭据边界。

mod common;

use common::*;
use luma_adapters::SqliteStore;
use luma_application::records::now_ms;
use luma_application::settings::{TMDB_ACCOUNT, TMDB_SERVICE};
use luma_application::{library, settings};
use luma_domain::parser::parse_file_name;
use luma_domain::settings::AppSettings;
use sqlx::Row;

const MOVIE_FILE: &str = "The.Matrix.1999.1080p.BluRay.x264.mkv";

async fn seeded() -> (Harness, String, String) {
    let h = Harness::new().await;
    let parsed = parse_file_name(MOVIE_FILE, None, None);
    h.metadata
        .add_candidate(movie_candidate(603, &parsed.title, 1999));
    h.metadata.set_details(603, details(&parsed.title, 1999));
    h.write_media(MOVIE_FILE, b"movie-bytes");
    h.add_source_and_scan().await;
    let file = h.file_by_name(MOVIE_FILE).await;
    let item_id = file.item_id.clone().unwrap();
    (h, file.id, item_id)
}

#[tokio::test]
async fn 备份快照可独立打开且内容一致() {
    let (h, _, _) = seeded().await;
    assert!(h.store.schema_version().await.unwrap() >= 2);
    assert!(h.store.quick_check().await.unwrap());

    let backup = h.data_dir.join("luma.db.bak");
    h.store.backup(&backup).await.unwrap();
    assert!(backup.is_file());

    let restored = SqliteStore::open(&backup).await.unwrap();
    assert_eq!(
        restored.schema_version().await.unwrap(),
        h.store.schema_version().await.unwrap()
    );
    assert!(restored.quick_check().await.unwrap());
    let files: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM media_files")
        .fetch_one(restored.reader())
        .await
        .unwrap();
    assert_eq!(files.0, 1);
    let matched: (i64,) =
        sqlx::query_as("SELECT COUNT(*) FROM media_items WHERE match_state = 'auto'")
            .fetch_one(restored.reader())
            .await
            .unwrap();
    assert_eq!(matched.0, 1);
    restored.close().await;
}

#[tokio::test]
async fn 损坏的数据库无法打开且可用备份恢复() {
    let (h, _, _) = seeded().await;
    let backup = h.data_dir.join("luma.db.bak");
    h.store.backup(&backup).await.unwrap();

    // 与 src-tauri/state.rs 的 open_store 相同的恢复顺序：损坏 → 报错 → 用备份覆盖 → 重新打开。
    let corrupt = h.data_dir.join("corrupt.db");
    std::fs::write(&corrupt, b"definitely not a sqlite database file").unwrap();
    assert!(
        SqliteStore::open(&corrupt).await.is_err(),
        "损坏的库必须打开失败，而不是静默建新库"
    );

    let staging = corrupt.with_extension("db.restore");
    std::fs::copy(&backup, &staging).unwrap();
    std::fs::rename(&staging, &corrupt).unwrap();
    let recovered = SqliteStore::open(&corrupt).await.unwrap();
    assert!(recovered.quick_check().await.unwrap());
    let files: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM media_files")
        .fetch_one(recovered.reader())
        .await
        .unwrap();
    assert_eq!(files.0, 1, "恢复后数据应完整");
    recovered.close().await;
}

#[tokio::test]
async fn 启动时把未正常结束的会话标记为崩溃() {
    let (h, file_id, item_id) = seeded().await;
    let now = now_ms();
    h.ports
        .sessions
        .create("s-interrupted", &item_id, &file_id, 1, now)
        .await
        .unwrap();
    h.ports
        .sessions
        .checkpoint("s-interrupted", "playing", 45_000, now)
        .await
        .unwrap();
    h.ports
        .sessions
        .create("s-finished", &item_id, &file_id, 1, now)
        .await
        .unwrap();
    h.ports
        .sessions
        .finish("s-finished", "ended", "graceful", 10_000, now)
        .await
        .unwrap();

    let marked = h.ports.sessions.mark_interrupted(now).await.unwrap();
    assert_eq!(marked, 1);

    let interrupted = sqlx::query(
        "SELECT state, exit_kind, checkpoint_ms FROM playback_sessions WHERE id = 's-interrupted'",
    )
    .fetch_one(h.store.reader())
    .await
    .unwrap();
    assert_eq!(
        interrupted.try_get::<String, _>("state").unwrap(),
        "crashed"
    );
    assert_eq!(
        interrupted.try_get::<String, _>("exit_kind").unwrap(),
        "crashed"
    );
    assert_eq!(
        interrupted.try_get::<i64, _>("checkpoint_ms").unwrap(),
        45_000
    );

    let finished =
        sqlx::query("SELECT state, exit_kind FROM playback_sessions WHERE id = 's-finished'")
            .fetch_one(h.store.reader())
            .await
            .unwrap();
    assert_eq!(finished.try_get::<String, _>("state").unwrap(), "ended");
    assert_eq!(
        finished.try_get::<String, _>("exit_kind").unwrap(),
        "graceful"
    );
}

#[tokio::test]
async fn 删除来源不触碰磁盘文件且清理孤立作品() {
    let (h, _, _) = seeded().await;
    let source = h.ports.sources.list().await.unwrap().pop().unwrap();
    let media_path = h.media_root.join(MOVIE_FILE);
    assert!(media_path.is_file());

    library::remove_source(&h.ports, &source.id).await.unwrap();

    assert!(media_path.is_file(), "删除来源绝不能删除用户磁盘上的文件");
    assert!(h.ports.sources.list().await.unwrap().is_empty());
    let files: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM media_files")
        .fetch_one(h.store.reader())
        .await
        .unwrap();
    assert_eq!(files.0, 0);
    let items: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM media_items")
        .fetch_one(h.store.reader())
        .await
        .unwrap();
    assert_eq!(items.0, 0, "没有文件的孤立作品应被清理");
    let progress: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM playback_progress")
        .fetch_one(h.store.reader())
        .await
        .unwrap();
    assert_eq!(progress.0, 0);
}

#[tokio::test]
async fn 设置越界值被钳制且凭据不落库() {
    let (h, _, _) = seeded().await;

    let input = AppSettings {
        volume: 250.0,
        speed: 9.0,
        video_output: "bogus".into(),
        offline_grace_hours: 100_000,
        ..AppSettings::default()
    };
    let saved = settings::update(&h.ports, input).await.unwrap();
    assert_eq!(saved.volume, 130.0);
    assert_eq!(saved.speed, 4.0);
    assert_eq!(saved.video_output, "auto-safe");
    assert_eq!(saved.offline_grace_hours, 24 * 30);
    assert_eq!(h.ports.settings.get().await.unwrap(), saved);

    // 凭据格式校验。
    let bad = settings::set_tmdb_token(&h.ports, "不是凭据")
        .await
        .unwrap_err();
    assert_eq!(bad.code().as_str(), "INVALID_ARGUMENT");

    let token = "0123456789abcdef0123456789abcdef";
    settings::set_tmdb_token(&h.ports, token).await.unwrap();
    assert_eq!(
        h.ports
            .credentials
            .get(TMDB_SERVICE, TMDB_ACCOUNT)
            .await
            .unwrap()
            .as_deref(),
        Some(token)
    );

    // 明文不得出现在数据库的任何表里。
    let settings_json: (String,) =
        sqlx::query_as("SELECT value_json FROM app_settings WHERE key = 'app'")
            .fetch_one(h.store.reader())
            .await
            .unwrap();
    assert!(!settings_json.0.contains(token));
    let cache_rows: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM http_cache")
        .fetch_one(h.store.reader())
        .await
        .unwrap();
    assert_eq!(cache_rows.0, 0);

    settings::clear_tmdb_token(&h.ports).await.unwrap();
    assert!(h
        .ports
        .credentials
        .get(TMDB_SERVICE, TMDB_ACCOUNT)
        .await
        .unwrap()
        .is_none());

    // 未配置凭据时不允许测试连通性。
    h.metadata
        .configured
        .store(false, std::sync::atomic::Ordering::SeqCst);
    let err = settings::test_tmdb(&h.ports).await.unwrap_err();
    assert_eq!(err.code().as_str(), "UNAUTHORIZED");
}

#[tokio::test]
async fn 匹配失败进入退避重试而不是永久失败() {
    let h = Harness::new().await;
    let parsed = parse_file_name(MOVIE_FILE, None, None);
    h.metadata
        .add_candidate(movie_candidate(603, &parsed.title, 1999));
    h.metadata
        .fail_search
        .store(true, std::sync::atomic::Ordering::SeqCst);
    h.write_media(MOVIE_FILE, b"movie-bytes");
    h.add_source_and_scan().await;

    let file = h.file_by_name(MOVIE_FILE).await;
    let job = h
        .ports
        .jobs
        .find_by_key(&format!("match:{}:{}", file.id, 1))
        .await;
    assert!(job.is_ok(), "查询匹配任务不应报错");
    let counts = h.ports.jobs.counts().await.unwrap();
    let match_kind = counts
        .by_kind
        .iter()
        .find(|k| k.kind == "item.match")
        .expect("应存在匹配任务");
    assert_eq!(match_kind.failed, 0, "限流类错误应退避重试而不是标记失败");
    assert!(match_kind.queued > 0);

    // 解除限流后补跑：任务恢复成功并完成匹配。
    h.metadata
        .fail_search
        .store(false, std::sync::atomic::Ordering::SeqCst);
    sqlx::query("UPDATE jobs SET available_at = ? WHERE kind = 'item.match'")
        .bind(now_ms())
        .execute(h.store.writer())
        .await
        .unwrap();
    h.settle().await;

    let detail = library::detail(&h.ports, &file.item_id.clone().unwrap())
        .await
        .unwrap();
    assert_eq!(detail.tmdb_id, Some(603));
}
