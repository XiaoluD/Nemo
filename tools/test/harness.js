'use strict';
/* 单测沙箱：把 web/js 下的全局脚本按顺序载入一个 vm 上下文。
 *
 * 为什么不 require：项目是「零构建 + 全局脚本顺序加载」，没有模块导出。
 * 为了不改源码结构就能测纯函数，这里用 vm 造一个最小浏览器环境，
 * 只注入脚本真正碰到的全局（DOM / localStorage / navigator）。
 * 好处是测的就是 App 实际跑的那份代码，不是另抄一份。
 *
 * 约定：只加载「无顶层副作用」的文件。新增文件若在顶层直接操作 DOM，
 * 要么改成惰性执行，要么在该文件里加进 LAZY_ONLY 名单。
 */
const fs = require('fs');
const path = require('path');
const vm = require('vm');

const ROOT = path.resolve(__dirname, '../..');
const JS_DIR = path.join(ROOT, 'web/js');

/** 内存版 localStorage：隐私模式拒写的场景也能在测试里复现 */
function makeStorage() {
  const map = new Map();
  return {
    getItem: (k) => (map.has(String(k)) ? map.get(String(k)) : null),
    setItem: (k, v) => { map.set(String(k), String(v)); },
    removeItem: (k) => { map.delete(String(k)); },
    clear: () => map.clear(),
    get length() { return map.size; },
    key: (i) => Array.from(map.keys())[i] ?? null,
    _dump: () => Object.fromEntries(map),
  };
}

/** 最小 DOM：脚本顶层只做定义，运行时才取元素；这里给空壳即可 */
function makeElement(tag) {
  /* style 必须像真 DOM 那样支持 setProperty / removeProperty（2026-12-12）：
     侧栏宽度是在 documentElement 上写 `--rail-w` 这个**自定义属性**实现的，
     裸对象 `{}` 上 setProperty 不存在，加载 14-shell-mobile.js 直接抛
     「root.style.setProperty is not a function」。
     桩要跟着代码用的 API 走 —— 桩缺方法时该补桩，不该给业务代码套 try-catch 掩盖。 */
  const cssVars = new Map();
  const style = {
    getPropertyValue: (k) => cssVars.get(String(k)) ?? '',
    setProperty: (k, v) => { cssVars.set(String(k), String(v)); },
    removeProperty: (k) => { const old = cssVars.get(String(k)) ?? ''; cssVars.delete(String(k)); return old; },
  };
  const el = {
    tagName: String(tag || 'div').toUpperCase(),
    style, dataset: {}, classList: { add() {}, remove() {}, toggle() {}, contains: () => false },
    children: [], childNodes: [], attributes: {},
    appendChild(c) { this.children.push(c); return c; },
    append(...cs) { this.children.push(...cs); },
    prepend(...cs) { this.children.unshift(...cs); },
    after() {}, before() {}, replaceWith() {}, replaceChildren() {},
    insertAdjacentHTML() {}, insertAdjacentElement() {},
    closest: () => null, matches: () => false, contains: () => false,
    scrollIntoView() {}, scrollTo() {}, setPointerCapture() {},
    removeChild(c) { this.children = this.children.filter((x) => x !== c); return c; },
    insertBefore(c) { this.children.push(c); return c; },
    remove() {}, setAttribute() {}, getAttribute: () => null, removeAttribute() {},
    addEventListener() {}, removeEventListener() {}, dispatchEvent() {},
    querySelector: () => null, querySelectorAll: () => [],
    getBoundingClientRect: () => ({ x: 0, y: 0, width: 0, height: 0, top: 0, left: 0 }),
    focus() {}, blur() {}, click() {},
    /* <video> 的最低限度媒体方法：resetPlayer() 会调 video.pause()/removeAttribute('src')/video.load()，
     * 缺了会让 stop→resetPlayer 抛 TypeError（被 __nemoPower 的 try/catch 吞掉，表现成「休眠没停播」）。
     * 桩要跟着代码用的 API 走，不给业务代码加判空掩盖。 */
    play: () => Promise.resolve(), pause() {}, load() {},
    offsetParent: null, offsetWidth: 0, offsetHeight: 0,
    textContent: '', innerHTML: '', value: '', hidden: false, disabled: false,
  };
  return el;
}

function makeDocument() {
  const body = makeElement('body');
  const head = makeElement('head');
  /* 按 id 复用一个壳：50-bindings / 20-pwa-boot 在**顶层**就 $('x').addEventListener(...)，
   * 返回 null 会直接炸在加载阶段。给壳而不是 null，让「注册事件」这类顶层动作能通过，
   * 至于元素到底存不存在，那是冒烟（真 DOM）该管的事，不是单测。 */
  const byId = new Map();
  const doc = {
    body, head,
    documentElement: makeElement('html'),
    getElementById: (id) => {
      const k = String(id);
      if (!byId.has(k)) { const el = makeElement('div'); el.id = k; byId.set(k, el); }
      return byId.get(k);
    },
    querySelector: () => null,
    querySelectorAll: () => [],
    createElement: (tag) => makeElement(tag),
    createTextNode: (t) => ({ textContent: t }),
    addEventListener() {}, removeEventListener() {},
    readyState: 'complete',
    cookie: '', hidden: false, visibilityState: 'visible',
  };
  return doc;
}

/* 加载顺序的唯一真相来源是 web/index.html（2026-12-08 改）
 *
 * 原先是手写死的 DEFAULT_FILES 数组，只有 6 个文件，且顺序抄在测试里。
 * 后果有两层：
 *   1) 60/70/80/85 等 9 个文件根本不在单测覆盖里，改了它们「37/37 全绿」毫无意义；
 *   2) index.html 的 script 顺序是硬约束（00-core 顶层就调 store.json，必须排在 00-store 之后），
 *      但顺序抄在测试里、真值在 html 里，两边一改就脱钩，顺序错了也没人红。
 * 现在直接解析 index.html：改错顺序 = 单测炸，而不是线上白屏。
 */
function readIndexOrder() {
  const html = fs.readFileSync(path.join(ROOT, 'web/index.html'), 'utf8');
  return [...html.matchAll(/<script[^>]*src="\.\/js\/([0-9a-z.-]+\.js)"/g)].map((m) => m[1]);
}

const INDEX_FILES = readIndexOrder();

/** 兼容旧用法：等于 index.html 的顺序 */
const DEFAULT_FILES = INDEX_FILES;

/** web/js 下实际存在的脚本（用于断言 index.html 没漏/没多） */
function onDiskFiles() {
  return fs.readdirSync(JS_DIR).filter((f) => f.endsWith('.js')).sort();
}

/** 假定时器：只登记不执行。加载 99-boot 会真的调 boot()，
 *  用真 setInterval 会把 node 进程挂住，也会跑出测试不想要的副作用。 */
function makeTimers() {
  const pending = new Map();
  let seq = 0;
  return {
    pending,
    api: {
      setTimeout: (fn, ms) => { const id = ++seq; pending.set(id, { fn, ms, kind: 'timeout' }); return id; },
      clearTimeout: (id) => pending.delete(id),
      setInterval: (fn, ms) => { const id = ++seq; pending.set(id, { fn, ms, kind: 'interval' }); return id; },
      clearInterval: (id) => pending.delete(id),
      requestAnimationFrame: (fn) => { const id = ++seq; pending.set(id, { fn, ms: 16, kind: 'raf' }); return id; },
      cancelAnimationFrame: (id) => pending.delete(id),
    },
  };
}

/** matchMedia 桩：20-pwa-boot 顶层就用它读系统深色偏好 */
function makeMatchMedia() {
  return (query) => ({
    media: String(query || ''),
    matches: false,
    addEventListener() {}, removeEventListener() {},
    addListener() {}, removeListener() {},
    onchange: null,
  });
}

function load(files = DEFAULT_FILES, opts = {}) {
  /* 99-boot.js 顶层就一句 boot()，加载它 = 跑完整启动流程（initApp 会操作真 DOM、
   * 发网络请求、起定时器）。它是启动器，不含可测逻辑，默认跳过。
   * 完整性由「index.html 顺序」那条断言守，不靠执行它。 */
  const list = opts.includeBoot ? files : files.filter((f) => f !== '99-boot.js');
  const storage = makeStorage();
  const timers = makeTimers();
  const sandbox = {
    console,
    ...timers.api,
    Date, Math, JSON, Promise, Map, Set, WeakMap, Array, Object, String, Number, Boolean,
    RegExp, Error, TypeError, RangeError, parseInt, parseFloat, isNaN, isFinite,
    TextEncoder, TextDecoder, URL, URLSearchParams, Buffer,
    document: makeDocument(),
    localStorage: storage,
    navigator: { userAgent: 'node-test', mediaDevices: {}, language: 'zh-CN', onLine: true },
    location: { origin: 'http://127.0.0.1:39107', href: 'http://127.0.0.1:39107/', protocol: 'http:', host: '127.0.0.1:39107' },
    fetch: async () => { throw new Error('net disabled in unit test'); },
    matchMedia: makeMatchMedia(),
    nativeBridge: null,
    IS_IOS: false, IS_TOUCH: false,
  };
  /* 浏览器里 alert/confirm 是 window 的方法；20-pwa-boot 里有过 confirm 兜底 */
  sandbox.alert = () => {};
  sandbox.confirm = () => false;
  sandbox.performance = { now: () => Date.now() };
  sandbox.devicePixelRatio = 2;
  sandbox.innerWidth = 1280;
  sandbox.innerHeight = 800;
  sandbox.addEventListener = () => {};
  sandbox.removeEventListener = () => {};
  sandbox.requestAnimationFrame = timers.api.requestAnimationFrame;
  sandbox.window = sandbox;
  sandbox.globalThis = sandbox;
  sandbox.self = sandbox;
  vm.createContext(sandbox);

  for (const f of list) {
    const p = path.join(JS_DIR, f);
    if (!fs.existsSync(p)) throw new Error('脚本不存在: ' + f);
    const code = fs.readFileSync(p, 'utf8');
    try {
      vm.runInContext(code, sandbox, { filename: f });
    } catch (e) {
      throw new Error('加载 ' + f + ' 失败: ' + e.message);
    }
  }
  // const/let 声明落在全局词法环境里，不会变成 sandbox 的属性；
  // 用 get() 在上下文内求值才能取到（store/bus/state 这类都是 const）。
  const get = (name) => vm.runInContext(name, sandbox);
  const evalIn = (code) => vm.runInContext(code, sandbox);
  sandbox.__get = get;
  return { sandbox, get, evalIn, timers };
}

module.exports = {
  load, makeStorage, makeDocument, makeElement,
  ROOT, JS_DIR, DEFAULT_FILES, INDEX_FILES, onDiskFiles,
};
