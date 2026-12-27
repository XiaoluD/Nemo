'use strict';
/* ===== 一起看 · 房间层 =====
 *
 * 建房 / 加入 / 连接 / 断开 / 抽屉入口，以及「共享模式把房间交给独立会议窗口」的
 * 委托（watchDelegateToMeeting）与回接轮询（watchPollMeeting）。
 *
 * ⚠️ watchConnect 与 watchPollMeeting 必须同文件：连上后开始轮询，轮询发现窗口关了
 *    再调 watchConnect 回接 —— 拆到两个文件就是文件级双向依赖，coupling.js 会红。
 *    动手前先算了函数级依赖矩阵，就是为了避开这个环。
 *
 * 依赖方向：本文件 → 80（watchApi / watchChatLine / watchSendRaw / watchApplyMode）；
 *           → 81（watchAddTile / watchAttachTrack / watchDetachTrack / watchClearTiles）；
 *           → 83（watchSetRoomUI / watchStopShare / watchToggleMic 等）。 */

/* ===== 共享模式 · 独立会议窗口（原型屏4，腾讯会议式）
 * 房主选「共享我的屏幕」建房（或跟随房中点通话条「共享」升级）后：
 * 原生弹独立「一起看」窗口（meeting.html，LiveKit 连接只在窗口里），
 * 主程序让位断开房间连接、继续播节目；窗口心跳 /api/meeting，
 * 主程序轮询 /api/room，窗口关了（或心跳超时 10s）自动以房主身份回接。 */
function watchHostNick() {
  return (WATCH.identity || '房主').replace(/·房主$/, '') || '房主';
}

async function watchDelegateToMeeting() {
  if (!nativeBridge || !WATCH.code || !WATCH._token) return false;
  await watchStopShare().catch(() => {});   // 让位前停掉本机采集，避免两路同名轨
  // 会议窗是独立页面，端点/邀请基址走查询串带过去（源码与页面都不写死主机名）：
  //   api = 一起看服务地址（/api/meeting 心跳用）；web = 邀请链接基址（可空）
  const url = location.origin + '/meeting.html?code=' + WATCH.code
    + '&token=' + encodeURIComponent(WATCH._token)
    + '&ws=' + encodeURIComponent(WATCH._ws)
    + '&nick=' + encodeURIComponent(watchHostNick())
    + '&host=1&key=' + encodeURIComponent(WATCH._key)
    + '&api=' + encodeURIComponent(WATCH.api || '')
    + '&web=' + encodeURIComponent(watchWebBase() || '');
  try {
    await nativeBridge.postMessage({ action: 'watch-win', op: 'open', url });
  } catch (e) {
    toast('会议窗口打开失败：' + e.message);
    return false;
  }
  WATCH.delegated = true;
  WATCH.joined = false;   // 先摘旗再断开，避免 disconnected 回调触发 watchReset
  try { WATCH.room && WATCH.room.disconnect(); } catch (e) {}
  WATCH.room = null;
  WATCH.micOn = false; WATCH.camOn = false; WATCH.screenOn = false;
  watchClearTiles();
  watchUnfocus(); watchFocusAutoSid = ''; watchProgramAutoPaused = false;
  watchDucked = false; applyWatchDuck();
  closeDrawer('watchScrim');
  watchSyncBar();
  toast('已弹出「一起看」窗口，节目继续在这里播');
  watchPollMeeting();
  return true;
}

/* 跟随房升级共享：改服务端模式 → 让位给会议窗口 */
async function watchUpgradeToShare() {
  if (!WATCH.isHost || !WATCH.code) return;
  try {
    await watchApi('/api/mode', { code: WATCH.code, key: WATCH._key, mode: 'share' });
  } catch (e) {
    toast('切换共享模式失败：' + e.message);
    return;
  }
  WATCH.mode = 'share';
  watchUpdateModeSub();
  await watchDelegateToMeeting();
}

async function watchPollMeeting() {
  clearTimeout(watchMeetingTimer);
  watchMeetingTimer = setTimeout(async () => {
    if (!WATCH.delegated || !WATCH.code) return;
    try {
      const r = await fetch(WATCH.api + '/api/room?code=' + WATCH.code).then(x => x.json());
      const alive = r.meeting && (Date.now() / 1000 - r.meeting < 10);
      if (alive) { watchPollMeeting(); return; }
      // 会议窗口已关：房主回接（/api/resume 校验密钥+房主昵称后发房主 token）
      const info = await watchApi('/api/resume', { code: WATCH.code, key: WATCH._key, name: watchHostNick() });
      WATCH.delegated = false;
      await watchConnect(info);
      toast('已回接房间（会议窗口已关闭）');
    } catch (e) {
      if (/密钥|回接|房间不存在/.test(e.message || '')) {
        // 密钥已被撤销/不匹配：放弃回接，避免无限轮询
        WATCH.delegated = false;
        watchSyncBar();
        toast('会议窗口已关闭，但邀请密钥已失效，请离开房间重新创建');
        return;
      }
      watchPollMeeting();   // 网络抖动：下一轮再试
    }
  }, 2000);
}

async function watchConnect(info) {
  // 加密房间：watch-svc 随 token 下发房间密钥，LiveKit E2EE（AES-GCM）只在勾选时启用
  let roomOpts = { adaptiveStream: false, dynacast: false };
  if (info.e2ee && info.key) {
    try {
      const kp = new LivekitClient.ExternalE2EEKeyProvider();
      await kp.setKey(info.key);
      roomOpts.e2ee = { keyProvider: kp };
    } catch (e) {
      toast('端到端加密初始化失败，本次以普通模式进房：' + e.message);
    }
  }
  const room = new LivekitClient.Room(roomOpts);
  WATCH.room = room;

  // 远端音轨/视频轨：LiveKit 送来后必须 attach，否则「开麦了也没声」
  room.on('trackSubscribed', (track, publication, participant) => {
    watchAttachTrack(track, publication, participant);
  });
  room.on('trackUnsubscribed', (track) => watchDetachTrack(track));

  WATCH.e2eeOn = !!roomOpts.e2ee;
  room.on('dataReceived', (payload, participant) => {
    let m = null;
    try { m = JSON.parse(new TextDecoder().decode(payload)); } catch (e) { return; }
    const who = participant ? participant.identity : '对方';
    if (m.t === 'chat') watchChatLine(who, m.text, false);
    else if ((m.t === 'switch' || m.t === 'now') && !WATCH.isHost) watchFollowSwitch(m.channel, m.url || '');
    else if (m.t === 'hello' && WATCH.isHost && state.current) {
      // 成员进房握手：成员连上后主动打招呼，房主应答当前频道+线路。
      // 比 participantConnected 盲推可靠——发数据时双方 DataChannel 都已建好
      watchSendRaw({ t: 'now', channel: state.current.name, url: state.current.liveUrl || state.current.url });
    }
    else if (m.t === 'mode' && !WATCH.isHost && typeof watchApplyMode === 'function') watchApplyMode(m.mode, true);
    else if (m.t === 'share' && !WATCH.isHost && typeof watchShowRemoteShare === 'function') watchShowRemoteShare(!!m.on);    else if (m.t === 'bye' && !WATCH.isHost) {
      // 房主离开=房间失去意义（没人切台同步了），成员自动退出。
      watchReset('房主已离开，已自动退出房间');
    }
  });
  room.on('participantConnected', () => {
    watchRenderMembers();
    // 新成员进房：房主把「在看什么 + 哪条线路」发过去，成员端按自动跟随开关决定直接播还是仅提示
    if (WATCH.isHost && state.current) {
      watchSendRaw({ t: 'now', channel: state.current.name, url: state.current.liveUrl || state.current.url });
      if (typeof watchApplyMode === 'function') watchSendRaw({ t: 'mode', mode: WATCH.mode || 'follow' });
    }
  });
  room.on('participantDisconnected', () => watchRenderMembers());
  // 说话降背景音（音频体验规则）：远端有人说话时本机节目音量降到设定比例，
  // 停说 2 秒后恢复；共享全屏时不避让（对方声音就是主角）。
  // 注意：LiveKit JS SDK 事件名是 activeSpeakersChanged（曾误写 activeSpeakers，从不触发）
  let duckTimer = 0;
  room.on('activeSpeakersChanged', (speakers) => {
    const remoteTalking = (speakers || []).some((s) => !s.isLocal);
    if (remoteTalking) {
      clearTimeout(duckTimer);
      watchDuck(true);
    } else {
      clearTimeout(duckTimer);
      duckTimer = setTimeout(() => watchDuck(false), 2000);
    }
  });
  room.on('disconnected', (reason) => {
    if (WATCH.joined && !WATCH.delegated) watchReset('已断开连接' + (reason ? '（' + reason + '）' : ''));
  });
  // 远端音轨挂载：LiveKit SDK 订阅成功后不会自动挂 <audio> 元素，attachedElements
  // 为空意味着完全没有声音输出（这是「权限有但没声音」的根因）。必须显式 attach()；
  // attach 内部会 play()，若被 autoplay 策略拦截则触发下面的 audioPlaybackStatusChanged 兜底。
  // ★ 这些监听必须在 room.connect() 之前注册：房主先共享、访客后进房时，
  //   订阅事件在 connect 返回瞬间就已派发，注册晚了对存量轨道永远收不到（看了个 p 的根因）。
  room.on('audioPlaybackStatusChanged', () => {
    if (!room.canPlaybackAudio) {
      toast('对方的声音被浏览器拦截了，点一下本面板任意处即可恢复');
      $('watchScrim').addEventListener('click', watchResumeAudio, { once: true });
    }
  });
  room.on('trackSubscribed', (track, pub, participant) => {
    if (track.kind === 'audio') { track.attach(); return; }
    watchAddTile(track, participant, false);   // 远端摄像头/屏幕共享 → 小窗
    // 收到屏幕共享：自动切到共享画面（原型第 6 屏「共享优先」）——
    // 放大主屏 + 暂停本机节目 + 6 秒可撤回；手动收起大窗 = 撤销
    if (track.source === 'screen_share') {
      const who = (participant && participant.identity) || '对方';
      watchToggleFocus(track.sid);
      watchFocusAutoSid = track.sid;
      watchProgramAutoPaused = watchProgramSetPaused(true);
      watchUndoToast(who + ' 开始共享，已为你切换', watchUndoAutoFocus);
      // 通话条入口可见（抽屉不关大窗）。仅 App 内需要：网页端抽屉是模态会挡住通话条
      if (nativeBridge && $('watchScrim').hidden) openWatchDrawer();
    }
  });
  room.on('trackUnsubscribed', (track) => {
    if (track.kind !== 'audio') {
      // 正在自动看的共享结束了：收起大窗、恢复节目、提示回跟随
      if (watchFocusAutoSid === track.sid) {
        watchFocusAutoSid = '';
        if (watchFocusSid === track.sid) watchUnfocus();
        if (watchProgramAutoPaused) {
          watchProgramAutoPaused = !watchProgramSetPaused(false);
          toast('共享已结束，已恢复你的播放');
        } else {
          toast('共享已结束');
        }
      }
      watchRemoveTile(track.sid);
    }
  });
  // 本端摄像头/屏幕共享也进小窗（静音预览），方便确认自己画面正常
  room.on('localTrackPublished', (pub, participant) => {
    if (pub.track && pub.track.kind !== 'audio') watchAddTile(pub.track, participant, true);
  });
  room.on('localTrackUnpublished', (pub) => {
    if (pub.track && pub.track.kind !== 'audio') watchRemoveTile(pub.track.sid);
  });
  // 信令地址按环境分流：App/本地用服务器下发的 ws:// 直连（不绕 nginx），
  // https 网页版强制走同站点 wss 反代 /lk（mixed content 不允许 http/ws 混合）。
  // 域名取 location.host（2026-12-20）：自建部署页面与 /lk 反代同源，源码不写死主机名。
  let wsUrl = info.wsUrl;
  if (location.protocol === 'https:' && info.wsUrl.indexOf('ws://') === 0) {
    wsUrl = info.wsUrl.replace(/^ws:\/\/[^/]+/, 'wss://' + location.host + '/lk');
  }
  await room.connect(wsUrl, info.token);
  // 连接一成功就置 joined：connect 与后续赋值之间是异步窗口，期间就会派发
  // 存量轨道的 trackSubscribed（共享自动放大路径会 openWatchDrawer），
  // joined 还是 false 会被误判"未进房"把刚建的 tile 全清掉
  WATCH.joined = true;
  WATCH.isHost = !!info.isHost;
  // 兜底 reconcile：connect 前已注册监听，正常不会漏；但 SDK 对"加入前已存在的
  // 轨道"可能直接置 isSubscribed 而不补事件——连上后扫一遍存量轨道，缺的补上。
  room.remoteParticipants.forEach((p) => {
    p.trackPublications.forEach((pub) => {
      if (pub.isSubscribed && pub.track) {
        if (pub.track.kind === 'audio') { pub.track.attach(); return; }
        if (!WATCH.tiles[pub.track.sid]) {
          watchAddTile(pub.track, p, false);
          if (pub.source === 'screen_share' && !watchFocusSid) {
            watchToggleFocus(pub.track.sid);
            watchFocusAutoSid = pub.track.sid;
            watchProgramAutoPaused = watchProgramSetPaused(true);
            watchUndoToast((p.identity || '对方') + ' 开始共享，已为你切换', watchUndoAutoFocus);
          }
        }
      }
    });
  });
  // 成员进房握手：主动 hello，房主应答 now（当前频道+线路）——解决盲推时
  // DataChannel 未建好导致进房提示/自动开播偶发丢失的问题
  if (!WATCH.isHost) watchSendRaw({ t: 'hello' });
  WATCH.code = info.code;
  WATCH.identity = room.localParticipant.identity;
  WATCH._key = info.key || '';   // 邀请链接的密钥（撤销后由房主重取）
  WATCH._token = info.token || ''; WATCH._ws = info.wsUrl || '';   // 会议窗口接管时复用
  WATCH.mode = info.mode || WATCH.mode || 'follow';               // 服务端权威模式
  watchUpdateModeSub();
  $('watchCodeBig').textContent = WATCH.code;
  const rotBtn = $('watchRotate');
  if (rotBtn) rotBtn.hidden = !WATCH.isHost;
  $('watchChat').innerHTML = '';
  watchChatLine('系统', WATCH.isHost
    ? '房间已创建，把邀请链接发给朋友即可加入'
    : '已加入房间，会跟随房主切台', false);
  if (WATCH.e2eeOn) watchChatLine('系统', '端到端加密已开启：服务器只转密文', false);
  watchRenderMembers();
  watchSetRoomUI(true);
  watchApplyMode(WATCH.mode, false);
  toast(WATCH.isHost ? '房间已创建：' + WATCH.code : '已加入房间：' + WATCH.code);
}

function openWatchDrawer() {
  /* 未配端点就别打开一个「按了必然失败」的面板：直接说缺什么、去哪儿配。
     比让用户点完「创建房间」再吃一个网络错误清楚得多。
     文案由 ENDPOINTS.missingHint 统一给（含「设置 › 智能 › 高级设置」的去处），这里不再拼。

     ⚠️ 2026-12-10 改：原来这里只飘一条 4 秒 toast 就返回。按 ⇧⌘W 的用户看到的是
     「什么都没打开」——写成 bug 就是「快捷键到不了 App」，实际是按键到了、被这里挡了。
     现在把设置面板直接开到「智能 › 高级设置」并把光标放进输入框：按键必有可见反应，
     下一步就落在该填的那一格上（和 toast 并存，toast 说原因、面板给出路）。 */
  if (!WATCH.api) {
    toast(ENDPOINTS.missingHint('一起看服务地址'));
    if (typeof setSettingsOpen === 'function') setSettingsOpen(true);
    /* SET-V2：服务地址在「智能」页的高级折叠（#advWatch）里。不先切页 + 展开，
       focus() 打在 hidden 的输入框上静默无效，用户看到的还是「面板开了但不知道填哪儿」。 */
    if (typeof showSettingsTab === 'function') showSettingsTab('smart');
    const box = $('advWatch');
    if (box) box.open = true;
    const input = $('epWatchApi');
    if (input) {
      input.scrollIntoView({ block: 'center' });
      input.focus();
      input.select();
    }
    return;
  }
  try {
    /* WATCH-VIEW（2026-12-17）：一起看与设置 / 指南同构，是停靠在内容区的视图
       （body.watch-view 唯一开关，见 theme.css）。视图互斥：开它先收起另外三个内容区视图。 */
    ['settingsScrim', 'epgGridScrim', 'notifyScrim'].forEach((id) => {
      const o = $(id);
      if (o && !o.hidden) closeDrawer(id);
    });
    $('watchScrim').hidden = false;
    document.body.classList.add('watch-view');
    if (typeof syncRailbar === 'function') { try { syncRailbar(); } catch (e) { /* 轨未建好 */ } }
    // （原 mpvCall('overlay') 已退役：层级翻转后网页盖在 mpv 之上，抽屉天然可见）
    if (!WATCH.joined && !WATCH.delegated
        && (!WATCH.room || WATCH.room.state !== 'connected')) watchSetRoomUI(false);
  } catch (e) { toast('一起看面板打开失败：' + e.message); }
}

async function watchCreateOrJoin(path) {
  const nick = ($('watchNick').value || '').trim() || '访客';
  const btn = path === '/create' ? $('watchCreate') : $('watchJoin');
  const hint = $('watchHint');
  btn.disabled = true;
  hint.textContent = '';
  try {
    const body = { name: nick };
    if (path === '/create') {
      // E2EE 暂缓上线（vendored SDK 无配套 e2ee worker，勾选已下线）；密钥仍用于链接校验/撤销
      body.e2ee = false;
      body.mode = WATCH.mode || 'follow';
    }
    if (path === '/join') {
      const code = ($('watchCode').value || '').trim().toUpperCase();
      if (!code) throw new Error('请输入房间码');
      body.code = code;
      // 邀请链接携带的密钥：校验+加密用；手输房间码没有它也能进（兼容兜底）
      const u = new URLSearchParams(location.search);
      body.key = u.get('key') || '';
    }
    const info = await watchApi('/api' + path, body);
    info.e2ee = !!body.e2ee;
    await watchConnect(info);
    closeDrawer('watchScrim');   // 连上就收抽屉，专心看片
    if (path === '/create' && WATCH.mode === 'share') {
      // 共享模式（原型屏4）：独立会议窗口接管；无原生桥（网页版）退回应用内共享
      if (nativeBridge && await watchDelegateToMeeting()) return;
      toast('房间已建好：点底部通话条的「共享」把画面推给朋友');
    }
  } catch (e) {
    hint.textContent = '失败：' + e.message;
  } finally {
    btn.disabled = false;
  }
}
