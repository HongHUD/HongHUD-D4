# 双端共享源码

[桌面端](../desktop/src/main.rs)和[悬浮层](../overlay/src/main.rs)各自编译，共用以下模块。共享代码不引用任一端的私有实现。改动后在根目录运行 `./scripts/dev/Test-HongHUD.ps1`，验证双端锁定构建与测试。

| 要查什么 | 文件 |
| --- | --- |
| 游戏记录和图标 | [配装模型](build_data/)、[目录](catalog.json)、[资源索引](panel_assets.rs)。按[游戏定义](../../docs/game-data.md)建模，平台差异在导入端转换 |
| 桌面与悬浮层通信 | [选择和状态](session.rs)、[进程隔离](session_job.rs)、[目标卡通知](card_event.rs) |
| 状态和提醒 | [面板状态](overlay_states.rs)、[世界 Boss](boss_notice.rs) |
| 本地设置、日志和地图 | [诊断](diagnostics/)、[地图数据](hellwyrm_data.rs) |
| Windows 编译资源 | [双端构建脚本共用代码](../build-support/windows_brand.rs) |

## 核对会话

- [桌面引擎](../desktop/src/engine.rs)原子替换 `selection.json` 后才推进 `revision`。切攻略更新 `build_key`。`variant_revision` 记录显式选择攻略或方案的修订，避免偏好编辑覆盖较新的托盘选择。
- [悬浮层](../overlay/src/desktop_session.rs)从攻略读取职业。选角或断线清空命中，保留选择。省略 `visible` 时沿用最近的 F9 或托盘意愿。
- 桌面按实例、修订和区分大小写的攻略标识过滤 `status.json`。`visibility_requested` 是用户意愿，`visible` 是生效状态，实际提交看[绘制结果](../overlay/src/runtime/live/presentation.rs)。回放须用独立会话目录。
