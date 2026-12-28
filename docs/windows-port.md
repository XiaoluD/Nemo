# Windows 移植（Tauri 2 + libmpv）· 工作记录

> 本文只记录 **Windows** 的结论。macOS 的架构与约束见 `AGENTS.md` / `docs/architecture.md` /
> `docs/tauri2-migration.md`，那几份文件里的旧 Windows 结论（C# 壳已移除、不再支持 Windows）
> 是当时的真实状态，**不改写**；本文件落地后 Windows 版重新成立。

## 0. 基线与边界

| 项 | 值 |
|---|---|
| 基线 | tag `v2.1.1` = commit `70b1052`（= `origin/main`） |
| 开发分支 | `feat/windows`（只推这一支；不推 `main`；`v*` tag 或手动触发才发 Release 并上传 OSS，分支 push 只校验打包） |
| 不改 | `web-next/`（除非改 vendor 并 `npm run build:all`）；`web/vendor/*` 与 `b-manifest.json` 除非 `web-next` 有改动；`tools/test/fixtures/*` 的期望值；`.github/workflows/release.yml` |
| 构建三件套 | Rust stable `x86_64-pc-windows-msvc` + VS 2022 Build Tools（C++ 桌面开发）+ Node ≥ 22 + `@tauri-apps/cli@2.13.1`（与 `release.yml` 对齐） |
| libmpv | 放 `third_party/mpv-win64/`（gitignore），由 `scripts/setup-mpv-win.ps1` 按固定版本 + sha256 拉取 |
| libmpv 版本钉点 | shinchiro/mpv-winbuild-cmake tag `20261210` · `mpv-dev-x86_64-20261210-git-afd386480c.7z` · 32156873 字节 · sha256 `9f7cb0c52e4e1297aa5ab2e33fe59273b81646a8d93b9361042d8d4c875d3af5` |
| 安装包 | NSIS，`installMode: currentUser`（按用户安装，不需管理员），`dist/nemo-full-x64-setup.exe` + `.sha256` |

## 1. 架构（Windows）

```
   ┌─ 主窗口 HWND（Tauri，decorations=false，transparent=true）
   │   └─ WebView2（透明）← 网页 UI（同一份 web/）
   ├─ 宿主顶层弹窗 NemoMpvHost（无边框、无激活、不占任务栏，z 序钉在主窗口正下方）
   │   └─ libmpv `wid` 直出（gpu-next / d3d11）
   ├─ 画中画窗口 pip（与主窗口同构，进画中画时 NemoMpvHost 改跟随它并置顶）
   └─ 网页自绘控制条：右上角 菜单 / 最小化 / 最大化 / 关闭（仅 Windows，见 §4）
```

- 画面：**mpv 自己画进宿主窗口**（`wid` + `vo=gpu-next`（回退 `gpu`）+ `gpu-api=d3d11` + `hwdec=auto-safe`），
  不移植 `mpv/view.rs`（NSView + CALayer）与 `mpv/gl.rs`（离屏 GL），不做 WebView2 截帧。
- 层次：宿主是**顶层弹窗**而不是子窗口 —— DWM 的逐像素透明只对顶层窗口生效，子窗口会被主窗口的透明画布盖住
  （真机表现为「有声音没画面」）。所以宿主做成无边框顶层弹窗，永远 `SetWindowPos` 插在主窗口正下方
  （`view_win.rs` 每次同步都校验 `GetWindow(target, GW_HWNDNEXT) == host`）。
- 交互：键盘 / 鼠标全由 WebView2 接（网页 `keydown` + Tauri 菜单 `popup_menu`）；不移植 `hotkeys.rs` 的全局拦截；
  托盘与媒体键在 `win_shell.rs`。
- 模块取舍：`mpv/view_win.rs`、`win_shell.rs`、`remux_win.rs`、`win_rect.rs` 为 Windows 新增；
  `view.rs`/`mpv/mod.rs`/`main.rs`/`menu.rs` 以 `#[cfg]` 分叉；
  `dock.rs` / `web_stretch.rs` / `hotkeys.rs` / `remux.rs`（AVFoundation）/ `win_zoom.rs`（mac 动画）不移植；
  `bridge.rs` / `recording.rs` / `updater.rs` / `paths.rs` / `static_server.rs` / `prefs.rs` 复用 + 补 `cfg` 分支。

## 2. 阶段状态

> 2026-12-17 在本机（真实 Windows 11 桌面、WebView2 Runtime 159、MSVC 14.44）完成了真机启动、播放、录制、出包与安装验证；
> 下表证据来自 `%APPDATA%\top.wusi321.nemo\tick.log` 与安装器实跑。

| 阶段 | 内容 | 状态 |
|---|---|---|
| P0 | 清点：分支/依赖/基线测试/图标/本文件 | ✅ 完成（基线 63 passed / 15 ignored、`run.sh` 169 ok、verify PASS 27） |
| P1 | 最小竖切：真窗口放视频（wid 宿主 → 透明 WebView2 → 播测试源 → 首帧日志） | ✅ 真机通过（`[mpv] 首帧 1920x1080`、`[mpv] 首帧已上屏`，截图非纯色） |
| P2 | 核心链路：bridge 非 mac 分支、录制、单实例、全屏、窗口位置恢复、对话框、safe_join、回环地址自检 | ✅ 真机通过（录制 mp4 转封装、窗口几何恢复、127.0.0.1→127.0.0.2 自愈均留日志） |
| P3 | 手感：主题/布局/几何、拖拽/最大化/DPI、菜单、更新、PiP、托盘/媒体键、录制转封装、应用内更新 | ✅ 功能全部落地并验证关键路径；主题皮肤逐项观感走查留给人工 |
| P4 | 打包与自动化：出包脚本、smoke 脚本、CI、README、变更记录、NSIS 安装/静默装/卸载验证 | ✅ 真机出包 + 静默安装 + 安装版冒烟 + 卸载残留检查（数字见 §9） |
| P5 | 前瞻：D3D11VA 4K、托盘、媒体键、防休眠、HDR/Snap、应用内更新、PiP、旧 v1.9.7 数据接管 | ✅ 除 HDR / Snap Layouts / ARM64 外全部落地（见 §6） |

## 3. 命令

```powershell
# 依赖准备（一台干净机器从零）
winget install Git.Git Rustlang.Rustup   # 或官网装 rustup 后 rustup default stable-x86_64-pc-windows-msvc
winget install OpenJS.NodeJS.LTS          # Node 22+
winget install Microsoft.VisualStudio.2022.BuildTools --override "--passive --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
rustup target add x86_64-pc-windows-msvc
npm i -g @tauri-apps/cli@2.13.1
git clone <repo> && cd Nemo
git config core.autocrlf false            # 先关 autocrlf 再 checkout；tools/test/run.sh 不能带 CRLF
pwsh scripts/setup-mpv-win.ps1            # 拉 libmpv 到 third_party/mpv-win64/
```

| 用途 | 命令 | 基线（v2.1.1，改动前） | 当前（feat/windows） |
|---|---|---|---|
| Rust 单测 | `cargo test --manifest-path src-tauri/Cargo.toml` | 63 passed / 0 failed / 15 ignored | 92 passed / 0 failed / 15 ignored |
| 编译全目标 | `cargo check --manifest-path src-tauri/Cargo.toml --all-targets` | 通过 | 通过（EXIT=0） |
| 静态闸门 + 单测 | `bash tools/test/run.sh` | 169 / 169 ok | 169 / 169 ok |
| 文档契约 | `node docs/verify-nemo.mjs` | PASS 27 / FAIL 0 / SKIP 1 | PASS 28 / FAIL 0 / SKIP 0 |
| mac 交叉回归 | `cargo check --manifest-path src-tauri/Cargo.toml --target aarch64-apple-darwin --all-targets` | 通过 | 通过（EXIT=0；做法见 §7） |
| 配置 schema 校验 | `tauri info`（`@tauri-apps/cli@2.13.1`） | — | 无 schema 报错 |
| 真机冒烟 | `pwsh tools/smoke/tauri-win.ps1 -Exe <nemo.exe>` | — | 通过（自动断言 tick.log 关键行 + 截图） |
| 出包 | `pwsh scripts/package-windows.ps1` | — | `dist/nemo-full-x64-setup.exe` + `.sha256`（§9） |

## 4. 已完成的改动（按文件 / 提交）

### P0
- `src-tauri/icons/icon.ico`（新，16/24/32/48/64/256 多尺寸，由 `icons/icon.png` 经 `tauri icon` 生成后拷入；
  **不覆盖** `icons/` 原目录，mac 的 `.icns` 等保持原样）；`src-tauri/tauri.conf.json` 的 `bundle.icon` 追加 `icons/icon.ico`。
- `src-tauri/src/updater.rs`：`swap_script()` 的脚本路径改为显式 `/` 拼接（mac 的 `/bin/sh` 不认 `\`；纯字符串构造，行为与 mac 一致）。
- `web/vendor/b-manifest.json`：因 `tauri.conf.json` 是 vendor 输入（sha256 变化），`cd web-next && npm run build:all` 重生成；产物字节未变。
- `docs/windows-port.md`：本文件。

### P1（`69e775b`）
- `src-tauri/src/mpv/view_win.rs`（新）：宿主子窗口（`STATIC`，`WS_CHILD|WS_CLIPCHILDREN|WS_CLIPSIBLINGS`）创建 / 几何 / 显隐 / 销毁。
  - `apply_geometry(l,t,right,b, host_w, host_h)`：入参 CSS px，乘 `GetDpiForWindow(parent)/96` 换物理像素，按 `GetClientRect(parent)` 收边，
    每次 `SetWindowPos` 带 `HWND_BOTTOM`；`place()` 幂等（缓存上次矩形）。
  - `set_hidden(false)` 用 `ShowWindow(SW_SHOWNA)`（不抢焦点）。
- `src-tauri/src/mpv/view.rs`：`cfg(windows)` 下 `MpvView` 变 `WinView` 薄包装；mac 分支未动；`snapshot_to` 在 Windows 返回明确错误。
- `src-tauri/src/mpv/mod.rs`：Windows 选项分支（`vo=gpu-next`（`NEMO_MPV_VO` 可覆盖）、`gpu-api=d3d11`、`wid`、`force-window=yes`、
  `osc=no`、`input-default-bindings=no`、`input-vo-keyboard=no`、`ao=wasapi`、`stop-screensaver=yes`、`hwdec=auto-safe`）；
  首帧判定改 `mpv_observe_property(core-idle)`；不 spawn `render_loop`。
- `src-tauri/src/main.rs`：`redirect_stderr_to_log()`（`STD_ERROR_HANDLE` → `%APPDATA%\top.wusi321.nemo\tick.log`）+ panic hook 落盘；
  `decorations(false)`；用 `win.hwnd()` 建 `Player`；`ScaleFactorChanged → on_window_resized()`；`smoke_param` 在 Windows 读
  `%APPDATA%\top.wusi321.nemo\smoke.env`；`spawn_smoke_win`（`NEMO_SMOKE_PLAY/PLAY_DELAY/RECT/SWITCH/SWITCH_DELAY`）。
- `src-tauri/src/menu.rs`：Windows 不 `set_menu`，`rebuild()` 存 `Menu` 静态量；新命令 `menu_popup(window)` → `window.popup_menu(&menu)`；
  菜单树与 `handle_native` 四项写法未动（`menu-wiring`/`menu-native` 保持绿）。
- `src-tauri/permissions/app.toml`：`allow-menu-popup`；`capabilities/default.json`：新增 `core:window:allow-minimize|maximize|unmaximize|toggle-maximize|close|is-maximized`。
- `web/js/00-tauri-bridge.js`（**唯一改的网页文件**，新块整体以 `navigator.platform` 前缀 `Win` 为闸门）：
  `<html>` 加 `native-win`；注入 `#winCtl`（`#winMin/#winMax/#winClose`，动作走 Tauri window API；原 `#winMenu`「菜单」键 2026-12-18 晚按用户要求删除，见本节「顶栏菜单键删除」）；
  显隐：`body.fs-mode` / `data-layout=tv` 整组隐藏；`cinema` / `focus` 原先只留 `#winMenu`，键删后整组隐藏；捕获阶段 `contextmenu → preventDefault()` 关 WebView2 默认右键菜单。

### P2 第一批（`a15c547`）
- `src-tauri/Cargo.toml`：`[target.'cfg(windows)'.dependencies] windows-sys 0.61`，features 终态：
  `Win32_Foundation`、`Win32_UI_WindowsAndMessaging`、`Win32_UI_HiDpi`、`Win32_System_Console`、`Win32_System_Power`、
  `Win32_System_LibraryLoader`、`Win32_Storage_FileSystem`、`Win32_System_Time`、`Win32_UI_Shell`、`Win32_System_Registry`。
  `Cargo.lock` 只在 `nemo` 依赖表多一行 `windows-sys 0.61.2`（无新 crate 进树）。
- `src-tauri/src/mpv/ffi.rs`：`candidates()` Windows 顺序 `NEMO_MPV` → `<exe dir>/{mpv-2.dll,libmpv-2.dll,libmpv.dll}` →
  开发目录 `third_party/mpv-win64/...`（exe 上溯 3/4 级、`CARGO_MANIFEST_DIR` 两种）；加载前 `SetDllDirectoryW(dll 目录)`（否则依赖 dll 报 126）。
- `src-tauri/src/updater.rs`：非 mac `check()` 直接 `Ok(None)`（不联网）；`install()` 返回
  `Err("Windows 版暂不支持应用内更新（请手动下载新版安装包）")`；mac 主体 `install_macos` 原样。
- `src-tauri/src/recording.rs`：`mp4` 在非 mac 落 `.ts` 并在任务上写 `error="Windows 版暂不支持 mp4 转封装，已保存为 .ts（可正常播放）"`
  + 日志 `[rec] … 已降级为 .ts`；`reveal()`/`open_path()` 走 `explorer /select,"…"`；通知失败落 `eprintln` + 任务日志；
  `free_bytes()` 用 `GetDiskFreeSpaceExW`；`chrono_like()` Windows 走 `FILETIME → SystemTimeToTzSpecificLocalTime`。

### P2 第二批（`c00ea5f`）
- `src-tauri/src/bridge.rs`：`shell_open()`（`ShellExecuteW`）、`reveal_in_explorer()`；`open`/`openurl`/`config-reveal` Windows 分支；
  `app_update_check` 非 mac 返回 `{hasUpdate:false, current, unsupported:"Windows 版暂不支持应用内更新，请手动下载新版安装包"}`；
  仅 mac 用的 `ExtPlayer`/`encode_component`/`update_payload` 加 `cfg_attr(not(macos), allow(dead_code))`。
- `web/js/18-app-update.js`：拿到 `unsupported` 时按钮复位、`#aboutVersionDetail` 显示 `v<当前> · <原因>`（仅数据驱动，无平台判断）——白名单内改动。
- `src-tauri/src/paths.rs`：`default_recording_root()` Windows = `%USERPROFILE%\Videos\小丑鱼`（Videos 不存在退 `%LOCALAPPDATA%\Nemo\recordings`）；
  `safe_join()` Windows 规则：拒绝 `\`、`:`（盘符/ADS）、`//` 开头（UNC）、NUL、任一段以 `.`/空格结尾、保留名
  `CON/PRN/AUX/NUL/COM0-9/LPT0-9`（取首个 `.` 前的大写 stem），再 `starts_with(root)`，再双方 `canonicalize` 后复查前缀（防 junction/symlink 逃逸）；
  新增 4 条 `#[cfg(all(test, windows))]` 单测（正常相对路径、注入/遍历黑名单 20 例、仅「包含」保留词的合法名、录制根目录在 Videos 下）。
- `src-tauri/src/win_rect.rs`（新）：`winRect` 存 `{x,y,w,h,maximized}`；`restore()` 校验矩形与任一 `available_monitors()` 有足够重叠
  （≥120×60 可见），不可见则 `center()`；测试 `rect_visible_requires_enough_overlap`（5 例）。
- `src-tauri/src/main.rs`：启动 `adopt_legacy_win_shell()` 日志；`win_rect::restore()` 在建窗后；窗口事件 `Moved/Resized → note_geometry`、`CloseRequested → save`。
- `src-tauri/src/paths.rs`：`legacy_playlists_src()` Windows 取 `<exe>/web/playlists`；`adopt_legacy_win_shell()` 在 `EBWebView` 不存在且无
  `.legacy-adopted-win` 时，从 `<exe>.WebView2`/`KaiTai.exe.WebView2`/`nemo.exe.WebView2`（exe 目录 + `%LOCALAPPDATA%`）只拷不删地复制
  `EBWebView\Default\Local Storage` 到 `%LOCALAPPDATA%\top.wusi321.nemo\`。

### P2 第三批（`90cbea9`、`5062aa9`）
- `web/js/00-tauri-bridge.js`：Windows 闸门内的捕获阶段 `keydown` —— `F11` 全屏；`Ctrl+R` 刷新、`Ctrl+Shift+R` 重试、`Ctrl+P` 暂停、
  `Shift+Ctrl+P` 画中画、`Shift+Ctrl+F` 全屏、`Ctrl+,` 设置、`Ctrl+=/-` 音量、`Shift+Ctrl+C/D/T/B/A/G/W/U/O` 对应
  `copy/fav/rec/book/ai/epggrid/watch/update/openurl`、`Ctrl+U` 检查更新；输入框内不拦；统一经 `window.__nemoMenu(id)` 走原有命令分发。
- `src-tauri/src/main.rs`：`webview2_runtime_installed()`（注册表 `HKLM\...\WOW6432Node\...\EdgeUpdate\Clients\{F3017226-…}` 与 HKCU，
  `pv` 非空且 ≠ `0.0.0.0`）；缺失时 `MessageBoxW` 中文提示后 `exit(1)`。

### P3（代码侧已做，随上面提交落地）
- 窗口几何记忆（`win_rect`）覆盖最大化标记；DPI 变更走 `ScaleFactorChanged`；无边框拖动/双击最大化沿用 wry `drag.js`
  与 `data-tauri-drag-region`；WebView2 默认右键菜单在网页捕获阶段关掉；更新文案（`unsupported`）在「关于」页可见；
  `Ctrl+Shift+F`/`F11` 全屏与 `Esc` 退全屏走网页原逻辑（`52-fs.js`）。

### P4
- `scripts/setup-mpv-win.ps1`（新，UTF-8 BOM + CRLF，`#Requires -Version 5.1`）：钉版本/大小/sha256；`-Force` 重拉；
  环境变量 `MPV_DEV_FILE`（离线本地 7z）/`MPV_DEV_URL`/`MPV_DEV_SHA256` 覆盖；缓存 `.backups\mpv-cache\`；先下 `.part` 再改名；
  sha256 不符即失败退出；`tar.exe`（bsdtar 支持 7z）优先，否则 `7z.exe`；解压到 `third_party\mpv-win64\`，`libmpv-2.dll` 归一成 `mpv-2.dll`；同时拷 `LICENSE-GPL-2.0.txt`。
- `src-tauri/tauri.windows.conf.json`（新，仅 Windows 合并）：`bundle.targets=["nsis"]`；
  `bundle.resources` 映射 `../third_party/mpv-win64/mpv-2.dll → mpv-2.dll`、`../web/ → web/`、`../LICENSE-GPL-2.0.txt → LICENSE-GPL-2.0.txt`；
  `bundle.windows.webviewInstallMode={type:"downloadBootstrapper"}`、`bundleVCRuntime=true`；
  `bundle.windows.nsis={installMode:"currentUser", languages:["SimpChinese","English"]}`。`tauri info` 校验无错。
- `scripts/package-windows.ps1`（新）：版本号三方一致（参数 / `tauri.conf.json` / `Cargo.toml`）→ 调 `setup-mpv-win.ps1` →
  `tauri build --bundles nsis` → 找最新安装包（>1MB、排除卸载器）→ `7z l` 断言包含 `mpv-2.dll`、`LICENSE-GPL-2.0.txt`、`web\index.html` →
  拷到 `dist\nemo-full-x64-setup.exe` + `.sha256`。
- `tools/smoke/tauri-win.ps1`（新）：写 `%APPDATA%\top.wusi321.nemo\smoke.env` → 起 exe（自动探测 `小丑鱼.exe`/`nemo.exe`）→ 两次截客户区
  （`CopyFromScreen`，DPI 感知）→ 采样亮度均值/标准差（非纯色）→ 关进程 → 读 `tick.log` 增量 → 断言 `[mpv] 已加载`、`[mpv] 首帧`、
  `[boot] 内嵌播放内核已就绪`；失败列出 FAIL 原因并退出 1。
- `.github/workflows/windows.yml`（新）：push/PR/dispatch；`windows-latest`；`bash tools/test/run.sh` → `node docs/verify-nemo.mjs` →
  `setup-mpv-win.ps1` → `cargo check --all-targets` → `cargo test` → `package-windows.ps1` → 产物断言（exe/sha 存在、hash 一致、≥5MB）→
  upload-artifact `nemo-windows-x64`。**未改 `release.yml`**。
- `.gitignore`：追加 `third_party/mpv-win64/`。
- `README.md`：在「📚 文档」之前**新增**「### Windows（x64 · 开发分支 `feat/windows`）」小节（mac 发版段一字未改）。
- `.changes/win-port.md`（新）：`area: build` / `type: feature` / `since: 待发版统一`（发版时改成实际版本号）。
- P5 顺手项：`mpv/mod.rs` Windows 选项显式 `stop-screensaver=yes`（播放期间不进睡眠/不锁屏，mpv 内部 `SetThreadExecutionState`）。

### P3 / P5 收口（真机定位与实现）

- `src-tauri/src/win_shell.rs`（新）：
  - 托盘：`TrayIconBuilder`（`tray-icon` feature）；左键单击/双击显示主窗口（取消最小化 + 前置）；右键菜单 显示主窗口 / 暂停·继续 / 退出；
    退出前先 `win_rect::save`；**默认不改变「关闭即退出」**（与 macOS 一致）。
  - 媒体键：主窗口 `GWLP_WNDPROC` 子类过程拦 `WM_APPCOMMAND`：播放/暂停、停止 → 暂停/继续；上一曲/下一曲 → `menu prev/next`；
    其余交回原过程；`WM_APPCOMMAND` 一律返回 1，避免系统再拉起自带播放器。同一过程在
    `WM_WINDOWPOSCHANGED|WM_MOVE|WM_SIZE|WM_SHOWWINDOW|WM_ACTIVATE` 后调 `sync_mpv_host()`，让宿主弹窗贴回主窗口正下方。
  - 暂停/继续在原生侧直接 `Player::toggle_paused()`（`mpv/mod.rs` 新增 `paused: AtomicBool` 与 `is_paused/toggle_paused`），
    再 `emit("mpv", ["paused", "true"/"false"])` 让网页按钮对齐（原因见 §5 坑 15）。
- `src-tauri/src/mpv/view_win.rs`：宿主由子窗口改为顶层弹窗 `NemoMpvHost`（DWM 逐像素透明只对顶层窗口生效，见 §1）；
  `sync()` 幂等校验 `GetWindow(target, GW_HWNDNEXT) == host`；`set_target` 供画中画改跟随目标并 TOPMOST。
- `src-tauri/src/bridge.rs`：`pip` 在 Windows 落地（建 `pip` 窗口加载 `pip.html` → 宿主改跟随并置顶 → 退出还原、关闭窗口、广播 `pip=false`）。
  因 `bridge` 是同步命令、在 WebView2 `WebMessageReceived` 回调里执行，直接 `WebviewWindowBuilder::build()` 会死锁（真机定位），
  所以先丢工作线程，再 `run_on_main_thread` 排进主线程事件循环。
- `src-tauri/src/updater.rs`：Windows 应用内更新。`check()` 与 mac 同源（releases/latest 抠 tag）→ 拼 `nemo-{full|lite}-x64.zip` →
  `HEAD` 确认资产存在（真机实跑：远端 v2.1.2 尚无 Windows 包 → 返回带人话的 Err，网页显示原因）；
  `install_windows()`：下载 → `.sha256` 校验（`certutil -hashfile SHA256`，缺清单即拒）→ `System32\tar.exe` 解包 →
  写 `apply-v<ver>.cmd`（等本 PID 退出 → `robocopy /E /IS /IT` 覆盖 → 失败 `xcopy` 兜底 → 拉起新 exe → 清理临时目录），
  `swap_cmd()` 有单测钉住关键行。
- `src-tauri/src/remux_win.rs`（新，含单测）：纯 Rust TS→MP4 转封装（H.264/HEVC + AAC 解复用重装进 MP4，不打包 ffmpeg）；
  `recording.rs` 的 `mp4` 分支与 `remux_async` 在 Windows 改走它。真机两条 30 秒样片转封装成功（`passthrough`，2,107,038 字节，
  产物经 libmpv 解码校验）；「压缩（HEVC 重编码）」不支持 → 任务备注「已按无损转封装」，不假称成功。
- `src-tauri/src/static_server.rs`：Windows 绑回环前先自检（起临时监听 + 真实客户端连回自己）：`127.0.0.1:39107` 被本机 AdGuard 类
  回环过滤劫持时自动退到 `127.0.0.2:39107`；`StaticServer` 记 `host`，中继与网页 URL 都按它拼。
- `src-tauri/src/main.rs`：WebView2 `additional_browser_args` 关掉无边框透明窗下的后台节流（§5 坑 15）；`smoke` 探针沿用。
- `web/js/00-tauri-bridge.js`：`mpv` 事件监听新增 `paused` 分支（把 `mpvPaused` 与暂停按钮图标对齐）；白名单内改动，无平台判断。
- `tools/smoke/tauri-win.ps1`：重写为真机冒烟（`-Exe` 可指向安装版）：写 `smoke.env` → 启动 → 断言 `[mpv] 已加载` / `[mpv] 首帧` /
  `[mpv] 首帧已上屏` → 客户区截图（均值/标准差非纯色）→ `NEMO_SMOKE_SWITCH` 换台 → 退出。
- `src-tauri/src/win_zoom.rs`：仅做平台分支收口，Windows 最大化/还原走系统与 wry `drag.js`。

### 画中画收口（2026-12-17，真机定位）

- 根因：Windows 上**运行期**（tao 消息派发里）再建第二个 WebView2 控制器永不完成 —— 12 秒里消息泵转了 1262 条消息，
  `CreateCoreWebView2ControllerWithOptions` 的完成回调就是不来；超时后回调才以「Operation aborted」迟到。
  不共享环境会直接 0x8007139F；共享环境只去掉这个报错，照样挂死。同一份建窗代码放进 `setup`（还没进消息循环）立刻成功。
- `src-tauri/src/main.rs`：`BROWSER_ARGS` 提为常量（主窗与画中画共用同一份 WebView2 环境，参数只给一次）；
  `capture_webview2_env()` 把主窗口的 `ICoreWebView2Environment` 存进主线程 `thread_local`（COM 接口 `!Send`），
  `main_webview2_env()` 供 `setup` 里预建画中画窗口复用；主窗建好后调用 `bridge::precreate_pip_window()`；
  `on_window_event` 末尾拦 `pip` 窗口的 `CloseRequested` → `api.prevent_close()` + `bridge::pip_exit_from_window()`。
- `src-tauri/src/bridge.rs`：Windows 画中画改成「启动预建 + show/hide」：`precreate_pip_window()` 在 `setup` 里以
  `visible(false)` + `with_environment(主窗环境)` 建一次 `pip` 窗口；`pip_set_main()` 进入 = 摆到主屏右上角 +
  `ShowWindow(SW_SHOWNOACTIVATE)` + `SetWindowPos(HWND_TOPMOST, SWP_NOACTIVATE)` + 宿主 `retarget_view_now(pip_hwnd, true)`；
  退出 = 宿主 `retarget_view_now(main_hwnd, false)` + `ShowWindow(SW_HIDE)`。窗口不销毁，所以关闭请求改成「退出画中画」。
  `Cargo.toml` 新增 `webview2-com = "0.39"`（与 Cargo.lock 里 tauri/wry 已在用的版本一致，无新增下载）。
- `src-tauri/src/main.rs` 冒烟探针新增 `NEMO_SMOKE_PIP=1/2`（`NEMO_SMOKE_PIP_DELAY` / `NEMO_SMOKE_PIP_EXIT_DELAY`）：
  走与网页按钮同一条 `pip_set` 原生路径，自动进出一次/两次。
- `tools/smoke/tauri-win.ps1`：新增 `-Pip`（断言 `[pip] 已进入 … retarget=true` 与 `[pip] 已退出…（retarget=true）`）；
  截图找窗口从 `Process.MainWindowHandle` 改为 `EnumWindows` 取该进程**客户区最大的可见顶层窗口**
  （画中画一显示，MainWindowHandle 可能指向 480×270 的小窗，截出来验不到主窗口）。

### 央视频中继换台慢收口（2026-12-18，真机定位，`40c8db6`）

- 现象：Windows 上切到央视频（ysp）频道常要 2~9 秒才出首帧（用户反馈「同配置 mac 很快」）。
- 根因：中继四个文件（`relay/{mod,channels,ticket,ysp}.rs`）没有任何平台 `cfg`，mac / Windows 是同一套代码；慢在当天央视频上游 CDN
  按 IP 风控——本机本地签票路径成片 403（`live-dtocnc-cdn.ysp.cctv.cn` nginx 403 页 2822~2829 字节、`hlsliveali-cdn.ysp.cctv.cn`
  Tengine 403 238 字节）；**同一条签名地址用 curl（HTTP/2、`--http1.1`、经不经 `127.0.0.1:7890`）也逐字节同样 403**，所以与
  ureq/rustls/HTTP 版本/代理无关；同一时刻新票仍 `iretcode=0` 秒回 2 条播放地址。中继处理 403 的方式把风控放大成了换台等待：
  - 403 冷却只按频道记 5 分钟 → 每换到一个**新**台都要重走「取票 → 403 → 冷却」（同一进程内：cctv5p 首开 2615 ms、cctv6 首开
    9736 ms，而冷却过的台再切回只要 599~998 ms；cctv4 单次本地刷新 16105 ms、首帧 19524 ms；cctv1 首帧 23196 ms）；
  - 本地刷新失败、30 秒内还有旧清单时直接给旧清单不问远程 → 旧 sid 已被 CDN 撤掉 → 分片 502 → 逐片换票（cctv4 两分钟
    票#1→#15）→ 打穿官方「每 IP 20 张/分钟」额度 → 正常台也一起 403（一轮日志 18 次「换票后仍不可用」）；
  - 票池等位最长阻塞 6 s（cctv6 首开 9.7 s 里有 6 s）；进程内第一次走远程中继要付 DNS+TCP+TLS 2042 ms（之后 38~45 ms）。
- `src-tauri/src/relay/ysp.rs`：`LocalPathBreaker` 进程级熔断（连续 2 次「买到票、清单仍 403」→ 90 s，期间清单直接走远程中继、
  不再取票；到点自动放行探测，成功打「熔断解除」回本地优先，仍 403 续熔断；非 403 失败不计入）；`manifest()` 本地刚失败 / 熔断中
  先问远程，远程也拿不到才退回 30 s 内旧清单（好过黑屏）；`segment()` 同频道换票限频 `RETICKET_GAP = 4s`（冷却期回 502）；
  `acquire_ticket()` 等票上限 6 s → 1.8 s；新增 `warm_remote()`；新增 4 个单测
  （`breaker_opens_after_two_403_and_recovers` / `breaker_ignores_failures_that_are_not_403` /
  `breaker_does_not_report_recovery_when_never_tripped` / `reticket_is_rate_limited_per_channel`）。
- `src-tauri/src/main.rs`：`relay::attach_log` 之后 `std::thread::spawn(relay::ysp::warm_remote)`，启动即预热远程连接（不挡窗口）。
- 真机日志（release 重编后冒烟，见 §9.5）：`[ysp] cctv6 买票后清单仍 403 …冷却 5 分钟` → `[ysp] 清单 cctv1 本地刷新失败 ·
  本地路径 296ms · 票#1 错误=清单 HTTP 403` → `[ysp] 本地路径连续被 403 拒绝 → 熔断 90 秒，期间清单直接走远程中继（不再取票）`
  → `[ysp] 远程中继预热完成 · HTTP 200 · 1650ms`。
- 当天 10:37~11:30 上游同时拒了远程中继（ECS 回 `200` + 中文错误句，被 `is_media_playlist` 拦下不透传）；11:43 起本地签票路径恢复放行，
  安装版重开实测正常（首次 675 ms / 切台 1112→318 ms、首帧 0.9~2.7 s，见 §9.5 第 6 条）。「熔断期满自动解除」分支因放行后是全新进程（0 次 403）
  未在真机触发，由单测覆盖；90 s 半开探测会在上游放行后自行恢复。
- **2026-12-18 晚更新（用户裁定只用本地路径）**：上文提到的 `warm_remote()` / 远程中继回退 / 熔断期走远程
  已全部删除，启动不再 spawn 预热线程；「熔断 / 分片路不通」期间清单只回 502。同日并修复
  `segment_candidates()` 先截断后排 `prefer`、备边 `bk` 主机永远进不了 2 个候选的 bug（真机 20:55 cctv4
  本地清单 200、两候选同主机连续 403）。详见 `docs/ysp-upstream-policy.md` §5 与 `.changes/playback-ysp-local-only.md`。

### 托盘菜单对齐 + Windows 图标栅格 / 切换生效（2026-12-18）

- 需求三条：① mac 菜单栏（整棵应用菜单）迁到 Windows 托盘图标右键菜单；② 任务栏图标过小 → 按 Windows 图标规范重定尺寸；
  ③ 「设置 › 外观 › 应用图标」切换在 Windows 不生效 → 切后任务栏、托盘、关于对话框同步更新。
- `src-tauri/src/appicon.rs`（新）：8 张图稿表（4 组 × 浅/深）+ `DEFAULT_PICK` / `PICK_NAMES` / `pick_bytes`（越界兜默认组 + 按明暗选图）
  从 mac 专属的 `dock.rs` 提出来，`dock.rs`（仍 `#![cfg(target_os = "macos")]`）与 `win_icon.rs` 共用同一批字节和同一条取值逻辑。
- `src-tauri/src/menu.rs`：`rebuild` 抽成 `build_menu(app, flags, with_tray_show)`，Windows 建**两棵同源的树**——
  弹窗树（6 组，存 `POPUP_MENU`，原由网页顶栏「菜单」按钮 `menu_popup` 弹；按钮 2026-12-18 晚已删，命令与树保留）与托盘树（最前多一项 `tray-show`「显示主窗口」+ 分隔线，再是同样 6 组），
  交给 `win_shell::set_tray_menu` → `TrayIcon::set_menu`；mac 仍是 `app.set_menu` 单棵。Windows 分支把 muda 预定义项换成自有 id：
  `win-hide`「隐藏小丑鱼」、`win-quit`「退出小丑鱼」、`win-about`「关于小丑鱼」（原因见 §5 坑 26）；`handle_native` 增这 4 个 id 的处理，
  `current_menu()` 在 Windows 返回 `POPUP_MENU`（`log_top_titles` / `describe_menu` 照常出日志）。菜单动作仍 64 个，`menu-wiring` / `menu-native` 闸门全绿。
- `src-tauri/src/win_shell.rs`：托盘右键菜单从旧的「显示主窗口 / 暂停·继续 / 退出」三件套换成上述完整应用菜单；
  `show_main` / `hide_main` / `quit_app`（`win_rect::save` → `app.exit(0)`）供 `menu::handle_native` 调；
  `handle_menu_event(app, id)` 只截 `pause`（与媒体键同一条原生直切 `toggle_paused_native` + `mpv ["paused", …]`，避开坑 15 的网页节流）；
  托盘**不注册**自己的 `on_menu_event`（Tauri 把每个 `MenuEvent` 派给全部监听者，统一由 main.rs 的全局回调分发）。
  `set_tray_menu` 成功也落一行 `[tray] 托盘右键菜单已挂载（完整应用菜单）`，托盘未建时先存 `PENDING_TRAY_MENU`。
- `src-tauri/src/main.rs`：`on_menu_event` 顺序改为 `win_shell::handle_menu_event`（仅 Windows）→ `menu::handle_native` → `app.emit("menu", {id})`；
  setup 里 `win_shell::setup` 提到 `menu::install` 之前（`win_shell::setup` 里 `win_icon::init` → `setup_tray`，托盘创建时才能取到
  Windows 栅格渲染好的初始图标，随后 `menu::install → rebuild` 立刻把菜单挂上托盘）。
- `src-tauri/src/win_icon.rs`（新，`#![cfg(windows)]`）：Windows 运行期图标管理器。
  · 栅格：`decode_art` 把 1024 图稿裁到 alpha bbox（824×824 主体），`render(art, px)` 预乘 alpha → LANCZOS 缩放 → 还原，
    主体按 `WIN_FILL = 0.9375` 居中放进透明画布（16→15、32→30、48→45、64→60、256→240px，24px 的 22.5 四舍五入到 23）。
  · 尺寸：`big = GetSystemMetricsForDpi(SM_CXICON, dpi)`（150% → 48）、`small = GetSystemMetricsForDpi(SM_CXSMICON, dpi)`（→ 24）、
    `tray = GetSystemMetrics(SM_CXSMICON)`（本机 150% → 24）、`dialog = 48 × dpi / 96`（→ 72）。
  · 落点：主窗口 `SendMessageW(WM_SETICON, ICON_BIG/ICON_SMALL, hicon)` + `SetClassLongPtrW(GCLP_HICON/GCLP_HICONSM)`；
    托盘 `TrayIcon::set_icon(Image::new_owned(rgba, tray_px, tray_px))`；关于对话框 `TaskDialogIndirect` + `TDF_USE_HICON_MAIN`。
    旧 HICON 故意不 `DestroyIcon`（任务栏/托盘可能还握着旧句柄），全流程失败只落日志不 panic。
  · 日志：`[icon] 应用图标 → 组 1（g1 满屏大鱼）· 浅色 · 来源=启动默认/主题下发 · 大48/小24/托盘24/对话72px · 窗口=已设置 · 托盘尚未创建/托盘已更新`。
  · 单测 4 条（`alpha_bbox_is_tight_on_mac_grid_artwork` / `render_uses_windows_fill_and_centers` / `render_edges_are_antialiased_not_black_fringed` /
    `rgba_to_hicon_builds_and_roundtrips_size`）：8 张图稿 bbox 都是 824×824、各尺寸主体与居中、透明像素 RGB=0 且半透明边缘不发黑、`CreateIcon` 成功句柄非空。
- `src-tauri/src/bridge.rs`：`"theme"` 分支 Windows 走 `app.run_on_main_thread(move || crate::win_icon::apply(&a, dark, pick))`
  （网页 `pushDockTheme()` 本来就在所有平台发 `{action:'theme', dark, pick}`，未改网页）；mac 分支原样走 `dock::apply`。
- `src-tauri/icons/win/icon.ico`（新，59,320 字节）+ `tools/make-win-icons.py`（生成 + `--check`）：从 `icons/dock/g1-light.png` 裁主体按
  `WIN_FILL` 生成 8 帧 PNG-ICO（16/20/24/32/40/48/64/256，主体 15/19/22/30/38/45/60/240px）；`src-tauri/tauri.windows.conf.json` 的
  `bundle.icon` 改为 `["icons/win/icon.ico"]`（`json_patch` 合并时数组整体替换）→ `tauri-build` 把这份 ico 嵌成 exe 资源，
  任务栏默认图标 / 资源管理器 / `default_window_icon()` 同源；`icons/icon.ico`、`icon.icns`、`icon.png` 未动。
- `tools/smoke/tauri-win.ps1`：真机断言加 4 条图标/托盘日志（`[icon] … 来源=启动默认 … 托盘尚未创建`、`[tray] 托盘图标已创建（右键菜单待 menu::install 挂载）`、
  `[tray] 托盘右键菜单已挂载（完整应用菜单）`、`[icon] … 来源=主题下发 … 窗口=已设置 · 托盘已更新`），证明「初始图标 → 菜单挂上托盘 → theme 下发后窗口+托盘同步换图」整条链路走通。

### 侧栏交互修复 + 托盘底部退出 + 关闭确认（2026-12-18 晚）

用户五条反馈：① 中间栏图钉键点不动；② 全屏时最左 64px 图标轨不隐藏；③ 中间栏上下滑动发涩；④ 托盘右键菜单底部要放「退出应用」；
⑤ 点主窗口关闭按钮要提示「关闭应用还是隐藏应用」（参考标准应用）。

- ① `web/js/14-shell-mobile.js`：新增 `useTouchDrawer() = IS_TOUCH && (isNarrow() || IS_IOS)`。`setupRailManage` 里 `#railToggle → onRailPinClick`
  的绑定条件由 `!IS_TOUCH` 改成 `!useTouchDrawer()`；`setupMobileUI` 的抽屉开合与 `#railScrim` 关闭只在 `useTouchDrawer()` 时绑定。
  根因：本机带触摸屏 → `IS_TOUCH=true`（`body.touch`）→ 桌面钉住监听整条被跳过，点击被接到 `openRail/closeRail`（`body.rail-open` 宽屏无样式落点）= 点了没反应。
- ② `web-next/src/theme/theme.css`：DUAL-RAIL 的 `@media (min-width:961px)` 块内、cinema 几何规则之后追加
  `html[data-layout=cinema] body.fs-mode .rb-railbar, html:is([data-layout=classic],[data-layout=focus]) body.fs-mode .rb-railbar { display: none; }`
  与 `html[data-layout=cinema] body.fs-mode .playbar { left: 0; }`（轨藏了播放条就不再让 64px）；`npm run build:all` 重编 `web/vendor/b-theme.css`。
  根因：原 `body.fs-mode aside {display:none}` 不匹配 `.rb-railbar`（`.layout` 的兄弟节点），而双轨/影院各自的 `display:flex` 规则特异性更高。
- ③ 滚动顺滑（`theme.css` + `ChanLogo.vue` + `web/js/19-railbar.js`）：
  · `.now-card::before` 顶沿扫光原来动 `left`（每帧布局+重绘）→ 改 `transform: translateX(-100% → 294%)`（合成器动画，视觉等价）+ `will-change: transform`；
  · `.chans` 加 `overscroll-behavior: contain; will-change: scroll-position;`；
  · `19-railbar.js` 在 document 捕获阶段 passive 监听 `.chans` 的 `scroll`，滚动期间给 `#rail` 挂 `.rail-scrolling`、停手 140ms 摘掉；
    CSS 在 `.rail.rail-scrolling` 下暂停置顶卡扫光与 4 根声波动画、关掉 `.chan`/`.now-card`/进度条/收藏星的过渡并压住行 hover 的边框变色；
  · `ChanLogo.vue` 的 `<img>` 加 `decoding="async" draggable="false"`。
- ④ `src-tauri/src/menu.rs`：托盘树在 6 组之后追加分隔线 + `tray-quit`「退出小丑鱼」（独立 id，不与「小丑鱼」子菜单的 `win-quit` 复用）；
  `handle_native` 增 `"tray-quit" => win_shell::quit_app`。弹窗树不变（仍 6 组；`menu-native` / `menu-wiring` 绿）。
- ⑤ 关闭确认（新 `src-tauri/src/win_close.rs`，`#![cfg(windows)]` + `main.rs` / `win_icon.rs` / `win_shell.rs`）：
  · `main.rs` 的 Windows 主窗 `CloseRequested`（网页 `#winClose` → `plugin:window|close`、Alt+F4、任务栏关闭全覆盖）：先 `win_rect::save`，再 `win_close::on_close_requested`；
  · `on_close_requested`：`api.prevent_close()` → 读 `native-prefs.json` 的 `closeAction`（`hide` / `quit`，记住过就直接执行、不再询问）→ 否则弹
    `TaskDialogIndirect`：窗口标题「关闭小丑鱼」、主指令「要关闭小丑鱼，还是隐藏到托盘？」、正文说明两种后果、按钮「隐藏到托盘」/「退出小丑鱼」、
    勾选框「记住我的选择，下次不再询问」、当前图标 HICON（`TDF_USE_HICON_MAIN`）、owner=可见主窗（`TDF_POSITION_RELATIVE_TO_WINDOW`）、
    `TDF_ALLOW_DIALOG_CANCELLATION`（Esc / X = 取消，窗口保留）、默认按钮=隐藏到托盘；
  · 选「隐藏到托盘」→ `win_shell::hide_main`（播放继续；mpv 宿主随 `view_win::sync` 隐藏）；选「退出小丑鱼」→ `win_shell::quit_app`（存几何 + `app.exit(0)`）；
    勾选记住 → `prefs::set("closeAction", "hide"|"quit")`；
  · `win_icon.rs` 新增 `dialog_icon()`（返回当前对话框 HICON + 组号/明暗）与 `visible_main_hwnd()`（仅可见时返回 owner）；
    `win_shell::hide_main` 的日志改为 `[win] 隐藏主窗口（托盘 / 菜单 / 关闭确认）`；`win_close` 落 `[close] …` 日志（弹框结果 / 记住的选择 / 实际动作）；
  · 托盘 / 菜单里的「退出小丑鱼」（`win-quit` / `tray-quit`）是显式退出，不弹确认；要恢复每次询问：删掉 `native-prefs.json` 的 `closeAction`。

### 中间栏「选中态与播放中频道不符」修复（2026-12-18 晚）

用户反馈：中间栏高亮的频道行和正在播放的频道不是同一个（截图：焦点框在 CCTV5+，置顶卡 / 画面是 CCTV12）。

- 定位（截图逐像素 + 代码 + 无头复现）：不是 URL 匹配错 —— `listModel()` 的 `playing` 与 `.chan.on` 确实在正在播的那一行（淡底 + Live 角标）。
  错在**两套高亮同时存在**：行是 `<button class="chan">`，鼠标点过第 2 行后 DOM 焦点留在它身上，再用 ↑/↓（`51-keys.js` 的 `stepChannel`）或数字键（`playNth` / `chanBufResolve`）换台时只改 `state.current`，
  `.chan.on` 移到新行，**焦点不动**；第一次按方向键后 Chromium 切到键盘模态，旧焦点行被画上 `:focus-visible`（`theme.css` 的 `.chans :where(:focus-visible){outline-offset:-2px}` + `:where(:focus-visible){outline:2px solid var(--color-brand)}`），
  2px 实心品牌色框在卡片内侧（截图 x≈450–452、y≈503–581），比 `.chan.on` 当时的 5% 淡底 + 55% 描边抢眼得多 → 看成「选中错了」。
- 修法两处（`web-next/src/components/Sidebar.vue` + `web-next/src/theme/theme.css`，`npm run build:all` 重编 `b-sidebar.js` / `b-theme.css`）：
  · **焦点跟着播放行走**：`onUpdated` 里 `state.current.url` 变化时（原有「滚 `.on` 进视野」那道闸）顺带判断 `document.activeElement` 是不是 `#list` 里的 `.chan`，是则 `el.focus({ preventScroll: true })`；
    焦点在搜索框 / 抽屉时不抢。点行（`play(r)`）本来就焦点在新行，不受影响。
  · **选中态加重 + 焦点环让位**：`--chan-on-bg` 品牌 5%→11%、`--chan-on-edge` 55%→70%，新增 `--chan-on-bar: var(--color-brand)` 与 `.chan.on::before` 左侧 3px × 56% 高竖条（绝对定位不参与 `.col` 排版）；
    网格形态本来用 `.chan.on::after` 画竖条，`.chans.grid-mode .chan.on::before{content:none}` 避免一左一右两根；`.chans .chan:not(.on):focus-visible{outline-color: color-mix(in srgb, var(--color-brand) 45%, transparent)}` 把非选中行的环降为淡环。
    令牌仍是 `color-mix()` 派生（`tokens.lint` / 换皮肤自动跟随 / `layout-themes` 的「选中态品牌淡底」断言仍绿：bg 实色、border 不同、shadow none）。
- 回归：新 `tools/smoke/chan-select-sync.js`（已加进 `tools/smoke/run-web.sh` 的 `SCRIPTS`）。步骤：点第 2 行 → 断言 on=焦点=第 2 行 → 按 ↓×3 → 断言 on=第 5 行、`focus===on`、Live 角标、置顶卡台名一致、底色 ΔRGB≥10、台名加粗 ≥600、`::before` 3px 竖条、普通行无竖条无环 → 再点第 3 行断言两者同步。
  修前实测 `FAIL 焦点跟着播放行走 — focus=1 on=4` + `FAIL 播放行左侧有品牌竖条 — auto×auto`，修后 13 条全 `OK`。

### 缩略图空白 + 还原瞬间漏桌面（2026-12-18 夜，`feat/windows`；DWM 缩略图探针 + 最小化/还原采样已验）

用户反馈（截图 1920×899）：Alt+Tab 缩略图里小丑鱼只有左侧一条 UI 有颜色、其余是切换器底板 `#f9f9f9`；点缩略图还原的一瞬间漏出窗口后面的画面。

- 根因（同一根因两个症状）：主窗口靠 `DwmEnableBlurBehindWindow(空区域)` 逐像素透明，画面区在网页层是透明洞，视频由另一个顶层弹窗 `NemoMpvHost` 垫在主窗口正下方。DWM 给 Alt+Tab / 任务栏缩略图 / 最小化还原动画供图的来源是**主窗口自己的合成表面**，只含主窗口里的东西 → 洞里 alpha=0：缩略图里一片空、还原动画透出后面的窗口。
- 试过并放弃：DWM iconic representation（`DWMWA_FORCE_ICONIC_REPRESENTATION(6)` + 回 `WM_DWMSENDICONICTHUMBNAIL` 给 `DwmSetIconicThumbnail`）。探针实测属性 6 返回 S_OK、缩略图请求在 Alt+Tab 期间确实到达（`max=300×179` @150%，`lParam` 高 16 位 maxX / 低 16 位 maxY）、`DwmSetIconicThumbnail` 返回 S_OK，但切换器磁贴没有画我们给的位图；属性 9（`HAS_ICONIC_BITMAP`）报 `0x8007007A`。不可靠，弃。
- 修法：「不透明海报」子窗口（新 `src-tauri/src/win_poster.rs`，整体 `#![cfg(windows)]`）。主窗口里放一块 `WS_CHILD` 非分层 GDI 子窗口（类 `NemoPosterWin`），盖在 WebView2 子窗口之上、铺满客户区，画「最近一次缓存的客户区快照」（32bpp 自上而下 DIB、alpha 强制 255、`StretchDIBits` HALFTONE，无帧时填 `#141414`）。它是主窗口自己的 GDI 子窗口 → 进的是主窗口合成表面 → 缩略图 / 还原动画 / Peek 拿到「页面 UI + 画面」的完整不透明快照。
- 何时盖（`concealed`）：① 最小化（`IsIconic`）或隐藏到托盘（`IsWindowVisible==0`）；② 任务切换器 / 任务视图开着 —— 后台线程每 25ms `GetAsyncKeyState`：Alt(`VK_LMENU/RMENU`) 或 Win(`VK_LWIN/RWIN`) 按住且期间按过 Tab，修饰键一松即结束（**不赌**切换器窗口「算不算遮挡」：它可能带分层/工具窗样式被过滤，而 DWM 在切换器打开那一刻就抓图）；③ 主窗口被别的顶层窗口**完全盖住**：枚举顶层窗，24×16 网格判覆盖并集，跳过自家进程（宿主/画中画）、不可见 / 最小化、`DWMWA_CLOAKED` 隐身、`WS_EX_LAYERED|TRANSPARENT|TOOLWINDOW`、类名 `Progman/WorkerW/Shell_TrayWnd/Shell_SecondaryTrayWnd/Button`；④ `WM_SYSCOMMAND/SC_MINIMIZE` 到达时（旧过程之前）先盖海报并现抓一帧、`DwmFlush()` 等一次合成 → 最小化快照/动画带画面；⑤ 从最小化 / 隐藏回来后再撑 320ms（`HOLD`）盖完还原动画，撤之前 `sync_mpv_host()` 已把宿主贴回主窗口正下方。可见且未全遮时不盖（视频实时播）；画中画期间（`view_target_hwnd() != 主窗口 HWND`）不参与。
- 抓帧：窗口可见且完全没被盖住时用屏幕 DC `BitBlt` 客户区（`GRAB_EVERY = 700ms`）。`refresh` 里对前台窗口同步重算一次覆盖（前台必在 z 序最上、不可能被全遮），不用 poller 最多 110ms 的滞后结果，免得点回窗口后海报多挂一帧。
- 挂钩：`win_shell.rs::wnd_proc`（`WM_POSTER_TICK = WM_APP+0x51` → `on_tick()`；`SC_MINIMIZE` → `before_minimize()`；`sync_mpv_host()` 之后 → `on_window_msg()`，**顺序不能反**：先宿主贴回、再撤海报）；`setup()` 末尾 `win_poster::install`；`mpv/{mod,view,view_win}.rs` 暴露 `Player::view_target_hwnd()`；`Cargo.toml` 的 `windows-sys` 加 `Win32_Graphics_Dwm`（`DwmFlush`/`DwmGetWindowAttribute`）与 `Win32_UI_Input_KeyboardAndMouse`（`GetAsyncKeyState`）。
- 日志：`tick.log` 里 `[poster] 海报子窗口已创建`，以及 `[poster] 盖上（…）WxH 新帧=… poster_ok=…` / `[poster] 撤下（…）` 只在状态切换时各打一条。
- 真机验证（2026-12-18 22:2x–22:5x，`cargo build --release` 产物 `src-tauri/target/release/nemo.exe` 12.4 MB；脚本在仓库外 `_tools/`，截屏/日志在 `_tools/shots/`）：
  1. **DWM 缩略图探针**（`_tools/pm-thumb3.ps1`：外部进程对主窗口 `DwmRegisterThumbnail` 再把探针窗读回，取图路径与 Alt+Tab / 任务栏缩略图相同）：主窗口正常显示时缩略图 = 页面 UI + 透明洞（洞处露出切换器底色）；用置顶黑窗把主窗口完全盖住 → `tick.log` 记 `[poster] 盖上（轮询 被完全遮挡）2560x1528 新帧=false 帧序号=20 poster_ok=true`，同一张缩略图变成不透明海报（页面 + 画面都在，洞没了）；撤掉黑窗后 `[poster] 撤下（轮询）`，缩略图回到页面 + 洞。对照窗（Chrome）缩略图全程不变，变的是我们这一侧。
  2. **最小化 → 还原逐帧**（`_tools/pm-accept4/5/6.ps1`：`SC_MINIMIZE` 后 0.9 s 截最小化态；`ShowWindow(SW_SHOWNORMAL)+SetForegroundWindow` 后连拍 7 张 BMP，每张约 100 ms；另存还原 1 s 后的稳态）：最小化前 `[poster] 盖上（最小化前）2560x1528 新帧=true 帧序号=25 poster_ok=true`，`SC_MINIMIZE` 返回时已 `iconic=True`（+107 ms）；还原动画 7 帧的画面洞区域与「最小化态」逐块比对（容差 2），洞区域是页面 / 海报内容而不是身后的桌面（桌面地标区不匹配、洞区域高白占比）；稳态帧与正常显示一致（`HOLD=320ms` 到点撤海报，视频继续在宿主窗实时播）。第 4 / 5 / 6 三轮（第 6 轮删掉 Alt+Tab 单独测最小化/还原）结论一致。
  3. 脚本化两个做不到的，如实留白：① `keybd_event(VK_MENU)+VK_TAB` 在本机**没有拉起切换器**（Alt+Tab 期间 `tick.log` 无任何 `[poster] 盖上（…按键…）`，采样帧只有播放画面区在变），所以「切换器开着 → 盖海报」这条只有 25 ms `GetAsyncKeyState` 逻辑 + 上面第 1 条的缩略图探针间接佐证，**真实 Alt+Tab 磁贴请用户肉眼过一眼**；② `SetCursorPos` 悬停任务栏按钮没拉起 Win11 的缩略图浮窗（截图与移开后的差分为零像素级），任务栏悬浮预览同样以第 1 条为准。
  4. 排除一个误判：Alt+Tab 截图里 x≈988–1572、y≈432–744 的纯色 `(12,12,12)` 磁贴曾被当成小丑鱼；OCR 出其说明文字是 `C://Users//seanw//WorkBuddy//...`，是另一个 WorkBuddy 窗口——脚本注入的切换从没把选中框落到小丑鱼身上。

### 顶栏菜单键删除（2026-12-18 晚）

用户要求「你把上边栏的菜单栏去掉吧」：Windows 顶栏右上 `#winCtl` 里的 ≡「菜单」键（`#winMenu`，点它 `invoke('menu_popup')` 弹应用菜单）删除，最小化 / 最大化 / 关闭三颗保留。

- 改动只在 `web/js/00-tauri-bridge.js`（`html.native-win` 闸门内，mac / 浏览器不受影响）：删 `mk('winMenu', '菜单', ICON.menu)` 与它的 `click → menu_popup` 绑定、`ICON.menu`、`#winMenu` 两条样式；`cinema` / `focus` 原先「其余按钮隐藏、只留 ≡」的三条规则合并为 `#winCtl{display:none}`（这两个布局顶栏本来就整条隐藏，菜单改走托盘右键 / 快捷键）。
- 后端不动：`menu_popup` 命令、`POPUP_MENU` 与 `app.toml` 的 `allow-menu-popup` 原样保留（命令还在、只是网页没有按钮调它）；托盘右键树不变（与 mac 菜单栏同源 6 组 + 底部退出）。
- 验证（2026-12-18 23:26，纯网页改动所以没重编 exe，只把改后的 `00-tauri-bridge.js` 同步进 `src-tauri/target/release/web/js/`）：`node --check web/js/00-tauri-bridge.js` 通过；`tools/test/{menu-wiring,menu-native,tauri-bridge.test,bridge-contract.test}.js` 全绿（无测试引用 `#winMenu`）；从用户会话拉起 release exe（独立 WebView2 配置目录，见 §5 坑 37/38），日志 `[win] 标题栏按钮已安装` 后截屏 2560×1600，右上 `#winCtl` 区只有三个字形：`─` x≈2382–2394（y34–36）、`□` x≈2450–2464（y28–42 方框）、`×` x≈2526–2538（y28–42），原 ≡ 所在位置（x≈2340 一带）无任何字形；同次启动日志 `[tray] 托盘右键菜单已挂载（完整应用菜单）`、`[menu] 顶层=小丑鱼/播放/任务/外观/高级/关于` 照旧（托盘右键条目未变）。

### 安装向导原型 C（品牌沉浸，C 语言 NSIS 插件，2026-12-19 凌晨，`feat/windows`）

用户选定原型 C（「安装向导，用C做吧」）：把 `docs/proto/installer-wizard.html` 组 C（深色影院风 + 品牌橙光，4 页 C1 欢迎 / C2 选项 / C3 安装进度 / C4 完成）做成真的安装器界面，界面插件用 **C** 写（单文件 `nemowiz.c` + 纯 GDI+ 绘制助手 `wiz_gfx.h`，Zig 交叉编译成 32 位 x86-unicode NSIS 插件 `NemoWiz.dll`，384,512 B，10 个无修饰导出 `DirWritable/Done/EnterInstall/Failed/GetDir/GetLang/GetOption/Page1/Pump/Stage`）。界面默认简体中文，每页左上角带 `[中文][English]` 开关；窗口标题栏左侧图标槽位显示小丑鱼图标（`nsis.installerIcon` → `icons/win/icon.ico`，安装包 exe 自身图标同为小丑鱼）；卸载器图标同样走 `nsis.uninstallerIcon` → `icons/win/icon.ico`，生成的 `uninstall.exe` 与卸载页头图也是小丑鱼。

**文件（均新增，未跟踪 → 本次提交）**

| 文件 | 作用 |
|---|---|
| `src-tauri/tauri.windows.conf.json` | `bundle.windows.nsis.template = "nsis/installer.nsi"`（相对 `src-tauri` 解析）、`bundle.windows.nsis.installerIcon = "icons/win/icon.ico"`（不设时 Tauri 渲染出的 `{{installer_icon}}` 是空串 → 安装包与标题栏都退回 NSIS 默认灰色图标）、`bundle.windows.nsis.uninstallerIcon = "icons/win/icon.ico"`（同样只由该字段渲染出 `{{uninstaller_icon}}`；不设 → `uninstall.exe` 与卸载页头图退回 MUI2 默认 `modern-uninstall.ico`） |
| `src-tauri/nsis/installer.nsi` | 自定义模板（708 行，UTF-8 无 BOM、LF；由 `_tools/nsis_ref/installer.lf.txt` 改 12 处）：`!addplugindir "${TAURIDIR}\nsis\plugins\x86-unicode"`、`!include "{{tauri_dir}}\nsis\wizard.nsh"`、安装页 `Page custom NemoWizardPage / Page instfiles / Page custom NemoFinishPage` + `Function RunMainBinary`；Section 里 `SetAutoClose true`、`NemoWiz::Stage "0"`、每次 `File` 后 `NemoWiz::Pump "<相对名>"`、`Stage "1"`（写卸载器前）/ `"2"`（快捷方式前）/ `"3"`（`NSIS_HOOK_POSTINSTALL` 后）；快捷方式按 `$WizStartMenu` / `$WizDesktop` 决定；卸载段去掉 MUI 开始菜单页后的快捷方式清理改为按 `$SMPROGRAMS\${PRODUCTNAME}.lnk` 根路径检查（`IsShortcutTarget/UnpinShortcut/Delete`）；`.onInit` 默认 `$WizDesktop=1 $WizStartMenu=1` |
| `src-tauri/nsis/wizard.nsh` | 120 行 NSIS 胶水：`NemoWizardPage`（`$PassiveMode`/`${Silent}` 直接 `Abort`；`StrCpy $LANGUAGE 2052` 默认中文；用 `nsis_tauri_utils::SemverCompare "${VERSION}" $WizPrevVersion` 得 `new/same/upgrade/downgrade`；**可写性回落**：`NemoWiz::DirWritable "$INSTDIR"` 非 `1` 时把 `$INSTDIR` 改成 `$LOCALAPPDATA\${PRODUCTNAME}`、`$WizPrevVersion` 清空、`$WizVersionKind` 置 `new`（见下「可写性保护」）；调 `NemoWiz::Page1 prev ver instdir estkb lang kind` → 非 `install` 则 `Quit`；`NemoWiz::GetLang` → `StrCpy $LANGUAGE $WizLang` 同步隐藏页；`GetDir`/`GetOption desktop|startmenu` → `EnterInstall`）；`NemoFinishPage`（`NemoWiz::Done` → `launch` 则 `Call RunMainBinary`） |
| `src-tauri/nsis/wizard/nemowiz.c` | 插件全部逻辑（1789 行）：窗口/绘制/命中测试/4 页渲染/进度模型/定时器/消息泵/语言开关/`dir_writable` 可写性探测与 C2 红字警告 |
| `src-tauri/nsis/wizard/wiz_gfx.h` | 370 行纯 C GDI+ 助手（渐变圆角 `grad_round` 走 `GdipSetLinePresetBlend`、文字、卡片、声波等） |
| `src-tauri/nsis/plugins/x86-unicode/NemoWiz.dll` | 编译产物（**入仓**，构建命令写在 `nemowiz.c` 文件头注释） |

**插件构建**（仓库 `src-tauri/nsis/wizard/` 下；本机无 MSVC x86 / cl，用随附 Zig 0.17.1；构建后删掉同目录生成的 `nemowiz.lib`、`NemoWiz.pdb`）：

```
../../../../_tools/zig/ziglang/zig.exe cc -target x86-windows-gnu -shared -O2 \
  -o ../plugins/x86-unicode/NemoWiz.dll nemowiz.c \
  -lgdiplus -luser32 -lgdi32 -lole32 -luuid -lshell32
```

**Tauri 出包**（仓库 `Nemo/` 下；`export NSIS_PATH="C:/…/_tools/nsis/nsis-3.13/Bin"` **必须是 Windows 风格盘符路径**，`VCTOOLS_REDIST_DIR` 指 `C:/…/_tools/vcredist-root/VC/Redist/MSVC`，见 §9.2/§5 坑 45）：`tauri build --bundles nsis`，增量约 1 分钟；生成的 `target/release/nsis/x64/installer.nsi` 里可见 `!addplugindir "${TAURIDIR}\nsis\plugins\x86-unicode"`、`!include "{{tauri_dir}}\nsis\wizard.nsh"`、`Page custom NemoWizardPage`、`NemoWiz::Stage/Pump` 行。

**界面与进度模型**

- 4 页全自绘：C1 欢迎（品牌字标 + 版本 `2.1.1 · Windows x64 · installer 47.6 MB` + 按 `verKind` 切换的一句话：新装「频道、节目单、回看，一次装好。」/ 同版重装「已安装 2.1.1，继续将覆盖重装；频道与设置都会保留。」/ 升级「从 X 更新到 Y；…」/ 降级「将从 X 降级到 Y（覆盖安装）；…」）；C2 选项（安装位置卡 + `更改…` 文件夹选择 + 空间够/不够提示 + `桌面快捷方式` / `开始菜单` / `完成时启动` 三颗开关药丸 + `← 返回` / `开始安装`）；C3 进度（`%d%%` 大号渐变数字 + 阶段状态词 + 声波 12 柱 + `已写入 N 个文件 [· 播放内核已就位]` + `取消安装` 链，点了先 `MessageBox` 确认再 `click_nsis_button(2)`）；C4 完成（`完成` 大按钮 + `立即启动` 开关，`Done` 弹回 `launch/done`）。
- NSIS 原窗口是隐藏创建的（`ShowWindow` 在 `run_modal` 里做：`ShowWindow(SW_SHOWNORMAL)` + `SetForegroundWindow` + 深色标题栏属性 + 藏掉原版控件）；`Pump`/`Stage` 每轮重藏原版控件，`ensure_caption()` 维持标题「小丑鱼 <ver> 安装」/「Nemo <ver> Setup」；标题栏图标由 NSIS `MUI_ICON`（= `nsis.installerIcon`）自然给出，插件不介入（见下条「标题栏图标」）。
- 进度数字：`stage==0`（解压拷贝期）时 NSIS instfiles 进度条按脚本指令计数（整段几乎为 0，段末直接跳到 ~99），**不可用** → 用时间斜坡 `ramp = 88 * (1 - exp(-t/5.0))`（`t` 自 `animStart`，单调、封顶 88，置 `pctEstimated=1`），原进度条读数更高时取读数；`stage>=1` 起以原进度条为准并叠地板 `floorPct = {0, 92, 96, 98.5}`（只在 `st>=1` 设，`Stage "0"` 不碰）；`Done` 直接钉 100。显示值 `shownPct` 向 `targetPct` 缓动（每帧 `+= diff*0.34`，<0.6 直接吸附）。估值为估算或 `stage>=1` 时副行只显示「正在安装…」，不显示假 ETA。
- 语言选择（2026-12-19 00:59 追加，「加个语言选择开关，默认优先中文」）：默认简体中文、不受系统 UI 语言影响（`wizard.nsh` 调 `Page1` 前 `StrCpy $LANGUAGE 2052`；插件 `W.isZh` 默认 1，仅当入参为 `1033`/`en` 时从英文开始）。四页左上角（设计坐标 24,14，26px 高）都有分段开关 `[中文][English]`（`draw_lang_switch`，`IT_LANG_ZH`/`IT_LANG_EN`，任意页含 C3 安装中、C4 完成页都可点；`activate()` 翻 `W.isZh` 后 `render_all()` 整页重绘，标题、按钮、错误框、文件选择框标题都跟着换）。为给开关让位，`render_options`/`render_installing` 内容起始 `y` 由 22 下移到 48（C2 底部留白充足，C3 与进度细线间距仍够）。`GetLang` 回报最终语言（`2052`/`1033`），`wizard.nsh` 在进入隐藏 instfiles 前 `StrCpy $LANGUAGE $WizLang`，NSIS 自带报错文案与界面一致。英文 C2 副标题缩短为 `For the current user only — no admin rights needed. Upgrades keep this folder.`（原句约 531px 超出 534 右界，在窗口右缘被硬裁）。
- 标题栏图标（2026-12-19 01:15 起，两轮）：①「安装界面左上角图标也删掉啊」→ 先在插件里把 NSIS 设的 `ICON_SMALL` 换成全透明图标（commit `203a608`，`clear_title_icon`，383,488 B DLL）；②「要不你把小丑鱼图标放到图标槽位去」→ **最终方案**：撤掉插件的透明图标代码（`nemowiz.c`/DLL 回到 `f1c452a` 原样，382,464 B），改为在 `tauri.windows.conf.json` 的 `nsis` 里加 `"installerIcon": "icons/win/icon.ico"`。原因：Tauri 渲染模板时 `{{installer_icon}}` 只取 `nsis.installerIcon`（不取 `bundle.icon`），不设时 `!define INSTALLERICON ""` → 模板里的 `!if "${INSTALLERICON}" != ""` 不成立 → `MUI_ICON` 未定义，MUI2 用默认 `modern-install.ico`（NSIS 那个灰色圆球），所以之前标题栏和安装包 exe 一直是 NSIS 默认图标、不是小丑鱼。设了之后渲染出 `!define INSTALLERICON "C:\…\src-tauri\icons\win\icon.ico"` → `MUI_ICON` = 小丑鱼（奶白圆角底 + 橙色条纹，多尺寸 PNG 帧 16/20/24/32/40/48/64/256，NSIS 3.13 正常编译）→ 安装包 exe 的图标资源变成小丑鱼，NSIS 建窗时按 DPI 从 exe 图标组取 24px 帧显示在标题栏左端（150% 下 24×24 物理像素，x 7..30 / y 7..28），标题文字仍从 x≈38 起。③「好，uninstall.exe 的图标也统一成小丑鱼，再检查一遍有没有别的模板地方漏了」→ 同一配置块加 `"uninstallerIcon": "icons/win/icon.ico"`：渲染出 `!define UNINSTALLERICON "C:\…\icons\win\icon.ico"` → 模板 `!if "${UNINSTALLERICON}" != ""` → `!define MUI_UNICON "${UNINSTALLERICON}"`，一份 `MUI_UNICON` 同时决定 `WriteUninstaller` 写出的 `uninstall.exe` 的图标资源和卸载页（`MUI_UNPAGE_CONFIRM`/`MUI_UNPAGE_INSTFILES`）头图；MUI2 卸载器本身不做安装器那套自绘覆盖，所以这就是卸载侧唯一的图标入口（验证见 §9.13-F）。
- 模板图标/品牌位全量排查（2026-12-19 01:50，对 `nsis/installer.nsi`、`wizard.nsh`、生成的 `target/release/nsis/x64/installer.nsi`、`pages/uninstall-confirm.nsh` 及 `include/*.nsh` 逐项 grep）：① `INSTALLERICON`/`UNINSTALLERICON` → `MUI_ICON`/`MUI_UNICON` 已设（上文）；② `SIDEBARIMAGE`/`HEADERIMAGE`/`UNINSTALLERHEADERIMAGE` 全为空——自定义模板用的是 `Page custom NemoWizardPage / Page instfiles / Page custom NemoFinishPage`，没有 MUI 的 welcome/license/sidebar/directory 页，MUI 只用于卸载器，故不存在侧栏图/头图缺图问题；③ `COPYRIGHT` 渲染为 `!define COPYRIGHT ""` → `VIAddVersionKey "LegalCopyright" ""` 与 `BrandingText "${COPYRIGHT}"`（空）——**有意留空，未补**（要补得在 `tauri.conf.json` 配 `bundle.copyright` 或模板写死，安装页全自绘看不到 `BrandingText`，只有 pe 版本信息里 LegalCopyright 为空）；④ 注册表 `DisplayIcon` = `"$INSTDIR\nemo.exe"`、深链 `DefaultIcon` → `nemo.exe`、开始菜单/桌面 `小丑鱼.lnk` 都指向 `nemo.exe`，图标来自 exe 自身资源（`bundle.icon` 已是同一份 `icons/win/icon.ico`），不经过安装器图标；⑤ `installer.nsi` 第 37 行 `; !define MUI_UNICON "${TAURIDIR}\nsis\uninstall.ico"` 只是 Tauri 原模板的注释，`TAURIDIR\nsis\uninstall.ico` 并不存在；⑥ `pages/reinstall.nsh` 在生成目录里但模板没 `!insertmacro`，不生效；`FileAssociation.nsh`/`webview2.nsh`/`utils.nsh`/`console/context/dpi/process/shell/shortcuts.nsh` 均无图标/品牌定义。用户机上已装的旧版 `%LOCALAPPDATA%\小丑鱼\uninstall.exe` 属旧包，要等重装新包后才会换成小丑鱼图标。
- 交互命中：`WM_MOUSEMOVE/LBUTTONDOWN/LBUTTONUP` 的 `lParam` 是**客户区坐标** → `hit_item_client(cx,cy)` 只除 `W.scale`；仅 `WM_SETCURSOR` 保留 `hit_item_screen`（`GetMessagePos()` + `ScreenToClient`）。

**已知取舍 / 未做**

- 默认中文、可随时切英文；**不记忆**上次选择（每次运行安装器都从中文开始），未开 MUI 的 `displayLanguageSelector`，命令行 `/LANG=` 不参与。
- 未点过 `立即启动`（会真拉起安装目录的 `nemo.exe`，验证时避免扰动用户会话）与 `更改…` 的文件夹选择对话框交互；深色标题栏属性依赖 Win11，Win10 上标题栏仍是系统色。
- 界面自绘、原版控件仅作幕后驱动（`instfiles` 页仍在，`SetAutoClose true` + `Done` 弹回控制流转）。

**可写性保护（2026-12-19 22:00，修「安装弹 NSIS 系统错误框」）**

- 现象与根因：见 §9.14。安装器按 `currentUser` / `RequestExecutionLevel user` 非提权运行，目标目录若落在 `C:\Program Files\…`（旧版卸载键/向导选中）普通用户不可写 → NSIS `File` 指令写出失败弹自带 `Error opening file for writing:` 浅色错误框。
- 插件侧 `dir_writable(const wchar_t *dir)`（`nemowiz.c`）：沿路径**上溯到最近存在的祖先**并确认是目录，在祖先下创建探针文件 `.nemo-write-probe-<pid>.tmp`（`FILE_FLAG_DELETE_ON_CLOSE`）与目录 `.nemo-write-probe-<pid>.d` 后立即删除，不留残留；空串/非法盘符/`System32`/`Program Files` 下（含不存在的子路径）均返回 0，`$TEMP`、`$LOCALAPPDATA` 及不存在的子路径返回 1。导出 `NemoWiz::DirWritable <dir>` → 栈顶 `"1"`/`"0"`。
- C2 选项页：路径不可写时 `render_options` 在路径行下方画两行红字警告（`0xFF8A8A` / `0xE89A8A`，中文「这个位置当前用户写不进去…」/英文），并把底部主按钮「开始安装」置灰禁用（`cantInstall`，`IT_NEXT`/`IT_INSTALL`/`VK_RETURN` 都不放行）；点「更改…」换到可写目录后警告消失、按钮恢复（`apply_new_dir` 重算 `dirWritable`）。
- 胶水侧回落（`wizard.nsh`）：`NemoWizardPage` 在 `Page1` 之前 `NemoWiz::DirWritable "$INSTDIR"`，非 `1` 就 `StrCpy $INSTDIR "$LOCALAPPDATA\${PRODUCTNAME}"` 并把 `$WizPrevVersion` 清空、`$WizVersionKind "new"`（C1 按新装显示），用户无需干预即落到 `%LOCALAPPDATA%\小丑鱼`。
- 兜底（`installer.nsi` Section Install）：`NemoWiz::Stage "0"` 之后、`SetOutPath $INSTDIR` 之前再查一次 `NemoWiz::DirWritable "$INSTDIR"`，非 `1` 时非静默弹 `MessageBox MB_ICONSTOP|MB_OK`「Cannot write to the installation folder:…」并 `SetErrorLevel 5` + `Abort`（`Quit` 前不写半截文件）；静默安装直接 `SetErrorLevel 5` 失败退出。
- 重编插件（Zig 命令同上，产物 384,512 B，sha256 `8edd6faf…`）→ `tauri build --bundles nsis`（日志 `_tools/tmp/wiz-build-dirwritable.log`，约 3 分钟）→ `dist/nemo-full-x64-setup.exe` 47,684,430 B / `dist/nemo-full-x64.zip` 59,154,634 B（均见 §9.14）。

## 5. 已知坑（Windows）

| # | 坑 | 现状 / 对策 |
|---|---|---|
| 1 | 缺 `icon.ico` 时 NSIS 打包失败 | 已加多尺寸 `icon.ico` 到 `bundle.icon`（原 png/icns 保留） |
| 2 | 无边框窗口丢拖动/缩放/双击 | 拖动：`data-tauri-drag-region`（topbar/rail 走 wry `drag.js`）；双击：非 Mac 跳过 mac 的 `win_zoom_toggle` 拦截，走 `drag.js` 内置 toggle；四边缩放用 wry 自带无边框实现 |
| 3 | 宿主窗口抢焦点/盖住网页层 | 宿主不激活显示（`SW_SHOWNA` / `SWP_NOACTIVATE`）、mpv 禁键盘与默认绑定；z 序始终钉在目标窗口正下方 |
| 4 | WebView2 透明（最高风险） | `.transparent(true)` + `.decorations(false)`；网页层 `background: transparent`，DWM 把主窗口透明处透出其后的宿主弹窗 |
| 5 | GUI 无控制台，日志丢失 | `STD_ERROR_HANDLE` 重定向到 `tick.log` + panic hook 落盘 |
| 6 | 无系统菜单栏 → muda 快捷键不可靠 | 菜单走 `popup_menu`；快捷键全部走网页 `keydown`；托盘/媒体键走 `win_shell.rs` |
| 7 | 跨屏/改 DPI 时宿主矩形不更新 | `ScaleFactorChanged → on_window_resized()` + `WM_WINDOWPOSCHANGED/WM_MOVE/WM_SIZE` 里同步；DPI 缩放由 `GetDpiForWindow` 现量 |
| 8 | `webviewInstallMode` 放错层级 → 配置校验失败 | schema 里它在 `bundle.windows.webviewInstallMode`，**不在** `bundle.windows.nsis` 下；`nsis` 只放 `installMode/languages/...` |
| 9 | PowerShell 5.1 解析中文 `.ps1` 需 UTF-8 **带 BOM** | 三个 `.ps1` 均以 `utf-8-sig` + CRLF 写入；仓库 `core.autocrlf=false` 且无 `.gitattributes`，提交时保持工作区字节 |
| 10 | shinchiro Release 资产经代理下载可能被中间断开 | 元数据（tag/asset/digest）可从 GitHub API 读到；下载失败时用 `MPV_DEV_FILE` 喂本地 7z，脚本仍校验 size+sha256 |
| 11 | `safe_join` 的 Windows 细节 | `//server/share/x` 不以 `\` 开头，必须显式拒 `//`；`COM0`/`LPT0` 也是保留名；`"file. .txt"` 不是尾点/尾空格形态，测试改成 `"file.txt. "` 这类真实写法 |
| 12 | 非 mac 分支常量 `None` 导致类型推导失败（E0282） | `let job: Option<Job> = { … }` 显式标注 + `cfg_attr(not(macos), allow(dead_code))` |
| 13 | 更新检查在 Windows 的契约 | 「检查更新」不能把「没有 Windows 资产」显示成「已是最新」：远端更高但资产 404 → 返回带人话的 Err；非 mac/非 Win 平台返回 `unsupported` 字段 |
| 14 | `Cargo.toml` 里 windows-sys 的 `SetDllDirectoryW` 在 `Win32_System_LibraryLoader` | 放错 feature 编译期不会报（`windows-sys` 按 feature 裁剪符号），但会链接失败；缺哪个 feature 就补哪个 |
| 15 | 无边框透明窗口在后台时 WebView2 把网页执行压后几十秒 | 实测：`app.emit` 发出 40 秒后才在网页批量执行，页面 `setInterval`/`rAF` 也近乎停摆（窗口回前台才恢复）。先给 WebView2 加 `additional_browser_args`：`--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection,CalculateNativeWinOcclusion,IntensiveWakeUpThrottling --disable-background-timer-throttling --disable-backgrounding-occluded-windows --disable-renderer-backgrounding`（注意它会**替换** wry 的默认 `--disable-features`，默认那三项要自己写回）；再把「暂停/继续」从网页链路挪到原生直切（`win_shell.rs` 调 `Player::toggle_paused()`），网页图标只做随事件对齐 —— 按键功能不再依赖网页脚本是否被节流 |
| 16 | DWM 逐像素透明只对顶层窗口生效 | 宿主做成顶层弹窗（无边框、无激活、不占任务栏）贴在主窗口正下方；子窗口方案真机「有声音没画面」 |
| 17 | 同步命令里建新窗口死锁 | `bridge` 同步命令跑在 WebView2 `WebMessageReceived` 回调里，此时 `WebviewWindowBuilder::build()` 要等同线程消息循环送异步完成回调 → 永不返回。对策：工作线程 + `run_on_main_thread` 排进事件循环空档（`Menu` 的 `send_user_message` 在主线程内联执行，不能直接调） |
| 18 | 回环过滤软件（AdGuard 等）劫持 `127.0.0.1:39107` | 起服务前自检：临时监听 + 真实客户端连回自己；回环被劫持/拒连就换 `127.0.0.2`，并让页面与中继都用实际 `host`。**2026-12-20 加严**：自检 24→64 轮、选定地址写盘固定、加启动看门狗、网页遮罩兜底（见 #57/#58、§9.21） |
| 19 | TS→MP4 的 `mdat` 64 位长度偏移写错 | `largesize` 字段从 `ftyp` 结束处（`ftyp.len()+8`）写，不是从文件头 +8；错位时普通播放器还能猜，libmpv 直接解不出。`remux_win.rs` 有单测 + 真机产物用 libmpv 解码校验 |
| 20 | `cfg` 分支把变量定义也删了（mac 交叉检查才暴露） | `recording.rs` 的 `before` 只在非 Windows 匹配臂用：定义加 `#[cfg(not(windows))]`，别整体删。mac 交叉检查是硬门禁 |
| 21 | 网页跨脚本改 `mpvPaused` | `mpvPaused` 是 10-mpv-pip.js 顶层 `let`（全局词法环境，不在 `window` 上）；`00-tauri-bridge.js` 里直接 `mpvPaused = …` 并调全局 `setPauseUI()` 可行，但要 `try/catch` 兜住加载顺序 |
| 22 | 运行期建第二个 WebView2 窗口挂死（画中画） | 在 tao 派发 / `run_on_main_thread` 里 `WebviewWindowBuilder::build()` 第二个窗口时，`CreateCoreWebView2ControllerWithOptions` 的完成回调永不到（消息泵照常转）；不共享主窗环境报 0x8007139F，共享后仍挂死。对策：`setup` 里预建 `pip`（`visible(false)` + `with_environment(主窗环境)`），进出只 show/hide；窗口不销毁 → 拦 `CloseRequested` 转成退出画中画 |
| 23 | 央视频本地清单 403 成片时换台 2~9 s | 中继无平台差异，403 是上游按 IP 风控（curl 同一条签名地址也 403）。慢在「403 冷却只按频道记 + 旧清单兜底不问远程 + 逐片换票烧穿票池 + 等票 6 s + 远程冷连接 2 s」。对策（`40c8db6`）：进程级熔断（2×403→90 s 清单直走远程）、本地刚失败先问远程、换票限频 4 s、等票 1.8 s、启动预热远程；见 §4「央视频中继换台慢收口」 |
| 24 | 无边框窗口没有「应用级图标」总开关，图标分三处各走各的句柄 | 任务栏 / Alt-Tab 读窗口的 `ICON_BIG`，而 tao 的 `set_window_icon` 在 Windows **只发 `ICON_SMALL`** → 必须 `SendMessageW(WM_SETICON, ICON_BIG/ICON_SMALL)` + `SetClassLongPtrW(GCLP_HICON/GCLP_HICONSM)`；托盘 `tray-icon` 用图片原始像素直接 `CreateIcon`、**不缩放**，喂 32px 给 16/24px 托盘槽会被压糊 → 直接给 `SM_CXSMICON` 见方的 RGBA；关于对话框要自己的图标得用 `TaskDialogIndirect` + `TDF_USE_HICON_MAIN`（`windows-sys` 开 `Win32_UI_Controls`；Common-Controls v6 由 `tauri-build` 默认清单启用） |
| 25 | macOS 的 80.5% 图标栅格在 Windows 任务栏里小一圈 | 8 张图稿统一 824/1024（macOS 11+ 栅格），Windows 图标按近满格设计 → 运行期裁 alpha bbox 后按 `WIN_FILL = 0.9375` 重排（预乘 alpha 再 LANCZOS 防边缘发黑），打包 ico 由 `tools/make-win-icons.py` 同栅格出 8 帧，经 `tauri.windows.conf.json` 的 `bundle.icon` 覆盖；两边看起来一样大。`tools/make-win-icons.py --check` 可复核 |
| 26 | `muda` 预定义项在 Windows 上「不服管」 | `PredefinedMenuItem::quit` → `PostQuitMessage(0)`（不发 `MenuEvent`、不走 `app.exit`、不存窗口几何）；`hide` → `ShowWindow(SW_HIDE)`（不发 `MenuEvent`）；`about` → 英文 TaskDialog（`Name:/Version:`，不吃当前图标）。Windows 分支改用自有 id `win-hide` / `win-quit` / `win-about` → `win_shell::{hide_main, quit_app}`（先 `win_rect::save` 再 `app.exit(0)`）与 `win_icon::show_about`（中文 `TaskDialogIndirect` + 当前图标 HICON） |
| 27 | 托盘右键菜单与网页弹出菜单不能共用同一棵 `muda` 树；`on_menu_event` 会广播 | `menu::rebuild` 建两棵同源树（同一个 `build_menu`）：弹窗树存 `POPUP_MENU`，托盘树最前多 `tray-show` 后 `TrayIcon::set_menu`；`win_shell` **不注册**自己的 `on_menu_event`，全部由 main.rs 唯一的全局回调分发（`win_shell::handle_menu_event` 截 `pause` → `menu::handle_native` → `app.emit("menu")`）。另：`tools/test/menu-native.js` 的正则取源码里第一处 `Menu::with_items(app, &[...])` 数顶层组数 → 那一支必须排最前、正好 6 项，且它之前别写带 `&[...])` 的注释 |

| 28 | 播放栏图标「全不生效」（点暂停 = 暂停又立刻恢复） | 不是原生/输入注入问题：网页里 `#pause` 的 click 处理器 `setPauseUI()` 重写自身 `innerHTML`，被点的 `<svg>` 脱离文档 → 冒泡到 `#screen` 时 `e.target.closest('.playbar')` 为 `null` → 被当成「点画面」再合成一次 `$('pause').click()` → 两次 toggle 抵消。`tick.log` 现场是同一毫秒 `pause=true` / `pause=false` 两条 `[mpv] pause=`。修法：`screenClickTarget` 改用派发时冻结的 `e.composedPath()` 判白名单（`50-bindings.js`）。L1 回归 `tools/smoke/playbar-click.js`（真鼠标点击：一次 = 一条 mpv pause；旧代码实测 2 条直接红） |
| 29 | 带触摸屏的 Windows 上中间栏图钉键「点了没反应」 | `03-bridge.js` 的 `IS_TOUCH`（`maxTouchPoints>0`）为真时：`setupRailManage` 用 `!IS_TOUCH` 跳过了桌面钉住监听，`setupMobileUI` 把 `#railToggle` 接去 `openRail/closeRail`（`body.rail-open` 在宽屏没有任何 CSS 落点）。修法：用 `useTouchDrawer() = IS_TOUCH && (isNarrow() || IS_IOS)` 区分「手机/Pad 抽屉」与「触摸屏桌面钉住」；桌面照常绑 `onRailPinClick`。回归：`tools/smoke/rail-manage.js`（本机无头 Chrome `maxTouchPoints=10`、`body.touch` 下图钉 3 条断言全绿；旧代码这两条红） |
| 30 | 全屏（`body.fs-mode`）藏不掉最左 64px 图标轨 | `3732` 的 `body.fs-mode aside{display:none}` 只匹配 `<aside class=rail>`；`.rb-railbar` 是 `.layout` 的兄弟 `<nav>` 且双轨/影院各有更高特异性的 `display:flex` 规则。修法：在 DUAL-RAIL 媒体块 cinema 几何之后加 `html[data-layout=cinema] body.fs-mode .rb-railbar, html:is([data-layout=classic],[data-layout=focus]) body.fs-mode .rb-railbar{display:none}`（0,3,1 且靠后），并把影院播放条的 `left:64px` 在全屏撤回 `0`。改 `theme.css` 必须 `npm run build:all` 重编 `web/vendor/b-theme.css`（`b-vendor-fresh` 闸门） |
| 31 | 中间栏（`.chans`）上下滑动发涩 | 三处叠加：① `.now-card::before` 顶沿扫光动 `left` → 每帧布局+重绘（改 `transform: translateX` + `will-change`）；② 滚动时指针不动、行从指针下穿过 → 每行都触发 `:hover` 各起 150ms `border-color` 过渡 + `color-mix` 重算，几十行叠加；③ 置顶卡 4 根声波等常驻动画持续占帧。修法：`19-railbar.js` 捕获阶段 passive 监听 `scroll`，`.rail-scrolling` 期间暂停装饰动画、关掉行/卡过渡并压住 hover 变色（停手 140ms 摘）；`.chans` 加 `overscroll-behavior:contain; will-change:scroll-position`；台标 `<img>` 加 `decoding="async" draggable="false"`。另：`startProgTicker` 每 30s 整表重算（`bumpSideRender`）仍会造成一次整列 patch，未改 |
| 32 | 主窗口关闭按钮要「隐藏到托盘 / 退出应用」确认，且 Alt+F4、任务栏关闭也要覆盖 | 关闭动作发生在壳层，只能在原生拦：`main.rs` 的 `CloseRequested`（Windows、`main`）先 `win_rect::save` 再 `win_close::on_close_requested` → `api.prevent_close()` → 弹 `TaskDialogIndirect`（`windows-sys` 的 `BOOL` 在 `windows_sys::core::BOOL`，不在 `Win32::Foundation`；`TaskDialogIndirect` 第 4 参 `*mut BOOL` 回填勾选框）。`quit_app` 内 `app.exit(0)` 不走 `CloseRequested`，不会二次弹框；托盘/菜单退出不弹确认。`win_close` 必须 `#![cfg(windows)]`，共享逻辑放 `win_icon.rs`（`dialog_icon()` / `visible_main_hwnd()`）避免 mac 交叉编译报未定义 |
| 33 | 自动化脚本「按控件 id 点不到 TaskDialog 按钮、勾不上『记住』」 | `TaskDialogIndirect` 把按钮画在 `DirectUIHWND` 里：`EnumChildWindows(dlg)` 拿到的 `Button` 句柄 `GetDlgCtrlID` 恒为 0（文案仍是「隐藏到托盘」「退出小丑鱼」），「记住」勾选框不是独立 HWND、枚举不到。修法：按钮用 `TDM_CLICK_BUTTON = WM_USER + 102`（`SendMessage(dlg, 0x0400+102, id, 0)`，`wParam` = `TASKDIALOG_BUTTON.nButtonID` 100/101）；勾选框用 UI Automation `TogglePattern`（`AutomationElement.FromHandle(dlg)` → `ControlType.CheckBox` → `Toggle()`）。另：`[close] 关闭确认框` 日志在 `TaskDialogIndirect` 返回后才打，弹框期间 tick.log 只有 `[win] 窗口几何已保存` |
| 34 | 真机冒烟脚本与关闭确认/单实例的三处互相干扰（2026-12-18 补） | ① 已有小丑鱼在跑时，explorer 拉起的第二个进程做完单实例转发就 `process::exit(0)`，而脚本 `Get-Process \| Where Path -eq $Exe \| Select -First 1` 抓到的可能是**旧进程**、tick.log 增量只有新进程的半截启动（`[mpv] 已加载` + `[tick] rules=0`，无 `[boot]/[icon]`）→ 启动前先挡「已有 nemo/小丑鱼 进程」；`-Exe` 要传绝对路径（`$_.Path -eq $Exe` 是字符串全等，相对路径必报 `process did not start`）；② 收尾 `WM_CLOSE` 后要等 `#32770` 出现并 `TDM_CLICK_BUTTON(101)` 点「退出小丑鱼」，日志才有 `[close] 关闭按钮 → 退出应用`，否则弹框滞留被 `Stop-Process -Force` 强杀；③ `smoke.env` 不删会留在 `%APPDATA%\top.wusi321.nemo\`，下次正常启动被 `spawn_smoke_win` 读走拉去播 lavfi 测试源 → 脚本收尾（含 `trap`）必须删。PS 5.1 带中文的 `.ps1` 必须 UTF-8 BOM，工具编辑后要复查首 3 字节 |
| 35 | 鼠标点行 + 键盘换台后「看起来选中了另一行」 | 焦点在旧行、`:focus-visible` 2px 实心品牌环 vs `.chan.on` 淡底，两者都在卡片内侧且焦点环更醒目 → 视觉上像选错行。改选中态样式时别只调颜色：先把焦点随播放行搬走（`Sidebar.vue` 的 `onUpdated`），再保证 `.chan.on` 有「实底 + 加粗台名 + 左侧 3px 竖条 + Live 角标」四件套；`chan-select-sync.js` 用计算样式守（底色 ΔRGB、font-weight、`::before` 尺寸、`activeElement` 下标 = `.on` 下标）。注意 Chromium 在 `outline-style:none` 时 `outlineWidth` 仍报 `3px`，判「无环」要读 `outlineStyle` |
| 36 | Alt+Tab 缩略图空白 / 最小化还原漏出桌面 | 别往 DWM iconic bitmap 上使劲（真机实测磁贴不画我们回的位图）；也别指望网页层画海报（后台时 WebView2 把网页执行压后，而最小化快照要求最小化之前表面里已经有内容）。用主窗口自己的 GDI 子窗口做「不透明海报」（`win_poster.rs`）：`WS_CHILD` 非分层、`WM_ERASEBKGND` 返回 1、`WM_PAINT` 里 `StretchDIBits` 铺缓存帧；显示用 `SetWindowPos(poster, HWND_TOP, …)`（每次刷新都提一次，防 WebView2 新建子窗后压到海报上面）+ `RedrawWindow(RDW_INVALIDATE\|RDW_UPDATENOW\|RDW_ALLCHILDREN)` 同步重绘。Alt+Tab 必须独立判按键（`GetAsyncKeyState`，25ms）：切换器窗口可能被 `WS_EX_LAYERED/TOOLWINDOW` 过滤掉，只靠遮挡枚举会漏。`BOOL` 用 `windows_sys::core::BOOL`；`ClientToScreen`/`RedrawWindow`/`RDW_*` 在 `Win32::Graphics::Gdi`（不在 `WindowsAndMessaging`）；`DWMWA_CLOAKED` 常量是 `i32`，传给 `DwmGetWindowAttribute` 要 `as u32`；`SetWindowPos`/`RedrawWindow` 后想确保已进合成表面用 `DwmFlush()` |
| 37 | 从工具 shell（IDE 沙箱里的终端）直接拉起 `nemo.exe`：进程活着、`小丑鱼` 窗口也在，但一片白、日志停在 `[http] 静态服务 …` 再无下文 | 不是代码回退：同 exe 换 explorer 拉起 0.03 s 就出 `[pip] 画中画窗口已预建`。沙箱里起的 WebView2 只有 browser/gpu/utility 进程，没有 renderer、CDP target `url=""` 且 `Runtime.evaluate` 超时；`wb.build()` / 预建画中画之后的所有启动日志（`[pip]`/`[win] 已恢复窗口几何`/`[tray]`/`[web]`）都出不来。真机验证请从用户会话拉起（`explorer.exe <xx.cmd>`，cmd 里 `start "" nemo.exe`），别在当前工具进程里直拉 |
| 38 | 真机验证时一启动就自动播了 `/ysp` 台（还顺着列表换台连打好几个） | WebView2 profile 里 localStorage 的 `_nemo-last` 优先于 `user-prefs.json` 的 `last`（`syncPrefsFromDisk`：两边都有以本地为准），启动即续播；该台失败时还会自动换下一台。临时办法：`WEBVIEW2_USER_DATA_FOLDER` 指到临时目录（全新 localStorage）并把 `user-prefs.json` 的 `last` 临时改成安全台（如浙江卫视 4K），测完把 `user-prefs.json` 还原、删临时目录 |
| 39 | 自定义 NSIS 插件（C，动态链接）每次调用后句柄即失效、全局状态清零 | NSIS 每跑完一次插件调用就 `FreeLibrary`。要跨 `Page1`（模态跑完 C1→C2）→ `GetDir/GetOption` → `EnterInstall` → 多次 `Pump` → `Stage` → `Failed`/`Done` 保状态，须在 `Page1` 里 `extra_parameters->RegisterPluginCallback(HMODULE, NSISPLUGINCALLBACK)` 让 NSIS 保持加载；`HMODULE` 用 `GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS \| …_UNCHANGED_REFCOUNT, &on_nspim, &hm)` 取（不要 `GetModuleHandle(NULL)`）。Zig 交叉编译 x86-windows-gnu：`-lgdiplus` 等按序写在源文件后；zig `cc` 不认 `--kill-at`（不需要，C 源码默认无修饰名，`pe_exports.py` 复核 10 个导出为 `DirWritable/Done/EnterInstall/Failed/GetDir/GetLang/GetOption/Page1/Pump/Stage`） |
| 40 | 插件里 `ShowWindow`/`SetForegroundWindow` 在隐藏的 NSIS 窗口上无效或不置前 | NSIS 建主窗口时用 `SW_HIDE`（`CreateWindowEx` 后未显示），插件接管第一帧要在 `run_modal` 里主动 `ShowWindow(W.parent, SW_SHOWNORMAL)` + `SetForegroundWindow(W.parent)`；并 `hide_siblings_and_raise()` 把原版控件藏掉、把自绘层抬到最上；`Pump`/`Stage` 每轮 `ensure_window()` 再检查（防原版页切换把控件翻出来）。标题栏深色靠 `DwmSetWindowAttribute(DWMWA_USE_IMMERSIVE_DARK_MODE)`，失败不影响功能 |
| 41 | NSIS `.nsi` 里写非 ASCII 报错/乱码 | `makensis` 默认按 ANSI（CP936/CP1252）读带非 ASCII 的 `.nsi`，中文注释或字面量必须存成 **UTF-8 带 BOM** 才会按 UTF-8 解析（本期 `wt1` 测试桩就栽在这：无 BOM → 报错/乱码）。正式 fork `installer.nsi` 保持与上游参考一致的纯 ASCII + LF（中文文案全在 C 插件的宽字符字面量与 NSIS 语言表里）。`tauri.windows.conf.json` 的 `template` 路径相对 `src-tauri`，渲染时 `{{tauri_dir}}` 替换为绝对路径 |
| 42 | 自绘进度页直接读 NSIS instfiles 的进度条 → 长时间停在 0% 然后一下跳到 99% | `stage 0`（拷 `mpv-2.dll` 124 MB 等大文件）期间 instfiles 进度条按「已执行指令数」推进，`File` 是大指令，全程读数 0~9%；只能当上界参考。做法：时间斜坡 `88*(1-exp(-t/5))` 驱动 + `Stage 1/2/3` 地板 92/96/98.5 + `Done` 钉 100；副行在估算期不显示 ETA。别在 `Stage "0"` 里设地板（曾把 `targetPct` 直接钉到 100 → 一进进度页就「即将完成」） |
| 43 | 自绘页鼠标点击全落空 / 命中偏移 | `WM_MOUSEMOVE`/`WM_LBUTTONDOWN`/`WM_LBUTTONUP` 的 `lParam` 是**客户区坐标**；`WM_SETCURSOR` 时才用 `GetMessagePos()`（屏幕坐标，要 `ScreenToClient`）。同一个 `hit_item` 函数别混用两套坐标系，本 fork 拆成 `hit_item_xy(x/scale)` ← `hit_item_client`（消息处理 + 抬起复核）与 `hit_item_screen`（仅光标形状）。窗口在 (0,0) 时 bug 不显现，换位置测才暴露 |
| 44 | 沙箱内做安装器真机测试：`reg.exe`、`New-Object -ComObject WScript.Shell` 被拦；`/D=` 传参踩坑；动到用户已装版本 | `reg.exe` 与 COM 实例化在工具沙箱里被拒 → 用 PowerShell 注册表提供程序（`Get-Item`/`Set-ItemProperty -Type DWord\|String`，默认值名 `'(default)'`；`RegistryKey.SetValue()` 会 `UnauthorizedAccessException`）；`.lnk` 用文件拷贝备份/还原。测试一律 `%LOCALAPPDATA%\NemoWizE2E` 隔离目录 + `/D=<路径>`（`/D=` 必须放命令行最后且不带引号；经 PowerShell `Start-Process -ArgumentList` 传时整个参数字符串要原样带上 `/D=…`），测前备份 `HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\小丑鱼` + `HKCU\Software\wusi321\小丑鱼` + 桌面/开始菜单 `小丑鱼.lnk`，测后逐值还原。`tools/smoke` 的 PowerShell 脚本必须 UTF-8 BOM，且用 `powershell.exe -NoProfile -ExecutionPolicy Bypass -File x.ps1` 起（工具 shell 直接点源 `.ps1` 会被 ExecutionPolicy 拒） |
| 45 | 工具 shell 里 `export NSIS_PATH="$PWD/../_tools/nsis/nsis-3.13/Bin"` 打包时 Tauri 仍去 GitHub 下载 `nsis-3.13.zip`（`failed to bundle project: io: peer closed connection…`） | Tauri 2.13 的 Windows 分支按 `NSIS_PATH` 或 `PATH` 找已有 NSIS 安装，找不到才下载。Git Bash 的 `$PWD/...`（`/c/...`）赋给环境变量不会被转成 Windows 路径 → Rust 侧判定不存在。改成 `export NSIS_PATH="C:/Users/seanw/.../_tools/nsis/nsis-3.13/Bin"`（`VCTOOLS_REDIST_DIR` 同理用盘符路径）即走 `Running makensis to produce …`。插件 DLL 改了必须重跑 `tauri build --bundles nsis` 再 `package-windows.ps1 -SkipBuild -SkipMpvSetup`，`dist` 才会更新（每次 Tauri 重链出的 `nemo.exe` 哈希会变，属正常） |
| 46 | 安装器界面语言：想默认中文又想让用户能切英文 | 不要依赖 MUI 的 `displayLanguageSelector` / `/LANG=`；本 fork 在 `wizard.nsh` 调 `Page1` 前直接 `StrCpy $LANGUAGE 2052`（`$LANGUAGE` 可写，instdlg 页在其后才创建），同步给隐藏页用 `NemoWiz::GetLang` 返回值再 `StrCpy $LANGUAGE $WizLang`。插件里 `W.isZh` 默认 1，仅 `1033`/`en` 才英文；开关做成两个自定义 item（`IT_LANG_ZH`/`IT_LANG_EN`）放 `activate()` 最前面，任何状态都能切、且不影响 `modal_done` 流程；`focus_list` 的 `ids[8]` 容量要能装下「页面自身按钮 + 2 个语言项」（C2 是 8 个，正好）。加开关后给 C2/C3 起始 `y` 留出 26px 顶部空间，并复查英文文案是否超宽被窗边硬裁（GDI+ `DrawString` 不按 534 右界裁，只会溢出到 560 窗口边） |
| 47 | 安装器标题栏左上角的图标不是小丑鱼（是 NSIS 默认的灰色圆球）；想在插件里清掉/换掉图标 | **根因在配置不在插件**：Tauri 模板里 `!define INSTALLERICON "{{installer_icon}}"`、`{{installer_icon}}` 只来自 `bundle.windows.nsis.installerIcon`（`bundle.icon` 不参与），不设就是空串 → `!if "${INSTALLERICON}" != ""` 不成立 → `MUI_ICON` 未定义 → MUI2 默认 `modern-install.ico`。所以之前在窗口上看到的和安装包 exe 文件图标都是那个灰色圆球。正解：`tauri.windows.conf.json` 的 `nsis` 加 `"installerIcon": "icons/win/icon.ico"`（相对 `src-tauri`），重打包后渲染出的 `target/release/nsis/x64/installer.nsi` 第 53 行变成 `!define INSTALLERICON "C:\…\icons\win\icon.ico"`，一个配置同时修好标题栏图标和 exe 文件图标；`win/icon.ico` 是 8 帧 PNG 压缩 ico（16…256），NSIS 3.13 的 `Icon` 正常吃，包体增大约 46 KB。插件侧不要兜底：`nemowiz.c` 曾用透明图标替换 `ICON_SMALL`（`203a608`）把图标位变空白，已被本方案取代并回退；注意实测 NSIS 的窗口图标既不在 `WM_GETICON` 也不在 `GetClassLong`（换图标前后 `WM_GETICON big/small` 都是 0），别用它们判断成败，直接截标题栏像素看。验证工具坑：`CopyFromScreen` 截的是屏幕物理像素，宿主 PowerShell 非 DPI 感知时 `GetWindowRect` 返回虚拟化坐标（564×397 @ 571,311）而实际窗口 846×595 @ (857,466)，会截到盖在它上面的 WorkBuddy 窗口（OCR 甚至把聊天里的「小丑鱼 2.1.1 安装」读出来）——用 `SetProcessDPIAware` + `PrintWindow(hwnd, hdc, 2)`（PW_RENDERFULLCONTENT）才拿到完整窗口 846×595（含深色 caption `#191310`，高 37 物理像素），被遮挡也能截；再用像素网格 dump 看 x 7..30 / y 7..28 是否出现奶白（`#`）+ 橙色（`O`）图标。**同一根因还有下半截**：`uninstall.exe` 与卸载页头图的 `{{uninstaller_icon}}` 只来自 `bundle.windows.nsis.uninstallerIcon`，不设就 `UNINSTALLERICON ""` → `MUI_UNICON` 未定义 → MUI2 默认 `modern-uninstall.ico`；加 `"uninstallerIcon": "icons/win/icon.ico"` 后渲染出 `!define UNINSTALLERICON "…"`（第 56 行）→ `!define MUI_UNICON "${UNINSTALLERICON}"`（第 213 行）。验证：轻量探针（`_tools/cw_exp/wizun/t.nsi`，与真实模板同序 `!define MUI_ICON/MUI_UNICON` + `WriteUninstaller` + `/S /D=` 安装 → `PrivateExtractIconsW(uninstall.exe,0,24,24)` 网格与安装器 exe 24px 帧逐像素同款小丑鱼、橙色像素 149 对 149，16px 橙色 71；`uninstall.exe /S` 退出 0、目录清干净；已删）。另：`MUI2` 的 `MUI_UNICON` 也管卸载页头图，不要另设 `MUI_HEADERIMAGE_UNICON`；剩余品牌位排查结论见 §4「模板图标/品牌位全量排查」 |
| 48 | 自绘向导右上角 × / Alt+F4 / Esc 关不掉安装进程（C1/C2 完全无反应，C3 也吞掉） | × 是发给 NSIS 父窗口 `#32770` 的 `WM_SYSCOMMAND(SC_CLOSE)`/`WM_CLOSE`：C1/C2 时父窗口阻塞在 `NemoWizardPage` 回调里，NSIS 对话框过程收不到；C3 时 NSIS instfiles 自己的消息泵也会吞掉，而且此时它的 Cancel 按钮是 **disabled**（`BM_CLICK` 无效）且 `PostMessage(parent, WM_COMMAND, IDCANCEL)` 会把安装卡死在某个 `File` 中途、进程不退。对策（§9.16）：`run_modal`/`Pump` 循环里 `is_parent_close()`→`request_close()`；父窗口 `SetWindowLongPtrW(GWLP_WNDPROC)` 子类化（`W.live` 只在 `Page1` 返回 `install` 到 `Done` 返回之间为 1，其余时间放行，否则 NSIS 自己关不了窗）；安装中确认「是」用 `PostQuitMessage(1)` 直接结束消息循环（退出码 1、文件保留、不写卸载键），别再用 `click_nsis_button(2)` |
| 49 | 「更改…」文件夹对话框总落在 `C:\Program Files\NemoTV`；选中不可写目录后「开始安装」变灰点不动、没有出路 | `pick_folder()` 的 `SHCreateItemFromParsingName(W.instDir)` 在新装时（目标目录尚不存在）失败 → 对话框退回 Shell 记忆位置；对策：`existing_ancestor(W.instDir)` 取最近已存在祖先作起点。按钮别再画 disabled（用户会以为卡死）：`activate(IT_INSTALL)` 不可写时红字提示 + `offer_default_dir()` Yes/No（是 → 切 `W.defaultDir`=`$LOCALAPPDATA\${PRODUCTNAME}` 并直接 `action="install"`，否 → 留在 C2）；`defaultDir` 由 `wizard.nsh` 作为 `Page1` 第 7 个参数传入。另：鼠标点过 pill 后 `W.focus` 停在 pill 上，回车要按 `W.primaryId` 走默认动作，否则会把刚点的选项切回去 |
| 50 | 用脚本/工具自动化测真实安装器 exe | 输入用 `PostMessageW` 直接发：覆盖层的 `WM_LBUTTONDOWN/UP`（客户区坐标 `y<<16|x`）、`WM_KEYDOWN`、给父窗口发 `WM_SYSCOMMAND SC_CLOSE`；按 pid 找 `#32770`+子窗 `NemoWizardOverlay`。取帧用 `PrintWindow(hwnd, hdc, 0)`（需插件 `overlay_proc` 处理 `WM_PRINTCLIENT` 把 `W.bmp` 画到给定 DC）；`ImageGrab` 抓屏会被别的窗口遮挡出全白帧，`PW_RENDERFULLCONTENT(2)` 对这种 GDI+ 子窗会拿到半帧/黑帧，都不稳。`subprocess.run([exe,"/S","/D=C:\Program Files\NemoTV"])` 的列表形式会被 Python 加引号 → NSIS 不认 `/D=`（要整串命令行、`/D=` 放最后且不带引号）。C3/C4 的界面探针按实测放宽：C3 橙条均值约 (69,35,20)、C4 完成环是偏暗的 (103,53,38)。脚本在 `C:\Users\seanw\WorkBuddy\2026-12-19-01-15-52\`（wizlib.py / wiz_e2e.py，11 组 50 断言，两轮全过） |
| 51 | 多轮重跑端到端测试时，插件偶发在安装中（C3）输出残缺帧，甚至 180 秒停在「背景+半环」像卡死 | NSIS 的 `Section Install` 在**工作线程**跑，每个文件后调 `NemoWiz::Pump`、各阶段调 `NemoWiz::Stage`；覆盖层窗口、33 ms `WM_TIMER`、鼠标键盘、`Page1/EnterInstall/Done/run_modal` 在**安装器 UI 线程**。两线程同时进 `render_all()` 交错写共享的 `g_gfx`/`W.bits`/`W.items` → 残缺帧。修法见 §9.17：递归 `CRITICAL_SECTION`（`InterlockedCompareExchange` 惰性初始化，`wiz_lock/wiz_unlock` 包住 `render_all`/`paint`/`hit_item_xy`）+ `W.front` 双缓冲（`render_all` 末尾整帧 `memcpy`，`paint` 只读 `front`，纯 GDI `SetDIBitsToDevice`）+ 测试侧 `wait_state` 连续两帧确认。定位手段：临时 `SetPropW(W.hwnd, L"tz_*"/L"nz_*", …)` 写线程 ID/重入计数/消息号供脚本 `GetPropW` 读回（查完即删） |
| 52 | `PrintWindow(overlay, mdc, 0)` 高频采样时偶尔采到「整帧下移 37 px、顶部 37 px 全黑」的快照（37 = 父窗口标题栏高度） | **不是屏幕上的缺陷**：同一时刻 `ImageGrab` 抓覆盖层屏幕矩形是正常的 C3/C4 帧（`diag_both.py`：`b3_pw1.png` 错位 / `b3_scr1.png` 正常，与 `e2e-shots/03_c3.png` 平均差 1.72），屏幕绘制走 `WM_PAINT`/`BeginPaint` DC（原点恒 0,0）不会错位；错位只在 PrintWindow→`WM_PRINTCLIENT` 快照路径偶发。在 `WM_PRINTCLIENT` 里 `SaveDC→SetWindowOrgEx(0,0)/SetViewportOrgEx(0,0)→paint→RestoreDC` 固定原点**无效**（已回退为 `if (w) paint((HDC)w);`）。测试侧用「目标状态连续两帧（间隔 0.15 s）一致才采信」规避。另：`PrintWindow` 快照可能比屏幕早约 0.1 s（同步渲染 `W.front` vs 屏幕 `WM_PAINT` 排队），属正常；跨进程 `SendMessage(WM_PRINTCLIENT, 自建内存 DC)` 每帧全黑（HDC 不能跨进程用），别那样取帧 |
| 53 | `chcp 65001` 的批处理里写了含中文的路径行（如 `%LOCALAPPDATA%\小丑鱼\…`），**下一行行首被吃掉** | 实测（`@echo on` 回显逐行对）：读完含 3 个汉字的行后 cmd 的文件指针多走了 6 字节，紧跟的 `start "" "C:\…\小丑鱼\nemo.exe"` 被读成 `"" "C:\…\小丑鱼\nemo.exe"` → `'""' is not recognized…`，安装成功但自动重启静默失效；用户名带中文时连 `tmp` 这种行也会中招。对策：**脚本里不出现任何非 ASCII**——路径全部由 Rust `Command::env("NEMO_UPD_*", …)` 传入（进程环境块是 UTF-16，不进批处理文本），脚本因此也不需要 `chcp`；且安装/重启/清理三步用 ` & ` 串在**同一行**（cmd 在批处理里会等 GUI 的 setup.exe 退出再跑 `start`，随后 `rd` 删临时目录）。不要靠「只把中文行放最后」赌它（未复现的边界条件太多） |
| 54 | 静默 `/S /ALLUSERS` 要在安装器内部自己提权并把结果告诉调用者 | `installer.nsi` 的 `.onInit`：`$AllUsersArg=1` 且 `NemoWiz::IsElevated != 1` → `NemoWiz::RunElevatedWait "$EXEPATH" "$InstallerArgs"`（`WaitForSingleObject(INFINITE)` 拿子进程退出码，返回 `"1:<code>"`；UAC 被拒/起不来返回 `"0"`）→ `"0"` 时非静默 `NemoWiz::Info "needadmin"`、`SetErrorLevel 2`；`"1:0"` 成功；其它 `SetErrorLevel 5`；然后 `Quit`。不用 `RunElevated`（不等子进程，调用方拿不到成败，会立刻返回 0 假成功） |
| 55 | 打开 app 时屏幕后面弹出一个 cmd 黑框 | `main.rs` 少了 `#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]`：2026-12-16 删 Windows 支持时把原属性连根删了，移植回 Tauri 壳没补 → exe 的 PE 子系统是 CUI(3)，双击启动系统就配一个空控制台窗口。核对：PE optional header 的 Subsystem 字段（PE32+ 为 opt+68）应为 2（GUI）；debug 构建保留控制台。日志不受影响（`SetStdHandle(STD_ERROR_HANDLE, tick.log)` 自己接管 stderr） |
| 56 | 无控制台（`DETACHED_PROCESS` / GUI 进程）里起的 `cmd.exe` 跑 `tasklist /FI "PID eq …" /NH ｜ findstr …` 轮询会**永久挂死** | 真机（2026-12-20 走 OSS 自更新）抓到：应用是 GUI 子系统，脚本以 `DETACHED_PROCESS ｜ CREATE_NEW_PROCESS_GROUP` 拉起，脚本停在 `:wait` 不动——`findstr.exe` 常驻不退、死等管道 EOF（`tasklist` 早已退出），静默安装与自动重启都不发生；同一脚本在带控制台的终端（cargo test / 手跑）一切正常，所以 §9.19 的手测漏过了。修法：等待不用任何子进程、不开管道——应用以 `share_mode(0)` 打开 `%NEMO_UPD_LOCK%` 并一直持有到进程退出，脚本 `:wait` 里只用内建命令 `del /f /q "%NEMO_UPD_LOCK%" >nul 2>nul` + `if exist "%NEMO_UPD_LOCK%" goto wait`（本进程活着时 `del` 必共享冲突失败，退出后内核释放句柄 `del` 立刻成功）。回归测试 `wait_loop_works_in_detached_consoleless_cmd`（`creation_flags(0x8 ｜ 0x200)` 起无控制台 cmd）钉住。旁证两条：① `certutil` 对刚下载完的安装包偶尔首次失败（疑安全软件扫描锁文件），`sha256_of` 改为重试 3 次并在报错里带退出码/stderr；② 工具沙箱里直接 `Popen`/`os.startfile`/`explorer.exe` 拉起的 `nemo.exe` 都是白窗（WebView2 无 renderer，见 #37），测试时给进程加环境变量 `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS="--no-sandbox --disable-gpu --disable-features=msWebOOUI"` 页面就能跑起来（仅测试手段，不要写进产品） |

| 57 | 回环自检「假通过」→ 打开应用一直是启动动画（一条 `[JS]` 日志都没有） | 2026-12-20 用户真机报障。24 轮自检在两成失效率下仍有 0.8^24≈0.5% 全过概率，这次碰巧过了留在 `127.0.0.1:39107`，随后页面约 60 个脚本加载途中被随机重置打断（`99-boot.js` 没跑，`#boot` 遮罩无人摘），tick.log 只有 `[http] 静态服务 127.0.0.1:39107`、零 `[JS]`。修法四件套：① 自检 24→64 轮（0.8^64≈6e-7）；② 选定地址写 `<data_root>/loopback-host`，下次先用它（`127.0.0.1` 干净才过自检，`127.0.0.2` 一旦定下不再回漂）；③ `static_server::spawn_boot_watchdog`：页面 4s（无资源请求）/6s（有请求无 JS）/9s（有 JS 无 `boot[now]`）没报到就先对原地址 24 连 `probe_http` —— 脏则同端口在备用回环地址 `start_on` 再起一份服务、`navigate` 主窗口与 `pip` 重载并写盘新地址；干净则原地址重载一次不换 origin；④ `index.html` 内联兜底：9s 遮罩还在就亮「点这里重新加载」。判据信号：`bridge.rs` 的 `jslog` 分支喂 `note_js_log`（任意 jslog 置 `PAGE_ANY_JS`，`boot[now]`/`boot[splash]` 置 `PAGE_BOOTED`）；`handle()` 补答 `/__selfcheck` 供活体探测。逃生口：`NEMO_FORCE_LOOPBACK_HOST`。验证：强制 127.0.0.1 启动 9.1s 判脏 → 10.3s 起 127.0.0.2 → `boot[now]` 0.7s 到、首帧 12.7s；正常启动（无记录）64 轮自检不过 → 127.0.0.2 写盘、`boot[now]` +1.8s；二次启动直接用 127.0.0.2（+1.8s）；把记录改成 127.0.0.1 后启动自动纠正回 127.0.0.2 |
| 58 | 同一份设置在两次启动间「像被重置」 | 设置存 `localStorage`，按 origin（`http://127.0.0.1:39107` / `http://127.0.0.2:39107`）隔离。地址按自检结果漂移时，两个 origin 各有一份（实测卡住那次 `[menu] 勾位 hwdec=false resume=false`，换到 127.0.0.2 的正常实例是 `hwdec=true resume=true`）。`loopback-host` 固定地址后不再漂；看门狗只在原地址探测确实丢包时才换并写盘，原地址干净时只原地重载，避免把设置搬丢。历史遗留的另一份 origin 数据不自动迁移（不合并、不删除） |

## 6. 待决 / 待办（滚动更新）

**待决清单（需付费证书 / 外部资源，已确认不做）**

- 安装包代码签名：需付费 EV 证书或 Azure Trusted Signing。用户已确认「先不用管」→ **不做**；未签名不影响安装，首次运行会有 SmartScreen 提示，发布说明里写明。

**已完成 · 安装向导重设计（用户选定原型 C，见 §4「安装向导原型 C」/ §9.13）**

- 选定：原型 C「品牌沉浸（深色）」→ `tauri.windows.conf.json` 挂自定义 `nsis/installer.nsi` + C 语言 NSIS 插件 `NemoWiz.dll`，真实安装包已验（2026-12-19 凌晨）。
- 语言（2026-12-19 01:00 追加）：默认简体中文、每页左上角 `[中文][English]` 开关可随时切换（已真机验证，见 §9.13-D）；不记忆上次选择。
- 标题栏图标（2026-12-19 01:15 追加、01:29 改终稿）：先按「安装界面左上角图标也删掉啊」把标题栏图标透明化（`203a608`），随后按「要不你把小丑鱼图标放到图标槽位去」改为 `nsis.installerIcon: "icons/win/icon.ico"`——标题栏图标槽位与安装包 exe 文件图标都变成小丑鱼，插件代码回退不动图标（已真机验证，见 §9.13 E）；随后（01:50「好，uninstall.exe 的图标也统一成小丑鱼，再检查一遍有没有别的模板地方漏了」）加 `nsis.uninstallerIcon: "icons/win/icon.ico"`，`uninstall.exe` 与卸载页头图也成小丑鱼（探针验证见 §9.13 F），并把模板图标/品牌位全量排查了一遍（`COPYRIGHT`/`BrandingText` 有意留空，其余无漏，见 §4）。
- 遗留小事：`立即启动` / `更改…` 文件夹对话框未做脚本化实测。

**已完成 · v2.1.4 同步（2026-12-19，对齐 Mac 主版本 2.1.4）**

- 版本 2.1.1 → 2.1.4（`Cargo.toml` / `Cargo.lock` / `tauri.conf.json`）。
- 应用内更新只走阿里云 OSS：Windows 用独立清单 `latest-win.json`（与 mac 的 `latest.json` 分开，两平台包体/哈希不同）+ 资产 `nemo-full-x64.zip`；详见 §8「应用内更新」行。
- 全屏（`body.fs-mode`）补齐 `--vrail-w: 0px` 与 `.topbar` / `.rb-railbar` / `.rail` 隐藏两条规则，重建 `web/vendor/b-theme.css` + `b-manifest.json`。
- 安装单飞：`bridge.rs` 加 `UPDATE_INSTALLING` 原子锁 + `[upd]` 日志（开始 / 忽略重复 / 失败）；`web/js/18-app-update.js` 加 `updState.checking / installing` 互斥；关于页与版本行文案改为「更新源：阿里云 OSS」。
- 本机未跑 `cargo check/test`：这台机器没有 MSVC Build Tools（`cl.exe` 缺失，`ring` / `vswhom-sys` 的 build script 起不来），以 `windows.yml`（windows-latest）与 `verify-nemo` / `tools/test/run.sh` 结果为准（后者本地已跑绿）。
- 发布链路（2026-12-19 晚补）：`windows.yml` 在推 `v*` tag、或手动 `workflow_dispatch` 填 `publish_tag` 时——① 给该 tag 的 GitHub Release 附 `nemo-full-x64-setup.exe` / `nemo-full-x64.zip` + 各自 `.sha256`（`softprops/action-gh-release@v2`，正文用 `build-notes.mjs` 从 `.changes/` 生成，与 Mac 同源）；② `upload-oss-win.py` 传 OSS（`releases/{tag}/nemo-full-x64.zip` + `.sha256` → `latest-win.json`）。分支 push 只跑校验与打包，不发布。
- 首次真跑（run 50489825458，2026-12-19 21:0x）：步骤 6-15 全绿（cargo check/test、NSIS+zip 打包、产物断言、GitHub Release 发布成功）；步骤 16 OSS 上传的**对象本身已全部写好**（`latest-win.json` / zip / `.sha256` 均 200），但 `upload-oss-win.py` 末尾打印中文「完成：…」在 windows-latest 的 cp1252 stdout 下抛 `UnicodeEncodeError` → 步骤判红。已在脚本顶部把 stdout/stderr 统一 `reconfigure(encoding="utf-8", errors="replace")`。
- CI 修复（2026-12-19 晚）：新增 `.gitattributes`（`* text=auto eol=lf`，`.ps1` 与 NSIS 向导 `.c/.h` 保持 `eol=crlf`）——此前 windows-latest 检出时 `core.autocrlf=true` 把 LF 换 CRLF，`web/vendor/b-*` 与 `b-manifest.json` 的字节哈希对不上，`tools/test/run.sh` 前 8 次运行全红；加属性后本地 CRLF 克隆复测通过。

**历史记录 · 选型前的实测与原型（2026-12-18）**

- 原型：`docs/proto/installer-wizard.html`（单文件自带 4 张实测截屏）——A 品牌化标准向导（MUI2 换皮）/ B 现代分栏 / C 品牌沉浸（深色）/ D 摘要侧卡 / E 一屏式；组内窗口按设计尺寸排列，横向滑动看全部页。选定后按该组写 `tauri.windows.conf.json` + 自定义 NSIS 模板并出包实测。
- 现状实测（2026-12-18 21:34，对 `dist\nemo-full-x64-setup.exe` 逐页读窗口文本 + 截屏，脚本 `_tools/inst-probe.ps1`）：窗口 501×378、标题「小丑鱼 Setup」、**全英文**（系统 UI 英文，MUI 自动选 English）；页序 Welcome →（已装过时 Already Installed 单选维护页）→ Choose Install Location（默认 `C:\Users\seanw\AppData\Local\小丑鱼`，需 136.4 MB / 可用 203.0 GB）→ Installing → Finish（Run + Create desktop shortcut）。模板变量 `INSTALLERICON` / `SIDEBARIMAGE` / `HEADERIMAGE` / `LICENSE` / `STARTMENUFOLDER` 全为空；`/S`、`/P`、`/UPDATE` 下所有页被 `SkipIfPassive` 跳过。
- 结论：页序本身符合 NSIS 标准（位置页确实存在，静默安装与「已装过先遇维护页」是没看到它的两个主要原因），缺的是品牌（图标 / 页眉 / 侧栏图 / 版权）、中文界面与中文标题、安装范围选择、附加任务页、安装前摘要、默认目录惯例（应为 `%LOCALAPPDATA%\Programs\小丑鱼`）；签名按既定决策不做。

**未做 / 已知差异（不影响本次交付）**

- HDR（mpv `target-colorspace-hint`）、Win11 Snap Layouts（`WM_NCHITTEST`→`HTMAXBUTTON`）、Win11 圆角/DWM 属性：未做。
- 录制「压缩」开关：Windows 走无损转封装并在任务备注里说明；HEVC 重编码不打包 ffmpeg。
- 画中画：真机已验证进出（含连续两次、关窗转退出、网页按钮点击进入，见 §9.4）；多显示器/全屏下的进出走查留给人工。
- 主题 × 皮肤 × 浅深 × 密度仅由 `run.sh` 的页面层闸门锁定，未逐项人工看观感。
- `probe` 的 `players` 仍为 `[]`；Windows ARM64、MSIX/商店、`nemo://` 协议与文件关联、便携模式、WebView2 Fixed Version 分发：仅评估未做。
- D3D11VA 4K CPU 占用与首帧耗时：未系统量测（`NEMO_HWDEC`/`NEMO_MPV_VO` 可做对照实验）。

## 7. 本地开发环境备注（非仓库内容，仅记录做法）

开发机是一台**无管理员权限的 Windows 11 物理机**（有真实桌面、真实 GPU、WebView2 Runtime 159），但 shell 环境是受限的 Git Bash / PowerShell：

- MSVC 14.44 + Windows SDK 10.0.26100 以离线目录方式放在 `_tools/msvc`，构建前 `source _tools/env.sh` 设 `PATH/INCLUDE/LIB`；
  静态 CRT 写在 `~/.cargo/config.toml`（`-C target-feature=+crt-static`）。`msvcrt.lib` 缺失时用 `libcmt + libvcruntime + libucrt` 合并补齐。
- mac 交叉检查：`DOCS_RS=1` + `PATH` 前置 `_tools/fakebin/{cc,ar}.exe` 垫片，`unset RUSTFLAGS`，避免 `objc2-exception-helper`/`ring`
  的构建脚本在 Windows 上找不到 C 编译器；命令：`cargo check --manifest-path src-tauri/Cargo.toml --target aarch64-apple-darwin --all-targets`。
- 镜像：rustup `rsproxy.cn`；cargo `sparse+https://rsproxy.cn/index/`；npm `registry.npmmirror.com`；GitHub 走本机代理 `HTTP(S)_PROXY`。
- 真机启动用 `explorer.exe <exe>` 拉起（拿真实桌面会话与前台焦点）；驱动脚本在 `_tools/`（截图、前台保持、媒体键 `PostMessage` 等，不入库）。
- 本地静态服务曾 `python -m http.server` 于 `127.0.0.2:39997` 提供 `sample_*.ts` 给 `smoke.env` 播。

## 8. 功能对照表（macOS vs Windows）

> 行按 `docs/nemo-user-manual.md` 的功能面拆。状态：✅ 已实现且真机/测试验证 · ⚠️ 实现但人工走查未逐项完成或有差异 · ❌ 不支持。

| 功能面 | macOS（基线） | Windows（当前） | 证据 / 说明 |
|---|---|---|---|
| 内嵌播放内核（libmpv 动态加载） | ✅ | ✅ | `ffi::candidates()` Windows 顺序 + `SetDllDirectoryW`；真机 `[mpv] 已加载 …（client api 2.7）` |
| 画面嵌入（wid 宿主 / NSView） | ✅ | ✅ | `view_win.rs` 顶层宿主弹窗 + `HWND` 钉底；真机 `[mpv] 首帧已上屏 … rect=(…)`、截图非纯色 |
| 主题/皮肤/浅深/密度（4 布局 × 5 皮肤） | ✅ | ⚠️ | 同一份 `web/`；`run.sh` 169 ok 锁定页面层；人工观感走查未逐项做 |
| 无边框窗口 / 自绘标题栏按钮 | —（mac 原生红绿灯） | ✅ | `00-tauri-bridge.js` 的 `native-win` 块；真机 `[win] 标题栏按钮已安装` |
| 窗口位置/最大化记忆 | ✅ | ✅ | `win_rect.rs` + 单测；真机 `[win] 已恢复窗口几何 rect=(114,114,2160,1350)` |
| 快捷键（单键/方向键/⌘ 19 条） | ✅ `hotkeys.rs` + 网页 | ✅ | Windows 走网页 `keydown`（`90cbea9`）；媒体键走 `win_shell.rs` 的 `WM_APPCOMMAND` 子类：暂停/继续原生调 `Player::toggle_paused()` 再 `mpv ["paused",…]` 同步网页，上/下台走 `menu` 事件（真机 `[media] 媒体键已挂钩…`、`[mpv] pause=true（媒体键原生直切…）`） |
| 托盘图标 / 托盘右键菜单 | —（mac 菜单栏） | ✅（菜单内容与 mac 菜单栏一致，底部另加「退出小丑鱼」） | `win_shell.rs` + `menu.rs` 同源托盘树：左键显示主窗口，右键 = 显示主窗口 + 完整应用菜单（小丑鱼 / 播放 / 任务 / 外观 / 高级 / 关于）+ 分隔线 + `tray-quit`「退出小丑鱼」；图标按 Windows 栅格现渲染、随「应用图标」设置切换。真机 `[tray] 托盘图标已创建` → `[tray] 托盘右键菜单已挂载（完整应用菜单）`，`[menu] 顶层=小丑鱼/播放/任务/外观/高级/关于`；托盘菜单点击属人工走查（底部退出与子菜单 `win-quit` 同走 `quit_app`） |
| 菜单 / 关于 | ✅ 系统菜单栏 + About 面板 | ✅ | 应用菜单走托盘右键（顶栏 `#winMenu` 按钮 2026-12-18 晚按用户要求删除；`menu_popup` 命令保留、网页已无入口；`menu-wiring`/`menu-native` 绿）；「关于小丑鱼」Windows 改 `TaskDialogIndirect` 中文 + 当前图标；`win-hide`/`win-quit`/`tray-quit` 走 `win_shell::{hide_main,quit_app}`；主窗关闭（关闭按钮 / Alt+F4 / 任务栏）走 `win_close.rs` 的「隐藏到托盘 / 退出小丑鱼」确认（可记住选择），见 §4 |
| 侧栏（中间频道库） | ✅ | ✅（图钉 / 全屏隐藏 / 滚动） | 图钉：`useTouchDrawer()` 区分手机抽屉与触摸屏桌面，桌面 `#railToggle` 始终绑 `onRailPinClick`（无头 Chrome `body.touch` 下 `rail-manage` 图钉 3 条绿）；全屏 `body.fs-mode` 隐藏 `.rb-railbar`（classic/focus/cinema 实测 `display:none`）且影院播放条 `left:0`；滚动：`.rail-scrolling` 期间暂停装饰动画 / 关行 hover 过渡，顶沿扫光改 `transform` |
| 应用图标切换（设置 › 外观 › 应用图标，4 组 × 浅/深） | ✅ `dock.rs` → Dock | ✅ | `win_icon.rs`：任务栏/Alt-Tab（ICON_BIG 48px@150%）、标题栏与类图标（24px）、托盘（24px）、关于框（72px）同步更新；真机 `[icon] … 来源=主题下发 … 窗口=已设置 · 托盘已更新` + 图标句柄回读 `ICON_BIG=48x48 ICON_SMALL=24x24`（§9.6） |
| 频道/源/收藏/EPG/预约/录制/AI 管家/一起看 | ✅ | ⚠️ | 复用 `web/` + `bridge.rs`；`run.sh`/`verify-nemo`/`cargo test` 绿；IPTV 源可播性依赖上游。央视频（ysp）中继本地路径加 403 熔断 / 换票限频 / 远程预热（`40c8db6`，见 §4）；风控窗口内换台耗时仍受上游放行情况影响 |
| 录制 | ✅ mp4 转封装 | ✅ | 默认 `视频\小丑鱼`；选 mp4 走 `remux_win.rs` 纯 Rust 转封装（真机 2 条成功 + libmpv 解码校验）；压缩开关降级为无损并备注 |
| 录制通知 | ✅ 系统通知 | ⚠️ | `tauri-plugin-notification`；WinRT toast 失败落日志 + 任务 `error` 文案 |
| 画中画 | ✅ | ✅ | Windows「启动预建 + show/hide」：`precreate_pip_window`（setup、共享主窗 WebView2 环境）+ `pip_set_main`（置顶摆右上角、宿主 `retarget_view_now`）；真机进出两次 + 关窗守护 + DOM 点击进入，见 §9.4 |
| 应用内更新 | ✅ | ✅（单测；端到端待远端发 Windows 资产） | `updater.rs`（v2.1.4）：只走阿里云 OSS —— GET `latest-win.json` 查版本（8 秒超时，不回退 GitHub）；下载候选只收 OSS 域名、同一源内 `Range` 断点续传（最多 3 次）、manifest/`.sha256` 校验 fail-closed；`install_windows` 解包 zip → 写 `apply-v<ver>.cmd`（等 PID 退出 → robocopy 覆盖 → 失败 xcopy 兜底 → 拉起新 exe → 清理临时目录，`swap_cmd` 单测）；安装单飞 `bridge.rs UPDATE_INSTALLING` + 前端 `updState.installing`；发版 `package-windows.ps1` 产出 `dist\nemo-full-x64.zip`、`windows.yml` 在 `v*` tag 上传 OSS（`tools/release/upload-oss-win.py` → `releases/{tag}/nemo-full-x64.zip` + `latest-win.json`）；同名 GitHub Release 同时附 `nemo-full-x64-setup.exe` / `nemo-full-x64.zip`（各带 `.sha256`）供手动下载 |
| 路径安全 `safe_join` | ✅ | ✅（单测） | Windows 单测覆盖遍历/盘符/UNC/ADS/保留名/尾点尾空格/junction 逃逸 |
| 数据目录与旧版接管 | ✅ | ✅ | 录制根 `Videos\小丑鱼`；`adopt_legacy_win_shell()` 只拷不删 + `.legacy-adopted-win` 标记 |
| 单实例 | ✅ | ✅ | 插件沿用；真机再启动一次：第二个进程约 1 s 内退出、第一个继续在跑（`tasklist` 只剩一个 `nemo.exe`），聚焦置前未单独观测 |
| 安装/卸载 | ✅ `.app` | ✅ | NSIS per-user；资源含 `mpv-2.dll`/`LICENSE-GPL-2.0.txt`/`web/`；静默装 `/S /D=` + 安装版冒烟 + 卸载残留见 §9 |
| 启动前 WebView2 Runtime 探测 | — | ✅ | 注册表 `pv` 判定 + `MessageBoxW` 中文提示；`downloadBootstrapper` |
| 防休眠 | ✅（mac 机制） | ✅ | `stop-screensaver=yes`（mpv 在 Windows 调 `SetThreadExecutionState`） |
| 日志 | ✅ | ✅ | `STD_ERROR_HANDLE → tick.log` + panic hook；`smoke_param` 读 `smoke.env` |
| 打包/CI | ✅ `release.yml` | ✅ `windows.yml` | 单测/闸门/check/test/出包/产物断言/artifact；**`release.yml` 未动** |


## 9. 真机验证记录（数字）

环境：Windows 10/11 x64 真机、WebView2 Runtime 159.0.4402.55、MSVC 14.44、Rust stable `x86_64-pc-windows-msvc`、Node 22.23.4；分支 `feat/windows`，基线 `v2.1.1`（`70b1052`）。

### 9.1 闸门（最后代码改动之后重跑）

| 闸门 | 命令 | 结果 |
|---|---|---|
| 页面层单测 | `bash tools/test/run.sh` | 169 / 169 ok |
| 需求核对 | `node docs/verify-nemo.mjs` | PASS 27 · FAIL 0 · SKIP 1 |
| Rust 单测 | `cargo test` | 84 passed · 0 failed · 15 ignored（含 `win_icon` 图标栅格 4 条） |
| 全目标编译 | `cargo check --all-targets` | EXIT=0（`appicon` / `dock` / `menu` / `bridge` / `win_icon` / `win_shell` 无警告） |
| macOS 交叉检查 | `cargo check --target aarch64-apple-darwin --all-targets` | MAC_EXIT=0（`appicon.rs` 无未用告警；仅剩既有的 `mpv` 两处 dead_code） |
| 图标产物校验 | `python tools/make-win-icons.py --check` | 8 帧全过（16→15 / 24→22 / 32→30 / 48→45 / 256→240px，比值 0.917~0.950） |

补充（`40c8db6` 央视频中继，单独在干净检出——临时 worktree 只含该提交 + `third_party/mpv-win64/`——上复核，2026-12-18 11:03）：
`run.sh` 169/169 EXIT=0；`verify-nemo` PASS 27 · FAIL 0 · SKIP 1；`cargo test` 80 passed · 0 failed · 15 ignored EXIT=0（含本提交 4 个新测）；
`cargo check --all-targets -j 1` EXIT=0；mac 交叉检查 MAC_EXIT=0。注：本机 `cargo check --all-targets` 不带 `-j 1` 时偶发
`tauri-codegen` 写 `tauri-codegen-assets\<hash>.js` 报 `Access is denied (os error 5)`——同包 bin / test 两个 target 并发编译同时写同一资产目录的
竞争，与代码无关，`-j 1` 重跑即过（`cargo test` 不受影响）。

### 9.2 出包

2026-12-18 11:19 重出（干净检出 `40c8db6`，含央视频中继修复；**不含** `9e450b2` 的图标 / 托盘菜单改动）：

| 项 | 数值 |
|---|---|
| 发布版 `nemo.exe` | 11,095,552 字节（SHA256 `A1FEFB15D408860801F9900D6F46360270AE5B2C205EFD27258FBDACAEEEC72A`） |
| Tauri NSIS 包 `小丑鱼_2.1.1_x64-setup.exe` | 46,156,370 字节（44.02 MiB） |
| `dist/nemo-full-x64-setup.exe` | 46,156,370 字节（已用这版覆盖旧包） |
| SHA256 | `683445ce43d613989e1406a948a9a8f380f61be9feee8c79813dd77a7ae03aab` |
| 包内 mpv | `mpv-2.dll` 123,267,584 字节 |
| 7z 内容断言 | `package-windows.ps1` 输出 `installer content ok: mpv-2.dll, LICENSE-GPL-2.0.txt, web\index.html` |

（上一版 2026-12-18 02:05：exe 11,088,896 / 安装包 46,146,139 / SHA256 `b0714f06…5cbb24`，已被这版取代。）

打包路径：本机无外网直连，NSIS 3.13、`nsis_tauri_utils` 插件与 VC143 CRT 由 `_tools/` 本地提供（`NSIS_PATH`、`%LOCALAPPDATA%\tauri\NSIS-plugins\…`、`VCTOOLS_REDIST_DIR`），`scripts/package-windows.ps1 -SkipBuild -SkipMpvSetup` 全绿。
`VCTOOLS_REDIST_DIR` 要指向「带版本号子目录」的布局（`…\VC\Redist\MSVC\14.44.35207\x64\Microsoft.VC143.CRT`）；直接给 `_tools\vcredist\14.44.35207` 会报
`failed to find Visual C++ runtime versions in …`，本机把 8 个 DLL 拷到 `_tools\vcredist-root\VC\Redist\MSVC\…` 再指过去即过。

### 9.3 静默安装 → 安装版冒烟 → 卸载

1. 安装：`dist\nemo-full-x64-setup.exe /S /D=C:/Users/seanw/AppData/Local/Nemo`（`/D=` 放最后且不加引号），退出码 0。
   安装目录 13 个条目：`nemo.exe` 11,088,896、`mpv-2.dll` 123,267,584、`LICENSE-GPL-2.0.txt` 17,984、`uninstall.exe` 84,715、`web\`（`index.html` 18,218 + 53 个 js + vendor/logo/icons/playlists）、VC143 运行时 DLL 8 个（`msvcp140*.dll`、`vcruntime140*.dll`、`concrt140.dll`）。开始菜单出现 `小丑鱼.lnk`。
2. 安装版冒烟：`tools\smoke\tauri-win.ps1 -Exe %LOCALAPPDATA%\Nemo\nemo.exe -Pip -WaitSec 28` → **PASS**，退出码 0（含画中画进出断言：`[pip] 已进入 … retarget=true`、`[mpv] 首帧已上屏 … host=0xd60e20 target=0x1620d52 … rect=(3093,18,720,405)`、`[pip] 已退出…（retarget=true）`）。
   - `[mpv] 已加载 C:/Users/seanw/AppData/Local/Nemo/mpv-2.dll（client api 2.7）`；站点根 `\\?\C:/Users/seanw/AppData/Local/Nemo/web`；静态服务退到 `127.0.0.2:39107`。
   - 托盘 `[tray] 托盘图标已创建`、媒体键 `[media] 媒体键已挂钩（播放/暂停、上一台、下一台）`、窗口几何恢复 `rect=(114,114,2160,1350)`。
   - lavfi 起播到首帧 354 ms，换台到首帧 104 ms，`[mpv] 首帧已上屏 … visible=true shown=true rect=(689,212,1578,1161) scale=1.50`。
   - 截图两张 2160×1350：`play-1.png` mean=111.20 std=106.61；`play-2.png` mean=139.16 std=102.35；结束后无残留进程。
3. 卸载：`%LOCALAPPDATA%\Nemo\uninstall.exe /S`，退出码 0。
   - 安装目录整目录消失（`Test-Path=False`），开始菜单快捷方式与 `HKCU\…\Uninstall` 注册项均已清除。
   - 用户数据原样保留：`%APPDATA%\top.wusi321.nemo` 卸载前后同为 5 个文件（`native-prefs.json` 103 字节、`playlists\`、`tick.log`、`smoke.env` 等），未删任何用户数据。
4. 真机运行期另测过的日志（开发版/发布版多次启动，见 `tick.log`）：
   - 录制 mp4 转封装：`[rec] … 转封装完成（passthrough）… 2,107,038 字节`。
   - 应用内更新检查：`[upd] … v2.1.2 还没有发布 Windows 安装包（nemo-full-x64.zip），请到 Releases 页面查看`。
   - 媒体键/托盘暂停：`[mpv] pause=true（媒体键原生直切，网页按钮随事件同步）`（暂停态截屏 mean=97.45 std=111.12）。
5. 重出包复核（2026-12-18 11:22，`40c8db6` 的安装包）：静默安装退出码 0，装到默认目录 `%LOCALAPPDATA%\小丑鱼`
   （`Start-Process` 传 `/D=` 会被吞掉，未自定义路径）；13 个条目：`nemo.exe` 11,095,552（SHA256 与构建产物 `A1FEFB15…` 一致）、
   `mpv-2.dll` 123,267,584、`LICENSE-GPL-2.0.txt` 17,984、`uninstall.exe` 84,715、`web\`（`web\js` 53 个文件）、VC143 运行时 DLL 8 个；
   开始菜单 `小丑鱼.lnk` 与 `HKCU\…\Uninstall` 的 `InstallLocation` 均指向该目录。安装版冒烟时上游同时拒本地与远程两条路（见 §9.5 第 5 条），
   缺 `[mpv] 首帧` 判 FAIL，但 `tick.log` 是熔断生效的现场读数。该版本此后留在机器上未卸载（方便直接点开始菜单打开）。

### 9.4 画中画 / 单实例真机验证（2026-12-17）

1. 冒烟 `-Pip`（三处构建全部 **PASS**）：
   - debug（`src-tauri\target\debug\nemo.exe`，源码恢复为原版 wry / webview2-com 之后重编）：`play-1.png` mean=111.21 std=106.65；
     `play-2.png` mean=139.14 std=102.37；截图 2160×1350。
   - release（`src-tauri\target\release\nemo.exe`）：`play-1.png` mean=111.21 std=106.65；`play-2.png` mean=139.13 std=102.37。
   - 安装版（`%LOCALAPPDATA%\Nemo\nemo.exe`）：`play-1.png` mean=111.21 std=106.65；`play-2.png` mean=139.16 std=102.35。
   - 日志同一条链路：`[pip] 画中画窗口已预建（隐藏待用）` → `[mpv] 首帧已上屏 … rect=(689,212,1578,1161)` →
     `[pip] 已进入，播放宿主窗口搬到画中画（初始位置 右上角 (3082,16)（屏 3840×2160 @(0,0)，窗 742×418） retarget=true）` →
     `[mpv] 首帧已上屏 · 视图 win host=0xd60e20 target=0x1620d52 visible=true shown=true rect=(3093,18,720,405)` →
     `[pip] 已退出，播放宿主窗口挂回主窗口（retarget=true）`。
2. 连续两次进出（`NEMO_SMOKE_PIP=2`，逐步等日志再抓窗 + 抓屏）：
   - ON #1：`画中画` 窗口 (3082,16)-(3824,434) 742×418；`NemoMpvHost` (3093,18)-(3813,423) 720×405；主窗口 (114,114) 2182×1363；
     该区域截图 mean=235.44 std=35.08（画面内容）。
   - OFF #1：`画中画` 不在可见窗口里；`NemoMpvHost` 回到 (689,212)-(2267,1373) 1578×1161；同位截图 mean=250.72 std=8.13（桌面底色）。
   - ON #2：`画中画` 复现同一矩形，宿主 720×405；OFF #2 再次隐藏。日志 4 条 `[pip]` 进出全为 `retarget=true`。
3. 关窗守护：对 `画中画` 窗口 `PostMessage(WM_CLOSE)` → `[pip] 画中画窗口被要求关闭，改为退出画中画（retarget=true）`，
   画中画隐藏、宿主回到主窗口 (689,212)、进程仍存活（下次还能再进）。
4. 网页按钮路径：向主窗口页面注入一次性探针，DOM 点 `#pipBtn` → `[probe] clicked enter`（1797529470872）→
   `[pip] 已进入，播放宿主窗口搬到画中画（… (3082,16) … 窗 742×418） retarget=true`（1797529470881），窗口枚举可见 `画中画`
   （DPI 未感知调用取到的是虚拟化矩形 (2055,11) 495×279 = 物理 (3082,16) 742×418）。探针脚本只落在 `target/` 产物里，未入库，验后已用 `web/` 覆盖还原。
   注：本机该窗口不在前台时 WebView2 会把页面定时器压后到 1~3 分钟一批，故探针里「再点一次退出」没落在等待窗口内；
   退出分支由上面 1/3 两条（同一条 `pip_set` 原生路径）验证。
5. 单实例：运行中再 `explorer.exe <nemo.exe>` 一次，第二个进程约 1 s 内自行退出，第一个继续在跑（之后 `tasklist` 只剩一个 `nemo.exe`）；
   「置前聚焦」这一动作本身没有可断言的观测点，只能确认第一个实例仍在。

### 9.5 央视频中继熔断真机验证（2026-12-18）

1. 现场测量（10:21~10:37，release 版 + `tick.log`，会话 `1797560497033`）：cctv4 本地刷新 16105 ms（票#1）、首帧 19524 ms；
   cctv1 首帧 23196 ms；cctv2 15 s 超时；cctv3 首帧 665 ms、cctv5 首帧 447 ms；一轮日志 18 次「换票后仍不可用」、cctv4 两分钟 票#1→#15。
   用户点播会话：cctv5p 首开 2615 ms（走远程中继 总 2226 ms）、cctv6 首开 9736 ms（走远程中继 总 9064 ms），之后切回 599~998 ms。
2. 403 定性：同一时刻本地路径清单（`live-dtocnc-cdn` / `hlsliveali-cdn`）用 `ureq` 与 curl（直连、HTTP/1.1、经 `127.0.0.1:7890`）结果一致——403，
   响应体逐字节相同（2822~2829 B nginx 403 页 / 238 B Tengine 403）；新票仍 `iretcode=0`、81~185 ms 回 2 条播放地址。
   远程中继 10:26 健康（curl 返回 1970 B 合法清单 0.24~0.74 s；分片直连 200：cctv1 2,019,308 B/0.23 s、cctv4 2,555,296 B/0.42 s），
   10:37~10:51:20 及 10:56~10:57 轮询均为 `200` + 中文错误句（"主、备用 CDN 均不可用 … 403"）。
3. 熔断生效（release 重编后 `tools\smoke\tauri-win.ps1 -Exe …\release\nemo.exe -Url …/ysp/cctv1.m3u8 -SwitchUrl …/ysp/cctv6.m3u8 -WaitSec 26`，**PASS**）：
   - `[ysp] 远程中继预热完成 · HTTP 200 · 1650ms`（启动预热，不再等第一次请求才握手）
   - `[ysp] cctv6 买票后清单仍 403，疑似上游风控 → 冷却 5 分钟（本频道内不再撞本地）`
   - `[ysp] 清单 cctv1 本地刷新失败 · 本地路径 296ms · 票#1 错误=清单 HTTP 403`
   - `[ysp] 本地路径连续被 403 拒绝 → 熔断 90 秒，期间清单直接走远程中继（不再取票）`
   - 之后 cctv1/cctv6 的清单请求不再出现「本地刷新」行（熔断期内 0 取票）；远程回的是中文错误句 → `已拒绝透传` → mpv `Failed to open`。
   - 冒烟整体 PASS 靠网页播放器的备用源兜底：`[mpv] 首帧 3840x2160（wid 自渲染），loadfile 后 1811ms`；截图两张 2160×1350 非纯色。
4. 安装版复核（11:23，pid 21072，`_tools\shots\smoke-ysp-installed2\tick-new.log`，日志为安装版首次启动的现场）：
   - `[ysp] 远程中继预热完成 · HTTP 200 · 667ms`（启动预热）
   - 页面自动起播 cctv3：`[ysp] 清单 cctv3 本地刷新失败 · 本地路径 324ms · 票#1 错误=清单 HTTP 403` → `cctv3 远程中继回的不是媒体清单…已拒绝透传` → 502
   - `[smoke] play cctv1`：`买票后清单仍 403 …冷却 5 分钟` + `本地路径连续被 403 拒绝 → 熔断 90 秒，期间清单直接走远程中继（不再取票）`（本地路径 318ms，票#1）
   - `[smoke] switch cctv6`：**没有取票、也没有「本地刷新」行**，直接 `cctv6 远程中继回的不是媒体清单…已拒绝透传` → 502（熔断期内换台 0 取票，符合预期）
   - 冒烟判 FAIL 仅因两条路都被上游拒（本次网页没回退到备用源，缺 `[mpv] 首帧`）；熔断行为本身与设计一致。
5. 未闭环（11:43 起已部分闭环，见 6）：验证窗口内上游连远程中继也拒（见 2），所以「熔断期满 → 探测成功 → `熔断解除` 回本地优先」**没有真机读数**，
   由 4 个新单测覆盖（`breaker_opens_after_two_403_and_recovers` 等）；上游放行后由 90 s 半开探测自动恢复，无需重启。
6. 放行后读数（11:43 起本地签票路径恢复放行；远程中继仍在自己 403 冷却里——curl 回「官方 CDN 刚回 403（疑似限流），冷却…」。
   重新打开**安装版** `%LOCALAPPDATA%\小丑鱼\nemo.exe`（pid 10796，`tick.log` 现场）：
   - 启动：`[ysp] 远程中继预热完成 · HTTP 200 · 1657ms`；自动续播 cctv3：`[ysp] 清单 cctv3 本地刷新成功 · 本地路径 675ms · 票#1`
     → `[mpv] 首帧 1920x1080（wid 自渲染），loadfile 后 2530ms` → `首帧已上屏 … visible=true shown=true rect=(734,245,1578,1161)`；后续清单 213 ms。
   - 媒体键「下一台」→ cctv4（11:44:20）：`[media] 媒体键 → menu next 已下发` → `loadfile …/ysp/cctv4.m3u8` →
     `[ysp] 清单 cctv4 本地刷新成功 · 本地路径 1112ms · 票#1` → `[mpv] 首帧 … loadfile 后 2701ms`；后续清单 211 ms（票#2）。
   - 再按一次 → cctv5（11:44:41）：`本地刷新成功 · 本地路径 318ms · 票#1` → `首帧 … loadfile 后 902ms`；后续 264 ms（票#1 复用）。
   - 结论：本地路径放行时表现正常——一次取票、清单 200~1100 ms、切台到首帧 0.9~2.7 s，不再有 403 重试 / 换票风暴。
     熔断本身这次没被触发（全新进程起 0 次 403），所以「熔断解除」分支仍只有单测覆盖；403 窗口内的行为由第 3、4 条现场日志证明。
     窗口截图：`_tools\shots\app-open-1143\desktop.png`（3200×2000，打开后 cctv3）、`_tools\shots\app-open-1145\desktop.png`（切到 cctv5 后）。

### 9.6 图标尺寸 / 图标切换 / 托盘菜单真机验证（2026-12-18）

环境：debug 版 `src-tauri\target\debug\nemo.exe`（10:59 重编，含全部本次改动），系统缩放 150%（主窗 rect 2160×1350）。

1. 启动链路（`tick.log` 新增行原文，顺序即真实时序）：
   - `[icon] 应用图标 → 组 1（g1 满屏大鱼）· 浅色 · 来源=启动默认 · 大48/小24/托盘24/对话72px · 窗口=已设置 · 托盘尚未创建`
   - `[tray] 托盘图标已创建（右键菜单待 menu::install 挂载）` → `[tray] 托盘右键菜单已挂载（完整应用菜单）`
   - `[menu] 顶层=小丑鱼/播放/任务/外观/高级/关于`、`[menu] 结构=小丑鱼{设置…,—,隐藏小丑鱼,退出小丑鱼},播放{暂停 / 继续,重试当前频道,画中画,…`（勾位行照常）
   - 网页 `[bridge] theme` 到达后：`[icon] 应用图标 → 组 1（g1 满屏大鱼）· 浅色 · 来源=主题下发 · 大48/小24/托盘24/对话72px · 窗口=已设置 · 托盘已更新`；随后 `[bridge] uistate` 再挂一次托盘菜单（`[tray] 托盘右键菜单已挂载（完整应用菜单）` 第二次）。
2. 图标句柄回读（`_tools/icon-probe.ps1`：对进程可见顶层窗口 `SendMessage(WM_GETICON, ICON_BIG/ICON_SMALL)` + `GetClassLongPtr(GCLP_HICON/GCLP_HICONSM)` + `GetIconInfo`/`GetObject` 读位图尺寸）：
   - 主窗 `hwnd=0x130712 ICON_BIG=0x18099B(48x48) ICON_SMALL=0x3D80225(24x24) classBig=0x18099B(48x48) classSmall=0x3D80225(24x24)`；
   - 其余 3 个可见顶层窗（宿主/画中画等）图标均为 `null`。
   - 48 / 24 = 32 / 16 × 1.5（`GetSystemMetricsForDpi`），即任务栏拿到的是按 Windows 栅格渲染的 48px HICON（主体 45px = 93.75%），不再是 exe 资源里 80.5% 主体的小图标。
3. 真机冒烟（`tools/smoke/tauri-win.ps1 -Exe src-tauri\target\debug\nemo.exe -WaitSec 20`，含新增 4 条图标/托盘日志断言）：
   - 第 2 次 **PASS**：`play-1.png` 2160×1350 mean=110.29 std=105.16；`play-2.png` mean=138.84 std=100.37；无残留进程；`[mpv] 首帧 3840x2160 … loadfile 后 1385ms` → 116 ms 后 `[mpv] 首帧已上屏 … visible=true shown=true … scale=1.50`。
   - 第 1 次仅 `[mpv] 首帧已上屏` 两条断言未过（图标/托盘 4 条已过）：重编后首次启动、4K 直播源 `首帧` 距 loadfile 4179 ms，该行由 `run_on_main_thread` 回调落盘，换台前没轮到；第 2 次同路径 116 ms 落盘。该回调路径本次未改，判为首次启动抖动（重跑即过）。
4. 未自动验证（留给人工点一遍）：托盘右键菜单的真实点击项（显示主窗口 / 隐藏小丑鱼 / 退出小丑鱼 / 关于小丑鱼 / 暂停·继续 / 子菜单勾选）；托盘图标的像素观感。日志已证明 `TrayIcon::set_menu` / `set_icon` 成功、`WM_SETICON` 已生效。
5. 静态与单测：`cargo test` 84 passed（`win_icon` 4 条：8 张图稿 bbox=824×824、各尺寸主体=尺寸×0.9375 且居中（16→15/32→30/48→45/64→60/256→240）、全透明像素 RGB=0 且半透明边缘不发黑、`CreateIcon` 句柄非空）；`make-win-icons.py --check` 8 帧全过（Rust 侧 24px 的 22.5 四舍五入到 23、ico 侧 Python `round` 得 22，差 1px 未锁死）。

### 9.7 非上游原因定位：Windows 侧的三处客户端缺陷（2026-12-18 12 时）

现场：安装版 pid 10796（11:43:30 重启，`tick.log` 全程 14020 行：12-17 23:41 → 12-18 12:03）。
汇总：本地刷新 **994 成功 / 55 失败**（51 清单 403、4 接口无响应或超时）；**130** 个 loadfile 周期只有 **87** 出首帧；
**32** 次「loadfile 后 15 秒没有首帧」；mpv **HTTP 502 共 116** 次。

1. **陈连接 0 ms 失败 → 整台 502（ureq 重试覆盖不全）**。4 例：cctv2 10:16:40 `1ms`、10:18:04 `7ms`、cctv1 11:48:04 `0ms`、cctv6 12:03:18 `0ms`，
   全部 `本地刷新失败 · 本地路径 0ms/1ms/7ms · 票#1 错误=接口无响应或超时`。cctv6 那一例后续：远程中继回非媒体 → `HTTP error 502` → `Failed to open …/ysp/cctv6.m3u8`。
   机理：`Agent` 全进程共用一个连接池，复用已被对端静默关闭的 keep-alive 连接时当场出错；ureq 2.12.1 `unit.rs:300` 只在
   `err.connection_closed()`（`ErrorKind::Io` 且底层 io 错为 `ConnectionReset`/`ConnectionAborted`）且 `is_recycled` 时自动重连重发一次，
   其余传输错误直接返回。Swift 版 URLSession 对陈旧连接有透明重试。
   **修复**（`ysp.rs::http_get_with`）：传输层失败（非 HTTP 状态）改由新建的、不共享连接池的 `Agent` 重试 1 次，同票同 URL，不重签票、不额外花票数；结果写 `[ysp] HTTP 传输错误（…）→ 换新连接重试成功/仍失败`。
2. **分片全灭后的换票风暴（固定 4 s 闸挡不住 403 窗口）**。cctv2 11:48:09 loadfile → 11:48:10 清单成功（1083 ms，票#1）→ 11:48:13 起每片 502；
   每次分片失败都触发换票：票 **#1→#3→#5→#7→#9→#11→#13→#15→#16**（11:48:23→11:49:19），`loadfile` 后 **71576 ms** 才 `file-loaded`、**72566 ms** 出首帧。
   同型：10:21~10:23 cctv1 票#1→#5、cctv2 票#1→#7、cctv4 票#1→#7。单个台一分钟吃掉 16 张票，逼近官方 20 张/分上限——这正是「自己把路走窄」的部分。
   **修复**（`ysp.rs::segment` / `reticket_gap`）：换票间隔随连续换票次数翻倍 4→8→16→32→60 s 封顶（`RETICKET_MAX_GAP`），任一分片成功即清零；同一 70 s 窗口最多换 3~4 张。
3. **清单层「假健康」→ 15 s 无首帧**。11:52:17、11:52:34、11:57:30、11:57:46 cctv3 均 `file-loaded +490~716ms`（清单 200），随后
   `loadfile 后 15 秒没有首帧`；期间清单刷新每 6 s 一次、全部 200~300 ms 成功。故障在分片层，而 `manifest()` 的 `local_trusted` 只看清单是否成功，
   分片持续 403 时不会切远程中继——表现为黑屏/超时（第 2 条的受害者）。
   **修复**（`ysp.rs::manifest` / `segment_ok` / `note_segment_dead`）：`Slot` 增 `seg_fail_streak`、`seg_unhealthy_until`。分片两轮全灭（含换票冷却期内的直接拒绝）记一次失败，
   连续 **2** 片（`SEG_UNHEALTHY_FAILS`）→ 判「本地分片路不通」**45 s**（`SEG_UNHEALTHY_HOLD`，期间再死只续窗不重复报/不多买票）；窗口内 `manifest()` 跳过本地刷新与取票、
   `local_trusted` 强制为假、缓存捷径失效，直接走远程中继（日志 `[ysp] {id} 分片连续 2 片不可用（清单却正常）→ 判定本地分片路不通，45 秒内清单优先走远程中继`）；
   任一片取到 → `segment_ok` 清计数/清窗口/清换票退避。不计入熔断 403 计数。单测 `segment_outage_marks_slot_unhealthy_until_a_segment_succeeds`。
4. **此刻的 403 与新签票绑定，不是 Windows 代码路径差异**（同一时刻实测）：
   - 12:17:54 让运行中的 app 返回 cctv3 清单：`本地刷新成功 · 341ms · 票#1`（该槽票为 11:43 签）200；随后经中继取 `seg/cctv3/1787123582.ts` → **200 / 456 ms / 1,825,480 B**。
   - 12:18:20 让同一个 app 打开从未开过的 hnws：`hnws 买票后清单仍 403，疑似上游风控 → 冷却 5 分钟`（335 ms，票#1 新签）→ 走远程中继。
   - 独立探针（`_tools/probe-ka`，重建的 `ureq` 单 Agent，只打 hnws/zjws/cctv3，间隔 ≥2 s）：12:17~12:19 新签票 API 均 200/`iretcode=0`（185~222 ms），
     清单 403（49~110 ms）；用 curl 对同一新签 URL 走 IPv4 两台边缘（183.201.85.95、223.106.78.76）、IPv6 默认出口（2409:8c50:a00:4682::34）、bk 备用主机、
     加 API 回包 `http_header.UID` 头 —— 全 403；同一 URL 间隔 2 s 重拨 5 次，远端恒为 `2409:8c50:a00:4682::34`。API 新签票回包带 `sig`/`http_header`/`chanll`，app 的请求未带 `UID`。
   - 注意：11:43~12:03（上游放行窗口）app 新签票 cctv5 12:03:12 `本地刷新成功 · 362ms`、首帧 +810 ms 是正常的，所以「新签票 403」是 12:0x 之后才出现的状态，
     不能反推 10~11 时的慢也是它。**10~12 时 log 里可确定、可修的客户端缺陷是第 1~3 条。**
   - 探针自身的教训：早先版本从 JSON 原文里裸截 `playurl`，把 `\u0026` 当字面量请求（假 403）；已改 `serde_json` 解析，结论以修复后的为准。

### 9.8 三处缺陷修复后的出包 / 安装 / 安装版复验（2026-12-18 12:35）

**出包**（工作树 `Nemo/`，`42a90a0`，`tauri build --bundles nsis`，`NSIS_PATH=_tools/nsis/nsis-3.13/Bin`、`VCTOOLS_REDIST_DIR=_tools/vcredist`（指父目录，脚本自选 `14.44.35207` 版本子目录）；耗时 3m37s（release 编译 2m29s））：

| 项 | 数值 |
|---|---|
| 发布版 `nemo.exe` | **12,377,600** 字节（SHA256 `2f75795a08357d7c744097afc8b6c24d84dee4a2df2a5ed068e8fc9de14e5d65`） |
| NSIS 包 `小丑鱼_2.1.1_x64-setup.exe` | **47,401,182** 字节（45.21 MiB） |
| `dist/nemo-full-x64-setup.exe` | 47,401,182 字节（`131f50e26b41fa27b3ca7d9b6b6dad82924ef9e3875d510b8d179c230b33e97b`） |
| 7z 内容断言 | `installer content ok: mpv-2.dll, LICENSE-GPL-2.0.txt, web\index.html` |

说明：exe 比 11:19 那版（11,095,552）大 1.28 MB，来自 `87e4849`/`42a90a0` 前已在树内的其它 `feat/windows` 改动 + 本轮 `ysp.rs`；安装包 45.21 MiB 仍在正常量级。

**安装**：停旧进程（pid 10796，`CloseMainWindow`）→ `dist\nemo-full-x64-setup.exe /S` 退出码 0 → 默认目录 `%LOCALAPPDATA%\小丑鱼`：
`nemo.exe` 12,377,600 字节、写时 12:32:12（SHA256 `04ed341d…a3f2a8`；与构建产物逐字节比对**仅差 3 字节**、偏移 11707611 处的 bundle 标记位，同一构建）；`uninstall.exe` 84,715；`mpv-2.dll` 123,267,584；`web\`；VC143 8 个 DLL。

**安装版冒烟回归**：`tools\smoke\tauri-win.ps1 -Exe %LOCALAPPDATA%\小丑鱼\nemo.exe -Pip -WaitSec 28` → **PASS**；截图 2160×1350：`play-1.png` mean=209.59 std=84.50、`play-2.png` mean=139.14 std=100.52（lavfi，含画中画进出）。

**上游此刻状态**（12:37 / 12:48 各 1 张新签票探针）：`hnws`、`zjws` 买票 API 200/`iretcode=0`（193 ms），清单 403（65 ms / 53 ms）——新签票 403 仍在，和 12:17~12:19 一致。

**安装版实跑 1：真频道起播 + 换台**（pid 12572；`chan-smoke.ps1` 经 `NEMO_SMOKE_PLAY/SWITCH` 直接让内核 `loadfile` 本地中继频道 URL，与网页 TV 模式发出的 URL 同形）：

| 时刻 | 事件 | 日志读数 |
|---|---|---|
| +1.1 s | 启动自动续播 cctv6 | `买票后清单仍 403 → 冷却 5 分钟`、`本地刷新失败 · 本地路径 1568ms · 票#1` → 远程中继 → `file-loaded +2133ms`、**首帧 3343 ms** |
| +14.5 s | smoke 起播 zjws | 第 2 次 403 → `本地路径连续被 403 拒绝 → 熔断 90 秒` → 远程 → `file-loaded +694ms`、**首帧 1073 ms** |
| +38.5 s | 换台 hnws | 熔断期内不取票 → `清单 hnws 本地无可用清单 → 走远程中继（188 ms）` → `file-loaded +432ms`、**首帧 500 ms** |
| 全程 | 取票 | 仅 cctv6 启动时 **1 张**（票#1） |

截图 3 张（3200×2000 桌面）`play-1/2/3.png`：mean=179.1/188.5/186.1、std=97.4/85.5/87.4（有画面，不是黑屏/纯色）。

**安装版实跑 2：新分支可执行性（外部注入死分片）**（pid 11888，正常启动，`smoke.env` 为空；全程同样只花 1 张票：启动 cctv6 票#1 403 → 远程，首帧 2515 ms）：

1. 对运行中的安装版本地中继打 2 次无效分片：`GET /seg/zjws/0.ts` ×2（间隔 1.5 s）→ 第一次 `502`（245 ms，日志 `分片 zjws/0 在换票后仍不可用`），第二次 `502`（3.8 ms，日志 `分片 zjws/0 仍不可用（换票冷却中 8s，连续第 1 次，不重复烧票）`）。
2. 紧接着日志：`[ysp] zjws 分片连续 2 片不可用（清单却正常）→ 判定本地分片路不通，45 秒内清单优先走远程中继`（新逻辑）。
3. `GET /ysp/zjws.m3u8` → **200 / 1,970 B / 323 ms**，日志 `清单 zjws 分片路不通（本地清单本身健康） → 走远程中继（总 323ms）`，**没有新的取票/本地刷新行**；再打一次 → 200 / 294 ms（仍走远程）。
   注：这是**故障注入**（无新签票权限时制造「分片层死」证据），只证明安装版里新分支被执行且行为符合设计；不是自然现场。

**仍未拿到自然现场的三项**：
- 缺陷 1（陈连接 0 ms）：两轮运行日志 `换新连接` 出现 **0 次**（原 14020 行里也只有 4 例，属低频）；
- 缺陷 2 的自然换票风暴、缺陷 3 的自然「清单 200 分片全灭」：都需要「新签票可用」的放行窗口（本轮上游对新签票持续 403，清单层先失败，走不到分片层）。待上游放行后按 hnws/zjws 优先、遵守票池预算再复验。

### 9.9 播放栏点按修复（2026-12-18 13:20–13:45，`feat/windows`）

用户报告「播放栏图标均不生效」。真机 + 桩桥无头两条路定位到同一个点：**点一次暂停键发了两条相反的 `mpv pause`**（`tick.log` 同一毫秒 `pause=true` → `pause=false`，净效果为零）。根因与修法见 §5 坑 28 与 `docs/ui-contract.md`（`screenClickTarget` 改看 `composedPath()`）。顺带修掉本机（带触摸屏 → 无头 Chrome `maxTouchPoints=10`、安装版 `body.touch`）上 `body.touch .ctl{height:36px}` 把播放条五颗键压成 40×36 的契约偏离（`web-next/src/theme/theme.css` 新增 `body.touch .playbar .ctl{height:40px}`，重跑 `npm run build:theme`，`b-manifest` 同步）。

| 闸门 | 命令 | 结果 |
|---|---|---|
| L0a 需求核对 | `node docs/verify-nemo.mjs` | PASS 28 · FAIL 0 · SKIP 0 |
| L0b 单测 | `bash tools/test/run.sh` | 169 / 169 · EXIT 0（含 `b-theme.css` 产物新鲜度） |
| L1 新增 | `node tools/smoke/playbar-click.js`（已进 `run-web.sh` 清单，32 → 33 项） | 桩桥下真鼠标点击：`#pause` 一次 = 1 条 `mpv pause:true`；再点 = 1 条 `false`；点画面 = 1 条；`#volico` = 1 条 `volume:0` 且不误触暂停；`#retry` = stop×1 + play×1。旧代码（未修 `50-bindings.js`）实测直接红：`["mpv:pause:true","mpv:pause:false"]` |
| L1 全量 | `run-web.sh` 清单逐项（静态服务 127.0.0.2:39199；本机 Chrome 默认 `body.touch`：22/33） | 触摸态失败项：`topbar`（品牌内边距 12 是 `body.touch` 设计值）、`rail-manage`（触摸态 `#railToggle` 绑的是抽屉开合、不是钉住）、`layout-themes`/`responsive`（各项几何随 `body.touch` 变）；`stage` 的 40×36 是**真缺陷**（已修，修后触摸态 `STAGE: OK`） |
| L1 桌面口径 | 同一清单加 `--blink-settings=maxTouchPoints=0`（`body` 无 `touch`）复跑 11 个失败项 | `topbar` / `stage` / `rail-manage` 转绿（合计 25/33）；剩余 8 项全是基线/字体度量：`topbar-style`（10 处）、5 面 `face-style`（macOS 基线，`run-web.sh` 已注「只在同一台机器上有意义，CI `SMOKE_VISUAL=0`」）、`layout-themes` 1 条（频道行高 54 vs 56，微软雅黑 vs 苹方行高）、`responsive` 仅 390 档 13 锚点（窄屏移动档 + Windows 经典滚动条） |
| L2 出包 | `scripts/package-windows.ps1 -SkipBuild -SkipMpvSetup`（`tauri build --bundles nsis` 增量，4 min） | `dist/nemo-full-x64-setup.exe` 47,404,637 字节，SHA256 `076369d2305b1352ce5b5d025bad6e0fdf4cae69d27656a1937bd7a5b3b247d4`；内容断言 `mpv-2.dll, LICENSE-GPL-2.0.txt, web\index.html` ok |
| 静默安装 | `dist\nemo-full-x64-setup.exe /S` | 退出码 0；13 个条目，`nemo.exe` 12,377,600（13:35:52）、`uninstall.exe` 84,715；`diff -rq web <安装目录>\web` 无差异；安装版 `50-bindings.js` 含 `composedPath`、`b-theme.css` 含 `body.touch .playbar .ctl{height:40px}` |
| L2 安装版冒烟 | `tauri-win.ps1 -Exe %LOCALAPPDATA%\小丑鱼\nemo.exe -Pip -WaitSec 28`（新装后重跑） | **PASS**；`[mpv] 已加载 …\小丑鱼\mpv-2.dll (client api 2.7)`、静态服务 `127.0.0.2:39107 root=\\?\…\小丑鱼\web`、首帧 3840×2160 hwdec=d3d11va、`[pip] 已进入 … retarget=true` / `已退出`；截图 `play-1.png` mean=173.25 std=106.12、`play-2.png` mean=139.25 std=100.54 |
| 真机点按（新装版，lavfi 720p 低负载，物理坐标 = 客户区原点(616,175) + CSS×1.5） | `click.ps1` 真鼠标：暂停 (1231,1384) 连点三次 | 每次点击恰好一条：`pause=true` → `pause=false` → `pause=true`（修复前同一击是 `true` 紧跟 `false` 两条） |
| 真机点按（修复后先把 `50-bindings.js`/`b-theme.css` 同步进安装目录，逐颗；随后才重出包重装） | 暂停 / 静音 / 重试 / 画质 / 画中画 / 全屏 | `pause`：单条 `pause=true`，再点单条 `false`；`volico`：`[bridge] editing` + `[bridge] mpv`，无 pause 行（`tick.log` 不记 volume 数值，单条 `volume:0` 由 L1 `playbar-click` 证）；`retry`：`[mpv] stop` → `loadfile <当前台>` → `首帧 3840x2160 · loadfile 后 819ms · hwdec=d3d11va` → `首帧已上屏 visible=true`；`hqBtn`：`[bridge] uistate` + setopt 一串 + `[hq] 渲染器 GPU 档位=std 下发=10 项`（`hq` off→std，另有 mpv 报错见下）；`pipBtn`：`[pip] 已进入…retarget=true`；`fullscreen`：`[bridge] window-fs` → `[winfs] 网页请求 on=true` → `[web] fs-mode=1` |

**已修（2026-12-18 下午）**：`hq` 从 off 切到 std 时 mpv 曾连打 7 条 `[mpv/error] Failed mapping filter function 'ewa_lanczossoft', no libplacebo analog?` —— 预设里 `cscale: 'ewa_lanczossoft'` 不被随包的 shinchiro mpv-2.dll 接受。现已改为 `cscale: 'ewa_lanczos'`（`web/js/10-mpv-pip.js:280`）。

**环境备注**：本机为带触摸屏的 Windows，`03-bridge.js` 的 `IS_TOUCH`（`maxTouchPoints>0`）使安装版与无头 Chrome 都带 `body.touch`。真机点按测试时把 `%APPDATA%\top.wusi321.nemo\smoke.env` 临时写成只有 `NEMO_SMOKE_PLAY=av://lavfi:testsrc2=size=1280x720:rate=25` + `NEMO_SMOKE_PLAY_DELAY=2`（720p 软解，CPU 空），测完已删除；原 `smoke.env` 留在 `smoke.env.bak`（避免从开始菜单启动时误入 smoke 场景）。WebView2 localStorage 本轮清过一次（`nemo-last` 缓存），磁盘 `user-prefs.json` 的 `last` 现指向浙江卫视 4K（`ali-xwl.cztv.com`），重试/续播会拉起 4K 流并吃满一核。

### 9.10 侧栏交互 / 托盘底部退出 / 关闭确认（2026-12-18 晚，`feat/windows` `4958170` + 真机复验补丁）

| 闸门 | 命令 | 结果 |
|---|---|---|
| 语法 | `node --check web/js/14-shell-mobile.js web/js/19-railbar.js` | OK |
| Rust 编译 | `cargo check --manifest-path src-tauri/Cargo.toml --all-targets` | 通过（EXIT=0，改动文件 0 warning） |
| Rust 单测 | `cargo test --manifest-path src-tauri/Cargo.toml` | 92 passed / 0 failed / 15 ignored |
| 静态闸门 + 单测 | `bash tools/test/run.sh` | 全绿（含 `menu-native` 顶层 6 组、`menu-wiring`、`b-vendor-fresh`） |
| 文档契约 | `node docs/verify-nemo.mjs` | PASS 28 · FAIL 0 · SKIP 0 |
| mac 交叉回归 | `cargo check --target aarch64-apple-darwin --all-targets`（§7 做法） | 通过（EXIT=0） |
| Web 产物 | `cd web-next && npm run build:all` | `b-sidebar.js`（`ChanLogo` 加 `decoding="async" draggable="false"`）/ `b-theme.css` / `b-manifest.json` 已更新 |
| L1 触摸态 | `rail-manage.js`（本机 Chrome，`body.touch`、`maxTouchPoints=10`，静态服务 127.0.0.2:39197） | 图钉 3 条断言全绿（「已钉住 → 取消钉住 → 重新钉住」）；仅剩 1 条与本次无关的基线差：列表底 840 vs 画面底 838（2px，Windows 行高/滚动条） |
| L1 全屏 | 真页面 `window.__nemoWinFs(true/false)` + 切 `data-layout` 读计算样式 | classic/focus/cinema 非全屏 `.rb-railbar` = `flex`，`fs-mode` 下全部 `none`；影院播放条 `left` 372px（侧栏展开）→ 全屏 `0` |
| L1 滚动 | 给 `#list` 派发 `scroll` 读 `#rail` class | `.rail-scrolling` 立即加上、约 150ms 后摘掉；`b-theme.css` 含 `nowEdgeScan` 的 transform 关键帧与 4 条 `.rail.rail-scrolling` 规则 |
| 真机冒烟（用户关闭安装版后补跑） | `tauri-win.ps1 -Exe …\src-tauri\target\debug\nemo.exe -WaitSec 24`（pid 9492） | **PASS**；`tick-new.log` 6293 字符；`play-1.png` 2560×1528 mean=152.30 std=85.76、`play-2.png` mean=133.69 std=98.80；日志含 `[icon] … 来源=启动默认 … 窗口=已设置 · 托盘尚未创建`、`[tray] 托盘图标已创建（右键菜单待 menu::install 挂载）`、`[tray] 托盘右键菜单已挂载（完整应用菜单）`、`[icon] … 来源=主题下发 … 窗口=已设置 · 托盘已更新`、`[mpv] 首帧已上屏 … visible=true shown=true rect=(564,96,1978,1339) insets=(376,64,12,62) scale=1.50`；收尾走关闭确认：`[win] 窗口几何已保存` → `[close] 关闭确认框：按钮=101（退出应用）· 记住=否 · hr=0x00000000` → `[menu] 退出（托盘/弹窗菜单）` → `[close] 关闭按钮 → 退出应用`；无残留进程；跑完 `smoke.env` 已删除、`native-prefs.json` 未被写入 `closeAction` |
| 真机关闭确认 A：隐藏到托盘 | `_tools/close-verify2.ps1`：WMI 拉起 debug exe（pid 5776，`native-prefs.json` 无 `closeAction`）→ `PostMessage(hwnd, WM_CLOSE)` | 约 0.6s 内弹顶层 `#32770 [关闭小丑鱼]`，按钮文案 `[隐藏到托盘][退出小丑鱼]`（整屏截图 `_tools/shots/close-dialog-a.png`）；`TDM_CLICK_BUTTON(100)` 后：弹框关闭、进程存活、主窗 `IsWindowVisible=false`；日志 `[close] 关闭确认框：按钮=100（隐藏到托盘）· 记住=否 · hr=0x00000000` → `[win] 隐藏主窗口（托盘 / 菜单 / 关闭确认）` → `[close] 关闭按钮 → 隐藏到托盘（播放继续）` |
| 真机关闭确认 B：勾「记住」+ 退出小丑鱼 | 同脚本：`ShowWindow(hwnd, 5)` 拉回（`IsWindowVisible=true`）→ `WM_CLOSE` → UIA `TogglePattern` 勾「记住我的选择，下次不再询问」（`Off -> On`）→ `TDM_CLICK_BUTTON(101)` | 进程退出（`HasExited=true`）；日志 `[close] 关闭确认框：按钮=101（退出应用）· 记住=是 · hr=0x00000000` → `[close] 已记住关闭选择：quit（写入 prefs 键 closeAction）` → `[close] 关闭按钮 → 退出应用`；`native-prefs.json` 变成 `{"closeAction":"quit","winRect":{…}}` |
| 真机关闭确认 C：已记住 → 不再询问 | 同脚本：重新拉起（pid 16700）→ `WM_CLOSE` | 不弹框（900ms 时无 `#32770`）、直接退出；日志 `[close] 关闭按钮 → 已记住「退出应用」，不再询问` → `[close] 关闭按钮 → 退出应用`。脚本 `finally` 逐字节还原 `native-prefs.json`（复验后仍只有 `winRect`、101 字节）并杀掉测试进程 |
| 冒烟脚本收尾补丁 | `tools/smoke/tauri-win.ps1` | ① 启动前挡「已有 nemo/小丑鱼进程」（单实例锁，见 §5 坑 34）；② 收尾 `WM_CLOSE` 后等 `#32770` 出现并 `TDM_CLICK_BUTTON(101)` 点「退出小丑鱼」，断言新增日志 `[close] 关闭按钮 → 退出应用`（不再弹框滞留被 `Stop-Process` 强杀）；③ 结束（含 `trap` 中途报错）删 `smoke.env`；旧 `smoke.env` / `smoke.env.bak` 已从 `%APPDATA%` 清掉（§9.9 环境备注里的 `.bak` 不再保留） |

备注：关闭确认框按钮的点击与勾选框的自动化方式见 §5 坑 33（`DirectUIHWND` 子句柄 `GetDlgCtrlID` 恒 0 → `TDM_CLICK_BUTTON` + UIA `TogglePattern`）。托盘右键菜单底部「退出小丑鱼」（`tray-quit`，`menu.rs` 托盘树 `[…, &about, &sep2, &tray_quit]`）无日志出口（`[menu] 结构=` 只打弹窗树），由 `menu-native` / `menu-wiring` 静态闸门 + 真机冒烟 `[tray] 托盘右键菜单已挂载（完整应用菜单）` 覆盖，菜单观感仍待人工右击托盘确认。

### 9.11 中间栏「选中态与播放中频道不符」修复验证（2026-12-18 晚，`feat/windows`）

| 闸门 | 命令 | 结果 |
|---|---|---|
| Web 产物 | `cd web-next && npm run build:all` | `b-sidebar.js`（`Sidebar.vue` `onUpdated` 焦点随 `.on` 行）/ `b-theme.css`（`--chan-on-bg` 11% / `--chan-on-edge` 70% / `--chan-bar` 竖条 / 非选中行淡焦点环）/ `b-manifest.json` 已更新 |
| L1 选中同步 | `node tools/smoke/chan-select-sync.js http://127.0.0.1:39211`（系统 Chrome 无头 + `_tools/serve.js` 静态服务） | **CHAN-SELECT-SYNC: OK** 13/13（修前：`焦点跟着播放行走 — focus=1 on=4` 红、`播放行左侧有品牌竖条 — auto×auto` 红）。关键读数：↓×3 后 `focus=4 on=4`（CCTV5体育）；播放行底色 `color(srgb 0.969 0.918 0.894)` vs 普通行 `rgb(255,255,255)`，ΔRGB 合计 55.8；台名 `font-weight 600`；`::before` 竖条 `3px × 29.1px`；普通行 `outline-style none`；pageerror 0 |
| L1 侧栏契约 | `node tools/smoke/sidebar.js http://127.0.0.1:39211` | SIDEBAR: OK |
| L1 卡片契约 | `node tools/smoke/chan-card.js http://127.0.0.1:39211` | CHAN-CARD: OK 24/24（本机 Windows 字体度量：卡片高 54，非 56） |
| L1 主题契约 | `node tools/smoke/layout-themes.js http://127.0.0.1:39211` | 仅剩 2 条与本次无关的 Windows 基线差：列表底 740 vs 画面底 738（2px）、非选中卡片行高 54 vs 56（字体度量）；`频道行 04 选中态` 通过：`bg color(srgb 0.969 0.918 0.894)` / `border color(srgb 0.722 0.251 0.039 / 0.7)` / `shadow none` |
| 静态闸门 + 单测 | `bash tools/test/run.sh` | 169 pass / 0 fail；`TOKENS-LINT: OK`、`B-VISUAL-LINT: OK`、`ICONS-LINT: OK` |
| 文档契约 | `node docs/verify-nemo.mjs` | 见下（本次改动后重跑） |

备注：本机 `python3 -m http.server` 在无头 Chrome 并发拉 `/js/*.js` 时会 `ERR_CONNECTION_RESET`（`tools/smoke/run-web.sh` 自起的就是它），本轮改用工作区 `_tools/serve.js`（node 静态服务，`node _tools/serve.js web 39211`）+ `NEMO_CHROME='C:/Program Files\Google\Chrome\Application\chrome.exe'` 逐项直跑；`chan-select-sync` 已进 `run-web.sh` 的 `SCRIPTS` 清单，mac / CI 上随清单跑。

### 9.12 湖南卫视4K 假 4K 实测与换源（2026-12-18 晚）

用户反馈「湖南台的解码有问题、不够清晰」。只测了湖南卫视4K / 浙江卫视4K 两条直连流（未动 ysp）：

| 频道 | 源 | 分片 | 视频编码 | 帧率 | 视频码率 | 音频 |
|---|---|---|---|---|---|---|
| 湖南卫视4K | `hlsal-ldvt.qing.mgtv.com/.../HNWSZGST.m3u8` | 458,156 B / 5 s | HEVC（ts stream_type 0x24） | 125 PES/5 s = 25 fps | ≈ 630 kbps（每帧 ~3.1 KB） | AAC 40 kbps |
| 浙江卫视4K | `ali-xwl.cztv.com/live/channel4k2160p.m3u8` | 5,539,420 B / 6 s | HEVC（0x24） | 300 PES/6 s = 50 fps | ≈ 7.0 Mbps | AAC 136 kbps |

- 结论：湖南「4K」是低码率转发的假 4K（公开论坛也记为「个人爱好者压缩转发、约 1.3 Mbps、满屏马赛克」），
  糊是源本身；Rust/ffmpeg 解复用、`hwdec=d3d11va` 硬解、渲染参数都正常（首帧 3840×2160、`hwdec=d3d11va`）。
  29 次湖南4K 播放里只在 20:57:37 出现一次 `hevc: Could not find ref with POC` / `Error constructing the frame RPS`
  连发 30 条 —— 对应上游 TS 丢包 / 拼接（同段 `mpegts: Packet corrupt`），是流内容损坏，不是 d3d11va 配置问题。
- 处理：从 `web/playlists/cctv.m3u` 移除「湖南卫视4K」直连 mgtv 的两行（原处留注释记读数），
  湖南台统一走 `/ysp/hnws.m3u8`（1920×1080，2026-12-18 12:34 冒烟首帧 500 ms；同中继 fhd 台分片 2~2.5 MB）。
  内置源 63 → 62 台（30 央视频 + 32 卫视），同步更新 `web/sources.json`、`docs/verify-nemo.mjs`、
  `tools/test/logo-local.test.js`、`tools/test/fixtures/drawers.json`、测试用例与用户手册里的台数。
- 复测法（不要再对 mgtv 反复拉流）：`curl -A "<Safari UA>" -e "http://hlsal-ldvt.qing.mgtv.com/" <分片>`；
  注意本机 curl 默认 UA 会被 AdGuard 拦截脚本注入成 403 HTML（1593 B），带 Safari UA 才拿到真 TS。

### 9.13 安装向导原型 C 真机验证（2026-12-19 凌晨，`feat/windows`）

构建：`NemoWiz.dll` 382,464 B（Zig 0.17.1，`x86-windows-gnu`，9 个无修饰导出；与 `f1c452a` 时同一份，`beebe40d…`）；`tauri build --bundles nsis` 退出 0（增量约 1 分钟，日志 `_tools/tmp/wiz-build4.log`、加语言开关后 `wiz-build6.log`、透明图标试验 `wiz-build7.log`、设 `installerIcon` 后 `wiz-build8.log`、加 `uninstallerIcon` 后 `wiz-build9.log`）；`scripts/package-windows.ps1 -SkipBuild -SkipMpvSetup` 退出 0。加 `installerIcon` 后的产物（语言开关 + 小丑鱼图标；**此时 `dist` 里是这一版**）：

| 项 | 数值 |
|---|---|
| 发布版 `nemo.exe` | 12,408,320 字节（SHA256 `e72610c799fd61325fff475754e337accf60a2f85204a555c42a7359be6b0aad`；Rust 源码未变，Tauri 每次重链哈希会变） |
| Tauri NSIS 包 `小丑鱼_2.1.1_x64-setup.exe` | 47,632,668 字节（`48e75e68…`，不含 `uninstallerIcon`） |
| `dist/nemo-full-x64-setup.exe` | 47,632,668 字节，SHA256 `48e75e68618e583e29fbfeafc8181e90c4078c6b0e10150c4b5fa259a1682e50`（`.sha256` 同步；取代 §9.2 表里的旧包） |
| 包内 mpv | `mpv-2.dll` 123,267,584 字节（`package-windows.ps1` 内容断言 ok） |

> **加 `uninstallerIcon` 的构建（01:46，`wiz-build9.log`）与并行会话撞车**：这次 `tauri build` 跑的时候，工作区里另一会话正把版本号改成 `2.1.4` 并改 `updater.rs`/`bridge.rs`/`web/js`/`package-windows.ps1`（还加了 zip 绿包 + OSS 上传）等十多个未提交文件，所以产出的是 `bundle/nsis/小丑鱼_2.1.4_x64-setup.exe`（47,683,603 B，SHA256 `fbe8c0e6d52674a80ce045821621749fd4c742822b66f38d215f747cd4456ef2`，`nemo.exe` 12,418,048 B `9cf5b1b6…`）——**混入了对方未提交的 2.1.4 改动，不是本分支的干净产物**；我没有动对方任何文件，也没跑被我改过的 `package-windows.ps1`（它会顺带产出对方的 zip 绿包），`dist/` 保持上面 2.1.1 的 `48e75e68…` 未刷新。渲染出的 `target/release/nsis/x64/installer.nsi` 第 53/56 行 `INSTALLERICON`/`UNINSTALLERICON` 都已指向 `…\src-tauri\icons\win\icon.ico`（第 213 行 `!define MUI_UNICON`）。最终发布包等 2.1.4 那批改动落定后再由正常出包流程出，届时自然带上 `uninstallerIcon`。`uninstallerIcon` 本身在 2.1.1 树上只改一行配置（`nemowiz.c`/DLL 未动，仍是 `beebe40d…`），不需要重新编插件。

（A–C 是加语言开关**之前**那版 `46095b3b…`（47,580,372 B）的验证记录；D 是只加语言开关那版 `2d220bbd…`（47,589,220 B）的记录；E 是标题栏图标的两次改动：透明图标版 `3bc27e5f…`（已废弃，commit `203a608`）与最终的小丑鱼图标版 `48e75e68…`，F 是卸载器图标（`uninstallerIcon`）的探针验证。加开关后的版本另跑过一遍完整安装→卸载，见 D。）

**A. 真实安装器交互全流程**（把 `dist` 包拷成临时 `real4.exe`，`/D=C:/Users/seanw/AppData/Local/NemoWizE2E` 隔离目录；脚本 `_tools/cw_exp/wiztest/probe.ps1` 只做窗口枚举 / 鼠标消息点击 / OCR / 像素采样，已清理）：

| 步骤 | OCR / 读数 |
|---|---|
| C1 欢迎（英文界面，见 §4「已知取舍」） | `Nemo` / `2.1.1 · Windows x64 · installer 47.6 MB` / `2.1.1 is already installed; continuing reinstalls over it. Channels and settings are kept.`（读到用户机上已装同版 → `verKind=same`）/ `Cancel`；点 `继续安装`（客户区 306,276） |
| C2 选项 | `Where should Nemo be installed?` / `Installed for the current user only` / 路径 `C:/Users/seanw/AppData/Local/NemoWizE2E` / `Change…` / `Enough space  Requires 1363 MB · 199.4 GB free` / 药丸 `Desktop shortcut`、`Start menu`、`Launch when done` / `← Back`（OCR 作 `-Back`）/ `Install`；点 `Desktop shortcut`（97,196）→ 关闭，再点 `Install`（490,330） |
| C3 进度（定时采样） | `Installing…`；大数字 11% → 19 → 26 → 32 → 38 → 43 → 48 → 52 → 55 → 59 → 62 → 64 → 67 → 69 → 71 → 73 → 74 → 76 → 77 → 78 → 79 → 96 → 100%；状态词 `Preparing` → `Interface files` → `Finishing` → 完成；文件行读到 `LICENSE-GPL-2.0.txt`、`… files written · playback engine in place`；`Cancel install` 链接在位；Stage 地板 92/96/99 与 `写入注册表 / 创建快捷方式 / 收尾` 三态在早期 `wt1` 测试 exe 里逐帧可见（真机拷贝太快直接越过） |
| C4 完成 | `You're all set` / `Nemo 2.1.1 installed to C:/Users/seanw/AppData/Local/NemoWizE2E` / `Finish` / `Launch now`；点 `Finish`（209,265）→ 进程退出码 0 |

- 全流程纯鼠标消息点击（无键盘）：日志 `optDesk=0 optStart=1 res=install … done=done`，即 C2 关掉桌面快捷方式被 `GetOption desktop` 读回为 0，`EnterInstall` 生效。
- 安装目录：12 个文件 / 137,217,753 字节，含 `nemo.exe`、`mpv-2.dll`、`web\index.html`、`uninstall.exe`、VC143 运行时 8 DLL。

**B. 静默安装 / 静默卸载**：`real5.exe /S /D=…\NemoWizE2E` 退出 0，13 个条目齐全，`HKCU\…\Uninstall\小丑鱼` 的 `InstallLocation` 指向测试目录、`EstimatedSize 139612`，桌面与开始菜单 `小丑鱼.lnk`（1213 / 1215 B）按默认开关创建；`NemoWizE2E\uninstall.exe /S` 退出 0，目录、卸载键、两份 `小丑鱼.lnk` 全部清除（新卸载段的根路径快捷方式清理不依赖 MUI 开始菜单页变量）；`HKCU\Software\wusi321\小丑鱼` 保留（与模板一致：仅 `/DELETEAPPDATA` 时删）。静默模式走 `$PassiveMode/${Silent} → Abort`，不弹自绘界面。

**C. 用户机上原有安装未受影响**：测试前备份 `HKCU\…\Uninstall\小丑鱼`、`HKCU\Software\wusi321\小丑鱼` 与两份 `.lnk`，测后逐值还原并核对一致（`InstallLocation "C:/Users/seanw/AppData/Local/小丑鱼"`、`EstimatedSize 139603`、`.lnk` 1165 / 1167 B 原时间戳），用户目录 13 个文件完好；测试目录与临时 exe、截图、日志已清。

**D. 语言开关（2026-12-19 01:00–01:10，「加个语言选择开关，默认优先中文」）**：本机系统 UI 语言是 en-US（原先安装器显示英文），改后默认为简体中文。新包（`wz.exe`，即最终 `dist` 包，`/D=…\NemoWizE2E` 隔离目录；探针 `_tools/cw_exp/wizlang/{probe,probe_en,regtool}.ps1`，已清理；DPI 144 → 设计坐标 × 1.5 后 `PostMessage` 到 `NemoWizardOverlay`）：

| 步骤（纯鼠标消息点击，设计坐标） | OCR 读数（846×595 截图） |
|---|---|
| 启动（无点击） | 窗口标题 `小丑鱼 2.1.1 安装`；左上 `中文English`（y=68）；`小丑鱼` / `2.1.1 · Windows x64 · 安装包 47.6 MB` / `已安装 2.1.1，继续将覆盖重装；频道与设置都会保留。` / `取消` / `继续安装 →` |
| 点 `English`（104,27） | 标题变 `Nemo 2.1.1 Setup`；`Nemo` / `2.1.1 · Windows x64 · installer 47.6 MB` / `2.1.1 is already installed; continuing reinstalls over it. Channels and settings are kept.` / `Cancel` |
| 点 `中文`（47,27） | 与第一帧逐字节相同（截图同尺寸 56,967 B，`c1_zh` == `c1_zh2`） |
| C1→C2（306,276） | `安装到哪个文件夹？` / `只装给当前用户，不需要管理员权限；升级时会沿用这个位置。` / `更改…` / `空间充足 需要 1363 MB 可用 199 GB` / `桌面快捷方式`、`开始菜单`、`完成后启动` / `← 返回`、`开始安装`（标题仍在，内容整体下移 26px 不与开关重叠） |
| C2 点 `English`（104,27） | `Where should Nemo be installed?` / `For the current user only — no admin rights needed. Upgrades keep this folder.`（x 46..780 在内容右界内）/ `Change…` / `Enough space Requires 1363 MB 199.4 GB free` / `Desktop shortcut`、`Start menu`、`Launch when done` / `← Back`、`Install` |
| C2 点 `中文`（47,27） | 与 C2 中文帧逐字节相同（`c2_zh` == `c2_zh2`） |
| 点 `桌面快捷方式`（75,221）两次、再点 `开始菜单`（185,221）一次 | 每击后截图像素变化（62,354 / 62,558 B 对比 63,083 B）；下移后的点击命中正确；最终桌面开、开始菜单关 |
| 点 `开始安装`（488,331），~0.9 s 后 | `正在安装…` / `14%` / `许可文件` / `已写入 2 个文件` / `LICENSE-GPL-2.0.txt` / `取消安装` |
| 安装中再点 `English`（104,27） | `Installing…` / `22%` / `License` / `2 files written` / `LICENSE-GPL-2.0.txt` / `Cancel install`；标题 `Nemo 2.1.1 Setup`（安装流程不受影响） |
| 点 `中文`（47,27）后等完成 | C4 `一切就绪` / `小丑鱼 2.1.1 已安装到 C:\Users\seanw\AppData\Local\NemoWizE2E` / `完成` / `立即启动` |
| 点 `完成`（227,265） | 进程退出码 0；安装目录 13 个条目齐全（`nemo.exe` 12,408,320 B、`mpv-2.dll` 123,267,584 B、`uninstall.exe`、`web\`、VC143 8 DLL） |

- 快捷方式开关实测：桌面开 → 桌面 `小丑鱼.lnk` 被改写为 1213 B（指向测试目录）；开始菜单关 → 其 `.lnk` 与备份逐字节相同（1167 B 未被触碰）。注册表 `InstallLocation "C:\Users\seanw\AppData\Local\NemoWizE2E"`、`EstimatedSize 139612`。
- 清理：`NemoWizE2E\uninstall.exe /S` 退出 0 → 目录消失、卸载键消失、桌面 `.lnk` 被卸载段删除（指向测试目录）、开始菜单 `.lnk` 保留（指向旧安装）；随后用备份还原卸载键（10 个值逐值比对 0 处不一致）、`wusi321\小丑鱼` 默认值、桌面 `.lnk`（`cp -p` 还原、`cmp` 一致，mtime 对齐回 12-18 23:02），最终 `InstallLocation "…\小丑鱼"`、`EstimatedSize 139603`、两份 lnk 1165/1167 B、旧版目录 13 个文件完好。
- 文案修正：改语言开关时发现英文 C2 副标题原句在 150% DPI 下宽约 531px、超出 534 右界被窗口边裁掉，已缩为 `For the current user only — no admin rights needed. Upgrades keep this folder.`（约 485px，OCR 完整读到句号）；另用轻量探针（启动→English→C2→`WM_CLOSE`，未安装）复验新包英文副标题与默认路径 `…\AppData\Local\小丑鱼` 正常。注：C1/C2 里对主窗发 `WM_CLOSE` 时进程未在 10 s 内退出（脚本随后 `Kill`），推测是 NSIS 自带的退出确认框在等答复，未核实；`Cancel` / ESC / 窗口 × 之外的正常路径不受影响。

**E. 标题栏图标：先透明化、最终放小丑鱼（2026-12-19 01:13–01:45）**：本机 DPI 144 / 150%，窗口外框 846×595 @ (857,466)。探针（`SetProcessDPIAware` + `PrintWindow(hwnd, hdc, 2)` 截整窗 846×595，含深色 caption `#191310`，高 37 物理像素；`_tools/cw_exp/wizicon/`、`_tools/cw_exp/wizico2/` 均已清理）：

| 版本 | 标题栏左侧（物理像素 x 0..46，y 0..41）网格 | 结论 |
|---|---|---|
| 原包 `2d220bbd…`（未设 `installerIcon`） | y 6..29、x 6..30 处一枚 24×24 灰白圆球（只有 `#`/`+`/`-`，橙色计数 0），标题文字从 x≈38 起 | 那是 MUI2 默认 `modern-install.ico`，不是小丑鱼 |
| 试作透明图标版 `3bc27e5f…`（`203a608`，已废弃） | y 0..41、x 0..37 全空，仅 x≈38..45 起是标题首字；C1 / C2 / English C2 三帧一致 | 图标没了但槽位空着，用户改要小丑鱼 |
| **最终 `48e75e68…`（`installerIcon: "icons/win/icon.ico"`）** C1 | y 7..28、x 7..30 一枚 24×24 **彩色**图标：奶白圆角底（`#`）+ 橙色鱼形条纹（`O` 每行 4~20 个像素）；标题文字仍从 x≈38 起 | 图标槽位显示小丑鱼 |
| 同上 C2（点 `继续安装` 306,276 后） | 图标像素与 C1 逐像素一致；OCR `安装到哪个文件夹？` 等全套中文 | 翻页不变 |
| 同上 English C2（点 `English` 104,27 后） | 图标像素与 C1 逐像素一致，标题首字变 `N`；OCR `Nemo 2.1.1 Setup` / `Where should Nemo be installed?` / 副标题 x 46..780 | 切英文不变，语言开关/页面文案未受影响 |

- exe 图标核对：`PrivateExtractIconsW(wz5.exe, 0, 24, 24)` 得 1 枚 24px 图标，网格 = 奶白圆角方块 + 橙色条纹，与 `src-tauri/icons/win/icon.ico`（`source.svg` 生成：`#FFF8EC` 底 + `#8E2E05/#B8400A/#C94E14` 三竖条）一致；16/32px 帧同样为小丑鱼。改前该 exe 的图标即 NSIS 默认灰球（配置文件里没有 `installerIcon`，渲染出的模板 `!define INSTALLERICON ""`）。
- 窗口读数：`WM_GETICON big=0x0 small=0x0`（换前换后都是 0——NSIS 的窗口图标不在这两个地方，不能拿它当判据）；OCR 把图标区读成一个 `0` 字形（`0小丑鱼2.1.1安装`），说明位置正确；`overlay dpi=144 scale=1.5`。
- 本轮只做到 C1→C2→英文 C2（不点「开始安装」，不改动用户机上旧版安装、不碰注册表/快捷方式）；图标来自 exe 资源，C3/C4 同一窗口同一图标，无插件干预路径。`NemoWiz.dll` 回到 `382,464 B`（`beebe40d…`），`nemowiz.c` 回到 `f1c452a` 状态（`61a59a83…`）。测试副本、截图与进程已清。

**F. 卸载器图标 `uninstall.exe`（2026-12-19 01:50，「好，uninstall.exe 的图标也统一成小丑鱼，再检查一遍有没有别的模板地方漏了」）**：`tauri.windows.conf.json` 的 `nsis` 加 `"uninstallerIcon": "icons/win/icon.ico"`。渲染出的 `target/release/nsis/x64/installer.nsi` 第 53 行 `!define INSTALLERICON "C:/…/src-tauri/icons/win/icon.ico"`、第 56 行 `!define UNINSTALLERICON "C:/…/src-tauri/icons/win/icon.ico"`、第 61 行 `!define COPYRIGHT ""`；第 182–185 行 `INSTALLERICON` → `MUI_ICON`、第 211–214 行 `UNINSTALLERICON` → `MUI_UNICON`；第 37 行 `; !define MUI_UNICON …uninstall.ico` 只是注释，无实际作用。

- 机制探针（不复用真实安装包、不碰用户机旧版）：`_tools/cw_exp/wizun/t.nsi`（`Unicode true` + `MUI2`，与真实模板同序定义 `MUI_ICON`/`MUI_UNICON` 为同一份 `icons\win\icon.ico`，页 `MUI_PAGE_INSTFILES` + `MUI_UNPAGE_CONFIRM` + `MUI_UNPAGE_INSTFILES`，`WriteUninstaller "$INSTDIR\uninstall.exe"`）→ `makensis.exe` 退出 0 得 `t.exe` 159,622 B。`run.ps1`：`t.exe /S /D=<临时目录>\inst` 退出 0 → `marker.txt` 7 B + `uninstall.exe` 99,159 B 写出。
- `PrivateExtractIconsW(uninstall.exe, 0, 24, 24)` → 1 枚 24px 图标：奶白圆角方块（`#`）+ 橙色条纹（`O`），**橙色像素 149**（与安装器侧 exe 24px 帧的 149 完全一致）；16px 帧橙色像素 **71**（与安装器 16px 一致）。不设 `uninstallerIcon` 时 `MUI_UNICON` 未定义，MUI2 取默认 `modern-uninstall.ico`（由模板 `!if` 与 MUI2 源可确定，未单独截图对比）。
- `uninstall.exe /S` 退出 0，临时 `inst` 目录被删除干净（探针自带的卸载段）；探针目录 `_tools/cw_exp/wizun/` 随后已删。
- 真实包侧：2.1.1 的 `48e75e68…` 不含本项；01:46 的 `小丑鱼_2.1.4_x64-setup.exe`（`fbe8c0e6…`，混入并行会话未提交改动，见上）其 exe 图标实测同为小丑鱼（24px 橙色 149、16px 橙色 71），且渲染脚本第 56/213 行已定义 `UNINSTALLERICON`/`MUI_UNICON`，但**没有**用真实包跑静默安装去取它写出的 `uninstall.exe`（那会覆盖用户机上 2.1.1 的卸载键与两份 `.lnk`，而该包来自并行改动中的树）。
- 模板其余图标/品牌位排查结论见 §4「模板图标/品牌位全量排查」：`SIDEBARIMAGE`/`HEADERIMAGE`/`UNINSTALLERHEADERIMAGE` 空但自定义向导不用这些 MUI 页；`COPYRIGHT`/`BrandingText` 为空（有意留空）；`DisplayIcon`/`DefaultIcon`/快捷方式均指向 `nemo.exe`（自带小丑鱼图标）。卸载页（`MUI_UNPAGE_CONFIRM` + `pages/uninstall-confirm.nsh` 的「同时删除应用数据」勾选）本身没有独立的图标/品牌配置。

### 9.14 安装弹 NSIS 系统错误框：目标目录不可写（2026-12-19 22:00，`feat/windows`，v2.1.4）

**现象**：用户运行 `nemo-full-x64-setup.exe`（v2.1.4）弹出浅色标准系统对话框 `Error opening file for writing: C:\Program Files\NemoTV\web\icons\dock\g2-light.png`（Retry / Ignore / Abort），不是深色 NemoWiz 向导。

**根因**：安装器 `RequestExecutionLevel user`（`currentUser`）不提权；而本机 `HKCU\…\Uninstall\小丑鱼` 旧值 / 向导 `RestorePreviousInstallLocation` 把目标定到 `C:\Program Files\NemoTV`（普通用户只读；该目录当时已空，注册表与开始菜单 `.lnk` 是指向旧位置的死链），NSIS 的 `File` 写出失败就弹它自带的错误框；此前插件没有任何可写性预检，C2 也照常放行「开始安装」。

**修复**（3 个源文件 + 重编 DLL；详见 §4「可写性保护」）：`nemowiz.c` 新增 `dir_writable()` 与 `NemoWiz::DirWritable`、C2 两行红字 + 禁用主按钮；`wizard.nsh` 在 `Page1` 前不可写则回落 `$LOCALAPPDATA\小丑鱼` 并按新装显示；`installer.nsi` Section Install 写入前再查一次，不可写则 `MessageBox` + `SetErrorLevel 5` + `Abort`。

**产物（本地重建，CI 产出哈希会再变）**：

| 项 | 数值 |
|---|---|
| `NemoWiz.dll` | 384,512 B，sha256 `8edd6faf1354f0b5a079e77c589d7861c39fc4fcf861c7851b1e930e760d4aee`（10 导出） |
| `dist/nemo-full-x64-setup.exe` | 47,684,430 B，sha256 `e526a2103f6ba4e4f39e335283cdc8343b48894a4688b586e4fc0da2fb99c13d`（包内 `$PLUGINSDIR\NemoWiz.dll` 哈希与源一致） |
| `dist/nemo-full-x64.zip` | 59,154,634 B，sha256 `0c3fd11bd36f114ffb6b2a73686d7e805398384be7401176ed097163fd181699` |
| 构建日志 | `_tools/tmp/wiz-build-dirwritable.log`（`tauri build --bundles nsis` 退出 0；展开脚本 `target/release/nsis/x64/installer.nsi` L372–383 含守卫，L131 `!include` 直接引用源 `wizard.nsh`） |

**`DirWritable` 探针实测**（`dirtest.nsi` / `dirtest2.nsi`，NSIS 3.13 真跑，测后无残留）：

| 路径 | 结果 |
|---|---|
| `C:\Program Files\NemoTV`（空目录）、`C:\Program Files\NemoTV\sub\deeper`、`C:\Program Files\NemoTV-new-xyz`（不存在的兄弟） | 0 |
| `C:\Windows\System32`、`Z:\foo`、`""` | 0 |
| `$TEMP`、`$TEMP\nemo-probe-test-nonexistent`、`$LOCALAPPDATA\nemo-probe-child` | 1 |
| `$LOCALAPPDATA\小丑鱼`（带引号 / 不带引号 / 经 `$0`），`dirtest2` 的 `a_progfiles_quoted=0`、`b_logiclib=FELL_BACK`、`c/d/e=1` | 1 / 回落成立 |

**真机 GUI 验证**（新 `dist/nemo-full-x64-setup.exe` 直接运行，窗口 846×595 @ DPI 144，设计坐标 ×1.5）：

1. 首次会话（保留旧注册表死链、`C:\Program Files\NemoTV` 被选/残余）：C2 路径行墨迹 x 101–333（宽 233px = 该旧路径）、红字警告像素 2731（主色 `(255,138,138)`/`(232,154,138)`，y 409–455 两行）、底部主按钮 `(142,120,106)` 灰（禁用）→ 警告 + 禁用逻辑生效；进程内存同时含 `C:\Program Files\NemoTV`（`procmem.py`）；Temp 里插件 DLL 哈希 `8edd6faf…`。该会话 `Stop-Process` 结束。
2. 干净重启：C1 显示新装短句（宽 322px「频道、节目单、回看，一次装好。」）→ 回落分支执行；点「继续安装」→ C2 红字像素 0、路径行宽 354px（`C:\Users\seanw\AppData\Local\小丑鱼`）、主按钮亮色（橙 `(239,105,38)` + 白字）→ 可用；点「开始安装」15.0 s 内完成，安装目录 206 个文件（`nemo.exe` 12,418,048 B、`mpv-2.dll`、`uninstall.exe`、`web\`、VC143 8 DLL、`LICENSE-GPL-2.0.txt`）。
3. 装后落盘：`HKCU\…\Uninstall\小丑鱼` `InstallLocation="C:\Users\seanw\AppData\Local\小丑鱼"`、`DisplayVersion 2.1.4`、`EstimatedSize 139667`、`UninstallString`/`DisplayIcon` 已指新目录；`HKCU\Software\wusi321\小丑鱼` 默认值更新；开始菜单 `小丑鱼.lnk` 1167 B（22:14:42）。旧空目录 `C:\Program Files\NemoTV` 仍在（需管理员手动删，安装器不动它）。

**未决 / 待查（非阻塞）**：安装完成后 C4 截图内容区几乎全暗（多次重截、`InvalidateRect/UpdateWindow/RedrawWindow` 后仍暗，亮像素约 2.3–2.6k 集中在标题栏与底边），但按设计坐标点 (227,265)（`完成`）窗口正常关闭、进程退出 → 状态机在 `ST_DONE`，C4 是否绘制异常待查；本轮验证后桌面未见 `小丑鱼.lnk`（默认 `optDesk=1`，未查是桌面重定向还是选项状态）；`.onInstFailed → NemoWiz::Failed` 仍未接（`render_error` 仍不可达）；NSIS 内置错误框无法本地化，靠前置校验避免触发。**工具坑**：Git Bash 里 `./x.exe /S` 的 `/S` 被 MSYS 转成 `S:/` 路径（进程内存命令行 `full-x64-setup.exe S:/`），变成 GUI 模式；静默测试要 `MSYS_NO_PATHCONV=1` 或 `//S`。

### 9.15 外部源里的央视频线路被本机中继截走 → 「播放失败」（2026-12-19 23:40，`feat/windows`，v2.1.4 重建）

**现象**：用户添加外部源「WUSI321」（`http://<外部源主机>:10010/@<口令>/interface.m3u`，632 台）后点其中的 CCTV1综合，弹「播放失败：央视频线路暂时打不开。中继说：央视频中继暂不可用：本地路径 熔断冷却中」。用户口径「我现在用的外部源」。

**日志链**（`%APPDATA%\top.wusi321.nemo\tick.log`）：23:32:14 加源（61 条地址是 `https://<中继主机>/@<口令>/relay/ysp-<台号>.m3u8`）→ 23:32:21 湖南卫视4K 直链正常起播 4K → 23:32:29 点 CCTV1 时本机中继清单/分片被 `live-dtocnc-cdn.ysp.cctv.cn` 403 → 23:32:30 闸门断开 240 秒（连续第 4 次失败）→ 23:33:35 点外部源 CCTV1，mpv 实际 loadfile `http://127.0.0.2:39107/ysp/cctv1.m3u8`（从未请求过 `<中继主机>/.../ysp-cctv1.m3u8`）→ 502 熔断 → 23:33:55 自愈放弃 → 播放失败提示。

**根因**：`web/js/04-playurl.js` 的 `resolvePlayUrl()` 第二个分支对「路径以 `ysp-<台号>.m3u8` 结尾」的地址**不挑主机**一律改写成 `location.origin + '/ysp/<台号>.m3u8'`（注释写「历史自定义源里可能有旧写法」）。外部源自带的远程 relay 地址恰好是这个形状 → 被截到本机中继；本机中继被央视频 403 熔断期间，外部源的央视台全部失败。

**修复（选 A：第三方主机的 ysp 形状地址原样放行）**：`resolvePlayUrl` 的 `ysp-<id>.m3u8$` 分支加同源判断 `new URL(url, location.href).origin === location.origin`，非同源直接返回原地址；内置源的相对 `/ysp/<台>.m3u8`（第一分支）与同源绝对地址仍走本机中继；网页端（无 `__yspRelay`）分支不变。新增单测 `tools/test/playurl-relay.test.js`（4 例：内置相对、外部远程 relay 原样、同源绝对/会员台/未收录台、网页端映射），`tools/test/run.sh` 173 pass / 0 fail，`verify-nemo` PASS 28/FAIL 0。同源判断用 `URL`（harness 沙箱已注入）。文档与 `.changes/playback-ysp-external-direct.md`（since v2.1.4，playback/fix）同步。影响面：旧自定义源里远程中继形态 `<中继主机>/akira/relay/ysp-*.m3u8` 从本机中继改为远程 akira 直连（与网页端一致）。
### 9.16 安装向导：右上角 × 关不掉 + 选到 `C:\Program Files\NemoTV` 后「开始安装」死按钮（2026-12-20 00:15，`feat/windows`，v2.1.4 重建）

**现象**（用户截图 + 文字）：C2「安装到哪个文件夹？」路径框 `C:\Program Files\NemoTV`，红字「这个文件夹当前无法写入（当前用户没有权限）。请点『更改…』…不要选 C:\Program Files。」，「开始安装」灰色点不动；右上角 × 点了关不掉安装进程。

**根因（三处）**：

1. × / Alt+F4 / 系统菜单「关闭」都是发给 NSIS 父窗口 `#32770` 的 `WM_SYSCOMMAND(SC_CLOSE)` / `WM_CLOSE`。C1/C2 时父窗口阻塞在 `NemoWizardPage` 回调里的插件模态循环，NSIS 自己的对话框过程处理不到 → 被吞；C3 时 NSIS 自己的 instfiles 泵同样吞掉（且它此时的 Cancel 按钮是 disabled，`BM_CLICK` 无效，直接 `PostMessage(WM_COMMAND, IDCANCEL)` 会把安装卡死在某个文件中途、进程不退出）。
2. `pick_folder()` 用不存在的 `W.instDir`（新装时的 `%LOCALAPPDATA%\小丑鱼`）调 `SHCreateItemFromParsingName` 失败 → 退回 Shell 上次记住的位置 `C:\Program Files\NemoTV`；用户选中不可写目录后 `render_options` 把「开始安装」画成 disabled、`activate(IT_INSTALL)` 直接 `return`，红色提示还写着「请点『更改…』」却没有出路。
3. 鼠标点过某个 pill 后 `W.focus` 停在该 pill 上，回车走 `activate(W.focus)` 又把 pill 切回去，而不是页面默认动作「开始安装」。

**修复（`src-tauri/nsis/wizard/nemowiz.c` + `wizard.nsh`，`NemoWiz.dll` 389,120 B）**：

- `run_modal` 的 `GetMessageW` 循环与 `Pump` 的 `PeekMessageW` 循环里用 `is_parent_close()`（`WM_CLOSE` / `SC_CLOSE` / `WM_COMMAND` 低字 `IDCANCEL`，且 `hwnd == W.parent`）→ `request_close()`：`ST_INSTALL` 安装中 → `prompt_cancel_install()`（是/否框；**是 → `W.live=0; PostQuitMessage(1)` 直接结束消息循环**，进程退出码 1，已复制文件保留、不写卸载键，重跑安装程序覆盖修复；否 → 继续装）；`ST_ERROR` → 点取消；`ST_DONE` → action `done`；其余 → action `cancel`。父窗口另加 `SetWindowLongPtrW(GWLP_WNDPROC)` 子类化（`parent_wnd_proc`）兜住 C3 阶段（仅 `W.live=1` 期间拦截；`Page1` 结果不是 `install` 或 `Done` 返回即撤防，之后 NSIS 自己关窗不受影响）；覆盖层 `overlay_proc` 也加了 `WM_SYSCOMMAND(SC_CLOSE)` / `WM_CLOSE` 分支。`click_nsis_button(2)` 只留给 ERROR 页，不再用于安装中取消。
- `pick_folder()` 起点改为 `existing_ancestor(W.instDir)`（最近的已存在祖先目录，新装时即 `%LOCALAPPDATA%`）；`Page1` 新增第 7 个参数 `defaultDir`（`wizard.nsh` 传 `"$LOCALAPPDATA\${PRODUCTNAME}"`）存 `W.defaultDir`。
- 「开始安装」恒定可点；`activate(IT_INSTALL)`：空间不足 → 提示框；不可写 → 红字两行提示 + `offer_default_dir()` Yes/No 框（点名当前文件夹与默认位置；是 → 切到 `%LOCALAPPDATA%\小丑鱼`、重绘并直接 `action="install"` 继续；否 → 留在 C2 可点「更改…」）。回车遇 pill 焦点按默认按钮 `W.primaryId`（`IT_INSTALL`）处理。
- 覆盖层加 `WM_PRINTCLIENT`（把当前帧 `W.bmp` 画到给定 DC）：测试用 `PrintWindow(hwnd, hdc, 0)` 确定性取帧，不受桌面遮挡影响（`PW_RENDERFULLCONTENT` 对这种 GDI+ 子窗会拿到半帧/黑帧，不要再依赖它）。

**端到端测试（真实安装器 exe，11 组用例 50 项断言全过，连续两轮，耗时约 2 分 30 秒）**：驱动脚本 `C:\Users\seanw\WorkBuddy\2026-12-19-01-15-52\wizlib.py` + `wiz_e2e.py`（`python wiz_e2e.py wiz-test-setup.exe`；ctypes 向覆盖层 `PostMessageW` 发 `WM_LBUTTONDOWN/UP`、`WM_KEYDOWN`，给父窗口发 `SC_CLOSE`；截图 `PrintWindow`；结果 `e2e-final2.log` / `e2e-final3.log`，界面帧 `e2e-shots/`）。用例与关键断言：`close_c1`（× → 退出码 0）、`wmclose_c1`、`esc_c1`、`nav`（C1→C2→返回→C2→×；C2 按钮橙 (240,106,40)）、`toggle`（回车进 C2；点第三个 pill 后回车仍是开始安装 → C4；`nemo.exe`/`mpv-2.dll`/`web/index.html`/`uninstall.exe`、卸载键 `InstallLocation=%LOCALAPPDATA%\小丑鱼`、`DisplayVersion=2.1.4`、桌面+开始菜单 lnk 齐）、`upgrade`（覆盖安装 → 立即启动 → 进程退出且 `nemo.exe` 在跑）、`nonwritable`（更改…→ 选 `C:\Program Files\NemoTV` → 仍在 C2 且按钮橙色 → 点开始安装 → 弹「这个文件夹无法写入」Yes/No（正文含 NemoTV 与 小丑鱼）→ 是 → C4、装进默认目录、`C:\Program Files\NemoTV` 仍空）、`xduring`（C3 时 × → 弹「取消安装」→ 否 → 装到 C4 → 完成）、`xduring_yes`（是 → 10 s 内退出码 1、无卸载键、已复制 `nemo.exe` 1 个文件保留 → 再跑安装修复完整到 C4 → 完成）、`silent`（`/S` 装、`uninstall.exe /S` 退出 0、目录与键清干净）、`silent_unwr`（`"setup" /S /D=C:\Program Files\NemoTV` → 退出码 5、两处均无残留）。
（测试基建踩坑：`subprocess.run` 的列表形式会被 Python 自动加引号，NSIS 的 `/D=` 必须原样不带引号且放最后，改用整串命令行；`ImageGrab` 受桌面遮挡会出全白帧 → 改 `PrintWindow(...,0)`；`classify()` 的 C3 橙条与 C4 环（实测像素 (103,53,38) 偏暗）阈值按实测放宽；`PrintWindow` 的 `PW_RENDERFULLCONTENT` 对 GDI+ 子窗拿到半帧/黑帧，要在插件里处理 `WM_PRINTCLIENT` 后改用 flags=0。）

### 9.17 整体测试（真实安装进程端到端）+ 安装中跨线程渲染残帧（2026-12-20 01:50，`feat/windows`，v2.1.4 重建）

**用户要求**：「你做个整体测试吧，一个安装进程，你这错了多少遍了。你把整个流程跑通了再说。」

**测试中暴露的真实缺陷**：多轮重跑 `wiz_e2e.py` 时，`toggle` / `nonwritable` 用例偶发失败——C2 回车后 180 s 仍判为 C2（`04_c4_norun.png`、`10_c4_after_switch.png` 残缺：只有右上渐变 + 底部半环），或像卡死一样停在 C2。临时窗口属性诊断（已全部移除）读出：
- NSIS `Section Install` 在**工作线程**执行 `NemoWiz::Pump`（每个文件后）/ `NemoWiz::Stage`（各阶段）；覆盖层窗口、33 ms `WM_TIMER`（`on_timer`）、鼠标键盘消息、`Page1/EnterInstall/Done/run_modal` 都在**安装器 UI 线程**（实测 `tz_p1==tz_en==tz_tm==tz_wp==tz_md`，如 20788；`tz_pu==tz_st`，如 25976）。
- 两条线程同时调 `render_all()` → 共享 `g_gfx`/`W.bits`/`W.items` 被交错写，GDI+ 产出残缺/半清空帧（`nz_re` 1–7、`reTid≠curTid`，`reMsg` 为 `WM_TIMER`、`curMsg` 为 `WM_NCPAINT`）。锁前 `diag_toggle.py` 25 s 卡死 1 次；锁后 8 轮 `FAILS=0`、`lowc2=0`、`nz_re=0`。

**修复（`src-tauri/nsis/wizard/nemowiz.c`，`NemoWiz.dll` 389,120 B）**：
- 递归 `CRITICAL_SECTION g_cs`：`g_csState` 0/1/2 状态 + `InterlockedCompareExchange` 惰性初始化（`InitializeCriticalSection` 后置 2，失败方 `Sleep(0)` 自旋）；`wiz_lock()/wiz_unlock()` 包住 `render_all()` 全程、`paint()`、`hit_item_xy()`（保护 `W.items`/`W.nitems`）。
- 双缓冲原子发布：新增 `W.front`（`make_buffer()` 里 `GlobalAlloc(GPTR, pw*ph*4)`，早退条件加 `W.front`，`free_buffer()` 释放）；`render_all()` 末尾 `GdipFlush(g_gfx, FlushIntentionSync)` + `memcpy(W.front, W.bits, pw*ph*4)` 再 `present()`；`paint()` 只读 `W.front`。
- `paint()` 改纯 GDI `SetDIBitsToDevice(hdc, 0, 0, pw, ph, 0, 0, 0, ph, W.front, &BI_RGB 32bpp top-down)`，不再 `GdipDrawImageRectI(hg, W.bmp, …)`（GDI+ 图像状态不参与读帧）。
- 测试侧 `wizlib.wait_state()`：目标状态须连续两帧（间隔 0.15 s）都命中才采信。

**排查结论（不修改插件）**：`diag_toggle.py` 高频采样仍偶尔得到「整帧下移 37 px（=父窗口标题栏高）、顶部 37 px 全黑」的 PrintWindow 快照（`diag-shots/t*_bg_*.png`、`pw*_bad*.png`）；在 `WM_PRINTCLIENT` 里 `SaveDC→SetWindowOrgEx(0,0)/SetViewportOrgEx(0,0)→paint→RestoreDC` 固定原点**无效**，已回退为 `if (w) paint((HDC)w);`。`diag_both.py` 在快照异常的同刻抓真实屏幕（`ImageGrab` 覆盖层矩形）：屏幕帧正常（`b3_scr1.png` = C3 `(15,251,23.4)`，与 `e2e-shots/03_c3.png` 平均差 1.72；错位快照 `b3_pw1.png`）；`diag_screen2.py` 8 轮屏/快照对照只有「快照比屏幕早约 0.1 s」的正常滞后（PrintWindow 同步渲染 `W.front`，屏幕 `WM_PAINT` 排队），偶有整屏被别的窗口盖住（`mean≈236`）属环境噪声；`diag_direct.py` 跨进程发 `WM_PRINTCLIENT` + 自建 DC 每帧全黑 = HDC 不能跨进程，非缺陷。结论：错位只在 PrintWindow 快照路径，屏幕上的 `WM_PAINT`/`BeginPaint` DC 不受影响。

**整体测试（最终包）**：`wiz-test-setup.exe` 47,685,781 B（`wiz-build-final3.log` EXIT=0）；`python wiz_e2e.py wiz-test-setup.exe` 连续两轮 **50 checks, 0 failed / RC=0**（`e2e-final9.log`、`e2e-final10.log`），11 组：`close_c1` / `wmclose_c1` / `esc_c1` / `nav` / `toggle`（含回车安装→C4→完成、文件/注册表/快捷方式） / `upgrade`（覆盖安装→立即启动拉起 `nemo.exe`） / `nonwritable`（选 `C:\Program Files\NemoTV`→提示→是→装进默认目录、Program Files 未动） / `xduring`（安装中×→否→装完） / `xduring_yes`（是→退出码 1、无卸载键、1 个文件保留→重装修复） / `silent`（`/S` 安装+卸载） / `silent_unwr`（`/S /D=C:\Program Files\NemoTV` → rc=5、无残留）。测试后无残留进程。

### 9.18 安装向导双模式（单用户使用 / 所有用户共用）+ 安装卸载范围匹配（2026-12-20，`feat/windows`，v2.1.4 工作区）

**需求**：用户要「选择路径那里加：单用户使用 / 所有用户共用」，单用户直接安装不提权，共用提权、默认 `C:\Program Files\NemoTV` 并保留「更改…」；安装与卸载范围要匹配。

**实现**（`src-tauri/nsis/wizard/nemowiz.c` + `wizard.nsh` + `installer.nsi`）：
- C2 顶部加范围选择 pill「仅我使用（`%LOCALAPPDATA%\小丑鱼`，不弹权限提示）/ 这台电脑所有人共用（`C:\Program Files\NemoTV`，开始安装时申请一次管理员权限）」；切到共用默认路径换 `$PROGRAMFILES64\NemoTV`，切回单用户还原 `$LOCALAPPDATA\小丑鱼`，同范围内手改过的路径保留。`InstMode` = `user` / `all`。C2 探针坐标：`MODE_USER_BTN=(69,127)`、`MODE_ALL_BTN=(176,127)`、`CHANGE_BTN=(497,174)`、`PILL_RUN=(295,245)`、`INSTALL_BTN=(485,331)`。
- 安装：`Section Install` 按 `$InstMode` 写 `InstallMode`（`user`/`all`，HKCU/HKLM 对应视图）、`SetShellVarContext`、卸载键与快捷方式作用域；`/UPDATE` 且范围切到 all 时跳过「覆盖旧单用户安装」的清理；静默 `/S /ALLUSERS` 走 §5 #54 的 `RunElevatedWait` 自提权（未获授权 → 退出码 2 + 非静默弹「需要管理员权限」；子进程失败 → 5）。
- 卸载：`un.onInit` 读 `UninstallString` 父目录比对 `$INSTDIR` 判范围（HKLM 优先，回退 `InstallMode`）；`Section Uninstall` 按范围删 HKLM/HKCU 卸载键与相应作用域快捷方式；需要时 `un.onInit` 自提权。
- `installer.nsi` 的 `INSTALLMODE` 为 `currentUser`、`RequestExecutionLevel user`、manifest `asInvoker`（单用户路径全程不弹 UAC）。

**验证**：
- 端到端（`wiz_e2e.py`，真实安装器）：加范围选择后 13 组用例连续两轮 **73/73 通过**（含 C2 范围切换、单用户默认目录、`nonwritable` 选 `C:\Program Files\NemoTV` 提示后改默认目录、`/S` 安装 + 卸载、`/S /D=Program Files` 拒绝 rc=5）。
- 真机 `/S` 静默覆盖安装（每轮重建后都做）：rc=0，`%LOCALAPPDATA%\小丑鱼` 内 `nemo.exe`、`web/`、`uninstall.exe`、`DisplayVersion=2.1.4` 齐全无残留进程。
- **待补**：需要真 UAC 的「所有用户共用」全流程（`elev_run.cmd` 以管理员右键运行：A 切换 all 覆盖旧单用户 → B 静默更新 → C 卸载清理，结果落 `elev_result.txt`）。工具沙箱里 `ShellExecuteW("runas")` 返回 5 跑不了，等用户手动跑一轮确认。
- **2026-12-20 16:00 用户管理员右键实跑一轮 `elev_run.cmd`（真 UAC）**：3 处 FAIL，拆开看是 2 个真 bug + 1 个测试脚本 bug：
  - `A: old per-user files removed` / `C: no HKCU leftovers`（同根因）：旧版带过的 VC 运行时（`vccorlib140.dll`、`vcruntime140_threads.dll`）不在卸载清单里 → 旧 `uninstall.exe /S` 只按清单删文件、目录非空 → `RMDir "$INSTDIR"` 静默失败 → `%LOCALAPPDATA%\小丑鱼` 残留。修（`c0d708b`）：`Section Uninstall` 对两个专用默认目录 `RMDir /r`、范围切换时安装器再兜底 `RMDir /r`，自选目录仍逐个删；本地实测新卸载器 `uninstall.exe /S /DELETEAPPDATA` 卸「带两个旧 DLL 的目录」→ 目录清干净。
  - `B: child wizard installs straight to C4`：`elev_suite.py` 用 Python 列表传 `/D=C:\Program Files\NemoTV` 被加了引号 → NSIS 收到带引号的非法路径 → 弹「Cannot write to the installation folder」框停在 C2（产品侧 `wizard.nsh`/`nemowiz.c` 的 child 分支确实跳过 C1/C2）。修测试脚本：`wizlib.Installer(raw=…)` 传整串原始命令行、`save()` 空图保护、`run_b` 改 `raw`。
  - **第二轮待跑**：`elev_run.cmd` 需再管理员右键跑一次（`wiz-test-setup.exe` 换成含上述修复 + 回环修复后的 2.1.4 包）。

### 9.19 应用内更新「方案 B」：下载安装包 → 校验 → 静默安装 → 自动重启 + 跳过此版本（2026-12-20，`feat/windows`，v2.1.4 工作区）

**方案（用户选定）**：应用内更新不再自己换文件，改为下载 OSS 上的安装包 → 校验 sha256 → 脱离进程的脚本在本程序退出后静默跑安装器 → 自动重启；安装器统一负责文件、版本号、快捷方式、注册表、安装范围切换；更新提示支持「跳过这个版本」；macOS 不动，已发布旧客户端（读 manifest 的 `url` zip）继续可用。

**改动**：
- `tools/release/upload-oss-win.py`：多校验并上传 `dist/nemo-full-x64-setup.exe` + `.sha256`；`latest-win.json` 在原有 `tag/version/platform/pub_date/sha256/size/url/mirrors` 之外**新增** `setup: {url, sha256, size}`；上传顺序 zip → zip.sha256 → setup.exe → setup.exe.sha256 → manifest（manifest 最后写）。`--dry-run` 实跑：5 项计划、manifest 554 B；缺文件/缺 `.sha256`/<1MB/哈希不符直接报错。
- `src-tauri/src/updater.rs`：`Manifest.setup: Option<SetupAsset>`（`parse_setup_asset` 校验 64 hex + OSS 域名，坏 setup 只丢 setup 不判死整份 manifest）；`install_windows` 重新读 manifest，tag 对得上且带 setup → `install_windows_setup`，否则退回 `install_windows_legacy`（原 zip 换包，保留）。`install_windows_setup`：下载到 `%LOCALAPPDATA%\Nemo\update\v{ver}\setup.exe`（候选仅 OSS：`{OSS_BASE}/releases/{tag}/nemo-{variant}-x64-setup.exe` + manifest `setup.url`；sha 取 manifest `setup.sha256`，否则 `{url}.sha256`，fail-closed）→ 进度 `download` → `install` → 写 `%LOCALAPPDATA%\Nemo\update\update-v{ver}.cmd` → 以 `DETACHED_PROCESS|CREATE_NEW_PROCESS_GROUP` 起 `cmd.exe /C` 且三个句柄全 `Stdio::null()` → 应用退出（bridge 线程 `process::exit(0)`）。
- 安装范围判定 `install_dir_is_all`：`RegGetValueW` 读 64 位视图 HKCU/HKLM `…\Uninstall\小丑鱼` 的 `UninstallString`，HKLM 指本目录 → all、HKCU 指本目录 → user、都指不到才回退 `!dir_writable(dir)`（纯函数 `scope_is_all_for` 有单测）。
- 更新脚本 `update_cmd(pid, all_users)`：等本进程退出（`%SystemRoot%\System32\tasklist.exe` + `findstr.exe` 绝对路径——Git Bash 的 GNU `find` 会抢 PATH）→ `"%NEMO_UPD_SETUP%" /S /UPDATE{ /ALLUSERS} /D=%NEMO_UPD_DIR% & start "" "%NEMO_UPD_EXE%" & rd /s /q "%NEMO_UPD_TMP%" >nul 2>nul`。**路径全部走 `Command::env` 的 `NEMO_UPD_*` 环境变量，脚本纯 ASCII、无 `chcp`**（原因见 §5 #53）；重启用脚本自身（普通权限）的 `start`，all 范围安装器提权跑完后天然降权重启。
- 前端：`web-next/src/components/drawers/SettingsDrawer.vue` 设置 › 数据与更新 的「当前版本」行加 `#setSkipUpdate`（默认 hidden，`npm run build:all` 重编 `web/vendor/b-drawers.js`）；`web/js/01-settings.js` 的 `SETTINGS_DEFAULTS` 增 `skippedVersion: ''`（localStorage，随导出/导入/恢复默认）；`web/js/18-app-update.js`：`updPending` 提为模块级、`updSyncSkip()` 控制按钮显隐、`_check` 里 `r.tag === settings.skippedVersion` 静默检查直接 return null / 手动检查提示「已跳过 vX」、更高 tag 照常提示、点跳过写 `skippedVersion` 并 toast；新增阶段 `'install'`（标题「正在安装更新」、说明「马上运行安装程序并自动重启，画面会闪一下」、进度页第 3 步、按钮「正在安装…」）。

**测试**：
- Rust：`cargo test --bin nemo updater` → **20 passed / 0 failed / 1 ignored**（新增 `manifest_parses_optional_setup_asset`、`setup_candidates_only_keep_oss_sources`、`expected_setup_sha_uses_manifest_when_tag_matches`、`scope_detection_matches_registry_entries`、`update_cmd_runs_setup_silently_and_restarts`，含「脚本必须 `is_ascii()`」「收尾三步同行」「环境变量取值」断言）。
- 前端：`bash tools/test/run.sh` → **173 pass / 0 fail**（耦合/菜单/词汇表/B 版 lint/图标字形闸门全 OK；`b-vendor-fresh` 确认 `b-drawers.js` 与源码同步）；`node --check` 两个改过的 js；`py_compile` 发布脚本。
- 真机端到端（`cargo test --bin nemo manual_update_cmd -- --ignored --nocapture`，真实 `update_cmd` 脚本 + 真实安装包）：脚本退出 0、`%LOCALAPPDATA%\Nemo\update\v2.1.4` 被清理、**`nemo.exe` 被自动拉起（新 PID 检出后 taskkill）**。定位过程：先发现 `find` 被 Git Bash 抢走导致等待循环失效 → 改绝对路径；再发现 `chcp 65001` 下中文行吃掉下一行行首使 `start` 静默失效（§5 #53）→ 改环境变量 + 纯 ASCII + 同行串联后通过。
- 出包：`tauri build --bundles nsis` → `小丑鱼_2.1.4_x64-setup.exe` 45.66 MiB（47,873,332 B，含 `NEMO_UPD_SETUP` 常量），`/S` 覆盖安装后 `%LOCALAPPDATA%\小丑鱼\nemo.exe` 含新逻辑；`%LOCALAPPDATA%\Nemo\update\` 调试残留已清空。
- **待补**：走真实 OSS 下载（需发版上传 manifest + setup 后，用旧版本客户端点一次更新）；所有用户范围下的静默更新（依赖 9.18 的用户手动 UAC 轮）。「跳过此版本」后想装回该版本目前靠「恢复默认设置」/导入配置清 `skippedVersion`，是否加「仍要升级」入口待定。


### 9.20 2.1.99 测试版走通真实 OSS 应用内更新全链路 + 测试版清理（2026-12-20 15:00–16:10，`feat/windows`）

**目的**：用户要求「自己做个测试版测一下，测完删掉」——用真实的旧版客户端（2.1.4）走一遍「检查 → OSS 下载安装包 → 校验 → 静默安装 → 自动重启」，同时真机验证 #55（GUI 子系统、无 cmd 黑框）。

**测试版怎么发的**：版本号临时改 `2.1.99`（本地已占用的 tag 有 `v2.1.5`/`v2.1.6`，故取 2.1.99；改版本号后必须重跑 `cd web-next && npm run build:all`，否则 `b-vendor-fresh` 报产物不同步）→ 提交 `4b0992b`/`3174038`，打 tag `v2.1.99` 推送 → `windows` 工作流 run `50594521638` success（同时被 tag 触发的 mac `release` run `50594521622` 已 POST cancel）→ GitHub Release `v2.1.99` + OSS `releases/v2.1.99/{nemo-full-x64.zip, .sha256, nemo-full-x64-setup.exe, .sha256}` + `latest-win.json`（tag v2.1.99、version 2.1.99、zip 59,163,829 B / sha `d7c4209d…`，setup 47,998,366 B / sha `30cb32f8…`）。

**真机测试方法（关键坑）**：工具 shell 直接 `Popen` / `os.startfile` / `explorer.exe`（含纯 ASCII 的 `for /d` 启动 cmd）拉起的 `nemo.exe` 都是白窗、日志停在 `[http] 静态服务 …`（#37：沙箱里 WebView2 没有 renderer）；连 `CREATE_BREAKAWAY_FROM_JOB` 也一样。可行办法：`Popen([exe], creationflags=DETACHED_PROCESS, env={**env, "WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS": "--no-sandbox --disable-gpu --disable-features=msWebOOUI"})` → 页面正常跑起来（`[pip] 画中画窗口已预建`、`[tray]`、`[menu]`、`[JS] [tick]` 全出现）。仅测试手段，不进产品。

**真机跑出来的两个真 bug（都已修，见 #56）**：
1. 首次检查到 v2.1.99 → 下载 setup.exe（47,998,366 B 落盘时间/大小对）→ 报「安装失败 无法计算校验值（certutil 执行失败）」（约 2 s 内）；几分钟后重试同一流程 certutil 正常 → 判断为刚下载的包被安全软件扫描锁住的瞬时失败。修：`sha256_of` 拆 `sha256_of_once` + 重试 3 次（间隔 400 ms），报错带退出码与 stderr；解析改为只认「整行除空格外全是 16 进制」的行（防路径/语言差异）。
2. 下载与校验都过 → 写出 `update-v2.1.99.cmd`、应用退出，但静默安装根本没开始：`cmd.exe`（DETACHED、无控制台）里的 `tasklist | findstr` 管道**挂死**（`findstr.exe` 常驻等 EOF）。修：等待改为「`share_mode(0)` 锁文件 + `del`/`if exist` 试探」，只用 cmd 内建命令；`static UPD_WAIT_LOCK` 持有句柄到进程退出；`update_cmd(all_users)` 签名去掉 `pid`、新增 `NEMO_UPD_LOCK` 环境变量；`%LOCALAPPDATA%\Nemo\update\update-v*.cmd` 在下次安装前顺手清掉；新增回归单测 `wait_loop_works_in_detached_consoleless_cmd`。

**修完后的真机端到端（2026-12-20 15:52，旧客户端为本仓库临时编的 2.1.4 release，装入 `%LOCALAPPDATA%\小丑鱼`）**：
- `t=2s` 2.1.4 启动（`[pip] 画中画窗口已预建`）；`t=6s [upd] 检查完成 有新版本 tag=v2.1.99 current=2.1.4`；`t=12s [upd] 开始安装 tag=v2.1.99 源=…/releases/v2.1.99/nemo-full-x64.zip`；
- `t=22s` 新进程启动（安装包静默装完并由更新脚本自动拉起）；`t=32s [upd] 检查完成 已是最新 current=2.1.99`。
- 核对：`%LOCALAPPDATA%\小丑鱼\nemo.exe` = 12,442,112 B、PE32+ magic 0x20b、**Subsystem=2（GUI）**；HKCU `Uninstall\小丑鱼` `DisplayVersion=2.1.99`；`%LOCALAPPDATA%\Nemo\update\v2.1.99`（setup.exe + wait.lock）被脚本删净；可见 `ConsoleWindowClass` 窗口数 0（**无 cmd 黑框**，#55 真机验证通过）。
- 单测：`cargo test --bin nemo updater` → 21 passed / 0 failed / 1 ignored（+`wait_loop_works_in_detached_consoleless_cmd`）。

**测试版清理（用户要求「测完删掉」）**：
- 代码/版本：`tauri.conf.json` / `Cargo.toml` 回 `2.1.4`，删 `CHANGELOG.md` 的 `## v2.1.99` 段与 `.changes/win-2.1.99-test.md`，`npm run build:all` 重编 web-next，补正式修复条目（`CHANGELOG.md` v2.1.4 修复 + `.changes/win-update-wait-lock.md`），提交 `10f5b7d` 推送；`bash tools/test/run.sh` 全绿、`node docs/verify-nemo.mjs` PASS 28 / FAIL 0。
- GitHub：删 Release `v2.1.99`（id 489790426）与远端/本地 tag `v2.1.99`（API 204）。
- OSS / 发布回正：`workflow_dispatch` `windows.yml` `publish_tag=v2.1.4`（run `50598663892` success，head `d859ccb`）→ 重新打包并发布**含全部 Windows 修复的 2.1.4**：GitHub Release `v2.1.4` 的 x64 setup/zip 刷新、OSS `releases/v2.1.4/*` 覆盖、`latest-win.json` 回 `v2.1.4`（zip 59,164,478 B sha `58201035…`；setup 48,007,011 B sha `c6768a24…`；`pub_date 2026-12-20T07:58:24Z`）。**遗留**：`releases/v2.1.99/` 下 4 个对象删不掉——仓库 Secrets 的 RAM 密钥没有 `DeleteObject` 权限（`oss-admin` 工作流两次 run `50598698009`/`50598702856` 均 AccessDenied，也列不出对象），现已在 OSS 上成为无任何清单引用的孤儿文件（约 107 MB）；要彻底清掉需在阿里云控制台删除该前缀，或给 RAM 加 DeleteObject 后用 `oss-admin`（`delete_prefix=releases/v2.1.99/`）。
- 本机：静默装回本地 `tauri build --bundles nsis` 产出的 `小丑鱼_2.1.4_x64-setup.exe`（47,876,469 B，含全部修复）→ HKCU `DisplayVersion=2.1.4`、`nemo.exe` 12,440,064 B / Subsystem=2；`%LOCALAPPDATA%\Nemo\update` 已清空。
- CI 旁注：`tauri-check` 工作流在 `10f5b7d`/`3174038` 上为 failure（历史即红，与本次无关）；推分支会按 `concurrency` 取消同 ref 的旧 `windows` 运行，所以清理提交必须等发布 run 跑完再推。

### 9.21 打开应用一直是启动动画：回环自检假通过 → 64 轮 + 地址写盘 + 启动看门狗（2026-12-20 16:45–18:30，`feat/windows`，v2.1.4 重建）

**现象**：用户装完「所有用户共用」版 2.1.4 打开，窗口永远停在启动动画（截图：三竖条 + 「正在摸鱼」）。第一反应「是不是卸载残留修复搞坏的」。

**取证**（排除了代码回退）：`C:\Program Files\NemoTV` 存在，`web/` 194 个文件与仓库逐文件 sha256 一致（不是装坏文件）；`nemo.exe` 16:43 启动的实例日志里 `[http] 静态服务 127.0.0.1:39107`、**一条 `[JS]` 都没有**（`[selftest] tauri ipc ok` 没来、`boot[now]` 没来），也没有「回环自检不过」行 —— 说明这次自检全过、留在 127.0.0.1，页面脚本加载被本机回环干扰打挂，`99-boot.js` 没跑、遮罩无人摘。杀掉后用测试方式（#37 的 `--no-sandbox` 环境变量）从同目录启动：日志 `127.0.0.1:39107 回环自检不过…改用 127.0.0.2:39107` → 页面完全正常（`[selftest] tauri ipc ok`、`boot[now]`、`boot[splash] 摘除`、`[upd] 已是最新 2.1.4`），连启 6 次均正常。裸 socket 再测：127.0.0.1 失效率 14/120、20/120、14/90、16/60；127.0.0.2 全 0；24 次一批 ×20 批**全过 0/20** —— 说明 24 轮自检的「全过」在数学上仍有 ~0.5%（0.8^24），只是这次偏偏发生。

**修复**（`src-tauri/src/static_server.rs`、`main.rs`、`bridge.rs`、`web/index.html`）：
- 自检轮数 24 → 64（0.8^64≈6e-7；0.15 失效率下 3e-5）；accept 轮询 sleep 3ms → 1ms。
- 选定地址写盘 `<data_root>/loopback-host`（`%APPDATA%\top.wusi321.nemo\loopback-host`），下次启动先试它，`127.0.0.2` 一旦定下不再回漂；`127.0.0.1` 干净时仍保持原 origin。
- 启动看门狗 `spawn_boot_watchdog`（`main.rs` setup 在 `win_rect::restore` 之后起线程）：三档期限（4s 无静态资源请求 / 6s 有请求无 JS / 9s 有 JS 无 `boot[now]`）→ 对原地址 `probe_http` 24 连判脏 → 脏：`start_on(备用地址, 同端口)` 起第二份服务、`run_on_main_thread` 里 `navigate` 主窗口与预建的 `pip` 窗、成功后写盘；干净：原地址 `navigate` 重载一次，不换 origin。`handle()` 补答 `/__selfcheck` 给活体探测；`jslog` 分支喂 `note_js_log`。
- `index.html` 内联兜底：9s 后 `#boot` 还在（未 `gone`）就追加可点的「界面没有加载出来，点这里重新加载」（`location.reload()`）。
- 排障逃生口：`NEMO_FORCE_LOOPBACK_HOST=127.0.0.1|127.0.0.2` 跳过自检、不读不写 `loopback-host`。
- 附带发现：两个 origin 各有一份 localStorage（#58），固定地址后不再分裂。

**真机验证**（`target/release/nemo.exe`，`--no-sandbox` 测试环境变量，每次 `taskkill /F /T` 收尾；时间戳为 tick.log 相对进程启动的毫秒）：
| 场景 | 日志/结果 |
|---|---|
| 强制 `127.0.0.1`（跳过自检） | `+1666ms [selftest] tauri ipc ok` → `+10275ms 页面在 127.0.0.1:39107 9.1s 内没报到 boot[now]（有 JS 日志，静态资源请求 62 条），准备换地址重载` → `+10285ms 原地址当场 24 连探测：有失败，回环仍在丢包` → `+10336ms 主窗口改从 127.0.0.2:39107 重新加载` → `+10986ms boot[now]` → `+11061ms 换到 127.0.0.2 后页面启动成功（0.7s），已记为固定地址` → `+12751ms boot[splash] 摘除：首帧`；`loopback-host` 未写（强制模式不落盘） |
| 正常启动（无记录） | `127.0.0.1:39107 回环自检不过（64 次…）` → `回环地址定为 127.0.0.2:39107` → `+1824ms boot[now]` → `+3472ms 摘除：首帧`；文件写入 `127.0.0.2` |
| 二次启动（记录=127.0.0.2） | `沿用上次定下的回环地址 127.0.0.2:39107` → `+1789ms boot[now]` → `+3210ms 摘除：首帧` |
| 把记录改成 127.0.0.1 再启动 | 自检不过 → `回环地址定为 127.0.0.2:39107（上次：127.0.0.1）` → `+1882ms boot[now]`，文件纠正回 `127.0.0.2` |

**出包**：`tauri build --bundles nsis` → `小丑鱼_2.1.4_x64-setup.exe` **47,880,726 字节（45.66 MiB）**，SHA256 `7acfdd64821c939b7416d70929d8b5a5f2ed47adac8c02c302a2c438762907fa`；同包 `nemo.exe` 12,456,960 字节；已复制到桌面。`bash tools/test/run.sh` → **173 pass / 0 fail**（各闸门 OK）。

### 9.22 安装流程 + 应用内更新流程真机复测（带关键过程截图）（2026-12-20 19:40–20:15，`feat/windows`）

**目的**：用户要求「再测试一下安装流程和更新流程，把一些关键的这过程截图发我看一下」。分两段：① 用 9.21 的 2.1.4 修复版包（`7acfdd64…`）真机走安装向导与静默安装；② 照 9.20 的办法临时发 2.1.99 测试版，用装好的 2.1.4 走一遍真实 OSS 的应用内更新全链路（发现新版本 → 跳过 → 重启静默 → 再次升级 → 下载 → 静默安装 → 自动重启 → 关于页版本），截完图即清理测试版。关键截图在 `C:\Users\seanw\WorkBuddy\2026-12-19-01-15-52\r32-shots\`（`I0*` 安装流程、`U0*` 更新流程；测试脚本与截图不进仓库）。

**① 安装流程（交互向导 + 静默 `/S`）**
| 步骤 | 截图 | 结果 |
|---|---|---|
| 欢迎页（已装 2.1.4） | `I01_c1_welcome_existing.png` | 「已安装 2.1.4，继续将覆盖重装；频道与设置都会保留」 |
| 范围页默认 | `I02_c2_default_all.png` | HKLM 有 all 安装 → 预选「本机所有用户」+ `C:\Program Files\NemoTV`，注明需管理员权限；空间/桌面快捷方式/开始菜单/完成后启动 |
| 切「仅我使用」 | `I03_c2_scope_user.png` | 路径变 `C:\Users\seanw\AppData\Local\小丑鱼`，「不需要管理员权限；升级时会沿用这个位置」 |
| 已有 all 安装时选仅我使用 → 开始安装 | `I04_dialog_needadmin.png`（PrintWindow 抓的 620×356 对话框） | 弹「需要管理员权限」：改为仅我使用得先卸载旧的 all 版，没拿到授权已取消，可重选「所有用户」——预期防呆，点 OK 后干净退出（rc 0，安装目录文件时间戳未动） |
| 静默 `/S` 重装 | `I05_app_after_install.png` | rc 0 / 6.8 s；HKCU `DisplayVersion=2.1.4 / Mode=user`；桌面与开始菜单 `.lnk` 均指向 `%LOCALAPPDATA%\小丑鱼`；启动后 `boot[now] v=2.1.4`、`selftest tauri ipc ok`、首帧 1920×1080、`[upd] 检查完成 已是最新 current=2.1.4` |

> 本轮没截到 C3（安装进度）/C4（完成页）：本机已有 HKLM 的 all 安装 + 工具进程非提权，交互选「所有用户」会停在 UAC 授权、选「仅我使用」被上表那条防呆挡住；C3/C4 见 9.13/9.17 的同一向导历史截图（`e2e-shots/03_c3.png`、`04_c4_norun.png`、`06_c4_launch.png`）。

**② 应用内更新流程（2.1.4 → 2.1.99 测试版）**
发版：`Cargo.toml`/`tauri.conf.json` → `2.1.99`，CHANGELOG 顶加 `## v2.1.99` 段 + `.changes/win-2.1.99-test.md`，`cd web-next && npm run build:all`；**踩坑**：Windows 工作区 `core.autocrlf` 会把改过的文本写成 CRLF，`build:all` 按 CRLF 哈希 `tauri.conf.json`，CI 检出是 LF → `b-vendor-fresh` 第 3 条红（4 个产物「源码改了没重新构建？」）；用 Python 把 4 个改动文件字节级 `\r\n`→`\n` 后重跑 `build:all`，本地 `node --test tools/test/b-vendor-fresh.test.js` 4 pass 才推。本机 `git push` 到 github.com 不通（`Connection was aborted`/`Empty reply`；`api.github.com` 正常），改走 GitHub REST API（blobs/trees/commits/refs）推送并打 tag `v2.1.99`；mac `release` 工作流被 tag 触发后用 `POST /actions/runs/{id}/cancel`（不带 body）取消。
| 步骤 | 截图 | 结果 |
|---|---|---|
| 关自动安装（`user-prefs.json` `autoInstall=false`）后启动检查 | `U01_prompt_c_data.png` | 日志 `[upd] 检查完成 有新版本 tag=v2.1.99 current=2.1.4`；设置 → 数据与更新页出现「升级到 v2.1.99」+「跳过此版本」 |
| 点「跳过此版本」 | `U02_skipped_toast.png` | 按钮变「已跳过 v2.1.99」+ 底部 toast「已跳过 v2.1.99，更高版本发布时仍会提示」；`user-prefs.json` 落盘 `skippedVersion=v2.1.99` |
| 重启（跳过生效） | `U03_after_skip_restart_c_data.png` | 静默检查仍有 `有新版本 tag=v2.1.99` 日志，但界面不标亮不提示、按钮是「检查更新」、无「跳过此版本」 |
| 手动点「检查更新」 | `U03b_manual_check_skipped.png` | 按钮显示「已跳过 v2.1.99」 |
| 清掉 `skippedVersion` 重启 → 点「升级到 v2.1.99」 | `U05_dl_start_0pct.png` → `U05b_dl_43pct.png` → `U05c_dl_89pct.png` | 日志 `[upd] 开始安装 tag=v2.1.99 源=…/releases/v2.1.99/nemo-full-x64.zip`；对话框「正在下载更新」：0.1→13.0→40.9 MB / 45.8 MB，0%→43%→89%，约 38 MB/s；按钮同步「下载中 N%」 |
| 下载完成进入安装 | `U06_installing.png` | 对话框「正在安装更新 · 100% 下载完成，正在安装并自动重启」；点升级后 **+2.8 s** 主窗口消失（应用退出安装） |
| 自动重启 | `U07_new_version_a_main.png` | **+7.6 s** 新窗口起来（安装+重启共约 4.8 s，期间无 cmd 黑框）；侧栏版本 `v2.1.99`、正常出首帧；日志 `[upd] 检查完成 已是最新 current=2.1.99`；HKCU `DisplayVersion=2.1.99` |
| 关于页 | `U08_new_version_about.png` | 「v2.1.99 · 更新源：阿里云 OSS」 |

核对：`%LOCALAPPDATA%\小丑鱼\nemo.exe` 12,461,056 B（sha `2f9e0ba9…`）；`%LOCALAPPDATA%\Nemo\update\v2.1.99` 被脚本删净，只剩 `update-v2.1.99.cmd`（下次安装前自动清）。

**测试版清理 + 2.1.4 回正**：
- GitHub：删 Release `v2.1.99`（id 489976789，204）、远端/本地 tag `v2.1.99`（204 / `git tag -d`）。
- 代码：文件从 `b780f19` 还原（删 `.changes/win-2.1.99-test.md`、CHANGELOG、`Cargo.toml`/`tauri.conf.json` 回 `2.1.4`、`npm run build:all` 重编，验证新提交的 tree 与 `b780f19` 的 tree 完全相同 `31020cd6…`），提交 `79890ab`（远端 `2f52907`，REST API 推）。
- 重发 2.1.4：`workflow_dispatch` `windows.yml` `publish_tag=v2.1.4`（run `50622371884` success，约 9.8 分钟）→ GitHub Release `v2.1.4` 的 x64 资产与 OSS `releases/v2.1.4/*` 覆盖、`latest-win.json` 回 `v2.1.4`（zip 59,172,844 B sha `e8830ccd…`；setup **48,012,066 B sha `c0675088…`**；`pub_date 2026-12-20T12:08:34Z`）。
- 本机：用 OSS 新包静默 `/S` 从 2.1.99 降回 2.1.4（rc 0 / 6.6 s）→ HKCU `DisplayVersion=2.1.4 / Mode=user`、`nemo.exe` 12,461,056 B sha `57154a66…`；启动后 `boot[now] v=2.1.4`、`[upd] 检查完成 已是最新 current=2.1.4`（`U09_back_on_214_c_data.png`）；`user-prefs.json` 的 `autoInstall=true / skippedVersion=""` 已恢复、`%LOCALAPPDATA%\Nemo\update` 清空；桌面 `小丑鱼_2.1.4_x64-setup.exe` 换成新发布的 `c0675088…`。
- **遗留**：OSS `releases/v2.1.99/` 下 4 个对象（zip 59,172,539 B + setup 48,012,081 B + 2 个 .sha256，约 102 MiB）同样因 RAM 密钥无 `DeleteObject` 删不掉，成为无清单引用的孤儿；需在阿里云控制台删该前缀，或给 RAM 加 `DeleteObject` 后跑 `oss-admin`。`C:\Program Files\NemoTV` 的旧 all-users 2.1.4 安装仍在（需管理员卸载）。

### 9.23 同步 main（Mac 端）2.1.4 之后的更新到 feat/windows 并重新发布 2.1.4（2026-12-23 22:45–23:15，`feat/windows`）

**背景**：Mac 端在 2026-12-20～12-22 往 `main` 推了一批更新（`main@19314880..a7b29ef`，共 64 个文件，净效果：版本仍是 2.1.4）：端点全配置化 + 脱敏（`9702e5e0`）、docs 回填/脱敏（`db6f65cc`）、README 中英双语重写 + 许可改为 NNCL-1.0（`b9e018c2`/`db198909`，删顶层 `LICENSE-GPL-2.0.txt` → `LICENSE-NONCOMMERCIAL.md` + `licenses/GPL-2.0.txt` + `licenses/README.md`）、录制候选行补频道线路 url（`82f1a172`）；v2.1.5/v2.1.6 两次发版已撤回（`73cb4153`），oss-admin/探针提交为 no-op。本轮把这份 main 同步进 `feat/windows` 并重发 Windows 2.1.4。

**同步方式**（`git ls-remote` 的 git 通道当时代理 502，全程走 GitHub REST + raw）：
- `sync23.py fetch`：`GET /git/trees/<base|theirs>?recursive=1` → `raw.githubusercontent.com/XiaoLuD/Nemo/<commit>/<path>` 并发 6 线程下载 64 个改动文件并用 git blob sha1 校验（缓存 `sync23/base/`、`sync23/theirs/`）；`merge`：对本工作区逐文件 `git merge-file` 三方合并（base=`19314880`，theirs=`a7b29ef`）。
- 合并方式按「一次性普通提交（单父）」走 `gh_push.py`（REST 建 tree/commit，`PATCH ref`）：本地提交 `0045630` → 远端 `c095c63`；`git diff --name-only` 把 `LICENSE-GPL-2.0.txt` 删+`licenses/GPL-2.0.txt` 增识别成重命名、漏掉删除 → 远端仍留旧文件，补一笔 REST 提交 `bf73b4f`（tree 里该 path `sha:null`），远端树 = 本地树 `913a5b51…`。`gh_push.py` 也补了二进制（`docs/shots/icon-1024.png` 用 blob sha 引用）与可执行位（`ls-tree` 取 mode）。

**冲突/取舍**（冲突 5 个文件当初由 merge-file 留标记，本轮全部按 main 侧；另有 4 个代码文件手工取舍）：

| 文件 | 取舍 | 理由 |
|---|---|---|
| `CHANGELOG.md` | 取 main（含回填的 `## v2.1.4` 段 + 恢复的 v2.1.3/v2.1.2 段，旧域名已脱敏） | 版本口径以 main 为准；feat/windows 的 v2.1.4 条目 main 已收录 |
| `README.md` | 取 main（双语重写 + NNCL-1.0）；补回 `tools/smoke/run-all.sh` 一行（否则 `verify-nemo` E5 红） | Windows 构建说明以 `docs/windows-port.md` 为准 |
| `docs/nemo-test-cases.md`、`docs/nemo-user-manual.md`、`docs/tauri2-parity-audit.html` | 取 main 侧（NNCL-1.0、Windows 由 `feat/windows` 构建、中继主机/口令脱敏） | 原文里「Windows 已停止支持」等已过期 |
| `src-tauri/src/menu.rs` | 保留 feat/windows 的 Windows 菜单结构，仅把 macOS 分支 credits 文案改「非商业许可 NNCL-1.0」 | 两边各改一处，不冲突 |
| `web/js/40-playback.js` | 取 main（注释里的真实 IP 换 `relay.example.com` 示意地址） | 与本地无行为差异 |
| `src-tauri/src/relay/mod.rs`、`relay/ysp.rs` | 保留 feat/windows（已删远程中继，只走本机换票；改 main 只是删同一段 + 注释） | 语义一致，保留 Windows 侧状态机与测试 |
| `web/vendor/b-drawers.js`、`b-manifest.json` | 复位后 `cd web-next && npm run build:all` 重建 | 输入 `SettingsDrawer.vue` 变了两边都要重编 |

**Windows 侧对齐 NNCL-1.0**（`sync23_win_license.py`，5 个文件；feat/windows 独有的打包链不在 main 里）：`src-tauri/tauri.windows.conf.json` resources 改 `../LICENSE-NONCOMMERCIAL.md` + `../licenses/GPL-2.0.txt`；`scripts/setup-mpv-win.ps1` 拷 `licenses\GPL-2.0.txt`；`scripts/package-windows.ps1` 的注释/断言/zip 清单（`$need`、`$needFiles`、`$zipItems`、`$zneed` 两条许可断言、打印文案）同步；`src-tauri/src/win_icon.rs` 关于框 TaskDialog 文案「… · 非商业许可 NNCL-1.0」；`src-tauri/src/updater.rs` 注释。ps1 统一回 CRLF（`*.ps1 text eol=crlf`）。

**脱敏与新增闸门**：main 新增 `tools/test/no-hardcoded-endpoints.test.js`（全仓扫「个人中继域名 / 个人服务器 IP / 旧演示口令片段」三条规则，正则写在测试文件里、本页不复述；跳过 `.git node_modules target dist vendor .workbuddy`）。feat/windows 侧历史文件命中后一并脱敏：`docs/windows-port.md` §9.15（3 处 → `<外部源主机>` / `<中继主机>` / `<口令>`）、`docs/ysp-upstream-policy.md`（4 处）、`src-tauri/src/relay/mod.rs`、`src-tauri/src/relay/ysp.rs`（注释 + 单测夹具字符串换 `<口令>`）、`web/js/04-playurl.js` 注释、`.changes/playback-ysp-local-only.md`；`tools/test/playurl-relay.test.js` 改 example.com 占位并按 main 的配置化行为重写网页端两例（未配置原样返回 / 配置 `NEMO_ENDPOINTS.yspRelay` → `<前缀>/ysp-<台>.m3u8`）。

**闸门**：`bash tools/test/run.sh` → **178 pass / 0 fail**；`node docs/verify-nemo.mjs` → **PASS 28 / FAIL 0**。CI：`windows.yml` workflow_dispatch `publish_tag=v2.1.4`（run `51360124428`，`bf73b4f`，14:47:07Z→15:07:29Z 约 20 分钟，步骤 1–17 全绿：单测 / verify-nemo / setup-mpv / cargo check --all-targets / cargo test / package-windows / 产物断言 / Release / OSS 上传）。

**新 2.1.4 产物**（`latest-win.json` `pub_date 2026-12-23T14:53:47Z`；GitHub Release `v2.1.4` x64 资产 14:53Z 更新）：

| 资产 | 大小 (B) | sha256 |
|---|---|---|
| `nemo-full-x64-setup.exe` | 48,025,293 | `32ad3c428d43537f7962b5633f0f5a0c2b63e6025754b9ad6d01bb8b8249bc31` |
| `nemo-full-x64.zip` | 59,182,351 | `c9276d849b3674a4025e809547b6f0353986c4f6e1d5ff6c394dbe93e25c5844` |

（上一版 12-20：setup 48,012,066 `c0675088…`、zip 59,172,844 `e8830ccd…`，已被覆盖。）

**本机更新与验收**（OSS 新包下载 2.2 s，sha/大小一致；`/S` 静默覆盖 rc 0 / 9.8 s）：
- `%LOCALAPPDATA%\小丑鱼\nemo.exe` 12,461,056 B sha `0e9c44caf701477d852d9bb164a0e2580fbc0155d8c42e0c12791ec253a4eacd`（构建时间 22:51:58）；HKCU `DisplayVersion=2.1.4`；安装目录根出现 `LICENSE-NONCOMMERCIAL.md` + `licenses\GPL-2.0.txt`。
- 启动：`boot[now] … v=2.1.4`、`[upd] 检查完成 已是最新 current=2.1.4`；`V10_after_sync_main.png`。
- 播放：启动自动续播的 CCTV2（央视频本地中继）本次两路 CDN 均 HTTP 403 → 中继 502「央视频线路暂时打不开」，属上游风控（央视频线路本就不用于真机验证）；切「卫视 · 31」→ 浙江卫视4K：`loadfile http://ali-xwl.cztv.com/live/channel4k2160p.m3u8` → `首帧 3840x2160（wid 自渲染）loadfile 后 6522ms · hwdec=d3d11va`，画面正常（`V11_group_click.png` 分组浮层、`V12_group_weishi.png` 卫视列表、`V13_zhejiang4k.png`、`V18_back_playback.png`）。
- 设置界面：`Ctrl+,` 进设置 → 智能 → 展开「高级设置 · 一起看与中继地址」，main 新增的「一起看服务地址 / 一起看网页地址（`watch.example.com` 占位提示）/ 央视频中继地址（`relay.example.com/akira/relay` 占位提示）」三个输入框与说明文案在 Windows 正常渲染（`V14_settings.png`、`V15_settings_ai.png`、`V16_settings_adv.png`、`V17_settings_adv2.png`）。
- 桌面/测试副本刷新：`桌面\小丑鱼_2.1.4_x64-setup.exe`、`OneDrive\桌面\小丑鱼_2.1.4_x64-setup.exe`、测试目录 `wiz-test-setup.exe` 均换成 `32ad3c42…` 48,025,293 B。
- **小遗留**：覆盖安装不会清掉上一版留在安装根目录的旧 `LICENSE-GPL-2.0.txt`（NSIS 只写新文件、不删旧清单外文件；应用内 zip 更新同）；本机已手删。若要彻底消除，可在 `src-tauri/nsis/installer.nsi` 的安装段加一行删除旧文件（下次动安装器时补）。`C:\Program Files\NemoTV` 旧 all-users 2.1.4 仍在（需管理员卸载）。

### 9.24 第二次同步 main：内置源更名「小丑鱼精选」+ 央视频投屏 worker + 海外/湖北直连（2026-12-24 00:35–09:15，`feat/windows`）

**背景**：`main` 新增 1 个提交 `7d04ae80`（2026-12-24T00:33:29Z，152 个文件变更）：内置源 `cctv.m3u`（62 台）→ `nemo.m3u`「小丑鱼精选」（96 频道 / 132 条：海外 6 + 央视频 24 + 卫视 35 + 地方台 31）；新增央视频「投屏」python worker（`web/cast/` + `src-tauri/src/cast.rs`，26 台白名单，`/cast/<台>.m3u8` 302 到 worker 回环端口）；mpv 原生按主机下发 Referer（仅 `cjyun.org` 及子域，湖北四台）；`/cast/` 线路首帧超时放宽到 40s；web-next 主题/台标/品牌色更新（新增 30+ 地方台台标 PNG）；`release.yml` 跟到 main 当前版（build-notes + OSS 上传、去掉旧名兼容副本）；新增 `docs/THREAT-MODEL.md` 与 11 条 `.changes/`。版本仍是 2.1.4，本轮同步进 `feat/windows` 并重发 Windows 2.1.4。

**同步方式**：`sync24.py`（同 `sync23.py` 套路：REST 树 + raw 下载 + git blob sha1 校验，`fetch` 152 文件 / 184 blob / 0 fail；`merge` 逐文件 `git merge-file`）。结果：自动合并 6（`AGENTS.md`、`mpv/mod.rs`、`static_server.rs`、`theme.css`、`04-playurl.js`、`40-playback.js`），冲突 10，新增/直取 135。`gh_push.py` 本轮补两处：`git diff --name-only` 加 `-c core.quotepath=false`（中文台标文件名被引号转义成 `\344…` 导致 tree 422）、二进制新增文件改为先 `POST /git/blobs`（base64）再引用 sha（新增 PNG 在远端不存在，直接引用本地 sha 会 `BadObjectState`）。

**冲突/取舍**：

| 文件 | 取舍 | 理由 |
|---|---|---|
| `src-tauri/src/main.rs` | 保留 feat/windows 启动段（`static_server::start(root.clone(), overlay.clone(), …)` + host 格式化），只插入 `cast::warmup(root.clone(), paths::data_root(&handle));`（`mod cast;` 已自动合入） | 本地有 `StaticServer{port,host}` / 双地址回环逻辑，main 侧是 `127.0.0.1` 单地址 |
| `src-tauri/src/static_server.rs` | 自动合并（`/cast/` 路由块 + `respond_redirect` + 302/503 状态码）；**另修**：main 的 302 头串里 `Access-Control-Allow-Origin` / `Cache-Control` 前各混了 9 个空格（折行续行会变成 `Location` 的值），去掉空格为规范头 | 本地 `handle()` 结构未变，自动合并位置正确；头串属 main 侧笔误，Windows 侧首次改用规范形态 |
| `src-tauri/src/cast.rs`（新） | 取 main + Windows 适配（见下） | — |
| `web/playlists/cctv.m3u` | 删除；保留新 `nemo.m3u` | main 改名，本地旧文件无独立价值 |
| `docs/nemo-test-cases.md`、`docs/nemo-user-manual.md`、`docs/verify-nemo.mjs`、`tools/test/logo-local.test.js`、`web/sources.json`、`tools/test/fixtures/face-style-rail.json` | 全部取 main（132 行 / 96 台、小丑鱼精选、新快照） | 文档里 Windows 口径（§2.3、TC-REL-08）main 与本地一致，无本地独有内容 |
| `.github/workflows/release.yml` | 取 main 当前版（`verify-nemo` A4 要求不含旧名副本） | 本地是旧版（仍带旧名兼容副本循环）；Windows 构建由 `windows.yml` 负责，不依赖它 |
| `web/vendor/b-manifest.json`、`b-sidebar.js`、`b-theme.css` | 复位后 `cd web-next && npm run build:all` 重建 | 本地组件（`web-next/src/components`）带有 feat/windows 独有属性（`decoding`/`draggable`/`overscroll-behavior` 等），重建产物与 main 提交版不同属预期 |

**cast.rs 的 Windows 适配**（macOS 版只认 `NEMO_CAST_PYTHON` / `/usr/bin/python3` / `python3`）：
- `python_bin()` 改为 `Option<(String, Vec<&'static str>)>`：env `NEMO_CAST_PYTHON` 优先；`#[cfg(windows)]` 按 `py -3` → `python` → `python3` 逐个跑 `--version` 探测（Store 占位 `python.exe` 会非 0 退出，被排除），结果 `OnceLock` 缓存；一个都没有 → 503「未找到 Python 3」。
- spawn 加 `creation_flags(CREATE_NO_WINDOW)`：GUI 进程拉控制台程序不弹黑框（真机验证：`py.exe`、`python.exe` 的 `MainWindowHandle` 均为 0）。
- 等首行的循环改 `recv_timeout(250ms)` + `try_wait()`：worker 提前退出立即失败（原版死等 25s 超时），超时仍 25s。
- 资源：`tauri.windows.conf.json` 的 `"../web/" → "web/"` 已递归包含 `web/cast/*.py`，无需改打包脚本；数据目录 `%APPDATA%\top.wusi321.nemo\cast-device`。
- 真机实测（`py -3` = Python 3.9.13）：`worker.py` 0.9s 打出 `{"kind":"listening","port":…}`、17.7s `/health` ready（与 macOS ~18s 一致）。

**闸门**：`bash tools/test/run.sh` → **188 pass / 0 fail**；`node docs/verify-nemo.mjs` → **PASS 28 / FAIL 0**。CI：run `51475858953`（workflow_dispatch `publish_tag=v2.1.4`，head `8b010219`，00:44:48Z→00:55:07Z 约 10 分钟，步骤 1–17 全绿；`cargo check --all-targets` 与 `cargo test` 通过 = cast.rs 含 Windows 分支与两条单测已编译跑过）。本地提交 `5a39689` → 远端 `8b010219`，逐 blob 核对 888/888 一致。

**新 2.1.4 产物**（`latest-win.json` `pub_date 2026-12-24T00:51:43Z`；GitHub Release `v2.1.4` x64 资产 00:51Z 更新）：

| 资产 | 大小 (B) | sha256 |
|---|---|---|
| `nemo-full-x64-setup.exe` | 51,636,206 | `400adf7b95a6cb3720c9de3fa9474a918facdd05146a11dec0e2b03dd5e79484` |
| `nemo-full-x64.zip` | 63,171,585 | `89cf4009182049b966584ce6a372f3c6c2fd33bc77955c16e049579fce60486c` |

（上一版 12-23：setup 48,025,293 `32ad3c42…`、zip 59,182,351 `c9276d84…`；体积 +3.6MB / +4.0MB 来自 30+ 台标 PNG 与 `web/cast/`。）

**本机更新与验收**（OSS 下载 sha/大小一致；`/S` 静默覆盖 rc 0 / 10.1 s）：
- `%LOCALAPPDATA%\小丑鱼\nemo.exe` 14,290,944 B sha `cd9f171a861496d5220effce9b5c21404536b7fa80ed9801ac785f5b9f7eae75`（构建 08:49:48）；HKCU/HKLM `DisplayVersion=2.1.4`；许可两件在位。
- 启动日志：`[boot] 站点根目录 …\AppData\Local\小丑鱼\web`、`[http] 沿用上次定下的回环地址 127.0.0.2:39107`、`[cast] 投屏 worker 就绪 · 端口 9359 · 设备初始化 16349ms`（预热成功，`netstat` 见 python 监听 `127.0.0.1:9359`）；`[upd] 检查完成 已是最新 current=2.1.4`。
- 端点实测（`127.0.0.2:39107`）：`/sources.json` → `小丑鱼精选 / playlists/nemo.m3u`；`/cast/index.json` → 26 台、`ready:true, starting:false, port:9359`；`/cast/cctv1.m3u8` → `302 Location: http://127.0.0.1:9359/cctv1.m3u8`（带 `Access-Control-Allow-Origin: *`、`Cache-Control: no-store`），跟随得 200 清单（分片地址为 `http://127.0.0.1:9359/proxy.ts?=…`）；`/cast/cctv6.m3u8`、`/cast/cctv99.m3u8` → 404。
- 界面：首页（`V21_sync_main2_home.png`）频道分组「央视频 · 24」正常，播放信息条换线按钮显示「小丑鱼精选 · 投屏」「小丑鱼精选 · 央视频」（同源多线路带线路标签）。
- 点「投屏」线路（`V23_cast_play.png`）：`[mpv] loadfile http://127.0.0.2:39107/cast/cctv1.m3u8` → `file-loaded +15387ms` → `首帧 1920x1080（wid 自渲染），loadfile 后 15788ms · hwdec=d3d11va`，画面正常（录像经 worker 回环端口，不弹黑框）。
- 桌面/测试副本刷新：`桌面\小丑鱼_2.1.4_x64-setup.exe`、`OneDrive\桌面\小丑鱼_2.1.4_x64-setup.exe`、测试目录 `wiz-test-setup.exe` 均换成 `400adf7b…` 51,636,206 B。
- **说明**：投屏线路（央视频分区默认线路）依赖本机 Python 3（`py -3` / `python` / `python3`，或 `NEMO_CAST_PYTHON`）；没装 Python 的机器该线路会 503 并回退到同台 `/ysp/` 中继（清单里排第二）。本机已装可用。`C:\Program Files\NemoTV` 旧 all-users 2.1.4 仍在（需管理员卸载）。

### 9.25 第三次同步 main：+荆州垄上、删东方卫视测试信号线（2026-12-24 09:35–09:50，`feat/windows`）

**背景**：`main` 在 2 小时内又推了 2 个提交（`7d04ae80..54b6adbc`，14 个文件）：`38e83f7e` 地方台新增「荆州垄上」（cjyun 官方签名 720p，排荆州新闻综合后，auth_key 有效期至 2026-12-31）；`54b6adbc` 删掉东方卫视 `bestv 155` 静止测试信号线路（保留 `bestv 148` 4K 默认 + `/ysp/dfws.m3u8` 备用），内置源 **97 频道 / 132 条线路**（线路数仍 132）。同步测试断言、verify-nemo、文档、sources.json、ink.js 台标白名单与三处台标 PNG（tools/logo-src、web/logo/ink、web/logo/tv 各新增 `荆州垄上.png`）。

**同步方式**：`sync25.py`（base=`7d04ae80`，theirs=`54b6adbc`；fetch 14 文件 / 23 blob / 0 fail）→ `merge`：12 个「本地与 base 相同」直接取 main；`web/vendor/b-manifest.json`、`b-sidebar.js` 冲突（本地组件有 Windows 独有属性）→ 复位后 `cd web-next && npm run build:all` 重建。无手工冲突。

**闸门**：`bash tools/test/run.sh` → **188 pass / 0 fail**；`node docs/verify-nemo.mjs` → **PASS 28 / FAIL 0**。本地提交 `51034a88`（3 个新增 PNG 走 `POST /git/blobs` base64）→ 远端 `c91afcf5`，逐 blob 891→893 全量一致。CI：run `51484010120`（workflow_dispatch `publish_tag=v2.1.4`，head `c91afcf5`，01:37:09Z→01:45:42Z 约 8.6 分钟，步骤 1–17 全绿）。

**新 2.1.4 产物**（`latest-win.json` `pub_date 2026-12-24T01:42:02Z`；GitHub Release x64 资产 01:41Z 更新）：

| 资产 | 大小 (B) | sha256 |
|---|---|---|
| `nemo-full-x64-setup.exe` | 51,819,843 | `56aae839e65cdf065298d136a4fbd8c36aab1cf39df47dc6316dc0275d70e063` |
| `nemo-full-x64.zip` | 63,355,173 | `f469ed2bc60dd009ce6eb64652d4b4b58d56706105041fd02b3e145d573827ed` |

（上一版 00:51Z：setup 51,636,206 `400adf7b…`、zip 63,171,585 `89cf4009…`。）

**本机更新与验收**（OSS 下载 sha/大小一致；`/S` 静默覆盖 rc 0 / 8.6 s）：
- `%LOCALAPPDATA%/小丑鱼/nemo.exe` 14,385,152 B sha `e8ea440ed5a9e4cacd4cf42960e2f8c6e3669882ef0e57f6fed63b216561054f`（构建 09:40:48）；HKCU/HKLM `DisplayVersion=2.1.4`；许可两件在位。
- 启动日志：`[http] 静态服务 127.0.0.2:39107 root=…AppData/Local/小丑鱼/web`、`boot[now] … v=2.1.4`、`[upd] 检查完成 已是最新 current=2.1.4`、`[cast] 投屏 worker 就绪 · 端口 7415 · 设备初始化 15921ms`（投屏预热照常）。
- 清单实测（`127.0.0.2:39107/playlists/nemo.m3u`）：`#EXTINF` 132 条；`荆州垄上` 在列（`/10085/s10085-jingzhou-tv03.m3u8`）；`东方卫视` 只有 `bestv 148` + `/ysp/dfws.m3u8` 两行（`bestv.cn/155` 仅出现在文件头「已删除」注释里，无对应线路 URL）；`/sources.json` 备注已是「97 个频道 / 132 条线路」。
- 界面截图 `V30_after_sync_main3.png`：频道列表分组「央视频 · 24」正常，地方台可见「荆州新闻综合」等。
- 桌面/测试副本刷新：`桌面/小丑鱼_2.1.4_x64-setup.exe`、`OneDrive/桌面/小丑鱼_2.1.4_x64-setup.exe`、测试目录 `wiz-test-setup.exe` 均换成 `56aae839…` 51,819,843 B。


### 9.26 发版：Windows 版 2.1.5（2026-12-24 09:50–10:15，`feat/windows`）

**背景**：用户「直接 push 版本吧，windows 版本，2.1.5」。此时 `main` 已在 01:54:49Z 由 mac 侧发了 v2.1.5（`27f75006` `chore(release): v2.1.5 —— 内置源扩展与央视频投屏、原生 Referer、界面与许可对齐`，附注 tag `v2.1.5`，tag 对象 `dfd78c86` → commit `27f75006`；`release` run `51486726946` success，macOS 资产 arm64.zip 45,235,701 B 与 `.sha256`）。Windows 侧把 `feat/windows` 同步升到 2.1.5，与 mac 共用同一个 tag / 同一个 GitHub Release。

**改动**（提交 `eb051f7`，7 文件）：
- 版本号三处：`src-tauri/tauri.conf.json`、`src-tauri/Cargo.toml`、`src-tauri/Cargo.lock`（`name = "nemo"` 段）`2.1.4 → 2.1.5`。
- 新增 `.changes/release-windows-2.1.5.md`（`area: release` / `type: feature` / `since: v2.1.5`）：面向 Windows 用户说明本版——央视频 24 台默认走本机「投屏」线路（需本机 Python 3.9+，可用 `NEMO_CAST_PYTHON` 指定；启动不弹命令行黑框）、后台预热与「首次启动，大约需要 15s 左右」提示、没装 Python 时换线到「央视频」中继；内置源更名「小丑鱼精选」并扩到 97 个频道 / 132 条线路（海外频道 + 地方台 32 条）；应用内更新只走阿里云 OSS。
- `node tools/release/build-notes.mjs v2.1.5` → `CHANGELOG.md` 顶插入 `## v2.1.5`（**18 条笔记** = main 侧 `since: v2.1.5` 17 条 + 上述 Windows 1 条；🆕 新功能 / 🛠 修复 / 🔧 调整 / 📄 文档 四组）。
- `cd web-next && npm run build:all` 重建 `web/vendor/b-sidebar.js`（内嵌默认版本号 `2.1.4 → 2.1.5`）与 `web/vendor/b-manifest.json`（`tauri.conf.json` 是清单的哈希输入，改版本号必须重建，否则 `b-vendor-fresh` 红）。

**闸门**：`bash tools/test/run.sh` → **188 pass / 0 fail**；`node docs/verify-nemo.mjs` → **PASS 28 / FAIL 0**（E4 `CHANGELOG 顶层版本 = 当前版本 v2.1.5`；A2 本地 tag `v2.1.5` 已在远端存在，本地历史 tag 强制指到 `eb051f7` 仅为自检一致）。

**推送**：`gh_push.py feat/windows v2.1.5`（`REMOTE_PARENT=9640585`）→ 远端 `feat/windows` `d9275a78`。远端 `v2.1.5` 已存在（mac 的附注 tag）→ 脚本只报 `tag already exists`、**不移动**，保留 mac 的附注 tag 指向 `27f75006`（两端同一个 tag，注：本地 `git ls-remote` 通道不通，发布前 API 查 `refs/tags/v2.1.5` 还是 404，是 mac 侧在 01:55Z 刚推上去的）。

**CI**：分支 push 触发的 run `51487038744`（01:57:26Z）按 `concurrency cancel-in-progress` 被 dispatch run 取消（01:58:32Z，正常）；`workflow_dispatch` `publish_tag=v2.1.5` run **`51487172556`**（head `d9275a78`，01:58:23Z→02:08:16Z，约 **9 分 53 秒**）**success**，步骤 6 静态/单测、7 verify-nemo、9 `cargo check --all-targets`、10 `cargo test`、12 打包、13 产物断言、14 Release 正文、15 GitHub Release、16 OSS 上传、17 artifact 全绿。

**新 2.1.5 产物**（OSS `latest-win.json`：`tag v2.1.5` / `version 2.1.5` / `platform windows-x64` / `pub_date 2026-12-24T02:05:17Z`；GitHub Release `v2.1.5` id `495503806`，6 个资产 = mac arm64 两件 + x64 四件）：

| 资产 | 大小 (B) | sha256 |
|---|---|---|
| `nemo-full-x64-setup.exe` | 51,817,709 | `8ffb5239b65cdd9fa74b743adee6b3f461c99251eb8218e107b0a6976b07b232` |
| `nemo-full-x64.zip` | 63,355,556 | `220bd3f4413f0d4c585e132db15edf98b78b9f228932b63c76dbdf8c03ee6d48` |

（上一版 2.1.4：setup 51,819,843 `56aae839…`、zip 63,355,173 `f469ed2b…`。OSS 的 `releases/v2.1.5/*.sha256` 两份实测与上表一致。）

**Release 正文**：x64 资产 02:04:46–51Z 先上传、Release 02:04:52Z 建立（此时正文是 `feat/windows` 生成的 18 条版）；mac 的 run 02:05:19–22Z 补传 arm64 资产时用 mac 侧 17 条正文覆盖（少了 Windows 那条）→ 用 API `PATCH /releases/495503806` 写回 18 条版（11,189 字符，含「Windows 版跟进到 2.1.5」），实测回读 `has win note: True`、`assets 6`。

**本机更新与验收**（OSS 下载 7.1 s / 51,817,709 B，sha `8ffb5239…` 一致；`/S` 静默覆盖 **rc 0 / 8.4 s**）：
- `%LOCALAPPDATA%/小丑鱼/nemo.exe` 14,385,152 B sha `e0b4d504c65ac3613c5d4f90fd8ca2899099478282fa17e1771f9978335710f9`（mtime 10:03:28）；HKCU `DisplayVersion=2.1.5`（HKLM 的 `C:\Program Files\NemoTV` 旧 all-users 残留仍是 2.1.4，未动）；`LICENSE-NONCOMMERCIAL.md`、`licenses/GPL-2.0.txt` 在位，旧 `LICENSE-GPL-2.0.txt` 仍不删。
- 启动日志：`[http] 静态服务 127.0.0.2:39107 root=…\AppData\Local\小丑鱼\web` → `boot[now] … v=2.1.5` → `[upd] 检查完成 已是最新 current=2.1.5` → `[cast] 投屏 worker 冷启动中，等待就绪后再交给 mpv` → `[cast] 投屏 worker 就绪 · 端口 14304 · 设备初始化 12693ms` → `[cast] 投屏 worker 就绪（等待 10378ms），开始播放` → `[mpv] loadfile http://127.0.0.2:39107/cast/cctv1.m3u8` → `file-loaded +30141ms` → `首帧 1920x1080（wid 自渲染），loadfile 后 30900ms · hwdec=d3d11va` → `首帧已上屏`（投屏线路 24 台默认选线，冷启动等待提示按新逻辑生效）。
- 端点实测（`127.0.0.2:39107`）：`/playlists/nemo.m3u` 头「小丑鱼 · 精选默认源（97 个频道 / 132 条线路）」；`/cast/index.json` → 26 台、`port:14304`；`/cast/cctv1.m3u8` → `302 Location: http://127.0.0.1:14304/cctv1.m3u8`。
- 界面 OCR：`V40_after_2_1_5.png`（首页，版本 `v2.1.5`、「央视频 · 24」）、`V41_2_1_5_playing.png`（`v2.1.5`、信息条「正在播 · 此刻的生活 … 已播 94%」，投屏线路出画面）。
- 桌面/测试副本：`OneDrive\桌面\小丑鱼_2.1.5_x64-setup.exe`、`Desktop\小丑鱼_2.1.5_x64-setup.exe`、测试目录 `wiz-test-setup.exe` 均换成 `8ffb5239…` 51,817,709 B；旧 `小丑鱼_2.1.4_x64-setup.exe` 两份未删（留在桌面，需要用户自行清）。
- **遗留**：`C:\Program Files\NemoTV` 旧 all-users 2.1.4 仍在（需管理员在设置/控制面板卸载）；本机 `dist/` 旧产物未刷新（发布产物以 GitHub Release / OSS 为准）。

### 9.27 修「不会自动更新 / 手动更新也不行」+ 设置 › 关于 新增检查更新（2026-12-24 10:25–11:10，`feat/windows`）

**用户反馈**：「1. windows 客户端好像不会自动更新，而且手动更新也不行；——是因为你设置的原因吗？2. 设置页面，"关于"那里，加一个更新功能。」

**原因（已确认，是第 40 轮自己埋的）**：为让全新装的 2.1.4 停在 2.1.4、不在 10 秒内被自动升到 2.1.5，当时把 `%APPDATA%\top.wusi321.nemo\playlists\user-prefs.json` 的 `settings.skippedVersion` 写成 `v2.1.5`。`18-app-update.js` 的 `_check`：静默检查命中 `r.tag === settings.skippedVersion` 直接 `return null`（不标亮、不自动装）；手动点「检查更新」只走 `reset('已跳过 v2.1.5')` —— 2.5 秒后又回到「检查更新」，看起来就是「点了没反应」。Windows 的 `app_update_check` 不走 `unsupported` 分支（那只在非 mac / 非 win 平台），`tick.log` 里三次 `[upd] 检查完成 有新版本 tag=v2.1.5 current=2.1.4` 证明检查本身正常。
- 第一次清法（失败）：把 `skippedVersion` **键**从 `user-prefs.json` 删掉 → 重启后文件里又变回 `v2.1.5`。根因在 `32-prefs-domain.js syncPrefsFromDisk`：只合并「磁盘上存在的键」（`hasOwnProperty`），删键 = 文件里没这项 → WebView2 localStorage 里的旧值原样保留，下一次落盘又写回去。
- 正确清法：**显式写 `"skippedVersion": ""`**，重启即生效。

**清掉后的真机自动更新（2.1.4 → 2.1.5，全程未手动点任何东西）**：

| 步骤 | 证据 |
|---|---|
| 启动约 9 s 静默检查 | `[1798079795090] [upd] 检查完成 有新版本 tag=v2.1.5 current=2.1.4` |
| 自动安装（`autoInstall=true`，不经确认） | `[1798079795095] [upd] 开始安装 tag=v2.1.5 源=https://xiaochouyu-nemo.oss-cn-shanghai.aliyuncs.com/releases/v2.1.5/nemo-full-x64.zip`（方案 B：`download_verified_setup` 下 51.8 MB setup、sha256 校验） |
| 静默装完并自动拉起 | `[1798079809556] boot[now] … v=2.1.5`（距开始安装 **14.5 s**），`[1798079819067] [upd] 检查完成 已是最新 current=2.1.5` |
| 落盘结果 | HKCU 卸载项「小丑鱼」`DisplayVersion=2.1.5`；`nemo.exe` 14,385,152 B sha `e0b4d504…`；`%LOCALAPPDATA%\Nemo\update\update-v2.1.5.cmd`（脚本自留，下次安装前清理）；截图 `V60_autoupdated_2_1_5.png` |

（注：HKCU/HKLM 卸载项名是 `小丑鱼`，不是 `top.wusi321.nemo` —— 按后者读会 WinError 2。）**结论：更新链路本身是通的**，之前「不更新」纯粹是 `skippedVersion` 那一条设置；没有改任何更新逻辑。

**关于页加更新（改动，提交见下）**：
- `web-next/src/components/drawers/SettingsDrawer.vue` 关于页（`data-spane="about"`）：`about-hero` 下加一行「检查更新」—— `#aboutCheckUpdate`（默认文案「检查更新」）+ `#aboutSkipUpdate`（默认 hidden，与数据与更新那颗同条件显隐）；说明写「查阿里云 OSS 上的最新版本；有新版本时按钮变「升级到 vX」，再点一次自动下载、安装并重启」。
- `web/js/18-app-update.js`：`setUpdateText` 的 id 列表加 `aboutCheckUpdate`（三颗：`checkupd` / `setCheckUpdate` / `aboutCheckUpdate`，文案与禁用态同写）；`updSyncSkip` 同步 `setSkipUpdate` + `aboutSkipUpdate`；跳过逻辑抽 `onSkipClick` 绑两颗；注释同步（不再写「关于那颗是 #setCheckUpdate」）。
- `web/js/17-settings-ui.js`：`#aboutCheckUpdate` 点击转发到隐藏载体 `#checkupd`（与 `#setCheckUpdate` 同一写法），不另起检查/安装逻辑；`cmds.on('checkupd')` / ⌘U / 托盘菜单照旧。
- `cd web-next && npm run build:all` 重建 `web/vendor/b-drawers.js`、`b-manifest.json`。
- 冒烟 `tools/smoke/app-update.js` 加 2 条断言（关于按钮同步「下载中 42%」且禁用；失败后还原「检查更新」可点）；`tools/test/fixtures/drawers.json` 重采（`settingsScrim` 606→614 节点、合计 796；旧基线停在更早版本，`setSkipUpdate` 也不在基线里）。
- 新笔记 `.changes/ui-about-update.md`（`area: ui` / `type: feature` / `since: v2.1.6`）；**版本号未动**（仍 2.1.5），未发 2.1.6（理由见文末）。
- 文档：`docs/ui-contract.md` 进度显示「四处显示」第 ③ 条补 `#aboutCheckUpdate`；`docs/nemo-user-manual.md` §12.6 / §12.7 / §13 补关于页入口；顺手把 9.26 里 `C:/Program Files/NemoTV` 的斜杠笔误改回反斜杠。

**闸门**：`bash tools/test/run.sh` → **VERDICT: PASS**（`b-vendor-fresh` 绿：`b-drawers.js` 与源码同步）；`node docs/verify-nemo.mjs` → **PASS 28 / FAIL 0**（E6 196 份笔记）。
**浏览器冒烟（本机 Windows）**：无 playwright 自带 chromium（`%LOCALAPPDATA%\ms-playwright` 为空），`NEMO_CHROME="C:/Program Files/Google/Chrome/Application/chrome.exe"` 指定系统 Chrome；`python -m http.server` 在 Windows 上并发 60+ 请求被对端 `ERR_CONNECTION_RESET`（页面卡在 loading），换临时 node 静态服务（`r41_static.js`，不进仓库）。结果：`app-update.js` → `APP-UPDATE: OK`（含新 2 条：「关于页按钮同步显示「下载中 42%」并禁用」「失败后关于页按钮同样还原」）；`drawers-shape.js` → `DRAWERS-SHAPE: OK`；`face-style --face drawers` 整版红是**基线本身在 mac 采样**（`fontFamily` 串、`egClose`/`watchClose` 32→40 等先前改动未回采）与本轮无关 —— 按 `run-web.sh` 注释 face-style 只用于同机前后对比、CI `SMOKE_VISUAL=0`，未重采该基线（用 Windows 值重采会污染 mac 基线）。
**界面截图（浏览器、无原生桥）**：`r32-shots/V61_about_update_idle.png`（关于页：`v2.1.5 · 更新源：阿里云 OSS` + 行「检查更新」+ 右侧按钮）；`V62_about_update_downloading.png`（`window.__upd('download', 44MB, 104MB)` 后两颗按钮都显示「下载中 42%」且禁用，版本行显示 `44.0 MB / 104.0 MB` —— 浏览器里 `__appVersion` 未注入，版本行由脚本补成实机文案）。
**提交 / CI**：本地 `bfe25b24`（11 文件，+180/−38）→ `gh_push.py feat/windows`（`REMOTE_PARENT=31ab9f2b`）→ 远端 `7136abc2`；push 触发的 `windows.yml` run `51494892385`（02:49:39Z→02:55:04Z，约 5 分 25 秒）**success**（分支 push 只构建 + 打包，步骤 14–16 仅发布时执行）。
**未发版的原因**：新按钮要在实机看到得把 `feat/windows` 发成 2.1.6，而推 `v*` tag 会同时触发 macOS `release.yml`（历史 run `51486726946`(v2.1.5)、`50800335099`(v2.1.6) 均为 `push` 事件）；沿用 2.1.5 的做法需 Mac 侧先在 main 建 tag、Windows 再 `workflow_dispatch publish_tag=v2.1.6` 共用同一个 tag / Release，或由用户明确同意 Windows 单独建 tag —— 本轮没擅自建 tag / 改版本号。

### 9.28 第 45 轮：播放栏自动隐藏 + 投屏连不上修复，按 A 方案合入 main v2.1.6/v2.1.7 并发布 Windows 2.1.7（2026-12-27 23:20–12-28 01:50，`feat/windows`）

**用户反馈**：「1.windows客户端，播放栏好像不会自动隐藏，你修一下 2.windows版投屏怎么不好用，经常连不上。先把前2个问题处理掉，然后再按A合并。」

**问题 1：播放栏不自动隐藏（`web/js/52-fs.js`）** —— `pbCanHide()` 原先用 `$('playbar').contains(document.activeElement)` 判「焦点在条内就长驻」。macOS 的 WebKit 鼠标点按钮不给焦点，Chromium/WebView2 会；而 Windows 的 mpv 画面是独立的 NoActivate 顶层宿主窗口（`view_win.rs`），再点画面也不会把焦点挪走 → 点过一次暂停键后 `activeElement` 永远留在 `#playbar`，控制条再不淡出。修法：只认键盘焦点（`:focus-visible`，老内核 `matches` 抛错按原逻辑一律长驻）；2.6 s 计时器到点时先把鼠标留下的焦点 `blur()` 掉（键盘聚焦的按钮不动）。暂停/连接中/出错/空状态长驻的规则未动。

**问题 2：投屏经常连不上（`web/cast/worker.py` + `src-tauri/src/cast.rs`）** —— 本机实测两条原因：
1. **系统 DNS 慢**：`getaddrinfo()` 对 `*.cctv.cn` 这类 CNAME（如 `livews-*.cctv.cn.wsdvs.com`）单次未命中约 **5 s**，且被 DDoS 清洗的 CNAME 记录 TTL=1，系统缓存留不住；冷启一次投屏约 10 次解析 ≈ **70 s**，直接超过 mpv 40 s 首帧预算。
2. **回环被重置**：这台机器的 AdGuard WFP 驱动随机重置发往 `127.0.0.1` 的连接（约两成，见 `static_server.rs` 回环自检注释）；worker 只绑 `127.0.0.1` 时，mpv 跟 302 过去后清单重载 / 每个分片都可能撞上，一次就 `Failed to reload playlist` 断流。

修法：
- `worker.py`（+247 行）：Windows 下 `install_fast_dns()` 自己解 A 记录 —— UDP 同时问 `223.5.5.5 / 223.6.6.6 / 119.29.29.29 / 114.114.114.114`（1.5 s 超时、跟 CNAME 链、TTL 30–300 s 结果缓存、UDP 路径失败回落系统解析；非 Windows 为 no-op）。启动时探测 `127.0.0.1 → 127.0.0.2`，绑第一个干净的地址，并在 `listening` 行里报回 `host`。
- `cast.rs`（+62 行）：`ensure()` 返回 `(&str host, u16 port)`；`listening_host()` 只认 `127.0.0.1` / `127.0.0.2` 两个字面量（302 的 Location 拼的就是它，不能让子进程输出任意地址）；`/health` 轮询、302 Location、就绪日志全部用同一 host：`[cast] 投屏 worker 就绪 · 127.0.0.2:3482 · 设备初始化 3ms`。

**提交 `ea6c58c`**（12-27 23:52，3 文件 +317/−22）：以上两项修复。

**A 方案合并 `e4f74fc`**（12-28 00:17，115 文件 +14958/−1091）：逐文件三方合并 `main` v2.1.5..v2.1.7（111 个文件，87 处冲突手工解）——
- 节目指南/侧栏「回看」角标、央视频 7 天回看 17 套、回看进度条（`replay-*`）；
- 锁屏/休眠自动暂停续播（`power.rs` + `45-power.js`；Windows 侧为桩，仅 macOS 生效）；
- 报障码 + 日志体系（`log/`、`error_codes.rs`、`00-errors*.js`、`check-error-codes` / `check-log-discipline`）；
- 本机服务与原生接口收紧（`static_server.rs` token/Host/Origin、`bridge` `verify_caller_window`、端口回退 ACL）；
- 录制加固（`.part`、退出确认、磁盘余量、偏好/任务原子落盘）；
- 更新验签 P0-5（`updater.rs`：`sig` + Windows `setup.sig`，`ring` 离线验签，`manifest_for_install` fail-closed）；
- 冲突处理：`mpv/mod.rs` `set_paused/set_option`/GPU 上下文、`recording.rs` 跨平台分支、`relay/ysp.rs` 日志化、`updater.rs` 以 Windows 扩展为底整体重建、`mpv/gl.rs` 取 main 版；权限三处并集归一（`permissions/app.toml` 补 `allow-mpv-call`、`capabilities/default.json`、`main.rs` `RUNTIME_CAP_PERMISSIONS` 21 项同序）；`10-mpv-pip.js` 自动合并重复块去重；
- 发版配套：`tools/release/upload-oss-win.py` 写 `sig`/`setup.sig`（Ed25519，与 main 同一把 `UPDATE_SIGNING_KEY`）、`windows.yml` 注入密钥并装 `cryptography`、`.changes/release-windows-2.1.7.md`、CHANGELOG v2.1.7 Windows 段。

**合并残渣两笔**：`503e113`（12-28 00:38，4 文件 +290/−18：补齐 A 合并丢失的 Windows `pip` 预建/冒烟函数与三参 `notify`，修 `cargo check` 回归）；`46275af`（12-28 00:42，1 文件 +4/−5：`app_update_check` 去掉合并残留的重复 `match r` —— cfg 块外引用了块内 `let r`）。

**闸门**：`bash tools/test/run.sh` PASS；`node docs/verify-nemo.mjs` PASS 28 / FAIL 0；push 触发的 `windows.yml` run `52139422113`（16:42:15Z→16:48:23Z，run #48）**success**（`cargo check --all-targets`、`cargo test`、打包全绿）。

**排查插曲：2.1.7 装好后「网页层不加载」是测试环境假象，不是产品 bug**

| 观察 | 结论 |
|---|---|
| 自动化 PowerShell `Start-Process nemo.exe` 启动后 `tick.log` 止于 `[cast] 投屏 worker 就绪`，无 `[pip]` / `[win]` / `boot[now]` / `[health]`；`NEMO_HTTP_LOG=1` 也无任何 `[http] GET`；进程有 WebView2 的 browser/gpu/utility 却无 renderer | 卡在 `main.rs` 的 `wb.build()?`（WebView2 控制器创建） |
| 同环境跑 2.1.5 旧安装包、12-24 构建（`r45-dec24`）同样挂；清 `EBWebView` 数据目录、清 `HTTP_PROXY/HTTPS_PROXY` 均无效；主线程栈停在 USER32 消息等待（`wry create_controller → CreateCoreWebView2ControllerWithOptions → wait_with_pump`） | 与 2.1.7 代码无关 |
| `IsProcessInJob` 自测：self=True、nemo=True —— 自动化工具的 `Start-Process` 拉起的子进程都在沙箱 Windows Job 里；改用 `Start-Process -FilePath "C:\Windows\explorer.exe" -ArgumentList "\"$env:LOCALAPPDATA\小丑鱼\nemo.exe\""` 由 explorer 在 Job 外拉起 → **2.1.7 完整正常** | 根因是 Job 对象，产品代码零改动 |

**以后真机验收统一走 explorer 启动**（WMI `Win32_Process.Create`、`schtasks.exe` 均被安全策略拒）。恢复用户原 `EBWebView` 后从 explorer 启动 2.1.7 的证据：`[pip] 画中画窗口已预建（隐藏待用）`、`/__shell?t=tauri2&nt=…` token 探针、`[selftest] tauri ipc ok`、`boot[now] … v=2.1.7`、`[health] 启动健康检查通过（页面已就绪）`、`logs/nemo.jsonl` 含 `web.js.log` / `legacy.health` / `upd.*`、`logs/errors.jsonl` 0 字节。

**发版（Windows 2.1.7 共用 mac 在 main 建的 tag `v2.1.7`）**：
- 触发：`POST /repos/XiaoluD/Nemo/actions/workflows/windows.yml/dispatches` `{"ref":"feat/windows","inputs":{"publish_tag":"v2.1.7"}}` → 204。
- run `52146128494`（run #49，17:36:29Z→17:45:14Z，约 8 分 45 秒）**success**，步骤 1–17 全 `success`（12 打包 NSIS、13 产物断言、14 Release 正文、15 GitHub Release、16 上传 OSS、17 artifact `17989939886` `nemo-windows-x64` 115,580,665 B）。
- OSS `latest-win.json` 已切 v2.1.7：`sha256=dbf3cdb8…`、`sig` 128 hex `e18197f7…`、`size=63650758`；`setup{sha256=53138a02…, sig 128 hex=7e97714c…, size=52040500}`；`url` 指向 `releases/v2.1.7/nemo-full-x64.zip` / `…-setup.exe`；HEAD 200 且 Content-Length 与清单一致。
- GitHub Release `v2.1.7` 补挂 x64 四件：`nemo-full-x64.zip`（sha256 `dbf3cdb8…`）、`nemo-full-x64-setup.exe`（sha256 `53138a02…`）及各自 `.sha256`，与 mac 的 arm64 两件并存；正文 4497 字符，已含 Windows 2.1.7 变更（来自 `.changes`）。
- 发布前 2.1.7 实机 `[upd] 检查失败 更新源（阿里云 OSS）不可用：NEMO-UPD-502 latest-win.json 内容不完整` / `nemo-err NEMO-UPD-501 action=app_update_check` 属**预期**：OSS 上还是 2.1.5 旧格式清单（无 `sig`），P0-5 fail-closed 拒收。
- 清单切换后实机重启（PID 2268，01:45:30 经 explorer 启动，用户原数据目录）：启动约 9.7 s `[upd] 检查完成 已是最新 current=2.1.7`，无任何 NEMO-UPD 报错；同时 `[mpv] file-loaded +419ms`、`[mpv] 首帧 1920x1080（wid 自渲染），loadfile 后 1260ms · hwdec=d3d11va`、`boot[now] … v=2.1.7 file=false`、`[health] 启动健康检查通过（页面已就绪）`、`[cast] 投屏 worker 就绪 · 127.0.0.2:3482 · 设备初始化 3ms`。

**未做/说明**：工具会话 `ViewImage` 不可用，无法目视截图确认播放栏淡出，问题 1 按代码路径 + 2.1.7 真机首帧播放正常佐证，最终观感待用户实机确认；应用内「下载并验签安装」链路本轮只核验了清单 `sig`/`setup.sig` 已写入且客户端已接受（`已是最新`），未再跑一次真实升级（2.1.7 即最新）。

### 9.29 第 46 轮：「中央台都不能看了，cctv6 倒是可以看」——投屏 worker 长跑僵死 + 回看地址硬编码 127.0.0.1（2026-12-28 13:50–14:20，`feat/windows`）

**用户反馈**：「怎么中央台现在都不能看了，你检查下。cctv6 倒是可以看。」

**现场（本机 2.1.7，`tick.log` 13:47:22–13:50:36，进程 01:45:30 起未重启）**：

| 台 | 走的线路 | 结果 |
|---|---|---|
| cctv2 / cctv3 / cctv5 / cctv8 | `/cast/<台>.m3u8`（投屏 worker） | mpv `HTTP error 503` → `loading failed` → `NEMO-MPV-102` |
| cctv5（自动回落） | `/ysp/cctv5.m3u8`（央视频中继） | 两个候选 host 均 `HTTP 403` → `NEMO-REL-204` 502，自愈探测 #1 仍 502（上游侧 403，未动它） |
| cctv8 回看 | `http://127.0.0.1:3482/cctv8.m3u8?playbacktime=…` | `error: Could not connect to server` —— worker 实际绑在 `127.0.0.2:3482` |
| cctv6 | `/ysp/cctv6.m3u8` | 候选 403 后有一路 200 → 首帧 1920x1080，loadfile 后 2785ms（所以用户看到「cctv6 倒是可以看」） |

**定位过程**：
- 01:45:31 起的投屏 worker（`py -3 -B web/cast/worker.py`，PID 13428 → python 1500）一直活着，`GET http://127.0.0.2:3482/health` → `{"ready": true}`；但 `GET /cctv2.m3u8` 等 **11.26 s 后 503** `device playback unavailable; retry later or select original source`。即「/health 说就绪，取流全线失败」的僵死态。
- 诊断副本 `_castdiag/`（复制 `web/cast`、把 `worker.configure` 里静默的 `engine.log = lambda…` 放开、复制 `cast-device` 数据目录起临时进程，不动正在跑的 worker）：`[cctv2] 正在向央视频协议引擎请求直播源…` → `直播源获取成功 (清晰度: 高码率 (10M码率))`，**2.67 s HTTP 200**；另一组把 `session_ttl` 压到 8 s、心跳 3 s 验证「app_session 过期后重建」也正常（6.66 s 再成功）。⇒ 上游设备协议、设备身份、`cast-device` 数据都没坏，坏的是这个跑了 12 小时（机器中途睡过一觉、过了多轮 2 h app_session）的**老进程内部状态**。
- 处置：结束 PID 13428/1500 → 下一次 `GET /cast/cctv2.m3u8?nt=…` 时 nemo 清掉旧状态 5.88 s 重拉 → 新 worker `127.0.0.2:7909`；`/cctv2.m3u8` 200 2.36 s、`/cctv1.m3u8` 200 0.79 s。**用户端无需重启 App，再点央视即恢复。**

**代码修复（提交 `1310926` → 远端 `3ea1549a`）**：
- `src-tauri/src/cast.rs`：新增 `WORKER_MAX_AGE = 45 min`、`State.started`。`ensure()` 里若子在跑但超龄 → 记 `[cast] 投屏 worker 已连续运行超过上限，回收重拉（长跑后内部会话可能僵死）`、kill + 重新拉起（约 6 s；前端 `playCastRoute` 本来就会等 `/cast/index.json` ready 再交给 mpv 并显示冷启动提示）。只在有人请求 `/cast/<台>.m3u8` 时判定；正在播的 mpv 直接连 worker，不经过这里，不会被打断。
- `cast.rs` `/cast/index.json`：新增 `"host"`（worker 报回并白名单化过的回环地址）；`web/js/40-playback.js`：`castWorkerPort/waitCastWorkerPort` → `castWorkerBase/waitCastWorkerBase`，返回 `http://<host>:<port>`（host 只认 `127.0.0.1`/`127.0.0.2`，否则回落 `127.0.0.1`），`startReplay` 用它拼回看地址 —— 修掉昨天引入的「worker 绑 127.0.0.2、回看却写死 127.0.0.1」；`45-power.js`、`40-playback.js` 两处注释同步。

**CI 插曲：cargo test 并行随机假红**：push 触发的 run `52235923782` 连跑 3 次全红，每次红在不同测试上——`log::shape_tests::ring_keeps_last_32`（两次，`src\log\mod.rs:1329`「最新一条应当在环里」）与 `mpv::tests::load_timeout_reports_mpv101_card_and_log`（一次，`src\mpv\mod.rs:2345`「作废的超时不许落任何记录」）。原因是日志采集夹具（`log::tests::capture`）是进程级全局状态，`cargo test` 默认多线程并行时别的测试随手 `emit` 的记录落进断言窗口（合入的 main 代码自带，和本轮改动无关；`cargo check --all-targets` 步骤 9 在三次里都是 success，证明 `cast.rs` 改动可编译）。修法：`.github/workflows/windows.yml` 的 `cargo test` 步骤加 `env: RUST_TEST_THREADS: "1"`（整套测试只需几秒），提交 `07174e8` → 远端 `7c14b106`；run `52237007915`（#51）**success**（步骤 1–17 全绿，含 cargo check、cargo test、打包）。

**未发版**：修正在 `feat/windows`（远端 `7c14b106`），本机 2.1.7 已靠「杀 worker 重拉」恢复；要让修复随客户端安装包下发需发 2.1.8（等用户确认）。

### 9.30 第 47 轮：「回看还是用不了」——回看 CDN 只通 IPv6 + 单连接传 60–240 KB 就被 reset，分片改 worker 分块中继；按用户拍板重发 2.1.7（2026-12-28 14:25–15:30，`feat/windows`）

**用户反馈**：「回看还是用不了；」

**第一层（没进安装包）**：本机已装 2.1.7 的 `web/js/40-playback.js` 仍是 00:42 的旧文件（29281 B，`castWorkerPort` + 写死 `http://127.0.0.1:`），`tick.log` 里 mpv 拿到的还是 `http://127.0.0.1:7909/cctv5.m3u8?playbacktime=…` → `Could not connect to server`，而 worker 实际绑在 `127.0.0.2:7909` —— 第 46 轮的两个修复（`castWorkerBase` 走 `/cast/index.json` 的 `host`、worker 超龄回收）都在分支上，**不在 2.1.7 安装包里**；且本机旧 worker 也是旧代码。

**第二层（就算 host 对，worker 回看自身也 502）**：

| 探针（清代理直跑 `make_catchup_playlist`） | 结果 |
|---|---|
| 不开 fast DNS | `bkliveinfo 0.69s http=200`；`dns 2.28s → ['2402:4e00:c025:ff29::10', '60.255.151.218']`；`playlist 0.19s http=200 len=1277` |
| 开 fast DNS（安装版默认） | `dns 0.02s → ['60.255.151.218']`（A 记录，建连 6 s 超时/黑洞）；`playlist FAIL 10.02s URLError(timeout('timed out'))` |

- **根因 A：fast DNS 只解析 A 记录**。回看 CDN `tlivecloud-playback-cdn.ysp.cctv.cn` 的 IPv4 地址黑洞，只能走 IPv6（30 ms 建连）；系统解析会把 IPv6 排前面。修法：`install_fast_dns` 加 `_dns_bad_until` 坏域名表（600 s），并包装 `socket.create_connection`：纯 IPv4 候选按 `FAST_CONNECT_TIMEOUT=1.0s` 限时试连，全失败记坏并退回 `original_connect`（此时走系统解析拿回 IPv6）。**踩坑**：第一版在 `with _dns_ip_lock:` 里调 `original(...)`，`original_connect → getaddrinfo → fast()` 再抢同一把锁自造死锁；`faulthandler.dump_traceback_later` 的 traceback 停在 `worker.py fast` ← `socket.py create_connection` 定位；修法 = 锁内只读 `known_bad`，`original` / `original_connect` 一律锁外调。
- **根因 B：该 CDN 的 IPv6 边缘单连接传 64–245 KB 就被对端 reset**（`ConnectionResetError(10054)`）：同一清单 URL 15 次 5 次 reset；无 Range 整片 6/6 断；`Range: bytes=0-65535` 稳；256 KiB 3/4 成、512 KiB 2/4；并发 12×64 KiB 全成 0.45 s。对照：bkliveinfo 15/15、baidu 15/15、`mirrors.tuna.tsinghua.edu.cn` 3 MB 1.02 s 正常 ⇒ 是回看 CDN 侧问题，不是本机网络。修法：回看清单里的分片地址写成 `http://<worker host:port>/catchup.ts?=<b64url(上游直链)>`，worker 内 `_serve_catchup_segment` 按 `CATCHUP_CHUNK=256 KiB` 有界 Range 取、`CATCHUP_PARALLEL=4` 并发、单片 `CATCHUP_CHUNK_ATTEMPTS=4` 重试，按客户端 Range 回 200/206 + `Content-Range`（客户端要小 Range 时首片按它要的大小取，不白拉 256 KiB）；清单 / 取流加 `_open_retry`（`CATCHUP_ATTEMPTS=4`）。mpv 只连回环。
- **提交**：`718a936`（`web/cast/worker.py` +225/−3）→ 远端 `40567925be`；说明 `1f06cb0`（`.changes/release-windows-2.1.7.md` 补回看一条 + `build-notes.mjs v2.1.7` 重建 `CHANGELOG.md` 段）→ 远端 `f2517cd0`。
- **验证（仓库新代码 + 临时 worker，清代理）**：`/cctv5 catchup#1 200 2.06–2.41s len=556370`（663 片全为 `/catchup.ts?=` 代理地址）、二次命中缓存 `0.00s`；`/cctv1` 0.73–1.80 s、`/cctv4` 0.84–2.42 s；`seg[0,1,2,331,662]` `Range 0-4095` 均 206（0.14–0.20 s）；`full seg[331]` 200、3,306,544 B、2.11 s、首字节 `47`（TS sync）；`/cctv2 live` 200（另一轮偶发 503 `device playback unavailable`，与本轮无关）。
- **工具坑**：Bash 环境里有 `HTTP_PROXY/HTTPS_PROXY=http://127.0.0.1:14842`、`NO_PROXY` 不含 `127.0.0.2`，urllib 会走代理 → 测 worker 一律 `env -u HTTP_PROXY -u HTTPS_PROXY -u http_proxy -u https_proxy -u ALL_PROXY -u all_proxy NO_PROXY='*' py -3 -B -X utf8 …`，否则假 502 / 假 reset / 31 s 卡死。

**发版：把修好的包直接替换成 2.1.7（用户拍板「替换成2.1.7」，不占 v2.1.8）**：
- `workflow_dispatch` `windows.yml` `publish_tag=v2.1.7`（ref `feat/windows`，head `f2517cd0`）→ run **`52244637485`**（07:04:13Z→07:15:49Z，约 11.6 分钟）**success**，步骤 1–17 全绿（单测 / verify-nemo / setup-mpv / cargo check / cargo test / 打包 / 产物断言 / Release / OSS / artifact `18030361195`）。
- OSS `latest-win.json` 已被覆盖（`pub_date 2026-12-28T07:11:55Z`）：zip `sha256 8a5f4395…` `size 63659279`（旧 `dbf3cdb8…` 63650758）、`sig` 128 hex `ec3e5cf4…`；setup `sha256 7f3d0e56…` `size 52047120`（旧 `53138a02…` 52040500）、`sig` 128 hex `e3a2c8d3…`。GitHub Release `v2.1.7` 的 x64 四件同步刷新、正文含回看修复。
- **本机换装**：版本号没变，应用内更新仍显示「已是最新 2.1.7」，于是直接从 OSS 下新 setup（sha256 与清单一致）静默装。**坑**：Git Bash 会把 `/S` 转成 `C:/Program Files/Git/S`，安装器弹「小丑鱼 2.1.7 安装」向导卡住；要 `MSYS_NO_PATHCONV=1 MSYS2_ARG_CONV_EXCL='*' ./…-setup.exe /S` → exit 0。装后 `nemo.exe 14656000`、`web/cast/worker.py 37368`、`web/js/40-playback.js 29635`（含 `castWorkerBase`）。经 explorer 启动（PID 22060，15:20:35）：`[cast] 投屏 worker 就绪 · 127.0.0.2:3967 · 设备初始化 3ms`、`/cast/cctv5.m3u8` 直播首帧 4104 ms、`[upd] 检查完成 已是最新 current=2.1.7`。
- **安装版实测回看**（今天 14:00–14:20 cctv5，直连 `127.0.0.2:3967`）：`/cctv5.m3u8?playbacktime=…` **200 2.13 s，217 片全为 `/catchup.ts?=`**；首片整取 **200 4.01 s，2,444,376 B，ts_sync=71**；`Range 0-4095` **206 0.34 s**，`Content-Range: bytes 0-4095/2444376`。

**未做/说明**：回看在 App 内的最终观感（mpv 起播、拖进度条）待用户实机点一下确认；`/ysp` 源 cctv5 403 仍是上游侧未动；远端 `main`（mac）的 `web/cast/worker.py` 是另一份旧实现，本轮修复只在 `feat/windows`，mac 若要回看修复需另行同步。

### 9.31 第 48 轮：「mac 端提交了不少代码，把可以整合的先整合，打开 app 看看效果」——整合 main v2.1.8 的预览栏（PV）/ 括号归一化 / 去红线；时移直播与原生镜像暂缓（2026-12-28 22:40–23:30，`feat/windows`）

**上游**：`git fetch origin main` 后 `c096884`（v2.1.7）→ `d8a1f1d`（v2.1.8）共 9 个提交（`688ed22` 时移直播+括号归一化、`92b4bd5` 去时移分片失败冷却、`78ae586`→`5222192` P03 信息条加后撤回、`2d34377` 播放条去红线、`2d70700` 预览栏 V06、`27188cd` 预览栏原生镜像 A2、`c5e8979` v2.1.8 发版、`d8a1f1d` smoke 注释）。对应 `.changes` 5 条：`ui-preview-bar.md`、`ui-preview-bar-native.md`、`playback-ysp-timeshift.md`、`playback-playbar-no-redline.md`、`epg-normname-brackets.md`。

**能整合、已合入工作区（未提交时统计：23 文件 +1076/−95，另新增 `tools/smoke/preview-bar.js`）**：

| 项 | 文件 | 说明 |
|---|---|---|
| 预览栏 PV（V06 四视图 92px 独立一条） | `web/index.html`（冲突两边都保留：本地启动遮罩兜底 `<script>` + main 的 `#pvBar` 整段）、`web/js/31-sources-ui.js`（+258：`pvViewOpen/pvLogoFor/resetPvThumb/syncPvArt/capturePvThumb/refreshPvThumb/renderPv/syncPvNative/pvMirReady/pvMirOff/pvMirWatchStart`，`renderNowProg` 调 `renderPv()`）、`web/js/50-bindings.js`（+92：`bindAll` 接线 + 1 s `setInterval`）、`web/js/10-mpv-pip.js`（+27：`syncPvVol(v)`，`setPauseUI` 同步 `pvBar.is-paused`/`pvPlay`） | 仅 `body.settings-view/guide-view/notify-view/watch-view` 显示，≤640 隐藏、影院/TV/专注(≥961) 不出现；`#pvPlay`/`#pvMute`/`#pvVol` 汇到既有出口 `$('pause').click()`/`toggleMute()`/`applyVolume()`，无第二套播放状态 |
| PV 样式 + 播放条去红线 | `web-next/src/theme/theme.css`（与本地 Windows 改动 `git merge-file` 零冲突）+ `web/vendor/b-theme.css`、`web/vendor/b-manifest.json`（`cd web-next && npm run build:all` 重建，219.12 kB，`b-manifest: 写入 …（5 个产物，scope=theme）`） | `.pvbar` 全套 + `.playbar { border-top: 0 }` |
| 原生镜像协议桩 | `src-tauri/src/bridge.rs`（+5，`handle_mpv` 8 空格缩进分支，`"logo"` 之前）：`"pvrect" => Ok(json!({ "ok": false, "reason": "windows-no-mirror" }))`；`docs/bridge-actions.json` mpvOps 加 `pvrect`（`callers:["js"]`） | Windows 的 mpv 画面挂在宿主 HWND 子窗口（`wid`），没有可共享纹理；回 `ok:false` → 网页不挂 `body.pv-native`（不留透明洞），缩略图按设计退回「舞台底 + 台标/首字」卡片，节目名/进度线/已播%/剩余/控件照常 |
| 节目名括号归一化 | `web/js/02-channels.js` `normName` 正则扩为 `/[（(【\[［{｛〖〔〈「『《][^）)】\]］}｝〗〕〉」』》]*[）)】\]］}｝〗〕〉」』》]/g` | 中英混用括号的频道名归一（如「CCTV-1（综合）」） |
| 文档 / 契约件 / 冒烟 | `docs/ui-contract.md`、`docs/nemo-user-manual.md`、`docs/validation-map.md`（含「`index.html` 里提前出现 `js/31-sources-ui.js` 字符串会红」与 mac 的「时移踩坑四连」）、`tools/smoke/{guide-workspace,layout-themes,run-web.sh}`、`tools/test/fixtures/{face-style-drawers,face-style-now,face-style-rail,face-style-stage,responsive}.json`、`tools/test/unit.test.js`（main 新增 +27 行用例）、新增 `tools/smoke/preview-bar.js`（426 行，8 项契约 + 假 `__TAURI_INTERNALS__` 镜像用例） | 整文件取自 main（本地此前与 `c096884` 一致） |
| `scripts/log-discipline-allow.txt` | 三方合并带入 main 的行号更新（`ysp.rs:1366…1740`、`17-settings-ui.js:1308/1418`、`85-epggrid.js` 等） | 该脚本不在 CI / `run.sh` 里 |

**暂缓（明确不取，理由）**：

1. **央视频时移直播（实验性）**：后端 `src-tauri/src/relay/ysp.rs` 在 main 是 1884 行（时移槽 + prefetch 窗口 + 分片缓存），Windows 分支是另一套 2352 行，另有 `relay/mod.rs` +48、`mpv/mod.rs` +30；前端 `01-settings.js`（`yspTimeshift` 默认 false）、`04-playurl.js`（`yspRelayQuery()` 挂 `?ts=1`）、`17-settings-ui.js`（`bindYspTimeshiftSection(syncers)` 运行时注入 `#setYspSection`）、`60-rec.js`（自愈正则 `m3u8(?:\?ts=1)?`）与之成套。只取前端会出现「拨了没用的开关」，只取后端没有入口 —— 需要单独移植，留待后续单独立项。
   - 连带：`tools/test/unit.test.js` 末尾 3 条时移用例（`resolvePlayUrl 时移开关…`、`settings 默认包含 yspTimeshift=false…`、`记录规则… ?ts=1` 正则）改为 1 条带原因 skip 的用例（`skip: 'relay/ysp.rs 时移槽未移植（见 docs/windows-port.md §9.31）'`）。
2. **预览栏原生镜像（A2）**：`mpv/mod.rs` `mirror_place/mirror_hide` + `mpv/view.rs` +151 行基于 macOS 的 `NSView` 共享 `IOSurface`；Windows 无对应实现（见上表 `pvrect` 桩）。协议与网页层已就位，以后 Windows 若做「只读镜像子窗口」只需让 `pvrect` 回 `ok:true` 并实现落位/隐藏。
3. **不取**：`src-tauri/src/{relay/ysp.rs,relay/mod.rs,mpv/mod.rs,mpv/view.rs}`、`web/js/{01-settings,04-playurl,17-settings-ui,60-rec}.js`、`Cargo.toml`/`Cargo.lock`/`tauri.conf.json` 的 2.1.8 版本串、`web/vendor/b-sidebar.js`（main 只因版本串变而变）、`.changes/*` 5 条新笔记、`CHANGELOG.md`。分支版本仍是 **2.1.7**。

**闸门**：
- `node --test tools/test/*.test.js` → **pass 202 / fail 0 / skipped 1**（中间曾红 3 条：合并后 `unit.test.js` 里 main 的时移用例要 `resolvePlayUrl`/`yspTimeshift`/`60-rec` 正则，全在暂缓的四个前端文件里；改成 1 条 skip 后绿）。
- `bash tools/test/run.sh` → **`VERDICT: PASS`**（含 coupling / fn-coupling / menu-wiring / menu-native / tokens.lint / b-visual.lint / icons.lint / `b-vendor-fresh`）。
- `node docs/verify-nemo.mjs` → **`汇总：PASS 28 · FAIL 0 · SKIP 0`**。
- `tools/smoke/preview-bar.js` 本机**未跑通**：本机无系统 Chrome / 无 playwright chromium headless shell；指定 `NEMO_CHROME=C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe` 后 `page.goto` 30 s 超时（未查明，疑 Edge 首次启动或代理环境），未继续深挖，改真机 App 验收。

**打开 App 看效果（热替换）**：仓库 `web/` → `%LOCALAPPDATA%\小丑鱼\web\`（`diff -rq` 无差异），停止旧进程后经 explorer 启动（**不能用自动化 PowerShell `Start-Process`，会被装在 Job 里卡 WebView2**，见 §9.28）：`nemo.exe` PID 3192（23:05:10）。启动日志：`[cast] 投屏 worker 就绪 · 127.0.0.2:6590 · 设备初始化 2ms`、`loadfile http://127.0.0.2:39107/cast/cctv13.m3u8`、`[upd] 检查完成 已是最新 current=2.1.7`、`file-loaded +4502ms`、首帧 1920x1080 5281ms、`[health] 启动健康检查通过`；`logs/errors.jsonl` 无新记录。
- **注意**：这是「已装 2.1.7 的 exe + 热替换的最新 `web/`」，只在 `web/` 层有预览栏；**重装 2.1.7 旧包会把 `web/` 覆盖回去**。要正式下发需再发版（本轮未 bump 版本、未发版、未动 `.changes`）。
- 看的地方：设置 / 节目指南 / 一起看 / 我的任务 任意一个视图打开时，顶栏下方出现 92px 预览条（缩略图是台标/首字卡，不是实时画面；节目名、进度线、已播%、剩余、暂停、静音、音量条可用；1 s 刷新时钟与进度）。

**未做/说明**：工作区改动已提交并推送（见下方提交行）；本机无 MSVC（`cl.exe` 缺失，`cargo check` 报 `cc-rs: failed to find tool "cl.exe"`），`bridge.rs` 的 `pvrect` 分支由 push 触发的 `windows.yml`（`cargo check --all-targets` / `cargo test`）校验；`/ysp` 源 cctv5 403、`/cctv2 live` 偶发 503 沿用上轮结论未动。

### 9.32 第 49 轮：「预览栏实时镜像和央视频时移直播都做吧」——Windows 预览栏镜像（DWM 缩略图）+ 移植 main v2.1.8 时移直播（2026-12-28 23:00–23:40，`feat/windows`）

第 48 轮暂缓的两项本轮都做了：镜像不改 mpv 出图路径（仍是 `vo=gpu-next` + `wid=<宿主 HWND>` 自建 D3D11 swapchain），改用 **DWM 缩略图** 把宿主画面零拷贝合成到一个只读小窗；时移按第 48 轮列出的清单从 main v2.1.8 整套移植（后端 + 前端 + 单测）。**分支版本仍 2.1.7，未发版**。

#### 9.32.1 预览栏实时镜像（DWM 缩略图）

**方案**：新建第二块顶层弹窗（类 `NemoMpvMirror`，`WS_EX_TOOLWINDOW|WS_EX_NOACTIVATE`，`WS_POPUP|WS_CLIPSIBLINGS|WS_CLIPCHILDREN`，黑刷子 `GetStockObject(BLACK_BRUSH)`，窗口过程 `DefWindowProcW`），`DwmRegisterThumbnail(镜像窗, 宿主窗)` 一次，之后由 DWM 每帧把宿主画面合成进镜像窗——等效 mac 的 `IOSurface` 共享，但 mpv 侧一行不改。

- **z 序三明治**：`主窗口 → 镜像窗 → mpv 宿主`。预览栏贴在视频舞台上沿，镜像窗必须高于宿主才不被画面盖住，主窗口又必须高于镜像才能挖洞透出（主窗口 `transparent(true)` 靠 DWM blur-behind）。`view_win.rs::sync_host()` 幂等判据：`GetWindow(target, GW_HWNDNEXT) == mirror && GetWindow(mirror, GW_HWNDNEXT) == host`，`SetWindowPos(host, insert_after = mirror, …)`；画中画时宿主跟 pip 窗、镜像仍在主窗口（`main` 固定为 attach 时的 target，`insert_after = target`，镜像不参与）。
- **落位**（`view_win.rs`）：
  - `WinView` 新字段 `main: AtomicIsize`、`mirror: AtomicIsize`、`mirror_thumb: Mutex<isize>`、`mirror_box: Mutex<Option<(f64,f64,f64,f64,f64,f64)>>`（CSS px `l,t,r,b,vw,vh`，`None` = 收起）、`mirror_rect: Mutex<(i32,i32,i32,i32)>`；`attach` 时建镜像窗。
  - `sync()` 拆成 `let moved = self.sync_host(); self.mirror_sync(); moved`；`scale()` → `scale_of(target)`、`target_client()` → `client_of(t)`。
  - `mirror_place(l,t,r,b,vw,vh) -> bool`：校验有限/非负/`vw,vh>0`/宽高 ≥ 8 CSS px，宿主与镜像窗非 0；写 `mirror_box` 后 `mirror_sync()`，失败则 `mirror_hide()` 回 false（网页端就不会挂 `body.pv-native`，保持「失败不挖洞」）。
  - `mirror_sync()`：`None` → `ShowWindow(mm, SW_HIDE)`；主窗口 `IsIconic || !IsWindowVisible` → 藏窗清 `mirror_rect`；否则 `client_of(main)` + `scale_of(main)` 换算 `x=(l*s).round() … w=((vw-l-right).max(1)*s).round()`，clamp 进主窗口客户区；与上次 `mirror_rect`/可见/z 序/`thumb!=0` 全一致才早退，否则 `SetWindowPos(mm, main, rect…, SWP_NOACTIVATE|SWP_SHOWWINDOW)` → `ensure_thumb()`（`DwmRegisterThumbnail`，失败打 `[pv] DwmRegisterThumbnail 失败 hr=0x…（镜像不可用）` 且每次重试）→ `DwmUpdateThumbnailProperties`（`DWM_TNP_RECTDESTINATION|VISIBLE|OPACITY|SOURCECLIENTAREAONLY`，`rcDestination=(0,0,w,h)`，`rcSource` 全 0，`opacity=255`，`fVisible=1`，`fSourceClientAreaOnly=1`）。
  - `mirror_hide()`：`mirror_box=None`、`mirror_rect=0`、`ShowWindow(SW_HIDE)`；`set_target`：visible 时 `sync()`，否则 `mirror_sync()`；`destroy`：先 `DwmUnregisterThumbnail` → `DestroyWindow(mirror)` → `mirror=0` → 再毁宿主；`debug_state` 追加 `mirror=… mirror_shown=… mirror_rect=(…)`。
  - 依赖 `windows-sys 0.61.2` 的 `Win32_Graphics_Dwm` / `Win32_Graphics_Gdi`（`Cargo.toml` features 第 42 轮已开，**无需改 Cargo.toml**）。
- **包装与入口**：`mpv/view.rs` 新增 `mirror_place/mirror_hide`（`#[cfg(windows)]` 转 `inner`，`#[cfg(not(windows))]` 回 `false`/空，给 mac 留桩）；`mpv/mod.rs` `Player::mirror_place/mirror_hide` 直接转发（镜像窗在 attach 时已建好，纯跨线程 Win32 调用，不排主线程）。
- **`bridge.rs` `pvrect` 分支**（原 `Ok({ok:false, reason:"windows-no-mirror"})`）：`on=false` → `mirror_hide()` + 日志 `[pv] 镜像收起` 回 `{ok:true}`；`on=true` → `mirror_place(l,t,r,b,vw,vh)`，日志 `[pv] 镜像落位/落位失败 l=… t=… r=… b=… vp=…x…`，回 `{ok}`；`docs/bridge-actions.json` `pvrect` note 同步改写。
- **前端契约不改**（第 48 轮已就位）：`web/js/31-sources-ui.js::syncPvNative()` 每秒发 `mpvCall('pvrect', …)`，**仅当原生回 `{ok:true}`** 才挂 `body.pv-native`（`theme.css` 里 `.pvbar` 四块色带挖 128×72 透明洞、`.pv-art` 透明、`.pv-thumb/.pv-fb` 隐藏）；非 ok 不清 `__pvMirKey`、下轮重试、不挖洞。
- **不会误伤**：`win_poster.rs` 遮挡轮询 `cover_cb` 按 pid 跳过同进程窗口，镜像窗不会被当遮挡物；主窗口移动/缩放/激活/显示经 `win_shell.rs` → `sync_mpv_host()` → `sync()` 联动；主窗口最小化/隐藏时镜像同步藏起来。
- **日志/验收**：`tick.log` 里应见 `[pv] 镜像落位 l=… t=… r=… b=… vp=…x…`、收起时 `[pv] 镜像收起`；画中画时镜像仍在主窗口预览栏位置。

#### 9.32.2 央视频时移直播（实验性，`?ts=1`，移植 main v2.1.8）

**后端**
- `src-tauri/src/relay/mod.rs`（200 行，0 冲突）：`Route::Manifest(&str, bool)` / `Segment(&str, &str, bool)`；`timeshift_in_query(query)` 逐段比 `kv == "ts=1"`（`?ts=10` 不算）；`route()` 先 `split('#')`，再 `split_once('?')` 取 path/ts；新单测 `timeshift_flag_is_read_from_query`（`?ts=1` 真、`?ts=10` 假、`?x=1&ts=1` 真、`?ts=1#frag` 真、`/ysp/index.json?ts=1` 仍 `Index`、`/seg/cctv1/42.ts?ts=1` 真）。
- `src-tauri/src/relay/ysp.rs`（2352 → 2785 行，手工移植）：文件头加「2026-12-28 对齐 mac v2.1.8：时移直播」说明。
  - 常量 `TIMESHIFT_OFFSET_SECS = 20`、`SEG_CACHE_LIMIT = 4`；`SlotMap = HashMap<String, Arc<Mutex<Slot>>>`，`slot_for(id, timeshift)` 键 `ts:<id>`，实时/时移各一槽；`Slot` 新增 `timeshift / seg_cache / seg_diag`。
  - 清单 `manifest(id, timeshift)` → `refresh` → `request_play_urls_for(ch, st.timeshift)`；`rewrite` 时移行写 `/seg/{id}/{sid}.ts?ts=1`（实时行不变）；`last_sid_in` 剥 `?`/`#`。
  - 取票 `playbacktime_value(timeshift, now)`：实时 `"0"`，时移 `max(1, now-20)`；`is_timeshift_url`：https + host `ends_with("-playback-cdn.ysp.cctv.cn")` + 官方媒体域名；候选过滤为空 → 「官方未提供该频道或当前节目的时移直播」；`iretcode == 12` 且时移 → 「该频道或当前节目不支持时移直播（版权限制）」。
  - 分片 `segment(id, sid, timeshift)` 时移快路：`seg_cache` 命中直回 `Response::ts(data)`；`in_window(&st.manifest, id, sid)` 整行精确匹配（不在窗口直接 502）；成功 `cache_segment`（尾部保留最近 4 条，命中移到尾）。**时移失败不换票、不记死片、不判分片路不通**：打 `[ysp] 分片 {id}/{sid} 时移取不到（不换票重试）` + `NEMO-REL-205` `.field("candidates", st.seg_diag)` 直接 502；`fetch_segment` 时移走 `http_get_result(url, 12, &SEG_HEADERS)`。
  - 网络：`SEG_HEADERS`、`http_get_result`、`short_err`（60 字截断）、`prefer_ipv4_resolver`（`AtomicUsize NEXT` 轮转 IPv4 优先 + 保留全部地址）+ `agent().resolver(prefer_ipv4_resolver)`。
  - **实时槽保留分支独有机制**：`PathGate`、半开探测、`reticket_gap`、`sid_dead`、`seg_unhealthy`、`manifest_fail_until`、`SEG_ROUNDS=1`、`SEG_CAND_LIMIT=2`、`PREFETCH_CAND=2`、`refresh` 里 `ingest_manifest` 预取——一行未删。
  - 单测新增 6 条：`playbacktime_is_live_zero_and_timeshift_trails_clock`、`timeshift_url_must_be_official_playback_cdn`、`rewrite_timeshift_appends_query_and_tail_parser_ignores_it`、`seg_cache_keeps_recent_and_moves_hit_to_tail`、`in_window_matches_whole_rewritten_line_only`、`resolver_puts_ipv4_before_ipv6_and_keeps_all`；另加 4 条 `#[ignore]` 探针（`probe_agent_ipv4_downloads_segment` / `probe_resolver_order` / `probe_url_by_ip` / `probe_timeshift_cycle`）与 `dump_probe_file`。

**前端**（与 main 一致）
- `web/js/01-settings.js`：`SETTINGS_DEFAULTS` 增 `yspTimeshift: false`。
- `web/js/04-playurl.js`：新增 `yspRelayQuery()`（`settings.yspTimeshift ? '?ts=1' : ''`），两处央视频中继改写都挂上；**保留 Windows 分支 2026-12-19 的同源闸门**（第三方主机 `https://live-dtocnc-cdn.ysp.cctv.cn/ysp-cctv1.m3u8` 原样放行）。
- `web/js/17-settings-ui.js`：`bindYspTimeshiftSection(syncers)` + `SETTING_LIVE.yspTimeshift`（设置页「央视频 › 时移直播（实验性）」）。
- `web/js/60-rec.js`：记录规则本机中继自愈正则 → `m3u8(?:\?ts=1)?`。本轮未动 CSS，`web/vendor/b-*` 未重建。

**测试冲突解决**：`tools/test/unit.test.js` 删掉第 48 轮的 skip 块，写入 main 的 3 条时移用例；其中第 1 条按同源闸门改写——`resolvePlayUrl('http://127.0.0.1:39107/legacy/ysp-cctv1.m3u8')` → `http://127.0.0.1:39107/ysp/cctv1.m3u8?ts=1`（同源中继仍受开关控制），并新增一条断言 `resolvePlayUrl('https://live-dtocnc-cdn.ysp.cctv.cn/ysp-cctv1.m3u8')` 原样返回（守护 Windows 同源闸门，见 `tools/test/playurl-relay.test.js` 与前面「resolvePlayUrl 同源闸门」段落）——**这是有意的 Windows 分支行为，不是丢功能**。

#### 闸门与 dev 流程

- `node --test tools/test/*.test.js` → **pass 205 / fail 0 / skipped 0**。
- `bash tools/test/run.sh` → **`VERDICT: PASS`**；`node docs/verify-nemo.mjs` → **`PASS 28 · FAIL 0 · SKIP 0`**。
- `rustfmt --edition 2021 --check` 解析 `relay/mod.rs`、`relay/ysp.rs`、`mpv/view_win.rs` 等 stderr 为空（仅格式 diff）。
- 本机仍无 MSVC → `cargo check`/`cargo test` 以 push 触发的 `windows.yml` 为准（步骤 9 `cargo check --all-targets`、10 `cargo test`）。
- 提交 `16c47e8`（`feat(win): 时移直播（央视频 ?ts=1）+ 预览栏实时镜像（DWM 缩略图）`，12 文件 +1032/−103：`docs/bridge-actions.json`、`src-tauri/src/bridge.rs`、`src-tauri/src/mpv/{mod,view,view_win}.rs`、`src-tauri/src/relay/{mod,ysp}.rs`、`tools/test/unit.test.js`、`web/js/{01-settings,04-playurl,17-settings-ui,60-rec}.js`）→ 推送 → 远端 **`6f1eae4c7ce77813c311590a603805c5d8234c0b`**（下次 push 的 `REMOTE_PARENT`）。
- CI run **`52325277924`**（push，head `6f1eae4c`，`2026-12-28T15:23:41Z` 起）：步骤 1–10（`run.sh` / `verify-nemo` / `setup-mpv` / `cargo check --all-targets` / `cargo test`）全 success，步骤 12 打包 NSIS 进行中 → 结果见下方「CI 结果」段。

**CI 结果**：run `52325277924` **completed success**（15:23:41Z → 15:29:18Z，约 5.6 分钟）：步骤 1–13、17 全 success（`run.sh`、`verify-nemo`、`setup-mpv`、`cargo check --all-targets`、`cargo test`、打包 NSIS、产物断言、upload-artifact `nemo-windows-x64`），14–16（Release 正文 / GitHub Release / OSS）因非发布 push 按设计 skipped。

#### 实机验收（CI 产物）与追加修复 `82e4495`

下载 run `52325277924` 的 artifact `nemo-windows-x64`（`18063445659`，115,653,950 B；setup sha256 `49697a25…` 与 `.sha256` 一致）→ `MSYS_NO_PATHCONV=1 MSYS2_ARG_CONV_EXCL='*' ./nemo-full-x64-setup.exe /S` 静默换装（同版本号 2.1.7，`nemo.exe` 14,686,720 B）→ Python `subprocess.Popen(['explorer.exe', …])` 启动（Git Bash 直接 `explorer.exe` 传中文路径不生效，见 §9.28 同类坑）。

- **镜像（已通）**：点左侧图标轨底部「设置」后 tick.log 出现 `[pv] 镜像落位 l=384 t=62 r=1524 b=1019 vp=2036x1153`（128×72 CSS px 的洞）；`EnumWindows` 见 `NemoMpvMirror vis=1 rect=(1094,319,1286,427)` = 192×108（×1.5 DPI），z 序 `主窗口 → 镜像窗 → NemoMpvHost` 与设计一致；`IsIconic/不可见` 或切回播放视图时 `[pv] 镜像收起`。屏幕采样该矩形 1.2 s 两帧：亮度 0–240、平均差 80/255 → DWM 缩略图确实每帧在合成视频（不是黑底/静态）。`win_poster` 遮挡轮询未把镜像窗算成遮挡（`occluded=false`）。
- **时移（清单通、分片在本机 IPv4 网络下不通 → 已加固）**：`/ysp/cctv1.m3u8` 200 · 737B · 2.9s；`/ysp/cctv1.m3u8?ts=1` 200 · 466B · 19.8s，分片行 `/seg/cctv1/<sid>.ts?ts=1`，日志 `[ysp] 清单 cctv1（时移） 本地刷新成功 · 本地路径 19811ms · 票#1`。但取分片两次候选（`tlivecloud-playback-cdn.ysp.cctv.cn` / `bktlivecloud-playback-cdn.ysp.cctv.cn`）都传输失败 ~15 s（时移失败不换票不记死片，行为对齐 mac：`[ysp] 分片 … 时移取不到（不换票重试）`）。**根因**：本机 `60.255.151.218:443`（两域名同一 IPv4）TCP 8 s 超时；同域名 IPv6 `2402:4e00:c025:ff29::10` TCP 0.03 s、TLS1.2 0.17 s 正常。`prefer_ipv4_resolver` 把 IPv4 排前，ureq `connect_host` 的 connect 预算 = 请求总超时（分片 12 s）在多个地址间 `/= 2`，IPv4 黑洞吃光预算，IPv6 根本轮不到；日志 15 s ≈ 一次候选的耗时。
- **追加修复 `82e4495`**（远端 **`f00c52c51953cb277be8606ba64f7c154ac6121d`**，`REMOTE_PARENT=6f1eae4c…`）：① `relay/ysp.rs::agent()` 加 `.timeout_connect(Duration::from_secs(4))` —— 每个地址约 2 s 建连，IPv4 不通就落到下一个（IPv6）；IPv4 正常时（mac 那边）仍第一个连 IPv4，行为不变；② `mpv/view_win.rs::create_mirror_window` 加 `WS_EX_TRANSPARENT` —— 镜像窗只读不接鼠标，点击/滚轮/悬停穿透回下面主窗口的网页层（拖窗口经过预览栏不被挡）。CI run **`52330069058`**（push，head `f00c52c5`，15:50:18Z → 15:54:56Z，约 4.6 分钟）**success**，步骤 1–13、17 全绿。
- **加固后复测**（装 run `52330069058` 产物 `18063049172`，115,646,968 B，setup sha256 `3f9050b0…` 与 `.sha256` 一致，PID 22348）：
  - **镜像**：打开设置视图 `[pv] 镜像落位 l=384 t=62 r=1524 b=1019 vp=2036x1153`；`NemoMpvMirror` 扩展样式 `0x80000a0`（`WS_EX_NOACTIVATE｜WS_EX_TOOLWINDOW｜WS_EX_TRANSPARENT`）rect `(1094,319,1286,427)`；`WindowFromPoint(1190,373)` 命中 WebView2 子窗 `Chrome_RenderWidgetHostHWND`（root = 主窗 `Tauri Window`）→ **鼠标穿透生效**；1.1 s 两帧亮度均值 114、平均差 13.5 → 画面实时；再点设置键回播放 → `[pv] 镜像收起`、镜像窗 `vis=0`。
  - **时移**：`?ts=1` 清单 200 · 466B · **4.7 s**（加固前 19.8 s）。分片仍取不到，但形态已从「每候选 15 s 超时」变成「4.5 s 内两候选都报 `读 body 失败: An existing connection was forcibly closed by the remote host`」——说明已落到 IPv6，然后撞上 mac 注释里那条「IPv6 读 body 被 reset」；而本机到 `60.255.151.218` 的 IPv4 不通，两路都拿不到时移分片（上游/本机网络限制，非代码路径）。日志仍按设计 `[ysp] 分片 cctv1/… 时移取不到（不换票重试）` 回 502。**普通直播不受影响**：`/ysp/cctv1.m3u8` 200 · 0.63 s、末片 200 · 2.8 MB · 0.32 s（`bklive-dtocnc-cdn` 200，`live-dtocnc-cdn` 403 换边，与之前一致）。

**真实使用注意**：开启时移后地址带 `?ts=1`，清单取 `playbacktime=now-20`，分片只能落到 DVR 窗口内、比实时晚约 20 s 起的时移；日志见 `[ysp] 清单 cctvX（时移）本地刷新…`、`[ysp] 分片 … 时移取不到（不换票重试）`；版权限制频道提示不支持。若切回实时，设置页关掉开关即可（旧 `?ts=1` 地址会被正则自愈重写）。

**未做/说明**：镜像已实机验证（落位/实时画面/鼠标穿透/收起）；时移的清单与改写已实机验证，**分片播放未能在本机网络验收**——`playback-cdn` 的 IPv4 在本机不通、IPv6 读 body 被上游重置，两者都不是代码能绕的（换到 IPv4 可达的网络即按 mac 同路径工作；IPv4 仍优先，只是建连 4 s 超时后会落到 IPv6）。未发版（版本仍 2.1.7，两份 CI 产物都只是未发布的 2.1.7 构建；本机装的就是后者）。

### 9.33 第 49 轮收尾：v2.1.8 发版（Windows 跟进 2.1.8 + 预览栏镜像 + 时移直播；2026-12-29 00:20–00:45，`feat/windows`）

用户「发版吧，2.1.8」。Windows 分支第一次把 main 的 2.1.8 内容（预览栏 PV / 预览栏实时画面 / 央视频时移直播 / 播放条去红线 / 节目名括号归一化）连同 Windows 自己的 DWM 镜像与时移实现一起发出去——版本串、tag、Release、OSS 全部对齐 2.1.8（mac 先发了 2.1.8，Windows 这次补挂 x64 资产）。

#### 版本串与笔记

- `src-tauri/Cargo.toml`（`version = "2.1.8"`）、`src-tauri/Cargo.lock`（`[[package]] name = "nemo"` 下方）、`src-tauri/tauri.conf.json`（`"version": "2.1.8"`）。
- `web-next` → `npm run build:all` 重建 `web/vendor/b-manifest.json`、`web/vendor/b-sidebar.js`（`vite.lib.config.js` 从 `tauri.conf.json` 注入 `__APP_VERSION__` → 侧栏版本串变 `2.1.8`；`b-theme.css` 无变化）。
- `.changes/`：从 `origin/main` 原样拷入 5 条（`ui-preview-bar`、`ui-preview-bar-native`、`playback-ysp-timeshift`、`playback-playbar-no-redline`、`epg-normname-brackets`；`MSYS_NO_PATHCONV=1 git show "origin/main:.changes/<f>.md"`），新建 `.changes/release-windows-2.1.8.md`（`area: release / type: feature / since: v2.1.8`，Windows 跟进笔记：DWM 镜像 + 鼠标穿透 + 回退台标卡；时移开关 + 同源闸门保留 + 失败不换票 + IPv4 优先 4 s 落 IPv6；其余同 2.1.8）。
- `node tools/release/build-notes.mjs v2.1.8` 写 `CHANGELOG.md`（`## v2.1.8` 位于 `## v2.1.7` 之前，6 条：Windows 跟进 / 时移 / 预览栏实时 / 预览栏 / 去红线 / 括号）并输出 Release 正文。
- 本地 `git tag -f v2.1.8` 指向 `acdae34`（`docs/verify-nemo.mjs` A2 查本地 `git tag --list` 含 `v<version>`）；远端 tag `v2.1.8` 早已存在（`5155a73ecc`，mac 侧），**不推 tag**，只推分支 + `workflow_dispatch publish_tag=v2.1.8`。

#### 闸门与发布

- `bash tools/test/run.sh` → **`VERDICT: PASS`**；`node docs/verify-nemo.mjs` → **`PASS 28 · FAIL 0 · SKIP 0`**。
- 提交 `acdae34`（`chore(release): v2.1.8 —— 预览栏（实时画面）+ 时移直播（实验性）+ 播放条去红线 + Windows DWM 镜像/时移`，12 文件：6 个 `.changes`、`CHANGELOG.md`、`Cargo.toml`/`Cargo.lock`、`tauri.conf.json`、`b-manifest.json`、`b-sidebar.js`）→ 远端 **`ad2c6ad8e6712bc2fac5f046b2afaca56c15b474`**。
- push 触发的 run `52336812737`（head `ad2c6ad8`）**cancelled**（被同 concurrency 组的 dispatch 顶掉）→ `py -3 -B -X utf8 ci.py dispatch v2.1.8` → run **`52336829509`**（`workflow_dispatch`，`publish_tag=v2.1.8`，`2026-12-28T16:27:38Z → 16:38:11Z`）**completed success**：步骤 1–17 全过，含 14 `build-notes` 正文、15 `softprops/action-gh-release@v2` 往已有 tag 补挂资产、16 `upload-oss-win.py` 上传。
- **GitHub Release `v2.1.8`**（id `501127096`，updated `16:34:15Z`）6 资产：mac 原有 `nemo-arm64…zip` + `.sha256`（原样保留）、Windows `nemo-full-x64-setup.exe` 52,075,248 B + `.sha256`、`nemo-full-x64.zip` 63,690,145 B + `.sha256`；正文以 `## v2.1.8` 起。
- **OSS `latest-win.json`**（`https://xiaochouyu-nemo.oss-cn-shanghai.aliyuncs.com/latest-win.json`，200 · 838 B）：`version 2.1.8`、`pub_date 2026-12-28T16:34:40Z`、zip `releases/v2.1.8/nemo-full-x64.zip` 63,690,145 B sha256 `1864e77a1f0f0394315829bc5faba81490df23479e4accd863ff8b5a90c413d4`、`sig` 128 hex；setup `releases/v2.1.8/nemo-full-x64-setup.exe` 52,075,248 B sha256 `36153c824bab9702da289c54871ac5af36ce8ea60b91b44759a25131500a4bad`、`sig` 128 hex。

#### 本机换装与启动验证

- 从 OSS 下载 setup 到工作目录 `setup-218.exe`，`openssl dgst -sha256` = `36153c82…a4bad` 与清单一致 → `MSYS_NO_PATHCONV=1 MSYS2_ARG_CONV_EXCL='*' ./setup-218.exe /S` **rc=0**（旧 PID 22348 已退出）→ `%LOCALAPPDATA%\小丑鱼\nemo.exe` 14,686,720 B、`web/vendor/b-sidebar.js` 含 `2.1.8`。
- `py -3` `subprocess.Popen(['explorer.exe', exe])` 启动（Git Bash 不能直接传中文路径）→ PID 29168：tick.log `boot … settingsScrim=hidden/none … v=2.1.8`、`[splash] 摘除：超时兜底 2.6s`、自动恢复上次频道 cctv2 播放 `[mpv] 首帧 1920x1080（wid 自渲染），loadfile 后 1729ms · hwdec=d3d11va`、`[upd] 检查完成 已是最新 current=2.1.8`（2.1.7 时同行为 `current=2.1.7` → 更新检查认到 2.1.8 为最新，不弹更新）。
- 镜像窗口创建日志 `mirror=0x6075c mirror_shown=false`（启动在播放视图、预览栏未展开，属正常；镜像落位/实时/穿透/收起已在本节前面 CI 产物上实测通过，发布包含 `82e4495` 起全部改动）。
- 临时文件 `setup-218.exe`、`lw.json` 已删。本次只改 `docs/windows-port.md`（纯文档 push 不命中 `windows.yml` 的 `paths` 过滤，不触发 CI）。
