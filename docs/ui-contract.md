# 小丑鱼 · UI 契约（网页层）

> 改 UI 前必读。规则分"必须"与"禁止"，违反的典型症状附在每条后面。
> **2026-12-16 校订（v2.0.0）**：外壳已换 Tauri 2；下文提及的「原生 / Swift 壳 / DragStripView / Updater.swift」是历史沿革或 Swift 时期命名，当前实现位置在 `src-tauri/src/`。

## 1. 抽屉同构（Drawer Pattern）

所有居中弹层抽屉复用同一结构，**不引入第二种弹层写法**：

```html
<div class="settings-scrim" id="xxxScrim" hidden>
  <div class="settings" role="dialog" aria-label="…">
    <div class="settings-head">
      <span class="settings-title">…</span>
      <button class="iconbtn" id="xxxClose" aria-label="关闭">✕</button>
    </div>
    <div class="settings-body">…</div>
  </div>
</div>
```

**必须：**
- 打开函数：`$('xxxScrim').hidden = false;`——层级翻转后网页盖在 mpv 之上，抽屉天然可见，不再需要 `mpvCall('overlay')` 收画面层（该机制已整体退役）
- 关闭一律走 `closeDrawer('xxxScrim')`（它负责 emit `ui:drawerClosed`），不许手写 `hidden = true`
- 新抽屉 id **必须加入 `00-core` 的 `DRAWER_IDS` 数组**（`hideAllDrawers` / `closeTopDrawer` / `anyDrawerOpen` 共用同一清单），漏加的症状：到点切台后抽屉还挂着

现有抽屉共 **5 个**，全部在 `DRAWER_IDS` 里：`notifyScrim`（提醒浮层：预约 + 录制两份清单）/
`aiScrim`（AI 管家）/ `watchScrim`（一起看）/ `epgGridScrim`（节目单九宫格）/ `settingsScrim`（设置）。

> 2026-12-08 订正：本节原清单漏了 `epgGridScrim`，且把设置面板写成无 id 的
> `settings`「独立实现」——照着旧文案核对，会让 `settingsScrim` 看起来不归本条管，
> 它就是这样漏出 `hideAllDrawers` 的（唯一的漏网者）。
> 实际情况：5 个抽屉都是 `.settings-scrim` 结构；**打开**设置面板走 `setSettingsOpen(true)`
> （额外同步按钮态与持久化），**关闭**走 `closeDrawer('settingsScrim')` 与之等价，
> 因此统一收抽屉时可以把它当普通抽屉处理，不会反向依赖 `17-settings-ui.js`。

### 提醒浮层（`notifyScrim`）

> **2026-12-17 TASK-VIEW 订正（当前实现）**：铃铛打开的已不是「贴着铃铛的 400×600 弹出框」，
> 而是与设置 / 节目指南 / 一起看同构的**停靠在内容区的整页视图**：`body.notify-view` 是唯一开关
> （`openNotifyDrawer` 加类，`closeDrawer` 去掉），`theme.css` 里 `body.notify-view #notifyScrim:not([hidden])`
> 铺满内容区，`… .settings-notify` 被整段覆盖成 `position: static` + 自动宽高（实测 1512px 视口下
> 面板 rect ≈ 1148×898，不再是 400×600）。本节下面「尺寸恒定 400×600」「位置由 placeNotifyPopup
> 算」是 2026-12-13 十五改的历史口径，对应 CSS 仍保留，但只在 `notify-view` 未生效的退化路径才会用到。
> 预约的甘特时间线 `#bookGantt` 也已从模板移除：`62-book.js` 的渲染函数因 `$('bookGantt')` 为 null
> 直接返回（2026-12-20 核对），对应订阅在 SET-VIEW 时一并删掉（见 `62-book.js` 末尾注释）。

（历史：2026-12-13 十五改：从居中抽屉改成贴着铃铛的弹出框）

用户原话：「提醒那里太复杂了，其实只需要点击图标后，挨着图标打开一个右侧弹出框。
长宽恒定，适当长一点。在这里列出预约和录制清单就好。」

**外壳变了，有三条硬约束：**

- **尺寸恒定 400×600**（`#notifyScrim .settings-notify`）——历史口径：TASK-VIEW 起被 `body.notify-view`
  的整页布局覆盖，见本节开头订正。当时的约束原文：宽度只要放得下「标题一行 +
  元信息两行」；高度 600 ≈ 12 条清单，比设置面板（680）矮一档 —— 两者的关系是
  「看一眼就走」与「坐下来改」。别为了「不滚动」把高度改成 vh：那就不恒定了。
- **位置不是 CSS 一个人算的**：`left` 取决于可拖宽的 `--rail-w`，`top` 取决于侧栏头顶
  那一行的实际排版，所以 `openNotifyDrawer()` 里先跑 `placeNotifyPopup()` 按铃铛
  `getBoundingClientRect()` 写内联值，再 `setNotifyPane()` 滚动定位（顺序不能反：
  位置没定下来时 `scrollIntoView` 算的视口是错的）。CSS 里那两个值是 JS 失效时的兜底。
  侧栏收起时铃铛 `rect` 全 0，`placeNotifyPopup` 退到左上角（贴着顶栏下沿）。
- **遮罩保留但完全透明**：它只负责「点外面关掉」（`e.target === scrim`），不再压暗画面 ——
  弹出框不是模态。

**内容只留两份清单**，三段表单与两段长说明全部搬进设置面板：

| 搬走的 | 现在在哪（2026-12-20 核对） | id 有没有改 |
|---|---|---|
| 添加预约（频道/重复/时间/添加 + 节目预览） | 「我的任务」视图的「＋ 新建预约」（设置 › 录制与预约 只放默认值） | 全保留 |
| 甘特时间线 `#bookGantt` | **已移除**：模板里没有这个节点，`62-book.js` 的渲染函数空转 | 节点不存在 |
| 立即录制（时长档位 + 开始） | 「我的任务」视图的「＋ 新建录制」 | 全保留 |
| 定时录制（频道/重复/时间/时长/添加 + 预览） | 同上（「＋ 新建录制」里的定时录制） | 全保留 |

- **分段条（`#notifyTabs` / `data-nseg` / `data-npane` / `.npane`）已删**：两份清单一屏内
  上下摞着，用 `data-nsec` 只做「菜单点名要看那段时滚过去」。`setNotifyPane()` 因此从
  「切显示」退化成「滚到位」（`block:'nearest'`，已在视野内则不动）。
- **两个域都不再按 pane 过滤重画**：`bus.on(EV.notifyOpened)` 里原来的
  `if (pane === 'book')` / `if (pane === 'rec')` 已去掉 —— 两份清单同时可见，
  「不是当前分段」这个条件不存在了。
- **打开走 `openNotifyDrawer(pane)`**（`'rec'` / `'book'`，缺省沿用上次）；`openRecDrawer()` /
  `openBookDrawer()` 保留为薄包装，两个入口进同一个壳。关闭走 `closeNotifyDrawer()`。
- **红点归属要拆**：`notifyCount = { rec, book }` 由两个业务模块各自报数，
  `refreshNotifyBadge()` 合成后才同时写 `#notifyBadge`（总数）与 `[data-ncnt]`（各段的数，
  现在挂在两个 `.section-label` 后面）。业务模块**不许**直接写 badge。
- 打开面板会 emit `ui:notifyOpened`，两个域各订阅一次、各刷自己那份清单。

### 设置面板（`settingsScrim`，2026-12-12 改成左侧分类栏，2026-12-13 加「预约」页）

照标准应用程序的形状做：左边一列分类，右边是当前分类的内容。

```
.settings.settings-tabbed (860 宽 / 固定 680 高 → min(680px,82vh) / overflow:hidden)
  .settings-head                      ← 标题 + 关闭
  .set-shell (flex)
    nav#setNav (172px)                ← 七颗 [data-stab]（SET-V2 后：appearance/play/rec/smart/keys/data/about）
    .settings-body (688px, 自己滚)
      .spane[data-spane=…] × 7        ← 一个分类一页（与 [data-stab] 一一对应）
```

- **`data-stab` / `data-spane` 是两套属性**：一个给导航键、一个给内容页，
  写成同一个会连导航一起隐藏。`.spane[hidden]{display:none}` 必须显式写
  （`.spane` 自带 `display:flex`）。
- **切换只走 `showSettingsTab(id)`**：它做四件事 —— 切 `hidden`、同步导航键 `.on` 与
  `aria-selected`、把 `.settings-body` 滚回顶部、emit `ui:settingsTabChanged(id)`。
  漏滚回顶部：从长页切到短页，内容贴着底边看不见。找不到对应页时**不改状态**
  （`hit` 判据），否则会切出一片空白。最后那个事件是给「只在该页可见时才需要重画」的
  东西用的。2026-12-20 核对：甘特 `#bookGantt` 与其订阅已移除（见上文订正），目前该事件没有
  `web/js` 订阅方，属预留信号。
- **深层入口要先 `showSettingsTab`**：服务端点（一起看服务地址 / 一起看网页地址 / 央视频中继地址）
  在「智能」页的 `#advWatch` 折叠里、节目源在「播放」页（页签 id 见上：`smart` / `play`）。
  `openSourcePanel()` 补 `showSettingsTab('play')`；`82-watch-room.js` 的 `openWatchDrawer`「未配端点」引导补
  `showSettingsTab('smart')` + `#advWatch.open = true` —— 不切/不展开就直接 `focus()`，焦点打在一个
  `hidden` 的输入框上，静默无效（`buttons.js` 抓的）。
- **导航栏刻意不放图标**：bundle 排在所有 `js/` 之前，静态模板首帧 `icon()` 不存在；
  导航键是七颗纯文字按钮，没有第二次渲染机会去补图标（页脚那组是例外，因为它去掉了 `v-once`）。
- **`.set-nav` 的上内衬至少 4px**（现为 6）：导航键的焦点环是 `outline` 2px + offset 2px，
  画在盒子外，容器 `overflow` 一裁就少一截（`focus-ring.js` 报「环被 setNav 裁掉 2px」）。
  右侧 `.settings-body` 的 `padding-top` 要跟着同值，两列首项才在同一条线上。
- **配置 vs 状态的分线**（2026-12-13 十五改定稿；**2026-12-17 SET-V2 再调整**）：**状态**（待播预约、录制任务
  两份清单）只在「我的任务」视图；**配置**里设置页只留默认值（设置 › 录制与预约：保存格式 / 默认时长 /
  开播前提醒 / 保存位置 / 录制后压缩），「＋ 新建预约」「＋ 新建录制」两个表单改跟清单同屏（都在
  「我的任务」视图里）——原来「配置留设置、状态留浮层」的分法在 SET-V2 把设置页拆成七类时已改，
  以下为当时（2026-12-13）的原文，保留作历史依据：「十改把配置也一起搬进浮层，直接后果是
  用户问『设置里面预约的配置清单怎么没了』—— 清单该搬，表单不该搬：表单是「怎么弄」，
  清单是「现在有什么」。」（SET-V2 后两个表单也归「我的任务」视图，设置页只留默认值。）
- **表单进设置页要自己补内衬**：`.rec-rule-add` / `.rec-quick` / `.rule-epg`
  （甘特 `#bookGantt` 已移除，2026-12-20 核对）
  这批控件原来长在抽屉里，靠 `#notifyScrim .settings-section > *` 那层 16px 外边距兜着；
  搬进设置面板后没有那层容器，必须包一层 `.set-form`（`padding: 6px 16px 14px`），
  否则控件直接贴到卡片边。
- **一句指引不值一个 `.row`**（2026-12-13）：「任务清单在提醒里」原本是独立的一节
  （`section-label` + `row` ≈ 74px），把录制页顶到 639 > 622 非滚不可。改成节内
  `.set-note`（24px）后录制页 548，七页全部不滚。**加内容前先算这一页还剩多少**：
  `.settings-body` 在 680 面板里只有 622。
- **选项卡形态要单独定宽，不能跟着 `.settings` 一起收**：`.settings` 在 `≤960` 收到
  `min(520px,92vw)`，但左边还有 172 的导航栏 —— 520 只剩 348 内容，比原型论证过的
  「760 − 172 = 548」还窄。所以 `≤960` 给 `.settings-tabbed` 单独写 `min(760px,94vw)`
  （App 最小窗口 900 宽 → 760 面板 / 588 内容）。
- **`≤640`（手机竖屏）分类栏改成横排**：竖栏会把内容挤到 195px。`.set-shell` 转 column、
  `.set-nav` 转 row + 横向滚动 + 去掉 `border-right` 换 `border-bottom`。竖排时的上内衬 6
  （让焦点环）在横排要改成左右内衬 8，否则首项的环仍被裁。
- **面板高度是固定值，不跟内容走**（2026-12-12 十四改，用户「设置一个固定大小，要比连接页面
  大一些」）：原 `max-height:82vh` 让六页把面板撑成 278~501 不等，切分类时整块**跳高跳低**，
  鼠标还没动目标就跑了。现在 `height:min(680px,82vh)`。
  ⚠️ **680 是按 App 量的，不是按网页版**：连接页在 App 里有两个播放源时内容高 605
  （网页版没有源，只有 209 —— 照网页版定尺寸会在真机上少 23px，露一条滚动条），
  加上 58 的面板头 = 663，取 680 留 17px 余量。真机探针口径：逐页 `.click()` 后量
  `[data-spane]` 的最大 `scrollHeight`，要求 `<= .settings-body.clientHeight`（582…622 随面板高度变）。
  源特别多时仍会滚 —— 那是设计内的降级，「分类栏钉住、只滚 `.settings-body`」的分工不变。
- **「配置文件」区块在「通用」页末尾**（2026-12-12 十四改）：`#cfgPath`（只读路径）+
  `#cfgExport` / `#cfgImport` / `#cfgReveal` 三颗 28px 高的 `.btn`，收在**一行**里。
  为什么不摆两行：这个面板的高度是按最高那一页（通用页，17 条快捷键说明）定死的，
  多一行就多 30px，六页全都不够。
  网页版没有原生桥时三颗按钮 `disabled` + 路径写「仅在桌面 App 内可用」——
  **不做成 hidden**，灰着比消失更诚实（用户能看出这是 App 才有的功能）。

## 2. 选中态配方（全局唯一）

- 列表/按钮激活态：`.on` / `.ctl.on`——accent 底 + 亮字；**禁止**新增左侧色条、描边框等第二套选中语言
- 状态高亮色统一走 CSS 变量（`--accent` 等），**禁止在组件里硬编码十六进制色**（暗色主题下会瞎）
- 频道行 `.chan.on`、源切换 `.src.on` 同理
- 分类区（2026-12-11）：`.qbtn.on`（收藏 / 最近观看）、`.vbtn.on`（列表 / 网格）走**同一配方**——
  brand-soft 底 + brand 字；本身有边框的控件（`.qbtn`）同时把边框转成 brand，与 `.chan.on` 一致。
  不许给它们另造第三套选中语言（左侧色条 / 实心块 / 加粗下划线）
- **网格形态的 `.chan.on` 是唯一例外，而且是「减法」**：文字网格里没有边框可转、没有投影可抬，
  底色仍走 brand-soft，再把左侧那条 2px 品牌竖条当作「在播」的定位标记（`::after`，绝对定位，
  不占台名宽度）。竖条不属于「第二套选中语言」——它替代的是列表形态里那个「直播」胶囊。
- **互斥的两个按钮要收成一个分段控件**（2026-12-12，`.view-row > .vbtn`）：外圈一圈边框 + 2px
  内缩 + `.vbtn + .vbtn` 一条 1px 分隔线，内部两段方角、`:first-child` / `:last-child` 各只圆
  外侧两角。不要用 `overflow:hidden` 让容器裁圆角——焦点环是 `outline`（画在盒子外），会被裁掉
- **实心底上的文字必须用 `--on-accent` / `--on-danger`，不许写 `color: #fff`**：
  两套主题的 accent 明暗相反（亮色 `#C94A08` 深、暗色 `#FF7A54` 亮），
  写死白字会让暗色下变成 2.57:1，几乎读不出（2026-12-08 实测）。

### 对比度基线（2026-12-08 量化，改色前先算）

| 组合 | 比值 | 判定 |
|---|---|---|
| 白字 on 亮色 accent `#C94A08` | 4.70:1 | ✅ AA |
| 深字 `#0E1014` on 暗色 accent `#FF7A54` | 7.40:1 | ✅ AA |
| 深字 on 暗色 danger `#FF5C5C` | 6.29:1 | ✅ AA |
| `--ink-3` 亮 `#737378` on 白 | 4.72:1 | ✅ AA |
| `--ink-3` 暗 `#7E8798` on `#171B22` | 4.77:1 | ✅ AA |
| 白字 on 亮色 danger `#E5484D` | 3.91:1 | ⚠️ 仅大字；只用于图标/短标签 |
| 白字 on `.ctl.primary` 渐变 | 1.9–3.3:1 | ❌ 已知未达标，改动会变品牌识别，待定 |

- 正文级文字 **≥ 4.5:1**；≥18.66px 粗体或 ≥24px 可放宽到 3:1。改配色后用同一公式复算，别凭眼睛看。
- `--ink-3` 是**最弱一级文字**，不要再拿它当"装饰色"随手用——它承载元信息（时间、说明），
  低于 4.5 就是真读不清。层次靠字号/字重区分，不靠把颜色调得更淡。

#### 配色皮肤：`data-skin` 与 `data-theme` 是两条正交的轴（2026-12-13 十五改）

用户：「换成宣纸和石墨主题保存下来，支持切换。三档『默认』、『石墨』、『宣纸』。」

```
data-theme = light | dark            ← 明暗（浅色 / 深色 / 跟随系统）
data-skin  = default | graphite | paper  ← 配色（中性灰 / 冷灰 / 米黄纸感）
```

- **不许合并成一档六个值**：合并后「跟随系统」无解 —— 系统切深色时该用哪个皮肤？
  现在系统切深浅只改 `data-theme`，皮肤自己不动。
- **一个皮肤 = 两块 CSS**：`html[data-skin='x']`（浅色值）+ `html[data-skin='x'][data-theme='dark']`
  （深色值）。靠特异性收口：后者的 (0,2,1) 必然压过前者 (0,1,1)，也压过默认的
  `html[data-theme='dark']`。**因此两块必须覆盖同一组 token** —— 深色块少写一个，
  那个 token 就掉回浅色皮肤块的值（黑底上出现白卡）。
- **取值必须过同一套对比度口径**（正文 ≥4.5 / `ink-2` on sidebar ≥6.4 / `ink-3` on surface-2 ≥4.6 /
  on-brand on brand ≥4.5）。四组 20 条读数全过，脚本口径写在 `theme.css` 皮肤块上方的注释里；
  改任何一个值都要重跑，别看「差不多了」。
- **三档之间必须「看得出来」——这条比对比度更容易漏**（2026-12-13 十六改）。
  十五改交付当天用户的第一句话是「我这边切换主题，怎么没有变化？」：功能链路全通
  （`data-skin` 写对了、`settings` 存下来了、`pageerror` 0），但三档的主要面积几乎同色 ——
  页面底 `#f5f5f7` vs `#f6f6f7`（ΔE **0.6**）、侧栏 `#eeeff2` vs `#f1f2f4`（**1.1**）、
  卡片内区块 `#f0f0f3` vs `#eff0f2`（**0.6**）、品牌色 `#b8400a` vs `#b8400a`（**0.0**）。
  **ΔE < 3 就是肉眼不可辨**，整屏最大的四块全在这个区间。
  现有取值（改任何一格都要重跑 `tools/test/skin-palette.test.js`）：

  | 档 | 浅色 bg / sidebar / brand | 深色 bg / surface / brand |
  |---|---|---|
  | 默认 | `#f5f5f7` / `#eeeff2` / `#b8400a` | `#0e1014` / `#171b22` / `#ff7a54` |
  | 石墨 | `#e4e9f1` / `#dde3ec` / `#3f5b86` | `#1a1d22` / `#242830` / `#93b4e0` |
  | 宣纸 | `#faf3e4` / `#f4ebda` / `#9a3412` | `#221a0d` / `#2b2114` / `#e8834a` |

  （2026-12-17 二十改：石墨 brand 由暖赭红 `#a83a0f`/`#ff8a5c` 换成与框线同源的冷钢青 `#3f5b86`/`#93b4e0`，
  渐变 `#5f84b8→#2e4668` / `#b8d0f2→#7396c6`；ΔE 与对比度口径不变，闸门重跑仍过。另两档
  青瓷 `celadon` / 靛蓝 `indigo` 只在 `theme.css` 里覆盖品牌四件套（不在设置三颗按钮里，由
  `SKINS` 校验合法值），浅色 `--color-on-brand` 必须写实值 `#ffffff`——**不能引
  `var(--kt-on-dark)`**：它只定义在 `html[data-layout=cinema]` 块内，classic/focus/card 下取空，
  品牌底上的白字会退回继承色（靛蓝实测 2.4:1）。
  **品牌 token 是五个**：`--color-brand` / `--color-on-brand` / `--color-brand-soft` /
  `--color-brand-from` / `--color-brand-to`。皮肤块漏写 `from/to` 就继承默认档的橙→粉
  （石墨、宣纸 2026-12-17 前都中招：圆徽、主按钮、开关、声波、录制徽标全是橙粉）。
  `skin-palette.test.js` 的 C 组只保证深色块覆盖浅色块，**不查「皮肤块是否覆盖默认档」**——
  写皮肤必须五个一起写。）

  两档之间 bg 的 ΔE 实测最小 5.6（默认↔石墨浅色），整屏截图逐像素比对：六种组合两两之间
  **93% 以上的像素变化超过 12/255**。
- **判据要挑「该模式下的主导色块」**：浅色看 `bg` + `sidebar` + `brand`，深色看 `bg` + `surface` + `brand`。
  深色下侧栏 `#12151b → #15181d` 已经是「明显不一样」的取值，ΔE 却只有 1.6 —— 暗部 L 值域只有
  0–15，ΔE 在这个区间被压扁。拿它当判据只会逼人去调一个看不出来的数（同 §「量了眼睛看不见的东西」）。
- **对比度判据必须对准真实落点**：`danger on bg` / `danger on surface-2` 两条都是凭想象写的，
  实测 4.38 / 4.20，而 `danger` 作前景的四处（`.src-msg` / `.rec-err` / `.notif-ico.bad`；
`.eg-live` 已于 2026-12-17 改走品牌墨字 `--epg-live-fg`）
  全落在 surface 或卡片面上，没有一处在页面底。造一条没有落点的判据，结果只会是
  「为了让它变绿去改一个看不出来的数」。
- **入口只有设置 → 外观里的 `#setSkin`**（默认 / 石墨 / 宣纸），走通用的 `seg(id,key)`
  绑定与 `saveSettings({skin})`，落地在 `applySettings()`：`documentElement.dataset.skin = …`。
  **非法值归一成 `default`**（`01-settings.js` 里 `SKINS` 与 hq 同一个位置）：配置文件可能被手改，
  写一个没有任何 CSS 块匹配的值，症状是「点了一下什么都没发生」。
- 持久化不需要额外代码：`settings` 整个对象进配置文件（`v:2` 的 `settings` 键），
  `skin` 跟着一起落盘。
- **节目单与频道列表的原生配色走 `EPG-SKIN` 派生令牌（2026-12-17 二十一改）**：
  `theme.css` 里 `.eg-*` / `.chan` 规则只引用 `--epg-*` / `--chan-*` / `--grp-hd-bg`，
  这些令牌在 `:root` 由 `--color-brand` / `--color-surface` / `--color-line` /
  `--color-ink` / `--color-bg` 经 `color-mix()` 推导 —— **不按皮肤写覆盖块**，换皮肤
  （html 上的 `--color-brand` 等）整组自动切换；深浅差异只在
  `html[data-theme='dark']` 里换 `--epg-now-from/to/edge` 三个变量；影院布局的侧栏
  浮卡底不同，只在 `html[data-layout=cinema]` 里换 `--grp-hd-bg`（品牌 5% 混 `--color-bg`）。
  节目单「正在播」块不再引用 `--color-danger` / `--color-danger-weak-*`：底是品牌
  14%→8%（深 26%→16%）混 surface、字 `--color-ink`、左竖条/时间线/圆点/直播标走品牌色。
  **坑**：`html[data-theme='dark'] .eg-block { background: surface-2 }` 这类 0,2,1
  的深色覆盖会压过 `.eg-block.now/.next`（0,2,0）—— 已删；以后再给 `.eg-*` 加深色
  规则先看特异性，否则深色「正在播」渐变会整条变纯色。
- **节目单泳道 12 号方案「时间前置」（2026-12-17 用户选型）+ 详情条恢复**：
  - `#egGrid .eg-block` 改 flex 横排：`<span class="eg-tm">起播时间</span>` 在标题前（11px 等宽数字、品牌 72%+墨 3，正在播用品牌实色）。**时间前缀只在放得下时才输出**（`85-epggrid.js` 算 `tmRoom = bw-2-(ops?36:8)-(live?46:8) >= 86`），否则窄块（第一排 now ≈100px）会重演「标题宽 0」的坑。`.eg-tm` 样式不作用于时间线视图（只 `#egGrid` 内）。
  - `#egGrid .eg-block.next`：透明边 + `border-left: 2px brand 26%` + 底 `surface-2`。
  - 直播标 / 快捷图标仍只在 `w > 120` 的宽块出现（窄块不预留占位）。
  - 工作区详情条 `#egDetail` **恢复**（GUIDE-AI 改写时曾 `#guideRoot .eg-detail{display:none}`，选中信息只在 AI 栏选中条）：现为 `.guide-gridwrap` 内 `position:absolute; left:12px; bottom:12px` 的悬浮卡（surface 94% + blur、左 3px 品牌竖条、圆角 `--radius-card`），不占网格布局位。选中即刷新（`88 guideSetSel → egShowDetailBySel`）；内容 = 标题 + `频道 · 起止 · 状态（正在播/已播完）`；按钮：**正在播 → 切台（`#egWatch`）+ 录制；未开播 → 预约（已预约则置灰态）+ 录制；已播完 → 回看**。「看这个台」已并入「切台」。

#### 已知未清理项（2026-12-08 盘点：15 处硬编码 `color:#…`，其中 9 处 `#fff`）

上面的规则是**目标状态**，不是「已经全面达标」的声明。`web/styles.css` 里仍有以下落差，
改到相关区域时顺手收编，别把它们当范例照抄：

| 类别 | 行号 | 选择器 | 现值 | 处理建议 |
|---|---|---|---|---|
| 实心底白字 | 331 / 344 / 362 / 436 / 967 / 1616 | 全屏按钮、失败浮层标题、控制条等 | `#fff` | 换成 `--on-accent` / `--on-danger`；底色恒深的可保留但要写明 |
| 实心底白字 | 438 | `.ctl.primary:hover` | `#fff` | 与 `.ctl.primary` 渐变的已知未达标（见上表）一起处理，别单改按钮 |
| 实心底白字 | 1534 | `.book-block:hover` | `#fff` | hover 底是 `var(--accent)` → 应换 `--on-accent` |
| 实心底白字 | 1655 | `.watch-room-head .btn.on` | `#fff`（底还有 fallback `#4084ff`） | 换 `--on-accent`，并去掉硬编码 fallback |
| 语义色 | 1201 / 1208 | 错误提示类 | `#d33` / `#ff8a8d` | 收敛到 `var(--danger)` |
| 语义色 | 1322 / 1448 | `.rec-err` / `.ai-test-status.bad` | `#E5484D` | 收敛到 `var(--danger)` |
| 语义色 | 1447 | `.ai-test-status.good` | `#2DA44E` | 收敛到成功色 token（当前尚无 `--ok`，先加再说） |
| 语义色 | 1266 | `.fav.on` | `#f5a623` | 收藏星标是品牌色语义，若保留请在本节注明理由 |

> 统计口径：`grep -nE 'color: *#[0-9A-Fa-f]{3,8}' web/styles.css`。
> 清理后把这张表删掉并可删这条注记；**在删之前，新代码仍必须遵守上面的目标规则**，
> 不能拿「反正已有 15 处」当豁免。

## 3. 顶栏与穿透（headerrects）

- `<header class="topbar">` 高 52px；Swift 壳时期处于原生 DragStripView 覆盖区（x≥80），Tauri 2 改为 `data-tauri-drag-region`（垫片 `00-tauri-bridge.js` 自动补属性），下方约束仍成立
- 顶栏内**所有**可交互元素（button/input/select/[role=button]/.volwrap）会被 `sendHeaderControls` 收集上报——新加控件无需登记，但**必须**是可见状态（hidden/offsetParent=null 的元素不上报）
- 隐藏类切换（全屏 fs-mode/fs-idle）由 body class MutationObserver 自动重发；**如果**你新增了其他方式动态显隐顶栏控件，必须在显隐后调 `sendHeaderControlsSoon()`
- **顶栏只剩一段：左「回程键 + 品牌」**（2026-12-12 十三改）：`.top-tools`（一起看）与
  `.stage-top`（节目指南）整组删掉，`<header class="topbar">` 现只有一个兄弟节点 `.brand`，
  右侧永远是空的。**不要再往顶栏加工具键**——顶栏是原生的窗口拖动区，每加一颗就多一处
  「点了没反应」的风险，而侧栏页脚与分类区已经装得下这些入口。
  判据在 `topbar.js`：`kids.length === 1`、`.topbar` 内可见控件 **0 个**、
  `sendHeaderControls` 上报 **3**（= 侧栏头顶的收起 / 外观 / 提醒）。
- **节目指南有三个入口，顶栏那颗是重复的**：侧栏分类区 `.qbtn[data-guide]`、⇧⌘G、菜单。
  删掉顶栏那颗时**必须连带删 `.stage-top` 容器与 `60-rec.js` 里的 `$('stageTop').hidden = false`**
  —— 那个容器默认 `hidden`，是录制/节目单模块把它露出来的「画面上方工具条」，
  留一个空壳在画面上只会挡住画面点按。`85-epggrid.js` 的 `$('gridBtn')` 必须先取再判空
  （它在 `try` 块第一行，`null.addEventListener` 会被自己的 `catch` 吞掉，
  连带把关闭键、翻日键、行渲染全部静默跳过）。
- **「一起看」住在侧栏页脚，排在 AI 管家右边、设置左边**（2026-12-12 十三改）：
  `.foot-btns > #aiBtn, #watchBtn, #settingsBtn`。判据三条：`watchInFoot`
  （`.foot-btns #watchBtn`）、`watchLeftOfSettings`、`footOrder === 'aiBtn,watchBtn,settingsBtn'`。
  页脚这一排**不能加 `v-once`**：bundle 排在 `js/` 之前，首帧 `icon()` 还不存在，
  `v-once` 会把空字符串固化，按钮变成点得到的空方块（不报错）。
- ⚠️ **页脚装不下会顶掉频道列表的高度**：`.foot-row` 一行是「读数 + 工具键」，
  折行会把 `.foot-row` 从 32 撑到 39，整条 `.chans` 跟着矮 7px（`responsive` 的
  `.chans` 锚点就是这么红的）。所以 `.count` 写死 `white-space:nowrap`（宁可截断，
  截断不改别的面的几何；截断只会切尾巴「个频道」，两个数字在前面）。
  **2026-12-15 起最左那颗品牌图标 `.brand-logo` 已删**（用户：「侧边栏最左端最靠左那个
  图标删掉吧，文字内容往左移」）：`#count` 是 `.foot-row` 第一个子元素、直接贴左，
  236 宽窄侧栏比原先多出 40px，不再需要 `≤960` 隐藏谁的规则。
- **`.count` 的内衬是 2px，不是 6px**（2026-12-12 十三改实测，十四改保留）：页脚三颗键时
  默认 300 宽在 **App 里**多一颗可见的 AI 键（网页端 `aiBtn` 是 hidden），页脚盒只剩
  `275 − 26 − 100 − 16 = 133`，而「显示 40 / 623 个频道」量出来 123.26 —— 内衬 6 时内容盒
  121，整句被切成「显示 40 / 623 个频…」。浏览器端量不出来（那里少一颗键），只能真机量。
  十四改页脚回到两键（AI 搬去搜索行），空间富裕了，但内衬**不回退到 6**：`≤960` 档与
  窄侧栏仍要靠这 4px，闸门（`countClipped === false`）也不认「现在够用」。
  闸门在 `topbar.js`：`countClipped === false` + `footRowH <= 一颗按钮的高度`（Range 量文字宽度 vs 内容盒；
  判折行不能写死数字——`.rail-foot` 是横排 flex，`.foot-row` 会被拉到和 `.foot-btns` 一样高，
  十四改按钮 32→36 时行也跟着 36，那不是折行），因为**截断是绘制结果，计算样式快照里只有
  一个 `ellipsis` 声明，看不见它有没有真的切**。
- **左右内衬都是 18px**（`body.mac` 收起侧栏时左侧变 84 让红绿灯）。2026-12-12 发现
  `.topbar{padding:0 12px}` 少了 `body.touch` 前缀，把桌面右内衬压成 12、左右不对称
  —— 靠 `topbar-style.js` 的快照抓出来的。改内衬前先想这条。⚠️ 十三改把右端工具组删空后，
  「工具组贴住右内衬」这条断言没了对象，右内衬**只剩快照在守**（`.topbar` 的 `padding` 值
  在 `topbar-style.json` 里），别以为顶栏清空了就不必跑它。
- **顶栏按钮只放图标**（2026-12-12）：合法尺寸只有 32×32（`.iconbtn` / `.screen-btn` 同一套
  透明底 + hover 面）。**唯一例外是侧栏 `.rail .iconbtn` 36×36**（十四改「边栏按钮大一点」，
  规则带 `.rail` 前缀，不外溢）。文字标签一律不加；`title` + `aria-label` 是唯一的名字，**不能连它一起删**

### 预览栏（`#pvBar`，2026-12-28 V06 落地）

**它是什么**：点开设置 / 节目指南 / 一起看 / 我的任务这四个**整页视图**时，视图会把播放页整个盖住；
预览栏就是「顶栏下沿 52 → 视图顶 144」之间那一条 92px 高的横条（`web/index.html` 里 `<header>` **之后**的
静态兄弟节点，**不在 `<header>` 里**、不属顶栏、顶栏拖窗区仍是 52）。平时不显示、不占地方。

**结构**（全静态挂一份，值由 `31-sources-ui.js:renderPv()` 写，和顶栏 A01 面包屑同源）：

| 块 | id / 类 | 内容 |
|---|---|---|
| 缩略图 | `#pvArt`（128×72 = 播放页缩影） | 底：`#pvThumb`（真实视频帧）或 `#pvFb` 深色舞台底 + 原色台标水印 `#pvLogo`（取不到再亮 `#pvInitial` 首字）；面：`.pv-shade` 底部渐变 → `#pvArtProg` 节目名（11px 省略）→ `.pv-artfill` 3px 进度线 / `.pv-live` 直播胶囊 / `.pv-mini` 右下 14px 白圆暂停·播放 |
| 信息 | `#pvChan` / `#pvProg` / `#pvPct`「已播 NN%」/ `#pvRem`「剩余 MM:SS」 | 与 `#tbChan` / `#tbProg` / `#tbPct` 同文案；无 EPG 的台：节目名「暂无节目信息」+ 已播/剩余 hidden |
| 控件 | `#pvPlay` 40×40 · `#pvMute` 32×32 · `#pvVol` 76×24 `role=slider tabindex=0` | 靠右贴内容右内衬 20 |

- **显隐纯 CSS**：`body.settings-view / guide-view / notify-view / watch-view` 任一存在 → `display:flex`；
  `html[data-layout=cinema|tv]` 与 `@media (min-width:961px)` 的 `focus` 一样 `display:none`（那几档视图本来就 `top:0`）。
  `pvViewOpen()` 是同一口径的 JS 镜像（每秒 ticker 只用来刷「剩余 mm:ss」，视图关着一行就退）。
- **四个视图的停靠 top 从 52 让到 144**（`body.xxx-view #xxxScrim:not([hidden]){top:144px}`）＝顶栏 52 + 预览栏 92。
  ⚠️ 改这个数时 `focus`（≥961）那段视图 `top:0` 的覆写**必须同时列上 `notify-view #notifyScrim` 与 `watch-view #watchScrim`**
  （2026-12-28 补：原来只写了 settings / epgGrid，漏的两个会在 focus 档顶上留 144 空带）。
- **宽度档位**：`≤899` 收音量条 → `≤759` 收缩略图 → **`≤640` 整条隐藏**（视图回 `top:0; left:0`）。
  ≤640 那条必须写成 `body.xxx-view .pvbar{display:none}`（或同等更高特异性）才能压过四条 show 规则。
- **「返回播放」不在预览栏里**：四个视图自己的头部已有胶囊（`#settingsClose` / `#gBack` / `#notifyBack` / `#watchBack`），
  紧跟在预览栏下方，预览栏再放一颗就是重复入口。预览栏里 `.pv-back` 必须为 0（`preview-bar.js` 守）。
- **缩略图 =「播放页缩影」（2026-12-28 二改）**：底分两层——网页模式 `<video>` 有帧（`readyState≥2` 且有宽高）→ 离屏 canvas
  居中裁 16:9 取 256×144 JPEG 垫帧，至多 4s 一次；`mpvOn`（App 壳，原生画面在网页层下方，网页拿不到像素）→ **改走原生镜像**
  （下一条）；镜像没启用 / 跨域 taint → 垫深色舞台底
  （`--color-media-backdrop` + 品牌径向光）+ **原色台标水印**（`./logo/tv/` 白图形，经 `ktLocalLogo`；舞台恒暗，浅色主题不能换 `ink/` 墨色版）
  → 没台标再退首字块。面上无论有帧没帧都叠同一套缩影浮层：底部渐变遮罩 + 节目名（`#pvArtProg`，与 `#pvProg` 同文案，无节目 `hidden` 不占位）
  + 3px 进度线 + 左上「直播」胶囊 + 右下 14×14 白圆迷你暂停圆点（随 `.pvbar.is-paused` 换三角；`--color-ink-inv` 底 + `--color-media-backdrop` 图形，两主题一致）。
  `is-idle`（没台在播）时整套浮层收起。只在 `#pvThumb` 上 `setAttribute('src', dataURL)`，不写静态 `src`；`error` / 切台 / `emptied` 都清回舞台底。
- **App 壳 = 原生镜像视图（2026-12-28 A2，实时画面）**：网页不截帧；原生在网页层**下面**另挂一块只读镜像
  `NSView`（`view.rs` 的 `MpvView.mirror`：`attach` 时建好、默认 hidden、`cornerRadius 10 + masksToBounds +
  contentsGravity=resizeAspectFill`），每帧在 `set_surface` 里跟主视频视图写**同一张 IOSurface**（零拷贝、同帧同频）；
  主视图停播 `set_hidden(true)` 时镜像内容退回深色底 `#12151b`（不留上一台残影，洞也不会空着透桌面）。
  链路：`31-sources-ui.js:syncPvNative()` 量 `#pvArt` → `mpvCall('pvrect', {on,l,t,r,b,vw,vh})`（l/t/r/b 与视频 `geometry`
  同一套内缩量，四条边先取整再换算，避免亚像素 rect 算出 1px 差）→ `bridge.rs` op `"pvrect"` → `Player::mirror_place /
  mirror_hide`（`run_on_main_thread`，只改 frame/hidden；tick.log 落 `[pv] 镜像落位 / 镜像收起`）→ 回 `{ok:true}` 后网页才给
  `body` 挂 `pv-native`。**类只在原生确认后挂**：网页端（无 `nativeBridge`）永远不挂，透明洞不会露出来。
  网页让洞（`theme.css` `body.pv-native` 段）：`.pvbar` 背景换成四块色带（上 10 / 下 10 / 左 20 / 右 `calc(100% - 148px)`）
  中间正好留出 `#pvArt` 盒大小（bar 高 92、padding 0 20、128×72 居中），底边线改 `box-shadow: inset 0 -1px 0`（有
  `border-bottom` 时可见高只剩 91，居中缩略图会停在 9.5，洞差 0.5px）；`.pv-art` 透明 + `outline: 6px solid var(--color-surface)`
  环盖四角（方形洞−圆角盒的小三角用 bar 底色补回，观感仍是 r10）；`.pv-thumb` / `.pv-fb` `display:none`。
  浮层（`.pv-shade / .pv-artprog / .pv-artfill / .pv-live / .pv-mini`）是 `.pv-art` 子节点，照旧压在镜像画面上。
  收起时机：视图类名一变 `MutationObserver` 即时、`resize` 同步、1s ticker 兜底（`mpvOn` 掉线 / ≤759 量不到矩形）→ 发 `on:false` 摘类。
  ⚠️ 洞的位置写死在四块色带里：改 `.pvbar` 高度、左右内衬或缩略图尺寸时必须同步改这四处（`preview-bar.js` 的 pvrect 矩形断言
  也钉着 1440×900 下 `l=384,t=62,r=928,b=766`）。`≤759` 那段媒体查询把背景还原成纯色，防类没摘干净时留洞。
- **控件走既有单一出口**：播放键 `$('pause').click()`（禁用态跟 `#pause` 走）；静音 `toggleMute()`；
  音量 `applyVolume(v, true)`（键盘 →/↑ +6、Shift 12、←/↓ −、Home 0、End 100；指针拖动 `setPointerCapture`）。
  `applyVolume → syncPvVol()`、`setPauseUI → is-paused + aria`（`10-mpv-pip.js`），**不要在预览栏里另写一套音量/暂停状态**。
- 闸门：`tools/smoke/preview-bar.js`（已进 `run-web.sh`）；`tools/smoke/guide-workspace.js` 的停靠 top 也钉在 144。

### 画面内的浮层与控件叠放（2026-12-12）

`#screen` 里的元素靠 **z-index 分层 + 绝对定位**排布，没有流可以依赖。右上角是唯一有多枚控件
竞争的位置，次序如下：

| 元素 | z-index | 位置 | 出现时机 |
|---|---|---|---|
| `#streamInfoBtn`（流信息） | 7 | `top:20%; right:20%`，26×26 圆形 | 鼠标在画面里（静置 5s 后隐身） |
| `#streamInfoPop`（面板） | 8 | `top:calc(20% + 34px); right:20%` | 点按钮展开 |
| `#screenChip`（台名角标） | 5 | `top:12; right:12` | **仅全屏**（`body.fs-mode`） |

- **信息按钮与台名角标不再是「同一行的邻居」**（2026-12-12 用户要求挪到「整体图像右上角五分一处」）。
  按钮钉在 20%/20% 后与角标是**斜对角**关系，判据从「间隙 6–12px」换成 **矩形不相交**：
  `stage.js` 的三条断言（不压角标 / 不压控制条 / 四边都在画面内）守的就是这个。
  别再把它挪回 `top/right:10px` —— 那样又变成与角标抢同一行，`right` 得跟着算。
- **`20%` 是百分比不是固定值**：窗口 1280×760 时按钮落在 `(998,144)`，全屏后画面铺满，
  按钮跟着走到新的五分一处。所以断言必须量「距 `#screen` 四边」而不是量绝对坐标。
- **5s 隐身是产品要求，不是装饰**：常驻的按钮盖在画面上就是一块擦不掉的污点。
  `.idle` = `opacity:0` + **`pointer-events:none`**（后者必需：看不见却能被点，表现为
  「画面右上那块点不动、暂停失灵」）。唤醒走 `#screen` 的 mousemove（`siWake()`），
  **不靠按钮自己的 `:hover`** —— 那要求鼠标先精确压到一枚已经看不见的按钮上。
  面板开着时 `siWake` 见到 `siOpen` 就不起计时器，按钮保持常显。
- 这些元素都在 `#screen` 内，点击会冒泡成「点画面 = 暂停」。新增任何画面内控件，**必须**同时
  加进 `screenClickTarget()` 的选择器白名单，并自己 `stopPropagation`。漏了不报错，表现是
  「点一下控件，视频暂停了」。
- 全屏（`fs-mode`）下 `#nowbar` 隐藏，台名改由 `#screenChip` 承载 —— 两个东西来源同一份数据
  （`#now` 的文本），改一处文案要同步另一处。

### 画面内控制条：主次分明 · 大暂停（2026-12-12 五改 → 六改 → 12-15 七改 → 2026-12-28 P02）

```
#pause（主键）                                  52×52 白色实心圆 · 图形 26px · 带投影
#retry / #hqBtn / #pipBtn / #fullscreen（辅键） 36×36 点击区 · 图形 22px
  → 辅键 border:0 / background:transparent / box-shadow:none
  → 只有 hover 才浮出圆形高亮 rgba(255,255,255,.16)
音量：.volwrap 没有壳，只留 36×36 的喇叭键（图形 22px）+ 74px 滑条
```

数值口径在 `web-next/src/theme/theme.css`：`.playbar #pause`（主键，id 选择器特异性 1,2,0，
hover/active 必须一起重写）与 `.playbar .ctl:not(#pause)`（辅键）。`stage.js` 第 2 节按
「主键 / 辅键 / 辅键裸图标」三条分别断言（P02 把七改那套「五键同 40×40 / 24px」推翻了）。

- **主键白圆是 P02 故意给的主次标记**（用户原型 P02 落地）：暂停是唯一 52px 白底深图标、
  带柔和投影的键，一眼能找到「停 / 播」；其余四颗退成 36px 无壳辅键。主键**不适用**下面
  「裸图标」那条，别再拿同一条断言去卡它。

- **分组按语义，不按「谁先写进 DOM」**（2026-12-13 用户要求「重置按钮放在暂停按钮右边」）：
  条子被 `.pb-flex` 弹性空档切成两半 —— 左边是**传输控制**（`#pause` `#retry` + 音量），
  右边是**显示与环境**（`#hqBtn` `#pipBtn` `#fullscreen`）。`#retry` 原本被放在空档右边，
  于是「这一台重来一次」跑到画面最右端、和全屏键做邻居，找起来要横跨整条。
  这次只动了 DOM 顺序，没有新增样式。连带影响：`face-style-now` 记的是按顺序取到的
  元素指纹，顺序一变就有 17 处差异全部落在「第 20 个元素是谁」这类身份错位上 ——
  这是快照基线该重采的信号，不是布局坏了。重采命令：
  `node tools/smoke/face-style.js --face now --write`。

- **画面上不该有框**。`.ctl` 是给浅色面板上的文字按钮用的（1px 边框 + 面板底 + 阴影），
  搬到画面里**辅键**必须把这三条全部抵消。上一版只去掉文字、留着框，五个方框并排贴在画面上
  像一条工具栏 —— 用户原话「还加了个框，更丑了」。`stage.js` 有断言逐键量
  `borderTopWidth / backgroundColor / boxShadow`（辅键三样全归零；主键白圆单独量），就是给这个写的。
- **尺寸两档（P02）**：暂停 52×52 白圆 / 图形 26px；辅键 36×36 / 图形 22px（七改曾统一为
  40×40 / 24px，P02 起改为主次两档）。图标再大就得抬 `.ctl` 高度 → 连带改
  `.now-main` 的 `min-height:34` 与 `#screen` 高度（连锁反应见下条）。
- **传输键用实心字形**：播放是实心三角、暂停是两根圆角实心竖条。小尺寸下（22 / 26px）1.8 描边
  会糊成一团，标准播放器（YouTube / IINA / QuickTime）也都是实心块。
  `ICON_PATHS.play` / `pause` 已改成 `fill="currentColor"` 的单条/双条结构
  （path 上的 fill 会覆盖 `<svg fill="none">`，所以 `icon()` 的包装不用动）。
  图标表的通用纪律（24 网格 / 1.8 描边 / 半描边不得出界）见 §8。
- **画质档位只剩颜色**：`.playbar .ctl.on` = 白色实心药丸 + 深图标（这颗药丸的底恒为白，
  所以文字色写 `rgba(0,0,0,.86)` 而不是 `--color-ink`，后者在深色主题下会白底白图标）；
  `.hq-sharp` = 品牌色。`syncHqButton()` 里**不许再写 textContent / hqLabel** ——
  `#hqLabel` 已不存在，往 36×36 的键里塞两个字会把 22px 图形挤歪。
- **暂停键靠图形表达状态**：`setPauseUI()` 整段重写 `innerHTML` 为 `icon(play|pause, 20)`（20 是
  图形属性里的 viewBox 基准，实际显示尺寸由 CSS `.playbar #pause svg` 的 26px 接管），
  并同步 `aria-label` / `title`（继续 / 暂停）。
- ⚠️ **`pipBtn` 与 `hqBtn` 是有条件隐藏的**：前者按 `hasEmbeddedPlayer`（网页/PWA 没有原生
  悬浮窗），后者在无硬件加速时也隐藏。隐藏键的 rect 是 0×0 —— 量尺寸的断言必须先判
  `offsetParent !== null`，否则「没显示」会被读成「图太小」，那条断言永远红。

### 信息条的四个槽位（2026-12-12）

```
[台名 + 收藏星]  [节目单图标 + 滚动节目名]  [源切换]  [外部播放器]
   now-main              now-prog            src-switch  controls
```

- **条高由 `.now-main` / `.now-prog` 的 `min-height: 34px` 兜住**（34 = `.ctl` 的行高）。
  不设的话，外部播放器没探测到时 `.controls` 是空的，整条会矮 7px，**连带把 `#screen` 撑高 7px** ——
  这个连锁反应在 `face-style` 的 stage 面里会表现为 40 处「位置变了」，很难一眼看出根因。
- **台名右侧的星是按钮不是装饰**：点了走 `favCurrent()`，与菜单收藏、侧栏卡片上的星同一条路径。
  未播放时隐藏（`hidden`），否则台名后面会挂一颗无意义的空心星。
- **走马灯只有两份同文副本 + `translateX(-50%)` 一种写法**：第二份在 `.pt + .pt { display:none }`
  里默认不参与排版，`run` 类加上才显示。时长由 JS 按 40px/s 写入，别在 CSS 里写死。
  这里的 `linear` 是允许的 —— 匀速滚动必须线性，见 §2「动效」的判据（有起止的动作才用 `--ease-out`）。
- **节目单入口 `#epgBtn` 在中块最左**（id 不变：`e` 键、`36-epg-ui` 的 `toggle('on')` 都按 id 找）。
- **外部播放器 `#player` 是图标键**：它的名字只在 `title` / `aria-label` 里。
  ⚠️ 任何 `btn.textContent = ...` 都会清空子节点，图标当场消失 —— 改文案请改 title。

### 频道卡上的三块浮标（2026-12-12，同日二改）

列表形态一张卡上有三样东西叠在台标旁：**直播角标**（右上角）、**收藏星**（右下角）、台标本身。
它们全部绝对定位，**都不参与 `.col` 的排版** —— 一旦参与，卡高就从 53 掉到 45（`.compact` 密度下），
两枚浮标会在同一行叠成团（`17-settings-ui.js:30` 按 `settings.density === 'compact'` 挂 body 类，
卡高是真实变化的设置项，不是测试脚手架）。

```
.chan .live-chip { position:absolute; top:0; right:0; height:19; font-size:12px;
                   border-radius: 0 var(--radius-card-in) 0 var(--radius-btn) }
.chan .fav       { position:absolute; top:19; bottom:0; right:6;
                   margin-block:auto; width:18; height:18 }   /* 星 13，在角标下方那段带里居中 */
.chan .col       { padding-right: 24px }     ← 给浮标让出的通道，否则台名压到星上
body.compact .live-chip { height:16; padding:0 6px }      /* 只压高度不压字号 */
body.compact .fav       { top:16; bottom:0; right:5; width:16; height:16; margin-block:auto }
```

- **「角标」与「胶囊」的区别是圆的哪两个角**（2026-12-12 二改，用户原话「直播标识往上挪，
  可以变成角标」）：四个角全圆 = 浮在卡上的标签；**只圆外上角 + 内下角、另两角为 0、
  top/right 归零** = 长在卡片转角上的角标。外上角必须用 `--radius-card-in`
  （= `--radius-card - 1px` 边框，内边距盒的圆角），否则方角会从卡片轮廓里戳出来。
  ⚠️ 这个派生值**只能是 token，不许各处再写一遍 `calc(--radius-card - 1px)`**：
  改卡片圆角时漏改一处，角标就偏 1px 从轮廓里露出方角 —— 肉眼看得到、快照看不出来。
- **收藏星改成「在角标下方那段带里纵向居中」**（2026-12-12 三改，用户原话「角标下面的收藏
  图标，帮我纵向居中」）。做法是 `top: 19; bottom: 0; margin-block: auto`：
  让它在「角标底边到卡片底边」这段剩余空间里自动分掉上下余量，**不用把卡高 53 抄进公式**，
  紧凑密度（卡高 45）也自动对。不要再写死 `bottom: 3px` —— 那等价于「贴底」，
  而卡高会变（`settings.density`），写死的底距在两种密度下有一个必然偏。
  ⚠️ `absolute + bottom:0` 会**继承性扩散**：网格形态必须显式 `bottom:auto; margin-block:0`
  撤掉它，否则网格里的星被上下拉成一条。
- 判据是 **角标在卡片上半、星在下半、两矩形不相交、角标贴住内边距盒的两个边**
  （实测卡高 53 时角标中心 11 / 星中心 36，`gap=7px`，`top+0 right+0`）。
  居中之后 gap 从 11 收到 7 是**预期变化**，不是回归。
  `chan-card.js` 量的是垂直中心与卡片中点，不是「chipTop < favBottom」——后者是同一侧边距下的恒真式。
- **收藏星是状态标记，不是主动作**（2026-12-12 二改，用户原话「收藏图标变小一点」）：
  尺寸走过一个来回（14 → 16 → **13**）。别再拿「看起来小」当理由放大 —— 卡片本身才是点击区，
  星是卡内的 `@click.stop` 小按钮，图形 13 而容器 18，多出的 2.5px 是**误触缓冲**
  （想点星却切了台，比星小一点糟糕得多）。

- **台标不画框**（2026-12-12 二改）。历史上这里换过三次：`--color-logo-bg`（#101216，
  给整块画面/徽章用的）铺上去 = 一列黑方块 → 换成 `--color-logo-plate` 浅色垫底 + 1px 描边
  → 用户说「那个框框去掉」，于是**背景与描边都归零**，台标直接落在侧栏底上。
  ⚠️ 别再往 `.chan img` 上加 background / border：`chan-card.js` 有一条断言守着
  「无垫底、无描边」。真遇到「白底白字」的台标，按那一个台标补，不要整体加回框。
- **央视长条单独缩一档 + 卫视再降一规格（2026-12-15 三改 / 四改）**：
  - CCTV 原版整幅是 640×320（2:1，带下部频道名），CGTN 是 512×137（3.74:1）——按基准高显示会被
    拉成 84×42 / 84×22.5，比方形卫视抢眼（用户「央视的图标太大」「CGTN 的图标还是很大」）。
  - `ChanLogo.vue` 用 `lib/ink.js:isWideMark`（随包白名单里 `CCTV*` 22 张 + `CGTN` = **23 张**）
    给 `<img>` 绑 `.wide`，`theme.css` 对 `.chan img.wide` 单独钉盒：**列表 60×30 / 紧凑 44×22 /
    网格 68×34**（`object-fit: contain` 把 CGTN 收进同一盒，约 60×16 左对齐；列表 / 紧凑用上下
    margin 5 / 4 补位，与方形台标占位齐平）。
  - 其余台标（31 个省级卫视 + CETV1 + 国学频道）四改后统一降一规格（用户「卫视图标，列表和网格
    两个模式都缩下一个规格吧」）：**列表 40×40（原 46，max-width 72）/ 紧凑 30×30（原 34）/
    网格 48×48（原 56）**。央视 68×34 与卫视 48×48 在网格里面积接近（2312 vs 2304）。
  - 设置→外观的应用图标格**只放缩略图，不再带「经典 / 满屏大鱼 / 像素小丑鱼 / 06×13 夜空」文字**
    （2026-12-15 四改，用户「不用放文字描述，直接放图标就好」）；名字与配色留在 `title` 悬停提示。
  - `tools/test/logo-local.test.js` 钉死了 23 张名单、三条 `.wide` 规则、无 `<span>` 的按钮结构。
- **列表密度只剩「设置 → 外观」一个入口**（2026-12-12 十四改，用户「去掉宽松和紧凑列表图标」）：
  `settings.density`（`normal` / `compact`）由 `17-settings-ui.js:30` 翻译成 `body.compact`，
  卡高 53 → 45。**能力没删，只删了行头那组按钮**——`chan-card.js` 现在守的是两件相反的事：
  `.dbtn` / `.density-row` 计数必须为 0（没删干净会红），并且 `saveSettings({density:'compact'})`
  仍能让卡变矮、还原（连能力一起删了也会红）。
  ⚠️ 不要在组件里直接 toggle body 类：设置项是唯一真源。
  行头文字「频道」13px（原来是 11px 的 uppercase 小标签）。
- **网格形态的取舍不同**：网格里台标必须参与排版（横排塞不下，`40×22` 上对齐、台名走下一行），
  所以网格的星回到右上角（`top:4; right:4`），直播胶囊则**不出现**（在播改由左侧 2px 品牌竖条表示）。
- **右下角计数 `13px` + `tabular-nums`**：数字跳动时宽度不变，否则「显示 40/591」在换台时左右抖。
- **侧栏「分类」标题已删，但锚点节点保留**：`#catTitle` 被 `20-pwa-boot.js:84` 的 `renderView()`
  取（缺了会 warn），所以模板里留一个 `.cat-title-gone { display:none }` 的空节点，不删 id。

### 侧栏到顶、宽度、收起（2026-12-12 四改）

用户要求「左侧边栏到顶，同色系，支持横向拉拽，并引入边栏管理」，方案选的是**收起 / 记忆**。

```
:root { --rail-w: 300px }                       ← 唯一的宽度源
.rail { position:fixed; inset:0 auto 0 0; width:var(--rail-w);
        background:var(--color-surface); padding:0 12px 12px; -webkit-app-region:drag }
.rail-head { height:52px; display:flex; align-items:center;
             justify-content:flex-end; gap:4px }   ← 头顶那排（顶栏同高、贴右缘）
.rail > * { -webkit-app-region: no-drag }
.topbar { margin-left: var(--rail-w); padding: 0 18px }
.layout { margin-left: var(--rail-w) }
body.rail-collapsed { --rail-w: 0px }           ← 收回成 0，不写第二次布局
body.rail-collapsed .rail { display:none }
@media (max-width:960px) { :root { --rail-w: 236px } }
```

- **`--rail-w` 是唯一宽度源，不许在别处出现 300 / 236 这类字面量**。侧栏自己、顶栏的
  `margin-left`、舞台的 `margin-left` 全读它，所以拖拽只要写这一个变量，三处同时跟手。
  抄第二份的那天就会「侧栏变了、顶栏不动」。判据：`topbar.left === rail.right`（`topbar.js`
  与 `rail-manage.js` 各守一条）。
- **到顶之后红绿灯落在侧栏上沿**，所以 `.rail` 的 `padding-top: 50px` 是给 macOS 红绿灯留的，
  顶栏的左内边距从 84 降到 18。**只有收起侧栏时才需要重新躲**：`body.mac.rail-collapsed .topbar
  { padding-left: 84px }`。网页端没有红绿灯，所以那条必须带 `body.mac` 前缀，否则网页版会白留 84。
- **`.rail` 设了 `-webkit-app-region: drag`（整条可拖窗口）就必须给所有直接子节点 `no-drag`**，
  否则按钮点不动、列表滚不动。拖拽条自己也是 `no-drag` —— 它有一段落在顶栏的拖拽区里。
- **宽度上下限 220 / 460，两处数值必须一致**：`14-shell-mobile.js` 的 `railClamp` 在**读**取时
  兜底（手改 localStorage 也拖不出 0 宽），`Sidebar.vue` 在**写**入时收边。不一致的表现是
  「拖到 210 松手、下次启动弹回 220」，看起来像没记住。
- **960 及以下必须撤掉内联 `--rail-w`，不能只写新值**：内联声明在 html 上，优先级高于样式表里
  的任何规则——包括媒体查询。第一版写的是「960 断点用 `:root{--rail-w:236px}`」，结果那个断点
  一次都没生效，700–960 的窗口里侧栏仍是用户上次的 300，舞台被挤窄（`responsive.js` 在 960/700
  两档各多出 8 处差异才暴露）。现在的做法：宽窗口写内联、窄窗口 `removeProperty`，`resize`
  时防抖 120ms 重算。
- **拖拽只预览，松手才落盘**：`pointerdown` 里 `setPointerCapture`（9px 的热区，不捕获的话指针
  一滑出去就收不到 `move`，手感是「拖一下停一下」）→ `pointermove` 写内联变量 → `pointerup`
  才 `saveSettings({ railWidth })`。一次拖几十帧，每帧都写 localStorage 会把它写爆。
  双击拖拽条复位 300。
- **收起与宽度是两个独立状态**：收起不清 `railWidth`，展开回来还是用户拖的那个宽度。
  `rail-manage.js` 用它当「记忆」的判据（刷新后 `collapsed:true` + `railWidth` 仍在）。
- 窄屏（<=640px）`.rail` 回到普通流、宽度 100%、`.topbar/.layout` 的 `margin-left` 归零、
  `.rail-resizer` 隐藏 —— 那一档没有可拖的余地，抽屉才是正解。

#### 侧栏头顶那排：收起键 + 外观键（2026-12-12 五改 / 八改右移）

用户要求「把边栏管理快捷图标放到边栏左侧，并在旁边加上一个浅色/深色的调节图标」，
八改又改成「排在边栏顶部**右侧**」，图标也从人字换成「面板 + 竖分割线」。

- **`.rail-head` 高 52 = `.topbar` 高**，两排图标顶在同一条线上（`rail-manage.js` 判
  `head.bottom === topbar.bottom`）。红绿灯的 50px 空白从 `.rail` 的 `padding-top` 挪进这里，
  所以 `.rail` 的 `padding-top` 现在是 **0** —— 两处都留就是算两次，频道列表白掉 52px。
- **这排按右缘对齐（`justify-content: flex-end`），不要 padding-left 让位**。八改之前靠左，
  为了躲红绿灯写了 `html.native body.mac .rail-head { padding-left: 64px }`；靠右以后红绿灯在
  左上角根本碰不到，那条整体删掉 —— 留着反而在**浏览器里的 Mac 版**白留 64px（浏览器窗口没有
  红绿灯，键会被推到 x=76，左边一片空）。判据在 `rail-manage.js`：外观键右缘 ≈ 侧栏右缘 − 12
  （右内衬），且两颗键都落在栏的右半边（防有人把 `justify-content` 写回去还蒙对右缘）。
  ⚠️ 断言别写死 `flex-end` 字符串：Chrome 把计算值规范成 `flow-end`、WKWebView 仍是
  `flex-end`，同一份 CSS 两个引擎报两个词（真机实测两值都拿到过）。
- **收起键 `#railToggle` 住在侧栏里，回程键 `#railExpand` 住在顶栏左上角**，两者**永不同时可见**。
  这不是冗余：侧栏收起后 `.rail` 整块 `display:none`，里面那颗键跟着消失，没有回程键就是
  「收得起、展不开」的死键。`rail-manage.js` 三个状态各守一条（默认 / 收起后 / 展开后）。
- **两颗键用同一枚 `panel`（面板 + 竖分割线），收起态也用它**。因为两键永不同时出现，不需要靠
  图形区分状态；另画一个「反向人字」只会让人以为是两个不同的按钮。原来的 `collapse`（人字 + 竖条）
  在 17px 下读起来像播放器的「后退」，已被替掉；但**别删它** —— `81-watch-media.js` 的小窗折叠键还在用（14px）。
- **`.brand .rail-expand` 的选择器必须带 `.brand`**：`.iconbtn` 的 `display:grid` 在文件后段，
  同特异性下后者胜，单写 `.rail-expand{display:none}` 会被它压掉 —— 症状是「没收起也看得见回程键」。
- **外观键 `#themeToggle` 的真相是 `document.documentElement.dataset.theme`**，不是
  `settings.theme`（存的是 `system` 时它不是外观，读它会显示反的图标）。四个入口都改这一个属性
  （这颗键 / 设置面板 `seg('setTheme')` / 原生菜单 / 系统外观变化时 `applySettings` 自己重跑），
  所以 `Sidebar.vue` 用 `MutationObserver` 盯 `data-theme`，而不是只听 `settingsChanged`
  —— 后者漏掉系统那次。图标画的是**点下去会变成什么**（浅色时显示月亮），`title` / `aria-label`
  同步写成「切换到深色外观」。
- **侧栏头顶这排落在原生拖动条（顶部 52px、x≥80）的覆盖范围里**，所以
  `76-topbar-hittest.js` 的 `sendHeaderControls` 必须把 `.rail-head button` 一起上报，
  否则两颗键在 App 里是静默死键（网页端一切正常，只有真机点不动）。
- **间距三档**（用户要求「排列过于紧密」）：行内衬 8（图标与计数之间）< 同组相邻 8–10
  （快捷图标之间 / 两个区块之间）< 区块之间 12–16（分类区到「频道」行头 16、列表到页脚 12）。
  控件高度跟着从 34 抬到 36（下拉 / 视图分段 / 快捷图标三者同高，编译器不再对不齐）。
  只动间距与高度，颜色 / 圆角 / 字号一格没动。

#### 侧栏的功能归位（2026-12-12 十二改，十三改补一起看）

用户的原话是「预约/录制搬进边栏、搜索框放到频道下面、AI 与设置放页脚」，落地后侧栏承担六个职能：

| 位置 | 元素 | 说明 |
|---|---|---|
| `.rail-head` | `#railToggle` / `#themeToggle` / `#notifyBtn` + `#notifyBadge` | 三颗 **36×36**，**右缘对齐**，间距 4 |
| `.rail-title-sub` | 「频道」文字 + `#updSourcesBtn` + `#updStatus` | 更新键 24×24，紧跟在文字后面 |
| `.rail-search-row` | `.rail-search`（`#q`）+ `#aiBtn` | 搜索框 + **右侧的 AI 节目管家**（十四改从页脚搬来） |
| `.cat-bar`（分类区） | 收藏 / 最近观看 + 分类下拉 + 视图切换 + `.qbtn[data-guide]` | 节目指南的入口之一（十三改从顶栏搬来） |
| `.foot-row` | `#count` 读数 + `.foot-btns`（2026-12-15 删了最左的 `.brand-logo` 品牌图标） | 页脚第一行 |
| `.foot-btns` | `#watchBtn` + `#settingsBtn` | 两颗 **36×36** 应用级工具键，贴右下角 |

- **页脚只剩两颗：`watchBtn,settingsBtn`**（十四改把 AI 键搬去了搜索框右边）：
  设置在最右（肌肉记忆），一起看在它左边。
- **AI 键的判据是「住哪儿 + 顺序」**（十四改）：`#aiBtn` 必须在 `.rail-search-row` 里、
  排在该行的 `.rail-search` 之后。**不要用几何比较**——网页端 `AI_SUPPORT` 为假时它是
  `hidden`（0×0），量左右关系只会量到一个点。闸门：`aiInSearchRow` + `aiAfterSearch` +
  `aiHiddenOnWeb`（`topbar.js`）。
- **`.rail .iconbtn` 是 36×36，不是全局 32×32**（十四改，用户「边栏按钮可以大一点」）：
  规则挂在 `.rail .iconbtn`（特异性 0,2,0，与文件顺序无关），**只影响侧栏**；
  顶栏 / 控制条仍是 32×32。改尺寸要连 `rail-manage.js` 的 `themeW === 36` 一起改。

- **三颗键的右缘判据**：最右那颗（提醒）右缘 = 侧栏右缘 − 1（`border-right`）− 12（内衬）
  = 287（300 宽时）。加了第三颗键后，原来判「外观键右缘」的断言会红 —— 判据要跟着
  「当前最右的那颗」走（`rail-manage.js` 现在是 `notifyRight`），否则每次加键都要改一次判据。
- **`.rail-title-sub` 用 `justify-content:space-between` + `.rt-lead` 分组**：不再靠
  `margin-left:auto`。原因有两条：① 行头现在有三样东西（文字、更新键、状态角标），
  平铺时状态会被推到最右、更新键悬在中间；② `auto` 外边距的**解析值**（133px 之类）
  会被 `visual-metrics` 的 M2 当成作者写的间距，而它其实是「剩下的空间都归我」。
  ⚠️ 但也**不能**改用 `.density-row{flex:1}`：那组是带 1px 边框的胶囊，`flex:1` 会把它
  从 58 撑到 191。
- **图标尺寸分两级**：行头更新键 **24px**（与宽松/紧凑同族，它属于「这一行」），
  应用级工具键 **32px**（与顶栏、侧栏头顶同族）。写成一个尺寸会让行头那排高低不齐。
- **`#updSourcesBtn` 从页脚搬进行头**，`#updStatus` 跟着搬。旧页脚位置留给 AI 键。
  `spin` 态在 `.upd-btn.spin .ri` 上（旋转的是 SVG 外层，不是按钮）。
- **搜索框搬进侧栏后仍叫 `#q`，id 不许改**：`50-bindings.js` 的 `bindAll()` 第一行就
  `$('q')`，取不到直接抛错、`boot()` 整个不执行（页面全白）。搬动前先确认这条。
- ⚠️ **页脚那组不能用 `v-once`**：Vue bundle 排在所有 `js/` 之前，首帧 `icon()` 还不存在，
  `v-once` 会把「空字符串」永久固化 —— 症状是 AI / 设置两颗键变成空方块（`stage.js` 抓的）。
  静态模板（不引 ref、挂载一次永不 patch）是之前定的规矩，但这组需要「晚到再补一次」。

## 4. 快捷键与菜单

见 docs/architecture.md §3 三步法。网页快捷键说明区块（index.html 快捷键面板）是第四处——**用户可见的快捷键要同步更新文案**。

## 5. 响应式降级（频道行，学自 IPTVnator 规范）

频道行按容器宽度递减降级，但**频道名/当前节目/进度条永不消失**：
- 窄侧栏：依次隐藏 结束时间 → logo → 开始时间
- 实现基准：行高 68px（EPG 启用时）、logo 壳 44×44、文本列 `min-width:0` + 省略号、logo/操作按钮 `flex-shrink:0`

## 6. 桥与日志

- 任何 setup 函数（setupXxx）必须有 try-catch + `jslog` 上报——网页 JS 静默挂掉时这是唯一线索
- 前端调桥：`nativeBridge.postMessage({action:...}).catch(()=>{})`（浏览器/精简版无 nativeBridge，先判空）

## 7. 状态指示与文案

- toast 用于操作反馈（成功/失败都报），失败 toast 必须带原因（`e.message`）
- 时间格式统一 `hm(ts)`（`02-channels.js`，输出 `HH:MM`；需要 `HHMMSS` 串用 `stamp(ts)`）；
  台名规范化统一 `normName()`（数字切台前缀匹配依赖它）
  > 2026-12-08 更正：本节原写作 `timeHM()`，项目里从来没有这个函数——
  > `timeHM` 是录制/预约条目上的**数据字段**（`'19:30'` 这种字符串），不是格式化函数。
  > 照着旧文案找函数会找不到。

## 8. 图标表（`ICON_PATHS`，2026-12-13 十七改补记）

```
web/js/00-core.js
  const ICON_PATHS = { play, pause, …, ai }        ← 全部图标，唯一源
  icon(name, size, title)                          ← 唯一出口
    → <svg class="ico" width=size height=size viewBox="0 0 24 24"
           fill="none" stroke="currentColor" stroke-width="1.8"
           stroke-linecap="round" stroke-linejoin="round">
         [<title>…</title>]  ← title 传了才有，且 aria-hidden="false"
         <path …/>
       </svg>
```

- **一个图标只有一处定义**。`icon()` 是唯一出口，`00-core.js` 之外**不许出现路径字符串**；
  Vue 模板写 `v-html="ico('ai', 18)"`（`ico` 是 setup 里给全局 `icon()` 接的那层，
  原因见 `docs/B-MIGRATION.md`：模板里直接写 `icon(...)` 会被编译成 `_ctx.icon` → is not a function）。
  `tools/test/icons.lint.js` 只查「字符不许当图标」，**不查路径重复** —— 这条靠 review。
- **三条几何约束，缺一条就会在某个尺寸下糊掉或被裁**：
  1. **24×24 网格**（`viewBox="0 0 24 24"` 由 `icon()` 写死，路径不许自带 transform / 偏移）；
  2. **描边 1.8**（`icon()` 写死，路径上不许再写 `stroke-width`）；
  3. **半描边 0.9 必须落在网格内**：`minX − 0.9 ≥ 0` 且 `maxX + 0.9 ≤ 24`（Y 同理）。
     描边以路径为中线向内外各占 0.9，路径贴着 0 或 24 就等于**半个描边被画布裁掉**。
     十七改的 07 号大星就是踩这条：半径加到 9.0 后左尖在 `x=0.7`，扣 0.9 得 `−0.2`，
     18px 下看着像缺了一角；中心右移到 `10.3` 才合规（右尖 19.2 仍在界内）。
- **用 `<path>`，不用 `<text>`**。SVG 文字吃字体与字号：18px 下 Chrome 与 WKWebView
  的落点差半像素（`-apple-system` 在 Chrome 上根本不命中 SF）。path 是几何，两边逐像素相同。
- **实心键在 path 上写 `fill="currentColor"`**：path 的 `fill` 会覆盖 `<svg fill="none">`，
  所以 `icon()` 的包装不用改（`play` / `pause` 就是这么做的，20px 下 1.8 描边会糊成一团）。
- ⚠️ **改一个图标的节点数 = 重采图标所在那一面的基线**。`face-style` 的差异是按文档序编号的
  （`#86:button.chan`），少一个 `<path>` 后面全体前移一位，会报几百处「差异」而实际几何逐字段
  相同。十七改从 3 条 path 变 2 条，`--face rail` 报 350 处；逐条核对后确认**只有第 0 个字段
  （序号）变**，`--write` 重采正确（432/433 元素，各减 1）。
- **图标键的 ID 与可访问名不许动**：`#aiBtn` 由 `70-epg-ai.js` 摘 `hidden`，改 id 就是死键；
  只有图标没有文字的键必须有 `title` + `aria-label`（`stage.js` / `sidebar.js` 有断言）。

### 案例：AI 管家键的三次演变（`#aiBtn`）

| 版本 | 图形 | 为什么换 |
|---|---|---|
| 初版 | 机器人方块 | 与「设置 / 刷源」那些线性键不同族，看着像外来图标 |
| 十二改 | 「AI」两个字母的线条 | 语义最直白，但字母在两个尺寸下笔画粗细不一，18px 时 `A` 的斜笔挤成一团 |
| 十七改 | 双星（大星 + 右上小星） | 星芒是现在最通行的 AI/生成标记；几何构形，18/24/48px 三档同形 |

- 候选过程留档：**20 选**在 `docs/audit/ai-icon-candidates.html`，**50 变体**在
  `docs/audit/ai-icon-50.html`（路径表 `docs/audit/ai-icon-50.json`，页面暴露 `window.__ICONS`）。
  两组都带真实侧栏预览（300px）与 18/24/48px 三尺寸对照 —— 图标好不好看只能人拍板，
  所以交付的是「能点的选项」而不是一段描述。
- 当前值是 07 号「撑满大星」：`ICON_PATHS.ai` 那条注释里记着半径上限，**别再加 `r`**。

## 9. 应用自更新：进度必须显形（2026-12-13 十八改 / 2026-12-12 二十改换成对话框）

```
原生 AppUpdate.install(onProgress:)
  .download  done / total 字节（total < 0 = 服务端没给 Content-Length）
  .unzip     没有逐块进度（unzip 是黑盒进程）
  .swap      立刻换包重启
        ↓ pushUpdateProgress（节流后过 IPC）
  window.__upd(stage, done, total)        window.__updErr(msg)

四处显示（18-app-update.js）
  ① #updDlg            更新进度对话框（主载体，C 版「步骤式」）
                       三步 检查 → 下载 → 安装 + 百分比 + 明细 + 一行说明
  ② #updStrip          顶栏下沿 2px 条，**只在对话框收起后**出现
  ③ #setCheckUpdate    设置 → 关于那颗按钮：「下载中 42%」
  ④ #aboutVersionDetail 「44.0 MB / 104.0 MB · 3.2 MB/s」
```

- **为什么从 2px 条换成对话框**（二十改）。条只能表达「在动」，表达不了「在哪一步」。
  这个流程有四段：download（有比例）、download 但服务端没给长度、unzip（黑盒）、swap（替换）。
  后三段里条要么卡在 100%、要么空着不动 —— 那正是「看着像卡死」的来源。三步条 + 说明文字
  才能说清「下载完了，现在在解压」。四版原型与取舍见 `docs/proto/update.html`。
- **阶段映射**（`updDlgPaint(stage, …)`，改之前先想清楚百分比还成不成立）：

  | 回调 | `data-stage` | 步骤 | 百分比 |
  |---|---|---|---|
  | `download`（total > 0） | `download` | ② 下载 cur | 真实比例，条按比例走 |
  | `download`（total < 0） | `unknown` | ② 下载 cur | 显示「—」，条切成流动高光（`updSweep`） |
  | `unzip` | `unzip` | ③ 安装 cur | 「100%」但降成次级色 —— 它不再扮演进度 |
  | `swap` | `swap` | 三步全 done、无 cur | 同上 |
  | `__updErr` | `error` | 保持原样 | 不画条；标题「更新失败」+ 原因 + 重试 / 关闭 |

- **不放「取消」**。`src-tauri/src/updater.rs`（Swift 壳时期为 `Updater.swift`）的 `install` 每次先删掉半包重下，原生没有中止入口。
  摆一颗按不动的键比没有更糟；收起按钮是「在后台继续」，不是取消。
- **不给解压造百分比**。`unzip` 没有逐块回调；条按「下载已完成」填满 + 文字说明，
  百分比降色。造一条来回滚的确定百分比，比不确定态更像卡住。
- **总量未知就别装出百分比**。`total < 0`（chunked）时按钮只写「下载中…」、对话框显示「—」、
  条走不确定动画。写死的 0% 或乱跳的百分比比不显示更糟。同理：速度只在拿得到总量时显示。
- **两个进度入口不同时出现**。对话框在时顶栏条必须收着（`updDlgShow()` 会 `updStripHide()`）。
  两个数字不一致比只有一个数字更让人怀疑。
- **失败必须弹出来并带原因**。`window.__updErr(msg)` 复位按钮与详情行（可能是「检查更新」，
  也可能是「升级到 v1.9.6」—— 写死任何一个都会说谎），**重新打开对话框**进 `error` 态，
  并 toast 出原因。只飘一个 4 秒 toast，人不在屏幕前就彻底错过了。
  失败态说明写「重试会重新下载整个安装包」——原生没有断点续传，这条不许写成「接着下」。
- **不加遮罩**。更新期间直播还在放、频道列表还要能点，一层灰会让人以为 App 被锁住了。
  对话框是 `position:fixed` 的独立节点（`left/top 50%` + `translate(-50%,-50%)`），不占布局。
- **状态必须写在用户看得见的地方**。老实现把「更新中，即将重启…」写在 `#checkupd` 上，
  而它在 `index.html` 的 `<div hidden>` 里 —— 整套「检查更新」的用户可见反馈等于零。
  `#checkupd` 只是**隐藏的状态载体**（菜单 / 命令 / 自检都转发到它），所以任何文案都要
  同时写 `#setCheckUpdate`（唯一入口 `setUpdateText()`，别再各写各的）。
- **顶栏条不进顶栏**。`topbar.js` 断言 `<header class="topbar">` 只有一个子节点（`.brand`），
  `data-tauri-drag-region` 拖动区又贴着顶栏。所以 `#updStrip` 是 `position:fixed` 的独立节点
  （`top:52px`）：不占布局、不属顶栏、任何面的几何基线都不动。
- **`#updDlg` 的 display 只能挂在 `:not([hidden])` 上**。裸 id 的 (1,0,0) 压过 `[hidden]` 的
  (0,1,0)，就是 v1.9.5 修的「属性变了、画面没变」。它已进 `drawer-hidden.js` 的名单，
  那条闸门会先删掉全局兜底再断言。
- **节流是正确性不是优化**。delegate 每收一块数据回调一次，每次都要过 WebKit IPC 落主线程；
  不节流的后果是主线程被自己的进度更新压住、**下载反而变慢**。判据：百分点变了，
  或距上次 ≥250ms（小文件也能立刻看到动）。节流状态只在主线程读写。
- **下载用 `downloadTask` 不用 `data(for:)`**：前者能报进度、边下边写盘；后者整包进内存
  （峰值 = 包体大小，60–100 MB）。

### 闸门

- `tools/smoke/app-update.js`（紧跟 `health.js`）：注入 `__upd` 三段 + `__updErr`，断言
  对话框弹出 / 收起后顶栏条接手 / 条宽 / 按钮文案 / 详情行 / 失败复位 / toast。
  **自证过会红**：把 `setUpdateText` 改回只写 `#checkupd`，4 条立刻红。
- `tools/smoke/update-dialog.js`（二十改新增，31 条）：阶段映射逐段验（`data-stage`、步骤 cur/done、
  百分比降色、不确定动画在跑）、几何（宽 420 / 水平居中 / 不遮满屏）、「没有任何取消键」、
  失败态必须弹出且给重试 / 关闭、收起与关闭后两处入口的状态。
- `tools/smoke/drawer-hidden.js`：`#updDlg` 与五个抽屉同列，验「删掉全局 `[hidden]` 兜底
  之后仍藏得住」。

## 10. 布局变体：把「骨架」抽成第三根轴（2026-12-12）

原来说「换个样子」只有两根轴：`data-theme`（明暗）与 `data-skin`（皮肤）——两者都只换**颜色**。
新增 `data-layout`（`classic` | `cinema`）换的是**几何**，三根轴正交：2 布局 × 2 明暗 × 5 皮肤。

**`classic` 的 CSS 一条都不写。** 主题层（`web/patch-layouts.css`）里所有规则都以
`html[data-layout=cinema]` 开头，所以「不选影院」＝一个像素都不动，也不需要给默认形态写兜底。
这是能边跑边加变体的前提：新变体不许改默认形态的规则，只许加自己的前缀段。

### 六个只能这么做的地方（每条都踩过）

1. **`layout` 归一化必须写回 `settings`**，不能只在渲染层兜。只在渲染层兜的症状是：面板高亮对了、
   画面也对了，但旧配置里那个不存在的档位每次启动都要再兜一次 —— 而写配置的地方会把它原样存回去。
2. **`--rail-w` 覆盖不了。** `applyRailState()` 用**内联样式**写在 `<html>` 上，优先级压过任何
   样式表规则。要「侧栏不占位」只能把**消费方**归零（`.topbar` / `.layout` 的 `margin-left`）。
   症状：写 `.rail{--rail-w:0}` 毫无反应，还得怀疑人生。
3. **自定义属性不能自引用。** `--x: color-mix(in srgb, … var(--x) …)` 是环 → 计算期无效值 →
   读它的整条声明作废，**且不报错**。要混就得两级：`--g-x: var(--x)` 先抄基础值，再拿 `--g-x` 去混。
   症状：整块卡片颜色消失。
4. **`.screen video` 的黑边是 `background` 画的**（`background: var(--color-bg-deep)` 铺满元素，
   `object-fit: contain` 只是把画面缩进中间）。要铺满必须把 background 清成 `0 0`，
   改 `object-fit` 没用。
5. **`.rail` 是 Vue 挂载点**，往里塞节点会被下一次 patch 抹掉。挂在画面上的图标轨必须是 `.rail`
   的**兄弟节点**，按钮点击用 `.click()` 转发给原节点，别复制逻辑。
6. **强制深色只改 `dataset.theme`，不动 `settings.theme`**，否则用户退出影院回不到原来的明暗。
   顺带：「明暗」整行在影院里要 `hidden`，而 `.row` 是 `display:flex` —— 必须补
   `.row[hidden]{display:none}`，否则 hidden 属性形同虚设。同理 `.seg button:disabled` 要显式给
   降级外观，灰掉但看着还能点等于没灰。

### 闸门

- 本仓库：`bash tools/smoke/run-web.sh` 23 项。主题行是**结构增量**，`drawers.json` 与
  `face-style-drawers.json` 需随功能变更重采（`--write`）；重采前先比对节点数，确认只是新增
  `#setLayout` / `#setLayoutNote` 与它们的容器，没有节点被删 —— 否则就是回归被基线吃掉了。
- 几何矩阵（20 组合 × 8 视口）、切换链（面板点击 → 属性 → 几何 → 持久化）、图标轨 8 项转发，
  本轮跑在工作区 `kt/` 的脚本里（`ktaudit.js` / `kthemeswitch.js` / `krailbar.js`），尚未移植进
  `tools/smoke/`。移植是下一步，别以为 `run-web.sh` 全绿就等于变体级几何也被守着。

## 11. 主题变体（focus / cinema）与 TV 主题（2026-12-17 落地；卡片 card 同日移除）

`data-layout` 现在有四档：`classic`（缺省）/ `focus`（深色）/ `cinema`（影院）/ `tv`（十尺大预览台）。
**05 卡片（`card`）已于 2026-12-17 按用户要求整体移除**（「把卡片主题删掉，包含相关的代码文件（不要影响其他主题）」）：
`LAYOUTS` 去掉 `'card'`、主题行按钮改成四档、`theme.css` 的 CARD WALL 整段与所有 `:is(…,[data-layout=card])`
组合选择器里的 `card` 都被清掉（`grep data-layout=card` 在 theme.css / b-theme.css 应为 0）。旧存储里留着
`'card'`（或更早的 `'ambient'`）由 `01-settings.js` 的 `if (LAYOUTS.indexOf(settings.layout) < 0) settings.layout = 'classic'`
归一落回 `classic`。**`classic` 的 CSS 一条都不写** 这条规矩同样适用于 tv：新增的 TV 段全部
以 `html[data-layout=tv]` 开头，包在 `@media (min-width: 961px)` 里，放在 `web-next/src/theme/theme.css`
最末尾的「10 TV 模式」段（改完 `cd web-next && npm run build:all`，只动 theme.css 时 `build:theme` 也行）。

**TV 是什么**：首页 T03（左列 5 张开大卡 + 右预览窗，预览窗里就是 `#screen` 真画面 + `.tv-pv-hit`
信息覆层），播放态全屏铺满 + HUD，播放中 ↑↓ 直接切上一台/下一台（不弹抽屉），回车 / ←→ 才呼出左侧毛玻璃换台抽屉
（V2 同列版：抽屉里就是 T03 左列那一列，右上「即将切换」浮卡、右下当前台胶囊）。三态由 `body.tv-home / tv-play / tv-switch`
+ `#tvRoot.tv-mode-home / play / switch` 切显示。

### 十七条只能这么做的地方（每条都踩过或验过）

1. **新增变体要同时改四处**，漏一处就「半生效」：`web/js/01-settings.js` 的 `LAYOUTS`（白名单，
   不在里面会被归一成 classic）；`web/js/17-settings-ui.js` 的 `darkOnly`（强制深色）+ 主题行
   按钮数组与说明文案；`web/index.html` 的脚本序（`19b-tv-mode.js` 排在 `19a-layout-themes.js` 后、
   `01-settings.js` 与 `17-settings-ui.js` 之间靠全局词法作用域可见）；`web/js/99-boot.js` 里
   `boot()` 之后用 `typeof initTvMode === 'function'` 守卫调用。
2. **19b 不许引用 51-keys / 99-boot 的任何符号**（耦合 DAG：`51→19b`、`99→19b` 只能单向）。
   反向调用一律 `typeof tvKey === 'function' && tvKey(key)` 这种守卫式，否则 `coupling.js` 立刻报双向依赖对。
3. **键位必须在捕获阶段先手（`tvOnKeydown`, capture=true）**。踩过的坑：`50-bindings.js` 的 Esc
   监听（关抽屉/设置视图）和 `handleShortcut` 同挂 document、按注册序跑；等冒泡到 `handleShortcut`
   时 Esc 已经把设置视图关了，再被 `tvKey` 当成「TV 返回」→ 在设置里点完 TV 按 Esc 直接把主题退了。
   现在的分层：设置视图开着 → 只放行 Esc（stopPropagation 后 `closeTopDrawer()`）；其它抽屉开着
   （`anyDrawerOpen()`）→ TV 一律不碰；其余遥控五键在捕获阶段消费并 stopPropagation。
   `tvKey()` 里仍保留 `settings-view` 守卫，因为原生 `__nemoKey` 路径不走捕获监听。
4. **HUD 鼠标唤醒监听必须挂 `window`**，不能挂 `#tvRoot`：它是 `pointer-events:none`（只有卡片等
   子元素自己开了 auto），指针事件到不了它，挂上去永远不触发（实测 HUD 淡出后动鼠标不回来）。
5. **`.stage` 的 12px 边要等权重压回**：基础版式那条 `html:not([data-layout=cinema]) body:not(.fs-mode) .stage`
   权重 (0,3,2)，`html[data-layout=tv] .stage` 只有 (0,2,1)，写了也不生效 → `#screen` 三态 margin
   被再内缩 12px（首页预览窗与 `.tv-pv-hit` 错开、播放态贴不满边）。要用
   `html[data-layout=tv] body:not(.fs-mode) .stage { padding: 0 }` + `.stage::before { display:none }`
   把外墙底纹一并关掉。
6. **预览窗就是 `#screen` 本身**（靠 `.screen` 的三态 margin）；`10a-video-geometry.js` 的
   `ResizeObserver(#screen)` 会自动把新矩形发布给原生 mpv —— 所以 TV 段里绝不要给 `#screen` 写
   `transform`/`filter` 或改 `position`（会绕开几何上报），只动 margin / border-radius / box-shadow。
   `.tv-pv-hit` 用同一组 `--tv-pv-l/t/r/b` 绝对同框覆盖在 `#screen` 上。
7. **所有尺寸走 `--tv-u`**：`--tv-u: min(100vw / 1400, 100vh / 788)`（原型 1400×788 坐标系 1px），
   尺寸一律 `calc(N * var(--tv-u))`；行高用「百分比高度」(`--tv-col-w`、`--tv-list-gap` 等) 保证 5 张卡
   恰好一屏。**`tokens.lint` 只认字面量 px**：`font-size` 只能取 11/12/13/14/15/17/18/22px 或
   `var()`/`calc()`，所以字级走 `--tv-fs-*` 令牌（`calc(N * var(--tv-u))` 不会被字面量匹配拦）；
   圆角同理只许 10/14/16px 或 `var()`/`calc()`；`transition/animation` 时长只许 `var(--dur-*)`、
   曲线只许 `var(--ease-out)`，`tvPulse 1.6s infinite` 靠 infinite 豁免；颜色只用令牌与 `color-mix`，无裸 hex。
   `--tv-lc`（台标哈希色）必须在令牌块里给兜底定义，否则 `tokens.lint` 报未定义 `var(--x)`。
8. **`EV.sourcesReloaded` 不许订阅**：`layer-probe.js` 硬卡「三个事实事件各 1 个订阅者」（`sourcesReloaded`
   恰 1 个）。列表源变脸（收藏/分类/停用源）由 `tvTick` 每秒对一次行签名、变了整屏重建并尽量保住焦点；
   `EV.channelChanged`（刷新当前台高亮/预览）与 `EV.epgUpdated`（刷节目进度）可以订阅。
9. **退出 TV 回「进来之前的主题」**：`MutationObserver(data-layout, oldValue)` 记 `TV.prev`，首页 Esc
   先弹「退出 TV 模式？」确认框（`TV.ovl = 'exit'`，默认焦点「否」防误退；←→ 选 否/是、回车确认、
   Esc 留下），选「是」才走 `tvExit()` → `saveSettings({ layout: back })`；从 localStorage 冷启动直接进 tv
   时没有 oldValue，兜底 `'classic'`（原生）。强制深色只改 `dataset.theme`，不动 `settings.theme`；设置里
   「明暗」整行 `hidden`（`updateThemeAvailability` 的 `darkOnly` 数组要含 `'tv'`）。
10. **窄窗降级**：`window.innerWidth > 960` 才 `tvActivate`，≤960 时 TV 层 `hidden` 并摘掉 `body.tv-*`
    类（虽然 CSS 媒体查询本来就把它关在 ≥961 里，但 `#tvRoot` 的 fixed 层不摘会盖住原生界面）。
11. **主题行按钮数变了要重采 `tools/test/fixtures/drawers.json`**（`node tools/smoke/drawers-shape.js <BASE> --write`）：
    重采前先看 diff，确认只是按钮增删与说明文案，没有别的节点漂移。2026-12-17 删卡片那次的 diff 只该有
    三处：主题行说明少了「卡片＝频道墙；」、删掉 `{"tag":"button","text":"卡片"}`、以及并行会话改的
    「功能一览」文案（经 `build:all` 进 `b-drawers.js`）；`layout-themes.js` 里主题行断言已改回四档
    `classic:原生,focus:深色,cinema:影院,tv:TV`。
12. **首页与换台抽屉里按 ← 弹「分组」浮层**（`TV.gopen`，宿主 `tv-switch` 与 `tv-home` 两态）：分组序列直接吃 `railParts()`
    的 `quick.concat(cats)`（收藏 / 最近观看 / 各分类 / 全部频道），不另起一套；切换复用侧栏 `pickCat` 的
    同一条路 `stateW.activeCat(val)` + `renderList()`，列表吃新的 `state.visibleRows`，**切完必须重算
    `TV.rows`、`TV.rowSig = tvRowSig(TV.rows)`、把 `TV.foc` 落回当前台或 0**，否则 `tvTick` 的每秒行签名对账
    会把列表当「外部变脸」整屏重建（丢焦点）；首页宿主还要 `tvZapSoon()` 让预览窗跟着切到新组焦点台。
    键位层级（2026-12-17 二改，用户反馈）：`home` 左列与预览窗（`zone=pv`）按 `←` 都开分组、预览窗的
    「回左列」改由 `Esc`；`play` 的 `↑`/`↓` 直接切上一台/下一台（`tvZapPlay`，到头只 OSD 提示不绕回）、
    回车 / `←→` 才呼出换台抽屉；`switch` 无浮层时 `←` 开分组、`→`/`Esc` 关抽屉；浮层开着时 `↑↓` 选组、
    回车切换、`←`/`Esc` 只关浮层不关抽屉。`tvSetMode` / `tvOpenSwitch` / `tvActivate` 离开 switch 一律清 `gopen`。
    浮层几何：抽屉版 `left = --tv-col-w + 12u`、首页版 `html[data-layout=tv] body.tv-home .tv-grp { left: var(--tv-pv-l); top: var(--tv-pv-t) }`
    （贴预览窗左缘，见第 17 条）；宽 `330u`、`max-width` 保证不压右上「即将切换」浮卡（`grpRect.x + grpRect.w <= peek.x`）、
    `z-index:3`、`pointer-events:auto`；底部键位提示的 `kbd` 走 `.tv-grp-ft kbd`（与 `.tv-hint kbd` 同一套令牌字级）。
    `tvOnOver` / `tvOnClick` 在 `gopen` 时**只认浮层行**、底下的卡片不跟手（首页卡片跟手会触发预览切台）。

13. **退出确认框（`TV.ovl = 'exit'`）与主题面板（`TV.ovl = 'theme'`）挂 `#tvRoot > #tvOvl`，不进
    `#tvStage`**：`tvRender()` 会整屏重建舞台，浮层若在舞台里会被冲掉。浮层开着时 `tvInput` 在模式分支
    **之前**先消费按键（`theme` / `exit` 各一段），底下的列表/抽屉不动；`tvOnClick` / `tvOnOver` 也先判
    浮层（点暗幕空白关浮层，不穿透到卡片）；`tvDeactivate` / `tvActivate` 清 `TV.ovl`。确认框焦点顺序
    `[否, 是]`、默认 `0`（否），Esc = 否；主题面板焦点默认落在当前档（`data-layout` 在 `TV_THEMES` 里的下标）、
    ↑↓ 循环、回车走 `tvApplyTheme` —— 与设置面板主题行同一条路 `saveSettings({ layout })` → `applySettings`
    → `dataset.layout` → 本文件的 `MutationObserver` 自动卸下 TV 层；选当前档（TV 自己）只关面板 + OSD。
14. **M 键进 TV 键位表**（`tvMapKey`: `'m'`/`'M'` → `'theme'`），`tvKey` 与捕获监听 `tvOnKeydown` 都会消费它：
    非 TV 模式下 `m` 仍是静音（`tvKey` 在 `!TV.active` 时返回 false）；原生裸键表 `src-tauri/src/hotkeys.rs`
    已含 `46 => "m"`，`__nemoKey('m')` → `handleShortcut` 最前面的 `tvKey` 能接住，不用改 Rust。设置视图
    开着时 `m` 照旧放行（`settings-view` 守卫在 `tvMapKey` 之前返回 false）。主题面板行/按钮的键位行用
    `.tv-panel-ft kbd`（与 `.tv-hint kbd` 同一套令牌字级），面板几何用 `--tv-u` 与 `--tv-fs-*`、时长走
    `var(--dur-*)`。

15. **原生壳里 TV 的 body 必须保持透明**：`html.native` 时 mpv 视图垫在网页**下面**，`body` 一旦刷不透明底色
    就把画面整块盖死（2026-12-17 真机踩坑：TV 首页预览窗与播放态都「看不到画面」，而 headless 里 `<video>` 在
    DOM 内所以测不出来）。TV 段那条底色只能写 `html[data-layout=tv]:not(.native) body { background: var(--color-bg) }`；
    原生壳保持 `html.native body { background: transparent }`，画面四周由 `.screen` 的 `0 0 0 100vmax var(--color-bg)`
    spread 阴影画回（首页预览态非焦点 + 焦点两条规则都靠它；播放态 `#screen` 满窗，spread 落在窗外）。
    自检法：DevTools 里加 `html.native` 后 `getComputedStyle(document.body).backgroundColor` 在 tv 下必须是
    `rgba(0, 0, 0, 0)`；真机日志 `grep 首帧已上屏` 应看到 `frame=(568,72 814x742)`（预览窗）而不是永远 `(0,0 1440x900)`。
16. **原生壳的 Esc 只经 `window.__nemoKey` 进来，必须转给 `tvKey`**：`hotkeys.rs` 的裸键表吞掉 Escape 后
    只调 `__nemoKey('Escape')`，网页 keydown 到不了；`50-bindings.js` 那个分支原先只做「流信息 → 抽屉 → 退全屏」，
    没接 tvKey → 真机上 TV 里 Esc 完全没反应（换台/首页/主题面板/分组浮层/退出确认都按不动）。现在顺序是
    `siOpen → closeTopDrawer() → tvKey('Escape') → isFsMode()`，与网页捕获监听的层级一致。**冒烟第 10 组专门用
    `window.__nemoKey(...)` 走原生路径**（Enter 不在裸键表里，仍走 keydown；方向键 / Esc / M 走 `__nemoKey`）。
17. **键位契约 2026-12-17 二改（用户反馈两条）**：① 全屏（`play`）按 `↑`/`↓` 不再弹换台界面，直接切上一台 /
    下一台（`tvZapPlay(dir)`：`TV.rows` 里按 `tvCurIndex() ± 1` 夹紧，不绕回；`TV.foc = ni`、`playChannel`、
    OSD「已切到 X」、`tvPaintHud` 刷新 HUD；`ok` / `←` / `→` 仍 `tvOpenSwitch()`）；② 预览模式（首页大预览台，
    `tv-home`，左列与 `zone=pv` 预览窗都算）按 `←` 弹出分组浮层——原先左列 `←` 是空键、预览窗 `←` 只回左列，
    现在 `#tvGrp` 在 `tvHomeHTML` 里也有一份（`.tv-grp` 按 `body.tv-home` 挪到 `--tv-pv-l/--tv-pv-t`），
    预览窗「回左列」改由 `Esc` 承担（`back → tvFocus(foc,'list')`，不会弹退出确认框）。文案同步：首页提示条加
    `← 分组`、预览信息层加 `← 分组` chip、HUD 提示改 `↑↓ 换台 · 回车 换台列表`；文档（用户手册、测试用例、
    validation-map）一起改。**页面里任何地方再改 TV 键位，这四处必须一起改**：`tvInput` 分层、`tvMapKey`、
    两份 HTML 提示文案、冒烟 `tools/smoke/tv-mode.js`。

### 闸门

- `node tools/smoke/tv-mode.js <BASE>`（79 条，已进 `tools/smoke/run-web.sh`，紧跟 `layout-themes`）：
  设置里点 TV → 强制深色 + 明暗行隐藏 → 设置视图 Esc 只关设置；首页预览窗与 `.tv-pv-hit` 同框、
  左列卡片数 = 当前分组 visibleRows（默认组「央视频」24 台，原先写死 30 的那条随分组频道数变化改成对账式）、
  真实 EPG 文本（先等焦点台有正在播节目再断言，EPG 是远程 XMLTV、到达时间不定）；首页左列 `←` 弹分组浮层（当前组带「当前」、Esc 只关浮层不弹退出框）、
  `↓` 防抖真切台（`state.current` 同步）、`→` 上预览窗、预览窗 `←` 同样弹分组（再 `←` 关浮层、`Esc` 回左列）；
  回车铺满整窗、HUD 3.2s 淡出 + 鼠标唤醒；**全屏 `↓`/`↑` 直接切下一台/上一台（不弹抽屉、OSD「已切到 X」）**，
  回车呼出换台抽屉（贴左通高、宽≈`--tv-col-w`、右上浮卡、右下胶囊）、`↓` 浮卡变「即将切换」、回车切台 + OSD；
  播放态 Esc → 首页（不弹框），首页 Esc → 退出确认框（否/是、默认「否」、Esc 留下、选「否」留 TV、选「是」退出回
  classic 并写回存储）——**冷启动兜底是 `'classic'` 不是 card**；刷新从 localStorage 恢复；≤960 隐藏 / >960 恢复；
  第 8 组 = 换台抽屉里的分组浮层：`←` 弹出且行数 ≥4、当前分组带「当前」且焦点落在它、浮层不压浮卡、
  ↑↓ 选到「全部频道」回车 → `activeCat===''`、`visibleRows` 与卡片数一致、抽屉标题变「全部频道」、
  OSD「分组：全部频道」、浮层里 `←`/`Esc` 只关浮层不关抽屉；
  第 9 组 = 主题面板：播放态按 `M` 弹四档（原生 / 深色 / 影院 / TV，当前档标「当前」且焦点在它）、
  ↑ 选「影院」、Esc 只关面板、再按 M 焦点回当前档、回车切「影院」→ `data-layout=cinema` 且 TV 层卸下
  并写回存储；选当前「TV」只关面板 + OSD「已经是」；鼠标点「深色」行 → `focus` 并写回存储；
  第 10 组 = 原生裸键路径（`window.__nemoKey`）：`ArrowDown` 挪焦点、首页 `Escape` 弹确认框、确认框里 `Escape`
  留下、首页 `ArrowLeft` 弹分组浮层、分组里 `Escape` 只关浮层、回车进播放（keydown）、播放 `Escape` 回首页、
  播放 `ArrowDown` 直接切下一台（不弹抽屉）、回车（keydown）呼出换台抽屉、`Escape` 回播放、`m` 弹主题面板、
  `Escape` 只关面板；第 11 组 = 首页大预览台里换分组：`←` 弹浮层、回车切「全部频道」留在首页 + 列表/卡片数一致 + OSD；
  pageerror 0。
- `node tools/smoke/layout-themes.js <BASE>`：三个老主题（classic / focus / cinema）无回归 + 主题行四档按钮。
- `bash tools/test/run.sh`：169 项单测 + coupling（0 对双向）+ fn-coupling + 菜单接线 + 四道词汇表闸门。
- 真机（Tauri 壳）已验（2026-12-17）：日志 `[geom] 内缩 l568 t86 r58 b72`（首页预览窗）+ `首帧已上屏 frame=(568,72 814x742)`
  → TV 首页预览窗出画面；播放态 `frame=(0,0 1440x900)` 满窗；Esc / M / 方向键经 `__nemoKey` 全部生效。
  上述两条原生专属坑（第 15/16 条）都是这次真机才暴露的，改动这两块后务必再开真包看一眼。
