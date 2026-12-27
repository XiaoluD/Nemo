'use strict';
/* ---------- Tauri 2 桥垫片（原生壳迁移专用，浏览器里等于空文件） ----------
 *
 * 迁移的**唯一**改动点就在这里。Swift 壳与 Tauri 壳的差别全被压在 100 行里：
 *
 *   Swift（WKWebView）                       Tauri 2（wry + Rust）
 *   window.webkit.messageHandlers.iptv       invoke('bridge', { msg })
 *     .postMessage(msg) → Promise              → Promise<JSON>
 *   evaluateJavaScript("window.__mpv(..)")   emit('mpv', [kind, text])
 *   DragStripView.hitTest 穿透               [data-tauri-drag-region]
 *
 * 为什么不在 03-bridge.js 里改判据：那会让 `nativeBridge` 的判据跟着动，
 * 而 Swift 版、浏览器版两条分支都会受影响。
 * （旧 Windows C# 壳的 WebView2 分支已于 2026-12-16 连同壳一起移除。）
 * 垫片只做「让老契约在新壳上成立」，因此 `nativeBridge` 的判据一个字都不用改。
 *
 * ⚠️ 加载顺序：必须早于 js/03-bridge.js（它在**加载期**就把 nativeBridge 定下来了）。
 * 位置见 web/index.html 里 00-config.js 那一行之前。
 *
 * ⚠️ 为什么每步都要 try + 打信标：网页层的桥一旦装不上，表现是「所有按钮
 * 都没反应」，而原生侧安静得像没事一样 —— 排查成本极高。第一条真机上踩到的
 * 坑就属于这类：`window.webkit` 在 WKWebView 里已是既有对象，本文件又跑在
 * 严格模式下，`window.webkit = window.webkit || {}` 这种写法一旦碰上不可写
 * 属性就会抛 TypeError，把后面整段桥全废掉。所以这里全程「能装就装，
 * 装不上就记一笔」，绝不假设全局属性可写。
 */
(function () {
  // 诊断信标：网页看不见自己在哪个壳里，但本地静态服务看得到这次请求。
  // 单看 /__shell?t= 就能分清「垫片没跑 / 跑在浏览器里 / 跑在 Tauri 里」，
  // 后面每一步再各带一个 t 值，出问题时一眼定位断在哪一行。
  // P0-3：本地服务的敏感路径（/epgrelay、/__shell、/__probe、/cast/index.json、/cast/warm）
  // 要带本次进程的会话 token。token 由原生 init_script 注入 window.__nemoToken；
  // 浏览器里没有它（也不该有）—— 请求会 403，但那些信标本来就是给壳内诊断用的。
  function tokenQuery() {
    var t = (typeof window !== 'undefined' && window.__nemoToken) || '';
    return t ? '&nt=' + encodeURIComponent(t) : '';
  }

  function beacon(t, e) {
    try {
      if (typeof fetch !== 'function') return;
      var q = '/__shell?t=' + t + tokenQuery();
      if (e) q += '&e=' + encodeURIComponent(String(e).slice(0, 300));
      var p = fetch(q, { cache: 'no-store' });
      // 必须吃掉 rejection：信标发不出去不算错误，但留下未处理的 Promise
      // 会污染宿主环境（离线跑、测试环境里 fetch 被禁用时尤其明显）。
      if (p && typeof p.catch === 'function') p.catch(function () {});
    } catch (_) {
      /* 诊断失败绝不能影响启动 */
    }
  }

  var internals = window.__TAURI_INTERNALS__;
  var hasInvoke = !!(internals && typeof internals.invoke === 'function');
  beacon(hasInvoke ? 'tauri2' : 'none');

  if (!hasInvoke) return;

  try {
    var invoke = internals.invoke.bind(internals);

    // ---- 老契约：postMessage(msg) → Promise<JSON> ----
    var bridgeHandler = {
      postMessage: function (msg) {
        // 「检查更新」单独路由（2026-12-14）。
        //
        // 它是唯一一条要在原生侧发网络请求的 action（GitHub 两次往返，实测网络差时
        // 5 秒级）。走 `bridge` 就是同步命令 → 主线程 → 整窗冻结。
        // 原生命令那边已经挪到线程池（`#[tauri::command(async)]`），这里只是把
        // 这一条 action 改投过去 —— **业务侧一行都不用改**，拿到的仍是同一个 Promise。
        //
        // 为什么不顺手把别的 action 也拆出去：其余 28 条（清单见 docs/bridge-actions.json，
        // 顶层共 29 条）都是本地操作（几十微秒级），拆了只是把一次 IPC 变成两次，没有任何收益。
        if (msg && msg.action === 'appupdate' && msg.op === 'check') {
          return invoke('app_update_check');
        }
        // 内核类 op 改投线程池（2026-12-18 切画质卡死修复）。
        //
        // 主线程同步调 `mpv_set_property_string`（画质三档的 scale/deband…）会等
        // VO 线程执行控制命令，而 VO 线程的出帧/控制回调可能 dispatch_sync 回主队列
        // —— 两边互锁，整窗冻结。原生侧 `mpv_call` 标了 `(async)`，
        // 跑在线程池上，主线程始终空着能接 VO 的回调。
        //
        // 只有三条留在主线程 `bridge` 路上：geometry/rect（要和网页同一次 runloop
        // 落地）、pip（建窗搬 NSView，AppKit 必须主线程）、render（只读原子量）。
        if (msg && msg.action === 'mpv' &&
            msg.op !== 'geometry' && msg.op !== 'rect' &&
            msg.op !== 'pip' && msg.op !== 'render') {
          return invoke('mpv_call', { msg: msg });
        }
        return invoke('bridge', { msg: msg });
      },
    };

    // ---- 把 handler 挂到 Swift 版的地址上：window.webkit.messageHandlers.iptv ----
    // 逐层取，缺哪层补哪层，**只在确实缺失时**才新建；绝不整段重写
    // window.webkit（见文件头那条踩坑记录）。
    function attach() {
      var wk = window.webkit;
      if (!wk) {
        try {
          Object.defineProperty(window, 'webkit', {
            value: {},
            writable: true,
            configurable: true,
          });
          wk = window.webkit;
        } catch (_) {
          return false;
        }
      }
      if (!wk || typeof wk !== 'object') return false;

      var mh = wk.messageHandlers;
      if (!mh) {
        try {
          mh = {};
          wk.messageHandlers = mh;
        } catch (_) {
          try {
            Object.defineProperty(wk, 'messageHandlers', {
              value: {},
              writable: true,
              configurable: true,
            });
            mh = wk.messageHandlers;
          } catch (_) {
            return false;
          }
        }
      }

      try {
        mh.iptv = bridgeHandler;
      } catch (_) {
        try {
          Object.defineProperty(mh, 'iptv', {
            value: bridgeHandler,
            writable: true,
            configurable: true,
          });
        } catch (_) {
          return false;
        }
      }
      return true;
    }

    if (!attach()) {
      beacon('attach-fail');
      return;
    }
    beacon('attached');

    // ---- 兜底：把 html.native 补上 ----
    // index.html 的 <head> 里已经用 __TAURI_INTERNALS__ 提前判过一次；这里是第二层。
    // 为什么还要兜：head 那段探测是同步跑的，任何一个壳将来改了注入时机（或 Tauri 换了
    // 内部字段名），native 类就静默消失 —— 而它的唯一后果是**页面变实底、视频被盖住**，
    // 界面上没有别的症状。补这一行比以后再花两轮排查便宜得多。
    try {
      if (!document.documentElement.classList.contains('native')) {
        document.documentElement.classList.add('native');
      }
    } catch (_) {}

    // ---- 一层自述：把「网页层是不是透明的」写成一行可断言的读数 ----
    // 为什么要落盘：native 类没打上时，界面上唯一的症状是「视频被网页盖住」，
    // 而它跟解码、渲染、几何全都无关 —— 光看原生日志永远对不上号。
    // 这一行把判据固定下来：native=1 且 bodyBg 透明，才是「画面能透出来」。
    //
    // 为什么要等 DOM 就绪再报（2026-12-14）：本垫片现在也被 meeting.html 用，
    // 而它挂在 <head> 里 —— 那一刻 `document.body` 还不存在，读出来是
    // `bodyBg=no-el`。那行读数看着像"测得透明"，实际什么都没测到，比没有更糟。
    // index.html 的脚本在 </body> 前，这条判断对它没有影响（直接就绪）。
    try {
      var bg = function (el) {
        if (!el) return 'no-el';
        try {
          return getComputedStyle(el).backgroundColor || '?';
        } catch (_) {
          return 'err';
        }
      };
      // 原来这里还有一段「谁在挡玻璃」的取证（elementsFromPoint 逐层报背景色）。
      // 2026-12-14 晚整套毛玻璃移除后没有对象可测，一并删掉了；下面这行 shell= 留着，
      // 它证明的是 native 类与 body 底色的实际值，跟材质无关。
      var reportShell = function () {
        bridgeHandler.postMessage({
          action: 'jslog',
          msg:
            '[web] shell=tauri2 native=' +
            (document.documentElement.classList.contains('native') ? 1 : 0) +
            ' bodyBg=' + bg(document.body) +
            ' screenBg=' + bg(document.getElementById('screen')),
        });
      };
      if (document.body) {
        reportShell();
      } else {
        document.addEventListener('DOMContentLoaded', reportShell, { once: true });
      }
    } catch (_) {}

    // ---- 反向通道：Rust emit → 网页的全局函数 ----
    // 注意：这几个 window.__xxx 是 03-bridge.js / 15-menu.js / 18-app-update.js
    // 在**运行期**才赋值的，所以必须回调时再查一次，不能此刻把函数抓下来。
    var api = window.__TAURI__ || {};
    var listen = api.event && api.event.listen;
    if (typeof listen === 'function') {
      listen('mpv', function (e) {
        var p = e.payload || [];
        // 第三参是错误码（2026-12-24 日志体系 P1 #7：mpv 侧 emit("fail", msg, code)）。
        // 照旧透传：__mpv 只读前两参的老实现拿第三个参数也不受影响（它按 kind 分支），
        // 所以这一行对「不传第三参」的事件同样成立。kind 的取值集合不许在这里改。
        if (typeof window.__mpv === 'function') window.__mpv(p[0], p[1], p[2]);
      });
      listen('upd', function (e) {
        var p = e.payload || {};
        if (typeof window.__upd === 'function') window.__upd(p.stage, p.done, p.total);
      });
      listen('updErr', function (e) {
        var p = e.payload || {};
        if (typeof window.__updErr === 'function') window.__updErr(p.msg);
      });
      listen('menu', function (e) {
        var p = e.payload || {};
        if (typeof window.__nemoMenu === 'function') window.__nemoMenu(p.id);
      });
      // 画中画状态由原生广播（2026-12-14）：窗口被用户直接关掉时，网页这一侧的
      // `pipOn` 是唯一的真相来源，不广播它就会一直以为还在画中画里，
      // 表现是「下次按 ⇧⌘P 先发一次关闭，要按两次才回来」。
      listen('pip', function (e) {
        if (typeof window.__pip === 'function') window.__pip(!!e.payload);
      });
      // 窗口进出全屏（来源不限：菜单 ⌃⌘F / 系统绿灯 / 网页那颗按钮）。
      // 网页只跟随，不自己猜 —— 详见 js/52-fs.js 里 applyFsMode 的说明。
      listen('winfs', function (e) {
        if (typeof window.__nemoWinFs === 'function') window.__nemoWinFs(!!e.payload);
      });
      // 系统锁屏 / 解锁 / 休眠 / 唤醒（2026-12-27）：原生 power.rs 的观察者只报事实，
      // 载荷是 kind 字符串（'lock' | 'unlock' | 'sleep' | 'wake'）；
      // 暂停、存现场、醒来重建流全在 js/45-power.js（加载期就挂好 __nemoPower）。
      listen('syspower', function (e) {
        if (typeof window.__nemoPower === 'function') window.__nemoPower(e.payload);
      });
      beacon('events-ok');
    }

    // ---- 顶栏拖动：替代 Swift 的 DragStripView ----
    // wry 的 data-tauri-drag-region 只在**命中元素本身**时触发拖动，
    // 顶栏里的按钮是子元素，照样可点 —— 这正是 Swift 版 hitTest 穿透想达到的效果，
    // 而且不需要网页再上报 headerrects。
    //
    // 影院布局下顶栏被 `display:none`（theme.css），隐藏元素命中不了，
    // 窗口就拖不动了（2026-12-15 用户报障）。所以另建一条透明拖动条
    // `#ktDragStrip`：样式只在影院布局显示（同样在 theme.css），
    // 平时 `display:none` 不占位也不拦点击。全屏时同样隐藏。
    function markDragRegion() {
      var bar = document.getElementById('topbar');
      // deep：顶栏里任何非可点击子元素（A01 面包屑的圆徽 / 台名 / 节目名 / 胶囊）按下
      // 都能拖窗口。bare 只认命中顶栏本身，A01 让 .brand 撑满整条顶栏后点哪都落在
      // 子节点上 → 顶栏拖不动（2026-12-17 用户：「鼠标选中界面，不能移动」）。
      // Tauri 2.13 drag.js 的 isDragRegion 原生支持 'deep'，按钮等可点击元素仍会先拦截。
      if (bar) bar.setAttribute('data-tauri-drag-region', 'deep');
      // 2026-12-17 13:54 用户：「只有上边栏是正常的，最左边栏，和中间栏仍然拖不动」。
      // 左 64px 图标轨与中间频道库列也是外壳的空白面，按下空白处都该能拖窗口：
      //   · 中间栏 aside#rail：这里只打 deep。真正不能拖的子区域（搜索行 / 分类行 /
      //     频道列表 #list / 宽度拖拽条 #railResizer）由 Sidebar.vue 模板直接写好
      //     data-tauri-drag-region="false" 拦住 —— 那些是输入、滚动、指针拖拽区，
      //     跟着 deep 走会把点搜索框、抓滚动条、拉宽度都误判成拖窗口。
      //   · 左图标轨 .rb-railbar：deep 写在 19-railbar.js 建节点那行（它比本函数晚建）。
      // deep 语义与顶栏一致：按钮 / 输入等可点击元素先拦截，点它们不会变成拖窗口。
      var rail = document.getElementById('rail');
      if (rail) rail.setAttribute('data-tauri-drag-region', 'deep');
      if (!document.getElementById('ktDragStrip') && document.body) {
        var strip = document.createElement('div');
        strip.id = 'ktDragStrip';
        strip.setAttribute('data-tauri-drag-region', '');
        strip.setAttribute('aria-hidden', 'true');
        document.body.appendChild(strip);
      }
    }
    if (document.readyState === 'loading') {
      document.addEventListener('DOMContentLoaded', markDragRegion);
    } else {
      markDragRegion();
    }

    // ---- 双击顶栏「最大化/还原」：改走原生逐帧动画（2026-12-15）----
    // 为什么要拦：Tauri 内置 drag.js 双击时调 plugin:window|internal_toggle_maximize
    // → NSWindow.zoom:。macOS 的系统动画（~280ms）**期间一条 Resized 都不发**，
    // 视频视图（autoresizingMask 关闭、几何全靠 Resized 驱动）整段停在旧位置，
    // 动画最后一帧才「啪」地跳到终点 ⇒ 界面丝滑、视频不同步（用户报障）。
    // 这里在捕获阶段（window，早于 drag.js 挂在 document 冒泡阶段的 mouseup）截下
    // 双击，改调 win_zoom_toggle：Rust 侧按 60fps 逐帧改窗口 frame，每一步都发
    // Resized，网页与视频照旧走同一条「呈现同步」链路（和鼠标拖边框完全一致）。
    // 其余行为与 drag.js 对齐：只认 Mac 的 mouseup + detail===2 + 光标未动 + 命中
    // 拖动区；单击拖动（start_dragging）不拦，仍由 drag.js 走系统拖动。
    (function () {
      if (typeof navigator !== 'undefined' && navigator.platform
        && navigator.platform.indexOf('Mac') !== 0) return;
      // 契约测试（tools/test/tauri-bridge.test.js）的沙箱只给了最小 window 壳，没有
      // addEventListener；缺了它整段跳过，别让垫片在加载期抛错把后面的桥初始化一起带走。
      if (typeof window.addEventListener !== 'function') return;
      var CLICKABLE = { A: 1, BUTTON: 1, INPUT: 1, SELECT: 1, TEXTAREA: 1, LABEL: 1, SUMMARY: 1 };
      var ROLES = { button: 1, link: 1, menuitem: 1, tab: 1, checkbox: 1, radio: 1, switch: 1, option: 1 };
      function isClickable(el) {
        if (CLICKABLE[el.tagName]) return true;
        if (el.hasAttribute && el.hasAttribute('contenteditable') && el.getAttribute('contenteditable') !== 'false') return true;
        if (el.hasAttribute && el.hasAttribute('tabindex') && el.getAttribute('tabindex') !== '-1') return true;
        return !!(el.getAttribute && ROLES[el.getAttribute('role')]);
      }
      function isDragRegion(path) {
        for (var i = 0; i < path.length; i++) {
          var el = path[i];
          if (typeof HTMLElement !== 'undefined' && !(el instanceof HTMLElement)) continue;
          var attr = el.getAttribute('data-tauri-drag-region');
          if (isClickable(el) && attr === null) return false;
          if (attr === null) continue;
          if (attr === 'false') return false;
          if (attr === 'deep') return true;
          if (attr === '' || attr === 'true') return el === path[0];
        }
        return false;
      }
      var downX = 0, downY = 0, armed = false;
      window.addEventListener('mousedown', function (e) {
        if (e.button === 0 && e.detail === 2 && isDragRegion(e.composedPath())) {
          downX = e.clientX; downY = e.clientY; armed = true;
        }
      }, true);
      window.addEventListener('mouseup', function (e) {
        if (!armed) return;
        armed = false;
        if (e.button !== 0 || e.detail !== 2) return;
        if (e.clientX !== downX || e.clientY !== downY) return;
        if (!isDragRegion(e.composedPath())) return;
        e.preventDefault();
        e.stopImmediatePropagation();
        bridgeHandler.postMessage({ action: 'jslog', msg: '[zoom] js 拦截双击，调 win_zoom_toggle' });
        // 调不到（旧壳 / 权限）就退回内置行为，别把最大化整个弄没
        invoke('win_zoom_toggle').catch(function (err) {
          bridgeHandler.postMessage({ action: 'jslog', msg: '[zoom] invoke 失败: ' + err });
          try { invoke('plugin:window|internal_toggle_maximize'); } catch (_) {}
        });
      }, true);
    })();

    // ---- 启动自检：IPC 到底通不通 ----
    // 成功会走到 Rust 的 [bridge] jslog；被 capability 拒掉能抓到错误原文。
    // 两样都没有 = invoke 从未 settle，说明请求连 IPC 通道都没出去。
    bridgeHandler.postMessage({ action: 'jslog', msg: '[selftest] tauri ipc ok' }).then(
      function () {
        beacon('ipc-ok');
      },
      function (e) {
        beacon('ipc-fail', e);
      }
    );

    // ---- 诊断：设置面板/CLI 都能看到当前跑在哪个壳里 ----
    window.__nemoShell = 'tauri2';
    beacon('shim-done');
  } catch (e) {
    // 兜底：任何一步抛了都把原文送回去，而不是让整段桥人间蒸发
    beacon('shim-throw', e);
  }
})();
