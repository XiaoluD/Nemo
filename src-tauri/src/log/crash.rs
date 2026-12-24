//! 崩溃现场（panic hook）+ 上次会话检测。
//!
//! **为什么 `panic = "abort"` 下还能有现场**：`std::panic::set_hook` 依然会被调用
//! （Rust 先跑 hook，再 abort 进程）；不会跑的只是 unwind 的栈展开与析构。今天没现场，
//! 是因为从来没装过 hook。
//!
//! hook 里的硬约束（违反任一条就会「崩溃时再崩一次」或死锁）：
//!
//! | 禁止 | 原因 | 这里的做法 |
//! |------|------|-----------|
//! | 首次初始化 `Lazy` | panic 可能就发生在初始化途中 → 重入死锁（A-10） | ring 用 `OnceLock::get()`（**不 init**），`warm()` 提前建好 |
//! | 拿锁 | 写线程可能正死在锁里 | ring 只 `try_lock`，拿不到就写最小版（file:line + msg） |
//! | 走 channel | 队列满/写线程死了 → 现场丢 | 直接 `create_new` + `write_all` + `sync_all` |
//! | 依赖析构 | abort 不跑析构 | 全程只用局部值 |

use super::{
    ensure_ring, ensure_tz, next_event_id, now_ms, snapshot_ring_try, Level, LogRecord, Mini,
    Subsystem,
};
use serde_json::{json, Value};
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

/// 崩溃文件上限（超出截断并写 `…(truncated)`）。
const CRASH_MAX: usize = 16 * 1024;

/// 干净退出标记：置位后写线程不再 touch `session.json`（免得把 `clean_exit:true` 盖回 false）。
static CLEAN_EXIT: AtomicBool = AtomicBool::new(false);

/// `main()` 早期调一次：**把 hook 里会用到的一次性初始化提前做完**。
///
/// P0 这里只有时区探测 + ring；P1 加脱敏规则表后，还要在这里先跑一次
/// `redact::scrub("")`（把 `Lazy` 正则表预热，hook 里就不许再首次初始化）。
pub fn warm() {
    ensure_tz();
    ensure_ring();
    // A-01：hook 里**不拿锁**。这里把根目录发布成只读快照（`data_root_for_hook()` 只 `load`），
    // 所以 hook 不再走 `data_root()` 的 `Mutex`。
    super::prime_hook_root();
    super::redact::warm();
}

/// 装上 panic hook。`warm()` 之后调。
pub fn install() {
    std::panic::set_hook(Box::new(|info| {
        // 1) 消息 → 栈上 512B（不分配；截断在多字节字符边界上，保证是合法 UTF-8）
        let mut buf = [0u8; 512];
        let msg = panic_message(info.payload(), &mut buf);
        let loc = match info.location() {
            Some(l) => format!("{}:{}:{}", l.file(), l.line(), l.column()),
            None => "?".to_string(),
        };
        // 2) backtrace 会分配（catch_unwind 兜一层：它自己在极端情况 panic 会递归进 hook）
        let bt = std::panic::catch_unwind(|| {
            std::backtrace::Backtrace::force_capture().to_string()
        })
        .unwrap_or_default();
        // 3) ring 只 try_lock（拿不到 → 空，退化成最小版）
        let ring = snapshot_ring_try();
        let body = render_crash(&loc, msg, &bt, &ring);

        let logs = super::data_root_for_hook().join("logs"); // A-01：hook 内不拿锁
        let crash_dir = logs.join("crash");
        let _ = std::fs::create_dir_all(&crash_dir);
        let stamp = compact_stamp(now_ms() as u64);
        let name = format!("panic-{stamp}-{}.txt", std::process::id());
        let path = crash_dir.join(&name);
        let _ = write_sync(&path, body.as_bytes());

        // 4) 下次启动要读的那条（event_id 与这里一致，A6 的判据）
        let eid = next_event_id();
        let rec = json!({
            "code": "NEMO-SYS-002",
            "event_id": eid,
            "at": now_ms() as u64,
            "ack": false,
            "crash_file": format!("logs/crash/{name}"),
            "loc": loc,
            "msg": msg,
        });
        let _ = write_atomic(&logs.join("last-crash.json"), rec.to_string().as_bytes());
        // 兜底：开发态（stderr 有人看时）至少也有一行
        eprintln!("[crash] NEMO-SYS-002 {loc} {msg}");
    }));
}

/// 从 `PanicInfo::payload()` 取消息并截到栈上缓冲里（零分配）。
fn panic_message<'a>(payload: &'a (dyn std::any::Any + Send), buf: &'a mut [u8; 512]) -> &'a str {
    let raw: &str = if let Some(s) = payload.downcast_ref::<&str>() {
        s
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.as_str()
    } else {
        ""
    };
    let mut n = raw.len().min(buf.len());
    while n > 0 && !raw.is_char_boundary(n) {
        n -= 1;
    }
    buf[..n].copy_from_slice(&raw.as_bytes()[..n]);
    std::str::from_utf8(&buf[..n]).unwrap_or("?")
}

/// 崩溃文件正文（纯格式化，不碰 IO）。
fn render_crash(loc: &str, msg: &str, bt: &str, ring: &[Mini]) -> String {
    let mut s = String::with_capacity(2048);
    s.push_str("nemo 崩溃现场 · NEMO-SYS-002\n");
    s.push_str(&format!("时间: {}\n", super::fmt_ts(now_ms() as u64)));
    // Rust 标准 panic 首行同形：`panicked at <file>:<line>:<col>:` 换行 消息。
    // adoption-checklist A5 的判据就是 grep `panicked at` + `file:line` + `ring=` 三样；
    // 原先只有 `位置:` / `消息:` 两行，`panicked at` 这一串在崩溃文件里根本不存在。
    s.push_str(&format!("panicked at {loc}:\n{msg}\n"));
    s.push_str(&format!(
        "线程: {}\n",
        std::thread::current().name().unwrap_or("unnamed")
    ));
    s.push_str(&format!("ring={}\n", ring.len()));
    if !ring.is_empty() {
        s.push_str("--- 最近日志 ---\n");
        for r in ring {
            s.push_str(&format!(
                "[{}] {} {}{} {}\n",
                r.ts_ms,
                r.level,
                r.subsystem,
                r.code.as_deref().map(|c| format!(" {c}")).unwrap_or_default(),
                r.msg
            ));
        }
    }
    if !bt.is_empty() {
        s.push_str("--- backtrace ---\n");
        s.push_str(bt);
        if !bt.ends_with('\n') {
            s.push('\n');
        }
    }
    // 写盘前脱敏（设计 §8）：Lazy 表若还没预热（warm 之前就崩）就不调 —— A-10。
    let s = if super::redact::ready() {
        super::redact::scrub(&s)
    } else {
        s
    };
    truncate_crash(s)
}

fn truncate_crash(s: String) -> String {
    if s.len() <= CRASH_MAX {
        return s;
    }
    let mut cut = CRASH_MAX - 32;
    while cut > 0 && !s.is_char_boundary(cut) {
        cut -= 1;
    }
    let mut out = s[..cut].to_string();
    out.push_str("\n…(truncated)\n");
    out
}

/// `20261224-143201`（本地时间压缩戳）。
fn compact_stamp(ms: u64) -> String {
    let ts = super::fmt_ts(ms);
    // "2026-12-24T14:32:01.123+08:00" → 取到秒，去掉分隔符
    let head: String = ts.chars().take(19).collect();
    head.chars()
        .filter(|c| c.is_ascii_digit())
        .collect::<String>()
        .pipe_into_dash()
}

trait PipeDash {
    fn pipe_into_dash(self) -> String;
}
impl PipeDash for String {
    /// `20261224143201` → `20261224-143201`
    fn pipe_into_dash(self) -> String {
        if self.len() == 14 {
            format!("{}-{}", &self[..8], &self[8..])
        } else {
            self
        }
    }
}

// ---------------- 同步写 / 原子写 ----------------

/// 崩溃路径的同步写：`create_new` + `write_all` + `sync_all`。
///
/// `sync_all()` 必须在 abort 之前完成 —— 否则内核还没刷盘进程就没了，现场直接丢。
pub fn write_sync(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    Ok(())
}

/// 原子写（临时文件 + rename）：`last-crash.json` / `session.json` 不能写一半。
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

// ---------------- 会话心跳（上次是不是正常退出）----------------

fn session_path(logs: &Path) -> std::path::PathBuf {
    logs.join("session.json")
}

fn read_session(logs: &Path) -> Option<Value> {
    let text = std::fs::read_to_string(session_path(logs)).ok()?;
    serde_json::from_str::<Value>(&text).ok()
}

fn write_session(logs: &Path, sid: &str, started_at: u64, clean: bool) {
    let _ = std::fs::create_dir_all(logs);
    let v = json!({
        "sid": sid,
        "started_at": started_at,
        "updated_at": now_ms() as u64,
        "clean_exit": clean,
        "app_version": env!("CARGO_PKG_VERSION"),
    });
    if let Ok(s) = serde_json::to_string(&v) {
        let _ = write_atomic(&session_path(logs), s.as_bytes());
    }
}

/// 写线程每 30s 调一次：只更新 `updated_at`（心跳）。
pub fn touch_session(root: &Path) {
    if CLEAN_EXIT.load(Ordering::Relaxed) {
        return; // 已经标了干净退出，别再覆盖回去
    }
    let logs = root.join("logs");
    let (sid, started) = match read_session(&logs) {
        Some(v) => (
            v.get("sid").and_then(|x| x.as_str()).unwrap_or("").to_string(),
            v.get("started_at").and_then(|x| x.as_u64()).unwrap_or(0),
        ),
        None => return, // 还没写过（check_last_session 会写）
    };
    if sid.is_empty() {
        return;
    }
    write_session(&logs, &sid, started, false);
}

/// 正常退出时调：把 `clean_exit` 置 true（`RunEvent::ExitRequested` / `Exit`）。
pub fn mark_clean_exit() {
    CLEAN_EXIT.store(true, Ordering::Relaxed);
    let logs = super::data_root().join("logs");
    let (sid, started) = match read_session(&logs) {
        Some(v) => (
            v.get("sid").and_then(|x| x.as_str()).unwrap_or("").to_string(),
            v.get("started_at").and_then(|x| x.as_u64()).unwrap_or(0),
        ),
        None => (super::session_id(), now_ms() as u64),
    };
    write_session(&logs, &sid, started, true);
}

// ---------------- 下次启动能报（NEMO-SYS-002 / 003）----------------

/// 上次崩溃的记录（`last-crash.json` 里 `ack:false` 的那条）。
struct PrevCrash {
    event_id: String,
    crash_file: String,
    loc: String,
    msg: String,
}

/// 启动时调一次（`log::init()` 之后）。
///
/// 返回 `(crash_prev, unclean_prev)`，并把结果写成那条可 grep 的启动行：
/// `[boot] 上次异常退出 crash.prev=0 unclean.prev=0`。
pub fn check_last_session() -> (bool, bool) {
    let logs = super::data_root().join("logs");
    let _ = std::fs::create_dir_all(&logs);

    // ① 上次 panic？（读 last-crash.json）
    let mut prev: Option<PrevCrash> = None;
    let crash_path = logs.join("last-crash.json");
    if let Ok(text) = std::fs::read_to_string(&crash_path) {
        if let Ok(v) = serde_json::from_str::<Value>(&text) {
            let ack = v.get("ack").and_then(|x| x.as_bool()).unwrap_or(false);
            if !ack {
                prev = Some(PrevCrash {
                    event_id: v.get("event_id").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                    crash_file: v.get("crash_file").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                    loc: v.get("loc").and_then(|x| x.as_str()).unwrap_or("?").to_string(),
                    msg: v.get("msg").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                });
                // 确认掉（文件留着当证据，只是下次不再重复报）
                if let Ok(mut v2) = serde_json::from_str::<Value>(&text) {
                    v2["ack"] = json!(true);
                    if let Ok(s) = serde_json::to_string(&v2) {
                        let _ = write_atomic(&crash_path, s.as_bytes());
                    }
                }
            }
        }
    }
    let crash_prev = prev.is_some();

    // ② 上次是不是没干净退出（强杀 / 断电）？有 crash 记录时以 crash 为准。
    let mut unclean_prev = false;
    if !crash_prev {
        if let Some(v) = read_session(&logs) {
            let clean = v.get("clean_exit").and_then(|x| x.as_bool()).unwrap_or(true);
            unclean_prev = !clean;
        }
    }

    // ③ 本轮 session.json（clean_exit=false；心跳由写线程每 30s 刷新）
    let started = now_ms() as u64;
    write_session(&logs, &super::session_id(), started, false);

    // ④ 可 grep 的启动行（**文本与验收脚本逐字对齐**，别改）
    let line = format!(
        "[boot] 上次异常退出 crash.prev={} unclean.prev={}",
        if crash_prev { 1 } else { 0 },
        if unclean_prev { 1 } else { 0 }
    );
    LogRecord::new(Level::Info, Subsystem::Sys, "boot.session.check", &line)
        .legacy_line(line.clone())
        .emit();

    // ⑤ 归码上报：ERROR NEMO-SYS-002（event_id 与崩溃文件同值）/ WARN NEMO-SYS-003
    if let Some(p) = prev {
        let mut r = LogRecord::new(
            Level::Error,
            Subsystem::Sys,
            "boot.prev_crash",
            "上次运行异常退出（panic），已生成崩溃记录",
        );
        r.code = Some("NEMO-SYS-002".to_string());
        r.event_id = Some(p.event_id);
        r.stack = Some(format!("panicked at {}: {}", p.loc, p.msg));
        r = r
            .field("crash_file", p.crash_file)
            .field("ack", false)
            .field("crash_prev", 1);
        r.emit();
    } else if unclean_prev {
        LogRecord::new(
            Level::Warn,
            Subsystem::Sys,
            "boot.prev_unclean",
            "上次没有正常退出（可能被强制结束或断电）",
        )
        .code("NEMO-SYS-003")
        .emit();
    }

    (crash_prev, unclean_prev)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 崩溃正文必须带上三样可定位的东西（release `strip=true` 下这是唯一现场）。
    #[test]
    fn crash_body_has_location_message_and_ring() {
        let ring: Vec<Mini> = (0..32)
            .map(|i| Mini {
                ts_ms: 1_798_353_121_123 + i,
                level: "INFO",
                subsystem: "mpv",
                code: None,
                msg: format!("第 {i} 条"),
            })
            .collect();
        let body = render_crash("src-tauri/src/mpv/mod.rs:481:9", "called `Option::unwrap()` on a `None` value", "  0: 0x1004a2f1c", &ring);
        assert!(body.contains("src-tauri/src/mpv/mod.rs:481:9"), "缺 file:line");
        assert!(body.contains("Option::unwrap"), "缺 panic 消息");
        assert!(body.contains("ring=32"), "缺 ring 条数");
        assert!(body.contains("最近日志"));
        assert!(body.len() <= CRASH_MAX + 32);
    }

    /// 超过 16KB 要截断并留标记（崩溃文件不能无限大）。
    #[test]
    fn crash_body_is_truncated_at_16k() {
        let big = "x".repeat(40 * 1024);
        let body = render_crash("a.rs:1:1", "boom", &big, &[]);
        assert!(body.len() <= CRASH_MAX + 32, "len={}", body.len());
        assert!(body.contains("…(truncated)"));
    }

    /// 时间戳压缩：`20261224-143201`（文件名用）。
    #[test]
    fn compact_stamp_shape() {
        let s = compact_stamp(1_798_353_121_123);
        assert_eq!(s.len(), 15, "{s}");
        assert_eq!(&s[8..9], "-");
        assert!(s.chars().filter(|c| *c != '-').all(|c| c.is_ascii_digit()), "{s}");
    }

    /// 原子写 + 同步写：正常路径不报错，且 create_new 不会覆盖既有崩溃文件。
    #[test]
    fn write_sync_never_overwrites() {
        let dir = std::env::temp_dir().join(format!("nemo-crash-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("panic-1.txt");
        write_sync(&p, b"first").unwrap();
        assert!(write_sync(&p, b"second").is_err(), "create_new 必须拒绝覆盖");
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "first");
        let a = dir.join("last-crash.json");
        write_atomic(&a, br#"{"ack":false}"#).unwrap();
        assert_eq!(std::fs::read_to_string(&a).unwrap(), r#"{"ack":false}"#);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 崩溃正文的**首行形状**：Rust 标准 `panicked at <file>:<line>:<col>:` + 消息 + `ring=`。
    /// A5 的判据 grep 的就是这三串（以前只有 `位置:`/`消息:`，`panicked at` 不存在）。
    #[test]
    fn crash_body_uses_the_standard_panicked_at_line() {
        let body = render_crash("src-tauri/src/mpv/mod.rs:481:9", "boom", "", &[]);
        assert!(body.contains("panicked at src-tauri/src/mpv/mod.rs:481:9:"), "{body}");
        assert!(body.contains("\nboom\n"), "消息必须紧跟在 panicked at 行后：{body}");
        assert!(body.contains("ring=0"), "{body}");
    }

    /// T9（A-03）：`warm()` **之前**就 panic 也不能挂，而且 hook 内不许首次初始化 `Lazy`
    /// （`redact::ready()` 必须还是 false）；真 panic 写出的崩溃文件与 `last-crash.json`
    /// 还要满足 A5（`panicked at` / `file:line` / `ring=` / `ack:false` / 6 位 `event_id`）。
    ///
    /// 用**子进程**：`cargo test` 的进程里别的测试可能已经把 `redact` 预热过，
    /// 「未预热」这条路径只在全新进程里验得出来（顺带也验了「hook 不挂」）。
    #[test]
    fn panic_before_warm() {
        if std::env::var("NEMO_PBW_CHILD").is_ok() {
            return; // 子进程里由 panic_before_warm_child 自己干活
        }
        let exe = std::env::current_exe().expect("current_exe");
        let out = std::process::Command::new(exe)
            .args(["--exact", "log::crash::tests::panic_before_warm_child", "--nocapture"])
            .env("NEMO_PBW_CHILD", "1")
            .output()
            .expect("拉起子进程测试");
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "子进程失败：\n{stdout}\n{stderr}");
        assert!(
            stdout.contains("1 passed") || stderr.contains("1 passed"),
            "子进程没跑到那条子测：\n{stdout}\n{stderr}"
        );
    }

    /// `panic_before_warm` 的子进程体（也单独算一条 `#[test]`：自己一个进程里从零开始）。
    #[test]
    fn panic_before_warm_child() {
        if std::env::var("NEMO_PBW_CHILD").is_err() {
            return; // 父进程里那次是空转
        }
        assert!(!crate::log::redact::ready(), "新进程一开始 redact 表必须还没预热");
        let root = std::env::temp_dir().join(format!("nemo-pbw-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root); // log:ok 测试临时目录清理
        crate::log::set_data_root(root.clone()); // hook 的只读快照跟着换（不 warm）
        install();
        let caught = std::panic::catch_unwind(|| panic!("pbw-探针：warm 之前就炸"));
        assert!(caught.is_err(), "panic 必须被 catch_unwind 接住（说明 hook 没把线程搞挂）");
        assert!(
            !crate::log::redact::ready(),
            "hook 里不许首次初始化 redact 的 Lazy 表（A-10）"
        );
        let dir = root.join("logs").join("crash");
        let file = std::fs::read_dir(&dir)
            .expect("panic 之后必须有 logs/crash")
            .flatten()
            .map(|e| e.path())
            .find(|p| {
                p.file_name()
                    .map(|n| n.to_string_lossy().starts_with("panic-"))
                    .unwrap_or(false)
            })
            .expect("必须有 panic-*.txt");
        let body = std::fs::read_to_string(&file).expect("崩溃文件可读");
        assert!(body.contains("panicked at "), "缺 panicked at：{body}");
        assert!(body.contains(".rs:"), "缺 file:line：{body}");
        assert!(body.contains("ring="), "缺 ring 条数：{body}");
        assert!(body.contains("pbw-探针"), "缺 panic 消息：{body}");
        let lc = root.join("logs").join("last-crash.json");
        let text = std::fs::read_to_string(&lc).expect("必须有 last-crash.json");
        let v: Value = serde_json::from_str(&text).expect("last-crash.json 必须合法");
        assert_eq!(v["ack"], json!(false));
        assert_eq!(v["code"], json!("NEMO-SYS-002"));
        let eid = v["event_id"].as_str().unwrap_or("");
        assert_eq!(eid.len(), 6, "event_id 必须 6 位 hex：{eid}");
        assert!(eid.chars().all(|c| c.is_ascii_hexdigit()), "{eid}");
        let _ = std::fs::remove_dir_all(&root); // log:ok 测试临时目录清理
    }
}
