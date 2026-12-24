---
area: feature
type: feat
since: v2.1.5
---

内置源补两台卫视 + 投屏线路设为央视频首选 + 投屏冷启动提示（2026-12-23 晚）：

1. **内置源 63 → 65 个频道 / 93 → 95 条线路**：新增 2 个官方直连卫视
   - 延边卫视 `https://srs.iybtv.cn/video/YBTV11/index.m3u8`（官方域，实测 200 / 首片 0x47 / 1080p h264 25fps）
   - 西藏藏语卫视 `https://live.vtibet.cn/live/ZYWS20261016.stream.m3u8`（同上，实测 1080p h264 25fps）
   - 两台排在卫视官方直连组末尾（浙江 4K→浙江→东方→黑龙江→西藏→延边→西藏藏语），其余卫视热门顺序不变。
   - 台标资产补全：`tools/logo-src/{延边卫视,西藏藏语卫视}.png` → `tools/make-mark-logos.py`
     生成 `web/logo/{tv,ink}/*.png` 256×256；延边卫视文字本身带彩色，在 RECT 表按行切（y<134 只留图形）。
     随包台标 56 → **58 张**，`web-next/src/lib/ink.js` 的 BUNDLED 白名单同步，`web/vendor/b-*.js`
     重新构建（`npm run build:all`）。断言：`logo-local.test.js`（BUNDLED 58、卫视 33、清单 95 条）与
     `docs/verify-nemo.mjs`（95 行）同步。

2. **投屏线路设为央视频首选**：24 台（CCTV1-17 除 CCTV6 / CCTV4K / CGTN 六套）在 `cctv.m3u` 中
   `/cast/<台>.m3u8` 排在 `/ysp/<台>.m3u8` 之前 → 默认走投屏 worker，换线按钮可手动切回中继；
   其余 6 台央视（CCTV6 等）仍只有 /ysp。`cctv.m3u` 头注释与 `sources.json` note 同步。

3. **投屏冷启动提示**（`src-tauri/src/cast.rs` + `40-playback.js`）
   - `/cast/index.json` 改非阻塞：ensure 占锁（冷启动中）直接回 `{ready:false, starting:true}`；
     新增 `/cast/warm` 后台预热立即返回。
   - 前端选到 `/cast/<台>.m3u8` 先查状态：未就绪时浮层显示「首次启动，大约需要 15s 左右 /
     请静坐稍等，请勿频繁切台」，调 `/cast/warm` 并每 450ms 轮询，就绪后再 `mpvPlay`；
     切台自增 `castWaitSeq` 作废旧等待；30 秒超时仍交给 mpv。
   - `mpv/mod.rs`：`/cast/` 线路首帧超时 15 → **40 秒**、单次 `network-timeout` 同步 40（普通线路
     保持 15），覆盖 worker 就绪后首个台现场换票（约 10 秒）+ 首片，避免慢启动被误判失败。
   - **P0 自动换线暂缓**：内嵌播放器的失败自动换线（前端 failover）与中继失败退避/`/ysp/health.json`
     均已撤回，`failPlayback` 恢复为仅浏览器端换线；投屏默认线路失败时只显示原因，不再自动切回中继。
