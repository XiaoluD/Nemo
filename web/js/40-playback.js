'use strict';
/* ---------- 播放 ---------- */

/* 播放器私有句柄（2026-12-08 从全局 state 归位）
 *  hls/timer/failedUrls 只有本文件读写，放在 state 上等于对外宣称"人人可碰"，
 *  实际连 stateW 的归属注释都写不出来。归成模块局部变量后，
 *  想改它们只能改本文件——耦合从"约定"变成"语法"。
 *  failedUrls：失败过的线路集合，试遍为止不循环；null 表示主动点击切台后重置 */
let playerHls = null;
let playerTimer = null;
let playerFailedUrls = null;
/* 失败线路集合的只读出口（2026-12-16）：一起看跟随选线（80-watch 的 watchPickRoute）
   要跳过本进程里已经播失败过的线路。此前它读的是 `state.failedUrls`——一个从未在
   state 字面量里声明过的幽灵字段（集合早已归位成上面的模块局部），于是永远拿到空集合，
   「跳过已失败线路」等于没实现。现在显式给出口，状态仍只有本文件能写。 */
function failedPlayUrls() {
  return playerFailedUrls || new Set();
}
/* 切台「正在连接…」浮层的延迟句柄（2026-12-14）。
 *
 * 两件事一起改的，起因是用户截图指出切台时屏幕上挂着两行：
 *   正在连接…
 *   https://relay.example.com/akira/relay/ysp-cctv6.m3u8（示意地址）
 *
 * ① 地址一律不显示。那串是**改写前**的原始线路地址（玩家根本连的不是它），
 *    对用户没有信息量，长得还像一条报错。要诊断地址看日志里的 [mpv] loadfile。
 * ② 浮层延迟 350ms 才亮。本地中继热路径实测 0.1~0.4 秒就出首帧，浮层一闪而过
 *    比不显示更像「卡了一下」；350ms 是「闪一下」和「真的在等」之间比较稳妥的分界。
 *    超时这台机器上的观察值见 docs/tauri2-parity-audit.html §9。 */
let connectTimer = null;
/* 切台令牌：每次 stopConnectOverlay() 自增一次。350ms 的「正在连接…」定时器只在令牌
   没变时才允许写覆盖层 —— 这样「首帧/失败/自愈/重试/再次换台」任一终局都能确定性地
   作废它，不会再出现播放早已失败、画面却一直停在「正在连接…」的陈旧结果。
   （2026-12-18 真机：东方卫视中继 502 之后覆盖层一直挂着「正在连接…」，而日志里
   自愈、失败提示、重试都已执行过 —— 定时器与异步回调没有令牌，谁后到谁说了算。） */
let connectEpoch = 0;
function stopConnectOverlay() {
  connectEpoch += 1;
  if (connectTimer) { clearTimeout(connectTimer); connectTimer = null; }
}

/* 「投屏」线路冷启动等待令牌（2026-12-23）：每次 playChannel 自增；playCastRoute 的轮询
 * 在令牌变了（用户切台/重点）后自动作废，不会把旧台的 mpvPlay 补发出去。 */
let castWaitSeq = 0;

/* 线路短标签（换线按钮用）：央视频中继「央视频」、投屏「投屏」、直连取主机名（去 www.）。
   认不出返回空串。 */
function routeHostLabel(u) {
  const s = String(u || '');
  if (/\/ysp\/|ysp-[a-z0-9]+\.m3u8/i.test(s)) return '央视频';
  if (/\/cast\/[a-z0-9]+\.m3u8$/i.test(s)) return '投屏';
  const m = /^[a-z][a-z0-9+.-]*:\/\/([^/:?#]+)/i.exec(s);
  return m ? m[1].replace(/^www\./i, '') : '';
}

/* 播放信息条上的源切换：当前频道有多个源时显示，点一下换源接着播 */
function renderSrcSwitch() {
  const box = $('srcSwitch');
  box.innerHTML = '';
  if (!state.current) return;
  // 一比一聚合后同名线路分散在多个 entry：按 normName 跨 entry 收集同频道线路
  let routes = state.aggregated
    .filter((a) => normName(a.name) === normName(state.current.name))
    .flatMap((a) => a.items);
  // 浏览器播放（无内嵌内核）不展示 App 专属线路（投屏 / 未配远程中继的央视频）：
  // 点了必挂，还会被失败兜底甩到下一条（见 routeNeedsEmbedded 注释）
  if (!hasEmbeddedPlayer) {
    const web = routes.filter((it) => !routeNeedsEmbedded(it.ch.url));
    if (web.length) routes = web;
  }
  if (routes.length < 2) return;

  /* 2026-12-23：同一源的线路也会重复（默认源给 4 个卫视加了官方 CDN 直连，
     和 /ysp/ 中继是同源两行）。同源同名只靠序号（「默认源 2」）看不出哪条是哪条，
     所以同源线路 ≥2 条时把域名拼进按钮文案：直连显示主机名（bestv.cn / cztv.com），
     中继显示「央视频」。别家源的线路本来就用源名区分，保持原样。 */
  const perSrc = {};
  routes.forEach((it) => { perSrc[it.src.name] = (perSrc[it.src.name] || 0) + 1; });

  const labelCount = {};
  routes.forEach((it) => {
    let label = it.src.name;
    const q = qualTag(it.ch.name);
    if (q) label += ' · ' + q;
    if (perSrc[it.src.name] > 1) {
      const h = routeHostLabel(it.ch.url);
      if (h) label += ' · ' + h;
    }
    if (labelCount[label]) {
      labelCount[label] += 1;
      label += ' ' + labelCount[label];
    } else {
      labelCount[label] = 1;
    }

    const b = document.createElement('button');
    b.className = 'ss-btn' + ((state.current.liveUrl || state.current.url) === it.ch.url ? ' on' : '');
    b.textContent = label;
    b.title = '切换到 ' + it.src.name + ' 的线路：' + it.ch.url;
    b.addEventListener('click', () => playChannel(it.ch, it.src));
    box.appendChild(b);
  });
}

/* 最近一次回看起播的时间范围（毫秒 {start, stop}）；直播起播清空。
 * 锁屏/休眠后重建回看（45-power）要用同一档节目的起止时间重新拼地址，而通用 catchup
 * 模板是清单头自定义的（常见 ?playbackbegin=yyyyMMddHHmmss&playbackend=…），没法从地址
 * 通用反解；央视频 ?playbacktime= 秒虽能反解，两条路统一从这里取更省事。 */
let replayRangeNow = null;
function currentReplayRange() {
  return replayRangeNow;
}

function playChannel(ch, src, auto) {
  castWaitSeq += 1;   // 作废上一条还在等待的投屏冷启动轮询（见 playCastRoute）
  if (!auto) playerFailedUrls = null;   // 主动点击清空失败线路记录；自动换线保留
  stateW.yspRetried(null);   // 每次播放动作都给中继线路一次自动重连额度（见 __mpv fail / 10-mpv-pip）
  // 频道视图播放时带上了所属源：同步高亮 + 修复「上次频道」记录
  if (src) {
    stateW.activeSource(src);
    document.querySelectorAll('.src').forEach((b) => {
      b.classList.toggle('on', b.dataset.id === src.id);
    });
  }
  stateW.current(ch);
  // 回看等临时地址：ch.url 是这次实际播放的地址（可能带 playbacktime），
  // liveUrl 才是频道原线路——收藏/历史/上次频道/一起看都要记原线路，
  // 否则回看一次后「上次频道」会记成回看地址，下次启动找不到频道。
  const liveUrl = ch.liveUrl || ch.url;
  // 直播起播清掉上一次回看留下的时间范围（回看由 startReplay 在调本函数前写好）
  if (!ch.liveUrl || ch.liveUrl === ch.url) replayRangeNow = null;
  // 会议窗口「共享小丑鱼窗口」免系统选择器：把当前频道写进 localStorage
  // （同源同 WKWebsiteDataStore，主窗口和会议窗共享），meeting.html 据此拉流 captureStream
  store.setJson(STORE_KEYS.meetingCurrent, { name: ch.name, url: liveUrl });
  // EPG 跟源走：换源后清单头 x-tvg-url 可能变化，loadEpg 的 from 校验会自动重拉；
  // 拉完后频道行 ticker（30s 一轮）自动把「正在播」刷新成新源的数据
  if (typeof loadEpg === 'function') loadEpg().catch(() => {});
  // 切台事实广播：一起看/AI/界面各自订阅，播放链路不认识它们是谁（P1 解耦）
  bus.emit(EV.channelChanged, { name: ch.name, url: liveUrl, group: ch.group || '' });
  rememberChannel();
  // 记录观看历史（分组取聚合条目的 cat，保证与收藏/列表的键一致）
  const aggEntry = state.aggregated.find((a) => a.items.some((it) => it.ch.url === liveUrl || it.ch.url === ch.url));
  recordHistory(aggEntry ? aggEntry.cat : (ch.group || ''), ch.name, liveUrl);
  // 重画是界面层的事：只广播「收藏/历史变了」，由 31-sources-ui.js 订阅后重画
  if (state.activeCat === HIS_CAT) bus.emit(EV.prefsChanged, { from: 'playback' });
  // 卡片高亮不再在这里直写 class（2026-12-09 P2）：.chan 上没有 data-url，
  // 这段原来等于「每切一次台把全部高亮清掉」。现在由 31-sources-ui.js 订阅
  // channel:changed 后按 state.current 重算列表。

  const nowText = ch.name + (ch.group ? ' · ' + ch.group : '');
  $('now').textContent = nowText;
  // 画面内角标与 #now 同源：全屏时 nowbar 被隐藏，频道名靠它显示
  const chip = $('screenChip');
  if (chip) { chip.textContent = nowText; chip.hidden = false; }
  // （画面右上角的频道台标已于 2026-12-14 晚按用户要求整块删除：
  //   「播放界面右上角，你自作聪明加什么频道台标，直接删除好了」。
  //   侧栏列表的高清台标与 iOS 锁屏封面不经过这里，仍在用 premiumLogo。）
  // 线路切换按钮的重画挂到下面的 channel:switched 订阅上（原先在这里直调
  // renderSrcSwitch，而它的按钮回调又调 playChannel，函数级成了环）
  // 界面收尾交给界面层：节目单跟随刷新 / 锁屏信息 / 窄屏收抽屉。
  // 播放链路不再认识 renderEpg、updateNowPlaying、closeRailOnNarrow 是谁。
  bus.emit(EV.channelSwitched, { name: ch.name, url: liveUrl, group: ch.group || '' });
  // iOS 外部播放器按钮：选了频道才出现
  if (IS_IOS) {
    $('openVlc').hidden = !ch.url;
    $('openInfuse').hidden = !ch.url;
  }
  const pb = $('player');
  if (pb && !pb.hidden) pb.disabled = false;
  // 切台浮层：先清掉上一档的残留（不能留着旧错误文案），地址不显示，
  // 350ms 内出画面就什么都不亮 —— 见文件头 connectTimer 的说明。
  setOverlay(null);
  stopConnectOverlay();
  const epoch = connectEpoch;
  connectTimer = setTimeout(() => {
    connectTimer = null;
    // 本次播放动作已经结束（首帧 / 失败 / 自愈 / 又换台了）→ 定时器作废，不再抢覆盖层
    if (epoch !== connectEpoch) return;
    if (!state.current || state.current.url !== ch.url) return;
    if (!$('overlay').classList.contains('hide')) return;
    // 2026-12-15：切台空画面也放说明书（方案④）——这段画面本来就是空的，
    // 趁机把「找不到台怎么办」说清楚。keys=true 由 setOverlay 追加 4 个核心键。
    setOverlay('正在连接…', '选一个频道，或直接按数字键跳台', false, null, true);
  }, 350);

  resetPlayer(false);   // 切台：不清内核，交给 loadfile replace（见 resetPlayer 的注释）

  // 换台时解除暂停态，暂停/音量控件立即可用
  mpvPaused = false;
  enablePause(true);
  applyVolume(curVol(), false);

  // 内嵌版优先：libmpv 能吃 FLV / 组播转单播 / HEVC，可播率比 <video> 高一截
  // 播放地址走 resolvePlayUrl：App 内把央视频地址改到本地中继，网页版原样返回。
  // state.current 仍记原始地址，收藏/历史/换线路都按原地址对得上。
  const playUrl = resolvePlayUrl(ch.url);
  // 浏览器播放却选到了 App 专属线路（如「上次频道」/收藏里记的是 /cast/ 地址）：
  // 直接换到同台第一条网页可播的线路，别先撞一次必挂的请求再自动换线
  if (!hasEmbeddedPlayer && routeNeedsEmbedded(ch.url)) {
    const webPick = state.aggregated
      .filter((a) => normName(a.name) === normName(ch.name))
      .flatMap((a) => a.items)
      .find((it) => !routeNeedsEmbedded(it.ch.url) && it.ch.url !== ch.url);
    if (webPick) {
      playChannel(webPick.ch, webPick.src, auto);
      return;
    }
  }
  if (hasEmbeddedPlayer) {
    // 投屏线路可能撞上 worker 冷启动（7~18 秒，超过 mpv 15 秒无首帧超时）：先走引导等待
    if (/\/cast\/[a-z0-9]+\.m3u8$/i.test(playUrl)) playCastRoute(playUrl, ch);
    else mpvPlay(playUrl);
  } else {
    startBrowserPlay(playUrl);
  }
}

/* 「投屏」线路（/cast/<台>.m3u8）冷启动引导（2026-12-23，用户要求）。
 * 为什么不在 mpv 里硬等：worker 首次启动要注册设备 + 换票（实测 7~18 秒，全新数据目录近
 * 20 秒），超过普通线路 15 秒的无首帧判定。直接把冷启动地址交给 mpv 会被判失败，用户看到
 * 的就是「投屏一点就报播不了」。这里改成：先问 /cast/index.json（非阻塞；ensure 占着锁时
 * 它直接回 starting=true）→ 未就绪就亮提示 + 调 /cast/warm 后台预热，每 450ms 轮询直到
 * ready 再 mpvPlay。提示文案按用户原话。最多等 30 秒，超时仍交 mpv 尝试（投屏线路的
 * 首帧超时已在 Rust 侧放宽到 40 秒，见 mpv/mod.rs play()）。 */
/* P0-3：/cast/index.json 与 /cast/warm 要会话 token（原生 init_script 注入 window.__nemoToken）。
 * 浏览器版没有 token，接口本来也只在壳内静态服务上存在，403 按「未就绪」处理即可。 */
function castTokenQuery() {
  var t = (typeof window !== 'undefined' && window.__nemoToken) || '';
  return t ? '?nt=' + encodeURIComponent(t) : '';
}

async function playCastRoute(playUrl, ch) {
  const seq = castWaitSeq;
  const alive = () => seq === castWaitSeq && state.current && state.current.url === ch.url;
  let ready = false;
  try {
    const r = await fetch('/cast/index.json' + castTokenQuery(), { cache: 'no-store' });
    const j = await r.json();
    ready = !!(j && j.ready);
  } catch (e) { /* 读不到状态就按未就绪处理，下面走轮询兜底 */ }
  if (!alive()) return;
  if (ready) { mpvPlay(playUrl); return; }
  clearTimeout(connectTimer);   // 别让 350ms 的「正在连接…」把冷启动提示顶掉
  setOverlay('首次启动，大约需要 15s 左右', '请静坐稍等，请勿频繁切台', false);
  fetch('/cast/warm' + castTokenQuery(), { cache: 'no-store' }).catch(() => {});
  bus.log('[cast] 投屏 worker 冷启动中，等待就绪后再交给 mpv');
  const t0 = Date.now();
  while (alive() && Date.now() - t0 < 30000) {
    await new Promise((r) => setTimeout(r, 450));
    if (!alive()) return;
    try {
      const r = await fetch('/cast/index.json' + castTokenQuery(), { cache: 'no-store' });
      const j = await r.json();
      if (j && j.ready) {
        if (!alive()) return;
        bus.log('[cast] 投屏 worker 就绪（等待 ' + (Date.now() - t0) + 'ms），开始播放');
        mpvPlay(playUrl);
        return;
      }
    } catch (e) { /* 下一轮再试 */ }
  }
  if (!alive()) return;
  bus.log('[cast] 等待 worker 就绪超时 30s，仍交给 mpv 尝试');
  mpvPlay(playUrl);
}

/* 读取投屏 worker 的基地址（/cast/index.json 的 host+port；未就绪返回 ''）。
 * 回看地址要直连 worker（静态服务的 /cast/<台>.m3u8 302 会丢掉 ?playbacktime= 查询串）。
 * host 不能写死 127.0.0.1：本机 WFP 过滤驱动会重置 127.0.0.1 的连接，worker 自己探测后
 * 可能绑在 127.0.0.2（2026-12-27）；两边必须用同一个地址，否则回看「连不上服务器」。 */
async function castWorkerBase() {
  try {
    const r = await fetch('/cast/index.json' + castTokenQuery(), { cache: 'no-store' });
    const j = await r.json();
    if (!j || !j.ready || !j.port) return '';
    const host = /^127\.0\.0\.[12]$/.test(String(j.host || '')) ? j.host : '127.0.0.1';
    return 'http://' + host + ':' + j.port;
  } catch (e) { return ''; }
}

/* 等投屏 worker 就绪（未就绪先 /cast/warm 预热，最多 30 秒），返回基地址或 '' */
async function waitCastWorkerBase() {
  let base = await castWorkerBase();
  if (base) return base;
  fetch('/cast/warm' + castTokenQuery(), { cache: 'no-store' }).catch(() => {});
  const t0 = Date.now();
  while (Date.now() - t0 < 30000) {
    await new Promise((r) => setTimeout(r, 450));
    base = await castWorkerBase();
    if (base) return base;
  }
  return '';
}

/* 回看起播入口（EPG 面板 36 与节目指南 85 共用，2026-12-27）：
 *   · 央视频台（yspCatchupSlug 命中）：走投屏 worker 的回看清单 ?playbacktime=&playbackend=（7 天）；
 *     先确保 worker 就绪并预检一次清单，版权受限/超范围时把 worker 写的中文原因显示出来；
 *   · 其他台：沿用清单头 catchup 模板的老逻辑。
 * 返回 true 表示已交给播放层起播。 */
async function startReplay(ch, start, stop, src) {
  // ch 可能是「上一次回看的临时对象」（EPG 面板 cur = state.current，url 是旧回看地址、
  // liveUrl 才是原线路）——连续点两档回看时若还用 ch.url 当 liveUrl，liveUrl 会变成上一个
  // 回看地址，进而污染「上次频道」/收藏/历史。所以原线路一律取 ch.liveUrl || ch.url。
  const liveUrl = ch.liveUrl || ch.url;
  const slug = yspCatchupSlug(ch);
  if (slug) {
    const seq = castWaitSeq;
    setOverlay('正在准备回看…', hm(start) + '–' + hm(stop) + ' · ' + ch.name, false);
    const base = await waitCastWorkerBase();
    if (seq !== castWaitSeq) return false;   // 等待期间用户又切了台
    if (!base) { setOverlay('回看暂不可用', '投屏服务还没就绪，稍后再点一次', true); return false; }
    const url = base + '/' + slug + '.m3u8?playbacktime=' +
      Math.floor(start / 1000) + '&playbackend=' + Math.floor(stop / 1000);
    try {
      const r = await fetch(url, { cache: 'no-store' });
      if (!r.ok) {
        const msg = (await r.text()).trim();
        setOverlay('这档节目暂时看不了', msg || ('回看服务返回 ' + r.status), true);
        return false;
      }
    } catch (e) { /* 预检没连上就交给 mpv 再试一次 */ }
    if (seq !== castWaitSeq) return false;
    replayRangeNow = { start, stop };
    playChannel(Object.assign({}, ch, { url, liveUrl }), src, true);
    setOverlay('回看中', hm(start) + '–' + hm(stop) + ' · ' + ch.name, false);
    return true;
  }
  if (!channelSupportsCatchup(ch)) { toast('该频道不支持回看'); return false; }
  replayRangeNow = { start, stop };
  playChannel(Object.assign({}, ch, { url: catchupUrl(ch, start, stop), liveUrl }), src, true);
  setOverlay('回看中', hm(start) + '–' + hm(stop) + ' · ' + ch.name, false);
  return true;
}

/* hls.js（541KB）按需加载：只有「浏览器播放 + 非 HLS 原生（Chrome 系）+ m3u8 源」
 * 才真正需要。App 内嵌走 mpv、Safari/iOS 走原生 HLS、网页版非 m3u8 走 video——
 * 这三类场景占绝大多数，此前无条件 <script> 让 App 每次启动都白解析 541KB JS。
 * 首次需要时动态注入，成功后走原 MSE 逻辑（2026-12-02）。 */
let hlsScriptPromise = null;
function ensureHlsLib() {
  if (window.Hls) return Promise.resolve();
  if (!hlsScriptPromise) {
    hlsScriptPromise = new Promise((res, rej) => {
      const s = document.createElement('script');
      s.src = './hls.min.js';
      s.onload = res;
      s.onerror = () => { hlsScriptPromise = null; rej(new Error('hls.js 加载失败')); };
      document.head.appendChild(s);
    });
  }
  return hlsScriptPromise;
}

function startBrowserPlay(url) {
  const video = $('video');
  const isHls = /m3u8/i.test(url);
  // Safari / WKWebView 原生支持 HLS，且媒体元素请求不受 CORS 约束——
  // 这种情况下优先用原生，可播率远高于 MSE；Chrome 走 hls.js。
  const nativeHls =
    document.createElement('video').canPlayType('application/vnd.apple.mpegurl') !== '';

  if (isHls && !nativeHls) {
    ensureHlsLib().then(() => {
      const hls = new window.Hls({
        manifestLoadingMaxRetry: 1,
        levelLoadingMaxRetry: 1,
        fragLoadingMaxRetry: 1,
        manifestLoadingTimeOut: 8000
      });
      playerHls = hls;
      let done = false;

      hls.on(window.Hls.Events.MANIFEST_PARSED, () => {
        if (done) return;
        setOverlay(null);
        video.play().catch(() => {});
      });

      hls.on(window.Hls.Events.ERROR, (_evt, data) => {
        if (!data.fatal || done) return;
        done = true;
        destroyHls();
        nativeFallback(url, data.details || data.type);
      });

      hls.on(window.Hls.Events.FRAG_LOADED, () => {
        if (done) return;
        setOverlay(null);
      });

      hls.loadSource(url);
      hls.attachMedia(video);
      armTimeout();
    }).catch((e) => {
      // hls.js 拉不下来（断网/文件缺失）：直接走原生兜底路径
      nativeFallback(url, e.message);
    });
    return;
  }

  nativeFallback(url);
}

// 用 no-cors + Range 的探测区分「服务器有应答但内容不对」和「根本连不上服务器」。
// 只声明取 2 字节、拿到响应头就 abort，几乎不耗流量。
async function classifySrc(url) {
  const ac = new AbortController();
  const t = setTimeout(() => ac.abort(), 6000);
  try {
    await fetch(url, {
      mode: 'no-cors',
      cache: 'no-store',
      headers: { Range: 'bytes=0-1' },
      signal: ac.signal
    });
    return '服务器有应答，但返回的格式 Safari 解不了——最常见的是 FLV 直播流；也可能是 404/502 错误页或地址已换。';
  } catch (e) {
    return '连不上这个服务器（' + ((e && e.name) || '失败') + '），域名可能已失效。';
  } finally {
    clearTimeout(t);
    ac.abort();
  }
}

function nativeFallback(url, hlsDetail) {
  const video = $('video');
  destroyHls();
  video.src = url;

  const onErr = async () => {
    video.removeEventListener('error', onErr);
    const e = video.error;
    const code = e ? e.code : 0;
    let detail = MEDIA_ERR[code] || ('未知错误 code=' + code);
    // 只有「网络失败 / 内容不是流」这两种才值得再探一次，其余是解码问题
    if ((code === 2 || code === 4) && !urlHint(url)) {
      detail += ' ' + (await classifySrc(url));
    }
    if (hlsDetail) detail += ' MSE 阶段报错：' + hlsDetail + '。';
    failPlayback(detail);
  };
  video.addEventListener('error', onErr);

  video.load();
  video.play().then(() => setOverlay(null)).catch(() => {});
  armTimeout();
}

function armTimeout() {
  clearTimeout(playerTimer);
  playerTimer = setTimeout(() => {
    const video = $('video');
    if (video.readyState < 2) {
      const e = video.error;
      const code = e ? e.code : 0;
      failPlayback(
        '等了 9 秒还没出画面（readyState=' + video.readyState + '，error.code=' + code + '）。' +
          '源站可能已下线、限速，或是运营商内网专网源。'
      );
    }
  }, 9000);
}

// HTMLMediaElement.error.code 的标准含义
const MEDIA_ERR = {
  1: '播放被中断（MEDIA_ERR_ABORTED）',
  2: '网络层失败，连不上源站（MEDIA_ERR_NETWORK）',
  3: '解码失败，编码格式不支持（MEDIA_ERR_DECODE）',
  4: '地址不是可播放的 HLS 流，或已失效、被源站限制访问（MEDIA_ERR_SRC_NOT_SUPPORTED）'
};

/* 先天的「地址级」限制：这类源在任何浏览器里都注定播不了，和 CORS 无关 */
function urlHint(url) {
  const u = String(url || '');
  const m = /^(rtp|rtsp|udp|igmp):\/\//i.exec(u);
  if (m) {
    return (
      '这是 ' + m[1].toLowerCase() + ':// 组播/专网地址，浏览器没法直连，' +
      '必须先用 udpxy / msd_lite 转成 http 单播。'
    );
  }
  if (/\.flv(\?|$)/i.test(u)) {
    return '这是 FLV 直连流，Safari 内核不支持 FLV 封装（换 Chrome 或 PotPlayer / FongMi 可以播）。';
  }
  let host = '';
  try { host = new URL(u).hostname; } catch (e) {}
  if (
    /^(127\.|10\.|192\.168\.|172\.(1[6-9]|2\d|3[01])\.)/.test(host) ||
    /\.local$/i.test(host) ||
    /^(localhost)$/i.test(host)
  ) {
    return '这个地址指向内网（' + host + '），只有当地运营商的宽带用户能访问，你这里连不进去。';
  }
  return '';
}

/* 浏览器端播放失败时自动换下一条线路（FLV/HLS 混合聚合的兜底体验） */
function tryNextItemOnFail() {
  if (!state.current) return false;
  const failed = state.current.url;
  playerFailedUrls = playerFailedUrls || new Set();
  playerFailedUrls.add(failed);   // 记住失败过的线路，试遍为止不循环
  // 一比一聚合后同名线路分散在多个 entry，按 normName 跨 entry 收集候选
  const cands = state.aggregated
    .filter((a) => normName(a.name) === normName(state.current.name))
    .flatMap((a) => a.items)
    .filter(
      (it) => !playerFailedUrls.has(it.ch.url)
        && /\.(m3u8|mp4)(\?|$)/i.test(it.ch.url)
        && !routeNeedsEmbedded(it.ch.url)   // 浏览器模式不换到 App 专属线路（投屏/央视频中继）
    );
  if (!cands.length) return false;
  const it = cands[0];
  setOverlay(
    '这条线路不行，自动换线…',
    '换到「' + it.src.name + '」线路，还剩 ' + (cands.length - 1) + ' 条可试',
    false
  );
  setTimeout(() => playChannel(it.ch, it.src, true), 1500);
  return true;
}

function failPlayback(detail) {
  clearTimeout(playerTimer);
  stopConnectOverlay();   // 终局：作废「正在连接…」定时器，下面的 setOverlay 才是屏幕最终结果
  if (typeof uilog === 'function') uilog('播放失败提示：' + (detail || '未知原因'));
  // 浏览器端自动换线路：同频道聚合了多条线路（如 FLV 失败切 HLS），试遍为止
  if (!hasEmbeddedPlayer && tryNextItemOnFail()) return;
  // 回看地址指向本机 worker（回环地址 host:port），别套「内网源只有当地运营商能访问」那句提示
  const replay = !!(state.current && /[?&]playbacktime=/.test(state.current.url));
  const hint = state.current && !replay ? urlHint(state.current.url) : '';
  // https 页面下浏览器拦截明文流（mixed content）：清单里 1141 条 http 源会被整体拦截，
  // 给出可操作的切换指引而不是让用户对着「域名可能已失效」发懵
  if (location.protocol === 'https:' && state.current && /^http:\/\//i.test(state.current.url)) {
    setOverlay(
      'https 页面播不了明文源',
      '这个频道是 http:// 开头的流，浏览器会拦截 https 页面里的明文媒体（mixed content）。' +
      '点下面按钮切到 http 版即可播放全部频道，建议重新「添加到主屏幕」收藏 http 地址。',
      true,
      { href: 'http://' + location.host + location.pathname, text: '→ 切换到 http 版（可播全部频道）' }
    );
    return;
  }
  const body = [hint, detail || '未知原因'].filter(Boolean).join(' ');
  const tail = externalPlayers.length
    ? '点上方「用 ' + externalPlayers[0] + ' 打开」交给原生播放器，或复制直链用别的播放器。'
    : '可点「复制直链」换一个播放器再试。';
  setOverlay('这个源播不了', body + ' ' + tail, true, null, true);
}

/* hard = 真停（默认）。切台传 false —— 见下面的说明。
 *
 * 为什么切台不再先 stop（2026-12-14）：
 *   `mpv loadfile replace` 本身就包含"停掉当前文件、换成新的"，先单独发一条 `stop`
 *   等于让 mpv 拆两遍。真机 tick.log 抓到的顺序是：
 *       [mpv] stop（渲染随之停摆）
 *       [mpv] loadfile …ysp/cctv7.m3u8
 *       [mpv] end-file reason=STOP   ← 换台的 loadfile 已经下去了，拆流才刚完成
 *       [mpv] start-file +89ms
 *   那 89ms 就是白等的：mpv 被告知"停"的这个文件，它已经准备换成下一个了。
 *   原版 MpvPlayer.swift 的 play() 只发 `loadfile replace`，没有 stop —— 这里对齐。
 *
 *   保留 hard 分支的理由：菜单「重试当前频道」要的是**彻底重来**（同一个地址，
 *   拆干净再开），那条路上 stop 是语义的一部分，不是浪费。 */
function resetPlayer(hard) {
  clearTimeout(playerTimer);
  destroyHls();
  const video = $('video');
  video.pause();
  video.removeAttribute('src');
  video.load();
  if (mpvOn && hard !== false) mpvStop();
  mpvPaused = false;
  $('pause').disabled = true;
}

function destroyHls() {
  if (playerHls) {
    try { playerHls.destroy(); } catch (e) {}
    playerHls = null;
  }
}


/* ---------- 对下层/同层事实事件的订阅（播放层的收口） ---------- */

/* 非播放层请求播放（如源域「恢复上次频道」只在聚合表里查到条目，不该自己开播）。
   播放层只管执行，谁请求、为什么请求都不需要知道。 */
bus.on(EV.playRequested, (p) => { if (p && p.ch) playChannel(p.ch, p.src); });

/* 内嵌内核解码失败：10-mpv-pip 只报「失败了」，怎么补救（换线路/给提示）在这里 */
bus.on(EV.playbackFailed, (p) => { failPlayback(p && p.detail); });

/* 切台完成后重画线路切换按钮（同频道可能有多条线路，来自不同源）。
   原先在 playChannel 里直调 renderSrcSwitch，而它的按钮回调又调 playChannel，
   函数级形成 playChannel ↔ renderSrcSwitch 的环；改成订阅事实事件后方向单向。 */
bus.on(EV.channelSwitched, () => { renderSrcSwitch(); });

/* 首帧到了就把还没亮的那条「正在连接…」取消掉（2026-12-14）。
   没有这一行，350ms 的延迟浮层会在画面已经出来之后再闪一下 —— 比不延迟更烦。 */
bus.on(EV.firstFrame, () => { stopConnectOverlay(); });
