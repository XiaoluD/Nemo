//! mpv 画面视图：一块挂进 NSWindow 视图树的裸 NSView，画面通过 `layer.contents` 呈现。
//!
//! 为什么是「layer.contents」而不是「NSOpenGLView 直接显示」：WKWebView 是
//! layer-backed 的，把 NSOpenGLView 叠在上面会黑屏（Swift 版 2026-12-02 实测）。
//! 现在的链路是：mpv 渲到内存 → 包成 CGImage → 塞进 CALayer.contents。
//! 视图层级因此完全不动，网页层的透明区只要不画东西就能透出画面。
//!
//! 这里不用 objc2 / cocoa crate，直接声明 `objc_msgSend`：
//! count 只有十来个 selector，手写比适配三个 crate 版本还稳。代价是全部 unsafe。

#![allow(clippy::too_many_arguments)]

use std::ffi::c_void;
#[cfg(target_os = "macos")]
use std::ffi::{c_char, c_int, CString};

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct CGPoint {
    pub x: f64,
    pub y: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct CGSize {
    pub width: f64,
    pub height: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct CGRect {
    pub origin: CGPoint,
    pub size: CGSize,
}

impl CGRect {
    pub fn new(x: f64, y: f64, w: f64, h: f64) -> Self {
        CGRect { origin: CGPoint { x, y }, size: CGSize { width: w, height: h } }
    }
}

/// 与 ObjC 通信的最小助手集。
///
/// `pub(crate)` 是给 `web_stretch`（窗口 live resize 的网页层呈现补偿）复用 ——
/// 那边同样只需十来条消息，没必要再手写一份 objc_msgSend 封装。
#[cfg(target_os = "macos")]
pub(crate) mod sys {
    use super::*;

    /// `CATransform3D`（Core Animation 的 4×4 仿射矩阵，128 字节，列主序）。
    /// 只用到缩放分量（m11/m22），其余保持单位阵。
    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct CATransform3D {
        pub m11: f64, pub m12: f64, pub m13: f64, pub m14: f64,
        pub m21: f64, pub m22: f64, pub m23: f64, pub m24: f64,
        pub m31: f64, pub m32: f64, pub m33: f64, pub m34: f64,
        pub m41: f64, pub m42: f64, pub m43: f64, pub m44: f64,
    }

    impl CATransform3D {
        pub fn identity() -> Self {
            Self { m11: 1.0, m12: 0.0, m13: 0.0, m14: 0.0,
                   m21: 0.0, m22: 1.0, m23: 0.0, m24: 0.0,
                   m31: 0.0, m32: 0.0, m33: 1.0, m34: 0.0,
                   m41: 0.0, m42: 0.0, m43: 0.0, m44: 1.0 }
        }
        pub fn scale(sx: f64, sy: f64) -> Self {
            let mut t = Self::identity();
            t.m11 = sx;
            t.m22 = sy;
            t
        }
    }

    /// `-setTransform:`（CALayer）。参数 128 字节按值传 —— 与 CGRect（32 字节）
    /// 同属「>16 字节走引用」的 ABI 类别，transmute 成 C 函数指针即可。
    pub unsafe fn msg_transform(obj: *mut c_void, s: &str, t: CATransform3D) {
        let f: extern "C" fn(*mut c_void, *mut c_void, CATransform3D) =
            std::mem::transmute(objc_msgSend as *const ());
        f(obj, sel(s), t)
    }

    #[link(name = "objc")]
    extern "C" {
        pub fn objc_getClass(name: *const c_char) -> *mut c_void;
        pub fn sel_registerName(name: *const c_char) -> *mut c_void;
        pub fn objc_msgSend();
    }

    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        pub fn CGColorSpaceCreateDeviceRGB() -> *mut c_void;
        pub fn CGColorSpaceRelease(cs: *mut c_void);
        pub fn CGColorCreateGenericRGB(r: f64, g: f64, b: f64, a: f64) -> *mut c_void;
        pub fn CGColorRelease(c: *mut c_void);
        pub fn CGDataProviderCreateWithCFData(data: *mut c_void) -> *mut c_void;
        pub fn CGDataProviderRelease(p: *mut c_void);
        pub fn CGImageCreate(
            width: usize,
            height: usize,
            bits_per_component: usize,
            bits_per_pixel: usize,
            bytes_per_row: usize,
            space: *mut c_void,
            bitmap_info: u32,
            provider: *mut c_void,
            decode: *const f64,
            should_interpolate: bool,
            intent: c_int,
        ) -> *mut c_void;
        pub fn CGImageRelease(img: *mut c_void);
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        pub fn CFDataCreate(alloc: *const c_void, bytes: *const u8, length: isize) -> *mut c_void;
        pub fn CFRelease(cf: *mut c_void);
        pub fn CFURLCreateFromFileSystemRepresentation(
            alloc: *const c_void,
            path: *const u8,
            len: isize,
            is_dir: bool,
        ) -> *mut c_void;
        pub fn CFStringCreateWithCString(
            alloc: *const c_void,
            s: *const c_char,
            encoding: u32,
        ) -> *mut c_void;
    }

    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        pub fn CGBitmapContextCreate(
            data: *mut c_void,
            width: usize,
            height: usize,
            bits_per_component: usize,
            bytes_per_row: usize,
            space: *mut c_void,
            bitmap_info: u32,
        ) -> *mut c_void;
        pub fn CGBitmapContextCreateImage(ctx: *mut c_void) -> *mut c_void;
        pub fn CGContextRelease(ctx: *mut c_void);
        pub fn CGContextScaleCTM(ctx: *mut c_void, sx: f64, sy: f64);
    }

    #[link(name = "ImageIO", kind = "framework")]
    extern "C" {
        pub fn CGImageDestinationCreateWithURL(
            url: *mut c_void,
            ty: *mut c_void,
            count: usize,
            opts: *mut c_void,
        ) -> *mut c_void;
        pub fn CGImageDestinationAddImage(dst: *mut c_void, img: *mut c_void, props: *mut c_void);
        pub fn CGImageDestinationFinalize(dst: *mut c_void) -> bool;
    }

    /// `-[CALayer renderInContext:]`：把一整棵图层树（含各层的 `contents` 图像）
    /// 画进一个 CGContext。比 `cacheDisplayInRect:` 可靠 —— 后者只走 NSView 的
    /// drawRect 路径，layer.contents 里那帧视频不一定被画进去。
    pub unsafe fn layer_render_in_context(layer: *mut c_void, ctx: *mut c_void) {
        let f: extern "C" fn(*mut c_void, *mut c_void, *mut c_void) =
            std::mem::transmute(objc_msgSend as *const ());
        f(layer, sel("renderInContext:"), ctx);
    }

    pub unsafe fn msg_f64_get(obj: *mut c_void, s: &str) -> f64 {
        let f: extern "C" fn(*mut c_void, *mut c_void) -> f64 =
            std::mem::transmute(objc_msgSend as *const ());
        f(obj, sel(s))
    }

    /// 取 NSUInteger 型返回值（`-[NSArray count]`）
    pub unsafe fn msg_usize(obj: *mut c_void, s: &str) -> usize {
        let f: extern "C" fn(*mut c_void, *mut c_void) -> usize =
            std::mem::transmute(objc_msgSend as *const ());
        f(obj, sel(s))
    }

    /// `-objectAtIndex:`（参数是 NSUInteger）
    pub unsafe fn msg_usize_obj(obj: *mut c_void, s: &str, i: usize) -> *mut c_void {
        let f: extern "C" fn(*mut c_void, *mut c_void, usize) -> *mut c_void =
            std::mem::transmute(objc_msgSend as *const ());
        f(obj, sel(s), i)
    }

    /// 无参、返回 void 的消息（`+[CATransaction begin]` / `commit`）
    pub unsafe fn msg_void(obj: *mut c_void, s: &str) {
        let f: extern "C" fn(*mut c_void, *mut c_void) =
            std::mem::transmute(objc_msgSend as *const ());
        f(obj, sel(s))
    }

    /// 带一个 BOOL、返回 void 的消息（`+[CATransaction setDisableActions:]`）
    pub unsafe fn msg_void_bool(obj: *mut c_void, s: &str, v: bool) {
        let f: extern "C" fn(*mut c_void, *mut c_void, bool) =
            std::mem::transmute(objc_msgSend as *const ());
        f(obj, sel(s), v)
    }

    /// 带一个 NSUInteger、返回 void 的消息（`-setAutoresizingMask:`）
    pub unsafe fn msg_void_usize(obj: *mut c_void, s: &str, v: usize) {
        let f: extern "C" fn(*mut c_void, *mut c_void, usize) =
            std::mem::transmute(objc_msgSend as *const ());
        f(obj, sel(s), v)
    }

    pub fn sel(name: &str) -> *mut c_void {
        let c = CString::new(name).unwrap();
        unsafe { sel_registerName(c.as_ptr()) }
    }

    pub fn class(name: &str) -> *mut c_void {
        let c = CString::new(name).unwrap();
        unsafe { objc_getClass(c.as_ptr()) }
    }

    // objc_msgSend 必须按真实签名 transmute 调用；x86_64 与 arm64 的
    // 调用约定都由 Rust 的 extern "C" 负责，objc_msgSend 本身在 Darwin 上
    // 就是 C 调用约定（没有 variadic ABI 差异来做 float 特例，这里也不传 float）。
    pub unsafe fn msg_0(obj: *mut c_void, s: &str) -> *mut c_void {
        let f: extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void =
            std::mem::transmute(objc_msgSend as *const ());
        f(obj, sel(s))
    }

    pub unsafe fn msg_obj(obj: *mut c_void, s: &str, a: *mut c_void) -> *mut c_void {
        let f: extern "C" fn(*mut c_void, *mut c_void, *mut c_void) -> *mut c_void =
            std::mem::transmute(objc_msgSend as *const ());
        f(obj, sel(s), a)
    }


    pub unsafe fn msg_bool(obj: *mut c_void, s: &str, v: bool) {
        let f: extern "C" fn(*mut c_void, *mut c_void, bool) =
            std::mem::transmute(objc_msgSend as *const ());
        f(obj, sel(s), v)
    }

    pub unsafe fn msg_f64(obj: *mut c_void, s: &str, v: f64) {
        let f: extern "C" fn(*mut c_void, *mut c_void, f64) =
            std::mem::transmute(objc_msgSend as *const ());
        f(obj, sel(s), v)
    }

    pub unsafe fn msg_rect(obj: *mut c_void, s: &str, r: CGRect) {
        let f: extern "C" fn(*mut c_void, *mut c_void, CGRect) =
            std::mem::transmute(objc_msgSend as *const ());
        f(obj, sel(s), r)
    }

    /// `-setFrame:display:`（CGRect + BOOL）。用于自绘窗口缩放的逐帧落地
    /// （win_zoom.rs）：`display:YES` 让每步 frame 立刻重绘，和 AppKit 自己
    /// 动画的节奏一致；单个 CGRect 参数的 `msg_rect`（`setFrame:`）已在上方。
    pub unsafe fn msg_rect_bool(obj: *mut c_void, s: &str, r: CGRect, flag: bool) {
        let f: extern "C" fn(*mut c_void, *mut c_void, CGRect, bool) =
            std::mem::transmute(objc_msgSend as *const ());
        f(obj, sel(s), r, flag)
    }

    /// 两个 CGFloat 参数（`-setFrameOrigin:` 的 NSPoint 是两个 double）。
    /// x86_64（SSE 寄存器）与 arm64（d0/d1）都按两个独立浮点参数传，和两个
    /// `f64` 形参的 C ABI 一致。
    pub unsafe fn msg_2f(obj: *mut c_void, s: &str, a: f64, b: f64) {
        let f: extern "C" fn(*mut c_void, *mut c_void, f64, f64) =
            std::mem::transmute(objc_msgSend as *const ());
        f(obj, sel(s), a, b)
    }

    /// 取 BOOL 型返回值（`-isHidden` / `-isFlipped` 这类）。
    ///
    /// 注意：ObjC 的 BOOL 是 signed char（1 字节），Rust 的 `bool` 也是 1 字节，
    /// 但**只有 0/1 两个值算合法**。AppKit 的 getter 只会返回 YES/NO，所以直接
    /// transmute 成 bool 是安全的；这也是 objc2 之外最常见的写法。
    pub unsafe fn msg_bool_get(obj: *mut c_void, s: &str) -> bool {
        let f: extern "C" fn(*mut c_void, *mut c_void) -> bool =
            std::mem::transmute(objc_msgSend as *const ());
        f(obj, sel(s))
    }

    /// 取 CGRect 型返回值（`-frame` / `-bounds`）。
    ///
    /// x86_64 的 ABI 与 arm64 不同：CGRect 是 32 字节，超过 16 字节的结构体返回值
    /// 在 x86_64 Darwin 上必须走 `objc_msgSend_stret`（隐式第一参数是指向返回区的
    /// 指针）。arm64 直接按值返回。写错这一处不会报错，只会读到垃圾坐标 —— 所以
    /// 按架构分开写，而不是赌本机是哪个。
    #[cfg(target_arch = "x86_64")]
    pub unsafe fn msg_rect_get(obj: *mut c_void, s: &str) -> CGRect {
        extern "C" {
            fn objc_msgSend_stret();
        }
        let mut r = CGRect::default();
        let f: extern "C" fn(*mut CGRect, *mut c_void, *mut c_void) =
            std::mem::transmute(objc_msgSend_stret as *const ());
        f(&mut r, obj, sel(s));
        r
    }

    #[cfg(not(target_arch = "x86_64"))]
    pub unsafe fn msg_rect_get(obj: *mut c_void, s: &str) -> CGRect {
        let f: extern "C" fn(*mut c_void, *mut c_void) -> CGRect =
            std::mem::transmute(objc_msgSend as *const ());
        f(obj, sel(s))
    }

    /// `-addSubview:positioned:relativeTo:`（NSWindowOrderingMode: Above=1 / Below=-1）
    pub unsafe fn msg_insert(obj: *mut c_void, s: &str, child: *mut c_void, mode: isize, rel: *mut c_void) {
        let f: extern "C" fn(*mut c_void, *mut c_void, *mut c_void, isize, *mut c_void) =
            std::mem::transmute(objc_msgSend as *const ());
        f(obj, sel(s), child, mode, rel)
    }

    pub unsafe fn nsstring(s: &str) -> *mut c_void {
        let c = CString::new(s).unwrap();
        // +[NSString stringWithUTF8String:]
        let cls = class("NSString");
        let f: extern "C" fn(*mut c_void, *mut c_void, *const c_char) -> *mut c_void =
            std::mem::transmute(objc_msgSend as *const ());
        f(cls, sel("stringWithUTF8String:"), c.as_ptr())
    }

    /// 取 NSString 型属性并转成 Rust String（`-[NSMenuItem title]` 这类）。
    pub unsafe fn msg_str_get(obj: *mut c_void, s: &str) -> String {
        let ns = msg_0(obj, s);
        if ns.is_null() {
            return String::new();
        }
        let p = msg_0(ns, "UTF8String") as *const c_char;
        if p.is_null() {
            return String::new();
        }
        std::ffi::CStr::from_ptr(p).to_string_lossy().into_owned()
    }
}

/// 窗口是否落在某块屏幕的可见区里；不在就挪回主屏中间。
///
/// 为什么需要：Tauri 2 不像 Swift 版那样 `setFrameUsingName` + 自己校验，
/// 多显示器拔插之后窗口可能整块跑到已消失的坐标上（本机实测过
/// `(-1920, -155)` 这种一半在屏幕外的位置）。用户看到的直接后果是
/// **「应用起来了、有声音、窗口找不到」**，而它跟播放内核一点关系都没有。
///
/// 判据用「窗口中心点是否落在某块屏的 visibleFrame 内」，比算交集简单，
/// 也不会因为 dock/菜单栏遮挡而误判。必须在主线程调用。
#[cfg(target_os = "macos")]
pub fn ensure_window_visible(ns_window: *mut c_void) -> String {
    use sys::*;
    if ns_window.is_null() {
        return "窗口为空".into();
    }
    unsafe {
        let f = msg_rect_get(ns_window, "frame");
        let cx = f.origin.x + f.size.width / 2.0;
        let cy = f.origin.y + f.size.height / 2.0;
        let screens = msg_0(class("NSScreen"), "screens");
        if screens.is_null() {
            return "取不到屏幕列表".into();
        }
        let n = msg_usize(screens, "count");
        let mut inside = false;
        for i in 0..n {
            let s = msg_usize_obj(screens, "objectAtIndex:", i);
            if s.is_null() {
                continue;
            }
            let v = msg_rect_get(s, "visibleFrame");
            if cx >= v.origin.x && cx <= v.origin.x + v.size.width
                && cy >= v.origin.y && cy <= v.origin.y + v.size.height
            {
                inside = true;
                break;
            }
        }
        if inside {
            return format!("窗口中心 ({cx:.0},{cy:.0}) 在可见区内");
        }
        // 不在任何屏内：挂到主屏正中。`-center` 是 AppKit 的标准做法，
        // 它自己处理标题栏高度与 visibleFrame 的差别。
        msg_0(ns_window, "center");
        let nf = msg_rect_get(ns_window, "frame");
        format!(
            "窗口原本在 ({:.0},{:.0})，不在任何屏幕可见区内 → 已居中到 ({:.0},{:.0})",
            f.origin.x, f.origin.y, nf.origin.x, nf.origin.y
        )
    }
}

#[cfg(not(target_os = "macos"))]
pub fn ensure_window_visible(_ns_window: *mut c_void) -> String {
    "非 macOS 平台".into()
}


// 这里原来有个 describe_view_tree()：把 contentView 的子树打成 `类名[tag] frame`，
// 用来判定"材质到底有没有进窗口"。2026-12-14 晚整套毛玻璃被移除（用户：难看，还原），
// 它再没有调用点，删掉以免留一个只吃警告的死函数。
//
// 手法记在这里，将来要用再抄回来：set_effects 返回 Ok 证明不了任何事 ——
// Tauri 对 apply_vibrancy 的返回值直接丢弃，而本程序没装 logger；唯一可信的判据是
// 视图树里有没有 NSGlassEffectView / NSVisualEffectView。

#[cfg(not(target_os = "macos"))]
pub fn describe_view_tree(_ns_window: *mut c_void) -> String {
    "非 macOS 平台".into()
}

/// 把整条标题栏连同三枚红绿灯往下挪 `dy` 点，与网页顶栏对齐（P2，2026-12-14 从 Swift 版移植）。
///
/// 为什么必须挪**整条 NSTitlebarView**而不是三枚按钮自己：
/// 按钮高 16pt，下移 12 后 `origin.y` 变 -5，底部 5pt 落在父视图 bounds 之外，
/// 而 AppKit 的 hitTest 对 bounds 外一律不命中 —— 那 5pt 会变成点不动的死区
/// （Swift 版当时用探针 B 方案实测过就是这个结果）。titlebar view 自己不裁子视图
/// （`masksToBounds = false`），挪它按钮就完整留在 bounds 内、热区完整。
///
/// 写**绝对值**而不是 `-= dy`：进出全屏、改窗口尺寸时系统会把标题栏归位成 0，
/// 所以每次事件都重摆一次。调十次和调一次结果相同（幂等）—— 这一点很重要，
/// 因为 Resized 事件一次拖动会来几十下。
///
/// 偏移量的由来（Swift 版实测，1280×840）：`.fullSizeContentView` 下标题栏高 28，
/// 三枚按钮 frame = (x, 6, 14, 16)，灯心距窗口顶 14px；而 `.topbar` 高 52、
/// 搜索胶囊垂直居中 → 胶囊中心距顶 26px。差 12px。
///
/// 返回一行读数给调用方落盘：挪没挪、挪到哪。这类"看起来没生效"的改动，
/// 没有读数就只能靠肉眼猜。
#[cfg(target_os = "macos")]
pub fn lower_traffic_lights(ns_window: *mut c_void, dy: f64) -> String {
    use sys::*;
    if ns_window.is_null() {
        return "窗口为空".into();
    }
    /// NSWindowStyleMaskFullScreen = 1 << 14
    const MASK_FULL_SCREEN: usize = 1 << 14;
    unsafe {
        if msg_usize(ns_window, "styleMask") & MASK_FULL_SCREEN != 0 {
            return "全屏中，交给系统排".into();
        }
        // 0 = NSWindowCloseButton。三枚按钮同属一个 NSTitlebarView，拿哪枚都能到。
        let btn = msg_usize_obj(ns_window, "standardWindowButton:", 0);
        if btn.is_null() {
            return "没有关闭按钮（不是 titled 窗口？）".into();
        }
        let bar = msg_0(btn, "superview");
        if bar.is_null() {
            return "按钮没有父视图".into();
        }
        let container = msg_0(bar, "superview");
        if container.is_null() {
            return "标题栏没有父视图".into();
        }
        let box_h = msg_rect_get(container, "bounds").size.height;
        // orderFront 那一刻标题栏还没 layout，容器高是 0 —— 此时算出来是负值，
        // 强行 setFrame 会把按钮塞到窗口外。直接返回，等下一次事件再来。
        if box_h <= 0.0 {
            return format!("标题栏还没布局（容器高 {box_h:.0}），等下一次");
        }
        let mut f = msg_rect_get(bar, "frame");
        let y = box_h - f.size.height - dy;
        if (f.origin.y - y).abs() < 0.5 {
            return format!("红绿灯已在位（y={:.0}）", f.origin.y);
        }
        let before = f.origin.y;
        f.origin.y = y;
        msg_rect(bar, "setFrame:", f);
        format!("红绿灯下移 {dy:.0}pt：标题栏 y {before:.0} → {y:.0}（容器高 {box_h:.0}）")
    }
}

#[cfg(not(target_os = "macos"))]
pub fn lower_traffic_lights(_ns_window: *mut c_void, _dy: f64) -> String {
    "非 macOS 平台".into()
}


pub struct MpvView {
    /// 视频视图（mpv 帧上屏的地方）。
    #[cfg(target_os = "macos")]
    raw: *mut c_void,
    /// 不透明底板（切台镂空兜底，防止透出桌面）。
    ///
    /// 【2026-12-15 模块化】以前它是 attach 里的局部变量、靠 autoresizingMask 跟手，
    /// 视频却关了 mask 走 apply——两层跟随策略不一致，这就是"黑块先放大"的根源。
    /// 现在由 MpvView 持有，和视频一起由 `apply_geometry` 在同一次提交里落地。
    #[cfg(target_os = "macos")]
    plate: *mut c_void,
    #[cfg(windows)]
    inner: super::view_win::WinView,
    #[cfg(all(not(target_os = "macos"), not(windows)))]
    _priv: (),
}

unsafe impl Send for MpvView {}
unsafe impl Sync for MpvView {}


/// 生成一张 1×1 的不透明纯色 CGImage，用于给底板图层当 `contents`。
///
/// 为什么底板不能只靠 `layer.backgroundColor`：2026-12-17 真机实测，透明窗口
/// （`transparent(true)` + 非不透明 NSWindow）里，底板与视频视图这两层 backing
/// layer 上设的 `backgroundColor` 都不会进入窗口的像素合成 —— 视频视图靠
/// `layer.contents`（视频帧）才有画面，底板只有 backgroundColor 等于不存在。
/// 于是视频按比例居中后，上下（或左右）留边的 letterbox 区在窗口里就是
/// alpha=0 的镂空，直接透出桌面（用户：「播放器上下方也是透明的，难看」）。
/// 反过来给底板 `contents` 塞一张 1×1 纯色图 + `contentsGravity=resize` 铺满，
/// 实测能稳定上屏：letterbox 区由底板兜住，视频视图的透明区永远是 #12151b 实底。
#[cfg(target_os = "macos")]
unsafe fn solid_image(r: u8, g: u8, b: u8) -> *mut c_void {
    use sys::*;
    let px: [u8; 4] = [r, g, b, 255];
    let data = CFDataCreate(std::ptr::null(), px.as_ptr(), 4);
    if data.is_null() {
        return std::ptr::null_mut();
    }
    let provider = CGDataProviderCreateWithCFData(data);
    CFRelease(data);
    if provider.is_null() {
        return std::ptr::null_mut();
    }
    let cs = CGColorSpaceCreateDeviceRGB();
    // premultipliedLast(1) + 默认字节序 = R,G,B,A
    let img = CGImageCreate(1, 1, 8, 32, 4, cs, 1, provider, std::ptr::null(), true, 0);
    CGDataProviderRelease(provider);
    CGColorSpaceRelease(cs);
    img
}

impl MpvView {
    /// 在宿主视图（窗口 contentView）里建视图，并插到 `below` 之下。
    ///
    /// `below` 就是 Wry 的 webview 视图：画面必须在网页层**下面**，
    /// 网页层是透明的（`drawsBackground=false` / `transparent:true`），
    /// 这样网页的按钮、字幕、提示都能压住画面。
    #[cfg(target_os = "macos")]
    pub fn attach(host: *mut c_void, below: *mut c_void) -> Option<MpvView> {
        use sys::*;
        if host.is_null() {
            return None;
        }
        unsafe {
            let cls = class("NSView");
            if cls.is_null() {
                return None;
            }
            // [[NSView alloc] initWithFrame:]
            let alloc = msg_0(cls, "alloc");
            let f: extern "C" fn(*mut c_void, *mut c_void, CGRect) -> *mut c_void =
                std::mem::transmute(objc_msgSend as *const ());
            let view = f(alloc, sel("initWithFrame:"), CGRect::new(0.0, 0.0, 960.0, 540.0));

            msg_bool(view, "setWantsLayer:", true);
            let layer = msg_0(view, "layer");
            if !layer.is_null() {
                // 未起播/失败时兜底纯黑，不会透出窗口底色
                let black = CGColorCreateGenericRGB(0.0, 0.0, 0.0, 1.0);
                msg_obj(layer, "setBackgroundColor:", black);
                CGColorRelease(black);
                // 直角（2026-12-14 用户反馈「播放器边角还是圆角，有点突兀」）。
                //
                // 这行原本是 `setCornerRadius: 12`，注释写的是「与网页 .screen 的圆角对齐」——
                // 那个前提早就没了：网页侧在 12-09 的沉浸化改造里把 .screen 的
                // border-radius 改成了 0（去圆角去投影，画面贴边全幅），只剩原生这一层还留着
                // 12pt。于是屏幕上看到的是「画面四角被削掉一块」，而它周围既不是同一层的
                // 圆角卡片、也不是窗口圆角 —— 就是一处没人对齐的残留。
                //
                // 保留 masksToBounds：它和圆角无关，作用是别让图层内容画到自己框外面
                // （画面比框大时 resizeAspect 已经留边，这层是最后一道保险）。
                msg_f64(layer, "setCornerRadius:", 0.0);
                msg_bool(layer, "setMasksToBounds:", true);
                // 画面比例：**不能用 resize**。
                //
                // `resize` 是把图片硬拉成 label 的框 —— 而我们交给图层的图是「视频自己的
                // 宽高比」（1920x1080），网页给 #screen 的框却不一定是 16:9（实测
                // 1019x728 ≈ 1.4:1，因为 .screen 在竖排布局里是 flex:1 撑满）。
                // 两者一拉，画面就被纵向压扁 —— 用户看到的「比例不对」就是这个。
                //
                // Swift 版没这问题不是因为它设了 resizeAspect，而是它按**视图尺寸**向
                // mpv 要帧（`bounds.width*scale`），由 mpv 自己按视频比例做黑边填充，
                // 出来的图本来就是「视图比例 + 内部黑边」，再 resize 也看不出来。
                //
                // 这里保持「按视频分辨率出帧」，改成让图层按比例适配：
                // 16:9 进 1.4:1 的框就上下留黑边，4:3 台则左右留边，任何比例都不会变形。
                msg_obj(layer, "setContentsGravity:", nsstring("resizeAspect"));
                msg_obj(layer, "setMinificationFilter:", nsstring("linear"));
                msg_obj(layer, "setMagnificationFilter:", nsstring("linear"));
            }
            msg_bool(view, "setHidden:", true);
            // ---- 这一行是「窗口缩放不跟手」的主修（2026-12-14 晚）----
            //
            // NSViewWidthSizable = 2 << 0、NSViewHeightSizable = 16 << 0，四边距都不带
            // flexible 位 → 「左右上下边距固定，中间宽高吸收」，恰好就是
            // `set_frame` / `apply_insets` 用的内缩量模型的语义。
            //
            // 有了它，contentView 一变尺寸，AppKit 就在**它自己的那一次 layout 里**
            // 把这块视图排好 —— 不经过网页、不经过 ipc、不经过主线程队列，也不受
            // 「网页这一帧量到的还是上一帧尺寸」的影响。窗口拖边框时画面和标题栏
            // 是同一帧落地的，这才是「丝滑」的来源。
            //
            // 仍然保留 JS → bridge → apply_insets 那条路：窗口尺寸不变而内缩量变了
            // （切沉浸、收侧栏、nowbar 出现、画中画归位）只有网页知道，autoresizing
            // 帮不上忙。两条路写的是同一个 frame，幂等。
            // 【2026-12-15 模块化 + 当日第二轮呈现同步】这里**不用** autoresizingMask：
            // 拖动窗口时视频的几何必须和网页层按**同一份已提交页面尺寸 C**换算
            // （见 apply_geometry 的 presentation），由 Geom 出口在 Resized 同一轮里
            // 和网页层的 transform 一起落地。交给 AppKit 自动排的话它只懂"实时窗口"，
            // 又会和网页层错开坐标系。静止态下两者算出来是同一个 frame。
            msg_void_usize(view, "setAutoresizingMask:", 0);
            // 诊断窗口：/tmp/kt-view-on-top 存在时把画面视图插到网页**上面**。
            // 用来一条命令分清「网页层不透明，压住了画面」和「画面本身没上去」：
            //   插到上面后看得见 → 是网页层不透明（WKWebView 的 drawsBackground 没关掉）
            //   插到上面后还是黑 → 画面确实没进图层
            let on_top = std::path::Path::new("/tmp/kt-view-on-top").exists();
            if on_top {
                // Above = 1
                msg_insert(host, "addSubview:positioned:relativeTo:", view, 1, below);
            } else {
                // positioned: Below(-1) relativeTo: webview
                msg_insert(host, "addSubview:positioned:relativeTo:", view, -1, below);
            }
            let _ = on_top;

            // ---- 不透明底板（2026-12-15，用户「切台的时候镂空显示应用后面的内容」）----
            //
            // 这条链上每一层都是**刻意透明**的：
            //   窗口 `.transparent(true)`（main.rs）→ webview `drawsBackground=false`
            //   → 影院布局下 `#screen` 的 background-color 实测就是 `rgba(0,0,0,0)`
            // 目的只有一个：让垫在最底下的 mpv 视频层从网页的透明区透出来。
            //
            // 代价是「任何一层缺席 = 用户直接看到桌面壁纸」。而缺席不是异常路径：
            // `set_hidden(true)` 在**切台失败 / 放完 / 首帧未到**都会走（见 mpv/mod.rs
            // 的 end-file 分支，`action != Silent` 才隐藏）。央视频中继 403 那阵子，
            // 每一次切台都必然走一遍 —— 屏幕上就是「原来那张画面被抠掉，露出桌面」。
            //
            // 底板是这条链的最后一道保险：比视频视图更底、比窗口更上，不参与任何显隐
            // 逻辑，所以不可能「忘记显示」。黑色是它唯一的职责，不是装饰。
            //
            // 为什么是 #12151b 而不是纯黑：影院带子（`--kt-rail-2` = #000000a6）与暗色
            // 侧栏都是这个色系，切台那一瞬不会看到一块比周围更黑的方块。
            //
            // ⚠️ 插入顺序不能反：必须**先**把视频视图放好，再把底板插到它下面。
            // 反过来（先插底板，再插视频到 webview 下方）会让底板停在 webview 与
            // 视频之间，把画面整个盖住 —— 现象是「画面全黑，声音正常」。
            let alloc2 = msg_0(cls, "alloc");
            // ⚠️ 初始 frame **必须**取 host 的 bounds，不能像上面视频视图那样写 960×540。
            // 视频视图有人管：`apply_rect` / `apply_insets` 每次都会按网页报的点位重设
            // frame，960×540 只是它出生时的临时值。底板没人管（它不参与任何布局同步，
            // 就是为了"不可能忘记显示"），而 `setAutoresizingMask` 只在 **superview
            // 尺寸变化时**重算 —— 如果 attach 时 contentView 已经是 1700×980，
            // 之后不再变，960×540 就会一直停在左上角，剩下一大块照样透桌面。
            let host_bounds = msg_rect_get(host, "bounds");
            let plate = f(alloc2, sel("initWithFrame:"), host_bounds);
            if !plate.is_null() {
                msg_bool(plate, "setWantsLayer:", true);
                let pl = msg_0(plate, "layer");
                if !pl.is_null() {
                    // 18/255, 21/255, 27/255
                    let dark = CGColorCreateGenericRGB(0.0706, 0.0824, 0.1059, 1.0);
                    msg_obj(pl, "setBackgroundColor:", dark);
                    CGColorRelease(dark);
                    // 真正让底板"显形"的是 contents（见 solid_image 的说明）：
                    // 1×1 的 #12151b 图按 resize 铺满整窗，letterbox 区由它兜底。
                    let solid = solid_image(18, 21, 27);
                    if !solid.is_null() {
                        let ct = class("CATransaction");
                        if !ct.is_null() {
                            msg_void(ct, "begin");
                            msg_void_bool(ct, "setDisableActions:", true);
                        }
                        msg_obj(pl, "setContents:", solid);
                        msg_obj(pl, "setContentsGravity:", nsstring("resize"));
                        if !ct.is_null() {
                            msg_void(ct, "commit");
                        }
                        CGImageRelease(solid);
                    }
                }
                // 【2026-12-15 模块化】底板不再靠 autoresizingMask 跟手。
                // 以前底板 mask=2|16（AppKit 当帧排位）而视频 mask=0（走 apply），
                // 放大窗口时底板先到、视频慢一帧 → 用户看到黑块先长大。
                // 现在两层 mask 都关，统一由 apply_geometry 落地（同帧、同参数）。
                msg_void_usize(plate, "setAutoresizingMask:", 0);
                msg_insert(host, "addSubview:positioned:relativeTo:", plate, -1, view);
            }

            Some(MpvView { raw: view, plate })
        }
    }

    #[cfg(windows)]
    pub fn attach(host: *mut c_void, _below: *mut c_void) -> Option<MpvView> {
        super::view_win::WinView::attach(host, _below).map(|inner| MpvView { inner })
    }

    #[cfg(all(not(target_os = "macos"), not(windows)))]
    pub fn attach(_host: *mut c_void, _below: *mut c_void) -> Option<MpvView> {
        None
    }

    /// Windows：mpv 的 `wid` 要的子窗口句柄（十进制）。没有窗口时返回 0。
    #[cfg(windows)]
    pub fn host_hwnd(&self) -> isize {
        self.inner.host_hwnd()
    }

    /// 位置同步：网页报的是**四边内缩量**（相对网页视口，左上原点，CSS px），
    /// 这里换算成绝对 frame 再翻成 AppKit 坐标。
    ///
    /// ## 为什么是内缩量而不是绝对 x/y/w/h（2026-12-14 晚）
    ///
    /// 用户报：「软件界面放大缩小的时候，播放画面的放大缩小和整体软件界面衔接
    /// 不流畅，不丝滑」。查下来不是某一跳慢，而是**整条链路都是异步的**：
    ///
    /// ```text
    /// getBoundingClientRect   网页，每帧都算
    ///   → postMessage         跨进程 + JSON 序列化
    ///   → bridge "rect" 分支   落在异步运行时线程
    ///   → run_on_main_thread  再排一次队到主线程
    ///   → set_frame           真正 setFrame:
    /// ```
    ///
    /// 拖窗口边框时网页每帧都在报新矩形，原生每帧都在追**上一帧**的位置 ——
    /// 画面永远慢半拍。再叠上原来 `>1.0` 的阈值把亚像素变化一并丢掉，
    /// 原生视图就等于一格一格跳，肉眼就是「画面拖着界面跑」。
    ///
    /// 换成内缩量之后三件事同时成立：
    ///
    /// 1. **窗口单纯变大变小时内缩量不变** —— 网页一条消息都不用发（原来一次
    ///    拖动是几十上百条 postMessage）。
    /// 2. **落地时现量宿主尺寸**，所以哪怕收到的是一条上一帧的消息，算出来的也是
    ///    当前尺寸下的正确答案 —— 「追帧」从根上没有了。
    /// 3. 内缩量恰好等于 `autoresizingMask` 的语义（四边距固定、宽高吸收），
    ///    于是可以在 `attach()` 里直接交给 AppKit：窗口 resize 时它自己在同一次
    ///    layout 里排好，零跨进程、零排队。这条路是「跟手」的主要来源，
    ///    本函数是**布局形状变了**（切沉浸 / 收侧栏 / nowbar 出现 / 画中画归位）
    ///    时的精确校正。两条路写的是同一个 frame，幂等。
    ///
    /// ## 一条必须留着的历史坑
    ///
    /// ⚠️ **「有声音没画面」的根因**（2026-12-13 第二次报障后才挖出来）：
    /// 移植时把 Swift 版「从 `host.bounds.height` 现量宿主高度」改成了「让网页把
    /// 宿主高度一起传上来」。但网页从头到尾**没有传过**这个字段，`bridge.rs` 的
    /// `f()` 取不到就默认 **0.0**，于是 `flipped_y = 0 - 60 - 600 = -660`，
    /// 视图被摆到内容视图下方（整块在可视区外）—— mpv 解码、出帧、塞 layer
    /// 全都正常，音频也在走，但屏幕上什么都没有，日志一行不报。
    ///
    /// 所以：**宿主几何永远由原生现量**，网页给的只做兜底。
    /// 网页也量不准 —— CSS px 不等于 AppKit 点（HiDPI），窗口缩放时两边还有时差。
    ///
    /// 返回「几何确实变了」——调用方据此决定要不要落一行日志。
    ///
    /// `presentation` = `Some((cw, ch))`：网页层此刻正被「呈现同步」按
    /// `窗口 / 已提交页面 = (host_w/cw, host_h/ch)` 的缩放比拉着（见 `web_stretch.rs`）。
    /// 屏幕上的透明洞（#screen）此刻位于「内缩量 × 缩放比」的位置 —— 视频必须落在**同一个
    /// 已提交坐标系（cw×ch）**里换算出来的内缩量上，才能和那层被拉伸的网页严丝合缝：
    ///
    /// ```text
    /// l' = l·sx            t' = t·sy
    /// r' = host_w - (cw - r)·sx     b' = host_h - (ch - b)·sy
    /// ```
    ///
    /// `None` = 没有被拉伸（静止 / 已对齐 / 补偿关闭）：按实时窗口尺寸直接用内缩量。
    ///
    /// 这一版把「慢一帧 + overscan」（右/上外扩 16pt）撤掉了：那时原生按实时尺寸摆、
    /// 网页层按旧尺寸摆，两边坐标系不同才需要外扩遮缝；现在两边共用同一份已提交尺寸 C
    /// （网页提交一变，`web_stretch::tick_main` 会立刻叫这里按新 C 重算），所以只在
    /// `presentation` 生效时留 `SEAM` 一点亚像素余量，静止时不带任何外扩。
    ///
    /// 返回是否真的动了 frame（供日志判断）。
    #[cfg(target_os = "macos")]
    pub fn apply_geometry(
        &self,
        l: f64,
        t: f64,
        right: f64,
        b: f64,
        fallback_host_w: f64,
        fallback_host_h: f64,
        presentation: Option<(f64, f64)>,
    ) -> bool {
        use sys::*;
        unsafe {
            let host = msg_0(self.raw, "superview");
            let (host_w, host_h, flipped) = if !host.is_null() {
                let bd = msg_rect_get(host, "bounds");
                (bd.size.width, bd.size.height, msg_bool_get(host, "isFlipped"))
            } else {
                (fallback_host_w, fallback_host_h, false)
            };
            if host_w <= 0.0 || host_h <= 0.0 {
                return false;
            }
            // 被拉伸的网页：把「已提交页面（cw×ch）」坐标系下的内缩量换算到当前窗口坐标系。
            let (l, t, right, b) = match presentation
                .and_then(|c| stretched_insets(l, t, right, b, c, (host_w, host_h)))
            {
                Some(v) => v,
                None => (l, t, right, b),
            };
            let w0 = host_w - l - right;
            let h0 = host_h - t - b;
            if w0 <= 0.0 || h0 <= 0.0 {
                return false;
            }
            let w = w0;
            let h = h0;
            let y = flip_y(host_h, t, h0, flipped);

            // 一个事务包住两层：AppKit 在同一个 render 树更新里提交，不会一先一后。
            let ct = class("CATransaction");
            if !ct.is_null() {
                msg_void(ct, "begin");
                msg_void_bool(ct, "setDisableActions:", true);
            }
            // 底板：始终铺满宿主（0,0,host_w,host_h），与内缩量无关。
            let plate_moved = if self.plate.is_null() {
                false
            } else {
                let old = msg_rect_get(self.plate, "frame");
                let moved = (old.size.width - host_w).abs() > 0.5
                    || (old.size.height - host_h).abs() > 0.5
                    || old.origin.x.abs() > 0.5
                    || old.origin.y.abs() > 0.5;
                if moved {
                    msg_rect(self.plate, "setFrame:", CGRect::new(0.0, 0.0, host_w, host_h));
                }
                moved
            };
            // 视频：按（必要时换算过的）内缩量，走原有去重（0.5pt 阈值）。
            let video_moved = self.set_frame_pts_inner(l, y, w, h);
            if !ct.is_null() {
                msg_void(ct, "commit");
            }
            plate_moved || video_moved
        }
    }

    /// 画中画窗口缩放用：铺满整个宿主（画中画没有内缩量模型）。
    #[cfg(target_os = "macos")]
    pub fn fit_host(&self) -> bool {
        use sys::*;
        unsafe {
            let host = msg_0(self.raw, "superview");
            if host.is_null() {
                return false;
            }
            let b = msg_rect_get(host, "bounds");
            if b.size.width <= 0.0 || b.size.height <= 0.0 {
                return false;
            }
            self.set_frame_pts(b.origin.x, b.origin.y, b.size.width, b.size.height)
        }
    }

    #[cfg(windows)]
    pub fn fit_host(&self) -> bool {
        self.inner.fit_host()
    }

    #[cfg(all(not(target_os = "macos"), not(windows)))]
    pub fn fit_host(&self) -> bool {
        false
    }

    /// 非 macOS：没有原生视图可摆（`set_pixels` 也是空操作），几何同步恒为「没动」。
    #[cfg(all(not(target_os = "macos"), not(windows)))]
    pub fn apply_geometry(
        &self,
        _l: f64,
        _t: f64,
        _right: f64,
        _b: f64,
        _fallback_host_w: f64,
        _fallback_host_h: f64,
        _presentation: Option<(f64, f64)>,
    ) -> bool {
        false
    }

    /// Windows：网页报的 CSS px 内缩量 × DPI → 子窗口物理矩形，落地即返回 true。
    #[cfg(windows)]
    pub fn apply_geometry(
        &self,
        l: f64,
        t: f64,
        right: f64,
        b: f64,
        fallback_host_w: f64,
        fallback_host_h: f64,
        presentation: Option<(f64, f64)>,
    ) -> bool {
        self.inner.apply_geometry(l, t, right, b, fallback_host_w, fallback_host_h, presentation)
    }

    /// 已经是 AppKit 坐标的绝对 frame：比对 + 落地。
    ///
    /// 阈值从 1.0 降到 0.5（2026-12-14 晚）：原来丢掉亚像素变化，是为了压日志噪声
    /// （`>1.0` 判 moved，一动就落一行）。现在去重判据在 **JS 侧**
    /// （`10a-video-geometry.js` 按整数内缩量比对，跨桥消息带 epoch），这里的日志量
    /// 早就不是问题了，再丢亚像素只会让描边在连续缩放里抖一下。
    #[cfg(target_os = "macos")]
    fn set_frame_pts(&self, x: f64, fy: f64, w: f64, h: f64) -> bool {
        // 单独落地（fit_host / reattach 用）：自己开一个事务关隐式动画。
        use sys::*;
        unsafe {
            let ct = class("CATransaction");
            if !ct.is_null() {
                msg_void(ct, "begin");
                msg_void_bool(ct, "setDisableActions:", true);
            }
            let moved = self.set_frame_pts_inner(x, fy, w, h);
            if !ct.is_null() {
                msg_void(ct, "commit");
            }
            moved
        }
    }

    /// 只做「比对 + setFrame:」，**不**开 CATransaction。
    /// 供 apply_geometry 在它自己那个事务里调用（两层共用一个事务）。
    #[cfg(target_os = "macos")]
    fn set_frame_pts_inner(&self, x: f64, fy: f64, w: f64, h: f64) -> bool {
        use sys::*;
        unsafe {
            let old = msg_rect_get(self.raw, "frame");
            let moved = (old.origin.x - x).abs() > 0.5
                || (old.origin.y - fy).abs() > 0.5
                || (old.size.width - w).abs() > 0.5
                || (old.size.height - h).abs() > 0.5;
            if moved {
                msg_rect(self.raw, "setFrame:", CGRect::new(x, fy, w, h));
            }
            moved
        }
    }

    #[cfg(target_os = "macos")]
    pub fn set_hidden(&self, hidden: bool) {
        unsafe { sys::msg_bool(self.raw, "setHidden:", hidden) }
    }

    /// 把画面视图搬到另一个宿主（画中画 / 归还主窗口）。
    ///
    /// 这就是 PiP 的全部原生工作量。Swift 版做的是同一件事，`main.swift:738` 的注释
    /// 写得很清楚：`contentHost` 是「播放视图在主窗口的宿主容器（PiP 归还时要挂回去）」。
    ///
    /// 三条约束，每条都对应一个已经踩过的坏形态：
    ///
    /// 1. **先 `removeFromSuperview`**。NSView 只允许一个 superview，直接 addSubview
    ///    到新宿主虽然也会自动摘掉旧的，但旧宿主的 subviews 里会短暂留一个悬空引用。
    ///    显式摘掉更安全，也让「搬家」这个语义在代码里看得见。
    /// 2. **压到最底层，而不是 `positioned:below relativeTo:webview`**。pip 窗口刚
    ///    build 出来时 wry 的 webview 可能还没进视图树，`split_host_and_webview`
    ///    会取到 null，此时 below 没有对象可选。`sendSubviewToBack` 与加入顺序无关。
    /// 3. **frame 铺满新宿主**。`set_frame` 是按 `superview.bounds` **现量**坐标系算的
    ///    （见上面那段长注释），搬家后若沿用旧 frame，视图会落到窗口外面 ——
    ///    症状正是「有声音没画面」，而且日志一行不报。
    #[cfg(target_os = "macos")]
    pub fn reattach(&self, host: *mut c_void, below: *mut c_void) -> bool {
        use sys::*;
        if host.is_null() || self.raw.is_null() {
            return false;
        }
        unsafe {
            msg_void(self.raw, "removeFromSuperview");
            if below.is_null() {
                msg_obj(host, "addSubview:", self.raw);
            } else {
                msg_insert(host, "addSubview:positioned:relativeTo:", self.raw, -1, below);
            }
            let b = msg_rect_get(host, "bounds");
            if b.size.width > 0.0 && b.size.height > 0.0 {
                // 走 set_frame_pts 而不是裸 setFrame:：搬家后立刻铺满新宿主，
                // 同样要关掉隐式动画，否则画中画小窗第一帧会「长」出来。
                self.set_frame_pts(b.origin.x, b.origin.y, b.size.width, b.size.height);
            }
            msg_bool(self.raw, "setHidden:", false);
        }
        true
    }

    #[cfg(all(not(target_os = "macos"), not(windows)))]
    pub fn reattach(&self, _host: *mut c_void, _below: *mut c_void) -> bool {
        false
    }

    /// Windows：跟随目标（主窗口/画中画）动了、换 z 序了 → 宿主重新贴到它正下方。
    /// 由 `win_shell.rs` 的窗口过程在移动/缩放/激活/还原时调用（主线程）。
    #[cfg(windows)]
    pub fn sync(&self) -> bool {
        self.inner.sync()
    }

    /// Windows：预览栏实时镜像落位（DWM 缩略图，见 view_win.rs 的「预览栏实时镜像」）。
    /// 返回 true 只在镜像窗摆好且缩略图生效时 —— 网页据此决定要不要挖透明洞。
    #[cfg(windows)]
    pub fn mirror_place(&self, l: f64, t: f64, right: f64, b: f64, vw: f64, vh: f64) -> bool {
        self.inner.mirror_place(l, t, right, b, vw, vh)
    }

    /// 非 Windows（mac 的镜像在另一套实现里，本分支没合并）：恒 false，网页回退台标卡。
    #[cfg(not(windows))]
    pub fn mirror_place(&self, _l: f64, _t: f64, _right: f64, _b: f64, _vw: f64, _vh: f64) -> bool {
        false
    }

    /// Windows：收起预览栏镜像（幂等）。
    #[cfg(windows)]
    pub fn mirror_hide(&self) {
        self.inner.mirror_hide()
    }

    #[cfg(not(windows))]
    pub fn mirror_hide(&self) {}

    /// Windows：换跟随目标（画中画 / 回主窗口）。纯 Win32 `SetWindowPos`，可在任意线程调，
    /// 实际调用点都在主线程（画中画建/关窗口与窗口过程 `sync`）。
    #[cfg(windows)]
    pub fn retarget(&self, target: usize, pip: bool) -> bool {
        self.inner.set_target(target as isize, pip)
    }

    /// Windows：宿主当前跟随哪个顶层窗口（HWND 数值）。`win_poster.rs` 用它判断
    /// 画面是不是在主窗口里（进画中画后宿主跟随 pip 窗口，主窗口没有画面洞）。
    #[cfg(windows)]
    pub fn target_hwnd(&self) -> usize {
        self.inner.target_hwnd()
    }

    /// Windows：画面宿主此刻是否已经回到屏上（`win_poster.rs` 据此决定还原过渡期
    /// 何时撤下海报）。
    #[cfg(windows)]
    pub fn host_live(&self) -> bool {
        self.inner.host_live()
    }

    #[cfg(all(not(target_os = "macos"), not(windows)))]
    pub fn set_hidden(&self, _hidden: bool) {}

    /// Windows：首帧前 / 流结束后隐藏子窗口，首帧时显示并再压到底。
    #[cfg(windows)]
    pub fn set_hidden(&self, hidden: bool) {
        self.inner.set_hidden(hidden)
    }

    /// 一次性自述：视图到底可不可见、有没有 layer、在不在宿主可视区内、多大。
    ///
    /// 为什么需要：`set_pixels` 遇到「没有 layer」是**静默返回**的，界面上就是
    /// 「有声音没画面」，日志里一行都没有（2026-12-13 用户连着报了两次）。宁可在
    /// 首帧那一刻把这几件事写进 tick.log，也不要再靠猜。
    ///
    /// `onscreen` 那一项是重点：视图存在、有 layer、也不 hidden，但矩形整体落在
    /// 宿主 bounds 之外时，界面照样什么都没有 —— 这正是 2026-12-13 的实际故障。
    #[cfg(target_os = "macos")]
    pub fn debug_state(&self) -> String {
        use sys::*;
        unsafe {
            let hidden = msg_bool_get(self.raw, "isHidden");
            let layer = msg_0(self.raw, "layer");
            let win = msg_0(self.raw, "window");
            let sup = msg_0(self.raw, "superview");
            let f = msg_rect_get(self.raw, "frame");
            let hb = if sup.is_null() {
                CGRect::new(0.0, 0.0, 0.0, 0.0)
            } else {
                msg_rect_get(sup, "bounds")
            };
            let inter_w = (f.origin.x + f.size.width).min(hb.size.width) - f.origin.x.max(0.0);
            let inter_h = (f.origin.y + f.size.height).min(hb.size.height) - f.origin.y.max(0.0);
            let onscreen = inter_w > 1.0 && inter_h > 1.0;
            // autoresizingMask 一起报：它是「窗口缩放跟手」的唯一依据（AppKit 按掩码
            // 在 resize 里自动重排）。这里读不到 18 就说明 `attach()` 那行没生效 ——
            // 那种情况下画面并不会错，只会慢半拍，光看截图发现不了。
            let mask = msg_usize(self.raw, "autoresizingMask");
            format!(
                "hidden={hidden} layer={} window={} superview={} frame=({:.0},{:.0} {:.0}x{:.0}) host={:.0}x{:.0} mask={mask} onscreen={}",
                if layer.is_null() { "null" } else { "ok" },
                if win.is_null() { "null" } else { "ok" },
                if sup.is_null() { "null" } else { "ok" },
                f.origin.x,
                f.origin.y,
                f.size.width,
                f.size.height,
                hb.size.width,
                hb.size.height,
                if onscreen { "yes" } else { "NO" }
            )
        }
    }

    #[cfg(windows)]
    pub fn debug_state(&self) -> String {
        self.inner.debug_state()
    }

    #[cfg(all(not(target_os = "macos"), not(windows)))]
    pub fn debug_state(&self) -> String {
        "（非 macOS 平台无原生视图）".into()
    }

    /// 把窗口内容（含 mpv 图层）渲成一张 PNG。
    ///
    /// 为什么要有这个：本轮「有声音没画面」排查里，外部截图完全不可信 ——
    /// 窗口在多显示器拼接的负坐标区、screencapture 拿回来的还是缓存帧。既然看不见，
    /// 就让应用自己把**它认为已经上屏的东西**画出来。看这张图就能分清两类故障：
    ///   · 图里有画面 → 管线是通的，问题在窗口没被用户看见（被遮/在别的屏/别的桌面）
    ///   · 图里是黑的 → 画面确实没上屏，继续查 layer.contents 与几何
    ///
    /// 走 `CALayer.renderInContext:` 而不是 `cacheDisplayInRect:toBitmapImageRep:`：
    /// 后者走 NSView 的 drawRect，而我们这帧视频是塞在 `layer.contents` 里的图像，
    /// drawRect 一个像素都不会画（这也是很多人截出来全黑的原因）。
    ///
    /// 必须在主线程调用。
    #[cfg(target_os = "macos")]
    pub fn snapshot_to(&self, path: &str) -> Result<String, String> {
        use sys::*;
        unsafe {
            let win = msg_0(self.raw, "window");
            if win.is_null() {
                return Err("NEMO-MPV-106 窗口不在（视图没挂上）".into());
            }
            let content = msg_0(win, "contentView");
            if content.is_null() {
                return Err("NEMO-MPV-106 没有 contentView".into());
            }
            let layer = msg_0(content, "layer");
            if layer.is_null() {
                return Err("NEMO-MPV-106 contentView 没有 layer".into());
            }
            let b = msg_rect_get(content, "bounds");
            let scale = msg_f64_get(win, "backingScaleFactor").max(1.0);
            let pw = (b.size.width * scale) as usize;
            let ph = (b.size.height * scale) as usize;
            if pw < 8 || ph < 8 {
                return Err(format!("NEMO-MPV-106 内容视图太小：{pw}x{ph}"));
            }
            let cs = CGColorSpaceCreateDeviceRGB();
            // premultipliedFirst + byteOrder32Little → 每像素 BGRA，macOS 的常规排布
            let ctx = CGBitmapContextCreate(
                std::ptr::null_mut(),
                pw,
                ph,
                8,
                pw * 4,
                cs,
                2 | (2 << 12),
            );
            if ctx.is_null() {
                CGColorSpaceRelease(cs);
                return Err("NEMO-MPV-106 建不出位图上下文".into());
            }
            CGContextScaleCTM(ctx, scale, scale);
            layer_render_in_context(layer, ctx);
            let img = CGBitmapContextCreateImage(ctx);
            let mut done = false;
            if !img.is_null() {
                let cpath = CString::new(path).unwrap();
                let url = CFURLCreateFromFileSystemRepresentation(
                    std::ptr::null(),
                    cpath.as_ptr() as *const u8,
                    cpath.as_bytes().len() as isize,
                    false,
                );
                let ty = CFStringCreateWithCString(
                    std::ptr::null(),
                    c"public.png".as_ptr(),
                    0x0800_0100, // kCFStringEncodingUTF8
                );
                if !url.is_null() && !ty.is_null() {
                    let dst = CGImageDestinationCreateWithURL(url, ty, 1, std::ptr::null_mut());
                    if !dst.is_null() {
                        CGImageDestinationAddImage(dst, img, std::ptr::null_mut());
                        done = CGImageDestinationFinalize(dst);
                        CFRelease(dst);
                    }
                }
                if !ty.is_null() {
                    CFRelease(ty);
                }
                if !url.is_null() {
                    CFRelease(url);
                }
                CGImageRelease(img);
            }
            CGContextRelease(ctx);
            CGColorSpaceRelease(cs);
            if done {
                Ok(format!("{pw}x{ph} → {path}"))
            } else {
                Err("NEMO-MPV-106 写 PNG 失败".into())
            }
        }
    }

    #[cfg(windows)]
    pub fn snapshot_to(&self, _path: &str) -> Result<String, String> {
        // Windows 版画面由 mpv 的子窗口自渲染，不经过我们的像素缓冲，没有「图层内容」
        // 可自拍。外部截图（PowerShell 的 PrintWindow / CopyFromScreen）见 tools/smoke/tauri-win.ps1。
        Err("Windows 版无视图自拍（画面由 mpv 子窗口直出）".into())
    }

    #[cfg(all(not(target_os = "macos"), not(windows)))]
    pub fn snapshot_to(&self, _path: &str) -> Result<String, String> {
        Err("NEMO-MPV-106 非 macOS 平台无原生视图".into())
    }

    /// 把一帧 RGB0 像素塞进 layer.contents。
    ///
    /// 每帧都新建 CGImage（CFData 复制一份字节，由 CoreFoundation 释放）：
    /// CALayer 按图像**对象身份**缓存纹理，复用同一块内存原地改写会让画面
    /// 冻在上一任频道的帧上（Swift 版实测）。多一次 8 MB 拷贝换正确性，值得。
    #[cfg(target_os = "macos")]
    pub fn set_pixels(&self, w: usize, h: usize, stride: usize, data: &[u8]) {
        use sys::*;
        if w == 0 || h == 0 || data.len() < stride * h {
            return;
        }
        unsafe {
            let layer = msg_0(self.raw, "layer");
            if layer.is_null() {
                return;
            }
            let cf = CFDataCreate(std::ptr::null(), data.as_ptr(), data.len() as isize);
            if cf.is_null() {
                return;
            }
            let provider = CGDataProviderCreateWithCFData(cf);
            if provider.is_null() {
                CFRelease(cf);
                return;
            }
            let cs = CGColorSpaceCreateDeviceRGB();
            // mpv 的 "rgb0" 内存序是 R,G,B,X → noneSkipLast(5) | byteOrder32Big
            //
            // ⚠️ 大端 32 位是 **4 << 12**，不是 1 << 12。CG 的四个常量依次是：
            //      kCGBitmapByteOrder16Little = 1 << 12
            //      kCGBitmapByteOrder32Little = 2 << 12
            //      kCGBitmapByteOrder16Big    = 3 << 12
            //      kCGBitmapByteOrder32Big    = 4 << 12
            // 这里原来写成 1 << 12（16 位小端），与 32bpp + noneSkipLast 组合非法，
            // `CGImageCreate` 直接返回 NULL。而下面 `if !img.is_null()` 是静默跳过 ——
            // 结果就是：解码正常、渲染正常、每帧都在 setContents 之前就 return，
            // 图层只剩 backgroundColor（黑），界面上「有声音没画面」，日志一行不报。
            let bitmap_info: u32 = RGB0_BITMAP_INFO;
            let img = CGImageCreate(
                w,
                h,
                8,
                32,
                stride,
                cs,
                bitmap_info,
                provider,
                std::ptr::null(),
                true,
                0,
            );
            if img.is_null() {
                // 建不出来就再也没有第二次机会 —— 但这条路上原来一行日志都没有，
                // 于是「黑屏」被误判成解码问题，白查了两轮。只报一次，别刷屏。
                static REPORTED: std::sync::atomic::AtomicBool =
                    std::sync::atomic::AtomicBool::new(false);
                if !REPORTED.swap(true, std::sync::atomic::Ordering::SeqCst) {
                    eprintln!(
                        "[view] CGImageCreate 失败（w={w} h={h} stride={stride} bitmap_info={bitmap_info}）"
                    );
                }
            }
            if !img.is_null() {
                // ⚠️ 必须关掉隐式动画再改 contents —— 这是「首帧之后画面就冻住/发黑」的根因。
                // CALayer 的 contents 是一个 animatable 属性：不关的话，每次赋值都会开一个
                // 默认 0.25 秒的隐式动画（从上一张图过渡到这一张）。25fps 下每 40ms 就重启
                // 一次动画，动画永远走不到终点 —— 屏幕上停在最初那张图上，或者干脆只剩
                // layer 的 backgroundColor（我们设成了黑），表现就是「黑屏但音频在走」。
                // Swift 版把它包在 CATransaction.setDisableActions(true) 里
                // （mac-app/MpvPlayer.swift:present），移植时漏了这一步。
                let txn = class("CATransaction");
                msg_void(txn, "begin");
                msg_void_bool(txn, "setDisableActions:", true);
                msg_obj(layer, "setContents:", img);
                msg_void(txn, "commit");
                CGImageRelease(img);
            }
            CGDataProviderRelease(provider);
            CFRelease(cf);
            CGColorSpaceRelease(cs);
        }
    }

    #[cfg(all(not(target_os = "macos"), not(windows)))]
    pub fn set_pixels(&self, _w: usize, _h: usize, _stride: usize, _data: &[u8]) {}

    /// Windows：mpv `wid` 自渲染，不经过像素缓冲；渲染线程不启动，这里只为对齐接口。
    #[cfg(windows)]
    pub fn set_pixels(&self, _w: usize, _h: usize, _stride: usize, _data: &[u8]) {}

    /// 窗口的 contentView 与其上的 webview 视图。
    ///
    /// wry 把 webview 加在 contentView 的最后一个子视图；取 `subviews.lastObject`
    /// 比按类名找稳（WKWebView 外层还包了一层容器）。
    #[cfg(target_os = "macos")]
    pub fn split_host_and_webview(ns_window: *mut c_void) -> (*mut c_void, *mut c_void) {
        use sys::*;
        unsafe {
            if ns_window.is_null() {
                return (std::ptr::null_mut(), std::ptr::null_mut());
            }
            let content = msg_0(ns_window, "contentView");
            if content.is_null() {
                return (std::ptr::null_mut(), std::ptr::null_mut());
            }
            let subviews = msg_0(content, "subviews");
            let webview = if subviews.is_null() {
                std::ptr::null_mut()
            } else {
                msg_0(subviews, "lastObject")
            };
            (content, webview)
        }
    }

    /// 非 macOS：没有 contentView / webview 视图树可拆，恒返回空指针对。
    #[cfg(not(target_os = "macos"))]
    pub fn split_host_and_webview(_ns_window: *mut c_void) -> (*mut c_void, *mut c_void) {
        (std::ptr::null_mut(), std::ptr::null_mut())
    }

}

/// 把 AppKit 自动塞进菜单栏的系统项删掉，返回删掉的条数（0 表示本来就没有）。
///
/// 为什么需要（Swift 版 2026-11-30 实测，`stripSystemItems`）：窗口成为 key 之后，
/// AppKit 会往菜单里**注入**两类东西，注入时机晚于建菜单（启动后 1~3 秒都有可能）：
///   · 「显示」菜单里塞一个「全屏」/「Enter Full Screen」——它和自建的那项标题一模一样，
///     中文系统下按标题区分不出来，只能按 action 认（系统的那个是 `toggleFullScreen:`）；
///   · 「编辑」菜单里塞 AutoFill / 听写 / 表情符号 —— 直播软件用不上，纯噪音。
/// 不删的后果就是「菜单里出现两个全屏」这种肉眼可见的错。
///
/// 为什么用定时轮询而不是 NSMenuDelegate：Tauri 不暴露菜单的 delegate（那是 wry/muda
/// 内部对象），而 Swift 那边正是靠 `menuWillOpen` 兜的底。折中成「启动后几个时间点各扫一遍」
/// —— 注入是**一次性**的（窗口激活时），扫到就删掉，不会反复长出来。
///
/// 实测（2026-12-13）：把「编辑」菜单删掉之后，首次扫描是 **0 条** —— 之前清掉的那 6 条
/// 绝大部分就是编辑菜单里的 AutoFill / 听写 / 表情，「显示」菜单并没有被塞第二个全屏。
/// 这段仍然保留：成本是几微秒，兜住将来 AppKit 真往里注入的情况。
///
/// 必须在主线程调用。
#[cfg(target_os = "macos")]
pub fn strip_menu_junk() -> usize {
    use sys::*;
    unsafe fn strip(menu: *mut c_void, removed: &mut usize) {
        use sys::*;
        let arr = msg_0(menu, "itemArray");
        if arr.is_null() {
            return;
        }
        let n = msg_usize(arr, "count");
        // 倒着走：删元素会让后面的下标前移
        for i in (0..n).rev() {
            let it = msg_usize_obj(arr, "objectAtIndex:", i);
            if it.is_null() {
                continue;
            }
            if msg_bool_get(it, "isSeparatorItem") {
                continue;
            }
            // 1) 系统的全屏项：action 是 toggleFullScreen:（我们自建的走 muda 的 action）
            let action = msg_0(it, "action");
            if !action.is_null() && action == sel("toggleFullScreen:") {
                msg_obj(menu, "removeItem:", it);
                *removed += 1;
                continue;
            }
            // 2) 编辑菜单里的垃圾项：AutoFill / 听写 / 表情
            let title = msg_str_get(it, "title");
            if matches!(
                title.as_str(),
                "AutoFill" | "Start Dictation…" | "Start Dictation" | "Emoji & Symbols"
            ) {
                msg_obj(menu, "removeItem:", it);
                *removed += 1;
                continue;
            }
            // 子菜单继续往下扫（「主题」「画质增强」这些层级也得清）
            let sub = msg_0(it, "submenu");
            if !sub.is_null() {
                strip(sub, removed);
            }
        }
    }

    unsafe {
        let app = msg_0(class("NSApplication"), "sharedApplication");
        if app.is_null() {
            return 0;
        }
        let main = msg_0(app, "mainMenu");
        if main.is_null() {
            return 0;
        }
        let mut removed = 0usize;
        strip(main, &mut removed);
        removed
    }
}

#[cfg(not(target_os = "macos"))]
pub fn strip_menu_junk() -> usize {
    0
}

/// mpv `rgb0` 的 CGImage 位图信息：`kCGImageAlphaNoneSkipLast | kCGBitmapByteOrder32Big`。
/// 单独抽成常量是为了让它可被测试钉住 —— 这处笔误（`1 << 12` 当成 32Big）曾让
/// `CGImageCreate` 返回 NULL、`setContents` 从不执行，界面上就是「有声音没画面」
/// 且日志一行不报，两个人各查了一轮。
pub const RGB0_BITMAP_INFO: u32 = 5 | (4 << 12);

/// 网页给的是左上原点的 CSS 坐标，AppKit 默认是左下原点。
/// `flipped` 为真（宿主 view 覆写了 `isFlipped`）时两者一致，直接用。
/// 「呈现同步」拉伸态下的内缩量换算（纯函数，便于单测）。
///
/// 入参：`l,t,right,b` = 网页在「已提交页面尺寸」`c=(cw,ch)` 下发布的内缩量（CSS px = 点）；
/// `v=(vw,vh)` = 当前窗口/宿主尺寸。网页层此刻正被 `web_stretch` 按 `scale(vw/cw, vh/ch)`
/// 等比拉着，所以透明洞（#screen）在屏幕上的位置恰是「内缩量 × 该比例」。
/// 视频按同样的比例换算内缩量 → 落在同一个洞里。每边再外扩 `SEAM` 盖住亚像素取整。
///
/// 返回 `None` = 尺寸/比例异常（占位尺寸、刚切页等）：调用方应退回不换算的实时内缩量。
pub fn stretched_insets(
    l: f64,
    t: f64,
    right: f64,
    b: f64,
    c: (f64, f64),
    v: (f64, f64),
) -> Option<(f64, f64, f64, f64)> {
    let (cw, ch) = c;
    let (vw, vh) = v;
    if cw <= 0.0 || ch <= 0.0 || vw <= 0.0 || vh <= 0.0 {
        return None;
    }
    let sx = vw / cw;
    let sy = vh / ch;
    if !sx.is_finite()
        || !sy.is_finite()
        || !(0.2..=5.0).contains(&sx)
        || !(0.2..=5.0).contains(&sy)
    {
        return None;
    }
    // 每边多探 1.5pt，盖住网页透明洞的亚像素取整；多出来的部分压在网页不透明 chrome
    // 下面（右边贴着窗口边，被窗口裁掉）。
    const SEAM: f64 = 1.5;
    Some((
        l * sx - SEAM,
        t * sy - SEAM,
        vw - (cw - right) * sx - SEAM,
        vh - (ch - b) * sy - SEAM,
    ))
}

pub fn flip_y(host_h: f64, y: f64, h: f64, flipped: bool) -> f64 {
    if flipped {
        y
    } else {
        host_h - y - h
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 位图信息必须是「无 alpha，跳过最后一个分量」+ **32 位大端**。
    /// CG 的四个字节序常量：16Little=1<<12、32Little=2<<12、16Big=3<<12、32Big=4<<12。
    #[test]
    fn rgb0_bitmap_info_is_none_skip_last_32big() {
        assert_eq!(RGB0_BITMAP_INFO & 0xFF, 5, "alpha 位必须是 noneSkipLast");
        assert_eq!(RGB0_BITMAP_INFO & 0xF000, 4 << 12, "字节序必须是 32Big");
        assert_ne!(RGB0_BITMAP_INFO, 5 | (1 << 12), "1<<12 是 16 位小端，组合非法");
    }

    /// 宿主高 840、网页报 y=52、高 728 → AppKit 里的 y 应该是 840-52-728 = 60。
    /// 这条是「有声音没画面」的根因断言：宿主高若按 0 算，y 会变成 -780，
    /// 视图整块落到窗口下方。
    #[test]
    fn frame_y_is_flipped_against_the_host_height() {
        assert_eq!(flip_y(840.0, 52.0, 728.0, false), 60.0);
        assert_eq!(flip_y(840.0, 52.0, 728.0, true), 52.0);
        // 宿主高缺失（网页侧从来没传过 hostH，默认 0）时的错误结果，留作对照
        assert_eq!(flip_y(0.0, 52.0, 728.0, false), -780.0);
    }

    // ---- 呈现同步：拉伸态下「已提交页面 C → 当前窗口 V」的内缩量换算 ----
    // 网页层被 web_stretch 按 scale(V/C) 拉着时，透明洞位于「内缩量 × 比例」；
    // 视频必须按同一比例换算，才能和 chrome 落在同一份坐标系里（用户 2026-12-15 第二轮：
    // 「原生模式放大缩小，视频窗口变化快于应用窗口」）。

    const SEAM: f64 = 1.5;

    /// classic 布局实测：窗口 1380×935、内缩 l296 t52 r0 b60；网页提交落后到 1350×935。
    #[test]
    fn stretched_insets_land_video_on_the_scaled_hole() {
        let (l, t, r, b) = (296.0, 52.0, 0.0, 60.0);
        let c = (1350.0, 935.0);
        let v = (1380.0, 935.0);
        let (l2, t2, r2, b2) = stretched_insets(l, t, r, b, c, v).unwrap();
        let sx = v.0 / c.0;
        let sy = v.1 / c.1;
        // 洞在 1380 宽窗口里的位置 = 内缩 × 比例（误差只剩 SEAM 余量）
        assert!((l2 + SEAM - l * sx).abs() < 1e-9);
        assert!((t2 + SEAM - t * sy).abs() < 1e-9);
        // 换算后的视频矩形 = 洞 × 比例 + 每边 SEAM
        let w = v.0 - l2 - r2;
        let h = v.1 - t2 - b2;
        assert!((w - ((c.0 - l - r) * sx + 2.0 * SEAM)).abs() < 1e-9);
        assert!((h - ((c.1 - t - b) * sy + 2.0 * SEAM)).abs() < 1e-9);
        // r=0（贴窗口右缘）：右侧不内缩，只在窗口外多探 SEAM
        assert!((r2 + SEAM).abs() < 1e-9);
        // AppKit 未翻转坐标：底边 = b2，顶边位置 = host_h - t2 - h
        assert!((flip_y(v.1, t2, h, false) - (v.1 - t2 - h)).abs() < 1e-9);
    }

    /// 高也在变（V=1380×1000，C=1350×950）：t/b 必须按 sy 缩放，否则上下两条边露底板。
    #[test]
    fn stretched_insets_scale_vertically_too() {
        let (l, t, r, b) = (296.0, 52.0, 0.0, 60.0);
        let (c, v) = ((1350.0, 950.0), (1380.0, 1000.0));
        let (l2, t2, r2, b2) = stretched_insets(l, t, r, b, c, v).unwrap();
        let sy = v.1 / c.1;
        assert!((t2 + SEAM - t * sy).abs() < 1e-9);
        // 底边内缩（从窗口底往上）= b × sy - SEAM
        assert!((b2 + SEAM - b * sy).abs() < 1e-9);
        // 顶边在 AppKit 未翻转坐标里的位置 = vh - (t2 + h) = b2（视频底边）
        let h = v.1 - t2 - b2;
        assert!((flip_y(v.1, t2, h, false) - b2).abs() < 1e-9);
        let _ = (l2, r2);
    }

    /// 已对齐（C == V）时换算结果 = 实时内缩量 + SEAM 余量：静止态没有任何偏移。
    #[test]
    fn stretched_insets_degenerate_to_live_plus_seam() {
        let got = stretched_insets(296.0, 52.0, 0.0, 60.0, (1380.0, 935.0), (1380.0, 935.0)).unwrap();
        let exp = (296.0 - SEAM, 52.0 - SEAM, -SEAM, 60.0 - SEAM);
        assert!((got.0 - exp.0).abs() < 1e-9 && (got.1 - exp.1).abs() < 1e-9);
        assert!((got.2 - exp.2).abs() < 1e-9 && (got.3 - exp.3).abs() < 1e-9);
    }

    /// 占位尺寸 / 离谱比例（刚切页、1×1 旧提交）一律不换算 → 调用方回退实时内缩量。
    #[test]
    fn stretched_insets_rejects_bogus_sizes() {
        assert!(stretched_insets(296.0, 52.0, 0.0, 60.0, (0.0, 0.0), (1380.0, 935.0)).is_none());
        assert!(stretched_insets(296.0, 52.0, 0.0, 60.0, (1.0, 1.0), (1380.0, 935.0)).is_none());
        assert!(stretched_insets(296.0, 52.0, 0.0, 60.0, (1350.0, 935.0), (0.0, 935.0)).is_none());
    }
}
