//! libmpv 的 C 接口绑定 —— 全部走**运行时动态加载**，不在链接期依赖 libmpv。
//!
//! 为什么不用 `-lmpv` 静态链接：Swift 版为了一个 63 MB 的 Frameworks 目录，
//! 编译期就得有头文件和 dylib。改成 dlopen 之后：
//!   * `cargo build` 在没有 libmpv 的机器上照样过（`available()` 返回 false，
//!     应用退化成「网页 + 外部播放器」形态，与 Swift 版的精简包同义）；
//!   * 打包时把 dylib 塞进 `Contents/Frameworks` 就自动启用，不用改构建脚本；
//!   * 逆向调参数时能换库不重编。
//!
//! 查找顺序（第一个能 dlopen 的胜出）：
//!   1. 环境变量 `NEMO_MPV`（指向 dylib 本身）
//!   2. `<.app>/Contents/Frameworks/libmpv.dylib`
//!   3. `~/.nemo/mpv/Cellar/mpv/*/lib/libmpv.dylib`（本机 setup-mpv-local.py 的前缀）
//!   4. `/opt/homebrew/lib/libmpv.dylib`、`/usr/local/lib/libmpv.dylib`
//!
//! ⚠️ 常量不是抄文档抄来的：`mpv_render_param_type` 的序数在 0.36 之后改过一次
//! （DRM 相关项重排），本文件按 **0.37+** 的排布写。老库上 SW 渲染会报
//! `MPV_ERROR_INVALID_PARAMETER`——`render_ctx_sw_smoke` 那个 #[ignore] 测试就是
//! 用来当场验证这件事的。

#![allow(non_snake_case, dead_code)]

use std::ffi::{c_char, c_int, c_void, CString};
use std::path::PathBuf;

// ---------------- 常量 ----------------

pub const MPV_FORMAT_NONE: c_int = 0;
pub const MPV_FORMAT_STRING: c_int = 1;
pub const MPV_FORMAT_FLAG: c_int = 3;
pub const MPV_FORMAT_INT64: c_int = 4;
pub const MPV_FORMAT_DOUBLE: c_int = 5;

pub const MPV_EVENT_NONE: c_int = 0;
pub const MPV_EVENT_SHUTDOWN: c_int = 1;
/// 日志消息。它是**唯一**能说明「为什么没播起来」的通道 ——
/// END_FILE 只说「结束了」，log message 才说「HTTP 403 / 不支持的格式 / 连接被拒」。
pub const MPV_EVENT_LOG_MESSAGE: c_int = 2;
/// 新文件开始加载（mpv ≥ 0.36 / API 1.108）。用途：把「上一台的残留帧」
/// 挡在首帧判定之外 —— 换台后渲染线程还会拿到旧画面，拿它当首帧会骗过网页的
/// 「正在连接…」，也让「这个源几秒出画面」这个读数变成假数据。
pub const MPV_EVENT_START_FILE: c_int = 6;
pub const MPV_EVENT_END_FILE: c_int = 7;
/// 文件真的加载完（解复用器就绪、能拿到时长/轨道）。比 START_FILE 晚、比首帧早，
/// 用来把「换台那 1.5 秒花在哪」拆成三段：loadfile→START_FILE→FILE_LOADED→首帧。
pub const MPV_EVENT_FILE_LOADED: c_int = 8;
pub const MPV_EVENT_VIDEO_RECONFIG: c_int = 17;
pub const MPV_EVENT_PROPERTY_CHANGE: c_int = 22;

/// 按 include/mpv/client.h 的 `mpv_end_file_reason` 逐条抄，**不要合并**：
/// 这五个值决定「播完了没有」，混用一次就是一次误报。
///   EOF(0)      清单真的放完了（直播源断流 / 回退链给了一段非清单文本）
///   STOP(2)     外部动作停的 —— `stop` 命令，**以及 loadfile 换台**
///   QUIT(3)     退出或播放器关闭
///   ERROR(4)    真失败，`mpv_event_end_file.error` 里带原因
///   REDIRECT(5) 加载的是 m3u/pls 这类清单文件，条目被摊平后继续播
pub const MPV_END_FILE_REASON_EOF: c_int = 0;
pub const MPV_END_FILE_REASON_STOP: c_int = 2;
pub const MPV_END_FILE_REASON_QUIT: c_int = 3;
pub const MPV_END_FILE_REASON_ERROR: c_int = 4;
pub const MPV_END_FILE_REASON_REDIRECT: c_int = 5;

/// render param 序数。**以 include/mpv/render.h 为准**，不要凭印象写 ——
/// 这里第一次就写错了（把 SW_SIZE 猜成 18），端到端渲染测试当场报
/// INVALID_PARAMETER(-4)。猜错的代价是整个播放链路黑屏，所以留了测试钉着。
pub const MPV_RENDER_PARAM_INVALID: c_int = 0;
pub const MPV_RENDER_PARAM_API_TYPE: c_int = 1;
/// `mpv_opengl_init_params*`（GPU 渲染：mpv 靠它向我们要 GL 函数地址）
pub const MPV_RENDER_PARAM_OPENGL_INIT_PARAMS: c_int = 2;
/// `mpv_opengl_fbo*`（GPU 渲染：渲到哪块离屏 FBO）
pub const MPV_RENDER_PARAM_OPENGL_FBO: c_int = 3;
pub const MPV_RENDER_PARAM_BLOCK_FOR_TARGET_TIME: c_int = 12;
/// int[2]（32 位，不是 int64）
pub const MPV_RENDER_PARAM_SW_SIZE: c_int = 17;
/// char*（"rgb0" / "bgr0" / "0bgr" / "0rgb"）
pub const MPV_RENDER_PARAM_SW_FORMAT: c_int = 18;
/// size_t*
pub const MPV_RENDER_PARAM_SW_STRIDE: c_int = 19;
/// void*（画布指针本身，不是 void**）
pub const MPV_RENDER_PARAM_SW_POINTER: c_int = 20;

// ---------------- 结构体 ----------------

/// GPU 渲染：mpv 创建 OpenGL 渲染上下文时要的回调。
///
/// `get_proc_address` 必须能返回**任意** GL 入口（mpv 内部会拿我们没直接调用的那些），
/// 所以实现里只能 dlsym，不能手写表。见 `mpv/gl.rs::get_proc_address`。
#[repr(C)]
pub struct MpvOpenGlInitParams {
    pub get_proc_address:
        Option<extern "C" fn(ctx: *mut c_void, name: *const std::os::raw::c_char) -> *mut c_void>,
    pub get_proc_address_ctx: *mut c_void,
}

/// GPU 渲染：渲到哪块 FBO。`internal_format` 填 RGBA8（0x8058）与我们的纹理一致。
#[repr(C)]
pub struct MpvOpenGlFbo {
    pub fbo: c_int,
    pub w: c_int,
    pub h: c_int,
    pub internal_format: c_int,
}

#[repr(C)]
pub struct MpvEvent {
    pub event_id: c_int,
    pub error: c_int,
    pub reply_userdata: u64,
    pub data: *mut c_void,
}

#[repr(C)]
pub struct MpvEventProperty {
    pub name: *const c_char,
    pub format: c_int,
    pub data: *mut c_void,
}

#[repr(C)]
pub struct MpvEventEndFile {
    pub reason: c_int,
    pub error: c_int,
    pub playlist_entry_id: i64,
    pub playlist_insert_id: i64,
    pub playlist_insert_num_entries: c_int,
}

/// MPV_EVENT_LOG_MESSAGE 的负载。`text` 末尾带换行，用之前去掉。
#[repr(C)]
pub struct MpvEventLogMessage {
    pub prefix: *const c_char,
    pub level: *const c_char,
    pub text: *const c_char,
    pub log_level: c_int,
}

#[repr(C)]
pub struct MpvRenderParam {
    pub type_: c_int,
    pub data: *mut c_void,
}

impl MpvRenderParam {
    pub fn new(type_: c_int, data: *mut c_void) -> Self {
        MpvRenderParam { type_, data }
    }
    /// 终止哨兵：必须以 INVALID 结尾，否则 mpv 会一直往后读。
    pub fn end() -> Self {
        MpvRenderParam { type_: MPV_RENDER_PARAM_INVALID, data: std::ptr::null_mut() }
    }
}

// ---------------- 动态库 ----------------

pub struct Lib {
    _lib: libloading::Library,
    pub mpv_client_api_version: unsafe extern "C" fn() -> u64,
    pub mpv_create: unsafe extern "C" fn() -> *mut c_void,
    pub mpv_initialize: unsafe extern "C" fn(*mut c_void) -> c_int,
    pub mpv_terminate_destroy: unsafe extern "C" fn(*mut c_void),
    pub mpv_set_option_string:
        unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char) -> c_int,
    pub mpv_set_property_string:
        unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char) -> c_int,
    pub mpv_get_property_string: unsafe extern "C" fn(
        *mut c_void,
        *const c_char,
    ) -> *mut c_char,
    pub mpv_get_property: unsafe extern "C" fn(
        *mut c_void,
        *const c_char,
        c_int,
        *mut c_void,
    ) -> c_int,
    pub mpv_command: unsafe extern "C" fn(*mut c_void, *const *const c_char) -> c_int,
    pub mpv_command_string: unsafe extern "C" fn(*mut c_void, *const c_char) -> c_int,
    pub mpv_observe_property:
        unsafe extern "C" fn(*mut c_void, u64, *const c_char, c_int) -> c_int,
    pub mpv_request_log_messages:
        unsafe extern "C" fn(*mut c_void, *const c_char) -> c_int,
    pub mpv_wait_event: unsafe extern "C" fn(*mut c_void, f64) -> *mut MpvEvent,
    pub mpv_free: unsafe extern "C" fn(*mut c_void),
    pub mpv_error_string: unsafe extern "C" fn(c_int) -> *const c_char,
    pub mpv_render_context_create: unsafe extern "C" fn(
        *mut *mut c_void,
        *mut c_void,
        *mut MpvRenderParam,
    ) -> c_int,
    pub mpv_render_context_render:
        unsafe extern "C" fn(*mut c_void, *mut MpvRenderParam) -> c_int,
    pub mpv_render_context_update: unsafe extern "C" fn(*mut c_void) -> u64,
    pub mpv_render_context_set_update_callback: unsafe extern "C" fn(
        *mut c_void,
        Option<unsafe extern "C" fn(*mut c_void)>,
        *mut c_void,
    ),
    pub mpv_render_context_free: unsafe extern "C" fn(*mut c_void),
}

unsafe impl Send for Lib {}
unsafe impl Sync for Lib {}

static LIB: once_cell::sync::OnceCell<Option<Lib>> = once_cell::sync::OnceCell::new();

/// 候选路径。带 `NEMO_MPV` 环境变量时只认它——调试换库时不该被别的路径抢走。
///
/// Windows（2026-12-17 移植）：
///   1. `NEMO_MPV`（同上）
///   2. `<exe 所在目录>/mpv-2.dll`、`libmpv-2.dll`、`libmpv.dll`（安装包：dll 与 exe 同目录）
///   3. 开发树：`<exe>/../../../third_party/mpv-win64/` 与 `$CARGO_MANIFEST_DIR/../third_party/mpv-win64/`
///      （`scripts/setup-mpv-win.ps1` 拉下来的 shinchiro 包，gitignore；三种 dll 名都试）
/// 不再走 macOS 的 `.app/Contents/Frameworks` 与 Homebrew 路径。
fn candidates() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Ok(p) = std::env::var("NEMO_MPV") {
        if !p.is_empty() {
            out.push(PathBuf::from(p));
            return out;
        }
    }
    #[cfg(windows)]
    {
        let mut roots: Vec<PathBuf> = Vec::new();
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                roots.push(dir.to_path_buf());
                // 开发树：Nemo/src-tauri/target/debug/nemo.exe → Nemo/third_party/mpv-win64
                roots.push(dir.join("../../../third_party/mpv-win64"));
                roots.push(dir.join("../../../../third_party/mpv-win64"));
            }
        }
        if let Some(m) = std::env::var_os("CARGO_MANIFEST_DIR") {
            roots.push(PathBuf::from(&m).join("../third_party/mpv-win64"));
            roots.push(PathBuf::from(&m).join("third_party/mpv-win64"));
        }
        for r in roots {
            for name in ["mpv-2.dll", "libmpv-2.dll", "libmpv.dll"] {
                out.push(r.join(name));
            }
        }
        return out;
    }
    #[cfg(not(windows))]
    {
        if let Ok(exe) = std::env::current_exe() {
            // .../Foo.app/Contents/MacOS/foo → .../Foo.app/Contents/Frameworks/libmpv.dylib
            if let Some(macos) = exe.parent() {
                if let Some(contents) = macos.parent() {
                    out.push(contents.join("Frameworks/libmpv.dylib"));
                    out.push(contents.join("Frameworks/libmpv.2.dylib"));
                }
            }
        }
        if let Some(home) = std::env::var_os("HOME") {
            let cellar = PathBuf::from(home).join(".nemo/mpv/Cellar/mpv");
            if let Ok(rd) = std::fs::read_dir(&cellar) {
                for e in rd.flatten() {
                    out.push(e.path().join("lib/libmpv.dylib"));
                }
            }
        }
        out.push(PathBuf::from("/opt/homebrew/lib/libmpv.dylib"));
        out.push(PathBuf::from("/usr/local/lib/libmpv.dylib"));
        out
    }
}

/// Windows：把 dll 所在目录加进 DLL 搜索路径。
/// 为什么需要：LoadLibrary 解析**依赖 dll**（libplacebo / ffmpeg 等，若所取包是拆开的）
/// 时不会自动搜「被加载 dll 自己的目录」，只搜 exe 目录 / System32 / PATH；
/// 开发树里 dll 不在 exe 目录，不加这一步会报 ERROR_MOD_NOT_FOUND(126)。
#[cfg(windows)]
fn add_dll_dir(dir: &std::path::Path) {
    use std::os::windows::ffi::OsStrExt;
    let mut w: Vec<u16> = dir.as_os_str().encode_wide().collect();
    w.push(0);
    unsafe {
        windows_sys::Win32::System::LibraryLoader::SetDllDirectoryW(w.as_ptr());
    }
}

/// 加载结果（含失败原因，便于在日志里说清「为什么没有内嵌播放器」）。
pub fn load() -> Option<&'static Lib> {
    LIB.get_or_init(|| {
        for path in candidates() {
            if !path.is_file() {
                continue;
            }
            #[cfg(windows)]
            if let Some(dir) = path.parent() {
                add_dll_dir(dir);
            }
            match unsafe { Lib::open(&path) } {
                Ok(lib) => {
                    let v = unsafe { (lib.mpv_client_api_version)() };
                    let msg = format!(
                        "已加载 {}（client api {}.{}）",
                        path.display(),
                        v >> 16,
                        v & 0xffff
                    );
                    eprintln!("[mpv] {msg}");
                    crate::log::info("mpv.libmpv.loaded", msg)
                        .subsystem(crate::log::Subsystem::Mpv)
                        .emit();
                    return Some(lib);
                }
                Err(e) => {
                    let msg = format!("加载 {} 失败: {e}", path.display());
                    eprintln!("[mpv] {msg}");
                    crate::log::warn_code("NEMO-MPV-104", "mpv.libmpv.missing", msg)
                        .subsystem(crate::log::Subsystem::Mpv)
                        .field("path_len", path.to_string_lossy().len() as u64)
                        .emit();
                }
            }
        }
        let msg = "未找到 libmpv，内嵌播放器disabled（外部播放器仍可用）";
        eprintln!("[mpv] {msg}");
        crate::log::warn_code("NEMO-MPV-104", "mpv.libmpv.missing", msg)
            .subsystem(crate::log::Subsystem::Mpv)
            .emit();
        None
    })
    .as_ref()
}

impl Lib {
    unsafe fn open(path: &std::path::Path) -> Result<Lib, String> {
        let lib = libloading::Library::new(path).map_err(|e| e.to_string())?;
        // 符号名写成 `b"xxx\0"`（libloading 要 NUL 结尾的字节串），
        // 但报错时得给一个能读的名字 —— 所以拆成「字节串 + 可读名」两步。
        macro_rules! sym {
            ($name:literal, $ty:ty) => {{
                let key: &[u8] = $name;
                *lib.get::<$ty>(key).map_err(|e| {
                    let readable = String::from_utf8_lossy(key);
                    format!("缺少符号 {}: {e}", readable.trim_end_matches('\0'))
                })?
            }};
        }
        Ok(Lib {
            mpv_client_api_version: sym!(b"mpv_client_api_version\0", unsafe extern "C" fn() -> u64),
            mpv_create: sym!(b"mpv_create\0", unsafe extern "C" fn() -> *mut c_void),
            mpv_initialize: sym!(b"mpv_initialize\0", unsafe extern "C" fn(*mut c_void) -> c_int),
            mpv_terminate_destroy: sym!(
                b"mpv_terminate_destroy\0",
                unsafe extern "C" fn(*mut c_void)
            ),
            mpv_set_option_string: sym!(
                b"mpv_set_option_string\0",
                unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char) -> c_int
            ),
            mpv_set_property_string: sym!(
                b"mpv_set_property_string\0",
                unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char) -> c_int
            ),
            mpv_get_property_string: sym!(
                b"mpv_get_property_string\0",
                unsafe extern "C" fn(*mut c_void, *const c_char) -> *mut c_char
            ),
            mpv_get_property: sym!(
                b"mpv_get_property\0",
                unsafe extern "C" fn(*mut c_void, *const c_char, c_int, *mut c_void) -> c_int
            ),
            mpv_command: sym!(
                b"mpv_command\0",
                unsafe extern "C" fn(*mut c_void, *const *const c_char) -> c_int
            ),
            mpv_command_string: sym!(
                b"mpv_command_string\0",
                unsafe extern "C" fn(*mut c_void, *const c_char) -> c_int
            ),
            mpv_observe_property: sym!(
                b"mpv_observe_property\0",
                unsafe extern "C" fn(*mut c_void, u64, *const c_char, c_int) -> c_int
            ),
            mpv_request_log_messages: sym!(
                b"mpv_request_log_messages\0",
                unsafe extern "C" fn(*mut c_void, *const c_char) -> c_int
            ),
            mpv_wait_event: sym!(
                b"mpv_wait_event\0",
                unsafe extern "C" fn(*mut c_void, f64) -> *mut MpvEvent
            ),
            mpv_free: sym!(b"mpv_free\0", unsafe extern "C" fn(*mut c_void)),
            mpv_error_string: sym!(
                b"mpv_error_string\0",
                unsafe extern "C" fn(c_int) -> *const c_char
            ),
            mpv_render_context_create: sym!(
                b"mpv_render_context_create\0",
                unsafe extern "C" fn(*mut *mut c_void, *mut c_void, *mut MpvRenderParam) -> c_int
            ),
            mpv_render_context_render: sym!(
                b"mpv_render_context_render\0",
                unsafe extern "C" fn(*mut c_void, *mut MpvRenderParam) -> c_int
            ),
            mpv_render_context_update: sym!(
                b"mpv_render_context_update\0",
                unsafe extern "C" fn(*mut c_void) -> u64
            ),
            mpv_render_context_set_update_callback: sym!(
                b"mpv_render_context_set_update_callback\0",
                unsafe extern "C" fn(
                    *mut c_void,
                    Option<unsafe extern "C" fn(*mut c_void)>,
                    *mut c_void,
                )
            ),
            mpv_render_context_free: sym!(
                b"mpv_render_context_free\0",
                unsafe extern "C" fn(*mut c_void)
            ),
            _lib: lib,
        })
    }
}

// ---------------- 便捷封装 ----------------

pub fn cstr(s: &str) -> CString {
    // 内嵌 NUL 会截断命令；退化成去 NUL 的版本，比 panic 好
    CString::new(s.replace('\0', "")).unwrap_or_else(|_| CString::new("").unwrap())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 校验 SW 渲染的 param 序数是否与本机 libmpv 匹配。
    ///
    /// 默认不跑（要 300 MB 的本地前缀）：`cargo test -- --ignored render`
    /// 常量按 0.37+ 排布；若这里报 INVALID_PARAMETER(-9)，就是序数不对。
    #[test]
    #[ignore = "需要本机 libmpv（~/.nemo/mpv）"]
    fn render_ctx_sw_smoke() {
        let lib = match load() {
            Some(l) => l,
            None => return,
        };
        unsafe {
            let h = (lib.mpv_create)();
            assert!(!h.is_null(), "mpv_create 返回空");
            assert!((lib.mpv_initialize)(h) >= 0, "mpv_initialize 失败");

            let api = cstr("sw");
            let mut params = [
                MpvRenderParam::new(MPV_RENDER_PARAM_API_TYPE, api.as_ptr() as *mut c_void),
                MpvRenderParam::end(),
            ];
            let mut ctx: *mut c_void = std::ptr::null_mut();
            let rc = (lib.mpv_render_context_create)(&mut ctx, h, params.as_mut_ptr());
            assert!(rc >= 0, "render_context_create(sw) 失败 rc={rc}（param 序数可能不对）");
            (lib.mpv_render_context_free)(ctx);
            (lib.mpv_terminate_destroy)(h);
        }
    }

    /// 端到端渲一帧：验证 SW_SIZE / SW_FORMAT / SW_STRIDE / SW_POINTER 四个序数。
    ///
    /// 前面那个 smoke 只能证明 API_TYPE 对；**SW_* 的四个序数错了照样能建 context**，
    /// 要等真渲染才报错。所以这里直接起一个 headless 实例播一段本地 mp4，
    /// 等出帧后用 SW 参数渲一次，再把像素读回来看「是否非全黑」。
    ///
    /// 跑法：`NEMO_TEST_VIDEO=/tmp/kt720.mp4 cargo test -- --ignored render`
    #[test]
    #[ignore = "需要本机 libmpv + 一段本地视频（NEMO_TEST_VIDEO）"]
    fn render_frame_sw_smoke() {
        let Ok(video) = std::env::var("NEMO_TEST_VIDEO") else {
            eprintln!("跳过：没设 NEMO_TEST_VIDEO");
            return;
        };
        let Some(lib) = load() else { return };
        unsafe {
            let h = (lib.mpv_create)();
            assert!(!h.is_null());
            let set = |k: &str, v: &str| {
                let (ck, cv) = (cstr(k), cstr(v));
                (lib.mpv_set_option_string)(h, ck.as_ptr(), cv.as_ptr());
            };
            // 与 Player::apply_options 同参：vo=libmpv 是 render API 的前提
            set("vo", "libmpv");
            set("idle", "yes");
            set("terminal", "no");
            set("audio", "no");
            set("hwdec", "no");
            assert!((lib.mpv_initialize)(h) >= 0, "initialize 失败");

            let api = cstr("sw");
            let mut params = [
                MpvRenderParam::new(MPV_RENDER_PARAM_API_TYPE, api.as_ptr() as *mut c_void),
                MpvRenderParam::end(),
            ];
            let mut ctx: *mut c_void = std::ptr::null_mut();
            let rc = (lib.mpv_render_context_create)(&mut ctx, h, params.as_mut_ptr());
            assert!(rc >= 0, "create(sw) 失败 rc={rc}");

            let (a, b, c) = (cstr("loadfile"), cstr(&video), cstr("replace"));
            let argv = [a.as_ptr(), b.as_ptr(), c.as_ptr(), std::ptr::null()];
            assert!((lib.mpv_command)(h, argv.as_ptr()) >= 0, "loadfile 失败");

            // 等到有画面尺寸 + update 说“有新帧”，最多 5 秒
            let mut w = 0i64;
            let mut hh = 0i64;
            for _ in 0..250 {
                std::thread::sleep(std::time::Duration::from_millis(20));
                let mut wv = 0i64;
                let mut hv = 0i64;
                let kw = cstr("width");
                let kh = cstr("height");
                (lib.mpv_get_property)(h, kw.as_ptr(), MPV_FORMAT_INT64, &mut wv as *mut i64 as *mut c_void);
                (lib.mpv_get_property)(h, kh.as_ptr(), MPV_FORMAT_INT64, &mut hv as *mut i64 as *mut c_void);
                if wv > 0 && hv > 0 && (lib.mpv_render_context_update)(ctx) & 1 == 1 {
                    w = wv;
                    hh = hv;
                    break;
                }
            }
            assert!(w > 0 && hh > 0, "5 秒内没拿到画面尺寸（视频没播起来？）");

            let stride = (w as usize) * 4;
            let mut buf = vec![0u8; stride * hh as usize];
            let fmt = cstr("rgb0");
            // SW_SIZE 是 int[2]；SW_POINTER 是画布指针本身（不是 void**）
            let mut size: [i32; 2] = [w as i32, hh as i32];
            let mut stride_v: usize = stride;
            let mut rparams = [
                MpvRenderParam::new(MPV_RENDER_PARAM_SW_SIZE, size.as_mut_ptr() as *mut c_void),
                MpvRenderParam::new(MPV_RENDER_PARAM_SW_FORMAT, fmt.as_ptr() as *mut c_void),
                MpvRenderParam::new(MPV_RENDER_PARAM_SW_STRIDE, &mut stride_v as *mut usize as *mut c_void),
                MpvRenderParam::new(MPV_RENDER_PARAM_SW_POINTER, buf.as_mut_ptr() as *mut c_void),
                MpvRenderParam::end(),
            ];
            let rc = (lib.mpv_render_context_render)(ctx, rparams.as_mut_ptr());
            assert!(rc >= 0, "render 失败 rc={rc}（SW_* 序数可能不对）");

            let non_black = buf.chunks(4).filter(|p| p[0] > 12 || p[1] > 12 || p[2] > 12).count();
            eprintln!("[test] 渲染 {}x{} stride={}，非黑像素 {} / {}", w, hh, stride_v, non_black, buf.len() / 4);
            assert!(non_black > 100, "渲出来是全黑，格式或指针序数不对");

            (lib.mpv_render_context_free)(ctx);
            (lib.mpv_terminate_destroy)(h);
        }
    }

    /// 画质档位到底有没有动过像素 —— 同一帧 A/B 对比。
    ///
    /// 为什么需要这条：`scale` / `deband` / `sharpen` 是 **GPU renderer 选项**，
    /// 而本壳的渲染上下文是 `MPV_RENDER_API_TYPE_SW`（软件）。软件渲染器不读它们，
    /// 所以三档来回切画面没有任何变化（用户 2026-12-13 实测确认）。
    /// 改用 libavfilter 在软件路径上做等效增强之后，必须拿像素差证明它真的生效 ——
    /// 否则只是把「按钮无效」换成「按钮看起来有效」。
    ///
    /// 做法：暂停在同一帧上，切换 vf 前后各抓一次像素。
    ///   off  → std   ：差异像素占比 > 0（滤镜动了画面）
    ///   std  → sharp ：差异比 std 更大（锐化确实叠上去，不是重复同一个滤镜）
    ///   back → off   ：与第一次逐字节相同（能撤销，不是单向污染）
    ///
    /// 跑法：
    ///   NEMO_TEST_VIDEO=/tmp/kt-test.ts cargo test -- --ignored --nocapture probe_video_quality
    #[test]
    #[ignore = "需要 NEMO_TEST_VIDEO=本地视频路径"]
    fn probe_video_quality() {
        let Ok(video) = std::env::var("NEMO_TEST_VIDEO") else {
            eprintln!("跳过：没设 NEMO_TEST_VIDEO");
            return;
        };
        // **不要**写成 `let Some(lib) = load() else { return }` —— 那样加载失败时
        // 测试会"通过"，给出一个什么都没验的绿。这条测试存在的意义就是判真假，
        // 必须让失败显形。
        let lib = load().expect("libmpv 加载失败（用 NEMO_MPV + DYLD_LIBRARY_PATH 指到 Frameworks）");

        // 三档对应的 vf 串。与网页 `HQ_BASE` 的意图一一对应，但换成软件渲染能吃的实现：
        //   deband  —— ffmpeg 的 deband（mpv 的 --deband 是 GPU 选项，SW 下无效）
        //   unsharp —— ffmpeg 的 unsharp（对应 GPU 的 --sharpen）
        const OFF: &str = "";
        const STD: &str = "lavfi=[deband=1thr=0.02:2thr=0.02:3thr=0.02:4thr=0.02:range=16]";
        const SHARP: &str =
            "lavfi=[deband=1thr=0.02:2thr=0.02:3thr=0.02:4thr=0.02:range=16,unsharp=5:5:1.2:5:5:0]";

        unsafe {
            let h = (lib.mpv_create)();
            assert!(!h.is_null());
            let set = |k: &str, v: &str| {
                let (ck, cv) = (cstr(k), cstr(v));
                (lib.mpv_set_option_string)(h, ck.as_ptr(), cv.as_ptr());
            };
            set("vo", "libmpv");
            set("idle", "yes");
            set("terminal", "no");
            set("audio", "no");
            set("video-sync", "audio"); // 无音频时退化为 display-resample，但显式写死减少变数
            set("hwdec", "no");
            // 缓存拉满：本地文件也要等 demuxer 就绪
            set("cache", "no");
            assert!((lib.mpv_initialize)(h) >= 0, "initialize 失败");

            let api = cstr("sw");
            let mut params = [
                MpvRenderParam::new(MPV_RENDER_PARAM_API_TYPE, api.as_ptr() as *mut c_void),
                MpvRenderParam::end(),
            ];
            let mut ctx: *mut c_void = std::ptr::null_mut();
            let rc = (lib.mpv_render_context_create)(&mut ctx, h, params.as_mut_ptr());
            assert!(rc >= 0, "create(sw) 失败 rc={rc}");

            let (a, b, c) = (cstr("loadfile"), cstr(&video), cstr("replace"));
            let argv = [a.as_ptr(), b.as_ptr(), c.as_ptr(), std::ptr::null()];
            assert!((lib.mpv_command)(h, argv.as_ptr()) >= 0, "loadfile 失败");

            // 等到有画面尺寸
            let mut w = 0i64;
            let mut hh = 0i64;
            for _ in 0..250 {
                std::thread::sleep(std::time::Duration::from_millis(20));
                let mut wv = 0i64;
                let mut hv = 0i64;
                let kw = cstr("width");
                let kh = cstr("height");
                (lib.mpv_get_property)(h, kw.as_ptr(), MPV_FORMAT_INT64, &mut wv as *mut i64 as *mut c_void);
                (lib.mpv_get_property)(h, kh.as_ptr(), MPV_FORMAT_INT64, &mut hv as *mut i64 as *mut c_void);
                if wv > 0 && hv > 0 {
                    w = wv;
                    hh = hv;
                    break;
                }
            }
            assert!(w > 0 && hh > 0, "没拿到画面尺寸（视频没播起来？）");

            let stride = ((w as usize) * 4 + 63) & !63;
            let mut size: [i32; 2] = [w as i32, hh as i32];

            // 抓一帧。必须先 update 消费掉"有新帧"标志，再 render。
            let mut grab = |ctx: *mut c_void| -> Vec<u8> {
                let mut buf = vec![0u8; stride * hh as usize];
                let fmt = cstr("rgb0");
                let mut stride_v: usize = stride;
                let mut rparams = [
                    MpvRenderParam::new(MPV_RENDER_PARAM_SW_SIZE, size.as_mut_ptr() as *mut c_void),
                    MpvRenderParam::new(MPV_RENDER_PARAM_SW_FORMAT, fmt.as_ptr() as *mut c_void),
                    MpvRenderParam::new(MPV_RENDER_PARAM_SW_STRIDE, &mut stride_v as *mut usize as *mut c_void),
                    MpvRenderParam::new(MPV_RENDER_PARAM_SW_POINTER, buf.as_mut_ptr() as *mut c_void),
                    MpvRenderParam::end(),
                ];
                (lib.mpv_render_context_update)(ctx);
                let rc = (lib.mpv_render_context_render)(ctx, rparams.as_mut_ptr());
                assert!(rc >= 0, "render 失败 rc={rc}");
                buf.truncate(stride_v.min(stride) * hh as usize);
                buf
            };

            // 先让它跑一会儿，再暂停 —— 刚起播时可能在解码还没稳定的帧上比，会被噪声带偏
            std::thread::sleep(std::time::Duration::from_millis(1200));
            let p1 = cstr("pause");
            let y1 = cstr("yes");
            (lib.mpv_set_property_string)(h, p1.as_ptr(), y1.as_ptr());
            std::thread::sleep(std::time::Duration::from_millis(400));
            let _ = grab(ctx); // 丢弃：第一帧可能是暂停瞬间的半成品
            std::thread::sleep(std::time::Duration::from_millis(200));

            // vf 必须"先清空再设"：mpv 的 vf 是列表属性，
            // 直接覆盖会触发重建，而追加（vf-add）会累积 —— 这里要的是"切换"
            let set_vf = |v: &str| -> String {
                let k = cstr("vf");
                let cv = cstr(v);
                let rc = (lib.mpv_set_property_string)(h, k.as_ptr(), cv.as_ptr());
                // 回读一次：设进去不等于被接受（滤镜名写错会在这里暴露）
                let got = (lib.mpv_get_property_string)(h, k.as_ptr());
                let s = if got.is_null() {
                    "<null>".to_string()
                } else {
                    let out = std::ffi::CStr::from_ptr(got).to_string_lossy().to_string();
                    (lib.mpv_free)(got as *mut c_void);
                    out
                };
                eprintln!("[quality] set vf={v:?} rc={rc} 回读={s:?}");
                s
            };

            // 缩放算法：`--scale` 是 GPU 选项（SW 下无效），软件渲染的等效项是 `sws-scaler`。
            // 先探可设性 —— 设进去但没人读，和根本没设，在界面上长得一模一样。
            {
                let k = cstr("sws-scaler");
                let got = (lib.mpv_get_property_string)(h, k.as_ptr());
                if got.is_null() {
                    eprintln!("[quality] sws-scaler 不存在（本库不支持，缩放只能用默认）");
                } else {
                    let cur = std::ffi::CStr::from_ptr(got).to_string_lossy().to_string();
                    (lib.mpv_free)(got as *mut c_void);
                    let cv = cstr("lanczos");
                    let rc = (lib.mpv_set_property_string)(h, k.as_ptr(), cv.as_ptr());
                    let g2 = (lib.mpv_get_property_string)(h, k.as_ptr());
                    let after = if g2.is_null() {
                        "<null>".to_string()
                    } else {
                        let t = std::ffi::CStr::from_ptr(g2).to_string_lossy().to_string();
                        (lib.mpv_free)(g2 as *mut c_void);
                        t
                    };
                    eprintln!("[quality] sws-scaler 原有={cur:?} set(lanczos) rc={rc} 回读={after:?}");
                }
            }

            let wait = || std::thread::sleep(std::time::Duration::from_millis(700));
            let vf_off = set_vf(OFF);
            wait();
            let f_off = grab(ctx);
            let vf_std = set_vf(STD);
            wait();
            let f_std = grab(ctx);
            let vf_sharp = set_vf(SHARP);
            wait();
            let f_sharp = grab(ctx);
            set_vf(OFF);
            wait();
            let f_off2 = grab(ctx);

            // 判据：逐像素比 RGB，任一通道差 > 2 记为"这个像素被改过"
            let diff = |x: &[u8], y: &[u8]| -> (usize, f64) {
                let n = x.len().min(y.len()) / 4;
                let mut changed = 0usize;
                let mut sum = 0f64;
                for i in 0..n {
                    let (p, q) = (i * 4, i * 4);
                    let d = (x[p] as i32 - y[q] as i32).abs()
                        + (x[p + 1] as i32 - y[q + 1] as i32).abs()
                        + (x[p + 2] as i32 - y[q + 2] as i32).abs();
                    if d > 2 {
                        changed += 1;
                    }
                    sum += d as f64;
                }
                (changed, sum / n.max(1) as f64)
            };
            let (c1, m1) = diff(&f_off, &f_std);
            let (c2, m2) = diff(&f_off, &f_sharp);
            let (c3, m3) = diff(&f_off, &f_off2);
            let total = f_off.len() / 4;
            eprintln!(
                "[quality] off→std   改动像素 {c1}/{total} ({:.2}%) 平均通道差 {m1:.3}",
                c1 as f64 * 100.0 / total as f64
            );
            eprintln!(
                "[quality] off→sharp 改动像素 {c2}/{total} ({:.2}%) 平均通道差 {m2:.3}",
                c2 as f64 * 100.0 / total as f64
            );
            eprintln!(
                "[quality] off→off   改动像素 {c3}/{total} ({:.2}%) 平均通道差 {m3:.3}（应≈0）",
                c3 as f64 * 100.0 / total as f64
            );
            eprintln!("[quality] vf 回读 off={vf_off:?} std={vf_std:?} sharp={vf_sharp:?}");

            assert!(!vf_std.is_empty(), "std 档的 vf 没被接受（回读为空）");
            assert!(!vf_sharp.is_empty(), "sharp 档的 vf 没被接受（回读为空）");
            assert!(c3 * 20 < total.max(1), "off→off 也大面积变化（{c3}/{total}）：底色不稳定，本次读数不可信");
            assert!(c1 > total / 100, "std 档几乎没有改动像素（{c1}/{total}）：滤镜没生效");
            assert!(c2 >= c1, "sharp 档的改动不如 std（{c2} vs {c1}）：锐化没叠上去");

            (lib.mpv_render_context_free)(ctx);
            (lib.mpv_terminate_destroy)(h);
        }
    }

    /// 网络地址能不能播：**不开界面**，用与 Player 完全相同的选项加载一条地址，
    /// 把 mpv 的日志与 END_FILE 原因原样打出来。
    ///
    /// 为什么值得有这条：界面上的「播放已结束」是一句概括，它既可能是 EOF、也可能是
    /// 一次 stop、还可能上游 403 被当成流结束。真正的原因只有 mpv 的 log message 有。
    ///
    /// 跑法：
    ///   NEMO_PROBE_URL=http://…/a.m3u8 NEMO_PROBE_SECS=12 \
    ///     cargo test -- --ignored --nocapture probe_url
    #[test]
    #[ignore = "会真的联网拉流；需要 NEMO_PROBE_URL"]
    fn probe_url_prints_mpv_log() {
        let Ok(url) = std::env::var("NEMO_PROBE_URL") else {
            eprintln!("跳过：没设 NEMO_PROBE_URL");
            return;
        };
        let secs: f64 = std::env::var("NEMO_PROBE_SECS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(10.0);
        let Some(lib) = load() else { return };
        unsafe {
            let h = (lib.mpv_create)();
            assert!(!h.is_null());
            let set = |k: &str, v: &str| {
                let (ck, cv) = (cstr(k), cstr(v));
                (lib.mpv_set_option_string)(h, ck.as_ptr(), cv.as_ptr());
            };
            // 与 Player::apply_options 保持一致：任何一处不同都可能改变结论。
            // hwdec 允许用 NEMO_PROBE_HWDEC 覆盖：软件渲染上下文里 `videotoolbox`
            // 与 `videotoolbox-copy` 是两条不同的路径，4K HEVC 只有后者能跟得上。
            set("vo", "libmpv");
            set("idle", "yes");
            set("keep-open", "no");
            set("terminal", "no");
            set(
                "hwdec",
                &std::env::var("NEMO_PROBE_HWDEC").unwrap_or_else(|_| "videotoolbox".into()),
            );
            set("cache", "yes");
            set("demuxer-max-bytes", "48MiB");
            set("network-timeout", "15");
            set("demuxer-lavf-o", "reconnect_streamed=1,reconnect_delay_max=3,http_multiple=1");
            set("ytdl", "no");
            set(
                "user-agent",
                "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 \
                 (KHTML, like Gecko) Version/17.0 Safari/605.1.15",
            );
            assert!((lib.mpv_initialize)(h) >= 0);
            let lvl = cstr("info");
            (lib.mpv_request_log_messages)(h, lvl.as_ptr());

            // 建一个软件渲染上下文：不建的话 mpv 会直接报
            // "No render context set"，视频轨根本不解码 —— 那样测出来的是假象。
            // 有了它，这条用例才真的走完「拉流 → 解 HEVC → 出帧」整条链路。
            let api = cstr("sw");
            let mut cparams = [
                MpvRenderParam::new(MPV_RENDER_PARAM_API_TYPE, api.as_ptr() as *mut c_void),
                MpvRenderParam::end(),
            ];
            let mut ctx: *mut c_void = std::ptr::null_mut();
            let rc = (lib.mpv_render_context_create)(&mut ctx, h, cparams.as_mut_ptr());
            assert!(rc >= 0, "render context 创建失败 rc={rc}");

            let video = cstr(url.as_str());
            let (load, repl) = (cstr("loadfile"), cstr("replace"));
            let argv: [*const std::ffi::c_char; 4] =
                [load.as_ptr(), video.as_ptr(), repl.as_ptr(), std::ptr::null()];
            assert!((lib.mpv_command)(h, argv.as_ptr()) >= 0, "loadfile 下不去");

            let deadline = std::time::Instant::now() + std::time::Duration::from_secs_f64(secs);
            let mut ended = false;
            let mut saw_video = false;
            let mut frames = 0usize;
            let mut stride_note = String::new();
            let fmt = cstr("rgb0");
            let mut buf: Vec<u8> = Vec::new();
            while std::time::Instant::now() < deadline {
                // 先像 render_loop 那样把能出的帧渲掉，再收事件。
                // 顺序反过来会让事件把时间吃光，一帧都渲不出来。
                if (lib.mpv_render_context_update)(ctx) & 1 != 0 {
                    let gw = std::ffi::CStr::from_ptr((lib.mpv_get_property_string)(h, cstr("width").as_ptr()))
                        .to_string_lossy()
                        .parse::<i32>()
                        .unwrap_or(0);
                    let gh = std::ffi::CStr::from_ptr((lib.mpv_get_property_string)(h, cstr("height").as_ptr()))
                        .to_string_lossy()
                        .parse::<i32>()
                        .unwrap_or(0);
                    if gw > 0 && gh > 0 {
                        let stride = gw as usize * 4;
                        let need = stride * gh as usize;
                        if buf.len() < need {
                            buf.resize(need, 0);
                        }
                        let mut size: [i32; 2] = [gw, gh];
                        let mut stride_v: usize = stride;
                        let mut rp = [
                            MpvRenderParam::new(MPV_RENDER_PARAM_SW_SIZE, size.as_mut_ptr() as *mut c_void),
                            MpvRenderParam::new(MPV_RENDER_PARAM_SW_FORMAT, fmt.as_ptr() as *mut c_void),
                            MpvRenderParam::new(MPV_RENDER_PARAM_SW_STRIDE, &mut stride_v as *mut usize as *mut c_void),
                            MpvRenderParam::new(MPV_RENDER_PARAM_SW_POINTER, buf.as_mut_ptr() as *mut c_void),
                            MpvRenderParam::end(),
                        ];
                        let rrc = (lib.mpv_render_context_render)(ctx, rp.as_mut_ptr());
                        if rrc < 0 {
                            let p = (lib.mpv_error_string)(rrc);
                            stride_note = format!("render 失败: {}", std::ffi::CStr::from_ptr(p).to_string_lossy());
                        } else {
                            frames += 1;
                            if stride_v != stride {
                                stride_note = format!("mpv 回 stride={stride_v}，申请 {stride}");
                            }
                        }
                    }
                }
                let ev = (lib.mpv_wait_event)(h, 0.02);
                if ev.is_null() || (*ev).event_id == MPV_EVENT_NONE {
                    continue;
                }
                let ev = &*ev;
                match ev.event_id {
                    MPV_EVENT_LOG_MESSAGE => {
                        let lm = &*(ev.data as *const MpvEventLogMessage);
                        let text = std::ffi::CStr::from_ptr(lm.text).to_string_lossy();
                        let level = std::ffi::CStr::from_ptr(lm.level).to_string_lossy();
                        eprintln!("[mpv/{level}] {}", text.trim());
                    }
                    MPV_EVENT_VIDEO_RECONFIG => saw_video = true,
                    MPV_EVENT_END_FILE => {
                        let ef = &*(ev.data as *const MpvEventEndFile);
                        let reason = match ef.reason {
                            MPV_END_FILE_REASON_EOF => "EOF".to_string(),
                            MPV_END_FILE_REASON_STOP => "STOP".to_string(),
                            MPV_END_FILE_REASON_ERROR => {
                                let p = (lib.mpv_error_string)(ef.error);
                                format!(
                                    "ERROR({})",
                                    std::ffi::CStr::from_ptr(p).to_string_lossy()
                                )
                            }
                            other => format!("reason={other}"),
                        };
                        eprintln!("[test] END_FILE {reason}，出过视频帧={saw_video}");
                        ended = true;
                        break;
                    }
                    _ => {}
                }
            }
            // 实际生效的解码方式 —— `hwdec-current` 才是真话，
            // `hwdec` 只是我们要求的。两者不一致时「4K 播不动」就有解释了。
            let cur = {
                let p = (lib.mpv_get_property_string)(h, cstr("hwdec-current").as_ptr());
                if p.is_null() {
                    "(读不到)".to_string()
                } else {
                    let s = std::ffi::CStr::from_ptr(p).to_string_lossy().into_owned();
                    (lib.mpv_free)(p as *mut c_void);
                    s
                }
            };
            if !ended {
                eprintln!(
                    "[test] {} 秒内没有 END_FILE：渲了 {frames} 帧，出过视频帧={saw_video}，hwdec-current={cur}{}",
                    secs,
                    if stride_note.is_empty() { String::new() } else { format!("；{stride_note}") }
                );
            } else {
                eprintln!(
                    "[test] 结束时共渲 {frames} 帧，hwdec-current={cur}{}",
                    if stride_note.is_empty() { String::new() } else { format!("；{stride_note}") }
                );
            }
            (lib.mpv_render_context_free)(ctx);
            (lib.mpv_terminate_destroy)(h);
        }
    }

    /// ts→mp4 无损转封装能不能**在进程内**做完（不依赖外部 ffmpeg）。
    ///
    /// 为什么不用 `ffmpeg -c copy`：GUI 进程的 PATH 只有 `/usr/bin:/bin:/usr/sbin:/sbin`，
    /// `/opt/homebrew/bin` 不在里面，`Command::new("ffmpeg")` 直接 ENOENT。
    /// 而 libmpv 自己就带着 libavformat / libavcodec / libavfilter ——
    /// 用它的**编码模式**（`o` + `ovc=copy` + `oac=copy`）等于借 mpv 的壳调同一套
    /// libavformat，零外部依赖、零 PATH 问题。
    ///
    /// 判据（三层，缺一层就可能"生成了一个打不开的 mp4"）：
    ///   1. 文件存在且体积与原 .ts 同量级（copy 不该显著变大变小）
    ///   2. 开头是 `ftyp` box（真的是 ISO BMFF，不是把 ts 改了后缀）
    ///   3. 里面能找到 `avc1` 与 `mp4a`（视频轨和音频轨都搬过来了，没被静默丢掉）
    ///
    /// 跑法：
    ///   NEMO_TEST_TS=/tmp/kt-test.ts cargo test -- --ignored --nocapture probe_remux
    #[test]
    #[ignore = "需要 NEMO_TEST_TS=本地 .ts 路径"]
    fn probe_remux_in_process() {
        let Ok(src) = std::env::var("NEMO_TEST_TS") else {
            eprintln!("跳过：没设 NEMO_TEST_TS");
            return;
        };
        let out = std::env::var("NEMO_TEST_OUT").unwrap_or_else(|_| "/tmp/kt-remux.mp4".into());
        let _ = std::fs::remove_file(&out);
        // 同上一条：加载失败必须显形，不能 `else { return }`
        let lib = load().expect("libmpv 加载失败（用 NEMO_MPV + DYLD_LIBRARY_PATH 指到 Frameworks）");

        let ended;
        unsafe {
            let h = (lib.mpv_create)();
            assert!(!h.is_null(), "mpv_create 返回空");
            let set = |k: &str, v: &str| {
                let (ck, cv) = (cstr(k), cstr(v));
                let rc = (lib.mpv_set_option_string)(h, ck.as_ptr(), cv.as_ptr());
                if rc < 0 {
                    let p = (lib.mpv_error_string)(rc);
                    eprintln!(
                        "[remux] 选项 {k}={v} 被拒 rc={rc}({})",
                        std::ffi::CStr::from_ptr(p).to_string_lossy()
                    );
                }
            };
            // **不要设 vo/ao**：给了 `o` 之后 mpv 自己会把 vo/ao 切成 lavc（编码模式）。
            // 这里再显式写 vo=null 就把编码器关掉了 —— 症状是"跑完了、文件 0 字节"。
            set("o", &out);
            set("ovc", "copy");
            set("oac", "copy");
            // 编码模式默认按播放速度跑（10 分钟素材就要 10 分钟）。untimed 关掉时钟，
            // 它才会以磁盘速度一路读到底。
            set("untimed", "yes");
            set("terminal", "no");
            set("idle", "no");
            set("keep-open", "no");
            set("cache", "no");
            set("ytdl", "no");
            let rc = (lib.mpv_initialize)(h);
            assert!(rc >= 0, "mpv_initialize 失败 rc={rc}");

            let lvl = cstr("info");
            (lib.mpv_request_log_messages)(h, lvl.as_ptr());

            let (load_c, src_c, repl) = (cstr("loadfile"), cstr(&src), cstr("replace"));
            let argv: [*const std::ffi::c_char; 4] =
                [load_c.as_ptr(), src_c.as_ptr(), repl.as_ptr(), std::ptr::null()];
            assert!((lib.mpv_command)(h, argv.as_ptr()) >= 0, "loadfile 下不去");

            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(120);
            let mut reason = "超时（120s 没等到 END_FILE）".to_string();
            loop {
                if std::time::Instant::now() > deadline {
                    break;
                }
                let ev = (lib.mpv_wait_event)(h, 0.5);
                if ev.is_null() || (*ev).event_id == MPV_EVENT_NONE {
                    continue;
                }
                let ev = &*ev;
                match ev.event_id {
                    MPV_EVENT_LOG_MESSAGE => {
                        let lm = &*(ev.data as *const MpvEventLogMessage);
                        let text = std::ffi::CStr::from_ptr(lm.text).to_string_lossy();
                        let level = std::ffi::CStr::from_ptr(lm.level).to_string_lossy();
                        eprintln!("[remux/{level}] {}", text.trim());
                    }
                    MPV_EVENT_END_FILE => {
                        let ef = &*(ev.data as *const MpvEventEndFile);
                        reason = match ef.reason {
                            MPV_END_FILE_REASON_EOF => "EOF".to_string(),
                            MPV_END_FILE_REASON_STOP => "STOP".to_string(),
                            MPV_END_FILE_REASON_ERROR => {
                                let p = (lib.mpv_error_string)(ef.error);
                                format!("ERROR({})", std::ffi::CStr::from_ptr(p).to_string_lossy())
                            }
                            other => format!("reason={other}"),
                        };
                        break;
                    }
                    _ => {}
                }
            }
            (lib.mpv_terminate_destroy)(h);
            ended = reason;
        }

        let size = std::fs::metadata(&out).map(|m| m.len()).unwrap_or(0);
        let src_size = std::fs::metadata(&src).map(|m| m.len()).unwrap_or(0);
        eprintln!("[remux] END_FILE={ended} 输出={out} 体积={size}（源 {src_size}）");
        assert_eq!(ended, "EOF", "转封装没走完：{ended}");
        assert!(size > 0, "输出文件是 0 字节（vo/ao 被手写成 null 时就是这个症状）");
        assert!(size > src_size / 2, "输出比源小太多（{size} vs {src_size}），流可能被丢了");

        let bytes = std::fs::read(&out).expect("读不到输出文件");
        // ① ftyp：ISO BMFF 的签名。ts 没有这个 box，改后缀也变不出来
        assert_eq!(&bytes[4..8], b"ftyp", "开头不是 ftyp box，这不是 mp4");
        // ② 轨道：avc1 = H.264 sample entry，mp4a = AAC
        let has = |pat: &[u8]| bytes.windows(pat.len()).any(|w| w == pat);
        eprintln!(
            "[remux] ftyp 存在，avc1={} mp4a={}",
            has(b"avc1"),
            has(b"mp4a")
        );
        assert!(has(b"avc1"), "没有 avc1：视频轨丢了（只剩容器壳）");
        assert!(has(b"mp4a"), "没有 mp4a：音频轨丢了");
    }
    /// 起播耗时探针（2026-12-14）：把「loadfile → 首帧」逐段拆开，并且**逐项关一遍**。
    ///
    /// 目的只有一个：回答「用户觉得图像出来得慢，到底慢在哪个开关上」。
    /// 上游（央视频 CDN）随时可能进 403 限流窗口，真机测不了，所以这里用本地 HLS：
    /// 清单 + 分片都走 127.0.0.1 的 http（和真机同一条 demuxer 路径），网络延迟≈0，
    /// 于是量出来的就是 **demuxer 打开 + 探测 + 解码 + 滤镜 + 渲染** 的净成本。
    ///
    /// 用法：
    ///   ffmpeg -i 样本.ts -c copy -f hls -hls_time 3 -hls_list_size 6 \
    ///          -hls_flags omit_endlist -hls_segment_filename '/tmp/kt-hls/s%d.ts' /tmp/kt-hls/index.m3u8
    ///   (cd /tmp/kt-hls && python3 -m http.server 8098 >/dev/null 2>&1 &)
    ///   NEMO_TEST_HLS=http://127.0.0.1:8098/index.m3u8 \
    ///     cargo test -- --ignored --nocapture probe_first_frame_cost
    #[test]
    #[ignore]
    fn probe_first_frame_cost() {
        let Ok(url) = std::env::var("NEMO_TEST_HLS") else {
            eprintln!("跳过：没设 NEMO_TEST_HLS（指向本地 m3u8 的 http 地址）");
            return;
        };
        let lib = load().expect("libmpv 加载失败");
        // hwdec 用真机同款：软件渲染上下文里只能吃 copy-back
        let hw = crate::mpv::Player::sw_render_hwdec("videotoolbox");

        // 每一行 = 一组开关。base 是**真机现在用的那套**（MpvPlayer::new 里的关键项），
        // 其余每行只动一个变量 —— 这样差值能直接归因到那一个开关上。
        let variants: Vec<(&str, Vec<(&str, &str)>)> = vec![
            ("base（现状：cache=yes + videotoolbox-copy）", vec![]),
            ("无缓存 cache=no", vec![("cache", "no")]),
            ("无滤镜 vf=（现在网页给的是 deband）", vec![("vf", "")]),
            (
                "带 deband 滤镜（网页 标准 档实际下发的东西）",
                vec![("vf", "lavfi=[deband=1thr=0.02:2thr=0.02:3thr=0.02:4thr=0.02:range=16]")],
            ),
            ("软解 hwdec=no", vec![("hwdec", "no")]),
            ("探测收紧 analyzeduration=0.2", vec![("demuxer-lavf-analyzeduration", "0.2")]),
            ("探测收紧 probesize=500k", vec![("demuxer-lavf-probesize", "500000")]),
            (
                "从最新一片起播 live_start_index=-1",
                vec![("demuxer-lavf-o", "live_start_index=-1")],
            ),
        ];

        let mut rows: Vec<(String, f64, f64, f64)> = Vec::new();
        for (name, over) in &variants {
            // 每轮都新建实例：mpv 的 demuxer/解码器状态是进程级的，复用会互相污染
            let (start, loaded, first) = unsafe {
                let h = (lib.mpv_create)();
                assert!(!h.is_null(), "mpv_create 失败");
                let set = |k: &str, v: &str| {
                    let (ck, cv) = (cstr(k), cstr(v));
                    (lib.mpv_set_option_string)(h, ck.as_ptr(), cv.as_ptr());
                };
                // ---- 与 MpvPlayer::new 对齐（只列会影响起播的那几条）----
                set("vo", "libmpv");
                set("idle", "yes");
                set("terminal", "no");
                set("cache", "yes");
                set("demuxer-max-bytes", "48MiB");
                set("network-timeout", "15");
                set("hwdec", &hw);
                set("demuxer-lavf-o", "reconnect_streamed=1,reconnect_delay_max=3,http_multiple=1");
                for (k, v) in over {
                    set(k, v);
                }
                assert!((lib.mpv_initialize)(h) >= 0, "initialize 失败");

                let api = cstr("sw");
                let mut params = [
                    MpvRenderParam::new(MPV_RENDER_PARAM_API_TYPE, api.as_ptr() as *mut c_void),
                    MpvRenderParam::end(),
                ];
                let mut ctx: *mut c_void = std::ptr::null_mut();
                let rc = (lib.mpv_render_context_create)(&mut ctx, h, params.as_mut_ptr());
                assert!(rc >= 0, "create(sw) 失败 rc={rc}");

                let t0 = std::time::Instant::now();
                let (a, b, c) = (cstr("loadfile"), cstr(&url), cstr("replace"));
                let argv = [a.as_ptr(), b.as_ptr(), c.as_ptr(), std::ptr::null()];
                assert!((lib.mpv_command)(h, argv.as_ptr()) >= 0, "loadfile 失败");

                let mut start = f64::NAN;
                let mut loaded = f64::NAN;
                let mut first = f64::NAN;
                let deadline = t0 + std::time::Duration::from_secs(15);
                while std::time::Instant::now() < deadline {
                    // 事件：START_FILE / FILE_LOADED
                    loop {
                        let ev = (lib.mpv_wait_event)(h, 0.0);
                        if ev.is_null() || (*ev).event_id == MPV_EVENT_NONE {
                            break;
                        }
                        if (*ev).event_id == MPV_EVENT_START_FILE && start.is_nan() {
                            start = t0.elapsed().as_secs_f64() * 1000.0;
                        }
                        if (*ev).event_id == MPV_EVENT_FILE_LOADED && loaded.is_nan() {
                            loaded = t0.elapsed().as_secs_f64() * 1000.0;
                        }
                    }
                    // 首帧：渲染上下文报「有新帧」
                    if first.is_nan() && ((lib.mpv_render_context_update)(ctx) & 1) != 0 {
                        first = t0.elapsed().as_secs_f64() * 1000.0;
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(2));
                }
                (lib.mpv_render_context_free)(ctx);
                (lib.mpv_terminate_destroy)(h);
                (start, loaded, first)
            };
            eprintln!(
                "[probe] {name:<46} start-file {start:>6.0}ms  file-loaded {loaded:>6.0}ms  首帧 {first:>6.0}ms"
            );
            rows.push((name.to_string(), start, loaded, first));
        }

        eprintln!("\n[probe] 差值（相对 base）：");
        let base_first = rows[0].3;
        for (name, _, _, first) in rows.iter().skip(1) {
            let d = first - base_first;
            eprintln!("[probe]   {name:<46} {:+.0}ms", d);
        }
        assert!(
            rows.iter().all(|(_, _, _, f)| f.is_finite()),
            "有一组没等到首帧 —— 看上面的分段读数哪一段是 NaN"
        );
    }

    /// 用真机同款参数跑一次 `loadfile`，返回 `(start-file, file-loaded, 首帧)` 毫秒。
    ///
    /// `over` 后写的键会覆盖先写的；没提到的键一律取 `MpvPlayer::new` 里的值。
    fn measure_first_frame(
        lib: &crate::mpv::ffi::Lib,
        url: &str,
        over: &[(&str, &str)],
    ) -> (f64, f64, f64) {
        let hw = crate::mpv::Player::sw_render_hwdec("videotoolbox");
        unsafe {
            let h = (lib.mpv_create)();
            assert!(!h.is_null(), "mpv_create 失败");
            let set = |k: &str, v: &str| {
                let (ck, cv) = (cstr(k), cstr(v));
                (lib.mpv_set_option_string)(h, ck.as_ptr(), cv.as_ptr());
            };
            set("vo", "libmpv");
            set("idle", "yes");
            set("terminal", "no");
            set("cache", "yes");
            set("demuxer-max-bytes", "48MiB");
            set("network-timeout", "15");
            set("hwdec", &hw);
            for (k, v) in over {
                set(k, v);
            }
            assert!((lib.mpv_initialize)(h) >= 0, "initialize 失败");

            let api = cstr("sw");
            let mut params = [
                MpvRenderParam::new(MPV_RENDER_PARAM_API_TYPE, api.as_ptr() as *mut c_void),
                MpvRenderParam::end(),
            ];
            let mut ctx: *mut c_void = std::ptr::null_mut();
            assert!(
                (lib.mpv_render_context_create)(&mut ctx, h, params.as_mut_ptr()) >= 0,
                "create(sw) 失败"
            );

            let t0 = std::time::Instant::now();
            let (a, b, c) = (cstr("loadfile"), cstr(url), cstr("replace"));
            let argv = [a.as_ptr(), b.as_ptr(), c.as_ptr(), std::ptr::null()];
            assert!((lib.mpv_command)(h, argv.as_ptr()) >= 0, "loadfile 失败");

            let mut start = f64::NAN;
            let mut loaded = f64::NAN;
            let mut first = f64::NAN;
            let deadline = t0 + std::time::Duration::from_secs(20);
            while std::time::Instant::now() < deadline {
                loop {
                    let ev = (lib.mpv_wait_event)(h, 0.0);
                    if ev.is_null() || (*ev).event_id == MPV_EVENT_NONE {
                        break;
                    }
                    if (*ev).event_id == MPV_EVENT_START_FILE && start.is_nan() {
                        start = t0.elapsed().as_secs_f64() * 1000.0;
                    }
                    if (*ev).event_id == MPV_EVENT_FILE_LOADED && loaded.is_nan() {
                        loaded = t0.elapsed().as_secs_f64() * 1000.0;
                    }
                }
                if first.is_nan() && ((lib.mpv_render_context_update)(ctx) & 1) != 0 {
                    first = t0.elapsed().as_secs_f64() * 1000.0;
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            (lib.mpv_render_context_free)(ctx);
            (lib.mpv_terminate_destroy)(h);
            (start, loaded, first)
        }
    }

    /// deband 在「4K 源 → 1080p 软件渲染」这条路上的代价（2026-12-14）。
    ///
    /// 触发点：真机 tick.log 每次切台都出现
    ///   `[hq] 档位=std 下发=lavfi=[deband=…] 回读=lavfi=graph=%55deband=…`
    /// 而菜单里「画质增强」显示的是 ✓关 —— 网页推的是原始 `settings.hq`（历史遗留布尔
    /// true），`hqLevel()` 把它归一成 `'std'` 交给内核，菜单那条走 `as_str()` 读到空串
    /// 就落到「关」。也就是说：**用户以为没开，其实每次都开了**。
    ///
    /// 而 deband 在软件渲染里是纯 CPU 活（1080p × 4 平面 × 每帧），4K 源还要先缩放到
    /// 1080p。所以这条探针就量一件事：这一档到底要不要留。
    #[test]
    #[ignore]
    fn probe_deband_cost() {
        let Ok(url) = std::env::var("NEMO_TEST_HLS") else {
            eprintln!("跳过：没设 NEMO_TEST_HLS");
            return;
        };
        const LAVF: &str = "reconnect_streamed=1,reconnect_delay_max=3,http_multiple=1";
        let deband = "lavfi=[deband=1thr=0.02:2thr=0.02:3thr=0.02:4thr=0.02:range=16]";
        let variants: Vec<(&str, Vec<(&str, &str)>)> = vec![
            ("无滤镜（= 关）", vec![("vf", ""), ("demuxer-lavf-o", LAVF)]),
            ("deband（= 标准）", vec![("vf", deband), ("demuxer-lavf-o", LAVF)]),
        ];
        let lib = load().expect("libmpv 加载失败");
        for (name, over) in &variants {
            let mut v = Vec::new();
            for _ in 0..5 {
                let (_, l, f) = measure_first_frame(lib, &url, over);
                eprintln!("[deband] {name:<16} loaded {l:>5.0}  首帧 {f:>5.0}ms");
                if f.is_finite() {
                    v.push(f);
                }
                std::thread::sleep(std::time::Duration::from_millis(250));
            }
            v.sort_by(|a, b| a.partial_cmp(b).unwrap());
            eprintln!(
                "[deband] {name:<16} 中位 {:>5.0}ms（{} 次）\n",
                v[v.len() / 2],
                v.len()
            );
        }
    }

    /// 起播开关扫描（2026-12-14 下午，第二轮）：`live_start_index` 已被证伪
    /// （见 `probe_live_edge`：字节减 26%、首帧只快 6%），换一批候选再扫一遍。
    ///
    /// 全部在本地限速环境跑，一次上游请求都不发：
    ///   python3 /tmp/throttle_srv.py /tmp/kt-hls4k 8099 8000000 30 2>/tmp/kt-hls4k-serve.log &
    ///   NEMO_TEST_HLS=http://127.0.0.1:8099/live.m3u8 \
    ///     cargo test -- --ignored --nocapture probe_start_knobs
    #[test]
    #[ignore]
    fn probe_start_knobs() {
        let Ok(url) = std::env::var("NEMO_TEST_HLS") else {
            eprintln!("跳过：没设 NEMO_TEST_HLS");
            return;
        };
        const LAVF: &str = "reconnect_streamed=1,reconnect_delay_max=3,http_multiple=1";
        let nobuf = format!("{LAVF},fflags=+nobuffer");
        let runs = 4usize;

        // base 就是真机现状；其余每行只动一件事
        let variants: Vec<(&str, Vec<(&str, &str)>)> = vec![
            ("base（真机现状）", vec![("demuxer-lavf-o", LAVF)]),
            ("cache=no", vec![("cache", "no"), ("demuxer-lavf-o", LAVF)]),
            ("cache-pause=no", vec![("cache-pause", "no"), ("demuxer-lavf-o", LAVF)]),
            ("fflags=+nobuffer", vec![("demuxer-lavf-o", nobuf.as_str())]),
            (
                "analyzeduration=0.5",
                vec![
                    ("demuxer-lavf-analyzeduration", "0.5"),
                    ("demuxer-lavf-o", LAVF),
                ],
            ),
            (
                "probesize=200k",
                vec![
                    ("demuxer-lavf-probesize", "200000"),
                    ("demuxer-lavf-o", LAVF),
                ],
            ),
            (
                "http_multiple=0",
                vec![(
                    "demuxer-lavf-o",
                    "reconnect_streamed=1,reconnect_delay_max=3,http_multiple=0",
                )],
            ),
            ("demuxer-thread=no", vec![("demuxer-thread", "no"), ("demuxer-lavf-o", LAVF)]),
            ("video-sync=audio（显式）", vec![("video-sync", "audio"), ("demuxer-lavf-o", LAVF)]),
            ("audio-wait-open=0", vec![("audio-wait-open", "0"), ("demuxer-lavf-o", LAVF)]),
        ];

        let lib = load().expect("libmpv 加载失败");
        let mut rows: Vec<(String, f64)> = Vec::new();
        for (name, over) in &variants {
            let mut firsts = Vec::new();
            for i in 0..runs {
                let (s, l, f) = measure_first_frame(lib, &url, over);
                eprintln!(
                    "[knob] {name:<26} run{}  start {s:>4.0}  loaded {l:>5.0}  首帧 {f:>5.0}ms",
                    i + 1
                );
                if f.is_finite() {
                    firsts.push(f);
                }
                std::thread::sleep(std::time::Duration::from_millis(300));
            }
            assert_eq!(firsts.len(), runs, "{name} 有轮次没等到首帧");
            firsts.sort_by(|a, b| a.partial_cmp(b).unwrap());
            let med = firsts[firsts.len() / 2];
            eprintln!(
                "[knob] {name:<26} 中位 {med:>5.0}ms  最好 {:>5.0}  最差 {:>5.0}\n",
                firsts[0],
                firsts[runs - 1]
            );
            rows.push((name.to_string(), med));
        }

        eprintln!("[knob] 相对 base 的中位差：");
        for (name, med) in rows.iter().skip(1) {
            eprintln!("[knob]   {name:<26} {:+.0}ms", med - rows[0].1);
        }
    }

    /// 起播分片窗口探针（2026-12-14 下午）：`live_start_index` 到底值不值。
    ///
    /// 为什么另起一条、不复用 `probe_first_frame_cost`：
    /// 那条量的是「热态净成本」，本地 1080p 样本 5 片，`-3` 和 `-1` 都只花 30~70ms ——
    /// **因为本地磁盘没有带宽成本**，多拉两片几乎不花时间，自然看不出差别。
    /// 而用户切的那两个台是 4K 直链，一片就是 3.4~3.5MB（实测），多拉两片 = 多 7MB。
    /// 要照出这个差别，必须让带宽成为约束：外面套 `/tmp/throttle_srv.py`
    /// （全局令牌桶 + 固定 RTT），把本地样本按指定速率吐出去。
    ///
    /// 两个读数一起看：
    ///   · 首帧耗时（mpv 视角：真机同款参数、同款 sw 渲染上下文、同一条 demuxer 路径）
    ///   · 起播前真正被读走的分片字节（看服务端日志里的 `SERVE <path> <sent>/<total>`）
    ///
    /// 用法：
    ///   ffmpeg -i http://ali-xwl.cztv.com/live/channel4k2160p.m3u8 -t 20 -c copy \
    ///          -f hls -hls_time 4 -hls_list_size 0 -hls_segment_filename 's%d.ts' index.m3u8
    ///   grep -v EXT-X-ENDLIST index.m3u8 > live.m3u8      # 去掉 ENDLIST 才会被当直播
    ///   python3 /tmp/throttle_srv.py /tmp/kt-hls4k 8099 8000000 30 2>/tmp/kt-hls4k-serve.log &
    ///   NEMO_TEST_HLS=http://127.0.0.1:8099/live.m3u8 NEMO_PROBE_RUNS=4 \
    ///     cargo test -- --ignored --nocapture probe_live_edge
    #[test]
    #[ignore]
    fn probe_live_edge() {
        let Ok(url) = std::env::var("NEMO_TEST_HLS") else {
            eprintln!("跳过：没设 NEMO_TEST_HLS");
            return;
        };
        let runs: usize = std::env::var("NEMO_PROBE_RUNS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(4);
        let lib = load().expect("libmpv 加载失败");
        let hw = crate::mpv::Player::sw_render_hwdec("videotoolbox");

        // 真机用的那条 base 串（去掉了 live_start_index，那一项正是本探针要扫的变量）
        const BASE: &str = "reconnect_streamed=1,reconnect_delay_max=3,http_multiple=1";
        let variants: [(&str, String); 3] = [
            ("默认（ffmpeg 缺省 = 倒数第三片）", BASE.to_string()),
            ("live_start_index=-2", format!("{BASE},live_start_index=-2")),
            ("live_start_index=-1", format!("{BASE},live_start_index=-1")),
        ];

        let mut summary: Vec<(String, Vec<f64>)> = Vec::new();
        for (name, lavf_o) in &variants {
            let mut firsts: Vec<f64> = Vec::new();
            for i in 0..runs {
                let (start, loaded, first) = unsafe {
                    let h = (lib.mpv_create)();
                    assert!(!h.is_null(), "mpv_create 失败");
                    let set = |k: &str, v: &str| {
                        let (ck, cv) = (cstr(k), cstr(v));
                        (lib.mpv_set_option_string)(h, ck.as_ptr(), cv.as_ptr());
                    };
                    // ---- 与 MpvPlayer::new 对齐（只列影响起播的）----
                    set("vo", "libmpv");
                    set("idle", "yes");
                    set("terminal", "no");
                    set("cache", "yes");
                    set("demuxer-max-bytes", "48MiB");
                    set("network-timeout", "15");
                    set("hwdec", &hw);
                    set("demuxer-lavf-o", lavf_o);
                    assert!((lib.mpv_initialize)(h) >= 0, "initialize 失败");

                    let api = cstr("sw");
                    let mut params = [
                        MpvRenderParam::new(MPV_RENDER_PARAM_API_TYPE, api.as_ptr() as *mut c_void),
                        MpvRenderParam::end(),
                    ];
                    let mut ctx: *mut c_void = std::ptr::null_mut();
                    assert!(
                        (lib.mpv_render_context_create)(&mut ctx, h, params.as_mut_ptr()) >= 0,
                        "create(sw) 失败"
                    );

                    let t0 = std::time::Instant::now();
                    let (a, b, c) = (cstr("loadfile"), cstr(&url), cstr("replace"));
                    let argv = [a.as_ptr(), b.as_ptr(), c.as_ptr(), std::ptr::null()];
                    assert!((lib.mpv_command)(h, argv.as_ptr()) >= 0, "loadfile 失败");

                    let mut start = f64::NAN;
                    let mut loaded = f64::NAN;
                    let mut first = f64::NAN;
                    let deadline = t0 + std::time::Duration::from_secs(20);
                    while std::time::Instant::now() < deadline {
                        loop {
                            let ev = (lib.mpv_wait_event)(h, 0.0);
                            if ev.is_null() || (*ev).event_id == MPV_EVENT_NONE {
                                break;
                            }
                            if (*ev).event_id == MPV_EVENT_START_FILE && start.is_nan() {
                                start = t0.elapsed().as_secs_f64() * 1000.0;
                            }
                            if (*ev).event_id == MPV_EVENT_FILE_LOADED && loaded.is_nan() {
                                loaded = t0.elapsed().as_secs_f64() * 1000.0;
                            }
                        }
                        if first.is_nan() && ((lib.mpv_render_context_update)(ctx) & 1) != 0 {
                            first = t0.elapsed().as_secs_f64() * 1000.0;
                            break;
                        }
                        std::thread::sleep(std::time::Duration::from_millis(2));
                    }
                    (lib.mpv_render_context_free)(ctx);
                    (lib.mpv_terminate_destroy)(h);
                    (start, loaded, first)
                };
                eprintln!(
                    "[probe] {name:<28} run{}  start-file {start:>5.0}  file-loaded {loaded:>5.0}  首帧 {first:>5.0}ms",
                    i + 1
                );
                if first.is_finite() {
                    firsts.push(first);
                }
                // 让限速服务的令牌桶把账结清，别把上一轮欠的额度算到下一轮头上
                std::thread::sleep(std::time::Duration::from_millis(300));
            }
            assert_eq!(firsts.len(), runs, "{name} 有轮次没等到首帧");
            let mut sorted = firsts.clone();
            sorted.sort_by(|a, b| a.partial_cmp(b).unwrap());
            let med = sorted[sorted.len() / 2];
            eprintln!(
                "[probe] {name:<28} 中位 {med:>5.0}ms  最好 {:>5.0}  最差 {:>5.0}\n",
                sorted[0],
                sorted[sorted.len() - 1]
            );
            summary.push((name.to_string(), firsts));
        }

        let base_med = {
            let mut v = summary[0].1.clone();
            v.sort_by(|a, b| a.partial_cmp(b).unwrap());
            v[v.len() / 2]
        };
        eprintln!("[probe] 相对默认的差值（中位）：");
        for (name, v) in summary.iter().skip(1) {
            let mut s = v.clone();
            s.sort_by(|a, b| a.partial_cmp(b).unwrap());
            let med = s[s.len() / 2];
            eprintln!("[probe]   {name:<28} {:+.0}ms", med - base_med);
        }
    }

}
