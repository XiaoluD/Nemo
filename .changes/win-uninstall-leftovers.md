---
area: update
type: fix
since: v2.1.4
---
Windows 卸载（以及从「仅我使用」切换到「所有用户共用」）不再因旧版本留下的运行时 DLL 而残留单用户安装目录。

- 旧版安装包带过的 VC 运行时（如 `vccorlib140.dll`、`vcruntime140_threads.dll`）已不在当前安装清单里，卸载器只按清单逐个删文件，目录非空让最后的 `RMDir` 静默失败，整个 `%LOCALAPPDATA%\小丑鱼` 留在磁盘上。
- 现在卸载时对两个专用默认目录（`%LOCALAPPDATA%\小丑鱼`、`C:\Program Files\NemoTV`）整目录递归删除；用户自选的其它目录仍只删清单内的程序文件，不动旁边的个人文件。
- 切换安装范围时，旧卸载器跑完若仍留目录，安装器再兜底清一次。
