//! 本地静态站点服务（只绑回环地址，进程退出即消失）。
//!
//! Windows 适配（feat/windows）：回环地址不止 127.0.0.1 —— 本机 WFP 驱动会随机重置 127.0.0.1 的 HTTP
//! 连接，自检不过就改用 127.0.0.2（见 `open_listener`）。所以 Host / Origin 守卫、运行时 capability
//! 都按「127.0.0.1 / localhost / 127.0.0.2 + 本端口」放行；启动自检、看门狗换地址是 Windows 独有。
//!
//! 为什么 Tauri 版还要留一个 HTTP 服务，而不是直接用 `tauri://localhost` 的资源协议：
//!
//! 1. **origin 稳定**是设置能不能存住的前提。设置全在 localStorage，origin 一变
//!    整片回默认（Swift 版 2026-11-30 踩过）。资源协议在 macOS/Windows 上的 scheme
//!    与 host 不一致，等于每换一个平台就换一个 origin。
//! 2. 央视频中继（`/ysp` `/seg`）与 EPG 代理（`/epgrelay`）本来就要一个能改
//!    `Access-Control-Allow-Origin` 的 HTTP 端点，资源协议给不了。
//! 3. 网页层一行都不用改 —— 38 个 js 文件里的相对路径全部照旧。
//!
//! 代价是必须守好三件事（P0-3，2026-12-24 加固）：
//!   1. 只绑 loopback、路径不许跳出根目录（`paths::safe_join`）；
//!   2. **请求守卫**（`check_guard`）：
//!        - `Host` 必须是 `127.0.0.1:<本端口>` 或 `localhost:<本端口>`（防 DNS rebinding）；
//!        - 带 `Origin` 的请求必须是自己的 origin（浏览器跨站 fetch 必带 Origin）；
//!        - 带 `Sec-Fetch-Site` 的请求只能是 `same-origin` / `none`（拦 `<img>`/`<script>` 这类不带 Origin 的跨站拉取）；
//!        - **敏感路径**（`/epgrelay`、`/__probe`、`/__shell`、`/cast/index.json`、`/cast/warm`）
//!          还必须带**本次进程的会话 token**（`?nt=<token>` 或 `X-Nemo-Token` 头）。
//!          token 由 `main.rs` 注入页面（`window.__nemoToken`），其它网页/本机进程拿不到；
//!   3. **不再回 `Access-Control-Allow-Origin: *`**：页面与本地服务同源，本来就不需要 CORS；
//!      带上它等于允许任意网站读走响应（`/epgrelay?u=` 曾因此成为开放代理）。
//!
//! 为什么要 token 而不是只靠 Origin：Origin/Sec-Fetch-* 只能拦浏览器；本机任意进程
//! 一行 `curl http://127.0.0.1:39107/epgrelay?u=http://192.168.1.1/` 都能借道。
//! token 把口子收到「只有本进程起的窗口」——而且不依赖固定端口（随机端口降级也能用）。

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

/// 固定端口优先。理由见模块注释第 1 条：端口变 = origin 变 = 设置丢。
pub const PREFERRED_PORT: u16 = 39107;

pub struct StaticServer {
    pub port: u16,
    /// 实际绑定的回环地址（正常是 `127.0.0.1`；被本机软件干扰时见 `open_listener`）。
    pub host: String,
    /// 本进程的会话 token（32 位 hex）；页面 URL 带的 `?nt=` 与它比对。
    pub token: String,
}

struct Ctx {
    root: PathBuf,
    overlay: PathBuf,
    /// 仅用于「探针回传」写 tick.log（`/__probe?m=…`），不参与静态文件服务。
    app: tauri::AppHandle,
    port: u16,
    token: String,
}

/// 本进程的静态服务信息（端口 + token）。给 `bridge` 的调用方校验用（P0-4）。
static INSTANCE: OnceLock<(u16, String)> = OnceLock::new();

/// 本次进程的会话 token；服务还没起来时返回空串（一律拒绝）。
pub fn token() -> &'static str {
    INSTANCE.get().map(|x| x.1.as_str()).unwrap_or("")
}

/// 本次进程实际监听的端口；服务还没起来时返回 0。
pub fn port() -> u16 {
    INSTANCE.get().map(|x| x.0).unwrap_or(0)
}

/// 注入页面的 token 片段（`<script>` 初始化脚本里拼接用）。
/// token 只含 hex，不存在转义问题。
pub fn token_script() -> String {
    format!("window.__nemoToken = '{}';", token())
}

/// 网页是否真的跑起来了（收到过垫片的 `/__shell` 信标）。
/// P0-5 的启动健康标记用它当判据：比「进程还活着」可靠。
static PAGE_SEEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn page_ready() -> bool {
    PAGE_SEEN.load(std::sync::atomic::Ordering::SeqCst)
}

// ---- 页面就绪信号（启动看门狗用） ----

/// 页面 JS 有没有报过到（桥垫片 / 启动脚本通过 jslog 发回来的任意一行）。
static PAGE_ANY_JS: AtomicBool = AtomicBool::new(false);
/// `99-boot.js` 是否已执行到启动取证行 `boot[now]`（或已摘掉启动遮罩）。
/// 到了这一行就说明整条 `<script>` 链已经走到最后一个文件，遮罩一定会被摘掉。
static PAGE_BOOTED: AtomicBool = AtomicBool::new(false);

/// 由 bridge 的 `jslog` 分支喂进来（每一条 `[JS] …` 日志）。
pub fn note_js_log(text: &str) {
    PAGE_ANY_JS.store(true, Ordering::Relaxed);
    if text.starts_with("boot[now]") || text.starts_with("boot[splash]") {
        PAGE_BOOTED.store(true, Ordering::Relaxed);
    }
}

pub fn page_booted() -> bool {
    PAGE_BOOTED.load(Ordering::Relaxed)
}

pub fn page_any_js() -> bool {
    PAGE_ANY_JS.load(Ordering::Relaxed)
}

/// 静态资源（index.html / js / vendor）已经被请求过多少条。看门狗用它区分
/// 「页面根本没来拿资源」和「资源在拿、只是解析得慢」—— 后一种要多给点时间。
static PAGE_ASSETS_REQ: AtomicU64 = AtomicU64::new(0);

fn note_asset_request(target: &str) -> bool {
    let path = target.split('?').next().unwrap_or("");
    let hit = path == "/index.html" || path.starts_with("/js/") || path.starts_with("/vendor/");
    if hit {
        PAGE_ASSETS_REQ.fetch_add(1, Ordering::Relaxed);
    }
    hit
}

pub fn page_assets_requested() -> u64 {
    PAGE_ASSETS_REQ.load(Ordering::Relaxed)
}

/// 起服务。返回实际端口（固定端口被占时退回随机端口，功能照常，只是设置重新开始记）。
pub fn start(root: PathBuf, overlay: PathBuf, app: tauri::AppHandle) -> std::io::Result<StaticServer> {
    start_inner(root, overlay, app).map_err(|e| {
        // 静态服务起不来 = 窗口没有 URL 可加载，属于启动级失败：ERROR + 稳定码
        crate::log::error("NEMO-SYS-015", "http.start.failed", format!("静态服务启动失败：{e}"))
            .subsystem(crate::log::Subsystem::Http)
            .legacy_line(format!("[http] 静态服务启动失败：{e}"))
            .emit();
        eprintln!("[http] 静态服务启动失败：{e}");
        e
    })
}

fn start_inner(root: PathBuf, overlay: PathBuf, app: tauri::AppHandle) -> std::io::Result<StaticServer> {
    // 选回环地址（Windows 会做 64 轮 HTTP 自检，必要时改用 127.0.0.2；其它平台就是 127.0.0.1 固定端口优先）
    let (listener, host) = open_listener(&app)?;
    let port = listener.local_addr()?.port();
    let token = new_token();
    // 注：看门狗换地址时起的第二份监听（start_on）不改 INSTANCE —— 端口、token 都不变
    let _ = INSTANCE.set((port, token.clone())); // log:ok OnceLock 只在首次启动设置一次，已存在即视为已初始化，无失败路径
    let ctx = Arc::new(Ctx { root, overlay, app, port, token: token.clone() });
    log(&format!("静态服务 {host}:{port} root={:?}", ctx.root));
    spawn(ctx, listener)?;
    Ok(StaticServer { port, host, token })
}

/// accept 线程：每条连接一个线程。
fn spawn(ctx: Arc<Ctx>, listener: TcpListener) -> std::io::Result<()> {
    std::thread::Builder::new()
        .name("nemo.http".into())
        .spawn(move || {
            for conn in listener.incoming() {
                match conn {
                    Ok(c) => {
                        let ctx = Arc::clone(&ctx);
                        std::thread::spawn(move || {
                            if let Err(e) = handle(c, &ctx) {
                                // 连接级错误（对端提前断开等）只进 DEBUG：默认 INFO 级不落盘，
                                // 但诊断模式/排查时看得到（A-11③：原来是 `let _ =` 全吞）。
                                crate::log::debug("http.conn.error", format!("连接处理出错：{e}"))
                                    .subsystem(crate::log::Subsystem::Http)
                                    .emit();
                            }
                        });
                    }
                    Err(e) => log(&format!("accept 失败: {e}")),
                }
            }
        })?;
    Ok(())
}

/// 在指定回环地址（同一端口）再起一份服务 —— 只给 Windows 启动看门狗换地址用
/// （见 `spawn_boot_watchdog`）：已起在 `127.0.0.1` 的监听没法半路换 IP，就在同一端口的
/// 另一个回环地址（`127.0.0.2`）再绑一份，把窗口导航过去。沿用本进程的 token（页面重新加载时
/// `init_script` 会再注入一次）与端口号。
#[cfg(windows)]
pub fn start_on(
    host: &str,
    port: u16,
    root: PathBuf,
    overlay: PathBuf,
    app: tauri::AppHandle,
) -> std::io::Result<StaticServer> {
    let listener = TcpListener::bind((host, port))?;
    let port = listener.local_addr()?.port();
    let token = token().to_string();
    let ctx = Arc::new(Ctx { root, overlay, app, port, token: token.clone() });
    log(&format!("备用回环监听 {host}:{port}"));
    spawn(ctx, listener)?;
    Ok(StaticServer { port, host: host.to_string(), token })
}

/// 会话 token：16 字节 /dev/urandom → 32 位 hex。拿不到 urandom 就退时间+pid 混串
/// （macOS/Linux 上不会发生；兜底只是不想让服务起不来）。
fn new_token() -> String {
    use std::io::Read;
    let mut buf = [0u8; 16];
    if let Ok(mut f) = std::fs::File::open("/dev/urandom") {
        if f.read_exact(&mut buf).is_ok() {
            return buf.iter().map(|b| format!("{b:02x}")).collect();
        }
    }
    // Windows 没有 /dev/urandom：RandomState 的每线程种子来自 OS 随机源，两个独立实例各哈希一次
    // （同线程里每次 new() 种子都会变），再混入纳秒时间与 pid，凑 16 字节。
    use std::hash::{BuildHasher, Hasher};
    let n = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    for i in 0..2u32 {
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u128(n);
        h.write_u32(std::process::id());
        h.write_u32(i);
        buf[i as usize * 8..i as usize * 8 + 8].copy_from_slice(&h.finish().to_le_bytes());
    }
    buf.iter().map(|b| format!("{b:02x}")).collect()
}

/// 选择回环监听地址。
///
/// 非 Windows 与原先完全一致（127.0.0.1 固定端口）。Windows 多一步「回环 HTTP 自检」，
/// 因为 2026-12-17 在真机上踩到：
///
/// 这台 Windows 装了 AdGuard（WFP 过滤驱动在跑），发往 `127.0.0.1` 的 HTTP 连接会被它
/// 随机重置 —— 请求能到我们的服务、服务端 write 也全部成功（日志无任何错误），但约
/// 两成连接的回程被重置（裸 socket 实测 80 次里 18 次 ConnectionResetError，
/// 换 `127.0.0.2`（或 `[::1]`）同样 80 次 0 失败；`[::1]` 不列入候选是因为能力白名单的 URL 模式不接受 IPv6 字面量；与端口、与我们的进程都无关）。
/// 在浏览器里症状就是 `fetch()` 随机 `Failed to fetch`、若干 script 标签加载失败：
/// 60 个脚本里随便挂一两个（比如 20-pwa-boot.js、b-drawers.js），页面就停在启动遮罩上，
/// 看起来是「白屏」，很容易误判成前端或 IPC 的问题。
///
/// 所以 Windows 上按 `127.0.0.1 → 127.0.0.2` 依次试：绑上之后对自己的端口连续发
/// `SELFCHECK_ROUNDS` 次真实 HTTP 请求，全须收到 `nemo-ok` 才算通过。
///
/// ⚠️ 2026-12-20 补：轮数从 24 提到 64。24 轮时「两成失效率下全过」的概率还有
/// 0.8^24 ≈ 0.5%，真机上**确实撞上了**（用户打开就是启动动画：这次自检假通过留在
/// 127.0.0.1，随后页面脚本加载被重置打挂，一条 `[JS]` 日志都没有，遮罩永远不摘）。
/// 64 轮时 0.8^64 ≈ 6e-7，0.15 失效率下 3e-5 —— 采样上已经不可能误判。
/// 采样只能把概率压到很低、不能归零（干扰若是偶发，仍可能漏过），所以还有第二道网：
/// 运行时看门狗 `spawn_boot_watchdog` —— 页面 3.5s（或有 JS 日志但 9s）没报到
/// `boot[now]` 就换地址重新加载，并把换过的地址记下来，下次直接用它。
///
/// **选中过的地址写盘（`<data_root>/loopback-host`）**，下次启动先用它：
/// 否则今天干扰在、明天干扰没了，地址会在 127.0.0.1 / 127.0.0.2 之间来回漂，
/// 而 localStorage 按 origin 隔离 —— 设置会一会儿是这份、一会儿是那份。
/// 正常机器第一次就过，origin 仍是 `127.0.0.1:39107`，与旧版完全一致。
#[cfg(windows)]
const LOOPBACK_CANDIDATES: &[&str] = &["127.0.0.1", "127.0.0.2"];

#[cfg(windows)]
const SELFCHECK_ROUNDS: u32 = 64;

#[cfg(windows)]
fn host_file(app: &tauri::AppHandle) -> PathBuf {
    crate::paths::data_root(app).join("loopback-host")
}

#[cfg(windows)]
fn read_saved_host(app: &tauri::AppHandle) -> Option<String> {
    let s = std::fs::read_to_string(host_file(app)).ok()?;
    let s = s.trim().to_string();
    if LOOPBACK_CANDIDATES.contains(&s.as_str()) {
        Some(s)
    } else {
        None
    }
}

#[cfg(windows)]
fn save_host(app: &tauri::AppHandle, host: &str) {
    let p = host_file(app);
    if let Some(dir) = p.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(&p, format!("{host}\n"));
}

/// 排障/回归用逃生口：`NEMO_FORCE_LOOPBACK_HOST=127.0.0.1`（或 127.0.0.2）直接绑这个地址，
/// 跳过自检、不读也不写 `<data_root>/loopback-host`。只用来复现「地址不干净」的现场，
/// 正常人不会设这个环境变量。
#[cfg(windows)]
fn forced_host() -> Option<String> {
    std::env::var("NEMO_FORCE_LOOPBACK_HOST")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| LOOPBACK_CANDIDATES.contains(&s.as_str()))
}

fn open_listener(app: &tauri::AppHandle) -> std::io::Result<(TcpListener, String)> {
    #[cfg(not(windows))]
    {
        let _ = app;
        match TcpListener::bind(("127.0.0.1", PREFERRED_PORT)) {
            Ok(l) => Ok((l, "127.0.0.1".to_string())),
            Err(e) => {
                log(&format!("固定端口 {PREFERRED_PORT} 不可用（{e}），退回随机端口"));
                Ok((TcpListener::bind(("127.0.0.1", 0))?, "127.0.0.1".to_string()))
            }
        }
    }
    #[cfg(windows)]
    {
        if let Some(fh) = forced_host() {
            log(&format!("NEMO_FORCE_LOOPBACK_HOST 生效：跳过自检，直接用 {fh}:{PREFERRED_PORT}"));
            let l = TcpListener::bind((fh.as_str(), PREFERRED_PORT))?;
            return Ok((l, fh));
        }
        let saved = read_saved_host(app);
        // 上次定下的地址排最前（防 origin 漂移，见上面注释）；其余候选按原顺序补在后面。
        let mut order: Vec<&str> = Vec::new();
        if let Some(s) = saved.as_deref() {
            order.push(s);
        }
        for &h in LOOPBACK_CANDIDATES {
            if !order.contains(&h) {
                order.push(h);
            }
        }
        for &h in &order {
            let l = match TcpListener::bind((h, PREFERRED_PORT)) {
                Ok(l) => l,
                Err(e) => {
                    log(&format!("{h}:{PREFERRED_PORT} 绑定失败（{e}），试下一个回环地址"));
                    continue;
                }
            };
            let port = match l.local_addr() {
                Ok(a) => a.port(),
                Err(_) => continue,
            };
            if loopback_ok(&l, h, port, SELFCHECK_ROUNDS) {
                if saved.as_deref() != Some(h) {
                    if saved.is_some() || h != "127.0.0.1" {
                        log(&format!(
                            "回环地址定为 {h}:{port}（上次：{}），后续启动固定用它",
                            saved.as_deref().unwrap_or("无")
                        ));
                    }
                    save_host(app, h);
                }
                if h != "127.0.0.1" {
                    if saved.as_deref() == Some(h) {
                        log(&format!("沿用上次定下的回环地址 {h}:{port}（127.0.0.1 的回环会被本机软件随机重置）"));
                    } else {
                        log(&format!(
                            "127.0.0.1 的回环 HTTP 被本机软件随机重置（自检 {SELFCHECK_ROUNDS} 次有失败），改用 {h}:{port}"
                        ));
                    }
                }
                return Ok((l, h.to_string()));
            }
            log(&format!(
                "{h}:{port} 回环自检不过（{SELFCHECK_ROUNDS} 次里至少一次响应被重置/改写），换下一个地址"
            ));
        }
        log("回环地址全部自检不过，退回 127.0.0.1 随机端口");
        Ok((TcpListener::bind(("127.0.0.1", 0))?, "127.0.0.1".to_string()))
    }
}

/// 对自己刚绑定的 `host:port` 连续发 `rounds` 次 `GET /__selfcheck`，每次都要亲脚收到
/// `nemo-ok`。用非阻塞 accept + 轮询，自检期间不启 accept 线程，连接不会漏给别处。
#[cfg(windows)]
fn loopback_ok(listener: &TcpListener, host: &str, port: u16, rounds: u32) -> bool {
    use std::sync::mpsc;
    use std::time::Instant;

    let _ = listener.set_nonblocking(true);
    let mut all_ok = true;
    for _ in 0..rounds {
        let (tx, rx) = mpsc::channel::<bool>();
        let h = host.to_string();
        std::thread::spawn(move || {
            let mut good = false;
            if let Ok(mut s) = TcpStream::connect((h.as_str(), port)) {
                let _ = s.set_write_timeout(Some(Duration::from_millis(500)));
                let _ = s.set_read_timeout(Some(Duration::from_millis(600)));
                let req = format!("GET /__selfcheck HTTP/1.1\r\nHost: {h}\r\nConnection: close\r\n\r\n");
                if s.write_all(req.as_bytes()).is_ok() {
                    let mut buf = [0u8; 128];
                    let mut total = 0usize;
                    while total < buf.len() {
                        match s.read(&mut buf[total..]) {
                            Ok(0) => break,
                            Ok(n) => {
                                total += n;
                                if buf[..total].windows(7).any(|w| w == b"nemo-ok") {
                                    good = true;
                                    break;
                                }
                            }
                            Err(_) => break,
                        }
                    }
                }
            }
            let _ = tx.send(good);
        });

        let deadline = Instant::now() + Duration::from_millis(900);
        let mut served = false;
        while Instant::now() < deadline {
            match listener.accept() {
                Ok((mut c, _)) => {
                    let _ = c.set_nonblocking(false);
                    let _ = c.set_read_timeout(Some(Duration::from_millis(300)));
                    let _ = c.set_write_timeout(Some(Duration::from_millis(300)));
                    let mut req = [0u8; 160];
                    let n = c.read(&mut req).unwrap_or(0);
                    if n > 0 && req[..n].starts_with(b"GET /__selfcheck ") {
                        let _ = c.write_all(
                            b"HTTP/1.1 200 OK\r\nContent-Length: 7\r\nConnection: close\r\n\r\nnemo-ok",
                        );
                        let _ = c.flush();
                        served = true;
                        break;
                    }
                    // 被动过的连接会先发它自己的探测请求：忽略，接着等自己的那次
                }
                Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(1))
                }
                Err(_) => break,
            }
        }
        let client_ok = rx.recv_timeout(Duration::from_millis(700)).unwrap_or(false);
        if !(served && client_ok) {
            all_ok = false;
            break;
        }
    }
    let _ = listener.set_nonblocking(false);
    all_ok
}

/// 对**已经在跑**的服务（accept 线程已起）连发 `rounds` 次 `GET /__selfcheck`，全过才算通。
/// 看门狗用它在切换前先确认备用地址真的干净，别刚换过去又踩一遍重置。
#[cfg(windows)]
pub fn probe_http(host: &str, port: u16, rounds: u32) -> bool {
    for _ in 0..rounds {
        let mut good = false;
        if let Ok(mut s) = TcpStream::connect((host, port)) {
            let _ = s.set_write_timeout(Some(Duration::from_millis(500)));
            let _ = s.set_read_timeout(Some(Duration::from_millis(600)));
            let req = format!("GET /__selfcheck HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n");
            if s.write_all(req.as_bytes()).is_ok() {
                let mut buf = [0u8; 128];
                let mut total = 0usize;
                while total < buf.len() {
                    match s.read(&mut buf[total..]) {
                        Ok(0) => break,
                        Ok(n) => {
                            total += n;
                            if buf[..total].windows(7).any(|w| w == b"nemo-ok") {
                                good = true;
                                break;
                            }
                        }
                        Err(_) => break,
                    }
                }
            }
        }
        if !good {
            return false;
        }
    }
    true
}

/// 启动看门狗（仅 Windows）：页面 JS 没在期限内报到就换回环地址重载。
///
/// 为什么自检都过了还要它：自检是**抽样**，只能把「假通过」压到很低；而页面要加载
/// 六七十个资源，哪怕只剩 0.1% 的单连接失效率，整页至少挂一个脚本的概率也有 ~6%。
/// 真到了那一步，用户看到的就是一块永远不摘的启动动画（2026-12-20 实际发生）。
/// 看门狗不抽样、只看结果：`99-boot.js` 有没有跑到 `boot[now]`（或摘掉遮罩）。
///
/// 期限分两档：
///   * 3.5s 内一条 JS 日志都没有 —— 页面根本没跑起来（HTML 都没拿到或桥都没装），不等了；
///   * 有 JS 日志但还没 `boot[now]` —— 页面在加载只是最后没走到，给到 9s（慢机冷启动）。
///
/// 换地址前先 `probe_http` 24 次确认备用地址干净；换成功后把新地址写盘，下次启动直接用。
/// 全部候选都试过还不行就只记一行日志，不再折腾（把现场留给 tick.log）。
#[cfg(windows)]
pub fn spawn_boot_watchdog(
    app: tauri::AppHandle,
    root: PathBuf,
    overlay: PathBuf,
    host: String,
    port: u16,
) {
    use tauri::Manager;

    let _ = std::thread::Builder::new()
        .name("nemo.bootwd".into())
        .spawn(move || {
            const WAIT_NO_REQ_MS: u64 = 4000;
            const WAIT_SILENT_MS: u64 = 6000;
            const WAIT_ANYJS_MS: u64 = 9000;
            const WAIT_AFTER_SWITCH_MS: u64 = 8000;

            let t0 = std::time::Instant::now();
            loop {
                if page_booted() {
                    return;
                }
                let ms = t0.elapsed().as_millis() as u64;
                // 三档：有 JS 日志（页面在跑，给 9s）→ 有资源请求但还没 JS（给 6s）→
                // 连静态资源都没来拿（4s 就够判：正常页面 1s 内就会开始拉 js）
                let limit = if page_any_js() {
                    WAIT_ANYJS_MS
                } else if page_assets_requested() > 0 {
                    WAIT_SILENT_MS
                } else {
                    WAIT_NO_REQ_MS
                };
                if ms >= limit {
                    break;
                }
                std::thread::sleep(Duration::from_millis(80));
            }

            crate::bridge::append_line(
                &app,
                &format!(
                    "[http] 页面在 {host}:{port} {:.1}s 内没报到 boot[now]（{}，静态资源请求 {} 条），准备换地址重载",
                    t0.elapsed().as_secs_f64(),
                    if page_any_js() { "有 JS 日志" } else { "无 JS 日志" },
                    page_assets_requested()
                ),
            );

            // 先当场给原地址做一次 24 连探测，判断「是不是回环还在丢包」。
            //   · 探测不过 → 回环确实脏了：直接换地址，成功后把新地址写盘；
            //   · 探测全过 → 回环此刻是干净的（可能只是瞬时抖动，或问题不在回环）：
            //     先原地址重载一次，别轻易把用户永久搬到另一个 origin（设置按 origin 存）。
            let orig_dirty = !probe_http(&host, port, 24);
            crate::bridge::append_line(
                &app,
                &format!(
                    "[http] 原地址 {host}:{port} 当场 24 连探测：{}",
                    if orig_dirty { "有失败，回环仍在丢包" } else { "全过，回环此刻干净" }
                ),
            );
            if !orig_dirty {
                let page = format!("http://{host}:{port}/index.html");
                let a1 = app.clone();
                let _ = app.run_on_main_thread(move || {
                    if let Some(w) = a1.get_webview_window("main") {
                        if let Ok(u) = page.parse() {
                            if let Err(e) = w.navigate(u) {
                                crate::bridge::append_line(
                                    &a1,
                                    &format!("[http] 原地址重新加载失败：{e}"),
                                );
                            }
                        }
                    }
                });
                crate::bridge::append_line(&app, "[http] 先在原地址重新加载一次，等页面报到…");
                let t1 = std::time::Instant::now();
                while t1.elapsed() < Duration::from_millis(WAIT_AFTER_SWITCH_MS) {
                    if page_booted() {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(80));
                }
                if page_booted() {
                    crate::bridge::append_line(
                        &app,
                        &format!(
                            "[http] 原地址重新加载后页面启动成功（{:.1}s 内报到 boot[now]），地址不变",
                            t1.elapsed().as_secs_f64()
                        ),
                    );
                    return;
                }
                crate::bridge::append_line(&app, "[http] 原地址重新加载后仍没报到，改试其他回环地址");
            }

            let mut plan: Vec<String> = LOOPBACK_CANDIDATES
                .iter()
                .filter(|h| **h != host)
                .map(|s| s.to_string())
                .collect();
            if LOOPBACK_CANDIDATES.contains(&host.as_str()) {
                // 原地址放最后再给一次机会（可能只是瞬时干扰）
                plan.push(host.clone());
            }
            let mut _keep: Vec<StaticServer> = Vec::new();
            for h in plan {
                let reachable = if h == host {
                    true
                } else {
                    match start_on(&h, port, root.clone(), overlay.clone(), app.clone()) {
                        Ok(s) => {
                            _keep.push(s);
                            let ok = probe_http(&h, port, 24);
                            if !ok {
                                crate::bridge::append_line(
                                    &app,
                                    &format!("[http] 备用地址 {h}:{port} 探测不过（24 次有失败），跳过"),
                                );
                            }
                            ok
                        }
                        Err(e) => {
                            crate::bridge::append_line(
                                &app,
                                &format!("[http] 备用地址 {h}:{port} 起不来：{e}"),
                            );
                            false
                        }
                    }
                };
                if !reachable {
                    continue;
                }
                let page = format!("http://{h}:{port}/index.html");
                let pip = format!("http://{h}:{port}/pip.html");
                let a1 = app.clone();
                let _ = app.run_on_main_thread(move || {
                    if let Some(w) = a1.get_webview_window("main") {
                        match page.parse() {
                            Ok(u) => {
                                if let Err(e) = w.navigate(u) {
                                    crate::bridge::append_line(
                                        &a1,
                                        &format!("[http] 主窗口换地址失败：{e}"),
                                    );
                                }
                            }
                            Err(e) => crate::bridge::append_line(
                                &a1,
                                &format!("[http] 新地址解析失败：{e}"),
                            ),
                        }
                    }
                    // 画中画窗是启动时预建的，还在旧 origin 上，一起搬过去
                    if let Some(p) = a1.get_webview_window("pip") {
                        if let Ok(u) = pip.parse() {
                            let _ = p.navigate(u);
                        }
                    }
                });
                crate::bridge::append_line(
                    &app,
                    &format!("[http] 主窗口改从 {h}:{port} 重新加载，等页面报到…"),
                );
                let t1 = std::time::Instant::now();
                while t1.elapsed() < Duration::from_millis(WAIT_AFTER_SWITCH_MS) {
                    if page_booted() {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(80));
                }
                if page_booted() {
                    if forced_host().is_none() {
                        save_host(&app, &h);
                    }
                    crate::bridge::append_line(
                        &app,
                        &format!(
                            "[http] 换到 {h}:{port} 后页面启动成功（{:.1}s 内报到 boot[now]），已记为固定地址",
                            t1.elapsed().as_secs_f64()
                        ),
                    );
                    return;
                }
                crate::bridge::append_line(
                    &app,
                    &format!("[http] 换到 {h}:{port} 后页面仍没报到，继续试下一个"),
                );
            }
            crate::bridge::append_line(
                &app,
                "[http] 所有回环地址都试过了，页面仍未启动（详见上面的 JS / http 日志）",
            );
        });
}

fn log(msg: &str) {
    eprintln!("[http] {msg}");
    // 走兼容层：tick.log 行文本 `[http] {msg}` 一字不改，jsonl 里归到 http 子系统
    crate::log::legacy(&format!("[http] {msg}")).emit();
}

/// `safe_join` 拒绝：WARN `NEMO-SYS-018`。字段只记 `path_len`，**不把原路径写进日志**。
fn reject_path(rel: &str) {
    crate::log::warn_code("NEMO-SYS-018", "http.request.rejected", "请求路径越界，已拒绝")
        .subsystem(crate::log::Subsystem::Http)
        .field("path_len", rel.len() as u64)
        .emit();
}

// ---------------- 请求守卫（P0-3） ----------------

/// 守卫判定结果。
#[derive(Debug, PartialEq, Eq)]
pub enum Guard {
    Allow,
    Deny(u16, &'static str),
}

/// 从已读到的请求头里取某个头的值（名称大小写不敏感；只看第一行之后）。
fn header_value(head: &str, name: &str) -> Option<String> {
    head.lines().skip(1).find_map(|line| {
        let (k, v) = line.split_once(':')?;
        if k.trim().eq_ignore_ascii_case(name) {
            Some(v.trim().to_string())
        } else {
            None
        }
    })
}

/// 请求目标里的路径部分（去掉 `?query` 与 `#frag`）。
fn path_of(target: &str) -> &str {
    target.split(['?', '#']).next().unwrap_or(target)
}

/// 从 query 串里取一个参数（值做 percent-decode；key 精确匹配）。
pub fn query_param(query: &str, key: &str) -> Option<String> {
    query.split('&').find_map(|kv| {
        let (k, v) = kv.split_once('=')?;
        if k == key {
            Some(percent_decode(v))
        } else {
            None
        }
    })
}

/// 哪些路径必须带会话 token：会出网（epgrelay 代理）、写日志（__probe/__shell）、
/// 或起子进程/有副作用（cast index/warm）。
fn needs_token(path: &str) -> bool {
    matches!(
        path,
        "/epgrelay" | "/__probe" | "/__shell" | "/cast/index.json" | "/cast/warm"
    )
}

/// 请求守卫。纯函数（`head` 是原始请求头文本，`target` 是请求行里的路径+query）。
///
/// 顺序：Host → Origin → Sec-Fetch-Site → 敏感路径 token。
pub fn check_guard(head: &str, target: &str, port: u16, token: &str) -> Guard {
    let host = header_value(head, "host").unwrap_or_default().to_ascii_lowercase();
    let v4 = format!("127.0.0.1:{port}");
    let local = format!("localhost:{port}");
    // Windows：回环地址还可能是 127.0.0.2（127.0.0.1 被本机 WFP 驱动随机重置时自检会换过去，见 open_listener）
    let v4b = format!("127.0.0.2:{port}");
    // 1) Host 必须是本机回环 + 本端口（防 DNS rebinding）
    if host != v4 && host != local && host != v4b {
        return Guard::Deny(403, "forbidden: bad host");
    }
    // 2) 浏览器跨站 fetch/XHR 一定带 Origin；不是自己的 origin 一律拒
    if let Some(origin) = header_value(head, "origin") {
        let o = origin.trim_end_matches('/').to_ascii_lowercase();
        if o != format!("http://{v4}") && o != format!("http://{local}") && o != format!("http://{v4b}") {
            return Guard::Deny(403, "forbidden: cross-origin");
        }
    }
    // 3) Sec-Fetch-Site：跨站子资源（<img>/<script> 等不带 Origin 的）会带 cross-site；
    //    另一个本地端口的页面是 same-site，同样拒。
    if let Some(site) = header_value(head, "sec-fetch-site") {
        let s = site.to_ascii_lowercase();
        if s != "same-origin" && s != "none" {
            return Guard::Deny(403, "forbidden: cross-site");
        }
    }
    // 4) 敏感路径必须带本次进程的 token（query 的 nt= 或 X-Nemo-Token 头）
    let path = path_of(target);
    if needs_token(path) {
        let q = target.split_once('?').map(|x| x.1).unwrap_or("");
        let got = query_param(q, "nt").or_else(|| header_value(head, "x-nemo-token"));
        if token.is_empty() || got.as_deref() != Some(token) {
            return Guard::Deny(403, "forbidden: bad token");
        }
    }
    Guard::Allow
}

// ---------------- 请求处理 ----------------

fn handle(stream: TcpStream, ctx: &Ctx) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(10)))?;
    stream.set_write_timeout(Some(Duration::from_secs(30)))?;

    let mut reader = BufReader::new(stream.try_clone()?);
    // 只读到请求头结束：站点没有 POST 体，读多了会卡住。
    let mut head = String::new();
    loop {
        let mut line = String::new();
        let n = reader.read_line(&mut line)?;
        if n == 0 || line == "\r\n" || line == "\n" {
            break;
        }
        head.push_str(&line);
        if head.len() > 16 * 1024 {
            return respond(stream, 431, "text/plain", b"header too large", false);
        }
    }

    let mut parts = head.lines().next().unwrap_or("").split_whitespace();
    let method = parts.next().unwrap_or("");
    let target = parts.next().unwrap_or("/");
    let head_only = method == "HEAD";
    // 请求日志：排查「网页到底有没有加载」时唯一可靠的证据（WebView 里看不到网络面板）。
    // 默认关，`NEMO_HTTP_LOG=1` 打开。
    if std::env::var("NEMO_HTTP_LOG").map(|v| v == "1").unwrap_or(false) {
        eprintln!("[http] {method} {target}");
    }

    match method {
        "GET" | "HEAD" => {}
        _ => return respond(stream, 405, "text/plain", b"method not allowed", head_only),
    }

    // 回环自检（Windows 看门狗对已起好的服务探测用；启动时那次自检在 accept 层直接应答）。
    // 探针的 Host 头只写地址不带端口（`Host: 127.0.0.2`），所以放在守卫之前、不走 check_guard。
    if path_of(target) == "/__selfcheck" {
        return respond(stream, 200, "text/plain", b"nemo-ok", head_only);
    }
    // 页面资源请求计数：Windows 启动看门狗用它区分「页面根本没来拿资源」和「资源在拿、只是解析得慢」
    let _ = note_asset_request(target);

    // ---- 请求守卫（P0-3）：Host / Origin / Sec-Fetch-Site / 敏感路径 token ----
    if let Guard::Deny(code, why) = check_guard(&head, target, ctx.port, &ctx.token) {
        log(&format!("拒绝请求 {method} {target} → {code} {why}"));
        return respond(stream, code, "text/plain; charset=utf-8", why.as_bytes(), head_only);
    }

    let path = path_of(target);
    let query = target.split_once('?').map(|x| x.1).unwrap_or("");

    // ---- 壳诊断信标：/__shell?t=tauri2|none —— 需 token ----
    // 网页自己看不见「我在哪个壳里」，但服务端看得到这次请求。
    // ---- 探针回传：网页把任意一行文本落进 tick.log（/__probe?m=…）—— 需 token ----
    // 为什么需要这个口子：`w.eval` 里跑出来的 JS 拿不到页面垫片的 `window.webkit`
    // （执行上下文不同），所以「在真壳里验证一条假设」必须有一条不依赖 JS 桥的回传路径。
    if path == "/__probe" {
        let msg = query_param(query, "m").unwrap_or_default();
        crate::bridge::append_line(&ctx.app, &format!("[probe] {msg}"));
        return respond(stream, 204, "text/plain", b"", head_only);
    }

    if path == "/__shell" {
        eprintln!("[http] shell-probe {target}");
        // 走到这里说明：HTML 加载了、init_script 注入成功、垫片执行到了第一次 beacon。
        // P0-5 的启动健康标记以它为「页面已就绪」的判据。
        PAGE_SEEN.store(true, std::sync::atomic::Ordering::SeqCst);
        return respond(stream, 204, "text/plain", b"", head_only);
    }

    // ---- EPG 代理：绕 CORS（同源 fetch；已不再需要 ACAO:*）----
    // 频道表里的 EPG 地址多为 http 且不带 CORS 头，网页直接 fetch 会被拦。
    // 只有本页的 token 能调；URL 只收 http/https；响应不带 CORS 头。
    if path == "/epgrelay" {
        let raw = query_param(query, "u").unwrap_or_default();
        if !(raw.starts_with("http://") || raw.starts_with("https://")) {
            return respond(stream, 400, "text/plain; charset=utf-8", b"bad url", head_only);
        }
        match fetch_text(&raw) {
            Ok(body) => return respond(stream, 200, "text/plain; charset=utf-8", body.as_bytes(), head_only),
            Err(e) => {
                // 旧版只 eprintln（.app 的 stderr 没人看得到 → 黑洞），现在落盘 + 稳定码
                let msg = format!("epgrelay 失败 {raw}: {e}");
                eprintln!("[http] {msg}");
                crate::log::error("NEMO-EPG-301", "epg.fetch.failed", msg.clone())
                    .subsystem(crate::log::Subsystem::Epg)
                    .legacy_line(format!("[http] {msg}"))
                    .field("url_len", raw.len() as u64)
                    .emit();
                // 守卫已挡掉跨站来源，且响应不带 CORS 头（P0-3），直接 respond 即可
                return respond(stream, 502, "text/plain; charset=utf-8", e.as_bytes(), head_only);
            }
        }
    }

    // ---- 央视频中继：/ysp（清单）与 /seg（分片）----
    // 形状合法的路径由 `relay::route` 认领，认领不到的落 404（真的没这个路由）。
    // 上一版这里是 501「迁移未完成」，中继接上之后 501 的含义已经消失 —— 继续留着
    // 会让 404 与「还记得那件事但没做」混在一起，反而不好排查。
    // 不做 token：mpv 直接拉这些 URL（URL 由 JS 拼，带 query 会破坏各处 `/ysp/<台>.m3u8$` 形状的匹配）；
    // 跨站拉取已由 Origin / Sec-Fetch-Site 挡住，且响应无 CORS 头，跨站读不到内容。
    if path.starts_with("/ysp") || path.starts_with("/seg") {
        match crate::relay::handle(target) {
            Some(resp) => return respond(stream, resp.status, &resp.content_type, &resp.body, head_only),
            None => {
                return respond(stream, 404, "text/plain; charset=utf-8", b"not found", head_only)
            }
        }
    }

    // ---- 央视频投屏 worker：/cast/<台>.m3u8 → 302 到内置 python worker 的回环端口 ----
    // 只认路径前缀；worker 分片地址由 worker 自己按 Host 头生成（127.0.0.1:<worker端口>），
    // 这里不搬字节。见 cast.rs 文件头。index.json / warm 需 token（check_guard 已验）。
    if path.starts_with("/cast/") {
        let web_root = ctx.root.as_path();
        let data_root = crate::paths::data_root(&ctx.app);
        return match crate::cast::reply(target, web_root, &data_root) {
            Some(crate::cast::Reply::Redirect(loc)) => respond_redirect(stream, 302, &loc),
            Some(crate::cast::Reply::Json(body)) => {
                respond(stream, 200, "application/json; charset=utf-8", body.as_bytes(), head_only)
            }
            Some(crate::cast::Reply::Error(code, msg)) => {
                respond(stream, code, "text/plain; charset=utf-8", msg.as_bytes(), head_only)
            }
            Some(crate::cast::Reply::NotFound) | None => {
                respond(stream, 404, "text/plain; charset=utf-8", b"not found", head_only)
            }
        };
    }

    // ---- 静态文件 ----
    let rel = percent_decode(path);
    let rel = if rel == "/" || rel.is_empty() { "/index.html".to_string() } else { rel };

    // 覆盖层优先：`/playlists/xxx.json` 在用户目录里更新过就用新的。
    let mut file: Option<PathBuf> = None;
    let mut rejected = false;
    if let Some(rest) = rel.strip_prefix("/playlists/") {
        match crate::paths::safe_join(&ctx.overlay, rest) {
            Some(p) => {
                if p.is_file() {
                    file = Some(p);
                }
            }
            None => {
                rejected = true;
                reject_path(rest);
            }
        }
    }
    if file.is_none() {
        match crate::paths::safe_join(&ctx.root, &rel) {
            Some(p) => {
                if p.is_file() {
                    file = Some(p);
                }
            }
            None => {
                if !rejected {
                    reject_path(&rel);
                }
            }
        }
    }
    let file = match file {
        Some(f) => f,
        None => return respond(stream, 404, "text/plain; charset=utf-8", b"not found", head_only),
    };

    let mut body = Vec::new();
    std::fs::File::open(&file)?.read_to_end(&mut body)?;
    let mime = mime_of(&file);
    respond(stream, 200, mime, &body, head_only)
}

fn respond(
    mut stream: TcpStream,
    status: u16,
    mime: &str,
    body: &[u8],
    head_only: bool,
) -> std::io::Result<()> {
    write_resp(&mut stream, status, mime, body, head_only)
}

/// 302 跳转（只给 /cast/ 用：把清单请求交给内置投屏 worker 的回环端口）。
/// 只带 Location，不带 CORS 头。每个头独占一行 —— 原来模板里的续行会在头值前
/// 带一串空格，是畸形头。
fn respond_redirect(mut stream: TcpStream, status: u16, location: &str) -> std::io::Result<()> {
    let reason = if status == 302 { "Found" } else { "OK" };
    let head = format!(
        "HTTP/1.1 {status} {reason}\r\nLocation: {location}\r\nContent-Length: 0\r\n\
         Cache-Control: no-store\r\nConnection: close\r\n\r\n"
    );
    stream.write_all(head.as_bytes())?;
    stream.flush()
}

fn write_resp(
    stream: &mut TcpStream,
    status: u16,
    mime: &str,
    body: &[u8],
    head_only: bool,
) -> std::io::Result<()> {
    let reason = match status {
        200 => "OK",
        204 => "No Content",
        302 => "Found",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        431 => "Request Header Fields Too Large",
        501 => "Not Implemented",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        _ => "OK",
    };
    let mut head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {mime}\r\nContent-Length: {}\r\n\
         Cache-Control: no-store\r\nConnection: close\r\n",
        body.len()
    );
    // HTML 文档加最小 CSP（P0-4）：不限制脚本/样式（页面大量内联脚本与样式，
    // 一刀切会白屏），只禁三样不会误伤的：插件对象、<base> 劫持、被第三方页面嵌入。
    if mime.starts_with("text/html") {
        head.push_str(
            "Content-Security-Policy: object-src 'none'; base-uri 'self'; frame-ancestors 'none'\r\n",
        );
        head.push_str("X-Content-Type-Options: nosniff\r\n");
    }
    head.push_str("\r\n");
    // 响应头 + 响应体合并成**一次** write 发出去。真机定位到的坑（2026-12-17，Windows）：
    // 本机回环上若先 write(头) 再隔一点时间 write(体)，超过 64KB 的响应会卡死在
    // 65535 字节（裸 socket 复现：gap=0 正常、gap≥1ms 卡住）。页面的大包
    // （vue 115KB / b-theme.css 206KB / livekit 401KB）因此「请求到了、响应回不去」，
    // 解析器停在第一个大 script 上，现象就是启动遮罩一直不摘的「白屏」。
    // 合并成单次 write 后实测 450KB 在 0.01s 内完整送达。
    let mut out = Vec::with_capacity(head.len() + if head_only { 0 } else { body.len() });
    out.extend_from_slice(head.as_bytes());
    if !head_only {
        out.extend_from_slice(body);
    }
    match stream.write_all(&out) {
        Ok(()) => {}
        Err(e) => {
            log(&format!("写响应失败（{} 字节）: {e}", out.len()));
            return Err(e);
        }
    }
    stream.flush()
}

fn fetch_text(url: &str) -> Result<String, String> {
    let resp = ureq::get(url)
        .timeout(Duration::from_secs(20))
        .call()
        .map_err(|e| e.to_string())?;
    resp.into_string().map_err(|e| e.to_string())
}

fn mime_of(p: &std::path::Path) -> &'static str {
    match p.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase().as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" | "webmanifest" => "application/json; charset=utf-8",
        "m3u" | "m3u8" => "application/vnd.apple.mpegurl",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "ttf" => "font/ttf",
        "wasm" => "application/wasm",
        "mp4" => "video/mp4",
        "txt" | "log" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

/// 只解码 %XX 与 `+`。站点路径里不会出现需要多字节处理的场景，
/// 但中文文件名（台标、配置导出）会出现，所以按字节解出来再交给 UTF-8。
pub fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' if i + 2 < bytes.len() => {
                let hi = (bytes[i + 1] as char).to_digit(16);
                let lo = (bytes[i + 2] as char).to_digit(16);
                if let (Some(h), Some(l)) = (hi, lo) {
                    out.push((h * 16 + l) as u8);
                    i += 3;
                    continue;
                }
                out.push(bytes[i]);
                i += 1;
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    const PORT: u16 = 39107;
    const TOK: &str = "deadbeefdeadbeefdeadbeefdeadbeef";

    fn head(extra: &str) -> String {
        format!("GET / HTTP/1.1\r\nHost: 127.0.0.1:{PORT}\r\nConnection: close\r\n{extra}\r\n")
    }

    #[test]
    fn decode_cn() {
        assert_eq!(percent_decode("/a/%E5%8F%B0%E6%A0%87.png"), "/a/台标.png");
        assert_eq!(percent_decode("/a+b"), "/a b");
        // 截断的百分号不能 panic，也不能吞字符
        assert_eq!(percent_decode("/a%2"), "/a%2");
        assert_eq!(percent_decode("/100%"), "/100%");
    }

    #[test]
    fn mime() {
        assert_eq!(mime_of(std::path::Path::new("a.m3u8")), "application/vnd.apple.mpegurl");
        assert_eq!(mime_of(std::path::Path::new("a.JS")), "text/javascript; charset=utf-8");
    }

    #[test]
    fn guard_allows_same_origin_static_and_localhost() {
        assert_eq!(check_guard(&head(""), "/index.html", PORT, TOK), Guard::Allow);
        let lh = format!("GET / HTTP/1.1\r\nHost: localhost:{PORT}\r\n\r\n");
        assert_eq!(check_guard(&lh, "/app.js", PORT, TOK), Guard::Allow);
        // 同源浏览器请求：带 Origin + Sec-Fetch-Site: same-origin
        let ok = head(&format!("Origin: http://127.0.0.1:{PORT}\r\nSec-Fetch-Site: same-origin\r\n"));
        assert_eq!(check_guard(&ok, "/index.html", PORT, TOK), Guard::Allow);
        // Windows：静态服务落在 127.0.0.2 时页面 origin 就是 127.0.0.2，必须放行
        let v2 = format!("GET / HTTP/1.1\r\nHost: 127.0.0.2:{PORT}\r\nOrigin: http://127.0.0.2:{PORT}\r\nSec-Fetch-Site: same-origin\r\n\r\n");
        assert_eq!(check_guard(&v2, "/index.html", PORT, TOK), Guard::Allow);
        assert_eq!(check_guard(&v2, &format!("/cast/warm?nt={TOK}"), PORT, TOK), Guard::Allow);
    }

    #[test]
    fn guard_blocks_dns_rebinding_host() {
        let bad = format!("GET / HTTP/1.1\r\nHost: evil.example:{PORT}\r\n\r\n");
        assert_eq!(
            check_guard(&bad, "/index.html", PORT, TOK),
            Guard::Deny(403, "forbidden: bad host")
        );
        // 缺 Host 同样拒
        assert_eq!(
            check_guard("GET / HTTP/1.1\r\n\r\n", "/index.html", PORT, TOK),
            Guard::Deny(403, "forbidden: bad host")
        );
    }

    #[test]
    fn guard_blocks_cross_origin_and_cross_site() {
        let evil = head("Origin: https://evil.example\r\n");
        assert_eq!(
            check_guard(&evil, &format!("/epgrelay?u=http%3A%2F%2Fa.com&nt={TOK}"), PORT, TOK),
            Guard::Deny(403, "forbidden: cross-origin")
        );
        let site = head("Sec-Fetch-Site: cross-site\r\n");
        assert_eq!(
            check_guard(&site, "/index.html", PORT, TOK),
            Guard::Deny(403, "forbidden: cross-site")
        );
        // 另一个本地端口（same-site 非 same-origin）也拒
        let sameport = head("Sec-Fetch-Site: same-site\r\n");
        assert_eq!(
            check_guard(&sameport, "/index.html", PORT, TOK),
            Guard::Deny(403, "forbidden: cross-site")
        );
    }

    #[test]
    fn guard_requires_token_only_for_sensitive_paths() {
        // 静态资源不需要 token
        assert_eq!(check_guard(&head(""), "/index.html", PORT, TOK), Guard::Allow);
        assert_eq!(check_guard(&head(""), "/ysp/cctv1.m3u8", PORT, TOK), Guard::Allow);
        // 敏感路径：无 token / 错 token → 拒；正 token → 放行
        for p in [
            "/epgrelay?u=http%3A%2F%2Fa.com",
            "/__probe?m=x",
            "/__shell?t=tauri2",
            "/cast/index.json",
            "/cast/warm",
        ] {
            assert_eq!(
                check_guard(&head(""), p, PORT, TOK),
                Guard::Deny(403, "forbidden: bad token"),
                "{p} 应需 token"
            );
        }
        let ok_q = format!("/epgrelay?u=http%3A%2F%2Fa.com&nt={TOK}");
        assert_eq!(check_guard(&head(""), &ok_q, PORT, TOK), Guard::Allow);
        let bad_q = "/epgrelay?u=http%3A%2F%2Fa.com&nt=00000000000000000000000000000000";
        assert_eq!(
            check_guard(&head(""), bad_q, PORT, TOK),
            Guard::Deny(403, "forbidden: bad token")
        );
        // 头方式同样认
        let h = head(&format!("X-Nemo-Token: {TOK}\r\n"));
        assert_eq!(check_guard(&h, "/__probe?m=x", PORT, TOK), Guard::Allow);
        // 空 token（服务未初始化）时，敏感路径一律拒
        assert_eq!(
            check_guard(&head(""), "/__probe?m=x", PORT, ""),
            Guard::Deny(403, "forbidden: bad token")
        );
    }

    #[test]
    fn epgrelay_query_is_extracted_before_token() {
        let t = "/epgrelay?u=http%3A%2F%2Fepg.51zmt.top%3A88%2Fe.xml&nt=abc";
        let q = t.split_once('?').unwrap().1;
        assert_eq!(query_param(q, "u").as_deref(), Some("http://epg.51zmt.top:88/e.xml"));
        assert_eq!(query_param(q, "nt").as_deref(), Some("abc"));
    }
}
