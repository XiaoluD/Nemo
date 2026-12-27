'use strict';
/* ===== 一起看（watch）：状态与渲染原语 =====
 *
 * 原 80-watch.js 一个文件 1482 行、60 个顶层函数，2026-12-12 按职责拆成五个：
 *   80（本文件）  状态、会话基础、成员列表、跟随切台、模式、状态条
 *   81-watch-media 远端轨 attach/detach、胶片条、拖拽、避让、聚焦、离房清理
 *   82-watch-room  建房/加入/连接/断开、抽屉入口、会议窗口委托与回接
 *   83-watch-share 三种共享入口、麦克风/摄像头、设备自检、邀请、房间 UI
 *   84-watch-boot  setupWatch 装配 + 入口调用
 *
 * 拆的依据是**调用方向**不是行数：80 不依赖其余四个，其余四个只往 80 的方向调，
 * 文件级仍是 DAG（`node tools/test/coupling.js` 守着，出现双向依赖就红）。
 *
 * 模式 A「同步播放」：成员各自拉源，房主切台广播（可带房主线路 URL，成员照拉）。
 * 模式 B「共享画面」：已由「独立会议窗口」（82 的委托 + meeting.html）承接。
 *   历史：曾有一条「原生渲染帧 → 127.0.0.1/watchframe.jpg → canvas.captureStream →
 *   LiveKit publishTrack」链路（watchStartShare）。2026-12-12 查出它的唯一入口零调用、
 *   且 watchStopShare 被同名函数覆盖，整段是死代码，已删除；原生侧的 WatchFrameBus.swift
 *   与 StaticServer 的 /watchframe.jpg 也于同日一并清掉（连 mpv 每帧发布、`mpv op=share`
 *   开关一起移除），整条链路现在只剩前端这一处墓碑注释。
 * 语音：LiveKit audio track。远端音轨必须 attach 到 <audio> 才出声 —— 过去只调了
 *   setMicrophoneEnabled、从没监听 trackSubscribed，这是「麦克风开了也没声音」的根因。
 * 服务端只签 token，同步全走 LiveKit DataChannel。
 * 端点不写死在源码（2026-12-08）：由 00-config.js 的 ENDPOINTS 提供，源码内零 IP、
 *   零域名；换 SFU / 换 token 服务只改配置。配置入口是「设置 › 智能 › 高级设置」，
 *   也可由部署注入 window.NEMO_ENDPOINTS。 */

const WATCH = {
  // 自建网页版同源 nginx 反代 /api → watch-svc，避开 https 页面调 http 接口的 mixed content；
  // App/本地环境仍直连 watch-svc 的 http 接口（源码不写死任何主机名）。
  /* 端点配置化：每次现取 ENDPOINTS.get('watchApi')，源码零 IP/域名。
     在「设置 › 智能 › 高级设置」填地址或部署注入 window.NEMO_ENDPOINTS；未配置时提示去设置。 */
  get api() { return ENDPOINTS.get('watchApi'); },
  joined: false, isHost: false, room: null,
  code: '', identity: '', micOn: false,
  camOn: false, screenOn: false,
  tiles: {},           // trackSid → 视频小窗元素（本端+远端统一管）
  screenTrack: null,   // 当前共享的本地视频轨（停止时用）
  shareEl: null,       // 「本应用」共享时的隐藏播放元素
  shareKind: '',       // app | win | desk
  followName: '', followUrl: '', autoFollow: true,   // 成员侧：房主在看什么 + 是否自动跟上
  mode: 'follow',        // 房间模式：follow=跟随切台 / share=屏幕共享（服务端权威）
  delegated: false,      // 共享模式：房间连接已交给独立会议窗口，本机只保留回接信息
  _token: '', _ws: '',   // 最近一次进房凭证（弹会议窗口时直接复用，省一次 /api/resume）
  // 本地「播放器画面共享」兼容字段（v1.9.1 合并保留）：远端音轨 attach 的元素表 + 帧总线状态。
  // 缺了 remoteAudioEls 会让 watchReset 第一步 for...of 抛错、整个离房流程失效（实测）。
  remoteAudioEls: new Map(),
};

let watchMeetingTimer = 0;   // 会议窗口存活的轮询定时器

/* 房间模式文案：跟随=房主切台全员跟随；共享=房主推画面全员观看（原型屏3/4） */
function watchUpdateModeSub() {
  const el = $('watchModeSub');
  if (el) el.textContent = WATCH.mode === 'share'
    ? '成员（房主共享画面，全员观看）'
    : '成员（房主切台，全员跟随）';
}

async function watchApi(path, body) {
  if (!WATCH.api) throw new Error(ENDPOINTS.missingHint('一起看服务地址'));
  const r = await fetch(WATCH.api + path, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  });
  const j = await r.json().catch(() => ({}));
  if (!r.ok) throw new Error(j.error || ('HTTP ' + r.status));
  return j;
}

/* 邀请链接用的公网网页版基址（2026-12-20：不再写死个人域名）。
 *   ① 「设置 › 智能 › 高级设置 › 一起看网页地址」ENDPOINTS.watchWeb（或部署注入）优先；
 *   ② 没配时，如果当前页面本身就是 https 托管的网页版，用当前站点（同源部署）；
 *   ③ App 内（http://127.0.0.1）且没配 → 空串：邀请只发房间码，不拼一个打不开的链接。 */
function watchWebBase() {
  const cfg = ENDPOINTS.get('watchWeb');
  if (cfg) return cfg;
  return location.protocol === 'https:' ? location.origin : '';
}

/* 网页版直达链接：<基址>/?watch=房间码[&key=密钥]。没有基址返回空串。 */
function watchInviteUrl(code, key) {
  const base = watchWebBase();
  if (!base || !code) return '';
  return base + '/?watch=' + code + (key ? '&key=' + key : '');
}

function watchChatLine(from, text, mine) {
  const box = $('watchChat');
  const d = document.createElement('div');
  d.className = 'watch-chat-line' + (mine ? ' mine' : '');
  d.innerHTML = '<b></b><span></span>';
  d.querySelector('b').textContent = from;
  d.querySelector('span').textContent = text;
  box.appendChild(d);
  box.scrollTop = box.scrollHeight;
}

function watchSendRaw(obj) {
  const room = WATCH.room;
  if (!room) return;
  try {
    room.localParticipant.publishData(new TextEncoder().encode(JSON.stringify(obj)), { reliable: true });
  } catch (e) {}
}

/* 房主切台广播：订阅播放链路的 channel:changed 事实，40-playback 不认识一起看。
   2026-12-08 合并 v1.9.0：跟随逻辑升级为「房主同款线路优先 + 自动跟随开关 + 中继提示」。 */
bus.on(EV.channelChanged, (ev) => {
  if (WATCH.joined && WATCH.isHost) {
    watchSendRaw({ t: 'switch', channel: ev.name, url: ev.url || '' });
  }
});

/* 同名频道候选线路：跨聚合 entry 按 normName 收集（与 renderSrcSwitch 同配方） */
function watchCandidates(name) {
  return state.aggregated
    .filter((a) => normName(a.name) === normName(name))
    .flatMap((a) => a.items);
}

/* 挑线路：优先房主同款 url，其次跳过已失败的线路，实在没有就硬上第一条 */
function watchPickRoute(cands, hostUrl) {
  if (hostUrl) {
    const same = cands.find((it) => it.ch.url === hostUrl);
    if (same) return same;
  }
  const failed = failedPlayUrls();
  return cands.find((it) => !failed.has(it.ch.url)) || cands[0];
}

/* 记住房主在看什么（进房/切台都更新），面板「跟随」区据此渲染 */
function watchSetFollow(name, url) {
  WATCH.followName = name || '';
  WATCH.followUrl = url || '';
  watchRenderFollow();
}
/* App 本机中继线路（央视频 /ysp/<台>.m3u8，相对或 127.0.0.1 写法）。
   网页端不跳过——resolvePlayUrl 会把它映射到远程 akira 中继照常播放，
   这里只负责在网页端跟随时说明一句去向。 */

function watchIsRelayLine(url) {
  const path = String(url || '').split('?')[0];
  return /^\/ysp\/[a-z0-9]+\.m3u8$/.test(path)
    || /^https?:\/\/(127\.0\.0\.1|localhost)(:\d+)?\/ysp\/[a-z0-9]+\.m3u8$/.test(path);
}

function watchFollowSwitch(name, url) {
  // 先记住房主在看什么（关自动跟随时也要更新，否则「跟上」按的是旧频道）
  watchSetFollow(name, url);
  const sameAsBefore = WATCH.followName && normName(WATCH.followName) === normName(name);
  const already = state.current && normName(state.current.name) === normName(name);
  if (!WATCH.autoFollow) {
    if (!already) toast('房主切台：' + name + '（自动跟随已关，面板里可手动跟上）');
    return;
  }
  // 已经在看这个台：保留自己选的线路不换——同台不同线画面内容一致，
  // 成员手动选好的线路不该被房主的广播打回（路线 2/3 可用性的关键）。
  // 重复收到的 now（握手+盲推双通道）走静默分支，不重复弹提示
  if (already) {
    if (!sameAsBefore) toast('房主也切到 ' + name + '，与你正在看的一致');
    return;
  }
  const cands = watchCandidates(name);
  // 房主统一拉源（本地路线 3）：房主广播的线路 URL 不在成员清单里时直接照拉——
  // 新用户默认只有内置源时尤其重要。放在 autoFollow 分支内，关跟随时不打扰。
  // 注意带 http(s) 且能在本地清单匹配到同款 url 时交给 watchPickRoute（保留源归属，能显示线路按钮）。
  const sameInList = url && cands.some((it) => it.ch.url === url);
  if (url && /^https?:\/\//i.test(url) && !sameInList) {
    playChannel({ name, url, group: '' }, null, true);
    toast('跟随房主拉源：' + name);
    return;
  }
  if (!cands.length) { toast('没有找到房主在看的频道：' + name); return; }
  const it = watchPickRoute(cands, url);
  if (!mpvOn && watchIsRelayLine(it.ch.url)) {
    // 网页端经远程 akira 中继播放（resolvePlayUrl 负责映射），提示去向
    toast('「' + name + '」是 App 线路，网页端经远程中继播放（画质以 App 内最佳）');
  }
  playChannel(it.ch, it.src);
  watchRenderFollow();   // 起播后刷新线路高亮（渲染发生在 playChannel 之前，选中态会落空）
  toast('跟随房主切台：' + name);
}

function watchRenderMembers() {
  const room = WATCH.room;
  if (!room) return;
  const box = $('watchMembers');
  box.innerHTML = '';
  const add = (name, host) => {
    const d = document.createElement('div');
    d.className = 'watch-member' + (host ? ' is-host' : '');
    d.textContent = name + (host ? '（房主）' : '');
    box.appendChild(d);
  };
  add(WATCH.identity, WATCH.isHost);
  for (const p of room.remoteParticipants.values()) add(p.identity, p.identity.endsWith('·房主'));
  watchSyncBar();   // 通话条成员数同步
}

/* 跟随区渲染：房主在看什么 + 同台可选线路（成员手动换线不打断跟随关系）。
   线路按钮配方与播放器信息条 renderSrcSwitch 一致：源名 + 画质标签，重名编号 */

function watchRenderFollow() {
  const sec = $('watchFollowSec');
  const box = $('watchFollow');
  const routesBox = $('watchRoutes');
  if (!sec || !box || !routesBox) return;
  const show = WATCH.joined && !WATCH.isHost && !!WATCH.followName;
  sec.hidden = !show;
  box.hidden = !show;
  routesBox.hidden = !show;
  $('watchFollowAuto').textContent = WATCH.autoFollow ? '自动跟随：开' : '自动跟随：关';
  $('watchFollowAuto').classList.toggle('on', WATCH.autoFollow);
  if (!show) return;
  $('watchFollowName').textContent = WATCH.followName;
  const cands = watchCandidates(WATCH.followName);
  routesBox.innerHTML = '';
  const labelCount = {};
  cands.forEach((it) => {
    let label = it.src.name;
    const q = qualTag(it.ch.name);
    if (q) label += ' · ' + q;
    if (labelCount[label]) { labelCount[label] += 1; label += ' ' + labelCount[label]; }
    else labelCount[label] = 1;
    const b = document.createElement('button');
    b.className = 'watch-route' + (state.current && (state.current.liveUrl || state.current.url) === it.ch.url ? ' on' : '');
    b.textContent = label;
    b.title = '切换到「' + it.src.name + '」的线路：' + it.ch.url;
    b.addEventListener('click', () => {
      playChannel(it.ch, it.src);   // 手动选线：重置失败记录（auto=false），跟随关系保留
      watchRenderFollow();
      toast('已切换线路：' + label);
    });
    routesBox.appendChild(b);
  });
  routesBox.hidden = cands.length < 2;   // 只有一条线路时不显示换线区
}

/* 手动「跟上」：自动跟随关了也能点一下同步到房主当前频道 */
function watchGoFollow() {
  if (!WATCH.followName) { toast('房主还没开播'); return; }
  const cands = watchCandidates(WATCH.followName);
  if (!cands.length) { toast('没有找到房主在看的频道：' + WATCH.followName); return; }
  const it = watchPickRoute(cands, WATCH.followUrl);
  const relayNote = !mpvOn && watchIsRelayLine(it.ch.url)
    ? '（App 线路，网页端经远程中继播放）' : '';
  playChannel(it.ch, it.src);
  watchRenderFollow();
  toast('已跟上房主：' + WATCH.followName + relayNote);
}

function watchToggleAutoFollow() {
  WATCH.autoFollow = !WATCH.autoFollow;
  watchRenderFollow();
  toast(WATCH.autoFollow ? '自动跟随已开（房主切台你会跟着切）' : '自动跟随已关（切台只提示，不打扰你选台）');
}

/* 观看模式文案（兼容层）：2026-12-08 合并 v1.9.0 后房间模式用 follow/share 语义，
   本地旧的 sync 等价于 follow；这里统一归一，避免旧消息里的 sync 让界面失配。 */

function watchModeLabel(mode) {
  return mode === 'share' ? '共享画面（看房主屏幕）' : '同步播放（各自拉源，房主切台跟随）';
}

function watchApplyMode(mode, fromRemote) {
  WATCH.mode = (mode === 'share') ? 'share' : 'follow';
  // 线上结构里模式卡片是 watchModeFollow / watchModeShare，说明文案在 watchModeSub。
  // 本地旧 DOM（.watch-mode / watchModeSec / watchShare）在合并后已移除，全部做存在性判断。
  const f = $('watchModeFollow'), s = $('watchModeShare');
  if (f) f.classList.toggle('sel', WATCH.mode === 'follow');
  if (s) s.classList.toggle('sel', WATCH.mode === 'share');
  document.querySelectorAll('.watch-mode').forEach((b) => {
    b.classList.toggle('on', b.dataset.mode === WATCH.mode || (WATCH.mode === 'follow' && b.dataset.mode === 'sync'));
  });
  if (typeof watchUpdateModeSub === 'function') watchUpdateModeSub();
  const modeSec = $('watchModeSec');
  if (modeSec) modeSec.textContent = '观看模式：' + watchModeLabel(WATCH.mode);
  const sb = $('watchShare');
  if (sb) sb.hidden = !(WATCH.joined && WATCH.isHost && WATCH.mode === 'share');
  if (!fromRemote && WATCH.joined && WATCH.isHost) {
    watchSendRaw({ t: 'mode', mode: WATCH.mode });
  }
}

/* 共享画面显示：成员看到房主的播放器画面时，共享 <video>（#watchShareVideo，
   z-index 4）直接盖住画面区——层级翻转后网页本就在 mpv 之上，无需再藏原生层。 */

/* 通话条状态同步：抽屉按钮与条上按钮双向一致 */
function watchSyncBar() {
  const bar = $('watchBar');
  const mic = $('watchBarMic');
  const cam = $('watchBarCam');
  const share = $('watchBarShare');
  if (WATCH.delegated) {
    // 会议窗口接管中：主程序只留提示 + 离开，麦克风/摄像头/共享全在窗口里操作
    if (bar) bar.hidden = false;
    if (mic) mic.hidden = true;
    if (cam) cam.hidden = true;
    if (share) {
      share.hidden = false;
      share.disabled = true;
      share.innerHTML = icon('screen', 14) + ' 会议窗口接管中';
      share.classList.add('on');
    }
    const mem = $('watchBarMembers');
    if (mem) mem.innerHTML = icon('users', 14) + ' 房间 ' + esc(WATCH.code) + ' · 节目照常播放';
    return;
  }
  if (share) share.disabled = false;
  if (share) {
    const active = WATCH.screenOn;
    share.innerHTML = active ? icon('stop', 14) + ' 停止共享' : icon('screen', 14) + ' 共享';
    share.classList.toggle('on', active);
    share.hidden = !WATCH.isHost;   // 最小权限：只有房主能发起共享
  }
  if (mic) { mic.hidden = false; mic.innerHTML = icon('mic', 14) + (WATCH.micOn ? ' 关麦' : ' 开麦'); mic.classList.toggle('on', WATCH.micOn); }
  if (cam) { cam.hidden = false; cam.innerHTML = icon('cam', 14) + (WATCH.camOn ? ' 关' : ''); cam.classList.toggle('on', WATCH.camOn); }
  const mem = $('watchBarMembers');
  if (mem && WATCH.room) {
    const names = [WATCH.identity + (WATCH.isHost && !WATCH.identity.endsWith('·房主') ? '（房主）' : '')]
      .concat(Array.from(WATCH.room.remoteParticipants.keys()));
    mem.innerHTML = icon('users', 14) + ' ' + names.length + ' · ' + esc(names.join('、'));
  }
}

/* 视频小窗分三类（原型第 3/6/11 屏）：
   - App 内摄像头（本端+远端）→ #watchFloat：浮在节目画面右上角，可拖拽（跟随模式 PiP，屏3）
   - 网页端摄像头 → #watchFilm 底部胶片条（屏11 FocusLayout：点小放大，共享自动占主位）
   - 屏幕共享 → 抽屉 watchStage：整宽；点它放大到主屏（watchToggleFocus）
   屏幕共享用 contain 保证完整画面 */
