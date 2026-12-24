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
//! 代价是必须守好两件事：只绑 loopback、路径不许跳出根目录（`paths::safe_join`）。

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

/// 固定端口优先。理由见模块注释第 1 条：端口变 = origin 变 = 设置丢。
pub const PREFERRED_PORT: u16 = 39107;

pub struct StaticServer {
    pub port: u16,
}

struct Ctx {
    root: PathBuf,
    overlay: PathBuf,
    /// 仅用于「探针回传」写 tick.log（`/__probe?m=…`），不参与静态文件服务。
    app: tauri::AppHandle,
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
    let ctx = Arc::new(Ctx { root, overlay, app });

    let listener = match TcpListener::bind(("127.0.0.1", PREFERRED_PORT)) {
        Ok(l) => l,
        Err(e) => {
            let msg = format!("固定端口 {PREFERRED_PORT} 不可用（{e}），退回随机端口");
            eprintln!("[http] {msg}");
            crate::log::warn_code("NEMO-SYS-010", "http.port.fallback", msg.clone())
                .subsystem(crate::log::Subsystem::Http)
                .legacy_line(format!("[http] {msg}"))
                .emit();
            TcpListener::bind(("127.0.0.1", 0))?
        }
    };
    let port = listener.local_addr()?.port();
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

    Ok(StaticServer { port })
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

    // ---- 壳诊断信标：/__shell?t=tauri2|none ----
    // 网页自己看不见「我在哪个壳里」，但服务端看得到这次请求。
    // 排查「垫片没跑 / IPC 被 capability 拒」时，这是第一现场。
    // ---- 探针回传：网页把任意一行文本落进 tick.log（/__probe?m=…）----
    // 为什么需要这个口子：`w.eval` 里跑出来的 JS 拿不到页面垫片的 `window.webkit`
    // （执行上下文不同），所以「在真壳里验证一条假设」必须有一条不依赖 JS 桥的回传路径。
    // 走 HTTP 还有个额外好处：它能证明「网页 → 本地服务」这段本来就通，
    // 把「请求没发出去」和「响应被 ATS 拦」区分开。
    if let Some(rest) = target.strip_prefix("/__probe?m=") {
        let msg = percent_decode(rest);
        crate::bridge::append_line(&ctx.app, &format!("[probe] {msg}"));
        return respond(stream, 204, "text/plain", b"", head_only);
    }

    if target.starts_with("/__shell") {
        eprintln!("[http] shell-probe {target}");
        return respond(stream, 204, "text/plain", b"", head_only);
    }

    // ---- EPG 代理：绕 CORS ----
    // 频道表里的 EPG 地址多为 http 且不带 CORS 头，网页直接 fetch 会被拦。
    if let Some(rest) = target.strip_prefix("/epgrelay?u=") {
        let raw = percent_decode(rest);
        match fetch_text(&raw) {
            Ok(body) => return respond_cors(stream, 200, "text/plain; charset=utf-8", body.as_bytes(), head_only),
            Err(e) => {
                // 旧版只 eprintln（.app 的 stderr 没人看得到 → 黑洞），现在落盘 + 稳定码
                let msg = format!("epgrelay 失败 {raw}: {e}");
                eprintln!("[http] {msg}");
                crate::log::error("NEMO-EPG-301", "epg.fetch.failed", msg.clone())
                    .subsystem(crate::log::Subsystem::Epg)
                    .legacy_line(format!("[http] {msg}"))
                    .field("url_len", raw.len() as u64)
                    .emit();
                return respond_cors(stream, 502, "text/plain; charset=utf-8", e.as_bytes(), head_only);
            }
        }
    }

    // ---- 央视频中继：/ysp（清单）与 /seg（分片）----
    // 形状合法的路径由 `relay::route` 认领，认领不到的落 404（真的没这个路由）。
    // 上一版这里是 501「迁移未完成」，中继接上之后 501 的含义已经消失 —— 继续留着
    // 会让 404 与「还记得那件事但没做」混在一起，反而不好排查。
    if target.starts_with("/ysp") || target.starts_with("/seg") {
        match crate::relay::handle(target) {
            Some(resp) => return respond(stream, resp.status, &resp.content_type, &resp.body, head_only),
            None => {
                return respond(stream, 404, "text/plain; charset=utf-8", b"not found", head_only)
            }
        }
    }

    // ---- 央视频投屏 worker：/cast/<台>.m3u8 → 302 到内置 python worker 的回环端口 ----
    // 只认路径前缀；worker 分片地址由 worker 自己按 Host 头生成（127.0.0.1:<worker端口>），
    // 这里不搬字节。见 cast.rs 文件头。
    if target.starts_with("/cast/") {
        let web_root = ctx.root.as_path();
        let data_root = crate::paths::data_root(&ctx.app);
        return match crate::cast::reply(target, web_root, &data_root) {
            Some(crate::cast::Reply::Redirect(loc)) => respond_redirect(stream, 302, &loc),
            Some(crate::cast::Reply::Json(body)) => {
                respond_cors(stream, 200, "application/json; charset=utf-8", body.as_bytes(), head_only)
            }
            Some(crate::cast::Reply::Error(code, msg)) => {
                respond_cors(stream, code, "text/plain; charset=utf-8", msg.as_bytes(), head_only)
            }
            Some(crate::cast::Reply::NotFound) | None => {
                respond(stream, 404, "text/plain; charset=utf-8", b"not found", head_only)
            }
        };
    }

    // ---- 静态文件 ----
    let (path_part, query) = match target.split_once('?') {
        Some((p, q)) => (p, Some(q)),
        None => (target, None),
    };
    let _ = query;
    let rel = percent_decode(path_part);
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
    write_resp(&mut stream, status, mime, body, head_only, false)
}

/// 302 跳转（只给 /cast/ 用：把清单请求交给内置投屏 worker 的回环端口）。
fn respond_redirect(mut stream: TcpStream, status: u16, location: &str) -> std::io::Result<()> {
    let reason = if status == 302 { "Found" } else { "OK" };
    let head = format!(
        "HTTP/1.1 {status} {reason}\r\nLocation: {location}\r\n         Access-Control-Allow-Origin: *\r\nContent-Length: 0\r\n         Cache-Control: no-store\r\nConnection: close\r\n\r\n"
    );
    stream.write_all(head.as_bytes())?;
    stream.flush()
}

fn respond_cors(
    mut stream: TcpStream,
    status: u16,
    mime: &str,
    body: &[u8],
    head_only: bool,
) -> std::io::Result<()> {
    write_resp(&mut stream, status, mime, body, head_only, true)
}

fn write_resp(
    stream: &mut TcpStream,
    status: u16,
    mime: &str,
    body: &[u8],
    head_only: bool,
    cors: bool,
) -> std::io::Result<()> {
    let reason = match status {
        200 => "OK",
        404 => "Not Found",
        405 => "Method Not Allowed",
        431 => "Request Header Fields Too Large",
        501 => "Not Implemented",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        302 => "Found",
        _ => "OK",
    };
    let mut head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {mime}\r\nContent-Length: {}\r\n\
         Cache-Control: no-store\r\nConnection: close\r\n",
        body.len()
    );
    if cors {
        head.push_str("Access-Control-Allow-Origin: *\r\n");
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
}
