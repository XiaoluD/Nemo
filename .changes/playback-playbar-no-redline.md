---
area: playback
type: change
since: v2.1.8
---

播放条顶部那条常亮红线去掉了，栏顶改为由渐变自然过渡到画面。

- 原来贴在播放条上沿的 2px 品牌红（`border-top: 2px solid var(--color-danger)`）无论静止、播放还是出错都常亮，压在全宽画面上像一条警戒线，且不对应栏里任何状态；现已删除，也没有换成别的分隔线
- 按钮、间距、40px 点击热区、7 个控件的顺序与图标全部不变（改动只在 `web-next/src/theme/theme.css` 的 `.playbar` 一条 `border-top: 0`）
