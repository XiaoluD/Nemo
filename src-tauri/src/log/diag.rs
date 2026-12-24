//! 诊断包导出（设计 §9）：把「能定位问题、又不泄露隐私」的那一小包东西打成 zip。
//!
//! 三条写死的约定：
//!
//! 1. **手写 store 模式 ZIP**（不引 crate）：`store` 不压缩，跨平台，零外部命令。
//!    仓库里没有 zip 依赖，GUI 的 PATH 只有 `/usr/bin:/bin`，起外部 `zip` 命令不可靠。
//! 2. **二次脱敏**（设计 §8 原则②）：写盘已经脱过一遍，打包前再 `redact::scrub` 扫一遍，
//!    命中就遮并把新增的 `<redacted:…>` 计数记进 `diag.export.done`（`redact_hits`）。
//! 3. **总上限 8 MB**：单文件各自封顶（见 `CAP_*`），全包仍超就按「从低优先级尾部丢」，
//!    并把 `truncated:true` 写进 `meta.json`。
//!
//! 包里**每一个文件都必须是可以贴到公开 issue 的**（设计 §9）：`config-summary.json`
//! 只给键名 / 类型 / 长度，绝不出现明文值。

use serde_json::{json, Map, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Instant;
use tauri::{AppHandle, Manager};

use super::{redact, Level};

/// 全包硬上限（设计 §9）。
pub const DIAG_MAX_BYTES: usize = 8 * 1024 * 1024;

const CAP_NEMO: usize = 2 * 1024 * 1024;
const CAP_ERR: usize = 512 * 1024;
const CAP_CRASH_FILE: usize = 16 * 1024;
const CAP_CRASH_COUNT: usize = 3;
const CAP_LAST_CRASH: usize = 1024;
const CAP_META: usize = 4096;
const CAP_CFG: usize = 8192;
const CAP_TIMELINE: usize = 64 * 1024;
const CAP_MPV: usize = 4096;
const CAP_README: usize = 2048;
/// 面包屑最多收多少条（JS 侧环形 30 条，留足余量给将来）。
const CRUMB_MAX: usize = 200;

/// 进程启动时刻（`log::init()` 调 `mark_start()` 记下）；`meta.json` 的 `uptime_sec` 用它。
static START: OnceLock<Instant> = OnceLock::new();

pub fn mark_start() {
    START.get_or_init(Instant::now);
}

fn uptime_sec() -> u64 {
    START.get().map(|t| t.elapsed().as_secs()).unwrap_or(0)
}

/// 导出诊断包。`code` 只是给文件名用的报障码（缺省 / 非法 → `NEMO-SYS-001`）。
#[allow(dead_code)] // 不带面包屑的简版入口：bridge 走带 crumbs 的 export_with，这个留给只有 code 的调用方
pub fn export(app: &AppHandle, code: Option<&str>) -> Result<PathBuf, String> {
    export_with(app, code, &[])
}

/// 带 JS 面包屑的版本（`diag-export` 的 `crumbs` 可选字段；老调用只传 code 也能用）。
pub fn export_with(app: &AppHandle, code: Option<&str>, crumbs: &[Value]) -> Result<PathBuf, String> {
    let code = normalize_code(code);
    let now = super::now_ms() as u64;
    let root = super::data_root();

    // 1) 收集 + 单文件封顶 + 二次脱敏
    let extras = Extras {
        app_version: crate::bridge::app_version(app),
        screen: screen_text(app),
        level: super::current_level(),
        diag: read_diag_flag(&root),
    };
    let mpv_info = mpv_snapshot(app);
    let mut built = collect(&root, crumbs, &mpv_info);
    // 2) 全包 8 MB 硬上限（从低优先级尾部裁；meta.json 永远保留）
    while total_bytes(&built.files) > DIAG_MAX_BYTES && built.files.len() > 1 {
        if built.files.pop().is_some() {
            built.truncated = true;
        }
    }
    // 3) meta.json 最后拼（要带 truncated），放最前面
    let meta = build_meta(&root, &extras, &code, built.truncated, now);
    let (meta_bytes, meta_hits) = scrub_text_bounded(&meta, CAP_META);
    built.hits += meta_hits;
    built.files.insert(0, ("meta.json".to_string(), meta_bytes));
    while total_bytes(&built.files) > DIAG_MAX_BYTES && built.files.len() > 1 {
        built.files.pop();
    }

    // 4) 写临时文件 → 原子 rename
    let out_dir = out_dir(app);
    fs::create_dir_all(&out_dir).map_err(|e| format!("NEMO-SYS-012 建诊断包目录失败：{e}"))?;
    let name = format!("nemo-diag-{}-{}.zip", ts_compact(now), code);
    let final_path = out_dir.join(&name);
    let tmp = out_dir.join(format!(".{name}.{}.tmp", std::process::id()));
    let bytes = build_zip(&built.files, now);
    if let Err(e) = fs::write(&tmp, &bytes) {
        let _ = fs::remove_file(&tmp); // log:ok 清理失败残留的临时包，原始错误已带码返回
        return Err(format!("NEMO-SYS-012 写诊断包失败：{e}"));
    }
    if let Err(e) = fs::rename(&tmp, &final_path) {
        let _ = fs::remove_file(&tmp); // log:ok 清理失败残留的临时包，原始错误已带码返回
        return Err(format!("NEMO-SYS-012 保存诊断包失败：{e}"));
    }

    let n_files = built.files.len();
    super::info("diag.export.done", format!("诊断包已导出：{name}"))
        .field("bytes", bytes.len() as u64)
        .field("files", n_files as u64)
        .field("redact_hits", built.hits as u64)
        .field("truncated", built.truncated)
        .emit();
    Ok(final_path)
}

// ==================== 收集 ====================

struct Extras {
    app_version: String,
    screen: String,
    level: Level,
    diag: bool,
}

struct Built {
    /// 按优先级从高到低：meta 之外，`logs/nemo.jsonl` 最前，`README.txt` 最后。
    files: Vec<(String, Vec<u8>)>,
    hits: usize,
    truncated: bool,
}

/// 纯函数：给定 data_root 收齐全部内容（单测直接喂临时目录，不碰 Tauri）。
fn collect(root: &Path, crumbs: &[Value], mpv_info: &Value) -> Built {
    let logs = root.join("logs");
    let mut out = Built { files: Vec::new(), hits: 0, truncated: false };

    // logs/nemo.jsonl：近两份（旧的在前）尾部截断到 2 MB
    let nemo = tail_concat(&[logs.join("nemo.1.jsonl"), logs.join("nemo.jsonl")], CAP_NEMO);
    if nemo.1 {
        out.truncated = true;
    }
    push_text(&mut out, "logs/nemo.jsonl", nemo.0);

    // logs/errors.jsonl：同样近两份，512 KB
    let errs = tail_concat(&[logs.join("errors.1.jsonl"), logs.join("errors.jsonl")], CAP_ERR);
    if errs.1 {
        out.truncated = true;
    }
    push_text(&mut out, "logs/errors.jsonl", errs.0);

    // config-summary.json（只给键名/类型/长度；8 KB 封顶）
    push_text_capped(&mut out, "config-summary.json", config_summary(&root.join("native-prefs.json")), CAP_CFG);

    // timeline.jsonl：Rust LogRing（最近 32）+ JS 面包屑（最近 200）；64 KB 封顶
    push_text_capped(&mut out, "timeline.jsonl", timeline(crumbs), CAP_TIMELINE);

    // mpv.json（内核状态；无内核时给 ready:false）；4 KB 封顶
    push_text_capped(&mut out, "mpv.json", mpv_summary(mpv_info), CAP_MPV);

    // README.txt；2 KB 封顶
    push_text_capped(&mut out, "README.txt", README.to_string(), CAP_README);

    // logs/crash/*.txt（最近 3 个，每个尾部 16 KB）
    let mut crash: Vec<(std::time::SystemTime, PathBuf)> = Vec::new();
    if let Ok(rd) = fs::read_dir(logs.join("crash")) {
        for ent in rd.flatten() {
            let p = ent.path();
            if p.extension().and_then(|e| e.to_str()) != Some("txt") {
                continue;
            }
            let mt = ent.metadata().and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH);
            crash.push((mt, p));
        }
    }
    crash.sort_by(|a, b| b.0.cmp(&a.0));
    for (_, p) in crash.into_iter().take(CAP_CRASH_COUNT) {
        let (bytes, did_trim) = tail_file(&p, CAP_CRASH_FILE);
        if did_trim {
            out.truncated = true;
        }
        if bytes.is_empty() {
            continue;
        }
        let name = p.file_name().and_then(|x| x.to_str()).unwrap_or("crash.txt");
        push_text(&mut out, &format!("logs/crash/{name}"), String::from_utf8_lossy(&bytes).into_owned());
    }

    // logs/last-crash.json（1 KB）
    let (lc, lc_trim) = tail_file(&logs.join("last-crash.json"), CAP_LAST_CRASH);
    if lc_trim {
        out.truncated = true;
    }
    if !lc.is_empty() {
        push_text(&mut out, "logs/last-crash.json", String::from_utf8_lossy(&lc).into_owned());
    }
    out
}

/// 把一段文本做「二次脱敏 + 字节封顶」后放进包，累计命中数。
fn push_text(out: &mut Built, name: &str, text: String) {
    push_text_capped(out, name, text, 16 * 1024 * 1024);
}

/// 同 `push_text`，但按该文件的专属上限封顶（`CAP_CFG` / `CAP_TIMELINE` / `CAP_MPV` / `CAP_README`）。
/// 碰到上限就把全局 `truncated` 打上 —— 包里少了内容必须自述，不能悄悄少。
fn push_text_capped(out: &mut Built, name: &str, text: String, cap: usize) {
    let over = text.len() > cap;
    let (bytes, hits) = scrub_text_bounded(&text, cap);
    out.hits += hits;
    if over || bytes.len() >= cap {
        out.truncated = true;
    }
    out.files.push((name.to_string(), bytes));
}

/// 脱敏一段文本（二次扫描），返回 `(字节, 新增占位符数)`。
///
/// 命中数 = 脱敏后 `<redacted:` 个数 − 脱敏前个数（只有**新遮出来的**才算这一遍的命中）。
fn scrub_text_bounded(text: &str, cap: usize) -> (Vec<u8>, usize) {
    let before = text.matches("<redacted:").count();
    let scrubbed = redact::scrub(text);
    let after = scrubbed.matches("<redacted:").count();
    let hits = after.saturating_sub(before);
    let mut bytes = scrubbed.into_bytes();
    if bytes.len() > cap {
        // 保留尾部（越新越有用），切点对齐到换行
        let start = bytes.len() - cap;
        let cut = match bytes[start..].iter().position(|b| *b == b'\n') {
            Some(p) => start + p + 1,
            None => start,
        };
        bytes = bytes[cut..].to_vec();
    }
    (bytes, hits)
}

/// 读文件尾部（不超 `cap` 字节，起点对齐到行首，避免半行/半个 UTF-8 字符）。
/// 返回 `(内容, 是否被截断)`；文件不存在返回空。
fn tail_file(p: &Path, cap: usize) -> (Vec<u8>, bool) {
    let Ok(data) = fs::read(p) else {
        return (Vec::new(), false);
    };
    if data.len() <= cap {
        return (data, false);
    }
    let start = data.len() - cap;
    let cut = match data[start..].iter().position(|b| *b == b'\n') {
        Some(i) => start + i + 1,
        None => start,
    };
    (data[cut..].to_vec(), true)
}

/// 多个文件按「旧 → 新」拼起来再取尾部 `cap` 字节（合并后的最新内容在最后）。
fn tail_concat(paths: &[PathBuf], cap: usize) -> (String, bool) {
    let mut all: Vec<u8> = Vec::new();
    for p in paths {
        if let Ok(d) = fs::read(p) {
            all.extend_from_slice(&d);
        }
    }
    if all.is_empty() {
        return (String::new(), false);
    }
    let trimmed = all.len() > cap;
    let mut slice: &[u8] = &all;
    if trimmed {
        let start = all.len() - cap;
        let cut = match all[start..].iter().position(|b| *b == b'\n') {
            Some(i) => start + i + 1,
            None => start,
        };
        slice = &all[cut..];
    }
    (String::from_utf8_lossy(slice).into_owned(), trimmed)
}

fn total_bytes(files: &[(String, Vec<u8>)]) -> usize {
    files.iter().map(|(_, b)| b.len()).sum()
}

// ==================== 各文件内容 ====================

fn config_summary(prefs_path: &Path) -> String {
    let map = fs::read_to_string(prefs_path)
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default();
    let mut keys = Map::new();
    for (k, v) in map.iter() {
        let desc = match v {
            Value::Null => "null".to_string(),
            Value::Bool(b) => format!("set bool {b}"),
            Value::Number(_) => "set number".to_string(),
            Value::String(s) => format!("set str len={}", s.chars().count()),
            Value::Array(a) => format!("set array len={}", a.len()),
            Value::Object(o) => format!("set obj keys={}", o.len()),
        };
        keys.insert(k.clone(), Value::String(desc));
    }
    let v = json!({
        "note": "只含键名 / 类型 / 长度，不含明文值（设计 §9）",
        "key_count": keys.len(),
        "keys": keys,
    });
    serde_json::to_string_pretty(&v).unwrap_or_else(|_| "{}".to_string())
}

fn timeline(crumbs: &[Value]) -> String {
    let mut lines: Vec<String> = Vec::new();
    for m in super::snapshot_ring_try() {
        let v = json!({
            "src": "rust",
            "ts_ms": m.ts_ms,
            "ts": super::fmt_ts(m.ts_ms),
            "level": m.level,
            "subsystem": m.subsystem,
            "code": m.code,
            "msg": m.msg,
        });
        lines.push(v.to_string());
    }
    let start = crumbs.len().saturating_sub(CRUMB_MAX);
    for c in &crumbs[start..] {
        let mut obj = match c {
            Value::Object(m) => m.clone(),
            other => {
                let mut m = Map::new();
                m.insert("v".to_string(), other.clone());
                m
            }
        };
        obj.entry("src".to_string()).or_insert_with(|| json!("js"));
        lines.push(Value::Object(obj).to_string());
    }
    let mut s = lines.join("\n");
    if !s.is_empty() {
        s.push('\n');
    }
    s
}

/// `mpv.json`：libmpv / 解码 / 渲染状态。
fn mpv_summary(v: &Value) -> String {
    let mut m = match v {
        Value::Object(m) => m.clone(),
        _ => Map::new(),
    };
    m.entry("ready".to_string()).or_insert_with(|| json!(false));
    m.entry("note".to_string())
        .or_insert_with(|| json!("播放内核未初始化或不可用"));
    serde_json::to_string_pretty(&Value::Object(m)).unwrap_or_else(|_| "{}".to_string())
}

/// 读 `AppState.player` 的当前状态（`try_lock`：拿不到就如实说 busy，不阻塞主线程）。
fn mpv_snapshot(app: &AppHandle) -> Value {
    let Some(st) = app.try_state::<crate::bridge::AppState>() else {
        return json!({ "available": crate::mpv::available(), "ready": false });
    };
    let Ok(g) = st.player.try_lock() else {
        return json!({ "available": true, "ready": false, "note": "player lock busy" });
    };
    match g.as_ref() {
        Some(p) => p.diag_snapshot(),
        None => json!({ "available": crate::mpv::available(), "ready": false }),
    }
}

fn build_meta(root: &Path, ex: &Extras, code: &str, truncated: bool, now_ms: u64) -> String {
    let (dropped, last_err) = super::stats();
    let v = json!({
        "schema": 1,
        "app_version": ex.app_version,
        "build": if cfg!(debug_assertions) { "debug" } else { "release" },
        "platform": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "webview": "unknown",
        "session_id": super::session_id(),
        "uptime_sec": uptime_sec(),
        "lang": lang(),
        "screen": ex.screen,
        "exported_at": super::fmt_ts(now_ms),
        "exported_for_code": code,
        "log": {
            "level": ex.level.as_str(),
            // A-08：读 `init()` 落下的配置快照（`NEMO_LEGACY_TICK_LOG=0` 时必须如实为 false，
            // 不能硬编码 true —— 诊断包里这一格是给排查用的，写死等于骗人）。
            "legacy_tick": super::legacy_tick_enabled(),
            "jsonl": true,
            "diag": ex.diag,
        },
        "log_dropped": dropped,
        "log_last_error": last_err,
        "log_bytes": log_bytes(root),
        "truncated": truncated,
    });
    serde_json::to_string_pretty(&v).unwrap_or_else(|_| "{}".to_string())
}

fn lang() -> String {
    for k in ["LC_ALL", "LC_MESSAGES", "LANG", "LANGUAGE"] {
        if let Ok(v) = std::env::var(k) {
            let v = v.trim();
            if !v.is_empty() {
                return v.chars().take(32).collect();
            }
        }
    }
    "unknown".to_string()
}

/// 日志总量（`logs/` 递归 + `tick.log*`，设计 §10 的两个地方一起量）。
fn log_bytes(root: &Path) -> u64 {
    fn walk(dir: &Path, total: &mut u64) {
        let Ok(rd) = fs::read_dir(dir) else { return };
        for ent in rd.flatten() {
            let p = ent.path();
            if p.is_dir() {
                walk(&p, total);
            } else if let Ok(m) = ent.metadata() {
                *total += m.len();
            }
        }
    }
    let mut total = 0u64;
    walk(&root.join("logs"), &mut total);
    for name in ["tick.log", "tick.log.1", "tick.log.2"] {
        if let Ok(m) = fs::metadata(root.join(name)) {
            if m.is_file() {
                total += m.len();
            }
        }
    }
    total
}

fn read_diag_flag(root: &Path) -> bool {
    super::config::read_diag_pref(root)
}

fn screen_text(app: &AppHandle) -> String {
    let Some(win) = app.get_webview_window("main") else {
        return "unknown".to_string();
    };
    match win.current_monitor() {
        Ok(Some(m)) => format!("{}x{}", m.size().width, m.size().height),
        _ => match win.inner_size() {
            Ok(s) => format!("{}x{}", s.width, s.height),
            Err(_) => "unknown".to_string(),
        },
    }
}

// ==================== 路径 / 文件名 ====================

fn normalize_code(code: Option<&str>) -> String {
    let raw = code.unwrap_or("").trim();
    let cleaned: String = raw
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .take(24)
        .collect();
    if cleaned.is_empty() {
        "NEMO-SYS-001".to_string()
    } else {
        cleaned.to_ascii_uppercase()
    }
}

/// `20261224-143201`（本机时区，取自 `log::fmt_ts`）。
fn ts_compact(ms: u64) -> String {
    let s = super::fmt_ts(ms);
    let d: String = s.chars().take(19).filter(|c| c.is_ascii_digit()).collect();
    if d.len() >= 14 {
        format!("{}-{}", &d[..8], &d[8..14])
    } else {
        "00000000-000000".to_string()
    }
}

/// 落盘目录：`$HOME/Downloads` 存在就落那里（用户找得到），否则退回 data_root。
fn out_dir(app: &AppHandle) -> PathBuf {
    if let Some(d) = downloads_dir() {
        return d;
    }
    crate::paths::data_root(app)
}

fn downloads_dir() -> Option<PathBuf> {
    let home = if cfg!(windows) {
        std::env::var_os("USERPROFILE")
    } else {
        std::env::var_os("HOME")
    }
    .map(PathBuf::from)?;
    let d = home.join("Downloads");
    d.is_dir().then_some(d)
}

// ==================== 手写 store ZIP ====================

const CRC_TABLE: [u32; 256] = {
    let mut t = [0u32; 256];
    let mut i = 0usize;
    while i < 256 {
        let mut c = i as u32;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            k += 1;
        }
        t[i] = c;
        i += 1;
    }
    t
};

fn crc32(data: &[u8]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for &b in data {
        c = CRC_TABLE[((c ^ b as u32) & 0xFF) as usize] ^ (c >> 8);
    }
    !c
}

fn put16(v: &mut Vec<u8>, x: u16) {
    v.extend_from_slice(&x.to_le_bytes());
}

fn put32(v: &mut Vec<u8>, x: u32) {
    v.extend_from_slice(&x.to_le_bytes());
}

/// UTC + 本地偏移都忽略，直接用本地墙钟做 DOS 时间戳（zip 只看个大概）。
fn dos_datetime(ms: u64) -> (u16, u16) {
    let s = super::fmt_ts(ms);
    let d: Vec<u32> = s
        .chars()
        .take(19)
        .filter(|c| c.is_ascii_digit())
        .collect::<String>()
        .chars()
        .map(|c| c.to_digit(10).unwrap_or(0))
        .collect();
    if d.len() < 14 {
        return (0, 0x21);
    }
    let num = |a: usize, b: usize| -> u32 { d[a..b].iter().fold(0, |acc, x| acc * 10 + x) };
    let (y, mo, da, h, mi, se) = (
        num(0, 4),
        num(4, 6),
        num(6, 8),
        num(8, 10),
        num(10, 12),
        num(12, 14),
    );
    let date = (((y.saturating_sub(1980)) << 9) | (mo << 5) | da) as u16;
    let time = ((h << 11) | (mi << 5) | (se / 2)) as u16;
    (time, date)
}

/// 手写 store ZIP（local header + central directory + EOCD），不压缩、不引 crate。
fn build_zip(files: &[(String, Vec<u8>)], now_ms: u64) -> Vec<u8> {
    let (dtime, ddate) = dos_datetime(now_ms);
    let mut out: Vec<u8> = Vec::with_capacity(1024 + total_bytes(files));
    let mut central: Vec<(u32, u32, String)> = Vec::new(); // (offset, crc, name)

    for (name, data) in files {
        let offset = out.len() as u32;
        let crc = crc32(data);
        let name_bytes = name.as_bytes();
        // ---- local file header ----
        put32(&mut out, 0x0403_4b50);
        put16(&mut out, 20); // version needed
        put16(&mut out, 0x0800); // flags: UTF-8 文件名
        put16(&mut out, 0); // method: store
        put16(&mut out, dtime);
        put16(&mut out, ddate);
        put32(&mut out, crc);
        put32(&mut out, data.len() as u32);
        put32(&mut out, data.len() as u32);
        put16(&mut out, name_bytes.len() as u16);
        put16(&mut out, 0); // extra len
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(data);
        central.push((offset, crc, name.clone()));
    }

    // ---- central directory ----
    let cd_offset = out.len() as u32;
    for (i, (name, data)) in files.iter().enumerate() {
        let (offset, crc, _) = &central[i];
        let name_bytes = name.as_bytes();
        put32(&mut out, 0x0201_4b50);
        put16(&mut out, 0x031E); // version made by (unix, 3.0)
        put16(&mut out, 20);
        put16(&mut out, 0x0800);
        put16(&mut out, 0);
        put16(&mut out, dtime);
        put16(&mut out, ddate);
        put32(&mut out, *crc);
        put32(&mut out, data.len() as u32);
        put32(&mut out, data.len() as u32);
        put16(&mut out, name_bytes.len() as u16);
        put16(&mut out, 0); // extra
        put16(&mut out, 0); // comment
        put16(&mut out, 0); // disk start
        put16(&mut out, 0); // internal attrs
        put32(&mut out, 0o100644 << 16); // external attrs: 普通文件 rw-r--r--
        put32(&mut out, *offset);
        out.extend_from_slice(name_bytes);
    }
    let cd_size = out.len() as u32 - cd_offset;
    let n = files.len() as u16;

    // ---- EOCD ----
    put32(&mut out, 0x0605_4b50);
    put16(&mut out, 0);
    put16(&mut out, 0);
    put16(&mut out, n);
    put16(&mut out, n);
    put32(&mut out, cd_size);
    put32(&mut out, cd_offset);
    put16(&mut out, 0); // comment len
    out
}

const README: &str = "小丑鱼诊断包 · 这就是里面有什么\n\
\n\
这份 zip 里有什么：\n\
  meta.json            版本 / 平台 / 会话 / 日志配置与自监控计数（log_dropped、log_last_error）\n\
  config-summary.json  设置项的名称、类型与长度（不含值）\n\
  logs/nemo.jsonl      主日志（结构化，近两份，最多 2 MB）\n\
  logs/errors.jsonl    只含 ERROR / WARN（最多 512 KB）\n\
  logs/crash/*.txt     panic / 信号现场（最近 3 个）\n\
  logs/last-crash.json 上次崩溃记录\n\
  timeline.jsonl       最近的操作时间线（网页面包屑 + 原生环形缓冲）\n\
  mpv.json             播放内核版本 / 解码与渲染状态（不含画面内容）\n\
  README.txt           本文件\n\
\n\
不含什么：\n\
  视频与音频内容、字幕与节目文本、AI 对话原文、密码 / 令牌 / API Key 明文、\n\
  个人域名与 IP（均已脱敏为 <redacted:…> 占位）、任何自动上传。\n\
\n\
怎么用：\n\
  把整个 zip 拖进 GitHub issue（或发给对接人）。本地这份可随时在设置里用「清空日志」删除。\n";

// ==================== 单测 ====================

#[cfg(test)]
mod tests {
    use super::*;

    fn tmpdir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "nemo-diag-test-{}-{}-{:?}",
            std::process::id(),
            tag,
            std::thread::current().id()
        ));
        let _ = fs::remove_dir_all(&d); // log:ok 测试临时目录清理
        fs::create_dir_all(&d).unwrap();
        d
    }

    /// 极简 zip 读取器：只认 store 模式（我们自己的产物）。返回 (name, data) 列表并校验 CRC。
    fn unzip_store(zip: &[u8]) -> Vec<(String, Vec<u8>)> {
        // 从尾部找 EOCD
        let mut eocd = None;
        for i in (0..zip.len().saturating_sub(21)).rev() {
            if &zip[i..i + 4] == b"PK\x05\x06" {
                eocd = Some(i);
                break;
            }
        }
        let eocd = eocd.expect("EOCD not found");
        let rd16 = |p: usize| u16::from_le_bytes([zip[p], zip[p + 1]]);
        let rd32 = |p: usize| u32::from_le_bytes([zip[p], zip[p + 1], zip[p + 2], zip[p + 3]]);
        let n = rd16(eocd + 10) as usize;
        let cd_off = rd32(eocd + 16) as usize;
        let mut out = Vec::new();
        let mut p = cd_off;
        for _ in 0..n {
            assert_eq!(&zip[p..p + 4], b"PK\x01\x02");
            let crc = rd32(p + 16);
            let csize = rd32(p + 20) as usize;
            let usize_ = rd32(p + 24) as usize;
            let nlen = rd16(p + 28) as usize;
            let xlen = rd16(p + 30) as usize;
            let clen = rd16(p + 32) as usize;
            let lho = rd32(p + 42) as usize;
            let name = String::from_utf8(zip[p + 46..p + 46 + nlen].to_vec()).unwrap();
            p += 46 + nlen + xlen + clen;
            // local header
            assert_eq!(&zip[lho..lho + 4], b"PK\x03\x04");
            let lnlen = rd16(lho + 26) as usize;
            let lxlen = rd16(lho + 28) as usize;
            let data = zip[lho + 30 + lnlen + lxlen..lho + 30 + lnlen + lxlen + csize].to_vec();
            assert_eq!(csize, usize_, "{name}: 压缩前后大小应相等（store）");
            assert_eq!(crc32(&data), crc, "{name}: crc 应一致");
            out.push((name, data));
        }
        out
    }

    fn extras() -> Extras {
        Extras { app_version: "9.9.9-test".into(), screen: "1920x1080".into(), level: Level::Info, diag: false }
    }

    #[test]
    fn zip_roundtrip_and_crc() {
        let files = vec![
            ("meta.json".to_string(), b"{\"a\":1}".to_vec()),
            ("logs/nemo.jsonl".to_string(), b"{\"msg\":\"hi\"}\n".to_vec()),
        ];
        let z = build_zip(&files, 1_700_000_000_000);
        assert_eq!(&z[..4], b"PK\x03\x04");
        let got = unzip_store(&z);
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].0, "meta.json");
        assert_eq!(got[1].0, "logs/nemo.jsonl");
        assert_eq!(got[1].1, b"{\"msg\":\"hi\"}\n");
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);

        // 真 unzip 也得认这个手写包：`unzip_store` 是自写自读，只能证明「自己跟自己一致」。
        // 冒烟脚本第 ③ 条断言就是用 `unzip -l` 从进程外核包结构的，这里先把同一件事钉住。
        // 系统没有 unzip 就跳过外部校验（不让缺外部命令把单测弄红）。
        let d = tmpdir("zip-unzip");
        let zp = d.join("t.zip");
        fs::write(&zp, &z).unwrap();
        match std::process::Command::new("unzip").arg("-l").arg(&zp).output() {
            Ok(out) => {
                let text = String::from_utf8_lossy(&out.stdout).into_owned();
                assert!(out.status.success(), "unzip -l 失败：{}", String::from_utf8_lossy(&out.stderr));
                assert!(text.contains("meta.json"), "unzip -l 没列出 meta.json：{text}");
                assert!(text.contains("logs/nemo.jsonl"), "unzip -l 没列出 logs/nemo.jsonl：{text}");
            }
            Err(_) => { /* 没装 unzip：跳过外部校验 */ }
        }
        let _ = fs::remove_dir_all(&d); // log:ok 测试临时目录清理
    }

    #[test]
    fn collect_builds_all_files_and_redacts_second_pass() {
        let root = tmpdir("collect");
        let logs = root.join("logs");
        fs::create_dir_all(logs.join("crash")).unwrap();
        // 写盘时已经脱敏的日志 + 一条「旧版本漏网的」个人 IP 与裸口令（二次扫描要遮掉）
        fs::write(
            logs.join("nemo.jsonl"),
            "{\"msg\":\"ok\"}\n{\"msg\":\"host 203.0.113.9 password=hunter2-synthetic\"}\n",
        )
        .unwrap();
        fs::write(logs.join("errors.jsonl"), "{\"level\":\"ERROR\"}\n").unwrap();
        fs::write(logs.join("crash").join("crash-1.txt"), "panic here\n").unwrap();
        fs::write(logs.join("last-crash.json"), "{\"at\":1}").unwrap();
        fs::write(root.join("native-prefs.json"), "{\"diagMode\":true,\"recDir\":\"/Users/alice-synthetic/Movies\"}").unwrap();

        let built = collect(&root, &[json!({"t":1,"k":"switch","v":"cctv1"})], &Value::Null);
        let names: Vec<&str> = built.files.iter().map(|(n, _)| n.as_str()).collect();
        assert!(names.contains(&"logs/nemo.jsonl"));
        assert!(names.contains(&"logs/errors.jsonl"));
        assert!(names.contains(&"config-summary.json"));
        assert!(names.contains(&"timeline.jsonl"));
        assert!(names.contains(&"mpv.json"));
        assert!(names.contains(&"README.txt"));
        assert!(names.contains(&"logs/crash/crash-1.txt"));
        assert!(names.contains(&"logs/last-crash.json"));
        assert!(built.hits >= 2, "二次扫描应命中 IP 与裸口令，实际 {}", built.hits);

        let all: String = built
            .files
            .iter()
            .map(|(_, b)| String::from_utf8_lossy(b).into_owned())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(!all.contains("203.0.113.9"), "个人 IP 不应出现在包里");
        assert!(!all.contains("hunter2-synthetic"), "口令字面量不应出现在包里");
        assert!(!all.contains("/Users/alice-synthetic"), "用户目录不应出现在包里");

        // config-summary 只给长度，不给值
        let cfg = built
            .files
            .iter()
            .find(|(n, _)| n == "config-summary.json")
            .map(|(_, b)| String::from_utf8_lossy(b).into_owned())
            .unwrap();
        assert!(cfg.contains("recDir"));
        assert!(cfg.contains("set str len="));
        assert!(cfg.contains("set bool true"));
        assert!(!cfg.contains("Movies"), "配置值不许进包");

        let tl = built
            .files
            .iter()
            .find(|(n, _)| n == "timeline.jsonl")
            .map(|(_, b)| String::from_utf8_lossy(b).into_owned())
            .unwrap();
        assert!(tl.contains("\"src\":\"js\""));
        assert!(tl.contains("cctv1"));

        let _ = fs::remove_dir_all(&root); // log:ok 测试临时目录清理
    }

    #[test]
    fn tail_concat_keeps_newest_lines_and_flags_truncation() {
        let d = tmpdir("tail");
        let old = d.join("nemo.1.jsonl");
        let new = d.join("nemo.jsonl");
        let mut big = String::new();
        for i in 0..500 {
            big.push_str(&format!("{{\"i\":{i},\"pad\":\"{}\"}}\n", "x".repeat(40)));
        }
        fs::write(&old, "{\"old\":1}\n").unwrap();
        fs::write(&new, &big).unwrap();
        let (s, trimmed) = tail_concat(&[old, new], 1024);
        assert!(trimmed);
        let last = s.lines().last().unwrap();
        assert!(last.contains("\"i\":499"), "尾部应保留最新一条：{last}");
        assert!(s.starts_with('{'), "应从整行开始（不留半行）");
        assert!(s.len() <= 1024);
        let _ = fs::remove_dir_all(&d); // log:ok 测试临时目录清理
    }

    #[test]
    fn meta_has_required_self_monitor_fields() {
        let root = tmpdir("meta");
        let m = build_meta(&root, &extras(), "NEMO-MPV-101", true, 1_700_000_000_000);
        let v: Value = serde_json::from_str(&m).unwrap();
        assert!(v.get("log_dropped").is_some(), "meta 必带 log_dropped");
        assert!(v.get("log_last_error").is_some(), "meta 必带 log_last_error");
        assert_eq!(v["truncated"], json!(true));
        assert_eq!(v["app_version"], json!("9.9.9-test"));
        assert_eq!(v["log"]["level"], json!("INFO"));
        // A-08：legacy_tick 读配置快照，不是硬编码 true
        assert_eq!(v["log"]["legacy_tick"], json!(crate::log::legacy_tick_enabled()));
        assert!(v["exported_at"].as_str().unwrap().contains('T'));
        let _ = fs::remove_dir_all(&root); // log:ok 测试临时目录清理
    }

    #[test]
    fn normalizes_code_and_timestamp() {
        assert_eq!(normalize_code(None), "NEMO-SYS-001");
        assert_eq!(normalize_code(Some("  ")), "NEMO-SYS-001");
        assert_eq!(normalize_code(Some("nemo-mpv-101")), "NEMO-MPV-101");
        assert_eq!(normalize_code(Some("../../etc/passwd")), "ETCPASSWD");
        let ts = ts_compact(1_700_000_000_000);
        assert_eq!(ts.len(), 15, "YYYYMMDD-HHMMSS：{ts}");
        assert_eq!(ts.as_bytes()[8], b'-');
        assert!(ts.chars().filter(|c| *c != '-').all(|c| c.is_ascii_digit()));
    }

    #[test]
    fn oversize_package_drops_low_priority_files_and_marks_truncated() {
        // 构造一个超 8 MB 的包：按 collect 的优先级顺序裁，meta 与 nemo.jsonl 保住
        let mut files: Vec<(String, Vec<u8>)> = vec![
            ("logs/nemo.jsonl".into(), vec![b'a'; 2 * 1024 * 1024]),
            ("README.txt".into(), vec![b'r'; 2048]),
        ];
        for i in 0..4 {
            files.push((format!("logs/crash/c{i}.txt"), vec![b'c'; 16 * 1024]));
        }
        assert!(total_bytes(&files) < DIAG_MAX_BYTES);
        // 直接测裁剪循环的判据
        let mut over = files.clone();
        over.push(("huge.bin".into(), vec![b'h'; DIAG_MAX_BYTES]));
        let mut truncated = false;
        while total_bytes(&over) > DIAG_MAX_BYTES && over.len() > 1 {
            over.pop();
            truncated = true;
        }
        assert!(truncated);
        assert!(total_bytes(&over) <= DIAG_MAX_BYTES);
        assert_eq!(over[0].0, "logs/nemo.jsonl");
    }

    #[test]
    fn scrub_text_bounded_counts_only_new_hits() {
        let (b, hits) = scrub_text_bounded("ip 203.0.113.5 and <redacted:ip>", 1024);
        let s = String::from_utf8(b).unwrap();
        assert_eq!(hits, 1, "已有占位符不算这一遍命中");
        assert!(!s.contains("203.0.113.5"));
        assert!(s.contains("<redacted:ip>"));
    }
}
