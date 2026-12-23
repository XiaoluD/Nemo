#!/usr/bin/env bash
# 打 macOS 发行包（Tauri 2 外壳 + 内置 libmpv 内核）→ dist/nemo-full-arm64.zip + .sha256
# （同一份内容另存两份旧名兼容副本：dist/moyutai-full-arm64.zip、dist/kaitai-full-arm64.zip
#   + .sha256，给还没升级到 Nemo 的旧客户端兼容）
#
# 这是 2.0.0 起**唯一**的 macOS 发版路径：
#   · CI：.github/workflows/release.yml 在推 v* tag 时调它；
#   · 本地：scripts/release.sh 只是它的一层壳（离线备用）。
#
# 用法:
#   bash scripts/package-macos.sh 2.0.0              # 构建 → 收拢 libmpv → 补齐资源 → 签名 → 校验 → 打包
#   bash scripts/package-macos.sh 2.0.0 --no-build   # 复用现有 .app（只重做收拢/签名/打包）
#   SIGN_IDENTITY="Developer ID Application: …" \
#   NOTARY_APPLE_ID=… NOTARY_TEAM_ID=… NOTARY_PASSWORD=… \
#     bash scripts/package-macos.sh 2.0.0            # 有证书：逐库重签 + 硬化运行时 + 公证装订
#
# 与 App 自更新（src-tauri/src/updater.rs）绑定的三个硬约束，改之前先看那边：
#   1. 主资产名固定 nemo-full-arm64.zip —— updater 按 variant 拼名（nemo-{full|lite}-arm64.zip），
#      改名 = 所有人 404；同一个 Release 里还必须放两份同内容的旧名兼容副本
#      （moyutai-full-arm64.zip、kaitai-full-arm64.zip）：还没升级到 Nemo 的旧客户端按旧名检查更新，
#      少了它们旧客户端会 404；
#   2. Info.plist 的 CFBundleShortVersionString 必须等于发布 tag —— 入参 version 就是它；
#   3. 每份资产必须各带同名 .sha256（只有哈希一行）—— 缺了客户端 fail-closed 拒绝安装。
#
# 打包时做的四件「不写脚本就会漏」的事（都是踩过的）：
#   A. **libmpv 与整条依赖链收进 Contents/Frameworks**：外壳是 dlopen 运行时加载，不打包的话
#      只有装过 mpv / 跑过 setup-mpv-local.py 的本机能播。
#   B. **把 web/ 拷进 Contents/Resources/web**：静态服务（static_server.rs）是按文件系统目录起的，
#      不是读二进制里内嵌的那份；不拷的话包在别的机器上打开是白屏（web_root 只剩编译期路径可找）。
#   C. **Resources 里放许可与声明**：自有代码的 NNCL-1.0 原文 + 第三方声明 THIRD-PARTY.txt
#      + 随包 GPL 组件（libmpv + ffmpeg 是 GPL 构建）的原文 licenses/GPL-2.0.txt。
#      缺文件直接让打包失败（以前 cp ... || true 静默跳过，发出去的包没有许可原文）。
#   D. **逐库签名 + 整个 .app 签名**：添加 Frameworks/Resources 之后旧签名已失效；
#      `codesign --verify --deep --strict` 过不了，客户端第二道闸门（签名完整性）也会拒。
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
APP_NAME="小丑鱼"
ASSET="nemo-full-arm64"         # 主资产名（updater 按 variant 拼）：勿改，见约束 1
# 旧名兼容副本（与主资产逐字节相同，给旧客户端）：上一代「摸鱼台」与更早的「KaiTai」
LEGACY_ASSETS=("moyutai-full-arm64" "kaitai-full-arm64")
DIST="${DIST:-$ROOT/dist}"
TAURI_CLI_VERSION="${TAURI_CLI_VERSION:-2.13.1}"

VER="${1:-}"
if [ -z "$VER" ]; then
  echo "用法: bash scripts/package-macos.sh <version> [--no-build]   例: bash scripts/package-macos.sh 2.0.0" >&2
  exit 2
fi
VER="${VER#v}"
NO_BUILD=0
[ "${2:-}" = "--no-build" ] && NO_BUILD=1

APP="$ROOT/src-tauri/target/release/bundle/macos/$APP_NAME.app"
FW="$APP/Contents/Frameworks"
RES="$APP/Contents/Resources"

# ---- 0. 版本号三处必须一致：入参 = tauri.conf.json = Cargo.toml ----------------------------
python3 - "$ROOT" "$VER" <<'PY'
import json, re, sys
root, ver = sys.argv[1], sys.argv[2]
conf = json.load(open(f'{root}/src-tauri/tauri.conf.json', encoding='utf-8'))
toml = open(f'{root}/src-tauri/Cargo.toml', encoding='utf-8').read()
pkg_ver = re.search(r'^\[package\][\s\S]*?^version\s*=\s*"([^"]+)"', toml, re.M).group(1)
bad = []
if conf['version'] != ver:
    bad.append(f"tauri.conf.json version={conf['version']}")
if pkg_ver != ver:
    bad.append(f"Cargo.toml version={pkg_ver}")
if bad:
    print(f"版本号不一致（入参 {ver}）：{'; '.join(bad)} —— 先把这两处改到 {ver} 再打包", file=sys.stderr)
    sys.exit(2)
print(f"版本号三处一致：{ver}")
PY

echo "== 1/6 构建 Tauri 2 外壳（release, --bundles app）"
if [ "$NO_BUILD" = 0 ]; then
  if command -v tauri >/dev/null 2>&1; then
    ( cd "$ROOT" && tauri build --bundles app )
  else
    ( cd "$ROOT" && npx --yes "@tauri-apps/cli@${TAURI_CLI_VERSION}" build --bundles app )
  fi
else
  echo "   （--no-build：复用现有 ${APP}）"
fi
[ -d "$APP" ] || { echo "没有找到 $APP —— tauri build 没产出 bundle" >&2; exit 1; }

echo "== 2/6 收拢 libmpv 与整条依赖链 → Contents/Frameworks"
MPV_PREFIX="${MPV_PREFIX:-}"
if [ -z "$MPV_PREFIX" ]; then
  # 新前缀 ~/.nemo 优先；老开发机上的 ~/.kaitai 仍兼容（改名前的 setup-mpv-local.py 装在那里）
  for prefix in "$HOME/.nemo/mpv/opt/mpv" "$HOME/.kaitai/mpv/opt/mpv"; do
    if [ -f "$prefix/lib/libmpv.2.dylib" ]; then MPV_PREFIX="$prefix"; break; fi
  done
  if [ -z "$MPV_PREFIX" ] && [ -f "/opt/homebrew/opt/mpv/lib/libmpv.2.dylib" ]; then
    MPV_PREFIX="/opt/homebrew/opt/mpv"
  fi
  if [ -z "$MPV_PREFIX" ]; then
    echo "找不到 libmpv：先跑 python3 scripts/setup-mpv-local.py，或用 MPV_PREFIX= 指定" >&2
    exit 3
  fi
fi
SRC_LIB="$MPV_PREFIX/lib/libmpv.2.dylib"
[ -f "$SRC_LIB" ] || { echo "找不到 $SRC_LIB" >&2; exit 3; }
echo "   libmpv 来源：$SRC_LIB"

BUNDLER=""
for cand in "$HOME/.nemo/bin/dylibbundler" "$HOME/.kaitai/bin/dylibbundler" "$(command -v dylibbundler 2>/dev/null || true)"; do
  [ -n "$cand" ] && [ -x "$cand" ] && BUNDLER="$cand" && break
done
[ -n "$BUNDLER" ] || { echo "找不到 dylibbundler（brew install dylibbundler）" >&2; exit 3; }

rm -rf "$FW"
mkdir -p "$FW"
# -L：前缀里 libmpv.2.dylib 是实体、libmpv.dylib 是符号链接；拷实体进 Frameworks 即可
cp -L "$SRC_LIB" "$FW/libmpv.2.dylib"
# 以 Frameworks 里的 libmpv 为根收依赖：dylibbundler 会把依赖拷进 -d，并把两者的引用改成
# @executable_path/../Frameworks/…（对 dlopen 而言 @executable_path 仍指主可执行文件所在目录）
"$BUNDLER" -of -cd -b -x "$FW/libmpv.2.dylib" -d "$FW" -p "@executable_path/../Frameworks" >/dev/null
# dylibbundler 不重写 -x 自己的 install name（实测仍是 ~/.nemo 或旧 ~/.kaitai 下的绝对路径），手动改成包内路径
install_name_tool -id "@executable_path/../Frameworks/libmpv.2.dylib" "$FW/libmpv.2.dylib"

# 依赖去重 + 去重复 rpath（新版 dyld 遇 duplicate LC_RPATH 直接拒载）+ 逐库 adhoc 预签
dedup=0
for f in "$FW"/*.dylib; do
  dups=$(otool -l "$f" 2>/dev/null | grep -A2 LC_RPATH | grep "path " | awk '{print $2}' | sort | uniq -d || true)
  if [ -n "$dups" ]; then
    for r in $dups; do
      cnt=$(otool -l "$f" | grep -A2 LC_RPATH | grep -c -- "path $r " || true)
      while [ "$cnt" -gt 1 ]; do
        install_name_tool -delete_rpath "$r" "$f" 2>/dev/null || break
        cnt=$((cnt - 1))
      done
    done
    dedup=$((dedup + 1))
  fi
  codesign --force --sign - "$f" >/dev/null 2>&1 || true
done
[ "$dedup" -gt 0 ] && echo "   已清理 $dedup 个库的重复 rpath"

# 自检：Frameworks 里任何一条依赖都不许再指向包外（/opt/homebrew、/Users、~/.nemo、~/.kaitai、@@ 占位符）
BAD_DEPS=$(for f in "$FW"/*.dylib; do
  otool -L "$f" | tail -n +2 | awk '{print $1}' | grep -Ev '^(@executable_path/\.\./Frameworks/|/usr/lib/|/System/)' || true
done | sort -u)
if [ -n "$BAD_DEPS" ]; then
  echo "以下依赖还指向包外，别人机器上会起不来：" >&2
  echo "$BAD_DEPS" >&2
  exit 4
fi
echo "   已收拢 $(ls -1 "$FW" | wc -l | tr -d ' ') 个动态库（$(du -sh "$FW" | cut -f1)），依赖全部在包内"

echo "== 3/6 补齐资源：web/ → Contents/Resources/web + 许可证"
# 静态服务是按目录起 HTTP 的（见文件头 B），不拷这一份 = 别人打开白屏
rm -rf "$RES/web"
cp -R "$ROOT/web" "$RES/web"
rm -rf "$RES/web/.DS_Store" "$RES/web/.gitkeep"
[ -f "$RES/web/index.html" ] || { echo "资源复制不完整：缺 web/index.html" >&2; exit 4; }
WANT_JS=$(ls "$ROOT/web/js" | sort | tr '\n' ' ')
GOT_JS=$(ls "$RES/web/js" 2>/dev/null | sort | tr '\n' ' ')
if [ "$WANT_JS" != "$GOT_JS" ]; then
  echo "前端 js 清单不一致：源 [$WANT_JS] vs 包内 [$GOT_JS]" >&2
  exit 4
fi
# 许可与第三方声明（文件头 C）：自有代码 NNCL-1.0 原文 + 第三方声明 + 随包 GPL 组件原文
# 不再 `|| true`：缺任何一个文件都必须让打包失败（否则包发出去却没有许可原文）
cp "$ROOT/LICENSE-NONCOMMERCIAL.md" "$RES/LICENSE-NONCOMMERCIAL.md"
rm -rf "$RES/licenses"
mkdir -p "$RES/licenses"
cp "$ROOT/licenses/GPL-2.0.txt" "$RES/licenses/GPL-2.0.txt"
cat > "$RES/THIRD-PARTY.txt" <<'NOTICE'
本程序通过运行时动态加载（dlopen）使用以下第三方组件（位于 Contents/Frameworks）：

  mpv        https://mpv.io                      GPL-2.0-or-later / LGPL-2.1-or-later
  FFmpeg     https://ffmpeg.org                  GPL-2.0-or-later（Homebrew 构建启用了 GPL 部分）
  libass     https://github.com/libass/libass    ISC
  libplacebo https://github.com/haasn/libplacebo LGPL-2.1-or-later
  MoltenVK   https://github.com/KhronosGroup/MoltenVK  Apache-2.0
  LuaJIT     https://luajit.org                  MIT
  其他依赖见 Contents/Frameworks 下各 .dylib 与项目仓库

小丑鱼 Nemo 自身代码（上述第三方组件以外的部分）按「小丑鱼 Nemo 非商业许可 1.0（NNCL-1.0）」分发，
原文见同目录 LICENSE-NONCOMMERCIAL.md。
第三方组件依其各自许可分发；GNU GPL v2 原文见同目录 licenses/GPL-2.0.txt，源码见项目仓库。
NOTICE

echo "== 4/6 签名"
SIGN_IDENTITY="${SIGN_IDENTITY:-}"
if [ -n "$SIGN_IDENTITY" ]; then
  ENT="$ROOT/src-tauri/entitlements.plist"
  [ -f "$ENT" ] || { echo "找不到 $ENT" >&2; exit 5; }
  echo "   Developer ID：$SIGN_IDENTITY"
  xattr -cr "$APP" 2>/dev/null || true
  n=0
  for f in "$FW"/*.dylib; do
    codesign --force --options runtime --timestamp --sign "$SIGN_IDENTITY" "$f" >/dev/null
    n=$((n + 1))
  done
  echo "   已重签 $n 个动态库"
  codesign --force --options runtime --timestamp --entitlements "$ENT" --sign "$SIGN_IDENTITY" "$APP"
else
  echo "   Ad-hoc 签名（未设置 SIGN_IDENTITY）"
  # 逐库已签；这里签整个 .app（把 Info.plist、Resources、Frameworks 封进 CodeResources）
  codesign --force --sign - "$APP" >/dev/null
fi
xattr -cr "$APP" 2>/dev/null || true
# 出厂自检：不通过就别往下走（客户端签名校验 / Gatekeeper 都看它）
if codesign --verify --deep --strict "$APP"; then
  echo "   签名校验通过（$(codesign -dv --verbose=2 "$APP" 2>&1 | grep -E '^Signature' | sed 's/^Signature=//')）"
else
  echo "codesign --verify --deep --strict 失败" >&2
  exit 5
fi

# 公证 + 装订只在「有证书且给了三件套」时走；顺序必须是 先公证、再装订、最后才打最终 zip
if [ -n "$SIGN_IDENTITY" ] && [ -n "${NOTARY_APPLE_ID:-}" ] && [ -n "${NOTARY_TEAM_ID:-}" ] && [ -n "${NOTARY_PASSWORD:-}" ]; then
  echo "== 4b 公证 + 装订"
  TMPZ="$(mktemp -d)/notarize.zip"
  ditto -c -k --keepParent "$APP" "$TMPZ"
  xcrun notarytool submit "$TMPZ" --wait \
    --apple-id "$NOTARY_APPLE_ID" --team-id "$NOTARY_TEAM_ID" --password "$NOTARY_PASSWORD"
  xcrun stapler staple "$APP"
  xcrun stapler validate "$APP"
  spctl -a -vvv --type execute "$APP"
  rm -rf "$(dirname "$TMPZ")"
fi

echo "== 5/6 出厂自检（Info.plist / 包内容 / 签名 / 外部依赖）"
PL="$APP/Contents/Info.plist"
EXE=$(plutil -extract CFBundleExecutable raw "$PL")
BIN="$APP/Contents/MacOS/$EXE"
[ -x "$BIN" ] || { echo "可执行文件缺失：$BIN" >&2; exit 1; }
python3 - "$PL" "$VER" <<'PY'
import plistlib, sys
pl = plistlib.load(open(sys.argv[1], 'rb'))
ver = sys.argv[2]
want = {
    'CFBundleShortVersionString': ver,
    'CFBundleIdentifier': 'top.wusi321.nemo',
    'LSMinimumSystemVersion': '11.0',
    'CFBundleIconFile': 'icon.icns',
}
bad = []
for k, v in want.items():
    if pl.get(k) != v:
        bad.append(f'{k}={pl.get(k)!r} 期望 {v!r}')
for k in ('NSCameraUsageDescription', 'NSMicrophoneUsageDescription'):
    if not pl.get(k):
        bad.append(f'缺 {k}')
if bad:
    print('Info.plist 断言失败：' + '; '.join(bad), file=sys.stderr)
    sys.exit(1)
print(f"   Info.plist：版本 {pl['CFBundleShortVersionString']} · {pl['CFBundleIdentifier']} · 最低 macOS {pl['LSMinimumSystemVersion']}")
PY
[ -f "$FW/libmpv.2.dylib" ] || { echo "包内缺 libmpv.2.dylib" >&2; exit 1; }
[ -f "$RES/web/index.html" ] || { echo "包内缺 Resources/web/index.html" >&2; exit 1; }
# 许可与声明出厂自检（文件头 C）：三份都要在包里，且有实际内容
for f in "$RES/LICENSE-NONCOMMERCIAL.md" "$RES/THIRD-PARTY.txt" "$RES/licenses/GPL-2.0.txt"; do
  [ -s "$f" ] || { echo "包内缺许可/声明文件或为空：$f" >&2; exit 1; }
done
if ! grep -q "NNCL-1.0" "$RES/LICENSE-NONCOMMERCIAL.md"; then
  echo "包内 LICENSE-NONCOMMERCIAL.md 不是 NNCL-1.0 原文" >&2; exit 1
fi
if ! grep -q "GNU GENERAL PUBLIC LICENSE" "$RES/licenses/GPL-2.0.txt"; then
  echo "包内 licenses/GPL-2.0.txt 不是 GPL 原文" >&2; exit 1
fi
echo "   主程序 $(du -h "$BIN" | cut -f1) · Frameworks $(du -sh "$FW" | cut -f1) · Resources $(du -sh "$RES" | cut -f1) · 整包 $(du -sh "$APP" | cut -f1)"

echo "== 6/6 打包（主资产 $ASSET.zip + 旧名兼容 ${LEGACY_ASSETS[*]}.zip，与自更新契约绑定）"
mkdir -p "$DIST"
rm -f "$DIST/$ASSET.zip" "$DIST/$ASSET.zip.sha256"
for la in "${LEGACY_ASSETS[@]}"; do rm -f "$DIST/$la.zip" "$DIST/$la.zip.sha256"; done
ditto -c -k --keepParent "$APP" "$DIST/$ASSET.zip"
H=$(shasum -a 256 "$DIST/$ASSET.zip" | awk '{print $1}')
[ ${#H} -eq 64 ] || { echo ".sha256 内容异常：$H" >&2; exit 1; }
printf '%s\n' "$H" > "$DIST/$ASSET.zip.sha256"
[ "$H" = "$(cat "$DIST/$ASSET.zip.sha256")" ] || { echo ".sha256 写入异常" >&2; exit 1; }
[ "$H" = "$(shasum -a 256 "$DIST/$ASSET.zip" | awk '{print $1}')" ] || { echo ".sha256 与 zip 不一致" >&2; exit 1; }
# 旧名兼容副本：同一份字节直接 cp（不再 ditto 第二遍），保证与主资产逐字节相同、哈希一致
for la in "${LEGACY_ASSETS[@]}"; do
  cp "$DIST/$ASSET.zip" "$DIST/$la.zip"
  printf '%s\n' "$H" > "$DIST/$la.zip.sha256"
  [ "$H" = "$(cat "$DIST/$la.zip.sha256")" ] || { echo "旧名 $la .sha256 写入异常" >&2; exit 1; }
  [ "$H" = "$(shasum -a 256 "$DIST/$la.zip" | awk '{print $1}')" ] || { echo "旧名兼容副本 $la.zip 与主资产不一致" >&2; exit 1; }
done
# 顶层目录必须就是 小丑鱼.app（自更新靠 find_app_bundle 找 .app，套不套父目录都行，但别改结构）
echo
echo "== 产出"
ls -lh "$DIST/$ASSET.zip" "$DIST/$ASSET.zip.sha256"
for la in "${LEGACY_ASSETS[@]}"; do ls -lh "$DIST/$la.zip" "$DIST/$la.zip.sha256"; done
echo "SHA256 $H"
echo "版本 $VER · 签名 $(codesign -dv --verbose=2 "$APP" 2>&1 | grep -E '^Signature' | sed 's/^Signature=//')"
echo "安装提醒：未公证的包在新机上首次打开需右键 →「打开」，或 xattr -dr com.apple.quarantine \"/Applications/$APP_NAME.app\""
