#!/usr/bin/env node
/* TV 十尺模式冒烟（2026-12-17 落地；原型 card-tv-flow，用户选型 V2 同列版）
 *
 * 主题四档里的「TV」档 data-layout=tv（2026-12-17 落地；同日 05 卡片已移除）：首页 T03 大预览台（左列 5 张卡 + 右预览窗），
 * 播放中毛玻璃左抽屉换台（同列版：↑↓ 选台、右上「即将切换」卡、右下当前台胶囊）。
 * 守的是「坏了会被一眼看出来」的几件事：
 *   1. 设置里点 TV → data-layout=tv + 强制深色 + 「明暗」行隐藏；设置视图里 Esc 只关设置、不退出 TV
 *      （v1 实测踩坑：Esc 被 TV 当「返回」直接把主题退了）；
 *   2. 首页：预览窗 #screen 与信息覆层 .tv-pv-hit 同框（.stage 的 12px 边已清零，不然错位）；
 *      左列渲染当前分组全部卡（张数 = visibleRows）、焦点落在当前台、信息层有台名/节目/进度/接下来
 *      （EPG 为内存注入，见文件里 setup 段；2026-12-28 起不再等远程 XMLTV）；
 *   3. ↓ 换焦点 → 260ms 防抖后真切台（state.current 跟着走）；→ 焦点上预览窗（body.tv-pvfoc）；
 *      首页左列与预览窗里 ← 都弹分组浮层、Esc 关浮层，预览窗 Esc 回左列（2026-12-17 用户反馈：
 *      「预览模式下按左键跳不出分组菜单」→ 预览窗焦点 ← 也认分组，回左列改由 Esc）；
 *   4. 回车 → 播放态 #screen 铺满整窗；无操作 3.2s HUD 淡出，鼠标移动 HUD 再出现
 *      （监听必须在 window：挂 #tvRoot 收不到，它是 pointer-events:none）；
 *   5. 播放态（全屏）↑ / ↓ 直接切上一台 / 下一台、不弹换台抽屉、OSD「已切到 X」（2026-12-17 用户反馈）；
 *      回车 / ←→ 才呼出换台抽屉（贴左通高，宽≈--tv-col-w + 右上浮卡 + 右下胶囊）；
 *      ↓ 选到别的台浮卡变「即将切换」；回车切台收起抽屉 + OSD「已切到 X」；
 *   6. 播放态 Esc → 首页（当前台高亮跟着新台）；首页 Esc → 弹「退出 TV 模式？」确认框
 *      （否/是，默认焦点「否」；Esc 或选「否」留下继续 TV，选「是」退出回上一个主题 classic）；
 *   7. 刷新（重启）后从 localStorage 直接恢复 TV 首页；窗口 ≤960 自动隐藏 TV 层，拉回 >960 恢复；
 *   8. 分组浮层（首页与换台抽屉里按 ←）：弹出玻璃卡（不压右上浮卡）、当前分组标「当前」；
 *      ↑↓ 选分组 → 回车切换（state.activeCat 同步、列表换成新分组、抽屉标题跟着变、OSD 提示）；
 *      ←/Esc 只关分组浮层、不关换台抽屉；首页换分组后预览窗跟着切到新组焦点台；
 *   9. 主题面板（按 M）：四档主题（原生 / 深色 / 影院 / TV）玻璃面板、当前档标「当前」、焦点落在它；
 *      ↑↓ 选择 · 回车立刻切主题并写回存储（TV 层卸下）· Esc 只关面板；选当前「TV」只关面板 + OSD；
 *      鼠标点行也能切；
 *  10. 原生裸键路径（window.__nemoKey）：原生壳里方向键 / Esc / M 只经这里进网页（网页 keydown 到不了）；
 *      Esc 必须转给 tvKey（2026-12-17 真机踩坑：漏接 → TV 里 Esc 全失效）：首页弹确认框、确认框留下、
 *      播放回首页、换台抽屉回播放、只关主题面板；__nemoKey(m) 弹主题面板、首页 ArrowDown 挪焦点、
 *      播放态 ArrowDown 直接切台（不再呼抽屉）、Enter（走 keydown）呼换台抽屉。
 *  11. 退出确认框选「否」→ 留在 TV 首页；选「是」→ 退出回上一个主题。
 *
 * 用法：node tools/smoke/tv-mode.js http://127.0.0.1:39199
 */
const { chromium, executablePath } = require('./pw-launch.js');

const BASE = process.argv[2] || 'http://127.0.0.1:39197';
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let fail = 0;
const ok = (cond, label, extra) => {
  if (!cond) fail++;
  console.log((cond ? 'OK  ' : 'FAIL') + ' ' + label + (extra !== undefined ? ' — ' + extra : ''));
};

(async () => {
  const browser = await chromium.launch({ executablePath, headless: true, args: ['--no-first-run'] });
  const ctx = await browser.newContext({ viewport: { width: 1280, height: 800 } });
  await ctx.addInitScript(() => {
    try { document.cookie = 'nemo-auth-ok=ok; path=/'; } catch (_) { /* 隐私模式：下面如实失败 */ }
  });
  const page = await ctx.newPage();
  const errs = [];
  page.on('pageerror', (e) => errs.push('PAGEERR ' + String(e).slice(0, 160)));
  page.on('response', (r) => {
    // 2026-12-20：网页未配「央视频中继地址」时央视频线路原样保留相对地址 /ysp/<台>.m3u8，
    // 静态服务没有这个路由——切台时的 404 是「没配中继」的预期结果，不是页面错误。
    if (r.status() >= 400 && !/favicon|__shell/.test(r.url()) && !/\/ysp\/[a-z0-9]+\.m3u8(\?|$)/.test(r.url())) errs.push(r.status() + ' ' + r.url());
  });

  const waitBootGone = async () => {
    try { await page.waitForFunction(() => !document.getElementById('boot'), null, { timeout: 6000 }); } catch (_) { /* 超时后面断言会红 */ }
    await sleep(120);
  };

  const st = () => page.evaluate(() => {
    const q = (s) => document.querySelector(s);
    const R = (el) => { if (!el) return null; const r = el.getBoundingClientRect(); return [Math.round(r.left), Math.round(r.top), Math.round(r.width), Math.round(r.height)]; };
    const cur = q('.tv-card.tv-foc');
    return {
      layout: document.documentElement.dataset.layout,
      theme: document.documentElement.dataset.theme,
      body: document.body.className,
      root: (q('#tvRoot') || {}).className || '',
      scr: R(q('.screen')), pv: R(q('.tv-pv-hit')),
      cur: (typeof state === 'object' && state && state.current) ? (state.current.name || '') : null,
      foc: cur ? +cur.dataset.i : null,
      focName: cur && cur.querySelector('.tv-cname') ? cur.querySelector('.tv-cname').textContent : null,
      curCard: q('.tv-card.tv-cur') ? +q('.tv-card.tv-cur').dataset.i : null,
      hudOff: q('#tvHud') ? q('#tvHud').classList.contains('tv-hud-off') : null,
      drawer: R(q('.tv-drawer')), peek: R(q('.tv-peek')),
      peekTxt: q('.tv-peek') ? q('.tv-peek').innerText.replace(/\n+/g, ' | ').slice(0, 160) : null,
      nowTxt: q('.tv-now') ? q('.tv-now').innerText.replace(/\n+/g, ' | ').slice(0, 90) : null,
      osd: q('#tvOsd') ? q('#tvOsd').innerText.replace(/\n+/g, ' | ').slice(0, 60) : '',
      info: q('.tv-info') ? q('.tv-info').innerText.replace(/\n+/g, ' | ').slice(0, 160) : null,
      cards: document.querySelectorAll('.tv-card').length,
      cat: (typeof state === 'object' && state) ? (state.activeCat || '') : null,
      vis: (typeof state === 'object' && state && Array.isArray(state.visibleRows)) ? state.visibleRows.length : 0,
      drawerHd: q('.tv-drawer .tv-hd') ? q('.tv-drawer .tv-hd').innerText.replace(/\n+/g, ' | ') : '',
      grpHidden: q('#tvGrp') ? q('#tvGrp').hidden : null,
      grpRect: R(q('#tvGrp')),
      grpRows: [...document.querySelectorAll('#tvGrp .tv-grp-row')].map((e) => e.innerText.replace(/\n+/g, ' ').trim()),
      grpFoc: q('#tvGrp .tv-grp-row.tv-foc') ? +q('#tvGrp .tv-grp-row.tv-foc').dataset.g : null,
      grpFocTxt: q('#tvGrp .tv-grp-row.tv-foc b') ? q('#tvGrp .tv-grp-row.tv-foc b').textContent : '',
      grpOn: q('#tvGrp .tv-grp-row.tv-on b') ? q('#tvGrp .tv-grp-row.tv-on b').textContent : '',
      ovlHidden: q('#tvOvl') ? q('#tvOvl').hidden : null,
      ovlRows: [...document.querySelectorAll('.tv-theme-row')].map((e) => e.innerText.replace(/\n+/g, ' ').trim()),
      ovlFoc: q('.tv-theme-row.tv-foc') ? +q('.tv-theme-row.tv-foc').dataset.i
        : (q('.tv-ask-btn.tv-foc') ? +q('.tv-ask-btn.tv-foc').dataset.a : null),
      ovlOn: q('.tv-theme-row.tv-on b') ? q('.tv-theme-row.tv-on b').textContent : '',
      askBtns: [...document.querySelectorAll('.tv-ask-btn')].map((e) => e.innerText.replace(/\n+/g, ' ').trim()),
      askMsg: q('.tv-ask-msg') ? q('.tv-ask-msg').innerText.trim() : '',
      ovlHd: q('.tv-panel-h') ? q('.tv-panel-h').innerText.replace(/\n+/g, ' | ') : '',
    };
  });

  const openSettings = async () => {
    await page.evaluate(() => { const b = document.getElementById('settingsBtn'); if (b) b.click(); });
    await sleep(440);
  };

  await page.goto(BASE, { waitUntil: 'domcontentloaded' });
  await waitBootGone();

  /* 2026-12-28（二）：信息层断言原来靠远程 XMLTV（三个源都是几 MB 大文件，实测直连 12s 还没下完，
     25s 等待也会超时 → 本地全量跑一次红一次绿）。改成内存注入现拼 EPG：`from` 取 epgAddresses()
     同一串、fetchedAt=now，30 分钟 TTL 内 loadEpg 直接用缓存、远程源整段跳过；
     信息层（台名 / 节目 / 已播 N% / 接下来）照旧走 tvPaintProgs → tvInfoHTML 真代码渲染。
     XMLTV 解析（DOMParser → epgTime → normName 对齐）由 tools/test 的 epg 单测覆盖。 */
  const epgInj = await page.evaluate(() => {
    const now = Date.now(), min = 60000;
    const curStart = Math.floor((now - 20 * min) / min) * min;
    const mk = () => [
      { start: curStart, stop: curStart + 60 * min, title: '正在播出 · 测试节目', desc: '' },
      { start: curStart + 60 * min, stop: curStart + 120 * min, title: '接下来 · 测试节目', desc: '' },
    ];
    const map = new Map();
    state.aggregated.forEach((a) => {
      const pick = pickDefaultItem(a);
      map.set(normName(pick.ch.name), mk());
      map.set(normName(a.name), mk());
    });
    state.epg = { map, fetchedAt: now, from: epgAddresses().join('|') };
    return { keys: map.size };
  });
  ok(epgInj.keys > 0, 'setup：内存 EPG 已注入（焦点台有正在播 + 接下来两档）', 'keys=' + epgInj.keys);

  // ── 1. 设置里点 TV ───────────────────────────────────────────────────────
  await openSettings();
  const hasBtn = await page.evaluate(() => !!document.querySelector('#setLayout button[data-v="tv"]'));
  ok(hasBtn, '设置 → 主题行有第 4 颗按钮「TV」（末位；卡片已移除）', String(hasBtn));
  if (hasBtn) { await page.click('#setLayout button[data-v="tv"]'); await sleep(760); }
  let s = await st();
  ok(s.layout === 'tv' && s.theme === 'dark', '点 TV → data-layout=tv 且强制深色', s.layout + '/' + s.theme);
  const themeRowHidden = await page.evaluate(() => {
    const e = document.getElementById('setTheme');
    const r = e && e.closest('.row');
    return r ? r.hidden : null;
  });
  ok(themeRowHidden === true, 'TV 下设置里「明暗」行隐藏', 'hidden=' + themeRowHidden);
  await page.keyboard.press('Escape'); await sleep(500);
  s = await st();
  ok(!/settings-view/.test(s.body) && s.layout === 'tv' && /tv-home/.test(s.body),
    '设置视图里 Esc 只关设置，TV 主题不退出（Esc 先手分层）', s.body + ' / layout=' + s.layout);

  // ── 2. 首页 T03 几何 ────────────────────────────────────────────────────
  ok(!!s.scr && !!s.pv && s.scr.join() === s.pv.join(),
    '首页：预览窗 #screen 与信息覆层 .tv-pv-hit 同框（.stage 12px 边已清零）', JSON.stringify(s.scr) + ' vs ' + JSON.stringify(s.pv));
  // 2026-12-28：卡片数不再写死 30 —— 默认分组「央视频」现在是 24 台（内置源 L12 更名小丑鱼精选后
  // 分组频道数变了）。判据换成「左列渲染的卡 = 当前分组全部可见行」，再加一个下限防列表没加载出来时 0===0。
  ok(s.cards === s.vis && s.cards >= 10 && s.foc === 0,
    '首页：左列渲染当前分组全部卡、焦点落在当前台', 'cards=' + s.cards + ' / vis=' + s.vis + ' foc=' + s.foc);
  // 信息层的节目 / 已播 % / 接下来来自内存注入的 EPG（见文件上方 setup）；这里只等 TV 侧
  // 把焦点台的节目刷出来（tvPaintProgs / 1s tick 在切主题后重画），不再赌远程 XMLTV 的网速。
  await page.waitForFunction(() => {
    try {
      return typeof TV === 'object' && TV.rows && TV.rows[TV.foc] && typeof nowProgram === 'function'
        && !!nowProgram(TV.rows[TV.foc].ch);
    } catch (e) { return false; }
  }, null, { timeout: 8000 }).catch(() => { /* 超时就让下面那条如实红，带上当时的文本 */ });
  await sleep(200);
  s = await st();
  ok(/CCTV/.test(s.info || '') && /正在播出/.test(s.info || '') && /已播/.test(s.info || '') && /接下来/.test(s.info || ''),
    '首页：信息层有台名 / 节目 / 已播 N% / 接下来', (s.info || '').slice(0, 76));

  // ── 3. 方向键选台 + 焦点上预览窗 + 首页 ← 分组浮层 ─────────────────────
  await page.keyboard.press('ArrowLeft'); await sleep(360);
  s = await st();
  ok(/tv-home/.test(s.body) && s.grpHidden === false && s.grpRows.length >= 4,
    '首页左列 ← → 弹出分组浮层（预览模式的左键不再是空键）', 'hidden=' + s.grpHidden + ' / rows=' + s.grpRows.length);
  ok(s.grpOn && s.grpFocTxt === s.grpOn, '首页分组浮层：当前分组标「当前」且焦点落在它', 'on=' + s.grpOn + ' / foc=' + s.grpFocTxt);
  await page.keyboard.press('Escape'); await sleep(260);
  s = await st();
  ok(/tv-home/.test(s.body) && s.grpHidden === true && s.ovlHidden === true,
    '首页分组浮层里 Esc：只关浮层，不弹退出确认框、不离开首页', s.body + ' / grp=' + s.grpHidden + ' / ovl=' + s.ovlHidden);
  await page.keyboard.press('ArrowDown'); await sleep(620);
  s = await st();
  ok(s.foc === 1 && s.curCard === 1 && /CCTV/.test(s.cur || ''),
    '首页 ↓：焦点下移一张 → 防抖后真切台（state.current 同步）', 'foc ' + s.foc + ' / curCard ' + s.curCard + ' / cur ' + s.cur);
  await page.keyboard.press('ArrowDown'); await sleep(420);
  await page.keyboard.press('ArrowUp'); await sleep(480);
  s = await st();
  ok(s.foc === 1, '首页 ↑：回上一张', 'foc=' + s.foc);
  await page.keyboard.press('ArrowRight'); await sleep(360);
  s = await st();
  ok(/tv-pvfoc/.test(s.body), '首页 →：焦点上预览窗（body.tv-pvfoc 品牌环）', s.body);
  await page.keyboard.press('ArrowLeft'); await sleep(360);
  s = await st();
  ok(/tv-home/.test(s.body) && /tv-pvfoc/.test(s.body) && s.grpHidden === false,
    '预览窗焦点 ← → 同样弹出分组浮层（焦点仍留在预览窗）', s.body + ' / grp=' + s.grpHidden);
  await page.keyboard.press('ArrowLeft'); await sleep(260);
  s = await st();
  ok(/tv-home/.test(s.body) && /tv-pvfoc/.test(s.body) && s.grpHidden === true,
    '分组浮层里 ←：只关浮层、回到预览窗', s.body + ' / grp=' + s.grpHidden);
  await page.keyboard.press('Escape'); await sleep(280);
  s = await st();
  ok(/tv-home/.test(s.body) && !/tv-pvfoc/.test(s.body), '预览窗里 Esc：焦点回左列', '');

  // ── 4. 播放态：铺满 + HUD 淡出/唤醒 ─────────────────────────────────────
  await page.keyboard.press('Enter'); await sleep(680);
  s = await st();
  ok(/tv-play/.test(s.body) && s.scr && s.scr.join() === '0,0,1280,800',
    '首页回车 → 播放态：#screen 铺满整窗', JSON.stringify(s.scr));
  await sleep(3500);
  s = await st();
  ok(s.hudOff === true, '播放态无操作 3.2s：HUD 淡出', 'hudOff=' + s.hudOff);
  await page.mouse.move(600, 400); await sleep(320);
  s = await st();
  ok(s.hudOff === false, '播放态鼠标移动：HUD 再出现（监听挂 window）', 'hudOff=' + s.hudOff);

  // ── 5. 全屏（播放态）↑↓ 直接切台 + 换台抽屉（V2 同列版） ─────────────────
  const before = s.cur;
  await page.keyboard.press('ArrowDown'); await sleep(680);
  s = await st();
  ok(/tv-play/.test(s.body) && s.root === 'tv-mode-play' && s.cur !== before && /CCTV3/.test(s.cur || ''),
    '全屏 ↓：直接切到下一台，不弹换台抽屉（state.current 跟着走）', 'cur ' + before + ' → ' + s.cur);
  ok(!s.drawer && /已切到/.test(s.osd || ''), '全屏直接切台：无抽屉、OSD 提示「已切到 X」', 'osd=' + s.osd);
  await page.keyboard.press('ArrowUp'); await sleep(680);
  s = await st();
  ok(/tv-play/.test(s.body) && s.cur === before,
    '全屏 ↑：直接切回上一台，仍在播放态', 'cur ' + s.cur);
  await page.keyboard.press('Enter'); await sleep(620);
  s = await st();
  ok(/tv-switch/.test(s.body) && s.root === 'tv-mode-switch', '全屏回车 → 换台抽屉（tv-mode-switch）', s.root);
  ok(s.drawer && s.drawer[0] === 0 && s.drawer[1] === 0 && s.drawer[3] === 800 && s.drawer[2] > 380 && s.drawer[2] < 480,
    '抽屉贴左通高、宽 ≈ --tv-col-w', JSON.stringify(s.drawer));
  ok(s.peek && s.peek[0] > 700, '右上「正在播放/即将切换」浮卡在右半边', JSON.stringify(s.peek));
  ok(/正在播/.test(s.nowTxt || '') || /CCTV/.test(s.nowTxt || ''), '右下当前台胶囊有内容', s.nowTxt);
  const beforeSw = s.cur;
  await page.keyboard.press('ArrowDown'); await sleep(460);
  s = await st();
  ok(s.foc === 2 && /即将切换/.test(s.peekTxt || ''), '换台：↓ 选到别的台 → 浮卡变「即将切换」+ 该台节目', 'foc=' + s.foc + ' / ' + s.peekTxt);
  await page.keyboard.press('Enter'); await sleep(820);
  s = await st();
  ok(/tv-play/.test(s.body) && s.cur !== beforeSw, '换台：回车切台、收起抽屉回播放态', 'cur ' + beforeSw + ' → ' + s.cur);
  ok(!!s.osd && s.osd.length > 0, '换台：OSD 提示「已切到 X」', s.osd);

  // ── 6. Esc 分层 + 退出确认框 ─────────────────────────────────────────────
  await page.keyboard.press('Escape'); await sleep(500);
  s = await st();
  ok(/tv-home/.test(s.body) && s.root === 'tv-mode-home' && s.ovlHidden === true,
    '播放态 Esc → 回首页（不弹确认框）', s.root + ' / ovl=' + s.ovlHidden);
  ok(s.curCard === s.foc && s.foc === 2, '切台后回首页：当前台高亮跟着新台走', 'curCard ' + s.curCard + ' / foc ' + s.foc);
  await page.keyboard.press('Escape'); await sleep(420);
  s = await st();
  ok(/tv-home/.test(s.body) && s.ovlHidden === false && s.askBtns.length === 2,
    '首页 Esc → 弹「退出 TV 模式？」确认框（否 / 是）', JSON.stringify(s.askBtns));
  ok(s.ovlFoc === 0 && /否/.test(s.askBtns[0] || '') && /是/.test(s.askBtns[1] || '') && /原生/.test(s.askMsg || ''),
    '确认框：默认焦点在「否」（防误退），文案写明退出后回「原生」', 'foc=' + s.ovlFoc + ' / ' + s.askMsg);
  await page.keyboard.press('Escape'); await sleep(320);
  s = await st();
  ok(/tv-home/.test(s.body) && s.ovlHidden === true,
    '确认框里 Esc：关框留下，继续在 TV 首页', s.body + ' / ovlHidden=' + s.ovlHidden);
  await page.keyboard.press('Escape'); await sleep(320);
  await page.keyboard.press('ArrowRight'); await sleep(160);
  s = await st();
  ok(s.ovlFoc === 1 && /是/.test(s.askBtns[1] || ''), '确认框 →：焦点切到「是」', 'foc=' + s.ovlFoc);
  await page.keyboard.press('ArrowLeft'); await sleep(160);
  await page.keyboard.press('Enter'); await sleep(360);
  s = await st();
  ok(/tv-home/.test(s.body) && s.ovlHidden === true && s.layout === 'tv',
    '确认框选「否」→ 留在 TV 首页，不退出', s.body + ' / layout=' + s.layout);
  await page.keyboard.press('Escape'); await sleep(320);
  await page.keyboard.press('ArrowRight'); await sleep(160);
  await page.keyboard.press('Enter'); await sleep(620);
  s = await st();
  ok(s.layout === 'classic' && !/tv-/.test(s.body), '确认框选「是」→ 退出 TV，回上一个主题（classic）', s.layout + ' / ' + s.body);
  const savedLayout = await page.evaluate(() => {
    try { return JSON.parse(localStorage.getItem('nemo-settings') || '{}').layout || ''; } catch (_) { return ''; }
  });
  ok(savedLayout === 'classic', '退出后设置存储 layout 写回 classic', savedLayout);

  // ── 7. 重启恢复 + 窄窗降级 ──────────────────────────────────────────────
  await openSettings();
  await page.click('#setLayout button[data-v="tv"]'); await sleep(700);
  await page.keyboard.press('Escape'); await sleep(420);
  await page.reload({ waitUntil: 'domcontentloaded' });
  await waitBootGone();
  await sleep(380);
  s = await st();
  ok(s.layout === 'tv' && /tv-home/.test(s.body) && s.cards === s.vis && s.cards >= 10,
    '刷新（重启）后从 localStorage 直接恢复 TV 首页', s.body + ' / cards=' + s.cards + ' / vis=' + s.vis);
  await page.setViewportSize({ width: 900, height: 700 }); await sleep(520);
  const narrow = await page.evaluate(() => ({
    active: typeof TV !== 'undefined' ? TV.active : null,
    hidden: document.getElementById('tvRoot').hidden,
  }));
  ok(narrow.active === false && narrow.hidden === true, '窗口 ≤960：TV 层自动隐藏（不叠在原生界面上）', JSON.stringify(narrow));
  await page.setViewportSize({ width: 1280, height: 800 }); await sleep(520);
  s = await st();
  ok(/tv-home/.test(s.body) && s.cards === s.vis && s.cards >= 10 && s.scr.join() === s.pv.join(),
    '拉回 >960：TV 自动恢复，预览窗仍同框', s.body + ' / cards=' + s.cards);

  // ── 8. 分组浮层（换台抽屉里按 ←） ────────────────────────────────────────
  await page.keyboard.press('Enter'); await sleep(620);           // 首页 → 播放态
  await page.keyboard.press('ArrowLeft'); await sleep(520);       // ← → 换台抽屉（全屏里 ← 仍呼抽屉、不直接切台）
  s = await st();
  ok(/tv-switch/.test(s.body) && /央视频/.test(s.drawerHd || ''), '分组前：换台抽屉标题带当前分组名（央视频）', s.drawerHd);
  await page.keyboard.press('ArrowLeft'); await sleep(360);
  s = await st();
  ok(/tv-switch/.test(s.body) && s.grpHidden === false && s.grpRows.length >= 4,
    '换台态 ← → 弹出分组浮层（收藏 / 最近观看 / 分类… / 全部频道）', 'rows=' + s.grpRows.length + ' / ' + JSON.stringify(s.grpRows.slice(0, 4)));
  ok(s.grpOn === '央视频' && s.grpFocTxt === '央视频' && /当前/.test(s.grpRows.join(' ')),
    '分组浮层：当前分组标「当前」，焦点落在它上面', 'on=' + s.grpOn + ' / foc=' + s.grpFocTxt);
  ok(s.grpRect && s.peek && s.grpRect[0] + s.grpRect[2] <= s.peek[0],
    '分组浮层在抽屉与右上浮卡之间（不压浮卡）', JSON.stringify(s.grpRect) + ' / peek ' + JSON.stringify(s.peek));
  const onIdx = s.grpFoc;
  const lastIdx = s.grpRows.length - 1;
  for (let i = 0; i < lastIdx - onIdx; i++) { await page.keyboard.press('ArrowDown'); await sleep(70); }
  await sleep(160);
  s = await st();
  ok(s.grpFoc === lastIdx && s.grpFocTxt === '全部频道', '分组浮层：↑↓ 选到「全部频道」', 'foc=' + s.grpFoc + ' / ' + s.grpFocTxt);
  await page.keyboard.press('Enter'); await sleep(620);
  s = await st();
  ok(/tv-switch/.test(s.body) && s.grpHidden === true && s.cat === '' && s.vis > 30 && s.cards === s.vis,
    '分组：回车切到「全部频道」→ activeCat 同步成空串、列表换成全部频道（卡片数 = visibleRows）',
    'cat=' + JSON.stringify(s.cat) + ' / vis=' + s.vis + ' / cards=' + s.cards);
  ok(/全部频道/.test(s.drawerHd || '') && /分组：全部频道/.test(s.osd || ''),
    '分组：抽屉标题跟着变「全部频道 · N 个台」，OSD 提示「分组：全部频道」', s.drawerHd + ' / ' + s.osd);
  await page.keyboard.press('ArrowLeft'); await sleep(320);
  s = await st();
  ok(s.grpHidden === false && s.grpOn === '全部频道', '再按 ←：分组浮层打开，当前项变成「全部频道」', 'on=' + s.grpOn);
  await page.keyboard.press('ArrowUp'); await sleep(160);
  await page.keyboard.press('ArrowLeft'); await sleep(300);
  s = await st();
  ok(s.grpHidden === true && /tv-switch/.test(s.body), '分组浮层里 ← 只关浮层、不关换台抽屉', s.body + ' / hidden=' + s.grpHidden);
  await page.keyboard.press('ArrowLeft'); await sleep(300);
  await page.keyboard.press('Escape'); await sleep(300);
  s = await st();
  ok(s.grpHidden === true && /tv-switch/.test(s.body), '分组浮层里 Esc 同样只关浮层、不关换台抽屉', s.body + ' / hidden=' + s.grpHidden);
  await page.keyboard.press('Escape'); await sleep(420);
  s = await st();
  ok(/tv-play/.test(s.body), '再按 Esc：收起换台抽屉回播放态', s.body);

  // ── 9. 主题面板（M 键，原生 / 深色 / 影院 / TV 四档直达） ────────────────
  await page.keyboard.press('m'); await sleep(380);
  s = await st();
  ok(/tv-play/.test(s.body) && s.ovlHidden === false && s.ovlRows.length === 4,
    '播放态按 M → 弹出主题面板（原生 / 深色 / 影院 / TV 四档）', 'rows=' + s.ovlRows.length + ' / ' + JSON.stringify(s.ovlRows));
  ok(s.ovlOn === 'TV' && s.ovlFoc === 3 && /当前/.test(s.ovlRows.join(' ')) && /当前：TV/.test(s.ovlHd || ''),
    '主题面板：当前档 TV 标「当前」、焦点落在它', 'on=' + s.ovlOn + ' / foc=' + s.ovlFoc + ' / ' + s.ovlHd);
  await page.keyboard.press('ArrowUp'); await sleep(180);
  s = await st();
  ok(s.ovlFoc === 2 && /影院/.test(s.ovlRows[2] || ''), '主题面板：↑ 选到「影院」', 'foc=' + s.ovlFoc + ' / ' + (s.ovlRows[2] || ''));
  await page.keyboard.press('Escape'); await sleep(320);
  s = await st();
  ok(/tv-play/.test(s.body) && s.ovlHidden === true, '主题面板 Esc：只关面板，TV 播放态不变', s.body + ' / ovlHidden=' + s.ovlHidden);
  await page.keyboard.press('m'); await sleep(320);
  s = await st();
  ok(s.ovlFoc === 3, '再按 M：面板重开，焦点回到当前档 TV', 'foc=' + s.ovlFoc);
  await page.keyboard.press('ArrowUp'); await sleep(140);
  await page.keyboard.press('Enter'); await sleep(760);
  s = await st();
  ok(s.layout === 'cinema' && !/tv-/.test(s.body) && s.theme === 'dark',
    '主题面板回车选「影院」→ 立刻切到影院主题，TV 层卸下', s.layout + ' / theme=' + s.theme + ' / ' + s.body);
  const savedTheme = await page.evaluate(() => {
    try { return JSON.parse(localStorage.getItem('nemo-settings') || '{}').layout || ''; } catch (_) { return ''; }
  });
  ok(savedTheme === 'cinema', '主题面板切换写回设置存储 layout=cinema', savedTheme);

  // 回 TV，再测「选当前 TV 自己」与鼠标点行
  await page.evaluate(() => { saveSettings({ layout: 'tv' }); }); await sleep(780);
  s = await st();
  ok(s.layout === 'tv' && /tv-home/.test(s.body), '重新进入 TV（首页）', s.body);
  await page.keyboard.press('m'); await sleep(340);
  await page.keyboard.press('Enter'); await sleep(320);
  s = await st();
  ok(/tv-home/.test(s.body) && s.ovlHidden === true && /已经是/.test(s.osd || ''),
    '主题面板选当前「TV」自己：只关面板 + OSD「已经是 TV 主题」', s.osd);
  await page.keyboard.press('m'); await sleep(340);
  await page.click('.tv-theme-row[data-i="1"]'); await sleep(780);
  s = await st();
  ok(s.layout === 'focus' && !/tv-/.test(s.body), '主题面板鼠标点「深色」行 → 切到深色主题（focus）', s.layout);
  const savedTheme2 = await page.evaluate(() => {
    try { return JSON.parse(localStorage.getItem('nemo-settings') || '{}').layout || ''; } catch (_) { return ''; }
  });
  ok(savedTheme2 === 'focus', '鼠标切换同样写回设置存储 layout=focus', savedTheme2);

  // ── 10. 原生裸键路径（window.__nemoKey）──────────────────────────────────
  // 原生壳里方向键 / Esc / M 被 hotkeys.rs 的裸键表吞掉、只经 __nemoKey 进网页（网页 keydown 到不了）；
  // 2026-12-17 真机踩坑：__nemoKey 的 Escape 分支没交给 tvKey → TV 里 Esc 完全没反应。
  await page.evaluate(() => { saveSettings({ layout: 'tv' }); }); await sleep(780);
  s = await st();
  const f0 = s.foc;
  const rDown = await page.evaluate(() => window.__nemoKey('ArrowDown')); await sleep(220);
  s = await st();
  ok(rDown === true && s.foc === f0 + 1, '原生裸键 __nemoKey(ArrowDown)：首页列表焦点下移一台', 'ret=' + rDown + ' / foc ' + f0 + '→' + s.foc);
  await page.evaluate(() => window.__nemoKey('ArrowUp')); await sleep(220);
  const rEscHome = await page.evaluate(() => window.__nemoKey('Escape')); await sleep(420);
  s = await st();
  ok(rEscHome === true && /tv-home/.test(s.body) && s.ovlHidden === false && s.askBtns.length === 2,
    '原生裸键 __nemoKey(Escape)：首页 → 弹「退出 TV 模式？」确认框', 'ret=' + rEscHome + ' / ' + s.body + ' / ovl=' + s.ovlHidden);
  const rEscAsk = await page.evaluate(() => window.__nemoKey('Escape')); await sleep(380);
  s = await st();
  ok(rEscAsk === true && /tv-home/.test(s.body) && s.ovlHidden === true,
    '原生裸键 __nemoKey(Escape)：确认框里 Esc = 否，关框留在 TV 首页', s.body + ' / ovl=' + s.ovlHidden);
  const rGrp = await page.evaluate(() => window.__nemoKey('ArrowLeft')); await sleep(340);
  s = await st();
  ok(rGrp === true && /tv-home/.test(s.body) && s.grpHidden === false,
    '原生裸键 __nemoKey(ArrowLeft)：首页 → 弹出分组浮层', 'ret=' + rGrp + ' / grp=' + s.grpHidden);
  const rGrpEsc = await page.evaluate(() => window.__nemoKey('Escape')); await sleep(340);
  s = await st();
  ok(rGrpEsc === true && /tv-home/.test(s.body) && s.grpHidden === true && s.ovlHidden === true,
    '原生裸键 __nemoKey(Escape)：分组浮层 → 只关浮层（不弹退出确认框）', 'grp=' + s.grpHidden + ' / ovl=' + s.ovlHidden);
  await page.keyboard.press('Enter'); await sleep(620);
  s = await st();
  ok(/tv-play/.test(s.body), '（原生 Enter 放行给网页 keydown）TV 首页回车 → 播放态', s.body);
  const rEscPlay = await page.evaluate(() => window.__nemoKey('Escape')); await sleep(480);
  s = await st();
  ok(rEscPlay === true && /tv-home/.test(s.body), '原生裸键 __nemoKey(Escape)：播放态 → 回首页（真机同路径）', s.body);
  await page.keyboard.press('Enter'); await sleep(600);
  const c0 = (await st()).cur;
  await page.evaluate(() => window.__nemoKey('ArrowDown')); await sleep(680);
  s = await st();
  ok(/tv-play/.test(s.body) && !s.drawer && s.cur !== c0,
    '原生裸键 __nemoKey(ArrowDown)：播放态 → 直接切下一台（不弹换台抽屉）', 'cur ' + c0 + ' → ' + s.cur);
  await page.keyboard.press('Enter'); await sleep(520);
  s = await st();
  ok(/tv-switch/.test(s.body), '（原生 Enter 走 keydown）播放态回车 → 呼出换台抽屉', s.body);
  const rEscSw = await page.evaluate(() => window.__nemoKey('Escape')); await sleep(420);
  s = await st();
  ok(rEscSw === true && /tv-play/.test(s.body), '原生裸键 __nemoKey(Escape)：换台抽屉 → 回播放态', s.body);
  const rTheme = await page.evaluate(() => window.__nemoKey('m')); await sleep(380);
  s = await st();
  ok(rTheme === true && s.ovlHidden === false && s.ovlRows.length === 4, '原生裸键 __nemoKey(m)：弹出四档主题面板', 'rows=' + s.ovlRows.length);
  const rEscOvl = await page.evaluate(() => window.__nemoKey('Escape')); await sleep(360);
  s = await st();
  ok(rEscOvl === true && /tv-play/.test(s.body) && s.ovlHidden === true, '原生裸键 __nemoKey(Escape)：只关主题面板、不退出播放态', s.body + ' / ovl=' + s.ovlHidden);

  // ── 11. 首页大预览台里换分组（← 弹浮层 → 回车切换）──────────────────────
  await page.evaluate(() => window.__nemoKey('Escape')); await sleep(460);   // 播放态 → 首页
  await page.keyboard.press('ArrowLeft'); await sleep(380);                  // 首页 ← → 分组浮层
  s = await st();
  ok(/tv-home/.test(s.body) && s.grpHidden === false, '首页大预览台：← 弹分组浮层', s.body + ' / grp=' + s.grpHidden);
  const gOn = s.grpFoc; const gLast = s.grpRows.length - 1;
  for (let i = 0; i < gLast - gOn; i++) { await page.keyboard.press('ArrowDown'); await sleep(70); }
  await sleep(160);
  await page.keyboard.press('Enter'); await sleep(680);
  s = await st();
  ok(/tv-home/.test(s.body) && s.grpHidden === true && s.cat === '' && s.vis > 30 && s.cards === s.vis,
    '首页分组：回车切到「全部频道」→ 留在首页、列表换成全部频道、浮层收起',
    'cat=' + JSON.stringify(s.cat) + ' / vis=' + s.vis + ' / cards=' + s.cards);
  ok(/分组：全部频道/.test(s.osd || ''), '首页分组：OSD 提示「分组：全部频道」', s.osd);

  ok(errs.length === 0, 'pageerror 与非 favicon 的 4xx 资源为 0', JSON.stringify(errs.slice(0, 4)));

  await browser.close();
  if (fail) { console.log('\nTV-MODE: FAIL（' + fail + ' 条）'); process.exit(1); }
  console.log('\nTV-MODE: OK');
})();
