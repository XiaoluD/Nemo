# 小丑鱼 · 架构总览

> 本文档是 AI 与人改代码前的必读入口。改动涉及任何一层，请先读对应章节的"坑位清单"。

## 一、进程与视图层级（Tauri 2 外壳，2026-12-15 v2.0.0 起）

```
nemo 进程（Rust / Tauri 2，代码在 src-tauri/）
├─ static_server.rs   本地静态服务 127.0.0.1:39107（被占退回随机端口）
│    ├─ web/          站点根（45 个经典 script，非 module；顺序见 web/index.html）
│    └─ playlists/    overlay 用户数据（user-prefs / 自定义源 / 录制任务）
├─ WebviewWindow("main")   URL = http://127.0.0.1:<port>/index.html
│    ├─ WebView       网页层（透明，盖在画面上方）；postMessage 由 00-tauri-bridge.js 垫片映射到 invoke('bridge')
│    └─ mpv 视图     mpv/view.rs（layer 垫在 WebView 下方，位置由网页上报 #screen 矩形）
├─ menu.rs           原生菜单（tauri::menu 构建，uistate 变化时整棵重建；AppKit 注入项由 strip_menu_junk 清理）
├─ hotkeys.rs        进程内键盘兜底（macOS；CMD_KEYS 表是 ⌘ 快捷键唯一清单）
└─ dock.rs / web_stretch.rs / win_zoom.rs   Dock 图标、live resize 补偿、双击顶栏缩放动画
```

> 历史对照：v1.x 的外壳是 `mac-app/` 下的 Swift（WKWebView + NSWindow + DragStripView，2026-12-16 已移除）；
> Tauri 2 迁移记录见 `docs/tauri2-migration.md`，能力边界见 `docs/tauri2-capability-map.md`。

**关键事实（都是踩过的坑）：**

1. **启动顺序固定**（`src-tauri/src/main.rs` 头注释）：① 起静态服务 → ② `adopt_legacy_playlists` 接管旧目录数据（必须在静态服务起来**之前**，否则首屏已按空数据渲染）→ ③ 建窗口（URL 指向实际端口）→ ④ 把 mpv 视图插到 webview **下面** → ⑤ 装菜单、恢复录制任务。
2. **固定端口 39107 是 origin 稳定的前提**（`static_server.rs` 的 `PREFERRED_PORT`）：端口一变 origin 就变，localStorage 里的设置整片回默认。被占用时退回随机端口——功能照常，但设置重新开始记。只用本地 HTTP 服务而不走 Tauri 资源协议，还因为 `/ysp` `/seg` `/epgrelay` 中继需要能改 `Access-Control-Allow-Origin` 的端点。只绑 loopback，路径经 `paths::safe_join` 不许跳出根目录。
3. **透明网页层叠在画面上**：窗口 `.transparent(true)`，macOS 加 `.title_bar_style(Overlay).hidden_title(true)`（内容伸进标题栏，红绿灯悬浮在网页顶栏上）；网页 `html.native` 透明，画面层在网页层下方。出图只有一条路（2026-12-18 定稿，A 路）：`mpv/gl.rs` 在渲染线程建 OpenGL 3.2 core 离屏上下文 + FBO（颜色附件是 IOSurface），mpv render API（`vo=libmpv`）渲完后渲染线程只 `glFlush`，把 IOSurface 经 `FrameSlot` 交给主线程 `MpvView::set_surface` 直接赋 `layer.contents`（零拷贝、不 `glReadPixels`）。渲染目标 = 视频视图物理像素，上限 4K（3840×2160）。画质三档是 mpv 原生 GPU 着色器参数（`web/js/10-mpv-pip.js` 的 `HQ_GPU`）；旧的 `glReadPixels → CGImage` 回读路、软件渲染回退（`MPV_RENDER_API_TYPE_SW` / `lavfi` 滤镜）与「vo=gpu-next + MoltenVK + 双窗收编」实验路均已删除。
4. **桥只有一条契约**：网页 `postMessage({action,…})` → 垫片 `web/js/00-tauri-bridge.js` 转 `invoke('bridge', {msg})` → `bridge.rs::bridge()` 返回 JSON 或字符串错误。反向通道走 `emit("mpv", [kind, text])` → 网页 `window.__mpv(kind, text)`。42 个前端脚本一行不用改。
5. **启动注入常量**（`initialization_script`，等价 Swift 版 `WKUserScript`）：`window.__appVersion` / `__yspRelay = true` / `__recSupport = mpv::available()` / `__aiSupport = true` / `__nemoShell = 'tauri2'`。前端 `capOn` 据此决定录制、AI、中继是否启用。
6. **窗口几何**：默认 1440×900、最小 900×600（只影响首次启动）；`setFrameAutosaveName("NemoMainWindow")` 记忆用户调整后的 frame。`tauri-plugin-single-instance` 保证二次启动只唤醒已有窗口。画中画、一起看会议窗是额外的 webview 窗口（`pip` / `watch-win` 桥）。
7. **顶栏拖动**改走 `data-tauri-drag-region`：wry 只在命中元素本身时触发拖动，垫片给 `.topbar` / 滚动条条带补属性；`headerrects` 桥仍保留，但只作诊断记录，不再承担 Swift 版 `DragStripView.hitTest` 的穿透判断。
8. **数据目录**以 `src-tauri/src/paths.rs` 为准（macOS `~/Library/Application Support/top.wusi321.nemo/`，旧 `IPTVWeb` / `Nemo` 目录由 `adopt_legacy_playlists` 沿用）。

## 二、JS ↔ 原生桥（action 清单唯一真值：`docs/bridge-actions.json`）

当前唯一原生壳是 Tauri 2（`src-tauri/src/bridge.rs`）；旧 Swift 壳 `mac-app/` 已于 2026-12-16 移除（`docs/tauri2-migration.md` 保留迁移记录）。
完整 action 与子操作（mpv / watch-win / appupdate）**以 `docs/bridge-actions.json` 为准**，
本表只是分组摘要，不再手抄全量。每条带分组、`callers`（`js` / `native` / `none` / `legacy`）与说明。

`tools/test/bridge-contract.test.js`（随 `tools/test/run.sh` 进 CI）每次做三方比对：
清单 ↔ `bridge.rs` 的 match 分支（完全相等）↔ `web/js/*.js` 的调用点（⊆ 清单，且标 `js` 的必须有调用点）。

| 分组 | 代表 action |
|---|---|
| 自检 / 诊断 | `probe` `jslog` |
| 播放内核 | `mpv`（子操作 play / stop / media / render / geometry / pause / volume / setopt / getopt / pip） |
| 窗口 | `window-fs` `theme` `uistate` `headerrects` `editing` |
| 一起看 | `watch-win`（子操作 open / close） |
| 录制 | `rec-list` `rec-create` `rec-stop` `rec-cancel` `rec-remove` `rec-reveal` `rec-notif-status` `rec-notif-test` `rec-dir` `rec-pickdir` |
| AI | `ai` `ai-models` |
| 文件与外链 | `open` `openurl`（仅原生菜单/快捷键发起）`download` `save` |
| 配置 | `config-export` `config-import` `config-reveal` |
| 自更新 | `appupdate`（子操作 install；check 由桥垫片拦截改走 `app_update_check` 命令） |

新增 action 只改三处，缺一就跑不过 `run.sh`：

1. JS 调用点（`action: '...'` / `recCall('...')` / `mpvCall('...')`，写**字面量**不拼字符串；调用处补 `.catch(()=>{})`）
2. `docs/bridge-actions.json` 登记（分组 / `callers` / 说明）
3. `src-tauri/src/bridge.rs` 的 `match action.as_str()` 加分支

## 三、菜单 / 快捷键接线（缺一即静默失效）

两步（Tauri 迁移后仍成立）：

1. `src-tauri/src/menu.rs` 加 `MenuItem::with_id(app, "命令名", …)`（勾选项用 `CheckMenuItem::with_id`）
2. 实现该动作的功能文件里 `cmds.on('命令名', 处理函数)`

第 3 步只在要绑 ⌘ 快捷键时才需要：`src-tauri/src/hotkeys.rs` 的 `CMD_KEYS` 表加一行（`code` / `chars` / `shift` / `control` / `act`）。

**`CMD_KEYS` 是 ⌘ 快捷键的唯一清单**：`cmdShortcut` 查它、真机自检也遍历它，19 条。有副作用的动作标 `skipInTest`，自检跳过但要打一行说明。
入口文件 `web/js/15-menu.js` 只有一个 `cmds.run(action)`，**不认识任何具体模块**；命令表在 `web/js/05-bus.js` 的 `cmds`：

- 命令名全局唯一，重复登记直接抛错（宁可加载就炸，不要静默覆盖别人的行为）
- 未登记的命令会写一条 `jslog` 到原生日志，不会变成无声的空点击；Rust 自己处理、不进网页命令表的（如 `fullscreen` / `openurl`）无需 `cmds.on`

漏掉第 2 步的症状：菜单能点但什么都不发生。两道防线：

- `node tools/test/menu-wiring.js`：静态比对 `menu.rs` 的 action 与 `cmds.on` 登记（Rust `handle_native` 自处理项除外），当前一一对应
- `bash tools/smoke/tauri-shell.sh --hotkey-test`：debug 二进制包成 `/tmp/NemoDev.app` 上屏后，把整张 ⌘ 表逐条投递 + Esc 三态（没在输入 / 正在输入 / 焦点被抢走），环境变量 `NEMO_SMOKE_HOTKEY=1`，自动判通过数
- `tauri-shell.sh` 同时核对菜单自述行（菜单 V2，2026-12-17 起顶层 6 组：小丑鱼 / 播放 / 任务 / 外观 / 高级 / 关于），菜单结构写错会直接报红

## 四、构建与发布（Tauri 2，v2.0.0 起）

- **发版唯一路径**：`bash scripts/package-macos.sh <version>`（`scripts/release.sh` 是它的一层壳，版本号取 `tauri.conf.json`）；CI 推 `v*` tag 触发 `.github/workflows/release.yml` 调同一脚本
- **版本号三处必须一致**：tag = `src-tauri/tauri.conf.json` = `src-tauri/Cargo.toml`（脚本第 0 步校验，不一致直接退出）
- **产物**：`dist/nemo-full-arm64.zip` + 同名 `.sha256`；同一 Release 另放逐字节相同的 `nemo-full-arm64.zip` + `.sha256` 兼容旧客户端（改名后资产名固定 ASCII，updater 按 variant 拼 `nemo-{full|lite}-arm64.zip`）
- **打包必做四件事**（漏一件就是白屏或起不来）：libmpv 与依赖链收进 `Contents/Frameworks`（dlopen 运行时加载）；`web/` 拷进 `Contents/Resources/web`（静态服务按文件系统起）；Resources 放 GPL 许可；逐库 + 整包 `codesign` 并 `codesign --verify --deep --strict` 自检
- **本地调试 / 真机冒烟**：`bash tools/smoke/tauri-shell.sh`（构建 debug 二进制 `src-tauri/target/debug/nemo` 并包成 `/tmp/NemoDev.app` 上屏；可加 `--hotkey-test` / `--fs-probe` / `--rec-probe` / `--play-probe` / `--keep` / `--no-build`）
- **Windows**：**`main` 分支不再构建 Windows**（2026-12-16 决定）。原 C# WebView2 壳（`windows-app/`，431 行）与 `windows-build.yml` 已从 `main` 删除；Rust/脚本/CI 里的 Windows 专属代码同日清除：`recording.rs` 的 `explorer` 与 `updater.rs` 的 `certutil` 分支、`main.rs` 的 `windows_subsystem`、`tauri.yml` 的 `windows-latest` runner、`icon.ico` / `Square*Logo.png` / `StoreLogo.png`、`pw-launch.js` 的 win32 Chrome 路径。CI 与发版（`scripts/package-macos.sh`）只面向 macOS。**但 Windows x64 版仍在 `feat/windows` 分支维护**（Tauri 2 Rust 外壳移植 + 安装向导），自 v2.1.4 起 Release 随附 `nemo-full-x64-setup.exe` / `nemo-full-x64.zip` 及 `.sha256`，Windows 应用内更新只走阿里云 OSS 的 `latest-win.json`；v2.1.4 之前的最后一个 Windows 版本是 v1.9.7（旧 C# 壳）
- **条件启用的签名/公证**：`SIGN_IDENTITY` 未设时仍 adhoc（`codesign --force --sign -`）；设了则逐库 `--options runtime --timestamp` 重签 → 用 `src-tauri/entitlements.plist`（五条 key：allow-jit / allow-unsigned-executable-memory / disable-library-validation / device.audio-input / device.camera）签 app → `notarytool submit --wait` → `stapler staple` → `spctl -a -vvv --type execute`。CI secrets：`MAC_CERT_P12_BASE64`、`MAC_CERT_PASSWORD`、`MAC_SIGN_IDENTITY`、`NOTARY_APPLE_ID`、`NOTARY_TEAM_ID`、`NOTARY_PASSWORD`；缺任意一个静默回落到 adhoc

### 自更新链路（`src-tauri/src/updater.rs`）

| 步骤 | 手段 | 挡的是什么 |
|---|---|---|
| ① 版本比较 | `is_newer`（数字段逐位，仅远端更高才更新） | 降级安装、本地自建版本被线上覆盖 |
| ② 包体哈希 | `<zip>.sha256` 必须存在且一致（`sha256_of`，**fail-closed**） | 下载截断、代理/CDN 返回错误内容；删掉 `.sha256` 资产不能成为绕过开关 |
| ③ 解包 | macOS 用 `ditto -x -k`（其它平台退 `unzip`） | 保留符号链接/权限位；`unzip` 会解出 AppleDouble `._*` 伴随文件，破坏签名 |
| ③′ 签名 | 解包后、换包前 `codesign --verify --deep --strict <new.app>`（`verify_signature`，12-16 补，与 Swift 版同参） | 挡「解包后 / 落盘后被改」的包；失败即拒装并 `remove_dir_all` 临时目录，错误文案带 codesign 末行原文 |
| ④ 换包 | `swap.sh`：等进程退出 → `mv` 备份 → `cp -R` 新包 → 失败回滚 | 换包失败导致应用目录半毁；成功后 `xattr -dr com.apple.quarantine` 再 `open` |

**运维约束：`.sha256` 缺失时客户端 fail-closed（拒绝安装）。** `release.yml` 生成校验清单与客户端读取校验清单**必须同版本发布**；CI 里已有「校验清单非空 + 哈希与 zip 一致」的出厂自检。

**与 Swift 壳时期的差异**：`codesign --verify --deep --strict` 签名闸门已于 2026-12-16 补进 `updater.rs`（`verify_signature`，与 Swift `verifySignature` 同参），此前 Tauri 版只有哈希一道。另：查版本改走 HEAD `releases/latest` 重定向抠 tag（避开 api.github.com 匿名 60 次/小时限流），失败才回退 API。哈希与 zip 同源，挡的是传输/落盘污染，挡不了「Release 被整体替换」；对抗它需 Developer ID + 公证（已条件启用）或内置离线公钥。

## 五、前端分层（P2，2026-12-07）

零构建 + 全局脚本共享作用域的老架构保留，只把「谁认识谁」理成单向。三条通道：

| 通道 | 文件 | 规则 |
|---|---|---|
| 存储 | `web/js/00-store.js` | 18 个 localStorage 键的唯一来源；业务代码不写裸键名，一律走 `STORE_KEYS` + `store.*` |
| 事件 | `web/js/05-bus.js` | 只允许「下层 → 上层」的事实广播（`EV.*`），不拿它做请求-响应 |
| 命令 | `web/js/05-bus.js` 的 `cmds` | 用户动作按名字登记（`cmds.on`），入口只 `cmds.run(name)`；命令名唯一，重复登记抛错 |
| 状态写 | `web/js/00-core.js` 的 `stateW` | `state.x = v` 只允许状态所有者写；跨层一律走 `stateW.x(v)` |
| EPG 选择器 | `web/js/55-epg-picker.js` | 「选频道 + 列今日节目供点选」，录制抽屉与预约抽屉共用；不属于任何一方，两边往下拿 |
| 录制 | `web/js/60-rec.js` | 录制任务引擎 + EPG 定时规则 + 完成提醒 + 录制抽屉 |
| 预约 | `web/js/62-book.js` | 预约规则/调度引擎 + 预约清单；与录制唯一共享的是 55（甘特图已移除：模板无 `#bookGantt` 节点，`renderBookGantt()` 空转，2026-12-20 核对） |

**底层不是一个文件，而是一组**（2026-12-08 二次拆分）。原先 `00-core.js` 667 行、
58 个顶层声明、被 18 个文件依赖，装了三类东西：全局 `state`/`stateW`、纯函数
（`normName`/`qualTag`/`parseM3U`/`cctvRank`）、UI 原语（`$`/`escapeHtml`/`toast`/`setOverlay`）、
全局配置 `settings`、源加载、原生桥。它自己就是下一轮要拆的「四职责文件」。

按**组间引用**（不是行数）分成 6 个，加载顺序 = 拓扑序：

| 文件 | 行 | 职责 | 依赖谁 |
|---|---|---|---|
| `00-core.js` | 115 | `state`/`stateW` + UI 原语（`$`/`escapeHtml`/`esc`/`toast`/`setOverlay`/`closeDrawer`/`hideAllDrawers`） | 无（只认 `document`） |
| `01-settings.js` | 49 | `settings` + `HQ_LEVELS` + `saveSettings` | `00-core`、`00-store`、`05-bus` |
| `02-channels.js` | 206 | 清单解析 `parseM3U`/`parseInfo`、分类 `classifyChannel`/`qualTag`、`normName`、时间格式化 `pad2`/`hm`/`stamp` | 无 |
| `03-bridge.js` | 93 | 原生桥 `nativeBridge`（旧 Windows WebView2 桥已移除）、外部播放器、平台检测 `IS_MAC`/`IS_TOUCH` | `00-core`、`05-bus` |
| `04-playurl.js` | 90 | 台标 `premiumLogo`、默认线路 `pickDefaultItem`、`resolvePlayUrl`/`chanPlayUrl` | `03-bridge` |
| `06-sources.js` | 162 | 源加载：内置源 / 本地源 / 跨源聚合 `loadAllSources` | `00-core`、`02-channels`、`03-bridge`、`04-playurl` |

组间 **6 条边、0 对双向**，拆完文件级仍是 DAG（拆之前它们在同一个文件里，
这些边根本不存在于耦合图上；拆分不会凭空造环是这个项目的老规矩）。

`settings` 写入统一走 `saveSettings()`：它只「存盘 + 广播 `settings:changed`」，
应用副作用（主题/密度/画质/原生菜单勾选）由 `17-settings-ui.js` 订阅后执行。
总线是同步派发，所以时序与原先「存完立即 applySettings」一致。

源/EPG 拆成两层，方向单向。两个原文件各 700+ 行、各自混着四类职责，
2026-12-08 按「谁在用」再拆成 7 个（domain 4 / UI 3）：

| 层 | 文件 | 职责 |
|---|---|---|
| domain | `30-sources-domain.js`（373） | 源管理：清单抓取/解析、源增删改查、`runUpdate`、探活 `probeChannels`、`buildM3U` |
| domain | `32-prefs-domain.js`（175） | 收藏/历史/偏好：`FAV_KEY`/`HIS_KEY`/`toggleFav`/`recordHistory`/`categoryOrder`/`historyRows`、`prefs` 落盘 |
| domain | `33-epg-domain.js`（166） | 节目单数据：`fetchEpgOne`/`loadEpg`/`epgAlias`/`epgListFor`/`nowProgram`、`EPG_TTL` |
| domain | `34-catchup-domain.js`（66） | 回看：`catchupUrl` 模板、`catchupProbe` 探测与缓存、`catchupSupported` |
| UI | `31-sources-ui.js`（249） | 分类栏 + 频道列表 + 当前节目条；**末尾是唯一重画入口（4 个订阅）** |
| UI | `35-source-panel-ui.js`（251） | 源管理面板：`renderSourceList`/`bindSourceManager`/更新与外链按钮 |
| UI | `36-epg-ui.js`（209） | 节目单面板与时间线：`renderEpg`/`epgTimelineHtml`/`setupEpgPanel`/`epgDay*` |

domain 层的铁律没变：**不含 `$()`、不含 `document`（唯一例外：`probeOne()` 的离屏 `<video>` 探活）、
不调 `render*` / `toast`。** UI 层可以调下层任何函数。

工具函数归位：`pad2`/`hm`/`stamp`（三个时间格式化，30 与 60 都在用）下沉 `00-core`，
domain 分片之间因此**零引用**——`32`/`33`/`34` 谁都不认识谁，只认 core 与 store。

### 壳层：`20-pwa-boot.js` 也拆了（490 行、5 类职责）

它是扇出最高的文件（17 个依赖），里面装着移动壳、密码门、启动编排、自更新、设置界面五件事。
2026-12-08 按依赖方向拆开，**数字前缀就是加载顺序**：

| 文件 | 行 | 职责 |
|---|---|---|
| `14-shell-mobile.js` | 78 | 侧栏抽屉 `openRail`/`closeRail`、`setupMobileUI`、锁屏信息 `updateNowPlaying`、切台收抽屉订阅 |
| `16-auth.js` | 57 | 访问密码门（网页/PWA）。**放行后做什么由调用方传入**（`showAuthGate(onPass)`） |
| `17-settings-ui.js` | 212 | 设置面板绑定/应用、主题监听、画质回推、菜单设置项、`openSourcePanel` |
| `18-app-update.js` | 67 | 检查 GitHub Releases + 升级按钮 |
| `20-pwa-boot.js` | 91 | `boot` / `initApp` / `renderView`——把上面四件串起来的编排者 |

两处值得记的搬迁：

- **`showAuthGate` 改成回调注入**。原先它内部直接调 `initApp()`，而 `initApp` 又要问
  `authPassed()`——启动编排与密码门互咬。改成 `showAuthGate(onPass)` 后，
  密码门不认识启动流程，只管「密码对了就交还控制权」。
- **`openSourcePanel` 归位到设置界面（17），不是源面板（35）**。它做的是
  「打开设置面板 + 滚到播放源区块」，属于设置面板导航。第一版放进了 35，
  当场被新闸门抓出 `35 ↔ 31 ↔ 17` 三节点环（`35 → 17` 是 `setSettingsOpen`，
  `17 → 35` 是 `bindSourceManager`，`31 → 35` 是 `renderSourceList`）。
  **这就是旧「双向依赖 0 对」查不出来的那一类**。

### 加载期副作用：`bindAll()`

`50-bindings.js` 原先有 28 个顶层执行块（18 个 `addEventListener`、DOM 写入、
`window.__nemoKey` 桥），和 24 个函数声明交错排列。**加载期副作用比声明依赖更硬**：
声明可以晚到，执行不能——文件在「被加载的那一刻」就必须跑，谁都拦不住。

现在它只声明，全部绑定收进末尾的 `bindAll()`，由 `99-boot.js` 在 `boot()` 之前调用一次。

2026-12-16 它按职责拆成四片（只挪不改名，函数名与引用点零改动；加载顺序 50 → 51 → 52 → 53）：

| 文件 | 行 | 职责 |
|---|---|---|
| `50-bindings.js` | 297 | `bindAll()` 编排、`cmds.on` 菜单命令登记、搜索节流 `onSearchInput`/`focusSearch`、`favCurrent`、`setSleep` |
| `51-keys.js` | 146 | `normKey` → `handleShortcut`、数字台号缓冲与 OSD（`chanBuf*`/`chanOsd*`）、`stepChannel`/`playNth`、`toggleMute` |
| `52-fs.js` | 120 | 窗口全屏（`applyFsMode`/`enterFsMode`/`exitFsMode`/`toggleFullscreen`、`window.__nemoWinFs`）与空闲淡出（`fsWake`/`pbWake`） |
| `53-streaminfo.js` | 180 | 流信息浮层（`streamInfoRows`/`mediaText`/`renderStreamInfo`/`setStreamInfo`）与图标 5s 淡出（`siWake`） |

拆分口径：`bindAll` 编排者引用各片，各片不反向引用 50（否则 50 ↔ 51 双向依赖会被闸门拦下）；
`toggleMute` 因此归 `51-keys.js`（`handleShortcut` 的 `'m'` 键与音量的静音图标共用）。

一条边界要守住：**`cmds.on` 不进 `bindAll`**。它是「声明本模块支持哪些命令」，
注册瞬间不求值、不碰 DOM，加载时登记才是对的；混进去会让菜单接线测试（运行期口径）
误判成「命令没登记」。

下层要让界面变化时 emit 事实事件，由订阅方统一处理（不再直接调 render*）：

| 事件 | 订阅方 | 动作 |
|---|---|---|
| `sources:reloaded` | 31-sources-ui | `renderGroups + renderList + renderSourceList` |
| `prefs:changed` | 31-sources-ui | `renderGroups + renderList`（收藏/历史变化） |
| `settings:changed` | 20-pwa-boot | `applySettings()`（主题/密度/画质/菜单勾选） |
| `channel:switched` | 31-sources-ui、20-pwa-boot、40-playback | `renderEpg()`、锁屏信息/窄屏收抽屉、`renderSrcSwitch()` |
| `play:requested` | 40-playback | 源域恢复上次频道时请求开播 |
| `playback:failed` | 40-playback | 内嵌内核解码失败后的补救（换线路/提示） |
| `play:firstframe` | 10-mpv-pip → 50-bindings（`bindAll` 订阅 `pbWake`，52-fs） | 原生首帧渲染完成 → 画面内控制条开始 2.6s 淡出倒计时 |
| `ui:toast` | 31-sources-ui | `toast(text)`（下层要提示用户时用，不直接调 UI 函数） |
| `ui:drawerClosed` | 10-mpv-pip | （订阅已退役）原「抽屉收起后恢复画面覆盖层」；层级翻转后 `closeDrawer` 仍 emit，暂无订阅者 |
| `rec:tasksChanged` | 60-rec | `refreshRecDrawer()`（规则增删改后重画录制列表） |
| `book:changed` | 62-book | `renderBookList()`（弹层里删掉一条预约后重画列表） |

### 启动期的两条加载路径：`loadAllSources` 必须单飞

启动时源清单有**两条**触发路径，且都在 `initApp` 链路上：

1. `renderView()` 里 `loadAllSources()` —— **不 await** 的 fire-and-forget；
2. 紧接着 `await restoreLastChannel()`，它看到 `aggLoaded` 还是 false 会再调一次。

原先只有 `aggLoaded` 布尔守卫，可它在函数**末尾**才置位——两次调用都能穿过守卫，
首屏并发跑两轮全量抓取（多源并发 ×2、上千行解析 ×2，结果互相覆盖）。
2026-12-08 改成缓存进行中的 promise（`aggLoading`），第二路直接复用第一路的 promise。

> 通用规则：启动期可能被两条路径调用的加载函数，守卫必须是「进行中的 promise」而不是
> 「完成后的布尔」。布尔只挡第二次**之后**的调用，挡不住同一帧里的并发。

验证这类竞态要注意：**全新 profile 不算数**。没有「上次频道」时 `restoreLastChannel`
会提前 return，竞态根本不触发；必须先写入 `localStorage['nemo-last']` 再二次启动。

另外，`setup*` 函数一律自带 `try-catch` + jslog（契约 `docs/ui-contract.md` §6）：
它们跑在 `initApp` 中途，抛出去会连带后面几个 setup 与首屏渲染全不执行，
表现为「半死界面 + 日志空白」。2026-12-08 已补齐 `setupMobileUI` / `setupExternalButton` /
`setupEpgPanel` / `setupAppUpdate` 四处，并把 `setupUpdateButton` / `setupBooking` 的
catch 补上 jslog（原先只 toast 给用户看，排查时没有任何线索）。

约束由 `tools/test/layers.test.js` 静态守住（越层、重名、`epgListFor` 重复定义都会红），
**文件级双向依赖由 `tools/test/coupling.js` 统计，闸门是 0 对**（2026-12-07 清零）。

清零靠的不是加事件，而是**把放错文件的模块搬回去**——最后一对 `60-rec-book ↔ 70-epg-ai`
的真实病因是两个文件各自躺着对方的东西：

| 错位的东西 | 原位置 | 归位到 | 判据 |
|---|---|---|---|
| EPG 定时录制规则引擎（`loadRecRules`/`recAddRule`/`recRuleTick`/`recCatchupMissed` 等 8 个） | 70 | 60 | 它只认 `recCreate`/`REC_RULES_KEY`/`refreshRecDrawer`，全是录制模块的东西 |
| AI 抽屉开关 + AI 会话持久化 + `AI_CFG_KEY`/`AI_CHAT_KEY`/`AI_SUPPORT` | 60 | 70 | 只有 AI 功能在用，录制模块没必要认识 `aiMsgs` |

搬完后 `60 → 70` 引用归零，`70 → 60` 剩 9 个（AI 要建录制任务/建预约/刷徽标）——**单向、健康**。

同轮修掉两个底层互咬：

- `closeDrawer` 从 60 下沉到 `00-core`。它原实现里调 `mpvCall`（播放器层的），
  下沉后改成「收抽屉 + emit `ui:drawerClosed`」——否则 core 就得反向借上层的 `mpvCall`。
  （原订阅者 10-mpv-pip 的「恢复画面覆盖层」已随层级翻转退役，事件保留、暂无订阅者。）
- `bus` 的异常日志原写死 `nativeBridge.postMessage`，而 `nativeBridge` 定义在 `00-core`，
  于是最底层反过来依赖另一个底层。改成上游注入：core 定义完 `nativeBridge` 后调
  `bus.setLogger(...)`，总线保持零依赖。

### 外部服务端点：`00-config.js`（2026-12-08，同日晚补界面入口）

基础功能依赖的外部服务（一起看的 RTC token 签发）原先硬编码在 `80-watch.js` 里（现拆为 80–84 五个文件），
是个 `http://<公网 IP>:7882`。三个毛病：源码里躺着服务器 IP、明文 HTTP 传 token、
换服务商要改业务文件。

现在集中到 `00-config.js` 一处，**源码零 IP、零域名**：

| 生效顺序 | 来源 | 说明 |
|---|---|---|
| 1（最高） | `localStorage['nemo-endpoints']` | **设置 › 智能 › 高级设置**（`#advWatch` 折叠区）里填的；用户显式操作。键：`watchApi`（一起看服务地址）/ `watchWeb`（一起看网页地址）/ `yspRelay`（央视频中继地址） |
| 2 | `window.NEMO_ENDPOINTS` | 部署默认值，由 `web/config.js`（不入库）或宿主注入 |
| 3（最低） | 空 | 语义 = **功能禁用并提示**，绝不回落到写死的地址 |

**优先级 2026-12-08 晚修订：原来是「注入 > 本地」，反了。**
当时用户在设置面板里改完地址，界面毫无变化——因为部署注入一直压着它，
又是一次静默失效。桌面 App 里用户就是运维，显式操作必须压过默认值。
「清除」的语义是**删掉本地键**（不是存空串），于是回落第 2 层；两层都没有才是真停用。
面板上会显示当前用的是哪一层（用户值 / 部署默认 / 全空），否则用户清完不知道结果。

**为什么必须有界面入口**：第一版只留了「改源码 / 改 localStorage」的口子，
界面上无处可填，用户点一起看只看到一句「未配置」——功能等于不可用。
底层能力有了但用户够不到，和没做是一样的。`tools/smoke/buttons.js` 现在有一条
「在设置面板里填 → 保存 → 立即能用 → 清除 → 重新不可用」的全链路断言守住它。

**边界要守住：这里只放「基础功能」的端点，不放源清单。**
源从哪来（`sources.json` / 用户粘贴的 m3u）和「一起看连哪台服务器」是两件事，
混在一起的结果是换 SFU 要动源导入代码。两者现在互不相干。

`WATCH.api` 是 **getter**，不是加载时快照——原来写成 `api: ENDPOINTS.watchApi`，
加载那刻就把值钉死了，用户在面板改完地址 `WATCH` 还握着旧值，保存等于没保存。

`WATCH.api` 为空时点「一起看」只弹提示、不开抽屉——空抽屉按下去必然失败，
比直接说明「缺哪个端点」糟。`tools/smoke/buttons.js` 的 10 条断言覆盖两种情形（未配 / 已配）、
「填 → 保存 → 立即能用 → 清除 → 重新不可用」全链路，以及 2026-12-20 新增的多键表单
（三个输入共用一个保存按钮，只写有改动的键；少 `http(s)://` 的输入被拦下且不半保存）。

**2026-12-20 扩成三个键（源码最后两处个人地址也移出）**：此前 `04-playurl.js` 网页分支写死个人中继
（`/ysp/<台>.m3u8` → `<个人域名>/akira/relay/ysp-<台>.m3u8`），`82/83/84-watch-*.js` 与 `meeting.html`
写死邀请网页域名、信令 `wss://<个人域名>/lk` 与服务地址。现在：

- `watchApi`：一起看服务地址（必填，缺省＝一起看停用），同 2026-12-08；
- `watchWeb`：邀请链接的网页基址。`watchWebBase()`（`80-watch.js`）= 配置值 → 当前页面是 https 时取
  `location.origin` → 否则空串（邀请只复制房间码）；`watchInviteUrl(code, key)` 拼 `<基址>/?watch=…`；
  `meeting.html` 从查询串 `api` / `web` 接收另两键的值（由 `watchDelegateToMeeting()` 拼进去）；
- `yspRelay`：央视频中继前缀，`resolvePlayUrl` 网页分支只在配置了它时才把 `/ysp/<台>.m3u8`
  （相对或 127.0.0.1 / localhost 绝对形态）映射为 `<前缀>/ysp-<台>.m3u8`，没配原样返回；

网页版信令改写一律同源派生：`wss://<location.host>/lk`（不再写死外部域名）。
原生侧 `src-tauri/src/relay/ysp.rs` 的「远程中继回退」同日整条删除（只走本地换票，拿不到清单回 502
由播放端重试，见该文件头注释）；`tools/smoke/web-relay-map.js` 专门验网页分支的「不配不改写 / 配了才映射」。

> ⚠️ **坑（2026-12-08 当次踩到）**：`00-config.js` 里不许出现任何具体端点的**裸标识符**
> （哪怕是对象键 `{ watchApi: … }` 或 `get watchApi()`）。耦合扫描按标识符判引用，
> 会把它算成对 `80-watch.js` 的引用，当场形成 `00-config ↔ 80-watch` 双向环。
> 本文件只提供机制，键名与显示名一律由调用方传入——它必须保持零出边。

签发服务本身挪到 Serverless 了（`server/livekit-token/`，Cloudflare Worker，零依赖），
自带 HTTPS，原先明文传 token 的问题顺带消失。部署与回填见该目录 README。

### 一起看模块的二次拆分（2026-12-12）

`80-watch.js` 一度是 1,482 行、60 个顶层函数，是全仓唯一没拆的大文件。拆成五个的前提是
**先算函数级依赖矩阵再动刀**，不是按行数切：

| 文件 | 职责 | 依赖方向 |
|---|---|---|
| `80-watch.js` | 状态、会话基础、成员列表、跟随切台、模式、状态条 | 只依赖基础层 |
| `81-watch-media.js` | 远端轨 attach/detach、胶片条、拖拽、说话避让、聚焦、`watchReset` | → 80、83 |
| `82-watch-room.js` | 建房/加入/连接/断开、抽屉入口、会议窗口委托与回接轮询 | → 80、81、83 |
| `83-watch-share.js` | 三种共享入口、麦克风/摄像头、设备自检、邀请、房间 UI | → 80 |
| `84-watch-boot.js` | `setupWatch()` 装配 + 入口调用 | → 80/81/82/83 |

拆完：文件数 32 → 37，单向边 179 → 199，**双向依赖 0 对、强连通分量 0、2–6 节点环 0**，
最大文件 1,482 → 378 行。

两条硬约束（都是动手前算矩阵看出来的，不是拆完回滚）：

1. **`watchConnect` 与 `watchPollMeeting` 必须同文件。** 前者连上后开始轮询，后者发现会议
   窗口关了再调前者回接 —— 拆开就是文件级双向依赖，`coupling.js` 会红。
2. **`84` 必须最后加载。** 入口调用是立即执行的顶层语句；函数声明提升只保证「同名可见」，
   不保证调用时已定义（`watchShare` 之类还是 `undefined`）。装配半途抛错会被 try/catch
   吞掉，表现为「抽屉能开、按钮点了没反应」这类最难查的故障。

顺带清掉的死代码（**拆之前必须先做**，否则同名覆盖会变成加载顺序赌博）：

- `watchStartShare`（61 行，「mpv 渲染帧 → canvas.captureStream → LiveKit」那条链）**零调用**。
  `docs/B-MIGRATION.md` 当时点名的「293 个顶层函数里唯一零引用的一个」就是它，一个月没人发现。
- `watchStopShare` 有**两个**同名函数：一个停「播放器画面共享」（被覆盖，永不执行），
  一个停「屏幕共享」。后者覆盖前者，于是 `WATCH.sharing` 恒为 false，
  `participantConnected` 里那句 `if (WATCH.sharing) watchSendRaw({t:'share'})` 也永远不为真。
- 合计删除 80 行。原生侧的 `WatchFrameBus.swift` 与 `StaticServer` 的 `/watchframe.jpg` 当时
  没一起动（动原生要重新构建并验证解码路径，不该混在拆分里），同日已单独清理：删掉整个
  `WatchFrameBus.swift`、`/watchframe.jpg` 路由、`MpvPlayer` 的换台清帧与每帧发布调用、
  `main.swift` 里 `mpv op=share` 那个已无调用方的开关。清理后重新编译零新增警告，真机
  `health` / `topbar` / `buttons` / `drawer-hidden` 全绿，该路由从 200 变 404。

顶栏命中测试（`sendHeaderControls` / `setupHeaderHitTest`）也一并挪出到
`76-topbar-hittest.js`：它是原生拖动条的配套，与「一起看」零耦合，混在 watch 文件里
只是当年一起改顶栏时顺手写进去的。

> 为什么不用相对路径当默认值：App 内页面是 `http://127.0.0.1`，相对路径只能落在
> 同一个本地服务器上，等于没有配置能力。
> 注意 `crypto.subtle` 只在安全上下文可用，所以**页面本身**必须留在 localhost（详见
> 下文 https 与明文流的取舍）—— https 只能用在服务端点，不能用在承载页面的站上。

### ⚠️ 「双向依赖 0 对」不等于「零环」

`computeBidir()` 只认 `A→B 且 B→A`，**等于只排除 2 节点环**。`A→B→C→A` 照样让
「0 对双向」这个结论听起来很干净，实际是有环的。（2026-12-08 补：这跟
「函数级环文件级看不见」是同一类盲点，同一类错误犯了第二次。）

现在 `coupling.js` 里加了 Tarjan 强连通分量 + 3~6 节点简单环枚举，`layers.test.js`
两条断言：`sccs` 必须为空、`cycles` 必须为空。**加了这条闸门之后第一次跑就抓到
`35 ↔ 31 ↔ 17` 一个三节点环**（`openSourcePanel` 放错文件），当场修掉。

**函数级还得单独看**：同一个文件里 A 调 B、B 又调 A，文件级永远看不见。
`tools/test/fn-coupling.js` 用函数调用图找 2~6 节点的环，白名单当前只允许 3 条，
且每条都必须是「业务上真实的回流」而不是文件边界画错：

| 位置 | 环 | 为什么留 |
|---|---|---|
| 40-playback | `playChannel → startBrowserPlay → nativeFallback → failPlayback → tryNextItemOnFail → playChannel` | 播放失败重试链。重试要拿返回值判断「还有没有下一条线路」，包成事件就把同步变隐式且丢返回值；属播放核心，风险 >> 收益 |

已修掉的三条：`refreshRecDrawer ↔ renderRecList`（实为三节点环
`renderRecList → deleteRuleById → refreshRecDrawer → renderRecList`，改 `rec:tasksChanged`
事件广播后单向）、`playChannel ↔ renderSrcSwitch`（改订阅 `channel:switched`）、
`renderBookGantt → openBookPop → renderBookList → renderBookGantt`（弹层删预约后改
emit `book:changed`，由本文件末尾订阅重画——与录制模块同一套做法）。

### 底层封口

`00-store` / `05-bus` / `00-core` / `01-settings` / `02-channels` / `03-bridge` /
`04-playurl` / `06-sources` 这 8 个文件互相之间可以有单向依赖，
但**一条指向上层的边都不许有**（`layers.test.js` 有专门断言）。
没有这条，「底层」只是「目前恰好没人反过来引用它」。

运行期链路由 `tools/smoke/layer-probe.js`（分层事件）与 `tools/smoke/drawer-probe.js`
（抽屉开关 + 规则 tick + 55 选择器填充 + 62 预约写盘）验证。

## 六、文档索引

- `docs/validation-map.md`：改了什么，最低成本跑什么验证
- `docs/ui-contract.md`：网页 UI 的结构约定（抽屉同构/选中态/响应式降级）
- `docs/nemo-user-manual.md`：面向使用者的完整功能手册（v2.0.0）
- `docs/nemo-test-cases.md`：分层测试用例集（L0a/L0b/L1/L2/L3）
- `docs/verify-nemo.mjs`：静态契约 + 单测层的可执行自检（`node docs/verify-nemo.mjs`）
- `docs/tauri2-migration.md` / `docs/tauri2-capability-map.md` / `docs/tauri2-parity-audit.html`：Tauri 2 迁移记录、能力边界与对等审计
- `docs/B-MIGRATION.md`：B 版前端（Vite + Vue）迁移存档（v1.9.3）
- `.changes/`：发布笔记（每个用户可见改动一份，发版汇总）
