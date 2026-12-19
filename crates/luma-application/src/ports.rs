//! 端口：应用层对外部世界的抽象。适配器实现这些 trait。

use crate::records::*;
use async_trait::async_trait;
use luma_domain::error::DomainResult;
use luma_domain::parser::ParsedName;
use luma_domain::playback::{PlaybackSignal, PlayerSnapshot};
use luma_domain::scoring::{Candidate, CandidateKind};
use luma_domain::settings::AppSettings;
use luma_ipc::{
    ItemKind, JobCounts, JobSummaryPage, LibraryQuery, MatchImpact, MediaCard, MediaCardPage,
    MediaDetail, OnlineState, SourceSummary, TmdbStatus,
};
use std::sync::Arc;

pub type PlayerSink = Arc<dyn Fn(i64, PlaybackSignal) + Send + Sync>;

#[async_trait]
pub trait LibraryRepo: Send + Sync {
    async fn query(&self, q: &LibraryQuery) -> DomainResult<MediaCardPage>;
    async fn continue_watching(&self, limit: i64) -> DomainResult<Vec<MediaCard>>;
    async fn detail(&self, item_id: &str) -> DomainResult<MediaDetail>;
}

#[async_trait]
pub trait SourceRepo: Send + Sync {
    async fn list(&self) -> DomainResult<Vec<SourceSummary>>;
    async fn get(&self, id: &str) -> DomainResult<SourceSummary>;
    async fn add(&self, root_path: &str, label: &str) -> DomainResult<SourceSummary>;
    async fn remove(&self, id: &str) -> DomainResult<()>;
    async fn set_online(&self, id: &str, online: OnlineState) -> DomainResult<()>;
    async fn all_roots(&self) -> DomainResult<Vec<(String, String)>>;
}

#[async_trait]
pub trait FileRepo: Send + Sync {
    /// 同一事务写入文件、扫描统计与 outbox 事件。
    async fn upsert_seen(
        &self,
        source_id: &str,
        scan_id: &str,
        files: &[ScannedFile],
    ) -> DomainResult<(i64, i64)>;
    async fn mark_missing(
        &self,
        source_id: &str,
        scan_id: &str,
        grace_hours: i64,
    ) -> DomainResult<i64>;
    async fn get(&self, file_id: &str) -> DomainResult<FileRecord>;
    async fn pending_parse(&self, limit: i64) -> DomainResult<Vec<FileRecord>>;
    async fn set_parse_result(
        &self,
        file_id: &str,
        parsed: &ParsedName,
        state: &str,
    ) -> DomainResult<()>;
    async fn set_probe_result(&self, file_id: &str, info: &TechnicalInfo) -> DomainResult<()>;
    async fn set_probe_failed(&self, file_id: &str, reason: &str) -> DomainResult<()>;
    async fn files_for_item(&self, item_id: &str) -> DomainResult<Vec<FileRecord>>;
    async fn count_for_source(&self, source_id: &str) -> DomainResult<i64>;
    async fn scan_state(&self, scan_id: &str) -> DomainResult<Option<String>>;
    async fn create_scan(&self, source_id: &str, mode: &str) -> DomainResult<String>;
    async fn finish_scan(
        &self,
        scan_id: &str,
        state: &str,
        added: i64,
        updated: i64,
        missing: i64,
        error: Option<&str>,
    ) -> DomainResult<()>;
}

#[async_trait]
pub trait ItemRepo: Send + Sync {
    /// 按解析结果创建占位作品（电影或 剧集 + 单集），并把文件绑定到最具体的作品上。
    async fn ensure_placeholder(&self, file_id: &str, parsed: &ParsedName) -> DomainResult<String>;
    async fn apply_match(&self, apply: &MatchApply) -> DomainResult<String>;
    async fn clear_match(&self, file_id: &str) -> DomainResult<()>;
    async fn item_for_file(&self, file_id: &str) -> DomainResult<Option<String>>;
    /// 作品（或单集所属的父剧集）是否尚未绑定任何 TMDB 条目。
    /// 用于区分“未匹配占位条目”和“已匹配作品”，避免解除匹配误删占位条目。
    async fn item_without_tmdb(&self, item_id: &str) -> DomainResult<bool>;
    async fn impact(
        &self,
        file_id: &str,
        preview_title: &str,
        will_create_series: bool,
    ) -> DomainResult<MatchImpact>;
    async fn delete_orphan(&self, item_id: &str) -> DomainResult<()>;
    async fn needs_match(&self, file_id: &str) -> DomainResult<bool>;
    /// 返回仍需要匹配（未绑定或待确认）的文件 ID 列表；分集的匹配状态按其父剧集判断。
    async fn files_needing_match(&self) -> DomainResult<Vec<String>>;
    /// 返回全量本地视频资源（含所属作品/父剧集的有效元数据绑定），供手动搜索匹配使用。
    async fn list_video_resources(&self) -> DomainResult<Vec<VideoResourceRow>>;
    async fn mark_review(
        &self,
        item_id: &str,
        score: Option<f64>,
        reason: Option<&str>,
    ) -> DomainResult<()>;
}

#[async_trait]
pub trait ProgressRepo: Send + Sync {
    async fn get(&self, item_id: &str) -> DomainResult<Option<ProgressRecord>>;
    async fn upsert(
        &self,
        item_id: &str,
        position_ms: i64,
        duration_ms: Option<i64>,
        completed: bool,
        now: i64,
    ) -> DomainResult<()>;
}

#[async_trait]
pub trait JobRepo: Send + Sync {
    async fn enqueue(&self, spec: JobSpec) -> DomainResult<Option<String>>;
    async fn claim(
        &self,
        kinds: &[String],
        now: i64,
        lease_ms: i64,
    ) -> DomainResult<Option<JobRecord>>;
    /// 回收租约过期的任务（进程崩溃后的自愈路径）。
    async fn requeue_expired(&self, now: i64) -> DomainResult<i64>;
    async fn renew(&self, job_id: &str, now: i64, lease_ms: i64) -> DomainResult<()>;
    async fn complete(&self, job_id: &str, now: i64) -> DomainResult<()>;
    async fn fail(
        &self,
        job_id: &str,
        now: i64,
        kind: &str,
        message: &str,
        next_available_at: Option<i64>,
        terminal: bool,
    ) -> DomainResult<()>;
    async fn cancel(&self, job_id: &str, now: i64) -> DomainResult<()>;
    async fn retry(&self, job_id: &str, now: i64) -> DomainResult<()>;
    /// 策略延后：重新排队但不消耗 attempts（与失败重试不同）。
    async fn defer(
        &self,
        job_id: &str,
        now: i64,
        next_available_at: i64,
        kind: &str,
        message: &str,
    ) -> DomainResult<()>;
    async fn list(
        &self,
        kind: Option<&str>,
        cursor: Option<&str>,
        limit: i64,
    ) -> DomainResult<JobSummaryPage>;
    async fn counts(&self) -> DomainResult<JobCounts>;
    async fn get(&self, job_id: &str) -> DomainResult<JobRecord>;
    async fn find_by_key(&self, key: &str) -> DomainResult<Option<JobRecord>>;
    async fn count_queued(&self, kind: &str) -> DomainResult<i64>;
}

#[async_trait]
pub trait SessionRepo: Send + Sync {
    async fn create(
        &self,
        session_id: &str,
        item_id: &str,
        file_id: &str,
        generation: i64,
        now: i64,
    ) -> DomainResult<()>;
    async fn checkpoint(
        &self,
        session_id: &str,
        state: &str,
        checkpoint_ms: i64,
        now: i64,
    ) -> DomainResult<()>;
    async fn finish(
        &self,
        session_id: &str,
        state: &str,
        exit_kind: &str,
        checkpoint_ms: i64,
        now: i64,
    ) -> DomainResult<()>;
    /// 启动时把上次未正常结束的会话标记为 crashed，返回条数。
    async fn mark_interrupted(&self, now: i64) -> DomainResult<i64>;
}

#[derive(Debug, Clone, Copy)]
pub struct SystemSnapshot {
    pub on_battery: bool,
    pub charging: bool,
    pub free_memory_ratio: f64,
    pub free_disk_ratio: f64,
}

pub trait SystemPort: Send + Sync {
    fn snapshot(&self, data_dir: &str) -> SystemSnapshot;
}

#[async_trait]
pub trait OutboxRepo: Send + Sync {
    async fn claim(&self, now: i64, limit: i64) -> DomainResult<Vec<OutboxRecord>>;
    async fn mark_published(&self, ids: &[String], now: i64) -> DomainResult<()>;
    async fn mark_failed(&self, id: &str, now: i64, next_at: i64, err: &str) -> DomainResult<()>;
}

#[async_trait]
pub trait MetadataPort: Send + Sync {
    async fn search(
        &self,
        title: &str,
        year: Option<i32>,
        kind: CandidateKind,
    ) -> DomainResult<Vec<Candidate>>;
    /// 手动关键词搜索：默认同时检索电影与剧集；路由层覆盖为跨可用来源聚合。
    async fn manual_search(&self, query: &str) -> DomainResult<Vec<Candidate>> {
        let mut out = self.search(query, None, CandidateKind::Movie).await?;
        match self.search(query, None, CandidateKind::Series).await {
            Ok(series) => out.extend(series),
            Err(err) if out.is_empty() => return Err(err),
            Err(_) => {}
        }
        Ok(out)
    }
    async fn details(
        &self,
        tmdb_id: i64,
        kind: CandidateKind,
    ) -> DomainResult<Option<MetadataDetails>>;
    fn status(&self) -> TmdbStatus;
    /// 重新加载凭据与语言设置（保存或清除凭据后调用），默认无操作。
    async fn refresh(&self) -> DomainResult<()> {
        Ok(())
    }
}

#[async_trait]
pub trait ImagePort: Send + Sync {
    /// 需要的图片不存在时立即下载并落盘；返回缓存键。
    async fn request(&self, tmdb_path: &str, size: &str) -> DomainResult<ImageState>;
    /// 协议层按不透明 cache key 解析本地相对路径。
    async fn resolve(&self, cache_key: &str) -> DomainResult<Option<String>>;
    async fn touch(&self, cache_key: &str) -> DomainResult<()>;
}

#[async_trait]
pub trait ProberPort: Send + Sync {
    async fn probe(&self, path: &str) -> DomainResult<TechnicalInfo>;
}

#[async_trait]
pub trait SubtitlePort: Send + Sync {
    async fn list_embedded(&self, path: &str) -> DomainResult<Vec<SubtitleTrackRef>>;
    async fn extract(&self, path: &str, stream_index: i64) -> DomainResult<String>;
    /// 同目录外挂字幕（仅限来源根目录内），返回解码后的文本。
    async fn sidecar_text(&self, path: &str, allowed_root: &str) -> DomainResult<Option<String>>;
}

#[async_trait]
pub trait CredentialStore: Send + Sync {
    async fn get(&self, service: &str, account: &str) -> DomainResult<Option<String>>;
    async fn set(&self, service: &str, account: &str, secret: &str) -> DomainResult<()>;
    async fn delete(&self, service: &str, account: &str) -> DomainResult<()>;
}

#[async_trait]
pub trait SettingsRepo: Send + Sync {
    async fn get(&self) -> DomainResult<AppSettings>;
    async fn put(&self, settings: &AppSettings) -> DomainResult<()>;
}

pub type WalkProgress = Arc<dyn Fn(i64) + Send + Sync>;

#[async_trait]
pub trait FileSystemPort: Send + Sync {
    async fn collect(
        &self,
        root: &str,
        ignore_ext: &[String],
        cancel: Arc<std::sync::atomic::AtomicBool>,
        progress: WalkProgress,
    ) -> DomainResult<Vec<ScannedFile>>;
    fn exists(&self, path: &str) -> bool;
    fn canonical(&self, path: &str) -> DomainResult<String>;
}

#[derive(Debug, Clone, Default)]
pub struct SearchFilters {
    pub item_id: Option<String>,
    pub kind: Option<ItemKind>,
    pub year: Option<i32>,
    pub source_id: Option<String>,
}

#[derive(Debug, Clone)]
pub struct NewChunk {
    pub source_kind: String,
    pub start_ms: i64,
    pub end_ms: i64,
    pub text: String,
    pub summary: String,
    pub search_text: String,
    pub model_id: String,
    pub model_hash: String,
    pub prompt_version: String,
}

#[derive(Debug, Clone)]
pub struct ChunkView {
    pub chunk_id: i64,
    pub item_id: String,
    pub item_title: String,
    pub item_kind: ItemKind,
    pub year: Option<i32>,
    pub poster_key: Option<String>,
    pub dominant_color: Option<String>,
    pub file_id: String,
    pub source_kind: String,
    pub start_ms: i64,
    pub end_ms: i64,
    pub text: String,
    pub summary: String,
}

#[async_trait]
pub trait ChunkRepo: Send + Sync {
    /// 替换某个 (作品, 文件, 来源类型) 下的全部派生片段，返回写入条数。
    async fn replace_chunks(
        &self,
        item_id: &str,
        file_id: &str,
        source_kind: &str,
        model_hash: &str,
        prompt_version: &str,
        chunks: &[NewChunk],
    ) -> DomainResult<i64>;
    async fn count_for_item(&self, item_id: &str) -> DomainResult<i64>;
    async fn delete_item(&self, item_id: &str) -> DomainResult<()>;
    async fn stats(&self) -> DomainResult<(i64, i64)>;
    /// 词法路：返回 (chunk_id, bm25 分数)，按相关性升序（bm25 越小越相关）。
    async fn lex_search(
        &self,
        expr: &str,
        filters: &SearchFilters,
        limit: i64,
    ) -> DomainResult<Vec<(i64, f64)>>;
    /// 单字降级：限定范围的 LIKE。
    async fn like_search(
        &self,
        needle: &str,
        filters: &SearchFilters,
        limit: i64,
    ) -> DomainResult<Vec<(i64, f64)>>;
    async fn hydrate(&self, chunk_ids: &[i64]) -> DomainResult<Vec<ChunkView>>;
}

#[async_trait]
pub trait PlayerPort: Send + Sync {
    async fn load(
        &self,
        session_id: &str,
        generation: i64,
        path: &str,
        options: PlayerOptions,
        sink: PlayerSink,
    ) -> DomainResult<()>;
    async fn command(
        &self,
        session_id: &str,
        generation: i64,
        command: PlayerCommand,
    ) -> DomainResult<()>;
    async fn stop(&self, session_id: &str) -> DomainResult<()>;
    async fn shutdown_all(&self) -> DomainResult<()>;
    fn is_alive(&self, session_id: &str) -> bool;
    fn active_session(&self) -> Option<String>;
    /// 播放窗口（mpv）当前矩形，供控制层窗口对齐。
    async fn window_rect(&self, session_id: &str) -> DomainResult<Option<WindowRect>>;
    /// 移动/缩放播放窗口到给定的物理像素矩形；返回实际应用的矩形（最小尺寸钳制）。
    async fn set_window_rect(&self, session_id: &str, rect: WindowRect)
        -> DomainResult<WindowRect>;
    async fn set_fullscreen(&self, session_id: &str, fullscreen: bool) -> DomainResult<()>;
    /// 读取当前会话的媒体与链路详细信息（编码、分辨率、帧率、码率、音频参数、缓冲状态等）。
    async fn media_info(
        &self,
        session_id: &str,
        generation: i64,
    ) -> DomainResult<luma_ipc::PlaybackMediaInfo>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

#[derive(Debug, Clone, PartialEq)]
pub enum PlayerCommand {
    Play,
    Pause,
    TogglePause,
    Seek {
        position_ms: i64,
    },
    SetSpeed {
        speed: f32,
    },
    SetVolume {
        volume: f32,
    },
    SetMute {
        muted: bool,
    },
    SetFullscreen {
        fullscreen: bool,
    },
    SelectTrack {
        kind: luma_domain::playback::TrackKind,
        track_id: Option<i64>,
    },
    /// 画面模式与缩放：单条命令原子下发 keepaspect / panscan / video-aspect-override / video-zoom。
    SetPicture {
        mode: String,
        zoom_percent: i64,
    },
    /// 字幕样式：字号与垂直位置。
    SetSubtitleStyle {
        font_size: i64,
        position: i64,
    },
}

#[async_trait]
pub trait AiRuntimePort: Send + Sync {
    async fn capabilities(&self) -> DomainResult<Option<AiCapabilities>>;
    async fn embed(&self, texts: &[String]) -> DomainResult<Vec<Vec<f32>>>;
}

#[async_trait]
pub trait VectorIndexPort: Send + Sync {
    fn available(&self) -> bool;
    async fn upsert(&self, entries: &[VectorEntry]) -> DomainResult<()>;
    async fn query(&self, vector: &[f32], top_k: usize) -> DomainResult<Vec<(i64, f32)>>;
    async fn delete_item(&self, item_id: &str) -> DomainResult<()>;
    async fn model_hash(&self) -> DomainResult<Option<String>>;
}

/// 事件发布（进度、任务状态等）。Tauri 层实现为 emit，测试实现为内存收集。
pub trait EventPublisher: Send + Sync {
    fn publish(&self, event: &str, payload: serde_json::Value);
    fn progress(&self, job_id: &str, progress: &luma_ipc::JobProgress);
}

/// 播放快照与事件的订阅者。
pub type PlaybackSubscriber = Arc<dyn Fn(luma_domain::playback::PlaybackEvent) + Send + Sync>;

pub trait PlaybackBroadcaster: Send + Sync {
    fn subscribe(&self, session_id: &str, subscriber: PlaybackSubscriber);
    fn unsubscribe(&self, session_id: &str);
}

/// 播放链路诊断计数器。
pub trait Diagnostics: Send + Sync {
    fn incr(&self, name: &str);
    fn snapshot(&self) -> Vec<(String, i64)>;
}

pub trait AppContext: Send + Sync {
    fn player_snapshot(&self, session_id: &str) -> Option<PlayerSnapshot>;
}
