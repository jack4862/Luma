#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""刷新 Luma 离线审计所需的漏洞数据快照。

- Rust：下载 RustSec advisory-db 快照 tar.gz（可指定镜像 URL 或本地离线归档），解压到 cache/rustsec-advisory-db；
- npm：向 npm registry 的 bulk advisory 接口查询 package-lock 中所有包的版本并缓存公告；
  也支持 --npm-import 从另一台机器生成的 npm-advisories.json 离线导入。

在无法访问 GitHub/codeload 的环境下，可用 --rustsec-archive 指定人工带入的归档；
在无法访问 npm bulk 接口的环境下，可用 --npm-import 指定外部生成并拷入的快照。
"""
from __future__ import annotations

import argparse
import hashlib
import io
import json
import shutil
import sys
import tarfile
import tempfile
import urllib.error
import urllib.request
from datetime import datetime, timezone
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from offline_audit import load_npm_lock  # noqa: E402

DEFAULT_RUSTSEC_URL = "https://codeload.github.com/RustSec/advisory-db/tar.gz/refs/heads/main"
DEFAULT_RUSTSEC_API = "https://api.github.com/repos/RustSec/advisory-db/commits/main"
DEFAULT_NPM_BULK = "https://registry.npmjs.org/-/npm/v1/security/advisories/bulk"
USER_AGENT = "Luma-Audit/0.1.0"


def _download(url: str, timeout: int, headers: dict[str, str] | None = None) -> bytes:
    req = urllib.request.Request(url, headers={"User-Agent": USER_AGENT, **(headers or {})})
    with urllib.request.urlopen(req, timeout=timeout) as resp:
        return resp.read()


def _utc_now() -> str:
    return datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")


def _safe_rmtree(path: Path, root: Path) -> None:
    """仅允许删除 cache 目录下的子目录，避免误删。"""
    resolved = path.resolve()
    root_resolved = root.resolve()
    if resolved == root_resolved or root_resolved not in resolved.parents:
        raise RuntimeError(f"拒绝删除非缓存路径：{resolved}")
    if resolved.exists():
        shutil.rmtree(resolved)


def refresh_rust(cache: Path, args: argparse.Namespace) -> dict:
    cache.mkdir(parents=True, exist_ok=True)
    if args.rustsec_archive:
        archive_path = Path(args.rustsec_archive).resolve()
        if not archive_path.is_file():
            raise FileNotFoundError(f"找不到本地 RustSec 归档：{archive_path}")
        archive_bytes = archive_path.read_bytes()
        source = f"file://{archive_path}"
    else:
        print(f"[refresh] 下载 RustSec advisory-db：{args.rustsec_url}")
        archive_bytes = _download(args.rustsec_url, args.timeout)
        source = args.rustsec_url
    archive_sha = hashlib.sha256(archive_bytes).hexdigest()
    tmp_root = Path(tempfile.mkdtemp(prefix=".rustsec-", dir=str(cache)))
    try:
        with tarfile.open(fileobj=io.BytesIO(archive_bytes), mode="r:gz") as tar:
            if hasattr(tarfile, "data_filter"):
                tar.extractall(tmp_root, filter="data")
            else:
                tar.extractall(tmp_root)
        roots = [p for p in tmp_root.iterdir() if p.is_dir() and (p / "crates").is_dir()]
        if not roots:
            raise RuntimeError("RustSec 归档中未找到 crates/ 目录")
        source_dir = roots[0]
        advisory_count = len(list((source_dir / "crates").glob("*/RUSTSEC-*.md")))
        target = cache / "rustsec-advisory-db"
        _safe_rmtree(target, cache)
        shutil.move(str(source_dir), str(target))
    finally:
        _safe_rmtree(tmp_root, cache)

    old_meta: dict = {}
    meta_path = cache / "rustsec-meta.json"
    if meta_path.is_file():
        try:
            old_meta = json.loads(meta_path.read_text(encoding="utf-8"))
        except ValueError:
            old_meta = {}
    commit = None
    # 使用本地归档导入时完全不访问网络：commit 只能从同归档的旧元数据沿用，
    # 首次导入无旧元数据时以 archiveSha256 作为快照标识。
    if not args.no_meta and not args.rustsec_archive:
        try:
            body = json.loads(_download(args.rustsec_api_url, min(args.timeout, 15)).decode("utf-8"))
            commit = body.get("sha")
        except Exception as exc:  # 元数据获取失败不影响离线库使用
            print(f"[refresh] 提示：未能获取 advisory-db commit（{exc}），仍保留快照")
    same_archive = old_meta.get("archiveSha256") == archive_sha
    if args.rustsec_archive:
        # 本地归档导入：同一归档沿用旧 commit/抓取时间/来源，避免离线重复导入造成“假刷新”；
        # 新归档无法离线获取 commit，以 archiveSha256 作为快照标识。
        if same_archive:
            commit = commit or old_meta.get("commit")
            fetched_at = old_meta.get("fetchedAt") or _utc_now()
            source = old_meta.get("source") or source
        else:
            fetched_at = _utc_now()
    else:
        # 在线刷新：本次已实际从远端拉取（即使内容未变化也是刚确认的最新快照），更新来源与抓取时间。
        fetched_at = _utc_now()
        if not commit and same_archive:
            commit = old_meta.get("commit")
    meta = {
        "source": source,
        "commit": commit,
        "fetchedAt": fetched_at,
        "archiveSha256": archive_sha,
        "advisoryCount": advisory_count,
    }
    (cache / "rustsec-meta.json").write_text(json.dumps(meta, ensure_ascii=False, indent=2), encoding="utf-8")
    print(f"[refresh] RustSec 快照已更新：advisories={advisory_count} commit={commit or '未知'} sha256={archive_sha[:12]}…")
    return meta


def _npm_snapshot_from_bulk(repo: Path, bulk_url: str, timeout: int) -> dict:
    packages, lock_sha = load_npm_lock(repo)
    queried: dict[str, list[str]] = {}
    for pkg in packages:
        queried.setdefault(pkg["name"], set()).add(pkg["version"])  # type: ignore[arg-type]
    queried_sorted = {name: sorted(versions) for name, versions in sorted(queried.items())}
    payload = json.dumps(queried_sorted, ensure_ascii=False).encode("utf-8")
    print(f"[refresh] 请求 npm 公告快照：packages={len(queried_sorted)} versions={sum(len(v) for v in queried_sorted.values())}")
    req = urllib.request.Request(
        bulk_url,
        data=payload,
        method="POST",
        headers={"Content-Type": "application/json", "User-Agent": USER_AGENT},
    )
    try:
        with urllib.request.urlopen(req, timeout=timeout) as resp:
            raw = resp.read().decode("utf-8")
    except urllib.error.HTTPError as exc:
        raise RuntimeError(
            f"npm bulk advisory 接口返回 HTTP {exc.code}（{bulk_url}）。"
            "该接口通常只在 npm 官方 registry 或兼容的代理上可用；"
            "受限网络下请在其他环境执行本脚本并用 --npm-import 导入生成的 npm-advisories.json。"
        ) from exc
    advisories = json.loads(raw)
    if not isinstance(advisories, dict):
        raise RuntimeError("npm bulk advisory 返回格式异常（期望 JSON 对象）")
    return {
        "generatedAt": _utc_now(),
        "source": bulk_url,
        "lockSha256": lock_sha,
        "queried": queried_sorted,
        "advisories": {k: v for k, v in advisories.items() if isinstance(v, list) and v},
    }


def refresh_npm(repo: Path, cache: Path, args: argparse.Namespace) -> dict:
    cache.mkdir(parents=True, exist_ok=True)
    target = cache / "npm-advisories.json"
    if args.npm_import:
        src = Path(args.npm_import).resolve()
        if not src.is_file():
            raise FileNotFoundError(f"找不到 npm 快照文件：{src}")
        data = json.loads(src.read_text(encoding="utf-8"))
        for key in ("generatedAt", "queried", "advisories"):
            if key not in data:
                raise ValueError(f"npm 快照缺少字段：{key}")
        target.write_text(json.dumps(data, ensure_ascii=False, indent=2), encoding="utf-8")
        print(f"[refresh] npm 快照已从本地导入：advisories={len(data.get('advisories', {}))} packages")
        return data
    snapshot = _npm_snapshot_from_bulk(repo, args.npm_bulk_url, args.timeout)
    target.write_text(json.dumps(snapshot, ensure_ascii=False, indent=2), encoding="utf-8")
    print(
        f"[refresh] npm 快照已更新：queried={len(snapshot['queried'])} "
        f"packagesWithAdvisories={len(snapshot['advisories'])} lockSha={snapshot['lockSha256'][:12]}…"
    )
    return snapshot


def main() -> int:
    parser = argparse.ArgumentParser(description="刷新 Luma 离线依赖漏洞审计快照")
    parser.add_argument("--repo", default=".")
    parser.add_argument("--cache", default=None)
    parser.add_argument("--only", choices=["rust", "npm"], default=None)
    parser.add_argument("--rustsec-url", default=DEFAULT_RUSTSEC_URL, help="RustSec advisory-db tar.gz 地址（可换成镜像）")
    parser.add_argument("--rustsec-api-url", default=DEFAULT_RUSTSEC_API, help="用于记录 commit 的 GitHub API 地址")
    parser.add_argument("--rustsec-archive", default=None, help="本地 RustSec tar.gz 归档（离线导入）")
    parser.add_argument("--npm-bulk-url", default=DEFAULT_NPM_BULK, help="npm bulk advisory 接口地址")
    parser.add_argument("--npm-import", default=None, help="导入已有的 npm-advisories.json（离线）")
    parser.add_argument("--timeout", type=int, default=60)
    parser.add_argument("--no-meta", action="store_true", help="跳过 GitHub commit 元数据查询")
    args = parser.parse_args()
    repo = Path(args.repo).resolve()
    cache = Path(args.cache).resolve() if args.cache else repo / "tools" / "audit" / "cache"
    try:
        if args.only != "npm":
            refresh_rust(cache, args)
        if args.only != "rust":
            refresh_npm(repo, cache, args)
    except Exception as exc:
        print(f"[refresh] 失败：{exc}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
