---
area: playback
type: fix
since: v2.1.1
---

央视频中继只走本地路径：删除远程中继（`<中继主机>/akira/relay/ysp-`）的全部代码，并修掉「备用 CDN 永远轮不到」的候选截断 bug。

- 用户裁定（2026-12-18 晚）：只允许本机取票换票这一条路，不允许再碰远程中继。
  - `relay/ysp.rs`：删除 `REMOTE_BASE` / `REMOTE_GAP` / `REMOTE_BACKOFF`、`fetch_remote()`、`warm_remote()`、
    `Slot` 的 `remote_manifest` / `remote_at` / `remote_fail_at` / `remote_error`，以及 `manifest()` 的
    远程回退分支与 `remote_why()`；`main.rs` 启动不再 spawn 预热线程。
  - 502 文案只写本地原因：`央视频中继暂不可用：本地路径 <原因>`；熔断 / 半开 / 分片路不通期间清单层
    零取票、零刷新、只回 502（原「改走远程」出口删除）。
  - 票池 / 票据复用 / 单频道 403 冷却 / 进程级闸门 / 分片预算 / 死片负缓存全部保留不变。
- 修 `segment_candidates()`：原来先 `truncate(limit)` 再按 `prefer` 排序，而 `flip_host` 出来的备边
  排在最后 —— 限 2 时两个候选落在同一主机，备用 CDN（`bk…`）一次都没试过。真机 20:55 cctv4 本地清单
  200、两候选都是 `live-dtocnc-cdn.ysp.cctv.cn` 连续 403 → 换票仍 403 → 两片判死 → 502。
  现在每个来源地址与它的 `bk` 翻转地址成对交错、优先主机排前、**排完再截断**，2 个候选恒为「主边 + 备边」。
- 去掉「降级态 `(1, 1)` 且不再换票」：第一片失败后每片只给 1 个候选（还是刚失败的那一侧），备边再也
  轮不到、票也换不了；现在每片固定 1 轮 × 2 候选，换票只受 `reticket_gap`（4→60 s 翻倍）约束，
  换票后第二次尝试同样 1 轮 × 2 候选。
- 新增单测 `segment_candidates_always_include_backup_cdn_edge`（含 prefer 指向备边、只有一份地址两种情形）。
- 只读诊断日志（清单 / 分片的耗时、大小、Content-Type、正文前 160 字）保留。
- 网页/PWA 分支 `web/js/04-playurl.js`（`!window.__yspRelay`，浏览器里没有本机中继）未改；
  Tauri 应用注入 `window.__yspRelay = true`，不进入那一支。
