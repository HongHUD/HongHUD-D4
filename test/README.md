# 回归测试入口

从仓库根目录运行。desktop 和 overlay 分别验证桌面与悬浮层，integration 验证跨端导入与工作区选择，performance 保存性能回放，Rust 模块单测跟随源码。普通贡献检查不依赖游戏客户端。

## 先跑哪一组

在 Windows x64 PowerShell 7 中运行 `./scripts/dev/Test-HongHUD.ps1` 执行贡献 CI 的默认产品检查。另运行 `./scripts/dev/Test-HongHUD.ps1 -Scope OcrCompute` 和 `./scripts/dev/Test-HongHUD.ps1 -Scope OcrDirectML` 覆盖可选构建。环境准备见[本地开发](../docs/development.md#第一次开发)。没有自备外部资料时保留跳过和忽略计数。自动发现的 Node 测试会显式跳过模拟悬停时序的历史用例，保留基于实际日志的检查。结果只证明相应用例的行为。

| 改动 | 在统一入口后追加的参数 | 实际执行 |
| --- | --- | --- |
| WebView 组件和面板资源 | `-Scope Panel` | 首次用 npm 安装锁定的编译器，检查全部面板脚本及严格子集、正式资源索引 |
| JS 行为、导入、更新、工程边界 | `-Scope Node` | 从 `test/` 递归发现 `*.test.cjs`。可另配 `D4_PANEL_CHROMIUM` 指向与本地 playwright-core 匹配的 Chromium 可执行文件 |
| 桌面、缓存及协议 | `-Scope Desktop` | 锁定桌面工程的构建和默认 Rust 测试 |
| 捕获、识别、调度和绘制 | `-Scope Overlay` | 采集补丁适用性、锁定程序与测试目标的编译、逐项审核的逻辑与原图用例 |
| 可选装备 OCR | `-Scope OcrCompute`、`-Scope OcrDirectML` 分开运行 | 分别锁定编译 API 31 和 API 24 的程序与测试目标，按完整名称检查恢复逻辑和适用的工作区约束。无需 GPU 或模型运行库，硬件检查见[复核方法](../docs/runtime-reliability.md) |

Rust 组可加 `-Release`。共享模块改动跑完整入口，覆盖两个程序的锁定构建、测试和发布清单反例检查。需要核对包内 OCR 时见[悬浮层发布检查](#悬浮层发布检查)。

## 场景与回放

游戏画面实验与回放先按[游戏画面证据规范](../docs/scene-detection.md#游戏画面证据规范)逐项核实来源。只选真实游戏截图或客户反馈图，缺少对应画面就记录待补。历史夹具、基线和测试脚本可能含改图、合成或模拟输入，不得直接整批用于画面验证。常规代码测试结果与实图验收分开报告。正式支持范围从游戏客户区高度 1080 像素起。低于此高度只检查暂停和恢复规则，不使用缩放画面验证。运行悬浮层测试前核对每个用例，不按模块批跑含改图的历史测试。

界面检测方案按[游戏界面识别与定位规范](../docs/scene-detection.md#游戏界面识别与定位规范)在获准的管线上对照。正式分支用[同一套产品入口逐帧回放](../docs/scene-detection.md#真实原图逐帧回放)，清单、原图、诊断、攻略和输出保存在本机，均不加入构建资源。两组使用相同原图，允许缩放模板。分别报告识别与误检、定位与绘制误差、GPU 耗时。缺少原图标注或实测计时时注明缺项。

| 范围 | 入口与输入 |
| --- | --- |
| 手动选择攻略 | 使用真实攻略与变体核对[手动选择攻略](../docs/scene-detection.md#手动选择攻略)。启动时可直接从技能页、职业机制页或巅峰盘定位，返回选角、断线和换角色不得更改选择。按 [Phase 8](../docs/phase8-replay.md) 对比历史记录，核对旧身份字段已从输出移除。 |
| Phase 8 整体验收与维护 | [非实机结果和复跑步骤](../docs/phase8-validation.md)覆盖[真实记录比对](../docs/phase8-replay.md#复跑入口)、[客户端与攻略修订](../docs/phase8-season.md#复跑)、[双包及更新](../docs/phase8-release.md#复跑)、双端隔离启动和无游戏待机。与正常助手、游戏和重启测试分开运行。 |
| 巅峰盘盘名和朝向 | 在[真实原图逐帧回放](../docs/scene-detection.md#真实原图逐帧回放)的巅峰盘条目中设置 `check_paragon` 为真，并将 `D4_REAL_PARAGON_GUIDE` 指向本机经核对的同职业攻略选择文件。可选 `D4_REAL_PARAGON_INK` 指向已有的空输出目录，保存离屏绘制层。直接使用攻略职业，不提供指针或操作。逐图核对盘名、方向、换盘提示、节点坐标和提示卡避让。手柄选盘会等待同一原帧的关口解算和标题 OCR。可用 `expect_paragon_controls` 断言应高亮的控件数量，0 表示不应高亮。有高亮时回放会核对金色描边并输出 `controls` 坐标。切换攻略复跑时使用新的结果路径，不能把重复回放计为新增原图。 |
| 04 单帧回放 | [real_frames::replay](../docs/scene-detection.md#真实原图逐帧回放) 逐张检查实测客户区、页面和局部输入证据。[slot_probe::compare](../docs/scene-input-review.md#复跑按需路径) 设置同修订 `D4_SLOT_GUIDE` 和 `D4_SLOT_PAINT=1` 可验证单帧读卡和离屏绘制。人工断言用 `expected`、`expect_panel` 和 `expect_icon`，过渡帧单列。带攻略时可另填 `expect_affixes`，依次列出焦点卡和已装备对比卡。每项为 [目标索引, 命中属性行数]，索引从 0 开始，无攻略视图填 `null`。均为显式运行的忽略测试 |
| 04 原始顺序 | 在同轮 WGC 片段上用 `D4_REAL_SEQUENCE` 对照原始元数据与 `step`。对携带事件的连续采集先校验清单，再按[连续回放](../docs/scene-input-review.md#连续记录与提交时刻)运行 `slot_probe::demand`。`D4_SLOT_RESTART` 仅填写已确认断档后的首帧文件名，多个用逗号分隔 |
| 08 页面与任务 | [判页与任务授权](../docs/scene-page-review.md)的纯逻辑测试见 `runtime::scenarios::`、`runtime::schedule::`、`runtime::display::`。独立原图可核对 `global_candidate`，原始连续片段的 `step` 可核对 `show`、`card_policy` 与 `can_craft`。仅有部分原帧且完整原清单仍在时，用 [check.cjs --segments 和 D4_SLOT_SEGMENTS](../docs/scene-live-capture.md#仅回放已核实的留存片段) 分段运行，不能把分段结果当成整轮通过 |
| 游戏客户区连续采集 | [准备隔离副本与校验原帧](../docs/scene-live-capture.md)。`test/overlay/live-capture/Prepare-LiveCapture.ps1` 只构建测试副本，`check.cjs` 离线校验指定轮次。均不随常规测试启动游戏采集 |
| Phase 4 背包与装备 | [专项复跑](../docs/scene-equipment-review.md#复跑方法)和[当前比较槽位](../docs/scene-equipment-review.md#当前比较槽位)用 `check-inventory.cjs`、`check-slots.cjs` 和 `check-affixes.cjs` 校验原图与攻略摘要、单帧结果和离屏绘制。连续回放另用 `live-capture/check.cjs --replay` 核对新帧与轮询。原图、事件和选择文件只保存在本机。 |
| GPU 按需计算 | [装备与回读](performance/frame-demand.md)、[技能树、巅峰盘和战争计划](performance/panel-probes.md)、[装备 OCR 与显存](performance/ocr/compute.md)、[DirectML 对照](performance/ocr/README.md)。原件、选择、性能日志和试验 DLL 均留在本机。各项计时分别运行。 |
| Phase 5 性能 | 按[性能复跑方法](../docs/scene-performance-review.md#复跑方法)核对同帧复制、后台共享、栏位定位与 OCR 的实际工作量。`D4_REAL_WORKERS=1` 在已标注 `check_tree` 的原图上追加技能树后台核对。定向运行已审核原图及忽略测试，保留同版波动和缺失证据。 |
| Phase 6 护身符盘、技能与巅峰盘 | 见[专项复跑](../docs/scene-skills-review.md#复跑方法)。`check-phase6-panels.cjs` 核对七槽和绿勾、手柄焦点、侧栏及完整或部分遮挡的底栏。`check-skill-badges.cjs` 的 `--phase6` 与 `--phase6-second` 分别检查主回放和另一份攻略下的投入。`check-paragon-diff.cjs --phase6` 限历史四对结果，保留 77 处状态变化。`--current` 传四组选择文件、主线及当前输出，独立检查[局部盘面](../docs/scene-skills-review.md#局部巅峰盘独立核对)。不指定模式时严格比较成对绘制结果。 |
| Phase 7 专属与常驻功能 | [准备与复跑](../docs/scene-activities-review.md#复跑方法)分别使用 `check-activities.cjs`、`check-class-options.cjs`、`check-crafting.cjs` 和 `check-maps.cjs`。先核原始文件和客户区，再用锁定构建的 `real_frames::replay`。顺序回放需同轮元数据，F7 诊断输出仅作原帧和标注一致性检查。 |
| 02 捕获中断 | 先执行 `git apply --check test/overlay/live-capture/hooks.patch`，再对照[只记录捕获事件](../docs/scene-live-capture.md#只记录捕获事件)。经同意取得的事件轮用 `node test/overlay/live-capture/check.cjs --capture $run` 检查，不能混用原图分段记录。 |
| 03 技能徽章 | [标注](baselines/phase3-skill-badges.json)的每个技能 ID 对应显示值和是否蓝字。按摘要和客户区匹配原图，按原轮次分别绑定对应的真实攻略选择，启动带 `check_tree` 的[产品回放](../docs/scene-detection.md#真实原图逐帧回放)。用 `node test/overlay/check-skill-badges.cjs $historyManifest $historyResults $liveManifest $liveResults` 复核两组清单和输出。错误读数或已确认项退化报错，[仍未知项](../docs/scene-capture-review.md#缩放与徽章)单列，不能充当正确读数。 |
| 攻略库拖拽 | 本机可用 playwright-core 和 Chromium 时，设置 `$env:D4_SHELF_DRAG='1'` 并执行 `node --test test/desktop/shelf_drag.test.cjs`。桌面端 Rust 单测另用独立进程验证重启后的顺序和收藏状态。 |
| 自动化 | 下方 Node 和 Rust 命令。贡献 CI 校验资源、桌面端和经核对的悬浮层用例。发布时另用打包的 DLL 执行单帧 OCR，见[悬浮层发布检查](#悬浮层发布检查) |
| 固定样例 | fixtures/ 保存识别截图与结构化输入。双端 Rust 单元测试也会编译引用这里的文件 |
| 历史基线 | baselines/ 保存标注、轨迹与指标。08、09、11 等沿用历史任务或采样批次编号，不能作为当前游戏版本使用。用文件名在 docs 和 test 内检索采样条件 |
| 离线回放 | node test/overlay/check-equipment-baseline.cjs、node test/overlay/check-warplan.cjs。独立 check 脚本的可选参数见相应文件头，部分需要外部记录 |
| 实机与外部输入 | 先按 docs/highlight-* 中对应场景准备采样、游戏数据或导入快照，再单独指定测试名及 --ignored。避免对全部忽略项批量执行 |

```powershell
./scripts/dev/Test-HongHUD.ps1
```

## 悬浮层发布检查

从仓库根目录运行 `./test/overlay/Test-ReleaseChecks.ps1 -Contribution`。已有本次发行的轻量包暂存目录时，用 `-Stage $stage` 代替 `-Contribution`，同时比对打包的 OCR 字典、模型并加载包内 DLL。[发布流程](../.github/workflows/release.yml)在上传前执行这一步。

[用例清单](overlay/release-cases.json)覆盖编译出的所有默认测试，每个完整名称只能出现一次。新增、删除、重命名或调整忽略状态时检查用例和它调用的辅助函数，更新清单。修改现有用例的输入来源或回放方式时也须重新核对分类。未分类或重复会使检查失败。

- `logic` 检查状态机、数据、资源和绘制等代码行为，不用于统计真实画面的效果。
- `originals` 使用[原图清单](overlay/release-originals.json)中的既有截图。编号对应原始批次的本机核对记录，客户区尺寸来自记录。战争计划图与来源 #258 的完整 RGB 像素逐点相同，来源 PNG 另有全不透明的 Alpha 通道。其余文件与来源的 SHA-256 一致。版本、窗口模式、DPI 和缩放未由清单核实，不作推断。
- 发布时额外运行 `equipment_replay::both_25cq_screens_highlight_matching_affixes`。每张原图独立读一次，不补鼠标位置，不把同一静帧重复当成新帧。多项断言使用同一张原图只计一个来源。
- 历史输入按主要问题单列。`constructed` 含合成或模拟的画面和控件，`edited` 含缩放、拼接、覆盖或改色，`unverified` 缺少可核实的完整原图或采集信息，`mixed` 含低于支持范围的输入或不同来源混用。原用例保留，不运行也不计通过。补齐证据后按[画面规范](../docs/scene-detection.md#游戏画面证据规范)复核，不能仅凭结果调整分类。

[主线试构建记录](https://github.com/HongHUD/HongHUD-D4/actions/runs/52090966477)中的 11 项失败已[按输入来源复核](../docs/phase8-validation.md#历史用例)，均待合规原件。历史缺口与当次实际执行结果分开报告，不能将排除计为修复。

更新基线时保留旧批次，关联可追溯的原始输入、人工标注和校验记录。记录已知的游戏构建号、客户区、采样步骤与误差。脱敏副本仅供说明，不作测试输入。不要用待测输出自动覆盖期望结果。
