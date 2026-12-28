#!/usr/bin/env bash
# 「第三层闸门」的可在任何机器上跑的子集：自起静态服务 + 无头 Chrome。
#
# 与 run-all.sh 的分工（两份清单刻意不合并）：
#   run-all.sh  连真 App（127.0.0.1:39107），覆盖依赖原生能力的用例：watch-*（要 ECS
#               LiveKit）、mpv 画面、录像、自更新装包。
#   run-web.sh  自己起静态服务，覆盖**纯前端契约**：结构 / 计算样式 / 响应式 / 对比度 /
#               焦点环 / 抽屉开关。这些恰好是改得最频繁、又最容易静默回归的部分。
#
# 用法:
#   bash tools/smoke/run-web.sh              # 全部
#   PORT=39198 bash tools/smoke/run-web.sh   # 换端口（默认 39199）
#   bash tools/smoke/run-web.sh --list       # 只看清单
#
# 依赖：playwright-core（仓库根 `npm i --no-save playwright-core` 或全局安装都行）
#       + 系统 Chrome（没有时回落 playwright 自带内核，见 pw-launch.js 说明）
set -uo pipefail
cd "$(dirname "$0")/../.."

PORT="${PORT:-39199}"
BASE="http://127.0.0.1:$PORT"
FAIL=0
FAILED=()

# 脚本一律从这两个变量取地址：有的脚本读 argv[2]、有的读 argv 末位、drawer-hidden 只读
# 环境变量（2026-12-12 首次进 CI 就因为它写死 39107 而 ERR_CONNECTION_REFUSED）。
export NEMO_BASE="$BASE"
export NEMO_URL="$BASE/index.html"

# 清单：实测于 2026-12-12 全部通过（macOS + 系统 Chrome，静态服务，无原生桥）
SCRIPTS=(
  "health"
  "app-update"
  "update-dialog"
  "buttons"
  "topbar"
  "topbar-style"
  # 预览栏（顶栏下 92px，四个视图态出现；2026-12-28）
  "preview-bar"
  "sidebar"
  "sidebar-race"
  "stage"
  # 2026-12-17：播放栏真实鼠标点击 —— 点一次暂停 = 两条 mpv pause（暂停又恢复）的事故回归
  "playbar-click"
  "fullscreen-native"
  "drawers-shape"
  "drawer-hidden"
  "drawer-probe"
  "layer-probe"
  "chan-card"
  # 2026-12-18：频道行「选中态 = 正在播放」——点行后按 ↑/↓ 换台，焦点要跟着播放行走
  "chan-select-sync"
  "ai-protocol"
  "guide-workspace"
  "book-tick"
  "playback-failover"
  "rec-bridge"
  "stream-info"
  "rail-manage"
  # 可选主题：深色 focus / 卡片 card / 影院 cinema + 第 5 个 TV 十尺模式（2026-12-17）
  "layout-themes"
  "tv-mode"
  "responsive"
  "contrast --deep"
  "focus-ring --deep"
)

# 视觉快照（face-style）**不放进可移植清单**。它比的是仓库里 tools/test/fixtures/
# face-style-*.json 这份基线，而基线是在某台机器上抓的：卡片高度、文本宽度都由字体撑出来，
# 换一台机器（runner 上字体度量不同）同一个 commit 会刷出上千条差异 —— 2026-12-12 首次进 CI
# 实测：本机 0 处差异、runner 上 rail 一项就整版变高（53→60px）。这类比对只在「同一台机器
# 上前后两份代码」之间有意义（`--against <url>` 才是它的正确用法）。
#   本地全量：bash tools/smoke/run-web.sh            （默认跑，别让它彻底失守）
#   CI：      SMOKE_VISUAL=0 bash tools/smoke/run-web.sh
VISUAL=(
  "face-style --face rail"
  "face-style --face now"
  "face-style --face drawers"
  "face-style --face stage"
  "face-style --face chrome"
)
if [ "${SMOKE_VISUAL:-1}" = "1" ]; then
  SCRIPTS+=("${VISUAL[@]}")
else
  echo "== 跳过 ${#VISUAL[@]} 项视觉快照（SMOKE_VISUAL=0，跨机器字体差异不可比）"
fi

if [[ "${1:-}" == "--list" ]]; then
  printf '%s\n' "${SCRIPTS[@]}"
  exit 0
fi

# 端口被别人占着就退出。这条不是洁癖：踩过一次 39108 上跑着另一个 python 服务
# （根目录有 index.html、子目录全 404），表现成「Vue 没加载、UI 全红」，
# 排查半小时才发现测的不是自己的服务。
if curl -s -o /dev/null --max-time 1 "$BASE/" 2>/dev/null; then
  echo "端口 $PORT 已被占用（可能是另一个静态服务或真 App）。换一个："
  echo "  PORT=39198 bash tools/smoke/run-web.sh"
  exit 2
fi

python3 -m http.server "$PORT" --bind 127.0.0.1 --directory "$PWD/web" >/tmp/nemo-smoke-web.log 2>&1 &
SRV=$!
trap 'kill $SRV 2>/dev/null' EXIT

# 就绪自检必须抽样到子目录：只有 /index.html 返回 200 恰恰是「连到别人服务」的特征
READY=0
for _ in $(seq 1 60); do
  if [ "$(curl -s -o /dev/null -w '%{http_code}' --max-time 1 "$BASE/js/00-config.js")" = "200" ] \
     && [ "$(curl -s -o /dev/null -w '%{http_code}' --max-time 1 "$BASE/vendor/b-topbar.js")" = "200" ]; then
    READY=1; break
  fi
  sleep 0.25
done
if [ "$READY" != "1" ]; then
  echo "静态服务没起来（$BASE/js/00-config.js 非 200），日志："
  tail -20 /tmp/nemo-smoke-web.log 2>/dev/null
  exit 3
fi

echo "== 静态服务 ${BASE}（目录 web/）"
for entry in "${SCRIPTS[@]}"; do
  # shellcheck disable=SC2086
  set -- $entry
  script="tools/smoke/$1.js"; shift
  printf '\n== smoke/%s %s\n' "$(basename "$script")" "$*"
  if node "$script" "$@" "$BASE"; then
    :
  else
    FAIL=1
    FAILED+=("$entry")
  fi
done

if [ "$FAIL" -ne 0 ]; then
  echo
  echo "RUN-WEB: FAIL（${#FAILED[@]} 项）"
  printf '  - %s\n' "${FAILED[@]}"
  exit 1
fi
echo
echo "RUN-WEB: OK（${#SCRIPTS[@]} 项）"
