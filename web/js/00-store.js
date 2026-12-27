'use strict';
/* ===== 存储层（唯一入口）=====
   此前 18 个 localStorage 键散落在 6 个文件、21 处 try/catch 各写一遍：
   改一个键名要全仓搜，隐私模式下写失败还得每处单独兜。
   这里收敛成「键常量表 + 安全读写封装」，上层只认 STORE_KEYS.xxx 与 store.xxx()。
   全部静默失败，与原先每处 try/catch 的行为一致——Safari 无痕模式拒写时
   功能降级而不是抛错。 */
const STORE_KEYS = {
  endpointStore: 'nemo-endpoints',
  cinemaHelpSeen: 'kt.cinema.helpSeen',
  meetingCurrent: '__nemo_current',
  watchDuckPct: 'watch_duck_pct',
  sourcesLocal: 'nemo-sources-local-v1',
  playlistOverrides: 'nemo-playlist-overrides-v2',
  settings: 'nemo-settings',
  authOk: 'nemo-auth-ok',
  vol: 'nemo-vol',
  favs: 'nemo-favs-v1',
  history: 'nemo-history-v1',
  last: 'nemo-last',
  lastdayMig: 'nemo-lastday-mig',
  epgOpen: 'nemo-epg-open',
  catchupProbe: 'nemo-catchup-probe-v1',
  recFormat: 'nemo-rec-format',
  recRules: 'nemo-rec-rules',
  recCompress: 'nemo-rec-compress',
  recErr: 'nemo-rec-err',
  bookList: 'nemo-book-list',
  aiCfg: 'nemo-ai-cfg',
  aiChat: 'nemo-ai-chat',
  guideShare: 'nemo-guide-share',
  // 锁屏/休眠前保存的播放现场（45-power）：仅作诊断残留与进程重启后的留档，
  // 自动续播只在同一次运行内做（重启后由「恢复上次频道」接管）
  powerScene: 'nemo-power-scene',
};

const store = {
  /** 原始字符串；不存在或读取被拒都返回 null */
  raw(key) {
    try { return localStorage.getItem(key); } catch (e) { return null; }
  },
  str(key, dflt) {
    const v = store.raw(key);
    return v === null ? (dflt === undefined ? '' : dflt) : v;
  },
  num(key, dflt) {
    const v = parseInt(store.raw(key) ?? '', 10);
    return Number.isFinite(v) ? v : dflt;
  },
  bool(key, dflt) {
    const v = store.raw(key);
    if (v === null) return !!dflt;
    return v === '1' || v === 'true';
  },
  /** JSON 解析失败一律回落默认值（旧版本残留/手改脏数据不能让页面起不来） */
  json(key, dflt) {
    const v = store.raw(key);
    if (v === null || v === '') return dflt;
    try {
      const parsed = JSON.parse(v);
      return parsed === null || parsed === undefined ? dflt : parsed;
    } catch (e) {
      return dflt;
    }
  },
  set(key, value) {
    try { localStorage.setItem(key, String(value)); return true; } catch (e) { return false; }
  },
  setJson(key, value) {
    try { localStorage.setItem(key, JSON.stringify(value)); return true; } catch (e) { return false; }
  },
  setBool(key, on) {
    return store.set(key, on ? '1' : '0');
  },
  del(key) {
    try { localStorage.removeItem(key); return true; } catch (e) { return false; }
  },
};

/* ===== 改名迁移（2026-12-16：摸鱼台 / KaiTai → 小丑鱼 / Nemo）=====
   旧品牌前缀的键一次性复制到新键：只在新键还没有值时复制，旧键原样保留
   （回退到旧版或双开调试不丢数据）。任何一步失败都静默跳过——隐私模式、
   localStorage 被禁用时与 store 其他方法行为一致，迁移失败不阻塞启动。 */
const LEGACY_STORE_KEYS = {
  endpointStore: 'kaitai-endpoints',
  meetingCurrent: '__kaitai_current',
  sourcesLocal: 'kaitai-sources-local-v1',
  playlistOverrides: 'kaitai-playlist-overrides-v2',
  settings: 'kaitai-settings',
  authOk: 'kaitai-auth-ok',
  vol: 'kaitai-vol',
  favs: 'kaitai-favs-v1',
  history: 'kaitai-history-v1',
  last: 'kaitai-last',
  lastdayMig: 'kaitai-lastday-mig',
  epgOpen: 'kaitai-epg-open',
  catchupProbe: 'kaitai-catchup-probe-v1',
  recFormat: 'kaitai-rec-format',
  recRules: 'kaitai-rec-rules',
  recCompress: 'kaitai-rec-compress',
  recErr: 'kaitai-rec-err',
  bookList: 'kaitai-book-list',
  aiCfg: 'kaitai-ai-cfg',
  aiChat: 'kaitai-ai-chat',
  guideShare: 'kaitai-guide-share',
  powerScene: 'kaitai-power-scene',
};
(function migrateLegacyStoreKeys() {
  try {
    if (typeof localStorage === 'undefined') return;
    Object.keys(LEGACY_STORE_KEYS).forEach((name) => {
      const oldKey = LEGACY_STORE_KEYS[name];
      const newKey = STORE_KEYS[name];
      if (!newKey || newKey === oldKey) return;
      if (localStorage.getItem(newKey) === null && localStorage.getItem(oldKey) !== null) {
        localStorage.setItem(newKey, localStorage.getItem(oldKey));
      }
    });
  } catch (e) { /* 迁移失败不阻塞启动：旧键数据仍在原处 */ }
})();
