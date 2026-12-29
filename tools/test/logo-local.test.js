'use strict';
/* 台标本地化契约测试（2026-12-15）
 *
 * 钉死四件事，任何一件悄悄退化都会让频道列表「整列没图标」：
 *   ① 随包台标准确 92 张，web/logo/tv（暗色）与 web/logo/ink（浅色墨色版）文件名一一对应；
 *   ② fanmingming 形态的远程地址（/tv/<名>.png，含 %2B、中文百分号编码）能改写到随包文件；
 *   ③ 认不出 URL 时按频道名兜底（WUSI321 源那种 logo-cache/<hash>.png —— 远程主机 TLS 都
 *      握不上手），且带 4K/高清 等后缀要能归一；白名单外的名字必须返回空串（不瞎猜）；
 *   ④ **内置清单 nemo.m3u 的每个频道都能落到一张真实存在的随包台标**（2026-12-15 补：
 *      CCTV风云剧场 / CCTV第一剧场 / CCTV怀旧剧场 / 国学频道 此前缺图）。
 *
 * 加载方式：ink.js 是 ESM（import { isDark } from './theme.js'），这里不做打包 —— 把
 * import 换成常量桩、去掉 export 关键字后包进 new Function 求值，直接拿到同一份纯函数。
 */
const { test } = require('node:test');
const assert = require('node:assert');
const fs = require('fs');
const path = require('path');

const ROOT = path.join(__dirname, '..', '..');
const TV_DIR = path.join(ROOT, 'web', 'logo', 'tv');
const INK_DIR = path.join(ROOT, 'web', 'logo', 'ink');

function loadInk() {
  let src = fs.readFileSync(path.join(ROOT, 'web-next', 'src', 'lib', 'ink.js'), 'utf8');
  src = src.replace(/^import\s+\{[^}]*\}\s+from\s+['"]\.\/theme\.js['"];?\s*$/m, 'const isDark = { value: false };');
  src = src.replace(/\bexport\s+function\s+/g, 'function ');
  src += '\nreturn { localLogo, inkFor, logoSrc, localLogoForName, isWideMark, BUNDLED };';
  // eslint-disable-next-line no-new-func
  return new Function('window', src)(undefined);
}

const ink = loadInk();
const decode = (p) => decodeURIComponent(p);

test('随包台标：tv/ink 各 92 张且文件名集合与白名单一致', () => {
  const tv = fs.readdirSync(TV_DIR).filter((f) => f.endsWith('.png')).map((f) => f.replace(/\.png$/, ''));
  const ik = fs.readdirSync(INK_DIR).filter((f) => f.endsWith('.png')).map((f) => f.replace(/\.png$/, ''));
  assert.strictEqual(ink.BUNDLED.size, 92, '白名单必须是 92 个（2026-12-23：58 + 地方 3 + 地方 5；2026-12-24 凌晨再 +19 个 1080p 地方/城市台，再 +4 个湖北地市台（荆州/鄂州/孝感/黄冈 新闻综合），再 +1 荆州垄上，上午再 +2 松滋综合/公安慢直播）');
  assert.deepStrictEqual([...tv].sort(), [...ink.BUNDLED].sort(), 'web/logo/tv 与白名单必须一一对应');
  assert.deepStrictEqual([...ik].sort(), [...ink.BUNDLED].sort(), 'web/logo/ink 与白名单必须一一对应');
});

test('台标素材：卫视去文字 256 方形；央视频/剧场/国学保持官方原版整幅（带下标识）', () => {
  // 素材由 tools/make-mark-logos.py 从 tools/logo-src 生成。
  //   · 卫视：图形去文字、256×256 方形画布；
  //   · 央视频 21 个 + 3 剧场 + 国学频道：**官方原版整幅**（2026-12-15 二改：不再行切去
  //     「综合/体育」—— 用户要求带下标识）→ tv/ 下文件必须与 tools/logo-src 官方原图
  //     逐字节一致；ink 同名同尺寸（只换色不换构图）。尺寸钉死是防「有人拿回老素材/直接改图」。
  const SRC_DIR = path.join(ROOT, 'tools', 'logo-src');
  const pngSize = (buf) => ({ w: buf.readUInt32BE(16), h: buf.readUInt32BE(20) });
  const isOrig = (n) => n.startsWith('CCTV') || n === 'CGTN' || n === 'CETV1' || n === '国学频道';
  let origCount = 0;
  for (const name of ink.BUNDLED) {
    const tvBuf = fs.readFileSync(path.join(TV_DIR, name + '.png'));
    const tv = pngSize(tvBuf);
    const ik = pngSize(fs.readFileSync(path.join(INK_DIR, name + '.png')));
    assert.deepStrictEqual(tv, ik, `${name}: tv/ink 尺寸必须一致`);
    if (isOrig(name)) {
      origCount++;
      const srcBuf = fs.readFileSync(path.join(SRC_DIR, name + '.png'));
      assert.ok(tvBuf.equals(srcBuf), `${name}: tv/ 必须与官方原图逐字节一致（不要裁切/缩放）`);
    } else {
      assert.deepStrictEqual(tv, { w: 256, h: 256 }, `${name} 统一 256×256 方形画布（卫视 / 地方台）`);
    }
  }
  assert.strictEqual(origCount, 25, '原版整幅应为 25 个：央视频 21 + 3 剧场 + 国学频道');
});

test('内置清单 134 条线路（去重 97 个频道）全部能落到随包台标（按 URL 或按频道名）', () => {
  const m3u = fs.readFileSync(path.join(ROOT, 'web', 'playlists', 'nemo.m3u'), 'utf8');
  const entries = m3u.split(/\r?\n/).filter((l) => l.startsWith('#EXTINF'))
    .map((l) => ({
      logo: (l.match(/tvg-logo="([^"]*)"/) || [])[1] || '',
      name: l.slice(l.lastIndexOf(',') + 1).trim(),
    }))
    .filter((e) => e.name);
  assert.strictEqual(entries.length, 134, 'nemo.m3u 应有 134 条线路 / 去重后 97 个频道（海外 6（CGTN 六语 + 纪录，与央视频同名合并）+ 央视频 24 + 卫视 33（4K 频点并入同名台）+ 地方台 34；不含已删除的东方卫视测试信号线路 155）');
  for (const e of entries) {
    const loc = (e.logo && ink.localLogo(e.logo)) || ink.localLogoForName(e.name);
    assert.match(loc, /^\.\/logo\/tv\//, `${e.name} 没有随包台标（logo=${e.logo || '无'}）`);
    const file = path.basename(decode(loc));
    assert.ok(fs.existsSync(path.join(TV_DIR, file)), `${e.name} → ${file} 不存在`);
    assert.ok(fs.existsSync(path.join(INK_DIR, file)), `${e.name} → ink/${file} 不存在`);
  }
});

test('fanmingming 远程地址 → 随包路径（中文百分号编码 / %2B 都要认）', () => {
  const hn = 'https://fastly.jsdelivr.net/gh/fanmingming/live@master/tv/%E6%B9%96%E5%8D%97%E5%8D%AB%E8%A7%86.png';
  const loc = ink.localLogo(hn);
  assert.match(loc, /^\.\/logo\/tv\/.+\.png$/);
  assert.ok(fs.existsSync(path.join(TV_DIR, path.basename(decode(loc)))), '改写到磁盘上真实存在的文件');
  // 浅色主题（桩里 isDark=false）→ 墨色版
  assert.match(ink.logoSrc(hn), /^\.\/logo\/ink\//);

  const c5 = 'https://raw.githubusercontent.com/fanmingming/live/master/tv/CCTV5%2B.png';
  assert.strictEqual(decode(ink.localLogo(c5)), './logo/tv/CCTV5+.png');
  assert.ok(fs.existsSync(path.join(INK_DIR, 'CCTV5+.png')));
});

test('按频道名兜底：卫视全列 + 4K/高清后缀归一；白名单外返回空串', () => {
  const ws = [
    '湖南卫视', '浙江卫视', '东方卫视', '北京卫视', '江苏卫视', '湖北卫视', '广东卫视',
    '广西卫视', '黑龙江卫视', '海南卫视', '重庆卫视', '深圳卫视', '四川卫视', '河南卫视',
    '东南卫视', '贵州卫视', '江西卫视', '辽宁卫视', '安徽卫视', '河北卫视', '山东卫视',
    '天津卫视', '吉林卫视', '陕西卫视', '宁夏卫视', '内蒙古卫视', '云南卫视', '山西卫视',
    '青海卫视', '西藏卫视', '新疆卫视', '延边卫视', '西藏藏语卫视',
  ];
  assert.strictEqual(ws.length, 33);
  for (const n of ws) {
    const p = ink.localLogoForName(n);
    assert.match(p, /^\.\/logo\/tv\//, `${n} 必须命中随包台标`);
    assert.ok(fs.existsSync(path.join(TV_DIR, path.basename(decode(p)))), `${n} → ${p} 文件不存在`);
    // 墨色版也要认得（logoSrc 走的同一条 tvName 解析）
    assert.match(ink.logoSrc(p), /^\.\/logo\/ink\//, `${n} 浅色主题必须换墨色版`);
  }
  // 实际用户源里的显示名带画质后缀
  assert.strictEqual(ink.localLogoForName('湖南卫视4K'), ink.localLogoForName('湖南卫视'));
  assert.strictEqual(ink.localLogoForName('东方卫视HD'), ink.localLogoForName('东方卫视'));
  // 白名单外：不猜
  assert.strictEqual(ink.localLogoForName('湖南电视台'), '');
  assert.strictEqual(ink.localLogoForName('武汉台'), '');
  assert.strictEqual(ink.localLogoForName(''), '');
  // 未知远程地址原样放行（不改成不存在的本地文件）
  const custom = 'https://example.com/logos/自定义台.png';
  assert.strictEqual(ink.localLogo(custom), '');
  assert.strictEqual(ink.logoSrc(custom), custom);
});

test('长条判据 isWideMark：随包 CCTV* 22 张 + CGTN 共 23 张命中；卫视/CETV1/国学/远程不命中', () => {
  // 22 = CCTV1..17 + CCTV5+ / CCTV4K + 3 个剧场（640×320）+ CGTN（512×137）
  const wide = [...ink.BUNDLED].filter((n) => n.startsWith('CCTV') || n === 'CGTN');
  assert.strictEqual(wide.length, 23, '随包长条必须是 23 张（CCTV* 22 + CGTN）');
  for (const n of wide) {
    const enc = encodeURIComponent(n);
    assert.strictEqual(ink.isWideMark('./logo/tv/' + enc + '.png'), true, `${n} tv 必须命中`);
    assert.strictEqual(ink.isWideMark('./logo/ink/' + enc + '.png'), true, `${n} ink 必须命中`);
  }
  for (const n of ['湖南卫视', '浙江卫视', 'CETV1', '国学频道']) {
    assert.strictEqual(ink.isWideMark('./logo/tv/' + encodeURIComponent(n) + '.png'), false, `${n} 不该被缩`);
  }
  // 白名单外 / 远程未知地址不瞎猜
  assert.strictEqual(ink.isWideMark('https://example.com/tv/CCTV99.png'), false);
  assert.strictEqual(ink.isWideMark(''), false);
  // 接线：组件按 isWideMark 绑 .wide，CSS 对 .chan img.wide 有列表 / 紧凑 / 网格三条尺寸
  const vue = fs.readFileSync(path.join(ROOT, 'web-next', 'src', 'components', 'ChanLogo.vue'), 'utf8');
  assert.ok(vue.includes('isWideMark'), 'ChanLogo.vue 需用 isWideMark 绑 .wide');
  const css = fs.readFileSync(path.join(ROOT, 'web', 'vendor', 'b-theme.css'), 'utf8');
  assert.ok(css.includes('.chan img.wide'), 'b-theme.css 需重新构建（缺 .chan img.wide）');
  assert.ok(css.includes('body.compact .chan img.wide'), '缺紧凑档的 .wide 尺寸');
  assert.ok(css.includes('.chans.grid-mode .chan img.wide'), '缺网格档的 .wide 尺寸');
  // 四改：卫视基准 40 / 30 / 48 与 wide 补位 margin 5 / 4；应用图标按钮只剩 img 无 span
  assert.ok(css.includes('height:40px') && css.includes('height:48px'), '卫视四改尺寸需在 b-theme.css 里');
  const drawer = fs.readFileSync(path.join(ROOT, 'web-next', 'src', 'components', 'drawers', 'SettingsDrawer.vue'), 'utf8');
  const blk = drawer.slice(drawer.indexOf('id="setAppIconLight"'), drawer.indexOf('id="setAppIconDark"'));
  assert.ok(blk.length > 100 && !blk.includes('<span'), '应用图标按钮不应再带文字 span');
});

test('接线：侧栏产物要挂出按名映射，聚合层要调用它', () => {
  const sidebar = fs.readFileSync(path.join(ROOT, 'web', 'vendor', 'b-sidebar.js'), 'utf8');
  assert.ok(sidebar.includes('ktLocalLogoForName'), 'web/vendor/b-sidebar.js 需重新构建以导出 ktLocalLogoForName');
  assert.ok(sidebar.includes('ktLocalLogo'), 'b-sidebar.js 需导出 ktLocalLogo');
  const sources = fs.readFileSync(path.join(ROOT, 'web', 'js', '06-sources.js'), 'utf8');
  assert.ok(sources.includes('ktLocalLogoForName'), '06-sources.js 聚合后要按名兜底改写');
});
