'use strict';
/* ===== 一起看 · 装配 =====
 *
 * setupWatch() 把 80-83 的函数接到 DOM 上（绑定、事件、首帧状态），末尾是入口调用。
 *
 * 为什么单独成文件并**最后加载**：它引用 80-83 的符号。函数声明提升只保证「同名可见」，
 * 而入口调用是立即执行的顶层语句 —— 若本文件先于 83 加载，watchShare 之类还是 undefined，
 * 装配会半途抛错并被 try/catch 吞掉，表现为「抽屉能开、按钮点了没反应」这类最难查的故障。
 * 放最后是唯一不需要逐个核对加载顺序的写法。 */

function setupWatch() {
  try {
    $('watchBtn').addEventListener('click', openWatchDrawer);
    $('watchClose').addEventListener('click', () => closeDrawer('watchScrim'));
    // WATCH-VIEW（2026-12-17）：左上角「返回播放」胶囊 = 同一条关闭路径（closeDrawer）
    const wBack = $('watchBack');
    if (wBack) wBack.addEventListener('click', () => closeDrawer('watchScrim'));
    // 点遮罩关闭（与其他抽屉同款；Escape 走 closeTopDrawer）：一起看抽屉原先只能点 X 关，
    // 是「关闭一起看设置后界面灰掉」事故里那个关不掉的入口
    $('watchScrim').addEventListener('click', (e) => {
      if (e.target === $('watchScrim')) closeDrawer('watchScrim');
    });
    $('watchCreate').addEventListener('click', () => watchCreateOrJoin('/create'));
    $('watchJoin').addEventListener('click', () => watchCreateOrJoin('/join'));
    $('watchCode').addEventListener('keydown', (e) => { if (e.key === 'Enter') watchCreateOrJoin('/join'); });
    const dmBtn = $('watchMic');
    if (dmBtn) dmBtn.addEventListener('click', watchToggleMic);   // 抽屉按钮已收敛到通话条，兼容保留
    const camBtn = $('watchCam');
    if (camBtn) camBtn.addEventListener('click', watchToggleCam);
    for (const [id, kind] of WATCH_SHARE_BTNS) {
      const b = $(id);
      if (b) b.addEventListener('click', () => watchShare(kind));
    }
    const tmBtn = $('watchTestMic');
    if (tmBtn) tmBtn.addEventListener('click', watchTestMic);
    const tcBtn = $('watchTestCam');
    if (tcBtn) tcBtn.addEventListener('click', watchTestCam);
    const goBtn = $('watchFollowGo');
    if (goBtn) goBtn.addEventListener('click', watchGoFollow);
    const autoBtn = $('watchFollowAuto');
    if (autoBtn) autoBtn.addEventListener('click', watchToggleAutoFollow);
    $('watchLeave').addEventListener('click', () => {
      if (WATCH.delegated && nativeBridge) {
        nativeBridge.postMessage({ action: 'watch-win', op: 'close' });   // 连会议窗口一起关
        watchReset('已离开房间');
        return;
      }
      if (WATCH.isHost) watchSendRaw({ t: 'bye' });   // 房主离开 → 通知全员自动退出
      watchReset('已离开房间');
    });
    // 模式卡片（原型第 2 屏）：默认跟随，点选切换
    WATCH.mode = 'follow';
    const cardF = $('watchModeFollow');
    const cardS = $('watchModeShare');
    if (cardF && cardS) {
      const pick = (el) => {
        cardF.classList.toggle('sel', el === cardF);
        cardS.classList.toggle('sel', el === cardS);
        WATCH.mode = el === cardS ? 'share' : 'follow';
      };
      cardF.addEventListener('click', () => pick(cardF));
      cardS.addEventListener('click', () => pick(cardS));
    }
    const rotB = $('watchRotate');
    if (rotB) rotB.addEventListener('click', async () => {
      if (!WATCH.code || !WATCH.isHost) return;
      if (WATCH.delegated) { toast('会议窗口接管中，回到应用内后再撤销链接'); return; }
      try {
        await watchApi('/api/rotate', { code: WATCH.code });
        WATCH._key = '';
        toast('旧邀请链接已撤销，再复制一次邀请拿新链接');
        watchChatLine('系统', '邀请链接已撤销，旧链接失效', false);
      } catch (e) { toast('撤销失败：' + e.message); }
    });
    const send = () => {
      const inp = $('watchMsg');
      const text = (inp.value || '').trim();
      if (!text || !WATCH.joined) return;
      watchSendRaw({ t: 'chat', text });
      watchChatLine(WATCH.identity, text, true);
      inp.value = '';
    };
    $('watchSend').addEventListener('click', send);
    $('watchMsg').addEventListener('keydown', (e) => { if (e.key === 'Enter' && !e.shiftKey) { e.preventDefault(); send(); } });
    // 通话条（原型第 3 屏）：主界面底部常驻控制，不必开抽屉
    const barMic = $('watchBarMic');
    if (barMic) barMic.addEventListener('click', watchToggleMic);
    const barCam = $('watchBarCam');
    if (barCam) barCam.addEventListener('click', watchToggleCam);
    const barShare = $('watchBarShare');
    if (barShare) barShare.addEventListener('click', async () => {
      if (WATCH.delegated) return;                       // 会议窗口接管中，共享在窗口里操作
      if (WATCH.screenOn) { await watchStopShare(); return; }
      // 房主点共享 = 升级/进入共享模式，弹独立会议窗口（原型屏4）；非房主或无桥退回旧逻辑
      if (WATCH.isHost && nativeBridge) { await watchUpgradeToShare(); return; }
      watchShare('app');
    });
    const barLink = $('watchBarLink');
    if (barLink) barLink.addEventListener('click', watchCopyInvite);
    const barPanel = $('watchBarPanel');
    if (barPanel) barPanel.addEventListener('click', openWatchDrawer);
    const barMem = $('watchBarMembers');
    if (barMem) barMem.addEventListener('click', openWatchDrawer);
    const barLeave = $('watchBarLeave');
    if (barLeave) barLeave.addEventListener('click', () => $('watchLeave').click());
    // 用户拖音量时保持避让比例实时重算
    const volEl = $('vol');
    if (volEl) volEl.addEventListener('input', applyWatchDuck);
    // 背景音避让深度滑杆（原型音频体验规则：0%=关闭避让）
    const duckR = $('watchDuckPct');
    if (duckR) {
      duckR.value = String(duckPct);
      const dv = $('watchDuckPctV');
      if (dv) dv.textContent = duckPct + '%';
      duckR.addEventListener('input', () => {
        watchDuckSetPct(parseInt(duckR.value, 10));
        if (dv) dv.textContent = duckPct + '%';
      });
    }
    // 邀请链接：<一起看网页地址>/?watch=房间码&key=密钥 打开自动进房（免输入），
    // 基址来自设置 › 一起看网页地址，或当前 https 网页版同源（不写死域名）；
    // 对方不用装 App——失败（房间过期/撤销）回退到手动输入面板
    const u = new URLSearchParams(location.search);
    const m = u.get('watch');
    if (m && !WATCH.joined) {
      $('watchCode').value = m.toUpperCase();
      (async () => {
        try {
          const info = await watchApi('/api/join', {
            name: '访客', code: m.toUpperCase(), key: u.get('key') || '',
          });
          await watchConnect(info);
        } catch (e) {
          openWatchDrawer();
          $('watchHint').textContent = '链接进房失败：' + e.message;
        }
      })();
    }
  } catch (e) {
    nativeBridge && nativeBridge.postMessage({ action: 'jslog', msg: 'setupWatch: ' + e.message });
  }
}

setupWatch();

/* ---------- 本模块对外暴露的菜单命令 ---------- */
cmds.on('watch', openWatchDrawer);
