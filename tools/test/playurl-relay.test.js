'use strict';
/* 央视频线路改写的边界（2026-12-19 晚，外部源播放失败；2026-12-23 同步 main 后补配置化断言）
 *
 * 现场：用户外部源（自建远程 relay）里的央视线路写成
 *   https://<第三方中继主机>/@<口令>/relay/ysp-cctv1.m3u8
 * 形状正好是 ysp-<台号>.m3u8。旧实现「不挑主机」，把它改到本机中继
 * http://127.0.0.2:39107/ysp/cctv1.m3u8 —— 本机中继被央视频 403 熔断后
 * 外部源的央视台全部「播放失败」，且一次都没请求外部地址。
 * 现在：只有本站（内置相对 /ysp/<台>.m3u8、同源绝对地址）才走本机中继，
 * 第三方主机上的 ysp-<台号>.m3u8 原样放行。
 * 网页端（无本机中继）：映射到「设置 › 智能 › 高级设置 › 央视频中继地址」配置的
 * 远程中继前缀；未配置则原样返回（源码里不写死任何个人中继地址）。
 * 测试里的主机名一律用 example.com 占位，不用真实地址。
 */
const { test } = require('node:test');
const assert = require('node:assert');
const { load } = require('./harness.js');

const ORIGIN = 'http://127.0.0.1:39107';
const RELAY_PREFIX = 'https://relay.example.com/akira/relay';
const REMOTE_AKIRA = RELAY_PREFIX + '/ysp-cctv1.m3u8';
const EXTERNAL = 'https://thirdparty.example.com/@demo/relay/ysp-cctv1.m3u8';

function appCtx(ids = ['cctv1', 'cctv2', 'cctv5p']) {
  const ctx = load();
  ctx.sandbox.__yspRelay = true;
  ctx.evalIn('yspIds = new Set(' + JSON.stringify(ids) + ')');
  ctx.r = (u) => ctx.evalIn('resolvePlayUrl(' + JSON.stringify(u) + ')');
  return ctx;
}

test('App 端：内置源的相对 /ysp/<台>.m3u8 仍走本机中继', () => {
  const { r } = appCtx();
  assert.strictEqual(r('/ysp/cctv1.m3u8'), ORIGIN + '/ysp/cctv1.m3u8');
  assert.strictEqual(r('/ysp/cctv5p.m3u8'), ORIGIN + '/ysp/cctv5p.m3u8');
});

test('App 端：外部源的远程 relay 地址原样直连（不再被本机中继截走）', () => {
  const { r } = appCtx();
  assert.strictEqual(r(EXTERNAL), EXTERNAL);
  assert.strictEqual(r(EXTERNAL + '?token=abc'), EXTERNAL + '?token=abc');
});

test('App 端：同源绝对地址仍归本机中继；不在中继名单的台与会员台不动', () => {
  const { r } = appCtx();
  assert.strictEqual(r(ORIGIN + '/legacy/ysp-cctv1.m3u8'), ORIGIN + '/ysp/cctv1.m3u8');
  assert.strictEqual(r('https://thirdparty.example.com/@demo/relay/ysp-cctv9.m3u8'),
    'https://thirdparty.example.com/@demo/relay/ysp-cctv9.m3u8');   // cctv9 不在 yspIds
  assert.strictEqual(r('/ysp/ysp-vip-jd.m3u8'), '/ysp/ysp-vip-jd.m3u8');
  assert.strictEqual(r('http://example.com/a.m3u8'), 'http://example.com/a.m3u8');
});

test('网页端（无本机中继）：未配置央视频中继地址 → 原样返回，不拼坏地址', () => {
  const { sandbox, evalIn } = load();
  assert.strictEqual(sandbox.__yspRelay, undefined);
  const r = (u) => evalIn('resolvePlayUrl(' + JSON.stringify(u) + ')');
  assert.strictEqual(r('/ysp/cctv1.m3u8'), '/ysp/cctv1.m3u8');
  assert.strictEqual(r(ORIGIN + '/ysp/cctv1.m3u8'), ORIGIN + '/ysp/cctv1.m3u8');
  assert.strictEqual(r(EXTERNAL), EXTERNAL);
});

test('网页端（无本机中继）：配置了央视频中继地址 → 映射到 <前缀>/ysp-<台>.m3u8，外部地址原样', () => {
  const { sandbox, evalIn } = load();
  sandbox.NEMO_ENDPOINTS = { yspRelay: RELAY_PREFIX };
  const r = (u) => evalIn('resolvePlayUrl(' + JSON.stringify(u) + ')');
  assert.strictEqual(r('/ysp/cctv1.m3u8'), REMOTE_AKIRA);
  assert.strictEqual(r(ORIGIN + '/ysp/cctv1.m3u8'), REMOTE_AKIRA);
  assert.strictEqual(r(EXTERNAL), EXTERNAL);
});
