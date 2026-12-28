//! 央视频「投屏」worker 的本地启停与路由（`/cast/<台>.m3u8`）。
//!
//! 背景：央视频除了网页换票接口（`relay/ysp.rs` 那套）之外，还有一条「投屏/设备协议」
//! 取流通道。akirareal/iptv 把这条通道做成了一个独立 python worker（`web/cast/`，源自
//! waastudios/ysptp-docker 的 `ysp-live.py`，哈希见 `web/cast/vendor/UPSTREAM.json`），
//! 覆盖 26 台：CCTV1-17 除 CCTV6、CCTV5+、CCTV4K / CCTV16 4K / CCTV8K、CGTN 六套。
//!
//! 这里只做三件事，**不代理分片**：
//!   1. 懒启动：第一次有人要 `/cast/<台>.m3u8` 才 `python3 -B web/cast/worker.py <data>`，
//!      读它 stdout 第一行 `{"kind":"listening","port":N,"host":"…"}`（冷启几秒）。
//!   2. 302 跳转：worker 自己会按请求的 Host 头把清单里的分片地址写成
//!      `http://<host>:<worker端口>/proxy.ts?=…`（base64 的签名上游地址），mpv 直接去
//!      worker 循环回环端口取分片即可，Rust 侧一个字节都不用搬。
//!   3. 兜底：worker 空闲约 3 分钟会自行退出；下次请求发现子进程没了就重拉，失败退避 15 秒。
//!
//! **回环地址（2026-12-27）**：这台 Windows 上 AdGuard 的 WFP 驱动会随机重置发往
//! `127.0.0.1` 的连接（约两成，见 static_server.rs 的回环自检注释）。mpv 跟着 302 到
//! worker 之后，清单重载和每个分片都打这个地址，撞上一次就 `Failed to reload playlist`
//! 断流。所以 worker 自己探测 `127.0.0.1 → 127.0.0.2`，绑第一个干净的地址并在
//! `listening` 行里报回来；这里 `/health` 轮询与 302 的 Location 都用同一个 host。
//!
//! 端点（2026-12-23 补冷启动引导）：`/cast/index.json` 非阻塞状态（`ready` / `starting`，
//! ensure 占着锁时立刻回 starting=true）、`/cast/warm` 后台预热立即返回、`/cast/<台>.m3u8` 302。
//!
//! 只绑回环（127.0.0.1 或 127.0.0.2）、不读登录态、不写 tick.log 以外的任何东西；数据目录
//! `…/Application Support/top.wusi321.nemo/cast-device`（设备身份 + 票缓存）。

use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::sync::{Mutex, OnceLock, TryLockError};
use std::time::{Duration, Instant};

/// 与 `web/cast/worker.py` 的 `CHANNELS` 白名单逐项对应（多一个少一个都会被 worker 404）。
pub const CHANNELS: &[&str] = &[
    "cctv1", "cctv2", "cctv3", "cctv4", "cctv5", "cctv5p", "cctv7", "cctv8", "cctv9", "cctv10",
    "cctv11", "cctv12", "cctv13", "cctv14", "cctv15", "cctv16", "cctv17", "cctv4k", "cctv164k",
    "cctv8k", "cgtn", "cgtnfr", "cgtnru", "cgtnar", "cgtnes", "cgtndoc",
];

/// 启动失败后的静默期：避免每次切台都重拉一个必然失败的 python（worker 注册设备有频控）。
const FAIL_BACKOFF: Duration = Duration::from_secs(15);
/// 冷启上限：实测首台 7~14 秒（含首次设备初始化）。
const START_TIMEOUT: Duration = Duration::from_secs(25);
/// worker 最长服役时长（2026-12-28 加）：长跑的 worker 会僵死——`/health` 还回 ready，
/// 但每个台都卡十来秒后 503 `device playback unavailable`（实测 01:45 起的 worker 到
/// 13:47 全线 503，杀掉重拉后 cctv1/cctv2 立刻 200；同一份 cast-device 数据目录在
/// 新进程里一切正常）。机器睡过一觉 / 换过多轮 2h 的 app_session 之后才出现。
/// 所以在「每次有人开 /cast 线路」时顺手回收超龄 worker（重拉约 6 秒，前端本来就有
/// 冷启动等待）；正在播的 mpv 不经这里，不会被打断。
const WORKER_MAX_AGE: Duration = Duration::from_secs(45 * 60);

#[derive(Default)]
struct State {
    child: Option<Child>,
    host: Option<String>,
    port: Option<u16>,
    started: Option<Instant>,
    failed_at: Option<Instant>,
}

/// `listening` 行里的 `host` 只认这两个回环字面量；缺省/其它值一律落回 127.0.0.1
/// （302 的 Location 拼的就是它，不能让子进程输出任意地址）。
fn listening_host(v: &serde_json::Value) -> String {
    match v.get("host").and_then(|h| h.as_str()) {
        Some("127.0.0.2") => "127.0.0.2".to_string(),
        _ => "127.0.0.1".to_string(),
    }
}

fn state() -> &'static Mutex<State> {
    static S: OnceLock<Mutex<State>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(State::default()))
}

pub enum Reply {
    Redirect(String),
    Json(String),
    Error(u16, String),
    NotFound,
}

/// 找到本机可用的 Python 3：返回 (可执行文件, 额外参数)。
///
/// 2026-12-24 Windows 移植：原版只认 `NEMO_CAST_PYTHON` / `/usr/bin/python3` / `python3`，
/// 而 Windows 上 python.org 安装器默认只装 `py` 启动器（`python` 未必在 PATH），
/// Microsoft Store 占位的 `python.exe` 又不能跑脚本 —— 所以逐个探测 `--version` 是否
/// 真返回 0。一个都没有就返回 None（投屏线路 503，/ysp 中继照常兜底）。
fn python_bin() -> Option<(String, Vec<&'static str>)> {
    if let Ok(p) = std::env::var("NEMO_CAST_PYTHON") {
        if !p.is_empty() {
            return Some((p, Vec::new()));
        }
    }
    #[cfg(not(windows))]
    {
        if Path::new("/usr/bin/python3").is_file() {
            return Some(("/usr/bin/python3".into(), Vec::new()));
        }
        return Some(("python3".into(), Vec::new()));
    }
    #[cfg(windows)]
    {
        // 探测一次就记住：每次 ensure() 都 fork 三个 `--version` 没必要（而且失败要退避 15 秒）。
        use std::sync::OnceLock;
        static FOUND: OnceLock<Option<(String, Vec<&'static str>)>> = OnceLock::new();
        FOUND
            .get_or_init(|| {
                use std::os::windows::process::CommandExt;
                // 0x08000000 = CREATE_NO_WINDOW：别在用户屏幕后面弹一个黑框。
                const CREATE_NO_WINDOW: u32 = 0x0800_0000;
                let candidates: [(&str, &[&'static str]); 3] = [
                    ("py", &["-3"]),
                    ("python", &[]),
                    ("python3", &[]),
                ];
                for (prog, extra) in candidates {
                    let ok = Command::new(prog)
                        .args(extra)
                        .arg("--version")
                        .stdin(Stdio::null())
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .creation_flags(CREATE_NO_WINDOW)
                        .status()
                        .map(|st| st.success())
                        .unwrap_or(false);
                    if ok {
                        return Some((prog.to_string(), extra.to_vec()));
                    }
                }
                None
            })
            .clone()
    }
}

/// 确保 worker 在跑，返回它的回环地址与端口（`("127.0.0.1" | "127.0.0.2", port)`）。
pub fn ensure(web_root: &Path, data_root: &Path) -> Result<(String, u16), String> {
    let mut st = state().lock().map_err(|_| "cast state poisoned".to_string())?;

    // 1) 已经在跑？
    let mut aged_out = false;
    if let Some(child) = st.child.as_mut() {
        match child.try_wait() {
            Ok(None) => {
                if let (Some(h), Some(p)) = (st.host.clone(), st.port) {
                    let aged = st.started.map(|t| t.elapsed() >= WORKER_MAX_AGE).unwrap_or(false);
                    if !aged {
                        return Ok((h, p));
                    }
                    aged_out = true;
                }
            }
            // 已退出（空闲回收/被杀）：清掉状态，按需重拉
            Ok(Some(_)) | Err(_) => {}
        }
    }
    // 走到这里：子进程已退出，或活着但超过 WORKER_MAX_AGE（长跑僵死回收）、或状态不完整。
    if aged_out {
        crate::relay::note("[cast] 投屏 worker 已连续运行超过上限，回收重拉（长跑后内部会话可能僵死）");
    }
    if let Some(mut old) = st.child.take() {
        let _ = old.kill();
        let _ = old.wait();
    }
    st.host = None;
    st.port = None;
    st.started = None;

    // 2) 刚失败过：退避
    if let Some(t) = st.failed_at {
        if t.elapsed() < FAIL_BACKOFF {
            return Err("cast worker 启动失败，稍后自动重试".into());
        }
    }

    let cast_dir = web_root.join("cast");
    let script = cast_dir.join("worker.py");
    if !script.is_file() {
        st.failed_at = Some(Instant::now());
        return Err(format!("缺少投屏 worker：{}", script.display()));
    }
    let data = data_root.join("cast-device");
    let _ = std::fs::create_dir_all(&data);

    let Some((py, py_args)) = python_bin() else {
        st.failed_at = Some(Instant::now());
        return Err("未找到 Python 3（投屏线路需要本机 Python；也可用 NEMO_CAST_PYTHON 指定）".into());
    };
    let mut cmd = Command::new(&py);
    cmd.args(&py_args)
        .arg("-B")
        .arg(&script)
        .arg(&data)
        .current_dir(&cast_dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    // Windows：GUI 进程 spawn 控制台程序（python.exe）会弹一个黑框，必须 CREATE_NO_WINDOW。
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            st.failed_at = Some(Instant::now());
            return Err(format!("投屏 worker 起不来（{py}：{e}）"));
        }
    };

    // 读 stdout 第一行（listening 端口）；拿不到就杀掉、退避。
    let stdout = child.stdout.take();
    let (tx, rx) = mpsc::channel::<String>();
    if let Some(out) = stdout {
        std::thread::spawn(move || {
            let mut r = BufReader::new(out);
            let mut line = String::new();
            if r.read_line(&mut line).unwrap_or(0) > 0 {
                let _ = tx.send(line);
            }
        });
    }
    // 等第一行输出；顺带盯着子进程有没有提前退出（Windows 上没有 python / Store 占位
    // python.exe 会在几十毫秒内非 0 退出，死等 25 秒才报超时会让首台冷启卡满半分钟）。
    let got = {
        let deadline = Instant::now() + START_TIMEOUT;
        loop {
            match rx.recv_timeout(Duration::from_millis(250)) {
                Ok(line) => break Ok(line),
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    if let Ok(Some(status)) = child.try_wait() {
                        // 可能输出已经进了通道，先捞一次
                        break match rx.try_recv() {
                            Ok(line) => Ok(line),
                            Err(_) => Err(Some(status)),
                        };
                    }
                    if Instant::now() >= deadline {
                        break Err(None);
                    }
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => break Err(None),
            }
        }
    };
    match got {
        Ok(line) => {
            let parsed = serde_json::from_str::<serde_json::Value>(line.trim()).ok();
            let port = parsed
                .as_ref()
                .and_then(|v| v.get("port").and_then(|p| p.as_u64()))
                .map(|p| p as u16);
            let host = parsed.as_ref().map(listening_host).unwrap_or_else(|| "127.0.0.1".to_string());
            match port {
                Some(p) => {
                    // 「listening」只代表 HTTP 端口起来了；设备身份注册 + 首次换票还要几秒
                    // （实测全新数据目录 ~18 秒，之后 /health 才 ready）。这里等它 ready 再
                    // 把 302 交出去 —— 否则 mpv 拿到的是 503「device service preparing」。
                    let t0 = Instant::now();
                    if !wait_ready(&host, p) {
                        let _ = child.kill();
                        let _ = child.wait();
                        st.failed_at = Some(Instant::now());
                        return Err("投屏 worker 设备服务未就绪".into());
                    }
                    st.child = Some(child);
                    st.host = Some(host.clone());
                    st.port = Some(p);
                    st.started = Some(Instant::now());
                    st.failed_at = None;
                    crate::relay::note(&format!(
                        "[cast] 投屏 worker 就绪 · {host}:{p} · 设备初始化 {}ms",
                        t0.elapsed().as_millis()
                    ));
                    Ok((host, p))
                }
                None => {
                    let _ = child.kill();
                    let _ = child.wait();
                    st.failed_at = Some(Instant::now());
                    Err("投屏 worker 输出异常".into())
                }
            }
        }
        Err(early) => {
            // 超时（early=None）/ 提前退出（stdin 关闭、python 崩溃、假 python 等）
            let _ = child.kill();
            let _ = child.wait();
            st.failed_at = Some(Instant::now());
            Err(match early {
                Some(status) => format!("投屏 worker 提前退出（{status}）"),
                None => "投屏 worker 启动超时".into(),
            })
        }
    }
}

/// 轮询 worker 的 `/health`（`{"ready":true}`）直到设备服务就绪；超时返回 false。
/// 必须用 worker 报回来的那个回环地址（见模块头「回环地址」）。
fn wait_ready(host: &str, port: u16) -> bool {
    let deadline = Instant::now() + START_TIMEOUT;
    let url = format!("http://{host}:{port}/health");
    loop {
        if let Ok(resp) = ureq::get(&url).timeout(Duration::from_secs(2)).call() {
            if let Ok(text) = resp.into_string() {
                if text.contains("\"ready\":true") || text.contains("\"ready\": true") {
                    return true;
                }
            }
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(400));
    }
}

/// 后台预热：App 起来后先把 worker 拉好，首次点频道少等十几秒。失败静默（用时再重试）。
pub fn warmup(web_root: std::path::PathBuf, data_root: std::path::PathBuf) {
    std::thread::Builder::new()
        .name("nemo.cast.warm".into())
        .spawn(move || {
            let _ = ensure(&web_root, &data_root);
        })
        .ok();
}

/// 处理 `/cast/*`。返回 `None` = 不是这个模块的路径。
pub fn reply(target: &str, web_root: &Path, data_root: &Path) -> Option<Reply> {
    let path = target.split(['?', '#']).next().unwrap_or(target);
    let parts: Vec<&str> = path.trim_start_matches('/').split('/').filter(|s| !s.is_empty()).collect();
    if parts.first().copied() != Some("cast") {
        return None;
    }
    match parts.as_slice() {
        // 状态查询：**非阻塞**（2026-12-23 用户要冷启动提示，前端在等的时候要能轮询）。
        //   · 锁拿不到 = ensure() 正在拉起 worker（spawn → 等 listening → 等 /health ready）
        //     → 立刻回 { ready:false, starting:true }，不能卡在 ensure 的锁上。
        //   · 锁拿到了 = 没在启动；ready 仍等价于「worker 子进程活着」（ensure 只在设备
        //     服务 ready 之后才把 child 放进状态）。
        ["cast", "index.json"] => {
            let ids: Vec<&str> = CHANNELS.to_vec();
            let v = match state().try_lock() {
                Ok(mut st) => {
                    let alive = st
                        .child
                        .as_mut()
                        .map(|c| matches!(c.try_wait(), Ok(None)))
                        .unwrap_or(false);
                    serde_json::json!({
                        "channels": ids,
                        "ready": alive,
                        "starting": false,
                        "port": if alive { st.port } else { None },
                        // 回看地址要直连 worker（不能走 /cast/<台>.m3u8 的 302，查询串会丢），
                        // 前端拿 host+port 拼 http://host:port/<台>.m3u8?playbacktime=…
                        // host 只能是 worker 报回来的回环地址（127.0.0.1 / 127.0.0.2）。
                        "host": if alive { st.host.clone() } else { None },
                    })
                }
                Err(TryLockError::WouldBlock) => serde_json::json!({
                    "channels": ids,
                    "ready": false,
                    "starting": true,
                    "port": null,
                }),
                Err(TryLockError::Poisoned(_)) => return Some(Reply::Error(500, "cast state poisoned".into())),
            };
            Some(Reply::Json(v.to_string()))
        }
        // 后台预热（2026-12-23）：前端确认投屏线路未就绪时调它，立即返回，不阻塞等待。
        ["cast", "warm"] => {
            let web = web_root.to_path_buf();
            let data = data_root.to_path_buf();
            let _ = std::thread::Builder::new()
                .name("nemo.cast.warm".into())
                .spawn(move || {
                    let _ = ensure(&web, &data);
                });
            Some(Reply::Json(serde_json::json!({ "starting": true }).to_string()))
        }
        ["cast", rest] => {
            let slug = rest.strip_suffix(".m3u8")?;
            if !CHANNELS.contains(&slug) {
                return Some(Reply::NotFound);
            }
            match ensure(web_root, data_root) {
                Ok((host, p)) => Some(Reply::Redirect(format!("http://{host}:{p}/{slug}.m3u8"))),
                Err(e) => Some(Reply::Error(503, e)),
            }
        }
        _ => Some(Reply::NotFound),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channels_match_builtin_manifest() {
        // 内置清单里 /cast/<台>.m3u8 的台号必须全部在 worker 白名单里（写错一个就是 404）。
        let m3u = include_str!("../../web/playlists/nemo.m3u");
        let mut n = 0;
        for line in m3u.lines() {
            if let Some(rest) = line.strip_prefix("/cast/") {
                let slug = rest.strip_suffix(".m3u8").expect("cast 线路必须以 .m3u8 结尾");
                assert!(CHANNELS.contains(&slug), "清单里的 cast 台号 {slug} 不在 worker 白名单");
                n += 1;
            }
        }
        assert_eq!(n, 24, "内置清单应有 24 条 /cast/ 线路（CCTV1-17 除 6 + CCTV4K + CGTN 六套）");
    }

    #[test]
    fn routing_only_claims_cast_paths() {
        let root = Path::new("/nonexistent");
        let data = Path::new("/nonexistent");
        assert!(reply("/ysp/cctv1.m3u8", root, data).is_none());
        assert!(matches!(reply("/cast/nope.m3u8", root, data), Some(Reply::NotFound)));
        match reply("/cast/index.json?x=1", root, data) {
            // 非阻塞状态：未启动时 ready=false / starting=false，字段必须齐全（前端按它决定是否亮冷启动提示）
            Some(Reply::Json(body)) => {
                let v: serde_json::Value = serde_json::from_str(&body).unwrap();
                assert_eq!(v["ready"], serde_json::json!(false));
                assert!(v.get("starting").map(|s| s.is_boolean()).unwrap_or(false), "index.json 缺 starting 字段");
            }
            _ => panic!("index.json 应回 JSON"),
        }
        assert!(matches!(reply("/cast/warm?from=ui", root, data), Some(Reply::Json(_))), "warm 应立即回 JSON");
        assert!(matches!(reply("/cast/cctv1.mp4", root, data), Some(Reply::NotFound) | None));
    }

    #[test]
    fn listening_line_host_is_whitelisted() {
        let v = |s: &str| serde_json::from_str::<serde_json::Value>(s).unwrap();
        assert_eq!(listening_host(&v(r#"{"kind":"listening","port":1486,"host":"127.0.0.2"}"#)), "127.0.0.2");
        // 老 worker 不带 host 字段 → 127.0.0.1
        assert_eq!(listening_host(&v(r#"{"kind":"listening","port":1486}"#)), "127.0.0.1");
        // 非白名单值不许进 302 的 Location
        assert_eq!(listening_host(&v(r#"{"kind":"listening","port":1486,"host":"0.0.0.0"}"#)), "127.0.0.1");
        assert_eq!(listening_host(&v(r#"{"kind":"listening","port":1486,"host":"evil.example"}"#)), "127.0.0.1");
    }
}
