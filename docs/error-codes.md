# 小丑鱼错误码注册表（Error Code Registry）

> 版本 v1.1 · 2026-12-24 · 配套 `README.md` §6.2 / §6.9 · 机器校验：`scripts/check-error-codes.sh`（见 `adoption-checklist.md`）
> **本表是契约**：`code` 只增不改。改语义 = 发新码，旧码标 `deprecated`，数字不复用。
> **v1.1（QA 复核后修订）**：新增 6 码（SYS-018 / MPV-111 / REC-414…417，合计 **90**）；订正 6 处行号锚点；REC-412 触发条件改为「P1 新增自检」；文案列「（不弹界面 · ui: none）」行由生成器跳过；级别/上报 列允许带括号说明（校验规则 3 已定义归一化）。**码号与语义一律未改**。

## 使用规则（读这里）

1. **构成**：`NEMO-<AREA>-<NNN>`（`AI` 为 2 字母，其余区 3 字母）。区段：`SYS 0xx` · `MPV 1xx` · `REL 2xx` · `EPG 3xx` · `REC 4xx` · `UPD 5xx` · `AI 6xx` · `WEB 7xx` · `NET 8xx` · `WIN 9xx`。
2. **每一行九列缺一不可**：`级别` / `用户可见文案` / `恢复动作` / `是否上报` 任一为空 → 该码不许上线。
3. **用户只看两样**：`用户可见文案` + `报障码 NEMO-XXX-NNN · 事件 ID <6位十六进制>`。`detail` 只进日志。
4. **恢复动作是按钮/可点项**（`重试`、`换台`、`换源`、`打开设置`、`导出诊断包`、`用外部播放器打开`、`无`），由 `web/js/00-errors-text.js` 渲染。
5. **「上报」列含义**：在**零遥测**前提下，指「是否随用户手动导出的诊断包带出」。`否` = 不落诊断包（只进主日志/或只计数）。
6. **`event` 列**：JSONL 的 `event` 字段值（点分小写，过去式/名词短语）。**改文案不改 event**。
7. **代码锚点**：`文件:行` 为 HEAD `a80516a` 时的位置；重构后以「函数名/常量名」为准。

**典型用户看到的样子**

```
⚠ 这个台 15 秒没出画面
可能是源站已下线、限速，或这条线路当前拥堵。
试试：重试 · 换台 · 用外部播放器打开
报障码 NEMO-MPV-101 · 事件 ID 8f3a1c
```

---

## SYS — 系统 / 壳层（0xx）

| code | 子域 | 触发条件（代码锚点） | 级别 | 用户可见文案 | 恢复动作 | 可重试 | 上报 | event |
|------|------|--------------------|------|-------------|---------|:---:|:---:|-------|
| NEMO-SYS-001 | 壳层·兜底 | 未归类错误：`unknown action/mpv op/appupdate op`（`bridge.rs:476,479,580,823`）、`bad request`（`bridge.rs:74`）、任何没有被映射到的 `Err(String)` | WARN | 操作没有成功，已记录 | 重试 · 导出诊断包 | ❌ | 是 | `sys.unclassified` |
| NEMO-SYS-002 | 崩溃 | 上次运行 panic / 信号终止：本文 §6.5 panic hook 写 `last-crash.json`，下次启动 `boot::check_last_session()` 读到 | ERROR | 上次运行异常退出，已生成崩溃记录 | 导出诊断包 · 知道了 | ❌ | 是 | `boot.prev_crash` |
| NEMO-SYS-003 | 异常退出 | 上次 `clean_exit=false` 且无 crash 记录（强杀 / 断电 / 任务管理器结束） | WARN | 上次没有正常退出（可能被强制结束） | 无 | ❌ | 是 | `boot.prev_unclean` |
| NEMO-SYS-010 | 本地服务 | 固定端口 39107 被占，退回随机端口（`static_server.rs:41-47`）→ 设置会重新开始记 | WARN | 本地端口被占用，已换端口运行（设置需重新记住） | 重启应用 · 无 | ❌ | 是 | `http.port.fallback` |
| NEMO-SYS-011 | 存储 | 数据目录 / 日志目录不可写（`paths::data_root` 返回路径建不出、写入报错） | ERROR | 应用数据目录不可写，记录无法保存 | 打开设置（换目录）· 导出诊断包 | ❌ | 是 | `sys.data_dir.unwritable` |
| NEMO-SYS-012 | 存储 | 磁盘空间不足（导出诊断包写失败；或 `MIN_FREE_BYTES` 之外的一般写入 ENOSPC） | ERROR | 磁盘空间不足，操作没有完成 | 清理磁盘 · 重试 | ✅ | 是 | `sys.disk_full` |
| NEMO-SYS-013 | 配置 | 偏好读写失败（`prefs.rs` 落盘失败；网页 `localStorage` 写失败归 `NEMO-WEB-707`） | WARN | 设置没能保存，重启后会丢失 | 重试 · 无 | ✅ | 是 | `sys.prefs.write_failed` |
| NEMO-SYS-015 | 启动 | 本地静态服务起不来（`static_server.rs:35-60`，`:48` 连随机端口都 `?`）→ **fail fast** | ERROR | 本地服务启动失败，应用无法继续 | 退出 · 复制错误信息（原生 dialog，此时网页界面不存在，见 README §6.5 注） | ❌ | 是 | `http.start.failed` |
| NEMO-SYS-016 | 升级迁移 | 旧版数据接管失败（`paths.rs adopt_legacy_data_home` 任一异常；今日静默只 stderr） | WARN | 旧版本设置没能自动迁移 | 手动导入配置 · 无 | ❌ | 是 | `paths.legacy_adopt.failed` |
| NEMO-SYS-017 | 日志自身 | 写日志队列满 / 写盘失败，丢弃计数 `dropped>0`（自监控，见 README §7.3） | WARN | （不弹界面 · ui: none） | 无 | ❌ | 是（`meta.json` 的 `log_dropped` / `log_last_error`） | `log.dropped` |
| NEMO-SYS-018 | 本地服务·安全 | `paths::safe_join` 返回 `None`（路径穿越被拒，`static_server.rs:162-170`）或非法请求被拒（`431` 在 `static_server.rs:86`、`405` 在 `:102`） | WARN | （不弹界面 · ui: none） | 无 | ❌ | 否 | `http.request.rejected` |

---

## MPV — 播放内核（1xx）

| code | 子域 | 触发条件（代码锚点） | 级别 | 用户可见文案 | 恢复动作 | 可重试 | 上报 | event |
|------|------|--------------------|------|-------------|---------|:---:|:---:|-------|
| NEMO-MPV-101 | 首帧 | `loadfile` 后 15 秒无首帧（`mpv/mod.rs:514-529 arm_load_timeout`；实测 16.2% n=511） | ERROR | 这个台 15 秒没出画面——源站可能已下线、限速，或线路拥堵 | 重试 · 换台 · 用外部播放器打开 | ✅（一次） | 是 | `mpv.loadfile.timeout` |
| NEMO-MPV-102 | 加载失败 | `END_FILE reason=ERROR`（`mpv/mod.rs:916-967`）且非 TLS 类 | ERROR | 这个台播放失败（线路已断开或格式不被支持） | 重试 · 换源 · 换台 | ✅（一次） | 是 | `mpv.end_file.error` |
| NEMO-MPV-103 | TLS | mpv log message 命中 ssl/tls/certificate（`mpv/mod.rs:889-891`）→ `tls_hint` → `emit fail`（`mpv/mod.rs:953-959`） | WARN（转 INFO 若 http 重试成功） | 这条 https 线路握手失败，已改用 http 重试 | 自动降级重试（`10-mpv-pip.js:228-238`） | ✅（换协议一次） | 是 | `mpv.tls.downgraded` |
| NEMO-MPV-104 | 内核缺失 | 找不到 libmpv（`mpv/ffi.rs:257`，今日仅 eprintln） | WARN | 内嵌播放内核不可用，可用外部播放器观看 | 用外部播放器打开 | ❌ | 是 | `mpv.libmpv.missing` |
| NEMO-MPV-105 | 内核初始化 | `mpv_create` / `mpv_initialize` 返回失败（`mpv/mod.rs:309,315`，今日仅 eprintln） | ERROR | 播放内核启动失败，本机无法内嵌播放 | 重启应用 · 导出诊断包 | ❌ | 是 | `mpv.init.failed` |
| NEMO-MPV-106 | 渲染 | GPU 渲染上下文创建失败（`mpv/gl.rs:231-355`、`mpv/mod.rs:1103,1117`；软件回退已删） | ERROR | 图形渲染初始化失败，无法显示视频 | 导出诊断包 · 用外部播放器打开 | ❌ | 是 | `mpv.render.init_failed` |
| NEMO-MPV-107 | 停滞 | 已在播但 3 秒无新帧（`mpv/mod.rs:1165-1172`；暂停不算） | WARN | 画面卡住了（声音可能还在） | 换台 · 重试 | ✅（一次） | 是 | `mpv.render.stalled` |
| NEMO-MPV-108 | 命令 | `loadfile` 命令被拒 `rc<0`（`mpv/mod.rs:486-490`）；或 `get_property` 读不到（`bridge.rs:557`） | ERROR | 播放命令没有生效 | 重试 · 重启应用 | ✅（一次） | 是 | `mpv.command.rejected` |
| NEMO-MPV-109 | 画质 | `set_option {k}={v}` 失败（`mpv/mod.rs:395-398`）或网页侧画质开关被拒（`10-mpv-pip.js:341`） | WARN | 画质增强未生效（这项设置当前内核不支持） | 无（已自动回落） | ❌ | 是 | `mpv.option.rejected` |
| NEMO-MPV-110 | 流结束误报 | `END_FILE reason=EOF` 被当「播放已结束」（`mpv/mod.rs:840,948-950`；`10-mpv-pip.js:248-258` 中继 EOF 误报） | INFO | （不弹界面 · ui: none）已自动重连一次 | 自动补枪 | ✅（中继一次） | 否 | `mpv.end_file.eof` |
| NEMO-MPV-111 | 事件线程 | `event_loop` 退出：`ffi::load()` 为 `None` 直接 return、或 `mpv_wait_event` 返回空指针直接 break（`mpv/mod.rs:867,874`）→ 之后换台/切属性全无响应 | WARN | 播放内核已停止响应（需重开应用） | 重启应用 · 导出诊断包 | ❌ | 是 | `mpv.events.stopped` |

---

## REL — 央视频中继 / 票 / 分片（2xx）

| code | 子域 | 触发条件（代码锚点） | 级别 | 用户可见文案 | 恢复动作 | 可重试 | 上报 | event |
|------|------|--------------------|------|-------------|---------|:---:|:---:|-------|
| NEMO-REL-201 | 路由 | `/ysp/<id>` 或 `/seg/<id>/…` 的频道 id 不在内置表（`relay/ysp.rs:124,127,188,191`；`relay/mod.rs:161-164`） | WARN | 这个频道不在内置列表里 | 换台 | ❌ | 否 | `relay.channel.unknown` |
| NEMO-REL-202 | 取票 | 取票接口拒绝 / `iretcode≠0` / 取票超时（`relay/ticket.rs` 取票函数；`ysp.rs:420-435` 响应判定） | WARN（重试中）→ ERROR（耗尽） | 取票失败，正在重试 | 自动重试 · 换台 | ✅（退避 ≤3） | 是 | `relay.ticket.failed` |
| NEMO-REL-203 | 清单 403 | 票买到了但清单恒 403（`ysp.rs:150-156` 冷却 5 分钟；`ticket.rs:320` 教训） | WARN | 中继被上游风控，这个台暂停 5 分钟 | 换台 · 稍后自动恢复 | ✅（冷却后） | 是 | `relay.ticket.forbidden` |
| NEMO-REL-204 | 中继不可用 | 本地没有可用清单 → 回 502（`ysp.rs:171-177`） | ERROR（播放端重试中 WARN） | 中继暂时不可用，正在重试 | 自动重试 · 换台 | ✅（≤3） | 是 | `relay.manifest.unavailable` |
| NEMO-REL-205 | 分片 | `/seg/…` 取不到分片 → 502 `segment unavailable`（`ysp.rs:212`） | WARN | 这段画面没取到，正在补 | 自动续播 | ✅ | 是 | `relay.segment.unavailable` |
| NEMO-REL-206 | 清单超时 | 30 秒刷新窗口内拿不到新清单（`ysp.rs:28` 设计说明、`next_refresh_gap` 3.5–7s） | ERROR | 中继清单刷新超时 | 换台 · 重试 | ✅ | 是 | `relay.manifest.timeout` |
| NEMO-REL-207 | 分片预取 | 换票后预取「最新一片」失败 → 从清单剔除（`ysp.rs:303`） | DEBUG | （不弹界面 · ui: none） | 无 | ❌ | 否 | `relay.segment.prefetch_failed` |
| NEMO-REL-208 | 上游节点 | 非 403/404 的异常状态或传输错误（`ysp.rs:431,710-712`；节点级 403 见 `ysp.rs:472`） | WARN | 上游节点异常，已换节点 | 自动换边重试 | ✅ | 是 | `relay.upstream.error` |

---

## EPG — 节目单（3xx）

| code | 子域 | 触发条件（代码锚点） | 级别 | 用户可见文案 | 恢复动作 | 可重试 | 上报 | event |
|------|------|--------------------|------|-------------|---------|:---:|:---:|-------|
| NEMO-EPG-301 | 代理 | `/epgrelay?u=` 拉取失败 → 502（`static_server.rs:126-139`；今日只 eprintln，**不落盘**） | ERROR | 节目单源暂时不可用 | 重试 · 稍后自动刷新 | ✅（退避） | 是 | `epg.fetch.failed` |
| NEMO-EPG-302 | 解析 | EPG 文本解析失败（网页 `33-epg-domain.js` / 日历格式非法） | WARN | 节目单格式看不懂，已忽略今天这份 | 重试 · 无 | ❌ | 是 | `epg.parse.failed` |
| NEMO-EPG-303 | 超时 | `fetch_text` 超时（`static_server.rs:232-234`，20s） | WARN | 节目单拉取超时 | 自动重试 | ✅ | 是 | `epg.fetch.timeout` |

---

## REC — 录制 / 转封装（4xx）

| code | 子域 | 触发条件（代码锚点） | 级别 | 用户可见文案 | 恢复动作 | 可重试 | 上报 | event |
|------|------|--------------------|------|-------------|---------|:---:|:---:|-------|
| NEMO-REC-401 | 能力 | 无内嵌内核时建录制（`bridge.rs:207-209`；`recording.rs:172`） | WARN | 录制只在内置播放器（App）里可用 | 无 | ❌ | 否 | `rec.create.unavailable` |
| NEMO-REC-402 | 并发 | 已在录制 ≥ `MAX_CONCURRENT`(5) 路（`recording.rs:176-179`） | WARN | 已同时录 5 路，先停掉一路再录 | 打开录制面板（去停一路） | ❌ | 否 | `rec.create.limit_reached` |
| NEMO-REC-403 | 磁盘 | `MIN_FREE_BYTES`(10GB) 不足（`recording.rs:180-183`） | WARN | 磁盘余量不足 10 GB，已拒绝新任务 | 打开设置（换录制目录）· 清理磁盘 | ❌ | 是 | `rec.create.disk_low` |
| NEMO-REC-404 | 任务 | 任务 id 不存在（`recording.rs:208,348,558` 等） | WARN | 这个录制任务已经不在了 | 刷新列表 | ❌ | 否 | `rec.task.not_found` |
| NEMO-REC-405 | 状态 | 取消非排队中的任务（`recording.rs:351`） | WARN | 这个任务已经开始录了，请用「停止」 | 无 | ❌ | 否 | `rec.cancel.not_queued` |
| NEMO-REC-406 | 状态 | 停止未在录制的任务（`recording.rs:370`） | WARN | 这个任务当前没有在录 | 无 | ❌ | 否 | `rec.stop.not_recording` |
| NEMO-REC-407 | 录制失败 | 流出错收口且产物 < `MIN_USEFUL_BYTES`(64KB)（`recording.rs:390 fail()`、`MIN_USEFUL_BYTES`） | ERROR | 录制失败：这段没有录到有效内容 | 重试 · 换台再录 · 导出诊断包 | ✅（一次） | 是 | `rec.failed` |
| NEMO-REC-408 | 中断 | 重启后把「录制中」标为 `interrupted`（`recording.rs` 启动恢复，`RecordingManager` 第 3 条约定） | WARN | 上次录制被中断（应用重启），已保留已录部分 | 查看录制 · 重新录制 | ❌ | 是 | `rec.interrupted` |
| NEMO-REC-409 | 转封装 | AVFoundation 与 ffmpeg 都失败，保留 `.ts`（`recording.rs:529-535`；`remux.rs:202-217,264`） | ERROR | 转成 mp4 失败，已保留 ts 文件（仍可播放） | 用外部播放器打开 · 导出诊断包 | ❌ | 是 | `remux.failed` |
| NEMO-REC-410 | ffmpeg 缺失 | 找不到 ffmpeg（`remux.rs:246-248`，今日文案「试过 homebrew/usr/local 的标准路径」） | WARN | 没找到 ffmpeg，已改用系统转封装 | 自动走 AVFoundation · 无 | ❌ | 是 | `remux.ffmpeg.missing` |
| NEMO-REC-411 | 转封装超时 | 导出超时（`remux.rs:374`，`TIMEOUT`） | ERROR | 转封装超时，已保留 ts 文件 | 用外部播放器打开 | ❌ | 是 | `remux.timeout` |
| NEMO-REC-412 | 产物校验 | **P1 新增自检**：`to_mp4` 成功返回前校验 mp4 含 `ftyp` 与视频轨，缺则报码（**今日生产路径无此校验**，只有 `#[cfg(test)]` 的测试断言，见 `remux.rs:382,414,426`） | ERROR | 转封装出来的文件不完整，已保留 ts 文件 | 用外部播放器打开 · 导出诊断包 | ❌ | 是 | `remux.verify.failed` |
| NEMO-REC-413 | 目录 | 录制目录创建 / 写入失败（`paths::recording_root` 的 `create_dir_all` 被 `let _` 吞；`recording.rs` 写文件失败） | ERROR | 录制目录写不进去 | 打开设置（换目录） | ❌ | 是 | `rec.dir.unwritable` |
| NEMO-REC-414 | 存储·损坏 | `recordings.json` 读不出来：`let Ok(mut tasks) = serde_json::from_str::<Vec<RecTask>>(&text) else { return };`（`recording.rs:124`）；且 `persist()` 的 `let _ = std::fs::write`（`:115`）会把坏文件覆盖 → 历史记录永久丢失 | ERROR | 录制列表读不出来了（文件可能已损坏） | 导出诊断包 · 继续使用 | ❌ | 是 | `rec.tasks.corrupt` |
| NEMO-REC-415 | 调度 | 预约到点起不来：`schedule()` 里 `let _ = start_task(&app, &id);` 吞掉失败（`recording.rs:151`；`start_task` 首行 `ffi::load().ok_or("播放内核不可用")?`）→ 任务永远 queued，每 5s 空转 | WARN | 这个预约没能开始录制（缺内核或磁盘不足） | 重试 · 换台再约 · 打开录制面板 | ✅（一次） | 是 | `rec.start.failed` |
| NEMO-REC-416 | 通知 | 系统通知被拒（未授权/焦点助手）：`notify()` 里 `let _ = app.notification()…show()`（`recording.rs:628`） | WARN | （不弹界面 · ui: none）录制不受影响 | 无 | ❌ | 否 | `rec.notify.rejected` |
| NEMO-REC-417 | 删除 | 任务已从列表移除但文件删不掉：`let _ = std::fs::remove_file(&file)`（`recording.rs:566-567`） | WARN | 任务已删除，但文件没删掉（路径在日志里） | 手动删除 · 打开录制文件夹 | ✅（一次） | 是 | `rec.file.remove_failed` |

---

## UPD — 更新（5xx）

| code | 子域 | 触发条件（代码锚点） | 级别 | 用户可见文案 | 恢复动作 | 可重试 | 上报 | event |
|------|------|--------------------|------|-------------|---------|:---:|:---:|-------|
| NEMO-UPD-501 | 检查 | 清单拉不到（`updater.rs:69-82 download_text`、`bridge.rs:1220`「检查失败」） | WARN | 检查更新失败（网络或源不可达） | 重试 | ✅（含换协议一次 `flip_scheme`） | 是 | `upd.check.failed` |
| NEMO-UPD-502 | 清单 | `latest.json` 结构非法 / 缺 `tag`/`zipURL`（`bridge.rs:1198`、`updater.rs:337` 解析） | WARN | 更新信息格式不对，已忽略 | 无 | ❌ | 是 | `upd.manifest.invalid` |
| NEMO-UPD-503 | 下载 | 安装包下载失败（`updater.rs:514-532` 逐源重试耗尽、`:616`；含 HTTP 416 续传失效 `:464`） | ERROR | 更新包下载失败 | 重试 · 稍后再试 · 手动下载 | ✅（逐源 + 重试） | 是 | `upd.download.failed` |
| NEMO-UPD-504 | 校验 | `.sha256` 格式非法或校验不过（`updater.rs:543-548`「校验清单格式非法」、`:598-606`） | ERROR | 更新包校验不通过，已拒绝安装 | 重试 · 手动下载 | ❌ | 是 | `upd.verify.failed` |
| NEMO-UPD-505 | 签名 | `codesign --verify` 失败（`updater.rs:350,630-632 verify_signature`） | ERROR | 更新包签名校验失败，已拒绝安装 | 导出诊断包 | ❌ | 是 | `upd.signature.invalid` |
| NEMO-UPD-506 | 参数 | 安装请求缺 `tag`/`url`（`bridge.rs:1198`「缺少升级信息」） | WARN | 升级信息不完整（缺版本号或地址） | 重新检查更新 | ❌ | 否 | `upd.install.missing_info` |
| NEMO-UPD-507 | 并发 | 已在安装中又收到安装请求（`bridge.rs:433` 忽略重复） | WARN | 正在安装，请稍候 | 无 | ❌ | 否 | `upd.install.duplicate` |

---

## AI — 节目管家（6xx）

| code | 子域 | 触发条件（代码锚点） | 级别 | 用户可见文案 | 恢复动作 | 可重试 | 上报 | event |
|------|------|--------------------|------|-------------|---------|:---:|:---:|-------|
| NEMO-AI-601 | 配置 | 接口地址无效 / 未配置（`ai.rs:17-32`「接口地址无效」） | WARN | 先填好接口地址和 Key 再用 AI | 打开设置（智能） | ❌ | 否 | `ai.config.invalid` |
| NEMO-AI-602 | 超时 | chat 120s / models 20s 超时（`ai.rs:37,61`） | ERROR | AI 服务响应超时，稍后再试 | 重试 | ✅（一次） | 是 | `ai.request.timeout` |
| NEMO-AI-603 | 上游 | `Err(ureq::Error::Status(code, _))`（`ai.rs:51-53,81`） | ERROR | AI 服务返回错误 | 打开设置（检查 Key）· 重试 | ✅（仅 429/5xx 退避重试；401/403 不重试） | 是 | `ai.http.error` |
| NEMO-AI-604 | 响应 | 响应不是合法 JSON（`ai.rs:69`「响应异常」）**或缺 `data` 字段**（`ai.rs:70-78` 用 `.unwrap_or_default()` 静默成空数组 —— 必须改为报码，不许给空模型列表） | ERROR | AI 回的内容看不懂 | 重试 · 检查模型是否可用 | ❌ | 是 | `ai.response.invalid` |
| NEMO-AI-605 | 输出校验 | 模型输出未通过意图校验（`web/js/74-guide-ai-validate.js` 校验失败、`70-epg-ai.js` 解析失败） | WARN | AI 没听懂，换句话再试 | 重新输入 | ✅（一次） | 是 | `ai.output.invalid` |
| NEMO-AI-606 | 请求构造 | `serde_json::to_string(payload)` 失败（`ai.rs:34`「payload 序列化失败」） | ERROR | 请求没能发出去（数据构造失败） | 重试 · 导出诊断包 | ❌ | 是 | `ai.payload.serialize_failed` |

---

## WEB — 网页层（7xx）

| code | 子域 | 触发条件（代码锚点） | 级别 | 用户可见文案 | 恢复动作 | 可重试 | 上报 | event |
|------|------|--------------------|------|-------------|---------|:---:|:---:|-------|
| NEMO-WEB-701 | JS 异常 | `window.onerror` 捕获（新建 `00-errors.js`；经 `jslog` → `bridge.rs:188-193`） | ERROR | 界面出了点问题（已记录） | 刷新页面（重新载入菜单项）· 导出诊断包 | ❌ | 是 | `web.js.error` |
| NEMO-WEB-702 | Promise | `unhandledrejection`（同上） | ERROR | 有一项操作没有完成 | 重试 | ❌ | 是 | `web.js.rejection` |
| NEMO-WEB-703 | UI 模块 | `setup*` 初始化 catch（`35-source-panel-ui.js:218,281`、`36-epg-ui.js:213`、`14-shell-mobile.js:176,207`、`76-topbar-hittest.js:48`、`85-epggrid.js:487`、`84-watch-boot.js:140`、`18-app-update.js:274,336` 等 ~14 处） | WARN | 部分界面没能加载，可继续使用其它功能 | 刷新页面 | ❌ | 是 | `web.setup.failed` |
| NEMO-WEB-704 | 资源/白屏 | 资源加载失败（`error` 捕获阶段 `e.target` 为 script/link）或启动 5s 后关键锚点缺席（`#catTitle`、`.rail` 均无；对照 `20-pwa-boot.js:89`） | ERROR | 界面没有正常显示 | 重新载入 · 导出诊断包 | ❌ | 是 | `web.white_screen` |
| NEMO-WEB-705 | hls.js | 浏览器版 `hls.js` 加载失败（`40-playback.js:156` `rej(new Error('hls.js 加载失败'))`） | ERROR | 浏览器版播放组件没加载出来 | 刷新重试 | ✅（一次） | 是 | `web.hls_load_failed` |
| NEMO-WEB-706 | IPC | `invoke` / bridge 调用被拒或超时（`00-tauri-bridge.js:326` `[zoom] invoke 失败`；`03-bridge.js:45` 通道失败） | ERROR | 网页与原生通道出错 | 刷新页面 · 重启应用 | ❌ | 是 | `web.ipc.failed` |
| NEMO-WEB-707 | 存储 | `localStorage` 写失败（`17-settings-ui.js:1152`「已生效，但系统拒绝保存设置（隐私模式）」） | WARN | 设置已生效但没能保存，重启后会丢失 | 无 | ❌ | 否 | `web.storage.write_failed` |
| NEMO-WEB-708 | 浏览器版播放 | `failPlayback(detail)`（`40-playback.js:249,265,330`；自动换线重试耗尽） | ERROR | 这些线路都播不了 | 换台 · 添加新源 | ✅（换线 ≤3） | 是 | `web.playback.failed` |

---

## NET — 通用网络（8xx）

> 统一由「上游 HTTP 状态 → 归码映射表」（README §6.8）产出；ureq 的 `Error::Status` / `Error::Transport` 都先过这张表。

| code | 子域 | 触发条件（代码锚点） | 级别 | 用户可见文案 | 恢复动作 | 可重试 | 上报 | event |
|------|------|--------------------|------|-------------|---------|:---:|:---:|-------|
| NEMO-NET-801 | DNS | 域名解析失败（ureq Transport: DNS） | WARN | 网络没通（域名解析失败） | 重试 · 检查网络 | ✅ | 是 | `net.dns.failed` |
| NEMO-NET-802 | 超时 | 连接/读取超时（ureq timeout；`updater.rs:405-409` 10s/30s、`static_server.rs:232-234` 20s、`ai.rs:37,61`） | WARN | 连接超时了，正在重试 | 重试 | ✅ | 是 | `net.timeout` |
| NEMO-NET-803 | 断开 | 连接被拒 / 提前断开（`updater.rs:494-504`「连接提前断开」） | WARN | 对方断开了连接 | 重试 | ✅ | 是 | `net.disconnected` |
| NEMO-NET-804 | 403 | 上游 401/403（非 relay 场景） | WARN | 对方拒绝了访问 | 检查 Key / 无 | ❌ | 是 | `net.http.403` |
| NEMO-NET-805 | 404 | 上游 404（非 relay 场景；relay 用 `NEMO-REL-201`） | WARN | 地址失效了（可能是源已下线） | 换源 | ❌ | 是 | `net.http.404` |
| NEMO-NET-806 | 5xx | 上游 5xx / 502 / 504（非 relay 场景） | WARN | 对方服务暂时不可用，正在重试 | 重试 | ✅ | 是 | `net.http.5xx` |
| NEMO-NET-807 | 429 | 上游 429（按 `Retry-After` 退避） | WARN | 请求太频繁被限流，正在等待 | 自动等 | ✅ | 是 | `net.http.429` |
| NEMO-NET-808 | TLS | 通用 TLS/证书不被接受（非播放场景） | ERROR | 加密连接握手失败 | 重试 · 导出诊断包 | ❌ | 是 | `net.tls.failed` |
| NEMO-NET-809 | 读体 | 响应体读取失败 / 超过上限（`updater.rs download_text(limit)` 的截断、`read` 中断） | WARN | 收到的内容不完整 | 重试 | ✅ | 是 | `net.body.read_failed` |

---

## WIN — 窗口 / 键盘 / 外部播放器（9xx）

| code | 子域 | 触发条件（代码锚点） | 级别 | 用户可见文案 | 恢复动作 | 可重试 | 上报 | event |
|------|------|--------------------|------|-------------|---------|:---:|:---:|-------|
| NEMO-WIN-901 | 全屏 | `set_fullscreen` 失败（`bridge.rs:136`「切换全屏失败」）；键盘全屏失败（`hotkeys.rs:327`） | ERROR | 切换到全屏没有成功 | 重试 · 用窗口的全屏 / 最大化按钮 | ✅（一次） | 是 | `win.fs.failed` |
| NEMO-WIN-902 | 窗口记忆 | `setFrameAutosaveName("NemoMainWindow")` 返回未启用（`hotkeys.rs:298-310`；smoke 断言 `[window] … → 已启用`） | WARN | 窗口位置和大小不会被记住 | 无 | ❌ | 是 | `win.autosave.disabled` |
| NEMO-WIN-903 | 键盘兜底 | 拿不到 NSWindow，键盘监视器没装上（`hotkeys.rs:163`「键盘兜底未装」） | ERROR | 快捷键可能不生效 | 重启应用 · 菜单仍可用 | ❌ | 是 | `hotkey.fallback.missing` |
| NEMO-WIN-904 | 画中画 | `contentView` 缺失（`bridge.rs:720`）/ 非 macOS 内嵌（`bridge.rs:788`） | WARN | 画中画当前不可用 | 无 | ❌ | 是 | `pip.unavailable` |
| NEMO-WIN-905 | 一起看 | `watch-win open` 缺 url（`bridge.rs:819`）、会议窗材质未生效（`bridge.rs:900`） | WARN | 一起看房间没能打开 | 重试 | ✅ | 是 | `watch.open.failed` |
| NEMO-WIN-906 | 外部播放器 | 找不到 IINA / VLC / Infuse（`bridge.rs:1105`） | WARN | 本机没装 IINA / VLC / Infuse | 安装播放器 · 无 | ❌ | 否 | `open.no_player` |
| NEMO-WIN-907 | 外部播放器 | 深链 / `open` 全部失败（`bridge.rs:1116-1131`；`open 退出码` `bridge.rs:1052`） | ERROR | 播放器没能打开这条地址 | 重试 · 用浏览器打开 | ✅（一次） | 是 | `open.failed` |
| NEMO-WIN-908 | 地址校验 | 非 http/https 绝对地址（`bridge.rs:330,333,1098`；单测 `relative_urls_never_reach_open`） | WARN | 这条地址不能直接打开（只支持 http/https 绝对地址） | 无 | ❌ | 否 | `open.url_rejected` |
| NEMO-WIN-909 | 材质 | 会议窗窗口材质应用失败（`bridge.rs:899-900`） | DEBUG | （不弹界面 · ui: none） | 无 | ❌ | 否 | `watch.material.failed` |
| NEMO-WIN-910 | 参数 | 请求缺必填字段：`missing url/channel`（`bridge.rs:213`）、`missing file/content`（`370,381`）、`missing url/apiKey/payload`（`290,298,307,505,819`） | WARN | 操作缺少必填内容 | 无 | ❌ | 否 | `ipc.param.missing` |

---

## 统计与校验

| 区 | 码数 |
|----|----:|
| SYS 0xx | 11（001-003, 010-013, 015-018） |
| MPV 1xx | 11（101-111） |
| REL 2xx | 8 |
| EPG 3xx | 3 |
| REC 4xx | 17（401-417） |
| UPD 5xx | 7 |
| AI 6xx | 6 |
| WEB 7xx | 8 |
| NET 8xx | 9 |
| WIN 9xx | 10 |
| **合计** | **90** |

**可执行的校验（`scripts/check-error-codes.sh`，CI/本地都能跑）**：

1. 每个 `NEMO-[A-Z]{2,3}-\d{3}` 在 `src-tauri/src/log/error_codes.rs` 有对应 `pub const`（名字 = 区+号的大写下划线形式，如 `MPV_101`）。
2. 每个码在 `web/js/00-errors-text.js` 有 `title`、`why`、`next[]` 三项且非空（`next` 至少一项，可为 `['无']`）。**跳过规则**：`用户可见文案` 以 `（不弹界面` 开头的行（本表 6 行：SYS-017 / SYS-018 / MPV-110 / REL-207 / WIN-909 / REC-416）生成器写 `ui:null` 并跳过文案校验 —— 其余行必须有人话。**文案里不许写条件分支**（如「HTTP 401 时提示…」）；分支行为写在实现里（见下方 AI-603 说明）。
3. **归一化后校验**（A-06）：`级别` 取 `（` 之前、`→` 之前的第一段（如 `WARN（重试中）→ ERROR（耗尽）` → 基级别 **WARN**，`→ ERROR` 表示「耗尽后升 ERROR」，实施时按 `retry_exhausted_level` 写在 `ErrorDef` 里）；`上报` 取首字 ∈ {是, 否}；`可重试` 取首字 ∈ {✅, ❌}（括号是说明）。归一化函数见脚本 `normalize_cell()`。
4. 不允许重复 `code`；同一区内数字递增登记，**废弃码保留并把 `级别` 写为 `deprecated`**。
5. `event` 全局唯一，且满足 `^[a-z][a-z0-9_]*(\.[a-z0-9_]+)+$`。
6. **脚本输出必须含**：`90 codes / 90 consts / 90 js-entries / severity_normalized=90 / ui_none=6 / cells_ok=810`（退出码 0 才算过）。

**实现说明（会把分支写进实现的几条）**：`NEMO-AI-603` 文案固定为「AI 服务返回错误」；`401/403` 时前端按 `fields.http_status` 追加一行「检查 Key」，不写进文案表；`retryable` 仅对 `429/5xx` 为真（实现里按 `fields.http_status` 判，`ErrorDef.retryable` 取 `✅` 作默认）。`NEMO-REL-202/204`、`NEMO-MPV-103` 的「重试中 WARN → 耗尽 ERROR」由 `retry_exhausted_level` 控制。

**变更流程**：新增码 → 改本表（给齐九列）→ 加 `error_codes.rs` 常量 → 重跑 `gen-errors-text.js` 生成 JS 文案表 → 跑校验脚本。**删码永不发生**（标 `deprecated` + 保留文案）。

**复盘节奏**：每次发版看一次 `logs/errors.jsonl` 的 Top5 码（谁最多 → 下个迭代修它）；每季度清 `deprecated` 码；诊断包随 issue 关闭即删。

**谁在看这张表**（防「只打不读」）：

- **开发者**：用户报障码 → 查本表定位触发条件与代码锚点 → 按 **`code` + `event_id` + 当日文件**检索：`grep '"code":"NEMO-MPV-101"' logs/nemo.20261224.jsonl | grep '"event_id":"8f3a1c"'`（**不许只凭 `event_id` 裸 grep**；拿到该行 `op_id` 后再 `grep '"op_id":"op_…"'` 拿整条时间线）。
- **测试**：本表就是错误路径用例的来源（每区挑关键码做一条负向用例，见 `adoption-checklist.md` §测试）。
- **前端**：`00-errors-text.js` 由本表生成，界面文案**唯一来源**，不许手写第二份。
- **用户**：只看到「用户可见文案 + 恢复动作 + 报障码」，不看码表。
