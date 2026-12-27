# 小丑鱼 · 威胁模型与不保证清单（THREAT-MODEL）

> 写法参照 `anthropics/rattle` 的 `THREAT_MODEL.md` / `CLAIM.md`：一份文件回答三个问题——
> **信任什么？假定什么？明确不保证什么？**
> 目的不是背书「很安全」，而是让审计者（和未来的自己）一眼看到边界与已登记洞。
> **动到信任边界**（新增外部进程 / 出网 / 凭据存储 / 新的更新源）→ 回来更新本文件。

## 1. 信任边界

| 组件 | 来源 / 进入方式 | 信任级别 | 隐含假设 | 破了会怎样 |
|---|---|---|---|---|
| libmpv（本地前缀 `~/.nemo/mpv`） | `scripts/setup-mpv-local.py` 装配，`src-tauri/src/mpv/ffi.rs` 按候选路径 dlopen | **完全信任**（原生代码在本进程内） | 本机前缀未被篡改；版本行为与手检口径一致 | 任意代码执行（同进程） |
| 直播源 / 点播流（清单 + 用户自加源） | `web/playlists/nemo.m3u`、`web/sources.json`、设置里自加；libmpv 直接连源站（HLS/FLV/RTMP/MPEG-TS） | **不可信**：URL 与媒体字节都不可信 | 无 | 恶意流打到 libmpv / 解码器 = 解码 0day 风险（第三方攻击面） |
| 节目单（EPG） | 清单头三源 + 兜底源（第三方 XMLTV，如 fanmingming/live） | **不可信**：XML 当不可信输入解析 | 无 | 解析异常 / 展示错乱（不得执行内容） |
| 央视频中继（relay） | `src-tauri/src/relay/`（换票 / 中继逻辑）；中继服务为本机可配置的第三方 | **半信任** | 中继只转发，不改内容语义 | 换票失败 → 播放失败；中继方可看到请求元数据 |
| 一起看（watch） | LiveKit SFU + watch-svc（ECS 7882）+ token 签发 Worker；服务端点由部署注入或用户在设置里填（`localStorage['nemo-endpoints']`） | **半信任**：指向谁就信任谁 | 用户填的自建服务可信；token 有效期短 | 填到恶意端点 ⇒ 房间/元数据泄露；音视频媒体加密依赖 LiveKit 传输 |
| 应用内更新 | `src-tauri/src/updater.rs`：`latest.json` → zip + `.sha256` + **Ed25519 签名 `sig`**（缺失即拒绝 fail-closed）→ 内嵌公钥离线验签（`UPDATE_PUBKEY_HEX`）→ `codesign --verify --deep --strict`；v2.1.4 起 macOS 只走阿里云 OSS | **半信任供应链，信任锚 = 二进制内嵌公钥** | 发布私钥（GitHub Secret `UPDATE_SIGNING_KEY`）不泄露；内嵌公钥不被替换（替换=要发新版应用） | sha256 挡传输污染、Ed25519 挡「包+哈希一起被换」、codesign 挡落盘篡改；三者都过才替换。换包后新包 45s 内没写出 `update-healthy`（页面打不到 `/__shell` 信标）→ 脚本杀新进程、旧包从 `app-backup.app` 还原并重开；私钥丢失=存量客户端无法自动更新，只能手装新包 |
| AI 节目管家（可选） | 用户自填 OpenAI 兼容 endpoint + API Key；配置由 `saveAiCfg` 存本机配置（**非 Keychain，明文**）；Rust 侧经 `ureq` 发请求（`ai.rs`） | **第三方出站**：发给谁由用户决定 | 用户信任所选模型服务商 | 当前节目单上下文 + 对话内容出站给第三方；Key 存本机明文 |
| 本地静态服务 | `src-tauri/src/static_server.rs`：只绑 `127.0.0.1:39107`（占用则退回随机端口；P0-4 补：main.rs 运行时按实际端口追加一条同权限 capability `runtime-port`，原生桥照常可用），进程退出即消失；请求守卫（`Host` 必须 `127.0.0.1:<port>`/`localhost:<port>`、带 `Origin`/`Sec-Fetch-Site` 必须同源）；**敏感路径**（`/epgrelay` `/__probe` `/__shell` `/cast/index.json` `/cast/warm`）要本次进程会话 token（`?nt=` 或 `X-Nemo-Token`，`window.__nemoToken` 由 init_script 注入）；不再回 `Access-Control-Allow-Origin: *`；HTML 响应带最小 CSP（`object-src 'none'; base-uri 'self'; frame-ancestors 'none'`） | **半信任**（同机其它程序/其它网页不再默认可借道） | token 只活在本次进程内存与本进程 webview 里，不落盘；`/ysp` `/seg` `/cast/<台>.m3u8` 不要求 token（mpv 直拉，跨站已被 Origin/Sec-Fetch-Site 拦且无 CORS 头） | 无 token 的敏感请求 403；本机其它进程仍可读静态 UI 资源（公开前端代码）；同用户且能读本进程内存/调试口的攻击者不在防护范围；若 39107 被占退回随机端口：运行时 capability 只放行该实际端口（粒度与固定端口清单相同），页面可开、原生桥可用，但 origin 变了 → localStorage 设置从默认值重新记 |
| 前端两轨 | `web/` 经典脚本（45 个，全局词法作用域）+ `web-next/` Vue 源 → 构建产物 `web/vendor/b-*.js`（sha256 清单 `b-vendor-fresh.test.js` 守新鲜度） | 本地受信代码；**IPC 调用方校验（P0-4）**：capabilities `remote.urls` 只放行 `http://127.0.0.1:39107/*` 与 `http://localhost:39107/*`（不再 `127.0.0.1:*` 通配），且 `bridge`/`mpv_call`/`app_update_check`/`win_zoom_toggle` 逐一校验调用方 label ∈ {main,pip} 且 URL 同源同端口 | 端口固定为 39107；会议窗 watch（远端 origin）不调原生命令；`withGlobalTauri: true` **仍然保留**（反向事件通道 `window.__TAURI__.event.listen` 依赖它，关掉会让菜单/播放/更新进度全部收不到 —— 见 §4 X7） | 外部网页/任意本地端口页面即使能发 IPC 也被 ACL 或调用方校验拒；若 ACL 配错，还有 label+端口这一道 |
| 录制产物 | `src-tauri/src/recording.rs` + `remux.rs`（纯 Rust remux 为主，兜底步骤可能调系统 `ffmpeg -c copy`） | 本地文件 | 落盘目录由用户选；外部 ffmpeg 本机可信 | 产物被改不影响应用；调用外部 ffmpeg 时信任其行为 |
| 本机设置 / 状态 | 配置文件 + `localStorage`（`STORE_KEYS.*` 归位） | **半信任** | 同权限进程互信 | 被改 ⇒ 行为按改后配置跑 |

## 2. 本仓「已验证」的只有这些（别外推）

- ✅ 静态**契约闸门**（`bash tools/test/run.sh`）：分层/耦合（`coupling.js` / `fn-coupling.js`）、菜单三步法接线（`menu-wiring.js` / `menu-native.js`）、桥 action 三方比对、state/存储契约、vendor 新鲜度（sha256）、设计闸门（tokens / b-visual / icons / 皮肤色板 ΔE）
- ✅ `docs/verify-nemo.mjs`：仓库结构 / 版本 tag / 许可证 / 关键业务契约的静态自检
- ✅ Rust 内存安全；Rust 侧改动由 `cargo check --manifest-path src-tauri/Cargo.toml` 兜编译错误
- ✅ `cargo test`（离线可跑）：P0-3 请求守卫 6 条（Host/Origin/Sec-Fetch-Site/token/敏感路径白名单）、P0-4 调用方校验、P0-5 验签正反例与内嵌公钥真实签名向量、P1-6 原子落盘/损坏恢复、P0-1 过期预约判定、换包脚本健康回滚字符串
- ❌ 其余一切：上屏链路、真实播放与切台、更新器真包替换、一起看音视频链路、AI 请求——靠冒烟（`tools/smoke/*`）+ 真机手检，**不是证明**

## 3. 明确不保证（out of scope）

1. **FFI / unsafe 正确性**：手写 `objc_msgSend`、CGL/IOSurface、`CALayer.contents` 上下屏（`src-tauri/src/mpv/{gl,view}.rs`）无形式化验证，只能真机看画面 + 冒烟探测。
2. **抗恶意媒体流 / libmpv 0day**：解码与协议栈在第三方二进制里；直播源天然不可信。
3. **第三方服务可用性与内容真实性**：源站、EPG 源、中继、AI 服务商、LiveKit/watch-svc 都由外部决定。
4. **侧信道 / 时序**：未做。
5. **Windows x64**：在 `feat/windows` 分支维护，**不在本仓验证范围**（本仓脚本/测试按 macOS）。
6. **多用户 / 沙箱**：假设单用户桌面、同用户进程互信。
7. **许可**：GPL-2.0；依赖与再分发合规另论。

## 4. 已知洞 / 已知未覆盖（登记在案）

| # | 缺口 | 现状 | 触发 / 后果 |
|---|---|---|---|
| X1 | 静态闸门只守形状/词汇/接线，不守运行时行为 | 动态面靠单测点状覆盖 + 冒烟 + 手检 | 语义漂移不一定被闸门发现 |
| X2 | Rust `#[ignore]` 测试 19 条 | 需网络 / 本地视频 / 联网流，默认不跑 | 发版前有网环境手动补跑（`docs/nemo-test-cases.md` TC-REL-09） |
| X3 | AI API Key 明文存本机配置 | 非 Keychain | 同机同用户可读 |
| X4 | 文档残留 Swift 壳时期开关/条目 | 已标「Swift 时期 / 历史」留档 | 照旧文档操作会空转 |
| X5 | 真机手检不可 CI | `tauri-shell.sh` / `run-all.sh` / `run-web.sh` 需本机 GUI / Chrome | 回归靠人 + 冒烟 |
| X6 | 一起看 / 中继端点由用户配置 | 指向谁信任谁 | 填错端点 = 元数据给到第三方 |
| X7 | `withGlobalTauri: true`（P0-4 未收紧项） | 反向事件（`mpv`/`menu`/`upd`/`winfs`/`pip`）依赖 `window.__TAURI__.event.listen`，关掉会静默断链；改用 internals 自建 listen 未在真机验证，故保留 | 页面内任何已执行脚本都能拿到 `__TAURI__`（但跨站页面进不来：ACL + 调用方校验 + 请求守卫）。**缓解**：`csp` 已从 `null` 改为基线策略（Tauri 仅对其自有协议/data URL 生效，外部 http 页面由 static_server 响应头兜底） |
| X8 | 更新验签与健康回滚只过了单测（验签正反例 + 真私钥向量 + 脚本字符串断言） | 真包替换 / 启动回滚 45s 链路**未在真机走过** | 发版前按 `tools/smoke` 或不带用户的测试更新走一遍：确认 `update-healthy` 生成、故意给个坏新包时旧包被还原 |
| X9 | 退出确认框（`tauri-plugin-dialog` 原生消息框）与随机端口运行时 capability 只过了单测 / 编译 | 模态框在真机主线程回调里的表现、`add_capability` 在真实 WKWebView invoke 链路上的放行效果**未上屏验证** | 发版前各走一次：录制中 ⌘Q 看是否弹框（取消后继续录、确认后收口退出）；临时占用 39107 启动看原生桥是否仍可用 |

> 新增信任边界组件、或修掉上表任一条 → 改本表一行 + §1 对应行；本文件是活文档，不是一次性交付。
