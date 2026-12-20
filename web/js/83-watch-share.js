'use strict';
/* ===== 一起看 · 共享与设备 =====
 *
 * 三种共享入口（整屏 / 窗口 / 本应用）、麦克风与摄像头开关、设备自检（试麦、试摄像头）、
 * 邀请文案、房间 UI 开关（watchSetRoomUI）与共享按钮状态（watchUpdateShareButtons）。
 *
 * ⚠️ 这里只有一个 watchStopShare。2026-12-12 之前有两个同名函数：一个停「播放器画面
 *    共享」、一个停「屏幕共享」，后者把前者覆盖掉，前者连同调用链全是死代码（已删）。
 *    同名覆盖在单文件里还能 grep 出来，拆成多文件后就变成纯加载顺序赌博 —— 所以拆之前
 *    先清重复定义，顺序不能反。
 *
 * 依赖方向：本文件 → 80（watchSyncBar / watchRenderFollow）。80/81/82 反向不依赖本文件。 */

function watchSetRoomUI(on) {
  // 已经在房里（或连接进行中）时，false 只是显示态调整，绝不清理房间资产——
  // trackSubscribed 会在 connect 返回前、state 还是 connecting 时就派发，
  // 此时清 tile 会把共享画面抹掉。真正退房前 watchReset 会先置空 WATCH.room。
  const inRoom = WATCH.joined || !!WATCH.room;
  if (!on && inRoom) {
    $('watchLobby').hidden = true;
    $('watchRoom').hidden = false;
    watchSyncBar();
    const bar = $('watchBar');
    if (bar) bar.hidden = false;
    return;
  }
  $('watchLobby').hidden = on;
  $('watchRoom').hidden = !on;
  const dm = $('watchMic');
  if (dm) { dm.textContent = '开麦克风'; dm.classList.toggle('on', false); }
  WATCH.micOn = false;
  const camBtn = $('watchCam');
  if (camBtn) { camBtn.textContent = '开摄像头'; camBtn.classList.toggle('on', false); }
  WATCH.camOn = false; WATCH.screenOn = false;
  WATCH.screenTrack = null; WATCH.shareEl = null; WATCH.shareKind = '';
  watchUpdateShareButtons();
  // 不清 tile：connect 窗口期派发的 trackSubscribed 会先建 tile、末尾的
  // watchSetRoomUI(true) 再到——在这里清就把共享画面抹了。清 tile 只归 watchReset。
  watchSyncBar();
  // 通话条 / PiP 浮层随房间状态显隐（原型第 3 屏：通话是伴随态，不占页面）
  const bar = $('watchBar');
  if (bar) bar.hidden = !on;
  if (!on) {
    const fl = $('watchFloat');
    if (fl) { fl.innerHTML = ''; fl.hidden = true; }
    watchRenderFollow();   // 回大厅态：跟随区收起
  }
}

/* 恢复被拦截的音频播放（用户手势上下文里调 startAudio 才能生效） */
function watchResumeAudio() {
  const room = WATCH.room;
  if (!room) return;
  room.startAudio()
    .then(() => toast('声音已恢复'))
    .catch(() => {});
}

/* 通话音质：跟随模式下两边节目进度难免有偏差，对方电视里放的节目声
   会被他的麦克风收进去漏给你——听起来就是两套不同步的声音。
   解法是采集端回声消除（AEC）：WebRTC 用本机扬声器输出做参考信号，
   把节目声从麦克风里滤掉，只传人声。降噪/自动增益一并开启。
   注意不是把本地电视静音——那样自己都听不到节目了。 */

async function watchToggleMic() {
  const room = WATCH.room;
  if (!room || !WATCH.joined) return;
  try {
    await room.localParticipant.setMicrophoneEnabled(!WATCH.micOn, {
      echoCancellation: true, noiseSuppression: true, autoGainControl: true,
    });
    watchResumeAudio();   // 开/关麦是用户手势，顺手恢复可能被拦截的远端声音
    WATCH.micOn = !WATCH.micOn;
    const b = $('watchMic');
    if (b) { b.textContent = WATCH.micOn ? '关麦克风' : '开麦克风'; b.classList.toggle('on', WATCH.micOn); }
    watchSyncBar();
    toast(WATCH.micOn ? '麦克风已开（回声消除已启用，仍建议戴耳机）' : '麦克风已关');
  } catch (e) {
    toast('麦克风开关失败：' + e.message);
  }
}

async function watchToggleCam() {
  const room = WATCH.room;
  if (!room || !WATCH.joined) return;
  try {
    await room.localParticipant.setCameraEnabled(!WATCH.camOn);
    WATCH.camOn = !WATCH.camOn;
    const b = $('watchCam');
    if (b) { b.textContent = WATCH.camOn ? '关摄像头' : '开摄像头'; b.classList.toggle('on', WATCH.camOn); }
    watchSyncBar();
    toast(WATCH.camOn ? '摄像头已开（画面在节目右上角小窗，可拖拽）' : '摄像头已关');
  } catch (e) {
    toast('摄像头开关失败：' + e.message);
  }
}

/* ===== 屏幕共享：三种入口
   - 本应用（app）：先尝试免选择器方案——用隐藏 <video> 播放当前频道，
     captureStream 直接抓电视画面发布（系统选择器选不了「本 App」时就靠它）；
     抓不了（编码/格式不支持）再回退到窗口选择器手动选
   - 窗口（win）/桌面（desk）：getDisplayMedia 带 displaySurface 约束，
     让系统选择器默认定位到「窗口」或「整屏」标签（WKWebView 不一定遵守约束，忽略时退化为普通选择器）
   SDK 自带的 setScreenShareEnabled 不透传 displaySurface，所以手动采集 + publishTrack。 */

const WATCH_SHARE_BTNS = [
  ['watchShareApp', 'app', '本应用'],
  ['watchShareWin', 'win', '窗口'],
  ['watchShareDesk', 'desk', '桌面'],
];

function watchUpdateShareButtons() {
  for (const [id, kind, label] of WATCH_SHARE_BTNS) {
    const b = $(id);
    if (!b) continue;   // 抽屉三键已移除（控制收敛到通话条），留空时静默
    const active = WATCH.screenOn && WATCH.shareKind === kind;
    b.textContent = active ? '停止共享' : label;
    b.classList.toggle('on', active);
    b.disabled = WATCH.screenOn && !active;
    // 最小权限（改动项 7）：共享入口仅房主可见
    b.hidden = !WATCH.isHost;
  }
  watchSyncBar();
}

/* 发布采集到的屏幕视频轨（三种入口共用），并处理「系统停止共享」的 ended 事件 */
async function watchPublishShare(mediaTrack, kind) {
  const track = new LivekitClient.LocalVideoTrack(mediaTrack, undefined, false);
  track.source = 'screen_share';
  await WATCH.room.localParticipant.publishTrack(track);
  WATCH.screenTrack = track;
  mediaTrack.addEventListener('ended', () => { watchStopShare().catch(() => {}); });
  WATCH.screenOn = true;
  WATCH.shareKind = kind;
  watchUpdateShareButtons();
  toast('屏幕共享已开启（对方打开面板即可看到）');
}

async function watchStopShare() {
  const t = WATCH.screenTrack;
  WATCH.screenOn = false;
  WATCH.shareKind = '';
  WATCH.screenTrack = null;
  if (WATCH.shareEl) {   // 「本应用」的隐藏播放元素停掉，避免后台继续解码耗电
    WATCH.shareEl.pause();
    WATCH.shareEl.removeAttribute('src');
    WATCH.shareEl = null;
  }
  watchUpdateShareButtons();
  if (t && WATCH.room) {
    try { await WATCH.room.localParticipant.unpublishTrack(t, true); } catch (e) {}
    try { t.stop(); } catch (e) {}
  }
}
/* 「本应用」免选择器共享：隐藏 <video> 放当前频道，captureStream 抓画面。
   限制：依赖浏览器解码能力（WebKit 原生支持 m3u8/H.264；HEVC、裸 .ts、
   Chrome 上的 HLS 都解不了），失败返回 false 让调用方回退到窗口选择器。 */

async function watchShareAppCapture() {
  const url = state.current && state.current.url;
  if (!url) { toast('还没在播放频道：先播一个台，再共享本应用画面'); return false; }
  const v = document.createElement('video');
  v.muted = true; v.playsInline = true;
  if (!v.captureStream) return false;
  v.src = url;
  const ok = await new Promise((resolve) => {
    let done = false;
    const finish = (yes) => { if (!done) { done = true; resolve(yes); } };
    const timer = setTimeout(() => finish(false), 6000);
    v.addEventListener('loadeddata', () => { clearTimeout(timer); finish(v.videoWidth > 0); });
    v.addEventListener('error', () => { clearTimeout(timer); finish(false); });
    v.play().then(() => {
      setTimeout(() => { if (v.videoWidth > 0) { clearTimeout(timer); finish(true); } }, 1500);
    }).catch(() => { clearTimeout(timer); finish(false); });
  });
  if (!ok) { v.removeAttribute('src'); return false; }
  const stream = v.captureStream();
  const mst = stream.getVideoTracks()[0];
  if (!mst) { v.removeAttribute('src'); return false; }
  WATCH.shareEl = v;
  await watchPublishShare(mst, 'app');
  return true;
}

async function watchShare(kind) {
  const room = WATCH.room;
  if (!room || !WATCH.joined) return;
  if (WATCH.screenOn) {   // 共享中点任意一个共享按钮 = 停止
    await watchStopShare();
    toast('屏幕共享已停止');
    return;
  }
  if (!navigator.mediaDevices || !navigator.mediaDevices.getDisplayMedia) {
    toast('当前环境不支持屏幕共享（请用系统浏览器打开页面再试）');
    return;
  }
  try {
    if (kind === 'app') {
      const ok = await watchShareAppCapture();
      if (ok) return;
      toast('电视画面无法直接捕获，请在弹出的选择器里选小丑鱼的窗口');
    }
    const stream = await navigator.mediaDevices.getDisplayMedia({
      video: { displaySurface: kind === 'desk' ? 'monitor' : 'window' },
      audio: false,
    });
    const mst = stream.getVideoTracks()[0];
    if (!mst) throw new Error('没有拿到视频轨');
    await watchPublishShare(mst, kind);
  } catch (e) {
    toast('屏幕共享未开启：' + e.message);
  }
}

/* ===== 设备测试：进房前先验麦克风（音量条）和摄像头（预览），
   与通话互不干扰——测试流只在本地跑，不发布 ===== */

let testMicStream = null, testCtx = null, testRaf = 0;

function watchStopMicTest() {
  cancelAnimationFrame(testRaf); testRaf = 0;
  if (testCtx) { testCtx.close().catch(() => {}); testCtx = null; }
  if (testMicStream) { testMicStream.getTracks().forEach((t) => t.stop()); testMicStream = null; }
  const fill = $('watchTestLevel');
  if (fill) fill.style.width = '0';
  const b = $('watchTestMic');
  if (b) { b.textContent = '测试麦克风'; b.classList.toggle('on', false); }
}

async function watchTestMic() {
  if (testMicStream) { watchStopMicTest(); return; }
  try {
    testMicStream = await navigator.mediaDevices.getUserMedia({ audio: true });
    testCtx = new AudioContext();
    const src = testCtx.createMediaStreamSource(testMicStream);
    const ana = testCtx.createAnalyser();
    ana.fftSize = 256;
    src.connect(ana);
    const buf = new Uint8Array(ana.frequencyBinCount);
    const fill = $('watchTestLevel');
    const tick = () => {
      ana.getByteTimeDomainData(buf);
      let peak = 0;
      for (let i = 0; i < buf.length; i++) { const d = Math.abs(buf[i] - 128); if (d > peak) peak = d; }
      fill.style.width = Math.min(100, Math.round((peak / 128) * 160)) + '%';
      testRaf = requestAnimationFrame(tick);
    };
    tick();
    const b = $('watchTestMic');
    b.textContent = '停止测试'; b.classList.toggle('on', true);
    toast('麦克风测试中：对着麦克风说话，看音量条跳动');
  } catch (e) {
    toast('麦克风测试失败：' + e.message);
  }
}

let testCamStream = null;

function watchStopCamTest() {
  if (testCamStream) { testCamStream.getTracks().forEach((t) => t.stop()); testCamStream = null; }
  const v = $('watchTestPreview');
  if (v) { v.srcObject = null; v.hidden = true; }
  const b = $('watchTestCam');
  if (b) { b.textContent = '测试摄像头'; b.classList.toggle('on', false); }
}

async function watchTestCam() {
  if (testCamStream) { watchStopCamTest(); return; }
  try {
    testCamStream = await navigator.mediaDevices.getUserMedia({ video: true });
    const v = $('watchTestPreview');
    v.srcObject = testCamStream;
    v.hidden = false;
    await v.play().catch(() => {});
    const b = $('watchTestCam');
    b.textContent = '停止测试'; b.classList.toggle('on', true);
    toast('摄像头预览已开启');
  } catch (e) {
    toast('摄像头测试失败：' + e.message);
  }
}

function watchCopyInvite() {
  if (!WATCH.code) return;
  // 邀请链接带密钥：打开免输入直接进房；key 也是链接可撤销的抓手。
  // 基址来自「一起看网页地址」或同源 https 网页版（见 80-watch.js watchInviteUrl）；
  // App 内没配网页地址时不拼链接，只发房间码 —— 不再写死任何个人域名。
  const key = WATCH._key || '';
  const url = watchInviteUrl(WATCH.code, key);
  const lines = ['【小丑鱼·一起看】房间码：' + WATCH.code];
  if (url) {
    lines.push('网页直达（点开即进）：' + url);
    lines.push('（或用 App「一起看」输房间码加入）');
  } else {
    lines.push('（在 App「一起看」输入房间码加入）');
  }
  navigator.clipboard.writeText(lines.join('\n'));
  toast(url ? '邀请已复制' : '邀请已复制（仅房间码：未配置一起看网页地址）');
}
