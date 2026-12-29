#!/usr/bin/env node
/**
 * 小丑鱼（Nemo）自检脚本 · 供 AI / 维护者改动后 30 秒内判断有没有踩坏契约
 *
 * 用法：
 *   node docs/verify-nemo.mjs                # 仓库根目录执行：自动定位仓库
 *   node verify-nemo.mjs --repo <仓库路径>    # 显式指定仓库
 *   NEMO_REPO=/path/to/Nemo node docs/verify-nemo.mjs
 *
 * 定位：只覆盖「静态契约 + 项目自带单测」这一层（约 2 秒）。
 *      浏览器冒烟（tools/smoke/run-web.sh，约 4 分钟）与真机验收见
 *      nemo-test-cases.md 的 L1 / L2 层，不在这里重复。
 */
import { readFileSync, readdirSync, existsSync, statSync } from 'node:fs';
import { join, dirname, resolve } from 'node:path';
import { execFileSync, spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

const HERE = dirname(fileURLToPath(import.meta.url));
// 脚本放在仓库 docs/ 下时自动定位仓库根；否则退回 --repo / NEMO_REPO / 默认工作副本
const IN_REPO_DOCS = existsSync(join(HERE, '..', 'web', 'index.html')) ? resolve(HERE, '..') : null;
const argRepoIdx = process.argv.indexOf('--repo');
const REPO = resolve(
  argRepoIdx >= 0 && process.argv[argRepoIdx + 1]
    ? process.argv[argRepoIdx + 1]
    : process.env.NEMO_REPO || IN_REPO_DOCS || resolve(process.cwd())
);

const results = [];
const info = [];
function record(id, name, status, detail = '') {
  results.push({ id, name, status, detail });
  const tag = status === 'PASS' ? 'PASS' : status === 'FAIL' ? 'FAIL' : 'SKIP';
  const line = `${tag}  ${id.padEnd(4)} ${name}${detail ? ' — ' + detail : ''}`;
  console.log(line);
}
function check(id, name, fn) {
  try {
    const detail = fn();
    if (detail && typeof detail === 'object' && detail.skip) record(id, name, 'SKIP', detail.reason || '');
    else record(id, name, 'PASS', typeof detail === 'string' ? detail : '');
  } catch (e) {
    record(id, name, 'FAIL', String(e && e.message ? e.message : e).split('\n')[0]);
  }
}
function must(cond, msg) {
  if (!cond) throw new Error(msg);
}
function read(rel) {
  const p = join(REPO, rel);
  must(existsSync(p), `缺少文件 ${rel}`);
  return readFileSync(p, 'utf8');
}
function listJs(dirRel) {
  const dir = join(REPO, dirRel);
  must(existsSync(dir), `缺少目录 ${dirRel}`);
  return readdirSync(dir).filter((f) => f.endsWith('.js')).sort();
}

console.log(`\n小丑鱼自检 · 仓库：${REPO}\n${'─'.repeat(72)}`);

/* ══════════════ A. 仓库与版本 ══════════════ */
let conf = {};
check('A1', 'Tauri 配置：产品名 / 标识 / 版本', () => {
  conf = JSON.parse(read('src-tauri/tauri.conf.json'));
  must(conf.productName === '小丑鱼', `productName=${conf.productName}`);
  must(conf.identifier === 'top.wusi321.nemo', `identifier=${conf.identifier}`);
  must(/^\d+\.\d+\.\d+$/.test(conf.version), `version=${conf.version}`);
  return `v${conf.version} · ${conf.identifier}`;
});
check('A2', '版本号与 git tag 对齐（v<version> 存在）', () => {
  const tags = execFileSync('git', ['tag', '--list'], { cwd: REPO, encoding: 'utf8' }).split('\n');
  must(tags.includes(`v${conf.version}`), `已打 tag 里没有 v${conf.version}`);
  return `v${conf.version} 已打 tag`;
});
check('A3', '许可证文件存在且为 NNCL-1.0（非商业），随包第三方 GPL 原文在 licenses/', () => {
  const lic = read('LICENSE-NONCOMMERCIAL.md');
  must(/NNCL-1\.0/.test(lic) && /非商业许可/.test(lic), 'LICENSE-NONCOMMERCIAL.md 不是 NNCL-1.0');
  const gpl = read('licenses/GPL-2.0.txt');
  must(/GNU GENERAL PUBLIC LICENSE/.test(gpl) && /Version 2/.test(gpl), 'licenses/GPL-2.0.txt 不是 GPL-2.0 原文');
  return 'NNCL-1.0（自有代码）+ GPL-2.0（随包第三方）';
});
check('A4', '发版工作流资产口径（nemo 主资产 + sha256 自检）', () => {
  const yml = read('.github/workflows/release.yml');
  for (const key of ['nemo-full-arm64.zip', '.sha256', '出厂自检']) {
    must(yml.includes(key), `release.yml 缺 ${key}`);
  }
  must(!yml.includes('moyutai-full-arm64') && !yml.includes('kaitai-full-arm64'), 'release.yml 不应再含旧名兼容副本');
  return '主资产 + 哈希出厂自检';
});

/* ══════════════ B. 前端完整性 ══════════════ */
let html = '';
check('B1', 'index.html 引入全部 web/js/*.js 且顺序无遗漏', () => {
  html = read('web/index.html');
  const files = listJs('web/js');
  const refs = [...html.matchAll(/<script[^>]+src="\.?\/?([^"]+)"[^>]*>/g)]
    .map((m) => m[1])
    .filter((s) => s.startsWith('js/'))
    .map((s) => s.replace(/^js\//, ''));
  const missing = files.filter((f) => !refs.includes(f));
  const dup = refs.filter((f, i) => refs.indexOf(f) !== i);
  must(missing.length === 0, `未被 index.html 引用的脚本：${missing.join(', ')}`);
  must(dup.length === 0, `重复引用：${[...new Set(dup)].join(', ')}`);
  must(refs.length === files.length, `引用 ${refs.length} 个，磁盘 ${files.length} 个`);
  return `${files.length} 个脚本一一对应`;
});
check('B2', 'web/js 全部脚本 node --check 通过', () => {
  const files = listJs('web/js');
  const bad = [];
  for (const f of files) {
    const r = spawnSync(process.execPath, ['--check', join(REPO, 'web/js', f)], { encoding: 'utf8' });
    if (r.status !== 0) bad.push(`${f}: ${(r.stderr || '').split('\n')[0]}`);
  }
  must(bad.length === 0, bad.slice(0, 3).join(' | '));
  return `${files.length} / ${files.length} 语法通过`;
});
check('B3', 'index.html 关键挂载点 / 抽屉遮罩齐全', () => {
  const ids = ['topbar', 'rail', 'screen', 'nowbar', 'updStrip', 'updDlg',
    'settingsScrim', 'notifyScrim', 'aiScrim', 'epgGridScrim', 'watchScrim', 'watchBar'];
  const lost = ids.filter((id) => !new RegExp(`id="${id}"`).test(html));
  must(lost.length === 0, `缺 id：${lost.join(', ')}`);
  return `${ids.length} 个锚点在位`;
});
check('B4', 'index.html 引用的本地静态资源全部存在', () => {
  const refs = [...html.matchAll(/(?:src|href)="(?!https?:|#)([^"]+)"/g)]
    .map((m) => m[1])
    .filter((u) => !u.startsWith('http') && !u.startsWith('data:'));
  const lost = refs.filter((u) => {
    const rel = u.replace(/^\.\//, '').replace(/^\//, '');
    return !existsSync(join(REPO, 'web', rel));
  });
  must(lost.length === 0, `缺资源：${[...new Set(lost)].slice(0, 5).join(', ')}`);
  return `${new Set(refs).size} 个本地引用均存在`;
});
check('B5', 'web-next 构建产物（抽屉 / 侧栏 / 舞台 / 主题）存在且有内容', () => {
  const want = ['web/vendor/b-drawers.js', 'web/vendor/b-sidebar.js', 'web/vendor/b-stage.js',
    'web/vendor/b-topbar.js', 'web/vendor/b-theme.css'];
  const lost = want.filter((p) => !existsSync(join(REPO, p)) || statSync(join(REPO, p)).size < 500);
  must(lost.length === 0, `缺产物或过小：${lost.join(', ')}`);
  return `${want.length} 个产物就位（b-drawers ${Math.round(statSync(join(REPO, want[0])).size / 1024)} KB）`;
});

/* ══════════════ C. 关键业务契约 ══════════════ */
check('C1', '设置面板 7 个分类页签齐全（SET-V2）', () => {
  // SET-V2（2026-12-16）：7 类按任务重划（外观 / 播放与频道 / 录制与预约 / 智能 / 快捷键 / 数据与更新 / 关于），
  // 页签文案改由 <span class="nav-t"> 承载（带图标按钮）。
  const vue = read('web-next/src/components/drawers/SettingsDrawer.vue');
  const tabs = [...vue.matchAll(/data-stab="([a-z]+)"/g)].map((m) => m[1]);
  const want = ['appearance', 'play', 'rec', 'smart', 'keys', 'data', 'about'];
  must(JSON.stringify(tabs) === JSON.stringify(want), `实际页签：${tabs.join(', ')}`);
  for (const label of ['外观', '播放与频道', '录制与预约', '智能', '快捷键', '数据与更新', '关于']) {
    must(vue.includes(`<span class="nav-t">${label}</span>`), `页签文案缺「${label}」`);
  }
  return '外观/播放与频道/录制与预约/智能/快捷键/数据与更新/关于';
});
check('C2', '⌘ 快捷键表完整（hotkeys.rs 19 条）', () => {
  const rs = read('src-tauri/src/hotkeys.rs');
  const block = rs.slice(rs.indexOf('const CMD_KEYS'), rs.indexOf('\n];', rs.indexOf('const CMD_KEYS')));
  const rows = [...block.matchAll(/^\s*CmdKey\s*\{/gm)];
  must(rows.length === 19, `CMD_KEYS 表 ${rows.length} 条，应为 19`);
  for (const act of ['"pause"', '"pip"', '"retry"', '"fav"', '"search"', '"checkupd"',
    '"settings"', '"rec"', '"ai"', '"book"', '"watch"', '"epggrid"', '"fullscreen"']) {
    must(rs.includes(act), `缺动作 ${act}`);
  }
  return '19 条动作键位表在位';
});
check('C3', 'AI 服务商预设 6 项（含自定义）', () => {
  const ai = read('web/js/70-epg-ai.js');
  must(/const AI_PRESETS\s*=\s*\[/.test(ai), '没有 AI_PRESETS');
  const n = (ai.match(/^\s*\{\s*id:\s*'/gm) || []).length;
  for (const name of ['DeepSeek', '通义千问', 'Kimi', '智谱GLM', 'OpenAI', '自定义']) {
    must(ai.includes(`name: '${name}'`), `缺预设 ${name}`);
  }
  return `${n} 项预设`;
});
check('C4', 'EPG 兜底源与内置清单头（三源）', () => {
  const epg = read('web/js/33-epg-domain.js');
  must(epg.includes('EPG_FALLBACK_URL') && epg.includes('fanmingming/live'), '缺 fanmingming 兜底');
  const m3u = read('web/playlists/nemo.m3u');
  const head = m3u.split('\n')[0];
  const urls = (head.match(/https?:\/\/[^\s"]+/g) || []);
  must(urls.length === 3, `清单头 EPG 地址 ${urls.length} 条，应为 3`);
  const n = (m3u.match(/^#EXTINF/gm) || []).length;
  must(n === 134, `内置默认源 ${n} 行，应为 134（134 条线路 / 去重后 97 个频道：海外 6（CGTN 六语 + 纪录，与央视频合并）+ 央视频 24 + 卫视 33（4K 频点并入同名台）+ 地方台 34 → 97；东方卫视已删除 bestv 155 测试信号线路）`);
  return `3 源 EPG · 内置源 ${n} 行`;
});
check('C5', '默认设置关键值（README/手册口径）', () => {
  const s = read('web/js/01-settings.js');
  const want = ["theme: 'light'", "density: 'normal'", "resume: true", "hwdec: true",
    "hq: 'off'", "skin: 'default'", "autoInstall: true", "appIconLight: 'g1-light'", "appIconDark: 'g1-dark'"];
  const bad = want.filter((w) => !s.includes(w));
  must(bad.length === 0, `默认值漂移：${bad.join(' / ')}`);
  return '9 项默认值与手册一致（SET-V2：Dock 图标稿 g1-light / g1-dark）';
});
check('C6', '服务端点不硬编码（配置层 + 一起看/启动脚本无裸 URL）', () => {
  const cfg = read('web/js/00-config.js');
  const st = read('web/js/00-store.js');
  must(st.includes("endpointStore: 'nemo-endpoints'"), '缺 STORE_KEYS.endpointStore');
  must(cfg.includes('STORE_KEYS.endpointStore'), '00-config 未走 STORE_KEYS.endpointStore');
  const files = ['web/js/00-config.js', 'web/js/80-watch.js', 'web/js/84-watch-boot.js'];
  const hits = [];
  for (const f of files) {
    read(f).split('\n').forEach((line, i) => {
      const t = line.trim();
      if (t.startsWith('*') || t.startsWith('//') || t.startsWith('/*')) return;
      if (/https?:\/\//.test(t)) hits.push(`${f}:${i + 1}`);
    });
  }
  must(hits.length === 0, `出现非注释端点：${hits.slice(0, 3).join(', ')}`);
  return '端点只从 设置›智能›高级设置 / 部署注入 读取';
});
check('C7', '内置源清单（sources.json 只含只读内置源且文件存在）', () => {
  const src = JSON.parse(read('web/sources.json'));
  const arr = Array.isArray(src) ? src : src.sources;
  must(Array.isArray(arr) && arr.length >= 1, 'sources.json 无源');
  for (const s of arr) {
    must(s.builtin === true, `源 ${s.id} 未标 builtin`);
    must(!s.url, `内置源 ${s.id} 不应带远程 url`);
    must(existsSync(join(REPO, 'web', s.file)), `内置清单缺失 ${s.file}`);
  }
  return `${arr.length} 个内置源 · ${arr.map((s) => s.id).join(', ')}`;
});
check('C8', '录制默认目录口径（Movies/小丑鱼，兼容旧 Movies/摸鱼台 与 Movies/KaiTai）', () => {
  const rs = read('src-tauri/src/paths.rs');
  must(rs.includes('"小丑鱼"') && rs.includes('"摸鱼台"') && rs.includes('"KaiTai"'), '录制默认目录常量缺失');
  must(rs.includes('default_recording_root'), '缺 default_recording_root');
  return '新默认 ~/Movies/小丑鱼 · 旧目录（摸鱼台 / KaiTai）存在则沿用';
});
check('C9', '存储键改名迁移与旧 bundle 数据接管就位', () => {
  const st = read('web/js/00-store.js');
  must(st.includes('LEGACY_STORE_KEYS') && st.includes("'kaitai-book-list'"), '缺 00-store 旧键迁移');
  const rs = read('src-tauri/src/paths.rs');
  must(rs.includes('adopt_legacy_data_home') && rs.includes('top.wusi321.kaitai'), '缺 paths.rs 旧 bundle 数据接管');
  const main = read('src-tauri/src/main.rs');
  must(main.indexOf('adopt_legacy_data_home()') < main.indexOf('tauri::Builder::default()'), '数据接管必须在 Builder 之前');
  return 'localStorage 旧键复制 + 旧 bundle 数据/WebView 存储接管';
});

/* ══════════════ D. 项目自带测试闸门 ══════════════ */
check('D1', '项目单测 tools/test/run.sh 全绿（≥100 例）', () => {
  const r = spawnSync('bash', ['tools/test/run.sh'], { cwd: REPO, encoding: 'utf8', timeout: 240000 });
  const out = `${r.stdout || ''}\n${r.stderr || ''}`;
  must(r.status === 0, `run.sh 退出码 ${r.status}`);
  const pass = Number((out.match(/^# pass (\d+)/m) || [])[1] || 0);
  const fail = Number((out.match(/^# fail (\d+)/m) || [])[1] || -1);
  must(fail === 0, `单测 fail=${fail}`);
  must(pass >= 100, `单测通过 ${pass} 例，少于 100`);
  return `110 层闸门 · ${pass} 例通过 / 0 失败`;
});
check('D2', '冒烟脚本可执行且清单 ≥20 项', () => {
  const sh = read('tools/smoke/run-web.sh');
  must(sh.length > 500, 'run-web.sh 异常');
  const r = spawnSync('bash', ['tools/smoke/run-web.sh', '--list'], { cwd: REPO, encoding: 'utf8' });
  must(r.status === 0, `--list 退出码 ${r.status}`);
  const items = (r.stdout || '').split('\n').filter((l) => l.trim());
  must(items.length >= 20, `清单 ${items.length} 项，少于 20`);
  return `${items.length} 项页面契约`;
});
check('D3', '冒烟依赖（playwright-core）是否可跑浏览器层', () => {
  let ok = true;
  try { execFileSync(process.execPath, ['-e', "require.resolve('playwright-core')"], { cwd: REPO, stdio: 'ignore' }); }
  catch { ok = false; }
  if (!ok) return { skip: true, reason: '仓库未安装 playwright-core；跑 L1 前先 npm i --no-save playwright-core（约 4 分钟）' };
  return 'playwright-core 可用';
});
check('D4', 'CI 冒烟跑在 macOS（防止跨平台样式基线误红）', () => {
  const yml = read('.github/workflows/smoke-web.yml');
  must(/runs-on:\s*\[\s*macos/.test(yml) || /runs-on:\s*macos-/.test(yml), 'smoke-web.yml 不在 macOS runner');
  return 'runs-on: macos-*';
});

/* ══════════════ E. 静态卫生与安全 ══════════════ */
check('E1', '仓库内无敏感凭据 / 私钥特征', () => {
  const dirs = ['web/js', 'src-tauri/src', 'server/livekit-token/src'];
  const hits = [];
  const scan = (dir) => {
    const abs = join(REPO, dir);
    if (!existsSync(abs)) return;
    for (const f of readdirSync(abs)) {
      const p = join(abs, f);
      if (statSync(p).isDirectory()) { scan(`${dir}/${f}`); continue; }
      if (!/\.(js|mjs|rs|ts|json|toml)$/.test(f)) continue;
      const t = readFileSync(p, 'utf8');
      if (/sk-[A-Za-z0-9]{20,}/.test(t) || /BEGIN [A-Z ]*PRIVATE KEY/.test(t)) hits.push(`${dir}/${f}`);
    }
  };
  dirs.forEach(scan);
  must(hits.length === 0, `疑似凭据：${hits.join(', ')}`);
  return '3 个源码目录扫描干净';
});
check('E2', '敏感/产物文件未被 git 跟踪', () => {
  const out = execFileSync('git', ['ls-files'], { cwd: REPO, encoding: 'utf8' }).split('\n');
  const bad = out.filter((f) => /(^|\/)(\.dev\.vars|web\/config\.js|\.env)$/.test(f) || f.startsWith('src-tauri/target/'));
  must(bad.length === 0, `被跟踪：${bad.slice(0, 3).join(', ')}`);
  return '未跟踪密钥与构建产物';
});
check('E3', '关键文档齐全且非空', () => {
  const docs = ['README.md', 'DESIGN.md', 'AGENTS.md', 'CHANGELOG.md',
    'docs/HANDBOOK.html', 'docs/CODEMAP.html', 'docs/architecture.md',
    'docs/ui-contract.md', 'docs/validation-map.md', 'docs/tauri2-migration.md'];
  const lost = docs.filter((d) => !existsSync(join(REPO, d)) || statSync(join(REPO, d)).size < 1000);
  must(lost.length === 0, `缺失/过小：${lost.join(', ')}`);
  return `${docs.length} 份文档就位`;
});
check('E4', 'CHANGELOG 顶层版本 = 当前版本', () => {
  const log = read('CHANGELOG.md');
  const m = /^## v(\S+)/m.exec(log);
  must(m, '无 ## v 版本标题');
  must(m[1] === conf.version, `CHANGELOG 顶层 v${m[1]} ≠ tauri.conf v${conf.version}`);
  return `v${m[1]}`;
});
check('E5', 'README 关键信息（应用名 / 配置口径）', () => {
  // 2026-12-17：README 精简为面向使用者的功能导览（删去安装、构建发版、测试入口等开发向章节），
  // 这里只保留仍应出现在 README 的两个对外口径词；测试入口等改由 docs/nemo-test-cases.md 承载。
  const md = read('README.md');
  for (const s of ['小丑鱼', 'user-prefs.json']) {
    must(md.includes(s), `README 缺「${s}」`);
  }
  return '应用名 + 配置口径';
});
check('E6', '.changes 交付记录格式样例存在', () => {
  const dir = join(REPO, '.changes');
  const files = readdirSync(dir).filter((f) => f.endsWith('.md') && f !== 'README.md');
  must(files.length >= 10, `.changes 记录仅 ${files.length} 份`);
  return `${files.length} 份变更记录`;
});

/* ══════════════ 汇总 ══════════════ */
const pass = results.filter((r) => r.status === 'PASS').length;
const fail = results.filter((r) => r.status === 'FAIL').length;
const skip = results.filter((r) => r.status === 'SKIP').length;
console.log('─'.repeat(72));
console.log(`汇总：PASS ${pass} · FAIL ${fail} · SKIP ${skip}`);
if (fail) {
  console.log('\n失败项：');
  for (const r of results.filter((x) => x.status === 'FAIL')) console.log(`  - ${r.id} ${r.name}：${r.detail}`);
}
console.log('');
process.exit(fail ? 1 : 0);
