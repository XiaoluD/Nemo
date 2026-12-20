#!/usr/bin/env python3
"""删除阿里云 OSS 上某个发布标签的 Windows 产物目录（只删 `releases/{tag}/` 下的对象）。

用途：误发了测试版 / 发布目录需要作废时，把 `releases/{tag}/…`（zip、setup.exe 及两个
.sha256）清干净。**不碰 `latest-win.json`**——清单指向哪一版由正式发版脚本
`upload-oss-win.py` 写；要换回某一版就对该 tag 重新跑一次正式发版（CI 的
workflow_dispatch：publish_tag）。

用法（CI 里由 .github/workflows 的 purge 步骤调用，凭据同 upload-oss-win.py）：

    ALIYUN_OSS_AK=... ALIYUN_OSS_SK=... python3 tools/release/purge-oss-win.py v2.1.99

    # 只列出会删什么、不真删
    python3 tools/release/purge-oss-win.py v2.1.99 --dry-run
"""

import argparse
import os
import sys

for _stream in (sys.stdout, sys.stderr):
    try:
        _stream.reconfigure(encoding="utf-8", errors="replace")
    except Exception:
        pass

DEFAULT_BUCKET = "xiaochouyu-nemo"
DEFAULT_ENDPOINT = "https://oss-cn-shanghai.aliyuncs.com"


def die(msg):
    print(f"purge-oss-win: {msg}", file=sys.stderr)
    raise SystemExit(1)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("tag", help="发布标签，如 v2.1.99")
    ap.add_argument("--bucket", default=os.environ.get("OSS_BUCKET", DEFAULT_BUCKET))
    ap.add_argument("--endpoint", default=os.environ.get("OSS_ENDPOINT", DEFAULT_ENDPOINT))
    ap.add_argument("--dry-run", action="store_true")
    args = ap.parse_args()

    tag = args.tag.strip()
    if not tag.startswith("v") or "/" in tag or ".." in tag:
        die(f"标签不合法：{args.tag!r}（要形如 v2.1.99）")
    prefix = f"releases/{tag}/"

    ak = os.environ.get("ALIYUN_OSS_AK", "").strip()
    sk = os.environ.get("ALIYUN_OSS_SK", "").strip()
    if not args.dry_run and (not ak or not sk):
        die("缺 ALIYUN_OSS_AK / ALIYUN_OSS_SK 环境变量")

    try:
        import oss2
    except ImportError:
        die("缺 oss2（python -m pip install 'oss2==2.19.1'）")

    if args.dry_run:
        print(f"[dry-run] 会删除 {args.bucket}/{prefix} 下的全部对象")
        return

    bucket = oss2.Bucket(oss2.Auth(ak, sk), args.endpoint, args.bucket)
    keys = [o.key for o in oss2.ObjectIterator(bucket, prefix=prefix)]
    if not keys:
        print(f"没有需要删除的对象：{prefix}")
        return
    for k in keys:
        print(f"删除 {k}")
    # 一次最多 1000 个，分批删
    for i in range(0, len(keys), 1000):
        bucket.batch_delete_objects(keys[i : i + 1000])
    left = [o.key for o in oss2.ObjectIterator(bucket, prefix=prefix)]
    if left:
        die(f"还有 {len(left)} 个对象没删掉：{left[:5]}")
    print(f"完成：已删除 {len(keys)} 个对象（{prefix}）")


if __name__ == "__main__":
    main()
