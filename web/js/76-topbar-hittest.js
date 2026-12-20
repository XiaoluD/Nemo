'use strict';
/* ===== 顶栏控件矩形上报（仅 App 内）=====
 *
 * 原生拖动条钉在顶栏整条（x>=80、高 52px），不知道网页哪里是按钮 —— 不上报的话
 * 顶栏按钮（预约/录制/设置/一起看等）的点击会被拖动条吃掉。
 * 这里把 header 内可交互元素的矩形推给原生，DragStripView.hitTest 命中即穿透，
 * 空白处才拖窗口。坐标系：AppKit 左下原点，y = innerHeight - cssY - cssH。
 *
 * ⚠️ `.rail-head button` 也在拖动条的覆盖范围内（侧栏升到窗口顶之后，它头顶 52px、
 *    x>=80 那一段正是拖动条）。2026-12-12 五改把抽屉开关和外观键搬进侧栏头顶后
 *    **必须一起上报**，否则两颗键在 App 里是静默死键 —— 网页端（无桥）一切正常，
 *    只有真机点不动，是最难查的一类。
 *
 * 2026-12-12 从 80-watch.js 拆出：它是原生拖动条的配套，与「一起看」没有任何耦合，
 * 混在 watch 文件里纯属历史遗留。必须在 03-bridge.js（nativeBridge）之后加载。 */

function sendHeaderControls() {
  if (!nativeBridge || !nativeBridge.postMessage) return;
  const H = window.innerHeight;
  const rects = [];
  document.querySelectorAll('header button, header input, header select, header [role="button"], header .volwrap, .rail-head button')
    .forEach((el) => {
      if (el.hidden || el.offsetParent === null) return;   // 隐藏态（如全屏 UI 隐藏）不上报
      const r = el.getBoundingClientRect();
      if (r.width <= 0 || r.height <= 0) return;
      rects.push({ x: r.x, y: H - r.y - r.height, w: r.width, h: r.height });
    });
  nativeBridge.postMessage({ action: 'headerrects', rects }).catch(() => {});
}

let headerSendTimer = null;

const sendHeaderControlsSoon = () => {
  clearTimeout(headerSendTimer);
  headerSendTimer = setTimeout(sendHeaderControls, 120);
};

function setupHeaderHitTest() {
  try {
    if (!nativeBridge) return;
    window.addEventListener('resize', sendHeaderControlsSoon);
    window.addEventListener('load', () => sendHeaderControlsSoon());
    // 全屏模式 body class 切换（fs-mode/fs-idle）会显隐顶栏 UI —— class 一变就重发
    new MutationObserver(sendHeaderControlsSoon).observe(document.body, { attributes: true, attributeFilter: ['class'] });
    setTimeout(sendHeaderControls, 800);    // 首屏布局稳定后
    setTimeout(sendHeaderControls, 2500);   // 字体/晚到元素兜底
  } catch (e) {
    nativeBridge && nativeBridge.postMessage({ action: 'jslog', msg: 'setupHeaderHitTest: ' + e.message });
  }
}
setupHeaderHitTest();

/* ===== 一起看：两种模式 =====
   模式 A「同步播放」：成员各自拉源，房主切台广播（可带房主线路 URL，成员直接照拉）。
   模式 B「共享画面」：现由「独立会议窗口」（82 的委托 + meeting.html）承接。
     早先的做法是「原生渲染帧 → /watchframe.jpg → canvas.captureStream → LiveKit 推视频轨」，
     因为 mpv 画在原生 NSView 的 layer.contents 上、WKWebView 里的 <video> 根本看不到；
     该链路（含原生 WatchFrameBus 与 StaticServer 路由）已于 2026-12-12 整体删除。
   语音：房主/成员都用 LiveKit 的 audio track。此前只调了 setMicrophoneEnabled，
   从没监听 trackSubscribed / 把远端音频轨 attach 到 <audio>——所以「麦克风开了
   也没声音」。这条监听在本文件里补齐。
   服务端只签 token，同步全走 LiveKit DataChannel。
   端点不再写死在源码里（2026-12-08）：改由 00-config.js 的 ENDPOINTS 提供，
   源码内零 IP、零域名。换 SFU / 换 token 服务只改配置，本文件不动。
   配置入口是「设置 › 智能 › 高级设置 › 一起看服务地址」（界面可填），
   也可由部署注入 window.NEMO_ENDPOINTS。 */

setupHeaderHitTest();
