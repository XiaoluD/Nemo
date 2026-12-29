'use strict';
/* ---------- 内嵌播放内核（libmpv，仅内嵌版有） ----------
 *
 * 分工：原生拿一块视图盖在 #screen 上，mpv 负责解码和渲染；
 * 网页只做三件事——告诉它播什么、告诉它视图该在哪、以及接管失败提示。
 * 视图位置走 getBoundingClientRect：WKWebView 的可视区就是它的 frame，
 * 所以在网页里量到的坐标可以一比一还原成原生坐标。
 */

let mpvOn = false;
let pipOn = false;      // 画中画中：画面在原生悬浮面板，主窗口不跟进几何

/* 【2026-12-15 模块化】几何状态（观察器 / 去重 / epoch）已全部搬去
 * 10a-video-geometry.js。本文件只保留播放链路与 PiP 的调用点薄封装：
 *   syncMpvRect / startMpvRectWatch / stopMpvRectWatch
 * 这样"改界面布局"与"视频该贴在哪"之间只有一个契约出口，不再有四路触发。 */

/* ---------- 画中画（⇧⌘P / 菜单「播放 → 画中画」，仅内嵌版） ----------
 * 原生侧把 mpv 视图搬进悬浮面板；网页这边只管开关与状态提示。
 * 几何模块进入 suspend/resume：PiP 期间主窗口不再发契约，返回时强发一次。 */
async function togglePip() {
  if (!hasEmbeddedPlayer) { toast('画中画仅内嵌版（App）支持'); return; }
  if (!mpvOn && !pipOn) { toast('还没有在播的频道'); return; }
  const want = !pipOn;
  /* 先请求、成功才改状态（2026-12-13 修）。
   * 原来的顺序是「pipOn 翻转 → 点亮按钮 → await 一个必然失败的调用」，
   * 而 mpvCall 里的 .catch(() => null) 把失败吞了，于是界面显示"已进入画中画"、
   * 按钮亮着、toast 也弹了，画面上什么都没发生。
   * 这种假成功比直接报错更伤：用户会怀疑是自己不会用，而不是功能没做。 */
  const r = await mpvCallStrict('pip', { on: want });
  if (!r.ok) {
    toast('画中画暂不可用（本版未实现）');
    // 技术原因写日志而不是弹给用户："Swift 版是独立 NSPanel" 对人没用，对排查有用。
    if (nativeBridge) {
      nativeBridge.postMessage({ action: 'jslog', msg: '[pip] 请求失败：' + r.error }).catch(() => {});
    }
    return;
  }
  pipOn = want;
  const pb = $('pipBtn');
  if (pb) pb.classList.toggle('on', pipOn);
  // 叠加层跟着画面走：视图被搬进悬浮窗后，DOM 仍留在主窗口，必须收起
  if (typeof setOverlayPip === 'function') setOverlayPip(pipOn);
  if (pipOn) {
    // 【2026-12-15 模块化】进入 PiP：暂停几何发布即可。观察器保留，
    // 返回时 resume() 不必重新绑 #screen（Screen.vue 的挂载点一生只建一次）。
    if (typeof VideoGeometry !== 'undefined') VideoGeometry.suspend();
    toast('已进入画中画 · ' + kbd('⇧⌘P') + ' 或双击顶条返回');
  } else {
    restoreGeometry();     // 强发一份契约，播放视图立刻回到 #screen
    toast('已返回主窗口');
  }
}

/* 原生广播的画中画状态（窗口被直接关掉 / 被系统收走时走这里）。
 * 只同步状态，不弹 toast：用户是自己关的，不需要再被告知一次。
 * 归位必须走 restoreGeometry()，否则视图停在悬浮窗的旧位置（半截画面）。 */
window.__pip = function (on) {
  const want = !!on;
  if (want === pipOn) return;
  pipOn = want;
  const pb = $('pipBtn');
  if (pb) pb.classList.toggle('on', pipOn);
  if (typeof setOverlayPip === 'function') setOverlayPip(pipOn);
  if (pipOn) {
    if (typeof VideoGeometry !== 'undefined') VideoGeometry.suspend();
  } else {
    restoreGeometry();
  }
};

/* PiP 返回的唯一几何入口：仍在播放且已回主窗口，才恢复观察器并强发。
 * 写成函数而不是在两处 PiP 分支里各写一遍，是为了避免以后只改其中一处。 */
function restoreGeometry() {
  if (!mpvOn || pipOn) return;
  if (typeof VideoGeometry !== 'undefined') VideoGeometry.resume();
}

function mpvCall(op, extra) {
  if (!nativeBridge) return Promise.resolve(null);
  return nativeBridge
    .postMessage(Object.assign({ action: 'mpv', op }, extra || {}))
    .catch(() => null);
}

/* 严格版：失败要能被上层看见。
 * 为什么留两个版本而不是把 mpvCall 改严格：rect 同步、位置跟随这类"尽力而为"的调用
 * 失败无所谓（下一帧还会再发），静默吞掉是对的；而用户主动拨了一个开关
 * （画中画、台标），失败必须报出来。一个函数同时承担两种语义，最后一定两头都不对。 */
function mpvCallStrict(op, extra) {
  if (!nativeBridge) return Promise.resolve({ ok: false, error: '当前不是内嵌版（App）' });
  return nativeBridge
    .postMessage(Object.assign({ action: 'mpv', op }, extra || {}))
    .then((r) => ({ ok: true, data: r }))
    .catch((e) => ({ ok: false, error: String((e && e.message) || e || '未知原因') }));
}

/* ---------- 视频几何：本文件只留三个薄封装（2026-12-15 模块化） ----------
 *
 * 报给原生的仍是画面相对视口的四条内缩 l/t/r/b（不是绝对 x/y/w/h）：
 * 它在**纯窗口缩放**时不变，所以那一段交给原生 Resized 跟手，零跨桥；
 * 只在**布局形状**变了（影院/侧栏/nowbar/全屏/PiP 归位）才发 geometry+epoch。
 *
 * 旧实现在这里有四路触发（ResizeObserver、window resize、scroll、500ms 轮询）
 * 加一路 200ms resize-end 回补，窗口一缩放就跨桥追帧；改界面时只要漏掉其中一路，
 * 就会出现"布局变了、视频没跟上"。现在测量/去重/合帧/版本号全在
 * 10a-video-geometry.js，本文件只负责"什么时候启动、什么时候停"。
 *
 * 换算与原生侧 `src-tauri/src/mpv/view.rs::apply_geometry` 一一对应，
 * 改一边必须改另一边。
 */
function syncMpvRect() {
  if (!mpvOn || pipOn) return;
  // 保留这个入口供 PiP/调试强制重发；真正的测量与去重在 VideoGeometry 里。
  if (typeof VideoGeometry !== 'undefined') VideoGeometry.forcePublish();
}

function startMpvRectWatch() {
  if (typeof VideoGeometry === 'undefined') return;
  if (!mpvOn) { VideoGeometry.stop(); return; }
  if (pipOn) { VideoGeometry.suspend(); return; }  // PiP 期间主窗口不驱动
  VideoGeometry.start();   // 内部已发首份契约，不再依赖外部 syncMpvRect
}

function stopMpvRectWatch() {
  if (typeof VideoGeometry !== 'undefined') VideoGeometry.stop();
}

/* 播放操作 id（日志体系 P1 / QA B-03）：`op_` + 6 位小写 hex。
 * 为什么在网页侧生产：bridge.rs 只读 `msg["op_id"]`，原生 new_op_id() 没有生产调用点，
 * 而「同一轮播放的 play → loadfile → 首帧超时」必须挂在同一个 id 下才 grep 得成一串
 * （A11：同 op_id 下 ≥2 行）。一轮播放一个新 id：换台即换 id，下一轮不串。
 * 6 位 hex 只是「同一次会话内可区分」，不是安全随机 —— 取不到 crypto 就退 Math.random。 */
let mpvOpId = '';

function mpvNewOpId() {
  const b = new Uint8Array(3);
  let seeded = false;
  try {
    if (typeof crypto !== 'undefined' && crypto && typeof crypto.getRandomValues === 'function') {
      crypto.getRandomValues(b);
      seeded = true;
    }
  } catch (_) { seeded = false; }
  if (!seeded) for (let i = 0; i < 3; i++) b[i] = Math.floor(Math.random() * 256);
  return 'op_' + Array.from(b).map((x) => x.toString(16).padStart(2, '0')).join('');
}

async function mpvPlay(url) {
  replayBarReset(url);   // 回看显示进度条；直播/换台收起（2026-12-27）
  mpvOn = true;
  mpvPaused = false;
  mpvOpId = mpvNewOpId();   // 新一轮播放：换新 id（同轮内的 loadfile / 超时由原生沿用这个值）
  // 上一台的画面参数立刻作废：原生侧要等新流解析出 SPS/PMT 才会再报，
  // 这段空窗期（几百毫秒到几秒）里如果留着旧值，流信息面板会显示上一台的分辨率。
  window.__mpvMedia = null;
  // 【顺序有意义，2026-12-14】换台命令先发出去，再去量 #screen。
  // VideoGeometry.start() 内部会 getBoundingClientRect（强制一次布局），列表有
  // 六百多个频道时这一步是实打实的毫秒；放在 play 前面等于把它加到
  // 「点了台名 → 内核开始拉流」上。start() 已带首份契约，不必再 syncMpvRect。
  const firing = mpvCall('play', { url, op_id: mpvOpId });
  startMpvRectWatch();
  await firing;
  // hwdec 与画质档都不再「每次换台无条件重发」：两者都会让 mpv 重建视频链，
  // 而这两个调用原来正压在解复用器起播的窗口里（2026-12-14 实测切台后帧率掉一半）。
  applyHwdec();
  applyVideoQuality();
  // （原 mpvCall('overlay') 已退役：层级翻转后网页盖在 mpv 之上，画面层常显即可）
  // mpv 内核的音量跟随全局设置（新内核默认 100，得推一次）
  applyVolume(curVol(), false);
}

async function mpvStop() {
  replayBarHide();
  mpvOn = false;
  mpvPaused = false;
  stopMpvRectWatch();
  await mpvCall('stop');
}

/* 向原生要一份「当前画面参数」快照（2026-12-13）。
 * 流信息面板是「打开时取值」的设计，所以它由面板来要，而不是靠原生不停推：
 * 换台时上面 mpvPlay() 会把 __mpvMedia 清空，而 mpv 对相同分辨率的新流不会再发
 * width 变化通知 —— 两条一夹，推送就断了。请求这条路原生侧不去重（readMediaInfo），
 * 读到什么给什么。回包走 window.__mpv('media', json)，与本函数无关。 */
async function mpvRefreshMedia() {
  if (!mpvOn) return;
  await mpvCall('media');
}

// 原生菜单入口已迁到 15-menu.js（走 cmds 命令表，本文件只登记自己负责的命令，
// 见文件末尾的 cmds.on 块）。这样菜单层不再需要逐个认识各功能模块。

// 原生「在浏览器打开」先取当前直链，再交给 NSWorkspace
window.__nemoCurrentURL = function () {
  return state.current ? absChannelUrl(state.current.url) : '';
};

/* 相对地址（内置清单的 /ysp/…）补全为绝对地址：复制直链 / 浏览器打开都用它，
 * 否则剪贴板里是一条没有主机的半截链接 */
function absChannelUrl(url) {
  const u = String(url || '');
  return /^\/[^/]/.test(u) ? location.origin + u : u;
}

// 原生 → 网页 的回调入口（main.swift 用 evaluateJavaScript 调它）
// 第三参 code 只在 kind==='fail' 时可能有（P1 #7：mpv 侧 emit_code("fail", msg, code)）。
window.__mpv = function (kind, text, code) {
  if (kind === 'firstframe') {
    setOverlay(null);
    replayPollArm();   // 回看进度条：首帧后 time-pos/duration 必然可读，开始轮询
    bus.emit(EV.firstFrame);   // 只报事实：控制条淡出计时由 50-bindings 的 bindAll 订阅 pbWake（分层约束，10 不能调上层函数）
    return;
  }
  // 画面参数（2026-12-12，2026-12-13 补请求路径）：mpv 渲染在自己图层里，
  // 网页的 video.videoWidth 永远是 0，流信息面板「画面」那行只能写「读不到」。
  // 原生侧从 mpv 读出宽高/编码/帧率/码率（以及已播/缓冲）后送过来，这里只存 ——
  // 谁要谁读（面板打开那一刻取一次），因为面板是「打开时取值」的设计，
  // 挂响应式会让整棵画面子树不停重画，而这棵子树还被旧代码按 id 抓着。
  // text 是一段 JSON 字符串（notifyMPV 只有两个参数，没地方放结构体）。
  //
  // 回包时如果面板正开着就重画一次：这条消息既可能是推送（换台/分辨率变化），
  // 也可能是面板主动要的快照 —— 两种情况下用户都在看着那九行，都得跟着更新。
  if (kind === 'media') {
    try { window.__mpvMedia = JSON.parse(text || '{}'); } catch (e) { window.__mpvMedia = null; }
    replayOnMedia();   // 回看进度条：快照里的 pos/dur 就是进度读数（2026-12-27，没在回看时是空操作）
    bus.emit(EV.mpvMedia);   // 只报事实：面板是否要重画由 53-streaminfo 决定（分层约束）
    return;
  }
  if (kind === 'fail') {
    replayBarHide();
    mpvOn = false;
    stopMpvRectWatch();
    $('pause').disabled = true;
    // 央视频中继线路的瞬时故障（取票超时 / 票池打满 / 上游节点抖动）值得一次自动补枪：
    // 先探一次中继——探头已经恢复（换票在后台跑完了）就直接重播；仍是 502 就把中继
    // 写的真实原因（"票池已满"/"接口拒绝"…）端出来，比干巴巴的 loading failed 有用。
    // 2026-12-08 合并 v1.9.0：自愈在本层（握有 mpvPlay/state），兜底仍走事件交给播放层，
    // 保持「10 只报事实、40 负责换线/给提示」的解耦方向。
    const relayUrl = state.current ? resolvePlayUrl(state.current.url) : '';
    if (isYspRelayUrl(relayUrl)) {
      if (state.yspRetried !== relayUrl) {
        // 2026-12-18：原来传的是「内嵌播放器解码失败：loading failed」——中继 502 根本没到解码，
        // 这句假诊断会被 20 秒兜底再拼到中继真原因前面弹给用户。这里只说事实：线路暂时打不开。
        yspRelayHeal(relayUrl, '央视频线路暂时打不开');
        return;
      }
      if (yspHealInFlight(relayUrl)) {
        // 同一次加载失败 mpv 会连发两条 fail（真机 tick.log 里成对出现）：第一条已经交给
        // 自愈流程，第二条不能再抢着把「这个源播不了」盖上去 —— 否则自愈若随后重播成功，
        // 屏幕上还挂着失败提示。自愈结束（重播/放弃）后 healUrl 清空，后续 fail 才落到下面。
        uilog('忽略重复 fail（中继自愈进行中）：' + (text || ''));
        return;
      }
      bus.emit(EV.playbackFailed, {
        detail: '央视频线路暂时打不开：' + (text || '未知原因') + '。',
      });
      return;
    }
    /* https 线路握手失败时换 http 再试一次（2026-12-13）。
     * 真实现场：用户自建中继 `https://<ip>:10010/...` 的 TLS 只支持老协议，
     * 同一条路径 `http://` 是好的 —— 清单里写成 https 就整台播不了。
     * 只在**原生明确报 TLS/证书类失败**时才降级（原生从 mpv log message 里认出
     * SSL/TLS，写进 fail 文案），不能拿任意错误当借口降级：
     *   · 换过一次就记在 state.tlsDowngrade，同一地址不再来回跳；
     *   · 只换协议，主机与路径一字不动（与 updater 的 flip_scheme 同规矩）。 */
    if (/SSL|TLS|证书|握手/.test(text || '') && /^https:\/\//i.test(relayUrl)
        && state.tlsDowngrade !== relayUrl) {
      const httpUrl = relayUrl.replace(/^https:/i, 'http:');
      stateW.tlsDowngrade(relayUrl);
      toast('这条线路的 https 握手失败，已改用 http 重试');
      mpvPlay(httpUrl);
      return;
    }
    /* 带错误码的 fail（日志体系 P1 / QA B-02：首帧超时 NEMO-MPV-101 等）：后端同时
       emit("nemo-err", 六键)，由 00-errors 的监听器画报障卡（标题 + 一句人话 + 恢复动作
       + 报障码 · 事件 ID）。这里**不再**发 playbackFailed 的纯文本提示 —— 两者都发，
       用户会同时看到 toast 和卡片，同一件事说两遍。
       兜底：nemo-err 因故没来（例如这次没带 eventId）时，500ms 后自己按码表画一张 ——
       「报障码 + 事件 ID」是用户唯一要抄的东西，卡片不能缺席。不带 code 的旧路径不动。 */
    if (code) {
      setTimeout(function () {
        if (typeof errCardCodeShown === 'function' && errCardCodeShown() === code) return;
        if (typeof nemoErrCard === 'function') nemoErrCard({ code: code, message: text });
      }, 500);
      return;
    }
    // 只报事实：补救（换线路/给提示）由播放层订阅 playbackFailed 处理
    bus.emit(EV.playbackFailed, { detail: '内嵌播放器解码失败：' + (text || '未知原因') + '。' });
    return;
  }
  if (kind === 'ended') {
    mpvOn = false;
    stopMpvRectWatch();
    $('pause').disabled = true;
    const replayUrl = state.current ? resolvePlayUrl(state.current.url) : '';
    // 回看是整档节目的 VOD 清单，播到结尾收到 EOF 是正常结束，不能提示「这个台没有新数据了」
    if (/[?&]playbacktime=/.test(replayUrl)) {
      replayBarHide();   // 回看播完：进度条收起，浮层接管
      setOverlay('回看结束', '这档节目已播完，可以换台或继续回看别的节目。', false, null, true);
      return;
    }
    // 直播没有「播完」这回事：中继线路收到 EOF，是中继回退链给了一段非清单文本
    // （v1.8.x 裸 302 到远程中继时，远程被风控会回 200+错误文本，mpv 当清单解析
    // 失败按流结束处理，2026-12-03 用户截图实锤）。和 fail 一样自动补一枪，
    // 别拿「播放已结束」把用户晾在这。
    const relayUrl = state.current ? resolvePlayUrl(state.current.url) : '';
    if (isYspRelayUrl(relayUrl) && state.yspRetried !== relayUrl) {
      yspRelayHeal(relayUrl, '直播流中断');
      return;
    }
    if (isYspRelayUrl(relayUrl) && yspHealInFlight(relayUrl)) {
      uilog('忽略重复 ended（中继自愈进行中）');
      return;
    }
    setOverlay('播放已结束', '这个台没有新数据了，换一个试试。', false, null, true);
  }
};

/* ---------- 画质增强（三档）：按渲染器分两条路 ----------
 *
 * 2026-12-14 第二次重写。第一次（同日上午）把三档从 GPU 选项改成了 lavfi 滤镜，
 * 因为当时渲染上下文是 `MPV_RENDER_API_TYPE_SW`（软件），GPU 那些键软件渲染器压根不读。
 * 那个判断没错，但**方向反了**：问题不在「参数选错」，在于渲染器是软件。
 *
 * 现在渲染器改成 GPU 优先（`mpv/gl.rs`，OpenGL 离屏 FBO），于是：
 *   · GPU → 走 mpv **原生参数**，与 `mac-app/MpvPlayer.swift` 的 std/sharp 档逐项对齐。
 *     这些是 GPU 管线里的着色器与采样器，跑在**缩放之后**、在显卡上 —— 几乎不花时间。
 *   · 软件（GPU 上下文没建起来）→ 仍然走 lavfi。那条路在 CPU 上按**源分辨率**处理，
 *     4K 源的 deband 实测约 48ms/帧、首帧多 447ms（docs/tauri2-parity-audit.html §10）。
 *
 * 判据来自原生 `op=render`，不是猜。早期注释里那句「有内嵌内核就是 GPU」是错的：
 * GPU 上下文可能建不起来而静默回退，「猜」的代价正是画质档看着生效、其实没生效。
 */
const HQ_OFF = {
  scale: 'lanczos',
  cscale: 'bilinear',
  dscale: 'mitchell',
  'sigmoid-upscaling': 'no',
  'correct-downscaling': 'no',
  deband: 'no',
  sharpen: '0',
};
const HQ_STD = {
  scale: 'ewa_lanczossharp',
  cscale: 'ewa_lanczos',
  dscale: 'mitchell',
  'sigmoid-upscaling': 'yes',
  'correct-downscaling': 'yes',
  deband: 'yes',
  'deband-iterations': '4',
  'deband-threshold': '64',
  'deband-grain': '24',
  sharpen: '0',
};
const HQ_GPU = {
  off: HQ_OFF,
  std: HQ_STD,
  // 锐化档 = 标准档 + sharpen。2.0 取原版 `IPTV_SHARPEN` 的默认值（MpvPlayer.swift）。
  sharp: Object.assign({}, HQ_STD, { sharpen: '2.0' }),
};

/* 软件渲染路径专用（GPU 不可用时的兜底）。保留原样，因为老机器只能走这条。 */
const HQ_VF = {
  off: '',
  std: 'lavfi=[deband=1thr=0.02:2thr=0.02:3thr=0.02:4thr=0.02:range=16]',
  // unsharp 用 5x5 而不是 3x3：直播源普遍软编码 + 低码率，3x3 锐出来的主要是块效应。
  sharp:
    'lavfi=[deband=1thr=0.02:2thr=0.02:3thr=0.02:4thr=0.02:range=16,unsharp=5:5:1.2:5:5:0]',
};

let hqFailedFor = '';    // 上次报错的档位，避免同一档反复弹提示
let hqGpu = null;        // 渲染器是否 GPU（首次查询后缓存；进程内不会变）
/* 已经真正下发到内核的档位（"gpu|std" 这种键）。
 * 为什么记这个（2026-12-14 加，用户第三次说「切台没原版流畅」时查出来的）：
 * 原来每次换台都在 `loadfile` 之后紧接着发 1 次 hwdec + 10 次画质参数，
 * 正好压在解复用器起播那个窗口里 —— 每改一次缩放/滤镜参数，mpv 都要重建视频链。
 * 实测同一条 4K 流里，切台后帧率会从 50 掉到 16~24 再慢慢爬回来，就是这个原因。
 * 选项在同一进程内不会因为换文件而"回落"，所以只在**档位或渲染器变了**时才下发。 */
let hqApplied = '';

/* hwdec 的下发点只有这一处（2026-12-14）。
 * 为什么要收口：改 hwdec 会让 mpv 重建整条视频链，而原来换台时无条件在
 * `loadfile` 之后紧跟一次 hwdec —— 键位没变也照发。现在只在下发值真的变了才发，
 * 设置页改开关时也走这里，缓存不会和内核脱节（17-settings-ui.js 调 applyHwdec）。 */
let hwdecApplied = '';
function applyHwdec() {
  const want = settings.hwdec ? 'videotoolbox' : 'no';
  if (want === hwdecApplied) return Promise.resolve(true);
  return mpvCallStrict('setopt', { key: 'hwdec', value: want }).then((r) => {
    if (r.ok) hwdecApplied = want;
    return r.ok;
  });
}

async function rendererIsGPU() {
  if (hqGpu !== null) return hqGpu;
  const r = await mpvCallStrict('render');
  hqGpu = !!(r.ok && r.data && r.data.gpu);
  return hqGpu;
}

async function applyVideoQuality() {
  if (!mpvOn) return;   // 网页版没有内嵌内核
  const lv = hqLevel();
  const gpu = await rendererIsGPU();
  const key = (gpu ? 'gpu|' : 'sw|') + lv;

  /* 换台沿用已下发的档位：只回读、不重设。
     回读不是摆设 —— 它同时是「跳过」这件事的凭据：如果哪天内核真的在换流后
     把参数回落了，这两行日志会立刻显示值不对，而不是等用户看出画质变差。 */
  if (hqApplied === key) {
    const b1 = await mpvCallStrict('getopt', { key: gpu ? 'deband' : 'vf' });
    const b2 = await mpvCallStrict('getopt', { key: gpu ? 'scale' : 'deband' });
    const v1 = b1.ok && b1.data ? String(b1.data.value) : '（读不到）';
    const v2 = b2.ok && b2.data ? String(b2.data.value) : '（读不到）';
    if (nativeBridge) {
      nativeBridge.postMessage({
        action: 'jslog',
        msg: '[hq] 换台沿用 渲染器=' + (gpu ? 'GPU' : 'SW') + ' 档位=' + lv +
             ' 回读=' + (gpu ? 'deband:' + v1 + ' scale:' + v2 : 'vf:' + v1),
      }).catch(() => {});
    }
    return;
  }

  if (gpu) {
    // ---- GPU：原生着色器参数 ----
    // 查表取不到（未知档位）就落到 off，宁可不变也不要拿猜的档去套。
    const map = HQ_GPU[lv] || HQ_OFF;
    for (const k of Object.keys(map)) {
      const r = await mpvCallStrict('setopt', { key: k, value: map[k] });
      if (!r.ok) {
        if (hqFailedFor !== lv) {
          hqFailedFor = lv;
          toast('画质增强未生效（' + k + ' 被内核拒绝）');
        }
        if (nativeBridge) {
          nativeBridge.postMessage({
            action: 'jslog',
            msg: '[hq] GPU 档位=' + lv + ' 设置 ' + k + '=' + map[k] + ' 失败：' + r.error,
          }).catch(() => {});
        }
        return;
      }
    }
    // 内核若还留着上一台/上一次的 lavfi 滤镜，会盖住 GPU 着色器（两者叠加还更慢）
    await mpvCallStrict('setopt', { key: 'vf', value: '' });
    hqFailedFor = '';
    hqApplied = key;   // 下发成功才记：失败时下一次换台必须重试
    // 回读两个最能说明问题的键：deband（着色器开关）、scale（采样器）
    const b1 = await mpvCallStrict('getopt', { key: 'deband' });
    const b2 = await mpvCallStrict('getopt', { key: 'scale' });
    const v1 = b1.ok && b1.data ? String(b1.data.value) : '（读不到）';
    const v2 = b2.ok && b2.data ? String(b2.data.value) : '（读不到）';
    if (nativeBridge) {
      nativeBridge.postMessage({
        action: 'jslog',
        msg: '[hq] 渲染器=GPU 档位=' + lv + ' 下发=' + Object.keys(map).length +
             ' 项 回读=deband:' + v1 + ' scale:' + v2,
      }).catch(() => {});
    }
    return;
  }

  // ---- 软件渲染：lavfi 滤镜（CPU，按源分辨率处理） ----
  const vf = HQ_VF[lv] || '';
  const r = await mpvCallStrict('setopt', { key: 'vf', value: vf });
  if (!r.ok) {
    /* 失败必须说出来。这一档正是「看起来有效、其实没生效」的重灾区：
       用户没法从画面上区分「档位没起作用」和「这一档本来就这样」。 */
    if (hqFailedFor !== lv) {
      hqFailedFor = lv;
      toast('画质增强未生效（内核不支持该滤镜）');
    }
    if (nativeBridge) {
      nativeBridge.postMessage({ action: 'jslog', msg: '[hq] 设置 vf 失败：' + r.error }).catch(() => {});
    }
    return;
  }
  hqFailedFor = '';
  hqApplied = key;
  /* 回读一次再落日志（2026-12-14）。
     为什么非要回读：`setopt` 返回 ok 只说明"调用没报错"，不等于内核采纳了 ——
     当初 `scale` / `cscale` / `deband` / `sharpen` 写进软件渲染器时 rc=0、不报错、画面不动，
     全靠肉眼才发现。回读到的值才是事实，这也是随机抽查时唯一能从 tick.log
     看出「这一档真的下去了」的凭据。 */
  const back = await mpvCallStrict('getopt', { key: 'vf' });
  const got = back.ok && back.data && typeof back.data.value === 'string' ? back.data.value : '（读不到）';
  if (nativeBridge) {
    nativeBridge.postMessage({
      action: 'jslog',
      msg: '[hq] 渲染器=SW 档位=' + lv + ' 下发=' + (vf || '(空)') + ' 回读=' + (got || '(空)'),
    }).catch(() => {});
  }
}


/* 这三档属于「mpv 渲染参数」，跟播放内核一起放，避免启动文件既管设置又管 mpv 细节。
   档位归一（hqLevel）在 00-core，这里只负责把档位翻成 setopt 调用。 */

/* 央视频中继线路的自动重连（2026-12-18 重写为带令牌的状态机）。
 *
 * 旧实现的毛病不在「探几次」，而在**结果不可判定**：一个裸的 20 秒 setTimeout 加上
 * 没有令牌的异步回调 —— 换台/重试之后旧的探测回来还会把新台的界面改掉；mpv 连发的
 * 第二条 fail 会抢在自愈前面把「这个源播不了」盖上去；探测期间用户点重试后旧请求
 * 回来又重播一次。真机现场（17:20 东方卫视）最后停在「正在连接…」就是这类竞态的产物。
 *
 * 现在的规则（与 ysp-retry 冒烟测试的 5 条断言一一对应）：
 *   · 每次播放动作只补一轮：先探一次；仍是 502 → 覆盖层亮中继写的真实原因（副文案）；
 *     等 yspHealRetryMs 再探最后一次；仍失败才 emit playbackFailed 亮 mpv 原始错误；
 *   · 令牌 `healToken`：playChannel / 重试 / 新一次自愈都会 ++，旧探测回来发现令牌变了
 *     就整段作废（stillHere），不会改到别的台的界面；
 *   · `healUrl` 记录在途自愈的地址：期间同地址的重复 fail/ended 直接忽略（见 __mpv）；
 *   · 每次探测带 8 秒超时（AbortController）：本地中继卡死时不会永远停在「恢复中…」；
 *   · 每个分支都写一行 [ui] 日志（uilog），屏幕最后显示了什么只看 tick.log 就能还原。
 * yspHealRetryMs 是 let 不是 const：冒烟测试要把它调到几百毫秒，别真等 20 秒。 */
const healFail = (detail) => bus.emit(EV.playbackFailed, { detail });
let yspHealRetryMs = 20000;
let healToken = 0;
let healTimer = null;
let healPending = false;   // 有一条自愈正在等结果（__mpv 的重复 fail 判断用）
let healUrl = '';          // 正在自愈的线路地址

/* 有没有一条针对这个地址的自愈正在进行？
   三个条件缺一不可：令牌流程在途、地址对得上、且本次播放动作的额度还没被重置
   （playChannel / 重试按钮都会把 state.yspRetried 清空 —— 换台之后旧自愈的残留状态
   不能把新台的真实 fail 当成「重复事件」吞掉）。 */
function yspHealInFlight(url) {
  return healPending && healUrl === url && state.yspRetried === url;
}

/* 作废在途自愈：新一次自愈 / 手动重试调用（旧探测的回调见令牌不符即自行退出） */
function cancelYspHeal() {
  healToken += 1;
  clearTimeout(healTimer);
  healTimer = null;
  healPending = false;
  healUrl = '';
}

function yspRelayHeal(relayUrl, failText) {
  cancelYspHeal();
  const token = healToken;
  healPending = true;
  healUrl = relayUrl;
  stateW.yspRetried(relayUrl);
  setOverlay('央视频中继开小差了，自动重连…', '', false);
  uilog('自愈开始 ' + relayUrl + '（' + failText + '）');
  // 令牌一致 + 这次播放动作没被重置 + 仍是同一个台的同一条中继地址：三者都成立才算数
  const stillHere = () =>
    token === healToken && state.yspRetried === relayUrl && state.current &&
    resolvePlayUrl(state.current.url) === relayUrl;
  const settle = (detail) => {
    if (token === healToken) { healPending = false; healUrl = ''; }
    uilog('自愈放弃：' + detail);
    healFail(detail);
  };
  const attempt = (n) => {
    if (!stillHere()) return;
    // 8 秒超时：原来没有超时，本地中继一旦卡住 fetch 就永远挂着，覆盖层停在「恢复中」不动
    const ctl = typeof AbortController !== 'undefined' ? new AbortController() : null;
    const cut = ctl ? setTimeout(() => ctl.abort(), 8000) : null;
    const opts = { cache: 'no-store' };
    if (ctl) opts.signal = ctl.signal;
    fetch(relayUrl, opts)
      .then(async (res) => {
        if (cut) clearTimeout(cut);
        if (!stillHere()) return;   // 探测期间用户已换台/停止/重试：结果作废
        if (res.ok) {
          if (token === healToken) { healPending = false; healUrl = ''; }
          uilog('自愈探测#' + (n + 1) + ' 成功 → 重播');
          enablePause(true);
          mpvPlay(relayUrl);
          return;
        }
        let reason = '';
        try { reason = (await res.text()).trim().replace(/\s+/g, ' '); } catch (e) {}
        if (!stillHere()) return;
        uilog('自愈探测#' + (n + 1) + ' 仍失败 HTTP ' + res.status + '：' + reason);
        if (n === 0) {
          setOverlay('中继还在恢复中，稍后再自动试一次…', reason, false);
          healTimer = setTimeout(() => { healTimer = null; attempt(1); }, yspHealRetryMs);
        } else {
          settle(failText + '。中继说：' + reason);
        }
      })
      .catch(() => {
        if (cut) clearTimeout(cut);
        if (!stillHere()) return;
        uilog('自愈探测#' + (n + 1) + ' 无响应/超时');
        settle(failText + '。本地中继无响应，请重启 App 后再试。');
      });
  };
  attempt(0);
}

/* ---------- 回看进度条（2026-12-27） ----------
 * 央视频 7 天回看的清单是 VOD（带 EXT-X-ENDLIST、每片带 PROGRAM-DATE-TIME），
 * 内嵌 libmpv 对它支持 seek：实测写 time-pos 属性（mpv_set_property_string）立刻跳到
 * 目标秒并继续播，往回拖同样有效。这条链路不加原生 op，用现成的两条：
 *   · 读：mpvCall('media') 要一份 media 快照，原生回 window.__mpv('media', json)，
 *     里面的 pos / dur 就是 time-pos 与 duration（mpv/mod.rs read_media_info 已带）。
 *     ⚠️ 不用 getopt 读 time-pos/duration：读不到时原生按错误上报（NEMO-MPV-108）并弹
 *     报障卡 —— 回看刚好播完的那一瞬，在途的读取会撞上内核已空闲，完结时弹一张
 *     「播放命令没有生效」。media 快照拿不到字段就给 {}，任何时刻都不报错。
 *   · 写：mpvCall('setopt', { key: 'time-pos', value: 秒 }) —— 写 time-pos 就是绝对定位。
 * ⚠️ 原生 set_option 有「值相同就不下发」的去重缓存（applied_options，为画质档省重设），
 *   time-pos 这种一直在变的属性会被它误伤：拖到 60 秒 → 放到 65 → 再拖回 60，
 *   第三次值相同直接被吞。所以这里给值加一个每次递增的 ≤0.01s 小尾巴（replayNudge），
 *   保证每次拖动都是「新值」；误差远在感知阈值内（一帧 40ms 的 1/4）。
 *
 * 轮询只在「回看起播且首帧已出」后开始（firstframe 调 replayPollArm）；首帧前不进回看
 * 定时的读取，快照里也没有 pos。切台/停止/失败/播完 → replayBarHide 停表并收起；
 * 直播不轮询（没有进度概念）。
 */
let replayTimer = null;   // 轮询定时器（非空 = 正在回看；链式 setTimeout，见 replayTick）
let replayGen = 0;        // 停表代际：停表/切台时 +1，旧一轮回调据此退出
let replayDur = 0;        // 本档总时长（秒），来自 media 快照的 dur
let replayPos = 0;        // 当前播放位置（秒，最近一次快照/seek 的目标值）；锁屏/休眠存现场用
let replayDrag = false;   // 用户正拖着滑块：轮询不回来抢滑块位置（50-bindings 置位）
let replayNudge = 0;      // 绕开 setopt 去重缓存的递增小尾巴（见上）
let replayHold = 0;       // seek 后短暂静默：等 mpv 真跳过去，免得旧 pos 把滑块拽回去

/* 回看当前位置（秒）：45-power 在锁屏/休眠时要把进度存进现场，醒来再跳回这里。
   只读出口，状态仍只有本文件能写（与 failedPlayUrls 同一约定）。 */
function replayCurrentPos() {
  return replayPos;
}
/* 回看地址判定：worker 生成的清单地址带 playbacktime（40-playback startReplay 拼接） */
function replayIsUrl(url) {
  return /[?&]playbacktime=/.test(String(url || ''));
}

/* 秒 → 时间读数：不足 1 小时写 m:ss，跨小时写 h:mm:ss（回看单档最长 6 小时） */
function replayClock(sec) {
  const t = Math.max(0, Math.floor(Number(sec) || 0));
  const h = Math.floor(t / 3600);
  const m = Math.floor((t % 3600) / 60);
  const r = t % 60;
  const p = (n) => (n < 10 ? '0' : '') + n;
  return h > 0 ? h + ':' + p(m) + ':' + p(r) : m + ':' + p(r);
}

function replayBarHide() {
  replayGen += 1;
  if (replayTimer) { clearTimeout(replayTimer); replayTimer = null; }
  replayDur = 0;
  replayPos = 0;
  replayDrag = false;
  replayHold = 0;
  const bar = $('seekbar');
  if (bar) bar.hidden = true;
}

/* 刷新进度条。拖动中（replayDrag）只更新时间读数，不回写滑块 value —— 否则轮询结果
   会把用户正拖着的滑块拽回去。滑块 0..10000 是千分比，按总时长换算成秒。 */
function replayPaint(pos) {
  const rng = $('seekRange');
  const cur = $('seekCur');
  const dur = $('seekDur');
  const sec = Math.max(0, Number(pos) || 0);
  if (rng && !replayDrag) rng.value = replayDur > 0 ? String(Math.round((sec / replayDur) * 10000)) : '0';
  if (cur) cur.textContent = replayClock(sec);
  if (dur) dur.textContent = replayDur > 0 ? replayClock(replayDur) : '--:--';
}

/* 轮询一次：向原生要一份 media 快照（异步回 window.__mpv('media', json) → replayOnMedia）。
   ⚠️ 用「链式 setTimeout」而不是 setInterval：tools/test/video-geometry.test.js 锁住
   10-mpv-pip.js 里不许出现 setInterval（那是视频几何 500ms 轮询的旧触发源，已搬去
   10a-video-geometry.js；这里它不是几何、是回看进度读数）。 */
function replayTick() {
  if (!replayTimer) return;   // 已停表（切台/播完/失败都走 replayBarHide）
  const gen = replayGen;
  mpvCall('media');
  if (replayTimer && gen === replayGen) replayTimer = setTimeout(replayTick, 500);
}

/* media 快照回来时刷进度（window.__mpv 的 media 分支里调）。
   duration 只在首次拿到、或变化超过 2% 时才采纳 —— HLS 在 seek 之后重读清单，
   duration 尾数会抖几毫秒；每次采纳会让已经拖好的比例跟着漂。首帧前/播完后快照是
   {}（无 pos/dur），直接跳过。 */
function replayOnMedia() {
  if (!replayTimer || replayDrag || Date.now() < replayHold) return;
  const m = window.__mpvMedia;
  if (!m) return;
  const dur = Number(m.dur);
  if (isFinite(dur) && dur > 0 && (replayDur <= 0 || Math.abs(dur - replayDur) > replayDur * 0.02)) replayDur = dur;
  const pos = Number(m.pos);
  if (isFinite(pos) && pos >= 0) {
    replayPos = pos;
    replayPaint(pos);
  }
}

/* 首帧后调用：条已显示（replayBarReset 做的）且还没起表，就排第一轮。
   500ms 是手感与跨桥频率的折中：进度条每秒走 2 格，拖动时的预览是即时的（不等轮询）。 */
function replayPollArm() {
  const bar = $('seekbar');
  if (!bar || bar.hidden || replayTimer) return;
  replayTimer = setTimeout(replayTick, 0);
}

/* 换节目/换台时调用（mpvPlay 开头）：先彻底收起，只有回看地址才重新亮起进度条并清零。
   网页版（<video>）没有这条链路，自然不显示。 */
function replayBarReset(url) {
  replayBarHide();
  if (!hasEmbeddedPlayer || !replayIsUrl(url)) return;
  const bar = $('seekbar');
  if (!bar) return;
  const rng = $('seekRange');
  const cur = $('seekCur');
  const dur = $('seekDur');
  if (rng) rng.value = '0';
  if (cur) cur.textContent = '0:00';
  if (dur) dur.textContent = '--:--';
  bar.hidden = false;
}

/* 拖动松手后跳到目标秒：夹在 [0, 总时长-0.5]（末尾 0.5s 是 EOF，落到那里会直接「回看结束」），
   值加递增小尾巴绕开原生去重缓存（见文件内注释），下发后立刻把读数画到目标位置。 */
async function replaySeekTo(sec) {
  // mpvOn=false（已播完/失败/已停）时别发：对空闲内核写 time-pos 会失败并弹报障卡
  if (!mpvOn || !(replayDur > 0)) return;
  const want = Math.max(0, Math.min(Number(sec) || 0, Math.max(0, replayDur - 0.5)));
  replayNudge = (replayNudge + 1) % 997;
  const v = (want + replayNudge / 100000).toFixed(4);
  replayHold = Date.now() + 800;   // 这 800ms 内轮询不覆盖读数，避免旧 time-pos 闪回
  await mpvCall('setopt', { key: 'time-pos', value: v });
  replayPos = want;
  replayPaint(want);
}


/* ---------- 暂停 / 音量（两条播放路径共用） ---------- */

let mpvPaused = false;
/* 设置内嵌内核暂停态的唯一入口（2026-12-27 收口）：
 * 改状态 + 发内核 + 刷界面三件事永远一起做 —— 原先暂停键自己写了这三行，
 * 45-power 的锁屏暂停/解锁续播再抄一遍就会漏掉某一处（漏了界面图标不翻转，
 * 用户以为没暂停）。内核空闲（mpvOn=false）时不动，返回 false。
 * 注意：暂停会经 Rust 侧 refresh_power 释放「播放中」电源档位（不再挡息屏）。 */
function setMpvPaused(paused) {
  if (!mpvOn) return false;
  mpvPaused = !!paused;
  mpvCall('pause', { paused: mpvPaused });
  setPauseUI(mpvPaused);
  return true;
}
const VOL_KEY = STORE_KEYS.vol;

function curVol() {
  let v = 100;
  v = store.num(VOL_KEY, 100);
  return Number.isFinite(v) ? Math.min(100, Math.max(0, v)) : 100;
}

/* 音量图标（2026-12-12 六改）：换成播放器标准字形 —— **实心喇叭 + 两条弧线**。
   上一版是描边的空心梯形 + 一条弧，15px 下一堆细线挤在一起；而且它跟控制条新换的
   实心暂停/播放不是同一套语言。19px 与控制条的 20px 图标同一档（差 1px 是因为
   喇叭的横向占比更大，同高会显得比邻居胖）。
   注意 fill 与 stroke 同一颜色：喇叭带 1 圈同色描边把尖角磨圆，和暂停键的做法一致。 */
const VOL_ON =
  '<svg width="19" height="19" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M11 5 6.4 9H2.8v6h3.6L11 19z" fill="currentColor"/><path d="M15.4 8.8a4.6 4.6 0 0 1 0 6.4"/><path d="M18.4 6a8.6 8.6 0 0 1 0 12"/></svg>';
const VOL_OFF =
  '<svg width="19" height="19" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M11 5 6.4 9H2.8v6h3.6L11 19z" fill="currentColor"/><path d="M15.6 9.2l5.2 5.6"/><path d="M20.8 9.2l-5.2 5.6"/></svg>';

function applyVolume(v, persist) {
  if (persist) {
    store.set(VOL_KEY, v);
  }
  const muted = v === 0;
  // 记住最后一次非零音量：无论是图标静音还是拖到 0，点图标都能回到原来的音量
  if (!muted) stateW.prevVol(v);
  $('vol').value = v;
  $('volico').innerHTML = muted ? VOL_OFF : VOL_ON;
  $('volico').title = muted ? '取消静音（M）' : '静音（M）';
  $('volico').setAttribute('aria-label', muted ? '取消静音' : '静音');
  $('volwrap').classList.toggle('muted', muted);
  // 画面内静音角标（11-overlay.js）：控制条会自动隐藏，而"没声音"的疑问
  // 往往正好发生在它藏着的时候
  if (typeof setMuteBadge === 'function') setMuteBadge(muted);
  if (mpvOn) mpvCall('volume', { value: v });
  const video = $('video');
  video.muted = muted;
  video.volume = v / 100;
  syncPvVol(v);
}

/* 预览栏 PV 的音量条同步（2026-12-28）：与 applyVolume 同一个值 —— 静音图标态、
   role=slider 的 --vol / aria-valuenow / aria-valuetext、静音键的可访问名全在这里写，
   别的地方（拖滑条 / 键盘 / 菜单 / M 键）都汇到 applyVolume 这一条出口。 */
function syncPvVol(v) {
  const vol = $('pvVol'), wrap = $('pvVolWrap'), mute = $('pvMute');
  if (!vol) return;
  const muted = v <= 0;
  if (wrap) wrap.classList.toggle('is-muted', muted);
  vol.style.setProperty('--vol', String(Math.max(0, Math.min(1, v / 100))));
  vol.setAttribute('aria-valuenow', String(Math.round(v)));
  vol.setAttribute('aria-valuetext', '音量 ' + Math.round(v) + '%');
  if (mute) {
    mute.setAttribute('aria-label', muted ? '取消静音' : '静音');
    mute.title = (muted ? '取消静音' : '静音') + '（M）';
  }
}

/* 暂停/播放状态图标：暂停时常驻，恢复播放后短暂显示再淡出 */
const STATE_PAUSE =
  '<svg viewBox="0 0 24 24" fill="currentColor"><rect x="6" y="4" width="4.5" height="16" rx="1.5"/><rect x="13.5" y="4" width="4.5" height="16" rx="1.5"/></svg>';
const STATE_PLAY =
  '<svg viewBox="0 0 24 24" fill="currentColor"><path d="M7 4.8c0-1.2 1.3-1.9 2.3-1.3l11 6.9c1 .6 1 2 0 2.6l-11 6.9c-1 .6-2.3-.1-2.3-1.3V4.8z"/></svg>';

let playStateTimer = null;

function showPlayState(paused) {
  const el = $('playState');
  // 连接中/失败等覆盖层显示时不抢镜
  if (!$('overlay').classList.contains('hide')) {
    el.classList.remove('show');
    return;
  }
  $('playStateBadge').innerHTML = paused ? STATE_PAUSE : STATE_PLAY;
  el.classList.add('show');
  clearTimeout(playStateTimer);
  if (!paused) {
    playStateTimer = setTimeout(() => el.classList.remove('show'), 700);
  }
}

function setPauseUI(paused) {
  /* 2026-12-11：`textContent = '▶ 播放' / '⏸ 暂停'` 改成图标 + 独立 span 文案
     （▶ 与 ⏸ 在不同字体里宽度差 30%，切换时按钮会横向抖一下）。
     2026-12-12 五改：**文案也去掉了**，只剩 18px 图标，34×34 方键（用户：
     「播放区这边也改造下，去掉文字，更换大一点的图标」）。
     于是「现在是暂停还是播放」只能由图形本身表达 —— play 是三角、pause 是两竖，
     比任何两个字都直接。可访问名同步切，读屏才不会一直念「暂停」。
     ⚠️ 这里必须整段重写 innerHTML（按钮是 34×34 的方键，没有别的子节点），
     并且 **不能再写 .ctl-label** —— 那个 span 已经不存在了，写了会多出半截文字。 */
  $('pause').innerHTML = icon(paused ? 'play' : 'pause', 20);
  const pb = $('pause');
  if (pb) {
    pb.setAttribute('aria-label', paused ? '继续' : '暂停');
    pb.title = paused ? '继续（空格）' : '暂停（空格）';
  }
  /* 预览栏 PV（2026-12-28）：暂停态只有一个出口 —— 图标切换走 .pvbar.is-paused，
     可访问名 / 禁用态跟着 #pause 走（enablePause 改完 disabled 会再调一次这里）。 */
  const pvBar = $('pvBar'), pvPlay = $('pvPlay');
  if (pvBar) pvBar.classList.toggle('is-paused', !!paused);
  if (pvPlay) {
    pvPlay.disabled = pb ? pb.disabled : false;
    pvPlay.setAttribute('aria-label', paused ? '播放' : '暂停');
    pvPlay.title = (paused ? '播放' : '暂停') + '（空格）';
  }
  showPlayState(paused);
}

function enablePause(on) {
  $('pause').disabled = !on;
  setPauseUI(mpvPaused);
}

/* （原「抽屉收起后恢复 mpv 画面层」的 drawerClosed 订阅已退役：
   层级翻转后网页常驻 mpv 之上，抽屉开关不再触碰画面层） */

/* ---------- 本模块对外暴露的菜单命令 ----------
   原生菜单只给个名字，实现在这里。新增菜单项时在对应模块登记即可，
   15-menu.js 不需要改（见 05-bus.js 的 cmds 说明）。 */
cmds.on('pause', () => $('pause').click());
cmds.on('retry', () => $('retry').click());
cmds.on('pip', togglePip);
cmds.on('settings', () => $('settingsBtn').click());
cmds.on('copy', () => {
  if (state.current) navigator.clipboard.writeText(absChannelUrl(state.current.url));
});
// 音量步长 5，与 ←→ 一致（菜单「播放 → 音量 ±」）
cmds.on('volup', () => applyVolume(Math.min(100, curVol() + 5), true));
cmds.on('voldown', () => applyVolume(Math.max(0, curVol() - 5), true));
