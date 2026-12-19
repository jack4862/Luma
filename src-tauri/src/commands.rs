//! IPC 命令：薄封装，只做参数校验、调用应用层与错误映射。
//!
//! 所有命令都必须在 `luma_ipc::COMMANDS` 白名单内（契约测试校验）。

use crate::state::AppState;
use luma_application::ports::WindowRect;
use luma_application::{ai, library, metadata, search, settings};
use luma_domain::error::DomainError;
use luma_domain::playback::{PlaybackEvent, PlayerSnapshot};
use luma_domain::settings::AppSettings;
use luma_domain::url::validate_https_url;
use luma_ipc::{
    AiStatus, AppError, AppSnapshot, CommandReceipt, DiagnosticsInfo, JobProgress, JobSummaryPage,
    LibraryQuery, ManualSearchPage, ManualSearchRequest, MatchCandidatePage, MatchConfirmRequest,
    MatchImpact, MediaCardPage, MediaDetail, OnlineState, PlayRequest, PlaybackCommand,
    PlaybackMediaInfo, PlaybackReceipt, PreviewFrameDto, ScanReceipt, SearchPage, SearchRequest,
    SourceSummary, TmdbStatus, WindowRectDto,
};
use std::sync::Arc;
use std::time::Duration;
use tauri::ipc::Channel;
use tauri::{AppHandle, Emitter, Manager, State};

const EXTERNAL_LINK_ALLOWLIST: &[&str] = &["www.themoviedb.org", "themoviedb.org", "github.com"];

fn correlation_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

fn fail(err: DomainError) -> AppError {
    let id = correlation_id();
    tracing::warn!(correlation_id = %id, code = err.code().as_str(), error = %err, "命令失败");
    AppError::from_domain(err, id)
}

fn invalid(message: &str) -> AppError {
    AppError::invalid(message, correlation_id())
}

fn require_id(value: &str, name: &str) -> Result<(), AppError> {
    if value.trim().is_empty() || value.len() > 128 {
        return Err(invalid(&format!("{name} 参数无效")));
    }
    Ok(())
}

async fn snapshot_payload(state: &AppState) -> Result<AppSnapshot, AppError> {
    let ports = &state.ports;
    let sources = ports.sources.list().await.map_err(fail)?;
    let jobs = ports.jobs.counts().await.map_err(fail)?;
    let app_settings = ports.settings.get().await.map_err(fail)?;
    let playback = state.playback.active();
    let fullscreen = playback
        .as_ref()
        .and_then(|s| state.playback.snapshot(&s.session_id).ok())
        .map(|s| s.fullscreen)
        .unwrap_or(false);
    let ai_status = ai::status(ports, playback.is_some(), fullscreen)
        .await
        .map_err(fail)?;
    let offline = !sources.is_empty()
        && sources
            .iter()
            .all(|s| s.online_state == OnlineState::Offline);
    let schema_version = state.store.schema_version().await.unwrap_or(0);

    Ok(AppSnapshot {
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        schema_version,
        read_only: state.read_only,
        offline,
        sources,
        jobs,
        settings: app_settings,
        flags: luma_domain::settings::FeatureFlags::default(),
        tmdb: ports.metadata.status(),
        ai: ai_status,
        playback,
        data_dir: state.data_dir.to_string_lossy().to_string(),
        image_base_url: "http://luma-image.localhost/".to_string(),
    })
}

#[tauri::command]
pub async fn app_snapshot(state: State<'_, AppState>) -> Result<AppSnapshot, AppError> {
    snapshot_payload(&state).await
}

#[tauri::command]
pub async fn settings_update(
    state: State<'_, AppState>,
    settings: AppSettings,
) -> Result<AppSettings, AppError> {
    let previous = state.ports.settings.get().await.map_err(fail)?;
    let next = settings::update(&state.ports, settings)
        .await
        .map_err(fail)?;
    // 画面、字幕样式、音量/倍速/静音等变化实时作用于当前播放会话。
    state.playback.apply_settings(&previous, &next).await;
    Ok(next)
}

#[tauri::command]
pub async fn library_query(
    state: State<'_, AppState>,
    query: LibraryQuery,
) -> Result<MediaCardPage, AppError> {
    library::query(&state.ports, &query).await.map_err(fail)
}

#[tauri::command]
pub async fn continue_watching(
    state: State<'_, AppState>,
    limit: Option<i64>,
) -> Result<MediaCardPage, AppError> {
    library::continue_watching(&state.ports, limit.unwrap_or(12))
        .await
        .map_err(fail)
}

#[tauri::command]
pub async fn media_detail(
    state: State<'_, AppState>,
    item_id: String,
) -> Result<MediaDetail, AppError> {
    require_id(&item_id, "itemId")?;
    library::detail(&state.ports, &item_id).await.map_err(fail)
}

#[tauri::command]
pub async fn source_add(
    app: AppHandle,
    state: State<'_, AppState>,
    request_id: String,
) -> Result<SourceSummary, AppError> {
    require_id(&request_id, "requestId")?;
    let (tx, rx) = tokio::sync::oneshot::channel();
    {
        use tauri_plugin_dialog::DialogExt;
        app.dialog()
            .file()
            .set_title("选择媒体文件夹")
            .pick_folder(move |path| {
                let _ = tx.send(path);
            });
    }
    let picked = rx
        .await
        .map_err(|_| invalid("文件夹选择对话框未返回结果"))?;
    let Some(picked) = picked else {
        return Err(AppError::from_domain(
            DomainError::Cancelled("folder picker".into()),
            correlation_id(),
        ));
    };
    let path = picked
        .into_path()
        .map_err(|_| invalid("无法解析所选文件夹路径"))?;
    library::add_source(&state.ports, &path.to_string_lossy())
        .await
        .map_err(fail)
}

#[tauri::command]
pub async fn source_remove(state: State<'_, AppState>, source_id: String) -> Result<(), AppError> {
    require_id(&source_id, "sourceId")?;
    library::remove_source(&state.ports, &source_id)
        .await
        .map_err(fail)
}

#[tauri::command]
pub async fn scan_start(
    state: State<'_, AppState>,
    source_id: String,
    request_id: String,
    channel: Channel<JobProgress>,
) -> Result<ScanReceipt, AppError> {
    require_id(&source_id, "sourceId")?;
    require_id(&request_id, "requestId")?;
    let receipt = library::start_scan(&state.ports, &source_id)
        .await
        .map_err(fail)?;

    // 扫描进度：任务状态轮询 + 终态推送（不依赖全局事件订阅）。
    let ports = state.ports.clone();
    let job_id = receipt.job_id.clone();
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_millis(400));
        loop {
            ticker.tick().await;
            let Ok(job) = ports.jobs.get(&job_id).await else {
                break;
            };
            let state_str = job.state.as_str().to_string();
            let terminal = matches!(state_str.as_str(), "done" | "failed" | "cancelled");
            let progress = JobProgress {
                job_id: job.id.clone(),
                kind: job.kind.clone(),
                phase: if terminal {
                    "finished".into()
                } else {
                    "running".into()
                },
                processed: 0,
                total: None,
                message: job.last_error_message.clone(),
                terminal,
                state: state_str,
            };
            let _ = channel.send(progress);
            if terminal {
                break;
            }
        }
    });
    Ok(receipt)
}

#[tauri::command]
pub async fn scan_cancel(state: State<'_, AppState>, scan_id: String) -> Result<(), AppError> {
    require_id(&scan_id, "scanId")?;
    library::cancel_scan(&state.ports, &scan_id)
        .await
        .map_err(fail)
}

#[tauri::command]
pub async fn job_list(
    state: State<'_, AppState>,
    kind: Option<String>,
    cursor: Option<String>,
    limit: Option<i64>,
) -> Result<JobSummaryPage, AppError> {
    let limit = limit.unwrap_or(50).clamp(1, 200);
    state
        .ports
        .jobs
        .list(kind.as_deref(), cursor.as_deref(), limit)
        .await
        .map_err(fail)
}

#[tauri::command]
pub async fn job_retry(state: State<'_, AppState>, job_id: String) -> Result<(), AppError> {
    require_id(&job_id, "jobId")?;
    let job = state.ports.jobs.get(&job_id).await.map_err(fail)?;
    if !matches!(
        job.state,
        luma_application::records::JobState::Failed
            | luma_application::records::JobState::Cancelled
    ) {
        return Err(fail(DomainError::JobNotRetryable(job.kind.clone())));
    }
    state
        .ports
        .jobs
        .retry(&job_id, luma_application::records::now_ms())
        .await
        .map_err(fail)
}

#[tauri::command]
pub async fn job_cancel(state: State<'_, AppState>, job_id: String) -> Result<(), AppError> {
    require_id(&job_id, "jobId")?;
    state
        .ports
        .jobs
        .cancel(&job_id, luma_application::records::now_ms())
        .await
        .map_err(fail)?;
    state.dispatcher.cancels().cancel(&job_id);
    Ok(())
}

#[tauri::command]
pub async fn playback_play(
    app: AppHandle,
    state: State<'_, AppState>,
    request: PlayRequest,
    channel: Channel<PlaybackEvent>,
) -> Result<PlaybackReceipt, AppError> {
    require_id(&request.file_id, "fileId")?;
    require_id(&request.request_id, "requestId")?;
    let receipt = state
        .playback
        .play(&request.file_id, request.start_ms)
        .await
        .map_err(fail)?;

    let subscriber: luma_application::ports::PlaybackSubscriber =
        Arc::new(move |event: PlaybackEvent| {
            let _ = channel.send(event);
        });
    let _ = state.playback.subscribe(&receipt.session_id, subscriber);

    crate::overlay::spawn_tracker(app, receipt.session_id.clone());
    Ok(receipt)
}

#[tauri::command]
pub async fn playback_subscribe(
    state: State<'_, AppState>,
    session_id: String,
    channel: Channel<PlaybackEvent>,
) -> Result<PlayerSnapshot, AppError> {
    require_id(&session_id, "sessionId")?;
    let subscriber: luma_application::ports::PlaybackSubscriber =
        Arc::new(move |event: PlaybackEvent| {
            let _ = channel.send(event);
        });
    state
        .playback
        .subscribe(&session_id, subscriber)
        .map_err(fail)
}

#[tauri::command]
pub async fn playback_command(
    app: AppHandle,
    state: State<'_, AppState>,
    session_id: String,
    command: PlaybackCommand,
) -> Result<CommandReceipt, AppError> {
    require_id(&session_id, "sessionId")?;
    let receipt = state
        .playback
        .command(&session_id, command)
        .await
        .map_err(fail)?;
    // 全屏切换等操作可能让 mpv 窗口短暂抢占置顶与焦点；立即把控制层拉回最上层。
    crate::overlay::ensure_front(&app);
    Ok(receipt)
}

#[tauri::command]
pub async fn playback_media_info(
    state: State<'_, AppState>,
    session_id: String,
) -> Result<PlaybackMediaInfo, AppError> {
    require_id(&session_id, "sessionId")?;
    state.playback.media_info(&session_id).await.map_err(fail)
}

/// 标准 Base64 编码（仅用于预览帧 data URL，不引入额外依赖）。
fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        out.push(TABLE[((b0 >> 2) & 0x3f) as usize] as char);
        out.push(TABLE[(((b0 & 0x03) << 4) | ((b1 >> 4) & 0x0f)) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[(((b1 & 0x0f) << 2) | ((b2 >> 6) & 0x03)) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(b2 & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

#[tauri::command]
pub async fn playback_preview_frame(
    state: State<'_, AppState>,
    session_id: String,
    time_ms: i64,
) -> Result<PreviewFrameDto, AppError> {
    require_id(&session_id, "sessionId")?;
    let (path, duration) = state
        .playback
        .preview_target(&session_id)
        .await
        .map_err(fail)?;
    let mut target = time_ms.max(0);
    if duration > 0 {
        target = target.min((duration - 100).max(0));
    }
    let ffmpeg = luma_adapters::ffmpeg::resolve_binary("ffmpeg");
    let bytes = luma_adapters::ffmpeg::capture_preview_frame(&ffmpeg, &path, target)
        .await
        .map_err(fail)?;
    Ok(PreviewFrameDto {
        time_ms: target,
        data_url: format!("data:image/jpeg;base64,{}", encode_base64(&bytes)),
    })
}

#[tauri::command]
pub async fn playback_stop(
    app: AppHandle,
    state: State<'_, AppState>,
    session_id: String,
    return_to_library: Option<bool>,
) -> Result<(), AppError> {
    require_id(&session_id, "sessionId")?;
    state.playback.stop(&session_id).await.map_err(fail)?;
    // 通知主窗口播放已停止：只有显式点击“返回媒体库”时才请求切回媒体库；
    // 关闭按钮（×）只退出播放状态，由主窗口保留详情页 / 搜索页等当前上下文。
    let return_to_library = return_to_library.unwrap_or(false);
    let _ = app.emit(
        "playback_stopped",
        serde_json::json!({
            "sessionId": session_id,
            "returnToLibrary": return_to_library,
        }),
    );
    Ok(())
}

#[tauri::command]
pub async fn playback_snapshot(
    state: State<'_, AppState>,
    session_id: String,
) -> Result<PlayerSnapshot, AppError> {
    require_id(&session_id, "sessionId")?;
    state.playback.snapshot(&session_id).map_err(fail)
}

fn rect_dto(rect: WindowRect) -> WindowRectDto {
    WindowRectDto {
        x: rect.x,
        y: rect.y,
        width: rect.width,
        height: rect.height,
    }
}

#[tauri::command]
pub async fn playback_window_rect(
    state: State<'_, AppState>,
    session_id: String,
) -> Result<Option<WindowRectDto>, AppError> {
    require_id(&session_id, "sessionId")?;
    let rect = state
        .ports
        .player
        .window_rect(&session_id)
        .await
        .map_err(fail)?;
    Ok(rect.map(rect_dto))
}

#[tauri::command]
pub async fn playback_window_set_rect(
    app: AppHandle,
    state: State<'_, AppState>,
    session_id: String,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
) -> Result<WindowRectDto, AppError> {
    require_id(&session_id, "sessionId")?;
    if !(-100_000..=100_000).contains(&x)
        || !(-100_000..=100_000).contains(&y)
        || !(1..=20_000).contains(&width)
        || !(1..=20_000).contains(&height)
    {
        return Err(invalid("窗口位置或尺寸无效"));
    }
    if let Ok(snapshot) = state.playback.snapshot(&session_id) {
        if snapshot.fullscreen {
            return Err(invalid("全屏模式下不能移动或缩放窗口"));
        }
    }
    let applied = state
        .ports
        .player
        .set_window_rect(
            &session_id,
            WindowRect {
                x,
                y,
                width,
                height,
            },
        )
        .await
        .map_err(fail)?;
    // 同步移动控制层，避免等待 120 ms 的跟踪轮询造成拖拽滞后。
    if let Some(win) = app.get_webview_window("overlay") {
        let _ = win.set_position(tauri::PhysicalPosition::new(applied.x, applied.y));
        let _ = win.set_size(tauri::PhysicalSize::new(
            applied.width.max(1) as u32,
            applied.height.max(1) as u32,
        ));
    }
    Ok(rect_dto(applied))
}

#[tauri::command]
pub async fn match_candidates(
    state: State<'_, AppState>,
    file_id: String,
) -> Result<MatchCandidatePage, AppError> {
    require_id(&file_id, "fileId")?;
    metadata::candidates(&state.ports, &file_id)
        .await
        .map_err(fail)
}

#[tauri::command]
pub async fn match_search(
    state: State<'_, AppState>,
    request: ManualSearchRequest,
) -> Result<ManualSearchPage, AppError> {
    require_id(&request.file_id, "fileId")?;
    metadata::manual_search(&state.ports, &request)
        .await
        .map_err(fail)
}

#[tauri::command]
pub async fn match_preview(
    state: State<'_, AppState>,
    request: MatchConfirmRequest,
) -> Result<MatchImpact, AppError> {
    require_id(&request.file_id, "fileId")?;
    metadata::preview(&state.ports, &request)
        .await
        .map_err(fail)
}

#[tauri::command]
pub async fn match_confirm(
    state: State<'_, AppState>,
    request: MatchConfirmRequest,
) -> Result<(), AppError> {
    require_id(&request.file_id, "fileId")?;
    metadata::confirm(&state.ports, &request)
        .await
        .map_err(fail)
}

#[tauri::command]
pub async fn match_clear(state: State<'_, AppState>, file_id: String) -> Result<(), AppError> {
    require_id(&file_id, "fileId")?;
    metadata::clear(&state.ports, &file_id).await.map_err(fail)
}

#[tauri::command]
pub async fn tmdb_set_token(
    state: State<'_, AppState>,
    token: String,
) -> Result<TmdbStatus, AppError> {
    settings::set_tmdb_token(&state.ports, &token)
        .await
        .map_err(fail)
}

#[tauri::command]
pub async fn tmdb_clear_token(state: State<'_, AppState>) -> Result<TmdbStatus, AppError> {
    settings::clear_tmdb_token(&state.ports).await.map_err(fail)
}

#[tauri::command]
pub async fn tmdb_test(state: State<'_, AppState>) -> Result<TmdbStatus, AppError> {
    settings::test_tmdb(&state.ports).await.map_err(fail)
}

#[tauri::command]
pub async fn rematch_unmatched(state: State<'_, AppState>) -> Result<u32, AppError> {
    library::rematch_unmatched(&state.ports).await.map_err(fail)
}

#[tauri::command]
pub async fn ai_set_enabled(
    state: State<'_, AppState>,
    enabled: bool,
) -> Result<AiStatus, AppError> {
    let mut current = state.ports.settings.get().await.map_err(fail)?;
    current.ai_enabled = enabled;
    settings::update(&state.ports, current)
        .await
        .map_err(fail)?;
    let playback = state.playback.active();
    ai::status(&state.ports, playback.is_some(), false)
        .await
        .map_err(fail)
}

#[tauri::command]
pub async fn ai_enqueue(state: State<'_, AppState>, item_id: String) -> Result<(), AppError> {
    require_id(&item_id, "itemId")?;
    let app_settings = state.ports.settings.get().await.map_err(fail)?;
    if !app_settings.ai_enabled {
        return Err(fail(DomainError::AiPolicyBlocked("ai disabled".into())));
    }
    // 策略暂停（播放中 / 低内存等）时不入队，避免“提示成功但任务永远延后”的误导。
    let playback = state.playback.active();
    let fullscreen = playback
        .as_ref()
        .and_then(|s| state.playback.snapshot(&s.session_id).ok())
        .map(|s| s.fullscreen)
        .unwrap_or(false);
    let status = ai::status(&state.ports, playback.is_some(), fullscreen)
        .await
        .map_err(fail)?;
    if status.decision != luma_domain::policy::PolicyDecision::Run {
        return Err(fail(DomainError::AiPolicyBlocked(format!(
            "reason:{}",
            status.reason
        ))));
    }
    ai::enqueue(&state.ports, &item_id).await.map_err(fail)
}

#[tauri::command]
pub async fn ai_search(
    state: State<'_, AppState>,
    request: SearchRequest,
) -> Result<SearchPage, AppError> {
    if request.query.trim().is_empty() || request.query.len() > 200 {
        return Err(invalid("查询内容为空或过长"));
    }
    search::search(&state.ports, &request).await.map_err(fail)
}

#[tauri::command]
pub async fn ai_delete(state: State<'_, AppState>, item_id: String) -> Result<(), AppError> {
    require_id(&item_id, "itemId")?;
    ai::delete(&state.ports, &item_id).await.map_err(fail)
}

#[tauri::command]
pub async fn external_link_open(url: String) -> Result<(), AppError> {
    let parsed = validate_https_url(&url, EXTERNAL_LINK_ALLOWLIST).map_err(fail)?;
    open_external(parsed.as_str()).map_err(fail)
}

#[cfg(windows)]
fn open_external(url: &str) -> Result<(), DomainError> {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    let wide: Vec<u16> = url.encode_utf16().chain(std::iter::once(0)).collect();
    let verb: Vec<u16> = "open".encode_utf16().chain(std::iter::once(0)).collect();
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            wide.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            1,
        )
    };
    if result as isize <= 32 {
        return Err(DomainError::Unavailable("无法打开外部链接".into()));
    }
    Ok(())
}

#[cfg(not(windows))]
fn open_external(_url: &str) -> Result<(), DomainError> {
    Err(DomainError::Unavailable(
        "当前平台不支持打开外部链接".into(),
    ))
}

#[tauri::command]
pub async fn diagnostics_info(state: State<'_, AppState>) -> Result<DiagnosticsInfo, AppError> {
    let counters = state
        .ports
        .diagnostics
        .snapshot()
        .into_iter()
        .map(|(name, value)| luma_ipc::CounterEntry { name, value })
        .collect();
    Ok(DiagnosticsInfo {
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        schema_version: state.store.schema_version().await.unwrap_or(0),
        data_dir: state.data_dir.to_string_lossy().to_string(),
        log_dir: state.log_dir.to_string_lossy().to_string(),
        db_path: state.store.path().to_string_lossy().to_string(),
        counters,
    })
}
