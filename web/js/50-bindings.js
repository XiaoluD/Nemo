'use strict';
/* ---------- 交互绑定（2026-12-16 拆成四片后的编排者） ----------
 * 50 本文件：bindAll() 编排、菜单命令登记（cmds.on）、搜索输入节流（onSearchInput / focusSearch）、
 *             收藏当前（favCurrent）、睡眠定时（setSleep）。
 * 51-keys.js：normKey / handleShortcut / 台号缓冲与 OSD / stepChannel / playNth / toggleMute
 * 52-fs.js：全屏模式（applyFsMode 等）与空闲淡出（fsWake / pbWake）
 * 53-streaminfo.js：流信息浮层（streamInfoRows / setStreamInfo / siWake）
 * 拆分口径是「只挪不改名」：函数名、状态字段、加载期副作用位置全不变，其余文件的引用点零改动。 */

/* 搜索输入节流：频道列表 600+ 行 innerHTML 全量重建（含节目搜索扫 EPG），
 * 连续按键时每键都重画既卡手又浪费；120ms 合并足够跟手（2026-12-02） */
let qDebounce = null;
/* EPG 拉取失败过一次就不再重试（避免每键都打爆源站）。只有本文件用，
 * 2026-12-08 从全局 state.epgFail 归位成模块局部。 */
let epgLoadFailed = false;

/* ⌘F / 菜单「频道 → 搜索频道」：聚焦搜索框并全选，方便直接覆盖输入 */
function focusSearch() {
  const q = $('q');
  if (!q) return;
  q.focus();
  q.select();
}

/* 收藏当前正在播的频道（菜单 ⇧⌘D）。
 * state.current 只有 url/name/group，收藏键要的是聚合条目的 cat，
 * 所以按 url 反查聚合表，保证与列表里点星标落到同一个 key。 */
function favCurrent() {
  if (!state.current) { toast('还没有在播的频道'); return; }
  const ch = state.current;
  const cat = nowCat();   // 与信息条那颗星同一个口径（2026-12-12 收成一处）
  toggleFav(cat, ch.name);
  toast(isFav(cat, ch.name) ? '已收藏：' + ch.name : '已取消收藏：' + ch.name);
}

/* 睡眠定时：minutes 为 0 表示取消。到点只暂停播放，
 * 不退出全屏、不关应用 —— 看电视看到睡着是最常见的使用场景。 */
let sleepTimer = null;
let sleepEndAt = 0;
function setSleep(minutes) {
  clearTimeout(sleepTimer);
  sleepTimer = null;
  sleepEndAt = 0;
  if (!minutes) { toast('已取消睡眠定时'); return; }
  const ms = minutes * 60 * 1000;
  sleepEndAt = Date.now() + ms;
  sleepTimer = setTimeout(() => {
    sleepTimer = null;
    sleepEndAt = 0;
    if (!$('pause').disabled && !mpvPaused) $('pause').click();
    toast('睡眠定时到点，已暂停播放');
  }, ms);
  toast('睡眠定时：' + minutes + ' 分钟后自动暂停');
}

// 全屏按钮：toggle（内嵌版走 mpv 原生全屏 + UI 隐藏，网页版走 Fullscreen API）

// 网页版：浏览器 Esc 退出全屏时同步移除 UI 隐藏态

// 全屏中鼠标动一下 → 控制条浮现，2.6s 无操作自动隐藏

// Esc：任何时候都可退出播放器全屏（不受快捷键开关限制）

// ⌘F / Ctrl+F：聚焦搜索框（与菜单「频道 → 搜索频道」同效）。
// 单独一条是因为下面那个全局处理器遇到 metaKey 会直接 return。

/* 告诉原生层「现在是不是在打字」：输入法候选阶段按的字母键
 * 必须放行给输入法，不能被快捷键兜底吞掉。
 * 2026-12-02 从只盯搜索框改为盯所有可编辑元素——源管理表单/设置项里
 * 打「tst」被当成快捷键、URL 里的数字触发切台，都是只豁免搜索框的漏网。 */


/* 暂停：内嵌走 mpv，网页版走 <video>，同一个按钮 */

/* 点画面切换暂停/播放（连接中或出错时不响应） */

/* 音量：内嵌走 mpv，网页版走 <video>；设置持久化 */
/* 点音量图标 = 静音开关，再点恢复；键盘 Enter/Space 同效。
   必须 stopPropagation：全局 keydown 把空格绑成了暂停，不拦会误触 */

/* ---------- 本模块对外暴露的菜单命令（频道切换与睡眠定时） ---------- */

/* ---------- 全部交互绑定（2026-12-08 从加载期收敛到这里） ----------
   原先这些 addEventListener / cmds.on 是散在文件各处的顶层语句，和函数声明交错排列。
   后果：本文件在「加载的那一刻」就必须执行，谁都拦不住——加载期副作用是比
   声明依赖更硬的耦合（声明可以晚到，执行不能），也是 22 个脚本顺序敏感的最后来源。
   现在文件名只声明「有什么」，什么时候真的挂上去由 99-boot.js 调用 bindAll() 决定。
   ⚠️ 新增绑定请一律写进本函数，不要再往文件顶层丢执行语句。 */
/* 搜索输入的唯一处理入口（B 版迁移 P1 抽出，2026-12-09）：
 * 旧顶栏 DOM 与将来 Vue 顶栏共用这一份逻辑——Vue 换掉 #q 之后旧监听会静默失效，
 * 所以监听不放匿名函数，谁渲染输入框谁来调 onSearchInput()，节流在这里做。 */
function onSearchInput() {
  clearTimeout(qDebounce);
  qDebounce = setTimeout(() => {
    renderList();
    // 节目搜索依赖节目单（EPG，30 分钟内存缓存）：首次搜索时异步拉取，到位后重画一次。
    // 拉取失败记 epgFail，避免每个按键都重试打爆源站。
    if ($('q').value.trim() && !state.epg && !epgLoadFailed) {
      loadEpg().then(() => { if ($('q').value.trim()) renderList(); }).catch(() => { epgLoadFailed = true; });
    }
  }, 120);
}

function bindAll() {
  $('q').addEventListener('input', onSearchInput);

  $('fullscreen').addEventListener('click', toggleFullscreen);

  $('pipBtn').addEventListener('click', togglePip);

  document.addEventListener('fullscreenchange', () => {
    if (!document.fullscreenElement && !mpvOn) {
      document.body.classList.remove('fs-mode', 'fs-idle');
      clearTimeout(fsIdleTimer);
    }
  });

  document.addEventListener('mousemove', () => { if (isFsMode()) fsWake(); pbWake(); siWake(); });

  // 首帧渲染完成 → 控制条开始 2.6s 淡出倒计时（起播即计时，不等第一次鼠标动；
  // 事件由 10-mpv-pip 只报事实，这里订阅——分层约束禁止 10 反向调本文件的函数）
  bus.on(EV.firstFrame, pbWake);

  // 流信息（2026-12-12）：按钮开合；点面板外任意处 / Esc 关闭。
  // stopPropagation 是必需的：点它不能穿透成「点画面 = 暂停」（见下面 screen 的 click）
  $('streamInfoBtn').addEventListener('click', (e) => { e.stopPropagation(); toggleStreamInfo(); });
  $('streamInfoPop').addEventListener('click', (e) => e.stopPropagation());
  document.addEventListener('click', (e) => {
    if (!siOpen) return;
    if (e.target && e.target.closest && e.target.closest('#streamInfoPop, #streamInfoBtn')) return;
    setStreamInfo(false);
  });
  // 切台时若面板开着，就地重算（不订阅的话它会一直显示上一个台的地址）
  // 顺带唤醒按钮：换台是「画面里的东西全变了」的时刻，这时让人看见那儿有个信息入口
  bus.on(EV.channelChanged, () => { if (siOpen) renderStreamInfo(); siWake(); });
  // 画面参数到达（推送 或 面板刚主动要的那份快照）→ 面板开着就重画一次。
  // 不在 10-mpv-pip 里直接调 renderStreamInfo 是为了守分层：播放层只报事实。
  bus.on(EV.mpvMedia, () => { if (siOpen) renderStreamInfo(); });

  // 启动就露一次（5s 后自己躲起来）。不这么做的话，用户第一眼看到的是空画面，
  // 根本不知道右上角有个入口 —— 一个要等鼠标动过才第一次出现的东西约等于不存在。
  siWake();

  document.addEventListener('keydown', (e) => {
    if (normKey(e) !== 'Escape') return;
    // Escape 优先级：流信息面板（最轻的一层）→ 抽屉 → 退全屏
    if (siOpen) { setStreamInfo(false); e.preventDefault(); return; }
    // Escape 优先级：先关最上层抽屉，再退全屏（原先只退全屏，
    // 一起看抽屉只能点 X 关——「关不掉的灰屏」事故诱因之一）
    if (closeTopDrawer()) { e.preventDefault(); return; }
    if (isFsMode()) exitFsMode();
  });

  document.addEventListener('keydown', (e) => {
    if (!settings.hotkeys) return;
    if (!(e.metaKey || e.ctrlKey) || e.altKey || e.shiftKey) return;
    if (normKey(e) !== 'f') return;
    e.preventDefault();
    focusSearch();
  });

  (function bindEditingState() {
    if (!nativeBridge) return;
    /* 这个标志决定原生键盘兜底「裸键放行还是拦」：true 时空格/Esc/数字全部放行，
     * 所以它一旦卡在 true，用户看到的就是「快捷键全不灵、面板也关不掉」。
     * 2026-12-13 补三道保险，起因是原版踩过同一个坑（那边用 takeWebFocus 强夺焦点硬解）：
     *   ① 去重：状态没变就不发，省 IPC 也省得日志被刷。
     *   ② focusout 不信任 e.target，改用 activeElement 复判 —— 输入框被重绘替换掉时
     *      focusout 压根不触发，而即便触发了 e.target 也已脱离文档。
     *   ③ keydown 自愈：原生认为「在输入」才会把裸键放行给网页，所以 keydown 能跑到这里
     *      就说明事件已进网页；此时 activeElement 若不在输入框里，立刻把状态改回来，
     *      下一次按键就恢复正常（否则要等用户手动点一下别处）。 */
    let lastSent = null;
    const send = (on) => {
      if (lastSent === on) return;
      lastSent = on;
      nativeBridge.postMessage({ action: 'editing', on: on }).catch(() => {});
    };
    const isEditable = (el) => !!(el && (el.tagName === 'INPUT' || el.tagName === 'TEXTAREA' || el.isContentEditable));
    document.addEventListener('focusin', (e) => { if (isEditable(e.target)) send(true); });
    document.addEventListener('focusout', () => {
      Promise.resolve().then(() => { if (!isEditable(document.activeElement)) send(false); });
    });
    document.addEventListener('keydown', () => {
      if (lastSent === true && !isEditable(document.activeElement)) send(false);
    }, true);
  })();

  window.__nemoKey = function (key) {
    key = String(key || '');
    if (key === 'Escape') {
      if (siOpen) { setStreamInfo(false); return true; }   // 流信息面板是最轻的一层，先关它
      if (closeTopDrawer()) return true;   // 抽屉开着先关抽屉（与网页 keydown 路径同规则）
      /* 原生壳里 Esc 被 hotkeys.rs 的裸键表吞掉、只走这里（网页 keydown 到不了）：
         TV 模式下它要先交给 tvKey（遥控返回键：换台 → 首页 → 退出确认 / 关主题面板 / 关分组浮层）。
         2026-12-17 真机踩坑：没这一行 → TV 里 Esc 完全没反应（网页冒烟走 keydown 路径，测不到）。 */
      if (typeof tvKey === 'function' && tvKey(key)) return true;
      if (isFsMode()) { exitFsMode(); return true; }
      return false;
    }
    return handleShortcut(key);
  };

  document.addEventListener('keydown', (e) => {
    if (e.metaKey || e.ctrlKey || e.altKey) return;
    const tag = (e.target.tagName || '').toLowerCase();
    if (tag === 'input' || tag === 'textarea' || tag === 'select') return;

    const key = normKey(e);

    // 按键留痕：万一还有环境收不到键，可以读 window.__keylog 判断到底是
    // 「事件没到」「被输入法吃了」还是「匹配不上」，比反复猜快得多
    if (!window.__keylog) window.__keylog = [];
    window.__keylog.push(key + '|' + (e.code || '') + '|' + (e.key || '') + '|' + (e.isComposing ? 'C' : ''));
    if (window.__keylog.length > 20) window.__keylog.shift();

    if (handleShortcut(key)) e.preventDefault();
    pbWake();   // 任何快捷键操作都视为「用户在场」，控制条重新计时
  });

  $('retry').addEventListener('click', () => {
    if (!state.current) return;
    setOverlay('正在重试…', state.current.liveUrl || state.current.url, false);
    if (typeof stopConnectOverlay === 'function') stopConnectOverlay();   // 终局覆盖层：作废切台的 350ms 定时器
    resetPlayer();
    enablePause(true);
    stateW.yspRetried(null);   // 手动重试也给中继线路一次自动重连额度（与 playChannel 对齐）
    if (hasEmbeddedPlayer) mpvPlay(resolvePlayUrl(state.current.url));
    else startBrowserPlay(resolvePlayUrl(state.current.url));
  });

  // 信息条上的收藏星：与菜单「收藏当前频道」、侧栏卡片上的星同一条路径
  $('nowFav').addEventListener('click', (e) => {
    e.stopPropagation();
    favCurrent();
  });

  $('pause').addEventListener('click', () => {
    pbWake();
    if ($('pause').disabled) return;
    if (mpvOn) {
      // 状态 + 内核 + 界面三件事一起做（10-mpv-pip 的 setMpvPaused，45-power 锁屏也用同一入口）
      setMpvPaused(!mpvPaused);
      return;
    }
    const video = $('video');
    if (video.paused) video.play().catch(() => {});
    else video.pause();
  });

  // 点画面 = 暂停/播放；控制条/角标/状态浮层/流信息面板的点击不算画面点击（防冒泡误触）。
  // 双击 = 全屏：两次单击各自 toggle 暂停（净效果为零）+ dblclick 切全屏，
  // 这是 YouTube/IINA 同款的无歧义解法，不需要引入点击延迟。
  //
  // 2026-12-17 真机踩坑（Windows 安装版：点一次暂停键 = 暂停又立刻恢复，看起来「图标全不生效」）：
  //   #pause 的 click 处理器里 setPauseUI() 会重写 $('pause').innerHTML，被点的那个 <svg> 当场脱离文档；
  //   事件继续冒泡到 #screen，e.target.closest('.playbar') 对已脱离节点返回 null → 被误判成「点了画面」
  //   → 合成一次 $('pause').click() → 再 toggle 一次。部分点击（落在按钮内边距/内部节点结构不同时）不触发，
  //   所以表现成「有时灵有时不灵/全不灵」。判定必须用派发时冻结的 composedPath（事件路径），不能用 e.target.closest。
  const PB_GUARD_SEL = '.playbar, #screenChip, .overlay, .stream-info, #streamInfoBtn';
  const screenClickTarget = (e) => {
    const path = typeof e.composedPath === 'function' ? e.composedPath() : null;
    if (path && path.length) {
      return path.some((n) => n && n.nodeType === 1 && n.matches && n.matches(PB_GUARD_SEL));
    }
    // 兜底（非派发中调用、没有路径时）：已脱离文档的 target 一律不算画面点击
    if (e.target && e.target.isConnected === false) return true;
    return !!(e.target && e.target.closest && e.target.closest(PB_GUARD_SEL));
  };
  $('screen').addEventListener('click', (e) => {
    pbWake();
    if (screenClickTarget(e)) return;
    if ($('pause').disabled) return;
    if (!$('overlay').classList.contains('hide')) return;
    $('pause').click();
  });
  $('screen').addEventListener('dblclick', (e) => {
    if (screenClickTarget(e)) return;
    toggleFullscreen();
  });

  $('video').addEventListener('pause', () => { setPauseUI(true); pbWake(); });

  $('video').addEventListener('play', () => { setPauseUI(false); pbWake(); });

  // 回看进度条（2026-12-27）：拖动中只预览时间（replayDrag 置位，轮询不回写滑块），
  // 松手（change）才发 seek —— 拖一下就跨桥 seek 一次，连续拖动不会把 mpv 拖到卡。
  // 键盘调范围条同样触发 input + change，逻辑一致。滑块 0..10000 是千分比。
  const seekRange = $('seekRange');
  if (seekRange) {
    seekRange.addEventListener('input', () => {
      if (!(replayDur > 0)) return;
      replayDrag = true;
      replayPaint((Number(seekRange.value) / 10000) * replayDur);
      pbWake();
    });
    seekRange.addEventListener('change', () => {
      if (!(replayDur > 0)) { replayDrag = false; return; }
      const sec = (Number(seekRange.value) / 10000) * replayDur;
      replayDrag = false;
      replaySeekTo(sec);
      pbWake();
    });
  }

  $('vol').addEventListener('input', (e) => { applyVolume(+e.target.value || 0, true); pbWake(); });

  $('volico').addEventListener('click', (e) => { e.stopPropagation(); toggleMute(); });

  $('volico').addEventListener('keydown', (e) => {
    if (e.key !== 'Enter' && e.key !== ' ') return;
    e.preventDefault();
    e.stopPropagation();
    toggleMute();
  });

  /* ---------- 预览栏 PV（四个视图态里那一 条，2026-12-28） ----------
     控件只有三样：播放 / 静音 / 音量条 —— 「返回播放」不在这里（四个视图头部各自已有一颗）。
     三样都汇到既有单一出口：$('pause').click()、toggleMute()、applyVolume()，不另起状态。 */
  const pvPlay = $('pvPlay');
  if (pvPlay) {
    pvPlay.disabled = $('pause').disabled;
    pvPlay.addEventListener('click', () => {
      pbWake();
      if ($('pause').disabled) return;
      $('pause').click();   // 内部已分辨 mpvOn（setMpvPaused）与 <video>（play/pause）
    });
  }

  const pvMute = $('pvMute');
  if (pvMute) {
    pvMute.addEventListener('click', (e) => { e.stopPropagation(); toggleMute(); pbWake(); });
  }

  const pvVol = $('pvVol');
  if (pvVol) {
    const pvFrac = (e) => {
      const r = pvVol.getBoundingClientRect();
      return r.width ? Math.max(0, Math.min(1, (e.clientX - r.left) / r.width)) : 0;
    };
    let pvDragging = false;
    const pvSetFromPointer = (e) => applyVolume(Math.round(pvFrac(e) * 100), true);
    pvVol.addEventListener('pointerdown', (e) => {
      e.preventDefault();
      e.stopPropagation();
      try { pvVol.setPointerCapture(e.pointerId); } catch (err) { /* 无指针捕获的内核 */ }
      try { pvVol.focus({ preventScroll: true }); } catch (err) { /* 旧内核 */ }
      pvDragging = true;
      pvSetFromPointer(e);
      pbWake();
    });
    pvVol.addEventListener('pointermove', (e) => { if (pvDragging) pvSetFromPointer(e); });
    const pvEndDrag = () => { pvDragging = false; };
    pvVol.addEventListener('pointerup', pvEndDrag);
    pvVol.addEventListener('pointercancel', pvEndDrag);
    // 键盘：←/↓ 减、→/↑ 加（Shift 12 / 普通 6）、Home 0、End 100；拦下冒泡免得 ↑↓ 被全局换台吃掉
    pvVol.addEventListener('keydown', (e) => {
      const cur = curVol();
      const step = e.shiftKey ? 12 : 6;
      let next = null;
      if (e.key === 'ArrowRight' || e.key === 'ArrowUp') next = cur + step;
      else if (e.key === 'ArrowLeft' || e.key === 'ArrowDown') next = cur - step;
      else if (e.key === 'Home') next = 0;
      else if (e.key === 'End') next = 100;
      if (next === null) return;
      e.preventDefault();
      e.stopPropagation();
      applyVolume(Math.max(0, Math.min(100, Math.round(next))), true);
      pbWake();
    });
  }

  // 台标加载失败 → 藏 <img>、亮首字块（syncPvArt 每次重写时会把 hidden 复位）
  const pvLogoEl = $('pvLogo');
  if (pvLogoEl) {
    pvLogoEl.addEventListener('error', () => {
      pvLogoEl.hidden = true;
      const ini = $('pvInitial');
      if (ini) ini.hidden = false;
    });
  }

  // 缩略图（方案 B）：网页模式跟 <video> 事件抓帧；换源就收回缩略图回台标卡片
  const pvVideo = $('video');
  if (pvVideo) {
    pvVideo.addEventListener('loadstart', () => resetPvThumb());
    pvVideo.addEventListener('emptied', () => resetPvThumb());
    pvVideo.addEventListener('loadeddata', () => refreshPvThumb(true));
    pvVideo.addEventListener('playing', () => refreshPvThumb(true));
    pvVideo.addEventListener('seeked', () => refreshPvThumb(true));
    pvVideo.addEventListener('play', () => refreshPvThumb(true));
    pvVideo.addEventListener('pause', () => refreshPvThumb(true));
    pvVideo.addEventListener('timeupdate', () => refreshPvThumb(false));
  }

  // 视图开着时每秒刷一次时钟类文字（已播% / 剩余 mm:ss / 进度线 + 到点补一帧缩略图）；
  // 视图关着空转一行就退 —— 不另开定时器（视图类名变化由 31-sources-ui 的 pv-native 观察器即时响应）。
  // syncPvNative() 在 return 之前跑：App 壳里视图关掉 / mpv 掉线时，这一秒内要把原生镜像收起，
  // 不能等下一轮视图打开才动手。
  setInterval(() => {
    // App 壳才装观察器（视图类名一变的即时响应 + resize 同步），网页端什么都不装
    if (typeof pvMirReady === 'function' && pvMirReady()) pvMirWatchStart();
    syncPvNative();
    if (!pvViewOpen()) return;
    renderPv({ clockOnly: true });
    refreshPvThumb(false);
  }, 1000);

  $('vol').value = curVol();

  applyVolume(curVol(), false); // 启动即渲染音量图标与初始状态
}

/* ---------- 菜单命令登记（留在顶层，不进 bindAll） ----------
   2026-12-08 区分清楚：`cmds.on` 是「声明本模块支持哪些命令」，
   注册瞬间不求值、不碰 DOM，加载时登记才是对的；
   只有 addEventListener / DOM 写入那种「必须此刻执行」的才归 bindAll。
   两者混在一起会让菜单接线测试（运行期口径）误判。 */
cmds.on('fav', favCurrent);
cmds.on('prev', () => stepChannel(-1));
cmds.on('next', () => stepChannel(1));
cmds.on('search', focusSearch);
cmds.on('sleep-off', () => setSleep(0));
cmds.on('sleep-30', () => setSleep(30));
cmds.on('sleep-60', () => setSleep(60));
cmds.on('sleep-90', () => setSleep(90));
