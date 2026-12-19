#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""Luma 离线依赖漏洞审计（仅读取本地快照，不发起任何网络请求）。

- Rust：读取 Cargo.lock 与本地 RustSec advisory-db 快照（tools/audit/cache/rustsec-advisory-db）；
- npm：读取 apps/desktop-web/package-lock.json 与本地 npm 公告快照（tools/audit/cache/npm-advisories.json）；
- 输出 JSON 与 Markdown 报告；发现达到 --fail-on 级别的漏洞时以非零退出码结束。

用法：
  python tools/audit/offline_audit.py --repo . --json out.json --markdown out.md
"""
from __future__ import annotations

import argparse
import hashlib
import json
import math
import re
import sys
import tomllib
from datetime import datetime, timezone
from pathlib import Path

# unknown（例如仅有 CVSS 4.0 向量而未换算分值）按 moderate 保守处理，
# 确保默认 --fail-on low 时不会被静默放过。
SEVERITY_LEVEL = {
    "none": 0,
    "info": 0,
    "informational": 0,
    "low": 2,
    "moderate": 3,
    "medium": 3,
    "unknown": 3,
    "high": 4,
    "critical": 5,
}


# ───────────────────────── 语义化版本 ─────────────────────────


class Version:
    __slots__ = ("major", "minor", "patch", "pre")

    def __init__(self, major: int, minor: int, patch: int, pre: tuple[str, ...] = ()):
        self.major = major
        self.minor = minor
        self.patch = patch
        self.pre = tuple(pre)

    def __repr__(self) -> str:
        base = f"{self.major}.{self.minor}.{self.patch}"
        if self.pre:
            base += "-" + ".".join(self.pre)
        return base


_VER_RE = re.compile(
    r"^v?(\d+)(?:\.(\d+))?(?:\.(\d+))?(?:-([0-9A-Za-z.-]+))?(?:\+[0-9A-Za-z.-]+)?$"
)


def parse_version(text: str) -> Version:
    m = _VER_RE.match(text.strip())
    if not m:
        raise ValueError(f"无法解析版本：{text!r}")
    major, minor, patch, pre = m.groups()
    return Version(int(major), int(minor or 0), int(patch or 0), tuple(pre.split(".")) if pre else ())


def _cmp_ident(a: str, b: str) -> int:
    a_num = a.isdigit()
    b_num = b.isdigit()
    if a_num and b_num:
        ai, bi = int(a), int(b)
        return (ai > bi) - (ai < bi)
    if a_num != b_num:
        # 数字标识符优先级低于字母数字标识符（SemVer 2.0）
        return -1 if a_num else 1
    return (a > b) - (a < b)


def cmp_version(a: Version, b: Version) -> int:
    for x, y in ((a.major, b.major), (a.minor, b.minor), (a.patch, b.patch)):
        if x != y:
            return (x > y) - (x < y)
    if not a.pre and not b.pre:
        return 0
    if not a.pre:
        return 1
    if not b.pre:
        return -1
    for x, y in zip(a.pre, b.pre):
        c = _cmp_ident(x, y)
        if c != 0:
            return c
    return (len(a.pre) > len(b.pre)) - (len(a.pre) < len(b.pre))


class PreparedReq:
    """已解析的版本约束：alternatives 为 OR 分支，每个分支为 AND 的原语比较器列表。"""

    def __init__(self, alternatives: list[tuple[list[tuple[str, Version]], set[tuple[int, int, int]]]]):
        self.alternatives = alternatives

    def matches(self, version: Version) -> bool:
        for primitives, pre_bases in self.alternatives:
            if _eval_primitives(primitives, version):
                # 预发布版本仅在约束中存在同一 major.minor.patch 的预发布边界时匹配（semver 规则）
                if version.pre and (version.major, version.minor, version.patch) not in pre_bases:
                    continue
                return True
        return False


def _eval_primitives(primitives: list[tuple[str, Version]], version: Version) -> bool:
    for op, bound in primitives:
        c = cmp_version(version, bound)
        if op == ">=" and c < 0:
            return False
        if op == ">" and c <= 0:
            return False
        if op == "<=" and c > 0:
            return False
        if op == "<" and c >= 0:
            return False
        if op == "=" and c != 0:
            return False
    return True


_RUST_TOKEN_RE = re.compile(
    r"^(>=|<=|>|<|=|\^|~)?\s*v?(\d+)(?:\.(\d+))?(?:\.(\d+))?(?:-([0-9A-Za-z.-]+))?(?:\+[0-9A-Za-z.-]+)?$"
)


def _caret_upper(major: int, minor: int, has_minor: bool, patch: int, has_patch: bool) -> Version:
    if major > 0:
        return Version(major + 1, 0, 0)
    if has_minor and minor > 0:
        return Version(0, minor + 1, 0)
    if has_minor and minor == 0:
        if has_patch:
            return Version(0, 0, patch + 1)
        return Version(0, 1, 0)
    return Version(1, 0, 0)


def _parse_rust_comparator(token: str) -> tuple[list[tuple[str, Version]], set[tuple[int, int, int]]]:
    token = token.strip()
    if not token:
        return [], set()
    m = _RUST_TOKEN_RE.match(token)
    if not m:
        raise ValueError(f"无法解析 Rust 版本约束：{token!r}")
    op, maj, min_, pat, pre = m.groups()
    major = int(maj)
    has_minor = min_ is not None
    minor = int(min_) if has_minor else 0
    has_patch = pat is not None
    patch = int(pat) if has_patch else 0
    pre_t = tuple(pre.split(".")) if pre else ()
    base = Version(major, minor, patch, pre_t)
    pre_bases = {(major, minor, patch)} if pre_t else set()
    op = op or "^"
    if op == "^":
        return [(">=", base), ("<", _caret_upper(major, minor, has_minor, patch, has_patch))], pre_bases
    if op == "~":
        upper = Version(major, minor + 1, 0) if has_minor else Version(major + 1, 0, 0)
        return [(">=", base), ("<", upper)], pre_bases
    if op in (">=", ">", "<", "<=", "="):
        return [(op, base)], pre_bases
    raise ValueError(f"不支持的 Rust 约束运算符：{op}")


def prepare_rust_req(req: str) -> PreparedReq:
    alternatives = []
    for alt in req.split("||"):
        primitives: list[tuple[str, Version]] = []
        pre_bases: set[tuple[int, int, int]] = set()
        for token in alt.split(","):
            cs, pb = _parse_rust_comparator(token)
            primitives.extend(cs)
            pre_bases |= pb
        alternatives.append((primitives, pre_bases))
    return PreparedReq(alternatives)


_NPM_TOKEN_RE = re.compile(
    r"^(>=|<=|>|<|=|\^|~)?\s*v?(\d+|x|X|\*)(?:\.(\d+|x|X|\*))?(?:\.(\d+|x|X|\*))?(?:-([0-9A-Za-z.-]+))?$"
)
_WILDCARDS = {"x", "X", "*"}


def _parse_npm_token(token: str) -> tuple[list[tuple[str, Version]], set[tuple[int, int, int]]]:
    token = token.strip()
    if not token or token in _WILDCARDS:
        return [], set()
    op, maj, min_, pat, pre = _NPM_TOKEN_RE.match(token).groups() if _NPM_TOKEN_RE.match(token) else (None,) * 5
    if op is None and _NPM_TOKEN_RE.match(token) is None:
        raise ValueError(f"无法解析 npm 版本约束：{token!r}")
    op = op or "="
    if maj in _WILDCARDS:
        return [], set()
    major = int(maj)
    has_minor = min_ is not None and min_ not in _WILDCARDS
    minor = int(min_) if has_minor else 0
    has_patch = pat is not None and pat not in _WILDCARDS
    patch = int(pat) if has_patch else 0
    pre_t = tuple(pre.split(".")) if pre else ()
    base = Version(major, minor, patch, pre_t)
    pre_bases = {(major, minor, patch)} if pre_t else set()

    if op == "=":
        if not has_minor:
            return [(">=", Version(major, 0, 0)), ("<", Version(major + 1, 0, 0))], pre_bases
        if not has_patch:
            return [(">=", Version(major, minor, 0)), ("<", Version(major, minor + 1, 0))], pre_bases
        return [("=", base)], pre_bases
    if op == "^":
        if major > 0:
            upper = Version(major + 1, 0, 0)
        elif minor > 0:
            upper = Version(0, minor + 1, 0)
        elif has_patch:
            upper = Version(0, 0, patch + 1)
        else:
            upper = Version(0, 1, 0)
        return [(">=", base), ("<", upper)], pre_bases
    if op == "~":
        upper = Version(major, minor + 1, 0) if has_minor else Version(major + 1, 0, 0)
        return [(">=", base), ("<", upper)], pre_bases
    if op == ">=":
        return [(">=", Version(major, minor, patch, pre_t))], pre_bases
    if op == ">":
        if not has_minor:
            return [(">=", Version(major + 1, 0, 0))], pre_bases
        if not has_patch:
            return [(">=", Version(major, minor + 1, 0))], pre_bases
        return [(">", base)], pre_bases
    if op == "<":
        if not has_minor:
            return [("<", Version(major, 0, 0))], pre_bases
        if not has_patch:
            return [("<", Version(major, minor, 0))], pre_bases
        return [("<", base)], pre_bases
    if op == "<=":
        if not has_minor:
            return [("<", Version(major + 1, 0, 0))], pre_bases
        if not has_patch:
            return [("<", Version(major, minor + 1, 0))], pre_bases
        return [("<=", base)], pre_bases
    raise ValueError(f"不支持的 npm 约束运算符：{op}")


def _npm_alt_to_primitives(alt: str) -> tuple[list[tuple[str, Version]], set[tuple[int, int, int]]]:
    alt = alt.strip()
    if not alt:
        return [], set()
    # 连字符范围：1.2.3 - 2.3.4
    hm = re.match(r"^(\S+)\s+-\s+(\S+)$", alt)
    primitives: list[tuple[str, Version]] = []
    pre_bases: set[tuple[int, int, int]] = set()
    if hm:
        parts = []
        for side in (hm.group(1), hm.group(2)):
            lo, pb = _parse_npm_token(side)
            pre_bases |= pb
            if lo:
                parts.append(lo[0][1])
            else:
                parts.append(None)
        left, right = parts
        if left is not None:
            primitives.append((">=", Version(left.major, left.minor, left.patch, left.pre)))
        if right is not None:
            if re.match(r"^\d+$", hm.group(2)):
                primitives.append(("<", Version(right.major + 1, 0, 0)))
            elif re.match(r"^\d+\.\d+$", hm.group(2)):
                primitives.append(("<", Version(right.major, right.minor + 1, 0)))
            else:
                primitives.append(("<=", right))
        return primitives, pre_bases
    normalized = re.sub(r"(>=|<=|>|<|=|\^|~)\s+", r"\1", alt)
    for token in normalized.split():
        cs, pb = _parse_npm_token(token)
        primitives.extend(cs)
        pre_bases |= pb
    return primitives, pre_bases


def prepare_npm_range(range_text: str) -> PreparedReq:
    alternatives = []
    for alt in range_text.split("||"):
        primitives, pre_bases = _npm_alt_to_primitives(alt)
        alternatives.append((primitives, pre_bases))
    return PreparedReq(alternatives)


# ───────────────────────── CVSS 与严重度 ─────────────────────────


def cvss3_base_score(vector: str) -> float | None:
    if not vector or not vector.startswith("CVSS:3"):
        return None
    metrics = {}
    for part in vector.split("/")[1:]:
        if ":" in part:
            k, v = part.split(":", 1)
            metrics[k] = v
    av = {"N": 0.85, "A": 0.62, "L": 0.55, "P": 0.2}.get(metrics.get("AV", ""))
    ac = {"L": 0.77, "H": 0.44}.get(metrics.get("AC", ""))
    ui = {"N": 0.85, "R": 0.62}.get(metrics.get("UI", ""))
    scope = metrics.get("S", "U")
    pr_table = {"U": {"N": 0.85, "L": 0.62, "H": 0.27}, "C": {"N": 0.85, "L": 0.68, "H": 0.5}}
    pr = pr_table.get(scope, pr_table["U"]).get(metrics.get("PR", ""))
    cia = {"H": 0.56, "L": 0.22, "N": 0.0}
    c = cia.get(metrics.get("C", ""))
    i = cia.get(metrics.get("I", ""))
    a = cia.get(metrics.get("A", ""))
    if None in (av, ac, ui, pr, c, i, a):
        return None
    iss = 1 - (1 - c) * (1 - i) * (1 - a)
    if scope == "C":
        impact = 7.52 * (iss - 0.029) - 3.25 * (iss - 0.02) ** 15
        exploit = 8.22 * av * ac * pr * ui
        raw = min(10.0, 1.08 * (impact + exploit)) if impact > 0 else 0.0
    else:
        impact = 6.42 * iss
        exploit = 8.22 * av * ac * pr * ui
        raw = min(10.0, impact + exploit) if impact > 0 else 0.0
    if raw <= 0:
        return 0.0
    return math.ceil(raw * 10 - 1e-9) / 10


def severity_from_score(score: float | None) -> str:
    if score is None:
        return "unknown"
    if score <= 0:
        return "none"
    if score < 4.0:
        return "low"
    if score < 7.0:
        return "moderate"
    if score < 9.0:
        return "high"
    return "critical"


# ───────────────────────── Rust 审计 ─────────────────────────


def _extract_toml_frontmatter(text: str) -> str:
    lines = text.splitlines()
    if not lines:
        return ""
    if lines[0].startswith("```"):
        out = []
        started = False
        for line in lines[1:]:
            if line.startswith("```"):
                if started:
                    break
                continue
            started = True
            out.append(line)
        return "\n".join(out)
    return ""


def _extract_title(text: str) -> str:
    for line in text.splitlines():
        if line.startswith("# "):
            return line[2:].strip()
    return ""


def load_rustsec_db(db_dir: Path) -> list[dict]:
    advisories = []
    for path in sorted(db_dir.glob("crates/*/RUSTSEC-*.md")):
        text = path.read_text(encoding="utf-8")
        data = tomllib.loads(_extract_toml_frontmatter(text))
        adv = data.get("advisory", {})
        versions = data.get("versions", {})
        affected = data.get("affected", {})
        os_list = affected.get("os") if isinstance(affected.get("os"), list) else []
        arch_list = affected.get("arch") if isinstance(affected.get("arch"), list) else []
        advisories.append(
            {
                "id": adv.get("id", path.stem),
                "package": adv.get("package", ""),
                "title": adv.get("title") or _extract_title(text) or path.stem,
                "url": adv.get("url"),
                "aliases": adv.get("aliases", []) or [],
                "cvss": adv.get("cvss"),
                "categories": adv.get("categories", []) or [],
                "date": adv.get("date"),
                "informational": adv.get("informational"),
                "withdrawn": bool(adv.get("withdrawn")),
                "patched": versions.get("patched", []) or [],
                "unaffected": versions.get("unaffected", []) or [],
                "os": [str(x).lower() for x in os_list],
                "arch": [str(x).lower() for x in arch_list],
                "file": str(path.relative_to(db_dir)).replace("\\", "/"),
            }
        )
    return advisories


def scan_rust(repo: Path, cache: Path, rust_os: str, rust_arch: str) -> dict:
    lock_path = repo / "Cargo.lock"
    if not lock_path.is_file():
        raise FileNotFoundError(f"找不到 Cargo.lock：{lock_path}")
    lock = tomllib.loads(lock_path.read_text(encoding="utf-8"))
    packages = []
    for pkg in lock.get("package", []):
        if not pkg.get("source"):
            continue  # 工作区本地包
        packages.append((pkg["name"], pkg["version"], pkg.get("source", "")))

    db_dir = cache / "rustsec-advisory-db"
    if not db_dir.is_dir():
        raise FileNotFoundError(f"找不到 RustSec 离线快照：{db_dir}（请先执行 refresh_snapshots.py 或拷贝缓存）")
    meta_path = cache / "rustsec-meta.json"
    meta = json.loads(meta_path.read_text(encoding="utf-8")) if meta_path.is_file() else {}
    advisories = load_rustsec_db(db_dir)
    by_package: dict[str, list[dict]] = {}
    for adv in advisories:
        by_package.setdefault(adv["package"], []).append(adv)

    findings: list[dict] = []
    informational: list[dict] = []
    platform_skipped = 0
    withdrawn_skipped = 0
    req_cache: dict[str, PreparedReq] = {}

    def matches(req: str, version: Version) -> bool:
        key = req
        if key not in req_cache:
            req_cache[key] = prepare_rust_req(req)
        return req_cache[key].matches(version)

    for name, version_text, source in packages:
        advs = by_package.get(name)
        if not advs:
            continue
        version = parse_version(version_text)
        for adv in advs:
            if adv["withdrawn"]:
                withdrawn_skipped += 1
                continue
            if adv["os"] and rust_os.lower() not in adv["os"]:
                platform_skipped += 1
                continue
            if adv["arch"] and rust_arch.lower() not in adv["arch"]:
                platform_skipped += 1
                continue
            if any(matches(req, version) for req in adv["patched"]):
                continue
            if any(matches(req, version) for req in adv["unaffected"]):
                continue
            score = cvss3_base_score(adv["cvss"] or "")
            item = {
                "ecosystem": "crates.io",
                "package": name,
                "version": version_text,
                "source": source,
                "id": adv["id"],
                "title": adv["title"],
                "url": adv["url"],
                "aliases": adv["aliases"],
                "cvss": adv["cvss"],
                "cvss_score": score,
                "severity": "informational" if adv["informational"] else severity_from_score(score),
                "informational_type": adv["informational"],
                "categories": adv["categories"],
                "patched": adv["patched"],
                "unaffected": adv["unaffected"],
                "date": adv["date"],
                "file": adv["file"],
            }
            if adv["informational"]:
                informational.append(item)
            else:
                findings.append(item)

    return {
        "ecosystem": "crates.io",
        "packages": len(packages),
        "findings": findings,
        "informational": informational,
        "coverage": {
            "advisory_count": len(advisories),
            "snapshot": meta,
            "platform": f"{rust_os}/{rust_arch}",
            "platform_skipped": platform_skipped,
            "withdrawn_skipped": withdrawn_skipped,
        },
    }


# ───────────────────────── npm 审计 ─────────────────────────


def load_npm_lock(repo: Path) -> tuple[list[dict], str]:
    lock_path = repo / "apps" / "desktop-web" / "package-lock.json"
    if not lock_path.is_file():
        raise FileNotFoundError(f"找不到 package-lock.json：{lock_path}")
    raw = lock_path.read_bytes()
    lock_sha = hashlib.sha256(raw).hexdigest()
    lock = json.loads(raw.decode("utf-8"))
    packages = []
    for path, entry in (lock.get("packages") or {}).items():
        if not path or entry.get("link") or not entry.get("version"):
            continue
        name = entry.get("name")
        if not name:
            marker = "node_modules/"
            idx = path.rfind(marker)
            if idx < 0:
                continue
            name = path[idx + len(marker) :]
        packages.append(
            {
                "name": name,
                "version": entry["version"],
                "dev": bool(entry.get("dev")),
                "optional": bool(entry.get("optional")),
                "path": path,
            }
        )
    return packages, lock_sha


def scan_npm(repo: Path, cache: Path) -> dict:
    packages, lock_sha = load_npm_lock(repo)
    snap_path = cache / "npm-advisories.json"
    if not snap_path.is_file():
        raise FileNotFoundError(f"找不到 npm 公告离线快照：{snap_path}（请先执行 refresh_snapshots.py 或拷贝缓存）")
    snapshot = json.loads(snap_path.read_text(encoding="utf-8"))
    advisories_by_pkg: dict[str, list[dict]] = snapshot.get("advisories", {})
    queried: dict[str, list[str]] = snapshot.get("queried", {})
    range_cache: dict[str, PreparedReq] = {}

    findings: list[dict] = []
    coverage_gaps: list[dict] = []
    unparsed_ranges: list[dict] = []
    for pkg in packages:
        name = pkg["name"]
        version_text = pkg["version"]
        if version_text not in queried.get(name, []):
            coverage_gaps.append({"package": name, "version": version_text, "path": pkg["path"]})
        for adv in advisories_by_pkg.get(name, []):
            rng = adv.get("vulnerable_versions", "")
            if not rng:
                continue
            if rng not in range_cache:
                try:
                    range_cache[rng] = prepare_npm_range(rng)
                except ValueError:
                    # 无法解析的漏洞版本范围不参与匹配，但必须显式记录，避免静默漏报。
                    range_cache[rng] = None
                    unparsed_ranges.append({"package": name, "version": version_text, "range": rng})
            prepared = range_cache[rng]
            if prepared is None:
                continue
            if not prepared.matches(parse_version(version_text)):
                continue
            cvss = adv.get("cvss") or {}
            score = cvss.get("score") if isinstance(cvss, dict) else None
            findings.append(
                {
                    "ecosystem": "npm",
                    "package": name,
                    "version": version_text,
                    "scope": "dev" if pkg["dev"] else "prod",
                    "path": pkg["path"],
                    "id": f"GHSA-{str(adv.get('url', '')).rstrip('/').split('/')[-1]}" if adv.get("url") else str(adv.get("id")),
                    "advisory_id": adv.get("id"),
                    "title": adv.get("title"),
                    "url": adv.get("url"),
                    "severity": str(adv.get("severity", "unknown")).lower(),
                    "cvss_score": score,
                    "cvss_vector": cvss.get("vectorString") if isinstance(cvss, dict) else None,
                    "cwe": adv.get("cwe", []),
                    "vulnerable_versions": rng,
                }
            )

    prod = sum(1 for p in packages if not p["dev"])
    dev = sum(1 for p in packages if p["dev"])
    return {
        "ecosystem": "npm",
        "packages": len(packages),
        "prod_packages": prod,
        "dev_packages": dev,
        "findings": findings,
        "informational": [],
        "coverage": {
            "snapshot_generated_at": snapshot.get("generatedAt"),
            "snapshot_source": snapshot.get("source"),
            "lock_sha256": lock_sha,
            "snapshot_lock_sha256": snapshot.get("lockSha256"),
            "lock_matches_snapshot": snapshot.get("lockSha256") == lock_sha,
            "queried_packages": len(queried),
            "queried_versions": sum(len(v) for v in queried.values()),
            "coverage_gaps": coverage_gaps,
            "unparsed_ranges": unparsed_ranges,
        },
    }


# ───────────────────────── 汇总与报告 ─────────────────────────


def summarize(findings: list[dict]) -> dict:
    counts = {"critical": 0, "high": 0, "moderate": 0, "low": 0, "unknown": 0, "none": 0}
    for item in findings:
        sev = str(item.get("severity", "unknown")).lower()
        if sev == "medium":
            sev = "moderate"
        if sev in ("info", "informational"):
            sev = "none"
        counts[sev if sev in counts else "unknown"] += 1
    return {"total": len(findings), **counts}


def _parse_utc(text: str | None) -> datetime | None:
    if not text:
        return None
    try:
        return datetime.strptime(text, "%Y-%m-%dT%H:%M:%SZ").replace(tzinfo=timezone.utc)
    except ValueError:
        return None


def _age_days(text: str | None, now: datetime) -> int | None:
    dt = _parse_utc(text)
    if dt is None:
        return None
    return max(0, int((now - dt).total_seconds() // 86400))


def _cvss_text(finding: dict) -> str:
    score = finding.get("cvss_score")
    if score is not None:
        return str(score)
    vector = str(finding.get("cvss_vector") or finding.get("cvss") or "")
    if vector.startswith("CVSS:4.0"):
        return "未换算（CVSS 4.0）"
    return "—"


def render_markdown(report: dict) -> str:
    lines: list[str] = []
    lines.append("# Luma 依赖漏洞审计报告")
    lines.append("")
    lines.append(f"- 报告生成时间（UTC）：{report['generatedAt']}")
    lines.append("- 审计模式：**离线快照模式**（扫描器仅读取本地漏洞数据库/公告快照，不发起网络请求）")
    lines.append(f"- 审计仓库：`{report['repo']}`")
    lines.append(f"- 阻断阈值：`{report['failOn']}`；漏洞门禁：**{'通过' if report.get('vulnerabilityPass', True) else '未通过'}**；最终判定：**{'通过' if report['passed'] else '未通过'}**")
    max_age = report.get("maxSnapshotAgeDays", 0)
    if report.get("stale"):
        lines.append(f"- 快照时效：**超期**（允许的最大快照年龄 {max_age} 天，请立即刷新快照）")
    elif max_age > 0:
        lines.append(f"- 快照时效：通过（允许的最大快照年龄 {max_age} 天）")
    if not report.get("coverageOk", True):
        lines.append("- 覆盖完整性：**未通过**（npm 快照与当前 lockfile 不一致或存在未覆盖的包版本，请刷新/导入快照）")
    lines.append("")
    lines.append("## 1. 快照信息")
    lines.append("")
    lines.append("| 生态 | 数据源快照 | 快照时间 | 快照年龄（天） | 说明 |")
    lines.append("|---|---|---|---|---|")
    for eco in report["ecosystems"]:
        cov = eco["coverage"]
        age = cov.get("snapshot_age_days")
        age_text = "未知" if age is None else str(age)
        if eco["ecosystem"] == "crates.io":
            snap = cov.get("snapshot", {})
            info = f"commit `{snap.get('commit', '未知')}`，公告 {cov.get('advisory_count', 0)} 条，平台 {cov.get('platform')}"
            lines.append(
                f"| crates.io | RustSec advisory-db | {snap.get('fetchedAt', '未知')} | {age_text} | {info} |"
            )
        else:
            info = f"lockSha256 匹配：{'是' if cov.get('lock_matches_snapshot') else '否'}，覆盖包 {cov.get('queried_packages', 0)} 个"
            lines.append(
                f"| npm | npm advisory bulk（缓存） | {cov.get('snapshot_generated_at', '未知')} | {age_text} | {info} |"
            )
    lines.append("")
    lines.append("## 2. 汇总")
    lines.append("")
    lines.append("| 生态 | 扫描包数 | 漏洞总数 | critical | high | moderate | low | unknown | 信息性公告 |")
    lines.append("|---|---|---|---|---|---|---|---|---|")
    total_summary = {"critical": 0, "high": 0, "moderate": 0, "low": 0, "unknown": 0, "total": 0}
    for eco in report["ecosystems"]:
        s = eco["summary"]
        for k in total_summary:
            total_summary[k] += s.get(k, 0)
        info_count = len(eco.get("informational", []))
        lines.append(
            f"| {eco['ecosystem']} | {eco['packages']} | {s['total']} | {s['critical']} | {s['high']} | {s['moderate']} | {s['low']} | {s['unknown']} | {info_count} |"
        )
    lines.append("")
    if report["findings"]:
        lines.append("## 3. 漏洞明细")
        lines.append("")
        lines.append("| 生态 | 包 | 版本 | 严重度 | CVSS | 公告 | 标题 | 修复版本/约束 | 参考 |")
        lines.append("|---|---|---|---|---|---|---|---|---|")
        for f in sorted(report["findings"], key=lambda x: -SEVERITY_LEVEL.get(str(x.get("severity", "unknown")).lower(), 3)):
            fixed = "、".join(f.get("patched", [])) or ("见公告" if f.get("ecosystem") == "npm" else "无已发布修复")
            url = f.get("url") or ""
            lines.append(
                f"| {f['ecosystem']} | `{f['package']}` | `{f['version']}` | {f['severity']} | {_cvss_text(f)} | {f.get('id', '')} | {str(f.get('title', '')).replace('|', '/')} | {fixed} | {url} |"
            )
        lines.append("")
        lines.append("> 说明：严重度为 `unknown` 的条目（通常因公告仅提供 CVSS 4.0 向量而未换算基础分）在门禁判定中按 `moderate` 保守处理；`CVSS 4.0` 向量原文保留在 JSON 报告 `findings[].cvss` 中。")
        lines.append("")
    else:
        lines.append("## 3. 漏洞明细")
        lines.append("")
        lines.append("**未发现已知漏洞**（当前快照覆盖范围内）。")
        lines.append("")
    info_items = report.get("informational", [])
    if info_items:
        lines.append("## 4. 信息性公告（unmaintained / unsound / notice，不计入漏洞）")
        lines.append("")
        lines.append("| 生态 | 包 | 版本 | 类型 | 公告 | 标题 |")
        lines.append("|---|---|---|---|---|---|")
        for f in info_items:
            lines.append(
                f"| {f['ecosystem']} | `{f['package']}` | `{f['version']}` | {f.get('informational_type', '')} | {f.get('id', '')} | {str(f.get('title', '')).replace('|', '/')} |"
            )
        lines.append("")
    lines.append("## 5. 覆盖率与限制")
    lines.append("")
    for eco in report["ecosystems"]:
        if eco["ecosystem"] == "crates.io":
            cov = eco["coverage"]
            lines.append(
                f"- crates.io：已跳过 withdrawn 公告 {cov.get('withdrawn_skipped', 0)} 条、平台不适用公告 {cov.get('platform_skipped', 0)} 条；工作区本地包不纳入。"
            )
        else:
            cov = eco["coverage"]
            lines.append(
                f"- npm：生产依赖 {eco.get('prod_packages', 0)} 个、开发依赖 {eco.get('dev_packages', 0)} 个；快照覆盖缺口 {len(cov.get('coverage_gaps', []))} 项。"
            )
            if cov.get("coverage_gaps"):
                lines.append(
                    "  - 未覆盖的包版本：" + "、".join(f"`{g['package']}@{g['version']}`" for g in cov["coverage_gaps"][:20])
                )
            if cov.get("unparsed_ranges"):
                lines.append(
                    "  - 无法解析的漏洞版本范围（未参与匹配）：" + "、".join(f"`{g['package']}@{g['version']}`（{g['range']}）" for g in cov["unparsed_ranges"][:20])
                )
    lines.append("- 离线审计只能发现**快照生成时已收录**的漏洞；快照过期不会自动感知新披露漏洞，请按标准流程定期刷新。")
    lines.append("- 本报告不包含代码签名、法务合规或逻辑漏洞（非依赖 CVE）评估。")
    lines.append("")
    lines.append("## 6. 复现命令")
    lines.append("")
    lines.append("```powershell")
    lines.append("# 离线扫描（仅使用本地快照，不需要网络）")
    lines.append("python tools/audit/offline_audit.py --repo . --markdown tools/audit/reports/latest.md --json tools/audit/reports/latest.json")
    lines.append("# 在可联网/镜像环境刷新快照")
    lines.append("python tools/audit/refresh_snapshots.py --repo . --cache tools/audit/cache")
    lines.append("```")
    lines.append("")
    return "\n".join(lines) + "\n"


def main() -> int:
    parser = argparse.ArgumentParser(description="Luma 离线依赖漏洞审计")
    parser.add_argument("--repo", default=".", help="仓库根目录（默认当前目录）")
    parser.add_argument("--cache", default=None, help="快照缓存目录（默认 <repo>/tools/audit/cache）")
    parser.add_argument("--json", dest="json_out", default=None, help="写入 JSON 报告路径")
    parser.add_argument("--markdown", dest="md_out", default=None, help="写入 Markdown 报告路径")
    parser.add_argument("--skip-rust", action="store_true")
    parser.add_argument("--skip-npm", action="store_true")
    parser.add_argument("--rust-os", default="windows", help="Rust 目标操作系统（默认 windows）")
    parser.add_argument("--rust-arch", default="x86_64", help="Rust 目标架构（默认 x86_64）")
    parser.add_argument(
        "--fail-on",
        choices=["none", "low", "moderate", "high", "critical"],
        default="low",
        help="达到该级别的漏洞使退出码为 2（默认 low，即发现任何漏洞均失败；unknown 严重度按 moderate 保守处理）",
    )
    parser.add_argument(
        "--max-snapshot-age-days",
        type=int,
        default=0,
        help="快照最大允许年龄（天）；0 表示不检查，超期时退出码为 4",
    )
    parser.add_argument(
        "--strict-coverage",
        action="store_true",
        help="npm 快照与当前 package-lock 不一致、存在覆盖缺口或无法解析的范围时以退出码 3 失败",
    )
    args = parser.parse_args()

    repo = Path(args.repo).resolve()
    cache = Path(args.cache).resolve() if args.cache else repo / "tools" / "audit" / "cache"
    ecosystems = []
    if not args.skip_rust:
        ecosystems.append(scan_rust(repo, cache, args.rust_os, args.rust_arch))
    if not args.skip_npm:
        ecosystems.append(scan_npm(repo, cache))

    now = datetime.now(timezone.utc)
    all_findings = []
    all_informational = []
    for eco in ecosystems:
        eco["summary"] = summarize(eco["findings"])
        cov = eco["coverage"]
        if eco["ecosystem"] == "crates.io":
            cov["snapshot_age_days"] = _age_days((cov.get("snapshot") or {}).get("fetchedAt"), now)
        else:
            cov["snapshot_age_days"] = _age_days(cov.get("snapshot_generated_at"), now)
        all_findings.extend(eco["findings"])
        all_informational.extend(eco.get("informational", []))

    threshold = SEVERITY_LEVEL.get(args.fail_on, 2)
    blocking = [
        f
        for f in all_findings
        if SEVERITY_LEVEL.get(str(f.get("severity", "unknown")).lower(), 3) >= threshold
    ]
    vulnerability_pass = len(blocking) == 0 if args.fail_on != "none" else True

    coverage_issues: list[str] = []
    if args.strict_coverage:
        for eco in ecosystems:
            if eco["ecosystem"] != "npm":
                continue
            cov = eco["coverage"]
            if not cov.get("lock_matches_snapshot"):
                coverage_issues.append("npm 公告快照与当前 package-lock 的 SHA-256 不一致")
            if cov.get("coverage_gaps"):
                coverage_issues.append(f"npm 快照未覆盖 {len(cov['coverage_gaps'])} 个包版本")
            if cov.get("unparsed_ranges"):
                coverage_issues.append(f"npm 存在 {len(cov['unparsed_ranges'])} 条无法解析的漏洞版本范围")
    coverage_ok = not coverage_issues

    max_age = args.max_snapshot_age_days
    stale = False
    if max_age > 0:
        ages = [eco["coverage"].get("snapshot_age_days") for eco in ecosystems]
        stale = any(age is None or age > max_age for age in ages)

    passed = vulnerability_pass and coverage_ok and not stale
    report = {
        "generatedAt": now.strftime("%Y-%m-%dT%H:%M:%SZ"),
        "repo": str(repo),
        "mode": "offline",
        "failOn": args.fail_on,
        "passed": passed,
        "vulnerabilityPass": vulnerability_pass,
        "coverageOk": coverage_ok,
        "coverageIssues": coverage_issues,
        "maxSnapshotAgeDays": max_age,
        "stale": stale,
        "ecosystems": ecosystems,
        "findings": all_findings,
        "informational": all_informational,
        "summary": summarize(all_findings),
    }
    print(f"[offline-audit] repo={repo}")
    for eco in ecosystems:
        cov = eco["coverage"]
        extra = ""
        if eco["ecosystem"] == "crates.io":
            commit_short = str(cov.get("snapshot", {}).get("commit") or "未知")[:12]
            extra = f" advisoryDB={cov['advisory_count']} version={commit_short}"
        else:
            extra = f" lockMatch={cov['lock_matches_snapshot']} gaps={len(cov['coverage_gaps'])} unparsed={len(cov.get('unparsed_ranges', []))}"
        print(
            f"[offline-audit] {eco['ecosystem']}: packages={eco['packages']} findings={eco['summary']['total']} "
            f"informational={len(eco.get('informational', []))} snapshotAgeDays={cov.get('snapshot_age_days')}{extra}"
        )
    print(
        f"[offline-audit] total findings={report['summary']['total']} "
        f"(critical={report['summary']['critical']} high={report['summary']['high']} "
        f"moderate={report['summary']['moderate']} low={report['summary']['low']} unknown={report['summary']['unknown']}) "
        f"informational={len(all_informational)} vulnerabilityPass={vulnerability_pass} "
        f"coverageOk={coverage_ok} stale={stale} passed={passed}"
    )
    for issue in coverage_issues:
        print(f"[offline-audit] 覆盖警告：{issue}")
    if stale:
        print(f"[offline-audit] 时效警告：快照年龄超过阈值 {max_age} 天，请刷新快照")
    if args.json_out:
        out = Path(args.json_out)
        out.parent.mkdir(parents=True, exist_ok=True)
        out.write_text(json.dumps(report, ensure_ascii=False, indent=2), encoding="utf-8")
        print(f"[offline-audit] json -> {out}")
    if args.md_out:
        out = Path(args.md_out)
        out.parent.mkdir(parents=True, exist_ok=True)
        out.write_text(render_markdown(report), encoding="utf-8")
        print(f"[offline-audit] markdown -> {out}")
    if not vulnerability_pass:
        return 2
    if not coverage_ok:
        return 3
    if stale:
        return 4
    return 0


if __name__ == "__main__":
    sys.exit(main())
