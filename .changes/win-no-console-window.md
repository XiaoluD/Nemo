---
area: release
type: fix
since: v2.1.4
---
Windows 打开小丑鱼时，屏幕后面不再弹出一个 cmd 黑框。

- 移植回来的 Windows 外壳漏了「GUI 子系统」声明（`#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]`），exe 被当成控制台程序，双击启动时系统会先在后面开一个空的命令行窗口。
- 补回该声明后 release 包以纯窗口程序启动，不再有黑框；日志仍照常写入 `%APPDATA%\top.wusi321.nemo\tick.log`，debug 构建保留控制台便于开发。
