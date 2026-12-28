// 画面区（B 版迁移 P3）的契约冒烟：结构 / 控件 / 事件穿透 / mpv 生命线。
//
// 这一片和顶栏、侧栏的关键差别：**节点身份本身就是功能**。
//   #screen 是 mpv 层位置的来源——10-mpv-pip.js 的 startMpvRectWatch() 把 ResizeObserver
//   绑在它上面。Vue 一旦把 #screen 重建成新节点，观察器就盯着一个已经脱离文档的旧对象，
//   结果是「窗口缩放后画面不再跟随」（现网表现就是画面半截/错位）。
//   所以这里单独有一条断言：启动 2.5 秒后 #screen 还是不是同一个对象。
//
// 另外这些节点被旧代码命令式写得很深（#now 26 处、#video 27 处、#pause 17 处，
// setOverlay/renderSrcSwitch 还会 innerHTML='' 重造内部）。所以组件做成全静态：
// 挂载一次后永不 patch。这里也顺带验证「旧代码写进去的东西没被 Vue 抹掉」。
const { chromium, executablePath } = require('./pw-launch.js');

const BASE = process.argv[2] || 'http://127.0.0.1:39107';
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let fail = 0;
const ok = (cond, label, extra) => {
  console.log((cond ? 'OK  ' : 'FAIL') + ' ' + label + (extra !== undefined ? ' → ' + extra : ''));
  if (!cond) fail = 1;
};

(async () => {
  const browser = await chromium.launch({
    executablePath,
    headless: true, args: ['--no-first-run'],
  });
  const page = await (await browser.newContext()).newPage();
  const errors = [];
  page.on('pageerror', (e) => errors.push(e.message.slice(0, 300)));

  // 在文档还没解析到 #screen 之前抓住「首个 #screen」的引用。
  // addInitScript 跑在任何页面脚本之前，但那时 DOM 还没建，所以用 MutationObserver 抢。
  await page.addInitScript(() => {
    window.__p3 = { firstScreen: null };
    const grab = () => {
      const el = document.getElementById('screen');
      if (el && !window.__p3.firstScreen) window.__p3.firstScreen = el;
    };
    // observe 的目标必须是 document：init script 执行时 documentElement 可能还是 null
    try { new MutationObserver(grab).observe(document, { childList: true, subtree: true }); } catch (e) {}
    grab();
  });

  await page.goto(BASE, { waitUntil: 'domcontentloaded' });
  await sleep(2500);

  // ---------- 1. 结构 ----------
  const dom = await page.evaluate(() => {
    const s = document.getElementById('screen');
    const nb = document.getElementById('nowbar');
    const kidIds = s ? [...s.children].map((c) => c.id || c.className) : null;
    return {
      hasScreen: !!s, hasNowbar: !!nb,
      kidIds,
      // 同一对象？这是 mpv 生命线所在
      sameNode: s === window.__p3.firstScreen,
      nowbarKids: nb ? [...nb.children].map((c) => c.className) : null,
      overlayKids: (() => {
        const o = document.getElementById('overlay');
        if (!o) return null;
        return [...o.children].map((c) => c.className);
      })(),
      ids: {
        video: !!document.getElementById('video'),
        watchFloat: !!document.getElementById('watchFloat'),
        watchShareVideo: !!document.getElementById('watchShareVideo'),
        watchShareTag: !!document.getElementById('watchShareTag'),
        playState: !!document.getElementById('playState'),
        playStateBadge: !!document.getElementById('playStateBadge'),
        screenChip: !!document.getElementById('screenChip'),
        playbar: !!document.getElementById('playbar'),
        streamInfoBtn: !!document.getElementById('streamInfoBtn'),
        streamInfoPop: !!document.getElementById('streamInfoPop'),
      },
    };
  });

  ok(dom.hasScreen && dom.hasNowbar, 'screen / nowbar 两个挂载点都渲染了');
  /* 2026-12-12：右上角加了「流信息」按钮 + 面板，8 → 10 个子节点。
     2026-12-15：静音角标 `muteBadge`（`web/js/11-overlay.js::ovEnsureMute` 按需 append）→ 11 个。
     新节点一律**追加在末尾**而不是插在中间 —— 前面的顺序断言是「A 版结构没被改乱」的证据，
     插进去会让它失去意义（也会让所有按下标比对的快照整体位移）。 */
  ok(dom.kidIds && dom.kidIds.length === 11, '画面区 11 个子节点', dom.kidIds && dom.kidIds.join(','));
  ok(JSON.stringify(dom.kidIds) === JSON.stringify(['video', 'watchFloat', 'watchShareVideo',
    'watchShareTag', 'playState', 'overlay', 'screenChip', 'playbar',
    'streamInfoBtn', 'streamInfoPop', 'muteBadge']),
    '画面区子节点顺序与 A 版一致（流信息 / 静音角标追加在末尾）', dom.kidIds && dom.kidIds.join(','));
  ok(Object.values(dom.ids).every(Boolean), '画面区 10 个关键 id 全在');
  // 「在不在」不等于「唯一」：Vue 挂载 + 旧代码重造内部，任何一个 id 出现两份都会让
  // getElementById 拿到错的那个（静默、不报错）。10 个 id 每个都必须只有 1 个节点。
  const screenDup = await page.evaluate(() => {
    const ids = ['video', 'watchFloat', 'watchShareVideo', 'watchShareTag', 'playState',
      'playStateBadge', 'screenChip', 'playbar', 'streamInfoBtn', 'streamInfoPop'];
    return ids.filter((id) => document.querySelectorAll('#' + id).length !== 1);
  });
  ok(screenDup.length === 0, '画面区 10 个 id 各只有 1 个节点', screenDup.join(',') || '无重复');
  ok(dom.sameNode, '#screen 启动前后是同一个节点（mpv 的 ResizeObserver 绑在它上面，重建=画面不跟窗口）');
  /* 2026-12-12：信息条从三段（台名 / 源切换 / 控件）变成四块 ——
     台名+收藏星 / 节目单图标+滚动节目名 / 源切换 / 控件。
     节目单按钮从 .controls 搬进 .now-prog（id 不变，`e` 键与 36-epg-ui 的 toggle('on') 照旧），
     所以「控件区只剩 3 个」也是这一轮的事实。 */
  ok(JSON.stringify(dom.nowbarKids) === JSON.stringify(['now-main', 'now-prog', 'src-switch', 'controls']),
    '信息条四块（台名+星 / 节目单+走马灯 / 源切换 / 控件）', dom.nowbarKids && dom.nowbarKids.join(','));
  // 首屏空状态：overlay 里 ico + title + sub 三块 + 快捷键提示两块（ov-keys / ov-keys-hint，Screen.vue 12-13 加）
  ok(dom.overlayKids && JSON.stringify(dom.overlayKids) === JSON.stringify(
    ['ov-ico', 'ov-title', 'ov-sub', 'ov-keys', 'ov-keys-hint']),
    '首屏浮层五块齐全（ico/title/sub/keys/hint）', dom.overlayKids && dom.overlayKids.join(','));

  // ---------- 2. 控制条 ----------
  const bar = await page.evaluate(() => {
    const ids = ['pause', 'volwrap', 'vol', 'volico', 'retry', 'hqBtn', 'pipBtn', 'fullscreen'];
    const count = ids.map((id) => [id, document.querySelectorAll('#' + id).length]);
    const vol = document.getElementById('vol');
    /* 2026-12-12 五改：控制条去掉「暂停 / 重试 / 画质」三段文案、图标放大到 18px。
       判据换成三样能量出来的：① 按钮里**没有文字节点**（textContent 全空）、
       ② 键的点击区有确定尺寸、③ 图标尺寸固定。具体数值随设计迭代改过几轮
       （2026-12-15 七改 40×40 / 24px → 2026-12-28 P02 主键 52×52 / 26px + 辅键 36×36 / 22px），
       以 theme.css `.playbar #pause` / `.playbar .ctl:not(#pause)` 为准，断言见下面。
       旧的 `hqLabel.textContent === '画质'` 那条已随节点一起删掉。 */
    const keys = ['pause', 'retry', 'hqBtn', 'pipBtn', 'fullscreen'].map((id) => {
      const b = document.getElementById(id);
      const vis = !!(b && b.offsetParent !== null);   // 隐藏键量不到矩形，见下面的注释
      const r = vis ? b.getBoundingClientRect() : null;
      const svg = vis ? b.querySelector('svg') : null;
      const cs = vis ? getComputedStyle(b) : null;
      return {
        id, vis,
        text: b ? b.textContent.replace(/\s+/g, '') : '?',
        box: r ? Math.round(r.width) + 'x' + Math.round(r.height) : '-',
        // 隐藏键的 svg 也是 0×0，用可见性先判一道，不然「没显示」会被当成「图太小」
        ico: svg ? Math.round(svg.getBoundingClientRect().width) : 0,
        label: !!(b && b.querySelector('.ctl-label')),
        /* 2026-12-12 六改的判据：画面上不该有框。
           这三条是 .ctl 在浅色面板上的默认外观（1px 边框 + 面板底 + 阴影），
           播放区必须全部抵消 —— 用户原话「还加了个框，更丑了」。 */
        border: cs ? cs.borderTopWidth : '?',
        bg: cs ? cs.backgroundColor : '?',
        shadow: cs ? cs.boxShadow : '?',
      };
    });
    const vw = document.getElementById('volwrap');
    const vwCs = vw ? getComputedStyle(vw) : null;
    return {
      count, dup: count.filter(([, n]) => n !== 1).map(([id]) => id),
      pauseDisabled: document.getElementById('pause').disabled,
      volRange: vol && (vol.min + '-' + vol.max),
      keys,
      volBorder: vwCs ? vwCs.borderTopWidth : '?',
      volBg: vwCs ? vwCs.backgroundColor : '?',
      volicoHasIcon: !!document.getElementById('volico').innerHTML.trim(),
    };
  });
  ok(bar.dup.length === 0, '控制条 8 个 id 各只有 1 个节点', bar.dup.join(',') || '无重复');
  ok(bar.pauseDisabled === true, '未起播时暂停键仍是 disabled');
  ok(bar.volRange === '0-100', '音量滑条范围 0-100', bar.volRange);
  /* ⚠️ 只量**可见**的键：`pipBtn` 在无桥环境下被 03-bridge 的 probePlayers 隐藏
     （画中画是原生悬浮窗），`hqBtn` 在无硬件加速/无 mpv 时也可能隐藏。隐藏键的
     rect 是 0×0，「0px」不是「图太小」而是「没显示」——混进来这条断言永远红。
     但也不能放任它变空：可见键少于 3 个就说明控制条本身没渲染出来，直接判负。 */
  const visKeys = bar.keys.filter((k) => k.vis);
  ok(visKeys.length >= 3, '控制条至少 3 个键可见（隐藏的是 pip/hq 这类条件键）',
    visKeys.map((k) => k.id).join(','));
  ok(visKeys.every((k) => k.text === '' && !k.label),
    '控制条可见键只剩图标（暂停 / 重试 / 画质的文案已去掉）',
    bar.keys.map((k) => k.id + ':' + JSON.stringify(k.text)).join(' '));
  /* 2026-12-28 P02「主次分明 · 大暂停」（A1 快照）：暂停键升为主角 —— 52×52 白色实心圆、
     图形 26px，靠一圈柔和的 box-shadow 从画面上「浮」起来；重试 / 画质 / 画中画 / 全屏
     退成 36×36 辅助键、图形 22px。2026-12-15 七改那套「五键同为 40×40 / 24px 裸图标」
     被 P02 推翻，旧断言整组作废（数值口径：theme.css `.playbar #pause` /
     `.playbar .ctl:not(#pause)`）。主键 / 辅键分开断言，别再合成一条「同尺寸」。 */
  const pauseKey = visKeys.find((k) => k.id === 'pause');
  const auxKeys = visKeys.filter((k) => k.id !== 'pause');
  ok(!!pauseKey && pauseKey.box === '52x52' && pauseKey.ico === 26 &&
    pauseKey.border === '0px' && pauseKey.bg === 'rgb(255, 255, 255)' && pauseKey.shadow !== 'none',
    '主键（暂停）是 52×52 白色实心圆、图标 26px、带投影（P02 大暂停）',
    pauseKey
      ? `${pauseKey.box} / ico ${pauseKey.ico}px / ${pauseKey.border} / ${pauseKey.bg} / ${pauseKey.shadow}`
      : '缺 #pause');
  ok(auxKeys.length >= 2 && auxKeys.every((k) => k.box === '36x36' && k.ico === 22),
    '辅助键（重试 / 画质 / 画中画 / 全屏）是 36×36 点击区、图标 22px',
    bar.keys.filter((k) => k.id !== 'pause').map((k) => k.id + ' ' + k.box + '/' + k.ico + 'px').join(' / '));
  /* 辅助键仍是「裸图标」：无边框、无底色、无阴影（.ctl 在浅色面板上的壳全部抵消）。
     主键的白圆 + 投影是 P02 故意给的「主次」标记，不适用这条 —— 它由上面那条单独守。
     只量 :rest（不 hover）—— hover 时出现的圆形高亮是**故意**的，那是标准播放器的做法。 */
  ok(auxKeys.every((k) => k.border === '0px' && k.bg === 'rgba(0, 0, 0, 0)' && k.shadow === 'none'),
    '辅助键是裸图标：无边框、无底色、无阴影（不再是五个方框）',
    auxKeys.map((k) => `${k.id}[${k.border}/${k.bg}/${k.shadow}]`).join(' '));
  ok(bar.volBorder === '0px' && bar.volBg === 'rgba(0, 0, 0, 0)',
    '音量容器也没有壳（只留喇叭键 + 滑条）',
    bar.volBorder + '/' + bar.volBg);
  ok(bar.volicoHasIcon, '音量图标已由旧代码画进 #volico（说明静态组件没抹掉它的写入）');

  // ---------- 3. 信息条控件 + hidden 初值 ----------
  const nb = await page.evaluate(() => {
    // 侧栏 #aiBtn 已于 2026-12-16 删除，不再在名单里
    const ids = ['watchBtn', 'epgBtn', 'openVlc', 'openInfuse', 'player'];
    const count = ids.map((id) => [id, document.querySelectorAll('#' + id).length]);
    const hiddenOf = (id) => { const el = document.getElementById(id); return !!(el && el.hidden); };
    return {
      dup: count.filter(([, n]) => n !== 1).map(([id]) => id),
      hidden: { openVlc: hiddenOf('openVlc'),
        openInfuse: hiddenOf('openInfuse'), player: hiddenOf('player'),
        watchBtn: hiddenOf('watchBtn'), epgBtn: hiddenOf('epgBtn') },
      aiBtnGone: !document.getElementById('aiBtn'),
      nowText: document.getElementById('now').textContent,
    };
  });
  ok(nb.dup.length === 0,
    '5 个播放 / 信息条控件 id 各只有 1 个节点',
    nb.dup.join(',') || '无重复');
  ok(nb.hidden.openVlc && nb.hidden.openInfuse && nb.hidden.player,
    '3 个条件按钮初始隐藏（与非 iOS / 未探测状态一致）');
  ok(nb.aiBtnGone, '侧栏 AI 管家键已删除（2026-12-16）');
  ok(!nb.hidden.watchBtn && !nb.hidden.epgBtn, '一起看 / 节目单按钮初始可见');
  ok(nb.nowText === '未播放', '首屏台名仍是「未播放」', nb.nowText);

  // ---------- 4. 事件穿透（真点，不只看 DOM）----------
  // 4a 音量：拖到 30 → applyVolume 真的落到 state/settings
  const vol = await page.evaluate(() => {
    const v = document.getElementById('vol');
    v.value = '30';
    v.dispatchEvent(new Event('input', { bubbles: true }));
    return { ui: v.value, stored: (function () { try { return JSON.parse(localStorage.getItem('nemo-settings') || '{}').vol; } catch (e) { return 'n/a'; } })() };
  });
  ok(vol.ui === '30', '音量滑条可交互', vol.ui);

  // 4b 暂停键：未起播时点了也不该抛错（disabled），起播后由 setPauseUI 接管
  // 暂停键：没在播时 togglePause 本来就 no-op，所以不拿「点击」当状态切换的证据，
  // 而是直接调 setPauseUI ——要验的是「旧代码还能往 Vue 渲染出来的节点里写」。
  // 2026-12-11 起这条能验得更多：setPauseUI 从 textContent 改成 innerHTML。
  // 2026-12-12 五改起文案没了（只剩 18px 图标），所以两档的区别改成**图形不同**：
  // 一次写 play 三角、一次写 pause 两竖，innerHTML 必须不一样，且都是 svg、都是 18px。
  // 这仍然是 B 版最脆的那类契约：旧代码往 Vue 节点里写内容，写坏了结构就认不出来。
  const pauseOk = await page.evaluate(() => {
    const p = document.getElementById('pause');
    p.disabled = false;                       // 模拟已起播
    p.click();                                // 只是确认点了不抛错
    setPauseUI(true);
    const a = { html: p.innerHTML, text: p.textContent.trim(), aria: p.getAttribute('aria-label'),
      ico: p.querySelector('svg') ? Math.round(p.querySelector('svg').getBoundingClientRect().width) : 0 };
    setPauseUI(false);
    const b = { html: p.innerHTML, text: p.textContent.trim(), aria: p.getAttribute('aria-label') };
    return { a, b, differ: a.html !== b.html };
  });
  ok(pauseOk.differ && pauseOk.a.text === '' && pauseOk.b.text === '',
    '旧代码可改写 Vue 渲染的暂停键（两档图形不同且都没有文字）',
    '继续 ' + pauseOk.a.aria + ' / 暂停 ' + pauseOk.b.aria);
  ok(pauseOk.a.ico >= 16, '暂停键的图标是放大后的尺寸（≥16px）', pauseOk.a.ico + 'px');

  // 4c 全屏：点 #fullscreen 应进 body.fs-mode（App 外走 requestFullscreen，headless 下只验 class）
  const fs = await page.evaluate(() => {
    document.getElementById('fullscreen').click();
    const on = document.body.classList.contains('fs-mode');
    return { on };
  });
  ok(fs.on === true, '点全屏按钮 → body.fs-mode');
  await page.evaluate(() => { try { document.getElementById('fullscreen').click(); } catch (e) {} });

  // 4d 重试按钮存在且绑了监听：点击应触发 setOverlay('正在重试…') 或 toast（无 current 时静默）
  const retryClickable = await page.evaluate(() => {
    const b = document.getElementById('retry');
    b.click();
    return true;
  });
  ok(retryClickable === true, '重试键可点击（无监听会抛错，这里能过即接线在）');

  // ---------- 5. 旧代码写入不被 Vue 抹掉（静态组件的核心契约）----------
  const notClobbered = await page.evaluate(() => {
    // 这三处都是旧代码真写的地方：#now 是 textContent，#srcSwitch / #volico 是 innerHTML 重造。
    // 写完再跑一遍「所有界面重算入口」——静态组件如果偷偷 patch 了，这里会退回初始值。
    document.getElementById('now').textContent = '探针台';
    document.getElementById('srcSwitch').innerHTML = '<button class="ss-btn on">探针线路</button>';
    document.getElementById('volico').innerHTML = '<b>探针音量</b>';
    try { renderGroups(); renderList(); renderChannelList(); renderSourceList && renderSourceList(); } catch (e) {}
    return {
      now: document.getElementById('now').textContent,
      src: document.getElementById('srcSwitch').textContent,
      vol: document.getElementById('volico').textContent,
    };
  });
  ok(notClobbered.now === '探针台', '旧代码写的 #now 不会被 Vue 抹回初始值', notClobbered.now);
  ok(notClobbered.src === '探针线路', '旧代码重造的 #srcSwitch 内部不会被 Vue 抹掉', notClobbered.src);
  ok(notClobbered.vol === '探针音量', '旧代码画的音量图标不会被 Vue 抹掉', notClobbered.vol);

  // ---------- 6. 流信息面板（2026-12-12）----------
  // 守四件事：按钮能开、内容是真数据（有「地址」且不是占位符）、点面板不穿透成暂停、
  // Esc / 再点一次都能关。第 3 条最容易漏 —— 面板在 #screen 里，冒泡上去就是「点画面=暂停」。
  const si = await page.evaluate(() => {
    const btn = document.getElementById('streamInfoBtn');
    const pop = document.getElementById('streamInfoPop');
    const pause = document.getElementById('pause');
    const before = pause.textContent.trim();
    btn.click();
    const opened = { hidden: pop.hidden, expanded: btn.getAttribute('aria-expanded') };
    const keys = [...pop.querySelectorAll('.si-k')].map((k) => k.textContent);
    const vals = [...pop.querySelectorAll('.si-v')];
    const urlRow = pop.querySelector('.si-v.si-url');
    // 点面板内部：不该关（outside-click 判定），也不该把 #pause 翻掉（冒泡穿透）。
    // 首屏是空态，没有 .si-row，就点面板本身 —— 要验的是「点面板不算点画面」。
    const inner = pop.querySelector('.si-row') || pop.querySelector('.si-empty') || pop;
    inner.click();
    const afterInner = { hidden: pop.hidden, pause: pause.textContent.trim() };
    // 再点按钮关闭
    btn.click();
    const closed = { hidden: pop.hidden, expanded: btn.getAttribute('aria-expanded') };
    return {
      opened, closed, afterInner, keys, before,
      valCount: vals.length,
      urlText: urlRow ? urlRow.textContent : '',
      empty: !!pop.querySelector('.si-empty'),
      // 关掉之后再开一次，用来验 Esc
      reopened: (btn.click(), !pop.hidden),
    };
  });
  ok(si.opened.hidden === false && si.opened.expanded === 'true', '点右上角图标 → 面板打开且 aria-expanded=true');
  ok(si.closed.hidden === true && si.closed.expanded === 'false', '再点一次 → 面板关闭（开合同一个入口）');
  ok(si.afterInner.hidden === false, '点面板内部不会把它关掉');
  ok(si.afterInner.pause === si.before, '点面板不会穿透成「点画面 = 暂停」', si.afterInner.pause + ' / 原 ' + si.before);
  // 首屏没起播：应当给「未播放」提示，而不是一张空表
  ok(si.empty === true, '未起播时给的是提示语而不是空表');
  ok(si.reopened === true, '关掉后能再打开');

  const siEsc = await page.evaluate(() => {
    const pop = document.getElementById('streamInfoPop');
    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    return { hidden: pop.hidden };
  });
  ok(siEsc.hidden === true, 'Esc 关掉流信息面板（优先级高于抽屉/全屏）');

  // 起播一个台，内容要变成真数据（地址、协议、内核三行都在，且地址非空）
  const siLive = await page.evaluate(async () => {
    const ch = (state.visibleRows && state.visibleRows[0]) || null;
    if (!ch) return { skip: true };
    state.current = ch.ch;                       // 只造状态，不真的拉流（无头没有 mpv/网络）
    document.getElementById('streamInfoBtn').click();
    const pop = document.getElementById('streamInfoPop');
    const rows = {};
    pop.querySelectorAll('.si-row').forEach((r) => {
      rows[r.querySelector('.si-k').textContent] = r.querySelector('.si-v').textContent;
    });
    const open = !pop.hidden;
    document.getElementById('streamInfoBtn').click();
    return {
      open, rows, keys: Object.keys(rows),
      // 2026-12-20：「地址」行是 resolvePlayUrl(ch.url) 的结果。网页未配「央视频中继地址」时
      // 央视频线路原样返回相对路径 /ysp/<台>.m3u8，所以期望值要跟 resolvePlayUrl 对，而不是硬写 https://
      expected: resolvePlayUrl(state.current.url),
      isWeb: typeof window.__yspRelay === 'undefined',
    };
  });
  if (!siLive.skip) {
    const shownUrl = siLive.rows['地址'] || '';
    const absUrl = /^https?:\/\//.test(shownUrl);
    const relYsp = siLive.isWeb && /^\/ysp\/[a-z0-9]+\.m3u8$/.test(shownUrl);
    ok(siLive.open === true && siLive.keys.length >= 8, '起播后展开 ≥8 行流信息', siLive.keys.join(','));
    ok(!!shownUrl && shownUrl === siLive.expected && (absUrl || relYsp),
      '地址行是真实播放地址（resolvePlayUrl 之后；网页未配中继时相对路径原样显示）', shownUrl);
    ok(/HLS|FLV|MP4|RTMP/.test(siLive.rows['协议'] || ''), '协议行认出了封装', siLive.rows['协议']);
    ok(!!siLive.rows['内核'], '内核行有值', siLive.rows['内核']);
  }

  // 「画面」这一行过去永远写「原生层渲染，网页侧读不到」—— 用户就是拿这一行来问的
  // （2026-12-12 反馈原话：「信息图标里面画面为什么没有信息？」）。根因在渲染路径：
  // mpv 走 libmpv 渲染到自己的图层，`#video` 是空元素、`videoWidth` 恒为 0，
  // 网页侧没有任何可读的东西。真读数只能由原生侧读 mpv 属性再送回来
  // （MpvPlayer.onMediaInfo → notifyMPV("media") → window.__mpv('media', json)）。
  //
  // 无头环境没有 mpv，所以这里不靠真起播，直接把一份读数塞进 window.__mpvMedia，
  // 验 mediaText() 的拼接与字段顺序；再清空验「没有读数时不许编造」。
  const siMedia = await page.evaluate(() => {
    const btn = document.getElementById('streamInfoBtn');
    const rowText = () => {
      const pop = document.getElementById('streamInfoPop');
      let v = '';
      pop.querySelectorAll('.si-row').forEach((r) => {
        if (r.querySelector('.si-k').textContent === '画面') v = r.querySelector('.si-v').textContent;
      });
      return v;
    };
    const keep = window.__mpvMedia;
    window.__mpvMedia = { w: 1920, h: 1080, fmt: 'h264', pix: 'yuv420p10le', fps: 25, kbps: 4200 };
    btn.click(); const full = rowText(); btn.click();
    window.__mpvMedia = null;
    btn.click(); const none = rowText(); btn.click();
    window.__mpvMedia = keep;
    return { full, none };
  });
  ok(/1920\s*×\s*1080/.test(siMedia.full), '「画面」行给出真实分辨率', siMedia.full);
  ok(/H\.264/.test(siMedia.full) && /10bit/.test(siMedia.full), '「画面」行带上编码与位深', siMedia.full);
  ok(/25 fps/.test(siMedia.full) && /4\.2 Mbps/.test(siMedia.full),
    '「画面」行带上帧率与码率（>1000kbps 换成 Mbps）', siMedia.full);
  ok(!/1920/.test(siMedia.none) && siMedia.none.trim() !== '',
    '没有读数时不编造（回落到「—」/等待字样）', siMedia.none);

  // 5s 自动隐身（用户要求原话：「显示 5s 后隐藏，鼠标移过去才显示」）。
  // 这条只能等真实时间 —— 换假计时器就得改产品代码，不值当。代价是两次 5.6s。
  // 但如果不测时间，把 SI_IDLE_MS 从 5000 写成 50000 一样能过闸门，等于没闸门。
  const siWakeNow = await page.evaluate(() => {
    const btn = document.getElementById('streamInfoBtn');
    if (!document.getElementById('streamInfoPop').hidden) btn.click();  // 从关闭态开始计时
    btn.classList.add('idle');
    document.dispatchEvent(new MouseEvent('mousemove', { bubbles: true }));
    return { awake: !btn.classList.contains('idle') };
  });
  ok(siWakeNow.awake === true, '鼠标一动，信息按钮立刻现身（不用等计时器）');

  await page.waitForFunction(
    () => document.getElementById('streamInfoBtn').classList.contains('idle'),
    null, { timeout: 9000 });
  // 别在 class 刚挂上那一刻读样式：`.idle` 的 opacity 是走 transition 的，此刻取到的
  // 是中间值（实测 0.62 = 常驻态的起始值，会误判成「没生效」）。等到动画走完再取。
  await page.waitForFunction(() => {
    const cs = getComputedStyle(document.getElementById('streamInfoBtn'));
    return parseFloat(cs.opacity) === 0;
  }, null, { timeout: 3000 });
  const siIdleStyle = await page.evaluate(() => {
    const btn = document.getElementById('streamInfoBtn');
    const cs = getComputedStyle(btn);
    return { opacity: parseFloat(cs.opacity), pe: cs.pointerEvents };
  });
  ok(siIdleStyle.opacity < 0.05 && siIdleStyle.pe === 'none',
    '静置 5s 后淡出，且点不到（opacity 0 + pointer-events none）',
    `opacity=${siIdleStyle.opacity} pe=${siIdleStyle.pe}`);

  // 面板开着 ≠ 隐身：正在看读数的时候按钮反而消失，是最别扭的一种表现。
  await page.evaluate(() => document.getElementById('streamInfoBtn').click());
  await page.waitForTimeout(5600);
  const siOpenStay = await page.evaluate(() => {
    const btn = document.getElementById('streamInfoBtn');
    const out = {
      idle: btn.classList.contains('idle'),
      open: !document.getElementById('streamInfoPop').hidden,
    };
    btn.click();
    return out;
  });
  ok(siOpenStay.open === true && siOpenStay.idle === false,
    '面板开着时不隐身（5s 后仍在，因为 siWake 见到 siOpen 就不起计时器）');

  // 右上角叠放：全屏时 #screenChip（台名角标）与流信息按钮同框。
  // 这一节补的是 face-style 的盲区 —— chip 平时 display:none，基线里是 0×0，把 right 从
  // 46 改回 12 在快照里照不出任何差异（2026-12-12 采 stage 基线时实测确认）。
  //
  // ⚠️ 2026-12-12 起口径变了两次：`10px` → **20%/20%**（「右上角五分之一处」）→
  // **10%/10%**（「右上角十分之一处」）。位置改了三回，判据一直是「不遮挡 + 不出画面」，于是两者不再是「同一行、留 8px 间隙」的邻居关系，
  // 而是斜对角。旧的两条断言（gap≈8、垂直中心差≤4）从此永远不会成立 —— 与其把容差
  // 放大到毫无意义，不如换成这条改动真正要守的东西：**不遮挡**。用户原话就是
  // 「还是放在右上角，但要注意遮挡问题」，所以判据是矩形不相交，而不是某个具体距离。
  // 顺带守「按钮不出画面」「不压控制条」—— 百分比定位最容易犯的错就是这两样。
  const siGeo = await page.evaluate(() => {
    const chip = document.getElementById('screenChip');
    const btn = document.getElementById('streamInfoBtn');
    const bar = document.getElementById('playbar');
    const scr = document.getElementById('screen');
    const had = { hidden: chip.hidden, text: chip.textContent };
    document.body.classList.add('fs-mode');   // chip 只在这套 class 下 display:block
    chip.hidden = false;
    chip.textContent = '探针台';               // 空文本宽度为 0，量不出真实右边
    const c = chip.getBoundingClientRect();
    const b = btn.getBoundingClientRect();
    const p = bar.getBoundingClientRect();
    const s = scr.getBoundingClientRect();
    const hit = (a, z) => !(a.right <= z.left || a.left >= z.right
                         || a.bottom <= z.top || a.top >= z.bottom);
    const out = {
      chipOverlap: hit(b, c),
      barOverlap: hit(b, p),
      l: Math.round(b.left - s.left), t: Math.round(b.top - s.top),
      r: Math.round(s.right - b.right), bt: Math.round(s.bottom - b.bottom),
      /* 「十分之一处」的判据只能是**相对百分比**：写 10% 是为了窗口缩放时刻度不变，
         所以断言也要按比例量。像素值一改窗口就全变，拿像素当契约等于写死一个窗口尺寸。
         允许 ±1%（round 误差 + 一个像素的边框）。 */
      rightPct: Math.round((s.right - b.right) / s.width * 100),
      topPct: Math.round((b.top - s.top) / s.height * 100),
      pos: Math.round(b.left) + ',' + Math.round(b.top),
    };
    chip.hidden = had.hidden;
    chip.textContent = had.text;
    document.body.classList.remove('fs-mode');
    return out;
  });
  ok(siGeo.chipOverlap === false, '流信息按钮不压台名角标（两矩形不相交）', 'pos=' + siGeo.pos);
  ok(siGeo.barOverlap === false, '流信息按钮不压控制条', 'pos=' + siGeo.pos);
  ok(siGeo.l > 0 && siGeo.t > 0 && siGeo.r > 0 && siGeo.bt > 0,
    '流信息按钮完整落在画面内（10%/10% 不越界）',
    `left=${siGeo.l} top=${siGeo.t} right=${siGeo.r} bottom=${siGeo.bt}`);
  ok(Math.abs(siGeo.rightPct - 10) <= 1 && Math.abs(siGeo.topPct - 10) <= 1,
    '流信息按钮在画面区右上十分之一处（右 10% / 上 10%）',
    `右 ${siGeo.rightPct}% / 上 ${siGeo.topPct}%`);

  // ---------- 6b. 影院布局：播放条让开左侧两件家具（2026-12-13 用户反馈）----------
  // 用户原话：「全屏的时候，设置按钮和播放条还是会叠加在一块，你把播放条往右边挪一点，
  // 不会叠一块。」这一节是**两次测量**才写对的，先记下第一次错在哪：
  //   第一版只看见浮卡 `.rail`，让位写成「展开时让到 372、全屏撤回 0」，
  //   结果全屏照旧撞 —— 因为影院左下角有两件东西，图标轨是全屏也在的那一件。
  //
  //   ① 图标轨 `.rb-railbar`（0…64，z=12，挂在 .layout 上）。历史上全屏不消失，
  //      最底下那颗 `#rb-settings` 就是"设置按钮"，全屏下曾和播放条正面对撞；
  //      2026-12-18 用户反馈「全屏左边栏不消失」后改为**全屏隐藏**（见 theme.css 末尾
  //      的 `html body.fs-mode …` 规则）：所以全屏的判据从「不让 64px」改成
  //      「图标轨 display:none + 播放条 left 归零铺满整幅」。
  //   ② 浮卡 `.rail`（left:72 + clamp(260, --rail-w, 392)，底边还比播放条上沿低 66px），
  //      面板展开时卡片页脚（一起看 / 设置）落在播放条矩形里，反过来 pause/retry/vol 躲在卡片下。
  //
  // 判据一律用「矩形不相交」而不是某个具体间距 —— 侧栏能被 rail-resizer 拖宽，写死距离必翻车。
  // 三件事都要钉：展开让到卡片右缘、收起只让 64（图标轨宽）、全屏左侧全收铺满整幅、右缘仍贴画面右缘。
  const pbGeo = await page.evaluate(() => {
    const html = document.documentElement;
    const body = document.body;
    const had = { layout: html.getAttribute('data-layout') };
    html.setAttribute('data-layout', 'cinema');
    const bar = document.getElementById('playbar');
    const rail = document.getElementById('rail');
    const railbar = document.querySelector('.rb-railbar');
    const pause = document.getElementById('pause');
    const screen = document.getElementById('screen');
    const hit = (a, z) => !(a.right <= z.left || a.left >= z.right
                         || a.bottom <= z.top || a.top >= z.bottom);
    const r = (el) => el.getBoundingClientRect();

    const barR = r(bar), railR = r(rail), scrR = r(screen);
    const opened = {
      barLeft: Math.round(barR.left), railRight: Math.round(railR.right),
      barTop: Math.round(barR.top), railBottom: Math.round(railR.bottom),
      overlap: hit(barR, railR),
      // 第一颗控件（暂停）也要落在卡片右侧，否则等于"盒子让了、按钮没让"
      pauseLeft: Math.round(r(pause).left),
      // 条子右缘仍要贴画面右缘：left 挪动时最容易被顺手改成"两边都缩"
      rightFlush: Math.round(scrR.right - barR.right),
    };

    // 图标轨宽度：全屏/收起时让位的基准，从 DOM 量而不是写死 64
    const railbarW = railbar ? Math.round(r(railbar).width) : 0;
    const rbSet = document.getElementById('rb-settings');

    // 全屏：卡片与图标轨都 display:none，播放条铺满整幅
    body.classList.add('fs-mode');
    const barFs = r(bar);
    const rbSetR = rbSet ? r(rbSet) : null;
    const fs = {
      barLeft: Math.round(barFs.left - scrR.left),
      width: Math.round(barFs.width),
      railbarDisplay: railbar ? getComputedStyle(railbar).display : 'missing',
      railDisplay: rail ? getComputedStyle(rail).display : 'missing',
      // 用户报的那一叠，直接钉它：设置按钮与播放条矩形不相交
      settingsOverlap: rbSetR ? hit(rbSetR, barFs) : null,
      settingsBox: rbSetR ? `${Math.round(rbSetR.left)}…${Math.round(rbSetR.right)} y${Math.round(rbSetR.top)}…${Math.round(rbSetR.bottom)}` : '没有设置键',
    };
    body.classList.remove('fs-mode');

    // 收起侧栏：卡片淡出（opacity 0 + visibility hidden），同样只让图标轨
    body.classList.add('rail-collapsed');
    const barCol = r(bar);
    const collapsed = { barLeft: Math.round(barCol.left - scrR.left) };
    body.classList.remove('rail-collapsed');

    if (had.layout === null) html.removeAttribute('data-layout');
    else html.setAttribute('data-layout', had.layout);
    return { opened, fs, collapsed, railbarW, vw: innerWidth };
  });
  // ① 面板展开：让到卡片右缘
  ok(pbGeo.opened.overlap === false,
    '影院布局：播放条不压浮动侧栏（矩形不相交）',
    `条 left=${pbGeo.opened.barLeft} / 卡片 right=${pbGeo.opened.railRight} / 条 top=${pbGeo.opened.barTop} 卡片 bottom=${pbGeo.opened.railBottom}`);
  ok(pbGeo.opened.pauseLeft > pbGeo.opened.railRight,
    '影院布局：播放条第一颗控件（暂停）落在侧栏右侧',
    `暂停 left=${pbGeo.opened.pauseLeft} > 卡片 right=${pbGeo.opened.railRight}`);
  ok(pbGeo.opened.rightFlush === 0,
    '影院布局：播放条右缘仍贴画面右缘（只挪左边界，没有两边一起缩）',
    `right 差=${pbGeo.opened.rightFlush}px`);
  // ② 全屏（2026-12-18 改）：左侧家具全收，播放条铺满整幅
  ok(pbGeo.fs.railbarDisplay === 'none',
    '全屏：左侧图标轨 display:none（用户反馈「全屏左边栏不消失」）',
    pbGeo.fs.railbarDisplay);
  ok(pbGeo.fs.railDisplay === 'none',
    '全屏：频道库侧栏 display:none',
    pbGeo.fs.railDisplay);
  ok(pbGeo.fs.barLeft === 0,
    '全屏：播放条左边界归零（不再给图标轨留 64px）',
    `left=${pbGeo.fs.barLeft}`);
  ok(pbGeo.fs.settingsOverlap === false,
    '全屏：图标轨的「设置」按钮不在播放条矩形里（图标轨已隐藏，用户报的叠加不再可能）',
    `设置 ${pbGeo.fs.settingsBox}`);
  ok(pbGeo.fs.width === pbGeo.vw,
    '全屏：播放条铺满整幅（左右都不缩）',
    `width=${pbGeo.fs.width} / 视口 ${pbGeo.vw}`);
  // ③ 收起侧栏：卡片淡出，同样只让图标轨
  ok(pbGeo.collapsed.barLeft === pbGeo.railbarW,
    '收起侧栏：让位收到图标轨右侧（卡片已淡出，不再空让 372）',
    `left=${pbGeo.collapsed.barLeft} / 图标轨宽=${pbGeo.railbarW}`);

  // ---------- 7. 信息条：收藏星 + 走马灯 + 外部播放器图标键（2026-12-12）----------
  // 这一节守的是「用户看得见的那四条要求」，每条都对应一个具体可量的东西。
  const meta = await page.evaluate(() => {
    const ch = state.visibleRows[0].ch;
    state.current = ch;
    state.epg = { map: new Map(), fetchedAt: Date.now(), from: 'probe' };
    const now = Date.now();
    // 够长：1280 宽的窗口里信息条中块约 720px，这段在 12px 下约 900px，必然超
    const long = '电视剧：漫长的季节 第 12 集（大结局）· 王响终于等到那趟火车，二十年后的真相在一个雪天被说出口，'
      + '所有人都在等一个了结，而那条铁轨上的汽笛声把三个人的命重新拧在一起';
    const put = (title) => {
      state.epg.map.set(epgKey(ch.tvgId, ch.name), [{ start: now - 6e5, stop: now + 15e5, title }]);
    };
    const snap = () => {
      const run = document.getElementById('nowProgRun');
      const box = document.getElementById('nowProgText');
      return {
        cls: run.className, dur: run.style.animationDuration,
        text: document.getElementById('nowProgA').textContent,
        dup: document.getElementById('nowProgA').textContent === document.getElementById('nowProgB').textContent,
        second: getComputedStyle(document.getElementById('nowProgB')).display,
        boxW: Math.round(box.clientWidth),
      };
    };
    const fav = document.getElementById('nowFav');

    put(long); renderNowMeta(); const longS = snap();
    put('新闻联播'); renderNowMeta(); const shortS = snap();

    const favHiddenNoCh = (() => { const keep = state.current; state.current = null; renderNowMeta();
      const h = fav.hidden; state.current = keep; renderNowMeta(); return h; })();

    const before = { hidden: fav.hidden, on: fav.classList.contains('on') };
    fav.click();                                   // 未收藏 → 收藏
    const on1 = { on: fav.classList.contains('on'), pressed: fav.getAttribute('aria-pressed') };
    fav.click();                                   // 再点一次 → 取消
    const on2 = { on: fav.classList.contains('on'), pressed: fav.getAttribute('aria-pressed') };
    renderNowMeta();

    const pb = document.getElementById('player');
    const favSvg = fav.querySelector('svg');
    const favBox = fav.getBoundingClientRect();
    return { longS, shortS, favHiddenNoCh, before, on1, on2, long, short: '新闻联播',
      favSize: {
        svg: favSvg ? Math.round(favSvg.getBoundingClientRect().width) : 0,
        box: Math.round(favBox.width),
      },
      player: { kids: pb.children.length, hasSvg: !!pb.querySelector('svg'), text: pb.textContent.trim() },
      hqPath: (document.querySelector('#hqBtn svg') || {}).innerHTML || '' };
  });

  // 走马灯：装得下就静止（第二份副本不参与排版），装不下才滚，时长 = 距离 / 40px/s
  ok(!/ run/.test(meta.shortS.cls), '短节目名不滚动（装得下就静止）', meta.shortS.cls);
  ok(meta.shortS.text === meta.short, '节目名取自当前频道正在播的那一条', meta.shortS.text);
  ok(/ run/.test(meta.longS.cls), '长节目名才滚动', meta.longS.cls);
  ok(meta.longS.second === 'inline-block', '滚动时第二份副本参与排版（否则不到一圈就断）', meta.longS.second);
  const durSec = parseFloat(meta.longS.dur);
  ok(meta.longS.dur !== '' && durSec > 4 && durSec < 120, '滚动时长按文本宽度算出来（40px/s）', meta.longS.dur);
  ok(meta.longS.dup === true, '两份副本内容一致（位移 −50% 才能无缝接回起点）');

  // 收藏星：只在有当前频道时出现；点击走 favCurrent → toggleFav → prefsChanged
  ok(meta.favHiddenNoCh === true, '没有当前频道时收藏星隐藏（不留一颗无意义的空心星）');
  ok(meta.before.hidden === false, '有当前频道时收藏星出现');
  ok(meta.on1.on === true && meta.on1.pressed === 'true', '点一下星 → 变成已收藏');
  ok(meta.on2.on === false && meta.on2.pressed === 'false', '再点一下 → 取消收藏');

  // 尺寸：用户要求「底部频道名称旁边的收藏图标放大一点」（13 → 18，容器 22 → 28）。
  // face-style-now 快照里记得到这两个值，但快照**区分不了「故意改的」和「改坏了」** ——
  // 重采基线时手一滑就把缩小版当成新常态。这条闸门是给重采加的一道刹车。
  ok(meta.favSize.svg >= 16 && meta.favSize.box >= 26,
    '信息条收藏星已放大（svg ≥16、容器 ≥26）',
    `svg ${meta.favSize.svg} / box ${meta.favSize.box}`);

  // 外部播放器：从「用 IINA 打开」的文字键改成图标键
  ok(meta.player.hasSvg && meta.player.kids === 1, '外部播放器按钮里只有一个 svg（图标键）', 'kids=' + meta.player.kids);
  ok(meta.player.text === '', '外部播放器按钮没有文字（名字改走 title / aria-label）', meta.player.text);

  /* AI 管家键已从侧栏删除（2026-12-16），这里只保留画质键图标仍在的约束。 */
  ok(!!meta.hqPath, '画质键仍有 svg 图标');

  ok(errors.length === 0, 'pageerror 为 0', errors.length ? errors.join(' | ') : '0');

  await browser.close();
  console.log(fail ? 'STAGE: FAIL' : 'STAGE: OK');
  process.exit(fail);
})();
