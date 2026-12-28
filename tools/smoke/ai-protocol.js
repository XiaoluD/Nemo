#!/usr/bin/env node
/* AI 管家三类指令协议 + 方案 B 两段式 + 预约三端联动（2026-12-12 新增，2026-12-16 GUIDE-AI 重写）
 *
 * 为什么必须有这个文件：AI 管家的失败**不报错**。
 *   - 模型声称「已经切到 XX 台」而代码里根本没有切台指令 → 界面一片安静，用户以为切了；
 *   - <<PLAY>> 解析出来了但按钮没渲染 → 同上，只有一句「已切过去」；
 *   - 模型把时间/频道编错了仍然写成按钮 → 点下去静默写进预约表（脏预约）；
 *   - 桥不回包 → 输入框永远「思考中…」，aiBusy 卡死，之后每次发送都静默 return。
 * 这些靠人眼盯不出来，只能靠断言把链路走一遍。
 *
 * 做法：addInitScript 在页面脚本**之前**塞假原生桥（__nemoCaps={ai:true} + webkit.messageHandlers.iptv），
 *   按 system prompt 形态区分两次调用：
 *     · S1 意图解析（含「只输出一个 JSON 对象」）→ 回 window.__stubIntent（JSON）
 *     · S3 精排 / 方案 A → 回 window.__stubContent（含三类指令块 + 一条不存在的台）
 *   再注入一份内存 EPG（state.epg = { map }），然后像用户那样点侧栏「节目指南」键打开工作区
 *   （2026-12-16 起侧栏 #aiBtn 已删除）
 *   发一句话、点「切到 X」/「创建预约」，断言切台、预约表、网格角标、分享码、提示气泡全部到位。
 *
 * 用法：node tools/smoke/ai-protocol.js http://127.0.0.1:39107
 */
const { chromium, executablePath } = require('./pw-launch.js');

const BASE = process.argv[2] || 'http://127.0.0.1:39107';
let fail = 0;
const ok = (cond, label, extra) => {
  if (!cond) fail++;
  console.log((cond ? 'OK  ' : 'FAIL') + ' ' + label + (extra !== undefined ? ' — ' + extra : ''));
};

(async () => {
  const browser = await chromium.launch({ executablePath, headless: true, args: ['--no-first-run'] });
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
  const errors = [];
  page.on('pageerror', (e) => errors.push(String(e)));

  await page.addInitScript(() => {
    /* 时钟整体平移到「当天 15:00」（保持流逝）—— 让第 6 节「网格快捷预约」不随运行时段偶发失败。
       原因：注入的「黄金剧场」必须落在 EG 时间窗内且块宽 >120px 才会挂 .eg-ic[data-act="book"]。
       当天 24:00 会把窗截断：EG.winStart = now-10min、EG.winEnd = min(dayEnd, …)，23:30 以后
       整扇窗不足 40 分钟（3px/min → 宽 <120px），网格上任何节目块都不会挂预约图标（2026-12-28
       23:50 实测整扇窗仅 18 分钟、54px，第 6 节「找到另一档节目」直接返回 false 并级联失败）。
       页面内的 Date.now()/new Date() 都读这份平移后的时钟，与注 EPG 的脚本同源。 */
    const RealDate = Date;
    const noonish = new RealDate();
    noonish.setHours(15, 0, 0, 0);
    const SHIFT = noonish.getTime() - RealDate.now();
    class ShiftedDate extends RealDate {
      constructor(...a) {
        if (a.length === 0) super(RealDate.now() + SHIFT);
        else super(...a);
      }
      static now() { return RealDate.now() + SHIFT; }
    }
    window.Date = ShiftedDate;

    window.__nemoCaps = { ai: true };
    window.__bridgeCalls = [];
    window.__stubIntent = '{}';
    window.__stubContent = '';
    window.webkit = {
      messageHandlers: {
        iptv: {
          postMessage(req) {
            window.__bridgeCalls.push(req);
            if (req.action === 'ai-models') return Promise.resolve({ models: ['stub-model'] });
            if (req.action === 'ai') {
              const msgs = (req.payload && req.payload.messages) || [];
              const sys = (msgs[0] && msgs[0].content) || '';
              // S1（72 gaiIntentPrompt）与 S3/方案 A（AI_SYS_BASE 追加段）的区分标记
              const isS1 = /只输出一个 JSON 对象/.test(sys) && !/硬约束/.test(sys);
              const content = isS1 ? window.__stubIntent : window.__stubContent;
              return Promise.resolve({
                text: JSON.stringify({ choices: [{ message: { role: 'assistant', content } }] }),
              });
            }
            return Promise.resolve({ ok: true });
          },
        },
      },
    };
    try {
      localStorage.setItem('nemo-ai-cfg', JSON.stringify({ url: 'http://stub.local/v1', key: 'k', model: 'stub-model' }));
      localStorage.removeItem('nemo-ai-chat');
      localStorage.removeItem('nemo-guide-share');
      localStorage.removeItem('nemo-book-list');
      localStorage.removeItem('nemo-settings');
    } catch (e) {}
  });

  // 断外网：真实 EPG/CDN 回包会把注入的内存 EPG 覆盖掉（不同机器网速不同 → 时好时坏）
  await page.route('**/*', (route) => {
    const u = route.request().url();
    if (u.startsWith(BASE) || u.startsWith('http://127.0.0.1') || u.startsWith('http://localhost')) return route.continue();
    return route.abort();
  });
  await page.goto(BASE + '/', { waitUntil: 'domcontentloaded' });
  await page.waitForFunction(() => document.querySelectorAll('#list .chan').length > 0, null, { timeout: 15000 });

  await page.addScriptTag({ content: 'window.__R = { state, normName, loadBook, pickDefaultItem, epgKey, epgAddresses };' });

  // ---------- 0. 注入内存 EPG（每个频道：一档正在播 + 两档未来黄金剧场） ----------
  const setup = await page.evaluate(() => {
    const R = window.__R;
    const now = Date.now(), min = 60000;
    const liveStart = Math.floor((now - 20 * min) / min) * min;
    /* 「黄金剧场」必须落在当前网格的时间窗内才会建 DOM（85 窗口化：p.start >= winEnd 的块直接不画）。
       今天的窗在当天 24:00 被截断（EG.winEnd = min(dayEnd, …)），原先固定 now+3h 在 21:00 之后就会
       越到次日、块不渲染，「网格 booked 角标 / 三端联动」两条断言随运行时段偶发失败（2026-12-16 21:24 复现）。
       改法：白天仍用 now+60min（够近，不会撞午夜）；距午夜不足 95min 时改用「紧接着的整分钟」，始终留在窗内。 */
    const dayEnd = new Date(now).setHours(24, 0, 0, 0);
    let base = Math.ceil((now + 60 * min) / min) * min;
    if (base >= dayEnd - 95 * min) {
      base = Math.min(Math.ceil((now + 2 * min) / min) * min, dayEnd - min);
      base = Math.floor(base / min) * min;
    }
    const mk = () => {
      const live = { start: liveStart, stop: liveStart + 120 * min, title: '正在播出·测试节目', desc: '' };
      const f1 = { start: base, stop: base + 90 * min, title: '黄金剧场', desc: '' };
      const f2 = { start: base + 180 * min, stop: base + 270 * min, title: '午夜影院', desc: '' };
      return [live, f1, f2];
    };
    const map = new Map();
    R.state.aggregated.forEach((a) => {
      const list = mk();
      const pick = R.pickDefaultItem(a);
      map.set(R.normName(pick.ch.name), list);
      map.set(R.normName(a.name), list);
    });
    R.state.epg = { map, fetchedAt: now, from: R.epgAddresses().join('|') };
    const curName = R.state.current ? R.state.current.name : '';
    const chs = R.state.aggregated;
    const target = chs.find((c) => c.name !== curName) || chs[0];
    const bookCh = chs.find((c) => c.name !== target.name) || target;
    const other = chs.find((c) => c.name !== target.name && c.name !== bookCh.name) || target;
    window.__target = target.name;
    window.__bookCh = bookCh.name;
    window.__P = { base, liveStart };
    const pad = (n) => (n < 10 ? '0' + n : '' + n);
    const d = new Date(base);
    const ymd = d.getFullYear() + '-' + pad(d.getMonth() + 1) + '-' + pad(d.getDate());
    const hm = pad(d.getHours()) + ':' + pad(d.getMinutes());
    window.__stubIntent = JSON.stringify({ action: 'book', channels: [bookCh.name], count: 1, days: 'once' });
    window.__stubContent =
      '好的，这就切过去，并帮你约上黄金剧场。\n' +
      '<<PLAY>>' + JSON.stringify({ channel: target.name }) + '<<END>>\n' +
      '<<BOOK>>' + JSON.stringify({ channel: bookCh.name, date: ymd, time: hm, durMin: 90, days: 'once' }) + '<<END>>\n' +
      '<<REC>>' + JSON.stringify({ channel: other.name, title: '测试录制', url: 'http://stub.local/x.m3u8', startAt: now + 3600000, durMin: 30, time: '20:00' }) + '<<END>>\n' +
      '<<BOOK>>' + JSON.stringify({ channel: '不存在的台', time: '20:00' }) + '<<END>>';
    return {
      total: chs.length, target: target.name, bookCh: bookCh.name, curName,
      aiBtnGone: !document.getElementById('aiBtn'),
      bound: !!window.__aiBound,
    };
  });
  ok(setup.bound === true, 'setupAI 已绑定（__nemoCaps 打开 + 假桥）', 'window.__aiBound=' + setup.bound);
  ok(setup.aiBtnGone === true, '侧栏搜索行 AI 管家键已删除（2026-12-16）');

  // ---------- 1. 侧栏节目指南入口：打开工作区（#guideRoot + AI 常驻栏），不是旧 #aiScrim 抽屉 ----------
  /* 2026-12-16 双轨：侧栏 quick-row 里的 .qbtn[data-guide] 被图标轨入口取代并隐藏，
     用户真正点得到的是图标轨的 #rb-epg（它转发 click 给同一个 .qbtn[data-guide]）。 */
  await page.click('#rb-epg');
  await page.waitForSelector('#guideRoot:not([hidden])', { timeout: 5000 });
  const opened = await page.evaluate(() => {
    const root = document.getElementById('guideRoot');
    const ai = document.getElementById('guideAiCol');
    const input = document.getElementById('gapInput');
    const r = input.getBoundingClientRect();
    return {
      scrimOpen: !document.getElementById('epgGridScrim').hidden,
      legacyDrawerHidden: document.getElementById('aiScrim').hidden,
      aiColW: ai.getBoundingClientRect().width,
      inputH: r.height, inputRows: input.getAttribute('rows'),
      quick: document.querySelectorAll('#gapQuick button').length,
      stat: (document.getElementById('gapStat') || {}).textContent || '',
      focusInInput: document.activeElement === input,
      msgs: document.getElementById('gapMsgs').textContent.trim().length > 0,
      rootW: root.getBoundingClientRect().width,
    };
  });
  ok(opened.scrimOpen === true, '节目指南入口打开工作区（#epgGridScrim 可见）');
  ok(opened.legacyDrawerHidden === true, '旧对话抽屉 #aiScrim 保持隐藏（不再是主入口）');
  ok(opened.aiColW > 250, 'AI 常驻栏可见', '宽 ' + Math.round(opened.aiColW) + 'px');
  ok(opened.inputH >= 120, '输入框 6 行高（≥120px）', Math.round(opened.inputH) + 'px · rows=' + opened.inputRows);
  ok(opened.quick === 3, '快捷短语 3 枚', String(opened.quick));
  ok(opened.stat === '在线', 'AI 状态显示「在线」', opened.stat);
  ok(opened.msgs === true, '空会话有首屏引导气泡');

  // ---------- 2. 发一句话：方案 B 两段调用（S1 意图 JSON → S2 本机召回 → S3 精排） ----------
  await page.fill('#gapInput', '我想约 ' + setup.bookCh + ' 今晚的黄金剧场');
  await page.click('#gapSend');
  await page.waitForSelector('#gapMsgs .ai-rec-btn.play', { timeout: 15000 });

  const rendered = await page.evaluate(() => {
    const box = document.getElementById('gapMsgs');
    const btns = [...box.querySelectorAll('.ai-rec-btn')];
    const calls = window.__bridgeCalls.filter((c) => c.action === 'ai');
    const sysOf = (i) => (((calls[i] || {}).payload || {}).messages || [{}])[0].content || '';
    return {
      play: box.querySelectorAll('.ai-rec-btn.play').length,
      book: box.querySelectorAll('.ai-rec-btn.book').length,
      rec: btns.filter((b) => !b.classList.contains('play') && !b.classList.contains('book')).length,
      playLabel: (box.querySelector('.ai-rec-btn.play') || {}).textContent || '',
      bookLabel: (box.querySelector('.ai-rec-btn.book') || {}).textContent || '',
      notes: [...box.querySelectorAll('.gap-note')].map((n) => n.textContent),
      leaked: /<<(PLAY|BOOK|REC)>>/.test(box.textContent),
      hint: document.getElementById('gapHint').textContent,
      sendDisabled: document.getElementById('gapSend').disabled,
      calls: calls.length,
      s1: sysOf(0), s3: sysOf(1),
      candLine: (sysOf(1).split('\n').find((l) => l.indexOf('|' + window.__bookCh + '|') >= 0) || ''),
      selVisible: !document.getElementById('gapSel').hidden,
    };
  });
  ok(rendered.calls === 2, '方案 B 一次发送 = 两次模型调用（S1 意图 + S3 精排）', 'calls=' + rendered.calls);
  ok(/只输出一个 JSON 对象/.test(rendered.s1) && /可用频道/.test(rendered.s1), 'S1 提示词带频道清单与「只输出 JSON」约束');
  ok(/硬约束/.test(rendered.s3) && rendered.s3.includes('|' + setup.bookCh + '|'), 'S3 提示词含候选行（序号|频道|起止|片名|url）与硬约束');
  ok(/^\d+\|.+\|\d{2}:\d{2}-\d{2}:\d{2}\|.+\|.+$/.test(rendered.candLine),
    'S3 候选行最后一列带频道当前线路 url（录制地址据此取）', rendered.candLine.slice(0, 90));
  ok(rendered.play === 1, '<<PLAY>> 渲染出「切到 X」按钮', 'play=' + rendered.play);
  ok(rendered.book === 1, '校验通过的 <<BOOK>> 渲染出预约按钮', 'book=' + rendered.book);
  ok(rendered.rec === 1, '<<REC>> 渲染出录制按钮', 'rec=' + rendered.rec);
  ok(rendered.playLabel.includes(setup.target), '切台按钮文案带上目标台名', JSON.stringify(rendered.playLabel.trim().slice(0, 40)));
  ok(/黄金剧场/.test(rendered.bookLabel), '预约按钮文案取 EPG 真实片名（不是模型原话）', JSON.stringify(rendered.bookLabel.trim().slice(0, 40)));
  ok(rendered.notes.length === 1 && /找不到频道「不存在的台」/.test(rendered.notes[0]),
    '编造频道的 <<BOOK>> 被校验挡下、以说明气泡展示不成按钮', JSON.stringify(rendered.notes));
  ok(rendered.leaked === false, '指令块没有漏成纯文本（plain 剥干净了）');
  ok(/用时 .*s · stub-model/.test(rendered.hint), '状态行显示耗时与模型名', JSON.stringify(rendered.hint));
  ok(rendered.sendDisabled === false, '本轮结束后发送键已解锁（aiBusy 复位）');
  ok(rendered.selVisible === true, '打开即自动选中首播节目 → AI 栏选中条可见');

  // ---------- 3. 点「切到 X」：state.current 真的变了，工作区收起，按钮禁用落库 ----------
  const before = await page.evaluate(() => (window.__R.state.current || {}).name || '');
  await page.click('#gapMsgs .ai-rec-btn.play');
  const after = await page.waitForFunction((want) => {
    const c = window.__R.state.current;
    return c && c.name === want ? c.name : false;
  }, setup.target, { timeout: 5000 }).then((h) => h.jsonValue()).catch(() => '');
  ok(after === setup.target, '点切台按钮后 state.current 变成目标台', `${before || '(空)'} → ${after || '(没变)'}`);
  const settled = await page.evaluate(() => ({
    scrimHidden: document.getElementById('epgGridScrim').hidden,
    label: (document.querySelector('#gapMsgs .ai-rec-btn.play') || {}).textContent || '',
    disabled: (document.querySelector('#gapMsgs .ai-rec-btn.play') || {}).disabled,
  }));
  ok(settled.scrimHidden === true, '切台后工作区自动收起（hideAllDrawers）', 'hidden=' + settled.scrimHidden);
  ok(/已切到/.test(settled.label), '按钮变成「已切到 X」终态', JSON.stringify(settled.label.trim().slice(0, 30)));
  ok(settled.disabled === true, '已执行的切台按钮禁用（防重复点）');

  // 重开工作区（菜单 / 快捷键 'ai' 入口仍走 aiEntry → openGuide({ai:true,focus:true})）：
  // 历史从 aiMsgs 重画，已执行态保持禁用（不回到可点状态）
  await page.evaluate(() => aiEntry());
  await page.waitForSelector('#guideRoot:not([hidden])', { timeout: 5000 });
  const reopened = await page.evaluate(() => {
    const p = document.querySelector('#gapMsgs .ai-rec-btn.play');
    return {
      exists: !!p, disabled: p && p.disabled, label: p ? p.textContent : '',
      focusInInput: document.activeElement === document.getElementById('gapInput'),
    };
  });
  ok(reopened.exists && reopened.disabled === true && /已切到/.test(reopened.label),
    '重开工作区后已执行按钮仍为禁用终态', `exists=${reopened.exists} disabled=${reopened.disabled}`);
  ok(reopened.focusInInput === true, 'AI 入口（菜单 / 快捷键 ai）重开时焦点落在 AI 输入框');

  // ---------- 4. 点「创建预约」：写库 + 三端联动（网格角标 / 选中条 / 预约表） ----------
  const bookLabelBefore = await page.evaluate(() => {
    const b = document.querySelector('#gapMsgs .ai-rec-btn.book');
    return { disabled: b.disabled, text: b.textContent };
  });
  ok(bookLabelBefore.disabled === false && /创建预约/.test(bookLabelBefore.text), '发送后预约按钮可点', bookLabelBefore.text.slice(0, 30));
  await page.click('#gapMsgs .ai-rec-btn.book');
  await page.waitForSelector('#gbtList .bt-row', { timeout: 5000 });
  const linked = await page.evaluate(() => {
    const R = window.__R;
    const rows = [...document.querySelectorAll('#gbtList .bt-row')];
    const row = rows[0];
    const bk = document.querySelector('#gapMsgs .ai-rec-btn.book');
    const selBlk = document.querySelector('#egGrid .eg-block.selected');
    const selBar = document.getElementById('gapSel');
    return {
      bookLen: R.loadBook().length,
      via: (R.loadBook()[0] || {}).via,
      rows: rows.length,
      rowTitle: row ? row.querySelector('.bt-title').textContent : '',
      rowText: row ? row.textContent.replace(/\s+/g, ' ') : '',
      indent: row ? row.style.marginLeft : '',
      rowSelected: row ? row.classList.contains('selected') : false,
      count: document.getElementById('gbtCount').textContent,
      bkDone: bk.classList.contains('done') && bk.disabled,
      bkLabel: bk.textContent,
      bookedBlocks: document.querySelectorAll('#egGrid .eg-block.booked').length,
      bkBadges: document.querySelectorAll('#egGrid .eg-bk').length,
      selTitle: selBlk ? selBlk.dataset.t : '',
      selBarVisible: !selBar.hidden,
      selBarText: selBar.textContent.replace(/\s+/g, ' '),
      selRowCount: document.querySelectorAll('#gbtList .bt-row.selected').length,
    };
  });
  ok(linked.bookLen === 1 && linked.via === 'ai', '预约写入 loadBook 且标注 via=ai', `n=${linked.bookLen} via=${linked.via}`);
  ok(linked.rows === 1 && linked.rowTitle === '黄金剧场', '预约节目表出现 1 行且标题完整', linked.rowTitle);
  ok(/至 .* · 90 分钟/.test(linked.rowText), '行内显示起止与时长（EPG 真实 90 分钟）', linked.rowText.slice(0, 60));
  ok(linked.indent === '0px', '第 1 行缩进 0px', linked.indent);
  ok(linked.count === '1', '表头计数 = 1', linked.count);
  ok(linked.bkDone === true && /已加入预约/.test(linked.bkLabel), '指令卡变「已加入预约」禁用态', linked.bkLabel.slice(0, 30));
  ok(linked.bookedBlocks >= 1 && linked.bkBadges >= 1, '网格对应块出现 booked 态 + 「约」角标',
    `blocks=${linked.bookedBlocks} badges=${linked.bkBadges}`);
  ok(linked.selTitle === '黄金剧场' && linked.selBarVisible, '网格 / 预约表 / 选中条三端联动到该节目',
    `sel=${linked.selTitle} bar=${linked.selBarVisible}`);
  ok(/《黄金剧场》/.test(linked.selBarText) && /取消预约/.test(linked.selBarText), 'AI 栏选中条显示节目并可取消预约',
    linked.selBarText.slice(0, 50));
  ok(linked.rowSelected === true && linked.selRowCount === 1, '预约表对应行高亮选中');

  // ---------- 5. 分享码：格式、复制、重新生成（旧 Token 立即失效）、说明气泡 ----------
  const share1 = await page.evaluate(() => ({
    id: document.getElementById('gbtShareId').textContent,
    token: document.getElementById('gbtShareToken').textContent,
    stored: JSON.parse(localStorage.getItem('nemo-guide-share') || '{}'),
  }));
  ok(/^MT-[ABCDEFGHJKMNPQRSTUVWXYZ23456789]{4}-[ABCDEFGHJKMNPQRSTUVWXYZ23456789]{4}$/.test(share1.id),
    '分享 ID 格式 MT-XXXX-XXXX（去掉易混字符）', share1.id);
  ok(/^mt_[a-z0-9]{24}$/.test(share1.token), 'Token 格式 mt_ + 24 位小写字母数字', share1.token.slice(0, 12) + '…');
  ok(share1.stored.id === share1.id && share1.stored.token === share1.token && share1.stored.v === 1 && share1.stored.server === null,
    '分享码已落库（nemo-guide-share，v=1，server=null）');

  await page.click('#gbtRegen');
  const share2 = await page.evaluate(() => ({
    id: document.getElementById('gbtShareId').textContent,
    token: document.getElementById('gbtShareToken').textContent,
    stored: JSON.parse(localStorage.getItem('nemo-guide-share') || '{}'),
    toast: (document.getElementById('toast') || {}).textContent || '',
    rotatedAt: JSON.parse(localStorage.getItem('nemo-guide-share') || '{}').rotatedAt,
    createdAt: JSON.parse(localStorage.getItem('nemo-guide-share') || '{}').createdAt,
  }));
  ok(share2.id !== share1.id && share2.token !== share1.token, '重新生成后 ID 与 Token 都变了');
  ok(share2.stored.token === share2.token && /^mt_[a-z0-9]{24}$/.test(share2.token), '新 Token 已落库（旧 Token 立即失效）');
  ok(share2.createdAt === share1.stored.createdAt && typeof share2.rotatedAt === 'number', '轮换保留 createdAt、写入 rotatedAt');
  ok(/已重新生成 ID 与 Token/.test(share2.toast), '重新生成有明确 toast 提示', share2.toast);

  await page.click('#gbtHelpBtn');
  const help = await page.evaluate(() => {
    const h = document.getElementById('gbtHelp');
    return { hidden: h.hidden, text: h.textContent };
  });
  ok(help.hidden === false && /仅在本机生成/.test(help.text) && /尚未上传服务器/.test(help.text),
    '分享说明气泡如实说明「仅本机、未上传」（不暗示可跨设备）');

  await page.click('#gbtIdBtn');
  const copyToast = await page.waitForFunction(() => {
    const t = (document.getElementById('toast') || {}).textContent || '';
    return /分享 ID|复制失败/.test(t) ? t : false;
  }, null, { timeout: 3000 }).then((h) => h.jsonValue()).catch(() => '');
  ok(/已复制 分享 ID|复制失败，请手动选中文本复制/.test(copyToast), '点 ID 触发复制并 toast 反馈', copyToast.slice(0, 30));

  // ---------- 6. 网格快捷预约 → 预约表两行梯次缩进（0 / 18px）；取消与清空回到空态 ----------
  const quickAdded = await page.evaluate(async () => {
    const R = window.__R;
    const first = R.loadBook()[0];
    const ic = [...document.querySelectorAll('#egGrid .eg-ic[data-act="book"]')].find((b) => {
      const blk = b.closest('.eg-block');
      return blk && +blk.dataset.s !== first.startTs;
    });
    if (!ic) return false;
    ic.click();
    await new Promise((r) => setTimeout(r, 250));
    return true;
  });
  ok(quickAdded === true, '找到另一档节目并点网格快捷预约（source=guide-grid）');
  const two = await page.evaluate(() => {
    const rows = [...document.querySelectorAll('#gbtList .bt-row')];
    return {
      n: rows.length,
      indents: rows.map((r) => r.style.marginLeft),
      count: document.getElementById('gbtCount').textContent,
      selBarTitle: (document.querySelector('#gapSel .gs-title') || {}).textContent || '',
    };
  });
  ok(two.n === 2, '预约表 2 行', 'n=' + two.n);
  ok(two.indents[0] === '0px' && two.indents[1] === '18px', '两行按上→下梯次缩进 0px / 18px', two.indents.join(' / '));
  ok(two.count === '2', '表头计数 = 2', two.count);

  // 删除第二行（✕）：回到 1 行
  await page.click('#gbtList .bt-row:nth-child(2) .bt-x');
  await page.waitForFunction(() => document.querySelectorAll('#gbtList .bt-row').length === 1, null, { timeout: 3000 });
  const afterDel = await page.evaluate(() => ({
    n: window.__R.loadBook().length, rows: document.querySelectorAll('#gbtList .bt-row').length,
    toast: (document.getElementById('toast') || {}).textContent || '',
  }));
  ok(afterDel.n === 1 && afterDel.rows === 1 && /已取消预约/.test(afterDel.toast), '行内 ✕ 取消预约（写库 + toast）', afterDel.toast.slice(0, 30));

  // 清空：0 行 + 空态可见 + 网格角标消失 + 指令卡恢复可点
  await page.click('#gbtClear');
  await page.waitForFunction(() => document.querySelectorAll('#gbtList .bt-row').length === 0, null, { timeout: 3000 });
  const cleared = await page.evaluate(() => {
    const bk = document.querySelector('#gapMsgs .ai-rec-btn.book');
    return {
      bookLen: window.__R.loadBook().length,
      count: document.getElementById('gbtCount').textContent,
      emptyShown: !document.getElementById('gbtEmpty').hidden,
      clearDisabled: document.getElementById('gbtClear').disabled,
      bookedBlocks: document.querySelectorAll('#egGrid .eg-block.booked').length,
      bkBadges: document.querySelectorAll('#egGrid .eg-bk').length,
      bkEnabled: bk && !bk.disabled && !bk.classList.contains('done'),
      bkLabel: bk ? bk.textContent : '',
      toast: (document.getElementById('toast') || {}).textContent || '',
    };
  });
  ok(cleared.bookLen === 0 && cleared.count === '0' && cleared.emptyShown === true, '清空后 0 行、空态可见、计数归零');
  ok(cleared.clearDisabled === true, '空表时「清空」按钮禁用');
  ok(cleared.bookedBlocks === 0 && cleared.bkBadges === 0, '清空后网格角标全部消失');
  ok(cleared.bkEnabled && /创建预约/.test(cleared.bkLabel), '清空后指令卡预约按钮恢复可点（派生状态）', cleared.bkLabel.slice(0, 24));
  ok(/已清空预约节目表/.test(cleared.toast), '清空有 toast 反馈');

  // ---------- 7. 系统提示词硬约束（方案 A 回退用的 AI_SYS_BASE 仍在 S3 里） ----------
  const s3 = await page.evaluate(() => {
    const calls = window.__bridgeCalls.filter((c) => c.action === 'ai');
    const sys = (((calls[calls.length - 1] || {}).payload || {}).messages || [{}])[0].content || '';
    return sys;
  });
  ok(/<<PLAY>>/.test(s3) && /三种任务能力/.test(s3) && /只有真的输出了.*指令块/.test(s3),
    'S3 系统提示词保留三类能力声明与「没输出指令不许声称已执行」硬约束');

  ok(errors.length === 0, 'pageerror 为 0', errors.length || '0');
  await browser.close();
  console.log(fail ? 'AI-PROTOCOL: FAIL' : 'AI-PROTOCOL: OK');
  process.exit(fail ? 1 : 0);
})().catch((e) => { console.error('AI-PROTOCOL: FAIL', e); process.exit(1); });
