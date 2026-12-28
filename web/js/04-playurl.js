'use strict';
/* ---------- 台标 + 默认线路 + 播放地址解析 ----------
 *
 * 2026-12-08 从 00-core.js（667 行、58 个顶层声明、7 类职责）按「谁在用」拆出。
 * 分组依据是组间引用关系，不是行数：
 *   core-ui (state/UI原语) ← settings ← channels ← bridge ← playurl ← sources
 * 组间共 6 条边、0 对双向，拆完文件级仍是 DAG。
 *
 * ⚠️ 加载顺序看 web/index.html，不以文件名的数字为准：
 *   00-store → 05-bus → 00-core → 01-settings → 02-channels → 03-bridge → 04-playurl → 06-sources
 * 台标 + 默认线路 + 播放地址解析 这一层只依赖它前面的那些。
 */
/* 高清台标映射：CCTV-1..17 / CCTV5+ / CGTN 系列（fanmingming/live 仓库）。
 *
 * 基地址 2026-12-15 从 `https://fastly.jsdelivr.net/gh/fanmingming/live@master/tv/`
 * 换成 raw.githubusercontent 直连。原因是实测出来的：
 *
 *   $ curl -sI https://fastly.jsdelivr.net/gh/fanmingming/live@master/tv/CCTV1.png
 *   HTTP/2 301
 *   location: https://raw.githubusercontent.com/fanmingming/live/master/tv/CCTV1.png
 *
 * 也就是说那个「镜像」并不出图，它只是发一个 301 把请求转回 GitHub —— 每张台标
 * 都要多一跳，而 `raw.githubusercontent.com` 在部分网络下正是被拦得最狠的一个域。
 * 直连反而少一跳、少一次可能失败的重定向（本机实测 200 / 1.29s / 10923 字节）。
 * 另两个候选测过但不取：`cdn.jsdelivr.net` 直接超时（code=000 / 4.9s）；
 * `gcore.jsdelivr.net` 能出图但要 7.0s，台标这种一眼要看到的东西等不起。
 *
 * ⚠️ 暗色主题下侧栏**直接用这个地址**（见 web-next/src/lib/ink.js 的 logoSrc：
 * 暗色底上白字台标才是对的，所以不走随包的 ink 版）。这条线一断，暗色主题下
 * 整列台标会同时变空白 —— 2026-12-15 用户报的「其他频道图标都没了」就是这个
 * 现象（浅色主题走 ./logo/ink/ 不受影响，那批实测 30/30 全部 loaded）。
 * 所以这个地址是**暗色主题的命门**，不要再随便换成"看着更短"的镜像域名。 */
const PREMIUM_LOGO_BASE = 'https://raw.githubusercontent.com/fanmingming/live/master/tv/';
function premiumLogo(name) {
  const n = String(name || '').toUpperCase().replace(/[\s-]/g, '');
  const m = /^CCTV(\d{1,2})(\+?)(?![A-Za-z0-9])/.exec(n);   // 负向断言：CCTV4K超高清 不误配 CCTV4 台标
  if (m) return PREMIUM_LOGO_BASE + 'CCTV' + m[1] + encodeURIComponent(m[2]) + '.png';
  if (/^CGTN/.test(n)) {
    if (/^CGTNDOC/.test(n)) return PREMIUM_LOGO_BASE + 'CGTNDOC.png';
    return PREMIUM_LOGO_BASE + 'CGTN.png';
  }
  return '';
}

/* 聚合频道默认线路：优先「默认」源（sources.json 里 default:true 的那条，现在是央视源），
   其次按 sources.json 顺序取第一个。
   浏览器/PWA 没有播放内核，<video> 解不了 FLV 直播流——默认线路优先挑 HLS/MP4 */
function pickDefaultItem(agg) {
  const enabled = agg.items.filter((it) => it.src.enabled !== false);
  let pool = enabled.length ? enabled : agg.items;
  // 浏览器播放（无内嵌内核）先把 App 专属线路挑出去：投屏 /cast/ 是内置 worker 路由、
  // 央视频 /ysp/ 是本地中继路由（网页版要配远程中继地址才有映射），喂给 <video> 必挂。
  if (!hasEmbeddedPlayer) {
    const web = pool.filter((it) => !routeNeedsEmbedded(it.ch.url));
    if (web.length) pool = web;
    /* 2026-12-28：一条网页可播线都没有时（内置源里央视频 24 台全是 /cast/ 投屏 + /ysp/ 中继
       两条），别再原样返回 pool[0] —— 那是 /cast/，App 内置投屏 worker 的私有路由，
       网页版（静态服务没有这条路由）**永远**打不开，地址行却会把它当成本台默认线显示。
       退一步选 /ysp/ 中继线：网页只要配了「央视频中继地址」（ENDPOINTS.yspRelay）它就能
       映射成可播地址，也是这套清单里「网页侧有意义」的那一条。 */
    else {
      const relayable = pool.filter((it) => /^\/ysp\/[a-z0-9]+\.m3u8(\?|$)/i.test(String(it.ch.url || '')));
      if (relayable.length) pool = relayable;
    }
  }
  const def = pool.find((it) => it.src.default || it.src.name === '默认' || it.src.id === 'self-iptv-api');
  if (def) return def;
  if (!hasEmbeddedPlayer) {
    const playable = pool.find((it) => /\.(m3u8|mp4)(\?|$)/i.test(it.ch.url));
    if (playable) return playable;
  }
  return pool[0];
}

/* ---------- 央视频本地中继（仅 App 内生效） ----------
 *
 * 官方清单的分片地址绑着票，票一换目录就变，播放器拿旧地址去拉直接 403——
 * 表现是每隔十几秒掉一次画。App 内置了一个本地中继（mac-app/YspRelay.swift），
 * 把分片改写成 /seg/<台>/<sid>.ts 这类跨换票稳定的地址，并负责换票、换 CDN 边、
 * 预取与剔除未就绪片。
 *
 * 这里只做一件事：把清单里央视频形状（…/ysp-<台号>.m3u8）的线路地址，
 * 在本机改走内置中继。
 * 网页/PWA 没有 window.__yspRelay（由 WKUserScript 注入），原样不动。
 * 中继支持哪些台不在这里抄名单——启动时问一次 /ysp/index.json，两边永远对得上。
 */
let yspIds = null;

async function loadYspChannels() {
  if (!window.__yspRelay) return;
  try {
    const res = await fetch('/ysp/index.json', { cache: 'no-store' });
    if (res.ok) yspIds = new Set(await res.json());
  } catch (e) { /* 中继没起来就当作不支持，播放仍走原地址 */ }
}

/* …/ysp-cctv1.m3u8 → http://127.0.0.1:<端口>/ysp/cctv1.m3u8
 * 按「ysp-<台号>.m3u8」结尾的形状匹配，不挑主机（历史自定义源里可能有旧写法）；
 * 内置清单用的是相对地址 /ysp/<台号>.m3u8，静态服务原生路由，这里只负责补全成
 * 绝对地址（mpv loadfile 不认相对路径）。两种形态都只接管 yspIds 里的台，
 * 会员台（ysp-vip-*）中继不做，改了反而播不了 */
function resolvePlayUrl(url) {
  const path = String(url || '').split('?')[0];
  if (!window.__yspRelay) {
    /* 网页/PWA 没有本机中继：相对 /ysp/<台>.m3u8 会在站点域名下拿到 HTML 404，
     * 播放器报「这个源播不了」（2026-12-03 网页跟随房主实锤）。
     * 远程中继改由配置提供（2026-12-20）：在「设置 › 智能 › 高级设置 › 央视频中继地址」
     * 或部署注入的 window.NEMO_ENDPOINTS.yspRelay 填自建 akira 中继前缀
     * （如 https://relay.example.com/akira/relay），映射为 <前缀>/ysp-<台>.m3u8；
     * 实测远程中继的清单与分片都带 Access-Control-Allow-Origin: *，hls.js 可直接播。
     * 没配就原样返回——源码里不内置任何第三方/个人中继地址。
     * 会员台（ysp-vip-*，带横线）不匹配 [a-z0-9]+，维持原样。 */
    let wm = /^\/ysp\/([a-z0-9]+)\.m3u8$/.exec(path);
    if (!wm) wm = /^https?:\/\/(?:127\.0\.0\.1|localhost)(?::\d+)?\/ysp\/([a-z0-9]+)\.m3u8$/.exec(path);
    if (!wm) return url;
    const relay = ENDPOINTS.get('yspRelay');
    return relay ? relay + '/ysp-' + wm[1] + '.m3u8' : url;
  }
  /* 内置「投屏」worker 线路（/cast/<台>.m3u8，见 src-tauri/src/cast.rs）：相对地址要补成
   * 绝对地址 mpv 才认；静态服务回 302 到 worker 的回环端口，清单里的分片地址由 worker
   * 自己写成绝对地址，播放器直接去取。网页/PWA 没这条路由，上面 if 已返回原样。 */
  if (/^\/cast\/[a-z0-9]+\.m3u8$/.test(path)) return location.origin + path;
  if (!yspIds) return url;
  let m = /^\/ysp\/([a-z0-9]+)\.m3u8$/.exec(path);
  if (m && yspIds.has(m[1])) return location.origin + path + yspRelayQuery();
  m = /ysp-([a-z0-9]+)\.m3u8$/.exec(path);
  if (!m || !yspIds.has(m[1])) return url;
  return location.origin + '/ysp/' + m[1] + '.m3u8' + yspRelayQuery();
}

/* 时移直播开关（settings.yspTimeshift，2026-12-27 实验性）：App 内中继地址挂 ?ts=1
 * 即走官方时移通道（见 src-tauri/src/relay/ysp.rs）。只在每次 resolvePlayUrl 时读取，
 * 正在播的地址不回溯，停播/换台后重新解析才按新设置走；网页远程中继不认这个参数，
 * 上面 !window.__yspRelay 的分支原样返回，不受影响。 */
function yspRelayQuery() {
  return (typeof settings !== 'undefined' && settings.yspTimeshift) ? '?ts=1' : '';
}

/* 线路是否只有 App 内嵌内核（libmpv）才播得了（2026-12-24）：
 *   · `/cast/<台>.m3u8` —— 内置「投屏」worker 专属路由，静态服务 302 到回环端口，浏览器打不开；
 *   · `/ysp/<台>.m3u8`  —— 内置央视频中继路由；网页版只有配了远程中继（ENDPOINTS.yspRelay）
 *     才会被 resolvePlayUrl 改写成可播地址，没配同样必挂。
 * 纯网页（<video>/hls.js）播放时这类线路要藏起来也不参与「失败自动换线」：否则一点投屏
 * 立刻失败 → 自动换线下一条（央视频）→ 用户看到的就是「点了投屏秒切央视频」。 */
function routeNeedsEmbedded(url) {
  const s = String(url || '').split('?')[0];
  if (/^\/cast\/[a-z0-9]+\.m3u8$/i.test(s)) return true;
  if (/^\/ysp\/[a-z0-9]+\.m3u8$/i.test(s)) return !ENDPOINTS.get('yspRelay');
  return false;
}

/* 播放地址是否已经指向央视频本地中继（resolvePlayUrl 改写后的形态）。
 * 只认地址路径里的 /ysp/<台>.m3u8——会员台（ysp-vip-*）不经中继，
 * 原样返回的官方地址是 …/ysp-<台>.m3u8 形状，不会被误认。
 * 用途：中继线路失败时的自动重连与原因透传（10-mpv-pip.js __mpv fail）。
 * 2026-12-08 合并 v1.9.0 时从线上 00-core.js 移回。 */
function isYspRelayUrl(url) {
  const path = String(url || '').split('?')[0];
  return /\/ysp\/[a-z0-9]+\.m3u8$/.test(path);
}

/* 聚合条目的可播地址：聚合结构本身没有 url，地址在 items[].ch 里。
   手动添加规则/预约曾直接 resolvePlayUrl(ch.url) 拿到 undefined，
   导致规则 url 为空、到点永远「该频道地址不支持录制」（2026-12-01 实锤）。 */
function chanPlayUrl(a) {
  if (!a) return '';
  if (a.url) return resolvePlayUrl(a.url);
  for (const it of a.items || []) {
    if (it.ch && it.ch.url) return resolvePlayUrl(it.ch.url);
  }
  return '';
}

