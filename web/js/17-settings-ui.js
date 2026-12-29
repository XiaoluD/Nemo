'use strict';
/* ---------- 设置界面：绑定 / 应用 / 主题 / 画质回推 ----------
 *
 * 2026-12-08 从 20-pwa-boot.js（490 行、5 类职责）拆出。
 * 依赖方向单向：→ 14-shell-mobile（窄屏收侧栏、锁屏信息）
 * 加载顺序见 web/index.html（14 → 16 → 17 → 18 → 20），名字数字即顺序。
 */
/* 控制条按钮跟随档位。
 * 2026-12-12 五改：**不再改文案**（「画质 / 标准 / 锐化」三个字已随控制条一起去掉，
 * #hqLabel 节点不存在了）。档位现在只有三条可见线索，一条都不能少：
 *   1. `.on` —— 非关闭档，按钮转品牌色（与顶栏/侧栏的 on 态同一套变量）
 *   2. `.hq-sharp` —— 锐化档的加强态
 *   3. `title` + `aria-pressed` —— 鼠标悬停与读屏都能读到当前档
 * ⚠️ 别再往按钮里写文字：它现在是 34×34 方键，塞两个字会把图形挤歪。 */
function syncHqButton() {
  const b = $('hqBtn');
  if (!b) return;
  const lv = hqLevel();
  b.classList.toggle('on', lv !== 'off');
  b.classList.toggle('hq-sharp', lv === 'sharp');
  b.setAttribute('aria-pressed', lv === 'off' ? 'false' : 'true');
  b.title = lv === 'off' ? '画质增强：当前关闭（点击开启标准档）'
    : lv === 'std' ? '画质增强：标准档（点击切到锐化档）'
    : '画质增强：锐化档（点击关闭）';
}

const sysDark = window.matchMedia('(prefers-color-scheme: dark)');
// 「只看收藏」上一次生效值：用于判断这次是否真的变了，只在变化时重渲染列表
let favOnlyApplied = null;
/* Dock 图标跟明暗主题 + 图标组（2026-12-14 夜立，2026-12-15 加自选）：记上一次**真正下发**的值，
 * 形如 'l1' / 'd1'（明暗 + 组下标）。浅、深两组各存各的（settings.appIconLight / appIconDark），
 * 当前明暗只决定「这次下发哪一个」—— 切明暗或换当前明暗那一组，键就变。声明必须在这里、在
 * applySettings 之前 —— 写成 `let` 放在后面的函数旁边，一旦 applySettings 在文件求值完成前
 * 被调用，就是 TDZ 报错（Cannot access 'dockThemeApplied' before initialization），
 * 而且只在特定启动顺序下复现。 */
let dockThemeApplied = null;
function applySettings() {
  const t = settings.theme === 'system'
    ? (sysDark.matches ? 'dark' : 'light')
    : settings.theme;
  /* 外壳骨架（2026-12-12 布局变体；十八改扩到毛玻璃）：三条轴各管一摊 ——
     theme 管明暗值，skin 管色相，layout 管顶栏/侧栏/舞台怎么摆。
     非法值兜到 classic：理由同 skin，写一个没有 CSS 块匹配的值 = 「点了没反应」。
     **毛玻璃与影院一律按深色渲染**：两者的浮层都压在画面上，浅色主题的深色文字
     没有一处可读。settings.theme 本身**不改**（用户的选择要留着），
     所以退出这两个主题后明暗原样回来。 */
  const layout = typeof LAYOUTS !== 'undefined' && LAYOUTS.indexOf(settings.layout) >= 0
    ? settings.layout : 'classic';
  /* 归一化要**写回 settings**，不能只在渲染层兜。二十改撤了 glass 之后，
     旧配置里存着的 'glass' 会在每次启动被兜成 classic，但内存/存储里那个
     已不存在的名字一直留着 —— 面板里高亮也会因为 seg 找不到对应按钮而空掉。
     写回后下一次任何一次保存就把它彻底换掉。 */
  if (settings.layout !== layout) settings.layout = layout;
  /* 2026-12-17：03 深色（focus）同影院一样一律按深色渲染；
     07 沉浸与 05 卡片（card）已移除；明暗照常由 theme 轴决定。 */
  /* 2026-12-17：第 5 个主题 TV（tv）同样是压着画面的深色浮层，一律按深色渲染。 */
  const darkOnly = layout === 'cinema' || layout === 'focus' || layout === 'tv';
  document.documentElement.dataset.layout = layout;
  document.documentElement.dataset.theme = darkOnly ? 'dark' : t;
  /* Dock 图标跟明暗走 + 图标组（2026-12-14 夜，2026-12-15 自选 → 三改浅/深各存各的；
     2026-12-16 两行各 8 个图稿）：
     明暗决定这次取 appIconLight 还是 appIconDark（键值是图稿 id g0-light … g3-dark）。
     放在这里而不是 syncSettingsUI，是因为 dataset.theme 是本文件**唯一**的落点 ——
     影院布局强制暗色（darkOnly）也走同一条线，图标不会跟界面不一致。
     紧跟着的 syncAppIconThumbs 给设置面板两行各 8 个缩略图填 src（与明暗无关，静态一次即可）。 */
  pushDockTheme();
  syncAppIconThumbs();
  /* 配色皮肤（2026-12-13 十五改）：与明暗**分开写**，两条轴各管一摊 ——
     theme 决定走哪一套明暗值，skin 决定在那一套上叠哪个色相。
     非法值兜到 default：配置文件可能是手改的，写一个没被任何 CSS 块匹配的值
     等于「点了一下什么都没发生」。 */
  /* 03 深色主题固定石墨皮肤（原型：石墨深色）；settings.skin 本身不改，退出后回来。 */
  document.documentElement.dataset.skin = layout === 'focus' ? 'graphite' :
    (typeof SKINS !== 'undefined' && SKINS.indexOf(settings.skin) >= 0 ? settings.skin : 'default');
  // 主题/明暗两行的可用态跟着走：切到影院时「浅色/跟随系统」当场灰掉，
  // 不用等面板重开（否则面板开着切主题，会看到一排「能点但没用」的按钮）
  if (typeof updateThemeAvailability === 'function') updateThemeAvailability();
  document.body.classList.toggle('compact', settings.density === 'compact');
  // 侧栏宽度 / 收起（2026-12-12 四改）：与紧凑密度同一类 —— 设置的落地点只在本函数，
  // 组件不自己改 DOM。applyRailState 在 14-shell-mobile（本文件依赖方向的下游）。
  if (typeof applyRailState === 'function') applyRailState();
  // 控制条上的画质按钮：无论从设置面板还是按钮自身切换，状态都跟着走
  syncHqButton();
  // 「只看收藏」切换后列表要立即重算（首次调用只记基线，避免启动时空渲染）
  const favOnlyNow = !!settings.favOnly;
  if (favOnlyApplied !== null && favOnlyApplied !== favOnlyNow
      && state.aggregated && state.aggregated.length) {
    renderGroups();   // 分类行上的条数也要跟着过滤口径重算
    renderList();
  }
  favOnlyApplied = favOnlyNow;
  if (mpvOn) {
    applyHwdec();   // 缓存与下发都归它管（见 10-mpv-pip），这里不再直连内核
    applyVideoQuality();
  }
  pushUiState();
  // SET-V2：改过的行 .changed 与底栏「已改动 N 项」跟着 settings 走（菜单里改也覆盖到）
  refreshResetUI();
}

/* Dock 图标：当前明暗决定读哪个键（浅 appIconLight / 深 appIconDark），键值是图稿 id
 * （g0-light … g3-dark，4 套设计 × 浅/深图稿；2026-12-16 起两行各 8 个任选）。
 * 原生侧 bridge.rs 的 "theme" 动作只认两个量：{
 *   pick: 0..3  设计组下标（= dock.rs SETS 下标）
 *   dark: true/false 取该组的深色图还是浅色图（dock.rs apply(dark, pick) 按它选字节）
 * }。所以「界面是深色但选了浅色图稿」也能如实下发：dark 字段传的是**图稿明暗**，
 * 不是当前界面明暗 —— 原生从来只拿它选图，不拿它判断主题。
 * （旧网页把 dark 当界面明暗传；现在两行各 8 个后，界面明暗只用来决定读哪个键。）
 *
 * ⚠️ 必须去重：applySettings 不只是切主题时调用 —— 改画质、改密度、改收藏过滤
 * 都会走一遍。不去重就是每点一下设置都往原生发一次 setApplicationIconImage，
 * Dock 会跟着重画。键 = 界面明暗 + 组 + 图稿明暗，任一变化都要重发
 * （比如浅色界面选了 g1-light、深色界面选了 g2-dark：切明暗时要发不同图）。
 * 初值 null 而不是某个键：冷启动即使就是默认图也必须发一次（否则图标停在 bundle 的打包图标）。
 *
 * 状态变量在 applySettings 上方（TDZ 说明见那里）。 */
function pushDockTheme() {
  const themeDark = document.documentElement.dataset.theme === 'dark';
  const icons = typeof APP_ICONS !== 'undefined' ? APP_ICONS
    : ['g0-light', 'g0-dark', 'g1-light', 'g1-dark', 'g2-light', 'g2-dark', 'g3-light', 'g3-dark'];
  const val = themeDark ? settings.appIconDark : settings.appIconLight;
  const id = icons.indexOf(val) >= 0 ? val : (themeDark ? 'g1-dark' : 'g1-light');
  const m = /^g([0-3])-(light|dark)$/.exec(id);
  const pick = m ? Number(m[1]) : 1;          // 兜底同 01-settings 的归一：默认组 g1
  const artDark = m ? m[2] === 'dark' : themeDark;   // 选的是深色图稿还是浅色图稿
  const key = (themeDark ? 'tD' : 'tL') + pick + (artDark ? 'aD' : 'aL');
  if (dockThemeApplied === key) return;
  /* 2026-12-29：只有纯网页 / PWA（没有 nativeBridge）才跳过 —— 跳过时**不记** dockThemeApplied，
     桥就绪后再调还能生效。Windows 桌面版有桥、也走这条逻辑：feat/windows 的 bridge.rs
     "theme" → win_icon::apply（任务栏 / Alt-Tab / 标题栏 / 托盘图标），不是「Windows 没有 Dock」。
     原先这里写「Windows 没有 Dock 图标，也没有 nativeBridge」是错的（Windows 有桥）。 */
  if (typeof nativeBridge === 'undefined' || !nativeBridge) return;
  dockThemeApplied = key;
  try {
    nativeBridge.postMessage({ action: 'theme', dark: artDark, pick }).catch(() => {});
  } catch (e) {}
}

/* 应用图标切换后的「已生效」提示：按端与桥实况取词。
 * 纯网页 / PWA 没有 nativeBridge（pushDockTheme 直接 return），旧文案仍报「已生效」是假成功。 */
function dockIconToast() {
  if (typeof nativeBridge === 'undefined' || !nativeBridge) return '已保存：仅桌面应用能更换应用图标';
  return IS_WIN ? '已生效：任务栏图标已更新' : '已生效：Dock 图标已更新';
}

/* 设置→外观「应用图标」两行（#setAppIconLight / #setAppIconDark）的缩略图：
 * <img data-icon="gX-light|gX-dark"> → ./icons/dock/<data-icon>.png。
 * 缩略图是 128px 的 web/icons/dock/gX-{light,dark}.png，与原生 1024 PNG 同源
 * （工作区 nemo-icons-final/），所以选的时候看到的就是 Dock 上会出现的那张。
 * 2026-12-16 起两行各 8 个按钮（4 组 × 浅/深图稿，共 16 个 img），同一张图只填一次，
 * data-icon 已写全文件名，函数是幂等的（与明暗无关）。
 * 模板里不写静态 src：Vite 会把静态资源路径当模块解析（Sidebar 以前 brandIcon 踩过）。 */
function syncAppIconThumbs() {
  const box = $('setAppIconLight');
  const box2 = $('setAppIconDark');
  [box, box2].forEach((seg) => {
    if (!seg) return;
    seg.querySelectorAll('img[data-icon]').forEach((im) => {
      const stem = im.getAttribute('data-icon');
      const src = './icons/dock/' + stem + '.png';
      if (im.getAttribute('src') !== src) im.setAttribute('src', src);
    });
  });
}

/* 把「菜单上要打勾/选中的设置项」推给原生菜单（macOS）。
 * 菜单开合时原生没法同步等网页回话，所以由网页在设置变化时主动推过去，
 * 原生存一份，画勾时直接用它。Windows / 纯网页没有原生菜单，直接跳过。
 *
 * ⚠️ `hq` 是 2026-12-13 补的（用户要求「画质增强带勾」）：原来这一项没推，
 * 原生菜单只能靠初值，勾永远停在「关」——Swift 版干脆就不画勾了。
 * 三档取值见 `cmds.on('hq-*')`：off / std / sharp。 */
function pushUiState() {
  if (typeof nativeBridge === 'undefined' || !nativeBridge) return;
  try {
    nativeBridge.postMessage({
      action: 'uistate',
      theme: settings.theme,
      density: settings.density,
      favOnly: !!settings.favOnly,
      resume: !!settings.resume,
      hwdec: !!settings.hwdec,
      hq: settings.hq,
      // 2026-12-17 菜单 V2：外观四档 / 五套配色 / 按名称排序 / 录制默认时长 / 开播提醒带勾
      layout: settings.layout,
      skin: settings.skin,
      nameSort: !!settings.nameSort,
      recDur: Number(settings.recDur) || 0,
      bookRemind: Number(settings.bookRemind) || 0
    }).catch(() => {});
  } catch (e) {}
}

sysDark.addEventListener('change', () => { if (settings.theme === 'system') applySettings(); });

/* 睡眠/息屏期间系统可能已经切了深浅色，唤醒后 matchMedia 的 change 事件不保证补发，
 * 表现为「晚上打开还是浅色，非要重启才变」。这里在重新可见/获得焦点时补判一次。 */
function syncSystemTheme() {
  if (settings.theme !== 'system') return;
  const want = sysDark.matches ? 'dark' : 'light';
  if (document.documentElement.dataset.theme !== want) applySettings();
}
document.addEventListener('visibilitychange', () => { if (!document.hidden) syncSystemTheme(); });
window.addEventListener('focus', syncSystemTheme);
setInterval(syncSystemTheme, 60 * 1000);

/* 设置面板开关的唯一入口。
 * 层级翻转（播放器重设计）后网页盖在 mpv 图层之上，面板天然压住画面，
 * 不再需要「打开就让原生层藏起来」的 overlay 指令（已整体退役）。 */
function setSettingsOpen(open) {
  const sc = $('settingsScrim');
  if (!sc) return;
  if (sc.hidden === !open) return;   // 状态没变就不重复发指令（多监听器会重复触发）
  sc.hidden = !open;
  /* SET-VIEW（2026-12-16，原型规则 1）：设置是主界面的一个视图，不是盖在上面的窗口。
     body.settings-view 是唯一开关：CSS 里 #settingsScrim 从全屏遮罩变成停靠内容区，
     主界面（顶栏 + 频道栏）原地不动；这里同时把齿轮的激活态（aria-pressed）同步过去。 */
  syncSettingsViewState(open);
  // 菜单里也能改设置，面板每次打开都按最新 settings 重刷一次控件状态，
  // 否则会出现「菜单里切了深色，打开面板还显示浅色高亮」
  if (open) {
    if (typeof syncSettingsUI === 'function') syncSettingsUI();
    /* 录制页那行「保存位置」的真值在原生侧（用户可能在系统选择器里改过目录），
       它原先由录制抽屉打开时刷新；十改把这三行搬进设置以后，刷新的时机也跟着搬过来。
       不加这一句的症状：换过目录后面板仍显示旧路径，看着像没生效。 */
    if (typeof refreshRecDirLabel === 'function') refreshRecDirLabel();
    clearSettingLive();     // 重新打开回到干净的「影响：…」态（上次的「已生效」不残留）
    resetSettingSearch();   // SET-V2：上次关面板时的搜索态不残留
  } else {
    clearRailLive();
  }
  // （原 mpvCall('overlay') 已退役：层级翻转后网页盖在 mpv 之上，面板天然压住画面）
}

/* ---------- 主设置界面：视图态 / 激活态 / 已生效回声（SET-VIEW，2026-12-16） ----------
 * 三条规则里的界面层实现都收在这一段，不改任何数据口径：
 *   视图态  —— body.settings-view（CSS 唯一开关）+ #settingsBtn[aria-pressed]
 *   回程    —— 齿轮切换（开着再点 = 回播放）、返回胶囊、Esc（EV.drawerClosed）三条路径
 *   已生效  —— markSettingsApplied：行 .just-changed + .scope-live，favOnly 另在侧栏页脚回声
 */
function syncSettingsViewState(open) {
  // 视图互斥（GUIDE-VIEW，2026-12-16）：设置视图与节目指南视图共用内容区，开一个先收另一个。
  // 直接走 closeDrawer（纯 DOM 复位 guide-view 淡出），不调 85 的 closeEpgGrid —— 避免 17↔85
  // 文件级双向依赖（layers.test.js 守着 0 对）。
  if (open) {
    const eg = $('epgGridScrim');
    if (eg && !eg.hidden) closeDrawer('epgGridScrim');
    // 视图互斥（TASK-VIEW / WATCH-VIEW，2026-12-17）：开设置先收起我的任务 / 一起看视图
    ['notifyScrim', 'watchScrim'].forEach(function (id) {
      const o = $(id);
      if (o && !o.hidden) closeDrawer(id);
    });
  }
  document.body.classList.toggle('settings-view', !!open);
  const btn = $('settingsBtn');
  if (btn) btn.setAttribute('aria-pressed', String(!!open));
  // 影院布局的 64px 图标轨（19-railbar）用 .on 表示「当前页」；classic 下 syncRailbar 是空操作
  if (typeof syncRailbar === 'function') { try { syncRailbar(); } catch (e) {} }
}
/* 齿轮点击 = 切换视图（原型规则 1：「再次点齿轮也回播放」）。
   判定只认 sc.hidden 一个状态源 —— 主监听与捕获兜底两条路径都走它，同一次事件不会翻两次。 */
function toggleSettingsView() {
  const sc = $('settingsScrim');
  if (!sc) return;
  setSettingsOpen(!!sc.hidden);
}
/* 注：Esc / hideAllDrawers 走的是 00-core 的 closeDrawer('settingsScrim')，不经过 setSettingsOpen。
   视图态复位（摘 body.settings-view、aria-pressed、#railLive）因此放在 00-core 的 closeDrawer
   里做纯 DOM 复位 —— 这里不订阅 EV.drawerClosed（该事件已无订阅者，drawer-probe 守着）。 */

let railLiveTimer = 0;
function clearRailLive() {
  clearTimeout(railLiveTimer);
  const el = $('railLive');
  if (el) el.hidden = true;
}
function showRailLive(text) {
  const el = $('railLive');
  if (!el) return;
  el.textContent = text;
  el.hidden = false;
  clearTimeout(railLiveTimer);
  railLiveTimer = setTimeout(() => { el.hidden = true; }, 4000);
}

/* 「只看收藏」回声里的两个数：N = 全部频道数、M = 收藏频道数（与列表同一口径 isFav）。 */
function favCounts() {
  const list = (state && state.aggregated) ? state.aggregated : [];
  let fav = 0;
  try { fav = list.filter((a) => typeof isFav === 'function' && isFav(a.cat, a.name)).length; } catch (e) {}
  return { total: list.length, fav };
}

/* 设置键 → 控件 id + 「已生效：…」文案（04-数据契约 §4.2 的映射表，逐条对应）。
   v 是本次写入的值（saveSettings 的 patch 原值）。 */
const SETTING_LIVE = {
  favOnly: { el: 'setFavOnly', text: (v) => {
    const c = favCounts();
    return v ? ('已生效：左侧只留 ' + c.fav + ' 个收藏频道') : ('已生效：显示全部 ' + c.total + ' 个频道');
  } },
  nameSort: { el: 'setNameSort', text: (v) => v ? '已生效：左侧频道按名称排序' : '已生效：恢复清单原始顺序' },
  resume: { el: 'setResume', text: (v) => v ? '已生效：启动时继续上次频道' : '已生效：启动时先进入播放页' },
  theme: { el: 'setTheme', text: () => '已生效：整个应用已切换' },
  skin: { el: 'setSkin', text: () => '已生效：整个应用已切换' },
  layout: { el: 'setLayout', text: () => '已生效：整个应用已切换' },
  density: { el: 'setDensity', text: () => '已生效：左侧频道栏密度已切换' },
  /* 2026-12-29：图标 toast 按端与桥实况报 —— 纯网页 / PWA 没有 nativeBridge，pushDockTheme 提前
     return 什么都没做，旧文案仍报「已生效」是假成功；macOS 叫 Dock、Windows 叫任务栏。 */
  appIconLight: { el: 'setAppIconLight', text: () => dockIconToast() },
  appIconDark: { el: 'setAppIconDark', text: () => dockIconToast() },
  hwdec: { el: 'setHwdec', text: () => '已生效：播放器解码已应用' },
  hq: { el: 'setHq', text: () => '已生效：播放画质已应用' },
  hotkeys: { el: 'setHotkeys', text: (v) => v ? '已生效：快捷键已启用' : '已生效：快捷键已停用' },
  recDur: { el: 'setRecDur', text: () => '已生效：新建录制默认时长已更新' },
  bookRemind: { el: 'setBookRemind', text: (v) => Number(v) > 0 ? ('已生效：开播前 ' + Number(v) + ' 分钟提醒') : '已生效：已关闭开播前提醒' },
  autoCheck: { el: 'setAutoCheck', text: (v) => v ? '已生效：启动时自动检查更新' : '已生效：启动时不再检查更新' },
  autoInstall: { el: 'setAutoInstall', text: (v) => v ? '已生效：自动下载并安装更新' : '已生效：更新前先询问' },
  yspTimeshift: { el: 'setYspTimeshift', text: (v) => v ? '已生效：央视频下次起播走时移（比直播晚一会儿）' : '已生效：央视频下次起播恢复实时直播' }
};
function clearSettingLive() {
  const sc = $('settingsScrim');
  if (!sc || !sc.querySelectorAll) return;
  sc.querySelectorAll('.row.just-changed').forEach((r) => r.classList.remove('just-changed'));
  sc.querySelectorAll('.row-label.has-live').forEach((l) => l.classList.remove('has-live'));
  sc.querySelectorAll('.scope-live').forEach((s) => { s.textContent = ''; s.hidden = true; });
}
/* saveSettings → EV.settingsChanged(patch) → 这里：刚改的那一行就地亮「已生效：…」。
   只订阅事实事件（不接管任何保存逻辑）；每次写入各自计时 1.8s 摘高亮，live 文案保留到下次变更/重开。 */
function markSettingsApplied(patch) {
  if (!patch || typeof patch !== 'object') return;
  Object.keys(patch).forEach((key) => {
    const spec = SETTING_LIVE[key];
    if (!spec) return;
    const el = $(spec.el);
    const row = el && el.closest ? el.closest('.row') : null;
    if (!row) return;
    const label = row.querySelector ? row.querySelector('.row-label') : null;
    if (!label) return;
    let live = label.querySelector ? label.querySelector('.scope-live') : null;
    if (!live) {
      live = document.createElement('span');
      live.className = 'scope-live';
      label.appendChild(live);
    }
    const text = spec.text(patch[key]);
    if (text) { live.textContent = text; live.hidden = false; }
    label.classList.add('has-live');
    row.classList.add('just-changed');
    clearTimeout(row._liveT);
    row._liveT = setTimeout(() => { row.classList.remove('just-changed'); }, 1800);
    /* 侧栏页脚回声（原型图 B：「已生效：频道栏 12 → 3」）：只有影响频道栏的 favOnly 有。 */
    if (key === 'favOnly') {
      const c = favCounts();
      showRailLive(patch[key]
        ? ('已生效：频道栏 ' + c.total + ' → ' + c.fav)
        : ('已生效：频道栏 ' + c.fav + ' → ' + c.total));
    }
  });
}

/* ---------- 设置面板的分类切换（2026-12-12 十改；2026-12-16 SET-V2 重划为 7 类） ----------
 * 现状（2026-12-29 核对）：左侧 2 组 7 项 —— 日常 5（外观 / 播放与频道 / 录制与预约 / 智能 / 快捷键）
 * + 系统 2（数据与更新 / 关于），与右侧 7 块 .spane 一一对应。12-12 十改当时的「六个分类
 * （通用 / 外观 / 播放 / 录制 / 连接 / 关于）」已在 SET-V2 拆散：通用 → 播放与频道 / 快捷键 / 数据与更新，
 * 连接 → 智能，录制 → 录制与预约，另加 外观 / 关于。
 * 用 data 属性配、不用 id 配：id 那一列已经被旧代码占满了（#setTheme / #srcList …），
 * 再加 7 个 id 只是多 7 个要维护的标识符；data-stab / data-spane 一眼能看出是同一套。
 *
 * 切换只做两件事：翻 .on（导航）与 hidden（内容）。**不碰任何控件状态** ——
 * 那些是 syncSettingsUI() 的活，两处都管就会互相抹。
 *
 * 为什么不用 Vue：本面板的模板必须全静态（旧代码按 id 命令式写入几十处，见组件头注释），
 * 给分类栏单独引响应式数据就得让整棵子树参与 patch，反而把那些写入抹掉。
 */
let settingsTab = 'appearance';
function showSettingsTab(id) {
  const sc = $('settingsScrim');
  const nav = $('setNav');
  if (!sc || !nav) return;
  // SET-V2：搜索态下切换分类 = 先退出搜索（清空输入、还原行/折叠可见性）再切页
  if (setSearchQ) {
    const si = $('setSearch');
    if (si) si.value = '';
    applySettingSearch('');
  }
  const panes = sc.querySelectorAll('[data-spane]');
  // SET-VIEW：先确认这个分类存在再动 hidden —— 原先是边改边判断，传了不存在的 id
  // （例如预约页删除后残留的 'book'）会把所有 pane 都藏掉、面板切成空白。
  let hit = false;
  panes.forEach((p) => { if (p.dataset.spane === id) hit = true; });
  if (!hit) return;
  panes.forEach((p) => { p.hidden = p.dataset.spane !== id; });
  settingsTab = id;
  nav.querySelectorAll('[data-stab]').forEach((b) => {
    const on = b.dataset.stab === id;
    b.classList.toggle('on', on);
    b.setAttribute('aria-selected', String(on));
  });
  const box = sc.querySelector('.settings-body');
  if (box) box.scrollTop = 0;       // 换分类从顶部看起，别继承上一页的滚动位置
  /* 通知一声「这一页现在可见了」（2026-12-13 十五改）：预约页里那条甘特是 62-book
     画的，它只在本域需要时重画，不补这一刀就会看到十几分钟前的状态。
     只广播事实，谁关心谁订阅 —— 本文件不认识预约/录制两个域。 */
  bus.emit(EV.settingsTabChanged, id);
}

function setupSettingsTabs() {
  const nav = $('setNav');
  if (!nav) return;
  nav.addEventListener('click', (e) => {
    const b = e.target.closest ? e.target.closest('[data-stab]') : null;
    if (b && b.dataset.stab !== settingsTab) showSettingsTab(b.dataset.stab);
  });
  showSettingsTab(settingsTab);
}

/* ---------- 主设置界面 SET-V2：搜索 / 逐项重置 / 改动计数（2026-12-16） ----------
 * 原型 06（B 7 类）+ 07（C 深度分层）+ 05（A 搜索条）。模板保持全静态，这里做三类运行期增强：
 *   搜索     —— #setSearch 输入 → 跨 7 类行级过滤：命中行留下，空分组/空折叠隐藏，命中的高级折叠
 *               自动展开（退出时还原），无命中显示 #setSearchEmpty；Esc（有查询时）先清搜索不关面板
 *   逐项重置 —— 给每个可重置行注入 ↺（.row-reset，SVG 图标，不用字形）；已偏离 SETTINGS_DEFAULTS 的行
 *               挂 .changed；点击 = saveSettings 回默认
 *   全部重置 —— 底栏 #resetBar（已改动 N 项 + 全部恢复默认，运行时注入）与危险区 #setResetAll，
 *               两次点击确认（3s 内不再点自动解除）
 * 录制格式 / 录制后压缩不在 settings 里（各自独立存储键，60-rec.js 管），走 EXTRA_SET 读 store。
 */
let setSearchQ = '';
let setSearchBound = false;

function applySettingSearch(raw) {
  const sc = $('settingsScrim');
  const body = sc && sc.querySelector('.settings-body');
  if (!sc || !body) return;
  const rawQ = raw == null ? (($('setSearch') || {}).value || '') : String(raw);
  const q = rawQ.trim().toLowerCase();
  setSearchQ = q;
  const inp = $('setSearch'), cnt = $('setSearchCount'), empty = $('setSearchEmpty'), clr = $('setSearchClear');
  const on = !!q;
  body.classList.toggle('searching', on);
  if (clr) clr.hidden = !on;
  if (!on) {
    body.querySelectorAll('.search-hide').forEach((el) => el.classList.remove('search-hide'));
    body.querySelectorAll('details.adv[data-search-open]').forEach((d) => {
      d.open = d.dataset.searchOpen === '1';
      delete d.dataset.searchOpen;
    });
    if (cnt) { cnt.hidden = true; cnt.textContent = ''; }
    if (empty) empty.hidden = true;
    // 还原页签可见性（搜索期间可能把别的 pane 亮出来过）
    body.querySelectorAll('.spane').forEach((p) => { p.hidden = p.dataset.spane !== settingsTab; });
    return;
  }
  const words = q.split(/\s+/).filter(Boolean);
  const panes = Array.from(body.querySelectorAll('.spane'));
  // 先全部亮出来量命中；带 hidden 语义的块（AI 未启用 / 无内嵌内核的播放区 / 影院下隐藏的明暗行）不参与
  panes.forEach((p) => { p.hidden = false; });
  let total = 0;
  panes.forEach((pane) => {
    let hits = 0;
    pane.querySelectorAll('.row').forEach((row) => {
      const sem = !!row.closest('[hidden]');
      const hay = ((row.dataset.kw || '') + ' ' + row.textContent).toLowerCase();
      const hit = !sem && words.every((w) => hay.indexOf(w) >= 0);
      row.classList.toggle('search-hide', !hit);
      if (hit) { hits++; total++; }
    });
    pane.querySelectorAll('details.adv').forEach((d) => {
      const has = !!d.querySelector('.row:not(.search-hide)');
      d.classList.toggle('search-hide', !has);
      if (has) {
        if (d.dataset.searchOpen === undefined) d.dataset.searchOpen = d.open ? '1' : '0';
        d.open = true;
      } else if (d.dataset.searchOpen !== undefined) {
        d.open = d.dataset.searchOpen === '1';
        delete d.dataset.searchOpen;
      }
    });
    pane.querySelectorAll('.settings-section, .danger-zone').forEach((b) => {
      b.classList.toggle('search-hide', !b.querySelector('.row:not(.search-hide)'));
    });
    pane.hidden = hits === 0;
  });
  if (cnt) { cnt.hidden = false; cnt.textContent = '匹配 ' + total + ' 项'; }
  if (empty) empty.hidden = total > 0;
}

function resetSettingSearch() {
  const inp = $('setSearch');
  if (inp) inp.value = '';
  if (setSearchQ) {
    applySettingSearch('');
  } else {
    const clr = $('setSearchClear');
    if (clr) clr.hidden = true;
    const body = $('settingsScrim') && $('settingsScrim').querySelector('.settings-body');
    if (body) body.querySelectorAll('.search-hide').forEach((el) => el.classList.remove('search-hide'));
  }
}

function setupSettingSearch() {
  const inp = $('setSearch');
  if (!inp || setSearchBound) return;
  setSearchBound = true;
  inp.addEventListener('input', () => applySettingSearch());
  inp.addEventListener('keydown', (e) => {
    if (e.key !== 'Escape' || !inp.value) return;
    e.preventDefault();
    e.stopPropagation();       // 有查询时 Esc 先清搜索，不关设置面板
    resetSettingSearch();
  });
  const clr = $('setSearchClear');
  if (clr) clr.addEventListener('click', () => { resetSettingSearch(); inp.focus(); });
  // 设置视图内 ⌘F 聚焦设置搜索（捕获阶段先手，挡住主界面的频道搜索绑定）
  document.addEventListener('keydown', (e) => {
    if (!document.body.classList.contains('settings-view')) return;
    if (!(e.metaKey || e.ctrlKey) || e.altKey || e.shiftKey) return;
    if (String(e.key || '').toLowerCase() !== 'f') return;
    e.preventDefault();
    e.stopPropagation();
    inp.focus();
    inp.select();
  }, true);
}

/* 两个「不在 settings 里」的录制项：各自独立存储键，默认值来自 60-rec 的口径（mp4 / 关）。 */
const EXTRA_SET = {
  recFormat: {
    el: 'recFormat',
    get: () => (store.str(STORE_KEYS.recFormat) === 'ts' ? 'ts' : 'mp4'),
    def: 'mp4',
    set: (v) => {
      store.set(STORE_KEYS.recFormat, v);
      const box = $('recFormat');
      if (box) box.querySelectorAll('button').forEach((b) => b.classList.toggle('on', b.dataset.v === v));
    }
  },
  recCompress: {
    el: 'recCompress',
    get: () => !!store.bool(STORE_KEYS.recCompress),
    def: false,
    set: (v) => {
      store.setBool(STORE_KEYS.recCompress, !!v);
      const c = $('recCompress');
      if (c) c.setAttribute('aria-checked', String(!!v));
    }
  }
};

function settingRowOf(key) {
  if (EXTRA_SET[key]) {
    const el = $(EXTRA_SET[key].el);
    return el && el.closest ? el.closest('.row') : null;
  }
  const spec = SETTING_LIVE[key];
  const el = spec ? $(spec.el) : null;
  return el && el.closest ? el.closest('.row') : null;
}
function settingIsChanged(key) {
  if (EXTRA_SET[key]) return String(EXTRA_SET[key].get()) !== String(EXTRA_SET[key].def);
  if (!Object.prototype.hasOwnProperty.call(SETTINGS_DEFAULTS, key)) return false;
  return String(settings[key]) !== String(SETTINGS_DEFAULTS[key]);
}
/* 改过的行挂 .changed（常驻绿边）；底栏「已改动 N 项」出现/隐藏。 */
function refreshResetUI() {
  const sc = $('settingsScrim');
  if (!sc || !sc.querySelectorAll) return;
  let n = 0;
  Object.keys(SETTING_LIVE).concat(Object.keys(EXTRA_SET)).forEach((key) => {
    const row = settingRowOf(key);
    if (!row) return;
    const ch = settingIsChanged(key);
    row.classList.toggle('changed', ch);
    if (ch) n++;
  });
  const bar = $('resetBar');
  if (bar) bar.hidden = n === 0;
  const cnt = $('resetCount');
  if (cnt) cnt.textContent = '已改动 ' + n + ' 项';
}
/* 给每个可重置行注入 ↺：控件先包一层 .row-ctl-wrap，否则 .row 的 space-between 会把控件推到中间。 */
function setupSettingResets() {
  Object.keys(SETTING_LIVE).concat(Object.keys(EXTRA_SET)).forEach((key) => {
    const row = settingRowOf(key);
    if (!row || row.querySelector('.row-reset')) return;
    let ctl = null;
    for (const child of Array.from(row.children)) {
      if (!child.classList.contains('row-label')) { ctl = child; break; }
    }
    if (!ctl) return;
    const wrap = document.createElement('span');
    wrap.className = 'row-ctl-wrap';
    row.insertBefore(wrap, ctl);
    wrap.appendChild(ctl);
    const btn = document.createElement('button');
    btn.type = 'button';
    btn.className = 'row-reset';
    btn.dataset.reset = key;
    btn.title = '恢复默认';
    const lab = row.querySelector('.row-label');
    const name = lab && lab.firstChild && lab.firstChild.textContent ? lab.firstChild.textContent.trim() : '';
    btn.setAttribute('aria-label', '恢复默认：' + (name || '此项'));
    btn.innerHTML = '<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M3 12a9 9 0 1 0 3-6.7"/><path d="M3 4v5h5"/></svg>';
    btn.addEventListener('click', (e) => { e.preventDefault(); resetOneSetting(key); });
    wrap.appendChild(btn);
  });
}
function resetOneSetting(key) {
  if (EXTRA_SET[key]) {
    if (!settingIsChanged(key)) return;
    EXTRA_SET[key].set(EXTRA_SET[key].def);
    refreshResetUI();
    toast('已恢复默认');
    return;
  }
  if (!Object.prototype.hasOwnProperty.call(SETTINGS_DEFAULTS, key)) return;
  const def = SETTINGS_DEFAULTS[key];
  if (String(settings[key]) === String(def)) return;
  const patch = {};
  patch[key] = def;
  if (key === 'layout') patch.railCollapsed = false;   // 与点 seg 切回「原生」同口径
  saveSettings(patch);
  syncSettingsUI();
  refreshResetUI();
  toast('已恢复默认');
}
function resetAllSettings() {
  const patch = {};
  Object.keys(SETTINGS_DEFAULTS).forEach((k) => {
    if (String(settings[k]) !== String(SETTINGS_DEFAULTS[k])) patch[k] = SETTINGS_DEFAULTS[k];
  });
  let extra = 0;
  Object.keys(EXTRA_SET).forEach((k) => { if (settingIsChanged(k)) extra++; });
  if (!Object.keys(patch).length && !extra) { toast('当前已是默认设置'); refreshResetUI(); return; }
  Object.keys(EXTRA_SET).forEach((k) => { if (settingIsChanged(k)) EXTRA_SET[k].set(EXTRA_SET[k].def); });
  if (Object.keys(patch).length) saveSettings(patch);
  syncSettingsUI();
  refreshResetUI();
  toast('已恢复全部默认设置（收藏与播放源保留）');
}
/* 底栏 #resetBar 运行时注入在 .settings-body 末尾（sticky）；危险区 #setResetAll 是模板静态的。
   两颗都两次点击确认：首次点击文案变「再点一次确认恢复」并挂 .armed，3s 不点自动解除。 */
function bindResetButtons(syncers) {
  const sc = $('settingsScrim');
  const body = sc && sc.querySelector('.settings-body');
  if (body && !$('resetBar')) {
    const bar = document.createElement('div');
    bar.className = 'reset-bar';
    bar.id = 'resetBar';
    bar.hidden = true;
    const cnt = document.createElement('span');
    cnt.className = 'reset-count';
    cnt.id = 'resetCount';
    cnt.textContent = '已改动 0 项';
    const rb = document.createElement('button');
    rb.type = 'button';
    rb.className = 'btn';
    rb.id = 'resetAllBar';
    rb.textContent = '全部恢复默认';
    bar.appendChild(cnt);
    bar.appendChild(rb);
    body.appendChild(bar);
  }
  ['resetAllBar', 'setResetAll'].forEach((id) => {
    const btn = $(id);
    if (!btn || btn._ktArmed) return;
    btn._ktArmed = true;
    const base = btn.textContent;
    let armed = false, timer = 0;
    const disarm = () => { armed = false; clearTimeout(timer); btn.textContent = base; btn.classList.remove('armed'); };
    btn.addEventListener('click', () => {
      if (!armed) {
        armed = true;
        btn.textContent = '再点一次确认恢复';
        btn.classList.add('armed');
        clearTimeout(timer);
        timer = setTimeout(disarm, 3000);
        return;
      }
      disarm();
      resetAllSettings();
    });
  });
  if (syncers) syncers.push(refreshResetUI);
}

/* ---------- 外观页的两处补充控件（2026-12-12 十七改：三主题） ----------
 *
 * 用户的要求是「加上原生一共三个主题、能切」。所以这里把三档叫**主题**而不是布局：
 * 对使用者来说「原生 / 毛玻璃 / 影院」换的是整个应用长什么样，不是某个面板的摆法。
 *   · 主题（data-layout）＝ 骨架：顶栏/侧栏/舞台怎么摆
 *   · 配色（data-skin）  ＝ 色相：在骨架上换哪套颜色
 *   · 明暗（data-theme） ＝ 明暗值：走浅色那套还是深色那套
 * 三条轴正交，各写各的属性（见 applySettings）。行顺序按「结构 → 色相 → 明暗」排，
 * 与心智顺序一致：先决定长成什么样，再决定什么颜色。
 *
 * ⚠️ 这三块的**标记源**是 web-next/src/components/SettingsDrawer.vue，产物是
 * vendor/b-drawers.js —— 那份是编译出来的 render 函数，手改它下次构建就没了。
 * 所以正式做法是在 .vue 里补（见 patches/SettingsDrawer.vue.snippet.txt），
 * 这里做的是**幂等**的运行时补齐：已有就跳过，没有才插。幂等不只是防重复 ——
 * 等 .vue 真的补上以后，这段自动变成空操作，不需要有人记得回来删它。
 *
 * 插完立即返回，不接管任何事件：这一段只负责「让控件存在」，
 * 行为仍然交给下面那个统一的 seg(id,key) 绑定（它按 .seg 里的 button[data-v] 认值）。
 */
function widenAppearanceUI() {
  const skinSeg = $('setSkin');
  if (!skinSeg) return;

  [['celadon', '青瓷'], ['indigo', '靛蓝']].forEach(([v, label]) => {
    if (skinSeg.querySelector('[data-v="' + v + '"]')) return;
    const b = document.createElement('button');
    b.type = 'button';
    b.dataset.v = v;
    b.textContent = label;
    skinSeg.appendChild(b);
  });
  // 皮肤那行说明只写了前三种，补上后两种说人话的解释
  const rowEl = skinSeg.closest('.row');
  const em = rowEl && rowEl.querySelector('.row-label em');
  if (em && em.textContent.indexOf('青瓷') < 0) {
    em.textContent += '；青瓷＝青绿冷调；靛蓝＝深蓝紫，夜里不刺眼';
  }
  /* 2026-12-17 用户定：「配色」行名改为「原生配色」（内置那 5 套配色）。
     改 .row-label 里的文本节点而不是整块 innerHTML —— 说明 <em> 是 Vue 渲染的，重写会把监听外的结构冲掉。 */
  if (rowEl) {
    const lab = rowEl.querySelector('.row-label');
    if (lab) {
      Array.prototype.forEach.call(lab.childNodes, (n) => {
        if (n.nodeType === 3 && /配色/.test(n.nodeValue) && !/原生配色/.test(n.nodeValue)) {
          n.nodeValue = n.nodeValue.replace('配色', '原生配色');
        }
      });
    }
  }

  /* 2026-12-17 用户定：05 卡片与 07 沉浸已移除，主题行只留 原生 / 深色 / 影院 / TV。
     顺序：原生 → 深色 → 影院 → TV。
     幂等：已存在的按钮跳过，所以面板重开 / 部分存在都不会重复注入。 */
  let layoutSeg = $('setLayout');
  if (!layoutSeg && rowEl && rowEl.parentNode) {
    // 插在配色行**之前**：主题是第一等公民，配色是它上面的着色
    rowEl.insertAdjacentHTML('beforebegin', [
      '<div class="row"><div class="row-label">主题',
      '<em>原生＝双轨导航；深色＝石墨深色 + 频道库抽屉；影院＝画面铺满整窗；TV＝十尺大预览台（遥控五键）</em>',
      '<em id="setLayoutNote" class="row-note" hidden>窗口宽度需 ≥ 961px 才生效；当前窗口自动按「原生」显示</em>',
      '</div><div class="seg" id="setLayout"></div></div>'
    ].join(''));
    layoutSeg = $('setLayout');
  }
  if (layoutSeg) {
    [['classic', '原生'], ['focus', '深色'], ['cinema', '影院'], ['tv', 'TV']].forEach(([v, label]) => {
      if (layoutSeg.querySelector('[data-v="' + v + '"]')) return;
      const b = document.createElement('button');
      b.type = 'button';
      b.dataset.v = v;
      b.textContent = label;
      layoutSeg.appendChild(b);
    });
  }

  // 十八改：原来这里给「明暗」行补一条"影院强制深色"的说明。现在影院固定深色，
  // 整行直接隐藏（见 updateThemeAvailability），说明位一起撤掉 —— 留着就是死标记。
  updateThemeAvailability();
  // 窗口跨过 961px 时可用态要跟着变（拖窄了主题变灰、拖宽了恢复）
  if (!widenAppearanceUI._onResize) {
    widenAppearanceUI._onResize = true;
    let rt = 0;
    window.addEventListener('resize', () => {
      clearTimeout(rt);
      rt = setTimeout(updateThemeAvailability, 160);
    });
  }
}

/* 主题行的**可用态**（不是选中态 —— 选中态归 seg 的 sync 管）。
 *
 * 唯一要处理的是「切了也不会有任何事」的那种情况：
 *   窗口 ≤960px 时整套变体几何都关在 @media (min-width:961px) 里，
 *   切过去 CSS 一条都不命中。与其让人以为坏了，不如灰掉并写明门槛。
 *
 * 十八改：原来是「影院下把浅色/跟随系统灰掉」，现在毛玻璃也固定深色了，
 * 继续一颗颗灰下去等于留一排永远点不动的按钮 —— 直接把「明暗」整行**隐藏**。
 * 隐藏的是行，不是功能：settings.theme 照旧存着，退出变体主题就回来。
 * 只改 disabled / hidden，不动 .on —— 选中态与可用态是两件事，
 * 混在一个函数里早晚互相踩。 */
function updateThemeAvailability() {
  const seg = $('setLayout');
  const narrow = window.innerWidth <= 960;
  if (seg) {
    seg.querySelectorAll('button').forEach((b) => {
      const off = narrow && b.dataset.v !== 'classic';
      b.disabled = off;
      b.title = off ? '窗口宽度 ≥ 961px 才生效（窄窗口自动用原生版式）' : '';
    });
  }
  const note = $('setLayoutNote');
  if (note) note.hidden = !narrow;

  const themeSeg = $('setTheme');
  const themeRow = themeSeg && themeSeg.closest('.row');
  const darkOnly = typeof settings !== 'undefined' && ['cinema', 'focus', 'tv'].indexOf(settings.layout) >= 0;
  if (themeRow) themeRow.hidden = darkOnly;
}

function bindSettingsUI() {
  window.__bindDone = true; // 自检标记：绑定流程是否跑过
  // SET-VIEW：齿轮 = 切换视图（开着再点回播放）；捕获兜底先执行并置 e.__ktViewToggled，
  // 主监听看到标记就跳过 —— 同一次点击只会翻一次（不是「开一次 + 关一次」）
  $('settingsBtn').addEventListener('click', (e) => {
    if (e && e.__ktViewToggled) return;
    toggleSettingsView();
  });
  $('settingsClose').addEventListener('click', (e) => {
    if (e && e.__ktViewToggled) return;
    setSettingsOpen(false);
  });
  $('settingsScrim').addEventListener('click', (e) => {
    if (e.target === $('settingsScrim')) setSettingsOpen(false);
  });

  // 兜底：捕获阶段再挂一次——即使上面某个处理器抛错或别处 stopPropagation，
  // 点齿轮、点关闭、点遮罩依然有效（避免「设置弹不出来」再次发生）
  if (!window.__settingsFallback) {
    window.__settingsFallback = true;
    document.addEventListener('click', (e) => {
      const t = e.target && e.target.closest ? e.target.closest('#settingsBtn, #settingsClose') : null;
      const sc = $('settingsScrim');
      if (!sc) return;
      if (t) {
        e.__ktViewToggled = true;
        if (t.id === 'settingsBtn') toggleSettingsView();
        else setSettingsOpen(false);
        return;
      }
      if (e.target === sc) setSettingsOpen(false);
    }, true);
  }

  // 已生效高亮（只绑一次；视图态的 Esc 复位在 00-core closeDrawer 里）
  if (!window.__settingsLiveBound) {
    window.__settingsLiveBound = true;
    bus.on(EV.settingsChanged, (patch) => markSettingsApplied(patch));
  }

  // 以下是设置项绑定：任何一项缺元素都不该拖垮面板本身
  try {
    // 分类栏先上：后面那些 syncers 会改控件状态，但它们不关心当前在哪一页
    setupSettingsTabs();
    // 补齐外观页的皮肤档与「布局」行。必须在下面 seg() 之前跑：
    // seg() 在绑定时就读一遍 box.querySelectorAll('button') 建立 sync 闭包，
    // 晚插的按钮既收不到点击、也不会被高亮。
    widenAppearanceUI();
    // 每个控件把「按当前 settings 刷新自身显示」的闭包登记进来，
    // 面板打开时统一跑一遍 —— 菜单里改了设置，面板打开也要显示对
    const syncers = (window.__settingsSyncers = window.__settingsSyncers || []);
    // cast（SET-VIEW）：recDur / bookRemind 是 number 键，seg 的 dataset 是字符串 —— 存回时转数字，
    // 比对统一 String() 以免「30」与 30 不相等导致按钮不亮
    const seg = (id, key, cast) => {
    const box = $(id);
    if (!box) return;
    const sync = () => box.querySelectorAll('button').forEach((b) =>
      b.classList.toggle('on', String(b.dataset.v) === String(settings[key])));
    box.addEventListener('click', (e) => {
      const b = e.target.closest('button');
      if (!b) return;
      saveSettings({ [key]: cast ? cast(b.dataset.v) : b.dataset.v });
      sync();
    });
    sync();
    syncers.push(sync);
  };
  seg('setTheme', 'theme');
  seg('setSkin', 'skin');
  seg('setLayout', 'layout');
  /* 切主题顺带把侧栏收起来（十八改）：毛玻璃/影院里侧栏是**抽屉**，默认关着 ——
     否则切过去第一眼看到的是浮在画面上的抽屉，而不是画面。
     不这么做就得让 applySettings 每次都强制收起，那用户手动展开后一改别的设置
     又会被收回去，比现在更烦。这里是"切换这个动作"带来的副作用，语义清楚。 */
  const layoutBox = $('setLayout');
  if (layoutBox) {
    layoutBox.addEventListener('click', (e) => {
      const b = e.target.closest && e.target.closest('button');
      if (!b || b.disabled) return;
      /* 深色（focus）的抽屉与影院的浮层默认收起（focus 的抽屉走 body.lib-open，与 rail-collapsed 无关） */
      saveSettings({ railCollapsed: ['cinema', 'focus'].indexOf(b.dataset.v) >= 0 });
    });
  }
  // 面板打开时也重算一次可用态：窗口可能是在面板关着的时候被拖窄/拖宽的
  syncers.push(updateThemeAvailability);
  seg('setDensity', 'density');
  // 应用图标（2026-12-15 自选；2026-12-16 两行各 8 个）：浅色行 #setAppIconLight → settings.appIconLight、
  // 深色行 #setAppIconDark → settings.appIconDark，值是图稿 id（g0-light … g3-dark）；两个键互相独立，
  // 每行都能从 8 个图稿里任选。applySettings 末尾的 pushDockTheme 按当前明暗取对应的那个键，
  // 拆成组下标 + 图稿明暗下发原生换 Dock 图标。缩略图 src 归 syncAppIconThumbs（与明暗无关）。
  seg('setAppIconLight', 'appIconLight');
  seg('setAppIconDark', 'appIconDark');
  syncers.push(syncAppIconThumbs);

  const sw = (id, key) => {
    const el = $(id);
    if (!el) return;
    const sync = () => el.setAttribute('aria-checked', String(!!settings[key]));
    el.addEventListener('click', () => {
      saveSettings({ [key]: !settings[key] });
      sync();
    });
    sync();
    syncers.push(sync);
  };
  sw('setResume', 'resume');
  sw('setHwdec', 'hwdec');
  seg('setHq', 'hq');

  // 控制条上的「画质」按钮：三档循环 关 → 标准 → 锐化 → 关
  // 与设置面板同一个 settings.hq，走 saveSettings → applySettings → applyVideoQuality
  const hqBtn = $('hqBtn');
  if (hqBtn) {
    hqBtn.addEventListener('click', () => {
      const lv = hqLevel();
      const next = lv === 'off' ? 'std' : (lv === 'std' ? 'sharp' : 'off');
      saveSettings({ hq: next });
    });
  }
  sw('setFavOnly', 'favOnly');
  sw('setNameSort', 'nameSort');
  sw('setHotkeys', 'hotkeys');
  sw('setAutoCheck', 'autoCheck');
  sw('setAutoInstall', 'autoInstall');
  // 录制页两行默认配置（SET-VIEW，原型 ④）：值是数字（见 01-settings 归一与 04-数据契约）
  seg('setRecDur', 'recDur', Number);
  seg('setBookRemind', 'bookRemind', Number);

  // 「播放源」区块：列表 + 添加表单（内置源只能启用/停用，自定义源可增删）
  bindSourceManager(syncers);

  // 「服务端点」区块：一起看服务地址 / 一起看网页地址 / 央视频中继地址（界面里的唯一配置入口，保存即生效）
  bindEndpointSection(syncers);

  /* 设置面板里的「更新播放源」（2026-12-23 改）：
     以前是关掉设置视图再点隐藏 #update，进度写进早已删除的 #updStatus —— 用户体感就是
     「点完直接跳回播放页，不知道有没有在更新」。现在留在设置页，把进度就地写在按钮这一行下面。
     更新范围与隐藏按钮同口径：启用中且带远程地址的源（停用源不拉）。 */
  $('setUpdateSources').addEventListener('click', async (ev) => {
    const btn = ev.currentTarget;
    const row = btn.closest ? btn.closest('.row') : null;
    let box = $('setUpdateStatus');
    if (!box) {
      box = document.createElement('div');
      box.id = 'setUpdateStatus';
      box.className = 'src-msg';
      box.setAttribute('role', 'status');
      box.style.marginTop = '6px';
      box.style.whiteSpace = 'pre-wrap';
      if (row && row.parentNode) row.parentNode.insertBefore(box, row.nextSibling);
      else if (row) row.appendChild(box);
    }
    const remote = (typeof enabledSources === 'function' ? enabledSources() : [])
      .filter((s) => s && s.url);
    btn.disabled = true;
    box.textContent = remote.length
      ? '准备更新：' + remote.map((s) => s.name).join(' / ')
      : '没有可更新的远程源（内置源随包发布，不参与更新）';
    try {
      if (remote.length && typeof runSourceUpdate === 'function') {
        await runSourceUpdate(remote, box);
      }
    } finally {
      btn.disabled = false;
    }
  });

  // 关于里的「检查更新」：不关面板，直接把结果写进版本详情
  $('setCheckUpdate').addEventListener('click', () => { $('checkupd').click(); });
  // 「关于」页的那颗（2026-12-24 加 #aboutCheckUpdate）：与上面同一颗隐藏载体，
  // 走同一条检查/安装路径；文案与禁用态由 18-app-update.js 的 setUpdateText 同步写。
  const aboutCheckBtn = $('aboutCheckUpdate');
  if (aboutCheckBtn) aboutCheckBtn.addEventListener('click', () => { $('checkupd').click(); });

  // 配置文件：导出 / 导入 / 显示位置（2026-12-12 十四改）
  bindConfigFileSection();

  /* 日志与诊断（2026-12-24 日志体系 P1 #12）：诊断模式 / 导出诊断包 / 查看日志 / 清空日志。
     注入的 DOM 必须在 setupSettingSearch / setupSettingResets 之前落地，那两处会走一遍现有行。 */
  bindDiagSection(syncers);
  // 央视频「时移直播」开关（2026-12-27）：同样运行时注入，必须在 setupSettingResets 之前落地
  bindYspTimeshiftSection(syncers);

  /* 「打开我的任务 →」（SET-VIEW 2026-12-16，录制页尾；取代原预约页的 #bookOpenList）：
     设置里只放配置，任务清单与新建都在侧栏铃铛「我的任务」面板。先关设置再开浮层 ——
     两个抽屉同时开着时 Esc 关的是 DRAWER_IDS 里靠前的 notifyScrim，设置会留在屏幕上当背景。
     ⚠️ 绑定放在这里而不是 60/62：那颗键长在设置面板里，62/60 一旦调 setSettingsOpen 就会形成
     「62-book → 17-settings-ui → 31 → 36 → 62-book」的静态环（layers.test.js 会红）。 */
  const recOpenBtn = $('recOpenTasks');
  if (recOpenBtn) recOpenBtn.addEventListener('click', () => {
    setSettingsOpen(false);
    openNotifyDrawer('rec');
  });

  /* SET-V2：搜索、逐项重置、底栏与危险区的全部恢复默认。必须在所有 seg/sw 绑定与
     widenAppearanceUI 之后（#setLayout 行是那里插入的，晚于它注入会漏掉那一行的 ↺）。 */
  setupSettingSearch();
  setupSettingResets();
  bindResetButtons(syncers);
  // 录制格式 / 录制后压缩：点击后下一拍重算改动计数（60-rec 自己的处理器可能晚于本监听器运行）
  ['recFormat', 'recCompress'].forEach((id) => {
    const el = $(id);
    if (el) el.addEventListener('click', () => setTimeout(refreshResetUI, 0));
  });
  refreshResetUI();

  // 当前版本详情（原生桥启动时注入 window.__appVersion）
  if (window.__appVersion) {
    $('aboutVersionDetail').textContent = 'v' + window.__appVersion + ' · 更新源：阿里云 OSS';
  }

  // 无内嵌内核时隐藏播放设置与控制条上的画质开关（网页版不涉及 mpv）
  if (!hasEmbeddedPlayer) {
    $('setPlaySection').hidden = true;
    // SET-V2：硬件解码拆进了高级折叠（#setHwdecBox），与播放内核同属内嵌播放器能力
    const hwBox = $('setHwdecBox');
    if (hwBox) hwBox.hidden = true;
    // 时移直播走 App 内 /ysp 中继，网页版没有这条路由
    const yspSec = $('setYspSection');
    if (yspSec) yspSec.hidden = true;
    const hqb2 = $('hqBtn');
    if (hqb2) hqb2.hidden = true;
  }
  } catch (e) { console.warn('设置项绑定部分失败：', e); }
}

/* ---------- 「配置文件」区块（2026-12-12 十四改） ----------
 *
 * 用户要求「设置内容要可以保存为配置文件，更新应用后配置仍然保存」。
 * 常驻那一份由 32-prefs-domain 写到 ~/Library/Application Support/top.wusi321.nemo/playlists/
 * user-prefs.json（App 的用户数据区，更新只换包内前端，不碰它），这里只管三个动作：
 *   导出… → 把当前全量配置交给原生，走系统「存储为」面板存一份副本
 *   导入… → 原生读一份 json 回来，覆盖当前设置 + 收藏 + 最近观看
 *   显示位置 → 访达里选中那个文件（文件还没生成就打开目录）
 *
 * ⚠️ 网页版没有原生桥：三个按钮一片灰 + 路径写「仅在桌面 App 内可用」。
 * 不做成 hidden —— 灰着比消失更诚实（用户能看出「这是 App 才有的功能」，而不是「找不到入口」）。
 * ⚠️ 导入是**覆盖**，不需要二次确认框：面板里点的是「导入…」，系统文件选择器本身
 * 就是一道确认（选完才生效），再弹一层只会让人多点一次。
 */
function bindConfigFileSection() {
  const pathEl = $('cfgPath');
  const pick = (body) => new Promise((resolve, reject) => {
    nativeBridge.postMessage(body).then(resolve, reject);
  });
  const cfgButtons = ['cfgExport', 'cfgImport', 'cfgReveal'].map((id) => $(id)).filter(Boolean);
  const hasBridge = typeof nativeBridge !== 'undefined' && nativeBridge && !!nativeBridge.postMessage;

  if (pathEl) {
    pathEl.textContent = hasBridge
      ? 'user-prefs.json（应用数据目录）'
      : '仅在桌面 App 内可用（网页版存浏览器本地）';
    pathEl.title = hasBridge
      ? '~/Library/Application Support/top.wusi321.nemo/playlists/user-prefs.json'
      : '';
  }
  if (!hasBridge) {
    cfgButtons.forEach((b) => { b.disabled = true; });
    return;
  }

  const exportBtn = $('cfgExport');
  if (exportBtn) {
    exportBtn.addEventListener('click', async () => {
      // 先把内存里的最新状态写一趟盘，再拿同一份 payload 去导出 —— 否则用户刚改完
      // 就在 400ms 节流窗口内点导出，导出的会是「上一次的配置」
      flushPrefsToDisk();
      const content = JSON.stringify(configPayload(), null, 2);
      try {
        const r = await pick({ action: 'config-export', content });
        if (r && r.cancelled) return;
        if (r && r.path && pathEl) pathEl.textContent = r.path;
        toast(r && r.path ? '已导出配置：' + r.path.split('/').pop() : '已导出配置');
      } catch (e) { toast('导出失败：' + errText(e)); }
    });
  }

  const importBtn = $('cfgImport');
  if (importBtn) {
    importBtn.addEventListener('click', async () => {
      try {
        const r = await pick({ action: 'config-import' });
        if (!r || r.cancelled) return;
        const data = JSON.parse(r.content);
        applyConfigFile(data);
        toast('已导入配置');
        if (pathEl) pathEl.textContent = 'user-prefs.json（已导入 ' + (r.path || '').split('/').pop() + '）';
      } catch (e) { toast('导入失败：' + errText(e)); }
    });
  }

  const revealBtn = $('cfgReveal');
  if (revealBtn) {
    revealBtn.addEventListener('click', async () => {
      flushPrefsToDisk();   // 先确保文件存在，否则访达只会打开目录
      try {
        const r = await pick({ action: 'config-reveal' });
        if (r && r.path && pathEl) { pathEl.textContent = r.path; pathEl.title = r.path; }
      } catch (e) { toast('打不开位置：' + errText(e)); }
    });
  }
}

/* ---------- 「日志与诊断」区块（日志体系 P1 #12） ----------
 *
 * 四件东西：诊断模式（下次启动生效）、导出诊断包、查看最近日志、清空日志。
 *
 * 为什么是**运行时注入**而不是去改 vue 源：设置面板的标记源是
 * web-next/src/components/drawers/SettingsDrawer.vue，产物 web/vendor/b-drawers.js
 * 有 tools/test/b-vendor-fresh.test.js 的 sha256 闸门，而本仓没有 node_modules
 * （跑不了 `npm run build:all`）。做法与 widenAppearanceUI / bindResetButtons 同款：
 * **幂等**补齐 —— 已有就跳过，等 .vue 真补上之后这段自动变空操作，不需要谁记得回来删。
 *
 * 三条纪律：
 *   · 诊断模式的**真值在原生侧**（native-prefs.json 的 diagMode，log::config::resolve 读它）
 *     —— 网页不另存一份。每次打开面板都问一次原生，不给「设置里显示开了、其实没开」留缝。
 *   · 导出 / 查看 / 清空都只走桥（diag-export / log-tail / log-clear），不认识任何业务模块。
 *   · 网页版（没有原生桥）四个控件一律灰着 + 一个说明 title —— 灰着比消失诚实
 *     （与 bindConfigFileSection 同一口径：让用户看出「这是 App 才有的功能」）。
 * 清空日志进「数据操作」危险区：那里才有 .btn.danger 的红描边与 .armed 二次确认样式。
 */
/* ---------- 央视频「时移直播」开关（2026-12-27，实验性） ----------
 *
 * 对齐 akiralereal/iptv v5.30：实时直播在某些网络下播几分钟就被拒时，可改走官方时移通道
 * （取票 playbacktime 改成当前 -20 秒，见 src-tauri/src/relay/ysp.rs）。和 bindDiagSection
 * 同款运行时注入：设置面板标记源是 web-next 的 SettingsDrawer.vue，产物 b-drawers.js 有
 * sha256 闸门，所以幂等补齐（已有就跳过）；只改 settings.yspTimeshift，地址改写由
 * 04-playurl 的 resolvePlayUrl 读取开关完成。
 */
function bindYspTimeshiftSection(syncers) {
  const pane = document.querySelector('#settingsScrim .spane[data-spane="play"]');
  if (!pane) return;
  if (!pane.querySelector('#setYspSection')) {
    const sec = document.createElement('div');
    sec.className = 'settings-section';
    sec.id = 'setYspSection';
    sec.innerHTML = [
      '<div class="section-label">央视频</div>',
      '<div class="row">',
      '  <div class="row-label">时移直播（实验性）<em>实时直播播几分钟就被拒时可试：改走官方时移通道，画面比直播晚一分多钟。只对央视频线路生效；正在播的台停播重开后才按新设置走，部分频道或节目不支持时播不了，请改回关闭</em></div>',
      '  <button class="switch" id="setYspTimeshift" role="switch" aria-checked="false" aria-label="时移直播" type="button"><span></span></button>',
      '</div>',
    ].join('');
    const hw = pane.querySelector('#setHwdecBox');
    pane.insertBefore(sec, hw || null);
  }
  const sw = document.getElementById('setYspTimeshift');
  if (!sw || sw._yspTsBound) return;
  sw._yspTsBound = true;
  const sync = () => sw.setAttribute('aria-checked', String(!!settings.yspTimeshift));
  sw.addEventListener('click', () => {
    saveSettings({ yspTimeshift: !settings.yspTimeshift });
    sync();
  });
  sync();
  if (syncers) syncers.push(sync);
}

function bindDiagSection(syncers) {
  const pane = document.querySelector('#settingsScrim .spane[data-spane="data"]');
  if (!pane) return;

  if (!pane.querySelector('#diagSection')) {
    const sec = document.createElement('div');
    sec.className = 'settings-section';
    sec.id = 'diagSection';
    /* 日志框的样式走内联：theme.css 是构建产物（改不了），而 .settings-section 里没有
       「多行文本块」这类；只用了既有 token（--color-line / --surface-2 / --radius-card），
       没有新颜色，也字面上只影响这一个节点。 */
    sec.innerHTML = [
      '<div class="section-label">日志与诊断</div>',
      '<div class="row">',
      '  <div class="row-label">诊断模式<em>下次启动生效；把日志级别降到 DEBUG，排查前先开它</em></div>',
      '  <button class="switch" id="setDiagMode" role="switch" aria-checked="false" aria-label="诊断模式" type="button"><span></span></button>',
      '</div>',
      '<div class="row">',
      '  <div class="row-label">导出诊断包<em>日志与配置概要（不含明文密码、不含上传）打成 zip，报问题时随包发来</em></div>',
      '  <button class="btn" id="diagExport" type="button">导出诊断包…</button>',
      '</div>',
      '<div class="row">',
      '  <div class="row-label">最近日志<em>tick.log 末尾 50 行，看得到刚才那次失败的前因后果</em></div>',
      '  <button class="btn" id="logTailBtn" type="button">查看日志</button>',
      '</div>',
      '<pre id="diagLogBox" hidden tabindex="0" aria-label="最近日志"',
      '       style="margin:0 16px 14px;padding:10px 12px;max-height:220px;overflow:auto;',
      '              border:1px solid var(--color-line);border-radius:var(--radius-card);',
      '              background:var(--color-surface-2);color:var(--color-ink-2);',
      '              font-size:var(--text-meta);line-height:1.5;white-space:pre-wrap;word-break:break-all"></pre>',
    ].join('');
    const dz = pane.querySelector('.danger-zone');
    pane.insertBefore(sec, dz || null);
  }

  /* 清空日志（破坏性）→ 追加到危险区的设置块末尾，继承 .btn.danger / .armed 那一套。
     textContent 由按钮自己改（二次确认要换文案），所以这里只建节点不写死状态。 */
  if (!document.getElementById('logClearBtn')) {
    const dzSec = pane.querySelector('.danger-zone .settings-section');
    if (dzSec) {
      const row = document.createElement('div');
      row.className = 'row';
      row.innerHTML = [
        '<div class="row-label">清空日志<em>删除全部日志文件（含崩溃记录与轮转文件）；不可撤销</em></div>',
        '<button class="btn danger" id="logClearBtn" type="button">清空日志</button>',
      ].join('');
      dzSec.appendChild(row);
    }
  }

  const sw = document.getElementById('setDiagMode');
  const exportBtn = document.getElementById('diagExport');
  const tailBtn = document.getElementById('logTailBtn');
  const clearBtn = document.getElementById('logClearBtn');
  const box = document.getElementById('diagLogBox');
  const hasBridge = typeof nativeBridge !== 'undefined' && nativeBridge
    && typeof nativeBridge.postMessage === 'function';

  if (!hasBridge) {
    [sw, exportBtn, tailBtn, clearBtn].forEach((b) => {
      if (!b) return;
      b.disabled = true;
      if (!b.title) b.title = '仅在桌面 App 内可用（网页版没有本地日志）';
    });
    if (sw) sw.style.opacity = '.4';
    return;
  }

  /* 诊断模式：开面板就问一次原生（真值在 native-prefs.json），问不到就保持上一次的显示。 */
  if (sw && !sw._diagBound) {
    sw._diagBound = true;
    sw.addEventListener('click', () => {
      const next = sw.getAttribute('aria-checked') !== 'true';
      sw.setAttribute('aria-checked', String(next));     // 先给按压反馈，失败再翻回
      nativeBridge.postMessage({ action: 'diag-mode', on: next }).then((r) => {
        const on = !!(r && r.on);
        sw.setAttribute('aria-checked', String(on));
        toast('诊断模式已' + (on ? '开启' : '关闭') + '，下次启动生效');
      }).catch((e) => {
        sw.setAttribute('aria-checked', String(!next));
        toast('诊断模式设置失败：' + errText(e));
      });
    });
  }
  if (sw) {
    const sync = () => {
      nativeBridge.postMessage({ action: 'diag-mode' }).then((r) => {
        sw.setAttribute('aria-checked', String(!!(r && r.on)));
      }).catch(() => {});   // 读不到就保持现状：不该拿一次网络/桥的失败去改界面
    };
    sync();
    if (syncers) syncers.push(sync);
  }

  if (exportBtn && !exportBtn._diagBound) {
    exportBtn._diagBound = true;
    exportBtn.addEventListener('click', () => {
      exportBtn.disabled = true;       // 打包要读几个文件，防连点
      const done = () => { exportBtn.disabled = false; }; errExportDiag({ code: null, eventId: null }).then(done, done);
    });
  }

  if (tailBtn && !tailBtn._diagBound && box) {
    tailBtn._diagBound = true;
    tailBtn.addEventListener('click', () => {
      nativeBridge.postMessage({ action: 'log-tail', lines: 50 }).then((r) => {
        box.textContent = (r && r.text) || '（还没有日志）';
        box.hidden = false;
        if (box.scrollIntoView) box.scrollIntoView({ block: 'nearest' });
      }).catch((e) => {
        box.textContent = '读日志失败：' + errText(e);
        box.hidden = false;
      });
    });
  }

  if (clearBtn && !clearBtn._diagBound) {
    clearBtn._diagBound = true;
    /* 两次点击确认（与 #setResetAll / #resetAllBar 同一套手势）：首次点变「再点一次确认清空」
       并挂 .armed，3 秒不点自动解除。删除不可撤销，所以不做一步到位。 */
    let armed = false, timer = 0;
    const disarm = () => {
      armed = false;
      clearTimeout(timer);
      clearBtn.textContent = '清空日志';
      clearBtn.classList.remove('armed');
    };
    clearBtn.addEventListener('click', () => {
      if (!armed) {
        armed = true;
        clearBtn.textContent = '再点一次确认清空';
        clearBtn.classList.add('armed');
        clearTimeout(timer);
        timer = setTimeout(disarm, 3000);
        return;
      }
      disarm();
      nativeBridge.postMessage({ action: 'log-clear' }).then(() => {
        toast('日志已清空');
        if (box) { box.hidden = true; box.textContent = ''; }
      }).catch((e) => { toast('清空日志失败：' + errText(e)); });
    });
  }
}

/* 导入的落地点：设置走 saveSettings（→ 广播 → applySettings），收藏/历史走 savePrefs。
 * 只认认识的键：文件可能是旧版本写的或手工编辑过，多出来的键不往 settings 上挂。 */
function applyConfigFile(data) {
  if (!data || typeof data !== 'object') throw new Error('不是有效的配置文件');
  if (data.settings && typeof data.settings === 'object' && !Array.isArray(data.settings)) {
    const patch = {};
    Object.keys(settings).forEach((k) => {
      if (Object.prototype.hasOwnProperty.call(data.settings, k)) patch[k] = data.settings[k];
    });
    saveSettings(patch);
  }
  if (Array.isArray(data.favs) || Array.isArray(data.history)) {
    if (Array.isArray(data.favs)) stateW.favs(data.favs);
    if (Array.isArray(data.history)) stateW.history(data.history);
    savePrefs();                       // 落 localStorage + 节流写盘
    bus.emit(EV.prefsChanged, { from: 'import' });
  }
  // 「上一次看的节目」跟着一起导入，否则换机器导入完还得自己找台
  if (data.last && typeof data.last === 'object' && data.last.url) {
    try { store.setJson(STORE_KEYS.last, data.last); } catch (e) {}
  }
  if (typeof syncSettingsUI === 'function') syncSettingsUI();
}

/* ---------- 「服务端点」区块（2026-12-08 补；2026-12-20 扩成多键） ----------
 *
 * 界面上的端点入口，都在「设置 › 智能 › 高级设置」的 #advWatch 折叠里：
 *   watchApi  一起看服务地址（2026-12-08）—— token 签发 / 房间服务地址
 *   watchWeb  一起看网页地址（2026-12-20）—— 邀请链接的网页基址；缺省 https 同源，否则只发房间码
 *   yspRelay  央视频中继地址（2026-12-20）—— 网页版 /ysp/<台>.m3u8 的中继前缀；缺省不改写
 * 上一版只在源码 / localStorage 层留了口子，界面上无处可填 —— 用户点「一起看」只看到一句
 * 「未配置 watchApi 端点」，等于功能不可用。桌面 App 里用户就是运维，必须有界面入口，
 * 且保存后立刻生效。
 *
 * 「清除」= 删掉本地覆盖，而不是存一个空串：删掉才会回落到部署默认值。
 * 面板要如实区分三种状态（用户值 / 部署默认 / 全空），
 * 否则用户清完不知道到底是停用了还是回落了。
 * 三个输入共用一个保存按钮：只写「输入值 ≠ 当前生效值」的键，没动的键不落盘 ——
 * 否则冲着部署默认值点一次保存，会把注入层悄悄拷成用户值，来源就从 injected 变成 user。
 */
function bindEndpointSection(syncers) {
  const first = $('epWatchApi');
  if (!first) return;
  const msg = $('epMsg');
  // 显示名在本层给，00-config 不认识具体业务
  const FIELDS = [
    { id: 'epWatchApi', key: 'watchApi', label: '一起看服务地址', example: 'http://192.168.1.10:7882' },
    { id: 'epWatchWeb', key: 'watchWeb', label: '一起看网页地址', example: 'https://watch.example.com' },
    { id: 'epYspRelay', key: 'yspRelay', label: '央视频中继地址', example: 'https://relay.example.com/akira/relay' },
  ];

  // 中性说明用 .hint（ink-3）而不是 .src-msg 的危险色：这不是错误，是状态
  const say = (text, isHint) => {
    if (!msg) return;
    msg.textContent = text || '';
    msg.className = 'src-msg' + (isHint ? ' hint' : '');
  };

  const sync = () => {
    const injected = [];
    for (const f of FIELDS) {
      const el = $(f.id);
      if (el) el.value = ENDPOINTS.get(f.key);
      if (ENDPOINTS.sourceOf(f.key) === 'injected') injected.push(f.label);
    }
    say(injected.length ? '带部署默认地址的项（' + injected.join('、') + '）当前用部署默认，填入新地址即覆盖' : '', true);
  };
  sync();
  syncers.push(sync);   // 面板每次打开都重刷：值可能来自用户，也可能来自部署注入

  const apply = () => {
    // 先全量校验：有一项不合法就停在那儿，不半保存
    const next = {};
    for (const f of FIELDS) {
      const el = $(f.id);
      const v = String(el ? el.value : '').trim();
      if (v && !/^https?:\/\//i.test(v)) {
        say('「' + f.label + '」要以 http:// 或 https:// 开头，例如 ' + f.example);
        if (el) { el.focus(); if (el.select) el.select(); }
        return;
      }
      next[f.key] = v;
    }
    // 只写有改动的键（见函数头注释：不把部署注入值悄悄拷成用户值）
    const changed = [];
    let persisted = true;
    for (const f of FIELDS) {
      if (next[f.key] === ENDPOINTS.get(f.key)) continue;
      const r = ENDPOINTS.save(f.key, next[f.key]);
      if (!r.persisted) persisted = false;
      let what;
      if (r.value) what = '已保存「' + f.label + '」' + (f.key === 'watchApi' ? '（下次加入一起看生效）' : '');
      else what = '已清除「' + f.label + '」' + (ENDPOINTS.sourceOf(f.key) === 'injected' ? '，回落到部署默认' : '')
        + (f.key === 'watchApi' ? '，一起看功能已停用' : '');
      changed.push(what);
    }
    sync();
    if (!changed.length) { say('没有改动', true); return; }
    // 系统拒写（Safari 无痕等）时本次会话有效、重启即失效 —— 如实说，别报「已保存」
    if (!persisted) { toast('已生效，但系统拒绝保存设置（隐私模式），重启后会丢失'); return; }
    say('', true);
    toast(changed.join('；'));
  };

  $('epSave').addEventListener('click', apply);
  for (const f of FIELDS) {
    const el = $(f.id);
    if (!el) continue;
    el.addEventListener('keydown', (e) => {
      if (e.key !== 'Enter') return;
      e.preventDefault();
      apply();   // 回车保存（输地址时不会想去点按钮）
    });
  }
  // 危险区「清除一起看地址」：只清 watchApi（其余两项各自清空输入再保存即可），
  // 单击直接生效 —— 文案已写清「之后需要重新填地址并保存」，不搞两次点击。
  const clearBtn = $('epClear');
  if (clearBtn) clearBtn.addEventListener('click', () => {
    ENDPOINTS.save('watchApi', '');
    sync();
    say('', true);
    toast(ENDPOINTS.sourceOf('watchApi') === 'injected'
      ? '已清除，回落到部署默认地址' : '已清除，一起看功能已停用');
  });
}

/* 按最新 settings 刷新面板控件（菜单里改了设置后，打开面板要看到正确状态） */
function syncSettingsUI() {
  const list = window.__settingsSyncers || [];
  for (const fn of list) { try { fn(); } catch (e) {} }
}
// 画质三档（菜单「播放 → 画质增强」）
cmds.on('hq-off', () => saveSettings({ hq: 'off' }));
cmds.on('hq-std', () => saveSettings({ hq: 'std' }));
cmds.on('hq-sharp', () => saveSettings({ hq: 'sharp' }));
cmds.on('theme-light', () => saveSettings({ theme: 'light' }));
cmds.on('theme-dark', () => saveSettings({ theme: 'dark' }));
cmds.on('theme-system', () => saveSettings({ theme: 'system' }));
cmds.on('density-normal', () => saveSettings({ density: 'normal' }));
cmds.on('density-compact', () => saveSettings({ density: 'compact' }));
cmds.on('favonly', () => saveSettings({ favOnly: !settings.favOnly }));
cmds.on('resume', () => saveSettings({ resume: !settings.resume }));
cmds.on('hwdec', () => saveSettings({ hwdec: !settings.hwdec }));
// 菜单 V2（2026-12-17）：外观 › 主题 / 配色，播放 › 按名称排序，任务 › 默认时长 / 开播提醒
cmds.on('layout-classic', () => saveSettings({ layout: 'classic' }));
cmds.on('layout-focus', () => saveSettings({ layout: 'focus' }));
cmds.on('layout-cinema', () => saveSettings({ layout: 'cinema' }));
cmds.on('layout-tv', () => saveSettings({ layout: 'tv' }));
cmds.on('skin-default', () => saveSettings({ skin: 'default' }));
cmds.on('skin-graphite', () => saveSettings({ skin: 'graphite' }));
cmds.on('skin-paper', () => saveSettings({ skin: 'paper' }));
cmds.on('skin-celadon', () => saveSettings({ skin: 'celadon' }));
cmds.on('skin-indigo', () => saveSettings({ skin: 'indigo' }));
cmds.on('name-sort', () => saveSettings({ nameSort: !settings.nameSort }));
cmds.on('recdur-0', () => saveSettings({ recDur: 0 }));
cmds.on('recdur-30', () => saveSettings({ recDur: 30 }));
cmds.on('recdur-60', () => saveSettings({ recDur: 60 }));
cmds.on('recdur-120', () => saveSettings({ recDur: 120 }));
cmds.on('remind-0', () => saveSettings({ bookRemind: 0 }));
cmds.on('remind-3', () => saveSettings({ bookRemind: 3 }));
cmds.on('remind-5', () => saveSettings({ bookRemind: 5 }));

/* 菜单 V2：各菜单尾部的「…设置…」直达设置面板对应分类（data-stab）。 */
function openSettingsPane(id) {
  if (typeof setSettingsOpen === 'function') setSettingsOpen(true);
  if (typeof showSettingsTab === 'function') showSettingsTab(id);
}
cmds.on('settings-appearance', () => openSettingsPane('appearance'));
cmds.on('settings-play', () => openSettingsPane('play'));
cmds.on('settings-rec', () => openSettingsPane('rec'));
cmds.on('settings-smart', () => openSettingsPane('smart'));
cmds.on('settings-keys', () => openSettingsPane('keys'));

/* ---------- 打开源面板（菜单「设置 → 播放源」入口） ----------
   2026-12-08 从 20-pwa-boot.js 归位到这里：它做的是「打开设置面板 + 滚到源区块」，
   属于设置面板导航，不属于源列表渲染。放到 35-source-panel-ui.js 会形成
   35 → 17（setSettingsOpen）与 17 → 35（bindSourceManager）互咬，
   连带 31（renderSourceList 订阅）也卷进三节点环。 */
function openSourcePanel() {
  const section = $('setSrcSection');
  if (!section) return;
  setSettingsOpen(true);
  /* 十改：源区块现在住在「播放」那一页里。只滚动不切页的后果是
     「面板打开了、但眼前没有源列表」—— 用户会以为那颗菜单项坏了。 */
  if (typeof showSettingsTab === 'function') showSettingsTab('play');
  /* SET-V2：源区块收进了高级折叠（#advSources），不先展开就滚不到它 */
  const adv = section.closest ? section.closest('details.adv') : null;
  if (adv) adv.open = true;
  requestAnimationFrame(() => {
    section.scrollIntoView({ block: 'start', behavior: 'smooth' });
    section.classList.add('flash');
    setTimeout(() => section.classList.remove('flash'), 1400);
  });
}
cmds.on('sources', openSourcePanel);

/* 设置变了就把界面/内核/原生菜单勾选重新应用一次。
   saveSettings 在 00-core 只负责存盘与广播，真正"应用"的副作用留在本文件。 */
bus.on(EV.settingsChanged, () => { applySettings(); });