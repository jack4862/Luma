//! 集成测试公共装配：真实 SQLite + 临时目录 + 假外部端口。
//!
//! 外部世界（TMDB、图片 CDN、ffprobe、字幕、mpv、系统状态）一律用可控的假实现，
//! 数据库、任务队列、outbox、播放服务与文件系统全部走真实代码路径。

#![allow(dead_code)]

use async_trait::async_trait;
use luma_adapters::diagnostics::{Counters, MemoryEvents};
use luma_adapters::{
    sqlite_repos, MemoryCredentialStore, NoVectorIndex, RealFileSystem, SqliteStore,
    UnavailableAiRuntime,
};
use luma_application::ai::AiSubtitleHandler;
use luma_application::context::{Ports, SharedPorts};
use luma_application::handlers::{
    ImageHandler, MatchHandler, ParseHandler, ProbeHandler, ScanWalkHandler,
};
use luma_application::jobs::{JobDispatcher, JobHandler, OutboxRelay};
use luma_application::playback::PlaybackService;
use luma_application::ports::*;
use luma_application::records::*;
use luma_domain::error::{DomainError, DomainResult};
use luma_domain::playback::PlaybackSignal;
use luma_domain::scoring::{Candidate, CandidateKind};
use luma_ipc::{
    AudioStreamInfo, BufferStatusInfo, PlaybackMediaInfo, RenderStatusInfo, ScanReceipt,
    SourceSummary, TmdbStatus, VideoStreamInfo,
};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

// ───────────────────────── 假端口 ─────────────────────────

pub struct FakeMetadata {
    pub configured: AtomicBool,
    pub fail_search: AtomicBool,
    candidates: Mutex<Vec<Candidate>>,
    details: Mutex<HashMap<i64, MetadataDetails>>,
    search_calls: Mutex<Vec<(String, Option<i32>, CandidateKind)>>,
}

impl FakeMetadata {
    pub fn new(configured: bool) -> Self {
        Self {
            configured: AtomicBool::new(configured),
            fail_search: AtomicBool::new(false),
            candidates: Mutex::new(Vec::new()),
            details: Mutex::new(HashMap::new()),
            search_calls: Mutex::new(Vec::new()),
        }
    }

    pub fn add_candidate(&self, candidate: Candidate) {
        self.candidates.lock().unwrap().push(candidate);
    }

    pub fn set_details(&self, tmdb_id: i64, details: MetadataDetails) {
        self.details.lock().unwrap().insert(tmdb_id, details);
    }

    pub fn search_calls(&self) -> Vec<(String, Option<i32>, CandidateKind)> {
        self.search_calls.lock().unwrap().clone()
    }
}

#[async_trait]
impl MetadataPort for FakeMetadata {
    async fn search(
        &self,
        title: &str,
        year: Option<i32>,
        kind: CandidateKind,
    ) -> DomainResult<Vec<Candidate>> {
        self.search_calls
            .lock()
            .unwrap()
            .push((title.to_string(), year, kind));
        if self.fail_search.load(Ordering::SeqCst) {
            return Err(DomainError::RateLimited { retry_at_ms: 0 });
        }
        let guard = self.candidates.lock().unwrap();
        Ok(guard.iter().filter(|c| c.kind == kind).cloned().collect())
    }

    async fn details(
        &self,
        tmdb_id: i64,
        _kind: CandidateKind,
    ) -> DomainResult<Option<MetadataDetails>> {
        Ok(self.details.lock().unwrap().get(&tmdb_id).cloned())
    }

    fn status(&self) -> TmdbStatus {
        let configured = self.configured.load(Ordering::SeqCst);
        TmdbStatus {
            configured,
            provider: if configured {
                "tmdb".into()
            } else {
                "none".into()
            },
            provider_label: "TMDB".into(),
            token_configured: configured,
            public_available: false,
            language: "zh-CN".into(),
            circuit_open: false,
            retry_at_ms: None,
            last_error: None,
            image_base_url: None,
        }
    }
}

pub struct FakeImages {
    requests: Mutex<Vec<(String, String)>>,
    state: Mutex<ImageState>,
}

impl FakeImages {
    pub fn new() -> Self {
        Self {
            requests: Mutex::new(Vec::new()),
            state: Mutex::new(ImageState::Ready {
                relative_path: "images/fake.jpg".into(),
            }),
        }
    }

    pub fn requests(&self) -> Vec<(String, String)> {
        self.requests.lock().unwrap().clone()
    }

    pub fn set_state(&self, state: ImageState) {
        *self.state.lock().unwrap() = state;
    }
}

#[async_trait]
impl ImagePort for FakeImages {
    async fn request(&self, tmdb_path: &str, size: &str) -> DomainResult<ImageState> {
        self.requests
            .lock()
            .unwrap()
            .push((tmdb_path.to_string(), size.to_string()));
        Ok(self.state.lock().unwrap().clone())
    }

    async fn resolve(&self, cache_key: &str) -> DomainResult<Option<String>> {
        if cache_key.len() != 32 {
            return Err(DomainError::PathRejected);
        }
        Ok(Some(format!("images/{cache_key}.jpg")))
    }

    async fn touch(&self, _cache_key: &str) -> DomainResult<()> {
        Ok(())
    }
}

pub struct FakeProber {
    info: Mutex<TechnicalInfo>,
    fail: AtomicBool,
    calls: Mutex<Vec<String>>,
}

impl FakeProber {
    pub fn new() -> Self {
        Self {
            info: Mutex::new(TechnicalInfo {
                duration_ms: Some(600_000),
                video_codec: Some("h264".into()),
                audio_codec: Some("aac".into()),
                width: Some(1920),
                height: Some(1080),
                resolution: Some("1080p".into()),
                audio_tracks: 1,
                subtitle_tracks: 0,
                subtitle_languages: vec![],
                subtitle_stream_indices: vec![],
            }),
            fail: AtomicBool::new(false),
            calls: Mutex::new(Vec::new()),
        }
    }

    pub fn set_fail(&self, fail: bool) {
        self.fail.store(fail, Ordering::SeqCst);
    }

    pub fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }
}

#[async_trait]
impl ProberPort for FakeProber {
    async fn probe(&self, path: &str) -> DomainResult<TechnicalInfo> {
        self.calls.lock().unwrap().push(path.to_string());
        if self.fail.load(Ordering::SeqCst) {
            return Err(DomainError::MediaUnsupported("fake".into()));
        }
        Ok(self.info.lock().unwrap().clone())
    }
}

pub struct FakeSubtitles {
    embedded: Mutex<Vec<SubtitleTrackRef>>,
    text: Mutex<String>,
    sidecar: Mutex<Option<String>>,
}

impl FakeSubtitles {
    pub fn new() -> Self {
        Self {
            embedded: Mutex::new(Vec::new()),
            text: Mutex::new(String::new()),
            sidecar: Mutex::new(None),
        }
    }

    pub fn set_embedded(&self, tracks: Vec<SubtitleTrackRef>, text: &str) {
        *self.embedded.lock().unwrap() = tracks;
        *self.text.lock().unwrap() = text.to_string();
    }

    pub fn set_sidecar(&self, text: Option<&str>) {
        *self.sidecar.lock().unwrap() = text.map(|s| s.to_string());
    }
}

#[async_trait]
impl SubtitlePort for FakeSubtitles {
    async fn list_embedded(&self, _path: &str) -> DomainResult<Vec<SubtitleTrackRef>> {
        Ok(self.embedded.lock().unwrap().clone())
    }

    async fn extract(&self, _path: &str, _stream_index: i64) -> DomainResult<String> {
        Ok(self.text.lock().unwrap().clone())
    }

    async fn sidecar_text(&self, _path: &str, _allowed_root: &str) -> DomainResult<Option<String>> {
        Ok(self.sidecar.lock().unwrap().clone())
    }
}

pub struct FakeSystem {
    snap: Mutex<SystemSnapshot>,
}

impl FakeSystem {
    pub fn new() -> Self {
        Self {
            snap: Mutex::new(SystemSnapshot {
                on_battery: false,
                charging: true,
                free_memory_ratio: 0.8,
                free_disk_ratio: 0.8,
            }),
        }
    }

    pub fn set(&self, snap: SystemSnapshot) {
        *self.snap.lock().unwrap() = snap;
    }
}

impl SystemPort for FakeSystem {
    fn snapshot(&self, _data_dir: &str) -> SystemSnapshot {
        *self.snap.lock().unwrap()
    }
}

#[derive(Clone, Debug)]
pub struct LoadRecord {
    pub session_id: String,
    pub generation: i64,
    pub path: String,
    pub options: PlayerOptions,
}

#[derive(Default)]
struct PlayerInner {
    loads: Vec<LoadRecord>,
    commands: Vec<(String, i64, PlayerCommand)>,
    sink: Option<PlayerSink>,
    generation: i64,
    session: Option<String>,
    alive: bool,
    stops: usize,
    media_info: PlaybackMediaInfo,
}

pub struct FakePlayer {
    inner: Mutex<PlayerInner>,
}

impl FakePlayer {
    pub fn new() -> Self {
        let info = PlaybackMediaInfo {
            filename: Some("sample.mp4".into()),
            file_format: Some("mov,mp4".into()),
            file_size_bytes: Some(12_000_000),
            duration_ms: Some(20_000),
            overall_bitrate_bps: Some(4_800_000),
            video: VideoStreamInfo {
                codec: Some("h264".into()),
                pixel_format: Some("yuv420p".into()),
                surface_format: None,
                width: Some(1920),
                height: Some(1080),
                display_width: Some(1920),
                display_height: Some(1080),
                fps: Some(25.0),
                container_fps: Some(25.0),
                bitrate_bps: Some(3_200_000),
                aspect_ratio: Some(1.7778),
                color_matrix: Some("bt.709".into()),
                color_range: Some("tv".into()),
                rotation: Some(0.0),
                hwdec: Some("d3d11va".into()),
            },
            audio: AudioStreamInfo {
                codec: Some("aac".into()),
                samplerate_hz: Some(48000),
                channels: Some(2),
                sample_format: Some("floatp".into()),
                bitrate_bps: Some(128_000),
                output_device: Some("wasapi".into()),
            },
            buffer: BufferStatusInfo {
                cache_duration_ms: Some(750),
                buffering_percent: Some(100.0),
                paused_for_cache: Some(false),
                cache_speed_bps: Some(1_000_000),
            },
            render: RenderStatusInfo {
                video_output: Some("gpu-next".into()),
                hwdec_current: Some("d3d11va".into()),
                display_fps: Some(60.0),
                display_sync_active: Some(true),
                frame_drop_count: Some(0),
                decoder_drop_frame_count: Some(0),
            },
            sampled_at_ms: 1,
        };
        let inner = PlayerInner {
            media_info: info,
            ..PlayerInner::default()
        };
        Self {
            inner: Mutex::new(inner),
        }
    }

    pub fn set_media_info(&self, info: PlaybackMediaInfo) {
        self.inner.lock().unwrap().media_info = info;
    }

    pub fn loads(&self) -> Vec<LoadRecord> {
        self.inner.lock().unwrap().loads.clone()
    }

    pub fn commands(&self) -> Vec<(String, i64, PlayerCommand)> {
        self.inner.lock().unwrap().commands.clone()
    }

    pub fn stops(&self) -> usize {
        self.inner.lock().unwrap().stops
    }

    /// 用最近一次 load 的代次把信号送进播放服务的 sink。
    pub fn emit(&self, signal: PlaybackSignal) {
        let generation = self.inner.lock().unwrap().generation;
        self.emit_as(generation, signal);
    }

    /// 指定代次发送信号（用于验证旧代次事件被丢弃）。
    pub fn emit_as(&self, generation: i64, signal: PlaybackSignal) {
        let sink = self.inner.lock().unwrap().sink.clone();
        if let Some(sink) = sink {
            (sink)(generation, signal);
        }
    }
}

#[async_trait]
impl PlayerPort for FakePlayer {
    async fn load(
        &self,
        session_id: &str,
        generation: i64,
        path: &str,
        options: PlayerOptions,
        sink: PlayerSink,
    ) -> DomainResult<()> {
        let mut guard = self.inner.lock().unwrap();
        guard.loads.push(LoadRecord {
            session_id: session_id.to_string(),
            generation,
            path: path.to_string(),
            options,
        });
        guard.sink = Some(sink);
        guard.generation = generation;
        guard.session = Some(session_id.to_string());
        guard.alive = true;
        Ok(())
    }

    async fn command(
        &self,
        session_id: &str,
        generation: i64,
        command: PlayerCommand,
    ) -> DomainResult<()> {
        self.inner
            .lock()
            .unwrap()
            .commands
            .push((session_id.to_string(), generation, command));
        Ok(())
    }

    async fn stop(&self, session_id: &str) -> DomainResult<()> {
        let mut guard = self.inner.lock().unwrap();
        guard.stops += 1;
        if guard.session.as_deref() == Some(session_id) {
            guard.session = None;
            guard.alive = false;
        }
        Ok(())
    }

    async fn shutdown_all(&self) -> DomainResult<()> {
        let mut guard = self.inner.lock().unwrap();
        guard.session = None;
        guard.alive = false;
        Ok(())
    }

    fn is_alive(&self, session_id: &str) -> bool {
        let guard = self.inner.lock().unwrap();
        guard.alive && guard.session.as_deref() == Some(session_id)
    }

    fn active_session(&self) -> Option<String> {
        self.inner.lock().unwrap().session.clone()
    }

    async fn window_rect(&self, _session_id: &str) -> DomainResult<Option<WindowRect>> {
        Ok(Some(WindowRect {
            x: 0,
            y: 0,
            width: 1280,
            height: 720,
        }))
    }

    async fn set_window_rect(
        &self,
        _session_id: &str,
        rect: WindowRect,
    ) -> DomainResult<WindowRect> {
        Ok(rect)
    }

    async fn set_fullscreen(&self, _session_id: &str, _fullscreen: bool) -> DomainResult<()> {
        Ok(())
    }

    async fn media_info(
        &self,
        session_id: &str,
        _generation: i64,
    ) -> DomainResult<PlaybackMediaInfo> {
        let guard = self.inner.lock().unwrap();
        if guard.session.as_deref() != Some(session_id) || !guard.alive {
            return Err(DomainError::NotFound("播放会话已失效".into()));
        }
        Ok(guard.media_info.clone())
    }
}

// ───────────────────────── 装配 ─────────────────────────

pub struct Harness {
    pub store: SqliteStore,
    pub ports: SharedPorts,
    pub dispatcher: Arc<JobDispatcher>,
    pub relay: Arc<OutboxRelay>,
    pub playback: Arc<PlaybackService>,
    pub events: Arc<MemoryEvents>,
    pub counters: Arc<Counters>,
    pub metadata: Arc<FakeMetadata>,
    pub images: Arc<FakeImages>,
    pub prober: Arc<FakeProber>,
    pub subtitles: Arc<FakeSubtitles>,
    pub system: Arc<FakeSystem>,
    pub player: Arc<FakePlayer>,
    pub media_root: PathBuf,
    pub data_dir: PathBuf,
    pub db_path: PathBuf,
    // 放在最后声明：字段按声明顺序析构，先关库再删临时目录。
    pub dir: tempfile::TempDir,
}

impl Harness {
    pub async fn new() -> Self {
        Self::with_extra_handlers(Vec::new()).await
    }

    pub async fn with_extra_handlers(extra: Vec<Arc<dyn JobHandler>>) -> Self {
        Self::build(extra, None).await
    }

    /// 用真实播放器端口装配（G0 真机 Spike 使用）。
    pub async fn with_player(player: Arc<dyn PlayerPort>) -> Self {
        Self::build(Vec::new(), Some(player)).await
    }

    async fn build(
        extra: Vec<Arc<dyn JobHandler>>,
        player_override: Option<Arc<dyn PlayerPort>>,
    ) -> Self {
        let dir = tempfile::tempdir().expect("临时目录");
        let media_root = dir.path().join("media");
        std::fs::create_dir_all(&media_root).expect("媒体目录");
        let data_dir = dir.path().join("data");
        std::fs::create_dir_all(&data_dir).expect("数据目录");
        let db_path = data_dir.join("luma.db");

        let store = SqliteStore::open(&db_path).await.expect("打开数据库");
        let repos = sqlite_repos(&store);

        let metadata = Arc::new(FakeMetadata::new(true));
        let images = Arc::new(FakeImages::new());
        let prober = Arc::new(FakeProber::new());
        let subtitles = Arc::new(FakeSubtitles::new());
        let system = Arc::new(FakeSystem::new());
        let fake_player = Arc::new(FakePlayer::new());
        let player: Arc<dyn PlayerPort> = match player_override {
            Some(real) => real,
            None => fake_player.clone(),
        };
        let events = Arc::new(MemoryEvents::new());
        let counters = Arc::new(Counters::new());

        let ports: SharedPorts = Arc::new(Ports {
            library: repos.library.clone(),
            sources: repos.sources.clone(),
            files: repos.files.clone(),
            items: repos.items.clone(),
            progress: repos.progress.clone(),
            jobs: repos.jobs.clone(),
            outbox: repos.outbox.clone(),
            sessions: repos.sessions.clone(),
            metadata: metadata.clone(),
            images: images.clone(),
            prober: prober.clone(),
            subtitles: subtitles.clone(),
            credentials: Arc::new(MemoryCredentialStore::default()),
            settings: repos.settings.clone(),
            fs: Arc::new(RealFileSystem),
            chunks: repos.chunks.clone(),
            player: player.clone(),
            ai_runtime: Arc::new(UnavailableAiRuntime),
            vector: Arc::new(NoVectorIndex),
            system: system.clone(),
            events: events.clone(),
            diagnostics: counters.clone(),
            data_dir: data_dir.to_string_lossy().to_string(),
        });

        let mut handlers: Vec<Arc<dyn JobHandler>> = vec![
            Arc::new(ScanWalkHandler),
            Arc::new(ParseHandler),
            Arc::new(ProbeHandler),
            Arc::new(MatchHandler),
            Arc::new(ImageHandler),
            Arc::new(AiSubtitleHandler),
        ];
        handlers.extend(extra);

        let dispatcher = Arc::new(JobDispatcher::new(ports.clone(), handlers));
        let relay = Arc::new(OutboxRelay::new(ports.clone()));
        let playback = Arc::new(PlaybackService::new(ports.clone()));

        Self {
            store,
            ports,
            dispatcher,
            relay,
            playback,
            events,
            counters,
            metadata,
            images,
            prober,
            subtitles,
            system,
            player: fake_player,
            media_root,
            data_dir,
            db_path,
            dir,
        }
    }

    pub fn write_media(&self, relative: &str, contents: &[u8]) -> PathBuf {
        let path = self.media_root.join(relative);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("创建子目录");
        }
        std::fs::write(&path, contents).expect("写入媒体文件");
        path
    }

    pub fn path_str(path: &Path) -> String {
        path.to_string_lossy().to_string()
    }

    /// 反复推进 outbox 与任务队列，直到两者都没有可做的工作。
    pub async fn settle(&self) {
        for _ in 0..400 {
            let mut worked = false;
            if self.relay.tick().await.unwrap_or(0) > 0 {
                worked = true;
            }
            while self.dispatcher.tick().await.unwrap_or(false) {
                worked = true;
            }
            if !worked {
                return;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!("任务队列未在预期轮次内收敛");
    }

    pub async fn add_source_and_scan(&self) -> (SourceSummary, ScanReceipt) {
        let source =
            luma_application::library::add_source(&self.ports, &Self::path_str(&self.media_root))
                .await
                .expect("添加来源");
        let receipt = luma_application::library::start_scan(&self.ports, &source.id)
            .await
            .expect("启动扫描");
        self.settle().await;
        let source = self.ports.sources.get(&source.id).await.expect("来源");
        (source, receipt)
    }

    pub async fn file_by_name(&self, file_name: &str) -> FileRecord {
        let row: (String,) = sqlx::query_as("SELECT id FROM media_files WHERE path LIKE ?")
            .bind(format!("%{file_name}"))
            .fetch_one(self.store.reader())
            .await
            .expect("查询文件");
        self.ports.files.get(&row.0).await.expect("文件记录")
    }

    pub async fn counter(&self, name: &str) -> i64 {
        self.counter_now(name)
    }

    /// 同步读取诊断计数器（供轮询闭包使用）。
    pub fn counter_now(&self, name: &str) -> i64 {
        self.counters
            .snapshot()
            .into_iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v)
            .unwrap_or(0)
    }
}

/// 电影候选。
pub fn movie_candidate(tmdb_id: i64, title: &str, year: i32) -> Candidate {
    Candidate {
        tmdb_id,
        kind: CandidateKind::Movie,
        title: title.into(),
        original_title: None,
        year: Some(year),
        popularity_prior: 0.8,
        seasons: vec![],
        poster_path: None,
        overview: None,
    }
}

/// 剧集候选。
pub fn series_candidate(
    tmdb_id: i64,
    title: &str,
    year: Option<i32>,
    seasons: Vec<i32>,
) -> Candidate {
    Candidate {
        tmdb_id,
        kind: CandidateKind::Series,
        title: title.into(),
        original_title: None,
        year,
        popularity_prior: 0.8,
        seasons,
        poster_path: None,
        overview: None,
    }
}

/// 带海报与背景图的 TMDB 详情。
pub fn details(title: &str, year: i32) -> MetadataDetails {
    MetadataDetails {
        title: title.into(),
        original_title: None,
        overview: Some("一部关于潮汐与港口的测试影片。".into()),
        release_date: Some(format!("{year}-03-31")),
        runtime_min: Some(136),
        vote_average_x10: Some(82),
        genres: vec!["科幻".into(), "动作".into()],
        poster_path: Some("/poster123.jpg".into()),
        backdrop_path: Some("/backdrop456.jpg".into()),
        seasons: vec![1, 2],
        dominant_color: Some("#101820".into()),
    }
}

/// 生成 SRT 字幕文本：每句 3 秒。
pub fn srt(lines: &[&str]) -> String {
    let mut out = String::new();
    for (i, line) in lines.iter().enumerate() {
        let start = i * 3;
        let end = start + 3;
        out.push_str(&format!(
            "{}\n00:00:{:02},000 --> 00:00:{:02},000\n{}\n\n",
            i + 1,
            start,
            end,
            line
        ));
    }
    out
}
