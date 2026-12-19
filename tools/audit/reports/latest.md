# Luma 依赖漏洞审计报告

- 报告生成时间（UTC）：2026-12-19T10:55:52Z
- 审计模式：**离线快照模式**（扫描器仅读取本地漏洞数据库/公告快照，不发起网络请求）
- 审计仓库：`.`
- 阻断阈值：`low`；漏洞门禁：**通过**；最终判定：**通过**
- 快照时效：通过（允许的最大快照年龄 14 天）

## 1. 快照信息

| 生态 | 数据源快照 | 快照时间 | 快照年龄（天） | 说明 |
|---|---|---|---|---|
| crates.io | RustSec advisory-db | 2026-12-18T17:24:23Z | 0 | commit `d1dd20eee77ca1ca60ed63d7bc9c0d1db691e284`，公告 1642 条，平台 windows/x86_64 |
| npm | npm advisory bulk（缓存） | 2026-12-18T17:24:24Z | 0 | lockSha256 匹配：是，覆盖包 103 个 |

## 2. 汇总

| 生态 | 扫描包数 | 漏洞总数 | critical | high | moderate | low | unknown | 信息性公告 |
|---|---|---|---|---|---|---|---|---|
| crates.io | 522 | 0 | 0 | 0 | 0 | 0 | 0 | 1 |
| npm | 103 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |

## 3. 漏洞明细

**未发现已知漏洞**（当前快照覆盖范围内）。

## 4. 信息性公告（unmaintained / unsound / notice，不计入漏洞）

| 生态 | 包 | 版本 | 类型 | 公告 | 标题 |
|---|---|---|---|---|---|
| crates.io | `paste` | `1.0.15` | unmaintained | RUSTSEC-2024-0436 | paste - no longer maintained |

## 5. 覆盖率与限制

- crates.io：已跳过 withdrawn 公告 14 条、平台不适用公告 3 条；工作区本地包不纳入。
- npm：生产依赖 9 个、开发依赖 94 个；快照覆盖缺口 0 项。
- 离线审计只能发现**快照生成时已收录**的漏洞；快照过期不会自动感知新披露漏洞，请按标准流程定期刷新。
- 本报告不包含代码签名、法务合规或逻辑漏洞（非依赖 CVE）评估。

## 6. 复现命令

```powershell
# 离线扫描（仅使用本地快照，不需要网络）
python tools/audit/offline_audit.py --repo . --markdown tools/audit/reports/latest.md --json tools/audit/reports/latest.json
# 在可联网/镜像环境刷新快照
python tools/audit/refresh_snapshots.py --repo . --cache tools/audit/cache
```

