# 装备预筛与局部回读验证

先核对功能，再分别测 GPU 和主机耗时。候选数只用于比较两条搜索路径。识别正确率需要人工标注，游戏帧率和上屏延迟需要实机测量。

## 输入与执行

每组在单独的 Windows x64 PowerShell 7 会话中从仓库根目录运行，使用 D3D11 硬件，暂停其他 GPU 测试。按[证据规范](../../docs/scene-detection.md#游戏画面证据规范)核实全部原件和实际游戏客户区，保留原顺序与文件内容。以下变量填写本机绝对路径。

- `$manifest`、`$sources` 对应[已登记的 all 组](../baselines/phase8-replay.json)清单和来源表。`$baseline` 为该组参考输出。缺原件或元数据的组不执行，缺标注的结果不计通过。
- [原图回放](../../src/overlay/src/capture/vision/tests/real_frames.rs)保留完整参考读回。`pixels` 和 `bgra` 表示[采样计划](../../src/overlay/src/capture/plan.rs)和有效载荷，实际传输量另测。
- 选角和断线可只取检测结果。独立图之间不传递页面。连续记录另用 `D4_REAL_SEQUENCE` 和同轮元数据，按[采集说明](../../docs/scene-live-capture.md)逐段核对。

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
if ($LASTEXITCODE) { throw "计时对照失败" }
```

每次 Cargo 调用须执行且只执行一个测试。检查 [GPU 预筛](check-frame-demand.cjs)有没有丢失 CPU 候选，比较主检测结果和回读字节数。[计时程序](../../src/overlay/src/capture/vision/tests/pipeline/demand.rs)分别测直接绑定与设备内复制，试验组对照完整读回和按需读回，控制组两边都完整读回。每臂预热 2 次、记录 12 次。先取单图中位数，再取分组配对差值的中位数。`host_ns` 包含提交、等待、复制、证据整理和必要的全局查找。

## 手动选攻略后的主检测开销

在单独的[主检测计时组](https://github.com/HongHUD/HongHUD-D4/blob/b2e568a0c4cec5fe8a5635e34666a1a84afa5c21/test/performance/frame-demand.md#手动选攻略后的主检测开销)使用同一批已核实原图，设置 `D4_REAL_INPUT_TIMING=1`、`D4_REAL_COMPARE_CPU=1`。不指定额外攻略。旧、新版本按 ABBA、BAAB 顺序交错，每图每轮预热 20 次、采样 200 次。分别记录 GPU 时间戳、主机提交与等待、同帧细化和 CPU 判页的 P50、P95，逐图配对。区间有重叠，不能相加。

## 压缩预筛工作区与分段计时

`$before`、`$after` 分别指向两份锁定 Release 的悬浮层测试程序，使用相同编译配置。复核旧基线 `223a0a1` 时，只向隔离副本应用[时间戳补丁](card-probe-baseline.patch)，见[构建步骤](https://github.com/HongHUD/HongHUD-D4/blob/b2e568a0c4cec5fe8a5635e34666a1a84afa5c21/test/performance/frame-demand.md#压缩预筛工作区与分段计时)。当前程序已有计时入口。

```powershell
$local = New-Item -ItemType Directory -Path .local -Force
$dir = Join-Path $local.FullName ('card-' + [guid]::NewGuid().ToString('N'))
$check = 'test/performance/check-card-probe.cjs'
node $check $manifest $sources $dir --run $before $after --measure
if ($LASTEXITCODE) { throw '预筛对照失败' }
node $check $manifest $sources $dir --audit --measure
if ($LASTEXITCODE) { throw '保存的结果不一致' }
```

只查功能时两处都去掉 `--measure`。`--audit` 只读已有结果。[选图脚本](equipment-originals.cjs)排除 12 张过渡帧及透明度未知的 #107，保留 1,783 张登记原件，取其中 76 张计时。逐图比较候选、非计时输出、掩码及跨度。计时按旧、新、新、旧交错，每条纹理路径预热 2 次、记录 20 次，按图与路径汇总中位数及最近秩 P95。仅计预筛采样到配对结束。

## 同帧共享客户区视图

[共享视图检查](check-shared-view.cjs)用同一批 76 张原件计时，另核对 24 张有地图标签的原图。两路都核验完整客户区字节和检测输出。主机与 GPU 分开测，每条路径预热 8 次、交错测 24 次。逐图比较新旧耗时差，用同版对照差值的绝对值 P95 判断波动。计时不包括首次分配、上传和实际显示。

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
