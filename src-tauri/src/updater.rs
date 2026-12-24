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
//! **2026-12-19（v2.1.4）起更新链路只走阿里云 OSS，不再访问 GitHub**：
//!   - 历史：2.1.2 曾把 OSS 当国内主源、GitHub 当兜底（查版本 HEAD `releases/latest`
//!     → `api.github.com`，下载 OSS → GitHub）。国内直连 GitHub 常年 20–40 KB/s，
//!     一旦因为任何原因落到兜底，40 MB 的包要下半小时；2026-12-19 还实际撞上「启动自动
//!     检查 + 手动检查各自触发一次安装」的双线程竞态，两个安装线程互相删半包，各自校验
//!     失败后双双落到 GitHub 慢速下载，最后还会因交错写同一文件校验失败。
//!   - 现在：查版本只 GET `{OSS_BASE}/latest.json`（几百字节，国内毫秒级），拿不到 /
//!     解析不了就报「检查失败」，**不再回退 GitHub**；下载候选只保留 OSS 域名下的地址
//!     （manifest 的 `url` / `mirrors` 与前端传来的 `primary` 里非 OSS 地址一律丢弃）。
//!     代价：发版必须把 `latest.json` 一起更新（`tools/release/upload-oss.py`，CI 里
//!     缺密钥/失败会直接标红，不允许「Release 发了但 manifest 没动」）。GitHub Release
//!     仍照常发布，供人手动下载 / 留档，只是客户端不再主动访问。
//!   - 下载不设总超时：连接 10s + 空闲读 30s，只杀卡死的连接，慢但在动的可以一直下完
//!     （见 `download_agent`）；同一源内断线用 `Range` 断点续传（最多 3 次）。

use serde_json::json;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// 国内更新主源（阿里云 OSS · 华东2 上海，公共读，默认域名免备案）。
/// 发版时 `release.yml` 调 `tools/release/upload-oss.py` 写入：
///   `releases/{tag}/nemo-full-arm64.zip` + `.sha256`，最后覆盖 `latest.json`。
/// 换桶 / 换地域只改这一行（脚本侧用 `--bucket`/`--endpoint` 或环境变量对齐）。
pub const OSS_BASE: &str = "https://xiaochouyu-nemo.oss-cn-shanghai.aliyuncs.com";

/// 单个源内最多尝试几次（每次都从断点续传，不是从头重下）。
const ATTEMPTS_PER_SOURCE: u32 = 3;

/// 更新包签名公钥（Ed25519，32 字节 hex）—— **信任锚，写死在二进制里**（P0-5）。
///
/// 之前整条更新链只有 sha256 与 adhoc 的 `codesign --verify`：清单和包都放在同一个桶里，
/// 拿到桶写权限（或劫持传输）的人可以同时改包和 .sha256，客户端没有任何锚点能识破。
/// 现在 `latest.json` 的 `sig` 字段必须是这把私钥对 zip 字节的 Ed25519 签名：
///   * 私钥只在发布方手里（GitHub Actions Secret `UPDATE_SIGNING_KEY`，base64 的 32 字节种子），
///     由 `tools/release/upload-oss.py` 在写 manifest 前签；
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

fn manifest_url() -> String {
    format!("{OSS_BASE}/latest.json")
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

/// OSS 上 `latest.json` 的解析结果（只留真被用到的字段；`size`、`version`、`pub_date`
/// 是给人和别的客户端看的，这里不读）。
#[derive(Debug, Clone, PartialEq)]
pub struct Manifest {
    /// 统一带 `v` 前缀（`v2.2.0`）
    pub tag: String,
    pub sha256: String,
    /// P0-5：发布方对 zip 字节的 Ed25519 签名（128 位 hex）。缺了它清单就不成立。
    pub sig: String,
    pub url: String,
    /// 备用下载源（**只收阿里云 OSS 域名**；发版脚本现在写空数组，GitHub 等第三方地址一律丢弃）
    pub mirrors: Vec<String>,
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

/// 解析 `latest.json`，**宁缺毋滥**：缺 tag / sha 不是 64 位 hex / url 不是阿里云 OSS 地址，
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
    Some(Manifest { tag: normalize_tag(tag_raw), sha256, sig, url, mirrors })
}

/// 拉 OSS 上的 `latest.json`。**8 秒总超时**：挂了不能把「检查更新」拖成 30 秒，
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
    parse_manifest(&text).ok_or_else(|| "NEMO-UPD-502 latest.json 内容不完整".to_string())
}

fn oss_zip_url(variant: &str, tag: &str) -> String {
    format!("{OSS_BASE}/releases/{tag}/nemo-{variant}-arm64.zip")
}

/// 安装包候选源（去重，**仅阿里云 OSS**）：第一个永远是按本机变体拼出的 OSS 地址，
/// 其余来自 manifest 的 `url`/`mirrors` 或前端缓存的 `primary` —— 但只有 OSS 域名下的
/// 地址才收，GitHub 等第三方地址一律丢弃，防止「OSS 一出问题就悄悄退回慢速源」。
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
/// **只读阿里云 OSS 的 `latest.json`**：读不到 / 解析不了就返回 Err（界面显示「检查失败」），
/// 不再回退 GitHub HEAD / api.github.com。manifest 能解析就以它为准（说没更新就是 None）。
pub fn check(local_version: &str) -> Result<Option<serde_json::Value>, String> {
    let m = fetch_manifest().map_err(|e| {
        let (code, event) = if e.contains("latest.json") {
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

/// 非 macOS：没有 codesign，签名为空操作（当前只有 macOS 发版）。
#[cfg(not(target_os = "macos"))]
fn verify_signature(_app: &Path) -> Result<(), String> {
    Ok(())
}

fn sha256_of(path: &Path) -> Result<String, String> {
    // 不引 sha2 crate：直接用系统 shasum（仅 macOS 发版，2026-12-16 删 Windows certutil 分支）。
    let out = std::process::Command::new("shasum")
        .args(["-a", "256"])
        .arg(path)
        .output()
        .map_err(|e| format!("NEMO-UPD-504 无法计算校验值：{e}"))?;
    if !out.status.success() {
        return Err("NEMO-UPD-504 无法计算校验值（shasum 执行失败）".into());
    }

    // **只取第一列**（64 位哈希）。绝不能对整个输出过滤 hex 字符再取末 64 位：
    // `shasum -a 256 <path>` 的第二列是文件路径，路径里的 a-f / 0-9 也会被算进去，
    // 结果就会错位（v2.1.4 实测：包本身完全正确，却因 TMPDIR 的 /var/folders/... 路径里
    // 恰好夹着若干 hex 字符而算出另一个值，每次安装都报「校验值不一致」）。
    let text = String::from_utf8_lossy(&out.stdout).to_lowercase();
    let first = text.split_whitespace().next().unwrap_or("");
    if first.len() != 64 || !first.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err("NEMO-UPD-504 无法计算校验值（shasum 输出异常）".into());
    }
    Ok(first.to_string())
}

/// 下载/续传用的 agent：**不设总超时**，只有连接 10s + 空闲读 30s（ureq 的 `timeout_read`
/// 落到 socket 读超时：每次 read 必须在这段时间内返回数据）。
///
/// 为什么改掉老的 `.timeout(300s)` 总超时：40.9 MB 要在 300 秒内下完，平均得 ≥136 KB/s，
/// 国内直连 GitHub 经常摸不到这条线，慢一点就是「下到 90% 整包作废重来」。
/// 现在慢但还在动的连接可以一直下完，只有真正卡死（30 秒一个字节都不来）才断开续传。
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

/// 下载 + 校验 + 解包 + 写换包脚本并退出应用。
///
/// 换包必须离开本进程做：正在运行的 .app 不能自己替换自己。
/// 脚本逻辑与 Swift 版 `swapScript` 同构：等父进程退出 → 备份旧包 → 换入 → 重启 → 失败回滚。
///
/// 下载只走阿里云 OSS 候选（去重后可能不止一个地址，但都必须是 OSS 域名）：一个候选下不下来
/// （或下完校验不过）就换下一个，全部失败才报错——错误信息里带最后那个候选的失败原因。
pub fn install(
    info: &serde_json::Value,
    on_progress: impl FnMut(&'static str, i64, i64),
) -> Result<(), String> {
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

    let tmp = std::env::temp_dir().join(format!("nemo-update-{tag}"));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).map_err(|e| format!("NEMO-SYS-011 建升级临时目录失败：{e}"))?;
    let zip = tmp.join("app.zip");

    // P0-5：签名清单（含 sig）是安装的必要条件，拿不到就不装（fail-closed）。
    // 以前这里 `.ok()` 吞掉失败、退回 `.sha256`：没有签名锚点时「装不装」就只剩
    // 「包和 .sha256 是否一致」——而两者都在同一个桶里，等于没校验。
    let manifest = fetch_manifest().map_err(|e| {
        format!("无法获取更新签名清单（latest.json）：{e}。已拒绝安装，可到 Releases 手动下载")
    })?;
    if manifest.tag != tag {
        return Err(format!(
            "更新清单版本（{}）与请求安装的版本（{tag}）不一致，已拒绝安装",
            manifest.tag
        ));
    }
    let mirrors: &[String] = &manifest.mirrors;
    let candidates = update_candidates(variant(), &tag, zip_url, mirrors);
    let agent = download_agent();

    let mut verified = false;
    let mut last_err = String::new();
    for url in &candidates {
        // 换源清掉残片：不同源的字节不拼在一起（哪怕校验最后会兜住）
        let _ = std::fs::remove_file(&zip);
        on_progress("download", 0, -1);
        if let Err(e) =
            download_from_source(&agent, url, &zip, |d, t| on_progress("download", d, t))
        {
            last_err = format!("{url}：{e}");
            continue;
        }
        // 校验：sha256（完整性）+ Ed25519 签名（来源）两道都过才算数
        let expected = manifest.sha256.clone();
        let actual = sha256_of(&zip)?;
        if expected != actual {
            last_err = format!(
                "{url}：安装包校验值不一致（期望 {}…，实得 {}…）",
                &expected[..16],
                &actual[..16]
            );
            continue;
        }
        // P0-5：用内嵌公钥离线验签（对 zip 原始字节）
        let bytes = std::fs::read(&zip).map_err(|e| format!("读取安装包失败：{e}"))?;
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

    on_progress("unzip", 0, -1);
    // 解包：macOS 用 ditto（保住符号链接与权限位），其它平台退到 unzip
    #[cfg(target_os = "macos")]
    let status = std::process::Command::new("ditto").args(["-x", "-k"]).arg(&zip).arg(&tmp).status();
    #[cfg(not(target_os = "macos"))]
    let status = std::process::Command::new("unzip").arg("-q").arg(&zip).arg("-d").arg(&tmp).status();
    status
        .map_err(|e| format!("NEMO-SYS-001 解包命令起不来：{e}"))?
        .success()
        .then_some(())
        .ok_or("NEMO-SYS-001 解包失败")?;

    let new_app = find_app_bundle(&tmp).ok_or("NEMO-SYS-001 解包后找不到 .app")?;
    // 解包后、换包前：包体自洽校验（Swift 版在同一步做 codesign --verify）。
    // 失败清掉临时目录——别把未通过校验的解包产物留在盘上。
    if let Err(e) = verify_signature(&new_app) {
        let _ = std::fs::remove_dir_all(&tmp);
        return Err(e);
    }
    let cur = current_app_bundle().ok_or("NEMO-SYS-001 不在 .app 里运行，无法自更新")?;

    on_progress("swap", 0, -1);
    let script = swap_script(&cur, &new_app);
    let script_path = tmp.join("swap.sh");
    std::fs::write(&script_path, script)
        .map_err(|e| format!("NEMO-SYS-011 写升级脚本失败：{e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&script_path, std::fs::Permissions::from_mode(0o755));
    }
    std::process::Command::new("/bin/sh")
        .arg(&script_path)
        .spawn()
        .map_err(|e| format!("NEMO-SYS-001 起升级脚本失败：{e}"))?;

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
    let dest = match (cur.parent(), new.file_name()) {
        (Some(parent), Some(name)) => parent.join(name),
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
        assert!(s.contains("if [ -d \"$BACKUP\" ]; then mv \"$BACKUP\" \"/Applications/摸鱼台.app\"; fi"), "{s}");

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

    #[test]
    fn version_compare() {
        assert!(is_newer("v1.9.11", "1.9.10"));
        assert!(is_newer("v1.10.0", "1.9.99"));
        assert!(!is_newer("v1.9.10", "1.9.10"));
        // 本地自建版本更高时不能判成需要更新（否则会降级覆盖）
        assert!(!is_newer("v1.9.9", "1.9.10"));
        assert!(!is_newer("v1.9", "1.9.0"));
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
        let oss_base = "https://xiaochouyu-nemo.oss-cn-shanghai.aliyuncs.com";
        let good = format!(
            r#"{{
              "tag": "v2.2.0", "version": "2.2.0", "sha256": "{sha}", "sig": "{sig}", "size": 123,
              "url": "{oss_base}/releases/v2.2.0/nemo-full-arm64.zip",
              "mirrors": ["https://github.com/XiaoluD/Nemo/releases/download/v2.2.0/nemo-full-arm64.zip", "{oss_base}/releases/v2.2.0/nemo-full-arm64.zip", "http://insecure.example/x.zip"]
            }}"#
        );
        let m = parse_manifest(&good).expect("合法 manifest 必须能解析");
        assert_eq!(m.tag, "v2.2.0");
        assert_eq!(m.sha256, sha);
        assert_eq!(m.sig, sig);
        assert!(m.url.contains("/releases/v2.2.0/nemo-full-arm64.zip"));
        // mirrors 只留阿里云 OSS 域名下的 https（GitHub / http 一律丢掉）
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
        for (why, bad) in [
            ("不是 JSON", "not json".to_string()),
            ("缺 tag", good.replace("\"tag\": \"v2.2.0\",", "")),
            ("sha 截短", good.replace(&sha, &sha[..32])),
            ("sha 非 hex", good.replace(&sha, &"g".repeat(64))),
            ("url 非 https", good.replace("https://xiaochouyu", "http://xiaochouyu")),
            ("url 是 GitHub", good.replace(&format!("{oss_base}/releases/v2.2.0/nemo-full-arm64.zip\",\n              \"mirrors"), "https://github.com/XiaoluD/Nemo/releases/download/v2.2.0/nemo-full-arm64.zip\",\n              \"mirrors")),
            ("url 是 OSS 前缀伪装域", good.replace(&format!("{oss_base}/releases/v2.2.0/nemo-full-arm64.zip\",\n              \"mirrors"), "https://xiaochouyu-nemo.oss-cn-shanghai.aliyuncs.com.evil.example/releases/v2.2.0/nemo-full-arm64.zip\",\n              \"mirrors")),
            ("缺 url", good.replace(&format!("\"url\": \"{oss_base}/releases/v2.2.0/nemo-full-arm64.zip\","), "")),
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
        let gh = "https://github.com/XiaoluD/Nemo/releases/download/v2.2.0/nemo-full-arm64.zip".to_string();
        assert!(is_oss_asset_url(&oss), "{oss}");

        // 正常情况：候选就是 OSS 自身，不重复
        assert_eq!(update_candidates("full", "v2.2.0", &oss, &[]), vec![oss.clone()]);
        // 前端还传着旧 GitHub 地址：不收，只剩 OSS
        assert_eq!(update_candidates("full", "v2.2.0", &gh, &[gh.clone()]), vec![oss.clone()]);
        // OSS 域名下的其它路径（比如另一变体）收，但去重；GH / 伪装的 GitHub mirror 不收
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
}
