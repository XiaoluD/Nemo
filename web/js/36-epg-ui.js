'use strict';
/* ---------- EPG 面板（节目单时间线）（2026-12-08 从 31-sources-ui.js 拆出） ----------
 * 节目单面板：日期切换、时间线渲染、点节目起播、回看角标。
 * 数据来自 33-epg-domain.js（loadEpg / epgListFor），本文件只管画和点。 */

const IC_CAL = '<svg viewBox="0 0 24 24" width="10" height="10" aria-hidden="true"><path fill="currentColor" d="M19 4h-1V2h-2v2H8V2H6v2H5a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h14a2 2 0 0 0 2-2V6a2 2 0 0 0-2-2zm0 16H5V10h14zM5 8V6h14v2z"/></svg>';
const IC_REC = '<svg viewBox="0 0 24 24" width="10" height="10" aria-hidden="true"><circle cx="12" cy="12" r="7" fill="currentColor"/></svg>';

function epgTimelineHtml(list, canReplay, now) {
  const px = 8;
  const d = new Date(now + epgDay * 86400000);
  const dayStart = new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();
  const dayEnd = dayStart + 86400000;
  const width = 1440 * px;
  let ticks = '';
  for (let m = 0; m <= 1440; m += 60) {
    const ts = dayStart + m * 60000;
    ticks += '<div class="eg-tick" style="left:' + (m * px) + 'px"><span>' + hm(ts) + '</span></div>';
  }
  let blocks = '';
  for (const p of list) {
    if (p.stop <= dayStart || p.start >= dayEnd) continue;
    const left = Math.max(0, (p.start - dayStart) / 60000 * px);
    const right = Math.min(width, (p.stop - dayStart) / 60000 * px);
    const w = right - left;
    if (w < 8) continue;
    const cls = p.stop <= now ? 'past' : (p.start <= now ? 'now' : 'next');
    const live = cls === 'now' ? '<span class="eg-live">直播</span>' : '';
    const replayTag = cls === 'past' && canReplay ? '<span class="epg-tag re">回看</span>' : '';
    let bar = '';
    if (cls === 'now') {
      const pct = Math.max(0, Math.min(100, ((now - p.start) / (p.stop - p.start)) * 100));
      bar = '<div class="tl-bar"><i data-s="' + p.start + '" data-e="' + p.stop + '" style="width:' + pct.toFixed(1) + '%"></i></div>';
    }
    const ops = (cls !== 'past' && w > 72) ? '<span class="tl-ops">' +
      '<button class="tl-ic" data-act="book" title="预约：到点自动切台播放">' + IC_CAL + '</button>' +
      (recSupport() ? '<button class="tl-ic" data-act="rec" title="录制这一档节目">' + IC_REC + '</button>' : '') +
      '</span>' : '';
    blocks += '<div class="eg-block tl-block ' + cls + (ops ? ' has-ops' : '') + '" style="left:' + left.toFixed(0) + 'px;width:' + Math.max(6, w - 3).toFixed(0) + 'px"' +
      ' data-s="' + p.start + '" data-e="' + p.stop + '" data-t="' + escapeHtml(p.title || '') + '"' +
      ' title="' + escapeHtml(hm(p.start) + '–' + hm(p.stop) + ' ' + (p.title || '') + (p.desc ? '\n' + p.desc : '')) + '">' +
      live +
      '<div class="tl-time">' + hm(p.start) + '–' + hm(p.stop) + '</div>' +
      '<div class="tl-title">' + replayTag + escapeHtml(p.title || '—') + '</div>' +
      bar + ops + '</div>';
  }
  let line = '';
  if (now >= dayStart && now < dayEnd) {
    line = '<div class="eg-nowline tl-nowline" style="left:' + ((now - dayStart) / 60000 * px).toFixed(1) + 'px"></div>';
  }
  return '<div class="epg-tl" id="epgTl"><div class="epg-tl-track" style="width:' + width + 'px">' +
    '<div class="epg-tl-scale">' + ticks + '</div>' +
    '<div class="epg-tl-row">' + blocks + '</div>' + line + '</div></div>';
}

function epgTimelineBind(box, ch, canReplay) {
  const tl = box.querySelector('#epgTl');
  if (!tl) return;
  // ch 可能是回看中的临时对象（url 带 playbacktime，liveUrl 才是原直播线路）：
  // 录制/切台都得用原线路，不然录/播的是那条本机回看地址
  const liveUrl = ch.liveUrl || ch.url;
  tl.addEventListener('click', async (e) => {
    // 快捷图标：预约 / 录制（直接执行，不弹详情）
    const ic = e.target.closest('.tl-ic');
    if (ic) {
      e.stopPropagation();
      const block = ic.closest('.eg-block');
      const start = +block.dataset.s, stop = +block.dataset.e, title = block.dataset.t || '';
      if (ic.dataset.act === 'book') { bookQuick(ch, { start, stop, title }); return; }
      if (ic.dataset.act === 'rec' && recSupport()) {
        const url = resolvePlayUrl(liveUrl);
        const [, err] = await recCreate(url, ch.name, title, start - 120000, (stop - start) / 1000 + 240);
        toast(err ? '创建失败：' + err : '已创建录制：' + title);
      }
      return;
    }
    const block = e.target.closest('.eg-block');
    if (!block) return;
    const start = +block.dataset.s, stop = +block.dataset.e;
    if (stop <= Date.now()) {
      if (canReplay) {
        startReplay(ch, start, stop, state.activeSource);
      } else toast('该频道不支持回看');
      return;
    }
    if (start > Date.now()) { bookQuick(ch, { start, stop, title: block.dataset.t || '' }); return; }
    // 正在播：切到这个台（回看中点它 = 回到这个台的直播线路）
    if (ch.liveUrl) {
      const live = Object.assign({}, ch, { url: ch.liveUrl });
      delete live.liveUrl;
      playChannel(live, state.activeSource);
    } else playChannel(ch, state.activeSource);
  });
}

let epgSeq = 0;
let epgDay = 0;   // 节目单日期偏移：0=今天，-7..-1=过去 7 天（回看），1..6=未来几天

function epgDayLabel(offset) {
  const d = new Date(Date.now() + offset * 86400000);
  const prefix = offset === 0 ? '今天 ' : offset === 1 ? '明天 '
    : offset === -1 ? '昨天 ' : offset === -2 ? '前天 ' : '';
  return prefix + d.toLocaleDateString('zh-CN', { month: '2-digit', day: '2-digit' }) +
    ' 周' + '日一二三四五六'[d.getDay()];
}

/* 按日期偏移过滤节目（offset=0 保持整档含过去节目，回看依赖它） */
function epgDayList(list, offset) {
  if (!offset) return list;
  const d = new Date(Date.now() + offset * 86400000);
  const dayStart = new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();
  const dayEnd = dayStart + 86400000;
  return list.filter((p) => p.start < dayEnd && p.stop > dayStart);
}

async function renderEpg() {
  const box = $('epg');
  if (!box || box.hidden) return;
  const cur = state.current;
  if (!cur) { box.innerHTML = '<div class="epg-empty">选择频道后显示节目单</div>'; return; }
  const seq = ++epgSeq;
  box.innerHTML = '<div class="epg-head"><span>节目单 · ' + escapeHtml(cur.name) +
    '</span><span class="epg-sub">加载中…</span></div>';
  let epg;
  try {
    epg = await loadEpg();
  } catch (e) {
    if (seq === epgSeq) {
      box.innerHTML = '<div class="epg-head"><span>节目单</span><span class="epg-sub">加载失败 ' +
        escapeHtml(String(e.message || e)) + '</span></div>';
    }
    return;
  }
  if (seq !== epgSeq) return;
  // 匹配两级：先 tvg-id（清单里已对齐 fanmingming e.xml 的 id，如 CCTV1综合→CCTV1），
  // 再退频道显示名（卫视类两者本就一致；4K 后缀会被 normName 归一化掉）
  const list = epgListFor(cur);
  if (!list.length) {
    box.innerHTML = '<div class="epg-head"><span>节目单 · ' + escapeHtml(cur.name) +
      '</span><span class="epg-sub">暂无数据</span></div>';
    return;
  }
  const now = Date.now();
  const dayListFull = epgDayList(list, epgDay);
  const canReplay = await catchupSupported(cur);
  const declared = channelSupportsCatchup(cur);
  const hint = canReplay
    ? (yspCatchupSlug(cur) ? '· 点历史节目回看（支持 7 天内） / 正在播点击切台 / 未来节目点击预约'
      : '· 点历史节目回看 / 正在播点击切台 / 未来节目点击预约')
    : (declared ? '· 该源未实现回看' : '· 该频道不支持回看');
  box.innerHTML = '<div class="epg-head"><span>节目单 · ' + escapeHtml(cur.name) + '</span>' +
    '<span class="epg-sub">' + hint + '</span></div>' +
    '<div class="epg-days">' +
    '<button class="ec-btn day-nav" id="epgDayPrev" title="前一天"' + (epgDay <= -7 ? ' disabled' : '') + '>‹</button>' +
    '<span class="epg-day-label">' + epgDayLabel(epgDay) + '</span>' +
    '<button class="ec-btn day-nav" id="epgDayNext" title="后一天"' + (epgDay >= 6 ? ' disabled' : '') + '>›</button>' +
    (epgDay !== 0 ? '<button class="ec-btn day-nav" id="epgDayToday">回到今天</button>' : '') +
    '</div>' +
    epgTimelineHtml(dayListFull, canReplay, now);

  // 日期导航：-7..6（XMLTV 内存窗口 [now-7d, now+6d]，过去 7 天供回看）
  const nav = (delta) => {
    epgDay = Math.max(-7, Math.min(6, epgDay + delta));
    renderEpg();
  };
  const prev = $('epgDayPrev'), next = $('epgDayNext'), todayBtn = $('epgDayToday');
  if (prev) prev.addEventListener('click', () => nav(-1));
  if (next) next.addEventListener('click', () => nav(1));
  if (todayBtn) todayBtn.addEventListener('click', () => { epgDay = 0; renderEpg(); });

  epgTimelineBind(box, cur, canReplay);

  // 打开时把时间轴滚到当前时刻附近（居左 1/3 处）；非今天视图停在轴头
  const tl = $('epgTl');
  if (tl) {
    const anchor = epgDay === 0
      ? (tl.querySelector('.tl-block.now')?.offsetLeft ?? (Date.now() - new Date().setHours(0, 0, 0, 0)) / 60000 * 8)
      : 0;
    tl.scrollLeft = Math.max(0, anchor - tl.clientWidth / 3);
  }

  // 「正在播放」进度条与 now 线 30s 推进（面板关了自动停）
  clearInterval(window.__epgPanelTimer);
  window.__epgPanelTimer = setInterval(() => {
    if (box.hidden || !state.current) { clearInterval(window.__epgPanelTimer); return; }
    const nowTs = Date.now();
    const bar = box.querySelector('.tl-block.now .tl-bar i');
    if (bar) {
      const p = { start: +bar.dataset.s, stop: +bar.dataset.e };
      const pct = Math.max(0, Math.min(100, ((nowTs - p.start) / (p.stop - p.start)) * 100));
      bar.style.width = pct.toFixed(1) + '%';
    }
    const line = box.querySelector('.tl-nowline');
    if (line && epgDay === 0) {
      const dayStart = new Date(); dayStart.setHours(0, 0, 0, 0);
      if (nowTs >= +dayStart && nowTs < +dayStart + 86400000) {
        line.style.left = ((nowTs - +dayStart) / 60000 * 8).toFixed(1) + 'px';
      }
    }
  }, 30000);
}

const EPG_OPEN_KEY = STORE_KEYS.epgOpen;
function setupEpgPanel() {
  /* 契约 docs/ui-contract.md §6：setup* 必须自带 try-catch + jslog。
     它跑在 initApp 中途，抛出去会连带后面几个 setup 与首屏渲染一起不执行。 */
  try {
    const box = $('epg'), btn = $('epgBtn');
    if (!box || !btn) return;
    const apply = (open) => {
      box.hidden = !open;
      btn.classList.toggle('on', open);
      store.setBool(EPG_OPEN_KEY, open);
      if (open) renderEpg();
    };
    btn.addEventListener('click', () => apply(box.hidden));
    let open = false;
    open = store.bool(EPG_OPEN_KEY);
    apply(open);
  } catch (e) {
    try {
      webLog('setupEpgPanel: ' + e.message, WEB_SETUP_FAIL);
    } catch (_) { /* 日志通道自己不许把启动带崩 */ }
  }
}

