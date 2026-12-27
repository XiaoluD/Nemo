#!/usr/bin/env bash
# L4（真机壳）冒烟：把 debug 二进制包成一个 .app 上屏，然后用「系统看得见的事实」验收。
#
# 为什么非要包成 .app：
#   直接跑 GUI 二进制不会注册到 WindowServer，窗口永远不上屏。`open` 走 LaunchServices
#   才拿得到窗口 —— 这条也是「我这里明明跑起来了、你那就是看不到」的根因。
#
# 为什么判据都从**进程外**取：
#   WebView 里没有网络面板、没有控制台，网页层自己说「我好了」不算证据。所以这里只看
#   三样外部事实：本地端口上的 HTTP 响应、进程的连接表、应用自己落盘的 tick.log。
#
# 用法:
#   bash tools/smoke/tauri-shell.sh                # 构建 + 打包 + 上屏 + 验收
#   bash tools/smoke/tauri-shell.sh --no-build     # 复用现有二进制
#   bash tools/smoke/tauri-shell.sh --keep         # 跑完不退出应用（手工接着看）
#   bash tools/smoke/tauri-shell.sh --fs-probe     # 额外验一次「全屏进→出」的完整链路（+40~70s）
#   bash tools/smoke/tauri-shell.sh --hotkey-test  # 额外验整张 ⌘ 键表（造事件，会真的触发动作）
#   bash tools/smoke/tauri-shell.sh --rec-probe    # 额外真录 6 秒并验「.ts → .mp4」转封装
#   bash tools/smoke/tauri-shell.sh --play-probe   # 额外真播一路，验画质档位真的落到内核（联网）
#   NEMO_OPEN_TEST=1 bash tools/smoke/tauri-shell.sh   # 额外真开一次 IINA
set -uo pipefail
cd "$(dirname "$0")/../.."

ROOT="$(pwd)"
APP="/tmp/NemoDev.app"
BIN="src-tauri/target/debug/nemo"
DATA="$HOME/Library/Application Support/top.wusi321.nemo/tick.log"
PORT=39107
BUILD=1
KEEP=0
FS_PROBE=0
HOTKEY_TEST=0
REC_PROBE=0
for a in "$@"; do
  case "$a" in
    --no-build) BUILD=0 ;;
    --keep) KEEP=1 ;;
    # 全屏往返探针（2026-12-13 加）。默认不开：它要等两条真实的全屏动画，
    # 一轮多花 40~70 秒，普通冒烟没必要陪跑。开法就是加这个参数。
    --fs-probe) FS_PROBE=1 ;;
    # ⌘ 键表自检（2026-12-13 加）。同样默认不开：它会真的触发动作
    # （暂停、开抽屉、加音量），是"功能测试"不是"冒烟"。开法：--hotkey-test。
    --hotkey-test) HOTKEY_TEST=1 ;;
    # 录制全链路（2026-12-14 加）。会真录 6 秒再转封装，产出落进录制目录后自动删掉。
    # 需要一个本地样本：默认取录制目录里最新的 .ts，也可以用 NEMO_REC_SAMPLE 指定。
    --rec-probe) REC_PROBE=1 ;;
    # 真播一路 + 画质档位回读（2026-12-14 加）。要联网（走本地中继拉 CCTV1）。
    --play-probe) PLAY_PROBE=1 ;;
    *) echo "未知参数：$a" >&2; exit 2 ;;
  esac
done
PLAY_PROBE=${PLAY_PROBE:-0}

PASS=0
FAIL=0
ok()   { PASS=$((PASS+1)); printf '  \033[32m✓\033[0m %s\n' "$1"; }
bad()  { FAIL=$((FAIL+1)); printf '  \033[31m✗\033[0m %s\n' "$1"; }
step() { printf '\n== %s\n' "$1"; }

# ---------- 1. 构建与打包 ----------
step "构建"
if [ "$BUILD" = 1 ]; then
  export PATH="$HOME/.cargo/bin:$PATH"
  if cargo build --manifest-path src-tauri/Cargo.toml 2>&1 | tail -3; then :; fi
  [ -x "$BIN" ] || { echo "构建失败：找不到 $BIN" >&2; exit 1; }
fi
ok "二进制就位（$(du -h "$BIN" | cut -f1)）"

step "打包 .app"
pkill -f "MacOS/nemo" 2>/dev/null
sleep 1
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS"
cp "$BIN" "$APP/Contents/MacOS/nemo"
cat > "$APP/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>小丑鱼</string>
  <key>CFBundleDisplayName</key><string>小丑鱼</string>
  <key>CFBundleIdentifier</key><string>top.wusi321.nemo.dev</string>
  <key>CFBundleExecutable</key><string>nemo</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>1.9.11</string>
  <key>CFBundleVersion</key><string>1.9.11</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
</dict>
</plist>
PLIST
# 自定义键（麦克风/摄像头用途、ATS、GitHubRepo…）从 src-tauri/Info.plist 合并进来，
# **不在这段 heredoc 里再抄一份**。上面这份手工 plist 只是为了让冒烟能上屏，
# 真正被 `tauri build` 使用的是 src-tauri/Info.plist；两份若各写一遍，
# 迟早一处改了另一处没跟上 —— 这份脚本里已经有两个断言栽在"两处同步"上
# （菜单顶层个数、全屏判据）。PlistBuddy 的 Merge 直接吃单一真源，同步问题从根上没了。
if [ -f src-tauri/Info.plist ]; then
  if /usr/libexec/PlistBuddy -c "Merge src-tauri/Info.plist" "$APP/Contents/Info.plist" >/dev/null 2>&1; then
    ok "Info.plist 已合并 src-tauri/Info.plist"
  else
    bad "Info.plist 合并失败（PlistBuddy Merge 出错）"
  fi
else
  bad "缺 src-tauri/Info.plist（媒体权限/ATS 声明会全部丢失）"
fi
# 合并之后立刻逐键验收。缺麦克风/摄像头声明不是"少个弹窗"，是**一点就崩进程**
# （TCC 对未声明用途的媒体权限直接 SIGABRT），所以不能只看 Merge 有没有报错。
PL_MISS=""
for k in NSMicrophoneUsageDescription NSCameraUsageDescription NSAppTransportSecurity GitHubRepo; do
  /usr/libexec/PlistBuddy -c "Print :$k" "$APP/Contents/Info.plist" >/dev/null 2>&1 || PL_MISS="$PL_MISS $k"
done
if [ -z "$PL_MISS" ]; then
  ok "产物 Info.plist 关键声明齐全（麦克风/摄像头/ATS/GitHubRepo）"
else
  bad "产物 Info.plist 缺：$PL_MISS"
fi
# ---- 补内嵌内核的 Frameworks（libmpv + 依赖 dylib）----
# 不补的后果（2026-12-17 18:03 踩坑）：本脚本 `rm -rf $APP` 重建时只放二进制与 plist，
# 新进程 `mpv::available()` = `ffi::load()` 全路径（bundle Frameworks / ~/.nemo / homebrew）
# 都找不到 libmpv → `embedded=false` → 网页 `hasEmbeddedPlayer=false` 退化成 <video>：
# 原生壳里画面区**镂空透明**（webview 透明且 mpv 没画面），TV 预览报「这个源播不了
# MEDIA_ERR_SRC_NOT_SUPPORTED」。这不是可选的调试件，是功能依赖，必须在签名前补齐。
# 来源优先级：正式 bundle 的最新构建 → /Applications/小丑鱼.app。
FM_SRC=""
for d in "src-tauri/target/release/bundle/macos/小丑鱼.app/Contents/Frameworks" "/Applications/小丑鱼.app/Contents/Frameworks"; do
  if [ -f "$d/libmpv.2.dylib" ]; then FM_SRC="$d"; break; fi
done
if [ -n "$FM_SRC" ]; then
  mkdir -p "$APP/Contents/Frameworks"
  cp -R "$FM_SRC/." "$APP/Contents/Frameworks/"
  ok "Frameworks 已补齐（libmpv ← ${FM_SRC}）"
else
  bad "未找到 libmpv 的 Frameworks（dev 壳会没有内嵌内核：原生壳里画面镂空、只剩 <video> 报错）"
fi
# ad-hoc 签名：不签名时某些 macOS 版本上 launchd 会直接拒载
codesign --force --deep -s - "$APP" >/dev/null 2>&1 && ok "ad-hoc 签名完成" || bad "签名失败（可能仍可运行）"

# ---------- 2. 上屏 ----------
step "上屏"
BEFORE=$(wc -l < "$DATA" 2>/dev/null || echo 0)
if [ "$FS_PROBE" = 1 ] || [ "$HOTKEY_TEST" = 1 ] || [ "$REC_PROBE" = 1 ] || [ "$PLAY_PROBE" = 1 ]; then
  # LaunchServices 不给 GUI 进程传环境变量，点按钮也没法脚本化（System Events 要
  # 辅助功能授权，本机实测 -10004），所以探针参数走这个文件（见 main.rs 的 smoke_param）。
  # 用「先清空再逐条追加」：之前是覆盖写，两个探针一起开就会互相抹掉。
  : > /tmp/kt-smoke.env
  if [ "$FS_PROBE" = 1 ]; then printf 'NEMO_SMOKE_FS=6\n' >> /tmp/kt-smoke.env; fi
  if [ "$HOTKEY_TEST" = 1 ]; then printf 'NEMO_SMOKE_HOTKEY=1\n' >> /tmp/kt-smoke.env; fi
  if [ "$PLAY_PROBE" = 1 ]; then
    # 直接给本地中继地址：这条链路本身也是播放路径的一部分（网页拿到的就是它）
    printf 'NEMO_SMOKE_SWITCH=http://127.0.0.1:%s/ysp/cctv1.m3u8\n' "$PORT" >> /tmp/kt-smoke.env
    printf 'NEMO_SMOKE_SWITCH_DELAY=6\n' >> /tmp/kt-smoke.env
  fi
  if [ "$REC_PROBE" = 1 ]; then
    # 录制的源用一段**真实 MPEG-TS**。为什么不现造：`stream-record` 是字节级落盘，
    # 源必须是真容器，否则录出来的东西连 ffprobe 都不认，验不了转封装。
    SAMPLE="${NEMO_REC_SAMPLE:-$(ls -t "$HOME/Movies/Nemo"/*.ts 2>/dev/null | head -1)}"
    if [ -n "$SAMPLE" ] && [ -f "$SAMPLE" ]; then
      cp "$SAMPLE" /tmp/kt-rec-sample.ts
      ( python3 -m http.server 8099 --bind 127.0.0.1 --directory /tmp >/tmp/kt-rec-srv.log 2>&1 & )
      sleep 1
      if [ "$(curl -s -o /dev/null -w '%{http_code}' --max-time 3 http://127.0.0.1:8099/kt-rec-sample.ts)" = 200 ]; then
        ok "录制样本已就绪（$(du -h /tmp/kt-rec-sample.ts | cut -f1)，取自 $(basename "$SAMPLE")）"
        printf 'NEMO_SMOKE_REC=http://127.0.0.1:8099/kt-rec-sample.ts\n' >> /tmp/kt-smoke.env
        printf 'NEMO_SMOKE_REC_SECS=6\n' >> /tmp/kt-smoke.env
      else
        bad "样本服务起不来（8099 端口），--rec-probe 会空跑"
      fi
    else
      bad "找不到 .ts 样本：设 NEMO_REC_SAMPLE=<文件>，或先随便录一段"
    fi
  fi
fi
# 日志体系探针（P1）：**无条件**挂上（不依赖上面几个 --xxx-probe），因为下面「壳内自检」里
# 第 ③ 条断言每次都要核一个真机导出的诊断包（见 main.rs 的 spawn_diag_probe）。
# 信道是**专用**文件 /tmp/kt-diag-probe（不是通用的 kt-smoke.env）：那个文件被中断的
# 冒烟残留时，正常启动会「悄悄在 ~/Downloads 导一个包」；main.rs 的 diag_probe_requested
# 要求这个文件内容为 NEMO_SMOKE_DIAG=1 且 120 秒内写过，读完即删（QA A-10）。
printf 'NEMO_SMOKE_DIAG=1\n' > /tmp/kt-diag-probe
open -n "$APP" || { echo "open 失败" >&2; exit 1; }

PORT_OK=0
for _ in $(seq 1 40); do
  if lsof -nP -iTCP:$PORT -sTCP:LISTEN >/dev/null 2>&1; then PORT_OK=1; break; fi
  sleep 0.25
done
[ "$PORT_OK" = 1 ] && ok "静态服务已监听 127.0.0.1:$PORT" || bad "10 秒内没等到端口 $PORT"

# 注意匹配串用「MacOS/nemo」而不是整个 $APP 路径：/tmp 在进程列表里是 /private/tmp，
# 带前缀匹配会一个都找不到。另外变量一律写成 ${PID} —— macOS 自带的是 bash 3.2，
# `$PID）` 这种「变量紧贴中文全角括号」它会把括号的字节吃进变量名，报 unbound variable。
PID=$(pgrep -f "MacOS/nemo" | head -1)
[ -n "${PID}" ] && ok "进程在跑（pid ${PID}）" || bad "进程没起来"

WINDOWS=$(swift tools/smoke/winlist.swift 小丑鱼 2>/dev/null | grep -c "layer=0" || true)
[ "${WINDOWS:-0}" -ge 1 ] && ok "窗口已在屏幕上（L0 层，$(swift tools/smoke/winlist.swift 小丑鱼 2>/dev/null | head -1 | sed 's/.*size=/size=/')）" \
  || bad "屏幕上找不到窗口（沙箱里直接跑二进制就会这样）"

# ---------- 3. 壳内自检（tick.log） ----------
step "壳内自检"
sleep 2
NEW=$(tail -n +"$((BEFORE+1))" "$DATA" 2>/dev/null || true)
if echo "$NEW" | grep -q "\[selftest\] tauri ipc ok"; then
  ok "IPC 通（[selftest] tauri ipc ok 已落盘）"
else
  bad "没看到 IPC 自检落盘：invoke 可能被 ACL 拒了"
fi

# 键盘兜底装没装上。这一行是「⌃⌘F 没反应」这类反馈的唯一先决条件：
# 没这行就说明监视器压根没挂上（多半是拿不到 NSWindow），后面怎么查键表都是白费。
if echo "$NEW" | grep -q "\[hotkey\] 键盘兜底已装"; then
  ok "键盘兜底已装（NSEvent 本地监视器）"
else
  bad "键盘兜底没装上：⌘ 快捷键与裸键兜底全部不会生效"
  echo "$NEW" | grep "\[hotkey\]" | sed 's/^/      /'
fi

# 窗口位置记忆。原版靠 setFrameAutosaveName 一行，这里同一行 ——
# 「已启用」才说明 AppKit 真的接了这个名字（返回 NO 时窗口位置不会被记住，且不会报错）。
if echo "$NEW" | grep -q '\[window\] setFrameAutosaveName("NemoMainWindow") → 已启用'; then
  ok "窗口位置/大小记忆已启用（setFrameAutosaveName）"
else
  WLINE=$(echo "$NEW" | grep "\[window\]" | head -1)
  bad "窗口位置记忆未生效：${WLINE:-没有任何 [window] 行}"
fi
MENU=$(echo "$NEW" | grep -o "\[menu\] 顶层=.*" | head -1)
if [ -n "$MENU" ]; then
  # 顶层必须与 Swift 版 `buildMenu()` 一字不差 —— 多一个少一个都算回归。
  #
  # 这道断言 2026-12-13 一天之内错过两次，记下来免得再犯：
  #   第一次：用户要求删「编辑」组，我按 6 个改了它；
  #   第二次：我凭印象加了个「窗口」组（注释里还写"原版是 7 个"），断言又跟着改成 7。
  #   真相是原版一直就是 6 个 —— 重读 buildMenu() 数出来的。
  # 两次都是同一个病因：拿"一般 macOS 应用该有什么"代替读源码。
  # 所以这里不做"个数"断言，只钉**完整序列**：6 个名字按顺序都在，才通过。
  case "$MENU" in
    *小丑鱼/播放/任务/外观/高级/关于*)
      ok "菜单顶层与菜单 V2 一致：${MENU#\[menu\] 顶层=}" ;;
    *)
      bad "菜单顶层与菜单 V2 不一致（应为 小丑鱼/播放/任务/外观/高级/关于，6 组）：$MENU" ;;
  esac
else
  bad "没有菜单自述行（menu::install 可能没跑）"
fi

# 结构自述：这几项都是「原版有、迁移时丢过/摊平过」的，逐项钉住
STRUCT=$(echo "$NEW" | grep -o "\[menu\] 结构=.*" | head -1)
if [ -n "$STRUCT" ]; then
  MISS=""
  case "$STRUCT" in *"画质增强{"*) ;; *) MISS="$MISS 画质增强子菜单";; esac
  case "$STRUCT" in *"睡眠定时{"*) ;; *) MISS="$MISS 睡眠定时子菜单";; esac
  case "$STRUCT" in *"主题{"*) ;; *) MISS="$MISS 主题子菜单";; esac
  case "$STRUCT" in *"频道列表密度{"*) ;; *) MISS="$MISS 频道列表密度子菜单";; esac
  case "$STRUCT" in *"复制当前频道直链"*) ;; *) MISS="$MISS 复制当前频道直链";; esac
  case "$STRUCT" in *"在浏览器打开当前直链"*) ;; *) MISS="$MISS 浏览器打开直链";; esac
  case "$STRUCT" in *"全屏"*) ;; *) MISS="$MISS 全屏";; esac
  case "$STRUCT" in *"打开录制文件夹"*) ;; *) MISS="$MISS 打开录制文件夹";; esac
  # 菜单 V2（2026-12-17）：外观三子菜单 + 任务两个子菜单 + 按名称排序
  case "$STRUCT" in *"配色{"*) ;; *) MISS="$MISS 配色子菜单";; esac
  case "$STRUCT" in *"明暗{"*) ;; *) MISS="$MISS 明暗子菜单";; esac
  case "$STRUCT" in *"录制默认时长{"*) ;; *) MISS="$MISS 录制默认时长子菜单";; esac
  case "$STRUCT" in *"开播前提醒{"*) ;; *) MISS="$MISS 开播前提醒子菜单";; esac
  case "$STRUCT" in *"按名称排序"*) ;; *) MISS="$MISS 按名称排序";; esac
  case "$STRUCT" in *"检查更新…"*) ;; *) MISS="$MISS 检查更新";; esac
  case "$STRUCT" in *"键盘快捷键…"*) ;; *) MISS="$MISS 键盘快捷键";; esac
  # 反向断言：**不该有**「窗口」组（原版没有，2026-12-13 已删）。
  # 上一条只钉"该有的都在"，钉不住"多出来的"—— 我这一天正好栽在"多"上。
  case "$STRUCT" in *"窗口{"*) MISS="$MISS 多出来的窗口组（原版没有）";; esac
  if [ -z "$MISS" ]; then
    ok "菜单结构关键项齐全（主题/配色/明暗/密度/画质/睡眠/录制时长/提醒 + 直链/浏览器 + 全屏 + 录制文件夹，且无多余组）"
  else
    bad "菜单结构缺：$MISS"
    echo "     结构自述：$STRUCT"
  fi
  # 画质增强必须带勾（用户 2026-12-13 指定）：子菜单里至少一个 ✓
  case "$STRUCT" in
    *"画质增强{"*"✓"*) ok "画质增强带勾（✓ 标出当前档位）" ;;
    *) bad "画质增强没有勾：$STRUCT" ;;
  esac
  # 编辑组已按用户要求删除；它一旦回来就是有人改回去了。
  # 注意文案：早期这里写的是「⌘V 粘贴能力随之放弃」—— 那句在 2026-12-13 键盘兜底
  # 补上之后就不成立了。⌘C/⌘V/⌘X/⌘A 现在由 hotkeys.rs 用
  # `[NSApp sendAction:to:nil from:nil]` 转发（等价于原版 EditingWebView 的做法），
  # 不依赖菜单项。判据在 --hotkey-test 里逐条验。
  case "$STRUCT" in
    *"编辑{"*) bad "菜单里又出现了「编辑」组（用户要求删除）" ;;
    *) ok "无「编辑」组（按用户要求；⌘V/⌘C 改由键盘兜底转发，不依赖菜单）" ;;
  esac
else
  bad "没有菜单结构自述行（menu::log_top_titles 没跑到）"
fi

# ---------- 3b. 日志体系（P1）：三条从进程外能看见的事实 ----------
# ① 启动自述：`[boot] 上次异常退出 …` / `[boot] 上次正常退出 …` 必须落进 tick.log。
#    这一行同时证明了两件事：日志写线程起来了，崩溃/异常退出检测在启动时真的跑过。
if echo "$NEW" | grep -q "\[boot\] 上次"; then
  ok "启动自述已落盘（$(echo "$NEW" | grep -o "\[boot\] 上次[^\"]*" | head -1 | cut -c1-70)）"
else
  bad "tick.log 里没有 [boot] 上次 … 行（崩溃/异常退出检测没跑或日志没起来）"
fi

# ② 结构化主日志：`logs/nemo.jsonl` 里必须出现**每次启动必写**的那两样东西 ——
#    启动自述行 `boot.session.check`（log/crash.rs::check_last_session，干净首启也写）
#    与 `schema_version:1`（每行都带，格式版本对了才说明这份 jsonl 是新格式）。
#    只看 tick.log 证明不了 jsonl 这条权威链路是通的 —— 两份落盘走的是不同文件。
#    （曾用 `web.js.error|NEMO-` 当判据：干净首启根本不产带码行，那条断言必然红，QA B-04）
JSONL="$HOME/Library/Application Support/top.wusi321.nemo/logs/nemo.jsonl"
if [ -f "$JSONL" ] && grep -q '"event":"boot.session.check"' "$JSONL" \
   && grep -q '"schema_version":1' "$JSONL"; then
  ok "nemo.jsonl 已有启动自述行 schema_version=1（boot.session.check $(grep -c '"event":"boot.session.check"' "$JSONL") 行）"
else
  bad "nemo.jsonl 里没有 boot.session.check / schema_version=1（jsonl 链路没通？${JSONL}）"
fi

# ③ 诊断包：探针（NEMO_SMOKE_DIAG）在启动 4s 后按 `diag-export` 同一条路导出一次，
#    结果行 `[diag-probe] 通过 path=<zip>` 落进 tick.log。这里从进程外用 unzip -l 核包结构：
#    必须含 meta.json（自监控 + 环境）与 logs/nemo.jsonl（主日志）。
DIAG_PKG=""
DEADLINE=$(( $(date +%s) + 30 ))
while [ "$(date +%s)" -lt "$DEADLINE" ]; do
  PART=$(tail -n +"$((BEFORE+1))" "$DATA" 2>/dev/null || true)
  DIAG_PKG=$(echo "$PART" | grep -o "\[diag-probe\] 通过 path=.*" | head -1 | sed 's/.*path=//')
  [ -n "$DIAG_PKG" ] && break
  sleep 1
done
if [ -n "$DIAG_PKG" ] && [ -f "$DIAG_PKG" ] \
   && unzip -l "$DIAG_PKG" 2>/dev/null | grep -q "meta.json" \
   && unzip -l "$DIAG_PKG" 2>/dev/null | grep -q "logs/nemo.jsonl"; then
  ok "诊断包结构正确（meta.json + logs/nemo.jsonl）：$(basename "$DIAG_PKG")"
else
  PART=$(tail -n +"$((BEFORE+1))" "$DATA" 2>/dev/null || true)
  bad "诊断包没等到或结构不对（[diag-probe] 行：$(echo "$PART" | grep -o "\[diag-probe\].*" | head -1)；path=${DIAG_PKG:-无}）"
fi
# 冒烟产物不留在用户下载目录（包本身在第 ③ 条已经验完）
[ -n "$DIAG_PKG" ] && [ -f "$DIAG_PKG" ] && rm -f "$DIAG_PKG"

# ---------- 4. 中继与安全边界 ----------
step "中继 /ysp /seg"
code() { curl -s -o /dev/null -w '%{http_code}' --max-time 20 "$1"; }
body() { curl -s --max-time 20 "$1"; }

M3U8="/ysp/cctv1.m3u8"
C=$(code "http://127.0.0.1:$PORT$M3U8")
if [ "$C" = 200 ]; then
  CT=$(curl -s -D- -o /dev/null --max-time 20 "http://127.0.0.1:$PORT$M3U8" | tr -d '\r' | awk -F': ' 'tolower($1)=="content-type"{print $2}')
  ok "清单 200，Content-Type=$CT"
  [ "$CT" = application/vnd.apple.mpegurl ] && ok "清单 MIME 正确" || bad "清单 MIME 不对：$CT"

  SEG=$(body "http://127.0.0.1:$PORT$M3U8" | grep -o "/seg/cctv1/[0-9]*\.ts" | head -1)
  # 清单只应有一种形态（2026-12-20 远程中继回退已移除）：分片地址被改写成
  # /seg/<频道>/<sid>.ts（本地产权路径）。拿不到这种分片行就说明「改写没生效」或
  # 本地刷新失败返回了 200 的异常体，判失败（本地拿不到清单时中继应回 502，不是 200 清单）。
  if [ -n "$SEG" ]; then
    SZ=$(curl -s -o /tmp/kt-seg.ts -w '%{size_download}' --max-time 25 "http://127.0.0.1:$PORT$SEG")
    ST=$(curl -s -o /dev/null -w '%{http_code}' --max-time 25 "http://127.0.0.1:$PORT$(body "http://127.0.0.1:$PORT$M3U8" | grep -o '/seg/cctv1/[0-9]*\.ts' | head -1)")
    if [ "$ST" = 200 ] && [ "${SZ:-0}" -gt 100000 ]; then
      ok "本地路径：分片 $SEG → 200，$((SZ/1024/1024)) MB（$(file -b /tmp/kt-seg.ts | cut -c1-22)）"
    else
      bad "分片 $SEG → HTTP ${ST}，${SZ:-0}B"
    fi
  else
    bad "清单里没有 /seg/ 改写地址（清单形态不认识，或拿到了 200 的非清单响应）"
  fi
else
  bad "清单 HTTP ${C}（票池/CDN 全灭？看 tick.log）"
fi

# 只判「路由有没有剥掉 query」：200 说明剥了且上游活着；502 说明剥了但上游拒；
# 只有 404 才是「路由没剥 query」。原来这里一律报「落 404」，上游 403 时会把
# 502 误读成路由 bug（2026-12-13 自己被这条绕了一次）。
QCODE=$(code "http://127.0.0.1:$PORT/ysp/cctv1.m3u8?x=1")
case "$QCODE" in
  200) ok "带查询串仍命中中继（播放器会自己挂 ?_=xxx）" ;;
  502) ok "带查询串仍命中中继（上游 502，但路由确实剥了 query）" ;;
  404) bad "带查询串落 404 —— 路由没剥 query" ;;
  *)   bad "带查询串返回 ${QCODE}（既不是 200/502，也不是 404）" ;;
esac
[ "$(code "http://127.0.0.1:$PORT/../../etc/passwd")" = 404 ] && ok "路径穿越被拦（404）" || bad "路径穿越没被拦"
[ "$(code "http://127.0.0.1:$PORT/ysp/nosuch")" = 404 ] && ok "未知频道 404" || bad "未知频道状态码不对"

# ---------- 5. 可选：⌘ 键表自检（--hotkey-test） ----------
# 为什么要造事件而不是让人手按：用户报「⌃⌘F 没反应」时，先得分清
#   ① 事件根本没进 App（wry 没把 keyDown 交回来 / 不在前台 / 输入法吞了）
#   ② 事件进来了，只是表里没这个组合（加一条就好）
# 手按区分不了这两者，造事件可以 —— 造出来的也不认领，病根就在 ①，
# 把键表改烂也没用。动机与实现见 hotkeys.rs 末尾 self_test / post_key 的注释。
if [ "$HOTKEY_TEST" = 1 ]; then
  step "⌘ 键表自检"
  # 自检在启动 5s 后开始。上限给 100s：⌃⌘F 那条要先做一次进出全屏（含 4s 等待），
  # 之后 20 条每条最坏等满 6s 轮询上限 —— 60s 会被一次偶发延迟顶穿，
  # 表现成"自检没跑完"，那是个纯误报（会让人以为自检本身坏了）。
  DEADLINE=$(( $(date +%s) + 100 ))
  while [ "$(date +%s)" -lt "$DEADLINE" ]; do
    PART=$(tail -n +"$((BEFORE+1))" "$DATA" 2>/dev/null || true)
    if echo "$PART" | grep -q "\[hotkey-test\] RESULT="; then break; fi
    sleep 1
  done
  PART=$(tail -n +"$((BEFORE+1))" "$DATA" 2>/dev/null || true)
  PASS_N=$(echo "$PART" | grep -c "\[hotkey-test\] 通过" || true)
  BAD_N=$(echo "$PART" | grep -c "\[hotkey-test\] 失败" || true)
  if echo "$PART" | grep -q "\[hotkey-test\] 总结"; then
    ok "自检跑完：通过 ${PASS_N:-0} / 失败 ${BAD_N:-0}"
  else
    bad "自检没跑完（60s 内没等到总结行）"
  fi
  if echo "$PART" | grep -q "\[hotkey-test\] RESULT=PASS"; then
    ok "⌘ 表全绿：通过 ${PASS_N:-0} 条（含 ⌘V/⌘C/⌘X/⌘A 转发支路与 ⌃⌘F）"
  else
    bad "⌘ 表有键没通，逐条如下："
    echo "$PART" | grep "\[hotkey-test\] 失败" | sed 's/.*\[hotkey-test\]/      /'
  fi
fi

# ---------- 6. 可选：全屏往返（真窗口，--fs-probe） ----------
# 这一段验的是**整条四段链路**，不是某个函数：
#   网页按钮 → nativeBridge{window-fs} → set_fullscreen → Resized 里 emit winfs → applyFsMode
# 单独看每段都没毛病，接起来才出错 —— 2026-12-13「全屏只收起侧栏、窗口没动」就是接错。
# 判据只认 tick.log 里两样**只有这条链路能写出来**的行：
#   [winfs] 网页请求 on=…   （bridge 收到网页请求）
#   [web] fs-mode=…         （applyFsMode 被 winfs 事件叫起来）
# 顺带钉一句「进去之前/出来之后窗口尺寸不同」，防止两边都发日志、窗口却没动。
if [ "$FS_PROBE" = 1 ]; then
  step "全屏往返（真窗口）"
  # 探针在启动 6s 后点「进」，3s 后点「出」；但 w.eval 的完成回调会被全屏动画拖住
  # （实测 4~30s 不等，见 main.rs spawn_fs_probe 的注释），所以按 120s 上限轮询。
  DEADLINE=$(( $(date +%s) + 120 ))
  while [ "$(date +%s)" -lt "$DEADLINE" ]; do
    PART=$(tail -n +"$((BEFORE+1))" "$DATA" 2>/dev/null || true)
    if echo "$PART" | grep -q "\[web\] fs-mode=1" && echo "$PART" | grep -q "\[web\] fs-mode=0"; then
      break
    fi
    sleep 2
  done
  PART=$(tail -n +"$((BEFORE+1))" "$DATA" 2>/dev/null || true)
  echo "$PART" | grep -q "\[winfs\] 网页请求 on=true" \
    && ok "网页请求进了原生（[winfs] on=true 已落盘）" \
    || bad "没收到网页的 on=true —— 按钮→bridge 这段断了"
  echo "$PART" | grep -q "\[web\] fs-mode=1" \
    && ok "进入：winfs 反向通道把 fs-mode 打开了" \
    || bad "进了全屏却没看到 fs-mode=1 —— winfs 没回到网页"
  # ⚠️ 这条与 --hotkey-test 互斥，原因不是缺陷而是前提：
  # ⌘ 键表自检为了验 ⌃⌘F，会自己投一次全屏往返，走的是原生 set_fullscreen ——
  # 它不经过 window-fs，所以**不会**产生「[winfs] 网页请求 on=false」这一行；
  # 但它会触发 Resized→winfs→fs-mode=0，把「退出链路」的证据搅浑。
  # 两个探针一起开时这条只能跳过，硬跑必然是假红。
  if [ "$HOTKEY_TEST" = 1 ]; then
    echo "  · 跳过 on=false 判据：--hotkey-test 也做了全屏往返，两者证据会互相掩盖（单独跑 --fs-probe 可验）"
  else
    echo "$PART" | grep -q "\[winfs\] 网页请求 on=false" \
      && ok "退出请求也到了原生（on=false）" \
      || bad "没收到 on=false —— 退出链路断了（Esc / 再点一次都会走这条）"
  fi
  # 顺序：1 必须在 0 之前，否则「进出」被记反了
  A=$(echo "$PART" | grep -n "\[web\] fs-mode=1" | head -1 | cut -d: -f1)
  B=$(echo "$PART" | grep -n "\[web\] fs-mode=0" | head -1 | cut -d: -f1)
  if [ -n "$A" ] && [ -n "$B" ] && [ "$A" -lt "$B" ]; then
    ok "先进入后退出（日志顺序对得上，不是同一次事件的回声）"
  else
    bad "fs-mode 的顺序不对（进=${A:-无} 出=${B:-无}）"
  fi
  echo "$PART" | grep -q "切换全屏失败" && bad "出现「切换全屏失败」，看 [winfs] 上下文" || ok "无切换失败报错"
fi

# ---------- 6. 可选：真开一次外部播放器 ----------
if [ "${NEMO_OPEN_TEST:-0}" = "1" ]; then
  step "外部播放器（会真的弹窗）"
  export PATH="$HOME/.cargo/bin:$PATH"
  OUT=$(NEMO_OPEN_TEST_URL="http://127.0.0.1:$PORT$M3U8" \
        cargo test --manifest-path src-tauri/Cargo.toml -- --ignored --nocapture open_external_launches 2>&1)
  PLAYER=$(printf '%s\n' "$OUT" | grep -o '已交给 [A-Za-z ]*' | head -1 | sed 's/已交给 //')
  if [ -n "$PLAYER" ]; then
    ok "地址已交给 ${PLAYER}（深链或 open -b，见 bridge.rs 注释）"
  else
    bad "外部播放器没接住：$(printf '%s\n' "$OUT" | grep -m1 '应当成功' || echo '见 cargo 输出')"
  fi
fi

# ---------- 7. 可选：录制全链路（--rec-probe） ----------
# 验的是四段链路，任何一段单独看都「没问题」：
#   建任务 → mpv stream-record 落 .ts → END_FILE 收口 → AVFoundation 转封装 → 指到 .mp4
# 用户 2026-12-13 的反馈是「录完了还是 ts 后缀」—— 那句话的落点在**状态机**上，
# 所以不能只验 remux 函数（那是单元探针），必须让真进程录一遍再自己收口。
# 判据：tick.log 里出现 `[rec-probe] 通过 status=done 后缀=mp4 ftyp=yes 源已删=yes`。
# 特别注意「源已删」这一项：它同时证明了三件事 —— 转封装真的跑过、mp4 真的写出来了、
# 删源发生在写成功之后（顺序反了就是一个文件都没有）。
if [ "$REC_PROBE" = 1 ]; then
  step "录制全链路（真录 6 秒 → 转封装）"
  # 探针启动后等 3s + 录 6s + 转封装（一般 <1s），上限给 120s
  DEADLINE=$(( $(date +%s) + 120 ))
  while [ "$(date +%s)" -lt "$DEADLINE" ]; do
    PART=$(tail -n +"$((BEFORE+1))" "$DATA" 2>/dev/null || true)
    if echo "$PART" | grep -q "\[rec-probe\] 通过\|\[rec-probe\] 失败"; then break; fi
    sleep 2
  done
  PART=$(tail -n +"$((BEFORE+1))" "$DATA" 2>/dev/null || true)
  STATE_LINE=$(echo "$PART" | grep -o "\[rec-probe\] 状态=recording.*" | head -1)
  REMUX_LINE=$(echo "$PART" | grep -o "\[rec\] .*转封装完成.*" | head -1)
  OK_LINE=$(echo "$PART" | grep -o "\[rec-probe\] 通过.*" | head -1)
  BAD_LINE=$(echo "$PART" | grep -o "\[rec-probe\] 失败.*" | head -1)
  [ -n "$STATE_LINE" ] && ok "录起来了：${STATE_LINE}" || bad "没看到 [rec-probe] 状态=recording（录制没开始）"
  [ -n "$REMUX_LINE" ] && ok "转封装跑过：${REMUX_LINE}" || bad "没有 [rec] …转封装完成 行（remux 没被调用）"
  if [ -n "$OK_LINE" ]; then
    ok "录制产出是 mp4：${OK_LINE#\[rec-probe\] 通过 }"
  else
    bad "录制链路没通过：${BAD_LINE:-没等到结论行（120s 超时）}"
    echo "$PART" | grep "\[rec-probe\]\|\[rec\]" | tail -6 | sed 's/^/      /'
  fi
fi

# ---------- 8. 可选：真播一路 + 画质档位回读（--play-probe） ----------
# 这一段补的是「画质三档到底有没有落到内核」的**端到端**证据。
# 像素级证据在 `cargo test -- --ignored probe_video_quality`（同一帧 A/B 比像素），
# 但那只证明"给 mpv 设 vf 有效"，不证明"网页设的那一下真的到了 mpv"。
# 中间隔着 网页 → bridge setopt → mpv_set_property_string 三道，任一道断了界面都一样。
# 判据：`[hq] 档位=… 下发=… 回读=…` 里的回读非空且含 deband（内核真的收下了）。
if [ "$PLAY_PROBE" = 1 ]; then
  step "真播一路 + 画质回读（联网）"
  DEADLINE=$(( $(date +%s) + 90 ))
  while [ "$(date +%s)" -lt "$DEADLINE" ]; do
    PART=$(tail -n +"$((BEFORE+1))" "$DATA" 2>/dev/null || true)
    if echo "$PART" | grep -q "\[hq\] .*回读="; then break; fi
    sleep 2
  done
  PART=$(tail -n +"$((BEFORE+1))" "$DATA" 2>/dev/null || true)
  FIRST=$(echo "$PART" | grep -o "\[mpv\] 首帧 [0-9]*x[0-9]*.*" | head -1)
  [ -n "$FIRST" ] && ok "出画面：${FIRST}" || bad "没出首帧（源或解码有问题，看 [mpv] 日志）"
  HQL=$(echo "$PART" | grep -o "\[hq\] 档位=.*" | head -1)
  if echo "$HQL" | grep -q "回读=.*deband"; then
    ok "画质档位落到内核：${HQL}"
  else
    bad "画质档位没回读到 deband：${HQL:-没有 [hq] 行}"
  fi
fi

# ---------- 9. 收尾 ----------
if [ "$FS_PROBE" = 1 ] || [ "$HOTKEY_TEST" = 1 ] || [ "$REC_PROBE" = 1 ] || [ "$PLAY_PROBE" = 1 ]; then
  rm -f /tmp/kt-smoke.env
fi
# 录制样本服务：脱离脚本也活着，必须显式收掉（不然下次 8099 被占，样本服务起不来）
pkill -f "http.server 8099" 2>/dev/null
rm -f /tmp/kt-rec-sample.ts
rm -f /tmp/kt-smoke.env  # 日志探针无条件用到它，所以收尾一律清（不只是开了 --xxx-probe 时）
rm -f /tmp/kt-diag-probe  # 诊断包探针的专用信道（A-10）：没被 App 取走也要清掉，免得残留
if [ "$KEEP" = 0 ]; then
  pkill -f "MacOS/nemo" 2>/dev/null
fi

printf '\n== 结果：%d 通过 / %d 失败\n' "$PASS" "$FAIL"
[ "$FAIL" = 0 ] || exit 1
