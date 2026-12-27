//! 小丑鱼 · Tauri 2 外壳。
//!
//! 启动顺序是有讲究的，别随手调换：
//!
//!   1. 起本地静态服务（固定端口 39107）—— 窗口的 URL 依赖它拿到的端口；
//!   2. 建窗口，URL 指向 `http://127.0.0.1:<port>/index.html`；
//!   3. 把 mpv 视图插到 webview **下面**（网页层透明，画面从底下透出来）；
//!   4. 安装菜单、恢复录制任务。
//!
//! 第 1 步不能懒加载：origin 一变 localStorage 就整片失效（Swift 版 2026-11-30 踩过）。

mod ai;
mod cast;
mod bridge;
#[cfg(target_os = "macos")]
mod dock;
// 小 JSON 状态文件的原子落盘 + 损坏恢复（P1-6，见 fsutil.rs 头注释）
mod fsutil;
#[cfg(target_os = "macos")]
mod hotkeys;
mod log;
mod menu;
mod mpv;
mod paths;
// 录制期的电源 / App Nap 断言与预约唤醒（P0-1，见 power.rs 头注释）
mod power;
mod prefs;
mod recording;
#[cfg(target_os = "macos")]
mod remux;
mod relay;
mod static_server;
mod updater;
// 窗口 live resize 的网页层呈现补偿（只在 macOS 有；见其头注释）
#[cfg(target_os = "macos")]
mod web_stretch;
// 双击顶栏最大化/还原的逐帧动画（替代 NSWindow.zoom: 的系统动画；见其头注释）
mod win_zoom;

use bridge::AppState;
use std::sync::Arc;
use tauri::Manager;

/// 上一次广播出去的「窗口是否全屏」。`on_window_event` 里只在翻转时 emit，
/// 所以需要一份进程内的记忆（见那段注释：拖窗口边框会连续触发 Resized）。
static FS_LAST: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn main() {
    // 改名迁移（旧 bundle id top.wusi321.kaitai → top.wusi321.nemo）：必须在 Builder 建立、
    // WebView 创建之前跑完 —— WebView 一起来就会按新目录读 localStorage，晚了就读到空的了。
    let adopt_notes = paths::adopt_legacy_data_home();
    // 日志时序：warm（预初始化 hook 会用到的东西）→ init（起写线程）→ install（装崩溃 hook）。
    // 必须在 adopt_legacy_data_home **之后**（迁移 notes 要落盘），早于 Builder
    // （WebView/内核一起来就可能崩，hook 得先就位）。
    log::crash::warm();
    log::init();
    log::crash::install();
    for (note, code) in &adopt_notes {
        eprintln!("{note}");
        match code {
            Some(c) => log::warn_code(c, "paths.legacy_adopt.failed", note.clone())
                .subsystem(log::Subsystem::Sys)
                .legacy_line(note.clone())
                .emit(),
            None => log::legacy(note).emit(),
        }
    }
    let mut builder = tauri::Builder::default();

    // 单实例：第二次启动只把已有窗口拉到前面，不新开一份（否则两个进程抢 39107）
    #[cfg(desktop)]
    {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.unminimize();
                let _ = w.set_focus();
            }
        }));
    }

    builder
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_notification::init())
        .manage(AppState::default())
        .invoke_handler(tauri::generate_handler![
            bridge::bridge,
            // 检查更新单独一条：它要发网络请求，不能跟 `bridge` 一起在主线程同步跑。
            // 见 `bridge::app_update_check` 头部两条理由。
            bridge::app_update_check,
            // 内核播放/属性读写也单独一条：主线程同步调 mpv 会和 VO 线程互锁
            // （2026-12-18 切画质卡死）。见 `bridge::mpv_call` 头注释。
            bridge::mpv_call,
            // 双击顶栏最大化/还原（逐帧动画，见 win_zoom.rs 头注释）
            win_zoom::win_zoom_toggle
        ])
        .on_menu_event(|app, ev| {
            use tauri::Emitter;
            // 先给原生自己处理的四项（重新载入 / 全屏 / 打开录制文件夹 / 浏览器打开直链）。
            // 它们没有对应的网页 `cmds.on`，直接转发会让网页弹出「未登记的命令」。
            if crate::menu::handle_native(app, ev.id().0.as_str()) {
                return;
            }
            // 菜单只发 id，业务判断全在网页（与 Swift 版同一分工）
            let _ = app.emit("menu", serde_json::json!({ "id": ev.id().0 }));
        })
        .on_window_event(|window, event| {
            use tauri::{Emitter, Manager};
            // ---- 全屏状态的唯一广播口（2026-12-13）----
            // 三个入口都能改「窗口是否全屏」：菜单 ⌃⌘F、系统绿灯、网页控制条那颗按钮
            // （后者现在走 `window-fs` → set_fullscreen）。网页的 `body.fs-mode` 必须跟着
            // 窗口走，否则就是"UI 收起了、窗口没全屏"或反过来的半套状态。
            //
            // 为什么用 `Resized` 而不是等某个 fullscreen 事件：Tauri 2 没有专门的
            // fullscreen 窗口事件，而进出全屏必然改窗口尺寸。所以在 Resized 里读
            // `is_fullscreen()`，**只在状态翻转时**发一次 —— 否则拖窗口边框会把网页
            // 刷成一片 fs-mode 开关。
            if let tauri::WindowEvent::Resized(_) = event {
                let fs = window.is_fullscreen().unwrap_or(false);
                // 只认主窗口：PiP / 会议窗也走这条路，它们全屏跟播放页的 UI 无关
                if window.label() == "main" && FS_LAST.swap(fs, std::sync::atomic::Ordering::SeqCst) != fs {
                    let _ = window.app_handle().emit("winfs", fs);
                }
                // 红绿灯跟随尺寸重摆（P2 的第二半，2026-12-14）。
                //
                // 为什么每一下 Resized 都要调：进出全屏、改窗口尺寸后系统会把标题栏
                // 归位成 y=0，红绿灯又跳回顶部 —— 表现为「一全屏再退出，按钮就错位」。
                // 函数内部是绝对值写入 + 早退判断，拖边框来几十下也只会在真正需要时改一次，
                // 不会抖动、不会累积。
                #[cfg(target_os = "macos")]
                if window.label() == "main" {
                    if let Ok(ns) = window.ns_window() {
                        let _ = crate::mpv::view::lower_traffic_lights(ns, 12.0);
                    }
                }

                // ---- 画面视图跟随窗口尺寸（2026-12-15，第二轮：呈现同步）----
                //
                // 视频视图在 attach() 里关掉了 autoresizingMask，窗口每变一次都由这里
                // 接管几何（同帧、不经过网页/ipc/异步队列）。两步**必须**同轮、按顺序：
                //
                //   ① web_stretch::on_window_resized —— 网页层（WKWebView 远程图层）若还
                //      停在旧尺寸，就把它等比拉到窗口新尺寸，并把「已提交页面尺寸 C」
                //      写进 PRESENTATION（已对齐时清空）。
                //   ② player.on_window_resized —— 原生几何落地：presentation 有值就按
                //      同一份 C 换算内缩量（视频落进被拉伸网页的透明洞里），否则按实时
                //      窗口尺寸；底板铺满宿主。之后 180ms debounce 再补一次实时几何。
                //
                // 为什么这样能「同步」：拖边框时 AppKit 同步改窗口 → 同一轮里网页层
                // transform 和视频 frame 一起改（同一次 CA 提交）→ 屏幕上永远是「同一份
                // 已提交布局」的拉伸态；WebContent 新提交一到，web_stretch 的主线程
                // 复查会把网页层与视频一起换成新布局。两边不再各用各的坐标系
                // （以前原生按实时窗口、网页按旧页面 + 故意慢一帧 + overscan，永远差一拍）。
                //
                // 布局形状变化（断点换行、侧栏），内缩量变了，网页会 publish 新契约
                // （mpv/mod.rs::publish），走同一个几何出口，幂等。
                if window.label() == "main" {
                    // ① 呈现同步（先跑：② 要读它写下的 PRESENTATION）
                    #[cfg(target_os = "macos")]
                    if let Ok(ns) = window.ns_window() {
                        crate::web_stretch::on_window_resized(
                            window.app_handle(),
                            ns as *mut std::ffi::c_void,
                        );
                    }
                    // ② 原生几何落地（锁的 Result 绑到名字上：临时值析构不能早于 st）
                    let st = window.app_handle().state::<crate::bridge::AppState>();
                    let guard = st.player.lock();
                    if let Ok(g) = guard {
                        if let Some(p) = g.as_ref() {
                            p.on_window_resized();
                        }
                    }
                } else if window.label() == "pip" {
                    let st = window.app_handle().state::<crate::bridge::AppState>();
                    let guard = st.player.lock();
                    if let Ok(g) = guard {
                        if let Some(p) = g.as_ref() {
                            p.fit_host();
                        }
                    }
                }
            }

            // ---- 画中画窗口被外部销毁时的兜底（2026-12-14）----
            // 「无边框窗口没有红叉」不等于关不掉：⌘W、系统回收、Mission Control 的
            // 「关闭」都能让它消失。而 mpv 的播放视图此刻还挂在那个窗口的 contentView 上，
            // 窗口一没，视图就永远不见了 —— 界面上是画面整块消失，日志里一行不报。
            // 所以这里必须把视图挂回主窗口，并通知网页复位 pipOn。
            if let tauri::WindowEvent::Destroyed = event {
                if window.label() == "pip" {
                    // 主动退出（网页点关闭 / ⇧⌘P / 菜单）已经做完收尾，这里不再重复。
                    // 只有「窗口被外部销毁」才需要兜底 —— 那种情况视图会永久丢失。
                    if !crate::bridge::pip_take_exiting() {
                        let app = window.app_handle().clone();
                        // 视图挂回主窗口只在 macOS 成立（`ns_window()` 是 macOS 专有 API，
                        // 其它平台没有原生 mpv 视图可挂）。
                        #[cfg(target_os = "macos")]
                        {
                            let st = app.state::<crate::bridge::AppState>();
                            let g = st.player.lock().unwrap();
                            if let Some(p) = g.as_ref() {
                                if let Some(main) = app.get_webview_window("main") {
                                    if let Ok(ns) = main.ns_window() {
                                        let (host, webview) =
                                            crate::mpv::view::MpvView::split_host_and_webview(
                                                ns as *mut std::ffi::c_void,
                                            );
                                        if !host.is_null() {
                                            p.reattach_view(host as usize, webview as usize);
                                        }
                                    }
                                }
                            }
                            drop(g);
                            crate::bridge::append_line(
                                &app,
                                "[pip] 窗口被外部关闭，视图已挂回主窗口",
                            );
                        }
                        let _ = app.emit("pip", false);
                    }
                }

                // ---- 一起看会议窗（2026-12-14）----
                // 两件事，都与「会议窗消失得干净」有关，而且**都必须在这里做**：
                //
                //   ① 关之前存几何。`watch_win_close` 里也存了一次，但那只覆盖
                //      「网页点离开 / 发 watch-win close」这一条路；用户点红灯、⌘W、
                //      菜单「关闭窗口」都不经过它。`CloseRequested` 是这些路的公共汇合点。
                //   ② 关之后把主窗口拉回台前。Swift 版 `windowWillClose` 做的是同一件事，
                //      理由那边写得很清楚：不这么做，用户关掉会议窗会以为「App 也没了」。
                //      macOS 的「最后一个窗口关掉就退出」是按窗口真正消失后判定的，
                //      主窗口先亮出来，会议窗就不再是「最后一个窗口」。
                if window.label() == "watch" {
                    match event {
                        tauri::WindowEvent::CloseRequested { .. } => {
                            crate::bridge::watch_save_rect(window.app_handle());
                        }
                        tauri::WindowEvent::Destroyed => {
                            if let Some(main) = window.app_handle().get_webview_window("main") {
                                let _ = main.unminimize();
                                let _ = main.set_focus();
                            }
                            crate::bridge::append_line(
                                window.app_handle(),
                                "[watch] 会议窗已销毁，主窗口已拉回台前",
                            );
                        }
                        _ => {}
                    }
                }
            }
        })
        .setup(|app| {
            let handle = app.handle().clone();

            // 日志目录以 app_data_dir() 为准（init 时还没有 AppHandle，用的是 config::data_dir()
            // 的 HOME 回退路径；两边通常一致，不一致就在这一行校正并写一条 DEBUG）。
            if let Ok(dir) = app.path().app_data_dir() {
                log::set_data_root(dir);
            }
            // 上次是不是异常退出（崩溃现场 / 会话心跳）：结果落进日志（含 `[boot] 上次异常退出 …` 一行）
            let _ = log::crash::check_last_session();

            // ---- 1. 本地静态服务 ----
            let root = paths::web_root(&handle);
            let overlay = paths::playlists_dir(&handle);
            // Swift 版 → Tauri 版的目录换了，先把旧目录里的用户数据接管过来。
            // 必须在静态服务起来**之前**：overlay 目录的内容决定网页启动时读到什么，
            // 起来之后再拷，这一轮界面已经按「空数据」渲染完了。
            if let Some(note) = paths::adopt_legacy_playlists(&handle) {
                bridge::append_line(&handle, &note);
            }
            eprintln!("[boot] 站点根目录 {}", root.display());
            // 中继的日志要进同一份 tick.log：GUI 进程的 stderr 是黑洞，
            // 而「切台耗时花在中继的哪一段」只能靠真机操作时的读数（见 relay::note）。
            relay::attach_log(handle.clone());
            // 投屏 worker 预热：后台懒起（不阻塞窗口），失败静默、用时再按需重拉。
            cast::warmup(root.clone(), paths::data_root(&handle));
            let server = static_server::start(root, overlay, handle.clone())?;
            // P0-4 补（随机端口自愈）：capabilities/default.json 只放行固定端口 39107。39107 被占
            // 退回随机端口时页面 origin 变了，ACL 会把 invoke 全拒 —— 以前等于「界面能开、原生桥全废」。
            // Tauri 2 的 dynamic-acl 允许运行时追加 capability：这里按**实际端口**补一条同权限的，
            // 原生桥照常可用；固定端口不补（静态清单已经覆盖）。
            if server.port != static_server::PREFERRED_PORT {
                match add_runtime_port_capability(&handle, server.port) {
                    Ok(()) => bridge::append_line(
                        &handle,
                        &format!(
                            "[http] 随机端口 {}：已按实际端口追加运行时 capability，原生桥可用",
                            server.port
                        ),
                    ),
                    Err(e) => bridge::append_line(
                        &handle,
                        &format!(
                            "[http] 随机端口 {}：追加运行时 capability 失败（{e}），原生桥不可用",
                            server.port
                        ),
                    ),
                }
            }
            let url = format!("http://127.0.0.1:{}/index.html", server.port);

            // ---- 2. 窗口 ----
            let embedded = mpv::available();
            // 注入给网页的启动常量。等价于 Swift 的 WKUserScript：
            //   __appVersion 设置-关于立刻有版本号，不用等「检查更新」
            //   __recSupport / __aiSupport 决定录制、AI 按钮显不显示（capOn 判据）
            //   __yspRelay 告诉前端「本进程内置央视频中继」，清单里的地址才敢改走本地
            let version = handle.package_info().version.to_string();
            // `__nemoToken`（P0-3）：本地服务的会话 token，敏感路径（/epgrelay、/__probe、
            // /__shell、/cast/index.json、/cast/warm）都要带上它；其它网页/本机进程拿不到。
            // token 只注入到本进程的 webview，不写进任何 URL 或文件。
            let init_script = format!(
                "window.__appVersion = '{version}';window.__yspRelay = true;\
                 window.__recSupport = {embedded};window.__aiSupport = true;\
                 window.__nemoShell = 'tauri2';window.__nemoToken = '{}';",
                server.token
            );

            let mut wb = tauri::WebviewWindowBuilder::new(
                app,
                "main",
                tauri::WebviewUrl::External(url.parse()?),
            )
            .title("小丑鱼")
            // 默认窗口 1440×900（2026-12-15 实测后从 1280×840 改上来）。
            //
            // 这个值**只在首次启动生效** —— 下面 `setFrameAutosaveName("NemoMainWindow")`
            // 会把用户调过的尺寸记进 defaults，之后每次启动恢复上次的 frame。
            // 所以它决定的是「新用户第一眼看到的比例」，不是"每台机器都一样大"。
            //
            // 为什么是 1440×900（用 iframe 探针在 8 档宽度上实测，影院与经典两种布局）：
            //
            //   窗口        #screen    画面比   16:9 视频黑边   侧栏占宽
            //   1180×760    1180×712   1.66     上下 58px      25.4%
            //   1280×840    1280×792   1.62     上下 36px      23.4%
            //   1440×900    1440×852   1.69     上下 21px      20.8%   ← 取这档
            //   1600×1000   1600×952   1.68     上下 26px      18.8%
            //   1700×980    1700×932   1.82     左右 21px      17.6%
            //
            // 判据是「黑边最少 + 侧栏不喧宾夺主」：
            //   · 1280 及以下，16:9 的视频上下要留 36~58px 黑边，用户第一眼就是两条黑杠；
            //   · 1440×900 时 #screen 是 1440×852（1.69），离 1.78 只差 9%，
            //     黑边压到 21px，基本看不出是黑边；
            //   · 再往上（1700×980）画面比反而跑到 1.82，黑边从上下变成左右，
            //     而且窗口已经顶到 14 寸 Mac 的可见区边缘。
            // 另外 1440 宽在影院模式下侧栏浮层只盖住 20.8% 的画面（1280 时是 23.4%）。
            //
            // ⚠️ 不要改成"按屏幕比例算"。看着更聪明，实际更糟：内置屏与外接屏的
            // 逻辑分辨率差一倍（本机 1710×1112 vs 2560×1440），同一套比例算出来
            // 会是两个截然不同的观感；而 autosave 一开，用户第二次启动就再也看不到
            // 这个默认值了 —— 为一个"一次性"的数写自适应逻辑不值。
            .inner_size(1440.0, 900.0)
            .min_inner_size(900.0, 600.0)
            // 网页层必须透明：mpv 视图垫在它下面，画面从透明区透出来
            .transparent(true)
            .initialization_script(&init_script);

            #[cfg(target_os = "macos")]
            {
                // 对应 Swift 的 fullSizeContentView + titlebarAppearsTransparent
                // + titleVisibility = .hidden：内容延伸进标题栏，红绿灯悬浮在网页顶栏上
                wb = wb.title_bar_style(tauri::TitleBarStyle::Overlay).hidden_title(true);
            }

            let win = wb.build()?;

            // 窗口可能落在已拔掉的显示器坐标上（Tauri 不校验，Swift 版自己校验）。
            // 结果会记一行，正常情况这行是「在可见区内」，异常时会写"已居中"。
            #[cfg(target_os = "macos")]
            {
                if let Ok(ns_window) = win.ns_window() {
                    let note = crate::mpv::view::ensure_window_visible(ns_window);
                    bridge::append_line(&handle, &format!("[win] {note}"));
                    // 【2026-12-15 撤除】这里曾经调 view::set_window_backdrop(ns_window)，
                    // 想在窗口自己身上也垫一层不透明底色（"镂空"的第二道网）。
                    // 实测这条路有毒：加上它之后整个 `#[cfg(target_os = "macos")]` 块
                    // 后面的 lower_traffic_lights / setFrameAutosaveName 全部不再执行，
                    // 连 `[mpv] 渲染器就绪` 都消失、网页侧的 render op 退回 SW ——
                    // 也就是 Player 根本没建起来。而同样的二进制在命令行直跑时
                    // libmpv 加载是成功的，说明不是库的问题。
                    // 没有继续深挖：底板的收益已经覆盖这条需求（见 view.rs attach），
                    // 而 NSWindow 的 backgroundColor 要去碰 Tauri 的 transparent 语义，
                    // 属于"改错方向会让整条启动链静默断掉"的高危区。留此记录，
                    // 谁要重试请先用 eprintln 逐步定位，别直接改完就打包。
                }

                // 原生窗口材质（NSGlassEffectView / NSVisualEffectView）已移除。
                // 用户 2026-12-14 晚反馈「毛玻璃难看，还原」：那层材质会把桌面壁纸
                // 糊进侧栏与顶栏，浅色壁纸下读起来是一片发灰的雾。现在这两块回到
                // 不透明的 surface 色（见 theme.css 的 html.native 一节）。
                // 三枚红绿灯的下移与材质无关，仍是独立的一段。

                // 红绿灯下移（P2，2026-12-14）。三枚按钮由 AppKit 画在网页之上，
                // 默认灯心距窗口顶 14pt，而 .topbar 的搜索胶囊中心在 26pt —— 差 12。
                // 与 Swift 版同一个做法：挪整条 NSTitlebarView，绝对值、幂等。
                //
                // 为什么要试两次（现在 0ms + 300ms + 1200ms）：orderFront 那一刻
                // 标题栏还没 layout，容器高读到 0，函数会直接返回"等下一次"。
                // Swift 版用的是「同步试一次 + 下一个 runloop 再来一次」；
                // 这里没有 delegate 可挂，就用两个短延迟补上，多调无副作用。
                if let Ok(ns) = win.ns_window() {
                    let note = crate::mpv::view::lower_traffic_lights(ns, 12.0);
                    bridge::append_line(&handle, &format!("[win] {note}"));
                }
                for (tag, delay) in [("300ms", 300u64), ("1.2s", 1200u64)] {
                    let h2 = handle.clone();
                    std::thread::spawn(move || {
                        std::thread::sleep(std::time::Duration::from_millis(delay));
                        let h3 = h2.clone();
                        let _ = h2.run_on_main_thread(move || {
                            if let Some(w) = h3.get_webview_window("main") {
                                if let Ok(ns) = w.ns_window() {
                                    let note =
                                        crate::mpv::view::lower_traffic_lights(ns, 12.0);
                                    bridge::append_line(
                                        &h3,
                                        &format!("[win] 红绿灯重试({tag})：{note}"),
                                    );
                                }
                            }
                        });
                    });
                }
            }

            // ---- 3. mpv 视图 ----
            #[cfg(target_os = "macos")]
            {
                if embedded {
                    if let Ok(ns_window) = win.ns_window() {
                        let app_for_notify = handle.clone();
                        let notify: Box<dyn Fn(&str, String, Option<&str>) + Send + Sync> =
                            Box::new(move |kind, text, code| {
                                use tauri::Emitter;
                                // 前端 `window.__mpv(kind, text)` 只读前两参；带 code 时多带一参
                                // （向后兼容，不在前端改任何订阅）。
                                let payload = match code {
                                    Some(c) => serde_json::json!([kind, text, c]),
                                    None => serde_json::json!([kind, text]),
                                };
                                let _ = app_for_notify.emit("mpv", payload);
                            });
                        match mpv::Player::new(handle.clone(), ns_window, notify) {
                            Some(p) => {
                                *app.state::<AppState>().player.lock().unwrap() = Some(Arc::new(p));
                                eprintln!("[boot] 内嵌播放内核已就绪");
                            }
                            None => eprintln!("[boot] 内嵌播放内核不可用，降级为外部播放器形态"),
                        }
                    }
                }
            }
            #[cfg(not(target_os = "macos"))]
            let _ = (embedded, &win);

            // ---- 4. 菜单 / 录制任务 ----
            menu::install(&handle);
            recording::restore(&handle);

            #[cfg(target_os = "macos")]
            spawn_switch_probe(handle.clone());
            #[cfg(target_os = "macos")]
            spawn_fs_probe(handle.clone());
            #[cfg(target_os = "macos")]
            spawn_probe_js(handle.clone());
            #[cfg(target_os = "macos")]
            spawn_rec_probe(handle.clone());
            #[cfg(target_os = "macos")]
            spawn_diag_probe(handle.clone());
            // 键盘兜底：菜单 keyEquivalent 在真机不派发（原版同样如此），唯一有效的是进程内拦截。
            // 必须在内嵌视图就位之后装，否则拿不到 NSWindow。
            #[cfg(target_os = "macos")]
            hotkeys::install(handle.clone(), win.clone());
            // 窗口位置/大小记忆：原版 main.swift:859 就一行 setFrameAutosaveName。
            #[cfg(target_os = "macos")]
            hotkeys::autosave_frame(&win, "NemoMainWindow");
            // 自检：造 keyDown 事件喂给监视器，逐条核对 ⌘ 表（见 hotkeys.rs 末尾）。
            // 只能在 reviewed 的冒烟里跑：它会真的触发动作（暂停、开抽屉、加音量）。
            #[cfg(target_os = "macos")]
            if smoke_param("NEMO_SMOKE_HOTKEY").is_some() {
                hotkeys::self_test(handle.clone(), win.clone());
            }

            // ---- 4b. 锁屏 / 休眠 / 唤醒监听（2026-12-27）----
            // 必须在主线程注册（NSWorkspace / NSDistributedNotificationCenter 的通知靠主 runloop 投递）。
            // 原生只在收到事件时 emit `syspower`；暂停、存进度、醒来重建流都在网页层（45-power.js）。
            crate::power::install_power_listeners(handle.clone());

            // ---- 5. 启动健康标记（P0-5 自更新的回滚判据）----
            // 换包脚本把新包拷到位、拉起后，会在 45 秒内等这个标记；等不到就把旧包换回去。
            // 「健康」的判据不是进程还活着（崩在窗口出来之前也算活着过），而是**网页真的跑起来了**：
            // 垫片跑到才会向 /__shell 打信标（P0-3 起还要求 token 正确 —— 顺带证明 init_script 注入成功）。
            spawn_health_marker(handle.clone());

            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("启动失败：检查 127.0.0.1:39107 是否被占用、libmpv 是否可加载")
        .run(|app, event| {
            use tauri::RunEvent;
            // 日志体系：真正退出时标「干净退出」并把已入队日志刷盘（幂等）。
            // 只在「放行退出」的路径上调：第一次 ExitRequested 被 prevent_exit 拦下、
            // 用户随后点「继续录制」的话进程还活着，不能提前标成干净退出。
            if matches!(event, RunEvent::Exit) {
                log::crash::mark_clean_exit();
                log::flush(300);
            }
            // ---- 退出收口（P0-2）+ 退出确认框（A-4）----
            // 以前用户 ⌘Q / 点红叉时进程立刻退出：正在录的 mpv 事件线程被硬杀（.ts 没收尾）、
            // 转封装中的任务停在半路、`recordings.json` 停留在「录制中」。下次启动全变
            // 「已中断」—— 用户看到的是「录了一小时，文件坏了/没了」。
            //
            // 现在分三层：
            //   1. 没有在途工作 → 直接退（顺手放掉电源断言）；
            //   2. 有录制/转封装在跑 → 先 `prevent_exit` 拦住 → 弹原生确认框问一句
            //      （A-4：不声不响卡 20 秒收口比不问更吓人）→ 用户点「停止并退出」才继续：
            //      后台线程让所有录制器 `stop`（正常 END_FILE → finish → remux 落盘）→
            //      等收口完成或超时 → `app.exit(0)`；
            //   3. 收口进行中（EXIT_FINAL）→ 用户再按 ⌘Q 也一律拦住，只认收口线程的
            //      `app.exit(0)`（那是 code=Some，放行），防止第二次 ⌘Q 半路把锅端了。
            if let tauri::RunEvent::ExitRequested { code, api, .. } = &event {
                use std::sync::atomic::Ordering;
                if code.is_some() {
                    // 程序自己调的退出（收口完成后的 app.exit(0)）：放行 + 日志收尾
                    log::crash::mark_clean_exit();
                    log::flush(300);
                    return;
                }
                if EXIT_FINAL.load(Ordering::SeqCst) {
                    api.prevent_exit();
                    return;
                }
                if !recording::has_active() {
                    // 没有在途工作：顺手把电源断言放了（幂等），直接退（日志收尾）
                    crate::power::set_recording_active(false);
                    // 播放档位同样显式释放：不依赖 caffeinate -w 随进程退出的那点延迟
                    crate::power::set_playback_active(false);
                    log::crash::mark_clean_exit();
                    log::flush(300);
                    return;
                }
                api.prevent_exit();
                if EXIT_DIALOG_OPEN.swap(true, Ordering::SeqCst) {
                    return; // 框已经开着，别叠第二个
                }
                let (rec, remux) = recording::counts();
                let app_for_cb = app.clone();
                use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};
                app.dialog()
                    .message(exit_confirm_text(rec, remux))
                    .title("小丑鱼")
                    .kind(MessageDialogKind::Warning)
                    .buttons(MessageDialogButtons::OkCancelCustom(
                        // 第一个是 macOS 的默认按钮（回车触发）：必须放「继续录制」这个安全选项，
                        // 不能放「停止并退出」—— 手快回车一下不该把正在录的任务停掉。
                        "继续录制".into(),
                        "停止并退出".into(),
                    ))
                    .show_with_result(move |res| {
                        EXIT_DIALOG_OPEN.store(false, Ordering::SeqCst);
                        // 只有点了「停止并退出」才退；取消 / 关掉对话框 = 继续录
                        let confirmed = matches!(
                            &res,
                            tauri_plugin_dialog::MessageDialogResult::Custom(s) if s == "停止并退出"
                        );
                        if !confirmed || EXIT_FINAL.swap(true, Ordering::SeqCst) {
                            return;
                        }
                        let app = app_for_cb.clone();
                        std::thread::Builder::new()
                            .name("nemo.exit".into())
                            .spawn(move || {
                                bridge::append_line(
                                    &app,
                                    "[exit] 用户确认退出：有录制/转封装在途，暂缓退出，开始收口（上限 20s）",
                                );
                                let done = recording::shutdown(std::time::Duration::from_secs(20));
                                bridge::append_line(
                                    &app,
                                    &format!(
                                        "[exit] 收口{}，退出",
                                        if done { "完成" } else { "超时（已尽力落盘）" }
                                    ),
                                );
                                app.exit(0);
                            })
                            .ok();
                    });
            }
        });
}

/// 退出收口已启动（只允许拦一次，防止 `app.exit(0)` 再次被自己拦下变成死循环）。
static EXIT_FINAL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// 退出确认框当前是否开着（用户连按 ⌘Q 不叠第二个框）。
static EXIT_DIALOG_OPEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// 退出确认框正文（纯函数，便于单测）。
fn exit_confirm_text(rec: usize, remux: usize) -> String {
    let mut parts = Vec::new();
    if rec > 0 {
        parts.push(format!("{rec} 路录制"));
    }
    if remux > 0 {
        parts.push(format!("{remux} 路转封装"));
    }
    if parts.is_empty() {
        return String::new();
    }
    format!(
        "还有 {} 正在进行。\n\n现在退出会先停止录制并把文件收口（最多等 20 秒），已录内容会保留。",
        parts.join("、")
    )
}

/// 运行时 capability 的权限清单 —— 必须与 `capabilities/default.json` 的 `permissions` 完全一致
/// （单测 `runtime_capability_mirrors_default_json` 守 parity：JSON 改了这里没跟会红）。
const RUNTIME_CAP_PERMISSIONS: &[&str] = &[
    "allow-bridge",
    "allow-app-update-check",
    "allow-mpv-call",
    "allow-win-zoom-toggle",
    "core:default",
    "core:event:default",
    "core:window:default",
    "core:window:allow-start-dragging",
    "core:webview:default",
    "core:app:default",
    "core:path:default",
    "dialog:default",
    "opener:default",
    "notification:default",
];

/// 固定端口被占退回随机端口时，按**实际端口**补一条与 `main` 同权限的 capability（P0-4 补）。
///
/// 为什么不用通配 `127.0.0.1:*` 省事：那等于把口子又开回 P0-4 之前（本机任意端口的页面都能
/// invoke）。运行时加的这一条只放行「本次进程实际监听的端口」，粒度与固定端口清单相同。
fn add_runtime_port_capability(app: &tauri::AppHandle, port: u16) -> tauri::Result<()> {
    let mut cap = tauri::ipc::CapabilityBuilder::new("runtime-port")
        .windows(["main", "pip", "watch"])
        .remote(format!("http://127.0.0.1:{port}/*"))
        .remote(format!("http://localhost:{port}/*"));
    for p in RUNTIME_CAP_PERMISSIONS {
        cap = cap.permission(*p);
    }
    app.add_capability(cap)
}

/// 启动健康标记（P0-5）。网页垫片打到 `/__shell` 信标（说明 HTML 已加载、init_script
/// 注入成功、桥垫片已执行）后，才在数据目录写 `update-healthy`；换包脚本见到它才
/// 删掉旧包备份，否则回滚。平时启动也照写（小文件，换包脚本会在 open 前清掉旧的）。
fn spawn_health_marker(app: tauri::AppHandle) {
    std::thread::Builder::new()
        .name("nemo.health".into())
        .spawn(move || {
            // 最多等 25 秒：换包脚本等 45 秒，留 20 秒余量给慢启动
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(25);
            while std::time::Instant::now() < deadline {
                if static_server::page_ready() {
                    // 信标刚到就写还太早：再给页面 1 秒把启动期脚本跑完
                    std::thread::sleep(std::time::Duration::from_millis(1000));
                    let p = paths::data_root(&app).join("update-healthy");
                    if let Some(d) = p.parent() {
                        let _ = std::fs::create_dir_all(d); // log:ok 健康标记目录建失败会由紧随其后的写入失败体现，由 append_line 记结果
                    }
                    let _ = std::fs::write(&p, bridge::now_ms().to_string()); // log:ok 健康标记写失败只影响更新回滚判据，下一行 append_line 会留下日志
                    bridge::append_line(&app, "[health] 启动健康检查通过（页面已就绪）");
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(200));
            }
            bridge::append_line(&app, "[health] 25s 内未收到页面信标（不写健康标记）");
        })
        .ok();}

/// 冒烟探针的参数信道：环境变量 → `/tmp/kt-smoke.env`。
///
/// 为什么要有文件这一条：macOS 的 LaunchServices 不给 GUI 进程传环境变量
/// （`open --env` 实测完全不生效），而点台/点按钮都没法脚本化（System Events 要
/// 辅助功能授权，本机实测直接 -10004 权限违例）。文件是唯一能在真机进程里递参数的通道：
///   echo "NEMO_SMOKE_SWITCH=http://…/b.m3u8" > /tmp/kt-smoke.env
fn smoke_param(key: &str) -> Option<String> {
    if let Ok(v) = std::env::var(key) {
        if !v.trim().is_empty() {
            return Some(v);
        }
    }
    let text = std::fs::read_to_string("/tmp/kt-smoke.env").ok()?;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            if k.trim() == key {
                return Some(v.trim().to_string());
            }
        }
    }
    None
}

/// 换台回归探针（只给冒烟脚本用，正常启动不生效）。
///
/// 2026-12-13 的事故里，「换台后画面黑掉 + 盖一层『播放已结束』」只能在真机上
/// 点台才复现，而点台这件事没法脚本化（System Events 要辅助功能授权）。所以留一个
/// 环境变量口子，让冒烟脚本能在**真实进程、真实窗口**里做一次 loadfile 换台：
///
///   NEMO_SMOKE_SWITCH=http://…/b.m3u8 NEMO_SMOKE_SWITCH_DELAY=10 \
///     open -a /tmp/NemoDev.app
///
/// 判据写在 tools/smoke/tauri-shell.sh：换台后 tick.log 里必须有
/// `end-file reason=STOP(自己停/换台)` 和新的 `[mpv] 首帧`，且不得出现
/// `end-file reason=EOF`（那会让网页盖上「播放已结束」）。
#[cfg(target_os = "macos")]
fn spawn_switch_probe(app: tauri::AppHandle) {
    let Some(url) = smoke_param("NEMO_SMOKE_SWITCH") else { return };
    let delay: u64 = smoke_param("NEMO_SMOKE_SWITCH_DELAY")
        .and_then(|v| v.parse().ok())
        .unwrap_or(10);
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(delay));
        let player = app.state::<AppState>().player.lock().unwrap().clone();
        match player {
            Some(p) => {
                bridge::append_line(&app, &format!("[smoke] 换台到 {url}"));
                p.play(&url);
            }
            None => bridge::append_line(&app, "[smoke] 内核不可用，换台探针跳过"),
        }
    });
}

/// 诊断包导出探针（只给冒烟脚本用，正常启动不生效）。
///
/// 为什么要探针：诊断包导出只有两条真实入口 —— 设置页那颗按钮（点台没法脚本化，
/// 见 smoke_param 的注释）与 `diag-export` 这个 bridge action（由网页发起）。
/// 走的是**同一条实现** `log::diag::export_with`，所以这一步验到的就是用户点按钮
/// 时会走的那条路；判据（`tools/smoke/tauri-shell.sh` 第 ③ 条）用 `unzip -l` 从
/// 进程外核包结构：必须含 `meta.json` 与 `logs/nemo.jsonl`。
///
/// **专用信道** `/tmp/kt-diag-probe`（不是通用的 `/tmp/kt-smoke.env`，见
/// `diag_probe_requested` 的注释）：
///   `echo "NEMO_SMOKE_DIAG=1" > /tmp/kt-diag-probe`
/// 结果行：`[diag-probe] 通过 path=<zip 全路径>` / `[diag-probe] 失败 <原因>`
#[cfg(target_os = "macos")]
fn spawn_diag_probe(app: tauri::AppHandle) {
    if !diag_probe_requested() {
        return;
    }
    std::thread::spawn(move || {
        // 等等网页层把 web.js.error / 面包屑写进来，包里的东西才有代表性
        std::thread::sleep(std::time::Duration::from_secs(4));
        match crate::log::diag::export_with(&app, Some("NEMO-SYS-001"), &[]) {
            Ok(p) => bridge::append_line(&app, &format!("[diag-probe] 通过 path={}", p.display())),
            Err(e) => bridge::append_line(&app, &format!("[diag-probe] 失败 {e}")),
        }
    });
}

/// 诊断包探针的**专用**信道（QA A-10）：`/tmp/kt-diag-probe`，读完即删。
///
/// 为什么不走通用的 `/tmp/kt-smoke.env`：那是好几个探针共用的，脚本被中断时它会残留；
/// 而这个探针一旦被触发，4 秒后就会往 `~/Downloads` 写一个诊断包 —— 正常的启动不该
/// 因为上一次冒烟的残留文件变成「悄悄导出一个包」。所以另开一个**只给它用**的文件，
/// 并且三条都满足才算数：
///   1. 内容里明确有一行 `NEMO_SMOKE_DIAG=1`；
///   2. 文件在最近 120 秒内被写过（脚本刚写完就 `open` 的窗口够用；旧残留不算）；
///   3. 触发过就**立刻删掉**（一次冒烟只导一次，哪怕脚本中途挂了）。
/// 环境变量那条路保留（手动排查/调试时可以直接给）。
#[cfg(target_os = "macos")]
fn diag_probe_requested() -> bool {
    const CHAN: &str = "/tmp/kt-diag-probe";
    if std::env::var("NEMO_SMOKE_DIAG")
        .map(|v| v.trim() == "1")
        .unwrap_or(false)
    {
        return true;
    }
    let Ok(meta) = std::fs::metadata(CHAN) else { return false };
    let fresh = meta
        .modified()
        .ok()
        .and_then(|m| m.elapsed().ok())
        .map(|d| d.as_secs() <= 120)
        .unwrap_or(false);
    if !fresh {
        return false;
    }
    let Ok(text) = std::fs::read_to_string(CHAN) else { return false };
    if !text.lines().any(|l| l.trim() == "NEMO_SMOKE_DIAG=1") {
        return false;
    }
    if let Err(e) = std::fs::remove_file(CHAN) {
        // 删不掉只是多留一份残留（下次有 120s 时效兜着），不阻断本次导出
        eprintln!("[diag-probe] 清信道文件失败: {e}");
    }
    true
}

/// 全屏**往返**探针（只给冒烟脚本用，正常启动不生效）。
///
/// 要验的不是某个函数，而是一条四段链路 —— 每一段单独看都没毛病，接起来才出错：
///
///   网页那颗按钮 → nativeBridge{action:'window-fs'} → 原生 set_fullscreen
///     → Resized 事件里 emit `winfs` → 网页 applyFsMode 加/删 body.fs-mode
///
/// 为什么必须从**点按钮**进，而不是直接 `set_fullscreen(true)`：那样只覆盖了后三段，
/// 恰好把最容易错的前两段（网页以为发了、原生没收到，或者反过来）漏掉 —— 2026-12-13
/// 的「全屏只收起了侧栏、窗口没动」正是前两段断在原地。同理也不能只验进不验出：
/// 退出链路（Esc / 再点一次）走的是另一条返回值。
///
/// 用法（沿用换台探针的文件信道，原因见 smoke_param 的注释）：
///   echo "NEMO_SMOKE_FS=8" > /tmp/kt-smoke.env
/// 判据：tick.log 里依次出现 `[web] fs-mode=1` 和 `[web] fs-mode=0`
/// —— 这两行只可能由 applyFsMode 写出，也就是 winfs 这条反向通道真的通了。
#[cfg(target_os = "macos")]
fn spawn_fs_probe(app: tauri::AppHandle) {
    let Some(delay) = smoke_param("NEMO_SMOKE_FS").and_then(|v| v.parse::<u64>().ok()) else {
        return;
    };
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(delay));
        let Some(w) = app.get_webview_window("main") else { return };
        // 点按钮而不是直接改窗口：见函数注释。`.click()` 走的是同一条 addEventListener。
        bridge::append_line(&app, "[smoke] 点全屏按钮（进）");
        let _ = w.eval("document.getElementById('fullscreen').click()");
        std::thread::sleep(std::time::Duration::from_secs(3));
        bridge::append_line(
            &app,
            &format!("[smoke] 3s 后窗口 fs={}", w.is_fullscreen().unwrap_or(false)),
        );
        bridge::append_line(&app, "[smoke] 点全屏按钮（出）");
        let _ = w.eval("document.getElementById('fullscreen').click()");
        std::thread::sleep(std::time::Duration::from_secs(2));
        bridge::append_line(
            &app,
            &format!("[smoke] 退出后窗口 fs={}", w.is_fullscreen().unwrap_or(false)),
        );
    });
}

/// 录制全链路探针（只给冒烟脚本用，正常启动不生效）。
///
/// 要验的是一条**四段**链路，任何一段单独看都"没问题"：
///   建任务 → mpv `stream-record` 落 .ts → END_FILE 收口 → AVFoundation 转封装 → 指到 .mp4
///
/// 为什么必须在真机进程里跑：录制依赖内嵌内核与真实磁盘，纯单元测试能覆盖的只有
/// 最后一段（`remux::to_mp4` 的探针）。而用户报的是"录完了还是 ts 后缀"——
/// 那句话的落点在**状态机**上，不在转封装函数里。
///
/// 用法（沿用换台探针的文件信道，原因见 smoke_param 的注释）：
///   NEMO_SMOKE_REC=http://127.0.0.1:8099/kt-test.ts NEMO_SMOKE_REC_SECS=6
/// 判据：tick.log 里出现 `[rec-probe] 通过 status=done 后缀=mp4 ftyp=yes 源已删=yes`
#[cfg(target_os = "macos")]
fn spawn_rec_probe(app: tauri::AppHandle) {
    let Some(url) = smoke_param("NEMO_SMOKE_REC") else { return };
    let secs: f64 = smoke_param("NEMO_SMOKE_REC_SECS")
        .and_then(|v| v.parse().ok())
        .unwrap_or(6.0);
    let keep = smoke_param("NEMO_SMOKE_REC_KEEP").is_some();
    std::thread::spawn(move || {
        // 等内嵌内核就位（Player::new 在 setup 里跑，几秒内完成）
        std::thread::sleep(std::time::Duration::from_secs(3));
        if !mpv::available() {
            bridge::append_line(&app, "[rec-probe] 失败：内嵌内核不可用，录制起不来");
            return;
        }
        let id = match recording::create(&app, &url, "冒烟", "录制自检", "mp4", 0.0, secs, false) {
            Ok(id) => id,
            Err(e) => {
                bridge::append_line(&app, &format!("[rec-probe] 失败：建任务被拒（{e}）"));
                return;
            }
        };
        bridge::append_line(&app, &format!("[rec-probe] 已建任务 {id}，录 {secs}s → {url}"));

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(180);
        let mut last = String::from("queued");
        while std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(500));
            let Some(t) = recording::list().into_iter().find(|t| t.id == id) else { break };
            if t.status != last {
                last = t.status.clone();
                bridge::append_line(
                    &app,
                    &format!("[rec-probe] 状态={} 体积={} 文件={}", t.status, t.size, t.file),
                );
            }
            if t.status == "queued" || t.status == "recording" || t.status == "remuxing" {
                continue;
            }
            // 收口了，按三条判据验收
            let is_mp4 = t.file.ends_with(".mp4");
            let ts_left = std::path::Path::new(&t.file).with_extension("ts").exists();
            let ftyp = {
                use std::io::Read;
                let mut b = [0u8; 12];
                std::fs::File::open(&t.file)
                    .and_then(|mut f| f.read_exact(&mut b))
                    .map(|_| &b[4..8] == b"ftyp")
                    .unwrap_or(false)
            };
            let verdict = if t.status == "done" && is_mp4 && ftyp && !ts_left {
                format!("[rec-probe] 通过 status=done 后缀=mp4 ftyp=yes 源已删=yes 体积={}", t.size)
            } else {
                format!(
                    "[rec-probe] 失败：status={} 后缀={} ftyp={} 源还在={} 错误={:?}",
                    t.status,
                    if is_mp4 { "mp4" } else { "非mp4" },
                    ftyp,
                    ts_left,
                    t.error
                )
            };
            bridge::append_line(&app, &verdict);
            // 默认清理，免得每次冒烟都在录制目录里堆一个文件
            if !keep {
                let _ = recording::remove(&app, &id, true);
            }
            return;
        }
        bridge::append_line(&app, &format!("[rec-probe] 失败：180s 内没收口（最后状态 {last}）"));
    });
}

/// 通用真机探针：让网页发一次请求，把结果落盘（只给冒烟脚本用）。
///
/// 为什么需要它：迁移里最难查的不是"报错"，是**静默失败** —— fetch 被 ATS 拒、
/// 跨域被拦、某个 API 在 WKWebView 里不存在。界面上只表现为"一直转圈"或"加载失败"，
/// 原生日志里一个字都看不到。有了这个口子，任何网页侧假设都能在**真实 WKWebView、
/// 真实 ATS、真实 origin** 下验一次。
///
///   echo "NEMO_SMOKE_FETCH=http://example.com/x" > /tmp/kt-smoke.env
///   echo "NEMO_SMOKE_JS=6" >> /tmp/kt-smoke.env     # 可选：延迟秒数
/// 结果写成 `[probe] fetch → 200 len=…` 或 `… → FAIL <原文>`。
#[cfg(target_os = "macos")]
fn spawn_probe_js(app: tauri::AppHandle) {
    let Some(target) = smoke_param("NEMO_SMOKE_FETCH") else { return };
    let delay: u64 = smoke_param("NEMO_SMOKE_JS")
        .and_then(|v| v.parse().ok())
        .unwrap_or(6);
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(delay));
        let Some(w) = app.get_webview_window("main") else { return };
        bridge::append_line(&app, &format!("[probe] fetch {target}"));
        // 结果必须走网页 → 原生的桥回来（eval 没有返回值通道）。用垫片提供的
        // messageHandlers.iptv，和业务代码同一条路 —— 顺便证明那条桥在真壳里是通的。
        let js = r#"(function () {
  // 回传走本地服务的 /__probe，不用 window.webkit：eval 的执行上下文里拿不到
  // 页面垫片挂的那个对象（2026-12-13 实测 post 不出去，改用 HTTP 才定得了案）。
  // P0-3 起 /__probe 要会话 token（页面 init_script 注入的 window.__nemoToken）。
  var post = function (m) {
    fetch('/__probe?nt=' + encodeURIComponent(window.__nemoToken || '') +
          '&m=' + encodeURIComponent(m)).catch(function () {});
  };
  var u = __URL__;
  var t0 = Date.now();
  post('start ' + u);
  fetch(u, { cache: 'no-store' }).then(function (r) {
    return r.text().then(function (b) {
      post('fetch → ' + r.status + ' len=' + b.length + ' in ' + (Date.now() - t0) + 'ms');
    });
  }).catch(function (e) {
    post('fetch → FAIL ' + ((e && e.message) ? e.message : String(e)));
  });
  // **no-cors 才是 ATS 的判据**：它不受 CORS 约束，resolve 就说明请求真的发出去了。
  // 默认模式的 fetch 在跨域时报的是 "Load failed"（WebKit 的 TypeError），
  // 那是 CORS，不是 ATS —— 两者混在一起会把结论判反（2026-12-13 差点犯这个错）。
  fetch(u, { mode: 'no-cors', cache: 'no-store' }).then(function () {
    post('no-cors → ok（请求发出去了，未被 ATS 拦）');
  }).catch(function (e) {
    post('no-cors → FAIL ' + ((e && e.message) ? e.message : String(e)));
  });
  var im = new Image();
  im.onload = function () { post('img → ok ' + im.naturalWidth + 'x' + im.naturalHeight); };
  im.onerror = function () { post('img → FAIL (onerror)'); };
  im.src = u;
})();"#
        .replace("__URL__", &format!("{target:?}"));
        let _ = w.eval(&js);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 运行时 capability 的权限清单与 remote 清单必须与 `capabilities/default.json` 一致 ——
    /// 否则固定端口与随机端口两套 ACL 会漂移（一边能调、一边被拒）。
    #[test]
    fn runtime_capability_mirrors_default_json() {
        let raw = include_str!("../capabilities/default.json");
        let v: serde_json::Value = serde_json::from_str(raw).expect("default.json 必须是合法 JSON");

        let perms: Vec<&str> = v["permissions"]
            .as_array()
            .expect("permissions 数组")
            .iter()
            .map(|x| x.as_str().expect("权限名是字符串"))
            .collect();
        assert_eq!(perms, RUNTIME_CAP_PERMISSIONS, "default.json 权限清单变了，运行时 capability 没跟上");

        let got: Vec<String> = v["remote"]["urls"]
            .as_array()
            .expect("remote.urls 数组")
            .iter()
            .map(|x| x.as_str().unwrap().to_string())
            .collect();
        let expected = vec![
            format!("http://127.0.0.1:{}/*", static_server::PREFERRED_PORT),
            format!("http://localhost:{}/*", static_server::PREFERRED_PORT),
        ];
        assert_eq!(got, expected, "default.json 的 remote.urls 必须恰好是固定端口的两种回环写法");
        // 运行时的模板与固定清单同构：把 PREFERRED_PORT 填进同样的两种写法
        let port = static_server::PREFERRED_PORT;
        assert_eq!(
            vec![format!("http://127.0.0.1:{port}/*"), format!("http://localhost:{port}/*")],
            expected
        );

        let windows: Vec<&str> = v["windows"].as_array().unwrap().iter().map(|x| x.as_str().unwrap()).collect();
        assert_eq!(windows, vec!["main", "pip", "watch"]);
    }

    /// A-4：退出确认框文案按在途任务种类拼，空则返回空串（调用方据此不弹）。
    #[test]
    fn exit_confirm_text_lists_active_work() {
        let both = exit_confirm_text(2, 1);
        assert!(both.contains("2 路录制、1 路转封装"), "{both}");
        assert!(both.contains("已录内容会保留"), "{both}");

        let rec_only = exit_confirm_text(1, 0);
        assert!(rec_only.contains("1 路录制"), "{rec_only}");
        assert!(!rec_only.contains("转封装"), "{rec_only}");

        let remux_only = exit_confirm_text(0, 3);
        assert!(remux_only.contains("3 路转封装"), "{remux_only}");
        assert!(!remux_only.contains("路录制"), "{remux_only}");

        assert_eq!(exit_confirm_text(0, 0), "");
    }
}
