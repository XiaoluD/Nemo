---
area: feature
type: feat
since: v2.1.5
---

内置源扩展 + 央视频「投屏」worker 本地接入：

1. `web/playlists/cctv.m3u` 63 个频道 67 → 93 条线路：
   - 东方卫视加官方备用路径 `bp-resource-dfl.bestv.cn/148/3/video.m3u8`；浙江卫视加官方备用
     `ali-xwl.cztv.com/live/channel011080Plxw.m3u8`（均实测 200 + 首片 0x47 + 1080p h264 25fps）。
   - 卫视分区重排：有官方 CDN 直连的频道（湖南 4K / 浙江 4K / 浙江 / 东方 / 黑龙江 / 西藏）
     排最前，官方线互为备用、中继垫底；其余卫视按热门排序（湖南、江苏、北京、安徽、广东…）。
   - CCTV1-17（CCTV6 除外）/ CCTV4K / CGTN 六套共 24 台追加 `/cast/<台>.m3u8` 投屏线路（后于 2026-12-23 晚改为首选，见 ui-2sat-cast-default-coldstart.md）。
2. 新增 `src-tauri/src/cast.rs`：懒启动 `web/cast/worker.py`（python3 ≥3.9，源自
   waastudios/ysptp-docker v9.5.0，sha256 见 `web/cast/vendor/UPSTREAM.json`），等 `/health`
   ready 后 `/cast/<台>.m3u8` 回 302 到 worker 回环端口；worker 自行按 Host 头写出
   `http://127.0.0.1:<port>/proxy.ts?=…` 分片地址，Rust 不代理分片。启动时后台预热，
   失败退避 15s，worker 空闲退出后下次按需重拉。数据目录 `…/nemo/cast-device`。
3. `web/js/04-playurl.js`：`/cast/<台>.m3u8` 补全成绝对地址再交给 mpv；
   `web/js/40-playback.js` 换线按钮对投屏线路显示「默认源 · 投屏」。
4. `web/sources.json` 说明文案与两处行数断言同步为 93；`cctv.m3u` 头部注释改为
   「63 个频道 / 93 条线路」，不再写「63 台」。
