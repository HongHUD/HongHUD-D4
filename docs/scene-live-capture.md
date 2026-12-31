# 实机连续采集与回放

只有核对切换、撤标、恢复或响应时间时才需要连续记录。单张原图能回答的问题先用[逐帧回放](scene-detection.md#真实原图逐帧回放)。遵守[游戏画面证据规范](scene-detection.md#游戏画面证据规范)，不模拟操作或补帧。

## 准备隔离副本

记录源码版本与本地修改、游戏版本、实测客户区、窗口与 UI 设置、轮次和操作。先与操作者确认本轮范围、起止条件和保存内容。原帧可能含角色名和聊天，日志可能含指针和装备信息。原件、事件、选择快照和结果只留本机。

在仓库根目录用同一个 PowerShell 7 会话分步执行。先按[开发说明](development.md)准备 `dist/dev/run/bin` 的配套 DLL，也可给[准备脚本](../test/overlay/live-capture/Prepare-LiveCapture.ps1)传 `-RuntimeBin` 指定同版目录。脚本只给 `.local/live-capture/` 下的新副本打补丁并构建。补丁不适用就停止，勿改正式工程。

```powershell
$ErrorActionPreference = 'Stop'
git apply --check test/overlay/live-capture/hooks.patch
if ($LASTEXITCODE) { throw '先核对采集补丁' }
$work = & ./test/overlay/live-capture/Prepare-LiveCapture.ps1
```

等桌面端生成本方案的目标卡，在原助手退出前[复制当前会话](../test/overlay/live-capture/copy-session.cjs)。核对方案和卡片数量，不混用其他攻略或修订。

```powershell
$selection = Read-Host '当前 selection.json 的完整路径'
node test/overlay/live-capture/copy-session.cjs $selection $work
if ($LASTEXITCODE) { throw '选择或目标卡不完整' }
```

正常退出原助手后，启动测试副本。操作者自行控制游戏。检查 `$work/session/status.json` 和高亮开关，分辨率判断仍在捕获前执行。

```powershell
if (Get-Process -Name 'HongHUD-D4','HongHUD-Overlay' -ErrorAction SilentlyContinue) {
    throw '先退出原助手'
}
$probe = Start-Process -FilePath "$work/bin/HongHUD-Overlay.exe" -WorkingDirectory $work -WindowStyle Hidden -ArgumentList "--desktop `"$work/session`"" -PassThru
if ($probe.WaitForExit(1000)) { throw '副本提前退出，检查快照和运行库' }
```

## 选择一种记录

### 只记录捕获事件

失焦、移窗、捕获异常、F9 和跨 1080 边界用 `@capture`，读到请求即开始，最多 55 秒，只写 `capture.jsonl`。低于下限应停止捕获并撤标，恢复后用新帧并保留显隐意愿。高亮开启和关闭分别核对。

### 记录原帧

要核对读卡、换格或切槽时，输入起始[场景名](../src/overlay/src/scene.rs)，如 `Equipment`。匹配到第一张有效新帧才创建轮次目录。只保存助手实际采到的客户区 BGRA8 原帧和 `events.jsonl`，不含悬浮层。预留超过 12 GB 空间，完整回读和写盘会影响性能。

[写入器](../test/overlay/live-capture/live_capture.rs)最多记录 55 秒或 12 GB 原帧（十进制）。离开起始场景约 3 秒、失焦、隐藏、捕获失效或重置上下文会结束该轮。未触发或未记录的操作不能判通过。

## 开始和停止

取得操作者对本轮的同意并准备好后，写入一次 `arm`。每轮使用新编号。

```powershell
$mode = (Read-Host '输入 @capture 或起始场景名').Trim()
if (!$mode) { throw '未选记录方式' }
$id = [guid]::NewGuid().ToString('N')
$run = "$work/logs/$id"
[IO.File]::WriteAllText("$work/logs/arm", "$id $mode")
```

结束或取消时立即清空请求，再停止副本并等后台落盘。取消的轮次单列排除，不再使用原编号。

```powershell
[IO.File]::WriteAllText("$work/logs/arm", '')
[IO.File]::WriteAllText("$work/session/stop", '')
if (!$probe.WaitForExit(10000) -or $probe.ExitCode -ne 0) { throw '副本未正常退出，先查完整性' }
```

## 校验整轮

[检查器](../test/overlay/live-capture/check.cjs)只在首次用 `--write-manifest` 新建 `manifest.json`，拒绝覆盖。已有清单直接核验。丢帧、写入错误、摘要不符或孤立文件均需保留异常，不补造数据。

```powershell
if ($mode -ceq '@capture') {
    node test/overlay/live-capture/check.cjs --capture $run
} else {
    if (!(Test-Path -LiteralPath "$run/manifest.json")) {
        node test/overlay/live-capture/check.cjs --write-manifest $run
        if ($LASTEXITCODE) { throw '未能核实原帧' }
    }
    node test/overlay/live-capture/check.cjs $run
}
if ($LASTEXITCODE) { throw '本轮未通过校验' }
```

- 捕获事件按 `seq` 对照 `client`、`requested`、`enabled`、`wgc`、`capture` 和 `guidance`。`Unchanged` 只表示无新帧。没有实际经历中断或恢复时单列待补。
- 原帧按 `fresh` 和 `file` 对应原图，保留无新帧的轮询。用 `choice`、`views` 和 `submitted` 分开查选槽、目标和提交。只有 `[true, 时间]` 表示成功提交。`start / grab / detect / end` 是进程内单调时钟微秒数，新版采集用 `compare_y` 记录当轮可确认的手柄比较状态。`pad` 只表示活动。缺失的 Alt 或 Y 留空，不从对照结果补造。实际可见时间另需同步上屏证据。

## 仅回放已核实的留存片段

装备对照需要原始完整清单、原始事件和同轮选择。已有清单但部分原帧后来缺失时，只核对尚存片段。`--segments` 按原始编号在缺文件、尺寸变化或新帧间隔超过 500 毫秒处分段，保留缺失数。更短的已知中断也不能跨越。无法确定连续性时只验单帧。

在有 D3D11 和配套 OCR 运行库的 Windows 上从仓库根目录另开 PowerShell 7。只把选择快照复制到新目录，避免旧会话中的 `stop` 终止[回放](../src/overlay/src/capture/vision/tests/slot_probe.rs)。`D4_SLOT_RESTART` 不能与分段同时设置。

```powershell
$ErrorActionPreference = 'Stop'
./scripts/dev/Set-DevToolPath.ps1
$run = (Resolve-Path -LiteralPath (Read-Host '原始轮次目录')).Path
$selection = Read-Host '同轮 selection.json 的完整路径'
$out = (New-Item -ItemType Directory -Path ".local/replay-$([guid]::NewGuid())").FullName
$env:D4_CARD_EXPORT = (New-Item -ItemType Directory -Path "$out/session").FullName
node test/overlay/live-capture/copy-session.cjs $selection $out --selection-only
if ($LASTEXITCODE) { throw '检查选择快照' }
$env:D4_SLOT_SEGMENTS = "$out/ranges.json"
$env:D4_SLOT_EVENTS = $run
$env:D4_SLOT_RESULTS = "$out/fresh.jsonl"
$env:D4_SLOT_POLLS = "$out/polls.jsonl"
node test/overlay/live-capture/check.cjs --segments $env:D4_SLOT_SEGMENTS $run
if ($LASTEXITCODE) { throw '片段校验失败' }
cargo test --locked --release --manifest-path src/overlay/Cargo.toml --bin HongHUD-Overlay -- --ignored --exact capture::vision::tests::slot_probe::demand --nocapture
if ($LASTEXITCODE) { throw '片段回放失败' }
node test/overlay/live-capture/check.cjs --replay $env:D4_SLOT_RESULTS $env:D4_SLOT_POLLS $run
```

每段从新帧重建状态。分别核对新帧和轮询，检查旧任务是否重新发布。只有一侧读到目标与两侧目标不同要分开。差异回查原图、真实输入与提交记录，不以旧程序作真值，不跨段统计切换延迟。
