# 第三方许可与 NOTICE

> 更新日期：2026-12-19（对应版本 Luma 0.1.0）。
> 本次整改已完成：GPL 许可证全文随包归档（`licenses/GPL-2.0.txt`、`licenses/GPL-3.0.txt`）、依赖清单/SBOM 生成（`依赖清单与SBOM.md`）、界面加入 TMDB 署名、**依赖漏洞审计已通过离线快照方案完成**（修复 2 个 Rust 漏洞后为 0 个已知漏洞 + 1 条信息性公告，详见 `离线依赖漏洞审计方案与报告.md` 与 `tools/audit/reports/latest.md`）。
> **尚未完成（需分发主体/法务确认）**：对外分发前由法务复核 GPL 分发方式、TMDB 与免费公开源条款；由实际分发主体填写并随渠道提供 GPL 源码书面要约（模板见 2.3）。本文件如实记录边界，不声称已取得法务签字。

## 1. 随包第三方二进制

安装包通过 `src-tauri/tauri.conf.json` 的 `bundle.externalBin` / `bundle.resources` 携带以下文件（源目录 `src-tauri/binaries/`）；`licenses/` 目录随安装包与便携目录一并分发。

| 文件 | 版本 | SHA-256（本机计算） | 体积 | 许可证（按实际构建配置判定） | 许可全文 |
|---|---|---|---|---|---|
| `mpv-x86_64-pc-windows-gnu.exe`（安装后 `mpv.exe`） | `v0.42.0-269-gafd386480`（2026-12-10 构建） | `96339A3869BDBAEB4DDE87BD38BADA73DFDD7AC36A9B8B3139A27D947E5DC1F0` | 117.6 MB | **GPLv2+**（构建配置含 `-Dgpl=true`，并启用 lua/javascript/libcurl/pdf-build；内嵌 FFmpeg `N-129782-ga08586ab6`） | `licenses/GPL-2.0.txt`、`licenses/GPL-3.0.txt` |
| `ffprobe-x86_64-pc-windows-gnu.exe`（安装后 `ffprobe.exe`） | `N-129980-g60a52807d7-20261214` | `6E1299F085DEA061A658A01ED1BFDF98C57B67A04FBABF3E212CE18F3D5E649E` | 165.0 MB | **GPLv3**（实际配置 `--enable-gpl --enable-version3`） | `licenses/GPL-3.0.txt` |
| `ffmpeg-x86_64-pc-windows-gnu.exe`（安装后 `ffmpeg.exe`） | `N-129980-g60a52807d7-202614` | `8E5F30B03FACC9106F3270930C4D53298CF33F190AE2C42C71693C18604FC76C` | 165.2 MB | **GPLv3**（同上） | `licenses/GPL-3.0.txt` |
| `d3dcompiler_43.dll` | 随 mpv 预编译包 | `4B074A3976399DC735484F5D43D04B519B7BDEE8AC719D9AB8ED6BD4E6BE0345` | 4.3 MB | Microsoft Direct3D 编译器再分发条款 | 见 2.4 |

要点：

- mpv 与 FFmpeg 以**独立进程**方式随包分发，应用本身（`luma.exe` 及前端）不静态链接其代码；GPL 构建仍要求随分发提供对应源代码或有效的书面要约，并保留许可与版权声明（见 2.2、2.3）。
- mpv 为社区预编译构建（mpv-winbuild 体系，`mpv-x86_64-20261210-git-afd386480c.7z`），未使用本项目自建脚本；其构建启用了 libcurl，本应用靠 `--no-config --load-scripts=no --no-ytdl` 做运行期隔离，未从构建层面移除网络能力。
- 体积说明：三个可执行文件合计约 448 MB，是安装包体积的主要来源。

## 2. GPL 组件合规说明

### 2.1 许可全文

- `licenses/GPL-2.0.txt`：GNU General Public License Version 2, June 1991 全文（mpv 的 GPLv2+ 选项）。
- `licenses/GPL-3.0.txt`：GNU General Public License Version 3, 29 June 2007 全文（FFmpeg/ffprobe 的 `--enable-version3` 构建）。
- 安装包会写入 `<安装目录>\licenses\`；便携目录在 `docs\licenses\` 与 `licenses\` 下均随附。应用自身代码不包含上述程序的源代码。

### 2.2 对应源码与构建信息

| 组件 | 上游与版本 | 源码获取位置 |
|---|---|---|
| mpv | 上游 `mpv-player/mpv`，提交 `afd386480`（版本串 `v0.42.0-269-gafd386480`） | `https://github.com/mpv-player/mpv/tree/afd386480`（发布包归档 `https://github.com/mpv-player/mpv/archive/afd386480.tar.gz`） |
| mpv 预编译包 | mpv-winbuild（zhongfly）发布 `mpv-x86_64-20261210-git-afd386480c.7z` | `https://github.com/zhongfly/mpv-winbuild/releases`（含构建脚本与工具链描述） |
| FFmpeg / ffprobe | 上游 `FFmpeg/FFmpeg`，提交 `60a52807d7`（版本串 `N-129980-g60a52807d7-20261214`），配置含 `--enable-gpl --enable-version3` | `https://github.com/FFmpeg/FFmpeg/tree/60a52807d7`（发布包归档 `https://github.com/FFmpeg/FFmpeg/archive/60a52807d7.tar.gz`），另可 `git clone https://git.ffmpeg.org/ffmpeg.git` |
| FFmpeg 预编译包 | BtbN/FFmpeg-Builds `ffmpeg-master-latest-win64-gpl` | `https://github.com/BtbN/FFmpeg-Builds/releases`（含构建脚本与完整 `configuration`，本机已核对与 `ffmpeg -version` 输出一致） |

说明：mpv 内嵌的 FFmpeg 库版本为 `N-129782-ga08586ab6`，由 mpv-winbuild 的构建流程一并编译，其源码可从对应 mpv-winbuild 构建清单与 FFmpeg 上游提交获取。若上述网络地址变更，可按版本串/提交哈希在上游仓库定位。

### 2.3 源码提供书面要约（模板）

> 分发主体对外发布时，须将下列要约（填入真实主体与联系方式）随安装包/下载页/关于页面一并提供，或直接随包附带上述版本源码归档。当前仓库仅提供模板，**未代替分发主体作出法律承诺**。

```text
书面要约：本软件（Luma 0.1.0）分发方 <主体名称>（联系方式：<邮箱/地址>）承诺，自本版本分发之日起至少三年内，
向任何第三方提供本软件随附的 GPL 组件对应完整源码：
1) mpv v0.42.0-269-gafd386480（GPLv2+）及其 mpv-winbuild 构建脚本；
2) FFmpeg / ffprobe N-129980-g60a52807d7-20261214（GPLv3，配置含 --enable-gpl --enable-version3）。
获取方式：<源码归档下载地址或书面申请地址>。费用不超过实际介质与分发成本。
```

### 2.4 其他随包组件

- `d3dcompiler_43.dll` 为 Microsoft Direct3D 编译器运行时，随 mpv 预编译包再分发；适用 Microsoft 的再分发条款，不适用 GPL。

## 3. TMDB

- 界面署名：**设置 → 元数据（TMDB / 免费公开源）** 分组底部已展示“本产品使用 TMDB API，但未获 TMDB 认可或认证。This product uses the TMDB API but is not endorsed or certified by TMDB.”，并注明免费公开源声明（TVmaze / Cinemeta）；作品详情页底部同步展示简短 TMDB 署名。第 7 节同时列出免费公开源的来源与条款边界。
- 对外分发前仍须复核当时的 TMDB 条款、缓存时限与图片使用限制（本项目仅缓存配置尺寸的图片，并在设置中提供上限与淘汰策略）。
- TMDB 凭据只保存在 Windows 凭据管理器，不写入数据库、日志或前端（已由 `crates/luma-adapters/tests/storage.rs` 验证凭据不出现在数据库）。

## 4. 测试素材

- 集成测试与 G0 Spike 使用的视频由 FFmpeg `lavfi`（`testsrc2` + `sine`）在本机合成，不含任何受版权保护的作品素材。
- 仓库内 `fixtures/` 只包含文件名语料与虚构的 TMDB 候选数据。

## 5. 应用自身依赖与 SBOM

- 完整清单见 `docs/依赖清单与SBOM.md`（本次由 `node tools/gen-sbom.cjs` 调用 `cargo metadata --format-version 1 --locked` 并解析 `apps/desktop-web/package-lock.json` 生成；sqlx 升级后的最新清单）：
  - Rust 外部依赖 **522** 个包：全部在 `Cargo.toml` 声明许可证（主要为 `MIT OR Apache-2.0` / `MIT` / `Apache-2.0 OR MIT` / `Unicode-3.0`；含 5 个 `MPL-2.0`、2 个 `MIT OR Apache-2.0 OR LGPL-2.1-or-later` 三选一包 `r-efi`），**无 GPL 强制传染的 Rust 依赖**；
  - 前端 npm 依赖：生产 9 个（MIT / Apache-2.0 / ISC），开发与构建 94 个（均为宽松型许可，详见清单）。
- 依赖安全审计（**已完成，离线快照模式**）：
  - 受限网络下不依赖直连官方漏洞数据源：Rust 使用本地 RustSec advisory-db 快照（commit `d1dd20eee77ca1ca60ed63d7bc9c0d1db691e284`，1642 条公告）配合 `cargo-audit 0.23.0`（`--no-fetch --no-yanked --stale --db <本地快照>`）与自研离线扫描器对拍；npm 使用本地 `npm-advisories.json` 快照按 SemVer 范围匹配并校验 lock 哈希覆盖。方案、步骤、验证证据与定期流程见 **`docs/离线依赖漏洞审计方案与报告.md`**，最新报告见 `tools/audit/reports/latest.md` / `latest.json` / `cargo-audit.json`。
  - 本轮审计发现并修复 2 个 Rust 漏洞：`RUSTSEC-2026-0459`（`libsqlite3-sys` 0.30.1 → 升级 sqlx 0.9.1 后为 0.40.0/SQLite 3.54）与 `RUSTSEC-2023-0071`（`rsa` 0.9.10 → 升级 sqlx 0.9.1 后已从 `Cargo.lock` 移除）。修复后扫描结果：**已知漏洞 0 个**；仅余 1 条信息性公告 `RUSTSEC-2024-0436`（`paste` 1.0.15 unmaintained，不阻断，持续跟踪）。npm 依赖 0 个已知漏洞。
  - 常执行命令：`pwsh -NoProfile -File tools/audit/run_audit.ps1 -SkipCargoAudit`（纯离线）；有 `cargo-audit.exe` 时传 `-CargoAudit <路径>` 做官方对拍；刷新快照再扫描用 `-Refresh`。门禁退出码：0 通过、2 漏洞、3 覆盖不完整、4 快照超期。
  - 边界：结论对应快照时间点，新披露漏洞需按报告第 7 节定期刷新快照（默认 14 天超期门禁）；不替代法务复核。

## 6. 关闭状态一览

| 事项 | 状态 | 证据/说明 |
|---|---|---|
| GPL 许可证全文随包 | ✅ 已完成 | `docs/licenses/GPL-2.0.txt`、`docs/licenses/GPL-3.0.txt`；安装包写入 `licenses/`，便携目录随附 |
| 源码版本/获取地址记录 | ✅ 已完成 | 见 2.2（提交哈希、上游地址、预编译包发布渠道） |
| 书面要约 | ◐ 已提供模板，待分发主体填写/发布 | 见 2.3 |
| 界面 TMDB 署名 | ✅ 已完成 | 设置 → 元数据（TMDB）底部 + 详情页底部 |
| SBOM / 依赖许可证清单 | ✅ 已生成 | `docs/依赖清单与SBOM.md` |
| 依赖漏洞审计（cargo/npm audit 离线替代） | ✅ 已完成（离线快照模式） | 见第 5 节与 `docs/离线依赖漏洞审计方案与报告.md`；修复 2 个 Rust 漏洞后 0 已知漏洞 + 1 条信息性公告，按定期流程刷新快照复检 |
| TMDB 条款与 GPL 分发的法务复核 | ⬜ 待法务确认 | 本文件不构成法律意见 |

## 7. 免费公开元数据源（免 API Key，默认自动启用）

Luma 0.1.0 起，未配置 TMDB 凭据时默认使用以下公开接口（无需申请 API Key）；设置页可切换 `自动 / 仅 TMDB / 仅免费公开源`，也可彻底关闭在线元数据。详细调研、接口探测与边界见 `docs/元数据源调研与免费替代方案.md`。

| 来源 | 用途 | 地址 | 许可/条款与署名 | 使用限制与风险 |
|---|---|---|---|---|
| Cinemeta（Stremio 官方 addon 公共实例） | 电影/剧集检索、详情、季集与海报/背景图 | `https://v3-cinemeta.strem.io`、`https://images.metahub.space` | Stremio 公开 addon（开源项目 Cinemeta，非本项目所有）；界面与 NOTICE 注明来源 | 公共接口、无 SLA、无公开配额；本应用实现 300 ms 限速、10 分钟搜索缓存/1 小时详情缓存、熔断与回退；商业分发前应评估第三方条款或改为自建/切换 TMDB |
| TVmaze | 剧集检索回退、剧集详情与季集、海报图 | `https://api.tvmaze.com`、`https://static.tvmaze.com` | TVmaze 公开 API（数据归 TVmaze 及其贡献者）；按 TVmaze 要求署名“剧集数据由 TVmaze 提供” | 官方限速：每 IP 每 10 秒 20 次（本应用 550 ms 间隔 + 缓存 + 熔断）；仅剧集、无电影；仅英文元数据 |
| TMDB（可选，保留） | 更完整/多语言元数据（需用户自行提供凭据） | `https://api.themoviedb.org`、`https://image.tmdb.org` | 本产品使用 TMDB API，但未获 TMDB 认可或认证（界面已署名） | 需要 API Key/Read Access Token；受 TMDB 条款约束 |

要点：

- 应用仅在用户启用在线元数据（默认开启）且需要匹配/刷新详情时向上述白名单主机发起 HTTPS 请求；不向任何其他第三方发送媒体路径、文件名或凭据。
- 公开源返回的字段映射到应用内部结构（`Candidate` / `MetadataDetails`），图片经本地缓存自定义协议提供，不直连前端；所有图片地址通过主机白名单校验。
- 公开源与 TMDB 均属第三方服务，其可用性、字段变化与条款解释不由本项目担保；如遇接口不可用或需要 SLA，请在设置中切换为 TMDB（`自动/仅 TMDB`）或关闭在线元数据（本地库/播放不受影响）。
