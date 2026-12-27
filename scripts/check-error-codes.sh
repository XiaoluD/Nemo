#!/usr/bin/env bash
# 错误码三处一致性校验（P1 验收 B1/B2）：
#   ① docs/error-codes.md（唯一真值，90 行 × 9 列）
#   ② src-tauri/src/log/error_codes.rs（Rust 注册表，90 个 const，逐字段与码表一致）
#   ③ web/js/00-errors-text.js（生成物，84 条 = 90 − 6 条 ui:none）
#
# 归一化口径（写死，改这里等于改口径）：
#   · 级别：取 `（` / `(` / `→` 之前的主级别；`→` 之后的是「重试耗尽后的级别」→ 必须
#     与 error_codes.rs 的 retry_exhausted_level 一致（目前只有 NEMO-REL-202 有）；
#   · 上报：取首字（是/否）；可重试：取首字（✅/❌）；
#   · ui:none：用户可见文案以「（不弹界面」开头的 6 条 —— 不进文案表，Rust 侧 ui 必须
#     是 None；其余 84 条 ui 必须是 Some("card")；
#   · 全角（ 与半角 ( 都吃。
#
# 退出码：0 = 三处一致；1 = 有任一不一致（逐条打印差在哪）。
set -u

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT" || exit 1

python3 - <<'PY'
import json
import os
import re
import sys

ROOT = os.getcwd()
MD = os.path.join(ROOT, "docs", "error-codes.md")
RS = os.path.join(ROOT, "src-tauri", "src", "log", "error_codes.rs")
JS = os.path.join(ROOT, "web", "js", "00-errors-text.js")

UI_NONE_PREFIX = "（不弹界面"
LEVELS = {"TRACE", "DEBUG", "INFO", "WARN", "ERROR"}
CODE_RE = re.compile(r"^NEMO-[A-Z]{2,3}-\d{3}$")

errors = []
out = {}


def norm_level(cell):
    """`WARN（重试中）→ ERROR（耗尽）` → ('WARN', 'ERROR')；无箭头 → ('WARN', None)。"""
    s = cell.strip()
    main_part, _, exhausted = s.partition("→")
    # 主级别：切到第一个全角/半角左括号前
    base = re.split(r"[（(]", main_part, maxsplit=1)[0].strip().upper()
    ex = None
    if exhausted:
        ex = re.split(r"[（(]", exhausted, maxsplit=1)[0].strip().upper()
        if ex not in LEVELS:
            errors.append("级别列 `→` 之后不是合法级别：%r" % (cell,))
            ex = None
    if base not in LEVELS:
        errors.append("级别列主级别不是合法级别：%r" % (cell,))
    return base, ex


# ---------- ① 解析 docs/error-codes.md ----------
md_rows = {}
md_order = []
cells_total = 0
cells_bad = 0
with open(MD, "r", encoding="utf-8") as f:
    for raw in f.read().splitlines():
        line = raw.strip()
        if not line.startswith("| NEMO-"):
            continue
        cells = [c.strip() for c in line.strip("|").split("|")]
        if len(cells) != 9:
            errors.append("码表列数不是 9：%r" % (raw,))
            continue
        code = cells[0].strip().strip("`")
        if not CODE_RE.match(code):
            errors.append("码不是 NEMO-<AREA>-<NNN>：%r" % (code,))
            continue
        if code in md_rows:
            errors.append("码表重复 code：%s" % code)
            continue
        for i, c in enumerate(cells):
            cells_total += 1
            if not c:
                cells_bad += 1
                errors.append("%s 第 %d 列为空" % (code, i + 1))
        level, exhausted = norm_level(cells[3])
        md_rows[code] = {
            "code": code,
            "level": level,
            "exhausted": exhausted,
            "user_msg": cells[4],
            "next_step": cells[5],
            "retryable": cells[6].startswith("✅"),
            "report": cells[7].startswith("是"),
            "event": cells[8].strip("`"),
            "ui_none": cells[4].startswith(UI_NONE_PREFIX),
        }
        md_order.append(code)

out["codes"] = len(md_rows)
out["cells_ok"] = cells_total - cells_bad

# ---------- ② 解析 src-tauri/src/log/error_codes.rs ----------
rs_text = open(RS, "r", encoding="utf-8").read()
# 只取常量定义（跳过文档注释与测试模块）
const_re = re.compile(
    r"pub const (\w+): ErrorDef = ErrorDef \{\s*"
    r'code: "([^"]+)",\s*'
    r"level: Level::(\w+),\s*"
    r"retry_exhausted_level: (None|Some\(Level::(\w+)\)),\s*"
    r'user_msg: "((?:[^"\\]|\\.)*)",\s*'
    r'next_step: "((?:[^"\\]|\\.)*)",\s*'
    r"retryable: (true|false),\s*"
    r"report: (true|false),\s*"
    r'event: "([^"]+)",\s*'
    r'ui: (None|Some\("([^"]+)"\)),\s*'
    r"subsystem: Subsystem::(\w+),\s*"
    r"\};",
    re.S,
)

def unescape(s):
    return json.loads('"' + s + '"')

rs_rows = {}
for m in const_re.finditer(rs_text):
    (name, code, level, ex_raw, ex_lvl, user_msg, next_step, retryable, report,
     event, ui_raw, ui_lvl, subsystem) = m.groups()
    if code in rs_rows:
        errors.append("error_codes.rs 重复 const code：%s" % code)
    rs_rows[code] = {
        "name": name,
        "code": code,
        "level": level,
        "exhausted": ex_lvl,
        "user_msg": unescape(user_msg),
        "next_step": unescape(next_step),
        "retryable": retryable == "true",
        "report": report == "true",
        "event": event,
        "ui": ui_lvl,  # None 或 Some("card") 里的 "card"
        "subsystem": subsystem,
    }

out["consts"] = len(rs_rows)

# 逐码逐字段比对
for code in md_order:
    r = md_rows[code]
    c = rs_rows.get(code)
    if c is None:
        errors.append("error_codes.rs 缺常量：%s" % code)
        continue
    # md 里的反引号是排版标记，Rust 常量里不带（生成时已剥）；级别 Rust 用 Title 写法
    r_user = r["user_msg"].replace("`", "")
    r_next = r["next_step"].replace("`", "")
    if c["level"].upper() != r["level"]:
        errors.append("%s 级别不一致：md=%s rs=%s" % (code, r["level"], c["level"]))
    rs_ex = c["exhausted"] or None
    rs_ex = rs_ex.upper() if rs_ex else None
    if rs_ex != r["exhausted"]:
        errors.append("%s 重试耗尽级别不一致：md=%s rs=%s" % (code, r["exhausted"], c["exhausted"]))
    if c["user_msg"] != r_user:
        errors.append("%s 用户可见文案不一致：md=%r rs=%r" % (code, r_user, c["user_msg"]))
    if c["next_step"] != r_next:
        errors.append("%s 恢复动作不一致：md=%r rs=%r" % (code, r_next, c["next_step"]))
    if c["retryable"] != r["retryable"]:
        errors.append("%s 可重试不一致：md=%s rs=%s" % (code, r["retryable"], c["retryable"]))
    if c["report"] != r["report"]:
        errors.append("%s 上报不一致：md=%s rs=%s" % (code, r["report"], c["report"]))
    if c["event"] != r["event"]:
        errors.append("%s event 不一致：md=%r rs=%r" % (code, r["event"], c["event"]))
    if r["ui_none"] and c["ui"] is not None:
        errors.append("%s 是 ui:none，但 rs ui=%r（应为 None）" % (code, c["ui"]))
    if (not r["ui_none"]) and c["ui"] is None:
        errors.append("%s 不是 ui:none，但 rs ui=None" % code)
    if not c["subsystem"]:
        errors.append("%s 缺 subsystem" % code)
for code in rs_rows:
    if code not in md_rows:
        errors.append("error_codes.rs 多出码表里没有的码：%s" % code)

ui_none_codes = [c for c in md_order if md_rows[c]["ui_none"]]
out["ui_none"] = len(ui_none_codes)
out["severity_normalized"] = sum(1 for c in md_order if md_rows[c]["level"] in LEVELS)

# ---------- ③ 解析 web/js/00-errors-text.js ----------
js_text = open(JS, "r", encoding="utf-8").read()
m = re.search(r"window\.NEMO_ERR_TEXT\s*=\s*(\{.*\})\s*;", js_text, re.S)
js_table = {}
if not m:
    errors.append("00-errors-text.js 找不到 window.NEMO_ERR_TEXT = {...};")
else:
    try:
        js_table = json.loads(m.group(1))
    except Exception as e:  # noqa: BLE001
        errors.append("00-errors-text.js 不是合法 JSON 对象：%s" % e)


def split_title_why(user_msg):
    if "——" in user_msg:
        a, b = user_msg.split("——", 1)
        return a.strip(), b.strip()
    return user_msg.strip(), ""


def split_next(recover):
    items = [x.strip() for x in recover.split("·") if x.strip()]
    return items or ["无"]


expected_keys = set()
for code in md_order:
    r = md_rows[code]
    if r["ui_none"]:
        if code in js_table:
            errors.append("%s 是 ui:none，不该出现在文案表里" % code)
        continue
    expected_keys.add(code)
    got = js_table.get(code)
    if got is None:
        errors.append("00-errors-text.js 缺条目：%s" % code)
        continue
    title, why = split_title_why(r["user_msg"])
    if got.get("title") != title:
        errors.append("%s title 不一致：md=%r js=%r" % (code, title, got.get("title")))
    if got.get("why") != why:
        errors.append("%s why 不一致：md=%r js=%r" % (code, why, got.get("why")))
    if got.get("next") != split_next(r["next_step"]):
        errors.append("%s next 不一致：md=%r js=%r" % (code, split_next(r["next_step"]), got.get("next")))
for code in js_table:
    if code not in expected_keys:
        errors.append("00-errors-text.js 多出条目：%s" % code)

# js-entries：码表里的每一条在 JS 侧都有交代（84 条条目 + 6 条 ui:none 明确跳过 = 90）
js_covered = len(js_table) + len(ui_none_codes)
out["js_entries"] = js_covered

print(
    "%d codes / %d consts / %d js-entries / severity_normalized=%d / ui_none=%d / cells_ok=%d"
    % (
        out.get("codes", 0),
        out.get("consts", 0),
        out.get("js_entries", 0),
        out.get("severity_normalized", 0),
        out.get("ui_none", 0),
        out.get("cells_ok", 0),
    )
)
print("（js: %d entries + %d ui:none skipped = %d covered）" % (len(js_table), len(ui_none_codes), js_covered))

if errors:
    print("FAIL: %d 处不一致" % len(errors))
    for e in errors[:40]:
        print("  - " + e)
    if len(errors) > 40:
        print("  … 还有 %d 条" % (len(errors) - 40))
    sys.exit(1)

print("OK: 三处一致（md ↔ error_codes.rs ↔ 00-errors-text.js）")
sys.exit(0)
PY
rc=$?

# 生成物必须是最新的（防止手改 00-errors-text.js 或改了码表忘重生成）
python3 "$ROOT/scripts/gen-errors-text.py" --check || rc=1

exit $rc
