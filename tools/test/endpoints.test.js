'use strict';
/* 端点配置层（web/js/00-config.js）契约测试
 *
 * 这一层只碰 window 与 00-store.js 的安全封装，所以不套 harness 的全量沙箱，
 * 直接跑真源码 —— 测的就是 App 装载的那份，不是另抄一份实现。
 * 2026-12-16 起键名归位到 STORE_KEYS（index.html 里 00-store 排在 00-config 之前），
 * 沙箱也按真实加载顺序先跑 00-store.js。
 *
 * 重点在「说清楚值从哪来」：
 *   用户显式设置 > 部署注入 > 空。这一条 2026-12-08 才定下来（原来是注入优先），
 *   当时用户在设置面板里改了地址、界面毫无变化，才意识到优先级反了。
 */
const { test } = require('node:test');
const assert = require('node:assert');
const fs = require('fs');
const path = require('path');
const vm = require('vm');

const SRC = fs.readFileSync(
  path.join(__dirname, '..', '..', 'web', 'js', '00-config.js'), 'utf8');
const STORE_SRC = fs.readFileSync(
  path.join(__dirname, '..', '..', 'web', 'js', '00-store.js'), 'utf8');

/** 造一个只含 00-store + 00-config 的最小上下文：想精确控制存储与注入时用这个 */
function boot(opts) {
  const o = opts || {};
  const store = new Map(Object.entries(o.store || {}));
  const localStorage = {
    getItem: (k) => (store.has(String(k)) ? store.get(String(k)) : null),
    setItem: (k, v) => {
      if (o.refuseWrite) {
        const e = new Error('QuotaExceededError');
        e.name = 'QuotaExceededError';
        throw e;
      }
      store.set(String(k), String(v));
    },
    removeItem: (k) => store.delete(String(k)),
  };
  const sandbox = { console, JSON, Object, String, Array, Error };
  sandbox.localStorage = localStorage;
  if (o.injected) sandbox.NEMO_ENDPOINTS = o.injected;
  sandbox.window = sandbox;          // 源码用 window.xxx 取值
  vm.createContext(sandbox);
  // 与 web/index.html 同序：00-store 先于 00-config（STORE_KEYS / store 是后者的依赖）
  vm.runInContext(STORE_SRC, sandbox, { filename: '00-store.js' });
  vm.runInContext(SRC, sandbox, { filename: '00-config.js' });
  return { get: (n) => vm.runInContext(n, sandbox), store };
}

test('两层都是空 → 端点为空串（调用方据此禁用，不拼坏 URL）', () => {
  const { get } = boot();
  const E = get('ENDPOINTS');
  assert.strictEqual(E.get('watchApi'), '');
  assert.strictEqual(E.get('watchApi'), '');
  assert.strictEqual(E.isConfigured('watchApi'), false);
  assert.strictEqual(E.sourceOf('watchApi'), 'none');
});

test('没配时的提示直接给出界面去处，不让人去翻 localStorage', () => {
  const { get } = boot();
  const hint = get('ENDPOINTS').missingHint('一起看服务地址');
  assert.match(hint, /一起看服务地址/);
  assert.match(hint, /设置 › 智能 › 高级设置/);
  // 旧文案把用户指去改 localStorage，那是开发者视角，已废弃
  assert.ok(!/localStorage/.test(hint), '提示里不该再出现 localStorage');
});

test('本地存了值 → 读得到，且去掉尾部斜杠', () => {
  const { get } = boot({ store: { 'nemo-endpoints': JSON.stringify({ watchApi: 'http://10.0.0.5:7882//' }) } });
  assert.strictEqual(get('ENDPOINTS').get('watchApi'), 'http://10.0.0.5:7882');
});

test('部署注入的值在本地没存时生效', () => {
  const { get } = boot({ injected: { watchApi: 'https://wk.example.workers.dev' } });
  const E = get('ENDPOINTS');
  assert.strictEqual(E.get('watchApi'), 'https://wk.example.workers.dev');
  assert.strictEqual(E.sourceOf('watchApi'), 'injected');
});

test('用户显式设置压过部署注入（2026-12-08 修订的优先级）', () => {
  const { get } = boot({
    store: { 'nemo-endpoints': JSON.stringify({ watchApi: 'http://192.168.1.8:7882' }) },
    injected: { watchApi: 'https://wk.example.workers.dev' },
  });
  const E = get('ENDPOINTS');
  assert.strictEqual(E.get('watchApi'), 'http://192.168.1.8:7882', '用户的显式设置必须赢');
  assert.strictEqual(E.sourceOf('watchApi'), 'user');
});

test('脏值一律当没配（空白 / 数字 / null / 纯斜杠）', () => {
  for (const bad of ['   ', '///', 12, null, {}, []]) {
    const { get } = boot({ store: { 'nemo-endpoints': JSON.stringify({ watchApi: bad }) } });
    assert.strictEqual(get('ENDPOINTS').get('watchApi'), '', '脏值没被挡住：' + JSON.stringify(bad));
  }
});

test('存储里是坏 JSON / 数组 / 字符串 → 不抛异常，当没存', () => {
  for (const raw of ['{坏掉的 json', '[1,2,3]', '"just a string"', 'null']) {
    const { get, store } = boot({ store: { 'nemo-endpoints': raw } });
    assert.strictEqual(get('ENDPOINTS').get('watchApi'), '', '输入 ' + raw + ' 时没有安全退化');
    assert.ok(store.has('nemo-endpoints'), '这条用例前提是存储里确实有脏数据');
  }
});

test('save 立刻改内存值（不必重启），并落盘', () => {
  const { get, store } = boot();
  const E = get('ENDPOINTS');
  const r = E.save('watchApi', ' http://127.0.0.1:7882/ ');
  assert.strictEqual(r.persisted, true);
  assert.strictEqual(r.value, 'http://127.0.0.1:7882');
  assert.strictEqual(E.get('watchApi'), 'http://127.0.0.1:7882', '内存值没跟着变＝保存了但界面没反应');
  const saved = JSON.parse(store.get('nemo-endpoints'));
  assert.strictEqual(saved.watchApi, 'http://127.0.0.1:7882');
});

test('save 空串 = 删掉本地键，回落到部署注入值（不是「存一个空」）', () => {
  const { get } = boot({
    store: { 'nemo-endpoints': JSON.stringify({ watchApi: 'http://192.168.1.8:7882' }) },
    injected: { watchApi: 'https://wk.example.workers.dev' },
  });
  const E = get('ENDPOINTS');
  const r = E.save('watchApi', '');
  assert.strictEqual(r.value, 'https://wk.example.workers.dev', '清除后应回落到部署默认');
  assert.strictEqual(E.sourceOf('watchApi'), 'injected');
});

test('save 空串且没有部署值 → 真停用', () => {
  const { get, store } = boot({ store: { 'nemo-endpoints': JSON.stringify({ watchApi: 'http://x:1' }) } });
  const E = get('ENDPOINTS');
  const r = E.save('watchApi', '');
  assert.strictEqual(r.value, '');
  assert.strictEqual(E.sourceOf('watchApi'), 'none');
  assert.strictEqual(JSON.parse(store.get('nemo-endpoints')).watchApi, undefined);
});

test('系统拒写时 persisted=false，但本次会话仍生效（如实告知，不假装成功）', () => {
  const { get } = boot({ refuseWrite: true });
  const E = get('ENDPOINTS');
  const r = E.save('watchApi', 'http://127.0.0.1:7882');
  assert.strictEqual(r.persisted, false, '拒写必须上报，否则用户以为存住了');
  assert.strictEqual(r.value, 'http://127.0.0.1:7882', '会话内仍应可用');
  assert.strictEqual(E.get('watchApi'), 'http://127.0.0.1:7882');
});
