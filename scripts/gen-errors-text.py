#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""从错误码注册表（docs/error-codes.md）生成网页文案表 web/js/00-errors-text.js。

用法：
    python3 scripts/gen-errors-text.py [--md docs/error-codes.md] [--out web/js/00-errors-text.js]

形状（前端按这个读，改形状 = 断前端）：
    window.NEMO_ERR_TEXT = {
      "NEMO-MPV-101": { "title": "…", "why": "…", "next": ["重试", "换台"] },
      …
    };

规则（与 error-codes.md「统计与校验」一致）：
  * 用户可见文案以「（不弹界面」开头的行（ui: none，共 6 条）**不生成**；
  * title = 用户可见文案按「——」前半段；没有「——」时整句作 title、why 为空串；
  * why   = 「——」后半段；
  * next  = 恢复动作按「 · 」拆成数组（「无」单独成一项）；
  * 不写任何条件分支（分支行为在实现里，见 AI-603 的说明）。

本脚本零依赖（只用标准库）。它只写生成物，不校验码表 —— 校验由
scripts/check-error-codes.sh 负责（三处一致：md ↔ error_codes.rs ↔ 本生成物）。
"""
import argparse
import json
import os
import re
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
DEFAULT_MD = os.path.join(ROOT, "docs", "error-codes.md")
DEFAULT_OUT = os.path.join(ROOT, "web", "js", "00-errors-text.js")

CODE_RE = re.compile(r"^NEMO-[A-Z]{2,3}-\d{3}$")
UI_NONE_PREFIX = "（不弹界面"
DASH = "——"


def parse_rows(md_text):
    """解析注册表里的 90 行：返回 [{code, user_msg, recover, ...}]（按出现顺序）。"""
    rows = []
    for raw in md_text.splitlines():
        line = raw.strip()
        if not line.startswith("| NEMO-"):
            continue
        cells = [c.strip() for c in line.strip("|").split("|")]
        if len(cells) < 9:
            raise ValueError("码表列数不足 9：%r" % (raw,))
        code = cells[0]
        if not CODE_RE.match(code):
            raise ValueError("码不是 NEMO-<AREA>-<NNN> 形态：%r" % (code,))
        rows.append({
            "code": code,
            "area": cells[1],
            "level": cells[3],
            "user_msg": cells[4],
            "recover": cells[5],
            "retry": cells[6],
            "report": cells[7],
            "event": cells[8],
        })
    return rows


def split_title_why(user_msg):
    if DASH in user_msg:
        title, why = user_msg.split(DASH, 1)
        return title.strip(), why.strip()
    return user_msg.strip(), ""


def split_next(recover):
    items = [x.strip() for x in recover.split("·")]
    items = [x for x in items if x]
    return items if items else ["无"]


def build_text_table(rows):
    """返回 ({'NEMO-xxx': {title, why, next}}, skipped_codes)。"""
    table = {}
    skipped = []
    for r in rows:
        if not r["user_msg"]:
            raise ValueError("%s 用户可见文案为空（九列缺一不可）" % r["code"])
        if not r["recover"]:
            raise ValueError("%s 恢复动作为空（九列缺一不可）" % r["code"])
        if r["user_msg"].startswith(UI_NONE_PREFIX):
            skipped.append(r["code"])
            continue
        if r["code"] in table:
            raise ValueError("重复的 code：%s" % r["code"])
        title, why = split_title_why(r["user_msg"])
        table[r["code"]] = {"title": title, "why": why, "next": split_next(r["recover"])}
    return table, skipped


def render_js(table):
    body = json.dumps(table, ensure_ascii=False, indent=2)
    lines = [
        "/* 生成物，勿手改 —— 源：docs/error-codes.md；生成器：scripts/gen-errors-text.py */",
        "/* 改文案：改 docs/error-codes.md 后重跑 `python3 scripts/gen-errors-text.py` */",
        "/* 校验：bash scripts/check-error-codes.sh（md ↔ error_codes.rs ↔ 本文件三处一致） */",
        "window.NEMO_ERR_TEXT = " + body + ";",
        "",
    ]
    return "\n".join(lines)


def main(argv=None):
    ap = argparse.ArgumentParser(description="从 error-codes.md 生成 web/js/00-errors-text.js")
    ap.add_argument("--md", default=DEFAULT_MD, help="错误码注册表路径（默认 docs/error-codes.md）")
    ap.add_argument("--out", default=DEFAULT_OUT, help="输出 JS 路径（默认 web/js/00-errors-text.js）")
    ap.add_argument("--check", action="store_true", help="只比对不改文件：不一致退出 1")
    args = ap.parse_args(argv)

    with open(args.md, "r", encoding="utf-8") as f:
        rows = parse_rows(f.read())
    table, skipped = build_text_table(rows)
    js = render_js(table)

    if args.check:
        try:
            cur = open(args.out, "r", encoding="utf-8").read()
        except OSError:
            print("missing: %s" % args.out)
            return 1
        if cur != js:
            print("out-of-date: %s（重跑 scripts/gen-errors-text.py）" % args.out)
            return 1
        print("js-entries=%d ui_none=%d up-to-date" % (len(table), len(skipped)))
        return 0

    with open(args.out, "w", encoding="utf-8") as f:
        f.write(js)
    print("wrote %s（%d entries, skipped ui:none %d）" % (args.out, len(table), len(skipped)))
    return 0


if __name__ == "__main__":
    sys.exit(main())
