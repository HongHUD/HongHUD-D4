# 装备 OCR 的 DirectML 对照

正式程序继续使用 CPU。只有启用 `ocr-directml` 的 Rust 测试目标会读取实验选项。试验不改变巅峰盘 OCR，不替换启动目录的 DLL，也不把新运行库加入发布包。

## 复跑

在 Windows x64 的 PowerShell 7 中从仓库根目录运行。先按[开发说明](../../../docs/development.md)准备 Node、Rust、资源编译器和锁定依赖的本地缓存。计时前退出游戏、助手和其他性能测试，并记录机器负载。

| 参数 | 本机输入 |
| --- | --- |
| `$originals` | [Phase 8 原图清单](../../../docs/phase8-replay.md#复跑入口)中完整的 all 组，含原件绝对路径和登记客户区 |
| `$selection` | 与 [Phase 4 词条基线](../../baselines/phase4-affixes.json)的 `selectionSha256` 一致的选择文件 |
| `$cpu` | 包内 ONNX Runtime 1.32.0 两个 DLL 所在的目录 |
| `$dml` | 从 `onnxruntime_directml-1.24.4-cp312-cp312-win_amd64.whl` 解出的 `onnxruntime/capi` 目录，包含 ONNX Runtime、共享执行提供程序和 DirectML 三个 DLL。归档摘要见[脚本](Test-OcrProviders.ps1)开头 |

```powershell
./test/performance/ocr/Test-OcrProviders.ps1 -Originals $originals -Selection $selection -CpuRuntime $cpu -DirectMLRuntime $dml -Measure
```

省略 `-Measure` 只做正确性、设备分配和内存诊断。脚本输出独立的 `.local/ocr-probe-*` 目录，校验 DLL 签名及 SHA-256，在源码副本中将 ORT 的 API 31 切换到两套运行库都支持的 API 24，锁定同一版 Rust 依赖和 Release 设置。两个目录的回放程序必须逐字节相同。清单、原图、攻略、运行库和跟踪记录均留在本机。

已有完整计时目录 `$lab` 时，可用下列命令只读核对原件、进程日志、会话摘要、算子轨迹、逐帧输出及统计值。此步骤不启动回放。

```powershell
node test/performance/ocr/compare.cjs $lab $originals $selection audit
```

## 如何读结果

- `diagnostics.json` 记录包内 CPU、缺少 DirectML 时回退 CPU、对照运行库的默认 CPU 和对齐配置 CPU、双模型 DirectML 以及只迁移其中一个模型的结果。分别核对检测、识别的 ORT 算子轨迹，排除内存复制。请求的执行提供程序必须执行过计算，其他提供程序的调用数一并列出。算子融合不同，调用数不能换算为工作量占比。
- 试验单独检查包内运行库不支持 DirectML 时的严格失败。允许回退的试验只在建会话失败时重新创建两套 CPU 会话并记录原因。未验证推理途中的设备丢失、跨显卡行为或长时间运行稳定性。
- 只取基线中有攻略目标且未排除的原图，校验来源、摘要、客户区及顺序。对照卡数、每张卡的目标、已标注文字、普通属性标记及攻略属性行。去掉计时字段后，全部文字、矩形、匹配及页面结果必须与包内 CPU 一致。模型间一致只证明没有观察到输出差异，未标注行的准确率未知。
- `measurements.json` 单独保存关闭 ORT 分析及 DXGI 采样后的逐轮微秒值。两套模型均关闭内存模式和并行图执行，在同一对照运行库按 CPU、GPU、GPU、CPU、GPU、CPU、CPU、GPU 启动独立进程。前后各加一轮包内运行库 CPU 参照。启动计时覆盖环境初始化到模型加载完成，首卡单列，后续卡共用会话。每轮用最近秩计算 P50 和 P95，再跨轮取中位数。读卡计时覆盖 OCR 预处理、推理和解码，不含定位、攻略匹配、排队和上屏。
- DXGI 的 `localBytes` 按适配器逐项读取本进程本地内存使用量。启动前、加载后及每次读卡后的最高样本包含回放管线，不能当作设备总用量或连续峰值。不要把不同枚举项相加。

## 本轮判断

一次单机离线对照中，18 张核准原图共 30 张卡，721 个文本行的非计时输出一致。另核对 8 处文字、9 处普通属性标记和 5 处攻略属性分类。检测与识别的轨迹都记录到 DirectML 执行。下表单位为毫秒，后续每轮使用 29 张卡。

| 运行库与执行方式 | 轮次 | 启动 | 首卡 | 后续 P50 | 后续 P95 |
| --- | ---: | ---: | ---: | ---: | ---: |
| 1.24.4 对齐配置 CPU | 4 | 73.45 | 93.67 | 52.57 | 71.84 |
| 1.24.4 DirectML | 4 | 198.79 | 421.24 | 78.07 | 109.20 |
| 1.32.0 包内 CPU 参照 | 2 | 63.93 | 52.39 | 41.04 | 57.67 |

同一运行库内逐卡对照，首卡以外的 29 张卡各自取四轮读卡时间的中位数，DirectML 在 29 张上均更慢。同一适配器的本地内存最高样本从 269.34 MiB 增至 678.16 MiB。建议正式程序保留 CPU。重复轮次共享原图，不计作新增样本，不能推断游戏满载帧率或实际高亮时刻。
