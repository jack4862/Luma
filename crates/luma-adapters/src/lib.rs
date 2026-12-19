//! 适配器层：SQLite、文件系统、TMDB、mpv、ffprobe、图片缓存、凭据与 AI 运行时。
//!
//! 依赖方向：适配器 → 应用层端口 / 领域层。应用层从不直接依赖这里的任何类型。

pub mod ai_worker;
pub mod credentials;
pub mod db;
pub mod diagnostics;
pub mod ffmpeg;
pub mod fs;
pub mod images;
pub mod metadata_router;
pub mod mpv;
pub mod public_meta;
pub mod system;
pub mod tmdb;
pub mod win;

pub use ai_worker::{NoVectorIndex, UnavailableAiRuntime};
pub use credentials::MemoryCredentialStore;
pub use db::SqliteStore;
pub use diagnostics::{Counters, MemoryEvents};
pub use ffmpeg::{BinaryPaths, FfprobeAdapter};
pub use fs::RealFileSystem;
pub use images::{sniff_content_type, ImageCacheAdapter};
pub use metadata_router::MetadataRouter;
pub use mpv::MpvAdapter;
pub use public_meta::PublicMetaAdapter;
pub use system::PlatformSystem;
pub use tmdb::{TmdbAdapter, TMDB_IMAGE_HOST};

use luma_application::ports::{
    ChunkRepo, FileRepo, ItemRepo, JobRepo, LibraryRepo, OutboxRepo, ProgressRepo, SessionRepo,
    SettingsRepo, SourceRepo,
};
use std::sync::Arc;

/// 由同一个 SQLite 存储装配全部数据库仓储（应用层、Tauri 层与集成测试共用）。
pub struct SqliteRepos {
    pub library: Arc<dyn LibraryRepo>,
    pub sources: Arc<dyn SourceRepo>,
    pub files: Arc<dyn FileRepo>,
    pub items: Arc<dyn ItemRepo>,
    pub progress: Arc<dyn ProgressRepo>,
    pub jobs: Arc<dyn JobRepo>,
    pub outbox: Arc<dyn OutboxRepo>,
    pub sessions: Arc<dyn SessionRepo>,
    pub settings: Arc<dyn SettingsRepo>,
    pub chunks: Arc<dyn ChunkRepo>,
}

pub fn sqlite_repos(store: &SqliteStore) -> SqliteRepos {
    SqliteRepos {
        library: Arc::new(db::library::SqliteLibrary::new(store.clone())),
        sources: Arc::new(db::misc::SqliteSources::new(store.clone())),
        files: Arc::new(db::files::SqliteFiles::new(store.clone())),
        items: Arc::new(db::items::SqliteItems::new(store.clone())),
        progress: Arc::new(db::misc::SqliteProgress::new(store.clone())),
        jobs: Arc::new(db::jobs::SqliteJobs::new(store.clone())),
        outbox: Arc::new(db::misc::SqliteOutbox::new(store.clone())),
        sessions: Arc::new(db::misc::SqliteSessions::new(store.clone())),
        settings: Arc::new(db::misc::SqliteSettings::new(store.clone())),
        chunks: Arc::new(db::chunks::SqliteChunks::new(store.clone())),
    }
}
