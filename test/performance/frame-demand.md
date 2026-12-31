# 装备预筛与局部回读验证

[产品计划](../../src/overlay/src/capture/plan.rs)只预测本次采样要做的工作。[原图回放](../../src/overlay/src/capture/vision/tests/real_frames.rs)用完整客户区核对页面和候选，另在连续记录中用真实前一帧决定当前回读范围，并核对选角和断线只取结构化结果时的零像素载荷。独立图之间不传递页面。只有[计时测试](../../src/overlay/src/capture/vision/tests/pipeline/demand.rs)会独立测量每条可选路径的代价。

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

- 全量预筛对照以既有 CPU 全局查找为参照，未提供指针。任何 CPU 阳性被 GPU 排除、缺失完成标记、改变主检测结果或不符合预期的回读字节数都会令相应测试失败。GPU 只排除不满足彩色梯度、跨度、间距、密度和暗区必要条件的原图。保留的候选仍由原逻辑检查卡头、文字、物品强度和精确边界。候选数不能作为真实有卡率、OCR 准确率或选槽正确率。
- 计时组按原清单从第 1 张起每 37 张取一张，另纳入检测为选角、断线的图，以及装备和护符页之外的 CPU 阳性。按原件去重。检测结果只用于覆盖不同运算分支。这里独立测量全局查找，即使实际调度可能不需要这次查找。比例不代表玩家的时间分布。
- 每件原图分别走可直接绑定和需先做 GPU 内部复制的路径，每种路径每组预热 2 次、计入 12 次，按 ABBA、BAAB 循环。标准组完整回读，按需组对选角和断线均只取检测结果，其他图用 GPU 预筛决定是否仍运行 CPU 全局搜索。控制组的两臂都走标准流程。输入纹理常驻，不计文件解码、上传和结果核对。
- `host_ns` 为检测提交、等待、复制与证据整理耗时，加上独立计时的必要全局搜索。每张图分别取两臂中位数，再按分组报告各自中位数和逐图差值中位数。控制组差值用于观察同路径波动。不含游戏负载、后台 OCR、绘制和实际呈现。首次创建设备与资源的成本需另测。

## 手动选攻略后的主检测开销

本轮 Windows x64、D3D11 Compute 锁定 Release 对照使用[原来的 15 张计时原图](../../docs/phase8-replay.md#同版-gpu-计时)。A 为同分支保留职业判断的试用版，B 为[手动选攻略版](../../docs/scene-detection.md#手动选择攻略)。两个回放程序 SHA-256 的前 16 位分别为 `4A9B06A6161649BF`、`6DCB95481B63E8DC`。主检测结构化结果从 154 个 32 位字减至 54 个，即 616 字节减至 216 字节。这个数字不含整幅 BGRA 画面、地图和面板探针。

按 [GPU 回放入口](../../src/overlay/src/capture/vision/tests/real_frames.rs)设置 `D4_REAL_INPUT_TIMING=1` 和 `D4_REAL_COMPARE_CPU=1`，不指定额外攻略。按 ABBA、BAAB 顺序运行 8 个独立进程，每图每轮预热 20 次、有效采样 200 次。先取每张图在同版本 4 轮中的分位数中位数，再逐图算 B 减 A，表中为 15 张图配对差值的中位数，单位微秒。各阶段计时有重叠。

| 阶段 | P50 差值 | P95 差值 | P50 降低的原图数 |
| --- | ---: | ---: | ---: |
| 主检测 GPU 时间戳 | −2.62 | −2.75 | 12 / 15 |
| 主机提交、等待及读取主结果 | +2.15 | +3,133.20 | 7 / 15 |
| 同帧细化 | +0.45 | −1.25 | 2 / 15 |
| CPU 判页和输入判断 | −11.10 | −17.60 | 15 / 15 |

计时期间游戏也在运行，未控制其负载。主机段每轮的逐图 P95 中位数从 458.2 到 13,467 微秒，四组相邻配对中三组上升、一组下降。当前结果能确认职业任务和回读字段已移除，主机等待耗时没有稳定改善。测量使用常驻纹理，不含 WGC 采集、整帧回读、OCR 或实际显示，无法换算成游戏帧率。

## 历史对照记录

旧版测量时选角仍读取角色详情。当前版本不再读取该区域或执行角色 OCR，不沿用下表的选角计时。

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

## 压缩预筛工作区与分段计时

[独立入口](check-card-probe.cjs)逐份核对新旧版本的 D3D11 预筛判决、CPU 全局候选框和其余非计时结果。候选版本还会从 GPU 读回两位掩码和跨度表，逐点比对现有 CPU 彩色搜索。回读检查只编译到测试目标，不计入 GPU 分段耗时。输入使用与上文相同的 `$manifest` 和 `$sources`，来自 Phase 8 的完整登记组。排除方向回放中标记的 12 张过渡和透明度未核实的 #107，保留 1,783 份已登记原件。每轮创建新的本地目录，不复制或修改原图。

在 Windows x64 PowerShell 7 中，先在隔离副本中给旧提交加上[相同的测试时间戳](card-probe-baseline.patch)。当前分支原生包含测试入口。下面的默认特性测试不会加载 OCR 模型，无需 DirectML 运行库。两边使用相同的锁定 Release 设置。旧版 Git 归档含中文文件名，按 UTF-8 解压。

```powershell
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path .).Path
$lab = (New-Item -ItemType Directory -Path ".local/card-check-$([guid]::NewGuid().ToString('N'))").FullName
$old = Join-Path $lab 'old'
git archive --format=zip --output="$lab/old.zip" 223a0a1
if ($LASTEXITCODE) { throw 'Missing reference commit' }
[IO.Compression.ZipFile]::ExtractToDirectory("$lab/old.zip", $old, [Text.Encoding]::UTF8)
# Apply only to the new source copy, without changing the current working tree.
$prefix = [IO.Path]::GetRelativePath($root, $old).Replace('\','/')
$diff = [IO.File]::ReadAllText("$root/test/performance/card-probe-baseline.patch")
[IO.File]::WriteAllText("$lab/timing.patch", $diff.ReplaceLineEndings("`n"))
git apply --directory=$prefix "$lab/timing.patch"
if ($LASTEXITCODE) { throw 'Reference source changed' }
& ./scripts/dev/Set-DevToolPath.ps1
function Build-CardProbeTest([string]$Tree, [string]$Target) {
    $messages = cargo test --locked --offline --release --manifest-path "$Tree/src/overlay/Cargo.toml" `
        --bin HongHUD-Overlay --no-run --target-dir "$lab/$Target" --message-format=json-render-diagnostics
    if ($LASTEXITCODE) { throw 'Test compilation failed' }
    $tests = @($messages | ForEach-Object { $_ | ConvertFrom-Json } | Where-Object {
        $_.reason -eq 'compiler-artifact' -and $_.profile.test -and $_.executable
    })
    if ($tests.Count -ne 1) { throw 'Expected one test runner' }
    $tests[0].executable
}
$before = Build-CardProbeTest $old 'target-before'
$after = Build-CardProbeTest $root 'target-after'
$check = 'test/performance/check-card-probe.cjs'
node $check $manifest $sources "$lab/out" --run $before $after --measure
if ($LASTEXITCODE) { throw 'Card verification failed' }
node $check $manifest $sources "$lab/out" --audit --measure
if ($LASTEXITCODE) { throw 'Archived outputs differ' }
```

若只做一致性复核，两处同时省略 `--measure`。`--audit` 只读原件、清单、日志和输出，不载入程序。新记录在 `binaries.json` 写入版本 2 和两个程序的 SHA-256。[字段检查](../overlay/replay-fields.cjs)只从历史对照副本去除已停用的身份字段，新结果出现这些字段即失败。历史双摘要数组仍按原字段完整对照。

计时使用 D3D11 设备时间戳。在主清单中从首份起每 37 份取一份，再加 Phase 4 装备稳定组，合并去重后 76 张。每份分别测直接绑定原图和先在设备复制的路径。按旧、新、新、旧交错运行独立进程，各图各路径预热 2 次、记录 20 次，不推进场景跟踪器。先对单图单路径取每轮中位数，再对两轮取中位数，按 152 对汇总中位和最近秩 P95。时间戳从预筛采样前到配对结束，含中间的资源解绑、重绑，不含上传、主检测、CPU 全局搜索、OCR、绘制和实际显示。统计仅代表装备预筛。

## 装备预筛对照结果

2026-12-30，Windows x64 GNU，RTX 5060 Ti，驱动 621.47。同一套锁定离线 Release 设置，关闭 LTO，16 个代码生成单元。以提交 223a0a1 为基线，在两端加上同位置的时间戳。76 份已核原件各用直接绑定和设备内复制，按上述独立入口复跑。单位为微秒。

| D3D11 阶段 | 原 P50 | 新 P50 | 原 P95 | 新 P95 |
|---|---:|---:|---:|---:|
| 纹理采样与打包 | 16.032 | 17.224 | 16.256 | 17.568 |
| 竖边与跨度 | 84.280 | 6.848 | 86.128 | 7.040 |
| 两侧配对 | 16.188 | 11.868 | 68.144 | 16.288 |
| 预筛合计 | 115.796 | 35.856 | 166.112 | 40.192 |

预筛 P50 提速 3.23 倍。152 对的合计中位数均更快，逐对节省中位数 80.228 µs。采样稍慢，竖边与跨度阶段提速 12.31 倍。显式 GPU 临时缓冲从每列 393 个 32 位字降至 33 个，保留原容量的 8.40%。每个采样只存梯度命中和暗度两位，候选两侧的梯度值在同一原图重新读取。两项比例都只针对指定阶段和缓冲。整张装备卡和进程显存见[独立报告](ocr/compute.md)。

在 1,783 份原件上，CPU 全局搜索给出的 150 个候选全部保留，另有 509 个 GPU 候选由 CPU 排除，1,124 个由 GPU 直接排除。新旧候选、位置和其余非计时输出逐份相同。单独回读 486,977,280 处暗度、485,607,936 个有效内列梯度命中、1,264,604 列跨度计数和 330,331 个跨度，与原 CPU 计算一致。这里统计候选与实现间差异，未把候选数当作人工标注的真阳性数。

## 同帧共享客户区视图

本项只比较主检测和地图探针共享 D3D11 视图的成本。两臂读取的是同一份原件，保持原始窗口装饰与客户区偏移。旧路径独立创建视图或额外复制底部条带，新路径使用主检测本轮已绑定的视图。两臂各有独立的地图检测器，避免交错运行时互相释放缓存。两种纹理路径均核对完整客户区字节和检测结果。首次分配、上传、游戏负载和上屏延迟均不在计时区间。

在新的 PowerShell 7 会话中用前述 1,796 份清单及来源表指定 `$manifest`、`$sources`。脚本校验来源并排除不用于稳定验收的 13 份，按原预筛规则选取 76 份计时原件，另取 24 张有原始地图页标签的图作正例。每种路径预热 8 次，再做 24 次 ABBA / BAAB 交错测量。控制组两臂均使用旧路径。主机与 GPU 时间戳分开采集，不在 WGC 活动或其他性能测试期间运行。

~~~powershell
& ./scripts/dev/Set-DevToolPath.ps1
$dir = Join-Path (Get-Location) ('.local/' + [guid]::NewGuid().ToString('N'))
$check = 'test/performance/check-shared-view.cjs'
node $check --prepare $manifest $sources $dir
if ($LASTEXITCODE) { throw '原件核对失败' }
foreach ($name in 'view-maps','warm-1','control-1','gpu-1','gpu-control-1','gpu-control-2','gpu-2','control-2','warm-2') {
    $env:D4_REAL_FRAMES = if ($name -eq 'view-maps') { "$dir/maps-only.json" } else { "$dir/sample.json" }
    $env:D4_PIPELINE_CONTROL = if ($name.Contains('control')) { '1' } else { '0' }
    $env:D4_PIPELINE_GPU_TIMING = if ($name.StartsWith('gpu')) { '1' } else { '0' }
    $env:D4_PIPELINE_RESULTS = "$dir/$name.jsonl"
    cargo test --locked --release --manifest-path src/overlay/Cargo.toml --bin HongHUD-Overlay -- --ignored --exact capture::vision::tests::pipeline::demand::shared_client_view --test-threads=1
    if ($LASTEXITCODE) { throw "共享视图对照失败 $name" }
}
node $check --audit $manifest $sources $dir
if ($LASTEXITCODE) { throw '计时核对失败' }
~~~

按单图、单路径、单轮每臂 12 项取中位数，再跨两轮取中位数，最后对 76 份原件取中位数。单位为微秒。配对差值为同图新减旧，控制列为同版配对差的绝对值 P95。

| 纹理路径与区间 | 旧 | 新 | 配对差值 | 控制列 |
| --- | ---: | ---: | ---: | ---: |
| 直接绑定，CPU 提交 | 19.85 | 17.75 | −2.19 | 3.38 |
| 直接绑定，主机全段 | 2334.48 | 2324.92 | −7.01 | 61.80 |
| 设备内复制，地图探针 GPU 区间 | 37.93 | 35.35 | −2.74 | 0.34 |
| 设备内复制，主机全段 | 2291.46 | 2301.52 | +2.86 | 58.70 |

本机 76 份需要设备内复制的输入，地图探针 GPU 区间全部缩短。主机全段时间没有显示稳定的提升。两条路径都保留同帧等待与完整参考读回，不以旧帧替代新帧。
