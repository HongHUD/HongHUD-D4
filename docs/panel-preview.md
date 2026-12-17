# 正式工具面板的网页预览

在仓库根目录使用 Node.js 运行 `node scripts/preview-panel.mjs`，打开 [本机面板](http://127.0.0.1:4180/)。无需安装 npm 依赖。按 Ctrl+C 停止。端口占用时可先在 PowerShell 设置 `$env:PANEL_PORT = '4181'`。

直接编辑 `desktop_native/src/panel.html`、`panel.css` 和 `panel.js`。CSS 保存后原地更新，HTML 和 JS 保存后自动刷新，并尝试恢复同一攻略的方案和页签。桌面端仍按原流程重新编译。修改服务端脚本后需重启预览服务。

服务只监听本机回环地址。浏览器通过本机 HTTP 读取正式图标包、技能目录和最近一次缓存的攻略。刷新页面会重新读取 `%LOCALAPPDATA%\HongHUD-D4\last.json`。缺少缓存时或启动时附加 `--sample` 会使用仓库中的旧示例，主要展示技能树，其他页签可能为空。

`scripts/panel-preview-host.js` 仅在网页预览中模拟桌面消息。收藏、设置、词条标记等操作不会写回，刷新后可能重置。导入和刷新仅演示当前攻略，Boss 时间为示例。游戏识别、实际悬浮层、系统热键、更新和联网导入仍需在桌面端验证。

## 离线资源

桌面端与网页预览共用 `data/` 下的成品资源。正常编译和运行无需客户端安装目录、提取脚本或原始图集。在已配置 Windows Rust 工具链和资源编译器的环境中运行 `cargo build --locked --manifest-path desktop_native/Cargo.toml`。

- `panel.pack` 保存 WebP 图片与 WOFF2 中文字体子集。相同字节只保存一次，读取时按偏移直接取用。
- `panel-index.json` 按资源键排序，每项依次记录字节偏移、长度与客户端来源。多个键可共享完整区段，保留各自的来源。
- `panel-meta.json` 保存攻略目录、词缀基础范围和客户端文案。攻略未指定具体外观时，通用部位图仅表示部位。
- `panel-assets.json` 记录客户端版本、条目数、独立资源数、包大小和三个文件的 SHA-256。

提交前运行 `node scripts/panel-assets.mjs --check` 校验版本、区段、格式和摘要。更新资源时先备份成品，将同一客户端版本的资源包、索引和对应元数据放入上述路径，再执行 `node scripts/panel-assets.mjs --write` 重新排序、去重并生成清单。该命令只整理现有成品，不负责从客户端提取或确认图标语义。复查清单和索引差异后再运行校验与面板测试。

## 正式面板验收

- 运行 `node scripts/check-panel-guides.cjs <暗黑核原始快照目录> <D4_IMPORT_EXPORT目录>`，逐方案核对原始字段、技能等级、有效巅峰盘坐标与旋转。旧版 gearAffixes 只保存有目标词缀的物品和武器，装备页还会从 source.gear 补回其余已命名装备。
- 配置 D4_IMPORT_EXPORT 并安装 Playwright 后运行 `node --test desktop_native/tests/*.test.cjs`，在 Chromium 检查各方案的装备槽、技能、巅峰盘、佣兵和战争计划。
- 在有 WebView2 的 Windows 开发机上，把 D4_PANEL_SESSION 指向一个包含 build 和 variant 的本地导出文件，运行 `cargo test --offline --manifest-path desktop_native/Cargo.toml embedded_panel_smoke -- --ignored`。测试用独立临时目录和隐藏窗口逐页解码内嵌图片，不启动游戏悬浮层。

### 物品悬浮卡

旧版攻略词缀基础范围来自暗黑核 74415 目录，物品背景故事来自 74542 客户端。新导入会直接保留攻略目录内的范围。升级客户端或攻略目录后需重新核对资源映射。

悬停显示物品，点击固定后可滚动、勾选核心词缀，按 Esc 或点击卡片外部关闭。双手武器等部位的方案值可能超出未缩放的基础范围，卡片保留原值并标明基础范围。物品强度、品质和词缀点数均取自方案。不会将角色绑定、售价等个人信息填入方案。
