# 装备预筛与局部回读验证

[产品计划](../../src/overlay/src/capture/plan.rs)只预测本次采样要做的工作。[原图回放](../../src/overlay/src/capture/vision/tests/real_frames.rs)用完整客户区核对页面和候选，另在连续记录中用真实前一帧决定当前回读范围，并逐字节对照角色详情。独立图之间不传递页面。只有[计时测试](../../src/overlay/src/capture/vision/tests/pipeline/demand.rs)会独立测量每条可选路径的代价。

## 输入与执行

按 [Phase 8 回放](../../docs/phase8-replay.md)核对来源清单、原件、登记客户区、断言和连续记录。只用支持范围内的原图，不修改原始文件。下列 PowerShell 在仓库根目录运行，使用新的本地输出目录。先将 `$manifest`、`$sources`、`$baseline` 分别指向核对过的 all 清单、来源登记表和参考输出，均使用绝对路径。需要 D3D11 硬件。其他 GPU 测试与本项计时分开运行。

```powershell
& ./scripts/dev/Set-DevToolPath.ps1
$out = (New-Item -ItemType Directory -Path (Join-Path .local ([guid]::NewGuid().ToString()))).FullName
$env:D4_REAL_FRAMES = $manifest
$env:D4_REAL_RESULTS = "$out/all.jsonl"
$env:D4_REAL_CARD_PROBE = "$out/probes.jsonl"
$env:D4_REAL_COMPARE_CPU = "1"
$env:D4_REAL_GLOBAL = "1"
$env:D4_HELLWYRM_ATLAS = (Resolve-Path data/hellwyrm).Path
$test = @("test", "--locked", "--release", "--manifest-path", "src/overlay/Cargo.toml",
          "--bin", "HongHUD-Overlay", "--", "--ignored", "--exact", "--test-threads=1")
cargo @test capture::vision::tests::real_frames::replay
if ($LASTEXITCODE) { throw "原图回放失败" }
node test/overlay/check-phase8-replay.cjs $manifest $sources $baseline "$out/all.jsonl"
if ($LASTEXITCODE) { throw "功能输出不符" }

$check = "test/performance/check-frame-demand.cjs"
node $check --prepare $manifest $sources "$out/probes.jsonl" "$out/sample.json"
if ($LASTEXITCODE) { throw "原件或预筛核对失败" }
$env:D4_REAL_FRAMES = "$out/sample.json"
foreach ($arm in "trial","control") {
    $env:D4_PIPELINE_RESULTS = "$out/$arm.jsonl"
    $env:D4_PIPELINE_CONTROL = if ($arm -eq "control") { "1" } else { "0" }
    cargo @test capture::vision::tests::pipeline::demand::compare
    if ($LASTEXITCODE) { throw "同帧对照失败" }
}
node $check --compare $manifest $sources "$out/probes.jsonl" "$out/trial.jsonl" "$out/control.jsonl"
```

每次 Rust 调用应恰好执行一个测试。连续记录逐组设置对应的 `D4_REAL_SEQUENCE` 及该段清单、参考输出，使用新的输出文件，按 Phase 8 检查时带上同一份录制元数据。只核对原顺序和原时间戳，不将同一记录与 all 清单重复计数。预筛日志的 `pixels` 和 `bgra` 是计划路径与有效载荷。回放仍保留完整参考读回，不据此声称实机传输量已经下降。

## 怎样解释结果

- 全量预筛对照以既有 CPU 全局查找为参照，未提供指针。任何 CPU 阳性被 GPU 排除、缺失完成标记、改变主检测结果或不一致的局部像素都会令相应测试失败。GPU 只排除不满足彩色梯度、跨度、间距、密度和暗区必要条件的原图。保留的候选仍由原逻辑检查卡头、文字、物品强度和精确边界。候选数不能作为真实有卡率、OCR 准确率或选槽正确率。
- 计时组按原清单从第 1 张起每 37 张取一张，另纳入检测为选角、断线的图，以及装备和护符页之外的 CPU 阳性。按原件去重。检测结果只用于覆盖不同运算分支。这里独立测量全局查找，即使实际调度可能不需要这次查找。比例不代表玩家的时间分布。
- 每件原图分别走可直接绑定和需先做 GPU 内部复制的路径，每种路径每组预热 2 次、计入 12 次，按 ABBA、BAAB 循环。标准组完整回读，按需组对选角读取角色详情、断线只取检测结果，其他图用 GPU 预筛决定是否仍运行 CPU 全局搜索。控制组的两臂都走标准流程。输入纹理常驻，不计文件解码、上传和结果核对。
- `host_ns` 为检测提交、等待、复制与证据整理耗时，加上独立计时的必要全局搜索。每张图分别取两臂中位数，再按分组报告各自中位数和逐图差值中位数。控制组差值用于观察同路径波动。不含游戏负载、后台 OCR、绘制和实际呈现。首次创建设备与资源的成本需另测。

## 本次对照记录

2026-12-30，产品代码 `873a8a4`，Windows x64 GNU，默认锁定 Release 测试配置，D3D11 硬件。测试程序 SHA-256 为 `4d8de80e88f5c33449e301403033c9bba62d8dbd1dc5976806014e1173278a2c`。以下各组使用同一程序。

1,796 份登记原件通过既有基线核对。原全局搜索返回候选的 158 份均保留。GPU 提前排除 1,125 份，另有 513 份交回 CPU 后未形成候选。8 段记录的 953 帧和 70 个检查点通过原检查器。按连续输入计算，29 帧只需详情、4 帧只需检测结果、920 帧仍需完整客户区。29 次局部复制全部与原帧对应字节一致。该批记录没有新增鼠标轨迹或补造焦点。

87 份计时原件均来自全量清单。表中单位为毫秒。两个纹理路径使用相同原图，差值为逐图配对中位数。负值表示用时减少。

| 分组 | 原件 | 直接绑定差值 | 先在 GPU 复制的差值 | 同路径控制差值的绝对值上限 |
| --- | ---: | ---: | ---: | ---: |
| 全局搜索被排除 | 30 | −1.015 | −0.989 | 0.019 |
| 保留 CPU 复核 | 17 | +0.098 | +0.089 | 0.018 |
| 选角详情 | 33 | −1.820 | −1.820 | 0.008 |
| 断线 | 7 | −1.889 | −1.913 | 0.020 |

最后一列取两种纹理路径的控制组差值中位数绝对值中的较大者，向上取到 0.001 毫秒，不能作为单次波动上限。卡框无法排除时，额外的 GPU 工作确实增加延迟。选角和断线的结果只对应当前帧已经确认、没有其他完整像素需求时的热路径。其他页面依然有完整原帧消费者。游戏内首次进入、稳定帧率、功耗及可见高亮延迟仍待实测。
