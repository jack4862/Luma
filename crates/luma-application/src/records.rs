//! 应用层记录与事件（不含持久化细节）。

use luma_domain::parser::ParsedName;
use luma_ipc::{ItemKind, OnlineState};
use serde::{Deserialize, Serialize};
use std::time::{SystemTime, UNIX_EPOCH};

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// 图片缓存键：对 (TMDB 路径, 尺寸) 取 SHA-256 前 32 位十六进制，前端只见到不透明键。
pub fn image_cache_key(tmdb_path: &str, size: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(size.as_bytes());
    hasher.update(b":");
    hasher.update(tmdb_path.as_bytes());
    let digest = hasher.finalize();
    digest.iter().take(16).map(|b| format!("{b:02x}")).collect()
}

pub fn new_id() -> String {
    uuid::Uuid::now_v7().to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileRecord {
    pub id: String,
    pub source_id: String,
    pub item_id: Option<String>,
    pub path: String,
    pub size_bytes: i64,
    pub mtime_ns: i64,
    pub missing_since: Option<i64>,
    pub parse_state: String,
    pub probe_state: String,
    pub parsed_title: Option<String>,
    pub parsed_year: Option<i32>,
    pub parsed_season: Option<i32>,
    pub parsed_episode: Option<i32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScannedFile {
    pub path: String,
    pub normalized_path: String,
    pub size_bytes: i64,
    pub mtime_ns: i64,
    pub volume_serial: Option<String>,
    pub file_index: Option<String>,
}

/// 本地视频资源（手动搜索匹配用）：文件信息 + 所属作品/父剧集的元数据绑定。
#[derive(Debug, Clone)]
pub struct VideoResourceRow {
    pub file_id: String,
    pub path: String,
    pub size_bytes: i64,
    pub parsed_title: Option<String>,
    pub parsed_year: Option<i32>,
    pub parsed_season: Option<i32>,
    pub parsed_episode: Option<i32>,
    pub item_match_state: Option<String>,
    pub item_title: Option<String>,
    pub item_original_title: Option<String>,
    pub item_release_date: Option<String>,
    pub item_tmdb_id: Option<i64>,
    pub item_kind: Option<String>,
    pub item_poster_key: Option<String>,
    pub parent_match_state: Option<String>,
    pub parent_title: Option<String>,
    pub parent_original_title: Option<String>,
    pub parent_release_date: Option<String>,
    pub parent_tmdb_id: Option<i64>,
    pub parent_kind: Option<String>,
    pub parent_poster_key: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TechnicalInfo {
    pub duration_ms: Option<i64>,
    pub video_codec: Option<String>,
    pub audio_codec: Option<String>,
    pub width: Option<i32>,
    pub height: Option<i32>,
    pub resolution: Option<String>,
    pub audio_tracks: i32,
    pub subtitle_tracks: i32,
    pub subtitle_languages: Vec<String>,
    pub subtitle_stream_indices: Vec<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProgressRecord {
    pub item_id: String,
    pub position_ms: i64,
    pub duration_ms: Option<i64>,
    pub completed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum JobState {
    Queued,
    Leased,
    Done,
    Failed,
    Cancelled,
}

impl JobState {
    pub fn as_str(&self) -> &'static str {
        match self {
            JobState::Queued => "queued",
            JobState::Leased => "leased",
            JobState::Done => "done",
            JobState::Failed => "failed",
            JobState::Cancelled => "cancelled",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JobSpec {
    pub kind: String,
    pub payload_json: String,
    pub idempotency_key: String,
    pub priority: i32,
    pub available_at: i64,
    pub max_attempts: i32,
}

impl JobSpec {
    pub fn new(
        kind: &str,
        key: impl Into<String>,
        payload: serde_json::Value,
        priority: i32,
    ) -> Self {
        Self {
            kind: kind.to_string(),
            payload_json: payload.to_string(),
            idempotency_key: key.into(),
            priority,
            available_at: now_ms(),
            max_attempts: 5,
        }
    }

    pub fn at(
        kind: &str,
        key: impl Into<String>,
        payload: serde_json::Value,
        priority: i32,
        available_at: i64,
    ) -> Self {
        let mut spec = Self::new(kind, key, payload, priority);
        spec.available_at = available_at;
        spec
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JobRecord {
    pub id: String,
    pub kind: String,
    pub payload_json: String,
    pub state: JobState,
    pub attempts: i64,
    pub max_attempts: i64,
    pub available_at: i64,
    pub lease_until: Option<i64>,
    pub last_error_kind: Option<String>,
    pub last_error_message: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OutboxRecord {
    pub id: String,
    pub event_type: String,
    pub aggregate_id: String,
    pub payload_json: String,
    pub attempts: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OutboxEvent {
    pub aggregate_type: String,
    pub aggregate_id: String,
    pub event_type: String,
    pub payload_json: String,
    pub available_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MetadataDetails {
    pub title: String,
    pub original_title: Option<String>,
    pub overview: Option<String>,
    pub release_date: Option<String>,
    pub runtime_min: Option<i32>,
    pub vote_average_x10: Option<i32>,
    pub genres: Vec<String>,
    pub poster_path: Option<String>,
    pub backdrop_path: Option<String>,
    pub seasons: Vec<i32>,
    pub dominant_color: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ImageState {
    Ready { relative_path: String },
    Pending,
    Failed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SubtitleTrackRef {
    pub stream_index: i64,
    pub language: Option<String>,
    pub title: Option<String>,
    pub codec: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VectorEntry {
    pub chunk_id: i64,
    pub item_id: String,
    pub vector: Vec<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiCapabilities {
    pub model_id: String,
    pub model_hash: String,
    pub embedding_dim: Option<i32>,
    pub transcription: bool,
    pub scene: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlayerOptions {
    pub start_ms: i64,
    pub volume: f32,
    pub muted: bool,
    pub speed: f32,
    pub subtitle_language: String,
    pub preferred_audio_language: String,
    pub video_output: String,
    /// 画面显示模式（fit/fill/stretch/ratio16x9/ratio4x3）。
    pub picture_mode: String,
    /// 画面缩放百分比（50–200）。
    pub zoom_percent: i64,
    /// 字幕字号与垂直位置。
    pub subtitle_font_size: i64,
    pub subtitle_position: i64,
}

#[derive(Debug, Clone)]
pub struct SourceStateChange {
    pub source_id: String,
    pub online: OnlineState,
}

#[derive(Debug, Clone)]
pub struct MatchApply {
    pub file_id: String,
    pub tmdb_id: i64,
    pub kind: luma_domain::scoring::CandidateKind,
    pub title: String,
    pub original_title: Option<String>,
    pub year: Option<i32>,
    pub season: Option<i32>,
    pub episode: Option<i32>,
    pub match_state: Option<luma_domain::scoring::MatchState>,
    pub match_score: Option<f64>,
    pub details: Option<MetadataDetails>,
    /// 人工确认时，季集信息以解析结果为准；自动匹配只允许精确绑定。
    pub manual: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScanRequestPayload {
    pub source_id: String,
    pub scan_id: String,
    pub mode: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileJobPayload {
    pub file_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ItemJobPayload {
    pub item_id: String,
    pub file_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImageJobPayload {
    pub tmdb_path: String,
    pub size: String,
}

pub fn parsed_title_of(parsed: &ParsedName) -> String {
    parsed.title.clone()
}

pub fn item_kind_for(parsed: &ParsedName) -> ItemKind {
    if parsed.is_series {
        ItemKind::Episode
    } else {
        ItemKind::Movie
    }
}
