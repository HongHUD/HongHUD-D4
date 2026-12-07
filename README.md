# HongHUD · 洪哥暗黑4助手

<img src="brand/honghud-preview.png" alt="HongHUD" width="300">

v0.0.2 Windows x64 验收版，供测试暗黑核公开配装导入，以及游戏内技能树、巅峰盘和装备词条高亮。

## 使用测试包

完整解压 ZIP，双击 `HongHUD-D4.exe`。输入配装编号（例如 `25BM`）或公开分享链接，导入后选择与角色对应的配装和变体。在线导入需要网络。上次导入的配装保存在当前 Windows 用户的 `%LOCALAPPDATA%\HongHUD-D4`。

将暗黑 IV 切到前台，打开背包或仓库并悬停装备。命中当前配装的词条默认以整行半透明青色长条高亮。开启游戏的装备对比可同时查看双卡。Alt 切换同部位目标，F8 展开对照，F9 切换标记。关闭桌面窗口会退出本次启动的悬浮层。测试前请先退出已运行的旧版悬浮层，避免重复标记。

切换到游戏内技能树可查看当前变体的目标技能，打开巅峰盘可查看已定位面板上的路线。如果助手提示等待确认职业，先返回角色画面或打开装备栏，再打开技能树或巅峰盘。

测试包附带 Rust 桌面程序、原生悬浮层、中文 OCR 模型和 ONNX Runtime，默认使用 Windows 系统自带的 WebView2 运行时。解压后请保留 `bin` 和 `data` 子目录（离线完整包还需保留 `WebView2` 子目录）。如系统未安装 WebView2，可安装微软官方 WebView2 Runtime 或使用 `-offline` 离线完整包。装备 OCR 在本机执行。

## 构建与复测

GitHub Release 提供未签名的 Windows ZIP 和 SHA-256 校验文件。需要商店签名版本时，可从 [Microsoft Store](https://apps.microsoft.com/detail/9NJB0SHCMS8P) 安装。

在 Windows x64 开发环境配置 Rust 工具链、对应链接器及 Windows 资源编译器（GNU 使用 windres，MSVC 使用 rc.exe）、PowerShell 7（或 Windows PowerShell 5.1）和 Microsoft VC 运行库后，从仓库根目录运行 `./scripts/Build-HongHUD.ps1`。脚本按 Cargo 锁文件构建程序，校验上游运行时归档，默认生成轻量包 `dist/HongHUD-D4-v0.0.2-test-windows-x64.zip`（使用系统 WebView2）和 SHA-256 文件；如需内嵌固定版本 WebView2，运行 `./scripts/Build-HongHUD.ps1 -Offline` 生成 `dist/HongHUD-D4-v0.0.2-test-windows-x64-offline.zip`（可通过 `-Version` 指定版本号）。

装备模型与字典来自 PaddlePaddle PP-OCRv6 tiny，许可证随模型提供。游戏界面图标和配装数据来自暗黑核公开资源。

## 协作与发布流程

1. **禁止直接向 `main` 推送日常改动**：所有功能开发、缺陷修复与文档更新均需从最新 `main` 切出独立分支（例如 `feat/...`、`fix/...`、`docs/...`）。
2. **通过 PR + Squash 合入主线**：推送分支后向 `main` 发起 Pull Request，确认构建与单元测试（`cargo test --manifest-path overlay_native/Cargo.toml`）通过后，统一使用 **Squash and merge** 合并到 `main`，保持主线提交历史清晰线性。
3. **CI 自动发布**：合并到 `main` 后，通过推送版本标签（例如 `git tag v0.0.2 && git push origin v0.0.2`）触发 GitHub Actions 自动编译打包并发布到 GitHub Releases。

## 工作原理与许可证

- **工作原理**：本工具仅通过 Windows 画面捕获识别界面，装备词条 OCR 在本机离线执行，仅在导入暗黑核公开配装时联网；不读取游戏内存，不注入游戏进程，不模拟键鼠操作。账号规则与判定权归游戏运营方所有。
- **源码许可**：本项目采用 **PolyForm Noncommercial License 1.0.0**（详见 [LICENSE](LICENSE)），允许个人免费使用、自编译、修改与免费分享，禁止未经书面授权的商业使用与收费倒卖。品牌标识及第三方组件声明见 [NOTICE.md](NOTICE.md)。
