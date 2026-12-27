'use strict';
/* ---------- 回看：模板推导与可用性探测（2026-12-08 从 30-sources-domain.js 拆出） ----------
 * 回看地址不是标准，各源用 {start}/{end} 之类的占位符拼。这里只做推导与探测，
 * 真正播放仍走 40-playback。探测结果缓存 7 天（存储键 catchupProbe）。
 * domain 层约定不变：不取 DOM、不弹提示、不调 render*。 */
/* 把"当前节目 + 进度条"填进一个频道行（btn._row 由 buildRow 挂上）。
   无命中回退显示分类；节目搜索命中行（override）不被覆盖 */
/* 分钟级刷新：30s 一轮（够准、够省）。只更新已有 DOM 的行，不重建列表；
   EPG 晚到（boot 异步预载）后下一轮自动补上；跨节目边界自动换节目名与进度 */
function catchupTemplate() {
  const t = state.playlistMeta && state.playlistMeta.catchupSource;
  return t || '?playbackbegin=${(b)yyyyMMddHHmmss}&playbackend=${(e)yyyyMMddHHmmss}';
}
function catchupUrl(ch, start, stop) {
  return ch.url + catchupTemplate()
    .replace(/\$\{\(b\)[^}]*\}/g, stamp(start))
    .replace(/\$\{\(e\)[^}]*\}/g, stamp(stop));
}
/* 频道级 catchup="none" 优先；否则看清单头是否声明了 append 回看 */
function channelSupportsCatchup(ch) {
  if (ch && ch.catchup) return ch.catchup !== 'none';
  return (state.playlistMeta && state.playlistMeta.catchup) === 'append';
}

/* ---------- 央视频 7 天回看（2026-12-27） ----------
 * 央视频投屏 worker（web/cast/worker.py）的 /cast/<台>.m3u8 接 ?playbacktime=<起>&playbackend=<止>
 * 就能回看过去 7 天：worker 向 bkliveinfo 换时移地址，再把分片序号外推拼成整档节目的 VOD 清单。
 * 只列实测可回看的 17 台——CCTV11/12/13 与 CGTN 六套被版权方拦（iretcode 12），不进名单；
 * CCTV10 偶发时段限制，由 worker 返回中文原因、播放层预检时直接提示。
 * 回看只在 App 内嵌内核（hasEmbeddedPlayer）下可用：网页版没有 /cast 本地 worker。 */
const YSP_CATCHUP_SLUGS = new Set([
  'cctv1', 'cctv2', 'cctv3', 'cctv4', 'cctv5', 'cctv5p', 'cctv7', 'cctv8', 'cctv9', 'cctv10',
  'cctv14', 'cctv15', 'cctv16', 'cctv17', 'cctv4k', 'cctv164k', 'cctv8k',
]);

/* 频道 → 央视频回看台号（不能回看返回空串）：
 *   ① 当前线路就是 /cast/<台>.m3u8；② 同频道聚合里的投屏线路（/ysp/ 中继或直连源在播时也能回看）；
 *   ③ 按台名兜底（CCTV1综合 / CCTV5+体育赛事 / CCTV4K…）。 */
function yspCatchupSlug(ch) {
  if (!ch || typeof hasEmbeddedPlayer === 'undefined' || !hasEmbeddedPlayer) return '';
  const castSlug = (u) => {
    const m = /^\/cast\/([a-z0-9]+)\.m3u8$/i.exec(String(u || '').split('?')[0]);
    return m && YSP_CATCHUP_SLUGS.has(m[1]) ? m[1] : '';
  };
  const direct = castSlug(ch.url);
  if (direct) return direct;
  const entry = (state.aggregated || []).find((a) => normName(a.name) === normName(ch.name));
  if (entry) {
    for (const it of entry.items || []) {
      const slug = it && it.ch && castSlug(it.ch.url);
      if (slug) return slug;
    }
  }
  const alias = epgAlias(ch.tvgId || ch.name) || epgAlias(ch.name);
  const slug = alias === 'cctv5+' ? 'cctv5p' : alias;
  return YSP_CATCHUP_SLUGS.has(slug) ? slug : '';
}

/* 回看能力探测：清单头声明 append 不代表回放端真支持。
 * 实测 akira relay 会忽略 playbackbegin/playseek，直接回直播清单 —— 用一次请求验证：
 * 返回清单首片时间贴近请求起点（±3 分钟）才算真回看，结果缓存 24 小时 */
const CATCHUP_PROBE_KEY = STORE_KEYS.catchupProbe;
let catchupProbe = null;

async function probeCatchup(ch) {
  try {
    const c = store.json(CATCHUP_PROBE_KEY, null);
    if (c && typeof c.ok === 'boolean' && Date.now() - c.at < 24 * 3600 * 1000) return c.ok;
  } catch (e) { /* 忽略 */ }
  const start = Date.now() - 10 * 60 * 1000;
  const stop = start + 5 * 60 * 1000;
  let ok = false;
  try {
    const res = await fetch(catchupUrl(ch, start, stop), { cache: 'no-store' });
    if (res.ok) {
      const txt = await res.text();
      const m = /#EXT-X-PROGRAM-DATE-TIME:(\d{4})-(\d{2})-(\d{2})T(\d{2}):(\d{2}):(\d{2})/.exec(txt);
      if (m) {
        const t = new Date(+m[1], +m[2] - 1, +m[3], +m[4], +m[5], +m[6]).getTime();
        ok = Math.abs(t - start) < 3 * 60 * 1000;
      }
    }
  } catch (e) { ok = false; }
  store.setJson(CATCHUP_PROBE_KEY, { ok, at: Date.now() });
  return ok;
}

async function catchupSupported(ch) {
  // 央视频回看由内置 worker 保证（名单内的台 7 天可用），不走通用探测
  if (yspCatchupSlug(ch)) return true;
  if (!channelSupportsCatchup(ch)) return false;
  if (catchupProbe !== null) return catchupProbe;
  catchupProbe = await probeCatchup(ch);
  return catchupProbe;
}

/* 同步版回看判定（节目指南网格渲染用，不能 await 探测）：
 * 央视频名单台直接算可回看；其余源看清单声明 + 已探测缓存（未探测过不算） */
function catchupReplayable(ch) {
  if (yspCatchupSlug(ch)) return true;
  if (!channelSupportsCatchup(ch)) return false;
  return catchupProbe === true;
}

/* 快捷操作小图标（内联 SVG，currentColor 随块配色） */
/* 全天横向时间轴（节目单主视图，纯横轴）：当天 0–24h 一条轴，8px/分钟，
   块内两行（时段 + 标题），正在播带红徽标与进度条；
   now/next 块右上角预约/录制快捷图标（hover 显现，点击直接执行）；
   块主体点击：past=回看、now=切台看这个台、next=预约 */
/* 节目单面板开关：默认收合，展开状态记在本机 */
