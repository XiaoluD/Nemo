//! 录制产物 .ts → .mp4 转封装（对齐 Swift 版 `RecordingManager.remuxToMP4`）。
//!
//! ## 为什么得有这一层
//! 录制走的是 `stream-record`（零转码字节级落盘），落下来的容器必然是 **.ts** ——
//! 这是 MPEG-TS，QuickTime / 预览 / 剪映都打不开。原版靠 AVFoundation 的
//! Passthrough 导出把它搬进 mp4 容器，Rust 侧当初只写了注释、**没实现**
//! （`recording.rs` 里 `if format == "mp4" { "ts" } else { "ts" }`，两条分支一个值）。
//! 用户 2026-12-13 实测："录完了还是 ts 后缀"。
//!
//! ## 三条路线，为什么选 AVFoundation
//! 1. **外部 `ffmpeg -c copy`** —— 最省事，但 GUI 进程的 PATH 只有
//!    `/usr/bin:/bin:/usr/sbin:/sbin`，`/opt/homebrew/bin` 根本不在里面，
//!    `Command::new("ffmpeg")` 直接 ENOENT。要额外解决查找、打包、许可证三件事。
//! 2. **借 libmpv 的编码模式**（`o` + `ovc=copy`）—— 试过，**这条路不通**：
//!    本机 libmpv 2.6 的 lavc 编码器不认 `copy`（`codec 'copy' not found`，
//!    见 `mpv::ffi::tests::probe_remux_in_process` 的实测日志），
//!    它能做的只有真重编码（libx264/libx265），那就不是"无损转封装"了。
//! 3. **AVFoundation** —— 系统自带、无外部依赖、无 PATH 问题，且是原版走过的那条路。
//!    代价是要手搓 objc 消息（本模块下半部分）。
//!
//! ## 判据（怎么算成功）
//! 输出文件开头是 `ftyp` box，且能搜到 `avc1`（视频轨）与 `mp4a`（音频轨）。
//! 三条缺一条都可能是"生成了一个打不开的 mp4" —— 判据见本文件末尾的 `probe_remux_avf`。
//!
//! ## 失败怎么办
//! **一律保留原 .ts**，把原因写进任务 error。宁可给一个"后缀不对但能播"的文件，
//! 也不要给一个"后缀对了但打不开"的文件。

#![cfg(target_os = "macos")]

use std::ffi::{c_char, c_void, CString};
use std::path::Path;
use std::time::{Duration, Instant};

// AVAssetExportSessionStatus
const STATUS_COMPLETED: i64 = 3;
const STATUS_FAILED: i64 = 4;
const STATUS_CANCELLED: i64 = 5;

/// 转封装硬超时。原版用 30 分钟做「僵尸态清理」，这里直接当死线：
/// 一份 2 小时的录制 passthrough 也就几十秒，跑满 30 分钟必然是卡住了
/// （磁盘满、源文件损坏、某个 pid 卡在最后一个 packet）。
const TIMEOUT: Duration = Duration::from_secs(30 * 60);

extern "C" {
    fn objc_getClass(name: *const c_char) -> *mut c_void;
    fn sel_registerName(name: *const c_char) -> *mut c_void;
    fn objc_msgSend();
    fn dlopen(path: *const c_char, mode: i32) -> *mut c_void;
}

// 这几个 unsafe 小工具在 `hotkeys.rs` 里也有一份。
// **故意不抽公共模块**：那套已经真机 21/21 验过，为了少写 40 行去动它不划算
// （同一个教训：改一个能跑的东西之前先想清楚收益是不是只在自己想象里）。
unsafe fn cls(name: &str) -> *mut c_void {
    let c = CString::new(name).unwrap();
    objc_getClass(c.as_ptr())
}

unsafe fn sel(name: &str) -> *mut c_void {
    let c = CString::new(name).unwrap();
    sel_registerName(c.as_ptr())
}

unsafe fn call0<R>(obj: *mut c_void, s: *mut c_void) -> R {
    let f: extern "C" fn(*mut c_void, *mut c_void) -> R =
        std::mem::transmute(objc_msgSend as *const ());
    f(obj, s)
}

unsafe fn call1<R, A>(obj: *mut c_void, s: *mut c_void, a: A) -> R {
    let f: extern "C" fn(*mut c_void, *mut c_void, A) -> R =
        std::mem::transmute(objc_msgSend as *const ());
    f(obj, s, a)
}

unsafe fn call2<R, A, B>(obj: *mut c_void, s: *mut c_void, a: A, b: B) -> R {
    let f: extern "C" fn(*mut c_void, *mut c_void, A, B) -> R =
        std::mem::transmute(objc_msgSend as *const ());
    f(obj, s, a, b)
}

unsafe fn nsstr(s: &str) -> *mut c_void {
    let c = CString::new(s.replace('\0', "")).unwrap_or_default();
    let ns: *mut c_void = call1(cls("NSString"), sel("stringWithUTF8String:"), c.as_ptr());
    ns
}

/// AVFoundation 不是链接进来的（本 crate 一个系统框架都没链），
/// 第一次用之前得手动把 bundle 加载上 —— 否则 `objc_getClass("AVURLAsset")` 返回 NULL，
/// 报出来的错会是"类不存在"，看着像系统版本问题，其实是没加载。
fn load_framework() -> bool {
    use once_cell::sync::Lazy;
    static OK: Lazy<bool> = Lazy::new(|| unsafe {
        let p = CString::new("/System/Library/Frameworks/AVFoundation.framework/AVFoundation").unwrap();
        // RTLD_LAZY = 1, RTLD_GLOBAL = 8
        let h = dlopen(p.as_ptr(), 1 | 8);
        h.is_null() || !cls("AVURLAsset").is_null()
    });
    *OK
}

/// 一种转封装策略。名字进日志，mode 回报给调用方（决定要不要给用户一句"有损"的说明）。
#[derive(Clone, Copy, PartialEq)]
enum Step {
    /// AVFoundation 无损转封装
    AvfCopy,
    /// 外部 ffmpeg `-c copy`
    FfmpegCopy,
    /// AVFoundation HEVC 1080p（用户勾了"压缩"）
    AvfHevc,
    /// AVFoundation HEVC 最高画质（重编码兜底，保持分辨率）
    AvfHevcHq,
}

impl Step {
    fn label(self) -> &'static str {
        match self {
            Step::AvfCopy => "AVFoundation 无损转封装",
            Step::FfmpegCopy => "ffmpeg -c copy",
            Step::AvfHevc => "AVFoundation HEVC 1080p",
            Step::AvfHevcHq => "AVFoundation HEVC 最高画质（重编码）",
        }
    }
    /// 对外的"实际走了哪条路"，与 `recording.rs` 的文案约定：
    ///   passthrough = 无损；hevc = 按用户要求压缩；hevc-hq = 无损没走通、改成有损重编码
    fn mode(self) -> &'static str {
        match self {
            Step::AvfCopy | Step::FfmpegCopy => "passthrough",
            Step::AvfHevc => "hevc",
            Step::AvfHevcHq => "hevc-hq",
        }
    }
}

/// 把一个 .ts 搬进 mp4 容器。
///
/// 这不是"一条命令"，是一组**按代价从低到高**的尝试 —— 每一档的存在理由都是实测来的：
///
/// | 档 | 代价 | 什么时候用得上 |
/// |---|---|---|
/// | AVFoundation 无损 | ~0.2s，零损失 | 大多数源（h264+aac 的 TS） |
/// | ffmpeg -c copy  | ~1s，零损失 | AVFoundation 的 TS 解析器啃不动的源 |
/// | AVFoundation HEVC | 数秒，有损 | 音频编码 mp4 装不下（MP2/AC-3），或用户勾了"压缩" |
/// | 保留 .ts | 0 | 以上全崩 |
///
/// **为什么需要第二档**：本机实测一段真实 CCTV 1080p 流（h264 High@4.1 + AAC-LC，
/// 完全合规），`AVAssetExportPresetPassthrough` 会随机失败，报 `-12840` 且没有原因；
/// 同一份文件连续跑 5 次失败 5 次，换个副本又偶尔能过 —— 也就是"能不能成看运气"。
/// 这种依赖不能当主路径。ffmpeg 的 libavformat 对 TS 的容错高得多，同一份文件一次就过。
/// 而 ffmpeg 又是**外部依赖**（GUI 进程 PATH 里没有 /opt/homebrew/bin），
/// 所以两档都要：先试不需要依赖的，再试更可靠的。
///
/// `log` 是日志回调：**不能只 eprintln** —— 从 LaunchServices 起来的 GUI 进程
/// stderr 没人接，真机出事时一个字都看不到。判据只能落在 tick.log 上。
pub fn to_mp4(
    ts: &Path,
    mp4: &Path,
    compress: bool,
    log: &dyn Fn(&str),
) -> Result<&'static str, String> {
    if !load_framework() {
        return Err("NEMO-REC-409 AVFoundation 不可用".into());
    }
    let src = ts.to_string_lossy().to_string();
    let dst = mp4.to_string_lossy().to_string();
    if !ts.is_file() {
        return Err(format!("NEMO-REC-409 源文件不存在：{src}"));
    }

    // 用户勾了压缩时，先把"他明确要的那个结果"放第一档；否则无损优先。
    let chain: &[Step] = if compress {
        &[Step::AvfHevc, Step::AvfCopy, Step::FfmpegCopy, Step::AvfHevcHq]
    } else {
        &[Step::AvfCopy, Step::FfmpegCopy, Step::AvfHevcHq]
    };

    let mut errs: Vec<String> = Vec::new();
    // 至少有一档「导出成功但产物自检不过」→ 最终报 NEMO-REC-412（产物校验）而不是 REC-409
    let mut verify_failed = false;
    for (i, step) in chain.iter().enumerate() {
        if i > 0 {
            // 半截产物必须先清掉，否则下一次导出会撞上已存在的输出
            let _ = std::fs::remove_file(mp4);
            log(&format!("[remux] 换用「{}」重试", step.label()));
        }
        // AVFoundation 的无损档在这台机器上是**随机**失败的（-12840），
        // 失败又只花 200ms，所以给它两次机会，代价可以忽略。
        let attempts = if *step == Step::AvfCopy { 2 } else { 1 };
        let mut last = String::new();
        let mut done = false;
        for a in 1..=attempts {
            let r = match step {
                Step::AvfCopy => export(&src, &dst, "AVAssetExportPresetPassthrough", log),
                Step::AvfHevc => export(&src, &dst, "AVAssetExportPresetHEVC1920x1080", log),
                Step::AvfHevcHq => export(&src, &dst, "AVAssetExportPresetHEVCHighestQuality", log),
                Step::FfmpegCopy => ffmpeg_copy(ts, mp4, log),
            };
            match r {
                // P1 自检（NEMO-REC-412）：导出命令说成功不算数 —— 产物必须是能打开的
                // mp4（开头 ftyp box + 至少一条视频轨）。判据与单测 `probe_remux_avf` 同源，
                // 但这里不锁具体编码（avc1 / hvc1 / hev1 / … 都算），只拒「打不开的 mp4」。
                // 自检不过按这一档失败处理：换下一档再试（ffmpeg 往往能救回来）。
                Ok(()) => match verify_mp4(mp4) {
                    Ok(()) => {
                        done = true;
                        break;
                    }
                    Err(why) => {
                        verify_failed = true;
                        last = format!("产物自检未通过：{why}");
                        log(&format!("[remux] 「{}」{last}", step.label()));
                        let _ = std::fs::remove_file(mp4);
                        if a < attempts {
                            continue;
                        }
                    }
                },
                Err(e) => {
                    last = e;
                    if a < attempts {
                        log(&format!("[remux] 「{}」第 {a} 次失败，重试：{last}", step.label()));
                        let _ = std::fs::remove_file(mp4);
                    }
                }
            }
        }
        if done {
            return Ok(step.mode());
        }
        errs.push(format!("{}：{last}", step.label()));
    }
    let _ = std::fs::remove_file(mp4);
    let joined = errs.join("；");
    if verify_failed {
        // 产物校验失败：码表 REC-412（ERROR）—— 上层保留 .ts，把原因写进任务 error
        crate::log::error("NEMO-REC-412", "remux.verify.failed", joined.clone())
            .subsystem(crate::log::Subsystem::Remux)
            .emit();
        return Err(format!("NEMO-REC-412 转封装产物校验不通过（已保留 .ts）：{joined}"));
    }
    crate::log::error("NEMO-REC-409", "remux.failed", joined.clone())
        .subsystem(crate::log::Subsystem::Remux)
        .emit();
    Err(format!("NEMO-REC-409 {joined}"))
}

/// 产物自检（P1 · 设计 §6「判据」）：读回刚导出的 mp4，必须满足
///   ① 开头第 4..8 字节是 `ftyp` box（不是 mp4 就一定没有）；
///   ② 能搜到一条视频 sample entry（avc1 / hvc1 / hev1 / mp4v / av01 / vp09）。
/// 只认「能不能打开」，不判画质/编码选择 —— 那由调用方的 `mode` 与单测锁。
fn verify_mp4(path: &Path) -> Result<(), String> {
    // 失败原因只写「哪里不对」—— 码是调用方固定的 NEMO-REC-412（见 `to_mp4`）
    fn vfail(why: impl Into<String>) -> Result<(), String> {
        Err(why.into())
    }
    let bytes = std::fs::read(path).map_err(|e| format!("读不到产物：{e}"))?;
    if bytes.len() < 12 {
        return vfail(format!("产物太小（{} 字节）", bytes.len()));
    }
    if &bytes[4..8] != b"ftyp" {
        return vfail("开头不是 ftyp box");
    }
    let mut found = false;
    for pat in [b"avc1".as_slice(), b"hvc1", b"hev1", b"mp4v", b"av01", b"vp09"] {
        if bytes.windows(pat.len()).any(|w| w == pat) {
            found = true;
            break;
        }
    }
    if !found {
        return vfail("找不到视频轨（没有 avc1/hvc1/hev1/mp4v/av01/vp09 sample entry）");
    }
    Ok(())
}

/// 外部 ffmpeg 的 `-c copy`：容器换掉，码流一字节不动。
///
/// **一定要按绝对路径找**：从 LaunchServices 起来的 GUI 进程 PATH 只有
/// `/usr/bin:/bin:/usr/sbin:/sbin`，`Command::new("ffmpeg")` 必然 ENOENT ——
/// 这一条曾经把"依赖外部 ffmpeg"这个方案直接否掉，其实否掉的是"盲调命令"。
fn ffmpeg_bin() -> Option<std::path::PathBuf> {
    let mut cands: Vec<std::path::PathBuf> = Vec::new();
    if let Ok(p) = std::env::var("NEMO_FFMPEG") {
        if !p.trim().is_empty() {
            cands.push(p.into());
        }
    }
    // 将来若要打进 App 包，放 Resources/ 或 MacOS/ 都能被这里认出来，不用改代码
    if let Ok(exe) = std::env::current_exe() {
        if let Some(contents) = exe.parent().and_then(|p| p.parent()) {
            cands.push(contents.join("Resources/ffmpeg"));
            cands.push(contents.join("MacOS/ffmpeg"));
        }
    }
    for p in ["/opt/homebrew/bin/ffmpeg", "/usr/local/bin/ffmpeg", "/opt/local/bin/ffmpeg"] {
        cands.push(std::path::PathBuf::from(p));
    }
    cands.into_iter().find(|p| p.is_file())
}

fn ffmpeg_copy(ts: &Path, mp4: &Path, log: &dyn Fn(&str)) -> Result<(), String> {
    let Some(bin) = ffmpeg_bin() else {
        let msg = "找不到 ffmpeg（试过 homebrew/usr/local 的标准路径）";
        crate::log::warn_code("NEMO-REC-410", "remux.ffmpeg.missing", msg)
            .subsystem(crate::log::Subsystem::Remux)
            .emit();
        return Err(msg.into());
    };
    // -movflags +faststart：把 moov 挪到文件头，预览/拖动秒开（等价于 shouldOptimizeForNetworkUse）
    let out = std::process::Command::new(&bin)
        .args(["-hide_banner", "-loglevel", "error", "-y"])
        .arg("-i")
        .arg(ts)
        .args(["-c", "copy", "-movflags", "+faststart"])
        .arg(mp4)
        .output()
        .map_err(|e| format!("NEMO-REC-409 ffmpeg 起不来（{}）：{e}", bin.display()))?;
    if out.status.success() && mp4.is_file() {
        log(&format!("[remux] ffmpeg -c copy 完成（{}）", bin.display()));
        return Ok(());
    }
    let err = String::from_utf8_lossy(&out.stderr);
    let tail: String = err.lines().rev().take(3).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join(" / ");
    let msg = format!("ffmpeg 退出码 {:?}：{}", out.status.code(), tail.trim());
    crate::log::error("NEMO-REC-409", "remux.failed", msg.clone())
        .subsystem(crate::log::Subsystem::Remux)
        .field("stage", "ffmpeg_copy")
        .emit();
    Err(msg)
}

/// 跑一次 AVAssetExportSession 并等它落地。
///
/// 为什么是"轮询 status"而不是"在 completion block 里收口"：
/// 我们要的是一个同步返回的函数（调用方在录制线程里，不想再背一层状态机）。
/// 轮询 `status` 是 AVFoundation 支持的用法，且躲开了 block 回调线程的坑
/// （完成回调在任意 queue 上跑，从那里唤醒 condvar 也不是不行，但没必要）。
fn export(src: &str, dst: &str, preset: &str, log: &dyn Fn(&str)) -> Result<(), String> {
    unsafe {
        let ns_url_file = sel("fileURLWithPath:");
        let src_url: *mut c_void = call1(
            cls("NSURL"),
            ns_url_file,
            nsstr(src),
        );
        if src_url.is_null() {
            return Err("NEMO-REC-409 构造源 URL 失败".into());
        }
        let asset: *mut c_void = call2(
            cls("AVURLAsset"),
            sel("URLAssetWithURL:options:"),
            src_url,
            std::ptr::null_mut::<c_void>(),
        );
        if asset.is_null() {
            return Err("NEMO-REC-409 AVURLAsset 创建失败".into());
        }
        // 先把 asset 的轨道信息逼它解析出来，再建导出会话。
        //
        // 这一步是**必要条件**，不是保险：`AVAssetExportSession` 建好之后自己会异步
        // 去读源，而 TS 的轨道信息要扫描整条流才能确定。我们随即开始轮询 status，
        // 于是经常在"asset 还没 ready"的窗口里就去建会话 —— 症状是 200ms 内直接
        // FAILED，错误只有一句 `-12840`（没有任何说明）。实测同一份文件
        // 连着跑会时好时坏，就是撞这个窗口。`tracks` 是同步读取，返回时已经解析完。
        let tracks: *mut c_void = call0(asset, sel("tracks"));
        let n_tracks: usize = if tracks.is_null() { 0 } else { call0(tracks, sel("count")) };
        log(&format!("[remux] 源轨道数={n_tracks}"));
        if n_tracks == 0 {
            return Err("NEMO-REC-409 源里没有可识别的轨道（扫描失败）".into());
        }
        // 必须 **先 alloc 再 init**：直接在类对象上发 `initWithAsset:presetName:`
        // 会抛 NSException（doesNotRecognizeSelector），而 ObjC 异常穿过 Rust 栈帧
        // 时编译器不会替你接 —— 现场是 `Rust cannot catch foreign exceptions` + SIGABRT。
        let alloc: *mut c_void = call0(cls("AVAssetExportSession"), sel("alloc"));
        let session: *mut c_void = call2(
            alloc,
            sel("initWithAsset:presetName:"),
            asset,
            nsstr(preset),
        );
        if session.is_null() {
            return Err(format!("NEMO-REC-409 导出器不支持该预设（{preset}）"));
        }
        let out_url: *mut c_void = call1(cls("NSURL"), ns_url_file, nsstr(dst));
        let _: () = call1(session, sel("setOutputURL:"), out_url);
        // AVFileTypeMPEG4 的常量值就是 @"public.mpeg-4"（不需要把常量符号取出来）
        let _: () = call1(session, sel("setOutputFileType:"), nsstr("public.mpeg-4"));
        // shouldOptimizeForNetworkUse = YES：把 moov 挪到文件头，边下边播/预览秒开
        let _: () = call1(session, sel("setShouldOptimizeForNetworkUse:"), 1u8);

        // completion handler 必须给一个真 block（传 NULL 会在完成时炸）。
        // **不能回收**：我们从 status==Completed 就返回，而 AVFoundation 是在
        // 翻状态之后才回调的 —— 谁也说不准哪个先到。一个块几十字节，
        // 漏掉它比野指针崩掉划算得多。
        let block = block2::RcBlock::new(move || {});
        let bp: *mut c_void = &*block as *const _ as *mut c_void;
        let _: () = call1(session, sel("exportAsynchronouslyWithCompletionHandler:"), bp);
        std::mem::forget(block);

        let start = Instant::now();
        let mut last = -1i64;
        loop {
            let st: i64 = call0(session, sel("status"));
            if st != last {
                log(&format!("[remux] 预设={preset} 状态 {last} → {st}"));
                last = st;
            }
            match st {
                STATUS_COMPLETED => return Ok(()),
                STATUS_FAILED | STATUS_CANCELLED => {
                    // 用 `description` 而不是 `localizedDescription`：
                    // 后者只给一句 "The operation could not be completed"，
                    // 真正的原因（NSLocalizedFailureReason / NSUnderlyingError，
                    // 例如"音频编码 mp4 装不下"）全在 userInfo 里，
                    // 只有 `description` 会把它一起打出来。
                    let err: *mut c_void = call0(session, sel("error"));
                    let msg = if err.is_null() {
                        format!("导出失败（status={st}，无错误信息）")
                    } else {
                        let d: *mut c_void = call0(err, sel("description"));
                        let p: *const c_char = if d.is_null() {
                            std::ptr::null()
                        } else {
                            call0(d, sel("UTF8String"))
                        };
                        if p.is_null() {
                            format!("导出失败（status={st}）")
                        } else {
                            std::ffi::CStr::from_ptr(p).to_string_lossy().into_owned()
                        }
                    };
                    log(&format!("[remux] 预设={preset} 失败：{msg}"));
                    return Err(msg);
                }
                _ => {}
            }
            if start.elapsed() > TIMEOUT {
                let _: () = call0(session, sel("cancelExport"));
                let msg = format!("NEMO-REC-411 转封装超时（{} 分钟），保留 .ts", TIMEOUT.as_secs() / 60);
                crate::log::error("NEMO-REC-411", "remux.timeout", msg.clone())
                    .subsystem(crate::log::Subsystem::Remux)
                    .field("timeout_secs", TIMEOUT.as_secs())
                    .emit();
                return Err(msg);
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }
}

#[cfg(test)]
mod tests {
    /// ts→mp4 真机探针：拿一段真的 MPEG-TS 跑一遍，按三条判据验收。
    ///
    /// 跑法：
    ///   NEMO_TEST_TS=/tmp/kt-test.ts cargo test -- --ignored --nocapture probe_remux_avf
    ///
    /// 这条和 `mpv::ffi::tests::probe_remux_in_process` 是一对：
    /// 那条证明了「借 libmpv 编码模式做 copy 走不通」，这条证明「AVFoundation 走得通」。
    /// 保留失败的那条不是留念 —— 它是"为什么不用那个看起来更省事的方案"的唯一凭证。
    #[test]
    #[ignore = "需要 NEMO_TEST_TS=本地 .ts 路径"]
    fn probe_remux_avf() {
        let Ok(src) = std::env::var("NEMO_TEST_TS") else {
            eprintln!("跳过：没设 NEMO_TEST_TS");
            return;
        };
        let out = std::env::var("NEMO_TEST_OUT").unwrap_or_else(|_| "/tmp/kt-remux-avf.mp4".into());
        let _ = std::fs::remove_file(&out);
        let ts = std::path::PathBuf::from(&src);
        let mp4 = std::path::PathBuf::from(&out);
        // NEMO_TEST_COMPRESS=1 走 HEVC 重编码那条（网页「压缩」开关对应的路）。
        // 两条都得单独跑一遍：passthrough 通了不代表压缩路通，反之亦然。
        let compress = std::env::var("NEMO_TEST_COMPRESS").map(|v| v == "1").unwrap_or(false);
        let mode = super::to_mp4(&ts, &mp4, compress, &|s| eprintln!("{s}")).expect("转封装失败");

        let size = std::fs::metadata(&mp4).map(|m| m.len()).unwrap_or(0);
        let src_size = std::fs::metadata(&ts).map(|m| m.len()).unwrap_or(0);
        eprintln!("[remux] 方式={mode} 输出={out} 体积={size}（源 {src_size}）");
        assert!(size > 0, "输出文件是 0 字节");
        assert!(size > src_size / 2, "输出比源小太多（{size} vs {src_size}），流可能被丢了");

        let bytes = std::fs::read(&mp4).expect("读不到输出文件");
        assert_eq!(&bytes[4..8], b"ftyp", "开头不是 ftyp box，这不是 mp4");
        let has = |pat: &[u8]| bytes.windows(pat.len()).any(|w| w == pat);
        // 视频 sample entry 的名字**必须对上实际走通的那条路**：
        //   passthrough → avc1（h264 原样搬，没重编码）
        //   hevc/hevc-hq → hvc1 或 hev1（重编码成 HEVC）
        // 写死 avc1 会让压缩路永远判红；反过来写死"有视频轨就行"，就抓不到
        // "说好无损、实际偷偷重编码了"。
        let (vcodec_ok, want) = if mode == "passthrough" {
            (has(b"avc1"), "avc1")
        } else {
            (has(b"hvc1") || has(b"hev1"), "hvc1/hev1")
        };
        eprintln!("[remux] ftyp 存在，视频轨={vcodec_ok} 音频轨={}", has(b"mp4a"));
        assert!(vcodec_ok, "视频轨没搬过来：方式={mode}，期望 {want} sample entry");
        assert!(has(b"mp4a"), "没有 mp4a：音频轨丢了");
    }
}
