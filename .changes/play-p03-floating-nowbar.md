---
area: ui
type: change
since: v2.1.8
---

桌面直播态（经典 / 深色 / 影院，窗口 ≥961px、未全屏）的播放信息条改成「浮字无底」：不再在画面下面占一条不透明的带子，而是压在画面下沿最后 60px 上的两行浮字 + 一根 2px 进度线，画面上方的区域一点不让（原型 P03，用户选型）。

**画面与信息条的位置**

- `.screen` 铺到窗口底（1440×900 下高度 776 → 836），信息条 `.nowbar` 改成叠在画面下沿的 60px 浮字带（840–900）；原本压在画面内的 `.playbar` 上移 60px 贴到浮字带上沿（840），不再与浮字打架。`.rail` 的 60px 页脚带与列表下沿（840）不变，四者仍在同一条水平线上
- 浮字带本体：无底色（`background-color: transparent`），只留一层向上渐隐（`linear-gradient(to top, rgba(0,0,0,.62), transparent)`，高 120px 贴底），文字全白 + 轻微投影；影院段原来的 `::before` 毛玻璃、`::after` / `.stage::before` 的暗角一并撤掉
- 两行排布：行一「台名 + 收藏星」（台名 18px 字号档 `--text-brand`、字重 500、独占一行 `flex-basis: 100%`，原来 `.now-main::after` 的竖分隔线去掉）；行二「节目单图标 + 节目名 + 时刻 · 接下来 · 剩余」，节目单图标挪到行尾（`order: 9`）
- 行二新增 `.prog-meta`（`NowBar.vue` 里挂在 `.now-prog` 内部，未动 `.nowbar` 的 4 个直接子节点）：`19:12 / 19:30`（当前钟点 / 本档结束，每秒刷新）/ `接下来 <下一档>` / `-4:31 剩余`。数据只读 `state.current`、`state.epg`、`nowProgram()`、`epgListFor()`，不新增事件订阅
- 底部进度线 `.nowbar::after`：左右各留 20px、距底 8px、高 2px 圆角胶囊，品牌色填充到 `--now-pct`（本档已播百分比，由 `renderNowLine()` 写进 `#nowbar` 的 CSS 变量）；鼠标未闲置时加粗到 4px（`scaleY(2)`），闲置淡出时收回 2px，始终留在画面下沿

**闲置淡出**

`body.pb-idle` 时浮字带的交互件（收藏星 / 节目单图标 / 源切换 / 右侧控件）与「剩余」一起淡出（opacity 0、不可点），只留下台名、节目名、时刻与 2px 进度线；鼠标一动 `pbWake()` 恢复。播放条自动隐藏的判定（`pbCanHide`）没有改。

**回退**

信息条命中条件带 `:not(:has(#watchBar:not([hidden]))):not(:has(#epg:not([hidden])))`：节目单面板或「一起看」工具条展开时整段不命中，信息条与画面回到原来的流式布局（实测 classic 展开节目单：`.screen` 724、`::after` 无、`.playbar` bottom 0）。全屏（`fs-mode`）与窄屏（≤960px）、TV 模式都不在名单里，行为不变。`:has()` 不被支持时同样落回原布局。

**与原型规格的偏差**

- 字号按主题 token 档位落：原型 24 / 21 / 18 / 19 → `18 / 15 / 13 / 13`（无 24/21/19 档）
- 原型的进度线在真机上按 `start/stop` 的 `Date.now()` 实时算，不依赖原型里的 250ms 仿真拍
- 节目名在深色影院段原来被 `html[data-layout=cinema] .nowbar .prog-text .pt` 压到 12px，本段连 `.pt` 一并覆盖回 15px，三布局一致
- 经典 / 深色两套皮肤在 961px 以上还有五套皮肤相框（`.screen::before`）、卡纸条（`.stage::before`）、`.stage` 的 12px 内边距与 `.rail` 60px 底带，本次**没有**一起改；浮字带会叠在这些装饰之上
- 模型不能读图，实际观感请在真机里目视

**闸门**

- 单测 `bash tools/test/run.sh` PASS（tokens lint 全 OK，离网间距棘轮 30/30 未增）
- 改了两条冒烟断言，理由都是「列表下沿 = 画面下沿」这条旧对齐随画面铺到底后变成「− 60」：`tools/smoke/layout-themes.js` 与 `tools/smoke/rail-manage.js` 的 `listBottom === screenBottom - 60`
- 重采基线：`tools/test/fixtures/responsive.json` 只改 1440 / 1080 的 `.screen.h` 776 → 836 两行；`face-style-now.json` / `face-style-stage.json` 因 DOM 与外观有意变更整份重采（同时吸收基线里早已过期的 42 / 60 处 playbar/screen 旧差异）
- 冒烟 `run-web.sh` 失败项 9 → 7（`rail-manage`、`responsive` 转绿；剩余 7 项是改动前基线里就有的预存失败：stage 地址行、drawers-shape、guide-workspace、layout-themes 分组吸顶、tv-mode、face-style rail / drawers）
- 探针（1440×900，classic 浅 / classic 深 / cinema / focus 四组）：直播态 196 项全过，`pageerror` 0
