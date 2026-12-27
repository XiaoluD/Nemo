'use strict';
/* ---------- TV 模式（data-layout=tv，2026-12-17 落地；原型 card-tv-flow V2 同列版） ----------
 * 用户选型：TV 首页 = T03 大预览台；播放中换台 = V2 同列版（毛玻璃左抽屉 = T03 左列原样）。
 * 状态机：mode = home（大预览台）→ play（全屏观看 + HUD）→ switch（V2 左抽屉换台）
 * 键位（遥控五键）：↑↓ 选台 · ←→ 进出预览窗 · 回车(OK) 全屏 / 切台 / 唤起换台 · Esc(返回) 逐层退
 *   播放态（全屏）↑ / ↓ = 直接切上一台 / 下一台（不弹换台抽屉，OSD「已切到 X」+ HUD 跟着换）；
 *   回车 / ←→ 才呼出换台抽屉（2026-12-17 用户反馈：全屏按上下键没必要弹换台界面）。
 *   分组浮层（← 弹出，首页与换台抽屉都认；↑↓ 选分组 · 回车切换 · ←/Esc 返回）：分组 = 侧栏的分组/分类，
 *   切换走 stateW.activeCat + renderList（与侧栏 pickCat 同一条路），列表吃新的 state.visibleRows。
 *   首页大预览台里 ← 在左列与预览窗（zone=pv）都弹分组浮层（2026-12-17 用户反馈：预览模式按左键
 *   也要能换分组）；预览窗里的「回左列」改由 Esc 承担。首页换完分组 260ms 后预览窗跟着切到新组第一台。
 *   M（任意态）弹出「主题」浮层（原生 / 深色 / 影院 / TV，↑↓ 选 · 回车切 · Esc/M 关）：
 *   切换走 saveSettings({layout}) → applySettings → dataset.layout → 本文件 MutationObserver 卸下 TV 层。
 *   首页 Esc 不再直接退出，先弹「退出 TV 模式？」确认框（←→ 选 否/是 · 回车确认 · Esc 留下；默认焦点「否」防误退）；
 *   播放态第一次 Esc 仍只回首页，第二次才弹确认。
 *
 * 分工：
 *   · 外观全在 theme.css 的「10 TV 模式」段（html[data-layout=tv]），本文件只改 class；
 *   · 画面区就是 #screen 本身：body.tv-home 时 CSS 把 #screen 收成右侧预览窗，
 *     VideoGeometry 按 #screen 矩形发布内缩 → 原生 mpv 视图自动跟着缩进；播放 / 换台时铺满；
 *   · 频道列表直接吃 state.visibleRows（与侧栏、数字键、上下换台同一份顺序），不另建清单；
 *   · 只读 EPG：epgListFor / nowProgram，没有节目单就退化成「频道名 + 分组」。
 *
 * 挂载：99-boot 调 initTvMode() 建 #tvRoot + 观察 data-layout；键位入口在 51-keys
 * 的 handleShortcut 最前面（tvKey(key)）。⚠️ 本文件不引用 51-keys / 99-boot 的任何顶层符号
 * （文件级耦合闸门要 0 对双向依赖），也不在顶层碰 DOM（单测沙箱要能空跑加载）。 */

const TV = {
  inited: false,
  active: false,
  layoutOn: false,     // data-layout 是否等于 tv（窄窗口另由 width 判）
  prev: 'classic',     // 退出 TV 时回到的主题（冷启动兜底：原生 classic）
  mode: 'home',
  zone: 'list',        // 首页焦点区：list | pv（预览窗）
  foc: 0,
  rows: [],
  gopen: false,        // 分组浮层开着（首页 / 换台抽屉里按 ← 弹）
  groups: [],          // 分组模型：与侧栏 railParts 同源（收藏 / 最近观看 / 分类… / 全部频道）
  gfoc: 0,
  ovl: '',             // 顶层浮层：'' 无 | 'theme' 主题面板（M）| 'exit' 退出确认（首页 Esc）
  tfoc: 3,             // 主题面板焦点（TV_THEMES 下标）
  askFoc: 0,           // 退出确认焦点：0 = 否（默认，防误退）| 1 = 是
  rowSig: '',
  hudOn: true,
  hudAt: 0,
  root: null,
  obs: null,
  zapTimer: null,
  hudTimer: null,
  osdTimer: null,
  clockTimer: null,
  tickN: 0,
};

/* 主题面板的四档（文案与设置 › 外观 › 主题行一致；值必须在 01-settings 的 LAYOUTS 里） */
const TV_THEMES = [
  { v: 'classic', name: '原生', desc: '双轨导航 · 顶栏 + 侧栏' },
  { v: 'focus', name: '深色', desc: '石墨深色 · 图标轨 + 频道库抽屉' },
  { v: 'cinema', name: '影院', desc: '画面铺满整窗 · 固定暗色' },
  { v: 'tv', name: 'TV', desc: '十尺大预览台 · 遥控五键' },
];

/* ---------------- 小工具 ---------------- */
function tvPad(n) { return (n < 10 ? '0' : '') + n; }

function tvClockText(d) {
  const wk = ['周日', '周一', '周二', '周三', '周四', '周五', '周六'][d.getDay()];
  return { hm: tvPad(d.getHours()) + ':' + tvPad(d.getMinutes()),
    date: wk + ' · ' + (d.getMonth() + 1) + ' 月 ' + d.getDate() + ' 日' };
}

function tvRows() {
  return (state && Array.isArray(state.visibleRows)) ? state.visibleRows.slice() : [];
}

function tvRowSig(rows) {
  const a = rows[0] ? rows[0].ch.url : '';
  const b = rows.length ? rows[rows.length - 1].ch.url : '';
  return rows.length + '|' + a + '|' + b;
}

function tvIsCur(ch) {
  const cur = state.current ? (state.current.liveUrl || state.current.url) : '';
  return !!(ch && cur && ch.url && cur === ch.url);
}

/* 当前 data-layout（TV 激活时就是 tv） */
function tvCurLayout() {
  const de = (typeof document !== 'undefined') ? document.documentElement : null;
  return (de && de.dataset && de.dataset.layout) || 'tv';
}
function tvThemeName(v) {
  for (let i = 0; i < TV_THEMES.length; i++) if (TV_THEMES[i].v === v) return TV_THEMES[i].name;
  return String(v || '');
}
/* 退出 TV 后回哪儿：进来前那个主题；冷启动没有 oldValue 时兜底 classic */
function tvBackTheme() {
  return (TV.prev && TV.prev !== 'tv') ? TV.prev : 'classic';
}

/* 台标：CCTV 系归一成「CCTV N」，其余用台名；底色按台名哈希一个稳定色相
   （hsl 内联变量 --tv-lc，令牌块里给了兜底值，tokens.lint 的未定义变量检查照过） */
function tvTag(ch) {
  const name = String((ch && ch.name) || '');
  const m = /^CCTV[\s-]*(\d{1,2})(\+?)/i.exec(name);
  const short = m ? ('CCTV ' + m[1] + (m[2] || '')) : name;
  let h = 0;
  for (let i = 0; i < name.length; i++) h = (h * 31 + name.charCodeAt(i)) % 360;
  return '<span class="tv-logo" style="--tv-lc:hsl(' + h + ' 56% 36%)"><b>' + escapeHtml(short) + '</b></span>';
}

/* 当前节目（只读 EPG）：{ title, t0, t1, pct, next } */
function tvProgOf(ch) {
  let cur = null;
  let list = [];
  try {
    cur = ch && typeof nowProgram === 'function' ? nowProgram(ch) : null;
    list = ch && cur && typeof epgListFor === 'function' ? epgListFor(ch) : [];
  } catch (e) { cur = null; list = []; }
  if (!cur) return { title: '', t0: '', t1: '', pct: 0, next: '' };
  let nx = null;
  for (let i = 0; i < list.length; i++) {
    if (list[i].start >= cur.stop) { nx = list[i]; break; }
  }
  const span = Math.max(1, cur.stop - cur.start);
  const pct = Math.max(0, Math.min(100, Math.round(((Date.now() - cur.start) / span) * 100)));
  return {
    title: cur.title || '',
    t0: hm(cur.start),
    t1: hm(cur.stop),
    pct,
    next: nx ? ((nx.title || '') + ' · ' + hm(nx.start)) : '',
  };
}

/* ---------------- 模板 ---------------- */
function tvTlHTML(pr) {
  if (!pr.title) return '';
  return '<div class="tv-tl"><span>' + escapeHtml(pr.t0) + '</span>'
    + '<div class="tv-bar"><i style="width:' + pr.pct + '%"></i></div>'
    + '<span>' + escapeHtml(pr.t1) + '</span><b>已播 ' + pr.pct + '%</b></div>'
    + (pr.next ? '<div class="tv-nx">接下来<b>' + escapeHtml(pr.next) + '</b></div>' : '');
}

function tvCard(ch, i, foc) {
  const pr = tvProgOf(ch);
  return '<div class="tv-card' + (foc ? ' tv-foc' : '') + (tvIsCur(ch) ? ' tv-cur' : '') + '" data-i="' + i + '">'
    + tvTag(ch)
    + '<div class="tv-c-main"><b class="tv-c-name">' + escapeHtml(ch.name || '') + '</b>'
    + '<span class="tv-c-prog">' + escapeHtml(pr.title || ch.group || '') + '</span></div>'
    + '<em class="tv-c-no">' + tvPad(i + 1) + '</em></div>';
}

function tvListHTML() {
  const rows = TV.rows;
  if (!rows.length) return '<div class="tv-empty">这个分组还没有频道 · 换台时按 ← 换一个分组</div>';
  let out = '';
  for (let i = 0; i < rows.length; i++) out += tvCard(rows[i].ch, i, i === TV.foc);
  return out;
}

/* ---------------- 分组（与侧栏 railParts 同源） ---------------- */
function tvGroupLabel(val) {
  return (val == null || val === '') ? '全部频道' : String(val);
}
function tvCurGroupName() {
  const c = (typeof state === 'object' && state && state.activeCat != null) ? state.activeCat : '';
  return tvGroupLabel(c);
}
function tvGroupList() {
  let out = null;
  try { if (typeof railParts === 'function') out = railParts(); } catch (e) { out = null; }
  const cur = (typeof state === 'object' && state && state.activeCat != null) ? state.activeCat : '';
  let list = [];
  if (out) list = (out.quick || []).concat(out.cats || []);
  if (!list.length && typeof state === 'object' && state && Array.isArray(state.aggregated)) {
    list = [{ label: '全部频道', val: '', n: state.aggregated.length }];
  }
  return list.map(function (o) {
    const val = (o.val == null) ? '' : o.val;
    return { label: o.label || tvGroupLabel(val), val: val, n: o.n || 0, on: val === cur };
  });
}
function tvGroupHTML() {
  const gs = TV.groups;
  let rows = '';
  for (let i = 0; i < gs.length; i++) {
    const g = gs[i];
    rows += '<div class="tv-grp-row' + (i === TV.gfoc ? ' tv-foc' : '') + (g.on ? ' tv-on' : '') + '" data-g="' + i + '">'
      + '<b>' + escapeHtml(g.label || '') + '</b>'
      + (g.on ? '<span class="tv-grp-now">当前</span>' : '')
      + '<em>' + (g.n || 0) + '</em></div>';
  }
  return '<div class="tv-grp-h"><b>分组</b><em>' + gs.length + ' 组</em></div>'
    + '<div class="tv-grp-list" id="tvGrpList">' + (rows || '<div class="tv-empty">没有可用的分组</div>') + '</div>'
    + '<div class="tv-grp-ft"><span><kbd>↑↓</kbd>选分组</span><span><kbd>回车</kbd>切换</span>'
    + '<span><kbd>← / Esc</kbd>返回</span></div>';
}

/* 首页右预览窗里的信息层（压在真实画面上：VideoGeometry 让 mpv / <video> 正好填这个框） */
function tvInfoHTML(ch, i) {
  const pr = tvProgOf(ch);
  return '<div class="tv-pv-grad"></div>'
    + '<div class="tv-info">'
    + '<div class="tv-chn"><span class="tv-live"><i></i>正在播放</span><span class="tv-cname">' + escapeHtml(ch.name || '')
    + '</span><em>第 ' + (i + 1) + ' 台</em></div>'
    + '<div class="tv-prog">' + escapeHtml(pr.title || ch.name || '') + '</div>'
    + tvTlHTML(pr)
    + '<div class="tv-chips"><span class="tv-chip tv-chip-on"><kbd>回车</kbd>全屏观看</span>'
    + '<span class="tv-chip"><kbd>←</kbd>分组</span></div>'
    + '</div>';
}

function tvHomeHTML(d) {
  const rows = TV.rows;
  const f = rows[TV.foc];
  const t = tvClockText(d);
  return '<div class="tv-scr tv-scr-home"><div class="tv-top"><div class="tv-brand"><i></i><b>小丑鱼</b><span>Nemo</span><em class="tv-pill">TV 模式</em></div>'
    + '<div class="tv-clock"><b id="tvClock">' + t.hm + '</b><span id="tvDate">' + t.date + '</span></div></div>'
    + '<div class="tv-main"><div class="tv-col"><div class="tv-hd"><b>频道</b><span>'
    + escapeHtml(tvCurGroupName()) + ' · ' + rows.length + ' 个台</span></div>'
    + '<div class="tv-list" id="tvList">' + tvListHTML() + '</div></div></div>'
    + '<div class="tv-pv-hit" id="tvPvHit">' + (f ? tvInfoHTML(f.ch, TV.foc) : '') + '</div>'
    + '<div class="tv-grp" id="tvGrp" hidden></div>'
    + '<div class="tv-hint"><span><kbd>↑↓</kbd>选台</span><span><kbd>→</kbd>进预览</span><span><kbd>←</kbd>分组</span>'
    + '<span><kbd>回车</kbd>全屏观看</span><span><kbd>M</kbd>主题</span><span><kbd>Esc</kbd>退出</span>'
    + '<span class="tv-hint-x">小丑鱼 TV</span></div></div>';
}

function tvCurRow() {
  const hit = TV.rows.find(function (r) { return tvIsCur(r.ch); });
  if (hit) return hit;
  if (state.current && state.current.name) return { ch: state.current, src: null };
  return TV.rows[TV.foc] || null;
}

function tvHudInner() {
  const r = tvCurRow();
  if (!r || !r.ch) return '';
  const ch = r.ch;
  const pr = tvProgOf(ch);
  let no = 0;
  for (let i = 0; i < TV.rows.length; i++) if (TV.rows[i].ch.url === ch.url) { no = i + 1; break; }
  return '<div class="tv-hud-tl"><span class="tv-live"><i></i>正在播放</span><span class="tv-hud-ch">'
    + escapeHtml(ch.name || '') + (no ? '<em>第 ' + no + ' 台</em>' : '') + '</span></div>'
    + '<div class="tv-hud-b"><div class="tv-hud-p">' + escapeHtml(pr.title || ch.name || '') + '</div>'
    + '<div class="tv-hud-m">' + escapeHtml(ch.name || '')
    + (pr.title ? ' · ' + escapeHtml(pr.t0) + ' – ' + escapeHtml(pr.t1) + ' · 已播 ' + pr.pct + '%' : '') + '</div>'
    + tvTlHTML(pr) + '</div>'
    + '<div class="tv-hud-hint"><span><kbd>↑↓</kbd>换台</span><span><kbd>回车</kbd>换台列表</span><span><kbd>M</kbd>主题</span><span><kbd>Esc</kbd>首页</span></div>';
}

function tvPeekHTML(ch, i) {
  const pr = tvProgOf(ch);
  const now = tvIsCur(ch);
  return '<div class="tv-pk-h"><span class="tv-will' + (now ? ' now' : '') + '">'
    + (now ? '正在播放' : '即将切换') + '</span><span class="tv-pk-no">第 ' + (i + 1) + ' 台</span></div>'
    + '<div class="tv-pk-l">' + tvTag(ch) + '</div>'
    + '<div class="tv-pk-nm">' + escapeHtml(ch.name || '') + '</div>'
    + '<div class="tv-pk-pg">' + escapeHtml(pr.title || ch.name || '') + '</div>'
    + (pr.title ? '<div class="tv-tl tv-pk-tl"><span>' + escapeHtml(pr.t0) + '</span>'
      + '<div class="tv-bar"><i style="width:' + pr.pct + '%"></i></div>'
      + '<span>' + escapeHtml(pr.t1) + '</span><b>已播 ' + pr.pct + '%</b></div>' : '')
    + (pr.next ? '<div class="tv-pk-nx">接下来<b>' + escapeHtml(pr.next) + '</b></div>' : '');
}

function tvNowHTML() {
  const r = tvCurRow();
  if (!r || !r.ch) return '';
  const pr = tvProgOf(r.ch);
  return '<span class="tv-live"><i></i>正在播放</span><b>' + escapeHtml(r.ch.name || '') + '</b>'
    + '<span class="tv-now-p">' + escapeHtml(pr.title || r.ch.group || '')
    + (pr.title ? ' · 已播 ' + pr.pct + '%' : '') + '</span>';
}

function tvSwitchHTML() {
  const rows = TV.rows;
  return '<div class="tv-scr tv-scr-switch"><div class="tv-drawer">'
    + '<div class="tv-hd"><b>换台</b><em>' + escapeHtml(tvCurGroupName()) + ' · ' + rows.length + ' 个台</em></div>'
    + '<div class="tv-list" id="tvSwList">' + tvListHTML() + '</div>'
    + '<div class="tv-hint"><span><kbd>↑↓</kbd>选台</span><span><kbd>回车</kbd>切过去</span>'
    + '<span><kbd>←</kbd>分组</span><span><kbd>→ / Esc</kbd>收起</span></div></div>'
    + '<div class="tv-grp" id="tvGrp" hidden></div>'
    + '<div class="tv-peek" id="tvPeek">' + (rows[TV.foc] ? tvPeekHTML(rows[TV.foc].ch, TV.foc) : '') + '</div>'
    + '<div class="tv-now" id="tvNow">' + tvNowHTML() + '</div></div>';
}

/* ---------------- 顶层浮层（M 主题面板 / 首页 Esc 退出确认） ----------------
 * 挂 #tvRoot 下的 #tvOvl（不进 #tvStage）：tvRender 整屏重建舞台时浮层不被冲掉。 */
function tvOvlThemeHTML() {
  const cur = tvCurLayout();
  let rows = '';
  for (let i = 0; i < TV_THEMES.length; i++) {
    const t = TV_THEMES[i];
    const on = t.v === cur;
    rows += '<div class="tv-theme-row' + (i === TV.tfoc ? ' tv-foc' : '') + (on ? ' tv-on' : '') + '" data-i="' + i + '">'
      + '<b>' + escapeHtml(t.name) + '</b>'
      + '<em>' + escapeHtml(t.desc) + '</em>'
      + (on ? '<span class="tv-grp-now">当前</span>' : '')
      + '</div>';
  }
  return '<div class="tv-panel tv-theme" id="tvThemePanel">'
    + '<div class="tv-panel-h"><b>主题</b><em>当前：' + escapeHtml(tvThemeName(cur)) + '</em></div>'
    + '<div class="tv-theme-list">' + rows + '</div>'
    + '<div class="tv-panel-ft"><span><kbd>↑↓</kbd>选择</span><span><kbd>回车</kbd>切换</span>'
    + '<span><kbd>M / Esc</kbd>关闭</span></div></div>';
}

function tvOvlExitHTML() {
  const back = tvBackTheme();
  const bn = tvThemeName(back);
  return '<div class="tv-panel tv-ask" id="tvExitAsk">'
    + '<div class="tv-panel-h"><b>退出 TV 模式？</b><em>当前是 TV 模式</em></div>'
    + '<div class="tv-ask-msg">退出后回到「' + escapeHtml(bn) + '」主题；在 TV 里按 M 可随时切换主题。</div>'
    + '<div class="tv-ask-btns">'
    + '<div class="tv-ask-btn' + (TV.askFoc === 0 ? ' tv-foc' : '') + '" data-a="0"><b>否</b><span>继续看 TV</span></div>'
    + '<div class="tv-ask-btn' + (TV.askFoc === 1 ? ' tv-foc' : '') + '" data-a="1"><b>是</b><span>退出到「' + escapeHtml(bn) + '」</span></div>'
    + '</div>'
    + '<div class="tv-panel-ft"><span><kbd>← →</kbd>选择</span><span><kbd>回车</kbd>确认</span>'
    + '<span><kbd>Esc</kbd>留下</span></div></div>';
}

function tvOvlFocus() {
  const root = TV.root;
  if (!root) return;
  if (TV.ovl === 'theme') {
    root.querySelectorAll('.tv-theme-row').forEach(function (el) {
      el.classList.toggle('tv-foc', +el.dataset.i === TV.tfoc);
    });
  } else if (TV.ovl === 'exit') {
    root.querySelectorAll('.tv-ask-btn').forEach(function (el) {
      el.classList.toggle('tv-foc', +el.dataset.a === TV.askFoc);
    });
  }
}

function tvPaintOvl() {
  const root = TV.root;
  if (!root) return;
  const box = root.querySelector('#tvOvl');
  if (!box) return;
  if (!TV.ovl) { box.hidden = true; box.innerHTML = ''; return; }
  box.hidden = false;
  box.innerHTML = TV.ovl === 'theme' ? tvOvlThemeHTML() : tvOvlExitHTML();
  tvOvlFocus();
}

function tvOpenTheme() {
  const cur = tvCurLayout();
  TV.tfoc = TV_THEMES.length - 1;
  for (let i = 0; i < TV_THEMES.length; i++) if (TV_THEMES[i].v === cur) { TV.tfoc = i; break; }
  TV.ovl = 'theme';
  tvPaintOvl();
}

function tvOpenExitAsk() {
  TV.askFoc = 0;
  TV.ovl = 'exit';
  tvPaintOvl();
}

function tvCloseOvl() {
  if (!TV.ovl) return;
  TV.ovl = '';
  tvPaintOvl();
}

/* 主题面板回车：与设置面板主题行同一条路（saveSettings → applySettings → dataset.layout →
   本文件 MutationObserver 卸下 TV 层）。切到 TV 自己 = 已是当前主题，只关面板 + OSD。 */
function tvApplyTheme(v) {
  if (!v) { tvCloseOvl(); return; }
  const cur = tvCurLayout();
  TV.ovl = '';
  tvPaintOvl();
  if (v === cur) { tvFlash('已经是「' + tvThemeName(v) + '」主题'); return; }
  if (typeof saveSettings === 'function') saveSettings({ layout: v });
  else document.documentElement.dataset.layout = v;
}

/* 退出确认回车：是 → tvExit；否 → 只关浮层留在 TV */
function tvAskChoose() {
  if (TV.askFoc === 1) tvExit();
  else tvCloseOvl();
}

/* ---------------- 渲染 ---------------- */
function tvRender() {
  const root = TV.root;
  if (!root) return;
  const stage = root.querySelector('#tvStage');
  TV.rows = tvRows();
  TV.rowSig = tvRowSig(TV.rows);
  if (TV.foc >= TV.rows.length) TV.foc = Math.max(0, TV.rows.length - 1);
  root.className = 'tv-mode-' + TV.mode;
  document.body.classList.remove('tv-home', 'tv-play', 'tv-switch');
  document.body.classList.add('tv-' + TV.mode);
  document.body.classList.toggle('tv-pvfoc', TV.mode === 'home' && TV.zone === 'pv');
  if (!stage) return;
  if (TV.mode === 'home') stage.innerHTML = tvHomeHTML(new Date());
  else if (TV.mode === 'play') stage.innerHTML = '<div class="tv-hud" id="tvHud">' + tvHudInner() + '</div>';
  else stage.innerHTML = tvSwitchHTML();
  TV.tickN = 0;
  tvAfterRender();
}

function tvAfterRender() {
  const root = TV.root;
  if (!root) return;
  const card = root.querySelector('.tv-card.tv-foc');
  if (card) tvEnsure(card, card.parentNode);
  if (TV.mode === 'play') { TV.hudOn = true; tvResetHud(); }
  else { clearTimeout(TV.hudTimer); TV.hudTimer = null; }
  if ((TV.mode === 'switch' || TV.mode === 'home') && TV.gopen) {
    TV.groups = tvGroupList();
    if (TV.gfoc >= TV.groups.length) TV.gfoc = Math.max(0, TV.groups.length - 1);
    tvPaintGroups();
  }
}

function tvEnsure(el, box) {
  if (!el || !box) return;
  const t = el.offsetTop, b = t + el.offsetHeight;
  const padT = 10, padB = 30;
  if (t - box.scrollTop < padT) box.scrollTop = Math.max(0, t - padT);
  else if (b - box.scrollTop > box.clientHeight - padB) box.scrollTop = b - (box.clientHeight - padB);
}

function tvPaintFocus() {
  const root = TV.root;
  if (!root) return;
  root.querySelectorAll('.tv-card.tv-foc').forEach(function (el) { el.classList.remove('tv-foc'); });
  const card = root.querySelector('.tv-card[data-i="' + TV.foc + '"]');
  if (card) { card.classList.add('tv-foc'); tvEnsure(card, card.parentNode); }
  if (TV.mode === 'home') tvPaintPvInfo();
  else if (TV.mode === 'switch') tvPaintPeek();
  document.body.classList.toggle('tv-pvfoc', TV.mode === 'home' && TV.zone === 'pv');
}

function tvPaintPvInfo() {
  const hit = TV.root && TV.root.querySelector('#tvPvHit');
  const r = TV.rows[TV.foc];
  if (hit) hit.innerHTML = r ? tvInfoHTML(r.ch, TV.foc) : '';
}

function tvPaintPeek() {
  const root = TV.root;
  if (!root) return;
  const p = root.querySelector('#tvPeek');
  const r = TV.rows[TV.foc];
  if (p) p.innerHTML = r ? tvPeekHTML(r.ch, TV.foc) : '';
  const n = root.querySelector('#tvNow');
  if (n) n.innerHTML = tvNowHTML();
}

function tvPaintHud() {
  const h = TV.root && TV.root.querySelector('#tvHud');
  if (h) h.innerHTML = tvHudInner();
}

/* 当前台角标 + 换台浮层里的「正在播放」胶囊 / 预览卡联动 */
function tvPaintCur() {
  const root = TV.root;
  if (!root) return;
  root.querySelectorAll('.tv-card[data-i]').forEach(function (el) {
    const r = TV.rows[+el.dataset.i];
    if (r) el.classList.toggle('tv-cur', tvIsCur(r.ch));
  });
  if (TV.mode === 'switch') tvPaintPeek();
  else if (TV.mode === 'play') tvPaintHud();
}

/* EPG 到了 / 15s 一轮：刷节目行与进度（不整屏重建，滚动位置不丢） */
function tvPaintProgs() {
  const root = TV.root;
  if (!root || !TV.active) return;
  root.querySelectorAll('.tv-card[data-i]').forEach(function (el) {
    const r = TV.rows[+el.dataset.i];
    if (!r) return;
    const pr = tvProgOf(r.ch);
    const s = el.querySelector('.tv-c-prog');
    if (s) s.textContent = pr.title || r.ch.group || '';
    el.classList.toggle('tv-cur', tvIsCur(r.ch));
  });
  if (TV.mode === 'home') tvPaintPvInfo();
  else if (TV.mode === 'switch') tvPaintPeek();
  else tvPaintHud();
}

/* ---------------- 提示 / HUD ---------------- */
function tvFlash(text) {
  const osd = TV.root && TV.root.querySelector('#tvOsd');
  if (!osd) return;
  clearTimeout(TV.osdTimer);
  osd.textContent = text;
  osd.classList.remove('show');
  void osd.offsetWidth;
  osd.classList.add('show');
  TV.osdTimer = setTimeout(function () { osd.classList.remove('show'); }, 1900);
}

function tvResetHud() {
  clearTimeout(TV.hudTimer);
  if (TV.mode !== 'play') return;
  TV.hudTimer = setTimeout(function () {
    if (TV.mode !== 'play' || !TV.active) return;
    TV.hudOn = false;
    const h = TV.root && TV.root.querySelector('#tvHud');
    if (h) h.classList.add('tv-hud-off');
  }, 3200);
}

function tvShowHud() {
  if (TV.mode !== 'play') return;
  TV.hudOn = true;
  const h = TV.root && TV.root.querySelector('#tvHud');
  if (h) h.classList.remove('tv-hud-off');
  tvResetHud();
}

/* ---------------- 状态迁移 ---------------- */
function tvCurIndex() {
  const i = TV.rows.findIndex(function (r) { return tvIsCur(r.ch); });
  if (i >= 0) return i;
  return Math.max(0, Math.min(TV.rows.length - 1, TV.foc || 0));
}

function tvSetMode(mode) {
  clearTimeout(TV.zapTimer);
  TV.mode = mode;
  if (mode !== 'switch') TV.gopen = false;
  if (mode === 'home') TV.zone = 'list';
  if (mode === 'play') TV.hudOn = true;
  tvRender();
}

function tvGoHome() {
  TV.rows = tvRows();
  TV.foc = tvCurIndex();
  tvSetMode('home');
}

function tvFocus(i, zone) {
  if (!TV.rows.length) { if (zone) TV.zone = zone; document.body.classList.toggle('tv-pvfoc', TV.mode === 'home' && TV.zone === 'pv'); return; }
  TV.foc = Math.max(0, Math.min(TV.rows.length - 1, i));
  if (zone) TV.zone = zone;
  tvPaintFocus();
  if (TV.mode === 'home') tvZapSoon();
}

/* 首页大预览台：焦点落定 260ms 后把预览窗切成这一台（防连按乱切流） */
function tvZapSoon() {
  clearTimeout(TV.zapTimer);
  if (TV.mode !== 'home') return;
  TV.zapTimer = setTimeout(tvZapNow, 260);
}

function tvZapNow() {
  if (!TV.active || TV.mode !== 'home') return;
  const r = TV.rows[TV.foc];
  if (!r || !r.ch || tvIsCur(r.ch)) return;
  playChannel(r.ch, r.src);
}

function tvWatch() {
  const r = TV.rows[TV.foc];
  if (!r || !r.ch) { if (!TV.rows.length) tvFlash('还没有频道'); return; }
  clearTimeout(TV.zapTimer);
  if (!tvIsCur(r.ch)) playChannel(r.ch, r.src);
  tvSetMode('play');
}

/* 播放态（全屏）↑ / ↓：不弹换台抽屉，直接在 state.visibleRows 里切上一台 / 下一台。
   到头就到头（OSD 提示），不绕回；连按由 playChannel 自己的切台逻辑消化。 */
function tvZapPlay(dir) {
  const n = TV.rows.length;
  if (!n) return;
  const cur = tvCurIndex();
  const ni = Math.max(0, Math.min(n - 1, cur + dir));
  if (ni === cur) { tvFlash(dir > 0 ? '已经是最后一个台' : '已经是第一个台'); return; }
  const r = TV.rows[ni];
  if (!r || !r.ch) return;
  TV.foc = ni;
  clearTimeout(TV.zapTimer);
  if (!tvIsCur(r.ch)) playChannel(r.ch, r.src);
  tvFlash('已切到 ' + (r.ch.name || ''));
  tvPaintHud();
}

function tvOpenSwitch() {
  TV.rows = tvRows();
  TV.foc = tvCurIndex();
  TV.gopen = false;
  TV.groups = [];
  tvSetMode('switch');
}

function tvCloseSwitch() { tvSetMode('play'); }

function tvConfirmSwitch() {
  const r = TV.rows[TV.foc];
  if (r && r.ch) {
    clearTimeout(TV.zapTimer);
    if (!tvIsCur(r.ch)) playChannel(r.ch, r.src);
    tvFlash('已切到 ' + (r.ch.name || ''));
    TV.mode = 'play';
    TV.hudOn = true;
    TV.zone = 'list';
    tvRender();
    return;
  }
  tvCloseSwitch();
}

/* ---------------- 分组浮层（换台态按 ←）：换分组 = 侧栏 pickCat 同一条路 ---------------- */
function tvGrpFocus() {
  const root = TV.root;
  if (!root) return;
  const list = root.querySelector('#tvGrpList');
  if (!list) return;
  list.querySelectorAll('.tv-grp-row').forEach(function (el) {
    el.classList.toggle('tv-foc', +el.dataset.g === TV.gfoc);
  });
  const cur = list.querySelector('.tv-grp-row.tv-foc');
  if (cur) tvEnsure(cur, list);
}
function tvPaintGroups() {
  const root = TV.root;
  if (!root) return;
  const box = root.querySelector('#tvGrp');
  if (!box) return;
  if (!TV.gopen) { box.hidden = true; box.innerHTML = ''; return; }
  box.hidden = false;
  box.innerHTML = tvGroupHTML();
  tvGrpFocus();
}
function tvOpenGroups() {
  TV.groups = tvGroupList();
  TV.gfoc = 0;
  for (let i = 0; i < TV.groups.length; i++) if (TV.groups[i].on) { TV.gfoc = i; break; }
  TV.gopen = true;
  tvPaintGroups();
}
function tvCloseGroups() {
  if (!TV.gopen) return;
  TV.gopen = false;
  tvPaintGroups();
}
function tvApplyGroup() {
  const g = TV.groups[TV.gfoc];
  if (!g) { tvCloseGroups(); return; }
  const val = (g.val == null) ? '' : g.val;
  /* 与侧栏 Sidebar.vue 的 pickCat 完全一致：stateW.activeCat → renderList（Vue 侧同步算 railParts + listModel，
     把 state.visibleRows 换成新分组的行）；不能只改 local 副本，侧栏/数字键/上下换台读的是同一份 visibleRows。 */
  if (typeof stateW === 'object' && stateW && typeof stateW.activeCat === 'function') stateW.activeCat(val);
  if (typeof renderList === 'function') renderList();
  TV.gopen = false;
  TV.rows = tvRows();
  TV.rowSig = tvRowSig(TV.rows);
  let fi = -1;
  for (let i = 0; i < TV.rows.length; i++) if (tvIsCur(TV.rows[i].ch)) { fi = i; break; }
  TV.foc = fi >= 0 ? fi : 0;
  tvRender();
  tvFlash('分组：' + tvGroupLabel(val));
  /* 首页大预览台换完分组：预览窗跟着切到新组焦点台（与 ↑↓ 选台同一条 260ms 防抖路） */
  if (TV.mode === 'home') tvZapSoon();
}

function tvExit() {
  /* 退出确认里选「是」= 退出 TV 模式，回到进来之前的那个主题（冷启动兜底原生 classic） */
  TV.ovl = '';
  const back = tvBackTheme();
  if (typeof saveSettings === 'function') saveSettings({ layout: back });
  else document.documentElement.dataset.layout = back;
}

/* ---------------- 遥控输入（五键） ---------------- */
function tvInput(a) {
  if (TV.mode === 'play') tvShowHud();
  /* M：主题面板开关（退出确认开着时忽略；任意操作态可用） */
  if (a === 'theme') {
    if (TV.ovl === 'exit') return;
    if (TV.ovl === 'theme') tvCloseOvl();
    else tvOpenTheme();
    return;
  }
  /* 主题面板开着：↑↓ 循环选主题 · 回车切换 · Esc 关面板（底下的列表不动） */
  if (TV.ovl === 'theme') {
    const tm = TV_THEMES.length;
    if (a === 'down') { TV.tfoc = (TV.tfoc + 1) % tm; tvOvlFocus(); }
    else if (a === 'up') { TV.tfoc = (TV.tfoc - 1 + tm) % tm; tvOvlFocus(); }
    else if (a === 'ok') tvApplyTheme(TV_THEMES[TV.tfoc].v);
    else if (a === 'back') tvCloseOvl();
    return;
  }
  /* 退出确认开着：←→ 在 否/是 之间切 · 回车确认 · Esc = 否（留下） */
  if (TV.ovl === 'exit') {
    if (a === 'left' || a === 'right') { TV.askFoc = 1 - TV.askFoc; tvOvlFocus(); }
    else if (a === 'ok') tvAskChoose();
    else if (a === 'back') tvCloseOvl();
    return;
  }
  /* 分组浮层开着（首页大预览台 / 换台抽屉都可能是宿主）：↑↓ 选分组 · 回车切换 · ←/Esc 只关浮层 */
  if (TV.gopen) {
    const m = TV.groups.length;
    if (a === 'down') { TV.gfoc = Math.min(Math.max(0, m - 1), TV.gfoc + 1); tvGrpFocus(); }
    else if (a === 'up') { TV.gfoc = Math.max(0, TV.gfoc - 1); tvGrpFocus(); }
    else if (a === 'ok') tvApplyGroup();
    else if (a === 'back' || a === 'left') tvCloseGroups();
    return;
  }
  const n = TV.rows.length;
  if (TV.mode === 'home') {
    if (TV.zone === 'list') {
      if (a === 'down') tvFocus(Math.min(n - 1, TV.foc + 1), 'list');
      else if (a === 'up') tvFocus(Math.max(0, TV.foc - 1), 'list');
      else if (a === 'right') tvFocus(TV.foc, 'pv');
      else if (a === 'left') tvOpenGroups();
      else if (a === 'ok') tvWatch();
      else if (a === 'back') tvOpenExitAsk();
    } else {
      /* 预览窗拿到焦点时 ← 同样弹分组浮层（2026-12-17 用户反馈）；回左列改由 Esc */
      if (a === 'left') tvOpenGroups();
      else if (a === 'ok') tvWatch();
      else if (a === 'back') tvFocus(TV.foc, 'list');
    }
  } else if (TV.mode === 'play') {
    /* 全屏 ↑ / ↓ 直接切台，不弹换台界面（2026-12-17 用户反馈）；回车 / ←→ 仍呼出换台抽屉 */
    if (a === 'down') tvZapPlay(1);
    else if (a === 'up') tvZapPlay(-1);
    else if (a === 'ok' || a === 'left' || a === 'right') tvOpenSwitch();
    else if (a === 'back') tvGoHome();
  } else {
    if (a === 'down') tvFocus(Math.min(n - 1, TV.foc + 1), 'list');
    else if (a === 'up') tvFocus(Math.max(0, TV.foc - 1), 'list');
    else if (a === 'ok') tvConfirmSwitch();
    else if (a === 'left') tvOpenGroups();
    else if (a === 'back' || a === 'right') tvCloseSwitch();
  }
}

/* 键位映射：遥控五键（+ Esc = 返回）+ M = 主题面板 */
function tvMapKey(key) {
  if (key === 'ArrowUp') return 'up';
  if (key === 'ArrowDown') return 'down';
  if (key === 'ArrowLeft') return 'left';
  if (key === 'ArrowRight') return 'right';
  if (key === 'Enter') return 'ok';
  if (key === 'Escape') return 'back';
  if (key === 'm' || key === 'M') return 'theme';
  return '';
}

/* 键位入口（51-keys 的 handleShortcut 最前面调；原生 __nemoKey 兜底也走这里；返回 true = 已消费） */
function tvKey(key) {
  if (!TV.active) return false;
  if (typeof anyDrawerOpen === 'function' && anyDrawerOpen()) return false;
  /* 设置视图开着时 TV 不接键（v1 实测踩坑：设置里点完 TV 再按 Esc 想关面板，
     却被这里当成「TV 返回」直接退出主题） */
  if (document.body && document.body.classList && document.body.classList.contains('settings-view')) return false;
  const a = tvMapKey(key);
  if (!a) return false;
  tvInput(a);
  return true;
}

/* 网页 keydown 的捕获阶段先手（2026-12-17 v1 实测补）：
 *   50-bindings 的 Esc 监听（关最上层抽屉/设置视图）与 handleShortcut 同挂 document、按注册序执行；
 *   若等冒泡到 handleShortcut，Esc 会「先关抽屉、再被 TV 当返回」→ 在设置视图里按 Esc 直接把主题退了。
 *   所以 TV 激活时在捕获阶段自己分层：设置视图开着 → 只放行 Esc 去关它；其它抽屉开着 → 一律不碰；
 *   其余遥控五键在这里消费掉（stopPropagation，不进冒泡的播放器快捷键）。
 *   原生 __nemoKey 路径不走这里（它自己先处理抽屉再落 handleShortcut → tvKey）。 */
function tvOnKeydown(e) {
  if (!TV.active || !e || e.isComposing) return;
  if (e.metaKey || e.ctrlKey || e.altKey) return;
  const tag = String((e.target && e.target.tagName) || '').toLowerCase();
  if (tag === 'input' || tag === 'textarea' || tag === 'select') return;
  const body = document.body;
  if (body && body.classList && body.classList.contains('settings-view')) {
    if (e.key === 'Escape') {
      e.preventDefault();
      e.stopPropagation();
      if (typeof closeTopDrawer === 'function') closeTopDrawer();
    }
    return;
  }
  if (typeof anyDrawerOpen === 'function' && anyDrawerOpen()) return;
  const a = tvMapKey(e.key);
  if (!a) return;
  e.preventDefault();
  e.stopPropagation();
  tvInput(a);
}

/* ---------------- 指针 ---------------- */
function tvOnOver(e) {
  if (!TV.active || !e.target || !e.target.closest) return;
  /* 顶层浮层开着：只认浮层里的行/按钮（悬停挪焦点），底下的卡片不跟手 */
  if (TV.ovl === 'theme') {
    const tr = e.target.closest('.tv-theme-row');
    if (tr) { const ti = +tr.dataset.i; if (ti !== TV.tfoc) { TV.tfoc = ti; tvOvlFocus(); } }
    return;
  }
  if (TV.ovl === 'exit') {
    const ab = e.target.closest('.tv-ask-btn');
    if (ab) { const ai = +ab.dataset.a; if (ai !== TV.askFoc) { TV.askFoc = ai; tvOvlFocus(); } }
    return;
  }
  const grow = e.target.closest('.tv-grp-row');
  if (grow && TV.gopen && (TV.mode === 'switch' || TV.mode === 'home')) {
    const gi = +grow.dataset.g;
    if (gi !== TV.gfoc) { TV.gfoc = gi; tvGrpFocus(); }
    return;
  }
  if (TV.gopen) return;   /* 分组浮层开着：底下的卡不跟手（首页还会触发预览切台） */
  const card = e.target.closest('.tv-card');
  if (!card) return;
  const i = +card.dataset.i;
  if (i === TV.foc && (TV.mode !== 'home' || TV.zone === 'list')) return;
  if (TV.mode === 'home') tvFocus(i, 'list');
  else if (TV.mode === 'switch' && i !== TV.foc) tvFocus(i, 'list');
}

function tvOnClick(e) {
  if (!TV.active || !e.target || !e.target.closest) return;
  /* 顶层浮层开着：只处理浮层（点行/按钮生效；点暗幕空白 = 关浮层） */
  if (TV.ovl === 'theme') {
    const tr = e.target.closest('.tv-theme-row');
    if (tr) { TV.tfoc = +tr.dataset.i; tvApplyTheme(TV_THEMES[TV.tfoc].v); return; }
    if (e.target.closest('#tvOvl')) tvCloseOvl();
    return;
  }
  if (TV.ovl === 'exit') {
    const ab = e.target.closest('.tv-ask-btn');
    if (ab) { TV.askFoc = +ab.dataset.a; tvAskChoose(); return; }
    if (e.target.closest('#tvOvl')) tvCloseOvl();
    return;
  }
  const grow = e.target.closest('.tv-grp-row');
  if (grow && TV.gopen) {
    TV.gfoc = +grow.dataset.g;
    tvApplyGroup();
    return;
  }
  if (TV.gopen) return;   /* 分组浮层开着：点到底下的卡不切台 */
  const card = e.target.closest('.tv-card');
  if (card) {
    const i = +card.dataset.i;
    if (TV.mode === 'home') { tvFocus(i, 'list'); tvWatch(); }
    else if (TV.mode === 'switch') { if (i !== TV.foc) tvFocus(i, 'list'); tvConfirmSwitch(); }
    return;
  }
  if (TV.mode === 'home' && e.target.closest('.tv-pv-hit')) tvWatch();
}

/* 播放态鼠标一动：HUD 藏了就再翻出来，亮着就重新计时（700ms 节流）。
   监听必须挂 window：2026-12-17 实测踩坑 —— 挂在 #tvRoot 上永远不触发，因为
   #tvRoot 是 pointer-events:none（只有卡片等子元素自己开了 auto），指针事件根本到不了它。 */
function tvOnMove() {
  if (!TV.active || TV.mode !== 'play') return;
  const now = Date.now();
  if (now - TV.hudAt < 700) return;
  TV.hudAt = now;
  const h = TV.root && TV.root.querySelector('#tvHud');
  if (h && h.classList.contains('tv-hud-off')) tvShowHud();
  else tvResetHud();
}

/* ---------------- 1s tick：时钟 + 列表源变脸 + 15s 刷节目 ---------------- */
function tvTick() {
  if (!TV.active) return;
  TV.tickN++;
  const t = tvClockText(new Date());
  const c = TV.root && TV.root.querySelector('#tvClock');
  if (c) c.textContent = t.hm;
  const d = TV.root && TV.root.querySelector('#tvDate');
  if (d) d.textContent = t.date;
  /* 列表源变脸（收藏/分类/停用源…）：每秒对一次签名，变了就整屏重建并尽量保住当前焦点。
     不订阅 EV.sourcesReloaded —— 那件事在 layer-probe 里是「恰好 1 个订阅者」的闸门（2026-12-17 踩到）。 */
  {
    const rows = tvRows();
    if (tvRowSig(rows) !== TV.rowSig) {
      const keep = TV.rows[TV.foc];
      TV.rows = rows;
      let ni = -1;
      if (keep && keep.ch) {
        for (let i = 0; i < rows.length; i++) if (rows[i].ch.url === keep.ch.url) { ni = i; break; }
      }
      TV.foc = ni >= 0 ? ni : Math.max(0, Math.min(rows.length - 1, TV.foc));
      tvRender();
      return;
    }
  }
  if (TV.tickN % 15 === 0) tvPaintProgs();
}

/* ---------------- 挂载 / 卸载 ---------------- */
function tvMount() {
  if (TV.root && TV.root.isConnected) return;
  let root = document.getElementById('tvRoot');
  if (!root) {
    root = document.createElement('div');
    root.id = 'tvRoot';
    root.hidden = true;
    root.innerHTML = '<div id="tvStage" class="tv-stage"></div><div id="tvOvl" class="tv-ovl" hidden></div><div id="tvOsd" class="tv-osd"></div>';
    document.body.appendChild(root);
  }
  TV.root = root;
  root.addEventListener('click', tvOnClick);
  root.addEventListener('pointerover', tvOnOver);
}

function tvActivate() {
  if (TV.active) return;
  tvMount();
  TV.active = true;
  TV.mode = 'home';
  TV.zone = 'list';
  TV.foc = 0;
  TV.gopen = false;
  TV.groups = [];
  TV.ovl = '';
  TV.tfoc = TV_THEMES.length - 1;
  TV.askFoc = 0;
  if (TV.root) TV.root.hidden = false;
  TV.rows = tvRows();
  TV.foc = tvCurIndex();
  tvRender();
  clearInterval(TV.clockTimer);
  TV.clockTimer = setInterval(tvTick, 1000);
}

function tvDeactivate() {
  clearInterval(TV.clockTimer); TV.clockTimer = null;
  clearTimeout(TV.zapTimer); clearTimeout(TV.hudTimer); clearTimeout(TV.osdTimer);
  if (!TV.active) return;
  TV.active = false;
  TV.ovl = '';
  if (TV.root) {
    const ov = TV.root.querySelector('#tvOvl');
    if (ov) { ov.hidden = true; ov.innerHTML = ''; }
    TV.root.hidden = true;
  }
  document.body.classList.remove('tv-home', 'tv-play', 'tv-switch', 'tv-pvfoc');
}

function tvApply() {
  const de = (typeof document !== 'undefined') ? document.documentElement : null;
  if (!de) return;
  const want = de.dataset.layout === 'tv' && (typeof window === 'undefined' || window.innerWidth > 960);
  if (want) tvActivate(); else tvDeactivate();
}

/* 入口：99-boot 在 bindAll() / boot() 之后调一次 */
function initTvMode() {
  if (TV.inited) return;
  if (typeof window === 'undefined' || typeof document === 'undefined' || !document.body) return;
  TV.inited = true;
  const de = document.documentElement;
  if (typeof MutationObserver === 'function') {
    TV.obs = new MutationObserver(function (muts) {
      for (let i = 0; i < muts.length; i++) {
        const m = muts[i];
        if (m.attributeName !== 'data-layout') continue;
        const now = de.dataset.layout;
        if (now === 'tv') {
          if (m.oldValue && m.oldValue !== 'tv') TV.prev = m.oldValue;
          TV.layoutOn = true;
        } else {
          TV.layoutOn = false;
        }
      }
      tvApply();
    });
    TV.obs.observe(de, { attributes: true, attributeFilter: ['data-layout'], attributeOldValue: true });
  }
  window.addEventListener('resize', function () { if (TV.layoutOn || TV.active) tvApply(); });
  window.addEventListener('pointermove', tvOnMove);
  /* 捕获阶段先手（见 tvOnKeydown 注释）：只负责分层与消费遥控五键 */
  document.addEventListener('keydown', tvOnKeydown, true);
  if (typeof bus === 'object' && bus && typeof bus.on === 'function' && typeof EV === 'object') {
    bus.on(EV.channelChanged, function () { if (TV.active) tvPaintCur(); });
    bus.on(EV.epgUpdated, function () { if (TV.active) tvPaintProgs(); });
  }
  TV.layoutOn = de.dataset.layout === 'tv';
  tvApply();
}
