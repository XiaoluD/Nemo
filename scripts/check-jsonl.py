#!/usr/bin/env python3
"""逐行校验 logs/nemo.jsonl（或 errors.jsonl）是否满足 log-record.schema.json（v1）。

零依赖（只用标准库）。用法：
    python3 scripts/check-jsonl.py <path/to/nemo.jsonl>
退出码：0 = 全部合法；1 = 有坏行（打印 `bad=N` 与每条原因）。
"""
import json
import re
import sys

REQUIRED = [
    "schema_version", "ts", "level", "subsystem", "event", "msg",
    "session_id", "app_version", "platform",
]
ALLOWED = set(REQUIRED) | {
    "code", "event_id", "op_id", "thread", "fields", "repeat", "first_ts",
    "stack", "dropped",
}
LEVELS = {"ERROR", "WARN", "INFO", "DEBUG", "TRACE"}
SUBSYSTEMS = {
    "sys", "mpv", "web", "http", "relay", "epg", "rec", "remux", "upd",
    "ai", "hotkey", "win", "dock", "ui",
}
PLATFORMS = {"macos", "windows", "linux"}
TS_RE = re.compile(r"^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}\.\d{3}(Z|[+-]\d{2}:\d{2})$")
EVENT_RE = re.compile(r"^[a-z][a-z0-9_]*(\.[a-z0-9_]+)+$")
CODE_RE = re.compile(r"^NEMO-[A-Z]{2,3}-\d{3}$")
EVENT_ID_RE = re.compile(r"^[0-9a-f]{6}$")
OP_ID_RE = re.compile(r"^op_[0-9a-f]{6}$")
SESSION_RE = re.compile(r"^s_[0-9a-f]{8}$")
VERSION_RE = re.compile(r"^\d+\.\d+\.\d+$")
FIELD_KEY_RE = re.compile(r"^[a-z][a-z0-9_]{0,39}$")


def check_record(o):
    """返回错误列表（空 = 合法）。"""
    errs = []
    if not isinstance(o, dict):
        return ["不是 JSON 对象"]
    for k in REQUIRED:
        if k not in o:
            errs.append("缺必填字段 " + k)
    for k in o:
        if k not in ALLOWED:
            errs.append("多余字段 " + k)
    if o.get("schema_version") != 1:
        errs.append("schema_version 必须为 1")
    ts = o.get("ts")
    if not isinstance(ts, str) or not TS_RE.match(ts):
        errs.append("ts 格式不合法")
    if o.get("level") not in LEVELS:
        errs.append("level 不在枚举内")
    if o.get("subsystem") not in SUBSYSTEMS:
        errs.append("subsystem 不在枚举内")
    ev = o.get("event")
    if not isinstance(ev, str) or not EVENT_RE.match(ev) or len(ev) > 64:
        errs.append("event 不合法")
    msg = o.get("msg")
    if not isinstance(msg, str) or not (1 <= len(msg) <= 1024):
        errs.append("msg 长度不合法")
    if not isinstance(o.get("session_id"), str) or not SESSION_RE.match(o["session_id"]):
        errs.append("session_id 不合法")
    if not isinstance(o.get("app_version"), str) or not VERSION_RE.match(o["app_version"]):
        errs.append("app_version 不合法")
    if o.get("platform") not in PLATFORMS:
        errs.append("platform 不在枚举内")
    if "code" in o:
        if not isinstance(o["code"], str) or not CODE_RE.match(o["code"]):
            errs.append("code 不合法")
    if "event_id" in o:
        if not isinstance(o["event_id"], str) or not EVENT_ID_RE.match(o["event_id"]):
            errs.append("event_id 不合法")
    if "op_id" in o:
        if not isinstance(o["op_id"], str) or not OP_ID_RE.match(o["op_id"]):
            errs.append("op_id 不合法")
    if "thread" in o:
        if not isinstance(o["thread"], str) or len(o["thread"]) > 32:
            errs.append("thread 不合法")
    if "stack" in o:
        if not isinstance(o["stack"], str) or len(o["stack"]) > 4096:
            errs.append("stack 不合法")
    if "repeat" in o:
        if not isinstance(o["repeat"], int) or isinstance(o["repeat"], bool) or o["repeat"] < 2:
            errs.append("repeat 不合法")
    if "first_ts" in o:
        if not isinstance(o["first_ts"], str) or not TS_RE.match(o["first_ts"]):
            errs.append("first_ts 不合法")
    if "dropped" in o:
        if not isinstance(o["dropped"], int) or isinstance(o["dropped"], bool) or o["dropped"] < 0:
            errs.append("dropped 不合法")
    if "fields" in o:
        f = o["fields"]
        if not isinstance(f, dict):
            errs.append("fields 不是对象")
        else:
            if len(f) > 24:
                errs.append("fields 超过 24 个键")
            for k, v in f.items():
                if not FIELD_KEY_RE.match(k):
                    errs.append("fields 键名不合法 " + str(k))
                if not (v is None or isinstance(v, (str, int, float, bool))):
                    errs.append("fields." + k + " 值类型非法")
                elif isinstance(v, str) and len(v) > 512:
                    errs.append("fields." + k + " 超长")
    # allOf 三条条件必填
    if o.get("level") == "ERROR":
        if "code" not in o:
            errs.append("ERROR 缺 code")
        if "event_id" not in o:
            errs.append("ERROR 缺 event_id")
    if "repeat" in o and "first_ts" not in o:
        errs.append("带 repeat 缺 first_ts")
    if "code" in o and "event_id" not in o:
        errs.append("带 code 缺 event_id")
    return errs


def main(argv):
    if len(argv) != 2:
        print("用法: python3 scripts/check-jsonl.py <file.jsonl>", file=sys.stderr)
        return 2
    path = argv[1]
    bad = 0
    total = 0
    try:
        with open(path, "r", encoding="utf-8") as f:
            for i, line in enumerate(f, 1):
                line = line.strip()
                if not line:
                    continue
                total += 1
                try:
                    obj = json.loads(line)
                except Exception as e:  # noqa: BLE001 - 报告行号即可
                    bad += 1
                    print(f"line {i}: JSON 解析失败: {e}")
                    continue
                errs = check_record(obj)
                if errs:
                    bad += 1
                    print(f"line {i}: " + "；".join(errs))
    except OSError as e:
        print(f"读不到文件: {e}", file=sys.stderr)
        return 1
    print(f"total={total} bad={bad}")
    return 0 if bad == 0 else 1


if __name__ == "__main__":
    sys.exit(main(sys.argv))
