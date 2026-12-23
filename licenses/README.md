# 第三方组件许可

小丑鱼 Nemo 自身代码（本仓库中除第三方组件以外的部分）按根目录的
[`LICENSE-NONCOMMERCIAL.md`](../LICENSE-NONCOMMERCIAL.md)（小丑鱼 Nemo 非商业许可 1.0，NNCL-1.0）分发。

本目录存放**随包分发**的第三方组件的许可原文：

| 文件 | 适用组件 | 说明 |
|---|---|---|
| `GPL-2.0.txt` | mpv、FFmpeg（Homebrew GPL 构建） | 发版包 `Contents/Frameworks/` 内随包分发，GPL 要求随附原文 |

其他第三方组件（libass=ISC、libplacebo=LGPL-2.1-or-later、LuaJIT=MIT 等）的许可与清单见发版包内 `THIRD-PARTY.txt`。

发版包内对应位置（由 `scripts/package-macos.sh` 拷贝，见 `Contents/Resources/`）：

- `LICENSE-NONCOMMERCIAL.md` —— 小丑鱼自身代码的许可原文
- `THIRD-PARTY.txt` —— 随包第三方组件清单与许可说明
- `licenses/GPL-2.0.txt` —— GPL v2 原文

> 历史说明：本仓库 v2.1.4 及更早版本整体按 GPL-2.0 发布；自 NNCL-1.0 起的新版本按新许可授权，
> 既往已发布版本所授予的权利不受影响（见 `LICENSE-NONCOMMERCIAL.md` 第 5 条）。
