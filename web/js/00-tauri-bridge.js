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
        // 原生侧直接切的暂停态（Windows 托盘「暂停 / 继续」与媒体键，见 win_shell.rs）：
        // 主窗口在后台时 WebView2 会把网页脚本压后几十秒，等不及走 menu → click 那一圈，
        // 所以内核由原生翻，这里只把网页自己的 `mpvPaused` 与暂停按钮图标对齐到实况。
        // `mpvPaused` / `setPauseUI` 都是 10-mpv-pip.js 的顶层绑定（全局词法环境），
        // 回调发生在运行期，取得到；拿不到就静默跳过，不影响别的 mpv 事件。
        if (p[0] === 'paused') {
          try {
            mpvPaused = p[1] === 'true' || p[1] === '1';
            if (typeof setPauseUI === 'function') setPauseUI(mpvPaused);
          } catch (_) {}
          return;
        }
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

    // ---- Windows 专属：无边框窗口的自绘标题栏按钮（2026-12-17 Windows 移植；菜单入口 2026-12-18 删）----
    // 为什么需要：Windows 用 decorations(false) 的无边框窗口（画面由 mpv 子窗口直出，网页层
    // 必须透明），系统标题栏、最小化/最大化/关闭全都没有了，这几件事必须由网页补回。
    // 2026-12-18 晚用户「你把上边栏的菜单栏去掉吧」：顶栏右上那颗 ≡「菜单」键（#winMenu）已删。
    //   完整应用菜单只留托盘右键一处（之前已从 mac 菜单栏整体迁过去，入口与功能一致）；
    //   `menu_popup` 命令仍在 Rust 侧注册，只是网页不再有按钮调它。
    // 红线：只在 Windows 生效 —— 判据写 navigator.platform 前缀 Win；macOS / 浏览器里整段
    // 不执行，DOM、样式、事件与原来一字不差。样式用注入的 <style> 且每条都挂 html.native-win，
    // 不改 theme.css（vendor 产物，改动会触发 b-vendor-fresh 基线）。
    // （窗口动作优先走 Tauri 全局 window API，拿不到时退回 invoke('plugin:window|…')）
    (function () {
      var plat = '';
      try {
        plat = (typeof navigator !== 'undefined' && navigator.platform) || '';
      } catch (_) {}
      if (plat.indexOf('Win') !== 0) return;

      function wlog(m) {
        try {
          bridgeHandler.postMessage({ action: 'jslog', msg: '[win] ' + m }).catch(function () {});
        } catch (_) {}
      }
      try {
        document.documentElement.classList.add('native-win');
      } catch (_) {}

      // 禁止 WebView2 的 Chromium 默认右键菜单（刷新/检查/另存为）。
      // 用捕获阶段 preventDefault：不拦事件传播，网页自己的自定义右键菜单照常能收到 contextmenu。
      try {
        document.addEventListener('contextmenu', function (e) { e.preventDefault(); }, true);
      } catch (_) {}

      function winApi() {
        try {
          var T = window.__TAURI__;
          if (T && T.window && typeof T.window.getCurrentWindow === 'function') return T.window.getCurrentWindow();
        } catch (_) {}
        return null;
      }
      function curLabel() {
        try {
          var m = internals.metadata && internals.metadata.currentWindow;
          if (m && m.label) return m.label;
        } catch (_) {}
        return 'main';
      }
      function winCmd(method, arg) {
        var w = winApi();
        if (w && typeof w[method] === 'function') {
          try { return Promise.resolve(arg === undefined ? w[method]() : w[method](arg)); } catch (e) { return Promise.reject(e); }
        }
        return invoke('plugin:window|' + method, { label: curLabel() });
      }

      // ⚠️ 第一行：把全页的 `app-region` 一律压成 no-drag（干掉 WebView2 的「原生拖拽区域」）。
      // 2026-12-18 真机根因（「有声音没图像」）：
      //   theme.css 里给 .topbar / .rail / .rb-railbar 写了 `-webkit-app-region: drag`。WebView2
      //   支持这个属性 = 它在**本进程 UI 线程**上维护一张「拖拽区命中图」：给主窗口塞几十个
      //   WS_EX_TRANSPARENT 的 Chrome_WidgetWin_0 子窗口当命中格（真机数到 66 个，铺满客户区），
      //   页面一有样式/布局变化就 UpdateDraggableRegions → 逐个 SetWindowPos 重排。本机
      //   WebView2 159.0.4402.55 上这套东西失控成死循环：主线程 70~85% 内核态耗在
      //   NtUserSetWindowPos（栈：embeddedbrowserwebview.dll → NtUserSetWindowPos），子窗口矩形
      //   每秒都在变。后果是 WebView2 的帧提交与 IPC 被饿死：页面 JS 定时器从 60.0s 一路漂到
      //   166s，原生发的 `mpv firstframe` 事件迟迟跑不到，`正在连接…` 覆盖层就一直盖在 mpv 上
      //   → 用户看到的是「有声音没图像、一直正在连接」。
      //   （同类事故：WebView2Feedback #5798、cc-switch #8321，后者同样以撤掉原生拖拽区收场。）
      // 拖动不靠这个属性：Tauri 的 drag.js 按 `data-tauri-drag-region` 在 mousedown 里直接调
      // `start_dragging`（见 00-tauri-bridge.js markDragRegion），与 CSS app-region 无关，
      // 所以整页 no-drag 之后顶栏 / 侧栏 / 图标轨照旧能拖。只在 Windows 壳（html.native-win）生效。
      var CSS = [
        'html.native-win,html.native-win *{-webkit-app-region:no-drag!important;app-region:no-drag!important}',
        'html.native-win #winCtl{position:fixed;top:0;right:0;z-index:950;display:flex;align-items:center;height:44px;user-select:none;-webkit-user-select:none}',
        'html.native-win #winCtl button{appearance:none;-webkit-appearance:none;border:0;outline:0;margin:0;padding:0;background:transparent;color:inherit;opacity:.82;width:46px;height:44px;display:grid;place-items:center;cursor:default;border-radius:0;box-shadow:none;transition:background .12s ease,opacity .12s ease}',
        'html.native-win #winCtl button:hover{background:rgba(128,128,128,.18);opacity:1}',
        'html.native-win #winCtl button:active{background:rgba(128,128,128,.28)}',
        'html.native-win #winCtl #winClose:hover{background:#e81123;color:#fff;opacity:1}',
        'html.native-win #winCtl #winClose:active{background:#bf0f1d;color:#fff}',
        'html.native-win #winCtl svg{display:block;pointer-events:none}',
        'html.native-win #winCtl #winMax .wm-rest{display:none}',
        'html.native-win #winCtl #winMax.is-max .wm-max{display:none}',
        'html.native-win #winCtl #winMax.is-max .wm-rest{display:block}',
        'html.native-win body.fs-mode #winCtl,html.native-win[data-layout=tv] #winCtl{display:none}',
        'html.native-win:is([data-layout=cinema],[data-layout=focus]) #winCtl{display:none}',
      ].join('\n');

      var ICON = {
        min: '<svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true"><path d="M0 5h10" stroke="currentColor" stroke-width="1" fill="none"/></svg>',
        max: '<svg class="wm-max" width="10" height="10" viewBox="0 0 10 10" aria-hidden="true"><rect x="0.5" y="0.5" width="9" height="9" rx="1.2" fill="none" stroke="currentColor" stroke-width="1"/></svg>'
          + '<svg class="wm-rest" width="10" height="10" viewBox="0 0 10 10" aria-hidden="true" fill="none" stroke="currentColor" stroke-width="1"><path d="M2.5 0.5h7v7"/><rect x="0.5" y="2.5" width="7" height="7" rx="1"/></svg>',
        close: '<svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true"><path d="M0.5 0.5l9 9M9.5 0.5l-9 9" stroke="currentColor" stroke-width="1" fill="none"/></svg>',
      };

      function install() {
        try {
          if (!document.body || document.getElementById('winCtl')) return;
          if (!document.getElementById('winCtlStyle')) {
            var st = document.createElement('style');
            st.id = 'winCtlStyle';
            st.textContent = CSS;
            (document.head || document.documentElement).appendChild(st);
          }
          var box = document.createElement('div');
          box.id = 'winCtl';
          box.setAttribute('role', 'group');
          box.setAttribute('aria-label', '窗口控制');
          function mk(id, title, inner) {
            var b = document.createElement('button');
            b.type = 'button';
            b.id = id;
            b.title = title;
            b.setAttribute('aria-label', title);
            b.innerHTML = inner;
            box.appendChild(b);
            return b;
          }
          var bMin = mk('winMin', '最小化', ICON.min);
          var bMax = mk('winMax', '最大化', ICON.max);
          var bClose = mk('winClose', '关闭', ICON.close);
          document.body.appendChild(box);

          bMin.addEventListener('click', function () {
            winCmd('minimize').catch(function (e) { wlog('最小化失败: ' + e); });
          });
          bMax.addEventListener('click', function () {
            winCmd('toggleMaximize').then(function () { setTimeout(syncMax, 60); }, function (e) { wlog('最大化失败: ' + e); });
          });
          bClose.addEventListener('click', function () {
            winCmd('close').catch(function (e) { wlog('关闭失败: ' + e); });
          });

          var syncing = false;
          function syncMax() {
            if (syncing) return;
            syncing = true;
            winCmd('isMaximized').then(function (v) {
              syncing = false;
              var on = !!v;
              bMax.classList.toggle('is-max', on);
              var t = on ? '还原' : '最大化';
              bMax.title = t;
              bMax.setAttribute('aria-label', t);
            }, function () { syncing = false; });
          }
          // 双击顶栏（Tauri 内置 drag.js 的 toggle_maximize）、Win+↑/↓、拖到屏幕上沿都会改最大化状态：
          // 只认 resize 事件回头再问一次，不猜。
          if (typeof window.addEventListener === 'function') {
            window.addEventListener('resize', function () { setTimeout(syncMax, 80); });
          }
          // ---- Windows 键盘：F11 全屏 + Ctrl 组合键 ----
          // 为什么不靠菜单 accelerator：popup 菜单（window.popup_menu）不保证派发 muda 的
          // 加速键（见 menu.rs handle_native 注释）。所以带 Ctrl 的组合在这里接；
          // 单键（空格 / F / ↑↓ / 数字 / M / R / E / Esc）仍由 50-bindings.js 的
          // handleShortcut 处理，互不重叠。菜单命令统一走 window.__nemoMenu(id)。
          document.addEventListener('keydown', function (e) {
            if (e.key === 'F11') {
              e.preventDefault();
              if (typeof toggleFullscreen === 'function') toggleFullscreen();
              return;
            }
            if (!e.ctrlKey || e.altKey || e.metaKey) return;
            var tag = (e.target && e.target.tagName || '').toLowerCase();
            if (tag === 'input' || tag === 'textarea' || tag === 'select') return;
            var k = (e.key || '').toLowerCase();
            var id = null;
            if (k === 'r' && e.shiftKey) id = 'retry';
            else if (k === 'r') { e.preventDefault(); location.reload(); return; }
            else if (k === 'p' && e.shiftKey) id = 'pip';
            else if (k === 'p') id = 'pause';
            else if (k === 'f' && e.shiftKey) { e.preventDefault(); if (typeof toggleFullscreen === 'function') toggleFullscreen(); return; }
            else if (k === ',') id = 'settings';
            else if (k === '=' || k === '+') id = 'volup';
            else if (k === '-') id = 'voldown';
            else if (k === 'c' && e.shiftKey) id = 'copy';
            else if (k === 'd' && e.shiftKey) id = 'fav';
            else if (k === 't' && e.shiftKey) id = 'rec';
            else if (k === 'b' && e.shiftKey) id = 'book';
            else if (k === 'a' && e.shiftKey) id = 'ai';
            else if (k === 'g' && e.shiftKey) id = 'epggrid';
            else if (k === 'w' && e.shiftKey) id = 'watch';
            else if (k === 'u' && e.shiftKey) id = 'update';
            else if (k === 'o' && e.shiftKey) id = 'openurl';
            else if (k === 'u') id = 'checkupd';
            if (id) {
              e.preventDefault();
              if (typeof window.__nemoMenu === 'function') window.__nemoMenu(id);
            }
          }, true);
          syncMax();
          wlog('标题栏按钮已安装');
        } catch (e) {
          wlog('标题栏按钮安装失败: ' + e);
        }
      }
      if (document.readyState === 'loading') {
        document.addEventListener('DOMContentLoaded', install, { once: true });
      } else {
        install();
      }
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
