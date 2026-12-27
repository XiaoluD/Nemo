//! 结构化日志核心（P0）：**一份机读 JSONL 主日志 + 一份原样保留的 tick.log 兼容镜像**。
//!
//! 三条写死的约定（改任一条都会把现有测试/assets 打红）：
//!
//! 1. **写序**：先 `logs/nemo.jsonl`（权威件），后 `tick.log`（兼容镜像，允许缺行）。
//! 2. **`tick.log` 行文本一个字不改**：`[{epoch_ms}] {原 msg}`。所以既有 80 个 Rust 单测、
//!    171 个 node 测试与 `tools/smoke/tauri-shell.sh` 里约 20 条精确 grep 都不受影响。
//! 3. **`emit()` 只入队**（`SyncSender::try_send`），写盘全在独立写线程 —— 渲染线程/
//!    热路径里绝不出现同步写。
//!
//! 谁在写：所有模块共用这一条通道（`append_line` 兼容入口 → `legacy()` → `emit()`）。
//! 谁在读：人（grep）、`scripts/check-jsonl.py`、崩溃现场（`LogRing` 32 条）。

pub mod config;
pub mod crash;
pub mod diag;
pub mod error;
pub mod error_codes;
pub mod redact;
pub mod sink;

use serde::Serialize;
use serde_json::{Map, Value};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicPtr, AtomicU32, AtomicU64, AtomicU8, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, TryRecvError};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

// ==================== 级别 / 子系统 ====================

/// 五档级别（对齐 syslog / OTel 语义，不发明新名词）。
///
/// 声明顺序即严重度顺序：`Trace < Debug < Info < Warn < Error` —— 级别过滤因此就是
/// 一个整数比较（`Level` → `u8`）。
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Serialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum Level {
    Trace,
    Debug,
    Info,
    Warn,
    Error,
}

impl Level {
    pub fn as_str(self) -> &'static str {
        match self {
            Level::Trace => "TRACE",
            Level::Debug => "DEBUG",
            Level::Info => "INFO",
            Level::Warn => "WARN",
            Level::Error => "ERROR",
        }
    }

    /// 大小写不敏感地解析（`NEMO_LOG=debug` / `DEBUG` / `Debug` 都认）。
    pub fn parse(s: &str) -> Option<Level> {
        match s.trim().to_ascii_lowercase().as_str() {
            "trace" => Some(Level::Trace),
            "debug" => Some(Level::Debug),
            "info" => Some(Level::Info),
            "warn" | "warning" => Some(Level::Warn),
            "error" => Some(Level::Error),
            _ => None,
        }
    }

    fn from_u8(v: u8) -> Level {
        match v {
            0 => Level::Trace,
            1 => Level::Debug,
            2 => Level::Info,
            3 => Level::Warn,
            _ => Level::Error,
        }
    }
}

/// 固定枚举，**只增不改**（新代码只能用这 14 个之一，不许在调用点现编）。
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Subsystem {
    Sys,
    Mpv,
    Web,
    Http,
    Relay,
    Epg,
    Rec,
    Remux,
    Upd,
    Ai,
    Hotkey,
    Win,
    Dock,
    Ui,
}

impl Subsystem {
    pub fn as_str(self) -> &'static str {
        match self {
            Subsystem::Sys => "sys",
            Subsystem::Mpv => "mpv",
            Subsystem::Web => "web",
            Subsystem::Http => "http",
            Subsystem::Relay => "relay",
            Subsystem::Epg => "epg",
            Subsystem::Rec => "rec",
            Subsystem::Remux => "remux",
            Subsystem::Upd => "upd",
            Subsystem::Ai => "ai",
            Subsystem::Hotkey => "hotkey",
            Subsystem::Win => "win",
            Subsystem::Dock => "dock",
            Subsystem::Ui => "ui",
        }
    }

    /// 旧 tag → 子系统。返回 `(子系统, 是不是已知 tag)`；未知 tag 落 `sys` 并在
    /// `fields.unknown_tag` 里留原文（不丢信息，也不新造枚举）。
    pub fn from_tag(tag: &str) -> (Subsystem, bool) {
        let low = tag.trim().trim_start_matches('[').trim_end_matches(']').to_ascii_lowercase();
        // `mpv/error` 这类带级别的 tag 归到主干
        let base = low.split('/').next().unwrap_or("");
        let hit = match base {
            "" | "boot" => Some(Subsystem::Sys),
            "mpv" | "pip" | "rect" | "geom" => Some(Subsystem::Mpv),
            "web" | "js" | "selftest" | "probe" | "zoom" => Some(Subsystem::Web),
            "http" => Some(Subsystem::Http),
            "ysp" => Some(Subsystem::Relay),
            "epg" => Some(Subsystem::Epg),
            "rec" | "rec-probe" => Some(Subsystem::Rec),
            "remux" => Some(Subsystem::Remux),
            "upd" => Some(Subsystem::Upd),
            "ai" => Some(Subsystem::Ai),
            "hotkey" | "hotkey-test" | "window" => Some(Subsystem::Hotkey),
            "win" | "winfs" | "watch" | "resize" | "resize-diag" => Some(Subsystem::Win),
            "dock" => Some(Subsystem::Dock),
            "menu" | "notify-open" | "smoke" => Some(Subsystem::Ui),
            _ => None,
        };
        match hit {
            Some(s) => (s, true),
            None => (Subsystem::Sys, false),
        }
    }
}

// ==================== 记录 ====================

pub const SCHEMA_VERSION: u32 = 1;
const MSG_MAX: usize = 1024;

/// 一条日志记录。字段与 `logging-design/log-record.schema.json` 一一对应
/// （`additionalProperties: false`，别往里塞 schema 之外的东西）。
#[derive(Clone, Debug, Serialize)]
pub struct LogRecord {
    pub schema_version: u32,
    /// RFC3339 毫秒 + 本机时区偏移，例 `2026-12-24T14:32:01.123+08:00`
    pub ts: String,
    pub level: Level,
    pub subsystem: Subsystem,
    /// 点分小写事件名（`mpv.loadfile.timeout`），是契约：改文案不改它
    pub event: String,
    pub msg: String,
    /// `NEMO-<AREA>-<NNN>`。ERROR 必填；WARN 可带；INFO/DEBUG 不带
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    /// 6 位 hex 报障事件 ID。**凡带 code 必填**（schema allOf 第 3 条）
    #[serde(skip_serializing_if = "Option::is_none")]
    pub event_id: Option<String>,
    /// 一次用户操作的串联 id（点台 → loadfile → 首帧/失败）
    #[serde(skip_serializing_if = "Option::is_none")]
    pub op_id: Option<String>,
    pub session_id: String,
    pub app_version: String,
    pub platform: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thread: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fields: Option<Map<String, Value>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repeat: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_ts: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stack: Option<String>,
    /// 自监控：截至本行日志系统累计丢弃条数
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dropped: Option<u64>,
    /// `tick.log` 镜像原文（**不进 JSONL**）
    #[serde(skip)]
    pub legacy_line: Option<String>,
    /// 同一个时刻的 epoch 毫秒（写 tick 镜像用；`ts` 是给人看的）
    #[serde(skip)]
    pub ts_ms: u64,
}

impl LogRecord {
    pub fn new(level: Level, subsystem: Subsystem, event: &str, msg: impl Into<String>) -> LogRecord {
        LogRecord {
            schema_version: SCHEMA_VERSION,
            ts: String::new(),
            level,
            subsystem,
            event: event.to_string(),
            msg: truncate_chars(&msg.into(), MSG_MAX),
            code: None,
            event_id: None,
            op_id: None,
            session_id: String::new(),
            app_version: String::new(),
            platform: String::new(),
            thread: None,
            fields: None,
            repeat: None,
            first_ts: None,
            stack: None,
            dropped: None,
            legacy_line: None,
            ts_ms: 0,
        }
    }

    /// 挂稳定错误码。**带码必带 event_id** —— 这里一并生成，调用点不许自己拼。
    pub fn code(mut self, code: &str) -> Self {
        self.code = Some(code.to_string());
        if self.event_id.is_none() {
            self.event_id = Some(next_event_id());
        }
        self
    }

    /// 换事件名（`legacy()` 出来的记录要归到真正的事件上时用）。
    pub fn event(mut self, event: &str) -> Self {
        self.event = event.to_string();
        self
    }

    pub fn level(mut self, level: Level) -> Self {
        self.level = level;
        self
    }

    pub fn subsystem(mut self, subsystem: Subsystem) -> Self {
        self.subsystem = subsystem;
        self
    }

    pub fn field(mut self, key: &str, value: impl Into<Value>) -> Self {
        self.fields
            .get_or_insert_with(Map::new)
            .insert(key.to_string(), value.into());
        self
    }

    pub fn op(mut self, op_id: Option<&str>) -> Self {
        if let Some(o) = op_id {
            if !o.is_empty() {
                self.op_id = Some(o.to_string());
            }
        }
        self
    }

    pub fn stack(mut self, stack: impl Into<String>) -> Self {
        self.stack = Some(truncate_chars(&stack.into(), 4096));
        self
    }

    /// 附上 tick.log 镜像原文（原字符串进、原字符串出）。
    pub fn legacy_line(mut self, line: impl Into<String>) -> Self {
        self.legacy_line = Some(line.into());
        self
    }

    pub fn emit(self) {
        emit(self);
    }

    /// 补公共字段（ts / session / 版本 / 平台 / 线程）。在级别过滤**之后**才做，
    /// 否则「低于级别的 emit ≤ 200ns」这条预算守不住。
    fn fill_common(&mut self) {
        self.ts_ms = now_ms() as u64;
        if self.ts.is_empty() {
            self.ts = fmt_ts(self.ts_ms);
        }
        if self.session_id.is_empty() {
            self.session_id = meta().session_id.clone();
        }
        if self.app_version.is_empty() {
            self.app_version = meta().app_version.clone();
        }
        if self.platform.is_empty() {
            self.platform = meta().platform.to_string();
        }
        if self.thread.is_none() && self.level >= Level::Warn {
            self.thread = std::thread::current().name().map(|s| truncate_chars(s, 32));
        }
        // fields 值按 schema 上限（512 字符）截断：校验脚本会按它卡，别让日志自己违规
        if let Some(f) = self.fields.as_mut() {
            for v in f.values_mut() {
                if let Value::String(s) = v {
                    if s.chars().count() > 512 {
                        *s = truncate_chars(s, 512);
                    }
                }
            }
        }
    }
}

// ==================== 构造快捷方式 ====================

/// ERROR 记录（必须带稳定码；event_id 自动生成）。
pub fn error(code: &str, event: &str, msg: impl Into<String>) -> LogRecord {
    LogRecord::new(Level::Error, Subsystem::Sys, event, msg).code(code)
}

pub fn warn(event: &str, msg: impl Into<String>) -> LogRecord {
    LogRecord::new(Level::Warn, Subsystem::Sys, event, msg)
}

pub fn warn_code(code: &str, event: &str, msg: impl Into<String>) -> LogRecord {
    LogRecord::new(Level::Warn, Subsystem::Sys, event, msg).code(code)
}

pub fn info(event: &str, msg: impl Into<String>) -> LogRecord {
    LogRecord::new(Level::Info, Subsystem::Sys, event, msg)
}

pub fn debug(event: &str, msg: impl Into<String>) -> LogRecord {
    LogRecord::new(Level::Debug, Subsystem::Sys, event, msg)
}

// ==================== 兼容入口：旧 `[tag] 文案` 行 ====================

/// 把一行旧格式文本（`[mpv] loadfile http://…`）变成一条结构化记录。
///
/// **级别固定 INFO**：P0 不做「按文案猜级别」的启发式 —— 猜错比不猜更坏
/// （真该是 ERROR 的点由调用方显式 `.level(Level::Error).code(...)` 升级）。
pub fn legacy(line: &str) -> LogRecord {
    let (tag, rest) = split_tag(line);
    let (sub, known) = match tag {
        Some(t) => Subsystem::from_tag(t),
        None => (Subsystem::Sys, true),
    };
    let event = match tag {
        Some(t) => format!("legacy.{}", event_token(t)),
        None => "legacy.line".to_string(),
    };
    let msg = if rest.trim().is_empty() { line.trim().to_string() } else { rest.trim_end().to_string() };
    let mut r = LogRecord::new(Level::Info, sub, &event, msg).legacy_line(line.to_string());
    if !known {
        if let Some(t) = tag {
            r = r.field("unknown_tag", t.to_string());
        }
    }
    r
}

/// 兼容入口：签名与语义与迁移前完全一致（`pub(crate)`，104 处调用点一行不改）。
/// 内部改成「结构化记录 + 原样 tick.log 镜像」，写盘由写线程异步做。
pub fn append_line(_app: &tauri::AppHandle, line: &str) {
    legacy(line).emit();
}

/// `"[mpv] end-file reason=EOF"` → `(Some("mpv"), "end-file reason=EOF")`。
fn split_tag(line: &str) -> (Option<&str>, &str) {
    if let Some(rest) = line.strip_prefix('[') {
        if let Some(i) = rest.find(']') {
            let tag = &rest[..i];
            if !tag.is_empty() && tag.len() <= 24 && !tag.contains(' ') {
                let mut body = &rest[i + 1..];
                if let Some(b) = body.strip_prefix(' ') {
                    body = b;
                }
                return (Some(tag), body);
            }
        }
    }
    (None, line)
}

/// tag → 事件名片段（小写 + 非字母数字换下划线）。
fn event_token(tag: &str) -> String {
    let mut out = String::new();
    for c in tag.to_ascii_lowercase().chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' {
            out.push(c);
        } else {
            out.push('_');
        }
        if out.len() >= 40 {
            break;
        }
    }
    if out.is_empty() {
        out.push_str("line");
    }
    out
}

// ==================== emit：只入队 ====================

const QUEUE_CAP: usize = 4096;
const BATCH: usize = 64;
const FLUSH_TICK: Duration = Duration::from_millis(200);

struct LogHandle {
    tx: SyncSender<Cmd>,
    dropped: Arc<AtomicU64>,
    last_err: Arc<Mutex<Option<String>>>,
}

enum Cmd {
    Rec(LogRecord),
    SetRoot(PathBuf),
    Flush(SyncSender<()>),
    /// 用户主动清除（设置 › 日志与诊断 ›「清空日志」）：删 `logs/`（含 crash）+ 轮转件，
    /// 清空 `tick.log` 只留一行声明。在写线程里做 —— 唯一写者，不会和 flush 抢文件。
    Clear,
}

static LOG: OnceLock<LogHandle> = OnceLock::new();
static LEVEL: AtomicU8 = AtomicU8::new(Level::Info as u8);
/// `tick.log` 镜像开关（`init()` 按 `LogConfig.legacy_tick` 写一次；诊断包 `meta.json` 读它，A-08）。
static LEGACY_TICK: AtomicBool = AtomicBool::new(true);

/// 当前生效的级别门槛（诊断包 `meta.json` 的 `log.level` 读它，不另存一份）。
pub fn current_level() -> Level {
    Level::from_u8(LEVEL.load(Ordering::Relaxed))
}

/// 当前生效的 `legacy_tick` 开关（A-08：`meta.json` 的 `log.legacy_tick` 读它，不再硬编码 true）。
pub fn legacy_tick_enabled() -> bool {
    LEGACY_TICK.load(Ordering::Relaxed)
}

static DATA_ROOT: Mutex<PathBuf> = Mutex::new(PathBuf::new());

/// panic hook 专用的根目录快照（A-01：hook 内**不许拿锁**，连锁内无 panic 路径的也不拿）。
///
/// 为什么不用 `DATA_ROOT.lock()`：panic 可能就发生在某个持有/等待这把锁的线程里，
/// hook 里再 `lock()` 就是自锁死（进程挂住、崩溃文件也写不出来）。
/// 这里存一个 leak 出来的 `PathBuf` 指针，写入侧（`init`/`set_data_root`）原子换指针，
/// 读侧只有一次 `load` —— 进程生命期内换指针 ≤2 次，leak 的几百字节可忽略。
static HOOK_ROOT: AtomicPtr<PathBuf> = AtomicPtr::new(std::ptr::null_mut());

/// 把根目录快照给 panic hook（非 hook 路径调；换目录时再调一次）。
fn publish_hook_root(dir: &Path) {
    let cur = HOOK_ROOT.load(Ordering::Acquire);
    // SAFETY: 非空指针只可能来自本函数的 `Box::leak`（永不释放），解引用读比较安全。
    if !cur.is_null() && unsafe { &*cur } == dir {
        return;
    }
    let leaked = Box::leak(Box::new(dir.to_path_buf())) as *mut PathBuf;
    HOOK_ROOT.store(leaked, Ordering::Release);
}

/// panic hook 专用的根目录：**不拿锁**（A-01）。没发布过快照就退回 `config::data_dir()`
/// —— 那条路是纯环境变量 + 路径拼接，同样不碰我们的锁。
pub fn data_root_for_hook() -> PathBuf {
    let p = HOOK_ROOT.load(Ordering::Acquire);
    if p.is_null() {
        config::data_dir()
    } else {
        // SAFETY: 见 `publish_hook_root`：非空指针永远是 leak 出来、只读的 PathBuf。
        unsafe { &*p }.clone()
    }
}

/// 唯一的写入入口。**不阻塞**：队列满了就丢一条并计数（播放线程绝不因日志卡住）。
pub fn emit(mut rec: LogRecord) {
    let pass = (rec.level as u8) >= LEVEL.load(Ordering::Relaxed);
    #[cfg(test)]
    let pass = pass || tests::capture_on();
    if !pass {
        return;
    }
    rec.fill_common();
    #[cfg(test)]
    tests::capture_push(&rec);
    ring_push(&rec);
    let Some(h) = LOG.get() else { return };
    if h.tx.try_send(Cmd::Rec(rec)).is_err() {
        let n = h.dropped.fetch_add(1, Ordering::Relaxed) + 1;
        // 唯一允许的 stderr：每 1000 条报一次，避免刷屏
        if n % 1000 == 0 {
            eprintln!("[log] 写队列满，已丢 {n} 条");
        }
    }
}

// ==================== 崩溃现场用的环缓冲（32 条）====================

pub const RING_CAP: usize = 32;

#[derive(Clone)]
pub struct Mini {
    pub ts_ms: u64,
    pub level: &'static str,
    pub subsystem: &'static str,
    pub code: Option<String>,
    pub msg: String,
}

/// 用 `OnceLock` 而不是 `Lazy`（A-10）：panic hook 里**不许首次初始化 Lazy** ——
/// 一旦 panic 发生在初始化途中，hook 里再取同一个 `Lazy` 就是死锁。
/// 这里 `snapshot_ring_try()` 只 `get()`（不 init），没初始化过就返回空。
static RING: OnceLock<Mutex<VecDeque<Mini>>> = OnceLock::new();

pub fn ensure_ring() {
    RING.get_or_init(|| Mutex::new(VecDeque::with_capacity(RING_CAP)));
}

fn ring_push(rec: &LogRecord) {
    let Some(m) = RING.get() else { return };
    let Ok(mut q) = m.try_lock() else { return }; // try_lock：非阻塞
    if q.len() >= RING_CAP {
        q.pop_front();
    }
    q.push_back(Mini {
        ts_ms: rec.ts_ms,
        level: rec.level.as_str(),
        subsystem: rec.subsystem.as_str(),
        code: rec.code.clone(),
        msg: truncate_chars(&rec.msg, 200),
    });
}

/// panic hook 专用：`try_lock` 拿不到就返回空（现场退化成「只有 file:line + msg」，
/// 照样可定位，绝不因为拿不到锁就卡死）。
pub fn snapshot_ring_try() -> Vec<Mini> {
    let Some(m) = RING.get() else { return Vec::new() };
    match m.try_lock() {
        Ok(q) => q.iter().cloned().collect(),
        Err(_) => Vec::new(),
    }
}

// ==================== 全局元数据 ====================

struct Meta {
    session_id: String,
    app_version: String,
    platform: &'static str,
}

static META: OnceLock<Meta> = OnceLock::new();

fn platform() -> &'static str {
    if cfg!(target_os = "macos") {
        "macos"
    } else if cfg!(windows) {
        "windows"
    } else {
        "linux"
    }
}

fn meta() -> &'static Meta {
    // 注意：这里不能用「需要锁」或「会 panic」的东西 —— 崩溃路径也会走到。
    META.get_or_init(|| Meta {
        session_id: format!("s_{:08x}", random_u32()),
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        platform: platform(),
    })
}

/// 进程启动生成的 session id（`s_` + 8 位 hex）。
pub fn session_id() -> String {
    meta().session_id.clone()
}

// ==================== event_id / op_id ====================

static EVENT_SEED: AtomicU32 = AtomicU32::new(0);
static EVENT_SEQ: AtomicU32 = AtomicU32::new(0);
static OP_SEED: AtomicU32 = AtomicU32::new(0);
static OP_SEQ: AtomicU32 = AtomicU32::new(0);

fn random_u32() -> u32 {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0x9e37_79b9);
    let mut x = (nanos as u32) ^ ((nanos >> 32) as u32).rotate_left(13) ^ (std::process::id() << 8);
    // splitmix32 一轮，防「同一纳秒两个值相邻」
    x = x.wrapping_add(0x9e37_79b9);
    let mut z = x;
    z = (z ^ (z >> 16)).wrapping_mul(0x21f0_aa93);
    z = (z ^ (z >> 15)).wrapping_mul(0x735a_2d99);
    let out = z ^ (z >> 16);
    if out == 0 {
        0x5bd1_e995
    } else {
        out
    }
}

fn seed_of(cell: &AtomicU32) -> u32 {
    let s = cell.load(Ordering::Relaxed);
    if s != 0 {
        return s;
    }
    let s = random_u32();
    cell.store(s, Ordering::Relaxed);
    s
}

/// 6 位 hex 报障事件 ID（`^[0-9a-f]{6}$`）。
///
/// 4 位在 14 天保留期（约 300 条 ERROR）时生日碰撞约 50% —— 改 6 位约 0.07%。
/// 生成：随机种子 + 自增（奇数乘子保证低 24 位走遍全空间，同一 session 内不重复）。
pub fn next_event_id() -> String {
    let seed = seed_of(&EVENT_SEED);
    let n = EVENT_SEQ.fetch_add(1, Ordering::Relaxed);
    format!("{:06x}", seed.wrapping_add(n.wrapping_mul(0x9e37_79b1)) & 0x00ff_ffff)
}

/// 一次用户操作的串联 id（`^op_[0-9a-f]{6}$`）。
pub fn new_op_id() -> String {
    let seed = seed_of(&OP_SEED);
    let n = OP_SEQ.fetch_add(1, Ordering::Relaxed);
    format!("op_{:06x}", seed.wrapping_add(n.wrapping_mul(0x85eb_ca6b)) & 0x00ff_ffff)
}

// ==================== 时间 ====================

pub fn now_ms() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as f64)
        .unwrap_or(0.0)
}

/// 本机时区偏移（秒）。`i32::MIN` = 还没探测过。
static TZ_OFFSET: AtomicI32 = AtomicI32::new(i32::MIN);

/// 探测本机时区偏移（`date +%z`，进程生命期只跑一次）。在 `warm()` / `init()` 里提前做。
pub fn ensure_tz() {
    if TZ_OFFSET.load(Ordering::Relaxed) != i32::MIN {
        return;
    }
    let off = detect_tz_offset().unwrap_or(0);
    TZ_OFFSET.store(off, Ordering::Relaxed);
}

#[cfg(unix)]
fn detect_tz_offset() -> Option<i32> {
    let out = std::process::Command::new("date").arg("+%z").output().ok()?;
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    // "+0800" / "-0530"
    let sign = match s.chars().next()? {
        '+' => 1,
        '-' => -1,
        _ => return None,
    };
    let digits: String = s.chars().skip(1).filter(|c| c.is_ascii_digit()).collect();
    if digits.len() < 4 {
        return None;
    }
    let h: i32 = digits[0..2].parse().ok()?;
    let m: i32 = digits[2..4].parse().ok()?;
    Some(sign * (h * 3600 + m * 60))
}

#[cfg(not(unix))]
fn detect_tz_offset() -> Option<i32> {
    None // 非 unix 不发命令；ts 退回 UTC（后缀 Z）
}

/// epoch 毫秒 → `2026-12-24T14:32:01.123+08:00`（本机时区；偏移未知时用 UTC + `Z`）。
pub fn fmt_ts(ms: u64) -> String {
    let raw = TZ_OFFSET.load(Ordering::Relaxed);
    let (local_secs, suffix) = match raw {
        i32::MIN => (ms as i64 / 1000, "Z".to_string()),
        off => {
            let off = off as i64;
            let sign = if off < 0 { '-' } else { '+' };
            let a = off.abs();
            (
                ms as i64 / 1000 + off,
                format!("{sign}{:02}:{:02}", a / 3600, (a % 3600) / 60),
            )
        }
    };
    let millis = ms % 1000;
    let days = local_secs.div_euclid(86400);
    let sod = local_secs.rem_euclid(86400);
    let (y, mo, d) = civil_from_days(days);
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}{}",
        y,
        mo,
        d,
        sod / 3600,
        (sod % 3600) / 60,
        sod % 60,
        millis,
        suffix
    )
}

/// 日期换算（Howard Hinnant 的 civil_from_days，全整数、无依赖）。
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64; // [0, 146096]
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn truncate_chars(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    s.chars().take(max).collect()
}

// ==================== 数据根目录 ====================

/// 当前数据根目录（`log::init()` 用 `config::data_dir()` 先填一次，
/// `setup()` 里再用 `app_data_dir()` 校正）。
pub fn data_root() -> PathBuf {
    match DATA_ROOT.lock() {
        Ok(g) if !g.as_os_str().is_empty() => g.clone(),
        _ => config::data_dir(),
    }
}

pub fn logs_dir() -> PathBuf {
    data_root().join("logs")
}

/// `setup()` 里用 `app.path().app_data_dir()` 校正一次：不一致就以它为准。
pub fn set_data_root(dir: PathBuf) {
    let cur = data_root();
    publish_hook_root(&dir); // A-01：hook 的只读快照跟着换（相同目录时是空操作）
    if cur == dir {
        return;
    }
    if let Ok(mut g) = DATA_ROOT.lock() {
        *g = dir.clone();
    }
    if let Some(h) = LOG.get() {
        let _ = h.tx.try_send(Cmd::SetRoot(dir.clone()));
    }
    debug(
        "log.data_root.corrected",
        format!("日志目录以 app_data_dir 为准：{}", dir.display()),
    )
    .emit();
}

/// panic hook 安装**之前**把根目录快照发布出去（`crash::warm()` 调，A-01）。
pub fn prime_hook_root() {
    publish_hook_root(&data_root());
}

// ==================== 初始化 / 关闭 ====================

/// 初始化日志系统（幂等）。
///
/// **时序**：必须在 `paths::adopt_legacy_data_home()` **之后**（否则旧数据迁移的 notes
/// 会被丢在没初始化的通道里），且**早于** `tauri::Builder`（崩溃 hook 要在窗口之前装好）。
pub fn init() {
    ensure_tz();
    ensure_ring();
    diag::mark_start();
    // 诊断模式真值在 `native-prefs.json`（设置页 `diag-mode` 写它）；这里没有 AppHandle，
    // 直接按同一个 data_dir 读文件（`config::read_diag_pref`）。下次启动生效是设计口径。
    let diag_on = config::read_diag_pref(&config::data_dir());
    let (cfg, warn) = config::resolve(|k| std::env::var(k).ok(), diag_on);
    LEVEL.store(cfg.level as u8, Ordering::Relaxed);
    LEGACY_TICK.store(cfg.legacy_tick, Ordering::Relaxed); // A-08：meta.json 读它
    let root = config::data_dir();
    if let Ok(mut g) = DATA_ROOT.lock() {
        if g.as_os_str().is_empty() {
            *g = root.clone();
        }
    }
    let root = data_root();
    publish_hook_root(&root); // A-01：hook 只用这份只读快照（不拿锁）
    let dropped = Arc::new(AtomicU64::new(0));
    let last_err = Arc::new(Mutex::new(None));
    let (tx, rx) = std::sync::mpsc::sync_channel::<Cmd>(QUEUE_CAP);
    let handle = LogHandle {
        tx,
        dropped: Arc::clone(&dropped),
        last_err: Arc::clone(&last_err),
    };
    if LOG.set(handle).is_err() {
        return; // 已经初始化过
    }
    let writer = Writer::new(cfg, root, dropped, last_err);
    std::thread::Builder::new()
        .name("nemo.log.writer".into())
        .spawn(move || writer.loop_forever(rx))
        .ok();

    // 配置错误要大声说：在刷任何别的东西之前先写（进 jsonl + tick.log + stderr）
    if let Some(w) = warn {
        eprintln!("[log] {w}");
        LogRecord::new(Level::Warn, Subsystem::Sys, "log.config.invalid", w.clone())
            .legacy_line(format!("[log] {w}"))
            .emit();
    }
    info(
        "boot.start",
        format!(
            "日志就绪 level={} legacy_tick={} jsonl=true",
            cfg.level.as_str(),
            cfg.legacy_tick
        ),
    )
    .field("app_version", env!("CARGO_PKG_VERSION"))
    .field("platform", platform())
    .emit();
}

/// 立刻把已入队的记录刷盘（最多等 `timeout_ms`）。退出前调一次，
/// 免得「退出事件」那条记录还留在队列里进程就没了。
pub fn flush(timeout_ms: u64) {
    let Some(h) = LOG.get() else { return };
    let (tx, rx) = std::sync::mpsc::sync_channel::<()>(0);
    if h.tx.try_send(Cmd::Flush(tx)).is_err() {
        return;
    }
    let _ = rx.recv_timeout(Duration::from_millis(timeout_ms));
}

/// 清空日志（异步，交写线程执行；`flush()` 一下就能确保真的做完）。
pub fn clear() -> bool {
    let Some(h) = LOG.get() else { return false };
    let mut ok = h.tx.try_send(Cmd::Clear).is_ok();
    if !ok {
        // 队列满就等一会儿再试一次（用户点的操作，值得等一下）
        for _ in 0..20 {
            std::thread::sleep(Duration::from_millis(5));
            if h.tx.try_send(Cmd::Clear).is_ok() {
                ok = true;
                break;
            }
        }
    }
    ok
}

/// 读最近 `n` 行日志（给设置页「查看日志」）。先读 `tick.log`（人眼友好），没有就退到
/// `logs/nemo.jsonl`。返回前**过一遍 `redact::scrub`**（历史文件可能是旧版本写的）。
/// 读不到一律返回空串，不报错。`n` 夹在 `1..=500`。
pub fn tail_lines(n: usize) -> String {
    let n = n.clamp(1, 500);
    let root = data_root();
    let text = std::fs::read(root.join("tick.log"))
        .ok()
        .filter(|b| !b.is_empty())
        .or_else(|| std::fs::read(root.join("logs").join("nemo.jsonl")).ok())
        .map(|b| String::from_utf8_lossy(&b).into_owned())
        .unwrap_or_default();
    if text.is_empty() {
        return String::new();
    }
    let lines: Vec<&str> = text.lines().collect();
    let start = lines.len().saturating_sub(n);
    redact::scrub(&lines[start..].join("\n"))
}

/// 自监控读数：`(dropped, last_write_err)`。P1 的诊断包 `meta.json` 就是带这两个字段。
pub fn stats() -> (u64, Option<String>) {
    match LOG.get() {
        Some(h) => {
            let n = h.dropped.load(Ordering::Relaxed);
            let e = h.last_err.lock().ok().and_then(|g| g.clone());
            (n, e)
        }
        None => (0, None),
    }
}

/// 队列满导致的丢包计数（测试/诊断用）。
pub fn dropped_count() -> u64 {
    LOG.get().map(|h| h.dropped.load(Ordering::Relaxed)).unwrap_or(0)
}

// ==================== 写线程（唯一写者）====================

struct Writer {
    cfg: config::LogConfig,
    root: PathBuf,
    file: Option<sink::FileSink>,
    tick: sink::TickSink,
    backoff: sink::Backoff,
    buf: Vec<LogRecord>,
    acks: Vec<SyncSender<()>>,
    dropped: Arc<AtomicU64>,
    last_err: Arc<Mutex<Option<String>>>,
    /// 之前失败过（写成功时要 WARN 一次并清零）
    recovering: bool,
    last_touch: Instant,
}

impl Writer {
    fn new(
        cfg: config::LogConfig,
        root: PathBuf,
        dropped: Arc<AtomicU64>,
        last_err: Arc<Mutex<Option<String>>>,
    ) -> Writer {
        let tick = sink::TickSink::new(&root);
        Writer {
            cfg,
            root,
            file: None,
            tick,
            backoff: sink::Backoff::new(),
            buf: Vec::with_capacity(BATCH),
            acks: Vec::new(),
            dropped,
            last_err,
            recovering: false,
            last_touch: Instant::now(),
        }
    }

    fn on_cmd(&mut self, cmd: Cmd) {
        match cmd {
            Cmd::Rec(r) => self.buf.push(r),
            Cmd::SetRoot(p) => {
                self.root = p.clone();
                self.tick = sink::TickSink::new(&p);
                self.file = None; // 换目录：重新打开
                self.backoff.reset();
            }
            Cmd::Flush(ack) => self.acks.push(ack),
            Cmd::Clear => self.clear_all(),
        }
    }

    /// 清空日志（设计 §10「用户主动清除」）。`logs/` 整个删（含 crash/ 与 last-crash.json），
    /// 轮转件 `tick.log.1/.2` 删，再写一份只含一行声明的 `tick.log`。
    fn clear_all(&mut self) {
        self.buf.clear();
        self.file = None;
        self.backoff.reset();
        self.tick = sink::TickSink::new(&self.root);
        let _ = std::fs::remove_dir_all(self.root.join("logs")); // log:ok 清日志：删不掉也不阻断后续写入
        for name in ["tick.log.1", "tick.log.2"] {
            let _ = std::fs::remove_file(self.root.join(name)); // log:ok 同上，旧归档删不掉无害
        }
        let line = format!("[{}] [sys] 日志已被用户清空\n", now_ms() as u64);
        let _ = std::fs::write(self.root.join("tick.log"), line); // log:ok 同上，写线程已在执行清空
    }

    fn loop_forever(mut self, rx: Receiver<Cmd>) {
        loop {
            // 有记录就立刻醒（不是「固定等 200ms」）—— 首条延迟接近 0，
            // 只有连发时才靠 200ms 的上界兜底；批大小有界（BATCH），不会把内存拉爆。
            match rx.recv_timeout(FLUSH_TICK) {
                Ok(cmd) => self.on_cmd(cmd),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
            while self.buf.len() < BATCH {
                match rx.try_recv() {
                    Ok(cmd) => self.on_cmd(cmd),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => break,
                }
            }
            self.housekeeping();
            if self.buf.is_empty() {
                self.ack_all();
                continue;
            }
            self.flush_batch();
            self.ack_all();
        }
    }

    /// 每 30s touch 一次 `logs/session.json` 心跳（用于判断「上次是不是正常退出」）。
    fn housekeeping(&mut self) {
        if self.last_touch.elapsed() >= Duration::from_secs(30) {
            self.last_touch = Instant::now();
            crash::touch_session(&self.root);
        }
    }

    fn note_err(&mut self, msg: String) {
        self.recovering = true;
        match self.last_err.lock() {
            Ok(mut g) => *g = Some(msg),
            Err(e) => *e.into_inner() = Some(msg),
        }
    }

    /// 轮转/镜像写失败（A-02）：除了 `note_err`，**当场**落一条 WARN `NEMO-SYS-011`。
    ///
    /// 为什么不能只 `note_err`：那只在「之后写成功」时才变成一条 `log.write.recovered`
    /// 并带出 cause —— 而用户报障时（取诊断包）看到的往往是「失败一直在持续」，
    /// 那段时间里 `last_write_err` 只有诊断包能看见，jsonl/tick.log 里一个字都没有。
    ///
    /// 直接写 sink（**不进 `buf`**）：这里是写线程内部，塞回队列等于自己喂自己。
    fn warn_rotate_failed(&mut self, msg: String) {
        self.note_err(msg.clone());
        let rec = LogRecord::new(
            Level::Warn,
            Subsystem::Sys,
            "sys.data_dir.unwritable",
            "日志轮转/镜像写失败，已续写旧文件",
        )
        .code("NEMO-SYS-011")
        .field("cause", msg);
        let safe = redact::scrub_record(&rec);
        let write_res = match self.file.as_mut() {
            Some(f) => f.write_batch(std::slice::from_ref(&safe)).err(),
            None => None,
        };
        if let Some(e) = write_res {
            self.note_err(format!("jsonl: {e}"));
            self.file = None;
        }
    }

    fn flush_batch(&mut self) {
        if self.file.is_none() {
            match sink::open_or_defer(&self.root.join("logs"), &mut self.backoff) {
                sink::OpenOutcome::Ready(f) => self.file = Some(f),
                sink::OpenOutcome::Waiting => {}
                sink::OpenOutcome::Failed(e) => self.note_err(format!("open: {e}")),
            }
        }
        // 自监控：把累计丢弃数挂在**本批最后一条**上（诊断包能看到丢了多少）
        let total = self.dropped.load(Ordering::Relaxed);
        if total > 0 {
            if let Some(last) = self.buf.last_mut() {
                last.dropped = Some(total);
            }
        }
        let any_err = self.buf.iter().any(|r| r.level == Level::Error);
        // 写盘前脱敏（设计 §8 原则①）：jsonl/errors 落盘的是洗过的副本；
        // tick.log 镜像仍用 `self.buf` 原记录（行文本一字不变，由 `legacy_line` 决定）。
        let scrubbed: Vec<LogRecord> = self.buf.iter().map(redact::scrub_record).collect();
        // ① 权威件：logs/nemo.jsonl + errors.jsonl
        let mut wrote_ok = false;
        let mut rot_warn: Option<String> = None;
        match self.file.as_mut() {
            Some(f) => match f.write_batch(&scrubbed) {
                Ok(()) => {
                    wrote_ok = true;
                    if any_err {
                        f.sync(); // ERROR 立即 sync_data：崩溃现场不能还在 page cache
                    }
                    rot_warn = f.take_warn(); // A-02：轮转失败要说出来（已续写旧文件）
                }
                Err(e) => {
                    // 丢的是权威件 → 必须计数
                    self.dropped.fetch_add(self.buf.len() as u64, Ordering::Relaxed);
                    self.note_err(format!("jsonl: {e}"));
                    self.file = None;
                }
            },
            None => {
                // open 失败 / 退避期间：每批都丢 → dropped += len
                self.dropped.fetch_add(self.buf.len() as u64, Ordering::Relaxed);
            }
        }
        if let Some(w) = rot_warn {
            self.warn_rotate_failed(format!("jsonl: {w}"));
        }
        // ② 兼容镜像：tick.log（写序固定在 jsonl 之后；写失败**不加 dropped**）
        if self.cfg.legacy_tick {
            let lines: Vec<String> = self
                .buf
                .iter()
                .filter_map(|r| r.legacy_line.as_ref().map(|l| format!("[{}] {}", r.ts_ms, l)))
                .collect();
            if !lines.is_empty() {
                match self.tick.write_lines(&lines) {
                    Ok(None) => {}
                    Ok(Some(w)) => {
                        // 轮转失败（Windows 文件锁）：已续写旧文件，不加 dropped
                        self.warn_rotate_failed(format!("tick: {w}"));
                    }
                    Err(e) => self.warn_rotate_failed(format!("tick: {e}")),
                }
            }
        }
        if wrote_ok && self.recovering {
            self.recovering = false;
            let why = self
                .last_err
                .lock()
                .ok()
                .and_then(|mut g| g.take())
                .unwrap_or_default();
            if let Ok(mut g) = self.last_err.lock() {
                *g = None;
            }
            let n = self.dropped.load(Ordering::Relaxed);
            let rec = LogRecord::new(
                Level::Warn,
                Subsystem::Sys,
                "log.write.recovered",
                "日志写盘已恢复",
            )
            .field("cause", why)
            .field("dropped", n);
            // 直接落盘：这条不能进 buf（下面紧接着 clear，会被吞掉）
            let safe = redact::scrub_record(&rec);
            let write_res = match self.file.as_mut() {
                Some(f) => f.write_batch(std::slice::from_ref(&safe)).err(),
                None => None,
            };
            if let Some(e) = write_res {
                self.note_err(format!("jsonl: {e}"));
                self.file = None;
            }
        }
        self.buf.clear();
    }

    fn ack_all(&mut self) {
        for a in self.acks.drain(..) {
            let _ = a.send(());
        }
    }
}

// ==================== 单测夹具（A-15）====================

/// 测试用 sink：`capture()` 取走自上次调用以来 `emit()` 过的记录。
///
/// **生产路径零开销**：所有采集代码都在 `#[cfg(test)]` 里，release 编译后一行不剩。
#[cfg(test)]
#[allow(dead_code)]
pub struct VecSink(Vec<LogRecord>);

#[cfg(test)]
pub mod tests {
    use super::*;

    static CAPTURE: Mutex<VecSink> = Mutex::new(VecSink(Vec::new()));
    static CAPTURE_ON: AtomicBool = AtomicBool::new(false);
    static CAPTURE_GUARD: Mutex<()> = Mutex::new(());

    pub(super) fn capture_on() -> bool {
        CAPTURE_ON.load(Ordering::Relaxed)
    }

    pub(super) fn capture_push(rec: &LogRecord) {
        if let Ok(mut g) = CAPTURE.lock() {
            g.0.push(rec.clone());
        }
    }

    /// 拿采集权（顺便清空旧记录）。**并行单测请在这个 guard 下断言**，
    /// 否则别的测试发出的记录会串进来。
    pub fn capture_guard() -> std::sync::MutexGuard<'static, ()> {
        let g = CAPTURE_GUARD.lock().unwrap_or_else(|e| e.into_inner());
        CAPTURE_ON.store(true, Ordering::Relaxed);
        if let Ok(mut c) = CAPTURE.lock() {
            c.0.clear();
        }
        g
    }

    /// 取走采集到的记录（并清空）。用法：`capture_guard()` → 触发 → `capture()`。
    pub fn capture() -> Vec<LogRecord> {
        let mut g = CAPTURE.lock().unwrap_or_else(|e| e.into_inner());
        std::mem::take(&mut g.0)
    }

    /// 关掉采集（避免影响后续单测）。
    pub fn capture_off() {
        CAPTURE_ON.store(false, Ordering::Relaxed);
    }
}

// ==================== 自测 ====================

#[cfg(test)]
mod shape_tests {
    use super::*;

    #[test]
    fn level_order_and_parse() {
        assert!(Level::Error > Level::Warn && Level::Warn > Level::Info && Level::Info > Level::Debug);
        assert_eq!(Level::parse("warn"), Some(Level::Warn));
        assert_eq!(Level::parse("NOT_A_LEVEL"), None);
        assert_eq!(Level::Error.as_str(), "ERROR");
    }

    /// `[tag] rest` 解析：每个已知 tag 都要落到对的子系统（落错 = 检索时分错桶）。
    #[test]
    fn legacy_tag_maps_to_subsystem() {
        for (line, want) in [
            ("[mpv] loadfile http://x", Subsystem::Mpv),
            ("[mpv/error] ssl handshake failed", Subsystem::Mpv),
            ("[rec] 录完", Subsystem::Rec),
            ("[rec-probe] 通过", Subsystem::Rec),
            ("[ysp] 清单 cctv1", Subsystem::Relay),
            ("[http] 静态服务", Subsystem::Http),
            ("[upd] 检查失败", Subsystem::Upd),
            ("[hotkey-test] 跳过", Subsystem::Hotkey),
            ("[winfs] 网页请求 on=true", Subsystem::Win),
            ("[selftest] tauri ipc ok", Subsystem::Web),
            ("[menu] 顶层=…", Subsystem::Ui),
            ("没有 tag 的一行", Subsystem::Sys),
        ] {
            let r = legacy(line);
            assert_eq!(r.subsystem, want, "{line}");
            assert_eq!(r.level, Level::Info);
            assert_eq!(r.legacy_line.as_deref(), Some(line), "镜像原文必须一字不改");
        }
    }

    /// 未知 tag 落 sys，但原文留在 `fields.unknown_tag`（不丢信息、不新造枚举）。
    #[test]
    fn unknown_tag_keeps_original_text() {
        let r = legacy("[whatever] 一句没人认识的 tag");
        assert_eq!(r.subsystem, Subsystem::Sys);
        let f = r.fields.expect("应带 fields");
        assert_eq!(f.get("unknown_tag").and_then(|v| v.as_str()), Some("whatever"));
    }

    /// 一条 ERROR 的 JSON 形状必须满足 schema 的三条硬约束：
    /// 9 个必填字段在、带码必带 event_id、event 过点分正则。
    #[test]
    fn error_record_carries_code_and_six_hex_event_id() {
        let mut r = error("NEMO-MPV-101", "mpv.loadfile.timeout", "15 秒没有首帧")
            .op(Some("op_4c19a2"))
            .field("load_seq", 7);
        r.fill_common();
        let v = serde_json::to_value(&r).unwrap();
        for k in [
            "schema_version", "ts", "level", "subsystem", "event", "msg", "session_id",
            "app_version", "platform",
        ] {
            assert!(v.get(k).is_some(), "缺必填字段 {k}");
        }
        assert_eq!(v["level"], "ERROR");
        assert_eq!(v["code"], "NEMO-MPV-101");
        let eid = v["event_id"].as_str().expect("ERROR 必须带 event_id");
        assert_eq!(eid.len(), 6, "event_id 必须 6 位 hex：{eid}");
        assert!(eid.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()), "{eid}");
        assert_eq!(v["op_id"], "op_4c19a2");
        // ts 形如 2026-12-24T14:32:01.123+08:00（或 Z 结尾）
        let ts = v["ts"].as_str().unwrap();
        assert!(ts.len() >= 20 && ts.contains('T') && ts.contains(':'), "{ts}");
        // legacy_line 不进 JSONL
        assert!(v.get("legacy_line").is_none(), "legacy_line 必须 #[serde(skip)]");
    }

    /// 6 位 event_id：1 万次无重复（低 24 位走遍全空间）。
    #[test]
    fn event_ids_do_not_repeat_within_a_session() {
        let mut seen = std::collections::HashSet::new();
        for _ in 0..10_000 {
            let id = next_event_id();
            assert_eq!(id.len(), 6, "{id}");
            assert!(seen.insert(id.clone()), "event_id 重复：{id}");
        }
        assert!(new_op_id().starts_with("op_"));
        assert_eq!(new_op_id().len(), 9);
    }

    /// P1 #4：`event_id` 格式必须是 `^[0-9a-f]{6}$`（小写 hex），1 万次不重复。
    #[test]
    fn event_id_format_is_six_lowercase_hex() {
        let mut seen = std::collections::HashSet::new();
        for _ in 0..10_000 {
            let id = next_event_id();
            assert_eq!(id.len(), 6, "{id}");
            assert!(
                id.chars().all(|c| matches!(c, '0'..='9' | 'a'..='f')),
                "event_id 必须是小写 hex：{id}"
            );
            assert!(seen.insert(id.clone()), "event_id 重复：{id}");
        }
    }

    /// 时间格式：UTC 路径也要过 schema 的 `^\d{4}-…\.\d{3}(Z|[+-]\d{2}:\d{2})$`。
    #[test]
    fn ts_format_matches_schema_pattern() {
        let ts = fmt_ts(1_798_353_121_123);
        assert_eq!(ts.len() >= 20, true);
        let (date, rest) = ts.split_once('T').expect("必须有 T");
        assert_eq!(date.len(), 10);
        assert!(rest.contains('.'), "{rest}");
        let tail = &ts[ts.len() - 6..];
        assert!(ts.ends_with('Z') || tail.starts_with('+') || tail.starts_with('-'), "{ts}");
        // 年月日时分秒都得是数字
        for c in date.chars().filter(|c| *c != '-') {
            assert!(c.is_ascii_digit(), "{ts}");
        }
    }

    /// 采到记录全链路（emit → capture）：这是 T4–T14 所有单测断言的地基。
    #[test]
    fn emit_is_captured_by_test_fixture() {
        let _g = tests::capture_guard();
        let _ = tests::capture();
        error("NEMO-SYS-001", "sys.unclassified", "测试记录").emit();
        let recs = tests::capture();
        assert!(recs.iter().any(|r| r.code.as_deref() == Some("NEMO-SYS-001")));
        assert!(recs.iter().any(|r| r.event_id.as_ref().map(|e| e.len() == 6).unwrap_or(false)));
    }

    /// 环缓冲：32 条封顶，最新的在里面。
    #[test]
    fn ring_keeps_last_32() {
        ensure_ring();
        for i in 0..40 {
            emit(info("test.ring", format!("第 {i} 条")));
        }
        let snap = snapshot_ring_try();
        assert!(snap.len() <= RING_CAP);
        if let Some(last) = snap.last() {
            assert!(last.msg.contains('3'), "最新一条应当在环里：{}", last.msg);
        }
    }

    /// T10（A-04）：`emit()` 必须是「便宜的」——
    ///   · 被级别过滤掉的那条只做一次原子读 + 比较（**几十纳秒**量级）；
    ///   · 真入队的那条走 fill_common + ring_push（**均耗微秒级**，预算 ≤12µs）。
    ///
    /// debug 构建不开优化，阈值按 `cfg!(debug_assertions)` 放宽（否则这条测试在
    /// `cargo test`（debug）下必然假红）。数取 4000 次求均值：够稳，又不拖慢测试。
    #[test]
    fn emit_latency() {
        let _g = tests::capture_guard();
        tests::capture_off(); // 采集夹具会 clone 每条记录，测延迟时必须关掉（免得测的是它）
        let n = 4000usize;
        // ① 被过滤（DEBUG < 默认 INFO）：只该有一次比较
        let t0 = std::time::Instant::now();
        for _ in 0..n {
            LogRecord::new(Level::Debug, Subsystem::Sys, "test.latency.filtered", "x").emit();
        }
        let filtered_ns = t0.elapsed().as_nanos() as f64 / n as f64;
        // ② 真入队：fill_common（时间/session/版本/平台）+ ring_push
        let t1 = std::time::Instant::now();
        for _ in 0..n {
            LogRecord::new(Level::Info, Subsystem::Sys, "test.latency.queued", "q").emit();
        }
        let queued_ns = t1.elapsed().as_nanos() as f64 / n as f64;
        // 入队那条若要落盘还会被写线程 batch，但这里量的是调用方同步付出的那一半
        let (cap_filtered, cap_queued) = if cfg!(debug_assertions) {
            (3000.0, 40_000.0)
        } else {
            (800.0, 12_000.0)
        };
        assert!(
            filtered_ns < cap_filtered,
            "被过滤的 emit 太贵：{filtered_ns:.0}ns/次（预算 <{cap_filtered:.0}ns）"
        );
        assert!(
            queued_ns < cap_queued,
            "入队的 emit 太贵：{queued_ns:.0}ns/次（预算 <{cap_queued:.0}ns，即 ≤12µs 那条 A10 预算）"
        );
    }
}
