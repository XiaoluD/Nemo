'use strict';
/* AI 支持标记（判据在 03-bridge 的 capOn，这里只取名；调用时才判定见 aiSupport()） */
const AI_CFG_KEY = STORE_KEYS.aiCfg;
const AI_CHAT_KEY = STORE_KEYS.aiChat;
function aiSupport() { return capOn('ai'); }
/* ---------- AI 节目管家（App 内；对话式推荐 + 一句话建录制任务） ----------
 * 请求由原生 ai 桥代理（绕 CORS，OpenAI 兼容 /chat/completions）。
 * 协议：模型用 <<REC>>{json}<<END>> 标记要录的节目，前端解析成任务按钮。 */

/* 主流服务商预设（2026-12-01）：全走 OpenAI 兼容 /chat/completions，
 * 地址必须带版本段（DeepSeek 的 /anthropic 是 Claude 兼容端点，拼
 * /chat/completions 会 404 —— 用户已实测踩坑） */
const AI_PRESETS = [
  { id: 'deepseek', name: 'DeepSeek', url: 'https://api.deepseek.com/v1', model: 'deepseek-chat' },
  { id: 'qwen', name: '通义千问', url: 'https://dashscope.aliyuncs.com/compatible-mode/v1', model: 'qwen-plus' },
  { id: 'kimi', name: 'Kimi', url: 'https://api.moonshot.cn/v1', model: 'moonshot-v1-8k' },
  { id: 'glm', name: '智谱GLM', url: 'https://open.bigmodel.cn/api/paas/v4', model: 'glm-4.7-flash' },
  { id: 'openai', name: 'OpenAI', url: 'https://api.openai.com/v1', model: 'gpt-4o-mini' },
  { id: 'custom', name: '自定义', url: '', model: '' },
];

function loadAiCfg() {
  return store.json(AI_CFG_KEY, {});
}
function saveAiCfg(cfg) {
  store.setJson(AI_CFG_KEY, cfg);
}

/* 上下文里最多给多少个台。原来是写死在 push 里的 30，实测聚合清单 61 个台，
 * 后半截对模型完全不可见 —— 用户问「XX 台今晚有什么」，它只能答「节目表里没有」。 */
const AI_CTX_MAX = 60;

/* 节目表里的「哪天」。原来只给 HH:MM，跨零点的节目对模型是不透明的：
 * 「今晚 01:30 那场」到底是今天还是明天，它只能猜 —— 一旦猜错，预约就落在 24 小时之外。
 * 今天不加前缀（最常见、最省 token），跨日才标「明天 / M/D」。 */
function aiDayTag(ts, now) {
  const dayOf = (t) => Math.floor(new Date(t).setHours(0, 0, 0, 0) / 86400000);
  const d = dayOf(ts) - dayOf(now);
  if (d === 0) return '';
  if (d === 1) return '明天 ';
  if (d === -1) return '昨天 ';
  const t = new Date(ts);
  return (t.getMonth() + 1) + '/' + t.getDate() + ' ';
}

/* 一段节目：`[明天 ]HH:MM-[次日]HH:MM 片名`。
 * 结束时间跨日要单独标「次日」，否则「23:00-01:30」看起来像倒退。 */
function aiProgLine(p, now) {
  const sameDay = new Date(p.start).setHours(0, 0, 0, 0) === new Date(p.stop).setHours(0, 0, 0, 0);
  return aiDayTag(p.start, now) + hm(p.start) + '-' + (sameDay ? '' : '次日') +
    hm(p.stop) + ' ' + (p.title || '?');
}

/* 给模型的节目上下文：按**相关性**挑台（用户点名 > 收藏 > 当前台 > 其余），
 * 不再「砍前 N 个」；未来 12 小时节目表，每行带可录地址（AI 原样回传即可建任务）。
 * query 是用户这句话 —— 没有它就无法判断「用户点的是哪个台」。 */
async function buildAIContext(query) {
  const now = Date.now();
  const horizon = now + 12 * 3600 * 1000;
  let epg = null;
  try { epg = await loadEpg(); } catch (e) {}
  const cur = state.current;
  const curKey = cur ? normName(cur.name) : '';
  const favKeys = new Set(state.favs.map((k) => normName(k.split('::').pop())));
  const q = normName(query || '');
  // 频道名要 ≥2 字才参与「点名」匹配：单字名会让任何一句话都误命中，
  // 把真正相关的那几台挤出上下文（比截断更糟——错的台占位，对的台看不见）。
  const named = (k) => k.length >= 2 && q.includes(k);
  const score = (c) => {
    const k = normName(c.name);
    let s = 0;
    if (k && k === curKey) s += 100;
    if (k && named(k)) s += 60;
    if (k && favKeys.has(k)) s += 40;
    if (c.cat && q && q.includes(normName(c.cat))) s += 8;   // 点名了分组（「体育台」）
    return s;
  };
  // 同分保持清单原序；取前 N 后**排回原序**，让模型看到的顺序和界面上一致
  const ranked = state.aggregated
    .map((c, i) => ({ c, i, s: score(c) }))
    .sort((a, b) => (b.s - a.s) || (a.i - b.i))
    .slice(0, AI_CTX_MAX)
    .sort((a, b) => a.i - b.i);
  const seen = new Set();
  const chans = [];
  for (const { c } of ranked) {
    const k = normName(c.name);
    if (!k || seen.has(k)) continue;
    seen.add(k); chans.push(c);
  }
  // 正在看的台可能不在 aggregated 里（源刚刷新/条目被过滤）——补在最前面，
  // 否则「把现在这个台录下来」这类指代就没有落点
  if (cur && curKey && !seen.has(curKey)) chans.unshift(cur);
  const lines = [];
  for (const c of chans) {
    const key = epgKey(c.tvgId, c.name);
    const list = epg ? (epg.map.get(key) || epg.map.get(normName(c.name)) || []) : [];
    const progs = list.filter((p) => p.stop > now && p.start < horizon);
    // 聚合条目没有 .url，必须走 chanPlayUrl 从 items[].ch 取（直接 c.url 曾全为 undefined，
    // 导致 AI 以为所有频道都「录不了」）
    const url = chanPlayUrl(c);
    const head = c.name + ' [url=' + url + ']';
    if (!progs.length) { lines.push(head + ': 节目表暂无'); continue; }
    lines.push(head + ': ' + progs.map((p) => aiProgLine(p, now)).join('、'));
  }
  return '当前时间：' + new Date().toLocaleString('zh-CN') +
    '。用户正在看：' + (cur ? cur.name : '无') +
    '。本清单共 ' + state.aggregated.length + ' 个频道，下面列出与本次提问最相关的 ' +
    chans.length + ' 个（当前台 / 用户点名的 / 收藏的优先）及未来 12 小时节目表' +
    '（url 为录制用地址，为空 = 该频道当前线路不支持录制，但预约播放不受影响）：\n' + lines.join('\n');
}

function aiChatRender(msgs) {
  $('aiMsgs').innerHTML = msgs.map((m, mi) => {
    if (m.role === 'user') return '<div class="ai-msg user">' + escapeHtml(m.text) + '</div>';
    // 助手消息：<<REC>>/<<BOOK>>/<<PLAY>> 块解析成按钮，其余按纯文本显示
    const recs = m.recs || [];
    const books = m.books || [];
    const plays = m.plays || [];
    const plain = (m.text || '')
      .replace(/<<REC>>[\s\S]*?<<END>>/g, '')
      .replace(/<<BOOK>>[\s\S]*?<<END>>/g, '')
      .replace(/<<PLAY>>[\s\S]*?<<END>>/g, '');
    let html = '<div class="ai-msg bot">' + escapeHtml(plain.trim()).replace(/\n/g, '<br>') + '</div>';
    if (recs.length) {
      html += recs.map((r, ri) =>
        '<button class="ai-rec-btn" data-mi="' + mi + '" data-ri="' + ri + '">⏺ 创建录制：' + escapeHtml(r.title || r.channel) +
        (r.time ? '（' + escapeHtml(r.time) + '）' : '') + '</button>').join('');
    }
    if (books.length) {
      html += books.map((b, bi) =>
        '<button class="ai-rec-btn book" data-mi="' + mi + '" data-bi="' + bi + '">⏰ 创建预约：' + escapeHtml(b.title || b.channel) +
        (b.time ? '（' + escapeHtml(b.date || '') + ' ' + escapeHtml(b.time) + (b.days && b.days !== 'once' ? ' · ' + escapeHtml(b.days) : '') + '）' : '') + '</button>').join('');
    }
    // 切台按钮放在最后：它改的是「现在看什么」，比建任务更即时，不该被任务按钮压下去
    if (plays.length) {
      html += plays.map((p, pi) =>
        '<button class="ai-rec-btn play" data-mi="' + mi + '" data-pi="' + pi + '">' +
        icon('play', 13) + ' 切到 ' + escapeHtml(p.channel) + '</button>').join('');
    }
    // 坏指令块留痕（复用「思考中…」那档 dim 样式，不新造视觉）：
    // 模型偶尔把块写坏，吞掉它等于让用户以为「这功能根本不存在」
    if (m.bad) {
      html += '<div class="ai-msg bot dim">有 ' + m.bad + ' 条指令格式不对，没能变成按钮 —— 可以再问一次</div>';
    }
    // 方案 B 校验丢弃的指令：逐条说明原因（不静默吞掉，也不变成按钮）
    (m.notes || []).forEach((n) => {
      html += '<div class="ai-msg bot dim gap-note">' + escapeHtml(n) + '</div>';
    });
    return html;
  }).join('');
  $('aiMsgs').querySelectorAll('.ai-rec-btn').forEach((el) => {
    el.addEventListener('click', async () => {
      const msg = aiMsgs[+el.dataset.mi] || {};
      el.disabled = true;
      // 切台按钮：复用「预约到点切台」那条已验证的路径（62-book.js 的 bookPlay 同构），
      // 不新造链路——playChannel 内部会广播 channel:changed，界面层（高亮/节目单/角标）自己重画。
      if (el.dataset.pi !== undefined) {
        const p = (msg.plays || [])[+el.dataset.pi] || {};
        const a = state.aggregated.find((x) => normName(x.name) === normName(p.channel));
        if (!a || !a.items.length) {
          el.disabled = false;
          toast('频道不在当前清单里：' + (p.channel || ''));
          return;
        }
        hideAllDrawers();
        playChannel(a.items[0].ch, null, false);
        el.innerHTML = icon('check', 13) + ' 已切到 ' + escapeHtml(p.channel);
        return;
      }
      // 预约按钮：date+time+days 组装成 nemo-book-list 条目（与手动添加同构）
      if (el.dataset.bi !== undefined) {
        const b = (msg.books || [])[+el.dataset.bi] || {};
        const days = ['all', 'weekday', 'weekend'].includes(b.days) ? b.days : 'once';
        const timeHM = /^\d{1,2}:\d{2}$/.test(b.time || '') ? b.time : '20:00';
        let startTs = Date.now();
        if (typeof b.startTs === 'number' && Number.isFinite(b.startTs)) {
          startTs = b.startTs;          // 方案 B 校验过的指令带精确开播毫秒
        } else if (/^\d{4}-\d{2}-\d{2}$/.test(b.date || '')) {
          const d = new Date(b.date + 'T' + timeHM.padStart(5, '0') + ':00');
          if (!isNaN(d)) startTs = d.getTime();
        } else {
          const [hh, mm] = timeHM.split(':').map(Number);
          const d = new Date(); d.setHours(hh || 0, mm || 0, 0, 0);
          startTs = d.getTime();
        }
        // 一次性预约不收过去时间：模型常把「今晚」算成已经过去的点，建出来就是一条
        // 永不触发、还占着甘特图的任务。重复预约（每天/工作日）不看这个——它按 timeHM 每天触发。
        if (days === 'once' && startTs < Date.now() - 60 * 1000) {
          el.innerHTML = icon('close', 13) + ' 时间已过，未创建';
          toast('这个时间已经过去了：' + ((b.date || '') + ' ' + timeHM).trim());
          return;
        }
        const list = loadBook();
        const entry = {
          id: 'b' + Date.now() + Math.random().toString(36).slice(2, 6),
          seq: ++BOOK_SEQ,
          channel: b.channel || '', tvgId: '',
          title: b.title || (b.channel || '预约') + ' ' + hm(startTs),
          startTs, stopTs: startTs + Math.max(5, +b.durMin || 30) * 60000,
          created: Date.now(), days, timeHM,
        };
        list.push(entry);
        saveBook(list, { source: 'guide-ai', act: 'add' });
        el.innerHTML = icon('check', 13) + ' 已创建预约任务';
        renderBookList();
        updateRecBadge();
        toast('已创建预约：' + entry.title + '（' + entry.channel + ' ' + (days === 'once' ? dayLabel(startTs) + ' ' : REC_DAYS_LABEL[days] + ' ') + timeHM + '）');
        return;
      }
      const rec = (msg.recs || [])[+el.dataset.ri] || {};
      const [, err] = await recCreate(rec.url, rec.channel || '录制', rec.title || rec.channel,
        rec.startAt || Date.now(), rec.durMin ? rec.durMin * 60000 : 0);
      if (err) { el.disabled = false; toast('创建失败：' + err); return; }
      el.innerHTML = icon('check', 13) + ' 已创建录制任务';
      updateRecBadge();
    });
  });
  $('aiMsgs').scrollTop = $('aiMsgs').scrollHeight;
}

/* 会话态：文本 + REC 块都挂在 aiMsgs 各消息上，渲染和按钮引用同一份数据 */
let aiMsgs = [];
let aiBusy = false;
/* 上一次问的话：失败时「重试」要能原样再发一次（localStorage 存 60 条，但喂给模型的
 * 只有 AI_HIST_MAX 条 —— 存是给人翻的，喂是给模型续上下文的，两者目的不同别混用）。 */
let aiLastText = '';
const AI_HIST_MAX = 20;

/* AI 会话持久化（2026-12-01 用户要求）：重启 App 后二次打开抽屉仍能看到历史。
 * 存 localStorage，保留最近 60 条；恢复的「创建录制」按钮仍可用（rec.url 存在消息里）。 */
function saveAiChat() {
  store.setJson(AI_CHAT_KEY, aiMsgs.slice(-60));
}
function loadAiChat() {
  try {
    const a = store.json(AI_CHAT_KEY, []);
    return Array.isArray(a) ? a : [];
  } catch (e) { return []; }
}

/* ---------- 会话渲染适配器（70 只定义契约；87 在挂载 AI 常驻栏时把 aiAdapter 指过去） ----------
 * aiOpenHook：工作区入口（88 顶层赋值）—— #aiBtn / 菜单 'ai' 走 openAiDrawer，后者在
 *   guideAI 打开时委托给它；guideAI=false 时 openAiDrawer 仍是旧抽屉（回退开关）。 */
let aiOpenHook = null;
let aiAdapter = null;
const aiLegacyUi = {
  render() { aiChatRender(aiMsgs); },
  setHint(html) { const h = $('aiHint'); if (h) h.innerHTML = html == null ? '' : String(html); },
  setSendDisabled(b) { const s = $('aiSend'); if (s) s.disabled = !!b; },
  clearInput() { const i = $('aiInput'); if (i) i.value = ''; },
  restoreInput(v) { const i = $('aiInput'); if (i && !i.value) i.value = v; },
  focusInput() { const i = $('aiInput'); if (i && i.focus) i.focus(); },
  msgsEl() { return $('aiMsgs'); },
  scrollBottom() { const m = $('aiMsgs'); if (m) m.scrollTop = m.scrollHeight; },
};
function aiUi() { return (settings.guideAI && aiAdapter) ? aiAdapter : aiLegacyUi; }

/* 系统提示词（方案 A 全文；方案 B 的 S3 在它后面追加候选与硬约束） */
const AI_SYS_BASE = '你是 IPTV 应用的「AI 节目管家」。根据节目表回答用户问题、推荐节目。' +
  '介绍节目时：节目表里的信息（频道/时间/片名）必须与给出的节目表一致；' +
  '剧情、演员等背景知识可以用你自己的知识补充，但没把握就明说「我不确定」，绝不编造。' +
  '节目表里没有的深度资料（剧情简介等），如实说明拿不到，再用自己的知识尽力介绍。\n' +
  '你有三种任务能力，按用户意图选用：\n' +
  '① 录制（用户说录/录制/记下来，想存成视频文件）：输出录制指令，格式严格为：\n' +
  '<<REC>>{"channel":"频道名","title":"节目名","url":"上面给的url原样","startAt":毫秒时间戳,"durMin":分钟数,"time":"HH:MM"}<<END>>\n' +
  '录制规则：startAt = 节目开播时间减 2 分钟；durMin = 节目时长加 4 分钟；录制指令只基于节目表给出的 url；' +
  'url 为空的频道不支持录制——此时若用户主要是想看该节目，改建议预约播放。\n' +
  '② 预约播放（用户说预约/预约任务/到点自动切台/想看，不想存文件）：输出预约指令，格式严格为：\n' +
  '<<BOOK>>{"channel":"频道名","title":"节目名","date":"YYYY-MM-DD","time":"HH:MM","durMin":分钟数,"days":"once或all或weekday或weekend"}<<END>>\n' +
  '预约规则：date 用当前时间推算（今天=今天的日期）；days 缺省 once（每天/工作日/周末用 all/weekday/weekend）；' +
  'durMin = 节目时长（拿不准就 30）；预约不需要 url，任何频道都能约。\n' +
  '③ 立即切台（用户说切到/换到/放到/打开/现在就看 XX 台 —— 要的是**马上**看到，不是定时）：输出切台指令，格式严格为：\n' +
  '<<PLAY>>{"channel":"频道名"}<<END>>\n' +
  '切台规则：channel 必须是频道清单里**原样存在**的名字（不要改写、不要补「高清/HD」后缀、不要造名字）；' +
  '名字对不上任何一个频道时不要猜，先反问用户是哪一台。切台不需要节目在播，也不需要 url。\n' +
  '硬约束（三种指令共用，违反即为欺骗用户）：**只有真的输出了对应指令块，才可以声称「已切到 / 已创建」**。' +
  '没有输出指令就绝对不能说你已经执行了，必须如实说做不到，并给替代方案（例如「我没法直接切台，要我帮你约到点自动切吗」）。\n' +
  '三种指令都只基于节目表/频道清单里真实存在的内容，不编造；同一类任务可一次输出多条指令块。\n' +
  '回复用简体中文，简洁口语。';

/* 单次对话请求：返回模型正文（content / reasoning_content 兜底）；失败一律抛 Error */
async function aiCallChat(cfg, sysText, history, timeoutMs) {
  const payload = {
    model: cfg.model,
    messages: [
      { role: 'system', content: sysText },
      ...(history || []).map((m) => ({ role: m.role === 'assistant' ? 'assistant' : 'user', content: m.text })),
    ],
    temperature: 0.5,
  };
  // 60s：非流式对话里推理模型（GLM/DeepSeek-R1 一类）首包常常 20~40s，
  // 沿用默认 30s 会把「正常但慢」误判成超时；超过 60s 基本可判定链路已断。
  const r = await recCall('ai', { url: cfg.url, apiKey: cfg.key || '', payload }, timeoutMs || 60000);
  if (!r) throw new Error('原生桥无响应');
  if (r.__error) throw new Error(r.__error);
  let content = '';
  let apiMsg = '';
  try {
    const j = JSON.parse(r.text);
    if (j && j.error && !(j.choices && j.choices.length)) apiMsg = j.error.message || '接口报错';
    content = (j.choices && j.choices[0] && j.choices[0].message &&
      (j.choices[0].message.content || j.choices[0].message.reasoning_content)) || '';
  } catch (e) {
    if (r.text && r.text.trim().startsWith('{')) throw new Error('响应解析失败');
    content = r.text || '';
  }
  if (!content && apiMsg) throw new Error(apiMsg);
  if (!content) throw new Error('模型返回为空');
  return content;
}

/* 指令块解析：kind ∈ rec/book/play。
   ctx.validate=true（方案 B）→ 逐条走 74 的 gaiValidateCmd，校验不过的进 notes（说明原因）不成按钮；
   ctx 为空（方案 A 旧行为）→ 只做最小字段检查，宽进。 */
function aiParseBlocks(content, ctx) {
  let bad = 0;
  const recs = [], books = [], plays = [], notes = [];
  const addNote = (t) => { if (t && notes.indexOf(t) < 0) notes.push(t); };
  const take = (kind, re, out) => {
    let m;
    re.lastIndex = 0;
    while ((m = re.exec(content))) {
      let raw;
      try { raw = JSON.parse(m[1].trim()); } catch (e) { bad++; continue; }
      if (!raw || typeof raw !== 'object') { bad++; continue; }
      if (ctx && ctx.validate && typeof gaiValidateCmd === 'function') {
        const v = gaiValidateCmd(raw, kind, ctx);
        if (v && v.ok) out.push(v.cmd);
        else addNote((v && v.reason) || '这条指令格式不完整，没有创建');
        continue;
      }
      if (kind === 'rec' && !raw.url) { bad++; continue; }
      if ((kind === 'book' || kind === 'play') && !raw.channel) { bad++; continue; }
      out.push(raw);
    }
  };
  take('rec', /<<REC>>([\s\S]*?)<<END>>/g, recs);
  take('book', /<<BOOK>>([\s\S]*?)<<END>>/g, books);
  take('play', /<<PLAY>>([\s\S]*?)<<END>>/g, plays);
  return { recs, books, plays, bad, notes };
}

/* 全量 EPG 行（73 gaiRecall 的输入形态）：聚合频道各取默认线路的节目表 */
function aiEpgRows() {
  const rows = [];
  for (const a of state.aggregated) {
    const pick = pickDefaultItem(a);
    const list = epgListFor(pick.ch);
    rows.push({ chId: normName(a.name), chName: a.name, cat: a.cat || '其他', list: list || [] });
  }
  return rows;
}

/* S3 候选行：序号|频道|起止|片名|url（url = 频道当前线路，空 = 不支持录制）。
 * 最后一列 url 是给模型判断「能不能录」的；落库地址由 74 校验时按频道清单重新取，
 * 不采信模型回传的 url。曾只有前四段：模型要么不填 url 被判「格式不完整」，要么自己编。 */
function aiCandLines(cands, meta) {
  const urlOf = new Map();
  for (const m of meta || []) {
    if (m && m.name) urlOf.set(normName(m.name), typeof m.url === 'string' ? m.url : '');
  }
  return (cands || []).map((c) => (c.i + 1) + '|' + c.chName + '|' + hm(c.start) + '-' + hm(c.stop) + '|' +
    c.title + '|' + (urlOf.get(normName(c.chName)) || '')).join('\n');
}

/* 方案 B 管线：S1 解析意图 → S2 本机全量 EPG 召回（≤12）→ S3 候选内精排 + 校验。
   返回 null = S1 不可用/解析失败 → 调用方回落方案 A；
   返回 { direct } = 候选为 0，直接把说明当回复（不调 S3，不写库）；
   S3 请求本身的失败照常抛出（超时文案 + 不写入 + 历史保留该轮用户消息）。 */
async function aiPlanB(cfg, text, history, now) {
  if (typeof gaiIntentPrompt !== 'function' || typeof gaiParseIntent !== 'function' ||
      typeof gaiRecall !== 'function' || typeof gaiS3Prompt !== 'function') return null;
  const meta = state.aggregated.map((a) =>
    ({ name: a.name, cat: a.cat || '其他', key: normName(a.name), url: chanPlayUrl(a) }));
  let s1raw = '';
  try {
    s1raw = await aiCallChat(cfg, gaiIntentPrompt(meta, text, now), [], 20000);
  } catch (e) { return null; }
  const intent = gaiParseIntent(s1raw, meta);
  if (!intent) return null;
  const rows = aiEpgRows();
  const cands = gaiRecall(intent, rows, now, { limit: 12 }) || [];
  if (!cands.length) return { direct: '没有找到符合条件的节目，换个说法或放宽时间试试' };
  const lines = aiCandLines(cands, meta);
  const s3sys = AI_SYS_BASE + '\n\n' + gaiS3Prompt(intent, lines, now);
  const raw = await aiCallChat(cfg, s3sys, history);
  const p = aiParseBlocks(raw, { rows, now: Date.now(), existing: loadBook(), channels: meta, validate: true });
  return { content: raw, recs: p.recs, books: p.books, plays: p.plays, bad: p.bad, notes: p.notes };
}

async function aiSendFlow(text) {
  const cfg = loadAiCfg();
  const ui = aiUi();
  if (!cfg.url || !cfg.model) {
    ui.setHint('请先在 设置 → AI 管家 里填写接口地址和模型名');
    return;
  }
  if (aiBusy || !text || !text.trim()) return;
  const rawText = text;
  aiBusy = true;
  aiLastText = rawText.trim();
  ui.setHint('');
  aiMsgs.push({ role: 'user', text: aiLastText });
  saveAiChat();
  ui.render();
  ui.setSendDisabled(true);
  ui.clearInput();
  const t0 = Date.now();
  const thinking = document.createElement('div');
  thinking.className = 'ai-msg bot dim';
  thinking.textContent = '思考中…';
  const box = ui.msgsEl();
  if (box && box.appendChild) box.appendChild(thinking);
  // 秒表：没有它，慢和卡死长得一模一样。中间这几十秒用户只能靠猜。
  const spin = setInterval(() => {
    thinking.textContent = '思考中… ' + ((Date.now() - t0) / 1000).toFixed(1) + 's';
  }, 200);
  ui.scrollBottom();

  try {
    // aiCallChat 读 m.text 组装 messages（历史项形状与 aiMsgs 一致，别在这里换成 content）
    const history = aiMsgs.slice(-AI_HIST_MAX).map((m) => ({ role: m.role === 'assistant' ? 'assistant' : 'user', text: m.text }));
    let msg = null;
    if (settings.guideAI) {
      const plan = await aiPlanB(cfg, rawText, history, Date.now());
      if (plan && plan.direct) {
        msg = { role: 'assistant', text: plan.direct, recs: [], books: [], plays: [], bad: 0, notes: [] };
      } else if (plan) {
        msg = { role: 'assistant', text: plan.content, recs: plan.recs, books: plan.books, plays: plan.plays, bad: plan.bad, notes: plan.notes };
      }
    }
    if (!msg) {
      // 方案 A（回落）：一次性给未来 12h 节目表上下文，宽进解析（旧行为）
      const context = await buildAIContext(rawText);
      const content = await aiCallChat(cfg, AI_SYS_BASE + '\n\n' + context, history, 60000);
      const p = aiParseBlocks(content, null);
      msg = { role: 'assistant', text: content, recs: p.recs, books: p.books, plays: p.plays, bad: p.bad, notes: [] };
    }
    if (thinking.remove) thinking.remove();
    aiMsgs.push(msg);
    saveAiChat();
    ui.render();
    // 耗时写状态行而不是塞进气泡：气泡里多一行会给每条回复都加高度，聊天窗能看的条数变少
    ui.setHint('用时 ' + ((Date.now() - t0) / 1000).toFixed(1) + 's · ' + cfg.model);
  } catch (e) {
    if (thinking.remove) thinking.remove();
    // 礼貌报错：原因写状态行、输入内容保留（FR-5.6），不产生任何写入
    ui.restoreInput(rawText);
    ui.setHint('请求失败：' + escapeHtml((e && e.message) || String(e)) +
      '（保留输入，可重试） <button class="ai-rec-btn" data-retry="1" type="button">重试</button>');
  } finally {
    clearInterval(spin);
    aiBusy = false;
    ui.setSendDisabled(false);
  }
}

/* 从接口拉模型列表（GET {base}/models）填进抽屉下拉；失败静默保留手填模型 */
async function loadAiModels(manual) {
  const cfg = loadAiCfg();
  const sel = $('aiModelSel');
  if (!cfg.url) {
    if (manual) toast('先在设置 → AI 管家 填接口地址和 Key');
    sel.innerHTML = '<option value="">模型：未配置</option>';
    return;
  }
  if (manual) toast('正在获取模型列表…');
  const r = await recCall('ai-models', { url: cfg.url, apiKey: cfg.key || '' });
  if (r && !r.__error && Array.isArray(r.models) && r.models.length) {
    const cur = cfg.model || '';
    sel.innerHTML = '<option value="">模型：' + escapeHtml(cur || '未选') + '</option>' +
      r.models.map((m) => '<option value="' + escapeHtml(m) + '"' + (m === cur ? ' selected' : '') + '>' +
        escapeHtml(m) + '</option>').join('');
    if (manual) toast('获取到 ' + r.models.length + ' 个模型');
  } else {
    const detail = r && r.__error ? '：' + r.__error.slice(0, 80) : '';
    sel.innerHTML = '<option value="">模型：' + escapeHtml(cfg.model || '未配置') + '</option>';
    if (manual) toast('获取模型列表失败' + detail);
  }
}

/* AI 入口分发（GUIDE-AI，2026-12-16）：菜单命令 'ai' / ⇧⌘A 走这里
   （侧栏搜索框右侧的 #aiBtn 已按用户 2026-12-16 要求删除）。
   guideAI 开启（默认）→ 88 的 openGuide({ai:true,focus:true})（工作区 + AI 常驻栏）；
   关闭/88 未加载 → 退回下面的旧对话抽屉 openAiDrawer（与 85 的 egEntry 同款分发）。 */
function aiEntry() {
  if (settings.guideAI && typeof aiOpenHook === 'function') { aiOpenHook(); return; }
  openAiDrawer();
}

/* 旧对话抽屉（#aiScrim）：guideAI=false 的回退界面，也是既有冒烟/样式快照直接调用的符号。
   保持单抽屉语义，不在这里做分发（分发在 aiEntry）。 */
function openAiDrawer() {
  try {
    $('aiScrim').hidden = false;
    if (!aiMsgs.length) {
      aiMsgs = loadAiChat();   // 恢复上次会话（含可点击的创建录制按钮）
      if (!aiMsgs.length) {
        aiMsgs.push({ role: 'assistant', text: '我是你的节目管家，直接问我「今晚有什么好看的」或「帮我录 XX 台的 XX」。' });
        saveAiChat();
      }
      aiChatRender(aiMsgs);
    }
    loadAiModels(false);   // 静默刷新模型下拉；失败保留手填模型
  } catch (e) { toast('AI 管家打开失败：' + e.message); }
}
function closeAiDrawer() {
  closeDrawer('aiScrim');
}

function setupAI() {
  if (!aiSupport()) return;
  try {
    $('setAiSection').hidden = false;   // 设置面板露出 AI 配置（此前漏了这行，配置区一直藏着）
    const cfg = loadAiCfg();
    const iu = $('aiUrl'), ik = $('aiKey'), im = $('aiModel');
    iu.value = cfg.url || ''; ik.value = cfg.key || ''; im.value = cfg.model || '';
    const persist = () => saveAiCfg({ url: iu.value.trim(), key: ik.value.trim(), model: im.value.trim() });

    // 侧栏 AI 键已删除（2026-12-16）：AI 入口只剩菜单 / 快捷键 'ai'（cmds.on('ai', aiEntry)）。
    $('aiClose').addEventListener('click', closeAiDrawer);
    $('aiScrim').addEventListener('click', (e) => { if (e.target === $('aiScrim')) closeAiDrawer(); });

    // ---- 设置面板：服务商预设 ----
    const presetBox = $('aiPresets');
    const syncPresets = () => {
      const cfg = loadAiCfg();
      presetBox.querySelectorAll('button').forEach((b) =>
        b.classList.toggle('on', AI_PRESETS.find((p) => p.id === b.dataset.id).url === cfg.url ||
          (b.dataset.id === 'custom' && !AI_PRESETS.some((p) => p.url && p.url === cfg.url))));
    };
    presetBox.innerHTML = AI_PRESETS.map((p) =>
      '<button data-id="' + p.id + '">' + escapeHtml(p.name) + '</button>').join('');
    presetBox.addEventListener('click', (e) => {
      const b = e.target.closest('button');
      if (!b) return;
      const p = AI_PRESETS.find((x) => x.id === b.dataset.id);
      iu.value = p.url; im.value = p.model;
      persist();
      syncPresets();
      toast(p.id === 'custom' ? '已切换为自定义，填入接口地址' : '已填入 ' + p.name + ' 预设，输入 API Key 后点「测试连接」');
    });
    [iu, ik, im].forEach((el) => el.addEventListener('change', () => { persist(); syncPresets(); }));

    // ---- 设置面板：测试连接 / 保存 ----
    $('aiSaveBtn').addEventListener('click', () => { persist(); toast('AI 管家配置已保存'); });
    $('aiTestBtn').addEventListener('click', async () => {
      const st = $('aiTestStatus');
      const url = iu.value.trim(), key = ik.value.trim(), model = im.value.trim();
      if (!url || !model) { st.innerHTML = icon('close', 13) + ' 请先填接口地址和模型名'; st.className = 'ai-test-status bad'; return; }
      persist();
      st.textContent = '测试中…'; st.className = 'ai-test-status';
      const t0 = Date.now();
      const r = await recCall('ai', {
        url, apiKey: key,
        payload: { model, messages: [{ role: 'user', content: '回复OK' }], max_tokens: 8 },
      });
      const ms = Date.now() - t0;
      if (!r) { st.innerHTML = icon('close', 13) + ' 原生桥无响应'; st.className = 'ai-test-status bad'; return; }
      if (r.__error) { st.innerHTML = icon('close', 13) + ' 失败：' + esc(r.__error.slice(0, 160)); st.className = 'ai-test-status bad'; return; }
      let ok = false;
      try {
        const j = JSON.parse(r.text);
        ok = !!(j.choices && j.choices[0] && j.choices[0].message);
        if (!ok && j.error) { st.innerHTML = icon('close', 13) + ' 接口报错：' + esc((j.error.message || '').slice(0, 140)); st.className = 'ai-test-status bad'; return; }
      } catch (e) { ok = false; }
      if (ok) { st.innerHTML = icon('check', 13) + ' 连接成功 · ' + ms + 'ms · ' + esc(model); st.className = 'ai-test-status good'; }
      else { st.innerHTML = icon('close', 13) + ' 响应不是 OpenAI 兼容格式（确认地址是 /v1 而非 /anthropic 等专用端点）'; st.className = 'ai-test-status bad'; }
    });
    syncPresets();

    // ---- 抽屉：模型选择 ----
    $('aiModelRefresh').addEventListener('click', () => loadAiModels(true));
    $('aiClear').addEventListener('click', () => {
      aiMsgs = [];
      store.del(AI_CHAT_KEY);
      aiMsgs.push({ role: 'assistant', text: '已清空会话。直接问我「今晚有什么好看的」或「帮我录 XX 台的 XX」。' });
      saveAiChat();
      aiChatRender(aiMsgs);
    });
    $('aiModelSel').addEventListener('change', () => {
      const v = $('aiModelSel').value;
      if (!v) return;
      const cfg = loadAiCfg();
      saveAiCfg(Object.assign(cfg, { model: v }));
      im.value = v;
      toast('已切换模型：' + v);
    });

    $('aiQuick').addEventListener('click', (e) => {
      const b = e.target.closest('button');
      if (b) aiSendFlow(b.dataset.q);
    });
    const send = () => aiSendFlow($('aiInput').value);
    $('aiSend').addEventListener('click', send);
    // 失败重试：那颗按钮是失败时才内联进状态行的，用事件委托一次绑好，不随重绘丢绑
    $('aiHint').addEventListener('click', (e) => {
      if (e.target.closest('[data-retry]') && aiLastText) aiSendFlow(aiLastText);
    });
    // textarea：Enter 发送，Shift+Enter 换行
    $('aiInput').addEventListener('keydown', (e) => {
      if (e.key === 'Enter' && !e.shiftKey) {
        if (e.isComposing || e.keyCode === 229) return;   // 组字回车不误发
        e.preventDefault();
        send();
      }
    });
    window.__aiBound = true;   // 原生启动自检读这个标记
  } catch (e) {
    toast('AI 管家初始化失败：' + e.message);
    nativeBridge && nativeBridge.postMessage({ action: 'jslog', msg: 'setupAI: ' + e.message });
  }
}

/* ---------- 本模块对外暴露的菜单命令（AI 管家） ---------- */
cmds.on('ai', aiEntry);
