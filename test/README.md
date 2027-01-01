# 怎样验证改动

## 先跑哪一组

在 [Windows x64 开发环境](../docs/development.md)用 PowerShell 7 从仓库根目录运行。改共享代码或准备提交时，执行与贡献 CI 相同的完整检查。

```powershell
./scripts/dev/Test-HongHUD.ps1
```

只查一个组件时，在命令后加下表参数。Rust 构建可另加 `-Release`。

| 改了什么 | 参数 | 检查内容 |
| --- | --- | --- |
| 桌面页面、资源 | `-Scope Panel` | 脚本类型、正式资源索引 |
| 导入、更新、工程布局 | `-Scope Node` | 从 `test/` 递归运行全部 `*.test.cjs`。移动文件前后核对清单 |
| 桌面程序 | `-Scope Desktop` | 锁定依赖构建和 Rust 测试 |
| 游戏内识别与绘制 | `-Scope Overlay` | 采集补丁、锁定构建和[已审核用例](#悬浮层发布检查) |
| 可选 OCR | 分别用 `-Scope OcrCompute`、`-Scope OcrDirectML` | 编译和恢复逻辑。[硬件预检](performance/ocr/gpu-build.md)另跑 |

完整检查另含发布包反例测试。可选构建和外部材料检查单独执行，分别报告通过、失败、跳过和未验项。

## 场景与回放

按[画面证据规范](../docs/scene-detection.md#游戏画面证据规范)核实来源、原件摘要及实际游戏客户区。只用高度至少 1080 像素的真实原图。低于下限仅查暂停、撤标和恢复事件。禁止改图、制造画面或补造时序。`fixtures/` 是测试输入，`baselines/` 是历史标注与对照数据。两者都要先审核，不能用程序输出覆盖人工预期。

| 需要核对 | 入口 |
| --- | --- |
| 攻略库拖拽 | 安装 playwright-core 和匹配的 Chromium 后，设置 `$env:D4_SHELF_DRAG='1'` 并运行 `node --test test/desktop/shelf_drag.test.cjs`。`D4_PANEL_CHROMIUM` 可指定浏览器路径 |
| 运营看板 | `node --test test/integration/operations.test.cjs` 验证 V2 接收与汇总。使用 Node 24，并安装与本地 Chromium 配套的 playwright-core，设置 `$env:D4_OPERATIONS_BROWSER='1'` 可额外检查离线导入、筛选、窄屏和 CSV。见[统计说明](../docs/quality.md#查看结果) |
| 导入和赛季差异 | [来源对应](../docs/import-platforms.md)及 [版本检查](integration/season-changes.test.cjs)。有原始目录或攻略导出时设置 `D4_SEASON_SNAPSHOTS` 或 `D4_SEASON_GUIDES`。`node test/integration/check-highlight-coverage.cjs` 仅离线核对[历史字段和证据引用](baselines/highlight-01-coverage.json)，不判断当前功能覆盖率 |
| 原图和连续记录 | [产品回放](../docs/scene-detection.md#真实原图逐帧回放)用 `real_frames::replay`。旧批次用 `node test/overlay/check-phase8-replay.cjs $manifest $sources $reference $results`，连续片段再传同轮元数据。原始顺序、采集间断和分段按[采集与校验](../docs/scene-live-capture.md)处理 |
| 双卡和切换 | 依照[当前比较槽位](../docs/scene-detection.md#当前比较槽位)，[单帧与连续测试](../src/overlay/src/capture/vision/tests/slot_probe.rs)分别用 `slot_probe::compare` 和 `slot_probe::demand`。焦点卡、已装备卡、攻略目标及撤标须逐一核对 |
| 技能、巅峰与常驻提示 | 用同版攻略和已标注原件，按需选[技能徽章](overlay/check-skill-badges.cjs)、[巅峰盘差异](overlay/check-paragon-diff.cjs)、[活动](overlay/check-activities.cjs)或[地图](overlay/check-maps.cjs) |
| 性能 | 分开测[装备预筛与回读](performance/frame-demand.md)、[面板定位](performance/panel-probes.md)、[文字识别](performance/ocr/README.md)。记录硬件、构建、输入及负载 |

在产品 GPU 管线上只运行指定的已审核用例，不批跑 `--ignored`。按[定位规范](../docs/scene-detection.md#游戏界面识别与定位规范)分别记录误检与漏检、边界误差和 GPU 耗时。淡入淡出只查撤标。缺连续操作、按键状态或实机显示记录时，双戒指、双持武器切换和实际上屏延迟仍待验证。遮挡下无法确认的徽章保留未知。

## 悬浮层发布检查

```powershell
./test/overlay/Test-ReleaseChecks.ps1 -Contribution
```

[用例清单](overlay/release-cases.json)按完整测试名覆盖全部默认用例。新增、改名、改忽略状态或改输入时，连同辅助函数一起审核。漏列或重复会使检查失败。

- `logic` 验证代码和资源。`originals` 按[原图登记](overlay/release-originals.json)核对来源、摘要和客户区。同图多次使用只计一个来源。
- `constructed`、`edited`、`unverified`、`mixed` 分别含构造、改图、来源不明或混合输入。这些用例不执行，不计通过，须补合规原件。

[发布流程](../docs/release-highlights.md)把 `-Contribution` 换成 `-Stage $stage`，其中 `$stage` 是本次轻量包暂存目录。核对 OCR 模型和字典，加载包内 DLL 跑单帧识别。另用[双包检查](integration/Test-Phase8Release.ps1)核对实际 ZIP、内嵌文件和校验值。原图、个人攻略、诊断和本地路径不得随包发布。
