<script setup>
import { ref, computed, onMounted } from 'vue'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Slider } from '@/components/ui/slider'
import {
  Search, Play, Pause, RotateCcw, Maximize2, Volume2, VolumeX, Sparkles,
  Users, History, CalendarClock, Settings, PictureInPicture2, MonitorPlay,
  ListVideo, CircleAlert, Radio, Star,
} from 'lucide-vue-next'
import { loadChannels } from '@/lib/m3u'
/* 台标明暗分版：网格视图也必须过这一层 —— 卡片底是白的，远程那套央视台标
   79% 是白色主体，直接用就会在浅色主题下只剩一个小红点（见 lib/ink.js）。 */
import { logoSrc } from '@/lib/ink.js'

/* ---------- 数据：开发期从 /legacy/playlists/nemo.m3u 读（与旧前端同一份文件） ---------- */
const channels = ref([])
const loadErr = ref('')
const brandIcon = '/legacy/icons/icon-192.png'   // 走 dev 中间件，别写成静态 src（Vite 会当模块解析）
onMounted(async () => {
  try { channels.value = await loadChannels() } catch (e) { loadErr.value = e.message }
})

const activeCat = ref('全部')
const query = ref('')
const current = ref(null)
const playing = ref(false)
const muted = ref(false)
const vol = ref([80])

const cats = computed(() => {
  const counter = new Map()
  for (const c of channels.value) counter.set(c.group, (counter.get(c.group) || 0) + 1)
  return [{ name: '全部', n: channels.value.length },
          ...[...counter.entries()].map(([name, n]) => ({ name, n }))]
})

const visible = computed(() => {
  const q = query.value.trim().toLowerCase()
  return channels.value.filter((c) =>
    (activeCat.value === '全部' || c.group === activeCat.value) &&
    (!q || c.name.toLowerCase().includes(q) || c.group.includes(q)))
})

/* 台标缺失时的首字块：CCTV5体育 → CCTV，湖南卫视 → 湖南 */
const initials = (n) => {
  const en = n.match(/^[A-Za-z]+/)
  return en ? en[0].slice(0, 4) : n.replace(/[^\u4e00-\u9fa5]/g, '').slice(0, 2)
}
const pick = (ch) => { current.value = ch; playing.value = true }
const togglePlay = () => { if (current.value) playing.value = !playing.value }
const toggleMute = () => {
  muted.value = !muted.value
  vol.value = [muted.value ? 0 : 80]
}
const isCur = (ch) => current.value?.url === ch.url
</script>

<template>
  <div class="h-full flex flex-col text-ink">
    <!-- ── 顶栏：品牌 / 窗口正中的搜索 / 工具。搜索绝对定位钉中心，与 A 版同几何 ── -->
    <header class="relative h-[52px] shrink-0 flex items-center justify-between gap-4 pl-[18px] pr-[14px] bg-surface border-b border-line">
      <div class="flex items-center gap-2 min-w-0">
        <img :src="brandIcon" alt="" class="w-[22px] h-[22px] rounded-[10px] shrink-0" />
        <span class="text-[14px] font-bold tracking-[0.01em] whitespace-nowrap">小丑鱼</span>
      </div>

      <div class="absolute left-1/2 top-1/2 -translate-x-1/2 -translate-y-1/2 w-[min(440px,46vw)]">
        <Search class="absolute left-3 top-1/2 -translate-y-1/2 w-[15px] h-[15px] text-ink-3 pointer-events-none z-10" />
        <Input v-model="query" type="search" placeholder="搜索频道或节目" aria-label="搜索频道或节目"
               class="h-8 pl-9 rounded-full bg-bg border-line shadow-none text-[13px]
                      placeholder:text-ink-3 focus-visible:ring-1 focus-visible:ring-brand focus-visible:border-brand" />
      </div>

      <div class="flex items-center gap-0.5">
        <Button variant="ghost" size="icon" title="预约"
                class="w-8 h-8 rounded-[10px] text-ink-2 hover:text-ink hover:bg-surface-2">
          <CalendarClock class="w-[17px] h-[17px]" />
        </Button>
        <Button variant="ghost" size="icon" title="节目指南"
                class="w-8 h-8 rounded-[10px] text-ink-2 hover:text-ink hover:bg-surface-2">
          <ListVideo class="w-[17px] h-[17px]" />
        </Button>
        <Button variant="ghost" size="icon" title="设置"
                class="w-8 h-8 rounded-[10px] text-ink-2 hover:text-ink hover:bg-surface-2">
          <Settings class="w-[17px] h-[17px]" />
        </Button>
      </div>
    </header>

    <div class="flex-1 flex min-h-0">
      <!-- ── 侧栏：分类（accent 指示条）+ 频道卡片墙 ── -->
      <aside class="w-[268px] shrink-0 bg-sidebar border-r border-line flex flex-col min-h-0">
        <div class="px-4 pt-3.5 pb-1.5 text-[11px] font-semibold tracking-[0.08em] uppercase text-ink-3">分类</div>
        <nav class="px-2 space-y-px">
          <button v-for="c in cats" :key="c.name"
                  class="relative w-full h-8 flex items-center justify-between pl-3 pr-2.5 rounded-[10px]
                         text-[13px] transition-colors duration-150"
                  :class="activeCat === c.name ? 'bg-brand-soft text-brand font-semibold' : 'text-ink-2 hover:bg-surface-2 hover:text-ink'"
                  @click="activeCat = c.name">
            <span v-if="activeCat === c.name" class="absolute left-0 top-1/2 -translate-y-1/2 w-[3px] h-4 rounded-full bg-brand"></span>
            <span class="truncate">{{ c.name }}</span>
            <span class="text-[11px] tabular-nums" :class="activeCat === c.name ? 'text-brand' : 'text-ink-3'">{{ c.n }}</span>
          </button>
        </nav>

        <div class="px-4 pt-4 pb-2 flex items-baseline justify-between">
          <span class="text-[11px] font-semibold tracking-[0.08em] uppercase text-ink-3">频道</span>
          <span class="text-[11px] text-ink-3 tabular-nums">{{ visible.length }} / {{ channels.length }}</span>
        </div>

        <!-- 卡片墙：2 列，台标槽等高对齐，卡片名 + 分组 -->
        <div class="flex-1 overflow-y-auto scroll-thin px-2.5 pb-3">
          <div class="grid grid-cols-2 gap-2">
            <button v-for="ch in visible" :key="ch.id + ch.url"
                    class="group relative flex flex-col items-center gap-1.5 pt-2.5 pb-2 px-1.5 rounded-[14px]
                           bg-surface border text-center transition-all duration-150
                           hover:-translate-y-0.5 hover:border-brand focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-brand"
                    :class="isCur(ch) ? 'border-brand bg-brand-soft' : 'border-transparent'"
                    @click="pick(ch)">
              <span class="h-[34px] w-full flex items-center justify-center overflow-hidden">
                <img v-if="ch.logo" :src="logoSrc(ch.logo)" :alt="ch.name" loading="lazy"
                     class="max-h-[30px] max-w-[86%] object-contain" @error="ch.logo = ''" />
                <!-- 无台标回落：白字压 solid brand。原来的品牌渐变最亮处只有 2.6:1，
                     11px 小字读不清；solid 是 5.56:1 -->
                <span v-else
                      class="w-[52px] h-[30px] rounded-[10px] grid place-items-center text-[11px] font-bold text-white tracking-wide bg-brand">
                  {{ initials(ch.name) }}
                </span>
              </span>
              <span class="w-full min-w-0">
                <span class="block text-[13px] font-semibold leading-[17px] truncate">{{ ch.name }}</span>
                <span class="block text-[11px] leading-[15px] text-ink-3 truncate">{{ ch.group }}</span>
              </span>
              <span v-if="isCur(ch)"
                    class="absolute top-1.5 right-1.5 flex items-center gap-1 px-1.5 h-[15px] rounded-full bg-danger text-white">
                <span class="w-1 h-1 rounded-full bg-white"></span>
                <span class="text-[11px] font-semibold leading-none">LIVE</span>
              </span>
            </button>
          </div>

          <div v-if="!visible.length && !loadErr" class="pt-10 text-center">
            <Search class="w-5 h-5 mx-auto text-ink-3" />
            <div class="text-[12px] text-ink-2 mt-2">没有匹配「{{ query }}」的频道</div>
            <button class="text-[11px] text-brand mt-1 hover:underline" @click="query = ''">清空搜索</button>
          </div>
        </div>

        <div v-if="loadErr" class="px-4 py-2.5 flex items-center gap-1.5 text-[11px] text-danger border-t border-line">
          <CircleAlert class="w-3.5 h-3.5 shrink-0" />{{ loadErr }}
        </div>
      </aside>

      <!-- ── 主区：画面贴边（沉浸）+ 底部控制条 + 信息条 ── -->
      <main class="flex-1 flex flex-col min-w-0">
        <div class="relative flex-1 min-h-0 overflow-hidden bg-black">
          <!-- 暗角：把中间的图标与文字托起来 -->
          <div class="absolute inset-0 pointer-events-none"
               :style="{ background: 'radial-gradient(120% 90% at 50% 42%, rgba(255,255,255,.05), rgba(0,0,0,.55) 78%)' }"></div>

          <!-- 播放中：左上角频道胶囊 -->
          <div v-if="current" class="absolute top-3.5 left-3.5 z-10 flex items-center gap-1.5 px-2.5 h-6 rounded-full bg-black/55 backdrop-blur-sm">
            <Play class="w-[11px] h-[11px] text-white fill-white shrink-0" />
            <span class="text-[11px] font-semibold text-white/90">直播</span>
            <span class="text-[11px] text-white/55">·</span>
            <span class="text-[11px] text-white/75 truncate max-w-[180px]">{{ current.name }}</span>
          </div>

          <div class="absolute inset-0 grid place-content-center text-center px-6">
            <div class="w-16 h-16 rounded-full mx-auto grid place-items-center bg-white/[0.06] ring-1 ring-white/10">
              <MonitorPlay v-if="!current" class="w-7 h-7 text-white/45" />
              <Radio v-else class="w-7 h-7 text-white/45" />
            </div>
            <div class="text-[17px] font-semibold text-white/90 mt-4">
              {{ current ? current.name : '选一个频道开始' }}
            </div>
            <div class="text-[12px] text-white/45 mt-1.5">
              {{ current ? 'B 版原型：画面层待接 libmpv / hls.js' : '左侧挑选频道 · 视频流由本机直连源站' }}
            </div>
            <div v-if="!current" class="mt-4 inline-flex items-center gap-1.5 px-2.5 h-6 rounded-full bg-white/[0.06] ring-1 ring-white/10 mx-auto">
              <kbd class="text-[11px] text-white/60 font-sans">↑ ↓</kbd>
              <span class="text-[11px] text-white/35">切换频道</span>
              <kbd class="text-[11px] text-white/60 font-sans">⏎</kbd>
              <span class="text-[11px] text-white/35">播放</span>
            </div>
          </div>

          <!-- 控制条：顶部红色直播线 + 渐变压暗，控件一律反白 -->
          <div class="absolute inset-x-0 bottom-0 z-10 border-t-2 border-danger
                      bg-gradient-to-t from-black/85 via-black/40 to-transparent
                      px-3.5 pt-7 pb-3 flex items-center gap-1.5">
            <Button variant="ghost" size="icon" :disabled="!current" :title="playing ? '暂停' : '播放'"
                    class="w-8 h-8 rounded-[10px] text-white hover:bg-white/15 hover:text-white disabled:opacity-40"
                    @click="togglePlay">
              <Pause v-if="playing" class="w-4 h-4" /><Play v-else class="w-4 h-4" />
            </Button>

            <div class="flex items-center gap-2 pl-1 pr-2.5 h-8 rounded-[10px]">
              <button class="text-white/85 hover:text-white transition-colors duration-150" :title="muted ? '取消静音' : '静音'" @click="toggleMute">
                <VolumeX v-if="muted" class="w-4 h-4" /><Volume2 v-else class="w-4 h-4" />
              </button>
              <Slider v-model="vol" :max="100" :step="1" class="w-[104px]" />
            </div>

            <div class="flex-1"></div>

            <Button variant="ghost" size="sm" :disabled="!current" title="重试当前频道"
                    class="h-8 rounded-[10px] text-white/85 hover:bg-white/15 hover:text-white disabled:opacity-40">
              <RotateCcw class="w-[15px] h-[15px] mr-1.5" />重试
            </Button>
            <Button variant="ghost" size="sm" :disabled="!current" title="画质增强"
                    class="h-8 rounded-[10px] text-white/85 hover:bg-white/15 hover:text-white disabled:opacity-40">
              <Sparkles class="w-[15px] h-[15px] mr-1.5" />画质
            </Button>
            <Button variant="ghost" size="icon" :disabled="!current" title="画中画"
                    class="w-8 h-8 rounded-[10px] text-white/85 hover:bg-white/15 hover:text-white disabled:opacity-40">
              <PictureInPicture2 class="w-[15px] h-[15px]" />
            </Button>
            <Button variant="ghost" size="icon" :disabled="!current" title="全屏"
                    class="w-8 h-8 rounded-[10px] text-white/85 hover:bg-white/15 hover:text-white disabled:opacity-40">
              <Maximize2 class="w-[15px] h-[15px]" />
            </Button>
          </div>
        </div>

        <!-- 信息条：频道名 + 地址 + 右侧工具（64px，与 A 版 nowbar 同档） -->
        <div class="h-16 shrink-0 flex items-center gap-4 px-5 border-t border-line bg-surface">
          <div class="min-w-0 flex-1">
            <div class="flex items-center gap-2">
              <span v-if="current" class="w-1.5 h-1.5 rounded-full bg-danger shrink-0"></span>
              <span class="text-[15px] font-semibold truncate">{{ current ? current.name : '未播放' }}</span>
              <span v-if="current" class="text-[11px] text-ink-3 shrink-0">{{ current.group }}</span>
            </div>
            <div class="text-[11px] text-ink-3 truncate mt-0.5">
              {{ current ? current.url : '视频流由本机直连源站，不经任何中转' }}
            </div>
          </div>

          <div class="flex items-center gap-1.5 shrink-0">
            <Button variant="ghost" size="sm" title="AI 节目管家：对话式推荐 + 一句话建录制"
                    class="h-8 rounded-[10px] text-ink-2 hover:text-ink hover:bg-surface-2">
              <Sparkles class="w-[15px] h-[15px] mr-1.5 text-brand" />AI 管家
            </Button>
            <Button variant="ghost" size="sm" title="一起看：语音房间，房主切台全员跟随"
                    class="h-8 rounded-[10px] text-ink-2 hover:text-ink hover:bg-surface-2">
              <Users class="w-[15px] h-[15px] mr-1.5" />一起看
            </Button>
            <div class="w-px h-5 bg-line mx-1"></div>
            <Button variant="ghost" size="icon" title="最近观看"
                    class="w-8 h-8 rounded-[10px] text-ink-2 hover:text-ink hover:bg-surface-2">
              <History class="w-[15px] h-[15px]" />
            </Button>
            <Button variant="ghost" size="icon" title="收藏"
                    class="w-8 h-8 rounded-[10px] text-ink-2 hover:text-ink hover:bg-surface-2">
              <Star class="w-[15px] h-[15px]" />
            </Button>
          </div>
        </div>
      </main>
    </div>
  </div>
</template>
