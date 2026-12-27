//! 应用自更新：查版本 → 下载 → 校验 → 解包 → 换包重启。
//!
//! 三条底线原样继承，不要照直觉改：
//!
//! 1. **只在远端版本更高时才更新**，用数值比较而不是字符串不等。字符串比法会把
//!    「本地自建版本」判成需要更新，本地版本更高时还会**降级覆盖**。
//! 2. **校验值缺失即拒绝（fail-closed）**。否则「删掉 .sha256 资产」就成了绕过校验的开关。
//! 3. **不自动降级、不换非 OSS 源**（2.1.4 起）：任何候选地址必须是阿里云 OSS 域名，
//!    否则丢弃。
//!
//! 与 Swift 版的差异：Swift 用 URLSession.downloadTask + delegate 拿进度；
//! 这里用 ureq 的 `into_reader` 自己数字节，进度语义一致（total < 0 表示服务端没给
//! Content-Length）。
//!
//! **2026-12-19（v2.1.4）起更新链路只走阿里云 OSS，不再访问 GitHub**（对齐 mac 2.1.4）：
//!   - 查版本只 GET manifest（8 秒超时），拿不到 / 解析不了就报「检查失败」，不再回退 GitHub；
//!   - 下载候选只保留 OSS 域名下的地址（manifest 的 `url` / `mirrors` 与前端传来的
//!     `primary` 里非 OSS 地址一律丢弃）；
//!   - 下载不设总超时：连接 10s + 空闲读 30s，同一源内断线用 `Range` 断点续传（最多 3 次）。
//!   - 平台分工：macOS 读 `latest.json`、资产 `nemo-{variant}-arm64.zip`；Windows 读
//!     `latest-win.json`、资产 `nemo-{variant}-x64.zip`（两个平台包体与 sha256 不同，
//!     不能共用一份 manifest）。两份 manifest 都由发版脚本上传到同一个桶。
//!
//! **2026-12-20（方案 B）Windows 应用内更新改为「下载安装包 + 静默安装一遍」**：
//!   - manifest 新增 `setup: {url, sha256, size}`（旧字段 `url/sha256/size` 仍是 zip，
//!     已发布的旧客户端照常走它们，不受影响）；
//!   - Windows `install` 优先走 `install_windows_setup`：下载 `nemo-{variant}-x64-setup.exe`
//!     → 校验 manifest 里的 setup.sha256（缺失即拒绝）→ 写一个脱离本进程的 cmd 脚本：
//!     等本进程退出 → 按安装范围静默运行 `setup.exe /S /UPDATE [/ALLUSERS] /D=<安装目录>`
//!     （安装器统一负责文件、版本号、快捷方式、注册表、范围切换清理；所有用户安装由安装器
//!     自己提权弹一次 UAC）→ 无论成功失败都重新拉起 `nemo.exe`（普通权限）；
//!   - manifest 里没有 setup（旧 manifest / 版本对不上）时退回原来的 zip 换包流程
//!     （`install_windows_legacy`），不把已发布的升级路径弄断。
//!   macOS 逻辑完全不变。

// Windows 编译时 mac 专属函数会有一批 dead_code / unused_imports，统一在这里放行，
// 避免淹没真正的告警。
#![cfg_attr(not(target_os = "macos"), allow(dead_code, unused_imports))]

use serde_json::json;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// 国内更新源（阿里云 OSS · 华东2 上海，公共读，默认域名免备案）。
/// 发版时由 `tools/release/upload-oss.py`（macOS）/ `tools/release/upload-oss-win.py`
/// （Windows）写入：`releases/{tag}/nemo-full-{arm64|x64}.zip` + `.sha256`，最后覆盖 manifest。
/// 换桶 / 换地域只改这一行（脚本侧用 `--bucket`/`--endpoint` 或环境变量对齐）。
pub const OSS_BASE: &str = "https://xiaochouyu-nemo.oss-cn-shanghai.aliyuncs.com";

/// 单个源内最多尝试几次（每次都从断点续传，不是从头重下）。
const ATTEMPTS_PER_SOURCE: u32 = 3;

/// 更新包签名公钥（Ed25519，32 字节 hex）—— **信任锚，写死在二进制里**（P0-5）。
///
/// 之前整条更新链只有 sha256 与 adhoc 的 `codesign --verify`：清单和包都放在同一个桶里，
/// 拿到桶写权限（或劫持传输）的人可以同时改包和 .sha256，客户端没有任何锚点能识破。
/// 现在 manifest（macOS `latest.json` / Windows `latest-win.json`）的 `sig` 字段必须是
/// 这把私钥对包体字节的 Ed25519 签名：
///   * macOS：`sig` 签的是 zip 字节；Windows：`sig` 签的是 zip 字节、`setup.sig` 签的是
///     setup.exe 字节（两样资产各有各的锚点，装哪样验哪样）；
///   * 私钥只在发布方手里（GitHub Actions Secret `UPDATE_SIGNING_KEY`，base64 的 32 字节种子），
///     由 `tools/release/upload-oss.py`（mac）/ `upload-oss-win.py`（Windows）在写 manifest 前签；
///   * 客户端用 ring 离线验签（不联网查证书、不依赖系统信任库）；
///   * 清单缺 `sig` 或签名不对 → **拒绝安装**（fail-closed），沿用「校验值缺失即拒绝」同一条底线。
///
/// 换钥匙只能发一版用旧钥匙签名的应用来轮换（旧客户端只认旧公钥）。
/// 私钥种子丢失 = 存量客户端无法再自动更新，只能让用户手动装新包。
pub const UPDATE_PUBKEY_HEX: &str =
    "468b9340c7f68db2d127e938846882c069334b28926e7ee58b39db5cd28f896e";

/// 十六进制串 → 字节（奇数长度 / 非 hex → None）。
fn hex_decode(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 || !s.is_ascii() {
        return None;
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok())
        .collect()
}

/// 验签（P0-5）：`bytes` 的 Ed25519 签名 `sig_hex`（128 位 hex）是否由 `pubkey_hex` 对应私钥签出。
///
/// 纯函数（不读文件），测试里用 ring 现场生成的密钥对就能正反两面都验。
pub fn verify_package_signature(bytes: &[u8], sig_hex: &str, pubkey_hex: &str) -> Result<(), String> {
    let pk = hex_decode(pubkey_hex).ok_or("内嵌公钥格式非法")?;
    let sig = hex_decode(sig_hex).ok_or("签名格式非法（不是 hex）")?;
    if pk.len() != 32 || sig.len() != 64 {
        return Err("签名或公钥长度不对".into());
    }
    ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, &pk)
        .verify(bytes, &sig)
        .map_err(|_| "安装包签名验证失败：这个包不是发布方签出来的（或已被替换）".to_string())
}

/// 平台对应的 manifest 文件名：macOS `latest.json`（mac 客户端既有契约，不能动）；
/// Windows `latest-win.json`（独立一份，避免两个平台的包互相顶掉）。
fn manifest_name() -> &'static str {
    if cfg!(windows) {
        "latest-win.json"
    } else {
        "latest.json"
    }
}

fn manifest_url() -> String {
    format!("{OSS_BASE}/{}", manifest_name())
}

/// 打包变体。Tauri 版按「有没有把 libmpv 打进包」区分，与 Swift 版 `-D EMBEDDED` 同义。
pub fn variant() -> &'static str {
    if crate::mpv::available() {
        "full"
    } else {
        "lite"
    }
}

pub fn user_agent() -> String {
    format!("Nemo/{} (tauri)", env!("CARGO_PKG_VERSION"))
}

/// 拉一段文本，带上限（默认 16 MB，播放列表上万条时 4 MB 不够）。超限即报错，
/// 防止误把安装包当文本读进内存。
///
/// **地址协议双向回退**：源站经常只开其中一个协议 —— 只开 http 的站点用 https 去连，
/// 拿到的不是 404 而是 `received corrupt message of type InvalidContentType`（服务端拿
/// 明文 HTTP 回了 TLS ClientHello）。反过来只开 https 的站点用 http 连会拿到 301/403。
/// 这两种情况对用户来说都表现为「我明明填对了链接」，所以这里换另一种协议再试一次，
/// 并把真正的原因翻成人话。
pub fn download_text(url: &str, limit: usize) -> Result<String, String> {
    let first = fetch_text(url, limit);
    match first {
        Ok(t) => Ok(t),
        Err(e) if e.retry_other_scheme => match flip_scheme(url) {
            Some(alt) => match fetch_text(&alt, limit) {
                Ok(t) => {
                    // 换协议成功也要留痕：否则「为什么这个地址突然通了」只能靠猜
                    crate::log::warn_code(
                        "NEMO-UPD-501",
                        "upd.check.flipped",
                        "原协议连接失败，已换协议重试成功",
                    )
                    .subsystem(crate::log::Subsystem::Upd)
                    .field("switched", true)
                    .emit();
                    Ok(t)
                }
                Err(_) => Err(e.readable(url)),
            },
            None => Err(e.readable(url)),
        },
        Err(e) => Err(e.readable(url)),
    }
}

enum FetchKind {
    /// 连接/握手层失败（多半是协议不对或主机不可达）
    Transport,
    Status(u16, String),
    TooLarge(usize),
    Read,
}

struct FetchErr {
    kind: FetchKind,
    retry_other_scheme: bool,
}

impl FetchErr {
    fn readable(&self, url: &str) -> String {
        match &self.kind {
            FetchKind::Status(403, _) => format!(
                "{url}：服务器拒绝（403）。这个地址通常需要鉴权 —— 确认它是不是「带用户名密码」的专用链接，或需要特定来源/UA。"
            ),
            FetchKind::Status(404, _) => format!("{url}：地址不存在（404），检查路径是否拼错。"),
            FetchKind::Status(code, body) => {
                let tail: String = body.chars().take(120).collect();
                if tail.trim().is_empty() {
                    format!("{url}：服务器返回 HTTP {code}。")
                } else {
                    format!("{url}：服务器返回 HTTP {code}（{tail}）。")
                }
            }
            FetchKind::TooLarge(limit) => {
                format!("{url}：清单超过 {} MB 上限，换个精简点的源。", limit / 1024 / 1024)
            }
            FetchKind::Transport => format!(
                "{url}：连不上（http 与 https 都试过了）。可能原因：地址只在内网可达 / 端口不通 / 服务端 TLS 配置异常。"
            ),
            FetchKind::Read => format!("{url}：连接建立后读取失败，多半是服务端提前断流。"),
        }
    }
}

fn fetch_text(url: &str, limit: usize) -> Result<String, FetchErr> {
    let resp = match ureq::get(url)
        .timeout(Duration::from_secs(30))
        .set("User-Agent", &user_agent())
        .call()
    {
        Ok(r) => r,
        // 4xx/5xx 在 ureq 里是 Err(Status)：状态码本身有诊断价值，不能当「连接失败」丢掉
        Err(ureq::Error::Status(code, resp)) => {
            let body = resp.into_string().unwrap_or_default();
            return Err(FetchErr {
                kind: FetchKind::Status(code, body),
                // 5xx/408 换协议没意义；403/404 有可能是「另一个协议才对」
                retry_other_scheme: code == 403 || code == 404,
            });
        }
        Err(ureq::Error::Transport(t)) => {
            let msg = t.to_string();
            return Err(FetchErr {
                // TLS 握手失败、连接被重置都属于「可能换协议就好」
                kind: FetchKind::Transport,
                retry_other_scheme: msg.contains("tls")
                    || msg.contains("TLS")
                    || msg.contains("handshake")
                    || msg.contains("corrupt message")
                    || msg.contains("connection"),
            });
        }
    };

    let mut buf = Vec::new();
    if resp
        .into_reader()
        .take(limit as u64 + 1)
        .read_to_end(&mut buf)
        .is_err()
    {
        return Err(FetchErr {
            kind: FetchKind::Read,
            retry_other_scheme: false,
        });
    }
    if buf.len() > limit {
        return Err(FetchErr {
            kind: FetchKind::TooLarge(limit),
            retry_other_scheme: false,
        });
    }
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

fn flip_scheme(url: &str) -> Option<String> {
    if let Some(rest) = url.strip_prefix("https://") {
        Some(format!("http://{rest}"))
    } else {
        url.strip_prefix("http://").map(|rest| format!("https://{rest}"))
    }
}

/// 落盘网页传来的播放列表 / 配置文件。
///
/// 规则**照抄** Swift 版 `Updater.save`（mac-app/Updater.swift:74），不是照意思重写：
///   ① 前端传的是 `playlists/custom-<id>.m3u`，先去掉这个前缀；
///   ② 再取最后一段路径（lastPathComponent）—— 一律摊平成扁平文件名，
///      于是 `../x` 退化成 `x`，写不出 playlists 目录。
///
/// 2026-12-13 事故：移植时把①丢掉、把②改成「带斜杠就拒」，结果**每一次保存自定义源
/// 都报「文件名非法」**（添加源、刷新源、写 sources-local.json 全挂）。安全目标一致，
/// 但「规范化」和「校验」是两回事 —— 校验把合法输入也一起拒了。
pub fn save(file: &str, content: &str, playlists_dir: &Path) -> Result<String, String> {
    let raw = file.trim();
    let raw = raw.strip_prefix("playlists/").unwrap_or(raw);
    // 两种分隔符都算：Windows 侧同一个入口也会被调到
    let name = raw.rsplit(['/', '\\']).next().unwrap_or(raw).trim();
    if name.is_empty() || name == "." || name == ".." {
        return Err("NEMO-SYS-001 文件名非法".into());
    }
    std::fs::create_dir_all(playlists_dir)
        .map_err(|e| format!("NEMO-SYS-011 建订阅源目录失败：{e}"))?;
    let path = playlists_dir.join(name);
    std::fs::write(&path, content).map_err(|e| format!("NEMO-SYS-011 写入订阅源失败：{e}"))?;
    Ok(path.to_string_lossy().into_owned())
}

fn version_segments(v: &str) -> Vec<u64> {
    v.trim_start_matches('v')
        .split(['.', '-', '+'])
        .map(|s| s.parse::<u64>().unwrap_or(0))
        .collect()
}

pub fn is_newer(remote: &str, local: &str) -> bool {
    let (r, l) = (version_segments(remote), version_segments(local));
    let n = r.len().max(l.len());
    for i in 0..n {
        let a = r.get(i).copied().unwrap_or(0);
        let b = l.get(i).copied().unwrap_or(0);
        if a != b {
            return a > b;
        }
    }
    false
}

/// OSS 上 manifest（`latest.json` / `latest-win.json`）的解析结果（只留真被用到的字段；
/// `size`、`version`、`pub_date` 是给人和别的客户端看的，这里不读）。
#[derive(Debug, Clone, PartialEq)]
pub struct Manifest {
    /// 统一带 `v` 前缀（`v2.2.0`）
    pub tag: String,
    pub sha256: String,
    /// P0-5：发布方对 zip 字节的 Ed25519 签名（128 位 hex）。缺了它清单就不成立。
    pub sig: String,
    pub url: String,
    /// 备用下载源（**只收阿里云 OSS 域名**；发版脚本现在写空数组，第三方地址一律丢弃）
    pub mirrors: Vec<String>,
    /// 安装包资产（方案 B）：Windows 新客户端优先走它；旧 manifest 没有这个字段 → None
    pub setup: Option<SetupAsset>,
}

/// manifest `setup` 字段：Windows 安装包（`nemo-{variant}-x64-setup.exe`）。
#[derive(Debug, Clone, PartialEq)]
pub struct SetupAsset {
    pub url: String,
    pub sha256: String,
    /// P0-5：发布方对 setup.exe 字节的 Ed25519 签名（128 位 hex）。没签名就不认这个 setup。
    pub sig: String,
    /// 仅用于展示/校验日志，可为 0（旧脚本没写时）
    pub size: u64,
}

/// 把 `2.2.0` / `v2.2.0` 统一成带 `v` 前缀的写法。
fn normalize_tag(t: &str) -> String {
    let t = t.trim();
    if t.starts_with('v') {
        t.to_string()
    } else {
        format!("v{t}")
    }
}

/// 地址是不是阿里云 OSS 桶下的资源：必须严格以 `OSS_BASE + "/"` 开头
/// （`...aliyuncs.com.evil.example/` 这种前缀伪装不算）。
fn is_oss_asset_url(url: &str) -> bool {
    url.strip_prefix(OSS_BASE)
        .map(|rest| rest.starts_with('/'))
        .unwrap_or(false)
}

/// 解析 manifest，**宁缺毋滥**：缺 tag / sha 不是 64 位 hex / url 不是阿里云 OSS 地址，
/// 一律返回 None —— 调用方据此判定「检查失败」，不再回退任何非 OSS 源。半个 manifest
/// 比没有更糟：sha 是空串时若继续用，就会变成「校验值缺失仍安装」，把 fail-closed 拆了。
pub fn parse_manifest(text: &str) -> Option<Manifest> {
    let v: serde_json::Value = serde_json::from_str(text).ok()?;
    let tag_raw = v.get("tag").and_then(|t| t.as_str())?.trim();
    if tag_raw.is_empty() {
        return None;
    }
    let sha256 = v
        .get("sha256")
        .and_then(|s| s.as_str())
        .unwrap_or("")
        .trim()
        .to_lowercase();
    if sha256.len() != 64 || !sha256.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    // P0-5：签名是清单的必要字段 —— 缺 sig / 不是 128 位 hex 一律当清单不完整（fail-closed）
    let sig = v
        .get("sig")
        .and_then(|s| s.as_str())
        .unwrap_or("")
        .trim()
        .to_lowercase();
    if sig.len() != 128 || !sig.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let url = v.get("url").and_then(|s| s.as_str()).unwrap_or("").trim().to_string();
    if !is_oss_asset_url(&url) {
        return None;
    }
    let mirrors = v
        .get("mirrors")
        .and_then(|m| m.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str())
                .map(|s| s.trim().to_string())
                .filter(|s| is_oss_asset_url(s))
                .collect()
        })
        .unwrap_or_default();
    // setup（安装包）是可选字段：老 manifest 没有它、mac 的 latest.json 也没有它。
    // 字段存在但内容不合格（非 OSS 地址 / sha 不是 64 位 hex）→ 当作没有（None），
    // Windows 退回 zip 换包流程；不因此把整份 manifest 判死，旧客户端才不会跟着遭殃。
    let setup = v.get("setup").and_then(parse_setup_asset);
    Some(Manifest { tag: normalize_tag(tag_raw), sha256, sig, url, mirrors, setup })
}

/// 解析 manifest 的 `setup` 对象；任何一项不合格返回 None（不放松 OSS、sha 与签名的底线）。
/// P0-5 起 `setup` 必须自带 `sig`（对 setup.exe 字节的 Ed25519 签名）—— 没签名就不认它，
/// Windows 退回 zip 换包路径（zip 有自己的 `sig`），绝不装一个没锚点的安装器。
fn parse_setup_asset(v: &serde_json::Value) -> Option<SetupAsset> {
    let sha256 = v
        .get("sha256")
        .and_then(|s| s.as_str())
        .unwrap_or("")
        .trim()
        .to_lowercase();
    if sha256.len() != 64 || !sha256.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let sig = v
        .get("sig")
        .and_then(|s| s.as_str())
        .unwrap_or("")
        .trim()
        .to_lowercase();
    if sig.len() != 128 || !sig.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let url = v.get("url").and_then(|s| s.as_str()).unwrap_or("").trim().to_string();
    if !is_oss_asset_url(&url) {
        return None;
    }
    let size = v.get("size").and_then(|n| n.as_u64()).unwrap_or(0);
    Some(SetupAsset { url, sha256, sig, size })
}

/// 拉 OSS 上的 manifest。**8 秒总超时**：挂了不能把「检查更新」拖成 30 秒，
/// 超时直接报检查失败（不再回退 GitHub）。
fn fetch_manifest() -> Result<Manifest, String> {
    let resp = ureq::get(&manifest_url())
        .timeout(Duration::from_secs(8))
        .set("User-Agent", &user_agent())
        .call()
        .map_err(|e| format!("NEMO-UPD-501 拉取清单失败：{e}"))?;
    let text = resp
        .into_string()
        .map_err(|e| format!("NEMO-UPD-501 读清单响应失败：{e}"))?;
    parse_manifest(&text).ok_or_else(|| format!("NEMO-UPD-502 {} 内容不完整", manifest_name()))
}

/// 本平台资产的 OSS 地址：macOS `nemo-{variant}-arm64.zip`，Windows `nemo-{variant}-x64.zip`。
fn oss_zip_url(variant: &str, tag: &str) -> String {
    let arch = if cfg!(windows) { "x64" } else { "arm64" };
    format!("{OSS_BASE}/releases/{tag}/nemo-{variant}-{arch}.zip")
}

/// 安装包资产的 OSS 地址：`nemo-{variant}-{arch}-setup.exe`（与 `dist/` 里 CI 产物同名）。
fn oss_setup_url(variant: &str, tag: &str) -> String {
    let arch = if cfg!(windows) { "x64" } else { "arm64" };
    format!("{OSS_BASE}/releases/{tag}/nemo-{variant}-{arch}-setup.exe")
}

/// 安装包候选源（去重，**仅阿里云 OSS**）：按本机变体拼出的地址 + manifest 给的 setup.url。
fn setup_candidates(variant: &str, tag: &str, primary: &str) -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    let mut push = |u: String| {
        if is_oss_asset_url(&u) && !v.contains(&u) {
            v.push(u);
        }
    };
    push(oss_setup_url(variant, tag));
    push(primary.to_string());
    v
}

/// 安装包候选源（去重，**仅阿里云 OSS**）：第一个永远是按本机变体拼出的 OSS 地址，
/// 其余来自 manifest 的 `url`/`mirrors` 或前端缓存的 `primary` —— 但只有 OSS 域名下的
/// 地址才收，第三方地址一律丢弃，防止「OSS 一出问题就悄悄退回慢速源」。
fn update_candidates(variant: &str, tag: &str, primary: &str, mirrors: &[String]) -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    let mut push = |u: String| {
        if is_oss_asset_url(&u) && !v.contains(&u) {
            v.push(u);
        }
    };
    push(oss_zip_url(variant, tag));
    push(primary.to_string());
    for m in mirrors {
        push(m.clone());
    }
    v
}

/// 查最新版本；没有更新返回 Ok(None)。
///
/// **只读阿里云 OSS 上的 manifest**（Windows 为 `latest-win.json`）：读不到 / 解析不了
/// 就返回 Err（界面显示「检查失败」），不再回退 GitHub HEAD / api.github.com。
/// manifest 能解析就以它为准（说没更新就是 None）。
pub fn check(local_version: &str) -> Result<Option<serde_json::Value>, String> {
    let m = fetch_manifest().map_err(|e| {
        let (code, event) = if e.contains(manifest_name()) {
            ("NEMO-UPD-502", "upd.manifest.invalid")
        } else {
            ("NEMO-UPD-501", "upd.check.failed")
        };
        crate::log::warn_code(code, event, format!("检查更新失败：{e}"))
            .subsystem(crate::log::Subsystem::Upd)
            .emit();
        format!("更新源（阿里云 OSS）不可用：{e}")
    })?;
    if !is_newer(&m.tag, local_version) {
        return Ok(None);
    }
    Ok(Some(json!({
        "tag": m.tag,
        "zipURL": m.url,
        "version": m.tag.trim_start_matches('v'),
        "sha256": m.sha256,
    })))
}

/// `codesign --verify --deep --strict <app>`（与 Swift 版 `Updater.swift::verifySignature` 同参）。
///
/// 为什么哈希之外还要这一道：`.sha256` 挡的是**传输**污染，挡不住解包后 / 落盘后被改的包。
/// adhoc 签名下它只证「包内自洽」（Swift 版注释已说明），但「解包出来的东西不是当初签名的那份」
/// 正是在这一步暴露。失败时把 codesign 的末行原文带出来——它通常直接指出是哪个文件不匹配。
#[cfg(target_os = "macos")]
fn verify_signature(app: &Path) -> Result<(), String> {
    let out = std::process::Command::new("/usr/bin/codesign")
        .args(["--verify", "--deep", "--strict"])
        .arg(app)
        .output()
        .map_err(|_| {
            let msg = "无法调用 codesign，已中止安装。".to_string();
            crate::log::error("NEMO-UPD-505", "upd.signature.invalid", msg.clone())
                .subsystem(crate::log::Subsystem::Upd)
                .emit();
            msg
        })?;
    if out.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&out.stderr);
    let detail = stderr
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .map(|l| l.trim().to_string())
        .unwrap_or_else(|| format!("codesign 退出码 {}", out.status.code().unwrap_or(-1)));
    let msg = format!(
        "安装包签名校验未通过，已中止安装（{detail}）。请到 Releases 页面手动下载安装包"
    );
    crate::log::error("NEMO-UPD-505", "upd.signature.invalid", msg.clone())
        .subsystem(crate::log::Subsystem::Upd)
        .emit();
    Err(msg)
}

/// 非 macOS：没有 codesign，签名为空操作（Windows 的包体自洽由解包清单与 sha256 兜底）。
#[cfg(not(target_os = "macos"))]
fn verify_signature(_app: &Path) -> Result<(), String> {
    Ok(())
}

/// macOS：系统 `shasum -a 256`，**只取第一列**（64 位哈希）。
///
/// 绝不能对整个输出过滤 hex 字符再取末 64 位：`shasum -a 256 <path>` 的第二列是文件路径，
/// 路径里的 a-f / 0-9 也会被算进去，结果就会错位（v2.1.4 实测：包本身完全正确，却因
/// TMPDIR 路径里夹着若干 hex 字符而算出另一个值，每次安装都报「校验值不一致」）。
#[cfg(target_os = "macos")]
fn sha256_of(path: &Path) -> Result<String, String> {
    let out = std::process::Command::new("shasum")
        .args(["-a", "256"])
        .arg(path)
        .output()
        .map_err(|e| format!("NEMO-UPD-504 无法计算校验值：{e}"))?;
    if !out.status.success() {
        return Err("NEMO-UPD-504 无法计算校验值（shasum 执行失败）".into());
    }
    let text = String::from_utf8_lossy(&out.stdout).to_lowercase();
    let first = text.split_whitespace().next().unwrap_or("");
    if first.len() != 64 || !first.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err("NEMO-UPD-504 无法计算校验值（shasum 输出异常）".into());
    }
    Ok(first.to_string())
}

/// Windows：系统自带 `certutil -hashfile <file> SHA256`，不引 sha2 crate。
/// 重试 3 次：刚下完的安装包可能正被安全软件实时扫描锁住（真机首次尝试 certutil
/// 退出码非 0，几百毫秒后重试就正常），一次失败不该让整轮更新作废。
#[cfg(windows)]
fn sha256_of(path: &Path) -> Result<String, String> {
    let mut last = String::new();
    for attempt in 1..=3 {
        if attempt > 1 {
            std::thread::sleep(Duration::from_millis(400));
        }
        match sha256_of_once(path) {
            Ok(h) => return Ok(h),
            Err(e) => last = e,
        }
    }
    Err(last)
}

#[cfg(windows)]
fn sha256_of_once(path: &Path) -> Result<String, String> {
    let out = std::process::Command::new("certutil")
        .args(["-hashfile"])
        .arg(path)
        .args(["SHA256"])
        .output()
        .map_err(|e| format!("无法运行 certutil 计算校验值：{e}"))?;
    if !out.status.success() {
        return Err(format!(
            "无法计算校验值（certutil 执行失败 code={:?} stderr={}）",
            out.status.code(),
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    let text = String::from_utf8_lossy(&out.stdout);
    for line in text.lines() {
        // 只认「整行除空格外全是 16 进制」的那一行：certutil 把 64 位哈希按空格分组
        // （两行 32+32 或一行 64），首行 `SHA256 hash of <路径>:` 里的 a-f/0-9 不算数。
        let trimmed = line.trim();
        if !trimmed
            .chars()
            .all(|c| c.is_ascii_hexdigit() || c.is_whitespace())
        {
            continue;
        }
        let hex: String = trimmed.chars().filter(|c| c.is_ascii_hexdigit()).collect();
        if hex.len() == 64 {
            return Ok(hex.to_lowercase());
        }
    }
    Err(format!(
        "无法计算校验值（certutil 输出异常：{}）",
        text.lines().next().unwrap_or("").trim()
    ))
}

/// 下载/续传用的 agent：**不设总超时**，只有连接 10s + 空闲读 30s（ureq 的 `timeout_read`
/// 落到 socket 读超时：每次 read 必须在这段时间内返回数据）。
///
/// 为什么不用 `.timeout(300s)` 总超时：包体几十 MB 要在 300 秒内下完，平均得 ≥136 KB/s，
/// 慢一点就是「下到 90% 整包作废重来」。现在慢但还在动的连接可以一直下完，只有真正卡死
/// （30 秒一个字节都不来）才断开续传。
fn download_agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(10))
        .timeout_read(Duration::from_secs(30))
        .timeout_write(Duration::from_secs(30))
        .build()
}

/// 从 `Content-Range` 抠总长：`bytes 100-999/1000` → `Some(1000)`；`bytes 0-99/*` → None。
fn content_range_total(v: &str) -> Option<i64> {
    let (_, total) = v.rsplit_once('/')?;
    total.trim().parse::<i64>().ok().filter(|n| *n > 0)
}

/// 下载失败分两类：值得续传重试的（断流、超时、5xx），和「这个源就没有」的（403/404，
/// 换源比原样重试有意义）。
struct DlErr {
    msg: String,
    retryable: bool,
}

impl DlErr {
    fn retry(msg: impl Into<String>) -> Self {
        Self { msg: msg.into(), retryable: true }
    }
    fn fatal(msg: impl Into<String>) -> Self {
        Self { msg: msg.into(), retryable: false }
    }
}

fn dl_err_from_ureq(e: ureq::Error) -> DlErr {
    match e {
        ureq::Error::Status(code, _) => {
            // 408 超时 / 429 限流 / 5xx 可以再试；其余 4xx（403/404…）说明这个源上没有，换源
            let retryable = code == 408 || code == 429 || code >= 500;
            DlErr { msg: format!("HTTP {code}"), retryable }
        }
        ureq::Error::Transport(t) => DlErr::retry(format!("连接失败：{t}")),
    }
}

/// 单次 HTTP 下载（带断点续传）。`dest` 已有 N 字节就发 `Range: bytes=N-`：
///   - 206 → 追加到已有字节后面（总长从 Content-Range 拿）；
///   - 200 → 服务端不认 Range（或本来就没残片），清空从头写；
///   - 416 → 残片比远端对象还长 / 范围非法：删掉残片，下次从头下。
/// 返回 Err 时 `dest` **保留已下完的部分**，下一次调用接着续，不重下已下的字节。
fn download_once(
    agent: &ureq::Agent,
    url: &str,
    dest: &Path,
    on_progress: &mut dyn FnMut(i64, i64),
) -> Result<(), DlErr> {
    let have = std::fs::metadata(dest).map(|m| m.len()).unwrap_or(0);
    let mut req = agent.get(url).set("User-Agent", &user_agent());
    if have > 0 {
        req = req.set("Range", &format!("bytes={have}-"));
    }
    let resp = match req.call() {
        Ok(r) => r,
        Err(ureq::Error::Status(416, _)) if have > 0 => {
            let _ = std::fs::remove_file(dest);
            return Err(DlErr::retry("HTTP 416（续传范围无效），下次从头下载"));
        }
        Err(e) => return Err(dl_err_from_ureq(e)),
    };
    let status = resp.status();
    let clen: Option<i64> = resp.header("Content-Length").and_then(|s| s.parse().ok());
    let (mut file, mut done, total): (std::fs::File, i64, i64) = if status == 206 && have > 0 {
        let total = resp
            .header("Content-Range")
            .and_then(content_range_total)
            .or_else(|| clen.map(|c| have as i64 + c))
            .unwrap_or(-1);
        let f = std::fs::OpenOptions::new()
            .append(true)
            .open(dest)
            .map_err(|e| DlErr::fatal(e.to_string()))?;
        (f, have as i64, total)
    } else {
        let f = std::fs::File::create(dest).map_err(|e| DlErr::fatal(e.to_string()))?;
        (f, 0, clen.unwrap_or(-1))
    };
    on_progress(done, total);
    let mut reader = resp.into_reader();
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let n = match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) => return Err(DlErr::retry(format!("读取中断（已下 {done} 字节）：{e}"))),
        };
        file.write_all(&buf[..n]).map_err(|e| DlErr::fatal(e.to_string()))?;
        done += n as i64;
        on_progress(done, total);
    }
    file.flush().map_err(|e| DlErr::fatal(e.to_string()))?;
    // 服务端给了总长但连接提前闭合：算失败，交给外层续传。不能当「下完了」送去校验 ——
    // 那只会得到一句「校验不一致」，把可恢复的断流误报成包被改写。
    if total > 0 && done < total {
        return Err(DlErr::retry(format!("连接提前断开（{done}/{total} 字节）")));
    }
    Ok(())
}

/// 从单个源下载到 `dest`，边下边回报进度（`total < 0` 表示服务端没给 Content-Length，
/// 此时界面只能显示已下量）。
///
/// 可恢复的失败（断流 / 超时 / 5xx）自动**从断点续传**，最多 `ATTEMPTS_PER_SOURCE` 次；
/// 不可恢复的（403/404 等）立刻返回，让 `install` 换下一个源。
fn download_from_source(
    agent: &ureq::Agent,
    url: &str,
    dest: &Path,
    mut on_progress: impl FnMut(i64, i64),
) -> Result<(), String> {
    let mut last = String::new();
    for attempt in 1..=ATTEMPTS_PER_SOURCE {
        if attempt > 1 {
            std::thread::sleep(Duration::from_millis(800));
        }
        match download_once(agent, url, dest, &mut on_progress) {
            Ok(()) => return Ok(()),
            Err(e) if !e.retryable => return Err(e.msg),
            Err(e) => last = e.msg,
        }
    }
    Err(format!("NEMO-UPD-503 {last}（已尝试 {ATTEMPTS_PER_SOURCE} 次）"))
}

/// 下载 + 校验（Windows zip 回退与 macOS 共用）：候选只走阿里云 OSS，逐个试；
/// 一个候选下不下来或校验不过就换下一个，全部失败才报错（错误带最后那个候选的原因）。
///
/// P0-5：每个候选要过 **sha256（完整性）+ Ed25519 签名（来源，对 zip 原始字节）** 两道才算数。
fn download_verified(
    zip_url: &str,
    manifest: &Manifest,
    zip: &Path,
    on_progress: &mut dyn FnMut(&'static str, i64, i64),
) -> Result<(), String> {
    let candidates = update_candidates(variant(), &manifest.tag, zip_url, &manifest.mirrors);
    let agent = download_agent();

    let mut verified = false;
    let mut last_err = String::new();
    for url in &candidates {
        // 换源清掉残片：不同源的字节不拼在一起（哪怕校验最后会兜住）
        let _ = std::fs::remove_file(zip);
        on_progress("download", 0, -1);
        if let Err(e) =
            download_from_source(&agent, url, zip, |d, t| on_progress("download", d, t))
        {
            last_err = format!("{url}：{e}");
            continue;
        }
        // 校验一：sha256（完整性）—— 期望值只认签名清单里的（不再拉 .sha256 旁路）
        let expected = manifest.sha256.clone();
        let actual = sha256_of(zip)?;
        if expected != actual {
            last_err = format!(
                "{url}：安装包校验值不一致（期望 {}…，实得 {}…）",
                &expected[..16],
                &actual[..16]
            );
            continue;
        }
        // 校验二（P0-5）：用内嵌公钥离线验签（对 zip 原始字节）
        let bytes = std::fs::read(zip).map_err(|e| format!("读取安装包失败：{e}"))?;
        if let Err(e) = verify_package_signature(&bytes, &manifest.sig, UPDATE_PUBKEY_HEX) {
            last_err = format!("{url}：{e}");
            continue;
        }
        verified = true;
        break;
    }
    if !verified {
        let msg = format!("NEMO-UPD-503 安装包下载或验签失败（仅阿里云 OSS 源）：{last_err}");
        crate::log::error("NEMO-UPD-503", "upd.download.failed", msg.clone())
            .subsystem(crate::log::Subsystem::Upd)
            .emit();
        return Err(msg);
    }
    Ok(())
}

/// P0-5：安装前必须有「签名清单」（含 sig），fail-closed：
///   · 拉不到 / 解析不了 / 没有合法 sig → 拒绝安装（不再退回只看 `.sha256`；
///     包和 .sha256 都在同一个桶里，没有签名锚点等于没校验）；
///   · 清单版本与请求安装的版本不一致 → 拒绝安装。
fn manifest_for_install(tag: &str) -> Result<Manifest, String> {
    let manifest = fetch_manifest().map_err(|e| {
        let msg = format!(
            "无法获取更新签名清单（{}）：{e}。已拒绝安装，可到发布页手动下载",
            manifest_name()
        );
        crate::log::error("NEMO-UPD-502", "upd.manifest.unavailable", msg.clone())
            .subsystem(crate::log::Subsystem::Upd)
            .emit();
        msg
    })?;
    if manifest.tag != tag {
        return Err(format!(
            "更新清单版本（{}）与请求安装的版本（{tag}）不一致，已拒绝安装",
            manifest.tag
        ));
    }
    Ok(manifest)
}

/// 下载 + 校验 + 解包 + 写换包脚本并退出应用。
///
/// 换包必须离开本进程做：正在运行的 `.app` / `nemo.exe` 都不能自己替换自己。
///   · macOS：与 Swift 版 `swapScript` 同构（codesign / ditto / `/bin/sh` 换包脚本：
///     等父进程退出 → 备份旧包 → 换入 → 健康检查 → 重启 → 失败回滚）；
///   · Windows：`install_windows`（manifest 带签名的 `setup` 走方案 B 安装器静默更新；
///     否则 zip 换包：下载 → 校验/验签 → `tar.exe` 解包 → `cmd.exe` 换包脚本）。
pub fn install(
    info: &serde_json::Value,
    on_progress: impl FnMut(&'static str, i64, i64),
) -> Result<(), String> {
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = (info, on_progress);
        Err("当前平台不支持应用内更新（请手动下载新版安装包）".into())
    }
    #[cfg(any(target_os = "macos", windows))]
    {
        let mut on_progress = on_progress;
        let tag_raw = info.get("tag").and_then(|v| v.as_str()).ok_or_else(|| {
            let msg = "缺少 tag";
            crate::log::warn_code("NEMO-UPD-506", "upd.install.missing_info", msg)
                .subsystem(crate::log::Subsystem::Upd)
                .emit();
            msg
        })?;
        let zip_url = info.get("zipURL").and_then(|v| v.as_str()).ok_or_else(|| {
            let msg = "缺少 zipURL";
            crate::log::warn_code("NEMO-UPD-506", "upd.install.missing_info", msg)
                .subsystem(crate::log::Subsystem::Upd)
                .emit();
            msg
        })?;
        let tag = normalize_tag(tag_raw);
        #[cfg(windows)]
        {
            install_windows(&tag, zip_url, &mut on_progress)
        }
        #[cfg(target_os = "macos")]
        {
            install_macos(&tag, zip_url, &mut on_progress)
        }
    }
}

/// Windows 自更新入口（方案 B）：manifest 里带签名的 `setup` 就走安装包静默安装，
/// 否则退回老的 zip 换包流程（`install_windows_legacy`）。
///
/// 为什么由 Rust 重新读 manifest 决定走哪条路、而不是信前端传来的字段：
/// 前端发过来的 `{tag, url}` 是 Swift 时代的契约（mac 还在用），不该为 Windows
/// 改那套字段；而且 manifest 是唯一可信来源（setup 的 sha256 与签名都在里面）。
#[cfg(windows)]
fn install_windows(
    tag: &str,
    zip_url: &str,
    on_progress: &mut dyn FnMut(&'static str, i64, i64),
) -> Result<(), String> {
    // P0-5：签名清单 fail-closed —— 拉不到 / 版本不符直接拒绝安装。
    let manifest = manifest_for_install(tag)?;
    if let Some(setup) = manifest.setup.clone() {
        return install_windows_setup(tag, &setup, on_progress);
    }
    install_windows_legacy(tag, zip_url, &manifest, on_progress)
}

/// 方案 B：下载安装包 → 校验 + 验签 → 交给脱离进程的脚本静默跑一遍安装器 → 自动重启。
///
/// 为什么不像旧流程那样自己换文件：文件、版本号（注册表 DisplayVersion）、快捷方式、
/// Uninstall 键、从单用户切到所有用户时的旧安装清理……这些规则已经全在安装器里了，
/// 应用内更新再实现一遍就是第二套真相 —— 换包方式永远写不对版本号，而「所有用户」
/// 安装下的文件替换还得自己申请 UAC。统一交给 setup.exe（静默）后只剩两件事：
/// 下载校验、等本进程退出后以正确范围运行安装器并重启。
#[cfg(windows)]
fn install_windows_setup(
    tag: &str,
    setup: &SetupAsset,
    on_progress: &mut dyn FnMut(&'static str, i64, i64),
) -> Result<(), String> {
    use std::os::windows::process::CommandExt;

    let cur_exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let install_dir = cur_exe
        .parent()
        .ok_or("取不到安装目录")?
        .to_path_buf();
    let exe_path = cur_exe.clone();
    let local = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .ok_or("系统没有 LOCALAPPDATA，无法更新")?;
    let update_root = local.join("Nemo").join("update");
    let ver = tag.trim_start_matches('v');
    let tmp = update_root.join(format!("v{ver}"));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).map_err(|e| format!("创建更新目录失败：{e}"))?;
    let setup_exe = tmp.join("setup.exe");

    on_progress("download", 0, -1);
    if let Err(e) = download_verified_setup(tag, setup, &setup_exe, on_progress) {
        let _ = std::fs::remove_dir_all(&tmp);
        return Err(e);
    }

    // 等本进程退出的「锁文件」：以 share_mode(0)（不共享）打开 —— 本进程还活着时脚本的
    // `del` 必定共享冲突失败，进程一退出内核释放句柄，`del` 立刻成功。句柄要活到进程
    // 退出，所以挂进静态里不 drop（见 update_cmd 里为什么不用 tasklist 管道轮询）。
    let lock_path = tmp.join("wait.lock");
    let lock = {
        use std::os::windows::fs::OpenOptionsExt;
        std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .share_mode(0)
            .open(&lock_path)
            .map_err(|e| format!("创建等待锁文件失败：{e}"))?
    };
    let _ = UPD_WAIT_LOCK.set(lock);

    on_progress("install", 0, -1);
    // 安装范围：看注册表里哪个卸载项正好指向本安装目录（HKLM=所有用户 / HKCU=仅我）；
    // 都指不到时按目录可写性兜底（Program Files 不可写 → 所有用户）。
    let all_users = install_dir_is_all(&install_dir);
    let script = update_cmd(all_users);
    let script_path = update_root.join(format!("update-v{ver}.cmd"));
    // 上次更新留下的脚本（脚本正在跑时删不掉自己，装完会留在 update 根目录）在这里顺手清掉
    if let Ok(rd) = std::fs::read_dir(&update_root) {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().to_string();
            if n.starts_with("update-v") && n.ends_with(".cmd") {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
    std::fs::write(&script_path, script).map_err(|e| format!("写更新脚本失败：{e}"))?;
    // 路径全部走环境变量（脚本纯 ASCII，见 update_cmd 的说明）。
    let envs = update_cmd_env(&setup_exe, &install_dir, &exe_path, &tmp, &lock_path);
    // DETACHED_PROCESS 0x8 | CREATE_NEW_PROCESS_GROUP 0x200：不继承本进程控制台，
    // 本进程退出也不会把它带走（脚本里有 :wait 等本进程真正退出）。
    // 标准句柄一律接 NUL：脚本里会拉起图形界面进程，不能让它攥着本进程的管道。
    std::process::Command::new("cmd.exe")
        .raw_arg(format!("/C \"\"{}\"\"", script_path.display()))
        .envs(envs)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .creation_flags(0x0000_0008 | 0x0000_0200)
        .spawn()
        .map_err(|e| format!("拉起更新脚本失败：{e}"))?;
    Ok(())
}

/// 下载 + 校验安装包（仅 OSS 候选；校验不过 / 验签不过 / 清单缺失都拒绝）。
/// P0-5：sha256 对上之后还要用内嵌公钥验 `setup.sig`（签的是 setup.exe 原始字节）。
#[cfg(windows)]
fn download_verified_setup(
    tag: &str,
    setup: &SetupAsset,
    dest: &Path,
    on_progress: &mut dyn FnMut(&'static str, i64, i64),
) -> Result<(), String> {
    let candidates = setup_candidates(variant(), tag, &setup.url);
    let agent = download_agent();
    let mut verified = false;
    let mut last_err = String::new();
    for url in &candidates {
        // 换源清掉残片：不同源的字节不拼在一起
        let _ = std::fs::remove_file(dest);
        on_progress("download", 0, -1);
        if let Err(e) = download_from_source(&agent, url, dest, |d, t| on_progress("download", d, t))
        {
            last_err = format!("{url}：{e}");
            continue;
        }
        let expected = setup.sha256.clone();
        let actual = sha256_of(dest)?;
        if expected != actual {
            last_err = format!(
                "{url}：安装包校验值不一致（期望 {}…，实得 {}…）",
                &expected[..16],
                &actual[..16]
            );
            continue;
        }
        // P0-5：用内嵌公钥离线验签（对 setup.exe 原始字节）
        let bytes = std::fs::read(dest).map_err(|e| format!("读取安装包失败：{e}"))?;
        if let Err(e) = verify_package_signature(&bytes, &setup.sig, UPDATE_PUBKEY_HEX) {
            last_err = format!("{url}：{e}");
            continue;
        }
        verified = true;
        break;
    }
    if !verified {
        let msg = format!("NEMO-UPD-503 安装包下载或验签失败（仅阿里云 OSS 源）：{last_err}");
        crate::log::error("NEMO-UPD-503", "upd.download.failed", msg.clone())
            .subsystem(crate::log::Subsystem::Upd)
            .emit();
        return Err(msg);
    }
    Ok(())
}

/// 卸载项路径按安装目录归一：去引号、去尾分隔符、小写（Windows 路径大小写不敏感）。
fn norm_dir(s: &str) -> String {
    let s = s.trim().trim_matches('"');
    s.trim_end_matches(['\\', '/']).to_lowercase()
}

/// 从 UninstallString（`"C:\...\uninstall.exe"`）取父目录并归一；空/非法返回空串。
fn uninstall_dir_norm(s: &str) -> String {
    let s = s.trim().trim_matches('"');
    match Path::new(s).parent() {
        Some(p) => norm_dir(&p.to_string_lossy()),
        None => String::new(),
    }
}

/// 范围判定（纯函数，单测钉住）：
///   1. HKLM 卸载项的 UninstallString 指向本目录 → 所有用户（all）；
///   2. HKCU 卸载项指向本目录 → 仅我（user）；
///   3. 两个都指不到（安装被挪过 / 注册表缺失）→ 目录不可写当 all，否则 user。
fn scope_is_all_for(
    hklm_uninstall: Option<&str>,
    hkcu_uninstall: Option<&str>,
    install_dir: &Path,
    dir_writable: bool,
) -> bool {
    let want = norm_dir(&install_dir.to_string_lossy());
    if let Some(s) = hklm_uninstall {
        if !s.trim().is_empty() && uninstall_dir_norm(s) == want {
            return true;
        }
    }
    if let Some(s) = hkcu_uninstall {
        if !s.trim().is_empty() && uninstall_dir_norm(s) == want {
            return false;
        }
    }
    !dir_writable
}

/// 读注册表字符串值（64 位视图；安装器 SetContext 里已 SetRegView 64，同一份视图）。
#[cfg(windows)]
fn reg_read_sz(
    hive: windows_sys::Win32::System::Registry::HKEY,
    subkey: &str,
    value: &str,
) -> Option<String> {
    use windows_sys::Win32::System::Registry::{RegGetValueW, RRF_RT_REG_SZ};
    let sub: Vec<u16> = subkey.encode_utf16().chain(std::iter::once(0)).collect();
    let val: Vec<u16> = value.encode_utf16().chain(std::iter::once(0)).collect();
    let mut buf = vec![0u16; 1024];
    let mut len = (buf.len() * 2) as u32;
    let rc = unsafe {
        RegGetValueW(
            hive,
            sub.as_ptr(),
            val.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buf.as_mut_ptr() as *mut _,
            &mut len,
        )
    };
    if rc != 0 {
        return None;
    }
    let n = (len as usize / 2).saturating_sub(1); // 去掉结尾 NUL
    buf.truncate(n.min(buf.len()));
    Some(String::from_utf16_lossy(&buf))
}

/// 当前安装是不是「所有用户」范围（HKLM 卸载项名字与安装器 `UNINSTKEY` 一致）。
#[cfg(windows)]
fn install_dir_is_all(install_dir: &Path) -> bool {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    const UNINST_SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\小丑鱼";
    let hklm = reg_read_sz(HKEY_LOCAL_MACHINE, UNINST_SUBKEY, "UninstallString");
    let hkcu = reg_read_sz(HKEY_CURRENT_USER, UNINST_SUBKEY, "UninstallString");
    scope_is_all_for(hklm.as_deref(), hkcu.as_deref(), install_dir, dir_writable(install_dir))
}

/// 更新脚本用**环境变量**拿路径（`spawn` 时通过 `Command::env` 传入，见 `update_cmd_env`）。
///
/// 为什么不再把路径直接写进 .cmd：安装目录 `%LOCALAPPDATA%\小丑鱼` 含中文，配 `chcp 65001`
/// 时 cmd.exe 读完含多字节字符的行后文件指针会多走「每汉字 2 字节」，把**下一行的行首**
/// 吃掉 —— 实测 `start "" "…\小丑鱼\nemo.exe"` 被读成 `"" "…\nemo.exe"`，静默安装成功了
/// 但自动重启悄悄失效（用户名带中文时连 `tmp`/`exe` 这种原本纯 ASCII 的行也会中招）。
/// 环境变量走进程环境块的 UTF-16 通道，批处理文本里一个非 ASCII 字节都没有，既不需要
/// chcp 也永远碰不到这个指针 bug；脚本里只剩 ASCII，任何代码页下解码结果都一样。
const UPD_ENV_SETUP: &str = "NEMO_UPD_SETUP";
const UPD_ENV_DIR: &str = "NEMO_UPD_DIR";
const UPD_ENV_EXE: &str = "NEMO_UPD_EXE";
const UPD_ENV_TMP: &str = "NEMO_UPD_TMP";
/// 等本进程退出的「锁文件」路径（见 install_windows_setup 里创建它的说明）。
const UPD_ENV_LOCK: &str = "NEMO_UPD_LOCK";

/// 持有等待锁的句柄：进程退出前不能 drop（一旦 drop 共享锁就没了，脚本会抢跑）。
#[cfg(windows)]
static UPD_WAIT_LOCK: std::sync::OnceLock<std::fs::File> = std::sync::OnceLock::new();

/// 脚本要读的五个路径（单测钉住取值）。
#[cfg(windows)]
fn update_cmd_env(
    setup: &Path,
    dir: &Path,
    exe: &Path,
    tmp: &Path,
    lock: &Path,
) -> Vec<(&'static str, std::ffi::OsString)> {
    vec![
        (UPD_ENV_SETUP, setup.as_os_str().to_os_string()),
        (UPD_ENV_DIR, dir.as_os_str().to_os_string()),
        (UPD_ENV_EXE, exe.as_os_str().to_os_string()),
        (UPD_ENV_TMP, tmp.as_os_str().to_os_string()),
        (UPD_ENV_LOCK, lock.as_os_str().to_os_string()),
    ]
}

/// 生成方案 B 的更新脚本（纯函数，单测钉住关键行）：
///   等本进程退出 → 静默运行安装包（`/D=` 放最后且**不能带引号**，NSIS 规定）→
///   无论安装成功还是失败（比如 UAC 被拒、安装器报错）都把 `nemo.exe` 拉起来，
///   不让用户面对「窗口关了、软件没了」。
///
/// **怎么等本进程退出**：用 `del` 试探一个「不共享」的锁文件（`%NEMO_UPD_LOCK%`，
/// 本进程以 share_mode(0) 打开并一直持有）。本进程活着时 `del` 必定共享冲突失败，
/// `if exist` 为真继续等；进程一退出内核释放句柄，`del` 立刻成功，`if exist` 为假继续往下。
///
/// 为什么**不用**以前的 `tasklist /FI "PID eq …" | findstr` 轮询：在**没有控制台**的
/// cmd 里（应用是 GUI 子系统，脚本又以 DETACHED_PROCESS 拉起，真机上就是这个形态）
/// 这条管道会永久卡死——tasklist 先退出、findstr 死等管道 EOF，脚本停在 :wait 再也不动，
/// 静默安装和自动重启都不会发生（2026-12-20 真机走 OSS 更新时实测）。带控制台的终端里
/// 反而正常，所以之前的单测与手测都漏过了。现在的等待只用 cmd 内建命令，不拉任何子进程、
/// 不开管道、不依赖 PATH。
///
/// 重启用 `start "" "%NEMO_UPD_EXE%"` 由这个**普通权限**的 cmd 拉起：安装在 all 范围时
/// 安装器是提权跑完的，这里天然降权，不会把应用以管理员身份拉起来。
///
/// 三条收尾命令写成**同一行**（`&` 串联）：安装器/`start`/`rd` 之间不再有「下一行」可被
/// 指针错位吃掉；批处理里 cmd 会等 GUI 程序（setup.exe）退出才继续执行 `start`，
/// 所以 `rd` 删临时目录时安装器已经跑完了。
#[cfg(windows)]
fn update_cmd(all_users: bool) -> String {
    let all = if all_users { " /ALLUSERS" } else { "" };
    format!(
        "@echo off\r\n\
         :wait\r\n\
         del /f /q \"%{env_lock}%\" >nul 2>nul\r\n\
         if exist \"%{env_lock}%\" goto wait\r\n\
         \"%{env_setup}%\" /S /UPDATE{all} /D=%{env_dir}% & start \"\" \"%{env_exe}%\" & rd /s /q \"%{env_tmp}%\" >nul 2>nul\r\n",
        all = all,
        env_lock = UPD_ENV_LOCK,
        env_setup = UPD_ENV_SETUP,
        env_dir = UPD_ENV_DIR,
        env_exe = UPD_ENV_EXE,
        env_tmp = UPD_ENV_TMP,
    )
}

/// Windows 旧自更新（保留作回退）：从阿里云 OSS 下载 `nemo-{full|lite}-x64.zip` → 校验 →
/// `tar.exe` 解包 → 写一个替换脚本（等本进程退出后 robocopy 覆盖安装目录、删临时目录、重启）。
///
/// 为什么换包必须离开本进程：正在运行的 exe / mpv-2.dll 被系统锁着不能覆盖，
/// 只能由一个外部 `cmd.exe` 在进程退出后动手（与 macOS 的 swap.sh 同一个思路）。
/// 包内布局与 `scripts/package-windows.ps1` 打出的 `dist\nemo-full-x64.zip` 一致：
/// 根目录下 `nemo.exe`、`mpv-2.dll`、`LICENSE-NONCOMMERCIAL.md`、`licenses/GPL-2.0.txt`、`web/`（以及运行库 DLL）。
#[cfg(windows)]
fn install_windows_legacy(
    tag: &str,
    zip_url: &str,
    manifest: &Manifest,
    on_progress: &mut dyn FnMut(&'static str, i64, i64),
) -> Result<(), String> {
    use std::os::windows::process::CommandExt;

    let cur_exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let install_dir = cur_exe
        .parent()
        .ok_or("取不到安装目录")?
        .to_path_buf();
    let exe_name = cur_exe
        .file_name()
        .ok_or("取不到当前 exe 名")?
        .to_string_lossy()
        .to_string();
    let local = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .ok_or("系统没有 LOCALAPPDATA，无法更新")?;
    let update_root = local.join("Nemo").join("update");
    let tmp = update_root.join(format!("v{}", tag.trim_start_matches('v')));
    let _ = std::fs::remove_dir_all(&tmp);
    let pkg = tmp.join("pkg");
    std::fs::create_dir_all(&pkg).map_err(|e| format!("创建更新目录失败：{e}"))?;
    let zip = tmp.join("nemo.zip");

    on_progress("download", 0, -1);
    if let Err(e) = download_verified(zip_url, manifest, &zip, on_progress) {
        let _ = std::fs::remove_dir_all(&tmp);
        return Err(e);
    }

    on_progress("unzip", 0, -1);
    // 解包：系统自带的 bsdtar（System32\tar.exe）能解 zip，不依赖外部工具
    let status = std::process::Command::new(tar_exe())
        .arg("-xf")
        .arg(&zip)
        .arg("-C")
        .arg(&pkg)
        .status()
        .map_err(|e| format!("无法调用 tar.exe 解包：{e}"))?;
    if !status.success() {
        let _ = std::fs::remove_dir_all(&tmp);
        return Err("解包失败（tar.exe 退出码非 0）".into());
    }
    // 解包自检：包里得有 exe 与网页资源，缺一样都当坏包
    let has_web = pkg.join("web").join("index.html").is_file();
    let new_exe = pkg.join(&exe_name);
    let pkg_exe = if new_exe.is_file() {
        new_exe
    } else if pkg.join("nemo.exe").is_file() {
        pkg.join("nemo.exe")
    } else {
        let _ = std::fs::remove_dir_all(&tmp);
        return Err("更新包里找不到主程序 exe，已中止".into());
    };
    if !has_web {
        let _ = std::fs::remove_dir_all(&tmp);
        return Err("更新包里缺少 web/index.html，已中止".into());
    }

    on_progress("swap", 0, -1);
    let pid = std::process::id();
    // A machine-wide install ("all users on this PC", C:\Program Files\NemoTV)
    // is read-only for the unelevated app: the swap script has to run with an
    // administrator token (one UAC prompt) or robocopy fails with access denied
    // and the update silently does nothing.  The script then restarts Nemo via
    // explorer.exe so the app comes back at normal (non-admin) rights.
    let elevated = !dir_writable(&install_dir);
    let script = swap_cmd(pid, &pkg, &install_dir, &pkg_exe, &exe_name, &tmp, elevated);
    let script_path = update_root.join(format!("apply-v{}.cmd", tag.trim_start_matches('v')));
    std::fs::write(&script_path, script).map_err(|e| format!("写替换脚本失败：{e}"))?;
    if elevated {
        return launch_elevated(&script_path);
    }
    // DETACHED_PROCESS 0x8 | CREATE_NEW_PROCESS_GROUP 0x200：不继承本进程控制台，
    // 本进程退出也不会把它带走。
    std::process::Command::new("cmd.exe")
        .raw_arg(format!("/C \"\"{}\"\"", script_path.display()))
        .creation_flags(0x0000_0008 | 0x0000_0200)
        .spawn()
        .map_err(|e| format!("拉起替换脚本失败：{e}"))?;
    Ok(())
}

/// 目录对当前用户是否可写：新建一个探针文件再删掉（比只看 ACL 可靠，也能识别
/// 只读介质 / 受保护目录）。更新前用它判断要不要提权换包。
#[cfg(windows)]
fn dir_writable(dir: &Path) -> bool {
    let probe = dir.join(format!(".nemo-write-probe-{}", std::process::id()));
    match std::fs::OpenOptions::new().write(true).create_new(true).open(&probe) {
        Ok(_) => {
            let _ = std::fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

/// 通过 UAC 以管理员身份运行换包脚本（`ShellExecuteW` + `"runas"`，隐藏控制台窗口）。
/// 用户点「否」/ 没授权时返回可操作的错误，而不是静默失败。
#[cfg(windows)]
fn launch_elevated(script: &Path) -> Result<(), String> {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;

    let cmd = std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
        .join("System32")
        .join("cmd.exe");
    let verb: Vec<u16> = "runas\0".encode_utf16().collect();
    let file: Vec<u16> = cmd.to_string_lossy().encode_utf16().chain(std::iter::once(0)).collect();
    let params: Vec<u16> = format!("/C \"\"{}\"\"", script.display())
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    // SW_HIDE = 0：提权的 cmd 不弹黑框
    let r = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            params.as_ptr(),
            std::ptr::null(),
            0,
        )
    };
    if r as isize > 32 {
        Ok(())
    } else {
        Err(
            "更新需要管理员权限（当前安装在受保护目录，例如 C:\\Program Files\\NemoTV）。\
             刚才没有获得授权，更新已取消：请重新点更新并在系统提示里选「是」，\
             或到发布页手动下载安装包。"
                .into(),
        )
    }
}

#[cfg(windows)]
fn tar_exe() -> PathBuf {
    let root = std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    let p = root.join("System32").join("tar.exe");
    if p.is_file() {
        p
    } else {
        PathBuf::from("tar.exe")
    }
}

/// 生成替换脚本（纯函数，单测钉住关键行）。逐行注释见 `install_windows`。
/// `elevated = true`：脚本以管理员身份运行（所有用户安装，目录在 Program Files），
/// 重启新 exe 走 `explorer.exe`（由普通权限的桌面 shell 拉起，避免应用以管理员身份运行）。
#[cfg(windows)]
fn swap_cmd(
    pid: u32,
    pkg: &Path,
    dir: &Path,
    pkg_exe: &Path,
    exe_name: &str,
    tmp: &Path,
    elevated: bool,
) -> String {
    let relaunch = if elevated {
        format!("explorer.exe \"{exe}\"", exe = dir.join(exe_name).display())
    } else {
        format!("start \"\" \"{exe}\"", exe = dir.join(exe_name).display())
    };
    format!(
        "@echo off\r\n\
         chcp 65001 >nul\r\n\
         :wait\r\n\
         \"%SystemRoot%\\System32\\tasklist.exe\" /FI \"PID eq {pid}\" /NH 2>nul | \"%SystemRoot%\\System32\\findstr.exe\" /C:\"{pid}\" >nul\r\n\
         if not errorlevel 1 (\r\n\
         \x20 ping -n 1 -w 400 127.0.0.1 >nul\r\n\
         \x20 goto wait\r\n\
         )\r\n\
         robocopy \"{pkg}\" \"{dir}\" /E /IS /IT /NFL /NDL /NJH /NJS /NP >nul\r\n\
         if errorlevel 8 xcopy \"{pkg}\\*\" \"{dir}\\\" /E /Y /I >nul\r\n\
         if not exist \"{exe}\" copy /Y \"{src}\" \"{exe}\" >nul\r\n\
         rd /s /q \"{tmp}\" >nul 2>nul\r\n\
         {relaunch}\r\n",
        pkg = pkg.display(),
        dir = dir.display(),
        exe = dir.join(exe_name).display(),
        src = pkg_exe.display(),
        tmp = tmp.display(),
        relaunch = relaunch,
    )
}

/// macOS 自更新：OSS 下载 + 校验 → ditto 解包 → codesign 校验 → 换包脚本。
#[cfg(target_os = "macos")]
fn install_macos(
    tag: &str,
    zip_url: &str,
    on_progress: &mut dyn FnMut(&'static str, i64, i64),
) -> Result<(), String> {
    // P0-5：签名清单 fail-closed（拉不到 / 版本不符直接拒绝安装）
    let manifest = manifest_for_install(tag)?;
    let tmp = std::env::temp_dir().join(format!("nemo-update-{tag}"));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).map_err(|e| format!("NEMO-SYS-011 建升级临时目录失败：{e}"))?;
    let zip = tmp.join("app.zip");

    on_progress("download", 0, -1);
    if let Err(e) = download_verified(zip_url, &manifest, &zip, on_progress) {
        let _ = std::fs::remove_dir_all(&tmp);
        return Err(e);
    }

    on_progress("unzip", 0, -1);
    // 解包：macOS 用 ditto（保住符号链接与权限位），其它平台退到 unzip
    let status = std::process::Command::new("ditto").args(["-x", "-k"]).arg(&zip).arg(&tmp).status();
    status.map_err(|e| e.to_string())?.success().then_some(()).ok_or("解包失败")?;

    let new_app = find_app_bundle(&tmp).ok_or("解包后找不到 .app")?;
    // 解包后、换包前：包体自洽校验（Swift 版在同一步做 codesign --verify）。
    // 失败清掉临时目录——别把未通过校验的解包产物留在盘上。
    if let Err(e) = verify_signature(&new_app) {
        let _ = std::fs::remove_dir_all(&tmp);
        return Err(e);
    }
    let cur = current_app_bundle().ok_or("不在 .app 里运行，无法自更新")?;

    on_progress("swap", 0, -1);
    let script = swap_script(&cur, &new_app);
    let script_path = tmp.join("swap.sh");
    std::fs::write(&script_path, script).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&script_path, std::fs::Permissions::from_mode(0o755));
    }
    std::process::Command::new("/bin/sh")
        .arg(&script_path)
        .spawn()
        .map_err(|e| e.to_string())?;

    // 交给脚本，进程退出由调用方（main）负责
    Ok(())
}

fn find_app_bundle(dir: &Path) -> Option<PathBuf> {
    let rd = std::fs::read_dir(dir).ok()?;
    for e in rd.flatten() {
        let p = e.path();
        if p.extension().and_then(|s| s.to_str()) == Some("app") {
            return Some(p);
        }
        if p.is_dir() {
            if let Some(found) = find_app_bundle(&p) {
                return Some(found);
            }
        }
    }
    None
}

fn current_app_bundle() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    // .../Foo.app/Contents/MacOS/foo → 上溯三级
    let mut p = exe.as_path();
    for _ in 0..3 {
        p = p.parent()?;
    }
    if p.extension().and_then(|s| s.to_str()) == Some("app") {
        Some(p.to_path_buf())
    } else {
        None
    }
}

fn swap_script(cur: &Path, new: &Path) -> String {
    // 落点取「旧包所在目录 + 新包的 .app 名」：改名后旧用户机器上仍是旧名 .app
    // （摸鱼台.app，更早是 开台直播.app），新包是 小丑鱼.app。若照旧 `cp -R new cur`，内容换新了但
    // 名字永远卡在旧名上；改为换到新名字，旧包进备份，失败按原路径回滚。
    // 落点用「/」手拼而不是 Path::join：这脚本只给 macOS 的 /bin/sh 用，在 Windows 上编译/跑单测时
    // Path::join 会拼出反斜杠，把脚本内容改坏；手拼保证任何宿主上生成的脚本文本一致。
    let dest = match (cur.parent(), new.file_name()) {
        (Some(parent), Some(name)) => {
            PathBuf::from(format!("{}/{}", parent.display(), name.to_string_lossy()))
        }
        _ => cur.to_path_buf(),
    };
    let cur = cur.display();
    let new = new.display();
    let dest = dest.display();
    // 等待 → 备份 → 换入 → 拉起 → **等健康标记**（P0-5）→ 失败自动回滚。
    //
    // 为什么要等健康标记而不是 `open` 完就算成功：新包可能一启动就崩（缺动态库、
    // 架构不对、启动期 panic）。以前那种情况脚本已经退出了，留下的是一台打不开的
    // 应用 + 一份永远用不上的 `app-backup.app`。现在新包启动后必须由**页面真的跑起来**
    // （垫片打到 /__shell 信标 → main.rs 写 `update-healthy`）才算成功；
    // 45 秒内没等到就杀掉新进程、找回旧包、重新打开。
    format!(
        r#"#!/bin/sh
set -e
PID={pid}
while kill -0 "$PID" 2>/dev/null; do sleep 0.2; done
DATA="$HOME/Library/Application Support/top.wusi321.nemo"
BACKUP="$DATA/app-backup.app"
HEALTHY="$DATA/update-healthy"
mkdir -p "$(dirname "$BACKUP")"
rm -rf "$BACKUP"
if [ -d "{cur}" ]; then mv "{cur}" "$BACKUP"; fi
if ! cp -R "{new}" "{dest}"; then
  rm -rf "{dest}"
  [ -d "$BACKUP" ] && mv "$BACKUP" "{cur}"
  exit 1
fi
xattr -dr com.apple.quarantine "{dest}" 2>/dev/null || true
rm -f "$HEALTHY"
open "{dest}"
# 健康检查（P0-5）：新包 45 秒内没写出 update-healthy → 判启动失败，回滚旧包
i=0
while [ $i -lt 90 ]; do
  if [ -f "$HEALTHY" ]; then rm -f "$HEALTHY"; exit 0; fi
  sleep 0.5
  i=$((i + 1))
done
pkill -f "{dest}/Contents/MacOS/" 2>/dev/null || true
sleep 1
rm -rf "{dest}"
if [ -d "$BACKUP" ]; then mv "$BACKUP" "{cur}"; fi
open "{cur}"
exit 1
"#,
        pid = std::process::id(),
        cur = cur,
        new = new,
        dest = dest
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 换包脚本落点：同名替换原地换；改名迁移（摸鱼台.app → 小丑鱼.app，更早的 开台直播.app 同理）时
    /// 旧包进备份、新包放到新名字路径并在新路径启动。
    #[test]
    fn swap_script_handles_renamed_bundle() {
        let cur = Path::new("/Applications/摸鱼台.app");
        let new = Path::new("/tmp/nemo-update-v2.1.0/小丑鱼.app");
        let s = swap_script(cur, new);
        assert!(s.contains("mkdir -p \"$(dirname \"$BACKUP\")\""), "{s}");
        assert!(s.contains("mv \"/Applications/摸鱼台.app\" \"$BACKUP\""), "{s}");
        assert!(
            s.contains("cp -R \"/tmp/nemo-update-v2.1.0/小丑鱼.app\" \"/Applications/小丑鱼.app\""),
            "{s}"
        );
        // 主路径：新包换到新名字并拉起
        let open_new = s.find("open \"/Applications/小丑鱼.app\"").expect("应拉起新包");
        // P0-5：回滚路径重新打开旧名（必须排在新包之后 —— 是新包健康检查失败才走）
        let open_old = s.find("open \"/Applications/摸鱼台.app\"").expect("回滚应重开旧包");
        assert!(open_new < open_old, "拉起新包必须在回滚之前：{s}");
        // 健康等待 + 回滚三件套都在
        assert!(s.contains("update-healthy"), "{s}");
        assert!(s.contains("pkill -f"), "{s}");
        assert!(
            s.contains("if [ -d \"$BACKUP\" ]; then mv \"$BACKUP\" \"/Applications/摸鱼台.app\"; fi"),
            "{s}"
        );

        let same = swap_script(
            Path::new("/Applications/小丑鱼.app"),
            Path::new("/tmp/nemo-update-v2.1.0/小丑鱼.app"),
        );
        assert!(
            same.contains("cp -R \"/tmp/nemo-update-v2.1.0/小丑鱼.app\" \"/Applications/小丑鱼.app\""),
            "{same}"
        );
    }

    /// P0-5：内嵌公钥本身格式合法；验签正例（现场生成密钥对）/ 反例（改字节、改签名、换钥匙）。
    #[test]
    fn signature_verify_roundtrip_and_reject_tamper() {
        // 内嵌公钥必须是 32 字节 hex
        let embedded = hex_decode(UPDATE_PUBKEY_HEX).expect("内嵌公钥应为合法 hex");
        assert_eq!(embedded.len(), 32);

        // ring 现场生成一对 Ed25519 钥匙（测试专用，与内嵌公钥无关）
        use ring::signature::KeyPair;
        let rng = ring::rand::SystemRandom::new();
        let pkcs8 = ring::signature::Ed25519KeyPair::generate_pkcs8(&rng).unwrap();
        let kp = ring::signature::Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).unwrap();
        let pk_hex: String = kp.public_key().as_ref().iter().map(|b| format!("{b:02x}")).collect();
        let msg = b"nemo update payload v2.2.0";
        let sig_hex: String = kp.sign(msg).as_ref().iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(sig_hex.len(), 128);

        assert!(verify_package_signature(msg, &sig_hex, &pk_hex).is_ok());
        // 内容被改 → 拒
        assert!(verify_package_signature(b"nemo update payload v2.2.1", &sig_hex, &pk_hex).is_err());
        // 签名被改 → 拒
        let mut bad = sig_hex.clone();
        let flipped = if bad.starts_with('0') { '1' } else { '0' };
        bad.replace_range(0..1, &flipped.to_string());
        assert!(verify_package_signature(msg, &bad, &pk_hex).is_err());
        // 换成另一把钥匙的公钥（内嵌公钥）→ 拒
        assert!(verify_package_signature(msg, &sig_hex, UPDATE_PUBKEY_HEX).is_err());
        // 畸形输入不 panic
        assert!(verify_package_signature(msg, "zz", &pk_hex).is_err());
        assert!(verify_package_signature(msg, &sig_hex, "00").is_err());
    }

    /// 真实发布私钥（与内嵌公钥配对、openssl 生成的 Ed25519）对固定消息的签名必须被内嵌公钥接受
    /// —— 证明「外部工具签名 → 客户端内嵌公钥验签」这条链是通的（Ed25519 是确定性签名，
    /// 发布脚本用 Python cryptography 签出的也是同一套 RFC 8032 字节）。
    #[test]
    fn embedded_pubkey_accepts_real_release_signature() {
        let msg = b"nemo-update-signing-selftest-v1";
        let sig = "26ec33c241f9555effe50527a5846c6fc3b0a04962e13c9dcb00e3b5f206b5e8\
                   74879ef450ef0279eede928ad7c34a1f073810ee1993e5abb85d68d3e4838d0f";
        assert!(verify_package_signature(msg, sig, UPDATE_PUBKEY_HEX).is_ok());
        assert!(verify_package_signature(b"tampered", sig, UPDATE_PUBKEY_HEX).is_err());
    }

    #[test]
    fn version_compare() {
        assert!(is_newer("v1.9.11", "1.9.10"));
        assert!(is_newer("v1.10.0", "1.9.99"));
        assert!(!is_newer("v1.9.10", "1.9.10"));
        // 本地自建版本更高时不能判成需要更新（否则会降级覆盖）
        assert!(!is_newer("v1.9.9", "1.9.10"));
        assert!(!is_newer("v1.9", "1.9.0"));
    }

    /// 网页真正发过来的三种写法都必须落得下去 —— 这是用户点「添加源」时走的那条路。
    #[test]
    fn save_accepts_the_payloads_the_web_actually_sends() {
        let dir = std::env::temp_dir().join("nemo-test-save-ok");
        let _ = std::fs::remove_dir_all(&dir);
        // 添加自定义源：带前缀、带 id
        assert!(save("playlists/custom-l3f9a.m3u", "#EXTM3U\n", &dir).is_ok());
        // 自定义源元数据
        assert!(save("playlists/sources-local.json", "[]", &dir).is_ok());
        // 配置快照
        assert!(save("user-prefs.json", "{}", &dir).is_ok());
        for f in ["custom-l3f9a.m3u", "sources-local.json", "user-prefs.json"] {
            assert!(dir.join(f).exists(), "没写出来：{f}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 路径穿越要「摊平」而不是「报错」：与 Swift 的 lastPathComponent 一致，
    /// 安全目标（写不出 playlists 目录）不变，但合法输入不会被误伤。
    #[test]
    fn save_flattens_traversal_instead_of_rejecting() {
        let dir = std::env::temp_dir().join("nemo-test-save-flat");
        let _ = std::fs::remove_dir_all(&dir);
        let p = save("../etc/passwd", "x", &dir).expect("应摊平成 passwd");
        assert_eq!(
            std::path::Path::new(&p).parent().and_then(|d| d.file_name()),
            dir.file_name(),
            "写到了 playlists 目录之外：{p}"
        );
        assert!(dir.join("passwd").exists());
        // 只给目录本身 / 空串 才算非法
        assert!(save("", "x", &dir).is_err());
        assert!(save("..", "x", &dir).is_err());
        assert!(save("playlists/", "x", &dir).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 协议双向回退：只能换 scheme，不能动主机与路径。
    #[test]
    fn flip_scheme_swaps_only_the_protocol() {
        assert_eq!(
            flip_scheme("http://a.example/b.m3u?x=1").as_deref(),
            Some("https://a.example/b.m3u?x=1")
        );
        assert_eq!(
            flip_scheme("https://a.example/b.m3u?x=1").as_deref(),
            Some("http://a.example/b.m3u?x=1")
        );
        // 非 http(s) 一律不动：rtmp/udp 换协议没有意义
        assert_eq!(flip_scheme("rtmp://a.example/live"), None);
        assert_eq!(flip_scheme("/ysp/cctv1.m3u8"), None);
    }

    /// manifest 解析：好的认、残的拒。**半个 manifest 必须当成不存在**——
    /// 否则「sha 为空」会被当成「没填校验值」继续装，把 fail-closed 拆了。
    #[test]
    fn manifest_parse_is_strict() {
        let sha = "a".repeat(64);
        let sig = "c".repeat(128);
        let oss_base = OSS_BASE;
        let good = format!(
            r#"{{
              "tag": "v2.2.0", "version": "2.2.0", "sha256": "{sha}", "sig": "{sig}", "size": 123,
              "url": "{oss_base}/releases/v2.2.0/nemo-full-x64.zip",
              "mirrors": ["https://github.com/XiaoluD/Nemo/releases/download/v2.2.0/nemo-full-x64.zip", "{oss_base}/releases/v2.2.0/nemo-full-arm64.zip", "http://insecure.example/x.zip"]
            }}"#
        );
        let m = parse_manifest(&good).expect("合法 manifest 必须能解析");
        assert_eq!(m.tag, "v2.2.0");
        assert_eq!(m.sha256, sha);
        assert_eq!(m.sig, sig);
        assert!(m.url.contains("/releases/v2.2.0/nemo-full-x64.zip"));
        // mirrors 只留阿里云 OSS 域名下的地址（GitHub / http 一律丢掉）
        assert_eq!(
            m.mirrors,
            vec![format!("{oss_base}/releases/v2.2.0/nemo-full-arm64.zip")],
            "非 OSS 的 mirror 必须被丢掉：{:?}",
            m.mirrors
        );

        // tag 没写 v 前缀 → 统一补上
        let no_v = good.replace("\"tag\": \"v2.2.0\"", "\"tag\": \"2.2.0\"");
        assert_eq!(parse_manifest(&no_v).unwrap().tag, "v2.2.0");

        // 以下全都不合格 → None（调用方判定「检查失败」，不回退任何非 OSS 源）
        let good_oss_url = format!("{oss_base}/releases/v2.2.0/nemo-full-x64.zip");
        for (why, bad) in [
            ("不是 JSON", "not json".to_string()),
            ("缺 tag", good.replace("\"tag\": \"v2.2.0\",", "")),
            ("sha 截短", good.replace(&sha, &sha[..32])),
            ("sha 非 hex", good.replace(&sha, &"g".repeat(64))),
            ("url 非 https", good.replace("https://xiaochouyu", "http://xiaochouyu")),
            (
                "url 是 GitHub",
                good.replace(&good_oss_url, "https://github.com/XiaoluD/Nemo/releases/download/v2.2.0/nemo-full-x64.zip"),
            ),
            (
                "url 是 OSS 前缀伪装域",
                good.replace(&good_oss_url, &format!("{oss_base}.evil.example/releases/v2.2.0/nemo-full-x64.zip")),
            ),
            ("缺 url", good.replace(&format!("\"url\": \"{good_oss_url}\","), "")),
            // P0-5：缺签名 / 签名长度不对 / 非 hex 一律当清单不成立
            ("缺 sig", good.replace(&format!("\"sig\": \"{sig}\", "), "")),
            ("sig 截短", good.replace(&sig, &sig[..64])),
            ("sig 非 hex", good.replace(&sig, &"z".repeat(128))),
        ] {
            assert!(parse_manifest(&bad).is_none(), "{why} 的 manifest 不该被接受");
        }
    }

    /// 候选源只保留阿里云 OSS：前端缓存的 GitHub 地址、manifest 里的第三方 mirror 全部丢弃，
    /// 重复地址只留一个。
    #[test]
    fn update_candidates_only_keep_oss_sources() {
        let oss = oss_zip_url("full", "v2.2.0");
        let oss_lite = oss_zip_url("lite", "v2.2.0");
        let gh = "https://github.com/XiaoluD/Nemo/releases/download/v2.2.0/nemo-full-x64.zip".to_string();
        assert!(is_oss_asset_url(&oss), "{oss}");

        // 正常情况：候选就是 OSS 自身，不重复
        assert_eq!(update_candidates("full", "v2.2.0", &oss, &[]), vec![oss.clone()]);
        // 前端还传着旧 GitHub 地址：不收，只剩 OSS
        assert_eq!(update_candidates("full", "v2.2.0", &gh, &[gh.clone()]), vec![oss.clone()]);
        // OSS 域名下的其它路径（比如另一变体）收，但去重；GH / 伪装的 mirror 不收
        let mirrors = vec![
            "https://m.example/x.zip".to_string(),
            gh.clone(),
            oss_lite.clone(),
            format!("{OSS_BASE}.evil.example/x.zip"),
        ];
        assert_eq!(
            update_candidates("full", "v2.2.0", &oss, &mirrors),
            vec![oss.clone(), oss_lite.clone()]
        );
        // 无论传什么进去，候选里都不许出现非 OSS 地址
        for u in update_candidates("full", "v2.2.0", &gh, &mirrors) {
            assert!(is_oss_asset_url(&u), "混进了非 OSS 源：{u}");
        }
    }

    /// Windows 的资产名固定是 x64、manifest 固定是 latest-win.json（不是 mac 的 arm64 / latest.json）。
    #[cfg(windows)]
    #[test]
    fn windows_asset_and_manifest_are_platform_specific() {
        assert!(oss_zip_url("full", "v2.1.4").ends_with("/releases/v2.1.4/nemo-full-x64.zip"));
        assert!(manifest_url().ends_with("/latest-win.json"));
        assert!(is_oss_asset_url(&manifest_url()));
    }

    /// manifest 的 `setup`（安装包资产）：合法（含 P0-5 签名）就解析出来；内容不合格只丢 setup，
    /// 不影响整份 manifest（旧客户端与 zip 回退路径不能被它拖死）。
    #[test]
    fn manifest_parses_optional_setup_asset() {
        let zip_sha = "a".repeat(64);
        let zip_sig = "e".repeat(128);
        let setup_sha = "c".repeat(64);
        let setup_sig = "f".repeat(128);
        let oss_base = OSS_BASE;
        let base = format!(
            r#"{{
              "tag": "v2.1.5", "sha256": "{zip_sha}", "sig": "{zip_sig}",
              "url": "{oss_base}/releases/v2.1.5/nemo-full-x64.zip", "mirrors": [],
              "setup": {{ "url": "{oss_base}/releases/v2.1.5/nemo-full-x64-setup.exe", "sha256": "{setup_sha}", "sig": "{setup_sig}", "size": 47874758 }}
            }}"#
        );
        let m = parse_manifest(&base).expect("带 setup 的 manifest 必须能解析");
        let s = m.setup.clone().expect("setup 必须被解析出来");
        assert_eq!(s.sha256, setup_sha);
        assert_eq!(s.sig, setup_sig);
        assert_eq!(s.size, 47874758);
        assert!(s.url.ends_with("/releases/v2.1.5/nemo-full-x64-setup.exe"));
        // 顶层 zip 字段不被 setup 顶掉（旧客户端只读这些）
        assert_eq!(m.sha256, zip_sha);
        assert_eq!(m.sig, zip_sig);
        assert!(m.url.ends_with("/releases/v2.1.5/nemo-full-x64.zip"));

        // 没有 setup（mac 的 latest.json / zip-only manifest）→ 正常解析、setup=None
        let no_setup = format!(
            r#"{{"tag":"v2.1.5","sha256":"{zip_sha}","sig":"{zip_sig}","url":"{oss_base}/releases/v2.1.5/nemo-full-x64.zip","mirrors":[]}}"#
        );
        assert!(parse_manifest(&no_setup).unwrap().setup.is_none());

        // setup 各项不合格（含 P0-5：缺 setup 签名 / 签名非法）→ 只丢 setup，manifest 仍然可用
        //（Windows 退回 zip 换包路径，zip 自己有 sig，同样必须验签）
        for bad_setup in [
            format!(r#"{{"url":"{oss_base}/x-setup.exe","sha256":"{}","sig":"{setup_sig}"}}"#, "d".repeat(32)),
            format!(r#"{{"url":"https://github.com/XiaoluD/Nemo/releases/download/v2.1.5/nemo-full-x64-setup.exe","sha256":"{setup_sha}","sig":"{setup_sig}"}}"#),
            format!(r#"{{"url":"{oss_base}.evil.example/x-setup.exe","sha256":"{setup_sha}","sig":"{setup_sig}"}}"#),
            format!(r#"{{"sha256":"{setup_sha}","sig":"{setup_sig}"}}"#),
            format!(r#"{{"url":"{oss_base}/releases/v2.1.5/nemo-full-x64-setup.exe","sha256":"{setup_sha}"}}"#),
            format!(r#"{{"url":"{oss_base}/releases/v2.1.5/nemo-full-x64-setup.exe","sha256":"{setup_sha}","sig":"{}"}}"#, "f".repeat(64)),
            format!(r#"{{"url":"{oss_base}/releases/v2.1.5/nemo-full-x64-setup.exe","sha256":"{setup_sha}","sig":"{}"}}"#, "z".repeat(128)),
        ] {
            let txt = format!(
                r#"{{"tag":"v2.1.5","sha256":"{zip_sha}","sig":"{zip_sig}","url":"{oss_base}/releases/v2.1.5/nemo-full-x64.zip","setup":{bad_setup}}}"#
            );
            let parsed = parse_manifest(&txt).unwrap_or_else(|| panic!("manifest 不该被 setup 拖死：{bad_setup}"));
            assert!(parsed.setup.is_none(), "不合格的 setup 不该被接受：{bad_setup}");
            assert_eq!(parsed.tag, "v2.1.5");
        }
    }

    /// 安装包候选源与 zip 一样只认阿里云 OSS、去重。
    #[test]
    fn setup_candidates_only_keep_oss_sources() {
        let oss = oss_setup_url("full", "v2.1.5");
        assert!(oss.ends_with("/releases/v2.1.5/nemo-full-x64-setup.exe"), "{oss}");
        assert!(is_oss_asset_url(&oss));
        let gh = "https://github.com/XiaoluD/Nemo/releases/download/v2.1.5/nemo-full-x64-setup.exe".to_string();
        assert_eq!(setup_candidates("full", "v2.1.5", &oss), vec![oss.clone()]);
        assert_eq!(setup_candidates("full", "v2.1.5", &gh), vec![oss.clone()]);
        for u in setup_candidates("full", "v2.1.5", &gh) {
            assert!(is_oss_asset_url(&u), "混进了非 OSS 源：{u}");
        }
    }

    /// 安装范围判定：HKLM 卸载项指向本目录 = 所有用户；HKCU 指向本目录 = 仅我；
    /// 都指不到才看目录可写性。路径大小写/引号/尾斜杠不影响判断。
    #[test]
    fn scope_detection_matches_registry_entries() {
        let all_dir = Path::new(r"C:\Program Files\NemoTV");
        let user_dir = Path::new(r"C:\Users\u\AppData\Local\小丑鱼");

        // HKLM 指向 Program Files\NemoTV → all（哪怕当前令牌碰巧能写）
        assert!(scope_is_all_for(
            Some(r#""C:\Program Files\NemoTV\uninstall.exe""#),
            None,
            all_dir,
            true
        ));
        // 仅 HKCU 指向本目录 → user（哪怕目录不可写，比如用户自选的受保护目录）
        assert!(!scope_is_all_for(
            None,
            Some(r#""C:\Users\u\AppData\Local\小丑鱼\uninstall.exe""#),
            user_dir,
            false
        ));
        // 所有用户装在用户可写的自定义目录：HKLM 说了算 → 仍走 /ALLUSERS
        let custom = Path::new(r"D:\Apps\Nemo");
        assert!(scope_is_all_for(
            Some(r#""D:\Apps\Nemo\uninstall.exe""#),
            None,
            custom,
            true
        ));
        // 大小写 / 斜杠 / 双引号不敏感
        assert!(scope_is_all_for(
            Some(r#""c:\program files\nemotv\uninstall.exe""#),
            None,
            Path::new(r"C:\Program Files\NemoTV\"),
            true
        ));
        // HKLM 指向别处（残留键）而 HKCU 指向本目录 → user
        assert!(!scope_is_all_for(
            Some(r#""C:\Program Files\NemoTV\uninstall.exe""#),
            Some(r#""C:\Users\u\AppData\Local\小丑鱼\uninstall.exe""#),
            user_dir,
            true
        ));
        // 都指不到 → 目录不可写当 all，可写当 user
        assert!(scope_is_all_for(None, None, Path::new(r"C:\Somewhere"), false));
        assert!(!scope_is_all_for(None, None, Path::new(r"C:\Somewhere"), true));
    }

    /// 方案 B 的更新脚本：等进程退出（锁文件试探）→ 静默跑安装器（/D= 放最后且**不带引号**）→
    /// 拉起 nemo.exe → 清理临时目录；all 范围带 /ALLUSERS。
    /// 脚本必须**纯 ASCII**（路径走环境变量）：含中文的行 + chcp 65001 会让 cmd 吃掉
    /// 下一行行首（实测把 `start ""` 吃成 `""`，自动重启静默失效）。
    /// 等待也**不能再碰 tasklist|findstr 管道**：无控制台的 cmd 里它会永久卡死。
    #[cfg(windows)]
    #[test]
    fn update_cmd_runs_setup_silently_and_restarts() {
        let user = update_cmd(false);
        assert!(user.starts_with("@echo off\r\n"), "批处理要 CRLF：{user}");
        assert!(user.is_ascii(), "脚本必须纯 ASCII：{user}");
        assert!(!user.contains("chcp"), "纯 ASCII 脚本不需要 chcp：{user}");
        assert!(
            user.contains("del /f /q \"%NEMO_UPD_LOCK%\" >nul 2>nul\r\nif exist \"%NEMO_UPD_LOCK%\" goto wait\r\n"),
            "等待段必须是锁文件试探（del + if exist）：{user}"
        );
        assert!(!user.contains("tasklist"), "不能再靠 tasklist 轮询：{user}");
        assert!(!user.contains("findstr"), "不能再靠 findstr 轮询：{user}");
        assert!(!user.contains('|'), "脚本里不能有管道（无控制台 cmd 里会挂死）：{user}");
        assert!(user.contains(":wait\r\n"), "要有等待标签：{user}");
        assert!(
            user.contains(r#""%NEMO_UPD_SETUP%" /S /UPDATE /D=%NEMO_UPD_DIR%"#),
            "单用户：静默更新、/D= 必须是最后一个参数且不带引号：{user}"
        );
        assert!(!user.contains("/ALLUSERS"), "单用户不该带 /ALLUSERS：{user}");
        assert!(user.contains(r#"start "" "%NEMO_UPD_EXE%""#), "装完要自动重启：{user}");
        assert!(user.contains(r#"rd /s /q "%NEMO_UPD_TMP%""#), "应清理临时目录：{user}");
        assert!(!user.contains(" /R"), "重启交给脚本 start，不依赖安装器的 /R：{user}");
        // 安装 / 重启 / 清理必须在同一行末尾：中间不能再有「下一行」被指针错位吃掉
        let tail = user.lines().last().unwrap_or("");
        assert!(
            tail.contains(
                r#""%NEMO_UPD_SETUP%" /S /UPDATE /D=%NEMO_UPD_DIR% & start "" "%NEMO_UPD_EXE%" & rd /s /q "%NEMO_UPD_TMP%" >nul 2>nul"#
            ),
            "收尾三步必须同行用 & 串联：{tail}"
        );

        let all = update_cmd(true);
        assert!(
            all.contains(r#""%NEMO_UPD_SETUP%" /S /UPDATE /ALLUSERS /D=%NEMO_UPD_DIR%"#),
            "所有用户：带 /ALLUSERS（安装器自己弹 UAC），/D= 仍放最后且不带引号：{all}"
        );
        assert!(
            all.contains(r#"start "" "%NEMO_UPD_EXE%""#),
            "安装器提权跑完后由普通权限的脚本重启（降权）：{all}"
        );

        // 环境变量 = 传入的五个路径（含中文的安装目录原样保留）
        let envs = update_cmd_env(
            Path::new(r"C:/Users/u/AppData/Local/Nemo/update/v2.1.5/setup.exe"),
            Path::new(r"C:/Users/u/AppData/Local/小丑鱼"),
            Path::new(r"C:/Users/u/AppData/Local/小丑鱼/nemo.exe"),
            Path::new(r"C:/Users/u/AppData/Local/Nemo/update/v2.1.5"),
            Path::new(r"C:/Users/u/AppData/Local/Nemo/update/v2.1.5/wait.lock"),
        );
        let get = |k: &str| {
            envs.iter()
                .find(|(n, _)| *n == k)
                .map(|(_, v)| v.to_string_lossy().to_string())
                .unwrap_or_default()
        };
        assert_eq!(get("NEMO_UPD_SETUP"), r"C:/Users/u/AppData/Local/Nemo/update/v2.1.5/setup.exe");
        assert_eq!(get("NEMO_UPD_DIR"), r"C:/Users/u/AppData/Local/小丑鱼");
        assert_eq!(get("NEMO_UPD_EXE"), r"C:/Users/u/AppData/Local/小丑鱼/nemo.exe");
        assert_eq!(get("NEMO_UPD_TMP"), r"C:/Users/u/AppData/Local/Nemo/update/v2.1.5");
        assert_eq!(get("NEMO_UPD_LOCK"), r"C:/Users/u/AppData/Local/Nemo/update/v2.1.5/wait.lock");
    }

    /// 回归（2026-12-20 真机抓到）：**无控制台**（DETACHED_PROCESS，真机脚本就是这样被拉起的）
    /// 的 cmd 里，「不共享锁文件 + del 试探」的等待循环必须能一直等到锁释放后继续往下走。
    /// 旧的 tasklist|findstr 管道版本在这个条件下会永久卡死（本测试会超时失败）。
    #[cfg(windows)]
    #[test]
    fn wait_loop_works_in_detached_consoleless_cmd() {
        use std::os::windows::fs::OpenOptionsExt;
        use std::os::windows::process::CommandExt;
        let dir = std::env::temp_dir().join("nemo-wait-lock-test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let lock_path = dir.join("wait.lock");
        let marker = dir.join("done.flag");
        let script = dir.join("wait.cmd");
        let lock = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .share_mode(0)
            .open(&lock_path)
            .unwrap();
        std::fs::write(
            &script,
            format!(
                "@echo off\r\n:wait\r\ndel /f /q \"{}\" >nul 2>nul\r\nif exist \"{}\" goto wait\r\necho ok >\"{}\"\r\n",
                lock_path.display(),
                lock_path.display(),
                marker.display()
            ),
        )
        .unwrap();
        let mut child = std::process::Command::new("cmd.exe")
            .raw_arg(format!("/C \"{}\"", script.display()))
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .creation_flags(0x0000_0008 | 0x0000_0200)
            .spawn()
            .unwrap();
        // 锁还握着：脚本必须停在等待里，不能往下走
        std::thread::sleep(std::time::Duration::from_millis(700));
        let early = marker.exists();
        drop(lock); // 「本进程退出」
        let mut done = false;
        for _ in 0..75 {
            if marker.exists() {
                done = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
        let _ = child.kill();
        let _ = child.wait();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(!early, "锁还握着时脚本就往下走了（共享锁没生效）");
        assert!(done, "无控制台的 cmd 里等待循环没能在锁释放后继续（是不是又用回了管道？）");
    }

    #[cfg(windows)]
    fn nemo_pids() -> Vec<u32> {
        let out = std::process::Command::new("tasklist")
            .args(["/FI", "IMAGENAME eq nemo.exe", "/FO", "CSV", "/NH"])
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
            .unwrap_or_default();
        out.lines()
            .filter(|l| l.to_ascii_lowercase().starts_with("\"nemo.exe\""))
            .filter_map(|l| l.split("\",\"").nth(1).and_then(|s| s.trim_matches('"').parse::<u32>().ok()))
            .collect()
    }

    /// 真机手动端到端（默认不跑：会真的装一遍本机安装 + 弹应用窗口）：
    /// 先用 `%LOCALAPPDATA%\Nemo\update\v2.1.4\setup.exe` 备好安装包，再用真实的
    /// `update_cmd` 生成脚本并执行 → 静默跑安装器 → 确认临时目录被清理、nemo.exe 真被拉起。
    /// 运行：`cargo test --bin nemo manual_update_cmd -- --ignored --nocapture`
    #[cfg(windows)]
    #[ignore]
    #[test]
    fn manual_update_cmd_runs_real_installer() {
        let local = PathBuf::from(std::env::var_os("LOCALAPPDATA").expect("LOCALAPPDATA"));
        let tmp = local.join("Nemo").join("update").join("v2.1.4");
        let setup_src = tmp.join("setup.exe");
        assert!(setup_src.is_file(), "先把安装包放到 {}", setup_src.display());
        let dir = local.join("小丑鱼");
        let exe = dir.join("nemo.exe");
        let script = update_cmd(false);
        let script_path = tmp.parent().unwrap().join("update-e2e.cmd");
        std::fs::write(&script_path, &script).unwrap();
        // 一个没人持有的锁文件：模拟「本进程已经退出」，等待循环立刻通过
        let lock_path = tmp.parent().unwrap().join("update-e2e.lock");
        std::fs::write(&lock_path, b"").unwrap();
        let before = nemo_pids();
        // stdio 全接 NUL：脚本 start 出来的 nemo.exe 会继承句柄，接管道会让测试挂住
        let st = std::process::Command::new("cmd.exe")
            .arg("/C")
            .arg(&script_path)
            .envs(update_cmd_env(&setup_src, &dir, &exe, &tmp, &lock_path))
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .unwrap();
        println!("script exit: {st:?}");
        assert!(st.success(), "更新脚本退出码非 0");
        assert!(!tmp.exists(), "临时目录没被清理：{}", tmp.display());
        assert!(exe.is_file(), "nemo.exe 不存在：{}", exe.display());
        // 关键断言：脚本最后一步真的把 nemo.exe 拉起来了（指针错位那会儿就是这里静默失败）
        let mut started = Vec::new();
        for _ in 0..100 {
            started = nemo_pids().into_iter().filter(|p| !before.contains(p)).collect();
            if !started.is_empty() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
        println!("restarted nemo.exe pid: {started:?}");
        assert!(!started.is_empty(), "安装完没有自动重启 nemo.exe");
        for p in &started {
            let _ = std::process::Command::new("taskkill").args(["/F", "/PID", &p.to_string()]).status();
        }
    }

    /// 哈希计算的路径污染回归：路径里带一堆 hex 字符（abcdef0123456789）不能影响结果。
    /// 旧实现把 `shasum -a 256 <path>` 整行过滤 hex 后取末 64 位，路径里的 hex 字符
    /// 会把哈希“挤”错位（v2.1.4 本机实测即是如此）。
    #[test]
    fn sha256_ignores_hex_chars_in_path() {
        let dir = std::env::temp_dir().join("nemo-sha-path-abcdef0123456789");
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("app.zip");
        std::fs::write(&p, b"abc").unwrap();
        let got = sha256_of(&p).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(
            got,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
            "路径里的 hex 字符混进了哈希结果"
        );
    }

    /// Range 续传的总长解析：正常的取得到，通配 / 垃圾返回 None。
    #[test]
    fn content_range_total_parses() {
        assert_eq!(content_range_total("bytes 100-999/1000"), Some(1000));
        assert_eq!(content_range_total("bytes 0-0/40936062"), Some(40936062));
        assert_eq!(content_range_total("bytes 0-99/*"), None);
        assert_eq!(content_range_total("garbage"), None);
    }

    /// 错误文案必须能指导下一步动作 —— 加源失败时用户只看得到这行字。
    #[test]
    fn error_messages_are_actionable() {
        let e403 = FetchErr { kind: FetchKind::Status(403, String::new()), retry_other_scheme: true };
        let msg = e403.readable("http://a/b.m3u");
        assert!(msg.contains("403") && msg.contains("鉴权"), "实际：{msg}");

        let e404 = FetchErr { kind: FetchKind::Status(404, String::new()), retry_other_scheme: true };
        assert!(e404.readable("http://a/b.m3u").contains("404"));

        let big = FetchErr { kind: FetchKind::TooLarge(16 * 1024 * 1024), retry_other_scheme: false };
        assert!(big.readable("http://a/b.m3u").contains("16 MB"));

        let down = FetchErr { kind: FetchKind::Transport, retry_other_scheme: true };
        let m = down.readable("http://a/b.m3u");
        assert!(m.contains("http 与 https"), "实际：{m}");
    }

    /// Windows 替换脚本：必须等本进程退出、整目录覆盖、重启新 exe、删临时目录。
    #[cfg(windows)]
    #[test]
    fn swap_cmd_waits_replaces_and_restarts() {
        let s = swap_cmd(
            4242,
            Path::new(r"C:\Users\u\AppData\Local\Nemo\update\v2.2.0\pkg"),
            Path::new(r"C:\Users\u\AppData\Local\Nemo"),
            Path::new(r"C:\Users\u\AppData\Local\Nemo\update\v2.2.0\pkg\nemo.exe"),
            "nemo.exe",
            Path::new(r"C:\Users\u\AppData\Local\Nemo\update\v2.2.0"),
            false,
        );
        assert!(s.contains("PID eq 4242"), "必须等本进程退出：{s}");
        assert!(s.contains("robocopy") && s.contains("/E /IS /IT"), "必须整目录覆盖：{s}");
        assert!(s.contains("xcopy"), "robocopy 失败要有退路：{s}");
        assert!(s.contains(r#"start "" "C:\Users\u\AppData\Local\Nemo\nemo.exe""#), "必须重启：{s}");
        assert!(s.contains(r#"rd /s /q "C:\Users\u\AppData\Local\Nemo\update\v2.2.0""#), "应清理临时目录：{s}");
        assert!(s.starts_with("@echo off\r\n"), "批处理要 CRLF：{s}");
    }

    /// 所有用户安装（Program Files）的换包脚本：以管理员身份跑，重启新 exe 必须经
    /// explorer.exe（普通权限），不能用 `start` 把应用以管理员身份拉起来。
    #[cfg(windows)]
    #[test]
    fn elevated_swap_cmd_relaunches_via_explorer() {
        let s = swap_cmd(
            77,
            Path::new(r"C:\Users\u\AppData\Local\Nemo\update\v2.2.0\pkg"),
            Path::new(r"C:\Program Files\NemoTV"),
            Path::new(r"C:\Users\u\AppData\Local\Nemo\update\v2.2.0\pkg\nemo.exe"),
            "nemo.exe",
            Path::new(r"C:\Users\u\AppData\Local\Nemo\update\v2.2.0"),
            true,
        );
        assert!(s.contains(r#"robocopy "C:\Users\u\AppData\Local\Nemo\update\v2.2.0\pkg" "C:\Program Files\NemoTV""#), "{s}");
        assert!(s.contains(r#"explorer.exe "C:\Program Files\NemoTV\nemo.exe""#), "提权后要用 explorer 降权重启：{s}");
        assert!(!s.contains(r#"start """#), "提权脚本里不能再出现 start：{s}");
    }

    /// 可写性探测：用户临时目录可写，Windows 的受保护目录（非管理员令牌下）不可写。
    #[cfg(windows)]
    #[test]
    fn dir_writable_distinguishes_user_temp_from_program_files() {
        let tmp = std::env::temp_dir();
        assert!(dir_writable(&tmp), "临时目录应可写：{}", tmp.display());
        let pf = std::env::var_os("ProgramFiles").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Program Files"));
        let probe_dir = pf.join("NemoTV");
        if probe_dir.is_dir() {
            // 只在确实没有管理员权限时断言；以管理员跑的 CI 上 Program Files 是可写的
            let token_elevated = std::process::Command::new("net")
                .args(["session"])
                .output()
                .map(|o| o.status.success())
                .unwrap_or(false);
            if !token_elevated {
                assert!(!dir_writable(&probe_dir), "非提权令牌下 Program Files 不应可写");
            }
        }
    }
}
