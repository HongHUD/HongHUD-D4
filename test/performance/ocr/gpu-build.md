# 构建独立的装备 OCR 试用版

[构建脚本](../../../scripts/dev/New-OcrGpuBuild.ps1)只在本机生成试用目录，不安装依赖、不启动游戏，也不替换默认 CPU 版。仅装备卡使用 GPU，护符和巅峰盘仍用 CPU。

## 构建前准备

- 按[开发说明](../../../docs/development.md)准备 Windows x64 PowerShell 7，从仓库根目录运行。双端 Cargo 锁定依赖需已缓存。若缺 `dist/dev/run`，先执行 `./scripts/dev/Start-HongHUD.ps1 -Source $PWD.Path -BuildOnly`。
- `$python` 指向装有 ONNX、NumPy 的 Python 解释器。仅构建时需要。
- 只验证编译和恢复逻辑时，分别运行 `./scripts/dev/Test-HongHUD.ps1 -Scope OcrCompute` 和 `./scripts/dev/Test-HongHUD.ps1 -Scope OcrDirectML`，无需实机预检。

## D3D11 计算版

```powershell
$stage = ./scripts/dev/New-OcrGpuBuild.ps1 -Compute -Python $python
$stage
```

使用包内 ONNX Runtime 1.32.0、API 31 和系统 D3D11。构建时重排原模型权重。[严格对照](compute.md)检查采样、检测概率、文字框和字符索引。

## DirectML 对照版

`$wheel` 指向微软发布的 [onnxruntime_directml-1.24.4-cp312-cp312-win_amd64.whl](https://pypi.org/project/onnxruntime-directml/1.24.4/#files)。无需安装，脚本直接提取并验证摘要和签名。

```powershell
$stage = ./scripts/dev/New-OcrGpuBuild.ps1 -DirectMLWheel $wheel -Python $python
$stage
```

悬浮层使用 `--no-default-features --features ocr-gpu`、API 24。不要与 API 31 的 DLL 混装。保留 wheel 内许可和[DirectML 许可](https://www.nuget.org/packages/Microsoft.AI.DirectML/1.15.4/License)。试用目录不用于分发。

## 手动试用和撤回

1. 两种构建都通过[已审核原件](../../overlay/release-originals.json)做[硬件预检](Test-GpuRecognizer.ps1)。预检或摘要检查失败时不生成启动入口。测试记录保存在对应后端缓存中。
2. 退出正在运行的助手，双击 `$stage` 内的 `Start-HongHUD.bat`，单独导入攻略。该入口隔离应用配置到试用目录旁的同名 `.profile`。直接运行 EXE 会用常规配置。
3. GPU 未就绪或执行失败时检查 CPU 回退。诊断中的 `ocr_gpu_detect` 是 GPU 检测，`ocr_gpu_batch_submitted` 是已提交批次，`ocr_gpu_batch` 才是通过索引核对的读回批次。检查 `ocr_gpu_load_failed` 和 `ocr_gpu_fallback` 排查加载与推理失败。独立性能对照见[运行库与计时](README.md)。
4. 退出试用版即可回到原有入口。清理前保留需要的 `.profile` 攻略和设置。
