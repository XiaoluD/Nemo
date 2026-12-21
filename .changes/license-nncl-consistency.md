---
area: release
type: docs
since: v2.1.6
---

许可与声明全局对齐非商业许可（NNCL-1.0），并把许可原文与第三方声明真正放进安装包

- 关于弹窗改为「内置 libmpv 的 IPTV 直播客户端 · 非商业许可 NNCL-1.0」（原仍写 GPL-2.0，已编进旧包）。
- 发版包补齐三份文件：`Contents/Resources/LICENSE-NONCOMMERCIAL.md`（自有代码许可原文）、`THIRD-PARTY.txt`（写明自有代码按 NNCL-1.0、随包第三方组件依其各自许可）、`licenses/GPL-2.0.txt`（随包 GPL 构建的 libmpv / FFmpeg 原文）；打包脚本缺任一件直接失败，不再静默跳过。
- README、用户手册、测试用例、迁移文档与自检脚本的许可表述同步更新；`licenses/` 目录保留第三方组件许可原文。
- v2.1.4 及更早版本按 GPL-2.0 已授予的权利不受影响（见 LICENSE-NONCOMMERCIAL.md 第 5 条）。
