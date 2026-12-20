'use strict';
/* 防回归闸门（2026-12-20）：源码、脚本与文档里不许再出现个人中继域名 / 个人服务器 IP。
 *
 * 起因：v1.8.2 起网页版央视频中继与一起看邀请链接写死了个人域名，watch 侧也写死过
 * 个人服务地址（2026-12-08 才搬进 ENDPOINTS）。2026-12-20 全部清掉并改为配置项：
 *   - 一起看网页地址  → ENDPOINTS.watchWeb（设置 › 智能 › 高级设置）
 *   - 央视频中继地址  → ENDPOINTS.yspRelay（同上）
 *   - 服务地址 / 信令  → ENDPOINTS.watchApi + 同源 wss://<location.host>/lk
 * 单靠人记不住；这里把「哪些串绝不能回来」写成静态扫描，跑在 tools/test/run.sh 里。
 *
 * 允许保留的只有 bundle id（top.wusi321.nemo / top.wusi321.kaitai）—— 那是数据目录名，
 * 改了会让老用户设置全丢，规则用「wusi321.top」带点域名形态来区分，bundle id 不含它。
 */
const { test } = require('node:test');
const assert = require('node:assert');
const fs = require('fs');
const path = require('path');

const ROOT = path.join(__dirname, '..', '..');

// 目录：不扫生成物 / 依赖 / 构建缓存
const SKIP_DIRS = new Set(['.git', 'node_modules', 'target', 'dist', 'vendor', '.workbuddy']);
// 文件：只扫文本类（二进制里出现字节巧合不算）
const TEXT_EXT = new Set(['.js', '.mjs', '.cjs', '.ts', '.vue', '.rs', '.html', '.md', '.json',
  '.sh', '.yml', '.yaml', '.css', '.toml', '.py', '.txt', '.xml', '.plist', '.svg']);

const FORBIDDEN = [
  { name: '个人域名 wusi321.top', re: /wusi321\.top/i },
  { name: '个人服务器 IP 101.132.78.110', re: /101\.132\.78\.110/ },
  { name: '旧演示口令片段', re: /WSX3edc4rfv/i },
];

function walk(dir, out) {
  for (const ent of fs.readdirSync(dir, { withFileTypes: true })) {
    if (ent.name === '.git' || ent.name === 'node_modules') continue;
    const p = path.join(dir, ent.name);
    if (ent.isDirectory()) {
      if (SKIP_DIRS.has(ent.name)) continue;
      walk(p, out);
    } else if (ent.isFile() && TEXT_EXT.has(path.extname(ent.name).toLowerCase())) {
      out.push(p);
    }
  }
}

test('源码 / 脚本 / 文档不含写死的个人域名、服务器 IP 与旧口令片段', () => {
  const files = [];
  walk(ROOT, files);
  assert.ok(files.length > 100, '扫描面太小（只扫到 ' + files.length + ' 个文件），检查 walk 是否失效');
  const hits = [];
  for (const f of files) {
    const rel = path.relative(ROOT, f);
    // 本文件自身列出了禁用串（正则转义写法不会命中，这里再显式跳过，防止将来改成字符串字面量）
    if (rel === path.join('tools', 'test', 'no-hardcoded-endpoints.test.js')) continue;
    let text;
    try { text = fs.readFileSync(f, 'utf8'); } catch (_) { continue; }
    for (const rule of FORBIDDEN) {
      if (rule.re.test(text)) hits.push(rel + '  ← ' + rule.name);
    }
  }
  assert.deepStrictEqual(hits, [], '发现写死的个人地址 / 口令片段（改用 ENDPOINTS 配置或环境变量）：\n  ' + hits.join('\n  '));
});

test('bundle id（top.wusi321.nemo / kaitai）不算命中，规则不会误伤数据目录名', () => {
  const sample = "identifier = 'top.wusi321.nemo'; legacy 'top.wusi321.kaitai'";
  for (const rule of FORBIDDEN) assert.ok(!rule.re.test(sample), rule.name + ' 误伤了 bundle id');
});
