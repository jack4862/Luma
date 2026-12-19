# Luma

Luma 是一个个人使用的本地媒体库与播放器工具（Tauri 2 + Rust + React 19 + 随包 mpv/FFmpeg）：扫描本地媒体目录、解析与匹配元数据、浏览媒体库、mpv 播放与续播、崩溃/片尾恢复、字幕关键词检索、任务中心与设置诊断。

## 项目定位与设计原则

- **个人使用 · 非商业项目**：面向个人本地媒体库管理与播放需求，简洁实用，核心功能可用为先。
- **保持简单直接**：单机 SQLite 数据文件 + 本地任务队列；没有账号体系、多租户、云端同步与遥测上报，不包含商业授权机制、付费系统、企业级高并发/集群等模块——这些不属于本项目需求范围，不引入以免过度设计。
- **代码简洁可维护**：功能以本地媒体库与播放为核心，避免不必要的功能冗余；依赖升级主要服务于安全与可用性。
- **元数据模式**：默认免 API Key 使用免费公开源（Cinemeta + TVmaze）；TMDB 为可选增强，采用用户自填 Key 的 BYOK 模式（凭据仅保存在 Windows 凭据管理器，不写入数据库、日志或前端）；设置中可切换 `自动 / 仅 TMDB / 仅免费公开源` 或关闭在线元数据。
- **当前状态**：个人自用可用版本；功能与质量检查通过，依赖漏洞审计已离线闭环。未签名、无自动更新等事项不影响个人自用，如未来对外分发再按需处理。

### 当前版本说明（简版）

> Luma 是一个个人使用的非商业本地媒体库与播放器项目，设计以简洁实用、核心功能可用为先，不包含多租户、商业授权、付费系统或企业级并发模块。当前版本功能与质量检查已通过，依赖漏洞审计已通过离线快照方案闭环并修复 2 个 Rust 漏洞，当前快照 0 个已知漏洞；未签名/无自动更新、对外分发前的法务复核与部分兼容/长时项尚未完成，如未来对外分发再按需关闭，不影响个人自用。

## 当前状态（个人自用）

| 项目 | 状态 | 说明与证据 |
|---|---|---|
| 功能与质量检查 | 通过 | `cargo fmt --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace` 160 通过 / 0 失败 / 5 ignored；前端 `typecheck` + `vitest` 11 文件 95 项通过；安装版 7 个运行时回归、手动搜索匹配专项测试、界面调整专项验证（确认条置顶、右上角退出、进度条悬停预览、季集布局修复）、详情页关闭三态交互优化与便携版冒烟通过（`docs/测试报告.md` 第 12–17 章） |
| 依赖漏洞审计 | 已离线闭环（快照模式） | `cargo-audit 0.23.0` 与自研离线扫描器对拍一致；修复 2 个 Rust 漏洞（`libsqlite3-sys` 0.30.1 → 0.40.0、`rsa` 0.9.10 移除，通过 `sqlx` 0.8 → 0.9.1）；当前快照 Rust 522 个外部依赖 0 已知漏洞 + 1 条 `paste` unmaintained 信息性公告，npm 103 个依赖 0 已知漏洞；`selftest.py` 19 项通过（`docs/离线依赖漏洞审计方案与报告.md`） |
| 代码签名与自动更新 | 不影响个人自用 | 当前安装包与 `luma.exe` 未签名、无应用内自动更新；个人自用首次运行按下方“快速开始”点击 **更多信息 → 仍要运行** 即可。如未来对外分发，再接入受信任 Authenticode 证书与签名流水线，以及更新签名与回退验证 |
| 第三方许可与条款 | 已保留许可信息；对外分发前再复核 | 随包已提供 `GPL-2.0.txt`/`GPL-3.0.txt`、mpv/FFmpeg 上游源码信息与 NOTICE（含书面要约模板）；个人非商业使用不涉及对外商业分发要约，如未来对外分发再由分发主体填写要约并复核 GPL、TMDB 与免费公开源条款。TMDB 署名/免责声明保留；应用无 AI 训练流程；图片缓存有容量上限与最近访问淘汰；数据库元数据“6 个月强制刷新/清除”未实现，个人可按需手动清理数据目录，如未来对外分发前再补齐或确认。本仓库文档不构成法律意见 |
| 兼容矩阵与长时项 | 未验证（如实列示，不宣称支持） | 已实测环境为 Windows 11 / 125% 缩放 / 单屏；Windows 10、150% DPI、多屏/HDR、4K HEVC/ASS/多音轨、长时浸泡、1000 次随机操作、真实 TMDB 在线刮削未实测。个人按需补充验证即可；真实在线刮削依赖用户自填 Key 与网络 |

> 个人自用阶段不设额外的对外发布门槛；未验证项与对外分发相关事项如实列示，不宣称超出实际验证范围的能力。

## 开发流程与阶段交付（轻量个人项目流程）

| 阶段 | 已完成工作 | 主要交付物 |
|---|---|---|
| 需求调研与梳理 | 明确个人本地媒体库/播放核心需求；调研免 Key 公开源（Cinemeta、TVmaze）与可选 BYOK 源（TMDB）及其边界；界定不做的企业级/冗余功能 | `docs/元数据源调研与免费替代方案.md`、本 README |
| 产品功能设计 | 媒体来源与扫描、解析与自动匹配、手动匹配与**手动搜索匹配**（按关键词/代号/编号检索全量本地视频资源与在线元数据）、媒体库与详情、播放与续播（含右上角退出按钮与进度条悬停画面预览）、崩溃恢复与片尾、字幕关键词检索、任务中心、设置与诊断 | `Luma-2.0-交互蓝图.html`、`Luma-技术方案-v2.0.md`、`docs/用户操作手册.md` |
| 技术架构设计 | 轻量本地架构：Tauri 2 桌面壳 + Rust workspace（`luma-domain` / `luma-application` / `luma-adapters` / `luma-ipc`）+ React 19 前端；SQLite（`sqlx`）单文件存储；本地任务队列；mpv 独立窗口 + 透明覆盖控制层；CSP 与能力最小化；凭据入 Windows 凭据管理器；无服务端、无多租户、无云依赖 | `Luma-技术方案-v2.0.md`、`docs/adr/`、`.cargo/config.toml` |
| 代码实现与模块化开发 | 按领域/应用/适配器/IPC 分层实现本地功能；`sqlx 0.9.1` 升级与 14 处动态 SQL 的 `AssertSqlSafe` 安全封装 | `crates/`、`src-tauri/`、`apps/desktop-web/` |
| 单元测试与集成测试 | Rust 单元/集成/夹具评测 160 通过 / 0 失败 / 5 忽略；前端类型检查与 vitest 95 项；真实键鼠/CDP/SQLite 运行时回归（主窗口、播放器崩溃/片尾、窗口拖曳缩放、剧集、AI 删除、布局、公开源手动匹配、v1/v2/编号命名的本地与在线手动搜索绑定） | `docs/测试报告.md` |
| 依赖安全与文档 | 离线快照依赖漏洞审计（Rust + npm）与修复闭环、SBOM 生成、GPL 全文与 NOTICE、质量评估报告 | `docs/离线依赖漏洞审计方案与报告.md`、`docs/依赖清单与SBOM.md`、`docs/第三方许可与NOTICE.md`、`docs/最终质量评估报告.md` |
| 部署验证 | NSIS 安装包构建与静默安装、便携目录构建与冒烟、安装目录许可文件哈希校验、公开源手动匹配回归、界面调整与最小窗口布局巡检 | `docs/部署说明.md`、`docs/测试报告.md` 第 13、16 章、`dist/` |

## 快速开始

- **安装包**：`dist/Luma_0.1.0_x64-setup.exe`（133.35 MiB，SHA-256 `BB8E968674601ED5BA944265FC2B6E0523A8B9F202FF406B49B611B92EF24E64`，当前构建未签名）。
  - 未签名构建首次运行 SmartScreen 会提示“Windows 已保护你的电脑”：个人自用点击 **更多信息 → 仍要运行** 即可。
  - 静默安装：`Start-Process .\Luma_0.1.0_x64-setup.exe -ArgumentList '/S','/D=C:\Apps\Luma' -Wait`（`/D` 须为最后一个参数且不加引号）。
- **便携版**：`dist/Luma-0.1.0-portable/`（`luma.exe`、`WebView2Loader.dll`、`mpv.exe`、`ffprobe.exe`、`ffmpeg.exe`、`d3dcompiler_43.dll`、8 份文档与 `licenses/`）。
- **默认数据目录**：`%LOCALAPPDATA%\Luma`（可用 `LUMA_DATA_DIR` 覆盖）；日志位于数据目录 `logs/`。
- 无 TMDB 凭据时默认使用免费公开源完成匹配；BYOK 时在 `设置 → 元数据` 填写 TMDB 凭据（保存在 Windows 凭据管理器）。
- 元数据请求遵循 Windows 系统代理设置；若“测试连接”提示超时，请检查系统代理是否可用，或在“元数据（TMDB / 免费公开源）”中切换到“仅免费公开源”。保存/清除 TMDB 凭据、切换元数据来源、启动应用或扫描媒体库后会自动为未识别作品排队匹配；也可在设置中点击“重新匹配未识别作品”。
- 代号/编号类文件名（如 v1、v2、0042）自动匹配失败时：进入该视频详情 → 手动匹配 → 切换到“手动搜索匹配”，输入片名、别名、代号或编号；支持模糊/前缀/编号精准匹配，同时检索全量本地视频资源（可复用已绑定视频的元数据）与在线元数据候选（TMDB / 免费公开源），选择后预览并确认绑定。选定候选后，“匹配目标 / 重新选择 / 确认匹配”操作条固定在抽屉最顶部（DOM 顺序第一、吸顶且不被滚动内容遮挡）。
- 播放控制层右上角提供 **×（退出播放）** 按钮：点击只退出播放状态并回到进入播放前的页面（从详情页起播回到详情页，从媒体库 / 搜索页起播回到对应页面），不跳转主页面；显式“返回媒体库”按钮仍按文案回到媒体库。详情页顶部右侧提供 **×（关闭详情）**，与左侧返回一致，按进入详情前的来源返回电影 / 剧集 / 全部媒体列表（保留筛选与搜索词）、AI 搜索（保留查询与结果）或上级详情。鼠标悬停在进度条任意位置（或拖动时）会在进度条上方显示对应时间点的画面缩略预览与时间标签，移出后自动隐藏。
- 详细安装、环境变量、故障排查见 `docs/部署说明.md`；界面操作见 `docs/用户操作手册.md`。

## 从源码构建与测试

工具链：Rust `1.99.1`（`x86_64-pc-windows-gnu`，见 `rust-toolchain.toml`）、Node.js `25` / npm `11`、Tauri CLI `2.13.1`、Python 3.11+（仅审计脚本）。

```powershell
# 前端
cd apps\desktop-web
npm ci; npm run typecheck; npm run test; npm run build

# Rust 工作区（仓库路径含中文时，CARGO_TARGET_DIR 需指向 ASCII 目录）
cd ..\..
$env:CARGO_TARGET_DIR = "$env:TEMP\luma-target"
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# 打包（产出 luma.exe 与 NSIS 安装包；离线/受限网络下用本机预置的 NSIS 3.13 跳过下载）
cd src-tauri
$env:NSIS_PATH = "$env:LOCALAPPDATA\tauri\NSIS"
tauri build --ci
```

注意：仓库 `.cargo/config.toml` 中的 `[env] CFLAGS_x86_64_pc_windows_gnu = "-D_WIN32_WINNT=0x0A00"` 是 SQLite 3.54（`libsqlite3-sys 0.40.0`）在 MinGW 下编译所必需的，请勿删除。更多说明（含受限网络的 cargo/npm 镜像示例）见 `docs/部署说明.md` 第 8 章与 `docs/离线依赖漏洞审计方案与报告.md` 第 4 节。

## 依赖漏洞审计（离线快照模式）

受限网络下不直连官方漏洞数据源：Rust 使用本地 RustSec advisory-db 快照（`tools/audit/cache/rustsec-advisory-db`，commit `d1dd20ee…`，1642 条公告）配合 `cargo-audit 0.23.0`（`--no-fetch --no-yanked --stale --db <本地快照>`）与离线扫描器对拍；npm 使用本地 `npm-advisories.json` 快照（绑定当前 `package-lock.json` 的 SHA-256）按 SemVer 范围匹配。

```powershell
# 纯离线扫描（模拟断网：无效代理 + CARGO_NET_OFFLINE=true）
pwsh -NoProfile -File tools/audit/run_audit.ps1 -SkipCargoAudit
# 有 cargo-audit.exe 时追加官方对拍
pwsh -NoProfile -File tools/audit/run_audit.ps1 -CargoAudit <cargo-audit.exe 路径>
# 在线/镜像环境刷新快照后扫描；完全断网可用本地归档/快照导入
pwsh -NoProfile -File tools/audit/run_audit.ps1 -Refresh
pwsh -NoProfile -File tools/audit/run_audit.ps1 -Refresh -RefreshOnly rust -RustSecArchive C:\audit\advisory-db.tar.gz
pwsh -NoProfile -File tools/audit/run_audit.ps1 -Refresh -RefreshOnly npm -NpmImport C:\audit\npm-advisories.json
# 自测（正例/反例/覆盖门禁）
python tools/audit/selftest.py
```

- 门禁退出码：`0` 通过、`1` 工具错误、`2` 达阈值漏洞（默认 `low`）、`3` npm 快照覆盖不完整、`4` 快照超期（默认 14 天）。
- 最新审计报告：`tools/audit/reports/latest.md` / `latest.json` / `cargo-audit.json`，历史归档 `tools/audit/reports/history/`。
- 完整方案、可直接执行步骤、镜像/缓存配置、定期刷新流程与边界：`docs/离线依赖漏洞审计方案与报告.md`。
- 残余边界：审计结论对应快照时间点，需按报告第 7 节定期刷新复检，不宣称“永久免检”；`paste 1.0.15` 的 unmaintained 公告仅跟踪不阻断；`cargo-audit --no-yanked` 离线不检查 yanked 状态；CVSS 4.0 未换算分值（按 unknown/moderate 保守阻断）。

## 后续可选改进（不影响个人自用）

1. **依赖审计定期刷新（建议保持）**：按 `docs/离线依赖漏洞审计方案与报告.md` 第 7 节定期刷新快照（默认 14 天超期门禁）、依赖变更后刷新 npm 快照并复检；`paste` 信息性公告持续跟踪。
2. **如未来对外分发再处理**：接入受信任 Authenticode 证书与签名流水线；若启用自动更新，接入 Tauri Updater 独立签名密钥与验签失败回退验证；由分发主体填写 GPL 源码书面要约（模板见 `docs/第三方许可与NOTICE.md` 2.3）或随包附带对应源码归档，并复核 GPL、TMDB 与免费公开源条款；补齐或确认数据库元数据缓存的“6 个月强制刷新/清除”机制。
3. **按需补充的兼容与长时验证**：Windows 10 22H2、150% DPI、多显示器/HDR、4K HEVC/ASS/多音轨、真实 TMDB 在线刮削（有效令牌）、长时播放/浸泡、fuzz 等；个人当前环境未遇到问题，不宣称已验证。
4. **不计划引入的模块**：多租户、账号与权限体系、商业授权、付费系统、云端同步、企业级大规模并发/集群等；保持本地单用户简洁实现，无实际需求不增加。

## 文档索引

| 文档 | 内容 |
|---|---|
| `README.md` | 项目定位、设计原则、当前状态、开发流程与交付索引、构建与审计入口 |
| `docs/部署说明.md` | 交付物清单、安装/便携部署、数据目录、构建与离线审计说明、未验证项 |
| `docs/用户操作手册.md` | 界面与播放操作说明 |
| `docs/测试报告.md` | 自动化与运行时回归证据（最新为第 12–13 章） |
| `docs/最终质量评估报告.md` | 质量评估、整改闭环、个人非商业项目定位与后续改进（最新为第 14–15 章） |
| `docs/离线依赖漏洞审计方案与报告.md` | 受限网络离线审计方案、操作步骤、验证证据、定期流程与边界 |
| `docs/第三方许可与NOTICE.md` | 随包第三方组件（mpv/FFmpeg 等）许可、TMDB 署名、免费公开源声明、GPL 要约模板 |
| `docs/依赖清单与SBOM.md` | Rust 522 / npm 9+94 依赖清单与许可证声明（由 `node tools/gen-sbom.cjs` 生成） |
| `docs/元数据源调研与免费替代方案.md` | 免 API Key 元数据源调研（Cinemeta + TVmaze）与边界 |

## 第三方与许可要点

- 随包二进制 `mpv.exe`（GPLv2+）、`ffmpeg.exe` / `ffprobe.exe`（GPLv3）以独立进程分发，`luma.exe` 不静态链接其代码；随包与文档提供 `licenses/GPL-2.0.txt`、`licenses/GPL-3.0.txt`、上游源码获取信息与书面要约模板（`docs/第三方许可与NOTICE.md`）。个人非商业使用不对外分发；如未来对外分发，由分发主体完成书面要约与条款确认。
- 本产品使用 TMDB API 但未获 TMDB 认可或认证（界面与文档均已署名）；TMDB 为可选 BYOK 源。
- 免费公开源：Cinemeta（Stremio 公开 addon）与 TVmaze（要求署名“剧集数据由 TVmaze 提供”）；均为公共/社区接口，无 SLA，主要提供英文元数据。
- 测试素材由 FFmpeg `lavfi` 本机合成，不含受版权保护的作品内容。
