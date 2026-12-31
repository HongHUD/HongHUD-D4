# HongHUD-D4 工程地图

第一次接手先读[仓库约定](../AGENTS.md)，再从下面的任务表找代码。准备环境看[本地开发](development.md#第一次开发)。从根目录运行 `./scripts/dev/Test-HongHUD.ps1`，对照[测试入口](../test/README.md#先跑哪一组)区分逻辑检查、原图、实机和发布验证。

## 两个进程如何协作

```text
桌面 WebView2（页面与交互）
   ↓ PanelCommand                       ↑ 面板回调
桌面 Rust（导入、攻略库、用户选择、进程管理）
   ↓ selection.json / boss.json / stop  ↑ status.json
悬浮层 Rust（前台窗口、客户区捕获、任务、绘制）
   ↓ 有效窗口和页面上才允许显示指引
Direct2D / DirectComposition
```

两个 Cargo 工程各自保留锁文件、构建脚本与二进制入口。共享的数据模型和文件协议放在 [src/shared](../src/shared/README.md)。两个程序都只依赖共享源码和自己的私有模块。共享代码不引用任一端的窗口、绘制或桌面控件。前端嵌入桌面程序，安装包里无需 Node 或 TypeScript。

## 按任务定位

| 任务 | 从这里开始 | 改完先验证 |
| --- | --- | --- |
| 导入新攻略来源 | [来源和链接](../src/desktop/src/platform.rs) → [导入适配器](../src/desktop/web/import/) → [导入投影](../src/desktop/web/read_build.js) | `-Scope Node`，再做[五平台回放](import-platforms.md) |
| 修改攻略库、版本恢复或手动切换 | [本地版本和完整性](../src/desktop/src/build_cache.rs)、[攻略库](../src/desktop/src/shelf.rs)、[攻略与方案选择](../src/desktop/src/panel_host/selection.rs) | `-Scope Desktop`，核对同名、标识大小写、切来源、无完整版本和重启 |
| 面板交互、组件或目标卡 | [面板模块](../src/desktop/web/panel/)、[宿主回调](../src/desktop/web/panel.js)、[命令分派](../src/desktop/src/panel_host.rs)、[目标卡](../src/desktop/web/target_card.js) | `-Scope Panel`、`-Scope Node` 和[浏览器预览](panel-preview.md) |
| 改变两端传递的状态 | [文件协议](../src/shared/session.rs)、[桌面引擎](../src/desktop/src/engine.rs)、[悬浮层会话](../src/overlay/src/desktop_session.rs) | 双端构建和统一检查，隔离启动后核对回报修订 |
| 修改高亮开关或页面任务 | [用户意愿](../src/overlay/src/runtime.rs)、[页面授权](../src/overlay/src/runtime/schedule.rs)、[失效](../src/overlay/src/runtime/page.rs) | `-Scope Overlay`，再做[页面与时序核对](scene-page-review.md) |
| 改变 GPU 任务或回读范围 | [采样计划](../src/overlay/src/capture/plan.rs)、[检测器](../src/overlay/src/capture/vision.rs)、[着色器清单](../src/overlay/shaders.rs) | [按需回读](../test/performance/frame-demand.md)、[三类面板](../test/performance/panel-probes.md)、[OCR](../test/performance/ocr/README.md) |
| 修改绘制或提交 | [场景](../src/overlay/src/overlay/guidance.rs)、[技能](../src/overlay/src/overlay/skill_tree.rs)、[状态](../src/overlay/src/overlay/hud.rs)、[呈现](../src/overlay/src/overlay/submission.rs) | 核对同一原帧的离屏结果、窗口撤销、设备异常和重试路径 |
| 修复装备对照 | [扫描与缓存](../src/overlay/src/affix.rs)、[定位](../src/overlay/src/affix/locate.rs)、[识别队列](../src/overlay/src/affix/worker.rs)、[词条匹配](../src/overlay/src/affix/rows.rs) | [装备专项](scene-equipment-review.md#复跑方法)，双卡分别核对位置和内容 |
| 修复巅峰盘 | [测量与跟踪](../src/overlay/src/paragon/)、[攻略匹配](../src/overlay/src/paragon/guide.rs)、[读名](../src/overlay/src/paragon/guide/reader.rs) | [技能与巅峰专项](scene-skills-review.md#复跑方法)，核对切盘、遮挡、过期读数 |
| 修复战争计划 | [入口](../src/overlay/src/warplan.rs)、[页面和分支](../src/overlay/src/warplan/)、[展示](../src/overlay/src/warplan_display.rs) | [活动专项](scene-activities-review.md#复跑方法)，核对分支、手柄焦点和撤标 |
| 改变构建或发布 | [工作区布局](../scripts/build/Get-SourceLayout.ps1)、[打包](../scripts/build/Build-HongHUD.ps1)、[发布流程](release-highlights.md) | [检查双包](phase8-release.md)、[更新与回退](server-updates.md) |

## 从核心词条看状态归属

1. 面板[装备组件](../src/desktop/web/panel/equipment.js)通过[通信入口](../src/desktop/web/panel/bridge.js)发送 `core_affix`、`checked`、`bd` 和 `build_key`。命令类型在 [panel.d.ts](../scripts/dev/panel-types/panel.d.ts)。桌面端核对当前选择键和攻略标识，丢弃已过期的操作。
2. [Engine::publish](../src/desktop/src/engine.rs) 先写临时文件，再替换 `selection.json`。写成功才推进 `revision`。切换攻略时生成新 `build_key`，同攻略编辑保留键。面板消息用数字键，进程间的选择文件用字符串键。`variant_revision` 记录最后一次显式切攻略或切方案的修订，纯偏好编辑不能撤销更新的托盘选择。
3. 启动时发送 `visible: true`。后续省略 `visible` 代表保留玩家最新 F9 或托盘意愿。显式 `false` 仍有效。悬浮层自行核对修订、来源、攻略和变体。读文件失败时暂停旧选择，不能复用另一篇攻略。攻略来源和标识的转换留在导入边界，游戏定义遵循[数据建模](game-data.md)。
4. [选择与输入](../src/overlay/src/runtime/live/controls.rs) 区分换攻略、换方案和仅修改词条。修改核心词条会清掉双卡旧结果，必要时撤销工匠标色。样式变化保留读数。纯修订变动无需重启技能或巅峰任务。
5. 悬浮层通过 `status.json` 返回 `visibility_requested` 和 `visible`，分别表达用户意愿和可用开关。只有绘制成功才能说本轮已经提交。桌面按启动实例、修订和区分大小写的攻略标识过滤回包，再通知[状态组件](../src/desktop/web/panel/overlay_status.js)。目标卡和停止请求也必须属于当前启动实例。详见[会话与失败恢复](runtime-reliability.md)。

## 悬浮层一轮做什么

[run_overlay](../src/overlay/src/runtime/live.rs) 按顺序处理四类有不同寿命的状态。`Guide` 随会话和攻略变化，`Surface` 保存窗口及画面证据，`Work` 管理页面和异步任务，`Layer` 保存绘制和实际提交状态。各步骤只能借用本轮画面。具体边界见[运行架构](overlay-runtime.md#当前接入方式)。

| 步骤 | 主要责任 |
| --- | --- |
| [窗口检查](../src/overlay/src/runtime/live/surface.rs) | 前台且游戏客户区实际高度 ≥ 1080 才能到采样步骤。失焦、窗口变化和选择失效时撤销对应输出。恢复识别时保留玩家意愿 |
| [采样](../src/overlay/src/runtime/live/sampling.rs) | 处理一次输入和捕获机会。有效静止缓存与捕获错误分开处理 |
| [识别](../src/overlay/src/runtime/live/recognition.rs) | 对照新帧、输入模式和页面证据决定允许的任务。职业来自当前攻略，切换攻略后撤销上次的指引 |
| [组织绘制](../src/overlay/src/runtime/live/publication.rs) | 将本轮允许的结果组合成可绘制内容。旧页面或旧选择的任务不能重新发布 |
| [提交与等待](../src/overlay/src/runtime/live/presentation.rs) | 提交前再查前台窗口。窗口变化取消本轮，绘制失败隐藏旧标记并退避。重试复用同一份内容 |

## 增加新功能时

- 面板新增组件先在 [panel-scripts.txt](../src/desktop/panel-scripts.txt) 登记，保持依赖先于使用者，回调和 `ready` 最后注册。[依赖检查](../scripts/dev/panel-types/dependencies.cjs)要求静态引用只指向先加载的脚本，跨组件回调由入口装配。导入适配器仅在独立导入页加载。浏览器预览宿主只用于本地调试。
- 悬浮层新增页面时同看判页、授权、撤销、展示和回报。增加单测后核对完整名称和输入来源，维护[分类清单](../test/overlay/release-cases.json)。缺少原图或操作记录的部分单独记录待验。
- 历史实验和正式模块的界限、基线与缓存的维护方式见[测试资产与缓存](maintenance.md)。不用逐篇阅读验收历史。
