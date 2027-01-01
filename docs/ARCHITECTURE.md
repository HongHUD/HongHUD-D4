# HongHUD-D4 工程地图

先读[仓库约定](../AGENTS.md)，新环境按[第一次开发](development.md#第一次开发)准备。从下表选一项，按函数名找调用方和测试。例如排查双戒指比较，在根目录运行 `git grep -n select_live_slot -- src/overlay/src`。新增未跟踪的文件另看 `git status --short`。

## 两个进程如何协作

[桌面端](../src/desktop/src/main.rs)内嵌 WebView2 面板，负责导入、保存攻略和管理悬浮层。桌面端将手选攻略和方案写入 `selection.json`。[悬浮层](../src/overlay/src/main.rs)读取选择，识别游戏界面并绘制指引，通过 `status.json` 回报状态。字段含义见[共享源码和会话协议](../src/shared/README.md)。

## 按任务定位

在根目录运行 `./scripts/dev/Test-HongHUD.ps1 -Scope Desktop`，把 `Desktop` 换成对应组名。多组分开跑。表中是起步检查，提交前按[回归测试入口](../test/README.md)补齐相关验证。

| 要改什么 | 从哪里读起 | 先跑哪组 |
| --- | --- | --- |
| 解析攻略、转换字段 | [链接解析](../src/desktop/src/platform.rs) → [来源适配器](../src/desktop/web/import/) → [导入](../src/desktop/web/read_build.js) | Node、Desktop，补[平台回放](import-platforms.md) |
| 攻略库、恢复、切方案 | [缓存](../src/desktop/src/build_cache.rs)、[收藏](../src/desktop/src/shelf.rs)、[选择](../src/desktop/src/panel_host/selection.rs) | Desktop，核对跨来源、大小写和缺少完整版本 |
| 面板、目标卡 | [组件](../src/desktop/web/panel/)、[目标卡](../src/desktop/web/target_card.js)、[命令分派](../src/desktop/src/panel_host.rs) | Panel、Node，做[网页预览](panel-preview.md) |
| 装备出处 | [生成器](../scripts/assets/build-equipment-sources.py)、[卡片目录](../src/desktop/web/panel/catalogs.js)、[文字回退](../src/shared/build_data/acquisition.rs) | [对照当季数据](game-data.md#获取途径)，再核对两种显示 |
| 会话、设置、本地日志 | [协议](../src/shared/session.rs)、[共享诊断](../src/shared/diagnostics/)、[桌面引擎](../src/desktop/src/engine.rs) | 共享改动省略 `-Scope` 跑完整入口 |
| 联网质量统计 | [本地计数](../src/overlay/src/quality.rs)、[开关](../src/desktop/src/diagnostics.rs)和[发送](../src/desktop/src/quality.rs)、[接收端](../src/telemetry/worker.mjs) | Node、Desktop、Overlay，按[统计说明](quality.md)核对开关、回退与[运营看板](../scripts/maintenance/operations/) |
| 捕获、页面和高亮开关 | [窗口](../src/overlay/src/runtime/live/surface.rs)、[采样计划](../src/overlay/src/capture/plan.rs)、[页面任务](../src/overlay/src/runtime/schedule.rs) | Overlay |
| 装备比较、词条高亮 | [当前比较槽位](scene-detection.md#当前比较槽位)、[选槽](../src/overlay/src/affix/slot_selection.rs)、[双槽图标](../src/overlay/src/affix/compare_icon.rs)、[词条](../src/overlay/src/affix/rows.rs) | Overlay，分别核对焦点和已装备物品 |
| 技能、巅峰、战争计划 | [技能](../src/overlay/src/skill_progress.rs)、[巅峰](../src/overlay/src/paragon/guide.rs)、[战争计划](../src/overlay/src/warplan.rs) | Overlay，检查切页后撤标 |
| 构建、更新、发布 | [工作区布局](../scripts/build/Get-SourceLayout.ps1)、[打包](../scripts/build/Build-HongHUD.ps1)、[发布流程](release-highlights.md) | Node，再核对实际包和[更新](server-updates.md) |
| 文档和导航 | [文档目录](README.md) | `node --test test/integration/project-boundaries.test.cjs`，核对相对路径、大小写和标题链接 |

## 悬浮层一轮做什么

[主循环](../src/overlay/src/runtime/live.rs)先处理[选择和开关](../src/overlay/src/runtime/live/controls.rs)。游戏在前台且实际客户区高度至少 1080 像素，才进入[采样](../src/overlay/src/runtime/live/sampling.rs)和[识别](../src/overlay/src/runtime/live/recognition.rs)。[组织绘制](../src/overlay/src/runtime/live/publication.rs)时排除过期结果，[提交](../src/overlay/src/runtime/live/presentation.rs)前再核对窗口。失焦、画面失效或低于下限时撤标，恢复后遵守用户的高亮开关。

涉及游戏画面先读[证据规范](scene-detection.md#游戏画面证据规范)和[识别与定位规范](scene-detection.md#游戏界面识别与定位规范)。只按任务加载[资源与测试输入](maintenance.md)，不要把生成目录、历史记录和本机缓存整批送入模型。
