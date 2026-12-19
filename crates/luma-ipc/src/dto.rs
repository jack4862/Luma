//! 跨边界 DTO。时间一律为 UTC 毫秒整数；枚举显式 camelCase。

use luma_domain::playback::{PlaybackState, PlayerSnapshot, TrackKind};
use luma_domain::policy::PolicyDecision;
use luma_domain::scoring::{CandidateKind, MatchState, ScoreBreakdown};
use luma_domain::settings::{AppSettings, FeatureFlags};
use serde::{Deserialize, Serialize};
use specta::Type;

// ───────────────────────── 应用快照 ─────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AppSnapshot {
    pub app_version: String,
    pub schema_version: i64,
    pub read_only: bool,
    pub offline: bool,
    pub sources: Vec<SourceSummary>,
    pub jobs: JobCounts,
    pub settings: AppSettings,
    pub flags: FeatureFlags,
    pub tmdb: TmdbStatus,
    pub ai: AiStatus,
    pub playback: Option<ActiveSession>,
    pub data_dir: String,
    /// 图片自定义协议基址（如 `http://luma-image.localhost/`），前端只拼不透明 cache key。
    pub image_base_url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SourceSummary {
    pub id: String,
    pub label: String,
    pub root_path: String,
    pub online_state: OnlineState,
    pub enabled: bool,
    pub file_count: i64,
    pub item_count: i64,
    pub last_scan_at: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum OnlineState {
    Unknown,
    Online,
    Offline,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct JobCounts {
    pub queued: i64,
    pub running: i64,
    pub failed: i64,
    pub by_kind: Vec<KindCount>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct KindCount {
    pub kind: String,
    pub queued: i64,
    pub running: i64,
    pub failed: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TmdbStatus {
    /// 当前是否有可用的元数据源（TMDB 已配置，或免费公开源已启用）。
    pub configured: bool,
    /// 当前生效的数据源：`tmdb` / `public` / `none`。
    pub provider: String,
    /// 数据源展示名（如 `TMDB`、`免费公开源（Cinemeta + TVmaze）`）。
    pub provider_label: String,
    /// TMDB 凭据是否已保存（与当前生效数据源无关）。
    pub token_configured: bool,
    /// 免费公开源是否可用（随“启用在线元数据”开关变化）。
    pub public_available: bool,
    pub language: String,
    pub circuit_open: bool,
    pub retry_at_ms: Option<i64>,
    pub last_error: Option<String>,
    pub image_base_url: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct WindowRectDto {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AiStatus {
    pub enabled: bool,
    pub runtime_available: bool,
    pub decision: PolicyDecision,
    pub reason: String,
    pub indexed_items: i64,
    pub chunk_count: i64,
    pub queued_jobs: i64,
    pub model_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ActiveSession {
    pub session_id: String,
    pub generation: i64,
    pub item_id: String,
    pub file_id: String,
    pub state: PlaybackState,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticsInfo {
    pub app_version: String,
    pub schema_version: i64,
    pub data_dir: String,
    pub log_dir: String,
    pub db_path: String,
    pub counters: Vec<CounterEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CounterEntry {
    pub name: String,
    pub value: i64,
}

// ───────────────────────── 媒体库 ─────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum ItemKind {
    Movie,
    Series,
    Episode,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum SortKey {
    UpdatedAtDesc,
    LastWatchedDesc,
    TitleAsc,
    YearDesc,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LibraryQuery {
    pub kind: Option<ItemKind>,
    pub match_state: Option<MatchState>,
    pub source_id: Option<String>,
    pub query: Option<String>,
    pub sort: SortKey,
    pub cursor: Option<String>,
    pub limit: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct MediaCard {
    pub id: String,
    pub kind: ItemKind,
    pub title: String,
    pub original_title: Option<String>,
    pub year: Option<i32>,
    pub poster_key: Option<String>,
    pub backdrop_key: Option<String>,
    pub dominant_color: Option<String>,
    pub match_state: MatchState,
    pub progress_ms: Option<i64>,
    pub duration_ms: Option<i64>,
    pub completed: bool,
    pub progress_ratio: Option<f64>,
    pub updated_at: i64,
    pub last_watched_at: Option<i64>,
    pub season_number: Option<i32>,
    pub episode_number: Option<i32>,
    pub parent_id: Option<String>,
    pub parent_title: Option<String>,
    pub primary_file_id: Option<String>,
    pub file_count: i64,
    pub missing_files: i64,
    pub has_ai: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct MediaCardPage {
    pub items: Vec<MediaCard>,
    pub next_cursor: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct MediaDetail {
    pub card: MediaCard,
    pub overview: Option<String>,
    pub genres: Vec<String>,
    pub runtime_min: Option<i32>,
    pub vote_average_x10: Option<i32>,
    pub release_date: Option<String>,
    pub match_score: Option<f64>,
    pub match_source: Option<String>,
    pub metadata_rev: i64,
    pub tmdb_id: Option<i64>,
    pub files: Vec<FileSummary>,
    pub seasons: Vec<i32>,
    pub episodes: Vec<MediaCard>,
    pub ai: ItemAiStatus,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct FileSummary {
    pub id: String,
    /// 仅路径末两级，避免把完整磁盘路径暴露给 WebView。
    pub display_path: String,
    pub size_bytes: i64,
    pub missing: bool,
    pub probe_state: String,
    pub resolution: Option<String>,
    pub video_codec: Option<String>,
    pub audio_codec: Option<String>,
    pub duration_ms: Option<i64>,
    pub is_primary: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ItemAiStatus {
    pub indexed: bool,
    pub chunk_count: i64,
    pub model_id: Option<String>,
    pub last_run_at: Option<i64>,
}

// ───────────────────────── 任务 ─────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct JobSummary {
    pub id: String,
    pub kind: String,
    pub state: String,
    pub attempts: i64,
    pub max_attempts: i64,
    pub available_at: i64,
    pub last_error_kind: Option<String>,
    pub last_error_message: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct JobSummaryPage {
    pub items: Vec<JobSummary>,
    pub next_cursor: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct JobProgress {
    pub job_id: String,
    pub kind: String,
    pub phase: String,
    pub processed: i64,
    pub total: Option<i64>,
    pub message: Option<String>,
    pub terminal: bool,
    pub state: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ScanReceipt {
    pub job_id: String,
    pub scan_id: String,
    pub accepted: bool,
}

// ───────────────────────── 播放 ─────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlayRequest {
    pub file_id: String,
    pub request_id: String,
    pub start_ms: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackReceipt {
    pub session_id: String,
    pub generation: i64,
    pub file_id: String,
    pub item_id: String,
    pub resume_ms: i64,
    pub initial: PlayerSnapshot,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum PlaybackCommand {
    Play,
    Pause,
    TogglePause,
    Seek {
        #[serde(rename = "positionMs")]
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
        kind: TrackKind,
        #[serde(rename = "trackId")]
        track_id: Option<i64>,
    },
    /// 切换画面显示模式与缩放（实时作用于当前会话）。
    SetPicture {
        #[serde(rename = "pictureMode")]
        picture_mode: String,
        #[serde(rename = "zoomPercent")]
        zoom_percent: i64,
    },
    Stop,
}

/// 进度条悬停预览帧：对应时间点的本地视频画面（JPEG data URL）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PreviewFrameDto {
    pub time_ms: i64,
    pub data_url: String,
}

/// 播放信息面板（Tab）使用的媒体/链路详细信息。未知或不可用的字段为 null。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackMediaInfo {
    pub filename: Option<String>,
    pub file_format: Option<String>,
    pub file_size_bytes: Option<i64>,
    pub duration_ms: Option<i64>,
    /// 容器平均码率（由文件大小与时长计算，字节/秒 → bit/s）。
    pub overall_bitrate_bps: Option<i64>,
    pub video: VideoStreamInfo,
    pub audio: AudioStreamInfo,
    pub buffer: BufferStatusInfo,
    pub render: RenderStatusInfo,
    /// 采集时刻（UTC 毫秒），用于判断信息是否实时刷新。
    pub sampled_at_ms: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct VideoStreamInfo {
    pub codec: Option<String>,
    /// 解码输出像素格式：硬解时取 `video-params/hw-pixelformat`（如 nv12），否则取 `video-params/pixelformat`。
    pub pixel_format: Option<String>,
    /// 硬件解码表面格式（如 d3d11）；软件解码时为 null。
    pub surface_format: Option<String>,
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub display_width: Option<i64>,
    pub display_height: Option<i64>,
    /// 当前显示帧率（mpv estimated-vf-fps，缺失时回退 container-fps）。
    pub fps: Option<f64>,
    pub container_fps: Option<f64>,
    pub bitrate_bps: Option<i64>,
    pub aspect_ratio: Option<f64>,
    pub color_matrix: Option<String>,
    pub color_range: Option<String>,
    pub rotation: Option<f64>,
    pub hwdec: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AudioStreamInfo {
    pub codec: Option<String>,
    pub samplerate_hz: Option<i64>,
    pub channels: Option<i64>,
    pub sample_format: Option<String>,
    pub bitrate_bps: Option<i64>,
    pub output_device: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct BufferStatusInfo {
    pub cache_duration_ms: Option<i64>,
    /// 0–100；本地文件可能为 null。
    pub buffering_percent: Option<f64>,
    pub paused_for_cache: Option<bool>,
    /// 字节/秒。
    pub cache_speed_bps: Option<i64>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct RenderStatusInfo {
    pub video_output: Option<String>,
    pub hwdec_current: Option<String>,
    pub display_fps: Option<f64>,
    pub display_sync_active: Option<bool>,
    pub frame_drop_count: Option<i64>,
    pub decoder_drop_frame_count: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CommandReceipt {
    pub accepted: bool,
    pub generation: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlaybackSubscribeRequest {
    pub session_id: String,
}

// ───────────────────────── 匹配 ─────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct MatchCandidateDto {
    pub tmdb_id: i64,
    pub kind: CandidateKind,
    pub title: String,
    pub original_title: Option<String>,
    pub year: Option<i32>,
    pub overview: Option<String>,
    pub poster_path: Option<String>,
    pub score: f64,
    pub breakdown: ScoreBreakdown,
    pub hard_conflicts: Vec<String>,
    pub decision: MatchState,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct MatchCandidatePage {
    pub parsed_title: String,
    pub parsed_year: Option<i32>,
    pub parsed_season: Option<i32>,
    pub parsed_episode: Option<i32>,
    pub parser_version: i32,
    pub decision: MatchState,
    pub reason: String,
    pub candidates: Vec<MatchCandidateDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MatchConfirmRequest {
    pub file_id: String,
    pub tmdb_id: i64,
    pub kind: CandidateKind,
    pub title: String,
    pub original_title: Option<String>,
    pub year: Option<i32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct MatchImpact {
    pub file_id: String,
    pub current_item_id: Option<String>,
    pub preview_title: String,
    pub will_create_series: bool,
    pub affected_files: i64,
    pub will_keep_progress: bool,
}

// ───────────────────────── 手动搜索匹配 ─────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ManualSearchRequest {
    pub file_id: String,
    pub query: String,
}

/// 手动搜索匹配：在线元数据候选（含缩略图缓存键与匹配方式）。
#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ManualMetadataResult {
    pub tmdb_id: i64,
    pub kind: CandidateKind,
    pub title: String,
    pub original_title: Option<String>,
    pub year: Option<i32>,
    pub overview: Option<String>,
    /// 缩略图缓存键（已下载至本地图片缓存时返回），前端拼 `imageBaseUrl` 展示。
    pub poster_key: Option<String>,
    pub source: String,
    /// 匹配方式：编号精准匹配 / 精准匹配 / 前缀匹配 / 模糊匹配 / 来源推荐。
    pub match_kind: String,
    pub relevance: f64,
}

/// 手动搜索匹配：本地全量视频资源条目（缩略图、完整文件名、路径与已绑定元数据）。
#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ManualVideoResource {
    pub file_id: String,
    pub file_name: String,
    pub display_path: String,
    pub parsed_title: String,
    pub parsed_year: Option<i32>,
    pub size_bytes: i64,
    pub match_state: MatchState,
    pub metadata_title: Option<String>,
    pub metadata_original_title: Option<String>,
    pub metadata_year: Option<i32>,
    pub tmdb_id: Option<i64>,
    pub kind: Option<CandidateKind>,
    pub poster_key: Option<String>,
    pub is_current: bool,
    pub match_kind: String,
    pub relevance: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ManualSearchPage {
    pub query: String,
    pub target_file_id: String,
    pub target_file_name: String,
    pub target_display_path: String,
    pub metadata: Vec<ManualMetadataResult>,
    pub local_videos: Vec<ManualVideoResource>,
    pub metadata_error: Option<String>,
}

// ───────────────────────── AI 与检索 ─────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SearchRequest {
    pub query: String,
    pub kind: Option<ItemKind>,
    pub year: Option<i32>,
    pub item_id: Option<String>,
    pub source_id: Option<String>,
    pub cursor: Option<String>,
    pub limit: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SearchResult {
    pub chunk_id: i64,
    pub item_id: String,
    pub item_title: String,
    pub item_kind: ItemKind,
    pub year: Option<i32>,
    pub poster_key: Option<String>,
    pub dominant_color: Option<String>,
    pub file_id: Option<String>,
    pub source_kind: String,
    pub start_ms: i64,
    pub end_ms: i64,
    pub text: String,
    pub summary: String,
    pub score: f64,
    pub lex_rank: Option<i64>,
    pub sem_rank: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SearchPage {
    pub items: Vec<SearchResult>,
    pub next_cursor: Option<String>,
    pub query_hash: String,
    pub semantic_available: bool,
    /// `none` / `like`（单字降级）/ `lexicalOnly`（无语义路）
    pub degraded: String,
    pub took_ms: i64,
}

// ───────────────────────── 设置 ─────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AiToggleRequest {
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TokenRequest {
    pub token: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LinkRequest {
    pub url: String,
}
