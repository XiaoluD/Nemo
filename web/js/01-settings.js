'use strict';
/* ---------- 全局设置：localStorage 持久化 + 广播 ----------
 *
 * 2026-12-08 从 00-core.js（667 行、58 个顶层声明、7 类职责）按「谁在用」拆出。
 * 分组依据是组间引用关系，不是行数：
 *   core-ui (state/UI原语) ← settings ← channels ← bridge ← playurl ← sources
 * 组间共 6 条边、0 对双向，拆完文件级仍是 DAG。
 *
 * ⚠️ 加载顺序看 web/index.html，不以文件名的数字为准：
 *   00-store → 05-bus → 00-core → 01-settings → 02-channels → 03-bridge → 04-playurl → 06-sources
 * 全局设置：localStorage 持久化 + 广播 这一层只依赖它前面的那些。
 */
/* ---------- 全局设置（localStorage 持久化，最底层） ----------
 *
 * 设置项被所有层读：播放器读 hwdec / hq，源域读 resume / favOnly，
 * 界面读 theme / density。原先是定义在 20-pwa-boot.js 里的，于是
 * 源域、源界面、播放器全都要反过来引用启动文件 —— 4 对双向依赖的源头。
 *
 * 分工：这里只「存下来 + 广播 settingsChanged」，不认识界面。
 * 真正应用（改主题、重设画质、回推原生菜单勾选）由 20-pwa-boot.js 订阅后做。
 * 总线是同步派发，所以调用方拿到的时序与原先「存完立即 applySettings」完全一致。 */
const SET_KEY = STORE_KEYS.settings;
// 原始存档单独留一份：旧键迁移（appIcon → appIconLight/appIconDark）要判断
// 「用户到底存没存过新键」，而 settings 是 defaults 与存档合并后的结果，分不出来。
const storedSettings = store.json(SET_KEY, {});
/* 出厂默认值（SET-V2 2026-12-16）：设置面板的「每项 ↺ 恢复默认」「全部恢复默认」都以这张表为准。
   必须与下面 Object.assign 的初值是同一份来源 —— 两处各写一份就会出现「点恢复默认回不到真默认」。
   补了 nameSort: false（原先没写，靠 undefined 当假值；不补的话它没法参与重置与改动计数）。 */
const SETTINGS_DEFAULTS = Object.freeze({
  theme: 'light', density: 'normal', resume: true, hwdec: true, hq: 'off',
  hotkeys: true, autoCheck: true, autoInstall: true, favOnly: false, nameSort: false,
  // skippedVersion：用户点了「跳过这个版本」的 tag（如 'v2.1.5'）。只跳过这一个版本 ——
  // 更高的版本照常提示；空串 = 没跳过。放进 settings 所以导出/导入/恢复默认都跟着走。
  skippedVersion: '',
    // skin：配色皮肤（2026-12-13 十五改），'default'（中性灰）| 'graphite'（冷灰）| 'paper'（米黄宣纸）。
    // **与 theme 正交**：theme 管明暗（light/dark/system），skin 管色相与冷暖。
    // 合成一档的话「跟随系统」就没法回答「系统切深色时用哪个皮肤」，见 theme.css 的皮肤块。
    skin: 'default',
    // layout：外壳骨架（2026-12-12 布局变体），'classic'（原生）| 'focus'（深色）
    // | 'cinema'（影院）| 'tv'（TV 十尺模式）。**与 theme / skin 第三条正交轴**：theme 管明暗，
    // skin 管色相，layout 管顶栏/侧栏/舞台怎么摆。
    // 缺省 classic 就是零改动的那一套，所以旧配置文件里没有这个键也一切照旧。
    layout: 'classic',
    // chanView：频道区形态，'list'（一列大卡，带节目行）| 'grid'（两列小卡，只有台名+分类）。
    // 2026-12-11 加，入口在侧栏分类行右侧的两个图标。必须持久化：不存的话
    // 刷新页面 / 重开 App 就跳回列表，用户会以为按钮没生效。
    chanView: 'list',
    // 侧栏宽度与收起（2026-12-12 四改）：桌面侧栏到顶后可以横向拉、可以整个收起来。
    // railWidth 只记「用户拖到多宽」，实际落地走 14-shell-mobile 的 applyRailState()。
    // appIconLight / appIconDark：应用（Dock）图标稿（2026-12-15 自选 → 同日三改拆分 →
    // 2026-12-16 两行各 8 个）。值是**图稿 id**（g0-light … g3-dark，= web/icons/dock/ 的文件名）：
    // 4 套设计（g0 经典 / g1 满屏大鱼 / g2 像素小丑鱼 / g3 06×13 夜空）× 浅/深两种图稿。
    // 键仍按明暗分（浅色行写 appIconLight、深色行写 appIconDark），但每行都可任选 8 个图稿之一
    // （用户 2026-12-16：「浅色和深色主题，都可以选择八个图标中的任何一个」）。
    // 下发见 17-settings-ui.js 的 pushDockTheme：按当前明暗取对应键 → 拆成组下标 + 图稿明暗。
    // 默认：浅色 g1-light（20 浅水气泡 + 左上柔光）/ 深色 g1-dark（03 松石墨绿 + 左上柔光，用户指定）。
    // 只是 macOS Dock 的运行期图标；.icns/.ico 仍是打包期单张。
    appIconLight: 'g1-light',
    appIconDark: 'g1-dark',
    // SET-VIEW（2026-12-16，原型 ④ 录制页配置）：
    // recDur = 默认录制时长（分钟，0=不限 / 30 / 60 / 120）：立即录制滑杆初值 + 定时录制时长默认值；
    // bookRemind = 预约节目开播前提醒（分钟，0=不提醒 / 3 / 5）：62-book.js 的 bookTick 读它。
    // 默认 3 分钟：旧版写死开播前 2 分钟提醒，默认必须保留「会提醒」的行为（可关成 0）。
    recDur: 0, bookRemind: 3,
    railWidth: 300, railCollapsed: false,
    // railPinned：中间栏是否「钉住」（2026-12-17 用户定）。true = 钉住常驻（点空白不会收）；
    // false = 未钉住（点中间栏以外的空白处自动隐藏中间栏）。只影响 classic / card ≥961。
    railPinned: true,
    // guideAI / guideAiCol：节目指南工作区（GUIDE-AI，2026-12-16）。
    // guideAI=false 退回旧版独立抽屉 + 旧 AI 对话抽屉（回退开关，见 02-架构 §6）；
    // guideAiCol 记 AI 常驻栏是否展开（FR-1.3：折叠态进 settings，不新建存储键）。
    // guideAiW 记 AI 常驻栏被用户拖拽后的宽度（px，0=未拖拽，走 CSS 响应式默认宽度）。
    guideAI: true, guideAiCol: true, guideAiW: 0,
    // yspTimeshift：央视频 /ysp 中继改走官方时移通道（实验性，2026-12-27 对齐
    // akiralereal/iptv v5.30）。默认 false＝实时直播；开启后每次起播的 /ysp 地址带
    // ?ts=1，Rust 中继取票时把 playbacktime 改成「当前 -20 秒」。对正在播的流不回溯。
    yspTimeshift: false
  });
const settings = Object.assign({}, SETTINGS_DEFAULTS, storedSettings);
// hq 早期是布尔开关（true=标准、false=关），归一成三档的字符串，兼容已存的旧值
if (settings.hq === true) settings.hq = 'std';
if (settings.hq === false || settings.hq == null) settings.hq = 'off';
if (['off', 'std', 'sharp'].indexOf(settings.hq) < 0) settings.hq = 'off';

/* 配色皮肤（2026-12-13 十五改；2026-12-12 加青瓷/靛蓝两档）。归一放在这里与 hq 同一个位置：
 * 配置文件可能来自旧版本，也可能被用户手改过 —— 非法值落回 'default'，
 * 否则 data-skin 会写上一个没有任何 CSS 块匹配的值，症状是「切了没反应」。
 * 前三个换整盘材质（bg/surface/ink 一起换），后两个只换色相（bg 沿用 default）。 */
const SKINS = ['default', 'graphite', 'paper', 'celadon', 'indigo'];
if (SKINS.indexOf(settings.skin) < 0) settings.skin = 'default';

/* 外壳骨架的三档（2026-12-12）。归一与 SKINS 同一个理由、同一个位置：
 * 写一个没有任何 CSS 块匹配的值，症状同样只是「切了没反应」。
 * classic 必须是第一项 —— 它是缺省值，也是唯一不动几何的那一套。 */
/* 二十改：毛玻璃那档撤掉了（用户：「去掉毛玻璃主题吧，效果太差了」）。
   数组里没有 'glass'，所以①界面不再出现这颗按钮 ②旧配置里存着 glass 的用户
   会被下一行的归一化自动落回 classic，不会卡在一个不存在的布局上。
   CSS 那 250 行已整体挪进 patches/glass.removed.css，要恢复照文件头的说明贴回。 */
/* 2026-12-17 用户定：单独的布局主题只保留「03 深色」与「影院」，07 沉浸（ambient）与
 * 05 卡片（card）已按用户要求移除（「去掉沉浸主题」「把卡片主题删掉」）——
 *   'focus' = 03 深色主题（石墨深色 + 图标轨 + 频道库浮层抽屉）
 * classic 仍是第一项（缺省值）；样式见 theme.css「03 深色」段。
 * 旧配置里存着的 'ambient' / 'card' 由下一行归一落回 classic。
 * 2026-12-17：加第 5 项 'tv' = 10 TV 模式（十尺界面：首页 T03 大预览台 + 播放中换台 V2 左抽屉同列；
 *   强制深色；样式见 theme.css「10 TV 模式」段，交互见 19b-tv-mode.js）。 */
const LAYOUTS = ['classic', 'focus', 'cinema', 'tv'];
if (LAYOUTS.indexOf(settings.layout) < 0) settings.layout = 'classic';

/* 应用图标图稿（2026-12-15 自选；2026-12-16 起 4 组 × 浅/深 = 8 张都可选）：
 * APP_ICONS 是全部合法图稿 id（= web/icons/dock/ 的文件名，顺序仅供枚举，不要当下标用）。
 * 归一规则：
 *   - 2026-12-16 之前存的旧值 g0..g3（只记组）→ 浅键补 '-light'、深键补 '-dark'，图不变；
 *   - 非法值（手改 / 缺键）落回该键的默认：appIconLight → g1-light、appIconDark → g1-dark；
 *   - 更早只存过 `appIcon` 的配置 → 两键都没存过时分别继承 gX-light / gX-dark，迁完删旧键。 */
const APP_ICONS = ['g0-light', 'g0-dark', 'g1-light', 'g1-dark', 'g2-light', 'g2-dark', 'g3-light', 'g3-dark'];
const LEGACY_APP_ICON_GROUPS = ['g0', 'g1', 'g2', 'g3'];
function normalizeAppIcon(v, suffix) {
  if (LEGACY_APP_ICON_GROUPS.indexOf(v) >= 0) v = v + '-' + suffix;   // 旧值 = 组下标，按该键的明暗补图稿
  return APP_ICONS.indexOf(v) >= 0 ? v : 'g1-' + suffix;
}
const legacyAppIconGroup = LEGACY_APP_ICON_GROUPS.indexOf(storedSettings.appIcon) >= 0 ? storedSettings.appIcon : null;
if (storedSettings.appIconLight == null && legacyAppIconGroup) settings.appIconLight = legacyAppIconGroup + '-light';
if (storedSettings.appIconDark == null && legacyAppIconGroup) settings.appIconDark = legacyAppIconGroup + '-dark';
settings.appIconLight = normalizeAppIcon(settings.appIconLight, 'light');
settings.appIconDark = normalizeAppIcon(settings.appIconDark, 'dark');
delete settings.appIcon;

/* SET-VIEW 新增两键的归一：只认白名单，非法落回默认 0（理由同 hq/skin：写一个没有
   对应按钮/没有消费分支的值 = 「点了没反应」）。类型统一成 number：seg 控件回传的是
   dataset 字符串，加载时归一一次，消费方按数字比较（60-rec 的 recDurDefault / 62-book 的 bookTick）。 */
const REC_DUR_VALUES = [0, 30, 60, 120];
const BOOK_REMIND_VALUES = [0, 3, 5];
settings.recDur = REC_DUR_VALUES.indexOf(Number(settings.recDur)) >= 0 ? Number(settings.recDur) : 0;
settings.bookRemind = BOOK_REMIND_VALUES.indexOf(Number(settings.bookRemind)) >= 0 ? Number(settings.bookRemind) : 3;

const HQ_LEVELS = ['off', 'std', 'sharp'];

/** 画质档位归一：历史值（true/false）与非法值都收敛到三档之一 */
function hqLevel() {
  const v = settings.hq;
  if (v === true) return 'std';
  if (!v || v === false) return 'off';
  return HQ_LEVELS.indexOf(v) >= 0 ? v : 'off';
}

/** 设置写入口：存 localStorage + 广播。应用界面的活儿交给订阅方 */
function saveSettings(patch) {
  Object.assign(settings, patch);
  store.setJson(SET_KEY, settings);
  bus.emit(EV.settingsChanged, patch || {});
}

