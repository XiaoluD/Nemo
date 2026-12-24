---
area: sources
type: change
since: v2.1.5
---

内置默认源扩充并更名（2026-12-23 晚；当晚复核后撤下海外两条）：
1. **更名**：「默认源」→「小丑鱼精选」，清单 `web/playlists/cctv.m3u` → **`web/playlists/nemo.m3u`**（id 仍为 `cctv` 以兼容本地存储）。
2. **新增「海外频道」分区**（放在清单最前，4 条线路）：CGTN 阿拉伯语/法语/俄语/西班牙语（官方直连 1080p，与央视频同名频道聚合合并为同一行，3 条线路＝直连 1080p（默认）/ /cast 投屏 / /ysp 中继）。
   - 原同批加入的 ABC News Live 1/2/4-10（九路）与 BFM TV 当晚实测**国内直连带宽不足**：ABC 需 ~6Mbps、BFM 需 ~8Mbps，本机直连 IPv4 仅 1–2Mbps、单分片 3.7MB 要 8–15s；mpv 首帧 18–35s 撞 15s 超时，实际打不开 → 已撤下（清单/台标/白名单/脚本同步移除）。早前「直连可通」结论是测试 shell 带 HTTP 代理环境变量所致，已用去掉代理变量的方式重测。
3. **新增「地方台」分区**（清单最末，3 条）：赤峰新闻综合 / 荆门新闻综合 / 兰州新闻综合（均直连 1080p）。
4. 规模：清单 65 频道/95 条 → **68 个频道名 / 102 条线路**；聚合去重后 66 行（湖南/浙江 4K 频点与同名台合并），央视频 26 + 卫视 33 + 海外频道 4 + 地方台 3。
5. 台标：`tools/make-mark-logos.py` 新增 SQUARE_TILE（地方台整幅 256×256）；随包台标 58 → **61 张**（CGTN 四语复用 CGTN.png）；`ink.js` BUNDLED 同步。
6. 同步：`web/sources.json`（name/note/file）、`cast.rs` include_str、`web-next`（m3u.js / App.vue / vite.config 注释）、`docs/verify-nemo.mjs`（102 行）、`logo-local.test.js`（BUNDLED 61 / 102 条 / 68 频道）、手册/用例/威胁模型；`npm run build:all` 重建 vendor。
7. 验证：`tools/test/run.sh` PASS、`verify-nemo` 28 PASS、`cargo test` 68 passed；无头浏览器冒烟（`probe/smoke-overseas.js`）：海外 4 行、地方台 3 行、聚合 66、台标全部加载；CGTN 四语与地方台 3 台直连实测可播。
8. 安装：tauri build → 替换 `Contents/MacOS/nemo` 与 `Contents/Resources/web`、ad-hoc 重签通过、重启 App（静态服务 `/playlists/nemo.m3u` 200、旧 `/playlists/cctv.m3u` 404）。备份 `dist/小丑鱼-before-overseas-20261223-214531.zip`。
