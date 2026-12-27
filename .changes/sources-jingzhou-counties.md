---
area: sources
type: change
since: v2.1.5
---

地方台在荆州垄上之后再补两台（同走 cjyun 主机 Referer）：松滋综合、公安慢直播。

- 松滋综合：长江云官方签名 720p25（songzi-live21.cjyun.org/10194，s10194-songzi-tv1），auth_key 有效期到 2026-12-31 23:59:59
- 公安慢直播：gongan-live21.cjyun.org/10088（s10088-gatv3），1080p30 景区摄像头画面——公安综合频道（s10088-gatv1）已从长江云后台下架，无签名回 403，暂不可用
- 两条取自长江云 App 公开接口 app.cjyun.org/video/player/streamlist?site_id=<站>&live_type=1（10088=公安）
- 台标：松滋取自官方「松滋融媒」logo 的彩色徽标（去白底、只留图形）；公安慢直播用长江云 CMS 给该流的官方 icon
- 内置源规模：99 个频道 / 134 条线路（地方台 34）；随包台标 92 套
