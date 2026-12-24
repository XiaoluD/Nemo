#!/usr/bin/env bash
# 单测入口：node --test 跑 tools/test 下所有 *.test.js，再跑静态接线检查。
# 不依赖任何 npm 包，node >= 22 直接可用。发版前与 smoke 一起跑。
#
# 给 AI 的机器可读出口（GOALS 块，见 AGENTS.md「GOALS 读法」）：
#   末尾固定打印 `goal <n> label="<闸门>" cmd="<复现命令>" hint="<去哪看/怎么修>"` 若干行，
#   最后一行 `VERDICT: PASS` 或 `VERDICT: FAIL open=<n>`。读法：grep '^goal \|^VERDICT'。
#   逐条消掉 → 重跑本脚本 → 直到 VERDICT: PASS。退出码仍是唯一判绿依据，VERDICT 与退出码恒一致。
set -uo pipefail
cd "$(dirname "$0")/../.."

FAIL=0

# ── GOALS 累加器（bash 3.2 无关联数组：编号数组 + 计数器；别改回 ${#ARR[@]}，空数组 + set -u 在 3.2 会炸）──
GOAL_N=0
GOAL_LABEL=(); GOAL_CMD=()
record_goal() { GOAL_LABEL[$GOAL_N]="$1"; GOAL_CMD[$GOAL_N]="$2"; GOAL_N=$((GOAL_N + 1)); }
# gate <label> <cmd...>：跑闸门，失败则记 FAIL + 一条 goal（不改闸门自身输出与退出码）
gate() {
  local label="$1"; shift
  "$@"; local rc=$?
  if [ $rc -ne 0 ]; then FAIL=1; record_goal "$label" "$*"; fi
  return $rc
}
hint_for() { # hint_for <label> → 去哪看 / 怎么修（一行纯文本）
  case "$1" in
    *"tools/test/*.test.js"*) echo "先单跑失败的那一个：node --test tools/test/<file>.test.js 看断言；TZ 固定 Asia/Shanghai，但用例本身必须与 TZ 无关" ;;
    *coupling.js*)   echo "文件级双向依赖应为 0 对：看它打印的依赖对，按 layering 拆回去（docs/architecture.md / validation-map.md §2.5）" ;;
    *fn-coupling.js*) echo "函数级调用环只允许白名单（脚本内 WHITE/白名单表，写明原因）；新环先拆再谈放行" ;;
    *menu-wiring.js*) echo "菜单三步法：src-tauri/src/menu.rs ↔ web/js 的 cmds.on 登记 ↔ hotkeys.rs 的 CMD_KEYS；缺一 = 菜单能点但什么都不发生" ;;
    *menu-native.js*) echo "macOS 编辑菜单（⌘C/⌘V/⌘X/⌘A）动作登记缺失 → 输入框粘不进去" ;;
    *tokens.lint*)   echo "DESIGN.md 档位 ratchet（只许少不许多）：读它打印的结论行；色值/档位只许从 theme.css 与 token 取" ;;
    *b-visual.lint*) echo "web-next/src 的 .vue Tailwind 任意值：档外字号 / 圆角 / 裸 hex，改回 token 或档内值" ;;
    *icons.lint*)    echo "字符不许当图标：换成 ICON_PATHS 图标或模板内联 <svg class=\"ico\">，要保留的字符进白名单并写理由" ;;
    *)               echo "看上方该步骤的失败输出；修完重跑 bash tools/test/run.sh" ;;
  esac
}

# 时区固定为 Asia/Shanghai（2026-12-08）：产品面向中国用户，EPG XMLTV 时间戳常带 +0800，
# catchup 回看参数也按北京时间拼。GitHub Actions runner 默认 UTC。
# ⚠️ 但**不要依赖这个变量**：2026-12-09 实测 Windows runner 上 `export TZ` 对 node 不生效，
# 两例涉时区的用例照样红。测试本身必须与 TZ 无关（断墙钟字段/本地格式化，不写死某个时区的
# 期望串），这里设它只是让本地跑起来与产品环境一致。
export TZ=Asia/Shanghai

# 1) 纯函数与分层契约
#    其中 livekit-token.test.js 会动态 import server 侧的 ESM（worker.mjs）跑签发契约
node --test tools/test/*.test.js || { FAIL=1; record_goal "tools/test/*.test.js（node --test）" "node --test tools/test/*.test.js"; }

# 2) 菜单接线：menu.rs 的每个菜单动作都要有 cmds.on 登记（或由 handle_native 处理）。
#    漏了不会报错，只会「菜单能点、什么都不发生」，只能靠静态比对发现。
echo
echo "== 文件级耦合（双向依赖应为 0 对）"
gate "coupling.js（文件级耦合）" node tools/test/coupling.js
echo
echo "== 函数级调用环（只允许白名单）"
gate "fn-coupling.js（函数级调用环）" node tools/test/fn-coupling.js
echo
echo "== 菜单接线（menu.rs ↔ web/js 命令登记）"
gate "menu-wiring.js（菜单接线）" node tools/test/menu-wiring.js
echo
echo "== 原生编辑菜单（macOS ⌘C/⌘V/⌘X/⌘A 走菜单栏动作，缺了输入框粘不进去）"
gate "menu-native.js（原生编辑菜单）" node tools/test/menu-native.js
echo
echo "== 词汇表静态闸门（DESIGN.md 档位 ratchet）"
gate "tokens.lint.js（词汇表闸门）" node tools/test/tokens.lint.js

# 3) B 版（web-next）：同一份档位，扫 .vue 里的 Tailwind 任意值
echo
echo "== B 版词汇表闸门（web-next/src）"
gate "b-visual.lint.js（B 版词汇表闸门）" node tools/test/b-visual.lint.js
echo
echo "== 图标字形闸门（字符不许当图标用）"
gate "icons.lint.js（图标字形闸门）" node tools/test/icons.lint.js

echo
echo "———— GOALS（机器可读；grep '^goal \\|^VERDICT'）————————————"
if [ "$GOAL_N" -eq 0 ]; then
  echo "VERDICT: PASS"
  exit 0
fi
i=0
while [ "$i" -lt "$GOAL_N" ]; do
  printf 'goal %d label="%s" cmd="%s" hint="%s"\n' \
    "$((i + 1))" "${GOAL_LABEL[$i]}" "${GOAL_CMD[$i]}" "$(hint_for "${GOAL_LABEL[$i]}")"
  i=$((i + 1))
done
printf 'VERDICT: FAIL open=%d\n' "$GOAL_N"
exit 1
