'use strict';
/* ---------- 播放源管理（设置 → 播放源） ----------
 *
 * 内置源来自 sources.json，只能启用/停用（文件随包发布、装完就是只读）；
 * 自定义源可增删，元数据存 playlists/sources-local.json，清单内容存 playlists/custom-<id>.m3u。
 *
 * 注意：这里不能用 confirm()。macOS 侧没有实现 WKUIDelegate 的 runJavaScriptConfirmPanel，
 * 未实现的 JS 弹窗在 WKWebView 里直接静默返回 false——删源按钮会「点了没反应」。
 * 所以删除做成两次点击确认（第一次变成「确认删除」，3 秒后自己收回）。
 *
 * 2026-12-08 拆分：收藏/历史 → 32-prefs-domain.js，EPG → 33-epg-domain.js，
 * 回看 → 34-catchup-domain.js。本文件只留「源」这一件事，
 * 仍然是 domain 层：不取 DOM、不弹提示、不调 render*（唯一例外是 probeOne 的离屏 video）。 */

function makeSourceId() {
  return 'c-' + Date.now().toString(36) + Math.random().toString(36).slice(2, 6);
}

/* 统一取清单文本：App 走原生桥（ATS 放行、无跨域限制），网页/PWA 只能 fetch */
async function fetchPlaylistText(url) {
  if (nativeBridge) {
    const dl = await nativeBridge.postMessage({ action: 'download', urls: [url] });
    const t = dl && dl.texts && dl.texts[url];
    if (t) return t;
    const err = (dl && dl.errors && dl.errors[url]) || '没有返回内容';
    throw new Error(err);
  }
  const res = await fetch(url, { cache: 'no-store' });
  if (!res.ok) throw new Error('HTTP ' + res.status);
  return await res.text();
}

/* 源变更后统一走这里：聚合缓存作废 → 重算 → 分类行/频道列表/源列表一起重画 */
function refreshAfterSourceChange() {
  aggLoaded = false;
  return loadAllSources().then(() => {
    // 重画是 UI 的职责，这里只广播「清单已变」，由 31-sources-ui.js 订阅后重画
    bus.emit(EV.sourcesReloaded, { reason: 'source-change' });
  });
}

async function toggleSource(s) {
  s.enabled = s.enabled === false;   // 取反
  if (s.builtin) builtinEnabled[s.id] = s.enabled;   // 内置源只能记覆盖值（sources.json 只读）
  await saveLocalSources(state.sources.filter((x) => !x.builtin));
  await refreshAfterSourceChange();
}

/* 下载并落盘一个源的清单，返回频道数。添加和编辑共用这一条路径 */
async function writePlaylist(source, url) {
  const raw = await fetchPlaylistText(url);
  const channels = parseM3U(raw);
  if (!channels.length) throw new Error('这个链接解析不出频道，确认给的是 m3u / m3u8 清单');

  // 添加/编辑时不逐个实测：一个源几十上百条，<video> 试播要几分钟。
  // 原文先落盘，用户想筛掉死链可以点「设置 → 更新播放源」，那条链路会做实测。
  if (nativeBridge) {
    await nativeBridge.postMessage({ action: 'save', file: source.file, content: raw });
  } else {
    const ov = readPlaylistOverrides();
    ov[source.id] = raw;
    store.setJson(PLAYLIST_OVERRIDES_KEY, ov);
  }
  return channels.length;
}

async function addCustomSource(name, url) {
  const id = makeSourceId();
  const source = {
    id, name, type: 'custom', builtin: false, enabled: true,
    file: 'playlists/custom-' + id + '.m3u', url, addedAt: Date.now()
  };
  const count = await writePlaylist(source, url);
  source.channelCount = count;
  state.sources.push(source);
  await saveLocalSources(state.sources.filter((x) => !x.builtin));
  await refreshAfterSourceChange();
  return count;
}

/* 编辑自定义源：改名、换链接。链接变了就重新下载清单，没变只改元数据 */
async function updateCustomSource(source, name, url) {
  const urlChanged = url !== source.url;
  let count = source.channelCount;
  if (urlChanged) {
    count = await writePlaylist(source, url);
    // 网页版的旧覆盖快照按 id 存，直接覆盖即可；App 侧是同一个文件名，覆盖写
  }
  source.name = name;
  source.url = url;
  source.channelCount = count;
  await saveLocalSources(state.sources.filter((x) => !x.builtin));
  await refreshAfterSourceChange();
  return { count, urlChanged };
}

async function removeCustomSource(s) {
  stateW.sources(state.sources.filter((x) => x.id !== s.id));
  const ov = readPlaylistOverrides();
  if (ov[s.id]) { delete ov[s.id]; store.setJson(PLAYLIST_OVERRIDES_KEY, ov); }
  await saveLocalSources(state.sources.filter((x) => !x.builtin));
  await refreshAfterSourceChange();
  // 清单文件不删：App 侧没有 delete 通道，playlists/custom-*.m3u 留着也占不了多少空间，
  // 而且同名重加还能直接复用
  bus.emit(EV.uiToast, { text: '已删除源「' + s.name + '」' });
}

/* 恢复上次频道：记住 源 + 频道URL，启动后静默重放（回看中记原直播线路 liveUrl） */
function rememberChannel() {
  if (!state.current || !state.activeSource) return;
  store.setJson(STORE_KEYS.last, {
    src: state.activeSource.id, url: state.current.liveUrl || state.current.url,
  });
}

async function restoreLastChannel() {
  if (!settings.resume) return false;
  let last = null;
  last = store.json(STORE_KEYS.last, null);
  if (!last || !last.url) return false;

  // 频道视图：直接在聚合表里找这条直链，播放
  // 在聚合表里按直链找回上次播放的频道
  if (!aggLoaded) await loadAllSources();
  for (const a of state.aggregated) {
    const it = a.items.find((x) => x.ch.url === last.url);
    if (it) {
      // 源域只管「找到这条频道」，开播是播放层的事（播放层订阅 playRequested）
      bus.emit(EV.playRequested, { ch: it.ch, src: it.src });
      return true;
    }
  }
  return false;
}

/* 内置源远程更新失败时的回落计数（2026-12-01）：
 * 读随包清单（App 内即包内文件，经本地静态服务下发），解析出频道数；
 * 非内置源或清单不可读返回 0，调用方继续走失败文案 */
async function builtinFallbackCount(src) {
  if (!src || !src.builtin || !src.file) return 0;
  try {
    const res = await fetch('./' + src.file, { cache: 'no-store' });
    if (!res.ok) return 0;
    return parseM3U(await res.text()).length;
  } catch (e) { return 0; }
}

async function runUpdate(remote, st) {
  st.textContent = '下载列表…';
  const dl = await nativeBridge.postMessage({
    action: 'download',
    urls: remote.map((s) => s.url)
  });
  const texts = (dl && dl.texts) || {};
  const errs = (dl && dl.errors) || {};

  const parts = [];
  for (const src of remote) {
    const raw = texts[src.url];
    if (!raw) {
      // 内置源兜底（2026-12-01）：远程清单还没上线/下载失败时回落随包清单，
      // 不落盘（内容与包内一致，写了也是白写），别让按钮报吓人的 404
      const n = await builtinFallbackCount(src);
      if (n) { parts.push(src.name + ' ' + n + ' 条（随包清单，远程暂未上线）'); continue; }
      parts.push(src.name + ' 失败：' + (errs[src.url] || '没有内容'));
      continue;
    }
    const channels = parseM3U(raw);
    if (!channels.length) {
      parts.push(src.name + ' 失败：解析不出频道');
      continue;
    }

    // trusted 源（服务端已逐条抓帧验过）直接采用原文，跳过客户端实测：
    // 组播 http 源在 WebKit 里首帧慢，7 秒超时会误杀好链路
    let m3u = raw;
    if (!src.trusted) {
      const kept = await probeChannels(channels, (done, total) => {
        st.textContent =
          '正在实测 ' + src.name + '：' + done + '/' + total + '（点开就能播的才留下）';
      });
      m3u = buildM3U(kept, src.name);
      parts.push(src.name + ' ' + channels.length + ' → ' + kept.length + ' 条');
    } else {
      parts.push(src.name + ' ' + channels.length + ' 条（服务端已验，跳过实测）');
    }

    await nativeBridge.postMessage({ action: 'save', file: src.file, content: m3u });
  }
  st.textContent = parts.join('｜');
}

/* ---------- 启动静默同步：服务端精选源（self）----------
 *
 * 背景（2026-11-24）：服务端补了 CCTV-5/5+/6，但 App 内置清单是打包快照，
 * 用户在 App 里点「更新源」也拉不到自建源（当时没有 url、被 local 过滤掉），
 * 结果「源更新了，界面看不到」。现在自建源带 url + sync，启动时静默比对
 * 服务端清单，内容不一致就落盘重绘，不再依赖重新打包。
 */
async function syncTrustedSources() {
  if (!nativeBridge) return false;
  const targets = enabledSources().filter((s) => s.sync && s.url && s.trusted);
  if (!targets.length) return false;

  let changed = 0;
  let lastCount = 0;
  let lastName = '';
  for (const src of targets) {
    try {
      const cur = await fetch('./' + src.file, { cache: 'no-store' })
        .then((r) => (r.ok ? r.text() : ''))
        .catch(() => '');
      const dl = await nativeBridge.postMessage({ action: 'download', urls: [src.url] });
      const raw = dl && dl.texts && dl.texts[src.url];
      if (!raw) continue;
      if (samePlaylist(cur, raw)) continue;
      await nativeBridge.postMessage({ action: 'save', file: src.file, content: raw });
      changed += 1;
      lastCount = parseM3U(raw).length;
      lastName = src.name;
    } catch (e) {
      /* 静默失败：没网/服务端异常都不能影响启动 */
    }
  }
  if (!changed) return false;

  bus.emit(EV.uiToast, { text: lastName + '源已同步最新清单：' + lastCount + ' 条' });
  aggLoaded = false;
  await loadAllSources();
  bus.emit(EV.sourcesReloaded, { reason: 'trusted-sync' });
  return true;
}

/* 两份 m3u 的「频道集合」是否一致（忽略注释行、顺序、时间戳） */
function samePlaylist(a, b) {
  const key = (text) =>
    parseM3U(text)
      .map((c) => c.name + '|' + c.url)
      .sort()
      .join('\n');
  return key(a) === key(b);
}

/* ---------- 网页/PWA 的更新源：无原生桥，fetch + <video> 实测 + 存 localStorage ---------- */
/* 保存的列表按设备隔离（本机浏览器专用），加载时覆盖服务器上的 playlists 文件 */

async function runUpdateWeb(remote, st) {
  const overrides = readPlaylistOverrides();
  const parts = [];
  for (const src of remote) {
    st.textContent = '下载 ' + src.name + '…';
    let raw = '';
    let errMsg = '';
    try {
      const res = await fetch(src.url, { cache: 'no-store' });
      raw = res.ok ? await res.text() : '';
      if (!raw) errMsg = 'HTTP ' + res.status;
    } catch (e) {
      errMsg = '下载被拒（跨域/网络）';
    }
    // 内置源兜底（2026-12-01）：远程未上线时回落随包清单，不写 override
    if (!raw && errMsg) {
      const n = await builtinFallbackCount(src);
      if (n) { parts.push(src.name + ' ' + n + ' 条（随包清单，远程暂未上线）'); continue; }
    }
    if (!raw) { parts.push(src.name + ' 失败：' + errMsg); continue; }

    const channels = parseM3U(raw);
    if (!channels.length) {
      parts.push(src.name + ' 失败：解析不出频道');
      continue;
    }

    if (src.trusted) {
      overrides[src.id] = raw;
      parts.push(src.name + ' ' + channels.length + ' 条（服务端已验，跳过实测）');
    } else {
      const kept = await probeChannels(channels, (done, total) => {
        st.textContent =
          '正在实测 ' + src.name + '：' + done + '/' + total + '（点开就能播的才留下）';
      });
      overrides[src.id] = buildM3U(kept, src.name);
      parts.push(src.name + ' ' + channels.length + ' → ' + kept.length + ' 条');
    }
    try {
      store.setJson(PLAYLIST_OVERRIDES_KEY, overrides);
    } catch (e) {
      throw new Error('本地存储空间不足，无法保存更新结果');
    }
  }
  st.textContent = parts.join('｜');
}

/* 在真实播放器里逐个试播，返回能出画面的频道 */
function probeChannels(channels, onProgress) {
  const CONC = 8;
  const TMO = 7000;
  return new Promise((resolve) => {
    const kept = [];
    let next = 0;
    let live = 0;
    let done = 0;

    const pump = () => {
      while (live < CONC && next < channels.length) {
        const ch = channels[next++];
        live += 1;
        probeOne(ch, TMO).then((ok) => {
          if (ok) kept.push(ch);
          live -= 1;
          done += 1;
          if (onProgress) onProgress(done, channels.length);
          if (done === channels.length) resolve(kept);
          else pump();
        });
      }
    };
    pump();
  });
}

function probeOne(ch, timeout) {
  return new Promise((resolve) => {
    const v = document.createElement('video');
    v.muted = true;
    v.playsInline = true;
    v.preload = 'auto';
    let fin = false;
    const finish = (ok) => {
      if (fin) return;
      fin = true;
      try {
        v.pause();
        v.removeAttribute('src');
        v.load();
      } catch (e) {}
      resolve(ok);
    };
    v.addEventListener('playing', () => finish(v.videoWidth > 0));
    v.addEventListener('loadeddata', () => {
      if (v.videoWidth > 0) finish(true);
    });
    v.addEventListener('error', () => finish(false));
    setTimeout(() => finish(v.videoWidth > 0), timeout);
    v.src = ch.url;
    v.load();
    v.play().catch(() => {});
  });
}

/* 把频道数组还原成 m3u，保留台标和分组 */
function buildM3U(channels, sourceName) {
  const seen = new Set();
  const lines = ['#EXTM3U'];
  const stamp = new Date().toISOString().slice(0, 16).replace('T', ' ');
  lines.push('# updated ' + stamp + ' · ' + sourceName + ' · 实测可播 ' + channels.length + ' 条');
  for (const c of channels) {
    if (seen.has(c.url)) continue;
    seen.add(c.url);
    const attrs = ['tvg-name="' + (c.name || '') + '"'];
    if (c.logo) attrs.push('tvg-logo="' + c.logo + '"');
    if (c.group) attrs.push('group-title="' + c.group + '"');
    lines.push('#EXTINF:-1 ' + attrs.join(' ') + ',' + (c.name || ''));
    lines.push(c.url);
  }
  return lines.join('\n') + '\n';
}

/* ---------- 载入播放列表 ---------- */
/* 原先这里有一个 selectSource(src)：按源单独读清单、单独渲染分组。
 * 2026-11-30 播放源视图移除后，侧边栏只走跨源聚合（loadAllSources + renderGroups），
 * 这个函数的产物 state.channels / state.groups 已经没人读了 —— 保留它只会让
 * 「更新源之后界面不刷新」这类 bug 反复出现，故删除。 */
