//! 网页 ↔ 原生 的唯一入口。
//!
//! **契约只有一条**：网页 `postMessage({action, ...})` → 这里返回一个 JSON 对象，
//! 或者抛错（网页侧 `promise.catch` 拿到字符串）。这条契约在 Swift 版是靠
//! `WKScriptMessageHandlerWithReply` 实现的，在 Tauri 里对应
//! `invoke('bridge', { msg })` —— 所以网页层 42 个 js 文件**一行都不用改**，
//! 只需要在加载前装一个把 `window.webkit.messageHandlers.iptv` 映射到 `invoke`
//! 的垫片（见 `web/js/00-tauri-bridge.js`）。
//!
//! 反向通道（原生 → 网页）也不再 `evaluateJavaScript` 拼字符串，
//! 改成 `emit("mpv", [kind, text])`，垫片负责调 `window.__mpv(kind, text)`。
//!
//! 每个 action 后面都标了迁移状态：
//!   [✓] 已迁移并逐字对齐 Swift 版语义
//!   [~] 已迁移但实现方式不同（注释说明差异与理由）
//!   [ ] 未迁移（明确报错，不假装成功）

use serde_json::{json, Map, Value};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, Manager, State, WebviewWindow};

use crate::log::error::NemoError;
use crate::log::error_codes;
use crate::mpv::{self, Player};
use crate::{ai, paths, prefs, recording, updater};

pub struct AppState {
    pub player: Mutex<Option<Arc<Player>>>,
    /// 网页顶栏控件的矩形（AppKit 坐标）。
    /// Swift 版用它做 `DragStripView.hitTest` 的穿透判断；Tauri 侧走
    /// `data-tauri-drag-region`，这里只保留记录用于诊断。
    pub header_rects: Mutex<Vec<(f64, f64, f64, f64)>>,
    /// 网页推上来的设置快照（菜单勾选要用）
    pub ui_state: Mutex<Value>,
    /// 内嵌内核是否可用（决定 probe 回什么、录制/AI 能力开关）
    pub embedded: bool,
    /// 网页索取焦点是否落在输入框（搜索框、添加源地址框……）。
    /// Swift 用它决定键盘监视器要不要放行裸键；Tauri 侧由 hotkeys.rs 读，
    /// 不放行的话拼音字母会被当成快捷键（空格暂停、r 重试）吃掉。
    pub editing: std::sync::atomic::AtomicBool,
}

impl Default for AppState {
    fn default() -> Self {
        AppState {
            player: Mutex::new(None),
            header_rects: Mutex::new(Vec::new()),
            ui_state: Mutex::new(Value::Null),
            embedded: mpv::available(),
            editing: std::sync::atomic::AtomicBool::new(false),
        }
    }
}

/// 调用方校验的纯函数部分（P0-4）：label 必须是本进程的 `main` / `pip` 窗口，
/// 且页面 URL 必须落在本进程静态服务的同源 origin（`http://127.0.0.1:<port>` /
/// `http://localhost:<port>`）。
///
/// 为什么还要这一步：capabilities 的 `remote.urls` 只放行固定端口 39107 的页面
/// （ACL 第一道门）；这里再加一道「调用方窗口 label + 实际端口」检查 ——
/// ① 端口回退到随机端口时 ACL 已经拒了，双保险；
/// ② 会议窗 `watch` 加载的是远端会议页（另一个 origin），即便将来 ACL 放错，这里也不让过；
/// ③ 端口是运行时实际监听值（不是写死的 39107），不会因换端口而误放。
pub fn caller_allowed(label: &str, url: &str, port: u16) -> bool {
    if port == 0 || (label != "main" && label != "pip") {
        return false;
    }
    let Ok(u) = url.parse::<tauri::Url>() else { return false };
    if u.scheme() != "http" {
        return false;
    }
    let host = u.host_str().unwrap_or("");
    // Windows 的静态服务可能落在 127.0.0.2（127.0.0.1 被 WFP 驱动随机重置时自检会换过去，见 static_server）
    if host != "127.0.0.1" && host != "localhost" && host != "127.0.0.2" {
        return false;
    }
    u.port() == Some(port)
}

/// 对当前调用窗口做调用方校验（`bridge` / `mpv_call` / `app_update_check` / `win_zoom_toggle` 共用）。
pub fn verify_caller_window(window: &WebviewWindow) -> Result<(), String> {
    let url = window.url().map_err(|e| e.to_string())?.to_string();
    if caller_allowed(window.label(), &url, crate::static_server::port()) {
        Ok(())
    } else {
        Err(format!("forbidden caller: {} {url}", window.label()))
    }
}

fn s(v: &Value, key: &str) -> String {
    v.get(key).and_then(|x| x.as_str()).unwrap_or("").to_string()
}

fn f(v: &Value, key: &str) -> f64 {
    v.get(key).and_then(|x| x.as_f64()).unwrap_or(0.0)
}

fn b(v: &Value, key: &str) -> bool {
    v.get(key).and_then(|x| x.as_bool()).unwrap_or(false)
}

/// 错误码 → 子系统（`NEMO-MPV-101` → `Mpv`）。P0 直接写字面量码，P1 才建 `error_codes.rs` 全表。
fn subsystem_of_code(code: &str) -> crate::log::Subsystem {
    use crate::log::Subsystem as S;
    match code.split('-').nth(1).unwrap_or("") {
        "MPV" => S::Mpv,
        "REC" => S::Rec,
        "REMUX" => S::Remux,
        "UPD" => S::Upd,
        "WIN" => S::Win,
        "AI" => S::Ai,
        "REL" => S::Relay,
        "EPG" => S::Epg,
        "HTTP" => S::Http,
        _ => S::Sys,
    }
}

/// 错误文案 → `(code, event, level)` 的静态映射（A-12）。
/// 规则按稳定性排序：先认最具体的串，最后兜底 `NEMO-SYS-001`（未归类）。
fn classify_err(action: &str, msg: &str) -> (&'static str, &'static str, crate::log::Level) {
    use crate::log::Level::{Error, Warn};
    if action == "app_update_check" {
        return ("NEMO-UPD-501", "upd.check.failed", Warn);
    }
    let has = |s: &str| msg.contains(s);
    if has("只接受 http/https") {
        return ("NEMO-WIN-908", "open.url_rejected", Warn);
    }
    if has("本机没装 IINA") {
        return ("NEMO-WIN-906", "open.no_player", Warn);
    }
    if has("open 退出码") || has("open 全部失败") || has("起 open 失败") || has("无法执行 open") || has("深链") {
        return ("NEMO-WIN-907", "open.failed", Error);
    }
    if has("切换全屏失败") {
        return ("NEMO-WIN-901", "win.fs.failed", Error);
    }
    if has("画中画") {
        return ("NEMO-WIN-904", "pip.unavailable", Warn);
    }
    if has("会议窗") || has("watch-win") {
        return ("NEMO-WIN-905", "watch.open.failed", Warn);
    }
    if has("缺少升级信息") {
        return ("NEMO-UPD-506", "upd.install.missing_info", Warn);
    }
    if has("录制仅内嵌版可用") {
        return ("NEMO-REC-401", "rec.create.unavailable", Warn);
    }
    if has("读不到 ") {
        return ("NEMO-MPV-108", "mpv.command.rejected", Error);
    }
    ("NEMO-SYS-001", "sys.unclassified", Warn)
}

/// 从错误串开头剥出 `NEMO-<AREA>-<NNN>` 码（归码点直接写在串首时用）。
///
/// 例：`"NEMO-WIN-908 只接受 http/https 绝对地址"` → `(Some("NEMO-WIN-908"), "只接受 http/https 绝对地址")`。
fn split_leading_code(msg: &str) -> (Option<&str>, &str) {
    let m = msg.trim_start();
    if !m.starts_with("NEMO-") {
        return (None, msg);
    }
    let end = m
        .find(|c: char| c == ' ' || c == '：' || c == ':' || c == '，')
        .unwrap_or(m.len());
    let code = &m[..end];
    let rest = m[end..].trim_start_matches(|c: char| c == ' ' || c == '：' || c == ':');
    (Some(code), rest)
}

/// 全部 `#[tauri::command]` 的统一错误出口（A-12，P1 起走 `NemoError`）：
///
/// 1. **归码**：串首自己带码的用它的码；否则走 `classify_err` 的静态文案映射；兜底 `NEMO-SYS-001`；
/// 2. `report_once` 按码表级别落一条结构化日志（带 `code` + `event_id`，与 `nemo-err` 同值）；
/// 3. `emit_ui` 旁路 `emit("nemo-err", {code, message, retryable, nextStep, eventId, action})`（六键，P1）；
/// 4. **返回中文人话串**（`Result<Value, String>` 契约不变；不带码前缀 —— 码走 `nemo-err` 报障卡，
///    53 个 js 文件的 `.catch(e => toast('失败：' + e))` 显示不变）。
pub(crate) fn report_err(app: &AppHandle, action: &str, msg: String) -> String {
    let (coded, rest) = split_leading_code(&msg);
    let def = match coded {
        Some(c) => error_codes::lookup(c),
        None => error_codes::lookup(classify_err(action, &msg).0),
    };
    let detail = if rest.trim().is_empty() {
        def.user_msg.to_string()
    } else {
        rest.to_string()
    };
    let err = NemoError::new(def, detail).ctx("action", action);
    err.into_ipc(app, action)
}

#[tauri::command]
pub fn bridge(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    msg: Value,
) -> Result<Value, String> {
    let action = s(&msg, "action");
    if action.is_empty() {
        return Err(report_err(&app, "bridge", "bad request".into()));
    }
    // P0-4：只放行本进程本地页面的调用（见 caller_allowed）
    verify_caller_window(&window)?;
    // 与 Swift 版一致：每个 action 记一行。这行日志是「网页 ↔ 原生 到底通没通」
    // 的第一现场证据，比事后猜便宜得多。
    eprintln!("[bridge] {action}");

    let res = match action.as_str() {
        // ---------------- 起步自检 ----------------
        // [✓] 外部播放器列表 + 是否自带内核 + 版本号。
        // 网页据此决定「画中画/录制/AI」按钮显不显示。
        "probe" => {
            // 网页只认名字（button 文案是「用 IINA 打开」），bundle id 与路径留在原生侧
            let players: Vec<&str> = external_players().iter().map(|p| p.name).collect();
            let mut payload = json!({ "players": players, "version": app_version(&app) });
            if state.embedded {
                payload["embedded"] = json!(true);
            }
            Ok(payload)
        }

        // ---------------- 播放内核 ----------------
        "mpv" => handle_mpv(&app, &state, &msg),

        // ---------------- 杂项 ----------------
        // [✓] 搜索框聚焦状态。Swift 用它决定键盘监视器是否放行；
        // Tauri 侧 WKWebView 默认就让网页拿键盘，这里只做记录。
        "editing" => {
            // 真存下来（2026-12-13）：Swift 的键盘监视器靠这个标志决定"裸键放行还是拦"。
            // 之前这里只回 ok、不记录，等于把那层兜底的前置条件也一起丢了。
            state
                .editing
                .store(b(&msg, "on"), std::sync::atomic::Ordering::Relaxed);
            Ok(json!({ "ok": true }))
        }

        // ---------------- 窗口全屏 ----------------
        // 网页的「全屏」（控制条那颗 / F 键）在 Swift 壳里走的是 `mpv fullscreen`，
        // 而 Tauri 壳**从来没实现过那个 op** —— 它一直返回 Err（见 handle_mpv 末尾的
        // `"fullscreen" => Err(...)`）。后果不是报个错就完了：`enterFsMode()` 先给
        // body 挂上 fs-mode、再调这个必然失败的 op，于是「侧栏顶栏都收起了、窗口却还是
        // 原来那个窗口」—— 用户看到的就是这个半套全屏（2026-12-13 定位）。
        //
        // 现在改成显式请求**窗口**全屏：`on` 由网页给，不用 toggle。
        // 三个来源都能改这个状态（菜单 ⌃⌘F、系统绿灯、网页按钮），toggle 一定会打架
        // ——「网页以为是开、窗口其实是关」这种错位靠 toggle 无法收敛。
        // 真正的类名同步在 main.rs 的 on_window_event（窗口状态变了就 emit `winfs`），
        // 网页只跟随，不自己猜。
        "window-fs" => {
            let on = b(&msg, "on");
            // 落一行：全屏这条路上「谁改的」曾经完全不可见（2026-12-13 排查时只能靠
            // 事后量窗口尺寸反推）。有这一行就能分清「网页又发了一次请求」和
            // 「原生/系统自己弹回来」—— 这两种在界面上长得一模一样。
            append_line(
                window.app_handle(),
                &format!(
                    "[winfs] 网页请求 on={on}（当前 {}）",
                    window.is_fullscreen().unwrap_or(false)
                ),
            );
            if window.is_fullscreen().unwrap_or(false) != on {
                window
                    .set_fullscreen(on)
                    .map_err(|e| format!("NEMO-WIN-901 切换全屏失败：{e}"))?;
            }
            Ok(json!({ "ok": true, "fs": on }))
        }

        // ---------------- Dock 图标跟明暗主题 ----------------
        // 用户 2026-12-14 夜要求：切到暗色主题时 Dock 图标也变暗色版
        // （亮 = A12 加粗圆点，暗 = A11）。
        //
        // 为什么不用 `Window::set_icon`：Tauri 2 里它只对 Windows / Linux 生效，
        // macOS 的 Dock 图标是 NSApplication 的属性，只能走 objc（见 dock.rs）。
        //
        // ⚠️ 必须 run_on_main_thread。Tauri 命令跑在异步运行时的线程上，
        // 在那里直接碰 AppKit 是未定义行为 —— 可能静默不生效，也可能崩在
        // objc_msgSend 里，而且崩的位置离这里很远，极难定位。
        // 所以这里只做「把闭包扔回主线程」，不等结果：图标晚一帧出现没人看得出来，
        // 但为它阻塞命令线程会拖慢主题切换。
        "theme" => {
            let dark = b(&msg, "dark");
            // 应用图标组（2026-12-15 自选）：网页设置 appIcon（g0..g3）→ 0..3 随主题一起下发。
            // 缺省/越界由 dock::apply 兜回默认组 g1（用户指定的 20 浅水气泡 / 03 松石墨绿）。
            let pick = msg.get("pick").and_then(|v| v.as_u64()).unwrap_or(1) as usize;
            #[cfg(target_os = "macos")]
            {
                // 闭包只捕获 dark + pick（都 Copy，天然 'static），不需要把 app 带进去。
                let _ = app.run_on_main_thread(move || crate::dock::apply(dark, pick));
            }
            #[cfg(windows)]
            {
                // Windows：同一批 8 张图稿换成 Windows 图标栅格，更新任务栏大/小图标、
                // 窗口类图标、托盘图标，并记下当前句柄供「关于」对话框用（见 win_icon.rs）。
                // 与 mac 一样只往主线程扔闭包不等结果；在本进程里它就从主线程内联执行。
                let a = app.clone();
                let _ = app.run_on_main_thread(move || crate::win_icon::apply(&a, dark, pick));
            }
            #[cfg(all(not(target_os = "macos"), not(windows)))]
            {
                let _ = (dark, pick);
            }
            Ok(json!({ "ok": true, "dark": dark, "pick": pick }))
        }

        // [~] 设置快照。Swift 存一份给菜单勾选；这里同样落内存 + 刷新菜单。
        "uistate" => {
            *state.ui_state.lock().unwrap() = msg.clone();
            crate::menu::apply_state(&app, &msg);
            Ok(json!({ "ok": true }))
        }

        "headerrects" => {
            let mut rects = Vec::new();
            if let Some(list) = msg.get("rects").and_then(|v| v.as_array()) {
                for it in list {
                    rects.push((f(it, "x"), f(it, "y"), f(it, "w"), f(it, "h")));
                }
            }
            *state.header_rects.lock().unwrap() = rects;
            Ok(json!({ "ok": true }))
        }

        // [✓] 网页 JS 异常回传：既能看 stderr，也落一份 tick.log 供 CLI 读。
        // P0：新增可选 `level`/`code`/`event`（不传的老调用点行为不变：INFO + 原 tick 行）。
        "jslog" => {
            let text = s(&msg, "msg");
            eprintln!("[JS] {text}");
            crate::static_server::note_js_log(&text);
            let level = msg
                .get("level")
                .and_then(|v| v.as_str())
                .and_then(crate::log::Level::parse)
                .unwrap_or(crate::log::Level::Info);
            let event = msg
                .get("event")
                .and_then(|v| v.as_str())
                .filter(|x| !x.is_empty())
                .unwrap_or("web.js.log");
            let mut rec = crate::log::LogRecord::new(level, crate::log::Subsystem::Web, event, text.clone())
                .legacy_line(text.clone());
            if let Some(c) = msg.get("code").and_then(|v| v.as_str()).filter(|x| !x.is_empty()) {
                rec = rec.code(c);
            }
            rec.emit();
            Ok(json!({ "ok": true }))
        }

        // [✓] 一起看会议窗（2026-12-14）。
        // 与画中画**不是**同一套：会议窗不搬 mpv 视图（画面由 meeting.html 里的
        // LiveKit 自己画），所以没有 `reattach_view`、也不需要 `PIP_EXITING` 那种标记。
        // 它只是一扇加载 `meeting.html` 的普通窗口 —— 差别全在「怎么摆、怎么关、
        // 位置记不记」，见 `watch_win` 那一节的三条注释。
        // ---------------- 日志与诊断（P1）----------------
        // 设计 §9：网页只传报障码与事件 ID（+ 可选面包屑），**路径由原生决定**。
        // 成功回 `{path}`；失败走统一出口（SYS-012 磁盘空间不足 / 写失败）。
        "diag-export" => {
            let code = msg.get("code").and_then(|v| v.as_str());
            let crumbs: Vec<Value> = msg
                .get("crumbs")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();
            // 失败串已自带 `NEMO-SYS-012`（磁盘/写失败），统一出口直接归码
            crate::log::diag::export_with(&app, code, &crumbs)
                .map(|p| json!({ "path": p.to_string_lossy() }))
        }

        // 诊断模式：真值在 `native-prefs.json` 的 `diagMode`（`log::init` 读同一份，下次启动生效）。
        // 入 `{on?: bool}`：带了就写并回写入值；没带就是只读。
        "diag-mode" => {
            if let Some(on) = msg.get("on").and_then(|v| v.as_bool()) {
                prefs::set(&app, "diagMode", Value::Bool(on));
                Ok(json!({ "on": on }))
            } else {
                let on = prefs::get(&app, "diagMode")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                Ok(json!({ "on": on }))
            }
        }

        // 设置页「查看日志」：tick.log 末尾 N 行（缺省 50，夹 1..500），**过 `redact::scrub`**。
        // 读不到返回空串（不是错误：首次启动本来就可能还没有日志）。
        "log-tail" => {
            let n = msg.get("lines").and_then(|v| v.as_u64()).unwrap_or(50) as usize;
            Ok(json!({ "text": crate::log::tail_lines(n) }))
        }

        // 设置页「清空日志」：交写线程删 `logs/`（含 crash）+ 轮转件，tick.log 只留一行声明。
        // `flush` 等写线程做完再回包 —— 网页紧接着「查看日志」时不会读到清空前的尾巴。
        "log-clear" => {
            let ok = crate::log::clear();
            crate::log::flush(800);
            Ok(json!({ "ok": ok }))
        }

        "watch-win" => watch_win(&app, &msg),

        // ---------------- 录制 ----------------
        "rec-list" => Ok(recording::list_json()),

        "rec-create" => {
            if !state.embedded {
                return Err("NEMO-REC-401 录制仅内嵌版可用".into());
            }
            let url = s(&msg, "url");
            let channel = s(&msg, "channel");
            if url.is_empty() || channel.is_empty() {
                return Err("NEMO-WIN-910 missing url/channel".into());
            }
            let title = {
                let t = s(&msg, "title");
                if t.is_empty() {
                    channel.clone()
                } else {
                    t
                }
            };
            let format = {
                let f0 = s(&msg, "format");
                if f0.is_empty() {
                    "mp4".to_string()
                } else {
                    f0
                }
            };
            let start_at = {
                let v = f(&msg, "startAt");
                if v > 0.0 {
                    v
                } else {
                    now_ms()
                }
            };
            recording::create(&app, &url, &channel, &title, &format, start_at, f(&msg, "stopAfter"), b(&msg, "compress"))
                .map(|id| json!({ "id": id }))
        }

        "rec-stop" => recording::stop(&app, &s(&msg, "id")).map(|_| json!({ "ok": true })),
        // 取消排队中的任务（还没开始录，只改状态）。JS 列表里排队条目的「取消」
        // 按钮发这条；2026-12-16 之前 Rust/Swift 都没有这个分支，点了报 unknown action。
        "rec-cancel" => recording::cancel(&app, &s(&msg, "id")).map(|_| json!({ "ok": true })),
        "rec-remove" => {
            recording::remove(&app, &s(&msg, "id"), b(&msg, "deleteFile")).map(|_| json!({ "ok": true }))
        }
        "rec-reveal" => recording::reveal(&app, &s(&msg, "id")).map(|_| json!({ "ok": true })),
        "rec-notif-status" => Ok(json!({ "status": recording::notification_status(&app) })),
        "rec-notif-test" => {
            recording::request_permission(&app);
            recording::send_test_notification(&app);
            Ok(json!({ "ok": true }))
        }

        // [✓] 录制目录读写。空串 = 恢复默认，与原语义一致。
        "rec-dir" => {
            if let Some(p) = msg.get("path").and_then(|v| v.as_str()) {
                prefs::set_or_clear(&app, "recRootDir", p);
            }
            let dir = paths::recording_root(&app);
            let is_default = dir == paths::default_recording_root();
            Ok(json!({ "dir": dir.to_string_lossy(), "default": is_default }))
        }

        // [~] 目录选择：Swift 用 NSOpenPanel 挂 sheet；这里走 dialog 插件（同样非阻塞）
        "rec-pickdir" => {
            use tauri_plugin_dialog::DialogExt;
            let picked = app.dialog().file().blocking_pick_folder();
            match picked {
                Some(p) => {
                    let path = p.to_string();
                    prefs::set(&app, "recRootDir", Value::String(path.clone()));
                    let _ = std::fs::create_dir_all(&path);
                    Ok(json!({ "dir": path, "default": false }))
                }
                // 用户取消不算错误
                None => Ok(json!({ "dir": Value::Null })),
            }
        }

        // ---------------- AI 节目管家 ----------------
        "ai" => {
            let url = s(&msg, "url");
            let key = s(&msg, "apiKey");
            let payload = msg
                .get("payload")
                .cloned()
                .ok_or("NEMO-WIN-910 missing url/apiKey/payload")?;
            if url.is_empty() {
                return Err("NEMO-WIN-910 missing url/apiKey/payload".into());
            }
            ai::chat(&url, &key, &payload)
        }

        "ai-models" => {
            let url = s(&msg, "url");
            if url.is_empty() {
                return Err("NEMO-WIN-910 missing url".into());
            }
            ai::models(&url, &s(&msg, "apiKey"))
        }

        // ---------------- 外部播放器 / 文件 ----------------
        "open" => {
            let url = s(&msg, "url");
            if url.is_empty() {
                return Err("NEMO-WIN-910 missing url".into());
            }
            match open_external(&url) {
                Ok(player) => Ok(json!({ "player": player })),
                Err(why) => {
                    // 失败原因要落盘：界面只会显示「没有可用的外部播放器」，
                    // 而真正的原因（相对地址 / 应用名对不上 / open 退出码）只能在这里看到
                    append_tick_log(&app, &format!("open 失败 {url}: {why}"));
                    Ok(json!({ "player": null, "error": why }))
                }
            }
        }

        // 菜单「在浏览器打开当前直链」（⇧⌘O）。
        //
        // 为什么要绕一圈回来：当前频道的地址只有网页知道（`__nemoCurrentURL()`），
        // 而 Tauri 的 `eval` 拿不到返回值。所以菜单点下去 → 原生 eval 一段 JS 取地址
        // → 网页用老桥 `postMessage({action:'openurl'})` 送回来 → 这里交给系统浏览器。
        // 和 Swift 版同一条路（Swift 是 evaluateJavaScript 的 completionHandler 里
        // 直接 NSWorkspace.open）。
        "openurl" => {
            let url = s(&msg, "url");
            if url.is_empty() {
                return Err("NEMO-WIN-910 当前没有可打开的直链".into());
            }
            if !is_absolute_http(&url) {
                return Err(format!("NEMO-WIN-908 只接受 http/https 绝对地址，收到：{url}"));
            }
            match open_in_browser(&url) {
                Ok(()) => Ok(json!({ "ok": true })),
                Err(why) => {
                    append_tick_log(&app, &format!("openurl 失败 {url}: {why}"));
                    Err(why)
                }
            }
        }

        "download" => {
            let urls: Vec<String> = msg
                .get("urls")
                .and_then(|v| v.as_array())
                .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
                .unwrap_or_default();
            let mut texts = Map::new();
            let mut errors = Map::new();
            for u in urls {
                // 16 MB：上万条频道的清单是常见规模，4 MB 会把「源太大」误报成「源坏了」
                match updater::download_text(&u, 16 * 1024 * 1024) {
                    Ok(t) => {
                        texts.insert(u, Value::String(t));
                    }
                    Err(e) => {
                        errors.insert(u, Value::String(e));
                    }
                }
            }
            Ok(json!({ "texts": texts, "errors": errors }))
        }

        "save" => {
            let file = s(&msg, "file");
            let content = s(&msg, "content");
            if file.is_empty() {
                return Err("NEMO-WIN-910 missing file/content".into());
            }
            let dir = paths::playlists_dir(&app);
            updater::save(&file, &content, &dir).map(|p| json!({ "path": p }))
        }

        // ---------------- 配置文件 ----------------
        "config-export" => {
            use tauri_plugin_dialog::DialogExt;
            let content = msg.get("content").and_then(|v| v.as_str()).unwrap_or("").to_string();
            if content.is_empty() {
                return Err("NEMO-WIN-910 missing content".into());
            }
            match app.dialog().file().set_file_name("小丑鱼-配置.json").blocking_save_file() {
                Some(p) => {
                    let path = p.to_string();
                    std::fs::write(&path, content)
                        .map_err(|e| format!("NEMO-SYS-011 写配置文件失败：{e}"))?;
                    Ok(json!({ "path": path }))
                }
                None => Ok(json!({ "cancelled": true })),
            }
        }

        "config-import" => {
            use tauri_plugin_dialog::DialogExt;
            match app.dialog().file().blocking_pick_file() {
                Some(p) => {
                    let path = p.to_string();
                    let text = std::fs::read_to_string(&path)
                        .map_err(|e| format!("NEMO-SYS-011 读配置文件失败：{e}"))?;
                    Ok(json!({ "content": text, "path": path }))
                }
                None => Ok(json!({ "cancelled": true })),
            }
        }

        "config-reveal" => {
            let dir = paths::playlists_dir(&app);
            let file = dir.join("user-prefs.json");
            #[cfg(target_os = "macos")]
            {
                if file.is_file() {
                    let _ = std::process::Command::new("open").args(["-R"]).arg(&file).spawn();
                } else {
                    let _ = std::process::Command::new("open").arg(&dir).spawn();
                }
            }
            #[cfg(windows)]
            {
                // Windows：资源管理器定位（/select, 选中文件；文件不存在就只开目录）
                if file.is_file() {
                    reveal_in_explorer(&file, true);
                } else {
                    reveal_in_explorer(&dir, false);
                }
            }
            Ok(json!({ "path": file.to_string_lossy() }))
        }

        // ---------------- 应用自更新 ----------------
        "appupdate" => match s(&msg, "op").as_str() {
            "install" => {
                // 载荷归一：网页发的是扁平 { tag, url }（Swift 栈时代契约），
                // 这里也兼容嵌套 { info: { tag, zipURL } }。见 normalize_update_info。
                let info = normalize_update_info(&msg)?;
                // 单飞：重复的安装请求直接忽略，并记一行日志（不然下次只能靠猜）。
                if UPDATE_INSTALLING
                    .compare_exchange(
                        false,
                        true,
                        std::sync::atomic::Ordering::SeqCst,
                        std::sync::atomic::Ordering::SeqCst,
                    )
                    .is_err()
                {
                    append_line(&app, "[upd] 忽略重复的安装请求（已有安装在进行中）");
                    return Ok(json!({ "ok": true, "alreadyRunning": true }));
                }
                let tag = info.get("tag").and_then(|v| v.as_str()).unwrap_or("?").to_string();
                let src = info.get("zipURL").and_then(|v| v.as_str()).unwrap_or("").to_string();
                append_line(&app, &format!("[upd] 开始安装 tag={tag} 源={src}"));
                let app_log = app.clone();
                let win = window.clone();
                std::thread::spawn(move || {
                    let r = updater::install(&info, |stage, done, total| {
                        let _ = win.emit("upd", json!({ "stage": stage, "done": done, "total": total }));
                    });
                    match r {
                        Ok(()) => {
                            // 换包脚本已拉起，本进程即将退出。P0-2 同一条收口：先把在途录制
                            // 停稳、落盘再退（否则换包这一次退出会把正在录的文件硬截断）。
                            if recording::has_active() {
                                append_line(&app_log, "[upd] 退出前收口在途录制/转封装（上限 20s）");
                                let done = recording::shutdown(std::time::Duration::from_secs(20));
                                append_line(
                                    &app_log,
                                    &format!("[upd] 收口{}", if done { "完成" } else { "超时" }),
                                );
                            }
                            std::thread::sleep(std::time::Duration::from_millis(300));
                            std::process::exit(0);
                        }
                        Err(e) => {
                            // 先放锁再通知网页：网页收到 updErr 后立刻重试时不能再撞上「已有安装」
                            UPDATE_INSTALLING.store(false, std::sync::atomic::Ordering::SeqCst);
                            append_line(&app_log, &format!("[upd] 安装失败 {e}"));
                            let _ = win.emit("updErr", json!({ "msg": e }));
                        }
                    }
                });
                Ok(json!({ "ok": true }))
            }
            // `check` 退役，改走独立命令 `app_update_check`。退役而不是留个兼容分支，
            // 理由和 `mpv logo` 那条一样：**让还在走老路的调用立刻报错**，而不是
            // 静默返回一个前端读不懂的结构。
            //
            // 两条理由都是实测出来的：
            //   ① 这里是同步命令 → 在主线程跑 → 里面要做网络往返（2.1.4 起改为 GET
            //      阿里云 OSS 上的 manifest，不再 HEAD GitHub / 打 api.github.com）。
            //      网络一慢整窗冻结，`hotkeys.rs` 的自检因此不得不把 ⌘U 单独垫到
            //      最后一条才敢投 —— 那是对症，不是治本。
            //   ② 原返回是 `{update:...}`，而网页 `18-app-update.js:254` 读的是
            //      `r.hasUpdate` / `r.tag` / `r.zipURL`（Swift 版契约）。两边对不上，
            //      于是 Tauri 版**永远显示「已是最新」**，有新版本也不提示。
            //      这条功能在迁移后是静默失效的，不是"少搬了一处"。
            "check" => Err(
                "NEMO-SYS-001 检查更新已改走 app_update_check 命令（线程池执行 + 返回结构对齐 Swift 版）".into(),
            ),
            other => Err(format!("NEMO-SYS-001 unknown appupdate op: {other}")),
        },

        other => Err(format!("unknown action: {other}")),
    };
    res.map_err(|e| report_err(&app, &action, e))
}

// ---------------- mpv 子操作 ----------------

fn handle_mpv(app: &AppHandle, state: &State<'_, AppState>, msg: &Value) -> Result<Value, String> {
    let guard = state.player.lock().unwrap();
    let Some(player) = guard.as_ref() else {
        return Ok(json!({ "ok": false, "reason": "内嵌播放器未就绪" }));
    };
    let op = s(msg, "op");

    match op.as_str() {
        "play" => {
            let url = s(msg, "url");
            if url.is_empty() {
                return Err("NEMO-WIN-910 missing url".into());
            }
            // op_id（QA B-03）：新版网页在 `mpvPlay()` 里生成 `op_id` 随消息带来
            // （`10-mpv-pip.js::mpvNewOpId`）；老网页/冒烟探针不带时**在这里兜底生成** ——
            // 否则「同一次播放的 loadfile.start / 超时」两行挂不到同一个 op 上（A11 必落空）。
            let op_id = msg
                .get("op_id")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .unwrap_or_else(crate::log::new_op_id);
            player.play_with_op(&url, Some(&op_id));
            Ok(json!({ "ok": true }))
        }
        "stop" => {
            player.stop();
            Ok(json!({ "ok": true }))
        }
        // [✓] 画面参数快照（打开流信息面板时来要一次，不去重）
        "media" => {
            player.send_media_snapshot();
            Ok(json!({ "ok": true }))
        }
        // [✓] 渲染器类型（2026-12-14 加）：网页据此决定画质档下发方式。
        //   gpu=true  → mpv 原生着色器参数（deband/scale/sharpen），几乎免费；
        //   gpu=false → 仍然用 lavfi 滤镜，CPU 上按源分辨率处理（4K 源约 48ms/帧）。
        // 为什么不由网页自己推断：GPU 上下文可能建不起来而静默回退软件渲染，
        // 「有内嵌内核 = 有 GPU」这条推断会错，错的方向还是「画质档看着生效其实没生效」。
        "render" => Ok(json!({ "ok": true, "gpu": player.is_gpu() })),
        // 【2026-12-15 模块化】geometry = 单一契约入口（带 epoch 版本号）。
        // 与旧 rect 的区别：epoch 让原生能丢弃乱序迟到的布局消息；且语义明确为
        // 「布局形状变化时发布」，拖窗口缩放不再走这里（原生 Resized 自己跟手）。
        "geometry" | "rect" => {
            let (l, t, r, b) = (f(msg, "l"), f(msg, "t"), f(msg, "r"), f(msg, "b"));
            // 网页视口尺寸，仅作兜底（真正落地的尺寸永远由原生现量宿主 bounds）
            let (vw, vh) = (f(msg, "vw"), f(msg, "vh"));
            if msg.get("epoch").is_some() {
                let epoch = f(msg, "epoch") as u64;
                player.publish(l, t, r, b, vw, vh, epoch);
            } else {
                // 旧网页没发 epoch：兼容路径，当作新契约发布。
                player.set_rect(l, t, r, b, vw, vh);
            }
            Ok(json!({ "ok": true }))
        }
        "pause" => {
            let paused = msg.get("paused").and_then(|v| v.as_bool()).unwrap_or(true);
            player.set_paused(paused);
            // 落一行：托盘/媒体键/空格都汇到这条 op，「按了键没反应」时要能分清是
            // 网页没发、还是发到了内核却没生效。
            append_line(app, &format!("[mpv] pause={paused}"));
            Ok(json!({ "ok": true }))
        }
        "volume" => {
            player.set_volume(f(msg, "value"));
            Ok(json!({ "ok": true }))
        }
        "setopt" => {
            let key = s(msg, "key");
            let value = s(msg, "value");
            // 归码放在错误串里（`report_err` 统一报一次 —— 不在这里再打一条，
            // 否则一个失败两条日志、两个 event_id）。
            player
                .set_option(&key, &value)
                .map(|_| json!({ "ok": true }))
                .map_err(|e| format!("NEMO-MPV-109 set_option {key} 失败: {e}"))
        }
        // 只读回读。存在的理由就是画质三档那次翻车：`scale` / `cscale` / `deband` / `sharpen`
        // 写进去 rc=0、不报错，但软件渲染器压根不读 —— 界面上和「生效了」长得一模一样。
        // 有了这条，网页切档后能回读一次 vf 落进 tick.log，"设了"和"生效了"才分得开。
        "getopt" => {
            let k = s(msg, "key");
            match player.get_option(&k) {
                Some(v) => Ok(json!({ "ok": true, "value": v })),
                // 归码交给 `report_err`（统一出口）—— 这里不重复打日志
                None => Err(format!("NEMO-MPV-108 读不到 {k}")),
            }
        }
        // 下面三条是 Swift 旧壳「窗口/悬浮面板」类 op 的去向（原「[ ] 未迁移」注记已过期）：
        //   · `fullscreen` —— 按设计报错，全屏改走本文件上面的 `window-fs`（2026-12-13）
        //   · `pip` —— 2026-12-14 已落地（见下）
        //   · `logo` —— 台标改网页叠加层，原生 op 退役（见下）
        // Swift 旧壳停发后，网页里最后两处 `mpvCall('fullscreen')` 也已于 2026-12-16 删除。
        // 留着这一条墓碑是为了让「谁还在调 mpv fullscreen」立刻暴露出来，而不是静默 200。
        "fullscreen" => Err(
            "NEMO-SYS-001 全屏请用 bridge 的 window-fs（mpv fullscreen 在本壳未实现）".into(),
        ),
        // [✓] 画中画（2026-12-14 落地）
        // 与 Swift 版同一个模型：把播放视图搬进一个悬浮窗，退出时挂回主窗口。
        // 差别只在悬浮窗从 NSPanel 换成第二个 WebviewWindow —— 后者顺带带来了
        // 「窗口自己那层网页」，拖拽条、关闭按钮都能用 HTML 写，不用碰 AppKit。
        "pip" => {
            let on = msg.get("on").and_then(|v| v.as_bool()).unwrap_or(false);
            pip_set(app, player, on)?;
            Ok(json!({ "ok": true }))
        }
        // 预览栏原生镜像（mac 2026-12-28 A2；Windows 2026-12-28 落地）：
        // mac 是共享 IOSurface 的第二块 NSView；Windows 走 DWM 缩略图 —— 一块无激活的
        // 顶层镜像窗垫在主窗口透明洞下面、mpv 宿主上面，DwmRegisterThumbnail 把宿主的
        // 画面实时合成进去（零拷贝、跟主画面同帧率，见 view_win.rs「预览栏实时镜像」）。
        // 入 {on, l, t, r, b, vw, vh}（#pvArt 的 CSS px 内缩量 + 视口尺寸，与视频几何同口径）。
        // 回 ok:true 只在镜像真的摆好且缩略图生效时；否则 ok:false，网页不挂 pv-native、
        // 不挖透明洞，缩略图按设计回退台标 / 首字卡片。
        "pvrect" => {
            let on = msg.get("on").and_then(|v| v.as_bool()).unwrap_or(false);
            if !on {
                player.mirror_hide();
                append_line(app, "[pv] 镜像收起");
                return Ok(json!({ "ok": true }));
            }
            let (l, t, r, b) = (f(msg, "l"), f(msg, "t"), f(msg, "r"), f(msg, "b"));
            let (vw, vh) = (f(msg, "vw"), f(msg, "vh"));
            let ok = player.mirror_place(l, t, r, b, vw, vh);
            // 与 mac 同一行日志口径：落位/收起各一行，排查「预览栏没画面」时先看这两行
            append_line(
                app,
                &format!(
                    "[pv] 镜像{} l={l:.0} t={t:.0} r={r:.0} b={b:.0} vp={vw:.0}x{vh:.0}",
                    if ok { "落位" } else { "落位失败" }
                ),
            );
            Ok(json!({ "ok": ok }))
        }
        // 台标已改由网页 DOM 叠加层实现（web/js/11-overlay.js），原生这条 op 退役。
        // 保留它不是为了兼容，是让「谁还在调 mpv logo」立刻暴露，而不是静默 200。
        "logo" => Err(
            "NEMO-SYS-001 台标已改为网页层叠加（web/js/11-overlay.js），不需要原生 op".into(),
        ),
        "" => Err("NEMO-SYS-001 unknown mpv op".into()),
        other => Err(format!("NEMO-SYS-001 unknown mpv op: {other}")),
    }
}

// ---------------- 应用自更新单飞 ----------------

/// 安装单飞（2.1.4）：同一时刻只允许一个安装线程。
///
/// 起因（2026-12-19 实测）：启动静默检查与手动检查各自命中新版本、各发一次
/// `appupdate install`，两个安装线程共用同一个临时目录/包文件，互相删半包，双双校验
/// 失败；即便不失败，交错写同一文件也注定校验不过。前端也挡了一层（`updState.installing`），
/// 这里是原生的最后一道闸：拿到锁的线程干完（成功即 `process::exit(0)`）或失败时在
/// emit `updErr` 之前释放，网页 `__updErr` 才能重试。
static UPDATE_INSTALLING: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// 判据：凡是可能碰 VO 控制的 op 都放线程池；只剩三条留在 `bridge` 主线程路上：
///   · `geometry`/`rect` —— 要和网页层同一次 runloop 落地（见 apply_geometry_with 注释）
///   · `pip` —— 要建窗/搬 NSView，AppKit 必须主线程
///   · `render` —— 只读原子量，几十纳秒，没必要多绕一次 IPC
#[tauri::command(async)]
pub fn mpv_call(
    app: AppHandle,
    window: WebviewWindow,
    msg: Value,
) -> Result<Value, String> {
    verify_caller_window(&window)?;
    let state = app.state::<AppState>();
    eprintln!("[bridge] mpv(async)");
    let op = s(&msg, "op");
    let action = if op.is_empty() { "mpv".to_string() } else { format!("mpv:{op}") };
    handle_mpv(&app, &state, &msg).map_err(|e| report_err(&app, &action, e))
}

// ---------------- 画中画 ----------------

/// 正常退出画中画时置位，`on_window_event` 的 Destroyed 分支取走。
///
/// 为什么需要这个标记：`close()` 之后窗口**一定**会发一次 `Destroyed`，
/// 那条分支是为「⌘W / 系统回收」准备的。不区分的话，每次正常退出都会多搬
/// 一次视图，日志里还会写一行「窗口被外部关闭」—— 一条误导排查方向的假记录。
static PIP_EXITING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn pip_take_exiting() -> bool {
    PIP_EXITING.swap(false, std::sync::atomic::Ordering::SeqCst)
}

/// 画中画开关：把 mpv 的 NSView 搬到第二个窗口（或挂回来）。
///
/// ## 为什么用第二个 WebviewWindow 而不是 NSPanel
///
/// 原版是 NSPanel + 视图搬家（`main.swift:738` 的 `contentHost` 注释就是这个模型）。
/// Tauri 侧没有 NSPanel 的等价物，但 `WebviewWindowBuilder` 给的窗口**自带一层网页**：
/// 无边框、透明、置顶、尺寸都由它管，拖拽条和关闭按钮可以用 HTML 写。
/// 代价是多一个 WKWebView 实例（几十 MB），换来的是不用手搓面板的窗口行为。
///
/// ## 顺序为什么是「先搬视图、再关窗口」
///
/// `apply_insets` 是从 `superview.bounds` **现量**坐标系的。窗口一旦先销毁，
/// 视图的 superview 变 nil，之后每次 rect 都会退化成「用网页给的视口尺寸估」——
/// 那正是 2026-12-13「有声音没画面」的成因。所以退出时必须先把视图挂回主窗口。
#[cfg(target_os = "macos")]
fn pip_set(app: &AppHandle, player: &Arc<Player>, on: bool) -> Result<(), String> {
    use tauri::{Emitter, Manager};
    const PIP: &str = "pip";

    if !on {
        if let Some(main) = app.get_webview_window("main") {
            if let Ok(ns) = main.ns_window() {
                let (host, webview) = crate::mpv::view::MpvView::split_host_and_webview(
                    ns as *mut std::ffi::c_void,
                );
                if !host.is_null() {
                    player.reattach_view(host as usize, webview as usize);
                }
            }
        }
        if let Some(w) = app.get_webview_window(PIP) {
            // 先置位再关：close() 触发的 Destroyed 可能是同步的，
            // 晚一步置位就会被当成「外部关闭」再处理一遍。
            PIP_EXITING.store(true, std::sync::atomic::Ordering::SeqCst);
            let _ = w.close();
            append_line(app, "[pip] 已退出，播放视图挂回主窗口");
        }
        // 网页侧 `pipOn` 必须跟着复位，否则下次要按两次才回来
        let _ = app.emit("pip", false);
        return Ok(());
    }

    // 幂等：网页可能因为连点或菜单重复触发
    if app.get_webview_window(PIP).is_some() {
        return Ok(());
    }

    // pip 窗口加载同一个本地服务上的 pip.html。
    // **不能换 origin**：localStorage 与主窗口要共享（static_server 模块注释里的第 1 条）。
    let main = app
        .get_webview_window("main")
        .ok_or("NEMO-WIN-904 主窗口不存在")?;
    let base = main
        .url()
        .map_err(|e| format!("NEMO-WIN-904 取主窗口地址失败：{e}"))?
        .to_string();
    let pip_url = if base.contains("index.html") {
        base.replace("index.html", "pip.html")
    } else {
        format!("{}/pip.html", base.trim_end_matches('/'))
    };
    let url = pip_url
        .parse()
        .map_err(|e| format!("NEMO-WIN-904 画中画地址解析失败: {e}"))?;

    let win = tauri::WebviewWindowBuilder::new(app, PIP, tauri::WebviewUrl::External(url))
        // P0-3：画中画窗口同样需要会话 token（垫片信标、投屏状态等敏感请求都要带）
        .initialization_script(&crate::static_server::token_script())
        .title("画中画")
        .inner_size(480.0, 270.0)
        .min_inner_size(240.0, 135.0)
        // 无边框 + 透明：mpv 视图垫在下面，网页那层只放拖拽条和关闭按钮。
        // 少一样都会露馅：有边框 = 不是画中画；不透明 = 网页白底盖住画面。
        .decorations(false)
        .transparent(true)
        .always_on_top(true)
        .skip_taskbar(true)
        // 不抢焦点：画中画开着的时候主窗口仍要能接键（⇧⌘P / 空格暂停）
        .focused(false)
        .build()
        .map_err(|e| format!("NEMO-WIN-904 建画中画窗口失败: {e}"))?;

    // 初始位置：主窗口所在屏幕的**右上角**（2026-12-15 用户要求，替换原来的「贴主窗口右下」）。
    // 仍跟「主窗口所在的那块屏」而不是写死主屏 —— 多显示器时跑到另一块屏上等于没出现。
    // 具体算在 place_pip_top_right 里（AppKit visibleFrame，扣菜单栏/Dock）。
    let ns = win
        .ns_window()
        .map_err(|e| format!("NEMO-WIN-904 取画中画窗口句柄失败: {e}"))?;
    #[cfg(target_os = "macos")]
    let pos_note = unsafe {
        let main_ns = main
            .ns_window()
            .map(|p| p as *mut std::ffi::c_void)
            .unwrap_or(std::ptr::null_mut());
        place_pip_top_right(main_ns, ns as *mut std::ffi::c_void)
    };
    #[cfg(not(target_os = "macos"))]
    let pos_note = String::new();

    let (host, webview) = crate::mpv::view::MpvView::split_host_and_webview(
        ns as *mut std::ffi::c_void,
    );
    if host.is_null() {
        return Err("NEMO-WIN-904 画中画窗口没有 contentView".into());
    }
    player.reattach_view(host as usize, webview as usize);
    // webview 是否为 null 决定「视图压到最底层」还是「插到 webview 下面」，
    // 两种都正确；记下来是因为它随时间不同（窗口刚建好时 wry 可能还没加子视图）。
    append_line(
        app,
        &format!(
            "[pip] 已进入，播放视图搬到第二个窗口（webview {}；初始位置 {})",
            if webview.is_null() { "尚未就绪，已压到最底层" } else { "就位，插在其下方" },
            if pos_note.is_empty() { "由系统决定" } else { pos_note.as_str() }
        ),
    );
    Ok(())
}

/// 把画中画窗口摆到主窗口所在屏幕的**右上角**（2026-12-15）。
///
/// 为什么用 AppKit 的 `NSScreen.visibleFrame` 而不是 Tauri 的 `Monitor`：
///   · `Monitor` 只给整块屏的 bounds（CGDisplayBounds），没有「可见区」——
///     菜单栏（~38pt）和贴在右侧的 Dock 都在里面，直接拿屏幕右上角会被菜单栏压住。
///   · `visibleFrame` 是 AppKit 扣掉菜单栏/Dock 之后的区域，坐标是 Cocoa 逻辑点
///     （左下原点），和目标窗口的 `frame` 同一套坐标，算完直接 `setFrameOrigin:`
///     即可 —— 不用做「物理/逻辑」「上/下」两套换算，@2x 与多屏都天然正确。
///
/// 屏幕取主窗口的 `-screen`，拿不到再退 `NSScreen.mainScreen`：多显示器时画中画
/// 跟着主窗口所在的那块屏走（和旧版「贴主窗口右下」同一个理由）。
///
/// 返回一句人话读数（写进 `[pip]` 日志）；失败也返回原因而不是 Err —— 定位失败
/// 不该拖垮「进入画中画」本身。
#[cfg(target_os = "macos")]
unsafe fn place_pip_top_right(
    main_ns: *mut std::ffi::c_void,
    pip_ns: *mut std::ffi::c_void,
) -> String {
    use crate::mpv::view::sys::{class, msg_0, msg_2f, msg_rect_get};
    if pip_ns.is_null() {
        return "画中画窗口为空，未定位".into();
    }
    let mut screen = if main_ns.is_null() {
        std::ptr::null_mut()
    } else {
        msg_0(main_ns, "screen")
    };
    if screen.is_null() {
        screen = msg_0(class("NSScreen"), "mainScreen");
    }
    if screen.is_null() {
        return "取不到屏幕信息，未定位".into();
    }
    let vf = msg_rect_get(screen, "visibleFrame");
    let f = msg_rect_get(pip_ns, "frame");
    if vf.size.width <= 0.0 || vf.size.height <= 0.0 || f.size.width <= 0.0 || f.size.height <= 0.0 {
        return "屏幕/窗口尺寸无效，未定位".into();
    }
    // 离可见区上沿、右沿各留 16pt（与系统浮窗边距观感一致）。
    const MARGIN: f64 = 16.0;
    let x = vf.origin.x + vf.size.width - f.size.width - MARGIN;
    let y = vf.origin.y + vf.size.height - f.size.height - MARGIN;
    msg_2f(pip_ns, "setFrameOrigin:", x, y);
    format!(
        "右上角 ({x:.0},{y:.0})（可见区 {:.0}×{:.0} @({:.0},{:.0})，窗 {:.0}×{:.0}）",
        vf.size.width, vf.size.height, vf.origin.x, vf.origin.y, f.size.width, f.size.height
    )
}

#[cfg(all(not(target_os = "macos"), not(windows)))]
fn pip_set(_app: &AppHandle, _player: &Arc<Player>, _on: bool) -> Result<(), String> {
    Err("画中画仅 macOS / Windows 内嵌版支持".into())
}

/// Windows 画中画：与 macOS 同一套契约（`pip` 窗口加载 `pip.html`，播放画面搬进去）。
///
/// 搬法不同：Windows 不用重建 mpv，也不动 mpv 的 `wid`。播放画布是一个独立的顶层
/// 弹窗 `NemoMpvHost`，谁在播就贴在谁正下方（见 `view_win.rs`）。进画中画只是把它的
/// 跟随目标从主窗口换成 `pip` 窗口并置顶；退出换回来，再把 `pip` 窗口藏起来。
///
/// ## 为什么 Windows 的画中画窗口要「启动预建、进出 show/hide」（2026-12-17 真机定位）
///
/// 原本照 macOS 的样子「用的时候再 `WebviewWindowBuilder::build()`」，在 Windows 上
/// 三条路都试过，全走不通：
///   · 直接在 bridge 命令里建（同步命令跑在主线程的 WebView2 回调里）→ 死锁，窗口壳
///     都建出来了，`build()` 却永不返回；
///   · 丢到工作线程再 `run_on_main_thread` 排回主线程 → 挂在
///     `CreateCoreWebView2ControllerWithOptions` 的完成回调上：加日志看到 12 秒里消息泵
///     正常转了 1262 条消息，`tx.recv()` 就是等不到（超时返回 TaskCanceled 之后，回调才
///     以「Operation aborted」姗姗来迟）—— 只要是在 tao 的消息派发里建第二个 WebView2
///     控制器，它就永远不完成；
///   · 复用主窗口的 WebView2 环境（`with_environment`，同进程同用户数据目录的常规做法）
///     只是把「参数不一致就 0x8007139F」换成了上面那种挂死，照样不行。
///
/// 而同一份建窗代码放在 `setup` 里（tao 还没进消息循环）建第二个窗口立刻成功
/// （真机探针 `[exp] win2-at-setup ok`）。所以 Windows 改成：启动时在
/// `precreate_pip_window` 里把 `pip` 窗口建好、`visible(false)` 藏着；进画中画
/// `show` + 摆位 + 换宿主跟随目标，退出换回来 + `hide`。窗口一直在、不销毁，所以
/// 关闭请求也得拦下来转成「退出画中画」（见 main.rs 的 `CloseRequested` 一段）。
///
/// ## 为什么还要绕工作线程再回主线程
///
/// 网页按钮/菜单/快捷键最终都是从主线程的 WebView2 回调里调进 `pip_set` 的；
/// `show`/`set_position` 这类窗口操作内部会往主线程发消息并等结果，直接调就是把
/// 主线程自己等死。丢到工作线程，再用 `run_on_main_thread` 排进事件循环执行最干净：
/// 调用方立刻拿到 `ok`，切换在下一拍完成。

/// Windows：启动时（setup 阶段）把画中画窗口预建好藏起来。
///
/// 只在 `setup` 里调一次（见 main.rs 主窗口建好之后）。失败不致命：把原因落盘，
/// 之后真正要进画中画时 `pip_set_main` 会报「画中画窗口未预建」。
#[cfg(windows)]
pub fn precreate_pip_window(app: &AppHandle) -> Result<(), String> {
    use tauri::Manager;
    const PIP: &str = "pip";
    if app.get_webview_window(PIP).is_some() {
        return Ok(());
    }
    let url = pip_page_url(app)?;
    let mut b = tauri::WebviewWindowBuilder::new(app, PIP, tauri::WebviewUrl::External(url))
        .title("画中画")
        .inner_size(480.0, 270.0)
        .min_inner_size(240.0, 135.0)
        // 无边框 + 透明：mpv 宿主弹窗垫在下面，网页这层只放拖拽条和关闭按钮。
        // 少一样都会露馅：有边框 = 不是画中画；不透明 = 网页白底盖住画面。
        .decorations(false)
        .transparent(true)
        .always_on_top(true)
        .skip_taskbar(true)
        // 不抢焦点：画中画开着的时候主窗口仍要能接键（⇧⌘P / 空格暂停）
        .focused(false)
        // 先藏着，进画中画时再显示（运行期不能再建 WebView2 窗口，见上方注释）
        .visible(false);
    // 主窗口的 WebView2 环境（同用户数据目录只此一份，见 main.rs 的 main_webview2_env）
    let env = crate::main_webview2_env().ok_or("主窗口 WebView2 环境未就绪")?;
    b = b.with_environment(env);
    b.build()
        .map_err(|e| format!("预建画中画窗口失败: {e}"))?;
    Ok(())
}

/// `pip` 窗口要加载的地址：主窗口当前地址把 `index.html` 换成 `pip.html`。
///
/// 必须与主窗口同源（同一个本地静态服务）：localStorage 与主窗口共享是画中画状态
/// 能对上的前提之一。
#[cfg(windows)]
fn pip_page_url(app: &AppHandle) -> Result<tauri::Url, String> {
    use tauri::Manager;
    let main = app.get_webview_window("main").ok_or("主窗口不存在")?;
    let base = main.url().map_err(|e| e.to_string())?.to_string();
    let pip_url = if base.contains("index.html") {
        base.replace("index.html", "pip.html")
    } else {
        format!("{}/pip.html", base.trim_end_matches('/'))
    };
    pip_url
        .parse()
        .map_err(|e| format!("画中画地址解析失败: {e}"))
}

/// Windows 冒烟：直接走画中画的原生入口（`pip_set`），不依赖网页按钮或网页定时器。
/// 仅由 `spawn_smoke_win` 在 `NEMO_SMOKE_PIP=1` 时调用，正常启动不会触发。
#[cfg(windows)]
pub fn smoke_pip(app: &AppHandle, on: bool) {
    let player = {
        let st = app.state::<AppState>();
        let g = st.player.lock().unwrap();
        g.as_ref().map(Arc::clone)
    };
    match player {
        Some(p) => {
            let _ = pip_set(app, &p, on);
        }
        None => append_line(app, "[smoke] 内嵌播放器未就绪，跳过 NEMO_SMOKE_PIP"),
    }
}

#[cfg(windows)]
fn pip_set(app: &AppHandle, player: &Arc<Player>, on: bool) -> Result<(), String> {
    let app = app.clone();
    let player = Arc::clone(player);
    std::thread::spawn(move || {
        let a = app.clone();
        if let Err(e) = app.run_on_main_thread(move || {
            if let Err(e) = pip_set_main(&a, &player, on) {
                append_line(&a, &format!("[pip] 失败：{e}"));
            }
        }) {
            append_line(&app, &format!("[pip] 失败：排主线程失败 {e}"));
        }
    });
    Ok(())
}

/// Windows 画中画的实际落地（跑在主线程事件循环里，见上方注释）。
#[cfg(windows)]
fn pip_set_main(app: &AppHandle, player: &Arc<Player>, on: bool) -> Result<(), String> {
    use tauri::{Emitter, Manager};
    const PIP: &str = "pip";

    if !on {
        let back = player.retarget_view_now(main_hwnd(app), false);
        if let Some(w) = app.get_webview_window(PIP) {
            hide_pip_window(&w);
        }
        append_line(
            app,
            &format!("[pip] 已退出，播放宿主窗口挂回主窗口（retarget={back}）"),
        );
        let _ = app.emit("pip", false);
        return Ok(());
    }

    let Some(win) = app.get_webview_window(PIP) else {
        return Err("画中画窗口未预建（看启动日志里的 [pip] 预建…）".into());
    };
    // 幂等：已经在画中画里（重复点按钮/菜单连点）就直接返回
    if win.is_visible().unwrap_or(false) {
        return Ok(());
    }
    let main = app.get_webview_window("main").ok_or("主窗口不存在")?;
    let pos_note = place_pip_top_right_win(app, &main, &win);
    // 摆放完再显示：不抢焦点（SW_SHOWNOACTIVATE），主窗口的快捷键继续有效
    show_pip_window(&win)?;
    let h = win.hwnd().map_err(|e| format!("取画中画窗口句柄失败: {e}"))?;
    let moved = player.retarget_view_now(h.0 as isize as usize, true);
    append_line(
        app,
        &format!("[pip] 已进入，播放宿主窗口搬到画中画（初始位置 {pos_note} retarget={moved}）"),
    );
    Ok(())
}

/// 画中画窗口被外部请求关闭（Alt+F4 / 任务栏关闭 / 系统关闭）时转成「退出画中画」。
///
/// 窗口是启动时预建的、运行期没法再建（见 `precreate_pip_window`），所以只能隐藏不能销毁。
#[cfg(windows)]
pub(crate) fn pip_exit_from_window(app: &AppHandle) {
    use tauri::{Emitter, Manager};
    let player = {
        let st = app.state::<AppState>();
        let g = st.player.lock().unwrap();
        g.as_ref().map(Arc::clone)
    };
    let back = match player {
        Some(p) => p.retarget_view_now(main_hwnd(app), false),
        None => false,
    };
    if let Some(w) = app.get_webview_window("pip") {
        hide_pip_window(&w);
    }
    append_line(
        app,
        &format!("[pip] 画中画窗口被要求关闭，改为退出画中画（retarget={back}）"),
    );
    let _ = app.emit("pip", false);
}

/// 主窗口的 HWND（usize）；拿不到返回 0（`retarget_view_now` 会安全地返回 false）。
#[cfg(windows)]
fn main_hwnd(app: &AppHandle) -> usize {
    use tauri::Manager;
    app.get_webview_window("main")
        .and_then(|m| m.hwnd().ok())
        .map(|h| h.0 as isize as usize)
        .unwrap_or(0)
}

/// 显示画中画窗口但不激活（不抢主窗口焦点）。
#[cfg(windows)]
fn show_pip_window(win: &tauri::WebviewWindow) -> Result<(), String> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SetWindowPos, ShowWindow, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
        SWP_SHOWWINDOW, SW_SHOWNOACTIVATE,
    };
    let h = win.hwnd().map_err(|e| format!("取画中画窗口句柄失败: {e}"))?;
    unsafe {
        ShowWindow(h.0, SW_SHOWNOACTIVATE);
        // 置顶 + 不激活；位置已由 place_pip_top_right_win 摆好
        let _ = SetWindowPos(
            h.0,
            HWND_TOPMOST,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
    }
    Ok(())
}

/// 隐藏画中画窗口（不销毁：窗口要留着下次再用）。
#[cfg(windows)]
fn hide_pip_window(win: &tauri::WebviewWindow) {
    if let Ok(h) = win.hwnd() {
        unsafe {
            let _ = windows_sys::Win32::UI::WindowsAndMessaging::ShowWindow(
                h.0,
                windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE,
            );
        }
    }
}

/// 把画中画窗口摆到主窗口所在显示器的右上角（Windows）。返回一句人话读数写进 `[pip]` 日志。
#[cfg(windows)]
fn place_pip_top_right_win(
    app: &AppHandle,
    main: &tauri::WebviewWindow,
    pip: &tauri::WebviewWindow,
) -> String {
    const MARGIN: i32 = 16;
    let mon = main
        .current_monitor()
        .ok()
        .flatten()
        .or_else(|| app.primary_monitor().ok().flatten());
    let Some(mon) = mon else {
        return "由系统决定（拿不到显示器信息）".into();
    };
    let mp = mon.position();
    let ms = mon.size();
    let sw = pip.outer_size().map(|s| s.width as i32).unwrap_or(480);
    let sh = pip.outer_size().map(|s| s.height as i32).unwrap_or(270);
    let x = mp.x + ms.width as i32 - sw - MARGIN;
    let y = mp.y + MARGIN;
    let _ = pip.set_position(tauri::PhysicalPosition::new(x, y));
    format!(
        "右上角 ({x},{y})（屏 {}×{} @({},{})，窗 {sw}×{sh}）",
        ms.width, ms.height, mp.x, mp.y
    )
}

// ---------------- 一起看 · 会议窗 ----------------

/// 会议窗 label。与 `pip` 并列，互不干扰。
const WATCH_LABEL: &str = "watch";

/// 会议窗几何在 `prefs` 里的键。整块存一个对象而不是拆四个键：
/// 少写三行，而且读的时候要么四样齐全、要么当没存过 —— 半份几何没法用。
const WATCH_RECT_KEY: &str = "watchWinRect";

/// 一起看会议窗：`{action:"watch-win", op:"open", url}` / `{op:"close"}`。
///
/// 为什么值得单独成函数而不是塞进 match 里：open 要做五件事（判重、建窗、
/// 恢复几何、校验可见、落日志），塞在 900 行的 match 臂里没人看得出它做了什么。
fn watch_win(app: &AppHandle, msg: &Value) -> Result<Value, String> {
    let op = {
        let v = s(msg, "op");
        if v.is_empty() {
            // Swift 版 `body["op"] as? String ?? "open"` —— 缺省即 open
            "open".to_string()
        } else {
            v
        }
    };
    match op.as_str() {
        "close" => watch_win_close(app),
        "open" => {
            let raw = s(msg, "url");
            if raw.is_empty() {
                return Err("NEMO-WIN-905 watch-win open 缺 url".into());
            }
            watch_win_open(app, &raw)
        }
        other => Err(format!("NEMO-SYS-001 unknown watch-win op: {other}")),
    }
}

fn watch_win_open(app: &AppHandle, raw: &str) -> Result<Value, String> {
    let url: tauri::Url = raw
        .parse()
        .map_err(|e| format!("NEMO-WIN-905 会议窗地址解析失败: {e}"))?;

    // 已经有窗：换地址 + 拉到台前，**不新建第二个**。
    //
    // 「复用」不是省事，是必须：每个会议窗都是一个独立的 LiveKit 客户端，而
    // participant identity 是服务端按 token 认的 —— 两个窗 = 两个同名参与者，
    // 房间里会看到「自己」并且互相踢轨道；`/api/meeting` 的心跳也变成两份，
    // 主程序轮询到的存活时间就永远不归零，关掉其中一个也回接不了。
    if let Some(w) = app.get_webview_window(WATCH_LABEL) {
        w.navigate(url)
            .map_err(|e| format!("NEMO-WIN-905 会议窗换地址失败: {e}"))?;
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
        append_line(app, "[watch] 会议窗已存在，只换地址并拉到台前");
        return Ok(json!({ "ok": true, "reused": true }));
    }

    // 尺寸照 Swift 版：1280×800 起，最小 960×600。会议窗要放下「共享画面 + 成员条
    // + 聊天列」，比主窗口矮一档就挤成一团（`meeting.html` 的 main 是 flex 三栏）。
    let mut b = tauri::WebviewWindowBuilder::new(
        app,
        WATCH_LABEL,
        tauri::WebviewUrl::External(url),
    )
    .title("小丑鱼 · 一起看")
    .inner_size(1280.0, 800.0)
    .min_inner_size(960.0, 600.0);

    // 没存过几何就让系统居中；存过则先按原样摆（下面再校验是否落在可见屏内）。
    // 注意 `center()` 只能在 build 之前给 —— build 之后要居中也行，但那时窗口已
    // 闪一下在默认位置，观感是「开窗时跳了一下」。
    let saved = saved_watch_rect(app);
    if saved.is_none() {
        b = b.center();
    }
    let win = b
        .build()
        .map_err(|e| format!("NEMO-WIN-905 建会议窗失败: {e}"))?;

    if let Some((x, y, w, h)) = saved {
        let _ = win.set_position(tauri::PhysicalPosition::new(x, y));
        let _ = win.set_size(tauri::PhysicalSize::new(w, h));
    }

    // 存过的坐标可能落在一块已经拔掉的显示器上（Tauri 不校验，Swift 版自己校验）。
    // 这里复用主窗口那条同一个检查：不在任何屏内就 `-center` 回来，并留一行读数。
    #[cfg(target_os = "macos")]
    {
        if let Ok(ns) = win.ns_window() {
            let note = crate::mpv::view::ensure_window_visible(ns);
            append_line(app, &format!("[watch] {note}"));
        }

        // 窗口材质（P0，2026-12-14）。主窗早就有了，会议窗一直是块不透明面板 ——
        // 同一个 App 里两种材质语言，切过去一眼就看出"这不是一个东西"。
        //
        // 参数与主窗逐字相同（LiquidGlass + VisualEffect 回退、radius 0、无 tint）：
        // 两个窗并排时材质必须是同一款，否则"取了同一个材质"这件事本身就假了。
        // 失败不致命，退化成「网页自绘背景」；但必须留痕，否则"没生效"和"没开"无法区分。
        {
            use tauri::utils::config::WindowEffectsConfig;
            use tauri::utils::{WindowEffect, WindowEffectState};
            let fx = WindowEffectsConfig {
                effects: vec![WindowEffect::LiquidGlassRegular, WindowEffect::Sidebar],
                state: Some(WindowEffectState::FollowsWindowActiveState),
                radius: None,
                color: None,
                interactive: false,
            };
            match win.set_effects(fx) {
                Ok(()) => append_line(app, "[watch] 窗口材质已应用（与主窗同一款）"),
                Err(e) => append_line(app, &format!("[watch] 窗口材质未生效：{e}")),
            }
        }
    }

    append_line(
        app,
        &format!(
            "[watch] 会议窗已打开（{}）",
            if saved.is_some() { "沿用上次位置" } else { "居中" }
        ),
    );
    Ok(json!({ "ok": true, "reused": false }))
}

fn watch_win_close(app: &AppHandle) -> Result<Value, String> {
    match app.get_webview_window(WATCH_LABEL) {
        Some(w) => {
            // 关之前先存几何：`close()` 之后窗口就销毁了，`outer_position` 必然 Err。
            watch_save_rect(app);
            w.close()
                .map_err(|e| format!("NEMO-WIN-905 关会议窗失败: {e}"))?;
            append_line(app, "[watch] 会议窗已关闭（几何已记下）");
        }
        // 幂等：网页「离开房间」与主窗口退出会各发一次，第二次没窗不是错误。
        // 这里报错的话，退出流程会被一条假错误打断。
        None => append_line(app, "[watch] 收到关闭请求，但会议窗本来就不在"),
    }
    Ok(json!({ "ok": true }))
}

/// 会议窗当前几何 `(x, y, w, h)`，全部**物理像素**。
///
/// 为什么强调物理：`outer_position` 给的是物理坐标，而 `.inner_size(1280.0, 800.0)`
/// 那个 API 收的是逻辑点。混着存，在 Retina 上恢复出来就只有一半大小。
fn watch_rect_of(win: &tauri::WebviewWindow) -> Option<(i32, i32, u32, u32)> {
    let p = win.outer_position().ok()?;
    let sz = win.inner_size().ok()?;
    if sz.width == 0 || sz.height == 0 {
        return None;
    }
    Some((p.x, p.y, sz.width, sz.height))
}

fn saved_watch_rect(app: &AppHandle) -> Option<(i32, i32, u32, u32)> {
    let v = prefs::get(app, WATCH_RECT_KEY)?;
    Some((
        v.get("x")?.as_i64()? as i32,
        v.get("y")?.as_i64()? as i32,
        v.get("w")?.as_u64()? as u32,
        v.get("h")?.as_u64()? as u32,
    ))
}

/// 把会议窗几何写进 `prefs`。`main.rs` 的 CloseRequested 分支也调它（用户点红灯
/// 那条路不经过 `watch_win_close`）。
///
/// 为什么必须在 Destroyed **之前**做：那一刻窗口已经没了，`outer_position()` 必然
/// Err，存进去的只会是一份默认值 —— 表现是「位置永远记不住」，而且一行不报。
pub fn watch_save_rect(app: &AppHandle) {
    if let Some(win) = app.get_webview_window(WATCH_LABEL) {
        if let Some((x, y, w, h)) = watch_rect_of(&win) {
            prefs::set(app, WATCH_RECT_KEY, json!({ "x": x, "y": y, "w": w, "h": h }));
        }
    }
}

// ---------------- 外部播放器 ----------------

/// 一个可用的外部播放器：显示名 + bundle id + 实际路径 +（可选）深链 scheme。
/// 只有 macOS 的 external_players() 会构造它（Windows 目前恒为空列表）。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
struct ExtPlayer {
    name: &'static str,
    bundle_id: &'static str,
    path: String,
    /// 播放器自己的 URL scheme。IINA 支持 `iina://weblink?url=<encoded>`，
    /// 这是本机唯一能稳定把网络地址送进 IINA 的路子（原因见 `open_external`）。
    url_scheme: Option<&'static str>,
}

/// 扫三个位置找外部播放器。
///
/// 与 Swift 版（只认 `/Applications`）的差别：加上 `~/Applications`。用 Homebrew 装
/// cask 默认落 `/Applications`，但用户手工拖进用户目录的 IINA/VLC 不少见 —— 只认一个
/// 目录就会得出「没有可用的外部播放器」这种明显不对的结论（2026-12-13 实测：
/// IINA 就在 /Applications 里，界面却报没有，另一条原因是传了相对地址，见下）。
fn external_players() -> Vec<ExtPlayer> {
    #[cfg(target_os = "macos")]
    {
        // (显示名, bundle id, 相对目录下的 app 名, 深链 scheme)
        let apps = [
            ("IINA", "com.colliderli.iina", "IINA.app", Some("iina")),
            ("VLC", "org.videolan.vlc", "VLC.app", None),
            ("Infuse", "com.firecore.infuse", "Infuse.app", None),
            (
                "QuickTime Player",
                "com.apple.QuickTimePlayerX",
                "QuickTime Player.app",
                None,
            ),
        ];
        let roots = player_roots();
        let mut out = Vec::new();
        for (name, id, file, scheme) in apps {
            for root in &roots {
                let p = root.join(file);
                if p.is_dir() {
                    out.push(ExtPlayer {
                        name,
                        bundle_id: id,
                        path: p.to_string_lossy().into_owned(),
                        url_scheme: scheme,
                    });
                    break;
                }
            }
        }
        out
    }
    #[cfg(not(target_os = "macos"))]
    {
        Vec::new()
    }
}

#[cfg(target_os = "macos")]
fn player_roots() -> Vec<std::path::PathBuf> {
    let mut roots = vec![std::path::PathBuf::from("/Applications")];
    if let Some(home) = std::env::var_os("HOME") {
        roots.push(std::path::PathBuf::from(home).join("Applications"));
    }
    roots
}

/// 只认 http/https 绝对地址。抽成独立函数是为了能被单测钉住：
/// 相对地址（央视频的 `/ysp/cctv1.m3u8`）交给 `open` 会被当成「不存在的文件路径」，
/// 退出码 1，上层就显示成「没有可用的外部播放器」——这条判断是那个 bug 的唯一防线。
fn is_absolute_http(url: &str) -> bool {
    url.starts_with("http://") || url.starts_with("https://")
}

/// 交给**系统默认浏览器**打开（不是外部播放器，注意别和 `open_external` 混了）。
///
/// 为什么不走网页的 `window.open`：WKWebView 里那个调用落到 `createWebViewWith`
/// 就没了（wry 默认不建新窗口），点了没反应也不报错。Swift 版同样绕开它用 NSWorkspace，
/// 这里等价地交给 `/usr/bin/open` —— 它不会因为地址里带 `&` 被 shell 吃掉（不经 shell）。
fn open_in_browser(url: &str) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        let out = std::process::Command::new("/usr/bin/open")
            .arg(url)
            .status()
            .map_err(|e| format!("NEMO-WIN-907 起 open 失败：{e}"))?;
        if !out.success() {
            return Err(format!("NEMO-WIN-907 open 退出码 {}", out.code().unwrap_or(-1)));
        }
        Ok(())
    }
    #[cfg(windows)]
    {
        // Windows：ShellExecuteW("open") 走系统默认浏览器。不经 cmd /C start ——
        // start 会把地址里的 `&` 当命令分隔符吃掉，ShellExecuteW 不经过 shell 解析。
        shell_open(url).map(|_| ())
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = url;
        Err("NEMO-WIN-907 打开浏览器仅 macOS 版实现".into())
    }
}

/// Windows 用系统默认程序打开一条 http/https 地址（ShellExecuteW "open"）。
/// 返回实际调用的程序名（拿得到的话），调用方只关心成功与否。
#[cfg(windows)]
fn shell_open(url: &str) -> Result<String, String> {
    use std::os::windows::ffi::OsStrExt;
    let wide = |s: &str| -> Vec<u16> { std::ffi::OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect() };
    let verb = wide("open");
    let target = wide(url);
    let r = unsafe {
        windows_sys::Win32::UI::Shell::ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            target.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL,
        )
    };
    // ShellExecuteW 的返回值 > 32 才算成功（<=32 是错误码）
    let code = r as isize;
    if code > 32 {
        Ok("系统默认程序".into())
    } else {
        Err(format!("ShellExecuteW 失败（{code}）"))
    }
}

/// Windows 资源管理器定位：`select=true` 时选中文件，否则直接打开目录。
#[cfg(windows)]
fn reveal_in_explorer(path: &std::path::Path, select: bool) {
    use std::os::windows::process::CommandExt;
    let mut c = std::process::Command::new("explorer");
    if select {
        c.raw_arg(format!("/select,\"{}\"", path.display()));
    } else {
        c.raw_arg(format!("\"{}\"", path.display()));
    }
    let _ = c.spawn();
}

/// 百分号编码（只放行 RFC 3986 unreserved）。深链的 `url=` 是查询参数值，
/// `:` `/` `?` `&` 全都要编掉，否则播放器侧解析出来的地址会被截断。
/// 目前只有 macOS 的深链（`{scheme}://weblink?url=…`）用得到它。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn encode_component(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        let keep = matches!(b,
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~');
        if keep {
            out.push(b as char);
        } else {
            out.push('%');
            out.push_str(&format!("{b:02X}"));
        }
    }
    out
}

/// 把一条地址交给外部播放器。成功返回播放器名，失败返回**可读的原因**。
///
/// 四条硬约束（都是踩出来的）：
///   1. **只接受 http/https 绝对地址**。央视频线路在网页里是相对路径 `/ysp/cctv1.m3u8`，
///      直接丢给 `open` 会被当成「不存在的文件路径」→ 退出码 1 → 上层误报
///      「没有可用的外部播放器」（2026-12-13 实锤）。调用方必须先解析成绝对地址。
///   2. **先试深链 scheme**（IINA 的 `iina://weblink?url=<encoded>`）。这台机器上
///      `open -b com.colliderli.iina <http 地址>` 会回 `-10820`
///      （`_LSOpenURLsWithCompletionHandler() failed … error -10820`），
///      同一个 `open` 打开 Safari 的 http 地址、或给 IINA 传 `file://` 都正常，
///      只有「IINA + 网络地址」这一组合失败 —— LaunchServices 层面的事，改不了，
///      绕开即可。Swift 版早就走了这条路（`PlayerBridge.swift` 里写着
///      「比传命令行参数可靠」），移植时漏了，于是界面上就成了「没有可用的外部播放器」。
///   3. 再试 `-b <bundle id>`：比 `-a <名字>` 可靠，`-a` 靠 LaunchServices 的名字索引，
///      用户改过应用名或索引陈旧就会「Unable to find application」。
///   4. 逐个试，失败要留下**每一次的退出码**，否则排查时只能看到一句笼统的失败。
fn open_external(url: &str) -> Result<String, String> {
    if !is_absolute_http(url) {
        return Err(format!("NEMO-WIN-908 只接受 http/https 绝对地址，收到：{url}"));
    }

    #[cfg(target_os = "macos")]
    {
        let players = external_players();
        if players.is_empty() {
            return Err(
                "NEMO-WIN-906 本机没装 IINA / VLC / Infuse（找了 /Applications 与 ~/Applications）".into(),
            );
        }

        let mut failures: Vec<String> = Vec::new();
        for p in &players {
            // ① 深链：{scheme}://weblink?url=<整段百分号编码>
            if let Some(scheme) = p.url_scheme {
                let deep = format!("{scheme}://weblink?url={}", encode_component(url));
                match std::process::Command::new("/usr/bin/open").arg(&deep).status() {
                    Ok(st) if st.success() => return Ok(p.name.to_string()),
                    Ok(st) => failures.push(format!("{} 深链退出码 {:?}", p.name, st.code())),
                    Err(e) => failures.push(format!("{} 深链无法执行 open：{e}", p.name)),
                }
            }
            // ②③ bundle id / 绝对路径
            for args in [
                vec!["-b", p.bundle_id, url],
                vec!["-a", p.path.as_str(), url],
            ] {
                match std::process::Command::new("/usr/bin/open").args(&args).status() {
                    Ok(st) if st.success() => return Ok(p.name.to_string()),
                    Ok(st) => failures.push(format!("{} 退出码 {:?}", p.name, st.code())),
                    Err(e) => failures.push(format!("{} 无法执行 open：{e}", p.name)),
                }
            }
        }
        return Err(format!("NEMO-WIN-907 open 全部失败：{}", failures.join("；")));
    }

    // Windows（阶段 1）：没有 IINA/VLC 的固定 bundle 体系，external_players() 为空。
    // 退化为「系统默认程序打开这条直链」，返回值给界面显示「系统默认程序」。
    #[cfg(windows)]
    {
        shell_open(url)
    }

    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = url;
        Err("NEMO-WIN-907 当前平台未实现外部播放器打开".into())
    }
}

// ---------------- 杂项 ----------------

/// 检查更新 —— 独立命令，**且必须标 `async`**。
///
/// 为什么不能留在 `bridge` 里（两条都是实测出来的缺陷，不是理论洁癖）：
///
/// ① **不阻塞主线程**。`bridge` 是同步命令，Tauri 在主线程执行它；而 `updater::check`
///    要发网络请求（2.1.4 起只 GET 阿里云 OSS 的 manifest，8 秒超时；此前是 HEAD
///    `releases/latest` + `api.github.com` 两次 GitHub 往返）。网络一慢整窗冻结 ——
///    `hotkeys.rs` 的自检因此不得不把 ⌘U 单独垫到最后一条才投，注释里写的就是
///    「它会把主线程占住」。治本的写法是挪出主线程：`#[tauri::command(async)]`
///    让它落在线程池，主线程立刻回来，网页拿到的仍然是同一个 Promise。
///
/// ② **返回结构要对齐 Swift 版**。原版回 `{hasUpdate,tag,zipURL,current}`，
///    迁移到 Tauri 时写成了 `{update:...}`，而网页 `18-app-update.js:254` 读的是
///    `r.hasUpdate` —— 两边对不上，于是 Tauri 版**永远显示「已是最新」**。
///    所以这里按 Swift 版原样组装，前端一行都不用改。
///
/// 失败时的语义与 Swift 版一致：原版 `reply(nil, err)` 让 Promise reject，
/// 网页 `catch` 里落到「检查失败」；这里返回 `Err(String)` 同样是 reject。
/// 把 `updater::check` 的结果组装成**网页认识的那个形状**。
///
/// 单独抽出来只为一件事：让它能被测试钉住。这套字段名错一次就是静默失效
/// （前端读不到 `hasUpdate` → 走「已是最新」分支），而界面上与"真的没新版本"
/// 完全无法区分。抽成纯函数之后，`update_payload_matches_swift_contract`
/// 用三个断言把契约锁死，改坏会红。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn update_payload(current: &str, found: Option<Value>) -> Value {
    match found {
        Some(info) => json!({
            "hasUpdate": true,
            "tag": info.get("tag").cloned().unwrap_or(Value::Null),
            "zipURL": info.get("zipURL").cloned().unwrap_or(Value::Null),
            "current": current,
        }),
        None => json!({ "hasUpdate": false, "current": current }),
    }
}

/// `appupdate install` 的载荷归一：网页 `18-app-update.js` 从 Swift 栈时代起发的是
/// 扁平字段 `{op:'install', tag, url}`；Tauri 端口曾写成只读嵌套 `info.{tag,zipURL}`，
/// 于是点「升级到 vX」立刻报 `missing info` 回弹 —— 检查更新能发现新版本却永远装不上。
/// 两种形状都认（嵌套优先），统一产出 `{tag, zipURL}` 交给 `updater::install`。
fn normalize_update_info(msg: &Value) -> Result<Value, String> {
    let nested = msg.get("info").filter(|v| v.is_object());
    let pick = |a: Option<&Value>, b: Option<&Value>| -> String {
        a.or(b)
            .and_then(|v| v.as_str())
            .map(str::trim)
            .unwrap_or("")
            .to_string()
    };
    let tag = pick(nested.and_then(|i| i.get("tag")), msg.get("tag"));
    let zip_url = pick(
        nested.and_then(|i| i.get("zipURL")),
        msg.get("url").or_else(|| msg.get("zipURL")),
    );
    if tag.is_empty() || zip_url.is_empty() {
        return Err("NEMO-UPD-506 缺少升级信息（tag/url）".into());
    }
    Ok(json!({ "tag": tag, "zipURL": zip_url }))
}

#[tauri::command(async)]
pub fn app_update_check(app: AppHandle, window: WebviewWindow) -> Result<Value, String> {
    verify_caller_window(&window)?;
    let current = app_version(&app);
    // 其它平台（非 mac / 非 Windows）：不做应用内更新，且要用 unsupported 字段明说，
    // 否则前端只认 hasUpdate，会把「不支持」显示成「已是最新」。
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        append_line(
            &app,
            &format!("[upd] 检查更新：当前平台不支持应用内更新 current={current}"),
        );
        return Ok(json!({
            "hasUpdate": false,
            "current": current,
            "unsupported": "当前平台暂不支持应用内更新，请手动下载新版安装包",
        }));
    }
    // macOS 与 Windows 共用同一套检查，但读的 manifest 与资产不同（updater 内按平台拼）：
    // mac 读 latest.json / 资产 nemo-{full}-arm64.zip（发版脚本 upload-oss.py）；
    // Windows 读 latest-win.json / 资产 nemo-{full}-x64.zip（发版脚本 upload-oss-win.py）。
    #[cfg(any(target_os = "macos", windows))]
    {
        let r = updater::check(&current);
        // 一行结果落盘。为什么这条值得写（别的地方一分钟几十行都不写）：
        // 「检查更新」失败时网页只把按钮文案改成「检查失败」，没有任何别的痕迹；
        // 而它坏掉时的表现（永远「已是最新」）**长得和真的没有新版本一模一样**。
        // 没有这行，下次再怀疑它就只能靠读代码。
        match &r {
            Ok(Some(info)) => append_line(
                &app,
                &format!(
                    "[upd] 检查完成 有新版本 tag={} current={current}",
                    info.get("tag").and_then(|v| v.as_str()).unwrap_or("?")
                ),
            ),
            Ok(None) => append_line(&app, &format!("[upd] 检查完成 已是最新 current={current}")),
            Err(e) => append_line(&app, &format!("[upd] 检查失败 {e}")),
        }
        match r {
            Ok(info) => Ok(update_payload(&current, info)),
            Err(e) => Err(report_err(&app, "app_update_check", e)),
        }
    }
}

pub(crate) fn app_version(app: &AppHandle) -> String {
    app.package_info().version.to_string()
}

fn append_tick_log(app: &AppHandle, msg: &str) {
    append_line(app, msg)
}

/// 同一条落盘通道，给别的模块用（菜单启动自述）。分两个名字只是为了让
/// 「bridge 的 tick 日志」与「其他模块的启动自述」在调用点一看就分得清。
///
/// P0 起：转发到 `log::append_line` —— 内部改成「结构化记录 + 原样 tick.log 镜像」，
/// 签名与语义不变（104 处调用点一行不改）。写盘由独立写线程异步做。
pub(crate) fn append_line(app: &AppHandle, msg: &str) {
    crate::log::append_line(app, msg);
}

pub(crate) fn now_ms() -> f64 {
    crate::log::now_ms()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// P0-4：调用方校验 —— 只认同源的 main / pip 窗口。
    #[test]
    fn caller_allowed_only_same_origin_main_and_pip() {
        let ok = "http://127.0.0.1:39107/index.html";
        assert!(caller_allowed("main", ok, 39107));
        assert!(caller_allowed("pip", "http://localhost:39107/pip.html", 39107));
        // 其它 label（会议窗 watch 加载的是远端页）、外部 origin、端口不对、无端口、非 http 一律拒
        assert!(!caller_allowed("watch", ok, 39107));
        assert!(!caller_allowed("main", "https://meeting.example/index.html", 39107));
        assert!(!caller_allowed("main", "http://127.0.0.1:39108/index.html", 39107));
        assert!(!caller_allowed("main", "http://127.0.0.1/index.html", 39107));
        assert!(!caller_allowed("main", "http://evil.example:39107/index.html", 39107));
        // 服务未起（port=0）时一律拒
        assert!(!caller_allowed("main", ok, 0));
    }

    /// 「检查更新」的返回形状必须是 Swift 版那一套。
    ///
    /// 存在的唯一理由：这个契约写错过一次，而**静态检查、编译、测试全都不报**——
    /// 网页 `18-app-update.js:254` 读 `r.hasUpdate`，读到 undefined 就落到
    /// 「已是最新」分支。用户看到的是「已经是最新版」，与真的没有新版本一模一样。
    /// 那次靠人工读代码才发现，所以这里用断言把它锁住：
    /// 字段名、以及「不许再套一层 `update`」（套了就是当初那个 bug 的形状）。
    #[test]
    fn update_payload_matches_swift_contract() {
        let hit = update_payload(
            "1.9.11",
            Some(json!({
                "tag": "v1.9.12",
                "zipURL": "https://example.com/nemo-embedded-arm64.zip",
                "version": "1.9.12",
            })),
        );
        assert_eq!(hit["hasUpdate"], json!(true));
        assert_eq!(hit["tag"], json!("v1.9.12"));
        assert_eq!(
            hit["zipURL"],
            json!("https://example.com/nemo-embedded-arm64.zip")
        );
        assert_eq!(hit["current"], json!("1.9.11"));
        assert!(
            hit.get("update").is_none(),
            "不许再包一层 update —— 前端读的是顶层字段，包了就是静默失效"
        );

        let miss = update_payload("1.9.11", None);
        assert_eq!(miss["hasUpdate"], json!(false));
        assert_eq!(miss["current"], json!("1.9.11"));
        assert!(miss.get("tag").is_none(), "没有版本时不该给出 tag");
    }

    /// 点「升级到 vX」发的载荷是扁平的 `{tag, url}`，必须能被归一成 updater 要的
    /// `{tag, zipURL}`。这条盯的是 2026-12-16 的线上故障：侧栏 About 页能查出 v2.0.1，
    /// 点升级却立刻报 `missing info` 回弹。
    #[test]
    fn appupdate_install_accepts_flat_and_nested_payload() {
        let flat = json!({
            "action": "appupdate",
            "op": "install",
            "tag": "v2.0.1",
            "url": "https://example.com/nemo-full-arm64.zip",
        });
        let info = normalize_update_info(&flat).expect("扁平字段必须被接受");
        assert_eq!(info["tag"], json!("v2.0.1"));
        assert_eq!(
            info["zipURL"],
            json!("https://example.com/nemo-full-arm64.zip")
        );

        let nested = json!({
            "op": "install",
            "info": { "tag": "v2.0.2", "zipURL": "https://example.com/x.zip" },
        });
        let n = normalize_update_info(&nested).expect("嵌套形状继续兼容");
        assert_eq!(n["tag"], json!("v2.0.2"));
        assert_eq!(n["zipURL"], json!("https://example.com/x.zip"));

        assert!(normalize_update_info(&json!({ "op": "install" })).is_err());
        assert!(normalize_update_info(&json!({ "tag": "v2.0.1" })).is_err());
        assert!(normalize_update_info(&json!({ "url": "https://example.com/x.zip" })).is_err());
    }

    /// 央视频、以及所有相对清单地址，都必须在进 `open` 之前被拦下。
    /// 拦不住的症状不是「报错」，而是「报错报成没装播放器」—— 误导性极强。
    #[test]
    fn relative_urls_never_reach_open() {
        for bad in [
            "/ysp/cctv1.m3u8",
            "ysp/cctv1.m3u8",
            "file:///tmp/a.m3u8",
            "ftp://example.com/a.m3u8",
            "",
        ] {
            assert!(!is_absolute_http(bad), "不应放行：{bad:?}");
        }
    }

    #[test]
    fn absolute_http_urls_pass_the_guard() {
        assert!(is_absolute_http("http://127.0.0.1:39107/ysp/cctv1.m3u8"));
        assert!(is_absolute_http("https://example.com/a.m3u8?x=1"));
    }

    /// 深链的查询参数值：`:` `/` `?` `&` `=` 必须全部编掉，
    /// 否则 `iina://weblink?url=http://a/b?c=d` 会被拆成多个参数，播放器拿到半个地址。
    #[test]
    fn deep_link_component_is_fully_encoded() {
        assert_eq!(
            encode_component("http://127.0.0.1:39107/ysp/cctv1.m3u8"),
            "http%3A%2F%2F127.0.0.1%3A39107%2Fysp%2Fcctv1.m3u8"
        );
        assert_eq!(encode_component("a-b._~"), "a-b._~");
        assert_eq!(encode_component("a?b=c&d#e"), "a%3Fb%3Dc%26d%23e");
    }

    /// 走一次真实调用，确认「拒绝」发生在 spawn 之前（返回 Err 而不是真去开播放器）。
    #[test]
    fn open_external_rejects_before_spawning() {
        let e = open_external("/ysp/cctv1.m3u8").expect_err("相对地址必须失败");
        assert!(e.contains("http/https"), "错误原因要可读，实际：{e}");
    }

    /// 机器依赖用例：本机装了 IINA 就必须被扫到；没装则跳过。
    /// 这条盯的是「IINA 就在 /Applications 里，界面却说没有」那个 bug 的另一半
    /// —— 光修地址不管扫描目录，一样复现。
    #[cfg(target_os = "macos")]
    #[test]
    fn finds_iina_when_installed() {
        let installed = player_roots()
            .iter()
            .any(|r| r.join("IINA.app").is_dir());
        if !installed {
            eprintln!("跳过：本机没有 /Applications/IINA.app");
            return;
        }
        let players = external_players();
        assert!(
            players.iter().any(|p| p.name == "IINA"),
            "IINA 已安装却没被扫到，玩家列表：{:?}",
            players.iter().map(|p| p.name).collect::<Vec<_>>()
        );
        let iina = players.iter().find(|p| p.name == "IINA").unwrap();
        assert_eq!(iina.bundle_id, "com.colliderli.iina");
        assert!(iina.path.ends_with("IINA.app"));
    }

    /// 扫描目录必须同时覆盖 /Applications 与 ~/Applications，否则手工拖进
    /// 用户目录的播放器会被判成「没装」。
    #[cfg(target_os = "macos")]
    #[test]
    fn player_roots_cover_both_application_dirs() {
        let roots = player_roots();
        assert!(roots.contains(&std::path::PathBuf::from("/Applications")));
        assert!(roots.len() >= 2, "缺 ~/Applications：{roots:?}");
    }

    /// 真机会**弹出播放器窗口**，所以默认不跑（`#[ignore]`）。
    ///
    /// 这条覆盖的是「界面报了没有播放器」那个 bug 的整条链路：扫盘 → 拼 `open` 参数 →
    /// 交给 LaunchServices → 播放器真的起来。前三段都能单测，最后一段只能真开一次。
    /// 用法（应用已在跑）：
    ///   NEMO_OPEN_TEST_URL=http://127.0.0.1:39107/ysp/cctv1.m3u8 \
    ///     cargo test -- --ignored --nocapture open_external_launches
    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "会真的启动 IINA/VLC，默认不跑"]
    fn open_external_launches_installed_player() {
        // 没给地址就跳过，而不是 panic：`cargo test -- --ignored` 会一口气跑全部
        // ignored 用例，缺一个环境变量不该让整批变红。
        let Ok(url) = std::env::var("NEMO_OPEN_TEST_URL") else {
            eprintln!("跳过：未设置 NEMO_OPEN_TEST_URL");
            return;
        };
        let name = open_external(&url).expect("应当成功交给外部播放器");
        eprintln!("已交给 {name}：{url}");
        assert!(!name.is_empty());
    }
}

