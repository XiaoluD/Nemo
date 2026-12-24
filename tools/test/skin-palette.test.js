'use strict';
/* 配色皮肤闸门（2026-12-13 十六改，纯静态：直接读 theme.css，不启浏览器）
 *
 * 治什么病：十五改交了「默认 / 石墨 / 宣纸」三档皮肤，功能链路全通（data-skin 写对了、
 * 设置存下来了、pageerror 0），但用户第一句话是「我这边切换主题，怎么没有变化？」
 * 实测三档的主要面积几乎同色：bg ΔE 0.6、侧栏 1.1、卡片内区块 0.6、品牌色 0.0。
 * **ΔE < 3 就是肉眼不可辨**——整屏最大的四块颜色全在这个区间，切换当然看不出来。
 *
 * 这类缺陷所有闸门都抓不到：
 *   · face-style 基线在**默认档**采样，皮肤块改动不影响任何一条；
 *   · drawers-shape 只数节点；
 *   · 对比度审计（/tmp/skin-audit.js）只问「读不读得清」，不问「两档像不像」。
 * 所以判定要换个问法：**同一块 token 在两档之间的感知距离够不够**。
 *
 * 四组判据（2026-12-20 扩到 10 组 × 22 条，此前只有 6 块 × 19 条）：
 *   A 可读性 —— 每组 mode 内部 22 条对比度（口径同项目：正文 4.5、ink-2 6.4、ink-3 4.6）
 *   B 可辨识 —— 材质三档两两的 bg / sidebar / brand 必须 ΔE ≥ 4.5 / 4.5 / 4（CIE76，3 以下不可辨）
 *   B2 可辨识（色相皮肤）—— celadon / indigo 的 brand 与 default 的 ΔE ≥ 4
 *   C 结构   —— 皮肤深色块必须覆盖浅色块的全部 token
 *              （少一个就会掉回浅色值：黑底上出现白卡，且只在「皮肤+深色」时出现）
 *
 * 2026-12-20 为什么扩：旧版 SKINS 只登记 default / graphite / paper 三档 × 浅深 6 块，
 * 青瓷 / 靛蓝四块在闸门下面（规范 v1.1 的 10 组穷举审计才抓到 celadon.light 品牌色 5 条
 * 不过、5 个深色组 ink-2 on surface-2 不过）。补进闸门后这两类缺陷不可能再静默回归。
 *
 * 用法: node --test tools/test/skin-palette.test.js     （tools/test/run.sh 第 1 段自动扫到）
 */
const test = require('node:test');
const assert = require('node:assert');
const fs = require('node:fs');
const path = require('node:path');

const CSS = fs.readFileSync(
  path.join(__dirname, '..', '..', 'web-next', 'src', 'theme', 'theme.css'), 'utf8');

/* ---------- 从 CSS 里取 token 表 ----------
 * 必须真读 CSS 而不是内嵌一份副本：这份副本会在改色时被忘记，
 * 于是闸门永远绿 —— 与「ratchet 报 0 ≠ 没有违规」是同一类陷阱。 */
function block(selector) {
  const at = CSS.indexOf(selector + ' {');
  assert.notStrictEqual(at, -1, '找不到选择器块：' + selector + '（选择器改名了？）');
  const open = CSS.indexOf('{', at);
  const close = CSS.indexOf('\n}', open);
  assert.notStrictEqual(close, -1, '块没闭合：' + selector);
  const body = CSS.slice(open + 1, close);
  const out = {};
  const re = /--color-([a-z0-9-]+)\s*:\s*([^;]+);/g;
  let m;
  while ((m = re.exec(body))) out[m[1]] = m[2].trim();
  // 四条阴影也是皮肤的一部分（石墨/宣纸的投影要换成冷调/暖调，否则浮层颜色串味）
  out.__shadow = {};
  const sre = /--shadow-([a-z0-9-]+)\s*:\s*([^;]+);/g;
  while ((m = sre.exec(body))) out.__shadow[m[1]] = m[2].trim();
  return out;
}

const SKINS = {
  'default.light': block('@theme'),
  'default.dark': block("html[data-theme='dark']"),
  'graphite.light': block("html[data-skin='graphite']"),
  'graphite.dark': block("html[data-skin='graphite'][data-theme='dark']"),
  'paper.light': block("html[data-skin='paper']"),
  'paper.dark': block("html[data-skin='paper'][data-theme='dark']"),
};

/* 色相皮肤（celadon / indigo）只覆写品牌四件套（brand / on-brand / brand-soft /
   from / to），bg / surface / ink 沿用 default 同明暗那一块 —— 必须**合并**后才是
   一套完整色板（与主题层真实层叠结果一致）。不合并直接测会缺 token 而假红；
   合并后深色缺的那几条也会跟着被 A / C 两组判据覆盖到。
   注意：这两块选择器是不带引号的 html[data-skin=celadon]，与 graphite/paper 写法不同。 */
for (const [name, sel] of Object.entries({
  'celadon.light': 'html[data-skin=celadon]',
  'celadon.dark': 'html[data-skin=celadon][data-theme=dark]',
  'indigo.light': 'html[data-skin=indigo]',
  'indigo.dark': 'html[data-skin=indigo][data-theme=dark]',
})) {
  const base = SKINS[name.endsWith('.light') ? 'default.light' : 'default.dark'];
  SKINS[name] = { ...base, ...block(sel), __shadow: base.__shadow };
}

/* ---------- 颜色计算 ---------- */
/* 2026-12-20 扩：原来 rgb() 只认 6 位 hex，而 --color-brand-soft 在默认/石墨/宣纸是
   rgba(...)、在色相皮肤是 8 位 hex。判据要压在淡底上，就必须能带 alpha 解析与合成。 */
function rgbaOf(v) {
  const s = String(v).trim();
  const h = /^#([0-9a-fA-F]{3,8})$/.exec(s);
  if (h) {
    let x = h[1];
    if (x.length === 3) x = x.split('').map((c) => c + c).join('');
    assert.ok(x.length === 6 || x.length === 8, '需要 3/6/8 位 hex，拿到「' + v + '」');
    if (x.length === 6) x += 'ff';
    return [0, 2, 4, 6].map((i) => parseInt(x.slice(i, i + 2), 16) / (i === 6 ? 255 : 1));
  }
  const m = /^rgba?\(\s*([\d.]+)\s*,\s*([\d.]+)\s*,\s*([\d.]+)\s*(?:,\s*([\d.]+)\s*)?\)$/.exec(s);
  if (m) return [+m[1], +m[2], +m[3], m[4] === undefined ? 1 : +m[4]];
  assert.fail('无法解析颜色「' + v + '」（只认 hex / rgb() / rgba()）');
}
function rgb(v) { return rgbaOf(v).slice(0, 3); }
/* 半透明底合成：bg 带 alpha 时先叠到实底 base 上（sRGB 逐通道线性插值，与浏览器合成一致），
   再拿合成后的实色算对比度。第 21 条 brand on brand-soft 走这条路。 */
function over(bg, base) {
  const b = rgbaOf(bg), u = rgbaOf(base), a = b[3];
  return '#' + [0, 1, 2].map((i) => Math.round(b[i] * a + u[i] * (1 - a)).toString(16).padStart(2, '0')).join('');
}
const crOver = (fg, bg, base) => cr(fg, over(bg, base));
const lin = (v) => { v /= 255; return v <= 0.03928 ? v / 12.92 : Math.pow((v + 0.055) / 1.055, 2.4); };
function lum(v) {
  const [r, g, b] = rgb(v).map(lin);
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}
function cr(a, b) {
  const x = lum(a), y = lum(b);
  return (Math.max(x, y) + 0.05) / (Math.min(x, y) + 0.05);
}
/* CIE76 ΔE：Lab 空间直线距离。经验刻度：1 不可辨 / 2-3 并排才看得出 / 5 一眼分得出 */
function lab(v) {
  const [r, g, b] = rgb(v).map(lin);
  const X = (r * 0.4124 + g * 0.3576 + b * 0.1805) / 0.95047;
  const Y = r * 0.2126 + g * 0.7152 + b * 0.0722;
  const Z = (r * 0.0193 + g * 0.1192 + b * 0.9505) / 1.08883;
  const t = (u) => (u > 0.008856 ? Math.cbrt(u) : 7.787 * u + 16 / 116);
  const fx = t(X), fy = t(Y), fz = t(Z);
  return [116 * fy - 16, 500 * (fx - fy), 200 * (fy - fz)];
}
function dE(a, b) {
  const A = lab(a), B = lab(b);
  return Math.hypot(A[0] - B[0], A[1] - B[1], A[2] - B[2]);
}
const r2 = (n) => Math.round(n * 100) / 100;

/* ---------- A 可读性 ----------
 * 口径与项目一致：正文 4.5、ink-2 6.4、ink-3 4.6。
 * ⚠️ 每条都要对应**真实落点**。第一版凭想象写了 `danger on bg` / `danger on surface-2`，
 * 两条都红（4.38 / 4.20），差点把正常的既有配色当成回归去改 —— 实际上 danger 作前景
 * 的四处（.eg-live / .src-msg / .rec-err / .notif-ico.bad）全落在 surface 或卡片面上，
 * 没有一处在页面底，也不在 surface-2 上（.eg-block.now 的底是 danger-weak 渐变）。
 * 造一条没有落点的判据，结果只会是「为了让它变绿去改一个看不出来的数」。
 * ⚠️ 已知未纳入：`.eg-block.now` 的红字压在 #ffe3e3 渐变底部只有 4.33:1。那是默认档
 * 的历史值、与皮肤无关，本次不动它（改 danger 会牵动全站红），记在 docs 待办里。 */
const AA = [
  ['ink', 'bg', 4.5], ['ink', 'surface', 4.5], ['ink', 'sidebar', 4.5],
  ['ink-2', 'bg', 6.4], ['ink-2', 'surface', 6.4], ['ink-2', 'sidebar', 6.4],
  ['ink-3', 'bg', 4.6], ['ink-3', 'surface', 4.6], ['ink-3', 'sidebar', 4.6],
  ['ink-3', 'surface-2', 4.6],
  ['brand', 'surface', 4.5], ['brand', 'sidebar', 4.5], ['on-brand', 'brand', 4.5],
  ['ok', 'surface', 4.5], ['warn', 'surface', 4.5], ['danger', 'surface', 4.5],
  ['on-danger', 'danger', 4.5],
  // 这两条不是可读性，是「层级得有」：卡片/侧栏与页面底完全同色 = 结构消失
  ['sidebar', 'bg', 1.02], ['surface', 'bg', 1.02],
  // ── 2026-12-20 增补 3 条（规范 v1.1 §4 第 20–22 条；每条都有真实落点，无落点不立）──
  ['brand', 'surface-2', 4.5],                 // hover 态 .screen-btn:hover / .prog-ico:hover
  ['brand', 'brand-soft', 4.5, 'surface'],     // 选中态 .vbtn.on / .sources .src.on；淡底先按 surface 合成
  ['ink-2', 'surface-2', 6.4],                 // 节目块 .eg-block / 成员行 .watch-member / .ec-btn / .bt-helpbox
];

for (const [name, t] of Object.entries(SKINS)) {
  test('A 可读性 · ' + name, () => {
    const bad = [];
    for (const [fg, bg, min, overBase] of AA) {
      assert.ok(t[fg] && t[bg], name + ' 缺 token：--color-' + (t[fg] ? bg : fg));
      const v = overBase ? crOver(t[fg], t[bg], t[overBase]) : cr(t[fg], t[bg]);
      if (v < min) {
        bad.push('--color-' + fg + ' on ' + bg + (overBase ? ' (over ' + overBase + ')' : '')
          + ' = ' + r2(v) + '（需 ' + min + '）');
      }
    }
    assert.deepStrictEqual(bad, [], name + ' 有 ' + bad.length + ' 条不过：\n  ' + bad.join('\n  '));
  });
}

/* ---------- B 可辨识度 ----------
 * 十六改的教训：三档「功能全通但看不出来」。判据取**该 mode 下铺满整屏的那几块**：
 *   浅色：bg + sidebar + brand —— 侧栏在浅色下是独立的一整条浅灰，很容易看出换没换；
 *   深色：bg + surface + brand   —— 暗部 L 值域只有 0–15，ΔE 在这个区间被压扁：
 *          `#12151b → #15181d` 已经是「侧栏明显不一样」的取值，ΔE 却只有 1.6。
 *          拿它当判据只会逼人去调一个看不出来的数。深色下真正主导观感的是
 *          页面底的色调（蓝黑 / 炭灰 / 暖褐）与卡片的抬升高度。
 * 阈值 4.5 / 4：实测新值最小 5.6，留 ~20% 余量，足够拦住「#f5f5f7 → #f6f6f7」。 */
const PAIR_MIN = {
  light: { bg: 4.5, sidebar: 4.5, brand: 4 },
  dark: { bg: 4.5, surface: 4.5, brand: 4 },
};
for (const mode of ['light', 'dark']) {
  test('B 可辨识 · ' + mode + '（三档两两）', () => {
    const names = ['default', 'graphite', 'paper'];
    const bad = [];
    const rows = [];
    for (let i = 0; i < names.length; i++) {
      for (let j = i + 1; j < names.length; j++) {
        const A = SKINS[names[i] + '.' + mode], B = SKINS[names[j] + '.' + mode];
        for (const k of Object.keys(PAIR_MIN[mode])) {
          const d = dE(A[k], B[k]);
          rows.push(names[i] + '↔' + names[j] + ' ' + k + ' ΔE ' + d.toFixed(1));
          if (d < PAIR_MIN[mode][k]) {
            bad.push(names[i] + '↔' + names[j] + ' 的 --color-' + k + ' ΔE ' + d.toFixed(1)
              + ' < ' + PAIR_MIN[mode][k] + '（' + A[k] + ' vs ' + B[k] + '，肉眼几乎同色）');
          }
        }
      }
    }
    assert.deepStrictEqual(bad, [],
      mode + ' 有两档太像，切了等于没切：\n  ' + bad.join('\n  ')
      + '\n实测：\n  ' + rows.join('\n  '));
  });
}

/* ---------- B2 可辨识 · 色相皮肤 ----------
 * 色相皮肤只换品牌四件套，bg / sidebar 与 default 相同是设计如此（所以不进 B 的两两比较：
 * 拿 bg 去比它一定 ΔE 0）。但它们必须真的「换了色相」—— 品牌色 ΔE < 4 就等于点了没反应。
 * 阈值沿用 B 的 brand 档 4。 */
for (const mode of ['light', 'dark']) {
  test('B2 可辨识 · 色相皮肤 vs default（' + mode + '）', () => {
    const bad = [];
    for (const skin of ['celadon', 'indigo']) {
      const d = dE(SKINS['default.' + mode].brand, SKINS[skin + '.' + mode].brand);
      if (d < 4) {
        bad.push(skin + '.' + mode + ' 的 --color-brand 与 default 的 ΔE 只有 ' + d.toFixed(1)
          + '（' + SKINS['default.' + mode].brand + ' vs ' + SKINS[skin + '.' + mode].brand + '）');
      }
    }
    assert.deepStrictEqual(bad, [], mode + ' 色相皮肤与默认档品牌色太像：\n  ' + bad.join('\n  '));
  });
}

/* ---------- C 结构完整性 ----------
 * 两个皮肤各有两块（浅 / 深），每块都必须给全同一组 token。
 * 少写一个的后果不是报错，是**那个 token 从上层继承**：
 *   · 深色块少一个 → 掉回浅色值（黑底上冒出白卡），只在「该皮肤 + 深色」时出现；
 *   · 浅色块少一个 → 掉回默认档的值（纸质皮肤里一条冷灰分隔线），只在浅色时出现。
 * 两种都不改几何、不报错，默认档的 face-style 基线一条也抓不到。 */
const REQUIRED_COLOR = [
  'bg', 'surface', 'surface-2', 'sidebar', 'line', 'line-strong',
  'ink', 'ink-2', 'ink-3', 'brand', 'on-brand', 'brand-soft',
  'ok', 'warn', 'danger', 'on-danger',
];
const REQUIRED_SHADOW = ['card', 'card-hover', 'overlay', 'player'];

for (const [name, t] of Object.entries(SKINS)) {
  test('C 结构 · ' + name + ' token 齐全', () => {
    const missC = REQUIRED_COLOR.filter((k) => !t[k]);
    const missS = REQUIRED_SHADOW.filter((k) => !t.__shadow[k]);
    assert.deepStrictEqual([...missC.map((k) => '--color-' + k), ...missS.map((k) => '--shadow-' + k)], [],
      name + ' 缺 ' + (missC.length + missS.length) + ' 个 token，那些会静默继承上一层的值');
  });
}
