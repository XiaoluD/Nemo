---
area: sources
type: change
since: v2.1.5
---

内置默认源「地方台」分区补 19 条官方直连 1080p（2026-12-24 凌晨）：

1. 新增（`web/playlists/nemo.m3u` 地方台分区末尾，均去代理真直连实测 1920×1080 首片可播）：
   - 浙江地面 7 套（`ali-m-l.cztv.com/channels/lantian/<ch>/1080p.m3u8`，与浙江国际同域）：钱江都市 channel002、经济生活 channel03、教科 channel004、民生休闲 channel006、公共新闻 channel07、经视 channel003、新闻频道 channel007（中国蓝新闻正播；channel009 是彩条占位测试卡，弃用）
   - 广西国际（`hlscdn.liangtv.cn`，3.6Mbps）、南国都市（`tencentplay.gztv.com`，1080p50，1.3–3.0Mbps）
   - 天津滨海新闻综合（`traffic.jbh.tjbh.com`，1080p50）、广安公共（`live1.gatv.com.cn:85`，3.2Mbps）、来宾综合（`zb.gxlbamc.com:1935`，3.2Mbps）
   - 邯郸新闻综合 / 公共频道 / 科技教育（`jwcdnqx.hebyun.com.cn`，冀云，1080p；公共/科教实时码率 0.26–0.28Mbps 偏低）
   - 梨园（`dxtx.hntv.tv`，河南台，2.4Mbps）
   - 湖北 3 条（长江云签名直连，auth_key 有效至 2027-12-31）：仙桃综合频道（1080p30，2.3Mbps）、天门综合（1080p，1.1Mbps）、随州综合（1080p，码率约 0.27Mbps 画质偏低，按用户要求一并收录）
2. 规模：126 条线路 / 92 个频道名（海外 4 + 央视频 30 + 卫视 35 + 地方台 27）；聚合后 90 行；侧栏地方台 27 个。
3. 台标：新增 19 张（`tools/logo-src` + `web/logo/{tv,ink}`，85 张）。来源：fanmingming 7、iptv-org/tvchinese 3、epg.112114.xyz 7（走本地代理）、zbds 1、nettv 1（走本地代理）。规则：白底/深底整幅图走 SQUARE_TILE（浙江经视/天津滨海新闻综合/广安公共/邯郸新闻综合/邯郸公共频道/邯郸科技教育/天门综合 7 个），钱江都市为纯白透明标走新增 KEEP_WHOLE 整幅保留，其余透明标走默认连通域去文字。`ink.js` BUNDLED 同步 85。
4. 未加：
   - 南京教科：复测实为 1280×720（非 1080p），不满足「1080p」门槛。
   - 湖北鄂州/孝感/黄冈（1080p）：无 Referer 时 403，当前播放链路不带 Referer，加入即不可播；待决定是否加 Referer 支持。
   - B 表（授权 CDN/第三方/裸 IP）与 C 表（县级官方域约 30 条）未动。
5. 同步：`web/sources.json`、`docs/verify-nemo.mjs`（126 行）、`logo-local.test.js`（BUNDLED 85 / 126 条 / 92 频道）、手册/用例；`npm run build:all` 重建 vendor。
