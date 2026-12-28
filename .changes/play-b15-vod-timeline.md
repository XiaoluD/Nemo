---
area: playback
type: feature
since: v2.1.8
---

回看（时移）态下的进度条按原型 B15 重做成 128px 三层时间轴：刻度层 + 6px 轨（缓冲 + 品牌色填充 + 16px 把手）+ 底行绝对钟点读数。直播态仍是原来那条 84px 播放条（叠加 P03 浮字带后贴其上方），只在 `body[data-state="vod"]` 时切换。

**怎么进入回看态**

`replayBarReset(url)`（换节目 / 换台 / `startReplay` 拼出带 `playbacktime`/`playbackend` 的地址时调）现在会：解析 URL 里的起止 epoch 秒得到 `replayStart` 与初始 `replayDur`（首帧前就有读数与刻度）、给 `body` 打 `data-state="vod"`、显示 `#seekbar` 并清 `--buf`；`replayBarHide()`（播完 / 失败 / 切直播）删掉 `data-state` 并清空刻度。直播态没有这个属性，样式与行为完全不变。

**128px 三层（`Screen.vue` 重写 `#seekbar` 内部，`#screen` 的子节点不变）**

- `.playbar`：`height: 128px`、底部渐变深色底（`rgba(12,14,18,.92)` → `.82`）和 1px 上沿描边，左内边距 168px 给底部播放键让位；`#nowbar` 在回看态整条隐藏
- 刻度层 `#seekTicks`：由 `10-mpv-pip.js` 的 `replayTicks()` 按 `replayStart/replayDur` 生成（5 分钟一根短刻度 1×6px；起点 / 整半点 / 终点为主刻度 1×10px 并带标签）。有起点时标签是绝对钟点（`19:00 / 19:30 / 19:34`），拿不到起点时回落成相对 `m:ss`；指纹 `round(dur)|start` 不变就不重排
- 轨道层 `.seek-rail`（44px 高命中带）：轨道 6px 圆角胶囊，缓冲段 `--buf`（原生 media 快照暂无 buffered 字段，先恒为 0%）+ 填充段 `--p`（品牌色）；把手 16×16 白圆 + 2px 品牌色环，中心落在 `--p`；上面盖着原生 `input[type=range]`（透明、高 44px），拖动 / 键盘逻辑沿用原来的 input / change 绑定
- 底行 `.seek-row`：`回看 · 19:17 / 19:34`（当前绝对钟点 / 终点钟点），13px 字号、等宽数字；`#seekCur` / `#seekDur` / 气泡共用 `replayAbsClock()`
- 悬浮气泡 `#seekBubble`：拖动时才显示（`.seekbar.drag`），文案为当前钟点，浮在播放条上沿之上 144px
- 拖动态：`.drag` 时轨道加粗到 8px、把手上浮放大 1.15、气泡淡入；`replayPaint()` 同时把位置写进 `#seekbar` 的 `--p`、切换 `.drag`、更新读数与 `aria-valuetext`（读屏读绝对钟点）。拖动中轮询不回写滑块 / 读数（沿用原 `replayDrag` 守卫）；松手（change）先 `replayPaint(sec)` 就地摘掉 `.drag`，再下发 `replaySeekTo(sec)`（`mpvOn=false` 时后者会直接 return，不先画的话气泡会常亮）

**交互**

- 点刻度层任意位置直跳：`50-bindings.js` 给 `#seekTicks` 绑 click，按 `(clientX - rect.left) / rect.width × replayDur` 调 `replaySeekTo()` + `pbWake()`。rect 在 `pointerdown` 时先记下——影院布局点舞台空白会在捕获阶段收起频道库浮卡（`14-shell-mobile` 的 `setupVariantRailDismiss`），播放条随之从 372px 左缘滑到 64px、整条变宽，click 才量的话点在 25% 会跳到 42%
- 回看态键盘 ← / → 改成 ±10s（Shift ±60s），调 `replaySeekTo()` 并 `pbWake()`，不再动音量；直播态仍是音量 ±5。`51-keys.js` 的 `handleShortcut(key, ev)` 多接一个事件参数（原生 `__nemoKey` 只传 key，恒 ±10s）
- 刻度与底行都在 `.playbar` 内，`screenClickTarget` 早已排除 `.playbar`，不会误触「点画面暂停」

**与原型规格的偏差**

- 原型底行右侧那 4 颗 44×44 图标按钮**没有**新增：沿用原有 `.playbar` 的可见 `.ctl`（暂停 / 重试 / 全屏，无桥时 pip/hq 隐藏），仍 40×40；底行 20px 起、控件从 168px 起，实测文字与 5 个可见控件不相交
- 缓冲段 `--buf` 恒 0%：`window.__mpvMedia` 只有 `w,h,fmt,pix,fps,kbps,dur,pos`，没有缓冲字段；样式已备好，原生侧补字段后填 `--buf` 即可
- 原型里直播态也有 B15 只读轨，本次**没做**：直播态保持原播放条 + P03 的 2px 进度线；B15 只在回看态（`data-state="vod"`）出现
- 回看态 `.screen` 仍铺到窗口底，128px 播放条压在其下沿作为底部渐变遮罩（与 P03 同构，画面不再给播放条让位）

**闸门**

- 单测 `bash tools/test/run.sh` PASS（tokens lint 全 OK：字号 / 圆角 / 动效时长 / 过渡曲线 / 未定义变量均 0，离网间距 30/30）
- `tools/smoke/rail-manage.js` 的「列表下沿 = 画面下沿」改判 `screenBottom - 60`（理由同 `.changes/play-p03-floating-nowbar.md`）
- `10-mpv-pip.js` 仍无 `setInterval(`（回看轮询是链式 `setTimeout`）；`10-mpv-pip.js` 没有反调上层函数（刻度点击与键盘都在 50 / 51）
- 探针（1440×900，classic 浅 / 深 / cinema / focus）：回看态轨道 6px、填充 506/1012、把手中心 902 = 50%、拖到 75% 读数 `回看 · 19:25`、气泡 / 轨加粗 / 把手 1.15 都生效、拖动中轮询不回写、松手 `.drag` 摘掉、← / → / Shift+→ 的 seek 目标 1030 / 1010 / 1080 且音量不变、刻度层 25% 直跳 510s、`replayBarHide()` 完整复位，`pageerror` 0
- 模型不能读图，实际观感请在真机里目视
