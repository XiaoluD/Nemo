---
area: playback
type: feature
since: v2.1.6
---

回看节目可以拖进度条了：回看中控制条顶部出现进度条（当前时间 / 总时长 + 滑块），拖动或点击即可跳转。

- 进度条只在**回看**（央视频 7 天回放，App 内嵌 mpv）显示：`#seekbar` 放在 `Screen.vue` 的 `.playbar` 顶部留白（绝对定位，不挤动下方按钮；影院左让位 / TV 隐藏 / pb-idle 淡出自动沿用）；直播与网页版不显示
- 读：`mpvCall('media')` 的快照里已有 `pos` / `dur`，原生回 `window.__mpv('media', json)` 时刷新读数（每秒 2 次，链式 `setTimeout` 不叠轮）。不用 `getopt` 读 `time-pos`：读不到时原生按错误上报并弹报障卡，回看播完那一瞬在途的读取会撞上内核空闲
- 写：`setopt` 写 `time-pos` 绝对定位（内嵌 libmpv 对 VOD 清单支持 seek，实测可任意来回跳）。拖动中只预览时间，松手（`change`）才发一次 seek；值带 ≤0.01s 递增尾巴绕开原生 `set_option` 的「值相同不下发」去重缓存；seek 后 800ms 静默轮询防旧读数把滑块拽回去
- 状态时机：`mpvPlay()` 里按地址是否带 `playbacktime` 决定显示/收起；首帧后开始轮询；切台、失败、回看播完（`ended`）收起；回看播完正常显示「回看结束」不再弹报障卡
- 样式源 `web-next/src/theme/theme.css` + 组件源 `Screen.vue` 已重建 `b-theme.css` / `b-stage.js` 与指纹清单；单测补 `replayIsUrl` / `replayClock`（28 条全过）；真机（App 2.1.6）验证拖动、点击跳转、暂停/恢复、播完、切直播
