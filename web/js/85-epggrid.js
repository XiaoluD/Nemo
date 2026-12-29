'use strict';
/* ===== 节目报：多频道时间轴（三件套3）=====
   横轴时间 × 纵轴频道，now 线贯穿。规范学 IPTVnator multi-EPG：
   - 只渲染「当前分类 ∩ 有 EPG 数据」的频道（XMLTV 覆盖 ~112 台，避免满屏空行；上限 60 行防 DOM 爆炸）
   - 窗口化：只画时间窗 [winStart, winEnd] 内的节目块（窗口外直接不建 DOM，天然窗口化）
   - now 线 30s 刷新；点节目块 → 底部详情条（预约 / 录制 / 回看跳转）

   2026-12-16 GUIDE-AI：本文件仍是网格渲染的唯一实现。
   - 旧入口 openEpgGrid() 保持原行为（单抽屉，供 guideAI=false 回退与既有冒烟使用）；
     工作区入口走 88-guide-shell 的 openGuide()，它在同一套 #egScroll/#egGrid 上换外壳。
   - 工作区模式靠 EG.guideMode / EG.guideCat 切到「独立分类（默认全部频道）」，与侧栏
     state.activeCat 解耦；选中态与「预约中」角标由工作区通过 EG.selectedPid 与 loadBook() 派生。
   - 与 88 的跨文件通信一律走本文件声明的钩子变量（egOpenHook / egHooks），
     避免 85 ↔ 88 互相引用成环（layers.test.js 守文件级无环）。 */

const EG = {
  open: false,
  day: 0,        // 0=今天；-7..-1=过去 7 天（回看），1..6（XMLTV 预载窗口）
  zoom: 0,       // 0=粗粒度 3px/min（约8h视野），1=细粒度 6px/min（约4h视野）
  rows: [],      // [{a, pick, list}]
  pxPerMin: 2,
  winStart: 0,
  winEnd: 0,
  seq: 0,
  guideMode: false,    // true = 工作区模式（分类、选中、样式按 GUIDE-AI 口径）
  guideCat: null,      // 工作区独立分类：'all'（全部频道）或 CATS 之一；旧模式保持 null
  selectedPid: null,   // 选中节目 pid（normName(channel)+'-'+startMs）；由 egSetSelected 写
};

const EG_PX = [3, 6];          // 两档：px / 分钟（粗≈8h视野，细≈4h视野）
const EG_MAX_ROWS = 60;

/* 工作区钩子（由 88-guide-shell 在顶层赋值，本文件只调用、不认识 88） */
let egOpenHook = null;                 // 工作区入口（openGuide）
const egHooks = { onSelect: null, onRows: null };

function egPxPerMin() { return EG_PX[EG.zoom]; }

function egDayRange() {
  const d = new Date(Date.now() + EG.day * 86400000);
  const s = new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();
  return { dayStart: s, dayEnd: s + 86400000 };
}

function egDayText() {
  return EG.day === 0 ? '今天' : EG.day === 1 ? '明天'
    : EG.day === -1 ? '昨天' : epgDayLabel(EG.day);
}

/* 视图态（GUIDE-VIEW，2026-12-16）：与设置视图（SET-VIEW 的 body.settings-view）同构 ——
   节目指南是主界面里的一个视图而不是盖在上面的窗口：CSS 把 #epgGridScrim 从全屏遮罩改成
   停靠在顶栏下、频道栏右侧的内容区（见 theme.css 的 GUIDE-VIEW 段）。body.guide-view 唯一开关；
   关闭复位在 00-core 的 closeDrawer('epgGridScrim')（Esc / hideAllDrawers 不经过这里）。 */
function egApplyView(on) {
  if (!document.body || !document.body.classList) return;
  document.body.classList.toggle('guide-view', !!on);
  const gb = document.querySelector('#rail [data-guide]');
  if (gb) gb.setAttribute('aria-pressed', on ? 'true' : 'false');
  if (typeof syncRailbar === 'function') { try { syncRailbar(); } catch (e) {} }
}

/* 视图互斥：设置视图开着时打开节目指南 → 先收起设置（closeDrawer 会摘 settings-view） */
function egCloseSettingsView() {
  const sc = $('settingsScrim');
  if (sc && !sc.hidden) closeDrawer('settingsScrim');
  // 视图互斥（TASK-VIEW / WATCH-VIEW，2026-12-17）：内容区同一时刻只停靠一个视图
  ['notifyScrim', 'watchScrim'].forEach(function (id) {
    const o = $(id);
    if (o && !o.hidden) closeDrawer(id);
  });
}

/* 旧版单抽屉入口（保持原语义；guideAI=false 回退与既有冒烟走这里） */
function egLegacyOpen() {
  egCloseSettingsView();
  EG.guideMode = false;
  EG.guideCat = null;
  EG.open = true;
  $('epgGridScrim').hidden = false;
  egApplyView(true);
  $('egCatName').textContent = state.activeCat || '全部频道';
  $('egDayLabel').textContent = egDayText();
  renderEpgGrid();
}

/* 打开节目指南（历史名字，保留为对外符号；Vue 侧与旧代码仍按这个名字调用）。
   两件事分开：openEpgGrid 自身保持旧版单抽屉行为；cmds 'epggrid'（菜单/快捷键）走
   下面的 egEntry 分发到工作区（再点一次收起）。Vue 侧入口在 Sidebar.vue 里调 toggleGuide，
   回落时调 openGuide / openEpgGrid。 */
function openEpgGrid() {
  egLegacyOpen();
}

/* 菜单/快捷键入口分发：已开→收起（切换语义）；未开→工作区（默认）或旧抽屉（回退开关） */
function egEntry() {
  const sc = $('epgGridScrim');
  if (EG.open && sc && !sc.hidden) { closeEpgGrid(); return; }
  if (settings.guideAI && typeof egOpenHook === 'function') { egOpenHook({}); return; }
  openEpgGrid();
}

function closeEpgGrid() {
  closeDrawer('epgGridScrim');
  EG.open = false;
  clearInterval(window.__egTimer);
  EG.seq++;
}

/* 分类下的频道总数与有节目单的频道数（工作区计数用；「有节目单」与 egCollectRows 同一套「有 EPG 才算」口径）。
 * channels = 该分类聚合后的频道数（与侧栏分类下拉一致），total = 其中有节目单的个数 ——
 * 2026-12-29 口径：头部同时显示两个数，避免「共 79 个频道」和侧栏 97 对不上。 */
function egGuideCounts() {
  const cat = EG.guideCat || 'all';
  let total = 0;
  let channels = 0;
  for (const a of state.aggregated) {
    if (cat !== 'all' && a.cat !== cat) continue;
    channels += 1;
    if (!state.epg) continue;
    const pick = pickDefaultItem(a);
    if (epgListFor(pick.ch).length) total += 1;
  }
  return { channels, total, shown: Math.min(total, EG_MAX_ROWS) };
}

/* 收集频道行：工作区按 EG.guideCat（'all' 或 CATS 之一）筛，与侧栏 activeCat/收藏过滤无关；
   旧模式照旧（收藏/历史/全部）。上限 EG_MAX_ROWS 行。 */
function egCollectRows() {
  if (!state.epg) return [];
  let rows;
  if (EG.guideMode) {
    const gcat = EG.guideCat || 'all';
    rows = state.aggregated.filter((a) => gcat === 'all' || a.cat === gcat);
  } else {
    const cat = state.activeCat;
    const favOnly = !!settings.favOnly;
    rows = state.aggregated.filter((a) => {
      if (cat === FAV_CAT ? !isFav(a.cat, a.name) : (cat && a.cat !== cat)) return false;
      if (favOnly && cat !== FAV_CAT && !isFav(a.cat, a.name)) return false;
      return true;
    });
    if (cat === HIS_CAT) rows = historyRows().filter((a) => !favOnly || isFav(a.cat, a.name));
  }
  const out = [];
  for (const a of rows) {
    const pick = pickDefaultItem(a);
    const list = epgListFor(pick.ch);
    if (list.length) out.push({ a, pick, list });
    if (out.length >= EG_MAX_ROWS) break;
  }
  return out;
}

/* 预约节目集合键：normName(频道)+'|'+取整到分钟的开播毫秒。
   booked 不新建集合，实时由 loadBook() 派生（04 数据契约 §4.2）。 */
function egBookKey(channel, start) {
  return normName(channel) + '|' + Math.round((start || 0) / 60000);
}
function egBookedSet() {
  const set = new Set();
  let list = [];
  try { list = loadBook(); } catch (e) { list = []; }
  for (const b of list) {
    if (!b || !b.channel) continue;
    set.add(egBookKey(b.channel, b.startTs || 0));
  }
  return set;
}

function egBlockPid(a, p) { return normName(a.name) + '-' + p.start; }

/* 选中态：只写 EG.selectedPid 再刷 class（不重建 DOM，保留滚动位置） */
function egSetSelected(pid) {
  EG.selectedPid = pid || null;
  egPaintSelected();
}
function egPaintSelected() {
  const grid = $('egGrid');
  if (!grid || !grid.querySelectorAll) return;
  grid.querySelectorAll('.eg-block').forEach((blk) => {
    const row = EG.rows[+blk.dataset.row];
    const pid = row ? egBlockPid(row.a, { start: +blk.dataset.s }) : '';
    blk.classList.toggle('selected', !!EG.selectedPid && pid === EG.selectedPid);
  });
}

/* 预约角标刷新：book:changed 后只改 class 与角标节点，不整格重画（不丢滚动/选中） */
function egApplyBooked() {
  const grid = $('egGrid');
  if (!grid || !grid.querySelectorAll) return;
  const set = egBookedSet();
  grid.querySelectorAll('.eg-block').forEach((blk) => {
    const row = EG.rows[+blk.dataset.row];
    if (!row) return;
    const on = set.has(egBookKey(row.a.name, +blk.dataset.s));
    blk.classList.toggle('booked', on);
    const has = !!blk.querySelector('.eg-bk');
    if (on && !has) blk.insertAdjacentHTML('beforeend', '<span class="eg-bk">约</span>');
    else if (!on && has) { const b = blk.querySelector('.eg-bk'); if (b && b.remove) b.remove(); }
  });
}

function renderEpgGrid() {
  const grid = $('egGrid');
  if (!state.epg) {
    grid.innerHTML = '<div class="eg-empty">节目单数据加载中…（几秒后自动重试）</div>';
    setTimeout(() => { if (EG.open && state.epg) renderEpgGrid(); }, 3000);
    return;
  }
  EG.rows = egCollectRows();
  if (grid.classList) grid.classList.toggle('eg-guide', !!EG.guideMode);
  const { dayStart, dayEnd } = egDayRange();
  const now = Date.now();
  // 时间窗：今天=now-10min 起（聚焦未来，过去块不再挤在窗口左缘）；其他天=全天
  const px = egPxPerMin();
  EG.winStart = EG.day === 0 ? Math.max(dayStart, now - 10 * 60000) : dayStart;
  EG.winEnd = Math.min(dayEnd, EG.winStart + (24 * 60) / px * 60000);
  if (EG.winEnd <= EG.winStart) EG.winEnd = EG.winStart + 60000;
  const winMin = (EG.winEnd - EG.winStart) / 60000;
  const width = winMin * px;

  // 时间刻度：每 30 分钟一条（粗粒度每 60 分钟）
  const stepMin = EG.zoom === 0 ? 60 : 30;
  let ticks = '';
  for (let m = 0; m <= winMin; m += stepMin) {
    const ts = EG.winStart + m * 60000;
    ticks += '<div class="eg-tick" style="left:' + (m * px) + 'px"><span>' + hm(ts) + '</span></div>';
  }

  // 频道行（带台标：随包台标优先，失败回退源 logo，再失败隐藏留序号）
  // 按主题取地址：暗色用原图、浅色用墨色版 —— 与侧栏/网格同一份映射
  // （ink.js 挂在 window 的 ktLogoSrc；06-sources.js 已把 a.logo 本地化）。
  // 网格只在打开/重绘时求值：开着网格切主题不会即时换，重新打开即正确。
  const egLogo = (u) => (typeof ktLogoSrc === 'function' && u ? ktLogoSrc(u) : u);
  const bookedSet = EG.guideMode ? egBookedSet() : null;
  let rowsHtml = '';
  EG.rows.forEach(({ a, pick, list }, idx) => {
    // 这一行（频道）能不能回看：央视频 17 套直接可回看；其余看清单声明 + 已探测缓存。
    // 节目块左上角挂「回看」角标，已播节目一眼能看出点得动（2026-12-27 用户要求）。
    const rowCanReplay = typeof catchupReplayable === 'function' && catchupReplayable(pick.ch);
    let blocks = '';
    for (const p of list) {
      if (p.stop <= EG.winStart || p.start >= EG.winEnd) continue;   // 窗口外不建 DOM（窗口化）
      const left = Math.max(0, (p.start - EG.winStart) / 60000 * px);
      const right = Math.min(width, (p.stop - EG.winStart) / 60000 * px);
      const w = right - left;
      if (w < 3) continue;
      const cls = p.stop <= now ? 'past' : (p.start <= now ? 'now' : 'next');
      // 宽块（>120px）才放直播标 / 快捷图标并预留占位：这些占位是常驻 padding（ops 36 + live 46），
      // 窄块挂上会把节目标题挤成 0 宽（实测第一排 now 块 108px → 标题完全不可见），宁可不要标也要露出名字
      const wide = w > 120;
      const live = cls === 'now' && wide ? '<span class="eg-live">直播</span>' : '';
      // 已播 + 可回看：块右上角挂「回看」标（宽块才挂，窄块放不下会和标题挤）
      const reOk = cls === 'past' && rowCanReplay && w >= 56;
      const re = reOk ? '<span class="eg-re">回看</span>' : '';
      // 快捷图标常显：预约 / 录制（块 >120px 即放，图标区 36px 常态预留，点击直接执行）
      const booked = egIsBooked(pick.ch.name, p.start);
      const ops = cls !== 'past' && wide ? '<span class="eg-ops">' +
        '<button class="eg-ic' + (booked ? ' on' : '') + '" data-act="book" title="' + (booked ? '已预约' : '预约：到点自动切台播放') + '">' + IC_CAL + '</button>' +
        (recSupport() ? '<button class="eg-ic" data-act="rec" title="录制这一档节目">' + IC_REC + '</button>' : '') +
        '</span>' : '';
      let gExtra = '';
      if (EG.guideMode) {
        const pid = egBlockPid(a, p);
        if (bookedSet.has(egBookKey(a.name, p.start))) gExtra += ' booked';
        if (EG.selectedPid && pid === EG.selectedPid) gExtra += ' selected';
        gExtra += '" data-cat="' + escapeHtml(a.cat || '其他');
      }
      const bk = EG.guideMode && bookedSet.has(egBookKey(a.name, p.start)) ? '<span class="eg-bk">约</span>' : '';
      // 12 号方案「时间前置」（2026-12-17 选型）：块内最左起播时间 + 标题。
      // 时间前缀要占位（11px 等宽数字 ≈ 27px + gap 4），只在内容区还剩 ≥86px（放下时间后标题还有 ~55px）时才放；
      // 否则窄块（如第一排正在播 102px）只留标题，不让刚修好的「看不到节目名」回流。
      const bw = Math.max(3, w - 3);
      const tmRoom = bw - 2 - (ops ? 36 : 8) - (live ? 46 : 8) - (re ? 34 : 0);
      const tm = tmRoom >= 86 ? '<span class="eg-tm">' + hm(p.start) + '</span>' : '';
      // 04 进度底线（2026-12-17 合入）：正在播块底 2px 进度条按已播比例实心（--eg-prog；30s 定时器推进）
      const prog = cls === 'now'
        ? Math.max(0, Math.min(100, (now - p.start) / Math.max(1, p.stop - p.start) * 100)).toFixed(1) + '%'
        : '';
      blocks += '<div class="eg-block ' + cls + (ops ? ' has-ops' : '') + (live ? ' has-live' : '') + (re ? ' has-re' : '') + gExtra + '" style="left:' + left.toFixed(1) + 'px;width:' + bw.toFixed(1) + 'px' + (prog ? ';--eg-prog:' + prog : '') + '"' +
        ' data-s="' + p.start + '" data-e="' + p.stop + '" data-t="' + escapeHtml(p.title || '') + '"' +
        ' data-row="' + idx + '" title="' + escapeHtml(a.name + ' ' + hm(p.start) + '–' + hm(p.stop) + ' ' + (p.title || '') + (reOk ? ' · 可回看' : '')) + '">' +
        live + ops + bk + re + tm + '<span class="eg-bt">' + (p.title || '') + '</span></div>';
    }
    rowsHtml += '<div class="eg-row" data-idx="' + idx + '">' +
      '<div class="eg-chan"><span class="eg-no">' + (idx + 1) + '</span>' +
      '<img class="eg-logo" alt="" loading="lazy" referrerPolicy="no-referrer"' +
      (a.logo ? ' src="' + escapeHtml(egLogo(a.logo)) + '"' : '') +
      (a.fallbackLogo ? ' data-fb="' + escapeHtml(egLogo(a.fallbackLogo)) + '"' : '') + '>' +
      '<span class="eg-cname">' + escapeHtml(a.name) + '</span></div>' +
      '<div class="eg-track" style="width:' + width + 'px">' + blocks + '</div></div>';
  });

  const nowLeft = EG.day === 0 && now >= EG.winStart && now < EG.winEnd
    ? ((now - EG.winStart) / 60000 * px).toFixed(1) : null;

  grid.style.width = (216 + width + 20) + 'px';
  grid.innerHTML =
    '<div class="eg-headrow"><div class="eg-chan eg-chan-head">频道 / 时间</div>' +
    '<div class="eg-track" style="width:' + width + 'px">' + ticks + '</div></div>' +
    rowsHtml +
    (nowLeft ? '<div class="eg-nowline" style="left:' + (216 + 10 + +nowLeft) + 'px"></div>' : '');

  // now 线 30s 推进（仅今天视图）
  clearInterval(window.__egTimer);
  if (EG.day === 0 && nowLeft) {
    window.__egTimer = setInterval(() => {
      const line = document.querySelector('#egGrid .eg-nowline');
      if (!line || !EG.open) { clearInterval(window.__egTimer); return; }
      const n = Date.now();
      if (n < EG.winStart || n >= EG.winEnd) { clearInterval(window.__egTimer); return; }
      line.style.left = (216 + 10 + (n - EG.winStart) / 60000 * egPxPerMin()).toFixed(1) + 'px';
      document.querySelectorAll('#egGrid .eg-block.now').forEach((b) => {
        const s = +b.dataset.s, e = +b.dataset.e;
        if (e > s) b.style.setProperty('--eg-prog', Math.max(0, Math.min(100, (n - s) / (e - s) * 100)).toFixed(1) + '%');
      });
    }, 30000);
  }

  if (!EG.rows.length) {
    if (EG.guideMode) {
      grid.innerHTML = EG.guideCat && EG.guideCat !== 'all'
        ? '<div class="eg-empty g-empty"><div class="g-empty-ttl">「' + escapeHtml(EG.guideCat) + '」分类下暂无节目单</div>' +
          '<div class="g-empty-desc">这个分类的频道暂时没有 EPG 数据，可以看看全部频道</div>' +
          '<button class="ec-btn g-empty-btn" id="gEmptyAll" type="button">查看全部频道</button></div>'
        : '<div class="eg-empty g-empty"><div class="g-empty-ttl">暂时没有可显示的节目单</div>' +
          '<div class="g-empty-desc">EPG 数据还在加载或当前频道清单为空，稍等几秒会自动重试</div></div>';
    } else {
      grid.innerHTML = '<div class="eg-empty">当前分类的频道没有节目单数据（EPG 覆盖约 112 个主流频道，换到央视/卫视分类试试）</div>';
    }
    if (egHooks.onRows) { try { egHooks.onRows(); } catch (e) {} }
    return;
  }
  // 台标加载失败回退：高清图床 → 源 logo → 隐藏（留序号）
  grid.querySelectorAll('.eg-logo').forEach((img) => {
    img.addEventListener('error', () => {
      if (img.dataset.fb && img.dataset.stage !== 'fb') {
        img.dataset.stage = 'fb';
        img.src = img.dataset.fb;
      } else {
        img.classList.add('eg-logo-off');
      }
    });
  });
  // 工作区模式：行渲染完交给外壳（计数/上限提示/选中恢复），不再自动弹旧详情条
  if (EG.guideMode && egHooks.onRows) {
    try { egHooks.onRows(); } catch (e) {}
    return;
  }
  // 打开即选中第一个「正在播」的节目，详情条常显（预约/录制快捷入口不用先点块）
  const firstNow = grid.querySelector('.eg-block.now');
  if (firstNow) egShowDetail(+firstNow.dataset.s, +firstNow.dataset.e, firstNow.dataset.t, +firstNow.dataset.row);
}

/* 这一档节目是否已预约（SET-VIEW 2026-12-16）：与 bookQuick 的写入口径一致 ——
   同一频道 + 开播时间 ±60s。节目块的「预约」图标与详情条按钮据此显示「已预约」。 */
function egIsBooked(chName, start) {
  try {
    if (typeof loadBook !== 'function') return false;
    return loadBook().some((b) => b.channel === chName && Math.abs((b.startTs || 0) - start) < 60000);
  } catch (e) { return false; }
}

/* 点节目块 → 底部/左下详情条（频道 · 时段 · 状态 + 预约/切台/录制/回看）。
   2026-12-17：恢复工作区里的详情条；正在播的节目把「预约」换成「切台」（原来两处都是「预约」，
   对已经在播的节目没意义）。预约只给未开播的档，已播完只留回看。 */
function egShowDetail(start, stop, title, rowIdx) {
  const row = EG.rows[rowIdx];
  const det = $('egDetail');
  if (!row) { det.hidden = true; return; }
  const ch = row.pick.ch;
  const now = Date.now();
  const past = stop <= now;
  const live = !past && start <= now;
  const booked = !live && !past && egIsBooked(ch.name, start);
  det.innerHTML =
    '<div class="egd-main"><div class="egd-title">' + escapeHtml(title) +
    '<span class="egd-sub">' + escapeHtml(row.a.name) + ' · ' + hm(start) + '–' + hm(stop) +
    (past ? ' · 已播完' : (live ? ' · 正在播' : '')) + '</span></div>' +
    '<div class="egd-ops">' +
    (past ? '<button class="ec-btn" id="egReplay">回看</button>' : '') +
    /* 2026-12-17：预约/切台不再用品牌实心（和录制同一档中性按钮） */
    (live ? '<button class="ec-btn" id="egWatch">切台</button>' : '') +
    (!past && !live ? '<button class="ec-btn" id="egBook">' + (booked ? '已预约' : '预约') + '</button>' : '') +
    (recSupport() && !past ? '<button class="ec-btn" id="egRec">录制</button>' : '') +
    '</div></div>';
  det.hidden = false;
  det.dataset.s = start; det.dataset.stop = stop;
  const q = (id) => det.querySelector('#' + id);
  if (q('egReplay')) q('egReplay').addEventListener('click', () => {
    closeEpgGrid();
    startReplay(ch, start, stop, row.pick.src);
  });
  if (q('egBook')) q('egBook').addEventListener('click', (e) => {
    if (egIsBooked(ch.name, start)) return;   // 已预约：不重复弹「已有预约」
    if (bookQuick(ch, { start, stop, title })) {
      e.currentTarget.textContent = '已预约';
    }
  });
  if (q('egRec')) q('egRec').addEventListener('click', async () => {
    const url = resolvePlayUrl(ch.url);
    const [, err] = await recCreate(url, ch.name, title, start - 120000, (stop - start) / 1000 + 240);
    toast(err ? '创建失败：' + err : '已创建录制：' + title);
  });
  if (q('egWatch')) q('egWatch').addEventListener('click', () => {
    closeEpgGrid();
    playChannel(ch, row.pick.src);
  });
}

/* 工作区选中（88 调）：按频道名 + 开播时刻在 EG.rows 里找到那一档再刷详情条；
   传空 / 当前分类里找不到（行被过滤掉了）→ 收起详情条。 */
function egShowDetailBySel(channel, start) {
  const det = $('egDetail');
  if (!channel || !start) { if (det) det.hidden = true; return; }
  const key = normName(channel);
  for (let i = 0; i < EG.rows.length; i++) {
    const r = EG.rows[i];
    if (normName(r.a.name) !== key) continue;
    const p = r.list.find((x) => Math.abs(x.start - start) < 60000);
    if (p) { egShowDetail(p.start, p.stop, p.title || '', i); return; }
  }
  if (det) det.hidden = true;
}

/* 日期/缩放/回到现在的公共动作：旧版工具条与工作区工具条共用（88 直接调这些函数） */
function egDayShift(delta) {
  EG.day = Math.min(6, Math.max(-7, EG.day + delta));
  const lbl = $('egDayLabel');
  if (lbl) lbl.textContent = egDayText();
  renderEpgGrid();
}
function egZoomToggle() {
  EG.zoom = (EG.zoom + 1) % EG_PX.length;
  const z = $('egZoom');
  if (z) z.textContent = EG.zoom === 0 ? '缩放：粗' : '缩放：细';
  renderEpgGrid();
}
function egScrollToNow() {
  if (EG.day !== 0) { EG.day = 0; const lbl = $('egDayLabel'); if (lbl) lbl.textContent = '今天'; renderEpgGrid(); }
  const scroll = $('egScroll');
  if (!scroll) return;
  const now = Date.now();
  if (now >= EG.winStart && now < EG.winEnd) {
    scroll.scrollLeft = Math.max(0, (now - EG.winStart) / 60000 * egPxPerMin() - scroll.clientWidth / 3);
  }
}

function setupEpgGrid() {
  try {
    // 2026-12-12 十三改：顶栏那颗节目指南键删了，入口改为侧栏分类区的 .qbtn[data-guide]
    // （+ ⇧⌘G + 菜单项）。⚠️ 这里**必须先取再判空**，不能直接删这一行也不能不加守卫：
    // 它在 try 块第一行，null.addEventListener 抛错会被下面的 catch 吞掉，
    // 结果是**后面一整个 try 块的绑定全部不执行** —— 关闭键、翻日键、行渲染静默失效，
    // 而控制台干干净净（2026-12-09 就是这么踩过一次）。
    const gb = $('gridBtn');
    if (gb) gb.addEventListener('click', openEpgGrid);
    $('egClose').addEventListener('click', closeEpgGrid);
    $('egDayPrev').addEventListener('click', () => egDayShift(-1));
    $('egDayNext').addEventListener('click', () => egDayShift(1));
    $('egZoom').addEventListener('click', egZoomToggle);
    $('egNowBtn').addEventListener('click', egScrollToNow);
    // 节目块点击（委托：块是动态渲染的）；块内快捷图标优先处理
    $('egGrid').addEventListener('click', async (e) => {
      const ic = e.target.closest('.eg-ic');
      if (ic) {
        e.stopPropagation();
        const block = ic.closest('.eg-block');
        const row = EG.rows[+block.dataset.row];
        if (!row) return;
        const start = +block.dataset.s, stop = +block.dataset.e, title = block.dataset.t || '';
        if (ic.dataset.act === 'book') {
          const ok = bookQuick(row.pick.ch, { start, stop, title });
          if (ok) ic.classList.add('on');
          return;
        }
        if (ic.dataset.act === 'rec' && recSupport()) {
          const url = resolvePlayUrl(row.pick.ch.url);
          const [, err] = await recCreate(url, row.a.name, title, start - 120000, (stop - start) / 1000 + 240);
          toast(err ? '创建失败：' + err : '已创建录制：' + title);
        }
        return;
      }
      const block = e.target.closest('.eg-block');
      if (!block) return;
      const info = { rowIdx: +block.dataset.row, start: +block.dataset.s, stop: +block.dataset.e, title: block.dataset.t || '' };
      if (EG.guideMode && egHooks.onSelect) { try { egHooks.onSelect(info); } catch (err) {} return; }
      // 旧面板路径同样支持「再次点击同一节目 → 收起详情条」
      const detEl = $('egDetail');
      if (detEl && !detEl.hidden && detEl.dataset.s === String(info.start) && detEl.dataset.stop === String(info.stop)) {
        detEl.hidden = true;
        return;
      }
      egShowDetail(info.start, info.stop, info.title, info.rowIdx);
    });
  } catch (e) {
    webLog('setupEpgGrid: ' + e.message, WEB_SETUP_FAIL);
  }
}
setupEpgGrid();

/* 预约有变（任何入口：网格快捷预约 / AI 指令卡 / 预约节目表 / 提醒抽屉）→ 角标就地刷新。
   本文件只订阅事实，不反向认识 86/87/88（layers.test.js 文件级无环）。 */
bus.on(EV.bookChanged, () => {
  if (EG.open && EG.guideMode) egApplyBooked();
});

/* ---------- 本模块对外暴露的菜单命令 ---------- */
cmds.on('epggrid', egEntry);
