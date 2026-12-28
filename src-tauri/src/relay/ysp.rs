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
//! 2026-12-13 补一处：
//!   **连接复用**：原来每个请求都 `AgentBuilder::new()` 建一个新 agent，等于每次
//!   都新开 TCP + TLS。HLS 换一个台至少两次请求（清单 + 首片），光握手就白扔
//!   100~300ms。Swift 版用一条 URLSession（keep-alive，每主机 4 连接）。
//!
//! ## 2026-12-18：只用本地路径，**不再访问远程中继**（用户裁定）
//!
//! 本进程不再向远程中继主机发任何请求：启动预热（`warm_remote`）、清单回退
//! （`fetch_remote`）、熔断期改走远程 —— 全部删除，代码里也不再有那个地址。
//! 本地路径拿不到可信清单就如实回 502，原因只写本地这一条。
//! 票池 / 票据复用 / 单频道 403 冷却 / 进程级闸门 / 分片预算这些「别把上游打疼」的
//! 约束保留，它们本来就和远程无关。
//!
//! ## 2026-12-28（对齐 mac v2.1.8）：时移直播（实验性，`?ts=1`）
//!
//! 对齐 akiralereal/iptv v5.30（mac 端 2026-12-27 落地）：取票时 `playbacktime = now - 20`，
//! 官方回 `*-playback-cdn.ysp.cctv.cn` 的 5 片滑动清单（体感晚 70~90 秒）；同一张票重复拉
//! 清单窗口随直播边缘滑动。与实时直播各占一个 Slot（`ts:<频道>`），分片地址带 `?ts=1`。
//! 官方忽略 playbacktime 回实时清单时直接报「未提供时移直播」，不混播。
//! 时移槽专属的两条本地快路：
//!   ① 分片缓存（`seg_cache`，最近 `SEG_CACHE_LIMIT` 片）：mpv 跳片/重载清单后会重复点名同一片；
//!   ② 窗口校验（`in_window`）：sid 不在当前清单窗口里直接 502，不去上游白撞一次必败的请求。
//! 时移槽**不换票重试、也不记死片 / 不判分片路不通**：5 片窗口约 25 秒，旧片滑出后上游
//! 一定 reset，失败就 502 让播放器重载清单拿新窗口（mac 实测「秒回 502 冷却」反而让 ffmpeg
//! 几毫秒内耗光重试直接跳片，真实去上游 1~2 秒反倒留出坏窗口恢复时间）。
//! 实时槽的路径完全不动（原有换票限频、死片负缓存、分片路不通判定全部保留）。
//!
//! 时移 CDN `*-playback-cdn.ysp.cctv.cn` 在 mac 实测：IPv6 边缘读 body 到 100~700KB 就被
//! reset、IPv4 完整；这里解析结果同样 IPv4 优先并每次解析轮转起点（多节点多一条活路）。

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
/// 时移直播（对齐 mac v2.1.8）：取票时 `playbacktime = now - 20s`，返回官方时移通道
/// （`*-playback-cdn.ysp.cctv.cn`）的 5 片滑动清单（约 25 秒窗口）。20 秒取自
/// akiralereal/iptv v5.30 实测：加上窗口与播放器缓冲，体感比实时晚 70~90 秒。
/// 同一张票反复拉清单会跟着直播边缘滑动，延迟不会越拖越久。
const TIMESHIFT_OFFSET_SECS: u64 = 20;
/// 时移分片缓存保留片数：mpv 跳片/重载清单时会把同一片再要一遍，直接回内存里的那份，
/// 不再打上游（时移 CDN 对同一地址的密集重复请求很容易直接 reset）。
const SEG_CACHE_LIMIT: usize = 4;

/// 进程级「本地路径」闸门（2026-12-18 二次重做：从"403 熔断器"升级为三态状态机）。
///
/// ## 为什么重做
///
/// 原来只有一条规则：连续两次「买到票、清单仍 403」→ 熔断 90 秒。它只管了**清单层**，
/// 而 2026-12-18 下午的真实故障是另一种形状：**票照发、清单照 200，分片层整段 502**
/// （dfws 等中继台）。于是每个台各自走一遍 →
///   清单成功(买 1 张票) → 2 片死 → 「分片路不通」45 秒 → **45 秒一到**又放行本地刷新
///   → 再买 1 张票 → 再把一份"分片已经死了"的本地清单交给 mpv → 再黑一次。
/// 冷却到期没有任何"先验证再放行"的关卡，换台只是把这套循环在每个台上重放一遍，
/// 每 45 秒烧一张票、每 45 秒让播放器再撞一次南墙。
///
/// ## 规则（对照同类软件）
///
/// 与 IPTVnator `host-connectivity-guard` 同构（FAILURE_THRESHOLD / OPEN_DURATION /
/// 半开只放一个请求），冷却时长按连续失败次数翻倍（Dispatcharr RateLimitGuard 的
/// 60→600 s 退避同思路，这里 60→120→240→**300 s** 封顶，与单频道 403 冷却同值）：
///
/// | 状态 | 进入条件 | 期间的请求 |
/// |---|---|---|
/// | `Closed` 闭合 | 初始 / 探测通过 | 正常本地优先（缓存、刷新、取票照旧） |
/// | `Open` 断开 | 连续 2 次失败（403 或 分片连灭判定），或半开探测失败 | **零取票、零本地刷新、零本地清单**：一律回 502 + 「熔断冷却中（还剩 N 秒）」 |
/// | `HalfOpen` 半开 | `Open` 到期后的**第一个**请求（单张入场券） | 只允许它做一次探测：本地刷新 **且必须真取到一片分片（HTTP 200）**；成功 → `Closed`；失败 → 回 `Open` 并**续期更久**。其他并发请求在探测期间一律视为冷却中 |
///
/// 关键点：**探针的判据是分片，不是清单**。原来的 `record(ok)` 是拿"清单刷新成功"
/// 当恢复信号 —— 而分片 502 的时候清单一直是成功的，这正是 45 秒循环的根。
const GATE_FAILS: u32 = 2;
/// 首次断开的冷却时长（原 `BREAKER_OPEN` 90 s；首次收到 60 s，给上游风控窗口一个更短的
/// 恢复观察点，但每次失败探测都会翻倍，最长 300 s）。
const GATE_OPEN_BASE: Duration = Duration::from_secs(60);
/// 连续失败时冷却上限（与单频道 403 冷却同值：上游风控窗口的实测上限）。
const GATE_OPEN_MAX: Duration = Duration::from_secs(300);
/// 半开探测的「在途」时限：探测开始后这么久还没结论（线程崩了/被阻塞），允许下一个请求接替探测。
const GATE_PROBE_STALE: Duration = Duration::from_secs(20);

/// 第 `fails` 次连续失败后这次断开要冷却多久：60 → 120 → 240 → 300 → 300…
fn gate_cooldown(fails: u32) -> Duration {
    let step = fails.saturating_sub(GATE_FAILS).min(8);
    let mult = 1u32.checked_shl(step).unwrap_or(u32::MAX);
    GATE_OPEN_BASE.saturating_mul(mult).min(GATE_OPEN_MAX)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GateState {
    Closed,
    Open { until: Instant },
    HalfOpen { since: Instant },
}

/// 一次 `admit` 的裁决。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GateAdmit {
    /// 闭合：按常规本地优先处理。
    Normal,
    /// 半开：本次请求是唯一探针，必须验到真分片才算通过。
    Probe,
    /// 不放行本地：`wait` 后重试（`probing` = 别人正在探测，等待是探测在途时限）。
    Blocked { wait: Duration, probing: bool },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct GateFail {
    /// 这次失败是否导致（或续期）断开。
    opened: bool,
    /// 断开时长了多久（仅 `opened` 时有意义）。
    open_for: Duration,
    /// 连续失败次数。
    fails: u32,
}

#[derive(Debug)]
struct PathGate {
    state: GateState,
    fails: u32,
}

impl Default for PathGate {
    fn default() -> Self {
        PathGate { state: GateState::Closed, fails: 0 }
    }
}

impl PathGate {
    /// 申请一次本地路径入场。`Open` 到期后的第一个调用方转成 `HalfOpen` 并拿到探针资格；
    /// 探测在途期间（< `GATE_PROBE_STALE`）其他调用方一律 `Blocked`。
    fn admit(&mut self, now: Instant) -> GateAdmit {
        match self.state {
            GateState::Closed => GateAdmit::Normal,
            GateState::Open { until } => {
                if now < until {
                    GateAdmit::Blocked { wait: until.duration_since(now), probing: false }
                } else {
                    self.state = GateState::HalfOpen { since: now };
                    GateAdmit::Probe
                }
            }
            GateState::HalfOpen { since } => {
                let elapsed = now.duration_since(since);
                if elapsed < GATE_PROBE_STALE {
                    GateAdmit::Blocked { wait: GATE_PROBE_STALE - elapsed, probing: true }
                } else {
                    self.state = GateState::HalfOpen { since: now };
                    GateAdmit::Probe
                }
            }
        }
    }

    /// 真取到一片分片（或半开探测验到分片）：回 `Closed`，失败计数清零。
    /// 返回是否是从「失败过 / 断开 / 半开」恢复过来的（只在那一下打恢复日志）。
    fn ok(&mut self) -> bool {
        let recovered = self.fails > 0 || !matches!(self.state, GateState::Closed);
        self.fails = 0;
        self.state = GateState::Closed;
        recovered
    }

    /// 记一次失败（403 刷新失败 / 分片连灭判定 / 半开探测失败）。
    /// 闭合态累计到 `GATE_FAILS` 才断开；半开态一次失败即断开并续期；**已断开态不重复累加**
    /// （断开前已在播的频道仍可能送来迟到的分片死讯，不能让它把冷却越推越长）。
    fn fail(&mut self, now: Instant) -> GateFail {
        if matches!(self.state, GateState::Open { .. }) {
            return GateFail { opened: false, open_for: Duration::ZERO, fails: self.fails };
        }
        let was_half_open = matches!(self.state, GateState::HalfOpen { .. });
        self.fails = self.fails.saturating_add(1);
        if self.fails < GATE_FAILS && !was_half_open {
            return GateFail { opened: false, open_for: Duration::ZERO, fails: self.fails };
        }
        let open_for = gate_cooldown(self.fails);
        self.state = GateState::Open { until: now + open_for };
        GateFail { opened: true, open_for, fails: self.fails }
    }
}

fn gate() -> &'static Mutex<PathGate> {
    static G: OnceLock<Mutex<PathGate>> = OnceLock::new();
    G.get_or_init(|| Mutex::new(PathGate::default()))
}

fn gate_admit(now: Instant) -> GateAdmit {
    gate()
        .lock()
        .map(|mut g| g.admit(now))
        .unwrap_or(GateAdmit::Blocked { wait: GATE_PROBE_STALE, probing: false })
}

fn gate_record_fail(now: Instant) -> GateFail {
    gate()
        .lock()
        .map(|mut g| g.fail(now))
        .unwrap_or(GateFail { opened: false, open_for: Duration::ZERO, fails: 0 })
}

/// 本地路径真取到一片分片：向闸门报成功。只有从「失败过 / 断开 / 半开」恢复时打一行日志。
fn gate_record_ok() {
    let recovered = gate().lock().map(|mut g| g.ok()).unwrap_or(false);
    if recovered {
        super::note("[ysp] 本地路径恢复可用（分片取到）→ 闸门闭合，回到本地优先");
    }
}

/// 同一频道两次「分片全灭 → 换票」的最小间隔。
///
/// 不限的话 mpv 一次失败会连着要好几片，每片都换一张票：真机日志里 cctv4 一个频道
/// 2 分钟烧掉 票#1→#15，加上别的台直接超过官方「每出口 IP 20 张/分钟」的额度 ——
/// 额度一超就是整条本地路径成片 403（连正常的台也一起被拒）。冷却期间直接回 502，
/// 让播放器下一轮清单/分片请求再来，票留给真正能救回来的那一次。
const RETICKET_GAP: Duration = Duration::from_secs(4);
/// 换票退避上限：连续换票（票刚换过、分片仍全灭）时间隔按 4 → 8 → 16 → …翻倍，封顶 60 秒。
///
/// 2026-12-18 12 时真机补的闸（原实现只有 4 秒固定闸）：cctv2 11:48 一次换台里分片连续
/// 全灭，mpv 每要一片就来戳一次 → 每 8~10 秒换一张票，票#1 一路烧到 #16，72.5 秒才出首帧。
/// 固定 4 秒闸挡不住「持续一分钟的 403 窗口」，额度被自己烧穿。换票后分片真能取到
/// （`reticket_streak` 清零）说明票是活的，才允许重新按 4 秒起步。
const RETICKET_MAX_GAP: Duration = Duration::from_secs(60);

/// 第 `streak` 次连续换票（0 = 本轮还没换过）之前至少要等多久。
fn reticket_gap(streak: u32) -> Duration {
    let shift = streak.min(4); // 4 秒 << 4 = 64 秒，已被上限盖住
    (RETICKET_GAP * (1u32 << shift)).min(RETICKET_MAX_GAP)
}

/// 「清单 200、分片却连续全灭」的判定门槛与窗口（2026-12-18 12 时补，见 §9.7 第 3 条）。
///
/// `manifest()` 原来只看清单刷没刷成功：11:52 cctv3 清单每 6 秒 200~300 ms 全部成功，
/// mpv 也 `file-loaded`，但分片层每片都 502 → 清单层 `local_trusted` 一直为真，永远把
/// 一份「分片已死」的清单交给播放器，表现是 15 秒无首帧 / 黑屏。现在把分片层的死活
/// 反馈回清单层：连续 `SEG_UNHEALTHY_FAILS` 片彻底取不到（含换票后仍失败 / 换票冷却中）
/// 就判定「本地分片路不通」，在 `SEG_UNHEALTHY_HOLD` 内清单层不再刷新/取票、直接回 502
/// （零取票）；任一分片成功即提前解除。
const SEG_UNHEALTHY_FAILS: u32 = 2;
const SEG_UNHEALTHY_HOLD: Duration = Duration::from_secs(45);

/// 一次分片请求最多试几个候选地址（`segment_candidates` 的上限）。
/// 2026-12-18 下午二次收紧：4 → 2（用户裁定「砍到 1 轮 × 2 候选」）。
/// 候选来自同一张票、同一份清单：已知地址 / 目录拼接 / 主备 CDN 换边，本质只有主、备两家；
/// 第 3、4 个只是同一路径的别名，打出去只多不少。
const SEG_CAND_LIMIT: usize = 2;
/// 正常通道的分片轮数（原为 2：第 2 轮等 700 ms 重试首位候选，赌「分片还没写完」）。
/// 2026-12-18 下午二次收紧为 1：上游拒绝是整段 403/502，等 700 ms 不会变好；
/// 真要换 CDN 家族靠的是「换票后 1 个候选」，不是原地重试。日志不记轮次，没有证据
/// 表明第 2 轮救回过任何一片。
const SEG_ROUNDS: u32 = 1;
/// 清单入库时「预取最新一片」的候选上限（只给 1 轮）。预取只是锦上添花，
/// 失败也不该按主路径的预算扇出白打上游。
const PREFETCH_CAND: usize = 2;
/// 分片级负缓存：一片彻底取不到后，这段时间内同一 sid 再来要直接 502（零上游请求）。
///
/// 2026-12-18 下午：mpv 对同一个失败 sid 会连要 2~3 次（hls 内部重试 + 重载清单），
/// 每次都是「2 轮 × ≤4 候选」的扇出；分片路已经不通时这就是纯白打上游，把一次
/// 「上游拒绝」续成持续几十秒的密集请求 —— 越打越拒，越拒越打。
const SID_DEAD_HOLD: Duration = Duration::from_secs(20);
/// 清单层 502 后的短退避：期内同一个台再来要清单，直接复述同一个 502（零上游请求）。
///
/// 换台失败后用户连点同一个台、或前端 `yspRelayHeal` 来探，都只允许每
/// `MANIFEST_FAIL_BACKOFF` 秒真打一次上游。取 12 秒是留给 `yspRelayHeal` 的：
/// 它在失败后 20 秒还会补探一次（20 > 12），那一次仍能真正探到上游。
const MANIFEST_FAIL_BACKOFF: Duration = Duration::from_secs(12);
/// 死片负缓存表的上限（超了按最旧的丢）。
const SID_DEAD_LIMIT: usize = 32;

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
    /// 上一次「分片全灭后换票」的时刻（换票限频用）。
    last_reticket_at: Option<Instant>,
    /// 连续换票次数（分片成功一次即清零），决定下一次换票要等多久，见 `reticket_gap`。
    reticket_streak: u32,
    /// 连续「一片都取不到」的次数（分片成功一次即清零），到 `SEG_UNHEALTHY_FAILS` 判定分片路不通。
    seg_fail_streak: u32,
    /// 「本地清单健康但分片路不通」的判定窗口；期内清单层直接 502（零取票），见 `SEG_UNHEALTHY_HOLD`。
    seg_unhealthy_until: Option<Instant>,
    /// 最近彻底取不到的分片：sid → 判定时刻。窗口内同片直接 502，不再扇出（见 `SID_DEAD_HOLD`）。
    sid_dead: HashMap<String, Instant>,
    /// 清单层 502 短退避的截止时刻与当时写好的 502 原文（期内原样复述，见 `MANIFEST_FAIL_BACKOFF`）。
    manifest_fail_until: Option<Instant>,
    fail_reason: String,
}

impl Slot {
    fn seg_unhealthy(&self, now: Instant) -> bool {
        matches!(self.seg_unhealthy_until, Some(t) if now < t)
    }

    fn sid_is_dead(&self, sid: &str, now: Instant) -> bool {
        matches!(self.sid_dead.get(sid), Some(t) if now.duration_since(*t) < SID_DEAD_HOLD)
    }

    /// 记一片「彻底取不到」：清过期 → 记入 → 超上限丢最旧的。
    fn mark_sid_dead(&mut self, sid: &str) {
        let now = Instant::now();
        self.sid_dead.retain(|_, t| now.duration_since(*t) < SID_DEAD_HOLD);
        self.sid_dead.insert(sid.to_string(), now);
        while self.sid_dead.len() > SID_DEAD_LIMIT {
            let Some(oldest) = self.sid_dead.iter().min_by_key(|(_, t)| **t).map(|(k, _)| k.clone()) else {
                break;
            };
            self.sid_dead.remove(&oldest);
        }
    }

    /// 清单层 502 退避期内？期内直接复述 `fail_reason`，一个上游请求都不发。
    fn manifest_backoff(&self, now: Instant) -> bool {
        matches!(self.manifest_fail_until, Some(t) if now < t)
    }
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
            last_reticket_at: None,
            reticket_streak: 0,
            seg_fail_streak: 0,
            seg_unhealthy_until: None,
            sid_dead: HashMap::new(),
            manifest_fail_until: None,
            fail_reason: String::new(),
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

    // 0) 刚判过 502 的短退避期：同台再来要清单直接复述原文，零上游请求（见 MANIFEST_FAIL_BACKOFF）。
    //    必须放在最前面 —— 连缓存命中判断都不进，因为此刻手里那份清单正是被判定「不可信」的那份。
    if st.manifest_backoff(Instant::now()) {
        return Response::text(502, &st.fail_reason);
    }

    // 0.5) 进程级闸门（见 PathGate）：撞本地路径之前先拿入场券。
    let now = Instant::now();
    let admit = gate_admit(now);

    // 闭合态的缓存快路：播放器常在一秒内连打两三次清单，缓存期内直接给。
    // 冷却 / 探测中不给（此刻手里那份本地清单正是被判定不可信的那份）。
    if matches!(admit, GateAdmit::Normal)
        && !st.manifest.is_empty()
        && age(st.manifest_at) < st.next_refresh_gap
        && !st.seg_unhealthy(now)
    {
        return Response::m3u8(&st.manifest);
    }

    // ---- 0.6) 闸门不放行本地：零取票、零本地刷新、不交本地清单，如实回 502 ----
    //
    // 这是对「45 秒循环」的根治：旧实现里冷却到期就无条件放行本地刷新 + 交本地清单，
    // 于是每个台每 45 秒烧一张票、让 mpv 再撞一次死分片。现在到期也只放一个探针，
    // 探针通过之前所有请求都停在这一支，票一张不花、错误文案如实写「还剩多少秒」。
    // 2026-12-18 起不再改走远程中继（用户裁定只用本地）：这里只回 502。
    if let GateAdmit::Blocked { wait, probing } = admit {
        let secs = (wait.as_secs() + u64::from(wait.subsec_millis() > 0)).max(1);
        let local_why = if probing {
            format!("半开探测进行中（最多再等 {secs} 秒，通过即恢复本地优先）")
        } else {
            format!("熔断冷却中（还剩 {secs} 秒）")
        };
        let reason = format!("央视频中继暂不可用：本地路径 {local_why}");
        st.fail_reason = reason.clone();
        st.manifest_fail_until = Some(Instant::now() + MANIFEST_FAIL_BACKOFF);
        super::note(&format!(
            "[ysp] {id} 回 502（{reason}）→ {} 秒内同台不再打上游（闸门不放行，零取票）",
            MANIFEST_FAIL_BACKOFF.as_secs()
        ));
        return Response::text(502, &reason);
    }

    // ---- 1) 本地路径（唯一路径，顺序与 Swift 版一致）----
    //
    // Normal = 常规刷新；Probe = 半开探测（闸门 Open 到期后的唯一探针，判据是分片）。
    let probing = matches!(admit, GateAdmit::Probe);
    let cooling = st.waf_cooldown_until.map(|t| now < t).unwrap_or(false);
    let throttled = age(st.last_attempt_at) < st.next_refresh_gap;
    let seg_unhealthy = st.seg_unhealthy(now);

    let mut local_failed = false;
    let mut probe_failed = false;
    // 探针不看单频道节流/冷却：整个进程只放这一张入场券，白白耗掉等于永远探不到结论。
    let can_refresh = probing || (!cooling && !throttled && !seg_unhealthy);
    if can_refresh {
        st.last_attempt_at = Some(Instant::now());
        let ok = refresh(&mut st, ch);
        let local_ms = t0.elapsed().as_millis();
        // 节奏抖动：固定间隔的轮询是机器特征，下一次换个随机节奏（3.5~7 秒）
        st.next_refresh_gap = Duration::from_millis(3500 + (rand_u8() as u64) * 3500 / 255);
        let forbidden = !ok && st.last_error.contains("403");
        if forbidden {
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
        // 403 才计入闸门失败（接口拒绝 / 没节目 / 票池满不是风控，别误伤本地路径）。
        // 注意：清单刷新「成功」**不**向闸门报成功 —— 分片 502 的时候清单一直是成功的。
        let mut forbidden_fail: Option<GateFail> = None;
        if forbidden {
            let gf = gate_record_fail(Instant::now());
            if gf.opened {
                super::note(&format!(
                    "[ysp] 本地路径连续被 403 拒绝（连续第 {} 次）→ 闸门断开 {} 秒：期间所有频道清单回 502（零取票、零刷新），到点只放一个探针",
                    gf.fails,
                    gf.open_for.as_secs()
                ));
            }
            forbidden_fail = Some(gf);
        }
        local_failed = !ok;

        if probing {
            // 半开探测：清单刷不出来直接算失败；刷出来了还必须验到「真分片」。
            if !ok {
                probe_failed = true;
                let gf = forbidden_fail.unwrap_or_else(|| gate_record_fail(Instant::now()));
                super::note(&format!(
                    "[ysp] 半开探测 {id} 失败（本地清单没刷出来：{}）→ 闸门继续断开 {} 秒（连续第 {} 次失败，票#{}）",
                    st.last_error,
                    gf.open_for.as_secs(),
                    gf.fails,
                    st.tickets
                ));
            } else {
                // 判据是「这份刚刷出来的清单里，最后一片必须真能取到（HTTP 200 且有字节）」。
                // 入库时 prefetch 已经取过同一片的话直接复用，不重复发请求。
                let last = last_sid_in(&st.manifest, id);
                let validated = last.as_deref().and_then(|sid| {
                    if st.prefetched_sid == sid && st.prefetched.is_some() {
                        st.prefetched.clone()
                    } else {
                        fetch_segment(&mut st, id, sid, 1, 1)
                    }
                });
                match validated {
                    Some(buf) => {
                        if let Some(sid) = last {
                            st.prefetched_sid = sid;
                            st.prefetched = Some(buf);
                        }
                        segment_ok(&mut st);
                        gate_record_ok();
                        super::note(&format!(
                            "[ysp] 半开探测 {id} 通过（清单 200 + 分片可取）→ 闸门闭合，回到本地优先（票#{}）",
                            st.tickets
                        ));
                    }
                    None => {
                        probe_failed = true;
                        local_failed = true;
                        if let Some(sid) = last {
                            st.mark_sid_dead(&sid);
                        }
                        note_segment_dead(&mut st, id);
                        let gf = gate_record_fail(Instant::now());
                        super::note(&format!(
                            "[ysp] 半开探测 {id} 失败（清单能刷出，但分片取不到）→ 闸门继续断开 {} 秒（连续第 {} 次失败，票#{}）",
                            gf.open_for.as_secs(),
                            gf.fails,
                            st.tickets
                        ));
                    }
                }
            }
        }
    }

    // ---- 2) 本地清单可信（且不是刚失败 / 判不通）才直接用 ----
    let fresh = !st.manifest.is_empty() && age(st.manifest_at) < STALE_LIMIT;
    let local_trusted = fresh && !local_failed && !seg_unhealthy;
    if local_trusted {
        st.manifest_fail_until = None;
        st.fail_reason.clear();
        return Response::m3u8(&st.manifest);
    }

    // ---- 3) 本地拿不到可信清单 → 明确 502，**不再拿过期清单回 200** ----
    //
    // 2026-12-18 下午改（真机日志定位「越切越被风控」的主放大器）。原来这里是
    // `if fresh { return m3u8(stale) }`，理由是「好过黑屏」。但走到这一步时本地路径刚失败 /
    // 熔断 / 分片路不通，旧清单里的 sid 在上游已经取不到：mpv 拿到 200 会真的去要分片 →
    // 每片扇出全灭 → 触发换票重刷（又一轮）→ 15 秒看门狗判无首帧 →
    // 前端 yspRelayHeal 来探清单又拿到 200 → 再 loadfile 重来一遍。一次坏台切换就这样被放大成
    // 几十次上游请求，把「上游一时拒绝」撞成「持续拒绝」。
    // 现在 200 只代表「清单可信」（本地健康清单）；其余一律 502 并把本地原因写清楚，
    // yspRelayHeal 拿到 502 会把原因直接亮在画面上，不再重播。
    let local_why = if probe_failed {
        "半开探测失败（清单能刷出，但分片取不到）".to_string()
    } else if !st.last_error.is_empty() {
        st.last_error.clone()
    } else if seg_unhealthy {
        // 清单本身刷成功了（所以 last_error 是空的），但分片层已判定不通
        "分片连续不可用（清单正常）".to_string()
    } else {
        "上游无响应".to_string()
    };
    let reason = format!("央视频中继暂不可用：本地路径 {local_why}");
    st.fail_reason = reason.clone();
    st.manifest_fail_until = Some(Instant::now() + MANIFEST_FAIL_BACKOFF);
    crate::log::error("NEMO-REL-204", "relay.manifest.unavailable", reason.clone())
        .subsystem(crate::log::Subsystem::Relay)
        .field("channel", id.to_string())
        .emit();
    super::note(&format!(
        "[ysp] {id} 回 502（{reason}）→ {} 秒内同台不再打上游",
        MANIFEST_FAIL_BACKOFF.as_secs()
    ));
    Response::text(502, &reason)
}

/// 能不能直接交给播放器？**只验 `#EXTM3U` 头是不够的**（2026-12-14 实测）。
///
/// 「半个上游还活着」时会拿到一份看似正常的清单，但里面只有一条嵌套地址（master playlist）：
///
/// ```text
/// #EXTM3U
/// #EXT-X-STREAM-INF:...
/// /@<口令>/ysp-cast/cast/ysp-cctv8k.m3u8
/// ```
///
/// 那个绝对路径**不带主机**，播放器会按清单地址补出站内鉴权路径 —— 拿到就是
/// `HTTP error 401` + `Failed to open …` + `hls: parse_playlist error`，界面上表现为
/// 「开了又停 / 播放已结束」。日志里 80 次 401 全是这么来的。
///
/// 判据落到「有没有分片行」：我们要的是**媒体清单**，不是 master playlist。
/// 一条 `.ts` 分片都没有，就不是我们能用它播的东西，宁可当作失败。
/// 目前只在单测里用（运行时校验在 `ingest_manifest` 里直接看 `#EXTM3U` 头）。
#[cfg(test)]
fn is_media_playlist(text: &str) -> bool {
    if !text.trim_start().starts_with("#EXTM3U") {
        return false;
    }
    if text.contains("#EXT-X-STREAM-INF") {
        return false; // master playlist：指向别的清单，不是分片
    }
    text.lines().map(str::trim).any(|l| {
        !l.is_empty() && !l.starts_with('#') && (l.contains(".ts") || l.contains(".m4s"))
    })
}

/// 只给日志用：一句话说清「这份响应到底是什么」。
fn describe_playlist(text: &str) -> &'static str {
    let head = text.trim_start();
    if !head.starts_with("#EXTM3U") {
        "不是 HLS（上游错误文本或空响应）"
    } else if head.contains("#EXT-X-STREAM-INF") {
        "master playlist（指向其它清单）"
    } else {
        "清单里没有分片行"
    }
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
    let now = Instant::now();

    // 时移（对齐 mac v2.1.8）：先走本地快路，避开注定失败的上游请求。
    //  ① 分片缓存：mpv 跳片/重载清单后常把同一片再要一遍，直接回内存里那份，不再打上游；
    //  ② 不在当前窗口里的旧片：上游已经拿不到了，直接 502 让播放器跳过并重载清单。
    if st.timeshift {
        if let Some(data) = st.seg_cache.iter().find(|(k, _)| k == sid).map(|(_, v)| v.clone()) {
            return Response::ts(data);
        }
        if !in_window(&st.manifest, id, sid) {
            return Response::text(502, "segment unavailable");
        }
    }

    // 0) 已知死片（负缓存窗口内）或分片路不通窗口内：零上游请求直接 502。
    //    mpv 对同一片会连要 2~3 次；分片路不通时更不该再为每一片扇出探测。
    if st.sid_is_dead(sid, now) || st.seg_unhealthy(now) {
        return Response::text(502, "segment unavailable");
    }

    // 分片预算：每片固定「1 轮 × ≤2 候选」（主 / 备 CDN 各一，见 segment_candidates）。
    // 2026-12-18 晚移除「降级态降成 1 候选」：那会让一片失败后的每片只打上一个候选主机，
    // 备用 CDN 再也轮不到 —— 真机 cctv4 两候选落在同一主机、备边一次没试，就是这条 +
    // 候选截断顺序叠加出来的。
    if let Some(data) = fetch_segment(&mut st, id, sid, SEG_ROUNDS, SEG_CAND_LIMIT) {
        segment_ok(&mut st);
        gate_record_ok();
        st.sid_dead.remove(sid);
        if st.timeshift {
            cache_segment(&mut st, sid, &data);
        }
        return Response::ts(data);
    }

    // 时移（对齐 mac v2.1.8）：不换票重试、不记死片、不判分片路不通。时移分片是 5 片滑动
    // 窗口（约 25 秒），旧片滑出后上游一定 reset，换票只会把窗口再往前推（旧片更拿不回来）
    // 还白烧票；直接 502 让播放器重载清单拿新窗口、实时槽逻辑原样保留。
    if st.timeshift {
        let why = if st.seg_diag.is_empty() { String::new() } else { format!("（{}）", st.seg_diag) };
        let line = format!("[ysp] 分片 {id}/{sid} 时移取不到（不换票重试）");
        eprintln!("{line}{why}");
        crate::log::warn_code("NEMO-REL-205", "relay.segment.unavailable", line.clone())
            .subsystem(crate::log::Subsystem::Relay)
            .field("candidates", st.seg_diag.clone())
            .legacy_line(format!("{line}{why}"))
            .emit();
        return Response::text(502, "segment unavailable");
    }
    st.mark_sid_dead(sid);

    // 全灭：这张票所在的 CDN 家族这一侧都不给这片。换一张票会落到另一家 CDN，
    // 目录 hash 也跟着变 —— 这是唯一能拿到「另一家那份拷贝」的办法。
    // 票据复用下 refresh 默认复用旧票，所以必须先显式弃票。
    //
    // 但换票要限频：间隔随连续换票次数翻倍（4 → 8 → 16 → … 封顶 60 秒），冷却期内
    // 直接 502，不再烧一张。分片成功一次就清零重新起步。
    let gap = reticket_gap(st.reticket_streak);
    if !reticket_allowed(st.last_reticket_at, Instant::now(), gap) {
        eprintln!(
            "[ysp] 分片 {id}/{sid} 仍不可用（换票冷却中 {}s，连续第 {} 次）",
            gap.as_secs(),
            st.reticket_streak
        );
        segment_dead(&mut st, id);
        return Response::text(502, "segment unavailable");
    }
    st.last_reticket_at = Some(Instant::now());
    st.reticket_streak = st.reticket_streak.saturating_add(1);
    st.urls.clear();
    st.first_sid.clear();
    st.same_window = 0;
    st.reticket += 1;
    refresh(&mut st, ch);

    // 换票后的第二次尝试同样给「1 轮 × ≤2 候选」：新票对应新的 CDN 家族与目录，
    // 主 / 备两条边都要试（同样只给 1 轮）。
    if let Some(data) = fetch_segment(&mut st, id, sid, SEG_ROUNDS, SEG_CAND_LIMIT) {
        segment_ok(&mut st);
        gate_record_ok();
        st.sid_dead.remove(sid);
        return Response::ts(data);
    }
    let why = if st.seg_diag.is_empty() { String::new() } else { format!("（{}）", st.seg_diag) };
    let line = format!("[ysp] 分片 {id}/{sid} 在换票后仍不可用");
    eprintln!("{line}{why}");
    segment_dead(&mut st, id);
    crate::log::warn_code("NEMO-REL-205", "relay.segment.unavailable", line.clone())
        .subsystem(crate::log::Subsystem::Relay)
        .field("candidates", st.seg_diag.clone())
        .legacy_line(format!("{line}{why}"))
        .emit();
    Response::text(502, "segment unavailable")
}

/// 分片真取到了：清掉连续失败 / 换票计数与「分片路不通」标记。
fn segment_ok(st: &mut Slot) {
    st.reticket_streak = 0;
    st.seg_fail_streak = 0;
    st.seg_unhealthy_until = None;
}

/// 一片彻底取不到（两轮全灭 + 换票也救不回 / 在换票冷却里）：累计连续失败，够
/// `SEG_UNHEALTHY_FAILS` 片就把「分片路不通」窗口续到 `now + SEG_UNHEALTHY_HOLD`。
/// 返回 true 表示这次刚好跨过门槛（只在跨门槛那一下打一条判定日志，避免刷屏）。
fn note_segment_dead(st: &mut Slot, id: &str) -> bool {
    let now = Instant::now();
    st.seg_fail_streak = st.seg_fail_streak.saturating_add(1);
    if st.seg_fail_streak < SEG_UNHEALTHY_FAILS {
        return false;
    }
    let already = st.seg_unhealthy(now);
    st.seg_unhealthy_until = Some(now + SEG_UNHEALTHY_HOLD);
    if already {
        return false;
    }
    super::note(&format!(
        "[ysp] {id} 分片连续 {} 片不可用（清单却正常）→ 判定本地分片路不通，{} 秒内清单回 502（零取票），到点由闸门放一个探针",
        st.seg_fail_streak,
        SEG_UNHEALTHY_HOLD.as_secs()
    ));
    true
}

/// 一片彻底取不到之后：记频道级「分片路不通」窗口；刚好跨过门槛的那一下再向进程级
/// 闸门报一次失败 —— 这就是「清单 200、分片全灭」触发全局断开的入口（旧实现只设
/// 45 秒频道窗口，到期就无条件再买票、再交本地清单，于是每 45 秒黑一次）。
fn segment_dead(st: &mut Slot, id: &str) {
    if !note_segment_dead(st, id) {
        return;
    }
    let gf = gate_record_fail(Instant::now());
    if gf.opened {
        super::note(&format!(
            "[ysp] 闸门断开 {} 秒（连续第 {} 次失败）：期间所有频道清单回 502（零取票、零刷新）；到点只放一个探针，探针必须验到真分片才恢复本地优先",
            gf.open_for.as_secs(),
            gf.fails
        ));
    }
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
        let t0 = Instant::now();
        let Some(r) = http_get(url, 6) else {
            super::note(&format!(
                "[ysp] 清单 {id} 本地传输失败（{}ms · host={}）",
                t0.elapsed().as_millis(),
                host_of(url)
            ));
            last_error = "连接失败".into();
            continue;
        };
        let ms = t0.elapsed().as_millis();
        let ct = if r.content_type.is_empty() { "-" } else { r.content_type.as_str() };
        if r.status != 200 {
            super::note(&format!(
                "[ysp] 清单 {id} 本地 HTTP {}（{ms}ms · {}B · ct={ct} · host={} · body=\"{}\"）",
                r.status,
                r.body.len(),
                host_of(url),
                body_preview(&r.body, 160)
            ));
            last_error = format!("清单 HTTP {}", r.status);
            continue;
        }
        let text = String::from_utf8_lossy(&r.body).into_owned();
        if !text.trim_start().starts_with("#EXTM3U") {
            super::note(&format!(
                "[ysp] 清单 {id} 本地回的不是 HLS（{ms}ms · {}B · ct={ct} · host={} · body=\"{}\"）",
                r.body.len(),
                host_of(url),
                body_preview(&r.body, 160)
            ));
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
        //
        // 2026-12-18 下午挤水分：
        //   · 预取只给「1 轮 × ≤2 候选」（PREFETCH_CAND），失败即记死片、剔尾；
        //   · 分片层已经失败过（seg_fail_streak > 0）/ 分片路不通窗口内 / 正在换票重刷
        //     （reticket_streak > 0）→ **整个跳过预取**，清单原样交付。预取只是锦上添花，
        //     坏台上它只是每轮多打 2~8 发上游分片请求。
        let now = Instant::now();
        let outage = st.seg_fail_streak > 0 || st.seg_unhealthy(now) || st.reticket_streak > 0;
        if !outage {
            if let Some(last) = last_sid_in(&manifest, id) {
                if st.sid_is_dead(&last, now) {
                    manifest = trim_last_segment(&manifest);
                } else if let Some(buf) = fetch_segment(st, id, &last, 1, PREFETCH_CAND) {
                    st.prefetched_sid = last;
                    st.prefetched = Some(buf);
                } else {
                    st.mark_sid_dead(&last);
                    manifest = trim_last_segment(&manifest);
                    crate::log::debug(
                        "relay.segment.prefetch_failed",
                        format!("[ysp] {id} 最新片 {last} 未就绪 → 已从清单剔除"),
                    )
                    .subsystem(crate::log::Subsystem::Relay)
                    .code("NEMO-REL-207")
                    .emit();
                }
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

// MARK: - 分片

/// 取一片分片（轮次间隔递增：第 1 轮靠换 CDN 边解决节点抖动；`rounds > 1` 时第 2 轮等
/// 700 ms 只重试排最前那个候选 —— 2026-12-18 下午主路径已改为 `SEG_ROUNDS = 1`，保留循环
/// 只是给调用方留参数位）。
///
/// 请求预算（2026-12-18 下午二次收紧）：第 1 轮最多打 `max_cand` 个候选。正常片 1 发就中；
/// 坏片单次调用上限 **2 发**（原 4+1，再早是 2 轮 × 4 = 8 发）；降级态（1 轮 × 1 候选）1 发。
/// 之后换票重刷 + 再试 1 发（`segment()` 里的 `(1, 1)`）才是换 CDN 家族的那条路。
fn fetch_segment(st: &mut Slot, id: &str, sid: &str, rounds: u32, max_cand: usize) -> Option<Vec<u8>> {
    if st.prefetched_sid == sid {
        if let Some(buf) = &st.prefetched {
            return Some(buf.clone());
        }
    }

    let mut diag: Vec<String> = Vec::new();
    let urls = segment_candidates(st, sid, max_cand);
    if urls.is_empty() {
        super::note(&format!(
            "[ysp] 分片 {id}/{sid} 无候选地址（dir={} stream={} max={max_cand}）",
            st.dir, st.stream_id
        ));
        st.seg_diag = "无候选地址".into();
        return None;
    }
    // 时移槽每片只打一发（带失败原因）；实时槽仍走 http_get 的「换新连接重试一次」。
    let timeshift = st.timeshift;

    for round in 0..rounds {
        if round > 0 {
            std::thread::sleep(Duration::from_millis(700 * round as u64));
        }
        let take = if round == 0 { urls.len() } else { 1 };
        for (idx, url) in urls.iter().take(take).enumerate() {
            let host = host_of(url);
            let t0 = Instant::now();
            let got = if timeshift {
                http_get_result(url, 12, &SEG_HEADERS)
            } else {
                http_get(url, 12).ok_or_else(|| "传输失败/超时".to_string())
            };
            let r = match got {
                Ok(r) => r,
                Err(e) => {
                    diag.push(format!("{host}:{e}"));
                    super::note(&format!(
                        "[ysp] 分片 {id}/{sid} 轮{} 候选{}/{} host={host} → 传输失败（{e} · {}ms）",
                        round + 1,
                        idx + 1,
                        take,
                        t0.elapsed().as_millis()
                    ));
                    continue;
                }
            };
            let ms = t0.elapsed().as_millis();
            if r.status == 200 {
                // 上游偶尔给「200 + 半截 body」，比 content-length 短就换下一个候选，
                // 否则播放器拿到截断 TS（表现为 Packet corrupt）
                if let Some(len) = r.content_length {
                    if len != r.body.len() {
                        diag.push(format!("{host}:200 半截 {}≠{}", r.body.len(), len));
                        super::note(&format!(
                            "[ysp] 分片 {id}/{sid} 轮{} 候选{}/{} host={host} → HTTP 200 但长度不符（头 {len}B / 实收 {}B · {ms}ms）→ 换下一个候选",
                            round + 1,
                            idx + 1,
                            take,
                            r.body.len()
                        ));
                        continue;
                    }
                }
                super::note(&format!(
                    "[ysp] 分片 {id}/{sid} 轮{} 候选{}/{} host={host} → HTTP 200 · {}B · {ms}ms",
                    round + 1,
                    idx + 1,
                    take,
                    r.body.len()
                ));
                st.seg_diag.clear();
                st.prefer = host;
                return Some(r.body);
            }
            super::note(&format!(
                "[ysp] 分片 {id}/{sid} 轮{} 候选{}/{} host={host} → HTTP {} · {}B · {ms}ms{}",
                round + 1,
                idx + 1,
                take,
                r.status,
                r.body.len(),
                if r.status != 403 && r.status != 404 { " · 非 403/404，本轮直接放弃" } else { "" }
            ));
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

/// 分片全灭后能不能立刻换票：距上次换票不足 `gap` 就不换（`gap` 由 `reticket_gap` 给出）。
fn reticket_allowed(last: Option<Instant>, now: Instant, gap: Duration) -> bool {
    match last {
        Some(t) => now.duration_since(t) >= gap,
        None => true,
    }
}

/// 候选分片地址：已知绝对地址 / 当前目录拼接各配一条「换 CDN 边」（主机名加/去 `bk`），
/// 成对交错；上一片成功过的主机排前；**排完序再截断**。
///
/// 2026-12-18 晚修：原来是「先截断到 limit、后按 prefer 排序」，而 list 里 flip 出来的备边
/// 排在最后 —— 限 2 时两个候选落在同一主机，备用 CDN 一次没试过（真机 cctv4 分片连续 403）。
fn segment_candidates(st: &Slot, sid: &str, limit: usize) -> Vec<String> {
    // 先按来源凑出主边地址：sid_map 里的真实绝对地址 → 用当前目录拼
    let mut base: Vec<String> = Vec::new();
    if let Some((url, _)) = st.sid_map.get(sid) {
        base.push(url.clone());
    }
    if !st.dir.is_empty() && !st.stream_id.is_empty() {
        let built = format!("{}/{}-{}.ts", st.dir, st.stream_id, sid);
        if !base.contains(&built) {
            base.push(built);
        }
    }

    // 每个主边地址配成一对 [主边, 备边]，优先主机排每对第一位
    let mut pairs: Vec<Vec<String>> = Vec::new();
    for url in base {
        let mut pair = vec![url.clone()];
        if let Some(flipped) = flip_host(&url) {
            if !pair.contains(&flipped) {
                pair.push(flipped);
            }
        }
        if !st.prefer.is_empty() && pair.len() > 1 && host_of(&pair[0]) != st.prefer && host_of(&pair[1]) == st.prefer {
            pair.swap(0, 1);
        }
        pairs.push(pair);
    }
    if !st.prefer.is_empty() {
        pairs.sort_by_key(|pair| i32::from(host_of(&pair[0]) != st.prefer));
    }

    // 交错展开：一对的主边、备边相邻 —— 截 2 个时正好是「优先主机 + 另一家 CDN」
    let mut unique: Vec<String> = Vec::new();
    for pair in pairs {
        for url in pair {
            if !unique.contains(&url) {
                unique.push(url);
            }
        }
    }
    unique.truncate(limit.min(SEG_CAND_LIMIT));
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
    /// 仅用于日志：响应头 Content-Type（空串 = 对端没给）。
    content_type: String,
}

/// 仅用于日志：把响应正文压成一行并截到 `limit` 个字符。
///
/// 目的只有一个 —— 让 tick.log 能看出「对端到底回了什么」（例如上游的 200 + 一句中文
/// 错误、本地 CDN 的 403 拒绝页、或空响应）。因此只读、不改任何请求行为。
fn body_preview(bytes: &[u8], limit: usize) -> String {
    let text = String::from_utf8_lossy(bytes);
    let mut out = String::new();
    let mut taken = 0usize;
    for ch in text.chars() {
        if taken >= limit {
            out.push('…');
            break;
        }
        out.push(if ch.is_control() { ' ' } else { ch });
        taken += 1;
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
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
///
/// 解析排序（对齐 mac v2.1.8 时移踩坑）：`*-playback-cdn.ysp.cctv.cn` 的 IPv6 边缘读 body
/// 到 100~700KB 就会被 reset，同一条 URL 走 IPv4 完整。ureq 按解析顺序只连第一个能连的
/// 地址，所以这里把 IPv4 排前面；IPv4 有多个边缘节点时每次解析轮转一个起点（固定顺序
/// = 每次重试都撞同一台）。纯函数便于单测。
fn sort_ipv4_first(addrs: Vec<std::net::SocketAddr>) -> Vec<std::net::SocketAddr> {
    let mut out = addrs;
    out.sort_by_key(|a| a.is_ipv6());
    out
}

/// 把排好序（IPv4 前缀 + IPv6 尾部）的列表里的 IPv4 段循环左移 `start` 位，IPv6 段不动。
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

/// ureq 自定义解析器：IPv4 在前并每次解析轮转起点（见上）。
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
            // 建连单独收紧到 4 秒（2026-12-28，Windows 实测）：ureq 把 connect 预算在解析出
            // 的多个地址间对半分（见 ureq `stream.rs::connect_host`：`deadline /= 2`）。不设
            // 这一项时 connect 预算 = 请求总超时（分片 12 s），IPv4 黑洞会把 12 s 吃光、
            // 排在后面的 IPv6 根本轮不到（`tlivecloud-playback-cdn` 本机 IPv4 60.255.151.218
            // TCP 直接超时，同域名 IPv6 握手 0.03 s）。设 4 s：每个地址约 2 s，IPv4 不通
            // 就落 IPv6；IPv4 正常时（mac 那边）照旧第一个连 IPv4，行为不变。
            .timeout_connect(Duration::from_secs(4))
            // IPv4 优先（见上）：时移分片经 IPv6 会被中途 reset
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
        // 结论：本地路径能不能用由上游说了算，代码只负责「撞一次就退避，别把上游打疼」。
    })
}

fn http_get_with(url: &str, timeout_secs: u64, headers: &[(&str, &str)]) -> Option<HttpResp> {
    match http_try(agent(), url, timeout_secs, headers) {
        Ok(r) => Some(r),
        Err(err) => {
            // 传输层错误（不是 HTTP 状态码）：多半是连接池里那条 keep-alive 已被对端悄悄关掉，
            // 复用时发送/读响应当场失败。2026-12-18 真机两例：cctv1 11:48:04、cctv6 12:03:18
            // 「本地路径 0ms · 接口无响应或超时」→ 整个台直接 502 黑屏。
            // ureq 只在「复用连接 + 错误是 ConnectionReset/Aborted」时自动重试；rustls/Windows
            // 上对端静默关闭常落成别的错误，于是不重试直接失败。官方 URLSession 客户端遇到
            // 这种会自动换新连接重发一次 —— 这里照做：只重试一次、换一个不吃连接池的新 Agent，
            // 同一张票同一个 URL，不重签票、不多花票数。
            let fresh = ureq::AgentBuilder::new()
                .timeout(Duration::from_secs(timeout_secs.max(1)))
                .build();
            match http_try(&fresh, url, timeout_secs, headers) {
                Ok(r) => {
                    super::note(&format!("[ysp] HTTP 传输错误（{err}）→ 换新连接重试成功"));
                    Some(r)
                }
                Err(err2) => {
                    super::note(&format!("[ysp] HTTP 传输错误（{err}）→ 换新连接重试仍失败（{err2}）"));
                    None
                }
            }
        }
    }
}

/// 发一次 GET 并读完响应体。只把「传输层/读体失败」放进 `Err`；4xx/5xx 是 `Ok`（状态码有意义，403 要换边）。
fn http_try(
    ag: &ureq::Agent,
    url: &str,
    timeout_secs: u64,
    headers: &[(&str, &str)],
) -> Result<HttpResp, String> {
    let mut req = ag.get(url).timeout(Duration::from_secs(timeout_secs));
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
    let content_type = resp.header("Content-Type").unwrap_or("").to_string();
    let mut body = Vec::new();
    use std::io::Read;
    // 分片 2 MB 上下，给 8 MB 上限足够，也拦住「无限大响应」这种坑
    if let Err(e) = resp.into_reader().take(8 * 1024 * 1024).read_to_end(&mut body) {
        return Err(format!("读 body 失败: {}", short_err(&e.to_string())));
    }
    Ok(HttpResp { status, body, final_url, content_length, content_type })
}

/// 与 `http_get_with` 同一条路，失败时把原因带回来（时移分片失败的诊断日志要区分
/// 连接被 reset / 超时 / 读 body 半截，光一个 None 什么都看不出来）。只打一发：
/// 时移分片失败就是失败，不再换新连接重试一次（见文件头「时移槽不换票重试」）。
fn http_get_result(url: &str, timeout_secs: u64, headers: &[(&str, &str)]) -> Result<HttpResp, String> {
    http_try(agent(), url, timeout_secs, headers)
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
    // 等位上限 1.8 秒（原 6 秒）：只够等过 TICKET_GAP。等票池「整分钟」腾位是亏的 ——
    // 真机日志 cctv6 首开 9.7 秒里 6 秒耗在这；宁可这一次算失败，让清单层按退避重试。
    let deadline = Instant::now() + Duration::from_millis(1800);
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
    fn media_playlist_gate_rejects_all_three_poisons() {
        // ① 上游风控/出错时回的「200 + 一句中文错误」（2026-12-14 实测原文形状）
        let err = "CCTV1综合链接请求失败：主、备用 CDN 均不可用（hlsliveali-cdn.ysp.cctv.cn: \
                   清单 HTTP 403；bkhlsliveali-cdn.ysp.cctv.cn: 清单 HTTP 403），30 秒内暂停向官方请求";
        assert!(!is_media_playlist(err), "错误文本必须挡掉");

        // ② master playlist：头是 #EXTM3U，但只指向另一个清单。
        //    这条是「经常性失效」的真凶 —— 过了 #EXTM3U 校验，播放器按清单地址补出
        //    站内鉴权路径 → HTTP 401。
        let master = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=2000000\n\
                      /@<口令>/ysp-cast/cast/ysp-cctv8k.m3u8\n";
        assert!(!is_media_playlist(master), "master playlist 必须挡掉");

        // ③ 合法头 + 只有标签，没有任何分片行
        assert!(!is_media_playlist("#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-TARGETDURATION:5\n"));

        // ④ 真正的媒体清单
        let real = "#EXTM3U\n#EXT-X-TARGETDURATION:5\n#EXTINF:5.000,\n\
                    /seg/cctv1/1786870356.ts\n";
        assert!(is_media_playlist(real), "媒体清单必须放行");

        // ⑤ .m4s 也要认（fMP4 源的清单不该被误杀）
        assert!(is_media_playlist("#EXTM3U\n#EXTINF:2,\nseg-1.m4s\n"));
    }

    #[test]
    fn playlist_verdict_is_explained_for_logs() {
        assert_eq!(describe_playlist("CCTV1综合链接请求失败"), "不是 HLS（上游错误文本或空响应）");
        assert_eq!(
            describe_playlist("#EXTM3U\n#EXT-X-STREAM-INF:x\n/a.m3u8\n"),
            "master playlist（指向其它清单）"
        );
        assert_eq!(describe_playlist("#EXTM3U\n#EXT-X-VERSION:3\n"), "清单里没有分片行");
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

    #[test]
    fn gate_closed_normal_and_single_failure_does_not_open() {
        let mut g = PathGate::default();
        let t = Instant::now();
        assert_eq!(g.admit(t), GateAdmit::Normal);
        // 第 1 次失败（403 或 一片连灭判定）：只计数，不断开
        let f = g.fail(t);
        assert!(!f.opened);
        assert_eq!(f.fails, 1);
        assert_eq!(g.admit(t), GateAdmit::Normal);
        // 真取到一片分片：计数清零（这算一次「从失败里恢复」）
        assert!(g.ok());
        assert_eq!(g.fails, 0);
        assert!(!g.ok());
    }

    #[test]
    fn gate_opens_after_two_failures_with_backoff_and_caps() {
        let mut g = PathGate::default();
        let t = Instant::now();
        assert!(!g.fail(t).opened);
        let f = g.fail(t);
        assert!(f.opened);
        assert_eq!(f.open_for, Duration::from_secs(60));
        // 断开期间：不放行本地
        match g.admit(t + Duration::from_millis(1)) {
            GateAdmit::Blocked { wait, probing } => {
                assert!(!probing);
                assert!(wait > Duration::from_secs(59));
            }
            other => panic!("期望 Blocked，得到 {other:?}"),
        }
        // 迟到死讯（已在播的频道）不把冷却越推越长
        let late = g.fail(t + Duration::from_secs(10));
        assert!(!late.opened);
        assert!(matches!(g.admit(t + Duration::from_secs(11)), GateAdmit::Blocked { .. }));
    }

    #[test]
    fn gate_half_open_admits_single_probe_and_closes_only_on_segment_ok() {
        let mut g = PathGate::default();
        let t = Instant::now();
        g.fail(t);
        g.fail(t);
        let due = t + Duration::from_secs(60) + Duration::from_millis(1);
        // 到期后的第一个请求拿到唯一探针资格
        assert_eq!(g.admit(due), GateAdmit::Probe);
        // 探测在途期间，其他请求一律 Blocked（probing=true）
        match g.admit(due + Duration::from_millis(5)) {
            GateAdmit::Blocked { probing, .. } => assert!(probing),
            other => panic!("期望 Blocked(probing)，得到 {other:?}"),
        }
        // 探针验到真分片 → 闭合；第二次 ok 不再报恢复
        assert!(g.ok());
        assert_eq!(g.admit(due + Duration::from_millis(6)), GateAdmit::Normal);
        assert!(!g.ok());
        assert_eq!(g.fails, 0);
    }

    #[test]
    fn gate_failed_probe_extends_cooldown_and_doubles_until_cap() {
        let mut g = PathGate::default();
        let t = Instant::now();
        g.fail(t);
        g.fail(t); // fails=2 → 60s
        let d1 = t + Duration::from_secs(60) + Duration::from_millis(1);
        assert_eq!(g.admit(d1), GateAdmit::Probe);
        // 探针失败（清单 200 但分片取不到）→ 立刻续断开且更久（fails=3 → 120s）
        let f = g.fail(d1 + Duration::from_secs(2));
        assert!(f.opened);
        assert_eq!(f.open_for, Duration::from_secs(120));
        assert!(matches!(g.admit(d1 + Duration::from_secs(3)), GateAdmit::Blocked { .. }));
        // 冷却时长序列：60 → 120 → 240 → 300 封顶，且不随 fails 无限增长
        assert_eq!(gate_cooldown(2), Duration::from_secs(60));
        assert_eq!(gate_cooldown(3), Duration::from_secs(120));
        assert_eq!(gate_cooldown(4), Duration::from_secs(240));
        assert_eq!(gate_cooldown(5), GATE_OPEN_MAX);
        assert_eq!(gate_cooldown(50), GATE_OPEN_MAX);
        // 探针在途超时（线程卡死）后允许下一个请求接替探测，而不是永远 Blocked
        let d2 = d1 + Duration::from_secs(2) + Duration::from_secs(120) + Duration::from_millis(1);
        assert_eq!(g.admit(d2), GateAdmit::Probe);
        let stale = d2 + GATE_PROBE_STALE + Duration::from_millis(1);
        assert_eq!(g.admit(stale), GateAdmit::Probe);
    }

    #[test]
    fn gate_recovery_is_reported_only_when_it_had_failed_or_opened() {
        let mut g = PathGate::default();
        assert!(!g.ok());
        let t = Instant::now();
        g.fail(t); // fails=1，未断开但失败过
        assert!(g.ok());
        assert_eq!(g.fails, 0);
    }

    #[test]
    fn reticket_is_rate_limited_per_channel() {
        let t = Instant::now();
        assert!(reticket_allowed(None, t, RETICKET_GAP)); // 第一次换票不拦
        assert!(!reticket_allowed(Some(t), t, RETICKET_GAP));
        assert!(!reticket_allowed(Some(t), t + RETICKET_GAP - Duration::from_millis(1), RETICKET_GAP));
        assert!(reticket_allowed(Some(t), t + RETICKET_GAP, RETICKET_GAP));
    }

    #[test]
    fn reticket_backs_off_exponentially_and_caps() {
        // 4 → 8 → 16 → 32 → 60 → 60…：cctv2 那种一分钟 403 窗口里 70 秒最多换 3~4 张票
        assert_eq!(reticket_gap(0), Duration::from_secs(4));
        assert_eq!(reticket_gap(1), Duration::from_secs(8));
        assert_eq!(reticket_gap(2), Duration::from_secs(16));
        assert_eq!(reticket_gap(3), Duration::from_secs(32));
        assert_eq!(reticket_gap(4), RETICKET_MAX_GAP);
        assert_eq!(reticket_gap(9), RETICKET_MAX_GAP);
        // 同一时刻：连烧 1 次后要等 8 秒，而不是固定 4 秒
        let t = Instant::now();
        assert!(!reticket_allowed(Some(t), t + Duration::from_secs(5), reticket_gap(1)));
        assert!(reticket_allowed(Some(t), t + Duration::from_secs(8), reticket_gap(1)));
    }

    #[test]
    fn segment_outage_marks_slot_unhealthy_until_a_segment_succeeds() {
        // 一片失败不算：单片的偶发缺失（旧 sid 被轮转）很常见
        let mut st = Slot::default();
        let t = Instant::now();
        assert!(!note_segment_dead(&mut st, "cctv3"));
        assert!(!st.seg_unhealthy(t));
        // 连续第 2 片仍全灭 → 判定分片路不通，窗口覆盖接下来 SEG_UNHEALTHY_HOLD
        assert!(note_segment_dead(&mut st, "cctv3"));
        // 窗口起点取自函数内部 Instant::now()，所以判界用调用之后重新取的时刻
        let t = Instant::now();
        assert!(st.seg_unhealthy(t));
        assert!(st.seg_unhealthy(t + SEG_UNHEALTHY_HOLD - Duration::from_millis(1)));
        assert!(!st.seg_unhealthy(t + SEG_UNHEALTHY_HOLD));
        // 窗口期内再失败只续窗，不再重复报「刚跨门槛」
        assert!(!note_segment_dead(&mut st, "cctv3"));
        // 分片真取到一片 → 计数与判定全部清零，清单层回到本地优先
        segment_ok(&mut st);
        assert_eq!(st.seg_fail_streak, 0);
        assert!(!st.seg_unhealthy(t));
    }

    #[test]
    fn sid_dead_cache_blocks_same_segment_and_expires() {
        // 一片彻底取不到 → 窗口内同一片直接判死（segment() 据此零上游请求回 502）
        let mut st = Slot::default();
        let t = Instant::now();
        assert!(!st.sid_is_dead("1786870356", t));
        st.mark_sid_dead("1786870356");
        assert!(st.sid_is_dead("1786870356", Instant::now()));
        assert!(!st.sid_is_dead("1786870357", Instant::now())); // 别的片不受牵连
        // 过窗口即放行（下一轮新片/重试还能真去取）
        assert!(!st.sid_is_dead("1786870356", Instant::now() + SID_DEAD_HOLD + Duration::from_millis(1)));
    }

    #[test]
    fn sid_dead_cache_is_bounded() {
        // 坏台一集能死几十片：负缓存表必须有上限，旧条目按时间淘汰
        let mut st = Slot::default();
        for i in 0..(SID_DEAD_LIMIT + 10) {
            st.mark_sid_dead(&format!("sid{i}"));
        }
        assert!(st.sid_dead.len() <= SID_DEAD_LIMIT);
        assert!(st.sid_is_dead(&format!("sid{}", SID_DEAD_LIMIT + 9), Instant::now()));
    }

    #[test]
    fn manifest_backoff_window_is_short_but_covers_auto_heal_gap() {
        // 502 短退避 12 s：期内同台再要直接复述 502；前端 yspRelayHeal 20 s 的补探要能过
        let mut st = Slot::default();
        let t = Instant::now();
        assert!(!st.manifest_backoff(t));
        st.manifest_fail_until = Some(t + MANIFEST_FAIL_BACKOFF);
        assert!(st.manifest_backoff(t));
        assert!(st.manifest_backoff(t + MANIFEST_FAIL_BACKOFF - Duration::from_millis(1)));
        assert!(!st.manifest_backoff(t + MANIFEST_FAIL_BACKOFF));
        assert!(MANIFEST_FAIL_BACKOFF < Duration::from_secs(20), "退避必须短于 yspRelayHeal 的 20 秒补探");
    }

    #[test]
    fn segment_candidates_respects_request_budget() {
        // 正常片：1 轮 × ≤2 候选；预取：1 轮 × ≤2 —— 钉死 12-18 下午的裁定
        assert_eq!(SEG_ROUNDS, 1);
        assert_eq!(SEG_CAND_LIMIT, 2);
        let mut st = Slot::default();
        st.dir = "https://live-dtocnc-cdn.ysp.cctv.cn/aa/bb".into();
        st.stream_id = "2024078203".into();
        st.sid_map.insert(
            "100".into(),
            ("https://hls-dtocnc-cdn.ysp.cctv.cn/cc/dd/2024078203-100.ts".into(), Instant::now()),
        );
        assert_eq!(segment_candidates(&st, "100", SEG_CAND_LIMIT).len(), 2);
        assert_eq!(segment_candidates(&st, "100", PREFETCH_CAND).len(), 2);
        assert_eq!(segment_candidates(&st, "100", 1).len(), 1);
    }

    #[test]
    fn segment_candidates_always_include_backup_cdn_edge() {
        // 2026-12-18 晚真机：cctv4 两个候选都落在 live 主机（先截断后排序 + 备边排最后），
        // 备边一次没试。钉死：截 2 个时必须是一家主边 + 另一家备边（主机名一个带 bk 前缀）。
        let mut st = Slot::default();
        st.dir = "https://live-dtocnc-cdn.ysp.cctv.cn/aa/bb".into();
        st.stream_id = "2024078203".into();
        st.sid_map.insert(
            "100".into(),
            ("https://live-dtocnc-cdn.ysp.cctv.cn/aa/bb/2024078203-100.ts".into(), Instant::now()),
        );
        let hosts = |st: &Slot, sid: &str| -> Vec<String> {
            segment_candidates(st, sid, SEG_CAND_LIMIT)
                .iter()
                .map(|u| host_of(u).to_string())
                .collect()
        };
        // 无 prefer：主边 + 备边
        let h = hosts(&st, "100");
        assert_eq!(h.len(), 2);
        assert_ne!(h[0], h[1]);
        assert!(h.iter().any(|x| x.starts_with("bk")));
        // prefer 指向备边：备边排第一，第二个仍是另一家（主边）
        st.prefer = "bklive-dtocnc-cdn.ysp.cctv.cn".into();
        let h = hosts(&st, "100");
        assert_eq!(h[0], "bklive-dtocnc-cdn.ysp.cctv.cn");
        assert_eq!(h[1], "live-dtocnc-cdn.ysp.cctv.cn");
        // 只有一份地址（无目录可拼）时也要能翻出备边
        let mut st2 = Slot::default();
        st2.sid_map.insert(
            "7".into(),
            ("https://hlsliveali-cdn.ysp.cctv.cn/x/2024078203-7.ts".into(), Instant::now()),
        );
        let h2 = hosts(&st2, "7");
        assert_eq!(h2, vec!["hlsliveali-cdn.ysp.cctv.cn".to_string(), "bkhlsliveali-cdn.ysp.cctv.cn".to_string()]);
    }

    /// 调试探针落盘：写失败就打印一句，不吞错（R1 纪律：不要 `let _ =` 静默丢错）。
    fn dump_probe_file(path: &str, data: impl AsRef<[u8]>) {
        if let Err(e) = std::fs::write(path, data) {
            println!("[dump] 写 {path} 失败: {e}");
        }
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
        let v4c: SocketAddr = "111.48.204.37:443".parse().unwrap();
        let base = vec![v4a, v4b, v4c, v6a];
        assert_eq!(rotate_ipv4(base.clone(), 0), vec![v4a, v4b, v4c, v6a]);
        assert_eq!(rotate_ipv4(base.clone(), 1), vec![v4b, v4c, v4a, v6a]);
        assert_eq!(rotate_ipv4(base.clone(), 3), vec![v4a, v4b, v4c, v6a]);
        assert_eq!(rotate_ipv4(vec![v6a, v6b], 2), vec![v6a, v6b]);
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
                .filter_map(|l| l.rsplit('/').next().and_then(|t| t.split(['.', '?']).next()).map(str::to_string))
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
                let got = fetch_segment(&mut st, "hnws", sid, SEG_ROUNDS, SEG_CAND_LIMIT);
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
