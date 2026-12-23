//! Windows 运行期应用图标：任务栏 / 托盘 / 关于对话框跟着「设置 › 外观 › 应用图标」走。
//!
//! ## 为什么 Windows 要单独一份（不是把 dock.rs 的条件编译放开就行）
//!
//! macOS 上一句话就够：`NSApplication.setApplicationIconImage:` 换掉整张 Dock 图标，
//! 传 1024 原图、缩放交给系统。Windows 上没有这个「应用级图标」总开关，图标散在
//! 三处、各走各的句柄：
//!   · **任务栏 / Alt-Tab**：主窗口的大图标 `WM_SETICON`(ICON_BIG)。tao 的
//!     `set_window_icon` 在 Windows 上**只发 ICON_SMALL**（标题栏小图标），任务栏
//!     读的是窗口的 ICON_BIG（没有就退 exe 资源图标），所以必须自己发 ICON_BIG；
//!     顺带把窗口类的 GCLP_HICON / GCLP_HICONSM 也换掉，同类的其它窗口（预建的
//!     画中画窗）跟着拿新图标。
//!   · **系统托盘**：`TrayIcon::set_icon(Image)` → tray-icon 用图片原始像素尺寸
//!     `CreateIcon` 一个 HICON 再 `Shell_NotifyIconW(NIM_MODIFY)`。它**不缩放**，
//!     所以要直接喂 `SM_CXSMICON` 见方的 RGBA（否则 32 喂给 16px 的托盘槽会被压糊）。
//!   · **关于对话框**：Windows 的 `PredefinedMenuItem::about` 是 muda 内置的英文
//!     `TaskDialog`（"Name:/Version:"），也不吃我们当前的图标；菜单里改成自有 id
//!     `win-about`，由 `show_about()` 弹 `TaskDialogIndirect`，`TDF_USE_HICON_MAIN`
//!     传当前图标的 48px HICON，文案全中文（与 macOS 的 About 面板对齐）。
//!
//! ## 图标栅格（为什么不能直接拿 dock 的 1024 原图）
//!
//! 8 张图稿（`appicon.rs`）按 macOS 11+ 图标规范画成「主体 824/1024 ≈ 80.5%、四边各
//! 100px 透明」。macOS 的 Dock 认这个栅格；Windows 的图标（任务栏 24/32px、托盘 16px）
//! 从来按近满格设计 —— 同一张 80.5% 的图放进 Windows 任务栏，会比旁边所有应用小一圈
//! （用户反馈「过小」）。所以这里**先裁到主体、再按 Windows 栅格放大到画布 93.75% 居中**
//! （[`WIN_FILL`]）：32px 图标主体 30px、左右各留 1px 透明，16px 图标主体 15px。
//! 打包进 exe 资源的 `icons/win/icon.ico` 也按同一栅格生成（tools/make-win-icons.py），
//! 两者看起来一样大。
//!
//! ## 线程与句柄
//!   · 调用方在**主线程**（bridge 的 `theme` 分支用 `run_on_main_thread` 派发，
//!     `win_shell::setup` 本就在 setup 里）；`SendMessageW` / `SetClassLongPtrW` /
//!     `TaskDialogIndirect` 都要求主线程。
//!   · 换下来的旧 HICON **不 DestroyIcon**：任务栏 / Alt-Tab / 托盘可能还握着旧句柄
//!     异步重绘，销毁就是悬空句柄。切一次留 3 个 HICON（各几 KB），频率极低，随进程
//!     存活即可；换来的是绝不会在任务栏上看到花掉的图标。
//!   · 图稿解码失败 / CreateIcon 失败只落日志、保持旧图标，绝不 panic（图标是门面，
//!     不能因为它把播放界面带崩）。

#![cfg(windows)]

use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::Mutex;

use tauri::image::Image;
use tauri::AppHandle;
use windows_sys::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows_sys::Win32::UI::Controls::{
    TaskDialogIndirect, TASKDIALOGCONFIG, TDCBF_OK_BUTTON, TDF_USE_HICON_MAIN,
};
use windows_sys::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateIcon, GetSystemMetrics, IsWindowVisible, SendMessageW, SetClassLongPtrW, GCLP_HICON,
    GCLP_HICONSM, HICON, ICON_BIG, ICON_SMALL, SM_CXICON, SM_CXSMICON, SM_CYICON, SM_CYSMICON,
    WM_SETICON,
};

use crate::appicon::{pick_bytes, DEFAULT_PICK, PICK_NAMES};

/// Windows 图标栅格：主体占画布的比例（93.75% → 32px 画布主体 30px、16px 主体 15px）。
/// 既不是 1.0（圆角贴边会被切/发虚），也不是 macOS 的 0.805（在任务栏里小一圈）。
pub const WIN_FILL: f32 = 0.9375;

/// 主窗口 HWND（`win_shell::setup` 里记下；0 = 还没记到）。
static MAIN_HWND: AtomicIsize = AtomicIsize::new(0);

/// 最近一次装上的图标。HICON 是裸指针，按 isize 存才能进 `static Mutex`（主线程独占访问）。
struct Current {
    pick: usize,
    dark: bool,
    // 留着大/小图标句柄只为记录「曾经装过哪些」（旧句柄故意不 DestroyIcon，见模块头注释）；
    // 运行期只有关于对话框会再读图标句柄，所以加下划线避免 dead_code 警告。
    _hicon_big: isize,
    _hicon_small: isize,
    hicon_dialog: isize,
    tray_px: u32,
    tray_rgba: Vec<u8>,
}

static CURRENT: Mutex<Option<Current>> = Mutex::new(None);

/// 启动：记主窗口句柄，先按默认图稿（g1 浅色，与打包图标一致）装一遍。
/// 之后网页 `pushDockTheme()` 冷启动必发一次 `theme`，再把真实设置覆盖上来。
pub fn init(app: &AppHandle, main_hwnd: isize) {
    MAIN_HWND.store(main_hwnd, Ordering::SeqCst);
    install(app, false, DEFAULT_PICK, "启动默认");
}

/// 网页 `theme` 动作：`dark` = 图稿明暗（不是界面明暗），`pick` = 组下标 0..3。
pub fn apply(app: &AppHandle, dark: bool, pick: usize) {
    install(app, dark, pick, "主题下发");
}

/// 托盘创建时取当前图标（`win_shell::setup_tray` 用；还没 init 过就返回 `None`，由调用方退回 exe 资源图标）。
pub fn current_tray_image() -> Option<Image<'static>> {
    let g = CURRENT.lock().ok()?;
    g.as_ref()
        .map(|c| Image::new_owned(c.tray_rgba.clone(), c.tray_px, c.tray_px))
}

/// 当前「对话框尺寸」HICON（关于对话框、关闭确认框共用；0 = 还没装过图标）。
/// 顺带返回图稿组号与明暗，给调用方写日志用。
pub fn dialog_icon() -> (isize, usize, bool) {
    match CURRENT.lock() {
        Ok(g) => match g.as_ref() {
            Some(c) => (c.hicon_dialog, c.pick, c.dark),
            None => (0, DEFAULT_PICK, false),
        },
        Err(_) => (0, DEFAULT_PICK, false),
    }
}

/// 主窗口 HWND，**仅当可见时**返回（否则 0）。模态对话框（TaskDialog）的 owner 用它：
/// 主窗可见时对话框跟随居中；主窗隐藏时不给 owner，否则对话框可能被隐藏的 owner 连带藏掉。
pub fn visible_main_hwnd() -> isize {
    let h = MAIN_HWND.load(Ordering::SeqCst);
    if h != 0 && unsafe { IsWindowVisible(h as HWND) } != 0 {
        h
    } else {
        0
    }
}

fn install(app: &AppHandle, dark: bool, pick: usize, from: &str) {
    let (pick, bytes) = pick_bytes(dark, pick);
    let hwnd = MAIN_HWND.load(Ordering::SeqCst);
    let dpi = dpi_of(hwnd);
    let big_px = metric_for(SM_CXICON, SM_CYICON, 32, dpi);
    let small_px = metric_for(SM_CXSMICON, SM_CYSMICON, 16, dpi);
    // 关于对话框的大图标：TaskDialog 在 96 DPI 下画 32px 左右，取 48 留余量。
    let dialog_px = ((48 * dpi + 48) / 96).max(16);
    // 托盘按系统（主屏任务栏）小图标尺寸，与 tray-icon 的 util::get_tray_icon_size 同源。
    let tray_px = unsigned(unsafe { GetSystemMetrics(SM_CXSMICON) }, 16).clamp(16, 128);

    let art = match decode_art(bytes) {
        Ok(a) => a,
        Err(e) => {
            log(app, &format!("[icon] 图稿解码失败（组 {pick}）：{e}"));
            return;
        }
    };

    let hicon_big = make_hicon(&art, big_px);
    let hicon_small = make_hicon(&art, small_px);
    let hicon_dialog = make_hicon(&art, dialog_px);
    let (Some(hb), Some(hs), Some(hd)) = (hicon_big, hicon_small, hicon_dialog) else {
        log(app, &format!("[icon] CreateIcon 失败（大{big_px}/小{small_px}/对话{dialog_px}px）"));
        return;
    };
    let tray_rgba = render(&art, tray_px);

    // ① 主窗口：ICON_BIG（任务栏 / Alt-Tab）+ ICON_SMALL（标题栏小图标）+ 窗口类图标（同类窗口兜底）。
    if hwnd != 0 {
        unsafe {
            SendMessageW(hwnd as HWND, WM_SETICON, ICON_BIG as WPARAM, hb as LPARAM);
            SendMessageW(hwnd as HWND, WM_SETICON, ICON_SMALL as WPARAM, hs as LPARAM);
            SetClassLongPtrW(hwnd as HWND, GCLP_HICON, hb as isize);
            SetClassLongPtrW(hwnd as HWND, GCLP_HICONSM, hs as isize);
        }
    }

    // ② 托盘。
    let tray_note = match app.tray_by_id("nemo-tray") {
        Some(tray) => match tray.set_icon(Some(Image::new_owned(tray_rgba.clone(), tray_px, tray_px))) {
            Ok(()) => "托盘已更新".to_string(),
            Err(e) => format!("托盘更新失败：{e}"),
        },
        None => "托盘尚未创建".to_string(),
    };

    // ③ 记下当前状态（关于对话框与后续托盘查询用）。
    if let Ok(mut g) = CURRENT.lock() {
        *g = Some(Current {
            pick,
            dark,
            _hicon_big: hb as isize,
            _hicon_small: hs as isize,
            hicon_dialog: hd as isize,
            tray_px,
            tray_rgba,
        });
    }

    log(
        app,
        &format!(
            "[icon] 应用图标 → 组 {pick}（{}）· {} · 来源={from} · 大{big_px}/小{small_px}/托盘{tray_px}/对话{dialog_px}px · 窗口={} · {tray_note}",
            PICK_NAMES[pick],
            if dark { "深色" } else { "浅色" },
            if hwnd != 0 { "已设置" } else { "无句柄" },
        ),
    );
}

/// 「关于小丑鱼」：带当前应用图标（48px HICON）与中文文案的 TaskDialog。
///
/// 为什么不用 `PredefinedMenuItem::about`：muda 在 Windows 上走的是系统 TaskDialog，
/// 字段名是英文的 "Name: / Version:"，外边距和图标也不受控（图标取的是窗口/资源默认值，
/// 不是当前选中的那套图稿）。菜单里 Windows 分支改成普通项 `win-about` → 这里。
pub fn show_about(app: &AppHandle) {
    let (hicon, pick, dark) = {
        let g = CURRENT.lock().unwrap();
        match g.as_ref() {
            Some(c) => (c.hicon_dialog, c.pick, c.dark),
            None => (0, DEFAULT_PICK, false),
        }
    };
    let title = wide("关于小丑鱼");
    let heading = wide("小丑鱼");
    let content = wide(&format!(
        "版本 {}\n© 2026 小丑鱼 · Nemo\n内置 libmpv 的 IPTV 直播客户端 · 非商业许可 NNCL-1.0",
        env!("CARGO_PKG_VERSION")
    ));
    // 主窗口可见时挂成它的模态子窗（居中跟着主窗走）；主窗隐藏（从托盘点开）时不给 owner，
    // 否则对话框可能被隐藏的 owner 连带藏掉。
    let owner = {
        let h = MAIN_HWND.load(Ordering::SeqCst);
        if h != 0 && unsafe { IsWindowVisible(h as HWND) } != 0 {
            h as HWND
        } else {
            std::ptr::null_mut()
        }
    };
    let mut cfg = TASKDIALOGCONFIG::default();
    cfg.cbSize = std::mem::size_of::<TASKDIALOGCONFIG>() as u32;
    cfg.hwndParent = owner;
    cfg.hInstance = std::ptr::null_mut();
    cfg.dwFlags = if hicon != 0 { TDF_USE_HICON_MAIN } else { 0 };
    cfg.dwCommonButtons = TDCBF_OK_BUTTON;
    cfg.pszWindowTitle = title.as_ptr();
    cfg.Anonymous1.hMainIcon = hicon as HICON;
    cfg.pszMainInstruction = heading.as_ptr();
    cfg.pszContent = content.as_ptr();
    let mut button = 0i32;
    let hr = unsafe {
        TaskDialogIndirect(
            &cfg,
            &mut button,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    log(
        app,
        &format!(
            "[about] 关于对话框已打开（图标=组 {pick} {}，hr=0x{:08x}，按钮={button}）",
            if dark { "深色" } else { "浅色" },
            hr as u32
        ),
    );
}

// ---------------------------------------------------------------------------
// 图稿解码 / 缩放
// ---------------------------------------------------------------------------

/// 裁到主体后的图稿（RGBA，824×824 左右）。
struct Art {
    body: image::RgbaImage,
}

fn decode_art(bytes: &[u8]) -> Result<Art, String> {
    let img = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
        .map_err(|e| e.to_string())?
        .to_rgba8();
    let (x0, y0, x1, y1) = alpha_bbox(&img).ok_or_else(|| "全透明".to_string())?;
    let body = image::imageops::crop_imm(&img, x0, y0, x1 - x0, y1 - y0).to_image();
    Ok(Art { body })
}

/// 按 Windows 图标栅格渲染 `size × size` 的 RGBA：主体占 `WIN_FILL`，居中，四周透明。
fn render(art: &Art, size: u32) -> Vec<u8> {
    let body_px = ((size as f32 * WIN_FILL).round() as u32).clamp(1, size);
    let small = downscale_premul(&art.body, body_px, body_px);
    let mut canvas = image::RgbaImage::from_pixel(size, size, image::Rgba([0, 0, 0, 0]));
    let off = (size - body_px) / 2;
    for (x, y, p) in small.enumerate_pixels() {
        canvas.put_pixel(x + off, y + off, *p);
    }
    canvas.into_raw()
}

fn make_hicon(art: &Art, size: u32) -> Option<HICON> {
    let rgba = render(art, size);
    rgba_to_hicon(size, &rgba)
}

/// 预乘 alpha 后再缩放、再还原 —— image 的 resize 直接作用在直通 alpha 的 RGBA 上，
/// 透明像素的 RGB（通常是 0）会沿滤波核渗进边缘，缩到 16/24px 时一圈发黑的毛边很明显。
fn downscale_premul(src: &image::RgbaImage, w: u32, h: u32) -> image::RgbaImage {
    let (sw, sh) = src.dimensions();
    let mut pm = image::RgbaImage::new(sw, sh);
    for (x, y, p) in src.enumerate_pixels() {
        let a = p[3] as u32;
        pm.put_pixel(
            x,
            y,
            image::Rgba([
                ((p[0] as u32 * a + 127) / 255) as u8,
                ((p[1] as u32 * a + 127) / 255) as u8,
                ((p[2] as u32 * a + 127) / 255) as u8,
                p[3],
            ]),
        );
    }
    let mut small = image::imageops::resize(&pm, w, h, image::imageops::FilterType::Lanczos3);
    for p in small.pixels_mut() {
        let a = p[3] as u32;
        if a == 0 {
            p[0] = 0;
            p[1] = 0;
            p[2] = 0;
        } else {
            for c in 0..3 {
                p[c] = (((p[c] as u32 * 255 + a / 2) / a).min(255)) as u8;
            }
        }
    }
    small
}

fn alpha_bbox(img: &image::RgbaImage) -> Option<(u32, u32, u32, u32)> {
    let (w, h) = img.dimensions();
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
    for (x, y, p) in img.enumerate_pixels() {
        if p[3] > 0 {
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x + 1);
            y1 = y1.max(y + 1);
        }
    }
    if x1 > x0 && y1 > y0 {
        Some((x0, y0, x1, y1))
    } else {
        None
    }
}

/// RGBA（直通 alpha）→ 32bpp HICON。与 tray-icon / tao 的 Windows 图标实现同一做法：
/// `CreateIcon` 的 XOR 位给 BGRA，AND 掩码给反转 alpha（32bpp 图标实际以 alpha 通道为准）。
fn rgba_to_hicon(size: u32, rgba: &[u8]) -> Option<HICON> {
    let n = (size * size) as usize;
    if rgba.len() < n * 4 {
        return None;
    }
    let mut and_mask = Vec::with_capacity(n);
    let mut bgra = Vec::with_capacity(n * 4);
    for px in rgba[..n * 4].chunks_exact(4) {
        let (r, g, b, a) = (px[0], px[1], px[2], px[3]);
        and_mask.push(a.wrapping_sub(u8::MAX));
        bgra.extend_from_slice(&[b, g, r, a]);
    }
    let handle = unsafe {
        CreateIcon(
            std::ptr::null_mut(),
            size as i32,
            size as i32,
            1,
            32,
            and_mask.as_ptr(),
            bgra.as_ptr(),
        )
    };
    if handle.is_null() {
        None
    } else {
        Some(handle)
    }
}

// ---------------------------------------------------------------------------
// 尺寸 / 小工具
// ---------------------------------------------------------------------------

fn unsigned(v: i32, fallback: u32) -> u32 {
    if v > 0 {
        v as u32
    } else {
        fallback
    }
}

fn dpi_of(hwnd: isize) -> u32 {
    let d = unsafe {
        if hwnd != 0 {
            GetDpiForWindow(hwnd as HWND)
        } else {
            0
        }
    };
    if d == 0 {
        96
    } else {
        d
    }
}

/// 按窗口 DPI 取系统图标尺寸（SM_CXICON=32 / SM_CXSMICON=16 @96DPI；150% → 48 / 24）。
fn metric_for(cx: i32, cy: i32, fallback: u32, dpi: u32) -> u32 {
    let w = unsafe { GetSystemMetricsForDpi(cx, dpi) };
    let h = unsafe { GetSystemMetricsForDpi(cy, dpi) };
    let s = if w > 0 && h > 0 { w.min(h) } else { 0 };
    unsigned(s, fallback).clamp(16, 256)
}

/// 转成以 NUL 结尾的 UTF-16（TaskDialog 的 PCWSTR 参数要用）。
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn log(app: &AppHandle, line: &str) {
    crate::bridge::append_line(app, line);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::appicon::SETS;

    fn bbox_of(rgba: &[u8], size: u32) -> (u32, u32, u32, u32) {
        let img = image::RgbaImage::from_raw(size, size, rgba.to_vec()).expect("画布尺寸对不上");
        alpha_bbox(&img).expect("渲染结果不该全透明")
    }

    #[test]
    fn alpha_bbox_is_tight_on_mac_grid_artwork() {
        // 8 张素材按 macOS 栅格画成 1024×1024、主体 824×824 居中（四边 100px 透明）。
        for (light, dark) in SETS {
            for bytes in [light, dark] {
                let art = decode_art(bytes).expect("图稿应能解码");
                assert_eq!(art.body.dimensions(), (824, 824));
            }
        }
    }

    #[test]
    fn render_uses_windows_fill_and_centers() {
        let art = decode_art(SETS[DEFAULT_PICK].0).expect("默认图稿应能解码");
        // 期望主体像素 = size × WIN_FILL（四舍五入）：16→15、32→30、48→45、64→60、256→240。
        // 24px 的 22.5 在 f32::round 下进位到 23（脚本侧 Python round 得 22），只差 1px 不锁死。
        for (size, want) in [(16u32, 15u32), (32, 30), (48, 45), (64, 60), (256, 240)] {
            let rgba = render(&art, size);
            assert_eq!(rgba.len(), (size * size * 4) as usize);
            let (x0, y0, x1, y1) = bbox_of(&rgba, size);
            assert_eq!((x1 - x0, y1 - y0), (want, want), "画布 {size}px 的主体尺寸");
            let off = (size - want) / 2;
            assert_eq!((x0, y0, x1, y1), (off, off, off + want, off + want), "画布 {size}px 应居中");
        }
        let (x0, y0, x1, y1) = bbox_of(&render(&art, 24), 24);
        assert!((x1 - x0) == 22 || (x1 - x0) == 23, "24px 主体应约为 22.5px，实际 {}", x1 - x0);
        assert_eq!(y1 - y0, x1 - x0, "主体应为正方形");
        assert!(x0 <= 1 && y0 <= 1, "24px 主体应贴边居中，实际偏移 ({x0},{y0})");
    }

    #[test]
    fn render_edges_are_antialiased_not_black_fringed() {
        // 预乘 alpha 缩放：透明画布的 RGB 必须是 0，主体边缘半透明像素的 RGB 不应被拉黑
        //（直接对直通 alpha 做卷积，边缘一圈会明显偏暗）。
        let art = decode_art(SETS[DEFAULT_PICK].0).expect("默认图稿应能解码");
        let rgba = render(&art, 32);
        let mut semi = 0;
        for px in rgba.chunks_exact(4) {
            if px[3] == 0 {
                assert_eq!((px[0], px[1], px[2]), (0, 0, 0), "全透明像素的 RGB 应为 0");
            } else if px[3] < 255 {
                semi += 1;
                // 边缘像素不该是纯黑（亮色图稿的水波/气泡底色远亮于黑色）。
                assert!(
                    px[0] as u32 + px[1] as u32 + px[2] as u32 > 0,
                    "半透明边缘像素 RGB 全黑：{px:?}"
                );
            }
        }
        assert!(semi > 0, "32px 渲染结果的圆角处应有半透明过渡像素");
    }

    #[test]
    fn rgba_to_hicon_builds_and_roundtrips_size() {
        let rgba = render(&decode_art(SETS[DEFAULT_PICK].1).expect("深色图稿应能解码"), 32);
        let hicon = rgba_to_hicon(32, &rgba).expect("CreateIcon 应成功");
        assert!(!hicon.is_null());
        unsafe {
            windows_sys::Win32::UI::WindowsAndMessaging::DestroyIcon(hicon);
        }
        assert!(rgba_to_hicon(32, &rgba[..10]).is_none(), "字节数不足应返回 None 而不是越界读");
    }
}
