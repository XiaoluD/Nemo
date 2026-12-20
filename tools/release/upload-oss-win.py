#!/usr/bin/env python3
"""把一次发版的 Windows 更新包传到阿里云 OSS —— 应用内更新的唯一更新源。

客户端侧对应 `src-tauri/src/updater.rs` 的 `OSS_BASE`（Windows 分支）：
先 GET `latest-win.json` 查版本，再按 manifest 里的 url 下载。

为什么 Windows 单独一份 manifest（不用 mac 的 `latest.json`）：
  mac 的 manifest 里 sha256 / url 指向 `nemo-full-arm64.zip`，Windows 是 `nemo-full-x64.zip`，
  两个包体不同、哈希不同；共用一份会让其中一个平台永远校验失败。桶里两份并存：
    latest.json      macOS（tools/release/upload-oss.py 写）
    latest-win.json  Windows（本脚本写）

用法（CI 由 .github/workflows/windows.yml 在推 v* tag 时自动调；本地补传同一条命令）：

    ALIYUN_OSS_AK=... ALIYUN_OSS_SK=... python3 tools/release/upload-oss-win.py v2.1.4

    # 先看要传什么、不真传
    python3 tools/release/upload-oss-win.py v2.1.4 --dry-run

上传顺序（**不能乱**，客户端按「先见包、后见 manifest」被服务）：
    1. releases/{tag}/nemo-full-x64.zip              更新 zip（旧客户端换包更新仍在用）
    2. releases/{tag}/nemo-full-x64.zip.sha256       校验清单（幂等重传）
    3. releases/{tag}/nemo-full-x64-setup.exe        安装包（新客户端应用内更新 = 下载它 + 静默安装）
    4. releases/{tag}/nemo-full-x64-setup.exe.sha256 校验清单
    5. latest-win.json                               最后写 —— 这一笔落地前，Windows 客户端看不到新版本

manifest 同时带两套资产，互相独立、任一坏掉不影响另一条路：
    url / sha256 / size       → zip（旧客户端只认这三个字段，必须原样保留）
    setup.url / sha256 / size → 安装包（2.1.4 之后的新客户端优先走它）

环境变量：
    ALIYUN_OSS_AK / ALIYUN_OSS_SK   RAM 用户（自定义策略只授这个桶的 Get/Put/List）的密钥，
                                    只在 GitHub Actions Secrets 里存，别写进任何文件
    OSS_BUCKET                      默认 xiaochouyu-nemo
    OSS_ENDPOINT                    默认 https://oss-cn-shanghai.aliyuncs.com
    OSS_BASE_URL                    默认 https://{bucket}.{endpoint 主机名}

全部幂等覆盖：重跑同一 tag 不会产生新对象，只会把同名的盖一遍（发版失败重试安全）。
"""

import argparse
import datetime
import hashlib
import json
import os
import re
import sys
from pathlib import Path

# Windows CI（pwsh 管道默认 cp1252）打印中文会抛 UnicodeEncodeError：
# 2026-12-19 实测上传三步都成功、脚本末尾打印「完成：…」时崩掉 → 整个步骤判失败。
# 这里把 stdout/stderr 统一切 UTF-8（errors=replace 兜底，任何环境下都不会因输出颜色/字符崩）。
for _stream in (sys.stdout, sys.stderr):
    try:
        _stream.reconfigure(encoding="utf-8", errors="replace")
    except Exception:
        pass

DEFAULT_BUCKET = "xiaochouyu-nemo"
DEFAULT_ENDPOINT = "https://oss-cn-shanghai.aliyuncs.com"
ASSET = "nemo-full-x64.zip"
SETUP_ASSET = "nemo-full-x64-setup.exe"
MANIFEST_KEY = "latest-win.json"

# 一年：releases/{tag}/ 下的对象内容永不改变（tag 不可变），让浏览器 / 代理放心缓存
IMMUTABLE = "public, max-age=31536000, immutable"


def die(msg):
    print(f"upload-oss-win: {msg}", file=sys.stderr)
    raise SystemExit(1)


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def endpoint_host(endpoint: str) -> str:
    return endpoint.split("://", 1)[-1].rstrip("/")


def plan(tag: str, dist: Path, bucket: str, endpoint: str, base_url: str):
    """校验本地资产并算出要写的三个对象。任何一项不对就地退出，不碰网络。"""
    if not re.fullmatch(r"v\d+\.\d+(\.\d+)?([-.+][0-9A-Za-z.-]+)?", tag):
        die(f"tag 格式不对：{tag!r}（要形如 v2.1.4）")
    version = tag[1:]

    zip_path = dist / ASSET
    sha_path = dist / f"{ASSET}.sha256"
    for p in (zip_path, sha_path):
        if not p.is_file():
            die(f"找不到 {p} —— 先在仓库根目录跑完 scripts/package-windows.ps1 -SkipMpvSetup（或带构建）")
    if zip_path.stat().st_size < 1024 * 1024:
        die(f"{zip_path} 只有 {zip_path.stat().st_size} 字节，不像是完整更新包")

    want = sha_path.read_text(encoding="utf-8").split()[0].strip().lower()
    have = sha256_file(zip_path)
    if want != have:
        die(f"{sha_path.name}（{want[:16]}…）与 zip 实际 sha256（{have[:16]}…）不一致，拒绝上传")

    size = zip_path.stat().st_size
    prefix = f"releases/{tag}"
    base = base_url.rstrip("/")

    # 安装包：和应用内更新同一条底线 —— 缺文件 / 缺清单 / 哈希对不上都拒绝上传，
    # 不能出现「manifest 指向一个 sha 不符或根本不存在的 setup.exe」。
    setup_path = dist / SETUP_ASSET
    setup_sha_path = dist / f"{SETUP_ASSET}.sha256"
    for p in (setup_path, setup_sha_path):
        if not p.is_file():
            die(f"找不到 {p} —— 先在仓库根目录跑完 scripts/package-windows.ps1（会产出 dist\\{SETUP_ASSET}）")
    if setup_path.stat().st_size < 1024 * 1024:
        die(f"{setup_path} 只有 {setup_path.stat().st_size} 字节，不像是完整安装包")
    want_setup = setup_sha_path.read_text(encoding="utf-8").split()[0].strip().lower()
    have_setup = sha256_file(setup_path)
    if want_setup != have_setup:
        die(f"{setup_sha_path.name}（{want_setup[:16]}…）与安装包实际 sha256（{have_setup[:16]}…）不一致，拒绝上传")
    setup_size = setup_path.stat().st_size

    manifest = {
        "tag": tag,
        "version": version,
        "platform": "windows-x64",
        "pub_date": datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "sha256": have,
        "size": size,
        "url": f"{base}/{prefix}/{ASSET}",
        # 应用内更新只认阿里云 OSS 源，客户端会丢弃非 OSS 域名的候选；这里留空数组
        "mirrors": [],
        # 新客户端（方案 B）：应用内更新 = 下载安装包 → 校验 → 静默安装并重启。
        # 旧客户端读不到这个字段也照常走上面的 zip（字段只增不改）。
        "setup": {
            "url": f"{base}/{prefix}/{SETUP_ASSET}",
            "sha256": have_setup,
            "size": setup_size,
        },
    }
    return {
        "version": version,
        "zip_path": zip_path,
        "sha_path": sha_path,
        "sha256": have,
        "size": size,
        "setup_path": setup_path,
        "setup_sha_path": setup_sha_path,
        "setup_sha256": have_setup,
        "setup_size": setup_size,
        "rows": [
            (f"{prefix}/{ASSET}", zip_path, {"Content-Type": "application/zip", "Cache-Control": IMMUTABLE}),
            (f"{prefix}/{ASSET}.sha256", sha_path, {"Content-Type": "text/plain; charset=utf-8", "Cache-Control": IMMUTABLE}),
            (f"{prefix}/{SETUP_ASSET}", setup_path, {"Content-Type": "application/octet-stream", "Cache-Control": IMMUTABLE}),
            (f"{prefix}/{SETUP_ASSET}.sha256", setup_sha_path, {"Content-Type": "text/plain; charset=utf-8", "Cache-Control": IMMUTABLE}),
            (
                MANIFEST_KEY,
                json.dumps(manifest, ensure_ascii=False, indent=2).encode("utf-8"),
                {"Content-Type": "application/json; charset=utf-8", "Cache-Control": "no-cache"},
            ),
        ],
        "manifest": manifest,
        "base": base,
    }


def main():
    ap = argparse.ArgumentParser(description="上传一次发版的 Windows 更新包到阿里云 OSS（应用内更新源）")
    ap.add_argument("tag", help="形如 v2.1.4")
    ap.add_argument("--dist", default=str(Path(__file__).resolve().parents[2] / "dist"), help="资产目录（默认仓库根 dist/）")
    ap.add_argument("--bucket", default=os.environ.get("OSS_BUCKET", DEFAULT_BUCKET))
    ap.add_argument("--endpoint", default=os.environ.get("OSS_ENDPOINT", DEFAULT_ENDPOINT))
    ap.add_argument("--base-url", default=os.environ.get("OSS_BASE_URL", ""))
    ap.add_argument("--dry-run", action="store_true", help="只校验本地资产并打印计划，不连 OSS")
    args = ap.parse_args()

    base_url = args.base_url or f"https://{args.bucket}.{endpoint_host(args.endpoint)}"
    p = plan(args.tag, Path(args.dist), args.bucket, args.endpoint, base_url)

    print(f"bucket   : {args.bucket} @ {args.endpoint}")
    print(f"base url : {p['base']}")
    print(f"tag      : {args.tag} (version {p['version']})")
    print(f"asset    : {p['zip_path'].name} · {p['size']} B · sha256 {p['sha256']}")
    print(f"setup    : {p['setup_path'].name} · {p['setup_size']} B · sha256 {p['setup_sha256']}")
    for key, payload, _ in p["rows"]:
        shape = f"{len(payload)} B" if isinstance(payload, bytes) else f"{len(payload.read_bytes())} B"
        print(f"  -> {key} ({shape})")

    if args.dry_run:
        print("dry-run：未连接 OSS")
        return

    ak = os.environ.get("ALIYUN_OSS_AK", "").strip()
    sk = os.environ.get("ALIYUN_OSS_SK", "").strip()
    if not ak or not sk:
        # 这里故意失败而不是静默跳过：latest-win.json 不更新，已升级的 Windows 客户端会永远显示「已是最新」
        die(
            "缺少 ALIYUN_OSS_AK / ALIYUN_OSS_SK（GitHub 仓库 Settings → Secrets and variables → Actions）。"
            f"不更新 {MANIFEST_KEY} 的发布会让已升级客户端看不到新版本，故拒绝继续。"
        )
    try:
        import oss2
    except ImportError:
        die("缺少 oss2：python3 -m pip install 'oss2==2.19.1'")

    bucket = oss2.Bucket(oss2.Auth(ak, sk), args.endpoint, args.bucket)

    # 顺序固定：包 → .sha256 → manifest；每一步传完就 HEAD 核对字节数
    for key, payload, headers in p["rows"]:
        if isinstance(payload, bytes):
            bucket.put_object(key, payload, headers=headers)
            want = len(payload)
        else:
            bucket.put_object_from_file(key, str(payload), headers=headers)
            want = payload.stat().st_size
        got = bucket.head_object(key).content_length
        if got != want:
            die(f"{key} 上传后大小不符：本地 {want} B，OSS 上 {got} B")
        print(f"OK  {key}  {got} B")

    # 回读 latest-win.json，确认线上读到的就是刚写的这份
    remote = json.loads(bucket.get_object(MANIFEST_KEY).read().decode("utf-8"))
    if remote != p["manifest"]:
        die(f"回读 {MANIFEST_KEY} 与刚写入的不一致：{remote}")
    print(f"完成：Windows 客户端查版本将看到 {p['manifest']['tag']} → {p['manifest']['url']}")
    print(f"      新版客户端静默安装包：{p['manifest']['setup']['url']}（{p['setup_size'] / 1048576:.1f} MB）")
    print(f"约计：一次更新下载 ≈ {p['size'] / 1048576:.1f} MB ≈ {p['size'] / 1048576 * 0.5 / 1024:.3f} 元（OSS 下行 0.5 元/GB）")


if __name__ == "__main__":
    main()
