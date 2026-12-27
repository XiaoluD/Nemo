//! 落盘目的地：结构化主日志 `logs/nemo.jsonl` + `logs/errors.jsonl`，以及
//! 兼容镜像 `tick.log`。
//!
//! **权威约定（写死，别改）**：`logs/nemo.jsonl` 是主日志（权威件），`tick.log` 是
//! 兼容镜像、允许缺行。写序固定「先 jsonl，后 tick」。`dropped` 的记法：
//!
//! | 情形 | `dropped` | 记什么 |
//! |------|----------:|--------|
//! | jsonl 写失败（tick 成功） | **+1**（丢的是权威件） | `last_write_err = "jsonl: <io err>"` |
//! | 队列满 `try_send` 失败 | **+1** | 每 1000 条 stderr 一行 |
//! | 仅 tick 写失败（jsonl 成功） | **不加**（权威件在） | `last_write_err = "tick: <io err>"` |
//! | `FileSink::open` 失败期间 | 每批 **+len** | 退避重试：200ms → 1s → 5s（3 次后 60s），不退出 |
//!
//! 为什么单写者：`append_line` 由渲染线程、网页桥线程、录制线程、HTTP 线程、事件线程
//! 同时调；每条 open+append+close，Windows 上并发 rename 轮转还会撞文件锁。一个写线程
//! 收干净这三件事（并发 / 轮转 / 批量 flush）。

use super::{Level, LogRecord};
use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

// ---------------- 结构化主日志 ----------------

/// 主日志单文件上限与保留份数（配额算式见设计 §10：6MB × 4 份 = 24MB）。
pub const MAIN_MAX_BYTES: u64 = 6 * 1024 * 1024;
pub const MAIN_KEEP: usize = 3;
/// ERROR 另存一份：单文件 1MB，保留 2 份（1MB × 3 份 = 3MB）。
pub const ERR_MAX_BYTES: u64 = 1024 * 1024;
pub const ERR_KEEP: usize = 2;

pub trait LogSink: Send {
    fn write_batch(&mut self, recs: &[LogRecord]) -> io::Result<()>;
}

pub struct FileSink {
    dir: PathBuf,
    main: File,
    main_bytes: u64,
    err: File,
    err_bytes: u64,
    /// 本轮写里轮转失败的第一次原因（A-02）：由写线程 `take_warn()` 取走后落 WARN。
    warn: Option<String>,
}

impl FileSink {
    /// 打开（必要时创建）`logs/` 下的两个文件。失败时把原因交给调用方 ——
    /// 写线程据此进退避重试，**不退出**（写不了日志不能让用户看不了电视）。
    pub fn open(dir: &Path) -> io::Result<FileSink> {
        std::fs::create_dir_all(dir)?;
        let main_path = dir.join("nemo.jsonl");
        let err_path = dir.join("errors.jsonl");
        let main = OpenOptions::new().create(true).append(true).open(&main_path)?;
        let err = OpenOptions::new().create(true).append(true).open(&err_path)?;
        let main_bytes = main.metadata().map(|m| m.len()).unwrap_or(0);
        let err_bytes = err.metadata().map(|m| m.len()).unwrap_or(0);
        Ok(FileSink {
            dir: dir.to_path_buf(),
            main,
            main_bytes,
            err,
            err_bytes,
            warn: None,
        })
    }

    /// 取走「轮转失败」的原因（A-02）。写线程取到就即时落一条 WARN `NEMO-SYS-011`。
    pub fn take_warn(&mut self) -> Option<String> {
        self.warn.take()
    }

    fn remember(&mut self, w: Option<String>) {
        if self.warn.is_none() {
            self.warn = w;
        }
    }

    /// 把一批记录序列化后一次写完（一行一条 JSONL）。写失败即返回 Err ——
    /// 由写线程记账（`dropped += len`），此处**不再递归写日志**。
    pub fn write_batch(&mut self, recs: &[LogRecord]) -> io::Result<()> {
        // 序列化先做完：某条序列化失败不该把整批都卡住，逐条降级成一条占位记录。
        let mut main_buf = String::with_capacity(recs.len() * 320);
        let mut err_buf = String::new();
        for r in recs {
            let line = match serde_json::to_string(r) {
                Ok(s) => s,
                Err(e) => format!(
                    "{{\"schema_version\":1,\"level\":\"WARN\",\"event\":\"log.serialize.failed\",\"msg\":\"日志记录序列化失败\",\"fields\":{{\"err\":{:?}}}}}",
                    e.to_string()
                ),
            };
            main_buf.push_str(&line);
            main_buf.push('\n');
            if r.level == Level::Error {
                err_buf.push_str(&line);
                err_buf.push('\n');
            }
        }
        let bytes = main_buf.len() as u64;
        if self.main_bytes + bytes > MAIN_MAX_BYTES {
            let w = self.roll_main();
            self.remember(w);
        }
        self.main.write_all(main_buf.as_bytes())?;
        self.main_bytes += bytes;
        if !err_buf.is_empty() {
            let eb = err_buf.len() as u64;
            if self.err_bytes + eb > ERR_MAX_BYTES {
                let w = self.roll_err();
                self.remember(w);
            }
            self.err.write_all(err_buf.as_bytes())?;
            self.err_bytes += eb;
        }
        Ok(())
    }

    /// ERROR 立即刷盘（`sync_data`）：崩溃现场不能还留在 page cache 里。
    pub fn sync(&mut self) {
        let _ = self.main.sync_data();
        let _ = self.err.sync_data();
    }

    fn roll_main(&mut self) -> Option<String> {
        let p = self.dir.join("nemo.jsonl");
        let w = rotate_by_bytes(&p, "nemo", "jsonl", MAIN_KEEP);
        // 轮转（或失败）之后重新打开：拿不到新句柄就继续用旧句柄写（不丢数据）
        if let Ok(f) = OpenOptions::new().create(true).append(true).open(&p) {
            self.main = f;
            self.main_bytes = self.main.metadata().map(|m| m.len()).unwrap_or(0);
        }
        w
    }

    fn roll_err(&mut self) -> Option<String> {
        let p = self.dir.join("errors.jsonl");
        let w = rotate_by_bytes(&p, "errors", "jsonl", ERR_KEEP);
        if let Ok(f) = OpenOptions::new().create(true).append(true).open(&p) {
            self.err = f;
            self.err_bytes = self.err.metadata().map(|m| m.len()).unwrap_or(0);
        }
        w
    }
}

/// 按字节轮转：`<base>.jsonl` → `<base>.1.jsonl` …（最老一档丢弃）。
///
/// 返回 `Some(原因)` = 有一步没成（Windows 上别的进程持着文件）：**调用方继续写旧文件**，
/// 并把原因交给写线程即时落一条 WARN `NEMO-SYS-011`（A-02：以前这里全是裸 `let _ =`，
/// 轮转失败一点声音都没有）。`NotFound` 不算失败 —— 历史档本来就可能还没生成。
fn rotate_by_bytes(path: &Path, base: &str, ext: &str, keep: usize) -> Option<String> {
    let dir = match path.parent() {
        Some(d) => d,
        None => return Some(format!("轮转路径没有父目录：{}", path.display())),
    };
    let mut first_err: Option<String> = None;
    let note = |e: io::Error, from: &Path, to: &Path, first: &mut Option<String>| {
        if e.kind() == io::ErrorKind::NotFound {
            return;
        }
        first.get_or_insert_with(|| {
            format!("轮转 {} → {} 失败：{e}", from.display(), to.display())
        });
    };
    for i in (1..keep).rev() {
        let from = dir.join(format!("{base}.{i}.{ext}"));
        let to = dir.join(format!("{base}.{}.{ext}", i + 1));
        if let Err(e) = std::fs::rename(&from, &to) {
            note(e, &from, &to, &mut first_err);
        }
    }
    let oldest = dir.join(format!("{base}.{}.{ext}", keep + 1));
    if let Err(e) = std::fs::remove_file(&oldest) {
        note(e, &oldest, &oldest, &mut first_err);
    }
    let to = dir.join(format!("{base}.1.{ext}"));
    if let Err(e) = std::fs::rename(path, &to) {
        note(e, path, &to, &mut first_err);
    }
    first_err
}

// ---------------- 兼容镜像 tick.log ----------------

/// `tick.log` 的单文件上限（沿用现状：4MB × 3 个文件 = 12MB）。
pub const LOG_MAX_BYTES: u64 = 4 * 1024 * 1024;
/// 保留几份历史（`.log.1` / `.log.2`）。
pub const LOG_KEEP: usize = 2;
/// 每 N 次写入才 stat 一次（拖窗口时 rect 同步每秒十几次，每次 metadata 是白花的）。
pub const LOG_CHECK_EVERY: u32 = 200;

/// 把旧格式行原样写进 `tick.log`。**行文本一个字不改**：`[{epoch_ms}] {msg}`。
pub struct TickSink {
    root: PathBuf,
    writes: u32,
}

impl TickSink {
    pub fn new(root: &Path) -> TickSink {
        TickSink { root: root.to_path_buf(), writes: 0 }
    }

    pub fn path(&self) -> PathBuf {
        self.root.join("tick.log")
    }

    /// 写一批已格式化好的行（每行不含末尾换行）。
    ///
    /// 返回 `Ok(Some(warn))` 表示「轮转没成功，但已续写到旧文件」（调用方记 WARN，
    /// 不丢行 —— NAME@§0 的「Windows 文件锁」那条）。
    pub fn write_lines(&mut self, lines: &[String]) -> io::Result<Option<String>> {
        if lines.is_empty() {
            return Ok(None);
        }
        let p = self.path();
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let mut warn = None;
        // 轮转检查按次节流：第 1 次写必查（进程刚起来时可能已经是超限的旧文件）。
        let n = self.writes;
        self.writes = self.writes.wrapping_add(1);
        if n == 0 || n % LOG_CHECK_EVERY == 0 {
            if let Some(w) = rotate_if_needed(&p) {
                warn = Some(w);
            }
        }
        let mut f = OpenOptions::new().create(true).append(true).open(&p)?;
        let mut buf = String::with_capacity(lines.iter().map(|l| l.len() + 2).sum());
        for l in lines {
            buf.push_str(l);
            buf.push('\n');
        }
        f.write_all(buf.as_bytes())?;
        Ok(warn)
    }
}

/// 超限就把 `tick.log` 滚成 `tick.log.1`（旧的依次后移，最老的丢弃）。
/// 返回 Some(原因) = rename 失败（Windows 上别的进程持着文件），**继续写旧文件**。
fn rotate_if_needed(p: &Path) -> Option<String> {
    let Ok(meta) = std::fs::metadata(p) else { return None };
    if meta.len() < LOG_MAX_BYTES {
        return None;
    }
    let mut first_err: Option<String> = None;
    // 从最老的一档开始往后挪，避免覆盖
    for i in (1..LOG_KEEP).rev() {
        let from = p.with_extension(format!("log.{i}"));
        let to = p.with_extension(format!("log.{}", i + 1));
        if let Err(e) = std::fs::rename(&from, &to) {
            first_err.get_or_insert_with(|| format!("轮转 {} 失败：{e}", from.display()));
        }
    }
    if let Err(e) = std::fs::rename(p, p.with_extension("log.1")) {
        first_err.get_or_insert_with(|| format!("轮转 {} 失败：{e}", p.display()));
    }
    first_err
}

// ---------------- 写线程自恢复（A-09）----------------

/// `FileSink::open` 失败的退避节奏：200ms → 1s → 5s（连续 3 次失败后每 60s 试一次）。
pub const BACKOFF_MS: [u64; 4] = [200, 1000, 5000, 60_000];

pub struct Backoff {
    fails: u32,
    next_at: Option<Instant>,
}

impl Backoff {
    pub fn new() -> Backoff {
        Backoff { fails: 0, next_at: None }
    }

    pub fn due(&self) -> bool {
        match self.next_at {
            None => true,
            Some(t) => Instant::now() >= t,
        }
    }

    /// 记一次失败，返回本次使用的退避时长。
    pub fn on_fail(&mut self) -> Duration {
        let idx = (self.fails as usize).min(BACKOFF_MS.len() - 1);
        let d = Duration::from_millis(BACKOFF_MS[idx]);
        self.fails = self.fails.saturating_add(1);
        self.next_at = Some(Instant::now() + d);
        d
    }

    pub fn reset(&mut self) {
        self.fails = 0;
        self.next_at = None;
    }

    pub fn fails(&self) -> u32 {
        self.fails
    }
}

impl Default for Backoff {
    fn default() -> Self {
        Backoff::new()
    }
}

pub enum OpenOutcome {
    /// 拿到了 —— 可以写
    Ready(FileSink),
    /// 还在退避窗口里，本轮不试
    Waiting,
    /// 试了但失败（原因要写进 `last_write_err`）
    Failed(io::Error),
}

/// 带退避的打开：只在到点时才真的去 open（`open` 每批都试会刷爆系统调用）。
pub fn open_or_defer(dir: &Path, b: &mut Backoff) -> OpenOutcome {
    if !b.due() {
        return OpenOutcome::Waiting;
    }
    match FileSink::open(dir) {
        Ok(f) => {
            b.reset();
            OpenOutcome::Ready(f)
        }
        Err(e) => {
            b.on_fail();
            OpenOutcome::Failed(e)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "nemo-log-test-{tag}-{}-{}",
            std::process::id(),
            crate::log::now_ms() as u64
        ));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// 退避节奏：200ms → 1s → 5s → 60s → 60s（封顶，不自毁）。
    #[test]
    fn backoff_grows_then_caps() {
        let mut b = Backoff::new();
        assert!(b.due());
        assert_eq!(b.on_fail(), Duration::from_millis(200));
        assert_eq!(b.on_fail(), Duration::from_millis(1000));
        assert_eq!(b.on_fail(), Duration::from_millis(5000));
        assert_eq!(b.on_fail(), Duration::from_millis(60_000));
        assert_eq!(b.on_fail(), Duration::from_millis(60_000), "封顶 60s，不再涨");
        assert!(!b.due(), "刚失败过 → 还在退避窗口里");
        b.reset();
        assert!(b.due());
    }

    /// 目录不可写 → 不是 panic、不是退出，而是 Failed（调用方记 last_write_err + dropped）。
    #[test]
    fn open_failure_is_reported_not_fatal() {
        // 用一个「父路径是文件」的目录：任何平台都建不出来
        let base = tmp_dir("openfail");
        let blocker = base.join("notadir");
        std::fs::write(&blocker, b"x").unwrap();
        let mut b = Backoff::new();
        match open_or_defer(&blocker.join("logs"), &mut b) {
            OpenOutcome::Failed(_) => {}
            _ => panic!("父路径是文件时必须报 Failed"),
        }
        assert_eq!(b.fails(), 1);
        // 退避窗口内不再试
        assert!(matches!(open_or_defer(&blocker.join("logs"), &mut b), OpenOutcome::Waiting));
        let _ = std::fs::remove_dir_all(&base);
    }

    /// 写进去的每一行都必须能被 json 解析（JSONL 的基本契约）。
    #[test]
    fn file_sink_writes_one_json_object_per_line() {
        let dir = tmp_dir("jsonl");
        let mut sink = FileSink::open(&dir).unwrap();
        let recs = vec![
            crate::log::info("test.one", "第一条"),
            crate::log::error("NEMO-SYS-001", "test.two", "第二条失败"),
        ];
        sink.write_batch(&recs).unwrap();
        let text = std::fs::read_to_string(dir.join("nemo.jsonl")).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 2);
        for l in &lines {
            let v: serde_json::Value = serde_json::from_str(l).expect("每行必须是合法 JSON");
            assert_eq!(v["schema_version"], 1);
        }
        // ERROR 另存一份进 errors.jsonl
        let err = std::fs::read_to_string(dir.join("errors.jsonl")).unwrap();
        assert_eq!(err.lines().count(), 1);
        assert!(err.contains("NEMO-SYS-001"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// tick.log 的行文本必须是 `[{epoch_ms}] {原 msg}` —— 一个字都不许变。
    #[test]
    fn tick_line_keeps_legacy_text_verbatim() {
        let root = tmp_dir("tick");
        let mut tick = TickSink::new(&root);
        let w = tick.write_lines(&["[123] [mpv] loadfile http://x".to_string()]).unwrap();
        assert!(w.is_none());
        let text = std::fs::read_to_string(root.join("tick.log")).unwrap();
        assert_eq!(text, "[123] [mpv] loadfile http://x\n");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// 轮转的健康路径必须**不报原因**（历史档不存在 = NotFound，不算失败），
    /// 而文件要真的滚过去（A-02 把裸 `let _ =` 改成返回原因后，别把正常轮转也报成失败）。
    #[test]
    fn rotate_by_bytes_is_silent_on_the_happy_path() {
        let dir = tmp_dir("rotate");
        let cur = dir.join("nemo.jsonl");
        std::fs::write(&cur, b"line\n").unwrap();
        assert!(rotate_by_bytes(&cur, "nemo", "jsonl", 3).is_none(), "没有历史档不是失败");
        assert!(dir.join("nemo.1.jsonl").exists(), "当前文件必须滚成 .1");
        std::fs::write(&cur, b"line2\n").unwrap();
        assert!(rotate_by_bytes(&cur, "nemo", "jsonl", 3).is_none(), "还缺 .2/.3 也不算失败");
        assert!(dir.join("nemo.2.jsonl").exists(), ".1 必须后移成 .2");
        let _ = std::fs::remove_dir_all(&dir); // log:ok 测试临时目录清理
    }
}
