#!/usr/bin/env node
/* 节目指南工作区 UI 冒烟（GUIDE-AI，2026-12-16）
 *
 * 覆盖不依赖 AI 的那半张工作区：入口（侧栏节目指南键）、头部（分类下拉=全部频道+清单里真实存在的分类（2026-12-27 修，不再列写死的 CATS）/
 * 计数 / 日期 / 今天明天 / 缩放 / 现在 / AI 栏开关）、网格（选中 / 已预约角标 /
 * >60 行提示）、分类切换保留滚动与选中、下拉里无空分类（空态三件套不可达）、AI 栏折叠持久化、
 * 选中条预约↔取消、关闭与菜单命令重开、guideAI=false 回退旧单抽屉、窄屏 AI 栏收窄。
 *
 * 做法：与 ai-protocol 一样断外网 + 注入内存 EPG（每个频道一档正在播 + 两档未来），
 * 不碰真实网络 → 结果确定。
 * 用法：node tools/smoke/guide-workspace.js http://127.0.0.1:39199
 */
const { chromium, executablePath } = require('./pw-launch.js');

const BASE = process.argv[2] || 'http://127.0.0.1:39107';
let fail = 0;
const ok = (cond, label, extra) => {
  if (!cond) fail++;
  console.log((cond ? 'OK  ' : 'FAIL') + ' ' + label + (extra !== undefined ? ' — ' + extra : ''));
};
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

(async () => {
  const browser = await chromium.launch({ executablePath, headless: true, args: ['--no-first-run'] });
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
  const errors = [];
  page.on('pageerror', (e) => errors.push(String(e)));
  await page.route('**/*', (route) => {
    const u = route.request().url();
    if (u.startsWith(BASE) || u.startsWith('http://127.0.0.1') || u.startsWith('http://localhost')) return route.continue();
    return route.abort();
  });
  await page.addInitScript(() => {
    try {
      ['nemo-book-list', 'nemo-settings', 'nemo-guide-share', 'nemo-ai-chat'].forEach((k) => localStorage.removeItem(k));
    } catch (e) {}
  });
  await page.goto(BASE + '/', { waitUntil: 'domcontentloaded' });
  await page.waitForFunction(() => document.querySelectorAll('#list .chan').length > 0, null, { timeout: 15000 });
  await page.addScriptTag({ content: 'window.__R = { state, settings, saveSettings, loadBook, saveBook, normName, pickDefaultItem, epgAddresses, CATS: (typeof CATS !== "undefined" ? CATS : []) };' });

  const setup = await page.evaluate(() => {
    const R = window.__R;
    const now = Date.now(), min = 60000;
    const liveStart = Math.floor((now - 20 * min) / min) * min;
    /* 「晚场节目」要落在今天网格的时间窗内才会建 .eg-block（85 窗口化：p.start >= winEnd 的块不画）。
       今天窗在当天 24:00 被截断，原先固定 now+2h 在 22:00 之后就越到次日 → `.eg-block.next` 消失，
       「缩放变宽 / 点块选中」等断言整段连带失败（2026-12-16 22:11 复现）。改为夹到当天窗内。 */
    const dayEnd = new Date(now).setHours(24, 0, 0, 0);
    let base = Math.ceil((now + 2 * 3600000) / min) * min;
    if (base > dayEnd - 10 * min) base = Math.floor((dayEnd - 10 * min) / min) * min;
    if (base <= now) base = Math.min(Math.ceil((now + 5 * min) / min) * min, dayEnd - 2 * min);
    const map = new Map();
    R.state.aggregated.forEach((a, i) => {
      const live = { start: liveStart, stop: liveStart + 120 * min, title: '正在播·' + a.name, desc: '' };
      const f1 = { start: base, stop: base + 60 * min, title: '晚场节目·' + a.name, desc: '' };
      const f2 = { start: base + 120 * min, stop: base + 150 * min, title: '夜间节目·' + a.name, desc: '' };
      const list = [live, f1, f2];
      const pick = R.pickDefaultItem(a);
      map.set(R.normName(pick.ch.name), list);
      map.set(R.normName(a.name), list);
    });
    R.state.epg = { map, fetchedAt: now, from: R.epgAddresses().join('|') };
    const cats = [];
    R.state.aggregated.forEach((a) => { if (a.cat && cats.indexOf(a.cat) < 0) cats.push(a.cat); });
    const miss = R.CATS.find((c) => cats.indexOf(c) < 0) || '';
    const present = R.CATS.find((c) => cats.indexOf(c) >= 0) || cats[0] || '';
    const total = R.state.aggregated.length;
    return { total, cats, miss, present, firstCat: R.state.aggregated[0] ? R.state.aggregated[0].cat : '' };
  });
  ok(setup.total > 10, '频道清单已就绪', '聚合 ' + setup.total + ' 个频道，' + setup.cats.length + ' 个分类');

  // ---------- 1. 侧栏节目指南键打开工作区 ----------
  const entry = await page.evaluate(() => {
    const b = document.querySelector('#rail [data-guide]');
    if (!b) return { exists: false };
    b.click();
    return { exists: true };
  });
  ok(entry.exists === true, '侧栏报文入口 .qbtn[data-guide] 存在且可点');
  await page.waitForSelector('#guideRoot:not([hidden])', { timeout: 5000 });
  await sleep(200);

  const head = await page.evaluate(() => {
    const R = window.__R;
    const legacy = document.querySelector('#epgGridScrim .epg-grid-panel');
    const opts = [...document.querySelectorAll('#gCategory option')].map((o) => ({ v: o.value, t: o.textContent }));
    const scroll = document.getElementById('egScroll');
    const rows = document.querySelectorAll('#egGrid .eg-row').length;
    const blocks = document.querySelectorAll('#egGrid .eg-block');
    const cap = document.getElementById('gCapNote');
    return {
      scrimOpen: !document.getElementById('epgGridScrim').hidden,
      legacyOff: legacy.classList.contains('guide-legacy-off'),
      legacyDisplay: getComputedStyle(legacy).display,
      scrollInGuide: scroll && scroll.closest('.guide-gridwrap') !== null,
      detailDisplay: getComputedStyle(document.getElementById('egDetail')).display,
      optCount: opts.length, opt0: opts[0], optLast: opts[opts.length - 1], optT: opts.map((o) => o.t),
      cat: document.getElementById('gCategory').value,
      count: document.getElementById('gCatCount').textContent,
      date: document.getElementById('gDateLabel').textContent,
      day: document.getElementById('gDayLabel').textContent,
      zoom: document.getElementById('gZoom').textContent,
      aiPressed: document.getElementById('gAiToggle').getAttribute('aria-pressed'),
      aiOn: document.getElementById('gAiToggle').classList.contains('on'),
      rows, blocks: blocks.length,
      nowBlocks: document.querySelectorAll('#egGrid .eg-block.now').length,
      selected: document.querySelectorAll('#egGrid .eg-block.selected').length,
      capHidden: cap.hidden, capText: cap.textContent,
      capNote: R.state.aggregated.length > 60,
      aiWidth: Math.round(document.getElementById('guideAiCol').getBoundingClientRect().width),
      rootW: Math.round(document.getElementById('guideRoot').getBoundingClientRect().width),
      rowCount: Math.round(document.getElementById('guideRoot').getBoundingClientRect().height),
    };
  });
  ok(head.scrimOpen === true && head.legacyOff === true && head.legacyDisplay === 'none', '工作区复用 #epgGridScrim，旧面板 .guide-legacy-off 隐藏');
  ok(head.scrollInGuide === true && head.detailDisplay !== 'none', '#egScroll 搬到工作区；详情条恢复为左下悬浮卡（不占网格布局位）');
  /* 2026-12-27 修：下拉改列「清单里真实存在的分类」（guideCatList），不再遍历写死的 CATS
     （旧断言要求 12 项、末项「其他」—— 那恰是用户报障的根因：写死分类里两个根本不存在）。
     这里守新契约：首项全部频道、其余 = 真实分类集合（顺序可不同，按集合比）、项数 = 1 + 分类数。 */
  ok(head.optCount === 1 + setup.cats.length && head.opt0.v === 'all' && head.opt0.t === '全部频道'
      && JSON.stringify(head.optT.slice(1).slice().sort()) === JSON.stringify(setup.cats.slice().sort()),
    '分类下拉 = 全部频道 + 清单里真实存在的分类（不列写死的空分类）',
    head.optCount + ' 项：' + head.optT.join(' / '));
  ok(head.cat === 'all' && /^共 \d+ 个频道 · \d+ 个有节目单$/.test(head.count), '默认「全部频道」并显示计数（频道数 · 有节目单数）', head.count);
  ok(/^\d+月\d+日 周[日一二三四五六]$/.test(head.date) && head.day === '今天' && head.zoom === '缩放：粗',
    '头部日期/今天/缩放文案', `${head.date} · ${head.day} · ${head.zoom}`);
  ok(head.aiPressed === 'true' && head.aiOn === true, 'AI 栏开关默认展开');
  ok(head.rows === Math.min(60, setup.total) && head.blocks > 0, '网格行数 = min(60, 有节目表频道数)', `${head.rows} 行 / ${head.blocks} 块`);
  ok(head.nowBlocks > 0 && head.selected === 1, '打开即选中首播节目（≥1 档正在播，选中恰好 1 块）', `now=${head.nowBlocks} sel=${head.selected}`);
  ok(head.capHidden === !head.capNote && (!head.capNote || /仅显示前 60 个有节目单的频道（共 \d+ 个）/.test(head.capText)),
    '>60 行时显示上限提示，否则隐藏', head.capNote ? head.capText : 'hidden');
  ok(Math.abs(head.aiWidth - 372) <= 1 && head.rootW <= 1440, '1440 宽下 AI 栏 372px、工作区不超视口', `${head.aiWidth}px / root ${head.rootW}px`);

  // ---------- 1b. GUIDE-VIEW：工作区 = 主界面视图（停靠顶栏下/频道栏右、无遮罩、与设置视图互斥） ----------
  const view = await page.evaluate(() => {
    const sc = document.getElementById('epgGridScrim');
    const root = document.getElementById('guideRoot');
    const rail = document.getElementById('rail');
    const sr = sc.getBoundingClientRect(), rr = root.getBoundingClientRect(), rl = rail.getBoundingClientRect();
    const cs = getComputedStyle(sc);
    const gb = document.querySelector('#rail [data-guide]');
    /* 2026-12-17：body 底不再是纯色 —— 非原生网页壳换成了同色系极浅对角染色（shell-wash 渐变），
       getComputedStyle(body).backgroundColor 恒为透明，拿它比会永远失败。遮罩要的是「同主界面底色」
       → 直接拿 --color-bg 的实际计算值（探针元素）与 guideRoot 的底色一起对齐。 */
    const probe = document.createElement('div');
    probe.style.cssText = 'position:absolute;visibility:hidden;background:var(--color-bg)';
    document.body.appendChild(probe);
    const bgToken = getComputedStyle(probe).backgroundColor;
    probe.remove();
    return {
      bodyCls: document.body.classList.contains('guide-view'),
      settingsCls: document.body.classList.contains('settings-view'),
      bg: cs.backgroundColor, bgToken, rootBg: getComputedStyle(root).backgroundColor,
      top: Math.round(sr.top), left: Math.round(sr.left), right: Math.round(sr.right), bottom: Math.round(sr.bottom),
      railRight: Math.round(rl.right), vw: window.innerWidth, vh: window.innerHeight,
      rW: Math.round(rr.width), rH: Math.round(rr.height), sW: Math.round(sr.width), sH: Math.round(sr.height),
      radius: getComputedStyle(root).borderRadius, shadow: getComputedStyle(root).boxShadow,
      pressed: gb ? gb.getAttribute('aria-pressed') : null,
    };
  });
  ok(view.bodyCls === true && view.settingsCls === false, '工作区打开 = body.guide-view（视图态，非设置视图）');
  ok(view.top === 144 && view.left === view.railRight && view.right === view.vw && view.bottom === view.vh,
    '停靠在顶栏 + 预览栏（52 + 92 = 144）下、频道栏右侧（无全屏遮罩；顶栏/频道栏原地不动）',
    `top=${view.top} left=${view.left}=rail右${view.railRight} right=${view.right}/${view.vw} bottom=${view.bottom}/${view.vh}`);
  ok(view.bg === view.bgToken && view.rootBg === view.bgToken,
    '遮罩底色换成主界面底色（= --color-bg，不再压暗）', `scrim ${view.bg} / root ${view.rootBg} / token ${view.bgToken}`);
  ok(view.rW === view.sW && view.rH === view.sH && view.radius === '0px' && view.shadow === 'none',
    '#guideRoot 铺满内容区（去圆角/阴影）', `${view.rW}×${view.rH}（scrim ${view.sW}×${view.sH}） r=${view.radius}`);
  ok(view.pressed === 'true', '侧栏节目指南键标为当前页（aria-pressed=true）');

  // 视图互斥：点设置齿轮 → 设置视图接管、节目指南收走；再开节目指南 → 反过来
  const mutex = await page.evaluate(async () => {
    document.getElementById('settingsBtn').click();
    await new Promise((r) => setTimeout(r, 120));
    const a = {
      settingsView: document.body.classList.contains('settings-view'),
      guideView: document.body.classList.contains('guide-view'),
      scrimHidden: document.getElementById('epgGridScrim').hidden,
      settingsOpen: !document.getElementById('settingsScrim').hidden,
    };
    openGuide({});
    await new Promise((r) => setTimeout(r, 150));
    const b = {
      settingsView: document.body.classList.contains('settings-view'),
      guideView: document.body.classList.contains('guide-view'),
      settingsHidden: document.getElementById('settingsScrim').hidden,
      scrimOpen: !document.getElementById('epgGridScrim').hidden,
    };
    return { a, b };
  });
  ok(mutex.a.settingsView && !mutex.a.guideView && mutex.a.scrimHidden && mutex.a.settingsOpen,
    '打开设置视图时自动收起节目指南视图（互斥）');
  ok(mutex.b.guideView && !mutex.b.settingsView && mutex.b.settingsHidden && mutex.b.scrimOpen,
    '打开节目指南视图时自动收起设置视图（互斥）');

  // ---------- 2. 切到存在的分类：行全部属于该分类、计数换口径、滚动保留、选中跨分类保留 ----------
  const catRes = await page.evaluate(async (cat) => {
    const scroll = document.getElementById('egScroll');
    scroll.scrollLeft = 40; scroll.scrollTop = 20;
    const sx = scroll.scrollLeft, sy = scroll.scrollTop;
    const selBefore = document.querySelector('#egGrid .eg-block.selected');
    const selCat = selBefore ? selBefore.dataset.cat : '';
    const sl = document.getElementById('gCategory');
    sl.value = cat;
    sl.dispatchEvent(new Event('change', { bubbles: true }));
    await new Promise((r) => setTimeout(r, 120));
    const blocks = [...document.querySelectorAll('#egGrid .eg-block')];
    const wrong = blocks.filter((b) => b.dataset.cat !== cat).length;
    const selAfter = document.querySelector('#egGrid .eg-block.selected');
    const bar = document.getElementById('gapSel');
    return {
      rows: document.querySelectorAll('#egGrid .eg-row').length,
      blocks: blocks.length, wrong,
      count: document.getElementById('gCatCount').textContent,
      sx: scroll.scrollLeft, sy: scroll.scrollTop, before: [sx, sy],
      selBeforeCat: selCat,
      selAfter: !!selAfter,
      stillSelectedAcrossCat: selCat === cat,
      barVisible: !bar.hidden,
      barWarn: /当前分类下不显示/.test(bar.textContent),
      barTitle: (bar.querySelector('.gs-title') || {}).textContent || '',
    };
  }, setup.present);
  ok(catRes.rows > 0 && catRes.blocks > 0 && catRes.wrong === 0, `分类「${setup.present}」下只显示该分类节目块`, `${catRes.blocks} 块，越界 ${catRes.wrong}`);
  const catCountM = /^「(.+?)」· (\d+) 个频道 · (\d+) 个有节目单$/.exec(catRes.count) || [];
  ok(catCountM[1] === setup.present && Number(catCountM[2]) >= catRes.rows && Number(catCountM[3]) === catRes.rows,
    '分类计数 = 「「X」· 该分类频道数 个频道 · 有节目单数 个有节目单」', catRes.count);
  ok(catRes.sx === catRes.before[0] && catRes.sy === catRes.before[1], '切换分类保留滚动位置', `${catRes.before.join(',')} → ${catRes.sx},${catRes.sy}`);
  if (catRes.stillSelectedAcrossCat) {
    ok(catRes.selAfter === true && catRes.barVisible === true && catRes.barWarn === false, '同分类内选中保持（网格高亮 + 选中条）');
  } else {
    ok(catRes.selAfter === false && catRes.barVisible === true && catRes.barWarn === true,
      '跨分类保留选中：网格不高亮，选中条标注「当前分类下不显示」', catRes.barTitle.trim());
  }

  // ---------- 3. 空分类从下拉里不可达（2026-12-27 修）----------
  /* 旧版在这里挑一个「清单里没有的 CATS 项」当初空分类，去验空态三件套 + 「查看全部频道」。
     12-27 修后下拉只列真实存在的分类（guideCatList），空分类根本选不到 —— 旧断言给 select
     赋一个不存在的 value 只会得到空字符串，5 条全红。改为守新契约：下拉里每个真实分类
     选中后都有行、都没有 .g-empty；最后切回全部并恢复网格。 */
  const catsRes = await page.evaluate(async (cats) => {
    const sl = document.getElementById('gCategory');
    const out = [];
    for (const c of cats) {
      sl.value = c;
      sl.dispatchEvent(new Event('change', { bubbles: true }));
      await new Promise((r) => setTimeout(r, 100));
      out.push([c, document.querySelectorAll('#egGrid .eg-row').length, !!document.querySelector('#egGrid .g-empty')]);
    }
    sl.value = 'all';
    sl.dispatchEvent(new Event('change', { bubbles: true }));
    await new Promise((r) => setTimeout(r, 100));
    return { out, all: document.querySelectorAll('#egGrid .eg-row').length, cur: sl.value,
      count: document.getElementById('gCatCount').textContent };
  }, setup.cats);
  ok(catsRes.out.length === setup.cats.length && catsRes.out.every((r) => r[1] > 0 && !r[2]),
    '下拉里每个分类都有频道、不出现空分类（空态三件套不可从下拉触发）',
    catsRes.out.map((r) => r[0] + ':' + r[1]).join(' · '));
  ok(catsRes.all > 0 && catsRes.cur === 'all' && /^共 \d+ 个频道 · \d+ 个有节目单$/.test(catsRes.count),
    '切回「全部频道」恢复整张网格', `${catsRes.all} 行 · ${catsRes.count}`);

  // ---------- 4. 缩放 / 翻日 / 现在 ----------
  const zoom = await page.evaluate(async () => {
    const bw = () => Math.round(parseFloat((document.querySelector('#egGrid .eg-block.next') || { style: {} }).style.width || '0'));
    const z = document.getElementById('gZoom');
    const b0 = bw();
    z.click(); await new Promise((r) => setTimeout(r, 80));
    const out = { b0, lbl1: z.textContent, b1: bw() };
    z.click(); await new Promise((r) => setTimeout(r, 80));
    out.lbl2 = z.textContent; out.b2 = bw();
    return out;
  });
  ok(zoom.lbl1 === '缩放：细' && zoom.b1 > zoom.b0 * 1.5, '点「缩放」切细粒度：同长度节目块变宽（3→6 px/min）', `块宽 ${zoom.b0}→${zoom.b1}`);
  ok(zoom.lbl2 === '缩放：粗' && zoom.b2 === zoom.b0, '再点切回粗粒度', `${zoom.lbl2} 块宽 ${zoom.b2}`);

  const day = await page.evaluate(async () => {
    const out = {};
    document.getElementById('gDayNext').click();
    await new Promise((r) => setTimeout(r, 120));
    out.nextLabel = document.getElementById('gDayLabel').textContent;
    out.nextRows = document.querySelectorAll('#egGrid .eg-row').length;
    out.nextPastSel = document.querySelectorAll('#egGrid .eg-block.selected').length;
    document.getElementById('gDayPrev').click();
    await new Promise((r) => setTimeout(r, 120));
    out.backLabel = document.getElementById('gDayLabel').textContent;
    const sc = document.getElementById('egScroll');
    sc.scrollLeft = 600;
    document.getElementById('gNow').click();
    await new Promise((r) => setTimeout(r, 60));
    out.afterNow = document.getElementById('gDayLabel').textContent;
    out.scrollLeft = sc.scrollLeft;
    out.nowVisible = (() => {
      const n = document.querySelector('#egGrid .eg-nowline');
      if (!n) return false;
      const l = parseFloat(n.style.left) || 0;
      return l >= sc.scrollLeft && l <= sc.scrollLeft + sc.clientWidth;
    })();
    return out;
  });
  ok(day.nextLabel !== '今天' && day.nextRows > 0, '「后一天」切到明天（行照常渲染）', `${day.nextLabel} · ${day.nextRows} 行`);
  ok(day.backLabel === '今天' && day.afterNow === '今天' && day.nowVisible === true, '「前一天」回到今天，「现在」把 now 线滚进视口', 'scrollLeft=' + Math.round(day.scrollLeft));

  // ---------- 5. 选中节目：点块 → 选中条；预约 ↔ 取消预约 联动预约表与角标 ----------
  const sel = await page.evaluate(async () => {
    // 选一个未来的块（next），避免和正在播的首播块混
    const blk = document.querySelector('#egGrid .eg-block.next');
    if (!blk) return { found: false };
    blk.click();
    await new Promise((r) => setTimeout(r, 80));
    const bar = document.getElementById('gapSel');
    const out = {
      found: true,
      t: blk.dataset.t,
      selected: document.querySelectorAll('#egGrid .eg-block.selected').length,
      selT: (document.querySelector('#egGrid .eg-block.selected') || { dataset: {} }).dataset.t || '',
      barVisible: !bar.hidden,
      barTitle: (bar.querySelector('.gs-title') || {}).textContent || '',
      barSub: (bar.querySelector('.gs-sub') || {}).textContent || '',
      bookBtn: (document.getElementById('gapSelBook') || {}).textContent || '',
    };
    // 点「问 AI 这个节目」：输入框被预填并聚焦
    document.getElementById('gapSelAsk').click();
    out.inputVal = document.getElementById('gapInput').value;
    out.focusedInput = document.activeElement === document.getElementById('gapInput');
    // 预约
    document.getElementById('gapSelBook').click();
    await new Promise((r) => setTimeout(r, 150));
    out.afterBookBtn = (document.getElementById('gapSelBook') || {}).textContent || '';
    out.rows = document.querySelectorAll('#gbtList .bt-row').length;
    out.rowTitle = (document.querySelector('#gbtList .bt-title') || {}).textContent || '';
    out.rowSelected = document.querySelectorAll('#gbtList .bt-row.selected').length;
    out.booked = document.querySelectorAll('#egGrid .eg-block.booked').length;
    out.badges = document.querySelectorAll('#egGrid .eg-bk').length;
    out.bookLen = window.__R.loadBook().length;
    // 取消预约（同一个按钮）
    document.getElementById('gapSelBook').click();
    await new Promise((r) => setTimeout(r, 150));
    out.afterCancelBtn = (document.getElementById('gapSelBook') || {}).textContent || '';
    out.rows2 = document.querySelectorAll('#gbtList .bt-row').length;
    out.booked2 = document.querySelectorAll('#egGrid .eg-block.booked').length;
    out.badges2 = document.querySelectorAll('#egGrid .eg-bk').length;
    out.bookLen2 = window.__R.loadBook().length;
    out.emptyShown = !document.getElementById('gbtEmpty').hidden;
    // 取消选中（✕）
    document.getElementById('gapSelX').click();
    await new Promise((r) => setTimeout(r, 60));
    out.barHidden = bar.hidden;
    out.selectedAfterX = document.querySelectorAll('#egGrid .eg-block.selected').length;
    return out;
  });
  ok(sel.found && sel.selected === 1 && sel.selT === sel.t && sel.barVisible === true, '点节目块 → 网格高亮该块 + 选中条出现', sel.t);
  ok(sel.barTitle === `《${sel.t}》` && /·/.test(sel.barSub) && sel.bookBtn === '预约', '选中条显示《片名》/频道·时段/预约按钮');
  ok(sel.focusedInput === true && sel.inputVal === `《${sel.t}》${sel.barSub.replace(/ · .*$/, '').trim()}`.slice(0, 6) + sel.inputVal.slice(6),
    '「问 AI 这个节目」预填问题并把焦点移到输入框', sel.inputVal.slice(0, 40));
  ok(sel.afterBookBtn === '取消预约' && sel.rows === 1 && sel.rowTitle === sel.t && sel.rowSelected === 1,
    '选中条预约 → 预约表新增 1 行（标题完整）并高亮', `${sel.rowTitle}`);
  ok(sel.booked >= 1 && sel.badges >= 1 && sel.bookLen === 1, '预约后网格出现 booked 态 + 「约」角标', `booked=${sel.booked} badges=${sel.badges}`);
  ok(sel.afterCancelBtn === '预约' && sel.rows2 === 0 && sel.booked2 === 0 && sel.badges2 === 0 && sel.bookLen2 === 0 && sel.emptyShown,
    '再点取消预约 → 预约表清空回到空态、网格角标消失（同一路径）');
  ok(sel.barHidden === true && sel.selectedAfterX === 0, '选中条 ✕ 取消选中（网格高亮一起撤）');

  // ---------- 5b. 预约表 6 条：梯次缩进 min(i,4)×18、第 5/6 行不再增、长标题完整显示（E-01~03） ----------
  const table = await page.evaluate(async () => {
    const R = window.__R;
    const now = Date.now();
    const base = Math.ceil((now + 3 * 3600000) / 60000) * 60000;
    const longTitle = '变形金刚：超能勇士崛起之终极决战特别加长版（导演剪辑）';
    const entries = [];
    for (let i = 0; i < 6; i++) {
      const s = base + i * 10 * 60000;
      entries.push({
        id: 'tc' + i, seq: i + 1, channel: 'CCTV' + (i + 1) + '综合', tvgId: '',
        title: i === 0 ? longTitle : ('测试节目 ' + (i + 1)), startTs: s, stopTs: s + 45 * 60000,
        created: now, days: 'once', timeHM: '00:00',
      });
    }
    R.saveBook(entries.reverse(), { source: 'other', act: 'sync' });   // 故意乱序写入，验证按开播升序重排
    await new Promise((r) => setTimeout(r, 160));
    const rows = [...document.querySelectorAll('#gbtList .bt-row')];
    const firstTitle = rows[0] ? rows[0].querySelector('.bt-title') : null;
    const list = document.getElementById('gbtList');
    const box = list.getBoundingClientRect();
    return {
      n: rows.length,
      indents: rows.map((r) => r.style.marginLeft),
      starts: rows.map((r) => r.querySelector('.bt-start').textContent),
      title0: firstTitle ? firstTitle.textContent : '',
      titleCSS: firstTitle ? {
        white: getComputedStyle(firstTitle).whiteSpace,
        overflow: getComputedStyle(firstTitle).textOverflow,
        fits: firstTitle.scrollWidth <= firstTitle.clientWidth + 1,
        textOverflowHidden: firstTitle.scrollHeight <= firstTitle.clientHeight + 2,
      } : null,
      listOverflowX: list.scrollWidth > list.clientWidth + 1,
      rowOverflow: rows.some((r) => r.getBoundingClientRect().right > box.right + 1),
      count: document.getElementById('gbtCount').textContent,
    };
  });
  ok(table.n === 6 && table.count === '6', '一次性写入 6 条预约 → 表内 6 行、计数 6', 'n=' + table.n);
  ok(table.indents.join(',') === '0px,18px,36px,54px,72px,72px',
    '梯次缩进 0/18/36/54/72/72（min(i,4)×18，第 5 行起不再增加）', table.indents.join(' '));
  ok(table.starts.join(',') === [...table.starts].sort().join(','), '乱序写入后按开播时间升序排列', table.starts.join(' '));
  ok(table.title0.includes('变形金刚：超能勇士崛起') && table.titleCSS && table.titleCSS.overflow !== 'ellipsis' && table.titleCSS.textOverflowHidden === true,
    '长标题完整显示（不截断…、不溢出卡片）', table.titleCSS ? `white-space=${table.titleCSS.white} text-overflow=${table.titleCSS.overflow}` : '—');
  ok(table.listOverflowX === false && table.rowOverflow === false, '预约表无横向溢出（行宽自适应）');
  const clearedAll = await page.evaluate(async () => {
    document.getElementById('gbtClear').click();
    await new Promise((r) => setTimeout(r, 150));
    return { rows: document.querySelectorAll('#gbtList .bt-row').length, len: window.__R.loadBook().length };
  });
  ok(clearedAll.rows === 0 && clearedAll.len === 0, '「清空」清掉全部 6 条（写库 + 重画）');

  // ---------- 5c. 预约表行宽（方框长度）由节目时长决定：90 分钟满格、45 分钟半格、短节目下限 34% ----------
  const durW = await page.evaluate(async () => {
    const R = window.__R;
    const now = Date.now();
    const base = Math.ceil((now + 4 * 3600000) / 60000) * 60000;
    const mk = (i, mins) => ({
      id: 'tw' + i, seq: i + 1, channel: 'CCTV' + (i + 1) + '综合', tvgId: '',
      title: '时长宽度测试 ' + mins + ' 分钟', startTs: base + i * 150 * 60000, stopTs: base + i * 150 * 60000 + mins * 60000,
      created: now, days: 'once', timeHM: '00:00',
    });
    R.saveBook([mk(0, 27), mk(1, 45), mk(2, 90), mk(3, 120)], { source: 'other', act: 'sync' });
    await new Promise((r) => setTimeout(r, 160));
    const list = document.getElementById('gbtList');
    const rows = [...list.querySelectorAll('.bt-row')];
    const cs = getComputedStyle(list);
    const avail = list.clientWidth - (parseFloat(cs.paddingLeft) || 0) - (parseFloat(cs.paddingRight) || 0);
    return {
      n: rows.length,
      durs: rows.map((r) => r.dataset.dur),
      ratios: rows.map((r) => {
        const indent = parseFloat(r.style.marginLeft) || 0;
        return ((r.getBoundingClientRect().width) / (avail - indent));
      }),
      widths: rows.map((r) => r.getBoundingClientRect().width),
      overflowX: list.scrollWidth > list.clientWidth + 1,
    };
  });
  ok(durW.n === 4 && durW.durs.join(',') === '27,45,90,120', '写入 4 档时长预约（27/45/90/120 分钟）', durW.durs.join(' '));
  ok(Math.abs(durW.ratios[0] - 0.34) < 0.02 && Math.abs(durW.ratios[1] - 0.5) < 0.02 &&
     Math.abs(durW.ratios[2] - 1) < 0.02 && Math.abs(durW.ratios[3] - 1) < 0.02,
    '方框长度由节目时长决定：27 分钟→下限 34%、45 分钟→50%、90/120 分钟→满格',
    durW.ratios.map((x) => x.toFixed(2)).join(' / '));
  ok(durW.overflowX === false, '按时长缩放的行宽不横向溢出');
  await page.evaluate(async () => {
    document.getElementById('gbtClear').click();
    await new Promise((r) => setTimeout(r, 120));
  });

  // ---------- 5d. AI 栏头部：原设置齿轮去掉，换成折叠按钮；折叠后左侧展开竖条可点开 ----------
  const headFold = await page.evaluate(async () => {
    const gear = document.getElementById('gapSetBtn') || document.querySelector('#guideRoot .gap-set');
    const fb = document.getElementById('gapFoldBtn');
    const out = { gear: !!gear, fold: !!fb, icon: !!(fb && fb.querySelector('svg')) };
    if (fb) fb.click();
    await new Promise((r) => setTimeout(r, 80));
    out.off = document.getElementById('guideRoot').classList.contains('ai-col-off');
    out.stored = JSON.parse(localStorage.getItem('nemo-settings') || '{}').guideAiCol;
    out.resizerHidden = getComputedStyle(document.getElementById('guideResizer')).display === 'none';
    const rb = document.getElementById('gAiReopen');
    out.reopenDisplay = rb ? getComputedStyle(rb).display : 'missing';
    out.reopenW = rb ? Math.round(rb.getBoundingClientRect().width) : 0;
    out.reopenTxt = rb ? rb.textContent.trim() : '';
    out.reopenExpanded = rb ? rb.getAttribute('aria-expanded') : '';
    if (rb) rb.click();
    await new Promise((r) => setTimeout(r, 80));
    out.reopenBack = !document.getElementById('guideRoot').classList.contains('ai-col-off');
    out.storedBack = JSON.parse(localStorage.getItem('nemo-settings') || '{}').guideAiCol;
    out.reopenBackExpanded = rb ? rb.getAttribute('aria-expanded') : '';
    // 头部「AI 栏」键仍可折叠/展开（双入口同步）
    document.getElementById('gAiToggle').click();
    await new Promise((r) => setTimeout(r, 60));
    out.headerOff = document.getElementById('guideRoot').classList.contains('ai-col-off');
    document.getElementById('gAiToggle').click();
    await new Promise((r) => setTimeout(r, 60));
    out.headerBack = !document.getElementById('guideRoot').classList.contains('ai-col-off');
    return out;
  });
  ok(headFold.gear === false && headFold.fold === true && headFold.icon === true,
    'AI 栏头部不再有设置齿轮，换成折叠按钮（gapFoldBtn + collapse 图标）');
  ok(headFold.off === true && headFold.stored === false && headFold.resizerHidden === true && headFold.reopenBack === true,
    '点折叠按钮：AI 栏收起、拖拽把手隐藏并写回 settings.guideAiCol=false；点左侧展开竖条恢复', JSON.stringify({ stored: headFold.stored, reopen: headFold.reopenBack }));
  ok(headFold.reopenDisplay === 'flex' && headFold.reopenW === 30 && /AI 管家/.test(headFold.reopenTxt) &&
     headFold.reopenExpanded === 'false' && headFold.reopenBackExpanded === 'true' && headFold.storedBack === true,
    '折叠后出现 30px 宽「AI 管家」展开竖条（点击展开并写回 guideAiCol=true）',
    `display=${headFold.reopenDisplay} w=${headFold.reopenW} txt=${headFold.reopenTxt}`);
  ok(headFold.headerOff === true && headFold.headerBack === true,
    '头部「AI 栏」键与展开竖条双入口同步折叠/展开');

  // ---------- 6. AI 栏折叠：显式操作写回 settings.guideAiCol（不新建存储键） ----------
  const fold = await page.evaluate(async () => {
    const R = window.__R;
    const btn = document.getElementById('gAiToggle');
    btn.click(); await new Promise((r) => setTimeout(r, 60));
    const stored1 = JSON.parse(localStorage.getItem('nemo-settings') || '{}');
    const out = {
      off: document.getElementById('guideRoot').classList.contains('ai-col-off'),
      w: Math.round(document.getElementById('guideAiCol').getBoundingClientRect().width),
      stored: stored1.guideAiCol,
      live: R.settings.guideAiCol,
      pressed: btn.getAttribute('aria-pressed'),
      keys: Object.keys(stored1).filter((k) => /guide/i.test(k)),
    };
    btn.click(); await new Promise((r) => setTimeout(r, 60));
    out.backW = Math.round(document.getElementById('guideAiCol').getBoundingClientRect().width);
    out.storedBack = JSON.parse(localStorage.getItem('nemo-settings') || '{}').guideAiCol;
    out.offBack = document.getElementById('guideRoot').classList.contains('ai-col-off');
    return out;
  });
  ok(fold.off === true && fold.w === 0 && fold.pressed === 'false' && fold.stored === false && fold.live === false,
    '折叠 AI 栏：隐藏并写回 settings.guideAiCol=false', JSON.stringify({ stored: fold.stored, pressed: fold.pressed }));
  ok(fold.keys.sort().join(',') === 'guideAI,guideAiCol,guideAiW',
    '不新建存储键（settings 里 guide* 仅 guideAI / guideAiCol / guideAiW 三项）', fold.keys.join(','));
  ok(fold.offBack === false && fold.backW === 372 && fold.storedBack === true, '再点展开：恢复并写回 true', `${fold.backW}px`);

  // ---------- 6b. 头部几何（2026-12-16）：AI 栏头部 41px 单行 + 右侧表头双向居中 + 左上角「返回播放」 ----------
  const headGeo = await page.evaluate(() => {
    const box = (sel) => { const el = document.querySelector(sel); if (!el) return null; const b = el.getBoundingClientRect(); return { top: b.top, bottom: b.bottom, left: b.left, right: b.right, w: b.width, h: b.height }; };
    const txt = (sel) => { const el = document.querySelector(sel); if (!el) return null; const r = document.createRange(); r.selectNodeContents(el); const b = r.getBoundingClientRect(); return { midY: (b.top + b.bottom) / 2, midX: (b.left + b.right) / 2, left: b.left, right: b.right }; };
    const gh = box('#guideRoot .gap-head');
    const eh = box('#egGrid .eg-headrow');
    const ch = box('#egGrid .eg-chan-head');
    const back = document.getElementById('gBack');
    const head = document.querySelector('#guideRoot .guide-head');
    const ttl = box('#guideRoot .guide-ttl');
    const ticks = [...document.querySelectorAll('#egGrid .eg-headrow .eg-tick')].slice(0, 4).map((t) => {
      const lineX = t.getBoundingClientRect().left;
      const sb = t.querySelector('span').getBoundingClientRect();
      return { lineX, midX: (sb.left + sb.right) / 2 };
    });
    const nameMid = txt('#guideRoot .gap-name');
    const statBox = box('#gapStat');
    const foldBox = box('#gapFoldBtn');
    return {
      gapH: gh ? gh.h : 0, egH: eh ? eh.h : 0,
      gapBottom: gh ? gh.bottom : 0, egBottom: eh ? eh.bottom : 0,
      nameMid, statMid: txt('#gapStat'), chanMid: txt('#egGrid .eg-chan-head'), tickMid: txt('#egGrid .eg-headrow .eg-tick span'),
      statLeft: statBox.left, nameRight: nameMid.right, statRight: statBox.right, foldLeft: foldBox.left,
      chanMidX: txt('#egGrid .eg-chan-head').midX, chanColMidX: ch ? (ch.left + ch.right) / 2 : 0,
      ticks,
      back: back ? {
        exists: true, text: back.textContent.trim(),
        firstChild: head.firstElementChild === back,
        beforeTitle: back.getBoundingClientRect().right <= ttl.left,
      } : { exists: false },
    };
  });
  ok(headGeo.gapH === 41 && headGeo.egH === 41 && Math.abs(headGeo.gapBottom - headGeo.egBottom) <= 0.5,
    'AI 栏头部与表头同为 41px，底部分隔线对齐成一条线',
    `gap=${headGeo.gapH} eg=${headGeo.egH} bottom ${headGeo.gapBottom.toFixed(1)} vs ${headGeo.egBottom.toFixed(1)}`);
  const mids = [headGeo.nameMid.midY, headGeo.statMid.midY, headGeo.chanMid.midY, headGeo.tickMid.midY];
  ok(Math.max(...mids) - Math.min(...mids) <= 1.5,
    'AI 标题 / 未配置 / 频道·时间 / 时间刻度文字中线同高（横向对齐）', mids.map((v) => v.toFixed(1)).join(' '));
  ok(headGeo.statLeft > headGeo.nameRight && headGeo.statRight <= headGeo.foldLeft + 0.5,
    '「未配置」在标题右侧、折叠键左边（同一行）',
    `nameR=${headGeo.nameRight.toFixed(1)} stat=${headGeo.statLeft.toFixed(1)}-${headGeo.statRight.toFixed(1)} foldL=${headGeo.foldLeft.toFixed(1)}`);
  ok(Math.abs(headGeo.chanMidX - headGeo.chanColMidX) <= 1.5,
    '「频道 / 时间」在 216px 频道列内水平居中', `txt=${headGeo.chanMidX.toFixed(1)} col=${headGeo.chanColMidX.toFixed(1)}`);
  const tickDelta = Math.max(...headGeo.ticks.map((t) => Math.abs(t.midX - t.lineX)));
  // 「今天」时间窗从 now-10min 起：每天 23:10 之后窗口不足 60 分钟，只会有 1 条刻度（不是回归）。
  // 所以只要求至少 1 条刻度 + 文本中心正对竖线，避免深夜跑冒烟把绿测成红。
  ok(headGeo.ticks.length >= 1 && tickDelta <= 2.5,
    '时间刻度文字中心正对各自刻度竖线', `n=${headGeo.ticks.length} maxΔ=${tickDelta.toFixed(1)}px`);
  ok(headGeo.back.exists && headGeo.back.firstChild && headGeo.back.beforeTitle && /返回播放/.test(headGeo.back.text),
    '左上角新增「返回播放」按钮（头部最左、在标题左边）', headGeo.back.text || 'missing');

  // 点「返回播放」→ 回到播放主界面（与 × / Esc 同一条关闭路径），并且能再次进入
  await page.click('#gBack');
  await sleep(120);
  const backOut = await page.evaluate(() => ({
    scrim: document.getElementById('epgGridScrim').hidden,
    guideView: document.body.classList.contains('guide-view'),
    pressed: (document.querySelector('#rail [data-guide]') || {}).getAttribute ? document.querySelector('#rail [data-guide]').getAttribute('aria-pressed') : null,
  }));
  ok(backOut.scrim === true && backOut.guideView === false && backOut.pressed === 'false',
    '点「返回播放」切回播放主界面（scrim 隐藏、摘 body.guide-view、侧栏键复位）');
  const backReopen = await page.evaluate(async () => {
    cmds.run('epggrid');
    await new Promise((r) => setTimeout(r, 150));
    return { scrim: !document.getElementById('epgGridScrim').hidden, guideView: document.body.classList.contains('guide-view') };
  });
  ok(backReopen.scrim === true && backReopen.guideView === true,
    '返回播放后可再次进入工作区（入口未被破坏）');

  // ---------- 7. 关闭（× / Esc）与菜单命令重开 ----------
  await page.click('#gClose');
  await sleep(100);
  let closed = await page.evaluate(() => ({
    scrim: document.getElementById('epgGridScrim').hidden,
    guideView: document.body.classList.contains('guide-view'),
    pressed: (document.querySelector('#rail [data-guide]') || {}).getAttribute ? document.querySelector('#rail [data-guide]').getAttribute('aria-pressed') : null,
  }));
  ok(closed.scrim === true && closed.guideView === false && closed.pressed === 'false',
    '× 关闭工作区（closeDrawer → scrim 隐藏、摘 body.guide-view、侧栏键复位）');
  const reopened = await page.evaluate(async () => {
    const ran = cmds.run('epggrid');
    await new Promise((r) => setTimeout(r, 150));
    return { ran, scrim: !document.getElementById('epgGridScrim').hidden, root: !document.getElementById('guideRoot').hidden,
      guideView: document.body.classList.contains('guide-view') };
  });
  ok(reopened.ran === true && reopened.scrim === true && reopened.root === true && reopened.guideView === true,
    '菜单命令 epggrid 重开工作区（egEntry 分发 + body.guide-view 回来）');
  const toggled = await page.evaluate(async () => {
    const st = () => ({
      hidden: document.getElementById('epgGridScrim').hidden,
      guideView: document.body.classList.contains('guide-view'),
      pressed: document.querySelector('#rail [data-guide]').getAttribute('aria-pressed'),
    });
    cmds.run('epggrid');                        // 已开 → 菜单命令收起
    await new Promise((r) => setTimeout(r, 140));
    const afterMenu = st();
    const btn = document.querySelector('#rail [data-guide]');
    btn.click();                                // 侧栏按钮 → 重新打开
    await new Promise((r) => setTimeout(r, 160));
    const afterBtnOpen = st();
    btn.click();                                // 再点侧栏按钮 → 收起回主界面
    await new Promise((r) => setTimeout(r, 140));
    const afterBtnClose = st();
    btn.click();                                // 再点 → 打开（给下面的 Esc 用）
    await new Promise((r) => setTimeout(r, 160));
    const afterReopen = st();
    return { afterMenu, afterBtnOpen, afterBtnClose, afterReopen };
  });
  ok(toggled.afterMenu.hidden === true && toggled.afterMenu.guideView === false && toggled.afterMenu.pressed === 'false',
    '工作区已开时再触发 epggrid（菜单/快捷键）→ 收起回主界面');
  ok(toggled.afterBtnOpen.hidden === false && toggled.afterBtnOpen.guideView === true && toggled.afterBtnOpen.pressed === 'true' &&
     toggled.afterBtnClose.hidden === true && toggled.afterBtnClose.guideView === false && toggled.afterBtnClose.pressed === 'false' &&
     toggled.afterReopen.hidden === false && toggled.afterReopen.guideView === true,
    '点击节目指南按钮可切换：再点一次缩回主界面、第三次再打开（toggleGuide）');
  await page.keyboard.press('Escape');
  await sleep(100);
  closed = await page.evaluate(() => ({
    scrim: document.getElementById('epgGridScrim').hidden,
    guideView: document.body.classList.contains('guide-view'),
  }));
  ok(closed.scrim === true && closed.guideView === false, 'Esc 关闭最上层抽屉并摘视图类名');

  // ---------- 8. 窄屏：AI 栏按断点收窄 ----------
  const reopenAndResize = await page.evaluate(async () => {
    cmds.run('epggrid');
    await new Promise((r) => setTimeout(r, 120));
    return true;
  });
  await page.setViewportSize({ width: 1000, height: 800 });
  await sleep(150);
  const narrow = await page.evaluate(() => ({
    aiW: Math.round(document.getElementById('guideAiCol').getBoundingClientRect().width),
    rootW: Math.round(document.getElementById('guideRoot').getBoundingClientRect().width),
    scrimLeft: Math.round(document.getElementById('epgGridScrim').getBoundingClientRect().left),
    railHidden: getComputedStyle(document.getElementById('rail')).display === 'none',
    overflowX: document.documentElement.scrollWidth > window.innerWidth + 1,
    headWrap: document.getElementById('guideRoot').querySelector('.guide-head').scrollWidth <= document.getElementById('guideRoot').querySelector('.guide-head').clientWidth + 2,
  }));
  ok(reopenAndResize && narrow.aiW === 296, '≤1080 断点：AI 栏收窄到 296px', narrow.aiW + 'px');
  /* 2026-12-16 双轨：≤1099 时频道库让位、图标轨（64px）仍在 → 节目指南从 64 起，不再从 0 起 */
  ok(narrow.railHidden === true && narrow.scrimLeft === 64,
    '≤1099 断点：频道库让位、节目指南从图标轨右缘（64px）起（同 SET-VIEW 规则 4）',
    `left=${narrow.scrimLeft} railHidden=${narrow.railHidden}`);
  ok(narrow.rootW <= 1000 && narrow.headWrap === true, '窄屏工作区不超视口、头部不溢出', `root=${narrow.rootW}px`);
  const narrowHead = await page.evaluate(() => {
    const h = document.querySelector('#guideRoot .bt-head');
    const r = h.getBoundingClientRect();
    return { overflow: h.scrollWidth > h.clientWidth + 1, right: r.right <= window.innerWidth + 1, left: r.left >= 0 };
  });
  ok(narrowHead.overflow === false && narrowHead.right && narrowHead.left, '窄屏下预约表头（含分享区）不溢出');
  const a04 = await page.evaluate(async () => {
    const input = document.getElementById('gapInput');
    const scroll = document.getElementById('egScroll');
    const before = { left: scroll.scrollLeft };
    // 先折叠 AI 栏，再从「顶栏 AI 入口」的入口函数进（已打开 → 不重开，只展开 AI 栏并聚焦）
    document.getElementById('gAiToggle').click();
    await new Promise((r) => setTimeout(r, 60));
    const collapsed = document.getElementById('guideRoot').classList.contains('ai-col-off');
    const scrim0 = document.getElementById('epgGridScrim').hidden;
    if (typeof aiEntry === 'function') aiEntry(); else openGuide({ ai: true, focus: true });
    await new Promise((r) => setTimeout(r, 80));
    return {
      collapsed, scrim0,
      expanded: !document.getElementById('guideRoot').classList.contains('ai-col-off'),
      focused: document.activeElement === input,
      reopenedWithoutRehide: !document.getElementById('epgGridScrim').hidden,
      leftKept: scroll.scrollLeft === before.left,
    };
  });
  ok(a04.collapsed && a04.expanded && a04.focused === true && a04.reopenedWithoutRehide === true,
    '已打开且 AI 栏折叠时再点 AI 入口：不重开、只展开 AI 栏并聚焦输入框');
  await page.setViewportSize({ width: 1280, height: 800 });
  await sleep(120);
  const mid = await page.evaluate(() => {
    const h = document.querySelector('#guideRoot .bt-head');
    return { overflow: h.scrollWidth > h.clientWidth + 1, aiW: Math.round(document.getElementById('guideAiCol').getBoundingClientRect().width) };
  });
  /* 2026-12-16 双轨：内容列 = 视口 − 图标轨 64 − 频道库 300 → 指南响应式断点整体右移 64，
     1280 宽落进原 1220 档（AI 栏 320）。表头分享码允许收缩省略 → 不溢出。 */
  ok(mid.overflow === false && mid.aiW === 320, '1280 宽（双轨）：预约表头不溢出、AI 栏 320px', `ai=${mid.aiW}px`);
  await page.setViewportSize({ width: 1440, height: 900 });
  await sleep(120);

  // ---------- 8b. AI 栏拖拽调整宽度：实时生效、松手写 settings.guideAiW、重开保持、双击折叠 ----------
  const rz = await page.evaluate(() => {
    const el = document.getElementById('guideResizer');
    const r = el.getBoundingClientRect();
    return {
      x: Math.round(r.left + r.width / 2), y: Math.round(r.top + r.height / 2),
      w: Math.round(document.getElementById('guideAiCol').getBoundingClientRect().width),
      visible: getComputedStyle(el).display !== 'none' && r.width > 0,
    };
  });
  await page.mouse.move(rz.x, rz.y);
  await page.mouse.down();
  await page.mouse.move(rz.x + 120, rz.y, { steps: 6 });
  await page.mouse.up();
  await sleep(150);
  const dragRes = await page.evaluate(() => {
    const st = JSON.parse(localStorage.getItem('nemo-settings') || '{}');
    const root = document.getElementById('guideRoot');
    return {
      w: Math.round(document.getElementById('guideAiCol').getBoundingClientRect().width),
      saved: st.guideAiW,
      cssVar: root.style.getPropertyValue('--guide-ai-w').trim(),
      resizing: document.body.classList.contains('guide-resizing'),
      gridW: Math.round(document.querySelector('#guideRoot .guide-main').getBoundingClientRect().width),
    };
  });
  ok(rz.visible === true && Math.abs(dragRes.w - (rz.w + 120)) <= 2 && Math.abs(dragRes.saved - dragRes.w) <= 1 &&
     dragRes.cssVar === dragRes.w + 'px' && dragRes.resizing === false,
    '拖拽把手向右 120px：AI 栏变宽约 120px 并持久化到 settings.guideAiW（松手复位拖拽态）',
    `${rz.w}px → ${dragRes.w}px saved=${dragRes.saved} var=${dragRes.cssVar}`);
  const persistRes = await page.evaluate(async () => {
    closeGuide();
    await new Promise((r) => setTimeout(r, 80));
    openGuide({});
    await new Promise((r) => setTimeout(r, 150));
    const w = Math.round(document.getElementById('guideAiCol').getBoundingClientRect().width);
    // 双击把手 → 折叠
    document.getElementById('guideResizer').dispatchEvent(new MouseEvent('dblclick', { bubbles: true }));
    await new Promise((r) => setTimeout(r, 80));
    const off = document.getElementById('guideRoot').classList.contains('ai-col-off');
    const stored = JSON.parse(localStorage.getItem('nemo-settings') || '{}').guideAiCol;
    document.getElementById('gAiToggle').click();
    await new Promise((r) => setTimeout(r, 80));
    // 复位成 CSS 响应式默认宽度（不污染后续用例）
    window.__R.saveSettings({ guideAiW: 0 });
    document.getElementById('guideRoot').style.removeProperty('--guide-ai-w');
    return { w, off, stored };
  });
  ok(persistRes.w === dragRes.w && persistRes.off === true && persistRes.stored === false,
    '关闭重开保持拖拽后的宽度；双击把手折叠 AI 栏（并写回 guideAiCol=false）',
    `reopen=${persistRes.w}px`);

  // ---------- 9. 回退开关 guideAI=false：旧单抽屉（openGuide 内部回落 egLegacyOpen） ----------
  const legacy = await page.evaluate(async () => {
    const R = window.__R;
    R.saveSettings({ guideAI: false });
    document.getElementById('guideRoot').hidden = true;
    document.getElementById('epgGridScrim').hidden = true;
    // 侧栏按钮走的是 openGuidePanel → 全局 openGuide({})；这里直接调同名全局函数等价验证
    openGuide({});
    await new Promise((r) => setTimeout(r, 150));
    const panel = document.querySelector('#epgGridScrim .epg-grid-panel');
    const out = {
      legacyOff: panel.classList.contains('guide-legacy-off'),
      legacyDisplay: getComputedStyle(panel).display,
      rootHidden: document.getElementById('guideRoot').hidden,
      scrollParentIsPanel: document.getElementById('egScroll').parentNode === panel,
      catName: document.getElementById('egCatName').textContent,
      rows: document.querySelectorAll('#egGrid .eg-row').length,
      scrim: !document.getElementById('epgGridScrim').hidden,
      guideView: document.body.classList.contains('guide-view'),
      panelW: Math.round(panel.getBoundingClientRect().width),
      scrimW: Math.round(document.getElementById('epgGridScrim').getBoundingClientRect().width),
      panelH: Math.round(panel.getBoundingClientRect().height),
      scrimH: Math.round(document.getElementById('epgGridScrim').getBoundingClientRect().height),
    };
    closeEpgGrid();
    out.closedGuideView = document.body.classList.contains('guide-view');
    R.saveSettings({ guideAI: true });
    return out;
  });
  ok(legacy.scrim === true && legacy.legacyOff === false && legacy.legacyDisplay !== 'none' && legacy.rootHidden === true,
    'guideAI=false：回退旧单抽屉面板（#guideRoot 隐藏）');
  ok(legacy.scrollParentIsPanel === true && legacy.rows > 0 && legacy.catName.length > 0,
    '#egScroll 搬回旧面板且照旧按侧栏分类渲染', `cat=${legacy.catName} rows=${legacy.rows}`);
  ok(legacy.guideView === true && legacy.panelW === legacy.scrimW && legacy.panelH === legacy.scrimH && legacy.closedGuideView === false,
    '旧单抽屉也走视图态（body.guide-view，旧面板同样铺满内容区，关闭后复位）',
    `panel ${legacy.panelW}×${legacy.panelH} / scrim ${legacy.scrimW}×${legacy.scrimH}`);

  ok(errors.length === 0, 'pageerror 为 0', errors.length || '0');
  await browser.close();
  console.log(fail ? 'GUIDE-WORKSPACE: FAIL' : 'GUIDE-WORKSPACE: OK');
  process.exit(fail ? 1 : 0);
})().catch((e) => { console.error('GUIDE-WORKSPACE: FAIL', e); process.exit(1); });
