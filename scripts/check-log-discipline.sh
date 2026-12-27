#!/usr/bin/env bash
# 日志纪律（warn 模式，永远 exit 0）：**静默吞错误是日志体系最大的漏洞**。
#
# 两条规则（新代码必须守，存量逐条登记在 scripts/log-discipline-allow.txt）：
#   R1  Rust：`let _ = <expr>` 同行必须有 `log::…` 调用或 `// log:ok`（+ 理由）
#   R2  JS  ：同行的空 catch（`catch (e) {}` / `catch {}`）必须同行有日志调用
#             （ktLog / webLog / errCrumb / console.warn|error）或 `// log:ok`
#
# 为什么要 warn 而不是 fail：存量有上百处（P1 前就存在），一刀切拦红会让整条
# 回归链永远红，等于谁都不看。正确用法是**新代码零新增** —— 跑一下，`hits=N`
# 里每一条都应该是 0；有新增就去补日志或补白名单（并在白名单写清为什么安全）。
#
# 输出：
#   scan: <rust 文件数> rust / <js 文件数> js
#   allowlisted=<N> stale=<M> hits=<K>
#   HIT  <path>:<line>  <规则>  <源码摘录>     ← 每一条非白名单命中都打印
#
# 退出码：恒 0（warn 模式）。
set -u

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT" || exit 0

python3 - "$ROOT" <<'PY'
import os
import re
import sys

ROOT = sys.argv[1]
RUST_DIR = os.path.join(ROOT, "src-tauri", "src")
JS_DIR = os.path.join(ROOT, "web", "js")
ALLOW = os.path.join(ROOT, "scripts", "log-discipline-allow.txt")

RUST_RULE = "let _ = "
JS_CATCH_RE = re.compile(r"catch\s*(?:\([^)]*\))?\s*\{\s*\}")
JS_LOG_RE = re.compile(r"(//\s*log:ok|\bktLog\s*\(|\bwebLog\s*\(|\berrCrumb\s*\(|console\.(?:warn|error)\s*\(|\blog\s*\(|log::)")
RUST_LOG_RE = re.compile(r"(//\s*log:ok|log::)")


def load_allow():
    allow = {}
    if not os.path.exists(ALLOW):
        return allow
    with open(ALLOW, "r", encoding="utf-8") as f:
        for raw in f:
            line = raw.strip()
            if not line or line.startswith("#"):
                continue
            m = re.match(r"^(\S+):(\d+)\s+(.*)$", line)
            if not m:
                continue
            allow[(m.group(1), int(m.group(2)))] = m.group(3)
    return allow


def walk_files(base, ext):
    out = []
    for dirpath, dirnames, filenames in os.walk(base):
        dirnames.sort()
        for fn in sorted(filenames):
            if fn.endswith(ext):
                p = os.path.join(dirpath, fn)
                out.append(p)
    return out


def rel(p):
    return os.path.relpath(p, ROOT).replace(os.sep, "/")


def scan():
    allow = load_allow()
    used = set()
    hits = []
    rust_files = walk_files(RUST_DIR, ".rs")
    js_files = [p for p in walk_files(JS_DIR, ".js")]

    for p in rust_files:
        rp = rel(p)
        try:
            lines = open(p, "r", encoding="utf-8").read().splitlines()
        except OSError:
            continue
        for i, line in enumerate(lines, 1):
            if RUST_RULE not in line:
                continue
            if RUST_LOG_RE.search(line):
                continue
            if (rp, i) in allow:
                used.add((rp, i))
                continue
            hits.append((rp, i, "let _ =", line.strip()[:110]))

    for p in js_files:
        rp = rel(p)
        try:
            lines = open(p, "r", encoding="utf-8").read().splitlines()
        except OSError:
            continue
        for i, line in enumerate(lines, 1):
            if not JS_CATCH_RE.search(line):
                continue
            if JS_LOG_RE.search(line):
                continue
            if (rp, i) in allow:
                used.add((rp, i))
                continue
            hits.append((rp, i, "empty catch", line.strip()[:110]))

    stale = [k for k in allow if k not in used]
    print("log-discipline (warn)：R1 `let _ =` / R2 空 catch 必须同行有日志调用或 // log:ok")
    print("scan: %d rust / %d js" % (len(rust_files), len(js_files)))
    print("allowlisted=%d stale=%d hits=%d" % (len(used), len(stale), len(hits)))
    for (rp, i, rule, src) in hits:
        print("HIT  %s:%d  [%s]  %s" % (rp, i, rule, src))
    if stale:
        for (rp, i) in sorted(stale)[:12]:
            print("STALE 白名单行已对不上（文件改了行号飘了？）: %s:%d" % (rp, i))
        if len(stale) > 12:
            print("… 还有 %d 条 STALE" % (len(stale) - 12))


if __name__ == "__main__":
    scan()
PY
exit 0
