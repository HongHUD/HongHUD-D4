# HongHUD · 洪哥暗黑4助手

<img src="brand/honghud-preview.png" alt="HongHUD" width="260">

在《暗黑破坏神 IV》里对照你选的攻略。打开背包看目标装备和词条，打开技能树或巅峰盘看加点路线。

[下载 Windows x64 便携版](https://github.com/HongHUD/HongHUD-D4/releases/latest) · [Microsoft Store](https://apps.microsoft.com/detail/9NJB0SHCMS8P) · [玩家说明](docs/player-guide.md)

## 第一次用

1. 退出旧版，完整解压 ZIP，双击 `Start-HongHUD.bat`。商店版直接打开应用。
2. 粘贴暗黑核、Maxroll、D4Builds、Mobalytics 或 InfinityBuilds 的公开配装链接，选择对应方案。换角色后手动切换攻略。
3. 回到游戏，悬停背包装备。青色是命中词条，金色是你勾选的核心词条。开启游戏对比后，按住 Alt 或手柄 Y 比较另一槽。

**游戏画面高度至少 1080 像素**，标题栏和边框不计。低于下限时，放大游戏窗口或切换窗口全屏即可自动恢复。F9 控制标记开关，F7 保存一次本地误检诊断。

画面识别在本机完成。助手不读取游戏内存、不注入进程、不代替玩家操作。导入攻略和检查更新需要联网。已接入服务的正式版默认开启[联网质量统计](docs/player-guide.md#联网质量统计)，可在设置中关闭。游戏规则由运营方决定。

## 构建与复测

源码目录中的同名启动脚本会编译开发版。先看[环境准备](docs/development.md#第一次开发)，再按[工程地图](docs/ARCHITECTURE.md)找到对应模块。在根目录运行 `./scripts/dev/Test-HongHUD.ps1`。

[文档导航](docs/README.md) · [测试入口](test/README.md) · [发布流程](docs/release-highlights.md) · [贡献指南](CONTRIBUTING.md)

## 许可与贡献

源码按 [PolyForm Noncommercial 1.0.0](LICENSE) 许可，品牌与第三方材料见 [NOTICE](NOTICE.md)。**提交 PR 即表示同意[《贡献权利转让协议》v1.1](CONTRIBUTION-AGREEMENT.md)**，将原创贡献中可转让的著作财产权无偿转让给项目原作者，保留署名权。项目未来可能提供收费或闭源版本。
