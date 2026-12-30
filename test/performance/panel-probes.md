# 三类面板的 GPU 计算对照

本项核对技能树多尺度中心图案搜索、巅峰盘横纵投影、战争计划平移锚点。正式运行时，上一帧只用于预测工作量。当前帧必须重新通过页面、职业和任务检查。技能树仅在需要重新搜索时申请，巅峰盘仅在需要初始网格且后台可接单时申请，战争计划仅在上一次实际需要平移锚点时申请。未预测到的搜索仍能在当前帧用 CPU 完成。

三个探针在主检测的同一客户区纹理上执行。主结果读回后，以非阻塞方式读取附加结果。没有当前结果、尺寸或版面不符、技能模板已换、战争计划当前模式的候选溢出时，读取器使用原 CPU 路径。资源创建失败后，该捕获设备停用这组可选探针，重建设备后重新初始化。尺寸、模板或布局检查不替代任务撤销和原帧精定位。

## 离线结果

2026-12-30 的 #53 工作区，基于 `9f0ac6b` 并含当时的悬浮层改动。Windows x64 GNU，Rust 1.99.0，Core i7-14650HX，D3D11 实际选择 GeForce RTX 5060 Ti。两组共用同一个 Release 测试程序，优化等级 3，关闭 LTO，16 个代码生成单元，启用增量编译。测试程序 SHA-256 为 `6270751c8b35bdb80120e1025d74946d720e66898715624d31becafdc9a31e94`。后续构建需单独记录。

按[游戏画面证据规范](../../docs/scene-detection.md#游戏画面证据规范)逐项复核。70 张来自 [Phase 8 登记材料](../baselines/phase8-replay.json)，2 张来自[技能页 WGC 留存](../baselines/phase3-skill-badges.json)。按原件摘要去重，共 72 张。登记客户区有 1920 × 1080 的 18 张、2048 × 1152 的 1 张、2560 × 1351 的 40 张、2560 × 1440 的 13 张。另有一张选盘反馈缺同一时刻客户区记录，排除。清单按顺序对每条的原件摘要及客户区数组取联合摘要，结果为 `ae666b06c9cbdb11ccf77525b8374da709b31cfb3c049107309a9c68353245cf`。输入文件、攻略、绝对路径和日志仅留在本机。

| 项目 | 逐图对照 |
| --- | --- |
| 技能树 | 36 张全屏中锁定 35 张，7 张侧栏中锁定 6 张。两张无可靠锚点的边缘视图按历史预期未锁定。两组锁定状态、缩放、位移、裁剪区、视图和匹配模式全部相同 |
| 巅峰盘 | 17 张的横纵采样和、网格原点、格距、行列数及攻略视图相同。5 张返回标记。其余未据此判定有无漏检 |
| 战争计划 | 12 张按原图的布局与明暗对照，两组锚点相同，实际所用模式无溢出。每图用通过摘要核对的 55 份保留选择文件分别读取，共 660 组结果相同。其中 2 张的 64 组需要平移搜索 |

每张图分别关闭和启用探针，核对主检测证据和回读数据。重复调度只用于计时，不向页面状态机投票。结果仅支持本批次实现间的一致性判断。没有独立标注的逐像素误差、完整场景误检率、实机上屏时刻、设备故障恢复和满载游戏帧率仍未验证。

## 耗时与启用条件

同图交替预热 10 次，再按关、开、开、关的顺序各保留 36 次。5,184 个时间戳区间均有效。下表单位为微秒。GPU 区间只覆盖检测调度。主机区间从提交前到完整客户区及探针结果读回后，含等待及解码，不含后续 CPU 业务判断。先逐图取每组中位数，再对图片取中位数。增量取各图开减关的中位数。

| 页面 | GPU 关闭 | GPU 开启 | GPU 增量 | 主机区间增量 | 本组首张首次开启的主机区间 |
| --- | ---: | ---: | ---: | ---: | ---: |
| 技能全屏 | 106.1 | 546.6 | 441.8 | 458.5 | 30,218 |
| 技能侧栏 | 135.0 | 381.2 | 247.2 | 270.5 | 3,824 |
| 巅峰盘 | 135.3 | 197.7 | 60.1 | 89.0 | 7,374 |
| 战争计划 | 135.7 | 185.1 | 50.3 | 76.5 | 13,240 |

首次值每组仅一个样本，含首次使用时可能发生的资源创建和驱动开销。全屏与侧栏共用技能着色器。预热后开销不能代表首次切页体验。

另对每图各取一次 CPU 耗时。全屏技能从开始搜索到得出姿态的中位数为 82.19 ms，已有 GPU 候选时为 19.99 ms，侧栏为 62.50 ms 和 20.36 ms。巅峰盘仅比较生成投影和复制已有投影，分别为 604 µs 和 1 µs。战争计划单独用 CPU 搜索锚点的中位数为 2,890 µs，多数选择无需此步。由此保留按需派发，避免在已锁定、拖动或无需搜索的帧上反复计算。CPU 记录按固定先后顺序各测一次，未扣除缓存和调度影响。实际任务可异步执行，不能把这些区间直接相减推算游戏加速幅度。

## 复跑

在 Windows x64 的独立 PowerShell 7 会话中，从仓库根目录运行。需要 D3D11 硬件、项目资源编译工具及经核准的本机清单。若样本涉及标题 OCR，将与开发包相同的两份 ONNX Runtime DLL 放到测试程序旁。与其他 GPU 测试分开执行。

输入是 JSON 数组。每项含唯一匿名字符串 `id`、原件绝对路径 `path`、小写 SHA-256 `digest`、登记过的 `client` 数组（左、上、宽、高）、选择文件绝对路径 `guide` 和人工核对的 `scene`。战争计划的 `guide` 也可指向仅含已核准选择 JSON 的目录，逐份比较。页面标签为 `SkillTree(Fullscreen)`、`SkillTree(Panel)`、`Paragon` 或 `Warplan`。技能条目还需 `check_tree` 为真和核准的 `tree_lock`，沿用原有回放中缺省为真的约定。仅历史全屏技能条目允许缺少页面标签。不要用检测输出填写预期。运行前独立核对采集来源、客户区和攻略摘要。下方脚本只能核对本机文件与给定清单的一致性。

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
```

只比较功能时将 `D4_GPU_PANEL_SAMPLES` 设为 `0`。输出使用新文件。复跑时确认测试程序报告实际执行了一个用例。对照入口见 [panels_probe.rs](../../src/overlay/src/capture/vision/tests/panels_probe.rs)，计时汇总见 [check-panel-probes.cjs](check-panel-probes.cjs)。
