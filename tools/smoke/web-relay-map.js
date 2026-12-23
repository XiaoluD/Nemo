// 网页端中继线路映射冒烟：无头 Chrome（无 __yspRelay，模拟网页版）加载页面，断言：
//   ① 未配置「央视频中继地址」(ENDPOINTS.yspRelay) 时，resolvePlayUrl 不改写任何地址
//      —— 源码里不内置任何第三方/个人中继（2026-12-20 起）；
//   ② 在 localStorage['nemo-endpoints'] 配置 yspRelay 前缀后，/ysp/<台>.m3u8（相对 /
//      127.0.0.1 两种形态）改写到 <前缀>/ysp-<台>.m3u8；
//   ③ 普通线路、会员台（ysp-vip-*）任何情况下都原样不动。
// 用法: node tools/smoke/web-relay-map.js [baseURL]   （默认 http://127.0.0.1:39109）
const { chromium, executablePath } = require('./pw-launch.js');

const BASE = process.argv[2] || 'http://127.0.0.1:39109';
// 示例占位前缀：只验证「配置 → 拼接」行为，不指向真实服务
const RELAY_CFG = 'https://relay.example.com/akira/relay';
const RELAY_OUT = RELAY_CFG + '/ysp-cctv1.m3u8';
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

// 注：page.evaluate 只收一个参数，所以把两个期望值打成对象传进去
const PROBE = ({ relayOut, relayCfg }) => {
  const out = {};
  out.isWeb = typeof window.__yspRelay === 'undefined';   // 无头页面确实没有 App 注入
  const p = window.resolvePlayUrl('/ysp/cctv1.m3u8');
  const lp = window.resolvePlayUrl('http://127.0.0.1:39107/ysp/cctv1.m3u8');
  if (relayCfg) {
    out.rel = p === relayOut;
    out.localhost = lp === relayOut;
    // ENDPOINTS 是顶层 const（词法作用域），不是 window 属性，直接按裸标识符读
    out.cfgEcho = typeof ENDPOINTS !== 'undefined' && ENDPOINTS.get('yspRelay') === relayCfg;
  } else {
    out.rel = p === '/ysp/cctv1.m3u8';
    out.localhost = lp === 'http://127.0.0.1:39107/ysp/cctv1.m3u8';
  }
  out.suffixUntouched = window.resolvePlayUrl('https://old.example/ysp-cctv1.m3u8')
    === 'https://old.example/ysp-cctv1.m3u8';
  out.vipUntouched = window.resolvePlayUrl('/ysp/ysp-vip-jd.m3u8') === '/ysp/ysp-vip-jd.m3u8';
  out.normalUntouched = window.resolvePlayUrl('http://example.com/a.m3u8') === 'http://example.com/a.m3u8';
  return out;
};

(async () => {
  const browser = await chromium.launch({
    executablePath,
    headless: true, args: ['--no-first-run'],
  });
  const page = await (await browser.newContext()).newPage();
  await page.goto(BASE, { waitUntil: 'domcontentloaded' });
  await sleep(2500);
  await page.evaluate(() => { localStorage.setItem('nemo-auth-ok', 'ok'); localStorage.removeItem('nemo-endpoints'); });
  await page.reload({ waitUntil: 'domcontentloaded' });
  await sleep(2500);

  const fail = [];
  const run = (title, checks) => {
    for (const [k, v] of Object.entries(checks)) {
      console.log(`${v === true ? 'OK  ' : 'FAIL'} [${title}] ${k}`);
      if (v !== true) fail.push(title + '.' + k);
    }
  };

  // ① 未配置：不改写
  run('未配置', await page.evaluate(PROBE, { relayOut: RELAY_OUT, relayCfg: '' }));

  // ② 配置 yspRelay：ENDPOINTS 在脚本加载时读 localStorage，所以写入后要 reload
  await page.evaluate((cfg) => {
    localStorage.setItem('nemo-endpoints', JSON.stringify({ yspRelay: cfg }));
  }, RELAY_CFG);
  await page.reload({ waitUntil: 'domcontentloaded' });
  await sleep(2500);
  run('已配置', await page.evaluate(PROBE, { relayOut: RELAY_OUT, relayCfg: RELAY_CFG }));

  await browser.close();
  if (fail.length) { console.log('SMOKE FAIL:', fail.join(',')); process.exit(1); }
  console.log('SMOKE OK');
})().catch((e) => { console.error('FAIL:', e.message); process.exit(1); });
