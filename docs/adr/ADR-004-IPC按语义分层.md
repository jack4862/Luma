# ADR-004：IPC 按语义分层

- 状态：已落地（2026-12-15）
- 关联：技术方案 §2.2 / §7.4

## 决策

- **Command**：有返回值与稳定错误码的意图（播放、暂停、查询、设置）。
- **Channel**：单个命令/会话/任务拥有的有序流（播放事件、扫描进度）。
- **Event**：低频、可丢失后重建的广播（投影变更、任务状态、设置变更）。
- 所有跨边界 DTO 由 Rust 定义（`luma-ipc`），用 `specta` 导出 `bindings.ts`；**漂移必须检查**。
- DTO 一律 `deny_unknown_fields` + camelCase；错误带 `code` / `message` / `retryable` / `correlationId`。

## 落地状态

- 契约：`crates/luma-ipc/src/{dto,commands,error}.rs`；导出器 `crates/luma-ipc/src/bin/export_bindings.rs`。
- 命令白名单：`luma_ipc::COMMANDS`（30 个），`src-tauri/tests/command_contract.rs` 校验注册的 Tauri 命令与白名单一致。
- 漂移检查：`cargo run -p luma-ipc --bin export-bindings -- <file>` 后与 `apps/desktop-web/src/bindings.ts` 比对（本次已同步 `MatchState` 增加 `manual`）。
- 高频状态：播放位置在 Rust 侧合并后再进 Channel（见 ADR-007）。

## 已知限制

- 漂移检查目前是手工命令，未接入 CI；建议在 CI 中加 `diff` 步骤。
- 前端未安装 jsdom/testing-library，交互测试只有纯函数与 SSR 渲染冒烟。
