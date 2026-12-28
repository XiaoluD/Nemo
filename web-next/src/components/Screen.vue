<script setup>
/* 播放画面区（B 版迁移 P3，2026-12-09）：#screen 的全部子节点。
 *
 * ⚠️ 这个组件**刻意做成全静态**：不引 ref、不绑任何响应式数据，Vue 挂载一次后永不 patch。
 * 原因不是偷懒，是这一片被旧代码命令式写得很深：
 *   - #now          26 处（40-playback / 50-bindings / 80-watch）
 *   - #video        27 处（播放/暂停/源切换/画中画）
 *   - #pause        17 处（键位、移动端、播放状态回写）
 *   - setOverlay()  自己 innerHTML='' 重造 #overlay 内部（00-core.js）
 *   - renderSrcSwitch() 自己 innerHTML='' 重造 #srcSwitch（40-playback.js）
 *   - 50-bindings 还往 #screen 里 appendChild 一个 OSD
 * 一旦模板里出现响应式数据，任何一次 re-render 都会把旧代码写的内容抹掉/de-dup，
 * 表现是「文案闪回初始值」「OSD 消失」「播放按钮状态错乱」这类很难查的回归。
 *
 * ★ 最要命的一条：#screen 这个 div **不能被重建**。mpv 层的位置由它决定：
 *   10-mpv-pip.js 的 startMpvRectWatch() 把 ResizeObserver 绑在 #screen 上，
 *   节点被替换 = observer 盯着一个已脱离文档的旧节点，画面不再跟窗口（半截/错位）。
 *   静态组件天然满足「挂载一次、节点不变」，这也是不引入 ref 的硬理由之一。
 *
 * 事件绑定仍然归 Vue（@click 等），因为挂载时节点已存在、绑定一次即长期有效；
 * 具体行为还是调旧函数，P3 只搬结构，不搬逻辑。
 */
</script>

<template>
  <video id="video" playsinline></video>
  <!-- 视频通话 PiP 小窗：开摄像头的人浮在节目画面上（原型第 3 屏），可拖拽 -->
  <div id="watchFloat" hidden></div>
  <!-- 一起看·共享画面：成员端在此渲染房主的播放器画面（解耦路线，保留兼容） -->
  <video id="watchShareVideo" playsinline hidden></video>
  <div class="watch-share-tag" id="watchShareTag" hidden>一起看 · 房主画面</div>
  <div class="play-state" id="playState"><div class="badge" id="playStateBadge"></div></div>
  <!-- 浮层：首屏空状态就是这三块，和 A 版静态标记一致。
       注意 setOverlay()（00-core.js）会用 innerHTML='' 重造内部，之后就只剩 title+sub——
       那是既有行为，P3 不改它；这里的初始内容只负责第一帧。 -->
  <div class="overlay" id="overlay">
    <div class="ov-ico">
      <svg width="26" height="26" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect x="2" y="4.5" width="20" height="15" rx="3"/><path d="M10 9.6v4.8l4.4-2.4z" fill="currentColor" stroke="none"/></svg>
    </div>
    <div class="ov-title">选一个频道开始</div>
    <div class="ov-sub">左侧挑选频道 · 视频流由本机直连源站</div>
    <!-- 首帧空状态说明书（2026-12-15 方案④）：与 setOverlay(...,keys=true) 追加的
         键位行同构；setOverlay 一旦调用会重造 #overlay，这段只负责第一帧。
         键位取自 core 的 KT_EMPTY_KEYS（单一数据源），这里写死是因为 Vue 模板
         不能引用模块常量且组件刻意全静态；改键位时记得两处同步。 -->
    <div class="ov-keys">
      <span><kbd>1 2 3</kbd> 数字跳台</span><span><kbd>↑ ↓</kbd> 换台</span>
      <span><kbd>E</kbd> 节目单</span><span><kbd>R</kbd> 重试</span>
    </div>
    <div class="ov-keys-hint">更多快捷键：点底栏 ? 或按 ? 查看</div>
  </div>
  <!-- 频道名角标：全屏时 nowbar 隐藏，频道名改显示在画面右上角（与 #now 同源，见 40-playback） -->
  <div class="screen-chip" id="screenChip" hidden></div>
  <!-- 画面内控制条（通用播放器做法）：暂停/音量/重试/画质/画中画/全屏集成到画面底部。
       按钮 id 与原先完全一致，50-bindings 的绑定不用改；自动隐藏逻辑见 pbWake。
       2026-12-12 五改（用户：「播放区这边也改造下，去掉文字，更换大一点的图标」）：
       五个按钮**全部只留图标**，统一 18px。
       2026-12-12 六改（用户：「可以模仿播放软件的标准图标吗？现在的太丑了，还加了个框，更丑了」）：
       上一版只去掉了文字，按钮还是 `.ctl` 的方框（1px 边框 + 面板底 + 阴影），
       五个框并排贴在画面上 = 一条工具栏，比带文字更难看。这一版按标准播放器重做：
         · **裸图标**：没有边框、没有底色、没有阴影，只有图形本身；
         · **36×36 的点击区 + 20px 的图形**，悬停时出现一个圆形半透明高亮；
         · 图形换成标准媒体字形 —— 暂停是**实心双竖条**、播放是**实心三角**、
           重试是环形箭头、画质是调节滑杆、画中画/全屏是标准 4 角与内嵌小窗。
       实心而不是描边：20px 下 1.8 描边的细节会糊成一团，标准播放器（YouTube / IINA /
       QuickTime）在两个传输键上都是实心块。 -->
  <div class="playbar" id="playbar">
    <!-- 回看时间轴（2026-12-27 回看进度条；2026-12-28 B15 重排）：
         只在播放回看（节目标题栏/节目指南里点已播节目，URL 带 playbacktime）时出现，
         hidden 由 10-mpv-pip 的 replayBarReset / replayBarHide 翻转，读数由 replayPaint 写。
         2026-12-28 用户从 player-bar-20 选 B15「回看时间轴」：
           · 三层结构：刻度层（#seekTicks，5 分钟一格 + 整/半点与首尾加长带时刻标签）→
             轨道层（.seek-rail：6px 轨 + 缓冲段 #seekBuf + 已播段 #seekFill + 16px 把手
             #seekThumb + 真正的拖动源 <input id=seekRange>）→ 底行读数
             （#seekCur「回看 · 20:21」/ #seekDur「20:55」）。
           · 拖动中的时刻气泡 <output id=seekBubble> 浮在栏上方，松手才 seek（沿用 50-bindings
             既有的 input/change 绑定：input 只预览，change 调 replaySeekTo）。
           · 位置/宽度全走 CSS 变量 --p（百分比，replayPaint 写）、--buf（缓冲段，先留 0%，
             原生 media 快照还没有 buffered 字段）。
         保持本组件「全静态」约束（不引 ref），所以这里只有骨架，值是命令式写进去的。
         结构上 #seekbar 仍是 #playbar 的子节点（#screen 直接子节点列表一字未动）。 -->
    <div class="seekbar" id="seekbar" hidden>
      <div class="seek-ticks" id="seekTicks" aria-hidden="true"></div>
      <div class="seek-rail" id="seekRail">
        <div class="seek-track"><span class="seek-buf" id="seekBuf"></span><span class="seek-fill" id="seekFill"></span></div>
        <span class="seek-thumb" id="seekThumb" aria-hidden="true"></span>
        <input class="seek-range" id="seekRange" type="range" min="0" max="10000" step="1" value="0"
          aria-label="回看进度" title="拖动调节回看进度">
      </div>
      <output class="seek-bubble" id="seekBubble" aria-hidden="true">0:00</output>
      <div class="seek-row">
        <span class="seek-t" id="seekCur">回看 · 0:00</span>
        <span class="seek-sep" aria-hidden="true">/</span>
        <span class="seek-t" id="seekDur">--:--</span>
      </div>
    </div>
    <button id="pause" class="ctl" disabled title="暂停 / 继续（空格）" aria-label="暂停">
      <svg width="20" height="20" viewBox="0 0 24 24" aria-hidden="true"><rect x="7" y="5" width="3.8" height="14" rx="1.7" fill="currentColor"/><rect x="13.2" y="5" width="3.8" height="14" rx="1.7" fill="currentColor"/></svg>
    </button>
    <!-- 重置（环形箭头）紧贴暂停键右侧（2026-12-13 用户要求）。
         原来它在弹性空档右边、和画质/画中画排在一起，被推到画面最右侧 ——
         但它的语义是「这一台重来一次」，属于**传输控制**，不是显示设置，
         和暂停是同一类动作，挨着放才找得到。 -->
    <button id="retry" class="ctl" title="重试当前频道" aria-label="重试">
      <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M19.4 12a7.4 7.4 0 1 1-2.17-5.23"/><path d="M19.4 4.4v5.2h-5.2"/></svg>
    </button>
    <div class="volwrap" id="volwrap">
      <span id="volico" role="button" tabindex="0" title="静音（M）" aria-label="静音"></span>
      <input id="vol" type="range" min="0" max="100" value="100" aria-label="音量">
    </div>
    <span class="pb-flex"></span>
    <button id="hqBtn" class="ctl" title="画质增强：关 → 标准 → 锐化（点击切换）" aria-label="画质增强" aria-pressed="false">
      <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" aria-hidden="true"><path d="M3.6 8h6.6M14.4 8h6M3.6 16h8.4M17.4 16h3"/><circle cx="12" cy="8" r="2.3" fill="currentColor" stroke="none"/><circle cx="15" cy="16" r="2.3" fill="currentColor" stroke="none"/></svg>
    </button>
    <button id="pipBtn" class="ctl" title="画中画：悬浮小窗边看边干活（⇧⌘P）" aria-label="画中画">
      <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="2.6" y="4.4" width="18.8" height="15.2" rx="2.6"/><rect x="12" y="12" width="7" height="5" rx="1.2" fill="currentColor" stroke="none"/></svg>
    </button>
    <button id="fullscreen" class="ctl" title="全屏 / 退出全屏（F）" aria-label="全屏">
      <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M9 3.6H5.4a1.8 1.8 0 0 0-1.8 1.8V9"/><path d="M15 3.6h3.6a1.8 1.8 0 0 1 1.8 1.8V9"/><path d="M20.4 15v3.6a1.8 1.8 0 0 1-1.8 1.8H15"/><path d="M3.6 15v3.6a1.8 1.8 0 0 0 1.8 1.8H9"/></svg>
    </button>
  </div>
  <!-- 流信息（2026-12-12）：画面右上角一枚图标，点开就是「这条流在放什么」的清单
       （源 / 协议 / 内核 / 画面 / 缓冲 / 中继 / 地址）。
       放在最后两个子节点，是为了让上面那 8 个既有节点的**顺序与数量**在快照里保持可读；
       面板本身仍是全静态空壳，内容由 50-bindings 在打开那一刻填一次（缓冲这类值每秒都变，
       挂响应式只会不断重画整棵子树，而这棵子树被旧代码按 id 抓着）。
       按钮与面板必须能被 #screen 的 click 处理器排除，否则点它 = 点画面 = 暂停。 -->
  <button id="streamInfoBtn" class="stream-info-btn" type="button"
    title="正在播放的流信息" aria-label="流信息" aria-expanded="false" aria-controls="streamInfoPop">
    <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="12" cy="12" r="9"/><path d="M12 11v5.5"/><circle cx="12" cy="7.9" r="1.05" fill="currentColor" stroke="none"/></svg>
  </button>
  <div class="stream-info" id="streamInfoPop" role="dialog" aria-label="正在播放的流信息" hidden></div>
</template>
