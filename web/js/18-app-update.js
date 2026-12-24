'use strict';
/* ---------- 应用自更新：检查 Releases + 升级按钮 + 进度显示 ----------
 *
 * 2026-12-08 从 20-pwa-boot.js（490 行、5 类职责）拆出。
 * 依赖方向单向：只依赖 00-core / 03-bridge
 * 加载顺序见 web/index.html（14 → 16 → 17 → 18 → 20），名字数字即顺序。
 *
 * 2026-12-13（十八改）补进度显示。此前整套流程只有一句「更新中，即将重启…」，而且
 * **写在 #checkupd 上** —— 那个按钮在 index.html 的 `<div hidden>` 里，用户从头到尾看不见
 * （真正可见的是设置 → 关于的 #setCheckUpdate）。60–100 MB 的包在慢网下要几分钟，
 * 界面一动不动，观感与"卡死"没有区别。
 *
 * 现在的分工：
 *   原生 AppUpdate.install 分三段回调（download 带字节数 / unzip / swap）→ 本文件下层
 *   ↓ window.__upd / window.__updErr
 *   ① 顶部 2px 进度条 #updStrip（全屏、开着设置面板都看得见）
 *   ② 设置里两颗「检查更新」按钮（数据与更新 #setCheckUpdate / 关于 #aboutCheckUpdate）的文字
 *      （下载中 42% / 正在解压… / 正在安装… / 即将重启…）
 *   ③ 版本详情行的「已下 / 总量 · 速度」，失败时还原
 * 不做「取消」：原生没有中止下载的入口，摆一颗按不动的按钮比没有更糟。
 */

/* 更新按钮的文字与禁用态。
 *
 * 为什么要写三颗：`#checkupd` 是**隐藏的状态载体**（项目里所有「更新」命令、菜单、
 * 原生自检都转发到它身上），`#setCheckUpdate` 是「设置 → 数据与更新」里那颗，
 * `#aboutCheckUpdate` 是「设置 → 关于」里那颗（2026-12-24 加，用户反馈更新入口不好找）。
 * 2026-12-13 之前只写前者 —— 写了等于没写；2026-12-24 之前漏了关于那颗 —— 点了没反应、
 * 有进度也不动，看起来就像「手动更新坏了」。
 *
 * ⚠️ 这三颗都是纯文字按钮（模板里没有子节点），可以直接写 textContent；
 * 将来若给它们加图标，必须改成 title / aria-label（写 textContent 会清空 <svg>）。 */
function setUpdateText(text, disabled) {
  for (const id of ['checkupd', 'setCheckUpdate', 'aboutCheckUpdate']) {
    const b = $(id);
    if (!b) continue;
    b.textContent = text;
    if (disabled !== undefined) b.disabled = !!disabled;
  }
}

/* 进度显示的一次性状态：origBtn / origDetail 用来在失败时把文案还原成进来之前的样子
   （可能是「检查更新」，也可能是「升级到 v1.9.6」，写死任何一个都会说谎）。 */
const updState = {
  on: false, origBtn: '', origDetail: '', sampleT: 0, sampleB: 0, speed: 0,
  /* 二十改新增：pct 留最后已知比例（收起后顶栏条要靠它继续走）；
     collapsed = 用户点了「在后台继续」，此后只更新顶栏条，不再打扰。 */
  pct: null, collapsed: false,
  /* 重入保护：一次只允许一个检查 / 一个安装请求在途。
     2026-12-19 事故：启动 8 秒自动检查 + 手动检查各自命中新版本、各发一次 install，
     两个原生安装线程互删半包，双双退到慢速源，最后校验必然失败。
     原生侧也有单飞锁（bridge.rs UPDATE_INSTALLING），这里先挡一层，连请求都不发。 */
  checking: false, installing: false,
};

const updMB = (n) => (n / 1048576).toFixed(1) + ' MB';

function updStrip(pct) {
  const strip = $('updStrip');
  if (!strip) return;
  strip.hidden = false;
  const fill = strip.querySelector('i');
  // pct === null：服务端没给 Content-Length，没有可算的比例 —— 条留着不填，
  // 只靠按钮文字说「下载中…」（进度条走到一半卡住比不显示更让人怀疑）
  if (fill) fill.style.width = pct == null ? '0%' : Math.max(0, Math.min(100, pct)) + '%';
}

function updStripHide() {
  const strip = $('updStrip');
  if (strip) strip.hidden = true;
}

/* ---------- 更新进度对话框（2026-12-12 二十改，C 版「步骤式」） ----------
 *
 * 三方分工固定下来，别再改回去：
 *   ① `#updDlg`      —— 主载体：三步 + 百分比 + 明细 + 说明，用户看的就是它
 *   ② `#updStrip`    —— **只在收起后**出现的 2px 条；两者不同时出现（同时出现会让人
 *                       以为有两个进度、互相不一致）
 *   ③ `#setCheckUpdate` / `#aboutCheckUpdate` / `#aboutVersionDetail` —— 设置里两颗
 *      检查更新按钮与版本行文案，一直跟着写（关于页那颗是 2026-12-24 加的）
 *
 * 三步对应原生三段回调（download / unzip / swap），其中 unzip 是黑盒、swap 只是替换，
 * 这两段没有可信百分比 —— 所以 `data-stage` 一到 unzip/swap，百分比数字就降成灰字、
 * 条按「下载已完成」填满，靠说明文字交代下一步在干什么。
 * `total < 0`（chunked，拿不到总长）走 unknown：条切成流动高光，只写已下载量。
 */
const UPD_TITLE = {
  download: '正在下载更新',
  unknown: '正在下载更新',
  unzip: '正在解压…',
  install: '正在安装更新',
  swap: '即将重启…',
  error: '更新失败',
};
const UPD_NOTE = {
  download: '完成后自动重启，不会打断正在看的直播',
  unknown: '服务器没给文件总长，只能显示已下载量',
  unzip: '安装包已下完，正在解压（这一步没有细分进度）',
  install: '马上运行安装程序并自动重启，画面会闪一下',
  swap: '马上重启，画面会闪一下',
  error: '重试会重新下载整个安装包（没有断点续传）',
};

/** stage: download | unknown | unzip | swap | error
 *  pctText：显示在左侧的大号比例；没有可信比例时传 '—'（不要写 0%） */
function updDlgPaint(stage, pctText, meta) {
  const d = $('updDlg');
  if (!d) return;
  d.setAttribute('data-stage', stage);
  const title = $('updDlgTitle');
  if (title) title.textContent = UPD_TITLE[stage] || UPD_TITLE.download;
  const pctEl = $('updDlgPct');
  if (pctEl) pctEl.textContent = pctText == null ? '—' : pctText;
  const metaEl = $('updDlgMeta');
  if (metaEl) metaEl.textContent = meta == null ? '' : meta;
  const note = $('updDlgNote');
  if (note) note.textContent = UPD_NOTE[stage] || UPD_NOTE.download;

  // 步骤条：1 检查（进来时已完成）· 2 下载 · 3 安装
  const cur = stage === 'download' || stage === 'unknown' ? 2 : ((stage === 'unzip' || stage === 'install') ? 3 : 0);
  const allDone = stage === 'swap';   // 替换阶段三步全绿，没有「当前」
  d.querySelectorAll('[data-upd-step]').forEach((el) => {
    const n = Number(el.getAttribute('data-upd-step')) || 0;
    el.classList.toggle('done', allDone ? true : (cur > 0 && n < cur));
    el.classList.toggle('cur', cur > 0 && n === cur);
  });

  // 进度条：error 由 CSS 直接藏；unknown 由 CSS 切成流动高光，宽度交给动画
  const fill = d.querySelector('.upd-bar > i');
  if (fill && stage !== 'unknown') {
    const w = stage === 'download' && updState.pct != null ? updState.pct : 100;
    fill.style.width = (stage === 'error' ? 0 : Math.max(0, Math.min(100, w))) + '%';
  }

  // 按钮：正常阶段只有「在后台继续」；失败给「关闭 + 重试」
  const bg = $('updDlgBg');
  const retry = $('updDlgRetry');
  const close = $('updDlgClose');
  const isErr = stage === 'error';
  if (bg) bg.hidden = isErr;
  if (retry) retry.hidden = !isErr;
  if (close) close.hidden = !isErr;
}

function updDlgShow() {
  const d = $('updDlg');
  if (!d) return;
  updState.collapsed = false;
  d.hidden = false;
  updStripHide();       // 两个入口不同时出现
}

function updDlgHide() {
  const d = $('updDlg');
  if (d) d.hidden = true;
}

/* 原生 → 网页：阶段 + 已下字节 + 总字节（total<0 = 服务端没给长度） */
window.__upd = function (stage, done, total) {
  try {
    updState.installing = true;
    updState.checking = false;
    const detail = $('aboutVersionDetail');
    if (!updState.on) {
      updState.on = true;
      const b = $('setCheckUpdate');
      updState.origBtn = (b && b.textContent) || '检查更新';
      updState.origDetail = detail ? detail.textContent : '';
      updState.sampleT = 0; updState.sampleB = 0; updState.speed = 0;
      updState.pct = null;
      updDlgShow();
    }

    if (stage === 'download') {
      // 速度按相邻样本差算（≥400ms 一个样本）：delegate 回调的间隔不均匀，
      // 拿单次 delta 算会抖成 ±50MB/s，那个数字没人敢信。
      // done 回退 = 新的一轮下载开始了（重试 / 换包），旧样本必须作废，
      // 否则第一条进度会挂着上一轮的速度（26 MB/s 那种）。
      if (done < updState.sampleB) { updState.sampleT = 0; updState.sampleB = 0; updState.speed = 0; }
      const now = Date.now();
      if (now - updState.sampleT >= 400) {
        if (updState.sampleT) {
          const dt = (now - updState.sampleT) / 1000;
          updState.speed = Math.max(0, (done - updState.sampleB) / dt);
        }
        updState.sampleT = now;
        updState.sampleB = done;
      }
      const pct = total > 0 ? Math.floor(done / total * 100) : null;
      updState.pct = pct;
      // 速度只在拿得到总量时显示：没有总量连"下到第几成"都不知道，
      // 再挂一个速度只会让人以为进度条坏了（条是空的、数字在跳）。
      const meta =
        (total > 0 ? updMB(done) + ' / ' + updMB(total) : updMB(done)) +
        (total > 0 && updState.speed > 0
          ? ' · ' + (updState.speed / 1048576).toFixed(1) + ' MB/s' : '');
      updDlgPaint(total > 0 ? 'download' : 'unknown', pct == null ? '—' : pct + '%', meta);
      // 收起之后才让顶栏条接手（两者不同时出现）
      if (updState.collapsed) updStrip(pct); else updStripHide();
      setUpdateText(pct == null ? '下载中…' : '下载中 ' + pct + '%', true);
      if (detail) detail.textContent = meta;
    } else if (stage === 'unzip') {
      // 解压是黑盒进程（unzip 没有逐块进度），只能切不确定态：条按"下载已完成"填满，
      // 文字说清下一步在干什么。
      updState.pct = 100;
      updDlgPaint('unzip', '100%', '下载完成，正在解压安装包');
      if (updState.collapsed) updStrip(100); else updStripHide();
      setUpdateText('正在解压…', true);
      if (detail) detail.textContent = '下载完成，正在解压安装包';
    } else if (stage === 'install') {
      // 方案 B（Windows）：安装包已下完并校验通过，交给安装器静默装一遍然后自动重启。
      // 这一段在原生侧只是眨眼之间（脚本拉起后 App 就退出），文案说清「马上重启」。
      updState.pct = 100;
      updDlgPaint('install', '100%', '下载完成，正在安装并自动重启');
      if (updState.collapsed) updStrip(100); else updStripHide();
      setUpdateText('正在安装…', true);
      if (detail) detail.textContent = '下载完成，正在安装并自动重启';
    } else if (stage === 'swap') {
      updState.pct = 100;
      updDlgPaint('swap', '100%', '正在替换应用，稍后会自动重启');
      if (updState.collapsed) updStrip(100); else updStripHide();
      setUpdateText('即将重启…', true);
      if (detail) detail.textContent = '正在替换应用，稍后会自动重启';
    }
  } catch (e) {
    /* 进度只是观感：任何一次 DOM 意外都不许把更新流程带崩（契约 §6） */
  }
};

/* 原生 → 网页：更新失败。老代码用 `try?` 吞掉错误，网页那颗按钮会永远停在
 * 「更新中，即将重启…」，用户只能重启 App 才知道根本没在更新。
 *
 * 二十改：失败也要**弹出来**（哪怕用户已经收起过一次）。失败是唯一需要用户做决定的
 * 那一刻 —— 只飘一个 4 秒 toast，人不在屏幕前就彻底错过了。 */
window.__updErr = function (msg) {
  try {
    updStripHide();
    setUpdateText(updState.origBtn || '检查更新', false);
    const detail = $('aboutVersionDetail');
    if (detail && updState.origDetail) detail.textContent = updState.origDetail;
    updState.on = false;
    updState.collapsed = false;
    updState.pct = null;
    // 安装线程已退出（原生在 emit updErr 之前已释放单飞锁），允许重试
    updState.installing = false;
    updState.checking = false;
    updSyncSkip();   // 失败后待装版本还在，把「跳过此版本」放回来
    updDlgShow();
    updDlgPaint('error', '—', String(msg || '未知原因'));
    if (typeof toast === 'function') toast('更新失败：' + (msg || '未知原因'));
  } catch (e) { /* 同上 */ }
};

/* 待装版本（有值时升级按钮＝「升级到 vX」，并显示「跳过此版本」）。
   放模块级是因为 __updErr（原生失败回调）和跳过逻辑都要动它。 */
let updPending = null;

/* 「跳过此版本」只在该版本待装、且没在安装时出现（数据与更新那颗 + 关于那颗同步）。 */
function updSyncSkip() {
  const show = !!(updPending && !updState.installing);
  for (const id of ['setSkipUpdate', 'aboutSkipUpdate']) {
    const b = $(id);
    if (b) b.hidden = !show;
  }
}

/* 应用自更新：检查阿里云 OSS 上的版本清单 → 可升级时按钮变成「升级到 vX.Y.Z」 */
function setupAppUpdate() {
  /* 契约 docs/ui-contract.md §6：setup* 自带 try-catch + jslog。 */
  try {
    const btn = $('checkupd');
    if (!nativeBridge) return;
    const skipBtn = $('setSkipUpdate');
    const aboutSkipBtn = $('aboutSkipUpdate');

    const reset = (text) => {
      // 先给结果，2.5 秒后回到待命文案。pending 存在时**不动** disabled ——
      // 那颗键能不能点是「有没有待装版本」决定的，不该被一次提示重置掉。
      setUpdateText(text, true);
      setTimeout(() => {
        if (updPending) setUpdateText('升级到 ' + updPending.tag);
        else setUpdateText('检查更新', false);
      }, 2500);
    };

    /** 安装请求：单飞（updState.installing），重复调用直接忽略。 */
    const startInstall = async (info) => {
      if (!info || !info.zipURL || updState.installing) return;
      updState.installing = true;
      updState.checking = false;
      updSyncSkip();   // 安装中不给跳过
      setUpdateText('准备下载…', true);
      try {
        await nativeBridge.postMessage({
          action: 'appupdate', op: 'install', tag: info.tag, url: info.zipURL,
        });
      } catch (e) {
        // 装包失败原先会让按钮永久钉在「更新中，即将重启…」——用户只能重启 App。
        // 这里复位并说明原因（契约 §7：失败提示必须带原因）。
        updState.installing = false;
        updSyncSkip();
        setUpdateText('升级到 ' + info.tag, false);
        bus.emit(EV.uiToast, { text: '更新失败：' + ((e && e.message) || e) });
        try {
          nativeBridge.postMessage({ action: 'jslog', msg: 'appupdate install: ' + ((e && e.message) || e) });
        } catch (_) {}
      }
    };

    /** silent=true：启动静默检查，命中后按设置自动安装或只标亮按钮 */
    btn._check = async function ({ silent } = {}) {
      // 正在安装 / 已有待装版本（静默定时器晚到）→ 不再重复查、更不重复装
      if (updState.installing) return null;
      if (updState.checking) return updPending;
      if (updPending) {
        if (!silent) setUpdateText('升级到 ' + updPending.tag, false);
        return updPending;
      }
      updState.checking = true;
      try {
        const r = await nativeBridge.postMessage({ action: 'appupdate', op: 'check' });
        if (r && r.current && $('aboutVersionDetail').textContent === '—') {
          $('aboutVersionDetail').textContent = 'v' + r.current + ' · 更新源：阿里云 OSS';
        }
        // Windows 阶段 1：应用内更新未实现（桥回 unsupported 字段，mac 永远不带这个字段）。
        // 不能落到下面的「已是最新」——那是假话。按钮给短提示，版本行写全原因。
        if (r && r.unsupported) {
          if (!silent) reset('暂不支持');
          const detail = $('aboutVersionDetail');
          if (detail) detail.textContent = 'v' + r.current + ' · ' + r.unsupported;
          return null;
        }
        if (!r || !r.hasUpdate || !r.zipURL) {
          if (!silent) reset('已是最新');
          return null;
        }
        // 「跳过这个版本」：只对这一个 tag 生效。静默检查完全不打扰（不标亮、不自动装）；
        // 用户手动点检查时明说已跳过；更高版本 tag 不同，照常提示。
        if (settings.skippedVersion && r.tag === settings.skippedVersion) {
          if (!silent) reset('已跳过 ' + r.tag);
          return null;
        }
        updPending = r;
        updSyncSkip();
        setUpdateText('升级到 ' + r.tag, false);
        btn.classList.add('ok');
        if (settings.autoInstall) {
          setUpdateText('自动更新中…', true);
          await startInstall(r);
        }
        return r;
      } catch (e) {
        if (!silent) reset('检查失败');
        return null;
      } finally {
        updState.checking = false;
      }
    };

    btn.addEventListener('click', async () => {
      if (updPending) {
        await startInstall(updPending);
        return; // App 会自行退出并换包重启
      }
      if (updState.checking || updState.installing) return;
      setUpdateText('检查中…', true);
      btn._check();
    });

    /* 「跳过此版本」：记下 tag 并落进 settings（导出/导入/恢复默认都跟着走），
       清掉待装版本与按钮标亮。下次检查若还是这个版本就不提示，更高版本照常。
       「数据与更新」与「关于」两颗按钮共用这一份处理。 */
    const onSkipClick = () => {
      if (!updPending || updState.installing) return;
      const tag = updPending.tag;
      updPending = null;
      saveSettings({ skippedVersion: tag });
      btn.classList.remove('ok');
      updSyncSkip();
      reset('已跳过 ' + tag);
      if (typeof toast === 'function') toast('已跳过 ' + tag + '，更高版本发布时仍会提示');
    };
    if (skipBtn) skipBtn.addEventListener('click', onSkipClick);
    if (aboutSkipBtn) aboutSkipBtn.addEventListener('click', onSkipClick);

    /* 失败态的「重试」：再走一次 install。原生没有断点续传（每次 install 都先删掉半包
       重下），所以说明文字写的是「重试会重新下载」，不能写成「接着下」——
       这类文案一旦说了假话，用户下次就不信那个百分比了。 */
    const retryBtn = $('updDlgRetry');
    if (retryBtn) {
      retryBtn.addEventListener('click', async () => {
        if (!updPending || updState.installing) return;
        await startInstall(updPending);
      });
    }
  } catch (e) {
    try {
      if (nativeBridge) nativeBridge.postMessage({ action: 'jslog', msg: 'setupAppUpdate: ' + e.message });
    } catch (_) { /* 网页版无桥 */ }
  }
}

cmds.on('checkupd', () => { const b = $('checkupd'); if (b && !b.hidden) b.click(); });
cmds.on('update', () => { const b = $('update'); if (b && !b.hidden) b.click(); });

/* 「在后台继续」与「关闭」不依赖原生，所以挂在模块级（网页版也要能点，冒烟闸门也在这里跑）。
 * 收起 = 对话框藏起来、顶栏那条 2px 接手继续走；关闭只出现在失败态，关掉就什么都不留。 */
(function wireUpdDlg() {
  try {
    const bg = $('updDlgBg');
    if (bg) {
      bg.addEventListener('click', () => {
        try {
          updState.collapsed = true;
          updDlgHide();
          updStrip(updState.pct);
        } catch (e) { /* 收不起来也不许把更新流程带崩 */ }
      });
    }
    const close = $('updDlgClose');
    if (close) {
      close.addEventListener('click', () => {
        try { updDlgHide(); updStripHide(); } catch (e) { /* 同上 */ }
      });
    }
  } catch (e) { /* 网页版无桥也要活 */ }
})();
