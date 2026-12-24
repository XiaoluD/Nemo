---
version: 1.2
name: Nemo Design System
description: 小丑鱼（网络电视直播）的产品化设计系统。播放器是唯一主角；浅色默认（Apple 风格）、深色可选、可跟随系统；5 套皮肤（默认 / 石墨 / 宣纸 / 青瓷 / 靛蓝）× 2 明暗 = 10 组，10 组 × 22 条对比度全部通过。
---

# 小丑鱼 Nemo · 设计规范系统 v1.2

> 状态：v1.2（2026-12-20）· 与 `web-next/src/theme/theme.css` 逐值对齐（基准 Nemo v2.1.4 `db6f65c` + 2026-12-20 色板校准与状态淡底 token；v1.1 基准为 v2.1.4 / `db6f65c`，v1.0 为 v2.1.2 / `ba40f48`；v1.2 只动色板三处 + 新增三个派生 token，规则与图标未变）
> 事实源：本文件（规则 / 标尺 / 判据 / 治理）+ `web-next/src/theme/theme.css`（色板与图标实际值）；配套审计脚本与交互版规范站只在本地工作区 `design-system/`（不随仓库分发，见 §14）。
> v1.2 改了什么见 §15 变更记录；**未设闸门的项目如实列在 §12**（z / 阴影 / 断点 / 行高 / 触控 / 文本缩放）。

---

## 0. 一页纸

| 项 | 结论 |
|---|---|
| 设计内核 | **播放器是唯一主角**；控件只在与内容对比时浮现；常驻信息交给画面下方的 nowbar |
| 三根正交轴 | 皮肤 `data-skin`（5）× 明暗 `data-theme`（light / dark / 跟随系统）× 布局 `data-layout`（原生 / 专注 / 影院 / TV） |
| 配色总量 | **10 组**（5 皮肤 × 2 明暗）；材质皮肤 3 档（默认 / 石墨 / 宣纸）管「底材」，色相皮肤 2 档（青瓷 / 靛蓝）只换品牌四件套 |
| 字阶 | **8 档**：11 / 12 / 13 / 14 / 15（密档）+ 17（过渡，**无 token 裸值**）+ 18 / 22（标题档）；每档配行高 16–28px（v1.1 新增，未 token 化） |
| 几何 | 间距 **2px 网格**（主档 4/8/12/16/20/28 + 半步 2/6/10/14/18；**v1.2 入闸门**：`tokens.lint` 离网间距棘轮基线 30 = 13 条 7/9/11/13 + 17 条 3/5）；圆角 4 档（10 / 14 / 16 / 999，硬卡 0）；阴影 4 档；z 轴 9 级 |
| 动效 | **3 档时长（120 / 150 / 180ms）+ 1 条曲线** `cubic-bezier(.2,0,0,1)`；`linear` 仅进度条 |
| 图标 | **40 枚**，24 网格、1.8 描边、圆角端点、`currentColor`；禁止符号字形 / emoji 充当图标 |
| 可读性 | 10 组 × 22 条 = **220 次对比度判定：220 通过 · 0 未通过**（10 / 10 组；v1.1 审出的 `celadon.light` 5 条 + 深色 5 组 `ink-2 on surface-2` 已于 2026-12-20 落盘闭合）；换肤可辨识度 ΔE **22 / 22** 通过 |
| 执行 | 3 条静态闸门（tokens / b-visual / icons）**硬卡 0** + `tokens.lint` 离网间距棘轮（基线 30）；皮肤闸门覆盖 **10 / 10 块 × 22 条**（含色相皮肤）；**z / 阴影 / 断点 / 行高 / 触控未设闸门**（§12） |

**三个必须记住的「不」**：不用裸 hex / 档外值；不在深色用黑影表达层次；不拿字符当图标。

---

## 0.5 任务索引（我该看哪一节）

> 给 AI 与新人用：按任务找章节，不用整篇读。交互版同表在 `index.html` 首屏（`#routing`）。

| 我要做的事 | 读哪里 | 一句话要点 |
|---|---|---|
| 加 / 改一个组件 | §9 组件规范 · §3.1 语义色板 · §5 字阶与行高 | 只用 `var(--color-*)` 等语义 token；对照 §9 反例 |
| 改色值 | §4 对比度与可辨识审计 · §12 变更清单 | 先算 10 组 × 22 条 + ΔE，再跑肤色闸门 |
| 加 token | §2 Token 四层 · §3 颜色 | 10 组里都要给值；色相皮肤可只声明覆盖键 |
| 改字号 / 行高 | §5 字体系统 | `tokens.lint` 只认 8 档字号；行高尚无闸门 |
| 加图标 | §8 图标 | 40 枚全在 `00-core.js` 的 `ICON_PATHS`；禁止字符 / emoji 充当图标 |
| 改布局 / 断点 | §10 布局与响应式 | ≤ 960 布局变体一律不启用 |
| 加皮肤 / 改皮肤 | §2 皮肤块特异性 · §3 · §4 | 材质 = 全量、色相 = 仅品牌四件套；深色块必须覆盖浅色块全部 token |
| 加动效 | §7 动效 | 三档时长 + 一条曲线；只动 transform / opacity / 颜色 |
| 无障碍自查 | §11 无障碍 · §4 判据 | 触控 44 / 文本 200% 目前无断言 |

---

## 1. 设计原则（冲突时按编号让位，01 优先于 07）

| # | 原则 | 规则 | 为什么 |
|---|---|---|---|
| 01 | 播放器是唯一主角 | 画面占满舞台、无圆角无投影；控件只在需要时浮现，常驻信息交给 nowbar | 直播工具不是内容门户，90% 时间在看画面，UI 的价值是「不打扰」 |
| 02 | 三根正交的轴，不合并 | 皮肤 × 明暗 × 布局独立；「跟随系统」只切 `data-theme` | 合并成枚举后「跟随系统」就无处安放，每加一档多 N 份组合要维护 |
| 03 | 层次靠色阶与留白，不靠装饰 | 深色用 surface / surface-2 / line 三档 + 1px 内高光；分组靠空白大于行内衬 | 每个描边 / 光晕都要被 10 组配色 × 4 布局重新验证，装饰是最贵的复杂度 |
| 04 | 语义 token 是唯一出口 | 组件只吃 `var(--color-*)` 等；裸 hex / 未定义 var / 档外字号圆角 = 0 | 换肤换明暗换布局全是换值，不是改组件 |
| 05 | 克制的动效 | 120 / 150 / 180ms + `cubic-bezier(.2,0,0,1)`；只动 transform / opacity / 颜色 | 90% 的过渡是「已到位、正在停稳」，ease 会在收尾再蹭一下，观感发黏 |
| 06 | 图标是线，不是字 | 24 网格、1.8 描边、圆角端点、`currentColor`；禁止 ★ ✕ ✓ ▶ ⏸ 与 emoji | 字形跟着系统字体走、字号不能当尺寸、emoji 不吃 `color` |
| 07 | 可读性是闸门，不是建议 | 每组皮肤 × 明暗过 22 条对比度（仓库闸门与规范同口径、覆盖 10 块）；改色必重算 + ΔE 可辨识 | 「功能全通但看不出来」「切了但几乎同色」只有量化判据拦得住 |

---

## 2. 架构：Token 四层

```
L0 基础值      #f5f5f7 / 11px / 10px / 120ms …         只存在于 tokens 定义行，组件里不准出现
L1 语义 token  --color-ink-2 / --text-meta / --radius-card / --dur-fast / --ease-out
L2 派生 token  --epg-now-from / --chan-on-bg / --grp-hd-bg …   用 color-mix(品牌%, 表面) 从 L1 算出来
L3 组件 / 布局 只消费 L1 + L2；布局轴只改「谁在场、谁退场、间距多少」，不改组件长相
```

- **两条轴落成属性**：`<html data-skin="…" data-theme="…" data-layout="…">`；`data-skin` 缺省即 `default`，`data-theme` 由「浅色 / 深色 / 跟随系统」解析为 `light | dark`。
- **皮肤块特异性**：浅色皮肤 `html[data-skin='x']`（0,1,1）→ 深色 `html[data-skin='x'][data-theme='dark']`（0,2,1）必然压过前者与默认深色块。**每个材质皮肤的深色块必须覆盖浅色块同一组 token**，少写一个就掉回浅色值（黑底上出白卡，且只在「该皮肤 + 深色」时出现）。
- **色相皮肤只声明覆盖键**（brand / on-brand / brand-soft / brand-from / brand-to），其余继承默认皮肤；本仓库里 celadon / indigo 另补了 `on-brand`，否则品牌底按钮文字会退回继承色（深字压深底，实测 2.4:1）。

---

## 3. 颜色系统

### 3.1 核心色板（10 组，含义见表后）

| token | 默认·浅 | 默认·深 | 石墨·浅 | 石墨·深 | 宣纸·浅 | 宣纸·深 | 青瓷·浅 | 青瓷·深 | 靛蓝·浅 | 靛蓝·深 |
|---|---|---|---|---|---|---|---|---|---|---|
| `--color-bg` | `#f5f5f7` | `#0e1014` | `#E4E9F1` | `#1A1D22` | `#FAF3E4` | `#221A0D` | `#f5f5f7` | `#0e1014` | `#f5f5f7` | `#0e1014` |
| `--color-sidebar` | `#eeeff2` | `#12151b` | `#DDE3EC` | `#15181D` | `#F4EBDA` | `#261D10` | `#eeeff2` | `#12151b` | `#eeeff2` | `#12151b` |
| `--color-surface` | `#ffffff` | `#171b22` | `#FFFFFF` | `#242830` | `#FFFDF8` | `#2B2114` | `#ffffff` | `#171b22` | `#ffffff` | `#171b22` |
| `--color-surface-2` | `#f0f0f3` | `#1f2530` | `#EFF3F8` | `#2C313A` | `#F5EDDD` | `#362B1A` | `#f0f0f3` | `#1f2530` | `#f0f0f3` | `#1f2530` |
| `--color-line` | `#e3e5ea` | `rgba(255,255,255,.09)` | `#CDD5E1` | `rgba(255,255,255,.10)` | `#E5DAC3` | `rgba(255,255,255,.09)` | `#e3e5ea` | `rgba(255,255,255,.09)` | `#e3e5ea` | `rgba(255,255,255,.09)` |
| `--color-line-strong` | `#d2d5dc` | `rgba(255,255,255,.18)` | `#B9C3D2` | `rgba(255,255,255,.20)` | `#D3C4A6` | `rgba(255,255,255,.18)` | `#d2d5dc` | `rgba(255,255,255,.18)` | `#d2d5dc` | `rgba(255,255,255,.18)` |
| `--color-ink` | `#1d1d1f` | `#e9ecf0` | `#0E1218` | `#F0F3F7` | `#1B170F` | `#F5EFE2` | `#1d1d1f` | `#e9ecf0` | `#1d1d1f` | `#e9ecf0` |
| `--color-ink-2` | `#52525a` | `#a2abbb` | `#444C58` | `#B2B9C5` | `#524B3E` | `#B9B3A2` | `#52525a` | `#a2abbb` | `#52525a` | `#a2abbb` |
| `--color-ink-3` | `#6b6b70` | `#868f9f` | `#5C6470` | `#9BA4B2` | `#675F4F` | `#A49D8C` | `#6b6b70` | `#868f9f` | `#6b6b70` | `#868f9f` |
| `--color-brand` | `#b8400a` | `#ff7a54` | `#3F5B86` | `#93B4E0` | `#9A3412` | `#E8834A` | `#0d786f` | `#37d6c6` | `#3b4fd8` | `#7f96ff` |
| `--color-on-brand` | `#ffffff` | `#0e1014` | `#FFFFFF` | `#1A1D22` | `#FFFFFF` | `#221A0D` | `#ffffff` | `#04211e` | `#ffffff` | `#0b1130` |
| `--color-brand-soft` | `rgba(232,89,12,.09)` | `rgba(255,122,84,.15)` | `rgba(63,91,134,.10)` | `rgba(147,180,224,.15)` | `rgba(154,52,18,.10)` | `rgba(232,131,74,.15)` | `#0d786f17` | `#37d6c626` | `#3b4fd817` | `#7f96ff26` |
| `--color-brand-from` | `#ff9f45` | `=` | `#5F84B8` | `#B8D0F2` | `#B85A30` | `#EE9A68` | `#17a094` | `#5ce8d8` | `#5468e8` | `#94a8ff` |
| `--color-brand-to` | `#ff4e6b` | `=` | `#2E4668` | `#7396C6` | `#6E230A` | `#D96F36` | `#0a6b62` | `#0d7d72` | `#2c3aa8` | `#3a49b8` |
| `--color-ok` | `#137333` | `#3dd68c` | `#0B6B4B` | `#3DD68C` | `#3D6B35` | `#7BC47F` | `#137333` | `#3dd68c` | `#137333` | `#3dd68c` |
| `--color-warn` | `#8a5a00` | `#e8a33d` | `#7A5200` | `#E8A33D` | `#8A5A00` | `#E0A94F` | `#8a5a00` | `#e8a33d` | `#8a5a00` | `#e8a33d` |
| `--color-danger` | `#d93025` | `#ff5c5c` | `#B52419` | `#FF5C5C` | `#B5342A` | `#FF6B5E` | `#d93025` | `#ff5c5c` | `#d93025` | `#ff5c5c` |
| `--color-on-danger` | `#ffffff` | `#0e1014` | `#FFFFFF` | `#1A1D22` | `#FFFFFF` | `#221A0D` | `#ffffff` | `#0e1014` | `#ffffff` | `#0e1014` |

> `=` 表示该块未重定义、继承默认皮肤同明暗的值（默认深色块只声明差异键，共 16 个 color token）。

**语义**：`bg` 页面底 / `sidebar` 侧栏整条 / `surface` 卡片与面板 / `surface-2` 第二层底（输入底、tag、空态） / `line` 分割线与卡片边 / `line-strong` 输入框与次级按钮边 / `ink → ink-2 → ink-3` 主 → 次 → 弱化文字 / `brand` 品牌色（动作、选中、进度） / `on-brand` 品牌底上的字 / `brand-soft` 品牌淡底 / `brand-from → to` 渐变两端 / `ok warn danger` 状态 / `on-danger` 危险底上的字。

**不随主题的媒体色（只在 `:root` 定一次，任何皮肤 / 明暗块都不覆盖）**：`--color-on-media: #ffffff`、`--color-media-backdrop: #0c0e12`——它们底下是视频，视频永远是深色。
**其它**：`--color-logo-bg: #101216`、`--color-logo-bg-from: #22262e`（台标徽章渐变）、`--color-ink-inv: #ffffff`、`--color-bg-deep: #000000`。**已退役**：台标垫底 token、`--color-danger-weak-from/to`（节目单改走品牌派生令牌后无消费方，留定义仅供旧构建引用）。

### 3.2 派生 token（EPG / 频道 / 分组，全部 `color-mix`）

| token | 配方（浅色） | 用途 |
|---|---|---|
| `--epg-now-from` / `--epg-now-to` | brand 14% / 8% + surface（深色 26% / 16%） | 正在播节目块渐变 |
| `--epg-now-edge` | brand 45% + transparent（深色 52%） | 正在播描边 |
| `--epg-now-line` | `var(--color-brand)` | 左竖条 3px / 时间线 / 圆点 |
| `--epg-next-bg` | brand 6% + surface | 下一档底 |
| `--epg-grid-bg` | brand 3% + surface | 节目单网格底 |
| `--epg-head-bg` / `--epg-chan-bg` / `--epg-chan-head-bg` | brand 7%→3% / 4% / 8%→4% + surface | 表头 / 频道列 / 表头频道列 |
| `--epg-live-fg` / `-bg` / `-ring` | brand 78% + ink / surface / brand 28% | 直播标文字 / 底 / 环 |
| `--chan-bg` / `--chan-edge` | surface / line 55% | 频道行 |
| `--chan-on-bg` / `--chan-on-edge` / `--chan-on-ink` | brand 5% + surface / brand 55% + transparent / brand 78% + ink | 选中频道行（底必须实色，不能只写渐变） |
| `--chan-prog-bg` | brand 14% + line | 频道行进度槽 |
| `--grp-hd-bg` | brand 5% + surface | 分组吸顶头 |

> 这一层不新造色值：改一次品牌色，10 组配色、浅深两态、EPG 与频道列表全部自动成立。

**状态色淡底（v1.2 已落仓库）**

| token | 配方 | 用途 |
|---|---|---|
| `--color-ok-soft` | `color-mix(in srgb, var(--color-ok) 12%, transparent)` | 成功状态胶囊 / 标签淡底 |
| `--color-warn-soft` | `color-mix(in srgb, var(--color-warn) 12%, transparent)` | 警示状态胶囊 / 标签淡底 |
| `--color-danger-soft` | `color-mix(in srgb, var(--color-danger) 12%, transparent)` | 失败 / 危险淡底 |

> 落盘（2026-12-20）：三个 token 定义在 `theme.css` 的 `:root` 上（**不进 `@theme`**——Tailwind 会给 `color-mix` 值预生成一份按浅色算死的 hex 兜底，深色下是错的；与 EPG-SKIN 那组派生令牌同一做法）。原来 6 / 12 / 18% 三档已**统一为 12%**：标签 `.tag-g` / `.tag-o`（原 18%）、胶囊 `.now-live` / `.scope-live`（原 12%）、弱提示 `.row.just-changed` / `.row.changed` / `.danger-zone`（原 6%）全部改用 token；压在视频上的 `.tv-live`（18%）不走这一套，底是画面不是表面。规则只剩一条：**状态色作文字时，淡底一律 `var(--color-X-soft)`**。

### 3.3 用色规则

- **状态色只给文字与 8px 圆点**，不做大面积色块；浅色 `warn` 必须用 `#8a5a00`（亮琥珀 `#e8a33d` 在白底只有 1.98:1）。
- **危险 / 品牌底必须实色**，文字配 `on-danger` / `on-brand`。
- **深色不用黑影**：`--shadow-card` 在深色是 `inset 0 1px 0 rgba(255,255,255,.05), 0 1px 3px rgba(0,0,0,.35)`——1px 内高光当受光面；`surface` 与 `bg` 的层次由色阶承担。
- **Material 皮肤（石墨 / 宣纸）连阴影一起换**（冷调 / 暖调用 `rgba(17,21,28,…)` / `rgba(56,42,26,…)`），否则浮层串味。
- **禁止**：区外裸 hex（闸门 `rawHex` 硬卡 0）；用 `opacity` 压文字代替选色阶；给台标垫一块统一底框。

---

## 4. 对比度与可辨识审计

口径与仓库 `tools/test/skin-palette.test.js` 逐条相同（WCAG 2.x 相对亮度）。**22 条判据**：v1.2 起仓库闸门与规范同口径——前 19 条为原口径，第 20–22 条按**真实落点**增补且已并入仓库 `AA`；`SKINS` 扩到 10 块（celadon / indigo 与 default 同明暗合并）。`(over surface)` 表示半透明底先按 `surface` 合成 alpha 再算。

| # | 前景 on 背景 | 门槛 | 落点 |
|---|---|---|---|
| 1 | ink on bg | 4.5 | 正文压页面底 |
| 2 | ink on surface | 4.5 | 卡片 / 抽屉正文 |
| 3 | ink on sidebar | 4.5 | 频道栏正文 |
| 4 | ink-2 on bg | 6.4 | 次级文字压页面底 |
| 5 | ink-2 on surface | 6.4 | 次级文字压卡片 |
| 6 | ink-2 on sidebar | 6.4 | 次级文字压侧栏 |
| 7 | ink-3 on bg | 4.6 | 弱化文字压页面底 |
| 8 | ink-3 on surface | 4.6 | 弱化文字压卡片 |
| 9 | ink-3 on sidebar | 4.6 | 弱化文字压侧栏 |
| 10 | ink-3 on surface-2 | 4.6 | 弱化文字压第二层底（tag、空态） |
| 11 | brand on surface | 4.5 | 品牌色文字压卡片底 |
| 12 | brand on sidebar | 4.5 | 选中分类 / 计数压侧栏 |
| 13 | on-brand on brand | 4.5 | 品牌底按钮文字 |
| 14 | ok on surface | 4.5 | 成功色文字 |
| 15 | warn on surface | 4.5 | 警示色文字（收藏星、tag-o） |
| 16 | danger on surface | 4.5 | 失败色文字 |
| 17 | on-danger on danger | 4.5 | 危险底按钮文字 |
| 18 | sidebar on bg | 1.02 | 结构：侧栏 ≠ 页面底 |
| 19 | surface on bg | 1.02 | 结构：卡片 ≠ 页面底 |
| 20 | brand on surface-2 | 4.5 | 品牌色文字压第二层底（hover 态 `.screen-btn:hover` / `.prog-ico:hover`） |
| 21 | brand on brand-soft (over surface) | 4.5 | 品牌色文字压品牌淡底（选中态 `.vbtn.on` / `.sources .src.on` / `.src-tag.custom`） |
| 22 | ink-2 on surface-2 | 6.4 | 第二层底上的次级文字（`.eg-block` 节目块 / `.watch-member` / `.ec-btn` / `.bt-helpbox`） |

**审计结果（`reports/contrast-report.md`，逐条数值矩阵）**

| 维度 | 结果 |
|---|---|
| 对比度 | 220 次判定：**220 通过 / 0 未通过**，10 / 10 组全过 |
| 已闭合 A（v1.1 审出 · 2026-12-20 落盘）`celadon.light` 5 条 | 品牌 `#0f8f84 → #0d786f`、`brand-soft → #0d786f17`：brand on surface 3.98 → **5.34** · on sidebar 3.46 → **4.64** · on-brand on brand 3.98 → **5.34** · on surface-2 3.50 → **4.69** · on brand-soft 3.56 → **4.72**（判据一条没改） |
| 已闭合 B（v1.1 新发现 · 2026-12-20 落盘）深色 5 组 `ink-2 on surface-2` | 提亮深色 `ink-2`（不改判据）：default / celadon / indigo `#98a2b3 → #a2abbb`（5.97 → **6.65**）· graphite `#A6AFBC → #B2B9C5`（5.90 → **6.62**）· paper `#B5AE9C → #B9B3A2`（6.26 → **6.61**）；ink-2 其余三对随之抬高，ink-2 ↔ ink-3 的 ΔE 反而更开（graphite 4.1 → 8.0） |
| 可辨识 ΔE（CIE76） | 材质 3 档两两（同明暗）：bg / sidebar(或 surface) ≥ 4.5、brand ≥ 4 → 全过；色相皮肤 brand vs 默认 ΔE = 94.1 / 104.0 / 125.0 / 103.1（celadon 浅色因品牌压暗由 98 → 94.1）→ **22 / 22**（4 条色相已进仓库闸门 B2） |
| 闸门覆盖 | v1.2 起仓库 `skin-palette.test.js` 覆盖 **10 / 10 块 × 22 条** + B2 色相 ΔE；反向验证：把旧色值放回去，闸门红在同样的 5 + 1 条上（3.98 / 3.46 / 3.98 / 3.50 / 3.56 / 5.97） |
| 不设闸门的项 | `on-brand` 压 `brand-from / brand-to` 有多组 < 4.5，但渐变只做装饰或大字号品牌面；未列清真实落点前不入闸 |
| 无落点不立判据 | `brand on bg`、`danger on bg` 都查不到真实落点（品牌 / 危险文字总有 surface / surface-2 / brand-soft / 卡片垫底），按仓库 `skin-palette.test.js` 同一原则不立 —— 造一条没有落点的判据只会逼人改一个看不出来的数 |

> 之所以判据要写「真实落点」：`danger` 从不压 `bg` 或 `surface-2`，造一条没有落点的判据只会逼人去改一个看不出来的数。

---

## 5. 字体系统

```
--font-sans: -apple-system, BlinkMacSystemFont, "SF Pro Text", "Segoe UI",
  "PingFang SC", "Microsoft YaHei UI", "Microsoft YaHei", "Hiragino Sans GB",
  "Noto Sans CJK SC", system-ui, sans-serif;
--font-rounded: ui-rounded, "SF Pro Rounded", "Arial Rounded MT Bold", "Arial Rounded Bold", sans-serif;
--font-mono: ui-monospace, "SF Mono", "Cascadia Mono", Consolas, "Liberation Mono", monospace;
```

- **拉丁优先、CJK 兜底**：前四族是拉丁（Mac 的 SF / Windows 的 Segoe）；`Segoe UI` 排在中文族前——它没有汉字，逐字回退后中文落到苹方 / 雅黑。旧栈里没有一个 Windows 字体，Windows 上三个 Apple 字体全落空，同 App 两端不是一套观感。
- 实测：Chrome 里 `-apple-system` 不生效（量宽等于兜底值），`BlinkMacSystemFont` 才落到真 SF——所以它排第二。
- 正文 14px/1.5 拆成 `font-family` / `font-size` / `line-height` 三条写，**不用 `font:` 简写**（简写 family 段不能混 `var()`）。

**八档字阶（v1.1 加「行高」列）**

| token | px | 行高 | 层 | 字重 | 颜色 | 用途 |
|---|---|---|---|---|---|---|
| `--text-micro` | 11 | 16px (1.45) | 密档 | 500 | ink-3 | 计数、角标、键位提示、等宽数字行 |
| `--text-meta` | 12 | 18px (1.5) | 密档 | 400 | ink-2 | 说明文字、次要信息、空态说明 |
| `--text-page` | 13 | 20px (1.54) | 密档 | 600 | ink-2 | 区块标签、分组名、抽屉导航 |
| `--text-body` | 14 | 21px (1.5) | 密档 | 600 | ink | 频道名、正文、按钮 |
| `--text-now` | 15 | 21px (1.4) | 密档 | 600 | ink | 当前节目名、次强调 |
| **（无 token）** | 17 | 22px (1.29) | 过渡 | 700 | ink | **库存裸值**：`tokens.lint` 放行 17px 但没有 `--text-*` 变量——**勿写 `var(--text-17)`**（未定义 → 渲染 unset）；仅少量徽标 / 统计数字 |
| `--text-brand` | 18 | 24px (1.33) | 标题档 | 700 | ink | 抽屉标题、品牌名、nowbar 当前频道 |
| `--text-title` | 22 | 28px (1.27) | 标题档 | 600 | ink | 空状态 / 浮层主文案（展示上限） |

- **行高（v1.1 新增建议档，未 token 化、未设闸门）**：小字放宽、标题收紧——密档 1.4–1.5，标题档 1.27–1.33。现状 `theme.css` 里 line-height 有 **20 种取值**（1.5×15、1×13、1.6×10、1.2×6、1.45×5、1.7×4、16px×3、1.25×2…），尚未统一到本表；先作约定，待仓库收口。
- **17px 没有 token**：`theme.css` 的 `--text-*` 只有 7 个（11/12/13/14/15/18/22）。17 是 `tokens.lint` 放行的「库存裸值」，写 `font-size: 17px` 可以，写 `var(--text-17)` 不行。
- **分层理由**：密档内部 1px 一档是必要的；但密档到标题档必须 ≥ 3px 跳跃。最大只有 17 时任意两元素最多差 2px，等于只有一级信息——这是「信息平铺、看着累」的结构性原因，字重与颜色救不了。
- **字重** 400 / 500 / 600 / 700 四档。
- **品牌字标**：上行「小丑鱼」14 / 600；下行「Nemo」`--font-rounded` 15 / 700 / 品牌色 + 版本胶囊 11px（padding 1px 7px、radius pill、surface-2 底、line 边、ink-3 字）。版本号读 `tauri.conf.json`，不硬编码。
- **等宽数字**：时间、计数、进度一律 `font-variant-numeric: tabular-nums`。
- **闸门**：`tokens.lint` 只认 11 / 12 / 13 / 14 / 15 / 17 / 18 / 22（半像素如 12.5 会被判档外，已全部向下归位）；行高不在闸门内。

---

## 6. 间距 · 圆角 · 阴影 · z 轴

**间距（2px 网格）**：主档 `--sp-1…6` = 4 / 8 / 12 / 16 / 20 / 28；半步 2 / 6 / 10 / 14 / 18（紧凑控件内衬）；1px 仅限视觉微调。**v1.2 入闸门**：`tokens.lint` 第 7 类 `offGridSpace` —— `padding` / `margin` / `gap` 家族里的奇数 ≥ 3 px 字面量，**棘轮模式（基线 30，只许少不许多）**。
> 实测（`reports/spacing-audit.md`）：`theme.css` 共 515 条含 px 的间距声明、31 种 px 值，**30 条离网** = 13 条落在 7 / 9 / 11 / 13（点名）+ 17 条落在 3 / 5。口径：一条声明里只要有一个离网值记 1 条（`padding: 10px 11px 9px` 记 1 条）；`var()` / `calc()` / 0 / 1px / 偶数不算。归位一处下调一处基线，清零后收紧为硬卡 0。
> 为什么是 2 不是 4：4 基数让紧凑控件被迫二选一（4 太挤、8 太松）；6 / 10 / 14 是必需的半步。**分组靠空白**：区块间距（24）要大于行内衬（14），「空白比内衬宽」就足以读出分组，不够时才加分割线。

**圆角**：`--radius-btn: 10px`（按钮、输入框、节目块）/ `--radius-card: 14px`（卡片、频道行、气泡）/ `--radius-player: 16px`（播放器容器、抽屉）/ `--radius-pill: 999px`（胶囊、LIVE 标、计数）。内层可用 `calc(var(--radius-card) - 1px)`。档外值（除 0 / 50% / 999）闸门 FAIL。

**阴影四档（一层一值）**

| token | 浅色 | 深色 | 用途 |
|---|---|---|---|
| `--shadow-card` | `0 1px 2px rgba(0,0,0,.05), 0 4px 14px rgba(0,0,0,.05)` | `inset 0 1px 0 rgba(255,255,255,.05), 0 1px 3px rgba(0,0,0,.35)` | 贴地：静态卡片、按钮、图标键 |
| `--shadow-card-hover` | `0 2px 6px rgba(0,0,0,.08), 0 10px 26px rgba(0,0,0,.09)` | `0 2px 6px rgba(0,0,0,.4), 0 10px 26px rgba(0,0,0,.35)` | 抬起：悬停 / 聚焦 |
| `--shadow-overlay` | `0 12px 34px rgba(0,0,0,.26), 0 2px 8px rgba(0,0,0,.1)` | `0 12px 34px rgba(0,0,0,.45), 0 2px 8px rgba(0,0,0,.3)` | 浮层：抽屉、气泡、提示条 |
| `--shadow-player` | `0 24px 60px rgba(30,34,45,.18), 0 4px 14px rgba(30,34,45,.1)` | `0 24px 60px rgba(0,0,0,.5)` | 画面：播放器、共享画面块 |

> 石墨 / 宣纸的阴影把 `rgba(0,0,0,…)` 换成冷调 `rgba(17,21,28,…)` / 暖调 `rgba(56,42,26,…)`，完整值见 `tokens/tokens.css`。

**z 轴九级**：`--z-raised:1` 抬起的卡片 · `--z-sticky:5` 吸顶表头 / 分组头 · `--z-float:20` 悬浮按钮 / 拖拽把手 · `--z-panel:30` 侧滑面板 · `--z-pip:60` 画中画 · `--z-scrim:100` 抽屉遮罩 · `--z-toast:940` 轻提示 · `--z-dev:950` 调试浮层 · `--z-max:10001` 全屏 / 影院控制层。

> 闸门现状：本节五项（间距 / 圆角 / 阴影 / z / 断点）里**间距（棘轮基线 30）与圆角（硬卡 0）**在 `tokens.lint` 内；阴影 / z / 断点是文档约定、没有闸门（见 §12「未设闸门」）。

---

## 7. 动效

| token | 值 | 用途 |
|---|---|---|
| `--dur-fast` | 120ms | 颜色 / 悬停 / 按下反馈 |
| `--dur-base` | 150ms | 常规过渡、抽屉内元素 |
| `--dur-slow` | 180ms | 抽屉滑入、浮层出现 |
| `--ease-out` | `cubic-bezier(.2, 0, 0, 1)` | 所有 `transition` |

- **只动** transform / opacity / color / background-color / border-color / box-shadow；禁止 width / height 动画（进度条除外）。
- **三个例外**：`linear` 仅进度条的 width / height（音量 80ms、节目进度 180ms）；`infinite` 循环动画（呼吸灯、声波、LIVE 脉冲）不受 180ms 限制；`@keyframes` 可用自己的曲线（如 `authShake` 需要 ease-in-out）。
- **降级**：`prefers-reduced-motion: reduce` 时移除位移与缩放，保留透明度变化。
- **闸门**：`tokens.lint` 第 6 条——过渡曲线必须 `var(--ease-out)`，时长必须来自三档 token（进度条 80ms 例外），`linear` 只许出现在 width / height。

---

## 8. 图标

- 唯一来源：`web/js/00-core.js` 的 `ICON_PATHS`（本规范抽取时 40 枚）；`icon(name, size, title)` 包成 `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">`。
- 尺寸：默认 16；行内 14；按钮 18；强调 / 空态 24–28。`title` 传入时 `aria-hidden="false"` 并带 `<title>`（图标是唯一标签的按钮必须传）。
- **1.8 而不是 2**：2px 描边在 16px 图标上占 12.5% 边长，圆角处糊成实心；1.8 在 2x 屏取整到 2 物理像素，更接近 macOS 原生控件。圆角端点避免 90° 尖角比旁边 1px 边框更「硬」。
- **实心例外**：`starFill`（已收藏）、`stop`（停止共享）——需要「按下去了」的重量。
- **禁止**：★ ✕ ✓ ● ↺ ▶ ⏸ ■ ⇤ ⇥ ✦ ☰ ↻ ✗ 与 emoji（🎙 📷 🖥 🔗 ⛶ 📺 👥 🔒 ⚠️ ℹ️）。白名单：⌘ ⇧ ⌥ ⌃、↑ ↓ ← →、① ② ③、– —。
- **闸门**：`tools/test/icons.lint.js`（剥注释后扫描 `web/js`、`web-next/src`、`web/index.html`）。

---

## 9. 组件规范

> 通用规则：组件只吃语义 token；状态至少覆盖 default / hover / focus-visible / disabled（适用时）；交互控件 focus-visible = 品牌 2px 环 + 2px offset（三处输入框用边框变品牌色；贴滚动边缘的列表行用内缩环 -2px）。交互版标本见 `index.html#components`。

| 组件 | 结构 / 尺寸 | 关键规则 |
|---|---|---|
| **按钮** | 高 32（小 28）；radius-btn；14 / 600；图标 16 + gap 6 | 变体：主（品牌底 on-brand）/ 次（surface 底 + line-strong 边）/ 文字（透明 ink-2）/ 危险（danger 底 on-danger）/ 图标键 32。hover `translateY(-1px)` + shadow-card-hover；一屏主按钮只出现一次 |
| **输入框** | 高 36；radius-btn / pill（顶栏搜索）；13px | 聚焦「边框变品牌色」，不再套外环；占位 ink-3、已填 ink |
| **胶囊 / 徽标** | 高 18–20；radius-pill；11 / 600；padding 0 7–8 | LIVE = brand 底 + on-brand 字 + 5px 呼吸点；状态胶囊用状态色 12% 淡底 + 状态色字 |
| **频道行** | 高 56–58；radius-card；台标 32 首字方块；名称 14/600 + 节目 11/ink-3 | 悬停只改边框（品牌 40%）不位移；选中 = 品牌 5% 实底 + 品牌 55% 边 + 名称 `brand 78% + ink`；台标不垫底框；收藏星 warn 色 |
| **台标** | 行内 24–28；网格 48；无图用首字方块 | 不统一加底框；白底白字台标单独处理 |
| **节目块** | 高 32–34；radius-btn；11–12px；时间前缀 11 等宽品牌色 | 普通 = surface-2 + line-strong；next = 品牌 6% 底 + 22% 边；now = 渐变 + 左 3px 品牌竖条 + 底 2px 进度（宽 = `--eg-prog`）；时间前缀仅块宽 ≥ 86 才输出；已预约角标 5px warn 点 |
| **播放控制条** | 裸图标 18–20；白色 on-media；半透明胶囊 36（主控 44） | 只放悬浮控制；**原生壳禁用 backdrop-filter**（网页层采不到 mpv 层）；底部 scrim 压暗；空闲自动隐藏 |
| **当前节目条 Nowbar** | 高 60；padding 14 20 12；频道名 18/700；进度 2–3px 品牌色 | 左块最小高 34 与控件行同高，条高不随右侧控件数量变化 |
| **抽屉** | `.settings-scrim > .settings`；radius-player；shadow-overlay；标题 18/700 | **全站唯一弹层写法**；关闭一律 `closeDrawer(id)`；新抽屉 id 必须进 `DRAWER_IDS`；`role="dialog"` + `aria-label` |
| **气泡 / 浮层** | radius-card；shadow-overlay；点外关闭 | 提醒浮层贴铃铛弹出；分组浮层；TV 主题面板 |
| **Toast** | 高 36；radius-pill；12 / 600；反色 ink 底 + bg 字 | 只报结果不提问；2.4s 自动消失；`--z-toast` |
| **空状态** | 图标 28 / opacity .55 → 标题 13/600 ink-2 → 说明 12/ink-3 | 三层固定结构，`.rec-empty.empty-block`；层级靠字重 + 色阶不靠字号 |
| **分段** | 底 surface-2 + padding 2 + gap 2；项高 28；13/600 | 主题四档文案固定「原生 / 深色 / 影院 / TV」；「配色」专指五档皮肤 |
| **设置导航** | 左分类栏；项高 32；radius-btn；13/600 | 选中 = brand 底 + on-brand 字 |
| **AI 消息 / 指令** | 用户气泡 brand 底 on-brand 字；AI 气泡 surface-2 | 前端只认 `<<BOOK>> / <<REC>> / <<PLAY>>` 指令块；声称已创建但无指令块不渲染按钮；频道须命中清单、时间对齐候选 ±2 分钟，否则丢弃留痕 |
| **TV 焦点** | 基准 1920×1080；焦点 scale ≥ 1.2 + 自动横滚居中 | 焦点 = 选中；遥控五键可达全部功能；按 M 呼主题面板；寻路按几何找最近项，横移容差 1.25× 卡高 |

### 9.1 反例（v1.1 新增 · 这样写是错的）

| ❌ 反例 | ✅ 正确写法 | 为什么错 |
|---|---|---|
| `color: #b8400a;` | `color: var(--color-brand);` | 裸 hex 写死就换不了肤；`tokens.lint` 硬卡 0 |
| `opacity: .5;` 试图靠透明度压字 | `color: var(--color-ink-3);` | opacity 压字同时压掉对比度，闸门算不出来 |
| `font-size: 16px;` | `font-size: var(--text-now);`（15px） | 16 不在 8 档字号里；`tokens.lint` 判档外 |
| `transition: all .3s ease;` | `transition: background var(--dur-base) var(--ease-out);` | 300ms > 180ms、`ease` 不是唯一曲线，两项都违规 |
| `<button>✕ 关闭</button>` | `icon('close')` | 字符字形 / emoji 当图标：跟着字体走、不吃 `currentColor` |
| `box-shadow: 0 2px 8px rgba(0,0,0,.4);`（深色） | `box-shadow: var(--shadow-card);` | 深色用黑影表达层次等于没层次；深色档自带 1px 内高光 |
| `z-index: 9999;` | `z-index: var(--z-toast);` | z 轴只有 9 级，自造数字会打架 |

> 完整 7 条见 `tokens/tokens.json` 的 `antiPatterns`，交互版在 `index.html#governance`。

---

## 10. 布局与响应式

| 布局 | `data-layout` | 顶栏 | 图标轨 | 频道栏 | 舞台 | 其它 |
|---|---|---|---|---|---|---|
| 原生 | `classic` | 52（居中于窗口） | 64 | 300（可拖拽，最小 236） | 12px 内缩后贴边 | nowbar 60；双轨导航 |
| 专注 | `focus` | 无 | 64 | 300 抽屉（自 64 处滑出） | 铺满 | 强制深色 + 石墨 |
| 影院 | `cinema` | 无 | 不常驻（hover 浮出） | 无 | 铺满 | 底部控制带 48；信息叠画面；有窗口拖动条 |
| TV | `tv` | — | — | — | 十尺界面 | 基准 1920×1080；遥控五键；焦点缩放 1.2；M 主题面板 |

**断点**

| 视口 | 档名 | 行为 |
|---|---|---|
| ≥ 1360 | 宽屏 | 全量；节目指南 AI 栏 372px |
| 1360–1220 | 标准 | AI 栏 344px |
| 1220–1080 | 紧凑 | AI 栏 320px |
| 1080–961 | 窄窗 | AI 栏 296px；双轨保持 |
| ≤ 960 | 单栏 | **布局变体（focus / cinema / 皮肤框）一律不启用**，骨架退回基础两栏 |
| ≤ 640 | 移动 | 侧栏变抽屉，`.layout` 改纵向堆叠（AI 栏 280） |

> 所有布局变体段包在 `@media (min-width: 961px)`：≤960 时 `applyRailState` 根本不给 `--rail-w`，`.rail` 已成底部列表，再叠玻璃 / 影院只会把移动版拆掉。
> 关键尺寸：顶栏 52、图标轨 64、频道栏 300、nowbar 60、影院底带 48、舞台内缩 12 12 0、AI 栏 372（240–680 可拖）、触控最小 44。

---

## 11. 无障碍（目标 WCAG 2.2 AA）

| 项 | 要求 | 现状 / 证据 |
|---|---|---|
| 对比度 | 正文 4.5 / ink-2 ≥ 6.4 / ink-3 ≥ 4.6 / 结构 ≥ 1.02 | 220 判定 220 过（10/10 组，§4）；改色前先重算 |
| 键盘与焦点 | 全功能不依赖鼠标；品牌 2px 环 + 2px offset；贴边行内缩 -2px | `focus-ring.js` Tab 真走查（含六个抽屉） |
| 语义 | 弹层 `role="dialog"` + `aria-label`；图标按钮有可访问名；真 `disabled` | `docs/ui-contract.md` |
| 动效降级 | `prefers-reduced-motion: reduce` 去位移 / 缩放 | `tokens.css` 末尾 + 文档 CSS |
| 触控 | 触控目标 ≥ 44×44 | 设计约束，**尚无自动化断言** |
| 文本缩放 | 200% 不破版、不裁关键文案 | 设计约束，**尚无自动化断言** |
| 文案 | 错误可解释并给出下一步；不责怪用户 | 文案约定 |

---

## 12. 治理与闸门

| 闸门 | 位置 | 查什么 | 模式 |
|---|---|---|---|
| `tokens.lint` | `tools/test/tokens.lint.js` | 未定义 var / 区外裸 hex / 档外字号 / 档外圆角 / >180ms 动效 / 曲线不合规 / **离网间距（奇数 ≥ 3）** | 前 6 类硬卡 0；离网间距**棘轮**（基线 30） |
| `b-visual.lint` | `tools/test/b-visual.lint.js` | Vue 源码里的 Tailwind 任意值字号 / 圆角 / 裸 hex | 硬卡 0 |
| `icons.lint` | `tools/test/icons.lint.js` | 字符字形 / emoji 充当图标 | 硬卡 0 |
| `skin-palette.test` | `tools/test/skin-palette.test.js` | **10 组 × 22 条**对比度 + 材质可辨识 ΔE + 色相皮肤品牌 ΔE + 深色块覆盖完整 | `node:test`——**10 / 10 块全覆盖**（v1.2 起） |
| `focus-ring` | `tools/smoke/focus-ring.js` | Tab 走查焦点环（含六个抽屉） | 冒烟 |
| 词汇表 / 几何 / 视觉基线 | `run-web.sh` 31 项 + `b-visual` 快照 | 布局契约、采样样式、背景几何 | 冒烟 |

**未设闸门（如实列出——规范写了，但没有命令会拦）**

| 约定 | 现状 |
|---|---|
| z 轴 9 级 · 阴影 4 档 · 断点 6 档 | 未设闸门（文档约定） |
| 行高（v1.1 建议档） | 未 token 化、未设闸门（`theme.css` 有 20 种 line-height 取值） |
| 触控 44 / 文本 200% | 设计约束，无断言 |

**变更清单（改之前对一遍）**
1. 改色值 → 先算 10 组 × 22 条对比度 + ΔE，再跑肤色闸门。
2. 加 token → 10 组里都要给出值（色相皮肤可只声明覆盖键，但文档写清继承关系）。
3. 加字号 / 圆角 → 先改规范档位与 lint 的 OK 集合，否则闸门 FAIL。
4. 加组件 → 只用现有 token；新增语义 token 需说明落点与对比度。
5. 新皮肤 → 先定族（材质：全量；色相：仅品牌四件套），再进闸门 10 组。

> v1.2 起间距已入闸门（棘轮基线 30）；上表三项仍无命令会拦。

**决策记录（2026-12-20 落盘；1 项仍开放）**
- [x] celadon.light：`--color-brand` `#0f8f84 → #0d786f`，`brand-soft` 同步 `#0d786f17`，`--skin-frame-color` 同步 `#0d786f`；`brand-from / to` 未动（渐变装饰端点，不入闸）。
- [x] 深色 5 组 `ink-2 on surface-2`：**提亮深色 ink-2 达标，不改判据**——default / celadon / indigo `#a2abbb`、graphite `#B2B9C5`、paper `#B9B3A2`，落点 6.61–6.65。
- [x] `skin-palette.test.js` 的 `SKINS` 扩到 10 块（celadon / indigo 与 default 同明暗合并）、并入 v1.1 新增 3 条判据（第 21 条含 alpha 合成），并加 B2 色相皮肤 brand ΔE。
- [x] 间距 7 / 9 / 11 / 13（及 3 / 5）：**补 lint**——`tokens.lint` 第 7 类 `offGridSpace`，棘轮基线 30（13 + 17 全记）。
- [x] 状态色淡底：收敛为 `--color-ok-soft / warn-soft / danger-soft` 落 `theme.css` `:root`，7 处用法改 token，比例统一 12%。
- [x] 以本规范替换仓库 alpha 版 `DESIGN.md`（保留文件名与 frontmatter，`version: 1.2`）。
- [ ] 仍开放：是否给「触控 44 / 文本 200%」补自动化断言。

---

## 13. 与 alpha 版 `DESIGN.md` 的差异

| 维度 | alpha（12-16） | 本规范 v1.2 |
|---|---|---|
| 明暗 | 深色单口径「Nemo Day Glass」 | 浅色默认 + 深色 + 跟随系统；5 皮肤 × 2 明暗 = 10 组 |
| 品牌色 | 单一橙粉渐变 `#FF9F45 → #FF4E6B`，强调 `#FF7A54` | 5 套皮肤各自品牌四件套（默认赤陶橙 `#b8400a` / 深色 `#ff7a54`；石墨钢青；宣纸赭红；青瓷；靛蓝） |
| 字阶 | 7 档 | 8 档（补 17 过渡档）+ 行高列 + 分层规则 + 圆体字标 |
| 布局 | 单骨架 | 4 档布局轴 + 断点降级 |
| 派生层 | 未定义 | EPG / 频道 / 分组派生 token 成体系 + 状态淡底 token `--color-{ok,warn,danger}-soft`（已落仓库） |
| 可执行性 | 原则描述 | 22 条判据 + ΔE + 3 条静态闸门 + 离网间距棘轮 + 10 组穷举审计 + 未设闸门清单（3 项） |

## 14. 规范维护与回写（本地工作区 `design-system/`）

本文件是设计规范的唯一正文（随仓库分发）。配套的审计脚本与交互式规范站只在本地工作区 `design-system/`，不随仓库分发：

```
design-system/
├── index.html                 交互式规范站（离线可开；自身只吃 token，可切皮肤/明暗）
├── DESIGN-SYSTEM.md           工作区副本（= 本文件，仅头部与 §14 措辞略有不同）
├── README.md                  用法 · 结构 · 重跑 · 回写说明
├── tokens/  tokens.json（事实源）· theme-extracted.json（抽自 theme.css）· tokens.css / tokens-data.js（生成物）
├── reports/ contrast-report.md / .json（220 次判定 + ΔE）· spacing-audit.md / .json
├── assets/ doc.css · doc.js · shots/ QA 截图
└── scripts/ extract_theme.py · build.py · audit_spacing.py · qa.cjs · qa-contrast.cjs
```

```bash
python3 scripts/extract_theme.py     # 读 theme.css + 00-core.js → theme-extracted.json
python3 scripts/audit_spacing.py     # 只读 theme.css：间距离网清单 → reports/spacing-audit.{md,json}
python3 scripts/build.py             # → tokens.css / tokens-data.js / contrast-report.{json,md}
node scripts/qa.cjs                  # 真开页面：渲染断言 + 切肤断言 + 无溢出 + 截图
node scripts/qa-contrast.cjs         # 文档自身文字对比度：10 组 × 34 项
```

> 仅用 Python 3 标准库；QA 脚本需本机 `playwright-core` 与系统 Chrome。脚本只读仓库，不写仓库。
> 改 `theme.css` 的色板 / 状态淡底后：重跑审计并核对 10 组 × 22 条仍全过；改规则后：同步 §15 变更记录与本地 `tokens.json` 的 `changelog`。三条静态闸门在 `tools/test/run.sh`，改规范档位时同步 `tokens.lint.js` / `skin-palette.test.js`。

## 15. 版本与变更记录

### v1.2.0（2026-12-20）—— 色板三处校准 + 状态淡底 token + 闸门扩容

| 项 | 落盘内容 |
|---|---|
| 青瓷浅色品牌 | `#0f8f84 → #0d786f`，`brand-soft → #0d786f17`，`--skin-frame-color` 同步；5 条（3.98 / 3.46 / 3.98 / 3.50 / 3.56）→ **5.34 / 4.64 / 5.34 / 4.69 / 4.72** |
| 深色 ink-2 | default / celadon / indigo `#98a2b3 → #a2abbb`、graphite `#A6AFBC → #B2B9C5`、paper `#B5AE9C → #B9B3A2`；`ink-2 on surface-2` 5.90–6.26 → **6.61–6.65**；ink-2 ↔ ink-3 ΔE 更开（graphite 4.1 → 8.0） |
| 状态淡底 token | `--color-{ok,warn,danger}-soft` 落 `theme.css` `:root`（不进 `@theme`：Tailwind 会给 color-mix 值生成浅色 hex 兜底）；7 处用法改 token，6 / 12 / 18% 统一 12% |
| 肤色闸门 | `SKINS` 6 → **10 块**（celadon / indigo 与 default 同明暗合并）、`AA` 19 → **22 条**（含 `brand on brand-soft` 按 surface 合成 alpha）、新增 B2 色相皮肤 brand ΔE；反向验证旧值红在同样的 5 + 1 条 |
| 间距 lint | `tokens.lint` 第 7 类 `offGridSpace`：padding / margin / gap 奇数 ≥ 3，**棘轮基线 30**（13 条 7/9/11/13 + 17 条 3/5）；未设闸门清单 4 → 3 项 |
| 规范回写 | 仓库 `DESIGN.md` 由 alpha 版替换为 v1.2（保留文件名，frontmatter `version: 1.2`） |
| 审计结果 | **220 / 220 通过，10 / 10 组**（判据一条未改）；ΔE 22 / 22 |

### v1.1.0（2026-12-20）—— 评审后补齐 7 处缺口

| 项 | 改了什么 |
|---|---|
| A1 行高 | 8 档字阶各加「行高」列（16 / 18 / 20 / 21 / 21 / 22 / 24 / 28px）；标注未 token 化、未设闸门（`theme.css` 现状 20 种 line-height 取值） |
| A2 17px | 降级为「库存裸值」：无 `--text-*` token，禁写 `var(--text-17)` |
| A3 状态淡底 | 补 `--color-ok-soft / warn-soft / danger-soft` 建议 token；实测现状 6 / 12 / 18% 三档散落 |
| A4 判据 19→22 | + `brand on surface-2`、`brand on brand-soft`（按 surface 合成 alpha）、`ink-2 on surface-2`（均有真实落点）；10 组 × 22 条 = 220 次判定：210 过 / 10 未过；`build.py` 支持 `over` 合成；新发现深色 5 组 `ink-2 on surface-2` 5.90–6.26 未达 6.4 |
| B1 间距审计 | 新增 `scripts/audit_spacing.py` → `reports/spacing-audit.md`：515 条声明 / 31 种 px 值 / **13 条落在 7·9·11·13** / 17 条落在 3·5；§6 / §12 口径从「违规」改为「未设闸门的约定」 |
| C1 任务路由 | §0.5 任务索引（9 项任务 → 章节 + 要点） |
| C2 反例 | §9.1 反例 do/don't 7 条 |
| C3 变更记录 | 本节 + `tokens.json` `changelog` |
| 基准 | 随仓库推进至 **v2.1.4（`db6f65c`）**；`theme.css` 仅末尾新增全屏 `fs-mode` 规则，10 组色板与 40 图标逐值未变 |

### v1.0.0（2026-12-20）

首版：与 Nemo v2.1.2（`ba40f48`）`theme.css` 逐值对齐——5 皮肤 × 2 明暗、8 档字阶、4 档圆角、19 条判据、ΔE 22 条、3 条静态闸门。
