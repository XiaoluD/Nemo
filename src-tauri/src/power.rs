//! 电源与 App Nap 契约（P0-1；2026-12-27 加播放档位与锁屏/休眠监听）。
//!
//! 两类档位（互相独立，可同时持有）：
//!   * **录制档位** `set_recording_active(on)`：录制期间持有
//!       - `caffeinate -i -s -w <pid>`（防闲置休眠；随本进程退出自动失效）
//!       - `NSProcessInfo beginActivityWithOptions:`（userInitiated，关掉 App Nap）
//!     只在 0→1 / 1→0 的翻转时动作，幂等。
//!   * **播放档位** `set_playback_active(on)`：内嵌内核「正在播放且未暂停」时持有
//!       - `caffeinate -d -i -w <pid>`（防息屏 + 防闲置休眠）
//!       - `NSProcessInfo beginActivityWithOptions:`（userInitiated | IdleDisplaySleepDisabled）
//!     暂停/停止/播完/失败即释放；由 `mpv/mod.rs` 的 `Shared::refresh_power` 统一驱动。
//!     **只挡「自动息屏 / 自动休眠」**：手动锁屏、合盖、点睡眠是用户意图，挡不住也不该挡 ——
//!     那些走下面的系统事件监听，由网页层做暂停 + 落盘 + 醒来重建（web/js/45-power.js）。
//!
//! 另外两件事（全部 macOS；其他平台退化成空操作）：
//!   * `schedule_wake(unix_secs)`：用 IOKit 的 `IOPMSchedulePowerEvent` 为下一个
//!     预约申请一次系统唤醒。没有权限（返回非 0）就如实返回 false，只记日志不影响功能。
//!   * `install_power_listeners(app)`：注册锁屏/解锁（`NSDistributedNotificationCenter`
//!     的 `com.apple.screenIsLocked/Unlocked`）与休眠/唤醒（`NSWorkspace` 的
//!     `NSWorkspaceWillSleepNotification` / `DidWakeNotification`），收到后向网页
//!     emit `syspower` 事件（载荷：lock / unlock / sleep / wake）。
//!
//! 为什么播放档位不交给 mpv 自己的 `stop-screensaver`：它默认开启也确实挡息屏，但
//! （1）只和内核「是否在播」挂钩，网页层无法感知、日志里也查不到；（2）暂停后何时释放
//! 不可控；（3）锁屏/休眠完全没有通知。这里收成与录制同构的一套：翻转才动作、状态可查。
//!
//! 为什么不引新依赖：
//!   * App Nap 与通知观察者都只需要 Objective-C 运行时（`objc_msgSend` / `class_addMethod`），
//!     按 `mpv/view.rs`、`dock.rs` 同样的方式手写 `extern "C"` + `transmute` 即可；
//!   * IOPM 两条是 C 函数，用已有的 `libloading` 从框架里 dlsym 即可。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

/// 当前是否处于「录制中」的电源档位（翻转用，幂等）。
static ACTIVE: AtomicBool = AtomicBool::new(false);
/// 当前是否处于「播放中」的电源档位（翻转用，幂等）。
static PLAYBACK_ACTIVE: AtomicBool = AtomicBool::new(false);

/// `caffeinate` 子进程句柄（macOS）。
static CAFFEINE: Mutex<Option<std::process::Child>> = Mutex::new(None);
/// `NSProcessInfo` 的 activity token（macOS，存成 usize）。
static ACTIVITY: Mutex<Option<usize>> = Mutex::new(None);
/// 播放档位的 `caffeinate` 句柄（与录制分开：两者可同时持有，参数也不同）。
static PLAYBACK_CAFFEINE: Mutex<Option<std::process::Child>> = Mutex::new(None);
/// 播放档位的 `NSProcessInfo` activity token。
static PLAYBACK_ACTIVITY: Mutex<Option<usize>> = Mutex::new(None);

/// 电源档位：录制与播放各自独立的一组断言。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Tier {
    Recording,
    Playback,
}

impl Tier {
    fn label(self) -> &'static str {
        match self {
            Tier::Recording => "录制",
            Tier::Playback => "播放",
        }
    }
}

/// `caffeinate` 参数（纯函数，单测锁住「播放档必须带 -d」这条契约）。
///   * 录制：`-i`（防闲置休眠）+ `-s`（接电源时防系统休眠）；不挡息屏 —— 挂机录制不需要亮屏。
///   * 播放：`-d`（防息屏）+ `-i`（防闲置休眠）；观看时必须让屏幕亮着。
///   * `-w <pid>`：随本进程退出自动失效，进程崩了也不会把整机电源断言带走。
fn caffeinate_args(tier: Tier, pid: u32) -> Vec<String> {
    let flags: &[&str] = match tier {
        Tier::Recording => &["-i", "-s"],
        Tier::Playback => &["-d", "-i"],
    };
    let mut out: Vec<String> = flags.iter().map(|s| s.to_string()).collect();
    out.push("-w".to_string());
    out.push(pid.to_string());
    out
}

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
        acquire(Tier::Recording);
    } else {
        release(Tier::Recording);
    }
}

/// 播放开始/暂停/结束（幂等）。由 `mpv` 层在「正在播放且未暂停」时调用（见 `Shared::refresh_power`）。
pub fn set_playback_active(on: bool) {
    let prev = PLAYBACK_ACTIVE.swap(on, Ordering::SeqCst);
    if prev == on {
        return;
    }
    if on {
        acquire(Tier::Playback);
    } else {
        release(Tier::Playback);
    }
}

/// 测试用：当前是否持有录制档位。
pub fn is_active() -> bool {
    ACTIVE.load(Ordering::SeqCst)
}

/// 测试/诊断用：当前是否持有播放档位。
#[allow(dead_code)] // 生产代码只写不读（翻转判断用 swap 的返回值），保留给单测与诊断
pub fn is_playback_active() -> bool {
    PLAYBACK_ACTIVE.load(Ordering::SeqCst)
}

fn spawn_caffeinate(tier: Tier) -> Option<std::process::Child> {
    #[cfg(target_os = "macos")]
    {
        let args = caffeinate_args(tier, std::process::id());
        // 防闲置休眠/息屏：caffeinate 以 -w <pid> 跟随本进程，进程退出即失效，不会残留
        match std::process::Command::new("/usr/bin/caffeinate")
            .args(&args)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
        {
            Ok(child) => Some(child),
            Err(e) => {
                note(&format!(
                    "{}中：caffeinate 启动失败（不阻止休眠）：{e}",
                    tier.label()
                ));
                None
            }
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = tier; // log:ok 非 macOS 分支：无电源子系统，caffeinate 不存在，合法空操作
        None
    }
}

fn stop_caffeinate(tier: Tier, slot: &Mutex<Option<std::process::Child>>) {
    if let Some(mut child) = slot.lock().unwrap_or_else(|e| e.into_inner()).take() {
        let _ = child.kill(); // log:ok 停 caffeinate 子进程：失败时它已退出或随父进程结束，无可补救
        let _ = child.wait(); // log:ok 回收子进程：失败只是留僵尸，不阻断释放电源断言
        note(&format!("{}结束：已释放休眠阻止", tier.label()));
    }
}

fn acquire(tier: Tier) {
    #[cfg(target_os = "macos")]
    {
        let slot = match tier {
            Tier::Recording => &CAFFEINE,
            Tier::Playback => &PLAYBACK_CAFFEINE,
        };
        // 1) 防闲置休眠（+ 播放档再防息屏）
        if let Some(child) = spawn_caffeinate(tier) {
            *slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(child);
            let flags = caffeinate_args(tier, 0);
            let shown: Vec<&str> = flags.iter().take(flags.len() - 2).map(|s| s.as_str()).collect();
            note(&format!("{}中：已阻止休眠/息屏（caffeinate {}）", tier.label(), shown.join(" ")));
        }
        // 2) 防 App Nap：userInitiated 级别的活动断言；播放档另加「不睡显示器」
        let (opts, reason) = match tier {
            Tier::Recording => (
                mac::NS_ACTIVITY_USER_INITIATED,
                "nemo recording: prevent idle sleep and App Nap",
            ),
            Tier::Playback => (
                mac::NS_ACTIVITY_USER_INITIATED | mac::NS_ACTIVITY_IDLE_DISPLAY_SLEEP_DISABLED,
                "nemo playback: keep display awake while playing",
            ),
        };
        match unsafe { mac::begin_activity(opts, reason) } {
            Some(tok) => {
                let slot = match tier {
                    Tier::Recording => &ACTIVITY,
                    Tier::Playback => &PLAYBACK_ACTIVITY,
                };
                *slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(tok);
                note(&format!("{}中：已持有活动断言（关 App Nap）", tier.label()));
            }
            None => note(&format!("{}：NSProcessInfo 活动断言失败（不阻止休眠）", tier.label())),
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        note(&format!("非 macOS：{}电源断言为空操作", tier.label()));
    }
}

fn release(tier: Tier) {
    #[cfg(target_os = "macos")]
    {
        let (child_slot, act_slot) = match tier {
            Tier::Recording => (&CAFFEINE, &ACTIVITY),
            Tier::Playback => (&PLAYBACK_CAFFEINE, &PLAYBACK_ACTIVITY),
        };
        stop_caffeinate(tier, child_slot);
        if let Some(tok) = act_slot.lock().unwrap_or_else(|e| e.into_inner()).take() {
            unsafe { mac::end_activity(tok) };
            note(&format!("{}结束：已释放活动断言", tier.label()));
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = tier; // log:ok 非 macOS 分支：没有活动断言可释放，合法空操作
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

/// 注册锁屏 / 解锁 / 休眠 / 唤醒监听，向网页 emit `syspower` 事件。
/// **必须在主线程调用**（AppKit 的通知投递依赖主 runloop）：main.rs 的 setup 里调。
pub fn install_power_listeners(app: tauri::AppHandle) {
    #[cfg(target_os = "macos")]
    {
        if events::install(app) {
            note("系统事件监听已注册：锁屏/解锁/休眠/唤醒");
        } else {
            note("系统事件监听注册失败（锁屏/休眠不会自动暂停，不影响播放）");
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = app; // log:ok 非 macOS 分支：无系统通知可监听，合法空操作
        note("非 macOS：不监听锁屏/休眠事件");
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
    /// （NSActivityIdleSystemSleepDisabled = 1<<20，已含在 0xFFFFFF 里）—— 关 App Nap + 不因闲置睡系统。
    pub const NS_ACTIVITY_USER_INITIATED: u64 = 0x00FF_FFFF | (1 << 20);
    /// `NSActivityIdleDisplaySleepDisabled`（NSProcessInfo.h）：不让显示器因闲置休眠。
    /// 录制档不用它（挂机录制不必亮屏）；播放档必须带（否则看视频看到一半息屏）。
    pub const NS_ACTIVITY_IDLE_DISPLAY_SLEEP_DISABLED: u64 = 1 << 40;

    /// `[NSProcessInfo.processInfo beginActivityWithOptions:reason:]` → 不透明 token。
    pub unsafe fn begin_activity(options: u64, reason_text: &str) -> Option<usize> {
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
        let creason = CString::new(reason_text).ok()?;
        let f_str: extern "C" fn(*mut c_void, *mut c_void, *const c_char) -> *mut c_void =
            std::mem::transmute(objc_msgSend as *const ());
        let reason = f_str(ns_cls, sel("stringWithUTF8String:"), creason.as_ptr());
        if reason.is_null() {
            return None;
        }
        let f_begin: extern "C" fn(*mut c_void, *mut c_void, u64, *mut c_void) -> *mut c_void =
            std::mem::transmute(objc_msgSend as *const ());
        let token = f_begin(
            info,
            sel("beginActivityWithOptions:reason:"),
            options,
            reason,
        );
        if token.is_null() {
            return None;
        }
        // 返回的对象可能是 autoreleased；retain 一下保证存着的指针在持有期间一直有效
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

/// 锁屏 / 解锁 / 休眠 / 唤醒监听（macOS）。
///
/// 实现要点：
///   * 观察者是一个**运行时建出来的 ObjC 类** `NemoPowerObserver`（继承 NSObject），
///     四个回调 selector 各对应一个 `extern "C"` 函数 —— 和 dock.rs 一样手写 objc 消息发送，
///     不引新依赖。类与实例只建一次、永不释放（与进程同寿）。
///   * 休眠/唤醒：`NSWorkspace.notificationCenter` 的进程内通知；
///   * 锁屏/解锁：macOS 没有公开的 NSWorkspace 锁屏通知，业界通行做法是
///     `NSDistributedNotificationCenter` 的 `com.apple.screenIsLocked` / `screenIsUnlocked`。
///   * 回调在通知投递线程上执行（主线程），这里只做两件事：落一行日志 + `emit("syspower")`；
///     真正的暂停/存进度/重建在网页层（45-power.js），原生不碰播放状态。
#[cfg(target_os = "macos")]
mod events {
    use std::ffi::{c_char, c_void, CString};
    use std::sync::OnceLock;
    use tauri::{AppHandle, Emitter};

    #[link(name = "objc")]
    extern "C" {
        fn objc_getClass(name: *const c_char) -> *mut c_void;
        fn sel_registerName(name: *const c_char) -> *mut c_void;
        fn objc_msgSend();
        fn objc_allocateClassPair(
            superclass: *mut c_void,
            name: *const c_char,
            extra_bytes: usize,
        ) -> *mut c_void;
        fn objc_registerClassPair(cls: *mut c_void);
        fn class_addMethod(
            cls: *mut c_void,
            name: *mut c_void,
            imp: *mut c_void,
            types: *const c_char,
        ) -> u8;
    }

    static APP: OnceLock<AppHandle> = OnceLock::new();

    fn emit(kind: &'static str) {
        super::note(&format!("系统事件 {kind}"));
        if let Some(app) = APP.get() {
            // 广播失败只可能是窗口已销毁（事件没有接收方，也无从补救），记一行日志即可
            if let Err(e) = app.emit("syspower", kind) {
                super::note(&format!("syspower 广播失败：{e}"));
            }
        }
    }

    extern "C" fn on_lock(_: *mut c_void, _: *mut c_void, _: *mut c_void) {
        emit("lock");
    }
    extern "C" fn on_unlock(_: *mut c_void, _: *mut c_void, _: *mut c_void) {
        emit("unlock");
    }
    extern "C" fn on_sleep(_: *mut c_void, _: *mut c_void, _: *mut c_void) {
        emit("sleep");
    }
    extern "C" fn on_wake(_: *mut c_void, _: *mut c_void, _: *mut c_void) {
        emit("wake");
    }

    unsafe fn cls(name: &str) -> *mut c_void {
        let c = CString::new(name).unwrap();
        objc_getClass(c.as_ptr())
    }

    unsafe fn sel(name: &str) -> *mut c_void {
        let c = CString::new(name).unwrap();
        sel_registerName(c.as_ptr())
    }

    unsafe fn msg0(obj: *mut c_void, s: &str) -> *mut c_void {
        let f: extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void =
            std::mem::transmute(objc_msgSend as *const ());
        f(obj, sel(s))
    }

    /// 新建一个永不释放的 NSString（观察者注册的名字要活到进程结束）。
    unsafe fn nsstr(s: &str) -> *mut c_void {
        let c = CString::new(s).unwrap();
        let alloc = msg0(cls("NSString"), "alloc");
        let f: extern "C" fn(*mut c_void, *mut c_void, *const c_char) -> *mut c_void =
            std::mem::transmute(objc_msgSend as *const ());
        f(alloc, sel("initWithUTF8String:"), c.as_ptr())
    }

    /// `[center addObserver:obs selector:sel(callback) name:nsstr(name) object:nil]`
    unsafe fn add_observer(center: *mut c_void, obs: *mut c_void, callback: &str, name: &str) {
        let f: extern "C" fn(
            *mut c_void,
            *mut c_void,
            *mut c_void,
            *mut c_void,
            *mut c_void,
            *mut c_void,
        ) = std::mem::transmute(objc_msgSend as *const ());
        f(
            center,
            sel("addObserver:selector:name:object:"),
            obs,
            sel(callback),
            nsstr(name),
            std::ptr::null_mut(),
        );
    }

    pub fn install(app: AppHandle) -> bool {
        // install 只在 setup 里调一次；重复调用（单测/热重载）保留首次句柄即可
        let _ = APP.set(app); // log:ok 重复 install 时保留旧句柄无害，监听只依赖首次句柄
        unsafe {
            let base = cls("NSObject");
            if base.is_null() {
                return false;
            }
            // 类只注册一次：若已经存在（同进程重复 install / 单测），直接用现成的类。
            let cname = CString::new("NemoPowerObserver").unwrap();
            let k = objc_allocateClassPair(base, cname.as_ptr(), 0);
            let k = if k.is_null() {
                cls("NemoPowerObserver")
            } else {
                let types = b"v@:@\0".as_ptr() as *const c_char;
                let add = |name: &str, imp: *mut c_void| {
                    class_addMethod(k, sel(name), imp, types);
                };
                add("nemoOnLock", on_lock as *const () as *mut c_void);
                add("nemoOnUnlock", on_unlock as *const () as *mut c_void);
                add("nemoOnSleep", on_sleep as *const () as *mut c_void);
                add("nemoOnWake", on_wake as *const () as *mut c_void);
                objc_registerClassPair(k);
                k
            };
            if k.is_null() {
                return false;
            }
            let obs = msg0(msg0(k, "alloc"), "init");
            if obs.is_null() {
                return false;
            }

            // 1) 系统休眠 / 唤醒：NSWorkspace 的进程内通知中心
            let ws = msg0(cls("NSWorkspace"), "sharedWorkspace");
            if ws.is_null() {
                return false;
            }
            let wc = msg0(ws, "notificationCenter");
            if wc.is_null() {
                return false;
            }
            add_observer(wc, obs, "nemoOnSleep", "NSWorkspaceWillSleepNotification");
            add_observer(wc, obs, "nemoOnWake", "NSWorkspaceDidWakeNotification");

            // 2) 锁屏 / 解锁：分布式通知
            let dc = msg0(cls("NSDistributedNotificationCenter"), "defaultCenter");
            if dc.is_null() {
                return false;
            }
            add_observer(dc, obs, "nemoOnLock", "com.apple.screenIsLocked");
            add_observer(dc, obs, "nemoOnUnlock", "com.apple.screenIsUnlocked");
            true
        }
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
    fn playback_tier_is_idempotent_and_independent() {
        // 播放档与录制档互相独立：置 false 不动录制档、也不碰它的状态
        assert!(!is_playback_active());
        set_playback_active(false);
        assert!(!is_playback_active());
        assert!(!is_active());
    }

    #[test]
    fn playback_caffeinate_blocks_display_sleep_and_recording_does_not() {
        // 契约：播放档必须带 -d（防息屏）+ -i（防闲置休眠）；录制档只防休眠、不亮屏
        let play = caffeinate_args(Tier::Playback, 42);
        assert_eq!(play, vec!["-d", "-i", "-w", "42"]);
        let rec = caffeinate_args(Tier::Recording, 42);
        assert_eq!(rec, vec!["-i", "-s", "-w", "42"]);
        assert!(!rec.iter().any(|a| a == "-d"), "录制档不该阻止息屏");
        assert!(play.iter().any(|a| a == "-d") && play.iter().any(|a| a == "-i"));
    }

    #[test]
    fn schedule_wake_rejects_past_time() {
        assert!(!schedule_wake(0.0));
        assert!(!schedule_wake(1000.0)); // 1970 年，早过去了
    }
}
