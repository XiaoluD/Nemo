---
area: ui
type: feature
since: v2.1.7
---

侧栏频道列表给能回看的台挂「回看」标识（与节目指南已播块的角标同一判定）。

- `31-sources-ui.js` 的频道行模型补 `replay` 字段（`catchupReplayable(pick.ch)`）：央视频 17 套
  （CCTV1–10、14–17、4K/16 4K/8K）直接算，其他源按清单声明 + 探测缓存
- `Sidebar.vue` 在节目名后的 `.meta-row` 挂 `.re-chip` 小胶囊（品牌浅底 + 品牌字，micro 字号，600 字重）
- 网格形态（96px 小卡）隐藏，与 `.live-chip` 同策略；选中行（`.chan.on`）胶囊改用选中态墨色
- 样式写在 `theme.css`（`.re-chip`），`npm run build:lib` / `build:theme` 重建产物；单测沿用 `catchupReplayable` 用例
