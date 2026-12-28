# 小丑鱼 · 验证地图（Validation Map）

> 改了什么，最低成本跑什么。原则：**先跑最便宜的能证明改动的验证，再谈更贵的**。
> 所有脚本默认从仓库根目录执行。
>
> **2026-12-16 校订（v2.0.0）**：外壳已换 Tauri 2。Shell 层验证入口统一为
> `bash tools/smoke/tauri-shell.sh`（`--hotkey-test` / `--fs-probe` / `--rec-probe` / `--play-probe`），
> 环境变量前缀 `NEMO_SMOKE_*`；文中散见的 Swift 壳时期开关（`IPTV_HOTKEY_TEST` / `IPTV_MENU_ACT` /
> `IPTV_EVAL` / `IPTV_BRIDGE_TEST` / `APP_VERSION=9.9.9 ./mac-app/build.sh`）已随 `mac-app/` 退役，
> 只在标注「Swift 时期 / 历史」的条目录里作留档。

## 0. 通用前置

```bash
# JS 语法（改任何 web/js/*.js 后第一件事，1 秒）
# 2026-12-08 订正：早期的 web/app.js 早已拆成 32 个脚本，这个文件不存在了。
for f in web/js/*.js; do node --check "$f" || break; done
# 只查改动的那个也行：node --check web/js/<改动文件>.js

# 构建产物核对（打包后必做，防误装旧包）
bash scripts/package-macos.sh 2.0.0          # Tauri 2：产品包在 dist/；版本号 = tag = tauri.conf.json = Cargo.toml
diff -r web src-tauri/target/release/bundle/macos/小丑鱼.app/Contents/Resources/web 2>/dev/null || \
  diff -r web /tmp/NemoDev.app/Contents/Resources/web   # 路径以实际产物为准
# 本地改前端后的真机调试走 tools/smoke/tauri-shell.sh（debug 构建 + 上屏 + 探针），见 §2.4b
# ⚠️ 任何构建命令都别 `| grep xxx` —— 管道吞退出码，构建失败也会"成功"
```

## 1. 改动 → 验证对照表

| 改动范围 | 必跑 | 补充 |
|---|---|---|
| web/*.js 任何改动 | `node --check` + `bash tools/test/run.sh` + 构建 + 无头 Chrome 冒烟（§2.1） | |
| 顶栏 / 控制条 / header 布局 | §2.2 按钮可点性 | 确认 `sendHeaderControls` 仍覆盖新按钮 |
| 频道列表 / EPG 渲染 | §2.1 + 人工看一眼列表渲染 | 大清单（5k+ 频道）滚动流畅性 |
| 侧栏分类区（快捷图标 / 下拉 / 列表·网格切换） | **§2.6l**（`sidebar.js` 9b/9c）+ §2.6f rail 快照 | 视图形态存 `settings.chanView`；网格列数由 `minmax(96px,1fr)` 算，改这个数要复测 236px 档 |
| 频道网格形态 / 侧栏宽度 / 列表密度开关 | **§2.6m** + §2.6p（`chan-card.js`）+ §2.6f rail 快照 + §2.6h 响应式几何 | 侧栏 300（≤960 断点 236）；网格是**无边框文字网格**；2026-12-12 起**网格里也要台标**（40×22 在台名上方，不再是不画）；台标**不画框**（无垫底无描边）；行头那组宽松/紧凑按钮已于十四改删除（`chan-card.js` 守「按钮没了 + 能力还在」两件事），`settings.density` 只剩设置里一个入口 |
| 侧栏到顶 / 拖宽 / 收起记忆（2026-12-12 四改；十二改加第三颗键与搜索框） | **§2.6q**（`rail-manage.js` 38 条）+ §2.6m 顶栏左缘 + §2.6h 响应式几何 | `--rail-w` 是**唯一宽度源**（侧栏、顶栏 margin、舞台 margin 都读它）；收边 220/460 两处数值必须一致；**≤960 必须撤掉内联变量**，否则媒体查询被压死 |
| 顶栏（只剩品牌与回程键；工具键全在侧栏） | **§2.6m**（`topbar.js` 23 条）+ §2.6e 顶栏快照（6 元素） | 十三改删掉 `.top-tools`（一起看搬进侧栏页脚）与 `.stage-top`（节目指南键早已有侧栏/快捷键/菜单三个入口）；`.topbar` 只剩 `.brand` 一个子节点，`headerrects` 上报 **3** 个可见控件（全在侧栏头顶） |
| 窗口红绿灯位置（原生） | 真机手检（Swift 时期的 `IPTV_WIN_PROBE=1` 未迁到 Tauri 壳） | 纯 AppKit 几何，无头浏览器里不存在，只能真机看 |
| 画面右上角流信息面板 | **§2.6n**（`stage.js` 第 6 节）+ §2.6f stage 快照 | 面板在 `#screen` 里，改完必须验「点面板不会穿透成暂停」；`.screen-chip` 平时 `display:none`，快照拍不到，只能靠几何断言 |
| 信息条（台名 / 收藏星 / 节目名走马灯 / 控件） | **§2.6o**（`stage.js` 第 7 节）+ §2.6f now 快照 | 条高由 `.now-main` / `.now-prog` 的 `min-height:34` 兜住，别让它随右侧按钮数量变化（会连带改画面区高度） |
| 侧栏搜索框（`#q`，2026-12-12 从顶栏搬来） | §2.6h 响应式几何（锚点 `.rail-search`）+ `focus-ring.js`（自带焦点态）+ `health.js` | **id 必须还是 `#q`**：`50-bindings.js` 的 `bindAll()` 第一行就取它，取不到 `boot()` 整个不执行（页面全白） |
| 一起看 watch | §2.3 双端链路 9 断言 + §2.7 音视频链路 6 断言 | 依赖服务端端点存活（自建 watch-svc `curl <你的服务地址>/healthz`，或 Worker `https://…workers.dev`；地址在 设置 › 智能 › 高级设置 里填或由部署注入） |
| 央视频中继 / 播放失败处理 | §2.1 + §2.8 中继失败自愈 5 断言 | 原生侧重编译后手检一次真实频道 |
| 抽屉（新增/改动） | §2.2 + 手检：打开时 mpv 画面层收起、关闭恢复 | 抽屉同构见 docs/ui-contract.md |
| 快捷键 / 菜单 | `node tools/test/menu-wiring.js` + **§2.4b `tauri-shell.sh --hotkey-test`（⌘ 全表 + Esc 三态）** | 三步法缺一即静默失效（docs/architecture.md §3）；加键只改 `src-tauri/src/hotkeys.rs` 的 `CMD_KEYS` + `src-tauri/src/menu.rs` 两处，自检自动覆盖 |
| 源/收藏/EPG 逻辑（30/32/33/34 domain、31/35/36 UI） | §2.5 分层契约 + §2.6 事件链路 | 越层调用 `render*` 会被静态测试直接拦下 |
| 新增/改菜单项 | §2.5 `menu-wiring.js` + `tauri-shell.sh` 菜单自述行核对 + 手点一次 | 漏登记 `cmds.on` 的表现是「菜单能点、什么都不发生」，不报错 |
| 跨文件挪动公用函数 | §2.5 全部 + `node tools/test/coupling.js` | 闸门是「双向依赖 = 0 对」，出现任何一对都会红 |
| 抽屉开关 / 录制规则 tick / 预约写盘 | §2.5 `drawer-probe.js` + 手检：开抽屉时画面层收起、关抽屉恢复 | 浏览器下无原生桥，覆盖层恢复要手检 |
| 视觉 / 主题层（`web-next/src/theme/theme.css`，全站**唯一**手写 CSS，P7 起含 reset/布局/响应式） | §2.5 `theme-wiring.test.js` + `tokens.lint.js` + §2.5 `b-vendor-fresh.test.js` + §2.6e 顶栏快照 + §2.6f 五面快照（rail / now / drawers / stage / chrome） + **§2.6g 对比度审计** + **§2.6h 响应式几何** + **§2.6j 视觉体检** + **§2.6k 设计四维（字体/图标/动效/空态）** + 构建 | 改了 `web-next/` 任何源（含 `.vue`）必须 `cd web-next && npm run build:all`，忘了会被 `b-vendor-fresh.test.js` 的 sha256 清单拦下（只改 `theme.css` 时 `npm run build:theme` 即可）；`--write` 重采基线只在**故意改视觉**时用；重建 `web/styles.css` 会被「不许复活」断言拦下（样式只有一份源）；改色后不跑对比度审计 = 没验；改字号/间距/对齐必须重跑体检，**并且** `--inject sabotage.css` 确认闸门还红 |
| 应用自更新 / 进度显示（2026-12-13 十八改，2026-12-12 二十改换对话框） | **§2.6t**（`app-update.js` 26 条 + `update-dialog.js` 31 条）+ 构建（Rust 编译即验 `cargo check --manifest-path src-tauri/Cargo.toml`） | 状态必须写在可见节点（`#setCheckUpdate`）上，`#checkupd` 只是 hidden 载体；主载体是 `#updDlg`，`#updStrip` 只在收起后出现、不许进 `.topbar`；改 `Updater.swift` 后真机手验一轮真实下载 |
| 界面文案 / 图标（任何面向用户的字符串） | §2.5 `icons.lint.js` + `tokens.lint.js` | 字符不许当图标用（★ ✕ 🎙 …），注释不计；要保留的键位/方向/序号字符得进白名单并写理由。新增图标加进 `ICON_PATHS`（`00-core.js`）或模板内联 `<svg class="ico">`，描边 1.8 |
| 拆文件 / 挪函数（再平衡） | §2.5 全部 + `coupling.js` + `fn-coupling.js` | 文件级要 0 对；函数级环要在白名单里且写明原因 |
| src-tauri/src/*.rs | `cargo check --manifest-path src-tauri/Cargo.toml`（编译即验证）+ §2.2 + `bash tools/smoke/tauri-shell.sh` + 相关功能手检 | 编译错误 cargo 会报，看 exit code |
| 发版前 | §2.9 冒烟全量 + 双 tag + release 资产核对 | |

## 2. 冒烟脚本（tools/smoke/）

### 2.0 一键跑前端契约（本地与 CI 同一份清单，不需要真 App）

```bash
bash tools/smoke/run-web.sh            # 23 项，自起静态服务 + 无头 Chrome（本地全量）
SMOKE_VISUAL=0 bash tools/smoke/run-web.sh  # 18 项，跳过 5 项视觉快照（CI 用这一档）
bash tools/smoke/run-web.sh --list     # 只看清单
PORT=39198 bash tools/smoke/run-web.sh # 换端口（默认 39199，被占会直接退出）
```

这条覆盖**不依赖原生**的那一层：结构 / 计算样式 / 响应式 / 对比度 / 焦点环 / 抽屉开关。
它在 `.github/workflows/smoke-web.yml` 里跑 —— 补上的正是原来「三层闸门只有第一层进 CI」
缺的那一层。依赖只有一个：`npm i --no-save playwright-core`（或全局安装）；Chrome 用系统的，
没有时回落到 playwright 自带内核（`pw-launch.js` 会打印实际用的是哪一个）。

⚠️ 四条都是踩出来的：

- **必须在 macOS 上跑。** `topbar-style` 等是**计算样式快照**，Linux 与 macOS 的
  字体度量、滚动条宽度不同，同一份断言换平台会整片红。CI 因此钉 `runs-on: macos-15`；
  用错平台比不跑更糟 —— 会训练出「红了先重跑」的习惯。
- **5 项 `face-style` 视觉快照不进 CI（`SMOKE_VISUAL=0`）。** 它比的是仓库里的基线 JSON，
  而基线是**某一台机器**上抓的：卡片高度不是写死的 px，是 flex 被内容撑出来的，文本宽度随
  字体度量变。2026-12-12 首次进 CI 实测：同一个 commit，本机 rail 0 处差异，runner 上整版
  变高（`button.chan` 53→60px）、`div.prog` 由 none 变 block、`div.meta` 宽 33→109px，
  5 项全红而布局其实完全正确。这类比对的正确用法是同一台机器上 `--against <另一份 url>`
  做前后对比，不是拿别人机器的基线当金标准。本地仍默认跑全量，别让它彻底失守。
- **端口被占要换，不要硬测。** 曾经 39108 上跑着另一个 python 服务（根目录有 `index.html`、
  子目录全 404），表现成「Vue 没加载、UI 全红」，排查半小时才发现测的不是自己的服务。
  `run-web.sh` 现在先探端口，再抽样 `js/00-config.js` 与 `vendor/b-topbar.js` 确认是自己的服务
  —— 只验 `/index.html` 200 恰恰是「连到别人服务」的特征。
- **地址只认环境变量，别在脚本里写死端口。** `run-web.sh` 导出 `NEMO_BASE` / `NEMO_URL`。
  写死 `39107` 的脚本（`drawer-hidden.js`）在 CI 上直接 `ERR_CONNECTION_REFUSED`；更坏的是
  本机 *恰好* 那个端口上有服务时会假绿。同理，断言别绑绝对像素（「卡高 < 45」），要写成
  相对判据（「比宽松档更矮」）—— 见 `chan-card.js` 2026-12-12 的订正。
- **依赖原生能力的用例不在这里**（`watch-*` 要 ECS LiveKit、mpv 画面、录像、自更新装包），
  那些仍然走 §2.5 的 `run-all.sh` + 真 App。

2026-12-12 实跑基线：本地 23 项全绿（约 4 分钟，`contrast --deep` 与 `focus-ring --deep`
合计占一半以上）；CI 18 项全绿。**不需要注入任何原生桥桩**：`web/js/03-bridge.js` 的浏览器
分支虽然不建部分顶栏控件，但现有断言全都落在两侧共有的节点上，所以静态环境与真机的判据一致。
（曾以为差异来自桥，实测是端口被占导致 Vue 404 —— 别再从 DOM 差异倒推原因，先看服务日志。）

### 2.1 页面健康检查（最快，无头 Chrome 一次跑完）

```bash
node tools/smoke/health.js
```

断言：页面标题 / `hasLivekit` SDK 加载 / 频道列表元素存在 / 无 JS pageerror。**改动 web 层后跑这个 + 构建，就是最低成本闭环。**

### 2.2 按钮可点性（顶栏穿透回归）

```bash
node tools/smoke/buttons.js
```

断言（7 条）：notifyBtn 点击 → notifyScrim 打开并停在预约段；watchBtn → watchScrim 打开（已配端点）；
未配端点 → 不开面板（提示而非空抽屉）；**在设置面板填地址 → 保存 → 立即能开；
清除 → 重新不可用**。后两条 2026-12-08 补：第一版只做了底层配置层，界面上无处可填，
「底层能力有了、用户够不到」于是被这条断言钉住。背景：DragStripView 曾吃掉整条顶栏点击（2026-12-02）。
浏览器端只能验 JS 层；原生 hitTest 穿透靠 App 内人工点一下预约/录制确认。

⚠️ 十三改（2026-12-12）把 `watchBtn` 从顶栏搬进侧栏页脚后，**这条是唯一验它点击路径的闸门**：
`topbar.js` 只验「它住在哪儿、跟谁相邻」，不验「点了开不开」—— 因为一起看的打开函数有前置闸
（未配服务地址就 toast 返回，不开空抽屉），而 `topbar.js` 那一页从来没有端点。
`buttons.js` 是配好端点再点的，所以「搬了家但监听没跟上」只能在这里露出来。

### 2.3 一起看双端链路

```bash
node tools/smoke/watch-pair.js
```

断言 9 项：建房（6位码）/ 加入成员互见 / B→A 聊天 / A→B 聊天 / 房主切台跟随 / 房主离开成员自动回大厅 /
进房自动开播（成员 hello 握手 → 房主应答当前频道+线路，成员自动跟上）/ 手动选线不被房主广播打回（同台多线路时）/
关自动跟随只提示 + 「跟上」手动同步。

2026-12-08 起有两条服务端路径，跑之前先确认端点填的是哪条：
- **自建 watch-svc**（`watch-svc:7882` + 自建 LiveKit SFU）：需要外网可达；探针 `curl <你的服务地址>/healthz`（如 `http://<host>:7882`；冒烟脚本读环境变量 `NEMO_WATCH_API`，仓库里不写死地址）
- **LiveKit Cloud + Worker**（`server/livekit-token/`，推荐）：端点填 Worker 的 `https://…workers.dev`，无需 ECS。
  免费 Build 档超额是硬失败（不是扣费），验双端前先看 `npx wrangler tail` 有没有签票错误

端点由「设置 › 智能 › 高级设置」（`#advWatch` 折叠区 › 服务端点）或部署注入提供，源码里没有硬编码地址；未配置时脚本会如实失败而不是连旧地址。
ECS 路径需外网可达；Worker 路径只需 Worker 本身可达。

### 2.4 菜单端到端自检（App 内，人工配合）

```bash
bash tools/smoke/tauri-shell.sh --hotkey-test     # debug 包 + 上屏 + ⌘ 全表 + Esc 三态
```

菜单结构由 `tauri-shell.sh` 核对自述行（菜单 V2：顶层 6 组 小丑鱼 / 播放 / 任务 / 外观 / 高级 / 关于）；
菜单项与 `cmds.on` 的对应由 `node tools/test/menu-wiring.js` 静态校验。
判定标准：网页状态真的变了（不是菜单能点）。

### 2.4b 键盘自检（App 内，⌘ 全表 + Esc 三态）

```bash
bash tools/smoke/tauri-shell.sh --hotkey-test   # 设 NEMO_SMOKE_HOTKEY=1，跑完自动退出
```

不需要人工配合，也不需要辅助功能权限：自检用 `NSApp.postEvent` 把合成的键事件塞进**真实事件队列**，
路径与真人按键一致（本地监视器 → 菜单 performKeyEquivalent → 响应链）。输出形如：

```
热键自检 通过 W key=13 mask=1179648 期望=watch 实得=watch
热键自检 ⌘ 段: 16/16 通过
Esc 自检 空白焦点: 抽屉已关（webIsEditing=false）
Esc 自检 输入框焦点: 抽屉已关（webIsEditing=true）
Esc 自检 焦点被抢走: 抽屉已关（webIsEditing=true）
热键自检总结: 全绿
```

- **⌘ 段覆盖 `src-tauri/src/hotkeys.rs` 的 `CMD_KEYS` 全表**（19 条，跳过 3 条有副作用的：重新载入 / 在浏览器打开 / 全屏）。
  判定是 `runShortcutAction` 记下的动作名 vs 期望值，**不是人读日志**。
  2026-12-10 之前这里是手抄的 12 条，⇧⌘A / ⇧⌘W / ⇧⌘B / ⇧⌘G / ⇧⌘P / ⇧⌘T / ⌃⌘F 七条从未被验过。
- **Esc 段必须三轮全绿**，对应 Esc 在 App 里的三种处境（少一轮就会出现「假绿」）：
  1. 没在输入（`webIsEditing=false`）→ 监视器吞掉事件，走 `window.__nemoKey('Escape')`；
  2. 正在输入（`=true`）→ 监视器放行，事件进 webview 走 `document` keydown；
  3. 正在输入但 first responder 被抢走 → 监视器放行**之前**先 `takeWebFocus()` 把焦点交回网页。
  第 3 轮是唯一能抓住「Esc 关不掉面板」的闸门：把 `takeWebFocus()` 注释掉，它立刻红
  （实测 `焦点还在——Esc 没关掉`），另外两轮照样绿。
- 想确认「按键到底有没有进 App」：正常使用中按一次 ⌘ 组合，日志里有
  `⌘ 键无人认领: key=… chars=…` ＝ 事件到了但表里没有；**没有这一行 ＝ 事件根本没进来**
  （App 不是前台窗口，或被系统/输入法吃了）。

### 2.5 纯函数单测（node --test，秒级，不用起 App）

```bash
bash tools/test/run.sh
```

`tools/test/harness.js` 用 `vm` 造最小浏览器环境，**加载 web/js 下的真实源码**（不是另抄一份副本），
因此测的就是 App 实际跑的那份代码。当前 64 例：频道名归一化 / EPG 别名 / 清单解析与回写 /
token 签发契约（`livekit-token.test.js` 直接加载 `server/livekit-token/src/worker.mjs`，
签名用 `node:crypto` 独立复算，房主凭证伪造、房间不存在、未配密钥各有断言）/
端点配置层契约（`endpoints.test.js` 单独跑 `00-config.js`：两层都空则禁用 / 脏值与坏 JSON 安全退化 /
**用户显式设置压过部署注入** / `save` 立刻改内存值 / 清除回落注入 / 拒写时 `persisted=false`）/
回看 URL / 存储层 / 事件总线 / 设置写入口 / 分层契约 / 文件级零环 / 加载顺序 / 函数级环白名单 /
命令登记数（运行期口径）/ 底层组不引用上层。

**加载顺序的唯一真相来源是 `web/index.html`**：`harness.js` 解析 html 得到脚本顺序，
原先那串手写的 `DEFAULT_FILES` 已经删掉。`00-core` 顶层就调 `store.json(...)` 和
`bus.setLogger(...)`，顺序一错单测立刻炸——而不再靠人工比对两个文件。
`99-boot.js` 顶层就一句 `boot()`，加载它等于跑完整启动流程，单测默认跳过；
它的完整性由「index.html 恰好引入全部脚本」那条断言守。

分层契约（`tools/test/layers.test.js`）是静态扫描 + 运行期订阅数断言：domain 层不许出现
`$()`、不许调 `render*`/`toast`、两层的函数不许重名、`epgListFor` 只能定义一次、
**文件级双向依赖必须为 0 对**（2026-12-07 清零：此前最后一对 `60-rec-book ↔ 70-epg-ai`
已按职责搬正，`60 → 70` 引用归零，`70 → 60` 剩 9 个单向依赖）。白名单现在是空数组——
出现新的环当场修，不要往白名单里塞名字。
这类约束靠人工评审会漏，交给测试守。

> ⚠️ **`index.html` 里提前出现 `js/31-sources-ui.js` 这个字符串也会红**（2026-12-28 踩过）：
> 「按 30 → 31 顺序加载」那条断言是对整份 `index.html` 原文做 `indexOf`，**注释也算**。
> 在脚本标签之前的 HTML 注释里写路径（哪怕只是说明「值由 `js/31-sources-ui.js` 写」）会让 `b` 落在 `a` 前面，
> 报错却是「domain 层必须先于 UI 层加载」——看着像脚本顺序错了，其实只是注释。写注释时省掉 `js/` 前缀。

耦合统计可以单独跑，看谁在跟谁互相引用：

```bash
node tools/test/coupling.js      # 文件级：32 个文件 / 170 条边 / 0 对双向 / 0 个环
node tools/test/fn-coupling.js   # 函数级：找 2~6 节点的调用环（白名单外的会红）
```

两个工具都只报告、不做判定，闸门在 `layers.test.js`——CLI 若按「环数 > 0」退出非零，
白名单里的已知环会让 CI 永远红。

菜单接线单独跑（静态比对 `src-tauri/src/menu.rs` 与 `cmds.on` 登记）：

```bash
node tools/test/menu-wiring.js
```

主题层接线（`tools/test/theme-wiring.test.js`，6 例，B 版 P5 起）：守「两套词汇表不许对不上」。

| 断言 | 防的是什么 |
|---|---|
| `b-theme.css` 在 `styles.css` **之前**、且只引一次 | 两个都是无层样式，顺序反了窄屏那条 `.top-search-wrap` 媒体查询就被盖掉 |
| 浅色 token 与 A 版 `:root` 逐值相同 | 搬 token 时改错一位十六进制，肉眼几乎看不出来 |
| 深色 token 逐值相同，且 B 版不许有 A 版没有的 token | 两套主题各有各的值，只验浅色等于没验深色 |
| `styles.css` 不再定义顶栏外观（只允许待在 `@media` 里做布局覆盖） | 防止外观规则「回流」成两处真相 |
| 产物新鲜：`b-theme.css` 的值与 `theme.css` 同步 | 改了源忘 `npm run build:theme`（Tailwind 会把没人引用的 token 摇掉，所以只验「引用过的必须一致」） |
| 产物里没有 `box-sizing:border-box` | 防 preflight 混进来和 `styles.css` 自家 reset 打架 |

B 版 vendor 产物新鲜度（`tools/test/b-vendor-fresh.test.js`，4 例，2026-12-16 解耦收尾起）：
`theme-wiring.test.js` 只比 `b-theme.css` 的 token 值，管不到 4 个 `b-*.js`，也管不到非 token 的 CSS 变化。
这里改用**指纹清单** `web/vendor/b-manifest.json`（由 `web-next` 构建末尾的 `scripts/stamp-manifest.mjs` 写出并入库）：
每个产物记 `sha256` + 构建实际读到的输入文件（Vite `chunk.modules` 归一 + 配置/锁文件；`b-theme.css` 因 Tailwind 扫描整个 `src` 而覆盖全部 `web-next/src` 与根配置）。
单测只读仓库文件 + node 内置 `crypto`，**CI 无 `node_modules` 同样判定，无 skip 分支**。

| 断言 | 防的是什么 |
|---|---|
| 清单恰好登记 5 个产物，`web/vendor/b-*` 没有清单外文件 | 新增面忘了接入闸门，或产物被删/改名 |
| 磁盘产物 `sha256` / 字节数 == 清单 | 绕过构建直接手改 `web/vendor/b-*`（生成物改了等于白改） |
| 清单里每个输入文件的 `sha256` 仍一致，且不含 `node_modules` | 改了 `web-next` 源码忘了 `npm run build:all`（含只改了 `.vue` 的情况） |
| 输入清单覆盖 `web-next/src` 全部文件 + `index.html` / `package.json` / `package-lock.json` / 两个 vite 配置 | 构建插件漏采输入，导致某类源文件改了闸门不红 |

变异自检（2026-12-16 实测）：给 `TopBar.vue` 追加一行注释不重建 → 第 3 例红（点名 `b-topbar.js` 与 `b-theme.css`）；手改 `b-topbar.js` → 第 2 例红；还原并 `npm run build:all` 后 4 例全绿。

B 版 → 经典脚本全局符号契约（`tools/test/vue-global-contract.test.js`，3 例，2026-12-16 起）：
`web-next` 构建期不 import 任何 `web/js` 文件，组件脚本直接按裸标识符调 `bus` / `state` / `railParts` /
`listModel` 等全局（当前 16 个，全部在 `Sidebar.vue`），JS 侧改名或搬家构建照过、只有线上静默失效。
清单 `docs/vue-globals.json` 入库为唯一真相来源，测试双向比对（零 npm 依赖、无 skip）：

| 断言 | 防的是什么 |
|---|---|
| 清单每个符号在 `definedIn` 指向的 `web/js` 文件里仍有顶层声明 | JS 侧改名 / 删除 / 搬家后 Vue 的调用变成运行期报错 |
| 扫描 `web-next/src`（`.vue` 只扫 `<script>`，剥注释与字符串，排除同文件局部声明与 import）得到的引用集合 == 清单 | Vue 新增全局引用没登记（清单腐化），或清单留下陈旧条目 |
| 每个符号的引用文件集合 == 清单 `users` | 新增/删除组件调用后清单不同步 |

变异自检（2026-12-16 实测）：`31-sources-ui.js` 把 `listModel` 改名 → 第 1 例红并点名；`Screen.vue` 加一处未登记的 `setOverlay()` 调用 → 第 2 例红并点名 `setOverlay`；还原即全绿。
局限：扫描只认「`web/js` 顶层声明里同名的裸标识符」，查不出 Vue 引了一个从未存在过的名字（拼写错仍靠真机冒烟）。

### 2.6 分层事件链路（domain emit → UI 重画）

```bash
node tools/smoke/layer-probe.js
```

断言 16 项，覆盖 `sources:reloaded` / `prefs:changed` / `ui:toast` 三条链路真的驱动了界面：
收藏后分类行计数变化、停用源后聚合条目与列表 DOM 同步减少、轻提示真的弹出。

**取全局符号的坑**：`state` / `bus` / `EV` / `store` 都是顶层 `const`，落在全局词法环境而不是
`window` 上。`page.evaluate` 会把字符串包进函数里的 `eval`（局部作用域），**看不见这些绑定**；
必须用 `addScriptTag` 注入 `<script>`（脚本级作用域）把符号桥到 `window.__L`。

### 2.6b 脚本顺序竞态（B 版迁移后必跑）

```bash
node tools/smoke/sidebar-race.js
```

`b-sidebar.js` 排在所有 `js/` 之前，侧栏初始化只能「等」`railModel()` 就位。等法写错会变成
**偶发**故障：`setTimeout(init, 0)` 不保证「所有 `js/` 都执行完」——阻塞脚本**等网络**的空档里
主线程空闲、定时器照跑，`init` 就可能抢在 `31-sources-ui.js` 与 `32-prefs-domain.js` 之间执行，
`railModel` 有了、它依赖的 `categoryOrder` 还没有 → `ReferenceError`，侧栏永久停在「加载中…」。

这条测试用 `page.route` 给这两个文件各加 300ms 延迟，把那个空档从毫秒级放大到百毫秒级，
**旧写法必挂、新写法必过**，不靠碰运气。断言 7 项：分类行仍渲染、pageerror 0、行数/选中态/
计数行与模型一致。

### 2.6c 画面区（B 版 P3 起）

```bash
node tools/smoke/stage.js
```

断言 24 项，覆盖「结构 / 控件 / 事件穿透 / mpv 生命线」四类。其中两条是这一片独有的：

- **`#screen` 启动前后必须是同一个节点**。mpv 层的位置由它决定（`10-mpv-pip.js` 的
  `ResizeObserver` 绑在它上面），节点被重建 = 画面不再跟窗口，现网表现是画面半截/错位。
  这条靠 `addInitScript` 里的 `MutationObserver` 抢到首个 `#screen` 引用，2.5s 后比对身份。
- **旧代码写入不被 Vue 抹掉**。`Screen.vue` / `NowBar.vue` 是全静态组件（不引 ref），
  这条断言就是它的契约：写 `#now`、重造 `#srcSwitch` 内部、画 `#volico` 图标，再跑一遍全部
  重算入口，内容必须还在。如果哪天有人给模板加了响应式数据，这里会立刻红。

App 侧的画面验证不能靠 DOM（那是原生 mpv 层，DOM 里什么都没有），也不能靠像素 diff
（直播每帧都在变），只能用**画面是否在动**：

```bash
python3 tools/smoke/measure_screen.py diff a.png b.png --rect 528,104,2892,1808 --rows 2
```

判据：在播时整体变化占比 0.7~0.9 且上下半接近；PiP 半截的指纹是「上半高、下半≈0」。

### 2.6d 五个抽屉（B 版 P4 起）

```bash
node tools/smoke/drawers-shape.js                          # 与基线比对
DIFF_ALL=1 node tools/smoke/drawers-shape.js               # 打出全量差异（重采基线前逐条核对用）
node tools/smoke/drawers-shape.js --write                  # 改造前重新采基线（慎用）
```

22 条断言。核心是**结构快照**：`tools/test/fixtures/drawers.json` 存了改造前五个 scrim 展开后的
401 个元素（含自身），每个元素记 depth / tag / id / class / hidden / 直接文本。迁移后逐节点比对，
0 处差异才算过——抽屉里 118 个 id 全被旧代码按 id 取节点在用，搬错一个的症状是
「面板能开但某项设置点了没反应」，冒烟里最难发现的一类，只有逐节点对比能一次兜住。

⚠️ **逐节点比对按索引对齐，结构重排时它会满屏红**（2026-12-12 设置面板加左侧分类栏，182→221
个元素、138 处「位移噪声」）。所以另有一条**按 id 集合比对**：与顺序无关，只问「丢没丢 / 多没多」。
重排面板时先看这条 —— 它绿了才说明旧模块取节点的钩子一个没少；索引那条红了是预期的。
同理，**基线缺失现在会显式报红**（旧写法 `continue` 跳过，导致 `notifyScrim` 合并后一直没有基线、
这个最复杂的抽屉其实从没被验过）。

其余断言：

- **id 无重复**（118 个）。重复的挂载点会让 `getElementById` 只拿到第一个，另一份是死 DOM。
- **五个抽屉各用自己的真实打开函数**（`setSettingsOpen(true)` / `openNotifyDrawer('rec')` /
  `openAiDrawer` / `openEpgGrid` / `openWatchDrawer`），再用通用 `closeDrawer` 关。
  注意**没有**通用的 `openDrawer`。一起看的打开函数有前置闸（无 watchApi 直接 toast 返回），
  脚本用 `addInitScript` 注入一个不可达端点把闸门放过去。
- **内容真渲染**：打开后 `#srcList` / `#ruleChannel` / `#aiQuick` / `#egScroll` /
  `#watchLobby` 必须被旧代码填上子节点。这条防的是「容器搬丢了，打开是空白」。
- **旧代码能写 Vue 渲染的控件**：点 `#setTheme` 的「深色」，`.on` 要从浅色挪到深色。
  这条是「静态组件契约」的运行期证据。
- Escape 关最上层、点设置遮罩空白处关闭。

真机侧只能靠截图 + OCR，判据要用**抽屉内容独有文字**（频道列表密度 / 立即录制 / 添加预约 /
缩放 / 今晚看点），不要用标题——鼠标悬停在顶栏按钮上时 WKWebView 会弹原生 tooltip，
标题会被读出第二次，制造「关不掉」的假红。另外 `closeTopDrawer()` 一次只关一个抽屉，
测试脚本开头要连按 Esc 清场。

### 2.6e 顶栏计算样式快照（B 版 P5a 起）

```bash
node tools/smoke/topbar-style.js                            # 与基线比对（浅色 + 深色各一轮）
node tools/smoke/topbar-style.js --write                    # 故意改视觉后重采基线（慎用）
node tools/smoke/topbar-style.js --against http://127.0.0.1:39117   # 与另一份代码 A/B 比，不碰基线
```

> 2026-12-16：旧 Swift 壳 `mac-app/` 已移除，原真机（WKWebView）复核工具 `tools/smoke/topbar-style-app.js` 随之删除
> （删除前实测 452 项同值 0 差异）；当前真机验证统一走 `bash tools/smoke/tauri-shell.sh`。

顶栏**不改标记**、只把外观从 `web/styles.css` 换成 `theme.css` 里的 `--color-*` token，
所以抽屉那套结构快照看不见这类风险。判据只能是「每个元素的计算样式与换之前逐字相等」。

| 项 | 口径 |
|---|---|
| 元素身份 | `id`；没 id 的用「序号 + tag + 第一个 class」，DOM 顺序必须一致 |
| 规模 | 29 个元素 × 2 套主题 = 58 个位形 |
| 严格相等 | 颜色 / 字号 / 字重 / 字距 / 行高 / 字体栈 / 圆角 / 阴影 / 透明度 / 定位 / 对齐 / transition |
| 容差 ±1px | rect 与 width / height / padding / margin / gap（字体度量有亚像素差，这类漂移不值得拦） |

基线 `tools/test/fixtures/topbar-style.json` 是用**改造前**的代码（`af73bb9`）采的，
所以它证明的是「P5a 前后零变化」，不是「我觉得现在这样挺好」。

<!-- 2026-12-16：旧 Swift 壳移除，原真机 WKWebView 复核表（topbar-style-app.js）为历史记录，已删；真机验证走 tools/smoke/tauri-shell.sh -->

### 2.6f 逐面计算样式快照（B 版 P5b 起）

`topbar-style.js` 只认顶栏，P5b 把它通用化成 `face-style.js`：一面一 fixture、一面可多步骤。

```bash
node tools/smoke/face-style.js --face rail                  # 侧栏（分类行 / 频道卡片 / 页脚计数）
node tools/smoke/face-style.js --face now                   # 播放信息条 + 控制条
node tools/smoke/face-style.js --face drawers               # 五个抽屉（提醒面板两段各一轮）
node tools/smoke/face-style.js --face stage                 # 画面区浮层（空状态 / 暂停徽标 / 角标）
node tools/smoke/face-style.js --face chrome                # 访问门 / 通话条 / 节目单面板 / toast
node tools/smoke/face-style.js --face drawers --write       # 故意改视觉后重采基线（慎用）
node tools/smoke/face-style.js --face rail --against http://127.0.0.1:39118   # 与另一份代码 A/B 比
```

| 面 | 元素数 / 主题 | fixture |
|---|---|---|
| `rail` | 274 | `face-style-rail.json`（180KB） |
| `now` | 25（`#nowbar`）+ 27（`.playbar`） | `face-style-now.json` |
| `drawers` | settings 182 / rec 127 / book 91 / ai 28 / epggrid 1514 / watch 55 | `face-style-drawers.json` |
| `stage` | 42（`#screen` 整棵） | `face-style-stage.json` |
| `chrome` | auth 8 / watchbar 12 / epg 28 / toast 1 | `face-style-chrome.json` |

两步要用 `step.pre`（一段 JS，采样前执行）才能采到东西：

- `#authGate` / `#watchBar` / `#epg` 在静态标记里是 `hidden`，先 `hidden = false`；
- **节目单面板的内容是 `36-epg-ui.js` 按真实 EPG 生成的，冒烟环境没有 EPG → 默认空壳**
  （只采到 1 个元素，等于那 40 条 `.tl-*` 规则一条都没验）。所以 `pre` 里注入一段**同构标记**，
  两个版本注入同一段 HTML，比的仍然是「同一批选择器的计算样式」。这条别省——
  省了就是拿「1 个元素 0 处差异」冒充「整块零变化」。

口径与顶栏那份完全同源：属性表在 `tools/smoke/topbar-props.js` 单点维护（`STRICT` 25 条严格相等、
`LOOSE` 5 条 ±1px），三份 fixture 共用；元素身份 = `id`，没 id 用「序号 + tag + 第一个 class」。

⚠️ **必须冻住墙上时间**，否则每次跑结果都不一样：

```js
await page.clock.setFixedTime(new Date('2026-12-10T01:30:00+08:00'));
```

EPG 时间轴按「现在」排布、正在播的进度条按当前时刻算宽度，两次测量隔几分钟就漂几像素
（没冻的第一版：2010 个元素刷出上千条假红）。但**不能用 `page.clock.install()`**——那会连
`setTimeout` 一起冻住，App 的渲染轮询不跑，闸门空转。

★ **P5c 预演法**（P5c 之前用）：拿不准某面是否还在借 A 版 `:root` 兜底时，把 `styles.css` 里那几行旧
token 临时注释掉再跑一遍该面——**应该仍然 0 处差异**。2026-12-10 就是这么抓出 `.epg-day-label`
（画面侧 `#epg` 面板与 EPG 网格抽屉共用同一个 class，分类脚本按「面成员表」把它整块跳过了，
深色下背景会从 `rgba(255,122,84,.15)` 掉成写死的蓝）。A 版 `:root` 已在 P5c 删掉，这个方法
以后只在「有人又把 token 定义写回 styles.css」时才用得上（`theme-wiring.test.js` 会先红）。

★ **搬完一批规则怎么自查**：`--against` 指向**改造前那个 commit 的 worktree**
（`git worktree add /tmp/kt-x <sha>` + 另起端口），比的是「真的前后」，不是「自己和自己」。
若这一批里故意改了视觉（如 P5c 修 `--danger`），先看差异清单：**只落在预期元素上**才继续，
然后 `--write` 重采基线——重采是「确认无害」之后的动作，不是「差异太多就重采」。

### 2.6g 文字对比度审计（B 版 P6 起）

```bash
node tools/smoke/contrast.js            # 浅色 + 深色，主页（快）
node tools/smoke/contrast.js --deep     # 再加五个抽屉（提醒面板按两段各开一次）
```

换皮之后「更好看」可能等于「更看不清」，而 WCAG 只看数字：正文 4.5:1、大字 3.0:1。
它和 §2.6f 的分工是**互补的两个问题**：

| 闸门 | 回答什么 | 判据 |
|---|---|---|
| `face-style.js` | 「值搬得对不对」 | 计算样式与基线逐字相等 |
| `contrast.js` | 「值本身够不够看」 | 每个文本节点**真实的**前景/底色比值 ≥ 4.5 或 3.0 |

口径上有三处刻意保守（都是「算不出来就不许猜」）：

- **底色取「向上第一个不透明 `background-color`」**；遇到 `background-image`（渐变 scrim /
  台标图）**跳过并计数**——拿父元素纯色顶替就是假绿。
- **半透明背景色不当作底**（如 `.tag-g` 的 `rgba(63,185,111,.18)`），继续往上找。
  这让结果偏严：真实底色比找到的更暗，按它过线的一定真过线。徽章类颜色另做手工合成核对。
- **`opacity` 链 < 1 的整体跳过**（收藏星标 0.4 那类），声明色不等于渲染色。

大字号按 WCAG 定义（≥24px，或 ≥18.66px 且 bold）降到 3.0，否则 4.5。

纯 node 的那一半在 `theme-wiring.test.js`（「文字色在它真实的底上必须过 AA」）：
按 **token 组合**算 ink-2/ink-3/brand/ok/warn × 它们真实的底，跑 `run.sh` 就执行，
不用起浏览器。两个口径不一样，**交集**才可信——单测拦本地手滑，浏览器审计拦真实渲染。

### 2.6h 响应式布局几何（B 版 P7 起）

```bash
node tools/smoke/responsive.js                              # 与基线 fixture 比
node tools/smoke/responsive.js --write                      # 故意改布局后重采（慎用）
node tools/smoke/responsive.js --against http://127.0.0.1:39119   # 与另一份代码 A/B 比
```

五面快照全在 1440×900 采，`@media` 里的规则**一条都没进过闸门**。这条补上：

- 五档宽度 **1440 / 1080（侧栏收窄临界）/ 960 / 700 / 390（iPhone）** × 固定高 900
- 13 个布局契约锚点：`.topbar` / `.layout` / `.rail` / `.rail-toggle` / `.stage` / `.screen` /
  `.chans` / `.groups` / `.brand` / `.brand-name` / `.top-search-wrap` / `.stage-top` / `aside`
- 只比**几何**（rect / display / position / flexDirection / order / padding / overflowY /
  boxSizing / 字号 / 圆角 / aspect-ratio），**不比颜色**：A/B 两份代码常带配色差异，
  混在一起看会把布局差异淹掉
- 不遍历整棵 DOM：遍历会采到「列表渲染了几行」这种和数据有关的噪音

fixture 是 `tools/test/fixtures/responsive.json`（20KB）。判据来源：P7 把 `styles.css`
整份并入主题层时，先拿它对 `e16e434` 做 A/B（五档全 0 差异），**再** `--write` 入库。

### 2.6i 键盘焦点环（2026-12-10 界面优化 2 起）

```bash
node tools/smoke/focus-ring.js            # 主界面，浅色 + 深色
node tools/smoke/focus-ring.js --deep     # 再加五个抽屉（控件最多，发版前跑；约 2 分钟）
```

焦点环是唯一**鼠标用户一辈子看不见**的状态：改了 CSS 不会在任何截图里露出来，
所以它会安静地退化——要么整块没有环（全靠浏览器默认的 1px 系统蓝），要么画了环
但被 `overflow` 容器裁成「⌐」形。这条没有基线，判的是三条不变量：

- 键盘 Tab 到的每个可聚焦元素，要么有**品牌色 2px 实线环**，要么属于自带焦点态的
  输入框（`.top-search` / `.src-input` / `#authInput`，登记在脚本的 `SELF_STYLED` 里，
  新增一个就得登记）
- 环的**外接矩形完整可见**：不许被任何 `overflow` 容器或视口裁掉（容差 0.5px）
- 每个面至少走到 4 个元素——否则「0 个元素 0 处违规」是自欺（见 §2.6f 同样的教训）

两个真踩过的坑写在脚本头注释里：`outline` 会跟着 `transition` 插值（刚按完 Tab 读到的是
中间值，所以不匹配要等 320ms 复读，否则闸门自己造假红）；贴边元素要用内缩环
（`outline-offset: -2px`），外扩的环在贴容器左缘时必被裁。第三个坑（2026-12-28）：节目指南
视图的 `.eg-scroll` 贴着视口下沿，没有宽块时它自己成为 Tab 落点，外扩环被视口裁 4px ——
`body.guide-view .eg-scroll:focus-visible` 改内缩环（见 §3 同名坑位）。

实测覆盖：light/dark ×（主界面 + 五抽屉，提醒面板两段各一轮）= **116 个可聚焦元素**，
品牌环 90 个、自带焦点态 26 个。（十三改 114 → 118：页脚「一起看」键 +1、分类区节目指南入口
`.qbtn[data-guide]` 等 +3；十四改 118 → **116**：删掉行头那两颗宽松/紧凑按钮。
**变小必须能一句话说清少了谁**，说不清就是漏挂载点。）

### 2.6j 视觉体检（六指标，2026-12-10 界面优化 3 起）

```bash
node tools/audit/visual-metrics.js --deep          # 主界面 + 五抽屉，出 JSON + HTML 报告
node tools/audit/visual-metrics.js --deep --inject tools/audit/sabotage.css   # 自检：确认闸门会变红
```

AI 判断不了美丑，人也很难把"哪不对"讲成参数。这个脚本只做一件事：**把界面拍成数字**。
六个指标各自的阈值都取自 IPTVNator（同为 IPTV 桌面客户端）的 tokens/scale 与设计准则，
其中两条原则直接当判据用：*「mint marks focus and progress only」*、
*「Drive emphasis through selection state, not through constant decoration」*。

| 指标 | 量什么 | 参照 |
|---|---|---|
| M1 字号分层 | 有没有 ≥18px 的**标题档**（不是"几档"，是有没有断层） | 密档 11–15 每 1px 一档；密档到标题档跳 ≥3px |
| M2 间距节奏 | 落在 2px 步长上的占比，奇数清单单独列 | 100%，奇数 0 个 |
| M3 密度 / 留白 | 内容覆盖率、四边留白 | 面板 ≤88% 且左右留白对称；展示面 22%–38% |
| M4 左对齐 | 左边界簇数 + 偏离主网格比例 | 游离 ≤5%，簇 ≤6 |
| M5 强调色通胀 | 品牌橙落在多少承载元素上 | ≤8% |
| M6 同类一致性 | 按钮/卡片/输入框各有几种圆角、边框、内衬 | 每类 1 种 |

**指标有适用范围（不是放水）**：顶栏是 chrome 面，不判层级/密度/配色；侧栏是列表型，
天然铺满不判密度；画面区主体是视频块，不判密度与对齐；EPG 是时间轴网格，判"左对齐"
等于判它不该是网格。豁免写在 `judge(m, kind)` 里，逐条有注释。

#### 这条闸门自己踩过的五个坑（改口径前必读）

1. **坐标系必须相对区域**：`getBoundingClientRect` 是视口坐标，拿它算侧栏留白会得到
   `-1183px`。所有几何量一律减区域原点，超界丢弃。
2. **两列布局只测行首**：同一父节点下文档序第一个文本元素。右列控件（label + 控件、
   节目名 + 时间）本来就该另起一列。
3. **左边界要量文本起点，不是边框盒**：`padding-left:16px` 的元素盒边在 21、字从 37 开始。
   拿盒边算，区块标题会被判成"比抽屉标题右缩 1px"的游离项。
4. **行内元素不参与对齐**：`display:inline*` 的 left 由文字排版流决定。`⇧⌘T` 这种
   kbd 胶囊跟着句子往下排，算进对齐等于要求"每句话里每个词都从同一列开始"。
5. **颜色要先合成 alpha**：EPG 节目块画的是 `rgba(232,89,12,.09)` —— 9% 品牌橙盖在浅底上，
   合成后 `l≈0.94`，眼睛看到的是浅灰米色。不合成直接读声明值，130 个块被算成
   "品牌色铺满"，EPG 直接判 33% 死。另外品牌家族按**色相 ±15°** 认，不用 0–60° 大扫
   （那个区间顺手把 danger 红 3.6° 也算成品牌橙）。
6. **覆盖率对"卡片式表单"没有分辨力**：22%–38% 是给展示型界面（卡片墙、仪表盘）的，套到
   设置/录制/预约/一起看这些抽屉上必然全红。因为每个设置组都是一张带底色+边框的卡片，
   覆盖率 ≈「1 − 区块间隙占比」，跟挤不挤无关 —— 实测设置面板覆盖率 84%，但行距中位
   **63px**、一屏 11 行，一点不挤；把区块间隙 18→24、行内衬 12→14，覆盖率几乎不动。
   现在按 kind 分档：panel 只查上界 88% + 左右留白对称（≥12px 且差 ≤6px），grid 直接不判
   （时间轴天然铺满）。**"够不够空"是产品判断，脚本只报实测值，不替人拍板。**

第 3/4/5 条都是同一类错误：**量了眼睛看不见的东西**。改完必须重跑
`--inject tools/audit/sabotage.css`，确认对应指标还会变红（实测：M1/M2/M3/M5 变 BAD、
M4 变 WARN）。不会变红的闸门等于没有闸门。

#### 这一轮真正抓出来的界面缺陷（不是指标问题）

- **录制抽屉搜索框的右边框是残缺的**：`#recSearch` 在 Vue 模板里写死 `style="width:100%"`，
  而主题层给 `#notifyScrim` 的 section 直接子元素加了左右 16px 外边距 ——
  100% 量的是 section 内容宽，再加 32px 外边距就溢出，又被 section 的 `overflow:hidden`
  裁掉，实测右边框距面板边缘只剩 **5px**。改法：模板去掉内联宽度，主题层用
  `width: calc(100% - 32px)`。**教训：满宽 + 外边距必须用 calc，别用 100%。**
- **区块之间没有分组感**：`.settings-body` 间隙 18px（孤值）夹在两张卡片中间，读起来是一张
  连续大表；改 24px（等于行内衬两倍），分组靠"空白 > 内衬"就能读出来。行内衬 12→14，
  让行高 52px 里文字不再是"上下各 12px"的表格感。

#### 2026-12-10 收口结果

M1 加 18/22 两档标题字号 → 九面全 OK；M2 清掉主题层 28 处奇数间距 → 九面 100% 落在
2px 步长；M4/M5/M6 在口径修正后全 OK；M3 按 kind 分档后 5 个面板全 OK（实测覆盖率
84/80/73/22/64%，左右留白 20/21 对称）。**九面 ❌ 0 条。**

### 2.6k 设计四维：字体 / 图标 / 动效 / 空态（2026-12-11 起）

这四样是六指标**量不出来**的部分（指标只能判"字号有几档""间距是否成节奏"，
判不出"这套字体在 Windows 上是不是散架了"）。处理方式与六指标一致：先出选项让人挑，
选中后**落地成 token 或闸门**，保证不会被下一次改动无意抹掉。

| 维度 | 选型 | 落地位置 | 闸门 |
|---|---|---|---|
| 字体 | 系统字体 · 双端锁定 | `--font-sans`（`theme.css` 的 `:root`） | 无静态卡（取值唯一）；改动靠 §2.6e/§2.6f 快照发现 |
| 图标 | 线性 1.8px + 清掉符号字形 | `ICON_PATHS`（`web/js/00-core.js`）+ `.ico` 规则 | `tools/test/icons.lint.js`；三条几何约束见 `docs/ui-contract.md` §8 |
| 动效 | 三档时长 + 只用 ease-out | `--dur-*` / `--ease-out` | `tools/test/tokens.lint.js` 第 6 条 |
| 空态 | 文字 + 一枚线性图标 | `.empty-block`（`theme.css`） | 无（结构在 Vue 模板里，由 §2.6d 抽屉结构快照守） |

```bash
# 三条静态闸门（都挂在 tools/test/run.sh 里，跟单测一起跑）
node tools/test/icons.lint.js     # 代码里不许再把字符当图标
node tools/test/tokens.lint.js    # 过渡曲线/时长归位
bash tools/smoke/run-all.sh       # 结构 + 计算样式 + 对比度 + 响应式 + 焦点环
```

**样张**：`docs/audit/design-samples.html`（自包含，四维各一段，改动前后同屏）。
视觉模型读不了图，所以这四项的"好不好看"只能由人看样张拍板 —— 这也是为什么
每条选型都配了闸门：人只判断一次，之后机器保证不再跑偏。

#### 两条纪律（与六指标共用）

1. **闸门必须能红**。新增的 `icons.lint.js` 用"往 `70-epg-ai.js` 塞一个 ✓ 与 🎙"
   验证过会 FAIL；`tokens.lint.js` 第 6 条用"塞 `transition: color .3s ease-in`"
   验证过会 FAIL（3 条同时报）。不会变红的闸门等于没有闸门。
2. **重采基线前逐条核对差异**。这次四个改动后重采了 `topbar-style` / 五面
   `face-style` / `responsive` / `drawers-shape` 四类基线，每处差异都归到具体原因：
   - `fontFamily` 全站变化 → 字体栈；
   - `.fav` 从字符变 `<svg>`、`svg.ico` 新增节点 → 元素数与身份位移（侧栏 274→334）；
   - `★ 收藏` / `↺ 最近观看` 去掉字形 → `gname` 宽 42.6→26、63.4→52；
   - `div.controls` 宽 +2、`#pause` 宽 +5 → 图标 13px 比字符 8.2px 宽；
   - `settings-title` / `ov-title` 宽 −5% → 这是**Chrome 专属**变化（`-apple-system`
     不生效，旧栈拉丁走苹方；新栈走 SF），WKWebView 内两者一致；
   - `recEmpty` / `bookEmpty` 元素数 +5 → 空态三层结构。
3. **改一个图标的节点数 = 必须重采图标所在那一面**（2026-12-13 十七改补）。`face-style`
   的差异按文档序编号（`#86:button.chan`），少一条 `<path>` 后面全体前移一位。十七改把
   AI 键从 3 条 path 改 2 条，`--face rail` 报 350 处；逐条核对确认**只剩第 0 个字段（序号）
   在变**、几何与样式逐字段相同，才 `--write` 重采（432/433，各减 1）。**不要看见红就重采**，
   也不要把 350 处当回归去改布局。图标本身的几何纪律见 `docs/ui-contract.md` §8。


### 2.6l 侧栏分类区：快捷图标 + 下拉 + 视图切换（2026-12-11 起）

```bash
node tools/smoke/sidebar.js        # 含 9b 快捷图标、9c 视图切换共 33 条
node tools/smoke/sidebar-race.js   # 延迟加载下两段都渲染出来
```

分类区从 178px 的 7 行竖列表收成 74px 的三段控件（原因与取舍见 `docs/B-MIGRATION.md`
的 P2b）。新增的三条断言验的是**这一段独有的失败模式**，别处看不出来：

| 断言 | 守的是什么 |
|---|---|
| 快捷图标（`aria-label` + 计数）与 `railModel()` 里的 `ico` 项逐项一致 | 两段各自算一遍就会漂：改了一处忘了另一处 |
| 下拉选项与 `railModel()` 里的分类项逐项一致；`option[data-quick]` 恰好等于「快捷项正被选中」的个数 | 下拉**只列真实分类**；收藏 / 最近观看生效时临时补一项显示当前值，多补或少补都是谎报 |
| 下拉当前值 = `state.activeCat` | 模型改了、下拉没跟上（`curCat` 写成 `computed` 就会这样，见下） |
| 点收藏图标 → 只列收藏的台 + 下拉显示「收藏」；再点一次回到**原分类**而不是全部频道 | `lastReal` 由 `refresh()` 从模型回填，不在点击入口记（首屏 / 兜底 / 设置面板都会改 `activeCat`） |
| 切网格 → `.grid-mode` + 至少两列 + `settings.chanView` 落盘；切回还原 | 形态必须持久化，否则刷新就跳回列表 |

**`curCat` 不许写成 `computed`**：`state` 是旧模块持有的裸对象，`state.activeCat` 没有响应式
依赖，`computed` 读一次就永久缓存 —— 症状是「切到卫视后下拉被强行改回央视频、点收藏图标
下拉不动」。它必须是普通函数，失效交给依赖 `parts` 的 `allOpts` / `selVal`。

**网格列数是算出来的**：`repeat(auto-fill, minmax(92px, 1fr))`。下限写 96 时 224px 侧栏
可用 199px，`2*96+8 = 200` 差 1px 就掉回单列（900px 视口实测列数=1、卡片被拉成 199px 宽）。
（2026-12-12 起网格换成文字网格，下限改 96、gap 改 4、侧栏 300/236 两档，见 §2.6m。）

#### 这一轮的基线重采（逐条归因）

| 基线 | 差异 | 归因 |
|---|---|---|
| `face-style-rail.json` | 334 → 383 元素；`groups` 178→74、`overflow auto→visible`、`gap 2→6` | 结构换掉（`.gitem` 全没了），后续元素身份整体位移 |
| `face-style-drawers.json` | 仅 `span.eg-live` 宽 60.56→38.78、x +22 | 「正在播放」→「直播」（4 字变 2 字），上一轮遗留 |
| `responsive.json` | `.chans.y` 313→209、`.chans.h` +104、`.groups.h` 178→74；390px 档 `groups` 44→84 且 `flexDirection row→column` | 分类区省下 104px 全给了列表；移动端不再是横滑 chips |


### 2.6m 文字网格 + 顶栏工具化 + 红绿灯（2026-12-12 起）

```bash
node tools/smoke/topbar.js         # 顶栏只剩品牌 / 上报 3 个控件 / 页脚两键 / AI 在搜索行 / 36×36
node tools/smoke/sidebar.js        # 网格形态：至少两列 + 持久化 + 不显示节目行与胶囊
node tools/smoke/topbar-style.js   # 顶栏 6 个元素的计算样式快照（只剩 brand 子树）
```

这一轮改的是**观感**（无边框网格、只放图标、红绿灯下移），不是什么新功能，所以闸门也只能守
「不许退回去」的那几条硬指标：

| 断言 | 守的是什么 | 位置 |
|---|---|---|
| 顶栏只有一个子节点且是 `.brand` | 十三改把 `.top-tools` / `.stage-top` 整组删了；右端再冒出任何工具组都说明有人又往拖拽区里塞按钮 | `topbar.js` |
| `sendHeaderControls` 收到 3 个控件 | 这个数字是上报给原生拖动条穿透用的矩形数：少报一个，那个按钮的点击就被拖拽区吃掉。十三改后顶栏贡献 0，3 个全来自侧栏头顶 | `topbar.js` |
| 页脚顺序 `watchBtn,settingsBtn` + `watchInFoot` + `watchLeftOfSettings` | 十四改后页脚只剩两键（AI 搬去搜索行）；用「住在哪个容器里 + 相对谁的右缘」判，不用索引 | `topbar.js` |
| `#aiBtn` 住在 `.rail-search-row` 且排在 `.rail-search` 之后 | 「放在搜索框后面」这条要求本身。**不判几何**：网页端 `AI_SUPPORT` 为假时它是 hidden（0×0），量左右关系只会量到一个点 | `topbar.js` |
| 工具按钮无文字标签且统一 **36×36** | 「只放图标」+ 十四改「边栏按钮大一点」；`title` / `aria-label` 是唯一的名字，不能跟着一起删 | `topbar.js` |
| 网格至少两列 + 形态落盘 | 不许掉回单列（`minmax` 下限与侧栏宽度的联动），不许刷新即忘 | `sidebar.js` 9c |
| 网格里不显示节目行与「直播」胶囊 | 文字网格里没有它们的位置，出现即表示样式没生效 | `sidebar.js` 9c |

**红绿灯没有自动化闸门**，只有自检开关：`IPTV_WIN_PROBE=1` 启动会打印
`box.h=28 base=0 y=-12`，配合 `IPTV_EVAL` 拿到的 `searchCenterY=26` 对照即知对不对
（`y = -12` 表示整条标题栏下移 12px，灯心从 14 落到 26）。为什么不写进冒烟：这是原生层的
`NSWindow` 几何，无头浏览器里根本不存在那颗灯 —— 硬塞只会得到一条永远绿的空断言。

#### 这一轮的基线重采（逐条归因）

| 基线 | 差异 | 归因 |
|---|---|---|
| `face-style-rail.json` | 383 → 385 元素；`rail` 264→300、`padding` 10→12、`.qi` 17→20px | 侧栏加宽 + 图标放大；元素 +2 是 `list` 图标从 2 个 `<path>` 变成 1 path + 3 `<circle>` |
| `face-style-now.json` | 全部横向 −36px；`nowbar` 元素序号整体位移 | 侧栏宽度差；`aiBtn` / `watchBtn` 搬去顶栏（`NowBar` 少两个按钮） |
| `face-style-stage.json` / `face-style-chrome.json` | `playbar` / `epg` 等宽度 −36、x +36 | 同上，侧栏宽度差 |
| `topbar-style.json` | 29 → 37 元素 | 新增 `.top-tools`（2 个按钮 + 2 个 svg + 2 个 path）；`.screen-btn` 从「图标 + 文字」收成纯图标 |
| `responsive.json` | `.rail.w` 224→236（960/700 两档）、`.stage-top.position` static→absolute、`.chans.x` 10→12 | 断点宽度、工具组改绝对定位、侧栏内边距 |

#### 十三改的基线重采（2026-12-12，一起看搬页脚 + 删节目指南键）

| 基线 | 差异 | 归因 |
|---|---|---|
| `topbar-style.json` | 18 → **6** 元素 | `.top-tools`（`watchBtn` + svg + 5 path/circle）与 `.stage-top`（`gridBtn` + svg + rect + path）共 12 个元素随组删除；存活的 6 个（`.topbar` / `.brand` / `railExpand` / svg / rect / path）**值与顺序都没变**，所以是「一侧缺元素」而不是「值变了」 |
| `face-style-rail.json` | 440→446（浅）/ 441→447（深），新增 6 / 消失 0 | 新增 `watchBtn` + span + `svg.ico` + circle + 2 path（`users` 图标）；连带 `div.foot-btns` 32→66 宽、`#count` 左移 17（`space-between` 两段间隙各让 17，右缘仍 287） |
| `responsive.json` | 15 → 14 锚点（`.stage-top` 删除） | 其余 14 个锚点在五档宽度下**逐值相同** —— 中途 `.chans.h` 曾 619→612，那是页脚折行顶掉 7px 的连带，靠 `.count{white-space:nowrap}` + `≤960` 让出 logo 修好，不是采样误差 |

跑法上有一条：`responsive.json` 删锚点必须 `--write` 重采，不能靠「比对时跳过」——
比对是按基线里的 key 遍历的，留着旧 key 就是五档全红「现在没有」。

#### 十四改的基线重采（2026-12-12，设置固定尺寸 + 配置文件 + 侧栏按钮 36 + 删密度按钮 + AI 搬搜索行）

| 基线 | 差异 | 归因 |
|---|---|---|
| `face-style-rail.json` | 446→**434**（浅）/ 447→435（深），消失 13 / 新增 0 | 消失的全是 `.density-row` 那两颗按钮的子树（2 × button + span.ri + svg.ico + 2 path ≈ 12）与 `.rail-title-sub` 的收窄；`#aiBtn` 在网页端是 `hidden`，快照不采 0×0 元素，所以「新增 0」不是漏采 |
| `topbar-style.json` | 6 元素 → **0 处差异** | 十四改没碰顶栏。这一条每次都要跑：`railExpand` 住在 header 里，`.iconbtn` 尺寸变化最容易从这儿漏出去 |
| `face-style-drawers.json` | `.settings` 高 495.5 → **680**、`.set-shell` / `.settings-body` 437.5 → 622 | 面板从「内容撑高」改成固定高度（固定值的来历见 `ui-contract.md`：按 App 里连接页 605 + 58 面板头 + 17 余量） |
| `drawers.json` | settingsScrim 节点 221 → **230**；id 集合 49 → 53（+`cfgPath`/`cfgExport`/`cfgImport`/`cfgReveal`） | 「通用」页末尾新增配置文件区块（1 个 row + 4 个 id 节点） |
| `responsive.json` | 五档：`.rail-search.h` 32→36、`.rail-notify` x/y/w/h（32→36）、`.rail-title-sub.h` 50→48、`.chans.y` +2 / `.chans.h` −6 | 侧栏按钮 32→36 + 密度组删除；`.chans` 的 6px 是页脚与行头的连带（改了侧栏就一定会动列表高度，属于预期内） |

⚠️ **`face-style-rail` 的差异数是 407，远大于元素数变化**——那是每个被移动的后代各自
报一条「位置/尺寸」。归因时按 **KEYED=1** 看 key 分布：本轮只出现
`railToggle / themeToggle / notifyBtn / .rail-title-sub / .rail-search / 各自的 svg·path·span.ri`，
没有第三种 key 卷进来，才算「全部来自这次改动」。


### 2.6n 画面右上角流信息面板（2026-12-12 起）

```bash
node tools/smoke/stage.js          # 第 6 节：开合 / 内容 / 不穿透 / 叠放几何
node tools/smoke/face-style.js --face stage   # 56 个元素的计算样式快照
```

```bash
node --check web/js/50-bindings.js
node --check web/js/51-keys.js
node --check web/js/52-fs.js
node --check web/js/53-streaminfo.js
```

面板本身没有"对错"可判（显示什么取决于内核能吐出什么），所以闸门守的是四条**行为契约**：

| 断言 | 守的是什么 | 位置 |
|---|---|---|
| 点图标开 / 再点关 / `aria-expanded` 同步 | 开合只有一个入口，状态不能靠 `hidden` 单边推断（无障碍要读 aria） | `stage.js` 6 |
| 点面板内部不关、`#pause` 文本不变 | 面板在 `#screen` 里，冒泡上去就是"点画面 = 暂停"；白名单少一个选择器就静默变暂停 | `stage.js` 6 |
| 未起播给提示语、起播后 ≥8 行且地址是 `https?://` | 不许铺空表，也不许把 `channel.url` 原样贴出来（要 `resolvePlayUrl` 之后的值） | `stage.js` 6 |
| 起播后「画面」行有分辨率 / 编码位深 / 帧率码率，清空读数回落到「—」 | 这一行过去永远写「网页侧读不到」（mpv 渲染在自己图层，`#video` 恒 0×0）。现在靠原生侧上报，**塞假读数验拼接**，再清空验「不许编造」 | `stage.js` 6 |
| 静置 5s 进 `.idle`（opacity 0 + `pointer-events:none`），mousemove 立刻回来，面板开着不隐身 | 「5s 后隐藏、鼠标移过去才显示」是用户要求本身。**必须等真实时间**：换成假计时器就得改产品代码，而不测时间的闸门拦不住把 5000 写成 50000 | `stage.js` 6 |
| 全屏时信息按钮与角标 / 控制条**矩形不相交**，四边都在 `#screen` 内 | 按钮挪到 `20%/20%` 后与角标成了斜对角，「间隙 10、垂直中心差 ≤4」永远不成立 —— 判据换成「不遮挡」，这也是用户原话。**这条补的是 `face-style` 的盲区**：`.screen-chip` 平时 `display:none`，快照里是 `0×0`，把 `right` 改回去也照不出差异 | `stage.js` 6 |

最后一条的测法：临时 `body.classList.add('fs-mode')` + `chip.hidden = false` + 填探针文本
（空文本宽度为 0，量不出真实右边），量完还原。**「只在某个模式下才存在」的元素，计算样式快照
永远拍不到，只能写显式几何断言** —— 与 `face-style` 的 `post` 注入是同一类问题的两种解法。

基线重采：`face-style-stage.json` 50 → 56 元素。6 个新元素 = `#streamInfoBtn` + 它的
`svg` / `circle` / `path` / `circle` + 空 `#streamInfoPop`。逐条对数，无其他元素变值
（`#screenChip` 的 `right` 变化不在快照里，原因见上）。

### 2.6o 信息条重排 + 顶栏收紧（2026-12-12 起）

```bash
node tools/smoke/stage.js          # 第 7 节：收藏星 / 走马灯 / 图标键 / 两枚图标不同形
node tools/smoke/topbar.js         # 胶囊 220 / 两侧 8px / 所有图标 17×17
node tools/smoke/layer-probe.js    # 「三个事实事件各 1 个订阅者」——这条会拦住多订阅
```

| 断言 | 守的是什么 | 位置 |
|---|---|---|
| 搜索胶囊宽 220 | 这个数同时是两侧锚点 `calc(50% ± min(110px,11.5vw) ± 8px)` 的**两倍基准**，改一处忘另一处立刻红 | `topbar.js` |
| 顶栏所有可见图标 17×17 | 「左右图标一样大」这条要求本身。只量 `width>0` 的：hidden 按钮是 0×0，那是「没显示」不是「小」 | `topbar.js` |
| `#aiBtn` 与 `#hqBtn` 的 svg innerHTML 不同 | 这两枚曾经是**同一段 sparkle 路径**，复制粘贴就会再撞一次 | `stage.js` 7 |
| 短名不滚 / 长名滚 / 第二份副本参与排版 / 时长按 40px/s 算 | 走马灯只在需要时动。`display:none` 的第二份副本是「不滚」的判据 —— 少了它短名也会拖出一条空白尾巴 | `stage.js` 7 |
| 收藏星：无频道隐藏 / 点击翻转 `aria-pressed` | 星是按钮不是装饰（点不动就是死键）；未播放时不挂一颗空心星 | `stage.js` 7 |
| 外部播放器按钮：1 个 svg、无文字 | 原来那句 `textContent = '用 X 打开'` 会把图标冲成空方块 | `stage.js` 7 |
| 三个事实事件各 1 个订阅者（`1/1/1`） | **一个事实事件只有一个重画入口**。信息条的两块最初自己 `bus.on(prefs:changed)`，立刻变 2 个 → 必须挂进已有 handler | `layer-probe.js` |
| 控制条可见键**没有文字节点**（`textContent === ''` 且无 `.ctl-label`） | 2026-12-12 五改：「播放区去掉文字」。判据不能是「文案等于空字符串」这一条 —— 只查它，一个残留的 `.ctl-label` 空 span 也会过 | `stage.js` 2 |
| 控制条图标 **≥18px 且同尺寸**；可见键都是 **36×36** | 「更换大一点的图标」+ 去掉文案后仍要方键形状。⚠️ 只量 `offsetParent !== null` 的：`pipBtn`（无原生内核）与 `hqBtn`（无硬件加速）隐藏时 rect 是 0×0，混进来永远红；但可见键 <3 个也要判负，防变空断言 | `stage.js` 2 |
| 可见键 **边框 0 / 底色透明 / 无阴影**，音量容器同样 | 「还加了个框，更丑了」的可执行判据。这三样是 `.ctl` 在浅色面板上的默认外观，画面上必须全部抵消；只量 `:rest`，hover 的圆形高亮是**故意**的（标准播放器都这样） | `stage.js` 2 |
| `setPauseUI` 两档 `innerHTML` 不同、都没有文字、图标 ≥16 | 暂停键改成纯图形后，「现在能不能切」只能靠图形差异证明。旧的「文案 = 播放/暂停」已随 `#hqLabel` 一起作废 | `stage.js` 4b |

**基线重采 3 份，另 2 份不用动**：`face-style-now`、`topbar-style`、`responsive` 是结构/几何
真变了；`face-style-stage` 与 `face-style-chrome` 那 40 处差异在「条高稳定 34」之后自动归零，
**这正好是归因正确的反证** —— 如果它们还需要重采，说明改的就不只是信息条。

### 2.6p 频道卡浮标 + 台标无框 + 网格台标 + 密度开关（2026-12-12 起，同日二改）

```bash
node tools/smoke/chan-card.js        # 台标无框 / 胶囊与星不叠 / 星纵向居中 / 网格台标 / 计数字号 / catTitle / 密度开关
node tools/smoke/sidebar.js          # 快捷按钮只剩两个（节目指南那个不算）
node tools/smoke/sidebar-race.js     # 延迟 31/32 各 300ms，侧栏仍能起来
node tools/smoke/face-style.js --face rail    # 404 元素的计算样式快照（新增 .rail-resizer）
node tools/smoke/face-style.js --face stage   # 56 元素（信息按钮挪到 10%/10%）
node tools/smoke/face-style.js --face now     # 33 元素（收藏星容器 28、svg 18）
node tools/smoke/stage.js            # 第 6 节含「信息按钮在 10%/10%」、第 7 节含「收藏星已放大」
node tools/smoke/responsive.js       # 五档几何（1440 起顶栏/舞台 x=300、960/700 档 x=236）
node tools/smoke/rail-manage.js      # 侧栏：到顶同色 / 拖拽 / 收边 / 收起记忆（见 §2.6q）
```

| 断言 | 守的是什么 | 位置 |
|---|---|---|
| 台标**无垫底色**（`rgba(0,0,0,0)`）**且无描边**（`0px none`） | 这条换过三次：`--color-logo-bg`（近纯黑，铺出来是一列黑方块）→ `--color-logo-plate` 浅底 + 1px 描边（用户：「那个框框去掉」）→ 背景描边全归零。`face-style` 只记 `backgroundColor` 的**值**，它不知道「有值」就等于「一个看得见的方框」，所以只能单独量 | `chan-card.js` 1 |
| 角标与收藏星**矩形不相交** + `gap ≥ 2` | 「放右上角但要注意遮挡」。绝对定位是不遮挡的前提：两块都进 `.col` 的排版流，`.compact` 密度下（卡高 53 → 45）会直接叠成团。二改 `gap=11`，三改星纵向居中后收到 **7**（预期变化） | `chan-card.js` 2 |
| 角标中心在卡片上半、星中心在下半 | 只判「不相交」不够 —— 两块挤在同一侧半区也可以不相交。比垂直中心与卡片中点，别比 `chipTop < favBottom`（同一侧边距下恒真） | `chan-card.js` 2 |
| 星在「角标底边 → 卡片底边」那段带里**居中**（中心距上下各一半，±2px） | 「角标下面的收藏图标，帮我纵向居中」。判据只能是实测中心与带中点的距离：快照记不住「`bottom:0 + margin-block:auto` 等于居中」，也记不住「写死 `bottom:3` 在两种密度下必有一种偏」。紧凑密度（卡高 45、角标 16）要单独再量一次 | `chan-card.js` 2 |
| 「直播」**贴住内边距盒的 top/right**（都为 0） | 「往上挪，可以变成角标」的可执行判据。快照只记 `top/right` 的**值**，不记「0 意味着贴边、3 意味着浮在卡内」 | `chan-card.js` 2 |
| 角标 `border-radius` = `0 / 卡片圆角-1 / 0 / --radius-btn` | 四个角全圆是浮在卡上的胶囊，**两个角贴边才是角标**；外上角不跟卡片内圆角走会从轮廓里戳出来。这条只能比四个值，快照不会告诉你组合的语义 | `chan-card.js` 2 |
| 收藏星图形 **≤14**（原 16）且容器 > 图形 | 「收藏图标变小一点」。容器必须大于图形：星是卡内的小按钮，没有误触缓冲就会出现「想点星却切了台」 | `chan-card.js` 2 |
| 网格形态台标 `display ≠ none` 且宽高 > 0，台名仍有 ≥60px | 上一版为了台名宽度把网格台标整个去掉，这一版回来了就必须占位（40×22 上对齐），不能只是 `visibility:hidden` 留个空位 | `chan-card.js` 3 |
| 计数 `font-size ≥ 13` | 用户要求「放大几个字号」；顺带 `tabular-nums`（数字跳动时宽度不变） | `chan-card.js` 4 |
| `#catTitle` 存在、文本为空、高 0 | 「分类」两字删掉，但**锚点节点不能删** —— `20-pwa-boot.js:84` 的 `renderView()` 会取它（缺了打 warn） | `chan-card.js` 5 |
| 行头字号 **≥13**（原 11）、文字 = 「频道」、`.dbtn` / `.density-row` 计数 **= 0** | 「『频道』两个字变大一点」+ 十四改「去掉宽松和紧凑列表图标」的直接读数；按钮回来即红 | `chan-card.js` 6 |
| `saveSettings({density:'compact'})` 仍让卡片变矮（53 → 45）且可还原 | 删的是**入口**不是**能力**。⚠️ 第 3 节把视图切成网格后没切回来 —— 网格卡高 79/81 且不走 `.compact` 那一套，不先点回列表就会量到「没变化」 | `chan-card.js` 6 |
| 信息条收藏星 `svg ≥16` 且容器 `≥26` | 用户要放大的是**台名旁边这颗**（13 → 18、22 → 28），不是侧栏卡片里那颗。快照记得到这两个值，但区分不了「故意改的」和「改坏了」——重采基线时手一滑就把缩小版当新常态，这条断言是给重采加的刹车 | `stage.js` 7 |
| `#streamInfoBtn` 在画面区右上**十分之一处**且四边都在框内 | 「信息图标挪到右上角十分之一处」。`top:10% right:10%` 快照记得到，但记不到「有没有压到角标 / 控制条」——所以同时断四边留白 > 0。面板宽度跟着放开到 `min(340px, calc(90% - 16px))`：右边距少了 10%，不同步会凭空白窄 | `stage.js` 6 |
| 快捷按钮只剩 2 个（`.quick-row .qbtn:not([data-guide])`） | 节目指南是第 3 个按钮但**不是分类快捷项**。`sidebar.js` / `sidebar-race.js` 里的选择器要同步排除它，否则会去读不存在的 `.qn` 而崩 | `sidebar.js` 9b/9c |

**基线重采 4 份（二改后）**：`face-style-rail`（385 → 393 → **403**，行头改 flex + 新增
`span.rt-txt` / `span.density-row` / 2×`button.dbtn` / 2×svg / 3×path）、`face-style-now`
（**33**，nowFav 22→28 且内部 svg 13→18）、`responsive`（`.chans.y` 174.5 → **184**、
`.chans.h` 670.5 → **661** —— 行头 34.5 → 44，列表被推下 9.5px 并矮 9.5px）、`topbar-style`
（机器人图标 `circle→path` / `path→rect`，5 处元素身份变化）。
重采前逐条核对过差异来源，不是「红了一律重采」。

⚠️ **`chan-card.js` 里读 DOM 要等两帧**：Vue 的 `renderList()` 只 bump 版本号，
真正的节点在下一个 tick 才出现。`page.evaluate` 里同步读会拿到旧节点，症状是「no chip/fav」
—— 改成 `async` + 双 `requestAnimationFrame`。顶层 `const` 落在全局词法环境，
`page.evaluate` 的 eval 看不见，用 `page.addScriptTag` 桥接 `window.__R = {state, renderList, …}`。

⚠️ **改了 `.vue` 只跑 `build:theme` 不够**：侧栏产物是 `b-sidebar.js`（`build:lib`，
`b-theme.css` 归 `build:theme`）。症状是冒烟报「侧栏仍是 6 个快捷按钮」，而源码里明明改过了。

### 2.6q 侧栏到顶 / 拖宽 / 收起记忆（2026-12-12 四改；五改补头顶那排；八改右移；十二改三键）

```bash
node tools/smoke/rail-manage.js        # 全量 37 条，含拖动、收边、记忆、收起可逆、外观键、提醒键
node tools/smoke/topbar.js             # 顶栏左缘接住侧栏右缘（--rail-w 单一源）+ 抽屉键搬家
node tools/smoke/responsive.js         # 五档：1440/1080 x=300、960/700 x=236、390 是普通流
```

这是这一轮**唯一的新功能**。它是唯一「没有既有快照可回退、也没有既有断言会红」的一条 ——
拖不动、宽度没记住、收起后顶栏留空档，不单独守就没人知道。

| 断言 | 守的是什么 | 位置 |
|---|---|---|
| `.rail` `position:fixed`、`left/top = 0`、高 = 视口高（±1） | 「**到顶**」。判据必须是 fixed + 高度等于视口，只查 `top:0` 不够 —— flex 排在顶栏下面时 top 也是 0 | `rail-manage.js` |
| 侧栏底色 = 顶栏底色（**比两者相等，不写死 rgb**） | 「**同色系**」是相对关系。写死颜色在换皮肤那天会变假红；改造前是 `--color-sidebar` 灰一档，所以这条当年会红 | `rail-manage.js` |
| `topbar.left === rail.right` 且 `layout.left === rail.right` | `--rail-w` **唯一宽度源**。任一处把 300 抄成字面量，这里立刻差几十像素 | `rail-manage.js` + `topbar.js` |
| 拖 +80 → 宽 380，且顶栏/舞台同步 | 「**横向拉拽**」且是「一起动」。只动侧栏说明有人写了第二个宽度 | `rail-manage.js` |
| 拖动中 `localStorage.railWidth` **仍是旧值** | 「松手才落盘」。一次拖几十帧，每帧写 localStorage 会把它写爆；这条错了肉眼看不出来 | `rail-manage.js` |
| 收边 220 / 460；双击复位 300 | 下限防拖成 0、上限防把舞台挤没。数值必须与 `14-shell-mobile.js` 的 `railClamp` **一致**，不一致的表现是「拖到 210 松手、下次启动弹回 220」 | `rail-manage.js` |
| 收起后 `display:none` 且 `topbar.left === 0`、`layout.left === 0` | 收起不能只藏侧栏 —— 那会在左边留一条 300px 的空带 | `rail-manage.js` |
| 刷新后 `collapsed:true` 且 `railWidth` 仍在；展开回原宽度 | 「**记忆**」，且**收起与宽度是两个独立状态**（收起不许把宽度清掉） | `rail-manage.js` |
| 960 / 700 档 `topbar.x = 236` | 内联 `--rail-w` 会压死媒体查询。这条红过：第一版 700–960 全是 300，舞台被挤 64px | `responsive.js` |
| 默认态：`#railToggle` 可见且父节点是 `.rail`；`#railExpand` 不可见 | 「**搬到边栏**」。判据必须是「住在哪儿」，只查 id 存在 —— id 存在但它还在顶栏时，这条会假绿 | `rail-manage.js` + `topbar.js` |
| `.rail-head` 底边 === `.topbar` 底边；这排**按右缘对齐**（最右那颗键的右缘 = 侧栏右缘 − 1 边框 − 12 内衬，三颗键都在右半边，外观紧挨提醒左边 4px） | 「**两排图标顶在同一条线上**」+ 八改「排在边栏顶部右侧」。判据用**右缘**不用左缘：左缘随栏宽变，右缘才是「靠右」本身。⚠️ 别写死 `justify-content === 'flex-end'` —— Chrome 的计算值是 `flow-end`、WKWebView 是 `flex-end`，同一份 CSS 两个词 | `rail-manage.js` |
| 收起后：`railToggle` 不可见 **且** `railExpand` 可见；展开后反过来 | 「**收得起、展得开**」。侧栏一藏里面那颗键就没了，没有回程键就是死键。同时守「两个键永不同时出现」 | `rail-manage.js` |
| 点外观键 → `data-theme` 翻转 + 图标路径变化 + 可访问名翻转 + 写进设置；再点回原样 | 外观键接的是 `dataset.theme` 那一处真相。只验图标 = 只画了张图；只验属性 = 图标没跟上 | `rail-manage.js` |

- ⚠️ **量拖拽要按「当前」热区坐标起手**：收边到 220 之后拖拽条自己右移到 216，沿用上一轮
  的 x 等于按在空处，手势根本没开始（第一版就这么红在「拖到最右」那条上）。
- ⚠️ **`rail-manage.js` 只跑桌面档**：≤640 那档 `.rail-resizer` 是 `display:none`、侧栏回到
  普通流，拖拽不存在。那一档由 `responsive.js` 的 390 锚点守。

### 2.6r 提醒浮层 + 设置补回预约页 + 三档配色皮肤（2026-12-13 十五改）

```bash
node tools/smoke/health.js             # segTabs 判据换成 #notifyScrim [data-nsec] === 2
node tools/smoke/drawers-shape.js      # 结构基线重采（id 在 settingsScrim / notifyScrim 之间搬了 15 个）
bash tools/smoke/run-all.sh            # 全量
```

这一轮**没有新增闸门**，改的是三条既有判据的**口径**，以及一批基线的重采。三条口径各自
对应一个「原来能守、改完就守不住」的点：

| 断言 | 口径变化 | 为什么必须改 |
|---|---|---|
| `health.js` 的 `segTabs` | `#notifyTabs [data-nseg]` ×2 且 `[data-npane]` ×2 → `#notifyScrim [data-nsec]` ×2 | 分段条整个删了（两份清单同时可见）。不改就是「面板明明正常、闸门天天红」，改天有人把它注释掉就真失守了 |
| `drawers-shape.js` 的 `CONTENT.notifyScrim` | `['ruleChannel']` → `['bookEmpty']` | 唯一「打开后被旧代码填满」的容器（频道下拉）搬进了设置页。清单容器天生可以为空，只能退到验空态三件套 —— 这条判据变弱了，**清单渲染改由 62-book / 60-rec 的单测与真机复验兜**，别指望它 |
| `drawers-shape.js` 的 id 集合 | 全量重采 | 15 个 id 从 `notifyScrim` 搬到 `settingsScrim`（预约 5 + 甘特 1 + 立即录制 3 + 定时录制 6），另新增 `setSkin` / `bookOpenList`，删掉 `notifyTabs` / `notifyPaneBook` / `notifyPaneRec`。**搬迁账要能对上**：丢的 18 = 搬走 15 + 删 3，多的 17 = 接收 15 + 新增 2 |

#### 十五改的基线重采（2026-12-13）

| 基线 | 变没变 | 说明 |
|---|---|---|
| `drawers.json` | **重采** | `settingsScrim` 230 → 291 节点、`notifyScrim` 只剩 32 节点（原是一个 860 宽抽屉的全部内容）；五个抽屉合计 422 |
| `face-style-*` / `responsive` | **不动** | 浮层与设置页不在这五面/五档的采样范围里（它们只取常驻面；抽屉面的基线由 `drawers-shape` 承担） |
| `topbar-style` | **不动** | 顶栏一个像素没动 |
| `theme.css` 皮肤块 | **新增 4 块** | 只加 `html[data-skin=…]` 两组（浅/深），默认皮肤一个值都没改 —— 所以 `data-skin` 缺省时全站视觉与改造前逐值相同，现有快照全绿就是这个的证明 |

- ⚠️ **皮肤块必须成对覆盖同一组 token**：`html[data-skin='x']`（0,1,1）会被自己的
  `[data-theme='dark']` 版（0,2,1）压过。深色块少写一个 token，它就会掉回浅色块的白值 ——
  在深色底上出现白卡，而且**只在切了皮肤又用深色时**才出现（三条基线都抓不到）。
- ⚠️ **浮层位置是 JS 算的**：`placeNotifyPopup()` 读铃铛 `rect` 写内联 `left/top`。
  量它的时候必须**先点开**再看几何 —— 直接量 `.settings-notify` 会拿到 CSS 兜底值
  （`calc(--rail-w + 10px)` / `top:168`），那不是实际位置。侧栏收起时铃铛 `rect` 全 0，
  函数会退到左上角，这是预期行为不是 bug。

### 2.6s 三档皮肤「看得出来」+ 色板闸门（2026-12-13 十六改）

```bash
node --test tools/test/skin-palette.test.js   # 新增，14 条（含在 run.sh 第 1 段里）
bash tools/test/run.sh                        # 92 → 全绿
```

十五改交付当天用户回的第一句话是「我这边切换主题，怎么没有变化？」。查下来链路全通：
`data-skin` 写对了、`settings.skin` 存下来了、`pageerror` 0、真机读五组 token 值也逐值正确。
**问题是三档太像**——整屏面积最大的四块颜色，两档之间的 ΔE 分别是 0.6 / 1.1 / 0.6 / 0.0。
ΔE < 3 就是肉眼不可辨，所以「点了没反应」是必然观感。

这类缺陷**现有闸门一个都抓不到**：`face-style` 基线在**默认档**采样（皮肤块改动不影响任何一条）、
`drawers-shape` 只数节点、对比度审计只问「读不读得清」不问「两档像不像」。

新增 `tools/test/skin-palette.test.js`，纯静态（直接读 `theme-next/src/theme/theme.css`，不起浏览器），
三组判据 14 条：

| 组 | 判据 | 条数 | 说明 |
|---|---|---|---|
| A 可读性 | 每档每组 mode 内部对比度：正文 ≥4.5 / ink-2 ≥6.4 / ink-3 ≥4.6 / on-brand ≥4.5 / on-danger ≥4.5 / sidebar·surface vs bg ≥1.02 | 6 | 六组（3 档 × 2 mode）各一遍 |
| B 可辨识 | 三档两两 ΔE（CIE76）：浅色 `bg`/`sidebar`/`brand`、深色 `bg`/`surface`/`brand`，阈值 4.5/4.5/4 | 2 | **这是本轮新增的核心判据** |
| C 结构 | 每块的 16 个 `--color-*` + 4 条 `--shadow-*` 必须齐全 | 6 | 缺一个会静默继承上一层（深色块缺 → 黑底白卡；浅色块缺 → 纸皮肤里一条冷灰线） |

- ⚠️ **判据要挑该模式下的主导色块**：深色 `sidebar` 从 `#12151b` 改到 `#15181d` 已经是
  「明显不一样」，ΔE 却只有 1.6 —— 暗部 L 值域只有 0–15，ΔE 被压扁。深色改用 `surface`
  （卡片的抬升高度才是暗色下主导观感的量）。**同 §「量了眼睛看不见的东西」。**
- ⚠️ **对比度判据必须对准真实落点**：第一版写了 `danger on bg` 与 `danger on surface-2`，
  实测 4.38 / 4.20，两条都红。但 `danger` 作前景的四处（`.eg-live` / `.src-msg` / `.rec-err` /
  `.notif-ico.bad`）全落在 surface 或卡片面上，没有一处在页面底 —— 是判据错，不是色错。
  删掉那两条、保留有落点的组合，才是诚实做法。
- ⚠️ **闸门必须验证会红**：把石墨浅色 `bg` 临时改回 `#F6F6F7`，B 组立刻报
  `default↔graphite 的 --color-bg ΔE 0.6 < 4.5`。不会变红的闸门等于没有闸门。

#### 十六改的取值与验证数据

| 档 | 浅色 bg / sidebar / brand | 深色 bg / surface / brand |
|---|---|---|
| 默认 | `#f5f5f7` / `#eeeff2` / `#b8400a` | `#0e1014` / `#171b22` / `#ff7a54` |
| 石墨 | `#e4e9f1` / `#dde3ec` / `#3f5b86` | `#1a1d22` / `#242830` / `#93b4e0` |
| 宣纸 | `#faf3e4` / `#f4ebda` / `#9a3412` | `#221a0d` / `#2b2114` / `#e8834a` |

> 2026-12-17 二十改：石墨 brand 由 `#a83a0f`/`#ff8a5c` 改为冷钢青 `#3f5b86`/`#93b4e0`（与框线同源）；
> 宣纸补 `--color-brand-from/to`（`#b85a30→#6e230a` / `#ee9a68→#d96f36`）；青瓷/靛蓝浅色
> `--color-on-brand` 由取空的 `var(--kt-on-dark)` 改实写 `#ffffff`。审计口径：枚举五肤×浅深
> `getComputedStyle(html)` 全部自定义属性 + 关过渡后扫全部可见元素（含伪元素）计算色是否残留
> 默认档品牌字面量（`184,64,10` / `232,89,12` / `255,159,69` / `255,78,107` 等）：修后石墨/宣纸/
> 青瓷/靛蓝浅深全部 0 处，默认档 105 处（其自身色板）。

- 默认档**一个值都没改**（线上观感不变），只动石墨与宣纸。
- 两档之间 `bg` 的 ΔE 最小 5.6（默认↔石墨浅色），最大 13.1（石墨↔宣纸浅色）。
- 整屏截图逐像素比对（1440×900，PIL 平均通道差 / 明显变化像素占比）：

| | 平均通道差 | 明显变化像素（>12/255） |
|---|---|---|
| 浅色 默认↔石墨 | 11.0 | 93.3% |
| 浅色 默认↔宣纸 | 8.3 | 93.4% |
| 浅色 石墨↔宣纸 | 14.2 | 93.4% |
| 深色 默认↔石墨 | 12.9 | 97.0% |
| 深色 默认↔宣纸 | 12.3 | 99.5% |
| 深色 石墨↔宣纸 | 10.8 | 99.7% |

  （深色宣纸第一版 `#191408` 只有 6.6% —— ΔE 9.2 数值上「可辨」，但暗部色相变化人眼几乎读不出。
  抬到 `#221A0D` 后 99.5%。**ΔE 通过不等于看得出来，暗部尤其要复核像素。**）
- 基线**全部不用重采**：默认档未改，`face-style` / `responsive` / `topbar-style` / `drawers.json`
  一条都不受影响（`run-all` 复跑仍 `RUN-ALL: OK`，94 个可聚焦元素不变）。
- 真机复验：`IPTV_BRIDGE_TEST=1 IPTV_EVAL=…` 读五组 token 逐值正确，`#setSkin` 三颗按钮。


### 2.6t 应用自更新的进度显示（2026-12-13 十八改）

```bash
node tools/smoke/app-update.js        # 16 条（挂在 run-all，紧跟 health）
```

**这条闸门守的是一个纯前端行为**：原生推 `window.__upd(stage, done, total)` 之后，
进度条 / 可见按钮 / 版本详情行三处是否真的跟着变、失败时是否真的回到原样。
原生那一半（真的在下载、真的在解压）只能真机验，见下面「真机怎么验」。

| 断言 | 守的是什么 |
|---|---|
| `__upd` / `__updErr` 是函数 | 原生推过来得有人接（改名 = 静默无进度） |
| 条可见 + `top:52px` / `height:2px` + **不在 `.topbar` 内** | 位置契约：`topbar.js` 断言顶栏只有一个子节点，原生 `DragStripView` 按顶栏矩形算命中区 |
| 44/104 MB → 条 42%、按钮「下载中 42%」、**隐藏载体同文案**、按钮禁用 | 文案只有一个入口 `setUpdateText()`；只写 `#checkupd` 就等于没写（这就是改动前的缺陷） |
| 详情行 `44.0 MB / 104.0 MB`，第二次推才出现 `MB/s` | 速度按相邻样本差算，首样本只记不显示 |
| `total < 0` → 按钮「下载中…」、条 0%、详情只有已下量 | 没有总量就不许装出百分比，也不许挂一个上一轮的速度 |
| `unzip` → 条 100% + 「正在解压…」 | 解压是黑盒进程，只给不确定态，不造假进度 |
| `__updErr` → 条收起、按钮回原文案且可点、详情还原、toast 带原因 | 失败必须复位（老代码 `try?` 吞错误 → 按钮永远停在「更新中」） |
| `pageerror === 0` | 进度代码本身不许抛（`__upd` 外层也包了 try） |

**自证会红**：把 `setUpdateText()` 的 id 列表改回 `['checkupd']`（= 改动前的行为），
立刻 4 条红（可见按钮文案、禁用态，以及两条依赖文案的阶段断言）。

**真机怎么验**（原生链路这条闸门覆盖不到）：进度由 `AppDelegate.pushUpdateProgress` 推、
`ProgressDownloader` 的 delegate 供数，只能在真包上跑一次真实下载才看得到 —— 发版时用
「本地把 `CFBundleShortVersionString` 改低一档 + 正常发一个 release」的方式验一轮，
或用 `IPTV_EVAL` 只验网页那半（`window.__upd('download', 44000000, 104000000)` 后读
`#updStrip` 的 `getComputedStyle` 与按钮文案，确认 WKWebView 内渲染与 Chrome 一致）。


### 2.6u 可选主题（focus / cinema）+ TV 十尺模式（2026-12-17；卡片 card 同日移除）

```bash
PORT=39197 bash tools/smoke/run-web.sh   # 全清单；只跑这两个也能用下面的直连法
node tools/smoke/layout-themes.js http://127.0.0.1:39197  # 三个老主题（classic/focus/cinema）+ 主题行四档按钮
node tools/smoke/tv-mode.js       http://127.0.0.1:39197  # 主题 TV（四档里的第 4 档）：79 条断言
```

起静态服务：`python3 -m http.server 39197 --bind 127.0.0.1 --directory "$PWD/web"`（或直接跑 `run-web.sh`）。

**卡片主题（card）已整体移除**（2026-12-17 用户定：「把卡片主题删掉，包含相关的代码文件（不要影响其他主题）」）：
`LAYOUTS` 改成 `['classic','focus','cinema','tv']`、主题行按钮四档、`theme.css` 的 CARD WALL 整段与
`:is(…,[data-layout=card])` 组合选择器里的 `card` 全清（`theme.css` / `b-theme.css` 中 `data-layout=card` 计数 0）；
旧存储里的 `'card'` / `'ambient'` 由白名单归一落回 `classic`；TV 冷启动退出兜底也从 `'card'` 改成 `'classic'`。
`layout-themes.js` 的「05 卡片」段整段删除，主题行断言改回
`classic:原生,focus:深色,cinema:影院,tv:TV`（`ok(segBtns.join(',') === '…')`）；切回 `.cat-sel` 为 `''`（全部频道）后进影院段。

**`tv-mode.js` 守的 13 组**（`data-layout=tv`，原型 `card-tv-flow` 用户选型 V2 同列版）：

| 断言组 | 守的是什么 |
|---|---|
| 设置 → 主题行第 4 颗按钮「TV」→ `data-layout=tv` + 强制 `dark` + 「明暗」行 `hidden` | 变体四处注册（`LAYOUTS` / `darkOnly` / 按钮数组 / `99-boot` 挂载）缺一就半生效 |
| 设置视图里 Esc 只关设置、TV 不退出 | 键位捕获阶段先手分层（踩坑：Esc 冒泡到 `handleShortcut` 时设置已被关，再被 `tvKey` 当「返回」退出主题） |
| 首页：`#screen` 与 `.tv-pv-hit` 同框（`[505,77,724,659]` 彼此相等）、左列卡数 = visibleRows（≥10）、焦点在当前台、信息层有台名/节目/已播 N%/接下来（**内存注入 EPG**，不赌远程网速） | `.stage` 12px 边等权重压回 + `#screen` 三态 margin 是唯一几何源；卡片数不再写死 30（央视频组现 24 台）；EPG 三源都是几 MB 远程 XMLTV，25s 等也可能超时（2026-12-28 二次踩）→ 注入 `state.epg`（`from` = `epgAddresses()` 串，TTL 命中后远程整段跳过），XMLTV 解析交给单测 |
| 首页左列 `←` 弹分组浮层（当前组带「当前」、Esc 只关浮层不弹退出框）；↓ 选台 → 防抖后 `state.current` 同步；↑ 回退；→ 焦点上预览窗（`tv-pvfoc`）；预览窗 `←` 同样弹分组、再 `←` 关浮层、`Esc` 回左列 | 首页遥控闭环 + 真换台（不是只挪高亮）；2026-12-17 用户反馈「预览模式下按左键跳不出分组菜单」→ 首页两态都认 `←` = 分组（回左列改 Esc） |
| 回车 → 播放态 `#screen` `[0,0,1280,800]`；3.2s 后 HUD 淡出；鼠标移动 HUD 回来 | 铺满整窗；HUD 唤醒监听挂 `window`（挂 `#tvRoot` 不触发，它是 `pointer-events:none`） |
| 全屏 `↓`/`↑` 直接切下一台/上一台：仍 `tv-play`、无 `.tv-drawer`、`state.current` 跟着走、OSD「已切到 X」；回车 → 换台抽屉 `[0,0,430,800]`、右上浮卡在右半、右下胶囊有内容；↓ 浮卡变「即将切换」；回车切台 + OSD「已切到 X」 | 2026-12-17 用户反馈「全屏按上下键没必要弹换台界面」→ `tvZapPlay` 直接切（夹紧不绕回）；V2 同列版三件套（抽屉 / 浮卡 / 当前台胶囊）与切台确认仍由回车 / ←→ 呼出 |
| 播放态 Esc → 首页且当前台高亮跟新台；首页 Esc → 弹「退出 TV 模式？」确认框（否/是，默认焦点「否」，Esc 留下；选「否」留 TV、选「是」退出回 classic 且存储写回） | Esc 分层 + `TV.ovl='exit'` 确认框（`#tvOvl` 在舞台外）；退出回 `TV.prev`（冷启动无 oldValue 兜底 `'classic'`） |
| 刷新（重启）从 localStorage 直接恢复 TV 首页 | 冷启动冷恢复（`initTvMode` 读到 `data-layout=tv` 要自动激活） |
| ≤960 窗口：TV 层 `hidden` + 非 active；拉回 >960 恢复且预览窗仍同框 | 窄窗降级不盖原生界面 |
| **8. 分组浮层**（换台抽屉里按 ←）：`#tvGrp` 打开且行数 ≥4；当前分组（央视频）带「当前」且焦点落在它；`grpRect.x+grpRect.w <= peek.x` 不压浮卡；↓ 选到末项「全部频道」回车 → `state.activeCat===''`、`visibleRows>30`、卡片数＝`visibleRows`、抽屉标题 `换台 \| 全部频道 · N 个台`、OSD「分组：全部频道」；再按 ← 浮层打开且 `on==='全部频道'`；↑ 后 ← / Esc 只关浮层不关抽屉；再 Esc 回播放态 | 分组与侧栏同源（`railParts()`）；切换走 `stateW.activeCat + renderList()` 同一条路；切完重算 `TV.rowSig` 让 1s tick 不把列表当外部变脸重建；键位层级 play→switch→groups；浮层不压右上浮卡 |
| **9. 主题面板**（按 M）：播放态 `M` → `#tvOvl` 可见、4 行（原生 / 深色 / 影院 / TV）、当前档 `TV` 标「当前」且焦点在它、面板头「当前：TV」；↑ 选到「影院」；Esc 只关面板（仍 `tv-play`）；再按 `M` 焦点回当前档；回车选「影院」→ `data-layout=cinema`、`theme=dark`、TV 层卸下、存储 `layout=cinema`；重新进 TV 选当前「TV」自己 → 只关面板 + OSD「已经是「TV」主题」；鼠标点「深色」行 → `data-layout=focus`、存储 `layout=focus` | 主题面板同样在 `#tvOvl`；`tvApplyTheme` 走 `saveSettings({layout})` 同一条路（不直接改 dataset）；`tvMapKey` 把 `m`/`M` 映射成 `theme`，原生裸键表已含 `m`；选当前档不重复保存 |
| **10. 原生裸键路径**（`window.__nemoKey`）：`ArrowDown` 挪焦点；首页 `Escape` 弹退出确认框；确认框 `Escape` 留下；首页 `ArrowLeft` 弹分组浮层、分组里 `Escape` 只关浮层；回车进播放（Enter 不在裸键表里，走 keydown）；播放 `Escape` 回首页；播放 `ArrowDown` 直接切下一台（不弹抽屉）；回车（keydown）呼出换台抽屉；`Escape` 回播放；`m` 弹主题面板；`Escape` 只关面板 | 原生壳 `hotkeys.rs` 裸键表吞掉 Esc/方向键/m 后只调 `__nemoKey`，网页 keydown 到不了；`__nemoKey` 的 Escape 分支必须转给 `tvKey`（2026-12-17 真机踩坑：没有这行 TV 里 Esc 全失效）；二改的全屏 ↑↓ 直接切台与首页 ← 分组也要经这条原生路径过一遍 |
| **11. 首页大预览台换分组**：`←` 弹浮层、选到末项「全部频道」回车（已在末项则直接回车）→ 仍 `tv-home`、浮层收起、`activeCat===''`、`cards===visibleRows`、OSD「分组：全部频道」 | 分组浮层宿主从只有 `tv-switch` 扩到 `tv-home`；首页 `tvApplyGroup` 额外 `tvZapSoon()` 让预览窗跟新组焦点台 |

**`drawers.json` 重采过两次**（每次 diff 都逐项核过）：
1. 加 TV：只有新增 `<button data-v="tv">TV</button>` 与主题行说明文案；
2. 删卡片（2026-12-17）：只三处 —— 说明文案少「卡片＝频道墙；」、删掉 `{"tag":"button","text":"卡片"}`、
   并行会话改的「功能一览」文案（`四档主题 × 五套配色` → `五档主题 × 五套配色`，来自 `SettingsDrawer.vue`）；
   随后 `865e5d2` 已把「功能一览」改回「四档主题」并同步 `drawers.json`（1 行）。总计 777 节点
   （`settingsScrim:595 notifyScrim:80 aiScrim:27 epgGridScrim:17 watchScrim:58`）。

**`face-style-drawers.json` / `face-style-rail.json` 的 1 行变更**（已被 v2.1.0 收进提交，工作树现已干净）：
来自并行会话对 `SettingsDrawer.vue` 的文案（theme 行标签变宽 420→512、按钮整体右移 9px）与 `about-mark` 字符（摸→鱼），
与本轮无关，主题行仍是 4 颗按钮。

**改了 TV 必须连带跑的**：`bash tools/test/run.sh`（169 项 + coupling + 四道词汇表 lint）、
`node tools/smoke/layer-probe.js`（`EV.sourcesReloaded` 恰 1 个订阅者 —— TV 改用 1s tick 对签名，不订阅它）、
`node tools/smoke/drawers-shape.js`、`node tools/smoke/responsive.js`、`node tools/smoke/contrast.js --deep`、
`node tools/smoke/focus-ring.js --deep`、`node tools/smoke/rail-manage.js`。

**真机（Tauri 壳 / `/tmp/NemoDev.app`）已验（2026-12-17）**：
- 画面：`html[data-layout=tv] body` 曾把 body 刷成不透明底色 —— 原生壳 mpv 在网页**下面**，TV 下画面被整块盖死
  （用户：「tv 模式下，看不到画面」）。改成 `html[data-layout=tv]:not(.native) body` 后，日志
  `[geom] 内缩 l568 t86 r58 b72` + `首帧已上屏 frame=(568,72 814x742)` 证明首页预览窗出画面，播放态 `frame=(0,0 1440x900)`。
- 按键：`__nemoKey('Escape')` 原先没接 `tvKey` → 真机 Esc 全失效；已补（见上面第 10 组）并在真机上确认播放态按 Esc 能回首页。
- 键位二改（2026-12-17 下午，`/tmp/NemoDev.app` 重启用新代码后）：首页按 `←` → OCR 见「分组 / 5 组 / 收藏 / 最近观看 / 央视频 当前 / 卫视 / 全部频道 / 选分组 · 回车切换 · ESC 返回」浮层；
  首页回车进播放后按 `↓` → HUD 变「CCTV2财经 第 2 台」+ OSD「已切到 CCTV2财经」+ 无换台抽屉（日志 `[hotkey] 裸键 ArrowDown` → `[ysp] 清单 cctv2`），再按 `↑` 切回「CCTV1综合」（OSD「已切到 CCTV1综合」），
  之后 `Esc` 回首页（`[hotkey] 裸键 Escape`）。两条反馈在真机上均按原生裸键路径通过。
- 播放区「镂空透明」（2026-12-17 18:20 用户报：退出 TV 回 classic 后看浙江卫视，播放页整块透明）：
  **不是 CSS 问题，是 dev 壳缺内嵌内核**。18:03 并行会话跑 `tauri-shell.sh` 重包 `/tmp/NemoDev.app` 时，
  该脚本 `rm -rf` 后只放二进制 + plist、**不带 `Contents/Frameworks/libmpv*.dylib`** → 新进程
  `mpv::available()=ffi::load()` 全候选落空 → `embedded=false` → 网页 `hasEmbeddedPlayer=false` 走 `<video>`
  浏览器路径（原生壳里 webview 透明、垫底的 mpv 不存在 → 整个 `#screen` 透出桌面；TV 预览则报
  「这个源播不了 … MEDIA_ERR_SRC_NOT_SUPPORTED」）。判据：tick.log 里**整段没有 `[mpv] loadfile` / `[geom]`**。
  修：① `tools/smoke/tauri-shell.sh` 打包段补 Frameworks（正式 bundle → `/Applications/小丑鱼.app`），
  ② `03-bridge.js` 的 `probePlayers()` 在「原生桥在但 embedded=false」时落一行
  `[boot] 原生壳但内嵌内核不可用…`。补 Frameworks + 重签 + 重启后 `[mpv] loadfile …channel4k2160p.m3u8`
  + `首帧已上屏 frame=(356,60 1072x776)`（classic 播放页，画面 25 万色）。
- 真机只验了单屏 1440×900；窗口缩放随动、4K 屏与 960 边界仍是静态服务验的。

### 2.7 一起看音视频链路

```bash
node tools/smoke/watch-audio.js
```

断言 6 项：A 开麦本地发布 / B 订阅到 A 音轨且 `attachedElements>0`（真实挂载出声通道）/ B 开麦 A 侧同理 /
开麦采集端启用回声消除（`mediaStreamTrack.getSettings().echoCancellation===true`，防对方电视声音从麦克风漏过来）/
摄像头双向订阅且小窗渲染（`#watchStage .watch-tile`）/
屏幕共享「桌面」入口（headless 用 `--auto-select-desktop-capture-source` 自动选源，不支持时跳过不判负；
含停止共享后远端取消订阅、本地小窗回收）。双端 fake 设备（`--use-fake-device-for-media-stream`），无需真人操作。
按 §2.3 的服务端路径，对应服务需外网可达。

### 2.8 央视频中继失败自愈

```bash
node tools/smoke/ysp-retry.js
```

断言 5 项：fail 后透出中继真实原因 / 延迟补枪失败后才亮 mpv 原始错误 / 中继恢复时自动重播一次 /
同一播放动作只补一轮 / ended（EOF）同样自动重播。纯网页层 stub，不需要真机播放。
脚本会 stub `__yspRelay`+`yspIds` 模拟 App 环境——不 stub 的话 resolvePlayUrl 走网页分支把地址映射到远程中继，
自愈按设计不接管。延迟补枪间隔由 `yspHealRetryMs`（let）控制，测试调到 300ms。

### 2.9 发版全量清单

1. `bash tools/test/run.sh`（单测 + 分层契约 + 耦合上限 + 菜单接线 + 两套词汇表 ratchet，秒级）
2. `bash tools/smoke/run-all.sh`（健康 + 按钮 + 顶栏/侧栏/画面/抽屉四套 B 版契约 + 分层链路 + 抽屉/规则 tick + 五面快照 + **对比度审计** + **五档响应式几何** + **键盘焦点环**，一次跑完）
3. `node tools/smoke/watch-pair.js && node tools/smoke/watch-audio.js`（若动了 watch 或桥）
4. `node tools/smoke/ysp-retry.js`（若动了播放/中继）
5. 构建 + 核对产物 js 清单与 mtime + 装包人工冒烟（播放一个频道 / 开一次抽屉）
6. 双 tag → CI 绿 → release 资产核对 → `gh release edit <tag> --latest` 确认

## 3. 已知坑位（验证时要特别盯的）

- **⚠️「快捷键到不了 App」先分清三种情况（2026-12-10）**：同一个抱怨背后至少三种成因，处理方式完全不同——
  ① **事件根本没进 App**：App 不是前台窗口（自动化脚本按键时最容易踩，键全给了前台那个程序）。
  日志里不会有 `⌘ 键无人认领` 这一行。
  ② **事件到了但表里没有**：有那一行，在 `src-tauri/src/hotkeys.rs` 的 `CMD_KEYS` 加一行即可。
  ③ **事件到了、命令也执行了，但业务层拒绝**：⇧⌘W 就是这一类 —— 本机没填「一起看服务地址」时
  `openWatchDrawer` 只飘一条 4 秒 toast 就返回，看起来和「按键失灵」一模一样。
  已改成「打开设置并聚焦输入框」，并给 `tools/smoke/buttons.js` 加了断言。
  **判据：先看日志有没有那一行，再谈改代码。**
- **合成的键事件能验链路，不能验物理键盘**：`NSApp.postEvent` 走的是真实事件队列，足以证明
  「监视器收不收、动作跑不跑」；但输入法与键盘布局在更前面，真人不灵而自检全绿时，
  要往 IME / 前台窗口 / 系统快捷键（被别的 App 抢）三个方向查，别反复改拦截表。
- **`webIsEditing` 会卡在 true**：它由网页 `focusin`/`focusout` 上报。Vue 重绘把正在聚焦的元素换掉时
  `focusout` 不会触发 → `webIsEditing` 一直是 true → 裸键全被「放行」给网页。
  放行前必须确保 first responder 真是 webview（`takeWebFocus()`），否则事件落进窗口黑洞。

- **构建命令管道吞退出码**：`| grep` 后 grep 匹配 error 也返回 0 → 必须核对产物 mtime/退出码
- **本地构建版本号陷阱（Swift 壳时期，2026-12-07 踩了两小时；v2.0.0 起 Tauri 2 不再使用）**：
  `APP_VERSION` 不显式传就取 `git describe`（当时是 1.6.9），低于线上 release，App 启动 15–20 秒后
  自更新把整个 .app 换回旧快照。**Swift 壳本地验证必须 `APP_VERSION=9.9.9 ./mac-app/build.sh`**；
  Tauri 2 时代本地调试走 `bash tools/smoke/tauri-shell.sh`（debug 版本 2.0.0 与线上相同，`is_newer` 不触发自更新），
  发版走 `bash scripts/package-macos.sh <ver>`（版本三处不一致脚本直接退出）。
- **⚠️ GitHub macOS arm64 容量紧张：排队 15 分钟被取消（2026-12-28 发 v2.1.8 踩）**：推 `v*` tag 起 release，
  同一次 push 的 main 又起 smoke-web / tauri-check，几条 macOS 工作流一起排队；annotations 写
  「Due to capacity constraints, jobs targeting macOS arm64 runners may experience longer queue times」+
  「The job was not acquired by Runner of type hosted even after multiple attempts」。症状像 macos-14 标签失效
  （runner 为空、steps 为空），区别是等待约 15 分钟且 annotation 有 capacity 字样。`gh run rerun` 对 cancelled
  报 "cannot be rerun"，当前 gh token 也无 actions:write 不能 cancel/rerun；**重试办法 = 删远端 tag 再推**
  （`git push origin :refs/tags/vX` → `git push origin refs/tags/vX`）。CI 不可用时的离线包：
  `bash scripts/package-macos.sh <ver>`（本机需 tauri CLI、dylibbundler、完整 `~/.nemo/mpv` 前缀；
  无证书只能 adhoc 签名，**不能代替** CI 的 Developer ID + 公证 + Release + OSS latest.json）。
  ⚠️ dylibbundler 1.0.5 遇到解析不了的依赖（例如 `@@HOMEBREW_PREFIX@@` 占位符没被重写的 libmpv）会死循环刷
  `xxx does not exist. Try again`，日志能涨到 GB 级——先跑 `python3 scripts/setup-mpv-local.py` 补齐前缀
  （缺哪个 bottle 就 `brew fetch --force --bottle-tag=arm64_tahoe <名>`）再打包。
- **取全局符号**：`state`/`bus`/`EV`/`store`/`watchState` 都是顶层 `const`，不挂 `window`。
  `page.evaluate` 看不见它们（局部 eval），要用 `addScriptTag` 注入 `<script>` 桥接（见 §2.6）
- **⚠️ 耦合分析器的正则口径坑（2026-12-07 修）**：`coupling.js` 的 `strip()` 原先只认识 `' " ` 三种字符串，
  遇到正则字面量（如 `00-core.js` 的 `/[&<>"']/g`）会把里面的引号当成字符串起点一路吞到下一行，
  连带丢掉中间的花括号 → 顶层声明的 `{}` 深度从此错位，该文件后半段函数全都不在册。
  症状是「明明在引用，边里却没这个符号」，等于给双向依赖开漏报口子。已补正则识别（含 `[...]` 字符类）；
  修好后当场多查出 `00-core ↔ 05-bus` 一个真环（`bus` 日志写死 `nativeBridge`），已用 `bus.setLogger` 注入解掉。
  **教训：耦合数字变小先怀疑工具，别急着庆祝。**
- **无头 Chrome 里 stageTop/REC 按钮 hidden**：REC_SUPPORT=false，recBtn 点击无反应是正常现象，别误判为回归
- **双端测试房服务器残留**：watch-svc 有 cleanup 自动清理，测试房间码无需手工删
- **网页版访问密码门**：演示/冒烟脚本先 `localStorage.setItem('nemo-auth-ok','ok')` 再 reload 绕过（网页版访问密码由部署方约定，App 内免密；文档不记明文密码）
- **中继重复响应头（2026-12-02 已修）**：YspRelay 的 `.ts`/`.m3u8` 曾自带 Content-Length/Cache-Control，与 main.swift respond 统一拼装层重复——curl 能忍但 Node 等严格客户端直接 `Parse Error` 断开。已改为只在响应体构造层写 Content-Type，长度与缓存头一律由拼装层出
- **无头截图黑画面**：Chrome CDP 截图不含视频合成层，且 4K 台多为 HEVC 无法解码（videoWidth=0）；要真实画面用 H.264 台（如湖南卫视 /ysp 中继线）+ canvas drawImage 抓帧
- **连麦无声根因（2026-12-02 已修）**：LiveKit SDK 订阅远端音轨后**不会自动挂载** `<audio>` 元素（`attachedElements` 为空），订阅成功≠能出声。必须监听 `trackSubscribed` 显式 `track.attach()`。验证音频链路看 `attachedElements.length`，别数 DOM 里的 `<audio>`——attach 的元素不进 DOM 也能出声。WKWebView 侧另需 `mediaTypesRequiringUserActionForPlayback = []` 放开有声 autoplay
- **视频轨同样不自动渲染（v1.8.0）**：远端摄像头/屏幕共享订阅成功后 SDK 只给 track，画面要自己 `track.attach(video)` 挂到小窗；本端画面靠 `localTrackPublished` 事件渲染。屏幕共享被系统「停止共享」按钮结束时走 `localTrackUnpublished`（`pub.source==='screen_share'`），开关状态要在这里复位，不能只听按钮点击
- **屏幕共享在 WKWebView 的版本门槛**：macOS Sonoma 之前的 WebKit 没有 getDisplayMedia（WebKit 274896），App 需 Sonoma+ 且首次弹系统「屏幕录制」授权；headless Chrome 冒烟用 `--auto-select-desktop-capture-source` 自动选源，无源环境断言跳过不判负
- **中继上游误走系统代理（2026-12-02 已修）**：URLSession 默认跟随系统代理；Clash 类订阅规则没覆盖 `cctv.cn`（只写了 `cctv.com`）时，取票/分片从境外节点出，被上游地域限制——症状是「源有效但间歇播不了，IINA 稍后能播」。YspRelay 已显式关代理（`connectionProxyDictionary` 三个 Enable=false）。自验：系统代理开着时 `curl http://127.0.0.1:<port>/ysp/cctv1.m3u8` 仍应秒回 200
- **网页版信令分流（2026-12-03；2026-12-20 改为同源派生）**：watch-svc 下发的 `livekitWsUrl` 在 App / 本地直连保持原地址（不绕 nginx）；https 网页版由客户端改写成**同源** `wss://<location.host>/lk`（不再写死个人域名）。部署时站点 nginx 需把 `/lk` 反代到 LiveKit 的 7880 wss、`/api` 反代到 watch-svc 的 7882。**不要把 config.json 直接改成 wss 公网域名**——域名 DNS 若失效，App 连麦会跟着全断。媒体流量走 SFU 的 UDP 端口段，App 与网页版流量消耗相同，不存在 P2P 省流路径
- **自建部署要点（2026-12-20 脱敏后）**：站点 nginx 配置（静态 web 目录 + `/api`→7882 + `/lk`→7880 wss）与通配证书照旧；DNS 新子域要单独加 A 记录；watch-svc 配置与备份只放服务器本地（路径不入库）。**本仓库源码、冒烟脚本、文档都不含服务器 IP / 个人域名 / 证书私钥**；需要地址时走「设置 › 智能 › 高级设置」或部署注入 `window.NEMO_ENDPOINTS`（键：`watchApi` / `watchWeb` / `yspRelay`），冒烟脚本读环境变量 `NEMO_WATCH_API`
- **上游 CDN 按 token 拒清单（2026-12-03；远程回退已于 2026-12-20 整体移除）**：本机直连取票成功后，清单 URL 可能被 CDN WAF 按 token 403（`access control configuration`，错误页带本机真实 IP——证明请求是直连的），**同 IP 拉别的出口签的票却 200**；分片（.ts）不受影响。与代理、代码、UA 均无关，疑为上游对密集取票的临时风控，几小时自行恢复。排查时**别急着怀疑本地网络/代理**，先用对照实验（别的出口签的票同机拉取）分清「IP 被封」还是「token 被封」。**现在**本地拿不到清单时 `/ysp/cctv1.m3u8` 直接 502（`Response::text(502, …)`，不再 302 到远程中继），由播放端自动重试；网页版同理——没配 `yspRelay` 时 `resolvePlayUrl` 原样返回，配了才映射成 `<前缀>/ysp-<台>.m3u8`
- **裸 302 回退是毒丸（2026-12-03 二修；回退链接 2026-12-20 已删）**：v1.8.1 的 302 回退没考虑远程中继自身失败时回的是「200 + 错误文本」——mpv 当清单解析失败抛 EOF，界面显示「播放已结束」，比直接报错更误导，自动重连也落空。**任何把播放器指给第三方地址的回退，都要先由中继验证响应是合法 HLS（#EXTM3U 头）再放行**——这条教训也是 2026-12-20 干脆删掉远程回退（只走本地换票，失败回 502）的原因之一。ysp 线路的 `ended` 事件仍纳入自动重连（直播没有「播完」，EOF 即故障）
- **resolvePlayUrl 分支改动别丢声明（2026-12-03 已修）**：网页分支改动把 `let m` 移进分支后，App 分支第一处 `m` 引用变成未声明变量——strict 模式 ReferenceError，App 内每次选台必炸、且 node --check 查不出（语法合法）。改动后必须跑 ysp-retry.js（它 stub App 环境走这条路径），别只跑 health
- **票据复用后的换票前提（2026-12-03）**：refresh 默认复用 `st.urls` 里的旧票，**任何需要"真的换一张票"的场景（分片全灭换 CDN 家族、票被 403）都必须先清空 `st.urls`/`firstSid`/`sameWindow` 再调 refresh**，否则 refresh 只会拿旧票刷清单，换票静默不发生。验证复用是否生效看日志：`票#N` 应远小于 `复用#N`（健康时买票 1~2 张/分钟）；`票#` 还在持续上涨说明复用没生效（比如上游清单地址真的是一次性快照——sameWindow≥4 的废票兜底会自动退回旧行为，功能不坏但降频失效，要回来查）
- **央视频时移直播踩坑四连（2026-12-27）**：
  1. **`*-playback-cdn.ysp.cctv.cn` 经 IPv6 会读 body 中途被 reset**：TCP 能连、响应头 200，但 body 只收到几十~几百 KB 就 `Connection reset by peer (os error 54)`（`Invalid argument (os error 22)` 也见过）；同一条 URL `curl -4` 完整 2MB+。macOS getaddrinfo 把 IPv6 排前面，ureq 按解析顺序连上第一个能连的地址后不换，于是「有的片拿到、有的半截失败」。`ysp.rs` 的 `agent()` 用自定义 `resolver`（`prefer_ipv4_resolver`）：解析结果 IPv4 排前、IPv6 兜底；**且每次解析把 IPv4 段循环左移一位**（当时以为是「个别节点坏」，见第 4 条更正——轮转作为多一条活路保留）。排查时先看 `NEMO-REL-205` 的 `candidates` 字段（`host:原因 | …`），别只盯着「源挂了」
  2. **滑出时移窗口的旧分片不要换票重试**：时移是 5 片滑动窗口（约 25 秒），mpv 偶尔追一片已经滑出窗口的旧分片，上游对它是读 body 中途 reset（不是 403）。原来 `segment()` 两轮全灭就弃票重买，换票只会把窗口再前移、旧片更回不来，连撞几次就把 18 张/分钟的票池烧光（清单都刷不出来）。现在时移槽失败直接 502 让播放器跳过并重载清单（与上游 v5.30 的 `attempts=1` 同口径），实时槽的「换票换 CDN 家族」原样保留
  3. **时移清单与实时清单不能共用一个槽**：时移的 `playbacktime=now-20`、`*-playback-cdn` 清单、`?ts=1` 分片地址与实时（`playbacktime=0`、`live-dtocnc-cdn`）都不同，`ysp.rs` 按 `ts:<频道>` 另开一个 Slot（票据、sid 映射、prefetch 全分开）；上游有时忽略 playbacktime 直接回实时 CDN，所以 `request_play_urls_with` 里要 `retain(is_timeshift_url)` 硬拦，空结果报「官方未提供该频道或当前节目的时移直播」；`iretcode=12` 单独翻成「版权限制」文案。另外分片 host 也要 `bk` 前缀翻边（`tlivecloud-playback-cdn` ↔ `bktlivecloud-playback-cdn`），`flip_host` 原样适用
  4. **「分片读 body 中途 reset」是上游按时间成窗的，不是节点/票据/请求头问题**：对照实验——坏窗口内同一批地址无论 IPv4 的十几个边缘节点、IPv6、主/备 `bk` host、`curl -4 --resolve` 钉 IP、Rust `ureq`，还是 Python 版 `web/cast/worker.py` 签的票据，全都 HTTP 200 读到几十 KB~1MB 后 reset；好窗口内同一 URL 钉死任一 IP 连打 12 次 0.15s 间隔、连 60 秒全部 200 完整（没有 IP 限流）；`flowid` 带不带横线、`cKey`/`guid` 长度、参数顺序都试过无差别（所以 `ticket.rs` 不用改）。App 里看着像「启动/重启/换台后前 20~30 秒集中失败」，是因为那段时间 mpv 对同一片密集重试，「失败→重试→再失败」把坏窗口放大；稳定期实测 90 秒 0 次 `NEMO-REL-205`、`票#` 停住。**别再去改票据/头/参数**，上游改不了就在中继侧留两条时移槽专属快路——① `seg_cache`（最近 4 片，mpv 跳片/重载清单重复点名直接回内存，不打上游）② `in_window`（sid 不在当前改写清单窗口里直接 502，不撞必败请求）；实时槽这些路径不动。**试过「连续失败就冷却 1.5 秒、期间秒回 502」，真机反而更糟**：ffmpeg 的 HLS 解复用对同一片是即时重试（`Segment … failed too many times, skipping`），秒回 502 让它在几毫秒内耗光重试次数直接跳片，真实去上游每次 1~2 秒反倒给坏窗口留出恢复时间——所以不要加冷却。另外「坏窗口」和「密集探测把本机 IP 撞进上游风控」要分清：后者清单直接 403（同刻 Python 票也 403，见 2026-12-03 那条），分片 reset 的坏窗口过去后起播 3 秒内就出首帧（实测 00:26:50 重启后 `loadfile 后 3402ms`）。判断是否坏窗口：`candidates` 全是 `读 body 失败: Connection reset by peer` 且同一时刻另一套探测（curl/Python）也失败 → CDN 窗口，不是 App 坏了

- **央视频 403 的官方对照**：akira/iptv 作者 issue #247 实锤「央视频 403 是探测太多太频繁」；其 kankanews 模块（commit d8bb3c83）同款 token 限频的官方修法=在途合并+按 token 排队+403 即弃票+换票限频。我们票据层改动先看这套范式，别另起炉灶
- **风控冷却期的现象不是回归（2026-12-03；2026-12-20 更新）**：买票成功但清单仍 403 会触发 5 分钟冷却，期间 `/ysp/<id>.m3u8` 毫秒级回 502（不撞上游）——这是设计行为，别当成中继挂了。判断是否冷却看日志「疑似上游风控 → 冷却 5 分钟（本频道内不再撞本地）」。刷新间隔已随机化（st.nextRefreshGap 3.5~7s）；`TICKET_GAP`（1500ms）是本地换票的唯一节拍，远程回退相关的 `minTicketGap`/远程缓存已随远程回退在 2026-12-20 一并删除

- **EPG / 频道列表原生配色 = `EPG-SKIN` 派生令牌，不按皮肤写覆盖（2026-12-17 二十一改）**：
  `theme.css` 新增 `:root { --epg-* / --chan-* / --grp-hd-bg }`（全部是 `color-mix()` 引上游
  `--color-brand/-surface/-line/-ink/-bg`），`.eg-*` 与 `.chan/.grp-hd` 规则只 `var()` 这些令牌；
  换皮肤时 html 上的 `--color-brand` 变，整组自动跟随。深浅只在 `html[data-theme='dark']`
  换 `--epg-now-from/to/edge` 三个变量；影院布局只在 `html[data-layout=cinema]` 换 `--grp-hd-bg`
  （品牌 5% 混 `--color-bg`）。「正在播」块彻底不引 `--color-danger`（含 `.eg-live`、`.eg-live::before`、
  `.eg-nowline`、`.tl-bar`、`.epg-tag.live`），石墨/青瓷/靛蓝浅深实测红色残留 0。
  **踩坑 1**：`html[data-theme='dark'] .eg-block { background: var(--color-surface-2) }`（0,2,1）会压过
  `.eg-block.now/.next`（0,2,0）—— 2026-12-17 实测深色正在播渐变被整条换成纯色（`backgroundImage: none`），
  已删该冗余规则。**给 `.eg-*` 加深色覆盖前先算特异性**。
  **注意**：侧栏置顶卡 `.now-card` 里的 `.now-live` 红色 LIVE 胶囊不在节目单范围，是设计保留，
  扫红时别误判。
  **验证**：`epg-chan-skins/probe-app-epg.cjs` 无头测五肤×浅深（打开工作区节目单 + 频道列表）：
  无头 0 红残留、真实 token 派生、`probe-grp.cjs` 验证 `.grp-hd` 10 组组合各不相同（含影院）；
  `probe-tokens/audit/onbrand` 仍可用。
- **开发版 vs 正式版加载的网页资源不同（2026-12-17 实测）**：静态服务 `paths::web_root` 依次找
  `<resource_dir>/web` → `CARGO_MANIFEST_DIR/../web`。`/tmp/NemoDev.app` 没打包 `Resources/web`，
  所以 **直接读仓库 `web/` 目录**：改完 `theme.css` 只需 `npm run build:all` + 重启开发版即生效
  （无需重编 cargo）；`/Applications/小丑鱼.app` 读的是 `Contents/Resources/web`（打包拷贝），
  要更新正式版得重新打包发布。
- **皮肤配色别只查 `brand` 一个值（2026-12-17 二十改）**：用户「石墨还是有好些内容颜色与预期不符」，
  根因不止一个 —— ①石墨/宣纸皮肤块漏写 `--color-brand-from/to`，所有吃渐变的地方（`.tb-logo`
  圆徽、`.ctl.primary`、`.switch[aria-checked=true]`、`.now-eq`、`.rec-badge`）继承默认档橙→粉；
  ②青瓷/靛蓝浅色 `--color-on-brand: var(--kt-on-dark)`，而该变量只在 `data-layout=cinema` 块内有定义，
  classic/focus/card 下算出来是空串，白字退回继承深色；③规则里写死的暖色字面量（录制徽标粉影
  `rgba(255,78,107,.5)`、节目单/时间轴 `rgba(229,72,77,…)`、`--sh` 暖白扫光）不随皮肤走。
  **排查口径**：切 `data-skin` 后先关 `transition/animation`（否则计算色停在过渡起点、满屏假阳性），
  再枚举 `getComputedStyle(html)` 的全部自定义属性找空串/缺项，最后逐皮肤×浅深扫可见元素（含
  `::before/::after`）的计算色是否含默认档品牌 RGB 字面量。CSS 规则里能引 token 就引 token，
  要透明度用 `color-mix(in srgb, var(--color-*) N%, transparent)`，别写死 rgba。
- **`web-next/src/style.css` 不进应用**：`index.html` 只加载 `./vendor/b-theme.css`（由
  `theme.css` 构建），改 `style.css` 里的 token 不会生效；同理改完 `theme.css` 必须
  `npm run build:all` 再重启应用，否则真机仍是旧 `b-theme.css`。

- **端点配置化（2026-12-20）**：一起看/央视频的地址只从 `ENDPOINTS` 读（键 `watchApi` / `watchWeb` / `yspRelay`，
  存在 `localStorage[STORE_KEYS.endpointStore]` = `nemo-endpoints`，或由部署注入 `window.NEMO_ENDPOINTS`）；
  优先级「用户 > 注入 > 空 = 功能禁用」，**空值一律不回落写死地址**。`src-tauri/src/relay/ysp.rs` 的远程中继回退已整条删除
  （拿不到清单回 502，由播放端重试）；网页版没配 `yspRelay` 时 `resolvePlayUrl` 原样返回相对路径 `/ysp/<台>.m3u8`
  （所以 `stage.js` / `tv-mode.js` 里这条请求 404 是预期，不是回归）。
  `tools/test/no-hardcoded-endpoints.test.js` 静态扫全仓文本文件，禁止再出现个人域名 / ECS IP / 口令。
- **页面内取不到 `window.ENDPOINTS`**：`web/js/*.js` 是经典脚本，顶层 `const ENDPOINTS` / `state` / `bus` 只在全局词法环境里，
  **不会挂到 window**。Playwright `page.evaluate` 里直接用裸标识符 `ENDPOINTS.get(...)`（写 `window.ENDPOINTS` 得 undefined）；
  且 `page.evaluate(fn, a, b)` 只 accept 一个参数，多个入参要包成对象传。
- **改设置面板表单 → 两份视觉基线都要重采**：`node tools/smoke/drawers-shape.js <base> --write` 与
  `node tools/smoke/face-style.js --face drawers <base> --write`；face-style 按序号比对，新增节点会让后面整片错位，
  重采后要用「按 id 对比旧基线」自查确认差值只来自新节点而不是样式回归。
- **`guide-workspace.js` 的刻度条数夜间会少**：「今天」时间窗从 now-10min 起，23:10 之后窗口不足 60 分钟只剩 1 条
  `.eg-tick`（粗粒度 60 分钟/格）。断言已改为「至少 1 条 + 文字中心正对竖线」，深夜跑红了先看这条再怀疑代码。
- **`ai-protocol.js` 第 6 节（网格快捷预约）只能白天跑，2026-12-28 23:50 踩**：`EG.winStart = now-10min`、
  `EG.winEnd = min(24:00, …)`，23:30 以后整扇窗不到 40 分钟（3px/min → 块宽 <120px），`wide` 不成立 →
  网格不挂 `.eg-ic[data-act="book"]` → 找不到「另一档节目」并级联超时。修法不是放宽断言，而是**把页面时钟整体
  平移到当天 15:00**（`addInitScript` 里替换 `Date`，保持流逝）：注入 EPG 的「黄金剧场」因此恒在 16:00–17:30、
  块宽 270px，任何时段跑都一样。同样受 24:00 截断影响的还有 tv-mode 信息层 —— 已改成内存注入 EPG
  （见下方 tv-mode 坑位），不再依赖远程 XMLTV 到达时机。
- **tv-mode 信息层赌远程 EPG（2026-12-28 二次踩）**：原来只加了「等焦点台 `nowProgram` 有值」的 25s 等待，
  但 EPG 三个源都是几 MB 的 XMLTV（直连实测 12s 还没下完）→ 到点没来就红。改成在 `waitBootGone()` 之后
  `state.epg = { map, fetchedAt: now, from: epgAddresses().join('|') }` 注入现拼的两档节目（正在播 + 接下来），
  TTL 内 `loadEpg` 直接复用；断言文本顺带把「正在播出」也锁住（证明节目名来自 EPG 而非台名兜底）。
- **`focus-ring.js` 的 `#egScroll` 在节目指南视图贴着视口下沿（2026-12-28 踩）**：scrim 是 `top:144/bottom:0`，
  `.eg-scroll` 跟着铺到底（底边 = 900）。平时 `#egDetail` 在流里占 ~70px 恰好挡住；**当没有宽块（不挂 `.eg-ic`
  按钮）时整块滚动区自己成了 Tab 落点**（Chromium 对「可滚动且无可聚焦后代」的容器标键盘可达），外扩 2px 环 +
  2px 间隙被视口裁掉 4px → 环底边没了。修法同 `.chans`：`body.guide-view .eg-scroll:focus-visible { outline-offset: -2px }`
  （内缩环，环落在自己背景上）。不是断言问题，是焦点环被裁的界面缺陷。

## 4. 维护规则

新增功能交付时**顺手补一行对照表 + 一个断言**（如果适用）——这就是验证地图的生长方式。验证脚本坏了要修，不许注释掉断言让它"绿"。

重构类改动（拆文件、挪函数、加事件）交付时**跑一次 `node tools/test/coupling.js`**：
双向依赖必须是 0 对。出现新环先按「谁的东西放错了位置」去查——近两次的真实病因都是
「A 文件里躺着 B 的东西」或「最底层引用了另一个最底层」，加事件往往只是掩盖，不是修复。
