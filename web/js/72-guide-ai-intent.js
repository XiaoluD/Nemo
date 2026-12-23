'use strict';
/* GUIDE-AI S1：把用户一句话交给模型解析成结构化 Intent，并做白名单裁剪（纯函数）。
 * - gaiIntentPrompt(channelsMeta, text, now) → S1 系统提示词骨架（含频道清单与用户的话）
 * - gaiParseIntent(text, channelsMeta) → Intent | null（null = 解析失败，调用方回落方案 A）
 * - gaiS3Prompt(intent, candLines, now) → S3 精排阶段的追加提示
 * 不碰 DOM、不发请求；数据契约见 04-数据契约与接口.md。 */

const GAI_TIME_RE = /^([01]\d|2[0-3]):[0-5]\d$/;
const GAI_ACTIONS = ['book', 'rec', 'play', 'query', 'list'];
const GAI_SORTS = ['start', 'earliest', 'longest'];

function gaiPad2(n) { return n < 10 ? '0' + n : '' + n; }

function gaiNowText(now) {
  const d = new Date(now || Date.now());
  return d.getFullYear() + '-' + gaiPad2(d.getMonth() + 1) + '-' + gaiPad2(d.getDate()) +
    ' ' + gaiPad2(d.getHours()) + ':' + gaiPad2(d.getMinutes());
}

function gaiYmd(ts) {
  const d = new Date(ts);
  return d.getFullYear() + '-' + gaiPad2(d.getMonth() + 1) + '-' + gaiPad2(d.getDate());
}

function gaiIntentPrompt(channelsMeta, text, now) {
  const list = (channelsMeta || []).map((c) => c.name + ' | ' + (c.cat || '其他')).join('\n');
  return '你是 IPTV 的节目编排解析器。当前时间 ' + gaiNowText(now) + '。可用频道（名称 | 分类）：\n' + list +
    '\n\n用户的话：「' + String(text == null ? '' : text) + '」\n' +
    '只输出一个 JSON 对象，不要解释、不要用 markdown 代码围栏。字段：\n' +
    'action 取值："book"（预约播放）|"rec"（录制）|"play"（马上切台）|"query"（问有什么好看）|"list"（列清单）；拿不准填 book\n' +
    'channels: 字符串数组，只能从上面的频道名里原样选，最多 8 个\n' +
    'channelKeywords: 字符串数组，频道名或分类关键词（如 "电影"、"音乐"、"体育"、"少儿"），最多 6 个\n' +
    'titleAny: 字符串数组，片名里必须出现的关键词，最多 8 个\n' +
    'titleExclude: 字符串数组，片名里不该出现的关键词（导视、预告、广告等），最多 8 个\n' +
    'date: "today" | "tomorrow" | "YYYY-MM-DD"\n' +
    'timeStart / timeEnd: "HH:MM"，用户提到时段时填写（跨零点也照写，如 20:00 到 02:00）\n' +
    'durationMin: {"min": 数字, "max": 数字}（可选，单位分钟）\n' +
    'count: 1 到 5 的整数，想要几个节目，默认 1\n' +
    'days: "once" | "all" | "weekday" | "weekend"\n' +
    'sort: "start" | "earliest" | "longest"\n' +
    '约束：channels 只能从上面的频道名里选；「电影」「音乐」这类请写进 channelKeywords（可同时选对应频道）；' +
    '排除导视/预告/广告请写进 titleExclude；没有把握的字段直接省略。';
}

/* 模型输出 → JSON 对象：去 ```json 围栏 → 取首个 { 到末个 } → JSON.parse */
function gaiExtractJson(text) {
  let s = String(text == null ? '' : text).trim();
  s = s.replace(/^```(?:json)?\s*/i, '').replace(/```\s*$/i, '').trim();
  const a = s.indexOf('{');
  const b = s.lastIndexOf('}');
  if (a < 0 || b <= a) return null;
  try {
    const j = JSON.parse(s.slice(a, b + 1));
    return (j && typeof j === 'object' && !Array.isArray(j)) ? j : null;
  } catch (e) { return null; }
}

/* Intent 白名单裁剪（04 契约 §Intent 校验规则）：
   仅对象；action 非法 → null；count 夹 1..5；time* 必须 HH:MM；channels 用 normName 比对
   聚合频道、不存在的移除、移除后为空视为无频道约束；多余字段全部丢弃。 */
function gaiParseIntent(text, channelsMeta) {
  const j = gaiExtractJson(text);
  if (!j) return null;
  if (GAI_ACTIONS.indexOf(j.action) < 0) return null;
  const strArr = (v, max) => (Array.isArray(v)
    ? v.filter((x) => typeof x === 'string' && x.trim()).map((x) => x.trim()).slice(0, max)
    : []);
  const byKey = new Map();
  for (const c of (channelsMeta || [])) {
    if (!c || !c.name) continue;
    const k = normName(c.name);
    if (k && !byKey.has(k)) byKey.set(k, c.name);
  }
  const channels = [];
  for (const name of strArr(j.channels, 8)) {
    const real = byKey.get(normName(name));
    if (real && channels.indexOf(real) < 0) channels.push(real);
  }
  const timeOk = (v) => (typeof v === 'string' && GAI_TIME_RE.test(v) ? v : '');
  let date = '';
  if (typeof j.date === 'string' && (j.date === 'today' || j.date === 'tomorrow' || /^\d{4}-\d{2}-\d{2}$/.test(j.date))) {
    date = j.date;
  }
  const dur = {};
  if (j.durationMin && typeof j.durationMin === 'object' && !Array.isArray(j.durationMin)) {
    for (const k of ['min', 'max']) {
      const n = Number(j.durationMin[k]);
      if (Number.isFinite(n) && n > 0) dur[k] = Math.min(600, Math.max(5, Math.round(n)));
    }
  }
  let count = Math.round(Number(j.count));
  count = Number.isFinite(count) ? Math.min(5, Math.max(1, count)) : 1;
  const days = ['once', 'all', 'weekday', 'weekend'].indexOf(j.days) >= 0 ? j.days : 'once';
  const sort = GAI_SORTS.indexOf(j.sort) >= 0 ? j.sort : 'start';
  return {
    action: j.action,
    channels,
    channelKeywords: strArr(j.channelKeywords, 6),
    titleAny: strArr(j.titleAny, 8),
    titleExclude: strArr(j.titleExclude, 8),
    date,
    timeStart: timeOk(j.timeStart),
    timeEnd: timeOk(j.timeEnd),
    durationMin: dur,
    count,
    days,
    sort,
  };
}

/* S3 精排追加提示：候选用固定行格式（序号|频道|起止|片名|url），只能从候选里选 */
function gaiS3Prompt(intent, candLines, now) {
  const max = (intent && intent.count) || 1;
  return '当前时间 ' + gaiNowText(now) + '。下面是本机节目单按用户意图筛出的候选（每行格式：序号|频道|起止|片名|url，最后一列 url 为空表示该频道当前线路不支持录制）：\n' +
    candLines +
    '\n\n硬约束：\n' +
    '1) 只能从上面候选中选，不得编造候选之外的频道名、片名或开播时间；最多输出 ' + max + ' 条指令块。\n' +
    '2) 频道名、片名、开播时间必须与候选行完全一致（开播时间取候选起止的前一个 HH:MM），duration 取候选起止之差。\n' +
    '3) 用户要预约就输出 <<BOOK>>{...}<<END>>（date 用当前时间与候选时段推算出 YYYY-MM-DD，time 用候选开播 HH:MM）；' +
    '要录制就输出 <<REC>>{...}<<END>>，url 原样照抄候选行最后一列（为空就不要输出 <<REC>>，改建议预约播放）；要马上切台用 <<PLAY>>。\n' +
    '4) 如果用户只是问「有什么好看的」，直接用简洁中文列出候选（2 到 5 条，带频道与时间）并说明理由，不强制输出指令块。';
}
