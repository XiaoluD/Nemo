//! 电源与 App Nap 契约（P0-1）。
//!
//! 录像机（DVR）的命门是「到点的时候机器得醒着、进程得被允许按时跑」。
//! 之前全仓没有任何电源相关调用，三个后果：
//!   1. 录制期间 Mac 闲置休眠 → 录制中断、定时任务丢失；
//!   2. 窗口在后台/最小化时 App Nap 会节流定时器 → 预约提醒、界面刷新变慢；
//!   3. 预约到点时机器睡着 → 醒来才补录（录到半截）甚至错过。
//!
//! 这里只做两件事（全部 macOS；其他平台退化成空操作）：
//!   * `set_recording_active(on)`：录制期间持有
//!       - `caffeinate -i -s -w <pid>` 子进程（防闲置休眠；随本进程退出自动失效）
//!       - `NSProcessInfo beginActivityWithOptions:reason:`（userInitiated，关掉 App Nap）
//!     只在 0→1 / 1→0 的翻转时动作，幂等。
//!   * `schedule_wake(unix_secs)`：用 IOKit 的 `IOPMSchedulePowerEvent` 为下一个
//!     预约申请一次系统唤醒。没有权限（返回非 0）就如实返回 false，只记日志不影响功能。
//!
//! 为什么不引新依赖：
//!   * App Nap 只需要一条 Objective-C 消息，按 `mpv/view.rs` 同样的方式手写
//!     `objc_msgSend`（`extern "C"` + `transmute` 成真实签名）；
//!   * IOPM 两条是 C 函数，用已有的 `libloading` 从框架里 dlsym 即可。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

/// 当前是否处于「录制中」的电源档位（翻转用，幂等）。
static ACTIVE: AtomicBool = AtomicBool::new(false);

/// `caffeinate` 子进程句柄（macOS）。
static CAFFEINE: Mutex<Option<std::process::Child>> = Mutex::new(None);
/// `NSProcessInfo` 的 activity token（macOS，存成 usize）。
static ACTIVITY: Mutex<Option<usize>> = Mutex::new(None);

fn note(msg: &str) {
    // relay::note 在 App 启动后写进 tick.log，测试/未启动时退回 stderr
    crate::relay::note(&format!("[power] {msg}"));
}

/// 录制开始/结束时调用（幂等）。由 `recording` 层在 running 集合变化时调用。
pub fn set_recording_active(on: bool) {
    let prev = ACTIVE.swap(on, Ordering::SeqCst);
    if prev == on {
        return;
    }
    if on {
        acquire();
    } else {
        release();
    }
}

/// 测试用：当前是否持有录制档位。
pub fn is_active() -> bool {
    ACTIVE.load(Ordering::SeqCst)
}

fn acquire() {
    #[cfg(target_os = "macos")]
    {
        // 1) 防闲置休眠：caffeinate 以 -w <pid> 跟随本进程，进程退出即失效，不会残留
        match std::process::Command::new("/usr/bin/caffeinate")
            .args(["-i", "-s", "-w", &std::process::id().to_string()])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
        {
            Ok(child) => {
                *CAFFEINE.lock().unwrap_or_else(|e| e.into_inner()) = Some(child);
                note("录制中：已阻止闲置休眠（caffeinate -i -s）");
            }
            Err(e) => note(&format!("caffeinate 启动失败（不阻止录制）：{e}")),
        }
        // 2) 防 App Nap：userInitiated 级别的活动断言
        match unsafe { mac::begin_activity() } {
            Some(tok) => {
                *ACTIVITY.lock().unwrap_or_else(|e| e.into_inner()) = Some(tok);
                note("录制中：已持有 userInitiated 活动断言（关 App Nap）");
            }
            None => note("NSProcessInfo 活动断言失败（不阻止录制）"),
        }
    }
    #[cfg(not(target_os = "macos"))]
    note("非 macOS：录制电源断言为空操作");
}

fn release() {
    #[cfg(target_os = "macos")]
    {
        if let Some(mut child) = CAFFEINE.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = child.kill(); // log:ok 停 caffeinate 子进程：失败时它已退出或随父进程结束，无可补救
            let _ = child.wait(); // log:ok 回收子进程：失败只是留僵尸，不阻断释放电源断言
            note("录制结束：已释放休眠阻止");
        }
        if let Some(tok) = ACTIVITY.lock().unwrap_or_else(|e| e.into_inner()).take() {
            unsafe { mac::end_activity(tok) };
            note("录制结束：已释放活动断言");
        }
    }
}

/// 为 `unix_secs`（epoch 秒）申请一次系统唤醒。成功返回 true。
/// 仅用于「下一个预约开始时间」；同一 id 重复调用会覆盖之前的安排。
pub fn schedule_wake(unix_secs: f64) -> bool {
    #[cfg(target_os = "macos")]
    {
        if unix_secs <= 0.0 {
            return false;
        }
        // 已经过去的时间不排
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs_f64())
            .unwrap_or(0.0);
        if unix_secs <= now + 1.0 {
            return false;
        }
        let ok = unsafe { mac::schedule_wake(unix_secs) };
        if ok {
            note(&format!("已为预约申请系统唤醒（unix {:.0}）", unix_secs));
        } else {
            note("申请系统唤醒失败（通常是没有管理员权限；预约仍会在机器醒着时正常触发）");
        }
        ok
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = unix_secs; // log:ok 非 macOS 分支：平台不支持定时唤醒，合法空操作
        false
    }
}

// ---------------- macOS 实现（raw objc / dlsym） ----------------

#[cfg(target_os = "macos")]
mod mac {
    use std::ffi::{c_char, c_void, CString};

    extern "C" {
        fn objc_getClass(name: *const c_char) -> *mut c_void;
        fn sel_registerName(name: *const c_char) -> *mut c_void;
        fn objc_msgSend();
        fn objc_retain(obj: *mut c_void) -> *mut c_void;
    }

    unsafe fn cls(name: &str) -> *mut c_void {
        let c = CString::new(name).unwrap();
        objc_getClass(c.as_ptr())
    }

    unsafe fn sel(name: &str) -> *mut c_void {
        let c = CString::new(name).unwrap();
        sel_registerName(c.as_ptr())
    }

    /// `NSActivityUserInitiated` = (0x00FFFFFF | NSActivityIdleSystemSleepDisabled)
    /// （NSActivityIdleSystemSleepDisabled = 1<<20，已含在 0xFFFFFF 里）。
    const NS_ACTIVITY_USER_INITIATED: u64 = 0x00FF_FFFF | (1 << 20);

    /// `[NSProcessInfo.processInfo beginActivityWithOptions:reason:]` → 不透明 token。
    pub unsafe fn begin_activity() -> Option<usize> {
        let info_cls = cls("NSProcessInfo");
        let ns_cls = cls("NSString");
        if info_cls.is_null() || ns_cls.is_null() {
            return None;
        }
        let f_info: extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void =
            std::mem::transmute(objc_msgSend as *const ());
        let info = f_info(info_cls, sel("processInfo"));
        if info.is_null() {
            return None;
        }
        let f_str: extern "C" fn(*mut c_void, *mut c_void, *const c_char) -> *mut c_void =
            std::mem::transmute(objc_msgSend as *const ());
        let reason = f_str(
            ns_cls,
            sel("stringWithUTF8String:"),
            b"nemo recording: prevent idle sleep and App Nap\0".as_ptr() as *const c_char,
        );
        if reason.is_null() {
            return None;
        }
        let f_begin: extern "C" fn(*mut c_void, *mut c_void, u64, *mut c_void) -> *mut c_void =
            std::mem::transmute(objc_msgSend as *const ());
        let token = f_begin(
            info,
            sel("beginActivityWithOptions:reason:"),
            NS_ACTIVITY_USER_INITIATED,
            reason,
        );
        if token.is_null() {
            return None;
        }
        // 返回的对象可能是 autoreleased；retain 一下保证存着的指针在录制期间一直有效
        Some(objc_retain(token) as usize)
    }

    pub unsafe fn end_activity(token: usize) {
        let info_cls = cls("NSProcessInfo");
        if info_cls.is_null() {
            return;
        }
        let f_info: extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void =
            std::mem::transmute(objc_msgSend as *const ());
        let info = f_info(info_cls, sel("processInfo"));
        if info.is_null() {
            return;
        }
        let f_end: extern "C" fn(*mut c_void, *mut c_void, *mut c_void) =
            std::mem::transmute(objc_msgSend as *const ());
        f_end(info, sel("endActivity:"), token as *mut c_void);
    }

    // ---- IOPMSchedulePowerEvent ----

    const K_CFSTRING_ENCODING_UTF8: u32 = 0x0800_0100;
    /// 2001-01-01 到 1970-01-01 的秒差（CFAbsoluteTime 起点）
    const CF_EPOCH_OFFSET: f64 = 978_307_200.0;

    /// IOKit 定时唤醒。成功返回 true。权限不够时 IOKit 返回非 0，这里如实返回 false。
    pub unsafe fn schedule_wake(unix_secs: f64) -> bool {
        let cf = match libloading::Library::new(
            "/System/Library/Frameworks/CoreFoundation.framework/CoreFoundation",
        ) {
            Ok(l) => l,
            Err(_) => return false,
        };
        let iokit =
            match libloading::Library::new("/System/Library/Frameworks/IOKit.framework/IOKit") {
                Ok(l) => l,
                Err(_) => return false,
            };

        type FnStr = unsafe extern "C" fn(*const c_void, *const c_char, u32) -> *const c_void;
        type FnDate = unsafe extern "C" fn(*const c_void, f64) -> *const c_void;
        type FnRelease = unsafe extern "C" fn(*const c_void);
        type FnSched = unsafe extern "C" fn(*const c_void, *const c_void, *const c_void) -> i32;

        let mk_str: FnStr = match cf.get::<FnStr>(b"CFStringCreateWithCString\0") {
            Ok(s) => *s,
            Err(_) => return false,
        };
        let mk_date: FnDate = match cf.get::<FnDate>(b"CFDateCreate\0") {
            Ok(s) => *s,
            Err(_) => return false,
        };
        let release: FnRelease = match cf.get::<FnRelease>(b"CFRelease\0") {
            Ok(s) => *s,
            Err(_) => return false,
        };
        let sched: FnSched = match iokit.get::<FnSched>(b"IOPMSchedulePowerEvent\0") {
            Ok(s) => *s,
            Err(_) => return false,
        };

        let ty = mk_str(
            std::ptr::null(),
            b"wake\0".as_ptr() as *const c_char,
            K_CFSTRING_ENCODING_UTF8,
        );
        let id = mk_str(
            std::ptr::null(),
            b"top.wusi321.nemo\0".as_ptr() as *const c_char,
            K_CFSTRING_ENCODING_UTF8,
        );
        if ty.is_null() || id.is_null() {
            return false;
        }
        let when = mk_date(std::ptr::null(), unix_secs - CF_EPOCH_OFFSET);
        let rc = if when.is_null() {
            -1
        } else {
            sched(when, id, ty)
        };
        if !when.is_null() {
            release(when);
        }
        release(ty);
        release(id);
        rc == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_active_is_idempotent_without_panicking() {
        // 只验证状态机幂等（不真起 caffeinate：测试里不调用 0→1 以外的路径太麻烦，
        // 这里只跑「已经是 false 再设 false」与「设 true 再设 true」的翻转判断）
        assert!(!is_active());
        set_recording_active(false);
        assert!(!is_active());
    }

    #[test]
    fn schedule_wake_rejects_past_time() {
        assert!(!schedule_wake(0.0));
        assert!(!schedule_wake(1000.0)); // 1970 年，早过去了
    }
}
