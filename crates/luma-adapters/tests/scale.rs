//! G4 规模基准（默认忽略）：10k 作品 / 20k 文件 / 10k 进度 / 10k AI 片段。
//!
//! 运行：`cargo test --release -p luma-adapters --test scale -- --ignored --nocapture`
//! 口径与方案 §11.2 一致：只统计 SQL 执行 + 序列化，不含网络与图片；结果以 `MEASURE` 行输出。

mod common;

use common::*;
use luma_application::ports::NewChunk;
use luma_application::records::{now_ms, MatchApply, ScannedFile};
use luma_application::{library, search};
use luma_domain::scoring::{CandidateKind, MatchState};
use luma_domain::tokenizer::build_search_text;
use luma_ipc::{LibraryQuery, SearchRequest, SortKey};
use std::time::Instant;

const ITEMS: usize = 10_000;
const FILES: usize = 20_000;
const BATCH: usize = 500;

fn percentile(mut values: Vec<f64>, p: f64) -> f64 {
    values.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let idx = ((values.len() as f64) * p).ceil() as usize;
    values[idx.saturating_sub(1).min(values.len() - 1)]
}

fn report(name: &str, values: &[f64]) {
    let median = percentile(values.to_vec(), 0.5);
    let p95 = percentile(values.to_vec(), 0.95);
    let max = values.iter().cloned().fold(0.0, f64::max);
    println!(
        "MEASURE {name} n={} median_ms={median:.2} p95_ms={p95:.2} max_ms={max:.2}",
        values.len()
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "规模基准：10k 作品 / 20k 文件，耗时数十秒"]
async fn g4_万级库查询检索与重复扫描() {
    let h = Harness::new().await;
    let root = Harness::path_str(&h.media_root);
    let source = luma_application::library::add_source(&h.ports, &root)
        .await
        .unwrap();
    let scan_id = h.ports.files.create_scan(&source.id, "full").await.unwrap();

    // 1) 20k 文件按 500 行一批写入，统计批量 upsert 延迟。
    let mut batch_ms = Vec::new();
    let mut batch = Vec::with_capacity(BATCH);
    for i in 0..FILES {
        let path = format!("{root}\\bench\\{i:05}.mkv");
        batch.push(ScannedFile {
            path: path.clone(),
            normalized_path: path.to_lowercase(),
            size_bytes: 1_000_000 + i as i64,
            mtime_ns: 1,
            volume_serial: None,
            file_index: None,
        });
        if batch.len() == BATCH || i + 1 == FILES {
            let started = Instant::now();
            let (added, updated) = h
                .ports
                .files
                .upsert_seen(&source.id, &scan_id, &batch)
                .await
                .unwrap();
            batch_ms.push(started.elapsed().as_secs_f64() * 1000.0);
            assert_eq!((added, updated), (batch.len() as i64, 0));
            batch.clear();
        }
    }
    report("upsert_batch_500", &batch_ms);
    assert_eq!(
        h.ports.files.count_for_source(&source.id).await.unwrap(),
        FILES as i64
    );

    // 2) 每两个文件绑定到同一个作品：10k 作品。
    let rows = sqlx::query("SELECT id FROM media_files ORDER BY path")
        .fetch_all(h.store.reader())
        .await
        .unwrap();
    let file_ids: Vec<String> = {
        use sqlx::Row;
        rows.iter().map(|r| r.get::<String, _>(0)).collect()
    };
    assert_eq!(file_ids.len(), FILES);

    let mut item_ids = Vec::with_capacity(ITEMS);
    for (i, file_id) in file_ids.iter().enumerate() {
        let n = i / 2;
        let year = 1980 + (n % 45) as i32;
        let title = format!("基准影片 {n:05}");
        let item_id = h
            .ports
            .items
            .apply_match(&MatchApply {
                file_id: file_id.clone(),
                tmdb_id: 100_000 + n as i64,
                kind: CandidateKind::Movie,
                title: title.clone(),
                original_title: None,
                year: Some(year),
                season: None,
                episode: None,
                match_state: Some(MatchState::Auto),
                match_score: Some(0.95),
                details: Some(details(&title, year)),
                manual: false,
            })
            .await
            .unwrap();
        if i % 2 == 0 {
            item_ids.push(item_id);
        } else {
            assert_eq!(item_id, item_ids[n], "第二个文件应绑定到同一作品");
        }
    }
    assert_eq!(item_ids.len(), ITEMS);

    // 3) 进度与字幕片段。
    let now = now_ms();
    for (n, item_id) in item_ids.iter().enumerate() {
        h.ports
            .progress
            .upsert(
                item_id,
                10_000 + (n * 37 % 500_000) as i64,
                Some(600_000),
                false,
                now,
            )
            .await
            .unwrap();
        let text = format!("第{n}句：潮汐之后他离开了港口，基准影片的故事。");
        h.ports
            .chunks
            .replace_chunks(
                item_id,
                &file_ids[n * 2],
                "transcript",
                "baseline",
                "v1",
                &[NewChunk {
                    source_kind: "transcript".into(),
                    start_ms: 0,
                    end_ms: 3_000,
                    text: text.clone(),
                    summary: String::new(),
                    search_text: build_search_text(&text),
                    model_id: "baseline".into(),
                    model_hash: "baseline".into(),
                    prompt_version: "v1".into(),
                }],
            )
            .await
            .unwrap();
    }
    let (chunk_count, item_count) = h.ports.chunks.stats().await.unwrap();
    println!(
        "MEASURE dataset items={} chunks={chunk_count} progress={item_count}",
        ITEMS
    );

    // 4) 媒体库分页：四种排序各连续翻 20 页（每页 50）。默认排序是 UpdatedAtDesc。
    for (name, sort) in [
        ("library_query_page50_updated_desc", SortKey::UpdatedAtDesc),
        ("library_query_page50_title_asc", SortKey::TitleAsc),
        ("library_query_page50_year_desc", SortKey::YearDesc),
        (
            "library_query_page50_last_watched",
            SortKey::LastWatchedDesc,
        ),
    ] {
        let mut page_ms = Vec::new();
        let mut cursor: Option<String> = None;
        let mut seen = 0usize;
        for _ in 0..20 {
            let started = Instant::now();
            let page = library::query(
                &h.ports,
                &LibraryQuery {
                    kind: None,
                    match_state: None,
                    source_id: None,
                    query: None,
                    sort,
                    cursor: cursor.clone(),
                    limit: Some(50),
                },
            )
            .await
            .unwrap();
            page_ms.push(started.elapsed().as_secs_f64() * 1000.0);
            seen += page.items.len();
            cursor = page.next_cursor;
            if cursor.is_none() {
                break;
            }
        }
        assert!(seen > 0);
        report(name, &page_ms);
    }

    // 5) 继续观看与详情。
    let mut cw_ms = Vec::new();
    for _ in 0..20 {
        let started = Instant::now();
        let _ = library::continue_watching(&h.ports, 12).await.unwrap();
        cw_ms.push(started.elapsed().as_secs_f64() * 1000.0);
    }
    report("continue_watching", &cw_ms);

    let mut detail_ms = Vec::new();
    for n in (0..ITEMS).step_by(500) {
        let started = Instant::now();
        let _ = library::detail(&h.ports, &item_ids[n]).await.unwrap();
        detail_ms.push(started.elapsed().as_secs_f64() * 1000.0);
    }
    report("media_detail", &detail_ms);

    // 6) 词法检索（命中 10k 片段中的相关行）。
    let mut search_ms = Vec::new();
    for _ in 0..20 {
        let started = Instant::now();
        let page = search::search(
            &h.ports,
            &SearchRequest {
                query: "潮汐".into(),
                kind: None,
                year: None,
                item_id: None,
                source_id: None,
                cursor: None,
                limit: Some(20),
            },
        )
        .await
        .unwrap();
        search_ms.push(started.elapsed().as_secs_f64() * 1000.0);
        assert!(!page.items.is_empty());
    }
    report("lex_search", &search_ms);

    // 7) 重复扫描：不产生重复行，也不产生新增/更新。
    let rescan_id = h.ports.files.create_scan(&source.id, "full").await.unwrap();
    let mut rescan_ms = Vec::new();
    let mut batch = Vec::with_capacity(BATCH);
    for i in 0..FILES {
        let path = format!("{root}\\bench\\{i:05}.mkv");
        batch.push(ScannedFile {
            path: path.clone(),
            normalized_path: path.to_lowercase(),
            size_bytes: 1_000_000 + i as i64,
            mtime_ns: 1,
            volume_serial: None,
            file_index: None,
        });
        if batch.len() == BATCH || i + 1 == FILES {
            let started = Instant::now();
            let (added, updated) = h
                .ports
                .files
                .upsert_seen(&source.id, &rescan_id, &batch)
                .await
                .unwrap();
            rescan_ms.push(started.elapsed().as_secs_f64() * 1000.0);
            assert_eq!((added, updated), (0, 0), "重复扫描不应新增或更新");
            batch.clear();
        }
    }
    report("rescan_batch_500", &rescan_ms);
    assert_eq!(
        h.ports.files.count_for_source(&source.id).await.unwrap(),
        FILES as i64
    );
    println!("MEASURE rescan_duplicates=0");
}
