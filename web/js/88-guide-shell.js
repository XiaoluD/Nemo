'use strict';
/* GUIDE-AI：节目指南工作区外壳（FR-1/2/3，2026-12-16）。
 *
 * 做法：复用 #epgGridScrim 外壳与 85 的 #egScroll/#egGrid（节点搬家不克隆，事件与滚动带过去）；
 * 首次进入工作区时惰性建 #guideRoot（Vue 不认识的兄弟节点，初始 DOM 形状不变，
 * drawers-shape 基线比对不受影响）。guideAI=false 时退回旧单抽屉（85 的 egLegacyOpen）。
 *
 * 结构：
 *   #epgGridScrim
 *     ├ .settings.epg-grid-panel（Vue 渲染的旧面板；工作区模式下 .guide-legacy-off 隐藏）
 *     └ #guideRoot.guide-root
 *         ├ header.guide-head（返回播放/标题/日期/分类下拉+计数/今天明天/缩放/现在/AI 栏开关/关闭）
 *         └ .guide-body
 *             ├ aside#guideAiCol.guide-ai（87 的 AI 常驻栏）
 *             └ section.guide-main
 *                 ├ .guide-gridwrap（#egScroll + #egDetail）
 *                 ├ .g-cap-note#gCapNote（超过 60 行时的提示）
 *                 └ #guideBookPanel.g-bookpanel（86 的预约节目表）
 *
 * 与其它文件的通信：只沿「88 → 85/86/87」单向调用；对方通过各自声明的钩子变量
 * （egOpenHook / egHooks / gbtLocateHook / gapSelectHook / gapFoldHook / aiOpenHook）
 * 在本文件顶层被赋值，对方文件不反向引用本文件（layers.test.js 文件级无环）。 */

let guideBuilt = false;
let guideRootEl = null;
let guideSel = null;   // 当前选中节目 {channel,start,stop,title,cat}（shell 唯一真源）
let guideNoAuto = false; // 用户手动点掉详情条后，重绘不再自动选首播（打开/重新选中时复位）

function guidePid(channel, start) { return normName(channel) + '-' + start; }

/* 分类下拉的可选项 = 当前频道清单里**真实存在**的分类，顺序与侧栏一致（categoryOrder）。
   2026-12-27 修（用户反馈「选分类后 0 个频道」）：原来直接遍历写死的 CATS 生成选项，
   而内置清单的分组叫「央视频」/「海外频道」，根本不在 CATS 里 —— 下拉里多出一个
   永远空着的「央视」，真实存在的两个分类反而选不到。截图里选中的正是「央视」→
   「「央视」· 0 个频道 / 该分类暂无节目单」。现在只列真实分类，空分类无从选起。 */
function guideCatList() {
  let cats = [];
  try { if (typeof categoryOrder === 'function') cats = categoryOrder().slice(); } catch (e) { cats = []; }
  if (!cats.length && typeof state === 'object' && state && Array.isArray(state.aggregated)) {
    for (const a of state.aggregated) if (a.cat && cats.indexOf(a.cat) < 0) cats.push(a.cat);
  }
  return cats.filter((c) => c && c !== FAV_CAT && c !== HIS_CAT && c !== '__flat');
}

function guideFillCats() {
  const sel = $('gCategory');
  if (!sel) return;
  const list = guideCatList();
  let html = '<option value="all">全部频道</option>';
  for (const c of list) html += '<option value="' + escapeHtml(c) + '">' + escapeHtml(c) + '</option>';
  sel.innerHTML = html;
  // 记住的分类已经不在清单里（源换过 / 旧值无效）→ 回到全部频道，别停在一个空列表上
  if (EG.guideCat && EG.guideCat !== 'all' && list.indexOf(EG.guideCat) < 0) EG.guideCat = 'all';
  sel.value = EG.guideCat || 'all';
}

function guideSyncCatSelect() {
  const sel = $('gCategory');
  if (sel) sel.value = EG.guideCat || 'all';
}

function guideDateText() {
  const d = new Date(Date.now() + EG.day * 86400000);
  const wd = ['周日', '周一', '周二', '周三', '周四', '周五', '周六'][d.getDay()];
  return (d.getMonth() + 1) + '月' + d.getDate() + '日 ' + wd;
}

function guideSyncHead() {
  const dl = $('gDayLabel');
  if (dl) dl.textContent = egDayText();
  const dt = $('gDateLabel');
  if (dt) dt.textContent = guideDateText();
  const zm = $('gZoom');
  if (zm) zm.textContent = EG.zoom === 0 ? '缩放：粗' : '缩放：细';
}

function guideBuild() {
  if (guideBuilt) return;
  const scrim = $('epgGridScrim');
  if (!scrim || !scrim.querySelector) return;
  const legacy = scrim.querySelector('.epg-grid-panel');
  if (!legacy) return;
  const root = document.createElement('div');
  root.id = 'guideRoot';
  root.className = 'guide-root';
  root.hidden = true;
  root.innerHTML =
    '<header class="guide-head">' +
      /* 返回播放（2026-12-16）：仿设置页 .settings-back 胶囊（白底 + 赭红描边），放在头部最左，
         点它回播放界面（= closeGuide，与 × / Esc 同路径）。工作区视图下节目指南占的是内容区，
         没有「关窗口」的概念，所以文案用「返回播放」而不是「关闭」。 */
      '<button class="btn guide-back" id="gBack" type="button" title="返回播放" aria-label="返回播放">' +
        '<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M15 18l-6-6 6-6"/></svg>' +
        '返回播放</button>' +
      '<span class="guide-ttl">节目指南</span>' +
      '<span class="guide-date" id="gDateLabel"></span>' +
      '<span class="guide-catwrap">' +
        '<select id="gCategory" class="src-input guide-cat" aria-label="频道分类"></select>' +
        '<span class="guide-count" id="gCatCount"></span>' +
      '</span>' +
      '<div class="guide-tools">' +
        '<button class="ec-btn day-nav" id="gDayPrev" type="button" title="前一天">‹</button>' +
        '<span class="epg-day-label" id="gDayLabel">今天</span>' +
        '<button class="ec-btn day-nav" id="gDayNext" type="button" title="后一天">›</button>' +
        '<button class="ec-btn" id="gZoom" type="button" title="缩放：切粗/细时间粒度">缩放：粗</button>' +
        '<button class="ec-btn" id="gNow" type="button" title="跳到现在时刻">现在</button>' +
        '<button class="ec-btn guide-ai-toggle on" id="gAiToggle" type="button" aria-pressed="true" title="展开/折叠 AI 管家栏">AI 栏</button>' +
        '<button class="iconbtn" id="gClose" type="button" title="关闭节目指南" aria-label="关闭">' + icon('close', 14) + '</button>' +
      '</div>' +
    '</header>' +
    '<div class="guide-body">' +
      '<button class="guide-ai-reopen" id="gAiReopen" type="button" title="展开 AI 管家栏" aria-label="展开 AI 管家栏">' +
        '<span class="g-air-ico">' + icon('ai', 15) + '</span><span class="g-air-txt">AI 管家</span>' +
      '</button>' +
      '<aside class="guide-ai" id="guideAiCol" aria-label="AI 节目管家"></aside>' +
      '<div class="guide-resizer" id="guideResizer" role="separator" aria-orientation="vertical" aria-label="拖拽调整 AI 管家栏宽度" title="拖拽调整宽度 · 双击折叠 AI 栏" tabindex="0"></div>' +
      '<section class="guide-main">' +
        '<div class="guide-gridwrap"></div>' +
        '<div class="g-cap-note" id="gCapNote" hidden></div>' +
        '<div class="g-bookpanel" id="guideBookPanel"></div>' +
      '</section>' +
    '</div>';
  scrim.appendChild(root);
  guideRootEl = root;
  guideFillCats();
  gapMount(root.querySelector('#guideAiCol'));
  gbtMount(root.querySelector('#guideBookPanel'));

  const on = (id, fn) => { const el = root.querySelector('#' + id); if (el) el.addEventListener('click', fn); };
  on('gBack', () => closeGuide());
  on('gDayPrev', () => egDayShift(-1));
  on('gDayNext', () => egDayShift(1));
  on('gZoom', () => egZoomToggle());
  on('gNow', () => egScrollToNow());
  on('gClose', () => closeGuide());
  on('gAiToggle', () => {
    const off = guideRootEl.classList.contains('ai-col-off');
    guideApplyAiCol(off, true);
  });
  on('gAiReopen', () => guideApplyAiCol(true, true));
  guideBindResizer(root.querySelector('#guideResizer'));
  const cat = root.querySelector('#gCategory');
  if (cat) {
    cat.addEventListener('change', () => {
      EG.guideCat = cat.value || 'all';
      guideRenderKeepScroll();
    });
  }
  // 空态「查看全部频道」：网格 innerHTML 是 85 重写的，这里在 #egGrid 上做委托
  const grid = $('egGrid');
  if (grid) {
    grid.addEventListener('click', (e) => {
      if (!e.target || !e.target.closest) return;
      if (e.target.closest('#gEmptyAll')) {
        EG.guideCat = 'all';
        guideSyncCatSelect();
        guideRenderKeepScroll();
      }
    });
  }
  guideBuilt = true;
}

/* 工作区 ↔ 旧面板的节点归属切换：#egScroll/#egDetail 在两个容器间搬家（不克隆） */
function guideRelocate(toGuide) {
  if (!guideBuilt) return;
  const scrim = $('epgGridScrim');
  const legacy = scrim ? scrim.querySelector('.epg-grid-panel') : null;
  const wrap = guideRootEl.querySelector('.guide-gridwrap');
  const scroll = $('egScroll');
  const detail = $('egDetail');
  if (toGuide) {
    if (legacy) legacy.classList.add('guide-legacy-off');
    guideRootEl.hidden = false;
    if (wrap && scroll && scroll.parentNode !== wrap) {
      wrap.appendChild(scroll);
      if (detail) wrap.appendChild(detail);
    }
  } else {
    guideRootEl.hidden = true;
    if (legacy) legacy.classList.remove('guide-legacy-off');
    if (legacy && scroll && scroll.parentNode !== legacy) {
      legacy.appendChild(scroll);
      if (detail) legacy.appendChild(detail);
    }
    EG.guideMode = false;
    EG.guideCat = null;
  }
}

/* AI 常驻栏展开/折叠：显式操作写回 settings.guideAiCol（FR-1.3，不新建存储键） */
function guideApplyAiCol(on, persist) {
  if (!guideRootEl) return;
  guideRootEl.classList.toggle('ai-col-off', !on);
  const btn = $('gAiToggle');
  if (btn) {
    btn.classList.toggle('on', !!on);
    btn.setAttribute('aria-pressed', on ? 'true' : 'false');
  }
  const reopen = $('gAiReopen');
  if (reopen) reopen.setAttribute('aria-expanded', on ? 'true' : 'false');
  if (persist && settings.guideAiCol !== !!on) saveSettings({ guideAiCol: !!on });
  if (on && typeof gapRefresh === 'function') gapRefresh();
}

/* ---------- AI 常驻栏宽度（2026-12-16：可拖拽 + 双击折叠） ----------
 * 宽度写在 #guideRoot 的 CSS 变量 --guide-ai-w 上（inline），覆盖各断点的默认宽度；
 * 显式拖拽后持久化到 settings.guideAiW（0=未拖拽，走 CSS 响应式默认）。 */
const GUIDE_AI_W_MIN = 240;
const GUIDE_AI_W_MAX = 680;

function guideAiWMax() {
  const w = guideRootEl ? guideRootEl.getBoundingClientRect().width : 0;
  return Math.max(GUIDE_AI_W_MIN, Math.min(GUIDE_AI_W_MAX, Math.round(w * 0.6)));
}

function guideApplyAiWidth(w, persist) {
  if (!guideRootEl) return 0;
  const val = Math.max(GUIDE_AI_W_MIN, Math.min(guideAiWMax(), Math.round(w)));
  guideRootEl.style.setProperty('--guide-ai-w', val + 'px');
  if (persist && settings.guideAiW !== val) saveSettings({ guideAiW: val });
  return val;
}

function guideRestoreAiWidth() {
  if (!guideRootEl) return;
  const saved = Math.round(Number(settings.guideAiW) || 0);
  if (saved >= GUIDE_AI_W_MIN) guideApplyAiWidth(saved, false);
  else guideRootEl.style.removeProperty('--guide-ai-w');
}

/* 拖拽把手：pointer 拖动改宽度（实时，松手才写 settings）；←/→ 微调；双击折叠。
   移动/松开挂在 window 上，指针移出把手或拖拽中窗口失焦也能正常收尾。 */
function guideBindResizer(el) {
  if (!el || !el.addEventListener) return;
  let drag = null;
  const onMove = (e) => {
    if (!drag) return;
    drag.last = guideApplyAiWidth(drag.w + (e.clientX - drag.x), false);
  };
  const onEnd = () => {
    if (!drag) return;
    const finalW = drag.last || 0;
    drag = null;
    window.removeEventListener('pointermove', onMove);
    window.removeEventListener('pointerup', onEnd);
    window.removeEventListener('pointercancel', onEnd);
    window.removeEventListener('blur', onEnd);
    if (document.body && document.body.classList) document.body.classList.remove('guide-resizing');
    if (finalW > 0) guideApplyAiWidth(finalW, true);
  };
  el.addEventListener('pointerdown', (e) => {
    if (e.button != null && e.button !== 0) return;
    const aside = $('guideAiCol');
    if (!aside) return;
    drag = { x: e.clientX, w: aside.getBoundingClientRect().width, last: 0 };
    e.preventDefault();
    if (document.body && document.body.classList) document.body.classList.add('guide-resizing');
    window.addEventListener('pointermove', onMove);
    window.addEventListener('pointerup', onEnd);
    window.addEventListener('pointercancel', onEnd);
    window.addEventListener('blur', onEnd);
  });
  el.addEventListener('dblclick', () => guideApplyAiCol(false, true));
  el.addEventListener('keydown', (e) => {
    const aside = $('guideAiCol');
    if (!aside) return;
    if (e.key === 'ArrowLeft') { e.preventDefault(); guideApplyAiWidth(aside.getBoundingClientRect().width - 16, true); }
    else if (e.key === 'ArrowRight') { e.preventDefault(); guideApplyAiWidth(aside.getBoundingClientRect().width + 16, true); }
  });
}

function guideRenderKeepScroll() {
  const sc = $('egScroll');
  const sx = sc ? sc.scrollLeft : 0;
  const sy = sc ? sc.scrollTop : 0;
  renderEpgGrid();
  if (sc) {
    sc.scrollLeft = sx;
    sc.scrollTop = sy;
  }
}

/* 统一入口（FR-1.1/1.2）。opts: { ai?: bool, focus?: bool } */
function openGuide(opts) {
  opts = opts || {};
  if (!settings.guideAI) {
    if (guideBuilt) guideRelocate(false);
    egLegacyOpen();
    return;
  }
  guideBuild();
  if (!guideBuilt) { egLegacyOpen(); return; }
  // 已打开（A-04）：不重开、不重绘（保住滚动与选中），只处理 AI 栏展开与聚焦
  if (EG.open && guideRootEl && !guideRootEl.hidden && !$('epgGridScrim').hidden) {
    if (opts.ai != null) guideApplyAiCol(!!opts.ai, opts.ai !== settings.guideAiCol);
    guideRestoreAiWidth();
    if (opts.focus) guideFocusInput();
    return;
  }
  guideRelocate(true);
  guideNoAuto = false;
  EG.guideMode = true;
  if (!EG.guideCat) EG.guideCat = 'all';
  EG.open = true;
  egCloseSettingsView();          // 视图互斥：设置视图开着先收起（GUIDE-VIEW）
  $('epgGridScrim').hidden = false;
  egApplyView(true);
  if (!(EG.day >= -7 && EG.day <= 6)) EG.day = 0;
  // AI 栏：显式 opts.ai 优先并持久化；否则按上次保存的展开态
  if (opts.ai != null) guideApplyAiCol(!!opts.ai, opts.ai !== settings.guideAiCol);
  else   guideApplyAiCol(settings.guideAiCol !== false, false);
  guideRestoreAiWidth();
  guideFillCats();      // 每次打开按当前清单重建分类选项（换源 / 聚合晚到都能跟上）
  guideSyncCatSelect();
  guideSyncHead();
  renderEpgGrid();
  if (typeof gapRefresh === 'function') gapRefresh();
  if (opts.focus) guideFocusInput();
}

function guideFocusInput() {
  if (typeof gapFocusInput === 'function') gapFocusInput();
}

function closeGuide() {
  if (typeof closeEpgGrid === 'function') closeEpgGrid();
  else closeDrawer('epgGridScrim');
}

/* 节目指南按钮的切换语义：未开→打开工作区；已开→收起回主界面（不重绘、不新建）。 */
function toggleGuide() {
  const sc = $('epgGridScrim');
  if (EG.open && sc && !sc.hidden) { closeGuide(); return; }
  openGuide({});
}

/* ---------- 选中 ---------- */

function guideSetSel(p) {
  if (!p) {
    guideSel = null;
    egSetSelected(null);
    gapSetSelected(null);
    gbtSetSel(null, 0);
    if (typeof egShowDetailBySel === 'function') egShowDetailBySel(null);
    return;
  }
  guideNoAuto = false;
  guideSel = {
    channel: p.channel || '', start: p.start || 0, stop: p.stop || 0,
    title: p.title || '', cat: p.cat || '',
  };
  const cat = EG.guideCat || 'all';
  const inCat = cat === 'all' || guideSel.cat === cat;
  egSetSelected(inCat ? guidePid(guideSel.channel, guideSel.start) : null);
  gapSetSelected(inCat ? guideSel : Object.assign({}, guideSel, { inCat: false }));
  gbtSetSel(guideSel.channel, guideSel.start);
  // 详情条（泳道图左下角，2026-12-17 恢复）：选中即刷新；分类过滤后不在表里 → 收起
  if (typeof egShowDetailBySel === 'function') {
    egShowDetailBySel(inCat ? guideSel.channel : null, inCat ? guideSel.start : 0);
  }
}

/* 网格块被点击（85 通过 egHooks.onSelect 通知） */
function guideOnGridSelect(info) {
  const row = info && EG.rows[info.rowIdx];
  if (!row) return;
  // 再次点击同一档节目（2026-12-17）：收起左下详情条与选中态（等价取消选中）
  if (guideSel && guidePid(guideSel.channel, guideSel.start) === guidePid(row.a.name, info.start)) {
    guideSetSel(null);
    guideNoAuto = true;
    return;
  }
  guideSetSel({
    channel: row.a.name, start: info.start, stop: info.stop,
    title: info.title, cat: row.a.cat,
  });
}

/* 行渲染完成（85 通过 egHooks.onRows 通知）：计数、上限提示、选中恢复/首播自动选中 */
function guideAfterRows() {
  if (!guideRootEl || guideRootEl.hidden) return;
  const counts = (typeof egGuideCounts === 'function') ? egGuideCounts() : { channels: 0, total: 0, shown: 0 };
  const cat = EG.guideCat || 'all';
  const cnt = $('gCatCount');
  /* 2026-12-29 口径：「共 N 个频道」= 该分类聚合后的频道数（与侧栏分类下拉一致）；有节目单的另报一个数。
     没有 EPG（或该分类暂无节目单）时只报频道数，不报「· 0 个有节目单」。 */
  if (cnt) {
    let s = (cat === 'all' ? '共 ' : '「' + cat + '」· ') + counts.channels + ' 个频道';
    if (counts.total > 0) s += ' · ' + counts.total + ' 个有节目单';
    cnt.textContent = s;
  }
  const cap = $('gCapNote');
  if (cap) {
    const over = counts.total > counts.shown;
    cap.hidden = !over;
    cap.textContent = over ? ('仅显示前 ' + counts.shown + ' 个有节目单的频道（共 ' + counts.total + ' 个）') : '';
  }
  guideSyncHead();
  if (guideSel) {
    const inCat = cat === 'all' || guideSel.cat === cat;
    egSetSelected(inCat ? guidePid(guideSel.channel, guideSel.start) : null);
    gapSetSelected(inCat ? guideSel : Object.assign({}, guideSel, { inCat: false }));
    if (typeof egShowDetailBySel === 'function') {
      egShowDetailBySel(inCat ? guideSel.channel : null, inCat ? guideSel.start : 0);
    }
    return;
  }
  // 首次/无选中：自动选第一个「正在播」的节目（与旧版打开即选首播一致）；
  // 用户手动关掉详情条后（guideNoAuto）不再自动弹回
  const grid = $('egGrid');
  const firstNow = !guideNoAuto && grid && grid.querySelector ? grid.querySelector('.eg-block.now') : null;
  if (firstNow) {
    const row = EG.rows[+firstNow.dataset.row];
    if (row) {
      guideSetSel({
        channel: row.a.name, start: +firstNow.dataset.s, stop: +firstNow.dataset.e,
        title: firstNow.dataset.t || '', cat: row.a.cat,
      });
      return;
    }
  }
  gapSetSelected(null);
}

/* 在网格里找出某频道某开播时刻的那一行/那一档（找不到返回 null） */
function guideFindInRows(channel, start) {
  const key = normName(channel);
  for (let i = 0; i < EG.rows.length; i++) {
    if (normName(EG.rows[i].a.name) !== key) continue;
    const p = EG.rows[i].list.find((x) => Math.abs(x.start - start) < 60000);
    if (p) return { rowIdx: i, row: EG.rows[i], prog: p };
  }
  return null;
}

/* 定位并选中一档节目：分类不匹配先切回全部；日期不对切天；再滚动 + pulse（B-07 / E-05） */
function guideReveal(channel, start, stop, title, flash) {
  let hit = guideFindInRows(channel, start);
  if (!hit && (EG.guideCat || 'all') !== 'all') {
    EG.guideCat = 'all';
    guideSyncCatSelect();
    renderEpgGrid();
    hit = guideFindInRows(channel, start);
  }
  if (!hit) {
    const now = Date.now();
    const d0 = new Date(now);
    const t0 = new Date(d0.getFullYear(), d0.getMonth(), d0.getDate()).getTime();
    const ds = new Date(start);
    const shift = Math.round((new Date(ds.getFullYear(), ds.getMonth(), ds.getDate()).getTime() - t0) / 86400000);
    if (shift >= -7 && shift <= 6 && shift !== EG.day) {
      EG.day = shift;
      renderEpgGrid();
      hit = guideFindInRows(channel, start);
    }
  }
  if (!hit) {
    guideSetSel({ channel, start, stop, title, cat: '' });
    toast('节目指南里暂时找不到这档节目：' + (title || channel));
    return false;
  }
  const row = hit.row;
  guideSetSel({ channel: row.a.name, start: hit.prog.start, stop: hit.prog.stop, title: hit.prog.title || title, cat: row.a.cat });
  const scroll = $('egScroll');
  const px = egPxPerMin();
  if (scroll) {
    scroll.scrollLeft = Math.max(0, (hit.prog.start - EG.winStart) / 60000 * px - scroll.clientWidth / 3);
    const rowEl = $('egGrid') && $('egGrid').querySelector ? $('egGrid').querySelector('.eg-row[data-idx="' + hit.rowIdx + '"]') : null;
    if (rowEl) {
      const top = rowEl.offsetTop || 0;
      const rowH = rowEl.offsetHeight || 40;
      if (top < scroll.scrollTop || top + rowH > scroll.scrollTop + scroll.clientHeight) {
        scroll.scrollTop = Math.max(0, top - rowH);
      }
    }
  }
  const blk = $('egGrid') && $('egGrid').querySelector
    ? $('egGrid').querySelector('.eg-block[data-row="' + hit.rowIdx + '"][data-s="' + hit.prog.start + '"]') : null;
  if (blk && blk.classList && (flash !== false)) {
    blk.classList.add('g-pulse');
    setTimeout(() => { try { blk.classList.remove('g-pulse'); } catch (e) {} }, 900);
  }
  return true;
}

/* 预约节目表点行（86 通过 gbtLocateHook 调用） */
function guideLocateBooking(b) {
  if (!b) return;
  const now = Date.now();
  const rec = b.days && b.days !== 'once';
  const start = rec ? bookTargetTs(b, now) : (b.startTs || 0);
  const dur = (b.stopTs && b.startTs && b.stopTs > b.startTs) ? (b.stopTs - b.startTs) : 30 * 60000;
  const ok = guideReveal(b.channel, start, start + dur, b.title || b.channel, true);
  if (ok) toast('已定位：' + (b.title || b.channel));
}

/* AI 栏选中节目联动（87 通过 gapSelectHook 调用）：指令卡创建预约后定位该节目 */
function guideOnAiSelect(p) {
  if (!p) { guideSetSel(null); return; }
  if (!EG.open) return;
  guideReveal(p.channel, p.start, p.stop, p.title, p.flash !== false);
}

/* 注：AI 栏头部原「⚙ AI 设置」按钮已换成折叠按钮（用户 2026-12-16 要求）；
   AI 接口地址/Key/模型仍在 设置 → 连接 页（顶栏齿轮进入）。 */

/* ---------- 与其它文件的钩子接线（顶层赋值，对方只声明变量不认识本文件） ---------- */
egOpenHook = openGuide;
aiOpenHook = function () { openGuide({ ai: true, focus: true }); };
egHooks.onSelect = guideOnGridSelect;
egHooks.onRows = guideAfterRows;
gbtLocateHook = guideLocateBooking;
gapSelectHook = guideOnAiSelect;
gapFoldHook = function () { guideApplyAiCol(false, true); };
