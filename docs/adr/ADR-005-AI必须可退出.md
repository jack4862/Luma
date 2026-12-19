# ADR-005：AI 必须可退出

- 状态：部分落地（2026-12-15）
- 关联：技术方案 §2.2 / §8

## 决策

- AI 不进入播放器命令链、数据库主迁移或安装必需项。
- 运行时能力通过 `AiRuntimePort` 协商，硬件加速不做静态承诺。
- 中文检索以 **CJK 双字切分 + FTS5** 为必选底座；向量检索隔离到可选实现。
- 播放期间、内存/磁盘/电池不满足策略时，索引任务**延后**而不是失败。
- 关闭 AI 后核心功能不得退化；删除 AI 产物后不得残留。

## 落地状态

- 端口：`AiRuntimePort` / `VectorIndexPort`；当前实现为 `UnavailableAiRuntime` 与 `NoVectorIndex`（**如实返回不可用**，未内置 Windows ML Worker，未实现向量索引）。
- 底座：`crates/luma-domain/src/{tokenizer,subtitle}.rs`（CJK 双字切分、SRT 解析、分片）+ `ai_chunks` / `ai_chunks_fts`（`migrations/0002_ai_lab.sql`）。
- 检索：`crates/luma-application/src/search.rs`（词法检索 + 降级标记 `lexicalOnly` / `like` / `none`）。
- 策略闸门：`PolicyGate`（播放中、内存、磁盘、电池）；`AiSubtitleHandler` 命中策略时返回可重试错误。
- 集成测试：`crates/luma-adapters/tests/ai_search.rs`（索引、检索、分页与游标校验、筛选、重复索引、删除重建、播放期延后、关闭后拒绝）。

## 已知限制

- AI 能力目前只有字幕基线索引与词法检索；语义检索、摘要、章节等均未实现，`ai.status` 如实报告 `runtimeAvailable=false`。
- 未做 AI 期间全屏播放丢帧对比（G5 门槛），因为没有可运行的 AI Worker。
