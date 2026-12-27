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
//! 5. **产物原子收口**（P1-4）：录制中写 `<最终名>.part`，END_FILE 后 fsync + rename
//!    成正式文件——半截文件永远不挂最终名。录制中每 15 秒看一次磁盘余量，低于
//!    512 MB 低水位自动停录（走正常 stop → finish 收口）并保留已录内容。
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

/// 录制中的磁盘低水位（P1-4）：低于这个数就自动停录，保住已经录下来的内容。
/// 512 MB 大约还能录 5~10 分钟标清/高清 TS，足够 mpv 体面收口。
pub const LOW_WATER_BYTES: u64 = 512 * 1024 * 1024;

/// 录制中查磁盘余量的间隔（P1-4）。`df` 一个子进程几毫秒，15 秒一次足够早发现。
const DISK_CHECK_INTERVAL: Duration = Duration::from_secs(15);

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
    /// 自动停录的原因（P1-4：磁盘低水位）。在 stop 之前放进去，`finish` 收口时取走写进 error。
    stop_reason: std::collections::HashMap<String, String>,
}

static STATE: Lazy<Mutex<State>> = Lazy::new(|| {
    Mutex::new(State { tasks: Vec::new(), running: Vec::new(), stop_reason: std::collections::HashMap::new() })
});

/// 录制中的临时文件名（P1-4）：`<最终名>.part`。收口时 fsync + rename 成最终名。
fn part_of(file: &str) -> PathBuf {
    PathBuf::from(format!("{file}.part"))
}

/// 预约开始时间过去多久之后还没开录，就判「错过」而不是补录（P0-1）。
///
/// 为什么要有宽限：调度器本身 5 秒一轮、机器休眠唤醒也有延迟；只要在 2 分钟内醒来
/// 就当正常迟到补录。超过 2 分钟多半是应用没开着 / 机器睡着刚醒 —— 这时候补录
/// 只会录到节目的尾巴，不如明确标 missed 告诉用户「这一场没录到」。
pub const MISSED_GRACE_MS: f64 = 120_000.0;

/// 正在退出收口（P0-2）：置位后调度器不再启动新的到期任务，避免边收边开。
static SHUTTING_DOWN: AtomicBool = AtomicBool::new(false);

/// 上一次为哪个开始时刻申请过系统唤醒（epoch 秒）。只在目标变化时才再调 IOKit，
/// 否则调度器每 5 秒重复调一次、日志刷屏（P0-1）。
static LAST_WAKE: Lazy<Mutex<Option<u64>>> = Lazy::new(|| Mutex::new(None));

fn now_ms() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as f64).unwrap_or(0.0)
}

fn persist_path(app: &AppHandle) -> PathBuf {
    crate::paths::data_root(app).join("recordings.json")
}

/// 原子落盘（P1-6）：temp+fsync+rename，覆盖前留 .bak。写失败只记日志，不让录制流程倒。
fn persist(app: &AppHandle) {
    let text = {
        let st = STATE.lock().unwrap_or_else(|e| e.into_inner());
        serde_json::to_string_pretty(&st.tasks).ok()
    };
    if let Some(s) = text {
        if let Err(e) = crate::fsutil::atomic_write(&persist_path(app), s.as_bytes()) {
            crate::log::error(
                "NEMO-REC-413",
                "rec.dir.unwritable",
                format!("recordings.json 写入失败：{e}"),
            )
            .subsystem(crate::log::Subsystem::Rec)
            .emit();
            append(app, &format!("[rec] 写 recordings.json 失败：{e}"));
        }
    }
}

/// 读回任务列表（`restore` 的纯文件部分，抽出来给单测直接喂路径）。
///
/// P1-6 + 日志体系合并：读取走 `fsutil::load_json`（原子写留下的 `.bak` 兜底；
/// 主文件坏 → 先改名 `recordings.json.corrupt-<ts>` 留档，再退 `.bak`）。
///   * 返回 `None` = 文件在，但坏到连改名留档都失败（**宁可不写**，绝不覆盖那唯一的坏文件）；
///   * 返回 `Some(vec![])` = 文件不在（全新安装）/ 坏文件已留档且无可用备份；
///   * 无论是否从 `.bak` 恢复，损坏都落一条 `NEMO-REC-414`（带 `recovered_from_bak`）。
fn restore_file(p: &std::path::Path) -> Option<Vec<RecTask>> {
    let had_primary = p.is_file();
    let (loaded, src): (Option<Vec<RecTask>>, _) = crate::fsutil::load_json(p);
    if let Some(tasks) = loaded {
        if src == Some(crate::fsutil::Source::Backup) {
            crate::log::error(
                "NEMO-REC-414",
                "rec.tasks.corrupt",
                "recordings.json 解析失败，已从 .bak 恢复（坏文件改名 .corrupt-* 留档）",
            )
            .subsystem(crate::log::Subsystem::Rec)
            .field("backup_ok", true)
            .field("recovered_from_bak", true)
            .emit();
        }
        return Some(tasks);
    }
    if !had_primary {
        return Some(Vec::new()); // 全新安装 / 还没有任务文件
    }
    // 主文件存在但读不出来（坏 JSON / 读不了）。load_json 已经尝试过改名留档：
    // 原名还在 = 改名失败（权限/文件锁/只读卷），那就宁可不写。
    let archived = !p.exists();
    crate::log::error(
        "NEMO-REC-414",
        "rec.tasks.corrupt",
        "recordings.json 解析失败，已留档坏文件（无可用 .bak）",
    )
    .subsystem(crate::log::Subsystem::Rec)
    .field("backup_ok", archived)
    .field("recovered_from_bak", false)
    .emit();
    if archived {
        Some(Vec::new())
    } else {
        None
    }
}

/// 录制档位与电源断言同步（P0-1）：只要有 running 就持有防休眠 + 关 App Nap，反之释放。
fn sync_power() {
    let on = !STATE.lock().unwrap_or_else(|e| e.into_inner()).running.is_empty();
    // 只在翻转时动作（set_recording_active 内部也幂等；先读一次省掉空转调用）
    if crate::power::is_active() == on {
        return;
    }
    crate::power::set_recording_active(on);
}

/// 为「下一个 queued 预约」申请一次系统唤醒（P0-1）。目标没变就不重复调。
fn rearm_wake() {
    let next = {
        let st = STATE.lock().unwrap_or_else(|e| e.into_inner());
        st.tasks
            .iter()
            .filter(|t| t.status == "queued" && t.start_at > 0.0)
            .map(|t| t.start_at)
            .fold(f64::INFINITY, f64::min)
    };
    let mut last = LAST_WAKE.lock().unwrap_or_else(|e| e.into_inner());
    if !next.is_finite() {
        *last = None;
        return;
    }
    // 提前 5 秒醒：醒来时调度器这一轮就能看到 due，不用等下一轮
    let secs = ((next / 1000.0).floor() as u64).saturating_sub(5);
    if *last == Some(secs) {
        return;
    }
    // 无论成功与否都记下这次目标：没有管理员权限时 IOKit 会一直失败，
    // 不记的话调度器每 5 秒重试一次、日志刷屏
    *last = Some(secs);
    let _ = crate::power::schedule_wake(secs as f64); // log:ok IOKit 调度失败（无管理员权限等）只意味着不能定时唤醒；LAST_WAKE 已记账防刷屏
}

/// 过期未开始的预约标 `missed`（P0-1）。纯函数，返回标了几个。
fn expire_overdue(tasks: &mut [RecTask], now: f64) -> usize {
    let mut n = 0;
    for t in tasks.iter_mut() {
        if t.status == "queued" && t.start_at > 0.0 && now > t.start_at + MISSED_GRACE_MS {
            t.status = "missed".into();
            t.error = "错过预约开始时间（应用未运行或设备休眠）".into();
            t.ended_at = now;
            n += 1;
        }
    }
    n
}

/// 启动时载入。上次没跑完的「录制中」任务标为 interrupted —— 文件是半截的，
/// 不能让用户以为还在录。
pub fn restore(app: &AppHandle) {
    let p = persist_path(app);
    let Some(mut tasks) = restore_file(&p) else { return };
    for t in tasks.iter_mut() {
        if t.status == "recording" || t.status == "remuxing" {
            // P1-4：录制中只写 .part，中断后半截文件不会再挂最终名 —— 如实告诉用户它在哪
            let part = if t.file.is_empty() { PathBuf::new() } else { part_of(&t.file) };
            let half = !part.as_os_str().is_empty() && part.exists();
            t.status = "interrupted".into();
            t.error = if half {
                let name = part
                    .file_name()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default();
                format!("应用重启，任务已中断（已录部分保留在 {name}）")
            } else {
                "应用重启，任务已中断".into()
            };
        }
    }
    let missed = expire_overdue(&mut tasks, now_ms());
    if missed > 0 {
        append(app, &format!("[rec] 启动时发现 {missed} 个预约已过期，标为 missed"));
    }
    STATE.lock().unwrap_or_else(|e| e.into_inner()).tasks = tasks;
    persist(app);
    // 调度器、磁盘看护与唤醒申请**无论有没有旧任务都要起**：全新安装第一次启动时 recordings.json
    // 还不存在，以前这里提前 return 会把调度器一起跳过 —— 用户随后新建的「预约录制」
    // 在这一轮进程里永远不会被触发，只有重启才生效。
    schedule(app.clone());
    disk_watchdog(app.clone());
    rearm_wake();
}

/// 磁盘看护线程（P1-4）：录制中每 15 秒看一次余量，低于低水位自动停录。
fn disk_watchdog(app: AppHandle) {
    std::thread::Builder::new()
        .name("nemo.rec.disk".into())
        .spawn(move || loop {
            std::thread::sleep(DISK_CHECK_INTERVAL);
            if SHUTTING_DOWN.load(Ordering::SeqCst) {
                return;
            }
            disk_tick(&app);
        })
        .ok();
}

/// 一轮磁盘检查：每个在录任务看它所在目录的余量（同一目录一轮只 `df` 一次），
/// 低于 `LOW_WATER_BYTES` 就自动停录并保留已录内容。
fn disk_tick(app: &AppHandle) {
    // 锁内只取快照，`df` 与 stop 都在锁外做
    let targets: Vec<(String, PathBuf)> = {
        let st = STATE.lock().unwrap_or_else(|e| e.into_inner());
        st.running
            .iter()
            .filter_map(|(id, _, _)| {
                st.tasks.iter().find(|t| &t.id == id).map(|t| (id.clone(), PathBuf::from(&t.file)))
            })
            .collect()
    };
    if targets.is_empty() {
        return;
    }
    let mut checked: Vec<(PathBuf, u64)> = Vec::new();
    for (id, file) in targets {
        let dir = file.parent().map(|p| p.to_path_buf()).unwrap_or_default();
        let free = match checked.iter().find(|(d, _)| *d == dir) {
            Some((_, f)) => *f,
            None => {
                let f = free_bytes(&dir);
                checked.push((dir, f));
                f
            }
        };
        if disk_low(free) {
            stop_for_disk(app, &id, free);
        }
    }
}

/// 纯判据：余量低于低水位就该停（`u64::MAX` = 拿不到余量，当有余量）。
fn disk_low(free: u64) -> bool {
    free < LOW_WATER_BYTES
}

/// 低余量自动停：先记原因（finish 取走写进 error），再走正常 stop 路径（END_FILE → finish 收口）。
fn stop_for_disk(app: &AppHandle, id: &str, free: u64) {
    let msg = format!("磁盘余量不足（剩 {} MB），已自动停止并保留已录内容", free / (1024 * 1024));
    {
        let mut st = STATE.lock().unwrap_or_else(|e| e.into_inner());
        st.stop_reason.insert(id.to_string(), msg.clone());
    }
    append(app, &format!("[rec] {id} {msg}"));
    let _ = stop(app, id); // log:ok 停录请求失败：磁盘看护下一轮会重试，且 finish 以文件大小为准
}

/// 定时器：每 5 秒看一次「到点该起的任务」。
fn schedule(app: AppHandle) {
    std::thread::Builder::new()
        .name("nemo.rec.sched".into())
        .spawn(move || loop {
            std::thread::sleep(Duration::from_secs(5));
            if SHUTTING_DOWN.load(Ordering::SeqCst) {
                return;
            }
            let (missed, due): (usize, Vec<String>) = {
                let mut st = STATE.lock().unwrap_or_else(|e| e.into_inner());
                let now = now_ms();
                let m = expire_overdue(&mut st.tasks, now);
                let due = st
                    .tasks
                    .iter()
                    .filter(|t| t.status == "queued" && t.start_at <= now)
                    .map(|t| t.id.clone())
                    .collect();
                (m, due)
            };
            if missed > 0 {
                append(&app, &format!("[rec] {missed} 个预约已错过开始时间，标为 missed"));
                persist(&app);
            }
            for id in due {
                if let Err(e) = start_task(&app, &id) {
                    // 起不来就把任务置 failed 并写明原因，不再「永远 queued、每 5s 空转」（B-05②）
                    if mark_start_failed(&id, &e) {
                        persist(&app);
                    }
                }
            }
            rearm_wake();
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
    STATE.lock().unwrap_or_else(|e| e.into_inner()).tasks.clone()
}

/// 是否还有在录 / 收口 / 转封装中的任务（P0-2 退出收口判据）。
pub fn has_active() -> bool {
    let st = STATE.lock().unwrap_or_else(|e| e.into_inner());
    !st.running.is_empty()
        || st
            .tasks
            .iter()
            .any(|t| t.status == "recording" || t.status == "remuxing")
}

/// 在途工作数量 `(录制中, 转封装中)`——退出确认框文案用。
pub fn counts() -> (usize, usize) {
    let st = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let by_status = st.tasks.iter().filter(|t| t.status == "recording").count();
    // stop 之后 running 已摘除但状态还是 recording（等 END_FILE 收口），取两者较大的那个，避免重复计数
    let recording = st.running.len().max(by_status);
    let remuxing = st.tasks.iter().filter(|t| t.status == "remuxing").count();
    (recording, remuxing)
}

/// 退出收口（P0-2）：给所有在录任务发 `stop`（与用户点停止同一条 END_FILE → finish 路径），
/// 然后等 running 清空、转封装结束。返回 true = 全部收口完成；false = 等满 `timeout` 超时。
///
/// 不在这里直接改任务状态：`finish` 才是唯一收口口（它会量体积、决定转封装、落盘）。
pub fn shutdown(timeout: Duration) -> bool {
    SHUTTING_DOWN.store(true, Ordering::SeqCst);
    let ids: Vec<String> = {
        let st = STATE.lock().unwrap_or_else(|e| e.into_inner());
        st.running.iter().map(|(id, _, _)| id.clone()).collect()
    };
    if let Some(lib) = ffi::load() {
        let cmd = ffi::cstr("stop");
        let argv = [cmd.as_ptr(), std::ptr::null()];
        for id in &ids {
            let h = {
                let st = STATE.lock().unwrap_or_else(|e| e.into_inner());
                st.running.iter().find(|(tid, _, _)| tid == id).map(|(_, h, _)| *h)
            };
            if let Some(h) = h {
                unsafe { (lib.mpv_command)(h as *mut c_void, argv.as_ptr()) };
            }
        }
    }
    let deadline = std::time::Instant::now() + timeout;
    loop {
        if !has_active() {
            return true;
        }
        if std::time::Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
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
    // P0-1：为下一个预约申请系统唤醒
    rearm_wake();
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
    // P1-4：先写 `.part`，收口（finish）时 fsync + rename 成正式名 ——
    // 录到一半崩溃/断电，录制目录里只会有 `xxx.ts.part`，不会出现一个挂最终名
    // 却播不了的半截 `.ts`（以前用户双击它才发现坏了）。
    let part = part_of(&task.file);
    set("stream-record", &part.to_string_lossy());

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
        let mut st = STATE.lock().unwrap_or_else(|e| e.into_inner());
        st.running.push((id.to_string(), h as usize, Arc::clone(&stop_flag)));
    }
    // P0-1：进入录制档位（防闲置休眠 + 关 App Nap）
    sync_power();

    // stopAfter：到点自己停。用**墙钟目标时刻**（started_at + stop_after）而不是
    // 「sleep N 秒」：机器中途睡过去时单调时钟会停走，墙钟不会 —— 醒过来该停就停。
    if task.stop_after > 0.0 {
        let app2 = app.clone();
        let id2 = id.to_string();
        let target = task.started_at + task.stop_after * 1000.0;
        std::thread::Builder::new()
            .name(format!("nemo.rec.stop.{id}"))
            .spawn(move || {
                loop {
                    let left = target - now_ms();
                    if left <= 0.0 {
                        break;
                    }
                    // 正在退出收口：由 shutdown 统一停，这里直接结束
                    if SHUTTING_DOWN.load(Ordering::SeqCst) {
                        return;
                    }
                    std::thread::sleep(Duration::from_millis((left as u64).clamp(50, 1000)));
                }
                let _ = stop(&app2, &id2);
            })
            .ok();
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
    rearm_wake();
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
    // P0-1：可能还有别的路在录，按 running 实际数量同步电源档位
    sync_power();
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
        st.stop_reason.remove(id);
    }
    sync_power();
    persist(app);
    notify(app, "录制失败", msg);
    Err(msg.to_string())
}

/// 收口一个录制任务：定状态、量体积、决定要不要转封装。
///
/// **锁内只做判断与快照**。转封装要跑几十秒到几分钟，绝不能握着 STATE 的锁——
/// 那把锁被网页每 2 秒的 `rec-list` 抢着用，卡住它等于录制面板整页失去响应。
fn finish(app: &AppHandle, id: &str, err: Option<String>) {
    // P1-4：先把 `.part` 收口成正式文件（fsync → rename），再量体积/转封装。
    // 收口失败只记下来不删 `.part`：用户至少还能看到半截文件。
    let mut finalize_err: Option<String> = None;
    let file = {
        let st = STATE.lock().unwrap_or_else(|e| e.into_inner());
        st.tasks.iter().find(|t| t.id == id).map(|t| t.file.clone()).unwrap_or_default()
    };
    if !file.is_empty() {
        let part = part_of(&file);
        if let Err(e) = crate::fsutil::finalize_part(&part, std::path::Path::new(&file)) {
            if part.exists() {
                append(app, &format!("[rec] {id} 收口失败（{e}），.part 保留：{}", part.display()));
                finalize_err = Some(format!("收口录制文件失败（{e}），已录内容保留在 .part"));
            }
        }
    }
    // 要转封装的话，这里带出三个路径参数
    #[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
    struct Job {
        ts: PathBuf,
        mp4: PathBuf,
        compress: bool,
        title: String,
    }
    let mut notify_text = "录制完成";
    let notify_body;
    // 非 macOS 上没有任何分支构造 `Some(Job)`，显式标注类型让 `None` 可推断。
    let job: Option<Job> = {
        let mut st = STATE.lock().unwrap();
        st.running.retain(|(tid, _, _)| tid != id);
        // P1-4：磁盘低水位自动停的原因（没有就是 None）
        let auto = st.stop_reason.remove(id);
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
            t.error = match (&finalize_err, err) {
                (Some(fe), _) => fe.clone(),
                (None, Some(e)) => format!("源没有数据（{e}）"),
                (None, None) => "源没有数据".into(),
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
            if let Some(r) = auto {
                // P1-4：磁盘低水位自动停 —— 文件是好的，把原因写清楚
                t.error = r;
                notify_text = "录制已停止（磁盘空间不足）";
            } else if let Some(e) = err {
                t.error = format!("录制中断（{e}），文件已保留");
                notify_text = "录制结束（有错误）";
            }
            // ③ 选了 mp4 就走一次转封装
            let is_ts = t.file.ends_with(".ts");
            if t.format == "mp4" && is_ts {
                #[cfg(any(target_os = "macos", windows))]
                {
                    let ts = PathBuf::from(&t.file);
                    let mp4 = ts.with_extension("mp4");
                    t.status = "remuxing".into();
                    append(app, &format!("[rec] {} 录完 {} 字节，开始转封装 → {}", t.id, t.size, mp4.display()));
                    Some(Job { ts, mp4, compress: t.compress == Some(true), title: t.title.clone() })
                }
                // 其它平台：不做转封装 —— 直接以 .ts 收口（文件本身可直接播放），并写明原因。
                // 不能让任务先进 remuxing 再失败：面板上会闪一下「转封装中」再跳出错。
                #[cfg(not(any(target_os = "macos", windows)))]
                {
                    if t.status == "recording" {
                        t.status = "done".into();
                    }
                    if t.error.is_empty() {
                        t.error = "Windows 版暂不支持 mp4 转封装，已保存为 .ts（可正常播放）".into();
                    }
                    append(
                        app,
                        &format!("[rec] {} 选择了 mp4：Windows 版暂不支持转封装，已降级为 .ts（{}）", t.id, t.file),
                    );
                    None
                }
            } else {
                if t.status == "recording" {
                    t.status = "done".into();
                }
                None
            }
        }
    };

    persist(app);
    // 这一路离开了 running（转封装不算「录制中」：不再需要防休眠，但 remux 期间
    // 退出收口会等它，见 has_active / shutdown）
    sync_power();
    rearm_wake();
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
            // 转封装两条实现：macOS 走 `remux.rs`（AVFoundation，整文件 cfg(macos)）；
            // Windows 走 `remux_win.rs`（纯 Rust，H.264/HEVC + AAC 解复用重封进 MP4，
            // 不依赖外部 ffmpeg）。其它平台保留同一收口路径但如实报错（任务仍标 done、
            // .ts 原样保留），与 view.rs 里那批平台桩保持同一口径。
            #[cfg(target_os = "macos")]
            let r = crate::remux::to_mp4(&ts, &mp4, compress, &|s| append(&app, s));
            // Windows：纯 Rust 转封装（remux_win.rs，H.264 + AAC，不依赖外部 ffmpeg）。
            #[cfg(windows)]
            let r: Result<&'static str, String> = {
                let _ = compress;
                crate::remux_win::to_mp4(&ts, &mp4, &|s| append(&app, s))
            };
            #[cfg(not(any(target_os = "macos", windows)))]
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
                        #[cfg(not(windows))]
                        let before = t.size;
                        t.size = size;
                        t.status = "done".into();
                        // 走通的路径与用户的选择不一致时，必须说出来 —— 否则用户会以为
                        // "压缩开关没生效"或"说好的无损呢"是 bug。两种情况都不是失败：
                        // 文件是好的，只是换了个方式得到。
                        match (compress, mode) {
                            #[cfg(windows)]
                            (true, _) => {
                                t.error = "Windows 版暂不支持录制压缩，已按无损转封装".into()
                            }
                            #[cfg(not(windows))]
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
                            #[cfg(not(windows))]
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
        st.stop_reason.remove(id);
        let t = st.tasks.remove(idx);
        t.file
    };
    if delete_file && !file.is_empty() {
        // REC-417：任务已从列表移除，但文件删不掉 —— 用户得知道去哪手动删
        if std::path::Path::new(&file).exists() {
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
        // P1-4：中断任务的半截文件是 `.part`，一并删掉
        let part = part_of(&file);
        if part.exists() {
            let _ = std::fs::remove_file(&part); // log:ok 清理半截 .part 失败不影响任务已删除这一结果
        }
    }
    persist(app);
    rearm_wake();
    Ok(())
}

pub fn reveal(_app: &AppHandle, id: &str) -> Result<(), String> {
    let file = STATE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .tasks
        .iter()
        .find(|t| t.id == id)
        .map(|t| t.file.clone())
        .ok_or("NEMO-REC-404 任务不存在")?;
    // P1-4：中断任务只有 `.part` 没有正式文件 —— 找存在的那个，别让「在访达中显示」落空
    let target = if std::path::Path::new(&file).exists() {
        file
    } else {
        let part = part_of(&file);
        if part.exists() {
            part.to_string_lossy().into_owned()
        } else {
            file
        }
    };
    // macOS 走访达 `open -R`；Windows 走 explorer /select,"路径"
    #[cfg(target_os = "macos")]
    std::process::Command::new("open")
        .args(["-R"])
        .arg(&target)
        .spawn()
        .map_err(|e| format!("NEMO-WIN-907 在访达中显示录制文件失败：{e}"))?;
    // Windows：explorer 用原始命令行 /select,"路径" 才能带空格且选中文件
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        std::process::Command::new("explorer")
            .raw_arg(format!("/select,\"{target}\""))
            .spawn()
            .map_err(|e| format!("NEMO-WIN-907 在资源管理器中显示录制文件失败：{e}"))?;
    }
    #[cfg(all(not(target_os = "macos"), not(windows)))]
    {
        let _ = (&file, &target);
        return Err("NEMO-WIN-907 当前平台未实现打开录制文件".into());
    }
    Ok(())
}

pub fn open_root(app: &AppHandle) -> Result<(), String> {
    open_path(&crate::paths::recording_root(app).to_string_lossy())
}

fn open_path(p: &str) -> Result<(), String> {
    // macOS 走 open；Windows 走 explorer（打开目录）
    #[cfg(target_os = "macos")]
    std::process::Command::new("open")
        .arg(p)
        .spawn()
        .map_err(|e| format!("NEMO-WIN-907 打开录制文件夹失败：{e}"))?;
    #[cfg(windows)]
    std::process::Command::new("explorer")
        .arg(p)
        .spawn()
        .map_err(|e| format!("NEMO-WIN-907 打开录制文件夹失败：{e}"))?;
    #[cfg(all(not(target_os = "macos"), not(windows)))]
    {
        let _ = p;
        return Err("NEMO-WIN-907 当前平台未实现打开目录".into());
    }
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
        // Windows 的 toast 需要系统已注册通知（便携/无快捷方式时可能静默失败）：
        // 失败不能一声不吭 —— 落一行 tick.log，录制面板里同样能看到任务结果。
        #[cfg(windows)]
        append(app, &format!("[rec] 通知发送失败：{e}（{title}：{body}）"));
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
    // Windows（P2）：没有 df，直接问 GetDiskFreeSpaceExW。传目录路径即可。
    // 失败同样退回 u64::MAX —— 余量检查只是提前拦截，不是录制的前置条件。
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        let mut w: Vec<u16> = path.as_os_str().encode_wide().collect();
        w.push(0);
        let mut free: u64 = 0;
        let ok = unsafe {
            windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(
                w.as_ptr(),
                &mut free,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        if ok != 0 {
            free
        } else {
            u64::MAX
        }
    }
    #[cfg(not(any(unix, windows)))]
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
    // Windows（P2）：没有 `date -r`。ms → FILETIME → UTC SYSTEMTIME → 本地 SYSTEMTIME，
    // 全部走 Win32（GetLocalTime 系），不引 chrono / time。
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
        use windows_sys::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
        const EPOCH_DIFF_MS: i64 = 11_644_473_600_000; // 1601-01-01 → 1970-01-01
        let ticks = (ms.round() as i64 + EPOCH_DIFF_MS).max(0) as u64 * 10_000;
        let ft = FILETIME { dwLowDateTime: (ticks & 0xFFFF_FFFF) as u32, dwHighDateTime: (ticks >> 32) as u32 };
        let mut utc = SYSTEMTIME { wYear: 0, wMonth: 0, wDayOfWeek: 0, wDay: 0, wHour: 0, wMinute: 0, wSecond: 0, wMilliseconds: 0 };
        let mut local = utc;
        unsafe {
            if FileTimeToSystemTime(&ft, &mut utc) != 0
                && SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut local) != 0
            {
                return format!(
                    "{:04}{:02}{:02}-{:02}{:02}{:02}",
                    local.wYear, local.wMonth, local.wDay, local.wHour, local.wMinute, local.wSecond
                );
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

    fn task(id: &str, status: &str, start_at: f64) -> RecTask {
        let mut t = RecTask::new(id.into(), "台", "节目", "http://x/a.m3u8", "ts", start_at, 0.0);
        t.status = status.into();
        t
    }

    /// P0-1：过期超过宽限的 queued → missed；宽限内 / 立即任务 / 已在录的不动。
    #[test]
    fn overdue_queued_tasks_become_missed() {
        let now = 10_000_000.0;
        let mut tasks = vec![
            task("old", "queued", now - MISSED_GRACE_MS - 1.0),
            task("recent", "queued", now - MISSED_GRACE_MS + 1.0),
            task("immediate", "queued", 0.0),
            task("recording", "recording", now - MISSED_GRACE_MS * 10.0),
        ];
        let n = expire_overdue(&mut tasks, now);
        assert_eq!(n, 1);
        assert_eq!(tasks[0].status, "missed");
        assert!(tasks[0].error.contains("错过"), "{}", tasks[0].error);
        assert_eq!(tasks[1].status, "queued");
        assert_eq!(tasks[2].status, "queued");
        assert_eq!(tasks[3].status, "recording");
    }

    /// P1-4：录制中写 `<最终名>.part`，收口才 rename 成正式名。
    #[test]
    fn part_path_appends_suffix_to_final_name() {
        assert_eq!(part_of("/rec/20261224-0100_台_节目.ts"), PathBuf::from("/rec/20261224-0100_台_节目.ts.part"));
        assert_eq!(part_of(""), PathBuf::from(".part"));
    }

    /// P1-4：低水位判据 —— 低于 512 MB 停，拿不到余量（u64::MAX）不停。
    #[test]
    fn disk_low_water_threshold() {
        assert!(disk_low(0));
        assert!(disk_low(LOW_WATER_BYTES - 1));
        assert!(!disk_low(LOW_WATER_BYTES));
        assert!(!disk_low(LOW_WATER_BYTES + 1));
        assert!(!disk_low(u64::MAX));
        // 低水位必须明显高于「有内容」门槛，否则还没等停就已经没空间落盘收口了
        assert!(LOW_WATER_BYTES >= MIN_USEFUL_BYTES * 1024);
    }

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
