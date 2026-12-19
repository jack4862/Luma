//! G0 播放表面真机 Spike（默认忽略，需要真实 mpv 与桌面会话）。
//!
//! 运行：
//! ```text
//! $env:LUMA_BIN_DIR="$env:TEMP\luma-tools\mpv"   # 含 mpv.exe / ffmpeg.exe / ffprobe.exe
//! cargo test -p luma-adapters --test mpv_spike -- --ignored --nocapture --test-threads=1
//! ```
//! 测量结果以 `MEASURE key=value` 行输出，供 ADR-007 与测试报告引用。

mod common;

use common::*;
use luma_adapters::MpvAdapter;
use luma_domain::playback::{PlaybackEvent, PlaybackState};
use luma_ipc::PlaybackCommand;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const MEDIA_NAME: &str = "spike.mp4";

fn bin_dir() -> Option<PathBuf> {
    std::env::var("LUMA_BIN_DIR")
        .ok()
        .map(PathBuf::from)
        .filter(|p| p.join("mpv.exe").is_file())
}

fn ensure_media(bin: &Path) -> Option<PathBuf> {
    // 允许用现成样本（例如 1080p 合成片）覆盖默认的 640x360 合成片。
    if let Ok(custom) = std::env::var("LUMA_SPIKE_MEDIA") {
        let path = PathBuf::from(custom);
        if path.is_file() {
            return Some(path);
        }
    }
    let out = std::env::temp_dir().join("luma-spike").join(MEDIA_NAME);
    if out.is_file() {
        return Some(out);
    }
    std::fs::create_dir_all(out.parent()?).ok()?;
    let ffmpeg = bin.join("ffmpeg.exe");
    if !ffmpeg.is_file() {
        return None;
    }
    let status = Command::new(&ffmpeg)
        .args([
            "-y",
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=640x360:rate=24",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=10",
            "-t",
            "10",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
            "-shortest",
        ])
        .arg(&out)
        .status()
        .ok()?;
    if status.success() && out.is_file() {
        Some(out)
    } else {
        None
    }
}

fn count_mpv() -> usize {
    let output = Command::new("tasklist")
        .args(["/FI", "IMAGENAME eq mpv.exe", "/NH"])
        .output();
    match output {
        Ok(out) => String::from_utf8_lossy(&out.stdout)
            .lines()
            .filter(|l| l.to_lowercase().contains("mpv.exe"))
            .count(),
        Err(_) => 0,
    }
}

fn kill_all_mpv() {
    let _ = Command::new("taskkill")
        .args(["/F", "/IM", "mpv.exe"])
        .output();
}

async fn wait_until<F: FnMut() -> bool>(mut cond: F, timeout: Duration, what: &str) -> Duration {
    let start = Instant::now();
    while start.elapsed() < timeout {
        if cond() {
            return start.elapsed();
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("等待超时（{}ms）：{what}", timeout.as_millis());
}

async fn spike_harness() -> Option<(Harness, String)> {
    let bin = bin_dir()?;
    let media = ensure_media(&bin)?;
    let adapter = Arc::new(MpvAdapter::new(bin.join("mpv.exe")));
    let h = Harness::with_player(adapter).await;

    let target = h.media_root.join(MEDIA_NAME);
    std::fs::copy(&media, &target).ok()?;
    h.add_source_and_scan().await;
    let file = h.file_by_name(MEDIA_NAME).await;
    Some((h, file.id))
}

type EventLog = Arc<Mutex<Vec<(Instant, PlaybackEvent)>>>;

fn collector() -> (EventLog, luma_application::ports::PlaybackSubscriber) {
    let events = Arc::new(Mutex::new(Vec::new()));
    let sink = events.clone();
    let subscriber: luma_application::ports::PlaybackSubscriber =
        Arc::new(move |event: PlaybackEvent| sink.lock().unwrap().push((Instant::now(), event)));
    (events, subscriber)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "需要真实 mpv 二进制与桌面会话"]
async fn g0_启动握手首帧位置事件与窗口几何() {
    let Some((h, file_id)) = spike_harness().await else {
        println!("SKIP：未找到 LUMA_BIN_DIR 或无法生成测试媒体");
        return;
    };

    let t0 = Instant::now();
    let receipt = h.playback.play(&file_id, None).await.expect("启动播放");
    let load_ms = t0.elapsed().as_millis();
    println!("MEASURE load_ms={load_ms}");
    assert!(load_ms < 8_000, "启动到握手完成应在 8 秒内");

    let (events, subscriber) = collector();
    h.playback
        .subscribe(&receipt.session_id, subscriber)
        .unwrap();

    let loaded = wait_until(
        || {
            h.playback
                .snapshot(&receipt.session_id)
                .map(|s| s.file_loaded)
                .unwrap_or(false)
        },
        Duration::from_secs(15),
        "file-loaded",
    )
    .await;
    let file_loaded_ms = t0.elapsed().as_millis();
    wait_until(
        || {
            h.playback
                .snapshot(&receipt.session_id)
                .map(|s| s.vo_configured)
                .unwrap_or(false)
        },
        Duration::from_secs(15),
        "vo-configured",
    )
    .await;
    let vo_configured_ms = t0.elapsed().as_millis();
    wait_until(
        || {
            h.playback
                .snapshot(&receipt.session_id)
                .map(|s| s.position_ms > 0)
                .unwrap_or(false)
        },
        Duration::from_secs(15),
        "首个位置事件",
    )
    .await;
    let first_position_ms = t0.elapsed().as_millis();
    let _ = loaded;
    println!("MEASURE load_ms={load_ms}");
    println!("MEASURE file_loaded_ms={file_loaded_ms}");
    println!("MEASURE vo_configured_ms={vo_configured_ms}");
    println!("MEASURE first_position_ms={first_position_ms}");

    // 位置事件：5 秒内的数量、间隔与单调性。
    let window = Duration::from_secs(5);
    tokio::time::sleep(window).await;
    let collected = events.lock().unwrap().clone();
    let positions: Vec<(Duration, i64)> = collected
        .iter()
        .filter_map(|(at, event)| match event {
            PlaybackEvent::Position { position_ms, .. } => {
                Some((at.duration_since(t0), *position_ms))
            }
            _ => None,
        })
        .collect();
    assert!(!positions.is_empty(), "应收到位置事件");
    let monotonic = positions.windows(2).all(|w| w[1].1 >= w[0].1);
    let max_gap = positions
        .windows(2)
        .map(|w| w[1].0.saturating_sub(w[0].0))
        .max()
        .unwrap_or_default();
    println!("MEASURE position_events_5s={}", positions.len());
    println!("MEASURE position_max_gap_ms={}", max_gap.as_millis());
    println!("MEASURE position_monotonic={monotonic}");
    assert!(monotonic, "位置事件应单调递增");
    assert!(max_gap < Duration::from_millis(1500), "位置事件间隔过大");

    let snapshot = h.playback.snapshot(&receipt.session_id).unwrap();
    println!("MEASURE duration_ms={:?}", snapshot.duration_ms);
    println!("MEASURE tracks={}", snapshot.tracks.len());
    assert_eq!(snapshot.state, PlaybackState::Playing);
    assert!(snapshot.duration_ms.unwrap_or(0) > 0);

    // 窗口几何：控制层窗口需要按物理像素对齐。
    let rect = h
        .ports
        .player
        .window_rect(&receipt.session_id)
        .await
        .unwrap()
        .expect("应能取到 mpv 窗口矩形");
    println!(
        "MEASURE window_rect={}x{}+{}+{}",
        rect.width, rect.height, rect.x, rect.y
    );
    assert!(rect.width > 0 && rect.height > 0);

    // 跳转（回跳到 1 秒处，验证命令生效而不是被播放头掩盖）与暂停/恢复。
    let seek_at = Instant::now();
    h.playback
        .command(
            &receipt.session_id,
            PlaybackCommand::Seek { position_ms: 1_000 },
        )
        .await
        .unwrap();
    wait_until(
        || {
            h.playback
                .snapshot(&receipt.session_id)
                .map(|s| (900..=3_000).contains(&s.position_ms))
                .unwrap_or(false)
        },
        Duration::from_secs(5),
        "seek 回跳",
    )
    .await;
    println!("MEASURE seek_back_ms={}", seek_at.elapsed().as_millis());

    h.playback
        .command(&receipt.session_id, PlaybackCommand::Pause)
        .await
        .unwrap();
    wait_until(
        || {
            h.playback
                .snapshot(&receipt.session_id)
                .map(|s| s.paused)
                .unwrap_or(false)
        },
        Duration::from_secs(5),
        "暂停",
    )
    .await;
    h.playback
        .command(&receipt.session_id, PlaybackCommand::Play)
        .await
        .unwrap();
    wait_until(
        || {
            h.playback
                .snapshot(&receipt.session_id)
                .map(|s| !s.paused)
                .unwrap_or(false)
        },
        Duration::from_secs(5),
        "恢复",
    )
    .await;

    h.playback.stop(&receipt.session_id).await.unwrap();
    assert!(h.playback.active().is_none());
    assert_eq!(count_mpv(), 0, "停止后不应残留 mpv 进程");
    println!("MEASURE stop_clean=true");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "需要真实 mpv 二进制与桌面会话"]
async fn g0_全屏切换与窗口矩形变化() {
    let Some((h, file_id)) = spike_harness().await else {
        println!("SKIP：未找到 LUMA_BIN_DIR 或无法生成测试媒体");
        return;
    };

    let receipt = h.playback.play(&file_id, None).await.expect("启动播放");
    wait_until(
        || {
            h.playback
                .snapshot(&receipt.session_id)
                .map(|s| s.file_loaded)
                .unwrap_or(false)
        },
        Duration::from_secs(15),
        "file-loaded",
    )
    .await;

    // 窗口可能比 file-loaded 稍晚出现。
    tokio::time::sleep(Duration::from_millis(500)).await;
    println!(
        "MEASURE windowed_alive={} mpv_processes={}",
        h.ports.player.is_alive(&receipt.session_id),
        count_mpv()
    );
    let windowed = h
        .ports
        .player
        .window_rect(&receipt.session_id)
        .await
        .unwrap()
        .expect("窗口矩形");

    h.playback
        .command(
            &receipt.session_id,
            PlaybackCommand::SetFullscreen { fullscreen: true },
        )
        .await
        .unwrap();
    let fs_elapsed = wait_until(
        || {
            h.playback
                .snapshot(&receipt.session_id)
                .map(|s| s.fullscreen)
                .unwrap_or(false)
        },
        Duration::from_secs(5),
        "进入全屏",
    )
    .await;
    tokio::time::sleep(Duration::from_millis(400)).await;
    let fullscreen = h
        .ports
        .player
        .window_rect(&receipt.session_id)
        .await
        .unwrap()
        .expect("全屏矩形");

    println!(
        "MEASURE windowed_rect={}x{}+{}+{}",
        windowed.width, windowed.height, windowed.x, windowed.y
    );
    println!(
        "MEASURE fullscreen_rect={}x{}+{}+{}",
        fullscreen.width, fullscreen.height, fullscreen.x, fullscreen.y
    );
    println!("MEASURE enter_fullscreen_ms={}", fs_elapsed.as_millis());
    assert!(
        fullscreen.width >= windowed.width && fullscreen.height >= windowed.height,
        "全屏矩形不应小于窗口化矩形"
    );

    h.playback
        .command(
            &receipt.session_id,
            PlaybackCommand::SetFullscreen { fullscreen: false },
        )
        .await
        .unwrap();
    wait_until(
        || {
            !h.playback
                .snapshot(&receipt.session_id)
                .map(|s| s.fullscreen)
                .unwrap_or(true)
        },
        Duration::from_secs(5),
        "退出全屏",
    )
    .await;
    tokio::time::sleep(Duration::from_millis(400)).await;
    let back = h
        .ports
        .player
        .window_rect(&receipt.session_id)
        .await
        .unwrap()
        .expect("恢复窗口矩形");
    println!(
        "MEASURE restored_rect={}x{}+{}+{}",
        back.width, back.height, back.x, back.y
    );

    h.playback.stop(&receipt.session_id).await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "需要真实 mpv 二进制与桌面会话"]
async fn g0_崩溃后自动恢复两次第三次失败() {
    let Some((h, file_id)) = spike_harness().await else {
        println!("SKIP：未找到 LUMA_BIN_DIR 或无法生成测试媒体");
        return;
    };

    let receipt = h.playback.play(&file_id, None).await.expect("启动播放");
    let (events, subscriber) = collector();
    h.playback
        .subscribe(&receipt.session_id, subscriber)
        .unwrap();
    wait_until(
        || {
            h.playback
                .snapshot(&receipt.session_id)
                .map(|s| s.position_ms > 0)
                .unwrap_or(false)
        },
        Duration::from_secs(15),
        "起播",
    )
    .await;

    assert_eq!(count_mpv(), 1, "应有且只有一个 mpv 进程");

    // 第一次与第二次：自动恢复并保留位置。
    for round in 1..=2u32 {
        let before = h
            .playback
            .snapshot(&receipt.session_id)
            .unwrap()
            .position_ms;
        let killed = Instant::now();
        kill_all_mpv();
        wait_until(
            || h.counter_now("mpv_crashes") == round as i64,
            Duration::from_secs(10),
            "崩溃检测",
        )
        .await;
        wait_until(
            || {
                h.playback
                    .active()
                    .map(|s| s.generation == (round as i64) + 1)
                    .unwrap_or(false)
                    && h.playback
                        .snapshot(&receipt.session_id)
                        .map(|s| s.file_loaded)
                        .unwrap_or(false)
            },
            Duration::from_secs(20),
            "恢复完成",
        )
        .await;
        let recovered = killed.elapsed();
        let after = h
            .playback
            .snapshot(&receipt.session_id)
            .unwrap()
            .position_ms;
        println!(
            "MEASURE recovery{round}_ms={} position_before={before} position_after={after}",
            recovered.as_millis()
        );
        assert!(after + 3_000 >= before, "恢复后位置不应回到片头");
    }

    // 第三次：停止自动恢复并给出可行动错误。
    kill_all_mpv();
    wait_until(
        || {
            h.playback
                .snapshot(&receipt.session_id)
                .map(|s| s.state == PlaybackState::Failed)
                .unwrap_or(false)
        },
        Duration::from_secs(15),
        "恢复失败",
    )
    .await;
    let has_error = events.lock().unwrap().iter().any(|(_, e)| {
        matches!(e, PlaybackEvent::Error { code, .. } if *code == luma_domain::error::ErrorCode::MpvCrashed)
    });
    println!("MEASURE recovery_failed_event={has_error}");
    println!("MEASURE mpv_crashes={}", h.counter("mpv_crashes").await);
    println!(
        "MEASURE mpv_recoveries={}",
        h.counter("mpv_recoveries").await
    );
    assert!(has_error, "第三次崩溃必须给出错误事件");
    assert_eq!(h.counter("mpv_crashes").await, 3);
    assert_eq!(h.counter("mpv_recoveries").await, 2);
    assert_eq!(count_mpv(), 0, "失败后不应残留 mpv 进程");
}
