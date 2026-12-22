#!/usr/bin/env python3
"""一次性探针：在 OSS 上写两个测试对象再删掉，验证 DeleteObject 权限。

只动 releases/v2.1.5/__probe__-<uuid>-*.txt 这两个对象，跑完自行删净：
    PutObject → 匿名 GET 200 → ListObjects 可见 → batch_delete_objects 批量删
    → 匿名 GET 404 → ListObjects 为空
batch_delete_objects 就是 oss-admin.py delete_prefix 用的那条路径
（DeleteMultipleObjects 的权限点为 oss:DeleteObject）。
"""

import os
import sys
import urllib.error
import urllib.request
import uuid

import oss2

BUCKET = "xiaochouyu-nemo"
ENDPOINT = "https://oss-cn-shanghai.aliyuncs.com"
BASE = f"https://{BUCKET}.oss-cn-shanghai.aliyuncs.com"
PREFIX = "releases/v2.1.5/"


def main() -> int:
    ak = os.environ.get("ALIYUN_OSS_AK", "").strip()
    sk = os.environ.get("ALIYUN_OSS_SK", "").strip()
    if not ak or not sk:
        print("缺少 ALIYUN_OSS_AK / ALIYUN_OSS_SK", file=sys.stderr)
        return 1
    bucket = oss2.Bucket(oss2.Auth(ak, sk), ENDPOINT, BUCKET)
    token = uuid.uuid4().hex[:8]
    keys = [f"{PREFIX}__probe__-{token}-a.txt", f"{PREFIX}__probe__-{token}-b.txt"]
    body = b"nemo oss delete probe\n"

    # 1) 写两个测试对象
    for k in keys:
        bucket.put_object(k, body)
        print("PUT  ok:", k)

    # 2) 匿名读（桶是公共读）确认确实存在
    for k in keys:
        with urllib.request.urlopen(f"{BASE}/{k}", timeout=20) as r:
            data = r.read()
            status = r.status
        assert status == 200 and data == body, f"GET 异常 {status}"
        print(f"GET  {status}:", k, len(data), "B")

    # 3) 列举能看到（oss-admin delete_prefix 的 list_keys 同款）
    listed = [o.key for o in oss2.ObjectIterator(bucket, prefix=PREFIX) if "__probe__-" in o.key]
    print("LIST ok:", len(listed), "个探针对象")
    assert set(listed) == set(keys), f"列举结果不对: {listed}"

    # 4) 批量删（同 oss-admin 的 batch_delete_objects → DeleteMultipleObjects，权限点 oss:DeleteObject）
    result = bucket.batch_delete_objects(keys)
    deleted = list(result.deleted_keys)
    print("DEL  batch deleted:", deleted)
    assert set(deleted) == set(keys), f"批量删除返回不全: {deleted}"

    # 5) 回读：匿名 GET 应 404，列举应为空
    for k in keys:
        try:
            urllib.request.urlopen(f"{BASE}/{k}", timeout=20)
            print("FAIL 删后仍可读:", k)
            return 1
        except urllib.error.HTTPError as e:
            print("GET ", e.code, ":", k)
            if e.code != 404:
                return 1
    left = [o.key for o in oss2.ObjectIterator(bucket, prefix=PREFIX) if "__probe__-" in o.key]
    assert not left, f"还有残留: {left}"
    print("OK 探针对象已全部删净，前缀下无 __probe__ 残留")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
