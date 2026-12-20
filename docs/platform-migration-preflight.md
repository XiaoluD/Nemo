# 平台迁移预研（Windows / Linux）

> ⚠️ **2026-12-16 决定：不再支持 Windows / Linux。** 本文降级为历史预研留档，不再作为路线依据；Windows 专属代码、CI runner 与 Windows 图标资产已删除。**2026-12-20 补记**：Windows x64 版随后在 `feat/windows` 分支恢复开发（v2.1.4 起随 Release 附 x64 安装包），本文仍仅作历史留档。

> 状态：预研结论，**未在任何非 macOS 机器上编译或运行过**。
> 所有数字来自本仓库当前代码，可复核；所有"需要验证"的标记都意味着我没有证据，不做猜测。
> 统计时间：2026-12-14。

## 一、结论先行

**可以迁，但不是"改个配置"。** 真正的成本集中在 5 个文件、约 2,600 行原生层代码；
其余 8,600 行（77%）是纯 Rust 跨平台逻辑与网页层，理论上零改动。

**但有一个前提性的技术未知必须先验证**：Windows 下"透明网页层叠在 mpv 画面之上"这个
架构假设是否成立。macOS 靠 `addSubview:positioned:below relativeTo:webview` + 透明窗口
解决；Windows 的 WebView2 是子窗口（HWND），与 mpv 的 `--wid` 嵌入窗口做 z-order 合成
是另一套机制，透明支持也不完整。**这一条不通，整个视觉架构就要改，不能先迁再补。**

## 二、代码面量化

总计 11,287 行 Rust（`src-tauri/src`，不含 `web/` 与 `mac-app/`）。

| 文件 | 行数 | 迁移性质 | 说明 |
|---|---:|---|---|
| `relay/ysp.rs` | 1524 | ✅ 零改动 | 央视频中继，纯 `ureq` + 解析 |
| `relay/ticket.rs` | 463 | ✅ 零改动 | 票务刷新，纯 HTTP |
| `relay/channels.rs` | 103 | ✅ 零改动 | 频道表 |
| `relay/mod.rs` | 176 | ✅ 零改动 | 路由 |
| `recording.rs` | 679 | ✅ 零改动 | **headless mpv + `stream-record`**，不碰 AVFoundation |
| `updater.rs` | 513 | 🟡 小改 | 查版本/校验逻辑可复用；包格式换成 NSIS/MSI |
| `static_server.rs` | 312 | ✅ 零改动 | 纯 `TcpListener` |
| `paths.rs` / `prefs.rs` | 227 | ✅ 零改动 | 目录与 JSON 落盘 |
| `ai.rs` | 102 | ✅ 零改动 | HTTP 代理 |
| `mpv/ffi.rs` | 1473 | ✅ 零改动 | libmpv 的 C ABI 声明，与平台无关 |
| `mpv/mod.rs` | 1536 | 🟡 局部改 | 6 处 `cfg(macos)`，集中在 GL 上下文与视图初始化 |
| `bridge.rs` | 922 | 🟡 局部改 | 8 处 `cfg`，多为 win/pip/rect 等窗口操作 |
| `main.rs` | 475 | 🟡 局部改 | 16 处 `cfg`，标题栏样式、窗口可见性校验 |
| **`mpv/view.rs`** | 900 | 🔴 重写 | 92 处 `objc_msgSend`：建视图、挂进视图树、像素上屏、快照 |
| **`hotkeys.rs`** | 672 | 🔴 重写 | NSEvent 本地监听 + `NSApp sendAction` 转发 ⌘C/⌘V |
| **`menu.rs`** | 484 | 🔴 重写 | 手搓 AppKit 菜单（顶层的 `stripSystemItems` 轮询也依赖 NSMenu） |
| **`mpv/gl.rs`** | 296 | 🔴 重写 | CGL 离屏上下文；Windows 需 WGL/EGL，或换 D3D11 |
| **`remux.rs`** | 430 | 🔴 重写 | `AVAssetExportSession`，macOS 独有 |

**合计需重写 ≈ 2,782 行（24.6%），局部改 ≈ 2,933 行（26.0%），零改动 ≈ 5,572 行（49.4%）。**

网页层（`web/js` 38 个文件、`web/pip.html`、`web/css/overlay.css`）**零改动**：
所有平台差异已经被 `web/js/00-tauri-bridge.js` 这一层垫片吸收。

## 三、平台层对照

| 能力 | macOS 现状 | Windows 方案 | 风险 |
|---|---|---|---|
| **画面与网页的层叠** | `addSubview` below webview + 透明窗口 | WebView2 透明（`AreDefaultBackgroundEnabled=false`）+ mpv `--wid` 子窗口 + `SetWindowPos` z-order | **高**（见第四节） |
| 画面像素上屏 | `CGImage` → `layer.contents` | 需直写 DIB / 或用 D3D11 纹理 + swap chain | 中 |
| 渲染上下文 | CGL + OpenGL 3.2 core + FBO | WGL 或 EGL（OpenGL 路径可复用大半）；mpv 在 Windows 上也可用 `d3d11` ra_ctx | 中 |
| 菜单栏 | AppKit 手搓（为对齐 Swift 版行为） | 改用 Tauri 内置 `Menu`（muda，跨平台），不再手搓 | **低**（反而更省事） |
| 快捷键 | NSEvent 本地监听 + `sendAction` 转发编辑动作 | `RegisterHotKey` / 低级键盘钩子；编辑动作由 WebView2 自己处理 | 中 |
| 全屏 | `set_fullscreen` + `Resized` 读状态 | 同 API 可用 | 低 |
| 画中画 | 第二 `WebviewWindow` + NSView 搬家 | 同 API 可建窗口；但视图搬家用 `SetParent` 换 HWND 父级 | 中 |
| 录制 | headless mpv `stream-record` | **同一套代码直接可用** | 低 |
| ts→mp4 转封装 | `AVAssetExportSession` | 打包一份 `ffmpeg` 走 `-c copy`，或 Media Foundation | 低（工作量小，但要处理许可证与分发） |
| 更新包 | `.app` zip + GitHub release | NSIS / MSI + 同一条版本比对逻辑 | 低 |
| 通知 | `tauri-plugin-notification` | 同 | 零 |
| 开机自启 | 未实现 | `tauri-plugin-autostart` | 零 |

## 四、三个真实风险（按严重度）

### 风险 1（阻断级）：透明网页 + 下层画面的合成

macOS 这条路能成立，是因为 `NSView` 天然支持"子视图层级 + 透明 webview"，mpv 视图是
同一个窗口里的兄弟视图，`below relativeTo:webview` 一行就搞定。

Windows 不一样：WebView2 与 mpv 各自是独立的子窗口（HWND），z-order 用 `SetWindowPos`
调整，而**子窗口不支持真正的 alpha 合成**（`WS_EX_LAYERED` 与子窗口互斥）。
WebView2 的透明依赖 `CoreWebView2Controller` 的 `DefaultBackgroundColor = transparent`，
在 HWND 宿主模式下效果不稳定（这是 WebView2 的已知限制，不是 Tauri 的问题）。

**如果这条不通，备选形态有两条，都不是小改：**

1. **极性反转**：让 mpv 画在上层、网页在下层 —— 那就要求 mpv 输出带 alpha 的画面，
   等于放弃"网页做 UI"的整个红利。
2. **分区布局**：画面占一块独立 HWND，UI 在周围区域（传统播放器形态）。台标等叠加层
   只能用"另一个置顶透明窗口"贴在画面上，回到 Swift 版那种手工摆位。

**必须先用一个最小 PoC 验证**：Tauri 窗口 + WebView2 透明 + 一个彩色 `--wid` 子窗口，
看网页的按钮能不能画在视频上面。这个 PoC 半天可完成，结论决定后面所有排期。

### 风险 2：快捷键语义不同

`hotkeys.rs` 672 行里有相当一部分不是"快捷键"，是 **macOS 特有的 responder chain 兜底**
（删掉「编辑」菜单后 ⌘C/⌘V 会失效，需要手动 `sendAction` 转发）。这段逻辑在 Windows 上
**整体不存在** —— WebView2 的复制粘贴走自己的消息循环。

所以 `hotkeys.rs` 不能"移植"，只能"重写一个更小的版本"。这是好消息，但要调整预期：
Windows 版的键盘层会比 macOS 版小很多，而不是等价。

### 风险 3：字体与 HiDPI 的观感差异

macOS 的 `-apple-system` 字体、窗口圆角、阴影、`backdrop-filter` 在 Windows 上表现不同。
CSS 里已大量使用 `var(--radius-*)` 等变量，改起来不难，但**验收标准会变**：
同一套设计在两端的观感不可能一致，需要一次逐屏核对。

## 五、建议路线

| 阶段 | 内容 | 产出判据 |
|---|---|---|
| **P0** | 合成 PoC：Tauri + 透明 WebView2 + `--wid` 子窗口，验证"网页按钮压在视频上" | 能看见按钮浮在画面上 = 架构成立，继续；否则改布局方案 |
| **P1** | `mpv/gl.rs` 换 WGL/EGL + `view.rs` 重写（像素上屏） | 能出画面、方向正确、4K 不丢帧 |
| **P2** | `menu.rs` 换 Tauri 内置菜单 + 键盘层重写 | 菜单可用、快捷键可用 |
| **P3** | `remux.rs` 换 ffmpeg + `updater.rs` 换包格式 + CI 出包 | 能录、能转、能更新 |
| **P4** | 逐屏核对观感 + 字体/圆角/HiDPI | 视觉验收 |

**P0 不做完，不要动 P1 之后的任何代码。** 一旦合成方案被迫改成"分区布局"，
P1 的 `view.rs` 写法（全窗口铺满 vs 固定矩形）是不一样的。

## 六、不建议做的事

1. **不建议为了跨平台去重构现有 macOS 代码**。现在的 `cfg(macos)` 分支是干净的边界，
   新增 `cfg(windows)` 并行实现即可。把 `view.rs` 提前抽象成 trait，会在只有一种实现时
   就锁死接口 —— 这是最常见的过度设计。
2. **不建议换掉自建 static_server**。官方 `localhost` 插件在 Windows 上同样要处理端口、
   origin 稳定、CORS，自建的那三条理由（稳定 origin 保住 localStorage、中继要改 CORS 头、
   网页零改动）一条都没消失。
3. **不建议给移动端留口子**。本项目重度依赖 mpv 原生视图与桌面窗口模型，iOS/Android
   需要的是另一套播放内核（AVPlayer / ExoPlayer），不是"Tauri 支持移动端"就能覆盖的。
