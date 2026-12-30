# 构建独立的装备 OCR 试用版

[构建脚本](../../../scripts/dev/New-OcrGpuBuild.ps1)只在本机生成一个新的试用目录。它不启动程序、不安装依赖、不修改正式 CPU 版或已有开发目录，也不生成发布包。可选择原生 D3D11 计算或保留的 DirectML 方案。两套试用目录都只加速装备卡，护符和巅峰盘使用 CPU。

## 构建前准备

两个后端分别使用独立 Cargo 目录。同一后端在编译和保存快照时独占该目录。脚本核对 Cargo 返回的程序、测试目标和 feature 集合，再在硬件预检前后逐项检查本轮 EXE、模型与 DLL 的摘要。验证记录保存在对应构建缓存中，试用目录不含测试程序和原图。仅检查编译和纯逻辑时可从根目录分别执行 `./scripts/dev/Test-HongHUD.ps1 -Scope OcrCompute` 与 `-Scope OcrDirectML`。

- Windows x64、PowerShell 7、[开发环境](../../../docs/development.md)及已缓存的双端 Cargo 锁定依赖。已有的 `dist/dev/run` 提供 CPU 参照、WebView2 加载器、VC 运行库和两份地图索引。缺少此目录时，可先按开发流程执行 `./scripts/dev/Start-HongHUD.ps1 -Source $PWD.Path -BuildOnly`。
- Python 环境已安装 `onnx` 和 `numpy`，验证版本为 Python 3.12 和 onnx 1.24.0。只在构建时需要 Python。
- 仅构建 DirectML 方案时需要微软发布的 [onnxruntime-directml 1.24.4](https://pypi.org/project/onnxruntime-directml/1.24.4/#files) 的 `onnxruntime_directml-1.24.4-cp312-cp312-win_amd64.whl`。将文件路径赋给 `$wheel`，将上述 Python 可执行文件路径赋给 `$python`。脚本直接从归档中提取所需文件，无需安装该 wheel。

## D3D11 计算版

在仓库根目录把上述 Python 可执行文件路径赋给 $python，运行以下命令。

~~~powershell
$stage = ./scripts/dev/New-OcrGpuBuild.ps1 -Compute -Python $python
$stage
~~~

此方案保留包内 CPU 1.32.0 和 API 31。构建时编译计算着色器，并从原始 ONNX 模型重排[检测](../../../scripts/assets/build-ocr-compute-detector.py)和[识别](../../../scripts/assets/build-ocr-compute-recognizer.py)所用的 FP32 权重。硬件验证时检查原始采样值、检测概率、矩形、字符索引和实际调度次数。预检不通过时不生成启动入口。显卡、驱动或 CPU 计算路径的差异可能造成预检失败。详见[完整复核与限制](compute.md)。

## DirectML 对照版

从仓库根目录运行以下命令。

```powershell
$stage = ./scripts/dev/New-OcrGpuBuild.ps1 -DirectMLWheel $wheel -Python $python
$stage
```

脚本离线锁定编译两个 Release 程序。悬浮层使用 `--no-default-features --features ocr-gpu` 和 ORT API 24。普通构建使用 API 31 和 CPU 版 ONNX Runtime 1.32.0。两套运行库不能混装。脚本核对 CPU 参照、wheel、三份 GPU 运行库和一个[检测模型](../../../scripts/assets/build-ocr-detector.py)与三个[识别模型](../../../scripts/assets/build-ocr-recognizer.py)的 SHA-256，并验证 DLL 签名。

试用目录内的 ONNX Runtime 许可和第三方声明来自该 wheel。DirectML 1.15.4 另见[微软许可条款](https://www.nuget.org/packages/Microsoft.AI.DirectML/1.15.4/License)。此目录仅供本地试用，不用于分发。

写入试用启动脚本前还会编译专用测试程序，使用[已审核的本地原件](../../overlay/release-originals.json)进行一次[GPU 检测与识别预检](Test-GpuRecognizer.ps1)。原件、测试程序和日志不放入试用目录。文字区域检测和三个识别模型必须都在 GPU 上执行，逐点掩码、行框和字符索引均通过 CPU 对照才生成入口。预检不启动游戏。

## 手动试用和撤回

成功后会输出 `dist/ocr-gpu-<唯一标识>` 的路径。先退出已运行的助手，再双击该目录中的 **Start-HongHUD.bat**。这个入口把本次程序及其子进程的应用数据放到同级的 `ocr-gpu-<唯一标识>.profile` 目录。请在试用版内单独导入攻略。直接运行 EXE 会使用常规配置目录，请避免这样做。

试用版保留原始 OCR 模型。在有装备目标且获准高亮的游戏主界面可以提前加载模型。直接进入背包或加载尚未完成时可能先由 CPU 处理。GPU 不可用时，D3D11 计算版使用原 CPU 1.32.0，DirectML 版使用随附 1.24.4 的 CPU 路径。关闭高亮、撤销装备目标或游戏退出后，工作器可释放已加载的 GPU 模型，再次启用时重新准备。启用诊断后，`ocr_gpu_detect` 表示文字区域检测已在 GPU 上执行，`ocr_gpu_batch` 表示成功返回的 GPU 识别批次，`ocr_gpu_load_failed` 和 `ocr_gpu_fallback` 分别记录加载和推理失败。实际执行位置、识别结果及耗时仍需按[独立回放](README.md)核对。

临时设备错误在下一次允许的请求上按 1、2、4 秒退避，重试耗尽后转入 CPU，显式释放后可以再次准备。缺失权重、无效输出等永久错误在当前工作器中停用 GPU。成功提交由 `ocr_gpu_batch_submitted` 记录，读回并通过索引校验后才累计 `ocr_gpu_batch`。过期批次也可能已完成读回，不能直接从成功数扣除取消数。概率面和索引载荷分别见 `ocr_gpu_probability_bytes`、`ocr_gpu_token_bytes`。它们不代表物理总线流量。

退出试用程序即可重新使用原有入口。清理试用目录前请另行保留需要的试用数据，尤其是 `.profile` 中的攻略和设置。
