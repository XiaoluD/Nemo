'use strict';
/* ---------- 访问密码门（网页/PWA，App 端免密） ----------
 *
 * 2026-12-08 从 20-pwa-boot.js（490 行、5 类职责）拆出。
 * 依赖方向单向：只依赖 00-core / 00-store；放行后的动作由调用方传入
 * 加载顺序见 web/index.html（14 → 16 → 17 → 18 → 20），名字数字即顺序。
 *
 * 2026-12-08 二次改动：源码里不再有明文密码。
 * 原先存的是 base64 编码后的口令，base64 是编码不是加密，控制台一行 atob 就出原文。
 * 现在只存 SHA-256，比对时现算。仍在代码里留一句实话：
 * **这道门挡的是「随手点进来的人」，不是攻击者**——能拿到 web/ 的人本来就能改 JS。
 */
const AUTH_PASS_SHA256 = '747edaa66dec70dc1256e51b15be0fe658902a7af7a427db024df3431678152c';
const AUTH_KEY = STORE_KEYS.authOk;

// 双存储：localStorage 会被 Safari 无痕/隐私设置拒写（静默失败导致「输了密码进不去」），
// cookie 作会话级备份；两处任一通过即放行
function authPassed() {
  if (nativeBridge) return true;   // macOS App 本机使用，免密
  if (document.cookie.indexOf(AUTH_KEY + '=ok') !== -1) return true;
  return store.str(AUTH_KEY) === 'ok';
}

function saveAuthMark() {
  store.set(AUTH_KEY, 'ok');   // 无痕/禁存储：store 内部静默失败
  document.cookie = AUTH_KEY + '=ok; path=/; max-age=31536000; SameSite=Lax';
}

// 全角数字转半角（iOS 第三方键盘可能敲出全角数字）
function normalizeDigits(s) {
  return s.trim().replace(/[０-９]/g, (c) => String.fromCharCode(c.charCodeAt(0) - 0xFEE0));
}

/* 只比哈希，源码里没有明文。
 *
 * crypto.subtle 只在**安全上下文**（https / localhost / 127.0.0.1）可用：
 * App 内页面是 http://127.0.0.1，属于安全上下文，正常走哈希。
 * 公网 http 域名下 subtle 不存在——那种部署本就没有任何门禁意义
 * （用户能改 JS、能读 localStorage），所以按放行处理并写一条日志；
 * 不回退到明文比对，避免凭空留一份「看起来像保护」的东西。
 */
function sha256Hex(text) {
  return crypto.subtle.digest('SHA-256', new TextEncoder().encode(text))
    .then((buf) => Array.from(new Uint8Array(buf)).map((b) => b.toString(16).padStart(2, '0')).join(''));
}

let authDegradedLogged = false;

async function passMatches(raw) {
  if (!(window.isSecureContext && window.crypto && crypto.subtle)) {
    if (!authDegradedLogged) {
      authDegradedLogged = true;   // 只报一次，避免每次输密码都刷日志
      try {
        if (nativeBridge) nativeBridge.postMessage({ action: 'jslog', msg: 'auth: 非安全上下文，密码门不生效（http 公网域名下 crypto.subtle 不可用）' });
      } catch (_) { /* 网页版无桥 */ }
      if (typeof console !== 'undefined') console.warn('[auth] 非安全上下文，密码门跳过');
    }
    return true;
  }
  return (await sha256Hex(normalizeDigits(raw))) === AUTH_PASS_SHA256;
}

/* onPass 是放行后要做什么 —— 由调用方（20-pwa-boot 的 boot）传进来。
   2026-12-08 之前这里直接调 initApp()，形成 boot ↔ auth 的双向依赖：
   启动编排要问门「解锁了吗」，门反过来直接调启动编排。改成回调注入后，
   本文件不认识启动流程，只管「密码对了就交还控制权」。 */
function showAuthGate(onPass) {
  const gate = $('authGate');
  gate.hidden = false;
  const input = $('authInput');
  const err = $('authErr');
  let entering = false;   // 防连点/回车+点击双触发导致回调重复执行
  const tryAuth = async () => {
    if (entering) return;
    entering = true;      // 立刻占位：比对是异步的，不占位则 await 期间能再进来一次
    let ok;
    try {
      ok = await passMatches(input.value);
    } catch (e) {
      entering = false;
      err.textContent = '校验出错，请刷新页面重试';
      return;
    }
    if (ok) {
      saveAuthMark();
      gate.hidden = true;   // 软进入：不整页 reload——存储被禁时 reload 会死循环回密码框
      if (typeof onPass === 'function') onPass();
      return;               // entering 保持 true：放行后不再受理任何输入
    }
    entering = false;
    err.textContent = '密码不对，再试试';
    input.value = '';
    gate.classList.add('shake');
    setTimeout(() => gate.classList.remove('shake'), 420);
    input.focus();
  };
  $('authBtn').addEventListener('click', tryAuth);
  input.addEventListener('keydown', (e) => { if (e.key === 'Enter') tryAuth(); });
  setTimeout(() => input.focus(), 60);
}
