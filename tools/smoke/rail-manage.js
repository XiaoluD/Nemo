#!/usr/bin/env node
/* 侧栏到顶 + 拖拽调宽 + 收起记忆（2026-12-12 四改新增）
 *
 * 为什么单独一个文件：这一轮四条改动里，只有「侧栏管理」是**新功能**而不是挪外观。
 * 新功能没有既有快照可回退，也没有既有断言会红 —— 不单独守，坏了没人知道。
 *
 * 守五件事：
 *  1. **到顶 + 同色**：`.rail` 是 position:fixed 贴 (0,0)、高 = 视口高，
 *     底色与顶栏是同一个计算值。这条用「和 topbar 比」而不是写死 rgb ——
 *     同色系是相对关系，写死颜色会在换皮肤那天变成假红。
 *  2. **--rail-w 是唯一宽度源**：顶栏与舞台的左缘必须**恰好**等于侧栏右缘。
 *     任何一处把 300 抄成字面量，这里立刻差几十像素。
 *  3. **拖得动且跟手**：拖 +80 → 宽 +80，顶栏/舞台同步右移（不是只动侧栏）。
 *  4. **松手才落盘、下次还在**：拖动中不许写 localStorage（一次拖几十帧会把
 *     localStorage 写爆），松手写一次；**刷新后宽度还是那个数**才是真记住。
 *  5. **上下限与双击复位 / 收起可逆**：拖到 -400 → 220（不是 0）、拖到 +1000 → 460；
 *     双击回 300；点图标轨「频道库」键 → 宽度 0 且顶栏贴左；再点顶栏展开键 → 回到原宽度。
 *  6. **图钉（2026-12-17）**：头顶 #railToggle 不再直接收栏，而是切 settings.railPinned ——
 *     默认已钉住（.rail-pin.on / aria-pressed=true）；点一下变 rail-unpinned 但栏还在；
 *     再点一下重新钉住。收起/展开走图标轨「频道库」键 #rb-list（#railExpand 已于 2026-12-17 晚删除）。
 *  7. **竖排重排（2026-12-17 晚）**：字标行下移到顶栏下沿（52–90，行高 38 · 选型 13 两行字标）
 *     → 搜索框（102–138）→ 分类下拉（150–186）行距统一 12；列表滚动框下沿 = 播放框下沿（视口高 − 60）。
 *
 * 用法：node tools/smoke/rail-manage.js http://127.0.0.1:39107
 */
const { chromium, executablePath } = require('./pw-launch.js');

const BASE = process.argv[2] || 'http://127.0.0.1:39107';
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/* 等启动遮罩 #boot 真正摘除再往下走（2026-12-16）。
   遮罩由 99-boot.js 摘：首帧 / video playing / 2.6s 超时兜底 → 加 .gone → transitionend 或 400ms 后 remove。
   原先写死 sleep(1600)，但本机与 CI 上启动普遍 ~3s，拖拽事件打在 #boot 上（elementFromPoint 返回它），
   五条拖拽断言全红 —— 不是功能回归。改成轮询「节点不在了」，上限 5s。 */
const waitBootGone = async (page) => {
  try {
    await page.waitForFunction(() => !document.getElementById('boot'), null, { timeout: 5000 });
  } catch (_) { /* 超时也继续：后续断言会如实报失败，不在这里吞掉 */ }
  await sleep(120);
};
let fail = 0;
const ok = (cond, label, extra) => {
  if (!cond) fail++;
  console.log((cond ? 'OK  ' : 'FAIL') + ' ' + label + (extra !== undefined ? ' — ' + extra : ''));
};

/* 一处取全量：宽度、三个左缘、底色、横拖条几何。
 * 全部走 getBoundingClientRect / getComputedStyle —— 不用 offsetLeft，
 * 那个在有 1px 边框的容器里会差 1px，而这里要判的正是「恰好相等」。 */
const probe = () => {
  const q = (s) => document.querySelector(s);
  const rect = (el) => (el ? el.getBoundingClientRect() : null);
  const rail = q('.rail');
  const top = q('.topbar');
  const layout = q('.layout');
  const rz = q('.rail-resizer');
  const rr = rect(rail);
  const tr = rect(top);
  const lr = rect(layout);
  const zr = rect(rz);
  const cs = (el) => (el ? getComputedStyle(el) : null);
  const railCs = cs(rail);
  const topCs = cs(top);
  return {
    varW: Math.round(parseFloat(getComputedStyle(document.documentElement).getPropertyValue('--rail-w')) || 0),
    /* 双轨（2026-12-16）：左侧多一条 64px 图标轨，`.rail` 让位到它右缘。
       一切「贴左 / 让位」的判据都以 vrailW 为原点，不再写死 0。 */
    vrailW: (() => {
      const el = document.querySelector('.rb-railbar');
      if (!el || getComputedStyle(el).display === 'none') return 0;
      const r = el.getBoundingClientRect();
      return Math.round(r.width);
    })(),
    rail: rr ? { left: Math.round(rr.left), top: Math.round(rr.top), w: Math.round(rr.width), h: Math.round(rr.height) } : null,
    topLeft: tr ? Math.round(tr.left) : -1,
    layoutLeft: lr ? Math.round(lr.left) : -1,
    vh: window.innerHeight,
    railBg: railCs ? railCs.backgroundColor : '',
    topBg: topCs ? topCs.backgroundColor : '',
    railPos: railCs ? railCs.position : '',
    /* 两个抽屉键的可见性（2026-12-12 五改）：收起键在侧栏头顶，展开键在顶栏左上角。
       display:none 的元素 offsetParent 是 null —— 这就是「人点不到」的判据。 */
    toggleVis: (() => { const b = document.getElementById('railToggle'); return !!(b && b.offsetParent !== null); })(),
    expandGone: !document.getElementById('railExpand'),
    resizer: zr ? { x: Math.round(zr.left + zr.width / 2), y: Math.round(zr.top + 200), w: Math.round(zr.width) } : null,
    collapsed: document.body.classList.contains('rail-collapsed'),
    unpinned: document.body.classList.contains('rail-unpinned'),
    pin: (() => {
      const t = document.getElementById('railToggle');
      return t ? { on: t.classList.contains('on'), aria: t.getAttribute('aria-pressed'), title: t.title } : null;
    })(),
    saved: (() => {
      try { return JSON.parse(localStorage.getItem('nemo-settings') || '{}'); } catch (_) { return {}; }
    })(),
    railDisplay: railCs ? railCs.display : '',
  };
};

(async () => {
  const browser = await chromium.launch({
    executablePath,
    headless: true, args: ['--no-first-run'],
  });
  const ctx = await browser.newContext({ viewport: { width: 1440, height: 900 } });
  await ctx.addInitScript(() => {
    try { document.cookie = 'nemo-auth-ok=ok; path=/'; } catch (_) { /* 隐私模式：下面会如实失败 */ }
  });
  const page = await ctx.newPage();
  const errs = [];
  page.on('pageerror', (e) => errs.push(String(e).slice(0, 160)));

  await page.goto(BASE, { waitUntil: 'domcontentloaded' });
  await waitBootGone(page);

  // ── 1. 默认态：到顶 / 同色 / 300 / 三处左缘对齐 ──────────────────────────
  /* 双轨（2026-12-16）：`.rail` 不再贴窗口左缘，而是贴在 64px 图标轨右缘；
     判据仍是「到顶 + 一竖到底」，左缘基准从 0 改成 vrailW。 */
  const s0 = await page.evaluate(probe);
  ok(s0.rail && s0.rail.left === s0.vrailW && s0.rail.top === 0, '频道库贴在图标轨右缘、顶到顶（fixed 到顶）',
    s0.rail ? `left ${s0.rail.left} / vrail ${s0.vrailW} / top ${s0.rail.top}` : '没找到 .rail');
  ok(s0.railPos === 'fixed', '定位是 fixed（不是靠 flex 排在顶栏下面）', s0.railPos);
  ok(s0.rail && Math.abs(s0.rail.h - s0.vh) <= 1, '频道库高度 = 视口高度（一竖到顶到底）',
    `rail ${s0.rail && s0.rail.h} / 视口 ${s0.vh}`);
  /* 同色系：比的是**关系**不是数值 —— 换皮肤时两边一起变，这条仍然绿；
     只有「侧栏被单独调成灰一档」才会红（那正是改造前的状态：--color-sidebar）。 */
  ok(s0.railBg === s0.topBg, '频道库与顶栏同一个底色（同色系）', `${s0.railBg} vs ${s0.topBg}`);
  ok(s0.varW === 300 && s0.rail.w === 300, '默认宽度 300（--rail-w 与实测一致）', `变量 ${s0.varW} / 实测 ${s0.rail.w}`);
  ok(s0.topLeft === s0.vrailW + s0.rail.w && s0.layoutLeft === s0.vrailW + s0.rail.w,
    '顶栏与舞台让出「图标轨 + 频道库」两段宽度',
    `topbar ${s0.topLeft} / layout ${s0.layoutLeft} / vrail ${s0.vrailW} + rail ${s0.rail.w}`);
  /* 抽屉键的位置契约（2026-12-12 五改，用户要求「把边栏管理图标放到边栏左侧」）：
     展开状态下只有侧栏头顶那颗收起键；顶栏左上角那颗展开键藏起来。 */
  ok(s0.toggleVis && s0.expandGone, '默认态：钉住键在频道库头顶；顶栏已无展开键（#railExpand 已删）',
    `railToggle ${s0.toggleVis} / railExpand 不存在 ${s0.expandGone}`);
  const headGeo = await page.evaluate(() => {
    const h = document.querySelector('.rail-head');
    const t = document.getElementById('railToggle');
    const rail = document.querySelector('.rail');
    if (!h || !t || !rail) return null;
    const hr = h.getBoundingClientRect();
    const tr = t.getBoundingClientRect();
    const rr = rail.getBoundingClientRect();
    const cs = getComputedStyle(h);
    const vis = (el) => !!(el && el.offsetParent !== null);
    /* 双轨（2026-12-16）：头顶只剩「频道库」标题 + 收起键；工具键都在左侧 64px 图标轨。
       这里量头顶行 + 图标轨全量（顺序/尺寸/横杠/纯图标/居中）。 */
    const rb = document.querySelector('.rb-railbar');
    const rbRect = rb ? rb.getBoundingClientRect() : null;
    const title = document.querySelector('.rail-head-title');
    const titleR = title ? title.getBoundingClientRect() : null;
    const sr = document.querySelector('.rail-search-row').getBoundingClientRect();
    const gr = document.querySelector('#groups').getBoundingClientRect();
    const lr = document.getElementById('list').getBoundingClientRect();
    const sc = document.querySelector('.screen').getBoundingClientRect();
    return {
      headH: Math.round(hr.height),
      headTop: Math.round(hr.top),
      searchTop: Math.round(sr.top), searchBottom: Math.round(sr.bottom),
      groupsTop: Math.round(gr.top), groupsBottom: Math.round(gr.bottom),
      listBottom: Math.round(lr.bottom), screenBottom: Math.round(sc.bottom),
      // 「到顶」的判据：这一排的底边正好等于顶栏底边 —— 两排图标同一条水平线
      topbarBottom: Math.round(document.querySelector('.topbar').getBoundingClientRect().bottom),
      headBottom: Math.round(hr.bottom),
      toggleX: Math.round(tr.left), toggleRight: Math.round(tr.right), toggleY: Math.round(tr.top),
      railLeft: Math.round(rr.left), railRight: Math.round(rr.right), railW: Math.round(rr.width),
      justify: cs.justifyContent,
      inRail: !!t.closest('.rail'),
      // 头顶可见控件数（双轨下只剩 railToggle）
      headVis: [document.getElementById('railToggle'), document.getElementById('themeToggle'), document.getElementById('notifyBtn')].filter(vis).length,
      headThemeVis: vis(document.getElementById('themeToggle')),
      headNotifyVis: vis(document.getElementById('notifyBtn')),
      titleShown: vis(title),
      titleText: title ? title.textContent.trim() : '',
      titleX: titleR ? Math.round(titleR.left) : -1,
      // 图标轨（vrail）全量：顺序 / 尺寸 / 横杠 / 纯图标（无文字）/ 整列垂直居中
      vr: rbRect ? { left: Math.round(rbRect.left), top: Math.round(rbRect.top), w: Math.round(rbRect.width), h: Math.round(rbRect.height) } : null,
      keys: [...document.querySelectorAll('.rb-railbar .rb')].map((el) => {
        const r = el.getBoundingClientRect();
        return { id: el.id, x: Math.round(r.left), y: Math.round(r.top), w: Math.round(r.width), h: Math.round(r.height), vis: vis(el) };
      }),
      divs: [...document.querySelectorAll('.rb-railbar .rb-div')].map((d) => { const r = d.getBoundingClientRect(); return { y: Math.round(r.top), h: Math.round(r.height), w: Math.round(r.width), vis: vis(d) }; }),
      labels: [...document.querySelectorAll('.rb-railbar .rb-lb')].filter(vis).length,
      textNodes: [...document.querySelectorAll('.rb-railbar .rb')].filter((el) => el.textContent.trim().length > 0).length,
      badges: document.querySelectorAll('.rb-railbar .rb-n, .rb-railbar .rb span').length,
      vh: window.innerHeight,
    };
  });
  ok(headGeo && headGeo.inRail, '抽屉键长在侧栏里（不是顶栏）', headGeo ? `inRail ${headGeo.inRail}` : '没找到节点');
  ok(headGeo && headGeo.headTop === headGeo.topbarBottom && headGeo.headH === 38,
    '字标行下移到顶栏下沿（顶 52 = 顶栏底，行高 38 · 选型 13 两行字标 36 +2）',
    headGeo ? `head 顶 ${headGeo.headTop} / 高 ${headGeo.headH} / topbar 底 ${headGeo.topbarBottom}` : '');
  /* 2026-12-28 P03 浮字无底：桌面直播态 .screen 铺到窗口底（信息条压在画面下沿 60px），
     所以列表滚动框下沿改为「画面下沿 − 60」—— 仍与 rail 的 60px 页脚带同线。 */
  ok(headGeo && headGeo.searchTop - headGeo.headBottom === 12 && headGeo.groupsTop - headGeo.searchBottom === 12
      && headGeo.listBottom === headGeo.screenBottom - 60,
    '竖排重排：频道库 → 搜索框 → 分类下拉行距统一 12；列表滚动框下沿在播放框下沿之上 60px（P03 浮字带）',
    headGeo ? `head 底 ${headGeo.headBottom} → search 顶 ${headGeo.searchTop}（${headGeo.searchTop - headGeo.headBottom}）→ groups 顶 ${headGeo.groupsTop}（${headGeo.groupsTop - headGeo.searchBottom}）/ list 底 ${headGeo.listBottom} vs screen 底 ${headGeo.screenBottom}` : '');
  ok(headGeo && headGeo.headVis === 1 && !headGeo.headThemeVis && !headGeo.headNotifyVis,
    '双轨：频道库头顶只剩收起键（外观/提醒已迁到图标轨）',
    headGeo ? `可见 ${headGeo.headVis} / theme ${headGeo.headThemeVis} / notify ${headGeo.headNotifyVis}` : '');
  ok(headGeo && headGeo.titleShown && /小丑鱼.*Nemo.*v\d+\.\d+\.\d+/.test(headGeo.titleText),
    '双轨：头顶左侧显示字标「小丑鱼·Nemo」+ 版本胶囊（取代「频道库」）',
    headGeo ? `title ${headGeo.titleText} @x ${headGeo.titleX}` : '');
  ok(headGeo && headGeo.toggleX > headGeo.railLeft + headGeo.railW / 2,
    '收起键仍在频道库右半边（不是左边）',
    headGeo ? `收起键 x ${headGeo.toggleX} / 栏 ${headGeo.railLeft}+${headGeo.railW}` : '');
  /* 图标轨（vrail）：2026-12-17 用户定 —— 排法 04 + 设置沉底：
     频道库 ｜ 收藏 · 最近 ｜ 指南 · 一起看 · 提醒（6 键 + 2 横杠，主区中心 = 黄金分割点），
     设置钉在轨道底边（距底 12px）；纯图标、无文字、无角标。 */
  const KEYS = 'rb-list,rb-fav,rb-recent,rb-epg,rb-watch,rb-notify,rb-settings';
  const vg = headGeo && headGeo.vr && headGeo.keys && headGeo.keys.length ? headGeo : null;
  const order = vg ? vg.keys.map((k) => k.id).join(',') : '';
  ok(vg && vg.vr.left === 0 && vg.vr.top === 0 && vg.vr.w === 64,
    '图标轨贴窗口左缘、宽 64 到顶',
    vg ? `rect ${vg.vr.left},${vg.vr.top} ${vg.vr.w}×${vg.vr.h}` : '没找到 .rb-railbar');
  ok(order === KEYS && vg.keys.every((k) => k.vis && k.w === 50 && k.h === 46
      && k.x >= vg.vr.left && k.x + k.w <= vg.vr.left + vg.vr.w),
    '图标轨 7 颗键 50×46 竖排可见：频道库 ｜ 收藏·最近 ｜ 指南·一起看·提醒，设置沉底',
    order);
  ok(vg && vg.divs && vg.divs.length === 2 && vg.divs.every((d) => d.vis)
      && vg.divs[0].y > vg.keys[0].y + vg.keys[0].h && vg.divs[0].y < vg.keys[1].y
      && vg.divs[1].y > vg.keys[2].y + vg.keys[2].h && vg.divs[1].y < vg.keys[3].y,
    '两条横杠：频道库 ｜ 收藏·最近 ｜ 指南（分组线）',
    vg && vg.divs ? vg.divs.map((d) => `div y ${d.y}`).join(' / ') : '');
  ok(vg && vg.labels === 0 && vg.textNodes === 0 && vg.badges === 0,
    '图标轨纯图标、无文字、无角标（.rb-lb 不显示、无文本节点、无 .rb-n）',
    vg ? `labels ${vg.labels} / text ${vg.textNodes} / badges ${vg.badges}` : '');
  const mainCenter = vg ? (vg.keys[0].y + vg.keys[5].y + vg.keys[5].h) / 2 : 0;
  ok(vg && Math.abs(mainCenter - vg.vh * 0.381966) <= 1.5,
    '主区 6 键中心落在黄金分割点（组中线 = 视口高 × 0.382）',
    vg ? `主区中线 ${Math.round(mainCenter)} / 黄金点 ${Math.round(vg.vh * 0.381966)}（视口中线 ${vg.vh / 2}）` : '');
  ok(vg && Math.abs((vg.keys[6].y + vg.keys[6].h) - (vg.vh - 12)) <= 1
      && vg.keys[6].y > vg.keys[5].y + vg.keys[5].h + 40,
    '设置钉在轨道底边（距底 12px，与主区拉开距离）',
    vg ? `设置底 ${vg.keys[6].y + vg.keys[6].h} / 视口 ${vg.vh} / 与提醒间隔 ${vg.keys[6].y - vg.keys[5].y - vg.keys[5].h}px` : '');

  // ── 2. 拖 +80：宽度跟手，顶栏/舞台同步，拖动中不落盘 ────────────────────
  if (!s0.resizer) {
    ok(false, '找得到宽度拖拽条 .rail-resizer');
  } else {
    const rz = s0.resizer;
    await page.mouse.move(rz.x, rz.y);
    await page.mouse.down();
    await page.mouse.move(rz.x + 40, rz.y, { steps: 4 });
    const mid = await page.evaluate(probe);
    // 拖动中：变量已经变了，但 localStorage 还是旧值 —— 这是「松手才落盘」的判据
    ok(mid.varW > 300 && (mid.saved.railWidth === undefined || mid.saved.railWidth === 300),
      '拖动中只改画面不改存储（松手才落盘）',
      `画面 ${mid.varW} / 存储 ${mid.saved.railWidth}`);
    await page.mouse.move(rz.x + 80, rz.y, { steps: 4 });
    await page.mouse.up();
    await sleep(120);
    const s1 = await page.evaluate(probe);
    ok(Math.abs(s1.rail.w - 380) <= 2, '往右拖 80 → 侧栏宽 300 → 380', `实际 ${s1.rail.w}`);
    ok(s1.topLeft === s1.vrailW + s1.rail.w && s1.layoutLeft === s1.vrailW + s1.rail.w,
      '拖动时顶栏与舞台跟着走（不是只动频道库；左缘 = 图标轨 64 + 频道库宽）',
      `topbar ${s1.topLeft} / layout ${s1.layoutLeft} / ${s1.vrailW} + ${s1.rail.w}`);
    ok(s1.saved.railWidth === s1.rail.w, '松手后宽度写进设置', `存储 ${s1.saved.railWidth}`);

    // ── 3. 上下限 ────────────────────────────────────────────────────────
    await page.mouse.move(rz.x + 80, rz.y);
    await page.mouse.down();
    await page.mouse.move(rz.x - 400, rz.y, { steps: 8 });
    await page.mouse.up();
    await sleep(100);
    const lo = await page.evaluate(probe);
    ok(lo.rail.w === 220, '拖到最左收边在 220（不会拖成 0）', `实际 ${lo.rail.w}`);

    /* 收边到 220 之后热区本身也跟着右移了（它贴在 .rail 右缘），
       起点必须按**新**位置重新取，不能沿用上一轮的 x —— 沿用会按空处，
       手势根本没开始，宽度原地不动（第一版就是这么红在这条上的）。 */
    await page.mouse.move(lo.resizer.x, rz.y);
    await page.mouse.down();
    await page.mouse.move(lo.resizer.x + 900, rz.y, { steps: 10 });
    await page.mouse.up();
    await sleep(100);
    const hi = await page.evaluate(probe);
    ok(hi.rail.w === 460, '拖到最右收边在 460（不会把舞台挤没）', `实际 ${hi.rail.w}`);

    // ── 4. 双击复位 ──────────────────────────────────────────────────────
    const rz2 = hi.resizer;
    await page.mouse.click(rz2.x, rz2.y, { clickCount: 2 });
    await sleep(120);
    const r0 = await page.evaluate(probe);
    ok(r0.rail.w === 300, '双击拖拽条复位到 300', `实际 ${r0.rail.w}`);
  }

  // ── 5a. 图钉：默认已钉住；点 #railToggle 只取消钉住、不收起中间栏；再点重新钉住 ──
  const pin0 = await page.evaluate(probe);
  ok(pin0.pin && pin0.pin.on && pin0.pin.aria === 'true' && /已钉住/.test(pin0.pin.title) && !pin0.unpinned,
    '图钉键默认「已钉住」（.rail-pin.on / aria-pressed=true / title 已钉住频道库）',
    pin0.pin ? `${pin0.pin.title} / aria ${pin0.pin.aria}` : '缺 #railToggle');
  await page.evaluate(() => { const t = document.getElementById('railToggle'); if (t) t.click(); });
  await sleep(160);
  const pin1 = await page.evaluate(probe);
  ok(pin1.unpinned && pin1.pin && !pin1.pin.on && pin1.pin.aria === 'false' && /未钉住/.test(pin1.pin.title)
      && !pin1.collapsed && pin1.rail && pin1.rail.w === 300 && pin1.saved.railPinned === false,
    '点 #railToggle → 取消钉住（rail-unpinned / aria=false / 存储 railPinned=false），频道库仍在、不收起',
    `body unpinned ${pin1.unpinned} / collapsed ${pin1.collapsed} / rail w ${pin1.rail && pin1.rail.w} / 存储 ${pin1.saved.railPinned}`);
  await page.evaluate(() => { const t = document.getElementById('railToggle'); if (t) t.click(); });
  await sleep(160);
  const pin2 = await page.evaluate(probe);
  ok(!pin2.unpinned && pin2.pin && pin2.pin.on && pin2.pin.aria === 'true' && pin2.saved.railPinned === true,
    '再点 #railToggle → 重新钉住（.on / aria=true / 存储 railPinned=true）',
    `aria ${pin2.pin && pin2.pin.aria} / 存储 ${pin2.saved.railPinned}`);

  // ── 5b. 收起 / 记忆（刷新后还在）──────────────────────────────────────────
  /* 2026-12-17：收起改走图标轨「频道库」键（#rb-list → toggleRailCollapse）。
     #railToggle 已经是图钉键（上面刚验过它只切 railPinned，不再收栏）。 */
  await page.evaluate(() => {
    const b = document.getElementById('rb-list');
    if (b) b.click();
  });
  await sleep(160);
  const c = await page.evaluate(probe);
  ok(c.collapsed && c.railDisplay === 'none', '点图标轨「频道库」键 → 频道库收起', `display ${c.railDisplay}`);
  /* 双轨下「收起」只收频道库这一列：图标轨常驻，所以顶栏/舞台落在 64 而不是 0。 */
  ok(c.topLeft === c.vrailW && c.layoutLeft === c.vrailW, '收起后顶栏与舞台贴到图标轨右缘（64px，不留空档）',
    `topbar ${c.topLeft} / layout ${c.layoutLeft} / vrail ${c.vrailW}`);
  ok(c.saved.railCollapsed === true, '收起状态写进设置', String(c.saved.railCollapsed));
  /* 五改的关键一条：收起键住在侧栏里，侧栏一藏它也跟着没了 ——
     必须同时出现顶栏左上角的展开键，否则「收得起、展不开」。
     反过来说：这两颗键**永远不该同时可见**（同时可见会读成两个不同的按钮）。 */
  ok(!c.toggleVis && c.expandGone, '收起后：侧栏里那颗键跟着不可见；顶栏没有展开键（展开走图标轨「频道库」键）',
    `railToggle ${c.toggleVis} / railExpand 不存在 ${c.expandGone}`);

  await page.reload({ waitUntil: 'domcontentloaded' });
  await waitBootGone(page);
  const re = await page.evaluate(probe);
  ok(re.collapsed && re.topLeft === re.vrailW, '刷新后仍然是收起（记忆生效）', `collapsed ${re.collapsed} / topbar ${re.topLeft} / vrail ${re.vrailW}`);
  ok(re.saved.railWidth === 300, '收起不会把宽度清掉（宽度与收起是两个状态）', `存储宽度 ${re.saved.railWidth}`);
  ok(!re.toggleVis && re.expandGone, '刷新后仍是收起：侧栏里的键不可见、顶栏也没有展开键',
    `railToggle ${re.toggleVis} / railExpand 不存在 ${re.expandGone}`);

  // 展开走**人真正点得到的那颗**：图标轨「频道库」键（#railExpand 已于 2026-12-17 晚删除）
  await page.evaluate(() => {
    const t = document.getElementById('rb-list');
    if (t) t.click();
  });
  await sleep(160);
  const back = await page.evaluate(probe);
  ok(!back.collapsed && back.rail.w === 300, '再点一次 → 展开且回到记忆的 300（可逆）',
    `width ${back.rail.w}`);
  ok(back.toggleVis && back.expandGone, '展开后：头顶键回到侧栏，顶栏始终没有展开键',
    `railToggle ${back.toggleVis} / railExpand 不存在 ${back.expandGone}`);

  // ── 6. 外观切换（2026-12-12 五改；2026-12-16 用户定：轨道只留 8 颗图标 ——
  //      外观键不再上轨，切外观走「设置 → 外观」，底层 #themeToggle 仍在 DOM 里被设置页驱动）
  const readThemeBtn = () => page.evaluate(() => {
    const base = document.getElementById('themeToggle');
    const pb = base && base.querySelector('svg');
    return {
      theme: document.documentElement.dataset.theme,
      label: base ? base.getAttribute('aria-label') : '',
      d: pb ? pb.innerHTML : '',
      svgN: base ? base.querySelectorAll('svg').length : 0,
      saved: (() => {
        try { return JSON.parse(localStorage.getItem('nemo-settings') || '{}').theme; } catch (_) { return '?'; }
      })(),
    };
  });
  const t0 = await readThemeBtn();
  ok(t0.svgN === 1, '底层外观键仍有一颗图标（设置页外观切换的真相源）', `svg ${t0.svgN}`);
  await page.evaluate(() => { const b = document.getElementById('themeToggle'); if (b) b.click(); });
  await sleep(220);
  const t1 = await readThemeBtn();
  ok(t1.theme !== t0.theme, '切换外观 → data-theme 真的翻了',
    `${t0.theme} → ${t1.theme}`);
  ok(t1.d !== t0.d, '图标跟着换（浅色时是月亮，深色时是太阳）', '路径已变');
  ok(/浅色/.test(t1.label) !== /浅色/.test(t0.label), '可访问名同步（切换到浅色 / 切换到深色）',
    `${t0.label} → ${t1.label}`);
  ok(t1.saved === t1.theme, '选择写进设置（刷新后仍是这个外观）', `存储 ${t1.saved}`);
  await page.evaluate(() => { const b = document.getElementById('themeToggle'); if (b) b.click(); });
  await sleep(220);
  const t2 = await readThemeBtn();
  ok(t2.theme === t0.theme, '再切一次 → 回到原来的外观（可逆，不把主题留给后面的用例）',
    `${t1.theme} → ${t2.theme}`);

  ok(errs.length === 0, 'pageerror 为 0', errs.join(' | ') || '0');
  console.log(fail === 0 ? '\nRAIL-MANAGE: OK' : `\nRAIL-MANAGE: FAIL（${fail} 条）`);
  await browser.close();
  process.exit(fail === 0 ? 0 : 1);
})();
