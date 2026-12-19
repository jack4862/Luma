//! 应用状态装配：端口、任务调度、outbox relay 与播放服务。

use luma_adapters::credentials::WindowsCredentialStore;
use luma_adapters::db::SqliteStore;
use luma_adapters::diagnostics::Counters;
use luma_adapters::ffmpeg::{BinaryPaths, FfprobeAdapter};
use luma_adapters::fs::RealFileSystem;
use luma_adapters::images::ImageCacheAdapter;
use luma_adapters::metadata_router::MetadataRouter;
use luma_adapters::mpv::MpvAdapter;
use luma_adapters::system::PlatformSystem;
use luma_adapters::{sqlite_repos, NoVectorIndex, UnavailableAiRuntime};
use luma_application::ai::AiSubtitleHandler;
use luma_application::context::{Ports, SharedPorts};
use luma_application::handlers::{
    ImageHandler, MatchHandler, ParseHandler, ProbeHandler, ScanWalkHandler,
};
use luma_application::jobs::{JobDispatcher, JobHandler, OutboxRelay};
use luma_application::playback::PlaybackService;
use luma_application::ports::{
    AiRuntimePort, CredentialStore, Diagnostics, EventPublisher, FileSystemPort, ImagePort,
    MetadataPort, PlayerPort, ProberPort, SubtitlePort, SystemPort, VectorIndexPort,
};
use luma_application::records::now_ms;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tauri::AppHandle;

pub struct AppState {
    pub ports: SharedPorts,
    pub store: SqliteStore,
    pub playback: Arc<PlaybackService>,
    pub dispatcher: Arc<JobDispatcher>,
    pub relay: Arc<OutboxRelay>,
    pub data_dir: PathBuf,
    pub log_dir: PathBuf,
    pub read_only: bool,
}

pub fn data_dir() -> PathBuf {
    if let Ok(custom) = std::env::var("LUMA_DATA_DIR") {
        if !custom.trim().is_empty() {
            return PathBuf::from(custom);
        }
    }
    let base = std::env::var("LOCALAPPDATA").unwrap_or_else(|_| ".".into());
    PathBuf::from(base).join("Luma")
}

fn backup_is_fresh(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    let Ok(modified) = meta.modified() else {
        return false;
    };
    modified
        .elapsed()
        .map(|d| d.as_secs() < 24 * 3600)
        .unwrap_or(false)
}

async fn open_store(db_path: &Path) -> Result<SqliteStore, String> {
    match SqliteStore::open(db_path).await {
        Ok(store) => {
            let healthy = store.quick_check().await.unwrap_or(false);
            if healthy {
                return Ok(store);
            }
            tracing::error!("数据库一致性检查失败，尝试从备份恢复");
            store.close().await;
        }
        Err(err) => {
            tracing::error!(error = %err, "数据库打开失败，尝试从备份恢复");
        }
    }

    let backup = db_path.with_extension("db.bak");
    if !backup.is_file() {
        return Err("数据库损坏且没有可用备份。".into());
    }
    let staging = db_path.with_extension("db.restore");
    std::fs::copy(&backup, &staging).map_err(|e| format!("恢复备份失败：{e}"))?;
    std::fs::rename(&staging, db_path).map_err(|e| format!("恢复备份失败：{e}"))?;
    SqliteStore::open(db_path)
        .await
        .map_err(|e| format!("恢复后仍无法打开数据库：{e}"))
}

pub async fn build_state(app: &AppHandle) -> Result<AppState, String> {
    let data_dir = data_dir();
    let log_dir = data_dir.join("logs");
    std::fs::create_dir_all(&data_dir).map_err(|e| format!("无法创建数据目录：{e}"))?;
    std::fs::create_dir_all(&log_dir).map_err(|e| format!("无法创建日志目录：{e}"))?;

    let db_path = data_dir.join("luma.db");
    let store = open_store(&db_path).await?;
    let backup = db_path.with_extension("db.bak");
    if !backup_is_fresh(&backup) {
        if let Err(err) = store.backup(&backup).await {
            tracing::warn!(error = %err, "创建数据库备份失败");
        }
    }

    let repos = sqlite_repos(&store);
    let credentials: Arc<dyn CredentialStore> = Arc::new(WindowsCredentialStore);
    let metadata: Arc<dyn MetadataPort> = Arc::new(MetadataRouter::new(
        credentials.clone(),
        repos.settings.clone(),
    ));
    if let Err(err) = metadata.refresh().await {
        tracing::warn!(error = %err, "加载元数据源失败");
    }
    let images: Arc<dyn ImagePort> = Arc::new(ImageCacheAdapter::new(
        data_dir.clone(),
        repos.settings.clone(),
    ));

    let binaries = BinaryPaths::resolve();
    let ffprobe = Arc::new(FfprobeAdapter::new(&binaries));
    let prober: Arc<dyn ProberPort> = ffprobe.clone();
    let subtitles: Arc<dyn SubtitlePort> = ffprobe;
    let player: Arc<dyn PlayerPort> = Arc::new(MpvAdapter::new(binaries.mpv.clone()));
    let ai_runtime: Arc<dyn AiRuntimePort> = Arc::new(UnavailableAiRuntime);
    let vector: Arc<dyn VectorIndexPort> = Arc::new(NoVectorIndex);
    let system: Arc<dyn SystemPort> = Arc::new(PlatformSystem::new());
    let fs: Arc<dyn FileSystemPort> = Arc::new(RealFileSystem);
    let events: Arc<dyn EventPublisher> = Arc::new(crate::events::TauriEvents::new(app.clone()));
    let diagnostics: Arc<dyn Diagnostics> = Arc::new(Counters::new());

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
        images,
        prober,
        subtitles,
        credentials,
        settings: repos.settings.clone(),
        fs,
        chunks: repos.chunks.clone(),
        player,
        ai_runtime,
        vector,
        system,
        events,
        diagnostics,
        data_dir: data_dir.to_string_lossy().to_string(),
    });

    let playback = Arc::new(PlaybackService::new(ports.clone()));
    let handlers: Vec<Arc<dyn JobHandler>> = vec![
        Arc::new(ScanWalkHandler),
        Arc::new(ParseHandler),
        Arc::new(ProbeHandler),
        Arc::new(MatchHandler),
        Arc::new(ImageHandler),
        Arc::new(AiSubtitleHandler),
    ];
    let dispatcher = Arc::new(JobDispatcher::new(ports.clone(), handlers));
    let relay = Arc::new(OutboxRelay::new(ports.clone()));

    match ports.sessions.mark_interrupted(now_ms()).await {
        Ok(n) if n > 0 => tracing::warn!(count = n, "上次运行有未正常结束的播放会话"),
        Err(err) => tracing::warn!(error = %err, "标记中断会话失败"),
        _ => {}
    }

    Ok(AppState {
        ports,
        store,
        playback,
        dispatcher,
        relay,
        data_dir,
        log_dir,
        read_only: false,
    })
}

/// 启动后台循环（任务分发与 outbox relay）。
pub fn spawn_workers(state: &AppState) {
    state.dispatcher.clone().spawn();
    state.relay.clone().spawn();
    // 启动后主动为历史未识别作品补一轮匹配（覆盖旧数据在未启用在线元数据时扫描的情况）。
    let ports = state.ports.clone();
    tokio::spawn(async move {
        match luma_application::library::rematch_unmatched(&ports).await {
            Ok(n) if n > 0 => tracing::info!(count = n, "已为未识别作品排队匹配"),
            Ok(_) => {}
            Err(err) => tracing::warn!(error = %err, "启动时重新匹配入队失败"),
        }
    });
}
