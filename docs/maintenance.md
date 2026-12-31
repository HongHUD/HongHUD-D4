# 测试资产与缓存

## 按用途找到输入

先用 `git ls-files -- src scripts` 找路径，再限定模块搜索。查游戏目录时按字段或 ID 读取需要的记录。大型单行 JSON、资源包、原始图片、锁文件和历史轨迹都按需打开。`.local/`、`dist/` 和两个 Cargo `target/` 不参与源码检索。

| 位置 | 用途与保留规则 |
| --- | --- |
| [data/](../data/) 和 [brand/](../brand/) | 检查编译嵌入、运行时文件及[发布清单](../scripts/release/Test-ReleasePayload.ps1)。生成器默认只核对，明确更新成品才用 `--write`。相同图标可能是旧攻略所需的别名 |
| [测试样本](../test/fixtures/) 和 [基线](../test/baselines/) | 保留原图、原始批次、历史反例和来源。部分文件在测试编译时嵌入，部分由检查器拼接文件名读取。不要用新输出覆盖旧预期 |
| [性能实验](../test/performance/gpu/) 和 [隔离实验](../experiments/) | 保留固定提交的目录语义。部分生成器仍依赖 [客户端读取](../experiments/build-planner/client_archive.py)和[公式](../experiments/build-planner/formula.js)。正式识别改动用产品 GPU 管线回放 |
| `.local/` | 本机配置、真实原件、攻略导出和归档可能无法重建。不要整目录删除、提交或打包 |

## 新增或复查回归用例

先按[画面证据规范](scene-detection.md#游戏画面证据规范)核对来源、实际客户区和原图。合成、改图、模拟操作和来源不明的旧材料保留记录，不用于调参或验收。缺证据的项目标为待补。边界逻辑用尺寸参数测试。

新增或调整悬浮层用例时，复核[分类](../test/overlay/release-cases.json)和[原图来源](../test/overlay/release-originals.json)，按[测试入口](../test/README.md)执行。移动文件还要核对编译嵌入、动态路径、脚本、CI、测试发现和文档链接，见[目录变更验收](../AGENTS.md#目录变更验收)。

## 本机编译缓存

关闭构建任务，在根目录运行 `./scripts/maintenance/Clear-IncrementalCache.ps1` 预览。默认筛选闲置超过 7 天的 rustc 增量目录，可用 `-OlderThanDays 30` 延长保留期。核实清单后加 `-Apply` 才会删除。下次编译会重建缓存。

脚本只处理两端 `target/`、`dist/dev-target/`、`dist/live-capture-target/` 内的合规增量目录。硬链接可能共享空间，预览的文件长度之和不等于实际可回收容量。旧暂存包另按[构建目录归档](development.md#构建目录的保留和归档)处理。
