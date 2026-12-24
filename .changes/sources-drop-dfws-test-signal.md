---
area: sources
type: fix
since: v2.1.5
---

删掉东方卫视的 bestv 测试信号线路。

- 移除 `http://bp-resource-dfl.bestv.cn/155/3/video.m3u8`：实测画面是静止循环的测试信号
- 保留 `http://bp-resource-dfl.bestv.cn/148/3/video.m3u8`（东方卫视 4K 超高清实时直播，1920×1080）为第一线路，`/ysp/dfws.m3u8` 央视频中继为第二线路
- 内置源规模：97 个频道 / 132 条线路（卫视 35）
