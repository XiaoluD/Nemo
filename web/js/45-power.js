'use strict';
/* ---------- 锁屏 / 休眠 / 唤醒：播放现场保存与重建（2026-12-27） ----------
 *
 * 原生（src-tauri/src/power.rs）只做两件事：
 *   1. 播放中持有「播放档位」电源断言（caffeinate -d -i），暂停/停止即释放；
 *   2. 监听系统事件并 emit `syspower`（载荷：lock / unlock / sleep / wake）。
 * 本文件是这四个事件在网页层的全部处置：
 *   · lock   ：正在播就暂停（不拆流），解锁后自动续播；用户自己暂停着的不动；
 *   · sleep  ：记住现场（频道、回看起止与进度、是否暂停）后停播 —— 释放电源断言，
 *              系统才能真正睡下去；
 *   · wake   ：系统醒来但屏幕还锁着就不重建（否则播放档断言会把锁屏界面一直点亮），
 *              等 unlock 再重建；
 *   · unlock / wake 之后：等网络恢复 → 直播重新取流（追到最新）、回看重开同一档并跳到
 *              原位置（首帧后拿到总时长再 seek，见 pendingSeekPos），顺带刷新 EPG。
 * 手动切台（EV.channelChanged 且不是本模块重建引起的）一律清掉现场，避免下次醒来
 * 「续播」到用户已经不看的台。
 *
 * 为什么处置放在网页层：暂停/续播/回看进度只有网页层知道（mpv 只是执行器），
 * 原生也读不到进度条当前位置；原生只报事实，符合「下层只报事实、上层处置」的分层约定。
 *
 * 为什么重建不直接对旧地址 loadfile：睡一觉后投屏 worker / 本地中继的端口与会话可能已换，
 * 回看清单地址里写死的 worker 回环 host:port 会失效；所以回看走 40-playback 的 startReplay
 * 重新等 worker、重拼地址，直播走 playChannel 重新 resolvePlayUrl。
 *
 * ⚠️ web/js/45-power.js 在顶层只做三件事：挂 window.__nemoPower、订阅总线、挂 online；
 *    不碰 DOM（单测沙箱按 index.html 顺序直接加载它）。
 */

/* 电源事件状态（纯数据，转移规则在 powerNext）：
 *   locked        屏幕是否锁着（来自 lock / unlock 事件）
 *   sceneKind     null | 'lock' | 'sleep'：现存现场属于「锁屏暂停」还是「休眠停播」
 *   pausedByLock  当前暂停是不是本模块按的（只有这种才在解锁时自动续播 —— 用户自己按的
 *                 暂停不能因为解锁就被顶掉） */
const powerState = { locked: false, sceneKind: null, pausedByLock: false };

/* 播放现场（中断前的快照）；null = 没有待恢复的现场。
 *   { name, group, liveUrl, replay, start, stop, pos, userPaused, reason, at }
 * 只有 liveUrl 是重建必需的，其余都是体验（回看起止/进度、是否保持暂停）。
 * 同时落一份到 localStorage（STORE_KEYS.powerScene）只作留档：自动续播只在同一次运行内做
 * （进程重启后由「恢复上次频道」接管），不读它做自动播放。 */
let powerScene = null;

/* 重建令牌：每次重建/取消/切台都自增，旧的一轮异步流程看到令牌变了就安静退出 */
let powerRebuildSeq = 0;
let powerRebuilding = false;
/* 回看续点：重建回看起播后先记下目标秒数，等 media 快照给出总时长再 seek（见 EV.mpvMedia 订阅） */
let pendingSeekPos = -1;
/* 用户本来暂停着：重建起播后要把暂停态还回去（投屏线路起播是异步的，先挂标志等首帧） */
let powerHoldPaused = false;
/* 本模块自己发起的 playChannel 引起的 channelChanged（计数）：否则会被当成「手动切台」把现场清掉 */
let powerOwnSwitch = 0;

/* ============ 纯函数：事件决策与现场推导（单测直接锁行为） ============ */

/* 事件 → 下一步动作（纯函数）。
 *   ev: 'lock' | 'unlock' | 'sleep' | 'wake'
 *   cur:   { locked, sceneKind, pausedByLock }（当前电源状态）
 *   ctx:   { media, paused, hasCurrent }
 *     media      = 内核/网页视频里有内容（mpvOn；暂停时它仍是 true）
 *     paused     = 当前处于暂停（用户按的、或本模块按的）
 *     hasCurrent = 有当前频道（state.current）
 * 返回 { state: 新状态, actions: [...], userPaused, snapshotReason }：
 *   （返回对象的键仍叫 state；形参改名是为了不被 state-contract 的 `state.xxx` 扫描误算成读了全局 state）
 *   snapshot  保存现场（原因取 snapshotReason）
 *   pause     暂停（锁屏）
 *   resume    解除本模块加的暂停（解锁）
 *   stop      停播（休眠前释放内核与电源断言）
 *   cancel    作废进行中的重建并停播（休眠后正在重建时又锁屏）
 *   rebuild   按现场重建流
 *   defer     醒来但屏幕还锁着：暂缓，等 unlock
 * 不变量：
 *   · 用户自己暂停着（paused 且非 pausedByLock）不因锁屏/解锁改变播放状态；
 *   · 锁屏只暂停不丢流（解锁原地续播）；休眠一定停播（否则系统没机会真睡）；
 *   · 醒来时屏幕还锁着不重建（避免锁屏界面被播放档断言一直点亮）；
 *   · 锁屏暂停期间睡过一觉（没收到 sleep 事件）的话，暂停的流多半已断，醒来转成重建。 */
function powerNext(cur, ev, ctx) {
  const next = {
    locked: !!cur.locked,
    sceneKind: cur.sceneKind || null,
    pausedByLock: !!cur.pausedByLock,
  };
  const actions = [];
  const media = !!(ctx && ctx.media);
  const paused = !!(ctx && ctx.paused);
  // 用户自己的暂停：当前暂停着、但不是本模块按的
  const userPaused = paused && !cur.pausedByLock;
  let snapshotReason = 'sleep';

  if (ev === 'lock') {
    next.locked = true;
    if (cur.sceneKind === 'sleep') {
      // 休眠后正在重建（或等解锁）时又锁上：停掉重建、保持休眠现场等下一次解锁
      actions.push('cancel');
    } else if (media && !paused) {
      // 正在播且没暂停：先记现场（暂停前记，userPaused 才为 false），再暂停
      snapshotReason = 'lock';
      actions.push('snapshot', 'pause');
      next.sceneKind = 'lock';
      next.pausedByLock = true;
    }
    // 用户自己暂停着 / 已被本模块暂停：都不动
  } else if (ev === 'unlock') {
    next.locked = false;
    if (cur.sceneKind === 'sleep') {
      // 休眠停播的现场：解锁后重建（wake 时屏幕锁着则一直等到这一刻）
      actions.push('rebuild');
      next.sceneKind = null;
    } else if (cur.sceneKind === 'lock') {
      if (cur.pausedByLock) actions.push('resume');
      next.sceneKind = null;
      next.pausedByLock = false;
    }
  } else if (ev === 'sleep') {
    if (media || cur.sceneKind === 'lock') {
      snapshotReason = 'sleep';
      actions.push('snapshot', 'stop');
      next.sceneKind = 'sleep';
      next.pausedByLock = false;
    }
  } else if (ev === 'wake') {
    if (cur.sceneKind === 'sleep' || cur.sceneKind === 'lock') {
      if (cur.sceneKind === 'lock') {
        // 锁屏暂停期间机器睡了一觉（sleep 事件没来）：暂停中的流恢复不了，转成重建现场
        snapshotReason = 'sleep';
        actions.push('snapshot', 'stop');
        next.sceneKind = 'sleep';
        next.pausedByLock = false;
      }
      if (next.locked) {
        actions.push('defer');
      } else {
        actions.push('rebuild');
        next.sceneKind = null;
      }
    }
  }

  return { state: next, actions, userPaused, snapshotReason };
}

/* 回看起止时刻（毫秒 {start, stop}）：优先用起播时记下的范围（currentReplayRange）——
 * 通用 catchup 模板是清单头自定义的（常见 yyyyMMddHHmmss），没法从地址通用反解；
 * 央视频投屏清单则是 ?playbacktime=<秒>&playbackend=<秒>，可以从地址兜底反解。 */
function powerReplayRange(url, range) {
  if (range && Number(range.start) > 0 && Number(range.stop) > Number(range.start)) {
    return { start: Number(range.start), stop: Number(range.stop) };
  }
  const s = String(url || '');
  const m1 = /[?&]playbacktime=(\d+)/i.exec(s);
  const m2 = /[?&]playbackend=(\d+)/i.exec(s);
  if (!m1 || !m2) return null;
  const start = Number(m1[1]) * 1000;
  const stop = Number(m2[1]) * 1000;
  if (!(start > 0) || !(stop > start)) return null;
  return { start, stop };
}

/* 现场 → 重建计划（纯函数）：
 *   回看：重开同一档（start/stop）并跳到 pos；起止时刻没记下来时退回直播重取，别晾在错误上
 *   直播：重取流即可；paused 表示重建后要保持暂停（用户睡前就是暂停着的） */
function powerResumePlan(scene) {
  if (!scene || !scene.liveUrl) return null;
  const paused = !!scene.userPaused;
  if (scene.replay) {
    const start = Number(scene.start) || 0;
    const stop = Number(scene.stop) || 0;
    if (start > 0 && stop > start) {
      return { kind: 'replay', start, stop, seekTo: Math.max(0, Number(scene.pos) || 0), paused };
    }
  }
  return { kind: 'live', paused };
}

/* ============ 读取当前播放事实 ============ */

/* media：内嵌内核有文件（mpvOn 在暂停时仍为 true）；浏览器版看 <video> 有没有 src。
 * paused：内嵌看 mpvPaused；浏览器看 video.paused。 */
function powerContext() {
  const video = typeof $ === 'function' ? $('video') : null;
  const hasVideo = !!(video && typeof video.getAttribute === 'function' && video.getAttribute('src'));
  const media = hasEmbeddedPlayer ? !!mpvOn : hasVideo;
  let paused;
  if (hasEmbeddedPlayer) paused = !!mpvPaused;
  else paused = !!(video && video.paused);
  return { media, paused, hasCurrent: !!state.current };
}

/* ============ 动作实现（副作用都在这一层） ============ */

function powerPause() {
  if (hasEmbeddedPlayer) {
    if (mpvOn && !mpvPaused) setMpvPaused(true);
    return;
  }
  const video = $('video');
  if (video && !video.paused) video.pause();
}

function powerResume() {
  if (hasEmbeddedPlayer) {
    if (mpvOn && mpvPaused) setMpvPaused(false);
    return;
  }
  const video = $('video');
  if (video && video.paused && typeof video.getAttribute === 'function' && video.getAttribute('src')) {
    const p = video.play();
    if (p && typeof p.catch === 'function') {
      p.catch((e) => bus.log('[power] 恢复网页播放失败：' + ((e && e.message) || e)));
    }
  }
}

/* 停播并释放资源：重置网页播放器 + mpvStop（原生侧随之释放「播放中」电源档位，系统才睡得下去） */
function powerStopMedia() {
  pendingSeekPos = -1;
  resetPlayer(true);
}

/* 存现场（同步、不依赖网络：休眠通知只给约 1~2 秒） */
function powerSaveScene(reason, userPaused) {
  const ch = state.current;
  if (!ch || !ch.url) return null;
  const liveUrl = ch.liveUrl || ch.url;
  // 回看中 ch.url 是临时回看地址、liveUrl 才是原线路；直播两者相等（playChannel 的约定）
  const replay = !!(ch.liveUrl && ch.liveUrl !== ch.url);
  const old = powerScene;
  let pos = 0;
  if (replay) {
    pos = Number(typeof replayCurrentPos === 'function' ? replayCurrentPos() : 0) || 0;
    // 进度保护：重建回看后还没跳回原位置（或首帧刚出）又被锁屏/休眠时，别把现场进度覆盖成 0
    if (!(pos > 0) && old && old.replay && old.liveUrl === liveUrl && old.pos > 0) pos = old.pos;
  }
  const range = replay
    ? powerReplayRange(ch.url, typeof currentReplayRange === 'function' ? currentReplayRange() : null)
    : null;
  const scene = {
    name: ch.name || '',
    group: ch.group || '',
    liveUrl,
    replay,
    start: range ? range.start : 0,
    stop: range ? range.stop : 0,
    pos,
    userPaused: !!userPaused,
    reason,
    at: Date.now(),
  };
  powerScene = scene;
  store.setJson(STORE_KEYS.powerScene, scene);
  bus.log('[power] 现场已保存（' + reason + '）：' + scene.name +
    (replay ? ' · 回看 ' + Math.round(pos) + 's' : ' · 直播') + (userPaused ? ' · 保持暂停' : ''));
  return scene;
}

/* 重建成功：现场用完了（保留 pendingSeekPos —— 回看续点在首帧后的 media 快照里才执行） */
function powerForgetScene() {
  powerScene = null;
  powerHoldPaused = false;
  store.del(STORE_KEYS.powerScene);
}

/* 彻底清掉现场并作废进行中的重建（手动切台、现场不可用） */
function clearPowerScene(reason) {
  if (powerScene) bus.log('[power] 清掉现场：' + (reason || ''));
  powerScene = null;
  powerRebuildSeq += 1;
  powerRebuilding = false;
  powerHoldPaused = false;
  pendingSeekPos = -1;
  powerOwnSwitch = 0;
  store.del(STORE_KEYS.powerScene);
  powerState.sceneKind = null;
  powerState.pausedByLock = false;
}

/* 作废进行中的重建并停播（休眠后正在重建时又锁屏） */
function powerCancelRebuild() {
  powerRebuildSeq += 1;
  powerRebuilding = false;
  powerHoldPaused = false;
  powerStopMedia();
}

function powerExpectOwnSwitch() {
  powerOwnSwitch += 1;
}

function powerCancelOwnSwitch() {
  if (powerOwnSwitch > 0) powerOwnSwitch -= 1;
}

function powerSleep(ms) {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

function powerOnlineNow() {
  return !(typeof navigator !== 'undefined' && navigator.onLine === false);
}

/* 等网络就绪：唤醒后 Wi-Fi/路由要几秒才回来，这时候把地址丢给 mpv 只会撞失败。
 * 监听 online 事件 + 超时兜底（超时也返回当前值，交给后面起播去试）。 */
function powerWaitOnline(timeoutMs) {
  if (powerOnlineNow()) return Promise.resolve(true);
  return new Promise((resolve) => {
    let done = false;
    const finish = (ok) => {
      if (done) return;
      done = true;
      clearTimeout(timer);
      if (typeof window !== 'undefined' && typeof window.removeEventListener === 'function') {
        window.removeEventListener('online', onOnline);
      }
      resolve(ok);
    };
    const onOnline = () => finish(true);
    const timer = setTimeout(() => finish(powerOnlineNow()), timeoutMs);
    if (typeof window !== 'undefined' && typeof window.addEventListener === 'function') {
      window.addEventListener('online', onOnline);
    }
  });
}

/* 这一轮等多久算失败：投屏线路（/cast/）冷启动要先等 worker 就绪（最长 30s），
 * 原生首帧超时也放宽到 40s；普通线路原生 15s 判失败，这里略长一点让原生 fail 先到。 */
function powerFirstFrameWaitMs(scene) {
  const live = String((scene && scene.liveUrl) || '');
  if (/\/cast\/[a-z0-9]+\.m3u8(\?|$)/i.test(live)) return 45000;
  return 17000;
}

/* 等首帧上屏（或失败）。pausedPlan：用户本来就暂停着，暂停起播时内核可能不产出上屏帧，
 * 只要内核还活着（mpvOn）就算重建完成，别把暂停误判成失败反复重试。 */
function powerWaitFirstFrame(timeoutMs, pausedPlan) {
  return new Promise((resolve) => {
    let done = false;
    const finish = (ok) => {
      if (done) return;
      done = true;
      clearTimeout(timer);
      unFrame();
      unFail();
      resolve(ok);
    };
    const unFrame = bus.on(EV.firstFrame, () => finish(true));
    const unFail = bus.on(EV.playbackFailed, () => finish(false));
    const timer = setTimeout(() => finish(!!(pausedPlan && mpvOn)), timeoutMs);
  });
}

/* 现场 → 频道对象：同进程内 state.current 就是原频道对象（保留 tvgId / catchup 等字段；
 * 回看 / 直播都统一把 url 拨回原直播线路，回看由 startReplay 重新拼地址）。 */
function powerChannelFromScene(scene) {
  const cur = state.current;
  const same = cur && (cur.liveUrl || cur.url) === scene.liveUrl;
  const ch = Object.assign({ name: scene.name, group: scene.group, url: scene.liveUrl }, same ? cur : {});
  ch.url = scene.liveUrl;
  return ch;
}

/* 重建后保持暂停：内核已在（普通/回看线路，playChannel 同步把 mpvOn 置 true）就立刻按暂停；
 * 投屏线路还在等 worker（mpvOn 还是 false），挂标志等首帧到达再按（见 EV.firstFrame 订阅）。 */
function powerHoldPausedAfterStart() {
  if (mpvOn) {
    setMpvPaused(true);
    powerHoldPaused = false;
  } else {
    powerHoldPaused = true;
  }
}

/* 按现场重建播放：等网络 → 起播（最多 3 轮，以首帧上屏为成功判据）→ 回看续点 / 保持暂停。
 * reason 只进日志（wake / unlock / online）。 */
function powerRebuild(reason) {
  const sc = powerScene;
  if (!sc || !sc.liveUrl) return;
  const plan = powerResumePlan(sc);
  if (!plan) { clearPowerScene('现场不可用'); return; }
  const seq = ++powerRebuildSeq;
  powerRebuilding = true;
  powerOwnSwitch = 0;
  pendingSeekPos = -1;
  powerHoldPaused = false;
  const src = state.activeSource || null;
  let succeeded = false;

  (async () => {
    try {
      bus.log('[power] 开始重建播放（' + (reason || '自动') + '）：' + plan.kind + ' · ' + sc.name +
        (plan.kind === 'replay' ? ' @' + Math.round(plan.seekTo) + 's' : '') +
        (plan.paused ? ' · 保持暂停' : ''));
      const online = await powerWaitOnline(15000);
      if (seq !== powerRebuildSeq) return;
      if (!online) bus.log('[power] 等网络恢复超时，仍尝试起播');
      // 稍等一拍：让停播指令（mpv stop）与网络拨号落稳，再 loadfile
      await powerSleep(600);
      if (seq !== powerRebuildSeq) return;

      for (let attempt = 1; attempt <= 3; attempt++) {
        if (seq !== powerRebuildSeq) return;
        const ch = powerChannelFromScene(sc);
        let started = false;
        powerExpectOwnSwitch();
        try {
          if (plan.kind === 'replay') {
            started = await startReplay(ch, plan.start, plan.stop, src);
            if (!started) powerCancelOwnSwitch();
          } else {
            playChannel(ch, src);
            started = true;
          }
        } catch (e) {
          powerCancelOwnSwitch();
          bus.log('[power] 重建起播异常：' + ((e && e.message) || e));
        }
        if (seq !== powerRebuildSeq) return;
        if (!started) {
          bus.log('[power] 第 ' + attempt + ' 轮未能起播，稍后重试');
          await powerSleep(1200 * attempt);
          continue;
        }
        // 回看续点：目标秒数先记下，等 media 快照给出总时长后再 seek（暂停起播时同样有效）
        if (plan.kind === 'replay' && plan.seekTo > 2) pendingSeekPos = plan.seekTo;
        if (plan.paused) powerHoldPausedAfterStart();
        const waitMs = powerFirstFrameWaitMs(sc);
        const ok = await powerWaitFirstFrame(plan.paused ? Math.min(waitMs, 8000) : waitMs, plan.paused);
        if (seq !== powerRebuildSeq) return;
        if (ok) {
          succeeded = true;
          powerRebuilding = false;
          bus.log('[power] 重建完成：首帧已出（第 ' + attempt + ' 轮）');
          if (powerState.locked) {
            // 锁屏事件先于起播到达（睡醒→锁屏界面）：起播完成就按锁屏处置，等解锁再按规则续播
            powerState.sceneKind = 'lock';
            powerState.pausedByLock = !plan.paused;
            powerHoldPaused = false;
            powerSaveScene('lock', plan.paused);
            if (!plan.paused) powerPause();
            return;
          }
          powerForgetScene();
          // 睡一觉后 EPG / 清单头可能已更新：顺带刷一次节目单（失败只记日志，下一轮 tick 会再拉）
          if (typeof loadEpg === 'function') {
            try {
              loadEpg().catch((e) => bus.log('[power] 唤醒后刷新 EPG 失败：' + ((e && e.message) || e)));
            } catch (e) {
              bus.log('[power] 唤醒后刷新 EPG 异常：' + ((e && e.message) || e));
            }
          }
          return;
        }
        bus.log('[power] 第 ' + attempt + ' 轮未出首帧');
        powerHoldPaused = false;
        await powerSleep(1500 * attempt);
      }
      if (seq === powerRebuildSeq) {
        bus.log('[power] 重建三轮均未成功');
        toast('网络恢复后点一次重试可继续播放');
      }
    } finally {
      if (seq === powerRebuildSeq) {
        powerRebuilding = false;
        powerHoldPaused = false;
        if (!succeeded) pendingSeekPos = -1;
      }
    }
  })();
}

/* 事件入口：纯决策 → 落状态 → 依次执行动作。任何一步异常都不许冒泡回原生事件回调。 */
function powerApply(ev) {
  const ctx = powerContext();
  const prevKind = powerState.sceneKind;
  const prevPausedByLock = powerState.pausedByLock;
  const out = powerNext(powerState, ev, ctx);
  Object.assign(powerState, out.state);
  bus.log('[power] 事件 ' + ev + (ctx.media ? '' : '（无播放）') + (ctx.paused ? '·暂停中' : '') +
    ' → ' + (out.actions.length ? out.actions.join('+') : '无动作'));
  for (const a of out.actions) {
    if (a === 'snapshot') powerSaveScene(out.snapshotReason || 'sleep', out.userPaused);
    else if (a === 'pause') powerPause();
    else if (a === 'resume') {
      // 解锁续播完成：现场用完即弃（否则 localStorage 里会一直留着一条已恢复的现场）
      powerResume();
      powerForgetScene();
    } else if (a === 'stop') powerStopMedia();
    else if (a === 'cancel') powerCancelRebuild();
    else if (a === 'rebuild') powerRebuild(ev);
    // 'defer'：什么都不做，等 unlock 再重建
  }
  // 解锁时面对的是一份「不需要续播」的锁屏现场（用户本来就暂停着、或重建时就保持暂停）：
  // 现场没有要继续的播放，清掉
  if (ev === 'unlock' && prevKind === 'lock' && !prevPausedByLock) powerForgetScene();
}

/* ============ 对原生事件与总线事实的订阅 ============ */

/* 原生 power.rs 的 syspower 事件入口（00-tauri-bridge 的 listen('syspower') 调到这里） */
window.__nemoPower = function (kind) {
  try {
    const ev = String(kind || '');
    if (ev !== 'lock' && ev !== 'unlock' && ev !== 'sleep' && ev !== 'wake') {
      bus.log('[power] 忽略未知系统事件：' + ev);
      return;
    }
    powerApply(ev);
  } catch (e) {
    bus.log('[power] 系统事件处置异常：' + ((e && e.message) || e));
  }
};

/* 手动切台一律清现场：本模块重建引起的 channelChanged 地址与现场原线路一致、且已预先挂计数。
 * 不这么做，睡醒后会「续播」到用户切走前那个台，或下次锁屏把旧现场又写回来。 */
bus.on(EV.channelChanged, (p) => {
  const url = p && p.url ? String(p.url) : '';
  if (powerOwnSwitch > 0 && powerScene && url === powerScene.liveUrl) {
    powerOwnSwitch -= 1;
    return;
  }
  powerOwnSwitch = 0;
  clearPowerScene('切换频道');
});

/* 回看续点：首帧后进度条开始轮询 media，拿到总时长（replayDur > 0）再执行一次 seek */
bus.on(EV.mpvMedia, () => {
  if (!(pendingSeekPos > 0)) return;
  if (!mpvOn || !(replayDur > 0)) return;
  const target = pendingSeekPos;
  pendingSeekPos = -1;
  const want = Math.min(target, Math.max(0, replayDur - 1));
  bus.log('[power] 回看续点：跳到 ' + Math.round(want) + 's（总长 ' + Math.round(replayDur) + 's）');
  replaySeekTo(want);
});

/* 投屏线路等首帧期间挂起的「保持暂停」：首帧一到立刻按暂停（用户睡前是暂停着的） */
bus.on(EV.firstFrame, () => {
  if (!powerHoldPaused) return;
  powerHoldPaused = false;
  if (mpvOn) setMpvPaused(true);
});

/* 网络恢复：还有没播起来的现场（唤醒后断网、或三轮重试都失败）时自动补一次重建 */
if (typeof window !== 'undefined' && typeof window.addEventListener === 'function') {
  window.addEventListener('online', () => {
    if (powerScene && !mpvOn && !powerRebuilding && powerState.sceneKind === null) {
      bus.log('[power] 网络恢复，尝试重建播放');
      powerRebuild('online');
    }
  });
}
