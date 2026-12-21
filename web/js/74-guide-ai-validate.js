'use strict';
/* GUIDE-AI S3 产出校验器（纯函数）：把模型吐的一条指令与真实频道 / EPG / 已有预约对一遍。
 *
 * gaiValidateCmd(raw, kind, ctx) → { ok: true, cmd } | { ok: false, code, reason }
 *   kind: 'book' | 'rec' | 'play'
 *   ctx : { rows, channels, now, existing }
 *     rows     RecallRow[]（73 的 epgRows 同构，含 list）
 *     channels [{name, cat, url}]（聚合频道清单；url = 该频道当前线路录制地址，rec 以此为准；
 *              缺省时由 rows 推导，但推导出的条目没有 url → rec 会判 NO_URL）
 *     existing 当前预约清单（loadBook()）
 * 校验 6 条（04 契约）：
 *   1 频道存在（normName 命中）        否则 NO_CHANNEL
 *   2 时间与 EPG 开播差 ≤ 2 分钟并对齐  否则 TIME_MISMATCH
 *   3 已开播拒绝（once 预约）           否则 PAST
 *   4 durMin 取 EPG 真实时长（缺失取模型值夹 [5,360]）—— 静默归一
 *   5 days 白名单归一（非法 → once）    —— 静默归一
 *   6 去重（同频道 + 开播毫秒 + 动作）  否则 DUPLICATE
 * 录制另加一条：录制地址只取频道当前线路（ctx.channels[].url），不采信模型回传的 url；
 * 频道没有可用地址 → NO_URL（提示改预约，不写库）。
 * 错误码与文案表见 04 契约 §错误码文案表。只有「时长」与「days」静默归一；
 * 频道 / 时间 / 已开播 / 重复一律丢弃并说明原因（不写库）。 */

const GAI_DUP_WINDOW_MS = 60000;
const GAI_TIME_TOLERANCE_MS = 2 * 60000;

function gaiNormDays(v) {
  if (v == null) return 'once';
  const s = String(v).trim().toLowerCase();
  if (s === 'all' || s === 'daily' || s === 'everyday' || s === '每天') return 'all';
  if (s === 'weekday' || s === 'workday' || s === '工作日') return 'weekday';
  if (s === 'weekend' || s === '周末') return 'weekend';
  return 'once';
}

function gaiDateAt(dateStr, minOfDay, now) {
  if (typeof dateStr === 'string' && /^\d{4}-\d{2}-\d{2}$/.test(dateStr)) {
    const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(dateStr);
    const t = new Date(+m[1], +m[2] - 1, +m[3]).getTime();
    if (!isNaN(t)) return t + minOfDay * 60000;
  }
  const d = new Date(now);
  return new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime() + minOfDay * 60000;
}

/* ctx 的频道清单：优先 ctx.channels，否则由 ctx.rows 的 chName 推导 */
function gaiCtxChannels(ctx) {
  if (Array.isArray(ctx.channels) && ctx.channels.length) return ctx.channels;
  return (ctx.rows || []).map((r) => ({ name: r.chName, cat: r.cat }));
}
function gaiFindChannel(name, ctx) {
  const key = normName(name);
  if (!key) return null;
  return gaiCtxChannels(ctx).find((c) => normName(c.name) === key) || null;
}
function gaiRowFor(chName, ctx) {
  const key = normName(chName);
  return (ctx.rows || []).find((r) => normName(r.chName) === key) || null;
}
function gaiIsDup(channel, start, existing) {
  return (existing || []).some((b) => b && normName(b.channel) === normName(channel) &&
    Math.abs((b.startTs || 0) - start) < GAI_DUP_WINDOW_MS);
}
function gaiFail(code, reason) { return { ok: false, code, reason }; }

/* 在频道节目表里找与目标时刻对应的那一档：先同日 ±2 分钟；找不到再按时钟分钟在近 6 天内对齐
   （模型常把 date 算错一天，但 HH:MM 是对的 —— C-09 的容差逻辑对日期同样放宽）。 */
function gaiMatchProgram(list, targetTs, now) {
  const exact = list.filter((p) => Math.abs(p.start - targetTs) <= GAI_TIME_TOLERANCE_MS);
  if (exact.length) {
    exact.sort((a, b) => Math.abs(a.start - targetTs) - Math.abs(b.start - targetTs));
    return exact[0];
  }
  const tMin = gaiMinsOfDayLocal(targetTs);
  const near = list.filter((p) => p.start > now - GAI_TIME_TOLERANCE_MS && p.stop > now &&
    gaiMinsOfDayLocal(p.start) === tMin);
  if (near.length) {
    near.sort((a, b) => a.start - b.start);
    return near[0];
  }
  return null;
}
function gaiMinsOfDayLocal(ts) { const d = new Date(ts); return d.getHours() * 60 + d.getMinutes(); }

function gaiValidateCmd(raw, kind, ctx) {
  ctx = ctx || {};
  const now = ctx.now || Date.now();
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) {
    return gaiFail('BAD_FIELD', '这条指令格式不完整，没有创建');
  }
  const rawCh = typeof raw.channel === 'string' ? raw.channel.trim() : '';
  if (!rawCh) return gaiFail('BAD_FIELD', '这条指令格式不完整，没有创建');
  const real = gaiFindChannel(rawCh, ctx);
  if (!real) return gaiFail('NO_CHANNEL', '节目单里找不到频道「' + rawCh + '」，这条没有创建');

  if (kind === 'play') {
    return { ok: true, cmd: { channel: real.name } };
  }

  if (kind === 'rec') {
    // 录制地址只认频道当前线路（ctx.channels[].url），不采信模型回传的 url：
    // 候选行的 url 只是给模型看「能不能录」，地址本身由程序按频道取，模型编的地址进不了任务。
    const url = typeof real.url === 'string' ? real.url.trim() : '';
    if (!url) return gaiFail('NO_URL', '「' + real.name + '」当前线路不支持录制，没有创建；可以改成预约到点切台');
    const startAt = Number(raw.startAt);
    if (!Number.isFinite(startAt) || startAt <= 0) return gaiFail('BAD_FIELD', '这条指令格式不完整，没有创建');
    let durMin = Number(raw.durMin);
    durMin = Number.isFinite(durMin) && durMin > 0 ? Math.min(360, Math.max(5, Math.round(durMin))) : 30;
    if (startAt < now - 3600000) return gaiFail('PAST', '《' + (raw.title || real.name) + '》的录制时间已经过了，没有创建');
    return {
      ok: true,
      cmd: {
        channel: real.name, title: typeof raw.title === 'string' ? raw.title : '',
        url, startAt, durMin, time: raw.time || '',
      },
    };
  }

  // ---- book ----
  const timeMin = gaiParseHMToMin(typeof raw.time === 'string' ? raw.time.trim() : '');
  if (timeMin == null) return gaiFail('BAD_FIELD', '这条指令格式不完整，没有创建');
  const targetTs = gaiDateAt(typeof raw.date === 'string' ? raw.date.trim() : '', timeMin, now);
  const row = gaiRowFor(real.name, ctx);
  const list = row && Array.isArray(row.list) ? row.list : [];
  let prog = gaiMatchProgram(list, targetTs, now);
  if (!prog) {
    // 给最近的一档当提示（±6 小时内），没有就不带 Y
    let nearest = null;
    for (const p of list) {
      const diff = Math.abs(p.start - targetTs);
      if (diff > 6 * 3600000) continue;
      if (!nearest || diff < Math.abs(nearest.start - targetTs)) nearest = p;
    }
    const hint = nearest ? '（候选开播 ' + hmLocal(nearest.start) + '）' : '';
    return gaiFail('TIME_MISMATCH', '时间对不上节目表' + hint + '，这条没有创建');
  }
  const days = gaiNormDays(raw.days);
  if (days === 'once' && prog.start <= now) {
    return gaiFail('PAST', '《' + (prog.title || raw.title || '') + '》已经开播，无法预约');
  }
  if (gaiIsDup(real.name, prog.start, ctx.existing)) {
    return gaiFail('DUPLICATE', '已经预约过这个节目');
  }
  let durMin = Math.round((prog.stop - prog.start) / 60000);
  if (!(durMin >= 5)) {
    const m = Number(raw.durMin);
    durMin = Number.isFinite(m) ? Math.min(360, Math.max(5, Math.round(m))) : 30;
  }
  return {
    ok: true,
    cmd: {
      channel: real.name,
      title: prog.title || (typeof raw.title === 'string' ? raw.title : '') || (real.name + ' ' + hmLocal(prog.start)),
      date: gaiYmdLocal(prog.start),
      time: hmLocal(prog.start),
      durMin,
      days,
      startTs: prog.start,
      stopTs: prog.stop,
      via: 'ai',
    },
  };
}

function hmLocal(ts) {
  const d = new Date(ts);
  const p = (n) => (n < 10 ? '0' + n : '' + n);
  return p(d.getHours()) + ':' + p(d.getMinutes());
}
function gaiYmdLocal(ts) {
  const d = new Date(ts);
  const p = (n) => (n < 10 ? '0' + n : '' + n);
  return d.getFullYear() + '-' + p(d.getMonth() + 1) + '-' + p(d.getDate());
}
