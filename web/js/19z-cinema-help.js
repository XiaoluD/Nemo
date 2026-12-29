'use strict';
/* 影院模式「讲清功能与用法」四件套（2026-12-15）
 *
 * ① 底栏 ? 按钮 + 快捷键浮层（dialog）
 * ② 控件 tooltip：把键名显示在按钮自己的提示上（Screen.vue / NowBar.vue
 *    的 title 属性由本文件在启动时补齐，避免改动静态 Vue 模板）
 * ③ 首启一次性提示（localStorage 记忆，"别再提示"永久关闭）
 * ④ 空状态说明书：由 00-core.js 的 setOverlay(..., keys=true) 负责，
 *    本文件只提供入口——空态里的「点底栏 ? 查看」通向 ①。
 *
 * 为什么全命令式、不进 Vue 模板：
 *   Screen.vue / NowBar.vue 是刻意做成全静态的（见其头注释）——被旧代码
 *   命令式写得很深（setOverlay 重造 #overlay、renderSrcSwitch 重造 #srcSwitch）。
 *   模板里一旦出现响应式数据，一次 re-render 就会把这些内容抹回初始值。
 *   本模块挂载一次、此后不改 DOM 结构，天然满足"节点不变"。
 *
 * 键位数据来自 core 的 KT_SHORTCUTS（单一数据源），与 handleShortcut 的
 * switch 是同一套真值；改键位只需改 core 的表 + 51-keys 的 handleShortcut switch。
 * 所有键经真机自检 21 条全绿（tools/cinema-prototype-1to4.html 附录）。
 */

/* 首启提示已读标记（"别再提示"写 'never'）存 STORE_KEYS.cinemaHelpSeen（00-store.js）。 */

/* ⚠️ 类名不能用 kbd-help：设置抽屉的 `.row-label.kbd-help`（theme.css）是
 * `display:flex` 的行内键位提示 —— 同名会压过 UA 的 `dialog:not([open]){
 * display:none }`，close() 之后弹窗仍挂在屏幕上（2026-12-15 用户反馈
 * 「弹出框根本无法删除」的根因）。现在独立成 kt-help-dlg。 */
const KT_HELP_CLASS = 'kt-help-dlg';

function ktHelpBuildDialog() {
  if ($('kbdHelpDlg')) return $('kbdHelpDlg');
  const dlg = document.createElement('dialog');
  dlg.id = 'kbdHelpDlg';
  dlg.className = KT_HELP_CLASS;
  dlg.setAttribute('aria-label', '快捷键');

  const head = document.createElement('div');
  head.className = 'kh-head';
  const h = document.createElement('h2');
  h.textContent = '快捷键';
  const sub = document.createElement('span');
  sub.textContent = '再按 ? 或 Esc 关闭';
  head.append(h, sub);

  const cols = document.createElement('div');
  cols.className = 'kh-cols';
  KT_SHORTCUTS.forEach((g) => {
    const sec = document.createElement('div');
    const gt = document.createElement('h3');
    gt.textContent = g.group;
    sec.append(gt);
    g.keys.forEach(([label, k]) => {
      const row = document.createElement('div');
      row.className = 'kh-row';
      const l = document.createElement('span');
      l.textContent = label;
      const cap = document.createElement('kbd');
      cap.textContent = k;
      row.append(l, cap);
      sec.append(row);
    });
    cols.append(sec);
  });

  const foot = document.createElement('div');
  foot.className = 'kh-foot';
  const tip = document.createElement('span');
  tip.textContent = '影院模式下菜单栏依然可用';
  const close = document.createElement('button');
  close.type = 'button';
  close.textContent = '关闭';
  close.addEventListener('click', () => ktHelpClose());
  foot.append(tip, close);

  dlg.append(head, cols, foot);
  document.body.append(dlg);
  return dlg;
}

/* 非模态浮层（2026-12-15 用户要求：出现在右下角 + 再次点 ? 可关闭）。
 *
 * 为什么从 showModal() 改成 show()：模态 dialog 会把文档其余部分置为 inert，
 * 点击底栏那颗 ? 按钮的 click 根本到不了按钮上 —— 「再点一次关闭」在模态下
 * 做不到。改成非模态 + fixed 定位（CSS 固定右下角、无 backdrop），
 * 开着时整页仍然可点，? 按钮/键自然就是同一个 toggle。
 * 关闭路径：? 键 / ? 按钮 / Esc / 点弹窗外面 / 「关闭」按钮。 */
function ktHelpClose() {
  const dlg = $('kbdHelpDlg');
  if (!dlg) return;
  if (typeof dlg.close === 'function' && dlg.open) dlg.close();
  else dlg.removeAttribute('open');
  const btn = $('kbdHelpBtn');
  if (btn) btn.setAttribute('aria-expanded', 'false');
}

function ktHelpToggle() {
  const dlg = ktHelpBuildDialog();
  if (dlg.open) { ktHelpClose(); return; }
  if (typeof dlg.show === 'function') dlg.show();
  else dlg.setAttribute('open', '');   // 老 WebKit 兜底
  const btn = $('kbdHelpBtn');
  if (btn) btn.setAttribute('aria-expanded', 'true');
}

/* 旧名保留：其它脚本/自检若还在调 ktHelpOpen 不至于断，语义就是 toggle。 */
function ktHelpOpen() { ktHelpToggle(); }

/* ② 控件 tooltip：给已有按钮补 title 里的键名，并做一枚自绘提示（原生 title
 * 在 macOS 要等 ~1.5s，观感太慢）。键名映射与 KT_SHORTCUTS 一致，集中在这里。 */
const KT_TITLE_KEYS = {
  pause: '空格', retry: 'R', volico: 'M', fullscreen: 'F',
  hqBtn: '', pipBtn: kbd('⇧⌘P'), epgBtn: 'E', streamInfoBtn: ''
};
function ktHelpEnhanceTitles() {
  const patches = {
    pause: '暂停 / 继续', retry: '重试当前频道', volico: '静音',
    fullscreen: '全屏 / 退出全屏', hqBtn: '画质增强',
    pipBtn: '画中画', epgBtn: '节目单 / 回看', streamInfoBtn: '正在播放的流信息'
  };
  Object.keys(patches).forEach((id) => {
    const el = $(id);
    if (!el) return;
    const k = KT_TITLE_KEYS[id];
    el.setAttribute('title', patches[id] + (k ? '（' + k + '）' : ''));
    if (k) el.setAttribute('data-kt-key', k);   // 给自绘 tooltip 用
  });
}

/* 自绘 tooltip：一个跟随鼠标的浮动层，hover 带 data-kt-key 的按钮时出现。
 * 只用 CSS 类切换（不用 JS 定位，避免 mousemove 每帧写 style 触发重排）。 */
function ktHelpTooltip() {
  let tip = null;
  function ensure() {
    if (tip) return tip;
    tip = document.createElement('div');
    tip.className = 'kt-tip';
    tip.hidden = true;
    document.body.append(tip);
    return tip;
  }
  document.addEventListener('mouseover', (e) => {
    const t = e.target && e.target.closest && e.target.closest('[data-kt-key]');
    if (!t) return;
    const el = ensure();
    el.innerHTML = '';
    const cap = document.createElement('kbd');
    cap.textContent = t.getAttribute('data-kt-key');
    const label = document.createElement('span');
    label.textContent = (t.getAttribute('aria-label') || t.getAttribute('title') || '').replace(/（.*?）$/, '');
    el.append(cap, label);
    const r = t.getBoundingClientRect();
    el.style.left = Math.round(r.left + r.width / 2) + 'px';
    el.style.top = Math.round(r.top - 8) + 'px';
    el.hidden = false;
  });
  document.addEventListener('mouseout', (e) => {
    if (!tip) return;
    const t = e.target && e.target.closest && e.target.closest('[data-kt-key]');
    if (t && (!e.relatedTarget || !t.contains(e.relatedTarget))) tip.hidden = true;
  });
}

/* ③ 首启提示：首次进入影院布局时浮一张卡，4 条最常用键 + "看全部"入口。
 * 任何一次手动关闭都写 localStorage（'never' = 别再提示 / 'seen' = 知道了），
 * 此后永不再来。用 MutationObserver 盯 data-layout，而不是轮询。 */
function ktHelpFirstRun() {
  let shown = false;
  function maybe() {
    if (shown) return;
    const cinema = document.documentElement.getAttribute('data-layout') === 'cinema';
    if (!cinema) return;
    const seen = store.raw(STORE_KEYS.cinemaHelpSeen);
    if (seen) { shown = true; return; }

    const card = document.createElement('div');
    card.className = 'kt-first';
    card.innerHTML = [
      '<span class="kt-first-x" role="button" tabindex="0" aria-label="关闭">' + icon('close') + '</span>',
      '<b>影院模式已开启</b>',
      '<div class="kt-first-keys">',
      '  <span><kbd>空格</kbd> 暂停</span><span><kbd>↑↓</kbd> 换台</span>',
      '  <span><kbd>F</kbd> 全屏</span><span><kbd>?</kbd> 看全部</span>',
      '</div>',
      '<div class="kt-first-mini">',
      '  <button type="button" class="ok">知道了</button>',
      '  <button type="button" class="ghost">别再提示</button>',
      '</div>'
    ].join('');
    const screen = $('screen');
    if (!screen) return;
    screen.append(card);
    shown = true;

    const close = (mode) => {
      store.set(STORE_KEYS.cinemaHelpSeen, mode);
      card.remove();
    };
    card.querySelector('.kt-first-x').addEventListener('click', () => close('seen'));
    card.querySelector('.ok').addEventListener('click', () => close('seen'));
    card.querySelector('.ghost').addEventListener('click', () => close('never'));
    // 8 秒无操作自动消失（只记 seen —— 用户没说"别再提示"，下次还能看到）
    setTimeout(() => { if (card.isConnected) close('seen'); }, 8000);
  }
  const obs = new MutationObserver(maybe);
  obs.observe(document.documentElement, { attributes: true, attributeFilter: ['data-layout'] });
  maybe();   // 启动就已经在影院布局时立刻判断
}

/* ① 底栏 ? 按钮：加进 .controls（NowBar.vue 的静态区，不被重造）。
 * 注意绑定到 document 的 ? 键；? 在多数键盘是 Shift+/，normKey(e) 得到 '?'。 */
function ktHelpBind() {
  const bar = document.querySelector('.nowbar .controls') || $('nowbar');
  const btn = document.createElement('button');
  btn.id = 'kbdHelpBtn';
  btn.className = 'ctl kbd-help-btn';
  btn.type = 'button';
  btn.title = '快捷键（?）';
  btn.setAttribute('aria-label', '快捷键');
  btn.setAttribute('data-kt-key', '?');
  btn.setAttribute('aria-expanded', 'false');
  btn.innerHTML = '<span class="qm">?</span>';
  btn.addEventListener('click', (e) => { e.stopPropagation(); ktHelpToggle(); });
  if (bar) bar.append(btn);

  /* 捕获阶段处理 ? 与 Esc：
   *  - ? 在全页任意位置（含弹窗内）都是同一个开关：开着按一次关、关着按一次开；
   *  - Esc 只在弹窗开着时截走，避免冒泡到 50-bindings 的 Esc 把全屏/抽屉一起关了；
   *  - stopImmediatePropagation 是必须的：50-bindings 的 bindAll 也挂在 document 的冒泡阶段，
   *    只 preventDefault 拦不住它。只在真正处理了键时才拦。 */
  document.addEventListener('keydown', (e) => {
    if (e.metaKey || e.ctrlKey || e.altKey || e.isComposing) return;
    const tag = (e.target.tagName || '').toLowerCase();
    if (tag === 'input' || tag === 'textarea' || tag === 'select') return;
    const k = normKey(e);
    const dlg = $('kbdHelpDlg');
    if (k === '?') {
      e.preventDefault();
      e.stopImmediatePropagation();
      ktHelpToggle();
    } else if (k === 'Escape' && dlg && dlg.open) {
      e.preventDefault();
      e.stopImmediatePropagation();
      ktHelpClose();
    }
  }, true);

  /* 非模态浮层没有 backdrop，点外面自己关。排除 ? 按钮：它的 click 本身要 toggle，
   * 若 pointerdown 先把框关了，click 又会把它开回来 —— 变成关不掉。 */
  document.addEventListener('pointerdown', (e) => {
    const dlg = $('kbdHelpDlg');
    if (!dlg || !dlg.open) return;
    const t = e.target;
    if (dlg.contains(t)) return;
    if (t && t.closest && t.closest('#kbdHelpBtn')) return;
    ktHelpClose();
  }, true);
}

/* 启动：绑按钮/快捷键、补 title、装 tooltip、装首启提示。
 * 由 99-boot.js 调（与 bindAll 同处），保证 DOM 已挂载。 */
function bindCinemaHelp() {
  ktHelpBind();
  ktHelpEnhanceTitles();
  ktHelpTooltip();
  ktHelpFirstRun();
}
