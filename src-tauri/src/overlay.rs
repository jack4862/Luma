//! 播放控制窗（overlay）：覆盖在 mpv 窗口之上的透明置顶窗口。
//!
//! - 窗口由 Rust 创建并与 mpv 窗口矩形对齐（轮询 `PlayerPort::window_rect`）；
//! - 会话结束后自动关闭；mpv 窗口尚未出现时保持隐藏；
//! - 播放期间持续保持控制层位于 mpv 之上；若焦点被 mpv 抢走则拉回控制层，
//!   保证全屏/窗口模式下鼠标点击、控制按钮与键盘快捷键始终可用；
//! - 前端通过 `app_snapshot().playback` 取得会话后调用 `playback_subscribe`。

use crate::state::AppState;
use luma_application::ports::WindowRect;
use luma_domain::playback::PlaybackState;
use std::time::Duration;
use tauri::{
    AppHandle, Manager, PhysicalPosition, PhysicalSize, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder,
};

const OVERLAY_LABEL: &str = "overlay";
const POLL_INTERVAL: Duration = Duration::from_millis(120);

/// 把控制层窗口重新置为最顶层（不抢焦点、不改位置大小）。
#[cfg(windows)]
fn raise_topmost(win: &WebviewWindow) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SetWindowPos, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW,
    };
    if let Ok(hwnd) = win.hwnd() {
        let raw = hwnd.0;
        unsafe {
            SetWindowPos(
                raw,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        }
    }
}

#[cfg(not(windows))]
fn raise_topmost(_win: &WebviewWindow) {}

/// 当前前台窗口是否是 mpv 播放窗口（mpv 窗口类名为 `mpv`）。
#[cfg(windows)]
fn foreground_is_mpv() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetClassNameW, GetForegroundWindow};
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_null() {
            return false;
        }
        let mut buf = [0u16; 64];
        let len = GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
        if len <= 0 {
            return false;
        }
        String::from_utf16_lossy(&buf[..len as usize]).eq_ignore_ascii_case("mpv")
    }
}

#[cfg(not(windows))]
fn foreground_is_mpv() -> bool {
    false
}

/// 一次保持动作：把可见的 overlay 提到最上层；如果焦点落在 mpv 窗口上则拉回 overlay。
fn ensure_once(app: &AppHandle) -> bool {
    let Some(win) = app.get_webview_window(OVERLAY_LABEL) else {
        return false;
    };
    if !win.is_visible().unwrap_or(false) {
        return false;
    }
    raise_topmost(&win);
    if foreground_is_mpv() {
        let _ = win.set_focus();
    }
    true
}

/// 命令执行后（尤其是全屏切换）立即并在稍后两次把控制层拉回最上层并恢复焦点。
/// mpv 对 `fullscreen` 属性的处理是异步的，所以用短延迟补偿。
pub fn ensure_front(app: &AppHandle) {
    let _ = ensure_once(app);
    let app_later = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_millis(70)).await;
        let _ = ensure_once(&app_later);
        tokio::time::sleep(Duration::from_millis(180)).await;
        let _ = ensure_once(&app_later);
    });
}

fn build_overlay(app: &AppHandle, rect: &WindowRect) -> tauri::Result<WebviewWindow> {
    let win = WebviewWindowBuilder::new(app, OVERLAY_LABEL, WebviewUrl::App("index.html".into()))
        .title("Luma 播放控制")
        .decorations(false)
        .transparent(true)
        .always_on_top(true)
        .skip_taskbar(true)
        .shadow(false)
        .resizable(false)
        .focused(true)
        .inner_size(1280.0, 720.0)
        .position(0.0, 0.0)
        .build()?;
    // mpv 窗口矩形是物理像素，创建后按物理坐标对齐（避免 DPI 换算误差）。
    let _ = win.set_position(PhysicalPosition::new(rect.x, rect.y));
    let _ = win.set_size(PhysicalSize::new(
        rect.width.max(1) as u32,
        rect.height.max(1) as u32,
    ));
    raise_topmost(&win);
    Ok(win)
}

/// 跟踪会话与 mpv 窗口几何，直到会话结束。
pub fn spawn_tracker(app: AppHandle, session_id: String) {
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(POLL_INTERVAL);
        let mut last: Option<(i32, i32, i32, i32)> = None;
        let mut last_state: Option<PlaybackState> = None;
        loop {
            ticker.tick().await;
            let state = app.state::<AppState>();
            let active = state.playback.active();
            if active.as_ref().map(|s| s.session_id.as_str()) != Some(session_id.as_str()) {
                break;
            }
            let active_state = active.as_ref().map(|s| s.state);
            let rect = state
                .ports
                .player
                .window_rect(&session_id)
                .await
                .ok()
                .flatten();

            match rect {
                Some(r) if r.width > 0 && r.height > 0 => {
                    let current = (r.x, r.y, r.width, r.height);
                    match app.get_webview_window(OVERLAY_LABEL) {
                        Some(win) => {
                            if last != Some(current) {
                                let _ = win.set_position(PhysicalPosition::new(r.x, r.y));
                                let _ = win
                                    .set_size(PhysicalSize::new(r.width as u32, r.height as u32));
                                last = Some(current);
                            }
                            if !win.is_visible().unwrap_or(true) {
                                let _ = win.show();
                            }
                        }
                        None => match build_overlay(&app, &r) {
                            Ok(win) => {
                                last = Some(current);
                                let _ = win.set_focus();
                            }
                            Err(err) => {
                                tracing::warn!(error = %err, "创建播放控制窗失败");
                            }
                        },
                    }
                    // 每个轮询周期都保证 overlay 位于 mpv 之上；并回收被 mpv 抢走的焦点。
                    ensure_once(&app);
                    // 进入不可恢复的终态时主动聚焦一次，让崩溃面板立即可操作。
                    if active_state == Some(PlaybackState::Failed)
                        && last_state != Some(PlaybackState::Failed)
                    {
                        if let Some(win) = app.get_webview_window(OVERLAY_LABEL) {
                            let _ = win.set_focus();
                        }
                    }
                    last_state = active_state;
                }
                _ => {
                    // mpv 进程在崩溃/恢复/终态期间会短暂或永久消失：
                    // 此时必须保留控制层窗口（停在上次矩形），否则“正在恢复/播放器已中断”面板不可见。
                    let keep_visible = last.is_some()
                        && matches!(
                            active_state,
                            Some(
                                PlaybackState::Recovering
                                    | PlaybackState::Crashed
                                    | PlaybackState::Failed
                            )
                        );
                    if keep_visible {
                        if let Some(win) = app.get_webview_window(OVERLAY_LABEL) {
                            if !win.is_visible().unwrap_or(true) {
                                let _ = win.show();
                            }
                            if active_state == Some(PlaybackState::Failed)
                                && last_state != Some(PlaybackState::Failed)
                            {
                                let _ = win.set_focus();
                            }
                        }
                        ensure_once(&app);
                    } else if let Some(win) = app.get_webview_window(OVERLAY_LABEL) {
                        let _ = win.hide();
                    }
                    last_state = active_state;
                }
            }
        }
        if let Some(win) = app.get_webview_window(OVERLAY_LABEL) {
            let _ = win.close();
        }
    });
}
