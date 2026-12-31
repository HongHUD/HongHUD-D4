# 正式工具面板的网页预览

在仓库根目录用 Node.js 运行 `node scripts/dev/preview-panel.mjs --sample`，打开[本机面板](http://127.0.0.1:4180/)。无需安装 npm 依赖。按 Ctrl+C 停止。端口占用时先在 PowerShell 设置 `$env:PANEL_PORT = '4181'`，浏览器改用同一端口。

## 选择预览内容

- 初次预览使用 `--sample`。示例主要包含技能树，其他页签可能为空。先确认没有设置优先级更高的 `PANEL_LIBRARY`。
- 省略 `--sample` 会尝试读取当前用户的 `%LOCALAPPDATA%\HongHUD-D4\last.json`，缺少可用缓存时回到示例。批量预览用 `PANEL_LIBRARY` 指定逗号分隔的攻略标识，`D4_PREVIEW_EXPORT` 指向含快照和对应面板数据的目录。
- 比较版本时把 `PANEL_PREVIOUS` 设为同来源、同标识的旧快照文件，打开 [/?compare](http://127.0.0.1:4180/?compare)。只使用已核对的导出。

[预览服务](../scripts/dev/preview-panel.mjs)只监听本机。[预览脚本](../scripts/dev/panel-preview-host.js)在浏览器中模拟桌面消息，收藏、设置和切换不写回玩家数据。联网导入、持久化、系统热键、游戏高亮和更新要在桌面端验证。

## 修改面板

[页面](../src/desktop/web/panel.html)、[样式](../src/desktop/web/panel.css)和[组件](../src/desktop/web/panel/)由桌面程序内嵌。新增脚本按依赖顺序登记到[脚本清单](../src/desktop/panel-scripts.txt)，同步[类型声明](../scripts/dev/panel-types/panel.d.ts)。[面板入口](../src/desktop/web/panel.js)最后注册回调。预览中 CSS 原地更新，页面和脚本改动自动刷新。修改服务端需重启预览，正式程序要重新编译。

## 离线资源

[资源清单](../data/panel-assets.json)记录版本、数量、大小和摘要。`panel.pack` 存图片和字体，`panel-index.json` 按键记录位置和来源，`panel-meta.json` 存目录与文案。运行 `node scripts/assets/panel-assets.mjs --check` 只读校验。更新成品时按[面板资源生成步骤](../scripts/assets/panel/README.md)处理同一客户端版本。

## 正式面板验收

1. 依次执行 `./scripts/dev/Test-HongHUD.ps1 -Scope Panel` 和 `./scripts/dev/Test-HongHUD.ps1 -Scope Node`。额外浏览器检查需要本机 Playwright Core、Chromium 和对应导出，见[测试入口](../test/README.md)。
2. 验证 WebView2 内嵌资源时，把 `D4_PANEL_SESSION` 指向含 `build` 与 `variant` 的导出，再运行 `cargo test --locked --manifest-path src/desktop/Cargo.toml panel_art::embedded_panel_smoke -- --ignored --exact`。确认该用例确实执行。它使用独立目录和隐藏窗口，不启动游戏悬浮层。
