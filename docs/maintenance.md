# 测试资产与缓存

## 按用途找到输入

| 位置 | 用途和维护方式 |
| --- | --- |
| [data/](../data/) | 运行或构建所需的游戏目录、图标、地图与模型。生成器默认检查，替换正式资源时显式使用 `--write`。发布时按白名单取文件 |
| [test/fixtures/](../test/fixtures/) | 结构化回归输入、离线面板示例及原有图片。样本随测试版本保留。图片的可用范围由来源审核决定，文件存在本身不能证明可验收 |
| [test/baselines/](../test/baselines/) | 历史标注、轨迹、摘要和预期值。保留原批次名和历史反例，不用当前输出覆盖预期 |
| [test/overlay/](../test/overlay/) | [用例分类](../test/overlay/release-cases.json)、[原图来源](../test/overlay/release-originals.json)和各专题检查器。新增 Rust 用例先核对输入并登记完整名称。默认列表与编译结果不符时检查会失败 |
| [test/performance/gpu/](../test/performance/gpu/) | 固定历史提交的实验工具和测量记录，保留原目录语义。当前识别工作按[产品 GPU 回放](scene-detection.md#真实原图逐帧回放)进行 |
| [experiments/](../experiments/) | 独立的[网页预览和客户端数据研究](../experiments/build-planner/README.md)。本机资源导出不属于正式程序。维护生成工具时仍要核对其使用的实验脚本，例如佣兵目录校验使用的公式 |
| `.local/` | 本机工作区选择、真实原件、攻略导出、隔离实验、比对记录和归档。包含无法自动重建的内容，不提交，不作为缓存整体清理 |

## 新增或复查回归用例

1. 逻辑测试不依赖游戏截图。尺寸边界使用客户区参数。涉及识别时遵守[证据规范](scene-detection.md#游戏画面证据规范)，按原始文件、来源登记、实际客户区和像素摘要核对，保持连续录次原序。脱敏、示意或放大图只能用于说明。
2. 将已核实的逻辑或原图用例加入合适的组。历史的构造、编辑、来源不明和混合输入保留在清单中，不执行、不计通过。[装备浏览检查](../test/overlay/check-equipment-browse.test.cjs)保留模拟轨迹的历史名称和断言并显式跳过。真实日志检查只验证分析器，不能证明本版游戏效果。
3. 用[统一检查](../test/README.md#先跑哪一组)复核。按改动增加[专题原图与连续记录](phase8-replay.md#复跑入口)，核对非计时输出和基线差异。实机操作、实际上屏和性能测量分别报告。缺失资料时保留待验项。
4. 轻量包和离线包用[实际 ZIP](phase8-release.md)检查，核对两个可执行文件、内嵌网页、资源和本机信息。测试清单、样例、缓存、导出和日志不随包发布。

## 本机编译缓存

先退出构建任务，在 Windows 的 PowerShell 7 终端从仓库根目录预览。结果中的字节数为文件长度之和，硬链接可能共享存储空间。

```powershell
./scripts/maintenance/Clear-IncrementalCache.ps1
```

默认只列出闲置超过 7 天且结构符合 rustc 命名规则的目录。确认范围后加 `-Apply`，也可用 `-OlderThanDays 30` 延长保留时间。清理后下一次对应构建会重新生成增量文件。

脚本只检查两个 Cargo 工程的 `target`、`dist/dev-target` 和 `dist/live-capture-target` 下的 `debug/incremental`、`release/incremental`。缺少 Cargo 缓存标记、链接目录、含未知文件或仍在写入的目录保留。检测到运行中的 Cargo 或 rustc 时不执行删除。不能用这个脚本删除整个构建树、运行包、实验目录或原图。

旧暂存包另按[构建目录归档](development.md#构建目录的保留和归档)执行。归档会保留可恢复的原文件。
