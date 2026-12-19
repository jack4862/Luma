//! mpv 播放适配器：进程监督、命名管道 IPC、属性观察与事件映射。
//!
//! 设计要点（详见 docs/adr/ADR-007）：
//! - 媒体路径只来自数据库，由 Rust 侧传入；mpv 以 `--no-config --load-scripts=no --no-ytdl` 启动，
//!   不加载任何用户脚本，也不访问网络；
//! - 管道名带一次性随机 nonce，连接后用 `pid` 属性握手确认对端就是本会话的 mpv；
//! - 每个会话一个 Job Object（KILL_ON_JOB_CLOSE），主进程崩溃时 mpv 不会残留；
//! - 事件一律带 (sessionId, generation)，旧代次由上层 Reducer 丢弃；
//! - 位置类信号做合并，避免高频属性变化压垮 IPC 与前端。

#[cfg(windows)]
mod win_impl {
    use async_trait::async_trait;
    use luma_application::ports::{PlayerCommand, PlayerPort, PlayerSink, WindowRect};
    use luma_application::records::PlayerOptions;
    use luma_domain::error::{DomainError, DomainResult, ErrorCode};
    use luma_domain::playback::{ChapterInfo, EndReason, PlaybackSignal, TrackInfo, TrackKind};
    use luma_ipc::{
        AudioStreamInfo, BufferStatusInfo, PlaybackMediaInfo, RenderStatusInfo, VideoStreamInfo,
    };
    use serde_json::{json, Value};
    use std::collections::HashMap;
    use std::path::PathBuf;
    use std::process::Stdio;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    use tokio::net::windows::named_pipe::{ClientOptions, NamedPipeClient};
    use tokio::process::Command;
    use tokio::sync::{mpsc, oneshot};

    const OBSERVED: [(&str, u64); 11] = [
        ("time-pos", 1),
        ("duration", 2),
        ("pause", 3),
        ("eof-reached", 4),
        ("volume", 5),
        ("mute", 6),
        ("speed", 7),
        ("fullscreen", 8),
        ("track-list", 9),
        ("chapter-list", 10),
        ("vo-configured", 11),
    ];

    const CONNECT_TIMEOUT: Duration = Duration::from_secs(8);
    const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(3);
    const QUIT_GRACE: Duration = Duration::from_millis(1500);
    const POSITION_MIN_DELTA_MS: i64 = 200;
    const POSITION_MIN_INTERVAL: Duration = Duration::from_millis(200);
    const MIN_WINDOW_WIDTH: i32 = 360;
    const MIN_WINDOW_HEIGHT: i32 = 200;
    const MAX_WINDOW_WIDTH: i32 = 16_000;
    const MAX_WINDOW_HEIGHT: i32 = 16_000;

    /// 窗口矩形只钳制尺寸上下限；位置保持调用方给定值，避免拖动到边缘时产生“死区”。
    fn clamp_window_rect(rect: WindowRect) -> WindowRect {
        WindowRect {
            x: rect.x,
            y: rect.y,
            width: rect.width.clamp(MIN_WINDOW_WIDTH, MAX_WINDOW_WIDTH),
            height: rect.height.clamp(MIN_WINDOW_HEIGHT, MAX_WINDOW_HEIGHT),
        }
    }

    struct SessionHandle {
        session_id: String,
        generation: i64,
        pid: u32,
        writer: mpsc::UnboundedSender<String>,
        job: Arc<crate::win::job::JobHandle>,
        stopping: Arc<AtomicBool>,
        exited: Arc<AtomicBool>,
        crash_sent: Arc<AtomicBool>,
        pending: Arc<Mutex<HashMap<u64, oneshot::Sender<Value>>>>,
        request_seq: Arc<AtomicU64>,
    }

    impl SessionHandle {
        fn next_request_id(&self) -> u64 {
            self.request_seq.fetch_add(1, Ordering::SeqCst) + 1
        }

        fn send(&self, command: Value) -> DomainResult<()> {
            let id = self.next_request_id();
            let payload = json!({ "command": command, "request_id": id });
            self.writer
                .send(payload.to_string())
                .map_err(|_| DomainError::MpvIpcTimeout("控制通道已关闭".into()))
        }

        async fn request(&self, command: Value, timeout: Duration) -> DomainResult<Value> {
            let id = self.next_request_id();
            let (tx, rx) = oneshot::channel();
            self.pending
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(id, tx);
            let payload = json!({ "command": command, "request_id": id });
            if self.writer.send(payload.to_string()).is_err() {
                self.pending
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&id);
                return Err(DomainError::MpvIpcTimeout("控制通道已关闭".into()));
            }
            match tokio::time::timeout(timeout, rx).await {
                Ok(Ok(value)) => Ok(value),
                Ok(Err(_)) => Err(DomainError::MpvIpcTimeout("控制通道已关闭".into())),
                Err(_) => {
                    self.pending
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .remove(&id);
                    Err(DomainError::MpvIpcTimeout("等待 mpv 响应超时".into()))
                }
            }
        }
    }

    struct Emitter {
        current: Arc<Mutex<Option<Arc<SessionHandle>>>>,
        sink: PlayerSink,
        session_id: String,
        generation: i64,
    }

    impl Emitter {
        fn send(&self, signal: PlaybackSignal) {
            let matches = {
                let guard = self.current.lock().unwrap_or_else(|e| e.into_inner());
                guard
                    .as_ref()
                    .map(|s| s.session_id == self.session_id && s.generation == self.generation)
                    .unwrap_or(false)
            };
            if matches {
                (self.sink)(self.generation, signal);
            }
        }
    }

    #[derive(Clone)]
    pub struct MpvAdapter {
        mpv_path: PathBuf,
        current: Arc<Mutex<Option<Arc<SessionHandle>>>>,
    }

    impl MpvAdapter {
        pub fn new(mpv_path: PathBuf) -> Self {
            Self {
                mpv_path,
                current: Arc::new(Mutex::new(None)),
            }
        }

        fn session(&self) -> Option<Arc<SessionHandle>> {
            let guard = self.current.lock().unwrap_or_else(|e| e.into_inner());
            guard.clone()
        }

        fn clear_current(&self, handle: &Arc<SessionHandle>) {
            let mut guard = self.current.lock().unwrap_or_else(|e| e.into_inner());
            if guard
                .as_ref()
                .map(|s| Arc::ptr_eq(s, handle))
                .unwrap_or(false)
            {
                *guard = None;
            }
        }
    }

    async fn stop_session(handle: &Arc<SessionHandle>) {
        handle.stopping.store(true, Ordering::SeqCst);
        let _ = handle
            .writer
            .send(json!({ "command": ["quit"] }).to_string());
        let deadline = Instant::now() + QUIT_GRACE;
        while !handle.exited.load(Ordering::SeqCst) && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        if !handle.exited.load(Ordering::SeqCst) {
            handle.job.terminate(1);
        }
    }

    /// 连接控制通道；mpv 在建管道前退出（参数不兼容、GPU 初始化失败等）时立即失败，不空等超时。
    async fn connect_pipe(
        name: &str,
        timeout: Duration,
        child: &mut tokio::process::Child,
    ) -> DomainResult<NamedPipeClient> {
        let deadline = Instant::now() + timeout;
        loop {
            match ClientOptions::new().open(name) {
                Ok(client) => return Ok(client),
                Err(err) => {
                    if let Ok(Some(status)) = child.try_wait() {
                        return Err(DomainError::MpvIpcTimeout(format!(
                            "mpv 启动后立即退出（退出码 {:?}），控制通道未建立",
                            status.code()
                        )));
                    }
                    if Instant::now() >= deadline {
                        return Err(DomainError::MpvIpcTimeout(format!(
                            "无法连接 mpv 控制通道（{err}）"
                        )));
                    }
                    tokio::time::sleep(Duration::from_millis(60)).await;
                }
            }
        }
    }

    fn build_args(pipe: &str, path: &str, options: &PlayerOptions) -> Vec<String> {
        let mut args: Vec<String> = vec![
            // 方案 4.3 启动参数基线：不读用户配置、不加载脚本、不联网、不写恢复文件。
            "--no-config".into(),
            "--load-scripts=no".into(),
            "--no-ytdl".into(),
            "--terminal=no".into(),
            "--msg-level=all=warn".into(),
            "--osc=no".into(),
            "--osd-level=0".into(),
            "--no-osd-bar".into(),
            "--media-controls=no".into(),
            "--input-conf=".into(),
            "--input-default-bindings=no".into(),
            "--input-builtin-bindings=no".into(),
            "--input-vo-keyboard=no".into(),
            "--idle=yes".into(),
            "--keep-open=yes".into(),
            "--force-window=yes".into(),
            "--resume-playback=no".into(),
            "--save-position-on-quit=no".into(),
            // 控制层窗口按物理像素对齐，所以 mpv 窗口必须无边框、置顶且不抢焦点。
            "--no-border".into(),
            "--ontop".into(),
            "--focus-on=never".into(),
            "--title=Luma".into(),
            // 实测：分号写法会被 mpv 忽略，必须用 WxH 百分比才是屏幕的 75% 并居中。
            "--geometry=75%x75%".into(),
            format!("--input-ipc-server={pipe}"),
            format!("--volume={}", options.volume.clamp(0.0, 130.0)),
            format!("--speed={}", options.speed.clamp(0.25, 4.0)),
        ];
        if options.muted {
            args.push("--mute=yes".into());
        }
        if !options.subtitle_language.trim().is_empty() {
            args.push(format!("--slang={}", options.subtitle_language.trim()));
        }
        if !options.preferred_audio_language.trim().is_empty() {
            args.push(format!(
                "--alang={}",
                options.preferred_audio_language.trim()
            ));
        }
        // 渲染后端按基线固定 gpu-next + d3d11；设置只切换硬解策略，避免不可控的 GPU 路径。
        args.push("--vo=gpu-next".into());
        args.push("--gpu-context=d3d11".into());
        match options.video_output.as_str() {
            "gpu" => args.push("--hwdec=auto".into()),
            "software" => args.push("--hwdec=no".into()),
            _ => args.push("--hwdec=auto-safe".into()),
        }
        // 画面显示模式与缩放（启动即生效，崩溃恢复复用同一份 options）。
        let (keep_aspect, panscan, aspect_override) = picture_mode_values(&options.picture_mode);
        args.push(format!(
            "--keepaspect={}",
            if keep_aspect { "yes" } else { "no" }
        ));
        args.push(format!("--panscan={panscan}"));
        if let Some(ratio) = aspect_override {
            args.push(format!("--video-aspect-override={ratio}"));
        }
        let video_zoom = zoom_to_video_zoom(options.zoom_percent);
        if video_zoom.abs() > f64::EPSILON {
            args.push(format!("--video-zoom={video_zoom:.4}"));
        }
        if options.subtitle_font_size > 0 {
            args.push(format!("--sub-font-size={}", options.subtitle_font_size));
        }
        if options.subtitle_position >= 0 {
            args.push(format!("--sub-pos={}", options.subtitle_position));
        }
        if options.start_ms > 0 {
            args.push(format!("--start={}", options.start_ms as f64 / 1000.0));
        }
        args.push("--".into());
        args.push(path.to_string());
        args
    }

    /// 画面模式 → (保持宽高比, panscan, 宽高比覆盖)。
    fn picture_mode_values(mode: &str) -> (bool, f64, Option<&'static str>) {
        match mode {
            "stretch" => (false, 0.0, None),
            "fill" => (true, 1.0, None),
            "ratio16x9" => (true, 0.0, Some("16:9")),
            "ratio4x3" => (true, 0.0, Some("4:3")),
            _ => (true, 0.0, None),
        }
    }

    /// 缩放百分比 → mpv `video-zoom`（按 2^value 缩放）。
    fn zoom_to_video_zoom(zoom_percent: i64) -> f64 {
        let clamped = zoom_percent.clamp(50, 200) as f64 / 100.0;
        let value = clamped.log2();
        (value.clamp(-1.0, 1.0) * 1000.0).round() / 1000.0
    }

    /// 画面模式/缩放的 mpv 属性集合（供实时切换复用）。
    fn picture_properties(mode: &str, zoom_percent: i64) -> Vec<Value> {
        let (keep_aspect, panscan, aspect_override) = picture_mode_values(mode);
        vec![
            json!(["set_property", "keepaspect", keep_aspect]),
            json!(["set_property", "panscan", panscan]),
            json!([
                "set_property",
                "video-aspect-override",
                aspect_override.unwrap_or("no")
            ]),
            json!([
                "set_property",
                "video-zoom",
                zoom_to_video_zoom(zoom_percent)
            ]),
        ]
    }

    fn map_tracks(value: &Value) -> Vec<TrackInfo> {
        let Some(items) = value.as_array() else {
            return Vec::new();
        };
        items
            .iter()
            .filter_map(|item| {
                let id = item.get("id")?.as_i64()?;
                let kind = match item.get("type")?.as_str()? {
                    "video" => TrackKind::Video,
                    "audio" => TrackKind::Audio,
                    "sub" => TrackKind::Subtitle,
                    _ => return None,
                };
                let text = |key: &str| {
                    item.get(key)
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string())
                };
                let flag = |key: &str| item.get(key).and_then(|v| v.as_bool()).unwrap_or(false);
                Some(TrackInfo {
                    id,
                    kind,
                    codec: text("codec"),
                    language: text("lang"),
                    title: text("title"),
                    selected: flag("selected"),
                    default_track: flag("default"),
                    external: flag("external"),
                })
            })
            .collect()
    }

    fn map_chapters(value: &Value) -> Vec<ChapterInfo> {
        let Some(items) = value.as_array() else {
            return Vec::new();
        };
        items
            .iter()
            .map(|item| ChapterInfo {
                title: item
                    .get("title")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string()),
                start_ms: item
                    .get("time")
                    .and_then(|v| v.as_f64())
                    .map(|s| (s * 1000.0).round() as i64)
                    .unwrap_or(0),
            })
            .collect()
    }

    fn map_property(name: &str, data: &Value) -> Option<PlaybackSignal> {
        match name {
            "time-pos" => data.as_f64().map(|s| PlaybackSignal::Position {
                position_ms: (s * 1000.0).round() as i64,
            }),
            "duration" => data.as_f64().map(|s| PlaybackSignal::Duration {
                duration_ms: if s > 0.0 {
                    Some((s * 1000.0).round() as i64)
                } else {
                    None
                },
            }),
            "pause" => data
                .as_bool()
                .map(|paused| PlaybackSignal::Pause { paused }),
            "eof-reached" => data
                .as_bool()
                .map(|reached| PlaybackSignal::EofReached { reached }),
            "volume" => data.as_f64().map(|volume| PlaybackSignal::Volume {
                volume: volume as f32,
            }),
            "mute" => data.as_bool().map(|muted| PlaybackSignal::Mute { muted }),
            "speed" => data.as_f64().map(|speed| PlaybackSignal::Speed {
                speed: speed as f32,
            }),
            "fullscreen" => data
                .as_bool()
                .map(|fullscreen| PlaybackSignal::Fullscreen { fullscreen }),
            "vo-configured" => data
                .as_bool()
                .map(|configured| PlaybackSignal::VoConfigured { configured }),
            "track-list" => Some(PlaybackSignal::Tracks {
                tracks: map_tracks(data),
            }),
            "chapter-list" => Some(PlaybackSignal::Chapters {
                chapters: map_chapters(data),
            }),
            _ => None,
        }
    }

    fn map_end_reason(reason: &str) -> EndReason {
        match reason {
            "eof" => EndReason::Eof,
            "stop" | "quit" => EndReason::Stopped,
            _ => EndReason::Error,
        }
    }

    /// 一条应用层命令可能映射为多条 mpv 命令（如画面模式需要原子下发 4 个属性）。
    fn command_jsons(command: &PlayerCommand) -> Vec<Value> {
        match command {
            PlayerCommand::Play => vec![json!(["set_property", "pause", false])],
            PlayerCommand::Pause => vec![json!(["set_property", "pause", true])],
            PlayerCommand::TogglePause => vec![json!(["cycle", "pause"])],
            PlayerCommand::Seek { position_ms } => vec![json!([
                "seek",
                (*position_ms).max(0) as f64 / 1000.0,
                "absolute+exact"
            ])],
            PlayerCommand::SetSpeed { speed } => {
                vec![json!(["set_property", "speed", speed.clamp(0.25, 4.0)])]
            }
            PlayerCommand::SetVolume { volume } => {
                vec![json!(["set_property", "volume", volume.clamp(0.0, 130.0)])]
            }
            PlayerCommand::SetMute { muted } => vec![json!(["set_property", "mute", muted])],
            PlayerCommand::SetFullscreen { fullscreen } => {
                vec![json!(["set_property", "fullscreen", fullscreen])]
            }
            PlayerCommand::SelectTrack { kind, track_id } => {
                let property = match kind {
                    TrackKind::Video => "vid",
                    TrackKind::Audio => "aid",
                    TrackKind::Subtitle => "sid",
                };
                vec![match track_id {
                    Some(id) => json!(["set_property", property, id]),
                    None => json!(["set_property", property, "no"]),
                }]
            }
            PlayerCommand::SetPicture { mode, zoom_percent } => {
                picture_properties(mode, *zoom_percent)
            }
            PlayerCommand::SetSubtitleStyle {
                font_size,
                position,
            } => vec![
                json!(["set_property", "sub-font-size", (*font_size).clamp(24, 96)]),
                json!(["set_property", "sub-pos", (*position).clamp(0, 100)]),
            ],
        }
    }

    /// 媒体信息面板需要查询的 mpv 属性（全部按需读取，不加入持续观察列表）。
    const INFO_PROPS: &[&str] = &[
        "filename",
        "file-format",
        "file-size",
        "duration",
        "container-fps",
        "estimated-vf-fps",
        "video-codec",
        "video-format",
        "video-params/pixelformat",
        "video-params/hw-pixelformat",
        "width",
        "height",
        "dwidth",
        "dheight",
        "video-bitrate",
        "video-params/aspect",
        "video-params/colormatrix",
        "video-params/colorlevels",
        "video-params/rotate",
        "audio-codec",
        "audio-codec-name",
        "audio-params/samplerate",
        "audio-params/channel-count",
        "audio-params/format",
        "audio-bitrate",
        "current-ao",
        "demuxer-cache-duration",
        "cache-buffering-state",
        "paused-for-cache",
        "cache-speed",
        "current-vo",
        "hwdec-current",
        "estimated-display-fps",
        "display-fps",
        "display-sync-active",
        "frame-drop-count",
        "decoder-frame-drop-count",
    ];

    fn text_prop(props: &HashMap<String, Value>, key: &str) -> Option<String> {
        props
            .get(key)
            .and_then(|v| v.as_str())
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
    }

    fn int_prop(props: &HashMap<String, Value>, key: &str) -> Option<i64> {
        props.get(key).and_then(|v| {
            v.as_i64().or_else(|| {
                v.as_f64()
                    .filter(|f| f.is_finite())
                    .map(|f| f.round() as i64)
            })
        })
    }

    fn float_prop(props: &HashMap<String, Value>, key: &str) -> Option<f64> {
        props
            .get(key)
            .and_then(|v| v.as_f64())
            .filter(|f| f.is_finite())
    }

    fn bool_prop(props: &HashMap<String, Value>, key: &str) -> Option<bool> {
        props.get(key).and_then(|v| v.as_bool())
    }

    /// 把 mpv 属性快照映射为跨边界 DTO（纯函数，便于单测）。
    fn map_media_info(props: &HashMap<String, Value>, sampled_at_ms: i64) -> PlaybackMediaInfo {
        let duration_ms = float_prop(props, "duration")
            .filter(|s| *s > 0.0)
            .map(|s| (s * 1000.0).round() as i64);
        let file_size_bytes = int_prop(props, "file-size").filter(|v| *v > 0);
        let overall_bitrate_bps = match (file_size_bytes, duration_ms) {
            (Some(size), Some(ms)) if ms > 0 => {
                Some((size.saturating_mul(8).saturating_mul(1000) / ms).max(0))
            }
            _ => None,
        };
        let container_fps = float_prop(props, "container-fps").filter(|f| *f > 0.0);
        let fps = float_prop(props, "estimated-vf-fps")
            .filter(|f| *f > 0.0)
            .or(container_fps);
        let display_fps = float_prop(props, "estimated-display-fps")
            .filter(|f| *f > 0.0)
            .or_else(|| float_prop(props, "display-fps").filter(|f| *f > 0.0));
        let cache_duration_ms = float_prop(props, "demuxer-cache-duration")
            .filter(|s| *s >= 0.0)
            .map(|s| (s * 1000.0).round() as i64);
        let buffering_percent =
            float_prop(props, "cache-buffering-state").map(|v| v.clamp(0.0, 100.0));
        let raw_pixel_format = text_prop(props, "video-params/pixelformat");
        let hw_pixel_format = text_prop(props, "video-params/hw-pixelformat");
        // 硬解时 mpv 的 pixelformat 是硬件表面格式（如 d3d11），真实解码输出格式在 hw-pixelformat；
        // 这里把两者分开呈现，避免把 d3d11 误报为像素格式。
        let (pixel_format, surface_format) = match (hw_pixel_format, raw_pixel_format) {
            (Some(hw), raw) => (Some(hw), raw),
            (None, raw) => (raw, None),
        };
        PlaybackMediaInfo {
            filename: text_prop(props, "filename"),
            file_format: text_prop(props, "file-format"),
            file_size_bytes,
            duration_ms,
            overall_bitrate_bps,
            video: VideoStreamInfo {
                codec: text_prop(props, "video-codec").or_else(|| text_prop(props, "video-format")),
                pixel_format,
                surface_format,
                width: int_prop(props, "width").filter(|v| *v > 0),
                height: int_prop(props, "height").filter(|v| *v > 0),
                display_width: int_prop(props, "dwidth").filter(|v| *v > 0),
                display_height: int_prop(props, "dheight").filter(|v| *v > 0),
                fps,
                container_fps,
                bitrate_bps: int_prop(props, "video-bitrate").filter(|v| *v > 0),
                aspect_ratio: float_prop(props, "video-params/aspect").filter(|f| *f > 0.0),
                color_matrix: text_prop(props, "video-params/colormatrix"),
                color_range: text_prop(props, "video-params/colorlevels"),
                rotation: float_prop(props, "video-params/rotate"),
                hwdec: text_prop(props, "hwdec-current"),
            },
            audio: AudioStreamInfo {
                codec: text_prop(props, "audio-codec")
                    .or_else(|| text_prop(props, "audio-codec-name")),
                samplerate_hz: int_prop(props, "audio-params/samplerate").filter(|v| *v > 0),
                channels: int_prop(props, "audio-params/channel-count").filter(|v| *v > 0),
                sample_format: text_prop(props, "audio-params/format"),
                bitrate_bps: int_prop(props, "audio-bitrate").filter(|v| *v > 0),
                output_device: text_prop(props, "current-ao"),
            },
            buffer: BufferStatusInfo {
                cache_duration_ms,
                buffering_percent,
                paused_for_cache: bool_prop(props, "paused-for-cache"),
                cache_speed_bps: int_prop(props, "cache-speed").filter(|v| *v >= 0),
            },
            render: RenderStatusInfo {
                video_output: text_prop(props, "current-vo"),
                hwdec_current: text_prop(props, "hwdec-current"),
                display_fps,
                display_sync_active: bool_prop(props, "display-sync-active"),
                frame_drop_count: int_prop(props, "frame-drop-count").filter(|v| *v >= 0),
                decoder_drop_frame_count: int_prop(props, "decoder-frame-drop-count")
                    .filter(|v| *v >= 0),
            },
            sampled_at_ms,
        }
    }

    #[async_trait]
    impl PlayerPort for MpvAdapter {
        async fn load(
            &self,
            session_id: &str,
            generation: i64,
            path: &str,
            options: PlayerOptions,
            sink: PlayerSink,
        ) -> DomainResult<()> {
            if path.trim().is_empty() {
                return Err(DomainError::PathRejected);
            }
            if !std::path::Path::new(path).is_file() {
                return Err(DomainError::MediaNotFound);
            }

            // 同一会话重启（崩溃恢复）时先结束旧进程，旧代次信号由 Emitter 守卫丢弃。
            let previous = {
                let mut guard = self.current.lock().unwrap_or_else(|e| e.into_inner());
                guard.take()
            };
            if let Some(previous) = previous {
                stop_session(&previous).await;
            }

            // 方案要求一次性 nonce ≥ 192 位：两个 v4 UUID 串接（256 位）足够。
            let nonce = format!(
                "{}{}",
                uuid::Uuid::new_v4().simple(),
                uuid::Uuid::new_v4().simple()
            );
            let pipe = format!(r"\\.\pipe\luma-mpv-{nonce}");

            let mut cmd = Command::new(&self.mpv_path);
            cmd.args(build_args(&pipe, path, &options))
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::piped());
            crate::win::hide_console(&mut cmd);

            let mut child = cmd
                .spawn()
                .map_err(|e| DomainError::Unavailable(format!("mpv 启动失败：{e}")))?;
            let pid = child
                .id()
                .ok_or_else(|| DomainError::Internal("mpv 进程号不可用".into()))?;

            let job = match crate::win::job::JobHandle::create_kill_on_close() {
                Some(job) => Arc::new(job),
                None => {
                    let _ = child.start_kill();
                    return Err(DomainError::Internal("无法创建作业对象".into()));
                }
            };
            if !job.assign_pid(pid) {
                let _ = child.start_kill();
                return Err(DomainError::Internal("无法把 mpv 加入作业对象".into()));
            }

            let stderr_tail: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
            if let Some(stderr) = child.stderr.take() {
                let tail = stderr_tail.clone();
                tokio::spawn(async move {
                    let mut lines = BufReader::new(stderr).lines();
                    while let Ok(Some(line)) = lines.next_line().await {
                        let mut guard = tail.lock().unwrap_or_else(|e| e.into_inner());
                        if guard.len() >= 40 {
                            guard.remove(0);
                        }
                        guard.push(line);
                    }
                });
            }

            let client = match connect_pipe(&pipe, CONNECT_TIMEOUT, &mut child).await {
                Ok(client) => client,
                Err(err) => {
                    let tail = stderr_tail
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .join(" | ");
                    tracing::error!(error = %err, mpv_stderr = %tail, "mpv 控制通道建立失败");
                    job.terminate(1);
                    return Err(err);
                }
            };
            let (reader, mut writer) = tokio::io::split(client);
            let (tx, mut rx) = mpsc::unbounded_channel::<String>();
            tokio::spawn(async move {
                while let Some(line) = rx.recv().await {
                    if writer.write_all(line.as_bytes()).await.is_err() {
                        break;
                    }
                    if writer.write_all(b"\n").await.is_err() {
                        break;
                    }
                    if writer.flush().await.is_err() {
                        break;
                    }
                }
            });

            let handle = Arc::new(SessionHandle {
                session_id: session_id.to_string(),
                generation,
                pid,
                writer: tx,
                job: job.clone(),
                stopping: Arc::new(AtomicBool::new(false)),
                exited: Arc::new(AtomicBool::new(false)),
                crash_sent: Arc::new(AtomicBool::new(false)),
                pending: Arc::new(Mutex::new(HashMap::new())),
                request_seq: Arc::new(AtomicU64::new(0)),
            });
            {
                let mut guard = self.current.lock().unwrap_or_else(|e| e.into_inner());
                *guard = Some(handle.clone());
            }

            let emitter = Arc::new(Emitter {
                current: self.current.clone(),
                sink: sink.clone(),
                session_id: session_id.to_string(),
                generation,
            });

            // 读取任务：事件与属性变化 → 领域信号。
            {
                let handle = handle.clone();
                let emitter = emitter.clone();
                tokio::spawn(async move {
                    let mut lines = BufReader::new(reader).lines();
                    let mut last_pos = i64::MIN;
                    let mut last_pos_at = Instant::now();
                    while let Ok(Some(line)) = lines.next_line().await {
                        let trimmed = line.trim();
                        if trimmed.is_empty() {
                            continue;
                        }
                        let Ok(value) = serde_json::from_str::<Value>(trimmed) else {
                            continue;
                        };
                        if let Some(event) = value.get("event").and_then(|v| v.as_str()) {
                            match event {
                                "property-change" => {
                                    let name =
                                        value.get("name").and_then(|v| v.as_str()).unwrap_or("");
                                    let null = Value::Null;
                                    let data = value.get("data").unwrap_or(&null);
                                    if name == "time-pos" {
                                        let Some(ms) =
                                            data.as_f64().map(|s| (s * 1000.0).round() as i64)
                                        else {
                                            continue;
                                        };
                                        let now = Instant::now();
                                        let first = last_pos == i64::MIN;
                                        // 首帧之前没有上一位置可比较；abs_diff 避免 i64::MIN 溢出。
                                        let backwards = !first && ms < last_pos;
                                        let moved = !first
                                            && ms.abs_diff(last_pos)
                                                >= POSITION_MIN_DELTA_MS as u64;
                                        let spaced = now.duration_since(last_pos_at)
                                            >= POSITION_MIN_INTERVAL;
                                        if first || backwards || (moved && spaced) {
                                            last_pos = ms;
                                            last_pos_at = now;
                                            emitter
                                                .send(PlaybackSignal::Position { position_ms: ms });
                                        }
                                        continue;
                                    }
                                    if let Some(signal) = map_property(name, data) {
                                        emitter.send(signal);
                                    }
                                }
                                "file-loaded" => emitter.send(PlaybackSignal::FileLoaded),
                                "end-file" => {
                                    let reason = value
                                        .get("reason")
                                        .and_then(|v| v.as_str())
                                        .unwrap_or("unknown");
                                    emitter.send(PlaybackSignal::EndFile {
                                        reason: map_end_reason(reason),
                                    });
                                }
                                "shutdown" if !handle.stopping.load(Ordering::SeqCst) => break,
                                _ => {}
                            }
                        } else if let Some(id) = value.get("request_id").and_then(|v| v.as_u64()) {
                            let pending = handle
                                .pending
                                .lock()
                                .unwrap_or_else(|e| e.into_inner())
                                .remove(&id);
                            if let Some(tx) = pending {
                                let _ = tx.send(value.clone());
                            }
                        }
                    }
                    if !handle.stopping.load(Ordering::SeqCst)
                        && !handle.crash_sent.swap(true, Ordering::SeqCst)
                    {
                        emitter.send(PlaybackSignal::Crash);
                    }
                });
            }

            // 进程监视任务：退出即判定崩溃或初始化失败。
            {
                let handle = handle.clone();
                let emitter = emitter.clone();
                let tail = stderr_tail.clone();
                tokio::spawn(async move {
                    let started = Instant::now();
                    let status = child.wait().await;
                    handle.exited.store(true, Ordering::SeqCst);
                    if handle.stopping.load(Ordering::SeqCst) {
                        return;
                    }
                    if handle.crash_sent.swap(true, Ordering::SeqCst) {
                        return;
                    }
                    let early = started.elapsed() < Duration::from_secs(10);
                    let clean = status.map(|s| s.success()).unwrap_or(false);
                    let log = tail
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .join("\n")
                        .to_lowercase();
                    if early
                        && !clean
                        && log.contains("fail")
                        && (log.contains("vo") || log.contains("gpu"))
                    {
                        emitter.send(PlaybackSignal::RecoveryFailed {
                            code: ErrorCode::GpuInitFailed,
                            message: "图形设备初始化失败，可在设置中把渲染回退切换为“软件”。"
                                .into(),
                        });
                    } else if early && !clean && log.contains("audio") && log.contains("fail") {
                        emitter.send(PlaybackSignal::RecoveryFailed {
                            code: ErrorCode::AudioDeviceFailed,
                            message: "音频输出设备不可用，请检查系统声音设备后重试。".into(),
                        });
                    } else {
                        emitter.send(PlaybackSignal::Crash);
                    }
                });
            }

            // 握手：确认管道对端就是本会话的 mpv。
            let response = match handle
                .request(json!(["get_property", "pid"]), HANDSHAKE_TIMEOUT)
                .await
            {
                Ok(response) => response,
                Err(err) => {
                    self.clear_current(&handle);
                    handle.stopping.store(true, Ordering::SeqCst);
                    job.terminate(1);
                    return Err(err);
                }
            };
            let remote_pid = response.get("data").and_then(|v| v.as_i64()).unwrap_or(0);
            if remote_pid != pid as i64 {
                self.clear_current(&handle);
                handle.stopping.store(true, Ordering::SeqCst);
                job.terminate(1);
                return Err(DomainError::MpvIpcTimeout("mpv 握手校验失败".into()));
            }

            for (name, id) in OBSERVED {
                let _ = handle.send(json!(["observe_property", id, name]));
            }
            Ok(())
        }

        async fn command(
            &self,
            session_id: &str,
            generation: i64,
            command: PlayerCommand,
        ) -> DomainResult<()> {
            let handle = self
                .session()
                .filter(|s| s.session_id == session_id && generation <= s.generation)
                .ok_or_else(|| DomainError::NotFound("播放会话已失效".into()))?;
            if handle.exited.load(Ordering::SeqCst) {
                return Err(DomainError::MpvCrashed("播放器已退出".into()));
            }
            for payload in command_jsons(&command) {
                handle.send(payload)?;
            }
            Ok(())
        }

        async fn stop(&self, session_id: &str) -> DomainResult<()> {
            let Some(handle) = self.session().filter(|s| s.session_id == session_id) else {
                return Ok(());
            };
            stop_session(&handle).await;
            self.clear_current(&handle);
            Ok(())
        }

        async fn shutdown_all(&self) -> DomainResult<()> {
            let handle = {
                let mut guard = self.current.lock().unwrap_or_else(|e| e.into_inner());
                guard.take()
            };
            if let Some(handle) = handle {
                stop_session(&handle).await;
            }
            Ok(())
        }

        fn is_alive(&self, session_id: &str) -> bool {
            self.session()
                .filter(|s| s.session_id == session_id)
                .map(|s| !s.exited.load(Ordering::SeqCst))
                .unwrap_or(false)
        }

        fn active_session(&self) -> Option<String> {
            self.session().map(|s| s.session_id.clone())
        }

        async fn window_rect(&self, session_id: &str) -> DomainResult<Option<WindowRect>> {
            let Some(handle) = self.session().filter(|s| s.session_id == session_id) else {
                return Ok(None);
            };
            if handle.exited.load(Ordering::SeqCst) {
                return Ok(None);
            }
            Ok(
                crate::win::window::rect_for_pid(handle.pid).map(|(x, y, width, height)| {
                    WindowRect {
                        x,
                        y,
                        width,
                        height,
                    }
                }),
            )
        }

        async fn set_window_rect(
            &self,
            session_id: &str,
            rect: WindowRect,
        ) -> DomainResult<WindowRect> {
            let Some(handle) = self.session().filter(|s| s.session_id == session_id) else {
                return Err(DomainError::NotFound("播放会话已失效".into()));
            };
            if handle.exited.load(Ordering::SeqCst) {
                return Err(DomainError::MpvCrashed("播放器已退出".into()));
            }
            let clamped = clamp_window_rect(rect);
            if crate::win::window::set_rect_for_pid(
                handle.pid,
                clamped.x,
                clamped.y,
                clamped.width,
                clamped.height,
            ) {
                Ok(clamped)
            } else {
                Err(DomainError::Unavailable("无法调整播放窗口".into()))
            }
        }

        async fn set_fullscreen(&self, session_id: &str, fullscreen: bool) -> DomainResult<()> {
            let handle = self
                .session()
                .filter(|s| s.session_id == session_id)
                .ok_or_else(|| DomainError::NotFound("播放会话已失效".into()))?;
            if handle.exited.load(Ordering::SeqCst) {
                return Err(DomainError::MpvCrashed("播放器已退出".into()));
            }
            handle.send(json!(["set_property", "fullscreen", fullscreen]))
        }

        async fn media_info(
            &self,
            session_id: &str,
            generation: i64,
        ) -> DomainResult<PlaybackMediaInfo> {
            let handle = self
                .session()
                .filter(|s| s.session_id == session_id && generation <= s.generation)
                .ok_or_else(|| DomainError::NotFound("播放会话已失效".into()))?;
            if handle.exited.load(Ordering::SeqCst) {
                return Err(DomainError::MpvCrashed("播放器已退出".into()));
            }
            let mut props: HashMap<String, Value> = HashMap::new();
            for name in INFO_PROPS {
                let response = handle
                    .request(json!(["get_property", name]), Duration::from_millis(350))
                    .await;
                if let Ok(value) = response {
                    let ok = value
                        .get("error")
                        .and_then(|e| e.as_str())
                        .map(|e| e == "success")
                        .unwrap_or(false);
                    if ok {
                        if let Some(data) = value.get("data") {
                            if !data.is_null() {
                                props.insert((*name).to_string(), data.clone());
                            }
                        }
                    }
                }
            }
            if props.is_empty() {
                return Err(DomainError::Unavailable("无法读取媒体信息".into()));
            }
            Ok(map_media_info(&props, luma_application::records::now_ms()))
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn window_rect_clamps_size_but_keeps_position() {
            let small = clamp_window_rect(WindowRect {
                x: -12,
                y: 34,
                width: 10,
                height: 10,
            });
            assert_eq!((small.x, small.y), (-12, 34));
            assert_eq!(
                (small.width, small.height),
                (MIN_WINDOW_WIDTH, MIN_WINDOW_HEIGHT)
            );
            let huge = clamp_window_rect(WindowRect {
                x: 100,
                y: 200,
                width: 99_999,
                height: 99_999,
            });
            assert_eq!((huge.x, huge.y), (100, 200));
            assert_eq!(
                (huge.width, huge.height),
                (MAX_WINDOW_WIDTH, MAX_WINDOW_HEIGHT)
            );
        }

        #[test]
        fn args_disable_user_config_and_network() {
            let args = build_args(
                r"\\.\pipe\luma-test",
                r"C:\media\a.mkv",
                &PlayerOptions {
                    start_ms: 5000,
                    volume: 80.0,
                    muted: true,
                    speed: 1.5,
                    subtitle_language: "zh".into(),
                    preferred_audio_language: "zh".into(),
                    video_output: "auto-safe".into(),
                    picture_mode: "fit".into(),
                    zoom_percent: 100,
                    subtitle_font_size: 55,
                    subtitle_position: 100,
                },
            );
            let joined = args.join(" ");
            assert!(joined.contains("--no-config"));
            assert!(joined.contains("--load-scripts=no"));
            assert!(joined.contains("--no-ytdl"));
            assert!(joined.contains("--hwdec=auto-safe"));
            assert!(joined.contains("--start=5"));
            assert!(joined.contains("--mute=yes"));
            // 方案 4.3 基线逐项在位。
            for baseline in [
                "--terminal=no",
                "--msg-level=all=warn",
                "--media-controls=no",
                "--input-builtin-bindings=no",
                "--resume-playback=no",
                "--save-position-on-quit=no",
                "--keep-open=yes",
                "--vo=gpu-next",
                "--gpu-context=d3d11",
            ] {
                assert!(joined.contains(baseline), "缺少基线参数：{baseline}");
            }
            assert_eq!(args.last().unwrap(), r"C:\media\a.mkv");
            assert_eq!(args[args.len() - 2], "--");
            // 当前固定的 mpv 版本已移除这些选项，回归时必须保持不带（否则 mpv 直接退出）。
            for removed in [
                "--no-input-conf",
                "--focus-on-open",
                "--window-minimizable",
                "--autofit",
            ] {
                assert!(
                    !joined.contains(removed),
                    "不应再传入已被 mpv 移除的选项：{removed}"
                );
            }
            assert!(joined.contains("--input-conf="));
            assert!(joined.contains("--focus-on=never"));
            assert!(joined.contains("--geometry=75%x75%"));
        }

        #[test]
        fn software_mode_disables_hwdec() {
            let args = build_args(
                r"\\.\pipe\luma-test",
                "a.mkv",
                &PlayerOptions {
                    start_ms: 0,
                    volume: 100.0,
                    muted: false,
                    speed: 1.0,
                    subtitle_language: String::new(),
                    preferred_audio_language: String::new(),
                    video_output: "software".into(),
                    picture_mode: "fit".into(),
                    zoom_percent: 100,
                    subtitle_font_size: 55,
                    subtitle_position: 100,
                },
            );
            assert!(args.iter().any(|a| a == "--hwdec=no"));
        }

        #[test]
        fn maps_tracks_and_chapters() {
            let tracks = map_tracks(&json!([
                { "id": 1, "type": "video", "codec": "h264", "selected": true },
                { "id": 2, "type": "audio", "codec": "aac", "lang": "zh", "default": true },
                { "id": 3, "type": "sub", "lang": "zh", "external": true }
            ]));
            assert_eq!(tracks.len(), 3);
            assert_eq!(tracks[0].kind, TrackKind::Video);
            assert_eq!(tracks[2].kind, TrackKind::Subtitle);
            assert!(tracks[2].external);

            let chapters = map_chapters(&json!([{ "title": "片头", "time": 12.5 }]));
            assert_eq!(chapters[0].start_ms, 12500);
        }

        #[test]
        fn maps_properties() {
            assert!(matches!(
                map_property("pause", &json!(true)),
                Some(PlaybackSignal::Pause { paused: true })
            ));
            assert!(matches!(
                map_property("duration", &json!(120.5)),
                Some(PlaybackSignal::Duration {
                    duration_ms: Some(120500)
                })
            ));
            assert!(map_property("time-pos", &Value::Null).is_none());
        }

        #[test]
        fn end_reason_mapping() {
            assert_eq!(map_end_reason("eof"), EndReason::Eof);
            assert_eq!(map_end_reason("quit"), EndReason::Stopped);
            assert_eq!(map_end_reason("error"), EndReason::Error);
        }

        #[test]
        fn select_track_uses_mpv_property() {
            let cmd = command_jsons(&PlayerCommand::SelectTrack {
                kind: TrackKind::Subtitle,
                track_id: Some(3),
            });
            assert_eq!(cmd, vec![json!(["set_property", "sid", 3])]);
            let off = command_jsons(&PlayerCommand::SelectTrack {
                kind: TrackKind::Subtitle,
                track_id: None,
            });
            assert_eq!(off, vec![json!(["set_property", "sid", "no"])]);
        }

        #[test]
        fn picture_args_follow_mode_and_zoom() {
            let args = build_args(
                r"\\.\pipe\luma-test",
                "a.mkv",
                &PlayerOptions {
                    start_ms: 0,
                    volume: 100.0,
                    muted: false,
                    speed: 1.0,
                    subtitle_language: String::new(),
                    preferred_audio_language: String::new(),
                    video_output: "auto-safe".into(),
                    picture_mode: "stretch".into(),
                    zoom_percent: 150,
                    subtitle_font_size: 64,
                    subtitle_position: 80,
                },
            );
            let joined = args.join(" ");
            assert!(joined.contains("--keepaspect=no"));
            assert!(joined.contains("--panscan=0"));
            assert!(!joined.contains("--video-aspect-override"));
            // 150% → log2(1.5) ≈ 0.585
            assert!(joined.contains("--video-zoom=0.585"));
            assert!(joined.contains("--sub-font-size=64"));
            assert!(joined.contains("--sub-pos=80"));

            let fill = build_args(
                r"\\.\pipe\luma-test",
                "a.mkv",
                &PlayerOptions {
                    start_ms: 0,
                    volume: 100.0,
                    muted: false,
                    speed: 1.0,
                    subtitle_language: String::new(),
                    preferred_audio_language: String::new(),
                    video_output: "auto-safe".into(),
                    picture_mode: "ratio4x3".into(),
                    zoom_percent: 100,
                    subtitle_font_size: 55,
                    subtitle_position: 100,
                },
            )
            .join(" ");
            assert!(fill.contains("--panscan=0"));
            assert!(fill.contains("--video-aspect-override=4:3"));
            assert!(!fill.contains("--video-zoom="));
        }

        #[test]
        fn picture_command_emits_four_properties() {
            let cmds = command_jsons(&PlayerCommand::SetPicture {
                mode: "fill".into(),
                zoom_percent: 50,
            });
            assert_eq!(cmds.len(), 4);
            assert_eq!(cmds[0], json!(["set_property", "keepaspect", true]));
            assert_eq!(cmds[1], json!(["set_property", "panscan", 1.0]));
            assert_eq!(
                cmds[2],
                json!(["set_property", "video-aspect-override", "no"])
            );
            assert_eq!(cmds[3], json!(["set_property", "video-zoom", -1.0]));
            let ratio = command_jsons(&PlayerCommand::SetPicture {
                mode: "ratio16x9".into(),
                zoom_percent: 100,
            });
            assert_eq!(
                ratio[2],
                json!(["set_property", "video-aspect-override", "16:9"])
            );
        }

        #[test]
        fn subtitle_style_command_emits_font_and_position() {
            let cmds = command_jsons(&PlayerCommand::SetSubtitleStyle {
                font_size: 40,
                position: 90,
            });
            assert_eq!(
                cmds,
                vec![
                    json!(["set_property", "sub-font-size", 40]),
                    json!(["set_property", "sub-pos", 90]),
                ]
            );
        }

        #[test]
        fn media_info_maps_mpv_properties() {
            let mut props: HashMap<String, Value> = HashMap::new();
            let mut put = |k: &str, v: Value| {
                props.insert(k.to_string(), v);
            };
            put("filename", json!("sample.mp4"));
            put("file-format", json!("mov,mp4"));
            put("file-size", json!(12_000_000i64));
            put("duration", json!(20.0));
            put("container-fps", json!(25.0));
            put("estimated-vf-fps", json!(24.5));
            put("video-codec", json!("h264"));
            put("video-params/pixelformat", json!("yuv420p"));
            put("video-params/hw-pixelformat", json!("nv12"));
            put("width", json!(1920i64));
            put("height", json!(1080i64));
            put("dwidth", json!(1920i64));
            put("dheight", json!(1080i64));
            put("video-bitrate", json!(3_200_000i64));
            put("video-params/aspect", json!(1.7778));
            put("video-params/colormatrix", json!("bt.709"));
            put("video-params/colorlevels", json!("tv"));
            put("video-params/rotate", json!(0.0));
            put("hwdec-current", json!("d3d11va"));
            put("audio-codec", json!("aac"));
            put("audio-params/samplerate", json!(48000i64));
            put("audio-params/channel-count", json!(2i64));
            put("audio-params/format", json!("floatp"));
            put("audio-bitrate", json!(128_000i64));
            put("current-ao", json!("wasapi"));
            put("demuxer-cache-duration", json!(0.75));
            put("cache-buffering-state", json!(92.5));
            put("paused-for-cache", json!(false));
            put("cache-speed", json!(1_500_000i64));
            put("current-vo", json!("gpu-next"));
            put("estimated-display-fps", json!(60.0));
            put("display-sync-active", json!(true));
            put("frame-drop-count", json!(0i64));
            put("decoder-frame-drop-count", json!(1i64));
            let info = map_media_info(&props, 1234);
            assert_eq!(info.filename.as_deref(), Some("sample.mp4"));
            assert_eq!(info.duration_ms, Some(20_000));
            assert_eq!(info.file_size_bytes, Some(12_000_000));
            assert_eq!(info.overall_bitrate_bps, Some(4_800_000));
            assert_eq!(info.video.codec.as_deref(), Some("h264"));
            // 有硬解格式时 pixel_format 取解码输出格式 nv12，表面格式单独保留。
            assert_eq!(info.video.pixel_format.as_deref(), Some("nv12"));
            assert_eq!(info.video.surface_format.as_deref(), Some("yuv420p"));
            assert_eq!(info.video.width, Some(1920));
            assert_eq!(info.video.height, Some(1080));
            assert_eq!(info.video.fps, Some(24.5));
            assert_eq!(info.video.container_fps, Some(25.0));
            assert_eq!(info.video.bitrate_bps, Some(3_200_000));
            assert_eq!(info.video.hwdec.as_deref(), Some("d3d11va"));
            assert_eq!(info.audio.codec.as_deref(), Some("aac"));
            assert_eq!(info.audio.samplerate_hz, Some(48000));
            assert_eq!(info.audio.channels, Some(2));
            assert_eq!(info.audio.bitrate_bps, Some(128_000));
            assert_eq!(info.audio.output_device.as_deref(), Some("wasapi"));
            assert_eq!(info.buffer.cache_duration_ms, Some(750));
            assert_eq!(info.buffer.buffering_percent, Some(92.5));
            assert_eq!(info.buffer.paused_for_cache, Some(false));
            assert_eq!(info.buffer.cache_speed_bps, Some(1_500_000));
            assert_eq!(info.render.video_output.as_deref(), Some("gpu-next"));
            assert_eq!(info.render.display_fps, Some(60.0));
            assert_eq!(info.render.display_sync_active, Some(true));
            assert_eq!(info.render.decoder_drop_frame_count, Some(1));
            assert_eq!(info.sampled_at_ms, 1234);
            // 缺失字段保持 null，不伪造数据。
            let empty = map_media_info(&HashMap::new(), 1);
            assert!(empty.filename.is_none());
            assert!(empty.overall_bitrate_bps.is_none());
            assert!(empty.video.width.is_none());
        }
    }
}

#[cfg(windows)]
pub use win_impl::MpvAdapter;

#[cfg(not(windows))]
#[derive(Clone, Default)]
pub struct MpvAdapter;

#[cfg(not(windows))]
#[async_trait::async_trait]
impl luma_application::ports::PlayerPort for MpvAdapter {
    async fn load(
        &self,
        _session_id: &str,
        _generation: i64,
        _path: &str,
        _options: luma_application::records::PlayerOptions,
        _sink: luma_application::ports::PlayerSink,
    ) -> luma_domain::error::DomainResult<()> {
        Err(luma_domain::error::DomainError::Unavailable(
            "mpv 仅支持 Windows".into(),
        ))
    }

    async fn command(
        &self,
        _session_id: &str,
        _generation: i64,
        _command: luma_application::ports::PlayerCommand,
    ) -> luma_domain::error::DomainResult<()> {
        Err(luma_domain::error::DomainError::Unavailable(
            "mpv 仅支持 Windows".into(),
        ))
    }

    async fn stop(&self, _session_id: &str) -> luma_domain::error::DomainResult<()> {
        Ok(())
    }

    async fn shutdown_all(&self) -> luma_domain::error::DomainResult<()> {
        Ok(())
    }

    fn is_alive(&self, _session_id: &str) -> bool {
        false
    }

    fn active_session(&self) -> Option<String> {
        None
    }

    async fn window_rect(
        &self,
        _session_id: &str,
    ) -> luma_domain::error::DomainResult<Option<luma_application::ports::WindowRect>> {
        Ok(None)
    }

    async fn set_window_rect(
        &self,
        _session_id: &str,
        _rect: luma_application::ports::WindowRect,
    ) -> luma_domain::error::DomainResult<luma_application::ports::WindowRect> {
        Err(luma_domain::error::DomainError::Unavailable(
            "mpv 仅支持 Windows".into(),
        ))
    }

    async fn set_fullscreen(
        &self,
        _session_id: &str,
        _fullscreen: bool,
    ) -> luma_domain::error::DomainResult<()> {
        Ok(())
    }

    async fn media_info(
        &self,
        _session_id: &str,
        _generation: i64,
    ) -> luma_domain::error::DomainResult<luma_ipc::PlaybackMediaInfo> {
        Err(luma_domain::error::DomainError::Unavailable(
            "mpv 仅支持 Windows".into(),
        ))
    }
}
