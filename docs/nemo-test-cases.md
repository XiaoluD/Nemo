# 小丑鱼（Nemo）· 完整测试用例

> **被测版本**：v2.1.1（2026-12-17）
> **编写日期**：2026-12-17（v2.1.1 口径：菜单栏 V2、TV 换主题与退出确认；含 v2.1.0 改名迁移 / 双轨导航 / 设置 V2 / 节目指南工作区）
> **配套自检**：`docs/verify-nemo.mjs`（静态契约 + 项目单测层，28 项检查：27 通过 + 1 条件跳过，约 2 秒）
> **用途**：改动后按本表逐层验收；AI 助手每次改 `web/`、`src-tauri/`、`web-next/`、构建脚本后，至少跑完 **L0 + L1 自动化层**，涉及原生 / 真机能力再补 L2。

---

## 0. 分层与记号

| 层 | 名称 | 怎么跑 | 依赖 | 耗时 |
|---|---|---|---|---|
| **L0a** | 仓库契约静态自检 | `node docs/verify-nemo.mjs` | Node ≥18 | ~2 秒 |
| **L0b** | 单测 + 分层耦合闸门 | `bash tools/test/run.sh` | Node（固定 TZ=Asia/Shanghai） | ~1 秒 |
| **L1** | 浏览器页面契约冒烟 | `npm i --no-save playwright-core` → `bash tools/smoke/run-web.sh` | 系统 Chrome / Chromium；**必须在 macOS** | ~4 分钟 |
| **L2** | 真机壳冒烟 | `bash tools/smoke/tauri-shell.sh [--hotkey-test] [--rec-probe] [--fs-probe] [--play-probe]` | Rust + tauri CLI + mpv 依赖；macOS | 数分钟 |
| **L3** | 人工验收 | 真机按用例操作 | 安装包 / 网络 / 上游源 | 按需 |

**用例优先级**：`P0` 阻断级（核心路径 / 发版必验）· `P1` 主要功能 · `P2` 边界与体验。
**执行状态**：`PASS` / `FAIL` / `SKIP`（环境或依赖不具备）/ `BLOCKED`（前置未满足）。
**编号规则**：`TC-<模块>-<序号>`。**自动化**列中 `自检 A1` 等指 `docs/verify-nemo.mjs` 的检查项，`run-web.sh — xxx` 指项目自带冒烟脚本，`人工` 表示 L3 手工执行。

> ⚠️ 通用前置
> 1. 所有命令从仓库根目录执行；L1 不依赖原生壳（`03-bridge.js` 有浏览器分支）。
> 2. **端口被占要换不要硬测**：`PORT=39198 bash tools/smoke/run-web.sh`；L2 固定 39107，被占直接失败。
> 3. 不绑绝对像素、不跨平台比视觉基线；`--write` 重采基线只在**故意改视觉**时使用。
> 4. 涉及真实网络/上游频道的用例（可选流、更新源、一起看端点、AI 接口）标注了「联网」，无网络记 `SKIP` 而非 `FAIL`。

---

## 1. 自动化映射速查

| 自动化来源 | 覆盖内容 | 对应本表用例 |
|---|---|---|
| `自检 A1–A4` | 产品身份 / 版本与 tag / GPL / 发版资产口径（主资产 + 旧名副本） | TC-ENV-01、TC-REL-01、TC-REL-02 |
| `自检 B1–B5` | 脚本清单一一对应、JS 语法、挂载锚点、静态资源、Vue 产物 | TC-UI-01、TC-BOOT-03 |
| `自检 C1–C9` | 设置 7 页签（SET-V2）、⌘ 键表 19 条、AI 预设、EPG 三源/62 台、默认值、端点不硬编码、内置源、录制默认目录、改名迁移（存储键 + 旧 bundle 数据接管） | TC-SET-01、TC-HK-03、TC-AI-01、TC-EPG-01、TC-SET-02、TC-WATCH-01、TC-CH-01、TC-REC-06、TC-ENV-10、TC-ENV-11 |
| `自检 D1–D4` | 单测 169 例、冒烟清单 33 项、依赖探测、CI 平台 | TC-REL-05、TC-REL-06 |
| `自检 E1–E6` | 无凭据泄漏、敏感文件未跟踪、文档齐全、CHANGELOG 顶层、README 关键说明、交付记录 | TC-REL-03、TC-REL-04 |
| `run-web.sh` 33 项 | 见 §2 清单（28 项页面契约 + 5 项视觉快照：health / buttons / topbar / sidebar / stage / playbar-click / drawers / chan-card / ai-protocol / guide-workspace / book-tick / playback-failover / rec-bridge / stream-info / rail-manage / layout-themes / tv-mode / responsive / contrast / focus-ring / 5 面视觉快照） | 各模块自动列已标注 |
| `tools/smoke/tauri-shell.sh` | L2 真机构建上屏、端口、tick.log、`--hotkey-test`、`--rec-probe` 等 | TC-BOOT、TC-HK、TC-REC-05/07 |

---

## 2. 项目自带冒烟清单（L1，33 项）

`bash tools/smoke/run-web.sh --list` 输出（28 项页面契约 + 5 项视觉快照），均为无头 Chrome + 本地静态服务：

`health` · `app-update` · `update-dialog` · `buttons` · `topbar` · `topbar-style` · `sidebar` · `sidebar-race` · `stage` · `playbar-click` · `fullscreen-native` · `drawers-shape` · `drawer-hidden` · `drawer-probe` · `layer-probe` · `chan-card` · `ai-protocol` · `guide-workspace` · `book-tick` · `playback-failover` · `rec-bridge` · `stream-info` · `rail-manage` · `layout-themes` · `tv-mode` · `responsive` · `contrast --deep` · `focus-ring --deep` · `face-style --face rail` · `face-style --face now` · `face-style --face drawers` · `face-style --face stage` · `face-style --face chrome`

- `SMOKE_VISUAL=0`：跳过 5 项 `face-style` 视觉快照（CI 口径，同一台机器上才可比的基线）。
- 视觉相关改动（`web-next/src/theme/theme.css`）：必须重跑 `contrast --deep` + `focus-ring --deep` + 5 面快照，并做 `--inject sabotage.css` 反证（闸门能变红）。
- 改 `web-next/` 任何源后必须 `cd web-next && npm run build:all` 并提交产物 + `web/vendor/b-manifest.json`（5 个产物的新鲜度由 `tools/test/b-vendor-fresh.test.js` 的 sha256 清单守住，CI 无 `node_modules` 也判）。

---

## 3. 用例明细

### 3.1 安装、启动与冷启动（TC-ENV / TC-BOOT）

| 编号 | P | 前置与步骤 | 期望结果 | 自动化 |
|---|---|---|---|---|
| TC-ENV-01 | P0 | 查看仓库根 `src-tauri/tauri.conf.json`、`README.md` | `productName=小丑鱼`、`identifier=top.wusi321.nemo`、版本号 semver 且与 `git tag` 的 `v<ver>` 一致；仓库许可为 NNCL-1.0（`LICENSE-NONCOMMERCIAL.md`，非商业）| 自检 A1–A3 |
| TC-ENV-02 | P0 | 下载 `nemo-full-arm64.zip`，算 SHA-256 并对照同名 `.sha256` | 哈希与 `.sha256` 文件一致；文件非空；v2.1.3 起 Release 不再附旧名兼容副本 | 自检 A4（口径）+ 人工（L3 下载） |
| TC-ENV-03 | P0 | macOS 新机首次双击「小丑鱼.app」→ 按提示被拦 → 右键 → 打开 → 再点打开 | 系统提示「无法验证开发者」属 adhoc 签名预期；右键流程后成功启动；`xattr -dr com.apple.quarantine` 方案同样有效 | 人工（L3） |
| TC-ENV-04 | P1 | 解压后 `Contents/` 检查 | 存在 `Resources/web/`、`Frameworks/libmpv*.dylib`（含依赖链）、`Resources/LICENSE-NONCOMMERCIAL.md`、`Resources/THIRD-PARTY.txt`、`Resources/licenses/GPL-2.0.txt`；`THIRD-PARTY.txt` 写明自有代码按 NNCL-1.0、第三方组件依其各自许可；`codesign --verify --deep --strict` 通过 | 人工（L3，发版包） |
| TC-ENV-05 | P1 | 结束进程后冷启动（⌘Q 再开），录屏 / 观察窗口 | 1–2.4s 内显示启动页（标记 + 2px 循环光条 + 一行小字）；首帧上屏后约 180ms 淡出并从 DOM 移除；超过 2.6s 必有兜底，不永久锁死 | 人工（L3） |
| TC-ENV-06 | P2 | 应用已运行状态下 cmd+tab 切回 / 再点 Dock，不退出 | 启动页不重播；画面直接可用 | 人工（L3） |
| TC-ENV-07 | P1 | 首次启动后检查 `~/Library/Application Support/top.wusi321.nemo/` 与 `playlists/` | 目录自动创建；含 `user-prefs.json`（或首次写入后生成）、`tick.log` 等；不出现要求用户手动建目录 | 人工（L3） |
| TC-ENV-08 | P2 | 准备旧版数据 `~/Library/Application Support/IPTVWeb/playlists/user-prefs.json`，清空新目录后首次启动新版 | 新目录 `playlists/` 出现复制过来的旧数据 + `.legacy-adopted` 标记；收藏/设置保留 | 人工（L3） |
| TC-ENV-09 | P2 | 新目录已有数据时再启动（旧目录同时存在旧配置） | 不覆盖新目录；`.legacy-adopted` 记录 skipped | 人工（L3） |
| TC-ENV-10 | P0 | 准备旧标识数据 `~/Library/Application Support/top.wusi321.kaitai/`（含 `playlists/user-prefs.json`）与 `~/Library/WebKit/top.wusi321.kaitai/`，删掉新目录后首次启动「小丑鱼.app」 | 启动时（`paths::adopt_legacy_data_home`，在 `tauri::Builder` 之前）把旧数据文件**只补缺失不覆盖**复制到 `top.wusi321.nemo/` 并写 `.legacy-adopted-nemo`；新 WebKit 目录无 `WebsiteData` 时整体复制旧目录；旧目录原样保留；新目录已有值不被旧值覆盖 | 自检 C9 + 人工（L3） |
| TC-ENV-11 | P0 | 用旧版（`kaitai-*` 键）留下 localStorage（收藏 / 设置 / 预约 / `__kaitai_current`），升级后首次启动新版 | `LEGACY_STORE_KEYS` 把旧键值一次性复制到对应 `nemo-*` 键；新键已有值时不覆盖；旧键保留；收藏 / 设置 / 当前频道原样可用 | 自检 C9 + 单测 `storage-contract` + 人工（L3） |
| TC-BOOT-01 | P0 | `web/index.html` 与 `web/js/*.js` 对照 | 52 个脚本全部被 `index.html` 引用、无重复、无缺失；52 个 `node --check` 通过 | 自检 B1、B2 |
| TC-BOOT-02 | P0 | 检查 `index.html` 挂载锚点与遮罩 | `topbar/rail/screen/nowbar/updStrip/updDlg/settingsScrim/notifyScrim/aiScrim/epgGridScrim/watchScrim/watchBar` 12 个 id 均在；54 个本地静态引用全部存在 | 自检 B3、B4 |
| TC-BOOT-03 | P1 | 检查 `web/vendor/` 五份 Vue 产物 | `b-drawers.js`（≈35KB）、`b-sidebar.js`、`b-stage.js`、`b-topbar.js`、`b-theme.css` 均存在且非空 | 自检 B5 |
| TC-BOOT-04 | P0 | 启动后无 JS pageerror、标题正确、频道列表已出现 | `run-web.sh — health` 全绿（浏览器层） | L1 `health` |
| TC-BOOT-05 | P0 | 启动应用后检查版本与标题 | 窗口标题「小丑鱼」；`设置 › 关于` 徽记「鱼」、名称「小丑鱼 · Nemo」、版本详情显示当前版本号 | 人工（L3） |
| TC-BOOT-06 | P1 | 对比旧版安装（`/Applications/摸鱼台.app`）与新包安装路径 | 新包装到 `/Applications/小丑鱼.app`；旧名应用内升级时换包脚本从旧名 `.app` 迁到新名并清理旧 `.app` | 单测 `updater::swap_script_handles_renamed_bundle` + 人工（L3） |

### 3.2 界面、侧栏与导航（TC-UI）

| 编号 | P | 前置与步骤 | 期望结果 | 自动化 |
|---|---|---|---|---|
| TC-UI-01 | P1 | 打开页面，检查顶栏、图标轨与侧栏结构 | 顶栏只有品牌（影院布局多返回键）；≥961px 左侧常驻 64px 图标轨（频道库 ｜ 收藏 · 最近 ｜ 指南 · 一起看 · 提醒，设置沉底）；侧栏含图钉 / 明暗 / 铃铛、收藏 / 最近观看、分类下拉、列表 / 网格、频道标题 + 刷新、搜索框（**不再有 AI 星芒键**）、频道列表、页脚计数 + 一起看 + 设置 | L1 `topbar` `sidebar` `sidebar-race` |
| TC-UI-02 | P1 | 拖动侧栏右缘到极限；双击拖柄；收起再展开 | 宽度限制在 220–460px；双击复位 300px；收起状态重开应用仍保持 | L1 `rail-manage` |
| TC-UI-03 | P1 | 窗口宽度缩到 ≤960px（含 ≤ 移动端布局） | 侧栏回落 236px 断点、图标轨隐藏、布局不溢出、搜索框锚点仍可用、无横向滚动条 | L1 `responsive` |
| TC-UI-04 | P1 | 分类行切到「网格」，重开应用 | 网格为无边框文字网格（台标在上，台名在下）；`chanView` 持久化；切回列表相同 | L1 `chan-card` `sidebar` |
| TC-UI-05 | P2 | 分类行选各分类；选「全部频道」 | 下拉选项 = 真实分类（有内容的分类）+ 全部频道；分类数字随「只看收藏」同步过滤；当前分类为 0 时自动跳到有内容分类 | L1 `sidebar` |
| TC-UI-06 | P2 | 点收藏 / 最近观看快捷图标 | 两个入口分别显示已收藏台、按历史时间倒序的收视记录，数量与模型一致 | L1 `sidebar` |
| TC-UI-07 | P0 | 依次打开设置 / 我的任务 / 节目指南 / 一起看视图，再逐个关闭；再打开后按 Esc；点遮罩 | 同一时间只有一个抽屉 / 视图在最上；× / Esc / 点遮罩 / 返回播放均能关闭当前视图；关后页面恢复可点（`drawer-hidden` 覆盖「删掉全局兜底后仍藏得住」） | L1 `drawers-shape` `drawer-hidden` `drawer-probe` |
| TC-UI-08 | P0 | 各抽屉 / 视图打开时观察画面层 / 点击穿透 | 抽屉与浮层盖住画面；`#screen` 内控件（流信息面板等）不被误触穿透为暂停 | L1 `layer-probe` `stage` |
| TC-UI-09 | P1 | 键盘焦点 Tab 遍历图标轨、顶栏、侧栏、视图按钮 | 所有可交互元素有可见焦点环，焦点环不被裁剪；禁用项不可聚焦 | L1 `focus-ring --deep` |
| TC-UI-10 | P2 | 浅 / 深色下抽查主要文本与背景对比度 | 满足 WCAG AA；无「浅色文字落浅色底」；`contrast --deep` 全绿 | L1 `contrast --deep` |
| TC-UI-11 | P0 | 原生主题 ≥961px 观察左侧 64px 图标轨；逐一点图标 | 顺序为 频道库 ｜ 收藏 · 最近 ｜ 指南 · 一起看 · 提醒，设置钉在底边；点击转发到对应功能（收藏 / 最近再次点击已激活项且频道栏可见 → 收频道栏）；≤960px 或影院主题不显示轨道 | L1 `sidebar` `rail-manage` + 人工（L3） |
| TC-UI-12 | P1 | 点侧栏顶部图钉取消钉住 → 点频道栏以外空白；再点图钉钉住 | 取消钉住后点空白频道栏自动收起；钉住（默认）时常驻不收；重开应用保持 | 人工（L3） |
| TC-UI-13 | P1 | 看 macOS 顶部菜单栏：依次展开 小丑鱼 / 播放 / 任务 / 外观 / 高级 / 关于；在 外观 › 主题 切到 TV、配色切到青瓷，在 任务 › 录制默认时长 选 30 分钟，点 播放 › 源管理… 与 关于 › 键盘快捷键… | 顶层 6 组顺序为 小丑鱼 / 播放 / 任务 / 外观 / 高级 / 关于（外观在高级前；无「频道」「显示」独立顶层）；关于 › 关于小丑鱼 弹窗顶部显示小丑鱼图标（非系统通用图标）；主题 4 档 / 配色 5 档 / 明暗 3 档 / 默认时长 4 档 / 开播提醒 3 档当前项带 ✓，切换后界面与设置页同步生效；各「…设置…」打开设置并切到对应分类（外观 / 播放与频道 / 录制与预约 / 智能 / 快捷键）；数据与更新（导入配置、恢复全部默认）不出现在菜单里 | L2 `--menu-test` + 人工（L3） |

### 3.3 播放与画面浮层（TC-PLAY）

| 编号 | P | 前置与步骤 | 期望结果 | 自动化 |
|---|---|---|---|---|
| TC-PLAY-01 | P0 | 启动 App，点任一频道 | 自动开播出画面；信息条显示台名、节目名；列表高亮当前台 | L2 `tauri-shell.sh` + 人工 |
| TC-PLAY-02 | P1 | `↑` / `↓` 切台；连按数字 `1`→`3` | 逐台切换；数字连按命中 CCTV13（台号自然序） | 人工（L2/L3） |
| TC-PLAY-03 | P0 | 空格 / ⌘P 暂停再继续；鼠标点控制条暂停键一次 | 画面暂停与恢复；信息条/控制条状态同步；**一次点击只切换一次**（不得出现暂停后立刻恢复） | L1 `playbar-click` + 人工（L3） |
| TC-PLAY-04 | P1 | `←`/`→`、⌘=/⌘-、`M` | 音量每次 ±5 并显示提示；静音切换生效且图标状态一致 | 人工（L3） |
| TC-PLAY-05 | P1 | 打开控制条画质菜单切换各档；对比 `设置 › 播放与频道 › 画质增强` 三档 | 控制条与设置面板是同一 `settings.hq`；切换即时生效并持久化 | L2 `--play-probe` + 人工 |
| TC-PLAY-06 | P2 | 对同名多线路频道换线 | 同名线路聚合，一键换线后播放新线路，不丢当前台 | L1 `playback-failover` + 人工 |
| TC-PLAY-07 | P1 | 打开「设置 › 播放与频道 › 高级设置」关闭硬件解码，重启播放 | `hwdec=false` 生效；再打开恢复硬解；可规避个别源解码崩溃 | 人工（L3） |
| TC-PLAY-08 | P0 | 播放中按 `R` / ⇧⌘R；注入坏流（若可） | 正常流无感重试；失败流走失败态并可重试，不整窗卡死 | L1 `playback-failover` + 人工 |
| TC-PLAY-09 | P0 | 双击画面或 `F` / ⌃⌘F 进全屏，`Esc` 退出 | 全屏进出正常；退出后窗口尺寸/位置恢复；非全屏下 `Esc` 不误触发 | L2 `--fs-probe` + 人工 |
| TC-PLAY-10 | P0 | ⇧⌘P 开画中画；拖动小窗；双击小窗；再按 Esc | 小窗置顶可拖动；主窗台标/静音提示收起；双击或 Esc 回主窗并恢复提示 | 人工（L3） |
| TC-PLAY-11 | P1 | 没有 libmpv 的机器启动（或 `VARIANT=lite` 等效） | 应用仍可启动，退化为外部播放器形态（不崩溃、按钮可用） | 人工（L3） |
| TC-PLAY-12 | P0 | 点画面右上角流信息图标 | 显示封装协议、内核、分辨率/编码/位深/帧率/码率、已播与缓冲时长、是否经中继、完整播放地址；点面板不会穿透成暂停 | L1 `stream-info` |
| TC-PLAY-13 | P1 | 播放不同频道（央视 / 卫视 / 无台标源） | 右上角显示对应台标水印（半透明、不挡点击）；换台跟着换；无图不显示灰块 | 人工（L3） |
| TC-PLAY-14 | P2 | 播放节目名较长的频道 | 信息条节目名走马灯滚动；信息条高度不被右侧控件数量撑跳 | L1 `stage` |
| TC-PLAY-15 | P2 | 央视频线路瞬时故障（弱网 / 断流模拟） | 自动换票重连；重连失败透出中继真实原因并可重试 | 人工（L3，联网） |

### 3.4 频道、播放源、搜索与收藏（TC-CH）

| 编号 | P | 前置与步骤 | 期望结果 | 自动化 |
|---|---|---|---|---|
| TC-CH-01 | P0 | 查看 `web/sources.json`、`web/playlists/cctv.m3u` | 内置源仅「央视」且 `builtin:true`、无远程 `url`、清单文件存在；`cctv.m3u` 62 台（30 央视频 + 32 卫视） | 自检 C7、C4 |
| TC-CH-02 | P1 | 打开 `设置 › 播放与频道 › 高级设置 › 播放源` 源列表 | 显示内置源（频道数、启用开关、只读）+ 自定义源（启用开关、删除键）；切换状态即时生效并保存 | L1 `health` 相关 + 人工 |
| TC-CH-03 | P1 | 添加自定义源：填名称（≤24 字）+ 合法 m3u 链接 → 添加（联网） | 源出现在列表；分类来自 `group-title` 且排序靠前；频道可切台播放；落盘 `sources-local.json` + `custom-*.m3u` | 人工（L3，联网） |
| TC-CH-04 | P2 | 添加非法输入：空名称 / 非 http(s) 链接 / 超长名称 | 前端拒绝并给明确提示；不产生半条源记录 | 人工（L3） |
| TC-CH-05 | P2 | 停用内置源后再启用；删除自定义源 | 停用后频道与 EPG 聚合即时扣除；删除需两次点击确认，取消则保留 | 人工（L3） |
| TC-CH-06 | P0 | 点侧栏「频道」行刷新键（或 `设置 › 播放与频道 › 高级设置 › 立即更新`，联网） | 重新拉取清单并实测筛选；进度显示在侧栏底部；成功后频道数更新并落盘 | 人工（L3，联网） |
| TC-CH-07 | P1 | 点频道行星标收藏 / 取消；按 ⇧⌘D | 星标状态与计数同步；收藏置顶；重开应用保留 | L1 `sidebar` + 人工 |
| TC-CH-08 | P2 | 打开「只看收藏」 | 所有分类只显示收藏台；计数跟着过滤；没有收藏时显示空态且不崩 | L1 `sidebar`（可选）+ 人工 |
| TC-CH-09 | P1 | 搜索框输入频道关键词，再输入节目关键词 | 频道名命中列出频道；节目名命中显示「正在播/即将播 + 开播时间 + 节目名」；计数行给「频道 N · 节目匹配 M」；清空恢复 | L1 `sidebar` + 人工（联网 EPG） |
| TC-CH-10 | P2 | 开启「频道按名称排序」再关闭 | 开启后按名称排序；关闭恢复清单原始顺序（央视台号自然序） | 人工（L3） |
| TC-CH-11 | P2 | 连续观看多个频道后点「最近观看」 | 按历史倒序显示，点条目可重新播放；`只看收藏` 下计数同步过滤 | 人工（L3） |

### 3.5 节目单 EPG（TC-EPG）

| 编号 | P | 前置与步骤 | 期望结果 | 自动化 |
|---|---|---|---|---|
| TC-EPG-01 | P0 | 检查 `cctv.m3u` 首行与 `33-epg-domain.js` | 清单头 `x-tvg-url` 含 3 个源（fanmingming / 老张 / 112114 镜像）；代码含 `EPG_FALLBACK_URL`（fanmingming 兜底）；最多取 4 个地址 | 自检 C4 |
| TC-EPG-02 | P0 | 启动 App（联网）播放一个央视台，查看节目单 | 30 分钟内拉取并解析成功；单频道全天横向时间轴有节目标题；当前节目高亮 | 人工（L3，联网） |
| TC-EPG-03 | P1 | 鼠标悬停节目块，分别悬停过去 / 当前 / 未来节目 | 出现快捷图标（预约 / 录制 / 回看等）；点击行为符合节目时段（过去回看、当前切台、未来预约/录制） | 人工（L3） |
| TC-EPG-04 | P1 | 点过去节目触发回看（源支持 catchup 时） | 回看地址正确并可播放；源不支持时给出不可用提示而非黑屏卡死 | 人工（L3，联网） |
| TC-EPG-05 | P0 | ⇧⌘G / 图标轨「指南」打开节目指南 | 工作区形态停靠在顶栏下、频道栏（或图标轨）右侧（不再全屏遮罩，视频继续播）；多频道时间轴：台标 + 序号 + 红色「正在播放」线贯穿全表；头部有日期导航 / 分类下拉 / 今天·明天 / 缩放 / 现在 / AI 栏开关 / 关闭；再次点入口或 Esc /「‹ 返回播放」回到播放界面 | L1 `guide-workspace` + 人工 |
| TC-EPG-06 | P1 | 断网 / 屏蔽某一 EPG 源后启动 | 其余源补齐；只剩 fanmingming 时节目单仍可用；30 分钟缓存过期后重拉 | 人工（L3） |
| TC-EPG-07 | P1 | 在节目单 / 节目指南点一个未来节目行 | 预约表单自动填入开播时间（含节目名与时长）；提交后出现在预约清单（「我的任务」视图，无甘特图） | 人工（L3，联网） |
| TC-EPG-08 | P2 | 观察 EPG 缓存行为：30 分钟内重复切台 | 不重复发起 EPG 网络请求；内存缓存命中 | 人工（抓包/日志） |
| TC-EPG-09 | P0 | 在节目指南点选正在播 / 未开播 / 已播完的节目；再点同一档 | 左下角悬浮详情条显示 标题 / 频道 · 起止时间 · 状态；正在播 →「切台」+「录制」；未开播 →「预约」+「录制」；已播完 →「回看」；再点同一档收起，重绘不自动弹回 | L1 `guide-workspace` + 人工 |
| TC-EPG-10 | P1 | 节目指南时间轴观察宽块与窄块；看第一排「正在播」块 | 宽块左起 11px 起播时间 + 标题，窄块只留标题（不被挤没）；正在播块底边 2px 播放进度；下一档块 2px 淡轨；直播标 / 快捷图标只在宽块（>120px）出现；已预约块带「约」角标；≤60 行有上限提示 | L1 `guide-workspace` `layout-themes` + 人工 |
| TC-EPG-11 | P1 | 节目指南左侧 AI 栏：拖右缘调宽、双击折叠；折叠后点左缘 30px 展开竖条；点头部折叠键 | 拖拽改宽 240–680px 且 ≤ 工作区 60%，松手写入并保持；折叠后左缘出现星芒图标 + 竖排「AI 管家」竖条，点一下按上次宽度展开；头部 41px 单行与右侧「频道 / 时间」表头对齐 | L1 `guide-workspace` + 人工 |
| TC-EPG-12 | P1 | 节目指南头部最左「‹ 返回播放」；头部 AI 状态显示 | 点「返回播放」切回播放界面（同 Esc）；AI 标题右侧显示「在线 / 未配置」（不再在标题下方） | L1 `guide-workspace` + 人工 |
| TC-EPG-13 | P1 | 五套配色 × 浅 / 深下查看节目单与频道列表 | 节目单「正在播」块、直播标、时间线、进度条与频道卡微染全部跟随当前配色（石墨冷钢青、宣纸赭红、青瓷 / 靛蓝浅色品牌底白字），深色下不再出现固定红底红字 | L1 `layout-themes` `contrast --deep` + 人工 |

### 3.6 预约播放（TC-BOOK）

| 编号 | P | 前置与步骤 | 期望结果 | 自动化 |
|---|---|---|---|---|
| TC-BOOK-01 | P0 | 侧栏铃铛「我的任务」→ 预约 →「＋ 新建预约」：选频道、仅一次、时间设为约 2 分钟后 → 添加 | 新条目出现在预约清单（「我的任务」视图；无甘特时间线）；铃铛红点 +1 | L1 `book-tick`（规则）+ 人工 |
| TC-BOOK-02 | P1 | 分别添加四种重复方式（仅一次 / 每天 / 仅工作日 / 仅周末） | 各自按规则在对应日期触发；周末规则不在工作日触发 | 人工（L3） |
| TC-BOOK-03 | P0 | 等到预约时间（App 运行中） | 到点自动切台到目标频道；条目状态变为已播放 | 人工（L3） |
| TC-BOOK-04 | P0 | 同一时段添加 A、B 两条预约（B 后加），到点 | 播放 B（最新添加优先）；A 标「已跳过」且可一键切过去 | L1 `book-tick` + 人工 |
| TC-BOOK-05 | P1 | 对已跳过的 A 点一键切换 | 立即切到 A，B 状态相应更新，不产生重复切换 | 人工（L3） |
| TC-BOOK-06 | P1 | 制造「已结束 / 已跳过 / 已错过」条目，等待 4 小时或调整系统时间验证清理 | 条目 4 小时后自动清理，不残留 | 人工（L3） |
| TC-BOOK-07 | P1 | 预约时间已过且未播放（App 当时未运行） | 标为已错过 / 已跳过，提供正确提示，不无限重试 | 人工（L3） |
| TC-BOOK-08 | P2 | 删除一条预约；编辑一条预约 | 清单同步更新；铃铛计数同步；删除后不再触发 | 人工（L3） |
| TC-BOOK-09 | P2 | 打开「我的任务」的预约段查看条目展示 | 每条列出 标题 / 频道 / 时段 / 状态 / 是否被覆盖；页面上**没有**甘特时间线（`#bookGantt` 节点不存在，`62-book.js` 的渲染函数空转） | 人工 + L1 `drawers-shape` |

### 3.7 定时录制（TC-REC）

| 编号 | P | 前置与步骤 | 期望结果 | 自动化 |
|---|---|---|---|---|
| TC-REC-01 | P0 | 侧栏铃铛「我的任务」→ 录制 →「＋ 新建录制」→ 立即录制（不限时长）→ 开始；10 秒后点停止 | 开始产生任务并出现在「我的任务」录制段；停止后生成录制文件；无残留进程 | 人工（L3） |
| TC-REC-02 | P1 | 立即录制选 30 分钟档（可用短档验证逻辑） | 到时长自动停止；任务标完成 | 人工（L3） |
| TC-REC-03 | P1 | 保存格式切 `mp4` 与 `ts` 各录一段 | mp4 为无损转封装可播；ts 为原样流拷贝（低 CPU）；两种文件均可被常见播放器打开 | 人工（L3） |
| TC-REC-04 | P1 | 更改保存位置到自定义目录 → 录制 → 恢复默认 | 新目录生成按频道分的子目录与文件；恢复默认后写回 `~/Movies/小丑鱼` | 人工（L3） |
| TC-REC-05 | P1 | 打开「录制后压缩」，录制完成 | HEVC 1080p 硬件转码执行；体积约减半；需等待转码完成，期间状态可见；产物可播 | L2 `--rec-probe`（.ts→.mp4 路径）+ 人工 |
| TC-REC-06 | P0 | 检查 `paths.rs` 默认录制目录常量 | 新默认 `~/Movies/小丑鱼`；旧目录 `~/Movies/摸鱼台` 或 `~/Movies/KaiTai` 存在且新目录未建时沿用旧目录 | 自检 C8 |
| TC-REC-07 | P0 | 定时录制：按节目单对齐的时间录制（可用节目单点行自动填） | 开播前 **±2 分钟**对齐掐头去尾；到点 App 运行时自动开始 | L2 `--rec-probe` + 人工 |
| TC-REC-08 | P1 | 在一档节目已开播 30% 时添加定时录制 | 自动补录剩余时长（不从头空等），产物从当前时刻开始 | 人工（L3） |
| TC-REC-09 | P1 | 四种重复方式各建一条定时录制 | 仅一次仅触发一次；每天 / 工作日 / 周末按日期规则触发 | 人工（L3） |
| TC-REC-10 | P1 | 录制中打开铃铛「我的任务」查看进度并停止；去 `设置 › 录制与预约` 确认只留默认值 | 「我的任务」录制段有进度 / 时长 / 停止；设置页只有默认值（保存格式 / 默认时长 / 开播前提醒）与高级折叠（保存位置 / 压缩） | 人工 + L1 `rec-bridge` |
| TC-REC-11 | P1 | 录完多条任务后，在「我的任务」视图（原提醒浮层，`#notifyScrim`）搜索历史录制（标题 / 频道名） | 命中过滤正确；可打开所在文件夹 / 播放 / 删除 | 人工（L3） |

### 3.8 「我的任务」视图（TC-NOTI，节点仍是 `#notifyScrim`；2026-12-17 起为停靠内容区的整页视图）

| 编号 | P | 前置与步骤 | 期望结果 | 自动化 |
|---|---|---|---|---|
| TC-NOTI-01 | P1 | 有 2 条待播预约 + 1 条录制任务时观察铃铛 | 红点数字 = 3；无待处理时红点隐藏 | 人工（L3） |
| TC-NOTI-02 | P0 | 点铃铛打开「我的任务」视图 | 停靠在内容区的整页视图（与设置 / 节目指南 / 一起看同构，**不是** 400×600 贴着铃铛的浮层；`document.body.classList.contains('notify-view')` 为真），标题「我的任务」，左上角「返回播放」；分「预约」「录制」两段同屏可见（各自带「＋ 新建预约」/「＋ 新建录制」折叠表单）；状态 / 进度 / 停止按钮齐全 | 人工 + L1 `drawers-shape` |
| TC-NOTI-03 | P2 | 清空所有任务后打开「我的任务」 | 两段各自显示空态引导文案（指向「＋ 新建预约」/ 节目指南） | 人工（L3） |
| TC-NOTI-04 | P1 | 设置或节目指南打开时点铃铛 | 打开「我的任务」自动收走另一视图，只保留一个在最上；Esc 一次即关掉当前视图，不残留 | 人工 + L1 `drawer-probe` |

### 3.9 AI 节目管家（TC-AI）

| 编号 | P | 前置与步骤 | 期望结果 | 自动化 |
|---|---|---|---|---|
| TC-AI-01 | P0 | 检查 `70-epg-ai.js` 的 `AI_PRESETS` | 6 项预设：DeepSeek / 通义千问 / Kimi / 智谱GLM / OpenAI / 自定义，地址均带版本段 | 自检 C3 |
| TC-AI-02 | P1 | `设置 › 智能 › AI 节目管家`：依次点各预设 | 接口地址与模型名自动填入，可再手改 | 人工（L3） |
| TC-AI-03 | P0 | 填入正确地址 / Key / 模型 →「测试连接」（联网） | 返回成功提示；「保存」后配置持久化 | 人工（L3，联网） |
| TC-AI-04 | P1 | 填错误 Key 或错误地址 →「测试连接」 | 给出失败原因提示，不卡死，不写入错误配置 | 人工（L3，联网） |
| TC-AI-05 | P0 | 打开 AI 面板点「今晚看点」等快捷问法（联网） | 结合节目单（最多 60 台）回答；跨天节目标注「明天/M/D」；含流式/非流式超时提示（推理模型 20–40s 可等） | 人工（L3，联网） |
| TC-AI-06 | P0 | 对话「帮我把 XX 台的 XX 预约一下」/「帮我录上」 | 返回 🔔预约（⏰）/ ⏺录制 卡片；点卡片按钮即生效并出现在提醒/预约清单 | 人工（L3，联网） |
| TC-AI-07 | P1 | 点刷新模型列表；点清空会话 | 模型下拉从接口拉取并更新；历史消息清空 | 人工（L3，联网） |
| TC-AI-08 | P2 | 在纯浏览器（无原生桥）打开页面；再在 App 内打开节目指南 | 纯浏览器下 AI 入口隐藏或明确提示 App 内可用（`capOn('ai')` 为假）；App 内节目指南左侧 AI 常驻栏可用；侧栏搜索框旁不再有 AI 键 | 人工 / 代码核对 |

### 3.10 一起看（TC-WATCH）

| 编号 | P | 前置与步骤 | 期望结果 | 自动化 |
|---|---|---|---|---|
| TC-WATCH-01 | P0 | 源码核对：端点存储与默认值 | 端点只来自 `localStorage['nemo-endpoints']`（用户设置）或部署注入 `window.NEMO_ENDPOINTS`；`00-config.js`、`80-watch.js`、`84-watch-boot.js` 非注释行无硬编码 URL；两层皆空 = 停用 | 自检 C6 |
| TC-WATCH-02 | P0 | 未配置端点时点「一起看」 | 不打开空抽屉；给出提示说明去哪里配置（设置 › 智能） | L1 `buttons` + 人工 |
| TC-WATCH-03 | P0 | `设置 › 智能 › 高级设置` 填服务地址 → 保存 → 立即点「一起看」；再到危险区「清除一起看地址」→ 再点 | 保存后立即可用（无需重启）；清除需二次确认，清除后回到不可用/提示；`sourceOf` 正确区分「用户值 / 注入值 / 未配置」 | L1 `buttons` + 人工 |
| TC-WATCH-04 | P0 | 输入昵称 → 创建房间并邀请 | 生成 6 位房间码；可复制邀请链接；房主进入房间状态（成员列表含自己） | 人工（L3，联网+端点） |
| TC-WATCH-05 | P1 | 输入错误房间码 / 空昵称加入 | 明确报错，不进入房间 | 人工（L3） |
| TC-WATCH-06 | P0 | 双端：B 用房间码加入 A 的房间 | A/B 成员列表互见；B 自动跟到 A 当前频道与线路；聊天双向可达 | L1 `watch-pair` 覆盖部分（需端点）+ 人工 |
| TC-WATCH-07 | P0 | A 切台 | B 自动跟随切台；B 关闭「自动跟随」后只收到提示，点「跟上」才同步 | 人工 + L1 `watch-pair` 语义 |
| TC-WATCH-08 | P1 | 同台多线路时 B 手动选线，A 切台广播 | B 自选线路不被打回；A 切台后仍按约定处理 | 人工（L3） |
| TC-WATCH-09 | P1 | 聊天：输入文本按 Enter / Shift+Enter；发 201 字 | Enter 发送、Shift+Enter 换行；超长被限制 200 字 | 人工（L3） |
| TC-WATCH-10 | P1 | 面板内「测试麦克风」「测试摄像头」；房内开麦/开摄像头/调背景音 | 电平条随说话跳动；摄像头预览出现；房内状态条对应按钮可切换；背景音滑杆生效 | 人工（L3，需授权） |
| TC-WATCH-11 | P1 | 共享屏幕：发邀请链接给未装 App 的浏览器端打开 | 浏览器端能看到共享画面；「撤销链接」后旧链接失效 | 人工（L3，联网） |
| TC-WATCH-12 | P1 | 弹出独立会议窗；重复点弹出；关闭后重开 | 幂等（复用窗口不重复开第二个同名客户端）；窗口几何恢复合理（物理像素换算正确）；关闭后重开正常 | 人工（L3） |
| TC-WATCH-13 | P1 | 房主离开房间；成员点离开 | 房主离开成员自动回大厅；主动离开后状态清理干净、可再次创建/加入 | L1 `watch-pair` 语义 + 人工 |
| TC-WATCH-14 | P2 | 9 人尝试加入 | 超过 8 人被拒并提示上限 | 人工（L3） |

### 3.11 设置、配置与持久化（TC-SET）

| 编号 | P | 前置与步骤 | 期望结果 | 自动化 |
|---|---|---|---|---|
| TC-SET-01 | P0 | 打开设置，核对页签 | 7 页签顺序（SET-V2）：外观 / 播放与频道 / 录制与预约 / 智能 / 快捷键 / 数据与更新 / 关于（分「日常」5 项 +「系统」2 项）；各有 `data-spane` 内容与对应图标 | 自检 C1 |
| TC-SET-02 | P0 | 核对 `01-settings.js` 默认值 | `theme=light`、`density=normal`、`resume=true`、`hwdec=true`、`hq=off`、`skin=default`、`autoInstall=true`、`appIconLight=g1-light`、`appIconDark=g1-dark`、`layout=classic`、`recDur=0`、`bookRemind=3` | 自检 C5 |
| TC-SET-03 | P1 | 切换 7 个页签；对比面板高度 | 面板作为主界面视图铺满内容区，翻页不跳动 | L1 `drawers-shape` |
| TC-SET-04 | P0 | 修改若干设置（主题 / 原生配色 / 密度 / 只看收藏），重启应用 | 全部保留；`user-prefs.json` 已更新 | 人工（L3） |
| TC-SET-05 | P1 | `设置 › 数据与更新 › 导出…` 保存 JSON；改动设置后在危险区「导入并覆盖…」该文件 | 导入前需二次确认；导入后设置 + 收藏 + 最近观看恢复；界面即时反映；无重复 key 或损坏 | 人工（L3） |
| TC-SET-06 | P2 | 查看配置行路径并点「显示位置」 | 显示真实 `user-prefs.json` 路径（不写死）；点开打开所在文件夹 | 人工（L3） |
| TC-SET-07 | P0 | 升级安装包（模拟替换）后再看设置 / 收藏 | 升级不覆盖用户配置（`playlists/` 不在包内替换范围）；数据仍在 | 人工（L3） |
| TC-SET-08 | P2 | 「启用键盘快捷键」关闭后按空格 / 方向键 | 单键快捷键不生效；开启后恢复；输入框聚焦时开启也不生效 | 人工 / L2 `--hotkey-test` 变体 |
| TC-SET-09 | P2 | 窗口高度不足时打开设置 | 设置视图内部滚动，不撑破窗口不出双层滚动条 | L1 `responsive` 相关 + 人工 |
| TC-SET-10 | P1 | 设置头部搜索框输入「提醒」「图标」「一起看」等词；再清空 | 只显示命中的设置项 / 页签，计数提示可见；0 命中给出空态文案；清空恢复 | L1 `drawers-shape` 相关 + 人工 |
| TC-SET-11 | P1 | 改动若干项后看每行 ↺ 与底栏；点单项恢复默认；点「全部恢复默认」 | 每行可重置该项；底栏显示「已改动 N 项」且计数随改动同步；「全部恢复默认」需二次确认，重置后回到出厂值且收藏与播放源清单保留 | 人工（L3） |
| TC-SET-12 | P1 | 逐一检查「高级设置」折叠与红色危险区 | 低频项默认折叠（Dock 图标 / 硬件解码 / 播放源 / 保存位置与压缩 / 一起看地址）；危险区（导入并覆盖 / 清除一起看地址 / 恢复全部默认）为红色且需二次确认 | 人工（L3） + 自检 C1 |

### 3.12 外观、皮肤与应用图标（TC-THEME）

| 编号 | P | 前置与步骤 | 期望结果 | 自动化 |
|---|---|---|---|---|
| TC-THEME-01 | P0 | `设置 › 外观` 依次切 5 种原生配色 × 3 种明暗 | 各种组合均正常渲染：默认中性灰 / 石墨冷灰（冷钢青强调色）/ 宣纸米黄赭红 / 青瓷青绿 / 靛蓝深蓝紫；浅色下品牌底为白字；无透明穿透、无文字不可读 | L1 `topbar-style` `layout-themes` + `face-style ×5` + 人工 |
| TC-THEME-02 | P1 | 选「宣纸 + 跟随系统」，切 macOS 系统外观 浅→深→浅 | 自动切换为宣纸对应明暗版，`settings.skin` 保持 `paper` 不被覆盖，`settings.theme` 保持 `system` | 人工（L3） |
| TC-THEME-03 | P1 | 列表密度「紧凑」与「标准」对比 | 紧凑行高更小、一屏显示更多行；相对判据成立（不依赖绝对像素） | L1 `chan-card` |
| TC-THEME-04 | P1 | 外观 › 高级设置 › Dock 图标：浅色行、深色行各 8 个图稿逐个点 | 当前明暗那行选择后 Dock 图标即时变化；另一行不动；两行互相独立保存；图稿 id `g0-light … g3-dark` | 人工（L3） |
| TC-THEME-05 | P2 | 浅色行选 g2-light、深色行选 g3-dark，切明暗 | 切到深色时 Dock 图标变为 g3-dark；切回浅色为 g2-light；重启保留；旧值 `g0..g3` / `appIcon` 自动迁移 | 人工（L3） |
| TC-THEME-06 | P1 | 全部视觉改动后运行对比度 / 焦点环 / 五面快照，并注入 sabotage 反证 | 全部通过；注入 `sabotage.css` 后闸门能变红（证明闸门有效非假绿） | L1 `contrast` `focus-ring` `face-style` ×5 |
| TC-THEME-07 | P1 | 外观 › 主题依次切 原生 / 深色 / 影院 / TV；把窗口缩到 ≤960px | 主题行只有四档按钮（旧版「卡片」已移除，存储里写着 card 时落回原生）；原生＝双轨导航；深色＝石墨深色 + 图标轨 + 频道库浮层抽屉（点频道库开，选台 / 暗幕 / Esc 关）；影院＝画面铺满整窗、明暗行隐藏；TV＝十尺大预览台、隐藏顶栏与侧栏、明暗行隐藏，播放中 ↑↓ 直接切台、回车 / ←→ 呼出换台抽屉、首页左列与预览窗里 ← 弹分组浮层切换分组、按 M 弹主题面板切主题、首页 Esc 弹确认框（否/是）；≤960px 时后三档置灰并提示需 ≥961px（已选 TV 的窄窗自动退回原生） | L1 `layout-themes` `tv-mode` + 人工 |
| TC-THEME-08 | P1 | 选 TV 主题：首页用 `↑` / `↓` 选台、`←` 弹分组浮层（焦点在预览窗里同样）、`→` 焦点进预览窗（`Esc` 回左列）、回车全屏；全屏 `↑` / `↓` 直接切上一台 / 下一台不弹换台界面，回车或 `←` / `→` 呼出换台抽屉，`↑` / `↓` 选台后回车切台；`Esc` 逐层返回（换台 → 首页 → 弹「退出 TV 模式？」确认框，选「是」退出、选「否」留下）；再按 `M` 弹主题面板（原生 / 深色 / 影院 / TV，↑↓ 选、回车切）；播放态 3.2 秒不操作 | 首页左列频道卡（台标 + 台名 + 正在播 + 进度）、右侧大预览窗叠台名 / 节目 / 已播百分比 / 接下来，`↑↓` 选台画面即时跟着切；换台抽屉在左、右上浮卡显示「正在播放 / 即将切换」、右下当前台胶囊，回车切台并收起；3.2 秒无操作控制信息淡出、鼠标移动恢复；退出确认框默认停在「否」，选「是」回到进入前的主题；主题面板当前档标「当前」，回车切到「影院」立刻生效；L1 `tv-mode` + 人工（L3 遥控） |

### 3.13 应用内更新（TC-UPD）

| 编号 | P | 前置与步骤 | 期望结果 | 自动化 |
|---|---|---|---|---|
| TC-UPD-01 | P0 | `设置 › 数据与更新` 点「检查更新」（或 ⌘U），已是最新 | 明确反馈「已是最新 / 无更新」；不进入下载态；结果写在「关于」页版本详情 | L1 `app-update` `update-dialog` 部分 |
| TC-UPD-02 | P0 | 有更新时触发检查（可用更低版本号或测试通道） | 弹更新对话框，出现百分比 / 大小 / 速度；顶部条不出现（对话框在时） | L1 `update-dialog` |
| TC-UPD-03 | P1 | 下载中点「在后台继续」 | 对话框收起，`#updStrip` 出现在窗口顶部显示进度；不进顶栏；完成后自动重启流程 | L1 `app-update` + 人工 |
| TC-UPD-04 | P1 | 模拟下载失败（断网 / 404） | 显示具体失败原因（说明类文案）；按钮复原为可重试 / 关闭；不卡死 | L1 `app-update`（失败还原）+ 人工 |
| TC-UPD-05 | P0 | 篡改 zip 字节 / 替换错误 zip，检查哈希 | SHA-256 不匹配 → 拒装（fail-closed），文档说明原因 | 人工（单测/代码核对） |
| TC-UPD-06 | P0 | 删除或置空 `.sha256` 资产 | 客户端 fail-closed 拒绝安装（不跳过校验） | 自检 A4 + 人工 |
| TC-UPD-07 | P1 | 伪造解压内容 / 破坏签名封条 | `codesign --verify --deep --strict` 失败 → 拒装并报签名无效 | 人工（L3） |
| TC-UPD-08 | P1 | 替换 app 步骤人为失败（只读目录 / 权限拒绝） | 自动回滚到原版本；原应用可继续运行；错误提示明确 | 人工（L3） |
| TC-UPD-09 | P2 | 分别关闭「启动时自动检查更新」「自动下载并安装更新」（设置 › 数据与更新） | 关检查 → 启动不请求更新；关自动安装 → 下载完成后等待确认而非自动重启换包 | 人工（L3） |

### 3.14 快捷键（TC-HK）

| 编号 | P | 前置与步骤 | 期望结果 | 自动化 |
|---|---|---|---|---|
| TC-HK-01 | P0 | 核对 `src-tauri/src/hotkeys.rs` 的 `CMD_KEYS` | 恰好 19 条；覆盖 pause/pip/reload/retry/fav/volup/voldown/copy/search/checkupd/update/settings/openbrowser/rec/ai/book/watch/epggrid/fullscreen | 自检 C2 |
| TC-HK-02 | P0 | `bash tools/smoke/tauri-shell.sh --hotkey-test`（真机） | ⌘ 段逐条投递并核对动作名；`reload`/`openbrowser` 跳过；`fullscreen` 垫底进出各一次；总数与表一致 | L2 `--hotkey-test` |
| TC-HK-03 | P1 | 自检输出 Esc 三态：空白焦点 / 输入框焦点 / 焦点被抢走 | 三轮均「抽屉已关」；把 `takeWebFocus()` 注释掉时第三轮必须变红（反证在跑） | L2 `--hotkey-test` |
| TC-HK-04 | P1 | 在搜索框输入文字时按 `空格` / `↑↓` / `F` / `M` / `R` | 输入正常，快捷键不触发（输入框聚焦时不生效） | 人工（L3） |
| TC-HK-05 | P2 | 逐条检查未在自检表里的键（⌘C/V/X/A 转发、⌘P、⇧⌘P 等） | 复制粘贴在输入框可用；⌘P 暂停；⇧⌘P 画中画；无「无人认领」日志 | 人工（L3，看日志） |
| TC-HK-06 | P2 | 打开「启用键盘快捷键」开关对照测试 | 关后单键不生效；⌘ 系列不受开关影响（原生拦截）；开回恢复 | 人工（L3） |

### 3.15 发版与交付（TC-REL）

| 编号 | P | 前置与步骤 | 期望结果 | 自动化 |
|---|---|---|---|---|
| TC-REL-01 | P0 | `.github/workflows/release.yml` 核对 | tag `v*` 触发；产 `nemo-full-arm64.zip` + `.sha256`；另附同内容旧名兼容副本 `moyutai-full-arm64.zip`、`kaitai-full-arm64.zip` + 各自 `.sha256`；「出厂自检」逐个核对版本、哈希与 `.sha256` 后才发布 | 自检 A4 |
| TC-REL-02 | P0 | 打包脚本核对 `scripts/package-macos.sh` | Info.plist 版本 == tag；逐库签名 + 整包签名 + `codesign --verify`；带 GPL 许可证与 web 资源、libmpv 依赖链 | 人工（代码核对） |
| TC-REL-03 | P0 | 扫描仓库凭据与跟踪文件 | 源码无 `sk-...`/私钥；`.dev.vars`、`web/config.js`、`src-tauri/target/` 未被 git 跟踪 | 自检 E1、E2 |
| TC-REL-04 | P0 | 文档齐全性 | README / DESIGN / AGENTS / CHANGELOG / docs 五件套 / tauri2-migration 均存在且非空；CHANGELOG 顶层条目为 v2.1.4（与 `tauri.conf.json` 包版本一致；v2.1.4 正文已于 2026-12-20 从 GitHub Release 回填到 CHANGELOG）；README 含改名声明、Gatekeeper、测试命令 | 自检 E3–E5 + 人工 |
| TC-REL-05 | P0 | 跑 `bash tools/test/run.sh` | 171 例全通过、`fail 0`、退出码 0 | 自检 D1 |
| TC-REL-06 | P1 | 跑 `node docs/verify-nemo.mjs` | PASS 27 / FAIL 0 / SKIP 1（装 playwright-core 后 D3 转 PASS） | 本次实测 |
| TC-REL-07 | P2 | 每个用户可见改动有 `.changes/<area>-<slug>.md` 记录 | 存在对应变更记录（当前 156 份，随提交增长） | 自检 E6 |
| TC-REL-08 | P2 | Windows 支持状态核对 | `main` 分支无 Windows 构建：`windows-app/`、`windows-build.yml`、`windows-latest` CI runner、`cfg(windows)` 分支、`icon.ico` 等均已从 `main` 删除；Windows x64 由 `feat/windows` 分支构建，自 v2.1.4 起 Release 随附 `nemo-full-x64-setup.exe` / `nemo-full-x64.zip` 及 `.sha256`（v2.1.2 / v2.1.3 的旧 Release 已于 2026-12-20 整体删除）；README / 手册口径见手册 §2.3 | 人工（Release 核对 + `git grep`） |
| TC-REL-09 | P2 | 有网络时手动跑 `cargo test --manifest-path src-tauri/Cargo.toml -- --ignored` | 17 条 `#[ignore]` 测试（bridge / mpv ffi / relay / remux；需 libmpv / 本地视频 / 联网流 / .ts）逐条记录通过或失败；`cargo test` 默认不跑它们，发版前有网环境补跑一次 | 人工（发版清单） |

---

## 4. 统计与准出标准

| 模块 | 用例数 | P0 | P1 | P2 |
|---|---|---|---|---|
| 安装 / 启动（TC-ENV, TC-BOOT） | 17 | 9 | 5 | 3 |
| 界面导航（TC-UI） | 13 | 3 | 7 | 3 |
| 播放浮层（TC-PLAY） | 15 | 6 | 6 | 3 |
| 频道源（TC-CH） | 11 | 2 | 4 | 5 |
| 节目单（TC-EPG） | 13 | 4 | 8 | 1 |
| 预约（TC-BOOK） | 9 | 3 | 4 | 2 |
| 录制（TC-REC） | 11 | 3 | 8 | 0 |
| 提醒（TC-NOTI） | 4 | 1 | 2 | 1 |
| AI（TC-AI） | 8 | 4 | 3 | 1 |
| 一起看（TC-WATCH） | 14 | 6 | 7 | 1 |
| 设置（TC-SET） | 12 | 4 | 5 | 3 |
| 外观（TC-THEME） | 8 | 1 | 6 | 1 |
| 更新（TC-UPD） | 9 | 4 | 4 | 1 |
| 快捷键（TC-HK） | 6 | 2 | 2 | 2 |
| 发版（TC-REL） | 9 | 5 | 1 | 3 |
| **合计** | **159** | **57** | **72** | **30** |

**准出标准**：
- **日常改动**：D1 单测 0 失败 + `docs/verify-nemo.mjs` 0 失败；改网页层追加 L1 全绿（至少 `health` + 相关脚本）；改原生 / 打包追加 L2 对应脚本。
- **发版前**：L0 + L1（`SMOKE_VISUAL=0` 与全量分别跑）+ L2 全项 + 上表全部 P0 用例 PASS 或明确豁免（豁免需写明原因与影响面）。
- **阻断项**：任何 P0 FAIL、单测任何 fail、对比度 / 焦点环失败、发版哈希或版本自检失败。

---

## 5. 已知坑位（测试时先看，别把设计当 bug）

1. `tools/smoke/run-web.sh` **必须在 macOS 上跑**：Linux 字体度量不同会把计算样式快照整片打红；CI 钉 `runs-on: macos-15`。
2. 5 项 `face-style` 视觉快照是**同一台机器**的前后对比；换机器整版差异属基线问题，不是布局错误（CI 用 `SMOKE_VISUAL=0` 跳过）。
3. 冒烟端口默认 39199（被占退出）；L2 固定 39107。端口被占时会出现「Vue 没加载、UI 全红」的假故障。
4. 真机自检 `--hotkey-test` 会真的触发动作（暂停、打开抽屉、加音量）；`reload` / `openbrowser` 故意跳过。
5. 未配置一起看端点时点「一起看」**不会**打开空抽屉——这是设计，不是坏掉。
6. 输入框聚焦时单键快捷键不生效是设计；⌘ 系列走原生拦截不受输入框影响。
7. 本地构建版本号低于线上时，启动 15–20 秒后会被自动更新换回线上包——看起来像「构建了但改动不生效」。
8. Windows 状态（2026-12-20 核对）：`main` 分支只维护 macOS，`windows-app/` 与 Windows 专属代码、CI 已从 `main` 移除；但 Windows x64 版在 `feat/windows` 分支继续开发，v2.1.4 起 Release 另附 `nemo-full-x64-setup.exe` / `nemo-full-x64.zip`。所以「Release 里有 Windows 包」不是回归，「`main` 上找不到 Windows 代码」也不是漏改。
9. `web/vendor/*` 是构建产物（`web-next` 构建而来），不要手改；改了 `web-next/src` 必须重建对应产物并重跑 L1。
10. 无头浏览器验证不了 mpv 画面层 / 焦点 / 通知 / 真实下载安装——这些归 L2 / L3，不要用 L1 全绿代替真机验收。
11. **改名兼容项是有意保留的旧名**，不是漏改：`LEGACY_STORE_KEYS` 里的 `kaitai-*` 键、旧 bundle id `top.wusi321.kaitai`、Swift 版磁盘文件名 `kaitai-*.m3u`、旧名兼容包 `moyutai-full-arm64.zip` / `kaitai-full-arm64.zip`、录制旧目录 `~/Movies/摸鱼台` / `~/Movies/KaiTai`，以及 README / CHANGELOG / 手册里的「曾用名」说明。
12. `docs/verify-nemo.mjs` 的 D3 依赖 `playwright-core`，仓库未安装时记 SKIP（PASS 27 / FAIL 0 / SKIP 1 属正常）；准备跑 L1 前先 `npm i --no-save playwright-core`。

---

*配套文档：`nemo-user-manual.md`（功能口径与操作路径）；`docs/verify-nemo.mjs`（L0a 自动化实现）。*
