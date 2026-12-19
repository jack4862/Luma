#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""Luma 离线依赖审计器自测（完全不联网）。

使用内置正例/反例数据验证：
1. Rust：能检出已知漏洞快照（libsqlite3-sys 0.30.1、rsa 0.9.10）与信息性公告（paste），
   升级到已修复版本后不再误报；
2. npm：能按 semver 范围检出 fixture 中的全部漏洞并给出正确严重度，升级后不再误报；
3. 覆盖门禁：--strict-coverage 能识别快照未覆盖的包版本（退出码 3）。

运行：
  python tools/audit/selftest.py
"""
from __future__ import annotations

import hashlib
import json
import os
import subprocess
import sys
import tempfile
from datetime import datetime, timezone
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
AUDIT = Path(__file__).resolve().parent / "offline_audit.py"
CACHE = ROOT / "tools" / "audit" / "cache"
FIXTURES = Path(__file__).resolve().parent / "tests" / "fixtures"

RUST_VULNERABLE_LOCK = """\
version = 4

[[package]]
name = "libsqlite3-sys"
version = "0.30.1"
source = "registry+https://github.com/rust-lang/crates.io-index"

[[package]]
name = "rsa"
version = "0.9.10"
source = "registry+https://github.com/rust-lang/crates.io-index"

[[package]]
name = "paste"
version = "1.0.15"
source = "registry+https://github.com/rust-lang/crates.io-index"

[[package]]
name = "serde"
version = "1.0.219"
source = "registry+https://github.com/rust-lang/crates.io-index"

[[package]]
name = "luma-domain"
version = "0.1.0"
"""

RUST_FIXED_LOCK = """\
version = 4

[[package]]
name = "libsqlite3-sys"
version = "0.40.0"
source = "registry+https://github.com/rust-lang/crates.io-index"

[[package]]
name = "rsa"
version = "0.10.0"
source = "registry+https://github.com/rust-lang/crates.io-index"

[[package]]
name = "paste"
version = "1.0.15"
source = "registry+https://github.com/rust-lang/crates.io-index"

[[package]]
name = "luma-domain"
version = "0.1.0"
"""


def _run(args: list[str], env: dict[str, str] | None = None) -> subprocess.CompletedProcess:
    merged = os.environ.copy()
    # 故意设置无效代理并声明离线，验证扫描过程不依赖任何网络访问
    merged.update({"HTTP_PROXY": "http://127.0.0.1:9", "HTTPS_PROXY": "http://127.0.0.1:9", "PYTHONIOENCODING": "utf-8"})
    if env:
        merged.update(env)
    return subprocess.run(
        [sys.executable, str(AUDIT), *args],
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
        env=merged,
    )


def _write_rust_repo(base: Path, lock_text: str) -> Path:
    repo = base / "rust-repo"
    repo.mkdir(parents=True, exist_ok=True)
    (repo / "Cargo.lock").write_text(lock_text, encoding="utf-8")
    return repo


def _write_npm_repo(
    base: Path,
    versions: dict[str, str],
    queried: dict[str, list[str]] | None = None,
    advisories: dict[str, list[dict]] | None = None,
) -> Path:
    """按给定包版本生成临时 npm 仓库与公告快照；queried 为空时使用 fixture 查询清单。"""
    repo = base / "npm-repo"
    app = repo / "apps" / "desktop-web"
    app.mkdir(parents=True, exist_ok=True)
    packages: dict[str, dict] = {"": {"name": "selftest", "version": "1.0.0"}}
    for name, version in versions.items():
        packages[f"node_modules/{name}"] = {"version": version}
    lock = {"name": "selftest", "lockfileVersion": 3, "packages": packages}
    lock_bytes = json.dumps(lock, ensure_ascii=False, indent=2).encode("utf-8")
    (app / "package-lock.json").write_bytes(lock_bytes)
    cache_dir = repo / "tools" / "audit" / "cache"
    cache_dir.mkdir(parents=True, exist_ok=True)
    fixture = json.loads((FIXTURES / "npm-bulk-sample.json").read_text(encoding="utf-8"))
    snapshot = {
        "generatedAt": datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "source": "selftest-fixture",
        "lockSha256": hashlib.sha256(lock_bytes).hexdigest(),
        "queried": queried if queried is not None else fixture["queried"],
        "advisories": advisories if advisories is not None else fixture["advisories"],
    }
    (cache_dir / "npm-advisories.json").write_text(json.dumps(snapshot, ensure_ascii=False, indent=2), encoding="utf-8")
    return repo


def main() -> int:
    failures: list[str] = []

    def check(name: str, condition: bool, detail: str = "") -> None:
        if condition:
            print(f"[selftest] PASS  {name}")
        else:
            failures.append(name)
            print(f"[selftest] FAIL  {name}  {detail}")

    with tempfile.TemporaryDirectory(prefix="luma-audit-selftest-") as tmp:
        base = Path(tmp)

        # ── 1. Rust 正例：旧 lock 应检出 2 个漏洞 + 1 条信息性公告 ──
        repo = _write_rust_repo(base / "rust-bad", RUST_VULNERABLE_LOCK)
        out_json = base / "rust-bad.json"
        proc = _run(["--repo", str(repo), "--cache", str(CACHE), "--skip-npm", "--json", str(out_json)])
        check("Rust 旧 lock 退出码为 2", proc.returncode == 2, f"returncode={proc.returncode} stderr={proc.stderr[-400:]}")
        if out_json.is_file():
            data = json.loads(out_json.read_text(encoding="utf-8"))
            ids = {(f["package"], f["version"], f["id"]) for f in data["findings"]}
            expected = {
                ("libsqlite3-sys", "0.30.1", "RUSTSEC-2026-0459"),
                ("rsa", "0.9.10", "RUSTSEC-2023-0071"),
            }
            check("Rust 正例准确命中 2 个漏洞", ids == expected, f"actual={ids}")
            info_ids = {f["id"] for f in data["informational"]}
            check("Rust 正例识别 paste 信息性公告", "RUSTSEC-2024-0436" in info_ids, f"actual={info_ids}")
            rsa = next((f for f in data["findings"] if f["id"] == "RUSTSEC-2023-0071"), None)
            check("Rust 正例 rsa 严重度为 moderate(5.9)", rsa is not None and rsa["severity"] == "moderate" and rsa["cvss_score"] == 5.9, f"actual={rsa}")
            sqlite = next((f for f in data["findings"] if f["id"] == "RUSTSEC-2026-0459"), None)
            check(
                "Rust 正例 libsqlite3-sys 未知严重度保守阻断",
                sqlite is not None and sqlite["severity"] == "unknown" and data["vulnerabilityPass"] is False,
                f"actual={sqlite}",
            )
        else:
            check("Rust 正例输出 JSON 报告", False, "未生成 JSON")

        # ── 2. Rust 反例：已修复版本不应误报 ──
        repo = _write_rust_repo(base / "rust-fixed", RUST_FIXED_LOCK)
        out_json = base / "rust-fixed.json"
        proc = _run(["--repo", str(repo), "--cache", str(CACHE), "--skip-npm", "--json", str(out_json)])
        check("Rust 已修复 lock 退出码为 0", proc.returncode == 0, f"returncode={proc.returncode} stderr={proc.stderr[-400:]}")
        if out_json.is_file():
            data = json.loads(out_json.read_text(encoding="utf-8"))
            check("Rust 已修复 lock 无漏洞", data["summary"]["total"] == 0, f"actual={data['findings']}")
            check("Rust 已修复 lock 仍保留 paste 公告", len(data["informational"]) == 1, f"actual={data['informational']}")

        # ── 3. npm 正例：fixture 16 条公告全部命中 ──
        vuln_versions = {
            "lodash": "4.17.15",
            "minimist": "0.0.8",
            "express": "4.17.0",
            "semver": "5.7.0",
            "json5": "0.5.1",
            "ejs": "3.1.6",
            "node-fetch": "2.6.0",
        }
        repo = _write_npm_repo(base / "npm-bad", vuln_versions)
        out_json = base / "npm-bad.json"
        proc = _run(["--repo", str(repo), "--skip-rust", "--strict-coverage", "--json", str(out_json)])
        check("npm 正例退出码为 2", proc.returncode == 2, f"returncode={proc.returncode} stderr={proc.stderr[-400:]}")
        if out_json.is_file():
            data = json.loads(out_json.read_text(encoding="utf-8"))
            findings = data["findings"]
            check("npm 正例命中 16 条漏洞", len(findings) == 16, f"actual={len(findings)}: {[(f['package'], f['id']) for f in findings]}")
            check("npm 正例识别 minimist 2 条（含 critical）", sum(1 for f in findings if f["package"] == "minimist") == 2 and any(f["severity"] == "critical" for f in findings if f["package"] == "minimist"))
            check(
                "npm 正例 semver 预发布边界范围匹配正确",
                sum(1 for f in findings if f["package"] == "semver") == 2,
                f"actual={[f for f in findings if f['package'] == 'semver']}",
            )
            check("npm 正例覆盖检查通过", data["coverageOk"] is True, f"issues={data.get('coverageIssues')}")
            check("npm 正例未产生未解析范围", len(next(e for e in data["ecosystems"] if e["ecosystem"] == "npm")["coverage"]["unparsed_ranges"]) == 0)

        # ── 4. npm 反例：全部升级到修复版本后不应误报 ──
        fixed_versions = {
            "lodash": "4.17.24",
            "minimist": "0.2.4",
            "express": "4.20.0",
            "semver": "5.7.3",
            "json5": "1.0.2",
            "ejs": "3.1.10",
            "node-fetch": "2.6.7",
        }
        fixed_queried = {name: [version] for name, version in fixed_versions.items()}
        repo = _write_npm_repo(base / "npm-fixed", fixed_versions, queried=fixed_queried)
        out_json = base / "npm-fixed.json"
        proc = _run(["--repo", str(repo), "--skip-rust", "--strict-coverage", "--json", str(out_json)])
        check("npm 已修复版本退出码为 0", proc.returncode == 0, f"returncode={proc.returncode} stderr={proc.stderr[-400:]}")
        if out_json.is_file():
            data = json.loads(out_json.read_text(encoding="utf-8"))
            check("npm 已修复版本无漏洞", data["summary"]["total"] == 0, f"actual={[(f['package'], f['id']) for f in data['findings']]}")
            check("npm 已修复版本覆盖检查通过", data["coverageOk"] is True)

        # ── 5. 覆盖门禁：lock 版本未被快照查询时应以退出码 3 失败 ──
        repo = _write_npm_repo(
            base / "npm-gap",
            {**fixed_versions, "left-pad": "1.3.0"},
            queried=fixed_queried,
        )
        out_json = base / "npm-gap.json"
        proc = _run(["--repo", str(repo), "--skip-rust", "--strict-coverage", "--json", str(out_json)])
        check("npm 覆盖缺口退出码为 3", proc.returncode == 3, f"returncode={proc.returncode} stderr={proc.stderr[-400:]}")
        if out_json.is_file():
            data = json.loads(out_json.read_text(encoding="utf-8"))
            check("npm 覆盖缺口被显式报告", data["coverageOk"] is False and data["passed"] is False and bool(data["coverageIssues"]))

    if failures:
        print(f"[selftest] 失败 {len(failures)} 项：{failures}")
        return 1
    print("[selftest] 全部通过")
    return 0


if __name__ == "__main__":
    sys.exit(main())
