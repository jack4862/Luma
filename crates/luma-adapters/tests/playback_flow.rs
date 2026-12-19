//! G1/G2 集成测试：播放会话、进度落盘、续播、崩溃恢复与事件代次。

mod common;

use common::*;
use luma_application::records::JobSpec;
use luma_domain::error::ErrorCode;
use luma_domain::parser::parse_file_name;
use luma_domain::playback::{EndReason, PlaybackEvent, PlaybackSignal, PlaybackState};
use luma_ipc::PlaybackCommand;
use sqlx::Row;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const MOVIE_FILE: &str = "The.Matrix.1999.1080p.BluRay.x264.mkv";
const EPISODE_FILE: &str = "Tides.S01E02.1080p.WEB-DL.mkv";

async fn playback_harness() -> (Harness, String, String) {
    let h = Harness::new().await;
    let movie = parse_file_name(MOVIE_FILE, None, None);
    h.metadata
        .add_candidate(movie_candidate(603, &movie.title, 1999));
    h.metadata.set_details(603, details(&movie.title, 1999));
    let episode = parse_file_name(EPISODE_FILE, None, None);
    h.metadata.add_candidate(series_candidate(
        9001,
        &episode.title,
        episode.year,
        vec![1, 2],
    ));
    h.metadata.set_details(9001, details(&episode.title, 2019));

    h.write_media(MOVIE_FILE, b"movie-bytes");
    h.write_media(EPISODE_FILE, b"episode-bytes");
    h.add_source_and_scan().await;

    let file = h.file_by_name(MOVIE_FILE).await;
    let item_id = file.item_id.clone().unwrap();
    (h, file.id, item_id)
}

fn collector() -> (
    Arc<Mutex<Vec<PlaybackEvent>>>,
    luma_application::ports::PlaybackSubscriber,
) {
    let events = Arc::new(Mutex::new(Vec::new()));
    let sink = events.clone();
    let subscriber: luma_application::ports::PlaybackSubscriber =
        Arc::new(move |event: PlaybackEvent| sink.lock().unwrap().push(event));
    (events, subscriber)
}

async fn wait_for<F: FnMut() -> bool>(mut cond: F, timeout: Duration, what: &str) {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if cond() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("等待超时：{what}");
}

#[tokio::test]
async fn 播放进度落盘续播并按完成度重置() {
    let (h, file_id, item_id) = playback_harness().await;

    let receipt = h.playback.play(&file_id, None).await.unwrap();
    assert_eq!(receipt.resume_ms, 0);
    assert_eq!(receipt.generation, 1);
    assert_eq!(receipt.initial.state, PlaybackState::Launching);

    let (events, subscriber) = collector();
    let snapshot = h
        .playback
        .subscribe(&receipt.session_id, subscriber)
        .unwrap();
    assert_eq!(snapshot.state, PlaybackState::Launching);

    h.player.emit(PlaybackSignal::FileLoaded);
    h.player.emit(PlaybackSignal::Duration {
        duration_ms: Some(600_000),
    });
    h.player.emit(PlaybackSignal::Position {
        position_ms: 120_000,
    });

    let live = h.playback.snapshot(&receipt.session_id).unwrap();
    assert_eq!(live.state, PlaybackState::Playing);
    assert_eq!(live.position_ms, 120_000);
    assert_eq!(live.duration_ms, Some(600_000));

    // 控制命令带代次下发到播放器端口。
    let ack = h
        .playback
        .command(
            &receipt.session_id,
            PlaybackCommand::Seek {
                position_ms: 300_000,
            },
        )
        .await
        .unwrap();
    assert!(ack.accepted);
    assert_eq!(ack.generation, 1);
    let commands = h.player.commands();
    assert!(commands
        .iter()
        .any(|(_, gen, cmd)| *gen == 1 && matches!(cmd, luma_application::ports::PlayerCommand::Seek { position_ms } if *position_ms == 300_000)));

    h.playback.stop(&receipt.session_id).await.unwrap();
    let progress = h.ports.progress.get(&item_id).await.unwrap().unwrap();
    assert_eq!(progress.position_ms, 120_000);
    assert_eq!(progress.duration_ms, Some(600_000));
    assert!(!progress.completed);

    let row =
        sqlx::query("SELECT state, exit_kind, checkpoint_ms FROM playback_sessions WHERE id = ?")
            .bind(&receipt.session_id)
            .fetch_one(h.store.reader())
            .await
            .unwrap();
    assert_eq!(row.try_get::<String, _>("state").unwrap(), "ended");
    assert_eq!(row.try_get::<String, _>("exit_kind").unwrap(), "graceful");
    assert_eq!(row.try_get::<i64, _>("checkpoint_ms").unwrap(), 120_000);

    let collected = events.lock().unwrap().clone();
    assert!(collected.iter().any(|e| matches!(
        e,
        PlaybackEvent::Ended {
            reason: EndReason::Stopped,
            ..
        }
    )));
    assert!(h.playback.active().is_none());
    assert_eq!(h.player.stops(), 1);

    // 续播：从上次位置开始。
    let resumed = h.playback.play(&file_id, None).await.unwrap();
    assert_eq!(resumed.resume_ms, 120_000);
    h.player.emit(PlaybackSignal::Duration {
        duration_ms: Some(600_000),
    });
    h.player.emit(PlaybackSignal::Position {
        position_ms: 570_000,
    });
    h.playback.stop(&resumed.session_id).await.unwrap();

    let done = h.ports.progress.get(&item_id).await.unwrap().unwrap();
    assert!(done.completed, "95% 位置应判定为已完成");

    // 已完成的媒体从头播放。
    let again = h.playback.play(&file_id, None).await.unwrap();
    assert_eq!(again.resume_ms, 0);
    h.playback.stop(&again.session_id).await.unwrap();
}

#[tokio::test]
async fn 崩溃后自动恢复两次并保留位置第三次给出错误() {
    let (h, file_id, _) = playback_harness().await;
    let receipt = h.playback.play(&file_id, None).await.unwrap();
    let (events, subscriber) = collector();
    h.playback
        .subscribe(&receipt.session_id, subscriber)
        .unwrap();

    h.player.emit(PlaybackSignal::FileLoaded);
    h.player.emit(PlaybackSignal::Position {
        position_ms: 30_000,
    });

    // 第一次崩溃：1 秒退避后以代次 2 重启，并从最新位置继续。
    h.player.emit(PlaybackSignal::Crash);
    wait_for(
        || h.player.loads().len() >= 2,
        Duration::from_secs(5),
        "第一次恢复",
    )
    .await;
    let second = h.player.loads()[1].clone();
    assert_eq!(second.generation, 2);
    assert_eq!(second.options.start_ms, 30_000, "恢复必须保留播放位置");

    // 恢复后旧代次信号必须被丢弃。
    h.player.emit_as(
        1,
        PlaybackSignal::Position {
            position_ms: 999_000,
        },
    );
    assert_eq!(
        h.playback
            .snapshot(&receipt.session_id)
            .unwrap()
            .position_ms,
        30_000
    );

    // 第二次崩溃：4 秒退避后以代次 3 重启。
    h.player.emit(PlaybackSignal::Crash);
    wait_for(
        || h.player.loads().len() >= 3,
        Duration::from_secs(10),
        "第二次恢复",
    )
    .await;
    assert_eq!(h.player.loads()[2].generation, 3);

    // 第三次崩溃：停止自动恢复并给出可行动错误。
    h.player.emit(PlaybackSignal::Crash);
    wait_for(
        || {
            events.lock().unwrap().iter().any(|e| {
                matches!(e, PlaybackEvent::Error { code, .. } if *code == ErrorCode::MpvCrashed)
            })
        },
        Duration::from_secs(5),
        "恢复失败事件",
    )
    .await;

    let state = h.playback.snapshot(&receipt.session_id).unwrap();
    assert_eq!(state.state, PlaybackState::Failed);
    let row = sqlx::query("SELECT state, exit_kind FROM playback_sessions WHERE id = ?")
        .bind(&receipt.session_id)
        .fetch_one(h.store.reader())
        .await
        .unwrap();
    assert_eq!(row.try_get::<String, _>("state").unwrap(), "crashed");
    assert_eq!(row.try_get::<String, _>("exit_kind").unwrap(), "crashed");
    assert_eq!(h.counter("mpv_crashes").await, 3);
    assert_eq!(h.counter("mpv_recoveries").await, 2);
    assert_eq!(h.player.loads().len(), 3, "第三次崩溃后不再重启");
    let collected = events.lock().unwrap().clone();
    assert!(
        collected
            .iter()
            .any(|e| matches!(e, PlaybackEvent::Snapshot { state, .. } if state.state == PlaybackState::Recovering)),
        "自动恢复期间必须广播 recovering 状态，UI 才能显示恢复提示而非终态面板"
    );
    let errors = collected
        .iter()
        .filter(|e| matches!(e, PlaybackEvent::Error { .. }))
        .count();
    assert_eq!(errors, 1, "只有第三次失败才应给出终态错误");
}

#[tokio::test]
async fn 到达片尾发出结束事件并完成进度落盘() {
    let (h, file_id, item_id) = playback_harness().await;
    let receipt = h.playback.play(&file_id, None).await.unwrap();
    let (events, subscriber) = collector();
    h.playback
        .subscribe(&receipt.session_id, subscriber)
        .unwrap();
    h.player.emit(PlaybackSignal::FileLoaded);
    h.player.emit(PlaybackSignal::Duration {
        duration_ms: Some(20_000),
    });
    h.player.emit(PlaybackSignal::Position {
        position_ms: 19_917,
    });
    h.player.emit(PlaybackSignal::EofReached { reached: true });

    wait_for(
        || {
            events.lock().unwrap().iter().any(|e| {
                matches!(
                    e,
                    PlaybackEvent::Ended {
                        reason: EndReason::Eof,
                        ..
                    }
                )
            })
        },
        Duration::from_secs(3),
        "片尾 Ended(Eof) 事件",
    )
    .await;
    let snapshot = h.playback.snapshot(&receipt.session_id).unwrap();
    assert_eq!(snapshot.state, PlaybackState::Ended);
    assert!(snapshot.eof_reached);
    assert_eq!(snapshot.position_ms, 19_917);

    // 结束事件同时触发落盘与已完成标记（不再只依赖 2 秒检查点）。
    let mut persisted = false;
    for _ in 0..80 {
        tokio::time::sleep(Duration::from_millis(25)).await;
        let progress =
            sqlx::query("SELECT completed, position_ms FROM playback_progress WHERE item_id = ?")
                .bind(&item_id)
                .fetch_optional(h.store.reader())
                .await
                .unwrap();
        if let Some(row) = progress {
            let completed: i64 = row.try_get("completed").unwrap();
            let position: i64 = row.try_get("position_ms").unwrap();
            if completed == 1 && position == 19_917 {
                persisted = true;
                break;
            }
        }
    }
    assert!(
        persisted,
        "片尾应在 2 秒内完成进度落盘（不再只依赖 2 秒检查点）"
    );
    let session_row = sqlx::query("SELECT state, exit_kind FROM playback_sessions WHERE id = ?")
        .bind(&receipt.session_id)
        .fetch_one(h.store.reader())
        .await
        .unwrap();
    assert_eq!(session_row.try_get::<String, _>("state").unwrap(), "ended");
    assert_eq!(
        session_row.try_get::<String, _>("exit_kind").unwrap(),
        "graceful"
    );

    // 结束后面板出现“重播”：重播从 0 开始新会话。
    let replay = h.playback.play(&file_id, Some(0)).await.unwrap();
    assert_eq!(replay.resume_ms, 0);
    assert_ne!(replay.session_id, receipt.session_id);
}

#[tokio::test]
async fn 切换媒体先结束旧会话且未绑定作品的文件不可播放() {
    let (h, movie_file_id, _) = playback_harness().await;
    let episode_file = h.file_by_name(EPISODE_FILE).await;

    let first = h.playback.play(&movie_file_id, None).await.unwrap();
    let second = h.playback.play(&episode_file.id, None).await.unwrap();
    assert_ne!(first.session_id, second.session_id);

    let old = sqlx::query("SELECT state, exit_kind FROM playback_sessions WHERE id = ?")
        .bind(&first.session_id)
        .fetch_one(h.store.reader())
        .await
        .unwrap();
    assert_eq!(old.try_get::<String, _>("state").unwrap(), "ended");
    assert_eq!(h.player.stops(), 1);
    assert_eq!(
        h.playback.active().map(|s| s.session_id),
        Some(second.session_id.clone())
    );

    h.playback.stop(&second.session_id).await.unwrap();

    // 清除绑定后文件不再关联作品：播放必须被拒绝。
    luma_application::metadata::clear(&h.ports, &episode_file.id)
        .await
        .unwrap();
    let err = h.playback.play(&episode_file.id, None).await.unwrap_err();
    assert_eq!(err.code().as_str(), "NOT_FOUND");
    assert!(h.playback.active().is_none());
}

#[tokio::test]
async fn 缺失文件与未知文件都不会创建播放会话() {
    let (h, movie_file_id, _) = playback_harness().await;

    let missing = h
        .ports
        .jobs
        .enqueue(JobSpec::new("noop", "noop", serde_json::json!({}), 0))
        .await;
    assert!(missing.is_ok());

    let err = h.playback.play("不存在的文件", None).await.unwrap_err();
    assert_eq!(err.code().as_str(), "NOT_FOUND");

    // 把文件标记为缺失后同样拒绝播放。
    sqlx::query("UPDATE media_files SET missing_since = ? WHERE id = ?")
        .bind(luma_application::records::now_ms())
        .bind(&movie_file_id)
        .execute(h.store.writer())
        .await
        .unwrap();
    let err = h.playback.play(&movie_file_id, None).await.unwrap_err();
    assert_eq!(err.code().as_str(), "MEDIA_NOT_FOUND");
    assert!(h.playback.active().is_none());
}

#[tokio::test]
async fn 设置改动实时下发且只发送变化字段() {
    use luma_application::ports::PlayerCommand;

    let (h, file_id, _) = playback_harness().await;
    let receipt = h.playback.play(&file_id, None).await.unwrap();
    // 起播时把画面/字幕默认值带给播放器。
    let first_load = h.player.loads().remove(0);
    assert_eq!(first_load.options.picture_mode, "fit");
    assert_eq!(first_load.options.zoom_percent, 100);
    assert_eq!(first_load.options.subtitle_font_size, 55);

    let previous = h.ports.settings.get().await.unwrap();
    let mut next = previous.clone();
    next.volume = 80.0;
    next.speed = 1.25;
    next.muted = true;
    next.picture_mode = "stretch".into();
    next.zoom_percent = 150;
    next.subtitle_font_size = 64;
    next.subtitle_position = 85;
    let saved = luma_application::settings::update(&h.ports, next)
        .await
        .unwrap();
    h.playback.apply_settings(&previous, &saved).await;

    let commands = h.player.commands();
    assert!(commands.iter().any(|(sid, _, c)| sid == &receipt.session_id
        && matches!(c, PlayerCommand::SetVolume { volume } if (*volume - 80.0).abs() < 0.01)));
    assert!(commands.iter().any(
        |(_, _, c)| matches!(c, PlayerCommand::SetSpeed { speed } if (*speed - 1.25).abs() < 0.01)
    ));
    assert!(commands
        .iter()
        .any(|(_, _, c)| matches!(c, PlayerCommand::SetMute { muted: true })));
    assert!(commands.iter().any(|(_, _, c)| matches!(
        c,
        PlayerCommand::SetPicture { mode, zoom_percent } if mode == "stretch" && *zoom_percent == 150
    )));
    assert!(commands.iter().any(|(_, _, c)| matches!(
        c,
        PlayerCommand::SetSubtitleStyle {
            font_size: 64,
            position: 85
        }
    )));
    assert_eq!(h.counter("settings_applied_live").await, 1);

    // 只改快捷键/步长等前端字段时不重复下发播放器命令。
    let before = h.player.commands().len();
    let mut next2 = saved.clone();
    next2.seek_small_seconds = 15;
    let saved2 = luma_application::settings::update(&h.ports, next2)
        .await
        .unwrap();
    h.playback.apply_settings(&saved, &saved2).await;
    assert_eq!(h.player.commands().len(), before);

    // 没有活动会话时调用是安全的空操作。
    h.playback.stop(&receipt.session_id).await.unwrap();
    h.playback.apply_settings(&saved, &saved2).await;
    assert_eq!(h.player.commands().len(), before);
}

#[tokio::test]
async fn 画面模式命令归一化并钳制缩放() {
    use luma_application::ports::PlayerCommand;

    let (h, file_id, _) = playback_harness().await;
    let receipt = h.playback.play(&file_id, None).await.unwrap();
    h.playback
        .command(
            &receipt.session_id,
            PlaybackCommand::SetPicture {
                picture_mode: "bogus".into(),
                zoom_percent: 999,
            },
        )
        .await
        .unwrap();
    h.playback
        .command(
            &receipt.session_id,
            PlaybackCommand::SetPicture {
                picture_mode: "ratio16x9".into(),
                zoom_percent: 30,
            },
        )
        .await
        .unwrap();
    let commands: Vec<_> = h
        .player
        .commands()
        .into_iter()
        .filter_map(|(_, _, c)| match c {
            PlayerCommand::SetPicture { mode, zoom_percent } => Some((mode, zoom_percent)),
            _ => None,
        })
        .collect();
    assert_eq!(
        commands,
        vec![("fit".to_string(), 200), ("ratio16x9".to_string(), 50)]
    );
}

#[tokio::test]
async fn 从头播放设置覆盖续播位置但显式起点仍生效() {
    let (h, file_id, _) = playback_harness().await;
    let first = h.playback.play(&file_id, None).await.unwrap();
    h.player.emit(PlaybackSignal::FileLoaded);
    h.player.emit(PlaybackSignal::Duration {
        duration_ms: Some(600_000),
    });
    h.player.emit(PlaybackSignal::Position {
        position_ms: 120_000,
    });
    h.playback.stop(&first.session_id).await.unwrap();

    let mut next = h.ports.settings.get().await.unwrap();
    next.resume_mode = "restart".into();
    luma_application::settings::update(&h.ports, next)
        .await
        .unwrap();

    let again = h.playback.play(&file_id, None).await.unwrap();
    assert_eq!(again.resume_ms, 0);
    h.playback.stop(&again.session_id).await.unwrap();

    // 搜索片段等显式起点不受“总是从头”影响。
    let segment = h.playback.play(&file_id, Some(30_000)).await.unwrap();
    assert_eq!(segment.resume_ms, 30_000);
}

#[tokio::test]
async fn 播放信息读取当前会话且会话结束后拒绝访问() {
    let (h, file_id, _) = playback_harness().await;
    let receipt = h.playback.play(&file_id, None).await.unwrap();
    let info = h.playback.media_info(&receipt.session_id).await.unwrap();
    assert_eq!(info.filename.as_deref(), Some("sample.mp4"));
    assert_eq!(info.video.width, Some(1920));
    assert_eq!(info.video.height, Some(1080));
    assert_eq!(info.video.fps, Some(25.0));
    assert_eq!(info.audio.codec.as_deref(), Some("aac"));
    assert_eq!(info.audio.samplerate_hz, Some(48000));
    assert_eq!(info.buffer.cache_duration_ms, Some(750));
    assert_eq!(info.render.video_output.as_deref(), Some("gpu-next"));

    let err = h.playback.media_info("不存在的会话").await.unwrap_err();
    assert_eq!(err.code().as_str(), "NOT_FOUND");

    h.playback.stop(&receipt.session_id).await.unwrap();
    assert!(h.playback.media_info(&receipt.session_id).await.is_err());
}
