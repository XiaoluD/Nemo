'use strict';
/* ---------- 预约节目：按时间线预约，到点自动切台播放（2026-12-01） ----------
 * 与录制彻底分离（2026-12-08 从 60-rec-book.js 拆出）：录制产出文件，
 * 预约只切台，两者唯一共享的是 EPG 选择器（55-epg-picker.js）与 core 的日期判断。 */


/* ---------- 预约节目：按时间线预约，到点自动切台播放（2026-12-01） ----------
 * 与定时录制同构但语义不同：预约是「某天某时刻看某节目」（一次性、绝对时间），
 * 规则是「每天 HH:MM 录某档」（重复、按 EPG 对齐）。
 * 冲突策略：同一时段允许多条并存；到点播「最新添加」的那条（刚设的通常是当下
 * 想看的），被覆盖的标记「已跳过」并保留一键切换入口。添加时即时警示重叠。 */

const BOOK_KEY = STORE_KEYS.bookList;

/* EPG 卡片一键预约（三件套2，节目单卡流的「预约」按钮入口）：
   绝对时间仅一次预约，与预约抽屉共用同一记录结构（bookTick/bookPlay 直接消费） */
function bookQuick(ch, prog) {
  const list = loadBook();
  if (list.some((b) => b.channel === ch.name && Math.abs((b.startTs || 0) - prog.start) < 60000)) {
    toast('该频道同一时间已有预约');
    return false;   // SET-VIEW：调用方（85-epggrid）据此刷新「已预约 ✓」态
  }
  const entry = {
    id: 'b' + Date.now() + Math.random().toString(36).slice(2, 6),
    seq: ++BOOK_SEQ,
    channel: ch.name, tvgId: ch.tvgId || '',
    title: prog.title || (ch.name + ' ' + hm(prog.start)),
    startTs: prog.start, stopTs: prog.stop, created: Date.now(),
    days: 'once', timeHM: hm(prog.start),
  };
  list.push(entry);
  saveBook(list, { source: 'guide-grid', act: 'add' });
  toast('已预约：' + entry.title + '（' + hm(prog.start) + ' 到点自动切台）');
  return true;
}
function loadBook() {
  return store.json(BOOK_KEY, []);
}
/* 预约唯一写入口 + 单点广播（04 数据契约）：所有写入方（网格快捷预约 / AI 指令卡 /
   预约节目表 / 提醒抽屉 / 30s tick）都经过这里，book:changed 只在这一处发。
   meta 可选：{ source: 'guide-ai'|'guide-grid'|'guide-book'|'notify'|'other', act: 'add'|'remove'|'clear'|'sync', silent }。
   （元数据键名用 act 而非 action：tools/test/bridge-contract 会全量扫 JS 里 `action: '字面量'` 当桥动作，
   广播载荷仍以 action 字段发出，见下方 emit。）
   silent 给内部清理（renderBookList 清过期条目）用：只落盘不广播，避免重入重画。
   emit 走属性调用（bus.emit），不形成文件级依赖方向。 */
function saveBook(list, meta) {
  store.setJson(BOOK_KEY, list);
  if (meta && meta.silent) return;
  try {
    bus.emit(EV.bookChanged, {
      source: (meta && meta.source) || 'other',
      action: (meta && meta.act) || 'sync',
    });
  } catch (e) {}
}

/* 时段窗口：once 用绝对起止；重复预约（2026-12-01）用「下一次触发日」的 timeHM 窗口 */
function bookTargetTs(b, now) {
  now = now || Date.now();
  if (b.days === 'once' || !b.timeHM) return b.startTs;
  const [h, m] = String(b.timeHM || '00:00').split(':').map(Number);
  const d = new Date(now);
  d.setHours(h || 0, m || 0, 0, 0);
  return d.getTime();
}
function bookNextTs(b, now) {
  now = now || Date.now();
  if (b.days === 'once' || !b.timeHM) return b.startTs;
  const [h, m] = String(b.timeHM || '00:00').split(':').map(Number);
  const today = new Date(now).toDateString();
  for (let i = 0; i < 8; i++) {
    const d = new Date(now);
    d.setDate(d.getDate() + i);
    d.setHours(h || 0, m || 0, 0, 0);
    if (!ruleDayMatch(b.days, d)) continue;
    if (d.getTime() > now) return d.getTime();
    if (i === 0 && b.lastDay === today) continue;   // 今天的已处理过，看下一个匹配日
    return d.getTime();
  }
  return now;
}
function bookWindow(b, now) {
  if (b.days === 'once') return { s: b.startTs, e: b.stopTs || b.startTs + 30 * 60000 };
  const t0 = bookTargetTs(b, now);
  const dur = (b.stopTs && b.startTs) ? (b.stopTs - b.startTs) : 30 * 60000;
  return { s: t0, e: t0 + Math.max(5 * 60000, dur) };
}
/* 重叠检测：与「其他活跃预约」的下一次时段窗口相交 */
function bookConflicts(b, now) {
  const w = bookWindow(b, now);
  return loadBook().filter((x) => {
    if (x.id === b.id) return false;
    if (x.days === 'once' && (x.played || x.skipped || x.missed)) return false;
    const w2 = bookWindow(x, now);
    return w2.s < w.e && w.s < w2.e;
  });
}

function bookStatus(b, now) {
  now = now || Date.now();
  const today = new Date(now).toDateString();
  if (b.days === 'once') {
    if (b.played) return '已播放';
    if (b.skipped) return '已跳过';
    if (now - b.startTs > 90 * 1000) return '已错过';
    if (b.startTs - now <= 120 * 1000) return '即将开始';
    return '待播放';
  }
  if (b.lastDay === today) {
    if (b.lastResult === 'played') return '今天已播';
    if (b.lastResult === 'skipped') return '今天被跳过';
    if (b.lastResult === 'missed') return '今天已错过';
  }
  if (ruleDayMatch(b.days, new Date(now)) && bookTargetTs(b, now) - now <= 120 * 1000) return '即将开始';
  return '待播放';
}

function dayLabel(ts) {
  const d = new Date(ts), t = new Date();
  const day = 24 * 3600 * 1000;
  const base = new Date(t.getFullYear(), t.getMonth(), t.getDate()).getTime();
  const diff = Math.round((new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime() - base) / day);
  if (diff === 0) return '今天';
  if (diff === 1) return '明天';
  if (diff === 2) return '后天';
  if (diff < 0) return '之前';
  return (d.getMonth() + 1) + '月' + d.getDate() + '日';
}

/* 时间线甘特图（用户 2026-12-01 提议「类似微软 Project」）：今天起 3 条泳道，
   0-24h 刻度带时间点标注；同一天重叠/过近的块自动拆到最多 4 条子行（用户指定
   「拆成 4 根线」）；点块高亮下方列表对应条目 */
function renderBookGantt(list, now) {
  const g = $('bookGantt');
  if (!g) return;
  if (!list || !list.length) { g.hidden = true; g.innerHTML = ''; return; }
  // 重画前记住已打开气泡对应的预约 id（重画后原位恢复）
  const prevPop = g.querySelector('.book-pop');
  const popBid = prevPop && prevPop._bid ? prevPop._bid : null;
  now = now || Date.now();
  const dayMs = 24 * 3600 * 1000;
  const h12 = 12 * 3600 * 1000;                       // 每条轴 12 小时
  const W1 = 9 * 3600 * 1000, W2 = 21 * 3600 * 1000;  // 轴1从 9 时起、轴2从 21 时起
  const n = new Date(now);
  const base = new Date(n.getFullYear(), n.getMonth(), n.getDate()).getTime();

  // 双轴设计（2026-12-01 用户反馈：0-24h 一根轴晚间块太窄看不清节目名）：
  //   轴1「白天」 09:00–21:00；轴2「夜间」21:00→24:00→次日 0:00→9:00 连续排布。
  // 块与轴窗口求交集归属，跨 21 点的块拆两段分别画（各自带时间标注不歧义）。
  // 分行高度取 3 天同轴最大行数，保证刻度行与所有泳道上下对齐。
  const days = [];
  for (let i = 0; i < 3; i++) {
    const dayStart = base + i * dayMs;
    const raw = [];
    for (const b of list) {
      let s = -1, e = -1;
      if (b.days === 'once') {
        s = b.startTs; e = b.stopTs || s + 30 * 60000;
      } else if (ruleDayMatch(b.days, new Date(dayStart))) {
        const [h, m] = String(b.timeHM || '00:00').split(':').map(Number);
        const d = new Date(dayStart); d.setHours(h || 0, m || 0, 0, 0);
        s = d.getTime();
        e = s + Math.max(5 * 60000, (b.stopTs && b.startTs) ? (b.stopTs - b.startTs) : 30 * 60000);
      }
      if (s < 0) continue;
      const cs = Math.max(s, dayStart), ce = Math.min(e, dayStart + dayMs);
      if (ce <= cs) continue;
      raw.push({ b, cs, ce });
    }
    const seg1 = [], seg2 = [];
    for (const r of raw) {
      const t0 = r.cs - dayStart, t1 = r.ce - dayStart;   // 相对当天 0 点的毫秒
      const a0 = Math.max(t0, W1), a1 = Math.min(t1, W2);
      if (a1 > a0) seg1.push({ b: r.b, t0: a0, t1: a1 });
      const n0 = Math.max(t0, W2), n1 = Math.min(t1, dayMs);
      if (n1 > n0) seg2.push({ b: r.b, t0: n0, t1: n1 });           // 21:00–24:00 段
      if (t0 < W1) {                                                 // 凌晨 0:00–9:00 段
        const m0 = t0, m1 = Math.min(t1, W1);
        if (m1 > m0) seg2.push({ b: r.b, t0: m0 + dayMs, t1: m1 + dayMs });  // 映射到 24h–33h 虚拟域，紧接夜间段
      }
    }
    // 贪心分行：与前序块重叠或间隔不足 2 分钟的换子行，最多 4 行
    // （命中已有行时必须把块 push 进该行，否则行内只有一个首块、重叠检测失效）
    const place = (segs, origin) => {
      segs.sort((x, y) => x.t0 - y.t0);
      const rows = [];
      for (const s of segs) {
        s.left = (s.t0 - origin) / h12 * 100;   // origin：轴1=9时、轴2=21时（凌晨块已 +24h 平移到虚拟域）
        s.width = Math.max(1.2, (s.t1 - s.t0) / h12 * 100);
        let ri = rows.findIndex((row) => row.every((x) => x.t1 + 2 * 60000 <= s.t0));
        if (ri < 0 && rows.length < 4) { rows.push([s]); ri = rows.length - 1; }
        else if (ri < 0) ri = 0;
        rows[ri].push(s);
        s.row = ri;
      }
      return rows.length;
    };
    place(seg1, W1);
    place(seg2, W2);
    days.push({ dayStart, seg1, seg2 });
  }
  const H1 = Math.max(1, ...days.map((d) => d.seg1.length ? Math.max(...d.seg1.map((x) => x.row)) + 1 : 0)) * 36 + 8;
  const H2 = Math.max(1, ...days.map((d) => d.seg2.length ? Math.max(...d.seg2.map((x) => x.row)) + 1 : 0)) * 36 + 8;

  const mkTicks = (vals, labels, originH) => vals.map((h, idx) =>
    '<span class="book-tick" style="left:' + ((h - originH) / 12 * 100).toFixed(2) + '%">' + labels[idx] + '</span>').join('');

  const blockHtml = (s, dayStart) => {
    // 最小宽度 144px（2026-12-01 用户要求翻倍，节目名尽量显完）；
    // 块靠轨道右缘时按剩余空间收缩（最低 56px），否则 min-width 会溢出被裁掉
    const room = 100 - s.left - s.width;
    const mw = Math.round(Math.max(56, Math.min(144, room > 12 ? 144 : 144 * room / 12)));
    return '<div class="book-block" data-bid="' + esc(s.b.id) +
      '" title="' + esc((s.b.title || s.b.channel) + ' ' + hm(dayStart + (s.t0 % dayMs)) + '-' + hm(dayStart + (s.t1 % dayMs))) +
      '" style="left:' + s.left.toFixed(2) + '%;width:' + s.width.toFixed(2) +
      '%;min-width:' + mw + 'px;top:' + (4 + s.row * 36) + 'px">' +
      // 两行版式：节目名一行 + 起止时间一行（截断时保住的是节目名）
      '<div class="bb-t">' + esc(s.b.title || s.b.channel) + '</div>' +
      '<div class="bb-h">' + esc(hm(dayStart + (s.t0 % dayMs)) + '–' + hm(dayStart + (s.t1 % dayMs))) + '</div></div>';
  };

  // 分组布局（2026-12-01 用户反馈：两条刻度堆在顶部与泳道对不上号）：
  //   「白天 9–21」和「夜间 21–次日9」各成一组，组头刻度紧贴组内第一条轨道，
  //   同组内 3 天轨道同宽对齐，一眼看出哪条刻度配哪些轨道。
  const groups = [
    { seg: 'seg1', H: H1, name: '白天 · 9时 – 21时',
      ticks: mkTicks([9, 12, 15, 18, 21], ['9时', '12时', '15时', '18时', '21时'], 9) },
    { seg: 'seg2', H: H2, name: '夜间 · 21时 – 次日9时',
      ticks: mkTicks([21, 24, 27, 30, 33], ['21时', '24时', '3时', '6时', '9时'], 21) },
  ];
  let html = '';
  for (const gp of groups) {
    html += '<div class="book-group"><div class="book-group-head">' + gp.name + '</div>' +
      '<div class="book-lane book-ruler"><span class="book-lane-day"></span>' +
      '<div class="book-track book-ruler-track">' + gp.ticks + '</div></div>';
    for (let i = 0; i < days.length; i++) {
      const d = days[i], seg = d[gp.seg];
      if (!seg.length && i > 0) continue;   // 空轨道且非今天：不渲染（今天始终渲染，给 now 线留锚点）
      let nowline = '';
      if (i === 0) {
        const t = now - base;
        if (gp.seg === 'seg1' && t >= W1 && t < W2) nowline = '<div class="book-nowline" style="left:' + ((t - W1) / h12 * 100).toFixed(2) + '%"></div>';
        if (gp.seg === 'seg2' && t >= W2) nowline = '<div class="book-nowline" style="left:' + ((t - W2) / h12 * 100).toFixed(2) + '%"></div>';
        if (gp.seg === 'seg2' && t < W1) nowline = '<div class="book-nowline" style="left:' + ((t + dayMs - W2) / h12 * 100).toFixed(2) + '%"></div>';
      }
      html += '<div class="book-lane"><span class="book-lane-day">' + dayLabel(d.dayStart) + '</span>' +
        '<div class="book-track" style="height:' + gp.H + 'px" data-day="' + d.dayStart + '">' + nowline +
        seg.map((x) => blockHtml(x, d.dayStart)).join('') + '</div></div>';
    }
    html += '</div>';
  }
  g.innerHTML = html;
  g.hidden = false;
  // 20s 轮询会重画列表把气泡清掉：重画后按记录的 bid 原位恢复气泡
  if (popBid) {
    const el = g.querySelector('.book-block[data-bid="' + popBid + '"]');
    const b = loadBook().find((x) => x.id === popBid);
    if (el && b) openBookPop(b, dayLabel(Number(el.closest('.book-track').dataset.day) || base), el);
  }
  // 点击块 → 就地弹出节目详情气泡（完整标题/频道/时段/状态 + 切台/删除）
  g.querySelectorAll('.book-block').forEach((el) => {
    el.addEventListener('click', (ev) => {
      ev.stopPropagation();
      const track = el.closest('.book-track');
      const dayStart = Number(track && track.dataset.day) || base;
      const list2 = loadBook();
      const b = list2.find((x) => x.id === el.dataset.bid);
      if (!b) return;
      openBookPop(b, dayLabel(dayStart), el);
    });
  });
}

/* 甘特块详情气泡：展示完整节目信息，可就地切台/删除 */
function closeBookPop() {
  const p = document.querySelector('.book-pop');
  if (p) p.remove();
}

function openBookPop(b, dayLabel_, anchor) {
  closeBookPop();
  const g = $('bookGantt');
  if (!g) return;
  const now = Date.now();
  const st = bookStatus(b, now);
  const recurring = b.days && b.days !== 'once';
  const win = bookWindow(b, now);
  const pop = document.createElement('div');
  pop.className = 'book-pop';
  pop._bid = b.id;   // 重画恢复用
  pop.innerHTML =
    '<div class="book-pop-title">' + esc(b.title || b.channel) + '</div>' +
    '<div class="book-pop-meta">' + esc(b.channel) + ' · ' + esc(dayLabel_) + (recurring ? ' · ' + esc(REC_DAYS_LABEL[b.days] || '重复') : '') + '</div>' +
    '<div class="book-pop-meta">' + hm(win.s) + ' – ' + hm(win.e) + ' · 到点自动切台</div>' +
    '<div class="book-pop-meta">状态：' + esc(st) + '</div>' +
    '<div class="book-pop-acts">' +
    '<button class="rec-act" data-bop="play">切到该节目</button>' +
    '<button class="rec-act stop" data-bop="del">删除</button>' +
    '<button class="rec-act" data-bop="close">收起</button></div>';
  g.appendChild(pop);
  // 定位：块正下方，左右夹在容器内；块下方在抽屉可视区放不下时才翻到块上方
  // （翻转判断必须用 .settings-body 可视区，不能用 g 高度——气泡 absolute 超出 g
  //  底部只会让抽屉出滚动条，不影响显示；误判会把气泡翻到莫名其妙的位置）
  const gr = g.getBoundingClientRect(), ar = anchor.getBoundingClientRect();
  const body = g.closest('.settings-body');
  const br2 = body ? body.getBoundingClientRect() : gr;
  const w = 248, estH = 150;
  let left = Math.min(Math.max(ar.left - gr.left, 4), gr.width - w - 4);
  let top = ar.bottom - gr.top + 4;
  const absBottom = gr.top + top + estH;
  if (absBottom > br2.bottom - 8 && ar.top - br2.top > estH + 16) {
    top = ar.top - gr.top - estH - 4;
  }
  pop.style.left = Math.max(4, left) + 'px';
  pop.style.top = Math.max(4, top) + 'px';
  pop.addEventListener('click', (ev) => ev.stopPropagation());
  pop.querySelectorAll('.rec-act').forEach((el) => {
    el.addEventListener('click', (ev) => {
      ev.stopPropagation();
      const op = el.dataset.bop;
      if (op === 'close') { closeBookPop(); return; }
      if (op === 'play') { closeBookPop(); bookPlay(b); return; }
      if (op === 'del') {
        const list2 = loadBook();
        const idx = list2.findIndex((x) => x.id === b.id);
        if (idx >= 0) {
          list2.splice(idx, 1);
          // saveBook 单点广播 book:changed，由本文件末尾的订阅重画（不直接调 renderBookList：
          // 那会形成 renderBookGantt → openBookPop → renderBookList → renderBookGantt 的函数级环）。
          saveBook(list2, { source: 'notify', act: 'remove' });
          toast('已删除预约：' + (b.title || b.channel));
          closeBookPop();
        }
      }
    });
  });
  document.addEventListener('click', closeBookPop, { once: true });
}

/* 待办条数 → 侧栏铃铛红点（2026-12-12 十改）。
 * 只数**还没播的**（待播放 / 即将开始）：已播放、已跳过、已错过都是终态，算进去红点
 * 就永远清不掉，用户很快学会无视它 —— 那这颗点等于白画。
 * 本域只写 notifyCount.book 这一格，怎么合成红标、要不要显示由 00-core 的
 * refreshNotifyBadge() 决定（录制那边写 notifyCount.rec，两边共用一份画法）。 */
function refreshBookBadge(list, now) {
  const arr = list || loadBook();
  now = now || Date.now();
  notifyCount.book = arr.filter((b) => {
    const st = bookStatus(b, now);
    return st === '待播放' || st === '即将开始';
  }).length;
  refreshNotifyBadge();
}

function renderBookList() {
  const box = $('bookList'), empty = $('bookEmpty');
  if (!box) return;
  const now = Date.now();
  // 清理旧条目（2026-12-01 用户指定）：once 已终结（已播放/已跳过/已错过）超 4 小时删掉；
  // 重复预约长期保留（lastResult 按天记录）。原 30 天太长，列表全被历史条目堆满。
  let list = loadBook().filter((b) => {
    if (b.days && b.days !== 'once') return true;
    const terminal = b.played || b.skipped || now - (b.startTs || 0) > 90 * 1000;
    return !terminal || now - (b.startTs || 0) < 4 * 3600 * 1000;
  });
  if (list.length !== loadBook().length) saveBook(list, { silent: true });
  list.sort((a, b) => bookNextTs(a, now) - bookNextTs(b, now));
  empty.hidden = list.length > 0;
  box.hidden = !list.length;
  refreshBookBadge(list, now);
  renderBookGantt(list, now);
  if (!list.length) return;
  let html = '', lastDay = '';
  for (const b of list) {
    const st = bookStatus(b, now);
    const nextTs = bookNextTs(b, now);
    const day = dayLabel(nextTs);
    if (day !== lastDay) {
      html += '<div class="book-day">' + day + ' · ' + new Date(nextTs).toDateString().slice(0, 3) + '</div>';
      lastDay = day;
    }
    const stCls = st === '已播放' || st === '今天已播' ? 'book-st-done'
      : st === '待播放' ? '' : 'book-st-warn';
    const conflicts = bookConflicts(b, now);
    const recurring = b.days && b.days !== 'once';
    const win = bookWindow(b, now);
    const rangeTxt = recurring
      ? (REC_DAYS_LABEL[b.days] || '重复') + ' ' + hm(win.s) + '–' + hm(win.e) + ' · 下次 ' + day + ' ' + hm(win.s) + ' 自动切台'
      : hm(win.s) + '–' + hm(win.e) + ' · ' + day + ' ' + hm(win.s) + ' 自动切台';
    html += '<div class="rec-item sched" data-bid="' + esc(b.id) + '">' +
      '<div class="rec-top"><span class="rec-title">' + esc(b.title || b.channel) + '</span>' +
      '<span class="rec-state book-st ' + stCls + '">' + st + '</span></div>' +
      '<div class="rec-meta">' + esc(b.channel) + ' · ' + rangeTxt + '</div>' +
      ((st === '已跳过' || st === '今天被跳过') && b.skippedBy ? '<div class="rec-meta rec-err">被「' + esc(b.skippedBy) + '」覆盖</div>' : '') +
      (conflicts.length && (st === '待播放' || st === '即将开始') ? '<div class="rec-meta rec-err">' + icon('warn', 12) + ' 与「' + esc(conflicts[0].title || conflicts[0].channel) + '」时段重叠，到点将播后添加的这条' + (conflicts.length > 1 ? ' 等' + conflicts.length + '条' : '') + '</div>' : '') +
      '<div class="rec-acts">' +
      '<button class="rec-act" data-bop="play" data-bid="' + esc(b.id) + '">切到该节目</button>' +
      '<button class="rec-act stop" data-bop="del" data-bid="' + esc(b.id) + '">删除</button>' +
      '</div></div>';
  }
  box.innerHTML = html;
  box.querySelectorAll('.rec-act').forEach((el) => {
    el.addEventListener('click', () => {
      const id = el.dataset.bid, op = el.dataset.bop;
      const list2 = loadBook();
      const b = list2.find((x) => x.id === id);
      if (!b) return;
      if (op === 'del') {
        list2.splice(list2.indexOf(b), 1);
        saveBook(list2, { source: 'notify', act: 'remove' });
        toast('已删除预约：' + (b.title || b.channel));
        return;
      }
      if (op === 'play') { bookPlay(b); return; }
    });
  });
}


/* 到点执行：切台播放。先收所有抽屉（hideAllDrawers → DRAWER_IDS） */
function bookPlay(b) {
  const a = state.aggregated.find((x) => normName(x.name) === normName(b.channel));
  if (!a || !a.items.length) { toast('频道不在当前清单里：' + b.channel); return false; }
  hideAllDrawers();
  playChannel(a.items[0].ch, null, false);
  toast('预约播放：' + (b.title || b.channel) + '（' + b.channel + '）');
  return true;
}

/* 30s tick：到点切台（90 秒窗口）、冲突裁决（最新创建的赢）、2 分钟前提醒、错过标记。
   once 用绝对时间一次性；重复预约每天按 timeHM 触发，lastDay+lastResult 记录当天结果 */
function bookTick() {
  const list = loadBook();
  if (!list.length) return;
  const now = Date.now();
  const today = new Date(now).toDateString();
  let dirty = false;
  const due = list.filter((b) => {
    if (b.days && b.days !== 'once') {
      return b.lastDay !== today && ruleDayMatch(b.days, new Date(now)) && bookTargetTs(b, now) <= now;
    }
    return !b.played && !b.skipped && !b.missed && b.startTs <= now;
  });
  if (due.length) {
    // 最后创建的赢（seq 递增）；其余标记跳过。超 90 秒窗口的视为错过（App 没开着）
    let winner = due[0];
    for (const b of due) if ((b.seq || 0) > (winner.seq || 0)) winner = b;
    const wStart = (winner.days && winner.days !== 'once') ? bookTargetTs(winner, now) : winner.startTs;
    const fresh = now - wStart <= 90 * 1000;
    for (const b of due) {
      if (b === winner) continue;
      if (b.days && b.days !== 'once') { b.lastDay = today; b.lastResult = 'skipped'; }
      else { b.skipped = true; }
      b.skippedBy = winner.title || winner.channel;
      dirty = true;
    }
    if (fresh && bookPlay(winner)) {
      if (winner.days && winner.days !== 'once') { winner.lastDay = today; winner.lastResult = 'played'; }
      else { winner.played = true; winner.playedAt = now; }
    } else {
      if (winner.days && winner.days !== 'once') { winner.lastDay = today; winner.lastResult = 'missed'; }
      else { winner.missed = true; }
      toast('预约已错过：' + (winner.title || winner.channel) + ' ' + hm(wStart));
    }
    dirty = true;
  }
  /* 开播前提醒（SET-VIEW 2026-12-16）：提前几分钟由「设置 → 录制 → 开播前提醒」决定
     （settings.bookRemind，0=不提醒 / 3 / 5 分钟；原来写死 2 分钟）。
     leadMs <= 0 时整段跳过：不提示、也不置 reminded（用户后来改成要提醒时仍能补上）。
     once 一次；重复预约每天提醒一次（remindDay 防重）。 */
  const leadMs = (Number(settings.bookRemind) || 0) * 60000;
  if (leadMs > 0) for (const b of list) {
    if (b.days && b.days !== 'once') {
      if (b.lastDay === today || b.remindDay === today) continue;
      if (!ruleDayMatch(b.days, new Date(now))) continue;
      const t0 = bookTargetTs(b, now);
      if (t0 - now <= leadMs && t0 > now) {
        b.remindDay = today; dirty = true;
        toast('预约提醒：' + (b.title || b.channel) + '（' + b.channel + '）即将在 ' + hm(t0) + ' 开播');
      }
      continue;
    }
    if (b.played || b.skipped || b.missed) continue;
    if (!b.reminded && b.startTs - now <= leadMs && b.startTs > now) {
      b.reminded = true; dirty = true;
      toast('预约提醒：' + (b.title || b.channel) + '（' + b.channel + '）即将在 ' + hm(b.startTs) + ' 开播');
    }
  }
  if (dirty) {
    saveBook(list);
    if (!$('notifyScrim').hidden) renderBookList();
  }
  /* 红点每个 tick 都重算（不管面板开没开）：预约从「待播放」变「已错过」是**时间**推的，
     既没有 dirty、也就走不到 renderBookList。不在这里补一刀，铃铛上会一直挂着过期的条数。 */
  refreshBookBadge(list);
}

/* 预约序号：冲突裁决「最新添加的赢」依赖 seq 递增 */
let BOOK_SEQ = Date.now() % 100000;
function setupBooking() {
  try {
    if (window.__bookBound) return;
    window.__bookBound = true;
    /* 面板的开关不在这里（2026-12-12 十改）：铃铛、X、点遮罩统一挂在
       14-shell-mobile.js 的 setupRailManage()。本文件只填「预约」这一段的内容。
       2026-12-13 十五改：设置页那颗「打开提醒」（#bookOpenList）的绑定也不在这里 ——
       它长在设置面板里，绑在 17-settings-ui。原因是**静态依赖环**：这里一旦调
       setSettingsOpen 就形成 62-book → 17-settings-ui，而 17 → 31-sources-ui →
       36-epg-ui → 62-book 这条链本来就存在，于是四文件成环（layers.test.js 立刻红）。 */

    // 频道下拉 + 节目预览（点节目行填开播时间，与定时录制同款交互）
    const bookSel = $('bookChannel');
    const renderBookEpg = () => renderChannelEpgPreview('bookEpg', bookSel, (p) => {
      bookSel._epg = { title: p.title, start: p.start, stop: p.stop };
      $('bookTime').value = p.hm;
    });
    bookSel.addEventListener('change', () => { bookSel._epg = null; renderBookEpg(); });
    $('bookAddBtn').addEventListener('click', () => {
      const chans = bookSel._chans || [];
      const ch = chans.find((c) => normName(c.name) === bookSel.value);
      if (!ch) { toast('请先选一个频道'); return; }
      const t = $('bookTime').value;
      if (!t) { toast('请设置开播时间'); return; }
      const days = $('bookDays') ? $('bookDays').value : 'once';
      const recurring = days !== 'once';
      let startTs, stopTs, title;
      if (bookSel._epg) {
        title = bookSel._epg.title;
        stopTs = bookSel._epg.stop;
        startTs = bookSel._epg.start;
      } else {
        const [hh, mm] = t.split(':').map(Number);
        const d = new Date(); d.setHours(hh || 0, mm || 0, 0, 0);
        startTs = d.getTime();
      }
      // 重复预约：startTs 只作首日参考，真正触发按 timeHM+days 每天对齐
      const timeHM = t;
      if (recurring) {
        const [hh, mm] = t.split(':').map(Number);
        const d = new Date(); d.setHours(hh || 0, mm || 0, 0, 0);
        startTs = d.getTime();
      }
      const list = loadBook();
      const dup = recurring
        ? list.some((b) => b.channel === ch.name && b.timeHM === timeHM && b.days === days)
        : list.some((b) => b.channel === ch.name && Math.abs((b.startTs || 0) - startTs) < 60000);
      if (dup) { toast('该频道同一时间已有预约'); return; }
      const list2 = loadBook();
      const entry = {
        id: 'b' + Date.now() + Math.random().toString(36).slice(2, 6),
        seq: ++BOOK_SEQ,
        channel: ch.name, tvgId: ch.tvgId || '',
        title: title || (ch.name + ' ' + hm(startTs)),
        startTs, stopTs, created: Date.now(),
        days, timeHM,
      };
      list2.push(entry);
      saveBook(list2);
      // 手动填时间（没点节目行）时异步按时间查 EPG 补节目名与时长
      if (!title) {
        loadEpg().then((epg) => {
          const key = epgKey(ch.tvgId, ch.name);
          const hit = (epg.map.get(key) || epg.map.get(normName(ch.name)) || [])
            .find((p) => Math.abs(p.start - bookTargetTs(entry)) < 25 * 60000);
          if (hit) {
            const cur = loadBook().find((x) => x.id === entry.id);
            if (cur && !cur.played) {
              cur.title = hit.title || cur.title;
              cur.stopTs = hit.stop;
              saveBook(loadBook().map((x) => x.id === entry.id ? cur : x));
              if (!$('notifyScrim').hidden) renderBookList();
            }
          }
        }).catch(() => {});
      }
      const cfs = bookConflicts(entry);
      toast('已预约：' + entry.title + '（' + (REC_DAYS_LABEL[days] || '仅一次') + '）' +
        ' ' + dayLabel(bookNextTs(entry)) + ' ' + hm(bookNextTs(entry)) +
        (cfs.length ? '（与「' + (cfs[0].title || cfs[0].channel) + '」时段重叠，到点播这条）' : '，到点自动切台'));
      renderBookList();
    });
    setInterval(bookTick, 30000);
    setTimeout(bookTick, 3000);
    renderBookList();
    bookEpgRenderer = renderBookEpg;
  } catch (e) {
    toast('预约面板初始化失败：' + errText(e));
    try {
      webLog('setupBooking: ' + e.message, WEB_SETUP_FAIL);
    } catch (_) {}
  }
}
let bookEpgRenderer = null;

/* 抽屉开/关（与录制同款；层级翻转后无需再收 mpv 画面层）。
 * 「开」统一走 00-core 的 openNotifyDrawer('book') —— 分段切换、徽标重画、emit 都在那里。 */
function openBookDrawer() {
  try {
    openNotifyDrawer('book');
    fillChannelSelect('bookChannel');
    if (typeof bookEpgRenderer === 'function') bookEpgRenderer();
    renderBookList();
  } catch (e) { toast('预约面板打开失败：' + errText(e)); }
}
function closeBookDrawer() {
  closeNotifyDrawer();
}

/* ---------- 本模块对外暴露的菜单命令（预约） ---------- */
cmds.on('book', openBookDrawer);

/* 预约有变就把列表重画一次。广播与订阅都在本文件，但调用方向是单向的：
   弹层只管「我改了数据」这件事，不认识 renderBookList。 */
bus.on(EV.bookChanged, () => { renderBookList(); });

/* 面板被打开 → 重画预约清单。理由同 60-rec 那条：
 * recTasksChanged / bookChanged 是「数据变了」，notifyOpened 是「我要看」。
 * ⚠️ 2026-12-13 十五改去掉了 `pane === 'book'` 这层过滤：浮层里两份清单同时可见。 */
bus.on(EV.notifyOpened, () => { renderBookList(); });

/* SET-VIEW（2026-12-16）：设置的「预约」页已删除（任务归铃铛「我的任务」），
   原来订阅 settingsTabChanged==='book' 重画甘特的那条一并移除；
   清单重画仍由 bookChanged / notifyOpened 两条触发（见上）。 */
