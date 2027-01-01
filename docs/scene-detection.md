# 游戏画面识别与回放

排查误标先看[本地诊断](#本地诊断)。改识别代码先核对以下两项规范，再选[单帧回放](#真实原图逐帧回放)或[连续采集](scene-live-capture.md)。按键与日常操作见[玩家说明](player-guide.md)。

## 游戏画面证据规范

1. **先查来源。** 探索、调参、隔离实验、回归和验收只用可追溯的真实游戏截图、原始捕获帧或玩家反馈原图。保留原件、批次或匿名反馈号、文件摘要、画面状态和人工判断依据。游戏版本、窗口模式、输入、DPI、UI 缩放和安全区逐项记录，未知留空并注明待补。原图、攻略快照和日志留在本机，不进发布包。
2. **分清尺寸。** 分开记录图片宽高、游戏客户区在图中的位置和实际像素尺寸、原生 UI 布局单位。低于 1080 像素高的客户区不做适配和验收。收到的裁片或压缩图只核对仍看得清的内容。缺实测客户区时不得推算分辨率、标定像素或计入对应通过数。
3. **保持原样。** 不缩放、拼接、补边、平移、调色或模糊原图，不合成控件、遮挡、安全区或时序。原帧内取样和缩放匹配模板可以使用。说明用的标注、放大与脱敏图不得回灌。先审[用例分类](../test/overlay/release-cases.json)、[原图来源](../test/overlay/release-originals.json)及实际脚本。历史合成、改图、来源不明或无法拆分的混合批次保留记录，排除出调参、统计与进度。
4. **保留反例。** 调参图和独立验收图区分登记。按摘要去重，分别报原图数、回放帧数、检查区域数及排除原因。缺图记待补，证据不足记未确认。不得把实现输出、CPU 与 GPU 一致或新旧版一致当作人工真值。

### 静态原图与连续记录

| 要回答的问题 | 需要的证据 |
| --- | --- |
| 这一帧认对、画准了吗 | 逐图核对人工标注、识别结果、原帧边界、排版框和离屏像素。重复计时仍算一张，不能给状态机多投票。 |
| 换页或切槽时旧标记有没有撤下 | 同轮真实原帧、原顺序及对应事件。计时还需原时间戳。断档处分段，不补指针、按键或缺帧。只有前后两张图时分别验单帧。 |
| 玩家何时看见变化 | 提交日志只证明程序提交。实际显示和延迟需要能看到悬浮层且能对时的独立证据。 |

装备卡淡入、淡出的半透明过渡帧保留原序，单列排除，不为其识别、定位、展开或调参，不计稳定画面命中、漏检与误差。连续记录仍查撤标和稳定后恢复。亮背景、遮挡、缺指针不足以判过渡。弹窗遮暗背景时，完整的前景装备卡照常核对。

## 游戏界面识别与定位规范

按[对应版本的客户端定义](game-data.md)、控件层级、锚点、纹理与[布局换算](../src/overlay/src/ui_layout.rs)限定搜索范围。正式分支直接用产品 GPU 管线对照同一批原图。只授权隔离实验时不改正式实现。实验轮次、专题号与样本号分开，验收仅更新当前专题。

| 步骤 | 方法和验收 |
| --- | --- |
| 识别目标 | 比较局部多尺度模板、边缘或梯度和相邻控件关系，核对相似候选。覆盖真实位置、尺寸、亮度变化及相邻负例。按人工正负例列命中、漏检、误检和未确认，给出分母。匹配分数不能当准确率。 |
| 定位并绘制 | 在原帧复核中心、四边和可见范围。OCR 行框与绘制共用客户区坐标，分别报告搜索后和实绘的像素误差。避免只查固定点、为单一分辨率加特例或补未经验证的偏移。位置不可靠就撤下依赖它的标记。 |
| 比较开销 | 同机、同编译选项、同原图，分开测首次建立、稳定检测、同步和回读，列测量次数及波动。实机帧时间另测，不从分辨率推断设备性能。 |

## 当前运行边界

- [前台与捕获](../src/overlay/src/runtime/live/surface.rs)在连接 Windows Graphics Capture 前检查实际客户区高度，含 1080 像素。低于下限时撤标、提示调整、释放捕获，暂停识别、指引和 F7 截图。显示器、窗口外框、DPI 和文件尺寸不参与判断。恢复后等新帧，保留玩家的高亮开关。下限单测只传尺寸参数。
- [采样](../src/overlay/src/runtime/live/sampling.rs)让 D3D11 检测与[按需回读](../src/overlay/src/capture/plan.rs)共用一帧。失焦、窗口变化、无效帧或捕获错误撤销旧结果，正常无新帧只复用有效缓存。主检测失败且有完整客户区时，CPU 同帧只复核断线和选角。独立地图证据仍可用，其他指引等待新结果。
- [页面判定](../src/overlay/src/scene.rs)先断线、再选角，均当帧撤标、清空命中，等明确游戏画面再恢复。同级冲突记未知。首张矛盾新帧撤销旧授权，普通面板通常需两张一致新帧。按键图案只反映当前布局。
- [任务授权](../src/overlay/src/runtime/schedule.rs)每轮至多选一种读卡任务。输入不明时跳过，手柄背包或护身符缺唯一焦点时不退回全局扫描。前景卡遮住底页时先撤相应指引，无卡且获准才能查工匠。[提交前](../src/overlay/src/runtime/live/presentation.rs)复核前台，旧页面、旧选择或过期请求不得重新发布。

### 手动选择攻略

[状态文字](../src/overlay/src/overlay/hud/message.rs)只用当前方案与已确认的读取结果。复查[排版](../src/overlay/src/overlay/hud.rs)时，可将 `D4_STATUS_INK` 指向空目录，分别运行双槽或巅峰原图回放，检查离屏导出的文字层。它只供查看，不作为新的画面输入。

[桌面选择](../src/desktop/src/panel_host/selection.rs)决定目标和职业。切窗、选角、断线和换角色不切换攻略。桌面启动的悬浮层由 [Windows Job](../src/shared/session_job.rs) 管理。选择、回报、卡片和停止请求核对会话，选择还要核对来源、区分大小写的攻略标识、修订与方案。[切换时](../src/overlay/src/runtime/live/controls.rs)撤销旧目标及在途结果。仅改偏好不覆盖托盘方案与 F9 意愿。

技能树只按当前攻略的职业与已匹配节点定位。技能等级须核实同卡物品贡献再扣除加成。局部巅峰盘核对盘名、朝向、原点与节点外圈，接门未知不推断邻盘。雕文只画名称，固定在插槽下方。文字被浮卡或控件遮挡时隐藏，不能改贴别处或移往左上角。按[独立标注](../test/baselines/partial-paragon.json)检查位置、字迹和相邻标记。

### 游戏主界面

[主界面](../src/overlay/src/capture/hud.rs)同时核对同布局的生命球外框、技能栏装饰、资源球外框，以及小地图边缘。技能栏只用来定位，不推断玩家职业。小地图定位需要当前主界面证据。

### 大地图

[亡者低语检测](../src/overlay/src/capture/whispers.hlsl)核对十格进度条外框、九条分隔线和树图标。判页与[蠕虫地形定位](hellwyrm.md)分开验。位置不明撤标，不能倒推判页失败。

## 当前比较槽位

[选槽](../src/overlay/src/affix/slot_selection.rs)用于双戒指、野蛮人和游侠双持单手武器。双卡用「已装备」一侧的[图案与插槽](../src/overlay/src/affix/compare_icon.rs)对照身上两件。直接查看按唯一白框。证据冲突或不能区分时撤下相关指引。两张游戏卡的高亮和攻略卡共用一个目标。可切换才提示键鼠 Alt 或手柄 Y，按键、名称、命中数和 OCR 完成顺序不能覆盖实际比较对象。

[16 张原帧](../test/baselines/phase4-slots.json)中有 [9 张可见双槽的比较图](../test/baselines/phase4-compared.json)，客户区均为 2560 × 1440。`equip01` 第 111、263、356 帧是头骨镶嵌的主手，`rapid02` 第 640 帧是空槽副手。`equip01` 第 309、410、503、555、655 帧同为下方戒指，可核对戒面、指环和绿宝石。五帧不能算五种戒指。仓库原图 #81 两手同镶头骨，用已确认的插槽形状与明显不同的装备底色共同区分。底色不能单独决定槽位。

`rapid02` 第 624 到 625 帧，指针和焦点斧未变，已装备剑从主手变为副手。第 625 帧起须撤掉主手目标，待证据完整再同时发布副手目标。按[连续记录](scene-live-capture.md#仅回放已核实的留存片段)复跑后，将该轮 `fresh.jsonl`、`polls.jsonl` 的路径依次追加到下方选槽检查命令。旧记录缺按键，无法验证按键到上屏的延迟。外观相同的装备和游侠双持仍待实录。

Alt 按下、松开或手柄状态变化会唤醒采样。每个新帧复核两件已穿装备及比较卡的图案、插槽和底色区域，内容未变才复用对照结果。单帧可选 `D4_CARD_PROBE=1` 查看分数及 CPU 微秒数。

[玩家反馈的两份原图摘要](../test/baselines/slot-feedback.json)对应玩家确认的 2560 × 1440 完整客户区，无指针记录。铁匠双持格内边被遮住时，外边及上下边需共同确认副手。双戒宝石轮廓相似时用实测插槽内的色向辅助区分，颜色不能独立选槽。带红框的雕文示意图不参与回放。

同一张焦点卡出现过比较卡后，若比较卡消失且没有唯一白框，不能凭 Alt 或 Y 推断槽位。切槽待复核时先撤下高亮与攻略卡。仅当两张卡都在且焦点物品仍能确认时，保留 F8 的手动展开意愿。换物、离开、失焦或再按 F8 均取消。连续回放的 `same_focus` 只记录主卡身份是否延续，不代表按过 F8 或已上屏。

## 真实原图逐帧回放

Windows x64、硬件 D3D11，在仓库根目录打开新的 PowerShell 7。先核对原件来源与摘要。为[回放器](../src/overlay/src/capture/vision/tests/real_frames.rs)准备本机 JSON 数组，每项含唯一字符串 `id`、原图绝对路径 `path`、实测 `client` 数组（左、上、宽、高）。整幅客户区原帧的原点为零。`scene`、`tabs`、`global_candidate` 只填人工核实的预期，缺失不能补成负例。

```powershell
./scripts/dev/Set-DevToolPath.ps1
$env:D4_REAL_FRAMES = (Resolve-Path -LiteralPath (Read-Host '已核实的原图清单路径')).Path
$out = (New-Item -ItemType Directory -Path .local -Force).FullName
$env:D4_REAL_RESULTS = "$out/scene-$([guid]::NewGuid()).jsonl"
cargo test --locked --release --manifest-path src/overlay/Cargo.toml --bin HongHUD-Overlay -- --ignored --exact capture::vision::tests::real_frames::replay --nocapture
if ($LASTEXITCODE -or !(Test-Path -LiteralPath $env:D4_REAL_RESULTS)) { throw '未得到有效回放，检查测试名和输入' }
```

每次选一个专题，运行前加必需变量，使用同修订的真实选择和新的输出。未列字段见回放器的 `Input` 和[分项实现](../src/overlay/src/capture/vision/tests/real_frames/)。不要整批运行忽略测试。

| 专题 | 所需输入 |
| --- | --- |
| 页面切换 | `D4_REAL_SEQUENCE` 指向同轮原始 `meta.jsonl`。只在同一窗口、客户区不变、帧号连续、时间递增且顺序一致时填 `step`，只查同步决策。 |
| 装备与工匠 | `D4_REAL_OCR` 指向产品模型目录，测试程序旁需配套 ONNX Runtime。按任务用 `D4_REAL_AFFIX_GUIDE` 或 `D4_REAL_CRAFT_GUIDE` 指定选择文件。 |
| 技能与巅峰 | `check_tree` 配 `D4_REAL_TREE_GUIDE`，`check_paragon` 配 `D4_REAL_PARAGON_GUIDE`，均传选择文件。用 `expect_paragon_controls` 核对人工确认的高亮控件数量。 |
| 地图与活动 | 按任务设置 `D4_REAL_MAP_GUIDE` 或 `D4_REAL_ACTIVITY_GUIDE`，相应的 `D4_REAL_MAP_INK` 或 `D4_REAL_ACTIVITY_INK` 设为 `1` 核对离屏绘制。 |
| 计时 | `D4_REAL_INPUT_TIMING=1` 对显存内原图预热 20 轮，再测 200 轮。主检测 GPU、含同步的主机时间和 CPU 复核分列，不含 WGC 等待和显示。 |

### 双槽复查

仅用于上文固定的两轮原件。需要同版 OCR 运行库和原始选择目录，内有 `selection.json` 与同修订 `target-*.card`，无 `stop`。用[选槽检查器](../test/overlay/check-slots.cjs)先校验事件、清单、指针和原帧摘要，再查两侧目标与实际绘制。`--historical` 只用于按旧默认槽复核旧输出。

```powershell
./scripts/dev/Set-DevToolPath.ps1
$logs = (Resolve-Path -LiteralPath (Read-Host '含 equip01 与 rapid02 的日志目录')).Path
$env:D4_SLOT_GUIDE = (Resolve-Path -LiteralPath (Read-Host '原始选择目录')).Path
$dir = (New-Item -ItemType Directory -Path ".local/slots-$([guid]::NewGuid())").FullName
$env:D4_SLOT_CASES = "$dir/cases.json"
$env:D4_SLOT_RESULTS = "$dir/results.jsonl"
$env:D4_SLOT_PAINT = '1'
node test/overlay/check-slots.cjs --prepare $logs $env:D4_SLOT_CASES
if ($LASTEXITCODE) { throw '原件核对失败' }
cargo test --locked --release --manifest-path src/overlay/Cargo.toml --bin HongHUD-Overlay -- --ignored --exact capture::vision::tests::slot_probe::compare --nocapture
if ($LASTEXITCODE) { throw '双槽回放失败' }
node test/overlay/check-slots.cjs $logs $env:D4_SLOT_CASES "$env:D4_SLOT_GUIDE/selection.json" $env:D4_SLOT_RESULTS
```

单独复核玩家原图时用同一份基线攻略，另建空输出目录。将上述两行 Node 命令分别换成下面两行，中间仍须跑一次原图回放。

```powershell
node test/overlay/check-slots.cjs --feedback $smith $rings "$env:D4_SLOT_GUIDE/selection.json" $env:D4_SLOT_CASES
node test/overlay/check-slots.cjs --feedback $smith $rings "$env:D4_SLOT_GUIDE/selection.json" $env:D4_SLOT_CASES $env:D4_SLOT_RESULTS
```

## 本地诊断

F7 只在取得完整客户区时保存[诊断包](../src/overlay/src/scene_report.rs)，不自动上传。`game.png` 是原图，`locations.png` 只供说明。先查 `scene.json` 最近最多 12 个新帧的 `observed / stable / pending`，再对照 `authorized / card_task` 和 `presentation`。`retained` 指保留旧帧，`submitted` 指本轮成功提交。核对 `submission_frame_id`，避免把旧框算到新画面。截图可能含角色名和聊天。

## 待补证据

- 实机补跨 1080 边界、切窗与捕获失败恢复、F7 重试、Alt 按下和松开、手柄 Y 连切、带旧卡换格、跨方案撤标及实际显示延迟。
- 继续补聊天与战斗中的稳定装备卡、护身符空槽和中央封印、技能加成详情及边缘定位、巅峰盘附接和转盘、各职业与佣兵锁位、工匠无卡操作、战争计划拖动、低语空条和满条、狂潮地形及首领提醒避让。
- 已人工确认的巫师附魔角框只覆盖当次显示条件。历史来源、失败和未测项见[原审查总表](https://github.com/HongHUD/HongHUD-D4/blob/b2e568a0c4cec5fe8a5635e34666a1a84afa5c21/docs/scene-review-roadmap.md)及[装备反馈原图索引](https://github.com/HongHUD/HongHUD-D4/blob/b2e568a0c4cec5fe8a5635e34666a1a84afa5c21/docs/scene-equipment-review.md)。旧命令和旧进度只供追溯。
