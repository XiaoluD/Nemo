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

/* ---------- 预览栏 PV（2026-12-28 用户选型 V06 落地） ----------
 * 只在四个视图态（设置 / 节目指南 / 一起看 / 我的任务）里出现的那条「正在播什么」：
 * 显隐纯 CSS（theme.css「预览栏 PV」一节按 body 的视图类名切），这里只管填内容。
 *   ① 文本：台名 / 节目名 / 已播 NN% · 剩余 mm:ss，与 A01 顶栏面包屑同源（state.current +
 *      nowProgram()），写入点是 renderNowProg()（切台 / EPG 到达 / 30s ticker 三条路都经过）；
 *   ② 缩略图 =「播放页缩影」（2026-12-28 二改）：网页模式抓 #video 当前帧到 256×144 canvas →
 *      JPEG dataURL 垫底；抓不到（跨域流 canvas 被污染 / video 还没当前台的帧）就垫深色舞台底 +
 *      原色台标水印，台标再缺 / 加载失败就首字块；**App 壳（原生 mpv）2026-12-28 A2 起不再
 *      回退台标卡**：原生在网页层下面挂一块镜像视图同步主画面 IOSurface，实时视频直接透到
 *      缩略图里（见下面「预览栏原生镜像」一节，body.pv-native）；
 *      上面一律叠播放页缩影浮层：底部渐变 + 节目名（#pvArtProg）+ 3px 进度线 + 直播角标 +
 *      右下迷你暂停圆点（随 .pvbar.is-paused 换成三角）—— 有帧没帧都像播放页缩到 128×72；
 *   ③ 暂停图标 / 音量条由 10-mpv-pip.js 的 setPauseUI() / applyVolume() 同步（单一出口），
 *      控件接线在 50-bindings.js 的 bindAll()。
 * 视图开着时每 1s 由 50-bindings 的计时器调一次 renderPv({ clockOnly: true })：只刷新
 * 「已播% / 剩余 mm:ss / 进度线」，不重复同步台标、不重复抓帧（抓帧另有 4s 节流）。 */

const PV_THUMB_GAP = 4000;   // 缩略图两次抓帧的最小间隔（ms）
const PV_THUMB_W = 256;      // 抓帧尺寸（16:9；128×72 显示两倍图）
const PV_THUMB_H = 144;
let __pvArtKey = '';         // 上次同步的台标识（url || name）：换台才重置缩略图与污染标记
let __pvArtT = 0;            // 上次抓帧时间
let __pvArtTaint = false;    // 本台跨域流污染过 → 永久回退台标卡片，不再重试
let __pvArtCv = null;        // 离屏 canvas（懒建，全页一个）

/* 视图开着、且不是「顶栏本来就隐藏」的布局、且宽于 640（≤640 整条隐藏）。
   口径与 theme.css 的四条 show 规则 / 两条媒体查询一致 —— 计时器只在 true 时干活。 */
function pvViewOpen() {
  const b = document.body;
  if (!b || !b.classList) return false;
  if (window.innerWidth <= 640) return false;
  const cl = b.classList;
  if (!(cl.contains('settings-view') || cl.contains('guide-view') || cl.contains('notify-view') || cl.contains('watch-view'))) return false;
  const lay = document.documentElement.dataset.layout;
  if (lay === 'cinema' || lay === 'tv') return false;
  if (lay === 'focus' && window.innerWidth >= 961) return false;
  return true;
}

/* 当前台的台标地址：与列表在播卡同一套（aggregated 里按线路 URL 找，找不到按台名找）。
   缩略图是「播放页缩影」的舞台底（恒暗）→ 台标固定用原色版（./logo/tv/ 白图形），
   不跟主题换墨色版；window.ktLocalLogo 由 web-next/src/lib/ink.js 挂上，清单外的自定义源原样用。 */
function pvLogoFor(ch) {
  if (!ch) return '';
  try {
    const agg = state.aggregated || [];
    const cur = ch.liveUrl || ch.url;
    let a = cur ? agg.find((x) => x.items && x.items.some((it) => it.ch.url === cur)) : null;
    if (!a) a = agg.find((x) => x.name && normName(x.name) === normName(ch.name));
    const u = a ? (a.logo || a.fallbackLogo || '') : '';
    if (!u) return '';
    const tv = (typeof ktLocalLogo === 'function') ? ktLocalLogo(u) : '';
    return tv || u;
  } catch (e) { return ''; }
}

/* 收起缩略图回到台标卡片：换台（video 换源）时调用，新帧到之前别把上一台的画面留在栏里 */
function resetPvThumb() {
  const thumb = $('pvThumb'), fb = $('pvFb');
  __pvArtT = 0;
  if (thumb) { thumb.hidden = true; thumb.removeAttribute('src'); }
  if (fb) fb.hidden = false;
}

/* 缩略图层 / 台标卡片 / 首字块：同一时刻只露一个；都按当前台重写 */
function syncPvArt() {
  const bar = $('pvBar'), art = $('pvArt'), logo = $('pvLogo'), ini = $('pvInitial');
  if (!bar || !art) return;
  const ch = state.current;
  const key = ch ? (ch.url || ch.name || '') : '';
  if (key !== __pvArtKey) { __pvArtKey = key; __pvArtTaint = false; resetPvThumb(); }
  bar.classList.toggle('is-idle', !ch);
  art.setAttribute('aria-label', ch ? '正在播放：' + (ch.name || '') : '未播放');
  const u = pvLogoFor(ch);
  if (logo) {
    if (u) {
      if (logo.getAttribute('src') !== u) logo.setAttribute('src', u);
      logo.hidden = false;
    } else { logo.hidden = true; logo.removeAttribute('src'); }
  }
  if (ini) {
    const nm = ch && ch.name ? String(ch.name).replace(/\s+/g, '') : '';
    const txt = nm ? nm.charAt(0) : '—';
    if (ini.textContent !== txt) ini.textContent = txt;
    ini.hidden = !!u;
  }
}

/* 抓一帧：居中裁 16:9 后画进 256×144 离屏 canvas，转 JPEG dataURL 交给 <img>。
   跨域流会让 canvas 被污染（toDataURL 抛 SecurityError）→ 记 taint 永久回退台标卡片。 */
function capturePvThumb() {
  if (mpvOn || __pvArtTaint) return;
  const video = $('video'), thumb = $('pvThumb'), fb = $('pvFb');
  if (!video || !thumb || !fb) return;
  if (video.readyState < 2 || !video.videoWidth || !video.videoHeight) return;
  try {
    if (!__pvArtCv) __pvArtCv = document.createElement('canvas');
    const cv = __pvArtCv;
    cv.width = PV_THUMB_W;
    cv.height = PV_THUMB_H;
    const ctx = cv.getContext('2d');
    const vw = video.videoWidth, vh = video.videoHeight;
    let sw = vw, sh = Math.round(vw * PV_THUMB_H / PV_THUMB_W);
    if (sh > vh) { sh = vh; sw = Math.round(vh * PV_THUMB_W / PV_THUMB_H); }
    const sx = Math.round((vw - sw) / 2), sy = Math.round((vh - sh) / 2);
    ctx.drawImage(video, sx, sy, sw, sh, 0, 0, PV_THUMB_W, PV_THUMB_H);
    thumb.setAttribute('src', cv.toDataURL('image/jpeg', 0.72));
    thumb.hidden = false;
    fb.hidden = true;
    __pvArtT = Date.now();
  } catch (e) {
    __pvArtTaint = true;
    thumb.hidden = true;
    thumb.removeAttribute('src');
    fb.hidden = false;
  }
}

/* 要不要重抓一帧：原生 mpv 取不到帧 / 已污染 / 预览栏没开 / video 还没当前台的帧 → 不抓；
   force=true（换台首帧 ready、播放/暂停）不看节流，普通调用（timeupdate、1s 计时器）4s 一次。 */
function refreshPvThumb(force) {
  if (mpvOn || __pvArtTaint) return;
  if (!pvViewOpen()) return;
  const video = $('video');
  if (!video || video.readyState < 2 || !video.videoWidth || !video.videoHeight) return;
  const now = Date.now();
  if (!force && now - __pvArtT < PV_THUMB_GAP) return;
  capturePvThumb();
}

/* ---------- 预览栏原生镜像（App 壳，2026-12-28 A2） ----------
 * 网页播放时缩略图抓 <video> 帧（上面那套）；App 里主画面是垫在网页层下面的原生 mpv
 * 视图（IOSurface → layer.contents），网页拿不到像素。这里不截帧 —— 原生在网页层下面
 * 另挂一块「镜像视图」，每帧跟主视图塞同一张 IOSurface（零拷贝、同帧同频、全帧率），
 * 缩略图里就是实时画面。网页这边只做两件事：
 *   ① 把 #pvArt 的矩形报给原生（mpvCall('pvrect', { on, l, t, r, b, vw, vh })，
 *      坐标系与视频 geometry 同一套内缩量 + 视口尺寸）；矩形变了才重发（去重），
 *      视图关了 / 太窄 / mpv 掉线 → 发 on:false 并摘类；
 *   ② 原生回 ok 后给 body 挂 pv-native：theme.css 把 .pv-art 的底与回退卡让开、
 *      .pvbar 背景在缩略图那一块挖出透明洞 —— 垫在下面的原生镜像就透出来；
 *      底部渐变 / 节目名 / 进度线 / 直播角标 / 迷你暂停点仍是 DOM 浮层，照旧压在画面上。
 * 时机：body 视图类名一变（MutationObserver）立刻同步，不等 1s 计时器；窗口 resize 也同步；
 * 50-bindings 的 1s 计时器再兜一层（顺带在 mpvOn 掉线后把镜像收起）。 */
let __pvMir = false;      // body.pv-native 是否挂着
let __pvMirKey = '';      // 上次报给原生的矩形键（去重；空 = 未报 / 已收起）
let __pvMirWatch = false; // 观察器是否已装（一次性）

function pvMirReady() {
  return typeof mpvOn !== 'undefined' && !!mpvOn
    && typeof nativeBridge !== 'undefined' && !!nativeBridge
    && typeof mpvCall === 'function';
}

/* 收起镜像：摘类 + 通知原生藏视图（幂等） */
function pvMirOff() {
  if (__pvMir) {
    __pvMir = false;
    if (document.body) document.body.classList.remove('pv-native');
  }
  if (__pvMirKey) {
    __pvMirKey = '';
    try {
      const p = mpvCall('pvrect', { on: false });
      if (p && typeof p.catch === 'function') p.catch(() => {});
    } catch (e) { /* 旧壳无此 op：忽略 */ }
  }
}

/* 上报矩形 / 维持镜像状态：只在「App 壳 + mpv 在播 + 预览栏可见 + #pvArt 有尺寸」时开着 */
function syncPvNative() {
  try {
    if (!pvMirReady() || !pvViewOpen()) { pvMirOff(); return; }
    const art = $('pvArt');
    if (!art) { pvMirOff(); return; }
    const r = art.getBoundingClientRect();
    const vw = document.documentElement.clientWidth, vh = document.documentElement.clientHeight;
    if (r.width < 8 || r.height < 8 || vw <= 0 || vh <= 0) { pvMirOff(); return; }   // ≤759 缩略图收起
    // 先分别把四条边取整再换算内缩量（别对 r.right/r.bottom 的差取整）：亚像素 rect（如 top 61.5
    // / bottom 133.5）若各取各的会得出 62 + 72 + 767 = 901 > 900，原生算出的高就少 1px。
    const l = Math.round(r.left), t = Math.round(r.top);
    const rr = vw - Math.round(r.right), bb = vh - Math.round(r.bottom);
    if (vw - l - rr < 8 || vh - t - bb < 8) { pvMirOff(); return; }   // ≤759 缩略图收起
    const key = [l, t, rr, bb, vw, vh].join(',');
    if (key === __pvMirKey) {
      if (__pvMir && !document.body.classList.contains('pv-native')) document.body.classList.add('pv-native');
      return;
    }
    __pvMirKey = key;
    const p = mpvCall('pvrect', { on: true, l: l, t: t, r: rr, b: bb, vw: vw, vh: vh });
    if (!p || typeof p.then !== 'function') { __pvMirKey = ''; return; }
    p.then((res) => {
      if (key !== __pvMirKey) return;            // 等回包期间已经关了 / 矩形又变了
      if (res && res.ok) { __pvMir = true; document.body.classList.add('pv-native'); }
      else __pvMirKey = '';                      // 没落上：下一轮重试，绝不留下没人填的透明洞
    }).catch(() => { if (key === __pvMirKey) __pvMirKey = ''; });
  } catch (e) { /* 镜像只是增强，出错不影响预览栏本体 */ }
}

/* 装一次性观察器（只在 App 壳 + 在播时才会装）：视图类名一变就同步；窗口 resize 也同步。 */
function pvMirWatchStart() {
  if (__pvMirWatch) return;
  __pvMirWatch = true;
  try {
    if (document.body && typeof MutationObserver === 'function') {
      new MutationObserver(() => syncPvNative()).observe(document.body, { attributes: true, attributeFilter: ['class'] });
    }
    window.addEventListener('resize', () => syncPvNative());
  } catch (e) { /* 缺观察器就靠 1s 计时器兜底 */ }
}

/* 预览栏全量重画（clockOnly: true 只刷新时钟类文字/进度线 —— 1s 计时器用） */
function renderPv(o) {
  const chan = $('pvChan'), prog = $('pvProg'), pctEl = $('pvPct'), remEl = $('pvRem'), art = $('pvArt'), artProg = $('pvArtProg');
  if (!chan || !prog) return;
  const ch = state.current;
  const name = ch && ch.name ? ch.name : '未播放';
  if (chan.textContent !== name) chan.textContent = name;
  let title = '', artTitle = '', pct = null, rem = null;
  if (ch) {
    const p = state.epg ? nowProgram(ch) : null;
    title = p ? p.title : '暂无节目信息';
    if (p && p.title) artTitle = String(p.title);
    if (p && p.stop > p.start) {
      const now = Date.now();
      pct = Math.max(0, Math.min(100, ((now - p.start) / (p.stop - p.start)) * 100));
      if (now < p.stop) rem = Math.max(0, Math.ceil((p.stop - now) / 1000));
    }
  }
  if (prog.textContent !== title) prog.textContent = title;
  if (prog.title !== title) prog.title = title;
  // 缩影卡片的节目名（底边下三分之一，像播放页的浮层信息条）：无节目就不占位，只留进度线 / 直播角标 / 迷你暂停
  if (artProg) {
    if (artProg.textContent !== artTitle) artProg.textContent = artTitle;
    artProg.hidden = !artTitle;
  }
  if (pctEl) {
    pctEl.hidden = pct === null;
    if (pct !== null) {
      const t = '已播 ' + Math.round(pct) + '%';
      if (pctEl.textContent !== t) pctEl.textContent = t;
    }
  }
  if (remEl) {
    remEl.hidden = rem === null;
    if (rem !== null) {
      const mm = String(Math.floor(rem / 60)).padStart(2, '0');
      const ss = String(rem % 60).padStart(2, '0');
      const t = '剩余 ' + mm + ':' + ss;
      if (remEl.textContent !== t) remEl.textContent = t;
    }
  }
  if (art) art.style.setProperty('--pct', pct === null ? '0' : (pct / 100).toFixed(4));
  if (o && o.clockOnly) return;
  syncPvArt();
  refreshPvThumb(!!(o && o.force));
}

function renderNowProg() {
  renderTopNow();   // 顶栏在播面包屑与信息条共源（切台 / EPG 到达 / 30s ticker 都经过这里）
  renderPv();       // 预览栏（四个视图态里那一条）同源同步（2026-12-28）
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
