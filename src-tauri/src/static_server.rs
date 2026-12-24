//! 本地静态站点服务（只绑 127.0.0.1，进程退出即消失）。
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
use std::sync::{Arc, OnceLock};
use std::time::Duration;

/// 固定端口优先。理由见模块注释第 1 条：端口变 = origin 变 = 设置丢。
pub const PREFERRED_PORT: u16 = 39107;

pub struct StaticServer {
    pub port: u16,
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
    let listener = match TcpListener::bind(("127.0.0.1", PREFERRED_PORT)) {
        Ok(l) => l,
        Err(e) => {
            let msg = format!("固定端口 {PREFERRED_PORT} 不可用（{e}），退回随机端口");
            eprintln!("[http] {msg}");
            crate::log::warn_code("NEMO-SYS-010", "http.port.fallback", msg.clone())
                .subsystem(crate::log::Subsystem::Http)
                .legacy_line(format!("[http] {msg}"))
                .emit();
            // P0-4：capabilities 的 remote.urls 只放行固定端口 39107，退回随机端口后
            // 页面 origin 不在清单里 → 网页 `invoke` 被 ACL 拒。main.rs 在服务起来后
            // 会按**实际端口**运行时追加一条 capability（add_runtime_port_capability），
            // 原生桥照常可用；这里只提醒先查谁占了 39107（端口变了 = 设置(origin) 重新记）。
            eprintln!("[http] 注意：随机端口下 origin 变了（localStorage 设置会从默认值重新记）；原生桥由运行时 capability 补放行（先查谁占了 39107）");
            TcpListener::bind(("127.0.0.1", 0))?
        }
    };
    let port = listener.local_addr()?.port();
    let token = new_token();
    let _ = INSTANCE.set((port, token.clone())); // log:ok OnceLock 只在首次启动设置一次，已存在即视为已初始化，无失败路径
    let ctx = Arc::new(Ctx { root, overlay, app, port, token: token.clone() });
    log(&format!("静态服务 127.0.0.1:{port} root={:?}", ctx.root));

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

    Ok(StaticServer { port, token })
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
    let n = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!(
        "{:016x}{:016x}{:08x}{:08x}",
        n as u64,
        (n >> 64) as u64,
        std::process::id(),
        n as u32
    )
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
    // 1) Host 必须是本机回环 + 本端口（防 DNS rebinding）
    if host != v4 && host != local {
        return Guard::Deny(403, "forbidden: bad host");
    }
    // 2) 浏览器跨站 fetch/XHR 一定带 Origin；不是自己的 origin 一律拒
    if let Some(origin) = header_value(head, "origin") {
        let o = origin.trim_end_matches('/').to_ascii_lowercase();
        if o != format!("http://{v4}") && o != format!("http://{local}") {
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
    stream.write_all(head.as_bytes())?;
    if !head_only {
        stream.write_all(body)?;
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
