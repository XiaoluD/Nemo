'use strict';
/* ---------- 源管理界面（设置 → 播放源）（2026-12-08 从 31-sources-ui.js 拆出） ----------
 * 只做 DOM：源列表渲染、启用/停用、自定义源增删改表单、更新按钮、外部播放器入口。
 * 业务全在 30-sources-domain.js，本文件不含任何解析/抓取逻辑。 */

function renderSourceList() {
  const box = $('srcList');
  if (!box) return;
  box.innerHTML = '';

  if (!state.sources.length) {
    const empty = document.createElement('div');
    empty.className = 'src-empty';
    empty.textContent = '还没有任何源。点下面添加一个自定义源，或在 sources.json 里补内置源。';
    box.appendChild(empty);
    return;
  }

  state.sources.forEach((s) => {
    const row = document.createElement('div');
    row.className = 'src-item' + (s.enabled === false ? ' off' : '');

    const main = document.createElement('div');
    main.className = 'src-main';

    const nm = document.createElement('div');
    nm.className = 'src-name';
    nm.appendChild(document.createTextNode(s.name || s.id));
    const tag = document.createElement('span');
    tag.className = 'src-tag' + (s.builtin ? '' : ' custom');
    tag.textContent = s.builtin ? '内置' : '自定义';
    nm.appendChild(tag);
    if (s.default) {
      const d = document.createElement('span');
      d.className = 'src-tag def';
      d.textContent = '默认线路';
      nm.appendChild(d);
    }

    const meta = document.createElement('div');
    meta.className = 'src-meta';
    if (s.enabled === false) {
      meta.textContent = '已停用 · 重新打开后参与聚合';
    } else {
      const n = s.channelCount ? s.channelCount + ' 个频道' : '待加载';
      meta.textContent = n + (s.url ? ' · 支持一键更新' : ' · 仅本地文件');
    }
    main.append(nm, meta);

    const ops = document.createElement('div');
    ops.className = 'src-ops';

    const sw = document.createElement('button');
    sw.className = 'switch';
    sw.setAttribute('role', 'switch');
    sw.setAttribute('aria-checked', String(s.enabled !== false));
    sw.title = s.enabled === false ? '启用这个源' : '停用这个源';
    sw.appendChild(document.createElement('span'));
    sw.addEventListener('click', () => {
      sw.disabled = true;
      toggleSource(s).catch(() => { sw.disabled = false; });
    });
    ops.appendChild(sw);

    if (!s.builtin) {
      const ops2 = document.createElement('div');
      ops2.className = 'src-ops';

      // 编辑：改名 / 换链接。走同一个表单，回填当前值
      const edit = document.createElement('button');
      edit.className = 'src-edit';
      edit.type = 'button';
      edit.textContent = '编辑';
      edit.title = '编辑「' + s.name + '」的名称或链接';
      edit.addEventListener('click', () => {
        if (typeof window.__editSource === 'function') window.__editSource(s);
      });
      ops2.appendChild(edit);

      const del = document.createElement('button');
      del.className = 'src-del';
      del.type = 'button';
      const label = () => { del.innerHTML = icon('close', 12); del.classList.remove('armed'); del.title = '删除这个源'; };
      label();
      del.addEventListener('click', () => {
        if (!del.classList.contains('armed')) {
          // 第一次点：进入待确认态，3 秒内再点一次才真删
          del.classList.add('armed');
          del.textContent = '确认删除';
          del.title = '再点一次删除「' + s.name + '」';
          clearTimeout(del._t);
          del._t = setTimeout(label, 3000);
          return;
        }
        clearTimeout(del._t);
        del.disabled = true;
        removeCustomSource(s).catch(() => { del.disabled = false; label(); });
      });
      ops2.appendChild(del);
      ops.appendChild(ops2);
    }

    row.append(main, ops);
    box.appendChild(row);
  });
}

function bindSourceManager(syncers) {
  const form = $('srcForm');
  const msg = $('srcMsg');
  const nameEl = $('srcName');
  const urlEl = $('srcUrl');
  const submit = $('srcSubmit');
  const toggle = $('srcAddToggle');
  if (!form || !toggle || !submit) return;

  // 编辑态：正在改哪个源。null = 新增模式
  let editing = null;

  const setFormOpen = (open, source) => {
    form.hidden = !open;
    editing = open ? (source || null) : null;
    toggle.textContent = open ? '收起' : '＋ 添加自定义源';
    if (open) {
      msg.textContent = '';
      nameEl.value = source ? source.name : '';
      urlEl.value = source ? source.url : '';
      submit.textContent = source ? '保存' : '添加';
      nameEl.focus();
    } else {
      nameEl.value = '';
      urlEl.value = '';
      submit.textContent = '添加';
    }
  };
  toggle.addEventListener('click', () => setFormOpen(form.hidden));
  $('srcCancel').addEventListener('click', () => setFormOpen(false));
  // 行内的 ✎ 也走这个表单；渲染层通过 window.__editSource 触发
  window.__editSource = (source) => setFormOpen(true, source);

  submit.addEventListener('click', async () => {
    const name = nameEl.value.trim();
    /* 允许省略协议：手输时漏掉 http:// 是最常见的一类。
       默认补 http 而不是 https —— 只开 http 的源站用 https 连会 TLS 握手失败，
       而只开 https 的站点拿到 http 会自动 301，反倒能成。原生侧另有双向回退兜底。 */
    const raw = urlEl.value.trim();
    if (raw && !/^[a-z][a-z0-9+.-]*:\/\//i.test(raw)) {
      urlEl.value = 'http://' + raw.replace(/^\/+/, '');
    }
    const url = urlEl.value.trim();
    if (!name) { msg.textContent = '先给这个源起个名字'; nameEl.focus(); return; }
    // 查重时排除自己：编辑不改链接是合法操作
    if (state.sources.some((s) => s !== editing && s.url === url)) {
      msg.textContent = '这个链接已经加过了';
      return;
    }

    submit.disabled = true;
    msg.textContent = editing && url !== editing.url ? '重新下载清单…' : '下载清单…';
    try {
      if (editing) {
        const { count, urlChanged } = await updateCustomSource(editing, name, url);
        setFormOpen(false);
        toast(urlChanged
          ? '已更新源「' + name + '」：' + count + ' 个频道'
          : '已改名「' + name + '」');
      } else {
        const n = await addCustomSource(name, url);
        setFormOpen(false);
        toast('已添加源「' + name + '」：' + n + ' 个频道');
      }
    } catch (e) {
      // 网页/PWA 最常见的失败是跨域（源站不给 Access-Control-Allow-Origin），
      // 这里把话说清楚，免得以为是链接写错了
      const text = String((e && e.message) || e);
      msg.textContent = (editing ? '保存失败：' : '添加失败：') + text +
        (/Failed to fetch|NetworkError|跨域/i.test(text) ? '（源站不允许跨域，App 内添加不受此限制）' : '');
    }
    submit.disabled = false;
  });

  renderSourceList();
  if (syncers) syncers.push(renderSourceList);
}


/* 一键更新源：只有 app 内、且至少一个源带远程地址时才出现
 *
 * 分工：原生负责下载列表 + 写文件；探活放在这里用 <video> 实测。
 * 原因：App 自己发的 http:// 请求会被 ATS 拦（-1022），而 WebKit 加载 http 媒体流是放行的；
 * 且 video 反映的是真实解码能力，比 HTTP 探活准（FLV 能返回 200 但播不了）。
 */
/* 一键更新源的核心动作（2026-12-23 抽出成全局函数）：
   设置面板的「立即更新」和隐藏 #update 按钮共用同一条链路，进度写进调用方给的
   状态节点 stEl；所以调用方必须传一个**页面上看得见**的元素 —— 之前状态写到
   已删除的 #updStatus（离屏 span），用户点完什么都看不到，还以为没反应。 */
async function runSourceUpdate(remote, stEl) {
  const st = stEl || document.createElement('span');
  if (!remote || !remote.length) { st.textContent = '没有可更新的远程源'; return; }
  const started = Date.now();
  try {
    await (nativeBridge ? runUpdate(remote, st) : runUpdateWeb(remote, st));
    st.textContent += ' · 用时 ' + Math.round((Date.now() - started) / 1000) + ' 秒';
    // 清单文件被覆盖了，聚合结果整份作废——原先走 selectSource 只重读当前源，
    // 而列表早就不看 state.channels 了，结果是「更新成功但界面还是旧频道」
    await refreshAfterSourceChange();
  } catch (e) {
    st.textContent = '更新失败：' + ((e && e.message) || e);
    // 契约 §6：界面文案给用户看，jslog 给排查用——静默失败时这是唯一线索
    try {
      if (nativeBridge) nativeBridge.postMessage({ action: 'jslog', msg: 'runSourceUpdate: ' + ((e && e.message) || e) });
    } catch (_) {}
  }
}

function setupUpdateButton() {
  /* 2026-12-17：行头「频道 + 源更新键 + 状态字」已按用户要求删除（Sidebar.vue）。
     节点不在时给一个离屏 span 兜底，不让桥接/日志链路抛错；可见的进度在设置面板。 */
  const st = $('updStatus') || document.createElement('span');
  // 自建源现在也带 url（服务端精选清单），一并纳入更新范围——原先按 local 排除，
  // 导致「服务端补了 CCTV-5/6，App 里永远看不到」，这是 11-24 那次事故的根因
  // 停用的源不参与：用户点「更新源」是刷新正在用的清单，没必要把 667 条的全量源也拉一遍
  const remote = enabledSources().filter((s) => s.url);

  const run = async (ev) => {
    const btnEl = ev && ev.currentTarget;
    if (btnEl) { btnEl.disabled = true; btnEl.classList.add('spin'); }
    try {
      await runSourceUpdate(remote, st);
    } finally {
      /* finally 而不是每条 return 前各收一次（2026-12-12 十改）：这颗键从页脚搬到
         「频道」行头后只剩图标，转圈成了唯一的「我点到了」反馈 —— 漏收一次的后果
         是图标永远在转，比没有转圈更糟。 */
      if (btnEl) { btnEl.disabled = false; btnEl.classList.remove('spin'); }
    }
  };

  // macOS App：设置面板触发用的隐藏按钮（原生桥 download/save 链路）
  const btn = $('update');
  if (nativeBridge && remote.length) btn.addEventListener('click', run);

  // 侧栏里的「更新源」键已删（2026-12-17）；存在才绑（设置面板的隐藏 #update 仍走上面那条）
  const ub = $('updSourcesBtn');
  if (ub) ub.addEventListener('click', run);
}

/* 探测本机装了哪个外部播放器，有才显示按钮，并把名字写进文案 */
async function setupExternalButton() {
  /* 契约 docs/ui-contract.md §6：setup* 必须自带 try-catch + jslog。
     它跑在 initApp 中途，抛出去会连带后面几个 setup 与首屏渲染一起不执行。 */
  try {
    const btn = $('player');
    externalPlayers = await probePlayers();
    if (!externalPlayers.length) {
      btn.hidden = true;
      return;
    }
    btn.hidden = false;
    btn.disabled = true;
    /* 2026-12-12：这个按钮从「文字键」改成图标键，所以**不能**再写 textContent ——
       一次写入就把模板里的 <svg> 冲掉，按钮变成一个什么都没有的空方块。
       名字改走 title / aria-label（原来的 title 里已经有播放器名单，这里把
       「用 X 打开」这层动作补在最前面，读屏才听得出是干什么的）。 */
    btn.title =
      '用 ' + externalPlayers[0] + ' 打开（检测到：' + externalPlayers.join(' / ') +
      '）。点一下把这个直链交给它播放，流量走你本机。';
    btn.setAttribute('aria-label', '用 ' + externalPlayers[0] + ' 打开');

    btn.addEventListener('click', async () => {
      const ch = state.current;
      if (!ch) return;
      btn.disabled = true;
      /* 必须传**解析后**的绝对地址：ch.url 对央视频是相对路径 /ysp/cctv1.m3u8，
         直接交给 open 会被当成「不存在的文件路径」，退出码 1，界面上就变成
         「没有可用的外部播放器」—— 2026-12-13 实锤。 */
      const used = await openInExternal(chanPlayUrl(ch));
      btn.disabled = false;
      if (used) {
        setOverlay('已交给 ' + used, '播放器已在新窗口起播，本窗口可以留着或关掉。', false);
      } else {
        setOverlay(
          '没有可用的外部播放器',
          '装一个 IINA 或 VLC（brew install --cask iina），装好后重开本 app 即可。',
          true
        );
      }
    });
  } catch (e) {
    try {
      if (nativeBridge) nativeBridge.postMessage({ action: 'jslog', msg: 'setupExternalButton: ' + e.message });
    } catch (_) { /* 网页版无桥 */ }
  }
}

/* 注：菜单「设置 → 播放源」的打开入口 openSourcePanel 不在这里——
   它做的是「打开设置面板 + 滚到源区块」，属于设置面板的导航（17-settings-ui.js）。
   放这里会形成 35 → 17（setSettingsOpen）与 17 → 35（bindSourceManager）互咬。 */
