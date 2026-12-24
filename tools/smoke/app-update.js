// 应用自更新的进度显示（2026-12-13 十八改）。
//
// 这条闸门守的是一个**纯前端**行为：原生推 window.__upd(stage, done, total) 之后，
// 进度条 / 可见按钮 / 版本详情行三处是否真的跟着变、失败时是否真的回到原样。
// 原生那一半（真的在下载、真的在解压）只能真机验，见 docs/validation-map.md §2.6t。
//
// 为什么值得一条独立闸门：改动前这三处**全都不存在** —— 状态写在 #checkupd 上，
// 而那个按钮在 <div hidden> 里。这类"写了但没人看得见"的缺陷，`health.js`（只查元素在不在）
// 与 `face-style`（基线在空闲态采样）都抓不到。
//
// 用法: node tools/smoke/app-update.js [baseURL]   （默认 http://127.0.0.1:39107）
const { chromium, executablePath } = require('./pw-launch.js');

const BASE = process.argv[2] || 'http://127.0.0.1:39107';
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

(async () => {
  const browser = await chromium.launch({
    executablePath,
    headless: true, args: ['--no-first-run'],
  });
  const page = await (await browser.newContext()).newPage();
  const errors = [];
  page.on('pageerror', (e) => errors.push(e.message.slice(0, 200)));
  await page.goto(BASE, { waitUntil: 'domcontentloaded' });
  await sleep(2500);

  const fail = [];
  const check = (name, ok, got) => {
    console.log(`${ok ? 'OK  ' : 'FAIL'} ${name}: ${JSON.stringify(got)}`);
    if (!ok) fail.push(name);
  };

  // 一次读完：让所有断言落在同一帧状态上，避免"取一半状态又变了"
  const snap = () => page.evaluate(() => {
    const $ = (id) => document.getElementById(id);
    const strip = $('updStrip');
    const fill = strip && strip.querySelector('i');
    const cs = strip && getComputedStyle(strip);
    const shown = $('setCheckUpdate');
    const aboutBtn = $('aboutCheckUpdate');   // 2026-12-24：关于页那颗「检查更新」
    const carrier = $('checkupd');
    const detail = $('aboutVersionDetail');
    const toastEl = document.querySelector('.toast');
    return {
      stripHidden: strip ? strip.hidden : null,
      stripTop: cs ? cs.top : null,
      stripH: cs ? cs.height : null,
      inTopbar: !!(strip && document.querySelector('.topbar')
        && document.querySelector('.topbar').contains(strip)),
      fillPct: fill ? Math.round(parseFloat(fill.style.width || '0')) : null,
      shownText: shown ? shown.textContent : null,
      shownDisabled: shown ? shown.disabled : null,
      aboutText: aboutBtn ? aboutBtn.textContent : null,
      aboutDisabled: aboutBtn ? aboutBtn.disabled : null,
      carrierText: carrier ? carrier.textContent : null,
      detail: detail ? detail.textContent : null,
      dlgHidden: (() => { const d = $('updDlg'); return d ? d.hidden : null; })(),
      dlgStage: (() => { const d = $('updDlg'); return d ? d.getAttribute('data-stage') : null; })(),
      dlgPct: (() => { const e = $('updDlgPct'); return e ? e.textContent : null; })(),
      dlgMeta: (() => { const e = $('updDlgMeta'); return e ? e.textContent : null; })(),
      stepCur: (() => { const e = document.querySelector('#updDlg .upd-step.cur'); return e ? e.getAttribute('data-upd-step') : null; })(),
      bgShown: (() => { const e = $('updDlgBg'); return e ? !e.hidden : null; })(),
      retryShown: (() => { const e = $('updDlgRetry'); return e ? !e.hidden : null; })(),
      closeShown: (() => { const e = $('updDlgClose'); return e ? !e.hidden : null; })(),
      toast: toastEl && toastEl.classList.contains('on') ? toastEl.textContent : null,
    };
  });

  // 0) 入口存在（原生一推就得有人接）
  const api = await page.evaluate(() => ({
    upd: typeof window.__upd, err: typeof window.__updErr,
  }));
  check('__upd / __updErr 已定义', api.upd === 'function' && api.err === 'function', api);

  // 1) 下载中：44 / 104 MB = 42%
  await page.evaluate(() => window.__upd('download', 44 * 1048576, 104 * 1048576));
  let s = await snap();
  // 二十改：进度由对话框承担，顶栏那条 2px 只在「收起后」出现 —— 两者不同时出现
  check('下载中对话框弹出来', s.dlgHidden === false && s.dlgStage === 'download',
    [s.dlgHidden, s.dlgStage]);
  check('对话框在时不显示顶栏条（不留两个进度）', s.stripHidden === true, s.stripHidden);
  check('对话框：42% + 当前步是「下载」(2)', s.dlgPct === '42%' && s.stepCur === '2',
    [s.dlgPct, s.stepCur]);
  check('对话框明细带总量与已下', (s.dlgMeta || '').indexOf('44.0 MB / 104.0 MB') >= 0, s.dlgMeta);
  check('可见按钮显示「下载中 42%」', s.shownText === '下载中 42%', s.shownText);
  // 2026-12-24：设置 → 关于 也有一颗（#aboutCheckUpdate），文案/禁用态必须与「数据与更新」同步
  check('关于页按钮同步显示「下载中 42%」并禁用',
    s.aboutText === '下载中 42%' && s.aboutDisabled === true, [s.aboutText, s.aboutDisabled]);
  check('隐藏载体同文案（菜单/命令读它）', s.carrierText === '下载中 42%', s.carrierText);
  check('下载期间按钮禁用', s.shownDisabled === true, s.shownDisabled);
  check('版本详情显示总量与已下', /44\.0 MB \/ 104\.0 MB/.test(s.detail), s.detail);

  // 1b) 点「在后台继续」：对话框收起，顶栏条接手（几何契约在这一步验）
  await page.click('#updDlgBg');
  await sleep(150);
  s = await snap();
  check('收起后对话框隐藏', s.dlgHidden === true, s.dlgHidden);
  check('收起后顶栏条出现', s.stripHidden === false, s.stripHidden);
  check('顶栏条贴顶栏下沿（52px / 2px）', s.stripTop === '52px' && s.stripH === '2px',
    [s.stripTop, s.stripH]);
  // 契约：不在 .topbar 里（topbar.js 断言顶栏只有一个子节点；原生 DragStripView 也按这个算命中区）
  check('顶栏条不在顶栏内', s.inTopbar === false, s.inTopbar);
  check('收起时条宽接着走（42%）', s.fillPct === 42, s.fillPct);

  // 2) 第二次推同一阶段：多出速度（首样本只记不显示，所以第一条里没有 MB/s）
  await page.evaluate(() => new Promise((r) => setTimeout(() => {
    window.__upd('download', 56 * 1048576, 104 * 1048576); r();
  }, 450)));
  s = await snap();
  check('速度出现且条宽更新到 53%', s.fillPct === 53 && /MB\/s/.test(s.detail),
    [s.fillPct, s.detail]);

  // 3) 服务端没给 Content-Length：total<0 → 不猜百分比，条留空
  await page.evaluate(() => window.__upd('download', 3 * 1048576, -1));
  s = await snap();
  check('总量未知时按钮说「下载中…」', s.shownText === '下载中…', s.shownText);
  check('总量未知时条不填（不假装有进度）', s.fillPct === 0 && s.detail === '3.0 MB',
    [s.fillPct, s.detail]);

  // 4) 解压阶段：没有逐块进度，条按"下载已完成"填满
  await page.evaluate(() => window.__upd('unzip', 0, -1));
  s = await snap();
  check('解压阶段：条 100% + 「正在解压…」', s.fillPct === 100 && s.shownText === '正在解压…',
    [s.fillPct, s.shownText]);

  // 5) 失败：三处全部回到进来之前的样子，并给出原因
  await page.evaluate(() => window.__updErr('网络中断'));
  await sleep(120);
  s = await snap();
  check('失败后进度条收起', s.stripHidden === true, s.stripHidden);
  check('失败后按钮回到原文案且可点', s.shownText === '检查更新' && s.shownDisabled === false,
    [s.shownText, s.shownDisabled]);
  check('失败后关于页按钮同样还原', s.aboutText === '检查更新' && s.aboutDisabled === false,
    [s.aboutText, s.aboutDisabled]);
  check('失败后版本详情行还原', s.detail === '—', s.detail);
  check('失败原因进 toast', /更新失败：网络中断/.test(s.toast || ''), s.toast);
  check('失败会重新弹出来（收起过也要弹）', s.dlgHidden === false && s.dlgStage === 'error',
    [s.dlgHidden, s.dlgStage]);
  check('失败态给「关闭 + 重试」、撤掉「后台继续」',
    s.retryShown === true && s.closeShown === true && s.bgShown === false,
    [s.retryShown, s.closeShown, s.bgShown]);

  check('pageerror 为 0', errors.length === 0, errors.slice(0, 3));

  await browser.close();
  if (fail.length) {
    console.log(`\nAPP-UPDATE: FAIL（${fail.length} 条）`);
    process.exit(1);
  }
  console.log('\nAPP-UPDATE: OK');
})().catch((e) => { console.error('APP-UPDATE: 脚本自身出错', e); process.exit(2); });
