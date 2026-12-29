'use strict';
/* ---------- 原生桥 / 外部播放器 / 平台检测 ----------
 *
 * 2026-12-08 从 00-core.js（667 行、58 个顶层声明、7 类职责）按「谁在用」拆出。
 * 分组依据是组间引用关系，不是行数：
 *   core-ui (state/UI原语) ← settings ← channels ← bridge ← playurl ← sources
 * 组间共 6 条边、0 对双向，拆完文件级仍是 DAG。
 *
 * ⚠️ 加载顺序看 web/index.html，不以文件名的数字为准：
 *   00-store → 05-bus → 00-core → 01-settings → 02-channels → 03-bridge → 04-playurl → 06-sources
 * 原生桥 / 外部播放器 / 平台检测 这一层只依赖它前面的那些。
 */
/* ---------- 外部播放器（原生 App 有桥；纯网页版没有，按钮自动隐藏） ---------- */

// 原生壳走 window.webkit.messageHandlers.iptv：Swift 壳原生注入，Tauri 壳由
// 00-tauri-bridge.js 垫片挂到同一地址。旧 Windows C# 壳（WebView2）已于 2026-12-16 移除，
// 它那条 __winId + message 事件的 promise 桥一并删掉。
// 浏览器版本（部署在 ECS 上访问）没有这个桥，按钮自动隐藏
const nativeBridge =
  (window.webkit && window.webkit.messageHandlers && window.webkit.messageHandlers.iptv) || null;

/* ---------- 能力开关（2026-12-13） ----------
 * 原先每个能力各写一句加载期常量：
 *   const AI_SUPPORT  = !!(nativeBridge && window.__aiSupport);
 *   const REC_SUPPORT = !!(nativeBridge && window.__recSupport);
 * 两个毛病：① 同一条判据抄两遍，加第三个能力就得抄第三遍；② 算出来就定死，
 * 于是冒烟测试要验证「有桥」那条分支，只能在页面脚本之前伪造整个 window.webkit。
 * 收成一个查询口：**调用时**才判定，并允许 window.__nemoCaps 显式覆盖
 * （部署环境想关掉某个能力时不必去改原生注入）。
 * 注意：这只解决「判据」的注入，不解决「绑定时机」—— setupAI/setupRecording 仍是
 * 启动时跑一次，运行中打开能力要等网页版那一轮把绑定做成可重入。 */
function capOn(name) {
  const over = window.__nemoCaps;
  if (over && typeof over[name] === 'boolean') return over[name];
  if (!nativeBridge) return false;
  if (name === 'ai') return !!window.__aiSupport;
  if (name === 'rec') return !!window.__recSupport;
  return false;
}

/* 把「内部异常写原生日志」这个能力推给事件总线（2026-12-07）
 * 总线自己不该认识 nativeBridge——那是本文件的东西，它一引用就变成 core ↔ bus 的环。
 * 现在是反向注入：底层总线零依赖，能力由上层递下来。 */
bus.setLogger((msg) => {
  try { if (nativeBridge && nativeBridge.postMessage) nativeBridge.postMessage({ action: 'jslog', msg }); } catch (e) {}
});

let externalPlayers = [];
// 内嵌版（VARIANT=embedded）原生桥会回 embedded:true，表示本机自带 libmpv 内核，
// 不需要装任何第三方播放器也能播 FLV / 组播。
let hasEmbeddedPlayer = false;

/* ---------- 平台检测：iOS / iPadOS PWA 与 macOS App 的差异化处理 ---------- */
const IS_TOUCH = ('ontouchstart' in window) || navigator.maxTouchPoints > 0;
// iPadOS 13+ UA 伪装成 Mac（'Macintosh' + 多点触摸）——用触摸点数识别
const IS_IOS = /iPad|iPhone|iPod/.test(navigator.userAgent)
  || (navigator.maxTouchPoints > 1 && /Macintosh/i.test(navigator.userAgent));
const IS_MAC = /Macintosh/i.test(navigator.userAgent) && navigator.maxTouchPoints === 0;
if (IS_MAC) document.body.classList.add('mac');
// IS_WIN 在 00-core.js（比本文件先加载）—— 这里只按它挂 body.win 给样式层用
if (IS_WIN) document.body.classList.add('win');
if (IS_TOUCH) document.body.classList.add('touch');
if (IS_IOS) document.body.classList.add('ios');

async function probeNative() {
  if (!nativeBridge) { window.__diag = 'no-bridge'; return { players: [], embedded: false }; }
  try {
    window.__diag = 'probe-sent';
    const r = await nativeBridge.postMessage({ action: 'probe' });
    window.__diag = 'probe-replied:' + JSON.stringify(r).slice(0, 100);
    return { players: (r && r.players) || [], embedded: !!(r && r.embedded) };
  } catch (e) {
    window.__diag = 'probe-error:' + e;
    return { players: [], embedded: false };
  }
}

async function probePlayers() {
  const r = await probeNative();
  hasEmbeddedPlayer = r.embedded;
  /* 原生壳里 hasEmbeddedPlayer 必须为 true：画面是垫在网页下面的 mpv 视图，网页层透明。
     缺 libmpv（bundle 的 Frameworks 没带上）时网页会退化成 <video> 浏览器路径，
     而原生壳里那条路径既没画面、又把整个屏幕区透成「镂空」（2026-12-17 踩坑）。
     这条日志让「为什么没画面」在 tick.log 里一眼可断，不用再靠 mpv loadfile 缺席反推。 */
  if (nativeBridge && !hasEmbeddedPlayer) {
    try {
      nativeBridge.postMessage({
        action: 'jslog',
        msg: '[boot] 原生壳但内嵌内核不可用（hasEmbeddedPlayer=false）：查 bundle 的 Frameworks/libmpv',
      });
    } catch (e) {}
  }
  const pb = $('pipBtn');
  if (pb) pb.hidden = !hasEmbeddedPlayer;   // 画中画是原生悬浮窗，网页/PWA 没有这个能力
  if (r.version) window.__appVersion = r.version;
  return r.players;
}

async function openInExternal(url) {
  if (!nativeBridge || !url) return null;
  try {
    const r = await nativeBridge.postMessage({ action: 'open', url });
    return (r && r.player) || null;
  } catch (e) {
    return null;
  }
}
