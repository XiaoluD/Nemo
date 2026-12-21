'use strict';
/* GUIDE-AI 纯函数单测（2026-12-16）：意图解析（72）/ 本地召回（73）/ 指令校验（74）/
   预约写入口广播（62）/ 分享码生成（86）/ AI 栏预约创建（87）。
 * 这些是「AI 说一句话 → 一键预约」链路的确定性内核：模型只负责理解与挑候选，
 * 选哪档、时间对不对、有没有重复、写不写库，全部由这里决定。断言即契约（04 文档）。 */
const { test } = require('node:test');
const assert = require('node:assert');
const { load } = require('./harness');

const ctx = load();
const g = (name) => ctx.get(name);
/* vm 跨 realm：返回的数组/对象原型是沙箱里的，deepStrictEqual 会因原型不同报错，比对前先转本 realm */
const plain = (x) => JSON.parse(JSON.stringify(x));

const CH = [
  { name: 'CCTV6 电影', cat: '央视' },
  { name: 'CCTV5 体育', cat: '央视' },
  { name: '湖南卫视', cat: '卫视' },
  { name: '音乐现场', cat: '其他' },
];

/* ---------- 72：Intent 解析白名单裁剪 ---------- */

test('gaiParseIntent：代码围栏与前后闲话都能剥出 JSON', () => {
  const p = g('gaiParseIntent');
  const raw = '```json\n{"action":"book","channels":["CCTV6 电影"],"count":2}\n```';
  const r = p(raw, CH);
  assert.strictEqual(r.action, 'book');
  assert.deepStrictEqual(plain(r.channels), ['CCTV6 电影']);
  assert.strictEqual(r.count, 2);
  assert.strictEqual(r.days, 'once');
  assert.strictEqual(r.sort, 'start');
});

test('gaiParseIntent：action 非法或非 JSON 一律 null（触发回落方案 A）', () => {
  const p = g('gaiParseIntent');
  assert.strictEqual(p('{"action":"delete","channels":["CCTV6 电影"]}', CH), null);
  assert.strictEqual(p('今天天气不错', CH), null);
  assert.strictEqual(p('[1,2,3]', CH), null);
});

test('gaiParseIntent：channels 用 normName 比对回填真实名，不存在的丢弃', () => {
  const p = g('gaiParseIntent');
  const r = p('{"action":"play","channels":["cctv6电影","不存在的台","CCTV-5体育","CCTV6 电影"]}', CH);
  assert.deepStrictEqual(plain(r.channels), ['CCTV6 电影', 'CCTV5 体育']);   // 去重 + 真实名
});

test('gaiParseIntent：count/time/date/durationMin 越界与非法值归一', () => {
  const p = g('gaiParseIntent');
  const r = p('{"action":"query","count":99,"timeStart":"25:00","timeEnd":"20:30","date":"2026-13-99","durationMin":{"min":1,"max":9999},"days":"weekly"}', CH);
  assert.strictEqual(r.count, 5);
  assert.strictEqual(r.timeStart, '');
  assert.strictEqual(r.timeEnd, '20:30');
  assert.strictEqual(r.date, '2026-13-99');       // 形状合法即放行（gaiWindow 会回落到 0 位移）
  assert.deepStrictEqual(plain(r.durationMin), { min: 5, max: 600 });
  assert.strictEqual(r.days, 'once');             // 'weekly' 不在白名单
  const r2 = p('{"action":"book","count":"x","date":"tomorrow","durationMin":{"min":30}}', CH);
  assert.strictEqual(r2.count, 1);
  assert.strictEqual(r2.date, 'tomorrow');
  assert.deepStrictEqual(plain(r2.durationMin), { min: 30 });
});

test('gaiParseIntent：多余字段全部丢弃，数组字段截断', () => {
  const p = g('gaiParseIntent');
  const r = p(JSON.stringify({
    action: 'book', evil: 'x', channels: [],
    titleAny: ['a', 'b', 'c', 'd', 'e', 'f', 'g', 'h', 'i', 'j'],
    channelKeywords: [1, ' 电影 ', '', '音乐', '体育', '少儿', '国际', '其他', '教育'],
  }), CH);
  assert.strictEqual(Object.prototype.hasOwnProperty.call(r, 'evil'), false);
  assert.strictEqual(r.titleAny.length, 8);
  assert.deepStrictEqual(plain(r.channelKeywords), ['电影', '音乐', '体育', '少儿', '国际', '其他']);
});

/* ---------- 73：本地召回 ---------- */

const NOW = new Date(2026, 11, 16, 20, 0, 0).getTime();   // 2026-12-16 20:00 本地时间
const at = (h, m, dayOff) => new Date(2026, 11, 16 + (dayOff || 0), h, m, 0).getTime();

const ROWS = [
  { chId: 'cctv6', chName: 'CCTV6 电影', cat: '央视', list: [
    { start: at(18, 0), stop: at(19, 0), title: '早间回顾' },          // 已播完
    { start: at(19, 30), stop: at(22, 0), title: '长津湖' },           // 正在播（150 分钟）
    { start: at(22, 5), stop: at(23, 40), title: '电影预告 导视' },     // 晚场（95 分钟）
  ] },
  { chId: 'cctv5', chName: 'CCTV5 体育', cat: '央视', list: [
    { start: at(20, 30), stop: at(22, 0), title: '足球之夜' },
    { start: at(9, 0, 1), stop: at(10, 0, 1), title: '篮球集锦' },     // 明天上午
  ] },
  { chId: 'hnws', chName: '湖南卫视', cat: '卫视', list: [
    { start: at(20, 15), stop: at(21, 30), title: '歌手 音乐盛典' },
  ] },
  { chId: 'yych', chName: '音乐现场', cat: '其他', list: [
    { start: at(20, 0), stop: at(23, 0), title: '演唱会直播' },
  ] },
];

const intentOf = (patch) => Object.assign({
  action: 'book', channels: [], channelKeywords: [], titleAny: [], titleExclude: [],
  date: '', timeStart: '', timeEnd: '', durationMin: {}, count: 1, days: 'once', sort: 'start',
}, patch);

test('gaiRecall：无任何过滤时召回 now→now+24h 且丢弃已播完节目', () => {
  const recall = g('gaiRecall');
  const r = recall(intentOf({}), ROWS, NOW, { limit: 12 });
  assert.strictEqual(r.length, 6);
  assert.ok(r.every((c) => c.stop > NOW), '已播完的节目不应出现');
  assert.ok(!r.some((c) => c.title === '早间回顾'));
  // 重新编号 0..n-1
  r.forEach((c, i) => assert.strictEqual(c.i, i));
});

test('gaiRecall：显式 channels 收窄范围；titleAny 是全局标题过滤', () => {
  const recall = g('gaiRecall');
  const r = plain(recall(intentOf({ channels: ['湖南卫视', 'CCTV6 电影'] }), ROWS, NOW, {}));
  assert.deepStrictEqual(r.map((c) => c.title), ['长津湖', '歌手 音乐盛典', '电影预告 导视']);   // 按开播时刻升序
  const hit = plain(recall(intentOf({ channels: ['湖南卫视', 'CCTV6 电影'], titleAny: ['长津湖'] }), ROWS, NOW, {}));
  assert.deepStrictEqual(hit.map((c) => c.title), ['长津湖']);    // 有 titleAny 时两个台的候选都必须片名命中
  const narrowed = plain(recall(intentOf({ channels: ['湖南卫视'] }), ROWS, NOW, {}));
  assert.deepStrictEqual(narrowed.map((c) => c.chName), ['湖南卫视']);   // 指定频道外不召回
});

test('gaiRecall：channelKeywords 可命中频道名或分类', () => {
  const recall = g('gaiRecall');
  const r = recall(intentOf({ channelKeywords: ['音乐'] }), ROWS, NOW, {});
  assert.deepStrictEqual(plain(r.map((c) => c.chName)), ['音乐现场']);   // 片名里的「音乐」不算（按频道/分类筛）
  const r2 = recall(intentOf({ channelKeywords: ['卫视'] }), ROWS, NOW, {});
  assert.deepStrictEqual(plain(r2.map((c) => c.chName)), ['湖南卫视']);
});

test('gaiRecall：titleAny 必含 + titleExclude 排除（导视/预告）', () => {
  const recall = g('gaiRecall');
  const r = recall(intentOf({ channels: ['CCTV6 电影'], titleAny: ['电影'], titleExclude: ['导视', '预告'] }), ROWS, NOW, {});
  assert.strictEqual(r.length, 0);
  const r2 = recall(intentOf({ channels: ['CCTV6 电影'], titleExclude: ['导视'] }), ROWS, NOW, {});
  assert.deepStrictEqual(plain(r2.map((c) => c.title)), ['长津湖']);   // 22:05 的「电影预告 导视」被排掉
});

test('gaiRecall：durationMin 区间与 sort=longest 按最长优先', () => {
  const recall = g('gaiRecall');
  const r = recall(intentOf({ channels: ['CCTV6 电影'], durationMin: { min: 100 } }), ROWS, NOW, {});
  assert.deepStrictEqual(plain(r.map((c) => c.title)), ['长津湖']);
  const r2 = recall(intentOf({ channels: ['CCTV5 体育', '音乐现场'], sort: 'longest' }), ROWS, NOW, {});
  assert.strictEqual(r2[0].chName, '音乐现场');    // 180 分钟 > 90 / 60
  assert.strictEqual(r2[0].durMin, 180);
});

test('gaiRecall：date=tomorrow 只看明天；无日期时时段窗按今天铺开（已过则顺延）', () => {
  const recall = g('gaiRecall');
  const r = recall(intentOf({ channels: ['CCTV5 体育'], date: 'tomorrow' }), ROWS, NOW, {});
  assert.deepStrictEqual(plain(r.map((c) => c.title)), ['篮球集锦']);
  // 无日期只给 19:00→02:00：窗 = 今天 19:00 .. 明天 02:00（跨零点），明天上午 09:00 的篮球集锦不在窗内
  const r2 = plain(recall(intentOf({ timeStart: '19:00', timeEnd: '02:00' }), ROWS, NOW, {}));
  assert.strictEqual(r2.length, 5);
  assert.ok(!r2.some((c) => c.title === '篮球集锦'));
  assert.ok(r2.some((c) => c.title === '歌手 音乐盛典'));
});

test('gaiRecall：跨零点窗口边界（20:00→02:00 应包含次日 01:00 但不含 09:00）', () => {
  const g2 = require('./harness').load();
  const recall = g2.get('gaiRecall');
  const now = new Date(2026, 11, 16, 21, 0, 0).getTime();
  const rows = [{ chId: 'x', chName: '测试台', cat: '其他', list: [
    { start: new Date(2026, 11, 17, 1, 0, 0).getTime(), stop: new Date(2026, 11, 17, 2, 30, 0).getTime(), title: '深夜场' },
    { start: new Date(2026, 11, 17, 9, 0, 0).getTime(), stop: new Date(2026, 11, 17, 10, 0, 0).getTime(), title: '上午场' },
  ] }];
  const r = recall(intentOf({ timeStart: '20:00', timeEnd: '02:00' }), rows, now, {});
  assert.deepStrictEqual(plain(r.map((c) => c.title)), ['深夜场']);
});

test('gaiRecall：结果上限 12 条并重新编号', () => {
  const g2 = require('./harness').load();
  const recall = g2.get('gaiRecall');
  const list = [];
  for (let i = 0; i < 30; i++) list.push({ start: NOW + i * 60000, stop: NOW + i * 60000 + 1800000, title: 'P' + i });
  const rows = [{ chId: 'x', chName: '测试台', cat: '其他', list }];
  const r = recall(intentOf({}), rows, NOW, {});
  assert.strictEqual(r.length, 12);
  assert.strictEqual(r[11].i, 11);
  assert.strictEqual(r[0].title, 'P0');
});

/* ---------- 74：指令校验器 ---------- */

const VROWS = [{ chId: 'cctv6', chName: 'CCTV6 电影', cat: '央视', list: [
  { start: at(19, 30), stop: at(22, 0), title: '长津湖' },            // 正在播
  { start: at(22, 5), stop: at(23, 40), title: '流浪地球' },          // 未来
] }];
const VCTX = (patch) => Object.assign({ rows: VROWS, channels: CH, now: NOW, existing: [] }, patch || {});

test('gaiValidateCmd：频道不存在 → NO_CHANNEL（不写库，文案带频道名）', () => {
  const v = g('gaiValidateCmd');
  const r = v({ channel: '不存在的台', time: '22:05' }, 'book', VCTX());
  assert.strictEqual(r.ok, false);
  assert.strictEqual(r.code, 'NO_CHANNEL');
  assert.match(r.reason, /不存在的台/);
});

test('gaiValidateCmd：缺字段/非对象/时间格式错 → BAD_FIELD', () => {
  const v = g('gaiValidateCmd');
  assert.strictEqual(v(null, 'book', VCTX()).code, 'BAD_FIELD');
  assert.strictEqual(v({ time: '22:05' }, 'book', VCTX()).code, 'BAD_FIELD');
  assert.strictEqual(v({ channel: 'CCTV6 电影', time: '22:5' }, 'book', VCTX()).code, 'BAD_FIELD');
  assert.strictEqual(v({ channel: 'CCTV6 电影', time: '25:00' }, 'book', VCTX()).code, 'BAD_FIELD');
});

test('gaiValidateCmd：book 成功取 EPG 真实起止与时长，days 归一，via=ai', () => {
  const v = g('gaiValidateCmd');
  const r = v({ channel: 'cctv6 电影', title: '流浪地球', date: '2026-12-16', time: '22:05', days: '每天' }, 'book', VCTX());
  assert.strictEqual(r.ok, true);
  assert.strictEqual(r.cmd.channel, 'CCTV6 电影');       // 回填真实名
  assert.strictEqual(r.cmd.title, '流浪地球');
  assert.strictEqual(r.cmd.startTs, at(22, 5));
  assert.strictEqual(r.cmd.stopTs, at(23, 40));
  assert.strictEqual(r.cmd.durMin, 95);
  assert.strictEqual(r.cmd.days, 'all');
  assert.strictEqual(r.cmd.via, 'ai');
  assert.strictEqual(r.cmd.date, '2026-12-16');
  assert.strictEqual(r.cmd.time, '22:05');
});

test('gaiValidateCmd：时间对不上 → TIME_MISMATCH 并带最近候选开播提示', () => {
  const v = g('gaiValidateCmd');
  const r = v({ channel: 'CCTV6 电影', date: '2026-12-16', time: '21:30' }, 'book', VCTX());
  assert.strictEqual(r.ok, false);
  assert.strictEqual(r.code, 'TIME_MISMATCH');
  assert.match(r.reason, /候选开播/);
});

test('gaiValidateCmd：已开播的 once 预约 → PAST；重复预约 → DUPLICATE', () => {
  const v = g('gaiValidateCmd');
  const r = v({ channel: 'CCTV6 电影', date: '2026-12-16', time: '19:30' }, 'book', VCTX());
  assert.strictEqual(r.ok, false);
  assert.strictEqual(r.code, 'PAST');
  assert.match(r.reason, /长津湖.*已经开播/);
  // 已有同频道同开播的预约（±60s 内）
  const dup = v({ channel: 'CCTV6 电影', date: '2026-12-16', time: '22:05' }, 'book',
    VCTX({ existing: [{ channel: 'CCTV6 电影', startTs: at(22, 5) + 30000 }] }));
  assert.strictEqual(dup.ok, false);
  assert.strictEqual(dup.code, 'DUPLICATE');
});

test('gaiValidateCmd：模型把日期算错一天但 HH:MM 对 → 按钟面分钟在近 6 天对齐', () => {
  const v = g('gaiValidateCmd');
  // 目标写 2026-12-17 22:05，但当天没有这档；22:05 在 6 天内只命中 12-16 这一档（未来且未播完）
  const r = v({ channel: 'CCTV6 电影', date: '2026-12-17', time: '22:05' }, 'book', VCTX());
  // 12-17 没有节目：首个精确匹配失败 → 回落钟面分钟，但程序里 gaiMatchProgram 的 near 列表
  // 只在「今天仍有该分钟开播且未播完」时命中；这里 NOW=12-16 20:00，12-16 22:05 确实命中
  assert.strictEqual(r.ok, true);
  assert.strictEqual(r.cmd.startTs, at(22, 5));
});

/* rec 的录制地址只认频道当前线路：ctx.channels 带 url 才可录；模型回传的 url 一律不采信 */
const VREC_CH = [
  { name: 'CCTV6 电影', cat: '央视', url: 'http://real/cctv6.m3u8' },
  { name: '湖南卫视', cat: '卫视', url: '' },
];
const VREC_CTX = (patch) => VCTX(Object.assign({ channels: VREC_CH }, patch || {}));

test('gaiValidateCmd：rec 地址取频道当前线路（不采信模型 url），无地址 → NO_URL；startAt 非法/过期照旧', () => {
  const v = g('gaiValidateCmd');
  // 模型没带 url（候选行旧格式下的常态）→ 仍能建，地址由频道清单给出
  const auto = v({ channel: 'CCTV6 电影', startAt: NOW + 60000, durMin: 95, title: '长津湖' }, 'rec', VREC_CTX());
  assert.strictEqual(auto.ok, true);
  assert.strictEqual(auto.cmd.url, 'http://real/cctv6.m3u8');
  // 模型自己编的 url 不采信，落库地址仍是频道当前线路
  const bogus = v({ channel: 'CCTV6 电影', url: 'http://evil/x.m3u8', startAt: NOW + 60000 }, 'rec', VREC_CTX());
  assert.strictEqual(bogus.ok, true);
  assert.strictEqual(bogus.cmd.url, 'http://real/cctv6.m3u8');
  // 频道当前线路为空 → NO_URL（提示改预约，不写库）
  const noUrl = v({ channel: '湖南卫视', url: 'http://evil/x.m3u8', startAt: NOW + 60000 }, 'rec', VREC_CTX());
  assert.strictEqual(noUrl.ok, false);
  assert.strictEqual(noUrl.code, 'NO_URL');
  assert.match(noUrl.reason, /不支持录制/);
  assert.match(noUrl.reason, /预约/);
  // startAt 缺失/非法 → BAD_FIELD；过期 → PAST；durMin 夹到 [5,360]
  assert.strictEqual(v({ channel: 'CCTV6 电影' }, 'rec', VREC_CTX()).code, 'BAD_FIELD');
  assert.strictEqual(v({ channel: 'CCTV6 电影', startAt: NOW - 7200000 }, 'rec', VREC_CTX()).code, 'PAST');
  const ok = v({ channel: 'CCTV6 电影', startAt: NOW + 60000, durMin: 2, title: 'T' }, 'rec', VREC_CTX());
  assert.strictEqual(ok.ok, true);
  assert.strictEqual(ok.cmd.durMin, 5);
  const pl = v({ channel: '湖南卫视' }, 'play', VCTX());
  assert.deepStrictEqual(plain(pl), { ok: true, cmd: { channel: '湖南卫视' } });
});

test('aiCandLines：候选行最后一列带频道当前线路 url（空线路也留列位）', () => {
  const build = g('aiCandLines');
  const meta = [
    { name: 'CCTV6 电影', url: 'http://real/cctv6.m3u8' },
    { name: '湖南卫视', url: '' },
  ];
  const lines = build([
    { i: 0, chName: 'CCTV6 电影', start: at(22, 5), stop: at(23, 40), title: '流浪地球' },
    { i: 1, chName: '湖南卫视', start: at(20, 15), stop: at(21, 30), title: '歌手' },
  ], meta).split('\n');
  assert.strictEqual(lines[0], '1|CCTV6 电影|22:05-23:40|流浪地球|http://real/cctv6.m3u8');
  assert.strictEqual(lines[1], '2|湖南卫视|20:15-21:30|歌手|');
});

test('方案 B 录制闭环：候选行有 url 列 → 模型照抄或漏填都过校验，落库地址取频道清单', () => {
  const build = g('aiCandLines');
  const meta = [{ name: 'CCTV6 电影', cat: '央视', url: 'http://real/cctv6.m3u8' }];
  const lines = build([{ i: 0, chName: 'CCTV6 电影', start: at(22, 5), stop: at(23, 40), title: '流浪地球' }], meta);
  const s3 = g('gaiS3Prompt')({ count: 1 }, lines, NOW);
  assert.match(s3, /序号\|频道\|起止\|片名\|url/);
  assert.ok(s3.includes('http://real/cctv6.m3u8'));
  assert.match(s3, /最后一列/);
  const parse = g('aiParseBlocks');
  const recText = (o) => '好的\n<<REC>>' + JSON.stringify(o) + '<<END>>';
  const ctxB = Object.assign({ validate: true }, VCTX({ channels: meta }));
  const base = { channel: 'CCTV6 电影', title: '流浪地球', startAt: NOW + 3600000, durMin: 95, time: '22:03' };
  const noUrl = plain(parse(recText(base), ctxB));
  assert.strictEqual(noUrl.recs.length, 1);
  assert.strictEqual(noUrl.recs[0].url, 'http://real/cctv6.m3u8');
  const withUrl = plain(parse(recText(Object.assign({ url: 'http://real/cctv6.m3u8' }, base)), ctxB));
  assert.strictEqual(withUrl.recs.length, 1);
  assert.strictEqual(withUrl.recs[0].url, 'http://real/cctv6.m3u8');
});

test('gaiNormDays：白名单外一律 once', () => {
  const n = g('gaiNormDays');
  assert.strictEqual(n('daily'), 'all');
  assert.strictEqual(n('工作日'), 'weekday');
  assert.strictEqual(n('Weekend'), 'weekend');
  assert.strictEqual(n('weekly'), 'once');
  assert.strictEqual(n(null), 'once');
});

test('aiParseBlocks：方案 B 校验丢弃的指令进 notes 不成按钮；无 ctx 时宽进', () => {
  const parse = g('aiParseBlocks');
  const badCh = '<<BOOK>>' + JSON.stringify({ channel: '不存在的台', time: '20:00' }) + '<<END>>';
  const good = '<<BOOK>>' + JSON.stringify({ channel: 'CCTV6 电影', date: '2026-12-16', time: '22:05' }) + '<<END>>';
  const content = '好的\n' + badCh + '\n' + good + '\n<<PLAY>>{bad json<<END>>';
  const r = plain(parse(content, Object.assign({ validate: true }, VCTX())));
  assert.strictEqual(r.books.length, 1);
  assert.strictEqual(r.books[0].title, '流浪地球');
  assert.strictEqual(r.bad, 1);                          // {bad json → 计 bad，不成按钮
  assert.strictEqual(r.notes.length, 1);
  assert.match(r.notes[0], /找不到频道「不存在的台」/);
  // 已有同档预约 → DUPLICATE 进 notes；同轮重复的两条也都被挡下（notes 去重只留一条）
  const dup = plain(parse(good + '\n' + good,
    Object.assign({ validate: true }, VCTX({ existing: [{ channel: 'CCTV6 电影', startTs: at(22, 5) }] }))));
  assert.strictEqual(dup.books.length, 0);
  assert.strictEqual(dup.notes.length, 1);
  assert.match(dup.notes[0], /已经预约过/);
  // 方案 A（无 ctx）宽进：不过校验，只做最小字段检查
  const loose = plain(parse('好的\n' + badCh + '\n' + good + '\n<<PLAY>>{bad json<<END>>', null));
  assert.strictEqual(loose.books.length, 2);
  assert.strictEqual(loose.notes.length, 0);
});

/* ---------- 62：saveBook 单点广播 + 87：AI 栏创建预约 ---------- */

test('saveBook：每次写入广播 {source, action}；silent 不广播；默认 other/sync', () => {
  const saveBook = g('saveBook');
  const bus = g('bus');
  const EV = g('EV');
  const got = [];
  const off = bus.on(EV.bookChanged, (p) => got.push(p));
  saveBook([{ id: 'x1', channel: 'CCTV6 电影', startTs: 1, stopTs: 2, title: 't' }], { source: 'guide-ai', act: 'add' });
  saveBook([], { source: 'guide-book', act: 'clear' });
  saveBook([], { silent: true });
  saveBook([]);
  off();
  assert.deepStrictEqual(plain(got), [
    { source: 'guide-ai', action: 'add' },
    { source: 'guide-book', action: 'clear' },
    { source: 'other', action: 'sync' },
  ]);
});

test('gapCreateBooking：写入 loadBook、标注 via=ai、重复与已过期拒绝', () => {
  const create = g('gapCreateBooking');
  const loadBook = g('loadBook');
  const start = Date.now() + 3600000;
  const r0 = create({ channel: 'CCTV6 电影', title: '长津湖', startTs: start, stopTs: start + 600000, days: 'once' }, 'guide-ai');
  const r = plain(r0);
  assert.strictEqual(r.ok, true);
  assert.strictEqual(r.entry.via, 'ai');
  assert.strictEqual(r.entry.channel, 'CCTV6 电影');
  assert.strictEqual(r.entry.days, 'once');
  const again = create({ channel: 'CCTV6 电影', startTs: start + 30000 }, 'guide-ai');
  assert.strictEqual(again.ok, false);
  assert.match(again.reason, /已经预约/);
  assert.strictEqual(loadBook().length, 1);
  const past = create({ channel: '湖南卫视', title: '过期', startTs: Date.now() - 3600000, days: 'once' }, 'guide-ai');
  assert.strictEqual(past.ok, false);
  assert.match(past.reason, /过去/);
  assert.strictEqual(create({ startTs: start }, 'guide-ai').ok, false);   // 无频道
  // 清理，避免影响后续用例
  const saveBook = g('saveBook');
  saveBook([]);
});

/* ---------- 86：分享码生成 / 轮换 ---------- */

test('gbtShareLoad：首次静默生成符合格式的 ID 与 Token，并落库', () => {
  const loadShare = g('gbtShareLoad');
  const ID_RE = g('GBT_ID_RE');
  const TOKEN_RE = g('GBT_TOKEN_RE');
  const s = plain(loadShare());
  assert.match(s.id, ID_RE);
  assert.match(s.token, TOKEN_RE);
  assert.strictEqual(s.v, 1);
  assert.strictEqual(s.server, null);
  assert.strictEqual(s.rotatedAt, null);
  assert.ok(typeof s.createdAt === 'number' && s.createdAt > 0);
  const again = plain(loadShare());
  assert.deepStrictEqual(again, s);      // 第二次读到同一份（已持久化）
});

test('gbtShareRotate：换 ID 与 Token、保留 createdAt、写 rotatedAt，旧 Token 不再出现', () => {
  const loadShare = g('gbtShareLoad');
  const rotate = g('gbtShareRotate');
  const before = plain(loadShare());
  const after = plain(rotate());
  assert.notStrictEqual(after.id, before.id);
  assert.notStrictEqual(after.token, before.token);
  assert.strictEqual(after.createdAt, before.createdAt);
  assert.ok(typeof after.rotatedAt === 'number' && after.rotatedAt > 0);
  assert.deepStrictEqual(plain(loadShare()), after);
});

test('gbtShareLoad：损坏的本地存储静默重生成，不抛错', () => {
  const grep = g('GBT_SHARE_KEY');
  const store = g('store');
  store.setJson(grep, { id: 'BAD', token: 123 });
  const s = plain(g('gbtShareLoad')());
  assert.match(s.id, g('GBT_ID_RE'));
  assert.match(s.token, g('GBT_TOKEN_RE'));
  store.del(grep);
});
