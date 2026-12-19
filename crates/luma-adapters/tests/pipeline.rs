//! G1/G2 集成测试：扫描 → 解析 → 探测 → 匹配 → outbox → 图片任务的真实 SQLite 全链路。

mod common;

use common::*;
use luma_application::records::JobSpec;
use luma_application::{library, metadata, settings};
use luma_domain::parser::parse_file_name;
use luma_domain::scoring::{CandidateKind, MatchState};
use luma_ipc::{ItemKind, LibraryQuery, MatchConfirmRequest, OnlineState, SortKey};
use sqlx::Row;

const MOVIE_FILE: &str = "The.Matrix.1999.1080p.BluRay.x264.mkv";
const EPISODE_FILE: &str = "Tides.S01E02.1080p.WEB-DL.mkv";
const MOVIE_TMDB: i64 = 603;
const SERIES_TMDB: i64 = 9001;

async fn seeded_harness() -> Harness {
    let h = Harness::new().await;

    let movie = parse_file_name(MOVIE_FILE, None, None);
    assert!(!movie.is_series, "电影夹具应当解析为非剧集：{movie:?}");
    assert_eq!(movie.year, Some(1999));
    h.metadata
        .add_candidate(movie_candidate(MOVIE_TMDB, &movie.title, 1999));
    h.metadata
        .set_details(MOVIE_TMDB, details(&movie.title, 1999));

    let episode = parse_file_name(EPISODE_FILE, None, None);
    assert!(episode.is_series, "剧集夹具应当解析为剧集：{episode:?}");
    assert_eq!((episode.season, episode.episode), (Some(1), Some(2)));
    h.metadata.add_candidate(series_candidate(
        SERIES_TMDB,
        &episode.title,
        episode.year,
        vec![1, 2],
    ));
    h.metadata
        .set_details(SERIES_TMDB, details(&episode.title, 2019));

    h.write_media(MOVIE_FILE, b"movie-bytes");
    h.write_media(EPISODE_FILE, b"episode-bytes");
    h.write_media("notes.txt", b"not media");
    h.write_media("unfinished.mkv.part", b"ignored");
    h
}

#[tokio::test]
async fn 扫描到匹配的全链路落库且任务全部成功() {
    let h = seeded_harness().await;
    let (source, receipt) = h.add_source_and_scan().await;

    // 只收媒体文件，.txt 与 .part 被忽略。
    assert_eq!(source.file_count, 2);
    assert_eq!(source.online_state, OnlineState::Online);
    assert_eq!(
        h.ports
            .files
            .scan_state(&receipt.scan_id)
            .await
            .unwrap()
            .as_deref(),
        Some("done")
    );

    let movie_file = h.file_by_name(MOVIE_FILE).await;
    assert_eq!(movie_file.parse_state, "parsed");
    assert_eq!(movie_file.probe_state, "probed");
    assert_eq!(movie_file.parsed_year, Some(1999));
    let movie_item = movie_file.item_id.clone().expect("电影文件已绑定作品");

    let episode_file = h.file_by_name(EPISODE_FILE).await;
    assert_eq!(episode_file.parse_state, "parsed");
    assert_eq!(episode_file.parsed_season, Some(1));
    assert_eq!(episode_file.parsed_episode, Some(2));

    // 电影：自动匹配并写入 TMDB 元数据。
    let detail = library::detail(&h.ports, &movie_item).await.unwrap();
    assert_eq!(detail.card.kind, ItemKind::Movie);
    assert_eq!(detail.card.match_state, MatchState::Auto);
    assert_eq!(detail.tmdb_id, Some(MOVIE_TMDB));
    assert_eq!(detail.genres.len(), 2);
    assert_eq!(detail.files.len(), 1);
    assert_eq!(detail.files[0].resolution.as_deref(), Some("1080p"));
    assert!(detail.card.poster_key.is_some());
    // 匹配时写入的 metadata 片段让片名/简介可检索。
    assert!(detail.ai.chunk_count > 0);

    // 剧集：文件绑定到单集，父级剧集被匹配。
    let episode_item = episode_file.item_id.clone().expect("剧集文件已绑定单集");
    let episode_detail = library::detail(&h.ports, &episode_item).await.unwrap();
    assert_eq!(episode_detail.card.kind, ItemKind::Episode);
    let series_id = episode_detail.card.parent_id.clone().expect("单集有父级");
    let series_detail = library::detail(&h.ports, &series_id).await.unwrap();
    assert_eq!(series_detail.card.kind, ItemKind::Series);
    assert_eq!(series_detail.tmdb_id, Some(SERIES_TMDB));
    assert_eq!(series_detail.seasons, vec![1]);
    assert_eq!(series_detail.episodes.len(), 1);

    // outbox → relay：海报与背景图任务各生成一次并执行。
    let requests = h.images.requests();
    assert!(
        requests.contains(&("/poster123.jpg".to_string(), "w500".to_string())),
        "海报任务未执行：{requests:?}"
    );
    assert!(
        requests.contains(&("/backdrop456.jpg".to_string(), "w1280".to_string())),
        "背景图任务未执行：{requests:?}"
    );

    // outbox 全部发布，任务没有失败项。
    let unpublished: (i64,) =
        sqlx::query_as("SELECT COUNT(*) FROM outbox WHERE published_at IS NULL")
            .fetch_one(h.store.reader())
            .await
            .unwrap();
    assert_eq!(unpublished.0, 0);
    let counts = h.ports.jobs.counts().await.unwrap();
    assert_eq!(counts.failed, 0);
    assert_eq!(counts.queued, 0);
    assert_eq!(counts.running, 0);

    // 匹配调用带上了解析出的标题与年份。
    let calls = h.metadata.search_calls();
    assert!(calls.iter().any(|(title, year, kind)| title == "The Matrix"
        && *year == Some(1999)
        && *kind == CandidateKind::Movie));
}

#[tokio::test]
async fn 增量扫描不重复入库且能标记与恢复缺失文件() {
    let h = seeded_harness().await;
    let (source, _) = h.add_source_and_scan().await;
    let movie_file = h.file_by_name(MOVIE_FILE).await;

    // 第二次扫描：文件未变化，不应产生新增/更新。
    let second = library::start_scan(&h.ports, &source.id).await.unwrap();
    h.settle().await;
    let row = sqlx::query("SELECT added_count, updated_count, state FROM scans WHERE id = ?")
        .bind(&second.scan_id)
        .fetch_one(h.store.reader())
        .await
        .unwrap();
    assert_eq!(row.try_get::<i64, _>("added_count").unwrap(), 0);
    assert_eq!(row.try_get::<i64, _>("updated_count").unwrap(), 0);
    assert_eq!(row.try_get::<String, _>("state").unwrap(), "done");
    assert_eq!(h.ports.files.count_for_source(&source.id).await.unwrap(), 2);

    // 离线宽限改为 0 小时后删除文件：下一轮扫描必须标记缺失。
    let mut app_settings = h.ports.settings.get().await.unwrap();
    app_settings.offline_grace_hours = 0;
    settings::update(&h.ports, app_settings).await.unwrap();
    let removed = h.media_root.join(MOVIE_FILE);
    std::fs::remove_file(&removed).unwrap();

    let third = library::start_scan(&h.ports, &source.id).await.unwrap();
    h.settle().await;
    assert_eq!(
        h.ports
            .files
            .scan_state(&third.scan_id)
            .await
            .unwrap()
            .as_deref(),
        Some("done")
    );
    let after = h.file_by_name(MOVIE_FILE).await;
    assert!(after.missing_since.is_some(), "缺失文件应被标记");
    assert_eq!(h.ports.files.count_for_source(&source.id).await.unwrap(), 1);
    let detail = library::detail(&h.ports, &movie_file.item_id.clone().unwrap())
        .await
        .unwrap();
    assert_eq!(detail.card.missing_files, 1);

    // 文件恢复：下一轮扫描清除缺失标记并重新探测。
    h.write_media(MOVIE_FILE, b"movie-bytes-restored");
    let fourth = library::start_scan(&h.ports, &source.id).await.unwrap();
    h.settle().await;
    let restored = h.file_by_name(MOVIE_FILE).await;
    assert!(restored.missing_since.is_none(), "恢复后应清除缺失标记");
    assert_eq!(restored.probe_state, "probed");
    assert_eq!(h.ports.files.count_for_source(&source.id).await.unwrap(), 2);
    assert_eq!(
        h.ports
            .files
            .scan_state(&fourth.scan_id)
            .await
            .unwrap()
            .as_deref(),
        Some("done")
    );
}

#[tokio::test]
async fn 来源筛选包含剧集且来源计数与媒体库口径一致() {
    let h = seeded_harness().await;
    let (source, _receipt) = h.add_source_and_scan().await;
    assert_eq!(source.file_count, 2);
    assert_eq!(source.item_count, 2, "来源作品数应为电影 + 剧集，不含单集");

    let by_source = library::query(
        &h.ports,
        &LibraryQuery {
            kind: None,
            match_state: None,
            source_id: Some(source.id.clone()),
            query: None,
            sort: SortKey::TitleAsc,
            cursor: None,
            limit: Some(10),
        },
    )
    .await
    .unwrap();
    assert_eq!(
        by_source.items.len(),
        2,
        "按来源筛选应返回电影与剧集：{:?}",
        by_source.items.iter().map(|c| &c.title).collect::<Vec<_>>()
    );
    assert!(by_source.items.iter().any(|c| c.kind == ItemKind::Series));
    assert!(by_source.items.iter().any(|c| c.kind == ItemKind::Movie));

    // 不存在的来源不应返回任何条目。
    let none = library::query(
        &h.ports,
        &LibraryQuery {
            kind: None,
            match_state: None,
            source_id: Some("src-missing".into()),
            query: None,
            sort: SortKey::TitleAsc,
            cursor: None,
            limit: Some(10),
        },
    )
    .await
    .unwrap();
    assert!(none.items.is_empty());
}

#[tokio::test]
async fn 未匹配占位条目不可被解除匹配清空() {
    use std::sync::atomic::Ordering;

    let h = Harness::new().await;
    h.metadata.configured.store(false, Ordering::SeqCst);
    h.write_media(MOVIE_FILE, b"movie-bytes");
    h.add_source_and_scan().await;

    let file = h.file_by_name(MOVIE_FILE).await;
    let item_id = file.item_id.clone().expect("未匹配文件也应有占位条目");
    let detail = library::detail(&h.ports, &item_id).await.unwrap();
    assert_eq!(detail.card.match_state, MatchState::Unmatched);
    assert_eq!(detail.card.title, "The Matrix");

    // 对未匹配条目调用解除匹配必须是幂等空操作，不能删除条目或解绑文件。
    metadata::clear(&h.ports, &file.id).await.unwrap();
    let still = library::detail(&h.ports, &item_id)
        .await
        .expect("未匹配条目不应被清除");
    assert_eq!(still.card.match_state, MatchState::Unmatched);
    assert_eq!(
        h.ports
            .items
            .item_for_file(&file.id)
            .await
            .unwrap()
            .as_deref(),
        Some(item_id.as_str())
    );
    let list = library::query(
        &h.ports,
        &LibraryQuery {
            kind: None,
            match_state: None,
            source_id: None,
            query: None,
            sort: SortKey::TitleAsc,
            cursor: None,
            limit: Some(10),
        },
    )
    .await
    .unwrap();
    assert_eq!(list.items.len(), 1, "媒体库条目不应消失");
}

#[tokio::test]
async fn 离线来源无法启动扫描() {
    let h = seeded_harness().await;
    let source = luma_application::library::add_source(&h.ports, &Harness::path_str(&h.media_root))
        .await
        .unwrap();
    std::fs::remove_dir_all(&h.media_root).unwrap();
    h.ports
        .sources
        .set_online(&source.id, OnlineState::Offline)
        .await
        .unwrap();

    let err = library::start_scan(&h.ports, &source.id).await.unwrap_err();
    assert_eq!(err.code().as_str(), "MEDIA_NOT_FOUND");
}

#[tokio::test]
async fn 手动匹配保留观看进度且可清除() {
    let h = seeded_harness().await;
    h.add_source_and_scan().await;
    let movie_file = h.file_by_name(MOVIE_FILE).await;
    let old_item = movie_file.item_id.clone().unwrap();

    // 旧作品上先有观看进度。
    h.ports
        .progress
        .upsert(&old_item, 123_456, Some(600_000), false, 1)
        .await
        .unwrap();

    // 候选与影响范围预览。
    let page = metadata::candidates(&h.ports, &movie_file.id)
        .await
        .unwrap();
    assert_eq!(page.decision, MatchState::Auto);
    assert_eq!(page.candidates[0].tmdb_id, MOVIE_TMDB);

    let request = MatchConfirmRequest {
        file_id: movie_file.id.clone(),
        tmdb_id: 4242,
        kind: CandidateKind::Movie,
        title: "手动指定的影片".into(),
        original_title: None,
        year: Some(2001),
    };
    let impact = metadata::preview(&h.ports, &request).await.unwrap();
    assert!(impact.will_keep_progress);
    assert!(impact.affected_files >= 1);
    assert_eq!(impact.current_item_id.as_deref(), Some(old_item.as_str()));

    h.metadata
        .set_details(4242, details("手动指定的影片", 2001));
    metadata::confirm(&h.ports, &request).await.unwrap();

    let new_item = h
        .ports
        .items
        .item_for_file(&movie_file.id)
        .await
        .unwrap()
        .unwrap();
    assert_ne!(new_item, old_item, "人工确认应改绑到新作品");
    let detail = library::detail(&h.ports, &new_item).await.unwrap();
    assert_eq!(detail.card.match_state, MatchState::Manual);
    assert_eq!(detail.tmdb_id, Some(4242));

    // 进度跟随到新作品，旧占位被清理。
    let progress = h.ports.progress.get(&new_item).await.unwrap().unwrap();
    assert_eq!(progress.position_ms, 123_456);
    let old = library::detail(&h.ports, &old_item).await;
    assert!(old.is_err(), "没有文件的旧占位应被删除");

    // 人工绑定不会被后续自动匹配覆盖。
    assert!(!h.ports.items.needs_match(&movie_file.id).await.unwrap());
    let job = h
        .ports
        .jobs
        .enqueue(JobSpec::new(
            "item.match",
            format!("manual-guard:{}", movie_file.id),
            serde_json::json!({ "file_id": movie_file.id }),
            0,
        ))
        .await
        .unwrap()
        .unwrap();
    h.settle().await;
    let done = h.ports.jobs.get(&job).await.unwrap();
    assert_eq!(done.state.as_str(), "done");
    let guard = library::detail(&h.ports, &new_item).await.unwrap();
    assert_eq!(guard.tmdb_id, Some(4242));

    // 清除绑定：文件回到未关联状态，孤立作品被删除。
    metadata::clear(&h.ports, &movie_file.id).await.unwrap();
    assert!(h
        .ports
        .items
        .item_for_file(&movie_file.id)
        .await
        .unwrap()
        .is_none());
    assert!(library::detail(&h.ports, &new_item).await.is_err());
}

#[tokio::test]
async fn 自动匹配替换旧占位时元数据片段写入新条目() {
    use std::sync::atomic::Ordering;

    let h = Harness::new().await;
    // 先关闭元数据，让扫描只产生未匹配占位条目。
    h.metadata.configured.store(false, Ordering::SeqCst);
    h.write_media(MOVIE_FILE, b"movie-bytes");
    h.add_source_and_scan().await;
    let file = h.file_by_name(MOVIE_FILE).await;
    let old_item = file.item_id.clone().expect("占位条目已绑定");

    // 模拟历史数据：旧占位条目带有非空 tmdb_id 但状态仍为未匹配，
    // apply_match 会新建条目并删除旧占位，后续写入不能再用旧的 item_id。
    sqlx::query("UPDATE media_items SET tmdb_id = 999, match_state = 'unmatched' WHERE id = ?")
        .bind(&old_item)
        .execute(h.store.writer())
        .await
        .unwrap();

    let movie = parse_file_name(MOVIE_FILE, None, None);
    h.metadata
        .add_candidate(movie_candidate(MOVIE_TMDB, &movie.title, 1999));
    h.metadata
        .set_details(MOVIE_TMDB, details(&movie.title, 1999));
    h.metadata.configured.store(true, Ordering::SeqCst);

    let job = h
        .ports
        .jobs
        .enqueue(JobSpec::new(
            "item.match",
            format!("replace-placeholder:{}", file.id),
            serde_json::json!({ "file_id": file.id }),
            0,
        ))
        .await
        .unwrap()
        .unwrap();
    h.settle().await;

    let done = h.ports.jobs.get(&job).await.unwrap();
    assert_eq!(
        done.state.as_str(),
        "done",
        "匹配任务不应写入已删除的旧占位条目"
    );
    let new_item = h
        .ports
        .items
        .item_for_file(&file.id)
        .await
        .unwrap()
        .unwrap();
    assert_ne!(new_item, old_item, "旧占位带非空 tmdb_id 时应创建新条目");
    let detail = library::detail(&h.ports, &new_item).await.unwrap();
    assert_eq!(detail.card.match_state, MatchState::Auto);
    assert_eq!(detail.tmdb_id, Some(MOVIE_TMDB));
    assert!(
        h.ports.chunks.count_for_item(&new_item).await.unwrap() > 0,
        "元数据片段必须写入新条目"
    );
    assert_eq!(
        h.ports.chunks.count_for_item(&old_item).await.unwrap(),
        0,
        "旧占位已被删除，不应残留片段"
    );
    let counts = h.ports.jobs.counts().await.unwrap();
    assert_eq!(counts.failed, 0);
}

#[tokio::test]
async fn 媒体库查询支持筛选排序与游标分页() {
    let h = seeded_harness().await;
    h.add_source_and_scan().await;

    let all = library::query(
        &h.ports,
        &LibraryQuery {
            kind: None,
            match_state: None,
            source_id: None,
            query: None,
            sort: SortKey::TitleAsc,
            cursor: None,
            limit: Some(10),
        },
    )
    .await
    .unwrap();
    assert_eq!(all.items.len(), 2, "默认只列电影与剧集：{:?}", all.items);
    assert!(all.next_cursor.is_none());

    let movies = library::query(
        &h.ports,
        &LibraryQuery {
            kind: Some(ItemKind::Movie),
            match_state: Some(MatchState::Auto),
            source_id: None,
            query: None,
            sort: SortKey::TitleAsc,
            cursor: None,
            limit: Some(10),
        },
    )
    .await
    .unwrap();
    assert_eq!(movies.items.len(), 1);
    assert_eq!(movies.items[0].kind, ItemKind::Movie);

    // 游标分页：每页一条，不重不漏。
    let first = library::query(
        &h.ports,
        &LibraryQuery {
            kind: None,
            match_state: None,
            source_id: None,
            query: None,
            sort: SortKey::TitleAsc,
            cursor: None,
            limit: Some(1),
        },
    )
    .await
    .unwrap();
    assert_eq!(first.items.len(), 1);
    let cursor = first.next_cursor.clone().expect("应有下一页游标");
    let second = library::query(
        &h.ports,
        &LibraryQuery {
            kind: None,
            match_state: None,
            source_id: None,
            query: None,
            sort: SortKey::TitleAsc,
            cursor: Some(cursor),
            limit: Some(1),
        },
    )
    .await
    .unwrap();
    assert_eq!(second.items.len(), 1);
    assert_ne!(first.items[0].id, second.items[0].id);
    assert!(second.next_cursor.is_none());

    // 非法游标必须报错，而不是静默返回第一页。
    let bad = library::query(
        &h.ports,
        &LibraryQuery {
            kind: None,
            match_state: None,
            source_id: None,
            query: None,
            sort: SortKey::TitleAsc,
            cursor: Some("not-a-cursor".into()),
            limit: Some(10),
        },
    )
    .await;
    assert_eq!(bad.unwrap_err().code().as_str(), "INVALID_ARGUMENT");
}

#[tokio::test]
async fn 重新匹配未识别作品会为历史未匹配条目重新入队并完成绑定() {
    let h = seeded_harness().await;
    h.add_source_and_scan().await;
    let movie_file = h.file_by_name(MOVIE_FILE).await;
    let movie_item = movie_file.item_id.clone().expect("电影文件已绑定作品");

    // 模拟历史数据：已解析入库、但当时未启用在线元数据而没有匹配过的条目。
    sqlx::query(
        "UPDATE media_items SET match_state = 'unmatched', tmdb_id = NULL, match_score = NULL, \
         poster_key = NULL, backdrop_key = NULL",
    )
    .execute(h.store.writer())
    .await
    .unwrap();
    sqlx::query("DELETE FROM jobs WHERE kind = 'item.match'")
        .execute(h.store.writer())
        .await
        .unwrap();

    let count = library::rematch_unmatched(&h.ports).await.unwrap();
    assert!(count >= 1, "应为未识别作品重新入队匹配任务");
    h.settle().await;

    let detail = library::detail(&h.ports, &movie_item).await.unwrap();
    assert_eq!(detail.card.match_state, MatchState::Auto);
    assert_eq!(detail.tmdb_id, Some(MOVIE_TMDB));

    // 再次调用不应重复入队（已自动匹配的文件不再属于待匹配集合）。
    let again = library::rematch_unmatched(&h.ports).await.unwrap();
    assert_eq!(again, 0);
}

#[tokio::test]
async fn 手动搜索可检索代号与编号视频并完成匹配绑定() {
    use luma_ipc::ManualSearchRequest;

    let h = Harness::new().await;
    // 模拟代号/无意义编号命名：自动匹配阶段无候选，条目保持未匹配。
    h.write_media("v1.mp4", b"v1-bytes");
    h.write_media("v2.mp4", b"v2-bytes");
    h.write_media("Clip_0042.mkv", b"clip-bytes");
    h.add_source_and_scan().await;

    let v2 = h.file_by_name("v2.mp4").await;
    let v1 = h.file_by_name("v1.mp4").await;
    let v2_item = v2.item_id.clone().expect("v2 应已生成占位作品");
    let v1_item = v1.item_id.clone().expect("v1 应已生成占位作品");
    let before = library::detail(&h.ports, &v2_item).await.unwrap();
    assert_eq!(before.card.match_state, MatchState::Unmatched);

    // 1) 全量本地视频资源搜索：代号精准、前缀、编号精准。
    let search_v2 = metadata::manual_search(
        &h.ports,
        &ManualSearchRequest {
            file_id: v2.id.clone(),
            query: "v2".into(),
        },
    )
    .await
    .unwrap();
    let current = search_v2
        .local_videos
        .iter()
        .find(|video| video.file_id == v2.id)
        .expect("搜索 v2 应命中当前视频");
    assert!(current.is_current);
    assert_eq!(current.match_kind, "编号精准匹配");
    assert!(current.display_path.ends_with("v2.mp4"));
    assert!(!search_v2
        .local_videos
        .iter()
        .any(|video| video.file_id == v1.id));

    let search_v1 = metadata::manual_search(
        &h.ports,
        &ManualSearchRequest {
            file_id: v2.id.clone(),
            query: "v1".into(),
        },
    )
    .await
    .unwrap();
    assert!(search_v1
        .local_videos
        .iter()
        .any(|video| video.file_id == v1.id && video.match_kind == "编号精准匹配"));

    let search_number = metadata::manual_search(
        &h.ports,
        &ManualSearchRequest {
            file_id: v2.id.clone(),
            query: "0042".into(),
        },
    )
    .await
    .unwrap();
    assert!(search_number.local_videos.iter().any(|video| {
        video.file_name == "Clip_0042.mkv" && video.match_kind == "编号精准匹配"
    }));

    let search_prefix = metadata::manual_search(
        &h.ports,
        &ManualSearchRequest {
            file_id: v2.id.clone(),
            query: "cli".into(),
        },
    )
    .await
    .unwrap();
    assert!(search_prefix
        .local_videos
        .iter()
        .any(|video| video.file_name == "Clip_0042.mkv" && video.match_kind == "前缀匹配"));

    // 2) 在线元数据手动搜索：按关键词检索到候选，并绑定到代号视频 v2。
    h.metadata
        .add_candidate(movie_candidate(969681, "蜘蛛侠：崭新之日", 2026));
    h.metadata
        .set_details(969681, details("蜘蛛侠：崭新之日", 2026));
    let search_meta = metadata::manual_search(
        &h.ports,
        &ManualSearchRequest {
            file_id: v2.id.clone(),
            query: "蜘蛛侠".into(),
        },
    )
    .await
    .unwrap();
    assert!(search_meta.metadata_error.is_none());
    let candidate = search_meta
        .metadata
        .iter()
        .find(|item| item.tmdb_id == 969681)
        .expect("在线搜索应返回匹配候选");
    assert_eq!(candidate.match_kind, "前缀匹配");
    assert!(candidate.title.contains("蜘蛛侠"));

    let request = MatchConfirmRequest {
        file_id: v2.id.clone(),
        tmdb_id: candidate.tmdb_id,
        kind: candidate.kind,
        title: candidate.title.clone(),
        original_title: candidate.original_title.clone(),
        year: candidate.year,
    };
    metadata::preview(&h.ports, &request).await.unwrap();
    metadata::confirm(&h.ports, &request).await.unwrap();
    h.settle().await;
    let bound = library::detail(&h.ports, &v2_item).await.unwrap();
    assert_eq!(bound.card.match_state, MatchState::Manual);
    assert_eq!(bound.tmdb_id, Some(969681));

    // 3) 本地视频资源复用：对 v1 搜索“蜘蛛侠”能找到已绑定元数据的 v2，并复用其绑定完成匹配。
    let reuse = metadata::manual_search(
        &h.ports,
        &ManualSearchRequest {
            file_id: v1.id.clone(),
            query: "蜘蛛侠".into(),
        },
    )
    .await
    .unwrap();
    let bound_video = reuse
        .local_videos
        .iter()
        .find(|video| video.file_id == v2.id)
        .expect("本地资源搜索应返回已绑定的 v2");
    assert_eq!(bound_video.tmdb_id, Some(969681));
    assert_eq!(
        bound_video.metadata_title.as_deref(),
        Some("蜘蛛侠：崭新之日")
    );
    assert!(!bound_video.is_current);

    let reuse_request = MatchConfirmRequest {
        file_id: v1.id.clone(),
        tmdb_id: bound_video.tmdb_id.unwrap(),
        kind: bound_video.kind.unwrap(),
        title: bound_video.metadata_title.clone().unwrap(),
        original_title: bound_video.metadata_original_title.clone(),
        year: bound_video.metadata_year,
    };
    metadata::confirm(&h.ports, &reuse_request).await.unwrap();
    h.settle().await;
    let v1_after = h.file_by_name("v1.mp4").await;
    let v1_detail = library::detail(&h.ports, &v1_after.item_id.clone().unwrap())
        .await
        .unwrap();
    assert_eq!(v1_detail.tmdb_id, Some(969681));
    assert_eq!(v1_detail.card.match_state, MatchState::Manual);
    let _ = v1_item;
}
