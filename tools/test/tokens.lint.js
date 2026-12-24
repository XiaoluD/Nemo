#!/usr/bin/env node
/* 词汇表静态闸门（UI 审计步4，2026-12-09，仿 menu-wiring.js 的纯静态比对思路）。
 *
 * 治什么病：规范（DESIGN.md）写在纸上没人执行——字号 14 档（规范 6 档）、圆角 19 档
 * （规范 4 档）、styles.css 区外 40 处裸 hex、未定义 token 渲染 unset、动效超 180ms。
 * 这些都不报错、只是"不像一个 app"，测试网兜不住，只能靠静态比对。
 *
 * 2026-12-20 第 7 条（offGridSpace）：间距 2px 网格入闸门（棘轮）。此前间距只有文档约定，
 * 实测 515 条 padding/margin/gap 声明里 30 条离网（13 条 7/9/11/13 + 17 条 3/5）。
 *
 * Ratchet（棘轮）模式：每类违规数与内嵌 BASELINE 比，**只许少、不许多**——
 * 步3 逐处归位后把基线数字改小（清零后本文件可收紧为硬卡 0）。
 * 新增一处违规 → FAIL 并列出行号；减少 → OK 并提示可下调基线。
 *
 * 用法: node tools/test/tokens.lint.js     （挂 tools/test/run.sh 第 5 段）
 */
'use strict';
const fs = require('fs');
const path = require('path');

const ROOT = path.join(__dirname, '..', '..');

// P7 起只剩**一个**文件：styles.css 整份并进了主题层，全站样式只有这一份源。
// （P5c 那阵要扫两个文件，是因为外观搬家后新家没人管；现在没有第二个家了。）
const FILES = [
  { rel: 'web-next/src/theme/theme.css', label: 'theme' },
];
const SOURCES = FILES.map((f) => ({ ...f, css: fs.readFileSync(path.join(ROOT, f.rel), 'utf8') }));

/* DESIGN.md 规范档位（步2 扩 token 后引用应逐步换成 var，数字档位是最后防线） */
/* typography 八档（2026-12-10 加 18/22）：
   11/12/13/14/15 是 UI 密档（每 1px 一档，用于正文、标签、元信息），
   18/22 是**标题档**——加它们的原因见 DESIGN.md Typography：
   全站最大字号只有 17 时，任何元素之间最多差 2px，视觉上等于没有层级。 */
const FS_OK = new Set([11, 12, 13, 14, 15, 17, 18, 22]);   // typography 八档
const RADIUS_OK = new Set([10, 14, 16]);                   // button/card/player（pill=999/50% 另行豁免）
const DUR_MAX_MS = 180;                                    // 组件规则 6：120–180ms

/* 当前基线（2026-12-09 步3 归位后全部清零 → 硬卡模式：任何新增违规即 FAIL）。 */
const BASELINE = {
  undefinedVar: 0,   // P0 类：var(--x) 无定义（硬卡）
  rawHex: 0,         // 步3 已清零：区外硬编码色一律走 token
  offScaleFont: 0,   // 步3 已清零：字号只许 DESIGN.md 六档
  offScaleRadius: 0, // 步3 已清零：圆角只许 10/14/16/999
  overlongDur: 0,    // 步3 已清零：过渡 >180ms 违规（infinite 循环动画豁免）
  offCurve: 0,       // 2026-12-11 新卡：曲线只许 ease-out（linear 仅进度条），时长只许三档 token
  // 2026-12-20 新卡（棘轮，非硬卡）：离网间距 = padding/margin/gap 里奇数 ≥ 3 的 px 字面量。
  // 现有 30 条先记基线，只许少不许多：改一处少一处就把基线调小，归零后收紧成硬卡 0。
  offGridSpace: 30,
};

const stripComments = (s) => s.replace(/\/\*[\s\S]*?\*\//g, (m) => m.replace(/[^\n]/g, ' '));
// 扁平化：每条记录带上来源文件，报错才能定位到是哪个文件第几行
const lines = [];
for (const s of SOURCES) {
  stripComments(s.css).split('\n').forEach((text, i) => lines.push({ file: s.label, line: i + 1, text }));
}

/* ---- 1) 未定义 token：var(--x) 必须有 --x: 定义（fallback 不算定义） ---- */
const defined = new Set();
for (const { text } of lines) {
  for (const m of text.matchAll(/(--[\w-]+)\s*:/g)) defined.add(m[1]);
}
const undefVar = [];
for (const { file, line, text } of lines) {
  for (const m of text.matchAll(/var\(\s*(--[\w-]+)/g)) {
    if (!defined.has(m[1])) undefVar.push({ where: `${file}:${line}`, tok: m[1], src: text.trim().slice(0, 90) });
  }
}

/* ---- 2) 区外裸 hex：`值: #hex` 形态且该行不是 token 定义行 ---- */
const rawHex = [];
for (const { file, line, text } of lines) {
  if (/--[\w-]+\s*:/.test(text)) continue;            // token 定义行（:root/dark 色板）豁免
  for (const m of text.matchAll(/:\s*(#[0-9a-fA-F]{6}|#[0-9a-fA-F]{3})(?![0-9a-zA-Z])/g)) {
    rawHex.push({ where: `${file}:${line}`, val: m[1], src: text.trim().slice(0, 90) });
  }
}

/* ---- 3) 档外 font-size ----
   ⚠️ 2026-12-10 修：这里原来是 `(\d+)px`，**只认整数**，于是 12.5px / 11.5px / 13.5px
   三处一直活在闸门下面（`tokens.lint` 连续三个月报「档外字号 0」，实际渲染出来是 12.5px）。
   半像素字号是最容易漏的一类：它不像 18px 那样一眼看出档外，肉眼也几乎无感，
   但会让「六档」这个约定变成一句空话，而且跨引擎的 rounding 不一致。
   现在改成 `(\d+(?:\.\d+)?)px` 并按数值比对——12.5 不等于 12，会被判为档外。 */
const offFont = [];
for (const { file, line, text } of lines) {
  for (const m of text.matchAll(/font-size:\s*(\d+(?:\.\d+)?)px/g)) {
    if (!FS_OK.has(Number(m[1]))) offFont.push({ where: `${file}:${line}`, val: m[1] + 'px', src: text.trim().slice(0, 90) });
  }
}

/* ---- 4) 档外 border-radius（999px/50%/0 豁免） ---- */
const offRadius = [];
for (const { file, line, text } of lines) {
  if (!/border-radius\s*:/.test(text)) continue;
  for (const m of text.matchAll(/border-radius\s*:([^;]+)/g)) {
    // 同样支持小数：12.5px 与 999.5px（胶囊用）都得能被判出来，不能只认整数
    for (const n of m[1].matchAll(/(\d+(?:\.\d+)?)px/g)) {
      const v = Number(n[1]);
      if (v !== 0 && v !== 999 && !RADIUS_OK.has(v)) offRadius.push({ where: `${file}:${line}`, val: v + 'px', src: text.trim().slice(0, 90) });
    }
  }
}

/* ---- 5) 超限动效时长（ms 与 s 都换算；只查 transition/animation 声明行） ----
   infinite 循环动画（呼吸灯/脉冲）豁免：规则6 的 120–180ms 针对过渡，不是循环节拍。 */
const overDur = [];
for (const { file, line, text } of lines) {
  if (!/(transition|animation)\s*:/.test(text)) continue;
  if (/\binfinite\b/.test(text)) continue;
  for (const m of text.matchAll(/(\d*\.?\d+)(ms|s)\b/g)) {
    const ms = m[2] === 'ms' ? +m[1] : +m[1] * 1000;
    if (ms > DUR_MAX_MS + 0.001) overDur.push({ where: `${file}:${line}`, val: m[1] + m[2], src: text.trim().slice(0, 90) });
  }
}

/* ---- 6) 过渡曲线与时长（2026-12-11 动效选型：三档时长 + 只用 ease-out） ----
 *
 * 为什么这是闸门而不是"风格建议"：31 处 transition 里原来存在 4 种曲线
 * （不写 = ease、ease、ease-out、linear）加 1 处 ease-in-out。它们不是口味的差别，
 * 是四种不同的物理直觉：
 *   ease      前快后慢、结尾还带一点加速 —— 传达"东西正从外面飞来"；
 *   ease-out  一开始就快、越走越慢 —— 传达"东西已经到了，正在停稳"。
 * 界面里 90% 的过渡属于后者（按钮变色、抽屉滑入、按下回弹）。用 ease 会在收尾时
 * 再"蹭"一下，观感就是"黏"，而这种黏是逐处累积的——单看一处都不明显。
 *
 * `linear` 只允许出现在 width/height 上：那是进度条在匀速前进，套 ease-out 会变成
 * "越走越慢"的假动画（音量条 80ms 与节目进度条 180ms 两处）。
 *
 * 时长必须来自 --dur-fast/base/slow 三档；唯一例外同上（进度条 80ms 落在三档之外，
 * 因为它要的是"几乎立刻跟上"而不是"动画"）。
 */
const CURVES_BAD = new Set(['ease', 'ease-in', 'ease-in-out']);
const DUR_OK_RE = /^var\(--dur-(fast|base|slow)\)$/;
const CURVE_TOK = 'var(--ease-out)';
const offCurve = [];
for (const { file, line, text } of lines) {
  /* 只查 transition，不查 @keyframes 的 animation：关键帧动画的"手感"由各帧的
     transform 值分布决定，曲线只改帧间插值。登录框抖一下（authShake 左右往复）
     天然需要 ease-in-out，套 ease-out 会变成"越抖越慢"；它和按钮变色不是一类东西。 */
  if (!/transition\s*:/.test(text)) continue;
  if (/\binfinite\b/.test(text)) continue;
  const decl = text.match(/transition\s*:\s*([^;}]+)/);
  if (!decl) continue;
  for (const seg of decl[1].split(',')) {
    const toks = seg.trim().split(/\s+/).filter(Boolean);
    if (!toks.length || toks[0] === 'none') continue;
    const prop = toks[0];
    const curve = toks.find((t) => CURVES_BAD.has(t) || t === 'ease-out' || t === CURVE_TOK || t === 'linear');
    const dur = toks.find((t) => DUR_OK_RE.test(t) || /^\d*\.?\d+m?s$/.test(t));
    const isProgress = prop === 'width' || prop === 'height';
    const linearOk = curve === 'linear' && isProgress;
    const bad = [];
    if (!curve) bad.push('缺曲线（浏览器默认 ease）');
    else if (CURVES_BAD.has(curve)) bad.push(`曲线 ${curve}`);
    else if (curve === 'ease-out') bad.push('曲线写了裸 ease-out，应走 var(--ease-out)');
    else if (curve === 'linear' && !isProgress) bad.push('非进度属性用了 linear');
    if (!dur) bad.push('缺时长');
    else if (!DUR_OK_RE.test(dur) && !(isProgress && curve === 'linear')) bad.push(`时长 ${dur} 不走 token`);
    if (bad.length) {
      offCurve.push({ where: `${file}:${line}`, val: bad.join(' / '), src: seg.trim().slice(0, 80) });
    }
  }
}

/* ---- 7) 离网间距：2px 网格（2026-12-20 新卡，棘轮模式） ----
 *
 * 规范 DESIGN.md §Geometry：间距一律落在 2px 网格 —— 偶数在网、1px 仅限视觉微调、
 * 奇数 ≥ 3（3/5/7/9/11/13）离网。为什么值得当闸门：间距的 1px 偏差单看一处谁都看不出，
 * 累积起来就是「哪里都差一点」的松散感；而且「分组靠空白（区块 24 > 行内 14）」这层对比
 * 的前提是同一张网格 —— 一旦 7/9/13 混进来，节奏就散了。
 *
 * 口径（与规范报告 reports/spacing-audit.md 同源，只读 theme.css）：
 *   · 只看 padding / margin 家族 + gap / row-gap / column-gap 的 px 字面量；
 *   · 一条声明里只要有一个奇数 ≥ 3 就记 1 条（`padding: 10px 11px 9px` 记 1 条，不是 2 条）；
 *   · var() / calc() / 百分比 / 0 / 1px / 偶数 / 负号（margin: -8px 走绝对值）都不算。
 * 棘轮：命中数 > BASELINE 即 FAIL（新增离网值）；少于基线提示可下调。 */
const SPACE_PROP = '(?:padding|margin)(?:-(?:top|right|bottom|left|inline|inline-start|inline-end|block))?|row-gap|column-gap|gap';
// 分隔符用零宽后行断言（(?<=[;{])）而不是把它吃掉：同一行里 `gap: 10px; padding: 7px 0;`
// 这种连着写两条的规则，吃掉分号会让第二条匹配不到（实测少算 2 条 → 与报告对不上）。
const SPACE_DECL = new RegExp('(?:^|(?<=[;{]))\\s*(' + SPACE_PROP + ')\\s*:\\s*([^;{}]+);', 'g');
const PX_LITERAL = /(?<![\w.])(\d+(?:\.\d+)?)px/g;
const offSpace = [];
for (const { file, line, text } of lines) {
  for (const d of text.matchAll(SPACE_DECL)) {
    const vals = [...d[2].matchAll(PX_LITERAL)].map((m) => Number(m[1]));
    const bad = vals.filter((v) => v !== 0 && v !== 1 && v % 2 !== 0);
    if (bad.length) {
      offSpace.push({
        where: `${file}:${line}`,
        val: `${d[1]}: ${d[2].trim()} → 离网 ${[...new Set(bad)].join('/')}px`,
        src: text.trim().slice(0, 90),
      });
    }
  }
}

/* ---- 汇总比对 ---- */
const checks = [
  ['undefinedVar', '未定义 var(--x)（P0 硬卡）', undefVar],
  ['rawHex', '区外裸 hex', rawHex],
  ['offScaleFont', '档外 font-size（规范 11/12/13/14/15/17/18/22）', offFont],
  ['offScaleRadius', '档外 border-radius（规范 10/14/16）', offRadius],
  ['overlongDur', '超限动效（>180ms）', overDur],
  ['offCurve', '过渡曲线/时长不合规（只许 ease-out；linear 仅进度条）', offCurve],
  ['offGridSpace', '离网间距（2px 网格外：padding/margin/gap 的奇数≥3，棘轮）', offSpace],
];

console.log('== 词汇表静态闸门（ratchet：每类只许少、不许多）');
let fail = 0;
for (const [key, label, hits] of checks) {
  const base = BASELINE[key];
  const over = hits.length > base;
  if (over) fail = 1;
  console.log(`${over ? 'FAIL' : 'OK  '} ${label}: ${hits.length}（基线 ${base}）${hits.length < base ? '  ← 可下调基线' : ''}`);
  if (over || process.env.TOKENS_LINT_VERBOSE) {
    for (const h of hits.slice(0, 12)) console.log(`       ${h.where}: ${h.val || h.tok}  ${h.src}`);
    if (hits.length > 12) console.log(`       … 其余 ${hits.length - 12} 条`);
  }
}
console.log(fail ? 'TOKENS-LINT: FAIL（新增违规，归位后再提交）' : 'TOKENS-LINT: OK');
process.exit(fail);
