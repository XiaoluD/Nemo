'use strict';
/* ---------- EPG：节目表抓取与匹配（2026-12-08 从 30-sources-domain.js 拆出） ----------
 * 清单头 x-tvg-url 汇总 → 多地址并发抓取 → XMLTV 解析 → 频道名归一化对齐。
 * 名字对不上是这类项目最常见的故障，epgAlias / epgKey / epgListFor 三个函数就是干这个的。
 * domain 层约定不变：不取 DOM、不弹提示、不调 render*。 */
/* ============================================================
   节目单（EPG）：合并所有启用源清单头 x-tvg-url 指向的 XMLTV，30 分钟内存缓存
   ============================================================ */
const EPG_TTL = 30 * 60 * 1000;
const EPG_FALLBACK_URL = 'https://fastly.jsdelivr.net/gh/fanmingming/live@master/e.xml';

/* http:// EPG 源（老张 epg.51zmt.top，无 CORS 头）在 WebView 里 fetch 会被拦：
   App 内置中继（window.__yspRelay）时代走 /epgrelay?u=；纯网页版直接丢弃该源 */
function epgFetchUrl(u) {
  if (u.startsWith('http://')) {
    if (typeof window.__yspRelay !== 'undefined' && window.__yspRelay) {
      // P0-3：/epgrelay 要会话 token（原生 init_script 注入的 window.__nemoToken）
      var nt = (typeof window !== 'undefined' && window.__nemoToken) || '';
      return '/epgrelay?u=' + encodeURIComponent(u) + (nt ? '&nt=' + encodeURIComponent(nt) : '');
    }
    return null;
  }
  return u;
}

/* EPG 地址集合：聚合时收集的所有启用源清单头 x-tvg-url（去重，最多 4 个防拉爆）。
   fanmingming 永远兜底在内——用户源清单头的 EPG 可能失效（http 中继拒绝/域名挂），
   唯一源失败时若不兜底会整份节目单全灭（2026-12-02 用户实测：禁用内置源只留
   WUSI321 后全没节目单——其 EPG 是 http 裸 IP，中继白名单没放行） */
function epgAddresses() {
  const raw = (state.epgUrls && state.epgUrls.length)
    ? state.epgUrls.slice(0, 4)
    : (state.playlistMeta && state.playlistMeta.tvgUrl ? [state.playlistMeta.tvgUrl] : []);
  const urls = [...new Set([EPG_FALLBACK_URL, ...raw.map(epgFetchUrl).filter(Boolean)])];
  return urls.slice(0, 4);
}

/* XMLTV 时间：20261124001500 +0800 → 本地时间戳 */
function epgTime(s) {
  const m = /^(\d{4})(\d{2})(\d{2})(\d{2})(\d{2})(\d{2})/.exec(String(s || ''));
  if (!m) return 0;
  return new Date(+m[1], +m[2] - 1, +m[3], +m[4], +m[5], +m[6]).getTime();
}

/* 拉取并解析单个 EPG 源 → Map<normName(channel), [{start,stop,title,desc}]>
   注意键取 channel 的 display-name 而非 id：老张 EPG 的 id 是纯数字（"1"），
   display-name 才是 "CCTV1"；fanmingming/112114 两者一致，不受影响 */
async function fetchEpgOne(url) {
  const res = await fetch(url, { cache: 'no-store' });
  if (!res.ok) throw new Error('EPG HTTP ' + res.status);
  const doc = new DOMParser().parseFromString(await res.text(), 'text/xml');
  const nameOf = new Map();
  doc.querySelectorAll('channel').forEach((c) => {
    const id = c.getAttribute('id');
    const dn = c.querySelector('display-name');
    const text = dn && dn.textContent.trim();
    if (!id || !text) return;
    // 同一个 id 可能有多个 <channel>（fanmingming 的 CGTN阿拉伯语 就有两条：
    // display-name 分别是「CGTN阿拉伯语」「CGTN阿拉伯」）——后一条会把前一条覆盖掉，
    // 节目挂在 id 上，按「CGTN阿拉伯语」去查永远落空（2026-12-27 排查）。优先与 id 同名的那条。
    if (!nameOf.has(id) || text === id) nameOf.set(id, text);
  });
  const map = new Map();
  doc.querySelectorAll('programme').forEach((node) => {
    const ch = nameOf.get(node.getAttribute('channel')) || node.getAttribute('channel');
    const start = epgTime(node.getAttribute('start'));
    const stop = epgTime(node.getAttribute('stop'));
    if (!ch || !start || !stop) return;
    const tn = node.querySelector('title');
    const dn = node.querySelector('desc');
    const k = normName(ch);
    if (!map.has(k)) map.set(k, []);
    map.get(k).push({ start, stop, title: tn ? tn.textContent.trim() : '',
      desc: dn ? dn.textContent.trim() : '' });
  });
  return map;
}

async function loadEpg(force) {
  // 多源合并：单源 EPG 只覆盖自家频道池（fanmingming 112 频道，26 个今天 0 条），
  // 只拉第一个源的 EPG 会让其他分类大面积"没节目单"。合并所有启用源的 XMLTV，
  // 同频道空档还能被其他源的数据互补（2026-12-02 用户实测 CCTV1 下午 4 小时空档）。
  // from 校验：任一源地址变了（清单跟源走）整体重拉
  const urls = epgAddresses();
  const from = urls.join('|');
  if (!force && state.epg && state.epg.from === from &&
      Date.now() - state.epg.fetchedAt < EPG_TTL) return state.epg;
  const stale = state.epg && state.epg.from !== from ? state.epg : null;
  const results = await Promise.allSettled(urls.map(fetchEpgOne));
  const okMaps = results.filter((r) => r.status === 'fulfilled').map((r) => r.value);
  if (!okMaps.length) {
    if (stale) stateW.epg(null);   // 地址已换但全部拉不到：宁可空也不展示别的源的数据
    throw new Error('EPG 全部源加载失败（' + urls.length + ' 个源）');
  }
  // 合并：同键 concat → 排序 → 窗口裁剪 + 相邻去重（多源对同一频道数据常重叠）
  const map = okMaps[0];
  for (let i = 1; i < okMaps.length; i++) {
    okMaps[i].forEach((list, k) => {
      map.set(k, map.has(k) ? map.get(k).concat(list) : list);
    });
  }
  // 内存裁剪：XMLTV 全量约 7 天 × 116 频道，数万条节目对象常驻 JS 堆。
  // 节目单面板/节目指南要支持「过去 7 天回看」（央视频回看可回溯 7 天），
  // 过滤窗口放宽到 [now-7d, now+6d]（fanmingming 源本身就带过去 7 天节目）。
  const keepFrom = Date.now() - 7 * 24 * 3600 * 1000;
  const keepTo = Date.now() + 6 * 24 * 3600 * 1000;
  map.forEach((list, key) => {
    list.sort((a, b) => a.start - b.start);
    const seen = new Set();
    const out = [];
    let last = null;
    for (const p of list) {
      if (p.stop <= keepFrom || p.start >= keepTo) continue;
      const sig = p.start + '_' + p.stop + '_' + p.title;
      if (seen.has(sig)) continue;
      seen.add(sig);
      // 多源节目切分边界不一致（主源一条 18:00-19:30，副源切成两条）会产生
      // 部分重叠块，时间轴上块叠块文字叠印（2026-12-02 用户截图实测）——
      // 主源优先：与已保留块重叠的后来块直接剔除，副源只补空档
      if (last && p.start < last.stop - 1000) continue;
      out.push(p);
      last = p;
    }
    map.set(key, out);
  });
  // CCTV 系列别名键：EPG 侧若用长名（CCTV1综合），短 id 频道（CCTV1）也能查到
  const aliasAdd = [];
  map.forEach((list, k) => {
    const a = epgAlias(k);
    if (a && a !== k && !map.has(a)) aliasAdd.push([a, list]);
  });
  aliasAdd.forEach(([a, list]) => map.set(a, list));
  epgApplyNamePairs(map);
  stateW.epg({ map, fetchedAt: Date.now(), from });
  /* 广播事实：节目单到了。信息条那条「正在播」的节目名靠它立刻刷新——
     没有这条的话，起播时 EPG 还没到，节目名要等到 30s 的 ticker 才会出现。 */
  bus.emit(EV.epgUpdated, { from });
  return state.epg;
}

/* EPG 匹配键（全站统一，之前 8 处各写一遍）：先 tvg-id（清单已对齐 fanmingming
   e.xml 的 id，如 CCTV1综合→CCTV1），再退频道显示名（卫视类两者本就一致；
   4K 后缀会被 normName 归一化掉） */
const epgKey = (tvgId, name) => normName(tvgId) || normName(name);

/* CCTV 系列归一化键：央视频等源频道叫 "CCTV1综合 / CCTV5+体育赛事"，
   而 EPG（fanmingming e.xml）channel 是 "CCTV1 / CCTV5+"——normName 只剥
   4K/高清这类清晰度后缀，剥不掉中文频道后缀，导致央视频分类整类"暂无数据"。
   提取编号归一：cctv1综合→cctv1，cctv5+/cctv5plus→cctv5+（5+ 是独立频道不能并进 5） */
function epgAlias(name) {
  // 字符类里的 `-` 必须放末尾（或转义）：写成 [\s_-·] 会被解析成「_ 到 ·」的范围，
  // 覆盖 a–z 全部小写字母，raw 会被删成只剩数字，下面的 4K/8K 特例从未命中过。
  // 2026-12-07 由单测发现并修正。
  const raw = String(name || '').toLowerCase().replace(/[\s_·-]/g, '');
  let m = /^cctv(\d+)k$/.exec(raw);   // CCTV4K / CCTV8K：独立频道，"4k"不是清晰度后缀
  if (m) return 'cctv' + m[1] + 'k';
  const n = normName(name);
  m = /^cctv(\d+)(\+|plus|p)?/.exec(n);
  if (m) return 'cctv' + m[1] + (m[2] ? '+' : '');
  return n;
}

/* 清单频道名 ↔ EPG 里的称呼对照（2026-12-27：用户反馈「地方台很多没有节目表」）。
   失效原因是两边叫法不同，节目其实有——实测浙江教科在 EPG 叫「浙江教科影视」、
   宜昌三峡综合叫「宜昌综合」、宜昌三峡文旅生活叫「宜昌旅游生活」、CGTN阿拉伯语
   在 112114 系源里叫「CGTN阿语」（fanmingming 那条重复 id 已在 fetchEpgOne 处理）。
   键 = 本项目清单频道名，值 = EPG 侧候选名（按顺序取第一个有节目的）。
   生效方式：loadEpg 合并完成后注册到清单频道名键下，epgListFor 与各处
   `map.get(normName(name))` 的直查一并命中，不用每个调用点改一遍。 */
const EPG_NAME_PAIRS = [
  ['浙江教科', ['浙江教科影视']],
  ['宜昌三峡综合', ['宜昌综合']],
  ['宜昌三峡文旅生活', ['宜昌旅游生活']],
  ['CGTN阿拉伯语', ['CGTN阿语', 'CGTN阿拉伯']],
];

/* 把 EPG 名下的节目列表登记到清单频道名键下（不覆盖已存在的直查键） */
function epgApplyNamePairs(map) {
  EPG_NAME_PAIRS.forEach(([ours, aliases]) => {
    const k = normName(ours);
    if (map.has(k)) return;
    for (const a of aliases) {
      const v = map.get(normName(a));
      if (v && v.length) { map.set(k, v); return; }
    }
  });
  return map;
}

/* 频道的节目列表（全站统一入口）：tvg-id 键 → 频道名键 → 两者 CCTV 归一化键。
   不同源对同一频道的 tvg-id/名称写法可能不同，多级匹配兜住跨源切换 */
function epgListFor(ch) {
  if (!state.epg) return [];
  return state.epg.map.get(epgKey(ch.tvgId, ch.name)) ||
    state.epg.map.get(normName(ch.name)) ||
    state.epg.map.get(epgAlias(ch.tvgId)) ||
    state.epg.map.get(epgAlias(ch.name)) || [];
}

/* ---------- 频道行「正在播」：当前节目 + 进度条（三件套1，规范学 IPTVnator） ---------- */

/* 频道当前正在播的节目；无 EPG 或无命中返回 null */
function nowProgram(ch) {
  const now = Date.now();
  return epgListFor(ch).find((p) => p.start <= now && p.stop > now) || null;
}
