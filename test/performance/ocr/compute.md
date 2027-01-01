# D3D11 装备文字识别

[试用版](gpu-build.md)使用 D3D11 计算着色器，默认版保留 CPU。比较时使用相同的原图、顺序、模型和攻略。测量前确认没有其他 GPU 任务竞争。

## 复跑与审计

先按[输入和运行库](README.md#输入和运行库)准备参数，另将 `$sources` 指向匹配的来源登记表。第一个命令会打印本机结果目录，赋给 `$lab` 后再执行只读审计。

```powershell
./test/performance/ocr/Test-OcrProviders.ps1 -Originals $originals -Sources $sources -Selection $selection -CpuRuntime $cpu -DirectMLRuntime $dml -Compute -Python $python -Measure
```

```powershell
node test/performance/ocr/compare.cjs $lab $originals $selection audit --compute $sources
```

不计时时去掉 `-Measure`。只查带攻略和补检两组时，首个命令去掉 `-Sources $sources`，审计也去掉末尾的 `$sources`。完整[稳定组](../equipment-originals.cjs)在登记的 1,796 张中排除 12 张过渡帧和透明度未知的 #107，包含前两组，不重复计数。

## 验收边界

- `identity.json` 列出输入及运行库摘要。`verification.json` 记录[逐组核对](compare-compute.cjs)。严格模式按实际批次校验有效采样、检测概率、文字框、字符索引、文本和属性位置。保留原行宽、完整字典和补读，不能缩放原图、删行或用缓存代替识别。
- [采样](../../../src/overlay/src/native_ocr/compute/sampling.hlsl)用原卡 BGRA。卡片超过 1,048,576 像素或[检测输入](../../../src/overlay/src/native_ocr/compute/detector.rs)超过高 1280、宽 544 时走 CPU。模型容量与游戏实际客户区最低高度无关。缺权重或执行失败时检查 CPU 回退，不交付残缺结果。
- `timings.json` 分开报告已准备、刚请求准备和首卡后才准备的结果。GPU 未就绪时首卡可能由 CPU 处理，只在卡片边界切换。总耗时逐轮计算，不相加分项分位数。
- 显存单独看 `probe/residency.json` 的初始、最高、释放后用量及采样间隔。驱动可能保留分配或漏采瞬时峰值。[对照方法和限制](README.md#如何读结果)同样适用。设备移除和驱动阻塞另验。

## 默认 CPU 的连通区

[连通区实现](../../../src/overlay/src/native_ocr/regions.rs)仅在支持 AVX2、检测结果连续且宽度为 32 的倍数时使用位掩码。核对严格大于 0.3、八连通、区域均值至少 0.6、框顺序和原帧坐标。

额外核对用默认特性的锁定 Release 测试程序和配套 CPU 运行库。`D4_REAL_FRAMES` 指向已核验的 `stable.json`，`D4_REAL_RESULTS` 指向新文件，`D4_REAL_OCR` 指向包内模型目录。将 `D4_REAL_OCR_TRACE`、`D4_REAL_COMPARE_CPU`、`D4_REAL_CHECK_CPU_REGIONS` 都设为 `1`。仅在支持 AVX2 的设备运行下列单项，检查每次 `cpu_regions_checked` 的有效像素和框数，勿用于计时或试用版预检。

```powershell
cargo test --locked --release --manifest-path src/overlay/Cargo.toml --bin HongHUD-Overlay -- --ignored --exact capture::vision::tests::real_frames::replay --test-threads=1 --nocapture
```
