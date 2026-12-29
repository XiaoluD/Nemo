'use strict';

/* ---------- UI 原语（最底层，任何层都能用；不含业务语义） ----------
 *
 * 原先这几样分散在三处，制造了典型的反向依赖：
 *   escapeHtml  挂在 40-playback.js（播放器文件里躺着字符串转义）
 *   toast       挂在 31-sources-ui.js（源界面里躺着全局提示，录制/AI 都得来借）
 *   setOverlay  挂在 40-playback.js（连接中/失败/结束三种状态浮层）
 * 谁用谁就得引用那个"主人"文件，一句话的功能牵出一整条文件依赖。
 * 2026-12-07 统一收到底层：这里只依赖 document，不认识任何业务模块。
 */

const $ = (id) => document.getElementById(id);

/* ---------- 平台判定与快捷键键帽（2026-12-29） ----------
 * Windows 键盘没有 ⌘ / ⇧，系统菜单加速键是 CmdOrCtrl → Ctrl（feat/windows menu.rs）；
 * 旧文案直接写死「⌘F / ⇧⌘P / ⌘,」在 Windows 上是错的。
 * 所有**由脚本生成的**键帽文字（toast / title / 键位表 / tooltip）一律过 kbd()：
 *   kbd('⇧⌘P') → macOS '⇧⌘P'；Windows 'Shift+Ctrl+P'（先 ⇧ 后 ⌘，否则会拼成 Shift+Ctrl+ 乱序）
 * 模板里的静态文案走 CSS 成对类（.k-mac / .k-win，见 theme.css），不引响应式数据。
 * body.win 由 03-bridge.js 按这里的 IS_WIN 挂上，样式层要分端时用 body.win 选择器。 */
const IS_WIN = /Windows/i.test(navigator.userAgent || '');
function kbd(s) {
  return IS_WIN ? String(s).replace(/⇧/g, 'Shift+').replace(/⌘/g, 'Ctrl+') : s;
}

/* ---------- 线性图标表（2026-12-11 图标选型） ----------
 *
 * 原先界面上的"图标"有 21 处是字符：符号字形（★ ✕ ✓ ● ↺ ▶ ⏸ ■ ⇤ ⇥ ✦ ☰ ↻ ✗）与
 * emoji（🎙 📷 🖥 🔗 ⛶ 📺 👥 🔒 ⚠️ ℹ️）。问题不在"好不好看"，而在**不可控**：
 *   - 字形随字体走。同一个 `font-size: 13px`，Mac 上是 SF 般纤细的线条，Windows 上是
 *     彩色 emoji（还不吃 color）或 → 这种全角箭头，字重/基线/宽度三者都不同。
 *   - 字号不能当尺寸用。13px 字里的 ✕ 实际笔画只有 1px 出头，和旁边 1px 的按钮边框
 *     一样粗，看着像随手打的字而不是控件。
 *   - 有 5 处 emoji 带 U+FE0F（变体选择符），少一个字符就退化成黑白字形，另一端不显。
 * SVG 的三个属性（24 网格 / 1.8 描边 / currentColor）让尺寸与颜色重新回到 CSS 手里。
 *
 * 为什么 1.8 而不是 2：2px 描边在 16px 图标上占 12.5% 边长，圆角处容易糊成实心；
 * 1.8 在 2x 屏上取整到 2 个物理像素，浅色底上更接近 macOS 原生控件的观感。
 * 为什么全部 round：1.8px 下的 90° 尖角会比旁边 1px 的边框显得更"硬"。
 * 为什么 fill 一律 none：线性图标混入实心块，两套视觉重量会互相拉扯；只有
 * starFill（已收藏）与 stop（停止共享，需要"按下去了"的实心感）例外。
 *
 * 用 `icon('close')` 生成字符串，`el.innerHTML = icon('close')` 落进 DOM。
 * 文字与图标并排时不要把图标塞进 textContent 里——那正是要清掉的做法。
 */
const ICON_PATHS = {
  menu: '<path d="M3.5 7h17M3.5 12h17M3.5 17h17"/>',
  close: '<path d="M6.5 6.5l11 11M17.5 6.5l-11 11"/>',
  /* 列表密度那两个图标（rowsLoose / rowsTight）随侧栏行头那组按钮一起删了（2026-12-12 十四改）：
     用户要求「去掉宽松和紧凑列表图标」。密度本身没删 —— 它还在 设置 → 外观 里，
     body.compact 那一套行高规则也没动。 */
  check: '<path d="m5 12.5 4.4 4.4L19 6.6"/>',
  /* 播放 / 暂停改成**实心**字形（2026-12-12 六改）：控制条按标准播放器重做，
     20px 下 1.8 描边的两条细线会糊成一团，实心块才是播放器该有的样子
     （YouTube / IINA / QuickTime 的传输键都是实心）。
     单条 path 上写 fill 会覆盖 <svg fill="none">，所以这两个不需要另外的包装。 */
  play: '<path d="M8.4 5.4 19 12 8.4 18.6z" fill="currentColor" stroke="currentColor" stroke-width="1.4" stroke-linejoin="round"/>',
  pause: '<rect x="7" y="5" width="3.8" height="14" rx="1.7" fill="currentColor" stroke="none"/><rect x="13.2" y="5" width="3.8" height="14" rx="1.7" fill="currentColor" stroke="none"/>',
  stop: '<rect x="7" y="7" width="10" height="10" rx="1.5" fill="currentColor" stroke="none"/>',
  mic: '<rect x="9.25" y="2.75" width="5.5" height="10.5" rx="2.75"/><path d="M5.5 11.25a6.5 6.5 0 0 0 13 0M12 17.75V21M9 21h6"/>',
  cam: '<rect x="2.75" y="6.75" width="12.5" height="10.5" rx="2.25"/><path d="m15.25 11.25 5.5-3.25v8l-5.5-3.25z"/>',
  screen: '<rect x="2.75" y="4.25" width="18.5" height="12.5" rx="2"/><path d="M9 20.5h6M12 16.75V20.5"/>',
  monitor: '<rect x="2.75" y="4.25" width="18.5" height="12.5" rx="2"/><path d="M9 20.5h6M12 16.75V20.5"/>',
  link: '<path d="M10.2 13.8a4.2 4.2 0 0 0 6 0l2.6-2.6a4.25 4.25 0 0 0-6-6L11.4 6.6"/><path d="M13.8 10.2a4.2 4.2 0 0 0-6 0l-2.6 2.6a4.25 4.25 0 0 0 6 6l1.4-1.4"/>',
  fullscreen: '<path d="M4.25 9V5.5A1.25 1.25 0 0 1 5.5 4.25H9M15 4.25h3.5A1.25 1.25 0 0 1 19.75 5.5V9M19.75 15v3.5a1.25 1.25 0 0 1-1.25 1.25H15M9 19.75H5.5A1.25 1.25 0 0 1 4.25 18.5V15"/>',
  collapse: '<path d="M13.5 6 8 12l5.5 6"/><path d="M6.25 6v12"/>',
  expand: '<path d="M10.5 6 16 12l-5.5 6"/><path d="M17.75 6v12"/>',
  cast: '<path d="M6 18.75H4.75A1.25 1.25 0 0 1 3.5 17.5v-10A1.25 1.25 0 0 1 4.75 6.25h14.5a1.25 1.25 0 0 1 1.25 1.25v10a1.25 1.25 0 0 1-1.25 1.25H18"/><path d="m12 13.5 4.25 5.25h-8.5z"/>',
  retry: '<path d="M19.75 12a7.75 7.75 0 1 1-2.55-5.75"/><path d="M19.75 4.5v5.25H14.5"/>',
  sparkle: '<path d="M12 3.5c.7 3.9 2.6 5.8 6.5 6.5-3.9.7-5.8 2.6-6.5 6.5-.7-3.9-2.6-5.8-6.5-6.5 3.9-.7 5.8-2.6 6.5-6.5z"/><path d="M17.5 16.5c.3 1.7 1.1 2.5 2.75 2.75-1.65.35-2.45 1.15-2.75 2.75-.3-1.6-1.1-2.4-2.75-2.75 1.65-.25 2.45-1.05 2.75-2.75z"/>',
  /* star / history / calGrid 是侧栏那三个快捷图标（2026-12-12 第三版重画）。
     上一版（今天早些时候）只是把旧路径放大了 3px，用户仍嫌「丑」—— 真正的问题不在尺寸，
     在**几何**：旧星形的内半径只有外半径的 0.43，五条臂显得细而长，20px 下像随手画的记号。
     这一版按标准五角星的内外比重算（外 8.8 / 内 4.2 = 0.477，比经典的 0.382 更饱满），
     十个顶点是绕 (12,12.3) 每 36° 交替算出来的，不是手调。
     clock → history：语义更准（「最近观看」要的是回拨，不是一个走得正欢的钟），
     回拨弧沿用 Lucide 的成熟写法（缺口留在左上，箭头指回起点）。
     calGrid 是新加的「节目指南」入口，日历外形 + 两行条纹 = 节目表，不跟 list/grid 撞形状。 */
  star: '<path d="M12 3.5 14.47 8.9 20.37 9.58 15.99 13.6 17.17 19.42 12 16.5 6.83 19.42 8.01 13.6 3.63 9.58 9.53 8.9z"/>',
  /* heart（2026-12-17 用户定）：「最左边栏的收藏图标改为爱心」—— 侧栏快捷项与图标轨共用这一颗。
     单段闭合心形（Lucide heart 的成熟写法，底尖落在 (12,21) 附近），1.8 描边下 20px 仍清晰。 */
  heart: '<path d="M19 14c1.49-1.46 3-3.21 3-5.5A5.5 5.5 0 0 0 16.5 3c-1.76 0-3 .5-4.5 2-1.5-1.5-2.74-2-4.5-2A5.5 5.5 0 0 0 2 8.5c0 2.3 1.5 4.05 3 5.5l7 7Z"/>',
  /* pin（2026-12-17 用户定）：中间栏头顶那颗键（原 panel「收起侧栏」）换成图钉。
     针尖朝下（Lucide pin）：<path> 针脚 + 闭合钉身；选中态（.on）用品牌色 + 淡底标出「已钉住」。 */
  pin: '<path d="M12 17v5"/><path d="M9 10.76a2 2 0 0 1-1.11 1.79l-1.78.9A2 2 0 0 0 5 15.24V16a1 1 0 0 0 1 1h12a1 1 0 0 0 1-1v-.76a2 2 0 0 0-1.11-1.79l-1.78-.9A2 2 0 0 1 15 10.76V7a1 1 0 0 1 1-1 2 2 0 0 0 0-4H8a2 2 0 0 0 0 4 1 1 0 0 1 1 1z"/>',
  history: '<path d="M3 12a9 9 0 1 0 9-9 9.75 9.75 0 0 0-6.74 2.74L3 8"/><path d="M3 3v5h5"/><path d="M12 7v5l4 2"/>',
  calGrid: '<rect x="3.4" y="5.2" width="17.2" height="15.4" rx="2.6"/><path d="M3.4 10h17.2"/><path d="M8.2 3.2v3.4M15.8 3.2v3.4"/><path d="M7.8 14.2h3.2M7.8 17.6h7.4"/>',
  clock: '<circle cx="12" cy="12" r="8.6"/><path d="M12 7.2V12l3.55 2.1"/>',
  /* list / grid 是侧栏右上那两个视图切换（2026-12-12 重画）。旧 list 用 `h.01` 画点，
     实际渲染是三个 1.8px 的毛刺；改成 r=1.05 的实心圆，和 grid 的圆角方块才有对得上
     的「图形感」。两者都铺到 21px 左右的外沿，切换时不跳大小。 */
  list: '<path d="M9.25 6.75h10.5M9.25 12h10.5M9.25 17.25h10.5"/><circle cx="4.75" cy="6.75" r="1.05" fill="currentColor" stroke="none"/><circle cx="4.75" cy="12" r="1.05" fill="currentColor" stroke="none"/><circle cx="4.75" cy="17.25" r="1.05" fill="currentColor" stroke="none"/>',
  grid: '<rect x="3.6" y="3.6" width="7.4" height="7.4" rx="2.2"/><rect x="13" y="3.6" width="7.4" height="7.4" rx="2.2"/><rect x="3.6" y="13" width="7.4" height="7.4" rx="2.2"/><rect x="13" y="13" width="7.4" height="7.4" rx="2.2"/>',
  chevD: '<path d="M6.75 9.75 12 15l5.25-5.25"/>',
  /* 侧栏开关（2026-12-11 八改）：一块面板 + 一条竖分割线 = 「面板左边那一列」。
     用户从六稿里选了这一稿（B），替掉原来的 `collapse`（人字 + 竖条）——
     后者在 17px 下读起来像播放器的「后退」，不像「侧栏」。
     **收起态的 #railExpand 用同一枚**：两颗键永不同时出现，不需要靠图形区分状态，
     另画一个「反向人字」只会让人以为是两个不同的按钮。
     ⚠️ 别删 `collapse` / `expand`：80-watch.js 的小窗折叠键在用（14px）。 */
  panel: '<rect x="3.2" y="4.6" width="17.6" height="14.8" rx="2.6"/><path d="M9.2 4.8v14.4"/>',
  /* 外观切换（2026-12-11 八改顺带挪位）：侧栏**右上**那枚「浅色 / 深色」键用。
     sun = 实心圆盘 + 八条短射线（射线长 2.2，1.8 描边在 17px 下不会糊成毛刺）；
     moon = 单段闭合月牙（Lucide 的成熟写法：两个圆弧共起点，缺口朝右上）。
     两者都是**轮廓**不是实心块 —— 这个键是「状态开关」不是传输键，
     跟控制条上那对实心播放/暂停刻意不同族。 */
  sun: '<circle cx="12" cy="12" r="4.1"/><path d="M12 2.9v2.2M12 18.9v2.2M2.9 12h2.2M18.9 12h2.2M5.55 5.55l1.56 1.56M16.89 16.89l1.56 1.56M18.45 5.55l-1.56 1.56M7.11 16.89l-1.56 1.56"/>',
  moon: '<path d="M12 3a6 6 0 0 0 9 9 9 9 0 1 1-9-9z"/>',
  /* 齿轮 / 机器人（2026-12-12 十改从内联 svg 收进这张表）：这两枚原来各在
     Sidebar.vue 与 TopBar.vue 里内联一份，搬家时正好统一 —— 同一张表才不会
     「改一处的描边、另一处还是旧的」。路径逐字照搬原地，视觉零变化。
     bot 的两颗眼睛是**实心横胶囊**（不是圆点）：17px 下圆点会跟列表项圆点、
     录制红点撞形；横胶囊读起来才是一双眼睛。这是用户从四稿里挑的那版（B 芯片）。 */
  gear: '<circle cx="12" cy="12" r="3"/><path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 1 1-4 0v-.09a1.65 1.65 0 0 0-1-1.51 1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 1 1 0-4h.09a1.65 1.65 0 0 0 1.51-1 1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33h.08a1.65 1.65 0 0 0 1-1.51V3a2 2 0 1 1 4 0v.09a1.65 1.65 0 0 0 1 1.51h.08a1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82v.08a1.65 1.65 0 0 0 1.51 1H21a2 2 0 1 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1z"/>',
  bot: '<path d="M12 7V4.2"/><path d="M9.6 4.2h4.8"/><rect x="3.8" y="7" width="16.4" height="12.6" rx="3"/><rect x="7" y="11" width="3.2" height="2.6" rx="1.3" fill="currentColor" stroke="none"/><rect x="13.8" y="11" width="3.2" height="2.6" rx="1.3" fill="currentColor" stroke="none"/><path d="M10.2 16.2h3.6"/><path d="M2.2 11.4v3.8"/><path d="M21.8 11.4v3.8"/>',
  /* AI 节目管家（2026-12-13 十七改：用户从 50 个变体里挑的第 07 号「撑满大星」）。
     上一版是「AI」两个字母（十四改）。为什么换：字母虽然语义直白，但塞进 36×36 的方键后
     横向被拉满、笔画粗细不均，和左右两侧那批 1.8 描边的图标不是一套观感；星芒是现在最通行的
     AI / 生成标记，与侧栏其他图标同族。
     构造：一颗 r 8.9、腰点 0.28 的四角凹星（左尖 1.4、右尖 19.2、上下 3.7 / 21.5），
     右上角配一颗 r 2.2 的小星当配重。两星之间不接触（大星最右 19.2 在垂直中线，小星在 2.0–6.4 上方）。
     ⚠️ 大星半径不能再往上加：r 9.0 时左尖只剩 1.3，扣掉 1.8 描边的一半（0.9）就贴着边了，
     18px 下看起来像被裁掉一角。要更大只能整体缩小描边或换网格。
     ⚠️ 仍是 path、不用 <text>：SVG 文字吃字体与字号，18px 下 Chrome 与 WKWebView 会差半像素
     （字体栈里 -apple-system 还不一定命中 SF），path 是几何、两边逐像素相同。
     50 个候选的完整清单在 docs/audit/ai-icon-50.html，路径表在 docs/audit/ai-icon-50.json。 */
  ai: '<path d="M10.3 3.7Q12.79 10.11 19.2 12.6Q12.79 15.09 10.3 21.5Q7.81 15.09 1.4 12.6Q7.81 10.11 10.3 3.7Z"/><path d="M19.6 2Q20.26 3.54 21.8 4.2Q20.26 4.86 19.6 6.4Q18.94 4.86 17.4 4.2Q18.94 3.54 19.6 2Z"/>',
  /* 提醒（2026-12-12 十改）：侧栏头顶第三颗键，点开是「预约 + 录制任务」。
     铃铛用 Lucide 的成熟轮廓：罩子一段 + 底下小弧（表示铃舌），不用圆点 ——
     17px 下圆点会跟「有未读」的红点撞形，反而分不清哪个是图标哪个是徽标。 */
  bell: '<path d="M18 8.4a6 6 0 0 0-12 0c0 6.6-2.6 8.4-2.6 8.4h17.2S18 15 18 8.4"/><path d="M13.7 20.4a2 2 0 0 1-3.4 0"/>',
  /* 频道更新（行头那颗 24px 小键）：环形箭头。与「重新加载」区分开 —— 它只更新
     下面这个列表的源，不重载应用。 */
  refresh: '<path d="M21 12a9 9 0 1 1-2.64-6.36"/><path d="M21 3v6h-6"/>',
  /* 搜索（侧栏里的放大镜，15px）：顶栏那枚是内联 svg，搬进侧栏后走这张表，
     两边就不会各画一份、粗细不一致。 */
  search: '<circle cx="11" cy="11" r="7"/><path d="m20 20-3.6-3.6"/>',
  starFill: '<path d="M12 3.6 14.17 9.21 20.18 9.54 15.52 13.34 17.06 19.15 12 15.9 6.94 19.15 8.48 13.34 3.82 9.54 9.83 9.21z" fill="currentColor"/>',
  users: '<circle cx="9.25" cy="8.25" r="3.4"/><path d="M3.5 19a5.75 5.75 0 0 1 11.5 0"/><path d="M16.25 5.4a3.1 3.1 0 0 1 0 5.7M17.75 14.6a5.4 5.4 0 0 1 3 4.4"/>',
  lock: '<rect x="4.75" y="10.25" width="14.5" height="9.5" rx="2.25"/><path d="M8.5 10.25V7.75a3.5 3.5 0 0 1 7 0v2.5"/>',
  warn: '<path d="M12 4.25 20.75 19.5H3.25z"/><path d="M12 9.75v4.5"/><circle cx="12" cy="16.9" r=".9" fill="currentColor" stroke="none"/>',
  info: '<circle cx="12" cy="12" r="8.25"/><path d="M12 11.25V16"/><circle cx="12" cy="8.2" r=".9" fill="currentColor" stroke="none"/>'
};

/* icon(name, size)：size 缺省 16（=文字 13px 时的视觉平衡值）。
 * title 传了就带 <title>，用于"图标是唯一标签"的按钮（可访问名不落空）。 */
function icon(name, size, title) {
  const d = ICON_PATHS[name];
  if (!d) { console.warn('[icon] 未知图标：' + name); return ''; }
  const s = size || 16;
  return '<svg class="ico" width="' + s + '" height="' + s + '" viewBox="0 0 24 24" fill="none"'
    + ' stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"'
    + ' aria-hidden="' + (title ? 'false' : 'true') + '" focusable="false">'
    + (title ? '<title>' + escapeHtml(title) + '</title>' : '') + d + '</svg>';
}

/* HTML 转义：清单里的频道名可能带 & < > " '，直接拼 innerHTML 会破坏结构 */
function escapeHtml(s) {
  return String(s).replace(/[&<>"']/g, (m) => ({
    '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;'
  }[m]));
}

/* esc 是 escapeHtml 的「空值安全」快捷版：录制/预约两张列表里有大量可能为 null 的字段，
 * 两边都在用，所以放底层（原先定义在 60-rec-book.js，谁用谁就得引用录制模块） */
function esc(s) { return escapeHtml(String(s == null ? '' : s)); }

/* 轻提示：右下角浮出，4 秒淡出 */
function toast(text) {
  let el = document.getElementById('toast');
  if (!el) {
    el = document.createElement('div');
    el.id = 'toast';
    el.className = 'toast';
    document.body.appendChild(el);
  }
  el.textContent = text;
  el.classList.add('on');
  clearTimeout(el._t);
  el._t = setTimeout(() => el.classList.remove('on'), 4000);
}

/* 界面决策留痕。"屏幕上最后显示的是什么"过去只能靠截图倒推；覆盖层文字不更新时无法
   区分「分支没走到」还是「走到了但没画出来」。播放失败、覆盖层切换、中继自愈这些分支
   各写一行，日后只看 tick.log 就能还原界面路径。走 ktLog（→ bus.log → jslog），
   不直接碰原生桥，避免 00-core ↔ 03-bridge 成环。 */
function uilog(msg) { ktLog('[ui] ' + msg); }

/* ---------- 快捷键：单一数据源（2026-12-15） ----------
 * 影院模式四个方案（底栏 ? 浮层 / 控件 tooltip / 首启提示 / 空状态说明书）
 * 和 handleShortcut() 的键位必须一致，否则「说明写 R、实际按 R 没反应」。
 * 放在最底层 core：任何模块都能读，且这里不认识业务。键位改动只动这一处 +
 * handleShortcut 的 switch（那里是真值来源，本表是它的展示投影）。
 * 每条经过真机自检 21 条全绿（见 tools/cinema-prototype-1to4.html 附录）。 */
const KT_SHORTCUTS = [
  { group: '播放', keys: [
    ['暂停 / 继续', '空格'], ['音量 − / +', '← →'], ['静音', 'M'],
    ['全屏', 'F'], ['重试', 'R']
  ]},
  { group: '频道', keys: [
    ['上 / 下一台', '↑ ↓'], ['数字跳台', '1-9'], ['节目单', 'E'], ['搜索频道', kbd('⌘F')]
  ]},
  { group: '窗口', keys: [['画中画', kbd('⇧⌘P')]] }
];
/* 空状态说明书只放「找台 + 重试」4 个核心键，其余空态下无意义或属进阶 */
const KT_EMPTY_KEYS = [
  ['1 2 3', '数字跳台'], ['↑ ↓', '换台'], ['E', '节目单'], ['R', '重试']
];

/* 播放区状态浮层：title 为空即隐藏。bad=true 用红色失败样式。
 * keys=true 时在底部追加「空状态说明书」键位行（方案④ + 切台空画面共用）。 */
function setOverlay(title, sub, bad, link, keys) {
  const ov = $('overlay');
  const chip = $('screenChip');
  if (chip) chip.hidden = !!title;   // 有浮层（空状态/连接中/失败）时画面角标让位
  if (!title) {
    ov.classList.add('hide');
    return;
  }
  ov.classList.remove('hide');
  ov.classList.toggle('bad', !!bad);
  ov.innerHTML = '';

  const t = document.createElement('div');
  t.className = 'ov-title';
  t.textContent = title;

  const s = document.createElement('div');
  s.className = 'ov-sub';
  s.textContent = sub || '';

  ov.append(t, s);
  if (link) {
    const a = document.createElement('a');
    a.href = link.href;
    a.textContent = link.text;
    a.className = 'ov-link';
    ov.append(a);
  }
  if (keys) {
    const box = document.createElement('div');
    box.className = 'ov-keys';
    KT_EMPTY_KEYS.forEach(([k, label]) => {
      const item = document.createElement('span');
      const cap = document.createElement('kbd');
      cap.textContent = k;
      item.append(cap, document.createTextNode(' ' + label));
      box.append(item);
    });
    const hint = document.createElement('div');
    hint.className = 'ov-keys-hint';
    hint.textContent = '更多快捷键：点底栏 ? 或按 ? 查看';
    ov.append(box, hint);
  }
}

/* 抽屉通用关闭（录制/预约/AI/一起看/节目单六个抽屉同构）
 * 这里只做「收抽屉 + emit ui:drawerClosed」这一件纯 DOM 事，
 * 不碰播放器——否则 core 就得反过来借上层的 mpvCall。
 * （原「恢复画面覆盖层」的 10-mpv-pip 订阅已随层级翻转退役。） */
function closeDrawer(id) {
  const el = $(id);
  if (el) el.hidden = true;
  /* SET-VIEW（2026-12-16）：设置是视图不是窗口（body.settings-view 唯一开关，见 17-settings-ui
     与 theme.css）。Esc / hideAllDrawers 走的是这里、不经过 setSettingsOpen，所以复位这一步
     必须跟着 closeDrawer 一起做 —— 纯 DOM 两行放 core，不订阅 EV.drawerClosed：那条事件
     已无订阅者（drawer-probe 守着「ui:drawerClosed 订阅者 = 0」），也不让 core 反过来
     调上层的同步函数。 */
  if (id === 'settingsScrim') {
    if (document.body && document.body.classList) document.body.classList.remove('settings-view');
    const sb = $('settingsBtn');
    if (sb) sb.setAttribute('aria-pressed', 'false');
    const live = $('railLive');
    if (live) live.hidden = true;
  }
  /* GUIDE-VIEW（2026-12-16）：节目指南同样是主界面视图（body.guide-view 唯一开关，见 85 的
     egApplyView 与 theme.css）。Esc / hideAllDrawers / 切台互斥都走这里，不经过 openEpgGrid /
     openGuide，所以摘类名这一步必须跟 closeDrawer 走。 */
  if (id === 'epgGridScrim') {
    if (document.body && document.body.classList) document.body.classList.remove('guide-view');
    const gb = document.querySelector('#rail [data-guide]');
    if (gb) gb.setAttribute('aria-pressed', 'false');
  }
  /* TASK-VIEW / WATCH-VIEW（2026-12-17）：我的任务与一起看和设置 / 指南同构，是停靠在内容区
     的视图。Esc / hideAllDrawers / 视图互斥 / 返回播放都走 closeDrawer，摘类名必须跟着做。 */
  if (id === 'notifyScrim' || id === 'watchScrim') {
    if (document.body && document.body.classList) document.body.classList.remove(id === 'notifyScrim' ? 'notify-view' : 'watch-view');
  }
  bus.emit(EV.drawerClosed, id);
}

/* 五个抽屉的唯一清单：全关、Escape 关最上层、控制条常驻判断都从这里取，
 * 新增抽屉只改这一处（契约 docs/ui-contract.md §1）。
 * 2026-12-12 十改：`recScrim` + `bookScrim` 合并成 `notifyScrim`（提醒面板内部分段）。
 * ⚠️ 合并的是**外壳**不是内容：预约列表与录制任务各自的 id（#bookList / #recList /
 * #ruleChannel / #bookGantt …）一个都没动，旧代码照旧按 id 取值。 */
const DRAWER_IDS = ['notifyScrim', 'aiScrim', 'watchScrim', 'epgGridScrim', 'settingsScrim'];

/* 提醒浮层当前「要看哪一段」（'book' | 'rec'）。2026-12-13 十五改前它是**分段切换**
 * （一次只显示一段），现在两段清单一屏内上下摞着，这个值只剩一个用途：
 * 菜单/快捷键点名要看录制时，把那段滚进视野。
 */
let notifyPane = 'book';

function setNotifyPane(pane) {
  const next = pane === 'rec' ? 'rec' : 'book';
  notifyPane = next;
  const sc = $('notifyScrim');
  if (!sc) return;
  /* 两段都在（data-nsec），不再翻 hidden —— 「列出预约和录制清单就好」的意思是
     一次看全，不是让用户在两个分段之间来回点。block:'nearest' 保证已经在视野里时
     不发生任何滚动（否则每次点铃铛面板都会自己跳一下）。 */
  const sec = sc.querySelector('[data-nsec="' + next + '"]');
  if (sec && sec.scrollIntoView) sec.scrollIntoView({ block: 'nearest' });
}

/* 浮层定位：贴着铃铛右侧弹出（尺寸恒定，见 theme.css 的 `#notifyScrim .settings-notify`）。
 * 为什么不能纯 CSS：铃铛的 x 取决于可拖宽的 `--rail-w`，y 取决于侧栏头顶那一行的实际
 * 排版；写死 top 会在「收起侧栏」「窄窗口」「拖宽侧栏」三种状态下各错一个方向。
 * CSS 里那两个值是兜底，这里算成功就覆写；算不出来也只是差几像素，不会不显示。 */
function placeNotifyPopup() {
  const sc = $('notifyScrim');
  const btn = $('notifyBtn');
  if (!sc || !btn) return;
  const pop = sc.querySelector('.settings-notify');
  if (!pop) return;
  /* TASK-VIEW（2026-12-17）：视图态下面板由 CSS 铺满内容区（position:static），浮层坐标
     没有意义 —— 顺手撤掉上次浮层态留下的 inline left/top，避免退出视图后残留脏值。 */
  if (document.body && document.body.classList && document.body.classList.contains('notify-view')) {
    pop.style.left = ''; pop.style.top = '';
    return;
  }
  const pad = 10;
  const r = btn.getBoundingClientRect();
  const w = pop.offsetWidth || 400;
  const h = pop.offsetHeight || 600;
  /* 侧栏收起时 .rail 是 display:none，铃铛的 rect 全是 0 —— 那种情况下没有「挨着图标」
     可言（图标不在屏幕上），退到左上角贴着顶栏下沿，与展开后的位置差不了多少。 */
  let left = r.width ? Math.round(r.right + pad) : pad;
  let top = r.width ? Math.round(r.top - 8) : 56;
  left = Math.max(pad, Math.min(left, window.innerWidth - w - pad));
  top = Math.max(pad, Math.min(top, window.innerHeight - h - pad));
  pop.style.left = left + 'px';
  pop.style.top = top + 'px';
}

/* 诊断出口。低层文件要写日志，但只有 03-bridge 认识原生桥 —— 直接引用会形成
   00-core ↔ 03-bridge 的环（layers.test.js 守这条）。走总线的 log：
   能力由 03-bridge 用 bus.setLogger 递下来，这里零依赖。网页版没注入时退到 console。 */
function ktLog(msg) {
  try {
    if (typeof bus !== 'undefined' && bus && typeof bus.log === 'function') { bus.log(msg); return; }
  } catch (e) { /* 落到 console */ }
  try { if (typeof console !== 'undefined') console.warn('[Nemo] ' + msg); } catch (e) {}
}

/* 谁把它打开的（2026-12-12 十九改）。
 * 背景：用户报「打开应用就自己弹出提醒框，点 × 也关不掉」，但网页端复现不出来
 * （启动时 hidden 为真、display 为 none、点 × 能关）。这类「只在真机出现」的问题
 * 不能靠猜 —— 让它自己交代：每次打开记一行「有没有用户手势 + 调用栈」，
 * 经 bus.log → jslog 落到 ~/Library/Application Support/Nemo/tick.log。
 * 正常路径（点铃铛 / 菜单 / ⇧⌘T）act 都是 true，只有「没人碰就开了」才是 false。 */
function recordNotifyOpen(pane) {
  try {
    const ua = navigator.userActivation;
    const act = !!(ua && ua.isActive);
    const stack = String((new Error().stack) || '')
      .split('\n').slice(1, 5).map((s) => s.trim().replace(/\s*\(?[^()]*\/([\w.-]+:\d+:\d+)\)?$/, ' @$1')).join(' <- ');
    ktLog('notify-open pane=' + (pane || '-') + ' act=' + act
      + ' rs=' + document.readyState + ' ' + stack);
  } catch (e) { /* 诊断失败不许影响开面板 */ }
}

/* 打开提醒浮层。**唯一的入口**：侧栏铃铛、⇧⌘T、菜单「预约 / 录制」。
 * 不传 pane 就停在默认那段（铃铛的行为）；传了就是明确的「我要看这一段」。 */
function openNotifyDrawer(pane) {
  const sc = $('notifyScrim');
  if (!sc) return;
  recordNotifyOpen(pane);
  /* TASK-VIEW（2026-12-17）：任务面板是主界面的一个停靠视图（body.notify-view 唯一开关，
     见 theme.css TASK-VIEW 段）。视图互斥：开它先收起设置 / 节目指南 / 一起看。 */
  ['settingsScrim', 'epgGridScrim', 'watchScrim'].forEach(function (id) {
    const o = $(id);
    if (o && !o.hidden) closeDrawer(id);
  });
  sc.hidden = false;
  document.body.classList.add('notify-view');   // 轨道高亮由 19-railbar 的 body class 观察者自动重算
  // 先定位再滚动：位置没定下来时 scrollIntoView 算的视口是错的（视图态下 placeNotifyPopup 自行跳过）
  placeNotifyPopup();
  setNotifyPane(pane || notifyPane);
  refreshNotifyBadge();
  // 两个列表各自订阅这个事件重画自己那段（渲染函数在 60-rec / 62-book，core 够不到）。
  bus.emit(EV.notifyOpened, notifyPane);
}
function closeNotifyDrawer() {
  closeDrawer('notifyScrim');
}

/* 铃铛红点：**两个功能域各报一个数**，由这里合成。
 * 为什么放 core 而不是某一侧：录制数只有 60-rec 知道（要问原生桥），
 * 预约数只有 62-book 知道（读 localStorage）。谁独占这个节点，另一方就得反过来依赖它。
 * 分工：它们只写自己那一格，再调这里重画 —— 「数字怎么变成徽标」只有一份实现。 */
const notifyCount = { rec: 0, book: 0 };
function refreshNotifyBadge() {
  const n = notifyCount.rec + notifyCount.book;
  /* 两个落点同一份数：侧栏铃铛上的红标（总数）与提醒面板两个分段上的小数字（各段）。
   * 面板里的分段数字只显示「那一段有几条待处理」——把总数抄两遍就是谎报。 */
  const el = $('notifyBadge');
  if (el) {
    el.hidden = !n;
    el.textContent = n > 9 ? '9+' : String(n);
  }
  document.querySelectorAll('[data-ncnt]').forEach((s) => {
    const v = notifyCount[s.dataset.ncnt] || 0;
    s.hidden = !v;
    s.textContent = v > 9 ? '9+' : String(v);
  });
  const btn = $('notifyBtn');
  if (btn) btn.setAttribute('aria-label', n ? '提醒：' + n + ' 个待处理' : '提醒：预约与录制任务');
}

function anyDrawerOpen() {
  return DRAWER_IDS.some((id) => { const el = $(id); return el && !el.hidden; });
}

/* Escape 关最上层抽屉（通用播放器/设置面板惯例）：抽屉开着时先关抽屉，
 * 再轮到退全屏。原先 Escape 只会退全屏、一起看抽屉只能点 X 关——灰屏事故诱因之一。 */
function closeTopDrawer() {
  for (const id of DRAWER_IDS) {
    const el = $(id);
    if (el && !el.hidden) { closeDrawer(id); return true; }
  }
  return false;
}

/* 关掉全部抽屉：订阅/预约/录制/AI/节目单五个抽屉同构，原先散在 60-rec-book.js，
 * 而 80-watch、85-epggrid 只想关自己的那一个，用不到这个批处理；
 * 真正需要「全关」的是预约到点切台（62-book），放底层谁都能用。 */
function hideAllDrawers() {
  // 契约 docs/ui-contract.md §1：**每个** settings-scrim 抽屉都必须在 DRAWER_IDS 里，
  // 漏加的症状是「预约到点自动切台后，那个抽屉还挂在画面上」。
  DRAWER_IDS.forEach(closeDrawer);
}

const state = {
  sources: [],               // 写归属：源域（20-pwa-boot 初始化、30-sources-domain 增删）
  activeSource: null,        // 写归属：播放域（playChannel）；源域只读
  // 频道视图：跨源聚合 + 分类
  aggregated: [],            // 写归属：源域（loadAllSources）
  customCats: new Set(),     // 写归属：源域；renderGroups 排序时优先
  activeCat: '央视频',        // 写归属：源域（分类切换）；进入程序默认央视频组
  current: null,             // 写归属：播放域（playChannel）；其余模块只读
  prevVol: 100,              // 写归属：音量域（静音前音量）
  tlsDowngrade: null,        // 写归属：播放域（10-mpv-pip：HTTPS 握手失败后记下原地址，防来回跳）
  yspRetried: null,          // 写归属：播放域（每次播放动作给中继线路一次自动重连额度）
  // 清单头元数据（EPG 地址、回看模板）
  playlistMeta: { tvgUrl: '', catchup: '', catchupSource: '' },   // 写归属：源域
  epgUrls: [],      // 所有启用源清单头的 x-tvg-url 去重集合（loadEpg 合并全部）
  epg: null,        // 写归属：源域（loadEpg）；{ map, fetchedAt, from }
  favs: [],         // 写归属：源域；['分组::频道名']
  history: [],       // 写归属：源域；[{cat,name,url,ts}] 最近观看，最新在前
  visibleRows: []    // 写归属：源域；频道列表当前渲染出的行（供键盘导航定位）
};

/* 状态写入口（P1 解耦，2026-12-07）
   此前任何文件都能直接 `state.xxx = ...`：`aggregated` 被 9 个文件读写、
   `current` 被 8 个文件读写，改一次结构没人能判断影响面。
   现在业务字段的写入统一走 stateW.<字段>(v)，字段归属写在上面的注释里；
   读取仍可直接用 state.xxx——读点太多且无收益，不强制。
   句柄类字段（hls/timer）是播放器私有的，不走写入口。 */
const stateW = Object.fromEntries(
  Object.keys(state).map((k) => [k, (v) => { state[k] = v; }])
);

let aggLoaded = false;

