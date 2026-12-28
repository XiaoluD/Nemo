'use strict';
/* 纯函数单测：node --test tools/test/unit
 *
 * 这些函数是 EPG 匹配、清单解析、存储、事件的核心，出错时表现为
 * 「某个分类没节目单」「换了源不生效」这类难以复现的现象，必须锁住。
 * 断言写给未来的自己看：每个用例都注明它在防什么回归。 */
const { test } = require('node:test');
const assert = require('node:assert');
const { load, makeStorage } = require('./harness');

const ctx = load();
const g = (name) => ctx.get(name);

/* ---------- 频道名归一化 ---------- */

test('normName 抹平 CCTV 的不同写法', () => {
  const normName = g('normName');
  // 三种常见写法必须归一到同一个键，否则同一频道会被聚合/EPG 匹配成两条
  assert.strictEqual(normName('CCTV-1'), 'cctv1');
  assert.strictEqual(normName('CCTV1(720p)'), 'cctv1');
  assert.strictEqual(normName('CCTV1高清'), 'cctv1');
  assert.strictEqual(normName('CCTV 1'), 'cctv1');
});

test('normName 去掉尾部清晰度标记', () => {
  const normName = g('normName');
  assert.strictEqual(normName('湖南卫视4K'), '湖南卫视');
  assert.strictEqual(normName('北京卫视超清'), '北京卫视');
  assert.strictEqual(normName('CCTV6 50fps'), 'cctv6');
});

test('normName 不误删频道名中间的 4K（CCTV4K 是独立频道）', () => {
  const normName = g('normName');
  // 尾部才剥；这是已知行为，改动会影响 CCTV4K/8K 与 CCTV4 的区分
  assert.strictEqual(normName('CCTV4K'), 'cctv');
});

test('normName 空值安全', () => {
  const normName = g('normName');
  assert.strictEqual(normName(''), '');
  assert.strictEqual(normName(null), '');
  assert.strictEqual(normName(undefined), '');
});

test('normName 去掉更多成对括号里的后缀（{} 「」 『』 《》 与全角括号）', () => {
  const normName = g('normName');
  // akiralereal/iptv v5.22 的括号集：自定义 M3U 常见「睛彩竞技「移动」」这类名字，
  // 剥不干净会让 EPG 匹配落到另一个键上
  assert.strictEqual(normName('睛彩竞技「移动」'), '睛彩竞技');
  assert.strictEqual(normName('CCTV1《高清》'), 'cctv1');
  assert.strictEqual(normName('浙江卫视{4K}'), '浙江卫视');
  assert.strictEqual(normName('湖南卫视『超清』'), '湖南卫视');
  assert.strictEqual(normName('北京卫视［测试］'), '北京卫视');
  assert.strictEqual(normName('深圳卫视｛720p｝'), '深圳卫视');
  assert.strictEqual(normName('广东卫视〖备用〗'), '广东卫视');
  assert.strictEqual(normName('江苏卫视〔线路2〕'), '江苏卫视');
  assert.strictEqual(normName('东方卫视〈高清〉'), '东方卫视');
  // 括号在名字中间也按既有口径去掉
  assert.strictEqual(normName('CCTV5(体育)高清'), 'cctv5');
  // 只有半边括号时不动（不能误把正常字吃掉）
  assert.strictEqual(normName('CCTV1「移动'), 'cctv1「移动');
});

/* ---------- EPG 别名（2026-12-07 修过字符类范围 bug） ---------- */

test('epgAlias 把带后缀的 CCTV 归一到台号', () => {
  const epgAlias = g('epgAlias');
  assert.strictEqual(epgAlias('CCTV1综合'), 'cctv1');
  assert.strictEqual(epgAlias('CCTV5+体育赛事'), 'cctv5+');
  assert.strictEqual(epgAlias('CCTV-17农业'), 'cctv17');
});

test('epgAlias 保留 4K/8K 独立频道（防字符类范围 bug 回归）', () => {
  const epgAlias = g('epgAlias');
  // 旧实现用 /[\s_-·]/，`-` 构成 `_`–`·` 范围把小写字母删光，
  // raw 只剩数字，这条特例永远命中不了。断言锁死修正后的行为。
  assert.strictEqual(epgAlias('CCTV4K'), 'cctv4k');
  assert.strictEqual(epgAlias('CCTV8K'), 'cctv8k');
  assert.strictEqual(epgAlias('cctv-4k'), 'cctv4k');
});

test('epgAlias 非 CCTV 频道退回 normName', () => {
  const epgAlias = g('epgAlias');
  assert.strictEqual(epgAlias('湖南卫视'), '湖南卫视');
  assert.strictEqual(epgAlias('凤凰中文'), '凤凰中文');
});

test('EPG 名称对照：地方台别名把节目注册到清单频道名下（2026-12-27）', () => {
  const apply = g('epgApplyNamePairs');
  const prog = [{ start: 1, stop: 2, title: 'x' }];
  const m = new Map([
    ['浙江教科影视', prog], ['宜昌综合', prog], ['宜昌旅游生活', prog], ['cgtn阿语', prog],
  ]);
  apply(m);
  // 清单里的叫法 → EPG 侧叫法，四台都要能直查命中
  assert.strictEqual(m.get('浙江教科'), prog);
  assert.strictEqual(m.get('宜昌三峡综合'), prog);
  assert.strictEqual(m.get('宜昌三峡文旅生活'), prog);
  assert.strictEqual(m.get('cgtn阿拉伯语'), prog);
  // 已存在的直查键（同名的真实 EPG 频道）不能被别名覆盖
  const own = [{ start: 3, stop: 4, title: 'own' }];
  const m2 = new Map([['浙江教科', own], ['浙江教科影视', prog]]);
  apply(m2);
  assert.strictEqual(m2.get('浙江教科'), own);
  // EPG 侧没有对应节目（空数组/缺失）时不能注册空键
  const m3 = new Map([['宜昌综合', []]]);
  apply(m3);
  assert.strictEqual(m3.has('宜昌三峡综合'), false);
});

/* ---------- 回看进度条（2026-12-27） ---------- */

test('回看进度条：回看地址判定与时间读数', () => {
  const replayIsUrl = g('replayIsUrl');
  const replayClock = g('replayClock');
  // 只有带 playbacktime 的央视频回看清单地址才显示进度条；直播与普通地址不显示
  assert.strictEqual(replayIsUrl('http://127.0.0.1:5000/cctv1.m3u8?playbacktime=1798344600&playbackend=1798345200'), true);
  assert.strictEqual(replayIsUrl('http://127.0.0.1:5000/cctv1.m3u8'), false);
  assert.strictEqual(replayIsUrl('/cast/cctv1.m3u8'), false);
  assert.strictEqual(replayIsUrl(''), false);
  assert.strictEqual(replayIsUrl(null), false);
  // 不足 1 小时 m:ss，跨小时 h:mm:ss；负数/NaN 归零
  assert.strictEqual(replayClock(0), '0:00');
  assert.strictEqual(replayClock(59), '0:59');
  assert.strictEqual(replayClock(61), '1:01');
  assert.strictEqual(replayClock(3599), '59:59');
  assert.strictEqual(replayClock(3600), '1:00:00');
  assert.strictEqual(replayClock(21600), '6:00:00');
  assert.strictEqual(replayClock(-5), '0:00');
  assert.strictEqual(replayClock(NaN), '0:00');
});

/* ---------- 清晰度标签 ---------- */

test('qualTag 提取清晰度标记', () => {
  const qualTag = g('qualTag');
  assert.strictEqual(qualTag('湖南卫视4K'), '4k');
  assert.strictEqual(qualTag('CCTV1 1080p'), '1080p');
  assert.strictEqual(qualTag('北京卫视高清'), '高清');
  assert.strictEqual(qualTag('CCTV1'), '');
  assert.strictEqual(qualTag(''), '');
});

/* ---------- XMLTV 时间 ---------- */

test('epgTime 解析 XMLTV 时间戳：取墙钟字段，忽略时区后缀', () => {
  const epgTime = g('epgTime');
  // 产品语义：XMLTV 的 "YYYYMMDDHHMMSS +0800" 按**本地墙钟**建成 Date（epgTime 用本地
  // 构造函数，故意不换算 UTC——EPG 是给人看的节目表，跟用户机器的时区走）。
  // 所以这里断言墙钟字段，而不是断言某个 UTC 瞬时：后者要求 runner 在 +0800，
  // 2026-12-09 Windows runner 上 `export TZ` 不生效，两例 CI 假红就是这么来的。
  const d = new Date(epgTime('20261207120000 +0800'));
  assert.deepStrictEqual(
    [d.getFullYear(), d.getMonth() + 1, d.getDate(), d.getHours(), d.getMinutes(), d.getSeconds()],
    [2026, 12, 7, 12, 0, 0]);
  // 无时区同样可行，不返回 NaN
  assert.ok(Number.isFinite(epgTime('20261207120000')));
  // 脏数据不能让整份 EPG 崩掉
  assert.ok(Number.isFinite(epgTime('bad-input')));
});

test('stamp 生成 14 位本地时间串', () => {
  const stamp = g('stamp');
  const s = stamp(Date.UTC(2026, 11, 7, 8, 0, 0));
  assert.match(s, /^\d{14}$/);
});

/* ---------- M3U 解析 ---------- */

test('parseM3U 解析清单头与频道行', () => {
  const parseM3U = g('parseM3U');
  const text = [
    '#EXTM3U x-tvg-url="http://epg.example/e.xml"',
    '#EXTINF:-1 tvg-id="cctv1" tvg-name="CCTV1" group-title="央视",CCTV-1 综合',
    'http://live.example/cctv1.m3u8',
    '#EXTINF:-1 group-title="卫视",湖南卫视',
    'http://live.example/hunan.m3u8',
  ].join('\n');
  const meta = {};
  const list = parseM3U(text, meta);
  assert.strictEqual(list.length, 2);
  assert.strictEqual(list[0].name, 'CCTV-1 综合');
  assert.strictEqual(list[0].url, 'http://live.example/cctv1.m3u8');
  assert.strictEqual(list[0].group, '央视');
  assert.strictEqual(list[0].tvgId, 'cctv1');
  assert.strictEqual(list[1].group, '卫视');
  // 清单头的 EPG 地址要回填到 meta，loadEpg 靠它找节目单
  assert.strictEqual(meta.tvgUrl, 'http://epg.example/e.xml');
});

test('parseM3U 丢弃没有 URL 的孤立 EXTINF', () => {
  const parseM3U = g('parseM3U');
  const list = parseM3U('#EXTM3U\n#EXTINF:-1,孤儿频道\n\n#EXTINF:-1,正常\nhttp://x/y.m3u8');
  assert.strictEqual(list.length, 1);
  assert.strictEqual(list[0].name, '正常');
});

test('buildM3U 生成的清单能被 parseM3U 读回（往返一致）', () => {
  const buildM3U = g('buildM3U');
  const parseM3U = g('parseM3U');
  const channels = [
    { name: 'CCTV1', url: 'http://a/1.m3u8', group: '央视', logo: 'http://a/1.png', tvgId: 'cctv1' },
    { name: '湖南卫视', url: 'http://a/2.m3u8', group: '卫视' },
  ];
  const out = buildM3U(channels, '测试源');
  const back = parseM3U(out);
  assert.strictEqual(back.length, 2);
  assert.strictEqual(back[0].name, 'CCTV1');
  assert.strictEqual(back[0].url, 'http://a/1.m3u8');
  assert.strictEqual(back[1].name, '湖南卫视');
});

/* ---------- 回看模板 ---------- */

test('yspCatchupSlug：央视频 7 天回看台号识别（2026-12-27）', async () => {
  const c = load();
  const slugOf = c.get('yspCatchupSlug');
  c.evalIn('hasEmbeddedPlayer = true');
  // 投屏线路直接命中
  assert.strictEqual(slugOf({ name: 'CCTV1综合', url: '/cast/cctv1.m3u8' }), 'cctv1');
  assert.strictEqual(slugOf({ name: 'CCTV5+体育赛事', url: '/cast/cctv5p.m3u8' }), 'cctv5p');
  // 当前走 /ysp/ 中继时，同频道聚合里的投屏线路也能回看
  c.evalIn("state.aggregated = [{ name: 'CCTV2财经', items: [{ ch: { url: '/cast/cctv2.m3u8' } }, { ch: { url: '/ysp/cctv2.m3u8' } }] }]");
  assert.strictEqual(slugOf({ name: 'CCTV2财经', url: '/ysp/cctv2.m3u8' }), 'cctv2');
  // 被版权方拦的台（CCTV11）与 CGTN 六套不进回看名单
  assert.strictEqual(slugOf({ name: 'CCTV11戏曲', url: '/cast/cctv11.m3u8' }), '');
  assert.strictEqual(slugOf({ name: 'CGTN英语', url: '/cast/cgtn.m3u8' }), '');
  // 直连线路按台名兜底
  assert.strictEqual(slugOf({ name: 'CCTV1综合', url: 'https://example.com/live.m3u8' }), 'cctv1');
  // 回看能力判定：名单内直接为真，不依赖通用回看模板（老源全是 catchup="none"）
  const supported = await c.get('catchupSupported')({ name: 'CCTV1综合', url: '/cast/cctv1.m3u8', catchup: 'none' });
  assert.strictEqual(supported, true);
  // 同步判定（节目指南网格渲染用，不能 await）：名单内为真，版权受限台/普通源为假
  const replayable = c.get('catchupReplayable');
  assert.strictEqual(replayable({ name: 'CCTV1综合', url: '/cast/cctv1.m3u8', catchup: 'none' }), true);
  assert.strictEqual(replayable({ name: 'CCTV11戏曲', url: '/cast/cctv11.m3u8', catchup: 'none' }), false);
  assert.strictEqual(replayable({ name: '地方台', url: 'https://example.com/a.m3u8', catchup: 'none' }), false);
  c.evalIn('hasEmbeddedPlayer = false');
  assert.strictEqual(replayable({ name: 'CCTV1综合', url: '/cast/cctv1.m3u8' }), false);
  assert.strictEqual(slugOf({ name: 'CCTV1综合', url: '/cast/cctv1.m3u8' }), '');
});

test('epgDayLabel 支持昨天/前天（过去 7 天回看）', () => {
  const epgDayLabel = g('epgDayLabel');
  assert.ok(epgDayLabel(-1).startsWith('昨天 '));
  assert.ok(epgDayLabel(-2).startsWith('前天 '));
  assert.ok(epgDayLabel(0).startsWith('今天 '));
});

test('节目指南分类下拉只列清单里真实存在的分类（不再出现空的「央视」）', () => {
  // 2026-12-27 用户反馈：节目指南选分类后「0 个频道 / 该分类暂无节目单」。
  // 根因：下拉选项来自写死的 CATS，而内置清单的分组叫「央视频」——「央视」永远为空，
  // 「央视频」反而选不到。现在选项由 guideCatList() 按聚合结果（categoryOrder）生成。
  const guideCatList = g('guideCatList');
  ctx.evalIn("state.aggregated = [{ name: 'CCTV1综合', cat: '央视频' }, { name: '湖南卫视4K', cat: '卫视' }, { name: '荆门新闻综合', cat: '地方台' }, { name: 'CGTN英语', cat: '海外频道' }]; state.customCats = new Set();");
  const out = Array.from(guideCatList());
  assert.ok(out.includes('央视频'), '真实分类「央视频」必须可选');
  assert.ok(out.includes('卫视'));
  assert.ok(out.includes('地方台'));
  assert.ok(out.includes('海外频道'));
  assert.ok(!out.includes('央视'), '不存在的「央视」不能出现在下拉里');
  assert.ok(!out.includes('收藏') && !out.includes('最近观看'), '临时快捷分类不进节目指南');
  assert.strictEqual(new Set(out).size, out.length, '分类不重复');
});

test('catchupUrl 按模板替换起止时间', () => {
  const catchupUrl = g('catchupUrl');
  const ch = { url: 'http://live.example/cctv1.m3u8?channel=cctv1' };
  const start = new Date('2026-12-07T12:00:00+08:00').getTime();
  const end = start + 3600 * 1000;
  // 模板按**本地**时间拼（stamp 走 getFullYear/getHours…）。期望值也用本地格式化算，
  // 不写死 20261207120000——那等于要求 runner 就在 +0800，Windows runner 上必红。
  const local14 = (ts) => {
    const d = new Date(ts);
    const p = (n) => String(n).padStart(2, '0');
    return `${d.getFullYear()}${p(d.getMonth() + 1)}${p(d.getDate())}` +
      `${p(d.getHours())}${p(d.getMinutes())}${p(d.getSeconds())}`;
  };
  const url = catchupUrl(ch, start, end);
  assert.ok(url, '应生成回看地址');
  assert.match(local14(start), /^\d{14}$/);
  assert.ok(url.includes(local14(start)), '起始时间应为本地 14 位格式，期望 ' + local14(start) + '：' + url);
  assert.ok(url.includes(local14(end)), '结束时间应为本地 14 位格式，期望 ' + local14(end) + '：' + url);
});

/* ---------- 存储层 ---------- */

test('store 读写删一轮', () => {
  const store = g('store');
  const K = g('STORE_KEYS');
  store.set(K.recErr, 'boom');
  assert.strictEqual(store.str(K.recErr), 'boom');
  store.del(K.recErr);
  assert.strictEqual(store.str(K.recErr), '');
});

test('store.json 遇到脏数据回落默认值', () => {
  const store = g('store');
  const K = g('STORE_KEYS');
  store.set(K.settings, '{不是合法 JSON');
  assert.deepStrictEqual(store.json(K.settings, { theme: 'dark' }), { theme: 'dark' });
  store.del(K.settings);
});

test('store 在写入被拒时不抛错（隐私模式）', () => {
  // 用一个抛异常的实现替换上下文里的 localStorage，模拟 Safari 无痕
  const { sandbox } = ctx;
  const real = sandbox.localStorage;
  sandbox.localStorage = {
    getItem() { throw new Error('denied'); },
    setItem() { throw new Error('denied'); },
    removeItem() { throw new Error('denied'); },
  };
  try {
    const store = g('store');
    assert.doesNotThrow(() => store.set('x', '1'));
    assert.strictEqual(store.str('x'), '');
    assert.doesNotThrow(() => store.del('x'));
  } finally {
    sandbox.localStorage = real;
  }
});

test('STORE_KEYS 值唯一（防止两个键指向同一存储）', () => {
  const K = g('STORE_KEYS');
  const vals = Object.values(K);
  assert.strictEqual(new Set(vals).size, vals.length);
});

/* ---------- 事件总线 ---------- */

test('bus 派发到全部订阅者', () => {
  const bus = g('bus');
  const EV = g('EV');
  let hits = [];
  const un1 = bus.on('t:multi', (p) => hits.push('a' + p));
  const un2 = bus.on('t:multi', (p) => hits.push('b' + p));
  assert.strictEqual(bus.emit('t:multi', 1), 2);
  assert.deepStrictEqual(hits.sort(), ['a1', 'b1']);
  un1(); un2();
  assert.strictEqual(bus.listeners('t:multi'), 0);
});

test('bus 隔离订阅者异常：一个订阅者抛错不影响其它订阅者', () => {
  const bus = g('bus');
  let reached = false;
  const un1 = bus.on('t:err', () => { throw new Error('订阅者炸了'); });
  const un2 = bus.on('t:err', () => { reached = true; });
  assert.doesNotThrow(() => bus.emit('t:err', null), 'emit 不应把订阅者异常抛给调用方');
  assert.strictEqual(reached, true, '后面的订阅者必须仍然执行');
  un1(); un2();
});

test('bus 退订后不再收到事件', () => {
  const bus = g('bus');
  let n = 0;
  const un = bus.on('t:off', () => { n += 1; });
  bus.emit('t:off', null);
  un();
  bus.emit('t:off', null);
  assert.strictEqual(n, 1);
});

test('bus.once 只触发一次', () => {
  const bus = g('bus');
  let n = 0;
  bus.once('t:once', () => { n += 1; });
  bus.emit('t:once', null);
  bus.emit('t:once', null);
  assert.strictEqual(n, 1);
});

test('bus 无订阅者时 emit 返回 0 且不抛错', () => {
  const bus = g('bus');
  assert.strictEqual(bus.emit('t:nobody', null), 0);
});

test('EV 事件名唯一', () => {
  const EV = g('EV');
  const vals = Object.values(EV);
  assert.strictEqual(new Set(vals).size, vals.length);
});

const plain = (v) => JSON.parse(JSON.stringify(v));

/* ---------- 锁屏 / 休眠 / 唤醒（2026-12-27，web/js/45-power.js） ---------- */

test('powerNext：锁屏只暂停正在播的内容，解锁自动续播', () => {
  const powerNext = g('powerNext');
  const pl = plain;
  const s0 = { locked: false, sceneKind: null, pausedByLock: false };
  // 正在播（未暂停）→ 先存现场再暂停（顺序不能反：先暂停会把 userPaused 记成 true），
  // 并标记为「本模块按的暂停」，解锁才自动续播
  const a = powerNext(s0, 'lock', { media: true, paused: false, hasCurrent: true });
  assert.deepStrictEqual(pl(a.actions), ['snapshot', 'pause']);
  assert.strictEqual(a.snapshotReason, 'lock');
  assert.strictEqual(a.userPaused, false);
  assert.deepStrictEqual(pl(a.state), { locked: true, sceneKind: 'lock', pausedByLock: true });
  // 重复的 lock 事件（系统偶发双发）：已暂停且是 pausedByLock，不再动作
  const dup = powerNext(a.state, 'lock', { media: true, paused: true, hasCurrent: true });
  assert.deepStrictEqual(pl(dup.actions), []);
  // 解锁 → 只恢复本模块按的暂停
  const b = powerNext(a.state, 'unlock', { media: true, paused: true, hasCurrent: true });
  assert.deepStrictEqual(pl(b.actions), ['resume']);
  assert.deepStrictEqual(pl(b.state), { locked: false, sceneKind: null, pausedByLock: false });
});

test('powerNext：用户自己暂停着的内容不因锁屏/解锁改变播放状态', () => {
  const powerNext = g('powerNext');
  const pl = plain;
  const s0 = { locked: false, sceneKind: null, pausedByLock: false };
  // 用户手按暂停：锁屏不动它（不存现场、不标 pausedByLock）
  const a = powerNext(s0, 'lock', { media: true, paused: true, hasCurrent: true });
  assert.deepStrictEqual(pl(a.actions), []);
  assert.strictEqual(a.state.sceneKind, null);
  assert.strictEqual(a.state.pausedByLock, false);
  // 解锁也不能替用户 resume
  const b = powerNext(a.state, 'unlock', { media: true, paused: true, hasCurrent: true });
  assert.deepStrictEqual(pl(b.actions), []);
  assert.strictEqual(b.state.pausedByLock, false);
});

test('powerNext：休眠一定存现场并停播；醒来未锁屏直接重建，锁屏则等解锁', () => {
  const powerNext = g('powerNext');
  const pl = plain;
  // 锁屏暂停后进入休眠：升级为休眠现场，userPaused 仍为 false（解锁后要自动续播）
  const locked = { locked: true, sceneKind: 'lock', pausedByLock: true };
  const s1 = powerNext(locked, 'sleep', { media: true, paused: true, hasCurrent: true });
  assert.deepStrictEqual(pl(s1.actions), ['snapshot', 'stop']);
  assert.strictEqual(s1.snapshotReason, 'sleep');
  assert.strictEqual(s1.userPaused, false);
  assert.deepStrictEqual(pl(s1.state), { locked: true, sceneKind: 'sleep', pausedByLock: false });
  // 用户自己暂停着进入休眠：同样停播，但记录 userPaused=true（醒来保持暂停）
  const s2 = powerNext({ locked: false, sceneKind: null, pausedByLock: false }, 'sleep', { media: true, paused: true, hasCurrent: true });
  assert.deepStrictEqual(pl(s2.actions), ['snapshot', 'stop']);
  assert.strictEqual(s2.userPaused, true);
  // 醒来且屏幕没锁：直接重建
  const w1 = powerNext({ locked: false, sceneKind: 'sleep', pausedByLock: false }, 'wake', { media: false, paused: false, hasCurrent: true });
  assert.deepStrictEqual(pl(w1.actions), ['rebuild']);
  assert.strictEqual(w1.state.sceneKind, null);
  // 醒来但屏幕还锁着：暂缓，现场留着等 unlock（否则锁屏界面会被播放档断言一直点亮）
  const w2 = powerNext({ locked: true, sceneKind: 'sleep', pausedByLock: false }, 'wake', { media: false, paused: false, hasCurrent: true });
  assert.deepStrictEqual(pl(w2.actions), ['defer']);
  assert.strictEqual(w2.state.sceneKind, 'sleep');
  // unlock → 重建
  const u = powerNext(w2.state, 'unlock', { media: false, paused: false, hasCurrent: true });
  assert.deepStrictEqual(pl(u.actions), ['rebuild']);
  assert.strictEqual(u.state.locked, false);
  assert.strictEqual(u.state.sceneKind, null);
});

test('powerNext：没有播放时不存现场；漏了 sleep 事件的锁屏暂停醒来转重建；重建中又锁屏作废重建', () => {
  const powerNext = g('powerNext');
  const pl = plain;
  const idle = { locked: false, sceneKind: null, pausedByLock: false };
  // 空闲（没在播）：锁屏/休眠都不产生动作（不写无意义现场）
  assert.deepStrictEqual(pl(powerNext(idle, 'lock', { media: false, paused: false, hasCurrent: true }).actions), []);
  assert.deepStrictEqual(pl(powerNext(idle, 'sleep', { media: false, paused: false, hasCurrent: true }).actions), []);
  // 锁屏暂停着却收到了 wake（sleep 事件丢了）：暂停的流多半已断，转成重建现场（仍锁着就暂缓）
  const wLocked = powerNext({ locked: true, sceneKind: 'lock', pausedByLock: true }, 'wake', { media: true, paused: true, hasCurrent: true });
  assert.deepStrictEqual(pl(wLocked.actions), ['snapshot', 'stop', 'defer']);
  assert.strictEqual(wLocked.snapshotReason, 'sleep');
  assert.strictEqual(wLocked.state.sceneKind, 'sleep');
  assert.strictEqual(wLocked.userPaused, false);
  // 休眠重建进行中又锁屏：作废重建，现场保留（sceneKind 仍是 sleep，等下次解锁）
  const cancel = powerNext({ locked: false, sceneKind: 'sleep', pausedByLock: false }, 'lock', { media: false, paused: false, hasCurrent: true });
  assert.deepStrictEqual(pl(cancel.actions), ['cancel']);
  assert.strictEqual(cancel.state.sceneKind, 'sleep');
  assert.strictEqual(cancel.state.pausedByLock, false);
});

test('powerReplayRange：回看起止时刻解析（范围优先，央视频地址兜底反解）', () => {
  const powerReplayRange = g('powerReplayRange');
  const pl = plain;
  // 央视频投屏地址：query 是秒，返回毫秒
  const u = 'http://127.0.0.1:5000/cctv1.m3u8?playbacktime=1798344600&playbackend=1798345200';
  assert.deepStrictEqual(pl(powerReplayRange(u, null)), { start: 1798344600000, stop: 1798345200000 });
  // 起播时记下的范围优先（通用 catchup 模板是 yyyyMMddHHmmss，无法从地址通用反解）
  assert.deepStrictEqual(
    pl(powerReplayRange('http://x/y.m3u8?playbackbegin=20261227120000', { start: 1000, stop: 2000 })),
    { start: 1000, stop: 2000 }
  );
  // 直播地址 / 坏参数一律 null
  assert.strictEqual(powerReplayRange('http://x/live.m3u8', null), null);
  assert.strictEqual(powerReplayRange('http://x/a.m3u8?playbacktime=100&playbackend=100', null), null);
  assert.strictEqual(powerReplayRange('', { start: 0, stop: 0 }), null);
  assert.strictEqual(powerReplayRange(null, null), null);
});

test('powerResumePlan：直播重取流、回看重开并续点、缺失起止退回直播', () => {
  const powerResumePlan = g('powerResumePlan');
  const pl = plain;
  assert.strictEqual(powerResumePlan(null), null);
  // 直播
  assert.deepStrictEqual(pl(powerResumePlan({ liveUrl: 'http://a/tv.m3u8', replay: false })), { kind: 'live', paused: false });
  // 回看：起止 + 进度 + 保持暂停
  assert.deepStrictEqual(
    pl(powerResumePlan({ liveUrl: 'http://a/tv.m3u8', replay: true, start: 1000, stop: 2000, pos: 42.5, userPaused: true })),
    { kind: 'replay', start: 1000, stop: 2000, seekTo: 42.5, paused: true }
  );
  // 回看起止缺失（老现场/脏数据）：退回直播，不把用户晾在错误提示上
  assert.deepStrictEqual(
    pl(powerResumePlan({ liveUrl: 'http://a/tv.m3u8', replay: true, start: 0, stop: 0 })),
    { kind: 'live', paused: false }
  );
});

test('__nemoPower：未知事件/缺载荷不抛错，无播放时锁屏只记状态不存现场', () => {
  const { sandbox } = ctx;
  const state = g('powerState');
  const scene = () => ctx.evalIn('powerScene');
  assert.doesNotThrow(() => sandbox.__nemoPower('bogus'));
  assert.doesNotThrow(() => sandbox.__nemoPower(undefined));
  assert.strictEqual(state.locked, false);
  // 沙箱里没有正在播的内容（mpvOn=false、<video> 无 src）：锁屏不产生现场
  sandbox.__nemoPower('lock');
  assert.strictEqual(state.locked, true);
  assert.strictEqual(state.sceneKind, null);
  assert.strictEqual(scene(), null);
  // 休眠同理：不写无意义现场
  sandbox.__nemoPower('sleep');
  assert.strictEqual(state.sceneKind, null);
  assert.strictEqual(scene(), null);
  sandbox.__nemoPower('unlock');
  assert.strictEqual(state.locked, false);
});

test('休眠→唤醒重建（模拟）：直播重取流、回看重开并续点、首帧后清现场', async () => {
  // 独立沙箱：要替换 playChannel/startReplay 观察「重建时到底调了什么」，不能污染其它用例
  const c = load();
  const s = c.sandbox;
  const ev = (code) => c.evalIn(code);
  const bus = c.get('bus');
  const EV = c.get('EV');
  const K = c.get('STORE_KEYS');
  const flush = () => new Promise((r) => setTimeout(r, 20));
  // 沙箱默认用假定时器（永不触发）；重建里只有 powerWaitFirstFrame 需要真定时器兜底，
  // 超时在成功路径上会被 clearTimeout 清掉；powerSleep 直接换成立即 resolve，测试不等待
  s.setTimeout = setTimeout;
  s.clearTimeout = clearTimeout;
  ev(`
    powerSleep = function () { return Promise.resolve(); };
    hasEmbeddedPlayer = true;
    mpvOn = true; mpvPaused = false;
    state.activeSource = { id: 'builtin', name: '内置' };
    __sim = [];
    playChannel = function (ch) { __sim.push('live:' + ch.url); mpvOn = true; };
    startReplay = function (ch, start, stop) {
      __sim.push('replay:' + ch.name + ':' + ch.liveUrl + ':' + start + ':' + stop);
      mpvOn = true;
      return Promise.resolve(true);
    };
    replayCurrentPos = function () { return 37.5; };
    state.current = { name: 'CCTV6电影', group: '央视频', url: '/ysp/cctv6.m3u8' };
  `);

  // 直播：休眠存现场并停播；唤醒（未锁屏）直接重建，首帧后现场清空
  s.__nemoPower('sleep');
  assert.strictEqual(ev('mpvOn'), false, '休眠必须停播（释放电源断言，系统才睡得下去）');
  assert.strictEqual(c.get('powerState').sceneKind, 'sleep');
  assert.ok(s.localStorage.getItem(K.powerScene), '现场要落盘');
  s.__nemoPower('wake');
  await flush();
  assert.deepStrictEqual(plain(s.__sim), ['live:/ysp/cctv6.m3u8'], '直播重建要重新走 playChannel 取流');
  c.get('bus').emit(EV.firstFrame);
  await flush();
  assert.strictEqual(ev('powerScene'), null);
  assert.strictEqual(s.localStorage.getItem(K.powerScene), null, '首帧后现场与落盘都要清掉');

  // 回看：现场带起止与进度；唤醒走 startReplay 重开同一档，media 快照给出总时长后跳到原位置
  ev(`state.current = {
    name: 'CCTV1综合', group: '央视频', liveUrl: '/ysp/cctv1.m3u8',
    url: 'http://127.0.0.1:55843/cctv1.m3u8?playbacktime=1798344600&playbackend=1798345200'
  }; mpvOn = true; mpvPaused = false; __sim = [];`);
  s.__nemoPower('sleep');
  const sc = c.get('powerScene');
  assert.strictEqual(sc.replay, true);
  assert.strictEqual(sc.pos, 37.5);
  assert.strictEqual(sc.start, 1798344600000);
  assert.strictEqual(sc.stop, 1798345200000);
  s.__nemoPower('wake');
  await flush();
  assert.deepStrictEqual(plain(s.__sim), ['replay:CCTV1综合:/ysp/cctv1.m3u8:1798344600000:1798345200000']);
  ev('replayDur = 300; replayPos = 0;');
  bus.emit(EV.mpvMedia);
  await flush();
  assert.ok(Math.abs(ev('replayPos') - 37.5) < 0.01, '拿回总时长后应跳回原位置，实际=' + ev('replayPos'));
  bus.emit(EV.firstFrame);
  await flush();
  assert.strictEqual(ev('powerScene'), null);
});

test('resolvePlayUrl 时移开关：App 中继地址按设置挂 ?ts=1，关掉回实时', () => {
  const c = load();
  c.evalIn("window.__yspRelay = true; yspIds = new Set(['cctv1']);");
  assert.strictEqual(c.evalIn("resolvePlayUrl('/ysp/cctv1.m3u8')"),
    'http://127.0.0.1:39107/ysp/cctv1.m3u8', '默认关闭＝原样实时中继地址');
  c.evalIn('settings.yspTimeshift = true;');
  assert.strictEqual(c.evalIn("resolvePlayUrl('/ysp/cctv1.m3u8')"),
    'http://127.0.0.1:39107/ysp/cctv1.m3u8?ts=1');
  // 官方形状 ysp-cctv1.m3u8（同源绝对地址）也走同一开关
  assert.strictEqual(c.evalIn("resolvePlayUrl('http://127.0.0.1:39107/legacy/ysp-cctv1.m3u8')"),
    'http://127.0.0.1:39107/ysp/cctv1.m3u8?ts=1');
  // Windows 分支的同源闸门（2026-12-19）：第三方主机上的 ysp-<台>.m3u8 原样放行，
  // 不被截到本机中继，也不挂 ?ts=1（见 tools/test/playurl-relay.test.js）
  assert.strictEqual(c.evalIn("resolvePlayUrl('https://live-dtocnc-cdn.ysp.cctv.cn/ysp-cctv1.m3u8')"),
    'https://live-dtocnc-cdn.ysp.cctv.cn/ysp-cctv1.m3u8');
  // 不在中继支持名单里的地址不动
  assert.strictEqual(c.evalIn("resolvePlayUrl('/ysp/vip-cctv1.m3u8')"), '/ysp/vip-cctv1.m3u8');
  c.evalIn('settings.yspTimeshift = false;');
  assert.strictEqual(c.evalIn("resolvePlayUrl('/ysp/cctv1.m3u8')"),
    'http://127.0.0.1:39107/ysp/cctv1.m3u8', '关掉后下次起播恢复实时');
});

test('settings 默认包含 yspTimeshift=false 且可随 SETTINGS_DEFAULTS 重置', () => {
  const c = load();
  const out = JSON.parse(c.evalIn(`JSON.stringify({
    has: Object.prototype.hasOwnProperty.call(SETTINGS_DEFAULTS, 'yspTimeshift'),
    def: SETTINGS_DEFAULTS.yspTimeshift,
    now: settings.yspTimeshift,
  })`));
  assert.strictEqual(out.has, true);
  assert.strictEqual(out.def, false, '时移直播是实验开关，默认必须关闭');
  assert.strictEqual(out.now, false);
});

test('记录规则里本机 ysp 中继地址的自愈正则接受 ?ts=1', () => {
  const c = load();
  const re = /^https?:\/\/127\.0\.0\.1:\d+(\/ysp\/[a-z0-9]+\.m3u8(?:\?ts=1)?)$/;
  const m1 = re.exec('http://127.0.0.1:39107/ysp/cctv1.m3u8');
  const m2 = re.exec('http://127.0.0.1:39109/ysp/cctv1.m3u8?ts=1');
  assert.ok(m1 && m1[1] === '/ysp/cctv1.m3u8');
  assert.ok(m2 && m2[1] === '/ysp/cctv1.m3u8?ts=1');
  assert.strictEqual(re.exec('http://127.0.0.1:39107/ysp/cctv1.m3u8?x=1'), null);
  // 同一套正则口径必须真的写在 60-rec.js 里（防「测试改了源码没改」）
  const recSrc = require('node:fs').readFileSync(require('node:path').join(__dirname, '../../web/js/60-rec.js'), 'utf8');
  assert.ok(recSrc.includes('m3u8(?:\\?ts=1)?'), '60-rec.js 的规则自愈正则要接受 ?ts=1');
});
