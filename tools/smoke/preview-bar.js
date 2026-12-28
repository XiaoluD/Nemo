// 预览栏 PV 冒烟（2026-12-28，V06 落地）：四个视图态里「顶栏下沿与返回播放之间」那条预览栏的契约。
// 用法: node tools/smoke/preview-bar.js [baseURL]
//
// 守八件事：
//   1. 平时不出（无视图类名 → display:none），上边栏 52px 与 A01 在播面包屑原样未动；
//   2. 开设置视图 → 出现：y 52 起 / 高 92 / 左缘接侧栏（或图标轨）右缘，且它**不在** <header> 里；
//      四个视图的停靠 top 由 52 让到 144（顶栏 52 + 预览栏 92），头部「返回播放」紧跟在它下面；
//   3. 内容与顶栏共源：台名 / 节目名 / 已播% 与 #tbChan / #tbProg / #tbPct 一致，剩余 mm:ss 格式对；
//      缩略图取不到帧时回退台标卡片（有台标用台标、没台标用首字块）；这条里没有「返回播放」；
//   4. 控件：播放 40×40 / 静音 32×32 / 音量条 76×24（role=slider, tabindex=0），靠右对齐不溢出；
//   5. 音量与暂停走既有单一出口：applyVolume / toggleMute / setPauseUI 改完，预览栏同步；
//      音量条支持 ←→ / Home / End（Shift 步长 12）；
//   6. 节目指南 / 我的任务 / 一起看 三个视图同样出现、停靠 top 144；关掉视图就走（display:none）；
//   7. 窄窗让位：≤899 收音量条、≤759 收缩略图、≤641 仍在、≤640 整条隐藏且视图回 top:0；
//   8. 原生镜像（App 壳，2026-12-28 A2）：注入假 __TAURI_INTERNALS__ 走真 nativeBridge + mpvOn，
//      原生回 ok 后挂 body.pv-native（.pv-art 透明、回退卡收起），pvrect 上报矩形 = #pvArt 盒；
//      关视图 / 拖窄到 ≤759 → 摘 pv-native 并发 pvrect on:false 收起镜像。
const { chromium, executablePath } = require('./pw-launch.js');
const BASE = process.argv[2] || 'http://127.0.0.1:39107';
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

let fail = 0;
const ok = (cond, label, extra) => {
  console.log(`${cond ? 'OK  ' : 'FAIL'} ${label}${extra ? ' — ' + extra : ''}`);
  if (!cond) fail = 1;
};

(async () => {
  const browser = await chromium.launch({ executablePath, headless: true, args: ['--no-first-run'] });
  const ctx = await browser.newContext({ viewport: { width: 1440, height: 900 } });
  await ctx.addInitScript(() => {
    try { document.cookie = 'nemo-auth-ok=ok; path=/'; } catch (_) { /* 隐私模式：下面如实失败 */ }
  });
  const page = await ctx.newPage();
  const errs = [];
  page.on('pageerror', (e) => errs.push(String(e).slice(0, 160)));
  await page.goto(BASE + '/index.html', { waitUntil: 'domcontentloaded' });
  await sleep(2000);

  // ---------- 1. 平时不出；顶栏仍是 52 + A01 ----------
  const idle = await page.evaluate(() => {
    const g = (id) => document.getElementById(id);
    const bar = g('pvBar'), tb = g('topbar');
    return {
      hasBar: !!bar,
      inHeader: !!(bar && bar.closest('header')),
      barDisplay: bar ? getComputedStyle(bar).display : '',
      topbarH: tb ? Math.round(tb.getBoundingClientRect().height) : -1,
      a01: !!g('tbChan') && !!g('tbProg') && !!g('tbPct') && !!g('tbSep'),
      kids: tb ? tb.children.length : -1,
    };
  });
  ok(idle.hasBar && idle.inHeader === false && idle.barDisplay === 'none',
    '预览栏常驻挂载点存在、不在 <header> 里、无视图时 display:none', `display ${idle.barDisplay}`);
  ok(idle.topbarH === 52 && idle.a01 && idle.kids === 1,
    '上边栏仍是 52px 单子节点、A01 在播面包屑（#tbChan/#tbProg/#tbPct/#tbSep）原样',
    `h ${idle.topbarH} / kids ${idle.kids}`);

  // ---------- 2. 设置视图：位置 + 让位 + 几何 ----------
  await page.evaluate(async () => {
    setSettingsOpen(true);
    await new Promise((r) => setTimeout(r, 350));
  });
  const geo = await page.evaluate(() => {
    const g = (id) => document.getElementById(id);
    const r = (el) => { const b = el.getBoundingClientRect(); return { x: Math.round(b.x), y: Math.round(b.y), w: Math.round(b.width), h: Math.round(b.height), r: Math.round(b.right) }; };
    const bar = g('pvBar');
    const kids = [...bar.children].map((k) => ({ c: k.className, r: Math.round(k.getBoundingClientRect().right) }));
    return {
      bodyCls: document.body.classList.contains('settings-view'),
      barDisplay: getComputedStyle(bar).display,
      bar: r(bar),
      scrim: r(g('settingsScrim')),
      head: r(document.querySelector('#settingsScrim .settings-head')),
      back: r(g('settingsClose')),
      art: r(g('pvArt')),
      play: r(g('pvPlay')),
      mute: r(g('pvMute')),
      vol: r(g('pvVol')),
      maxRight: Math.max(...kids.map((k) => k.r)),
      overflow: bar.scrollWidth > bar.clientWidth,
      live: (bar.querySelector('.pv-live') || {}).textContent || '',
      bg: getComputedStyle(bar).backgroundColor,
    };
  });
  ok(geo.bodyCls && geo.barDisplay === 'flex', '打开设置视图 → body.settings-view 且预览栏 display:flex', `display ${geo.barDisplay}`);
  ok(geo.bar.y === 52 && geo.bar.h === 92, '预览栏贴顶栏下沿：y 52、高 92', `y ${geo.bar.y} / h ${geo.bar.h}`);
  ok(geo.bar.x === geo.scrim.x && geo.bar.x + geo.bar.w === 1440, '预览栏与视图同宽同左缘（从侧栏/图标轨右缘铺到窗口右缘）', `bar ${geo.bar.x}+${geo.bar.w} / scrim ${geo.scrim.x}`);
  ok(geo.scrim.y === 144 && geo.head.y === 144, '四个视图停靠 top 让到 144（52 顶栏 + 92 预览栏），头部「返回播放」紧跟在预览栏下', `scrim ${geo.scrim.y} / head ${geo.head.y}`);
  ok(geo.back.y >= geo.bar.y + geo.bar.h && geo.back.x === geo.art.x,
    '「返回播放」胶囊在预览栏下方、左缘与缩略图对齐（内容左内衬 20）', `back ${geo.back.x},${geo.back.y} / art ${geo.art.x}`);
  ok(geo.art.w === 128 && geo.art.h === 72 && geo.play.w === 40 && geo.play.h === 40
    && geo.mute.w === 32 && geo.mute.h === 32 && geo.vol.w === 76 && geo.vol.h === 24,
    '几何：缩略图 128×72 · 播放 40×40 · 静音 32×32 · 音量条 76×24',
    `art ${geo.art.w}×${geo.art.h} / play ${geo.play.w}×${geo.play.h} / mute ${geo.mute.w}×${geo.mute.h} / vol ${geo.vol.w}×${geo.vol.h}`);
  ok(geo.maxRight === 1420 && !geo.overflow && geo.vol.r === 1420,
    '控制组靠右贴内容右内衬 20、不溢出', `maxRight ${geo.maxRight} / overflow ${geo.overflow}`);

  // ---------- 3. 内容与顶栏共源 + 台标卡片回退 ----------
  const content = await page.evaluate(async () => {
    const g = (id) => document.getElementById(id);
    // 给这个台塞一段正在播的 EPG（不依赖内置 EPG 是否已拉到）：已播 ~91%、剩 ~08:06
    const nowMs = Date.now();
    state.epg = state.epg || { map: new Map() };
    if (!state.epg.map) state.epg.map = new Map();
    state.epg.map.set(normName('CCTV-4 中文国际'), [{ title: '国家记忆 · 2026-185', start: nowMs - 4900000, stop: nowMs + 486000 }]);
    stateW.current({ name: 'CCTV-4 中文国际', url: 'http://127.0.0.1:1/x.m3u8', group: '央视' });
    renderNowMeta();
    await new Promise((r) => setTimeout(r, 200));
    const pick = () => ({
      tbChan: g('tbChan').textContent, tbProg: g('tbProg').textContent, tbPct: g('tbPct').textContent,
      pvChan: g('pvChan').textContent, pvProg: g('pvProg').textContent,
      pvPct: g('pvPct').textContent, pvRem: g('pvRem').textContent,
      pctHidden: g('pvPct').hidden, remHidden: g('pvRem').hidden,
      pctVar: g('pvArt').style.getPropertyValue('--pct'),
      fbHidden: g('pvFb').hidden, thumbHidden: g('pvThumb').hidden,
      logoHidden: g('pvLogo').hidden, logoSrc: g('pvLogo').getAttribute('src') || '',
      iniHidden: g('pvInitial').hidden, iniText: g('pvInitial').textContent,
      idleCls: g('pvBar').classList.contains('is-idle'),
      liveDisp: getComputedStyle(g('pvBar').querySelector('.pv-live')).display,
      fillH: Math.round(g('pvBar').querySelector('.pv-artfill').getBoundingClientRect().height),
      hasBack: !!g('pvBar').querySelector('.pv-back'),
      // —— 缩影浮层（2026-12-28 二改）——
      artProg: g('pvArtProg').textContent, artProgHidden: g('pvArtProg').hidden,
      shadeDisp: getComputedStyle(g('pvBar').querySelector('.pv-shade')).display,
      miniDisp: getComputedStyle(g('pvBar').querySelector('.pv-mini')).display,
      miniPause: getComputedStyle(g('pvBar').querySelector('.pv-m-pause')).display,
      miniPlay: getComputedStyle(g('pvBar').querySelector('.pv-m-play')).display,
      minRect: (() => { const b = g('pvBar').querySelector('.pv-mini').getBoundingClientRect(), a = g('pvArt').getBoundingClientRect(); return { w: Math.round(b.width), h: Math.round(b.height), r: Math.round(a.right - b.right), b: Math.round(a.bottom - b.bottom) }; })(),
      progRect: (() => { const p = g('pvArtProg').getBoundingClientRect(), a = g('pvArt').getBoundingClientRect(); return { l: Math.round(p.left - a.left), gap: Math.round(g('pvBar').querySelector('.pv-artfill').getBoundingClientRect().top - p.bottom) }; })(),
      fbBg: getComputedStyle(g('pvFb')).backgroundColor,
    });
    const out = { on: pick() };
    // 台名不含在清单里的频道 → 无台标、无节目单 → 首字块 + 占位文案
    stateW.current({ name: '不存在台 ZZ9', url: 'http://127.0.0.1:1/none.m3u8', group: '其他' });
    renderNowMeta();
    await new Promise((r) => setTimeout(r, 200));
    out.off = pick();
    // 没台在播（is-idle）→ 缩影浮层（遮罩 / 节目名 / 进度线 / 直播 / 迷你暂停）全部收起
    stateW.current(null);
    renderNowMeta();
    await new Promise((r) => setTimeout(r, 200));
    out.nochan = pick();
    // 还原
    stateW.current({ name: 'CCTV-4 中文国际', url: 'http://127.0.0.1:1/x.m3u8', group: '央视' });
    renderNowMeta();
    await new Promise((r) => setTimeout(r, 150));
    return out;
  });
  const on = content.on;
  ok(on.pvChan === 'CCTV-4 中文国际' && on.pvChan === on.tbChan && on.pvProg === on.tbProg && on.pvProg.length > 0,
    '台名 / 节目名与顶栏 A01 共源（#tbChan / #tbProg 同文案）', `「${on.pvChan}」/「${on.pvProg}」`);
  ok(/^已播 \d+%$/.test(on.pvPct) && on.pvPct === on.tbPct && /^剩余 \d{2}:\d{2}$/.test(on.pvRem) && !on.pctHidden && !on.remHidden,
    '已播 NN%（与 #tbPct 一致）+ 剩余 mm:ss', `${on.pvPct} · ${on.pvRem}`);
  ok(parseFloat(on.pctVar) > 0 && parseFloat(on.pctVar) <= 1, '缩略图底边进度线 --pct ∈ (0,1]', on.pctVar);
  ok(on.idleCls === false && on.fillH === 3 && on.liveDisp !== 'none',
    '有台在播：底边 3px 进度线 + 左上「直播」角标显示', `fill ${on.fillH}px / live ${on.liveDisp}`);
  ok(on.thumbHidden === true && on.fbHidden === false && on.logoHidden === false && /logo\/tv\/CCTV4\.png$/.test(on.logoSrc) && on.iniHidden === true,
    '网页静态服务无真实 <video> 帧 → 缩略图垫深色舞台底 + 原色（tv/ 白图形）台标水印，首字块隐藏',
    `${on.logoSrc} / bg ${on.fbBg}`);
  ok(on.fbBg !== 'rgba(0, 0, 0, 0)', '无帧时的底是深色舞台（--color-media-backdrop），不再是浅色品牌渐变卡片', on.fbBg);
  ok(on.artProg === on.pvProg && on.artProgHidden === false && on.shadeDisp !== 'none' && on.progRect.l === 6 && on.progRect.gap >= 3,
    '缩影浮层：底部渐变遮罩 + 节目名（与 #pvProg 同文案，左内衬 6，悬在 3px 进度线上方）',
    `「${on.artProg}」/ gap ${on.progRect.gap}px`);
  ok(on.miniDisp !== 'none' && on.miniPause === 'block' && on.miniPlay === 'none'
    && on.minRect.w === 14 && on.minRect.h === 14 && on.minRect.r === 5 && on.minRect.b === 7,
    '缩影右下：14×14 白圆迷你暂停圆点（播放中两竖，距右 5 / 距底 7）', JSON.stringify(on.minRect));
  ok(on.hasBack === false, '预览栏里没有「返回播放」（四个视图头部各自已有胶囊）');
  const off = content.off;
  ok(off.pvChan === '不存在台 ZZ9' && off.pvProg === '暂无节目信息' && off.pctHidden && off.remHidden,
    '无 EPG 的台：节目名「暂无节目信息」，已播% / 剩余 都藏起来', `「${off.pvProg}」`);
  ok(off.artProg === '' && off.artProgHidden === true && off.miniDisp !== 'none',
    '无 EPG 的台：缩影里节目名不占位（迷你暂停 / 进度线仍在）', `「${off.artProg}」/ mini ${off.miniDisp}`);
  ok(off.logoHidden === true && off.iniHidden === false && off.iniText === '不',
    '没台标 → 首字块兜底（台名首个非空白字）', `首字「${off.iniText}」`);
  const nochan = content.nochan;
  ok(nochan.idleCls === true && nochan.pvChan === '未播放' && nochan.liveDisp === 'none' && nochan.fillH === 0
    && nochan.shadeDisp === 'none' && nochan.artProgHidden === true && nochan.miniDisp === 'none',
    '没台在播（is-idle）：缩影浮层（遮罩 / 节目名 / 进度线 / 直播 / 迷你暂停）全部收起',
    `idle ${nochan.idleCls} / mini ${nochan.miniDisp}`);

  // ---------- 4. 控件：音量 / 静音 / 键盘 ----------
  const ctl = await page.evaluate(() => {
    const g = (id) => document.getElementById(id);
    const snap = () => ({
      now: g('pvVol').getAttribute('aria-valuenow'), txt: g('pvVol').getAttribute('aria-valuetext'),
      volVar: g('pvVol').style.getPropertyValue('--vol'), muted: g('pvVolWrap').classList.contains('is-muted'),
      muteLabel: g('pvMute').getAttribute('aria-label'),
      iMuted: getComputedStyle(g('pvMute').querySelector('.pv-i-muted')).display,
      iVol: getComputedStyle(g('pvMute').querySelector('.pv-i-vol')).display,
      volInput: g('vol').value,
    });
    const out = {};
    out.sliderAttrs = [g('pvVol').getAttribute('role'), g('pvVol').getAttribute('tabindex')];
    applyVolume(40, true);
    out.v40 = snap();
    g('pvMute').click();
    out.muted = snap();
    g('pvMute').click();
    out.unmuted = snap();
    return out;
  });
  ok(ctl.sliderAttrs[0] === 'slider' && ctl.sliderAttrs[1] === '0', '音量条 role=slider / tabindex=0（可聚焦可键盘调）', ctl.sliderAttrs.join('/'));
  ok(ctl.v40.now === '40' && ctl.v40.volVar === '0.4' && ctl.v40.txt === '音量 40%' && ctl.v40.volInput === '40',
    'applyVolume(40) → 滑块 aria-valuenow 40 / --vol 0.4 / 与原音量 input 同值', JSON.stringify([ctl.v40.now, ctl.v40.volVar]));
  ok(ctl.muted.now === '0' && ctl.muted.muted === true && ctl.muted.muteLabel === '取消静音' && ctl.muted.iMuted === 'block' && ctl.muted.iVol === 'none',
    '点静音键 → 走 toggleMute：muted 0 / is-muted / 图标换斜杠 / 可访问名「取消静音」');
  ok(ctl.unmuted.now === '40' && ctl.unmuted.muted === false && ctl.unmuted.muteLabel === '静音' && ctl.unmuted.iVol === 'block',
    '再点一次恢复原音量 40 与喇叭图标', ctl.unmuted.now);

  await page.focus('#pvVol');
  const kbd = [];
  for (const [key, shift] of [['ArrowRight', false], ['ArrowRight', true], ['Home', false], ['End', false], ['ArrowLeft', false]]) {
    if (shift) await page.keyboard.down('Shift');
    await page.keyboard.down(key); await page.keyboard.up(key);
    if (shift) await page.keyboard.up('Shift');
    kbd.push(await page.evaluate(() => ({ v: document.getElementById('pvVol').getAttribute('aria-valuenow'), m: document.getElementById('pvVolWrap').classList.contains('is-muted') })));
  }
  ok(kbd[0].v === '46' && kbd[1].v === '58' && kbd[2].v === '0' && kbd[2].m === true && kbd[3].v === '100' && kbd[4].v === '94',
    '音量条键盘：→ +6 / Shift+→ +12 / Home 0（静音态）/ End 100 / ← −6', kbd.map((k) => k.v).join(' → '));

  // 指针拖到 25%
  const vr = await page.evaluate(() => { const b = document.getElementById('pvVol').getBoundingClientRect(); return { x: b.x, y: b.y, w: b.width, h: b.height }; });
  await page.mouse.move(vr.x + vr.w * 0.1, vr.y + vr.h / 2);
  await page.mouse.down();
  await page.mouse.move(vr.x + vr.w * 0.6, vr.y + vr.h / 2);
  await page.mouse.move(vr.x + vr.w * 0.25, vr.y + vr.h / 2);
  await page.mouse.up();
  const dragVol = await page.evaluate(() => document.getElementById('pvVol').getAttribute('aria-valuenow'));
  ok(dragVol === '25', '指针按下 + 拖动音量条 → 跟手落到 25%', dragVol);

  // ---------- 5. 暂停态同步 ----------
  const pause = await page.evaluate(() => {
    const g = (id) => document.getElementById(id);
    const cs = (el, p) => getComputedStyle(el)[p];
    const snap = () => ({
      paused: g('pvBar').classList.contains('is-paused'),
      label: g('pvPlay').getAttribute('aria-label'),
      iPlay: cs(g('pvPlay').querySelector('.pv-i-play'), 'display'),
      iPause: cs(g('pvPlay').querySelector('.pv-i-pause'), 'display'),
      mPlay: cs(g('pvBar').querySelector('.pv-m-play'), 'display'),
      mPause: cs(g('pvBar').querySelector('.pv-m-pause'), 'display'),
      disabled: g('pvPlay').disabled,
    });
    const out = { init: snap() };
    setPauseUI(true);
    out.paused = snap();
    setPauseUI(false);
    out.playing = snap();
    // enablePause 改完 #pause.disabled 会回调 setPauseUI → 预览栏播放键的禁用态跟着它走
    enablePause(true);
    out.enabled = snap();
    enablePause(false);
    out.disabled = snap();
    enablePause(true);
    return out;
  });
  ok(pause.paused.paused === true && pause.paused.label === '播放' && pause.paused.iPlay === 'block' && pause.paused.iPause === 'none'
    && pause.paused.mPlay === 'block' && pause.paused.mPause === 'none',
    'setPauseUI(true) → 预览栏 is-paused：播放键与缩影右下迷你圆点一起换三角图标、aria-label「播放」', JSON.stringify(pause.paused));
  ok(pause.playing.paused === false && pause.playing.label === '暂停' && pause.playing.iPause === 'block'
    && pause.playing.mPause === 'block' && pause.playing.mPlay === 'none',
    'setPauseUI(false) → 复位为两竖 + 「暂停」（迷你圆点跟着回两竖）');
  ok(pause.enabled.disabled === false && pause.disabled.disabled === true,
    '预览栏播放键的禁用态跟 #pause 走（enablePause(on) 开/关）', `${pause.enabled.disabled} / ${pause.disabled.disabled}`);

  // ---------- 6. 其余三个视图 ----------
  const views = await page.evaluate(async () => {
    const g = (id) => document.getElementById(id);
    const out = {};
    const snap = (id) => {
      const sc = g(id).getBoundingClientRect(), bar = g('pvBar').getBoundingClientRect();
      return { disp: getComputedStyle(g('pvBar')).display, top: Math.round(sc.top), left: Math.round(sc.left), barLeft: Math.round(bar.left), barTop: Math.round(bar.top) };
    };
    // 节目指南
    setSettingsOpen(false);
    await new Promise((r) => setTimeout(r, 200));
    out.closed = getComputedStyle(g('pvBar')).display;
    openGuide({});
    await new Promise((r) => setTimeout(r, 500));
    out.guide = snap('epgGridScrim');
    out.guideBack = (() => { const b = g('gBack').getBoundingClientRect(); return Math.round(b.top) >= 144 && Math.round(b.bottom) <= 300; })();
    closeGuide();
    await new Promise((r) => setTimeout(r, 200));
    // 我的任务
    openNotifyDrawer('book');
    await new Promise((r) => setTimeout(r, 300));
    out.notify = snap('notifyScrim');
    out.notifyAlign = Math.abs(Math.round(g('notifyBack').getBoundingClientRect().left) - Math.round(g('pvArt').getBoundingClientRect().left)) === 0;
    closeDrawer('notifyScrim');
    await new Promise((r) => setTimeout(r, 200));
    // 一起看（打开要配端点；这里直接翻外壳 + 视图类名，验 CSS 这一半）
    g('watchScrim').hidden = false;
    document.body.classList.add('watch-view');
    await new Promise((r) => setTimeout(r, 200));
    out.watch = snap('watchScrim');
    closeDrawer('watchScrim');
    await new Promise((r) => setTimeout(r, 200));
    out.after = getComputedStyle(g('pvBar')).display;
    return out;
  });
  ok(views.closed === 'none', '关掉设置视图 → 预览栏随之隐藏（display:none）', views.closed);
  for (const k of ['guide', 'notify', 'watch']) {
    const v = views[k];
    ok(v.disp === 'flex' && v.top === 144 && v.barTop === 52 && v.left === v.barLeft,
      `${k} 视图：预览栏显示、停靠 top 144、左缘与视图对齐`, JSON.stringify(v));
  }
  ok(views.guideBack === true, '节目指南头部「返回播放」在预览栏下方（胶囊整颗落在 144 之下）');
  ok(views.notifyAlign === true, '我的任务「返回播放」与缩略图左缘对齐（同为内容内衬 20）');
  ok(views.after === 'none', '关掉最后一个视图 → 预览栏隐藏', views.after);

  // ---------- 7. 窄窗让位（同一页改视口） ----------
  await page.setViewportSize({ width: 900, height: 860 });
  await page.evaluate(async () => { setSettingsOpen(true); await new Promise((r) => setTimeout(r, 250)); });
  const w900 = await page.evaluate(() => ({
    vtr: getComputedStyle(document.getElementById('pvVol')).display,
    art: getComputedStyle(document.getElementById('pvArt')).display,
    bar: getComputedStyle(document.getElementById('pvBar')).display,
    overflow: document.getElementById('pvBar').scrollWidth > document.getElementById('pvBar').clientWidth,
  }));
  ok(w900.bar === 'flex' && w900.vtr !== 'none' && w900.art !== 'none' && !w900.overflow,
    '900px：缩略图 + 音量条都还在、不溢出', JSON.stringify(w900));

  await page.setViewportSize({ width: 860, height: 860 });
  await sleep(120);
  const w860 = await page.evaluate(() => ({
    vtr: getComputedStyle(document.getElementById('pvVol')).display,
    art: getComputedStyle(document.getElementById('pvArt')).display,
    play: getComputedStyle(document.getElementById('pvPlay')).display,
    overflow: document.getElementById('pvBar').scrollWidth > document.getElementById('pvBar').clientWidth,
  }));
  ok(w860.vtr === 'none' && w860.art !== 'none' && !w860.overflow,
    '≤899：先收音量条（缩略图 + 信息 + 播放/静音 仍在）', JSON.stringify(w860));

  await page.setViewportSize({ width: 700, height: 860 });
  await sleep(120);
  const w700 = await page.evaluate(() => ({
    art: getComputedStyle(document.getElementById('pvArt')).display,
    bar: getComputedStyle(document.getElementById('pvBar')).display,
    info: Math.round(document.querySelector('.pv-info').getBoundingClientRect().width),
    overflow: document.getElementById('pvBar').scrollWidth > document.getElementById('pvBar').clientWidth,
  }));
  ok(w700.art === 'none' && w700.bar === 'flex' && w700.info > 300 && !w700.overflow,
    '≤759：再收缩略图（只剩信息 + 播放 + 静音）', JSON.stringify(w700));

  await page.setViewportSize({ width: 640, height: 800 });
  await sleep(160);
  const w640 = await page.evaluate(() => ({
    bar: getComputedStyle(document.getElementById('pvBar')).display,
    scrimTop: Math.round(document.getElementById('settingsScrim').getBoundingClientRect().top),
    left: Math.round(document.getElementById('settingsScrim').getBoundingClientRect().left),
    bodyCls: document.body.classList.contains('settings-view'),
  }));
  ok(w640.bodyCls && w640.bar === 'none' && w640.scrimTop === 0 && w640.left === 0,
    '≤640：整条预览栏隐藏，视图回到全屏停靠（top:0 / left:0）', JSON.stringify(w640));

  // ---------- 8. 原生镜像（App 壳模拟，2026-12-28 A2） ----------
  // 网页冒烟没有原生壳：这里用一份假的 __TAURI_INTERNALS__ 让 00-tauri-bridge 装出
  // nativeBridge（html.native + mpvCall 走 invoke('mpv_call')），把 pvrect 上报与
  // body.pv-native 的挂/摘时机钉住；真正的镜像画面在 App 里验（tick.log 的 [pv] 镜像落位）。
  const ctx2 = await browser.newContext({ viewport: { width: 1440, height: 900 } });
  await ctx2.addInitScript(() => {
    try { document.cookie = 'nemo-auth-ok=ok; path=/'; } catch (_) { /* 同主上下文 */ }
    window.__inv = [];
    window.__TAURI_INTERNALS__ = { invoke: (cmd, args) => {
      window.__inv.push({ cmd, args });
      return Promise.resolve({ ok: true });
    } };
  });
  const p2 = await ctx2.newPage();
  await p2.goto(BASE + '/index.html', { waitUntil: 'domcontentloaded' });
  await sleep(1800);
  const mirOpen = await p2.evaluate(async () => {
    const g = (id) => document.getElementById(id);
    mpvOn = true;
    setSettingsOpen(true);
    await new Promise((r) => setTimeout(r, 1300));
    const art = g('pvArt').getBoundingClientRect();
    const rects = window.__inv.filter((x) => x.cmd === 'mpv_call' && x.args && x.args.msg && x.args.msg.op === 'pvrect').map((x) => x.args.msg);
    return {
      native: document.documentElement.classList.contains('native'),
      has: document.body.classList.contains('pv-native'),
      rects: rects,
      art: [Math.round(art.left), Math.round(art.top), Math.round(art.width), Math.round(art.height)],
      artBg: getComputedStyle(g('pvArt')).backgroundColor,
      fb: getComputedStyle(g('pvFb')).display,
      barBorder: getComputedStyle(g('pvBar')).borderBottomWidth,
    };
  });
  const lastOn = mirOpen.rects.filter((r) => r.on).slice(-1)[0] || {};
  ok(mirOpen.native && mirOpen.has && mirOpen.artBg === 'rgba(0, 0, 0, 0)' && mirOpen.fb === 'none',
    'App 壳 + mpv 在播：原生确认后挂 pv-native，缩略图让出透明洞（.pv-art 透明、回退卡收起）',
    `bg ${mirOpen.artBg} / border ${mirOpen.barBorder}`);
  ok(lastOn.on === true && lastOn.vw === 1440 && lastOn.vh === 900
    && lastOn.t === mirOpen.art[1] && 900 - lastOn.b === mirOpen.art[1] + mirOpen.art[3]
    && 1440 - lastOn.l - lastOn.r === mirOpen.art[2] && 900 - lastOn.t - lastOn.b === mirOpen.art[3],
    'pvrect 上报的矩形 = #pvArt 的盒（内缩量口径与 geometry 一致：l/t/r/b + vw/vh）', JSON.stringify(lastOn));
  const mirClose = await p2.evaluate(async () => {
    setSettingsOpen(false);
    await new Promise((r) => setTimeout(r, 400));
    const rects = window.__inv.filter((x) => x.cmd === 'mpv_call' && x.args && x.args.msg && x.args.msg.op === 'pvrect').map((x) => x.args.msg);
    return { has: document.body.classList.contains('pv-native'), last: rects[rects.length - 1] || {}, n: rects.length };
  });
  ok(mirClose.has === false && mirClose.last.on === false,
    '关掉视图（观察器即时响应）→ 摘 pv-native + 发 pvrect on:false 收起镜像', JSON.stringify(mirClose.last));
  const mirBefore = await p2.evaluate(async () => {
    mpvOn = true;
    setSettingsOpen(true);
    await new Promise((r) => setTimeout(r, 1300));
    return document.body.classList.contains('pv-native');
  });
  await p2.setViewportSize({ width: 700, height: 860 });
  await sleep(600);
  const mirNarrow = await p2.evaluate(() => {
    const rects = window.__inv.filter((x) => x.cmd === 'mpv_call' && x.args && x.args.msg && x.args.msg.op === 'pvrect').map((x) => x.args.msg);
    return { has: document.body.classList.contains('pv-native'), last: rects[rects.length - 1] || {} };
  });
  ok(mirBefore === true && mirNarrow.has === false && mirNarrow.last.on === false,
    '拖窄到 ≤759 缩略图收起 → 摘类 + on:false（不留没人填的透明洞）', JSON.stringify(mirNarrow.last));
  await ctx2.close();

  ok(errs.length === 0, '无 pageerror', errs.join(' | '));
  await browser.close();
  console.log(fail ? 'PREVIEW-BAR: FAIL' : 'PREVIEW-BAR: OK');
  process.exit(fail);
})();
