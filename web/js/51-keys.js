'use strict';
/* ---------- 键盘与快捷键（2026-12-16 从 50-bindings.js 拆出） ----------
 * 内容：键归一化 normKey → 统一入口 handleShortcut → 数字台号缓冲 / 台号 OSD（chanBuf*、chanOsd*）、
 * 上下换台 stepChannel、第 N 个台 playNth、静音开关 toggleMute。
 * toggleMute 放这里而不是留在 50：handleShortcut 的 'm' 键与 bindAll 的音量图标都要它，
 * 留在 50 会形成 50 ↔ 51 双向引用（coupling 闸门 0 对，不允许）。
 * 本文件只声明不执行；加载期监听仍全部收在 50-bindings.js 的 bindAll()。 */

/* ---------- 键盘快捷键（播放器相关） ---------- */

// 在当前可见频道列表里向上/向下换台
function stepChannel(dir) {
  const rows = state.visibleRows || [];
  if (!rows.length) return;
  let idx = rows.findIndex((r) => r.ch.url === state.current?.url);
  idx = idx < 0 ? 0 : (idx + dir + rows.length) % rows.length;
  playChannel(rows[idx].ch, rows[idx].src);
}

/* 数字键 1–9：直接播当前列表的第 n 个（顺序与侧边栏所见一致） */
function playNth(n) {
  const rows = state.visibleRows || [];
  const r = rows[n - 1];
  if (!r) return;
  playChannel(r.ch, r.src);
}

/* ---------- 数字键切台：台号缓冲（2026-12-02） ----------
 * 输入数字累积成台号（如 5 → CCTV5、13 → CCTV13、5+ → CCTV5+），
 * 1.2 秒无后续输入即解析；优先按台号精确匹配当前可见列表里的频道名，
 * 匹配不到回退旧的「第 N 个台」语义。Esc/退格清空缓冲。 */
let chanBuf = '';
let chanBufTimer = null;

function chanBufPush(key) {
  if (key === '+') {
    if (chanBuf && !chanBuf.includes('+')) chanBuf += '+';
  } else {
    if (chanBuf.includes('+') || chanBuf.length >= 2) chanBuf = '';  // 新一轮输入
    chanBuf += key;
  }
  if (chanBuf === '0') { chanBufClear(); return; }
  chanOsdShow(chanBuf);
  clearTimeout(chanBufTimer);
  chanBufTimer = setTimeout(chanBufResolve, 1200);
}

function chanBufClear() {
  chanBuf = '';
  clearTimeout(chanBufTimer);
  chanBufTimer = null;
  chanOsdHide();
}

function chanOsdShow(text) {
  let osd = $('chanOsd');
  if (!osd) {
    osd = document.createElement('div');
    osd.id = 'chanOsd';
    $('screen').appendChild(osd);
  }
  osd.textContent = text;
  osd.classList.add('show');
}

function chanOsdHide() {
  const osd = $('chanOsd');
  if (osd) osd.classList.remove('show');
}

function chanBufResolve() {
  const buf = chanBuf;
  chanBufClear();
  if (!buf) return;
  const rows = state.visibleRows || [];
  const m = buf.match(/^(\d+)(\+?)$/);
  if (m) {
    // 台号语义：CCTV5 / CCTV13 / CCTV5+（从频道名前缀提取台号比对，兼容「CCTV5体育赛事」等带后缀名）
    const num = m[1].replace(/^0+/, '') || '0';
    const wantPlus = !!m[2];
    const hit = rows.find((r) => {
      const mm = (r.ch.name || '').match(/^cctv[- ]?(\d{1,2})(\+?)/i);
      return mm && mm[1] === num && (mm[2] === '+') === wantPlus;
    });
    if (hit) { playChannel(hit.ch, hit.src); return; }
    // 没有对应台号（或非 CCTV 频道）时回退「第 N 个台」
    const n = parseInt(num, 10);
    if (!wantPlus && n >= 1 && n <= rows.length) { playNth(n); return; }
    toast('没有找到台号 ' + buf);
    return;
  }
  // 带加号没匹配上（如 5+ 但列表里没有 CCTV5+）：试第 N 个台
  const n = parseInt(buf, 10);
  if (!isNaN(n) && n >= 1 && n <= rows.length) { playNth(n); return; }
  toast('没有找到台号 ' + buf);
}

function toggleMute() {
  if (curVol() > 0) {
    stateW.prevVol(curVol());
    applyVolume(0, true);
  } else {
    applyVolume(state.prevVol || 50, true);
  }
}

/* 键盘归一化（2026-11-30 修「所有快捷键都不生效」）：
 * 中文/日文输入法处于激活状态时，macOS WebKit 会把单键的 e.key 变成
 * "Process"（keyCode 229），switch (e.key) 全部匹配不上 —— 用户感知就是
 * 「一个快捷键都不灵」。物理键位 e.code 不受输入法影响，所以优先用它。
 * 顺便把大小写统一成小写，少写一倍 case。 */
function normKey(e) {
  const code = e.code || '';
  const k = e.key || '';
  const usable = k && k !== 'Process' && k !== 'Unidentified';
  if (usable && k.length === 1) return k.toLowerCase();
  if (usable && k.length > 1) return k;          // ArrowUp / Escape / Enter…
  if (code === 'Space') return ' ';
  if (/^Digit[0-9]$/.test(code)) return code.slice(5);
  if (/^Numpad[0-9]$/.test(code)) return code.slice(6);
  if (/^Key[A-Z]$/.test(code)) return code.slice(3).toLowerCase();
  if (/^Arrow(Up|Down|Left|Right)$/.test(code)) return code;
  if (code === 'Escape') return 'Escape';
  return k;
}

/* 快捷键统一入口：网页 keydown 与原生层兜底（window.__nemoKey）都走这里，
 * 业务只在这一处实现，避免两条路径行为不一致。返回是否处理了该键。
 * ev 只有网页 keydown 路径传（原生 __nemoKey 只给键名、没有修饰键信息）——
 * 目前只用来区分回看态的 Shift+←/→（±60s；不带 Shift ±10s，B15 时间轴）。 */
function handleShortcut(key, ev) {
  /* TV 模式（data-layout=tv）遥控五键优先：↑↓←→ / 回车 / Esc 在 19b-tv-mode.js 里消费，
     命中即返回 true（不进下面的播放器快捷键，也不受「快捷键总开关」影响——那是 TV 里唯一的操作方式） */
  if (typeof tvKey === 'function' && tvKey(key)) return true;
  if (!settings.hotkeys) return false;
  if (/^[0-9]$/.test(key)) { chanBufPush(key); return true; }
  if (key === '+' || key === '=') { if (chanBuf) { chanBufPush('+'); return true; } }
  if (key === 'Backspace' || key === 'Delete') { chanBufClear(); return true; }
  switch (key) {
    case ' ': $('pause').click(); return true;
    case 'ArrowUp': stepChannel(-1); return true;
    case 'ArrowDown': stepChannel(1); return true;
    case 'ArrowLeft':
    case 'ArrowRight': {
      const dir = key === 'ArrowRight' ? 1 : -1;
      /* 回看态（body[data-state="vod"]，10-mpv-pip 的 replayBarReset 置位）：左右键
         从音量改成 ±10s 拖进度（Shift ±60s）—— B15 时间轴唯一的键盘入口。 */
      if (document.body.dataset.state === 'vod' && replayDur > 0) {
        replaySeekTo((replayPos || 0) + dir * (ev && ev.shiftKey ? 60 : 10));
        pbWake();
        return true;
      }
      applyVolume(Math.max(0, Math.min(100, curVol() + dir * 5)), true);
      return true;
    }
    case 'm': toggleMute(); return true;
    case 'f': toggleFullscreen(); return true;
    case 'r': $('retry').click(); return true;
    case 'e': $('epgBtn').click(); return true;
  }
  return false;
}
