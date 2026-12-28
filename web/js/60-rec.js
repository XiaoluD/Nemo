'use strict';
/* ---------- 录制任务（仅内嵌版；观看与录制分离，2026-12-02） ----------
 * 原生侧 RecordingManager：每路任务 = 独立 headless mpv + stream-record 字节级
 * 流拷贝（零转码），并发上限 5、磁盘余量 10GB 闸；mp4 录完走 AVFoundation 无损
 * 转封装。网页侧职责：入口按钮/徽标、任务抽屉、EPG「每天」循环规则（存
 * localStorage，60s tick 到点派发 rec-create；规则在网页层，重启 App 也不丢）。
 *
 * 2026-12-08 拆分：预约引擎与预约抽屉搬到 62-book.js，共用选择器搬到 55-epg-picker.js。 */

/* ---------- 录制任务（仅内嵌版；观看与录制分离，2026-12-02） ----------
 * 原生侧 RecordingManager：每路任务 = 独立 headless mpv + stream-record 字节级
 * 流拷贝（零转码），并发上限 5、磁盘余量 10GB 闸；mp4 录完走 AVFoundation 无损
 * 转封装。网页侧职责：入口按钮/徽标、任务抽屉、EPG「每天」循环规则（存
 * localStorage，60s tick 到点派发 rec-create；规则在网页层，重启 App 也不丢）。 */

const recSupport = () => capOn('rec');
const REC_FORMAT_KEY = STORE_KEYS.recFormat;
const REC_RULES_KEY = STORE_KEYS.recRules;
/* 一次性迁移（v1.4.5，2026-12-01）：旧版 dispatch 先设 lastDay 后创建任务，创建失败
   规则当天永久卡死。把 lastDay=今天的规则解冻一次，交给新版「成功才记 lastDay」重试。 */
try {
  if (!store.str(STORE_KEYS.lastdayMig)) {
    const _migRules = loadRecRules();
    const _today = new Date().toISOString().slice(0, 10);
    let _migChanged = false;
    for (const r of _migRules) {
      if (r.lastDay === _today) { r.lastDay = ''; _migChanged = true; }
    }
    if (_migChanged) saveRecRules(_migRules);
    store.set(STORE_KEYS.lastdayMig, '1');
  }
} catch (e) { /* 迁移失败不阻塞 */ }
const REC_COMPRESS_KEY = STORE_KEYS.recCompress;

function recCompress() {
  return store.bool(REC_COMPRESS_KEY);
}

/* JS 错误回传原生 NSLog（2026-12-01）：WKWebView 里 JS 静默挂掉已坑过多次
 * （设置面板打不开、快捷键失灵都是），界面无反应时统一日志是唯一线索 */
window.addEventListener('error', (e) => {
  try {
    nativeBridge && nativeBridge.postMessage({
      action: 'jslog',
      msg: (e.message || 'error') + ' @ ' + (e.filename || '').split('/').pop() + ':' + e.lineno,
    });
  } catch (err) { /* 忽略 */ }
});
window.addEventListener('unhandledrejection', (e) => {
  try {
    nativeBridge && nativeBridge.postMessage({
      action: 'jslog',
      msg: 'unhandled rejection: ' + String((e.reason && (e.reason.message || e.reason)) || e.reason),
    });
  } catch (err) { /* 忽略 */ }
});

let recBadgeTimer = null;
let recRuleTimer = null;
let ruleEpgRenderer = null;   // setupRecording 里赋值，openRecDrawer 触发节目预览渲染

function recFormat() {
  return store.str(REC_FORMAT_KEY) === 'ts' ? 'ts' : 'mp4';
}

/* 桥调用统一包装：原生 reply(nil, err) 会让 Promise reject（WKWebView 语义），
 * 这里不吞掉——包成 {__error} 让调用方能拿到错误文案（如「并发已满」「磁盘空间不足」）。
 *
 * 2026-12-12 加超时（timeoutMs，默认 30s）：此前桥**不回包**时 Promise 永不 settle，
 * 症状是 AI 抽屉永远停在「思考中…」，且 aiBusy 一直为 true —— 之后每次发送都在
 * `if (aiBusy) return;` 处静默返回，只能重启 App。这不是 AI 独有：录制列表、更新检查
 * 走的是同一个包装，任何一处卡住都会得到同样的死锁。
 * 超时不取消底层请求（WKWebView 没给取消口），只是让上层能继续走 finally 复位状态。 */
async function recCall(action, extra, timeoutMs) {
  if (!nativeBridge) return null;
  const ms = timeoutMs || 30000;
  let timer = null;
  try {
    return await Promise.race([
      nativeBridge.postMessage(Object.assign({ action }, extra || {})),
      new Promise((resolve) => {
        timer = setTimeout(
          () => resolve({
            __error: '原生桥 ' + (ms >= 1000 ? Math.round(ms / 1000) + ' 秒' : ms + ' 毫秒') +
              '无响应（' + action + '）',
          }),
          ms);
      }),
    ]);
  } catch (e) {
    return { __error: (e && e.message) || String(e) };
  } finally {
    clearTimeout(timer);
  }
}

async function recListTasks() {
  const r = await recCall('rec-list');
  return (r && r.tasks) || [];
}

/* 返回 [id, err]：err 为 null 即成功。startAt/stopAfter 毫秒（stopAfter=录多久）。 */
async function recCreate(url, channel, title, startAt, stopAfter) {
  if (!recSupport()) return [null, '录制仅 App 内可用'];
  if (!url) return [null, '该频道地址不支持录制'];
  const r = await recCall('rec-create', {
    url, channel, title: title || channel,
    format: recFormat(),
    startAt: startAt || Date.now(),
    stopAfter: stopAfter || 0,
    compress: recFormat() === 'mp4' && recCompress(),
  });
  if (!r) return [null, '原生桥无响应'];
  if (r.__error) return [null, r.__error];
  updateRecBadge();
  return [r.id, null];
}

/* ---------- EPG 定时规则 ----------
 * 规则按「频道 + HH:MM + 标题」对齐：到点前先查 EPG 拿到当天的实际起止
 * （节目表每天会漂几分钟），再按 ±2 分钟缓冲派发一次性任务。
 * days: 'once'（仅一次，默认；录完自动清除）/ 'all'（每天）/ 'weekday'（周一~五）/
 * 'weekend'（周六日），规则列表里点击天数徽标循环切换。 */

function loadRecRules() {
  return store.json(REC_RULES_KEY, []);
}
function saveRecRules(rules) {
  store.setJson(REC_RULES_KEY, rules);
}
function recAddRule(rule) {
  const rules = loadRecRules();
  if (!rule.days) rule.days = 'once';   // 默认仅一次：录完自动清除，要重复得手动切「每天」
  const k = rule.channel + '|' + rule.timeHM + '|' + rule.title;
  if (rules.some((r) => r.channel + '|' + r.timeHM + '|' + r.title === k)) return;
  rules.push(Object.assign({ id: 'r' + Date.now() + Math.random().toString(36).slice(2, 6) }, rule));
  saveRecRules(rules);
}
async function recRuleTick() {
  const rules = loadRecRules();
  const tickLog = (m) => { try { recCall('jslog', { msg: '[tick] ' + m }); } catch (e) {} };
  tickLog('rules=' + rules.length);
  if (!rules.length) return;
  let epg;
  try { epg = await loadEpg(); } catch (e) { tickLog('epg_error=' + e.message); return; }
  const now = new Date();
  const nowTs = now.getTime();
  const today = now.toISOString().slice(0, 10);
  let dirty = false;
  for (const rule of rules) {
    // 仅一次：已触发（done）的规则，错过补录窗口（6 小时）过后自动清除——
    // 任务本身已在任务列表里，规则留着只会误导
    if (rule.days === 'once' && rule.done) {
      const stale = !rule.missedStart || (nowTs - rule.missedStart > 6 * 3600 * 1000);
      if (stale) { rules.splice(rules.indexOf(rule), 1); dirty = true; }
      tickLog('skip done ' + (rule.title || '').slice(0, 14));
      continue;
    }
    if (rule.lastDay === today) { tickLog('skip lastDay ' + (rule.title || '').slice(0, 14)); continue; }
    // 天数模式不匹配今天（仅工作日/仅周末）→ 整天跳过
    if (!ruleDayMatch(rule.days, now)) continue;
    // 时间窗：今天该节目开播前后 40 分钟内找匹配（节目表漂移兜底）
    const [h, m] = String(rule.timeHM || '').split(':').map(Number);
    if (!(h >= 0 && m >= 0)) continue;
    const noon = new Date(); noon.setHours(h, m, 0, 0);
    const target = noon.getTime();
    const missed = nowTs - target;   // 正数=已过开播时间
    if (missed > 40 * 60000) {
      // 已过窗：标记 lastDay 防止每天重复提醒；近 6 小时内的错过提供补录
      rule.lastDay = today;
      if (rule.days === 'once') rule.done = true;   // 仅一次：错过也视为已消费，补录窗口过后自动清除
      if (missed < 6 * 3600 * 1000 && !rule.missedNotified) {
        rule.missedNotified = true;
        dirty = true;
        notifyMissedRule(rule, target);
      }
      continue;
    }
    if (Math.abs(target - nowTs) > 40 * 60000) continue;
    const key = epgKey(rule.tvgId, rule.channel);
    const list = epg.map.get(key) || epg.map.get(normName(rule.channel)) || [];
    tickLog('probe ' + rule.channel + ' ' + rule.timeHM + ' key=' + key + ' listLen=' + list.length +
      ' lastDay=' + (rule.lastDay || '-') + ' days=' + (rule.days || '-'));
    // 存量规则自愈：v1.4.4 前手动添加的规则 url 为空（聚合条目无 .url），按频道名补线路地址
    if (!rule.url) {
      const a = state.aggregated.find((x) => normName(x.name) === normName(rule.channel));
      const u = a ? chanPlayUrl(a) : '';
      if (u) { rule.url = u; dirty = true; tickLog('url_heal ' + rule.channel + ' -> ' + u.slice(0, 40)); }
    }
    // 规则里存的若是本机 ysp 中继地址，校正到当前 origin（中继端口万一变化时自动跟随）
    if (rule.url && window.__yspRelay) {
      const m = /^https?:\/\/127\.0\.0\.1:\d+(\/ysp\/[a-z0-9]+\.m3u8(?:\?ts=1)?)$/.exec(rule.url);
      if (m && location.origin + m[1] !== rule.url) {
        rule.url = location.origin + m[1];
        dirty = true;
        tickLog('url_rebind ' + rule.channel + ' -> ' + rule.url);
      }
    }
    // 节目匹配：优先按基础标题（去掉「（22:23 CCTV6电影）」这类后缀，v1.3.3 起规则标题
    // 都带时间频道后缀，拿整段去 includes 必然失败 → 规则永远排不上任务，2026-12-01 实锤）；
    // 标题匹配不到时退回纯时间匹配（±25 分钟窗口本身已收紧）
    const baseTitle = (rule.title || '').split('（')[0].trim();
    const hit = list.find((p) => Math.abs(p.start - target) < 25 * 60000 &&
      baseTitle && (p.title || '').includes(baseTitle)) ||
      list.find((p) => Math.abs(p.start - target) < 25 * 60000) || null;
    tickLog('hit=' + (hit ? (hit.title + ' ' + hm(hit.start) + '-' + hm(hit.stop)) : 'none'));
    if (!hit) continue;
    // 节目已播完：标记今天已处理，不再重试
    if (hit.stop <= nowTs) { rule.lastDay = today; dirty = true; continue; }
    rule.missedNotified = false;
    dirty = true;
    // 已开播且还在播：直接录制剩余部分（与添加时「时间已过直接录」行为一致）
    if (hit.start <= nowTs) {
      const remainSec = (hit.stop - nowTs) / 1000 + 240;
      const [, err] = await recCreate(rule.url || '',
        rule.channel, rule.title, Date.now(), remainSec);
      tickLog('dispatch_imm err=' + (err || 'ok') + ' url=' + (rule.url || '').slice(0, 24) +
        ' remainMin=' + Math.round(remainSec / 60000));
      // lastDay 只在创建成功后记录（旧版先记后创建，失败即当天永久卡死——2026-12-01 实锤修复）
      if (!err) {
        rule.lastDay = today;
        if (rule.days === 'once') rule.done = true;
        toast('节目已开播，直接录制剩余 ' + Math.max(1, Math.round((hit.stop - nowTs) / 60000)) + ' 分钟：' + rule.title);
      }
      continue;
    }
    // 未来节目：正常排队（提前 2 分钟起录 + 结束后 4 分钟缓冲）
    const [, err] = await recCreate(rule.url || '',
      rule.channel, rule.title, hit.start - 120000, (hit.stop - hit.start) / 1000 + 240);
    tickLog('dispatch err=' + (err || 'ok'));
    if (!err) {
      rule.lastDay = today;
      if (rule.days === 'once') rule.done = true;   // 仅一次：成功排队即消费
      toast('定时录制已排队：' + rule.title);
    }
  }
  if (dirty) {
    saveRecRules(rules);
    // 仅一次规则被消费/清除、或任务派发后，抽屉开着就同步刷新列表
    if (!$('notifyScrim').hidden) bus.emit(EV.recTasksChanged);
  }
}

/* 错过的定时录制提示：任务列表的定时条目上会出现「回看补录」按钮（仅源支持回看时） */
function notifyMissedRule(rule, targetTs) {
  // 补录可行性：同名频道支持回看（catchup）才能录过去的时间段
  const ch = state.aggregated.find((a) => normName(a.name) === normName(rule.channel));
  const canCatchup = ch ? channelSupportsCatchup(ch) : false;
  toast('错过的定时录制：' + (rule.title || rule.channel) + ' ' + (rule.timeHM || '') +
    (canCatchup ? '，可到任务列表补录' : '（该源不支持回看，无法补录）'));
  if (canCatchup) {
    rule.canCatchup = true;
    rule.missedStart = targetTs - 120000;
  }
}

/* 补录：用该频道的回看地址录过去的时间段（时长按规则 durMin）；入口在任务列表的定时条目上 */
async function recCatchupMissed(ruleId) {
  const rules = loadRecRules();
  const rule = rules.find((x) => x.id === ruleId);
  if (!rule) return;
  const ch = state.aggregated.find((a) => normName(a.name) === normName(rule.channel));
  if (!ch || !channelSupportsCatchup(ch)) { toast('该源不支持回看，无法补录'); return; }
  const start = rule.missedStart || Date.now() - 30 * 60000;
  const stop = start + (rule.durMin ? rule.durMin * 60000 : 30 * 60000);
  const url = catchupUrl(ch, start, stop);
  const [, err] = await recCreate(url, rule.channel,
    '补录 ' + (rule.title || rule.channel), Date.now(), (stop - Date.now()) / 1000);
  toast(err ? '补录失败：' + errText(err) : '补录已开始：' + (rule.title || rule.channel));
  updateRecBadge();
  bus.emit(EV.recTasksChanged);
}

function recStatusText(t) {
  if (t.status === 'recording') return '<span class="rec-dot"></span>录制中';
  if (t.status === 'scheduled') return '定时待录';
  if (t.status === 'queued') return '等待开始';
  if (t.status === 'remuxing') return '转封装中…';
  if (t.status === 'done') return '已完成';
  if (t.status === 'failed') return '<span class="rec-err">失败</span>';
  return esc(t.status || '—');
}

/* 定时规则 → 任务列表伪条目：下次触发时间（已过或星期模式不符则往后找，最多 7 天） */
function nextRuleFire(r) {
  const [h, m] = String(r.timeHM || '00:00').split(':').map(Number);
  const d = new Date();
  d.setHours(h || 0, m || 0, 0, 0);
  for (let i = 0; i < 8 && (d.getTime() <= Date.now() || !ruleDayMatch(r.days, d)); i++) {
    d.setDate(d.getDate() + 1);
    d.setHours(h || 0, m || 0, 0, 0);
  }
  return d.getTime();
}
function rulePseudoTasks(rules, tasks) {
  // 与已排队任务去重：同频道同标题且开播时间接近（±10 分钟）就不再重复显示；
  // 已消费（done）的规则只在 6 小时补录窗口内保留展示（错过的可回看补录）
  const now = Date.now();
  return (rules || []).filter((r) =>
    (!r.done || (r.canCatchup && r.missedStart && now - r.missedStart < 6 * 3600 * 1000)) &&
    !(tasks || []).some((t) => t.status === 'queued' && t.channel === r.channel && t.title === r.title &&
      Math.abs((t.startAt || 0) - nextRuleFire(r)) < 10 * 60000)
  ).map((r) => ({
    id: 'rule:' + r.id, rid: r.id, status: 'scheduled',
    channel: r.channel, title: r.title, days: r.days, timeHM: r.timeHM,
    durMin: r.durMin, startAt: nextRuleFire(r),
    canCatchup: !!r.canCatchup, missedStart: r.missedStart || 0,
  }));
}

const fmtSize = (n) => !n ? '' : (n >= 1 << 30 ? (n / (1 << 30)).toFixed(2) + ' GB' : (n / (1 << 20)).toFixed(1) + ' MB');

function recItemHtml(t) {
  const live = t.status === 'recording';
  const q = t.status === 'queued';
  const done = t.status === 'done';
  const when = t.startAt ? hm(t.startAt) + ' 起' : '';
  const dur = t.stopAfter ? ' · 录 ' + Math.round(t.stopAfter / 60000) + ' 分钟' : '';
  const size = t.size ? ' · ' + fmtSize(t.size) : '';
  const file = done && t.file
    ? '<div class="rec-file" title="' + esc(t.file) + '">' + esc(t.file.split('/').pop()) + '</div>' : '';
  const err = t.error ? '<div class="rec-file rec-err">' + esc(t.error) + '</div>' : '';
  const acts = live
    ? '<button class="rec-act stop" data-op="stop" data-id="' + esc(t.id) + '">停止</button>'
    : (q ? '<button class="rec-act" data-op="cancel" data-id="' + esc(t.id) + '">取消</button>' : '');
  const acts2 = done || t.status === 'failed'
    ? '<button class="rec-act" data-op="reveal" data-id="' + esc(t.id) + '">Finder</button>' +
      '<button class="rec-act" data-op="remove" data-id="' + esc(t.id) + '">删除</button>'
    : '';
  return '<div class="rec-item' + (live ? ' live' : '') + '">' +
    '<div class="rec-top"><span class="rec-title">' + esc(t.title || t.channel) + '</span>' +
    '<span class="rec-state">' + recStatusText(t) + '</span></div>' +
    '<div class="rec-meta">' + esc(t.channel) + ' · ' + esc(t.format || 'mp4') +
    ' · ' + when + dur + size + '</div>' + file + err +
    ((acts || acts2) ? '<div class="rec-acts">' + acts + acts2 + '</div>' : '') +
    '</div>';
}

let editingRuleId = '';   // 任务列表里正在展开编辑的规则 id（''=无）

function recSchedHtml(t) {
  const days = REC_DAYS_LABEL[t.days] || '定时';
  const today = new Date(t.startAt).toDateString() === new Date().toDateString();
  const editing = editingRuleId === t.rid;
  const editForm = editing ? (
    '<div class="rec-edit">' +
    '<select class="src-input re-days">' +
    ['once', 'all', 'weekday', 'weekend'].map((d) =>
      '<option value="' + d + '"' + (t.days === d ? ' selected' : '') + '>' + REC_DAYS_LABEL[d] + '</option>').join('') +
    '</select>' +
    '<input type="time" class="src-input re-time" value="' + esc(t.timeHM || '') + '">' +
    '<input type="number" class="src-input re-dur" min="5" max="600" value="' + Math.round(t.durMin || 30) + '" title="录制时长（分钟）">' +
    '<span class="rec-rule-unit">分钟</span>' +
    '<button class="rec-act stop" data-op="rsave" data-id="' + esc(t.rid) + '">保存</button>' +
    '<button class="rec-act" data-op="rcancel" data-id="' + esc(t.rid) + '">取消</button>' +
    '</div>'
  ) : '';
  const missed = t.canCatchup && t.missedStart;
  return '<div class="rec-item sched">' +
    '<div class="rec-top"><span class="rec-title">' + esc(t.title || t.channel) + '</span>' +
    '<span class="rec-state">' + days + ' ' + esc(t.timeHM || '') + '</span></div>' +
    '<div class="rec-meta">' + esc(t.channel) + ' · 下次 ' + (today ? '今天 ' : '明天 ') +
    hm(t.startAt) + ' 起录 · 录 ' + Math.round(t.durMin || 30) + ' 分钟</div>' +
    (missed ? '<div class="rec-meta rec-err">错过 ' + hm(t.missedStart + 120000) + ' 的录制</div>' : '') +
    '<div class="rec-acts">' +
    '<button class="rec-act" data-op="redit" data-id="' + esc(t.rid) + '">编辑</button>' +
    '<button class="rec-act stop" data-op="rdel" data-id="' + esc(t.rid) + '">删除规则</button>' +
    (missed ? '<button class="rec-act stop" data-op="rcatchup" data-id="' + esc(t.rid) + '">回看补录</button>' : '') +
    '</div>' + editForm + '</div>';
}

async function saveRuleEdit(id, itemEl) {
  const rules = loadRecRules();
  const r = rules.find((x) => x.id === id);
  if (!r || !itemEl) return;
  const days = itemEl.querySelector('.re-days').value;
  const timeHM = itemEl.querySelector('.re-time').value;
  const durMin = Math.max(5, +itemEl.querySelector('.re-dur').value || 30);
  if (!timeHM) { toast('开播时间不能为空'); return; }
  // 标题里的旧时间同步替换（标题格式「节目名（HH:MM 频道）」）
  if (r.title && r.timeHM && r.title.indexOf('（' + r.timeHM) !== -1) {
    r.title = r.title.replace('（' + r.timeHM, '（' + timeHM);
  }
  r.days = days; r.timeHM = timeHM; r.durMin = durMin;
  r.lastDay = ''; r.missedNotified = false;   // 重置防重标记，改完时间当天即可生效
  saveRecRules(rules);
  editingRuleId = '';
  toast('规则已更新：' + (r.title || r.channel) + ' · ' + REC_DAYS_LABEL[days] + ' ' + timeHM);
  bus.emit(EV.recTasksChanged);
}

function deleteRuleById(id) {
  const rules = loadRecRules();
  const i = rules.findIndex((x) => x.id === id);
  if (i < 0) return;
  const gone = rules.splice(i, 1)[0];
  saveRecRules(rules);
  toast('已删除定时规则：' + ((gone && (gone.title || gone.channel)) || ''));
  bus.emit(EV.recTasksChanged);
}

function renderRecList(taskList) {
  const box = $('recList'), empty = $('recEmpty');
  if (!box) return;
  // 定时规则并入任务列表顶部展示（与已排队任务去重，到点由 60s tick 派发真实任务）
  let tasks = rulePseudoTasks(loadRecRules(), taskList).concat(taskList || []);
  const q = (($('recSearch') && $('recSearch').value) || '').trim().toLowerCase();
  if (q) {
    tasks = tasks.filter((t) =>
      (t.title || '').toLowerCase().includes(q) || (t.channel || '').toLowerCase().includes(q));
  }
  empty.hidden = tasks.length > 0;
  box.hidden = !tasks.length;
  if (!tasks.length) {
    if (q) empty.textContent = '没有匹配「' + q + '」的录制记录';
    else empty.innerHTML = '还没有录制任务。<br>点上方「＋ 新建录制」立即录，或在节目指南里点「录」。';
    return;
  }
  const order = { recording: 0, remuxing: 1, scheduled: 2, queued: 3, done: 4, failed: 5 };
  tasks.sort((a, b) => (order[a.status] ?? 9) - (order[b.status] ?? 9) ||
    (a.status === 'scheduled' ? (a.startAt || 0) - (b.startAt || 0) : (b.startAt || 0) - (a.startAt || 0)));
  box.innerHTML = tasks.map((t) => t.status === 'scheduled' ? recSchedHtml(t) : recItemHtml(t)).join('');
  box.querySelectorAll('.rec-act').forEach((el) => {
    el.addEventListener('click', async () => {
      const op = el.dataset.op, id = el.dataset.id;
      // 定时规则的操作（编辑/删除/补录）：走 localStorage 规则，不走原生任务桥
      if (op === 'rdel') { deleteRuleById(id); return; }
      if (op === 'rcatchup') { el.disabled = true; await recCatchupMissed(id); return; }
      if (op === 'redit') { editingRuleId = id; bus.emit(EV.recTasksChanged); return; }
      if (op === 'rcancel') { editingRuleId = ''; bus.emit(EV.recTasksChanged); return; }
      if (op === 'rsave') { el.disabled = true; await saveRuleEdit(id, el.closest('.rec-item')); return; }
      el.disabled = true;
      // 显式列出四个 action（原先写 'rec-' + op）：动态拼接静态扫描看不见，
      // 取消排队任务那条 `rec-cancel` 因此长期没人接也没被测出来
      // （2026-12-16 补 Rust 分支，见 tools/test/bridge-contract.test.js）。
      const r = op === 'stop' ? await recCall('rec-stop', { id })
        : op === 'cancel' ? await recCall('rec-cancel', { id })
        : op === 'reveal' ? await recCall('rec-reveal', { id })
        : op === 'remove' ? await recCall('rec-remove', { id, deleteFile: true })
        : null;
      if (r && r.__error) toast('操作失败：' + errText(r.__error));
      updateRecBadge();
      bus.emit(EV.recTasksChanged);
    });
  });
}

async function refreshRecDrawer() {
  if ($('notifyScrim').hidden) return;
  renderRecList(await recListTasks());
  refreshRecDirLabel();
  refreshNotifBanner();
}

/* ---------- 录制完成提醒自检（2026-12-02） ----------
 * 通知权限被拒时系统静默丢弃横幅，用户只会觉得「录完是哑的」。
 * 抽屉顶部展示授权状态，未授权给出一键测试 + 系统设置指引。 */
async function refreshNotifBanner() {
  const box = $('notifBanner');
  if (!box || !nativeBridge) return;
  const r = await recCall('rec-notif-status');
  const st = r && r.status;
  if (st === 'granted') { box.hidden = true; box.innerHTML = ''; return; }
  const denied = st === 'denied';
  box.hidden = false;
  box.innerHTML = denied
    ? '<span class="notif-ico bad">' + icon('warn', 15) + '</span>系统通知已被关闭——录制完成不会有任何提醒。请到 <b>系统设置 → 通知 → 小丑鱼</b> 打开「允许通知」。<button class="btn" id="notifTest" style="margin-left:8px">发测试通知验证</button>'
    : '<span class="notif-ico">' + icon('info', 15) + '</span>通知权限还没确认。录制完成想收到提醒的话，点这里验证：<button class="btn" id="notifTest" style="margin-left:8px">发测试通知</button>';
  const btn = $('notifTest');
  if (btn) btn.addEventListener('click', () => recCall('rec-notif-test'));
}
function refreshRecDirLabel() {
  recCall('rec-dir').then((r) => {
    if (!r || !r.dir) return;
    const em = $('recDirLabel');
    const home = r.dir.startsWith('/Users/') ? r.dir.replace(/^\/Users\/[^/]+/, '~') : r.dir;
    if (em) em.textContent = home + '/按频道分目录';
    $('recDirResetBtn').hidden = !!r.default;
  });
}

async function updateRecBadge() {
  const tasks = await recListTasks();
  const n = tasks.filter((t) => t.status === 'recording' || t.status === 'remuxing').length;
  /* 本域只报**自己这一格**，怎么变成红标由 00-core 的 refreshNotifyBadge() 决定。
     原先这里直接写 #recBadge，与预约那边的 #bookBadge 各画各的 —— 两颗红点谁也说不清
     总数，合并成一颗铃铛以后必须先汇总再画，所以分工改成「各报一格 + 统一重画」。 */
  notifyCount.rec = n;
  refreshNotifyBadge();
  // 抽屉开着时顺带刷新任务列表：确保「开始录制/定时到点」20 秒内必然出现在列表里
  if (!$('notifyScrim').hidden) bus.emit(EV.recTasksChanged);
}

/* 「录当前台」：立即开录 N 分钟，地址用当前播放链路（含中继解析） */
async function recCurrentChannel(min) {
  const cur = state.current;
  if (!cur) { toast('先选一个频道再录'); return; }
  const url = resolvePlayUrl(cur.url);
  const [, err] = await recCreate(url, cur.name, cur.name + ' ' + hm(Date.now()), Date.now(), min * 60000);
  const durTxt = min === 0 ? '（不限时长）'
    : min >= 60 ? '（' + (min % 60 === 0 ? (min / 60) + ' 小时' : Math.floor(min / 60) + ' 小时 ' + (min % 60) + ' 分') + '）'
    : '（' + min + ' 分钟）';
  toast(err ? '创建失败：' + errText(err) : '开始录制 ' + cur.name + durTxt);
  if (!err) { updateRecBadge(); bus.emit(EV.recTasksChanged); }
}

/* 抽屉开/关独立成函数：按钮点击与菜单（__nemoMenu 'rec'/'ai'）共用同一路径。
 * 2026-12-12 十改：录制与预约合成一个「提醒」面板，这里不再自己翻 hidden，
 * 统一走 00-core 的 openNotifyDrawer('rec') —— 分段切换、徽标重画、emit 都在那里。
 * 层级翻转后网页盖在 mpv 之上，抽屉天然压住画面，不需要「收画面层」的 overlay 指令。 */
function openRecDrawer() {
  try {
    openNotifyDrawer('rec');
    fillChannelSelect('ruleChannel');   // 定时规则下拉（当前台/收藏/最近/央视，幂等）
    if (ruleEpgRenderer) ruleEpgRenderer();   // 节目预览
    bus.emit(EV.recTasksChanged);
  } catch (e) { toast('录制面板打开失败：' + errText(e)); }
}
function closeRecDrawer() {
  closeNotifyDrawer();
}
/* SET-VIEW（2026-12-16）：默认录制时长（settings.recDur，0/30/60/120 分钟）。
   「立即录制」滑杆初值与定时录制时长默认值都读它；非法值落回 0（不限）。 */
function recDurDefault() {
  const v = Number(settings.recDur);
  return [0, 30, 60, 120].indexOf(v) >= 0 ? v : 0;
}
function setupRecording() {
  if (!recSupport()) return;
  try {
    // 2026-12-12 十三改：`$('stageTop').hidden = false` 这行删了 —— 那个「画面上方工具条」
    // 里只有一颗节目指南键，容器随顶栏一起删掉。这行原本又是 try 块第一行，
    // 留着它就是 null.hidden 抛错 → 下面所有录制绑定的静默失效。
    // 录制任务的入口现在是侧栏头顶那颗铃铛（notifyScrim 的 rec 分段）。

  // 保存格式 seg：录制抽屉内（设置面板里的重复入口已随死 section 移除）
  const bindSeg = (id) => {
    const seg = $(id);
    if (!seg) return;
    const syncOther = (x) => { const el = $(x); if (el) el.querySelectorAll('button').forEach((n) =>
      n.classList.toggle('on', n.dataset.v === recFormat())); };
    const sync = () => syncOther(id);
    seg.addEventListener('click', (e) => {
      const b = e.target.closest('button');
      if (!b) return;
      store.set(REC_FORMAT_KEY, b.dataset.v);
      sync();
    });
    sync();
  };
  bindSeg('recFormat');

  // 保存位置：自定义目录（系统选择面板）+ 恢复默认
  $('recPickDirBtn').addEventListener('click', async () => {
    const r = await recCall('rec-pickdir');
    if (r && r.__error) { toast('选择失败：' + errText(r.__error)); return; }
    if (r && r.dir) { toast('保存位置已更改'); refreshRecDirLabel(); }
  });
  $('recDirResetBtn').addEventListener('click', async () => {
    await recCall('rec-dir', { path: '' });
    toast('已恢复默认保存位置');
    refreshRecDirLabel();
  });

  const ruleSel = $('ruleChannel');   // v1.2.9 重写时漏了定义导致 sel 未定义崩溃（自检抓出）
  ruleSel._epgTitle = '';
  ruleSel.addEventListener('change', () => { ruleSel._epgTitle = ''; renderRuleEpg(); });
  /* 定时配置的节目预览：选频道后列出今日节目，点节目行填时间（模块级，openRecDrawer 也调用） */
  $('ruleAddBtn').addEventListener('click', async () => {
    const sel2 = $('ruleChannel');
    const chans = sel2._chans || [];
    const ch = chans.find((c) => normName(c.name) === sel2.value);
    const t = $('ruleTime').value;
    const dur = Math.max(5, +$('ruleDur').value || 30);
    const days = $('ruleDays') ? $('ruleDays').value : 'once';
    if (!ch) { toast('请先选一个频道'); return; }
    if (!t) { toast('请设置开播时间'); return; }
    // 按时间查节目表：拿节目名 + 实际起止（判断「已开播且未播完」要用 stop）
    const [hh, mm] = t.split(':').map(Number);
    const target = (() => { const d = new Date(); d.setHours(hh || 0, mm || 0, 0, 0); return d.getTime(); })();
    let epgHit = null;
    try {
      const epg = await loadEpg();
      const key = epgKey(ch.tvgId, ch.name);
      const list = epg.map.get(key) || epg.map.get(normName(ch.name)) || [];
      epgHit = list.find((p) => Math.abs(p.start - target) < 25 * 60000) || null;
    } catch (e) { /* 无节目表照常建规则 */ }
    // 标题：优先点选的节目行，其次节目表命中，最后回退频道名
    const title = sel2._epgTitle
      ? sel2._epgTitle + '（' + t + ' ' + ch.name + '）'
      : (epgHit && epgHit.title ? epgHit.title + '（' + t + ' ' + ch.name + '）' : ch.name + ' 定时录制');
    const url = chanPlayUrl(ch);   // 聚合条目没有 .url，必须从 items[].ch 取（曾因此规则 url 为空）

    // 开始时间已过：若节目大概率还在播（EPG stop 未到；无节目表时按「目标时间+录制时长」兜底），
    // 直接立即录制剩余部分到结束（用户 2026-12-01 指定）。
    // 仅一次不落规则（任务已在列表里）；每天/工作日/周末仍建规则供后续日期使用
    const passed = target <= Date.now();
    let immStop = 0;   // 立即录制的预计结束时间（epoch ms）
    if (passed) {
      if (epgHit && epgHit.stop > Date.now()) immStop = epgHit.stop;
      else if (!epgHit && target + dur * 60000 > Date.now()) immStop = target + dur * 60000;
    }
    if (immStop) {
      const remainSec = Math.round((immStop - Date.now()) / 1000) + 240;
      const [, err] = await recCreate(url, ch.name, title, Date.now(), remainSec);
      if (days !== 'once') {
        recAddRule({ channel: ch.name, url, tvgId: ch.tvgId || '', title, timeHM: t, durMin: dur, days });
      }
      toast(err ? '创建失败：' + errText(err)
        : '节目已开播，直接开始录制剩余 ' + Math.max(1, Math.round((immStop - Date.now()) / 60000)) + ' 分钟：' + title);
      bus.emit(EV.recTasksChanged);
      if (!err) updateRecBadge();
      return;
    }

    recAddRule({ channel: ch.name, url, tvgId: ch.tvgId || '', title, timeHM: t, durMin: dur, days });
    const daysTxt = REC_DAYS_LABEL[days] || '仅一次';
    toast('已添加定时规则：' + title + '（' + daysTxt + '，到点自动录）');
    bus.emit(EV.recTasksChanged);   // 任务列表 + 规则区一起刷新（v1.3.2 只刷规则区，列表停留旧状态）
  });

  /* 定时配置的节目预览：选频道后列出今日节目，点节目行填时间（公共渲染，openRecDrawer 也调用） */
  const renderRuleEpg = () => renderChannelEpgPreview('ruleEpg', ruleSel, (p) => {
    $('ruleTime').value = p.hm;
    ruleSel._epgTitle = p.title;
  });
  ruleEpgRenderer = renderRuleEpg;

  // 压缩开关
  const cmp = $('recCompress');
  const syncCmp = () => cmp.setAttribute('aria-checked', String(recCompress()));
  cmp.addEventListener('click', () => {
    const next = !recCompress();
    store.setBool(REC_COMPRESS_KEY, next);
    syncCmp();
    toast(next ? '录制后将自动压缩为 HEVC 1080p（体积约减半，转码需等一会）'
               : '已关闭录制后压缩，保持无损原样');
  });
  syncCmp();

  // 历史搜索
  $('recSearch').addEventListener('input', () => { bus.emit(EV.recTasksChanged); });

  /* 面板的三个入口/出口都不在这里（2026-12-12 十改）：铃铛、X、点遮罩、分段切换
     统一挂在 14-shell-mobile.js 的 setupRailManage()。「提醒」面板同时装着预约与录制，
     谁挂谁都得反向依赖另一侧，所以这些动作归外壳，不归任何一个功能域。
     本文件只负责**填内容**：列表、立即录制、定时规则。 */

  // 「立即录制当前台」：滑杆选时长（0=不限时长，手动点停止；30分钟~12小时离散档位）
  const REC_DUR_STEPS = [0, 30, 60, 90, 120, 180, 240, 300, 360, 480, 600, 720];
  const durLabel = (min) => min === 0
    ? '当前台 · 不限时长（点「停止」结束）'
    : min >= 60
      ? '当前台 · ' + (min % 60 === 0 ? (min / 60) + ' 小时' : Math.floor(min / 60) + ' 小时 ' + (min % 60) + ' 分')
      : '当前台 · ' + min + ' 分钟';
  const range = $('recDurRange'), durL = $('recDurLabel');
  const stepMin = () => { const v = REC_DUR_STEPS[+range.value]; return v === undefined ? 60 : v; };
  const syncDur = () => { durL.textContent = durLabel(stepMin()); };
  // 滑杆初值取「设置 → 录制 → 默认录制时长」（settings.recDur，SET-VIEW）；无该键时 0 = 不限
  range.value = String(Math.max(0, REC_DUR_STEPS.indexOf(recDurDefault())));
  range.addEventListener('input', syncDur);
  syncDur();
  if ($('ruleDur')) $('ruleDur').value = String(recDurDefault() || 30);
  /* 设置页改了「默认录制时长」→ 这里的滑杆 / 文案 / 定时录制默认时长跟着走（只绑一次） */
  if (!window.__recDurSync) {
    window.__recDurSync = true;
    bus.on(EV.settingsChanged, (patch) => {
      if (!patch || patch.recDur == null) return;
      const r = $('recDurRange'), l = $('recDurLabel'), rd = $('ruleDur');
      if (r) {
        r.value = String(Math.max(0, REC_DUR_STEPS.indexOf(recDurDefault())));
        if (l) l.textContent = durLabel(REC_DUR_STEPS[+r.value] === undefined ? 60 : REC_DUR_STEPS[+r.value]);
      }
      if (rd) rd.value = String(recDurDefault() || 30);
    });
  }
  $('recDurGo').addEventListener('click', () => recCurrentChannel(stepMin()));

  // 徽标 20s 轮询 + 「每天」规则 60s tick（录制是原生侧的事，网页只管派发和展示）
  updateRecBadge();
  recBadgeTimer = setInterval(updateRecBadge, 20000);
  recRuleTimer = setInterval(recRuleTick, 60000);
  setTimeout(recRuleTick, 3000);
  window.__recBound = true;   // 原生启动自检读这个标记
  } catch (e) {
    toast('录制功能初始化失败：' + errText(e));
    store.set(STORE_KEYS.recErr, String(e.stack || e.message));
    webLog('setupRecording: ' + e.message, WEB_SETUP_FAIL);
  }
}

/* 任务 / 定时规则有变 → 重画录制抽屉。
 * 原先 13 处直接调 refreshRecDrawer()，而它又要调 renderRecList()，
 * 后者的按钮回调链又绕回 refreshRecDrawer()（renderRecList → deleteRuleById →
 * refreshRecDrawer → renderRecList），函数级成了环。
 * 改成「谁变了谁发事实」，重画这件事只有订阅者知道，方向单向。 */
bus.on(EV.recTasksChanged, () => { refreshRecDrawer(); });

/* 面板被打开（铃铛 / ⇧⌘T / 菜单）→ 顺带刷一次列表。
 * 为什么还要这一条：recTasksChanged 是「数据变了」；打开面板是「我要看」——
 * 不看的时候重画是白干，看的时候不重画就是拿 20 秒前的旧数据糊弄人。
 * ⚠️ 2026-12-13 十五改去掉了 `pane === 'rec'` 这层过滤：浮层里两段清单一屏内同时可见，
 * 只要面板开来，录制清单就在屏幕上，「不是当前分段」这个条件已经不存在了。
 * 两个域各订阅一次 notifyOpened 不算违反「一个事实事件一个订阅者」：
 * 那是**事实**事件（数据变了一次只该有一个重画入口），这里两条订阅画的是各自的清单。 */
bus.on(EV.notifyOpened, () => { refreshRecDrawer(); });

/* ---------- 本模块对外暴露的菜单命令（录制） ---------- */
cmds.on('rec', openRecDrawer);


