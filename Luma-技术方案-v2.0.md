# Luma 2.0 — Windows 本地优先影音播放器技术方案

> 对原《Windows 视频播放器技术文档 v1.0 架构基线》的修缮与工程化迭代  
> 版本：v2.0　｜　基准日期：2026-12-14　｜　范围：Windows x64 桌面端  
> 配套产物：`Luma-2.0-交互蓝图.html`（原创交互式 UI 样机与方案导读）

---

## 阅读约定

本文刻意区分三类陈述，避免把“看起来合理”误当成“已经成立”：

- **事实**：在 2026-12-14 对照厂商官方文档或项目仓库核验，附来源。
- **决策**：本方案选择的架构与边界；变更需走 ADR。
- **目标**：需要由基准测试、真机矩阵或内测验证的工程预算。**本文所有延迟、吞吐、准确率数字都是待测目标，不是实测结果。**

文中 `MUST` 表示发布门槛，`SHOULD` 表示默认遵循、偏离需记录理由，`MAY` 表示可由配置开关控制。

## 目录

1. [定位、边界与成功标准](#1-定位边界与成功标准)
2. [原稿诊断与关键架构决策](#2-原稿诊断与关键架构决策)
3. [系统架构与运行时拓扑](#3-系统架构与运行时拓扑)
4. [播放子系统：表面、进程与状态机](#4-播放子系统表面进程与状态机)
5. [媒体入库、刮削与可靠任务](#5-媒体入库刮削与可靠任务)
6. [数据模型、索引与迁移](#6-数据模型索引与迁移)
7. [安全模型与 IPC 契约](#7-安全模型与-ipc-契约)
8. [AI 富化与本地检索](#8-ai-富化与本地检索)
9. [界面系统与交互规范](#9-界面系统与交互规范)
10. [代码组织与工程结构](#10-代码组织与工程结构)
11. [质量保证与验收矩阵](#11-质量保证与验收矩阵)
12. [12 周交付路线与第一周启动清单](#12-12-周交付路线与第一周启动清单)
13. [发布、签名、迁移与运维](#13-发布签名迁移与运维)
14. [风险登记、未决问题与参考来源](#14-风险登记未决问题与参考来源)

---

## 1. 定位、边界与成功标准

### 1.1 产品定位

Luma 是一个**本地优先（local-first）的 Windows 影音工作台**：稳定播放用户已有媒体，在不阻塞播放的前提下持续整理元数据、图片与可选 AI 索引；所有核心能力在离线状态下仍成立。

它不是：

- 在线流媒体下载器或聚合站；
- 云媒体服务器或跨设备文件同步器；
- 绕过 DRM 的工具；
- 把 AI 当作主流程依赖的“聊天式播放器”；
- 依赖浏览器内核解码的网页播放器。

产品只承诺三件事：**播放可靠、资料可恢复、界面不打扰内容**。AI 是受预算与权限约束的加速器，不是第二套系统。

### 1.2 平台分级与支持策略

> **事实**：Windows 10 的常规支持已于 2025-10 结束；截至本文基准日，继续将其列为主支持平台会把安全更新与 WebView2 行为风险转嫁给用户。  
> **事实**：Windows ML 对 CPU 与 GPU（经 DirectML）的基础支持覆盖 Windows App SDK 支持的 Windows 版本；硬件优化 EP 的目录动态下载要求 Windows 11 24H2（build 26100）或更高，并依设备与驱动兼容性而定。

据此把平台承诺拆成三层，避免“支持 Win10/11”一句话掩盖差异：

| 层级 | 平台 | 承诺 | AI 能力 |
|---|---|---|---|
| A：主支持 | Windows 11 24H2+ x64，持续更新的 WebView2 | 全功能、性能与安全修复 | Windows ML；可用时动态获取硬件优化 EP |
| B：兼容支持 | Windows 11 22H2/23H2 x64 | 核心播放、媒体库、FTS5 检索、更新 | 基础 CPU/GPU EP；不承诺 NPU 或动态 EP 目录 |
| C：尽力而为 | Windows 10 22H2 x64（优先在仍有 ESU 的受管环境） | 仅核心播放、本地入库与安全修复；兼容矩阵逐版复测 | 默认关闭；不承诺 NPU、场景理解与加速下载 |

如果 G0 的真机矩阵显示维护 C 级需要明显拖慢核心交付，应正式缩减 C 级范围，而不是持续口头承诺。系统要求至少 8 GB 内存；推荐 16 GB，AI Lab 场景建议 16 GB 以上。

### 1.3 目标与非目标

**目标（1.0 发布门槛）**

- 1080p H.264/AAC 本地文件首帧 P95 ≤ 1.8 s（基准机、NVMe、冷进程、不含首次系统扫描）。
- 冷启动到媒体库可交互 P95 ≤ 2.5 s；10,000 条媒体库游标查询 P95 ≤ 80 ms。
- 播放位置落盘误差 ≤ 2 s；切换清晰度版本后仍续播同一作品。
- 手动强杀 `mpv.exe` 后 ≤ 3 s 完成识别、状态收敛与恢复提示/重建。
- 固定评测集自动匹配 Top-1 ≥ 90%、Top-3 ≥ 97%，错误自动绑定率 < 0.5%。
- 8 小时浸泡与 1,000 次随机操作加进程强杀后，SQLite 无逻辑损坏、无重复任务副作用。
- 关闭 AI 时，核心功能与性能零退化；AI 永不阻塞或抢占播放。
- WebView 无 shell / 文件系统 / HTTP 插件的任意调用面；更新包验签失败必须拒绝安装。

**非目标（1.0 明确不做）**

- 跨设备账号、云同步、远程串流；
- 直播、浏览器在线视频、DRM 内容；
- 全格式转码、媒体转码服务器；
- 全局任意目录后台监控之外的云端索引；
- 在线 AI 调用与默认遥测；
- 让前端直接访问 SQLite、文件系统、网络或子进程。

### 1.4 关键指标口径

| 指标 | 工作负载 | 统计口径 | 类型 |
|---|---|---|---|
| 首帧 TTFF | 1080p H.264/AAC，NVMe，目标码率 8–12 Mbps | `playback_play` 被 Rust 接收 → mpv 首次 Present；内部 `vo-configured + time-pos` 为日常代理，抽样用 PresentMon 校验 | 目标 |
| 冷启动 | 10k 库、图片缓存已存在、无迁移 | 进程创建 → 媒体库首个真实卡片可点击 | 目标 |
| 查询延迟 | 10k `media_items` + 20k `media_files` | 游标分页，不含图片解码 | 目标 |
| 匹配质量 | ≥ 300 条中英文文件名黄金集 | Top-1/Top-3；误绑定率 = 错误自动绑定 ÷ 全部自动绑定 | 目标 |
| 崩溃自由会话 | 内测真实会话 | 无进程异常退出且无恢复对话框的播放会话比例 | 目标 |
| 进度一致性 | 播放、暂停、退出、强杀 | 数据库位置与 mpv 最后已显示位置的差 | 目标 |

基准机需固定并写入 `docs/benchmarks.md`：至少一台中端核显（如 6 核 CPU / 16 GB / Intel Iris Xe 或同级）+ 一台入门独显；测试素材含 4K HEVC 10-bit、HDR、ASS 字幕与高码率 MKV。换硬件或编译器大版本后重跑。

---

## 2. 原稿诊断与关键架构决策

原稿 v1.0 的方向是成立的：Tauri 2 + Rust + mpv + SQLite，播放与刮削解耦，L1/L2/L3 渐进流水线，未匹配内容保留，AI 可替换。问题不在“模块少”，而在几个高风险假设没有被写成可验证边界。v2.0 用以下 ADR 收敛。

### 2.1 v1.0 → v2.0 对照

| 原稿假设或做法 | 实现期风险 | v2.0 决策 |
|---|---|---|
| `transparent: true` 后可把 mpv 表面嵌在 WebView 下方 | Windows 子窗口/合成顺序、DPI、HDR、输入命中都不可由 CSS 保证 | 把渲染表面列为 **P0 未知**；G0 对 `--wid` 子窗口与双窗口方案做真机 A/B，失败则另立 libmpv Spike |
| `media_files` 同时承载物理文件与 TMDB 身份 | 移动/重编码/重匹配互相污染 | 拆分 `media_items`（身份聚合根）与 `media_files`（物理副本）；进度跟随 item |
| `Semaphore(8)` 控制刮削并发 | 进程退出即丢任务；固定并发不等于遵守远端限流 | SQLite 持久化 `jobs` + 租约 + 事务 `outbox`；按主机限流、尊重 429、消费者幂等 |
| Event 混发进度、热状态与通知 | Event 不适合低延迟/高吞吐，异步监听可能乱序 | Command 带回执，Channel 承载按会话/任务的有序流，Event 仅广播低频事实 |
| `ort + DirectML` 直接进 Rust 主路径 | DirectML EP 处于 sustained engineering；Rust 不是 Windows ML 官方一等语言路径；推理可能拖累播放 | 领域只依赖 `AiRuntimePort`；独立 native Worker（首选 C# .NET 8，备选 C++20）；FTS5 为 1.0 底线，向量索引独立可选 |
| Phase 0–5 线性推进，缺退出条件 | 最大风险拖到后期才暴露，团队靠乐观推进 | 12 周 6 道 Gate，每道 Gate 绑定演示物、量化门槛、Feature Flag 与止损动作 |
| 写死 TMDB 图片域名与并发数 | `/configuration` 已要求动态获取 `base_url + file_size + file_path`；限流上限可变 | 配置缓存 + 单客户端限流 + ETag 缓存 + 401/404 不重试；令牌存 Rust 侧凭据 |
| AI 向量表直接进入主库 | `sqlite-vec` 仍为 pre-v1，格式可能破坏性变化 | `VectorIndexPort` 适配；默认关闭；启用时放独立 `vectors.sqlite`，删除重建不碰核心库 |

### 2.2 六个必须冻结的 ADR

**ADR-001：播放表面不是 CSS 问题。**  
`windows` 配置里的 `transparent` 只改变窗口合成属性，不会自动让原生视频子窗口服从 WebView 的层叠上下文。G0 的结论将包含：选定方案、支持矩阵、不可修复限制与放弃条件。`PlayerPort` 必须屏蔽表面差异，使上层只处理播放语义。

**ADR-002：身份与资源分离。**  
`media_items` 表示电影、剧集或单集身份；`media_files` 表示某一块磁盘上的副本/版本。作品元数据、观看进度与 AI 片段挂在 item；路径、大小、mtime、探测信息挂在 file。重新匹配只改 item 的 TMDB 字段；文件移动只改 file。

**ADR-003：任务先持久化，再执行。**  
任何可重试副作用（扫描批处理、匹配、图片下载、AI 分片）先落 `jobs`。业务事实与 outbox 在同一 SQLite 事务提交；内存队列只负责“唤醒”，不是事实源。

**ADR-004：IPC 按语义分层。**  
- Command：有返回值与明确错误码的意图（播放、暂停、查询）。  
- Channel：单个命令/会话/任务拥有的有序流（播放批次、扫描进度、下载进度）。  
- Event：低频、可丢失后重建的广播（主题变更、设置更新、更新可用）。  
所有跨边界 DTO 由 Rust 定义，代码生成 TS 类型，CI 检查生成文件漂移。

**ADR-005：AI 必须可退出。**  
AI 不进入播放器命令链、数据库主迁移或安装必需项。Windows ML 是目标加速路径，CPU 是底线，DirectML 仅兼容回退；硬件优化 EP 的存在性由运行时能力协商决定，不做静态承诺。

**ADR-006：证据先于承诺。**  
每个 Gate 只有“通过 / 回退 / 停止”三种结果。任何数字指标在未完成基线测试前只称“目标”；不得以“接近”代替门槛。

### 2.3 必须纠正的六个事实性误区

1. **“JSON IPC 可以安全暴露给前端。”** 错。mpv 手册明确说明 JSON IPC 本身不是安全协议。它只能位于 Rust 受信进程与 mpv 之间，WebView 永远不接触管道名。
2. **“高帧率状态用 Tauri Event 就行。”** 错。官方文档明确 Event 不适合低延迟、高吞吐或有序流；应使用 Channel，并在 Rust 先合并。
3. **“sidecar 用 shell 插件最省事。”** 不推荐。Rust 直接以参数数组管理 `tokio::process::Command`；不给 WebView shell 权限，也不要让 JS 选择可执行文件。
4. **“Rust 可以直接按 Windows ML 官方文档接。”** 不严谨。官方 Getting Started 提供 C#、C++/WinRT、C/C++、Python 路径，没有 Rust 一等绑定；因此用独立 Worker 隔离语言与运行时。
5. **“FTS5 的 unicode61 能直接搜中文句子。”** 不稳。连续汉字通常被当作长 token，短查询或任意子串召回差。必须预先生成 CJK 双字/词典切分后的 `search_text`，原文不覆盖。
6. **“自动更新和代码签名是一回事。”** 不是。Authenticode 解决 Windows 对发布者与安装包的信任；Tauri Updater 签名解决更新清单/产物来源验证，且在 Tauri 2 中不可关闭。

---

## 3. 系统架构与运行时拓扑

### 3.1 运行时拓扑

```text
┌──────────────────────────── Tauri 主进程 luma.exe ─────────────────────────────┐
│                                                                              │
│  WebView2 (React)                Rust Application Core                        │
│  ┌──────────────────┐   IPC    ┌──────────────────────────────────────────┐  │
│  │ Library / Detail │◀────────▶│ commands → use cases → domain            │  │
│  │ PlayerOverlay    │ Command  │ PlaybackService  IngestService  JobRunner│  │
│  │ Search / Tasks   │ Channel  │ ◀── adapters: SQLite / TMDB / ImageCache │  │
│  └──────────────────┘  Event   └───────────────┬──────────────────────────┘  │
│                                                │                             │
│                              ┌─────────────────┼──────────────────┐          │
│                              ▼                 ▼                  ▼          │
│                     Direct Rust child      Worker process     Custom protocol│
│                     mpv.exe (G0 A/B 表面)   可选 AI Worker     luma-image:// │
└───────────────────────────────┬──────────────────────────────────────────────┘
                                │ named pipe + Job Object
                                ▼
          ┌────────────────────────────────────────────┐
          │ mpv.exe（受信任、版本锁定、无脚本、无用户配置）       │
          │ gpu-next + d3d11 + hwdec=auto-safe          │
          └────────────────────────────────────────────┘

辅助子进程（均由 Rust 直接启动、受 Job Object 管理、对 WebView 不可见）：
- ffprobe.exe：只读媒体技术元数据
- ffmpeg.exe：仅 AI 预处理时抽取音频/关键帧到任务临时目录
- Luma.AiWorker.exe：可选，C#/.NET 8 或 C++20，加载 Windows ML 模型
```

**核心部署原则：一个应用二进制 + 受监督子进程，而不是微服务。** Rust 侧保持模块化单体：域边界、端口与事务边界清晰；只有崩溃隔离、权限隔离或第三方运行时依赖才拆进程。

### 3.2 组件职责

| 组件 | 拥有 | 禁止 |
|---|---|---|
| WebView React | 渲染投影、输入意图、查询缓存、无障碍 | 直接访问 DB/FS/网络/命令行；保存权威播放位置；拼 mpv 参数 |
| Tauri Commands | 参数 schema 校验、调用窗口鉴权、DTO 映射 | 长任务同步阻塞；向 JS 泄漏 SQL/原始异常/凭据 |
| PlaybackService | 会话、`generation`、队列、续播、进度落盘 | 解析终端输出；让前端传任意路径 |
| MpvSupervisor | 进程启动、管道握手、属性观察、Job Object、退避重启 | 读取用户 `mpv.conf`；加载脚本；用 shell 拼接参数 |
| IngestCoordinator | 扫描结果归一、item/file 去重、短事务、outbox 入队 | 在事务中等待网络或 ffprobe |
| JobDispatcher | 租约领取、续租、退避、取消、死信 | 无界 `spawn`；静默无限重试 |
| TmdbAdapter | 认证、主机限流、缓存、重试分类、URL 白名单 | 把 token 注入 WebView；写死图片 base_url |
| ImageCache | 下载、原子写、内容哈希、LRU、主色、孤儿清理 | 把任意路径暴露为可读协议 |
| AiOrchestrator | 任务拆分、策略闸门、模型清单、Worker 生命周期 | 链接模型运行时进主进程；默认上传数据 |
| Diagnostics | 结构化日志、崩溃包、可选遥测 | 记录 token、完整查询串、未脱敏内容 |

### 3.3 依赖方向与模块边界

```text
commands / channels / events
            │  只允许调用
            ▼
application services（用例、事务脚本、PolicyGate）
            │  依赖端口 trait
            ▼
domain（实体、值对象、状态机、纯规则；无 async runtime / sqlx / reqwest / windows crate）
            ▲
adapters（SQLite、TMDB、mpv、ffprobe、文件系统、WinML Worker、凭据）
```

依赖只能由外向内。领域层不出现 `mpv`、`DirectML`、`sqlx::Row`、Tauri DTO。适配器负责把外部异常映射成稳定错误码。

### 3.4 启动与关闭序列

1. 单实例互斥量；读取 `LocalAppData\Luma` 路径，不写安装目录。
2. 打开 SQLite：`foreign_keys=ON`、WAL；执行快速完整性检查。
3. 若 schema 版本高于当前可读版本，进入只读恢复页，不修改数据库。
4. 迁移前备份；失败则恢复备份，主界面显示恢复结果。
5. 启动 `JobDispatcher` 与 Outbox Relay；恢复过期租约；不立即启动 mpv/AI Worker。
6. 创建主窗口并加载本地资源；前端请求 `app_snapshot` 后渲染，禁止白屏等待图片。
7. 用户发起播放时才按需启动 mpv；AI 仅在有已排队任务、通过策略且用户开启时启动 Worker。
8. 退出时：停止接收新任务 → 请求 mpv 保存最后 checkpoint → 超时则终止 Job Object → flush DB → 退出。Windows 进程崩溃时 Job Object `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` 兜底回收子进程。

### 3.5 不变量

- SQLite 是唯一本地事实源；内存状态与 UI 必须可重建。
- 每个聚合只有一个写者；跨聚合更新通过用例与 outbox。
- 外部请求、解码与推理不在数据库写事务内执行。
- 任何跨 IPC 热状态都带 `sessionId/generation` 或 `jobId`；前端丢弃过期值。
- 未匹配、离线或 AI 关闭都是正常状态，不是异常页面。

---

## 4. 播放子系统：表面、进程与状态机

### 4.1 表面方案：先把 P0 风险关进实验室

> **事实：** mpv 的 `--wid` 在 win32 上接收 `HWND`（按无符号 32 位处理），mpv 会创建自己的窗口并把传入窗口设为父窗口。它是子窗口，不会自动变成“WebView 下方的背景层”。

#### 候选 A：`--wid=<HWND>` 子窗口集成

- mpv 的视频 HWND 位于应用主窗口客户区内，覆盖视频矩形；WebView 负责视频矩形外的侧栏/顶栏。
- 控件层不能假设普通 DOM `position: fixed` 能盖在 mpv 子窗口之上：需要**第三个透明控制窗**（独立 WebView2/分层 HWND，拥有 owner 关系并置于 mpv 之上），或在原生侧绘制控制层。透明窗空白区域必须能穿透点击，且不能遮挡字幕。
- Rust 负责同步 DIP → 物理像素 → 客户区坐标；处理 `WM_DPICHANGED`、窗口最大化/还原、跨屏移动与全屏。
- 优点：视觉一体化最佳。缺点：窗口层叠、透明输入、HDR 与 DPI 的验证成本最高。

#### 候选 B：mpv 自有窗口 + Tauri 控制/媒体库窗口

- mpv 创建并拥有视频窗口，Rust 以无边框窗口和单实例状态控制它；Tauri 主窗口保留媒体库、详情、任务中心或作为紧凑遥控层。
- 全屏时由 mpv 窗口独占显示，`Esc` 退出并回到主窗口；Windows 任务视图只显示一个主任务条目（通过 owner/窗口样式处理，需 G0 验证）。
- 优点：输入、全屏、HDR 与 DPI 风险低，落地快。缺点：无法获得与媒体库完全连续的覆盖式转场。

#### 候选 C（兜底）：libmpv 自绘表面

仅当 A 与 B 都不满足门槛时启动。用 libmpv render API 把帧输出到应用自有的 D3D11 swapchain，字幕与控制层由原生/WebView 组合。它把进程内崩溃风险、编解码库集成和许可证处理带回主进程，因此不是默认选项。

#### G0 真机矩阵（三个候选共同测量）

| 维度 | 覆盖 |
|---|---|
| OS | Win11 24H2、Win11 23H2；Win10 22H2 作为 C 级兼容项 |
| 显示 | 100% / 125% / 150% DPI，主副屏 DPI 不同，横竖屏切换 |
| 状态 | 窗口化、最大化、全屏、Alt+Tab、锁屏解锁、睡眠唤醒、多显示器拔插 |
| 内容 | SDR/HDR10、4K HEVC 10-bit、ASS 字幕、多音轨、高码率 MKV |
| 故障 | 强杀 mpv、抢占 GPU、移除媒体文件、音频设备切换 |

门槛见 G0。若 A 在 W2 结束仍未通过，立即切 B；不得用“后面再修透明窗”推迟决定。

### 4.2 `PlayerPort` 与进程隔离

```rust
#[async_trait]
pub trait PlayerPort: Send + Sync {
    async fn load(&self, req: LoadRequest) -> Result<PlaybackReceipt, PlayerError>;
    async fn command(&self, session: SessionId, cmd: PlayerCommand) -> Result<(), PlayerError>;
    async fn snapshot(&self, session: SessionId) -> Result<PlayerSnapshot, PlayerError>;
    async fn shutdown(&self, session: SessionId, mode: ShutdownMode) -> Result<(), PlayerError>;
}
```

- 同一时刻最多 1 个活跃 mpv 进程/播放会话；“下一部”复用进程或有序回收，不能并行叠放两个音频输出。
- 媒体路径只能由 Rust 通过 `file_id` 在 DB 解析并规范化；前端永远不传路径、可执行文件名或原始 mpv 参数。
- mpv 可执行文件由随包 `externalBin` 提供；Tauri 的 `externalBin` 在 Windows 需要带 target triple 后缀的文件，例如 `binaries/mpv-x86_64-pc-windows-msvc.exe`。
- Rust 直接使用 `tokio::process::Command` 参数数组启动；不经过 `cmd.exe`、PowerShell 或 shell 插件。
- 进程放入独立 Windows Job Object（`KILL_ON_JOB_CLOSE`）；记录 PID、启动时间与管道 nonce，便于异常回收。
- 随包 mpv 使用固定构建脚本与本项目安全基线，禁用 libcurl/yt-dlp/脚本与非本地协议能力，避免媒体内部引用触发联网。若构建参数无法完全去除网络，则必须在 G0 把“本地路径白名单 + 网络隔离策略”列为未通过项，而不是默认假设安全。

### 4.3 启动参数基线

```text
mpv.exe
  --no-config
  --load-scripts=no
  --terminal=no
  --msg-level=all=warn
  --osc=no
  --osd-level=0
  --media-controls=no
  --input-default-bindings=no
  --input-builtin-bindings=no
  --idle=yes
  --keep-open=yes
  --force-window=yes
  --resume-playback=no
  --save-position-on-quit=no
  --vo=gpu-next
  --gpu-context=d3d11
  --hwdec=auto-safe
  --input-ipc-server=\\.\pipe\luma-mpv-<192-bit-nonce>
```

说明与边界：

- `--no-config` 阻止加载用户/系统 `mpv.conf`、`input.conf`、脚本和恢复文件；不要读取用户现有 mpv 配置，避免不可控插件执行。
- `--vo=gpu-next --gpu-context=d3d11 --hwdec=auto-safe` 是基线：`auto-safe` 在白名单硬解失败时允许软回退；`d3d11va` 需要匹配的 VO 与 GPU context。不要使用 `hwdec=auto-unsafe`。
- HDR tone mapping、`target-colorspace-hint`、VRR、字幕字体替换属于**能力配置文件**，由显示/驱动探测决定；任何实验参数都必须有 SDR/软解回退。
- 外部字幕由 Rust 校验路径与大小后，通过 IPC `sub-add` 显式加载；不依赖自动扫描任意相邻文件。先检测 UTF-8/UTF-16/GB18030 与 BOM，保留原文，解码失败则提示而不猜测。
- 音量、静音、倍速默认由 Luma 的 `app_settings` 持久化，不依赖 mpv watch-later 文件。

### 4.4 命名管道握手与 JSON IPC

> **事实：** mpv 的 JSON IPC 协议不是安全协议。随机管道名、无配置与进程回收只能降低暴露面，不能把它当成身份认证。

实现规则：

1. 每次启动生成新的 192-bit CSPRNG nonce 作为管道名；不复用名称、不写日志、不跨进程共享给 WebView。
2. 连接只在 Rust 内部持有。请求为一行 JSON：

```json
{"command":["observe_property",7,"time-pos"],"request_id":42}
```

3. 维护单调 `request_id` 映射到 `oneshot`；响应按 `request_id` 关联，2 s 超时（`loadfile` 等显式长操作可配置 5 s）；不能按“收到的下一行”对应请求。
4. 读取端有单行上限（建议 1 MiB）与总行数保护；遇到非法 UTF-8/超大行即判 IPC 损坏并重启会话，避免内存被恶意媒体元数据拉爆。
5. 握手顺序：`connect pipe` → 发送 `observe_property` 集合（`time-pos`、`duration`、`pause`、`eof-reached`、`track-list`、`chapter-list`、`volume`、`mute`、`speed`、`vo-configured` 等）→ `loadfile <path> replace` → 等 `file-loaded` 后恢复位置/暂停状态。
6. `property-change` 的初始值与后续增量可能重复；Reducer 必须幂等。离散事件（`file-loaded`、`end-file`、轨道变化）立即发送；`time-pos` 合并。
7. 仅接收白名单属性/事件；不把任意 mpv JSON 透传给前端，避免内部字段成为事实上的 ABI。

### 4.5 状态机与会话代次

```text
Idle
  └─ playback_play(request_id) ─▶ Launching ─▶ Loading ─▶ Ready/Playing ⇄ Paused
                                      │            │           │
                                      └─ failed ───┴─ end ─────┴─ stop ─▶ Ended
Mpv crashed: Playing/Paused/Loading ─▶ Crashed ──(退避≤3次/60s)──▶ Recovering
                                                     └─ 超限 ─▶ Failed(恢复提示)
```

- `SessionId` 每次播放尝试唯一；同一 `SessionId` 内 `generation` 单调递增。应用重启后 generation 可重新计数，但 `SessionId` 全局唯一。
- `PlaybackEvent` 必带 `sessionId` 与 `generation`。前端只接受当前会话且 generation 不小于已知值的事件；旧值丢弃并记本地诊断计数。
- `playback_play` 接受 `requestId` 幂等键，60 s 内重复调用返回同一回执，不产生第二个 mpv。
- 命令返回 `PlaybackReceipt { sessionId, generation, initial }` 立即完成；首帧、轨道与错误通过会话 Channel 到达。

### 4.6 4 Hz 热状态与进度落盘

mpv 的 `time-pos` 更新频率可能高于 UI 所需。Rust 不把每条更新都转发：

```text
observe_property(time-pos) ─▶ watch/latest cell（覆盖旧值）
                                  │ 每 250 ms tick
                                  ▼
                     PlaybackSample { position, generation }
                                  │
                                  ▼ bounded Channel
                               WebView
```

- UI 位置刷新上限 4 Hz，latest-wins；暂停、seek、缓冲、轨道切换、结束等离散变化立即发。
- 不得用无界 channel；慢 WebView 时保留最新位置并丢弃中间采样，不让播放线程阻塞。
- 进度写 `playback_progress` 的时机：每 5 s 检查点 + 暂停 + seek 完成 + 正常退出 + mpv 非正常退出后的最后一个稳定 checkpoint。最后一次稳定位置误差目标 ≤ 2 s。
- 播放位置是**已确认的播放状态**，不是前端计时器推算值。前端拖动进度条只发送 `playback_seek(target_ms)` 意图，等 Rust 返回/Channel 确认后再更新。
- 完成判定默认 `duration > 0 && position >= 95%`，或明确收到 `eof-reached`；重播时清 `completed_at`。小于 30 s 的短片用 `max(95%, duration - 2s)`。
- 进度挂在 `item_id`。切换版本时按该版本时长 clamp：若旧进度位于片尾 20 s 内且未完成，从 0 开始；否则按毫秒恢复。

### 4.7 崩溃、重启与错误分类

- `MpvSupervisor` 监测进程退出码与管道 EOF；强杀后 ≤ 1 s 感知，≤ 3 s 给出恢复结果（G0 门槛）。
- 自动恢复策略：保存最后 checkpoint，按 250 ms → 1 s → 4 s 退避重建，最多 3 次/60 s；超过后进入 `Failed`，UI 提供“重试 / 打开日志 / 返回媒体库”。
- 播放错误必须是稳定分类而非字符串：

| 错误码 | 示例 | UI 动作 |
|---|---|---|
| `MEDIA_NOT_FOUND` | 外置盘离线、文件被删 | 定位来源、移除副本 |
| `MEDIA_UNSUPPORTED` | 编码/容器不支持 | 展示探测信息，换版本 |
| `GPU_INIT_FAILED` | D3D11 设备丢失、驱动异常 | 重试、切 SDR/软回退 |
| `AUDIO_DEVICE_FAILED` | 输出设备切换 | 重试、系统声音设置 |
| `MPV_IPC_TIMEOUT` | 管道阻塞/版本不匹配 | 重启会话并上报诊断 |
| `MPV_CRASHED` | 退出码/异常终止 | 恢复提示、有限重建 |
| `PLAYBACK_CONFLICT` | 正在切换另一部 | 等完成或取消旧请求 |

### 4.8 控制交互

- 首帧前显示上一张封面/主色与“正在打开”，不把“缓冲中”变成无限 spinner；连续 3 s 无首帧给出取消与诊断入口。
- 播放器控制层 2.5 s 无操作淡出，但仅在正在播放、指针不在控件上、无抽屉/菜单聚焦时隐藏；暂停、键盘导航、打开菜单或拖动后保持可见。
- 常用键盘：`Space/K` 播放暂停、`←/→` ±10 s、`Shift+←/→` ±30 s、`↑/↓` 音量、`M` 静音、`F` 全屏、`C` 字幕、`Esc` 逐层关闭（菜单 → 抽屉 → 覆盖层 → 退出全屏）。
- 全屏只保留视频、mpv 渲染的字幕与短暂出现的控制层；鼠标移入底栏才出现。播放期间 UI 动画只允许 `opacity/transform`，禁止触发布局重排。

---

## 5. 媒体入库、刮削与可靠任务

### 5.1 扫描：只发现本地事实

扫描阶段不访问网络，不调用 AI，不等待图片：

```text
source 已登记
  └─ Walk（批 500）→ upsert files → 生成 outbox(FileDiscovered)
       └─ 完成后更新 source.last_scan_id；对未出现的文件标记 missing（遵循离线宽限）
```

规则：

- 只接受用户通过 Rust 原生对话框登记/选择的根目录；后端做 canonicalize，拒绝指向系统关键目录或可执行文件目录的批量导入，除非用户明确确认。
- Windows 路径唯一性以 `(source_id, normalized_path)` 为准，normalize 基于 `GetFinalPathNameByHandleW` 或等价的 Win32 处理，避免仅做字符串小写导致 junction/短路径重复。
- 扫描跳过 reparse point/junction 循环（记录跳过原因）；默认忽略 macOS 元数据、系统卷信息与临时下载扩展名（`.part/.tmp/.crdownload`），不删除用户文件。
- 增量依据：`size_bytes + mtime_ns`；重命名/移动先用同卷 `file_id`（volume serial + file index）识别，无法取得时用“大小 + 头尾采样 SHA-256”在同一次扫描内匹配。全文件哈希仅作为显式“校验/重新探测”操作。
- 外置盘离线时，不因一次扫描把全部条目标成 missing。空扫描或根路径不可用先标记 source `offline`；只有连续完整扫描成功且超过宽限期（默认 24 h/3 次）才写 `missing_since`。历史进度、元数据、AI 片段不删除。
- `ffprobe` 在独立任务中异步运行，结果写 `media_files.technical_json`；媒体库列表不读取该大字段。

### 5.2 文件名解析与匹配评分

解析顺序（每步可记录证据，禁止不可解释的“魔法正则”）：

1. 去掉扩展名与目录前缀，保留父目录用于季/集上下文。
2. 剥离技术标签：分辨率、编码、HDR/DV、音轨、发布组、版本词；避免把年份、分辨率或副标题数字误判为集号。
3. 有序提取单集：`S01E05`、`S01.E05`、`Season 1 Episode 5`、`第 2 季 第 08 集`、`EP01`；仅在上下文明确时接受裸数字。
4. 提取年份与清洗标题；生成 `normalized_title`（Unicode NFKC、大小写折叠、去标点、常见别名归一）。
5. 产出 `ParsedName { title, year, season, episode, confidence, evidence[] }` 并以 `parser_version` 记录；解析器升级允许重跑但不自动覆盖人工绑定。

匹配评分采用可调权重的基线，不把公式当真理：

```text
score = 0.45 * title_similarity
      + 0.20 * year_match
      + 0.20 * episode_match
      + 0.10 * popularity_prior
      + 0.05 * original_title_match
      - ambiguity_penalty

auto 绑定：score ≥ 0.86 且 top1 - top2 ≥ 0.10 且无硬冲突
待确认：  score ≥ 0.65 或仅存在硬冲突
未匹配：  其余
```

硬冲突包括：电影搜索命中剧集、季/集号不存在、年份差超过 1、标题仅有通用词匹配。阈值由 golden corpus 调参；任何新解析器规则都必须加回归样例。

人工匹配若把占位电影改为剧集，在一个短事务内完成“创建/复用 series 父项 → 将单集 item 的 `parent_id` 指向父项并写入季/集号 → 把文件迁到新 item → 迁移 `playback_progress`（保留最大位置与完成标记）→ 取消旧 AI 派生任务”；任何一步失败整体回滚。原 item 没有其它文件引用时删除，避免留下孤立占位。

目标：自动匹配 Top-1 ≥ 90%、Top-3 ≥ 97%、错误自动绑定 < 0.5%。后者的分母是“自动绑定数”，不能把它稀释到全部文件。

### 5.3 TMDB 访问策略

> **事实：** TMDB v3 默认建议使用 Bearer Access Token；旧“40 请求/10 秒”限制已停用，但仍有约 40 rps 量级、可变的上限，并可能返回 429。官方图片地址必须由 `/configuration` 的 `base_url + file_size + file_path` 组成。

1. **凭据**：只保存在 Rust 侧 Windows Credential Manager（库封装如 `keyring`）或用户选择的系统凭据仓库；设置页只返回“已配置/未配置”。发布版不内置共享开发者 token（桌面二进制中的 token 不是秘密）；优先 BYO token，若采用应用代理，则代理负责派发短期票据与配额。
2. **客户端**：全应用单例 `TmdbClient`；`reqwest` 使用 rustls，连接超时 5 s、整体 20 s；只允许 `https://api.themoviedb.org` 与配置返回的图片主机，重定向必须重新做主机校验或直接拒绝。
3. **限流**：起始目标 4 rps（burst 4），根据 429 与延迟自适应降速；`429` 有 `Retry-After` 则严格遵守，否则指数退避 + 全抖动（1 s 起，上限 2 min）。这是客户端保护，不是对 TMDB 上限的宣称。
4. **重试分类**：仅重试 `408/425/429/5xx` 与网络暂时错误；`400/401/403/404` 不重试，分别映射为参数、凭据、权限、未找到。连续 5 次 5xx/超时在 60 s 内熔断 60 s，熔断状态显示在任务中心。
5. **缓存**：`http_cache` 存 `method + canonical_url + language + query` 的 ETag/Last-Modified、状态与 JSON；`If-None-Match` 命中返回 304 时刷新 `fetched_at`。search 24 h、details 30 d、configuration 7 d、季集 7 d（均可配置）；离线优先读 stale，任务恢复联网后再验证。
6. **语言与回退**：请求 `zh-CN`，缺失标题/简介时保留 `original_title` 并异步补一次 `en-US`/原语言回退；UI 不把空字符串当成功。`append_to_response` 仅用于需要的详情子资源，减少调用。
7. **内容边界**：TMDB 响应是不可信外部文本，React 只以文本渲染；不把 remote image URL 直接塞进 `<img>`（由 ImageCache 代理），不执行 HTML。

### 5.4 图片缓存

- 键：`sha256(tmdb_file_path + '\0' + size_name + '\0' + image_config_rev)`；文件名不是原始 URL。
- 下载写入 `cache/images/<prefix>/<key>.part`，校验 HTTP 2xx、Content-Length 上限（单图 20 MB）、扩展/魔数属于 JPEG/PNG/WebP，再原子 `rename` 为 `<key>`；数据库仅在 rename 后标 `ready`。
- 默认上限 1.5 GB 或 1,200 项，先到先触发；水位 85%，按 `last_accessed_at` LRU，固定“当前打开详情/最近 20 项”不淘汰；删除只针对缓存索引内路径，拒绝跟随 reparse point。
- 首次展示：`dominant_color`（入库后离线从低清图或采样计算）+ 可选 `w92` 模糊占位；`<img>` 只有 ready 才替换，使用固定 `aspect-ratio` 避免列表跳动。
- 图片通过自定义协议 `luma-image://`（Windows 上即 `http://luma-image.localhost/...`）按不透明 `cache_key` 读取；协议 handler 查表、canonicalize、强制位于缓存根内，禁止目录遍历与任意文件读取，只支持 GET/HEAD，响应 `X-Content-Type-Options: nosniff`、`Cache-Control: private, max-age=...`。
- 启动时清理孤儿 `.part` 与数据库无引用的旧文件；缓存可整体删除并从 TMDB 重建，不影响 `media_items`。

### 5.5 L1 / L2 / L3 是依赖层，不是一个大事务

| 层 | 产出 | 触发 | 失败语义 |
|---|---|---|---|
| L1 本地与文本 | file 技术信息、解析、TMDB 身份/标题/简介/季集 | 扫描批完成、手动重匹配 | 网络失败保留本地事实，任务退避；可离线浏览 |
| L2 图片 | 海报/背景/剧照缓存、主色 | item 获匹配后、详情打开时优先 | 不阻塞 L1；占位不白屏；缓存可重建 |
| L3 AI | 字幕清洗/分段、章节/场景摘要、向量 | 显式开启 + 策略允许 + 依赖就绪 | 可暂停、取消、删除、重建；关闭后核心零缺失 |

每一层写入独立表或独立字段，带 `model_hash/prompt_version` 或 `metadata_rev`；下一层通过 outbox 事件获知“依赖已满足”，而不是把网络和推理串进一个长任务。

### 5.6 持久化任务与 Outbox

`jobs` 状态机：

```text
queued ──claim──▶ leased ──success──▶ done
  ▲                 │
  └──retry/backoff──┴──terminal──▶ failed(dead)
  └──user cancel──────────────────▶ cancelled
```

- 字段：`id, kind, priority, payload_json, idempotency_key UNIQUE, state, available_at, lease_until, attempts, max_attempts, last_error_kind, last_error_message, created_at, updated_at`。
- 领取使用短事务 `BEGIN IMMEDIATE`，SQLite 单写者天然避免两个消费者同时拿到同一行：

```sql
BEGIN IMMEDIATE;
WITH candidate AS (
  SELECT id
  FROM jobs
  WHERE state = 'queued' AND available_at <= :now
    AND kind IN (SELECT value FROM json_each(:allowed_kinds))
  ORDER BY priority DESC, available_at ASC
  LIMIT 1
)
UPDATE jobs
SET state = 'leased', lease_until = :lease_until,
    attempts = attempts + 1, updated_at = :now
WHERE id = (SELECT id FROM candidate) AND state = 'queued'
RETURNING *;
COMMIT;
```

- 长任务每 `lease/3` 续租（心跳）。Worker 崩溃后租约自然过期，下一轮把 `leased` 且 `lease_until < now` 的行重新置 `queued`（attempts 已计入）。
- 失败：`attempts < max_attempts` → `queued` 且 `available_at = now + backoff + jitter`；否则 `failed` 并允许用户在任务中心手动“重试一次”（重置 attempts）。取消为协作式 `CancellationToken`，在批次/分片边界生效，不在写事务内强行中止。
- 幂等键示例：
  - `scan:{source_id}:{generation}:{batch_no}`
  - `match:{file_id}:{parser_version}:{tmdb_language}`
  - `image:{image_key}`
  - `ai:{item_id}:{file_id}:{stage}:{model_hash}:{prompt_version}`
- 业务写入与 outbox 行同一事务：

```sql
BEGIN IMMEDIATE;
INSERT OR IGNORE INTO media_files (...) VALUES (...);
INSERT OR IGNORE INTO outbox (
  id, aggregate_type, aggregate_id, event_type, event_version, payload_json, created_at
) VALUES (
  :event_id, 'media_file', :file_id, 'MediaFileDiscovered', 1, :payload_json, :now
);
COMMIT;
```

- Outbox Relay 领取 `published_at IS NULL` 的未发布事件，在本地事务内执行幂等下游动作（创建下游 job 或更新投影），成功即置 `published_at`。**至少一次投递 + 幂等消费 = 至多一次业务效果。** 进程内事件总线只用于低延迟唤醒 UI，不承担可靠性。
- 扫描进度用任务独占 Channel 每 250 ms 节流合并；完成/失败/取消是权威终止消息。100k 文件扫描的 IPC 消息目标 < 2,000 条。

### 5.7 重试、限流与队列隔离

- 队列：`critical`（恢复/用户主动重试）、`metadata`、`image`、`ai`。metadata 与 image 独立并发池；AI 永远 `max_parallel=1` 且听 PolicyGate。
- 全局限流器按“主机 + 凭据”分桶，不按 job 数量分桶；429 触发全局冷却而非某个 worker 重试风暴。
- 网络任务 payload 不存 token；重试前重新读取凭据句柄。payload schema 带 `schema_version`，升级时旧任务可识别/丢弃并重建。
- 任务中心只展示用户可行动的信息：阶段、进度、重试时间、最后原因、取消/重试按钮；不展示原始堆栈。

---

## 6. 数据模型、索引与迁移

### 6.1 数据库位置与连接策略

- 位置：`%LOCALAPPDATA%\Luma\luma.db`（不使用 Roaming/OneDrive 同步目录；不放在网络共享或便携盘）。
- 连接：1 个写连接（由 `WriterActor` 串行化）+ 最多 4 个只读连接。只读查询绝不升级为写事务。
- 启动 PRAGMA：

```sql
PRAGMA journal_mode = WAL;
PRAGMA foreign_keys = ON;
PRAGMA busy_timeout = 5000;
PRAGMA synchronous = NORMAL;
PRAGMA temp_store = MEMORY;
PRAGMA wal_autocheckpoint = 1000;
```

`synchronous=NORMAL` 在 WAL 下能抵抗应用崩溃/进程终止，但不保证突然断电时最后若干事务不丢失；这是性能与耐久度的显式取舍。关键设置/最后进度可接受该取舍，数据库每 5 分钟做一致性 checkpoint 而非 `fsync` 每次写入。

### 6.2 v1 核心 DDL（可执行基线）

以下为迁移 `0001_core.sql` 的核心对象。`sqlx` 负责 `_sqlx_migrations`；不要手写第二套迁移版本表。所有时间戳为 UTC 毫秒整数；ID 为 Rust 生成的 UUIDv7/ULID 文本。

```sql
CREATE TABLE media_sources (
  id                TEXT PRIMARY KEY,
  root_path         TEXT NOT NULL,
  normalized_root   TEXT NOT NULL UNIQUE,
  label             TEXT NOT NULL,
  enabled           INTEGER NOT NULL DEFAULT 1 CHECK (enabled IN (0,1)),
  online_state      TEXT NOT NULL DEFAULT 'unknown'
                    CHECK (online_state IN ('unknown','online','offline')),
  last_scan_id      TEXT,
  created_at        INTEGER NOT NULL,
  updated_at        INTEGER NOT NULL
);

CREATE TABLE scans (
  id                TEXT PRIMARY KEY,
  source_id         TEXT NOT NULL REFERENCES media_sources(id) ON DELETE CASCADE,
  mode              TEXT NOT NULL CHECK (mode IN ('full','incremental')),
  state             TEXT NOT NULL CHECK (state IN ('queued','walking','reconciling','done','cancelled','failed')),
  started_at        INTEGER,
  finished_at       INTEGER,
  total_seen        INTEGER NOT NULL DEFAULT 0,
  added_count       INTEGER NOT NULL DEFAULT 0,
  updated_count     INTEGER NOT NULL DEFAULT 0,
  missing_count     INTEGER NOT NULL DEFAULT 0,
  error_code        TEXT,
  created_at        INTEGER NOT NULL
);
CREATE INDEX ix_scans_source_created ON scans(source_id, created_at DESC);

CREATE TABLE media_items (
  id                TEXT PRIMARY KEY,
  kind              TEXT NOT NULL CHECK (kind IN ('movie','series','episode')),
  parent_id         TEXT,
  tmdb_id           INTEGER,
  season_number     INTEGER,
  episode_number    INTEGER,
  title             TEXT NOT NULL,
  original_title    TEXT,
  overview          TEXT,
  release_date      TEXT,
  runtime_min       INTEGER,
  vote_average_x10  INTEGER,
  genres_json       TEXT NOT NULL DEFAULT '[]',
  dominant_color    TEXT,
  poster_key        TEXT,
  backdrop_key      TEXT,
  match_state       TEXT NOT NULL DEFAULT 'unmatched'
                    CHECK (match_state IN ('auto','manual','review','unmatched')),
  match_score       REAL,
  match_source      TEXT,
  metadata_rev      INTEGER NOT NULL DEFAULT 0,
  created_at        INTEGER NOT NULL,
  updated_at        INTEGER NOT NULL,
  FOREIGN KEY (parent_id) REFERENCES media_items(id) ON DELETE CASCADE,
  CHECK (
    (kind = 'episode' AND parent_id IS NOT NULL
      AND season_number >= 0 AND episode_number >= 1)
    OR
    (kind IN ('movie','series') AND parent_id IS NULL
      AND season_number IS NULL AND episode_number IS NULL)
  )
);

CREATE UNIQUE INDEX ux_items_tmdb_movie
  ON media_items(tmdb_id)
  WHERE kind = 'movie' AND tmdb_id IS NOT NULL;
CREATE UNIQUE INDEX ux_items_tmdb_series
  ON media_items(tmdb_id)
  WHERE kind = 'series' AND tmdb_id IS NOT NULL;
CREATE UNIQUE INDEX ux_items_episode_number
  ON media_items(parent_id, season_number, episode_number)
  WHERE kind = 'episode';
CREATE INDEX ix_items_library
  ON media_items(kind, updated_at DESC, id DESC);
CREATE INDEX ix_items_parent
  ON media_items(parent_id, season_number, episode_number);

CREATE TABLE media_files (
  id                  TEXT PRIMARY KEY,
  source_id           TEXT NOT NULL REFERENCES media_sources(id) ON DELETE CASCADE,
  item_id             TEXT REFERENCES media_items(id) ON DELETE SET NULL,
  path                TEXT NOT NULL,
  normalized_path     TEXT NOT NULL,
  volume_serial       TEXT,
  file_index          TEXT,
  size_bytes          INTEGER NOT NULL CHECK (size_bytes >= 0),
  mtime_ns            INTEGER NOT NULL,
  head_tail_hash      TEXT,
  parse_state         TEXT NOT NULL DEFAULT 'pending'
                      CHECK (parse_state IN ('pending','parsed','ambiguous','failed')),
  parsed_title        TEXT,
  parsed_year         INTEGER,
  parsed_season       INTEGER,
  parsed_episode      INTEGER,
  parse_confidence_x1000 INTEGER,
  probe_state         TEXT NOT NULL DEFAULT 'pending'
                      CHECK (probe_state IN ('pending','probed','failed','skipped')),
  technical_json      TEXT,
  missing_since       INTEGER,
  last_seen_scan_id   TEXT,
  created_at          INTEGER NOT NULL,
  updated_at          INTEGER NOT NULL,
  UNIQUE (source_id, normalized_path)
);
CREATE INDEX ix_files_item_active ON media_files(item_id, missing_since);
CREATE INDEX ix_files_parse ON media_files(parse_state, updated_at);
CREATE INDEX ix_files_seen ON media_files(source_id, last_seen_scan_id);
CREATE INDEX ix_files_identity ON media_files(volume_serial, file_index)
  WHERE volume_serial IS NOT NULL AND file_index IS NOT NULL;

CREATE TABLE playback_progress (
  item_id       TEXT PRIMARY KEY REFERENCES media_items(id) ON DELETE CASCADE,
  position_ms   INTEGER NOT NULL DEFAULT 0 CHECK (position_ms >= 0),
  duration_ms   INTEGER CHECK (duration_ms IS NULL OR duration_ms >= 0),
  completed     INTEGER NOT NULL DEFAULT 0 CHECK (completed IN (0,1)),
  completed_at  INTEGER,
  updated_at    INTEGER NOT NULL
);
CREATE INDEX ix_progress_recent ON playback_progress(updated_at DESC);
CREATE INDEX ix_progress_incomplete
  ON playback_progress(updated_at DESC) WHERE completed = 0;

CREATE TABLE playback_sessions (
  id            TEXT PRIMARY KEY,
  item_id       TEXT NOT NULL REFERENCES media_items(id) ON DELETE CASCADE,
  file_id       TEXT REFERENCES media_files(id) ON DELETE SET NULL,
  generation    INTEGER NOT NULL CHECK (generation >= 1),
  state         TEXT NOT NULL CHECK (state IN
                 ('launching','loading','playing','paused','ended','failed','crashed')),
  checkpoint_ms INTEGER NOT NULL DEFAULT 0 CHECK (checkpoint_ms >= 0),
  exit_kind     TEXT CHECK (exit_kind IN ('graceful','crashed','app_shutdown')),
  started_at    INTEGER NOT NULL,
  updated_at    INTEGER NOT NULL
);
CREATE INDEX ix_sessions_item ON playback_sessions(item_id, started_at DESC);
CREATE INDEX ix_sessions_recover ON playback_sessions(state, updated_at DESC);

CREATE TABLE jobs (
  id                 TEXT PRIMARY KEY,
  kind               TEXT NOT NULL,
  priority           INTEGER NOT NULL DEFAULT 0,
  payload_json       TEXT NOT NULL,
  payload_version    INTEGER NOT NULL DEFAULT 1,
  idempotency_key    TEXT NOT NULL UNIQUE,
  state              TEXT NOT NULL DEFAULT 'queued'
                     CHECK (state IN ('queued','leased','done','failed','cancelled')),
  available_at       INTEGER NOT NULL,
  lease_until        INTEGER,
  attempts           INTEGER NOT NULL DEFAULT 0,
  max_attempts       INTEGER NOT NULL DEFAULT 5,
  last_error_kind    TEXT,
  last_error_message TEXT,
  created_at         INTEGER NOT NULL,
  updated_at         INTEGER NOT NULL
);
CREATE INDEX ix_jobs_claim ON jobs(state, kind, priority DESC, available_at);
CREATE INDEX ix_jobs_lease ON jobs(state, lease_until);

CREATE TABLE outbox (
  id              TEXT PRIMARY KEY,
  aggregate_type  TEXT NOT NULL,
  aggregate_id    TEXT NOT NULL,
  event_type      TEXT NOT NULL,
  event_version   INTEGER NOT NULL DEFAULT 1,
  payload_json    TEXT NOT NULL,
  available_at    INTEGER NOT NULL,
  attempts        INTEGER NOT NULL DEFAULT 0,
  published_at    INTEGER,
  last_error      TEXT,
  created_at      INTEGER NOT NULL
);
CREATE INDEX ix_outbox_unpublished
  ON outbox(published_at, available_at, created_at)
  WHERE published_at IS NULL;

CREATE TABLE http_cache (
  cache_key       TEXT PRIMARY KEY,
  etag            TEXT,
  last_modified   TEXT,
  status          INTEGER NOT NULL,
  content_type    TEXT,
  response_json   TEXT NOT NULL,
  fetched_at      INTEGER NOT NULL,
  expires_at      INTEGER NOT NULL
);

CREATE TABLE image_cache (
  cache_key       TEXT PRIMARY KEY,
  tmdb_path       TEXT NOT NULL,
  size_name       TEXT NOT NULL,
  relative_path   TEXT NOT NULL,
  byte_len        INTEGER NOT NULL CHECK (byte_len >= 0),
  width           INTEGER,
  height          INTEGER,
  dominant_color  TEXT,
  state           TEXT NOT NULL DEFAULT 'pending'
                  CHECK (state IN ('pending','ready','failed')),
  last_accessed_at INTEGER NOT NULL,
  created_at      INTEGER NOT NULL,
  UNIQUE (tmdb_path, size_name)
);
CREATE INDEX ix_image_lru ON image_cache(state, last_accessed_at);

CREATE TABLE app_settings (
  key        TEXT PRIMARY KEY,
  value_json TEXT NOT NULL,
  updated_at INTEGER NOT NULL
);
```

### 6.3 AI 片段与 FTS5 表

中文检索必须修正 tokenization 假设。基线做法：原文保留在 `text/summary`，由 Rust 对 CJK 连续串生成重叠双字、对 ASCII 生成小写词元，统一空格拼接为 `search_text`；查询走同一 `tokenize_query`。例如“潮汐之后” → `潮汐 汐之 之后`。单字查询在已选范围的 item 上走 `LIKE` 降级，不强行用 FTS。

```sql
CREATE TABLE ai_chunks (
  id              INTEGER PRIMARY KEY,
  item_id         TEXT NOT NULL REFERENCES media_items(id) ON DELETE CASCADE,
  file_id         TEXT NOT NULL REFERENCES media_files(id) ON DELETE CASCADE,
  source_kind     TEXT NOT NULL
                  CHECK (source_kind IN ('transcript','scene','chapter','metadata')),
  start_ms        INTEGER NOT NULL CHECK (start_ms >= 0),
  end_ms          INTEGER NOT NULL CHECK (end_ms >= start_ms),
  text            TEXT NOT NULL DEFAULT '',
  summary         TEXT NOT NULL DEFAULT '',
  tags_json       TEXT NOT NULL DEFAULT '[]',
  search_text     TEXT NOT NULL DEFAULT '',
  model_id        TEXT NOT NULL,
  model_hash      TEXT NOT NULL,
  prompt_version  TEXT NOT NULL,
  confidence_x1000 INTEGER,
  created_at      INTEGER NOT NULL,
  UNIQUE (item_id, file_id, source_kind, start_ms, end_ms, model_hash, prompt_version)
);
CREATE INDEX ix_chunks_item_time ON ai_chunks(item_id, start_ms);
CREATE INDEX ix_chunks_model ON ai_chunks(model_hash);

CREATE VIRTUAL TABLE ai_chunks_fts USING fts5(
  search_text,
  content = 'ai_chunks',
  content_rowid = 'id',
  tokenize = 'unicode61'
);

CREATE TRIGGER ai_chunks_ai AFTER INSERT ON ai_chunks BEGIN
  INSERT INTO ai_chunks_fts(rowid, search_text)
  VALUES (new.id, new.search_text);
END;
CREATE TRIGGER ai_chunks_ad AFTER DELETE ON ai_chunks BEGIN
  INSERT INTO ai_chunks_fts(ai_chunks_fts, rowid, search_text)
  VALUES ('delete', old.id, old.search_text);
END;
CREATE TRIGGER ai_chunks_au AFTER UPDATE ON ai_chunks BEGIN
  INSERT INTO ai_chunks_fts(ai_chunks_fts, rowid, search_text)
  VALUES ('delete', old.id, old.search_text);
  INSERT INTO ai_chunks_fts(rowid, search_text)
  VALUES (new.id, new.search_text);
END;
```

查询示例（把 `:tokens` 替换为同分词器生成的 `tokens1 OR tokens2 ...`，再按 item 去重）：

```sql
SELECT c.id, c.item_id, c.start_ms, c.end_ms, c.source_kind,
       bm25(ai_chunks_fts) AS lexical_score
FROM ai_chunks_fts f
JOIN ai_chunks c ON c.id = f.rowid
WHERE ai_chunks_fts MATCH :tokens
  AND (:item_id IS NULL OR c.item_id = :item_id)
ORDER BY lexical_score ASC
LIMIT 80;
```

`ai_chunks` 与 FTS 都是派生数据，可按 `model_hash/prompt_version` 整批删除与重建。向量不进入该迁移：启用 `vector-index` 时另建 `%LOCALAPPDATA%\Luma\vectors.sqlite`，通过 `VectorIndexPort` 访问，表结构由适配器管理，可整文件删除。

### 6.4 查询、索引与分页

- 媒体库不使用 `OFFSET` 深分页。游标为不透明 base64：`(updated_at DESC, id DESC)`（或 `last_watched_at DESC, id DESC`），SQL 用 `(updated_at, id) < (:cursor_ts, :cursor_id)`，排序键必须有唯一 tie-breaker。
- 列表投影只查列表列；简介、技术 JSON、AI 内容不在列表查询里。海报只返回 `poster_key + dominant_color`，图片由协议按需加载。
- 详情页以 `metadata_rev` 作为缓存版本；Channel/Event 只通知“某个 item 的 rev 变了”，前端按 key 失效，不传输整张表。
- 对常见过滤建立覆盖索引：`(kind, updated_at DESC, id DESC)`、`playback_progress(updated_at DESC)`、`media_files(item_id, missing_since)`。新筛选先 `EXPLAIN QUERY PLAN` 通过再合并。

### 6.5 事务、迁移与备份

1. 迁移前用 `VACUUM INTO 'backup-pre-vN.sqlite'` 生成一致快照（不要直接复制运行中的 `.db` 而忽略 WAL）；检查磁盘余量 ≥ 数据库 2 倍 + 200 MB。
2. 迁移在一个受控进程内执行；SQLite DDL 可事务化的步骤包在事务里，不能事务化的步骤写显式幂等检查。完成后运行 `PRAGMA quick_check`。
3. 失败：关闭连接 → 将失败库改名保留（用于诊断）→ 恢复备份 → 启动恢复提示。不得在主界面显示“成功”后后台迁库。
4. 向前兼容 N−1：删除列/表先 expand → migrate → contract；新列必须有默认或允许空；旧版本通过 schema 版本检查拒绝降级写入。自动更新回滚依赖备份恢复，不假设 SQLite 能向前读未来 schema。
5. 数据保留：删除 item 时级联删除 progress/sessions/AI chunks，files 的 `item_id` 置空；删除 file 后 orphan item 可回收；图片文件按 `image_cache` 引用清理。`app_settings` 与 `http_cache` 可安全重建的键必须有默认值。

### 6.6 备份、恢复与测试夹具

- 设置页提供“导出诊断包”（日志 + schema 版本 + 脱敏设置 + 最近任务），默认不包含媒体文件/字幕/图片。
- 每日首次启动做轻量 `quick_check`；每 7 天做一次离线式备份轮换，保留最近 2 份到 `backups/`，总量上限 1 GB。
- 测试必须包含：空库启动、从每个历史版本迁移、迁移中途断电（用事务回放/故障注入模拟）、只读目录、磁盘满、WAL 未 checkpoint、损坏索引重建、force-kill 后重启。

---

## 7. 安全模型与 IPC 契约

### 7.1 威胁模型

本地方案不等于低风险。主要威胁面如下：

| 资产 | 威胁 | 控制 |
|---|---|---|
| 用户媒体与观看记录 | 恶意文件名/字幕/媒体元数据触发命令注入、路径遍历或解析崩溃 | Rust 解析与边界校验；不经过 shell；mpv 无脚本/无配置；IPC 行长与响应上限；fuzz 文件名与字幕编码 |
| TMDB/应用凭据 | WebView XSS、日志、崩溃包、内存 dump | 凭据只进 Rust 侧 Credential Manager；不写日志/遥测；HTTP trace 脱敏；不把 token 放入 URL |
| 任意文件读取 | 自定义协议或路径参数被构造为 `..`/junction | 协议只接受不透明缓存 key；查表 + canonicalize + 根目录包含校验；拒绝 reparse point |
| 更新供应链 | 更新清单或安装包被替换 | Tauri Updater 强制签名（私钥离线/CI 受控）；HTTPS 端点；发布清单与 SBOM；不关闭校验 |
| WebView 权限面 | 被 XSS 后调用 shell/fs/http | 不安装/不授权 shell/fs/http 插件；CSP 默认 `none`；导航/新窗全拒绝；窗口角色鉴权 |
| 本地越权进程 | 猜测命名管道并注入 mpv/AI Worker | CSPRNG nonce 管道名、每次启动更换、仅当前用户 ACL、Job Object 生命周期；不把 IPC 当认证协议 |
| AI 隐私 | 模型/遥测把帧、字幕或路径上传 | Worker 无网络依赖；默认关闭；输入临时目录按 job 隔离；仅用户显式同意时可下载模型/EP，且上传内容与下载模型分离 |
| 依赖与许可证 | 二进制供应链与 GPL/LGPL/模型许可失配 | 锁文件、`cargo deny`/`cargo audit`、SBOM、NOTICE、来源构建脚本；发布前人工复核许可证 |

安全边界要诚实：Tauri capability 保护的是 WebView 暴露面；它不能修复恶意 Rust 代码、错误 scope 检查或未修补的 WebView 0-day。Rust 命令本身仍必须做参数校验与授权。

### 7.2 Tauri 最小权限配置

主窗口 capability 仅授予绘制与窗口控制所需的 `core` 权限；不授权 `shell:*`、`fs:*`、`http:*`、`assetProtocol`。如果控制层使用独立窗口，则给它的 capability 更小，不允许它调用媒体库导入/删除/设置写入命令。

```json
{
  "$schema": "../gen/schemas/desktop-schema.json",
  "identifier": "main-window",
  "description": "Luma 主窗口：自定义命令 + 最小窗口控制",
  "windows": ["main"],
  "platforms": ["windows"],
  "permissions": [
    "core:window:allow-minimize",
    "core:window:allow-toggle-maximize",
    "core:window:allow-close",
    "core:window:allow-start-dragging"
  ]
}
```

> **事实：** 通过 `invoke_handler` 注册的自定义命令默认对所有已注册窗口可用；`tauri_build::AppManifest::commands(...)` 可以收窄生成的命令清单，但**不能替代**命令内部的应用级鉴权。

因此每个命令入口先做：

1. 取出发起调用的 `WebviewWindow` label/role；
2. 校验角色允许的动作（例如 `overlay` 只能播放/seek/轨道，不能 `source_add` 或 `tmdb_set_token`）；
3. 校验输入 schema 与业务归属（`sessionId` 必须属于当前窗口创建的播放会话）；
4. 再调用 application service。

构建期用 `AppManifest::commands(&[...])` 只暴露编译进产物的白名单命令，并用契约测试防止新增未登记命令。

### 7.3 CSP、导航与自定义协议

生产 CSP 基线：

```text
default-src 'none';
script-src 'self';
style-src 'self' 'unsafe-inline';
img-src 'self' luma-image: http://luma-image.localhost data: blob:;
font-src 'self';
connect-src ipc: http://ipc.localhost;
media-src 'none';
object-src 'none';
frame-src 'none';
base-uri 'none';
form-action 'none';
```

说明：

- `style-src 'unsafe-inline'` 仅为允许 React 内联样式/CSS-inline style 属性；禁止任何内联脚本与 `eval`。构建工具不得注入 remote CDN 资源。
- 首版不使用 `asset:` 协议读取图片；用自定义 `luma-image://` 处理函数。Windows/Android 上 Tauri 会将自定义协议映射为 `http(s)://<scheme>.localhost`，所以同时允许该源并在真实构建里用 CSP 报告核对。
- `navigation` 与 `window.open` 全部由 Rust 拦截；任何外部 `https` 链接只能通过显式 `external_link_open(url)` 命令，经 scheme/host 白名单后交给系统浏览器。
- 前端绝不把外部图片 URL 作为 `<img src>`；全部由 ImageCache 生成 `cache_key`。

自定义图片协议 handler 的顺序固定为：解析 key → 查 `image_cache` → 读取 `relative_path` 相对缓存根拼接 → canonicalize → `starts_with(cache_root)` → 验证普通文件与大小 → 流式返回。错误统一 404，不返回真实路径。

### 7.4 IPC 语义与版本契约

#### Command

- 命名：`domain_verb`（`library_query`、`playback_play`、`scan_start`）。
- 入参 DTO 带 `#[serde(deny_unknown_fields)]`；ID 使用新类型而非裸字符串；时间用整数毫秒，枚举显式 `rename_all = "camelCase"`。
- 返回 `Result<T, AppError>`。`AppError` 是稳定契约：

```rust
#[derive(Debug, Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AppError {
    pub code: ErrorCode,          // 稳定枚举，如 MEDIA_NOT_FOUND
    pub message: String,          // 面向用户的安全消息，不含路径/token/SQL
    pub retryable: bool,
    pub correlation_id: String,   // 仅用于日志关联
    // 可选本地化参数，禁止塞入原始 reqwest/sqlx 错误
}
```

- `specta`/`tauri-specta` 等版本与 Tauri 2 兼容性必须锁定；生成 `bindings.ts` 并纳入仓库。CI 重新生成后 `git diff --exit-code`，防止前后端契约漂移。
- 任何 `RequestId` 幂等键向后端传 `crypto.randomUUID()`；同一用户动作重试复用，不复用它区分不同影片。

#### Channel

- 每个 `playback_play`、`scan_start`、Job 订阅在参数中传入专属 `Channel<T>`；Channel 属于该次调用，不广播给其它窗口。
- Rust 端维护有界 `mpsc`（如容量 64）与合并器；`time-pos` latest-wins，任务进度按 250 ms 节流，终止消息使用独立高优先级路径确保不丢。
- TS 侧 `Channel.onmessage` 按 `sessionId/generation` 或 `jobId` 校验并更新对应外部 store；卸载/切换视图必须调用 unsubscribe/关闭逻辑并忽略迟到消息。
- Channel 关闭/发送失败视为订阅者消失，Rust 停止生产并释放关联内存；不得因此崩溃或误判播放失败。

#### Event

- 只用于低频广播事实：`theme_changed`、`settings_changed`、`update_available`、`item_projection_changed`（带 item id 与 rev，不传大 payload）。
- Event 不保证被订阅者可靠处理，也不提供细粒度 capability 控制；因此禁止把凭据、文件路径、播放位置或下载流放入 Event。
- 前端把 Event 当“缓存失效提示”，不把它当数据库副本。

#### 流式进度的事件形状

```ts
type PlaybackEvent =
  | { type: "snapshot"; sessionId: string; generation: number; state: PlayerSnapshot }
  | { type: "position"; sessionId: string; generation: number; positionMs: number }
  | { type: "tracks"; sessionId: string; generation: number; tracks: TrackInfo[] }
  | { type: "ended"; sessionId: string; generation: number; reason: EndReason };
```

`PlayerSnapshot` 不包含绝对路径、mpv 原始 JSON、token 或未映射错误。

### 7.5 输入校验与边界规则

- 所有来自前端的 ID 必须先验证为数据库存在的记录；禁止接收原始路径作为播放/删除/导入参数（来源选择命令除外，它由 Rust 原生对话框产生路径）。
- URL 校验统一封装：只允许 `https`、默认端口 443、host 在 allowlist；重定向要么禁用，要么手动逐跳验证；响应限制大小与超时；禁止 `file://`、`http://localhost`、`ftp://` 与内网 metadata 地址。
- SQL 全参数化；动态排序只允许映射表（`updated_at_desc → ORDER BY updated_at DESC, id DESC`），不拼接用户字符串。
- 文件系统使用 `PathBuf` 与 Win32 规范路径，不字符串拼接命令；目录遍历始终检查 canonical target 位于登记 source 根内。
- 日志脱敏器在写入前处理 `Authorization`、`Bearer`、`api_key`、Cookie 与查询参数；禁止打印完整 TMDB 响应体。

### 7.6 凭据、日志与诊断

- TMDB token 从 Credential Manager 读取后只存于 `SecretString`（不实现 `Debug/Display`），内存生命周期尽可能短；请求完成即释放。
- 默认日志：`%LOCALAPPDATA%\Luma\logs\luma.YYYYMMDD.log`，滚动保留 7 天或 50 MB。字段包含 `correlation_id`、`session_id`、`job_id`，不包含片名/路径/token。
- 崩溃转储只落在本地；上传需要用户每次确认或在设置中显式开启，并展示将上传的字段。遥测默认关闭，开启后可随时关闭并清除标识。
- 更新器与下载器共用同一 URL 校验/超时策略；更新 URL 只能来自编译期配置的 HTTPS 通道，不允许前端传 endpoint。

### 7.7 发布前安全验收

- CSP 回归：构造含 `<script>` 的 TMDB 字段、字幕、文件名，页面不执行、不发出未授权网络请求（用代理/网络日志验证）。
- Capability 审计：打包产物中不含 shell/fs/http 插件权限；从 DevTools 注入调用报错。
- 路径穿越测试集：`..%2f`、UNC、长路径、junction、多盘符、Unicode 同形字符、保留设备名（`CON`, `NUL`）。
- 密钥扫描：仓库、构建日志、产物、日志、崩溃包中均无真实 token。
- 更新验签失败测试：改清单、换包、断网、时钟偏移；必须拒绝且保留当前版本可用。

---

## 8. AI 富化与本地检索

### 8.1 目标、边界与降级承诺

AI Lab 的 1.0 目标是：**在不影响播放的前提下，提供可解释的本地字幕检索、可选场景摘要与语义增强**。它不是产品启动门槛。

硬约束：

- 用户未显式开启时，不下载模型、不运行推理、不写 AI 表。
- 任何 AI 结果都能定位到 `item_id + start_ms + end_ms + source_kind + model_hash + prompt_version`，可删除、可重建。
- 模型产物永不覆盖 TMDB 或用户资料；删除 AI 表/向量库后核心库仍完整。
- 搜索无向量索引时仍返回 FTS5 结果；无 FTS 命中时正确显示空态，不让模型“凭空回忆”。

### 8.2 `AiRuntimePort` 与独立 Worker

> **事实：** Windows ML 是 Windows 支持并维护的 ONNX Runtime 发行形态，提供 CPU/GPU/NPU EP 管理与动态获取；官方 Getting Started 的一等语言路径是 C#、C++/WinRT、C/C++、Python，没有 Rust 一等绑定。  
> **事实：** 硬件优化 EP 的自主动态下载面向 Windows 11 24H2（build 26100）+ 且取决于设备/驱动；CPU 与 GPU（经 DirectML）的基础能力覆盖范围更广。DirectML EP 处于 sustained engineering，新模型/能力优先转向 Windows ML。

因此：

- 领域与编排层只认识 `AiRuntimePort`，不依赖 `ort`、`DirectML` 或 Windows ML 类型。
- 目标实现是随包的 native Worker：**首选 C# / .NET 8 self-contained**（开发效率、JSON 互操作、Windows ML 包支持成熟），**备选 C++20**（体积更小、部署更复杂）。W9 前根据包体、启动时间与许可证完成一次 ADR 复核。
- Worker 独立进程、独立 Job Object、`BelowNormal` 优先级、内存上限与崩溃隔离；Worker 死亡只影响 AI 队列。
- 向量检索是单独的 `VectorIndexPort`；`sqlite-vec` 适配器默认关闭，数据存 `vectors.sqlite`，模型升级或 pre-v1 格式变化时整库重建。

端口建议：

```rust
#[async_trait]
pub trait AiRuntimePort: Send + Sync {
    async fn capabilities(&self) -> Result<RuntimeCaps, AiError>;
    async fn load(&self, model: ModelHandle, cancel: CancellationToken) -> Result<(), AiError>;
    async fn run(&self, req: InferenceRequest, progress: ProgressSink) -> Result<InferenceOutput, AiError>;
    async fn cancel(&self, task_id: TaskId) -> Result<(), AiError>;
    async fn unload(&self, model: ModelId) -> Result<(), AiError>;
}
```

### 8.3 Worker 协议与生命周期

1. Rust 为每次 Worker 启动生成随机管道 `\\.\pipe\luma-ai-<nonce>` 与 256-bit 会话 token，通过环境变量/命令行仅传管道名，不传媒体内容。
2. Worker 进程启动后向管道发 `hello { protocolVersion, nonce, runtimeVersion }`；Rust 校验 nonce 与 peer PID（命名管道客户端 PID 查询）后进入协议。不匹配即终止。
3. 帧格式：4 字节大端长度 + UTF-8 JSON；单帧上限 1 MiB；二进制/大张量通过任务临时目录文件传递，禁止 base64 塞 JSON。
4. 请求类型：`capabilities`、`loadModel`、`run`、`cancel`、`unload`、`shutdown`。每个请求有 `requestId`；响应按 ID 关联，带稳定错误码。
5. 心跳每 5 s；连续 3 次无响应或 `run` 超过单任务硬超时，终止 Job Object 并把任务记为可重试失败。
6. 模型加载前 Rust 验证 manifest（路径位于 `models/<id>/<hash>/`、文件大小与 SHA-256、许可证标识、格式版本）；Worker 再验一次哈希，防 TOCTOU。
7. 空闲 5 分钟卸载模型并退出 Worker；下载模型与 EP 是独立、显式同意的 job，不随普通推理偷偷发生。

模型清单示例：

```json
{
  "schemaVersion": 1,
  "id": "subtitle-embed-multilingual-small",
  "task": "text_embedding",
  "runtime": "windows-ml-onnx",
  "files": [
    {"path": "model.onnx", "bytes": 123456789, "sha256": "<hex>"},
    {"path": "tokenizer.json", "bytes": 234567, "sha256": "<hex>"}
  ],
  "inputSpec": {"maxTokens": 512, "shape": ["batch", "tokens"]},
  "embeddingDim": 384,
  "normalizeEmbeddings": true,
  "licenseId": "review-before-ship",
  "minMemoryMb": 1200
}
```

示例只定义清单结构，不锁定具体第三方模型。候选模型在进入安装包前必须完成：ONNX 导出可复现、CPU 结果与 PyTorch/原实现误差验收、中文效果评测、许可证与再分发条款复核、SHA-256 入库。

### 8.4 处理流水线

```text
L1 就绪（file + item）
   │
   ├─(A) 字幕路径：ffprobe 查内封字幕 → 提取文本 → 编码/BOM 清洗
   │                 └─ 无字幕且用户启用 ASR → 抽 16 kHz 单声道音频 → ASR（实验）
   ├─(B) 章节/场景：ffmpeg 低优先级抽帧（首版 1 帧 / 15 s，限并发）→ VLM 描述（仅硬件预算允许）
   │
   └─ 统一 Chunk：字幕 cue 合并为 8–20 s / 约 160–400 字；场景 30–90 s；保留 start/end 与来源
          │
          ├─ Rust 生成 search_text（CJK 双字 + ASCII 词元）→ ai_chunks + FTS5
          └─ 可选：文本 embedding → vectors.sqlite（带 model_hash）
```

首版范围收敛：

- **必做**：字幕提取/清洗/分段、FTS5 检索、时间戳引用 UI、任务策略与可重建。
- **可选**：场景关键帧描述、章节标题、文本 embedding 召回。
- **实验**：ASR（仅在无字幕时）、视觉语义、VLM 问答、自动剧情摘要。实验特性失败不得阻塞 1.0。

内容处理中的具体防呆：

- 字幕 cue 超过上限时按句读拆，但 `start_ms/end_ms` 保持覆盖；跨 cue 合并保留首尾并设置 1 个 cue 的上下文重叠，结果去重按 `(item, start, source_kind)`。
- 场景抽帧写入 `%LOCALAPPDATA%\Luma\ai-tmp\<job_id>\`，任务结束/启动清理；文件名由任务生成，不使用媒体原名。
- Worker 不直接读取媒体库 DB；它只接收 manifest 与临时文件路径，路径校验位于 Rust。
- Prompt/模型输出作为不可信文本入 SQLite 时参数化；摘要不能包含“可执行命令/链接”；UI 纯文本渲染。

### 8.5 混合检索与可解释排序

1. **结构化过滤先于召回**：`kind`、年份、类型、季/集、是否已看、来源只作为参数化 WHERE 或候选集，不让向量模型猜。
2. **词法路（必选）**：用同一 `tokenize_query` 生成 `search_text` 词元；`ai_chunks_fts MATCH` 取 top 80，按 item 去重保留最佳片段时间。单字查询降级为限定范围的 `LIKE`。
3. **语义路（可选）**：查询文本 embedding → `VectorIndexPort` 取 top 80；索引不可用即返回空路，不报错。
4. **RRF 融合**：`score = w_lex * 1/(60 + rank_lex) + w_sem * 1/(60 + rank_sem)`，基线权重 0.55/0.45，只有一路存在时归一化到单路；它不是概率，UI 展示“匹配度”时明确标注为排序信号而非置信度。
5. **去重与分页**：同一 item 最多保留 2 个高分散片段时间；游标包含 `query_hash + sort_score + chunk_id`，模型版本变更使游标失效并从头查询。
6. **时间引用**：每条结果至少展示 `source_kind + start_ms–end_ms + 命中原文/摘要`；点击“播放片段”转成 `playback_play(file_id, seek_to=start-2s)`，绝不使用模型生成的时间。

体验目标：

- FTS 首屏可用结果 P95 ≤ 350 ms（本地热索引）；
- 若启用语义增强，先渲染词法结果并标注“语义重排中”，增强结果 P95 ≤ 1.5 s，更新位置不造成卡片跳动；
- 结果引用可回溯率 100%（抽查每条引用都对应实际 chunk）；空结果给出放宽筛选建议，不伪造结果。

### 8.6 调度策略与播放保护

`PolicyGate` 输入：当前播放状态（playing/fullscreen）、用户 AI 开关、电源（AC/battery）、空闲时长、内存余量、Worker 健康状态。规则：

```text
PAUSE  当：用户暂停 AI / 正在播放（默认） / 全屏 / 电池且非充电
DEFER  当：内存不足 30% / 温度或磁盘余量不足 / 连续失败触发熔断
RUN    其他情况；AI 并发上限 = 1；每处理 1 个 chunk 检查一次取消/暂停
```

即使产品后续允许“播放时后台 AI”，也必须用默认关闭的 Feature Flag 与 A/B 数据证明无统计显著丢帧；1.0 不冒这个险。暂停在 2 s 内停止取新 chunk，正在进行的单次推理在安全点/硬超时处取消。重启从 `ai_runs` 的 last completed chunk/next_start_ms 续跑。

### 8.7 失败分类、熔断与隐私

| 错误 | 处理 |
|---|---|
| `RUNTIME_UNAVAILABLE` | 标记能力不可用，不反复拉起；UI 显示“此设备暂不可用” |
| `EP_UNAVAILABLE` / `EP_DOWNLOAD_FAILED` | 降级到已安装基础 EP 或 CPU；记录一次，不循环下载 |
| `MODEL_HASH_MISMATCH` | 拒绝加载，隔离目录，提示模型损坏/重新获取 |
| `MODEL_LICENSE_REJECTED` | 不进入任务队列；质量门禁即拦截 |
| `OUT_OF_MEMORY` | 降 batch/分辨率；仍失败则停用该类模型 10 分钟 |
| `INFERENCE_TIMEOUT` | 取消、记一次失败；3 次在 10 分钟内熔断 10 分钟 |
| `OUTPUT_MALFORMED` | 丢弃本次 chunk，不写部分结果；重试≤1；持续失败提示 |

隐私默认值：不上传字幕、帧、向量或查询；嵌入向量只在本地库。Windows ML 的 EP 动态获取可能由 Windows/Windows Update 下载运行时组件，这与上传用户内容无关；设置页仍需向用户说明“下载加速组件”与“是否启用 AI”分别控制。

### 8.8 AI Lab 验收

- 关闭 AI / 无 Worker / Worker 被强杀：播放与媒体库无异常、无延迟退化。
- 删除 `ai_chunks`、`vectors.sqlite`、模型目录后，应用可重新启动并重建，不触碰 TMDB 字段和进度。
- 10,000 条中文/英文字幕片段：FTS 查询结果时间点正确，CJK 双字查询召回达到约定 golden set；混合路关闭/开启结果可解释。
- 全屏播放 1 小时且 AI 队列不为空：丢帧率与 AI 关闭组无统计显著差异（G5）。
- 模型许可与哈希清单 100% 对应；无网络请求携带媒体内容（用代理/网络监控验证）。

---

## 9. 界面系统与交互规范

### 9.1 设计立场：内容的舞台，不是仪表盘

界面目标不是“看起来很酷”，而是降低三个时刻的认知负担：

1. **挑一部**：媒体库里快速感到“有什么、看到哪、值不值得看”；
2. **看下去**：控制出现得及时、退得干净，字幕/音轨/章节一步可达；
3. **找回来**：记得一句台词或一个画面时，结果能解释并跳回原片。

视觉方向为 **Cinematic Editorial / 静默科技**：深色主画布承托内容，暖白纸面用于阅读与契约，暖橙只表示主要动作/高风险提醒，海玻璃绿表示稳定/在线，黄铜色表示外部数据/待处理。不要用霓虹紫、玻璃拟态堆叠或无意义发光边框。

### 9.2 设计令牌

| Token | 值 | 用途 |
|---|---|---|
| `--ink` | `#0B0D0F` | 应用主画布、播放器留白 |
| `--ivory` | `#F3EEE4` | 文档/阅读纸面、浅底主文字 |
| `--ember` | `#FF7247` | 主播放/选中/风险焦点；深色文字只用于其上 |
| `--sea-glass` | `#7EC9BD` | 在线、稳定、索引可用状态 |
| `--brass` | `#D8B477` | 外部来源/待确认提醒 |
| `--text` | `#F5F0E7` | 深底正文（不低于 AA） |
| `--muted-dark` | `#6D6B66` | 浅底次要说明（需按 4.5:1 复核） |

字体：

- 片名/叙事标题：`Noto Serif SC` / `Source Han Serif SC`（随包时用 OFL 许可与 WOFF2 子集；不随包则保留系统中文字体回退）。
- 界面与正文：`Noto Sans SC` / `Microsoft YaHei UI`。
- 时间码/遥测/代码：`Bahnschrift` / `Cascadia Code`（`font-variant-numeric: tabular-nums`）。

字号与节奏：页面大标题用 `clamp(38px, 4.2–5.2vw, 62–76px)` 的 fluid 尺度；应用正文 14–16 px；辅助说明最小 12 px；时间码等宽。段落行高 1.7–1.9，标题行高 1.08–1.14。所有卡片使用 8 px 间隔的 2 倍体系（12/16/24/32/48）。

### 9.3 应用信息架构

```text
主窗口
├─ 顶栏：Logo / 视图切换（媒体库 · 播放器 · AI 搜索）/ 搜索 / 本地模式 / 通知 / 窗口控制
├─ 侧栏：全部媒体、电影、剧集；AI 语义搜索（LAB）、任务中心；媒体来源、设置
├─ 媒体库：问候与扫描入口 → 精选主视觉 → 继续观看 → 全部媒体
├─ 详情：作品信息、季集列表、多版本文件、匹配状态；未匹配时显示文件名与手动匹配
├─ 任务中心：扫描 / 匹配 / 图片 / AI 四类，状态、原因、取消/重试
└─ 设置：播放（设备/字幕/倍速）、元数据（TMDB 凭据/语言）、AI 与隐私、更新

播放视图
├─ 视频表面（由 PlayerPort/表面方案实现，不是 React <video>）
├─ 顶栏（返回、片名/季集、智能章节、播放链路）
├─ 底部控制（时间轴章节点、播放、±10s、音量、字幕、音轨、倍速、全屏）
└─ 抽屉：章节（AI 标签与模型版本）/ 播放链路（只读诊断，不是日常主界面）
```

**不把内部概念当用户任务。** 任务中心默认只显示“媒体同步正常/有 2 项等待网络”；“generation、job_id、lease、StateReducer”只在播放链路诊断抽屉或开发者模式出现。

### 9.4 播放器控制层规范

- **自动隐藏**：仅在 `playing && pointer not over controls && no drawer open && focus not in controls` 时，2.5 s 后 200 ms 淡出；用户移动鼠标/按任意键立即显示并重置计时。暂停、缓冲、首帧前、拖动、菜单/抽屉打开时永不隐藏。
- **命中区**：所有图标按钮的可点击区域至少 44×44 px（视觉图标可 18–20 px）；进度条命中高度至少 28 px，支持点击、拖动与键盘微调。
- **进度条**：显示已播/缓冲/总时长；章节 marks 根据 `chapter-list` 绘制，拖动时用 `aria-valuetext` 报已格式化时间，松开后才发 seek（或节流 100 ms 发预览/最终 seek）。
- **字幕**：播放期间字幕由 mpv 渲染进视频表面，避免控制窗叠加延迟；控制窗设置底部安全区，不遮字幕。关闭字幕时按钮保持可用且状态明确。
- **全屏**：进入全屏后隐藏非视频 chrome；`Esc` 退出全屏但不退出播放；锁屏/睡眠唤醒后由 Rust 重新同步窗口/表面位置。
- **快捷键冲突**：输入框聚焦（搜索、匹配）时不截获 Space/方向键；中文输入法组合态 `isComposing` 时不触发 Enter 搜索。
- **屏幕阅读器**：不要每 250 ms 广播时间；只在播放/暂停、seek 完成、轨道、字幕、错误时通过 polite live region 宣告。时间滑杆提供 `aria-label="播放进度"` 与 `aria-valuetext`。

### 9.5 关键页面与状态

**媒体库**

- 首屏：问候、扫描按钮、一个主视觉（可略）、继续观看、全部媒体。没有封面时用主色块 + 低清模糊图，不用纯黑空洞；布局尺寸固定，加载结束不跳动。
- 卡片：封面 2:3 或 16:9 统一比例；标题单行省略 + 次行年份/类型；进度条在封面底部，命中卡片的按钮层覆盖整张封面且 `aria-label="播放 {title}"`。
- 空态：区分“还没添加来源”“扫描中”“没有匹配筛选”“来源离线”四种，每种给一个主要下一步。未匹配文件仍出现在“全部媒体”，带明确标签与手动匹配入口。
- 滚动：详情返回保留滚动位置与筛选；扫描完成时使用局部刷新或“有新内容，点击更新”，不让正在浏览的列表突然重排。

**详情与手动匹配**

- 匹配状态永远可见：自动（绿色点）/人工（图标）/待确认（黄铜）/未匹配（中性）。修改匹配前预览将改变的范围（作品元数据、海报、剧集），并明确“不会移动文件、不会删除观看进度”。
- 多版本文件列在同一 item 下，标明路径末两级、大小、分辨率/编码（来自异步 ffprobe）；离线副本标灰但保留。

**AI 搜索**

- 输入框支持中文 IME；示例 chips 只是降低空白焦虑，点击即执行；结果先展示结构化的 FTS 命中，语义增强到达后局部重排并保持卡片 key 稳定。
- 每张结果卡由“封面、片名/年份/时长、可读命中理由、来源标签、时间码、播放片段”组成；分数条标注 BM25/语义，不显示伪概率。无结果时建议移除年份/季集等过滤，不展示“猜你喜欢”的假结果。
- 索引状态卡展示完成率与“仅在空闲时运行，可随时暂停”，不展示技术性的 embedding 维度/队列长度。

### 9.6 坏状态设计清单

| 状态 | 界面必须表达 | 主要动作 |
|---|---|---|
| 首次加载 | 骨架屏与真实布局同尺寸；不是全屏 spinner | 无（<300 ms 不显示） |
| 首帧慢 | 封面/主色 + “正在打开” + 3 s 后取消 | 取消 / 查看诊断 |
| TMDB 离线 | 页头小横幅与重试时间；本地库可浏览可播放 | 稍后重试 / 继续本地使用 |
| 未匹配 | 文件名占位 + 状态 badge；不伪装成正式片名 | 搜索匹配 / 保持未匹配 |
| 图片失败 | 主色 + 首字/类型图标；不出现破图 icon | 重试 / 刷新元数据 |
| 来源离线 | 保留历史卡片，标“外置盘离线”；不把进度清空 | 重新连接 / 更换来源 |
| mpv 崩溃 | 保留会话/最后位置，说明已自动恢复几次 | 从断点重试 / 返回媒体库 |
| DB 只读/恢复 | 清晰说明当前处于只读模式与备份位置 | 重试恢复 / 打开备份目录 |
| AI 暂停/不可用 | 不显示空壳摘要；在入口处标注“实验已暂停” | 启用 / 查看原因 |
| 更新验签失败 | 不能静默忽略；显示当前版本仍可用 | 重试下载 / 打开日志 |

### 9.7 响应式与可访问性

- 窗口最小 960×600；在 1024/125% 缩放下不出现横向滚动。Web 蓝图站点的 390 px 移动端验收不等同于桌面应用支持手机，它验证信息层级与样机在窄容器中仍可理解。
- 断点用于重排而非隐藏关键功能：1180（收起站点头部导航）、1100（架构详情改单列）、980（章节头单列）、760/480（样机侧栏变抽屉、节点单列）。任何 grid/Flex 子项使用 `minmax(0, 1fr)` 与 `min-width: 0`，防止长代码/ID 撑破容器。
- 对比度：正文 ≥ 4.5:1，非文本控件/焦点 ≥ 3:1；橙色填充按钮使用深色文字（`#0B0D0F`），不把白字直接放橙底。
- 焦点：`focus-visible` 2 px 橙色环 + 3 px offset；模态/抽屉打开时焦点圈定，关闭后归还触发按钮。
- 动效：悬停 160 ms ease-out、面板 280 ms `cubic-bezier(.2,.8,.2,1)`；`prefers-reduced-motion: reduce` 时全部降为 0 ms。播放期间禁止大范围 blur、背景滤镜与布局动画。
- 语言：中文为主，英文副标题仅装饰；数字/时间码用等宽；日期与时长本地化；不在正文用纯大写英文句子表达关键状态。

### 9.8 蓝图站点与真实应用的边界

`Luma-2.0-交互蓝图.html` 是**原创交互式方案与高保真 UI 样机**：内置虚构片名、海报（纯 SVG/CSS）、字幕、索引数量与遥测，用来验证信息架构、视觉语言、状态与交互路径；它没有真实视频解码、数据库、TMDB 请求或 Tauri 命令。

真实实现必须保持同样的信息层级，但把模拟数据替换为：

- 媒体库查询来自 `library_query`；
- 播放来自 `playback_play` + 会话 `Channel`；
- 任务来自持久化 `jobs` 投影；
- 图片来自 `luma-image://` 受限缓存；
- 搜索来自 `search_hybrid`（FTS5 必选、向量可选）。

原型到产品时不得把样机里的 `setInterval` 计时、固定评分、`searchBuckets` 或本地 React 状态带入生产。

---

## 10. 代码组织与工程结构

### 10.1 仓库布局

建议一个 Cargo workspace + 一个 Web 前端包 + 一个可选 .NET Worker。模块化单体，不按“每张表一个 crate”过度拆分，也不把所有逻辑塞进 `src-tauri/src/lib.rs`。

```text
luma/
├─ apps/desktop-web/                 # React 19 + Vite + TypeScript
│  ├─ src/app/                       # providers, router, shell
│  ├─ src/features/library|player|search|tasks|settings/
│  ├─ src/shared/                    # ui primitives, store adapters, formatters
│  ├─ src/bindings.ts                # 由 Rust 契约生成，禁止手改
│  └─ tests/                         # Vitest + Testing Library
├─ src-tauri/
│  ├─ src/main.rs|lib.rs             # 组合根、插件、命令注册、窗口生命周期
│  ├─ src/commands/                  # 薄适配：校验 → use case → DTO
│  ├─ capabilities/main-window.json
│  ├─ binaries/                      # mpv-<triple>.exe, ffprobe-<triple>.exe（构建产物不入源码）
│  ├─ tauri.conf.json
│  └─ build.rs                       # AppManifest commands、Windows manifest
├─ crates/
│  ├─ luma-domain/                   # 纯领域：实体、值对象、解析/评分、状态机
│  ├─ luma-application/              # 用例、端口 trait、事务编排、PolicyGate
│  ├─ luma-adapters/                 # sqlite、filesystem、tmdb、mpv、worker、cache
│  └─ luma-ipc/                      # DTO、AppError、Type 导出（或并入 src-tauri）
├─ workers/luma-ai-worker/           # C# .NET 8 目标实现（C++20 备选）
├─ migrations/                       # sqlx migrations，单向递增
├─ fixtures/
│  ├─ filenames/                     # 300+ 条黄金文件名与期望
│  ├─ media/                         # 生成脚本，不提交大视频
│  └─ tmdb/                          # 脱敏脱网的响应样本
├─ tools/
│  ├─ build-mpv.ps1                  # 固定 commit、选项、哈希
│  ├─ notice/                        # 许可证汇总与 NOTICE 模板
│  └─ bench/                         # PresentMon/查询/冷启动脚本
├─ docs/
│  ├─ adr/                           # ADR-001..；G0 Spike 报告
│  ├─ benchmarks.md                  # 基准机、样本、结果
│  └─ threat-model.md
└─ outputs/                          # 方案文档与蓝图交付物（不参与运行时）
```

如果团队只有 1–2 名 Rust，可先把 `luma-ipc` 并入 `src-tauri`，但 `domain` 与 `application` 的依赖边界不能取消。单个文件以 200–400 行为主，超过 800 行必须拆分（生成代码/迁移除外）。

### 10.2 端口与适配器

关键端口：

```rust
pub trait MediaRepository: Send + Sync { /* 查询投影、短事务命令 */ }
pub trait FileRepository: Send + Sync { /* file upsert、解析结果、移动绑定 */ }
pub trait JobRepository: Send + Sync { /* enqueue/claim/renew/complete/fail */ }
pub trait OutboxRepository: Send + Sync { /* 同事务写入、relay 领取 */ }
pub trait MetadataPort: Send + Sync { /* TMDB search/details，不暴露 reqwest */ }
pub trait ImagePort: Send + Sync { /* get_or_fetch(key) -> ready|pending */ }
pub trait PlayerPort: Send + Sync { /* load/command/snapshot/shutdown */ }
pub trait AiRuntimePort: Send + Sync { /* capabilities/load/run/cancel */ }
pub trait VectorIndexPort: Send + Sync { /* upsert/delete/query_by_model */ }
pub trait CredentialStore: Send + Sync { /* get/set/delete Secret */ }
```

示例：`TmdbAdapter` 实现 `MetadataPort`，返回领域 DTO；`TmdbError` 在适配器内映射成 `MetadataError::{Unauthorized, NotFound, RateLimited{retry_at}, Unavailable}`，上层不解析 HTTP 状态文本。`MpvAdapter` 实现 `PlayerPort`，把 mpv JSON 事件映射成 `PlayerSignal`，上层不接触管道。

### 10.3 Tauri 命令面（1.0 建议清单）

| 命令 | 返回 | 说明 |
|---|---|---|
| `app_snapshot` | `AppSnapshot` | schema 能力、来源、任务摘要、设置只读视图、功能开关 |
| `library_query` | `Page<MediaCard>` | 游标、筛选、排序白名单 |
| `media_detail` | `MediaDetail` | 含季集、文件副本、匹配状态、AI 完成度 |
| `source_add` / `source_remove` | `SourceSummary` | 原生目录选择仅在 Rust；移除不删文件 |
| `scan_start` / `scan_cancel` | `JobReceipt` | 幂等 `requestId` + `Channel<JobProgress>` |
| `job_list` / `job_retry` / `job_cancel` | `Page<JobSummary>` / 回执 | 只对可操作状态生效 |
| `playback_play` | `PlaybackReceipt` | `file_id + requestId + Channel<PlaybackEvent>` |
| `playback_command` | `CommandReceipt` | pause/seek/speed/track/volume 等枚举，不含任意 mpv 参数 |
| `playback_stop` | `()` | 显式结束并落最终进度 |
| `match_candidates` / `match_confirm` / `match_clear` | 结果/回执 | 手动匹配；确认前 dry-run 影响 |
| `tmdb_set_token` / `tmdb_clear_token` / `tmdb_test` | 状态 | token 不出 Rust 返回体 |
| `ai_set_policy` / `ai_enqueue` / `ai_search` / `ai_delete` | 回执/页面 | PolicyGate 检查；删除派生数据 |
| `image_get`？ | 否 | 图片走自定义协议，不走 IPC 返回大字节 |
| `external_link_open` | 回执 | 白名单外链交给系统浏览器 |

不为每个字段建一条命令；按用例聚合。命令实现保持薄，禁止在命令里直接写 SQL 或拼 mpv 参数。

### 10.4 前端状态分区

| 状态 | 位置 | 说明 |
|---|---|---|
| 媒体库/详情/任务列表 | TanStack Query | 后端为源；按 `queryKey + metadataRev` 失效；游标仅追加 |
| 播放热状态 | 独立外部 store（`useSyncExternalStore`） | 由 `PlaybackChannel` 写入；不放进全局 Query 缓存，不持久化 |
| 播放器 UI 偏好 | 组件/Zustand | 音量、字幕开关、面板开合；音量最终写回设置命令 |
| 表单/搜索输入 | 局部 state | IME、防抖、游标；不跨页面共享草稿（除非显式恢复） |
| 功能开关 | 启动读取的只读配置 | 后端拥有；前端只渲染是否可用 |

乐观更新只用于纯 UI 偏好（如静音按钮即时反馈），不用于身份绑定、文件删除、任务完成等事实。失败回滚必须用 Rust 返回的权威快照。

### 10.5 编码与配置规范

- Rust：`cargo fmt`、`clippy -D warnings`；错误用 `thiserror`，命令边界转 `AppError`；禁止 `unwrap/expect` 出现在网络、进程、迁移、用户输入路径（测试与启动常量除外）。
- TypeScript：strict；禁止 `any` 跨越 bindings；所有可空后端字段显式处理；图标用统一图标库，不自绘混杂的 SVG 图标。
- CSS：设计令牌集中在 `tokens.css`；BEM 风格的语义 class 或 CSS Modules 均可，但禁止随机魔法色值扩散；动效统一变量。
- 功能开关：`spike.player_surface`、`ingest.persistent_jobs`、`scrape.tmdb_enabled`、`playback.overlay_v2`、`release.auto_update`、`lab.ai_enrichment`、`vector-index`（内部）。开关默认值随发布渠道不同，但**关闭必须走真实降级路径**，不能只隐藏按钮。
- 日志：`tracing` 结构化字段；使用 `correlation_id` 串起 command → job → outbox → UI 状态。

### 10.6 本地开发配置

```powershell
# 概念性命令，版本在生成仓库时锁定
cargo install tauri-cli --version "<pinned>"
npm ci
cargo run -p luma-desktop -- --profile dev

# 生成绑定并检查漂移
cargo run -p luma-ipc --bin export-bindings
git diff --exit-code apps/desktop-web/src/bindings.ts

# 测试分层
cargo test -p luma-domain -p luma-application
cargo test -p luma-adapters --test sqlite_integration
npm run test:unit -- --run
```

本地开发不依赖真实 TMDB token：`fixtures/tmdb` 与本地 mock server 覆盖正常、304、429、401、超时与超大响应。真实凭据只由开发者在本机 Credential Manager 设置，不写入 `.env` 或仓库。

---

## 11. 质量保证与验收矩阵

### 11.1 测试分层

| 层级 | 对象 | 工具与样本 | 必须覆盖 |
|---|---|---|---|
| 单元 | 文件名解析、匹配评分、CJK 分词、RRF、状态机、PolicyGate、URL 校验 | Rust `cargo test`、`proptest` | 无 I/O；属性测试保证任意 Unicode 文件名不 panic；阈值边界有固定样例 |
| 组件 | SQLite 迁移/查询/事务、Outbox 幂等、任务租约、图片 LRU、缓存签名 | 临时目录真实 SQLite；`httpmock` 模拟 TMDB | 迁移版本链、`EXPLAIN QUERY PLAN`、重复事件、租约过期、WAL/只读/磁盘满 |
| 契约 | `bindings.ts` 与 Rust DTO、AI Worker JSON-RPC、mpv JSON IPC 映射 | `specta` 快照、Worker mock、录制的合法/畸形 mpv 消息 | 字段重命名、未知字段拒绝、稳定错误码、帧长上限、超时 |
| 集成（Windows） | 真实 `mpv.exe`、Job Object、命名管道、ffprobe、目录扫描 | 生成测试视频（FFmpeg lavfi/合成音轨）、临时目录 | 启动/播放/暂停/seek/轨道/结束、强杀回收、路径/编码、A/B 表面 smoke |
| E2E | 核心用户流程 | `tauri-driver` + WebDriver（Windows WebView2）或等价 Playwright 适配 | 首次引导 → 扫描 → 未匹配 → 手动匹配 → 播放 → 续播 → 搜索引用 → 重启恢复 |
| 诊断/浸泡 | 稳定性与退化 | 8 h 循环、1,000 随机操作、故障注入脚本、PresentMon | 崩溃、句柄/内存增长、丢帧、DB 锁、更新验签失败、迁移恢复 |

测试视频不入库：CI 用脚本生成 30 s、2 分钟、1 小时低码率变体，另保留 3 个公开许可的真实编码样本做手工兼容回归。不要用受版权保护的电影做仓库夹具。

### 11.2 性能基准方法

**环境记录**：CPU/GPU/内存/SSD 型号、Windows build、驱动、WebView2、mpv 构建、电源模式（插电/高性能）、Defender 扫描状态。每次报告写明样本量与波动。

**冷启动**：

- 测量点：`luma.exe` 进程创建 → `library_query` 返回 → 首个非占位卡片可响应点击。
- 预热条件：WebView2 系统组件已安装，10k 库、迁移已完成；同时报告“系统重启后首次启动”与“普通冷进程”两组，不混在一起。

**TTFF**：

- 内部信号：`playback_play` 被 Rust 接收（t0）→ mpv `vo-configured` 为真且首个有效 `time-pos` 推进（t1）；
- 独立校验：使用 PresentMon 记录 `mpv.exe` 首次 Present，对 20 个样本做偏差检查；报告中位数、P95、最差值与失败样本。
- 变体：H.264 1080p SDR（基线）、HEVC 10-bit 4K、HDR、外挂 ASS、无硬解回退。

**查询**：

- 固定 10k items / 20k files / 50k progress 行；游标翻 20 页；统计 SQL 执行 + 序列化，不含网络/图片；检查查询计划使用预期索引且无全表排序。

**进度一致性**：

- 每 60 s 采样比较 `playback_progress.position_ms` 与 Rust 侧最后稳定 checkpoint；在 pause、seek、stop、force-kill 后立刻检查，验证差值 ≤ 2 s 且恢复位置单调合理。

### 11.3 匹配评测集

黄金集至少 300 条，均衡覆盖：

- 中文简体/繁体/英文片名与中英混排；
- 电影、剧集、动画、纪录片、特别篇（Season 0）；
- `S01E01`、`1x02`、`第 3 季 第 4 集`、绝对集号、双集（E01-E02）、多版本（导演剪辑/加长）；
- 陷阱：年份当集号、分辨率当标题、纯数字副标题、发布组包含 SxxExx 字样、同名不同年份、重制版。

评测输出四类混淆矩阵，并人工复核所有“自动绑定但错误”的样本。发布门槛：Top-1 ≥ 90%、Top-3 ≥ 97%、错误自动绑定 < 0.5%。阈值调参必须同时报告自动绑定覆盖率，不能用极低覆盖率“刷准确率”。

### 11.4 故障注入与浸泡

故障注入器由 Rust 测试工具实现，不进入生产命令面：

- 在随机时刻 `TerminateProcess(mpv)`、冻结管道 2–10 s、写入截断 JSON、返回慢响应；
- 模拟 TMDB：429 + `Retry-After`、连续 5xx、超时、断网、断网恢复、304、非法 HTML/JSON、超大响应；
- 模拟磁盘：临时目录不可写、剩余空间为 0、DB 只读、删除 WAL 文件后的恢复；
- 模拟 AI Worker：启动失败、加载 OOM、挂起、输出畸形、取消后仍发结果；
- 随机动作：切换视图、播放/暂停、seek、切换字幕/音轨、扫描、删除来源、重启应用、强杀进程。

通过标准：

- 无 SQLite 逻辑损坏（`PRAGMA integrity_check` 通过且业务不变量成立）；
- 无重复播放会话/重复 job 副作用（以幂等键与计数验证）；
- 无未处理 panic 导致应用退出；
- 任务停止后 2 s 内不再产生新的外网请求（取消/暂停的可观测性）；
- 8 h 后私有字节/句柄数相对基线无持续线性增长（以 2 h 基线 ±20% 为经验阈值）。

### 11.5 安全与隐私验收

- `cargo audit` / `cargo deny`、`npm audit`（或等价）无未接受的 critical/high；依赖锁定与许可证清单生成；
- 恶意输入 fuzz：文件名、字幕、TMDB JSON、mpv 响应；运行 ≥ 10 分钟无 panic；
- 自定义协议路径穿越与 junction 测试全部返回拒绝；
- CSP/capability 检查在打包产物执行，不只在 dev server；
- 日志/诊断包/崩溃包扫描 token、Authorization、cookie 均无泄漏；
- 网络抓包验证关闭 AI/图片后无后台遥测请求；TMDB 请求主机严格白名单。

### 11.6 许可证与内容合规

- 随包 mpv/FFmpeg/字体/模型分别生成第三方清单；记录版本、来源 URL、SHA-256、许可证与所需 NOTICE。
- mpv 与 FFmpeg 的许可证取决于具体构建选项；默认 mpv 构建通常为 GPLv2+，若商业闭源分发，法务必须确认按独立进程分发/提供对应源代码与许可文本的方案；不要只写一句“开源可商用”。
- TMDB：界面与详情显著位置保留 TMDB 所需署名，并写明“本产品使用 TMDB API，但未获 TMDB 认可或认证”；对外分发前复核当时最新 TMDB 条款、缓存与图片使用限制。
- 样机中的片名、海报、字幕、评分、遥测全部原创虚构，不含 TMDB 图片或真实作品素材。

### 11.7 Definition of Done（每一道 Gate）

一个交付项只有同时满足以下条件才算完成：

1. 有可运行演示物（demo/screen recording + 可复现命令），而不是只有代码合并；
2. 有自动化测试覆盖成功与至少一种失败；
3. 指标有原始测量记录、基准环境与样本数；
4. Feature Flag 关闭路径验证过；
5. 文档更新了 ADR/接口/已知限制；
6. 无未关闭的 P0/P1 缺陷；P2 有负责人与期限。

---

## 12. 12 周交付路线与第一周启动清单

### 12.1 排期假设

基准团队：2 名 Rust（其中 1 名可兼架构/发布）、1 名前端、0.5 名设计、0.5 名 QA/发布。12 周是**一个可用 Beta 的工程周期**，不是所有格式与硬件完美兼容的承诺。

排期原则：

- G0 放在最前，因为渲染表面是唯一可能改变整体 UI 架构的未知；
- 数据库/任务骨架先于 TMDB 与 UI 精致化，避免在沙地上做界面；
- 每道 Gate 有退出条件与止损动作，失败不是“再给一周”；
- 若只有 1 名 Rust，优先保 G0–G2；播放产品化、发布与 AI Lab 顺延，**不压缩真机兼容测试**。

### 12.2 六道交付闸门

| Gate | 周期 | 主题 | Feature Flag | 交付物 | 退出门槛（全部通过） | 未通过时的止损 |
|---|---|---|---|---|---|---|
| G0 | W1–2 | 播放 Spike | `spike.player_surface` | mpv 启停、Job Object、命名管道握手；A/B 表面真机矩阵；暂停/seek/字幕/音轨/退出恢复；`PlayerPort` 与故障注入 | 1080p 首帧 P95 ≤ 1.8 s（NVMe）；强杀 mpv 后 ≤ 3 s 识别并重建；Win10 22H2/Win11 24H2、100%/150% DPI、双屏无错位；窗口切换/全屏/HDR 开关无黑屏挂死 | A 不通过则 W2 切 B；B 仍不达标则暂停上层 UI，单独立 libmpv Spike |
| G1 | W3–4 | 入库骨架 | `ingest.persistent_jobs` | 增量 Scanner、缺失宽限与扫描代次；TitleParser 60 条黄金语料；核心表/WAL/迁移备份；jobs/outbox/dispatcher 最小实现 | 10k 文件重复扫描 0 重复行，删除后重扫收敛；中断后可从检查点继续；500 条批量 upsert ≤ 300 ms（NVMe）；季集提取准确率 ≥ 95% | 外置盘/SMB 阻塞时首版只保本地盘与映射盘；网络位置降级为手动刷新 |
| G2 | W5–6 | 元数据与媒体库 | `scrape.tmdb_enabled` | 候选评分/阈值/手动匹配；主机限流/429 退避/熔断/离线模式；图片内容寻址/LRU/主色占位；分页媒体库/详情/季集/未匹配入口 | 固定集 Top-1 ≥ 90%、Top-3 ≥ 97%、误绑定 < 0.5%；断网扫描仍入库、恢复后补抓；模拟 429 无死锁且退避可见；海报未命中无白屏/无布局跳动 | 低置信度一律待确认；候选接口不稳时保完整手动匹配链路 |
| G3 | W7–8 | 播放产品化 | `playback.overlay_v2` | 控制层自动隐藏/焦点/遥控可达；字幕/音轨/倍速/音量/章节/片尾；会话 reducer、进度落盘、异常恢复提示；媒体库到播放器转场 | 1 小时播放落盘误差 ≤ 2 s，切版本可续播；旧 session/generation 污染为 0；中端核显 1080p UI 动效稳定 60 fps、丢帧 < 0.5%；仅键盘完成检索→播放→切字幕→退出 | HDR/VRR/特殊字幕按白名单降级为 SDR/`vo=gpu`，不阻塞基础播放 |
| G4 | W9–10 | 加固与发布 | `release.auto_update` | CSP/capability/自定义协议范围；Authenticode + Tauri Updater 双签名流水线；崩溃恢复演练/诊断包/可选遥测；10k 压测/兼容矩阵/NOTICE | WebView 无 shell/fs/http 权限；令牌不进前端/日志；冷启动 P95 ≤ 2.5 s、10k 查询 P95 ≤ 80 ms；1,000 次随机操作+强杀 0 数据损坏；安装/升级/验签失败回退三条链路真机演练通过 | 自动更新先开 beta 通道与 5% 灰度；迁移失败自动恢复备份，并保留 N−1 安装包与回退指引 |
| G5 | W11–12 | Beta 与 AI Lab | `lab.ai_enrichment` | 100–300 人内测与缺陷清零；AI Worker PoC（清单/暂停策略/FTS5）；向量适配层与重建（默认关闭）；1.1 决策清单 | P0/P1 缺陷清零；崩溃自由会话 ≥ 99.5%；关闭 AI 时核心无退化；AI 期间全屏播放丢帧无统计显著上升；AI 产物均可回溯时间点，删除后无残留 | AI 未达预算或质量门槛就不随 1.0 发布；保留端口与 flag，不影响正式版节奏 |

### 12.3 关键路径

```text
G0 表面决策 ──▶ G1 持久化骨架 ──▶ G2 库/刮削 ──▶ G3 播放产品化 ──▶ G4 加固/签名 ──▶ G5 Beta
      │                 │                                   ▲
      └─ PlayerPort ────┴─ 早期 Channel/Reducer ─────────────┘
      └─ G0 失败分支：B 双窗（+≤3d） 或 C libmpv（重排 G2/G3 并行）

并行非阻塞轨道：
- 设计系统/组件基线从 W3 开始，不等待最终表面；播放器控制层在 G0 结论后冻结。
- TMDB 客户端与 mock 从 W5 开始；真实 token 仅在开发机人工验收。
- AI Worker PoC 从 W9 开始小规模试验，不进入 G0–G3 关键路径。
```

### 12.4 第一周启动清单（可直接执行）

**W1 Day 1–2：约束冻结**

- 建仓库骨架与 CI（Rust fmt/clippy/test、前端 typecheck/test/build、license/SBOM 生成）；
- 写 ADR-001～006，锁定 Tauri、Rust、node、.NET 工具链与 mpv 构建脚本；
- 建立 `docs/benchmarks.md` 基准机模板与样本生成脚本；
- 确认 Windows 11 24H2 / Win11 23H2 / Win10 22H2 测试机与双 DPI 显示器。

**W1 Day 3–5：播放切片**

- Rust 启动 `mpv.exe`、Job Object、管道 random nonce、`request_id` 映射、`observe_property`；
- 实现 `PlayerPort` 最小接口与 mock；播放/暂停/seek/退出 30 s 合成视频；
- 分别搭出候选 A（`--wid` 子窗口）和候选 B（mpv 自窗口）最小原型，不先做完整控制 UI；
- 用 PresentMon 与内部 `vo-configured + time-pos` 双口径记录首帧；
- 记录所有失败截图、mpv 版本、GPU 驱动与复现命令到 G0 报告模板。

**W2：真机矩阵与决策**

- 跑满 DPI/多屏/全屏/HDR/窗口切换/强杀测试；
- 周五前写 `ADR-007-player-surface`：选定方案、理由、已知缺陷、回退开关；
- 未过门槛就按 12.2 的止损动作切换；不在此时开始媒体库大改。

### 12.5 变更控制

- Gate 内冻结该 Gate 的需求；新需求进入 `docs/backlog/post-gate`，不临时扩张退出条件。
- 任何指标门槛变更必须由技术负责人 + 产品负责人共同签字，并写明是“基准错误”还是“目标调整”。
- 任何新增子进程、网络主机、Tauri 插件权限或数据库表，必须更新威胁模型与 ADR。

---

## 13. 发布、签名、迁移与运维

### 13.1 构建与产物清单

发布流水线（Windows runner，锁定工具链）：

1. 前端 `npm ci && npm run build`（使用 lockfile，构建脚本固定源）。
2. Rust workspace `cargo test/clippy/deny`，构建 `release`；`tauri build` 生成 NSIS 安装包、`.sig` 更新签名与 `latest.json`。
3. AI Worker 单独 `dotnet publish` self-contained（或 C++ 发布）→ 计算哈希 → 纳入 bundle；不把调试符号分发到安装包。
4. 用 `tools/build-mpv.ps1` 从固定 commit 构建或校验预构建 mpv/ffprobe；记录源码 tarball、构建选项、许可证文本。
5. 生成 SBOM（CycloneDX）、SHA-256 清单、NOTICE、测试报告；归档符号文件到内部存储（公开下载不下发 PDB）。
6. Authenticode 签名 `luma.exe`（签名顺序与打包器/NSIS 插件的签名流程匹配），并保留 Tauri Updater 的 Ed25519 `.sig`；两者都验证后才进入发布通道。

Tauri 2 Updater 关键事实与配置：

- 截至 2026-12-14，updater 插件文档要求 Rust ≥ 1.94；锁定 `rust-toolchain.toml`，不要只写“Rust 1.80+”。
- 更新包必须有签名，Tauri Updater **不能关闭签名验证**；公钥写入配置，私钥仅存在于离线保管或受控 CI secret（轮换需双公钥过渡）。
- `bundle.createUpdaterArtifacts: true` 生成更新产物和 `.sig`（NSIS/MSI 均支持）；Windows `installMode` 推荐 `passive`（小进度窗、无需逐步点击）。
- `latest.json` 中的 `version`（语义版本）、`platforms.windows-x86_64.url`、`signature`（`.sig` 文件内容，不是路径）必填；endpoint 必须 HTTPS。

概念配置：

```json
{
  "bundle": {
    "active": true,
    "targets": ["nsis"],
    "createUpdaterArtifacts": true,
    "windows": {
      "webviewInstallMode": { "type": "downloadBootstrapper" }
    }
  },
  "plugins": {
    "updater": {
      "pubkey": "<编译期公钥，非文件路径>",
      "endpoints": ["https://releases.example.com/luma/{{target}}/{{arch}}/{{current_version}}"],
      "windows": { "installMode": "passive" }
    }
  }
}
```

（`webviewInstallMode` 最终策略按分发环境与离线要求选择；企业离线包可用 embedded/offline installer，但需同步更新体积与兼容测试。）

### 13.2 版本、通道与灰度

- 语义版本：`MAJOR.MINOR.PATCH`；schema、IPC 契约、mpv 构建版本与 AI 模型清单分别记录，不与应用版本混为一个数字。
- 通道：`stable`、`beta`、`internal`，各自独立 endpoint 与签名密钥轮换计划；1.0 自动更新先只开 beta 与 5% stable 灰度。
- 灰度观察窗口至少 48 h 或 500 个成功启动会话（取先到者），指标包括崩溃自由会话、回退/崩溃恢复、启动失败、DB 迁移错误、更新验签失败。未达阈值不扩大。
- 不实现远程任意代码/脚本配置。可远程分发的只有签名清单中的版本信息与白名单能力开关；行为代码只能经签名安装包更新。

### 13.3 更新安装与迁移的严格顺序

```text
检查更新（HTTPS + 签名清单）
  → 下载到临时目录并校验哈希/签名
  → 用户确认（passive install）
  → 退出正在播放的 mpv（先保存 checkpoint）
  → 安装器替换程序文件（不触碰 %LOCALAPPDATA%\Luma 用户库）
  → 首次启动新版本：
       检查 schema → VACUUM INTO 备份 → 迁移 → quick_check
       成功：正常启动
       失败：关闭连接 → 保留失败库为 .failed → 恢复备份 → 只读恢复模式 + 引导回退
```

关键约束：

- 安装/卸载默认保留用户数据库与缓存；卸载时提供独立“同时删除媒体库与缓存”复选框（默认不勾）。
- 不假设 Tauri Updater 能自动安装旧版本：回退策略是“恢复备份 + 引导用户运行保留的 N−1 安装包”，或由专门的 bootstrapper 实现已签名的原子 A/B 更新；1.0 不承诺超出平台能力的自动降级。
- 迁移和回退都必须有 E2E：真实旧版本库 → 新安装 → 验证数据；损坏迁移 → 恢复备份 → N−1 可读。

### 13.4 运行时可观测性

- 本地日志按模块分级（默认 info，播放诊断按需 debug）；`correlation_id` 贯穿 UI command → Rust service → job → outbox。
- 关键本地计数器：mpv 启动/崩溃/重启次数、IPC 超时、DB busy/迁移耗时、任务重试/死信、图片缓存命中、AI 取消/熔断；用于“导出诊断包”，默认不上报。
- 可选遥测必须 opt-in，首次启动不预先勾选；数据仅包括版本、OS、脱敏错误码/耗时桶；设备标识使用用户可重置的随机 UUID；支持一键关闭与清除。
- 崩溃处理：本地 minidump（由内部符号服务器脱敏解析），首次上传前向用户展示将要发送的内容；不自动带上媒体路径。

### 13.5 交付检查清单

- [ ] G0–G5 门槛全部有证据，未通过项已正式降级范围而非口头通过；
- [ ] 安装、升级、修复、卸载、验签失败、迁移失败、回退路径全真机通过；
- [ ] 无 P0/P1 缺陷；P2 有明确不影响核心使用的说明；
- [ ] 依赖审计、SBOM、NOTICE、mpv/FFmpeg 源码与许可义务齐备；
- [ ] TMDB 署名与条款复核；无内置共享 token；
- [ ] CSP/capability 在 release 包审计通过；令牌不进入前端/日志；
- [ ] `latest.json` 与 `.sig` 来自可追溯 CI；私钥不在仓库/构建日志；
- [ ] 大数据集、长时播放、8 h 浸泡、崩溃恢复演练通过；
- [ ] 回滚手册、诊断手册、用户已知限制与支持渠道发布。

### 13.6 运维与应急

- **更新撤回**：发现严重回归时停止推广并发布修复版清单；不依赖“远程删除已安装文件”。受影响用户可通过 N−1 安装包 + 已自动恢复的备份回退。
- **数据库损坏**：启动检测 → 只读模式 → 自动恢复最近备份 → 若仍失败给出 `backups/` 路径，不静默重置库。
- **mpv 回归**：回退固定构建版本或 Feature Flag 切 `vo=gpu` / 软解配置；记录驱动组合，形成最小复现。
- **TMDB 配额/凭据失效**：客户端熔断 + 用户可见“稍后重试/更换凭据”；未匹配与本地内容继续工作。
- **AI 问题**：关闭 `lab.ai_enrichment` 即可完全停用；删除派生表/向量库/模型目录，不动核心库。
- **密钥泄漏**：立即轮换 Authenticode 证书与更新签名密钥；发布带新公钥的过渡版本（支持双公钥验证窗口）；撤销旧清单。

---

## 14. 风险登记、未决问题与参考来源

### 14.1 风险登记

| 风险 | 概率/影响 | 早期信号 | 缓解与止损 | 责任/闸门 |
|---|---|---|---|---|
| 表面集成 DPI/层叠/HDR 不可控 | 高 / 高 | G0 第一周多屏错位、控制窗点击穿透失败 | A/B/C 候选；W2 硬决策；PlayerPort 解耦 | 播放负责人 / G0 |
| mpv 随包构建触发杀软/EDR | 中 / 高 | 安装/首次启动被隔离 | 独立进程、签名、固定构建脚本、企业白名单说明；必要时评估 libmpv | 发布负责人 / G4 |
| 文件解析误绑定 | 中 / 高 | 黄金集错误自动绑定 ≥0.5% | 保守阈值、人工确认、硬冲突、解析器版本回归 | Ingest / G2 |
| TMDB 凭据/配额/条款变化 | 中 / 中 | 401/429 上升、条款更新 | BYO token、单例限流、缓存、离线、代理选项；发布前复核 | 平台负责人 / G2、G4 |
| CJK FTS5 召回差 | 高（若不做）/ 中 | 中文子串查不到 | 双字 `search_text` + 同分词查询 + golden 评测；单字 LIKE 降级 | 检索 / G2–G5 |
| Windows ML EP 碎片化 | 高 / 中 | 同模型在设备 A 可跑、B 失败 | 能力协商、CPU 底线、动态 EP 仅 Win11 24H2+、运行时熔断 | AI / G5 |
| 模型质量/许可证/体积失控 | 中 / 高 | 模型 > 包体/内存预算、条款不明 | 小模型优先、清单+人工许可门禁、VLM/ASR 仅实验；不随 1.0 也允许 | AI / G5 |
| sqlite-vec pre-v1 破坏升级 | 中 / 中 | 新版扩展 schema/API 变化 | 适配层、独立 `vectors.sqlite`、默认关、可删除重建 | 检索 / G5 |
| 自动更新私钥/供应链风险 | 低 / 极高 | CI secret 访问异常、未签名产物 | 最小权限 CI、离线备份、双密钥轮换、签名验证不可关、SBOM | 发布 / G4 |
| 数据库损坏/磁盘满/权限 | 中 / 高 | 迁移失败、busy 超时、写入失败 | WAL、短事务、备份、只读恢复模式、磁盘余量检查、故障注入 | 数据 / G1、G4 |
| Win10 维护成本与安全风险 | 高 / 中 | 兼容项频繁阻断 | 分级支持、C 级仅核心、按 ESU/用户占比评估是否终止 | 产品 / 每版复审 |
| 原型样机被误当可执行产品 | 中 / 低 | 用户发现虚构内容/无法播放真实视频 | 页面与文档明确标注样机与虚构内容；交付说明写清范围 | 文档 / 交付 |

### 14.2 未决问题（需在指定时点前关闭）

| 问题 | 截止 | 关闭方式 |
|---|---|---|
| A/B/C 播放表面最终选择与具体 HWND 层级/输入穿透实现 | G0 结束（W2 周五） | ADR-007 + 真机录屏/测试报告 |
| 随包 mpv/FFmpeg 构建选项与 GPL 义务方案 | G1 开始前（W3） | 法务与技术共同确认，产出构建脚本与 NOTICE |
| Windows 10 是否继续列为对外支持平台 | G4 前（W9） | 根据 ESU 状态、内测用户占比与兼容成本决策 |
| TMDB 采用 BYO token 还是自建代理 | G2 前（W5） | 成本/条款/合规评估，默认 BYO；代理需单独威胁模型 |
| 首版 AI 选 C# .NET 8 还是 C++20 Worker，以及随包模型清单 | G4 结束前（W10） | 对包体、启动时间、内存、许可证做 PoC 对比，ADR-008 |
| 是否把场景摘要/ASR 留到 1.1 | G5 结束前（W12） | 按预算/质量数据做发布决定，默认不阻塞 1.0 |
| 是否需要夜间/挂起前自动后台维护 | 1.1 规划 | 需先有电源/锁屏/任务恢复数据，不在 1.0 承诺 |

### 14.3 核验事实与官方来源（访问日期：2026-12-14）

| 主题 | 本文采用的事实 | 官方来源 |
|---|---|---|
| Tauri 当前版本 | Tauri crate 最新稳定线为 2.13.1（crates.io 查询；构建时锁定实际补丁版本） | https://crates.io/crates/tauri |
| Tauri IPC | Event 面向少量、广播式数据，不适合低延迟/高吞吐；payload 为 JSON，无细粒度 capability；Channel 快速且有序，适合流式进度/下载 | https://v2.tauri.app/develop/calling-frontend/ ；https://v2.tauri.app/develop/calling-rust/ |
| Tauri capability | capability 控制核心/插件权限；自定义命令默认对所有已注册窗口可用，可用 `AppManifest::commands` 收窄 | https://v2.tauri.app/security/capabilities/ |
| Tauri sidecar | `bundle.externalBin` 打包外部二进制；Windows 文件名需带 target triple 后缀 | https://v2.tauri.app/develop/sidecar/ |
| Tauri Updater | 插件要求 Rust ≥ 1.94（截至基准日）；更新包强制签名；`createUpdaterArtifacts: true`；NSIS/MSI 支持 `.sig`；Windows 可用 `passive` | https://v2.tauri.app/plugin/updater/ |
| mpv JSON IPC | 命名 Windows 使用命名管道 `\\.\pipe\...`；IPC 协议本身“不 secure”；不解析终端控制字符，使用 IPC | https://mpv.io/manual/stable/#command-interface ；https://mpv.io/manual/stable/#options |
| mpv `--wid` | win32 解释为 HWND，mpv 创建自己的窗口并把传入窗口设为父窗口（子窗口机制，不等于透明叠加） | https://mpv.io/manual/stable/#video-output-drivers |
| mpv 解码与窗口 | `--no-config` 阻止用户/系统配置与用户文件；`hwdec=auto-safe` 白名单并允许软回退；D3D11VA 需要匹配的 `--vo=gpu-next --gpu-context=d3d11` | https://mpv.io/manual/stable/#options |
| TMDB 认证 | v3 默认推荐 Bearer Access Token | https://developer.themoviedb.org/docs/authentication-application |
| TMDB 限流 | 旧 40 次/10 秒已停用；仍有约 40 rps 级、可变的保护上限，遵守 429 | https://developer.themoviedb.org/docs/rate-limiting |
| TMDB 图片 | `base_url + file_size + file_path` 由 `/configuration` 与图片对象生成 | https://developer.themoviedb.org/docs/image-basics |
| Windows ML 能力 | Windows 管理并更新的 ONNX Runtime；CPU/GPU（DirectML）覆盖 Windows App SDK 支持版本；硬件优化 EP 动态下载需 Win11 24H2（build 26100）+ 且依设备驱动 | https://learn.microsoft.com/en-us/windows/ai/new-windows-ml/overview ；https://learn.microsoft.com/en-us/windows/ai/new-windows-ml/supported-execution-providers |
| Windows ML 开发语言 | Getting Started 提供 C#、C++/WinRT、C/C++、Python 路径；没有 Rust 官方一等绑定 | https://learn.microsoft.com/en-us/windows/ai/new-windows-ml/get-started |
| DirectML EP 状态 | ONNX Runtime DirectML EP 文档标注为 sustained engineering；新能力方向为 Windows ML | https://onnxruntime.ai/docs/execution-providers/DirectML-ExecutionProvider.html |
| sqlite-vec | 仍为 pre-v1，官方提示可能发生破坏性变化 | https://github.com/asg017/sqlite-vec |

版本号会继续变化。`Renovate`/Dependabot 与每季度架构复核应更新本表；若代码与本文冲突，以锁定工具链和已通过的 ADR/测试为准，并同步修订文档。

### 14.4 与原稿 v1.0 的变更摘要

- 新增平台分级与 Windows 10 支持边界说明；
- 以 A/B/C 候选与 G0 真机门槛取代“透明窗口即可嵌入”的未验证假设；
- 将身份/资源拆表，补齐 item 层级、约束、索引、WAL/迁移/备份；
- 用持久化 jobs + 租约 + 事务 outbox 取代仅 `Semaphore(8)` 的易失并发；
- 明确 Command / Channel / Event 的语义、代次、背压与错误契约；
- 收紧 Tauri capability/CSP/自定义协议/凭据与更新签名方案；
- 把 AI 从 Rust 主路径迁移到可替换 `AiRuntimePort` + 独立 Worker，采用 Windows ML 目标路径与 CPU 底线；
- 修正中文 FTS5 tokenization（CJK 双字 `search_text`），把 sqlite-vec 隔离到可选 `vectors.sqlite`；
- 将 Phase 0–5 改为 12 周 6 个可量化 Gate，并增加启动清单、测试矩阵、发布与回滚清单；
- 新增原创交互式 UI 蓝图，统一视觉语言、状态设计与产品样机说明。

---

## 附：最终交付判断

如果只能保留一条决策：**先把“播放表面 + 可靠任务 + 身份数据模型”三件事做实，再让 AI 与视觉精致度叠上去。** 一份优秀的技术方案不是把所有想做的都写进去，而是清楚说明哪些数字必须测、哪些失败可以降级、哪些入口绝不开放，以及什么证据出现时应停止当前路线。

Luma 2.0 的可实现性，最终由 G0–G5 的现场数据证明，而不是由本文的语气证明。



