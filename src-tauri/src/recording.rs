//! 录制任务管理器（仅内嵌内核可用时参与工作）。
//!
//! 设计要点原样继承 Swift 版（`mac-app/RecordingManager.swift`，587 行），
//! 每一条都是踩出来的，不是设计洁癖：
//!
//! 1. **观看与录制彻底分离**：每个录制任务是独立的 headless mpv 实例
//!    （`vo=null` / `ao=null`），不占画面不占声卡，与主播放完全解耦。
//! 2. **零转码流拷贝**：`stream-record` 把网络流字节级落盘为 `.ts`，CPU 近乎为零。
//!    这是「5 路并发 + 观看互不干扰」的基石。
//! 3. **任务落盘**到 `<data_root>/recordings.json`，重启后能恢复「计划中」任务的
//!    定时启动；录制中任务重启后标为中断。
//! 4. 软上限 5 路并发 + 磁盘余量 10 GB 拦截，超限给明确文案。
//!
//! 与 Swift 版的差异（一条，不影响录制正确性）：
//!   * 桌面通知：Swift 直接 UNUserNotificationCenter；这里走 tauri-plugin-notification，
//!     权限未授予时静默跳过（录制本身不受影响）。
//!
//! 2026-12-14 补：**ts→mp4 转封装终于实现了**（`remux.rs`）。
//! 之前这里写的是"没做，选 mp4 也先照常录成 .ts" —— 事实是那句注释连"再尝试 remux"
//! 都没兑现（代码里 `if format == "mp4" { "ts" } else { "ts" }`，两条分支同一个值），
//! 用户实测"录完了还是 ts 后缀"。现在 `stream-record` 依旧落 .ts（零转码的基石），
//! 录完之后按 `format` 决定要不要搬进 mp4 容器。

use once_cell::sync::Lazy;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::ffi::{c_char, c_void, CStr};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::AppHandle;

use crate::mpv::ffi;

pub const MAX_CONCURRENT: usize = 5;
/// 磁盘余量下限：低于这个数不再开新任务
pub const MIN_FREE_BYTES: u64 = 10 * 1024 * 1024 * 1024;
/// 「这段录制到底有没有内容」的分界线（Swift 版同名常量 64KB）。
///
/// 为什么要有它：`END_FILE` 的原因不能当"成功了没有"用。上游掉线在第 55 分钟和
/// 一开始就没数据，在事件层长得一模一样（都是 reason=ERROR），但前者是一个能看的文件，
/// 后者什么都不是。判据只能落到**文件大小**上。
const MIN_USEFUL_BYTES: u64 = 64 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecTask {
    pub id: String,
    pub channel: String,
    pub title: String,
    pub url: String,
    pub format: String,
    /// queued | recording | done | failed | interrupted
    pub status: String,
    /// 计划开始（epoch ms；0 = 立即）
    pub start_at: f64,
    pub started_at: f64,
    pub ended_at: f64,
    /// 计划时长（秒；0 = 手停为止）
    pub stop_after: f64,
    pub file: String,
    pub size: i64,
    pub error: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub compress: Option<bool>,
}

impl RecTask {
    fn new(id: String, channel: &str, title: &str, url: &str, format: &str, start_at: f64, stop_after: f64) -> Self {
        RecTask {
            id,
            channel: channel.into(),
            title: title.into(),
            url: url.into(),
            format: format.into(),
            status: "queued".into(),
            start_at,
            started_at: 0.0,
            ended_at: 0.0,
            stop_after,
            file: String::new(),
            size: 0,
            error: String::new(),
            compress: None,
        }
    }
}

struct State {
    tasks: Vec<RecTask>,
    /// 正在跑的录制器：task id → (mpv 句柄, 停止标记)。
    /// 句柄必须留着：`rec-stop` 要真的给内核发 `stop` 命令，
    /// 只置标记不停内核 = 文件一直长、用户以为停了。
    running: Vec<(String, usize, Arc<AtomicBool>)>,
}

static STATE: Lazy<Mutex<State>> = Lazy::new(|| Mutex::new(State { tasks: Vec::new(), running: Vec::new() }));

fn now_ms() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as f64).unwrap_or(0.0)
}

fn persist_path(app: &AppHandle) -> PathBuf {
    crate::paths::data_root(app).join("recordings.json")
}

fn persist(app: &AppHandle) {
    let st = STATE.lock().unwrap();
    if let Ok(s) = serde_json::to_string_pretty(&st.tasks) {
        let p = persist_path(app);
        if let Some(d) = p.parent() {
            if let Err(e) = std::fs::create_dir_all(d) {
                crate::log::error("NEMO-REC-413", "rec.dir.unwritable", format!("录制数据目录不可写：{e}"))
                    .subsystem(crate::log::Subsystem::Rec)
                    .emit();
            }
        }
        if let Err(e) = std::fs::write(&p, s) {
            crate::log::error("NEMO-REC-413", "rec.dir.unwritable", format!("recordings.json 写入失败：{e}"))
                .subsystem(crate::log::Subsystem::Rec)
                .emit();
        }
    }
}

/// 读回任务列表（`restore` 的纯文件部分，抽出来给 T13 单测直接喂路径）。
///
/// 返回 `None` = 文件不在 / 坏到连改名都失败（**宁可不写**，也不覆盖那唯一的坏文件）；
/// 返回 `Some(vec![])` = 坏文件已改名留档（`recordings.json.corrupt-<ts>`）+ 落 `NEMO-REC-414`。
fn restore_file(p: &std::path::Path) -> Option<Vec<RecTask>> {
    let text = std::fs::read_to_string(p).ok()?;
    match serde_json::from_str::<Vec<RecTask>>(&text) {
        Ok(t) => Some(t),
        Err(e) => {
            // 坏文件先改名留档（`recordings.json.corrupt-<ts>`），**绝不能被后面的 persist() 直接覆盖** ——
            // 否则「历史记录」永久丢失，而且用户完全无感（B-05①）。
            let bak = p.with_file_name(format!("recordings.json.corrupt-{}", now_ms() as u64));
            let renamed = std::fs::rename(p, &bak);
            crate::log::error(
                "NEMO-REC-414",
                "rec.tasks.corrupt",
                format!("recordings.json 解析失败，已留档坏文件：{e}"),
            )
            .subsystem(crate::log::Subsystem::Rec)
            .field("backup_ok", renamed.is_ok())
            .field("backup_len", bak.to_string_lossy().len() as u64)
            .emit();
            if renamed.is_err() {
                // 改名都失败（权限/文件锁）：宁可不写，也不覆盖掉那唯一的坏文件
                return None;
            }
            Some(Vec::new())
        }
    }
}

/// 启动时载入。上次没跑完的「录制中」任务标为 interrupted —— 文件是半截的，
/// 不能让用户以为还在录。
pub fn restore(app: &AppHandle) {
    let p = persist_path(app);
    let Some(mut tasks) = restore_file(&p) else { return };
    for t in tasks.iter_mut() {
        if t.status == "recording" || t.status == "remuxing" {
            t.status = "interrupted".into();
            t.error = "应用重启，任务已中断".into();
        }
    }
    STATE.lock().unwrap().tasks = tasks;
    persist(app);
    schedule(app.clone());
}

/// 定时器：每 5 秒看一次「到点该起的任务」。
fn schedule(app: AppHandle) {
    std::thread::Builder::new()
        .name("nemo.rec.sched".into())
        .spawn(move || loop {
            std::thread::sleep(Duration::from_secs(5));
            let due: Vec<String> = {
                let st = STATE.lock().unwrap();
                st.tasks
                    .iter()
                    .filter(|t| t.status == "queued" && t.start_at <= now_ms())
                    .map(|t| t.id.clone())
                    .collect()
            };
            for id in due {
                if let Err(e) = start_task(&app, &id) {
                    // 起不来就把任务置 failed 并写明原因，不再「永远 queued、每 5s 空转」（B-05②）
                    if mark_start_failed(&id, &e) {
                        persist(&app);
                    }
                }
            }
        })
        .ok();
}

/// 「预约到点起不来」的统一处置：置 `failed` + 写原因 + 落 `NEMO-REC-415`。
/// 返回 true = 这一次真的把它从 `queued` 翻成了 `failed`（调用方据此 `persist`）。
///
/// 抽成不带 `AppHandle` 的函数：T14 直接调它（`persist` 那半步要 app，单测不验写盘，
/// 只验「状态翻了 + 有一条 REC-415」）。
fn mark_start_failed(id: &str, err: &str) -> bool {
    let marked = {
        let mut st = STATE.lock().unwrap();
        match st.tasks.iter_mut().find(|t| t.id == id) {
            Some(t) if t.status == "queued" => {
                t.status = "failed".into();
                t.error = format!("预约到点起不来：{err}");
                t.ended_at = now_ms();
                true
            }
            _ => false,
        }
    };
    if marked {
        crate::log::warn_code("NEMO-REC-415", "rec.start.failed", format!("预约任务起不来：{err}"))
            .subsystem(crate::log::Subsystem::Rec)
            .field("task_id", id.to_string())
            .field("err", err.to_string())
            .emit();
    }
    marked
}

pub fn list() -> Vec<RecTask> {
    STATE.lock().unwrap().tasks.clone()
}

pub fn create(
    app: &AppHandle,
    url: &str,
    channel: &str,
    title: &str,
    format: &str,
    start_at: f64,
    stop_after: f64,
    compress: bool,
) -> Result<String, String> {
    // 归码放串首（`NEMO-REC-4xx`），由 bridge 的统一出口 `report_err` 落一次日志 + 发 nemo-err
    // —— 这里不再手工 warn_code，否则一个失败两条日志、两个 event_id。
    if !crate::mpv::available() {
        return Err("NEMO-REC-401 录制仅内嵌版可用".into());
    }
    {
        let st = STATE.lock().unwrap();
        let active = st.running.len();
        if active >= MAX_CONCURRENT {
            return Err(format!("NEMO-REC-402 已在录制 {active} 路，最多 {MAX_CONCURRENT} 路并发"));
        }
    }
    let free = free_bytes(&crate::paths::recording_root(app));
    if free < MIN_FREE_BYTES {
        return Err(format!("NEMO-REC-403 磁盘余量不足 10 GB，已拒绝新任务（free_bytes={free}）"));
    }

    let id = format!("rec-{}", now_ms() as i64);
    let mut t = RecTask::new(id.clone(), channel, title, url, format, start_at, stop_after);
    t.compress = Some(compress);
    {
        let mut st = STATE.lock().unwrap();
        st.tasks.push(t);
    }
    persist(app);
    // startAt 在 1 秒内就到点的当成立即开始（否则调度器要等最多 5 秒，
    // 用户点「录制」时已经有半分钟节目没了）
    if start_at <= now_ms() + 1000.0 {
        start_task(app, &id)?;
    }
    Ok(id)
}

fn start_task(app: &AppHandle, id: &str) -> Result<(), String> {
    let lib = ffi::load().ok_or("NEMO-MPV-104 播放内核不可用")?;

    let mut task = {
        let mut st = STATE.lock().unwrap();
        let root = crate::paths::recording_root(app);
        let Some(idx) = st.tasks.iter().position(|t| t.id == id) else {
            return Err("NEMO-REC-404 任务不存在".into());
        };
        if st.tasks[idx].status != "queued" {
            return Ok(());
        }
        // 文件名：日期_频道_标题.ts，全角字符与斜杠要清掉
        let stamp = chrono_like(now_ms());
        let base = format!("{stamp}_{}_{}", task_slug(&st.tasks[idx].channel), task_slug(&st.tasks[idx].title));
        // 扩展名恒为 .ts —— `stream-record` 是把网络字节**原样**落盘，
        // HLS/TS 源落下来就是 MPEG-TS，这里没有"选 mp4 就直接录 mp4"的可能
        // （那需要转码路径，会把 5 路并发的零 CPU 优势全丢掉）。
        // mp4 由录完之后的一次转封装产出，见本文件末尾 `finish` / `remux_async`。
        let ext = "ts";
        let file = root.join(format!("{base}.{ext}"));
        st.tasks[idx].file = file.to_string_lossy().into_owned();
        st.tasks[idx].status = "recording".into();
        st.tasks[idx].started_at = now_ms();
        st.tasks[idx].clone()
    };

    let h = unsafe { (lib.mpv_create)() };
    if h.is_null() {
        return fail(app, id, "播放内核创建失败");
    }
    let set = |k: &str, v: &str| {
        let (ck, cv) = (ffi::cstr(k), ffi::cstr(v));
        unsafe { (lib.mpv_set_option_string)(h, ck.as_ptr(), cv.as_ptr()) };
    };
    // 录制专用配置：无画面无声音，其余网络参数与主播放一致
    set("terminal", "no");
    set("msg-level", "all=no");
    set("vo", "null");
    set("ao", "null");
    set("idle", "no");
    set("keep-open", "no");
    set("cache", "yes");
    set("demuxer-max-bytes", "32MiB");
    set("network-timeout", "15");
    set("ytdl", "no");
    set("demuxer-lavf-o", "reconnect_streamed=1,reconnect_delay_max=3,http_multiple=1");
    set(
        "user-agent",
        "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 \
         (KHTML, like Gecko) Version/17.0 Safari/605.1.15",
    );
    // ⚠️ stream-record 必须在 mpv_initialize 之前设：初始化后选项冻结，
    // 之后再设会静默失败（Swift 版实测「文件 0 字节」的根因）。
    set("stream-record", &task.file);

    let rc = unsafe { (lib.mpv_initialize)(h) };
    if rc < 0 {
        unsafe { (lib.mpv_terminate_destroy)(h) };
        return fail(app, id, "内核初始化失败");
    }

    let (a, b, c) = (ffi::cstr("loadfile"), ffi::cstr(&task.url), ffi::cstr("replace"));
    let argv: [*const c_char; 4] = [a.as_ptr(), b.as_ptr(), c.as_ptr(), std::ptr::null()];
    if unsafe { (lib.mpv_command)(h, argv.as_ptr()) } < 0 {
        unsafe { (lib.mpv_terminate_destroy)(h) };
        return fail(app, id, "loadfile 失败");
    }

    let stop_flag = Arc::new(AtomicBool::new(false));
    {
        let mut st = STATE.lock().unwrap();
        st.running.push((id.to_string(), h as usize, Arc::clone(&stop_flag)));
    }

    // stopAfter：到点自己停
    if task.stop_after > 0.0 {
        let app2 = app.clone();
        let id2 = id.to_string();
        let secs = task.stop_after;
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs_f64(secs));
            let _ = stop(&app2, &id2);
        });
    }

    // 事件线程：等 END_FILE（错误/手动停/EOF 都在这里收口）
    let app3 = app.clone();
    let id3 = id.to_string();
    let handle = h as usize;
    std::thread::Builder::new()
        .name(format!("nemo.rec.{id}"))
        .spawn(move || {
            let h = handle as *mut c_void;
            // END_FILE 的"原因"先攒着，不收口 —— 收口要看文件大小，那是 finish 的事。
            // 原来这里一遇 reason=ERROR 就直接 fail()，于是"掉线在第 55 分钟"也被判失败，
            // 用户手上明明有一个能看的文件，界面却写着失败并弹「录制失败」。
            let mut err: Option<String> = None;
            loop {
                let ev = unsafe { (lib.mpv_wait_event)(h, -1.0) };
                if ev.is_null() {
                    break;
                }
                let ev = unsafe { &*ev };
                if ev.event_id == ffi::MPV_EVENT_END_FILE {
                    err = unsafe {
                        if ev.data.is_null() {
                            None
                        } else {
                            let ef = &*(ev.data as *const ffi::MpvEventEndFile);
                            if ef.reason == ffi::MPV_END_FILE_REASON_ERROR {
                                Some(
                                    CStr::from_ptr((lib.mpv_error_string)(ef.error))
                                        .to_string_lossy()
                                        .into_owned(),
                                )
                            } else {
                                None
                            }
                        }
                    };
                    break;
                }
                if ev.event_id == ffi::MPV_EVENT_SHUTDOWN {
                    break;
                }
            }
            unsafe { (lib.mpv_terminate_destroy)(h) };
            finish(&app3, &id3, err);
        })
        .ok();

    task.status = "recording".into();
    Ok(())
}

/// 取消「排队中」的任务：还没开始录，不碰内核，只改状态 + 落盘。
///
/// 为什么单独一条而不是复用 stop：`stop` 先要在 running 里找句柄（只有开始录的
/// 任务才有），排队任务找不到就直接返回「任务未在录制中」；JS 列表里排队条目
/// 那颗「取消」按钮发的 `rec-cancel` 在 Swift/Rust 两侧都没人接（2026-12-16 补，
/// 见 docs/bridge-actions.json 与 bridge-contract 测试）。
/// 状态与 `stop` 里对排队任务的处理保持一致：done + 说明文案。
pub fn cancel(app: &AppHandle, id: &str) -> Result<(), String> {
    {
        let mut st = STATE.lock().unwrap();
        let Some(t) = st.tasks.iter_mut().find(|t| t.id == id) else {
            return Err("NEMO-REC-404 任务不存在".into());
        };
        if t.status != "queued" {
            return Err("NEMO-REC-405 只能取消排队中的任务".into());
        }
        t.status = "done".into();
        t.error = "已取消（尚未开始）".into();
        t.ended_at = now_ms();
    }
    persist(app);
    Ok(())
}

pub fn stop(app: &AppHandle, id: &str) -> Result<(), String> {
    let lib = ffi::load().ok_or("NEMO-MPV-104 播放内核不可用")?;
    let _ = lib;
    // 停止靠 mpv 的 shutdown：事件线程收到 SHUTDOWN 后收口。
    // 这里没有 Player 句柄，用「标记 + command stop」两条腿：先标记，
    // 事件线程的 END_FILE 会走正常收口路径。
    let (flag, handle) = {
        let mut st = STATE.lock().unwrap();
        let Some(entry) = st.running.iter().position(|(tid, _, _)| tid == id) else {
            return Err("NEMO-REC-406 任务未在录制中".into());
        };
        let (_, handle, flag) = st.running.remove(entry);
        if let Some(t) = st.tasks.iter_mut().find(|t| t.id == id) {
            if t.status == "queued" {
                t.status = "done".into();
                t.error = "已取消（尚未开始）".into();
            }
        }
        (flag, handle)
    };
    flag.store(true, Ordering::SeqCst);
    // 真停内核：stop 命令会让事件线程收到 END_FILE（reason=STOP）后收口
    let stop = ffi::cstr("stop");
    let argv = [stop.as_ptr(), std::ptr::null()];
    unsafe { (lib.mpv_command)(handle as *mut c_void, argv.as_ptr()) };
    persist(app);
    Ok(())
}

fn fail(app: &AppHandle, id: &str, msg: &str) -> Result<(), String> {
    crate::log::error("NEMO-REC-407", "rec.failed", msg.to_string())
        .subsystem(crate::log::Subsystem::Rec)
        .field("task_id", id)
        .emit();
    {
        let mut st = STATE.lock().unwrap();
        if let Some(t) = st.tasks.iter_mut().find(|t| t.id == id) {
            t.status = "failed".into();
            t.error = msg.to_string();
            t.ended_at = now_ms();
        }
        st.running.retain(|(tid, _, _)| tid != id);
    }
    persist(app);
    notify(app, "录制失败", msg);
    Err(msg.to_string())
}

/// 收口一个录制任务：定状态、量体积、决定要不要转封装。
///
/// **锁内只做判断与快照**。转封装要跑几十秒到几分钟，绝不能握着 STATE 的锁——
/// 那把锁被网页每 2 秒的 `rec-list` 抢着用，卡住它等于录制面板整页失去响应。
fn finish(app: &AppHandle, id: &str, err: Option<String>) {
    // 要转封装的话，这里带出三个路径参数
    struct Job {
        ts: PathBuf,
        mp4: PathBuf,
        compress: bool,
        title: String,
    }
    let mut notify_text = "录制完成";
    let notify_body;
    let job = {
        let mut st = STATE.lock().unwrap();
        st.running.retain(|(tid, _, _)| tid != id);
        let Some(t) = st.tasks.iter_mut().find(|t| t.id == id) else {
            return;
        };
        t.ended_at = now_ms();
        t.size = std::fs::metadata(&t.file).map(|m| m.len() as i64).unwrap_or(0);
        let got_something = t.size as u64 >= MIN_USEFUL_BYTES;
        notify_body = t.title.clone();

        // ① 一点东西都没录到 → 失败（不管 END_FILE 说什么，没有内容就是失败）
        if !got_something {
            t.status = "failed".into();
            t.error = match err {
                Some(e) => format!("源没有数据（{e}）"),
                None => "源没有数据".into(),
            };
            crate::log::error("NEMO-REC-407", "rec.failed", t.error.clone())
                .subsystem(crate::log::Subsystem::Rec)
                .field("task_id", id)
                .field("size", t.size)
                .emit();
            notify_text = "录制失败";
            None
        }
        // ② 录到东西了，但中途出错 → 保留文件、把原因写进 error，照常收口
        else {
            if let Some(e) = err {
                t.error = format!("录制中断（{e}），文件已保留");
                notify_text = "录制结束（有错误）";
            }
            // ③ 选了 mp4 就走一次转封装
            let is_ts = t.file.ends_with(".ts");
            if t.format == "mp4" && is_ts {
                let ts = PathBuf::from(&t.file);
                let mp4 = ts.with_extension("mp4");
                t.status = "remuxing".into();
                append(app, &format!("[rec] {} 录完 {} 字节，开始转封装 → {}", t.id, t.size, mp4.display()));
                Some(Job { ts, mp4, compress: t.compress == Some(true), title: t.title.clone() })
            } else {
                if t.status == "recording" {
                    t.status = "done".into();
                }
                None
            }
        }
    };

    persist(app);
    match job {
        Some(j) => remux_async(app.clone(), id.to_string(), j.ts, j.mp4, j.compress, j.title),
        None => notify(app, notify_text, &notify_body),
    }
}

/// 转封装线程。成功后**删掉源 .ts**并把任务指向 mp4；失败保留 .ts 并把原因写进 error。
///
/// 为什么要删 .ts：一份 1 小时 1080p 的录制约 2～4 GB，留着中间产物等于把磁盘预算砍半。
/// 只有在转封装**明确成功**之后才删 —— 顺序反了（先删再转）遇到失败就是一个文件都没有。
fn remux_async(app: AppHandle, id: String, ts: PathBuf, mp4: PathBuf, compress: bool, title: String) {
    std::thread::Builder::new()
        .name(format!("nemo.remux.{id}"))
        .spawn(move || {
            let t0 = std::time::Instant::now();
            // 转封装实现只有 macOS 有（remux.rs 整文件 cfg(macos)，走 AVFoundation）。
            // 非 macOS 保留同一收口路径但如实报错（任务仍标 done、.ts 原样保留），
            // 与 view.rs 里那批 `#[cfg(not(target_os = "macos"))]` 桩保持同一口径：
            // 官方已不支持 Windows（2026-12-16 04558ec），这里只为不让 `crate::remux`
            // 变成无条件引用 mac-only 模块的硬缺口。
            #[cfg(target_os = "macos")]
            let r = crate::remux::to_mp4(&ts, &mp4, compress, &|s| append(&app, s));
            #[cfg(not(target_os = "macos"))]
            let r: Result<&'static str, String> = {
                let _ = (&ts, &mp4, compress);
                Err("NEMO-REC-409 当前平台不支持 mp4 转封装（仅 macOS 走 AVFoundation）".into())
            };
            let cost = t0.elapsed().as_secs_f32();
            let note = match r {
                Ok(mode) => {
                    let size = std::fs::metadata(&mp4).map(|m| m.len() as i64).unwrap_or(0);
                    // 删源放在改状态之前：先确认 mp4 真的在，再动手删（删不掉要留痕：REC-417）
                    if let Err(e) = std::fs::remove_file(&ts) {
                        crate::log::warn_code(
                            "NEMO-REC-417",
                            "rec.file.remove_failed",
                            format!("转封装成功但旧 ts 删不掉：{e}"),
                        )
                        .subsystem(crate::log::Subsystem::Rec)
                        .field("kind", "ts_after_remux")
                        .emit();
                    }
                    let mut st = STATE.lock().unwrap();
                    if let Some(t) = st.tasks.iter_mut().find(|t| t.id == id) {
                        t.file = mp4.to_string_lossy().into_owned();
                        let before = t.size;
                        t.size = size;
                        t.status = "done".into();
                        // 走通的路径与用户的选择不一致时，必须说出来 —— 否则用户会以为
                        // "压缩开关没生效"或"说好的无损呢"是 bug。两种情况都不是失败：
                        // 文件是好的，只是换了个方式得到。
                        match (compress, mode) {
                            (true, "passthrough") => {
                                t.error = "HEVC 压缩不可用，已按无损转封装".into()
                            }
                            (false, "hevc-hq") => {
                                t.error = "无损转封装失败（源编码 mp4 装不下），已重编码，画质有损".into()
                            }
                            // 「压缩」在这台机器上会**变大**：实测一条 3.3 Mbps 的 CCTV 流，
                            // HEVC 1920x1080 预设输出 7.7 Mbps，体积翻 2.3 倍。
                            // 原版 Swift 用的是同一个预设，所以这是对齐不是回归 ——
                            // 但用户看到"压缩了反而更大"一定会以为是 bug，得当面说清。
                            (true, _) if size > before && before > 0 => {
                                t.error = format!(
                                    "压缩后体积反而变大（{:.1} MB → {:.1} MB）：源码率本来就低，建议关掉压缩",
                                    before as f64 / 1048576.0,
                                    size as f64 / 1048576.0
                                )
                            }
                            _ => {}
                        }
                    }
                    drop(st);
                    format!("[rec] {id} 转封装完成（{mode}）{cost:.1}s → {size} 字节")
                }
                Err(e) => {
                    // 码在串首：REC-412 = 产物自检不过（已由 to_mp4 报过），其余 = REC-409。
                    // 这里不重复报码日志，只补一条带 task_id 的上下文？—— 不：to_mp4 已记过
                    // 一条 ERROR（含原因），再记一条就是「一个故障两条」。tick 行仍然写。
                    let is_verify = e.starts_with("NEMO-REC-412");
                    let plain = e
                        .split_once(' ')
                        .filter(|(c, _)| c.starts_with("NEMO-"))
                        .map(|(_, rest)| rest)
                        .unwrap_or(e.as_str());
                    let mut st = STATE.lock().unwrap();
                    if let Some(t) = st.tasks.iter_mut().find(|t| t.id == id) {
                        // 注意：**不动 t.file** —— 它还是那个 .ts，真能播
                        t.status = "done".into();
                        t.error = format!("{plain}，保留 .ts");
                    }
                    drop(st);
                    format!(
                        "[rec] {id} 转封装失败（{}：{plain}），保留 .ts",
                        if is_verify { "NEMO-REC-412 产物校验" } else { "NEMO-REC-409" }
                    )
                }
            };
            append(&app, &note);
            persist(&app);
            notify(&app, "录制完成", &title);
        })
        .ok();
}

/// 落一行到 tick.log。录制这条链路的可见性全靠它 —— 界面上只显示"转封装中…"，
/// 卡住的时候唯一能看出来的是这里有没有下一行。
fn append(app: &AppHandle, line: &str) {
    crate::bridge::append_line(app, line);
}

pub fn remove(app: &AppHandle, id: &str, delete_file: bool) -> Result<(), String> {
    let file = {
        let mut st = STATE.lock().unwrap();
        let Some(idx) = st.tasks.iter().position(|t| t.id == id) else {
            return Err("NEMO-REC-404 任务不存在".into());
        };
        if st.running.iter().any(|(tid, _, _)| tid == id) {
            return Err("NEMO-REC-405 任务正在录制，先停止再删".into());
        }
        let t = st.tasks.remove(idx);
        t.file
    };
    if delete_file && !file.is_empty() {
        // REC-417：任务已从列表移除，但文件删不掉 —— 用户得知道去哪手动删
        if let Err(e) = std::fs::remove_file(&file) {
            crate::log::warn_code(
                "NEMO-REC-417",
                "rec.file.remove_failed",
                format!("任务已从列表移除，但录制文件删不掉：{e}"),
            )
            .subsystem(crate::log::Subsystem::Rec)
            .field("path_len", file.chars().count() as u64)
            .emit();
        }
    }
    persist(app);
    Ok(())
}

pub fn reveal(_app: &AppHandle, id: &str) -> Result<(), String> {
    let file = STATE
        .lock()
        .unwrap()
        .tasks
        .iter()
        .find(|t| t.id == id)
        .map(|t| t.file.clone())
        .ok_or("NEMO-REC-404 任务不存在")?;
    std::process::Command::new("open")
        .args(["-R"])
        .arg(&file)
        .spawn()
        .map_err(|e| format!("NEMO-WIN-907 在访达中显示录制文件失败：{e}"))?;
    Ok(())
}

pub fn open_root(app: &AppHandle) -> Result<(), String> {
    open_path(&crate::paths::recording_root(app).to_string_lossy())
}

fn open_path(p: &str) -> Result<(), String> {
    // 仅 macOS 发版（2026-12-16 起 Windows 不再支持，explorer / xdg-open 分支已删）
    std::process::Command::new("open")
        .arg(p)
        .spawn()
        .map_err(|e| format!("NEMO-WIN-907 打开录制文件夹失败：{e}"))?;
    Ok(())
}

// ---------------- 通知 ----------------

pub fn notification_status(app: &AppHandle) -> String {
    use tauri_plugin_notification::NotificationExt;
    match app.notification().permission_state() {
        Ok(tauri_plugin_notification::PermissionState::Granted) => "granted".into(),
        Ok(tauri_plugin_notification::PermissionState::Denied) => "denied".into(),
        Ok(_) => "prompt".into(),
        Err(_) => "unknown".into(),
    }
}

/// 请求通知授权。插件返回的是**授权后的状态**（不是 bool），
/// 所以这里只关心「有没有拿到 Granted」，不把中间态当成功。
pub fn request_permission(app: &AppHandle) -> bool {
    use tauri_plugin_notification::NotificationExt;
    matches!(
        app.notification().request_permission(),
        Ok(tauri_plugin_notification::PermissionState::Granted)
    )
}

pub fn send_test_notification(app: &AppHandle) {
    notify(app, "小丑鱼", "通知链路正常，录制完成会这样提醒你");
}

fn notify(app: &AppHandle, title: &str, body: &str) {
    use tauri_plugin_notification::NotificationExt;
    // REC-416（WARN，ui:none）：系统通知被拒/焦点助手压掉时录制本身不受影响，
    // 但「为什么没弹通知」必须能在日志里查到（P1 之前这里是 `let _ =` 静默吞掉）。
    if let Err(e) = app.notification().builder().title(title).body(body).show() {
        crate::log::warn_code(
            "NEMO-REC-416",
            "rec.notify.rejected",
            format!("系统通知未能弹出：{e}"),
        )
        .subsystem(crate::log::Subsystem::Rec)
        .emit();
    }
}

// ---------------- 小工具 ----------------

/// 目录余量（字节）。拿不到就当作「有余量」——宁可让录制失败在写盘那一刻，
/// 也别因为一次 df 调用异常就把用户拒之门外。
fn free_bytes(path: &std::path::Path) -> u64 {
    #[cfg(unix)]
    {
        let out = match std::process::Command::new("df").arg("-k").arg(path).output() {
            Ok(o) => o,
            Err(_) => return u64::MAX,
        };
        let text = String::from_utf8_lossy(&out.stdout);
        // 第二行第二列是 1K 块数
        if let Some(line) = text.lines().nth(1) {
            let cols: Vec<&str> = line.split_whitespace().collect();
            if let Some(kb) = cols.get(3).and_then(|s| s.parse::<u64>().ok()) {
                return kb * 1024;
            }
        }
        u64::MAX
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        u64::MAX
    }
}

/// 20261213-0215 形式的本地时间戳（不引 chrono：只用得到这一个格式，
/// 用 `date` 拿一下比拖一个时区数据库进依赖树划算）。
fn chrono_like(ms: f64) -> String {
    let secs = (ms / 1000.0) as i64;
    #[cfg(unix)]
    {
        if let Ok(out) = std::process::Command::new("date")
            .args(["-r", &secs.to_string(), "+%Y%m%d-%H%M%S"])
            .output()
        {
            let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if !s.is_empty() {
                return s;
            }
        }
    }
    format!("{secs}")
}

fn task_slug(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_alphanumeric() || c == '-' || c == '_' || (c as u32) > 0x2e80 { c } else { '_' })
        .take(40)
        .collect()
}

/// 给桥用的 JSON 形态
pub fn list_json() -> Value {
    json!({ "tasks": list() })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "nemo-rec-test-{tag}-{}-{}",
            std::process::id(),
            now_ms() as u64
        ));
        let _ = std::fs::remove_dir_all(&d); // log:ok 测试临时目录清理
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// T13（B-05①）：`recordings.json` 写坏 → 坏文件改名留档成 `recordings.json.corrupt-*`、
    /// 落一条 `NEMO-REC-414`、**原内容不被覆盖**（后面的 persist 写新文件也伤不到它）。
    #[test]
    fn corrupt_recordings_is_archived_and_reported() {
        let _g = crate::log::tests::capture_guard();
        let _ = crate::log::tests::capture(); // log:ok 取走并清空采集夹具
        let dir = tmp_dir("corrupt");
        let p = dir.join("recordings.json");
        let broken = "{这不是合法 JSON：两个任务只写了一半";
        std::fs::write(&p, broken).unwrap();

        let got = restore_file(&p);
        let recs = crate::log::tests::capture();
        let rec = recs
            .iter()
            .find(|r| r.code.as_deref() == Some("NEMO-REC-414"))
            .expect("坏文件必须落一条 NEMO-REC-414");
        assert_eq!(rec.level, crate::log::Level::Error);
        assert_eq!(rec.event, "rec.tasks.corrupt");
        assert!(
            rec.fields.as_ref().and_then(|f| f.get("backup_ok")).and_then(|v| v.as_bool())
                == Some(true),
            "改名留档必须成功：{:?}",
            rec.fields
        );
        assert!(got.is_some(), "留档成功 → 返回空表继续启动（不是 None）");
        assert!(got.unwrap().is_empty());
        // 坏文件不在了（被改名），留档件在原目录里，内容一字不改
        assert!(!p.exists(), "坏文件应被改名移走");
        let bak = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .find(|q| {
                q.file_name()
                    .map(|n| n.to_string_lossy().starts_with("recordings.json.corrupt-"))
                    .unwrap_or(false)
            })
            .expect("必须有 recordings.json.corrupt-* 留档");
        assert_eq!(std::fs::read_to_string(&bak).unwrap(), broken);
        // 后续 persist 写的是**新** recordings.json：留档件仍然是原来那份坏文件
        std::fs::write(&p, "[]").unwrap();
        assert_eq!(std::fs::read_to_string(&bak).unwrap(), broken, "留档件不能被覆盖");
        let _ = std::fs::remove_dir_all(&dir); // log:ok 测试临时目录清理
    }

    /// T14（B-05②）：预约任务到点起不来 → 任务 `failed` + `error` 非空 + 一条 `NEMO-REC-415`；
    /// 同一任务再报一次不会重复翻状态（避免一条故障两条 WARN）。
    #[test]
    fn failed_start_marks_task_and_reports_rec415() {
        let _g = crate::log::tests::capture_guard();
        let _ = crate::log::tests::capture(); // log:ok 取走并清空采集夹具
        let id = format!("rec-test-{}-{}", std::process::id(), now_ms() as u64);
        {
            let mut t = RecTask::new(
                id.clone(),
                "cctv1".into(),
                "测试".into(),
                "http://127.0.0.1/z.m3u8".into(),
                "ts".into(),
                now_ms(),
                30.0,
            );
            t.status = "queued".into();
            STATE.lock().unwrap().tasks.push(t);
        }
        let marked = mark_start_failed(&id, "NEMO-MPV-104 播放内核不可用");
        assert!(marked, "queued → failed 必须真的翻了状态");
        {
            let st = STATE.lock().unwrap();
            let t = st.tasks.iter().find(|t| t.id == id).expect("任务还在表里");
            assert_eq!(t.status, "failed");
            assert!(!t.error.is_empty(), "error 必须写明原因");
            assert!(t.error.contains("播放内核不可用"), "error 要带上原因：{}", t.error);
            assert!(t.ended_at > 0.0, "结束时刻要落上");
        }
        let recs = crate::log::tests::capture();
        let rec = recs
            .iter()
            .find(|r| r.code.as_deref() == Some("NEMO-REC-415"))
            .expect("起不来必须落一条 NEMO-REC-415");
        assert_eq!(rec.event, "rec.start.failed");
        assert_eq!(
            rec.fields.as_ref().and_then(|f| f.get("task_id")).and_then(|v| v.as_str()),
            Some(id.as_str())
        );
        // 再叫一次：状态已经不是 queued → 不再翻、不再记（一条故障一条 WARN）
        assert!(!mark_start_failed(&id, "重复调用"), "非 queued 不许再翻");
        assert!(crate::log::tests::capture().is_empty(), "重复调用不许再落日志");
        STATE.lock().unwrap().tasks.retain(|t| t.id != id); // 别把全局表留给别的测试
    }
}
