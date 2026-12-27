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

// Windows release 构建必须是 GUI 子系统（IMAGE_SUBSYSTEM_WINDOWS_GUI）：
// 没有这一行 exe 是控制台程序（CUI），用户双击后屏幕后面会多出一个 cmd 黑框。
// 2026-12-16「删除 Windows 支持」那次把原来的 `windows_subsystem` 一并删了，
// 移植回来时漏补（2026-12-20 用户反馈「打开小丑鱼后面弹一个 cmd 黑框」查出来）。
// debug 构建保留控制台，开发时能看到输出。
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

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
// Windows：主窗口几何记忆（prefs 的 winRect 键；替代 macOS 的 setFrameAutosaveName）
#[cfg(windows)]
mod win_close;
// Windows：缩略图/最小化还原用的「不透明海报」子窗口（见其头注释）
#[cfg(windows)]
mod win_poster;
#[cfg(windows)]
mod win_rect;
#[cfg(windows)]
mod win_shell;
// 应用图标 8 张图稿（4 组 × 浅/深）：mac Dock（dock.rs）与 Windows 运行期图标（win_icon.rs）共用
mod appicon;
#[cfg(windows)]
mod win_icon;
#[cfg(windows)]
mod remux_win;

/// Windows 上所有 WebView 共用的浏览器参数（主窗口与画中画窗口必须完全一致）。
///
/// 两条原因：
/// 1. 关掉「被遮挡/后台」节流：透明无边框窗口会被 WebView2 误判为不可见，页面定时器被
///    压后几十秒、`evaluate_script` 下发的菜单/媒体键事件要等十几秒才执行。
/// 2. **WebView2 要求同进程、同用户数据目录的环境参数一致**：若哪天有第二个窗口要自己
///    另建环境、参数又和这里不一样，CreateCoreWebView2Controller 会直接返回 0x8007139F
///    （ERROR_INVALID_STATE）。现在画中画窗口是共享主窗口这份环境（见 main_webview2_env），
///    参数只在主窗口给一次；要加窗口请继续走共享，别各写各的。
#[cfg(windows)]
pub(crate) const BROWSER_ARGS: &str =
    "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection,CalculateNativeWinOcclusion,IntensiveWakeUpThrottling \
     --disable-background-timer-throttling \
     --disable-backgrounding-occluded-windows \
     --disable-renderer-backgrounding";

// 主窗口的 WebView2 环境（Windows，进程内唯一一份，只在主线程取用）。
//
// 为什么画中画窗口要共享它（2026-12-17 真机定位）：WebView2 同一用户数据目录在同进程里
// 只允许一份环境。画中画窗口若让 wry 自己再建一份，真机上两种结局都见过：参数不同 →
// CreateCoreWebView2ControllerWithOptions 立刻返回 0x8007139F（ERROR_INVALID_STATE）；
// 参数相同 → 环境建得出来，但控制器完成回调永不回到 wait_with_pump 的消息泵里。
// Tauri 对 on_new_window 也要求「Windows 上必须复用调用方 webview 的环境」。
// 不过真机证明光共享还不够：还得避开「在 tao 的消息派发里建第二个控制器」，
// 见 bridge.rs 的 precreate_pip_window（启动时在 setup 里预建）。
//
// 用 thread_local 而不是 static Mutex：ICoreWebView2Environment 是 COM 接口（!Send），
// 而它只在主线程被读写（capture_webview2_env 在主窗口建好后立即调；main_webview2_env
// 由 precreate_pip_window 在 setup 里调，两者都在主线程）。
#[cfg(windows)]
thread_local! {
    static MAIN_WEBVIEW2_ENV: std::cell::RefCell<
        Option<webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Environment>,
    > = const { std::cell::RefCell::new(None) };
}

/// 主窗口建好后把它的 WebView2 环境存进线程本地（主线程调用）。
#[cfg(windows)]
fn capture_webview2_env(win: &tauri::WebviewWindow) {
    let _ = win.with_webview(|wv| {
        MAIN_WEBVIEW2_ENV.with(|slot| *slot.borrow_mut() = Some(wv.environment()));
    });
}

/// 取主窗口的 WebView2 环境副本（只在主线程调；主窗口还没建好时返回 None）。
#[cfg(windows)]
pub(crate) fn main_webview2_env(
) -> Option<webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Environment> {
    MAIN_WEBVIEW2_ENV.with(|slot| slot.borrow().clone())
}

use bridge::AppState;
use std::sync::Arc;
use tauri::Manager;

/// Windows：GUI 子系统没有控制台，`eprintln!` 在双击启动时是黑洞。
///
/// 为什么必须在 `main()` 第一行做：`ffi::load()` 的「已加载 libmpv」、启动自述、
/// `[boot] 内嵌播放内核已就绪` 以及 panic 全都走 stderr；把这些交给控制台等于
/// 「真机出问题时一行日志都没有」。这里把 `STD_ERROR_HANDLE` 换成
/// `%APPDATA%\top.wusi321.nemo\tick.log` 的追加句柄（与 bridge 的 tick.log 同一个文件），
/// 之后所有 `eprintln!` 自动落盘。Rust 的 `io::stderr()` 每次写都现取 `GetStdHandle`，
/// 所以只要在任何输出之前换掉即可。
#[cfg(windows)]
fn redirect_stderr_to_log() {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::System::Console::{SetStdHandle, STD_ERROR_HANDLE};
    let base = std::env::var_os("APPDATA")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("top.wusi321.nemo");
    let _ = std::fs::create_dir_all(&base);
    let path = base.join("tick.log");
    let Ok(file) = std::fs::OpenOptions::new().create(true).append(true).open(&path) else {
        return;
    };
    let raw = file.as_raw_handle();
    // 句柄要活到进程结束：把 File 泄掉（不关句柄），stderr 才能一直写进这个文件。
    std::mem::forget(file);
    unsafe {
        SetStdHandle(STD_ERROR_HANDLE, raw as _);
    }
}

/// WebView2 Runtime 是否已安装（Windows 启动前探测）。
///
/// 官方安装包（NSIS `webviewInstallMode: downloadBootstrapper`）会在装的时候把 Runtime
/// 装上；但便携/被剥离的机器上如果没有 Runtime，Tauri 建窗会直接失败 —— 用户看到的
/// 只是「双击没反应」。所以在建窗前先探一次注册表（Microsoft 文档给的判定键：
/// EdgeUpdate\Clients\{F3017226-…} 的 `pv` 非空且不为 0.0.0.0），缺了就弹中文提示。
#[cfg(windows)]
fn webview2_runtime_installed() -> bool {
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE,
        KEY_READ,
    };
    const GUID: &str = "{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}";
    let wide = |s: &str| -> Vec<u16> {
        use std::os::windows::ffi::OsStrExt;
        std::ffi::OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
    };
    let value = wide("pv");
    let subs = [
        format!("SOFTWARE\\WOW6432Node\\Microsoft\\EdgeUpdate\\Clients\\{GUID}"),
        format!("SOFTWARE\\Microsoft\\EdgeUpdate\\Clients\\{GUID}"),
    ];
    for root in [HKEY_LOCAL_MACHINE, HKEY_CURRENT_USER] {
        for sub in &subs {
            let mut hkey: HKEY = std::ptr::null_mut();
            let rc = unsafe { RegOpenKeyExW(root, wide(sub).as_ptr(), 0, KEY_READ, &mut hkey) };
            if rc != 0 {
                continue;
            }
            let mut ty: u32 = 0;
            let mut size: u32 = 0;
            // 先问长度（lpData 给 null）
            let rc = unsafe {
                RegQueryValueExW(hkey, value.as_ptr(), std::ptr::null_mut(), &mut ty, std::ptr::null_mut(), &mut size)
            };
            let mut ok = false;
            if rc == 0 && size >= 2 {
                let mut buf: Vec<u16> = vec![0; (size as usize).div_ceil(2)];
                let mut size2 = size;
                let rc2 = unsafe {
                    RegQueryValueExW(
                        hkey,
                        value.as_ptr(),
                        std::ptr::null_mut(),
                        &mut ty,
                        buf.as_mut_ptr() as *mut u8,
                        &mut size2,
                    )
                };
                if rc2 == 0 {
                    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
                    let s = String::from_utf16_lossy(&buf[..end]);
                    let s = s.trim();
                    ok = !s.is_empty() && s != "0.0.0.0";
                }
            }
            unsafe { RegCloseKey(hkey) };
            if ok {
                return true;
            }
        }
    }
    false
}

/// 缺 WebView2 Runtime 时的中文提示（模态框，然后退出）。
#[cfg(windows)]
fn prompt_missing_webview2() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};
    let wide = |s: &str| -> Vec<u16> {
        use std::os::windows::ffi::OsStrExt;
        std::ffi::OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
    };
    let text = "小丑鱼需要 Microsoft Edge WebView2 运行库才能显示界面。\n\n\
                请先安装 WebView2 Runtime 后重新启动：\n\
                https://developer.microsoft.com/microsoft-edge/webview2/\n\n\
                （使用安装包安装时会自动安装，无需手动处理）";
    let title = "小丑鱼 · 缺少 WebView2 运行库";
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            wide(text).as_ptr(),
            wide(title).as_ptr(),
            MB_OK | MB_ICONERROR,
        );
    }
}

/// 上一次广播出去的「窗口是否全屏」。`on_window_event` 里只在翻转时 emit，
/// 所以需要一份进程内的记忆（见那段注释：拖窗口边框会连续触发 Resized）。
static FS_LAST: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn main() {
    // Windows：先把 stderr 落到 tick.log（GUI 没有控制台；必须在任何输出之前）。
    #[cfg(windows)]
    {
        redirect_stderr_to_log();
        // 缺 WebView2 Runtime：建窗必败，先给一句人话再退出（只在真的没有时触发）。
        if !webview2_runtime_installed() {
            eprintln!("[boot] 未检测到 WebView2 Runtime，弹出提示并退出");
            prompt_missing_webview2();
            std::process::exit(1);
        }
        // panic 默认只打 stderr；这里额外落一行带线程名的标记，方便在 tick.log 里一眼找到。
        let prev = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            eprintln!("[panic] {info}");
            prev(info);
        }));
    }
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
    // Windows（P2）：旧 WinForms 壳（v1.9.7）的 WebView2 存储接管 —— 同样必须在
    // WebView 创建之前（新壳的 EBWebView 一旦建出就不再接管，见 paths.rs 注释）。
    for note in paths::adopt_legacy_win_shell() {
        eprintln!("{note}");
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
            // 双击顶栏最大化/还原（逐帧动画，见 win_zoom.rs 头注释）
            win_zoom::win_zoom_toggle,
            // Windows：无边框窗口没有系统菜单栏，网页顶栏的「菜单」按钮弹原生菜单
            // （同一棵菜单树，走 window.popup_menu）。macOS 上不用、也不会被调到。
            menu::menu_popup
        ])
        .on_menu_event(|app, ev| {
            use tauri::Emitter;
            let id = ev.id().0.as_str();
            // Windows：托盘右键菜单与网页顶栏「菜单」弹出的是同一棵应用菜单树（menu.rs）。
            // 「暂停 / 继续」与媒体键同路：原生直切内核再发 `mpv ["paused", …]` 对齐网页按钮
            // （窗口隐藏/后台时网页脚本可能被 WebView2 压后，见 docs/windows-port.md 坑 15）。
            #[cfg(windows)]
            if crate::win_shell::handle_menu_event(app, id) {
                return;
            }
            // 再给原生自己处理的项（重新载入 / 全屏 / 打开录制文件夹 / 浏览器打开直链；
            // Windows 另有 显示主窗口 / 隐藏 / 退出 / 关于）。它们没有对应的网页 `cmds.on`，
            // 直接转发会让网页弹出「未登记的命令」。
            if crate::menu::handle_native(app, id) {
                return;
            }
            // 菜单只发 id，业务判断全在网页（与 Swift 版同一分工）
            let _ = app.emit("menu", serde_json::json!({ "id": id }));
        })
        .on_window_event(|window, event| {
            use tauri::{Emitter, Manager};
            // Windows（P2）：主窗口几何记忆。
            //   * Moved/Resized → 记内存里的「正常态几何」；最大化/全屏/最小化时不记，
            //     否则铺满屏的矩形会顶掉还原尺寸；
            //   * CloseRequested → 落盘到 prefs（此刻窗口还在，坐标读得到；Destroyed 就晚了）。
            #[cfg(windows)]
            if window.label() == "main" {
                match event {
                    tauri::WindowEvent::Moved(_) | tauri::WindowEvent::Resized(_) => {
                        if let Some(w) = window.app_handle().get_webview_window("main") {
                            crate::win_rect::note_geometry(&w);
                        }
                    }
                    tauri::WindowEvent::CloseRequested { api, .. } => {
                        let app = window.app_handle().clone();
                        if let Some(w) = app.get_webview_window("main") {
                            crate::win_rect::save(&app, &w);
                        }
                        // Windows：关闭按钮（网页 #winClose / Alt+F4 / 任务栏关闭）统一走「隐藏到托盘
                        // 还是退出应用」确认（win_close::on_close_requested 内部先 prevent_close）。
                        crate::win_close::on_close_requested(&app, api);
                    }
                    _ => {}
                }
            }
            // Windows：跨显示器拖动 / 系统改缩放（125% ↔ 150%）时窗口发的是
            // ScaleFactorChanged 而不是 Resized。mpv 子窗口的矩形是物理像素，
            // 必须按新 DPI 重算一次，否则画面与网页层差一个缩放比。
            #[cfg(windows)]
            if let tauri::WindowEvent::ScaleFactorChanged { .. } = event {
                if window.label() == "main" {
                    let app0 = window.app_handle().clone();
                    let st = app0.state::<crate::bridge::AppState>();
                    let guard = st.player.lock();
                    if let Ok(g) = guard {
                        if let Some(p) = g.as_ref() {
                            p.on_window_resized();
                        }
                    }
                }
            }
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
                        // Windows：宿主弹窗的跟随目标换回主窗口（不用 SetParent，画面不中断）。
                        #[cfg(windows)]
                        {
                            let st = app.state::<crate::bridge::AppState>();
                            let g = st.player.lock().unwrap();
                            if let Some(p) = g.as_ref() {
                                if let Some(main) = app.get_webview_window("main") {
                                    if let Ok(h) = main.hwnd() {
                                        let ok = p.retarget_view_now(h.0 as isize as usize, false);
                                        crate::bridge::append_line(
                                            &app,
                                            &format!("[pip] 播放宿主已挂回主窗口 retarget={ok}"),
                                        );
                                    }
                                }
                            }
                            drop(g);
                            crate::bridge::append_line(
                                &app,
                                "[pip] 窗口被外部关闭，播放宿主已挂回主窗口",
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

            // ---- Windows：画中画窗口不能被真关闭（2026-12-17）----
            // 画中画窗口是启动时预建的（运行时再建 WebView2 窗口会挂死，见
            // bridge.rs 的 precreate_pip_window），真关了就没法再建。所以 Alt+F4 /
            // 任务栏关闭 / 系统关闭一律拦住，转成「退出画中画」：宿主挂回主窗口、
            // 窗口藏起来、通知网页复位 pipOn —— 下次还能再进。
            // 注意别塞进上面那个 `if let Destroyed` 块里（只有 Destroyed 才会进去，
            // CloseRequested 永远匹配不上）。
            #[cfg(windows)]
            if window.label() == "pip" {
                if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                    api.prevent_close();
                    crate::bridge::pip_exit_from_window(window.app_handle());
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
            // 投屏 worker 预热：后台懒起（不阻塞窗口），失败静默、用时再按需重拉（见 cast.rs）。
            cast::warmup(root.clone(), paths::data_root(&handle));
            let server = static_server::start(root.clone(), overlay.clone(), handle.clone())?;
            // P0-4 补（随机端口自愈，main 2026-12-24 / Windows 适配 2026-12-27）：
            // capabilities/default.json 只静态放行固定端口 39107 的 127.0.0.1 / localhost / 127.0.0.2。
            // Windows 的 static_server 在 39107 被占时会退回随机端口，回环地址还可能是 127.0.0.2，
            // 页面 origin 随之变化，ACL 会把 invoke 全拒 —— 以前等于「界面能开、原生桥全废」。
            // 这里按**实际 host:port** 运行时追加一条同权限的 capability，原生桥照常可用；静态清单已覆盖的不补。
            if !static_capability_covers(&server.host, server.port) {
                match add_runtime_port_capability(&handle, &server.host, server.port) {
                    Ok(()) => bridge::append_line(
                        &handle,
                        &format!(
                            "[http] 回环地址 {}:{} 不在静态 ACL 里：已按实际 host:port 追加运行时 capability，原生桥可用",
                            server.host, server.port
                        ),
                    ),
                    Err(e) => bridge::append_line(
                        &handle,
                        &format!(
                            "[http] 回环地址 {}:{}：追加运行时 capability 失败（{e}），原生桥不可用",
                            server.host, server.port
                        ),
                    ),
                }
            }
            let host = if server.host.contains(':') { format!("[{}]", server.host) } else { server.host.clone() };
            let url = format!("http://{host}:{}/index.html", server.port);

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
            .initialization_script(&init_script)
            // 网页层必须透明：mpv 宿主弹窗垫在主窗口正下方（见 mpv/view_win.rs），
            // 网页透明处 DWM 把主窗口透出其后的宿主弹窗，画面才露得出来。
            .transparent(true);

            #[cfg(target_os = "macos")]
            {
                // 对应 Swift 的 fullSizeContentView + titlebarAppearsTransparent
                // + titleVisibility = .hidden：内容延伸进标题栏，红绿灯悬浮在网页顶栏上
                wb = wb.title_bar_style(tauri::TitleBarStyle::Overlay).hidden_title(true);
            }
            #[cfg(windows)]
            {
                // 无边框：Windows 没有「透明标题栏 + 悬浮红绿灯」，留着系统标题栏就会在
                // 顶栏上多出一条浅色系统条。最小化/最大化/关闭由网页层自绘
                // （00-tauri-bridge.js 在 html.native-win 下建 #winCtl），拖动靠
                // data-tauri-drag-region（Tauri 的 drag.js 在 Windows 同样生效）。
                wb = wb.decorations(false);
                // 关掉「被遮挡/后台」节流（主窗与画中画共用同一份 WebView2 环境，参数只在这里给一次）
                wb = wb.additional_browser_args(BROWSER_ARGS);
            }

            let win = wb.build()?;

            // 把主窗口的 WebView2 环境存下来，画中画窗口必须复用它（见 main_webview2_env）。
            #[cfg(windows)]
            capture_webview2_env(&win);

            // Windows：把画中画窗口在 setup 里先建好藏起来（进出画中画只 show/hide）。
            //
            // 为什么不能等用户按按钮时再建：运行时 `WebviewWindowBuilder::build()` 会挂在
            // `CreateCoreWebView2ControllerWithOptions` 的完成回调上永不返回（真机实测：12 秒
            // 里消息泵转了 1262 条消息、回调就是不来；同一份代码挪到 setup 里建第二个窗口
            // 立刻成功）。详见 bridge.rs 的 `precreate_pip_window`。
            #[cfg(windows)]
            match bridge::precreate_pip_window(&handle) {
                Ok(()) => bridge::append_line(&handle, "[pip] 画中画窗口已预建（隐藏待用）"),
                Err(e) => bridge::append_line(&handle, &format!("[pip] 预建画中画窗口失败：{e}")),
            }

            // Windows（P2）：按 prefs 恢复上次的位置/大小/最大化（含「不在任何屏内就居中」校验）。
            // 必须在 mpv 视图挂上来之前：视图几何跟着窗口走，先摆好窗口再建子窗口少一次重算。
            #[cfg(windows)]
            crate::win_rect::restore(&handle, &win);

            // Windows：启动看门狗（2026-12-20）。本机回环被过滤软件随机重置时，启动自检
            // 可能碰巧全过、页面脚本却在加载途中挂掉一两个 —— 表现就是启动动画永远不摘。
            // 页面 JS 没在期限内报到 boot[now] 就换回环地址重载（见 static_server）。
            #[cfg(windows)]
            static_server::spawn_boot_watchdog(
                handle.clone(),
                root.clone(),
                overlay.clone(),
                server.host.clone(),
                server.port,
            );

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
            #[cfg(windows)]
            {
                // Windows：传给 Player 的不是 NSWindow，而是宿主窗口的 HWND（`win.hwnd()`），
                // 由 mpv/view_win.rs 在里面建一块子窗口交给 mpv 的 `wid` 自渲染。
                if embedded {
                    match win.hwnd() {
                        Ok(h) => {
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
                            match mpv::Player::new(
                                handle.clone(),
                                h.0 as *mut std::ffi::c_void,
                                notify,
                            ) {
                                Some(p) => {
                                    *app.state::<AppState>().player.lock().unwrap() =
                                        Some(Arc::new(p));
                                    eprintln!("[boot] 内嵌播放内核已就绪");
                                    bridge::append_line(
                                        &handle,
                                        "[boot] 内嵌播放内核已就绪（Windows wid 自渲染）",
                                    );
                                }
                                None => {
                                    eprintln!("[boot] 内嵌播放内核不可用，降级为外部播放器形态");
                                    bridge::append_line(
                                        &handle,
                                        "[boot] 内嵌播放内核不可用（无子窗口或无 libmpv），降级为外部播放器形态",
                                    );
                                }
                            }
                        }
                        Err(e) => {
                            eprintln!("[boot] 取主窗口 HWND 失败：{e}");
                            bridge::append_line(&handle, &format!("[boot] 取主窗口 HWND 失败：{e}"));
                        }
                    }
                }
            }
            #[cfg(all(not(target_os = "macos"), not(windows)))]
            let _ = (embedded, &win);

            // ---- 4. 托盘 / 菜单 / 录制任务 ----
            // 顺序：Windows 先装托盘（win_shell::setup 里还会把主窗口/托盘换成 Windows 栅格的
            // 初始图标），再 menu::install → rebuild 把完整应用菜单挂到托盘与弹窗上。
            // 反过来的话，菜单第一次建好时托盘还不存在，只能等下一次 uistate 才补上。
            // 默认不改变关闭行为（点窗口关闭仍是退出，与 macOS 一致）。
            #[cfg(windows)]
            win_shell::setup(&handle, win.hwnd().map(|h| h.0 as isize).unwrap_or(0));
            menu::install(&handle);
            recording::restore(&handle);

            #[cfg(target_os = "macos")]
            spawn_switch_probe(handle.clone());
            #[cfg(target_os = "macos")]
            spawn_fs_probe(handle.clone());
            #[cfg(target_os = "macos")]
            spawn_probe_js(handle.clone());
            #[cfg(any(target_os = "macos", windows))]
            spawn_rec_probe(handle.clone());
            // Windows 冒烟（真机自检用；正常启动不生效）：见 spawn_smoke_win / tools/smoke/tauri-win.ps1
            #[cfg(windows)]
            spawn_smoke_win(handle.clone());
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

/// Windows 冒烟探针：按 smoke.env 里的参数在**真实进程、真实窗口**里起播 / 换台。
///
/// 读的键（都从 `%APPDATA%\top.wusi321.nemo\smoke.env` 或环境变量来，见 smoke_param）：
///   NEMO_SMOKE_PLAY=<url>          启动后 delay 秒调 player.play(url)
///   NEMO_SMOKE_PLAY_DELAY=<秒>     默认 6（等窗口 + 内核就绪）
///   NEMO_SMOKE_RECT=l,t,r,b,vw,vh  可选：直接发布一份几何（不等网页 publish，排障用）
///   NEMO_SMOKE_SWITCH=<url>        换台到第二条流
///   NEMO_SMOKE_SWITCH_DELAY=<秒>   换台时刻（从进程启动算），默认 14
///   NEMO_SMOKE_PIP=1               起播后自动进出画中画一次（真机验证用，正常启动不设）
///   NEMO_SMOKE_PIP=2               连续进出两次（验证隐藏后还能再进，Windows 预建窗口回归用）
///   NEMO_SMOKE_PIP_DELAY=<秒>      起播后多久进画中画，默认 4
///   NEMO_SMOKE_PIP_EXIT_DELAY=<秒> 起播后多久退出画中画（须大于 PIP_DELAY），默认 8
///
/// 判据不在这里做断言：`tools/smoke/tauri-win.ps1` 起进程 → 等 → 截屏（PrintWindow /
/// CopyFromScreen）→ 读 tick.log 核 `[mpv] 已加载` / `[mpv] 首帧` / `[boot] 内嵌播放内核已就绪`。
#[cfg(windows)]
fn spawn_smoke_win(app: tauri::AppHandle) {
    let Some(url) = smoke_param("NEMO_SMOKE_PLAY") else { return };
    let delay: u64 = smoke_param("NEMO_SMOKE_PLAY_DELAY")
        .and_then(|v| v.parse().ok())
        .unwrap_or(6);
    let rect = smoke_param("NEMO_SMOKE_RECT");
    let switch = smoke_param("NEMO_SMOKE_SWITCH");
    let switch_delay: u64 = smoke_param("NEMO_SMOKE_SWITCH_DELAY")
        .and_then(|v| v.parse().ok())
        .unwrap_or(14);
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(delay));
        let player = {
            let st = app.state::<AppState>();
            let g = st.player.lock().unwrap();
            g.as_ref().map(Arc::clone)
        };
        let Some(p) = player else {
            bridge::append_line(&app, "[smoke] 内嵌播放器未就绪，跳过 NEMO_SMOKE_PLAY");
            return;
        };
        if let Some(r) = rect.as_deref() {
            let n: Vec<f64> = r.split(',').filter_map(|x| x.trim().parse().ok()).collect();
            if n.len() >= 6 {
                p.set_rect(n[0], n[1], n[2], n[3], n[4], n[5]);
                bridge::append_line(&app, &format!("[smoke] rect {}", r));
            }
        }
        bridge::append_line(&app, &format!("[smoke] play {url}"));
        p.play(&url);
        // 画中画冒烟（NEMO_SMOKE_PIP=1 一次进出；=2 连续两次，验证隐藏后还能再进）。
        // 为什么不点网页按钮：窗口不在前台时 WebView2 会把网页定时器压后十几秒，自动化等不起；
        // 这里走同一条原生 `pip_set` 路径（显示/隐藏 pip 窗口 + 换宿主跟随目标），断言日志与窗口变化。
        let pip_cycles: u64 = match smoke_param("NEMO_SMOKE_PIP").as_deref() {
            Some("1") => 1,
            Some("2") => 2,
            _ => 0,
        };
        if pip_cycles > 0 {
            let pip_delay: u64 = smoke_param("NEMO_SMOKE_PIP_DELAY")
                .and_then(|v| v.parse().ok())
                .unwrap_or(4);
            let pip_exit: u64 = smoke_param("NEMO_SMOKE_PIP_EXIT_DELAY")
                .and_then(|v| v.parse().ok())
                .unwrap_or(8);
            let a = app.clone();
            std::thread::spawn(move || {
                let t0 = std::time::Instant::now();
                let wait_until = |secs: u64| {
                    let target = t0 + std::time::Duration::from_secs(secs);
                    let now = std::time::Instant::now();
                    if target > now {
                        std::thread::sleep(target - now);
                    }
                };
                for cyc in 1..=pip_cycles {
                    let on_at = pip_delay + (cyc - 1) * (pip_exit + 1);
                    let off_at = pip_exit + (cyc - 1) * (pip_exit + 1);
                    wait_until(on_at);
                    bridge::append_line(&a, &format!("[smoke] pip on #{cyc}"));
                    bridge::smoke_pip(&a, true);
                    wait_until(off_at);
                    bridge::append_line(&a, &format!("[smoke] pip off #{cyc}"));
                    bridge::smoke_pip(&a, false);
                }
            });
        }
        if let Some(u2) = switch {
            let wait = switch_delay.saturating_sub(delay);
            std::thread::sleep(std::time::Duration::from_secs(wait));
            bridge::append_line(&app, &format!("[smoke] switch {u2}"));
            p.play(&u2);
        }
    });
}


/// 运行时 capability 的权限清单 —— 必须与 `capabilities/default.json` 的 `permissions` 完全一致
/// （单测 `runtime_capability_mirrors_default_json` 守 parity：JSON 改了这里没跟会红）。
const RUNTIME_CAP_PERMISSIONS: &[&str] = &[
    "allow-bridge",
    "allow-app-update-check",
    "allow-mpv-call",
    "allow-win-zoom-toggle",
    "allow-menu-popup",
    "core:default",
    "core:event:default",
    "core:window:default",
    "core:window:allow-start-dragging",
    "core:window:allow-minimize",
    "core:window:allow-maximize",
    "core:window:allow-unmaximize",
    "core:window:allow-toggle-maximize",
    "core:window:allow-close",
    "core:window:allow-is-maximized",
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
fn add_runtime_port_capability(app: &tauri::AppHandle, host: &str, port: u16) -> tauri::Result<()> {
    let mut cap = tauri::ipc::CapabilityBuilder::new("runtime-port").windows(["main", "pip", "watch"]);
    for url in runtime_remote_urls(host, port) {
        cap = cap.remote(url);
    }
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


/// 静态 capability（capabilities/default.json）已覆盖的 origin：固定端口 39107 的 127.0.0.1 / localhost / 127.0.0.2。
/// 其余组合（随机端口，或强制指定了别的回环地址）都要走运行时 capability。
fn static_capability_covers(host: &str, port: u16) -> bool {
    port == static_server::PREFERRED_PORT && matches!(host, "127.0.0.1" | "localhost" | "127.0.0.2")
}

/// 运行时 capability 要放行的 remote 模板：实际监听的 `http://<host>:<port>/*`，
/// 外加同一端口上的 127.0.0.1 / localhost 两种写法（网页里 39107 之外的绝对地址也只会落在本进程端口上）。
fn runtime_remote_urls(host: &str, port: u16) -> Vec<String> {
    let mut v = vec![format!("http://{host}:{port}/*")];
    for h in ["127.0.0.1", "localhost"] {
        let u = format!("http://{h}:{port}/*");
        if !v.contains(&u) {
            v.push(u);
        }
    }
    v
}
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
    // Windows 没有 /tmp：参数文件落在 %APPDATA%\top.wusi321.nemo\smoke.env
    // （tools/smoke/tauri-win.ps1 写完再起进程；GUI 子系统的进程拿不到父 shell 的环境）。
    #[cfg(windows)]
    let env_file = std::env::var_os("APPDATA")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("top.wusi321.nemo")
        .join("smoke.env");
    #[cfg(not(windows))]
    let env_file = std::path::PathBuf::from("/tmp/kt-smoke.env");
    let text = std::fs::read_to_string(env_file).ok()?;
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
#[cfg(any(target_os = "macos", windows))]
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
        let port = static_server::PREFERRED_PORT;
        let expected = vec![
            format!("http://127.0.0.1:{port}/*"),
            format!("http://localhost:{port}/*"),
            format!("http://127.0.0.2:{port}/*"),
        ];
        assert_eq!(got, expected, "default.json 的 remote.urls 必须恰好是固定端口 39107 的三种回环写法");
        // 运行时模板与固定清单同构：Windows 的回环地址还可能是 127.0.0.2，所以多一条它的写法
        assert_eq!(runtime_remote_urls("127.0.0.2", port), expected[2..].iter().cloned().chain(expected[..2].iter().cloned()).collect::<Vec<_>>());
        assert_eq!(runtime_remote_urls("127.0.0.1", port), vec![
            format!("http://127.0.0.1:{port}/*"),
            format!("http://localhost:{port}/*"),
        ]);
        assert_eq!(runtime_remote_urls("127.0.0.2", 50000), vec![
            "http://127.0.0.2:50000/*".to_string(),
            "http://127.0.0.1:50000/*".to_string(),
            "http://localhost:50000/*".to_string(),
        ]);
        // 静态清单覆盖范围：固定端口上的三种回环写法；随机端口一律走运行时 capability
        assert!(static_capability_covers("127.0.0.1", port));
        assert!(static_capability_covers("127.0.0.2", port));
        assert!(static_capability_covers("localhost", port));
        assert!(!static_capability_covers("127.0.0.2", 50000));
        assert!(!static_capability_covers("127.0.0.1", 50000));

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
