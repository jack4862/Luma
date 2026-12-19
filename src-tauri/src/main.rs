//! Luma 桌面端入口：装配状态、注册命令与自定义协议。

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod events;
mod images;
mod logging;
mod overlay;
mod state;

use tauri::Manager;

fn main() {
    let log_dir = state::data_dir().join("logs");
    logging::init(&log_dir);

    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .register_asynchronous_uri_scheme_protocol("luma-image", |ctx, request, responder| {
            let app = ctx.app_handle().clone();
            tauri::async_runtime::spawn(async move {
                let response = images::handle(app, request).await;
                responder.respond(response);
            });
        })
        .setup(|app| {
            let handle = app.handle().clone();
            // setup 运行在主线程，必须在异步运行时上下文里装配状态并启动后台循环，
            // 否则 dispatcher/relay 里的 tokio::spawn 会 panic（no reactor running）。
            let state = tauri::async_runtime::block_on(async {
                let state = state::build_state(&handle).await?;
                state::spawn_workers(&state);
                Ok::<_, String>(state)
            })?;
            app.manage(state);
            tracing::info!("Luma 启动完成");
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::app_snapshot,
            commands::settings_update,
            commands::library_query,
            commands::continue_watching,
            commands::media_detail,
            commands::source_add,
            commands::source_remove,
            commands::scan_start,
            commands::scan_cancel,
            commands::job_list,
            commands::job_retry,
            commands::job_cancel,
            commands::playback_play,
            commands::playback_subscribe,
            commands::playback_command,
            commands::playback_stop,
            commands::playback_snapshot,
            commands::playback_media_info,
            commands::playback_preview_frame,
            commands::playback_window_rect,
            commands::playback_window_set_rect,
            commands::match_candidates,
            commands::match_search,
            commands::match_preview,
            commands::match_confirm,
            commands::match_clear,
            commands::tmdb_set_token,
            commands::tmdb_clear_token,
            commands::tmdb_test,
            commands::rematch_unmatched,
            commands::ai_set_enabled,
            commands::ai_enqueue,
            commands::ai_search,
            commands::ai_delete,
            commands::external_link_open,
            commands::diagnostics_info,
        ])
        .build(tauri::generate_context!())
        .expect("无法启动 Luma");

    app.run(|handle, event| {
        if let tauri::RunEvent::Exit = event {
            if let Some(state) = handle.try_state::<state::AppState>() {
                state.dispatcher.shutdown();
                state.relay.shutdown();
                let _ = tauri::async_runtime::block_on(state.playback.shutdown());
                tracing::info!("Luma 已退出");
            }
        }
    });
}
