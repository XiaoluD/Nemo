/* 台标：随包本地化 + 明暗分版（2026-12-14 夜立，2026-12-15 改）。
 *
 * ## 2026-12-15：为什么改成随包（修「频道列表很多卫视没有图标」）
 *
 * 源清单（web/playlists/nemo.m3u，旧名 cctv.m3u）里的 tvg-logo 全是 fanmingming/live 图床的
 * `…/tv/<名>.png`。实测：`fastly.jsdelivr.net` 那条一会儿 301 到 GitHub raw，
 * 在 WKWebView 里几乎必挂/极慢；就连历史注释里「改直连 raw.githubusercontent」
 * 也只是把央视那 21 个改写了（06-sources.js 的 premiumLogo 只认 CCTV/CGTN），
 * 31 个省级卫视原样留在 jsdelivr 上 → 整列卫视台标空白（用户截图即此）。
 *
 * 现在 92 张原图全部随包在 web/logo/tv/；浅色主题的墨色版在 web/logo/ink/
 * （92 张，与 tv/ 文件名一一对应；2026-12-23 晚补地方台 3，同日再补地方台 5；2026-12-24 凌晨再补 19 个 1080p 地方/城市台，同日再补 荆州/鄂州/孝感/黄冈 新闻综合 4 + 荆州垄上 + 松滋综合 + 公安慢直播 7 个）。远程地址只在「清单外的自定义源」上继续用。
 * 92 = 央视频 21 + 3 个剧场台 + 国学频道 + 33 个省级卫视 + 34 个地方台（赤峰/荆门/兰州新闻综合 + 兰州文旅/宜昌三峡综合/宜昌三峡文旅生活/广州综合/浙江国际 + 浙江地面 7 + 广西国际/南国都市/天津滨海新闻综合/广安公共/来宾综合/邯郸 3/梨园/仙桃综合频道/天门综合/随州综合 + 荆州/鄂州/孝感/黄冈 新闻综合 + 荆州垄上 + 松滋综合 + 公安慢直播）。**名单必须覆盖内置清单 nemo.m3u 的每个频道**
 *     （2026-12-29 核对：web/logo/tv 与 web/logo/ink 各 92 个文件，与下面白名单条目数一致）
 *      （少了哪台，列表里那行就是空图位；tools/test/logo-local.test.js 钉死了这条）。
 *
 * ## 2026-12-15 晚：素材改成「去文字图形版」（用户拍板：浅色 A + 彩色大图标）
 *
 * 老素材是「图形 + 中文台名」的横向组合标（湖南卫视 300×180 里「湖南卫视」四字占
 * 右侧 2/3），卡片里字号一小只剩一条白字、图形缩成十几像素。现在两份素材都由
 * tools/make-mark-logos.py 从 tools/logo-src 生成（源图留档 —— 改素材从那里出发）：
 *   · 卫视：图像里只留图形（去掉「湖南卫视」这类重复文字，卡片右侧本来就有台名），
 *     裁成方形画布 256×256（最长边 224 居中）
 *   · 央视频 / 3 剧场 / 国学频道（2026-12-15 二改，用户：「cctv图标还是没按我给要求的来，
 *     你做了裁剪，图标没有下标识。保持原版即可」）：**官方原版整幅**，带下部频道名
 *     标识、不裁切不缩放（tv/ 下的文件与 tools/logo-src 官方原图逐字节一致）。
 *     上一版对 CCTV 做过 y<185 行切去「综合/体育」，把标识也切没了，已撤销。
 *   · `./logo/tv/` 原色（深色主题）；`./logo/ink/` **全彩墨化**：白/浅灰 → #181a1f、
 *     **品牌色保留**（浙江蓝、湖南橙、东方红…）。老的 ink 只保留红，把蓝/橙一并
 *     压成墨色，浅色下整列灰黑 —— 这就是本轮要换的。
 *   · **例外**：浙江卫视 / 东方卫视的图形是「彩色外圈 + 白色内心」，中心白转黑
 *     很难看（用户 2026-12-15 拍板）→ 这两台的 ink **保留中心白**（脚本里的
 *     WHITE_KEEP），只按品牌色重建彩色→白的过渡；其余 56 张照旧全彩墨化。
 *   · CSS：.chan img 高度 32→46 / 网格 36→56（见 theme.css 2026-12-15 注释）
 *
 * 墨色版为什么还要：原图是为压在视频画面上画的（透明底、白色主体占 79%），
 * 放在近白的侧栏底（#eeeff2）上白字等于消失，所以同一张图出两份：
 *   · 暗色主题 → `./logo/tv/` 原色（白图形压 #12151b，正确）
 *   · 浅色主题 → `./logo/ink/`（白→#181a1f，品牌色保留，alpha 不动）
 *
 * 这个模块给 ChanLogo.vue（侧栏列表 / 网格）和 App.vue 共用；老 vanilla JS
 * （06-sources.js 聚合、85-epggrid.js 节目指南网格）通过这里挂到 window 的
 * ktLocalLogo / ktLogoSrc 用同一份映射 —— 只改一处会变成「列表好了、节目指南
 * 又是一片空白」。
 */
import { isDark } from './theme.js'

/* 随包台标全集 = web/logo/tv/ 与 web/logo/ink/ 的文件名（92 个）。
 * ⚠️ 必须是白名单，不能靠路径猜：清单外的自定义源也可能挂同一个图床的台标
 * （…/tv/某某台.png），放行的话会被改写成不存在的本地文件，结果是破图。
 * 21 个央视/CGTN/CETV1 + 4 个剧场/国学（名字与 nemo.m3u 的频道名一致）+ 33 个省级卫视
 * （2026-12-23 补 延边卫视 / 西藏藏语卫视；同日再补地方台 3（赤峰/荆门/兰州新闻综合）与地方台 5（兰州文旅/宜昌三峡综合/宜昌三峡文旅生活/广州综合/浙江国际）；2026-12-24 补 19 个 1080p 地方/城市台，再补 荆州/鄂州/孝感/黄冈 新闻综合 4 个湖北地市台，再补 荆州垄上；2026-12-24 上午再补 松滋综合 / 公安慢直播（共 92）
 * —— CGTN 六语海外直连线复用既有 CGTN.png，不新增文件）。
 * 新增内置频道时，这个集合、web/logo/{tv,ink}/、tools/logo-src/ 三处要一起补 ——
 * tools/test/logo-local.test.js 会拿 nemo.m3u 的频道名逐条核。 */
const BUNDLED = new Set([
  'CCTV1', 'CCTV2', 'CCTV3', 'CCTV4', 'CCTV5', 'CCTV5+', 'CCTV6', 'CCTV7',
  'CCTV8', 'CCTV9', 'CCTV10', 'CCTV11', 'CCTV12', 'CCTV13', 'CCTV14', 'CCTV15',
  'CCTV16', 'CCTV17', 'CCTV4K', 'CGTN', 'CETV1',
  'CCTV风云剧场', 'CCTV第一剧场', 'CCTV怀旧剧场', '国学频道',
  '湖南卫视', '浙江卫视', '东方卫视', '北京卫视', '江苏卫视', '湖北卫视', '广东卫视',
  '广西卫视', '黑龙江卫视', '海南卫视', '重庆卫视', '深圳卫视', '四川卫视', '河南卫视',
  '东南卫视', '贵州卫视', '江西卫视', '辽宁卫视', '安徽卫视', '河北卫视', '山东卫视',
  '天津卫视', '吉林卫视', '陕西卫视', '宁夏卫视', '内蒙古卫视', '云南卫视', '山西卫视',
  '青海卫视', '西藏卫视', '新疆卫视',
  '延边卫视', '西藏藏语卫视',
  '赤峰新闻综合', '荆门新闻综合', '兰州新闻综合',
  '兰州文旅', '宜昌三峡综合', '宜昌三峡文旅生活', '广州综合', '浙江国际',
  '浙江钱江都市', '浙江经济生活', '浙江教科', '浙江民生休闲', '浙江公共新闻', '浙江经视', '浙江新闻频道',
  '广西国际', '南国都市', '天津滨海新闻综合', '广安公共', '来宾综合',
  '邯郸新闻综合', '邯郸公共频道', '邯郸科技教育', '梨园',
  '仙桃综合频道', '天门综合', '随州综合',
  '荆州新闻综合', '荆州垄上', '松滋综合', '公安慢直播', '鄂州新闻综合', '孝感新闻综合', '黄冈新闻综合',
])

/* 从任意 fanmingming 形态的地址（jsdelivr / raw.githubusercontent / 已是本地路径）
 * 里抽出 `<名>.png` 的已编码片段（如 CCTV5%2B）+ 解码后的名字。
 * ⚠️ 拼接时用已编码形态（CCTV5%2B）：磁盘上的文件叫 CCTV5+.png，请求带 %2B
 * 由静态服务解码回来；反过来拼字面量 `+` 会被当成路径里的加号/空格语义。 */
function tvName(url) {
  const m = /\/tv\/([^/]+)\.png$/i.exec(url || '')
  if (!m) return null
  let base
  try {
    base = decodeURIComponent(m[1])
  } catch (e) {
    return null
  }
  return BUNDLED.has(base) ? { enc: m[1], base } : null
}

/* 远程地址 → 随包原图地址（暗色用）；不是随包这批台就返回空串。
 *
 * 用运行期字符串拼接、不用静态 `src="./logo/…"`：Vite 会把静态 src 当模块解析，
 * lib 构建直接失败（Sidebar.vue 的 brandIcon 上面记过同样的坑）。 */
export function localLogo(url) {
  const t = tvName(url)
  return t ? './logo/tv/' + t.enc + '.png' : ''
}

/* 按「频道名」找随包台标（2026-12-15 补，修「卫视整列没图标」的第二层原因）。
 *
 * 为什么不能只按 URL 认：用户实际启用的源（WUSI321，界面自定义源）里，卫视行的
 * tvg-logo 指向他自己的图床 —— 有的是 `logo-pack/湖南卫视.png`（名字不含 /tv/），
 * 更多是 `logo-cache/<hash>.png?v=…`（文件名是哈希，根本看不出是哪台）。而且那台
 * 主机在本机 TLS 握手就被拒（LibreSSL 实测 `tlsv1 alert protocol version`），
 * WKWebView 同样拉不到 → 整列空白。频道名 / tvg-id 却是干净的「湖南卫视」「东方卫视」。
 *
 * 归一化只做一件事：去掉画质后缀（4K / 8K / 高清 / 超清 / HD…）再查白名单。
 * 仍严格白名单：名字不在 61 个里的（港澳台、景观…）返回空串，绝不猜。
 * 返回值与 localLogo 同一形态（已编码片段），下游 logoSrc / inkFor 都能接着换墨色版。 */
export function localLogoForName(name) {
  const raw = String(name || '').trim()
  if (!raw) return ''
  if (BUNDLED.has(raw)) return './logo/tv/' + encodeURIComponent(raw) + '.png'
  const stripped = raw.replace(/\s*(?:4K|8K|超高清|高清|超清|标清|蓝光|FHD|UHD|HD)$/i, '').trim()
  if (BUNDLED.has(stripped)) return './logo/tv/' + encodeURIComponent(stripped) + '.png'
  return ''
}

/* 央视长条判据 —— 2026-12-15 三改「央视的图标太大」、四改「CGTN 的图标还是很大，你调整下」：
 * 侧栏列表 / 网格里这类台标按基准高显示时被拉得过宽（CCTV 2:1 → 84×42 / ~97×48；
 * CGTN 3.74:1 被 max-width 收成 84×22.5 仍是全列最宽），比方形卫视抢眼；
 * ChanLogo.vue 用它给 <img> 绑 `.wide`，theme.css 对 `.chan img.wide` 单独缩到
 * 列表盒 60×30 / 紧凑 44×22 / 网格盒 68×34，其余台标走 `.chan img` 的基准（四改后 40/30/48）。
 * 名单 = 随包白名单里名字以 CCTV 开头的那 22 张（CCTV1..17 + CCTV5+ / CCTV4K + 3 个剧场，
 * 正好都是 640×320）+ **CGTN**（512×137）共 23 张；CETV1 / 国学频道（1.67:1）不在此列。
 * tv/ 与 ink/ 两个目录都认（浅色走 ink 地址）。 */
export function isWideMark(url) {
  const s = String(url || '')
  const m = /\/logo\/(?:tv|ink)\/([^/]+)\.png$/i.exec(s)
  let base = null
  if (m) {
    try { base = decodeURIComponent(m[1]) } catch (e) { return false }
  } else {
    const t = tvName(s)
    base = t && t.base
  }
  if (!base || !BUNDLED.has(base)) return false
  return base.startsWith('CCTV') || base === 'CGTN'
}

/* 地址（远程或已本地化）→ 本地墨色版地址；不是这批台就返回空串。 */
export function inkFor(url) {
  const t = tvName(url)
  return t ? './logo/ink/' + t.enc + '.png' : ''
}

/* 按当前主题给出该显示哪个地址。
 * 读 isDark.value 会让调用它的模板/计算属性自动跟着主题重新求值。 */
export function logoSrc(url) {
  if (!url) return url
  const base = localLogo(url) || url
  if (isDark.value) return base
  return inkFor(base) || base
}

/* 给老 vanilla JS 的同一份映射（见文件头）。
 * b-sidebar.js（本模块的宿主）在 index.html 里排在 js/06-sources.js 等之前加载，
 * 脚本求值时就挂上；老 JS 调用前仍会 `typeof === 'function'` 判一下，缺了退回原地址。 */
if (typeof window !== 'undefined') {
  window.ktLocalLogo = localLogo
  window.ktLocalLogoForName = localLogoForName
  window.ktLogoSrc = logoSrc
}
