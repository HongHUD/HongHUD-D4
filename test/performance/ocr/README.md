# 装备 OCR 对照

默认构建使用 CPU。这里核对 DirectML 的检测和识别。测 D3D11 用[计算版复跑](compute.md)，只想本机试用看[试用构建](gpu-build.md)。这两种可选路径只用于装备卡。

## 输入和运行库

在 Windows x64 PowerShell 7 中从仓库根目录运行，先备好[编译环境](../../../docs/development.md)及锁定依赖缓存。按[证据规范](../../../docs/scene-detection.md#游戏画面证据规范)核实原件、登记客户区和顺序。计时与游戏、助手或其他性能测试分开。

| 变量 | 本机输入 |
| --- | --- |
| `$originals` | [原图基线](../../baselines/phase8-replay.json)的完整 `all` 组清单，含原件绝对路径和客户区 |
| `$selection` | 与[词条基线](../../baselines/phase4-affixes.json)的 `selectionSha256` 一致的攻略选择文件 |
| `$cpu` | 包内 ONNX Runtime 1.32.0 的两份 DLL 所在目录 |
| `$dml` | 从[指定 wheel](gpu-build.md)解出的 `onnxruntime/capi` 目录，含 ONNX Runtime、共享执行提供程序和 DirectML 三份 DLL |
| `$python` | 已安装 ONNX 和 NumPy 的 Python 解释器路径，供 `-Native` 和 `-Compute` 使用 |

[对照脚本](Test-OcrProviders.ps1)检查 DLL 摘要和签名，在 `.local/ocr-probe-*` 单独构建。两套运行库的 DirectML 对照使用相同 API 24 测试程序。原图、选择文件和日志仅留本机。缺少核准输入时记为未验。

## 复跑三档对照

```powershell
./test/performance/ocr/Test-OcrProviders.ps1 -Originals $originals -Selection $selection -CpuRuntime $cpu -DirectMLRuntime $dml -Native -Python $python -Measure
```

- 只做正确性、算子和显存诊断时去掉 `-Measure`。复核原动态模型时去掉 `-Native -Python $python`。
- 用脚本打印的完整计时目录赋给 `$lab`，执行 `node test/performance/ocr/compare.cjs $lab $originals $selection audit` 只读核对，不加载 DLL。

## 如何读结果

1. 查 `diagnostics.json`。核对实际 GPU 算子、CPU 回退、检测掩码、文字框和字符索引，再比较文字、属性位置及攻略目标。严格诊断复用同一批原始输入。缺少人工标注时只能判断两条路径是否一致。
2. [识别器](../../../scripts/assets/build-ocr-recognizer.py)按原批次选择 320、768、1280 三档模型容量，不改变原件和有效行宽。区分 `fixedGraphBatches` 逻辑批次、`gpu.calls` 实际子调用和 `gpu.detectorRuns` 检测次数。探测到 GPU 可用不保证首卡已在 GPU 上执行。
3. 计时进程关闭额外推理、算子跟踪和显存采样。分别报模型准备、首卡、后续读卡。后续每轮按最近秩取 P50、P95，再跨轮取中位数。读卡只含预处理、推理与解码，排除捕获、定位、排队、攻略匹配和显示。首次读到一张图只计第一张卡，复跑不增加原件数。
4. DXGI 按适配器报告本进程内存，分开看本地和非本地最高样本。不要相加，也不要当作设备总量或连续峰值。跨显卡、驱动故障和游戏负载下的表现需实机复核。
