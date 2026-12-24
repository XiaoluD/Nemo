---
area: sources
type: change
since: v2.1.5
---

内置默认源「地方台」分区补 5 条官方直连（2026-12-23 晚 · 二）：

1. 新增（`web/playlists/nemo.m3u` 地方台分区末尾，均去代理真直连实测可播）：
   - 兰州文旅（`liveplus.lzr.com.cn/wlpd/HD/live.m3u8`，1080p，与兰州新闻同域 2.0Mbps）
   - 宜昌三峡综合（`liveplay.ycrmt.cn/sxgd/zhpd.m3u8`，1080p，1.86Mbps）
   - 宜昌三峡文旅生活（`liveplay.ycrmt.cn/sxgd/lysh.m3u8`，1080p，1.31Mbps）
   - 广州综合（`tencentplaybusiness.gztv.com/live/zonghes.m3u8`，720p，1.13Mbps）
   - 浙江国际（`ali-m-l.cztv.com/channels/lantian/channel10/1080p.m3u8`，1080p，1.04Mbps）
2. 规模：107 条线路 / 73 个频道名（海外 4 + 央视频 30 + 卫视 35 + 地方台 8）；聚合后 71 行。
3. 台标：新增 5 张（`tools/logo-src` + `web/logo/{tv,ink}`，66 张）；广州综合/浙江国际走默认「去文字图形」规则，宜昌×2/兰州文旅走 SQUARE_TILE 整幅；`ink.js` BUNDLED 同步。
4. 不收录：潮州公共（0.15Mbps）、长沙新闻（复测 403）、新疆 5/8（裸 IP 同流 8.8Mbps）、湖南经视（第三方微赞）、福建/厦门 3 条（第三方）、贵州 4K（测试流）、白城/四平/哈尔滨影视（画质低）。
5. 港澳台：iptv-org 全量 hk 21 / tw 29 / mo 6 条真直连实测，可用 0（港 2 条为海外 FAST 且码率过高，台 4 条速率 0.01–0.17Mbps，澳门 TDM 全超时）。
6. 同步：`web/sources.json`、`docs/verify-nemo.mjs`（107 行）、`logo-local.test.js`（BUNDLED 66 / 107 条 / 73 频道）、手册/用例；`npm run build:all` 重建 vendor。
