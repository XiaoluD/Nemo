'use strict';
/* ---------- 源加载：内置源 / 本地源 / 跨源聚合 ----------
 *
 * 2026-12-08 从 00-core.js（667 行、58 个顶层声明、7 类职责）按「谁在用」拆出。
 * 分组依据是组间引用关系，不是行数：
 *   core-ui (state/UI原语) ← settings ← channels ← bridge ← playurl ← sources
 * 组间共 6 条边、0 对双向，拆完文件级仍是 DAG。
 *
 * ⚠️ 加载顺序看 web/index.html，不以文件名的数字为准：
 *   00-store → 05-bus → 00-core → 01-settings → 02-channels → 03-bridge → 04-playurl → 06-sources
 * 源加载：内置源 / 本地源 / 跨源聚合 这一层只依赖它前面的那些。
 */
/* 参与聚合的源：enabled !== false。停用的源保留配置但完全不读文件 */
function enabledSources() {
  return state.sources.filter((s) => s && s.file && s.enabled !== false);
}

/* 聚合顺序 ≠ 列表展示顺序：自定义源排前面，让用户自己定义的分类优先出现 */
function sourcesForAgg() {
  return enabledSources().slice()
    .sort((a, b) => (a.builtin ? 1 : 0) - (b.builtin ? 1 : 0));
}

/* 读自定义源：App 优先读盘（macOS 走 overlay 目录、Win 读 web/playlists/），
   读不到再退回 localStorage；网页/PWA 只有 localStorage。
   返回 { list, builtinEnabled }——后者是内置源的启用开关覆盖值。 */
async function loadLocalSources() {
  let raw = '';
  if (nativeBridge) {
    try {
      const r = await fetch('./' + LOCAL_SRC_FILE, { cache: 'no-store' });
      if (r.ok) raw = (await r.text()).trim();
    } catch (e) { /* 首次运行文件还不存在，正常 */ }
  }
  if (!raw) {
    raw = store.str(LOCAL_SRC_KEY);
  }
  if (!raw) return { list: [], builtinEnabled: {} };
  let cfg = null;
  try { cfg = JSON.parse(raw); } catch (e) { return { list: [], builtinEnabled: {} }; }
  const list = (Array.isArray(cfg && cfg.sources) ? cfg.sources : [])
    .filter((s) => s && !s.removed && s.file)
    .map((s) => Object.assign({}, s, { type: 'custom', builtin: false, enabled: s.enabled !== false }));
  const be = (cfg && cfg.builtinEnabled && typeof cfg.builtinEnabled === 'object') ? cfg.builtinEnabled : {};
  return { list, builtinEnabled: be };
}

/* 写自定义源：App 落盘 + localStorage 双写（localStorage 兼作读盘失败时的缓存）。
   清单内容不在这里，另存 playlists/custom-<id>.m3u。 */
async function saveLocalSources(list) {
  const payload = {
    updated: new Date().toISOString().slice(0, 10),
    note: '用户自定义播放源。清单文件是同目录的 custom-<id>.m3u。删源只移除这里的条目，清单文件保留（同名重加可复用）。builtinEnabled 存内置源（sources.json 里的源）的启用开关覆盖值。',
    builtinEnabled: builtinEnabled,
    sources: list.map((s) => ({
      id: s.id, name: s.name, type: 'custom', file: s.file,
      url: s.url, enabled: s.enabled !== false, addedAt: s.addedAt
    }))
  };
  const json = JSON.stringify(payload, null, 2);
  store.set(LOCAL_SRC_KEY, json);
  if (nativeBridge) {
    await nativeBridge.postMessage({ action: 'save', file: LOCAL_SRC_FILE, content: json });
  }
}

/* 把所有源的 m3u 一次性拉下来聚合成频道列表（频道视图数据底座） */
/* 单飞保护（2026-12-08 修）。
 * 启动期 renderView() 里的 loadAllSources() 是**未 await** 的 fire-and-forget，
 * 紧接着 initApp 又 `await restoreLastChannel()`，而后者看到 aggLoaded 还是 false
 * 会再调一次。原先只有 aggLoaded 布尔守卫，可它在函数**末尾**才置位——
 * 两次调用因此都能穿过守卫，首屏并发抓取全部源清单两遍（5k+ 行解析 ×2、
 * 网络请求 ×2，还会互相覆盖 state）。改成缓存进行中的 promise。 */
let aggLoading = null;

function loadAllSources() {
  if (aggLoaded) return Promise.resolve();
  if (aggLoading) return aggLoading;
  aggLoading = loadAllSourcesOnce().finally(() => { aggLoading = null; });
  return aggLoading;
}

async function loadAllSourcesOnce() {
  bus.emit(EV.uiCount, { text: '聚合所有源…' });
  const results = await Promise.all(sourcesForAgg().map(async (s) => {
    const meta = { tvgUrl: '', catchup: '', catchupSource: '' };
    try {
      // 网页/PWA 的「更新源」结果存本地：优先用本机最新实测列表，覆盖服务器文件
      const override = readPlaylistOverrides()[s.id];
      if (override) return { src: s, channels: parseM3U(override, meta), meta };
      const res = await fetch('./' + s.file, { cache: 'no-store' });
      if (!res.ok) return { src: s, channels: [], meta };
      return { src: s, channels: parseM3U(await res.text(), meta), meta };
    } catch (e) {
      return { src: s, channels: [], meta };
    }
  }));

  // 清单头元数据（EPG 地址、回看模板）取第一个有内容的源
  stateW.playlistMeta({ tvgUrl: '', catchup: '', catchupSource: '' });
  for (const r of results) {
    if (r.meta && (r.meta.tvgUrl || r.meta.catchupSource)) { stateW.playlistMeta(r.meta); break; }
  }
  // EPG 地址收集：所有启用源清单头的 x-tvg-url 去重。清单头惯例允许一个
  // x-tvg-url 里空格分隔多个地址（XMLTV 多源），这里统一拆开。
  // 单源 EPG 只覆盖自家频道池，只拉第一个源的 EPG 会导致其他分类大面积"没节目单"
  // ——loadEpg 会合并全部源（2026-12-02 实测：fanmingming 26 频道今天 0 条 + CCTV1
  // 4h 空档；老张 EPG 全覆盖且 CCTV1 连续；112114 527 频道，三源互补）
  stateW.epgUrls([...new Set(results
    .flatMap((r) => (r.meta && r.meta.tvgUrl ? r.meta.tvgUrl.split(/\s+/) : []))
    .map((u) => u.trim())
    .filter(Boolean))]);

  // 按频道名去重聚合（2026-12-01 用户明确要求）：同一条频道名只出**一行**，
  // 不同源/不同地址的线路全部挂进该行的 items —— 播放页「换线路」和失败自动
  // 换线（按 normName 跨 entry 收集候选）对合并后的结构完全兼容。
  // 注意：这会改变 11-24 的「一比一逐行对应」决策——那是为与 Excel 核对源清
  // 单服务的临时形态，用户现在要的是干净的按名去重视图。
  const totalLines = results.reduce((n, r) => n + r.channels.length, 0);
  const byName = new Map();
  for (const { src, channels } of results) {
    src.channelCount = channels.length;   // 源管理面板显示源内线路数（#EXTINF 行数），与去重后的频道数无关
    for (const ch of channels) {
      const k = normName(ch.name);
      if (!k) continue;
      let a = byName.get(k);
      if (!a) {
        a = {
          name: ch.name, logo: ch.logo || '', fallbackLogo: '',
          cat: (ch.group || '').trim() || classifyChannel(ch.name, ch.group),
          items: [],
        };
        byName.set(k, a);
      }
      a.items.push({ src, ch });
    }
  }
  stateW.aggregated([...byName.values()]);
  console.info('[聚合] 按频道名去重：' + totalLines + ' 行 → ' + state.aggregated.length + ' 个频道');

  // CCTV 系列统一换成高清台标（fanmingming/live 图床，640×360 透明底）；失败回退源 logo
  for (const a of state.aggregated) {
    const hi = premiumLogo(a.name);
    if (hi) {
      a.fallbackLogo = a.logo;
      a.logo = hi;
    }
  }

  // 台标本地化（2026-12-15）：内置清单频道的台标共 92 张（21 央视/CGTN/CETV1 + 4 个剧场/国学 + 33 省级卫视
  // + 34 地方台；CGTN 系 6 条共用 CGTN.png）已全部随包在 web/logo/tv/ 与 web/logo/ink/（各 92 个文件）。
  // 远程 jsdelivr 会 301 去 GitHub raw，在
  // WKWebView 里几乎必挂 —— 卫视整列没图标就是这个原因（央视是被上面 premiumLogo 改写
  // 成 raw 直连才侥幸有图）。这里把聚合结果里的远程地址统一改写成随包相对路径：
  // 白名单与映射在 web-next/src/lib/ink.js（经 b-sidebar.js 挂到 window.ktLocalLogo）。
  // 侧栏、网格、节目指南三处读的都是这份数据，一处改写三处生效；浅色主题的墨色版由
  // logoSrc（Vue 侧）/ window.ktLogoSrc（老 JS 侧）在渲染期按主题换。
  if (typeof ktLocalLogo === 'function') {
    for (const a of state.aggregated) {
      // ① URL 认得出是随包 92 张之一（fanmingming `/tv/<名>.png` 形态；CCTV 经 premiumLogo 改写后即此）
      const uLoc = a.logo && ktLocalLogo(a.logo);
      if (uLoc) {
        a.logo = uLoc;
        const fb = a.fallbackLogo && ktLocalLogo(a.fallbackLogo);
        if (fb) a.fallbackLogo = fb;
        continue;
      }
      // ② URL 认不出（界面自定义源的 logo-pack/<名>@light.png、logo-cache/<hash>.png?v=… 等）
      //    → 按频道名落回随包台标（ktLocalLogoForName 会去掉 4K/高清 后缀再查白名单）。
      //    这是「卫视整列没图标」的主因：那些行全来自 WUSI321 源的哈希文件名图床，
      //    且该主机本机 TLS 握手就失败，远程地址永远拉不到。
      const nLoc = typeof ktLocalLogoForName === 'function' ? ktLocalLogoForName(a.name) : '';
      if (nLoc) {
        a.logo = nLoc;
        a.fallbackLogo = '';   // 原远程地址已证实不可达，留着只会让 onError 白跳一次
      }
    }
  }

  // 自定义源产出的分类单独记一份：分类行排序时它们优先（避免每次渲染都重扫 items）
  stateW.customCats(new Set());
  for (const { src, channels } of results) {
    if (src.builtin) continue;
    for (const ch of channels) {
      const c = (ch.group || '').trim() || classifyChannel(ch.name, ch.group);
      if (c) state.customCats.add(c);
    }
  }

  // 排序：按清单原生分组出现顺序（自定义源在前、内置源在后，见 sourcesForAgg），
  // 组内保持源 m3u 原生条序。央视频这一组例外，紧随其后按台号重排。
  const groupOrder = [...new Set(state.aggregated.map((a) => a.cat))];
  state.aggregated.sort((a, b) => groupOrder.indexOf(a.cat) - groupOrder.indexOf(b.cat));

  // 央视频组内按台号 1→17 排：清单里的顺序跟随上游，不保证是台号序
  const idx = [];
  state.aggregated.forEach((a, i) => { if (a.cat === CNY_CAT) idx.push(i); });
  if (idx.length > 1) {
    const block = idx.map((i) => state.aggregated[i])
      .sort((x, y) => cctvRank(x.name) - cctvRank(y.name));
    idx.forEach((i, k) => { state.aggregated[i] = block[k]; });
  }

  aggLoaded = true;
}

