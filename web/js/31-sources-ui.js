'use strict';
/* ---------- 侧边栏数据模型 + 唯一重算入口 ----------
 *
 * 2026-12-08 拆分：源管理界面 → 35-source-panel-ui.js，EPG 面板 → 36-epg-ui.js。
 * 2026-12-09（B 版迁移 P2）再拆一层：**算**留在这里，**画**归 Sidebar.vue。
 *   railModel() / listModel()   纯数据（认识 state / EPG / 收藏，不碰 DOM）
 *   renderGroups() / renderList()  保留原名，改成"通知重算"（几十处调用点一行不用改）
 *
 * 为什么不把 state 包成 reactive：state 是旧模块持有的裸对象，包成 Proxy 也观察不到
 * 旧代码对原对象的写入（旧代码拿的是原引用）。所以走「版本号 + 订阅」，
 * 40 多个模块一行都不用动。
 *
 * ⚠️ railModel() 会**写** state.activeCat（当前分类不可见时兜底跳转，原本长在 renderGroups
 * 里）。因此调用顺序有硬要求：先 railModel()，再 listModel()——否则列表按旧分类算。
 */

let __sideRev = 0;
const __sideSubs = new Set();

/* 订阅重算：Vue 侧 onMounted 里订，卸载时退订 */
function onSideRender(fn) {
  __sideSubs.add(fn);
  return () => __sideSubs.delete(fn);
}

function bumpSideRender() {
  __sideRev++;
  __sideSubs.forEach((fn) => {
    try { fn(__sideRev); } catch (e) { console.error('[sidebar] 重算订阅者抛错', e); }
  });
}

/* 计数行的「非列表口径」文案：聚合中 / 未解锁 / 聚合失败……
 * 2026-12-09 起 #count 由 Vue 渲染，旧代码直写 textContent 会被下一次 patch 覆盖，
 * 所以下层改成广播 ui:count 事实，这里记下来交给模型（订阅在文件末尾）。
 * renderChannelList() 会把 note 清掉，用最终计数取代它。 */
let __countNote = null;

/* ---------- 分类行模型 ----------
 * 2026-12-11 重设计：分类行从「7 行竖列表」变成「2 个快捷图标 + 1 个下拉 + 2 个视图按钮」。
 * 模型跟着拆成两段，但**只算一次**（railParts 出结构，railModel 拼回扁平数组）：
 *   quick  收藏 / 最近观看 —— 界面上是两个大图标按钮，不带文字标签
 *   cats   各真实分类 + 全部频道 —— 界面上是一个 <select>
 * railModel() 保留原来的扁平形状（收藏 + 最近观看 + 分类… + 全部频道），它现在**正好等于**
 * 下拉框的选项序列，所以冒烟仍可以「DOM 与模型逐项一致」验，不用写死条数。
 */
function railParts() {
  const favOnly = !!settings.favOnly;
  // 「只看收藏」开着时，分类行数字要跟着过滤 —— 否则出现「写着最近观看 13、
  // 点进去只有 3 条」的矛盾（2026-11-30 用户反馈的正是这个）
  const nOf = (list) => list.filter((a) => !favOnly || isFav(a.cat, a.name)).length;

  const order = categoryOrder();
  // 一次算出所有分类的「按当前过滤口径可见的条数」，选中态兜底和画行都用这一份
  const counts = new Map();
  order.forEach((c) => counts.set(c, nOf(state.aggregated.filter((a) => a.cat === c))));

  // 当前分类不可见就跳到第一个还有内容的分类。两种情况会踩到：
  // ① 源被删/停用，分类整个没了；②「只看收藏」开着，把这分类过滤成 0 条。
  // 不跳的话界面会出现「分类行里找不到选中项、列表又是空的」，用户看不出为什么。
  // ⚠️ 2026-12-09（P2）：必须加「已经聚合出内容」这个前提。Vue 版会在聚合完成前
  // 先算一次模型（它要在 boot 之前就把 DOM 立起来），那时 counts 全是 0，
  // 按原逻辑会把默认的「央视频」直接清成空串 —— 首屏变成「全部频道 61 个」。
  const isRealCat = state.activeCat && state.activeCat !== FAV_CAT && state.activeCat !== HIS_CAT;
  if (isRealCat && state.aggregated.length && !(counts.get(state.activeCat) > 0)) {
    stateW.activeCat(order.find((c) => counts.get(c) > 0) || '');
  }

  const item = (label, val, n, ico) => ({ label, val, n, ico: ico || '', on: state.activeCat === val });
  const quick = [
    // 2026-12-17 用户定：收藏图标改爱心（heart）——图标轨的爱心也是从这颗快捷件克隆的
    item(FAV_CAT, FAV_CAT, state.favs.length, 'heart'),
    item(HIS_CAT, HIS_CAT, nOf(historyRows()), 'history'),
  ];
  const cats = order.filter((c) => counts.get(c) > 0).map((c) => item(c, c, counts.get(c) || 0));
  cats.push(item('全部频道', '', nOf(state.aggregated)));
  return { quick, cats };
}

/* 扁平形状：快捷项在前、真实分类在后。按钮组的顺序就是这条序列，别的地方别再自己拼。 */
function railModel() {
  const p = railParts();
  return p.quick.concat(p.cats);
}

/* ---------- 频道卡片模型 ---------- */
/* qRaw 由调用方传（Vue 侧从 #q 读）。返回 { rows, countText }，
   顺手把 state.visibleRows 填成与 DOM 同序 —— 键盘切台/数字台号读的就是它，写归属不变。 */
function listModel(qRaw) {
  const qText = String(qRaw == null ? '' : qRaw).trim();
  const q = qText.toLowerCase();
  const cat = state.activeCat;

  let rows;
  if (cat === HIS_CAT) {
    rows = historyRows();
    if (q) rows = rows.filter((a) => a.name.toLowerCase().includes(q));
  } else {
    rows = state.aggregated.filter((a) => {
      if (cat === FAV_CAT ? !isFav(a.cat, a.name) : (cat && a.cat !== cat)) return false;
      if (q && !a.name.toLowerCase().includes(q)) return false;
      return true;
    });
  }

  // 「只看收藏」：在分类/搜索的基础结果上再收敛一层（收藏分组本身已是收藏，不用再过滤）
  if (settings.favOnly && cat !== FAV_CAT) {
    rows = rows.filter((a) => isFav(a.cat, a.name));
  }

  // 「频道按名称排序」（设置开关，2026-12-01）：默认保持清单原始顺序
  if (settings.nameSort) {
    rows = [...rows].sort((a, b) => a.name.localeCompare(b.name, 'zh-Hans-CN'));
  }

  // 节目搜索（2026-12-01）：频道名没命中的频道，再按节目单搜节目名。
  // 口径：正在播 + 之后开播的节目（stop > now），取每个频道最近一条命中；
  // 频道名命中的排前面，节目命中的追加在后，meta 行显示「HH:MM 节目名」。
  const progHits = [];
  if (q && state.epg) {
    const nameHit = new Set(rows.map((a) => a.cat + '|' + a.name));
    const pool = state.aggregated.filter((a) => {
      if (cat === FAV_CAT ? !isFav(a.cat, a.name) : (cat && a.cat !== cat)) return false;
      if (settings.favOnly && cat !== FAV_CAT && !isFav(a.cat, a.name)) return false;
      return !nameHit.has(a.cat + '|' + a.name);
    });
    const nowTs = Date.now();
    for (const a of pool) {
      const pick = pickDefaultItem(a);
      const key = epgKey(pick.ch.tvgId, pick.ch.name || a.name);
      const plist = state.epg.map.get(key) || state.epg.map.get(normName(a.name)) || [];
      const hit = plist.find((p) => p.stop > nowTs && p.title.toLowerCase().includes(q));
      if (hit) progHits.push({ a, hit });
      if (progHits.length >= 50) break;   // 上限：防止全网同名节目刷屏
    }
  }

  const out = [];
  const visibleRows = [];
  const nowTs = Date.now();

  // 行构建：频道名命中与节目命中共用（override = 节目搜索时显示命中的节目信息）
  const pushRow = (a, override) => {
    const pick = pickDefaultItem(a);
    const np = state.epg ? nowProgram(pick.ch) : null;
    let pct = null;
    let meta = override || a.cat;
    if (!override && np && np.stop > np.start) {
      pct = Math.max(0, Math.min(100, ((nowTs - np.start) / (np.stop - np.start)) * 100));
      meta = np.title + '  ' + hm(np.start) + '–' + hm(np.stop);
    }
    visibleRows.push({ ch: pick.ch, src: pick.src });
    out.push({
      key: (override ? 'p|' : 'c|') + a.cat + '|' + a.name,
      name: a.name,
      cat: a.cat,
      logo: a.logo || '',
      fallback: a.fallbackLogo || '',
      playing: !!(state.current && a.items.some((it) => it.ch.url === (state.current.liveUrl || state.current.url))),
      fav: isFav(a.cat, a.name),
      meta,
      pct,
      // 频道列表的「回看」标识（2026-12-27 用户要求）：与节目指南已播块的角标同一判定，
      // 能回看的台（央视频 17 套 + 清单声明且探测通过的源）在频道卡片上挂一枚小胶囊
      replay: typeof catchupReplayable === 'function' ? catchupReplayable(pick.ch) === true : false,
      ch: pick.ch,
      src: pick.src,
    });
  };

  rows.forEach((a) => pushRow(a, ''));
  // 节目命中的频道追加在频道名命中之后（同频道不重复：nameHit 已排除）
  for (const { a, hit } of progHits) {
    const on = hit.start <= nowTs;
    pushRow(a, (on ? '正在播 ' : '即将播 ') + hm(hit.start) + ' ' + hit.title);
  }

  stateW.visibleRows(visibleRows);

  // 一条都没有时把原因说清楚。最常见的是「只看收藏」开着、当前分类里一个收藏的台都没有，
  // 光看「显示 0 / 667」完全猜不到为什么（2026-11-30 用户就是这么被卡住的）
  let countText;
  if (!rows.length && settings.favOnly && cat !== FAV_CAT) {
    countText = '只看收藏已开，当前分类没有收藏的台 · 共 ' + state.aggregated.length + ' 个频道';
  } else if (!rows.length && q && !progHits.length) {
    countText = '没有匹配「' + qText + '」的频道或节目';
  } else if (q && progHits.length) {
    countText = '频道 ' + rows.length + ' · 节目匹配 ' + progHits.length + '（正在播/即将播）';
  } else {
    countText = '显示 ' + rows.length + ' / ' + state.aggregated.length + ' 个频道';
  }

  /* 2026-12-17 中间栏重排（用户选型 12 分组吸顶 + 15 正在播放置顶卡）：
     groups = 按出现顺序把同分类的连续行归成一组（全部频道/收藏/最近 跨分类时
     groups.length > 1 → 每组带吸顶小标题；单一分类时只有一组 → 不画小标题，保持扁平）。
     now = 正在播放置顶卡的数据（搜索时不显示，避免挤占搜索结果）。 */
  const groups = [];
  for (const r of out) {
    const last = groups[groups.length - 1];
    if (last && last.cat === r.cat) last.rows.push(r);
    else groups.push({ cat: r.cat, rows: [r] });
  }
  const multi = groups.length > 1;
  for (const g of groups) g.showHead = multi;

  let now = null;
  if (state.current && !q) {
    const curUrl = state.current.liveUrl || state.current.url;   // 回看中也要认出原频道
    const a = state.aggregated.find((x) => x.items.some((it) => it.ch.url === curUrl));
    if (a) {
      const np = state.epg ? nowProgram(state.current) : null;
      let pct = null;
      let prog = '';
      if (np && np.stop > np.start) {
        pct = Math.max(0, Math.min(100, ((nowTs - np.start) / (np.stop - np.start)) * 100));
        prog = np.title + '  ' + hm(np.start) + '–' + hm(np.stop);
      }
      now = {
        name: a.name, cat: a.cat, logo: a.logo || '', fallback: a.fallbackLogo || '',
        meta: a.cat, pct,
        line: prog ? '正在播 · ' + prog : '正在播放 · ' + a.cat,
      };
    } else if (state.current.name) {
      now = {
        name: state.current.name, cat: state.current.group || '', logo: '', fallback: '',
        meta: state.current.group || '正在播放', pct: null, line: '正在播放',
      };
    }
  }

  return { rows: out, groups, now, countText: __countNote || countText };
}

/* ---------- 重算入口（名字与调用点全部保留） ---------- */
function renderGroups() {
  bumpSideRender();
}

/* 列表渲染统一入口：播放源视图已移除（2026-11-30），只走跨源聚合的频道列表 */
function renderList() {
  return renderChannelList();
}

function renderChannelList() {
  __countNote = null;   // 列表重画 → 用最终计数取代"聚合中/失败"这类临时文案
  bumpSideRender();
}

/* 30s 一轮：节目换场、进度条推进。
 * 原来是直接改每个 .chan 里 .prog-fill 的 width；现在只 bump 版本号，
 * 由 Sidebar 重算 pct —— .prog-fill 带 transition，视觉上仍是连续推进。 */
/* ---------- 信息条：收藏星 + 滚动节目名（2026-12-12） ----------

   为什么放在这个文件：这两块是「当前频道的镜像」，和频道列表上的「正在播」胶囊同源，
   而且它们依赖的两个事件（prefsChanged / channelSwitched）的订阅者本来就在本文件里。
   ⚠️ tools/smoke/layer-probe.js 有一条「三个事实事件各 1 个订阅者」——它守的是
   「一个事实事件只有一个重画入口」。这两块如果单独在别的文件再订阅一次 prefsChanged，
   订阅者就变成 2 个，闸门立刻红（2026-12-12 实际踩过）。所以它们只能挂在下面
   已有的两个 handler 里，不能再自己 bus.on 一遍。

   #nowFav 是**按钮**不是装饰：项目里不留「点不动的死键」，点了就走 favCurrent()，
   和菜单「收藏当前频道」、侧栏卡片上的星是同一条路径（toggleFav → prefsChanged → 重画）。
   只在有当前频道时出现（未播放时藏起来，否则台名后面会挂一颗无意义的空心星）。
*/
function nowCat() {
  const ch = state.current;
  if (!ch) return '';
  const agg = state.aggregated.find((a) => a.items.some((it) => it.ch.url === (ch.liveUrl || ch.url)));
  return agg ? agg.cat : (ch.group || '');
}

function renderNowFav() {
  const el = $('nowFav');
  if (!el) return;
  const ch = state.current;
  if (!ch) { el.hidden = true; return; }
  const on = isFav(nowCat(), ch.name);
  el.hidden = false;
  el.classList.toggle('on', on);
  el.setAttribute('aria-pressed', on ? 'true' : 'false');
  el.title = on ? '已收藏（点击取消）' : '收藏当前频道';
  el.setAttribute('aria-label', el.title);
}

/* 节目名走马灯：两份同文副本，位移 −50% 正好接回起点，所以是无缝循环。
   只有「文字宽 > 容器宽」才滚动，速度固定 40px/s（时长 = 距离 / 速度）——
   短节目名静止不动，不做无意义的抖动；长节目名滚完一圈的时间与长度成正比。 */
const PROG_PAD = 48;      // 两份副本之间的间隔，必须与 .prog-run .pt 的 padding-right 一致
const PROG_SPEED = 40;    // px/s
/* ---------- 顶栏在播面包屑（A01，2026-12-17 晚 用户选型） ----------
 * 顶栏 .topbar 空着（只剩空 .brand）—— 这里把「当前台 / 当前节目 / 已播%」
 * 写进 TopBar.vue 里那四个静态节点（#tbChan / #tbSep / #tbProg / #tbPct）。
 * （右上角时钟/星期/日期 2026-12-17 晚 用户「拿掉」→ 已移除，不再有 tickTopClock。）
 * 数据与信息条（#now / #nowProgA / .now-card）同源：state.current + nowProgram() + 同一份 pct 公式。
 * 写入点挂在 renderNowProg() 入口 —— 切台（channelSwitched→renderNowMeta）、EPG 到达
 * （epgUpdated）与 30s ticker 三条路都经过它，不用给顶栏单开订阅。
 * 只读、不绑事件：顶栏没有新增按钮，原生拖动条（顶部 52px）的命中区不受影响。 */
function renderTopNow() {
  const chan = $('tbChan'), prog = $('tbProg'), pctEl = $('tbPct'), sep = $('tbSep');
  if (!chan || !prog) return;
  const ch = state.current;
  const name = ch && ch.name ? ch.name : '未播放';
  if (chan.textContent !== name) chan.textContent = name;
  let title = '';
  let pct = null;
  if (ch) {
    const p = state.epg ? nowProgram(ch) : null;
    title = p ? p.title : '暂无节目信息';
    if (p && p.stop > p.start) {
      pct = Math.max(0, Math.min(100, ((Date.now() - p.start) / (p.stop - p.start)) * 100));
    }
  }
  if (prog.textContent !== title) prog.textContent = title;
  if (sep) sep.hidden = !title;
  if (pctEl) {
    pctEl.hidden = pct === null;
    if (pct !== null) {
      const txt = '已播 ' + Math.round(pct) + '%';
      if (pctEl.textContent !== txt) pctEl.textContent = txt;
    }
  }
}

/* ---------- P03 浮字无底（2026-12-28）：第二行的时刻 / 接下来 / 剩余 + 底部进度线 ----------
   信息条在桌面直播态（theme.css 文末 P03 段）是压在画面下沿的浮字带：
     行一 #now 台名（原样，由 40-playback / 50-bindings 写）
     行二 #nowProgA/B 节目名（走马灯原逻辑不动）+ .prog-meta：
          #nowTime  「19:12 / 19:30」= 当前钟点 / 本档结束钟点
          #nowNext  「接下来 焦点访谈」= 下一档（epgListFor 里当前档的下一条）
          #nowRem   「-4:31 剩余」= 距本档结束（hover 才浮出，CSS 认 body.pb-idle）
     底部 2px 进度线（.nowbar::after）：写 #nowbar 的 --now-pct（本档已播百分比）。
   为什么带一个 1s 的 setTimeout 链：startProgTicker 是 30s 一轮，进度线按 30s 跳格
   太顿；这条只写 3 个 textContent + 1 个 CSS 变量，没有节目（未播放 / 无 EPG）就停表。
   与 #now 同源：数据只读 state.current / state.epg / nowProgram()，不新增订阅
   （layer-probe 锁着「事实事件各 1 个订阅者」，这里一个都不加）。 */
function fmtSpan(ms) {
  const t = Math.max(0, Math.round((Number(ms) || 0) / 1000));
  const m = Math.floor(t / 60);
  const s = t % 60;
  return m + ':' + (s < 10 ? '0' : '') + s;
}

let nowLineTimer = null;
function renderNowLine() {
  const bar = $('nowbar'), timeEl = $('nowTime'), nextEl = $('nowNext'), remEl = $('nowRem'), meta = $('nowProgMeta');
  if (!bar || !timeEl) return;
  clearTimeout(nowLineTimer);
  nowLineTimer = null;
  const ch = state.current;
  const p = ch && state.epg ? nowProgram(ch) : null;
  let pct = 0;
  if (p && p.stop > p.start) {
    const now = Date.now();
    pct = Math.max(0, Math.min(100, ((now - p.start) / (p.stop - p.start)) * 100));
    const tm = hm(now) + ' / ' + hm(p.stop);
    if (timeEl.textContent !== tm) timeEl.textContent = tm;
    let nextText = '';
    if (typeof epgListFor === 'function') {
      const list = epgListFor(ch) || [];
      const cur = list.find((x) => x && x.start === p.start);
      const nx = cur ? list[list.indexOf(cur) + 1] : null;
      if (nx && nx.title) nextText = '接下来 ' + nx.title;
    }
    if (nextEl && nextEl.textContent !== nextText) nextEl.textContent = nextText;
    const rm = '-' + fmtSpan(p.stop - now) + ' 剩余';
    if (remEl && remEl.textContent !== rm) remEl.textContent = rm;
    if (meta) meta.hidden = false;
    nowLineTimer = setTimeout(renderNowLine, 1000);
  } else {
    if (timeEl.textContent) timeEl.textContent = '';
    if (nextEl && nextEl.textContent) nextEl.textContent = '';
    if (remEl && remEl.textContent) remEl.textContent = '';
    if (meta) meta.hidden = true;
  }
  bar.style.setProperty('--now-pct', pct.toFixed(2) + '%');
}

function renderNowProg() {
  renderTopNow();   // 顶栏在播面包屑与信息条共源（切台 / EPG 到达 / 30s ticker 都经过这里）
  renderNowLine();  // P03 第二行与底部进度线（同一个入口，不另订阅事件）
  const run = $('nowProgRun'), a = $('nowProgA'), b = $('nowProgB'), box = $('nowProgText');
  if (!run || !a || !b || !box) return;
  const ch = state.current;
  let text = '';
  if (ch) {
    const p = state.epg ? nowProgram(ch) : null;
    text = p ? p.title : '暂无节目信息';
  }
  if (a.textContent !== text) { a.textContent = text; b.textContent = text; }
  box.title = text;
  run.classList.remove('run');
  if (!text) return;
  // offsetWidth 含 padding-right，减掉才是真实文字宽
  const textW = a.offsetWidth - PROG_PAD;
  if (textW <= box.clientWidth + 4) return;   // 装得下就不滚
  const secs = (textW + PROG_PAD) / PROG_SPEED;
  run.style.animationDuration = (Math.round(secs * 10) / 10) + 's';
  run.classList.add('run');
}

function renderNowMeta() { renderNowFav(); renderNowProg(); }

function startProgTicker() {
  if (window.__progTimer) return;
  window.__progTimer = setTimeout(function tick() {
    bumpSideRender();
    renderNowProg();   // 节目换场：走马灯跟着换（同一份 30s 节奏）
    window.__progTimer = setTimeout(tick, 30000);
  }, 30000);
}


/* ---------- 界面层对下层事实事件的订阅（唯一重画入口） ----------

   domain 层只管把「变了」这件事广播出来，不再认识 renderGroups / renderList / toast。
   本块只**注册回调**，回调要等事件真的发生才求值——35-source-panel-ui.js 与
   36-epg-ui.js 在它之后加载，等 99-boot.js 触发 boot() 时全部脚本已就位。 */
bus.on(EV.sourcesReloaded, () => {
  renderGroups();
  renderList();
  renderSourceList();
});

bus.on(EV.prefsChanged, () => {
  renderGroups();
  renderList();
  renderNowFav();   // 信息条那颗星的唯一重画点（侧栏点星/菜单收藏/信息条点星都汇到这里）
});

/* 切台后重算列表：卡片高亮（.on）与「正在播」节目都变了。
 * 2026-12-09（P2）：原来这段逻辑在 40-playback 里 querySelectorAll('.chan') 直写 class，
 * 而 .chan 上没有 data-url，等于每切一次台把所有高亮清掉、谁都不亮。
 * 迁移后按 state.current 重算，这段直写在 40-playback 里已删除。 */
bus.on(EV.channelChanged, () => {
  bumpSideRender();
});

/* 下层要求临时改写计数行（聚合中/未解锁/失败）：只更新文案，不动列表 */
bus.on(EV.uiCount, (p) => {
  __countNote = (p && p.text) || null;
  bumpSideRender();
});

bus.on(EV.uiToast, (p) => {
  if (p && p.text) toast(p.text);
});

/* 切台后节目单跟着刷新（面板关闭时 renderEpg 内部直接 return，代价可忽略）；
   信息条的台名星与节目名也一起重算。 */
bus.on(EV.channelSwitched, () => { renderEpg(); renderNowMeta(); });

/* 节目单拉到之后信息条的节目名立刻刷新（否则起播时 EPG 未到，要等 30s 的 ticker） */
bus.on(EV.epgUpdated, () => renderNowProg());
