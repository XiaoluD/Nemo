'use strict';
/* Tauri 2 桥垫片契约测试（2026-12-13 迁移）
 *
 * 垫片是整个迁移唯一动网页层的文件，所以它必须被钉死：一旦它悄悄改了契约，
 * 表现会是「应用能起、界面能画，但所有按钮都不响应」——最贵的一种坏。
 *
 * 四条断言，对应用户能感知的四件事：
 *   ① 浏览器里必须是空文件（不能凭空造出 nativeBridge，否则能力开关全被点亮）
 *   ② postMessage 必须原样转成 invoke('bridge', {msg})，且返回值原样透传
 *   ③ 四个反向事件必须接到老全局函数上（__mpv / __upd / __updErr / __nemoMenu）
 *   ④ 顶栏必须打上 data-tauri-drag-region（否则窗口拖不动）
 */
const { test } = require('node:test');
const assert = require('node:assert');
const fs = require('fs');
const path = require('path');
const vm = require('vm');

const SRC = fs.readFileSync(
  path.join(__dirname, '..', '..', 'web', 'js', '00-tauri-bridge.js'),
  'utf8',
);

/** 造一个最小运行环境；`internals` 为 null 时模拟浏览器 */
function env(internals) {
  const calls = [];
  const listeners = {};
  const topbar = {
    attrs: {},
    setAttribute(k, v) {
      this.attrs[k] = v;
    },
  };
  const win = {
    __TAURI__: internals
      ? {
          event: {
            listen(name, fn) {
              listeners[name] = fn;
            },
          },
        }
      : undefined,
    __TAURI_INTERNALS__: internals || undefined,
    document: {
      readyState: 'complete',
      getElementById: (id) => (id === 'topbar' ? topbar : null),
      addEventListener() {},
    },
    console,
  };
  if (internals) {
    internals.invoke = (cmd, args) => {
      calls.push({ cmd, args });
      return Promise.resolve({ ok: true, echo: args.msg.action });
    };
  }
  win.window = win;
  const ctx = vm.createContext(win);
  vm.runInContext(SRC, ctx);
  return { win, calls, listeners, topbar };
}

test('浏览器里是空文件：不造 bridge、不点能力开关', () => {
  const { win } = env(null);
  assert.strictEqual(win.webkit, undefined, '浏览器里不许出现 window.webkit');
  assert.strictEqual(win.__nemoShell, undefined, '浏览器里不许标 tauri2');
});

test('postMessage → invoke(bridge)，返回值原样透传', async () => {
  const { win, calls } = env({ invoke: null });

  // 加载期会先打一条 jslog 自检。它是故意的：IPC 被 ACL 拒掉时，
  // 这条自检的失败信息是唯一线索（真机上就是这么定位到
  // `bridge not allowed. Plugin not found` 的）。所以先把它钉住再清零。
  assert.strictEqual(calls.length, 1, '加载期必须且只能发一条自检');
  assert.strictEqual(calls[0].cmd, 'bridge');
  assert.strictEqual(calls[0].args.msg.action, 'jslog');
  calls.length = 0;

  const bridge = win.webkit.messageHandlers.iptv;
  assert.strictEqual(typeof bridge.postMessage, 'function');

  const p = bridge.postMessage({ action: 'probe' });
  assert.strictEqual(calls.length, 1, '必须只发一次');
  assert.strictEqual(calls[0].cmd, 'bridge');
  // 跨 realm 比较：垫片在 vm 上下文里跑，对象原型与本测试不同，
  // deepStrictEqual 会因为原型不一致判红（报错信息看起来还一模一样）。
  assert.strictEqual(
    JSON.stringify(calls[0].args),
    JSON.stringify({ msg: { action: 'probe' } }),
    '参数必须原样包在 msg 里',
  );

  const r = await p;
  assert.strictEqual(JSON.stringify(r), JSON.stringify({ ok: true, echo: 'probe' }), '返回值必须原样回到网页');
  assert.strictEqual(win.__nemoShell, 'tauri2');
});

test('六个反向事件都接到老全局函数上', () => {
  const { win, listeners } = env({});
  for (const name of ['mpv', 'upd', 'updErr', 'menu', 'winfs', 'syspower']) {
    assert.strictEqual(typeof listeners[name], 'function', `缺少事件 ${name}`);
  }

  const seen = [];
  win.__mpv = (kind, text) => seen.push(['mpv', kind, text]);
  win.__upd = (stage, done, total) => seen.push(['upd', stage, done, total]);
  win.__updErr = (msg) => seen.push(['updErr', msg]);
  win.__nemoMenu = (id) => seen.push(['menu', id]);
  // 2026-12-13 新加：窗口全屏状态由原生广播，网页只跟随（applyFsMode 是唯一写入口）。
  // 载荷是布尔，垫片统一 `!!e.payload` 收边 —— 原生那边发的是 `emit("winfs", fs)`。
  win.__nemoWinFs = (on) => seen.push(['winfs', on]);
  // 2026-12-27 新加：系统锁屏/解锁/休眠/唤醒（原生 power.rs 观察者 emit("syspower", kind)），
  // 载荷是 kind 字符串，处置全在 45-power 的 __nemoPower 里。
  win.__nemoPower = (kind) => seen.push(['syspower', kind]);

  listeners.mpv({ payload: ['media', '{"w":1920}'] });
  listeners.upd({ payload: { stage: 'download', done: 10, total: 100 } });
  listeners.updErr({ payload: { msg: '断了' } });
  listeners.menu({ payload: { id: 'hq-std' } });
  listeners.winfs({ payload: true });
  listeners.winfs({ payload: false });
  listeners.winfs({ payload: undefined });   // 载荷缺失也不能抛
  listeners.syspower({ payload: 'lock' });
  listeners.syspower({ payload: 'wake' });
  listeners.syspower({ payload: undefined });   // 载荷缺失也不能抛（__nemoPower 自己会挡）

  assert.deepStrictEqual(seen, [
    ['mpv', 'media', '{"w":1920}'],
    ['upd', 'download', 10, 100],
    ['updErr', '断了'],
    ['menu', 'hq-std'],
    ['winfs', true],
    ['winfs', false],
    ['winfs', false],
    ['syspower', 'lock'],
    ['syspower', 'wake'],
    ['syspower', undefined],
  ]);
});

test('顶栏打上拖拽区域标记', () => {
  const { topbar } = env({});
  assert.strictEqual(
    Object.prototype.hasOwnProperty.call(topbar.attrs, 'data-tauri-drag-region'),
    true,
    '缺了它窗口拖不动（Swift 版靠 DragStripView 做同一件事）',
  );
});

test('事件缺失时不能崩：没有 listen 也要能装好桥', () => {
  // __TAURI__ 整个缺失（只有 internals）是可能的：capabilities 关掉了全局 API
  const win = {
    __TAURI_INTERNALS__: { invoke: () => Promise.resolve(null) },
    document: { readyState: 'complete', getElementById: () => null, addEventListener() {} },
    console,
  };
  win.window = win;
  vm.runInContext(SRC, vm.createContext(win));
  assert.strictEqual(typeof win.webkit.messageHandlers.iptv.postMessage, 'function');
});

test('window.webkit 已存在且不可写时，桥照样能装上', () => {
  // 这条是**真机踩坑回归**：WKWebView 里 window.webkit 是本尊就有的对象，
  // 垫片早期写成 `window.webkit = window.webkit || {}`，在严格模式下碰上
  // 不可写属性会直接抛 TypeError，而它后面还有 attach + 自检 + 事件监听，
  // 整段桥就人间蒸发了 —— 表现为「界面全好、按钮全死」，原生侧毫无异常日志。
  // 所以垫片必须**只在缺失时新建**，已存在时顺着它的属性往下挂。
  const win = {
    __TAURI_INTERNALS__: { invoke: () => Promise.resolve(null) },
    document: { readyState: 'complete', getElementById: () => null, addEventListener() {} },
    console,
  };
  const native = {}; // WKWebView 给的既有对象：可扩展，但属性本身不可写
  Object.defineProperty(win, 'webkit', { value: native, writable: false, configurable: false });
  win.window = win;
  vm.runInContext(SRC, vm.createContext(win));
  assert.strictEqual(
    typeof win.webkit.messageHandlers.iptv.postMessage,
    'function',
    '不可写的 window.webkit 不能让整段桥静默消失',
  );
  assert.strictEqual(win.__nemoShell, 'tauri2');
});
