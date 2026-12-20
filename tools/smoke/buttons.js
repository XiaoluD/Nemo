// 按钮可点性冒烟：顶栏穿透回归（DragStripView 曾吃掉整条顶栏点击，2026-12-02）。
// 用法: node tools/smoke/buttons.js [baseURL]
// 断言: notifyBtn（侧栏铃铛）点击 → notifyScrim 打开，预约与录制两份清单同屏可见（JS 层）。原生 hitTest 穿透仍需 App 内人工点一下确认。
const { chromium, executablePath } = require('./pw-launch.js');
const BASE = process.argv[2] || 'http://127.0.0.1:39107';
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

(async () => {
  const browser = await chromium.launch({
    executablePath,
    headless: true, args: ['--no-first-run'],
  });
  /* 2026-12-08：一起看的端点已从源码移出（见 web/js/00-config.js）。
   * 未配置时点「一起看」只会提示、不开面板，所以这里先注入一个假端点，
   * 让本用例继续覆盖「已配置 → 面板打开」那条正常路径。
   * 假地址不会真发请求：本用例只点开抽屉，不点创建/加入。 */
  const ctx = await browser.newContext();
  await ctx.addInitScript(() => {
    try {
      localStorage.setItem('nemo-endpoints', JSON.stringify({ watchApi: 'http://127.0.0.1:1/__smoke' }));
    } catch (_) { /* 隐私模式拒写：退化成未配置场景，下面的断言会如实失败 */ }
  });
  const page = await ctx.newPage();
  await page.goto(BASE, { waitUntil: 'domcontentloaded' });
  await sleep(2000);

  /* 播放器重设计（方案 A）结构断言：6 个播放控件必须搬进 #screen 内的 .playbar，
     nowbar 不得再持有它们——重复 id 会让 $() 抓错元素、绑定挂到看不见的副本上。 */
  const playbarOk = await page.evaluate(() => {
    const ids = ['pause', 'volwrap', 'retry', 'fullscreen', 'pipBtn', 'hqBtn'];
    const inBar = ids.every((id) => { const el = document.getElementById(id); return el && el.closest('#playbar'); });
    const dupes = ids.filter((id) => document.querySelectorAll('#' + id).length !== 1);
    const inNowbar = ids.some((id) => { const el = document.getElementById(id); return el && el.closest('.nowbar'); });
    const chip = document.getElementById('screenChip');
    return inBar && dupes.length === 0 && !inNowbar && !!chip;
  });
  console.log(`${playbarOk ? 'OK  ' : 'FAIL'} playbar 承接 6 控件（无重复 id、nowbar 已让位、screenChip 就位）`);

  /* 2026-12-12 十改：顶栏两颗（预约 / 录制）换成侧栏一颗铃铛，打开的是 #notifyScrim。
     2026-12-13 十五改：里面不再有「分段」（两份清单一屏内同时可见），所以判据从
     「book 段可见、rec 段隐藏」改成「浮层打开 + 两份清单都在可见的那一层里」。
     ⚠️ 别再退回按 pane 断言的写法：`[data-npane]` 已经一个都不剩，那种断言永远假绿。 */
  await page.evaluate(() => document.getElementById('notifyBtn').click());
  await sleep(400);
  const bookOk = await page.evaluate(() => {
    const sc = document.getElementById('notifyScrim');
    const secs = [...sc.querySelectorAll('[data-nsec]')];
    const vis = (el) => { const r = el.getBoundingClientRect(); return r.width > 0 && r.height > 0; };
    return sc.hidden === false && getComputedStyle(sc).display !== 'none'
      && secs.length === 2 && secs.every(vis)
      && (vis(document.getElementById('bookList')) || vis(document.getElementById('bookEmpty')))
      && (vis(document.getElementById('recList')) || vis(document.getElementById('recEmpty')));
  });
  console.log(`${bookOk ? 'OK  ' : 'FAIL'} notifyBtn → notifyScrim 打开，预约与录制两份清单同屏可见`);
  await page.evaluate(() => { document.getElementById('notifyScrim').hidden = true; });

  // watchBtn 打开抽屉（浏览器端 watchBtn 可见，JS 绑定无条件注册）
  await page.evaluate(() => document.getElementById('watchBtn').click());
  await sleep(300);
  const watchOk = await page.evaluate(() => document.getElementById('watchScrim').hidden === false);
  console.log(`${watchOk ? 'OK  ' : 'FAIL'} watchBtn → watchScrim 打开（已配端点）`);

  /* 反过来验一次：未配端点时不许打开一个「按了必然失败」的空面板。
     这条是 2026-12-08 新增的行为，没有它就无法区分「忘了配」和「打开坏了」。 */
  const bareCtx = await browser.newContext();   // 不注入 ENDPOINTS
  const bare = await bareCtx.newPage();
  await bare.goto(BASE, { waitUntil: 'domcontentloaded' });
  await sleep(1800);
  await bare.evaluate(() => document.getElementById('watchBtn').click());
  await sleep(300);
  const bareClosed = await bare.evaluate(() => document.getElementById('watchScrim').hidden === true);
  console.log(`${bareClosed ? 'OK  ' : 'FAIL'} 未配端点 → 不开面板（提示而非空抽屉）`);

  /* 2026-12-10 补：光「不开面板」还不够 —— 用户按 ⇧⌘W / 点一起看，看到的是
     「什么都没发生」，会被记成「快捷键失灵」。这里要求**设置面板被打开、
     光标停在「一起看服务地址」输入框**，也就是「按键必有可见反应」这条不变量。 */
  const guidedOk = await bare.evaluate(() => {
    const sc = document.getElementById('settingsScrim');
    const act = document.activeElement;
    return sc && sc.hidden === false && act && act.id === 'epWatchApi';
  });
  console.log(`${guidedOk ? 'OK  ' : 'FAIL'} 未配端点 → 打开设置并聚焦服务地址输入框`);

  /* 2026-12-08 补：从「设置面板界面」配一遍，走完整条链路。
     上一版只做了 localStorage / 源码注入，界面上根本没地方填 —— 用户点了
     一起看只看到一句「未配置」，等于功能不可用。这条断言防止
     「底层能力有了、但用户够不到」再发生：填 → 保存 → 立即生效 → 能用。 */
  await bare.evaluate(() => {
    document.getElementById('epWatchApi').value = 'http://127.0.0.1:1/__smoke';
    document.getElementById('epSave').click();
  });
  await sleep(250);
  await bare.evaluate(() => document.getElementById('watchBtn').click());
  await sleep(300);
  const uiCfgOk = await bare.evaluate(() => document.getElementById('watchScrim').hidden === false
    && ENDPOINTS.get('watchApi') === 'http://127.0.0.1:1/__smoke');
  console.log(`${uiCfgOk ? 'OK  ' : 'FAIL'} 设置面板填地址 → 保存即生效 → 一起看可打开`);

  /* 2026-12-20 补：高级设置里新增两个端点（一起看网页地址 / 央视频中继地址），
     验多键表单：三个输入共用一个保存按钮，只写有改动的键；清空再保存即删键；
     一起看网页地址没配时（http 页面）邀请只发房间码，不拼一个打不开的链接。 */
  const multiSet = await bare.evaluate(() => {
    document.getElementById('epWatchWeb').value = 'https://watch.example.com/';
    document.getElementById('epYspRelay').value = 'https://relay.example.com/akira/relay';
    document.getElementById('epSave').click();
    return {
      web: ENDPOINTS.get('watchWeb'),
      relay: ENDPOINTS.get('yspRelay'),
      invite: window.watchInviteUrl('ABCDEF', 'K'),
    };
  });
  const multiOk = multiSet.web === 'https://watch.example.com'
    && multiSet.relay === 'https://relay.example.com/akira/relay'
    && multiSet.invite === 'https://watch.example.com/?watch=ABCDEF&key=K';
  console.log(`${multiOk ? 'OK  ' : 'FAIL'} 多键表单：网页地址 / 中继地址保存即生效，邀请链接按配置拼接`);

  const badInput = await bare.evaluate(() => {
    document.getElementById('epYspRelay').value = 'relay.example.com';
    document.getElementById('epSave').click();
    const m = document.getElementById('epMsg');
    const r = { cfg: ENDPOINTS.get('yspRelay'), msg: m.textContent, cls: m.className };
    document.getElementById('epYspRelay').value = '';
    return r;
  });
  const badOk = badInput.cfg === 'https://relay.example.com/akira/relay'
    && /央视频中继地址/.test(badInput.msg) && !/hint/.test(badInput.cls);
  console.log(`${badOk ? 'OK  ' : 'FAIL'} 少 http(s):// 的地址被拦下（提示到具体哪一项，不半保存）`);

  const multiClear = await bare.evaluate(() => {
    document.getElementById('epWatchWeb').value = '';
    document.getElementById('epYspRelay').value = '';
    document.getElementById('epSave').click();
    return {
      web: ENDPOINTS.get('watchWeb'),
      relay: ENDPOINTS.get('yspRelay'),
      invite: window.watchInviteUrl('ABCDEF', ''),
      stored: localStorage.getItem('nemo-endpoints') || '',
    };
  });
  const multiClearOk = multiClear.web === '' && multiClear.relay === ''
    && multiClear.invite === '' && !/watchWeb|yspRelay/.test(multiClear.stored);
  console.log(`${multiClearOk ? 'OK  ' : 'FAIL'} 清空再保存 → 两个键都从存储删掉，未配网页地址时邀请只发房间码`);

  /* 清除要回到「不可用」：只改存储、界面照开＝清除是假的 */
  await bare.evaluate(() => {
    document.getElementById('watchScrim').hidden = true;
    document.getElementById('epClear').click();
  });
  await sleep(250);
  await bare.evaluate(() => document.getElementById('watchBtn').click());
  await sleep(300);
  const clearedOk = await bare.evaluate(() => document.getElementById('watchScrim').hidden === true
    && ENDPOINTS.get('watchApi') === '');
  console.log(`${clearedOk ? 'OK  ' : 'FAIL'} 清除地址 → 一起看重新不可用`);

  await browser.close();
  // 2026-12-20：guidedOk 以前只打印、没算进总判据（漏判了一项）；补上
  if (playbarOk && bookOk && watchOk && bareClosed && guidedOk && uiCfgOk && multiOk && badOk && multiClearOk && clearedOk) console.log('SMOKE OK');
  else { console.log('SMOKE FAIL'); process.exit(1); }
})().catch((e) => { console.error('FAIL:', e.message); process.exit(1); });
