//! 央视频「换票中继」—— 从 `mac-app/YspRelay.swift` 移植。
//!
//! 为什么需要中继（三件事缺一条就掉画，这是 Swift 版逐条实测出来的，不是推测）：
//!
//!   ① 把分片地址改写成 `/seg/<频道>/<sid>.ts` —— 对播放器稳定，换票也不变；
//!   ② 换票时替播放器预取「最新一片」，取不到就从清单里删掉（别让它去撞 403）；
//!   ③ 分片取不到时先换 CDN 边（主机名加/去 `bk`），全灭再补一张票换 CDN 家族。
//!
//! 预算：官方限每个出口 IP 20 张票/分钟，这里设 18 张硬上限，并且两次买票至少隔 1.5 秒
//! （突发尖峰本身就是风控特征）。票据复用：一张票用到被 CDN 拒或刷不出新窗口才换。
//!
//! 与 Swift 版的差异（有意为之，都写在对应位置）：
//!   * 并发模型用「每频道一把 Mutex」替代 NSCondition + 并发队列：静态服务本来就是
//!     一个连接一个线程，同频道的清单/分片串行化在此场景下足够，且少一类死锁。
//!
//! 2026-12-13 补「连接复用」：原来每个请求都 `AgentBuilder::new()` 建一个新 agent，等于每次
//! 都新开 TCP + TLS。HLS 换一个台至少两次请求（清单 + 首片），光握手就白扔
//! 100~300ms。Swift 版用一条 URLSession（keep-alive，每主机 4 连接）。
//!
//! ## 2026-12-20：移除「远程中继回退」，只保留本地换票路径
//!
//! 2026-12-13 曾补回过一条远程回退：本地拿不到清单就把播放器指向一台自建 ECS 中继
//! （硬编码域名的 `/akira/relay/ysp-<台>.m3u8`），并在 12-14 把选路顺序定成「本地在前、
//! 远程兜底」。12-20 清理个人服务器地址时整条链路移除，原因有二：
//!   1. 域名是个人服务器，写死在公开源码/二进制里（合规与信任都不合适）；
//!   2. 真机日志（12-14 凌晨）里远程已连续 0 成功、单次失败还要白等 3.8~5.4 秒，
//!      本地路径才是实际干活的。
//! 现在：本地刷新拿不到 30 秒内的清单就回 502「央视频中继暂不可用」，播放端自动重试
//! （与网页分支「不配远程中继就不映射」同口径）。按频道 300 秒风控冷却不变。
//!
//! ## 2026-12-27：时移直播（实验性，`?ts=1`）
//!
//! 对齐 akiralereal/iptv v5.30：取票时 `playbacktime = now - 20`，官方回
//! `*-playback-cdn.ysp.cctv.cn` 的 5 片滑动清单（体感晚 70~90 秒）；同一张票重复拉
//! 清单窗口随直播边缘滑动。与实时直播各占一个 Slot（`ts:<频道>`），分片地址带 `?ts=1`。
//! 官方忽略 playbacktime 回实时清单时直接报「未提供时移直播」，不混播。
//!
//! ## 2026-12-27（二）：解析域名时 IPv4 优先
//!
//! 时移分片实测：`*-playback-cdn.ysp.cctv.cn` 在本机经 IPv6（`2409:8c4c:…`）TCP 能连上、
//! 也回了 200，但读 body 读到 100~700KB 就被对端 reset（`Connection reset by peer`）；
//! 同一条 URL 走 IPv4 完整 2MB+ 收完。macOS 的 getaddrinfo 把 IPv6 排前面，ureq 按返回
//! 顺序连上第一个能连的地址（见 ureq `stream.rs::connect_host`），连上 IPv6 之后不会再换，
//! 于是表现为「有的片拿到、有的片半截失败」（`http_get_with` 读 body 出错返回 None）。
//! 这里只调整解析结果的顺序（IPv4 在前，没有 IPv4 时仍回退 IPv6），不丢弃任何地址。
//!
//! 只排 IPv4 还不够：该域名解析出十几个 IPv4 边缘节点，固定解析顺序 = 每次重试都撞同一台
//! 节点，所以解析器每次解析都把 IPv4 段循环左移一位：连接失败重连 / 下一个候选请求会落到
//! 下一台节点。（当时以为是「个别节点坏」；后续定位见下面「（三）」——其实是**时间窗**
//! 问题。轮转保留，作为多节点多一条活路。）
//!
//! ## 2026-12-27（三）：时移分片「坏窗口」与本地快路（缓存 / 窗口校验 / 冷却）
//!
//! 后续排查发现：`*-playback-cdn.ysp.cctv.cn` 的分片失败**与票据/请求头/URL 形态/IP 节点
//! 都无关**，而是上游 CDN 侧按时间成窗出现的：坏窗口里，同一地址无论 IPv4/IPv6、主备
//! host、`curl` 还是 `ureq`、Rust 还是 Python 的票据，都是 HTTP 200 读到几十 KB~1MB 后
//! `Connection reset by peer`；好窗口里同一地址钉死任一 IP 连打十几次全部 200 完整。
//! 这解释了 App 侧的表现：起播/换台/重载清单那二三十秒里 mpv 会对同一片密集重试，
//! 「失败 → 重试 → 再失败」既拖长卡顿又让坏窗口显得更坏，随后自己进入稳定期。
//!
//! 上游改不了，就在中继这一侧止损，时移槽（`st.timeshift`）加三条本地快路：
//!   ① 分片缓存（`seg_cache`，最近 `SEG_CACHE_LIMIT` 片）：mpv 跳片/重载清单后常把同一片
//!      再要一遍，命中直接回内存，不再打上游；
//!   ② 窗口校验（`in_window`）：sid 不在当前改写清单里（已滑出 5 片窗口）就直接 502，
//!      让播放器跳过并重载清单，不去上游白撞一次必败的请求；
//!   ③ 失败冷却（`TIMESHIFT_COOLDOWN`）：连续 `TIMESHIFT_CONSEC_FAILS` 次失败后 1.5 秒内
//!      分片请求秒回 502、不打上游，打断密集重试的雪崩。
//! 实时槽的这些路径完全不动（实时分片没有这套窗口语义，保持原逻辑）。

use crate::relay::{channels, ticket, Response};
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// 换票连续失败时，最多拿多久以内的旧清单顶着。
const STALE_LIMIT: Duration = Duration::from_secs(30);
/// 一个频道最多保留多少个 sid → 真实地址的映射。
const SID_MAP_LIMIT: usize = 200;
/// 票池硬上限（官方 20 张/分钟）。
const TICKET_BUDGET: usize = 18;
/// 两次买票的最小间隔。
const TICKET_GAP: Duration = Duration::from_millis(1500);
/// 时移直播（2026-12-27）：取票时 `playbacktime = now - 20s`，返回官方时移通道
/// （`*-playback-cdn.ysp.cctv.cn`）的 5 片滑动清单（约 25 秒窗口）。20 秒取自
/// akiralereal/iptv v5.30 实测：加上窗口与播放器缓冲，体感比实时晚 70~90 秒。
/// 同一张票反复拉清单会跟着直播边缘滑动，延迟不会越拖越久。
const TIMESHIFT_OFFSET_SECS: u64 = 20;
/// 时移分片缓存保留片数：mpv 跳片/重载清单时会把同一片再要一遍，直接回内存里的那份，
/// 不再打上游（时移 CDN 对同一地址的密集重复请求很容易直接 reset）。
const SEG_CACHE_LIMIT: usize = 4;
/// 时移连续失败几次就进入短暂冷却（cool-down）。
const TIMESHIFT_CONSEC_FAILS: u32 = 2;
/// 冷却时长。冷却期内分片请求秒回 502（不打上游），让播放器尽快跳到下一片并重载清单，
/// 同时也给上游节点/限流留出恢复时间 —— 否则「失败→重试→再失败」会滚成几十秒的雪崩。
const TIMESHIFT_COOLDOWN: Duration = Duration::from_millis(1500);

struct Slot {
    /// 本槽是否是时移直播（决定取票的 playbacktime 与改写后的分片是否带 ?ts=1）
    timeshift: bool,
    manifest: String,
    manifest_at: Option<Instant>,
    /// 票根目录，分片就挂在这下面。
    dir: String,
    /// 分片文件名前缀，如 2024078203。
    stream_id: String,
    sid_map: HashMap<String, (String, Instant)>,
    sid_keys: VecDeque<String>,
    /// 最近一次分片成功的主机 —— 下一片优先走它。
    prefer: String,
    prefetched_sid: String,
    prefetched: Option<Vec<u8>>,
    /// 时移槽的分片缓存（最近几片，sid → 数据）：同一片被重复点名时直接回内存
    seg_cache: VecDeque<(String, Vec<u8>)>,
    /// 时移槽连续失败计数（成功一次清零）
    consec_fails: u32,
    /// 时移槽冷却到什么时候（冷却期内分片请求不打上游，直接 502）
    cooldown_until: Option<Instant>,
    last_error: String,
    /// 最近一次取分片失败时各候选地址的结果（诊断用，随 NEMO-REL-205 带出）。
    seg_diag: String,
    /// 上一次发起刷新的时刻（失败也记，用于节流）。
    last_attempt_at: Option<Instant>,
    /// 当前持有票据的主/备清单地址，空 = 手里没票。
    urls: Vec<String>,
    /// 当前清单窗口第一片，用于识别「刷来刷去同一个窗口」的死票。
    first_sid: String,
    same_window: u32,
    next_refresh_gap: Duration,
    waf_cooldown_until: Option<Instant>,
    // 只用于日志
    tickets: u32,
    ok: u32,
    fail: u32,
    reticket: u32,
}

impl Default for Slot {
    fn default() -> Self {
        Slot {
            timeshift: false,
            manifest: String::new(),
            manifest_at: None,
            dir: String::new(),
            stream_id: String::new(),
            sid_map: HashMap::new(),
            sid_keys: VecDeque::new(),
            prefer: String::new(),
            prefetched_sid: String::new(),
            prefetched: None,
            seg_cache: VecDeque::new(),
            consec_fails: 0,
            cooldown_until: None,
            last_error: String::new(),
            seg_diag: String::new(),
            last_attempt_at: None,
            urls: Vec::new(),
            first_sid: String::new(),
            same_window: 0,
            next_refresh_gap: Duration::from_millis(4500),
            waf_cooldown_until: None,
            tickets: 0,
            ok: 0,
            fail: 0,
            reticket: 0,
        }
    }
}

type SlotMap = HashMap<String, Arc<Mutex<Slot>>>;

fn slots() -> &'static Mutex<SlotMap> {
    static SLOTS: OnceLock<Mutex<SlotMap>> = OnceLock::new();
    SLOTS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// 实时与时移各占一个槽：票据、清单窗口、sid 映射都按模式分开，切换开关互不污染。
fn slot_for(id: &str, timeshift: bool) -> Option<Arc<Mutex<Slot>>> {
    let ch = channels::by_id(id)?;
    let key = if timeshift { format!("ts:{}", ch.id) } else { ch.id.to_string() };
    let mut map = slots().lock().unwrap_or_else(|e| e.into_inner());
    Some(
        map.entry(key)
            .or_insert_with(|| {
                Arc::new(Mutex::new(Slot { timeshift, ..Slot::default() }))
            })
            .clone(),
    )
}

// MARK: - 路由入口

/// `/ysp/<频道>.m3u8`（`timeshift=true` 对应 `?ts=1`，走官方时移通道）
pub fn manifest(id: &str, timeshift: bool) -> Response {
    let Some(ch) = channels::by_id(id) else {
        crate::log::warn_code("NEMO-REL-201", "relay.channel.unknown", format!("unknown channel: {id}"))
            .subsystem(crate::log::Subsystem::Relay)
            .emit();
        return Response::text(404, &format!("unknown channel: {id}"));
    };
    let Some(arc) = slot_for(id, timeshift) else {
        crate::log::warn_code("NEMO-REL-201", "relay.channel.unknown", format!("unknown channel: {id}"))
            .subsystem(crate::log::Subsystem::Relay)
            .emit();
        return Response::text(404, &format!("unknown channel: {id}"));
    };
    let t0 = Instant::now();
    let mut st = arc.lock().unwrap_or_else(|e| e.into_inner());

    // 播放器常在一秒内连打两三次清单，缓存期内直接给
    if !st.manifest.is_empty() && age(st.manifest_at) < st.next_refresh_gap {
        return Response::m3u8(&st.manifest);
    }

    // ---- 1. 本地路径是唯一路径（2026-12-20 起远程回退已移除，见文件头）----
    //
    // 保留了原版一个容易漏掉的细节（在下面「2.」）：本地刷新失败、但手里还有 30 秒内的
    // 旧清单时，直接拿旧清单顶着 —— 换台那一刻「有画面」比「拿到最新窗口」重要得多。
    let cooling = st.waf_cooldown_until.map(|t| Instant::now() < t).unwrap_or(false);
    let throttled = age(st.last_attempt_at) < st.next_refresh_gap;

    if !cooling && !throttled {
        st.last_attempt_at = Some(Instant::now());
        let ok = refresh(&mut st, ch);
        let local_ms = t0.elapsed().as_millis();
        // 节奏抖动：固定间隔的轮询是机器特征，下一次换个随机节奏（3.5~7 秒）
        st.next_refresh_gap = Duration::from_millis(3500 + (rand_u8() as u64) * 3500 / 255);
        if !ok && st.last_error.contains("403") {
            // 「票买到了、清单却 403」在上游正常时几乎不出现，连续出现就是按 token 风控
            st.waf_cooldown_until = Some(Instant::now() + Duration::from_secs(300));
            // tick.log 文案保持原样，只补稳定码与字段（P0 #14）
            let line = format!(
                "[ysp] {id} 买票后清单仍 403，疑似上游风控 → 冷却 5 分钟（本频道内不再撞本地）"
            );
            crate::log::warn_code("NEMO-REL-203", "relay.ticket.forbidden", line.clone())
                .subsystem(crate::log::Subsystem::Relay)
                .legacy_line(line)
                .emit();
        }
        super::note(&format!(
            "[ysp] 清单 {id}{} 本地刷新{} · 本地路径 {local_ms}ms · 票#{} {}",
            if timeshift { "（时移）" } else { "" },
            if ok { "成功" } else { "失败" },
            st.tickets,
            if ok { String::new() } else { format!("错误={}", st.last_error) }
        ));
    }

    // ---- 2. 本地拿不出合适清单：先用 30 秒内的旧清单顶上 ----
    let fresh = !st.manifest.is_empty() && age(st.manifest_at) < STALE_LIMIT;
    if fresh {
        return Response::m3u8(&st.manifest);
    }

    // ---- 3. 本地彻底没有可用清单：回 502，播放端自动重试（不再有远程中继可回退）----
    let body = format!(
        "央视频中继暂不可用：{}（播放端会自动重试）",
        if st.last_error.is_empty() {
            "上游无响应"
        } else {
            &st.last_error
        }
    );
    crate::log::error("NEMO-REL-204", "relay.manifest.unavailable", body.clone())
        .subsystem(crate::log::Subsystem::Relay)
        .field("channel", id.to_string())
        .emit();
    Response::text(502, &body)
}

/// `/seg/<频道>/<sid>.ts`（时移槽的地址带 `?ts=1`）
pub fn segment(id: &str, sid: &str, timeshift: bool) -> Response {
    let Some(ch) = channels::by_id(id) else {
        crate::log::warn_code("NEMO-REL-201", "relay.channel.unknown", format!("unknown channel: {id}"))
            .subsystem(crate::log::Subsystem::Relay)
            .emit();
        return Response::text(404, "unknown channel");
    };
    let Some(arc) = slot_for(id, timeshift) else {
        crate::log::warn_code("NEMO-REL-201", "relay.channel.unknown", format!("unknown channel: {id}"))
            .subsystem(crate::log::Subsystem::Relay)
            .emit();
        return Response::text(404, "unknown channel");
    };
    let mut st = arc.lock().unwrap_or_else(|e| e.into_inner());

    // 时移（2026-12-27 三）：先走本地快路，别让一次失败滚成雪崩。
    //  ① 分片缓存：mpv 跳片/重载清单后常把同一片再要一遍，直接回内存里那份，
    //     不再打上游（实测上游对密集重复请求会直接 reset 连接）；
    //  ② 不在当前窗口里的旧片：上游已经拿不到了（读 body 中途 reset），直接 502
    //     让播放器跳过并重载清单，不去上游白撞；
    //  ③ 冷却期：刚刚连续失败过就先歇 1.5 秒，冷却期内秒回 502，不再打上游。
    if st.timeshift {
        if let Some(data) = st.seg_cache.iter().find(|(k, _)| k == sid).map(|(_, v)| v.clone()) {
            return Response::ts(data);
        }
        let cooling = cooling_down(st.cooldown_until, Instant::now());
        if !in_window(&st.manifest, id, sid) || cooling {
            return Response::text(502, "segment unavailable");
        }
    }

    if let Some(data) = fetch_segment(&mut st, sid, 2) {
        if st.timeshift {
            st.consec_fails = 0;
            st.cooldown_until = None;
            cache_segment(&mut st, sid, &data);
        }
        return Response::ts(data);
    }

    // 时移（2026-12-27）：不换票重试。时移的分片是 5 片滑动窗口（约 25 秒），mpv 偶尔会
    // 追一片已经滑出窗口的旧分片 —— 上游对这种 URL 是读 body 中途 reset/SIGPIPE 式失败
    // （`读 body 失败: Connection reset by peer / Invalid argument`），换票只会把窗口再
    // 往前推、旧片更拿不回来，白烧一张票（连续失败几秒就能把 18 张/分钟的票池撞满，
    // 连清单都刷新不了）。与上游 v5.30 同口径：时移 attempts=1，直接 502 让播放器跳过
    // 这一段、重载清单拿新窗口。实时槽保留原来的「换票换 CDN 家族」逻辑不变。
    if !st.timeshift {
        // 两轮全灭：这张票所在的 CDN 家族这一侧都不给这片。换一张票会落到另一家 CDN，
        // 目录 hash 也跟着变 —— 这是唯一能拿到「另一家那份拷贝」的办法。
        // 票据复用下 refresh 默认复用旧票，所以必须先显式弃票。
        st.urls.clear();
        st.first_sid.clear();
        st.same_window = 0;
        st.reticket += 1;
        refresh(&mut st, ch);

        if let Some(data) = fetch_segment(&mut st, sid, 2) {
            return Response::ts(data);
        }
    } else {
        // 时移失败计数：连续两次失败就冷却一小会儿（见 TIMESHIFT_COOLDOWN）
        st.consec_fails += 1;
        if st.consec_fails >= TIMESHIFT_CONSEC_FAILS {
            st.consec_fails = 0;
            st.cooldown_until = Some(Instant::now() + TIMESHIFT_COOLDOWN);
        }
    }
    let why = if st.seg_diag.is_empty() { String::new() } else { format!("（{}）", st.seg_diag) };
    // 时移槽失败不换票（见上），文案别再写「换票后」误导排查
    let line = if st.timeshift {
        format!("[ysp] 分片 {id}/{sid} 时移取不到（不换票重试）")
    } else {
        format!("[ysp] 分片 {id}/{sid} 在换票后仍不可用")
    };
    eprintln!("{line}{why}");
    crate::log::warn_code("NEMO-REL-205", "relay.segment.unavailable", line.clone())
        .subsystem(crate::log::Subsystem::Relay)
        .field("candidates", st.seg_diag.clone())
        .legacy_line(format!("{line}{why}"))
        .emit();
    Response::text(502, "segment unavailable")
}

// MARK: - 刷新

/// 先复用手里的票（只刷清单地址，不买新票），票死了才重新取票。
fn refresh(st: &mut Slot, ch: &channels::YspChannel) -> bool {
    // ① 票据复用
    if !st.urls.is_empty() {
        let urls = st.urls.clone();
        let before = st.first_sid.clone();
        if ingest_manifest(st, ch.id, &urls) {
            if st.first_sid == before {
                st.same_window += 1;
            } else {
                st.same_window = 0;
            }
            // 连续 4 次（约 18 秒 > 一个 15 秒窗口）刷不出新片：票实际已死
            if st.same_window < 4 {
                st.ok += 1;
                return true;
            }
            eprintln!("[ysp] {} 同一票据刷不出新窗口（{} 次），按废票处理", ch.id, st.same_window);
        } else {
            eprintln!("[ysp] {} 票据复用被拒（{}），弃票重签", ch.id, st.last_error);
        }
        st.urls.clear();
        st.first_sid.clear();
        st.same_window = 0;
    }

    // ② 手里没票了才买新票
    st.tickets += 1;
    if !acquire_ticket() {
        st.fail += 1;
        st.last_error = format!("票池已满（每分钟上限 {TICKET_BUDGET} 张）");
        return false;
    }
    let (urls, error) = request_play_urls_for(ch, st.timeshift);
    if urls.is_empty() {
        st.fail += 1;
        st.last_error = error;
        return false;
    }
    if ingest_manifest(st, ch.id, &urls) {
        st.urls = urls;
        st.same_window = 0;
        st.ok += 1;
        return true;
    }
    st.fail += 1;
    false
}

/// 用一组清单地址取清单并处理（定位目录 → 提取 streamID → 改写 → 预取最新片 → 落槽）。
fn ingest_manifest(st: &mut Slot, id: &str, urls: &[String]) -> bool {
    let mut last_error = String::new();
    for url in urls {
        let Some(r) = http_get(url, 6) else {
            last_error = "连接失败".into();
            continue;
        };
        if r.status != 200 {
            last_error = format!("清单 HTTP {}", r.status);
            continue;
        }
        let text = String::from_utf8_lossy(&r.body).into_owned();
        if !text.trim_start().starts_with("#EXTM3U") {
            last_error = "响应不是 HLS 清单".into();
            continue;
        }

        let base = if r.final_url.is_empty() { url.clone() } else { r.final_url.clone() };
        st.dir = dir_of(&base);
        st.stream_id.clear();

        // streamID 与窗口首片都要从**改写前**的原始清单里取（改写后分片行已经变成 /seg/…）
        if let Some(line) = text
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty() && !l.starts_with('#'))
        {
            if let Some(sid) = segment_id(line) {
                st.stream_id = sid.split('-').next().unwrap_or("").to_string();
                st.first_sid = sid;
            }
        }

        let mut manifest = rewrite(&text, &base, id, st);

        // 替播放器先试一次「最新一片」：官方清单最后一片常是预公告，地址有了内容还没写完，
        // 播放器不会等，只会拿个 403 卡一下。取不到就直接从清单里删掉。
        if let Some(last) = last_sid_in(&manifest, id) {
            if let Some(buf) = fetch_segment(st, &last, 2) {
                st.prefetched_sid = last;
                st.prefetched = Some(buf);
            } else {
                manifest = trim_last_segment(&manifest);
                eprintln!("[ysp] {id} 最新片 {last} 未就绪 → 已从清单剔除");
                crate::log::debug(
                    "relay.segment.prefetch_failed",
                    format!("[ysp] {id} 最新片 {last} 未就绪 → 已从清单剔除"),
                )
                .subsystem(crate::log::Subsystem::Relay)
                .code("NEMO-REL-207")
                .emit();
            }
        }

        st.manifest = manifest;
        st.manifest_at = Some(Instant::now());
        return true;
    }
    st.last_error = if last_error.is_empty() { "无可用入口".into() } else { last_error };
    false
}

/// 把分片改写成 `/seg/<id>/<sid>.ts`，并把真实绝对地址记进 sid_map。
fn rewrite(text: &str, base: &str, id: &str, st: &mut Slot) -> String {
    let mut lines: Vec<String> = text.split('\n').map(|s| s.to_string()).collect();
    for line in lines.iter_mut() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.starts_with('#') {
            // 加密/初始化段的 URI 也要补成绝对地址，否则播放器按清单地址解析会落空
            if trimmed.starts_with("#EXT-X-KEY") || trimmed.starts_with("#EXT-X-MAP") {
                *line = absolutize_uri(line, base);
            }
            continue;
        }
        let Some(sid) = segment_id(trimmed) else { continue };
        let absolute = join_url(base, trimmed);
        if !st.sid_map.contains_key(&sid) {
            st.sid_keys.push_back(sid.clone());
        }
        st.sid_map.insert(sid.clone(), (absolute, Instant::now()));
        *line = if st.timeshift {
            format!("/seg/{id}/{sid}.ts?ts=1")
        } else {
            format!("/seg/{id}/{sid}.ts")
        };
    }

    while st.sid_keys.len() > SID_MAP_LIMIT {
        if let Some(oldest) = st.sid_keys.pop_front() {
            st.sid_map.remove(&oldest);
        }
    }
    lines.join("\n")
}

/// 把清单最后一片（连同配套的 #EXT-* 标签块）切掉。
///
/// 注意别写成 Swift 版的顺序（先 remove 再删尾部 `#` 行）：那份实现里删掉分片行之后
/// 尾部立刻是空行，`#` 判断当场落空，于是孤零零留下一条 `#EXTINF:` —— 对 mpv 无害
/// （没跟分片的 EXTINF 会被忽略），但那是靠宽松解析兜住的，不能当特性。这里先把空行
/// 清干净再回溯删标签，留下的才是真正自洽的清单。
///
/// 兜底：若剔除后连 `#EXTM3U` 都没了（清单本来只有一片），原样返回 —— 给播放器一个
/// 空清单比给它一片「可能还没写完的片」更糟。
fn trim_last_segment(text: &str) -> String {
    let mut lines: Vec<String> = text.split('\n').map(|s| s.to_string()).collect();

    while lines.last().map(|l| l.trim().is_empty()).unwrap_or(false) {
        lines.pop();
    }
    let Some(last) = lines.last() else { return text.to_string() };
    if last.trim().starts_with('#') {
        return text.to_string(); // 尾部没有分片行，无从剔除
    }
    lines.pop();
    while lines.last().map(|l| l.trim().starts_with('#')).unwrap_or(false) {
        if lines.len() <= 1 {
            break;
        }
        lines.pop();
    }

    if !lines.iter().any(|l| l.starts_with("#EXTM3U")) {
        return text.to_string();
    }
    let mut out = lines.join("\n");
    out.push('\n');
    out
}

fn last_sid_in(manifest: &str, id: &str) -> Option<String> {
    let prefix = format!("/seg/{id}/");
    manifest
        .lines()
        .map(str::trim)
        .filter(|l| l.starts_with(&prefix))
        .next_back()
        .map(|l| {
            l[prefix.len()..]
                .split(['?', '#'])
                .next()
                .unwrap_or("")
                .trim_end_matches(".ts")
                .to_string()
        })
}

/// 时移分片缓存：只留最近几片（更早的已滑出窗口，用不到了）。
fn cache_segment(st: &mut Slot, sid: &str, data: &[u8]) {
    if let Some(pos) = st.seg_cache.iter().position(|(k, _)| k == sid) {
        st.seg_cache.remove(pos);
    }
    st.seg_cache.push_back((sid.to_string(), data.to_vec()));
    while st.seg_cache.len() > SEG_CACHE_LIMIT {
        st.seg_cache.pop_front();
    }
}

/// 这个 sid 还在当前改写后的清单窗口里吗（整行精确匹配，不做子串匹配：
/// sid 都是纯数字，但清单里可能同时有别的行包含同样片段）。
fn in_window(manifest: &str, id: &str, sid: &str) -> bool {
    let want = format!("/seg/{id}/{sid}.ts?ts=1");
    manifest.lines().any(|l| l.trim() == want)
}

/// 冷却是否还在生效。抽出来只为单测能直接验证（Instant 不能凭空构造）。
fn cooling_down(until: Option<Instant>, now: Instant) -> bool {
    until.map(|t| now < t).unwrap_or(false)
}

// MARK: - 分片

/// 取一片分片。轮次间隔递增：第 1 轮靠换 CDN 边解决节点抖动，第 2 轮靠等时间解决「还没写完」。
fn fetch_segment(st: &mut Slot, sid: &str, rounds: u32) -> Option<Vec<u8>> {
    if st.prefetched_sid == sid {
        if let Some(buf) = &st.prefetched {
            return Some(buf.clone());
        }
    }

    let urls = segment_candidates(st, sid);
    if urls.is_empty() {
        return None;
    }

    let mut diag: Vec<String> = Vec::new();
    for round in 0..rounds {
        if round > 0 {
            std::thread::sleep(Duration::from_millis(700 * round as u64));
        }
        for url in &urls {
            let host = host_of(url);
            let r = match http_get_result(url, 12, &SEG_HEADERS) {
                Ok(r) => r,
                Err(e) => {
                    diag.push(format!("{host}:{e}"));
                    continue;
                }
            };
            if r.status == 200 {
                // 上游偶尔给「200 + 半截 body」，比 content-length 短就换下一个候选，
                // 否则播放器拿到截断 TS（表现为 Packet corrupt）
                if let Some(len) = r.content_length {
                    if len != r.body.len() {
                        diag.push(format!("{host}:200 半截 {}≠{}", r.body.len(), len));
                        continue;
                    }
                }
                st.seg_diag.clear();
                st.prefer = host;
                return Some(r.body);
            }
            diag.push(format!("{host}:{}", r.status));
            if r.status != 403 && r.status != 404 {
                crate::log::warn_code(
                    "NEMO-REL-208",
                    "relay.upstream.error",
                    format!("上游分片返回异常状态 {}", r.status),
                )
                .subsystem(crate::log::Subsystem::Relay)
                .field("status", r.status as i64)
                .emit();
                st.seg_diag = diag.join(" | ");
                return None;
            }
        }
    }
    st.seg_diag = diag.join(" | ");
    None
}

/// 候选分片地址：已知绝对地址 → 用当前目录拼 → 各自换 CDN 边；上一片成功过的主机排前面。
fn segment_candidates(st: &Slot, sid: &str) -> Vec<String> {
    let mut list: Vec<String> = Vec::new();
    if let Some((url, _)) = st.sid_map.get(sid) {
        list.push(url.clone());
    }
    if !st.dir.is_empty() && !st.stream_id.is_empty() {
        list.push(format!("{}/{}-{}.ts", st.dir, st.stream_id, sid));
    }
    for url in list.clone() {
        if let Some(flipped) = flip_host(&url) {
            if !list.contains(&flipped) {
                list.push(flipped);
            }
        }
    }

    let mut unique: Vec<String> = Vec::new();
    for url in list {
        if !unique.contains(&url) {
            unique.push(url);
        }
    }
    unique.truncate(4);

    if !st.prefer.is_empty() {
        unique.sort_by_key(|u| i32::from(host_of(u) != st.prefer));
    }
    unique
}

/// 双 CDN 互备：官方票面给的主/备入口只差主机名前面一个 `bk`
/// （`live-dtocnc-cdn` ↔ `bklive-dtocnc-cdn`），路径完全一样，换边是零成本字符串操作。
/// 实测 403 是**节点级**的（同一刻主入口 200、备入口 403），不是 IP 封禁。
fn flip_host(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    let (host, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, ""),
    };
    if host.is_empty() {
        return None;
    }
    let flipped = if let Some(stripped) = host.strip_prefix("bk") {
        stripped.to_string()
    } else {
        format!("bk{host}")
    };
    Some(format!("{scheme}://{flipped}{path}"))
}

// MARK: - 取票

/// 拼出「取票接口」的完整地址（含 cKey 票据）。
/// 抽成独立函数只为一件事：让探针能拿到**同一个**地址去单独复验（见 probe_manifest_http）。
#[cfg(test)]
fn ticket_url(ch: &channels::YspChannel) -> String {
    ticket_url_for(ch, &ticket::make(ch.cnlid), false)
}

/// 时移直播的 `playbacktime`：实时固定 "0"；时移取「当前时刻 - 20 秒」（不小于 1）。
fn playbacktime_value(timeshift: bool, now_secs: u64) -> String {
    if timeshift {
        now_secs.saturating_sub(TIMESHIFT_OFFSET_SECS).max(1).to_string()
    } else {
        "0".to_string()
    }
}

fn unix_now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn ticket_url_for(ch: &channels::YspChannel, t: &ticket::Ticket, timeshift: bool) -> String {
    // ⚠️ 必须带 base64 padding：Swift 版用的是 `Data(...).base64EncodedString()`，
    // 产出 `…KQ==`。这里原来用了去 padding 的 `base64_url`，是两边取票请求**唯一**
    // 的字节差异（2026-12-13 逐字段 diff 出来的），而它足以让上游签回一张
    // 「CDN 不认」的播放地址 —— 拿同一张票、同一台机器，Swift 200、我们 403。
    let capability = "SCgzMDoxMDgwLDYwOjEwODB8MzA6MTA4MCw2MDoxMDgwKQ==";

    let params: Vec<(&str, String)> = vec![
        ("atime", "120".into()),
        ("livepid", ch.live_pid.into()),
        ("cnlid", ch.cnlid.into()),
        ("appVer", ticket::APP_VERSION.into()),
        ("app_version", "300090".into()),
        ("caplv", "1".into()),
        ("cmd", "2".into()),
        ("defn", ch.defn.into()),
        ("device", "iPhone".into()),
        ("encryptVer", "4.2".into()),
        ("getpreviewinfo", "0".into()),
        ("hevclv", "0".into()),
        ("lang", "zh-Hans_CN".into()),
        ("livequeue", "0".into()),
        ("logintype", "1".into()),
        ("nettype", "1".into()),
        ("newnettype", "1".into()),
        ("newplatform", ticket::PLATFORM.to_string()),
        ("platform", ticket::PLATFORM.to_string()),
        ("sdtfrom", "v3021".into()),
        ("spacode", "23".into()),
        ("spaudio", "1".into()),
        ("spdemuxer", "6".into()),
        ("spdrm", "2".into()),
        ("spdynamicrange", "1".into()),
        ("spflv", "1".into()),
        ("spflvaudio", "1".into()),
        ("sphdrfps", "60".into()),
        ("sphttps", "1".into()),
        ("spvcode", capability.to_string()),
        ("spvideo", "4".into()),
        ("stream", "1".into()),
        ("system", "1".into()),
        ("sysver", "ios18.2.1".into()),
        ("uhd_flag", "0".into()),
        ("cKey", t.ckey.clone()),
        ("guid", t.guid.clone()),
        ("fntick", t.timestamp.to_string()),
        ("flowid", t.flow_id.clone()),
        ("playbacktime", playbacktime_value(timeshift, unix_now_secs())),
    ];
    let query = params
        .iter()
        .map(|(k, v)| format!("{k}={}", percent_encode(v)))
        .collect::<Vec<_>>()
        .join("&");
    format!("https://bkliveinfo.ysp.cctv.cn/?{query}")
}

/// 调官方直播接口拿主/备两份播放地址。字段和顺序照客户端真实请求，少一个都可能被拒。
fn request_play_urls_for(ch: &channels::YspChannel, timeshift: bool) -> (Vec<String>, String) {
    request_play_urls_with(ch, &ticket::make(ch.cnlid), timeshift)
}

fn request_play_urls_with(ch: &channels::YspChannel, t: &ticket::Ticket, timeshift: bool) -> (Vec<String>, String) {
    let url = ticket_url_for(ch, t, timeshift);

    let Some(r) = http_get_with(
        &url,
        12,
        &[("User-Agent", "qqlive"), ("Accept", "application/json")],
    ) else {
        return (Vec::new(), "接口无响应或超时".into());
    };
    if r.status != 200 {
        return (Vec::new(), format!("接口 HTTP {}", r.status));
    }
    let Ok(json) = serde_json::from_slice::<serde_json::Value>(&r.body) else {
        return (Vec::new(), "接口返回的不是 JSON".into());
    };

    if let Some(code) = json.get("iretcode").and_then(|v| v.as_i64()) {
        if code != 0 {
            let info = json
                .get("errinfo")
                .and_then(|v| v.as_str())
                .unwrap_or("未知原因");
            // iretcode=8 是上游对该频道当前没有节目，属「这个台此刻没播」，不是故障
            return (
                Vec::new(),
                if timeshift && code == 12 {
                    "该频道或当前节目不支持时移直播（版权限制）".to_string()
                } else if code == 8 {
                    format!("该频道当前没有节目（{info}）")
                } else {
                    format!("接口拒绝 {code}：{info}")
                },
            );
        }
    }

    let mut found: Vec<String> = Vec::new();
    if let Some(play) = json.get("playurl").and_then(|v| v.as_str()) {
        found.push(play.to_string());
    }
    let backups = json
        .get("backurl_list")
        .or_else(|| json.get("backurlList"))
        .or_else(|| json.get("backurl"));
    match backups {
        Some(serde_json::Value::Array(list)) => {
            for item in list {
                if let Some(s) = item.as_str() {
                    found.push(s.to_string());
                } else if let Some(s) = item.get("url").and_then(|v| v.as_str()) {
                    found.push(s.to_string());
                } else if let Some(s) = item.get("playurl").and_then(|v| v.as_str()) {
                    found.push(s.to_string());
                }
            }
        }
        Some(serde_json::Value::String(s)) => {
            for part in s.split([';', ',']) {
                found.push(part.to_string());
            }
        }
        _ => {}
    }

    let mut unique: Vec<String> = Vec::new();
    for raw in found {
        let value = raw.trim().to_string();
        // 只认 https 且落在 cctv 域下的地址（防止上游把请求引到别处）
        if !is_official_media_url(&value) || unique.contains(&value) {
            continue;
        }
        unique.push(value);
    }
    if timeshift {
        // 官方有时会忽略 playbacktime 直接回实时清单：不拦住就等于「开了时移还在播实时」。
        // 这与 akiralereal/iptv v5.30 同口径，只认 *-playback-cdn.ysp.cctv.cn。
        unique.retain(|u| is_timeshift_url(u));
        if unique.is_empty() {
            return (Vec::new(), "官方未提供该频道或当前节目的时移直播".into());
        }
    }
    if unique.is_empty() {
        (Vec::new(), "接口没给可用的 HLS 地址".into())
    } else {
        (unique, String::new())
    }
}

/// 时移入口的硬校验：官方时移 CDN 域名以 `-playback-cdn.ysp.cctv.cn` 结尾。
fn is_timeshift_url(value: &str) -> bool {
    if !is_official_media_url(value) {
        return false;
    }
    let rest = value.strip_prefix("https://").unwrap_or("");
    let host = rest
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("")
        .split(':')
        .next()
        .unwrap_or("");
    host.ends_with("-playback-cdn.ysp.cctv.cn")
}

fn is_official_media_url(value: &str) -> bool {
    let Some(rest) = value.strip_prefix("https://") else {
        return false;
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = host.split(':').next().unwrap_or("");
    host == "cctv.cn"
        || host.ends_with(".cctv.cn")
        || host == "cctv.com"
        || host.ends_with(".cctv.com")
}

// MARK: - HTTP

struct HttpResp {
    status: u16,
    body: Vec<u8>,
    final_url: String,
    content_length: Option<usize>,
}

const SEG_HEADERS: [(&str, &str); 3] = [
    ("Accept", "application/vnd.apple.mpegurl,application/json,*/*"),
    ("Referer", "https://live.cctv.cn/"),
    ("User-Agent", "qqlive"),
];

fn http_get(url: &str, timeout_secs: u64) -> Option<HttpResp> {
    http_get_with(url, timeout_secs, &SEG_HEADERS)
}

/// 显式不走系统代理：央视频是大陆限定服务，用户开着 Clash 类代理时取票/分片会从境外
/// 节点出去，被上游按地域拒票或分到远端边缘拖到超时（Swift 版 2026-12-02 实测）。
/// ureq 默认不读代理环境变量，这里再显式声明一次，防止将来有人开 `try_proxy_from_env`。
///
/// **一个进程一个 Agent**（2026-12-13 修「切台慢」）：Agent 才是连接池的持有者，
/// 原来每个请求 `AgentBuilder::new()` 建新的，等于每次请求都新开 TCP + TLS ——
/// 一次换台至少两次请求（清单 + 首片），光握手白扔 100~300ms。
/// 池化后同一主机走 keep-alive，第二次起直接复用连接。
/// Swift 版一直是一条 `URLSession`（`httpMaximumConnectionsPerHost = 4`），没有这个问题。
/// 把解析结果排成「IPv4 在前，IPv6 在后」，同族内保持原顺序（稳定排序）。
/// 抽成纯函数只为单测：真解析依赖 DNS，单测只验排序规则。
fn sort_ipv4_first(addrs: Vec<std::net::SocketAddr>) -> Vec<std::net::SocketAddr> {
    let mut out = addrs;
    out.sort_by_key(|a| a.is_ipv6());
    out
}

/// 把排好序（IPv4 前缀 + IPv6 尾部）的列表里的 IPv4 段循环左移 `start` 位，IPv6 段不动。
/// 纯函数，便于单测轮转规则。
fn rotate_ipv4(sorted: Vec<std::net::SocketAddr>, start: usize) -> Vec<std::net::SocketAddr> {
    let n = sorted.iter().take_while(|a| a.is_ipv4()).count();
    if n <= 1 {
        return sorted;
    }
    let start = start % n;
    let mut out = Vec::with_capacity(sorted.len());
    out.extend(sorted[..n].iter().cycle().skip(start).take(n).cloned());
    out.extend(sorted[n..].iter().cloned());
    out
}

/// ureq 自定义解析器：IPv4 排在前面，并且每解析一次就轮转一个起点（见文件头 2026-12-27 二）。
///
/// 光把 IPv4 排前面还不够：这台机器上 `*-playback-cdn.ysp.cctv.cn` 解析出十几个 IPv4
/// 边缘节点，其中部分节点对时移分片会在读 body 中途 reset（`os error 54` / EINVAL），
/// 而同一条 URL 换一个节点（curl -4 落到 111.48.204.37）就完整 200。ureq 按解析顺序
/// 只连第一个能连上的地址，固定顺序 = 固定撞同一个坏节点；连接失败后 ureq 会重新解析
/// 再连，轮转起点让「重试/下一个候选」自然落到别的节点上。
fn prefer_ipv4_resolver(netloc: &str) -> std::io::Result<Vec<std::net::SocketAddr>> {
    use std::net::ToSocketAddrs;
    use std::sync::atomic::{AtomicUsize, Ordering};
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let addrs: Vec<std::net::SocketAddr> = netloc.to_socket_addrs()?.collect();
    let sorted = sort_ipv4_first(addrs);
    let n_v4 = sorted.iter().take_while(|a| a.is_ipv4()).count();
    if n_v4 <= 1 {
        return Ok(sorted);
    }
    let start = NEXT.fetch_add(1, Ordering::Relaxed);
    Ok(rotate_ipv4(sorted, start))
}

fn agent() -> &'static ureq::Agent {
    static A: OnceLock<ureq::Agent> = OnceLock::new();
    A.get_or_init(|| {
        ureq::AgentBuilder::new()
            // 兜底总超时；每次请求还会用 `.timeout()` 单独收紧
            .timeout(Duration::from_secs(20))
            // IPv4 优先（见文件头 2026-12-27 二）：时移分片经 IPv6 会被中途 reset
            .resolver(prefer_ipv4_resolver)
            .build()
        // ⚠️ 不要再用「换 TLS 栈」来解释本地清单 403（2026-12-13 已证伪，别再走一遍）：
        //   · ureq 默认后端是 rustls。只往 Cargo.toml 加 `native-tls` **完全无效** ——
        //     那个 feature 只是「多一个适配器」，不改默认后端（见 ureq `lib.rs` 原文：
        //     native-tls is never picked up as a default）。
        //   · 真的把 connector 换成系统栈（Security.framework，`tls_connector()`）后
        //     实测**仍然 403**，报文一字不差（Tengine 的 238 字节通用拒绝页）。
        //   · 决定性对照：同一分钟、同一台机器，Swift 版 URLSession 探针走本地路径
        //     **同样 403**。所以这不是「我们的 HTTP 客户端不被接受」，而是上游此刻
        //     就在拒这条路径 —— 与票据字节、URL 编码、请求头、HTTP 版本、TLS 指纹都无关。
        // 结论：本地路径能不能用由上游说了算，代码只负责「撞一次就回 502 交还播放端重试」。
    })
}

fn http_get_with(url: &str, timeout_secs: u64, headers: &[(&str, &str)]) -> Option<HttpResp> {
    http_get_result(url, timeout_secs, headers).ok()
}

/// 与 `http_get_with` 同一条路，失败时把原因带回来（分片失败的诊断日志要区分
/// 连接被 reset / 超时 / 读 body 半截，光一个 None 什么都看不出来）。
fn http_get_result(url: &str, timeout_secs: u64, headers: &[(&str, &str)]) -> Result<HttpResp, String> {
    let mut req = agent().get(url).timeout(Duration::from_secs(timeout_secs));
    for (k, v) in headers {
        req = req.set(k, v);
    }

    let resp = match req.call() {
        Ok(r) => r,
        // 4xx/5xx 在 ureq 里是 Err(Status)：状态码对我们是有意义的（403 要换边），不能当失败丢掉
        Err(ureq::Error::Status(_, r)) => r,
        Err(e) => return Err(short_err(&e.to_string())),
    };

    let status = resp.status();
    let final_url = resp.get_url().to_string();
    let content_length = resp
        .header("Content-Length")
        .and_then(|v| v.parse::<usize>().ok());
    let mut body = Vec::new();
    use std::io::Read;
    // 分片 2 MB 上下，给 8 MB 上限足够，也拦住「无限大响应」这种坑
    if let Err(e) = resp.into_reader().take(8 * 1024 * 1024).read_to_end(&mut body) {
        return Err(format!("读 body 失败: {}", short_err(&e.to_string())));
    }
    Ok(HttpResp { status, body, final_url, content_length })
}

/// 压成一行、限长，别把整段错误链塞进 tick.log。
fn short_err(s: &str) -> String {
    let one = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() > 60 {
        format!("{}…", one.chars().take(60).collect::<String>())
    } else {
        one
    }
}

// MARK: - 预算（票池 / 限频）

fn acquire_ticket() -> bool {
    let deadline = Instant::now() + Duration::from_secs(6);
    loop {
        {
            let mut b = budget().lock().unwrap_or_else(|e| e.into_inner());
            let now = Instant::now();
            b.ticket_times.retain(|t| now.duration_since(*t) < Duration::from_secs(60));
            let gap_ok = b.last_ticket_at.map(|t| now.duration_since(t) >= TICKET_GAP).unwrap_or(true);
            if b.ticket_times.len() < TICKET_BUDGET && gap_ok {
                b.ticket_times.push(now);
                b.last_ticket_at = Some(now);
                return true;
            }
        }
        if Instant::now() > deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

struct Budget {
    ticket_times: Vec<Instant>,
    last_ticket_at: Option<Instant>,
}

fn budget() -> &'static Mutex<Budget> {
    static B: OnceLock<Mutex<Budget>> = OnceLock::new();
    B.get_or_init(|| {
        Mutex::new(Budget {
            ticket_times: Vec::new(),
            last_ticket_at: None,
        })
    })
}

// MARK: - 小工具

/// 从 "2024078203-1786870356.ts?from=player&…" 里取分片号 1786870356
fn segment_id(line: &str) -> Option<String> {
    let ts = line.find(".ts")?;
    let head = &line[..ts];
    let dash = head.rfind('-')?;
    let digits = &head[dash + 1..];
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some(digits.to_string())
}

fn absolutize_uri(line: &str, base: &str) -> String {
    let Some(start) = line.find("URI=\"") else { return line.to_string() };
    let rest = &line[start + 5..];
    let Some(end) = rest.find('"') else { return line.to_string() };
    let value = &rest[..end];
    if value.starts_with("http") {
        return line.to_string();
    }
    let absolute = join_url(base, value);
    line.replacen(&format!("URI=\"{value}\""), &format!("URI=\"{absolute}\""), 1)
}

/// 相对地址补全：`base` 是清单的绝对地址，`rel` 是清单里的一行。
fn join_url(base: &str, rel: &str) -> String {
    if rel.starts_with("http://") || rel.starts_with("https://") {
        return rel.to_string();
    }
    let scheme = base.split("://").next().unwrap_or("https");
    if let Some(rest) = rel.strip_prefix("//") {
        return format!("{scheme}://{rest}");
    }
    let after_scheme = base.splitn(2, "://").nth(1).unwrap_or("");
    let host = after_scheme.split('/').next().unwrap_or("");
    if rel.starts_with('/') {
        return format!("{scheme}://{host}{rel}");
    }
    format!("{}/{}", dir_of(base), rel)
}

fn dir_of(url: &str) -> String {
    match url.rfind('/') {
        Some(i) if i > url.find("://").map(|p| p + 3).unwrap_or(0) => url[..i].to_string(),
        _ => url.to_string(),
    }
}

fn host_of(url: &str) -> String {
    let rest = url.splitn(2, "://").nth(1).unwrap_or("");
    rest.split(['/', '?', '#']).next().unwrap_or("").to_string()
}

fn age(at: Option<Instant>) -> Duration {
    at.map(|t| Instant::now().duration_since(t)).unwrap_or(Duration::MAX)
}

fn rand_u8() -> u8 {
    use std::io::Read;
    if let Ok(mut f) = std::fs::File::open("/dev/urandom") {
        let mut b = [0u8; 1];
        if f.read_exact(&mut b).is_ok() {
            return b[0];
        }
    }
    // 兜底：时间低位足够做「抖动」，这里不需要随机质量
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos() as u8)
        .unwrap_or(0)
}

fn percent_encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for b in value.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                out.push(*b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 调试探针落盘：写失败就打印一句，不吞错（R1 纪律：不要 `let _ =` 静默丢错）。
    fn dump_probe_file(path: &str, data: impl AsRef<[u8]>) {
        if let Err(e) = std::fs::write(path, data) {
            println!("[dump] 写 {path} 失败: {e}");
        }
    }

    #[test]
    fn segment_id_extracts_trailing_number() {
        assert_eq!(
            segment_id("2024078203-1786870356.ts?from=player&a=1").as_deref(),
            Some("1786870356")
        );
        assert_eq!(segment_id("no-number.ts"), None);
        assert_eq!(segment_id("#EXT-X-KEY:URI=\"x\""), None);
    }

    #[test]
    fn join_url_handles_all_three_forms() {
        let base = "https://hlsliveali-cdn.ysp.cctv.cn/2B2A/3C3D/index.m3u8";
        assert_eq!(
            join_url(base, "2024078203-1.ts"),
            "https://hlsliveali-cdn.ysp.cctv.cn/2B2A/3C3D/2024078203-1.ts"
        );
        assert_eq!(
            join_url(base, "/abs/x.ts"),
            "https://hlsliveali-cdn.ysp.cctv.cn/abs/x.ts"
        );
        assert_eq!(
            join_url(base, "//other.host/y.ts"),
            "https://other.host/y.ts"
        );
        assert_eq!(join_url(base, "https://a/b.ts"), "https://a/b.ts");
    }

    #[test]
    fn flip_host_toggles_bk_prefix_both_ways() {
        assert_eq!(
            flip_host("https://live-dtocnc-cdn.ysp.cctv.cn/a/b.ts").as_deref(),
            Some("https://bklive-dtocnc-cdn.ysp.cctv.cn/a/b.ts")
        );
        assert_eq!(
            flip_host("https://bklive-dtocnc-cdn.ysp.cctv.cn/a/b.ts").as_deref(),
            Some("https://live-dtocnc-cdn.ysp.cctv.cn/a/b.ts")
        );
    }

    #[test]
    fn rewrite_maps_segments_to_stable_local_paths() {
        let mut st = Slot::default();
        let text = "#EXTM3U\n#EXT-X-KEY:METHOD=NONE,URI=\"k.bin\"\n#EXTINF:5,\n2024078203-100.ts?from=player\n#EXTINF:5,\n2024078203-101.ts\n";
        let out = rewrite(text, "https://h.cn/a/b/x.m3u8", "cctv1", &mut st);

        assert!(out.contains("/seg/cctv1/100.ts"));
        assert!(out.contains("/seg/cctv1/101.ts"));
        assert!(!out.contains("2024078203-100.ts?from=player"));
        // KEY 的 URI 要被补成绝对地址，否则播放器按清单地址解析会落空
        assert!(out.contains("URI=\"https://h.cn/a/b/k.bin\""));
        // sid_map 记下的是真实绝对地址
        assert_eq!(
            st.sid_map.get("100").map(|(u, _)| u.as_str()),
            Some("https://h.cn/a/b/2024078203-100.ts?from=player")
        );
        assert_eq!(st.stream_id, "", "stream_id 由 ingest 负责，这里不该被写");
    }

    #[test]
    fn trim_last_segment_drops_segment_and_its_tags() {
        let m = "#EXTM3U\n#EXTINF:5,\n/seg/cctv1/1.ts\n#EXTINF:5,\n/seg/cctv1/2.ts\n";
        let out = trim_last_segment(m);
        assert!(out.contains("/seg/cctv1/1.ts"));
        assert!(!out.contains("/seg/cctv1/2.ts"));
        assert_eq!(out.matches("#EXTINF").count(), 1);
    }

    #[test]
    fn last_sid_in_finds_tail() {
        let m = "/seg/cctv1/1.ts\n/seg/cctv1/2.ts\n";
        assert_eq!(last_sid_in(m, "cctv1").as_deref(), Some("2"));
    }

    #[test]
    fn official_media_url_is_strict() {
        assert!(is_official_media_url("https://hlsliveali-cdn.ysp.cctv.cn/x.m3u8"));
        assert!(!is_official_media_url("http://hlsliveali-cdn.ysp.cctv.cn/x.m3u8"));
        assert!(!is_official_media_url("https://evil.com/x.m3u8"));
        // 后缀伪装要拒掉
        assert!(!is_official_media_url("https://cctv.cn.evil.com/x.m3u8"));
    }

    #[test]
    fn percent_encode_keeps_unreserved_only() {
        assert_eq!(percent_encode("H(30:1080,60)"), "H%2830%3A1080%2C60%29");
        assert_eq!(percent_encode("a-b._~Z9"), "a-b._~Z9");
    }

    #[test]
    fn sid_map_is_capped() {
        let mut st = Slot::default();
        let mut text = String::from("#EXTM3U\n");
        for i in 0..(SID_MAP_LIMIT + 50) {
            text.push_str(&format!("#EXTINF:5,\n2024078203-{i}.ts\n"));
        }
        rewrite(&text, "https://h.cn/a/x.m3u8", "cctv1", &mut st);
        assert_eq!(st.sid_keys.len(), SID_MAP_LIMIT);
        assert_eq!(st.sid_map.len(), SID_MAP_LIMIT);
    }

    #[test]
    fn playbacktime_is_live_zero_and_timeshift_trails_clock() {
        assert_eq!(playbacktime_value(false, 1_798_385_000), "0");
        assert_eq!(playbacktime_value(true, 1_798_385_000), "1798384980");
        // 时钟未同步到 1970 之后也不该下溢成天文数字
        assert_eq!(playbacktime_value(true, 5), "1");
    }

    #[test]
    fn timeshift_url_must_be_official_playback_cdn() {
        assert!(is_timeshift_url("https://tlivecloud-playback-cdn.ysp.cctv.cn/a/b.m3u8?x=1"));
        assert!(is_timeshift_url("https://bktlivecloud-playback-cdn.ysp.cctv.cn/a/b.m3u8"));
        // 实时 CDN 不算时移；伪装域名与非 https 一律拒绝
        assert!(!is_timeshift_url("https://live-dtocnc-cdn.ysp.cctv.cn/a/b.m3u8"));
        assert!(!is_timeshift_url("https://evil-playback-cdn.ysp.cctv.cn.evil.com/a.m3u8"));
        assert!(!is_timeshift_url("http://tlivecloud-playback-cdn.ysp.cctv.cn/a/b.m3u8"));
    }

    #[test]
    fn rewrite_timeshift_appends_query_and_tail_parser_ignores_it() {
        let mut st = Slot { timeshift: true, ..Slot::default() };
        let text = "#EXTM3U\n#EXTINF:5,\n2024078203-100.ts\n#EXTINF:5,\n2024078203-101.ts\n";
        let out = rewrite(text, "https://tlivecloud-playback-cdn.ysp.cctv.cn/a/b/index.m3u8", "hnws", &mut st);
        assert!(out.contains("/seg/hnws/100.ts?ts=1"));
        assert!(out.contains("/seg/hnws/101.ts?ts=1"));
        // 预取逻辑按 last_sid_in 找最新片，必须能从带 ?ts=1 的行里取出 sid
        assert_eq!(last_sid_in(&out, "hnws").as_deref(), Some("101"));
        // 实时槽仍是不带查询串的老形态
        let mut live = Slot::default();
        let out2 = rewrite(text, "https://live-dtocnc-cdn.ysp.cctv.cn/a/b/index.m3u8", "hnws", &mut live);
        assert!(out2.contains("/seg/hnws/100.ts\n"));
        assert_eq!(last_sid_in(&out2, "hnws").as_deref(), Some("101"));
    }

    #[test]
    fn seg_cache_keeps_recent_and_moves_hit_to_tail() {
        let mut st = Slot::default();
        for i in 100..104u32 {
            cache_segment(&mut st, &i.to_string(), &[i as u8]);
        }
        assert_eq!(st.seg_cache.len(), SEG_CACHE_LIMIT);
        // 再收一片：最旧的 100 被淘汰
        cache_segment(&mut st, "104", &[104]);
        assert_eq!(st.seg_cache.len(), SEG_CACHE_LIMIT);
        assert!(st.seg_cache.iter().all(|(k, _)| k != "100"));
        assert_eq!(st.seg_cache.back().map(|(k, _)| k.as_str()), Some("104"));
        // 重复收已存在的片：去重且挪到队尾（保持「最近使用」顺序）
        cache_segment(&mut st, "102", &[9, 9]);
        assert_eq!(st.seg_cache.len(), SEG_CACHE_LIMIT);
        assert_eq!(
            st.seg_cache.back().map(|(k, v)| (k.as_str(), v.as_slice())),
            Some(("102", &[9u8, 9][..]))
        );
        assert_eq!(st.seg_cache.iter().filter(|(k, _)| k == "102").count(), 1);
    }

    #[test]
    fn in_window_matches_whole_rewritten_line_only() {
        let manifest = "#EXTM3U\n#EXTINF:5,\n/seg/hnws/100.ts?ts=1\n#EXTINF:5,\n/seg/hnws/101.ts?ts=1\n";
        assert!(in_window(manifest, "hnws", "101"));
        assert!(!in_window(manifest, "hnws", "99"));
        // 子串 / 别的频道 / 实时形态（不带 ?ts=1）都不算「在窗口里」
        assert!(!in_window(manifest, "hnws", "10"));
        assert!(!in_window(manifest, "cctv1", "101"));
        let live = "#EXTM3U\n/seg/hnws/101.ts\n";
        assert!(!in_window(live, "hnws", "101"));
    }

    #[test]
    fn cooldown_window_is_bounded() {
        let now = Instant::now();
        assert!(!cooling_down(None, now));
        assert!(cooling_down(Some(now + Duration::from_millis(1500)), now));
        assert!(!cooling_down(Some(now), now));
        assert!(!cooling_down(Some(now.checked_sub(Duration::from_secs(1)).unwrap_or(now)), now));
    }

    #[test]
    #[ignore = "要联网，手动跑；验证 agent 是否真的走 IPv4"]
    fn probe_agent_ipv4_downloads_segment() {
        for f in ["/tmp/urls4.txt", "/tmp/urls3.txt"] {
            let Ok(urls) = std::fs::read_to_string(f) else { continue };
            for (i, u) in urls.lines().enumerate() {
                if u.is_empty() { continue; }
                let r = http_get_result(u, 15, &SEG_HEADERS);
                match r {
                    Ok(x) => println!("[probe] {}#{} status={} len={} cl={:?}", f, i, x.status, x.body.len(), x.content_length),
                    Err(e) => println!("[probe] {}#{} ERR {}", f, i, e),
                }
            }
        }
    }

    #[test]
    #[ignore = "要联网，手动跑；看解析顺序"]
    fn probe_resolver_order() {
        let a = prefer_ipv4_resolver("tlivecloud-playback-cdn.ysp.cctv.cn:443").unwrap();
        for x in &a { println!("[resolver] {} ipv6={}", x, x.is_ipv6()); }
    }

    /// 解析结果排序：IPv4 必须排在 IPv6 前面（否则时移分片会先连 IPv6 被中途 reset），
    /// 同族内顺序保持不变，且 IPv6 不能被丢掉（没有 IPv4 时还要靠它兜底）。
    #[test]
    fn resolver_puts_ipv4_before_ipv6_and_keeps_all() {
        use std::net::SocketAddr;
        let v6a: SocketAddr = "[2409:8c4c:e00:211d:3f::7]:443".parse().unwrap();
        let v4a: SocketAddr = "111.47.228.52:443".parse().unwrap();
        let v6b: SocketAddr = "[::1]:443".parse().unwrap();
        let v4b: SocketAddr = "111.4.224.109:443".parse().unwrap();
        let out = sort_ipv4_first(vec![v6a, v4a, v6b, v4b]);
        assert_eq!(out, vec![v4a, v4b, v6a, v6b]);
        // 纯 IPv6 时原样返回，不变成空列表
        assert_eq!(sort_ipv4_first(vec![v6a, v6b]), vec![v6a, v6b]);
        // 本机回环走真实解析：127.0.0.1 的 IPv4 不会丢
        let loopback = prefer_ipv4_resolver("127.0.0.1:39107").unwrap();
        assert!(loopback.iter().any(|a| a.is_ipv4()));

        // 轮转：IPv4 段循环左移，IPv6 尾巴不动；越界回绕
        let v4a: SocketAddr = "111.47.228.52:443".parse().unwrap();
        let v4b: SocketAddr = "111.4.224.109:443".parse().unwrap();
        let v4c: SocketAddr = "111.48.204.37:443".parse().unwrap();
        let base = vec![v4a, v4b, v4c, v6a];
        assert_eq!(rotate_ipv4(base.clone(), 0), vec![v4a, v4b, v4c, v6a]);
        assert_eq!(rotate_ipv4(base.clone(), 1), vec![v4b, v4c, v4a, v6a]);
        assert_eq!(rotate_ipv4(base.clone(), 3), vec![v4a, v4b, v4c, v6a]);
        assert_eq!(rotate_ipv4(vec![v6a, v6b], 2), vec![v6a, v6b]);
    }

    /// 同进程内借用 Swift 的票：调 Swift CLI 造一张新票（不经过它调接口），
    /// 由 ureq 立刻用它取票 + 取清单。用来判断「票」和「调接口的客户端」哪个才是变量。
    #[test]
    #[ignore = "要联网，手动跑"]
    fn probe_borrow_swift_ticket() {
        let _ = std::fs::remove_file("/tmp/kt-swift-api.txt");
        let out = std::process::Command::new("/tmp/kt-swift-probe")
            .arg("--mint")
            .output();
        match out {
            Ok(o) => println!("[借票] swift --mint 退出码 {:?}", o.status.code()),
            Err(e) => {
                println!("[借票] 起不来：{e}");
                return;
            }
        }
        let Ok(api) = std::fs::read_to_string("/tmp/kt-swift-api.txt") else {
            println!("[借票] 没拿到地址");
            return;
        };
        let api = api.trim().to_string();
        let Some(r) = http_get_with(&api, 10, &[("User-Agent", "qqlive"), ("Accept", "application/json")]) else {
            println!("[借票] 取票连接失败");
            return;
        };
        let text = String::from_utf8_lossy(&r.body).into_owned();
        let code = serde_json::from_str::<serde_json::Value>(&text)
            .ok()
            .and_then(|j| j.get("iretcode").and_then(|v| v.as_i64()))
            .unwrap_or(-1);
        println!("[借票] ureq 用 Swift 的票调接口 → iretcode={code}");
        if let Ok(json) = serde_json::from_str::<serde_json::Value>(&text) {
            if let Some(play) = json.get("playurl").and_then(|v| v.as_str()) {
                let _ = std::fs::write("/tmp/kt-borrow-url.txt", play);
                match http_get(play, 10) {
                    Some(m) => println!("[借票] ureq 取该清单 → {} · {} 字节", m.status, m.body.len()),
                    None => println!("[借票] 清单连接失败"),
                }
            }
        }
    }

    /// 接口请求头矩阵：每个组合都用一张**新票**，签出的地址落盘由 curl 复核。
    #[test]
    #[ignore = "要联网，手动跑"]
    fn probe_api_headers() {
        let sets: Vec<(&str, Vec<(&str, &str)>)> = vec![
            ("现行 UA+Accept", vec![("User-Agent", "qqlive"), ("Accept", "application/json")]),
            ("裸（无头）", vec![]),
            (
                "URLSession 近似",
                vec![
                    ("User-Agent", "qqlive"),
                    ("Accept", "application/json"),
                    ("Accept-Language", "zh-CN,zh-Hans;q=0.9"),
                    ("Accept-Encoding", "gzip, deflate"),
                ],
            ),
            ("只 UA", vec![("User-Agent", "qqlive")]),
        ];
        for (i, (label, headers)) in sets.iter().enumerate() {
            let _ = std::fs::remove_file("/tmp/kt-swift-api.txt");
            let _ = std::process::Command::new("/tmp/kt-swift-probe").arg("--mint").output();
            let Ok(api) = std::fs::read_to_string("/tmp/kt-swift-api.txt") else { continue };
            let api = api.trim().to_string();
            match http_get_with(&api, 10, headers) {
                Some(r) => {
                    let text = String::from_utf8_lossy(&r.body).into_owned();
                    let json: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
                    let code = json.get("iretcode").and_then(|v| v.as_i64()).unwrap_or(-1);
                    let play = json.get("playurl").and_then(|v| v.as_str()).unwrap_or("");
                    let _ = std::fs::write(format!("/tmp/kt-api-head-{i}.txt"), play);
                    println!("[头矩阵{i}] {label:18} iretcode={code} playurl={}", !play.is_empty());
                }
                None => println!("[头矩阵{i}] {label:18} 连接失败"),
            }
        }
    }

    /// 单发探针：**一次只买一张票、马上取清单**，可重复多次（每次间隔由调用方控制）。
    /// 票 vs 客户端：把**原版的票**喂给**我们的 HTTP 栈**，并排比对两边 query 的字段。
    ///
    /// 用途（2026-12-14）：真机上出现「原版同一分钟 200 / 我们 403」的分裂，而同一个
    /// 签名地址用 curl 拉也是 403 —— 说明问题不在 HTTP 客户端。剩下两个可能：
    /// ① 我们的票字节与原版不同；② 我们拼的 query 与原版不同。
    /// 这个探针把两者分开：字段表逐项比对（随机字段打码），再拿原版的票发我们的请求。
    ///
    /// 先跑一次 Swift 取证工具产票（它同时把取票地址落到 /tmp/kt-swift-api.txt）：
    /// ```sh
    /// /tmp/kt-swift-probe 2024078201     # 产出 /tmp/kt-swift-ticket.txt
    /// cargo test probe_ticket_ab -- --ignored --nocapture
    /// ```
    #[test]
    #[ignore = "要联网 + 先跑 /tmp/kt-swift-probe，手动跑"]
    fn probe_ticket_ab() {
        let Some(ch) = channels::by_id("cctv1") else { return };

        // ---- ① 字段表比对（随机字段打码，其余逐字对齐）----
        let ours = ticket_url(&ch);
        let masked = |q: &str| -> Vec<String> {
            q.split('&')
                .map(|kv| {
                    let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
                    match k {
                        "cKey" | "guid" | "fntick" | "flowid" => format!("{k}=<随机>"),
                        // spvcode 的 %3D 是 base64 padding 的编码形态，值要一起看
                        _ => format!("{k}={v}"),
                    }
                })
                .collect()
        };
        if let Ok(swift) = std::fs::read_to_string("/tmp/kt-swift-api.txt") {
            let swift_q = swift.trim().split_once('?').map(|(_, q)| q).unwrap_or("");
            let our_q = ours.split_once('?').map(|(_, q)| q).unwrap_or("");
            let (a, b) = (masked(swift_q), masked(our_q));
            println!("[字段比对] 原版 {} 项 / 我们 {} 项", a.len(), b.len());
            if a == b {
                println!("[字段比对] 完全一致（除 4 个随机字段）");
            } else {
                for (i, (x, y)) in a.iter().zip(b.iter()).enumerate() {
                    if x != y {
                        println!("[字段比对] 第{i}项不同：原版 {x} ≠ 我们 {y}");
                    }
                }
                if a.len() != b.len() {
                    println!("[字段比对] 项数不同：原版 {a:?} / 我们 {b:?}");
                }
            }
        } else {
            println!("[字段比对] 没有 /tmp/kt-swift-api.txt，先跑 /tmp/kt-swift-probe");
        }

        // ---- ② 原版的票 + 我们的请求 ----
        let Ok(text) = std::fs::read_to_string("/tmp/kt-swift-ticket.txt") else {
            println!("[借票] 没有 /tmp/kt-swift-ticket.txt");
            return;
        };
        let mut it = text.lines();
        let foreign = ticket::Ticket {
            ckey: it.next().unwrap_or("").trim().to_string(),
            guid: it.next().unwrap_or("").trim().to_string(),
            timestamp: it.next().unwrap_or("0").trim().parse().unwrap_or(0),
            flow_id: it.next().unwrap_or("").trim().to_string(),
        };
        let age = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0)
            .saturating_sub(foreign.timestamp);
        println!("[借票] 这张票签出 {age} 秒前（票有时效，>60 秒就没意义了）");

        for (label, t) in [("原版票", foreign), ("自家票", ticket::make(ch.cnlid))] {
            let url = ticket_url_for(&ch, &t, false);
            let Some(r) = http_get_with(&url, 10, &[("User-Agent", "qqlive"), ("Accept", "application/json")]) else {
                println!("[借票] {label} 取票接口连不上");
                continue;
            };
            let body = String::from_utf8_lossy(&r.body).into_owned();
            let json: serde_json::Value = serde_json::from_str(&body).unwrap_or_default();
            let play = json.get("playurl").and_then(|v| v.as_str()).unwrap_or("");
            println!(
                "[借票] {label} 取票 iretcode={} · 主地址主机={}",
                json.get("iretcode").and_then(|v| v.as_i64()).unwrap_or(-1),
                host_of(play)
            );
            if play.is_empty() {
                continue;
            }
            match http_get(play, 10) {
                Some(m) => println!("[借票] {label} 用我们的 HTTP 栈取清单 → {} · {} 字节", m.status, m.body.len()),
                None => println!("[借票] {label} 清单连接失败"),
            }
        }

        // ---- ③ 同一条地址，三方对照 ----
        //
        // 这是把「变量」压到只剩 HTTP 客户端的一步：地址由原版签出、原版自己已经 200 过
        // （见 /tmp/kt-swift-probe 的输出），外部再补一次 curl，我们再拉一次。
        //   swift 200 / curl 200 / ureq 403  → 差异只可能在 TLS 或 HTTP 版本
        if let Ok(url) = std::fs::read_to_string("/tmp/kt-swift-url.txt") {
            let url = url.trim().to_string();
            println!("[三方] 地址主机={}", host_of(&url));
            match http_get(&url, 10) {
                Some(m) => {
                    println!("[三方] ureq → {} · {} 字节", m.status, m.body.len());
                    if m.status != 200 {
                        println!("[三方] ureq 报文开头：{}", String::from_utf8_lossy(&m.body[..m.body.len().min(200)]));
                    }
                }
                None => println!("[三方] ureq 连接失败"),
            }
        }
    }

    /// 线缆取证：把 ureq 的**原始请求字节**发到本地回显端口，与 curl 的逐字节比对。
    ///
    /// 为什么需要它（2026-12-14）：同一条签名地址、同一秒，URLSession 200 / curl 200 /
    /// ureq 403。要修就得先知道 ureq 多发了（或少发了）什么 —— HTTPS 两头都看不见。
    /// 配合 `/tmp/wire_echo.py`（见 docs 里的复现命令）能把两边请求头摊平。
    #[test]
    #[ignore = "需要本地回显端口 18081，手动跑"]
    fn probe_wire_bytes() {
        let r = agent()
            .get("http://127.0.0.1:18081/b")
            .timeout(Duration::from_secs(5))
            .set("User-Agent", "qqlive")
            .set("Accept", "application/vnd.apple.mpegurl,application/json,*/*")
            .set("Referer", "https://live.cctv.cn/")
            .call();
        println!("[wire] ureq 结果：{:?}", r.map(|x| x.status()));
    }

    #[test]
    #[ignore = "要联网，手动跑"]
    fn probe_single_shot() {
        let Some(ch) = channels::by_id("cctv1") else { return };
        let t0 = Instant::now();
        // 先看接口到底怎么答的：iretcode 0=成功、32=权限验证失败、14=uri 格式出错
        let api = ticket_url(ch);
        if let Some(r) = http_get_with(&api, 10, &[("User-Agent", "qqlive"), ("Accept", "application/json")]) {
            let text = String::from_utf8_lossy(&r.body).into_owned();
            let code = serde_json::from_str::<serde_json::Value>(&text)
                .ok()
                .and_then(|j| j.get("iretcode").and_then(|v| v.as_i64()))
                .unwrap_or(-1);
            println!("[单发] 接口 iretcode={code} {}", &text[..text.len().min(90)]);
        }
        let (urls, err) = request_play_urls_for(ch, false);
        let api_ms = t0.elapsed().as_millis();
        if urls.is_empty() {
            println!("[单发] 取票失败 {api_ms}ms：{err}");
            return;
        }
        // playurl 的 svrtime 与本地时钟的差 —— 显著落后就说明签名时的「现在」是旧的，
        // 而 CDN 只认新鲜签名（这是 403 最像的一种成因）
        if let Some(sv) = urls[0]
            .split("svrtime=")
            .nth(1)
            .and_then(|rest| rest.split('&').next())
            .and_then(|v| v.parse::<i64>().ok())
        {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);
            println!("[单发] svrtime 与本机时钟差 {} 秒", now - sv);
        }
        let t1 = Instant::now();
        match http_get(&urls[0], 10) {
            Some(r) => {
                println!(
                    "[单发] 取票 {api_ms}ms → 清单 {} · {} 字节 · {}ms",
                    r.status,
                    r.body.len(),
                    t1.elapsed().as_millis()
                );
                // 403 的**内容**才是判据：WAF 的不同规则回不同的错误体，只看状态码等于白查。
                // 现在这条是 Tengine 的通用拒绝页 —— 也就是说请求在 CDN 的边缘节点就被
                // 挡了，连 HLS 处理都没到。同一刻 Swift 版 URLSession 走本地路径同样 403
                // 同一报文，所以这一跳 403 = 上游风控，不是我们的客户端问题。
                if r.status != 200 {
                    println!("[单发] 403 报文：{}", String::from_utf8_lossy(&r.body));
                    println!("[单发] 签名地址：{}", urls[0]);
                }
            }
            None => println!("[单发] 清单连接失败"),
        }
    }

    /// 一次性网络探针（`--ignored`，要联网，不进常规测试）。
    ///
    /// 用途：区分「清单 403 是上游风控」还是「我们这边的请求有问题」。
    /// 2026-12-13 现场就是这个二选一卡住了：同一台机器、同一出口 IP、同一分钟，
    /// Swift 版本地路径拿得到清单（`/seg/` 改写地址齐全），Rust 版全频道 403。
    ///
    /// 二分法：先让 Swift CLI（`/tmp/ktprobe/main.swift`，走 URLSession）把票据落盘，
    /// 这里用**同一张票**发同样请求 —— 票一样还 403，问题就在 HTTP 客户端；
    /// 票一样就 200，问题就在票据字节。
    ///
    /// ```sh
    /// cargo test probe_manifest_http -- --ignored --nocapture
    /// ```
    #[test]
    #[ignore = "要联网，手动跑"]
    fn probe_manifest_http() {
        // Swift CLI 落盘的票据：cKey / guid / fntick / flowid 四行
        let foreign = std::fs::read_to_string("/tmp/kt-swift-ticket.txt").ok().map(|text| {
            let mut it = text.lines();
            ticket::Ticket {
                ckey: it.next().unwrap_or("").trim().to_string(),
                guid: it.next().unwrap_or("").trim().to_string(),
                timestamp: it.next().unwrap_or("0").trim().parse().unwrap_or(0),
                flow_id: it.next().unwrap_or("").trim().to_string(),
            }
        });

        // 交叉验证：ureq 去取「Swift 那边生成、curl 已确认能 200」的地址。
        // ureq 也 200 → 客户端没问题，是我们拿到的地址有问题
        // ureq 403     → 客户端有问题
        if let Ok(u) = std::fs::read_to_string("/tmp/kt-fetch-url.txt") {
            let u = u.trim().to_string();
            let combos: Vec<(&str, Vec<(&str, &str)>)> = vec![
                ("裸（无任何头）", vec![]),
                ("只 UA=qqlive", vec![("User-Agent", "qqlive")]),
                ("只 Accept", vec![("Accept", "application/vnd.apple.mpegurl,application/json,*/*")]),
                ("只 Referer", vec![("Referer", "https://live.cctv.cn/")]),
                ("UA+Accept", vec![
                    ("User-Agent", "qqlive"),
                    ("Accept", "application/vnd.apple.mpegurl,application/json,*/*"),
                ]),
                ("UA+Accept+Referer（现行）", vec![
                    ("User-Agent", "qqlive"),
                    ("Accept", "application/vnd.apple.mpegurl,application/json,*/*"),
                    ("Referer", "https://live.cctv.cn/"),
                ]),
            ];
            for (label, headers) in combos {
                match http_get_with(&u, 10, &headers) {
                    Some(r) => println!("[交叉] {label:28} → {} · {} 字节", r.status, r.body.len()),
                    None => println!("[交叉] {label:28} → 连接失败"),
                }
            }
        }

        // ③ 线缆取证：把同一个 query 发到本地回显端口，看 ureq 究竟发出什么字节。
        //    GUI/HTTPS 两头都看不到 URL 的真实形态，只能让 ureq 往明文端口发一次。
        if let Some(ch) = channels::by_id("cctv1") {
            let real = ticket_url(ch);
            let query = real.split_once('?').map(|(_, q)| q.to_string()).unwrap_or_default();
            let echo = format!("http://127.0.0.1:18080/?{query}");
            let _ = std::fs::write("/tmp/kt-intended-query.txt", &query);
            let _ = agent().get(&echo).timeout(Duration::from_secs(3)).call();
        }

        // ② 用 Swift 刚生成的**完整取票地址**（含它的 cKey/guid/fntick/flowid），
        //    由 ureq 去取票 + 取清单。查询串完全一致还 403，就说明差异在 randoms 之外。
        if let Ok(api) = std::fs::read_to_string("/tmp/kt-swift-api.txt") {
            let api = api.trim().to_string();
            match http_get_with(&api, 10, &[("User-Agent", "qqlive"), ("Accept", "application/json")]) {
              Some(r) => {
                let text = String::from_utf8_lossy(&r.body).into_owned();
                println!("[交叉②] 取票 HTTP {} · {:.120}", r.status, text.replace('\n', " "));
                if let Ok(json) = serde_json::from_str::<serde_json::Value>(&text) {
                    if let Some(play) = json.get("playurl").and_then(|v| v.as_str()) {
                        let _ = std::fs::write("/tmp/kt-rust-from-swift-url.txt", play);
                        match http_get(play, 10) {
                            Some(m) => println!("[交叉②] ureq 走 Swift 取票地址 → 清单 {} · {} 字节", m.status, m.body.len()),
                            None => println!("[交叉②] 清单请求失败"),
                        }
                    }
                }
              }
              None => println!("[交叉②] 取票连接失败"),
            }
        }

        for id in ["cctv1"] {
            let Some(ch) = channels::by_id(id) else { continue };

            for (label, t) in [
                ("自家票据", ticket::make(ch.cnlid)),
                ("Swift 票据", foreign.clone().unwrap_or_else(|| ticket::make(ch.cnlid))),
            ] {
                let api = ticket_url_for(ch, &t, false);
                let _ = std::fs::write("/tmp/kt-rust-api.txt", &api);
                match agent().get(&api).set("User-Agent", "qqlive").set("Accept", "application/json").call() {
                    Ok(r) => {
                        let body = r.into_string().unwrap_or_default();
                        let _ = std::fs::write("/tmp/kt-rust-json.txt", &body);
                        println!("\n=== {id} {label} 取票 → 响应 {:.160}", body.replace('\n', " "));
                    }
                    Err(e) => println!("\n=== {id} {label} 取票接口错误 {e}"),
                }
                let (urls, err) = request_play_urls_with(ch, &t, false);
                println!("    {label}：{} 个地址 {}", urls.len(), if urls.is_empty() { &err } else { "" });
                let mint_only = std::path::Path::new("/tmp/kt-mint-only").exists();
                for u in urls.iter().take(1) {
                    // 落盘必须在 mint_only 之前：否则只取票那一轮会把上一次的旧地址
                    // 留在磁盘上，后续 curl 复验的是个过期 URL —— 白白怀疑错方向。
                    let _ = std::fs::write("/tmp/kt-rust-url.txt", u);
                    if mint_only { continue; }
                    match http_get(u, 10) {
                        Some(r) => println!(
                            "      清单 GET → {} · {} 字节 · 开头 {}",
                            r.status,
                            r.body.len(),
                            String::from_utf8_lossy(&r.body[..r.body.len().min(60)]).replace('\n', " ")
                        ),
                        None => println!("      清单 GET → 连接失败"),
                    }
                }
            }
        }
    }

    /// 把一个分片地址逐个 IP 钉死下载（/tmp/one_url.txt），定位「哪些边缘节点会中途 reset」。
    #[test]
    #[ignore = "要联网；按 IP 逐个下载 /tmp/one_url.txt 里的地址"]
    fn probe_url_by_ip() {
        use std::net::ToSocketAddrs;
        let Ok(url) = std::fs::read_to_string("/tmp/one_url.txt") else { return };
        let url = url.trim().to_string();
        let host = host_of(&url);
        let mut addrs: Vec<std::net::SocketAddr> = match format!("{host}:443").to_socket_addrs() {
            Ok(a) => a.collect(),
            Err(e) => { println!("[byip] 解析失败 {e}"); return; }
        };
        addrs.sort_by_key(|a| a.is_ipv6());
        for a in addrs.into_iter().filter(|a| a.is_ipv4()) {
            let pinned = a;
            let ag = ureq::AgentBuilder::new()
                .timeout(Duration::from_secs(20))
                .resolver(move |_: &str| Ok(vec![pinned]))
                .build();
            let mut req = ag.get(&url).timeout(Duration::from_secs(12));
            for (k, v) in SEG_HEADERS {
                req = req.set(k, v);
            }
            let t0 = Instant::now();
            let out = match req.call() {
                Ok(r) => {
                    let cl = r.header("Content-Length").and_then(|v| v.parse::<usize>().ok());
                    let mut body = Vec::new();
                    use std::io::Read;
                    match r.into_reader().take(8 * 1024 * 1024).read_to_end(&mut body) {
                        Ok(_) => format!("200 {} cl={:?} ok={}", body.len(), cl, cl.map(|c| c == body.len()).unwrap_or(true)),
                        Err(e) => format!("200 读 body 失败: {}", short_err(&e.to_string())),
                    }
                }
                Err(ureq::Error::Status(code, _)) => format!("HTTP {code}"),
                Err(e) => format!("错误 {}", short_err(&e.to_string())),
            };
            println!("[byip] {a:<24} {}ms {}", t0.elapsed().as_millis(), out);
        }
    }

    /// 把自家票据的取票接口原始响应落盘（/tmp/rs_api.json），与 Python 版 /tmp/py_api.json 对比字段。
    #[test]
    #[ignore = "要联网，手动跑；对比取票响应字段"]
    fn probe_ticket_json() {
        let Some(ch) = channels::by_id("hnws") else { return };
        let t = ticket::make(ch.cnlid);
        let api = ticket_url_for(ch, &t, true);
        dump_probe_file("/tmp/rs_query.txt", api.split_once('?').map(|(_, q)| q.to_string()).unwrap_or_default());
        if let Some(r) = http_get_with(&api, 12, &[("User-Agent", "qqlive"), ("Accept", "application/json")]) {
            dump_probe_file("/tmp/rs_api.json", &r.body);
            if let Ok(json) = serde_json::from_slice::<serde_json::Value>(&r.body) {
                let keys: Vec<&String> = json.as_object().map(|o| o.keys().collect()).unwrap_or_default();
                println!("[api] keys={keys:?}");
                let mut us = String::new();
                if let Some(u) = json.get("playurl").and_then(|v| v.as_str()) { us.push_str(u); us.push('\n'); }
                if let Some(arr) = json.get("backurl_list").and_then(|v| v.as_array()) {
                    for it in arr {
                        let u = it.as_str().map(|s| s.to_string()).or_else(|| it.get("url").and_then(|v| v.as_str()).map(|s| s.to_string()));
                        if let Some(u) = u { us.push_str(&u); us.push('\n'); }
                    }
                }
                dump_probe_file("/tmp/rs_urls.txt", &us);
                for k in ["irencode", "iretcode", "errinfo", "cdn_name", "playback", "http_header", "vkey_renew_interval"] {
                    if let Some(v) = json.get(k) {
                        println!("[api] {k} = {}", v.to_string().chars().take(150).collect::<String>());
                    }
                }
            }
        } else {
            println!("[api] 取票失败");
        }
    }

    /// 时移整链路复现：取票 → 清单 → 逐片下载，把每步的细节打出来。
    /// 排查「App 里时移分片一直读 body 失败、但直接 curl 同一批新地址却 200」用。
    #[test]
    #[ignore = "要联网，手动跑；时移整链路逐片打印"]
    fn probe_timeshift_cycle() {
        let Some(ch) = channels::by_id("hnws") else { return };
        let mut st = Slot { timeshift: true, ..Slot::default() };
        for round in 0..4 {
            let t0 = Instant::now();
            let ok = refresh(&mut st, ch);
            println!(
                "[cycle] round={round} ok={ok} took={}ms tickets={} prefetched_sid={:?} first_sid={} err={}",
                t0.elapsed().as_millis(),
                st.tickets,
                st.prefetched_sid,
                st.first_sid,
                st.last_error
            );
            let sids: Vec<String> = st
                .manifest
                .lines()
                .map(str::trim)
                .filter(|l| l.starts_with("/seg/"))
                .filter_map(|l| l.rsplit('/').next().and_then(|t| t.split('.').next()).map(str::to_string))
                .collect();
            println!("   manifest sids: {sids:?}");
            let mut dump = String::new();
            for sid in &sids {
                if let Some((u, at)) = st.sid_map.get(sid) {
                    let tail: String = u.chars().rev().take(110).collect::<String>().chars().rev().collect();
                    println!("   map {sid} age={}ms …{tail}", age(Some(*at)).as_millis());
                    dump.push_str(u);
                    dump.push('\n');
                }
            }
            dump_probe_file("/tmp/tscycle_urls.txt", &dump);
            for sid in &sids.clone() {
                let t1 = Instant::now();
                let got = fetch_segment(&mut st, sid, 2);
                match got {
                    Some(b) => println!("   fetch {sid} → {} 字节 · {}ms", b.len(), t1.elapsed().as_millis()),
                    None => {
                        println!("   fetch {sid} → 失败 {}ms diag={}", t1.elapsed().as_millis(), st.seg_diag);
                        for sid in &sids {
                            if let Some((u, _)) = st.sid_map.get(sid) {
                                println!("     dump {sid}: {u}");
                            }
                        }
                    }
                }
            }
            std::thread::sleep(Duration::from_secs(4));
        }
    }
}
