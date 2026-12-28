'use strict';
/* ---------- 清单解析 + 频道分类 + 时间格式化 ----------
 *
 * 2026-12-08 从 00-core.js（667 行、58 个顶层声明、7 类职责）按「谁在用」拆出。
 * 分组依据是组间引用关系，不是行数：
 *   core-ui (state/UI原语) ← settings ← channels ← bridge ← playurl ← sources
 * 组间共 6 条边、0 对双向，拆完文件级仍是 DAG。
 *
 * ⚠️ 加载顺序看 web/index.html，不以文件名的数字为准：
 *   00-store → 05-bus → 00-core → 01-settings → 02-channels → 03-bridge → 04-playurl → 06-sources
 * 清单解析 + 频道分类 + 时间格式化 这一层只依赖它前面的那些。
 */
const CATS = ['央视', '卫视', '地方台', '港澳台', '少儿', '体育', '国际', '央视景观', '教育', '文旅', '其他'];

/* ---------- 播放源体系 ----------
 *
 * 内置源写死在 web/sources.json（随包发布、只读）；用户自己加的源另存一份：
 *   App（macOS/Win）→ playlists/sources-local.json
 *     macOS 的 StaticServer 对 playlists/ 走 overlay 目录（见 main.swift），
 *     Windows 的 save 直接写 web/playlists/，两边都能被 fetch('./playlists/…') 读到
 *   网页/PWA → localStorage
 * 启动时两者合并成 state.sources，内置源在前、自定义源在后（仅影响列表展示，
 * 分类排序另有规则，见 renderGroups）。
 */
/* 内置源的启用开关覆盖值。sources.json 随包发布只读，用户的改动只能存本地。
   放在核心层是因为内置源的加载（本文件 loadAllSources）也要读它——
   原先定义在 30-sources-domain.js，导致核心层反过来引用源业务层。 */
let builtinEnabled = {};

/* 网页版「更新源」把下载到的清单快照按源 id 存在本地（App 版直接写文件）。
   v2：换源后旧覆盖快照不再复用，强制以部署清单为准（旧 key 数据留作回滚存档）。
   读它的是 loadAllSources（本文件）与源更新流程，同样属于存储读，下沉到核心层。 */
const PLAYLIST_OVERRIDES_KEY = STORE_KEYS.playlistOverrides;

function readPlaylistOverrides() {
  return store.json(PLAYLIST_OVERRIDES_KEY, {});
}

const LOCAL_SRC_KEY = STORE_KEYS.sourcesLocal;   // 键值唯一来源：00-store.js
const LOCAL_SRC_FILE = 'playlists/sources-local.json';

/* 清单解析放在核心层而不是播放器层：内置源加载（本文件）、源的增删改（30-sources-domain）、
   网页版更新源都要用它，挂在播放器下面会让「谁能用 m3u 解析」取决于播放器的依赖图。
   纯函数，只依赖 normName。 */

/* ---------- m3u 解析 ---------- */

function parseM3U(text, meta) {
  const out = [];
  const lines = text.split(/\r?\n/);
  let pending = null;

  // 同频道同地址的重复行只留第一条（2026-12-02）：
  // 上游清单常把同一条线路写进两个分组（如 广东体育 体育组 + 广东组，URL 完全一致），
  // 按频道名聚合后会变成两个「换线路」按钮，点哪个都是同一条流。
  // 去重键 = normName(name) + url —— 只用 url 会误删「不同频道共用一路流」的条目，
  // 只用频道名会误删真实的多上游线路（浙江/江苏/深圳卫视各 3 条），两者都不能单用。
  // 只做读取时过滤，落盘原文不动：上游清单可回溯，更新源后同样生效。
  const seen = new Set();

  // 清单头元数据：#EXTM3U x-tvg-url="…" catchup="append" catchup-source="…"
  if (meta) {
    const head = lines.find((l) => l.trim().startsWith('#EXTM3U'));
    if (head) {
      const tv = /x-tvg-url="([^"]*)"/i.exec(head);
      if (tv) meta.tvgUrl = tv[1];
      const cs = /catchup-source="([^"]*)"/i.exec(head);
      if (cs) meta.catchupSource = cs[1];
      const cu = /catchup="([^"]*)"/i.exec(head);
      if (cu) meta.catchup = cu[1];
    }
  }

  for (const raw of lines) {
    const line = raw.trim();
    if (!line) continue;

    if (line.startsWith('#EXTINF')) {
      pending = parseInfo(line);
      continue;
    }
    if (line.startsWith('#EXTGRP')) {
      if (pending) {
        const g = line.slice(line.indexOf(':') + 1).trim();
        if (g) pending.group = g;
      }
      continue;
    }
    if (line.startsWith('#')) continue;

    // 接受两种地址：绝对 URL（scheme://…）与站内相对路径（/ysp/…，App 内置中继的
    // 内置清单写法；web 版同样能解析，只是播放需要 /ysp/* 网关）。其余行视为坏行丢弃
    if (pending && (/^[a-z][a-z0-9+.-]*:\/\//i.test(line) || /^\/[^/]/.test(line))) {
      const dupKey = normName(pending.name) + '|' + line;
      if (seen.has(dupKey)) { pending = null; continue; }   // 同频道同地址的重复行，丢弃
      seen.add(dupKey);
      pending.url = line;
      out.push(pending);
      pending = null;
    }
  }
  return out;
}

function parseInfo(line) {
  const info = { name: '', logo: '', group: '', url: '', tvgId: '', catchup: '' };

  const logo = /tvg-logo="([^"]*)"/i.exec(line);
  if (logo) info.logo = logo[1];

  const grp = /group-title="([^"]*)"/i.exec(line);
  if (grp) info.group = grp[1];

  const nm = /tvg-name="([^"]*)"/i.exec(line);
  if (nm) info.name = nm[1];

  // 节目单匹配键（akira 的 tvg-id 就是频道名）与频道级回看开关（"none" 表示不回看）
  const id = /tvg-id="([^"]*)"/i.exec(line);
  if (id) info.tvgId = id[1];
  const cu = /catchup="([^"]*)"/i.exec(line);
  if (cu) info.catchup = cu[1];

  const comma = line.lastIndexOf(',');
  if (comma > -1) {
    const disp = line.slice(comma + 1).trim();
    if (disp) info.name = disp;
  }

  if (!info.group) info.group = '未分组';
  if (!info.name) info.name = '未命名频道';
  return info;
}
/* 央视源的分类名。这一组要按台号 1→17 排，不能跟其他分类一样按热度 */
const CNY_CAT = '央视频';

/* 央视台号排序键：CCTV5+ 排在 CCTV5 与 CCTV6 之间，4K/CGTN/付费剧场/CETV 依次靠后。
 * 负向断言必须同时挡数字和字母：CCTV4K超高清 既不能被当成 CCTV4（挡字母），
 * 也不能让 CCTV-1 这类补零写法漏掉（挡数字） */
function cctvRank(name) {
  const n = String(name || '').toUpperCase().replace(/\s/g, '');
  const m = /^CCTV(\d{1,2})(\+)?(?![A-Z0-9])/.exec(n);
  if (m) return parseInt(m[1], 10) * 10 + (m[2] ? 5 : 0);
  const k = /^CCTV(\d{1,2})K/.exec(n);          // CCTV4K超高清 / CCTV8K超高清
  if (k) return 900 + parseInt(k[1], 10);
  if (/^CGTN/.test(n)) return 1000;
  if (/^CCTV/.test(n)) return 1100;             // 风云剧场 / 第一剧场 / 怀旧剧场 等付费频道
  if (/^CETV/.test(n)) return 1200;
  return 1300;                                   // 国学频道等
}

/* 频道视图的分类规则：优先用清单自带的 group-title（内置央视源已按「央视频/卫视」分好，
 * 自定义源自带分组），名称规则只做兜底（其他源/无分组时按名判断）。
 * 「电影频道」分类已按需求移除：CCTV-6 归入央视，电影/影院/CHC 等落入其他 */
function classifyChannel(name, group) {
  const g = String(group || '').trim();
  if (CATS.includes(g)) return g;
  const n = String(name || '').toUpperCase();
  if (/港澳|台湾|香港|澳门|凤凰|TVB|翡翠|明珠|本港|国际台|TVBS|三立|民视|中天|中视|华视|台视|东森|八大|RTHK|HOY|澳视|莲花|ASTRO|八大|纬来|龙华|靖天|龙祥|寰宇|AXN|HBO ASIA/.test(n)) return '港澳台';
  if (/卫视/.test(n)) return '卫视';
  if (/CCTV|CGTN|央视|中央教育|CETV/.test(n)) return '央视';
  if (/少儿|卡通|动画|炫动|亲子|幼儿/.test(n)) return '少儿';
  if (/体育|赛事|垂钓|足球|篮球|网球/.test(n)) return '体育';
  if (/教育|科教/.test(n)) return '教育';
  if (/纪实|纪录|戏曲|风景|文旅|慢直播|景观/.test(n)) return '文旅';
  return '其他';
}

/* 从频道名里提取清晰度标记（720p / 4K / 高清…），用于源切换按钮和明细行的区分文案 */
function qualTag(name) {
  const m = /(\d{3,4}p|4k|8k|fhd|uhd|超清|高清|标清|蓝光)/i.exec(String(name || ''));
  return m ? m[1].toLowerCase() : '';
}

/* 频道名归一化：同一台在不同源里写法略有差异（CCTV-1 / CCTV1(720p) / CCTV1高清） */
/* ---------- 时间格式化（四个领域共用） ----------
   * 这三个纯函数原先散在 30-sources-domain.js 的 EPG 与回看两处，
   * M3U 生成（源域）、节目表展示（EPG）、回看地址（回看域）都要用，放谁那儿都会让另一个反向借。 */
const pad2 = (n) => (n < 10 ? '0' + n : '' + n);
const hm = (ts) => { const d = new Date(ts); return pad2(d.getHours()) + ':' + pad2(d.getMinutes()); };

function stamp(ts) {
  const d = new Date(ts);
  return '' + d.getFullYear() + pad2(d.getMonth() + 1) + pad2(d.getDate()) +
    pad2(d.getHours()) + pad2(d.getMinutes()) + pad2(d.getSeconds());
}

/* 重复周期的三档标签 + 「今天该不该跑」。录制定时规则和预约都按同一套
 * once/all/weekday/weekend 判断，所以放底层（原名 REC_DAYS_LABEL 是历史遗留，
 * 它其实是通用字典，不专属录制；改名会牵动 70-epg-ai，暂不动）。 */
const REC_DAYS_LABEL = { once: '仅一次', all: '每天', weekday: '仅工作日', weekend: '仅周末' };
function ruleDayMatch(days, date) {
  const dow = date.getDay();
  if (days === 'weekday') return dow >= 1 && dow <= 5;
  if (days === 'weekend') return dow === 0 || dow === 6;
  return true;   // once / all：不限星期（once 的一次性由 done 标记保证）
}

function normName(name) {
  return String(name || '')
    .toLowerCase()
    .replace(/[\s_]/g, '')
    // 去括号内容（清晰度 / 线路标记等）：括号成对识别，含半角、全角与中文书名号、
    // 引号、方括号（2026-12-27 对齐 akiralereal/iptv v5.22：{} 「」 『』 《》
    // 及全角 ［］｛｝〖〗〔〕〈〉）。自定义 M3U 里「睛彩竞技「移动」」这类名字能剥干净，
    // EPG 匹配才对得上；CCTV-1（720p）并进 CCTV-1。
    .replace(/[（(【\[［{｛〖〔〈「『《][^）)】\]］}｝〗〕〉」』》]*[）)】\]］}｝〗〕〉」』》]/g, '')
    .replace(/[-_·]/g, '')
    .replace(/(超清|高清|标清|蓝光|fhd|uhd|hd|4k|8k|50fps|60fps)$/i, '');
}

