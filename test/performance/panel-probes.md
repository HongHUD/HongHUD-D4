# 技能树、巅峰盘和战争计划的 GPU 对照

[回放用例](../../src/overlay/src/capture/vision/tests/panels_probe.rs)对同一原图分别开启、关闭面板计算，比较技能树定位、巅峰盘网格投影和战争计划平移锚点。上一帧只预测工作量，当前帧需重新核对页面、攻略和任务。结果未就绪、布局不符或候选溢出时，检查同帧 CPU 路径。

## 准备输入

按[证据规范](../../docs/scene-detection.md#游戏画面证据规范)逐项复核来源、实际客户区和攻略摘要。将核准清单保存在 `.local/panel-inputs.json`，使用 JSON 数组，每项对应一份独立原件。

| 字段 | 内容 |
| --- | --- |
| `id`、`path`、`digest` | 唯一匿名编号、原件绝对路径、小写 SHA-256，按原件去重 |
| `client` | 已登记的左、上、宽、高，实际高度至少 1080 像素 |
| `guide` | 选择文件绝对路径，战争计划也可指向只含已核准选择的目录 |
| `scene` | 人工确认的 `SkillTree(Fullscreen)`、`SkillTree(Panel)`、`Paragon` 或 `Warplan` |
| `check_tree`、`tree_lock` | 技能树填 `true` 和人工核对的锁定预期。旧全屏记录可省页面标签，旧锁定预期缺省为真 |

## 复跑

Windows x64 PowerShell 7，仓库根目录，D3D11 硬件。标题 OCR 需要测试程序旁有与开发包相同的两份 ONNX Runtime DLL。与其他 GPU 计时分开。只验功能时把 `D4_GPU_PANEL_SAMPLES` 设为 `0`。

```powershell
& ./scripts/dev/Set-DevToolPath.ps1
$env:D4_GPU_PANEL_INPUTS = (Resolve-Path .local/panel-inputs.json).Path
$env:D4_GPU_PANEL_RESULTS = Join-Path (Resolve-Path .local) ("panel-" + [guid]::NewGuid() + ".jsonl")
$env:D4_GPU_PANEL_SAMPLES = "36"
$env:CARGO_PROFILE_RELEASE_LTO = "false"
$env:CARGO_PROFILE_RELEASE_CODEGEN_UNITS = "16"
$env:CARGO_PROFILE_RELEASE_INCREMENTAL = "true"
node test/performance/check-panel-probes.cjs $env:D4_GPU_PANEL_INPUTS
if ($LASTEXITCODE) { throw "输入清单核对失败" }
cargo test --locked --release --manifest-path src/overlay/Cargo.toml --bin HongHUD-Overlay -- --ignored --exact capture::vision::tests::panels_probe::compare --test-threads=1 --nocapture
if ($LASTEXITCODE) { throw "逐帧对照失败" }
node test/performance/check-panel-probes.cjs $env:D4_GPU_PANEL_INPUTS $env:D4_GPU_PANEL_RESULTS
if ($LASTEXITCODE) { throw "结果核对失败" }
```

确认只执行一个用例。[汇总脚本](check-panel-probes.cjs)按图计权，同一图多份攻略或重复采样不增加原件数。单列首次启用耗时，预热后按关闭、开启、开启、关闭交错。GPU 时间只含检测调度，主机时间含提交、完整客户区和探针结果读回、等待及解码。先取单图中位数，再汇总每图开启减关闭的差值。独立计时不推进场景判断。

[原始对照清单说明](https://github.com/HongHUD/HongHUD-D4/blob/b2e568a0c4cec5fe8a5635e34666a1a84afa5c21/test/performance/panel-probes.md#离线结果)记录 72 份原件及联合摘要。两张技能树边缘图未锁定。两路相同只能证明输出一致，不能证明没有漏检或游戏帧率提升。
