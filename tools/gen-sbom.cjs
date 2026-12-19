#!/usr/bin/env node
/**
 * 生成 docs/依赖清单与SBOM.md：
 * - Rust 依赖来自 `cargo metadata --format-version 1 --locked`；
 * - 前端依赖来自 apps/desktop-web/package-lock.json；
 * - 随包第三方二进制为固定清单（与 docs/第三方许可与NOTICE.md 保持一致）。
 *
 * 用法：node tools/gen-sbom.cjs
 */
const fs = require("fs");
const path = require("path");
const { execFileSync } = require("child_process");

const root = path.resolve(__dirname, "..");
const env = { ...process.env };
if (!env.CARGO_TARGET_DIR) env.CARGO_TARGET_DIR = path.join(root, "target");

function runCargoMetadata() {
  const raw = execFileSync("cargo", ["metadata", "--format-version", "1", "--locked", "--quiet"], {
    cwd: root,
    env,
    encoding: "utf8",
    maxBuffer: 256 * 1024 * 1024,
  });
  return JSON.parse(raw);
}

const meta = runCargoMetadata();
const pkgs = meta.packages
  .filter((p) => p.source)
  .sort((a, b) => a.name.localeCompare(b.name) || a.version.localeCompare(b.version));
const lock = JSON.parse(fs.readFileSync(path.join(root, "apps", "desktop-web", "package-lock.json"), "utf8"));
const npmAll = Object.entries(lock.packages || {})
  .filter(([k]) => k.startsWith("node_modules/"))
  .map(([k, v]) => ({
    name: k.replace("node_modules/", ""),
    version: v.version,
    dev: !!v.dev,
    license: v.license || "(未声明)",
  }))
  .sort((a, b) => a.name.localeCompare(b.name));
const npmProd = npmAll.filter((p) => !p.dev);
const esc = (s) => String(s ?? "").replace(/\|/g, "\\|");

let md = `# Luma 依赖清单与 SBOM（软件物料清单）\n\n`;
md += `- 生成日期：2026-12-19\n- 对应版本：Luma 0.1.0\n`;
md += `- 生成方式：\`node tools/gen-sbom.cjs\`（内部执行 \`cargo metadata --format-version 1 --locked\` 并解析 \`apps/desktop-web/package-lock.json\`，不含本机路径与作者邮箱等环境信息）\n`;
md += `- 适用范围：\`Cargo.lock\` 锁定的全部 Rust 外部依赖（${pkgs.length} 个）与 npm 依赖（生产 ${npmProd.length} 个，开发/构建 ${npmAll.length - npmProd.length} 个），以及随包第三方二进制（见 \`第三方许可与NOTICE.md\`）。\n\n`;
md += `> 说明：许可证列取自各包元数据声明（SPDX 表达式），并非逐包比对 LICENSE 原文；Mozilla Public License 2.0（MPL-2.0）与 LGPL 双许可包需按各自条款保留声明。依赖漏洞审计已通过离线快照方案完成（Rust 外部依赖 ${pkgs.length} 个、npm ${npmAll.length} 个均未发现已知漏洞，另有 1 条 \`paste\` unmaintained 信息性公告），详见 \`docs/离线依赖漏洞审计方案与报告.md\` 与 \`tools/audit/reports/latest.md\`；该结论对应快照时间点，须按定期流程刷新快照复检。法务复核仍未完成（见 NOTICE 第 5 节）。\n\n`;

function summarize(list) {
  const m = {};
  for (const p of list) m[p.license] = (m[p.license] || 0) + 1;
  return Object.entries(m).sort((a, b) => b[1] - a[1]);
}

md += `## 1. Rust 依赖许可证分布\n\n| 许可证（SPDX 声明） | 包数量 |\n|---|---|\n`;
for (const [k, v] of summarize(pkgs)) md += `| ${esc(k)} | ${v} |\n`;

md += `\n## 2. Rust 外部依赖清单（${pkgs.length}）\n\n| 包 | 版本 | 许可证声明 |\n|---|---|---|\n`;
for (const p of pkgs) md += `| ${esc(p.name)} | ${esc(p.version)} | ${esc(p.license)} |\n`;

md += `\n## 3. 前端依赖（npm package-lock）\n\n### 3.1 生产依赖（随应用打包，${npmProd.length}）\n\n| 包 | 版本 | 许可证声明 |\n|---|---|---|\n`;
for (const p of npmProd) md += `| ${esc(p.name)} | ${esc(p.version)} | ${esc(p.license)} |\n`;

md += `\n### 3.2 开发与构建依赖（${npmAll.length - npmProd.length}）\n\n| 包 | 版本 | 许可证声明 |\n|---|---|---|\n`;
for (const p of npmAll.filter((x) => x.dev)) md += `| ${esc(p.name)} | ${esc(p.version)} | ${esc(p.license)} |\n`;

md += `\n## 4. 随包第三方二进制\n\n| 组件 | 版本 | 许可证 | 许可全文 |\n|---|---|---|---|\n`;
md += `| mpv | v0.42.0-269-gafd386480 | GPLv2+ | \`licenses/GPL-2.0.txt\` |\n`;
md += `| ffmpeg / ffprobe | N-129980-g60a52807d7-20261214（GPL 构建） | GPLv3 | \`licenses/GPL-3.0.txt\` |\n`;
md += `| d3dcompiler_43.dll | 随 mpv 预编译包 | Microsoft Direct3D 编译器再分发条款 | 见 NOTICE |\n`;
md += `\n二进制 SHA-256 与源码获取方式见 \`第三方许可与NOTICE.md\`。\n`;

const outPath = path.join(root, "docs", "依赖清单与SBOM.md");
fs.writeFileSync(outPath, md, "utf8");
console.log("written", outPath, md.length, "chars; rust", pkgs.length, "npmProd", npmProd.length, "npmDev", npmAll.length - npmProd.length);
