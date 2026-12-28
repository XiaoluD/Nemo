//! 央视频「换票中继」：`/ysp/<频道>.m3u8` 清单 + `/seg/<频道>/<sid>.ts` 分片代理。
//!
//! 三个事实摆清楚，免得后来人以为这只是个代理：
//!
//! 1. 央视频的直播清单是「一次性票据 + 短时效分片目录」。播放器拿清单里的分片地址去拉，
//!    票一换目录就变，旧地址直接 403 —— 表现是每隔十几秒掉一次画。
//! 2. 光靠重试解决不了（那些片在 CDN 上根本还没写完）。必须同时做三件事：改写真分片
//!    地址成稳定 sid、换票时替播放器预取最新一片（取不到就从清单里删）、分片失败先换
//!    CDN 边再补票换家族。细节与实测依据见 `ysp.rs` 文件头。
//! 3. 预算：官方限每个出口 IP 20 张票/分钟，票池设 18 张硬上限。
//!
//! 落位：`ticket.rs`（票据签名，移植自 YspTicket.swift）+ `ysp.rs`（票池/清单/分片，
//! 移植自 YspRelay.swift）+ `channels.rs`（63 条频道数据，机械搬运）。
//!
//! 与 Swift 版的差异（2026-12-18 用户裁定）：**不访问远程中继**
//! （原 `<中继主机>/akira/relay/ysp-` 回退已删除）—— 只走本机取票换票这一条路，
//! 本地拿不到可信清单就如实回 502。票据复用 / 票池 / 403 冷却 / 闸门 / 分片预算保留。

use serde::Serialize;
use std::sync::OnceLock;

pub mod channels;
pub mod ticket;
pub mod ysp;

/// 中继日志的去处。
///
/// 为什么不在中继里各写各的 `eprintln!`：GUI 进程是 LaunchServices 起来的，
/// stderr 直接进黑洞（`open` 不从终端继承 fd）。而「切台慢」这类问题恰恰要靠
/// **用户真机操作时**的读数定位 —— 所以中继日志必须和 mpv 日志落到同一个
/// tick.log 里（`[ysp] 清单 cctv13 刷新失败 · 本地路径 1503ms` 这种）。
static APP: OnceLock<tauri::AppHandle> = OnceLock::new();

pub fn attach_log(app: tauri::AppHandle) {
    let _ = APP.set(app);
}

/// 中继侧的统一日志出口：有 AppHandle 就进 tick.log，没有就退回 stderr（跑测试时）。
pub(crate) fn note(msg: &str) {
    match APP.get() {
        Some(app) => crate::bridge::append_line(app, msg),
        None => eprintln!("{msg}"),
    }
}

pub struct Response {
    pub status: u16,
    pub content_type: String,
    pub body: Vec<u8>,
}

impl Response {
    fn json<T: Serialize>(v: &T) -> Self {
        let body = serde_json::to_vec(v).unwrap_or_else(|_| b"[]".to_vec());
        Response { status: 200, content_type: "application/json".into(), body }
    }

    pub fn text(status: u16, msg: &str) -> Self {
        Response {
            status,
            content_type: "text/plain; charset=utf-8".into(),
            body: msg.as_bytes().to_vec(),
        }
    }

    /// HLS 清单。Content-Type 必须准确，mpv 会据此判断是不是清单。
    pub fn m3u8(text: &str) -> Self {
        Response {
            status: 200,
            content_type: "application/vnd.apple.mpegurl".into(),
            body: text.as_bytes().to_vec(),
        }
    }

    /// TS 分片。Content-Length 由统一响应层按 body.len() 写，这里不重复设置。
    pub fn ts(data: Vec<u8>) -> Self {
        Response { status: 200, content_type: "video/mp2t".into(), body: data }
    }
}

/// 路由分类。单独拆出来是为了**不碰网络也能测**：`handle` 一旦走到
/// `ysp::manifest` 就会买票打上游，而单测不该有外部依赖。
pub enum Route<'a> {
    Index,
    /// 第二个字段 = 时移直播（查询串带 `ts=1`）。与实时直播各占一份中继槽，
    /// 切换开关不会互相污染（见 ysp.rs 文件头）。
    Manifest(&'a str, bool),
    Segment(&'a str, &'a str, bool),
}

/// 查询串里是否带 `ts=1`。只认精确值，避免 `ts=10` 之类被误判。
fn timeshift_in_query(query: &str) -> bool {
    query.split('&').any(|kv| kv == "ts=1")
}

pub fn route(path: &str) -> Option<Route<'_>> {
    // 只认路径：播放器/浏览器会给同一条地址挂上 cache-busting 查询串
    // （`?_=1787066630`）甚至 `#` 片段。剥不干净的话，一条完全合法的
    // `/ysp/cctv1.m3u8?x=1` 会落成 404 —— 2026-12-13 真机实测踩到。
    // 时移开关走查询串 `?ts=1`（改写后的分片地址同样带它），所以查询串先解析再剥离。
    let path = path.split('#').next().unwrap_or(path);
    let (path, query) = match path.split_once('?') {
        Some((p, q)) => (p, q),
        None => (path, ""),
    };
    let ts = timeshift_in_query(query);
    let parts: Vec<&str> = path.trim_start_matches('/').split('/').filter(|s| !s.is_empty()).collect();
    if parts.as_slice() == ["ysp", "index.json"] {
        return Some(Route::Index);
    }
    if parts.len() == 2 && parts[0] == "ysp" {
        if let Some(id) = parts[1].strip_suffix(".m3u8") {
            return Some(Route::Manifest(id, ts));
        }
    }
    if parts.len() == 3 && parts[0] == "seg" && parts[2].ends_with(".ts") {
        return Some(Route::Segment(parts[1], parts[2].trim_end_matches(".ts"), ts));
    }
    None
}

/// 处理 `/ysp/*` 与 `/seg/*`，返回 `None` 表示「不是中继路由」。
pub fn handle(path: &str) -> Option<Response> {
    match route(path)? {
        // 中继支持哪些频道：网页侧拿去判断「这条 ysp 地址能不能本地接管」，
        // 免得在 JS 里再抄一份 63 个频道的名单，两边永远对不上。
        //
        // ⚠️ 这个接口是**能力声明**，不是装饰：网页侧看到它 200 才会把线路改写到本地。
        // 上一版中继未迁移却照样回 200，网页被「骗」着改写到 /ysp/*，然后拿到 501 ——
        // 表现就是「央视频全挂，提示中继未迁移」。所以它必须与 manifest 路由同生共死。
        Route::Index => {
            let ids: Vec<&str> = channels::ALL.iter().map(|c| c.id).collect();
            Some(Response::json(&ids))
        }
        Route::Manifest(id, ts) => Some(ysp::manifest(id, ts)),
        Route::Segment(id, sid, ts) => Some(ysp::segment(id, sid, ts)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn index_json_lists_channels() {
        let r = handle("/ysp/index.json").expect("应当命中中继路由");
        assert_eq!(r.status, 200);
        let ids: Vec<String> = serde_json::from_slice(&r.body).unwrap();
        assert_eq!(ids.len(), channels::ALL.len());
        assert!(ids.contains(&"cctv1".to_string()));
    }

    #[test]
    fn routing_is_claimed_without_touching_network() {
        // 迁移未完成时这两条会落成「未接管」→ 静态服务回 501。
        // 现在必须被 route() 认领下来，这才叫中继接上了（能不能播是另一层的事）。
        assert!(matches!(route("/ysp/cctv1.m3u8"), Some(Route::Manifest("cctv1", false))));
        assert!(matches!(route("/seg/cctv1/1786870356.ts"), Some(Route::Segment("cctv1", "1786870356", false))));
        assert!(matches!(route("/ysp/index.json"), Some(Route::Index)));
    }

    #[test]
    fn query_string_is_not_part_of_the_route() {
        // 真机实测过：`/ysp/cctv1.m3u8?x=1` 曾经落成 404。
        // hls.js 与部分播放器会自己挂查询串，剥不掉就等于「央视频时好时坏」。
        assert!(matches!(route("/ysp/cctv1.m3u8?x=1"), Some(Route::Manifest("cctv1", false))));
        assert!(matches!(route("/ysp/cctv1.m3u8?_=1787066630"), Some(Route::Manifest("cctv1", false))));
        assert!(matches!(route("/seg/cctv1/42.ts?_=1"), Some(Route::Segment("cctv1", "42", false))));
        assert!(matches!(route("/ysp/index.json?v=2"), Some(Route::Index)));
        assert!(route("/ysp/cctv1.m3u8x?x=1").is_none());
    }

    #[test]
    fn timeshift_flag_is_read_from_query() {
        // 时移开关 `?ts=1` 穿透到路由：清单与分片都要认，且只有精确的 ts=1 算开启
        assert!(matches!(route("/ysp/cctv1.m3u8?ts=1"), Some(Route::Manifest("cctv1", true))));
        assert!(matches!(route("/seg/cctv1/42.ts?ts=1"), Some(Route::Segment("cctv1", "42", true))));
        assert!(matches!(route("/ysp/cctv1.m3u8?x=1&ts=1"), Some(Route::Manifest("cctv1", true))));
        assert!(matches!(route("/ysp/cctv1.m3u8?ts=10"), Some(Route::Manifest("cctv1", false))));
        assert!(matches!(route("/ysp/cctv1.m3u8?ts=1#frag"), Some(Route::Manifest("cctv1", true))));
        assert!(matches!(route("/ysp/index.json?ts=1"), Some(Route::Index)));
    }

    #[test]
    fn unknown_channel_is_404() {
        // 未知频道在查表阶段就退出来，不会去打上游
        assert_eq!(handle("/ysp/nope.m3u8").unwrap().status, 404);
        assert_eq!(handle("/seg/nope/123.ts").unwrap().status, 404);
    }

    #[test]
    fn non_relay_paths_fall_through() {
        assert!(route("/index.html").is_none());
        assert!(route("/playlists/a.json").is_none());
        assert!(route("/segment/x").is_none());
        assert!(route("/ysp").is_none());
        assert!(route("/ysp/index.jsonx").is_none());
        assert!(route("/seg/cctv1/1.m4s").is_none());
    }
}
