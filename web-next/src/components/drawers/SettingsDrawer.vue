<script setup>
/* 设置面板（B 版迁移 P4，2026-12-09；2026-12-12 十改改成「左侧分类栏 + 右侧内容」；
 * 2026-12-16 SET-VIEW 改成主界面视图 + 预约/录制归位；2026-12-16 SET-V2 重划信息架构）
 *
 * SET-V2（原型 06 方案 B + 07 方案 C + 05 方案 A 搜索条，用户 2026-12-16 拍板）：
 *   - 7 类重划（按任务不按模块）：外观 / 播放与频道 / 录制与预约 / 智能 / 快捷键 /
 *     数据与更新 / 关于；原「通用」页拆散到 播放与频道（续播/收藏/排序）+ 快捷键 + 数据与更新；
 *     「连接」更名「智能」；「关于」只留版本与功能一览，更新开关并入「数据与更新」。
 *   - 深度分层：日常项直出；技术/低频项收进 <details class="adv">（默认折叠，summary 写明里面有什么）；
 *     破坏性操作隔离到 .danger-zone（导入覆盖 / 清除一起看地址 / 恢复全部默认）。
 *   - 影响范围从每行的「影响：…」收成页头 chips（.pane-chips）；设置搜索框在面板头（#setSearch）。
 *   - 每行 ↺ 恢复默认、「已改动 N 项 · 全部恢复默认」条、单项重置由 17-settings-ui.js 运行期注入
 *     （本模板保持全静态，故不写进模板）。
 *
 * 本组件的模板**绝大多数从 web/index.html 原样抽出来的**，一个字符都没改：
 * class / id / hidden 初值 / 行内 style 全是旧代码按 id 取值在用的契约
 * （工具/单测：tools/smoke/drawers-shape.js 与基线 tools/test/fixtures/drawers.json
 *   逐节点比对）。
 *
 * 为什么全静态、不引 ref：
 *   - scrim 的 hidden 由 00-core.js 的 openDrawer/closeDrawer 翻转，不是数据驱动；
 *   - 抽屉内的容器（#srcList / #aiPresets …）由旧代码 innerHTML='' 重造；
 *   - 控件状态（.seg 的 .on、.switch 的 aria-checked）由旧代码逐个改写。
 * 只要模板里出现响应式数据，一次 re-render 就会把这些命令式写入抹回初始值。
 * **分类切换 / 搜索 / 折叠 / 重置因此都不用 Vue**：它在 17-settings-ui.js 里，
 * 只翻 .on、hidden、open 等类/属性，和上面那批命令式写入是同一套语言。
 *
 * 挂载方式：index.html 保留 <div class="settings-scrim" id="settingsScrim" hidden></div> 作为
 * 挂载点，本组件只渲染它的**子节点**。外壳节点连同 id/class/hidden 完全由 HTML 持有，
 * 因此 openDrawer 那句 el.hidden = false 作用的对象与迁移前是同一个。
 */
</script>

<template>
  <div class="settings settings-tabbed" role="dialog" aria-label="设置">
    <div class="settings-head">
      <!-- 2026-12-16：返回胶囊 + 标题收进 .set-head-side，宽度 = 左侧分类栏（--set-nav-w），
           让后面的搜索框左缘正好落在分类栏右缘（用户要求对齐）。 -->
      <div class="set-head-side">
        <button type="button" class="btn settings-back" id="settingsClose" aria-label="返回播放">
          <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M15 18l-6-6 6-6"/></svg>
          返回播放
        </button>
        <span class="settings-title">设置</span>
      </div>
      <div class="set-search">
        <svg class="set-search-ico" width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" aria-hidden="true"><circle cx="11" cy="11" r="7"/><path d="m21 21-4.3-4.3"/></svg>
        <input id="setSearch" type="search" placeholder="搜索设置项，如 提醒 / 图标 / 一起看" aria-label="搜索设置项" autocomplete="off" spellcheck="false">
        <button type="button" class="set-search-clear" id="setSearchClear" aria-label="清空搜索" hidden>
          <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true"><path d="M6 6l12 12M18 6L6 18"/></svg>
        </button>
      </div>
      <span class="set-search-count" id="setSearchCount" hidden></span>
      <span class="settings-view-hint">点齿轮或按 <span class="k-mac">⌘,</span><span class="k-win">Ctrl+,</span> 进来，Esc 回播放 · 改动即时生效并保存</span>
    </div>

    <div class="set-shell">
      <!-- 左侧分类栏。role=tablist + aria-selected 是这类导航的无障碍口径（读屏报「设置分类」）。
           7 类（SET-V2）：日常 5 项 + 系统 2 项；不放旧位置对照（用户 2026-12-16：删掉「原外观」等字眼）。 -->
      <nav class="set-nav" id="setNav" role="tablist" aria-label="设置分类">
        <div class="nav-cap" role="presentation">日常</div>
        <button type="button" class="on" data-stab="appearance" role="tab" aria-selected="true">
          <svg class="nav-ico" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" aria-hidden="true"><circle cx="12" cy="12" r="4"/><path d="M12 2v2M12 20v2M4.9 4.9l1.4 1.4M17.7 17.7l1.4 1.4M2 12h2M20 12h2M4.9 19.1l1.4-1.4M17.7 6.3l1.4-1.4"/></svg>
          <span class="nav-t">外观</span>
        </button>
        <button type="button" data-stab="play" role="tab" aria-selected="false">
          <svg class="nav-ico" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M8 5.5v13l11-6.5z"/></svg>
          <span class="nav-t">播放与频道</span>
        </button>
        <button type="button" data-stab="rec" role="tab" aria-selected="false">
          <svg class="nav-ico" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" aria-hidden="true"><circle cx="12" cy="12" r="8"/><circle cx="12" cy="12" r="3" fill="currentColor" stroke="none"/></svg>
          <span class="nav-t">录制与预约</span>
        </button>
        <button type="button" data-stab="smart" role="tab" aria-selected="false">
          <svg class="nav-ico" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M12 3l1.8 5.2L19 10l-5.2 1.8L12 17l-1.8-5.2L5 10l5.2-1.8z"/></svg>
          <span class="nav-t">智能</span>
        </button>
        <button type="button" data-stab="keys" role="tab" aria-selected="false">
          <svg class="nav-ico" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="3" y="6" width="18" height="12" rx="2"/><path d="M7 10h.01M11 10h.01M15 10h.01M7 14h10"/></svg>
          <span class="nav-t">快捷键</span>
        </button>
        <div class="nav-cap" role="presentation">系统</div>
        <button type="button" data-stab="data" role="tab" aria-selected="false">
          <svg class="nav-ico" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M4 7c0-1.7 3.6-3 8-3s8 1.3 8 3-3.6 3-8 3-8-1.3-8-3z"/><path d="M4 7v5c0 1.7 3.6 3 8 3s8-1.3 8-3V7"/><path d="M4 12v5c0 1.7 3.6 3 8 3s8-1.3 8-3v-5"/></svg>
          <span class="nav-t">数据与更新</span>
        </button>
        <button type="button" data-stab="about" role="tab" aria-selected="false">
          <svg class="nav-ico" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" aria-hidden="true"><circle cx="12" cy="12" r="9"/><path d="M12 11v5M12 8h.01"/></svg>
          <span class="nav-t">关于</span>
        </button>
      </nav>

      <div class="settings-body">

        <!-- ══ 外观 ═══════════════════════════════════════════════════════ -->
        <div class="spane" data-spane="appearance">
          <div class="pane-head">
            <div class="pane-title">外观</div>
            <div class="pane-desc">配色与明暗是两条独立轴：配色决定色相冷暖，明暗决定底色深浅；<span class="k-mac">Dock 图标</span><span class="k-win">任务栏图标</span>在浅色 / 深色下各选各的（都有 8 个可选）。</div>
            <div class="pane-chips" aria-label="这一页影响哪里">
              <span class="scope-chip">影响：整个应用</span><span class="scope-chip"><span class="k-mac">Dock 图标</span><span class="k-win">任务栏图标</span></span><span class="scope-chip">左侧频道栏</span>
            </div>
          </div>
          <div class="settings-section">
            <div class="row">
              <!-- 2026-12-13 十五改：配色（皮肤）与明暗是**两条正交的轴** ——
                   皮肤 = 默认/石墨/宣纸（决定色相与冷暖），明暗 = 浅色/深色/跟随系统。
                   合成一档六个值的话，「跟随系统」就会问「系统切深色时用哪个皮肤」，
                   这个问题无解。落地见 theme.css 的 html[data-skin=...] 两段。
                   SET-V2：行内 scope-tag 收进页头 chips；主题/配色/明暗/密度直出，Dock 图标收高级。 -->
              <div class="row-label">配色<em>默认＝中性灰；石墨＝冷灰、层次更硬；宣纸＝米黄纸感、赭红点缀</em></div>
              <div class="seg" id="setSkin">
                <button data-v="default">默认</button>
                <button data-v="graphite">石墨</button>
                <button data-v="paper">宣纸</button>
              </div>
            </div>
            <div class="row">
              <div class="row-label">明暗<em>浅色为默认，可选跟随系统</em></div>
              <div class="seg" id="setTheme">
                <button data-v="light">浅色</button>
                <button data-v="dark">深色</button>
                <button data-v="system">跟随系统</button>
              </div>
            </div>
            <div class="row">
              <div class="row-label">频道列表密度<em>紧凑时行高更小，一屏能多看几行</em></div>
              <div class="seg" id="setDensity">
                <button data-v="normal">标准</button>
                <button data-v="compact">紧凑</button>
              </div>
            </div>
          </div>
          <!-- 应用图标（2026-12-15 自选，用户：「在设置——外观里面加一个选项，支持用户自定义
               选择应用图标…」；同日三改浅/深两行同屏、各选各的）。
               SET-V2：低频项收进高级折叠；按钮里只留图，不带文字（logo-local 契约：
               #setAppIconLight 与 #setAppIconDark 之间不得出现 <span）。
               2026-12-16：两行各 8 个（4 组 × 浅/深图稿），浅色 / 深色主题下都能任选其一；
               键值改为图稿 id（g0-light … g3-dark），旧值 g0..g3 由 01-settings.js 迁移。 -->
          <details class="adv" id="advAppIcon">
            <summary>
              <span class="adv-car" aria-hidden="true"><svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M9 6l6 6-6 6"/></svg></span>
              <span class="adv-t">高级设置</span>
              <span class="adv-sub"><span class="k-mac">Dock 图标</span><span class="k-win">任务栏图标</span>（8 个图标，浅色 / 深色各选一个）</span>
              <span class="adv-hint">通常不用动</span>
            </summary>
            <div class="settings-section">
              <div class="row">
                <div class="row-label">应用图标 · 浅色<em>浅色界面下 Dock / 任务栏显示的图标，8 个里任选一个（默认「满屏大鱼 · 浅色」：20 浅水气泡 + 左上柔光）</em></div>
                <div class="seg icon-seg" id="setAppIconLight">
                  <button type="button" data-v="g0-light" title="经典 · 浅色：18 水波 + 三竖条"><img data-icon="g0-light" alt=""></button>
                  <button type="button" data-v="g0-dark" title="经典 · 深色：A11"><img data-icon="g0-dark" alt=""></button>
                  <button type="button" data-v="g1-light" title="满屏大鱼 · 浅色：20 浅水气泡 + 左上柔光"><img data-icon="g1-light" alt=""></button>
                  <button type="button" data-v="g1-dark" title="满屏大鱼 · 深色：03 松石墨绿 + 左上柔光"><img data-icon="g1-dark" alt=""></button>
                  <button type="button" data-v="g2-light" title="像素小丑鱼 · 浅色：20 浅水气泡 + 耳机"><img data-icon="g2-light" alt=""></button>
                  <button type="button" data-v="g2-dark" title="像素小丑鱼 · 深色：13 深海微光 · 耳机"><img data-icon="g2-dark" alt=""></button>
                  <button type="button" data-v="g3-light" title="06×13 夜空 · 浅色：06 耳机 + 20 浅水气泡"><img data-icon="g3-light" alt=""></button>
                  <button type="button" data-v="g3-dark" title="06×13 夜空 · 深色：06×13 组合稿"><img data-icon="g3-dark" alt=""></button>
                </div>
              </div>
              <div class="row">
                <!-- 这一行夹在 #setAppIconLight 与 #setAppIconDark 之间：logo-local 契约要求这段不许出现 span 标签
                     （图标按钮只留 img），所以两端措辞写在一起「Dock / 任务栏」，不用 k-mac / k-win 双写 -->
                <div class="row-label">应用图标 · 深色<em>深色界面下 Dock / 任务栏显示的图标，8 个里任选一个（默认「满屏大鱼 · 深色」：03 松石墨绿 + 左上柔光）</em></div>
                <div class="seg icon-seg" id="setAppIconDark">
                  <button type="button" data-v="g0-light" title="经典 · 浅色：18 水波 + 三竖条"><img data-icon="g0-light" alt=""></button>
                  <button type="button" data-v="g0-dark" title="经典 · 深色：A11"><img data-icon="g0-dark" alt=""></button>
                  <button type="button" data-v="g1-light" title="满屏大鱼 · 浅色：20 浅水气泡 + 左上柔光"><img data-icon="g1-light" alt=""></button>
                  <button type="button" data-v="g1-dark" title="满屏大鱼 · 深色：03 松石墨绿 + 左上柔光"><img data-icon="g1-dark" alt=""></button>
                  <button type="button" data-v="g2-light" title="像素小丑鱼 · 浅色：20 浅水气泡 + 耳机"><img data-icon="g2-light" alt=""></button>
                  <button type="button" data-v="g2-dark" title="像素小丑鱼 · 深色：13 深海微光 · 耳机"><img data-icon="g2-dark" alt=""></button>
                  <button type="button" data-v="g3-light" title="06×13 夜空 · 浅色：06 耳机 + 20 浅水气泡"><img data-icon="g3-light" alt=""></button>
                  <button type="button" data-v="g3-dark" title="06×13 夜空 · 深色：06×13 组合稿"><img data-icon="g3-dark" alt=""></button>
                </div>
              </div>
            </div>
          </details>
        </div>

        <!-- ══ 播放与频道 ═════════════════════════════════════════════════ -->
        <!-- SET-V2：原「通用」的续播/收藏/排序 + 原「播放」的内核与源。
             画质增强直出；硬件解码与播放源收高级（解码器/源管理对稳定性有影响）。
             #setPlaySection 仍是无内嵌内核时整块隐藏的落点（bindSettingsUI）；#setHwdecBox
             是拆出来的高级块，同处一并隐藏。 #setSrcSection 被 openSourcePanel 滚动定位。 -->
        <div class="spane" data-spane="play" hidden>
          <div class="pane-head">
            <div class="pane-title">播放与频道</div>
            <div class="pane-desc">打开应用时的行为、左侧频道栏的显示规则、播放内核的取舍，以及频道清单的来源。</div>
            <div class="pane-chips" aria-label="这一页影响哪里">
              <span class="scope-chip">影响：主界面播放区</span><span class="scope-chip">左侧频道栏</span><span class="scope-chip">播放画面</span><span class="scope-chip">播放源</span>
            </div>
          </div>
          <div class="settings-section">
            <div class="section-label">启动与列表</div>
            <div class="row">
              <div class="row-label">启动时自动打开上次观看的节目<em>记得「上一次播的是哪个台」，下次打开直接续播</em></div>
              <button class="switch" id="setResume" role="switch" aria-checked="true"><span></span></button>
            </div>
            <div class="row">
              <div class="row-label">只看收藏<em>开启后所有分类都只显示已收藏的台</em></div>
              <button class="switch" id="setFavOnly" role="switch" aria-checked="false"><span></span></button>
            </div>
            <div class="row">
              <div class="row-label">频道按名称排序<em>默认保持清单原始顺序；开启后列表按频道名排序方便查找</em></div>
              <button class="switch" id="setNameSort" role="switch" aria-checked="false"><span></span></button>
            </div>
          </div>
          <div class="settings-section" id="setPlaySection">
            <div class="section-label">播放内核</div>
            <div class="row">
              <div class="row-label">画质增强<em>标准＝高质量缩放＋去色带；锐化＝再加边缘锐化，更利落但低码率下可能放大块效应</em></div>
              <div class="seg" id="setHq">
                <button data-v="off">关</button>
                <button data-v="std">标准</button>
                <button data-v="sharp">锐化</button>
              </div>
            </div>
          </div>
          <details class="adv" id="setHwdecBox">
            <summary>
              <span class="adv-car" aria-hidden="true"><svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M9 6l6 6-6 6"/></svg></span>
              <span class="adv-t">高级设置</span>
              <span class="adv-sub">硬件解码</span>
              <span class="adv-hint">可能影响稳定性</span>
            </summary>
            <div class="settings-section">
              <div class="row">
                <div class="row-label">硬件解码<em>VideoToolbox，关掉可规避个别源的解码崩溃</em></div>
                <button class="switch" id="setHwdec" role="switch" aria-checked="true"><span></span></button>
              </div>
            </div>
          </details>
          <details class="adv" id="advSources">
            <summary>
              <span class="adv-car" aria-hidden="true"><svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M9 6l6 6-6 6"/></svg></span>
              <span class="adv-t">高级设置</span>
              <span class="adv-sub">播放源（自定义源与更新）</span>
              <span class="adv-hint">通常不用动</span>
            </summary>
            <div class="settings-section" id="setSrcSection">
              <div class="section-label">播放源</div>
              <!-- 源列表由 app.js 的 renderSourceList() 动态生成：每行是「名称 + 内置/自定义标签 +
                   频道数 + 启用开关」，自定义源多一个删除键（两次点击确认，见源码注释） -->
              <div class="src-list" id="srcList"></div>
              <div class="row src-add-row">
                <div class="row-label">自定义源<em>粘贴 m3u 链接即可，分类按清单里的 group-title 走，排序靠前</em></div>
                <button class="btn" id="srcAddToggle">＋ 添加自定义源</button>
              </div>
              <div class="src-form" id="srcForm" hidden>
                <input id="srcName" aria-label="源名称" class="src-input" type="text" maxlength="24" autocomplete="off"
                       placeholder="源名称，例如「我的地方台」">
                <input id="srcUrl" aria-label="m3u 链接地址" class="src-input" type="url" autocomplete="off" spellcheck="false"
                       placeholder="m3u 链接，http:// 或 https:// 开头">
                <div class="src-form-foot">
                  <span class="src-msg" id="srcMsg"></span>
                  <button class="btn" id="srcCancel">取消</button>
                  <button class="btn ok" id="srcSubmit">添加</button>
                </div>
              </div>
              <div class="row">
                <div class="row-label">更新播放源<em>重新拉取频道清单并实测，剔除播不了的频道。侧栏「频道」行头那颗键是同一个动作，状态共用一份</em></div>
                <button class="btn" id="setUpdateSources">立即更新</button>
              </div>
            </div>
          </details>
        </div>

        <!-- ══ 录制与预约 ═════════════════════════════════════════════════ -->
        <!-- 2026-12-16 SET-VIEW（原型 ④ 预约/录制归位）：这一页只留「以后都这样」的配置。
             SET-V2：默认行为（格式 / 默认时长 / 开播前提醒）直出，保存位置与压缩收高级。
             ⚠️ 本页保留的 id 一个都不能改名：60-rec.js 的 setupRecording() 按 id 绑定；
             #recOpenTasks 由 17-settings-ui.js 绑定（关设置 → openNotifyDrawer('rec')）。 -->
        <div class="spane" data-spane="rec" hidden>
          <div class="pane-head">
            <div class="pane-title">录制与预约</div>
            <div class="pane-desc">这里只放「以后都这样」的默认值；这一次要录 / 要预约的操作和清单在侧栏铃铛「我的任务」。</div>
            <div class="pane-chips" aria-label="这一页影响哪里">
              <span class="scope-chip">影响：录制文件</span><span class="scope-chip">新建录制</span><span class="scope-chip">预约提示</span>
            </div>
          </div>
          <div class="settings-section">
            <div class="section-label">默认行为</div>
            <div class="row">
              <div class="row-label">保存格式<em>mp4 无损转封装；ts 原样流拷贝，零 CPU</em></div>
              <div class="seg" id="recFormat">
                <button data-v="mp4">mp4</button>
                <button data-v="ts">ts</button>
              </div>
            </div>
            <div class="row">
              <div class="row-label">默认录制时长<em>立即录制、新建定时录制时的初始档位</em></div>
              <div class="seg" id="setRecDur">
                <button type="button" data-v="0">不限</button>
                <button type="button" data-v="30">30 分</button>
                <button type="button" data-v="60">1 时</button>
                <button type="button" data-v="120">2 时</button>
              </div>
            </div>
            <div class="row">
              <div class="row-label">开播前提醒<em>预约节目开播前多久提示；不提醒时到点直接自动切台</em></div>
              <div class="seg" id="setBookRemind">
                <button type="button" data-v="0">不提醒</button>
                <button type="button" data-v="3">3 分钟</button>
                <button type="button" data-v="5">5 分钟</button>
              </div>
            </div>
            <div class="rec-task-note">
              <div class="rec-task-title">任务清单去哪了</div>
              <div class="rec-task-desc">待播预约与录制任务的清单和操作（新建 / 取消 / 停止）都在侧栏铃铛的「我的任务」面板里；节目指南的节目行上也能直接预约。</div>
              <button type="button" class="btn" id="recOpenTasks">打开我的任务 →</button>
            </div>
          </div>
          <details class="adv" id="advRecStorage">
            <summary>
              <span class="adv-car" aria-hidden="true"><svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M9 6l6 6-6 6"/></svg></span>
              <span class="adv-t">高级设置</span>
              <span class="adv-sub">保存位置 · 录制后压缩</span>
              <span class="adv-hint">通常不用动</span>
            </summary>
            <div class="settings-section">
              <div class="row">
                <div class="row-label">保存位置<em id="recDirLabel">~/Downloads/Movies/摸鱼录制/按频道分目录</em></div>
                <div class="ai-test-row">
                  <button class="btn" id="recPickDirBtn">更改…</button>
                  <button class="btn" id="recDirResetBtn" hidden>恢复默认</button>
                </div>
              </div>
              <div class="row">
                <div class="row-label">录制后压缩<em>HEVC 1080p 硬件转码，体积约减半；需等转码完成，画质略有折损</em></div>
                <button class="switch" id="recCompress" role="switch" aria-checked="false"><span></span></button>
              </div>
            </div>
          </details>
        </div>

        <!-- ══ 智能（原「连接」） ═══════════════════════════════════════════ -->
        <!-- SET-V2：AI 节目管家直出（#setAiSection 仍由 70-epg-ai.js 按可用性显示）；
             一起看 / 中继地址收进高级折叠；「清除」是停用类操作，独立红色危险区（#epClear 从表单脚移到那里，
             绑定仍按 id，bindEndpointSection 不受影响）。 -->
        <div class="spane" data-spane="smart" hidden>
          <div class="pane-head">
            <div class="pane-title">智能</div>
            <div class="pane-desc">需要联网的功能：AI 节目管家（OpenAI 兼容接口）、一起看（房间服务与邀请网页地址）与央视频中继。密钥与地址只存在本机。</div>
            <div class="pane-chips" aria-label="这一页影响哪里">
              <span class="scope-chip">影响：AI 节目管家</span><span class="scope-chip">一起看</span><span class="scope-chip">央视频中继</span>
            </div>
          </div>
          <div class="settings-section" id="setAiSection" hidden>
            <div class="section-label">AI 节目管家</div>
            <div class="row">
              <div class="row-label">服务商预设<em>选中自动填地址和默认模型，可再手改</em></div>
              <div class="ai-presets" id="aiPresets"></div>
            </div>
            <div class="row">
              <div class="row-label">接口地址<em>OpenAI 兼容接口，如 https://api.example.com/v1</em></div>
              <input id="aiUrl" aria-label="AI 接口地址" class="src-input" type="url" autocomplete="off" spellcheck="false"
                     placeholder="https://…/v1" style="max-width:220px">
            </div>
            <div class="row">
              <div class="row-label">API Key<em>留在本机，不随配置导出</em></div>
              <input id="aiKey" aria-label="AI 接口密钥" class="src-input" type="password" autocomplete="off"
                     placeholder="sk-…" style="max-width:220px">
            </div>
            <div class="row">
              <div class="row-label">模型名<em>会结合全量节目单回答，并可一键创建录制任务</em></div>
              <input id="aiModel" aria-label="AI 模型名称" class="src-input" type="text" autocomplete="off"
                     placeholder="如 deepseek-chat / glm-4-flash" style="max-width:220px">
            </div>
            <div class="row">
              <div class="row-label">连通性<em>发一条测试消息验证地址/Key/模型是否可用</em></div>
              <div class="ai-test-row">
                <button class="btn" id="aiTestBtn">测试连接</button>
                <button class="btn ok" id="aiSaveBtn">保存</button>
              </div>
              <div class="ai-test-status" id="aiTestStatus"></div>
            </div>
          </div>
          <details class="adv" id="advWatch">
            <summary>
              <span class="adv-car" aria-hidden="true"><svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M9 6l6 6-6 6"/></svg></span>
              <span class="adv-t">高级设置</span>
              <span class="adv-sub">一起看与中继地址</span>
              <span class="adv-hint">通常不用动</span>
            </summary>
            <div class="settings-section" id="setEndpointSection">
              <div class="section-label">服务端点</div>
              <!-- 2026-12-08：这些地址因机而异，不能写进源码（也进不了 git）。
                   设置面板是唯一入口 —— 改完立即生效，不需要重启 App。
                   2026-12-20：源码里最后两处个人地址（一起看网页地址 / 央视频中继）
                   也改成配置项，和一起看服务地址共用这一个表单与保存按钮。 -->
              <div class="row">
                <div class="row-label">一起看服务地址
                  <em>token 签发 / 房间服务地址；可填自建 watch-svc（http://host:7882）或 LiveKit Cloud 的 Worker（https://…workers.dev）。留空＝该功能停用</em>
                </div>
              </div>
              <div class="src-form" id="epForm">
                <input id="epWatchApi" aria-label="一起看服务地址" class="src-input" type="url"
                       autocomplete="off" spellcheck="false" placeholder="http://… 或 https://…">
              </div>
              <div class="row">
                <div class="row-label">一起看网页地址
                  <em>邀请链接的网页基址（如 https://watch.example.com，拼成 /?watch=房间码）。留空＝ https 页面用同源地址，其余情况邀请只发房间码</em>
                </div>
              </div>
              <div class="src-form">
                <input id="epWatchWeb" aria-label="一起看网页地址" class="src-input" type="url"
                       autocomplete="off" spellcheck="false" placeholder="https://…">
              </div>
              <div class="row">
                <div class="row-label">央视频中继地址
                  <em>网页版播央视频时的中继前缀（如 https://relay.example.com/akira/relay，映射为 …/ysp-频道.m3u8）。留空＝不改写央视频地址</em>
                </div>
              </div>
              <div class="src-form">
                <input id="epYspRelay" aria-label="央视频中继地址" class="src-input" type="url"
                       autocomplete="off" spellcheck="false" placeholder="https://…/akira/relay">
                <div class="src-form-foot">
                  <span class="src-msg" id="epMsg" role="status" aria-live="polite"></span>
                  <button class="btn ok" id="epSave">保存</button>
                </div>
              </div>
            </div>
          </details>
          <div class="danger-zone">
            <div class="danger-title">
              <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M12 4l9 16H3z"/><path d="M12 10v4M12 17h.01"/></svg>
              清除操作
            </div>
            <div class="settings-section">
              <div class="row">
                <div class="row-label">清除一起看地址<em>停用「一起看」，之后需要重新填地址并保存</em></div>
                <button class="btn danger" id="epClear" type="button">清除</button>
              </div>
            </div>
          </div>
        </div>

        <!-- ══ 快捷键（原「通用」底部的键位表） ═════════════════════════════ -->
        <!-- SET-V2：B 方案把键位表从通用页底部独立成页，按场景分组。
             icons.lint 白名单字符：⌘ ⇧ ↑ ↓ ← → – … ·；不要引入其它字形。 -->
        <div class="spane" data-spane="keys" hidden>
          <div class="pane-head">
            <div class="pane-title">快捷键</div>
            <div class="pane-desc">原先塞在通用页底部的整张键位表独立成页；开关只管网页层，<span class="k-mac">⌘ 系列由系统菜单栏接管</span><span class="k-win">Ctrl 组合键由系统菜单接管</span>。</div>
            <div class="pane-chips" aria-label="这一页影响哪里">
              <span class="scope-chip">影响：整个应用</span>
            </div>
          </div>
          <div class="settings-section">
            <div class="row">
              <div class="row-label">启用键盘快捷键<em>输入框聚焦时不生效，不影响打字和搜索；<span class="k-mac">⌘ 系列</span><span class="k-win">Ctrl 组合键</span>不受此开关影响</em></div>
              <button class="switch" id="setHotkeys" role="switch" aria-checked="true"><span></span></button>
            </div>
          </div>
          <div class="settings-section">
            <div class="section-label">键位一览</div>
            <div class="kb-grid">
              <div class="kb-grp">
                <div class="kb-grp-t">播放</div>
                <div class="kb-row"><span class="kb-name">暂停 / 继续</span><span class="kb-keys"><span class="kbd">空格</span></span></div>
                <div class="kb-row"><span class="kb-name">暂停 / 继续（菜单）</span><span class="kb-keys"><span class="kbd"><span class="k-mac">⌘P</span><span class="k-win">Ctrl+P</span></span></span></div>
                <div class="kb-row"><span class="kb-name">音量 ±5</span><span class="kb-keys"><span class="kbd">←</span><span class="kbd">→</span></span></div>
                <div class="kb-row"><span class="kb-name">音量 ±5（菜单）</span><span class="kb-keys"><span class="kbd"><span class="k-mac">⌘=</span><span class="k-win">Ctrl+=</span></span><span class="kbd"><span class="k-mac">⌘-</span><span class="k-win">Ctrl+-</span></span></span></div>
                <div class="kb-row"><span class="kb-name">静音</span><span class="kb-keys"><span class="kbd">M</span></span></div>
                <div class="kb-row"><span class="kb-name">全屏</span><span class="kb-keys"><span class="kbd">F</span></span></div>
                <div class="kb-row"><span class="kb-name">重试</span><span class="kb-keys"><span class="kbd">R</span></span></div>
              </div>
              <div class="kb-grp">
                <div class="kb-grp-t">频道与窗口</div>
                <div class="kb-row"><span class="kb-name">上 / 下一台</span><span class="kb-keys"><span class="kbd">↑</span><span class="kbd">↓</span></span></div>
                <div class="kb-row"><span class="kb-name">数字连按切台</span><span class="kb-keys"><span class="kbd">1</span>–<span class="kbd">9</span><span class="kbd">0</span></span></div>
                <div class="kb-row"><span class="kb-name">查找频道</span><span class="kb-keys"><span class="kbd"><span class="k-mac">⌘F</span><span class="k-win">Ctrl+F</span></span></span></div>
                <div class="kb-row"><span class="kb-name">画中画</span><span class="kb-keys"><span class="kbd"><span class="k-mac">⇧⌘P</span><span class="k-win">Shift+Ctrl+P</span></span></span></div>
                <div class="kb-row"><span class="kb-name">收藏当前</span><span class="kb-keys"><span class="kbd"><span class="k-mac">⇧⌘D</span><span class="k-win">Shift+Ctrl+D</span></span></span></div>
                <div class="kb-row"><span class="kb-name">录制任务</span><span class="kb-keys"><span class="kbd"><span class="k-mac">⇧⌘T</span><span class="k-win">Shift+Ctrl+T</span></span></span></div>
                <div class="kb-row"><span class="kb-name">AI 管家</span><span class="kb-keys"><span class="kbd"><span class="k-mac">⇧⌘A</span><span class="k-win">Shift+Ctrl+A</span></span></span></div>
                <div class="kb-row"><span class="kb-name">一起看</span><span class="kb-keys"><span class="kbd"><span class="k-mac">⇧⌘W</span><span class="k-win">Shift+Ctrl+W</span></span></span></div>
                <div class="kb-row"><span class="kb-name">节目指南</span><span class="kb-keys"><span class="kbd"><span class="k-mac">⇧⌘G</span><span class="k-win">Shift+Ctrl+G</span></span></span></div>
              </div>
            </div>
          </div>
        </div>

        <!-- ══ 数据与更新（原「通用」配置文件 + 原「关于」更新） ══════════════ -->
        <!-- SET-V2：导出备份/显示位置直出；「导入并覆盖」会覆盖全部设置与收藏 → 红色危险区；
             「恢复全部默认设置」同区（#setResetAll，两次点击确认）；底栏还有一条常驻的
             「已改动 N 项 · 全部恢复默认」（#resetAllBar，17-settings-ui 注入，模板静态不写）。 -->
        <div class="spane" data-spane="data" hidden>
          <div class="pane-head">
            <div class="pane-title">数据与更新</div>
            <div class="pane-desc">配置的备份、迁移与恢复都收在这一页；更新策略和版本检查放在一起。</div>
            <div class="pane-chips" aria-label="这一页影响哪里">
              <span class="scope-chip">影响：应用配置</span><span class="scope-chip">应用更新</span>
            </div>
          </div>
          <div class="settings-section">
            <div class="section-label">配置文件</div>
            <!-- 配置文件（2026-12-12 十四改）：真正的持久化在 32-prefs-domain（写
                 ~/Library/Application Support/IPTVWeb/playlists/user-prefs.json），这里给出口：
                 导出… → 系统「存储为」；导入… → 系统「打开」并覆盖（在危险区）；
                 显示位置 → 访达里选中。路径由 17-settings-ui 的 syncConfigPath() 填。 -->
            <div class="row">
              <div class="row-label">配置文件<em>设置与收藏都存在这里，更新应用不会覆盖</em></div>
              <div class="cfg-actions">
                <span class="cfg-path" id="cfgPath">—</span>
                <button class="btn" id="cfgExport" type="button">导出…</button>
                <button class="btn" id="cfgReveal" type="button">显示位置</button>
              </div>
            </div>
          </div>
          <div class="settings-section">
            <div class="section-label">更新</div>
            <div class="row">
              <div class="row-label">启动时自动检查更新<em>有新版本时在顶栏提示</em></div>
              <button class="switch" id="setAutoCheck" role="switch" aria-checked="true"><span></span></button>
            </div>
            <div class="row">
              <div class="row-label">自动下载并安装更新<em>下载完成后自动换包重启，无需手动确认</em></div>
              <button class="switch" id="setAutoInstall" role="switch" aria-checked="true"><span></span></button>
            </div>
            <div class="row">
              <div class="row-label">当前版本<em>检查是否有新版本；有新版本时可点「跳过此版本」不再提示它（更高版本仍会提示）</em></div>
              <div class="cfg-actions">
                <button class="btn" id="setSkipUpdate" type="button" hidden>跳过此版本</button>
                <button class="btn" id="setCheckUpdate">检查更新</button>
              </div>
            </div>
          </div>
          <div class="danger-zone">
            <div class="danger-title">
              <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M12 4l9 16H3z"/><path d="M12 10v4M12 17h.01"/></svg>
              数据操作（会覆盖现有配置）
            </div>
            <div class="settings-section">
              <div class="row">
                <div class="row-label">导入配置文件<em>读取 json 备份并覆盖当前全部设置与收藏；不可撤销，建议先导出</em></div>
                <button class="btn danger" id="cfgImport" type="button">导入并覆盖…</button>
              </div>
              <div class="row">
                <div class="row-label">恢复全部默认设置<em>把所有设置项重置为出厂值；收藏与播放源清单保留</em></div>
                <button class="btn danger" id="setResetAll" type="button">恢复全部默认</button>
              </div>
            </div>
          </div>
        </div>

        <!-- ══ 关于 ═══════════════════════════════════════════════════════ -->
        <!-- SET-V2：只放「这是什么、什么版本、能干什么」；更新开关搬到「数据与更新」。
             #aboutVersionDetail 的文案仍由 18-app-update.js 写（位置无关）。
             2026-12-24（Windows 2.1.5 反馈）：关于页也放一颗「检查更新」#aboutCheckUpdate
             + #aboutSkipUpdate —— 更新入口原先只藏在「数据与更新」里，找「关于」的人看不到。
             它不是第二套逻辑：文案/禁用态由 18-app-update.js 的 setUpdateText 同时写
             （checkupd / setCheckUpdate / aboutCheckUpdate），点击由 17-settings-ui.js 转发到
             隐藏载体 #checkupd，与「数据与更新」那颗走同一条检查/安装路径。 -->
        <div class="spane" data-spane="about" hidden>
          <div class="pane-head">
            <div class="pane-title">关于</div>
            <div class="pane-desc">只放「这是什么、什么版本、能干什么」，不再混入开关。</div>
          </div>
          <div class="settings-section">
            <div class="about-hero">
              <span class="about-mark" aria-hidden="true">鱼</span>
              <div class="about-info">
                <div class="about-name">小丑鱼 · Nemo</div>
                <em class="about-ver" id="aboutVersionDetail">—</em>
              </div>
            </div>
            <div class="row">
              <div class="row-label">检查更新<em>查阿里云 OSS 上的最新版本；有新版本时按钮变「升级到 vX」，再点一次自动下载、安装并重启</em></div>
              <div class="cfg-actions">
                <button class="btn" id="aboutSkipUpdate" type="button" hidden>跳过此版本</button>
                <button class="btn" id="aboutCheckUpdate" type="button">检查更新</button>
              </div>
            </div>
          </div>
          <details class="adv" id="advFeatures">
            <summary>
              <span class="adv-car" aria-hidden="true"><svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M9 6l6 6-6 6"/></svg></span>
              <span class="adv-t">高级设置</span>
              <span class="adv-sub">功能一览</span>
              <span class="adv-hint">只读</span>
            </summary>
            <div class="settings-section">
              <div class="row">
                <div class="row-label">功能一览<em>全格式直播播放（libmpv 硬解） · 节目指南工作区（时间轴 + AI 节目管家 + 预约节目表） · AI 节目管家（对话式推荐，一句话创建录制/预约/切台） · 按节目单定时录制（零转码） · 预约播放（到点自动切台，开播前可提醒） · 一起看 · 频道与节目搜索 · 四档主题 × 五套配色</em></div>
              </div>
            </div>
          </details>
        </div>

        <!-- 搜索空态（搜索框在面板头；#setSearchEmpty 只在有查询且 0 命中时显示） -->
        <div class="search-empty" id="setSearchEmpty" hidden>没有匹配的设置项，换个词试试（如 提醒 / 图标 / 一起看）。</div>

      </div>
    </div>
  </div>
</template>

<!-- 外壳不在本模板里：id="settingsScrim" 那个 div.settings-scrim 由 index.html 持有（见头注释）。 -->
