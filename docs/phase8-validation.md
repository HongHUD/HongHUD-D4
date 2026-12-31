# Phase 8 · 整体验收与维护

2026-12-29，产品基线 `f08d72e`（#50）。Windows x64，Rust 1.99.0 GNU、Node.js 24.19.0、PowerShell 7.7。**本轮可复跑的非实机检查已通过，四组游戏内操作和正式发布仍待验证。** 未启动游戏，未向游戏发送输入，未改动产品代码、数据、默认配置和 [52 项审查进度](scene-review-roadmap.md#52-项审查总表)。

| 原计划 | 已验证 | 证据边界 |
| --- | --- | --- |
| 四组实机的回归准备 | [原图与原始序列](phase8-replay.md)核对 1,796 张原件、8 段 953 帧、70 项时序断言，并核对独立专项 | 领域、输入及操作按原记录认定。不能用静态图或程序提交时间代替实机和屏幕呈现 |
| 长时间运行 | [无游戏待机](#无游戏待机)连续一小时，两个实际解压包的桌面端与悬浮层均可正常启动和退出 | 未测战斗、长时间换页、游戏重启、满载与游戏帧率 |
| 赛季变化 | [三个客户端版本、两期导入目录和五组攻略修订](phase8-season.md)对照，六组索引共 30,762 项一致 | 另四个平台验证现有快照，未做跨季完整对照 |
| 发布验证 | [轻量与离线包](phase8-release.md)分别核对 53 和 311 个文件，检查 22 份内嵌输入。验证本地更新、断点续传、切换及失败回退 | 未用正式密钥签发，未对外发布，未测正式源跨版本更新和断网新机首次安装 |

## 自动化与跨端检查

| 检查 | 结果 | 说明 |
| --- | --- | --- |
| 构建 | 双端锁定 Release 构建、悬浮层测试目标检查通过 | 本地工具链为 Windows GNU。面板资源 1,944 项和隔离采集补丁适用性检查通过 |
| Node | 递归发现 31 个文件。完整输入 212 项通过，0 失败、0 跳过 | 离线轮 211 项通过，跳过 1 项。公开 D4Builds 首次直连超时，使用本机既有网络配置复跑通过，再跑完整套件通过 |
| 桌面端 | Debug 与 Release 各 70 项通过，默认各忽略 13 项 | 指定运行独立 WebView2 面板、离线面板及五平台面板检查，两种配置各 3 项通过 |
| 悬浮层 | Debug 与 Release 分别通过 314 项逻辑和资源、12 项原图、1 项包内 OCR | 六份登记原图可重复引用。另跑 4 项指定导出检查。历史输入和额外忽略用例均不并入上述通过数 |
| 真实攻略与导入 | 10 份公开攻略经本版导入器和桌面端重新导出 55 份选择，双端的效果、符文、插槽和战争计划检查通过 | 对重新导出的选择，桌面端 Release 4 项、悬浮层 Release 6 项。另用原有 55 份选择做离线 Chromium 渲染和拖拽检查 |
| 平台与版本 | 五个平台共 5 份快照、20 个变体完成桌面缓存及悬浮层解析。另对照第 16 赛季 25 份文章导出、89 个变体 | 五平台面板检查中有 19 个含技能点的变体。缺少等级、武器子类型或触发条件的配置仍保留未知，见[导入边界](import-platforms.md) |

上述统计有相同的用例和输入，按运行范围分别记录。真实导出只用于测试。没有用测试输入替换正式目录或产品资源。

### 修正的测试问题

- 扩展旧导入用例首次有两处技能栏修饰不一致。原始栏位的修饰数组为空，主技能与修饰节点均已投入，图标只匹配一项。按原目录核实后，[用例](../test/desktop/read_build.test.cjs)明确断言两处独立证据和对应名称，其余字段仍逐项比较，原始数据未改。该文件 40 项通过。
- [离线 WebView2 测试](../src/desktop/src/selection_tests.rs)曾把先到的目标卡消息误认为页面结果。改为只接收页面检查的专用回执，仍检查装备 12 件、词条 60 项、技能、盘面连接及战争计划，Debug 和 Release 复跑通过。
- [目录工具](../scripts/maintenance/compare-season.cjs)保留同键同 ID 的多行词缀。核对错误版本、漏行、错误组别、来源或标识大小写错配等反例。旧目录有两个失效的封印内部键，正式资源已使用新键。

## 历史用例

首次沿用原贡献和打包检查，原清单把 5 项巅峰盘推演、5 项首领时钟或布局检查放在逻辑组，曾随脚本运行。复核后从本次验收排除，未用于调参或推进画面审查。按 [Phase 7 分项口径](scene-activities-review.md#构建与分发检查)将 8 项构造布局或时序和 2 项混合尺寸用例从 [logic 组](../test/overlay/release-cases.json)移出。保留测试源码和历史记录。使用更新后的清单重跑两种构建，235 项待补输入不执行，其中构造 119、改图 65、未核实 40、混合 11。

[历史试构建](https://github.com/HongHUD/HongHUD-D4/actions/runs/52090966477)的 11 项失败已按原日志逐名核对，全部在上述排除范围内，未重跑。下表记录整个用例的输入问题，不能据此推断原失败原因，亦不能判定当前版本已修复。

| 分类 | 用例覆盖 | 仍需核对的玩家影响 |
| --- | --- | --- |
| 改图 8 项 | 选角后复核、碎片连线、永恒专精等级、佣兵缩放、术士技能栏、护身符长卡及锁位、战争计划滚动 | 使用对应真实操作和稳定原图确认换页后状态、等级、边界和撤标 |
| 来源未核实 2 项 | 碎片悬停和遮挡、戒指卡遮挡排序按钮 | 补原件和实际操作，核对误亮与误切页 |
| 混合输入 1 项 | 单双卡、手柄与菜单干扰 | 分别补支持范围内的可追溯正反例 |

## 无游戏待机

[待机脚本](../test/performance/Test-OverlayIdle.ps1)从已核对的轻量 ZIP 解压目录启动悬浮层，用[原始选择摘要](../test/baselines/phase4-slots.json)验证输入和 12 张目标卡的对应关系，单独创建会话和诊断目录。先短跑验证。一次长测刚开始时更新重启测试启动了同名临时桌面程序，进程保护中止该次运行。待临时程序退出后重新完整计时，未拼接中断片段。

| 指标 | 完整一轮的实测结果 |
| --- | --- |
| 运行与关闭 | 3,600.155 秒。写入停止文件后 65 毫秒退出，退出码 0 |
| 诊断 | 720 个统计窗口合计 3,599.501 秒，丢弃 0。等待与未发现游戏计数均为 59,512，无捕获、识别或绘制阶段 |
| 进程采样 | 706 次，约每 5 秒一次。两端采样之间 CPU 时间折合单个逻辑核心 0.3075% |
| 私有字节 | 首次 59,691,008，末次 59,543,552，采样峰值 59,711,488 |
| 工作集 | 首次 51,871,744，末次 46,911,488，采样峰值 52,633,600 字节 |
| 句柄及线程 | 句柄 378～388，线程 16～22。末次分别为 380、17 |

长测后复查各窗口时间衔接，最大偏差 16 毫秒，末次状态与输入的攻略标识、修订和方案一致。将会话身份和窗口衔接检查加入脚本后，另行短跑 20 秒通过。只报告当前进程的观测值。采样峰值不代表瞬时峰值，未测独立显存、游戏前台 CPU 和实际帧率。

## 复跑方法

测试目录和环境变量使用本机独立位置，不向仓库提交快照、日志和构建结果。缺少外部输入时，先按[通用测试入口](../test/README.md)运行基础组，扩展项保留未测状态。双端使用各自的 `Cargo.lock`。以下命令均在仓库根目录执行。

~~~powershell
$ErrorActionPreference = 'Stop'
foreach ($part in 'desktop','overlay') {
    cargo build --release --locked --manifest-path "src/$part/Cargo.toml"
    if ($LASTEXITCODE) { throw $part }
}
cargo check --locked --tests --manifest-path src/overlay/Cargo.toml
if ($LASTEXITCODE) { throw 'overlay check' }
node scripts/assets/panel-assets.mjs --check
if ($LASTEXITCODE) { throw 'panel' }
git apply --check test/overlay/live-capture/hooks.patch
if ($LASTEXITCODE) { throw 'capture hooks' }
$tests = Get-ChildItem test -File -Recurse -Filter '*.test.cjs'
if (!$tests) { throw 'No tests found' }
node --test $tests.FullName
if ($LASTEXITCODE) { throw 'node' }
~~~

- 扩展 Node 组需有本机 Chromium 与 `playwright-core`。将 `HONGHUD_PLANNER_FIXTURES`、`D4_IMPORT_REPLAY` 指向原始 01 批次并保留对应 `dirs.json`，将 `D4_IMPORT_EXPORT` 指向已有 55 份选择。两期 Maxroll 用 `HONGHUD_MAXROLL_REPLAY` 和 `HONGHUD_MAXROLL_DECEMBER_REPLAY`。按[五平台说明](import-platforms.md)准备 `D4_PLATFORM_CAPTURE`、`D4_PLATFORM_REPLAY`、`D4_CLIENT_74542`、`D4_S16_ARTICLE_REPLAY` 和 [74542 客户端目录](game-data.md) `D4_CLIENT_LIBRARY`。赛季回归材料见[复跑步骤](phase8-season.md#复跑)。`D4_SHELF_DRAG=1` 启用离线拖拽，`D4BUILDS_LIVE=1` 仅在允许读取公开站点时启用。
- 桌面端执行 `cargo test --locked --manifest-path src/desktop/Cargo.toml`，Release 另加 `--release`。要重新导出时，**先把 `D4_IMPORT_EXPORT` 改到新的空目录**，另加 `-- --ignored --exact selection_tests::public_plans_round_trip_through_desktop_selection`。再逐个指定 `selection_tests::offline_panel_webview`、`panel_art::embedded_panel_smoke` 和 `selection_tests::platform_panels_offline`。第二项使用 `D4_PANEL_SESSION` 指向对应完整导出，第三项用五平台快照。
- 悬浮层按[打包检查](../test/README.md#悬浮层发布检查)运行 Debug。Release 用 `cargo test --locked --release --manifest-path src/overlay/Cargo.toml --no-run` 列出测试程序，核对包内 OCR 模型、字典和两个运行库 DLL，将 DLL 放在该程序旁，执行 `node test/overlay/check-release.cjs $runner --packaged`。另按[产品 GPU 回放](phase8-replay.md#复跑入口)核对原件与连续组。
- 按[便携包复跑步骤](phase8-release.md#复跑)核验双包。分别解压至新的 `$light` 和 `$offline` 目录，`$selection` 指向原 Phase 4 留存的 `selection.json`，同一目录应有该选择的 `target-*.card`。只在游戏和助手均已关闭时串行运行，勿与更新重启检查并行。

~~~powershell
./test/integration/Test-PortableStartup.ps1 -Stage $light -Selection $selection
./test/integration/Test-PortableStartup.ps1 -Stage $offline -Selection $selection -Offline
./test/performance/Test-OverlayIdle.ps1 -Stage $light -Selection $selection -Seconds 3600
~~~

## 实机与外部待补项

- [赛季和永恒各配键鼠、Xbox 样式](highlight-input-realms.md)共四组，分别记录所选攻略和方案、客户区、操作和实际呈现。当前未新增游戏内验收。优先核对换角色后选择保持和手动切换攻略、设备异常、窗口移回、跨 1080 像素暂停与恢复及开关保留。低于下限只核事件，不采图。
- 装备快速切换仍有 24 个新帧和 3 次轮询的目标差异，缺 Alt 状态和详情开关，不能判定当时选槽。另验带旧卡换格、同格换物、重复悬停缓存、手柄连切、实际上屏和撤标时间。
- [技能、护身符和巅峰盘](scene-skills-review.md#缺项)仍缺完整贡献详情、中央封印、分配弹窗、手选兵器、雕文与附接。两张树边缘未锁定、两处遮挡徽章未知的记录保留。
- [职业、工匠、地图、首领与诊断](scene-activities-review.md#缺项)继续补真实职业槽位、无卡操作、低语 0/10 与 10/10、蠕虫地形、首领刷新、F7 与失效重试。缺失的玩家操作、正式更新和跨设备结果均不计通过。
