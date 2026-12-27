# AGENTS.md · AI 协作入口

> 任何 AI（或新会话的你）在这个仓库动手前，先按下面的顺序读文档、跑验证。
> 本文件是"岗前培训包"的索引；细节都在 docs/ 里，不要凭通用经验改这个仓库。
>
> **2026-12-16 校订（v2.0.0）**：外壳已是 Tauri 2（`src-tauri/`，Rust）。旧 Swift 壳 `mac-app/` 与旧 Windows C# 壳 `windows-app/` 均已整目录移除（2026-12-16，Swift 壳自 v2.0.0 起本就不再随 Release 分发）；签名用的 entitlements 已迁到 `src-tauri/entitlements.plist`，libmpv 装配脚本已迁到 `scripts/setup-mpv-local.py`。

## 改动前必读（按改动类型路由）

| 你要改的东西 | 必读 | 关键禁令 |
|---|---|---|
| `web/`（网页 UI/逻辑） | `docs/ui-contract.md` | 新抽屉必须 settings-scrim 同构 + 关闭走 closeDrawer + hideAllDrawers 登记；禁止第二套选中态；禁止硬编码色 |
| 样式 / 配色 / 字号 / 图标 / 皮肤 / 布局（`web-next/src/theme/theme.css` 与 `web-next/src/**/*.vue`） | `DESIGN.md`（§0.5 任务索引：9 项任务 → 章节，别整篇读） | 只用 `var(--color-*)` 等语义 token；裸 hex / 档外字号圆角 / 字符当图标 = 0；状态色淡底用 `var(--color-X-soft)`；色值只加在 `theme.css` 皮肤块；改色后 `node --test tools/test/skin-palette.test.js`（10 组 × 22 条 + ΔE）；改完 `bash tools/test/run.sh` 到全绿；改 `web-next/src` 必须 `npm run build:all` 并一起提交 `web/vendor/b-*.js` + `b-manifest.json` |
| `src-tauri/`（Rust / Tauri 2 外壳） | `docs/architecture.md` | 快捷键三步法缺一静默失效（`menu.rs` + `cmds.on` + `hotkeys.rs` 的 `CMD_KEYS`）；新桥 action 必登记 `docs/bridge-actions.json` + `bridge.rs`（`tools/test/run.sh` 三方比对）；动 `mpv/` / 渲染必真机看画面 |
| 一起看 / 桥消息 | `docs/architecture.md` §二 | mpv 视图垫在网页层**下方**，抽屉/弹层天然压住画面（旧 `mpvCall('overlay')` 已整体退役，别再加回来）；`watch-win` 走 bridge 内层 op |
| `relay/ysp.rs`（央视频中继 / 票池 / 熔断 / 换台） | `docs/ysp-upstream-policy.md` | 改任何频率常量（票池 18/分、1.5 s、3.5~7 s、300 s 冷却、90 s 熔断等）先读该页并同步更新；对上游原则是「像官方客户端，不像采集器」 |
| 构建与发版 | `docs/validation-map.md`、`docs/architecture.md` §四 | 禁止任何构建命令 `| grep` 吞退出码；版本号三处一致（tag = `tauri.conf.json` = `Cargo.toml`），macOS 发版唯一入口 `scripts/package-macos.sh <ver>` |

## 改动后必跑

```bash
for f in web/js/*.js; do node --check "$f" || break; done   # JS 语法（1 秒；45 个经典脚本）
bash tools/test/run.sh                 # 单测 + 耦合闸门 + 菜单接线 + 桥/state/存储契约 + 视觉闸门（tokens.lint / b-visual.lint / icons.lint / 皮肤色板 / vendor 新鲜度）（约 1 秒；node ≥ 22，零 npm 依赖）
bash tools/smoke/run-web.sh            # 页面契约冒烟 29 项（需 playwright-core；约 4 分钟；CI 用 SMOKE_VISUAL=0）
bash tools/smoke/tauri-shell.sh        # 动了 src-tauri：debug 构建 + 包 .app 上屏 + 探针（--hotkey-test / --fs-probe / --rec-probe / --play-probe）
bash tools/smoke/run-all.sh            # 发版前：连真 App（127.0.0.1:39107）跑原生能力用例
node docs/verify-nemo.mjs       # 静态契约 + L0 单测自检（约 2 秒）
node tools/smoke/watch-pair.js         # 动了 watch / 桥消息时追加
```

依赖与工具链：
- `playwright-core`：`npm i --no-save playwright-core`（`tools/smoke/run-web.sh` 需要；浏览器用本机 Chrome）
- Rust：本机工具链在 `~/.cargo/bin`，默认 PATH 里没有时先 `export PATH="$HOME/.cargo/bin:$PATH"`；改动 Rust 先 `cargo check --manifest-path src-tauri/Cargo.toml`（Windows 端已于 2026-12-16 停止支持，CI 只跑 `macos-15`）
- Rust `#[ignore]` 测试 19 条（需网络 / 本地视频 / 联网流）：`cargo test --manifest-path src-tauri/Cargo.toml -- --ignored`——`cargo test` 默认不跑，发版前有网环境手动补跑一次（见 `docs/nemo-test-cases.md` TC-REL-09）
- 构建后核对产物 mtime / 退出码（防管道吞退出码误装旧包）

## AI 闭环：GOALS 块读法（2026-12-23 增）

`bash tools/test/run.sh` 末尾固定打印机器可读块（只 grep 这两类行，别通读全日志）：

```bash
bash tools/test/run.sh 2>&1 | grep '^goal \|^VERDICT'
# goal 1 label="coupling.js（文件级耦合）" cmd="node tools/test/coupling.js" hint="…"
# VERDICT: PASS ｜ FAIL open=<n>
```

闭环（照 `anthropics/rattle` 的 `skills/` 循环）：读 `goal` 行 → 先跑它给的 `cmd` 单独复现 → 按 `hint` 定位文档/源码 → **一次只消一条** → 重跑整套 → `VERDICT: PASS` 且退出码 0 才算完。
不许为变绿改闸门断言 / 删用例；确实过期先说明理由，改了要在交付里明写「改了闸门」。
信任边界 / 假设 / 不保证清单见 `docs/THREAT-MODEL.md`（动到外部进程、出网、凭据、更新源、AI 端点时同步更新）。

## 交付纪律

1. 每个用户可见改动写一份 `.changes/<area>-<slug>.md`（格式见 .changes/README.md）
2. 结论/踩坑追加到工作日志（MEMORY 约定：文件比记忆可靠）
3. 新踩的坑**必须**回写 docs/ 对应文档的坑位清单——坑只许踩一次
4. 提交信息：**英文类型前缀 + 中文标题（单行）+ 正文分点讲「为什么」**
   - 前缀只用这 7 个：`feat:` 新功能 / `fix:` 修 bug / `docs:` 文档 / `refactor:` 重构（拆分·解耦·改名） / `perf:` 性能 / `test:` 测试 / `chore:` 构建·工具·依赖·配置
   - 一次提交混了多种类型时，取**影响面最大**的那个（例：修 bug 顺带补文档 → `fix:`）
   - 标题写「改了什么」，正文写「根因 + 修复方式 + 验证怎么过的」——根因比结论值钱
   - 生效点：`937d448` 之后的新提交开始带前缀；历史提交不追改，**不 rewrite history**

## 仓库速览

- `web/`：全部 UI（经典 script 非 module，顶层 const/function 跨文件共享全局词法作用域；45 个脚本，加载顺序见 `web/index.html`）
- `src-tauri/`：Tauri 2 外壳（Rust）：`static_server.rs`（127.0.0.1:39107）、透明网页层 + 下垫 mpv 视图（`mpv/`，`gl.rs` GPU 优先 + SW 回退）、`bridge.rs`、`menu.rs` / `hotkeys.rs`、`recording.rs` / `remux.rs`、`updater.rs`、`paths.rs`
- `web-next/`：Vue 组件与主题源（顶栏 / 侧栏 / 舞台 / 抽屉 / theme.css），构建产物落 `web/vendor/b-*.js` 与 `b-theme.css`。**只作 vendor 源**：线上运行零依赖 `web-next/`（只加载提交进仓库的 `web/vendor/*` 产物），改源码必须 `npm run build:all` 并一起提交产物 + `web/vendor/b-manifest.json`（`tools/test/b-vendor-fresh.test.js` 按 sha256 清单守 5 个产物与输入源，零 npm 依赖，CI 可判）
- 旧原生壳已退场：Swift 壳 `mac-app/`（WKWebView + libmpv）与 C# 壳 `windows-app/` 均已移除（2026-12-16）；当前唯一原生层是 `src-tauri/`。**Windows 端不再支持**：Rust/脚本/CI 的 Windows 专属分支、`windows-latest` runner、`icon.ico` 等 Windows 图标资产已于 2026-12-16 删除，只面向 macOS 构建与发版
- `docs/bridge-actions.json`：桥 action 清单唯一真值（`bridge.rs` 与 `web/js` 调用点三方比对，改桥必改这里）
- `docs/vue-globals.json`：B 版脚本层引用经典脚本全局符号的清单（`tools/test/vue-global-contract.test.js` 双向比对；`web-next` 新增全局引用、或 `web/js` 改名/搬文件时同步）
- `scripts/`：`package-macos.sh`（macOS 发版唯一路径，CI `release.yml` 与 `release.sh` 都调它）、`setup-mpv-local.py`（装配 libmpv 本地前缀）、`release.sh`
- `src-tauri/entitlements.plist`：Developer ID 签名用的 Hardened Runtime 授权（`package-macos.sh` 条件签名时使用）
- `deploy/`：ECS 静态 / 中转部署脚本与 nginx 配置；`server/livekit-token/`：一起看 token 签发 Worker
- `tools/test/`：`node --test` 单测 + 静态闸门（耦合 / 菜单接线 / lint / 桥·state·存储契约）；`tools/smoke/`：页面冒烟与真机探针（`pw-launch.js` 说明为何用系统 Chrome）
- `tools/release/build-notes.mjs`：发版笔记 → CHANGELOG + Release 正文
- ECS 服务端（一起看）：LiveKit 7880/7892 + watch-svc 7882，ssh alias `<ecs-ssh-alias>`
