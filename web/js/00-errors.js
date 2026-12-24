'use strict';
/* ===== 前端错误面（P1 #8）：四个入口，一个出口 =====
 *
 * 入口（都从 window 上挂，不依赖任何业务模块）：
 *   ① 'error' 事件、event.target 不是元素 —— JS 异常       → NEMO-WEB-701 / web.js.error
 *   ② 'error' 事件、event.target 是元素   —— 资源加载失败  → NEMO-WEB-704 / web.white_screen
 *   ③ 'unhandledrejection'               —— 没接住的 Promise → NEMO-WEB-702 / web.js.rejection
 *   ④ 启动 5 秒后关键锚点还不在            —— 白屏            → NEMO-WEB-704 / web.white_screen
 *
 * 出口只有一个：jslog（bridge.rs:263 那个分支，带可选 level/code/event）。
 * 为什么不写第二个出口：四个入口各发各的日志，检索时就要记四套写法；
 * 「一个出口」才能做到「报障码在界面上看到的，日志里一定 grep 得到」。
 *
 * 结构化那一侧（Rust emit("nemo-err", payload)）是**旁路**：
 *   收到 → nemoErrCard() 弹一张报障卡（标题 + 一句人话 + 恢复动作 + 报障码·事件 ID）。
 *   没收到 / 没订阅也不影响今天的行为 —— 每处 .catch 里的 Err(String) 文案一直在。
 *
 * ⚠️ 加载位置：05-bus.js 与 00-core.js 之后（顶层用 bus.on 推面包屑、用 setOverlay 画卡片）。
 * ⚠️ 代码里不许出现 emoji / 符号字形当图标（tools/test/icons.lint.js 会拦）。
 */

/* ---------- 出口：带 level / code / event 的 jslog ----------
 * 为什么不用 00-core 的 ktLog：ktLog 走 bus.log，只能发一条 msg（INFO + web.js.log）。
 * 前端错误四类各有自己的码与 event —— 不带的话「界面报了码、日志里搜不到」。
 *
 * nativeBridge 是 03-bridge.js 的顶层 const，而本文件比它先加载：加载期（以及任何
 * 早于 03-bridge 的异常捕获里）碰它是 TDZ ReferenceError。所以取值一律包 try，
 * 取不到就按网页版退到 console（网页版没有 tick.log，console 是唯一落点）。 */
function webBridge() {
  try {
    if (typeof nativeBridge !== 'undefined' && nativeBridge
      && typeof nativeBridge.postMessage === 'function') return nativeBridge;
  } catch (_) { /* 桥还没加载（TDZ）→ 按网页版走 */ }
  return null;
}

function webLog(msg, opts) {
  var o = opts || {};
  var body = { action: 'jslog', msg: String(msg == null ? '' : msg) };
  if (o.level) body.level = o.level;
  if (o.code) body.code = o.code;
  if (o.event) body.event = o.event;
  var nb = webBridge();
  if (nb) {
    try {
      var pr = nb.postMessage(body);
      /* 日志出口自己的失败**不许**再变成一条 rejection：IPC 若 reject，会绕到
         unhandledrejection 监听器里再叫一次 webLog，形成自激。 */
      if (pr && typeof pr.catch === 'function') pr.catch(function () { return false; });
      return true;
    } catch (_) { /* 落到 console */ }
  }
  try { if (typeof console !== 'undefined' && console.warn) console.warn('[Nemo] ' + body.msg); } catch (_) {}
  return false;
}

/* 「UI 模块初始化失败」的固定写法（错误码表 WEB 段 NEMO-WEB-703 / web.setup.failed）：
 * 全仓 ~14 处 setup* 的 catch 共用这一组字段。为什么提成常量：这 14 处要的是**同一个码、
 * 同一个 event、同一个级别** —— 各写一遍，迟早有一处写成 level:'error'，
 * 之后按级别筛日志时那一处就漏了。 */
const WEB_SETUP_FAIL = { level: 'warn', code: 'NEMO-WEB-703', event: 'web.setup.failed' };

/* ---------- 面包屑：环形 30 条，答「报错前那十几秒用户点了什么」 ----------
 * Sentry 式 breadcrumbs 的最小实现：只记事实（切台 / 失败 / 改设置 / 开关面板），
 * 不记输入内容。每条 { t, k, v }，v 截到 120 字符 —— 报错时整包挂进日志行。
 * 放 window.__nemoCrumbs 而不是模块内变量：出问题时在控制台能直接看见，
 * 而且与 Rust 侧 LogRing（环形 32 条）形成同一套「现场自带最近 N 条」的做法。 */
window.__nemoCrumbs = window.__nemoCrumbs || [];

function errCrumb(k, v) {
  try {
    var a = window.__nemoCrumbs;
    a.push({ t: Date.now(), k: String(k || ''), v: String(v == null ? '' : v).slice(0, 120) });
    while (a.length > 30) a.shift();
  } catch (_) { /* 面包屑自身不许抛 */ }
}

function errCrumbsText(n) {
  try {
    var a = window.__nemoCrumbs || [];
    return a.slice(-(n || 20)).map(function (c) {
      return c.k + (c.v ? '=' + c.v : '');
    }).join(' | ');
  } catch (_) { return ''; }
}

/* ---------- 文案表（00-errors-text.js，生成物，勿手改） ----------
 * 源是 docs/error-codes.md，生成器 scripts/gen-errors-text.py。文件可能还没生成
 * （P1 期间两边并行落地），所以**每次调用时**才读；读不到就由调用方退到 payload.message
 * —— 没有文案表也不该白屏或抛错。
 * 先读 window.NEMO_ERR_TEXT（当前生成物的写法），取不到再试裸标识符（兜住将来
 * 生成器改成顶层 const 的情况：经典脚本的 const 落在全局词法环境，不挂 window）。 */
function errTableOf(code) {
  var t = null;
  try { t = window.NEMO_ERR_TEXT || null; } catch (_) { t = null; }
  if (!t) {
    try { if (typeof NEMO_ERR_TEXT !== 'undefined') t = NEMO_ERR_TEXT; } catch (_) { t = null; }
  }
  return (t && t[code]) || null;
}

/* ---------- errText(e)：把后端返回的 Err(String) 统一成可展示的一句话 ----------
 * 后端仍返回中文人话串（设计拍板 D5：不把 Err 改成 JSON 对象），形状有两种：
 *   · 新：`错误码 NEMO-MPV-101：这个台 15 秒没出画面` / `NEMO-MPV-101 这个台 15 秒没出画面`
 *   · 旧：纯中文，没有码
 * 规则：
 *   · 没有码 → 原样返回（旧式文案就是这样，别动它）；
 *   · 有码且有细节 → 去掉码和「错误码」前缀，把细节给用户（码在报障卡上，toast 里没用）；
 *   · 只剩一个码 → 用码表里的「用户可见文案」，比让用户看一串 NEMO-… 强。
 * toast 改造只需把 `toast('录制失败：' + e)` 写成 `toast('录制失败：' + errText(e))`。 */
var ERR_CODE_RE = /NEMO-[A-Z]+-\d{3}/;

function errRawText(e) {
  if (e == null) return '';
  if (typeof e === 'string') return e;
  if (typeof e === 'object') {
    if (typeof e.message === 'string') return e.message;
    if (typeof e.detail === 'string') return e.detail;
    try { return JSON.stringify(e); } catch (_) { return String(e); }
  }
  return String(e);
}

function errText(e) {
  var s = errRawText(e).replace(/^\s*(?:Uncaught\s+)?(?:Error:\s*)+/, '').trim();
  if (!s) return '操作没有成功';
  var m = s.match(ERR_CODE_RE);
  if (!m) return s;
  var rest = s.replace(ERR_CODE_RE, '').replace(/错误码/g, '')
    .replace(/^[\s:：,，、·\-—]+/, '').replace(/[\s:，、·\-—]+$/, '').trim();
  if (rest) return rest;
  var t = errTableOf(m[0]);
  return (t && t.title) || s;
}

/* ---------- 报障卡上的恢复动作 ----------
 * 动作词来自错误码表「恢复动作」列（生成物里是 next 数组）。这里是**动作词 → 真实入口**的
 * 唯一映射：按钮只调 cmds.run / 已有函数，不直接认识任何业务模块
 * （直接调 openSettingsPane 之类就成了 00-errors ↔ 业务文件的双向依赖，layers.test 会红）。
 * 键按「归一化后的动作词」写：生成物里带括号说明的（`打开设置（换目录）`、`刷新页面（重新载入菜单项）`）
 * 会先剥掉括号再匹配，所以这里只写主干词。不在表里的动作词不渲染按钮（如「重启应用」「检查网络」
 * 不是网页层能做的事），一律补一颗「知道了」兜底 —— 卡片必须**至少有一个能点的出口**。 */
const NEMO_ERR_ACT = {
  '重试': function () { cmds.run('retry'); },
  '换台': function () { cmds.run('next'); },
  '换源': function () { cmds.run('sources'); },
  '添加新源': function () { cmds.run('sources'); },
  '打开设置': function () { cmds.run('settings'); },
  '打开录制面板': function () { cmds.run('rec'); },
  '查看录制': function () { cmds.run('rec'); },
  '用外部播放器打开': function () { errOpenCurrent(false); },
  '用浏览器打开': function () { errOpenCurrent(true); },
  '刷新页面': function () { errReload(); },
  '重新载入': function () { errReload(); },
  '刷新重试': function () { errReload(); },
  '导出诊断包': function (ctx) { errExportDiag(ctx); },
  '知道了': function () { errCardHide(); }
};

/* 动作词归一：剥掉括号说明（中英文括号）、去空白、「无」不算动作。 */
function errActKey(label) {
  return String(label == null ? '' : label)
    .replace(/（[^）]*）/g, '').replace(/\([^)]*\)/g, '').trim();
}

/* 从「动作词/恢复动作串」里挑出能真执行的，去重并保持原顺序。 */
function nemoErrActs(nexts) {
  var out = [];
  for (var i = 0; i < nexts.length; i++) {
    var k = errActKey(nexts[i]);
    if (!k || k === '无' || !NEMO_ERR_ACT[k]) continue;
    if (out.indexOf(k) < 0) out.push(k);
  }
  return out;
}

/* 后端 `payload.nextStep` 是「恢复动作」原文用 ` · ` 连成的串（无动作时是 `无`）；
 * 文案表缺失时靠它兜底，形状对齐生成物的 next 数组。 */
function errNextOf(payload) {
  var t = errTableOf(payload.code);
  if (t && Array.isArray(t.next) && t.next.length) return t.next.slice();
  return String(payload.nextStep || '').split('·').map(function (s) { return s.trim(); }).filter(Boolean);
}

function errReload() {
  try { location.reload(); } catch (_) { /* 受限环境：忽略 */ }
}

function errOpenCurrent(useBrowser) {
  var url = (state && state.current && state.current.url) || '';
  if (!url) { toast('当前没有正在播的频道'); return; }
  if (useBrowser) { try { window.open(url, '_blank', 'noopener'); } catch (_) {} return; }  // log:ok 浏览器兜底打开失败：用户可手动复制链接
  try {
    if (typeof openInExternal !== 'function') { toast('网页版没有外部播放器入口'); return; }
    Promise.resolve(openInExternal(url)).then(function (r) {
      if (!r) toast('本机没装外部播放器（IINA / VLC / Infuse）');
    }).catch(function () { /* 打开失败已由原函数记录 */ });
  } catch (_) {}  // log:ok 重复弹卡兜底：原函数已记录失败并提示
}

/* 导出诊断包：网页只传码与事件 ID，**路径由 Rust 定**（设计 §9）。
 * 成功后的提示走 toast（不在设置页也看得到），失败给一句人话而不是把异常抛给用户。 */
function errDiagExport(code, eventId) {
  var nb = webBridge();
  if (!nb) return Promise.reject(new Error('诊断包只在桌面 App 内可用'));
  try {
    return Promise.resolve(nb.postMessage({
      action: 'diag-export', code: code || null, eventId: eventId || null,
      /* 可选 crumbs：后端按行写进诊断包的 timeline.jsonl，答「报错前用户点了什么」 */
      crumbs: (window.__nemoCrumbs || []).slice(-30)
    }));
  } catch (e) { return Promise.reject(e); }
}

/* ⚠️ 必须 **return** 这条 Promise：17-settings-ui 的导出按钮靠 `.then` 复位 disabled
 * （QA B-01：不 return 时调用方拿到 undefined → TypeError → 按钮永久灰掉 + 多一条 WEB-701）。
 * 失败由内部 catch 兜成 toast，所以返回的 Promise 不会 reject（调用方不必再写 catch）。 */
function errExportDiag(ctx) {
  var c = ctx || {};
  return errDiagExport(c.code || null, c.eventId || null).then(function (r) {
    if (r && r.path) toast('诊断包已保存到：' + r.path);
    else toast('诊断包已导出');
  }).catch(function (e) {
    toast('导出诊断包失败：' + errText(e));
  });
}

/* ---------- 报障卡 ----------
 * 三行信息，与错误码表「用户只看两样」一致：
 *   标题      = 用户可见文案（码表）         → .ov-title（走 setOverlay）
 *   一句人话  = why（码表；缺失时用 payload.message）→ .ov-sub
 *   恢复动作  = 按钮，≥1 颗                 → .ov-link 同一套外观
 *   报障码行  = `报障码 NEMO-XXX-NNN · 事件 ID xxxxxx` → .ov-keys-hint
 * 为什么复用 setOverlay + 三个既有 class 而不新建样式表：web/vendor/b-theme.css 是
 * web-next 的构建产物，手改会被 tools/test/b-vendor-fresh.test.js 的 sha256 闸门判红；
 * 这里只补几处**内联样式**（按钮是 <button> 不是 <a>，要清掉默认边框），不造新主题色。
 * `nemoErrCard` 是纯增量入口：Rust 不 emit、或文案表没生成，界面都照旧工作。 */
let nemoErrShown = '';   // 屏上那张卡片的「码#事件ID」：同一条错误重播不重画

function errCardHide() {
  nemoErrShown = '';
  try { setOverlay(null); } catch (_) {}  // log:ok 移除遮罩兜底：失败不影响已关闭流程
}

/* 屏上那张卡现在是哪个码（空串 = 没卡）。给「先等后端 nemo-err、没来再兜底」的调用方用：
 * 10-mpv-pip 的 __mpv('fail', text, code) 就是靠它判断 500ms 内卡片有没有被画出来。 */
function errCardCodeShown() {
  return nemoErrShown ? nemoErrShown.split('#')[0] : '';
}

function nemoErrCard(err) {
  var e = err || {};
  var code = String(e.code || 'NEMO-SYS-001');
  var key = code + '#' + (e.eventId || '');
  if (nemoErrShown === key) return;      // 同一条已经画在屏上：别把用户正要点的按钮重画掉
  nemoErrShown = key;

  var t = errTableOf(code) || {};
  /* 兜底**不显示原始 message**（QA A-11）：payload.message 是给日志看的 detail，可能带 URL/路径
     （将来 ui:none 的码走 report_err 时尤其如此）。没有文案表 → 通用标题 + 报障码行 + nextStep 原文，
     原始 detail 只落 console。 */
  var title = t.title || '操作没有成功';
  var why = t.why || '';
  if (!t.title && e.message) {
    if (typeof console !== 'undefined' && console.warn) console.warn('[Nemo] ' + code + ' detail: ' + String(e.message).slice(0, 300));
  }
  var acts = nemoErrActs(errNextOf(e));
  var sub = why;
  /* 没有可执行动作时，把后端的 nextStep 原文当「下一步」说明写出来（不装成按钮）。
     `无` 不是动作（码表里「恢复动作」这一列没动作时就这么写），别渲染成「下一步：无」。 */
  var nextTxt = errActKey(e.nextStep);
  if (!acts.length && nextTxt && nextTxt !== '无') sub = (sub ? sub + '；' : '') + '下一步：' + e.nextStep;
  /* 连 nextStep 也没有（且没有文案表）：给一句能指路的话，别留一行空白。 */
  if (!sub) sub = '把下面的报障码和事件 ID 发给开发者，就能对上日志里的那一条。';

  errCrumb('err', code + (e.eventId ? '#' + e.eventId : ''));
  ktLog('nemo-err ' + code + ' eid=' + (e.eventId || '-') + ' action=' + (e.action || '-'));
  try { setOverlay(title, sub, true); } catch (_) { return; }
  var ov = document.getElementById && document.getElementById('overlay');
  if (!ov) return;

  /* 动作条：第一颗是主操作（品牌色实底 .ov-link），其余是同一族的描边弱化态。 */
  var row = document.createElement('div');
  row.style.display = 'flex';
  row.style.flexWrap = 'wrap';
  row.style.justifyContent = 'center';
  row.style.gap = '10px';
  row.style.marginTop = '14px';
  var labels = acts.length ? acts.slice() : [];
  if (labels.indexOf('知道了') < 0) labels.push('知道了');   // 至少一个出口
  labels.forEach(function (label, i) {
    var b = document.createElement('button');
    b.type = 'button';
    b.className = 'ov-link';
    b.textContent = label;
    b.style.border = '0';
    b.style.marginTop = '0';
    b.style.cursor = 'pointer';
    b.style.fontFamily = 'inherit';
    if (i > 0) {
      b.style.background = 'transparent';
      b.style.color = 'var(--color-ink-inv)';
      b.style.boxShadow = 'inset 0 0 0 1px var(--color-line-strong)';
    }
    b.addEventListener('click', function () {
      try { NEMO_ERR_ACT[label]({ code: code, eventId: e.eventId || null }); } catch (_) {}  // log:ok 卡片动作按钮兜底：二次失败静默（首错已提示）
    });
    row.appendChild(b);
  });

  /* 报障码行：这是用户报障时唯一要抄的东西 —— 码 + 6 位事件 ID（设计 §6.2 规则 3）。 */
  var foot = document.createElement('div');
  foot.className = 'ov-keys-hint';
  foot.textContent = '报障码 ' + code + ' · 事件 ID ' + (e.eventId || '--------');

  ov.appendChild(row);
  ov.appendChild(foot);
}

/* ---------- 面包屑订阅（关键用户动作） ----------
 * ⚠️ 只订**没人拿「订阅者数量」当断言**的事件。EV.sourcesReloaded / prefsChanged /
 * uiToast 三个被 layers.test 钉死「恰好 1 个订阅者」、EV.drawerClosed 被 drawer-probe
 * 钉死「0 个」，多订一个就红 —— 所以这几个不碰（要它们的信息，日志里本来就有）。 */
bus.on(EV.channelChanged, function (p) { errCrumb('ch', p && p.name); });
bus.on(EV.channelSwitched, function (p) { errCrumb('sw', p && p.name); });
bus.on(EV.playRequested, function (p) { errCrumb('play', p && p.ch && p.ch.name); });
bus.on(EV.playbackFailed, function (p) { errCrumb('fail', p && p.detail); });
bus.on(EV.firstFrame, function () { errCrumb('frame', ''); });
bus.on(EV.settingsChanged, function (p) { errCrumb('set', p && Object.keys(p).join(',')); });
bus.on(EV.settingsTabChanged, function (p) { errCrumb('tab', p); });
bus.on(EV.notifyOpened, function (p) { errCrumb('notify', p); });
bus.on(EV.epgUpdated, function () { errCrumb('epg', ''); });

/* ---------- 四个入口：window 上挂两个监听 + 一个 5 秒探针 + nemo-err 旁路 ----------
 * 顶层只用 IIFE 包住注册动作（不在加载期碰 DOM），层叠顺序无关。 */
(function () {
  if (typeof window === 'undefined' || typeof window.addEventListener !== 'function') return;

  /* ① + ② 同一个 'error' 监听，靠 event.target 分流：
   *   捕获阶段（第三参 true）才拿得到资源加载失败的 target（img/script/link 的 error 不冒泡）。
   *   资源失败时 target 是元素；JS 异常时 target 是 window（或事件对象本身）。 */
  window.addEventListener('error', function (ev) {
    try {
      var tgt = ev && ev.target;
      if (tgt && tgt !== window && tgt.tagName) {
        var tag = String(tgt.tagName).toLowerCase();
        var src = String(tgt.src || tgt.href || '').slice(0, 200);
        errCrumb('res', tag);
        webLog('[web] res.failed ' + tag + ' ' + src,
          { level: 'error', code: 'NEMO-WEB-704', event: 'web.white_screen' });
        return;
      }
      var err = ev && ev.error;
      var info = {
        msg: String((ev && (ev.message || (err && err.message))) || '').slice(0, 300),
        src: String((ev && ev.filename) || '').slice(0, 160),
        line: (ev && ev.lineno) || 0,
        col: (ev && ev.colno) || 0,
        stack: String((err && err.stack) || '').slice(0, 1200),
        crumbs: errCrumbsText(20)
      };
      errCrumb('err', info.msg);
      webLog('[web] js.error ' + JSON.stringify(info).slice(0, 1800),
        { level: 'error', code: 'NEMO-WEB-701', event: 'web.js.error' });
    } catch (_) { /* 捕获器自己不许抛，否则会把原异常一起吞掉 */ }
  }, true);

  /* ③ 没接住的 Promise。注意我们自己也**不许**留下未处理的 rejection：
   *   下面每个 .then 都带 .catch，否则这里会把自家人造的错误记成用户错误。 */
  window.addEventListener('unhandledrejection', function (ev) {
    try {
      var r = ev && ev.reason;
      var info = {
        msg: String((r && r.message) || r || '').slice(0, 300),
        stack: String((r && r.stack) || '').slice(0, 1200),
        crumbs: errCrumbsText(20)
      };
      errCrumb('rej', info.msg);
      webLog('[web] js.rejection ' + JSON.stringify(info).slice(0, 1800),
        { level: 'error', code: 'NEMO-WEB-702', event: 'web.js.rejection' });
    } catch (_) {}  // log:ok rejection 日志自身抛错时忽略，防错误处理器内死循环
  });

  /* ④ 白屏探测：启动 5 秒后还找不到关键锚点 = 网页层没起来。
   *   判据用 #catTitle（Sidebar.vue 渲染的空壳 —— **只存在于 Vue 挂载成功时**）。
   *   设计文档里那句 `!querySelector('#rail, .rail')` 在本仓永远为假：#rail 是 index.html
   *   的静态挂载点，Vue 挂了它也在 —— 照抄等于这条探针永不触发。所以顺手把 #rail 的
   *   子节点数一起记进日志：锚点缺席 + rail 空 = 明确的白屏，锚点缺席 + rail 有货 = 侧栏被改过。 */
  setTimeout(function () {
    try {
      if (document.getElementById('catTitle')) return;
      var rail = document.querySelector('#rail');
      var bodyLen = (document.body && document.body.innerHTML.length) || 0;
      errCrumb('white', document.readyState);
      webLog('[web] white_screen ready=' + document.readyState + ' body=' + bodyLen
        + ' railKids=' + (rail ? rail.children.length : -1),
        { level: 'error', code: 'NEMO-WEB-704', event: 'web.white_screen' });
    } catch (_) {}  // log:ok 白屏自检日志自身抛错时忽略，防定时器内连锁抛错
  }, 5000);

  /* 旁路：Rust emit("nemo-err", { code, message, retryable, nextStep, eventId, action })。
   * 用 window.__TAURI__.event.listen（tauri.conf.json 里 withGlobalTauri=true）——
   * 与 00-tauri-bridge.js 读 __TAURI__ 同一个口径；浏览器里没有这个全局，静默跳过。 */
  try {
    var T = window.__TAURI__;
    if (T && T.event && typeof T.event.listen === 'function') {
      T.event.listen('nemo-err', function (ev) {
        try { nemoErrCard((ev && ev.payload) || {}); } catch (_) {}  // log:ok nemo-err 事件回调兜底：二次失败静默（首错已提示）
      });
    }
  } catch (_) { /* 订阅失败 → 回到「只有 Err(String) 文案」的旧行为 */ }
})();
