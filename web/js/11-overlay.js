'use strict';
/* ---------- 画面内叠加层：静音角标 + 画中画占位 ----------
 *
 * ## 为什么是 DOM
 *
 * mpv 的画面视图垫在 webview **下层**，网页本身是透明的（见 main.rs 里
 * `.transparent(true)` 那一行）。所以任何要浮在画面上的东西，一个绝对定位元素
 * 就够了 —— 不需要碰 Objective-C，也不需要每帧 layout。
 *
 * ## 曾经有过的「频道台标」（2026-12-14 晚整块删除，不要加回来）
 *
 * 移植时按 Swift 版 `MpvPlayer.swift:599 layoutLogo()` 补了一个右上角台标：
 * 宽 14%、边距 2%/3%、0.85 不透明，外加换台令牌、图片预载、同台不重复拉图那一套。
 *
 * 用户看到后的原话：
 *
 *   「播放界面右上角，你自作聪明加什么频道台标，直接删除好了。」
 *
 * 这个判断是对的，不是审美分歧：**直播画面本来就有台标**（在画面里、由电视台烧录），
 * 再贴一张只在视觉上重复一遍，而且它是 T 形或圆形构图，压在 16:9 的角落上永远
 * 格格不入。原版 `main.swift:634` 那个 `case "logo"` 从头到尾没有调用方，说明
 * 作者自己也放弃了这条，我在移植时把它当成"漏了的待办"补上，属于过度解读。
 *
 * 删掉的东西（一并记在这里，免得将来又从 Swift 版"补回来"）：
 *   · `ovEnsureLogo` / `ovLoadImage` / `ovApplyLogoVisible` / `ovHideLogo` /
 *     `setChanLogo` / `ovLogoToken`
 *   · `#screen` 的 `has-logo` 状态类（它唯一的作用是把 `.screen-chip` 从 3% 顶边
 *     下移到 17%，给台标让位）
 *   · 主题源里的 `.chan-logo` / `#screen.has-logo .screen-chip` /
 *     `#screen.pip-on .chan-logo`
 *
 * ⚠️ 别误伤的两处「台标」：
 *   · `.screen-chip`（画面内的**频道名文字**角标，`Screen.vue` + `40-playback.js`）
 *     —— 全屏时 nowbar 被隐藏，频道名只靠它显示，是功能不是装饰。
 *   · 侧栏列表的高清台标（`ChanLogo.vue`）与 iOS 锁屏封面（`14-shell-mobile.js`）
 *     —— 它们走 `premiumLogo()`，与这份叠加层无关。
 */

/* 静音角标的图标：与控制条同一套实心喇叭字形（10-mpv-pip.js 的 VOL_OFF 同源），
   只是去掉弧线、放大到 15px —— 角标尺寸下细弧线会糊。 */
const OV_MUTE_SVG =
  '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" ' +
  'stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">' +
  '<path d="M11 5 6.4 9H2.8v6h3.6L11 19z" fill="currentColor"/>' +
  '<path d="M15.6 9.2l5.2 5.6"/><path d="M20.8 9.2l-5.2 5.6"/></svg>';

function ovScreen() {
  return $('screen');
}

/* 节点按需创建，不写进 Screen.vue 模板。理由：
 * #screen 的子节点由 Vue 挂载一次、之后永不 patch（Screen.vue 头注释），
 * 而这份叠加层是纯命令式的。走模板就要动 Vue 源码 + 重建 b-stage.js 产物，
 * 收益为零、风险是一次构建差异。51-keys 的 chanOsdShow 往里 append OSD 也是这么做的。 */
function ovEnsureMute() {
  let el = $('muteBadge');
  if (el) return el;
  const host = ovScreen();
  if (!host) return null;
  el = document.createElement('div');
  el.id = 'muteBadge';
  el.className = 'mute-badge';
  el.hidden = true;
  el.innerHTML = OV_MUTE_SVG + '<span>静音</span>';
  host.appendChild(el);
  return el;
}

/* 静音角标：只在真的静音时出现。
 * 为什么要放在画面上而不是只改控制条图标：控制条会自动隐藏，
 * "为什么没声音"这个疑问发生的时候它通常正好是藏着的。 */
function setMuteBadge(muted) {
  const el = ovEnsureMute();
  if (!el) return;
  el.hidden = !muted;
}

/* 画中画开关：视图被搬走后叠加层必须一起收起，否则它们会浮在空白上。 */
function setOverlayPip(on) {
  const host = ovScreen();
  if (host) host.classList.toggle('pip-on', !!on);
  const n = ovEnsurePipNotice();
  if (n) n.hidden = !on;
}

/* 画中画期间主窗口的占位说明。
 *
 * 为什么必须有：mpv 视图搬走后 #screen 里**什么都不剩**，而主窗口是透明窗口，
 * 于是那块区域直接透出桌面 —— 看起来既像"播放挂了"，又像"窗口破了个洞"。
 * 原生侧没法补这一层（那里已经没有视图了），只能由网页来兜。
 *
 * 不接点击：这块区域不该吃掉鼠标事件，用户要能直接点侧栏切台
 * （切台时 togglePip 之外的路径不会自动退出画中画，属于已知的交互边界）。 */
function ovEnsurePipNotice() {
  let el = $('pipNotice');
  if (el) return el;
  const host = ovScreen();
  if (!host) return null;
  el = document.createElement('div');
  el.id = 'pipNotice';
  el.className = 'pip-notice';
  el.hidden = true;
  el.innerHTML =
    '<div class="pn-ico"><svg viewBox="0 0 24 24" fill="none" stroke="currentColor" ' +
    'stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">' +
    '<rect x="2.5" y="4.5" width="19" height="15" rx="2.5"/>' +
    '<rect x="12.5" y="12" width="6.5" height="5" rx="1.2" fill="currentColor" stroke="none"/>' +
    '</svg></div>' +
    '<div class="pn-title">画面在画中画小窗</div>' +
    '<div class="pn-sub">小窗可拖动 · ' + kbd('⇧⌘P') + ' 或 Esc 返回</div>';
  host.appendChild(el);
  return el;
}
