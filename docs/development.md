# 本地开发与启动

## 第一次开发

在 Windows x64 上用 PowerShell 7 打开仓库根目录。只调网页可先用 Node.js 22 以上版本做[面板预览](panel-preview.md)，无需游戏或 Rust。

完整开发环境需要 Git、Node.js 22 以上版本及 npm、Windows PowerShell 5.1、稳定版 Rust、VC 运行库和 WebView2。按 Rust 工具链准备链接器和资源编译器。MSVC 使用装有 Windows SDK 的开发者终端，GNU 需要 `windres` 及配套工具。[工具路径脚本](../scripts/dev/Set-DevToolPath.ps1)会把已有的 `%LOCALAPPDATA%\HongHUD-Dev\tools` 加到当前进程的 PATH。

1. 用 `git status --short --branch` 确认工作区，再按[工程地图](ARCHITECTURE.md#按任务定位)选源码和测试组。
2. 运行 `./scripts/dev/Test-HongHUD.ps1` 检查默认构建与测试。首次下载依赖需要联网，无需启动游戏。可选 OCR 检查见[测试入口](../test/README.md)。
3. 只构建当前工作区时运行 `./scripts/dev/Start-HongHUD.ps1 -Source $PWD.Path -BuildOnly`。要启动则去掉 `-BuildOnly`，或按下节选择源码后双击 `Start-HongHUD.bat`。

**开发版和发布版共用当前 Windows 用户的攻略、收藏和设置。** 切换前先退出助手。需要隔离数据时，优先用测试导出和预览。不要手动混用两个版本的可执行文件和资源。

## 哪份代码会运行

[启动脚本](../scripts/dev/Start-HongHUD.ps1)依次取一次性 `-Source`、入口仓库的 `.local/dev-source.txt`、入口仓库自身。指定目录无效会报错。启动窗口显示入口、源码和分支。构建包括该工作区已保存的未提交改动，版本尾部的 `.dirty` 表示 Git 检测到改动。

固定双击使用的工作区时，在入口仓库的 `.local/dev-source.txt` 写一行目标工作区绝对路径。要恢复默认就改回入口仓库路径。入口和构建脚本来自入口仓库，[布局检测](../scripts/build/Get-SourceLayout.ps1)在所选目录查找双端工程，兼容旧目录。

开发程序在所选工作区 `dist/dev/run/`，增量缓存位于 `dist/dev-target/`。失败先看启动窗口和 `dist/dev/` 下的 `desktop.log`、`overlay.log`。开发构建不生成 ZIP，不配置在线更新密钥。发布和性能验收用[正式构建](release-highlights.md)。

## 构建目录的保留和归档

已有正式构建及 `dist/last-build.txt` 时，先结束构建和打包任务，再运行 `./scripts/maintenance/Move-BuildStages.ps1` 预览。加 `-Apply` 才会把闲置超过一天且符合命名规则的旧暂存目录移到 `.local/build-stages/`。保留最近构建和正在运行的目录。归档不释放磁盘空间，恢复时按原名移回 `dist/`，不要覆盖同名目录。另见[本机编译缓存](maintenance.md#本机编译缓存)。
