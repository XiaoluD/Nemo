# B 版迁移计划（Vite + Vue 3 + Tailwind v4 + shadcn-vue）

> **2026-12-20 提示**：本文是 2026-12-10 的迁移记录（已收口）。其中「铃铛是贴着图标弹出的 400×600 浮层」「设置里有预约页 / 甘特时间线 `#bookGantt`」「服务地址在『连接 › 服务端点』」等描述已在 2026-12-17 的 TASK-VIEW / SET-V2 改版中变更：现在铃铛是停靠在内容区的「我的任务」整页视图、没有甘特时间线、服务端点在「设置 › 智能 › 高级设置」。现状以 `docs/ui-contract.md`（顶部有 2026-12-17 订正）与 `docs/nemo-user-manual.md` 为准。

状态：**已收口**（2026-12-09 起步 → 2026-12-10 随 **v1.9.3** 发布）。

P1–P7 全部完成：六个面（顶栏 / 侧栏 / 画面+控制条+信息条 / 六个抽屉）归 Vue，外观搬进主题层
（`web-next/src/theme/theme.css` → `web/vendor/b-theme.css`），A 版词汇表退场，换皮按对比度
重算色板，最后把 `web/styles.css` 整份并进主题层——**全站只剩一份手写 CSS**。

线上仍是「零构建 `web/`」那一份产物（B 版只提供构建后的 `b-*.js` 与 `b-theme.css`），
`web-next/` 不参与运行时。想复现某一步的证据：每个阶段的验收数字都在下面的记录里，
判据全部是「计算样式逐元素快照」或「可复算的对比度比值」，不靠截图肉眼看。

剩下的**已知未做**（都不影响 v1.9.3）：`App.vue` 那套 demo 视觉没有回写线上（它不进产物，
是「目标形态」的参照物）；Windows 端只验证过构建，滚动条规则在非 overlay 平台的实际观感未复核。

## 为什么这么切

旧前端 32 个全局脚本、逻辑与 DOM 强耦合（`$('id')` 到处是，绑定发生在 boot 时）。
一次性重写 = 拿播放/录制/一起看/EPG 全部功能冒险。所以按**面**切：每个面
（顶栏 / 侧栏 / 画面 / 控制条 / 信息条 / 抽屉）单独迁，迁完一个面上线一个面。

## 数据与逻辑怎么接（关键约束）

- **视图归 Vue**，旧模块继续算数：Vue 组件直接读全局 `state`，写走 `stateW.*`，
  跨层通知走 `bus.emit`（05-bus.js）。全局 `const` 在模块作用域里能按裸标识符读到，
  不需要 `window.state`。
- **DOM 归 Vue 以后，旧绑定会失效**：旧代码在 boot 时 `$('#q').addEventListener(...)`。
  所以每个面迁移时必须把该面的监听抽成具名函数（如 `onSearchInput()`），
  旧代码只调它、Vue 也调它——**监听只有一份，两个使用者**。
- **不许两套 DOM 同时在跑**：迁移一个面就在 `web/index.html` 删掉该面的旧标记，
  避免「Vue 渲染一份 + 旧代码再渲染一份」的双写地狱。

## 阶段与闸门

| 阶段 | 内容 | 完成闸门 |
|---|---|---|
| P0 ✅ | Vite 工程接通真数据：`/legacy/*` 只读中间件 + M3U 解析 + 分类计数 | 63 台/央视频 30/卫视 33，台标 59/63 加载，无 pageerror |
| P1 ✅ | 顶栏（品牌 + 居中搜索 + 工具） | `onSearchInput()` 抽出；`sendHeaderControls` 仍能收集到 5 个控件；App 内点击/输入可用 |
| P2 ✅ | 侧栏分类 + 频道卡片 | 卡片数/分类计数/收藏/键盘导航（↑↓ Enter）对齐 A 版 |
| P3 ✅ | 画面 + 控制条 + 信息条 | mpv 层级（`html.native`）不破；PiP 返回半截的回归用例（`IPTV_PIP_AT`）仍通过 |
| P4 ✅ | 抽屉（设置/录制/预约/EPG/AI/一起看） | 六个抽屉结构逐节点与改造前基线一致（372 个元素）；`DRAWER_IDS` 仍由 00-core 单点维护 |
| P5a ✅ | 主题层落地：`web-next/src/theme/theme.css` → `web/vendor/b-theme.css`（token + 顶栏）；`styles.css` 交还顶栏外观 | 顶栏 58 个元素位形（浅色+深色）计算样式与 `af73bb9` **0 处差异**；`theme-wiring.test.js` 6 例绿 |
| P5b ✅ | 侧栏 / 信息条 / 抽屉同一套做法搬进主题层 | 三面 2323 个元素位形（浅色+深色）与 `3aabd7a` **0 处差异**；`topbar-style.js` 通用化成 `face-style.js`；`theme-wiring.test.js` 8 例绿 |
| P5c ✅ | 删 `styles.css` 对应规则、A 版词汇表退场、修 `--danger` 自引用 | `styles.css` 1954 → **263 行**（只剩 reset/布局/响应式）；A 版旧名（`--bg`/`--accent`/`--fs-*`/`--r-*`/`--tx2`…）**全站零引用**；五面快照（含新增的 stage/chrome）0 处差异 |
| P6 ✅ | 换皮：按对比度审计重算浅色/深色色板，细滚动条 | 新建 `contrast.js`；浅色 13~30 处不达标 → **2062 个节点位形 0 处**；顺手修 A 版 `ec-btn.book` 深色 1.24:1（不可见） |
| P7 ✅ | 壳层归位：`styles.css` 整份并入主题层，全站只剩一份 CSS | 六面快照 **0 处差异**（并文件本该等价）；新建 `responsive.js`，五档宽度 × 13 锚点与 `e16e434` **0 处差异** |

## 工程约定

- 只有 `web-next` 有构建链；`web/` 保持零构建可直接双击打开（PWA/静态部署依赖这点）。
- 组件库只用 shadcn-vue 的**无样式基元**（Button/Input/Badge/Slider/Dialog…），
  视觉一律走 Tailwind 主题 token（`--color-brand*` / `--color-ink*` / `--color-line`），
  禁止在组件里写裸色值——tokens ratchet 扩到 `web-next/src` 后再卡。
- 关键词撞名：shadcn 的 `accent` 与主站强调色冲突，主站统一叫 `brand`（已在 P0 处理）。

### 一个面怎么落进 web/（P1 起）

```bash
cd web-next && npm run build:lib
#   web/vendor/b-topbar.js   2.95KB / gzip 1.26KB  顶栏
#   web/vendor/b-sidebar.js  5.93KB / gzip 2.46KB  侧栏：分类 + 卡片 + 页脚计数
#   web/vendor/b-stage.js    5.05KB / gzip 1.93KB  画面 + 信息条（纯静态骨架）
#   web/vendor/b-drawers.js 29.22KB / gzip 6.87KB  六个抽屉（纯静态骨架）
```

一个 mode 一个面（`--mode topbar` / `--mode sidebar` / `--mode stage` / `--mode drawers`），
`vite.lib.config.js` 里 `FACES` 表登记入口 + 产物名 + 源文件，新增一面只加一行。

- **产物提交进仓库**，和 `vendor/livekit-client.umd.js` 同样待遇。`web/` 零构建是硬约束，
  不能要求部署机跑 npm；产物第一行有 banner 写明源文件与重建命令。
- **Vue 运行时只此一份**：`web/vendor/vue.runtime.global.prod.js`（115KB / gzip 43KB，
  runtime-only，不含模板编译器——SFC 模板构建期就编译完了）。产物 `external: ['vue']`，
  每加一个面只多几 KB，不复制运行时。
- **这一面不引 `style.css`**：顶栏沿用 `web/styles.css` 现成的 `.topbar` 词汇，
  Tailwind 预检搬进线上页面会和旧 reset 打架——P5 定案：**永远不引 preflight**，
  只引 `tailwindcss/utilities.css` + `@theme` token（`styles.css` 的 `* { margin:0; padding:0 }`
  继续当唯一 reset）。`theme-wiring.test.js` 里有断言守着这条。
- **产物必须排在所有 `js/` 之前**（见下方 P1 记录里那条踩坑）。
- **`web-next/src/App.vue` 里那版顶栏不是迁移对象**：它带 Tailwind/shadcn 视觉，是 P5 的**目标形态**，
  和已上线的 `TopBar.vue`（沿用 A 版 CSS 词汇）并存。改顶栏结构改 `components/TopBar.vue`，
  只在 demo 里试视觉才动 `App.vue`——别把 demo 当线上。

## P1 记录（顶栏，2026-12-09）

做了什么：`<header class="topbar">` 的三个子块（品牌 / 居中搜索 / 工具）搬进
`web-next/src/components/TopBar.vue`，`web/index.html` 里只留 `<header class="topbar" id="topbar"></header>`
当挂载点。id 一个没改（`railToggle` / `q` / `stageTop` / `bookBtn` / `recBtn` / `recBadge` / `gridBtn`），
因为 `bindAll()` 是按 id 取节点的。

验收（1280/1440 真机尺寸，Chrome headless）：

| 项 | 结果 |
|---|---|
| 搜索胶囊居中偏差 | **0px**（宽 440，left 720 / translateX -220 @1440） |
| 品牌区左内边距 | 84px（macOS 红绿灯避让，与 A 版一致） |
| 顶栏可点击控件（`sendHeaderControls` 那套选择器） | **5 个**（railToggle / q / bookBtn / recBtn / gridBtn） |
| 控件 id 重复数 | 0（7 个 id 各 1 个节点） |
| 搜索过滤 | 央视频 30 → 输入 CCTV → 22 → 清空 → 30，`onSearchInput` 120ms 节流生效 |
| gridBtn → 节目指南 / bookBtn → 预约 | 都正常打开（证明监听绑在 Vue 渲染的节点上） |
| pageerror | 0 |

### 踩坑：排在 99-boot 之前还不够

第一版把产物放在 `85-epggrid.js` 之后、`99-boot.js` 之前，结果 `gridBtn` 点了没反应——
`85-epggrid.js` 是在**文件顶层**执行 `$('gridBtn').addEventListener`（不是 `bindAll` 里），
那一刻顶栏还没渲染，`$('gridBtn')` 为 null，抛错被它自己的 `try/catch` 吞掉，按钮安静变死键。
→ 产物必须排在**所有 `js/` 之前**。已在 `layers.test.js` 写成断言（`atBar < firstJs`），
外加一条「`header#topbar` 必须是空的、index.html 里不许再出现那 7 个 id」防双 DOM 回潮。

另一个坑：`<img src="./icons/icon-192.png">` 会被 `@vitejs/plugin-vue` 的 transformAssetUrls
当模块解析，lib 构建直接 `Module not found`。改成 `:src="brandIcon"` 绑运行期字符串。
（2026-12-15 补：那颗页脚品牌图标已按用户要求删除，`brandIcon` 一并移除；这条坑仍是
「Vue 模板里别写静态资源 src」的原始出处，设置面板的图标缩略图改成了 `data-icon` + JS 填 src。）

## P2 记录（侧栏，2026-12-09）

做了什么：`<aside class="rail">` 里的三块（分类行 `#groups`、频道列表 `#list`、页脚 `#count` 等）
搬进 `web-next/src/components/Sidebar.vue`，`web/index.html` 只留 `<aside class="rail" id="rail"></aside>`。
这是全站交互最密的一块，所以**算/画彻底分开**：

| 层 | 位置 | 职责 |
|---|---|---|
| 算 | `web/js/31-sources-ui.js` 的 `railModel()` / `listModel()` | 纯数据：认识 `state`/EPG/收藏，**不碰 DOM**；顺带写 `state.activeCat` 兜底、写 `state.visibleRows`（与 DOM 同序，键盘切台/数字台号依赖） |
| 画 | `Sidebar.vue` | 只负责把模型摊成 DOM |
| 通知 | `bumpSideRender()` / `onSideRender()` | `renderGroups()` / `renderList()` 保留原名但只 bump 版本号——旧代码几十处调用点一行没改 |

**为什么不把 `state` 包成 `reactive()`**：`state` 是旧模块持有的裸对象，包成 Proxy 也观察不到
旧代码对**原引用**的写入。所以走「版本号 + 订阅」，40 多个模块零改动。

### P2b：分类区重设计（2026-12-11）

7 行竖列表（收藏 / 最近观看 / 央视频 / 卫视 / 地方台 / 港澳台 / 全部频道，每行 34px）
实测 **178px**，侧栏总宽只有 264px —— 分类一个人吃掉一屏的三分之一，频道区只剩三四张卡。
改成三段后 `#groups` 高 **74px**，省下的 104px 全给频道列表（`responsive.js` 实测
`.chans.y` 313 → 209、`.chans.h` 532 → 636）：

| 段 | 元素 | 说明 |
|---|---|---|
| ① 快捷图标 | `.quick-row > .qbtn` ×2 | 收藏 / 最近观看，只有图标 + 计数，可访问名走 `aria-label`、状态走 `aria-pressed` |
| ② 分类下拉 | `#catSel` | 原生 `<select>`；`appearance:none` + 自绘 caret，`color-scheme` 跟随主题（否则深色下弹出白菜单） |
| ③ 视图切换 | `#catView > .vbtn` ×2 | 频道区「列表 / 网格」，落 `settings.chanView`（localStorage） |

模型仍只有一个来源：`railParts()` 出 `{ quick, cats }`，`railModel()` 拼回原来的扁平数组
（收藏 + 最近观看 + 分类… + 全部频道）。**下拉只列真实分类**；收藏 / 最近观看正在生效时，
下拉里临时补一项 `option[data-quick]` 显示当前值 —— 否则下拉会显示一个与列表内容不符的
分类，那是谎报。

两个踩过的坑：
- **`curCat` 不能写成 `computed`**。`state` 是裸对象，没有响应式依赖，computed 读一次就永久
  缓存：切到卫视后下拉被强行改回央视频、点收藏图标下拉不动。改成普通函数，由依赖 `parts`
  的 `allOpts` / `selVal` 负责失效。
- **`grid-template-columns: auto-fill minmax(96px,1fr)` 在 224px 侧栏只出 1 列**：
  可用 199px，`2*96+8 = 200` 差 1px。下限降到 92 才稳（`2*92+8 = 192`）。

网格形态里「直播」胶囊与节目行都放不下（96px 卡片减掉内边距只剩 80px，两字胶囊 36px），
正在播改由卡片左上角一枚 6px 品牌色圆点表示；节目信息那一行换成频道所属分类。

验收（`tools/smoke/sidebar.js`，23 条，全绿）：

| 项 | 结果 |
|---|---|
| 分类区文字/计数 | 快捷图标与下拉选项各自与 `railModel()` 逐项一致（2026-12-11 改，见下节） |
| 卡片数 / 顺序 | 与 `listModel()` 一致（30 张），且与 `state.visibleRows` 同序同量 |
| 选中态 | 快捷图标 + 下拉选项合计恰好 1 个选中；点卡片起播后恰好 1 个 `.chan.on` |
| 搜索 | 30 → 输入 `CCTV` → 22 → 清空 → 30；无命中给空态文案 |
| 收藏 | 快捷图标上的计数 0 → 1；取消回 0（`layer-probe.js` 也盯这条链路） |
| 键盘 | `↓` 换到下一台，`.on` 跟着走 |
| 密度 | compact 48 → 40 → 48（行高由 CSS 变量驱动，Vue 只管 class） |
| 进度条 | 28 行有 `pct`，取值 0–100 |
| 首屏 | `firstChanRenderMs` 138ms（P1 基线 120ms，+15%，阈值 +20%） |
| pageerror | 0 |

### 踩坑一：`#count` 直写会被下一次 patch 覆盖

`06-sources.js` / `20-pwa-boot.js` 里有 3 处 `$('count').textContent = '聚合所有源…'`（聚合中 /
未解锁 / 失败）。`#count` 归 Vue 后这些直写会在下一次 patch 被抹掉；而让 domain 层去调 UI 层函数
又会造出 `06-sources → 31-sources-ui` 的文件级环（单测 `coupling.js` 会红）。
→ 新增事实事件 `EV.uiCount`（`ui:count`），下层 `bus.emit`，`31-sources-ui.js` 记成
`__countNote` 交给模型；`renderChannelList()` 用最终计数取代它。**分层契约仍然成立**：
下层只广播事实，怎么显示归 UI 层决定。

### 踩坑二：不要靠时间猜脚本顺序（真 bug，会偶发）

第一版初始化写的是 `if (typeof railModel === 'function') init(); else setTimeout(init, 0);`。
本地文件毫秒级加载时看不出问题，跑全量冒烟（7 个 Chrome 连发、静态服务器排队）就偶发：
`ReferenceError: categoryOrder is not defined`，侧栏永久停在「加载中…」，三套冒烟一起红、单跑又绿。

原因有两层：

1. **`setTimeout(0)` 不保证「所有 `js/` 都执行完」**。阻塞脚本**等网络**的那一小段空档里主线程是
   空闲的，已到期的定时器照跑 —— 于是 `init` 可能抢在 `31-sources-ui.js` 与 `32-prefs-domain.js`
   之间执行。
2. **光判 `railModel` 不够**：它只说明函数本身到位了，它依赖的 `categoryOrder()` / `historyRows()`
   还在**下一个文件** `32-prefs-domain.js`。

→ 改成「就绪判定 + 确定性信号 + 兜底」：`ready()` 把 `railModel` / `listModel` / `onSideRender` /
`categoryOrder` 四个一起查；首次没就绪就等 `window load`（所有经典脚本执行完才触发），
外加 16ms 轮询兜底 + `inited` 幂等闸。

回归断言 `tools/smoke/sidebar-race.js`：给 `31` / `32` 各加 300ms 网络延迟，把那个空档从毫秒级
放大到百毫秒级 —— **旧写法在这个条件下必挂（实测 0 行 / 停在「加载中…」），新写法必过**。
已并入 `run-all.sh`。

### P2c：频道区换成文字网格 + 顶栏工具化（2026-12-12）

用户拿着 5 张截图给了六条要求，落成四组改动。**判据仍然是人看样张拍板**，脚本只负责把它钉住。

**① 网格从「带框小卡」换成「无边框文字网格」**。原来一张卡 = 1px 边框 + `--shadow-card` +
台标 + 台名 + 分类，一屏八九张框叠在一起，台名成了配角。现在一张卡就两行字：

| 属性 | 旧（网格形态） | 新 |
|---|---|---|
| 边框 / 投影 / 底色 | `1px --color-line` + `--shadow-card` + `--color-surface` | 全去掉，`background: transparent` |
| 台标 | 44×28 图片 | `display: none`（列表形态保留） |
| 台名 | 13px / 500 / **居中** | **15px / 600 / 左对齐** |
| 分类 | 12px / 居中 | 12px / 左对齐 |
| 在播标记 | 左上角 6px 圆点 | **左侧 2px 品牌竖条**（`border-radius: var(--radius-pill)`） |
| hover | `translateY(-2px)` + 边框变品牌色 + `-shadow-card-hover` | 只换 `--color-surface-2` 底色 |

网格里不画台标是**取舍不是漏画**：96–133px 的格子里塞 44px 宽的台标，台名只剩一行 60px，
「CCTV1综合」直接变省略号。列表形态横向空间够，台标留着。
（⚠️ 这条在 P3d 被推翻了：改成上下布局后 40×22 的台标回来了，台名换到下一行。留在这里是因为
「当时为什么删」仍然解释了那个 40px 的来源。）

**② 侧栏 264 → 300px**（用户选的「加宽 + 字放大」那一支）。多出来的 36px 全给频道区：

```
300px 侧栏 → 可用 271 → (271+4)/(96+4) = 2.75 → 2 列 × 133.5px
236px 侧栏 → 可用 207 → (207+4)/100     = 2.11 → 2 列 × 101.5px   （≤960 断点，原来是 224）
```

下限 96 是这两档的交集，也是「两列都得装下 15px 台名」的底线（`CCTV1综合` 在 15px 下约 66px，
加左右内边距 20px = 86px，96 留 10px 余量）。**224 那档必须一起改**：可用 195px 时
`(195+4)/100 = 1.99`，floor 一取就掉回单列 —— 这是 2026-12-11 第一次写网格时踩过的同一个坑。

**③ 视图切换收成分段控件**：`.view-row` 外圈一圈边框 + 2px 内缩 + `.vbtn + .vbtn` 一条
1px 分隔线，内部两段**方角**（`:first-child` / `:last-child` 各只圆外侧两角）。
不能用 `overflow: hidden` 让容器裁圆角 —— 焦点环是 `outline`（画在盒子外），会被裁掉，
`focus-ring.js` 立刻红。图标也重画了：`list` 原来是 `h.01` 的三个毛刺（渲染成 1.8px 的小点），
改成 r=1.05 的实心圆；`grid` 的 7px 方块放大到 7.4px、圆角 1.6 → 2.2。两者外沿都在 21px 左右，
切换时不跳大小。

`star` / `clock`（收藏 / 最近观看）从 17px 提到 20px，几何一起放大：星形按外接 R 8.6 / 内接
R 3.7、绕 (12,12.2) 每 36° 交替算十个顶点（旧的手调版五条臂长短不一，20px 下看得出来），
钟面半径 8.25 → 8.6。**频道卡上的收藏星是同一套几何**（`Sidebar.vue` 里内联的那份 path），
两处必须同步，否则同一枚星在两个位置长得不一样。

**④ 顶栏五个入口只留图标**。AI 管家 / 一起看从 `NowBar.vue` 的 `.controls` 搬到顶栏搜索胶囊
左侧，预约 / 录制 / 节目指南去掉 `.screen-btn-label`，五个统一 32×32。

两侧工具组**不是 flex 排队，是绝对定位锚在胶囊左右缘**：

```css
.top-tools { right: calc(50% + min(220px, 23vw) + 8px); }   /* 左组：右缘钉在胶囊左缘外 8px */
.stage-top { left:  calc(50% + min(220px, 23vw) + 8px); }   /* 右组：左缘钉在胶囊右缘外 8px */
```

胶囊本身是 `position:absolute; left:50%; transform:translateX(-50%)`（不占流），flex 排不到
「贴着它」。`min(220px,23vw)` 就是胶囊 `min(440px,46vw)` 的一半 —— **改一处必须同步另一处**，
`topbar.js` 里那条「两侧各距胶囊 8px」就是这条公式的同步检测点。**向左长**的好处：`aiBtn` 在
无 AI 支持时是 `hidden`，剩下的那枚仍然贴住胶囊，不会在左边留一块空洞。

窄窗有两条保命线：`@media (max-width:700px)` 藏掉左组（660px 实测左组左边 x=104、品牌标志右边
x=106，压上了），`@media (max-width:640px)` 再连右组一起藏（那里胶囊改成整行铺满）。

**⑤ 红绿灯下移 12px**（原生层，`mac-app/main.swift`）。实测数来自一个同尺寸同 `styleMask`
的探针窗口（1280×840）：

```
fullSizeContentView → 标题栏高 28（contentLayoutRect 高 812）
三枚按钮 frame = (x, 6, 14, 16) → 灯心距窗口顶 14px
.topbar 高 52、胶囊垂直居中 → 胶囊中心 26px        差 12px
```

**改的是整条 `NSTitlebarView` 的位置，不是按钮自己的 `origin.y`**：按钮高 16，下移 12 后
`origin.y` 变 -5，底部 5px 越出父视图 bounds —— AppKit 的 `hitTest` 对 bounds 外一律不命中，
那 5px 就成了点不动的死区（探针的 B 方案实测得到的就是这个结果）。整条下移则百分百在 bounds 内，
父容器 `masksToBounds` 为 false，不会被裁。

写**绝对值**不写 `-= 12`：resize 与全屏进出后系统会把标题栏归位，所以 `windowDidResize` /
`windowDidExitFullScreen` / 启动时各摆一次，调十次和调一次结果相同（幂等）。启动那次还要
`DispatchQueue.main.async` 再来一遍 —— `orderFront` 那一刻 `NSTitlebarContainerView` 的 bounds
还是 0，同步调会算出 `base = -28`。函数里对 `h == 0` 有 guard，所以首次同步调用只是「试一次」。
自检开关 `IPTV_WIN_PROBE=1`，打印 `box.h / base / y / frame`。

验收：

| 项 | 结果 |
|---|---|
| 网格几何 | 2 列 × 133.5px、卡 134×56、`border:0`、`radius:10px`、台名 15px / 分类 12px、台名不省略 |
| 侧栏 | `#rail` 300px（1440）；≤960 断点 236px，仍是 2 列 |
| 分段控件 | `.vbtn` 30×28，两段合计 66px（与旧版两个 32 宽按钮同宽） |
| 顶栏 | 四段式 `brand / top-tools / search / stage-top`；`sendHeaderControls` 上报 5 → 7 个控件；两侧距胶囊各 8px；三个工具按钮 32×32 且无文字 |
| 红绿灯 | `box.h=28 base=0 y=-12`，灯心 26px = `searchCenterY` |
| 冒烟 | `RUN-ALL: OK`（16 面全绿）；单测 78/78；`TOKENS/B-VISUAL/ICONS-LINT` 全 OK |

基线重采（4 份 + 1）：`face-style-{rail,now,stage,chrome}.json`、`topbar-style.json`、`responsive.json`。
重采前逐条归因过：rail 383 → 385 元素是 `list` 图标多了两个 `<circle>`；now/stage/chrome/epg 的
横向位移全是 36px（侧栏宽度的差），nowbar 的元素序号错位是两个按钮搬走导致的。

一处**只能靠人确认**的取舍：网格里不画台标之后，「一眼认出是哪个台」靠的是台名文字。
44 个频道里 `CCTV1综合`～`CCTV17` 这一类名字区分度够，但台标党的识别速度会慢一点 ——
这条没法写进断言，等真机看一眼再定。图二原稿里也只有两行字，所以我按「文字网格」落地。
**结论（2026-12-12，P3d）：人看了之后驳回了这个取舍 —— 网格把台标请回来，改上下布局。**

### P3b：画面右上角流信息面板（2026-12-12）

需求一句话：「播放框右上角加个小的信息图标，点击图标显示正在播放的流信息。」
`#screen` 因此从 8 个子节点变成 10 个（新增 `#streamInfoBtn` 与 `#streamInfoPop`，追加在末尾）。

**叠放次序是这一版唯一的几何问题**。右上角原本已经有 `.screen-chip`（全屏时才显示的台名角标），
两枚东西必须同框且不打架：

```
流信息按钮  right:10 + 宽 26  → 左边缘落在「距右 36」
台名角标    right:46          → 右边缘落在「距右 46」   间隙 10
```

46 而不是 44：（44 才给出 8px 间隙）但按钮自己的 `right`/`top` 都是 10，**10 + 26 + 10 = 46**
让角标的内缩与按钮的内缩同值，比硬凑 8px 更整齐。这条注释直接写在 `theme.css` 里，
因为它是个「算出来的数」，下一次改按钮尺寸时必须跟着改。

**取不到的值写「—」，不猜**。mpv 内核不向网页暴露分辨率与码率，所以：

| 行 | 来源 | 取不到时 |
|---|---|---|
| 频道 / 源 / 中继 | 当前 `state.current` + `state.aggregated` 反查 | `—` |
| 协议 | 播放地址后缀（m3u8 / flv / mp4 / rtmp） | `—` |
| 内核 | `video.src` 是 `blob:` → HLS.js，否则「原生 video」 | 恒有值 |
| 画面 | 只能读 `video.videoWidth/Height`（**没有**帧率和编码） | `—`（未起播时必然） |
| 已播 / 缓冲 | `currentTime` / `buffered.end(len-1) - currentTime` | `—` |

缓冲那行必须 `try/catch` 包住：非 MSE 内核的 `buffered` 可能长度为 0，`end(-1)` 直接抛
`IndexSizeError`。面板不因为一行取不到就整块失败。

**面板在 `#screen` 里面，所以点击会冒泡成「点画面 = 暂停」**。`screenClickTarget` 的白名单
加了 `.stream-info, #streamInfoBtn` 两个选择器；按钮与面板自己也各挂一次 `stopPropagation`。
闸门里专门有一条量这件事（`点面板不会穿透成「点画面 = 暂停」`）—— 这是本次最容易漏的一处。

Esc 的优先级插到最前：`siOpen` 时先关面板再 `return`，压在抽屉 / 全屏 / 搜索框之前。
两处键盘入口（`keydown` 与 `window.__nemoKey`）都要加，只加一处等于没加。

验收：

| 项 | 结果 |
|---|---|
| 结构 | `#screen` 10 个子节点，顺序 `…screenChip, playbar, streamInfoBtn, streamInfoPop` |
| 开合 | 点图标开 → 再点关；外部点击关；Esc 关；切台时若开着会重算 |
| 内容 | 起播后 9 行（频道/源/协议/内核/画面/已播/缓冲/中继/地址），地址是 `resolvePlayUrl` 之后的值 |
| 未起播 | 给提示语，不铺空表 |
| 不穿透 | 点面板内部不关、也不触发暂停 |
| 叠放 | 全屏时角标与按钮间隙 10、垂直中心差 2（`stage.js` 几何断言） |

**基线重采只动了 stage 一份**（`face-style-stage.json`，50 → 56 元素）。56 − 50 = 6 全是新节点：
按钮本身、它的 `svg`、`circle`、`path`、`circle`，加空面板。逐条对数过，没有别的元素变值。

⚠️ **一个闸门盲区，顺手补掉了**：`.screen-chip` 平时 `display:none`，基线里量到的是 `0×0`，
所以把 `right` 从 46 改回 12 在 `face-style` 里**照不出任何差异**。这类「只在某个模式下才存在」
的元素，计算样式快照永远拍不到，只能写显式几何断言 —— `stage.js` 里那两条（间隙 / 水平线）就是
为此加的，测量时临时给 `body` 加 `fs-mode` 并 `chip.hidden = false`，量完还原。

### P3c：信息条重排 + 顶栏收紧（2026-12-12）

同一批的第二次界面调整（用户给了 1 张现状截图 + 1 张参考图 + 四条要求）。四条各自一句话，
但它们叠在一起改动的是同一条信息条，所以放在一节里说。

**① AI 管家与画质撞图标**。两处原本是**同一段 sparkle 双星路径**（`aiBtn` 在 TopBar.vue、
`hqBtn` 在 Screen.vue，各内联一份），同屏出现就分不清谁是谁。画质继续用星（星 = 增强），
AI 换成具象的**机器人头像**：天线 + 圆角方头（16×12、圆角 3.6）+ 两只 r1.35 的实心眼 +
一条嘴线 + 两侧耳键。眼睛必须实心 —— 描边版在 17px 下糊成一团。
（⚠️ 这一稿在同日 P3d 被用户否掉重画，终版见 P3d ⑥：方头 + T 形天线 + **横向胶囊眼**。）
`stage.js` 里加了一条「两枚图标的 `innerHTML` 不许相同」，防的是下次复制粘贴再撞一次。

**② 搜索胶囊 440 → 220**，两侧工具组跟着从 `min(220px,23vw)` 收到 `min(110px,11.5vw)`：

```
胶囊 .top-search-wrap { width: min(220px, 23vw) }          ← 减半
左组 .top-tools  { right: calc(50% + min(110px,11.5vw) + 8px) }   ← 它的**一半** + 8
右组 .stage-top  { left:  calc(50% + min(110px,11.5vw) + 8px) }
```

这三个数是绑定的，`topbar.js` 里「两侧各距胶囊 8px」是同步检测点，`wrapWidth === 220`
是另一半。另外把搜索框里的放大镜从 15px 提到 17px —— 它是顶栏里唯一的 15px，
胶囊减半后紧挨着两侧的 17px 图标，差 2px 看得出来。`topbar.js` 新增
「顶栏所有可见图标统一 17×17」把这件事钉住（只量 `width > 0` 的，hidden 的按钮是 0×0，
那不是「小」是「没显示」）。

**③ 台名右侧的收藏星**。`#nowFav` 是**按钮**不是装饰：项目里不留点不动的死键，
点了走 `favCurrent()`，和菜单「收藏当前频道」、侧栏卡片上的星是同一条路径
（`toggleFav` → `prefs:changed` → 重画）。未播放时隐藏 —— 否则台名后面会挂一颗无意义的空心星。

**④ 中间改成「节目单图标 + 滚动节目名」**。`#epgBtn` 从 `.controls` 搬进 `.now-prog` 并去掉文字
（id 不变，`e` 键与 `36-epg-ui` 的 `toggle('on')` 照旧）。走马灯是**两份同文副本 + 位移 −50%**
的无缝循环：

```
.prog-run .pt + .pt { display: none }      /* 不滚时第二份不参与排版 */
.prog-run.run .pt + .pt { display: inline-block }
@keyframes prog-marquee { from { translateX(0) } to { translateX(-50%) } }
```

时长由 JS 按 **40px/s** 写入 `animation-duration`，只有「文字宽 > 容器宽」才加 `.run`。
这里的 `linear` 是**对的**：匀速滚动必须是线性，缓动会让它一顿一顿；
「曲线只用 `--ease-out`」管的是有起止的动作（hover / 展开），不是匀速循环 ——
与两处进度条同一条道理，注释写在 CSS 里。另配 `prefers-reduced-motion` 直接停掉。

**⑤ 外部播放器按钮从文字键改成图标键**。`#player` 原来是「用 IINA 打开」的文字按钮，
现在是 34×34 的图标键（`.ctl.ctl-sq`），名字全挪到 `title` / `aria-label`。

⚠️ 这一改有个**必须一起改的地方**：`35-source-panel-ui.js` 里那句
`btn.textContent = '用 X 打开'` 会**把图标冲掉**（一次 textContent 写入 = 清空子节点），
按钮会变成一个空方块。已改成只写 title / aria-label，`stage.js` 用
「按钮里只有一个 svg 且 textContent 为空」两条断言守着。

**踩到的两个坑**

- ⚠️ **`prefs:changed` 只许一个订阅者**。这两块最初写在 `50-bindings.js` 里、自己 `bus.on`
  了一遍，`layer-probe.js` 立刻报「三个事实事件各 1 个订阅者 → 1/2/1」。这条断言的语义是
  「一个事实事件只有**一个重画入口**」，不是数量洁癖。改法是整块搬进 `31-sources-ui.js`
  （它本来就是这个事件与 `channelSwitched` 的订阅者），挂进已有 handler，订阅数回到 1/1/1。
  顺带把它并进 `31` 自己的 30s ticker（节目换场跟着换），省掉一个多余定时器。
- **信息条矮了 7px，画面区跟着长高 7px**。`#epgBtn` 搬走之后 `.controls` 在没有外部播放器的
  机器上是空的，条高就只剩文字那一行（60 → 53），`#screen` 从 788 变成 795，stage 面快照
  直接报 40 处差异。给 `.now-main` / `.now-prog` 加 `min-height: 34px`（= `.ctl` 的行高）
  让条高不随右侧按钮数量跳动。**这不是把高度写死**：34 是控件行自己的高度，条高仍由 flex 撑开。

验收：

| 项 | 结果 |
|---|---|
| 胶囊 | 220×32（原 440），两侧工具组各距它 8px |
| 图标 | 顶栏所有可见 svg 均 17×17（含放大镜）；AI 与画质的路径不同 |
| 信息条 | 四块 `now-main / now-prog / src-switch / controls`；条高稳定 60 |
| 收藏星 | 有当前频道才出现；点一下 `aria-pressed=true`，再点回 false |
| 走马灯 | 短名静止、长名滚动且第二份副本参与排版；24.9s ≈ 950px / 40px/s |
| 外部播放器 | 按钮里只有 1 个 svg、`textContent` 为空 |
| 冒烟 | `RUN-ALL: OK`（264 条断言）；单测 78/78；三档 lint 全 OK |

基线重采 3 份：`face-style-now`（21 → 33 元素）、`topbar-style`（37 → 43 元素）、
`responsive`（`.top-search-wrap` w 440 → 220、x 随之右移 110）。`face-style-stage` 与
`face-style-chrome` **不需要重采** —— 那 40 处差异修掉条高后自动消失，反证了归因正确。

### P3d：频道卡浮标 + 台标垫底 + 网格台标回归（2026-12-12）

用户一次给了九条，全是「看着不对」的观感问题（附一张信息面板截图）。九条落在三处结构，
其余零碎（字号、图标重画）跟着一起改。

**① 频道卡上的三块浮标全部绝对定位**。原先把「直播」胶囊塞在 `.col` 的排版流里，
它一长就会把台名挤走；现在胶囊钉右上（`top:3; right:8`）、收藏星钉右下
（`bottom:3; right:6`），`.col` 只留 `padding-right:24px` 给它们让通道。判据不是某个具体
间距，而是**胶囊在上半、星在下半、两矩形不相交**（卡高 53 时中心分别在 14 / 39，`gap=5px`）。

这条的隐藏难点是 `.compact` 密度：`17-settings-ui.js:30` 按 `settings.density === 'compact'`
往 body 挂类，卡高 53 → 45，同一套坐标会立刻叠成团。所以浮标尺寸/偏移都补了 `body.compact`
档（胶囊 20→16 高、星 20→16）。

**② 台标垫底用错 token 才是「暗色图标太丑」的真身**。台标后面铺的是
`--color-logo-bg: #101216` —— 那是给整块画面 / 徽章渐变用的近纯黑，铺在每张 44×44 的台标
后面就是一列小黑方块。新增 `--color-logo-plate`（浅色 `#fff` / 深色
`rgba(255,255,255,.92)`）专供台标。两类底色的语义从此分开，别再混用。

★ 这一条**快照守不住**：`face-style` 记的是 `backgroundColor` 的值，它不知道
`rgb(16,18,22)` 在浅色主题下意味着黑块。只能按**相对亮度**单独量（`chan-card.js`）。

⚠️ **同日二改：垫底和描边都被推翻了**（用户：「频道图标的那个框框，你去除掉吧」）。
`--color-logo-plate` 的浅底 + 1px 描边在一列看下去就是四十个空格子 —— 修「黑方块」时
把问题从「太黑」换成了「太框」。终版是**背景与描边全部归零**，台标直接落在侧栏底色上。
`--color-logo-plate` 两处声明**已删除**（改完全局搜索只剩它自己的声明，即为死 token），
原位置留了一段注释讲清「别再给台标垫一层浅底」以及「白底白字的台标按单个补」。

**③ 网格形态把台标请回来了**。P2c 当时为了台名宽度把网格台标整个删掉（96–133px 的格子里
塞 44px 台标，台名只剩一行 60px），代价是网格读起来像一份纯文字清单。这一版改成**上下布局**：
台标 `40×22` 上对齐、台名换到下一行（仍有 118px）。横排塞不下 —— 133px 减去 40 台标和 8 间距，
只剩 85px 给 15px 的台名，长名必然截。

配套三处跟着变：网格里的星从右下改到**右上**（`top:4; right:4`，避免和台标抢位置）；
网格里**不画直播胶囊**（在播由左侧 2px 品牌竖条表示，见 P2c）；`grid-mode` 的 `padding` 收到 8px。

**④ 侧栏：删「分类」、重画两个快捷图标、加节目指南入口**。删标题是纯收益（省下的高度全给列表，
`responsive` 里 `.groups.y/.chans.y` 各上移 34.5px），但 **`#catTitle` 节点不能删** ——
`20-pwa-boot.js:84` 的 `renderView()` 会按 id 取它，缺了就打 warn。模板里留一个空节点 +
`.cat-title-gone{display:none}`。

快捷图标重画了两个：星星按标准五角星的外接 8.8 / 内接 4.2 重算十个顶点（手调版五条臂长短不一，
20px 下看得出来）；`clock` 换成回拨箭头 + 钟面（`history`，语义是「看过」而不是「几点」）。
第三个按钮是**节目指南**（新画的 `calGrid`），它挂在 `.quick-row` 里但**不属于分类快捷项**，
所以 `sidebar.js` / `sidebar-race.js` 里的 `.qbtn` 选择器一律加 `:not([data-guide])` —— 否则
会去找它不存在的 `.qn` 条数元素而崩在 `null.textContent`。

**⑤ 信息按钮挪到 20%/20% + 5s 隐身 + 「画面」行有真读数**。前两条写在
`docs/ui-contract.md` §3 的叠放表里，这里只记第 3 条的**跨层**性质：mpv 走 libmpv 渲染到
自己的图层，`#video` 是空元素、`videoWidth` 恒 0 —— 网页侧读不到任何东西，这是渲染路径决定
的，不是没写。真读数只能由原生侧读 mpv 属性再送回来：

```
mpv_observe_property(h, 1, "width", MPV_FORMAT_INT64)   // MpvPlayer
  → reportMediaInfo()（width 变化时取 height / video-format / pixelformat / fps / bitrate）
  → onMediaInfo → wv.notifyMPV("media", json)            // main.swift，挂在已有通道上
  → window.__mpv('media', text) → window.__mpvMedia      // 10-mpv-pip.js
  → mediaText() 拼成「1920 × 1080 · H.264 · 10bit · 25 fps · 4.2 Mbps」
```

换台时 `mpvPlay()` 先把 `window.__mpvMedia` 置 null，避免把上一台的分辨率挂在新台上。

**⑥ AI 管家图标重画**（九条里的第 4 条：「机器人图标换个版本，这个有点太丑了」）。
P3c 那版是「圆角方头 + 圆点眼 + 耳键」，用户否掉。做法是**先出样张再动手**：同一批画了
A 圆头（圆角 6.4 + 微笑弧）/ B 芯片（方头 + T 形天线 + 横向胶囊眼）/ C 对话（气泡 + 双眼）/
D 笑眼（`^ ^` 眼）四稿，每稿给 64px 与 17px 两种尺寸并排渲染，用户选 **B**。

终版 24 网格：方头 16.4×12.6（rx3）、T 形天线（竖杆 7→4.2 + 横梁 4.8）、两颗横向胶囊眼
（3.2×2.6、rx1.3 实心）、一条嘴线、两侧竖条耳键。

★ **眼睛改成横向胶囊不是审美偏好，是防撞形**：圆点眼在 17px 下和顶栏里其它「实心小点」
（录制按钮的红点、列表项圆点）读起来是同一个东西；横胶囊才读得出「一双眼睛」。
`stage.js` 里「AI 与画质不是同一段路径」那条断言继续守着（防的是复制粘贴撞形）。

**⑦ 看完成品之后的第二轮三条**（同日，用户重新描述了一遍）

第一轮九条上线后用户打开 App 看，给了四条反馈，其中三条是**对第一轮的纠正**。这三条没有
一条是"没做"，全是"做错了对象 / 做过头"：

- **收藏星改错了对象**。原话：「我说的是底部频道名称旁边的收藏图标，不是你现在改的这个。」
  第一轮我把侧栏频道卡里的 `.fav` 放大了（那颗是列表里的收藏态标记），他要的是播放画面
  下方信息条里台名右侧的 `#nowFav`。**同一个词在界面上指着两颗星**，我按自己更容易找到的
  那颗下手了。终版：`svg` 13 → 18、容器 22 → 28（相邻 `.prog-ico` 是 24，不再同高，
  靠 `.now-main` 的 `align-items:center` 居中）。
  ★ 教训是**定位靠用户坐标而不是我的 grep 命中**：他说"底部""频道名称旁边"两个词已经
  唯一确定位置，我应该先按这两个词去数界面里到底有几颗星。
- **台标框去掉了**（细节见上面 ② 的 ⚠️）。这是"修一个问题引入另一个问题"的典型：
  为治黑方块垫了浅底，代价是每张台标外面一圈可见方框。
- **「频道」行头放大 + 宽松/紧凑开关**（本轮唯一的新功能）。行头 11 → 13px，
  右侧加一组分段控件。关键是它**不是新设置项**：`settings.density`（`01-settings.js:24`，
  默认 `normal`）早就存在，`17-settings-ui.js:30` 据此往 body 挂 `.compact`（卡高 53 → 45），
  设置面板里本来就有一组 `seg('setDensity')`。侧栏这两个图标只是**第二个入口** ——
  必须走 `saveSettings({ density })` 让它广播 `settingsChanged`，**不能在组件里直接
  toggle body 类**（两处都写，迟早出现"按钮亮着但行高没变"）。

图标画法：`rowsLoose` = 两条粗间距横线、`rowsTight` = 四条密排横线。用「同样宽的线、
不同条数」表达密度，比画两排小方块耐 16px —— 方块在 16px 下会糊成麻点，横线始终读得出行距。

★ 这一轮的闸门都在 `chan-card.js` 第 1 节与第 6 节，其中第 6 节有个**顺序陷阱**：
第 3 节把视图切成网格后没有切回来，而网格卡高 79/81 且不走 `.compact` 那一套，
不先点回列表就会量到"点了紧凑也没变化"的假红（或假绿）。开头补一次
`#catView .vbtn:first-child` 点击 + 等两帧。

★ 另外给 `stage.js` 补了一条**尺寸断言**（`svg ≥16 且容器 ≥26`）：`face-style-now` 快照
记得到这两个值，但快照区分不了"故意改的"和"改坏了"——重采基线时手一滑就把缩小版当成
新常态。凡是"用户明确说放大/缩小"的尺寸，都值得在快照之外单独钉一条。

**踩到的三个坑**

- ⚠️ **`.idle` 的 opacity 读不到 0**。`transition` 让它从常驻值 `.62` 走 0.16s 到 0，
  断言若在 class 刚挂上时取 `getComputedStyle`，拿到的是中间值 `0.62` → 误判「没生效」。
  要先 `waitForFunction(opacity === 0)` 等动画走完，再取值。
- ⚠️ **改了 `.vue` 只跑 `build:theme` 不够**。侧栏的产物是 `b-sidebar.js`（`build:lib`），
  `build:theme` 只产出 `b-theme.css`。症状是冒烟报「侧栏仍是 6 个快捷按钮 / 5 个」，而源码里
  明明已经改过。
- ⚠️ **`page.evaluate` 里同步读 DOM 拿到的是旧节点**。Vue 的 `renderList()` 只 bump 版本号，
  真正的新节点在下一个 tick。症状是「no chip/fav」。改 `async` + 双 `requestAnimationFrame`；
  另外顶层 `const` 落在全局词法环境、eval 看不见，得用 `page.addScriptTag` 桥接 `window.__R`。

验收：

| 项 | 结果 |
|---|---|
| 台标（二改后） | 无垫底色 `rgba(0,0,0,0)`、无描边 `0px none`；真机像素扫描：台标左侧 2px 处 = `(238,239,242)` 纯侧栏底 |
| 胶囊 / 星 | `gap=5px`，矩形不相交，中心 14 / 39（卡高 53） |
| 网格台标 | `display:block`，`40×22`，台名可用宽 118px |
| 计数 | 11px → 13px + `tabular-nums` |
| 分类标题 | 文本为空、高 0、锚点在 |
| 信息条收藏星 | `svg 18 / box 28`（原 13 / 22）；`stage.js` 有尺寸断言 |
| 行头 / 密度 | 字号 13px（原 11）；点紧凑 `body.compact` 为真且卡高 `53 → 45`，点宽松可逆；`aria-pressed` 跟随；同时只有 1 个 `on` |
| 信息按钮 | `(998,144)` = 画面 20%/20%；`opacity 0` + `pe:none`；面板开着不隐 |
| 机器人图标 | B 芯片稿（方头 + T 天线 + 胶囊眼），17×17；与画质星形不同路径 |
| 「画面」行 | `1920 × 1080 · H.264 · 10bit · 25 fps · 4.2 Mbps`；无读数时「—」 |
| 冒烟 | `RUN-ALL: OK`（**296 条断言**，P3d 两轮共加 32 条）；单测 78/78；三档 lint 全 OK |

基线重采 4 份（二改后）：`face-style-rail`（385 → 393 → **403**）、`face-style-now`（**33**）、
`topbar-style`（机器人图标 5 处元素身份变化）、`responsive`（`.chans.y` 174.5 → **184**、
`.chans.h` 670.5 → **661**）。差异逐条核对过来源：`catTitle display:none`、
`fav 18×14 static → 22×22 absolute`、`col padding 0 → 0 24px 0 0`、`count 11px → 13px`、
行头 34.5 → 44px（+9.5 把列表推下去并矮 9.5）、`nowFav` 22→28 且内部 svg 13→18。
**`face-style-stage` / `face-style-chrome` 二改后不需要重采** —— 这一轮没动画面区。

### P3e：星居中 + 信息按钮 10% + 删品牌 + 侧栏到顶可拖（2026-12-12，三改 / 四改）

九条之后用户又连着提了两批。三改四条、四改一条（唯一的新功能），共同点是
**都在动「位置」**：两条是浮标与按钮的分之一，一条是删元素，一条把侧栏从「顶栏下面的
一格」变成「一竖到顶的一列」。

**① 收藏星改成「在角标下方那段带里居中」**（三改）。原来是 `bottom:3` 贴底，角标一上去，
星和角标之间空出一大块。改成 `top:19; bottom:0; margin-block:auto` ——
**不把卡高 53 抄进公式**，任何密度都自动对。判据是「星的中心 vs 带的中点」±2px，
量的是相对值：写死 `bottom:N` 在两种密度下必有一种偏，而卡高是真实设置项。

★ 踩到的坑：`absolute + bottom:0` 会**扩散到网格形态**，网格里的星被上下拉成一条。
网格那条规则必须显式 `bottom:auto; margin-block:0` 撤回。

**② 流信息按钮从 20%/20% 挪到 10%/10%**（三改）。快照记得到 `top` 的值，记不到
「10% 是不是真的落在画面区那块空白里」，所以 `stage.js` 补的是**相对百分比**断言
（右 10% / 上 10%，±1%），顺带守住「四边都在画面内」。同步改了 `.stream-info`
面板宽度 `80% - 16px → 90% - 16px`：右边距少了 10%，不同步就会凭空白窄。

**③ 左上角的台标与「小丑鱼」四个字删掉**（三改）。顶栏那条「品牌区左内边距 84」
的断言随之改为「顶栏左缘接住侧栏右缘 + 内边距 18」，`topbar.js` 从「守存在」反过来守
「不存在」（`.brand-name` / `.brand-mark` 都不该在），同时守「抽屉开关仍在」——
删的是品牌装饰，不是功能键。

**④ 侧栏到顶、同色、可拖宽、可收起（记忆）**（四改，唯一的新功能）。

- `.rail` 从「顶栏下面的 flex 列」改成 `position:fixed; inset:0 auto 0 0`，
  顶栏与 `.layout` 用 `margin-left: var(--rail-w)` 让位。等价于两列布局，但**不动
  `index.html` 的固定骨架**（`<header id="topbar">` 与 `.layout` 是并列兄弟，
  挪进 layout 要同时改三个组件的挂载点）。
- **`--rail-w` 是唯一宽度源**：拖拽只写这一个变量，侧栏 / 顶栏 / 舞台三处同时跟手。
  判据是 `topbar.left === rail.right`，两处各守一条。
- `.rail` 设 `-webkit-app-region: drag`（整条可拖窗口）→ 必须给所有直接子节点 `no-drag`，
  否则按钮点不动、列表滚不动；拖拽条自己也 no-drag（它有一段落在顶栏拖拽区里）。
- **到顶之后红绿灯落在侧栏上沿**：`.rail` 的 `padding-top:50` 让开，顶栏左内边距 84 → 18；
  只有「收起侧栏」那一档需要重新躲（`body.mac.rail-collapsed .topbar`，必须带 `.mac` 前缀，
  否则网页版白留 84）。
- 拖拽手势：`pointerdown` 里 `setPointerCapture`（9px 热区，不捕获的话指针一滑出去就收不到
  `move`，手感是「拖一下停一下」）→ `pointermove` 写内联变量（预览）→ `pointerup` 才
  `saveSettings({ railWidth })`。一次拖几十帧，每帧写 localStorage 会把它写爆。
  双击复位 300。

★ **踩到的真坑：内联 `--rail-w` 把 960 断点整条压死了。** 第一版写的是
「960 及以下用 `:root{--rail-w:236px}`」，但内联声明在 html 上，优先级高于样式表里的
**任何**规则（媒体查询也不例外），于是 700–960 的窗口里侧栏仍是用户上次的 300，
顶栏和舞台各被挤掉 64px。暴露它的是 `responsive.js`：960/700 两档各比 1440 多 8 处差异。
修法是「宽窗口写内联、窄窗口 `removeProperty`，`resize` 防抖 120ms 重算」。

★ **第二个坑：单测桩缺 `style.setProperty`。** `documentElement` 的桩是 `style: {}`，
侧栏宽度一改成写自定义属性，加载 `14-shell-mobile.js` 就抛
`root.style.setProperty is not a function`，连挂两个测试文件（`layers` / `unit`）。
**桩缺方法时补桩，不给业务代码套 try-catch 掩盖** —— 现在桩里是真的一张 `Map`。

★ **第三个坑：`calc(var(--radius-card) - 1px)` 被圆角闸门判成档外值。** 不去改闸门口径，
而是把它变成一个 token `--radius-card-in`：改卡片圆角时角标跟着变，
不会出现「改了一处、另一处还是 -1px」的 1px 戳出轮廓。

验收：

| 项 | 结果 |
|---|---|
| 星居中（宽松 / 紧凑） | 卡高 53：带中点 37 / 星中心 36（偏 0px）；卡高 45：偏 0px |
| 角标形状 | `tl/tr/br/bl = 0 / 13 / 0 / 10`，卡片 14 vs 角标 13（不戳出） |
| 信息按钮 | 右 10% / 上 10%；`left=1126 top=72 right=128 bottom=622` |
| 左上角 | `.brand-name` / `.brand-mark` 都不存在；`#railToggle` 在，17×17 |
| 侧栏 | `fixed`、`left/top=0`、高 = 视口 900、底色与顶栏同一个计算值 |
| 宽窄 | 默认 300；拖 +80 → 380（顶栏/舞台同步）；收边 220 / 460；双击 → 300 |
| 记忆 | 松手才落盘；刷新后 `collapsed:true` 且 `railWidth` 仍在；展开回到原宽度 |
| 冒烟 | `RUN-ALL: OK`（**325 条断言**，本轮新增 29 条）；单测 78/78；三档 lint 全 OK |

基线重采 4 份：`topbar-style`（43 → **41** 元素，品牌两节点删除，`railToggle` 从
0×0 → 32×32）、`face-style-rail`（403 → **404**，新增 `.rail-resizer`；
全部元素 y −16、`rail` 从 `static/848` 变 `fixed/900`、`appRegion` 全表新增
`drag/no-drag`）、`face-style-stage`（6 处：按钮 `1186,210 → 1300,131`、面板宽
`80% → 90%`）、`responsive`（1440/1080 顶栏与舞台 x `0 → 300`、`chans.y 168`、
960/700 档 x `236`、390 档 `top-search-wrap.x 84 → 18` 且宽 `294 → 360`）。
差异逐条核对过来源，不是「红了一律重采」。

### P3f：抽屉键搬进侧栏 + 外观键 + 侧栏松间距（2026-12-12，五改）

用户两条：「把边栏管理快捷图标放到边栏左侧，并在旁边加上一个浅色/深色的调节图标」，
以及「左侧边框的组件排列过于紧密，按原先定义的规则调整下」。前者动位置，后者动节奏。

**① 抽屉键搬进侧栏头顶，并加一个「回程键」。** 上一轮把 `#railToggle` 放在顶栏左上角，
是因为侧栏收起后整块 `display:none` —— 键要是住在里面，收起就再也展不开。
这一轮用户明确要它到侧栏左侧，所以拆成**两个节点、一个动作**：

| 节点 | 住哪儿 | 什么时候可见 | 干什么 |
|---|---|---|---|
| `#railToggle` | `.rail-head`（侧栏左上） | 侧栏展开时 | 收起 |
| `#railExpand` | `.brand`（顶栏左上） | `body.rail-collapsed` 时 | 展开 |

它们是**互斥的两档**，永远只有一个可见（`rail-manage.js` 三个状态各守一条）。
★ 踩到的坑：`.rail-expand { display: none }` 被 `.iconbtn { display: grid }` 压掉 ——
两者特异性相同（0,1,0），而 `.iconbtn` 在文件后段，后者胜。症状是「没收起也看得见回程键」。
改成 `.brand .rail-expand`（0,2,0）才稳。

**② `.rail-head` 高 52 = 顶栏高，红绿灯的空白从 `.rail` 的 padding 挪进这里。**
`.rail` 的 `padding-top` 从 50 变 **0**（两处都留就是算两次，列表白掉 52px）。
五改时这排靠左，为躲红绿灯写了 `html.native body.mac .rail-head { padding-left: 64px }`
—— 写 `body.mac` 一条不够，它对**浏览器里的 Mac 版**同样成立，而浏览器窗口没有红绿灯，
白留 64px（`rail-manage.js` 在 Chrome 里量到 x=76 才发现）。
**八改把这排移到右侧后，这条整体删掉**：红绿灯在左上角，靠右根本碰不到；留着只会让
浏览器里的 Mac 版继续白留 64px。现在 `.rail-head` 是 `justify-content: flex-end`，
外观键右缘贴住侧栏右内衬 12px（真机实测 `themeRight 287` = 300 宽 − 1 边框 − 12 内衬，
收起键 x 219）。

★ **第三个坑（最隐蔽）：这排键落在原生拖动条下面。** `DragStripView` 覆盖
「顶部 52px、x≥80」，`80-watch.js` 的 `sendHeaderControls` 原本只上报 `header …` 里的元素。
键搬进 `.rail` 以后不在 header 里了 —— 网页端一切正常，**只有真机点不动**。
所以选择器补了 `.rail-head button`，`topbar.js` 那条「上报几个控件」也跟着改成
「4 顶栏按钮 + 搜索框 + 侧栏头顶 2 键 = 7」。数量没变，**组成变了**，注释里写清了。

**③ 外观键的真相是 `dataset.theme`，不是 `settings.theme`。** 后者存的是
`system / light / dark`，`system` 时它不是外观值，读它图标会显示反的。改外观有四个入口
（这颗键 / 设置面板 `seg('setTheme')` / 原生菜单 / 系统外观变化时 `applySettings` 自己重跑），
只有前三个发 `settingsChanged` —— 所以订阅用 `MutationObserver` 盯 `data-theme`，
四条路径一起覆盖，也不会出现「两处各记一份状态」。图标画的是**点下去会变成什么**
（浅色时显示月亮），`title` / `aria-label` 同步写成「切换到深色外观」。

**④ 侧栏松间距。** 原来整栏几乎只有一档间距（快捷图标 6 / 分类行 6 / 卡片 8 / 页脚 6），
任何两个元素之间差 2px 之内，读起来是一片挤在一起的方块。按 DESIGN.md 那条
「分组靠空白：组间间隔要大于行内衬」重排成三档：

```
行内衬 8   <   同组相邻 8–10   <   区块之间 12–16
（图标↔计数）  （快捷图标之间 / 分类区↔行头）  （分类区→「频道」16、列表→页脚 12）
```

控件高度 34 → **36**（快捷图标 / 分类下拉 / 视图分段三者同高；分段内部 30 + 2×2 内衬 + 2×1 边框 = 36，
**算得刚好**，写 34 会差 2px 露出底色）。只动间距与高度，颜色 / 圆角 / 字号一格没动。

★ **量差异的办法**：`face-style` 的元素身份是「序号 + tag + class」，顶部插 11 个节点后
400 个元素的 diff 全是「身份变了」，读不出结论。所以另起一份 `/tmp/rail-geo.js`，
按**选择器**对齐两侧（旧包内 `web/` 快照 39117 vs 工作区 39107），逐项列出 x/y/w/h/gap/pad。
结果：`rail.padding-top 50→0`、内容整体 y +2、`groups 74→82`、`qbtn 34→36`、
`catSel/viewRow 34→36`、`titleSub 44→50`、`chans.y 168→184 / h 677→659`、
`foot padding-top 10→12`，卡片本身（`chan` 53 高、内衬 8/10）**一格没动**。

验收：

| 项 | 结果 |
|---|---|
| 抽屉键位置 | `#railToggle` 的 `closest('.rail')` 为真；Chrome 里 x=12（原生壳 76） |
| 两排同高 | `.rail-head` 底 52 === `.topbar` 底 52；键 32×32、间距 4 |
| 收起 / 展开 | 收起：`railToggle` 不可见 + `railExpand` 可见；展开：反过来（→ 300，可逆） |
| 外观键 | 点一次 `light → dark`，图标路径变、`aria-label` 变、`settings.theme=dark`；再点回 `light` |
| 侧栏间距 | `groups 6→10`、`quick-row/cat-row 6→8`、`qbtn 34→36`、`titleSub 12/6→16/8`、`chans 8→10`、`foot 10/12` |
| 冒烟 | `RUN-ALL: OK`（**346 条断言**，上一轮 331；`rail-manage` 19 → **29 条**）；单测 78/78；三档 lint 全 OK；六指标 ❌ 1（见下，非本轮引入） |

### P3g：这排右移 + 收起键换图形（2026-12-12，八改）

用户看了收起键的实物以后说「你这个边框管理的图标太难看了」，并给了参考图；随后定稿
「B 吧，然后『边栏图标』『浅色/深色』排在边栏顶部右侧」。

**① 六稿里选一个，不是现场画。** 出了一版 A–F 六稿对比（每稿并排画 44px 放大版与**真实 17px**：
A 面板 + 左列实心 / B 面板 + 竖分割线 / C 双人字 / D 现行人字 + 竖条 / E 面板 + 内侧箭头 /
F 面板 + 左列淡底），用户选 **B**。★ 必须并排 17px —— 原稿 `collapse`（人字 + 竖条）在
44px 下没问题，缩到 17px 就成了一条人字读成播放器的「后退」，六个候选里只有 B 在两档下
都还认得出「左手一块面板」。落地成 `ICON_PATHS.panel = <rect 3.2 4.6 17.6 14.8 r2.6/> +
<path M9.2 4.8 v14.4>`，`80-watch.js` 的小窗折叠键仍在用 `collapse`（14px），所以**旧的别删**。

**② 收起态的回程键用同一枚。** 两键永不同时出现，不需要靠图形区分状态；另画一个
「反向人字」只会让人以为这是两个不同的按钮。`TopBar.vue` 里那枚是内联 `<svg>`（不在
`ICON_PATHS` 里也行，但描边仍是 1.8 / 24 网格 / `currentColor`，`icons.lint.js` 不看图形内容）。

**③ 右移顺带删掉「让开红绿灯 64px」。** 红绿灯在左上角，靠右碰不到；这条留着只会在
浏览器里的 Mac 版白留 64px。`.rail-head` 改 `justify-content: flex-end; gap: 4px`。

★ **假红一条：`justify-content` 的计算值会被规范化。** Chrome 报 `flow-end`、WKWebView 报
`flex-end` —— 同一份 CSS 两个引擎两个词，写死字符串必假红。断言按 `/^(flex-end|flow-end|end)$/`
收，真正的判据是几何（外观键右缘 = 侧栏右缘 − 1 边框 − 12 内衬；两颗键都在右半边）。

验收（八改，真机探针 + Chrome 两处一致）：

| 项 | 结果 |
|---|---|
| 头顶那排 | `headPadLeft 0px`（64px 让位删干净）、`headJustify flex-end`、`headBottom 52 = topbarBottom 52` |
| 靠右 | 外观键右缘 **287** = 300 − 1 边框 − 12 内衬；收起键 x **219** > 半栏 150；间距 4 |
| 真机通道 | 包一层 `nativeBridge.postMessage` 抓 `headerrects` → **8 个矩形**，末两个 x=219 / 255 就是这两颗（`y≈970` 是原生侧按底对齐的翻转坐标，既有设计） |
| 冒烟 | `RUN-ALL: OK`（**348 条**，上轮 346，+2 是新增的两条几何断言；`rail-manage` 29 → **36 条**）；单测 78/78；三档 lint OK |
| 基线 | `topbar-style` 42 条 1 处差异（`#4 path → rect`，即换字形）→ 重采；`face-style-rail` 9/10 处（两颗键 x +207、字形 `path→rect`）→ 重采；`responsive` **0 处**（`.rail-head` 盒子没动，不重采） |

基线重采 3 份（**逐条核对来源**）：`face-style-rail`（404 → **414/415**，新增 `.rail-head`
及其 4 个图标节点；其余全部 y +2~+16 与 `.chans.h` −18 都能在几何表里对上）、
`topbar-style`（41 → **42**，`railToggle` → `railExpand`，图标 1 条 path → 2 条）、
`responsive`（锚点 `.rail-toggle` → `.rail-head`；1440/1080/960/700 各 12 处、
390 6 处，全部是「品牌区塌成 0」「`.rail` 的 padding-top」「`.chans/groups` 位移」三类）。

★ **顺手修了 `responsive.js` 的一个假闸门**：`diff()` 原本只遍历**基线**的 key，
新加锚点在基线里不存在 → 直接跳过，等于加了个不检查的假锚点（而且 `b[k]` 会崩）。
现在遍历并集，缺一侧就明确报「基线没有 / 现在没有」。

遗留一条**不是本轮引入**的 ❌：`visual-metrics` 侧栏 M2 报「1 种奇数值 7px」。
来源是 `.fav { margin-block: auto }` 在卡高 53（内高 51）下解析出的 14/2 = 7px ——
它是**居中结果**不是作者写的间距。对旧包快照（39117）跑同一份体检，报告一字不差
（9 种间距、84%、同一个 7px），所以是口径问题而非回归；本轮把比例从 84% 抬到 85%。

## P3h：设置面板改选项卡 + 提醒面板合并 + 搜索框进侧栏（2026-12-12，十改 / 十二改）

用户的原话：「我想把设置节目按照标准应用程序进行设计，把预约和录制也拿到设置里面去，
设置内容按照选项卡进行分类」→ 看到原型后修订为「设置界面去掉预约列表和录制任务，
都迁移到边栏；边栏『外观模式』图标右边加一个提醒图标，有任务时红标提示；把搜索框也迁移到边栏，
放在频道的下面；机器人图标你建议放哪」→ 定稿「侧栏底部放 AI 和设置，『频道更新』图标放在
边栏『频道』两个字后面」→ 授权「你做吧，整体都做吧」。

**① 设置面板：左侧分类栏 + 六页**（860 宽 / 82vh / `overflow:hidden`）。`nav#setNav` 172px，
六颗 `[data-stab]`（通用 / 外观 / 播放 / 录制 / 连接 / 关于），右侧 `.settings-body` 688px 自己滚。
> 历史记录（12-12 十改当时）。2026-12-16 SET-V2 重划后为 **2 组 7 项**：日常 5（外观 / 播放与频道 / 录制与预约 / 智能 / 快捷键）+ 系统 2（数据与更新 / 关于）。
切换只走 `showSettingsTab(id)`：切 `hidden` + 同步 `.on` 与 `aria-selected` + 滚回顶部，
找不到对应页时不改状态。**导航键刻意不放图标** —— bundle 排在所有 `js/` 之前，静态模板首帧
`icon()` 不存在，而导航栏没有第二次渲染机会（页脚那组能放，是因为它去掉了 `v-once`）。

**② 两个抽屉合成一个**（`recScrim` + `bookScrim` → `notifyScrim`）：**外壳合并、内容不动**。
`#bookList` / `#recList` / `#ruleChannel` / `#bookGantt` / `#recSearch` / `#bookEpg` 一个都没改；
录制目录/格式/压缩 5 项配置搬进设置「录制」页，id 原样保留。红点从「各写各的 badge」改成
`notifyCount = {rec, book}` + `refreshNotifyBadge()` 合成。

**③ 搜索框搬进侧栏**（`#q`，落在「频道」行头与列表之间），**id 不许改**：`50-bindings.js`
的 `bindAll()` 第一行就 `$('q')`，取不到第一行抛错、`boot()` 整个不执行（页面全白）。

★ **最险的一处是 `.foot-btns` 上的 `v-once`**：B 版组件一直是「全静态、挂载一次永不 patch」，
但页脚这两颗键的图标来自 `icon()`，而 bundle 首帧运行时它还不存在 → `v-once` 把空字符串永久固化，
AI / 设置键变成两个空方块（不报错）。`stage.js` 跨面比对 AI 与画质的图标路径时抓出来的。

★ **`justify-content` 那条假红之后，又踩了同一类：按索引逐元素比对在结构重排时不可读。**
设置面板 182 → 221 个元素，逐节点比对刷出 138 处「位移噪声」，真回归淹在里面。
`drawers-shape.js` 加一条**按 id 集合比对**（丢一个 / 多一个才报），`face-style.js` 加
`KEYED=1`（按「tag.class + 第几次出现」对齐，只报新增/消失/值变化）。重采基线前先看这两条，
确认「消失的都是有意删的、新增的都对得上设计意图」，再 `--write`。

★ **顺手发现 `notifyScrim` 从来没有基线**：旧写法在基线缺失时 `continue` 跳过，
而 `fixtures/drawers.json` 里只有 `recScrim` / `bookScrim` —— 合并后这个最复杂的抽屉
一次都没被结构闸门验过。现在缺失即报红。

验收（十改 / 十二改）：

| 项 | 结果 |
|---|---|
| 单测 | **78/78**，0 fail |
| `RUN-ALL` | **OK**（`rail-manage` 36 → **37 条**、`topbar` 18 条、`drawers-shape` **22 条**、`buttons` 7 条、`focus-ring --deep` 114 个可聚焦元素） |
| 设置面板几何 | 860 × 496；nav 172、body 688；六颗分类键 32px 高、间距 2、无内容溢出（六页 `scroll.sh === scroll.ch`）——**12-12 十改当时的数据；SET-V2 后为 7 项** |
| 侧栏三键 | 183 / 219 / 255（各 32、间距 4、右缘 **287** = 300 − 1 − 12）；搜索框 x12 w275 y185；`#updSourcesBtn` 24×24 落在「频道」行头 |
| `headerrects` | **5** 个可见控件（2 顶栏按钮 + 侧栏头顶 3 键） |
| 基线重采 4 份 | `topbar-style` 42 → **18** 元素（搜索/预约/录制/AI 键全搬走 + `padding 0 12 0 18 → 0 18` 是修左右不对称的真 bug）；`face-style-rail` 414 → **439**（新增 27 全是提醒键 + 搜索框 + AI 键的节点，消失 2 是旧页脚两枚裸 `svg` 换成 `svg.ico`）；`face-style-drawers` settings 182 → **221**（新增 39、消失 **0**、非几何属性变化 **0**）+ 新增 `notifyBook` 81 / `notifyRec` 76 两步；`responsive` 锚点 13 → **15**（`.rail-search` / `.rail-notify` / `.rail-title-sub`），差异 5 类全部可归因 |
| `drawers-shape` | 320 → **401** 元素；id 集合：**丢了 0 个**，多的 6 个 = `setNav` + 迁进设置「录制」页的 5 个录制配置 id（全文档唯一、归属正确） |

## P3i：「一起看」搬进侧栏页脚 + 删掉顶栏右端的节目指南键（2026-12-12，十三改）

用户的原话只有一句：「把一起看图标放在 AI 管家右边，删掉右侧顶端节目指南图标。」
落地是两件互不相干的事，但**它们改的是同一个容器的两个方向**，所以必须一起验。

**① `#watchBtn` 从顶栏右端搬进侧栏页脚**，排在 `#aiBtn` 右边、`#settingsBtn` 左边。
顺序的理由：设置已经在最右、肌肉记忆在那儿，新增的插它前面而不是把旧的挪开。
判据不写索引，写「住在哪儿」——`watchInFoot`（`.foot-btns #watchBtn`）+
`watchLeftOfSettings`（`wb.right <= sb.left`）+ `footOrder === 'aiBtn,watchBtn,settingsBtn'`。
**id 还在 ≠ 搬成功了**：同一个 id 挂在另一个容器里，只看 `getElementById` 是全绿的。

**② 删 `#gridBtn` 连带删 `.stage-top` 容器和 `60-rec.js` 里的 `$('stageTop').hidden = false`。**
节目指南已经有三个入口（侧栏分类区 `.qbtn[data-guide]`、⇧⌘G、菜单），顶栏那颗是重复的。
`theme.css` 里 `.stage-top` / `.top-tools` 两组样式、`margin-left:auto`、`≤700` 的
`.top-tools{display:none}`、`≤960` 里那串选择器一起清掉，原位留墓碑注释。

★ **三个静默失效点，全都不报错：**

1. `85-epggrid.js` 的 `$('gridBtn')` 写在 `try` 块的**第一行**。节点没了 → `null.addEventListener`
   抛错 → 被**同一个 try 自己的 catch** 吞掉 → 关闭键、翻日键、行渲染**一整个块的绑定全不执行**。
   控制台干干净净，只是点了没反应。改法是先取再判空（`const gb = $('gridBtn'); if (gb) …`）。
2. `.stage-top` 不是「顶栏常驻工具区」，它是默认 `hidden` 的**画面上方工具条**，由 `60-rec.js`
   把它露出来。只删 `#gridBtn` 会留下一个空壳盖在画面上吃点击——容器和那行赋值必须一起删。
3. `sendHeaderControls` 的上报数量是**和原生 DragStripView 的硬契约**：顶栏清空后从 5 降到 **3**
   （只剩侧栏头顶的收起 / 外观 / 提醒）。少报一颗的后果是那颗键的点击被拖拽区吃掉，
   且只在真机出现——浏览器端一切正常。

★ **页脚加一颗键会把频道列表顶矮 7px。** `responsive.js` 报 `.chans.h` 619 → 612（960 / 700 两档），
根因在离它很远的页脚：236 宽的窄侧栏里 `.foot-row` 一行要 `26(logo)+8+128(读数)+8+66(两键) = 236`，
可用只有 211，默认 `flex-shrink` 把「显示 40 / 591 个频道」折成两行，`.foot-row` 从 32 撑到 39。
修法是 `.count{white-space:nowrap}`（宁可截断：截断不改别的面的几何，折行改）+ `≤960` 让出品牌 logo。
**截断会砍掉的恰好是两个数字**，所以窄侧栏必须让位而不是截断。

验收（十三改）：

| 项 | 结果 |
|---|---|
| 单测 | **78/78**，0 fail |
| `topbar.js` | 19 条（新增：只剩 `.brand`、可见控件 0、上报 3、页脚顺序、`gridBtn`/`stage-top` 已删、`[data-guide]` → `epgGridScrim`） |
| `RUN-ALL` | **OK**；`focus-ring --deep` 114 → **118** 个可聚焦元素（+1 页脚一起看键、+3 分类区入口） |
| 顶栏快照 | `topbar-style.json` 18 → **6** 元素；存活的 6 个（`.topbar`/`.brand`/`railExpand`/svg/rect/path）**值与顺序都没变** |
| 侧栏快照 | `face-style-rail.json` 440 → **446**；新增 6（`watchBtn` + span + `svg.ico` + circle + 2 path）、消失 0 |
| 响应式 | 15 → **14** 锚点（删 `.stage-top`）；其余 14 个在五档宽度下**逐值相同** |
| `.count` 口径变化 | 3 条（`white-space` / `overflow` / `text-overflow`），几何 0 变化 |
| 顶栏几何 | 只剩 `header.brand` 一个子节点；`headerrects` 上报 **3** |

## P3j：设置面板定尺寸 + 配置可带走 + 侧栏按钮放大（2026-12-12，十四改）

用户的五条要求挤在一句里：「设置页面设置一个固定大小，要比连接页面大一些；配置内容要可以保存为
配置文件，更新应用后配置仍然保存；并且支持自动打开上一次观看的节目；边栏按钮可以大一点；
去掉宽松和紧凑列表图标；把 AI 节目助手图标换成 AI 图标，然后放在搜索框后面。」
五条落成五处，互不耦合，但**它们都动侧栏与设置面板的几何**，所以只能一起采基线。

**① 设置面板定高 680。** 原来是 `max-height:82vh` + 内容撑高，六个分页从 278 到 501 不等，
切分类时整块面板**跳高跳低**，鼠标还没动目标就跑了。改成 `height:min(680px,82vh)`。
★ 这个数字**必须按 App 量**：连接页在网页版只有 209（没有播放源），在 App 里有两个源时是 605
——照网页版定 640，真机上就少 23px，露出一条谁也没预期的滚动条。判据是逐页 `.click()` 后
量 `[data-spane]` 的最大 `scrollHeight` ≤ `.settings-body.clientHeight`。

**② 设置项进配置文件（`v:1 → 2`）。** 收藏/历史早在 2026-11-30 就以磁盘为准
（`~/Library/Application Support/IPTVWeb/playlists/user-prefs.json`，App 声明的用户数据区，
更新只换包内前端），但 `settings` 一直只在 localStorage 里，所以「更新一次就回默认值」对它仍然成立。
现在一个文件装四样：`favs + history + settings + last`。
- 写：`bus.on(EV.settingsChanged, scheduleConfigFlush)`（400ms 节流，拖侧栏宽度会连发几十次）。
  订阅放在 `32-prefs-domain` 而不是 `01-settings`——后者加载在 `03-bridge` 之前，不认识原生桥。
- 读：只取 `settings` 里**已认识的键**（文件可能是旧版本写的或手工改过）；`!disk.settings`
  时补写一次，否则 v1 老文件会被判成「文件为准」把设置清空。
- `last`（上一次看的台）也进了文件：它本来只在 localStorage 的 `nemo-last`，
  而那正是「换 bundle id / 清缓存就没」的地方。
- 界面上是「通用」页末尾的 **一行**：路径 + `导出…` / `导入…` / `显示位置`。
  原生三个 action 全走 `NSSavePanel` / `NSOpenPanel` / `NSWorkspace.activateFileViewerSelecting`，
  都是 sheet，取消回 `{cancelled:true}` 不算错误。

**③ 侧栏按钮 32 → 36。** `theme.css` 里写成 `.rail .iconbtn`（特异性 0,2,0，与文件顺序无关），
**只影响侧栏**，顶栏/控制条仍是 32。连带 `.rail-search` 32 → 36（同一个视觉行）。

**④ 删宽松/紧凑按钮。** 删的是**入口不是能力**：`settings.density` 与 `body.compact` 那套规则
原样保留，入口只剩「设置 → 外观」。`ICON_PATHS` 里 `rowsLoose` / `rowsTight` 随之删除（留墓碑）。

**⑤ AI 键换图标 + 搬到搜索框右边。** 图标用 `<path>` 画「AI」两个字母，不用 `<text>`：
SVG 文字吃字体与字号，18px 下 Chrome 与 WKWebView 落点差半像素。
DOM 上新加一层 `.rail-search-row`（`.rail-search` + `#aiBtn`），页脚回到两键。

★ **判据要换一种量法。** 「住在哪儿」这套继续用（`#aiBtn` 在 `.rail-search-row` 里、
排在 `.rail-search` 之后），但**不能做几何比较**：网页端 `AI_SUPPORT` 为假时 `#aiBtn` 是
`hidden`，`getBoundingClientRect()` 全是 0，量左右关系只会量到一个点。所以补一条
`aiHiddenOnWeb` 把「网页端本来就该隐藏」这件事显式写下来。

★ **「页脚折行」的判据不能写死 34。** 按钮 32→36 后 `.foot-row` 被拉到 36（`.rail-foot`
是横排 flex，两行等高），那不是折行，但 `footRowH <= 34` 会红。改成跟**一颗按钮的高度**比
（`footRowH <= footBtnH`）：真折行时是两倍高，仍然抓得住。

验收（十四改）：

| 项 | 结果 |
|---|---|
| 单测 | **78/78**，0 fail |
| `RUN-ALL` | **OK**（21 组） |
| `topbar.js` | **23 条**（新增：AI 在搜索行且排在搜索框后、网页端仍隐藏、页脚只剩两键、按钮 36×36、折行改判据） |
| `chan-card.js` | **24 条**（改写：密度按钮计数 = 0 + `saveSettings` 仍能改卡高） |
| `rail-manage.js` | 38 条（外观键 32 → 36） |
| 视觉六指标 | `--deep` 九面 **❌ 0 条** |
| 焦点环 | `focus-ring --deep` 118 → **116**（删掉的正是行头那两颗密度按钮） |
| 设置面板 | App 内六页 `need` = 539 / 162 / 466 / 348 / **605** / 412，`bodyClient` **622** → 全部不滚 |
| 基线重采 | `face-style-rail` 446→434、`face-style-drawers`（面板高 495.5→680）、`drawers.json`（+4 id）、`responsive`（五档） |
| 真机 | `rail-head` 三颗 36×36（171/211/251，右缘 287）、页脚两键 36×36、`#aiBtn` 251,182 在 `rail-search-row` 里且 `hidden:false`、`.rail-search` 高 36、`.dbtn` 0、`setH 680px` |
| 配置文件 | 磁盘 `user-prefs.json` 实测 `v=2`，键 = `favs/history/settings/last/updatedAt/v`，`settings` 12 个键齐全 |

## P3k：提醒浮层 + 设置补回预约页 + 三档配色皮肤（2026-12-13，十五改）

用户的五条要求：「提醒那里太复杂了，其实只需要点击图标后，挨着图标打开一个右侧弹出框。
长宽恒定，适当长一点。在这里列出预约和录制清单就好。设置里面预约的配置清单怎么没了？
把频道列表角标『直播』换成『Live』。换成宣纸和石墨主题保存下来，支持切换。三档『默认』、
『石墨』、『宣纸』。」

五条里前三条是**同一件事的三面**：提醒面板太挤 → 拆；拆的时候配置也一起搬走了 → 补回来；
清单留在浮层里只做清单。

**① 提醒面板 → 贴着铃铛的浮层（400×600 恒定）。** 十改把两个抽屉并成一个 860 宽的居中面板，
顶上还有一条「预约 / 录制」分段。现在的形状是：`position:absolute` 相对仍是全屏的
`#notifyScrim`，尺寸 400×600，遮罩**透明**（只用来接「点外面关掉」，不压暗画面 —— 弹出框不是模态）。
★ 位置是 JS 算的：`placeNotifyPopup()` 读 `#notifyBtn` 的 `rect` 写内联 `left/top`。
理由很实际 —— 铃铛的 x 取决于可拖宽的 `--rail-w`（220–460 + 可收起），y 取决于侧栏头顶那一行
的排版；写死任何一个，在「收起侧栏」「拖宽侧栏」「窄窗口」三种状态里各错一个方向。
CSS 里那对 `calc(--rail-w + 10px)` / `top:168` 只是 JS 失效时的兜底。
顺序也不能反：**先定位再 `scrollIntoView`**，否则算出来的视口是错的。

**② 浮层里只留两份清单。** 分段条（`#notifyTabs` / `data-nseg` / `data-npane` / `.npane`）
整块删掉，预约与录制上下摞着一屏看完 —— 「不用先点一下才知道另一段有几条」。`data-nsec` 只留
一个用途：菜单/快捷键点名要看录制时滚到那一段（`block:'nearest'`，已在视野内则不动）。
连带的两个静默坑：两个域原来都写着 `if (pane === 'book')` / `if (pane === 'rec')` 才重画，
清单一同时可见这个条件就不成立了，**不删就是「打开面板清单不刷新」**。

**③ 设置补回「预约」页（七分类）。** 十改把「预约面板」整个并进浮层时，连「怎么添加一条预约」
也搬走了 —— 录制那边还留着三行配置，预约这边连入口都没有，看着就是「功能丢了」。
现在按 **配置 / 状态** 重新划线：
- **配置**进设置：预约页（添加表单 + 甘特时间线 + 一颗「打开提醒」）、录制页（三行设置 +
  立即录制 + 定时录制）；
- **状态**留浮层：待播预约、录制任务两份清单。
★ 15 个 id 一个都没改名（`#bookChannel` / `#bookDays` / `#bookTime` / `#bookAddBtn` /
`#bookEpg` / `#bookGantt` / `#recDurRange` / `#recDurLabel` / `#recDurGo` / `#ruleChannel` /
`#ruleDays` / `#ruleTime` / `#ruleDur` / `#ruleAddBtn` / `#ruleEpg`）—— 搬的是位置不是名字，
改名就是**静默死键**（被各自的 try/catch 吞掉，控制台干净、面板照开）。

★ **配置搬进设置后要自己补内衬。** 这批控件原来靠 `#notifyScrim .settings-section > *` 那层
16px 外边距兜着，进设置面板就贴到卡片边了 → 统一包一层 `.set-form`。

★ **一句指引不值一个 `.row`。** 「任务清单在提醒里」本来是独立一节（`section-label` + `row`
≈ 74px），把录制页顶到 639 > 622（`.settings-body` 在 680 面板里只剩这么高），非滚不可。
改成节内 `.set-note`（24px）后 548。**加内容前先算这一页还剩多少。**

**④ `直播` → `Live`。** 只改文本一个词。宽度几乎不变（12px 下 2 个汉字 ≈ 4 个拉丁字母），
所以贴转角的几何断言（`chan-card.js`）不用改。

**⑤ 配色皮肤：`data-skin` 与 `data-theme` 正交。**
```
data-theme = light | dark               ← 明暗（浅色 / 深色 / 跟随系统）
data-skin  = default | graphite | paper ← 配色（中性灰 / 冷灰 / 米黄纸感）
```
★ **不许合并成一档六个值**：合并后「跟随系统」无解（系统切深色时用哪个皮肤？）。
现在系统切深浅只改 `data-theme`，皮肤自己不动。
★ 一个皮肤两块 CSS（浅 + `[data-theme='dark']`），靠特异性收口：后者 (0,2,1) 压过前者 (0,1,1)，
也压过默认的 `html[data-theme='dark']`。**因此两块必须覆盖同一组 token** —— 深色块少写一个，
那个 token 就掉回浅色块的白值，在深色底上出现白卡，而且**只在「切了皮肤 + 用深色」时才出现**，
三条基线全抓不到。
★ 20 条对比度读数全过（口径：正文 ≥4.5 / `ink-2` on sidebar ≥6.4 / `ink-3` on surface-2 ≥4.6 /
on-brand on brand ≥4.5），算法与脚本口径写在 `theme.css` 皮肤块上方。改值必须重跑。

★ **静态依赖环是这一轮唯一的「看不见的错」。** 「打开提醒」那颗键第一版绑在 `62-book.js`
（它「认识」预约域），一调 `setSettingsOpen` 就形成
`62-book → 17-settings-ui → 31-sources-ui → 36-epg-ui → 62-book` 的四文件真环，
`layers.test.js` 立刻红。正解是让**长控件的那一层**绑事件：键在设置面板里，就绑在
`17-settings-ui`（它 → core 是下游方向，不成环）。

验收（十五改）：

| 项 | 结果 |
|---|---|
| 单测 | **78/78**，0 fail（`layers.test.js` 双向依赖 0 对、真环 0 个） |
| `RUN-ALL` | **OK** |
| `drawers-shape.js` | 重采：`settingsScrim` 230 → 291、`notifyScrim` 只剩 32（合计 422）；id 搬迁账对得上（丢 18 = 搬 15 + 删 3，多 17 = 接 15 + 新增 2） |
| `health.js` | `segTabs` 判据换成 `#notifyScrim [data-nsec] === 2` |
| `responsive` / `face-style` / `focus-ring` | 全部 0 处差异（浮层与设置页不在这些面的采样范围） |
| 设置七页高度（网页版，`bodyClient` 622） | 564 / 232 / 225 / 327 / 548 / 209 / 417 —— **全部不滚** |
| 浮层几何（网页版 1440×900） | 400×600，`left = 铃铛 right + 10`，`top` 与铃铛顶部对齐，body 内容 432/432 不滚 |
| 皮肤 | 三档切换后 `documentElement.dataset.skin` / `settings.skin` / `.seg.on` 三者同步；深色 + 宣纸读数 `#1A1917`（卡片与侧栏同值，说明深色块生效） |
| `pageerror` | 0 |

### 十六改：三档「切了没变化」的根因与判据（2026-12-13，同日）

十五改交付后用户第一句话：「我这边切换主题，怎么没有变化？」

链路是通的 —— `data-skin` 写对了、`settings.skin` 存下来了、`pageerror` 0、真机读五组 token
逐值正确。**问题是三档太像**：

| | 默认 | 石墨（旧） | ΔE |
|---|---|---|---|
| 页面底 | `#f5f5f7` | `#f6f6f7` | **0.6** |
| 侧栏底 | `#eeeff2` | `#f1f2f4` | **1.1** |
| 卡片内区块 | `#f0f0f3` | `#eff0f2` | **0.6** |
| 品牌色 | `#b8400a` | `#b8400a` | **0.0** |

ΔE < 3 就是肉眼不可辨。**整屏最大的四块颜色全在这个区间**，切换当然看不出来。

★ **所有既有闸门都抓不到这一类**：`face-style` 基线在**默认档**采样（皮肤块改动不影响任何一条）、
`drawers-shape` 只数节点、对比度审计只问「读不读得清」不问「两档像不像」。于是补了
`tools/test/skin-palette.test.js`：A 可读性 6 条 + **B 可辨识 2 条（三档两两 ΔE）** + C 结构 6 条。

★ **判据要挑该模式下的主导色块。** 深色 `sidebar` 从 `#12151b` 改到 `#15181d` 已经是
「明显不一样」的取值，ΔE 却只有 1.6 —— 暗部 L 值域只有 0–15，ΔE 被压扁。深色改用 `surface`。
浅色则相反：侧栏是独立一整条浅灰，`sidebar` 的 ΔE 比 `bg` 还敏感。

★ **ΔE 通过不等于看得出来。** 深色宣纸第一版 `#191408` 对默认的 ΔE 是 9.2（数值上「可辨」），
但整屏像素只有 6.6% 有可见变化 —— 暗部的色相变化人眼几乎读不出。抬到 `#221A0D` 后 99.5%。

改后取值（默认档一个值都没改）：

| 档 | 浅色 bg / sidebar / brand | 深色 bg / surface / brand |
|---|---|---|
| 默认 | `#f5f5f7` / `#eeeff2` / `#b8400a` | `#0e1014` / `#171b22` / `#ff7a54` |
| 石墨 | `#e4e9f1` / `#dde3ec` / `#a83a0f` | `#1a1d22` / `#242830` / `#ff8a5c` |
| 宣纸 | `#faf3e4` / `#f4ebda` / `#9a3412` | `#221a0d` / `#2b2114` / `#e8834a` |

验收（十六改）：

| 项 | 结果 |
|---|---|
| `skin-palette.test.js` | **14/14**（A 6 / B 2 / C 6） |
| 闸门自检（把旧值 `#F6F6F7` 塞回去） | B 组立刻红：`default↔graphite 的 --color-bg ΔE 0.6 < 4.5` |
| 单测总量 | 78 → **92**（新增 14 条），0 fail |
| `RUN-ALL` | **OK**（94 个可聚焦元素不变） |
| 整屏像素比对（1440×900，六组两两） | 平均通道差 8.3–14.2，**93% 以上像素变化 >12/255** |
| 基线 | **一条都没重采**（默认档未改，五面五档全部 0 差异） |
| 真机五组 token | `#e4e9f1/#dde3ec/#a83a0f`、`#faf3e4/#f4ebda/#9a3412`、`#1a1d22/#242830/#ff8a5c`、`#221a0d/#2b2114/#e8834a`、`#f5f5f7/#eeeff2/#b8400a` 逐值正确 |

### 十七改：AI 键的图形（2026-12-13，同日）

用户先要「20 个类似图标」挑，挑中 08 号「双星」后要「再升成 50 个版本」，最后「选 07，你换吧」。
落地只有一行：`web/js/00-core.js` 的 `ICON_PATHS.ai`（外加 `Sidebar.vue` 注释）。

**过程留档**：`docs/audit/ai-icon-candidates.html`（20 选，五组：字母 / 星芒 / 拟物 / 搜索×AI / 抽象）
与 `docs/audit/ai-icon-50.html` + `ai-icon-50.json`（50 变体，五组：位置比例 / 锐度 / 加容器 / 星群 /
辅助线；01 号是 08 原图原样，页面暴露 `window.__ICONS`）。两组都带真实侧栏预览（300px 宽）与
18/24/48px 三尺寸对照 —— **美丑我判断不了，所以交付「能点的选项」而不是一段描述**。

★ **三条几何约束里最容易漏的是半描边**：24 网格 + 1.8 描边 → 描边以路径为中线向内外各占 0.9。
07 号原稿把大星中心放在 `9.6`、半径 `8.9`，左尖落在 `x=0.7`，扣 0.9 得 `−0.2` ——
18px 下看着像被裁掉一角（尺寸断言抓不到，因为 bbox 仍在 viewBox 里，出界的是描边）。
中心右移到 `10.3`、小星同步到 `19.6,4.2` 才合规。**大星半径到此为止**：r 到 9.0 时左尖只剩 1.3。

★ **改图标节点数会打翻整面基线。** `face-style` 的差异按文档序编号（`#86:button.chan`），
3 条 path → 2 条让后面全体前移一位，`--face rail` 报 **350 处差异**。逐条核对后的结论是
**只剩第 0 个字段（序号 `#86` → `#85`）在变**，几何与样式逐字段相同 → 无布局/样式回归，
`--write` 重采正确（light 433 → 432、dark 434 → 433）。**别看见红就重采，也别把 350 处当回归去改布局。**

验收（十七改）：

| 项 | 结果 |
|---|---|
| 单测 | **92/92**，0 fail |
| `RUN-ALL` | **OK** |
| `face-style` | 全 18 步 **0 差异**（重采后） |
| App | 重建 67M，`diff -rq web <bundle>/Contents/Resources/web` **完全一致**，已启动 |
| 真机 `IPTV_EVAL` | `hasBtn:true hidden:false svgSize:["18","18","0 0 24 24"] stroke:"1.8" pathCount:2`、`firstD:"M10.3 3.7Q12.79 10.11 19.2 12.6"`、`btnRect:[251,182,36,36]`、`color:"rgb(82, 75, 62)"` |
| 文档 | `ui-contract.md` 新增 **§8 图标表**（此前没有这一节，是空洞）+ `validation-map.md` §2.6k 纪律 3 + `.changes/ui-ai-button-icon.md` |

### 十八改：应用自更新的进度显示（2026-12-13，同日）

用户原话：「补上应用更新的进度显示。」查下去发现两件事，第二件比第一件严重：

1. **没有进度可言**。`AppUpdate.install` 用 `URLSession.shared.data(for:)` 一次性下载，
   中间零回调 —— 60–100 MB 的包在慢网下几分钟，界面上除了「更新中，即将重启…」写不出第二个字。
2. **那句唯一的文案，用户根本看不见**。它写在 `#checkupd` 上，而 `#checkupd` 在
   `index.html` 的 `<div hidden>` 里（真实按钮是设置 → 关于的 `#setCheckUpdate`，
   `17-settings-ui.js` 只是把点击转发过去）。所以整套「检查更新」的用户可见反馈**等于零**。

★ **这是"写了但没人看得见"的一类缺陷**，既有的闸门全抓不到：`health.js` 只查元素在不在，
`face-style` 的基线在空闲态采样（那时文案就是空闲文案），`buttons.js` 只管可点性。

改法分三段：

| 段 | 改了什么 |
|---|---|
| 原生下载 | `data(for:)` → `downloadTask` + `URLSessionDownloadDelegate`：`didWriteData` 给 `(已下, 总量)`，边下边写盘（顺带把"整包进内存"也修了） |
| 原生桥 | 新增 `updateProgress` / `updateFailed` 注入（`AppDelegate` 推 `window.__upd` / `window.__updErr`），**节流在主线程做**：百分点变了或 ≥250ms |
| 网页 | `18-app-update.js` 里 `window.__upd` → ① `#updStrip` 顶栏下沿 2px 条 ② `#setCheckUpdate` 文案 ③ `#aboutVersionDetail` 的「已下 / 总量 · 速度」；失败还原 + toast |

**几个刻意的取舍**：

- **进度条不进 `.topbar`**：`topbar.js` 断言顶栏只有一个子节点，原生 `DragStripView` 按顶栏矩形
  算命中区。做成 `position:fixed; top:52px` 的独立节点 → 零布局影响、零基线重采（实测六面 + 顶栏
  快照全部 0 差异）。
- **不给解压造进度**：`unzip` 是黑盒进程，条按「下载已完成」填满 + 文字说「正在解压…」。
- **总量未知（chunked，`total<0`）就不许装出百分比**：按钮只写「下载中…」、条留空、速度也不显示。
  第一版把上一轮的速度挂在「3.0 MB」后面（`3.0 MB · 26.0 MB/s`），闸门当场抓住 —— 那是**谎报**。
- **失败必须复位成"进来之前"的文案**：可能是「检查更新」，也可能是「升级到 v1.9.6」，
  写死任一个都会说谎。原生侧老的 `try?` 吞掉错误，表现是按钮永远停在「更新中」。

验收（十八改）：

| 项 | 结果 |
|---|---|
| 单测 | `TEST_EXIT=0`（含 `tokens.lint` / `icons.lint`） |
| `run-all` | 六面 `face-style` / `topbar` / `topbar-style` / `contrast --deep` / `drawers-shape` / `sidebar` / `responsive` **全 OK**，**基线一条都没重采** |
| 新闸门 | `tools/smoke/app-update.js` **18 条 OK** |
| 闸门自证 | 把 `setUpdateText()` 的 id 列表改回 `['checkupd']` → **4 条红**（可见按钮文案 / 禁用态 / 两条阶段文案） |
| 构建 | App 重建 67M，Swift 编译含新 `ProgressDownloader` 通过 |
| 真机 | `IPTV_EVAL` 在 WKWebView 内调 `window.__upd('download', 44000000, 104000000)` 后读到的条与文案见 validation-map §2.6t |

## P3 记录（画面 + 控制条 + 信息条，2026-12-09）

做了什么：`#screen` 的 8 个子节点（video / watchFloat / watchShareVideo / watchShareTag /
playState / overlay / screenChip / playbar）搬进 `Screen.vue`，`.nowbar` 的三段（当前台名 /
源切换 / 右侧 6 个控件）搬进 `NowBar.vue`，一个产物 `b-stage.js` 同时挂两个点。

**这一版组件刻意做成「全静态」**：不引 ref、不绑响应式数据，Vue 挂载一次后永不 patch。
不是省事，而是这片被旧代码命令式写得太深：`#now` 26 处、`#video` 27 处、`#pause` 17 处，
`setOverlay()` 和 `renderSrcSwitch()` 还会 `innerHTML=''` 重造内部，`50-bindings.js` 甚至往
`#screen` 里 `appendChild` 一个 OSD。模板里一旦出现响应式数据，任何一次 re-render 都会把这些
写入抹掉，症状是「文案闪回初始值 / OSD 消失 / 按钮状态错乱」——最难查的一类回归。

★ **最要命的一条：`#screen` 不能被重建**。mpv 层的位置由它决定——`10-mpv-pip.js` 的
`startMpvRectWatch()` 把 `ResizeObserver` 绑在 `#screen` 上，节点一换，观察器就盯着一个已脱离
文档的旧对象，画面从此不跟窗口（现网表现就是半截 / 错位）。静态组件天然满足「挂载一次、节点不变」。

验收（`tools/smoke/stage.js`，24 条，全绿）：

| 项 | 结果 |
|---|---|
| 画面区 8 个子节点 | 顺序与 A 版一致（video → … → playbar） |
| `#screen` 节点身份 | 启动前后**同一节点**（mpv 观察器绑定的就是它） |
| 首屏浮层 | ico / title / sub 三块齐全（空状态不再依赖静态标记） |
| 控制条 | 8 个 id 各 1；`#pause` 初始 disabled；`#vol` 0–100；`#hqLabel` 由旧代码接管 |
| 信息条 | 6 个控件各 1；`aiBtn`/`openVlc`/`openInfuse`/`player` 初始 hidden |
| 事件穿透 | 点全屏 → `body.fs-mode`；音量滑条可交互；`setPauseUI(true/false)` 双向可写 |
| 旧代码写入不被抹 | `#now` / `#srcSwitch` 内部 / `#volico` 图标写完后，跑一遍全部重算入口仍存活 |
| pageerror | 0 |

真机（App 9.9.9，`diff -r web` 与包内资源一致）：

| 项 | 结果 |
|---|---|
| 起播后画面在动 | 画面区变化占比 **0.79**（上下半 0.76 / 0.82，说明 mpv 层完整覆盖 `#screen`） |
| 未起播基线 | 0.0000（同一区域、同一指标） |
| mpv 没溢出 | 顶栏条带 / 侧栏条带 / 信息条条带变化均为 **0.0000** |
| PiP 进/出（`IPTV_PIP_AT=8`） | 进画中画时主窗 **0.0000**（画面已搬走）；返回后 **0.81**，上下半 0.83 / 0.80 —— **不半截** |
| 返回后 mpv 落点（原生日志） | `[rect] view.frame=(264,59) 1446x900 host=1710x1012` —— 正好是 `#screen` 的几何位置，rect 上报链路无偏移 |
| 返回后界面 | 侧栏 / 信息条 / 控件文字齐全，无错误浮层 |
| 旧模块写 Vue 节点 | 自检 `recBound=true aiBound=true stageHidden=false aiBtnHidden=false`：`60-rec` / `70-epg-ai` 能正常操作 Vue 渲染的 `#stageTop` 与 `#aiBtn` |

### 踩坑：两个指标都会骗人

1. **「非黑像素占比」区分不出在播没播**：App 的空状态浮层本身就是浅色，没起播也是 0.99+。
   真正能分辨的是**画面在动**——间隔 1.2s 两张截图做差分。PiP 半截的指纹也很明确：只有一半在变。
   工具见 `tools/smoke/measure_screen.py`（`ratio` / `diff --rows 2`）。
2. **首屏耗时的 120ms 基线是单次采样**，不是分布。P3 第一次量到 151ms 像是劣化 26%，
   把 P2 的 `web/` 用 `git worktree` 单独拉出来跑 5 次，实测 140/122/128/131/134（中位 131），
   P3 是 129/145/136/121/141（中位 136）——真实差异 **+3.8%**，在噪声内。
   以后这类闸门统一按「同机 median-of-5 对比」，不要拿一次的数当基线。

## P4 记录（六个抽屉，2026-12-09）

做了什么：`web/index.html` 里 440 行抽屉标记（六个 `div.settings-scrim`，含 115 个内部 id）
搬进 `web-next/src/components/drawers/*.vue` 六个组件，一个产物 `b-drawers.js` 挂六个点。

**外壳刻意留给 HTML**：`index.html` 保留
`<div class="settings-scrim" id="settingsScrim" hidden></div>`，组件只渲染它的**子节点**。
理由是外壳上的 `hidden` 就是开关状态本身——`closeDrawer(id)` 干的事就是 `el.hidden = true`，
`openDrawer` 那头散在各模块（`setSettingsOpen` / `openRecDrawer` / `openBookDrawer` /
`openAiDrawer` / `openEpgGrid` / `openWatchDrawer`）。外壳节点连同 id/class/hidden 都由 HTML 持有，
`hidden` 翻转作用的对象与迁移前是**同一个节点**，连 `drawerClosed` 事件的粒度都不用变。

模板是**脚本从 index.html 原样抽出来的**（不是手抄）。439 行手抄必错一个 id 或一个 class，
而这类错误的表现是「面板能开但某项设置点了没反应」——冒烟里最难发现的一类。

验收：

| 项 | 结果 |
|---|---|
| 结构逐节点对比（基线 `tools/test/fixtures/drawers.json`） | **372 个元素全等，0 处差异**（tag / id / class / hidden 初值 / 直接文本） |
| 抽屉内 id | 115 个，无重复 |
| 几何逐元素对比（P3 版 worktree vs P4 同机） | **2010 个元素位形 0 处差异**（rect ≤1px 容差；字号/前景/背景/display/position 逐字相等） |
| 打开函数 | 六个各用自己的入口，`before.hidden === true` → 打开 → `closeDrawer` 关闭，全绿 |
| `DRAWER_IDS` | 仍是那六个，仍只在 `00-core.js` 单点维护 |
| 内容真渲染 | 打开后旧代码填上了：`#srcList` 1 项 / `#ruleChannel` 63 项 / `#bookChannel` 63 项 / `#aiQuick` 3 项 / `#egScroll` 1 项 / `#watchLobby` 8 项 |
| 旧代码写 Vue 节点 | 点 `#setTheme` 的「深色」→ `.on` 从浅色挪到深色，`settings.theme === 'dark'` |
| Escape / 点遮罩 | Esc 关最上层；点设置遮罩空白处关闭（历史 bug 回归） |
| pageerror | 0 |
| 单测 | **69/69**（新增「抽屉只有一处标记源」，从组件源码反向扫 id，不硬编码那 115 个） |
| 首屏（同机 median-of-6 交错采样） | P3 232ms vs P4 241ms，**+3.7%**，与 P2→P3 的 +3.8% 同量级 |
| 体积账 | `index.html` 33027 → 8414 字节（−74.5%，gzip 9721 → 3450）；新增 `b-drawers.js` gzip 6771 → **总量净增约 500 字节 / 5%** |
| App 重建 | `APP_VERSION=9.9.9 ./mac-app/build.sh`，`diff -r web` 与包内资源一致，版本 9.9.9 |

真机（App 9.9.9，六抽屉逐个真点）：

| 抽屉 | 打开 | 关闭 | 备注 |
|---|---|---|---|
| 设置 | ⌘, ✅ | 点遮罩空白处 ✅ | **Esc 关不掉（见下方「既有问题」）** |
| 录制任务 | ⇧⌘T ✅ | Esc ✅ | 内容「立即录制」开了就在、关了就没 |
| 预约节目 | ⇧⌘B ✅ | Esc ✅ | 同上（「添加预约」） |
| 节目指南 | ⇧⌘G ✅ | Esc ✅ | 同上（「缩放」） |
| AI 节目管家 | 点控制条 ✅ | Esc ✅ | 标题 + 引导语 + 三个快捷问句全部渲染出来 |
| 一起看 | ⛔ 按设计拒绝 | — | 本机未配 watchApi，`openWatchDrawer` toast「未配置「一起看服务地址」—请到 设置>服务端点 填写」；浏览器内注入端点后已验证可开 |

### 踩坑：三个假红，一个真发现

1. **`openDrawer` 根本不存在**。我按记忆写了 `openDrawer(id)`，冒烟直接 `ReferenceError`。
   `00-core.js` 只有 `closeDrawer` 是通用的（配 `DRAWER_IDS` / `anyDrawerOpen` / `closeTopDrawer` /
   `hideAllDrawers`），打开一律各模块自己来。**测试走真实入口才有意义**——绕过它直接翻 `hidden`
   就等于没验「旧模块能不能操作 Vue 渲染的抽屉」。
2. **`setSettingsOpen()` 不传参会静默不动**：它有幂等闸 `if (sc.hidden === !open) return`，
   `open` 是 `undefined` 时 `!open === true`，恰好等于「已关」状态 → 直接 return。
   看着就是「点了没反应」。
3. **拿标题当 OCR 判据会被 tooltip 骗**：鼠标悬停在顶栏按钮上，WKWebView 会弹原生 tooltip，
   OCR 把人话文字也读进去 → 「Esc 之后标题还在」全是假红。换成**抽屉内容独有文字**
   （频道列表密度 / 立即录制 / 添加预约 / 缩放 / 今晚看点）后，rec/book/epggrid/ai 四条立刻转绿。
4. **`closeTopDrawer()` 一次只关一个**（`DRAWER_IDS` 里第一个开着的）。测试脚本上一轮留下的
   未关抽屉会让下一轮的 Esc 去关「别人」，症状是「这轮怎么关不掉」。测试开头必须连按 Esc 清场。
5. **几何对比要放 1px 容差**：节目指南的时间轴按「现在」滚动，跨两次测量 x 差 1px，
   2010 个元素里能刷出上千条 DIFF。位置给 ≤1px 容差、样式字段逐字相等，才是对的判据。

### 既有问题（不是 P4 引入，但该知道）

- **设置面板在 App 里 Esc 关不掉**：`⌘,` 打开后按 Esc 无效，点遮罩可以。同一份代码在浏览器里
  Esc 正常。把 P3 的旧包从废纸篓拉回来同条件复测，表现**完全一致** —— 是 WKWebView 壳层的既有差异，
  与本次迁移无关。要修的话单独开一条。
- **⇧⌘A / ⇧⌘W 到不了 App**：`main.swift` 的 `cmdShortcut` 表里这两条映射到 `ai` / `watch`，
  但真机按下去日志里连 `快捷键拦截: ai` 都没有（T / B / G 都有）。CGEvent 与人工按键是两条路，
  这里先记为疑点，建议单独排查（可能是系统级或第三方工具的快捷键冲突）。

## P5a 记录（主题层 + 顶栏，2026-12-10）

先说清 P5 到底要做什么。按原计划它是「失眠收口」：删死代码、产物进 `web/`、下线 A。
动手前先盘了一遍数据，**结论是「删死代码几乎没东西可删」**：

- `web/js` 293 个顶层函数，零引用的只有 1 个（`80-watch.js` 的 `watchStartShare`）
- `styles.css` 273 个 class 里 118 个「孤儿」基本都是 JS 字符串生成的（`src-item` / `rec-item` /
  `eg-block` 在 `35-source-panel-ui.js` / `60-rec.js` / `85-epggrid.js` 的 innerHTML 里），属假阳性

所以 P5 的真身是**视觉接管**：把 A 版的「手写 CSS 词汇」换成 B 版的「token 词汇」，
一面一面来。P5a 是顶栏。

### 为什么是 token 化 + 等价搬迁，不是直接换 Tailwind 类

对纯静态组件改 markup，我看不见的回归会很多（一个 class 少写、一个 flex 顺序变了）。
而「先证明零变化、再换皮」有硬证据：每个元素的计算样式逐字相等。
顺序也重要——**等价搬迁和换皮不能在同一步做**，否则差异分不清是搬错了还是设计改了。

### 关键决定

| 决定 | 理由 |
|---|---|
| 主题是**一份 CSS 产物**（`web/vendor/b-theme.css`），不是 runtime 注入 | `web/` 必须零构建可双击打开，主题只能是「构建期定稿、运行期只读」 |
| 不引 Tailwind preflight，只要 `utilities` + `@theme` | `styles.css` 已有自家 reset，两份 reset 互覆盖的症状是「某个面突然塌了」 |
| 产物名钉死 `b-theme.css`（`assetFileNames`） | 默认带内容 hash，`index.html` 的 `<link>` 就得跟着改 |
| `b-theme.css` 排在 `styles.css` **之前** | 两者都是无层样式，后者覆盖前者；窄屏那条 `.top-search-wrap` 媒体查询还在 `styles.css` 里 |
| 顶栏只搬**外观**，`.topbar` / `.brand` / `.stage-top` 留在 `styles.css` | 那几条是布局 + 窗口拖拽（`-webkit-app-region`）/ 52px 高 / 84px 红绿灯避让，和主题无关 |

### 验收

```
$ node tools/smoke/topbar-style.js
OK   light：29 个元素 → 0 处差异
OK   dark：29 个元素 → 0 处差异
```

基线是用 `af73bb9`（改造前）跑的 worktree 采的，所以这句话的含义是「P5a 前后零变化」。

| 项 | 结果 |
|---|---|
| 顶栏元素位形（浅色 + 深色） | 29 × 2 = 58，差异 **0 处** |
| 主题 token 与 A 版逐值相同 | 浅色 25 条 / 深色 14 条，全等 |
| `theme-wiring.test.js` | 6 例全绿（顺序 / 浅色 / 深色 / 退场 / 产物新鲜 / 无 preflight） |
| 真机 WKWebView 复核（`topbar-style-app.js`） | 样式表顺序 `b-theme.css,styles.css`；token 解析 `#fff/#1d1d1f` 与 `#171b22/#e9ecf0`；与 Chrome 基线同值 **452 项，差异 0** |
| `b-theme.css` 体积 | 17.09KB / gzip 3.65KB（含 Tailwind utilities，后续面加类不再另起文件） |

### 踩坑

1. **Vite 8 不许 CSS-only 入口配 `build.cssCodeSplit: false`**：报 `When "build.cssCodeSplit: false"
   is set, "rolldownOptions.input" should not include CSS files`。改成 `true` 即可（入口本身就是一个 css，
   不存在拆分问题）。
2. **品牌名被 token 名字坑了**：A 版 `.brand-name` 是字面 `font-size: 14px`，我按名字近义选了
   `--text-brand`（17px）。比对立刻报 18 处差异（`brand` 宽 86.56 → 98.69）。
   `--fs-brand` 是**设置面板标题**用的 17px，不是品牌名的。改回 `--text-body` 后归零。
   → **token 名字像不等于语义相同**，这类错误只有逐元素比对能抓。
3. **Tailwind v4 会摇掉没人引用的 `@theme` token**：`--text-now` / `--text-brand` / `--color-brand-from`
   在产物里根本不存在（当前没有规则用它们）。这是对的，不是构建失败——但「产物新鲜」那条断言
   因此只能验「被 `var()` 引用过的 token 必须一致」，不能验「所有 token 都在」。
4. **压缩器把颜色写法定型成别的样子**：`#ffffff` → `#fff`、`rgba(255,255,255,0.09)` → `#ffffff17`。
   比对前必须归一成 `#rrggbb(aa)`，否则会把压缩器的自由当成回归。
5. **`decls()` 解析压缩产物要补一个分号**：CSS 压缩后最后一条声明没有 `;`，正则 `[^;]+;` 会把它整条丢掉
   （`--shadow-card` 就因此假红过一次）。
6. **`html[data-theme='dark']` 被压成 `[data-theme=dark]`**：特异性从 0,1,1 降到 0,1,0。
   现在没影响（`b-theme.css` 在前，A 版那份特异性更高、同值时谁赢都一样），
   但 **P5c 删掉 A 版那份时**要记得这里是 0,1,0——只作用于 `<html>` 上的 `data-theme` 仍然是对的。
7. **切完主题立刻读计算样式，读到的是过渡起点**：`.screen-btn` 有 `transition: all 120ms`，
   在同一个 tick 里 `dataset.theme = 'dark'` 再 `getComputedStyle`，三个按钮报的还是白色背景，
   差点被当成「深色主题下按钮没换色」。真机工具里等了 320ms 才读数。
8. **`getComputedStyle` 返回的是活对象**：先把 `--color-surface` 的字符串取出来再改回主题，
   否则读到的是改回之后的值（第一次真机脚本就这么错的，深色报成 `#fff`）。

### 新增闸门

| 文件 | 作用 | 接入 |
|---|---|---|
| `tools/test/theme-wiring.test.js` | 两套词汇表逐值相同 + 引用顺序 + 产物新鲜 + 无 preflight | `tools/test/run.sh` 的 `*.test.js` 通配，自动纳入 |
| `tools/smoke/topbar-style.js` | 顶栏计算样式快照（`--write` 采基线 / `--against` 跨版本比） | `tools/smoke/run-all.sh` |
| `tools/smoke/topbar-style-app.js` | 真机 WKWebView 复核：借 `IPTV_BRIDGE_TEST`+`IPTV_EVAL` 在 App 内取同批计算样式 | 手工跑（要已构建的 App，且会占用一次 App 启动） |
| `tools/smoke/topbar-props.js` | 比对口径单点维护（`STRICT` 25 条严格 / `LOOSE` 5 条 ±1px） | 上面两个工具 require |

`mac-app/build.sh` 另加了 vendor 清单比对：`<link href="./vendor/b-theme.css">` 404 **不报错**，
页面只是少了 token 与顶栏外观——顶栏还在（布局在 `styles.css`），颜色字号退回默认，
看起来像「主题设置没生效」。这类漏打包只能靠清单比出来。

## P5b 记录（侧栏 + 控制条/信息条 + 六个抽屉，2026-12-10）

P5a 把「顶栏」这一面试通了，P5b 是把同一套做法铺到剩下三面，一次性搬完：
**侧栏 57 条 + 控制条/信息条 43 条 + 六个抽屉 242 条 + 增量补漏 18 条 = 360 条规则**，
`web/styles.css` 从 1954 行瘦到 793 行，留下的只有布局（`.topbar`/`.stage`）、reset、
画面契约（`.screen`/`.overlay`）、壳层（`.scrim`/`.toast`/`#authGate`/`#chanOsd`）、
画面下方那块 `#epg` 面板（`.epg-tl`/`.tl-*`）和一起看浮层（`#watchBar`/`#watchFloat`/`#watchFilm`）。

### 判据：计算样式逐元素快照，不是结构快照

`drawers-shape.js` 比的是结构（节点 / id / class / 文本）。搬样式时标记一个不动，
结构快照**看不见任何风险**——风险全在「值搬错了」「某条规则被别的规则盖住了」，
只有逐元素比 `getComputedStyle` 能兜住。所以把 `topbar-style.js` 通用化成
`tools/smoke/face-style.js`，一面一 fixture、一面多步骤（六个抽屉要一个个打开）。

| 面 | 元素数（每主题） | 步骤 |
|---|---|---|
| `rail` | 274 | 侧栏一次采完（分类行 / 频道卡片 / 页脚计数） |
| `now` | 25 + 27 | `#nowbar` 与 `.playbar` 分开采（两者共用 `.ctl`/`.volwrap` 一族） |
| `drawers` | 182 / 127 / 91 / 28 / 1514 / 55 | settings / rec / book / ai / epggrid / watch |

### 必须冻结墙上时间

节目指南的时间轴按「现在」排布，正在播的进度条按当前时刻算宽度。两次测量只要隔几分钟，
位置就差几像素——第一版没冻时钟，2010 个元素刷出上千条假红。

```js
await page.clock.setFixedTime(new Date('2026-12-10T01:30:00+08:00'));
```

**不能用 `page.clock.install()`**：那会把 `setTimeout` 一起冻住，App 的渲染轮询不跑，闸门直接空转。

### 验收

```
$ node tools/smoke/face-style.js --face rail      → 274 × 2 元素，0 处差异
$ node tools/smoke/face-style.js --face now       → (25 + 27) × 2，0 处差异
$ node tools/smoke/face-style.js --face drawers   → 1997 × 2，0 处差异
```

fixture 全部由 `git worktree add /tmp/kt-p5b 3aabd7a` 跑 `--write` 采（真正改造前的代码），
所以「0 处差异」的含义是 **P5b 前后零变化**，不是「自己和自己比」。

另做了一次 **P5c 预演**：临时把 A 版 `styles.css` 里的 `--surface-2` / `--accent-weak` / `--warn`
三行注释掉（模拟 P5c 删旧 token），三面重跑仍 **0 处差异**——证明这几面已经完全不靠 A 版兜底。

| 项 | 结果 |
|---|---|
| 三面元素位形（浅色 + 深色） | 2323 × 2 = 4646，差异 **0 处** |
| `b-theme.css` 体积 | 17.09KB → **51.65KB / gzip 9.83KB**（utilities 还是那一份，增量全在搬迁的规则上） |
| `styles.css` | 1954 → **793 行**（-59%） |
| `theme-wiring.test.js` | **8 例**全绿（新增「不借旧名」；退场断言从顶栏扩到三面根类） |
| `b-visual.lint.js` | 裸 hex **0**（之前 7） |

### 踩坑

1. **搬完没重建产物 → 2998 处差异**。`web/vendor/b-theme.css` 还是旧的，症状是
   `catTitle.height 34.5 → 21`、分类行位置全乱。改完 `theme.css` **必须** `npm run build:theme`。
   这也说明「产物新鲜」那条断言为什么必须存在——它是唯一能拦住「改了源码忘了构建」的东西。
2. **`--danger: var(--danger)` 是 A 版的自引用 bug**（CSS 变量环 → 无效值）。直接给 B 版浅色
   补一个真值会改变浅色下的实心红（`.src-del.armed` / `.eg-ic[data-act=rec]`）。
   → B 版浅色**也不定义** `--color-danger`，只在深色给值，并加断言钉住这个语义；修真值留给 P5c。
3. **`b-visual.lint.js` 报 7 处裸 hex，抓到一类真隐患**（见下条）。
4. **`var(--accent, #4084ff)` 这种「旧名 + 写死 fallback」是最阴的一类**：B 版页面同时加载
   `styles.css` 和 `b-theme.css`，A 版的 `:root` 还在，`--accent` 有值 → fallback 不生效 →
   **视觉完全正确、计算样式闸门也是绿的**。等 P5c 删掉 A 版 `:root`，同一行会静悄悄回落到
   那个写死的蓝 `#4084ff`，症状是「一起看抽屉建房后，邀请码从橙变蓝」，而且只有点进那个
   路由才看得见。P5b 搬抽屉时正是这么留了 14 处（`--surface-2` ×6 / `--accent-weak` ×4 /
   `--accent` ×4 / `--warn` ×1）。→ 全部换成 `--color-*` 新名，**并把「theme.css 不许引用
   A 版 token 名」写成断言**：这条靠人记不住，靠计算样式也抓不到。
5. **跨面共用的词汇会被分类脚本整块跳过**：`.epg-day-label` 长在画面下方那块 `#epg` 面板里
   （不属三面），但 EPG 网格抽屉的 `#egDayLabel` 复用了同一个 class。按「面成员表」分类时它
   整个被归为 skip，抽屉的日期胶囊就一直靠 A 版供样式。**P5c 预演时才暴露**（深色下背景从
   `rgba(255,122,84,.15)` 掉成 `rgba(64,132,255,.08)`）。→ 单条迁进主题层，A 版留注释说明去向。
   判据：**一个 class 只要有一个使用者属于已接管的面，它就必须归主题层**。
6. **通用件判定过宽会漏搬**：第一版 `GLOBAL.has(cls)` 用「任一 class 命中」，导致
   `.rec-quick .btn` 这类被本面根类圈住的规则被当成通用件跳过（漏了 17 条）。改成只看**首个** class。
7. **`box-sizing` preflight 断言误报**：`.rec-rule-add > *` 是 A 版本来就在的组件规则，不是
   preflight。判据改成「selector 全是通配符/伪元素」才算 reset。
8. **`norm()` 把 `0.10` 与 `0.1` 判成不同值**（`--player-shadow` 假红）→ 用 `Number()` 归一每个小数。

### 搬迁脚本（不入库）

分类与搬迁是两个一次性的 `/tmp` 脚本，套路记下来给 P5c 复用：

1. `classify.js`：读 `styles.css` 的顶层规则，按「面成员 class/id 表 + `GLOBAL` 通用件 + `ALLOW_CTX`」
   分到 `rail`/`now`/`drawers`/`skip`/`unknown`，输出行号区间到 `plan.json`。
2. `migrate.js`：按区间整段搬（保序、保缩进），顺手把 `var(--old)` 换成 `var(--color-*)`，
   遇到没登记的 token 直接抛错——**宁可中断，不许猜**。

★ 每次搬之前**重跑 `classify.js`**：`plan.json` 里的行号一旦过期，`migrate.js` 会拿错段落
（报「行号对不上」就是它在自保）。

### 新增闸门

| 文件 | 作用 | 接入 |
|---|---|---|
| `tools/smoke/face-style.js` | 通用逐面计算样式快照（`--face rail\|now\|drawers`，`--write` 采基线 / `--against` 跨版本比） | `tools/smoke/run-all.sh` |
| `tools/test/fixtures/face-style-{rail,now,drawers}.json` | 三面基线（180KB / 274 元素等） | 上面那个工具读 |

`topbar-props.js` 现在是**四份快照共用**的比对口径（`STRICT` 25 条严格 + `LOOSE` 5 条 ±1px），
加属性只改这一处。

## P5c 记录（A 版退场，2026-12-10）

P5a/P5b 把「外观」搬进主题层、把「色板」留在 A 版 `:root` 当兜底。P5c 干两件事：
**把剩下的外观全搬走**，然后**把兜底拆了**——A 版 `:root` 那 95 行 token 定义整段删除，
`web/styles.css` 从 793 行降到 **263 行**。

### 搬什么、留什么

147 条顶层规则里 **104 条搬走 / 42 条留下 / 2 条删除**（token 两段）。判定标准只有一条：
**这条规则管的是「长什么样」，还是「在哪、多大、什么时候显示」**。

| 留下（A 版） | 为什么 |
|---|---|
| `*` / `html,body` / `body` | reset，`styles.css` 是唯一 reset 来源（主题层不引 preflight） |
| `.topbar` / `.brand` / `.layout` / `.stage` / `.screen` | 窗口拖拽区、52px 高、红绿灯避让、**mpv 观察器的绑定点** |
| `html.native` 三条 | 原生壳的层级翻转与 `100vmax` 铺底 |
| 全部 `@media` + `body.touch` + safe-area + `body.fs-mode` | 响应式与「什么情况下显示」 |
| `[hidden] { display:none !important }` | 兜底，author 的 `display:grid` 会压过 UA 样式 |
| `.stage-top` | 顶栏工具区布局 + `-webkit-app-region: no-drag` |

其余 13 节（按钮 / 画面浮层 / 访问门 / toast / 节目单面板 / 一起看浮层 / 数字键 OSD）
连注释一起整块搬进 `theme.css`，**保序**——`.epg-tl .eg-block` 这类覆盖规则必须排在
`.eg-block` 基础规则之后。

### 38 个 token 全局改名，未登记就报错

`var(--bg)` → `var(--color-bg)`、`var(--tx2)` → `var(--color-ink-3)`、`var(--fs-brand)` →
`var(--text-brand)`…… 一共 38 个。改名脚本按**名字长度降序**替换（否则 `--line` 会吃掉
`--line-strong`），并且**遇到未登记的 `var(--x)` 直接退出**——宁可中断，不许猜。
这次跑出来「未登记：无」，说明 A 版词汇表已经被摸全了。

### 修 `--danger` 自引用（P5 唯一一处有意改视觉）

A 版 `:root` 里写着 `--danger: var(--danger)`——CSS 变量环，等于**无效值**。
后果不是报错，而是浅色下所有 `var(--danger)` **静默失效**：

| 位置 | 之前（浅色） | 现在 |
|---|---|---|
| 控制条顶缘的直播红线 | 不显示（`border-top: 2px solid` 无效） | 红色 2px，条高 76 → 78 |
| 节目单「正在播」格子文字 | 继承正文黑 | `#d93025` |
| 进度条 / 录制角标 / 删除确认 | 透明或继承 | `#d93025` |
| 访问门报错文字、通话条「离开」 | 灰/黑 | `#d93025` |

选 `#d93025`：白底上作文字 4.83:1、作底配白字 4.83:1，都过 AA；深色沿用原来的 `#ff5c5c`。
深色侧本来就是对的（那里有真值），所以深色面 **0 处差异**，只有浅色面报变化——
这也顺便验证了「差异确实只来自 danger 这一个变量」。

### 补两个面：stage + chrome

P5b 的四个面（rail / now / drawers / 顶栏）覆盖不到 P5c 搬的东西，所以新增：

| 面 | 元素数 | 覆盖 |
|---|---|---|
| `stage` | 42 | `.overlay` / `.ov-*` / `.play-state` / `.screen-chip` / `.watch-share-tag` / `#watchShareVideo` |
| `chrome` | auth 8 / watchbar 12 / **epg 28** / toast 1 | 访问门 / 通话条 / 节目单面板 / toast |

**节目单面板那 28 个元素是注入出来的**：面板内容由 `36-epg-ui.js` 按真实 EPG 数据生成，
冒烟环境没有 EPG → 默认是空壳（只采到 1 个元素，等于 P5c 搬的那 40 条 `.tl-*` 规则
一条都没被验证）。所以 step 里注入一段**同构标记**，两个版本注入同一段 HTML，
比的仍然是「同一批选择器的计算样式」。不这么做就是自欺。

### 验收

```
$ node tools/smoke/face-style.js --face stage  --against http://127.0.0.1:39119   # P5c 前的 worktree
$ node tools/smoke/face-style.js --face chrome --against http://127.0.0.1:39119
```

| 项 | 结果 |
|---|---|
| 搬迁本身的零变化（`--against a80d571`） | 四面（顶栏 / rail / now / stage / chrome）**0 处差异** |
| 修 danger 后的差异分布 | 全部落在 danger 使用点（stage 6 / auth 4 / watchbar 4 / epg 227 / playbar 5 / settings 4），深色面全 0 |
| 五面快照（新基线） | rail 274 / now 25+27 / drawers 1997 / stage 42 / chrome 49，浅色 + 深色共 **4 828 位形，0 处差异** |
| 冒烟全量 | **158 条 OK**（148 → 158，新增两面的 10 条） |
| 单测 | **78 例**（theme-wiring 8 → 9） |
| 真机 WKWebView | 顶栏 452 项 0 差异；**24 个颜色 token 逐值正确**；浅色/深色 danger `#d93025 / #ff5c5c` |
| `b-theme.css` | 51.65KB → **63.9KB / gzip 11.86KB**；`styles.css` 793 → **263 行** |

### 闸门也跟着改了两处

1. **`tokens.lint.js` 从扫一个文件改成扫两个**（`web/styles.css` + `web-next/src/theme/theme.css`）。
   外观搬到新家以后只看 `styles.css`，等于新家没人管：字号六档、圆角三档、动效 180ms
   这些 ratchet 全都会漏。token 定义取两边并集。
2. **`theme-wiring.test.js` 重写**：A 版 `:root` 没了，「逐值对照」失去对照物，
   于是把 `PAIRS` 从「对照表」改成**黑名单**（theme.css 里出现旧名就红），
   并新增三条：浅色词表齐全、深色块只许换颜色、`styles.css` 不许再定义 token + 行数上限 300。

### `App.vue` 这条待办的处置

阶段表原写「`App.vue` 的目标视觉逐面接真实状态」。核对后**不做，留给 P6**，理由：

- `App.vue` 只在 `npm run dev` 里跑（`src/main.js` → 根 `index.html`），
  `npm run build:lib` 只打包 `entries/` 下四个面，**它不进 `web/` 产物**；
- 它接的已经是真实数据（`loadChannels()` 走 `/legacy/*` 中间件 + M3U 解析），
  缺的不是「真实状态」而是「把 demo 的 Tailwind 类写回线上组件」——那是换皮，属 P6；
- 现在这一版正好是 P6 的**参照物**：同一批数据下「目标形态长什么样」的活样本。
  改它就等于把参照物拆了。

### 踩坑

1. **`playbar` 的高度会跟着 `border-top` 变**：直播红线从「不显示」变成 2px 后，
   `box-sizing: border-box` 让高度 76 → 78、y 765 → 763。这是**合理连带**，不是错位——
   但第一次看到「位置/尺寸」也报差异时容易误判成布局塌了。
2. **`@keyframes` 要跟着动画使用者一起搬**：`authShake` / `recPulse` 搬晚了，
   `.shake .auth-card` 会引用一个不存在的动画（表现是「不抖」，不报错）。
3. **`.overlay` 同时是「画面契约」的一部分**：`.screen video, .screen .overlay { inset: 0 }`
   留在 A 版（它是布局），但 `.overlay` 本体搬走了。退场断言因此要能识别
   「`body.touch` / `body.fs-mode` / `.screen` 前缀下的例外」，逐条写理由，不许空放。

## 视觉判定（P0.5，2026-12-09 第一轮）

不靠"我觉得好看"，能算的都算了一遍，结论如下：

| 问题 | 原来 | 现在 | 依据 |
|---|---|---|---|
| 字号档位 | 混用 10px | 只用 11/12/13/14/15/17 | DESIGN.md 六档，`b-visual.lint.js` 硬卡 |
| 圆角档位 | 随手 6px/12px | 只用 10/14/16 + full | 同上 |
| 层级色 | ink-3 `#737378` 与 ink-2 `#6e6e73` 几乎同色 | ink-2 `#52525a`、ink-3 `#6e6e73` | 对比度 6.3:1 / 4.7:1，肉眼可分层 |
| 强调色 | `#c94a08` 在 brand-soft 底上 4.2:1 | `#b8400a` → 5.0:1 | 13px 正文要过 AA 4.5:1 |
| 无台标回落块 | 品牌渐变（最亮处 2.6:1，白字读不清） | solid brand（5.56:1） | 同上 |
| 小字对比度审计 | — | 违规 0 条 | 遍历 DOM 算每个文本节点的实际底色 |
| 字体栈 | shadcn 默认 `Geist Variable`（没加载，落到 generic） | 产品栈 PingFang SC / SF Pro | 中文渲染不该交给 fallback |
| 滚动条 | 系统粗滚动条把卡片墙挤出一道槽 | 细滚动条、hover 显形 | 侧栏是高频滚动区 |
| 选中态 | 只有底色变化 | 底色 + 左侧 3px accent 条（与 A 版同语言） | 一眼看出当前分类 |
| 卡片 | 台标槽 32px、名字 13px 挤在 120px 里 | 台标槽 34px、名字 13/17 行高、分组 11px、LIVE 角标 | 卡片 120×92，两列不挤 |

新增闸门：`tools/test/b-visual.lint.js`（扫 `web-next/src` 的 `text-[Npx]` / `rounded-[Npx]` / 裸 hex），
已挂进 `tools/test/run.sh` 第 6 段，单测入口一次跑完 A 版与 B 版两套词汇表。

## 验证方式

```bash
# A 版（线上产物）：单测 + 冒烟 + 词汇表闸门
bash tools/test/run.sh && bash tools/smoke/run-all.sh      # 需 39107 静态服务

# B 版（迁移中）：开发服务器 + 截图断言
cd web-next && npm run dev                                  # 127.0.0.1:5199
node /tmp/shot-b.js                                         # 截图 + DOM 断言

# 主题层（P5 起）：改 web-next/src/theme/theme.css 之后**必须**重建产物（产物入库）
cd web-next && npm run build:theme                          # → web/vendor/b-theme.css
cd web-next && npm run build:all                            # b-*.js + b-theme.css 一次跑完
```

## P6 记录（换皮：按对比度重算色板，2026-12-10）

P5 的三步是「等价搬迁」，纪律是**任何视觉差异都是 bug**。P6 反过来：这里**故意改视觉**，
所以判据从「0 处差异」换成「**能算出为什么改**」——每一条改动都得有一个实测数字撑着。

### 先造闸门，再改颜色

换皮最怕的是「更好看」等于「更看不清」。所以 P6 的第一件事不是改 token，是新建
`tools/smoke/contrast.js`：遍历 DOM 里每个可见文本节点，向上找第一个不透明底色，
按 WCAG 相对亮度公式算真实比值（正文 4.5、大字 3.0）。

口径上有三处刻意保守：

- **遇到 `background-image` 一律跳过并计数**（渐变 scrim / 台标图）。算不出来就说算不出来，
  不许拿父元素的纯色猜一个数——猜到的是假绿。
- **`opacity` 链 < 1 的全部跳过**（星标 0.4 那类），因为声明色不等于渲染色。
- **半透明背景色不当作底**（`.tag-g` 的 `rgba(63,185,111,.18)`），继续往上找。
  这条会让结果**偏严**：真实底色比找到的更暗一点，所以按它过线的一定真过线。
  徽章那几个色另外手工合成了一遍（见下表）。

### 基线（改之前，浅色 13~30 处不达标）

```
FAIL light/main    13 个    FAIL light/watch  30 个     ← 其余四档 18~27 个
OK   dark/main      0 个    FAIL dark/*        1~3 个
共审计 2062 个文本节点位形（--deep 含六个抽屉）
```

根因只有 5 个 token，全是浅色侧：

| token | 原值 | 实测 | 落到哪些字上 | 新值 | 改后 |
|---|---|---|---|---|---|
| `--color-ink-2` | `#6e6e73` | 4.41:1 | 所有未选中的分类名（侧栏底 `#eeeff2`） | `#52525a` | 6.73:1 |
| `--color-ink-3` | `#737378` | 4.10:1 | 「分类」/「频道」/「显示 30 / 61 个频道」/ 5 个计数 | `#6b6b70` | 4.61:1 |
| `--color-brand` | `#c94a08` | 4.09:1 | 选中的分类名「央视频」+ 它的计数 | `#b8400a` | 4.84:1 |
| `--color-ok` | `#34a853` | 3.06:1 | `.src-tag.def`「默认线路」 | `#137333` | 5.95:1（白卡） |
| `--color-warn` | `#e8a33d` | **1.98:1** | `.tag-o`「好友没装 App」/ 收藏星标 | `#8a5a00` | 4.83:1（合成底） |

深色侧只有一处：`--color-ink-3` `#7e8798` 在 `--color-surface-2 #1f2530` 上 4.25:1
（`.src-tag`「内置」、空态文案）→ `#868f9f` = 4.72:1。

### 两个「表里没写、但实测更严」的判断

1. **`ink-3` 没照抄 DESIGN.md 的 `#6e6e73`。** 表里那个 4.7:1 是**按白底**算的；
   线上 `ink-3` 的主战场是侧栏底 `#eeeff2`（4.41）和卡片底 `#f0f0f3`（4.46），都不够。
   取 `#6b6b70` 后两处都过（4.61 / 4.66）。差 3 个灰阶，肉眼分不出，但闸门分得出。
2. **`ok` / `warn` 按「合成底」选值，不按白底。** `.tag-g` / `.tag-o` 自带一层 18% 的同色底，
   白底过线不代表徽章上过线：`#147a34` 白底 5.44 但在 tag-g 合成底上只有 4.31 →
   再压一档到 `#137333`（4.72）。`warn` 同理 `#96600a`（4.60）不够 → `#8a5a00`（4.83）。

### 顺手抓到 A 版一个真 bug

`html[data-theme='dark'] .ec-btn { background: var(--color-surface-2) }` 是个**空操作**
（基础规则用的就是这个 token），但它的特异性 0,2,1 **压过了 `.ec-btn.book` 的 0,2,0**——
于是深色下 EPG 网格里「预约」按钮的底被换成深灰，字还是 `--color-on-brand`（`#0e1014`），
实测 **1.24:1**，等于看不见。这条从 `cb51d92`（2026-11 做节目单三件套时）就带着，
一直没人发现，P6 的对比度闸门第一次跑就把它照出来了。删掉那行即可（基础规则自带主题感知）。

### 换皮清单：表里的 10 条，落了 5 条、明确不做 5 条

| 视觉判定表条目 | 处置 | 理由 |
|---|---|---|
| 层级色分层 / 强调色 / 小字对比度 | ✅ 已落 | 见上表，实测驱动 |
| 字体栈 PingFang SC / SF Pro | ✅ 本来就有 | `body` 的 `font` 简写里早就是这个栈，表里指的是 demo 的 Geist 回落 |
| 滚动条细化 | ✅ 已落 | 只给**真的会滚**的 9 个容器上样式，不用 `*`（`.stage`/`.screen` 的宽度牵着 mpv 观察器） |
| 选中态左侧 3px accent 条 | ✅ 本来就有 | `.sources .src.on::before`，A 版同语言 |
| 字号六档 / 圆角三档 | ✅ 闸门在管 | `tokens.lint` + `b-visual.lint` 都是硬卡 0 |
| 无台标回落块改 solid brand | ❌ 不做（不存在） | 线上卡片台标是 `<img>`（`ChanLogo.vue`，失败就保持隐藏、**块留着占位但没有文字**），表里那条说的是 P0.5 demo 的块，线上没有对应物 |
| 卡片台标槽 34px | ❌ 不做 | 线上槽是 48×32（`ChanLogo` 的 img 盒），34px 是 demo 那套 120×92 卡片的尺寸，套过来是缩小 |
| `App.vue` 接目标视觉 | ❌ 不做 | 只在 `npm run dev` 跑，不进 `web/` 产物；它仍是「目标形态」的活参照物 |

### 验收

| 项 | 结果 |
|---|---|
| 对比度审计（浅+深 × 7 面） | **2062 个节点位形，0 处低于标准**（改前 13~30 处/面） |
| 六面快照 | 故意改视觉 → `--write` 重采基线（rail 274 / now 52 / drawers 1997 / stage 42 / chrome 49 / 顶栏 29） |
| 响应式几何（五档宽度） | 与改皮前 `e16e434` **0 处差异**（滚动条在 headless 里是 overlay，不吃布局） |
| 单测 | **78 例**（theme-wiring 9 → 10，新增「文字色在它真实的底上必须过 AA」） |
| 冒烟 | `run-all.sh` 全绿（新增 contrast 一步） |
| `b-theme.css` | 71.05KB / gzip 13.01KB（P7 并入壳层后的体积） |

新单测（纯 node，不用浏览器）和浏览器审计是**两个口径**：前者按 token 组合算，
跑 `run.sh` 就执行，能把「有人手滑把 ink-3 改浅」挡在本地；后者按每个节点的真实底色算。
两者的交集才是可信的。

## P7 记录（壳层归位：一份 CSS，2026-12-10）

### 为什么要并

`b-theme.css` 和 `styles.css` 都是**无层样式**（没有 `@layer`），谁写在后面谁赢。
这条约束只能靠人记：`theme-wiring.test.js` 里专门有一条断言盯着「b-theme.css 必须排在
styles.css 之前」，注释写着理由。P5c 分析 `.epg-day-label` 时就是被它绊了一次
（同一个 class 在画面侧 `#epg` 和 EPG 抽屉里各有一份样式，谁在后面谁说话）。

并成一份之后，「顺序」由文件本身定义，`index.html` 只剩一个 `<link>`，
`web/` 下也不再有第二份手写 CSS。

### 怎么并（关键：位置 = 旧加载顺序）

原 `styles.css` 的 263 行**整份搬到 `theme.css` 末尾**，因为原来的加载顺序就是
「主题层在前、壳层在后」。这一条不能反：`.brand-name` 在 `@media (max-width:1080px)`
里是 `display:none`，而主题层也有一条 `.brand-name`——两者特异性都是 0,1,0，
谁在后面谁赢。搬错位置，1080 以下品牌文案就会重新冒出来。

搬的时候只删了 8 个**已经空掉**的段标题（`/* ---------- 播放信息条 ---------- */` 这类，
规则早在 P5b/P5c 搬走了），规则一字未改。

留下的理由也重新写了一遍：判据不是「像不像外观」，而是**改了它会不会牵动原生侧**。
reset、窗口契约（拖拽区 52px / 红绿灯 84px / safe-area）、三条响应式断点、
`html.native` 的层级翻转、`.screen` 的定位基准（`10-mpv-pip.js` 的 ResizeObserver 绑在它上面）
——这些一动，画面位置或窗口行为就跟着变，换皮不该牵连它们。

### 新增闸门：`tools/smoke/responsive.js`

六面快照全在 1440×900 采，`@media` 里的规则**一条都没进过闸门**。并入时三条断点
换了宿主（还多了一层压缩），"值没改"这话在窄屏上没人验过就等于没说。

- 五档宽度：1440 / 1080（侧栏收窄临界）/ 960 / 700 / 390（iPhone）
- 13 个布局契约锚点：`.topbar` / `.layout` / `.rail` / `.stage` / `.screen` / `.chans` /
  `.brand` / `.brand-name` / `.top-search-wrap` / `.stage-top` / `.rail-toggle` / `.groups` / `aside`
- **只比几何**（rect / display / position / flex / padding / overflow / 字号 / 圆角），
  不比颜色：A/B 两份代码常带配色差异，混着看会把布局差异淹掉

先拿它 A/B 了 `e16e434`（改皮前的 worktree，另起 39119）：**五档 0 处差异**，
再 `--write` 采成基线入库。以后改任何响应式规则，这条会立刻报是哪一档、哪个锚点、哪个属性。

### 验收

| 项 | 结果 |
|---|---|
| 六面快照 | **0 处差异**（并文件本该等价——有差异就说明搬错位置了） |
| 响应式几何 | 五档 × 13 锚点，与 `e16e434` **0 处差异** |
| 对比度审计 | 仍全绿（合并没动任何颜色） |
| 单测 | 78 例；`theme-wiring` 改成「只引一份样式」「styles.css 不许复活」「产物只有一份 reset」三条 |
| `tokens.lint` | 只扫一个文件（`theme.css`），五类 ratchet 仍全 0 |
| 真机 WKWebView | 顶栏 **452 项同值 0 差异**；24 个颜色 token 逐值正确；样式表断言改成 `b-theme.css` 一份 |

### 真机复核顺手修掉了闸门自己的一个缺陷

第一次跑真机是红的：深色下三个 `.screen-btn`、`gridBtn`（连它里面的 `svg/path/circle` 继承色）
一共 35 处报成**浅色值**，看着像「主题没生效」。

查下来不是代码问题，是**取样方式**问题：那一刻 `document.visibilityState === 'hidden'`
（App 刚启动、没抢到前台），而 **WebKit 在不可见的 WebView 里根本不推进 CSS 过渡**——
`.screen-btn` 有 `transition: all .12s`、`.iconbtn` 有 `.15s`，等 320ms（脚本原来的做法）
甚至等 1.2s，`getComputedStyle` 读到的都还是**过渡起点**。改成注入
`*{transition:none!important}` 再读、读完撤掉，立刻全绿——说明代码本来是对的。

教训记在这里：**闸门读的应该是「层叠算出来的终值」，任何带 transition 的属性在
不可见 WebView 里都是不可测的。** 以后再有「真机某个颜色不对、Chrome 对」的现象，
先看 `visibilityState`，别急着怀疑 token。

### 没做的

- **macOS 的滚动条本身是 overlay**：不滚动时宽度为 0，所以「细滚动条」在 headless 和
  真机上都不改变布局（响应式几何 0 处差异就是这个原因）。规则的作用是「滚动时别用 15px 粗条」，
  以及 Windows 端（非 overlay）不会再多挤一道槽。

---

## 产物新鲜度清单（2026-12-16，解耦收尾 06）

**策略冻结**：`web-next/` 只是 vendor 源，运行时零依赖它（`web/index.html` 只加载 `web/vendor/*`）。
改 `web-next/` 下任何文件 → `cd web-next && npm run build:all` → 产物与 `web/vendor/b-manifest.json` 一起提交。

以前只有 `theme-wiring.test.js` 对比 `b-theme.css` 的 token 值：4 个 `b-*.js` 无任何新鲜度断言，
CSS 的非 token 变化（布局 / 工具类）也拦不住，而且判定依赖语义归一而不是「源 → 产物」的对应关系。

现在的机制：

1. `vite.lib.config.js` 的 `stampBanner` 插件在 `generateBundle` 收集 `chunk.modules`
   （剥 query、去 `node_modules`、转仓库相对路径，再加 `package.json` / `package-lock.json` / 本配置文件），
   `closeBundle` 写到 `web-next/dist/freshness-<mode>.json`（dist 已 gitignore，不进库）。
2. `web-next/scripts/stamp-manifest.mjs` 汇总 4 个面 + 主题（`web-next/src` 全部文件 + `index.html` +
   `package.json` / `package-lock.json` / `vite.theme.config.js`，因为 Tailwind v4 扫描整个 `src`），
   写 `web/vendor/b-manifest.json`：每个产物 `{ sha256, bytes, inputs: { 相对路径: sha256 } }`。
   挂在 `build:lib` / `build:theme` 末尾（`--scope=lib|theme` 只刷自己那半，保留另一半）。
3. `tools/test/b-vendor-fresh.test.js` 4 例（随 `run.sh` 进 CI，零 npm 依赖、无 skip）：
   清单集合与 vendor 目录一致 / 产物指纹 == 清单 / 输入指纹 == 清单 / 输入覆盖全 `src` 与根配置。

变异自检：改 `TopBar.vue` 不重建 → 红；手改 `b-topbar.js` → 红；重建后恢复全绿。
