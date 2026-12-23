'use strict';
/* ---------- 收藏 / 历史 / 偏好（2026-12-08 从 30-sources-domain.js 拆出） ----------
 * 三样都是「用户自己的数据」：localStorage 里的收藏与历史、user-prefs.json 的偏好。
 * categoryOrder / historyRows 是这两样数据的纯推导（给分类栏排序、给「最近观看」造行），
 * 录制与预约的下拉都要用，所以跟着数据走。
 * domain 层约定不变：不取 DOM、不弹提示、不调 render*。 */
/* 分类行顺序（2026-12-01 需求）：
 *   ① 自定义源贡献的分类，按源顺序/出现顺序原样靠前 —— 用户自己定的分类优先
 *   ② 央视频：固定在自定义分类之后，组内频道按 CCTV 台号 1→17
 *   ③ 其余分类按「热度」＝该分类下的频道条数降序（条数相同保持出现顺序）
 *   「全部频道」由 renderGroups 固定放最末。
 * 注意 cat 名可能同时被自定义源和内置源产出（比如两边都有「卫视」），
 * 只要有一个自定义源用了它，就按自定义分类处理。 */
function categoryOrder() {
  const cats = [];
  const count = new Map();
  state.aggregated.forEach((a) => {
    if (cats.indexOf(a.cat) < 0) cats.push(a.cat);
    count.set(a.cat, (count.get(a.cat) || 0) + 1);
  });
  const custom = cats.filter((c) => state.customCats.has(c));
  const rest = cats.filter((c) => !state.customCats.has(c) && c !== CNY_CAT);
  rest.sort((a, b) => (count.get(b) || 0) - (count.get(a) || 0));
  const out = custom.slice();
  if (cats.indexOf(CNY_CAT) >= 0 && !state.customCats.has(CNY_CAT)) out.push(CNY_CAT);
  return out.concat(rest);
}

/* 频道视图：跨源聚合列表。点行直接播（默认源优先），换源走信息条上的线路按钮 */
/* 最近观看 → 当前聚合条目的映射（列表渲染与分类计数共用，口径必须一致）。
 * 历史里存的是「当时那个台的 cat + name + url」，清单更新后分组可能改名、频道可能下架，
 * 严格按 cat+name 匹配会大面积落空（表现为点进「最近观看」空空荡荡）。三级匹配，
 * 最后兜底用历史自身造一行 —— 保证「看过的一定还看得见」。（2026-11-30 修） */
function historyRows() {
  const seen = new Set();
  const out = [];
  state.history.forEach((h) => {
    let a = state.aggregated.find((x) => x.cat === h.cat && x.name === h.name);
    if (!a) a = state.aggregated.find((x) => normName(x.name) === normName(h.name));
    if (!a) a = state.aggregated.find((x) => x.items.some((it) => it.ch.url === h.url));
    if (a) {
      const k = a.cat + '|' + a.name;
      if (seen.has(k)) return;
      seen.add(k);
      out.push(a);
      return;
    }
    const k = 'h|' + h.cat + '|' + h.name;
    if (seen.has(k)) return;
    seen.add(k);
    out.push({
      name: h.name, cat: h.cat || '', logo: '', fallbackLogo: '', fromHistory: true,
      items: [{ src: { id: 'history', name: '历史' },
                ch: { name: h.name, url: h.url, group: h.cat || '', logo: '' } }]
    });
  });
  return out;
}

/* ============================================================
   收藏 / 最近观看
   键用「分组+频道名」而不是 tvg-id —— 订阅刷新后 tvg-id 可能变，名称稳定得多
   ============================================================ */
const FAV_KEY = STORE_KEYS.favs;
const HIS_KEY = STORE_KEYS.history;
const FAV_CAT = '收藏';
const HIS_CAT = '最近观看';

/* 收藏 / 最近观看的持久化（2026-11-30 改造）
 *
 * 原来只存 localStorage：WKWebView 的 data store 不在 App 包内，重装 / 换
 * bundle id / 清缓存都会丢，用户反馈「更新应用就没了」。
 * 现在改为**磁盘文件为权威副本**：
 *   ~/Library/Application Support/top.wusi321.nemo/playlists/user-prefs.json
 *   （Swift 壳时期在 …/IPTVWeb/playlists/，首次启动由 paths.rs 的 adopt_legacy_playlists 只拷不删接管）
 * 这个目录是 App 明确声明的「用户数据」区（contentRoot 走包内前端，只有
 * playlists/ 作为 overlay 可写），版本更新替换的是包内前端，不会碰它。
 * localStorage 降级为缓存：读盘失败（网页版没有原生桥）时仍可正常工作。
 */
const PREFS_FILE = 'user-prefs.json';

function loadPrefs() {
  stateW.favs(store.json(FAV_KEY, []));
  stateW.history(store.json(HIS_KEY, []));
}

/* 落盘：切台会连续触发 recordHistory，用 400ms 节流合并写入
 *
 * 2026-12-12 十四改：**设置项也进这个文件**（v 1 → 2）。用户原话「设置内容要可以保存为
 * 配置文件，更新应用后配置仍然保存」—— 收藏/历史早在 2026-11-30 就改成磁盘为准了
 * （第 71 行那段注释写了原因：WKWebView 的 data store 不在包内，重装/换 bundle id/清缓存都会丢），
 * 但 settings 一直只在 localStorage 里，所以「更新一次就回到默认值」的老问题对它仍然成立。
 * 现在一个文件装三样：favs + history + settings，它就是这个应用的配置文件。
 * ⚠️ 改动 payload 结构必须同时改 syncPrefsFromDisk 的兼容分支，否则老文件（v1，无 settings）
 * 会被判成「文件为准」把设置清空。
 */
let prefsFlushTimer = null;
function configPayload() {
  return {
    v: 2,
    favs: state.favs,
    history: state.history,
    settings: settings,      // 01-settings 的全局对象，键全集见其默认值
    /* 「上一次看的节目」也进配置文件（用户要求「支持自动打开上一次观看的节目」）。
       它本来只在 localStorage 的 nemo-last 里，而 localStorage 是 WKWebView 的
       data store —— 换 bundle id / 清缓存就没了，正好是「更新后还想续播」这个场景。 */
    last: (() => {
      try { return store.json(STORE_KEYS.last, null); } catch (e) { return null; }
    })(),
    updatedAt: Date.now(),
  };
}
function flushPrefsToDisk() {
  if (!nativeBridge) return;   // 网页版没有原生桥，保持 localStorage 单轨
  const payload = JSON.stringify(configPayload(), null, 2);
  nativeBridge.postMessage({ action: 'save', file: PREFS_FILE, content: payload }).catch(() => {});
}

/* 设置变化 → 落盘（同样 400ms 节流：拖侧栏宽度时会连发几十次 settingsChanged）。
 * 订阅放这里而不是 01-settings：那一层不认识原生桥（它加载在 03-bridge 之前），
 * 这个文件本来就是「用户数据的磁盘出口」。 */
let settingsFlushHandle = null;
function scheduleConfigFlush() {
  clearTimeout(settingsFlushHandle);
  settingsFlushHandle = setTimeout(flushPrefsToDisk, 400);
}
if (typeof bus === 'object' && bus && typeof EV === 'object' && EV.settingsChanged) {
  bus.on(EV.settingsChanged, scheduleConfigFlush);
}

function savePrefs() {
  try {
    store.setJson(FAV_KEY, state.favs);
    store.setJson(HIS_KEY, state.history);
  } catch (e) { /* 隐私模式下忽略 */ }
  clearTimeout(prefsFlushTimer);
  prefsFlushTimer = setTimeout(flushPrefsToDisk, 400);
}

/* 启动时把磁盘副本读回来。
 * - 文件不存在（首次运行新版本）→ 把 localStorage 现有内容写过去，完成迁移
 * - 文件存在 → 以文件为准
 * - 文件里某个数组为空、本地非空 → 认定为异常（被清空），保留本地并回写，避免误删收藏
 */
async function syncPrefsFromDisk() {
  if (!nativeBridge) return false;
  let disk = null;
  try {
    const res = await fetch('./playlists/' + PREFS_FILE, { cache: 'no-store' });
    if (res.ok) disk = await res.json();
  } catch (e) { /* 读不到按不存在处理 */ }

  if (!disk) {
    // 首次运行新版本 / 旧文件被删：把内存里的现状写过去，完成迁移（含 settings）
    flushPrefsToDisk();
    return false;
  }

  /* 设置以磁盘为准（2026-12-12 十四改）。只取内存里已经认识的键：文件可能是旧版本写的、
     或用户手工编辑过，多出来的键不往 settings 上挂（那会让 saveSettings 的 patch 里
     漂着一堆陌生字段）。空对象 / 非对象一律当「文件里没有设置」，不动当前设置。 */
  let settingsChangedByDisk = false;
  if (disk.settings && typeof disk.settings === 'object' && !Array.isArray(disk.settings)
      && typeof saveSettings === 'function') {
    const patch = {};
    Object.keys(settings).forEach((k) => {
      if (Object.prototype.hasOwnProperty.call(disk.settings, k)) patch[k] = disk.settings[k];
    });
    const diff = Object.keys(patch).filter((k) => JSON.stringify(patch[k]) !== JSON.stringify(settings[k]));
    if (diff.length) {
      saveSettings(patch);        // 写 localStorage + 广播 → applySettings 重新落地
      settingsChangedByDisk = true;
    }
  }

  const diskFavs = Array.isArray(disk.favs) ? disk.favs : [];
  const diskHist = Array.isArray(disk.history) ? disk.history : [];
  let changed = false;
  let needWriteBack = false;

  if (diskFavs.length || !state.favs.length) {
    if (JSON.stringify(diskFavs) !== JSON.stringify(state.favs)) {
      stateW.favs(diskFavs);
      changed = true;
    }
  } else {
    needWriteBack = true;
  }
  if (diskHist.length || !state.history.length) {
    if (JSON.stringify(diskHist) !== JSON.stringify(state.history)) {
      stateW.history(diskHist);
      changed = true;
    }
  } else {
    needWriteBack = true;
  }

  /* 「上一次看的节目」：本地丢了（重装 / 换 bundle id / 清缓存）才用文件里的补回。
     两边都有时以本地为准 —— 它是**播放事实**，文件那份是上一次落盘时的快照。 */
  if (disk.last && typeof disk.last === 'object' && disk.last.url) {
    let localLast = null;
    try { localLast = store.json(STORE_KEYS.last, null); } catch (e) { localLast = null; }
    if (!localLast || !localLast.url) {
      try { store.setJson(STORE_KEYS.last, disk.last); changed = true; } catch (e) {}
    }
  }

  // 文件里没有 settings（旧版本写的 v1 文件）→ 把当前设置补写进去，下次就能带回来
  if (!disk.settings) needWriteBack = true;
  if (needWriteBack) flushPrefsToDisk();

  if (changed) {
    try {
      store.setJson(FAV_KEY, state.favs);
      store.setJson(HIS_KEY, state.history);
    } catch (e) {}
    bus.emit(EV.prefsChanged, { from: 'disk' });
  }
  return changed || settingsChangedByDisk;
}
const favKeyOf = (cat, name) => cat + '::' + name;
const isFav = (cat, name) => state.favs.includes(favKeyOf(cat, name));

function toggleFav(cat, name) {
  const k = favKeyOf(cat, name);
  const i = state.favs.indexOf(k);
  if (i >= 0) state.favs.splice(i, 1); else state.favs.push(k);
  savePrefs();
  bus.emit(EV.prefsChanged, { from: 'toggle-fav' });
}

function recordHistory(cat, name, url) {
  stateW.history(state.history.filter((h) => !(h.cat === cat && h.name === name)));
  state.history.unshift({ cat, name, url, ts: Date.now() });
  if (state.history.length > 30) state.history.length = 30;
  savePrefs();
}
