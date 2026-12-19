//! 播放服务：会话、代次、幂等 Reducer、进度落盘与崩溃恢复。
//!
//! - Rust 是播放状态唯一所有者；前端只接收快照与事件；
//! - 每 2 秒把位置写回 `playback_progress`，播放结束/停止时强制落盘；
//! - 崩溃最多重启 2 次并保留位置，第 3 次进入 Failed 并给出可行动原因。

use crate::context::SharedPorts;
use crate::ports::{PlaybackSubscriber, PlayerCommand, PlayerSink};
use crate::records::{new_id, now_ms, PlayerOptions};
use luma_domain::error::{DomainError, DomainResult};
use luma_domain::playback::{
    EndReason, PlaybackEvent, PlaybackSignal, PlaybackState, PlayerSnapshot, SessionReducer,
};
use luma_domain::progress::{is_completed, resume_position_ms};
use luma_domain::settings::{AppSettings, PICTURE_MODES};
use luma_ipc::{
    ActiveSession, CommandReceipt, PlaybackCommand, PlaybackMediaInfo, PlaybackReceipt,
};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

struct SessionState {
    session_id: String,
    generation: i64,
    file_id: String,
    item_id: String,
    reducer: SessionReducer,
}

enum SessionEvent {
    Crash,
    Ended,
}

pub struct PlaybackService {
    ports: SharedPorts,
    session: Arc<Mutex<Option<SessionState>>>,
    subscribers: Arc<Mutex<HashMap<String, Vec<PlaybackSubscriber>>>>,
    latest_position: Arc<AtomicI64>,
    duration: Arc<AtomicI64>,
    eof: Arc<AtomicBool>,
}

impl PlaybackService {
    pub fn new(ports: SharedPorts) -> Self {
        Self {
            ports,
            session: Arc::new(Mutex::new(None)),
            subscribers: Arc::new(Mutex::new(HashMap::new())),
            latest_position: Arc::new(AtomicI64::new(0)),
            duration: Arc::new(AtomicI64::new(0)),
            eof: Arc::new(AtomicBool::new(false)),
        }
    }

    fn current(&self) -> Option<(String, i64)> {
        self.session
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(|s| (s.session_id.clone(), s.generation))
    }

    pub fn active(&self) -> Option<ActiveSession> {
        let guard = self.session.lock().unwrap_or_else(|e| e.into_inner());
        guard.as_ref().map(|s| ActiveSession {
            session_id: s.session_id.clone(),
            generation: s.generation,
            item_id: s.item_id.clone(),
            file_id: s.file_id.clone(),
            state: s.reducer.snapshot.state,
        })
    }

    pub fn snapshot(&self, session_id: &str) -> DomainResult<PlayerSnapshot> {
        let guard = self.session.lock().unwrap_or_else(|e| e.into_inner());
        match guard.as_ref() {
            Some(s) if s.session_id == session_id => Ok(s.reducer.snapshot.clone()),
            _ => Err(DomainError::NotFound("没有活动播放会话".into())),
        }
    }

    pub fn subscribe(
        &self,
        session_id: &str,
        subscriber: PlaybackSubscriber,
    ) -> DomainResult<PlayerSnapshot> {
        let snapshot = self.snapshot(session_id)?;
        self.subscribers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entry(session_id.to_string())
            .or_default()
            .push(subscriber);
        Ok(snapshot)
    }

    pub fn unsubscribe(&self, session_id: &str) {
        self.subscribers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(session_id);
    }

    fn broadcast(&self, session_id: &str, event: PlaybackEvent) {
        let guard = self.subscribers.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(list) = guard.get(session_id) {
            for sub in list {
                sub(event.clone());
            }
        }
    }

    pub async fn play(
        &self,
        file_id: &str,
        start_ms: Option<i64>,
    ) -> DomainResult<PlaybackReceipt> {
        let file = self.ports.files.get(file_id).await?;
        if file.missing_since.is_some() {
            return Err(DomainError::MediaNotFound);
        }
        let item_id = self
            .ports
            .items
            .item_for_file(file_id)
            .await?
            .ok_or_else(|| DomainError::NotFound("文件尚未关联作品".into()))?;

        // 切换媒体：先结束旧会话。
        if let Some((prev, _)) = self.current() {
            let _ = self.stop(&prev).await;
        }

        let progress = self.ports.progress.get(&item_id).await?;
        let settings = self.ports.settings.get().await?;
        let resume = match start_ms {
            Some(ms) => ms.max(0),
            // 默认行为：总是从头播放。
            None if settings.resume_mode == "restart" => 0,
            None => progress
                .map(|p| resume_position_ms(p.position_ms, p.completed, p.duration_ms, None))
                .unwrap_or(0),
        };

        let options = PlayerOptions {
            start_ms: resume,
            volume: settings.volume,
            muted: settings.muted,
            speed: settings.speed,
            subtitle_language: settings.subtitle_language.clone(),
            preferred_audio_language: settings.preferred_audio_language.clone(),
            video_output: settings.video_output.clone(),
            picture_mode: settings.picture_mode.clone(),
            zoom_percent: settings.zoom_percent,
            subtitle_font_size: settings.subtitle_font_size,
            subtitle_position: settings.subtitle_position,
        };

        let session_id = new_id();
        let generation = 1i64;
        let reducer = SessionReducer::new(&session_id, generation);
        let initial = reducer.snapshot.clone();

        self.latest_position.store(resume, Ordering::SeqCst);
        self.duration.store(0, Ordering::SeqCst);
        self.eof.store(false, Ordering::SeqCst);
        {
            let mut guard = self.session.lock().unwrap_or_else(|e| e.into_inner());
            *guard = Some(SessionState {
                session_id: session_id.clone(),
                generation,
                file_id: file_id.to_string(),
                item_id: item_id.clone(),
                reducer,
            });
        }
        self.ports
            .sessions
            .create(&session_id, &item_id, file_id, generation, now_ms())
            .await?;

        let (tx, rx) = tokio::sync::mpsc::unbounded_channel::<SessionEvent>();
        let sink = self.make_sink(session_id.clone(), tx);

        if let Err(err) = self
            .ports
            .player
            .load(
                &session_id,
                generation,
                &file.path,
                options.clone(),
                sink.clone(),
            )
            .await
        {
            {
                let mut guard = self.session.lock().unwrap_or_else(|e| e.into_inner());
                *guard = None;
            }
            let _ = self
                .ports
                .sessions
                .finish(&session_id, "failed", "graceful", resume, now_ms())
                .await;
            return Err(err);
        }

        self.spawn_supervisor(
            session_id.clone(),
            item_id.clone(),
            file.path.clone(),
            options,
            rx,
            sink,
        );
        self.ports.diagnostics.incr("playback_started");
        // 起播不改变媒体库投影（进度要到停止/异常结束才落盘），因此这里不发 item_projection_changed，
        // 否则前端会误报“有新内容”。

        Ok(PlaybackReceipt {
            session_id,
            generation,
            file_id: file_id.to_string(),
            item_id,
            resume_ms: resume,
            initial,
        })
    }

    fn make_sink(
        &self,
        session_id: String,
        tx: tokio::sync::mpsc::UnboundedSender<SessionEvent>,
    ) -> PlayerSink {
        let session = self.session.clone();
        let subscribers = self.subscribers.clone();
        let latest = self.latest_position.clone();
        let duration = self.duration.clone();
        let eof = self.eof.clone();
        let sid = session_id.clone();

        Arc::new(move |generation, signal| {
            let mut guard = session.lock().unwrap_or_else(|e| e.into_inner());
            let Some(state) = guard.as_mut() else { return };
            if state.session_id != sid {
                return;
            }
            match &signal {
                PlaybackSignal::Position { position_ms } => {
                    latest.store(*position_ms, Ordering::SeqCst)
                }
                PlaybackSignal::Duration { duration_ms } => {
                    duration.store(duration_ms.unwrap_or(0), Ordering::SeqCst)
                }
                PlaybackSignal::EofReached { reached } => eof.store(*reached, Ordering::SeqCst),
                _ => {}
            }
            let events = state.reducer.apply(generation, signal.clone());
            let session_id = state.session_id.clone();
            let current_generation = state.generation;
            drop(guard);

            let subs = subscribers.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(list) = subs.get(&session_id) {
                for event in &events {
                    for sub in list {
                        sub(event.clone());
                    }
                }
            }
            drop(subs);

            match signal {
                PlaybackSignal::Crash => {
                    let _ = tx.send(SessionEvent::Crash);
                }
                PlaybackSignal::EndFile { .. } => {
                    let _ = tx.send(SessionEvent::Ended);
                }
                // keep-open=yes 时 mpv 到达片尾不会发送 end-file，只置 eof-reached；
                // 这里同样触发结束落盘，避免进度停留在 2 秒检查点。
                PlaybackSignal::EofReached { reached: true } => {
                    let _ = tx.send(SessionEvent::Ended);
                }
                _ => {}
            }
            let _ = current_generation;
        })
    }

    fn spawn_supervisor(
        &self,
        session_id: String,
        item_id: String,
        path: String,
        options: PlayerOptions,
        mut rx: tokio::sync::mpsc::UnboundedReceiver<SessionEvent>,
        sink: PlayerSink,
    ) {
        let ports = self.ports.clone();
        let session = self.session.clone();
        let subscribers = self.subscribers.clone();
        let latest = self.latest_position.clone();
        let duration = self.duration.clone();
        let eof = self.eof.clone();
        let sid = session_id.clone();

        tokio::spawn(async move {
            let mut crash_count = 0u32;
            let mut generation = 1i64;
            let mut flushed = latest.load(Ordering::SeqCst);
            let mut ticker = tokio::time::interval(Duration::from_millis(2000));

            let flush = |position: i64| {
                let ports = ports.clone();
                let item_id = item_id.clone();
                let sid = sid.clone();
                let duration = duration.clone();
                let eof = eof.clone();
                async move {
                    let dur = duration.load(Ordering::SeqCst);
                    let dur_opt = if dur > 0 { Some(dur) } else { None };
                    let completed = is_completed(position, dur_opt, eof.load(Ordering::SeqCst));
                    let _ = ports
                        .progress
                        .upsert(&item_id, position, dur_opt, completed, now_ms())
                        .await;
                    let _ = ports
                        .sessions
                        .checkpoint(&sid, "playing", position, now_ms())
                        .await;
                }
            };

            loop {
                let still_active = {
                    let guard = session.lock().unwrap_or_else(|e| e.into_inner());
                    guard.as_ref().map(|s| s.session_id == sid).unwrap_or(false)
                };
                if !still_active {
                    break;
                }

                tokio::select! {
                    _ = ticker.tick() => {
                        let position = latest.load(Ordering::SeqCst);
                        if (position - flushed).abs() >= 1000 {
                            flush(position).await;
                            flushed = position;
                        }
                    }
                    event = rx.recv() => {
                        match event {
                            None => break,
                            Some(SessionEvent::Ended) => {
                                let position = latest.load(Ordering::SeqCst);
                                flush(position).await;
                                let _ = ports.sessions.finish(&sid, "ended", "graceful", position, now_ms()).await;
                                break;
                            }
                            Some(SessionEvent::Crash) => {
                                crash_count += 1;
                                ports.diagnostics.incr("mpv_crashes");
                                if crash_count > 2 {
                                    // 终态先落库再通知：前端收到错误事件时，会话与进度已是权威状态。
                                    let position = latest.load(Ordering::SeqCst);
                                    flush(position).await;
                                    let _ = ports
                                        .sessions
                                        .finish(&sid, "crashed", "crashed", position, now_ms())
                                        .await;
                                    let events = {
                                        let mut guard = session.lock().unwrap_or_else(|e| e.into_inner());
                                        guard.as_mut().map(|s| s.reducer.apply(s.generation, PlaybackSignal::RecoveryFailed {
                                            code: luma_domain::error::ErrorCode::MpvCrashed,
                                            message: "播放器连续异常退出，已停止自动恢复。".into(),
                                        })).unwrap_or_default()
                                    };
                                    {
                                        let subs = subscribers.lock().unwrap_or_else(|e| e.into_inner());
                                        if let Some(list) = subs.get(&sid) {
                                            for ev in &events { for sub in list { sub(ev.clone()); } }
                                        }
                                    }
                                    break;
                                }
                                // 立即广播“正在恢复”状态：UI 显示恢复提示而不是终态中断面板。
                                let recovering_events = {
                                    let mut guard = session.lock().unwrap_or_else(|e| e.into_inner());
                                    guard
                                        .as_mut()
                                        .map(|s| {
                                            s.reducer.snapshot.state = PlaybackState::Recovering;
                                            s.reducer.snapshot.file_loaded = false;
                                            s.reducer.snapshot.vo_configured = false;
                                            s.reducer.snapshot.eof_reached = false;
                                            s.reducer.apply(s.generation, PlaybackSignal::RecoveryStarted)
                                        })
                                        .unwrap_or_default()
                                };
                                {
                                    let subs = subscribers.lock().unwrap_or_else(|e| e.into_inner());
                                    if let Some(list) = subs.get(&sid) {
                                        for ev in &recovering_events {
                                            for sub in list {
                                                sub(ev.clone());
                                            }
                                        }
                                    }
                                }
                                // 退避 1s / 2s：G0 要求强杀后 ≤3 s 完成识别与重建。
                                let backoff = Duration::from_millis(1000 * 2u64.pow(crash_count - 1));
                                tokio::time::sleep(backoff).await;
                                generation += 1;
                                {
                                    let mut guard = session.lock().unwrap_or_else(|e| e.into_inner());
                                    if let Some(s) = guard.as_mut() {
                                        s.generation = generation;
                                        s.reducer.generation = generation;
                                        s.reducer.snapshot.state = PlaybackState::Recovering;
                                        s.reducer.snapshot.file_loaded = false;
                                        s.reducer.snapshot.vo_configured = false;
                                        s.reducer.snapshot.eof_reached = false;
                                    }
                                }
                                let mut opts = options.clone();
                                opts.start_ms = latest.load(Ordering::SeqCst);
                                if let Err(err) = ports.player.load(&sid, generation, &path, opts, sink.clone()).await {
                                    tracing::error!(error = %err, "mpv recovery failed");
                                    let position = latest.load(Ordering::SeqCst);
                                    flush(position).await;
                                    let _ = ports.sessions.finish(&sid, "failed", "crashed", position, now_ms()).await;
                                    let failed_events = {
                                        let mut guard = session.lock().unwrap_or_else(|e| e.into_inner());
                                        guard
                                            .as_mut()
                                            .map(|s| {
                                                s.reducer.apply(
                                                    s.generation,
                                                    PlaybackSignal::RecoveryFailed {
                                                        code: luma_domain::error::ErrorCode::MpvCrashed,
                                                        message: "播放器恢复启动失败，已停止自动恢复。".into(),
                                                    },
                                                )
                                            })
                                            .unwrap_or_default()
                                    };
                                    {
                                        let subs = subscribers.lock().unwrap_or_else(|e| e.into_inner());
                                        if let Some(list) = subs.get(&sid) {
                                            for ev in &failed_events {
                                                for sub in list {
                                                    sub(ev.clone());
                                                }
                                            }
                                        }
                                    }
                                    break;
                                }
                                ports.diagnostics.incr("mpv_recoveries");
                            }
                        }
                    }
                }
            }
        });
    }

    pub async fn command(
        &self,
        session_id: &str,
        command: PlaybackCommand,
    ) -> DomainResult<CommandReceipt> {
        let (_, generation) = self
            .current()
            .filter(|(sid, _)| sid == session_id)
            .ok_or_else(|| DomainError::NotFound("没有活动播放会话".into()))?;

        let mapped = match command {
            PlaybackCommand::Play => PlayerCommand::Play,
            PlaybackCommand::Pause => PlayerCommand::Pause,
            PlaybackCommand::TogglePause => PlayerCommand::TogglePause,
            PlaybackCommand::Seek { position_ms } => PlayerCommand::Seek {
                position_ms: position_ms.max(0),
            },
            PlaybackCommand::SetSpeed { speed } => PlayerCommand::SetSpeed { speed },
            PlaybackCommand::SetVolume { volume } => PlayerCommand::SetVolume { volume },
            PlaybackCommand::SetMute { muted } => PlayerCommand::SetMute { muted },
            PlaybackCommand::SetFullscreen { fullscreen } => {
                PlayerCommand::SetFullscreen { fullscreen }
            }
            PlaybackCommand::SelectTrack { kind, track_id } => {
                PlayerCommand::SelectTrack { kind, track_id }
            }
            PlaybackCommand::SetPicture {
                picture_mode,
                zoom_percent,
            } => {
                let mode = if PICTURE_MODES.contains(&picture_mode.as_str()) {
                    picture_mode
                } else {
                    "fit".to_string()
                };
                PlayerCommand::SetPicture {
                    mode,
                    zoom_percent: zoom_percent.clamp(50, 200),
                }
            }
            PlaybackCommand::Stop => {
                self.stop(session_id).await?;
                return Ok(CommandReceipt {
                    accepted: true,
                    generation,
                });
            }
        };

        self.ports
            .player
            .command(session_id, generation, mapped)
            .await?;
        self.ports.diagnostics.incr("playback_commands");
        Ok(CommandReceipt {
            accepted: true,
            generation,
        })
    }

    /// 设置保存后实时应用到当前会话：只下发发生变化的字段，避免覆盖播放中的临时调整。
    pub async fn apply_settings(&self, previous: &AppSettings, next: &AppSettings) {
        let Some((session_id, generation)) = self.current() else {
            return;
        };
        if !self.ports.player.is_alive(&session_id) {
            return;
        }
        let mut commands: Vec<PlayerCommand> = Vec::new();
        if (previous.volume - next.volume).abs() > f32::EPSILON {
            commands.push(PlayerCommand::SetVolume {
                volume: next.volume,
            });
        }
        if previous.muted != next.muted {
            commands.push(PlayerCommand::SetMute { muted: next.muted });
        }
        if (previous.speed - next.speed).abs() > f32::EPSILON {
            commands.push(PlayerCommand::SetSpeed { speed: next.speed });
        }
        if previous.picture_mode != next.picture_mode || previous.zoom_percent != next.zoom_percent
        {
            commands.push(PlayerCommand::SetPicture {
                mode: next.picture_mode.clone(),
                zoom_percent: next.zoom_percent.clamp(50, 200),
            });
        }
        if previous.subtitle_font_size != next.subtitle_font_size
            || previous.subtitle_position != next.subtitle_position
        {
            commands.push(PlayerCommand::SetSubtitleStyle {
                font_size: next.subtitle_font_size,
                position: next.subtitle_position,
            });
        }
        if commands.is_empty() {
            return;
        }
        for command in commands {
            if let Err(err) = self
                .ports
                .player
                .command(&session_id, generation, command)
                .await
            {
                tracing::warn!(error = %err, "应用播放器设置失败");
            }
        }
        self.ports.diagnostics.incr("settings_applied_live");
    }

    /// 进度条预览帧的提取目标：仅返回当前活动会话的文件路径与时长（毫秒，未知为 0）。
    pub async fn preview_target(&self, session_id: &str) -> DomainResult<(String, i64)> {
        let file_id = {
            let guard = self.session.lock().unwrap_or_else(|e| e.into_inner());
            match guard.as_ref() {
                Some(s) if s.session_id == session_id => s.file_id.clone(),
                _ => return Err(DomainError::NotFound("没有活动播放会话".into())),
            }
        };
        let file = self.ports.files.get(&file_id).await?;
        if file.missing_since.is_some() {
            return Err(DomainError::MediaNotFound);
        }
        let duration = self.duration.load(Ordering::SeqCst).max(0);
        Ok((file.path, duration))
    }

    /// 读取当前会话的媒体与链路详细信息（供 Tab 信息面板展示）。
    pub async fn media_info(&self, session_id: &str) -> DomainResult<PlaybackMediaInfo> {
        let (_, generation) = self
            .current()
            .filter(|(sid, _)| sid == session_id)
            .ok_or_else(|| DomainError::NotFound("没有活动播放会话".into()))?;
        self.ports.player.media_info(session_id, generation).await
    }

    pub async fn stop(&self, session_id: &str) -> DomainResult<()> {
        let state = {
            let guard = self.session.lock().unwrap_or_else(|e| e.into_inner());
            guard
                .as_ref()
                .map(|s| (s.session_id.clone(), s.generation, s.item_id.clone()))
        };
        let Some((sid, generation, item_id)) = state else {
            return Ok(());
        };
        if sid != session_id {
            return Err(DomainError::NotFound("没有活动播放会话".into()));
        }

        let _ = self.ports.player.stop(session_id).await;
        let position = self.latest_position.load(Ordering::SeqCst);
        let dur = self.duration.load(Ordering::SeqCst);
        let dur_opt = if dur > 0 { Some(dur) } else { None };
        let completed = is_completed(position, dur_opt, self.eof.load(Ordering::SeqCst));
        let _ = self
            .ports
            .progress
            .upsert(&item_id, position, dur_opt, completed, now_ms())
            .await;
        let _ = self
            .ports
            .sessions
            .finish(session_id, "ended", "graceful", position, now_ms())
            .await;

        {
            let mut guard = self.session.lock().unwrap_or_else(|e| e.into_inner());
            *guard = None;
        }
        self.broadcast(
            session_id,
            PlaybackEvent::Ended {
                session_id: session_id.to_string(),
                generation,
                reason: EndReason::Stopped,
            },
        );
        self.unsubscribe(session_id);
        self.ports.events.publish(
            "item_projection_changed",
            serde_json::json!({ "sessionId": session_id }),
        );
        Ok(())
    }

    pub async fn shutdown(&self) -> DomainResult<()> {
        let current = self.current();
        if let Some((sid, _)) = current {
            let _ = self.stop(&sid).await;
        }
        self.ports.player.shutdown_all().await
    }
}
