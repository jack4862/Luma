//! IPC 契约：DTO、AppError 与 TypeScript 类型导出。
//!
//! 所有跨边界 DTO 由 Rust 定义；`cargo run -p luma-ipc --bin export-bindings`
//! 生成 `apps/desktop-web/src/bindings.ts`，CI 用 `git diff --exit-code` 防漂移。

pub mod dto;
pub mod error;

pub use dto::*;
pub use error::AppError;

/// 暴露给 WebView 的命令白名单（与 `AppManifest::commands` 保持一致，由契约测试校验）。
pub const COMMANDS: &[&str] = &[
    "app_snapshot",
    "settings_update",
    "library_query",
    "continue_watching",
    "media_detail",
    "source_add",
    "source_remove",
    "scan_start",
    "scan_cancel",
    "job_list",
    "job_retry",
    "job_cancel",
    "playback_play",
    "playback_subscribe",
    "playback_command",
    "playback_stop",
    "playback_snapshot",
    "playback_media_info",
    "playback_preview_frame",
    "playback_window_rect",
    "playback_window_set_rect",
    "match_candidates",
    "match_search",
    "match_preview",
    "match_confirm",
    "match_clear",
    "tmdb_set_token",
    "tmdb_clear_token",
    "tmdb_test",
    "rematch_unmatched",
    "ai_set_enabled",
    "ai_enqueue",
    "ai_search",
    "ai_delete",
    "external_link_open",
    "diagnostics_info",
];
