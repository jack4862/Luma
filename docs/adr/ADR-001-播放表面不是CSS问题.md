# ADR-001：播放表面不是 CSS 问题

- 状态：已冻结（2026-12-15）
- 关联：ADR-007、技术方案 §2.2 / §4.1

## 决策

`windows` 配置里的 `transparent` 只改变窗口合成属性，不会让原生视频子窗口服从 WebView 的层叠上下文。因此：

1. **不得**把“透明窗口 + CSS 层叠”当作嵌入 mpv 的方案依据；渲染表面必须经过真机验证。
2. `PlayerPort` 是唯一播放边界：上层只处理播放语义（加载、命令、快照、窗口几何），不接触 HWND、管道名或 mpv 参数。
3. 表面选型与实测结论记录在 [ADR-007](ADR-007-播放表面决策.md)：采用 mpv 自有窗口 + 透明控制层窗口（方案 B）。

## 落地状态

- `crates/luma-application/src/ports.rs`：`PlayerPort` 只暴露 `load` / `command` / `stop` / `shutdown_all` / `is_alive` / `active_session` / `window_rect` / `set_fullscreen`。
- `crates/luma-adapters/src/mpv.rs`：唯一实现；`src-tauri/src/overlay.rs` 负责控制层对齐。
- 前端通过 `playback_play` / `playback_command` / `playback_subscribe` 驱动，不传路径。

## 未关闭项

- 候选 A（`--wid` 子窗口）与候选 C（libmpv 自绘）未实现、未测量；见 ADR-007 第 5 节。
