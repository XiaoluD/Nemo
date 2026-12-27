//! 双击顶栏「最大化 / 还原」的原生动画（2026-12-15）。
//!
//! ## 为什么不用 `NSWindow.zoom:`（tao 的 `internal_toggle_maximize` 走的就是它）
//!
//! 实测（CGWindowListCopyWindowInfo 8ms 轮询 + 60fps 录屏 + `tick.log` 对时）：
//! macOS 的 `-[NSWindow zoom:]` 会把窗口 frame 交给系统做一段约 280ms 的动画
//! （本机 1710×997 ↔ 1440×900 实测 18 步、约 270ms，两端慢中间快）。
//! 动画**期间 windowDidResize / Tauri 的 Resized 一条都不发**，直到动画最后一帧
//! 才补一条最终尺寸（`tick.log` 里整段只有一次 `[resize]`，时间戳 ≈ 动画终点）。
//! 于是：网页层（WKWebView）跟着窗口动画逐帧重排，看起来一切正常；而视频视图
//! 的 autoresizingMask 是关掉的、几何全靠 Resized 驱动 —— 整段动画停在旧位置
//! 不动，动画结束那一下才「啪」地跳到终点。用户看到的就是：
//! **界面动作正常，视频先往左下走、然后才放大，两者不同步**。
//!
//! ## 怎么修：自己按帧改窗口 frame
//!
//! JS 侧拦掉 native 的双击最大化（见 `web/js/00-tauri-bridge.js` 的 `ktZoomTap`），
//! 改调本模块的 `win_zoom_toggle`：在 `ANIM_MS` 内以 60fps 用逐帧
//! `setFrame:display:` 把窗口从当前 frame 走到目标 frame（最大化 = 屏幕
//! `visibleFrame`；还原 = 最大化前记下的标准 frame），缓动用 smoothstep。
//!
//! 每一步都是一次真实的、幅度很小（≲20pt）的窗口 resize —— 和用户用鼠标拖边框
//! 走的是**同一条链路**：`Resized` 每条都发 → `web_stretch` 的「呈现同步」把
//! 网页层拉伸补偿、原生视频按同一份已提交坐标系落地 → 网页 / 视频逐帧一起走完。
//! 鼠标拖边框已经验收过「同步、丝滑」，这里只是把驱动源从鼠标换成定时器。
//!
//! ## 状态与边界
//!
//!   · 不走 tao 的 `set_maximized`（内部就是 `zoom:`，会把系统动画带回来），所以
//!     tao 的 `is_maximized` 标志不会翻 —— 本仓没有别处依赖它（2026-12-15 全仓
//!     grep 过）。「现在是不是最大化」当场用 frame 与 `visibleFrame` 比较
//!     （±1.5pt）：就算用户之前点过系统绿灯（系统 zoom 把窗口放到 visibleFrame），
//!     双击照样按「还原」处理。
//!   · 标准 frame 存 `prefs`（`zoomStdFrame`），重启后也还原得回去；没有记录时
//!     退回默认 1440×900 居中（与首次启动的窗口尺寸一致）。
//!   · 动画进行中重复触发直接忽略（`ANIMATING`）；系统绿灯 / 全屏 / 拖边框不经过
//!     这里，互不干扰。
//!   · 全屏（`NSWindow.styleMask` 含 fullscreen）时不接：那套是 AppKit 的转场，
//!     双击顶栏在全屏下本来也命中不到经典顶栏。

#[cfg(target_os = "macos")]
use std::ffi::c_void;
use std::sync::atomic::AtomicBool;
#[cfg(target_os = "macos")]
use std::sync::atomic::Ordering;
#[cfg(target_os = "macos")]
use std::time::{Duration, Instant};

use tauri::AppHandle;

/// 动画总时长（ms）：接近系统 zoom 的 ~270ms，略留一点余量。
const ANIM_MS: f64 = 300.0;
/// 逐帧步长（ms）：60fps。与鼠标拖边框的 Resized 节奏一致。
const STEP_MS: f64 = 16.0;
/// 标准 frame（最大化前那一版）在 prefs 里的键。
const STD_KEY: &str = "zoomStdFrame";

/// 正在播放缩放动画；期间的重复触发直接丢弃（连点不会叠出两个动画线程）。
static ANIMATING: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, Debug)]
struct Rect {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

impl Rect {
    fn lerp(a: Rect, b: Rect, t: f64) -> Rect {
        Rect {
            x: a.x + (b.x - a.x) * t,
            y: a.y + (b.y - a.y) * t,
            w: a.w + (b.w - a.w) * t,
            h: a.h + (b.h - a.h) * t,
        }
    }
    fn near(a: Rect, b: Rect, eps: f64) -> bool {
        (a.x - b.x).abs() <= eps
            && (a.y - b.y).abs() <= eps
            && (a.w - b.w).abs() <= eps
            && (a.h - b.h).abs() <= eps
    }
    /// 夹回可见区（还原目标可能来自另一块屏/已拔掉的屏，避免还原到屏幕外）。
    fn clamp_into(self, vf: Rect) -> Rect {
        let w = self.w.min(vf.w);
        let h = self.h.min(vf.h);
        let x = self.x.min(vf.x + vf.w - w).max(vf.x);
        let y = self.y.min(vf.y + vf.h - h).max(vf.y);
        Rect { x, y, w, h }
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use super::*;
    use crate::mpv::view::sys::{class, msg_0, msg_rect_bool, msg_rect_get};
    use crate::mpv::view::CGRect;

    pub fn frame_of(ns: *mut c_void) -> Rect {
        let f = unsafe { msg_rect_get(ns, "frame") };
        Rect { x: f.origin.x, y: f.origin.y, w: f.size.width, h: f.size.height }
    }

    /// 窗口所在屏的可见区（扣掉菜单栏 / Dock）。窗口 `-screen` 为空时退主屏。
    pub fn visible_frame(ns: *mut c_void) -> Option<Rect> {
        unsafe {
            let mut scr = msg_0(ns, "screen");
            if scr.is_null() {
                scr = msg_0(class("NSScreen"), "mainScreen");
            }
            if scr.is_null() {
                return None;
            }
            let v = msg_rect_get(scr, "visibleFrame");
            if v.size.width <= 0.0 || v.size.height <= 0.0 {
                return None;
            }
            Some(Rect { x: v.origin.x, y: v.origin.y, w: v.size.width, h: v.size.height })
        }
    }

    pub fn set_frame(ns: *mut c_void, r: Rect) {
        unsafe {
            msg_rect_bool(ns, "setFrame:display:", CGRect::new(r.x, r.y, r.w, r.h), true);
        }
    }

    /// 系统全屏（NSWindowStyleMaskFullScreen）时不该再手动改 frame。
    pub fn in_fullscreen(ns: *mut c_void) -> bool {
        unsafe {
            // styleMask 是 NSUInteger 位掩码：1<<14 = NSWindowStyleMaskFullScreen
            let f: extern "C" fn(*mut c_void, *mut c_void) -> usize =
                std::mem::transmute(crate::mpv::view::sys::objc_msgSend as *const ());
            let mask = f(ns, crate::mpv::view::sys::sel("styleMask"));
            mask & (1usize << 14) != 0
        }
    }
}

fn read_std(app: &AppHandle) -> Option<Rect> {
    let v = crate::prefs::get(app, STD_KEY)?;
    Some(Rect {
        x: v.get("x")?.as_f64()?,
        y: v.get("y")?.as_f64()?,
        w: v.get("w")?.as_f64()?,
        h: v.get("h")?.as_f64()?,
    })
}

fn write_std(app: &AppHandle, r: Rect) {
    crate::prefs::set(
        app,
        STD_KEY,
        serde_json::json!({ "x": r.x, "y": r.y, "w": r.w, "h": r.h }),
    );
}

/// 默认标准 frame：1440×900 居中（与首次启动的窗口一致），放不下就缩到可见区。
fn default_std(vf: Rect) -> Rect {
    let w = 1440.0_f64.min(vf.w);
    let h = 900.0_f64.min(vf.h);
    Rect { x: vf.x + (vf.w - w) / 2.0, y: vf.y + (vf.h - h) / 2.0, w, h }
}

#[cfg(target_os = "macos")]
fn start(app: &AppHandle) {
    use imp::*;
    use tauri::Manager;

    if ANIMATING.swap(true, Ordering::SeqCst) {
        return;
    }
    let Some(win) = app.get_webview_window("main") else {
        ANIMATING.store(false, Ordering::SeqCst);
        return;
    };
    let Ok(ns) = win.ns_window() else {
        ANIMATING.store(false, Ordering::SeqCst);
        return;
    };
    let ns = ns as *mut c_void;
    if in_fullscreen(ns) {
        ANIMATING.store(false, Ordering::SeqCst);
        return;
    }
    let cur = frame_of(ns);
    let Some(vf) = visible_frame(ns) else {
        ANIMATING.store(false, Ordering::SeqCst);
        return;
    };
    // 当前已经铺满可见区 = 最大化态 → 这次是「还原」，否则是「最大化」。
    let zoomed = Rect::near(cur, vf, 1.5);
    let target = if zoomed {
        read_std(app).unwrap_or_else(|| default_std(vf)).clamp_into(vf)
    } else {
        write_std(app, cur);
        vf
    };
    if Rect::near(cur, target, 0.5) {
        ANIMATING.store(false, Ordering::SeqCst);
        return;
    }
    crate::bridge::append_line(
        app,
        &format!(
            "[zoom] 逐帧动画 {} → {}（{:.0}×{:.0}@({:.0},{:.0}) → {:.0}×{:.0}@({:.0},{:.0})，{}ms）",
            if zoomed { "还原" } else { "最大化" },
            if zoomed { "标准 frame" } else { "屏幕可见区" },
            cur.w, cur.h, cur.x, cur.y,
            target.w, target.h, target.x, target.y,
            ANIM_MS as u64,
        ),
    );

    // 帧数向上取整到 16ms 的整数倍：300 / 16 = 18.75 → 19 步（304ms）。
    // 最后一步不走插值、直接吃 target（见循环里的 `if last`），避免浮点/取整留 0.1pt 尾巴。
    let app2 = app.clone();
    let ns_addr = ns as usize;
    let steps = (ANIM_MS / STEP_MS).round().max(1.0) as usize;
    std::thread::spawn(move || {
        let t0 = Instant::now();
        for i in 1..=steps {
            // 绝对时刻表（i * STEP_MS 而非 sleep(STEP_MS) 累加）：不让每次
            // run_on_main_thread 的调度抖动滚雪球，整段节奏才稳在 60fps。
            let due = Duration::from_millis((i as f64 * STEP_MS) as u64);
            let now = t0.elapsed();
            if due > now {
                std::thread::sleep(due - now);
            }
            // smoothstep：两端慢、中间快 —— 与实测系统 zoom 曲线同一族（ease-in-out）。
            // 曲线取「位置比例」，宽高与原点同一条 e 走（线性插值），所以缩放过程中
            // 窗口中心也是平滑移动的，不会出现先改尺寸再挪位置的两段感。
            let t = ((i as f64 * STEP_MS) / ANIM_MS).clamp(0.0, 1.0);
            let e = t * t * (3.0 - 2.0 * t);
            let r = Rect::lerp(cur, target, e);
            let last = i == steps;
            // 改 frame 必须在主线程（AppKit）；后台线程只负责按节拍投递。
            // 每步投递都是一次独立的小 resize → main.rs 的 Resized → 呈现同步。
            let a = app2.clone();
            let dispatched = a.run_on_main_thread(move || {
                set_frame(ns_addr as *mut c_void, if last { target } else { r });
                if last {
                    // 动画收摊才放锁：期间再双击会被 start() 开头的 swap 忽略
                    ANIMATING.store(false, Ordering::SeqCst);
                }
            });
            // 最后一步投递失败（窗口已在销毁等）：别把 ANIMATING 永远锁死
            if last && dispatched.is_err() {
                ANIMATING.store(false, Ordering::SeqCst);
            }
        }
    });
}

/// 双击顶栏触发的「最大化 / 还原」——带逐帧动画（见模块头注释）。
///
/// 由 `web/js/00-tauri-bridge.js` 在双击拖动区时调用；替代 Tauri 内置的
/// `plugin:window|internal_toggle_maximize`（那条走 `NSWindow.zoom:`，系统动画
/// 期间不发 Resized，视频跟不上）。
#[tauri::command]
pub fn win_zoom_toggle(app: AppHandle, window: tauri::WebviewWindow) -> Result<(), String> {
    // P0-4：只接受本进程本地页面（main / pip 同源）的调用
    crate::bridge::verify_caller_window(&window)?;
    crate::bridge::append_line(&app, "[zoom] win_zoom_toggle 调用到达");
    #[cfg(target_os = "macos")]
    {
        let a = app.clone();
        app.run_on_main_thread(move || start(&a)).map_err(|e| {
            let msg = format!("投递主线程失败: {e}");
            crate::bridge::report_err(&app, "win-zoom", msg)
        })
    }
    #[cfg(not(target_os = "macos"))]
    {
        Err(crate::bridge::report_err(
            &app,
            "win-zoom",
            "逐帧缩放动画仅 macOS 内嵌版支持".into(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(x: f64, y: f64, w: f64, h: f64) -> Rect {
        Rect { x, y, w, h }
    }

    #[test]
    fn lerp_endpoints_and_midpoint() {
        let a = r(0.0, 76.0, 1710.0, 997.0);
        let b = r(135.0, 148.0, 1440.0, 900.0);
        assert!(Rect::near(Rect::lerp(a, b, 0.0), a, 1e-9));
        assert!(Rect::near(Rect::lerp(a, b, 1.0), b, 1e-9));
        let m = Rect::lerp(a, b, 0.5);
        assert!((m.x - 67.5).abs() < 1e-9 && (m.w - 1575.0).abs() < 1e-9);
    }

    #[test]
    fn near_uses_eps_on_every_edge() {
        let a = r(0.0, 76.0, 1710.0, 997.0);
        assert!(Rect::near(a, r(1.0, 75.0, 1709.0, 996.0), 1.5));
        assert!(!Rect::near(a, r(2.0, 76.0, 1710.0, 997.0), 1.5));
        assert!(!Rect::near(a, r(0.0, 76.0, 1710.0, 998.6), 1.5));
    }

    #[test]
    fn clamp_into_keeps_restored_window_on_screen() {
        // 副屏（负坐标）上记的标准 frame，回到主屏后要夹进主屏可见区
        let vf = r(0.0, 76.0, 1710.0, 997.0);
        let c = r(-2000.0, 148.0, 1440.0, 900.0).clamp_into(vf);
        assert!(Rect::near(c, r(0.0, 148.0, 1440.0, 900.0), 1e-9));
        // 比可见区还大：先缩到可见区尺寸再贴左上
        let big = r(100.0, 100.0, 3000.0, 2000.0).clamp_into(vf);
        assert!(Rect::near(big, vf, 1e-9));
        // 已经在里面：不动
        let inside = r(135.0, 148.0, 1440.0, 900.0);
        assert!(Rect::near(inside.clamp_into(vf), inside, 1e-9));
    }

    #[test]
    fn default_std_is_centered_1440x900_and_shrinks_on_small_screen() {
        let vf = r(0.0, 76.0, 1710.0, 997.0);
        let d = default_std(vf);
        assert!(Rect::near(d, r(135.0, 124.5, 1440.0, 900.0), 1e-9));
        let small = r(0.0, 0.0, 1280.0, 720.0);
        let s = default_std(small);
        assert!(Rect::near(s, small, 1e-9));
    }
}
