<script setup>
/* 播放信息条（B 版迁移 P3，2026-12-09）：.nowbar 的三块——当前台名 / 源切换 / 右侧控件。
 *
 * 与 Screen.vue 同一套约束：**全静态**，不引 ref，挂载一次后永不 patch。理由是这里被命令式
 * 写得更狠：
 *   - #now       26 处 textContent 直写（40-playback 起播、50-bindings 状态回写、80-watch）
 *   - #srcSwitch 由 renderSrcSwitch() 用 innerHTML='' 重造，按钮还是 createElement 出来的
 *   - 6 个控件里有 4 个的 hidden 由旧代码翻转（aiBtn 由 70-epg-ai、openVlc/openInfuse 由
 *     IS_IOS 分支、player 由 bridge 探测决定）
 *     ⚠️ 2026-12-12 起 aiBtn / watchBtn 已搬去顶栏（TopBar.vue），这里只剩 4 个。
 *     搬走的原因见 TopBar.vue 头部注释；命令式写入的路径一行没改 —— 它们只认 id。
 * 只要模板里出现响应式数据，一次 re-render 就会把这些「旧代码写的」状态抹回初始值。
 *
 * 结构上刻意保留原样：不再加 wrapper、不动 class 名——.nowbar 是 .stage 的 flex 子项，
 * CSS（含 body.fs-mode / 窄屏媒体查询）全靠这些 class 命中，改结构等于顺手改布局。
 *
 * 2026-12-12 第二次改（用户四条要求里的 3 / 4）：
 *   - 台名右侧加收藏星 `#nowFav`（实心 = 已收藏）。由 50-bindings 的 renderNowMeta() 填。
 *   - 中间改成「节目单图标 + 滚动节目名」：`#epgBtn`（原来在 .controls 里带文字）搬到这里、
 *     只留图标，左边就是它，右边是 `.prog-run` 的两份同文副本（滚动时无缝衔接）。
 *   - `.controls` 里只剩 VLC / Infuse / 外部播放器三个，`#player` 从「文字按钮」改成图标按钮。
 *     ⚠️ 随之而来：35-source-panel-ui 里那句 `btn.textContent = '用 X 打开'` 必须删掉，
 *     否则会把图标冲掉（改成只写 title / aria-label）。
 */
</script>

<template>
  <div class="now-main">
    <div class="now" id="now">未播放</div>
    <!-- 收藏状态（2026-12-12）：实心 = 已收藏，空心 = 未收藏。角色是按钮，点了会切收藏
         （与侧栏卡片上的 .fav 同一套语义与同一段 path 几何）。
         2026-12-12 二改：13 → 18px（用户原话「底部频道名称旁边的收藏图标可以放大一点」——
         上一次改错了对象，放大的是侧栏卡片里的星，这一颗才是他一直看的那颗）。
         容器 22 → 28，与相邻的 `.prog-ico`（24）不再同高，靠 .now-main 的 align-items:center 居中。 -->
    <button class="now-fav" id="nowFav" type="button" hidden
      title="收藏当前频道" aria-label="收藏当前频道" aria-pressed="false">
      <svg class="ico" width="18" height="18" viewBox="0 0 24 24" fill="none"
        stroke="currentColor" stroke-width="1.8" stroke-linejoin="round" aria-hidden="true"
      ><path d="M12 3.6 14.17 9.21 20.18 9.54 15.52 13.34 17.06 19.15 12 15.9 6.94 19.15 8.48 13.34 3.82 9.54 9.83 9.21z"/></svg>
    </button>
  </div>

  <!-- 中间：节目单入口 + 正在播的节目名（超宽才滚动）。
       两份 .pt 是同一段文本：不滚动时第二份 display:none，滚动时前后衔接成无缝循环。
       时长由 JS 按文本宽度算（40px/s），所以这里不写死 animation-duration。
       2026-12-28 P03 浮字无底：其后追加 .prog-meta（时刻 / 接下来 / 剩余）——
       仍是 .now-prog 内部的子节点，.nowbar 的四个直接子节点一个没动（stage.js 的
       nowbarKids 断言）。三个 span 的文案由 31-sources-ui.js 的 renderNowLine() 写，
       没节目时整个 .prog-meta 隐藏。 -->
  <div class="now-prog">
    <button id="epgBtn" class="prog-ico" type="button" title="节目单 / 回看（E）" aria-label="节目单">
      <svg class="ico" width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor"
        stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"
      ><path d="M4 6.5h9"/><path d="M4 12h14"/><path d="M4 17.5h7"/></svg>
    </button>
    <span class="prog-text" id="nowProgText"><span class="prog-run" id="nowProgRun"><span class="pt" id="nowProgA"></span><span class="pt" id="nowProgB" aria-hidden="true"></span></span></span>
    <span class="prog-meta" id="nowProgMeta" hidden>
      <span class="prog-sep" aria-hidden="true">·</span><span class="prog-time" id="nowTime"></span>
      <span class="prog-sep" aria-hidden="true">·</span><span class="prog-next" id="nowNext"></span>
      <span class="prog-rem" id="nowRem"></span>
    </span>
  </div>

  <div class="src-switch" id="srcSwitch"></div>

  <div class="controls">
    <!-- iOS 外部播放器：VLC/Infuse 内核全格式强容错，网页点频道一键跳转（App Store 免签）。
         这两个保留文字：图标是同一个三角形，去掉文字就分不清谁是谁（且只在 iOS 出现）。 -->
    <button id="openVlc" class="ctl" hidden title="用 VLC 播放">
      <span class="ctl-ico"><svg class="ico" width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M8.5 5.8v12.4L19 12z"/></svg></span><span class="ctl-label">VLC</span>
    </button>
    <button id="openInfuse" class="ctl" hidden title="用 Infuse 播放">
      <span class="ctl-ico"><svg class="ico" width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M8.5 5.8v12.4L19 12z"/></svg></span><span class="ctl-label">Infuse</span>
    </button>
    <!-- 外部播放器（macOS 探测到 IINA/VLC 才出现）：图标按钮，文案全在 title / aria-label 里 -->
    <button id="player" class="ctl primary ctl-sq" hidden title="用外部播放器打开" aria-label="用外部播放器打开">
      <svg class="ico" width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M14.5 4H20v5.5"/><path d="M20 4l-8.2 8.2"/><path d="M18.5 14.5V19a1.5 1.5 0 0 1-1.5 1.5H5.5A1.5 1.5 0 0 1 4 19V7.5A1.5 1.5 0 0 1 5.5 6H10"/></svg>
    </button>
  </div>
</template>
