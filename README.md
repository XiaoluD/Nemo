<p align="center">
  <img src="docs/shots/icon-1024.png" width="104" alt="小丑鱼 Nemo 图标">
</p>

<h1 align="center">小丑鱼 · Nemo</h1>

<p align="center">
  <b>内置 libmpv 的网络电视直播客户端 —— 点开频道，就出画面。</b><br>
  无广告 · 无外链依赖 · 关窗即释放资源
</p>

<p align="center">
  <a href="https://github.com/XiaoluD/Nemo/releases/latest"><img src="https://img.shields.io/github/v/release/XiaoluD/Nemo?style=flat-square&label=release" alt="release"></a>
  <img src="https://img.shields.io/badge/platform-macOS%20(Apple%20Silicon)%20%7C%20Windows%20x64-lightgrey?style=flat-square" alt="platform">
  <a href="LICENSE-NONCOMMERCIAL.md"><img src="https://img.shields.io/badge/license-NNCL--1.0%20%C2%B7%20Non--Commercial-orange?style=flat-square" alt="license"></a>
  <img src="https://img.shields.io/badge/shell-Tauri%202%20%C2%B7%20Rust-orange?style=flat-square" alt="Tauri 2">
</p>

<p align="center">
  <b>简体中文</b> ｜ <a href="#english">English</a>
</p>

<p align="center">
  <img src="docs/shots/main.png" width="880" alt="小丑鱼主界面：左侧频道栏 + 正在播放的画面">
</p>

小丑鱼（Nemo）是一个开箱即用的桌面直播客户端：内嵌 libmpv 播放内核，HLS / FLV / RTMP / MPEG-TS 直连源站，内置「小丑鱼精选」134 条线路 / 去重后 97 个频道，不套浏览器、不挂广告。2.0 起外壳迁移到 Tauri 2（Rust + 系统 WebView），冷启动通常 1–2 秒，安装包约 45 MB。个人使用免费，**禁止商用**。

**目录** · [特性](#特性) · [截图](#截图) · [安装](#安装) · [快捷键](#快捷键) · [技术栈](#技术栈) · [文档](#文档与开发) · [许可](#许可) · [English](#english)

## 特性

| | 能力 | 说明 |
|---|---|---|
| 📺 | **全格式直连** | 内嵌 libmpv，HLS / FLV / RTMP / MPEG-TS 直连源站，VideoToolbox 硬解；央视频线路优先走内置投屏 worker 与本地中继 |
| ⏪ | **7 天回看** | 央视频 17 套支持最近 7 天回看：节目单 / 节目指南点已播节目就能看整档，回看可拖进度条；被掐流时可开「时移直播（实验性）」 |
| 🖼 | **预览栏** | 打开设置、节目指南、一起看、我的任务时，顶栏下多出一条 92px 预览栏：实时画面缩略图、节目进度、音量与暂停控制 |
| 🤖 | **AI 节目管家** | 接入任意 OpenAI 兼容接口（DeepSeek / GLM 等），结合全量节目单推荐；一句话创建预约、录制或切台，点按钮即生效 |
| ⏺ | **定时录制** | 按节目单对齐（±2 分钟掐头去尾），字节级流拷贝零转码，可选 HEVC 硬压，已开播自动补录；录制中防休眠、写盘原子化 |
| ⏰ | **预约播放** | 清单式预约，仅一次 / 每天 / 工作日 / 周末四种重复，到点自动切台，冲突最新优先 |
| 📅 | **节目单（EPG）** | 三源自动合并（fanmingming / 老张 / 112114），单频道时间轴 + 多频道节目指南工作区，支持翻看过去 7 天 |
| 🖥 | **一起看** | 6 位房间码邀请好友，最多 8 人：跟随切台、语音视频、屏幕共享、独立会议窗 |
| 🎨 | **外观系统** | 4 档主题 × 5 套配色 × 3 档明暗正交组合；TV 模式是十尺大预览台，遥控五键可用 |
| ⬆️ | **应用内更新** | 下载、校验、解压、替换全程可见；SHA-256 + Ed25519 签名校验，换包后起不来自动回滚 |
| 🩺 | **日志与诊断** | 播放 / 更新 / 录制失败给出报障码与恢复建议；结构化日志、崩溃现场，可一键导出脱敏诊断包 |

## 截图

| 默认 · 浅色 | 默认 · 深色 |
|---|---|
| <img src="docs/shots/main.png" width="430" alt="默认皮肤 · 浅色"> | <img src="docs/shots/main-dark.png" width="430" alt="默认皮肤 · 深色"> |
| **节目指南 · 多频道时间轴** | **AI 节目管家 · 工作区内嵌** |
| <img src="docs/shots/epg-guide.png" width="430" alt="节目指南"> | <img src="docs/shots/ai.png" width="430" alt="AI 节目管家"> |
| **我的任务 · 预约与录制** | **设置 · 外观** |
| <img src="docs/shots/notify.png" width="430" alt="我的任务"> | <img src="docs/shots/settings-appearance.png" width="430" alt="设置 · 外观"> |

> 视图截图顶部的预览栏（实时缩略图 + 进度 + 音量 / 暂停）为 v2.1.8 新增。

## 安装

### macOS（Apple Silicon · macOS 11+）

1. 到 [Releases](https://github.com/XiaoluD/Nemo/releases/latest) 下载 `nemo-full-arm64.zip`（可对照同名 `.sha256` 校验）。
2. 解压，把「小丑鱼」拖进「应用程序」。
3. **首次打开会被系统拦一次**（安装包为 adhoc 签名，并非损坏）：在「应用程序」里**右键点图标 → 打开 → 再点「打开」**，或执行 `xattr -dr com.apple.quarantine "/Applications/小丑鱼.app"`。

### Windows（x64）

Windows 版在 `feat/windows` 分支维护，自 v2.1.4 起随 Release 提供 `nemo-full-x64-setup.exe`（安装版）与 `nemo-full-x64.zip`（应用内更新包），均附 `.sha256`。

### 应用内更新

设置 › 数据与更新 › 检查更新。macOS 与 Windows 的应用内更新均走阿里云 OSS；安装包通过 SHA-256 与 Ed25519 签名校验才替换，换包后 45 秒内起不来自动回滚到原版本。升级只替换程序本身，不碰 `user-prefs.json` 里的设置与收藏。

## 快捷键

| 按键 | 作用 | 按键 | 作用 |
|---|---|---|---|
| `空格` | 暂停 | `E` | 节目单 |
| `↑` `↓` | 切台 | `⇧⌘G` | 节目指南 |
| `←` `→` | 音量 | `⇧⌘A` | AI 管家 |
| `M` | 静音 | `⇧⌘B` | 预约 |
| `F` | 全屏（或双击画面） | `⇧⌘T` | 录制 |
| `R` | 重试 | `⇧⌘W` | 一起看 |
| `Esc` | 关抽屉 / 退全屏 | `⇧⌘P` | 画中画 |
| `⌘,` | 设置 | `⇧⌘D` | 收藏 |

## 技术栈

- **外壳**：Tauri 2（Rust）+ 系统 WebView，透明网页层下方垫原生 mpv 视图；整页视图打开时再挂一块只读镜像视图供预览栏取实时画面
- **内核**：libmpv（GL GPU 优先，软件渲染回退）
- **界面**：经典 JavaScript（`web/`，零运行时依赖）+ Vue 主题源（`web-next/`，构建产物 vendor 进仓库）
- **内置源**：小丑鱼精选 134 条线路 / 去重后 97 个频道；央视频投屏 worker（`web/cast/worker.py`）+ 本地中继，长江云线路由原生按主机下发 Referer
- **更新**：阿里云 OSS 版本清单 + SHA-256 + Ed25519 签名校验

## 文档与开发

| 文档 | 内容 |
|---|---|
| [docs/nemo-user-manual.md](docs/nemo-user-manual.md) | 完整用户手册（安装、功能、设置、FAQ） |
| [docs/architecture.md](docs/architecture.md) | 架构与关键约束 |
| [docs/ui-contract.md](docs/ui-contract.md) | UI 契约 |
| [CHANGELOG.md](CHANGELOG.md) | 更新日志 |
| [AGENTS.md](AGENTS.md) | 协作者 / AI 入口：必读清单与验证命令 |

```bash
bash tools/test/run.sh                         # 单测 + 契约闸门（约 1 秒，Node ≥ 22）
bash scripts/package-macos.sh <version>        # macOS 发版
```

## 许可

本项目以 **[小丑鱼 Nemo 非商业许可 1.0（NNCL-1.0）](LICENSE-NONCOMMERCIAL.md)** 发布：

- ✅ **允许**：个人学习、自用、家庭使用、教学科研、公益非营利使用；修改后非商业分享（须署名并沿用同一许可）
- ❌ **禁止**：任何商业用途 —— 售卖、捆绑、预装、SaaS 托管、广告变现、企业内部生产经营使用等
- 💼 **商业授权**：须事先取得作者书面授权，请到 [@XiaoluD](https://github.com/XiaoluD) 提交标题含「商业授权」的 Issue
- 📦 **随包第三方组件**（libmpv、FFmpeg 等）依其各自许可分发，发版包内附 `THIRD-PARTY.txt` 与 `licenses/GPL-2.0.txt`（见 [`licenses/`](licenses/README.md)）

---

<a id="english"></a>

## English

**Nemo** is a desktop live-TV client with an embedded **libmpv** core — pick a channel and the picture shows up. No ads, no browser wrapper, resources released the moment you close the window. 99 channels / 134 lines are bundled out of the box. Since 2.0 the shell is Tauri 2 (Rust + system WebView); cold start takes 1–2 s and the package is about 45 MB. Free for personal use, **commercial use prohibited**.

### Highlights

| | Feature | Notes |
|---|---|---|
| 📺 | **Direct playback** | libmpv core, HLS / FLV / RTMP / MPEG-TS straight from the source, VideoToolbox decoding |
| ⏪ | **7-day catch-up** | 17 CCTV (央视频) channels replay the last 7 days straight from the guide, with a draggable seek bar; experimental timeshift when live streams get cut off |
| 🖼 | **Preview bar** | A 92 px bar sits under the top bar in Settings / Guide / Watch together / Tasks: live thumbnail, programme progress, volume and pause |
| 🤖 | **AI assistant** | Any OpenAI-compatible endpoint; recommend, book, record or switch channels from one sentence |
| ⏺ | **Scheduled recording** | Aligned to the guide (±2 min), stream-copy with zero transcoding, optional HEVC compression |
| ⏰ | **Scheduled viewing** | List-based bookings, four repeat modes, switches channels on time, latest wins on conflict |
| 📅 | **EPG** | Three guide sources merged automatically; single-channel timeline + multi-channel guide workspace, seven days back |
| 🖥 | **Watch together** | 6-digit room code, up to 8 people, synchronized switching, voice/video and screen sharing |
| 🎨 | **Themes** | 4 themes × 5 palettes × 3 brightness modes; TV layout with 5-key remote control |
| ⬆️ | **In-app updates** | Visible download / verify / install progress, SHA-256 + Ed25519 signature checks, automatic rollback |
| 🩺 | **Logs & diagnostics** | Error cards with a report code and recovery actions; structured logs, crash records and a redacted diagnostic bundle export |

### Install

| Platform | Requirements | Asset |
|---|---|---|
| macOS | Apple Silicon · macOS 11+ | `nemo-full-arm64.zip` (unzip and run) |
| Windows | x64 · v2.1.4+ (`feat/windows` branch) | `nemo-full-x64-setup.exe` (installer) / `nemo-full-x64.zip` (update package) |

**First launch on macOS**: the build is ad-hoc signed and Gatekeeper blocks it once (not corruption). Right-click the app → Open → Open, or run `xattr -dr com.apple.quarantine "/Applications/小丑鱼.app"`. Every asset ships with a `.sha256`. In-app updates go through Aliyun OSS, verify SHA-256 and an Ed25519 signature, and roll back automatically on failure.

### Shortcuts

`Space` pause · `↑↓` channel · `←→` volume · `M` mute · `F` fullscreen · `R` retry · `E` guide · `Esc` close · `⇧⌘G` program guide · `⇧⌘A` AI · `⇧⌘B` booking · `⇧⌘T` record · `⇧⌘D` favourites · `⇧⌘P` PiP · `⇧⌘W` watch together · `⌘,` settings

### License

Released under the **[Nemo Non-Commercial License 1.0 (NNCL-1.0)](LICENSE-NONCOMMERCIAL.md)**: free for personal, educational, research and non-profit use; **commercial use is prohibited** without the author's prior written permission. Contact [@XiaoluD](https://github.com/XiaoluD) for a commercial license.
