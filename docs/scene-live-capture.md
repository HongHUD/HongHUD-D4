# 实机连续采集与离线分析

适合核对一次真实操作中，游戏画面、助手判断与高亮提交的先后次序。只看当前画面的判断、读卡和绘制时，直接用[现有静态原图](scene-detection.md#静态原图与连续记录)，无需录制视频。连续采集沿用[游戏画面证据规范](scene-detection.md#游戏画面证据规范)，操作者控制游戏，记录者负责启停、校验与分析。无需按 F7。

## 采集到什么

[产品捕获入口](../src/overlay/src/capture.rs)通过 Windows Graphics Capture（WGC）读取前台游戏窗口，按实际客户区裁取原生像素。[主循环](../src/overlay/src/runtime/live.rs)按正常节奏采样、分类、调度和绘制。[测试补丁](../test/overlay/live-capture/hooks.patch)在源码副本里记录关键时刻。[写入器](../test/overlay/live-capture/live_capture.rs)只在有效新帧上复制 `Surface::pixels` 持有的同一份客户区像素，交给后台线程原样保存。未另开录屏，也不向游戏发送输入。

- 原帧为客户区 BGRA8，左上角为原点，无文件头，每行 `宽 × 4` 字节。2560 × 1440 每帧 14,745,600 字节。预留每轮 12 GB 以上磁盘空间。复制、日志与写盘会影响性能。
- 核对失焦、窗口移出、尺寸越过 1080 像素下限或高亮开关时，选择[只记录捕获事件](#只记录捕获事件)。该模式跨中断记录助手的决定和提交结果，不保存原帧。每轮只选一种模式。
- 这条链路只保存助手实际采到的帧，采样间隔可变。游戏呈现过但助手未收到的帧无法还原。原帧不含助手悬浮层。判断屏幕上旧标记消失或新标记出现的时刻，需要另有能看到叠加结果且能对时的证据。
- 保留本机源码副本、提交号及工作区修改情况、游戏版本、实测客户区、窗口和 UI 设置、轮次、操作顺序与反馈。未知条件照实记录。原帧可能含角色名或聊天，事件可能含指针和装备信息。原帧、清单、选择快照和日志均留在本机，不上传、不入库、不随包发布。

## Windows 操作步骤

从仓库根目录用同一个 PowerShell 会话分步执行。记录者先说明本轮采集范围和结束条件。只有操作者同意这一轮并准备好后才写入 `arm`。取消或结束立即停用，未确认的下一轮保持关闭。

### 1. 准备隔离副本

需有开发构建环境和现成的运行库。默认从 `dist/dev/run/bin` 复制依赖 DLL，可用 `-RuntimeBin` 指向同版本运行库目录。缺少开发依赖时见[开发启动脚本](../scripts/dev/Start-HongHUD.ps1)的 `-BuildOnly`。以下命令只构建，不会启动采集。

```powershell
$work = & ./test/overlay/live-capture/Prepare-LiveCapture.ps1
$work
```

[准备脚本](../test/overlay/live-capture/Prepare-LiveCapture.ps1)把当前工作区源码和资源复制到新的 `.local/live-capture/` 子目录。只对副本应用补丁，使用独立的 `dist/live-capture-target` 锁定构建。源码变化导致补丁失败时，核对采样、判页和提交位置后再更新测试补丁。不要将补丁直接应用到正式工程。

### 2. 启动独立会话

从正在使用的桌面端会话确认当前攻略与方案，等桌面端生成本方案的目标卡，在原会话退出前[复制选择和卡片](../test/overlay/live-capture/copy-session.cjs)。工具只从选择文件所在目录读取对应的 `target-*.card`，核对修订号、方案、索引、部位和标题，向全新的会话目录写入原字节。不要改动原会话的选择、设置或停止文件。

```powershell
$selection = Read-Host '当前攻略 selection.json 的完整路径'
node test/overlay/live-capture/copy-session.cjs $selection $work
if ($LASTEXITCODE) { throw '检查当前方案和目标卡是否生成完毕，勿用其他攻略的缓存补齐' }
```

检查复制数量与本方案预期是否相符。只有不检查装备图卡的专题才可显式加 `--selection-only`。单独复制选择可以读取攻略词条，但无法加载桌面端的原生图卡。词条高亮、文字对照、原生图卡要分别验收，详见[04 目标卡排查](scene-input-review.md#攻略目标卡排查)。原助手退出后再启动采集版，游戏保持运行。

```powershell
if (Get-Process -Name 'HongHUD-D4','HongHUD-Overlay' -ErrorAction SilentlyContinue) {
    throw '请先退出原助手，避免两套悬浮层干扰'
}
$probe = Start-Process -FilePath "$work/bin/HongHUD-Overlay.exe" -WorkingDirectory $work -WindowStyle Hidden -ArgumentList "--desktop `"$work/session`"" -PassThru
if ($probe.WaitForExit(1000)) { throw '采集版提前退出，检查快照和运行库' }
```

检查副本的 `session/status.json`、攻略、可见开关和实测客户区。正式捕获入口要求游戏在前台、客户区实际像素高度至少 1080。分辨率不足时维持原有暂停逻辑。不要根据窗口外框、桌面分辨率或截图尺寸推断客户区。

### 3. 开始一轮

#### 只记录捕获事件

核对本轮范围和停止条件，取得操作者同意后再写入 `arm`。下面的命令与[记录原帧](#记录原帧)二选一。编号只用英文字母和数字，每轮换新编号。

```powershell
$id = 'window01'
$run = "$work/logs/$id"
if (Test-Path -LiteralPath $run) { throw '换一个未使用过的轮次编号' }
[IO.File]::WriteAllText("$work/logs/arm", "$id @capture")
```

读到请求立即开始，最多 55 秒。只写 `capture.jsonl`，失焦、隐藏、尺寸改变和捕获异常期间仍记事件。低于下限时不连接 WGC、不采图。高亮开启和关闭分别操作一轮，先确认实际客户区高度在支持范围内，再由操作者调整到下限以下并恢复。另开一轮检查窗口大部分移出和移回。只有真实发生的条件才计入记录。每轮结束按第 4 步停止。

#### 记录原帧

```powershell
$id = 'bag01'
$scene = 'Equipment'
$run = "$work/logs/$id"
if (Test-Path -LiteralPath $run) { throw '换一个未使用过的轮次编号' }
[IO.File]::WriteAllText("$work/logs/arm", "$id $scene")
```

编号只用英文字母和数字。场景按 [Scene](../src/overlay/src/scene.rs) 的实际调试输出精确匹配，如 `Equipment` 或 `SkillTree(Panel)`。切回游戏，按约定操作。首次匹配到指定场景的有效新帧才创建轮次目录。若要检查开面板前的过程，起始场景应选操作前已能稳定识别的界面，并注意离开该场景后的记录时限。未触发时无法用日志证明目标页面没有出现。

原帧模式每轮最多记录 55 秒或 12,000,000,000 字节原帧，离开起始场景约 3 秒也会结束。失焦、窗口捕获面变化、上下文重置、隐藏、提交时窗口变化导致取消或捕获失效会结束已开始的一轮。再次进入需新编号。写入队列容量 5 帧，队满记录 `dropped`。触及上限时最后一步可能没有记录。

### 4. 停止并等待写完

```powershell
[IO.File]::WriteAllText("$work/logs/arm", '')
[IO.File]::WriteAllText("$work/session/stop", '')
if (!$probe.WaitForExit(10000)) { throw '进程仍在退出，暂不分析' }
if ($probe.ExitCode -ne 0) { throw '退出异常，先检查采集完整性' }
```

只想结束当前轮且仍有约定的后续轮次，可先只清空 `arm`，最后再写 `stop`。主循环检查控制文件的间隔约 200 毫秒。取消时可能已有帧入队，该轮单独保留并排除。退出时等待队列写完。

### 5. 生成清单与复核

捕获事件轮只运行以下只读检查。

```powershell
node test/overlay/live-capture/check.cjs --capture $run
```

按 `seq` 核对每次循环，`start / end` 是进程内单调时钟的微秒数。`client` 记录客户区的屏幕左上角和实际宽高，非前台时为空。`surface` 随捕获面切换递增，`wgc` 表示循环结束时是否持有帧池。`capture` 为空表示未调用抓帧，`Unchanged` 表示未取得新帧，`InvalidFrame / Error` 分别表示失效帧和捕获错误。`fresh / usable` 区分新帧与可用缓存。不能按静止时长判定冻结。

脚本检查暂停时是否停止采集、失效后恢复是否取得新帧、禁用时是否隐藏，并输出状态变化。结合实际操作复核 `requested`（用户意愿）、`enabled`（高亮可用且开启）、`guidance`（本轮指引）、`submitted / cancelled`（提交结果与取消）、`shown`（程序记录的窗口显隐）及 `state`（拟发布的桌面状态）。`notices` 只统计低于下限时成功提交的提示。检查通过不证明经历了指定操作、真实上屏、图像有效或恢复后位置正确。未观察到的情况单列待补，不跨中断拼接原帧。

原帧轮使用以下命令。

```powershell
node test/overlay/live-capture/check.cjs --write-manifest $run
node test/overlay/live-capture/check.cjs $run
```

[校验脚本](../test/overlay/live-capture/check.cjs)只在显式指定 `--write-manifest` 时新建 `manifest.json`，拒绝覆盖。已有清单直接运行第二条，可传多个轮次目录统计合并去重数。逐帧核对序号、尺寸、字节数、事件时间和 SHA-256。遇到丢帧、写入失败、清单不符或孤立原帧时停止核验，保留异常，禁止补帧。通过校验仍需人工确认起止范围及画面内容。

## 仅回放已核实的留存片段

仅适用于已有完整原始清单和事件日志、后来部分原帧不再留存的轮次。常规整轮校验仍要求全部文件齐全。先按上节核对缺失情况，再另选一个从未使用的本地输出路径。每次只处理一轮。

```powershell
$ranges = Read-Host '本轮新建的区间 JSON 完整路径'
node test/overlay/live-capture/check.cjs --segments $ranges $run
if ($LASTEXITCODE) { throw '片段校验失败，检查原清单、事件和原帧' }
```

脚本逐条核对原文件名、实际客户区、事件与来源时间，再校验每份留存原帧的长度和 SHA-256。缺文件、尺寸变化或相邻新帧开始时间相隔超过 500 毫秒时另起一段。写入器报错、采集时已标记丢帧、事件不全、摘要不符或多余文件仍会报错。输出为从 1 开始、两端均包含的原始新帧编号区间，拒绝覆盖文件。不得把剩余文件重新编号。遇到更短的已知中断也须分开，无法确认连续性的片段不作连续验收。

按[带事件回放](scene-input-review.md#复跑按需路径)准备同一修订的 `D4_CARD_EXPORT`、全新 `D4_SLOT_RESULTS` 和 OCR 运行库。使用刚核验的原目录和区间清单。回放完成后清除分段设置，防止影响其他轮次。

```powershell
Remove-Item Env:D4_SLOT_RESTART -ErrorAction SilentlyContinue
$env:D4_SLOT_EVENTS = (Resolve-Path -LiteralPath $run).Path
$env:D4_SLOT_SEGMENTS = (Resolve-Path -LiteralPath $ranges).Path
$env:D4_SLOT_POLLS = "$($env:D4_SLOT_RESULTS).polls.jsonl"
try {
    cargo test --locked --release --manifest-path src/overlay/Cargo.toml -- --ignored --exact capture::vision::tests::slot_probe::demand --nocapture
    if ($LASTEXITCODE) { throw '片段回放失败' }
    node test/overlay/live-capture/check.cjs --replay $env:D4_SLOT_RESULTS $env:D4_SLOT_POLLS $run
    if ($LASTEXITCODE) { throw '回放结果不符合原记录或撤销规则' }
} finally {
    Remove-Item Env:D4_SLOT_SEGMENTS, Env:D4_SLOT_POLLS
}
```

[回放器](../src/overlay/src/capture/vision/tests/slot_probe.rs)对照事件和清单元数据，按段重建场景、卡片读取器、GPU 检测状态及采样节奏。`D4_SLOT_SEGMENTS` 与 `D4_SLOT_RESTART` 互斥。`ordinal` 是原始新帧号，`segment_start` 是本段首帧号。`published` 为准备绘制的两个目标索引，`equipment_state` 只记录职业未阻塞的装备模式状态。`route_ns` 仅计从决定工作模式到选出卡片任务的主机耗时。设置 `D4_SLOT_POLLS` 后，另存原记录中有留存画面可用的无新帧轮询。仅允许处理原有任务和选槽，不新增扫描或场景投票。没有实录 Alt 时保留 null，静态默认槽位不证明真实按键。回放不证明实际呈现。`accepted` 表示请求身份仍然有效，不能据此认定找到了槽框。只报告各段实有样本，保留整轮缺失数，禁止跨段统计撤标、换槽及响应时间。

`--replay` 会重新核对原清单、原帧摘要、事件顺序及分段。`fresh` 与 `polls` 分别统计新帧和轮询。`recordedOnly` 和 `replayOnly` 表示只有一边有目标，`differentTargets` 仅列两边均有目标且索引不同的事件。异步读取完成时刻会影响可比事件数。遇到目标差异须回查原帧、按键和提交记录，不能凭原程序输出判定当前选择错误。

## 怎样读事件

`events.jsonl` 每行是一次记录机会。异步提交或唤醒可能没有新帧。只按 `fresh=true` 和 `file` 关联原图，保留无图事件用于追踪迟到提交。按记录顺序分析，去重只用于独立图像数量统计。

| 字段 | 用法 |
| --- | --- |
| `start / grab / detect / end` | 进程内单调时钟，单位微秒。依次为本轮采样判断前、捕获分支结束、场景观察结束、记录事件前。检查 `sampled` 和 `fresh` 后再解释 |
| `source / pad / wake` | WGC 的 SystemRelativeTime 经 QPC 换算后可能晚于读取时刻。pad 是最近一次 XInput 活动被观察到的时刻，0 表示暂无记录。wake 表示请求加速采样。均不能还原物理按键时刻 |
| `scene / pending / mode / input / prompts` | 本帧观察、待确认状态、工作模式、面板输入判断、分区提示。程序输出与人工标注分开保存 |
| `pointer / down / effective` | 客户区指针、原始左键状态、实际传入识别的坐标。屏蔽时有效坐标为 (-1, -1) |
| `probe` | 隔离采集版记录轮次内序号、任务类型、输入撤销、捕获前详情开关、槽位请求、更新后详情开关及成功提交的详情区域。开关也受常开设置和卡片存在性影响，不代表按下 F8。 |
| `alt / choice` | 键鼠实际参与选槽的 Alt 状态、两侧白框、是否直看已装备物品、选择结果。手柄不读取 Alt。缺失的旧字段不补值。 |
| `generations / cache` | 两张卡的任务代次和扫描器累计计数。分段回放时各段独立。缓存请求、复核拒绝、应用及过期回复分别记录，应用不等于上屏。 |
| `views / cards / submitted` | 词缀卡片及行、反馈状态、绘制调用结果。未尝试提交时为 null。只有 [true, 时间] 才算成功提交。卡片字段只适用于词缀，其他指引需另核对应绘制内容 |

校验输出 `changes` 列出相邻新帧的场景或输入变化，`gaps` 标出超过 500 毫秒的采样间隔供人工检查。该值只用于提示，较短的中断也要单独核对。首次入页、重新进入和短暂未知都可能产生变化记录，不直接统计为设备切换。

`handoffs` 只列同页从一种明确布局转为另一种的记录。连续未知后切换记一次，回到原布局、换页、重新待确认或遇到长间隔时不跨段配对。`first` 为首次离开旧布局的帧，`confirmed` 为确认新布局的帧。`previousAffix` 记录之前最后一次提交是否有可见词缀视图。`clearUs` 只记录首帧成功提交空卡的时间差。`nextAffixUs` 从同一帧的 `detect` 起算，到新布局首次成功提交且显示、指引均开启、有词缀视图为止。包含没有新图的异步提交，`nextAffixFrame` 记该提交所用的最近一次原帧。单位为微秒，未观测到时保留空值。结果为[程序日志的观察](scene-input-review.md#连续记录与提交时刻)，仍需按原图核实目标与操作。

以[总表 04 两轮背包操作](scene-input-review.md#角色背包实机记录)为例，先看原帧提示、选中内容和目标，再对照事件。连续同页从一种已确认布局经短暂未知进入另一种布局只计一次。检查此前成功提交有旧卡，首个离开旧布局的帧成功提交空卡，再检查后续有无旧结果回流。该帧的 `(submitted[1] - detect) / 1000` 只表示从场景观察结束到提交返回的毫秒数。新目标正确、位置准确和屏幕显示时间各自需要证据。

最初两轮用临时副本，只以装备页触发，允许记录中断后恢复，写入量越过上限后才停止。复用版增加场景参数、写入前限额、结束时等待落盘以及中断后分轮。历史数据按当时实际记录解释。
