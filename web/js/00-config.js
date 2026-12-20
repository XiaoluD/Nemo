'use strict';
/* 端点配置层（2026-12-08 新增；同日晚补「设置面板写入入口」）
 *
 * 这里只放「基础功能依赖的外部服务端点」：一起看的 RTC token 签发等。
 * 它和「源清单从哪来」（sources.json / 用户粘贴的 m3u）是两件互不相干的事——
 * 换 SFU 服务商、换 token 服务只改这一处，源导入逻辑一行都不用动。
 *
 * 生效优先级（2026-12-08 修订，原先写的是注入优先）：
 *   localStorage['nemo-endpoints']（设置面板里显式填的）
 *     > window.NEMO_ENDPOINTS（部署默认值，如 web/config.js 注入）
 *     > 空 = 该功能禁用并明确提示，**绝不回落到某个写死的地址**。
 *
 * 为什么用户值压过部署值：桌面 App 里用户就是运维。上一版是注入优先，
 * 结果用户在设置面板里改了地址、界面毫无变化——又一次静默失效。
 * 显式操作应当压过默认值（默认 < 用户偏好），这也是通行做法。
 * 「清除」= 删掉本地键，于是回落到部署默认值；两层都没有才是真停用。
 *
 * 为什么不用相对路径默认值：App 内页面是 http://127.0.0.1（明文协议），
 * 把服务端点写成相对路径只能落在同一个本地服务器上，等于没有配置能力。
 */
/* 键名在 00-store.js 的 STORE_KEYS.endpointStore（2026-12-16 由裸 localStorage 归位；
   index.html 里 00-store 必须排在 00-config 之前）。 */

/* 本文件只提供「机制」，不认识任何具体端点的业务含义：
 * 键名、显示名都由调用方传进来。除 00-store 的 STORE_KEYS/store 外，
 * 对业务模块没有任何出边 —— 一旦在这里写 `watchApi` 这个裸标识符（哪怕只是对象键），
 * 耦合扫描会把它算成对 80-watch.js 的引用，立刻形成
 * 00-config ↔ 80-watch 的双向环（2026-12-08 踩过，见 validation-map）。 */
const ENDPOINTS = (function () {
  const norm = (v) => (typeof v === 'string' && v.trim()) ? v.trim().replace(/\/+$/, '') : '';

  const readStore = () => {
    const v = store.json(STORE_KEYS.endpointStore, {});
    // 坏 JSON / 存成数组 / 存成字符串：一律当没存，不能因此起不来
    return (v && typeof v === 'object' && !Array.isArray(v)) ? v : {};
  };
  const readInjected = () => {
    const v = window.NEMO_ENDPOINTS;
    return (v && typeof v === 'object') ? v : {};
  };

  const stored = readStore();      // 本地覆盖层（用户在设置面板里填的）

  const api = {
    /* 取端点；没配返回空串——调用方据此禁用功能，而不是拼出一个坏 URL 去请求。
       刻意不提供 `ENDPOINTS.xxx` 形式的属性：属性名会变成裸标识符，
       和调用方模块里的同名全局函数（如 80-watch 的 watchApi）撞出假的双向环。 */
    get(k) { return norm(stored[k]) || norm(readInjected()[k]); },
    isConfigured(k) { return !!this.get(k); },
    /* 当前值来自哪一层：user=用户设置 / injected=部署默认 / none=都没有。
       设置面板据此说清「清空后会怎样」，免得用户清完了不知道是停用还是回落 */
    sourceOf(k) {
      if (norm(stored[k])) return 'user';
      if (norm(readInjected()[k])) return 'injected';
      return 'none';
    },
    /* 用户显式保存（设置面板是唯一入口）。写 localStorage 的同时立刻改内存值——
       只写盘不改内存的话要等重启才生效，用户看到的就是「保存了没反应」。
       返回 { value, persisted }：persisted=false 表示系统拒写（Safari 无痕等），
       此时本次会话仍有效、但重启即失效，调用方必须如实告知而非假装成功。 */
    save(k, v) {
      const val = norm(v);
      if (val) stored[k] = val; else delete stored[k];
      const persisted = store.setJson(STORE_KEYS.endpointStore, stored);
      return { value: api.get(k), persisted };
    },
    /* 统一文案：直接告诉用户去哪儿配，别让他去翻源码或控制台。
       label 由调用方给（本文件不认识具体业务），缺省就用键名兜底。
       去处写的是设置面板里真实存在的路径（2026-12-20 核对：SET-V2 之后没有
       「服务端点」这个分类，入口在 智能 › 高级设置 的折叠区 #advWatch 里）。 */
    missingHint(label) {
      return '未配置「' + (label || '服务地址') + '」——请到 设置 › 智能 › 高级设置 填写';
    },
  };
  return api;
})();
