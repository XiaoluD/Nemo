'use strict';
/* ---------- 64px 图标轨（2026-12-16 起两档共用：影院 + 日常双轨） ----------
 *
 * 2026-12-16「日常双轨」：同一条轨在 classic ≥961px 也常驻显示（样式见 theme.css 末尾
 * DUAL-RAIL 段）。64px 宽不变，只换皮肤：主题化表面；**不要文字标签、不要角标**
 * （.rb-lb 不建，2026-12-16 用户定）。影院仍是黑渐变。两条路共用同一份 DOM 与转发逻辑。
 *
 * 顺序（2026-12-17 用户定，排法 04 + 设置沉底）：
 *   频道库 ｜ 收藏 · 最近 ｜ 指南 · 一起看 · 提醒（两条横杠 .rb-div），设置钉在轨道底边
 *   搜索不再上轨（频道库列里自带搜索框）；外观快切也不上轨（主题在设置页切）。
 *
 * 下面是影院时代留下的原始设计说明，约束没变：
 *
 * 为什么要有这个文件：`.rail` 是 Vue 渲染的一整个「图标头 + 分类 + 搜索 + 列表 +
 * 底栏」的纵向流，CSS 拆不出独立的一列 —— 想只靠样式做出图标轨，只能把列表挤成
 * 一条缝。所以图标轨必须是**新增的 DOM**。
 *
 * 三条硬约束，决定它长现在这样：
 *
 * 1) 挂在 `.layout` 下、`.rail` **旁边**，不挂在 `.rail` 里。
 *    `.rail` 是 Vue 的挂载点（#rail），往里塞节点会被下一次 patch 抹掉；
 *    兄弟节点 Vue 不认识，一次建好就再没人碰它。
 *
 * 2) 按钮**全部转发**给现有元素，不复制任何逻辑。
 *    图标节点是克隆现有 `<svg>` 来的，不是抄一遍 path —— 以后换图标只改一处。
 *    点击走 `el.click()`：绑定在真实按钮上的监听、aria、禁用态全都跟着走。
 *    代价是被转发的那颗按钮必须存在；查不到就静默跳过（railbar 上少一颗，不报错）。
 *
 * 3) 只在 ≥961px 显示（classic 走 DUAL-RAIL，cinema 走影院段）；≤960 隐藏。
 *    手机/平板不建这条轨：那两档的骨架是纵排，64px 图标轨无处安放。
 */

/* 图标源：全部是**现有节点**的选择器（取它里面的 <svg>）。
   顺序（2026-12-17 用户定，排法 04）：
     频道库 ｜ 收藏 · 最近 ｜ 指南 · 一起看 · 提醒，设置钉在轨道底边。
   横杠用 {div:true} 占位；classic 下 #rb-settings 由 margin-top:auto 顶到底（影院仍是原 8 键顺序）。 */
const RB_ITEMS = [
  {
    key: 'list', title: '频道列表', label: '频道列表', short: '频道库',
    /* 2026-12-17：侧栏头顶那颗键已换成「钉住」图标（pin）—— 轨上这颗不能跟着克隆成图钉，
       直接取图标表里的 panel（「面板 + 竖线」）。 */
    iconName: 'panel', icon: '#railToggle',
    /* 03 深色（focus）：频道库是浮层抽屉，点它开/关抽屉（见 19a-layout-themes.js）；
       其余布局直接收/展中间栏（不再转发头顶那颗键 —— 它现在是钉住开关）。 */
    act: function () {
      if (document.documentElement.dataset.layout === 'focus' && typeof toggleFocusDrawer === 'function') {
        toggleFocusDrawer();
        return;
      }
      if (typeof toggleRailCollapse === 'function') toggleRailCollapse();
      else clickEl('#railToggle');
    }
  },
  { div: true },
  {
    key: 'fav', title: '收藏', label: '收藏', short: '收藏',
    /* 图标源仍是侧栏快捷项（2026-12-17 起是爱心 heart，见 00-core ICON_PATHS）。 */
    icon: '#groups .qbtn[title="收藏"]',
    /* 2026-12-17 用户定（7）：与侧栏解耦 —— 不再模拟点击侧栏 .qbtn，直接改 state.activeCat；
       再次点击（当前已是该分类且中间栏可见）→ 直接隐藏中间栏。实现在 19a 的 railToggleCategory。 */
    act: function () {
      if (typeof railToggleCategory === 'function') {
        railToggleCategory(typeof FAV_CAT === 'string' ? FAV_CAT : '收藏');
      } else { ensurePanel(); clickEl('#groups .qbtn[title="收藏"]'); }
    }
  },
  {
    key: 'recent', title: '最近观看', label: '最近观看', short: '最近',
    icon: '#groups .qbtn[title="最近观看"]',
    act: function () {
      if (typeof railToggleCategory === 'function') {
        railToggleCategory(typeof HIS_CAT === 'string' ? HIS_CAT : '最近观看');
      } else { ensurePanel(); clickEl('#groups .qbtn[title="最近观看"]'); }
    }
  },
  { div: true },
  {
    key: 'epg', title: '节目指南（' + kbd('⇧⌘G') + '）', label: '节目指南', short: '指南',
    icon: '#groups .qbtn[data-guide]',
    act: function () { clickEl('#groups .qbtn[data-guide]'); }
  },
  {
    key: 'watch', title: '一起看：语音房间，房主切台全员跟随', label: '一起看', short: '一起看',
    icon: '#watchBtn',
    /* WATCH-VIEW（2026-12-17）：一起看是停靠视图 —— 视图开着再点一次轨键 = 回播放（同设置键） */
    act: function () {
      const sc = document.getElementById('watchScrim');
      if (sc && !sc.hidden && document.body.classList.contains('watch-view')) { closeDrawer('watchScrim'); return; }
      clickEl('#watchBtn');
    }
  },
  {
    key: 'notify', title: '提醒：预约与录制任务', label: '提醒', short: '提醒',
    icon: '#notifyBtn',
    /* TASK-VIEW（2026-12-17）：同上 —— 再点一次轨键回播放（侧栏铃铛仍是「打开」语义） */
    act: function () {
      const sc = document.getElementById('notifyScrim');
      if (sc && !sc.hidden && document.body.classList.contains('notify-view')) { closeDrawer('notifyScrim'); return; }
      clickEl('#notifyBtn');
    }
  },
  {
    key: 'settings', title: '设置', label: '设置', short: '设置',
    icon: '#settingsBtn',
    act: function () { clickEl('#settingsBtn'); }
  }
];

function clickEl(sel) {
  const el = document.querySelector(sel);
  if (el && typeof el.click === 'function') el.click();
  return !!el;
}

/* 列表相关的动作要求面板是展开的：面板收起时 .rail 是 visibility:hidden，
   按钮照旧能点（程序化点击不看可见性），但用户看不到结果 —— 那比点了没反应更糟。
   所以先展开再动作，一次点击到位。 */
function ensurePanel() {
  /* 03 深色（focus）：频道库是浮层抽屉（开合走 body.lib-open），不是 rail-collapsed —— 直接拉开 */
  if (document.documentElement.dataset.layout === 'focus') {
    if (typeof openFocusDrawer === 'function') openFocusDrawer();
    return;
  }
  /* 2026-12-17：头顶 #railToggle 已改为「钉住」开关，展开中间栏直接调用 toggleRailCollapse */
  if (document.body.classList.contains('rail-collapsed')) {
    if (typeof toggleRailCollapse === 'function') toggleRailCollapse();
    else clickEl('#railToggle');
  }
}

/* 取图标表里的单颗 svg 当图标轨节点（iconName 路径）。与 rbCloneIcon 同口径：20px / rb-ico / 无宽高属性。 */
function rbIconByName(name) {
  if (typeof icon !== 'function') return null;
  const html = icon(name, 20);
  if (!html) return null;
  const wrap = document.createElement('span');
  wrap.innerHTML = html;
  const svg = wrap.firstElementChild;
  if (!svg) return null;
  svg.removeAttribute('width');
  svg.removeAttribute('height');
  svg.setAttribute('class', 'rb-ico');
  svg.setAttribute('aria-hidden', 'true');
  svg.setAttribute('focusable', 'false');
  return svg;
}

function rbCloneIcon(sel) {
  const host = document.querySelector(sel);
  const svg = host && host.querySelector ? host.querySelector('svg') : null;
  if (!svg) return null;
  const c = svg.cloneNode(true);
  /* 现有图标带 width/height 属性（16~20 不等）。图标轨统一 20，
     属性给 CSS 让位：去掉它，否则窄屏媒体查询里的尺寸也会被压住。 */
  c.removeAttribute('width');
  c.removeAttribute('height');
  c.setAttribute('class', 'rb-ico');
  c.setAttribute('aria-hidden', 'true');
  c.setAttribute('focusable', 'false');
  return c;
}

function buildRailbar() {
  if (document.querySelector('.rb-railbar')) return true;
  const host = document.querySelector('.layout') || document.body;
  var bar = document.createElement('nav');
  bar.className = 'rb-railbar';
  bar.setAttribute('aria-label', '主功能');
  /* 2026-12-17 用户：「最左边栏…仍然拖不动」—— 左 64px 图标轨是外壳空白面，按下空白处要能拖窗口。
   * 与 #topbar / #rail 同一套 Tauri 2.13 语义：deep 让子树里任何非可点击元素命中即拖；
   * 轨上的 .rb 按钮是 BUTTON（drag.js 见可点击元素且自身无属性 → 立即判不拖），
   * 真正的交互区不会被误吞。deep 写在这里而不是 00-tauri-bridge.js：本节点由 buildRailbar()
   * 晚建，桥接脚本跑的时候它还不存在。 */
  bar.setAttribute('data-tauri-drag-region', 'deep');

  /* 品牌标（30×30 圆角方块 + 「开」字）已于 2026-12-14 晚按用户要求删除：
   *   「影院模式下，去掉顶部开图标。」
   * 它本来只是这条轨的视觉锚点，没有交互、没有状态。删掉之后 RB_ITEMS 直接从
   * 「频道列表」开始 —— 那是第一个**有功能**的图标，也是这条轨真正的起点。
   * ⚠️ 别顺手把 body.mac 那条 `padding-top: 58px` 一起撤了：那 58px 是给
   * 窗口红绿灯（原生 DragStripView 覆盖顶部 52px）让位的，品牌标只是恰好住进去。 */

  let built = 0;
  RB_ITEMS.forEach(function (it) {
    if (it.div) {
      const d = document.createElement('div');
      d.className = 'rb-div';
      d.setAttribute('role', 'separator');
      bar.appendChild(d);
      return;
    }
    const b = document.createElement('button');
    b.type = 'button';
    b.className = 'rb';
    b.id = 'rb-' + it.key;
    b.title = it.title;
    b.setAttribute('aria-label', it.label);
    const ic = (it.iconName && rbIconByName(it.iconName)) || rbCloneIcon(it.icon);
    if (ic) { b.appendChild(ic); built++; }
    else b.textContent = it.label.slice(0, 1);   // 源图标没渲染出来时的降级
    /* 2026-12-16 用户定：图标轨**不要文字、不要角标** —— 只建图标；名字走 title / aria-label。 */
    b.addEventListener('click', function () { try { it.act(); } catch (e) { console.error('[railbar]', it.key, e); } });
    bar.appendChild(b);
  });

  host.insertBefore(bar, host.firstChild);
  return built > 0;
}

/* 右侧的「频道列表」高亮跟着面板开合，「节目单」高亮跟着节目指南浮层 ——
   和原型 `railList.on` / `railFav.on` 的行为对齐。用 MutationObserver 而不是在
   每处调用点埋钩子：面板开合有三条路径（railToggle / railExpand / 快捷键），
   节目指南也有两条，埋钩子必然漏一条。
   注意「节目单」到的不是 #epg（那是单频道的节目条，在舞台上），
   而是 #epgGridScrim —— 侧栏那颗节目指南键真正打开的是全频道节目指南浮层。 */
let rbObserver = null;

function syncRailbar() {
  const collapsed = document.body.classList.contains('rail-collapsed');
  const list = document.getElementById('rb-list');
  if (list) {
    /* focus：高亮跟着浮层抽屉开合；其余布局跟着侧栏是否展开（原逻辑） */
    const on = document.documentElement.dataset.layout === 'focus'
      ? document.body.classList.contains('lib-open') : !collapsed;
    list.classList.toggle('on', on);
  }
  const grid = document.getElementById('epgGridScrim');
  const epgBtn = document.getElementById('rb-epg');
  if (epgBtn) epgBtn.classList.toggle('on', !!(grid && !grid.hidden));
  /* SET-VIEW（2026-12-16）：设置打开时（body.settings-view）高亮图标轨上的设置键；
     与侧栏齿轮的激活态、#settingsBtn[aria-pressed] 同一事实的三个投影。 */
  const setBtn = document.getElementById('rb-settings');
  if (setBtn) setBtn.classList.toggle('on', document.body.classList.contains('settings-view'));
  /* TASK-VIEW / WATCH-VIEW（2026-12-17）：我的任务 / 一起看视图打开时高亮各自轨键 */
  const watchBtn = document.getElementById('rb-watch');
  if (watchBtn) watchBtn.classList.toggle('on', document.body.classList.contains('watch-view'));
  const notifyBtn = document.getElementById('rb-notify');
  if (notifyBtn) notifyBtn.classList.toggle('on', document.body.classList.contains('notify-view'));
  /* 日常双轨（2026-12-16）：收藏 / 最近观看的高亮与侧栏 .qbtn.on 同源 —— state.activeCat。
     侧栏默认只有「一个分类选中」；双轨下它被折进图标轨，高亮必须跟着同一份状态走。 */
  const cat = (typeof state === 'object' && state) ? state.activeCat : '';
  const favBtn = document.getElementById('rb-fav');
  if (favBtn) favBtn.classList.toggle('on', cat === (typeof FAV_CAT === 'string' ? FAV_CAT : '收藏'));
  const recBtn = document.getElementById('rb-recent');
  if (recBtn) recBtn.classList.toggle('on', cat === (typeof HIS_CAT === 'string' ? HIS_CAT : '最近观看'));
}

/* 2026-12-19 滚动顺滑：滚动 #list 期间给侧栏挂 .rail-scrolling（CSS 暂停轨道里的装饰动画、
   关掉频道行 hover 的边框过渡），停手 140ms 摘掉。scroll 不冒泡 → 在 document 捕获阶段接；
   passive 不拦原生滚轮/触摸手势。滚动容器的类名 .chans 由 Sidebar.vue 模板写死。 */
let railScrollTimer = 0;
function setupRailScrollIdle() {
  if (window.__railScrollIdle) return;
  window.__railScrollIdle = true;
  document.addEventListener('scroll', function (e) {
    const t = e.target;
    if (!t || !t.classList || !t.classList.contains('chans')) return;
    const rail = document.getElementById('rail');
    if (!rail) return;
    rail.classList.add('rail-scrolling');
    clearTimeout(railScrollTimer);
    railScrollTimer = setTimeout(function () {
      const r = document.getElementById('rail');
      if (r) r.classList.remove('rail-scrolling');
    }, 140);
  }, { capture: true, passive: true });
}

let rbSideSubscribed = false;
function setupRailbar() {
  try {
    setupRailScrollIdle();
    /* 侧栏每次重算（分类切换 / 收藏变化 / 搜索）都同步一遍图标轨：
       徽标数、收藏/最近的高亮都长在侧栏模型上，不订阅就只能等下一次 DOM 变动。 */
    if (!rbSideSubscribed && typeof onSideRender === 'function') {
      rbSideSubscribed = true;
      onSideRender(function () { try { syncRailbar(); } catch (e) {} });
    }
    if (!buildRailbar()) {
      /* 侧栏是 Vue 异步挂载的，第一次跑大概率还没渲染出 .quick-row。
         指数退避重试，最多约 2.4s —— 再晚就不该等了，宁可少两颗图标。 */
      let tries = 0;
      const tick = function () {
        if (buildRailbar() || ++tries > 8) { syncRailbar(); startRbObserver(); return; }
        setTimeout(tick, 80 * tries);
      };
      setTimeout(tick, 60);
      return;
    }
    syncRailbar();
    startRbObserver();
  } catch (e) {
    console.error('[railbar] 初始化失败', e);
  }
}

function startRbObserver() {
  if (rbObserver) return;
  rbObserver = new MutationObserver(syncRailbar);
  rbObserver.observe(document.body, { attributes: true, attributeFilter: ['class'] });
  ['epgGridScrim', 'epg'].forEach(function (id) {
    const el = document.getElementById(id);
    if (el) rbObserver.observe(el, { attributes: true, attributeFilter: ['hidden'] });
  });
  syncRailbar();
}

if (document.readyState === 'loading') {
  document.addEventListener('DOMContentLoaded', function () { setTimeout(setupRailbar, 0); });
} else {
  setTimeout(setupRailbar, 0);
}
